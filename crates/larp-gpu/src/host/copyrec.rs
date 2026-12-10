//! `LARP_COPY_PARALLEL=1` (off by default; uwutaube, PR #272 "Wave 15"): a large run of
//! copy-queue copies recorded on up to four threads.
//!
//! A submission's fed-heap and small uploads come to the copy queue as runs
//! ([`super::copy_runs`]): every copy of the first run writes bytes no other
//! copy of it writes, so its copies may run in any order (the single-thread
//! path already sorts them, `Host::copies_send`). A first run of at least
//! [`PARALLEL_THRESHOLD`] copies after coalescing is cut into 2 to 4 chunks:
//! the submitting thread records the first on a copy list of the pool
//! ([`Host::copy_list`]), up to three persistent workers the others, each on
//! copy lists of its own (no lock between them). The later runs, which may
//! overlap the first, follow on one more list behind an enhanced barrier
//! (as the single-thread path orders them). All the lists go to the copy
//! queue in one `ExecuteCommandLists` call. Anything else (a small batch, no
//! enhanced barriers for the later runs) takes the single-thread path.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::{
    COPIES_UNSIGNALLED, COPY_CLASSES, COPY_COUNTS, COPY_LIST_COUNT, CopyList, CopyRef, FINISHED, Host, Small,
    fail, frame_thread, keep_copy,
};

const WORKERS: usize = 3;
const MAX_CHUNKS: usize = WORKERS + 1;
const MIN_PER_CHUNK: usize = 128;
const PARALLEL_THRESHOLD: usize = MIN_PER_CHUNK * 2;

/// `run` sorted by (destination, source, place) and consecutive copies of one class between the
/// same two buffers that continue each other in both joined: `(copy, bytes)` (as the
/// single-thread path records them).
fn coalesce_run(copies: &[CopyRef<'_>], run: &mut [usize]) -> Vec<(usize, u64)> {
    if run.len() > 1 {
        run.sort_unstable_by_key(|&i| {
            let c = &copies[i];
            (c.to.as_raw() as usize, c.from.as_raw() as usize, c.at)
        });
    }
    let mut out = Vec::with_capacity(run.len());
    let mut i = 0;
    while i < run.len() {
        let first_idx = run[i];
        let first = &copies[first_idx];
        let mut len = first.len;
        while i + 1 < run.len() {
            let next = &copies[run[i + 1]];
            if next.class as usize == first.class as usize
                && next.to.as_raw() == first.to.as_raw()
                && next.from.as_raw() == first.from.as_raw()
                && first.at + len == next.at
                && first.offset + len == next.offset
            {
                len += next.len;
                i += 1;
            } else {
                break;
            }
        }
        out.push((first_idx, len));
        i += 1;
    }
    out
}

/// The chunks for `merged` coalesced copies: one (the single-thread path) under
/// [`PARALLEL_THRESHOLD`], else one per [`MIN_PER_CHUNK`], 2 to [`MAX_CHUNKS`].
fn chunk_count(merged: usize) -> usize {
    if merged < PARALLEL_THRESHOLD { 1 } else { (merged / MIN_PER_CHUNK).clamp(2, MAX_CHUNKS) }
}

type Counts = [u64; 2 * COPY_CLASSES];
type ChunkResult = Result<(ID3D12CommandList, Counts), windows::core::Error>;

/// A worker's chunk: what [`try_send`] lends it, by address (it waits for every worker before
/// it returns, so all of it lives while a worker reads it).
struct ChunkTask {
    host: usize,
    number: u64,
    copies: (usize, usize),
    merged: (usize, usize),
    start: usize,
    end: usize,
    out: usize,
    done: usize,
}

#[derive(Default)]
struct WorkerSlot {
    round: u64,
    task: Option<ChunkTask>,
}

fn slots() -> &'static [(Mutex<WorkerSlot>, Condvar); WORKERS] {
    static SLOTS: OnceLock<[(Mutex<WorkerSlot>, Condvar); WORKERS]> = OnceLock::new();
    SLOTS.get_or_init(|| std::array::from_fn(|_| (Mutex::new(WorkerSlot::default()), Condvar::new())))
}

/// The workers, started at the first parallel send.
fn workers() -> &'static [(Mutex<WorkerSlot>, Condvar); WORKERS] {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        for w in 0..WORKERS {
            let _ = std::thread::Builder::new().name(format!("larp-copy-rec-{}", w + 1)).spawn(move || worker(w));
        }
    });
    slots()
}

/// Counts its worker's chunk done when dropped, also on a panic.
struct Done(*const AtomicUsize);

impl Drop for Done {
    fn drop(&mut self) {
        // SAFETY: `try_send` waits until every worker has counted, so the counter lives.
        unsafe { (*self.0).fetch_add(1, Ordering::Release) };
    }
}

fn worker(w: usize) {
    frame_thread();
    let (lock, cv) = &slots()[w];
    let mut seen = 0u64;
    // This worker's copy lists: no lock shared with the other workers or the pool.
    let mut lists: Vec<CopyList> = Vec::with_capacity(16);
    loop {
        let task = {
            let mut slot = lock.lock().unwrap_or_else(|e| e.into_inner());
            while slot.round == seen || slot.task.is_none() {
                slot = cv.wait(slot).unwrap_or_else(|e| e.into_inner());
            }
            seen = slot.round;
            slot.task.take().expect("a task")
        };
        let mut given_back: Option<crate::allocators::Lease> = None;
        {
            let _done = Done(task.done as *const AtomicUsize);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // SAFETY: `try_send` keeps the host, the copies and the merged list alive and
                // unchanged until every worker is done, and each worker writes its own `out`.
                unsafe {
                    let host = &*(task.host as *const Host);
                    let copies = std::slice::from_raw_parts(task.copies.0 as *const CopyRef<'_>, task.copies.1);
                    let merged = std::slice::from_raw_parts(task.merged.0 as *const (usize, u64), task.merged.1);
                    record_worker_chunk(host, task.number, &mut lists, &mut given_back, copies, &merged[task.start..task.end])
                }
            }));
            // SAFETY: this worker's own slot; `try_send` reads it after `done` counts it.
            unsafe {
                *(task.out as *mut Option<ChunkResult>) = Some(
                    result.unwrap_or_else(|_| Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))),
                );
            }
        }
        // Allocators given back after the chunk is counted done: off the submitting thread's way.
        drop(given_back);
        let finished = FINISHED.load(Ordering::Acquire);
        for (n, lease, _) in &mut lists {
            if *n <= finished {
                lease.take();
            }
        }
    }
}

fn record_worker_chunk(
    host: &Host,
    number: u64,
    lists: &mut Vec<CopyList>,
    given_back: &mut Option<crate::allocators::Lease>,
    copies: &[CopyRef<'_>],
    chunk: &[(usize, u64)],
) -> ChunkResult {
    let finished = FINISHED.load(Ordering::Acquire);
    let list = match lists.iter().position(|(n, ..)| *n <= finished).map(|i| lists.swap_remove(i)) {
        Some((_, lease, list)) => {
            *given_back = lease;
            list
        }
        None => host
            .closed_list(crate::allocators::COPY)
            .ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))?,
    };
    let lease = crate::allocators::open(crate::allocators::COPY, &list)?;
    let counts = record(&list, copies, chunk)?;
    lease.closed();
    let cmd: ID3D12CommandList = list.cast()?;
    lists.push((number, Some(lease), list));
    Ok((cmd, counts))
}

/// `chunk`'s copies recorded on the open `list`, which is closed: the counts by class.
fn record(list: &ID3D12GraphicsCommandList, copies: &[CopyRef<'_>], chunk: &[(usize, u64)]) -> windows::core::Result<Counts> {
    let mut counts = [0u64; 2 * COPY_CLASSES];
    record_open(list, copies, chunk, &mut counts)?;
    // SAFETY: an open list of ours.
    unsafe { list.Close()? };
    Ok(counts)
}

/// `chunk`'s copies recorded on the open `list`, counted by class into `counts`.
fn record_open(
    list: &ID3D12GraphicsCommandList,
    copies: &[CopyRef<'_>],
    chunk: &[(usize, u64)],
    counts: &mut Counts,
) -> windows::core::Result<()> {
    for &(idx, len) in chunk {
        let c = &copies[idx];
        // SAFETY: an open copy list; the buffers live until the submission has finished (the
        // caller's).
        unsafe { list.CopyBufferRegion(c.to, c.at, c.from, c.offset, len) };
        counts[2 * c.class as usize] += 1;
        counts[2 * c.class as usize + 1] += len;
    }
    Ok(())
}

/// `runs[0]` recorded on 2 to 4 threads and `runs[1..]` behind a barrier on one more list, all
/// sent in one call (`LARP_COPY_PARALLEL=1`). Whether the whole of `runs` was sent; if not,
/// nothing was, or (without enhanced barriers) `runs[0]` was and is emptied, and the caller
/// sends the rest.
pub(super) fn try_send(host: &Host, number: u64, copies: &[CopyRef<'_>], runs: &mut [Vec<usize>]) -> bool {
    if runs.is_empty() || runs[0].len() < PARALLEL_THRESHOLD {
        return false;
    }
    let merged = coalesce_run(copies, &mut runs[0]);
    let chunks = chunk_count(merged.len());
    if chunks < 2 {
        return false;
    }
    let slots = workers();
    let active = chunks - 1;
    let per = merged.len().div_ceil(chunks);
    let done = AtomicUsize::new(0);
    let mut out: [Option<ChunkResult>; WORKERS] = [None, None, None];
    for (w, out) in out.iter_mut().enumerate().take(active) {
        let task = ChunkTask {
            host: std::ptr::from_ref(host) as usize,
            number,
            copies: (copies.as_ptr() as usize, copies.len()),
            merged: (merged.as_ptr() as usize, merged.len()),
            start: ((w + 1) * per).min(merged.len()),
            end: ((w + 2) * per).min(merged.len()),
            out: std::ptr::from_mut(out) as usize,
            done: std::ptr::from_ref(&done) as usize,
        };
        let (lock, cv) = &slots[w];
        let mut slot = lock.lock().unwrap_or_else(|e| e.into_inner());
        slot.round = slot.round.wrapping_add(1);
        slot.task = Some(task);
        cv.notify_one();
    }
    // The first chunk here, while the workers record theirs.
    let head: Result<(Small, Counts), windows::core::Error> = match host.copy_list() {
        Some((lease, list)) => record(&list, copies, &merged[..per.min(merged.len())]).map(|c| ((lease, list), c)),
        None => Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)),
    };
    // The later runs, which may overlap the first, behind a barrier on one more list.
    let mut tail: Option<(Small, Counts)> = None;
    let mut tail_after = false;
    if runs.len() > 1 {
        let Some((lease, list)) = host.copy_list() else {
            fail(format_args!("no list for the copy queue"));
        };
        if let Ok(list7) = list.cast::<ID3D12GraphicsCommandList7>() {
            let global = D3D12_GLOBAL_BARRIER {
                SyncBefore: D3D12_BARRIER_SYNC_COPY,
                SyncAfter: D3D12_BARRIER_SYNC_COPY,
                AccessBefore: D3D12_BARRIER_ACCESS_COPY_DEST,
                AccessAfter: D3D12_BARRIER_ACCESS_COPY_DEST,
            };
            let group = D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_GLOBAL,
                NumBarriers: 1,
                Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &global },
            };
            let mut counts = [0u64; 2 * COPY_CLASSES];
            // The barrier orders the first run's lists, sent before it in the same call, and
            // each later run.
            for run in &mut runs[1..] {
                // SAFETY: an open copy list.
                unsafe { list7.Barrier(&[group]) };
                let merged = coalesce_run(copies, run);
                if let Err(e) = record_open(&list, copies, &merged, &mut counts) {
                    fail(format_args!("copies could not be recorded on the copy queue ({e})"));
                }
            }
            // SAFETY: an open list of ours.
            if let Err(e) = unsafe { list.Close() } {
                fail(format_args!("copies could not be recorded on the copy queue ({e})"));
            }
            tail = Some(((lease, list), counts));
        } else {
            // No enhanced barriers: the later runs go after, by the single-thread path.
            // SAFETY: an open list of ours.
            let _ = unsafe { list.Close() };
            keep_copy(number, (lease, list));
            tail_after = true;
        }
    }
    // Every worker done before their results are read or anything lent to them goes.
    let mut spins = 0u32;
    while done.load(Ordering::Acquire) < active {
        if spins < 256 {
            std::hint::spin_loop();
            spins += 1;
        } else {
            std::thread::yield_now();
        }
    }
    let mut lists: Vec<Option<ID3D12CommandList>> = Vec::with_capacity(MAX_CHUNKS + 1);
    let mut kept: Vec<Small> = Vec::with_capacity(2);
    let mut counts = [0u64; 2 * COPY_CLASSES];
    let mut add = |c: Counts| counts.iter_mut().zip(c).for_each(|(t, n)| *t += n);
    let mut take = |small: Small, c: Counts, lists: &mut Vec<Option<ID3D12CommandList>>| {
        match small.1.cast::<ID3D12CommandList>() {
            Ok(cmd) => lists.push(Some(cmd)),
            Err(e) => fail(format_args!("a copy list could not be sent ({e})")),
        }
        kept.push(small);
        add(c);
    };
    match head {
        Ok((small, c)) => take(small, c, &mut lists),
        Err(e) => fail(format_args!("copies could not be recorded on the copy queue ({e})")),
    }
    let mut worker_counts = Vec::with_capacity(active);
    for slot in out.iter_mut().take(active) {
        match slot.take().expect("a worker's result") {
            Ok((cmd, c)) => {
                lists.push(Some(cmd));
                worker_counts.push(c);
            }
            Err(e) => fail(format_args!("a copy recorder failed ({e})")),
        }
    }
    if let Some((small, c)) = tail {
        take(small, c, &mut lists);
    }
    for c in worker_counts {
        counts.iter_mut().zip(c).for_each(|(t, n)| *t += n);
    }
    // SAFETY: closed copy lists of ours; live buffers (the caller's).
    crate::submitzones::host(|| unsafe { host.copy_queue.ExecuteCommandLists(&lists) });
    for small in kept {
        keep_copy(number, small);
    }
    for (idx, val) in counts.into_iter().enumerate() {
        if val != 0 {
            COPY_COUNTS[idx].fetch_add(val, Ordering::Relaxed);
        }
    }
    COPY_COUNTS[COPY_LIST_COUNT].fetch_add(lists.len() as u64, Ordering::Relaxed);
    COPIES_UNSIGNALLED.store(true, Ordering::Relaxed);
    if tail_after {
        runs[0].clear();
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_count_scales_with_the_batch() {
        assert_eq!(chunk_count(0), 1);
        assert_eq!(chunk_count(255), 1);
        assert_eq!(chunk_count(256), 2);
        assert_eq!(chunk_count(383), 2);
        assert_eq!(chunk_count(384), 3);
        assert_eq!(chunk_count(512), 4);
        assert_eq!(chunk_count(4000), 4);
    }
}

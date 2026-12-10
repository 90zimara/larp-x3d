//! The copy queue's switches against pan stalls, each off by default:
//! `LARP_EARLY_COPY_KICK`, `LARP_DIRECT_COPY_KB` (with
//! `Host::small_and_heap_send`), `LARP_COPY_QUEUE_HIGH_PRIO` (at the queue's
//! making). Ported from funk-larp 13fdf3c by finn (GPL-3.0), opt-in there
//! since its ae1b13f.

use std::sync::atomic::Ordering;

use windows::Win32::Graphics::Direct3D12::*;

use super::{COPY_CLASSES, CopyClass, CopyRef, CopyUp, Host, retire_release, scatter};

/// Since the last frame line: uploads copied on the graphics queue
/// (`LARP_DIRECT_COPY_KB`): copies, bytes, lists; early copy-queue kicks
/// (`LARP_EARLY_COPY_KICK`); sends of pieces copied on the graphics queue
/// behind their tile mappings, the copy queue not waiting for them.
static STATS: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];
const EARLY_KICKS: usize = 3;
const TILES_DIRECT: usize = 4;

/// Counts a list of copies sent on the graphics queue (`local`: per class
/// copies, bytes).
pub(super) fn counted(local: &[u64; 2 * COPY_CLASSES]) {
    for (k, &v) in local.iter().enumerate() {
        STATS[k % 2].fetch_add(v, Ordering::Relaxed);
    }
    STATS[2].fetch_add(1, Ordering::Relaxed);
}

/// Counts a send of pieces copied on the graphics queue behind their mappings.
pub(super) fn tiles_direct() {
    STATS[TILES_DIRECT].fetch_add(1, Ordering::Relaxed);
}

/// The counts since the last frame line, from zero again.
pub(super) fn take() -> [u64; 5] {
    std::array::from_fn(|i| STATS[i].swap(0, Ordering::Relaxed))
}

/// The copy line's note of counts `d` over `frames` frames (none if all 0).
pub(super) fn note(d: [u64; 5], frames: f64) -> String {
    let n = |v: u64| v as f64 / frames;
    if d == [0; 5] {
        String::new()
    } else {
        format!(
            "; on the graphics queue {:.1} copies ({:.2} MB) in {:.1} lists, {:.1} early kicks, {:.1} pieces' sends behind their tiles",
            n(d[0]),
            d[1] as f64 / 1e6 / frames,
            n(d[2]),
            n(d[EARLY_KICKS]),
            n(d[TILES_DIRECT])
        )
    }
}

/// A send's pieces, taken buffers' and buffer objects' uploads and fed heap
/// copies, once on a queue: their upload buffers of their own retired.
pub(super) fn retire_copy_batch(
    pieces: Vec<CopyUp>,
    up: Vec<crate::shadow::OwnedSend>,
    heap: Option<(Vec<crate::heapfeed::Queued>, ID3D12Resource)>,
) {
    let mut retired_bytes: usize = pieces.iter().fold(0usize, |acc, c| acc.saturating_add(c.len as usize));
    let mut retired_up: Vec<ID3D12Resource> = Vec::new();
    let mut retired_shadows: Vec<std::sync::Arc<crate::shadow::Shadow>> = Vec::with_capacity(up.len());
    for send in up {
        if send.own_buffer() {
            retired_bytes = retired_bytes.saturating_add(send.len as usize);
            retired_up.push(send.upload);
        }
        retired_shadows.push(send.copy);
    }
    if let Some((queued, _buffer)) = heap {
        for q in queued {
            if q.arena.is_none() {
                retired_bytes = retired_bytes.saturating_add(q.len as usize);
                retired_up.push(q.buffer);
            }
        }
    }
    if !pieces.is_empty() || !retired_up.is_empty() || !retired_shadows.is_empty() {
        retire_release(retired_bytes, (pieces, retired_up, retired_shadows));
    }
}

impl Host {
    /// Whether tile mappings sent to the graphics queue are not yet mapped
    /// and the copy queue does not wait for them yet ([`Host::copies_behind_tiles`]
    /// would put it behind graphics work in the air).
    pub(super) fn tiles_fence_pending(&self) -> bool {
        let value = self.tiles_sent.load(Ordering::Relaxed);
        // SAFETY: a plain query.
        value > self.tiles_waited.load(Ordering::Relaxed) && unsafe { self.tiles_fence.GetCompletedValue() } < value
    }

    /// Whether host queue `of` has work the card may still run.
    pub(super) fn has_flights(&self, of: usize) -> bool {
        // SAFETY: a plain query.
        self.signalled[of].load(Ordering::Acquire) > unsafe { self.fences[of].GetCompletedValue() }
    }

    /// (`LARP_DIRECT_COPY_KB`) [`Host::copy_send_refs`] on the graphics queue
    /// itself, behind every copy the copy queue was sent so far (no wait if
    /// it has run them), so the submission's lists after it need no wait for
    /// the copy queue. Every compute submission from here on goes behind it
    /// ([`Host::sends_signal`]). Only while no compute work is in the air
    /// (the caller's check), as the readback objects' copies.
    pub(super) fn direct_copy_send_refs(&self, number: u64, copies: &[CopyRef<'_>]) {
        let _zone = larp_tracy::zone!("direct_copy_send");
        if copies.is_empty() {
            return;
        }
        self.behind_copies(crate::queues::GRAPHICS);
        self.sends_made.store(true, Ordering::Relaxed);
        self.copies_send(number, copies, true);
    }

    /// `LARP_EARLY_COPY_KICK`: at the start of submission `number`'s
    /// preparation, the uploads waiting (fed heap copies, taken buffers' and
    /// buffer objects', the pieces' when no tile mapping waits) go to the copy
    /// queue and its fence is signalled, so the bus copies while the CPU
    /// prepares the rest. Not when `LARP_DIRECT_COPY_KB` would copy them all
    /// on the graphics queue (`can_direct`, at most that many bytes), nor the
    /// fed heap's under `LARP_COPY_SCATTER`. The readback objects' sends
    /// taken come back, for [`Host::small_and_heap_send`].
    pub(super) fn early_copy_send(&self, number: u64, can_direct: bool) -> Vec<crate::shadow::OwnedSend> {
        let _zone = larp_tracy::zone!("early_copy_send");
        let has_heap = crate::heapfeed::queued() && !scatter::on();
        let has_owned = crate::shadow::owned_sends_waiting();
        // Never behind the tile mappings' fence: the pieces only once mapped.
        let pieces_ready = crate::pieces::has_copies() && !crate::sparse::pending() && !self.tiles_fence_pending();
        if !has_heap && !has_owned && !pieces_ready {
            return Vec::new();
        }
        let direct_limit = if can_direct { crate::perf_flags::direct_copy_limit_bytes() } else { 0 };
        if direct_limit > 0 {
            let waiting = (if has_heap { crate::heapfeed::queued_bytes() } else { 0 })
                .saturating_add(crate::shadow::owned_pending_bytes())
                .saturating_add(if pieces_ready { crate::pieces::pending_bytes() } else { 0 });
            if waiting <= direct_limit {
                return Vec::new();
            }
        }
        let pieces = if pieces_ready { crate::pieces::take() } else { Vec::new() };
        let owned_all = if has_owned { crate::shadow::owned_sends(number) } else { Vec::new() };
        let (readback, up): (Vec<_>, Vec<_>) = owned_all.into_iter().partition(|send| send.copy.readback().is_some());
        let heap = if has_heap { crate::heapfeed::take_for_send(number) } else { None };
        let total = pieces.len() + up.len() + heap.as_ref().map_or(0, |(q, _)| q.len());
        if total > 0 {
            let mut copies: Vec<CopyRef<'_>> = Vec::with_capacity(total);
            copies.extend(
                pieces.iter().map(|c| CopyRef { class: c.class, to: &c.to, from: &c.from, offset: c.offset, at: c.at, len: c.len }),
            );
            copies.extend(up.iter().map(|send| CopyRef {
                class: if send.copy.uploaded() { CopyClass::Object } else { CopyClass::Taken },
                to: &send.copy.buffer,
                from: &send.upload,
                offset: send.offset,
                at: send.at,
                len: send.len,
            }));
            if let Some((ref queued, ref buffer)) = heap {
                copies.extend(queued.iter().map(|q| CopyRef {
                    class: CopyClass::Heap,
                    to: buffer,
                    from: &q.buffer,
                    offset: q.offset,
                    at: q.at,
                    len: q.len,
                }));
            }
            self.copy_send_refs(number, &copies);
            drop(copies);
            self.signal_copies();
            STATS[EARLY_KICKS].fetch_add(1, Ordering::Relaxed);
            if !pieces.is_empty() {
                crate::pieces::sent(&pieces);
            }
            retire_copy_batch(pieces, up, heap);
        }
        readback
    }
}

/// The copy queue: high priority with `LARP_COPY_SCATTER` (the dispatches
/// ahead of the title's for the SMs) or `LARP_COPY_QUEUE_HIGH_PRIO` (normal
/// where the driver refuses high), else normal.
pub(super) fn copy_queue(device: &ID3D12Device) -> windows::core::Result<ID3D12CommandQueue> {
    let desc = |high: bool| D3D12_COMMAND_QUEUE_DESC {
        Type: crate::allocators::copy_type(),
        Priority: if high { D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0 } else { 0 },
        ..Default::default()
    };
    // SAFETY: plain creations on a live device.
    unsafe {
        if scatter::compute_copy_queue() {
            device.CreateCommandQueue(&desc(true))
        } else if crate::perf_flags::copy_queue_high_prio() {
            device.CreateCommandQueue(&desc(true)).or_else(|e| {
                tracing::warn!(error = %e, "LARP_COPY_QUEUE_HIGH_PRIO: no high-priority copy queue; a normal one");
                device.CreateCommandQueue(&desc(false))
            })
        } else {
            device.CreateCommandQueue(&desc(false))
        }
    }
}

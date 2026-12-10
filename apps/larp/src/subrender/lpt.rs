//! `LARP_SUBRENDER_LPT=1|<n>|all` (off; A/B): the recording threads take the
//! heaviest render phases of a batch first. `frame_run_render_phases` pushes
//! a batch's phases onto the workers' 128-entry ring in the order of the
//! phase list and wakes the workers at the first; with this, the wakes wait
//! until the batch is queued, and then, under the ring's lock and before any
//! worker has taken one, the `n` heaviest phases that wait on nothing (their
//! dependency semaphore 0) move to the front (`1`: four; `all`: every phase
//! by weight), the rest keep their order. The phases' order on the card is
//! not changed (the title submits them by the phase list). Weights are
//! per-phase processor times measured in the open world (lighting about
//! 22 ms, the next 13.5, 12, 11, ...): a long phase started last no longer
//! decides when the batch ends.
//!
//! `LARP_LIGHTING_BOOST=1` (off; A/B; with the recording threads above
//! five): the worker running the lighting phase (title+0x15b4aa0, the
//! longest) runs it at time-critical priority, then goes back to its own.
//!
//! From LarpCeption (github.com/larpalpatin/LarpCeption, GPL-3.0; commits
//! c884a22 and 5794626, `apps/larp/src/subrender.rs` `lpt_*`), without its
//! lighting split. Placed only with the recording threads' own detour of
//! `frame_run_render_phases` (which wakes anything still held when the
//! function returns), and only for build b99f876b (its `run_phases` at
//! title+0x43c38a0); each call replaced is compared with its 5 bytes first.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use larp_game::subrender::Subrender;

/// The build whose places these are: its `frame_run_render_phases`.
const RUN_PHASES: usize = 0x43C_38A0;
/// The title's `SetEvent` wrapper.
const SET_EVENT: usize = 0x5930;
/// The ring's lock.
const LOCK: usize = 0x4E9_B640;
/// `subrender_exec_task(task, gctx, async)`.
const EXEC_TASK: usize = 0x43C_4370;
/// The ring of task pointers (128) and its write index, read index and count.
const RING: usize = 0x9C3_BA30;
const RING_WRITE: usize = 0x9C3_BE48;
const RING_READ: usize = 0x9C3_BE4C;
const RING_COUNT: usize = 0x9C3_BE50;
/// The lighting phase's function.
const LIGHTING: usize = 0x015B_4AA0;

/// Calls replaced: the wake at a batch's first parallel phase, the ring lock
/// before the flush loop (both in `frame_run_render_phases`), and the
/// worker loop's call of `subrender_exec_task`.
const WAKE_AT: usize = 0x43C_407A;
const WAKE_OLD: [u8; 5] = [0xE8, 0xB1, 0x18, 0xC4, 0xFB];
const LOCK_AT: usize = 0x43C_3B41;
const LOCK_OLD: [u8; 5] = [0xE8, 0xFA, 0x7A, 0xAD, 0x00];
const EXEC_AT: usize = 0x43C_430F;
const EXEC_OLD: [u8; 5] = [0xE8, 0x5C, 0x00, 0x00, 0x00];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Off,
    TopN(usize),
    All,
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let Ok(text) = std::env::var("LARP_SUBRENDER_LPT") else {
            return Mode::Off;
        };
        match text.trim().to_ascii_lowercase().as_str() {
            "" | "0" | "off" => Mode::Off,
            "all" => Mode::All,
            "1" | "on" => Mode::TopN(4),
            s => match s.parse::<usize>() {
                Ok(0) => Mode::Off,
                Ok(n) => Mode::TopN(n.min(16)),
                Err(_) => {
                    tracing::warn!(
                        "subrender LPT: LARP_SUBRENDER_LPT={text} is not 0, 1, a count or all; off"
                    );
                    Mode::Off
                }
            },
        }
    })
}

fn boost() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_LIGHTING_BOOST").is_some_and(|v| v == "1"))
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static INSTALLED: AtomicBool = AtomicBool::new(false);
/// Wakes held back this batch (render thread only).
static PENDING_LEN: AtomicUsize = AtomicUsize::new(0);
static PENDING: [AtomicUsize; 16] = [const { AtomicUsize::new(0) }; 16];

/// Whether the scheduler's wakes are placed (then `frame_run_render_phases`'
/// detour calls [`flush`] after the function).
pub(super) fn installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

/// Open-world CPU weights (about 0.1 ms each) of the phases that wait on
/// nothing, by `(phase id, function)`.
fn weight(pid: u32, fn_rva: usize) -> u16 {
    match fn_rva {
        LIGHTING => 230,
        0x0093_cd10 => 135,
        0x0135_3d40 => 120,
        0x0125_8ad0 => 100,
        0x0047_df60 => {
            if pid == 84 {
                70
            } else {
                25
            }
        }
        0x00d3_ac60 => 60,
        0x00fd_2d80 => 55,
        0x004a_db60 => 51,
        0x0111_c540 => {
            if pid == 25 {
                44
            } else {
                32
            }
        }
        0x00c0_2530 => 34,
        0x0130_4dd0 => 28,
        0x011c_e190 => 25,
        0x0107_cbb0 => 24,
        0x0115_44b0 => 22,
        0x0122_d9c0 => 20,
        0x00d0_1b10 => 19,
        0x0065_7280 => 14,
        _ => 0,
    }
}

fn set_event(base: usize, event: usize) -> usize {
    // SAFETY: the title's `SetEvent` wrapper (its call site was checked at install).
    let f: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + SET_EVENT) };
    f(event)
}

/// The wakes held back, now (render thread).
pub(super) fn flush() {
    let n = PENDING_LEN.swap(0, Ordering::AcqRel);
    let base = BASE.load(Ordering::Acquire);
    if n == 0 || base == 0 {
        return;
    }
    for slot in &PENDING[..n.min(PENDING.len())] {
        let event = slot.swap(0, Ordering::AcqRel);
        if event != 0 {
            set_event(base, event);
        }
    }
}

/// In place of the call of `SetEvent(worker.start_event)` at a batch's first
/// parallel phase: held back until the batch is queued.
extern "system" fn defer_wake(event: usize) -> usize {
    let base = BASE.load(Ordering::Relaxed);
    let n = PENDING_LEN.load(Ordering::Relaxed);
    if n < PENDING.len() {
        PENDING[n].store(event, Ordering::Relaxed);
        PENDING_LEN.store(n + 1, Ordering::Release);
        1
    } else {
        set_event(base, event)
    }
}

/// In place of the call that locks the ring before the flush loop: the lock,
/// then (with wakes held back, so no worker has taken a phase) the heaviest
/// independent phases to the front, then the wakes.
extern "system" fn lock_and_wake(mutex: usize) -> usize {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the title's lock function (its call site was checked at install).
    let lock: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + LOCK) };
    let locked = lock(mutex);
    if PENDING_LEN.load(Ordering::Acquire) == 0 {
        return locked;
    }
    // SAFETY: the ring's lock is held and the workers are not woken.
    unsafe { reorder(base, mode()) };
    flush();
    locked
}

/// The ring's queued phases reordered by `mode`.
///
/// # Safety
/// The ring's lock is held and no worker takes from it.
unsafe fn reorder(base: usize, mode: Mode) {
    if mode == Mode::Off {
        return;
    }
    let ring = (base + RING) as *mut usize;
    // SAFETY: the title's ring and its indices (this build, by contract).
    let (write, read, count) = unsafe {
        (
            ((base + RING_WRITE) as *const u32).read_volatile() as usize,
            ((base + RING_READ) as *const u32).read_volatile() as usize,
            ((base + RING_COUNT) as *const u32).read_volatile() as usize,
        )
    };
    if count <= 1 || count > 120 || (read + count) % 128 != write % 128 {
        return;
    }
    let mut tasks = [(0usize, 0u16); 128];
    for (j, task) in tasks.iter_mut().enumerate().take(count) {
        // SAFETY: a ring entry; a task's first word is its phase, a phase's
        // first its dependency semaphore, +8 its function, +0x1c its id.
        let (ptr, w) = unsafe {
            let ptr = ring.add((read + 1 + j) % 128).read();
            let mut found = 0;
            if ptr != 0 {
                let phase = (ptr as *const usize).read();
                if phase != 0 && (phase as *const usize).read() == 0 {
                    let function = ((phase + 0x08) as *const usize).read();
                    let pid = ((phase + 0x1C) as *const u32).read();
                    found = weight(pid, function.wrapping_sub(base));
                }
            }
            (ptr, found)
        };
        *task = (ptr, w);
    }
    let mut out = [0usize; 128];
    match mode {
        Mode::Off => return,
        Mode::All => {
            // Stable: equal weights keep their order.
            let tasks = &mut tasks[..count];
            tasks.sort_by_key(|t| std::cmp::Reverse(t.1));
            for (o, t) in out.iter_mut().zip(tasks.iter()) {
                *o = t.0;
            }
        }
        Mode::TopN(n) => {
            let mut chosen = [false; 128];
            let mut len = 0;
            for _ in 0..n.min(count) {
                let mut best: Option<usize> = None;
                let mut best_w = 0;
                for (j, t) in tasks.iter().enumerate().take(count) {
                    if !chosen[j] && t.1 > best_w {
                        best_w = t.1;
                        best = Some(j);
                    }
                }
                let Some(j) = best else { break };
                chosen[j] = true;
                out[len] = tasks[j].0;
                len += 1;
            }
            for (j, t) in tasks.iter().enumerate().take(count) {
                if !chosen[j] {
                    out[len] = t.0;
                    len += 1;
                }
            }
        }
    }
    for (j, &task) in out.iter().enumerate().take(count) {
        // SAFETY: as above.
        unsafe { ring.add((read + 1 + j) % 128).write(task) };
    }
}

/// In place of the worker loop's call of `subrender_exec_task`: the lighting
/// phase at time-critical priority (`LARP_LIGHTING_BOOST=1`).
extern "system" fn exec_task(task: usize, gctx: usize, async_ctx: usize) -> u64 {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
    };
    const ERROR_RETURN: i32 = i32::MAX;
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: `task` is a live task record; its first word is the phase, the
    // phase's +8 its function.
    let lighting = task != 0
        && unsafe {
            let phase = (task as *const usize).read();
            phase != 0 && ((phase + 0x08) as *const usize).read().wrapping_sub(base) == LIGHTING
        };
    let before = if lighting {
        // SAFETY: the current thread's pseudo-handle.
        unsafe {
            let h = GetCurrentThread();
            let old = GetThreadPriority(h);
            (old != ERROR_RETURN
                && old != THREAD_PRIORITY_TIME_CRITICAL
                && SetThreadPriority(h, THREAD_PRIORITY_TIME_CRITICAL) != 0)
                .then_some(old)
        }
    } else {
        None
    };
    // SAFETY: the title's `subrender_exec_task` (its call site was checked at install).
    let exec: extern "system" fn(usize, usize, usize) -> u64 =
        unsafe { std::mem::transmute(base + EXEC_TASK) };
    let result = exec(task, gctx, async_ctx);
    if let Some(old) = before {
        // SAFETY: as above.
        unsafe { SetThreadPriority(GetCurrentThread(), old) };
    }
    result
}

/// Places the scheduler (`LARP_SUBRENDER_LPT`) and the lighting boost
/// (`LARP_LIGHTING_BOOST`) when asked, after the recording threads' detour
/// of `frame_run_render_phases` is placed and before the title runs.
pub(super) fn install(s: &Subrender, base: usize) {
    let (mode, boost) = (mode(), boost());
    if mode == Mode::Off && !boost {
        return;
    }
    if s.run_phases != RUN_PHASES {
        tracing::warn!("subrender LPT: not this build's frame_run_render_phases; nothing placed");
        return;
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: the mapped image before the title runs; each call site is
    // compared with its 5 bytes before it is replaced.
    unsafe {
        if mode != Mode::Off {
            // Both calls or neither: held wakes need the lock's call to hand them on.
            let found = |at: usize, old: &[u8; 5]| {
                std::slice::from_raw_parts((base + at) as *const u8, 5) == old
            };
            if !found(WAKE_AT, &WAKE_OLD) || !found(LOCK_AT, &LOCK_OLD) {
                tracing::warn!(
                    "subrender LPT: the calls it replaces are not this build's; scheduler off"
                );
            } else if let Err(e) =
                larp_loader::call_site(base + WAKE_AT, &WAKE_OLD, defer_wake as *const () as usize)
            {
                tracing::warn!("subrender LPT: wake call not replaced: {e}; scheduler off");
            } else if let Err(e) = larp_loader::call_site(
                base + LOCK_AT,
                &LOCK_OLD,
                lock_and_wake as *const () as usize,
            ) {
                tracing::warn!("subrender LPT: lock call not replaced: {e}; scheduler off");
                let placed: [u8; 5] = std::slice::from_raw_parts((base + WAKE_AT) as *const u8, 5)
                    .try_into()
                    .unwrap_or(WAKE_OLD);
                if larp_loader::patch(base + WAKE_AT, &placed, &WAKE_OLD).is_err() {
                    tracing::error!("subrender LPT: the wake call could not be put back");
                }
            } else {
                INSTALLED.store(true, Ordering::Release);
                tracing::info!(
                    "subrender LPT: the heaviest independent render phases first (LARP_SUBRENDER_LPT, {mode:?})"
                );
            }
        }
        if boost {
            match larp_loader::call_site(base + EXEC_AT, &EXEC_OLD, exec_task as *const () as usize)
            {
                Ok(()) => tracing::info!(
                    "subrender: the lighting phase at time-critical priority (LARP_LIGHTING_BOOST=1)"
                ),
                Err(e) => tracing::warn!("subrender: lighting boost not placed: {e}"),
            }
        }
    }
}

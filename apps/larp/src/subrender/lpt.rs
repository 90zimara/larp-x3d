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
//! Two guards from GIMZZY's `LARP_RECORD_ORDER` (GimzzyLarp 4.5.2,
//! `apps/larp/src/subrender_order.rs`, GPL-3.0-or-later; it credits "harp")
//! keep the reordering from stalling the recording threads:
//!
//! - **The 60-number window** ([`REACH`]): a task is taken only while it is
//!   fewer than 60 numbers (its place among the row's tasks) above the lowest
//!   one still in the ring. A recording thread hands its list on through 64
//!   places by that number, and a task 64 or more above one not yet done
//!   holds its thread until that one is done; with every thread held so, a
//!   lower task left in the ring would wait for good.
//! - **The raised chunk reserve** ([`RESERVE`]): the command chunks a row
//!   deals out at its start belong to its lowest tasks; a task taken ahead of
//!   them takes chunks from the reserve, and with the reserve empty it waits
//!   until the render thread waits for it. At each row's start (after the
//!   title deals out its shares, the call at [`ROW_CALL`]) the reserve is set
//!   to [`MOST_RESERVE`], beyond what a row can take.
//!
//! `LARP_SUBRENDER_LPT_MIN_DRAWS=<n>` (6000; `0`: always): below `n` draws a
//! frame (the last second's mean) the batch is left as queued: the reordering
//! is meant for heavy scenes, and light ones keep the game's order.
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
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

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
/// The row's tasks (48 bytes each, in the order they were made): a task's
/// number is its place here.
const TASKS: usize = 0x9C3_BE60;
const TASK: usize = 48;
/// How far above the lowest task left in the ring a task taken first may be
/// numbered: less than the 64 places the lists are handed on through.
const REACH: usize = 60;
/// The reserve of command chunks (`u32`), and what it is set to at a row's
/// start: more than a row can take.
const RESERVE: usize = 0x9C3_D7EC;
const MOST_RESERVE: u32 = 1 << 20;
/// The first call of a row: the dealing out of its chunk shares.
const ROW_CALL: usize = 0x43C_3A45;
const ROW: usize = 0x07D_1550;
/// `LARP_SUBRENDER_LPT_MIN_DRAWS`' default.
const MIN_DRAWS: u32 = 6000;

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
        // On by default since 1.4: unset (or `1`/`on`) starts the four heaviest render phases first, a
        // count starts that many (up to 16), `all` orders every phase. `0` or `off` keeps the game's order.
        let Ok(text) = std::env::var("LARP_SUBRENDER_LPT") else {
            return Mode::TopN(4);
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

/// `LARP_SUBRENDER_LPT_MIN_DRAWS` (unset: [`MIN_DRAWS`]; `0`: always).
fn min_draws() -> u32 {
    static MIN: OnceLock<u32> = OnceLock::new();
    *MIN.get_or_init(|| min_draws_from(std::env::var("LARP_SUBRENDER_LPT_MIN_DRAWS").ok().as_deref()))
}

fn min_draws_from(text: Option<&str>) -> u32 {
    let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) else {
        return MIN_DRAWS;
    };
    text.parse().unwrap_or_else(|_| {
        tracing::warn!("subrender LPT: LARP_SUBRENDER_LPT_MIN_DRAWS={text} is not a number; {MIN_DRAWS}");
        MIN_DRAWS
    })
}

/// Whether a frame of `draws` (0: not measured yet) is light, below `min`.
fn light(draws: u32, min: u32) -> bool {
    min > 0 && draws < min
}

static BASE: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    /// Where the dealing out of a row's shares returns to.
    static DEALING: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
/// The stub it returns to instead ([`dealt`]).
static DEALT: AtomicUsize = AtomicUsize::new(0);
/// Batches left as queued: light frames, and tasks not where the row's are.
static LEFT_LIGHT: AtomicUsize = AtomicUsize::new(0);
static LEFT_ODD: AtomicUsize = AtomicUsize::new(0);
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
    if light(larp_hle::frame_draws(), min_draws()) {
        LEFT_LIGHT.fetch_add(1, Ordering::Relaxed);
    } else {
        // SAFETY: the ring's lock is held and the workers are not woken.
        unsafe { reorder(base, mode()) };
    }
    flush();
    report();
    locked
}

/// (A row starts: before its shares of the chunks are dealt out.) The
/// dealing returns to [`dealt`].
unsafe extern "C" fn row(regs: *mut larp_loader::callhook::Regs) {
    // SAFETY: the thunk's saved registers; `ret` is the return address, which
    // the stub takes.
    let regs = unsafe { &mut *regs };
    DEALING.set(regs.ret);
    regs.ret = DEALT.load(Ordering::Relaxed) as u64;
}

/// (A row's shares are dealt out; no task of it is made yet.) The reserve
/// raised, so tasks taken ahead of their turn do not wait on it.
unsafe extern "C" fn dealt(_rax: u64, slot: *mut u64) {
    // SAFETY: the stub's slot for the return address.
    unsafe { *slot = DEALING.get() };
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the title's reserve word, which its own code changes with
    // interlocked steps.
    unsafe { &*((base + RESERVE) as *const AtomicU32) }.store(MOST_RESERVE, Ordering::Relaxed);
}

/// The order the queued tasks are taken in, as indices into `tasks` (weight,
/// number among the row's tasks; in the ring's order): `promote` times the
/// heaviest (weight above 0; the first of equals) among those numbered fewer
/// than `reach` above the lowest left, otherwise the first left in the ring's
/// order that is in reach. Returns how many were written to `out`.
fn plan(tasks: &[(u16, usize)], mut promote: usize, reach: usize, out: &mut [usize]) -> usize {
    let n = tasks.len().min(out.len()).min(128);
    let mut taken = [false; 128];
    for slot in out.iter_mut().take(n) {
        let lowest = (0..n).filter(|&j| !taken[j]).map(|j| tasks[j].1).min().unwrap_or(0);
        let reachable = |j: usize| !taken[j] && tasks[j].1 < lowest.saturating_add(reach);
        let mut pick: Option<usize> = None;
        if promote > 0 {
            for j in (0..n).filter(|&j| reachable(j) && tasks[j].0 > 0) {
                if pick.is_none_or(|p| tasks[j].0 > tasks[p].0) {
                    pick = Some(j);
                }
            }
            if pick.is_some() {
                promote -= 1;
            }
        }
        // The lowest left is always in reach.
        let Some(j) = pick.or_else(|| (0..n).find(|&j| reachable(j))) else {
            return 0;
        };
        taken[j] = true;
        *slot = j;
    }
    n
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
    // The queued tasks (a null, which sends a thread out of the row, keeps
    // its place): where each is in the ring, the task, its weight and number.
    let mut places = [0usize; 128];
    let mut ptrs = [0usize; 128];
    let mut tasks = [(0u16, 0usize); 128];
    let mut m = 0;
    for j in 0..count {
        let at = (read + 1 + j) % 128;
        // SAFETY: a ring entry; a task's first word is its phase, a phase's
        // first its dependency semaphore, +8 its function, +0x1c its id.
        let (ptr, w) = unsafe {
            let ptr = ring.add(at).read();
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
        if ptr == 0 {
            continue;
        }
        // A task's number: its place among the row's tasks. One elsewhere
        // (none should be) leaves the batch as queued.
        let Some(number) = task_number(base, ptr) else {
            LEFT_ODD.fetch_add(1, Ordering::Relaxed);
            return;
        };
        (places[m], ptrs[m], tasks[m]) = (at, ptr, (w, number));
        m += 1;
    }
    let promote = match mode {
        Mode::Off => return,
        Mode::All => usize::MAX,
        Mode::TopN(n) => n,
    };
    let mut order = [0usize; 128];
    if m <= 1 || plan(&tasks[..m], promote, REACH, &mut order) != m {
        return;
    }
    for k in 0..m {
        // SAFETY: as above.
        unsafe { ring.add(places[k]).write(ptrs[order[k]]) };
    }
}

/// A task's number among the row's tasks, from where it lies ([`TASKS`]).
fn task_number(base: usize, task: usize) -> Option<usize> {
    task.checked_sub(base + TASKS).filter(|at| at % TASK == 0).map(|at| at / TASK)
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

/// Hooks the row's first call (the dealing out of its chunk shares), whose
/// return then raises the reserve ([`row`], [`dealt`]).
///
/// # Safety
/// `base` is the mapped image and no title code runs yet.
unsafe fn raise_reserve(base: usize) -> anyhow::Result<()> {
    use larp_loader::callhook;
    DEALT.store(callhook::after_stub(dealt)?, Ordering::Relaxed);
    // SAFETY: the caller's; `redirect_call` checks the call is there first.
    unsafe { callhook::redirect_call(base + ROW_CALL, base + ROW, row) }
}

/// Every minute of batches: how many were left as queued, and why.
fn report() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_secs() + 1;
    let next = NEXT.load(Ordering::Relaxed);
    if now < next {
        return;
    }
    NEXT.store(now + 60, Ordering::Relaxed);
    if next == 0 {
        return;
    }
    tracing::info!(
        light = LEFT_LIGHT.load(Ordering::Relaxed),
        odd = LEFT_ODD.load(Ordering::Relaxed),
        draws_a_frame = larp_hle::frame_draws(),
        "subrender LPT: batches left as queued so far (light: under LARP_SUBRENDER_LPT_MIN_DRAWS; odd: a task not \
         among the row's)"
    );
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
            } else if let Err(e) = raise_reserve(base) {
                // Without the raised reserve tasks taken ahead of their turn can stall.
                tracing::warn!("subrender LPT: the row's reserve cannot be raised: {e}; scheduler off");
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
                    window = REACH,
                    reserve = MOST_RESERVE,
                    min_draws = min_draws(),
                    "subrender LPT: the heaviest independent render phases first (LARP_SUBRENDER_LPT, {mode:?}), \
                     within {REACH} task numbers of the lowest queued, the row's chunk reserve raised; batches left \
                     as queued below {} draws a frame (LARP_SUBRENDER_LPT_MIN_DRAWS)",
                    min_draws()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn order(tasks: &[(u16, usize)], promote: usize, reach: usize) -> Vec<usize> {
        let mut out = [0usize; 128];
        let n = plan(tasks, promote, reach, &mut out);
        assert_eq!(n, tasks.len());
        out[..n].iter().map(|&j| tasks[j].1).collect()
    }

    #[test]
    fn none_is_taken_far_above_the_lowest_left() {
        // GIMZZY's case: ten tasks, the later the longer, a reach of four numbers.
        let tasks: Vec<(u16, usize)> = (0..10).map(|n| (100 * n as u16, n)).collect();
        let got = order(&tasks, usize::MAX, 4);
        assert_eq!(got, [3, 2, 1, 0, 7, 6, 5, 4, 9, 8]);
        for (at, &n) in got.iter().enumerate() {
            // Every task four or more below it was taken before it.
            assert!((0..10).filter(|&m| m + 4 <= n).all(|m| got[..at].contains(&m)));
        }
        // All in reach: the longest first.
        assert_eq!(order(&tasks, usize::MAX, 48), [9, 8, 7, 6, 5, 4, 3, 2, 1, 0]);
    }

    #[test]
    fn top_n_moves_only_n_and_keeps_the_rest_in_order() {
        let tasks = [(0, 0), (10, 1), (0, 2), (230, 3), (0, 4), (135, 5), (120, 6)];
        assert_eq!(order(&tasks, 2, REACH), [3, 5, 0, 1, 2, 4, 6]);
        assert_eq!(order(&tasks, 0, REACH), [0, 1, 2, 3, 4, 5, 6], "nothing promoted: as queued");
        // Equal weights keep their order; weight 0 is never promoted.
        assert_eq!(order(&[(5, 0), (5, 1), (0, 2)], usize::MAX, REACH), [0, 1, 2]);
    }

    #[test]
    fn a_heavy_task_60_numbers_up_waits_for_its_turn() {
        // 70 queued tasks numbered 100..170; the heaviest is the last.
        let mut tasks: Vec<(u16, usize)> = (0..70).map(|n| (0, 100 + n)).collect();
        tasks[69].0 = 230;
        let got = order(&tasks, 4, REACH);
        let at = got.iter().position(|&n| n == 169).unwrap();
        // Taken only once every task 60 or more below it was.
        assert!((100..=109).all(|m| got[..at].contains(&m)), "{got:?}");
        assert_eq!(at, 10);
        // Within the window: first.
        let mut near = tasks.clone();
        near[69].0 = 0;
        near[30].0 = 230;
        assert_eq!(order(&near, 4, REACH)[0], 130);
    }

    #[test]
    fn task_numbers_come_from_the_row_array() {
        let base = 0x1_4000_0000;
        assert_eq!(task_number(base, base + TASKS), Some(0));
        assert_eq!(task_number(base, base + TASKS + 3 * TASK), Some(3));
        assert_eq!(task_number(base, base + TASKS + 3 * TASK + 8), None, "not a task's start");
        assert_eq!(task_number(base, base + TASKS - TASK), None, "before the array");
        assert_eq!(task_number(base, 0), None);
    }

    #[test]
    fn light_scenes_are_left_as_queued() {
        assert_eq!(min_draws_from(None), 6000);
        assert_eq!(min_draws_from(Some(" ")), 6000);
        assert_eq!(min_draws_from(Some("0")), 0);
        assert_eq!(min_draws_from(Some(" 8000 ")), 8000);
        assert_eq!(min_draws_from(Some("lots")), 6000);
        assert!(light(5000, 6000), "cRxw21's light scenes (~5k draws)");
        assert!(!light(7000, 6000), "and the heavy ones (7k-12.5k)");
        assert!(light(0, 6000), "not measured yet: as queued");
        assert!(!light(0, 0) && !light(5000, 0), "0: always reorder");
    }
}

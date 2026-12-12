//! Environment-variable feature flags for GPU CPU-overhead optimizations.
//! Every optimization defaults to ON; set `<FLAG>=0` or `<FLAG>=off` to
//! disable it for A/B testing without rebuilding.

use std::sync::OnceLock;

#[inline]
pub(crate) fn env_bool(cell: &OnceLock<bool>, var: &str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = std::env::var_os(var)
            .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"));
        tracing::info!(on, "perf: {label} ({var})");
        on
    })
}

#[inline]
pub(crate) fn fast_heap_tables() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_FAST_HEAP_TABLES", "fast heap table cache")
}

#[inline]
pub(crate) fn opt_copy_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_COPY_BATCH", "copy-upload batching & coalescing")
}

#[inline]
pub(crate) fn opt_view_mirror() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_VIEW_MIRROR", "descriptor view mirror fast path")
}

#[inline]
pub(crate) fn opt_list_reuse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_LIST_REUSE", "command-list reset/recycle fast path")
}

#[inline]
pub(crate) fn opt_release_held() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_OPT_RELEASE_HELD",
        "non-blocking release_held + bounded COM reaper",
    )
}

/// `LARP_PRESENT_FAST` (on by default; `=0` or `off` turns it off): the present's own list,
/// which holds none of the title's work, goes to the graphics queue the short way
/// (`crate::host` `presentfast`; ExzoTikStyle, larpcity/larp #1448, as dilih-stable 1.4 has it).
#[inline]
pub(crate) fn present_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_PRESENT_FAST", "the present's own list sent the short way")
}

/// Whether an opt-in switch is on: `1`, `on` or `true` (trimmed).
fn opt_in(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(str::trim)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true"))
}

fn env_opt_in(cell: &OnceLock<bool>, var: &str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = opt_in(std::env::var_os(var).as_deref());
        if on {
            tracing::info!("perf: {label} ({var})");
        }
        on
    })
}

// Ports from other larp forks (GPL-3.0-or-later), each off by default for one A/B.

/// `LARP_LAZY_TOUCH=1`: a flight's [`crate::host`] `Touch` (what its lists touch, for the
/// other host queue's order) is made only when the other queue asks, or at once when that
/// queue has flights in the air; the declared ranges gathered once, by a map (ExzoTikStyle,
/// larpcity #1447).
pub(crate) fn lazy_touch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_LAZY_TOUCH", "cross-queue touch made only when asked (LARP_LAZY_TOUCH)")
}

/// `LARP_PAGE_SENDS=1`: after its first send, a CPU-written buffer object's close sends only
/// the 4 KiB pages that changed (`crate::shadow`, luannzin's port-gellhorn 0.8.4;
/// molodayamama, larpcity #3900).
pub(crate) fn page_sends() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_PAGE_SENDS", "buffer objects send only their changed pages (LARP_PAGE_SENDS)")
}

/// `LARP_EARLY_COPY_KICK=1` (off by default): large waiting uploads go to the
/// copy queue at the start of a submission, so the bus copies while the CPU
/// prepares the rest of it (`Host::early_copy_send`).
pub(crate) fn early_copy_kick() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_EARLY_COPY_KICK", "early copy-queue kick ahead of submission prep")
}

/// `LARP_COPY_QUEUE_HIGH_PRIO=1` (off by default): the copy queue made at
/// high priority (normal if the driver refuses).
pub(crate) fn copy_queue_high_prio() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_COPY_QUEUE_HIGH_PRIO", "high-priority copy queue")
}

/// `LARP_DIRECT_COPY_KB=<kb>|all` in bytes (0, off, by default; `all` is
/// `u64::MAX`; anything unreadable is off).
fn parse_direct_copy_limit(value: Option<&std::ffi::OsStr>) -> u64 {
    match value.and_then(|v| v.to_str()).map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("all") || v.eq_ignore_ascii_case("max") => u64::MAX,
        Some(v) => v.parse::<u64>().map_or(0, |kb| kb.saturating_mul(1024)),
        None => 0,
    }
}

/// `LARP_DIRECT_COPY_KB` (off by default): a submission's uploads of at most
/// this many bytes are copied on the graphics queue itself, with no wait for
/// the copy queue (`Host::small_and_heap_send`).
pub(crate) fn direct_copy_limit_bytes() -> u64 {
    static LIMIT: OnceLock<u64> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let bytes = parse_direct_copy_limit(std::env::var_os("LARP_DIRECT_COPY_KB").as_deref());
        if bytes != 0 {
            tracing::info!(kb = bytes / 1024, "perf: uploads copied on the graphics queue (LARP_DIRECT_COPY_KB)");
        }
        bytes
    })
}

// From NoneNameDev/SomeRandomGame (GPL-3.0-or-later), each off by default for A/B.

/// `LARP_FUSED_COMPOSITE=1`: a stretched base plane and one interface plane in one draw (`crate::planes`).
pub(crate) fn fused_composite() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_FUSED_COMPOSITE", "base plane and interface plane in one draw")
}

/// `LARP_SUBMIT_LEAN=1`: `card_before`'s declared ranges found by a map, no per-list vectors after the send.
pub(crate) fn submit_lean() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_SUBMIT_LEAN", "submit path without per-copy searches and per-list vectors")
}

/// `LARP_HEAPFEED_COALESCE=1`: a fed heap upload right after the last one grows its copy (`crate::heapfeed`).
pub(crate) fn heapfeed_coalesce() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_HEAPFEED_COALESCE", "adjacent fed heap uploads in one copy")
}

/// `LARP_PICKS_SAME=1`: the heap buffer pass leaves a slot that resolved as before in place (`crate::draw`).
pub(crate) fn picks_same() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_PICKS_SAME", "unchanged picked buffer slots left in place")
}

/// `LARP_FG_PACE_SMOOTH=1`: frame generation's interval 3/4 history, 1/4 the last step, held to 8-67 ms.
pub(crate) fn fg_pace_smooth() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_FG_PACE_SMOOTH", "frame generation interval smoothed 75/25, 8-67 ms")
}

/// `LARP_PRECISE_WAIT=1`: frame waits and frame generation's pacer end by [`precise_sleep`] (to 1.5 ms
/// short by the coarse wait, then [`wait_until`]; `LARP_SHORT_SPIN=0`: a 1.5 ms spin).
pub(crate) fn precise_wait() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_PRECISE_WAIT", "frame waits sleep then spin the last 1.5 ms")
}

// From PR #272 (uwutaube, with the community authors named at each), each off by default for A/B.

/// `LARP_SUBMIT_TRIMS=1`: what submissions let go of goes to the reaper thread in batches (one entry
/// a send, not one an object), the reaper's room 256 MB / 256 batches at normal priority, larger
/// upload arenas (32 MB, pieces to 16 MB), small texture uploads cut from the list's scratch
/// chunks, and allocator leases dropped outside their lock (PR #272 "Wave 16").
pub(crate) fn submit_trims() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_SUBMIT_TRIMS", "batched retirements, larger arenas, fewer upload buffers")
}

/// `LARP_COPY_PARALLEL=1`: a large run of disjoint copy-queue copies is recorded on up to four
/// threads, each on a list of its own (`crate::host::copyrec`; PR #272 "Wave 15").
pub(crate) fn copy_parallel() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_COPY_PARALLEL", "copy-queue copies recorded on four threads")
}

/// `LARP_OPT_SKIP_UNTOUCHED_LISTS=1`: a title list with nothing recorded (no work, barrier, query
/// or step) is left out of its submission (Logan, larpcity/larp #1230).
pub(crate) fn skip_untouched_lists() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_OPT_SKIP_UNTOUCHED_LISTS", "untouched title lists left out of submissions")
}

/// `LARP_EARLY_COPY_SIGNAL=1`: the copy queue's fence is signalled right after a submission's
/// small and heap copies, so the copies start while the rest is prepared (larpcity/larp #1161).
pub(crate) fn early_copy_signal() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_EARLY_COPY_SIGNAL", "copy queue signalled right after the small copies")
}

/// `LARP_UNMAP_AFTER_COPIES=1`: tile unmaps of reserved buffers wait for every copy-queue write
/// sent so far (vanya890, larpcity/larp #2378).
pub(crate) fn unmap_after_copies() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_UNMAP_AFTER_COPIES", "tile unmaps behind the copy queue's writes")
}

/// `LARP_DRAW_DEDUP=1`: a draw's state set again as it stands is not sent again (topology,
/// viewports, scissors, blend factor, stencil reference, depth bounds, shading rate, vertex and
/// index buffers: larpcity/larp #1557), root constants send only the words that changed
/// (gamingwithhomie #1065), and a list's draws skip refreshes they already asked for under the
/// same refresh key (PR #272).
pub(crate) fn draw_dedup() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_DRAW_DEDUP", "draw state and refreshes sent again only when changed")
}

/// `LARP_INDIRECT_CLAMP_FAST=1`: the indirect clamp's compute pass charges a group whose records
/// all fit in one step and counts its diagnostics per group (eyyun, larpcity/larp #1477).
pub(crate) fn indirect_clamp_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_INDIRECT_CLAMP_FAST", "indirect clamp charges whole groups at once")
}

/// `LARP_BIG_CARD_COPIES=1`: host copies of title buffers in the card's memory up to 4 GiB (from
/// 1 GiB) and mapped windows up to 8 GiB (from 4 GiB), still under the card budget (PR #272, for
/// 16-24 GB cards).
pub(crate) fn big_card_copies() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_BIG_CARD_COPIES", "more title copies and windows in the card's memory")
}

/// `LARP_SWEEP_BEHIND=1`: the sweep of idle host copies runs behind flights, with no settle every 5 s.
pub(crate) fn sweep_behind() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_SWEEP_BEHIND", "idle copies swept behind flights, no settle")
}

/// `LARP_WATCH_INDEX=1`: the heap buffer pass finds the watched ranges a change meets in an ordered
/// index, not by asking every range (`crate::draw`'s `Watches`; Dan's Nerr fork, GPL-3.0-or-later).
pub(crate) fn watch_index() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_WATCH_INDEX", "watched ranges of the heap buffer pass looked up in an index")
}

/// `LARP_RELAY_PRIORITY=1`: the thread that lands flights and frame generation's pacer above normal priority.
pub(crate) fn raise_if_relay_priority() {
    static ON: OnceLock<bool> = OnceLock::new();
    if env_opt_in(&ON, "LARP_RELAY_PRIORITY", "flight landing and frame pacing threads above normal") {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
        // SAFETY: a plain call on the calling thread.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
    }
}

/// `LARP_SHORT_SPIN` (on; `=0` the waits as up to 1.2.4): the paced waits
/// ([`precise_sleep`], the frame cap's) sleep to [`SHORT_TAIL`] short of
/// their time and yield the processor for the rest ([`wait_until`]), instead
/// of spinning the last 1.5 ms: with frame generation that was a spin before
/// every picture shown, a third of a processor at 240 a second, taken from
/// the title's threads (its audio among them) on a busy CPU.
pub(crate) fn short_spin() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_SHORT_SPIN", "paced waits sleep to 0.25 ms short, then yield")
}

/// What [`wait_until`] does not sleep of a wait: std's sleep is a
/// high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`,
/// Rust 1.75 on), which wakes within about this.
pub(crate) const SHORT_TAIL: std::time::Duration = std::time::Duration::from_micros(250);

/// How much of a wait with `left` to go [`wait_until`] sleeps.
fn sleep_part(left: std::time::Duration) -> std::time::Duration {
    left.saturating_sub(SHORT_TAIL)
}

/// Sleeps to [`SHORT_TAIL`] short of `due`, then yields until it: a thread
/// ready on this processor runs in the tail where a spin held it.
pub(crate) fn wait_until(due: std::time::Instant) {
    let sleep = sleep_part(due.saturating_duration_since(std::time::Instant::now()));
    if !sleep.is_zero() {
        std::thread::sleep(sleep);
    }
    while std::time::Instant::now() < due {
        std::thread::yield_now();
    }
}

/// Sleeps until 1.5 ms before `dur` is up, yields to 0.25 ms before, then
/// spins; with [`short_spin`], [`wait_until`].
pub(crate) fn precise_sleep(dur: std::time::Duration) {
    use std::time::{Duration, Instant};
    const SPIN_LEAD: Duration = Duration::from_micros(1500);
    const YIELD_LEAD: Duration = Duration::from_micros(250);
    let target = Instant::now() + dur;
    if short_spin() {
        return wait_until(target);
    }
    if dur > SPIN_LEAD {
        std::thread::sleep(dur - SPIN_LEAD);
    }
    while let Some(left) = target.checked_duration_since(Instant::now()) {
        if left > YIELD_LEAD {
            std::thread::yield_now();
        } else {
            std::hint::spin_loop();
        }
    }
}

/// [`precise_sleep`] with [`precise_wait`], else a plain sleep.
pub(crate) fn frame_sleep(dur: std::time::Duration) {
    if precise_wait() { precise_sleep(dur) } else { std::thread::sleep(dur) }
}

#[cfg(test)]
mod tests {
    use super::{opt_in, parse_direct_copy_limit};

    #[test]
    fn wait_until_sleeps_all_but_the_tail() {
        use std::time::Duration;
        let ms = Duration::from_millis;
        assert_eq!(super::sleep_part(ms(3)), Duration::from_micros(2750));
        // Inside the tail (or past the time): no sleep, only yields.
        assert_eq!(super::sleep_part(Duration::from_micros(200)), Duration::ZERO);
        assert_eq!(super::sleep_part(Duration::ZERO), Duration::ZERO);
        let due = std::time::Instant::now() + ms(3);
        super::wait_until(due);
        assert!(std::time::Instant::now() >= due);
    }

    #[test]
    fn precise_sleep_waits_at_least_its_time() {
        let d = std::time::Duration::from_millis(3);
        let t = std::time::Instant::now();
        super::precise_sleep(d);
        assert!(t.elapsed() >= d);
    }
    use std::ffi::OsStr;

    #[test]
    fn direct_copy_limit_is_off_unless_given() {
        let p = |v: &str| parse_direct_copy_limit(Some(OsStr::new(v)));
        assert_eq!(parse_direct_copy_limit(None), 0);
        assert_eq!((p(""), p("0"), p(" off "), p("garbage")), (0, 0, 0, 0));
        assert_eq!((p("256"), p(" 1024 ")), (256 << 10, 1024 << 10));
        assert_eq!((p("all"), p("MAX")), (u64::MAX, u64::MAX));
    }

    #[test]
    fn opt_in_switches_need_a_yes() {
        assert!(!opt_in(None) && !opt_in(Some(OsStr::new("0"))) && !opt_in(Some(OsStr::new("off"))));
        assert!(opt_in(Some(OsStr::new(" 1 "))) && opt_in(Some(OsStr::new("ON"))) && opt_in(Some(OsStr::new("true"))));
    }
}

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

/// `LARP_HEAPFEED_COALESCE=1`: a fed heap upload right after the last one grows its copy (`crate::heapfeed`).
pub(crate) fn heapfeed_coalesce() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_opt_in(&ON, "LARP_HEAPFEED_COALESCE", "adjacent fed heap uploads in one copy")
}

// From PR #272 (uwutaube, with the community authors named at each), each off by default for A/B.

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

/// `LARP_SHORT_SPIN` (on; `=0` the wait as up to 1.2.4): the frame cap's
/// paced wait sleeps to [`SHORT_TAIL`] short of its time and yields the
/// processor for the rest ([`wait_until`]), instead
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

//! `LARP_PIPELINES_CAP` (off by default): a bound on the host pipelines held
//! for draws, whatever the PC's RAM, by least recently used.
//!
//! [`super::pressure`] gives idle pipelines back only when the PC is short of
//! memory (commit 85% of its limit, or private bytes 70% of the RAM). On a
//! PC with much RAM that point may never come, so they pile up for the run.
//! And one released and asked for again joined the
//! general pipelines (`super::note_back`), never released again, in this run
//! or the next (`chunk-general.txt`).
//!
//! With the switch, every [`EVERY_SECS`] s on the chunks' thread, while more
//! graphics pipelines a draw asked for are held made than the cap, the least
//! recently used are released down to [`target`] (a tenth under the cap), at
//! most [`BATCH`] a pass, through the pressure release's machinery
//! (`make::release_oldest`: dropped 300 frames later, past any draw; an ask
//! after that waits for it to be made again from its blob, the draw is not
//! skipped):
//!
//! 1. first, those not in the general set, unused [`IDLE_SECS`] s or more and
//!    with no known cell within the pressure release's radius (150 m on foot,
//!    250 m in a vehicle: past the far ring, so the chunks make them ahead
//!    again before the player gets there);
//! 2. then, if still over, general ones too, unused [`GENERAL_IDLE_SECS`] s or
//!    more (these are not made ahead by place: an ask waits for its blob).
//!
//! And one released and asked for again does not join the general set: it
//! may be released again once it goes unused (`super::note_back`).
//!
//! Never released, as under pressure: compute pipelines, those whose loss
//! would last (bakes), quad mask variants. So the cap is a bound on what can
//! go: with more of those held, or everything held recently used or near, the
//! count stays over it (said once, as a warning).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// `LARP_PIPELINES_CAP=1`: this many.
pub(crate) const DEFAULT_CAP: usize = 20_000;
/// The least cap taken (a lower one would release the set a place draws with).
pub(crate) const MIN_CAP: usize = 2_000;
/// Unused this long before a release by the cap, non-general and general.
const IDLE_SECS: f64 = 120.0;
const GENERAL_IDLE_SECS: f64 = 300.0;
/// Most released per pass, and the passes' spacing.
const BATCH: usize = 2048;
const EVERY_SECS: u64 = 30;
/// One host pipeline's size, about, KB (as [`super::pressure`]'s estimate).
const EST_KB: u64 = 134;

/// `LARP_PIPELINES_CAP`: unset, empty, `0`, `off`, `false` off; `1`, `on`,
/// `true` [`DEFAULT_CAP`]; `<n>` n pipelines; `<n>mb` about n MB of them (at
/// [`EST_KB`] each). At least [`MIN_CAP`]. Anything else: off (`Err`, said).
pub(crate) fn parse_cap(v: Option<&str>) -> Result<Option<usize>, ()> {
    let Some(v) = v.map(|v| v.trim().to_ascii_lowercase()) else { return Ok(None) };
    let n = match v.as_str() {
        "" | "0" | "off" | "false" => return Ok(None),
        "1" | "on" | "true" => DEFAULT_CAP,
        _ => match v.strip_suffix("mb") {
            Some(mb) => {
                let mb: u64 = mb.trim().parse().map_err(|_| ())?;
                usize::try_from(mb.saturating_mul(1024) / EST_KB).unwrap_or(usize::MAX)
            }
            None => v.parse().map_err(|_| ())?,
        },
    };
    Ok(Some(n.max(MIN_CAP)))
}

/// The cap, if the switch is on (read once).
pub(crate) fn cap() -> Option<usize> {
    static CAP: OnceLock<Option<usize>> = OnceLock::new();
    *CAP.get_or_init(|| {
        let raw = std::env::var("LARP_PIPELINES_CAP").ok();
        match parse_cap(raw.as_deref()) {
            Ok(Some(n)) => {
                tracing::info!(
                    cap = n,
                    target = target(n),
                    est_mb = n as u64 * EST_KB / 1024,
                    idle_s = IDLE_SECS,
                    general_idle_s = GENERAL_IDLE_SECS,
                    "LARP_PIPELINES_CAP: host pipelines held for draws are bounded; past the cap the least recently \
                     used are released (made again from their blobs when asked)"
                );
                Some(n)
            }
            Ok(None) => None,
            Err(()) => {
                tracing::warn!(value = raw.as_deref().unwrap_or(""), "LARP_PIPELINES_CAP: not a number, `<n>mb` nor 1: off");
                None
            }
        }
    })
}

/// Whether the cap is on.
pub(crate) fn on() -> bool {
    cap().is_some()
}

/// What a pass over the cap releases down to: a tenth under it.
pub(crate) fn target(cap: usize) -> usize {
    cap - cap / 10
}

/// How many a pass releases with `held` held: down to the target once over
/// the cap, at most [`BATCH`]; none at or under the cap.
pub(crate) fn to_release(held: usize, cap: usize) -> usize {
    if held <= cap { 0 } else { (held - target(cap)).min(BATCH) }
}

static RELEASED: AtomicU64 = AtomicU64::new(0);
static RELEASED_GENERAL: AtomicU64 = AtomicU64::new(0);
static PASSES_OVER: AtomicU64 = AtomicU64::new(0);
static OVER: AtomicBool = AtomicBool::new(false);
static STUCK_SAID: AtomicBool = AtomicBool::new(false);
static HELD: AtomicU64 = AtomicU64::new(0);

struct State {
    t0: Instant,
    samples: VecDeque<(f64, u64)>,
    last_pass: Option<Instant>,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

/// A look from the chunks' thread (every few seconds, the player at `p`).
pub(super) fn pass(p: [f32; 3], car: bool) {
    let Some(cap) = cap() else { return };
    let now = Instant::now();
    let (cutoff, general_cutoff) = {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let st = st.get_or_insert_with(|| State { t0: now, samples: VecDeque::new(), last_pass: None });
        let now_s = now.duration_since(st.t0).as_secs_f64();
        st.samples.push_back((now_s, crate::frame::current()));
        while st.samples.front().is_some_and(|(t, _)| *t < now_s - GENERAL_IDLE_SECS - 120.0) {
            st.samples.pop_front();
        }
        if st.last_pass.is_some_and(|at| now.duration_since(at) < Duration::from_secs(EVERY_SECS)) {
            return;
        }
        st.last_pass = Some(now);
        (
            super::pressure::frame_before(&st.samples, now_s, IDLE_SECS),
            super::pressure::frame_before(&st.samples, now_s, GENERAL_IDLE_SECS),
        )
    };
    let held = super::super::make::held_for_draws();
    HELD.store(held as u64, Relaxed);
    let want = to_release(held, cap);
    say_over(want > 0, held, cap);
    if want == 0 {
        return;
    }
    PASSES_OVER.fetch_add(1, Relaxed);
    // Nothing to make one again from without the blobs on disk.
    if super::super::blobs::dir().is_none() {
        say_stuck(held, cap, "no pipeline cache folder: nothing to make one again from");
        return;
    }
    let mut released = match cutoff {
        Some(cutoff) => release(p, car, cutoff, want, false),
        None => Vec::new(),
    };
    let first = released.len();
    if let Some(cutoff) = general_cutoff
        && released.len() < want
    {
        released.extend(release(p, car, cutoff, want - released.len(), true));
    }
    let n = released.len() as u64;
    if n == 0 {
        // (Under five minutes of looks, nothing is idle long enough yet.)
        if cutoff.is_some() {
            say_stuck(held, cap, "every pipeline held is used lately or near, or cannot be released");
        }
        return;
    }
    RELEASED.fetch_add(n, Relaxed);
    RELEASED_GENERAL.fetch_add(n - first as u64, Relaxed);
    if let Some(ahead) = super::AHEAD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        for key in &released {
            ahead.remove(key);
        }
    }
}

/// Releases up to `max` held pipelines last used in frame `cutoff` or
/// before, oldest first, with no known cell within the pressure release's
/// radius; `general` whether the general set's may go (else they are kept).
fn release(p: [f32; 3], car: bool, cutoff: u64, max: usize, general_too: bool) -> Vec<String> {
    let radius = if car { super::pressure::KEEP_CAR_M } else { super::pressure::KEEP_FOOT_M };
    let general = if general_too { Default::default() } else { super::with_general(|g| g.keys.clone()) };
    let atlas_near = super::atlas::get().map(|a| (a, a.within(p, radius)));
    let in_atlas = |key: &str| atlas_near.as_ref().and_then(|(a, near)| a.wants(key, near));
    let run = |lib: Option<&super::Library>| {
        let mut keep = |key: &str| -> bool {
            if general.contains(key) {
                return true;
            }
            let cells = lib.and_then(|lib| lib.key_cells.get(key));
            in_atlas(key) == Some(true) || cells.is_some_and(|c| super::within(c, p, radius))
        };
        super::super::make::release_oldest(&mut keep, cutoff, max)
    };
    match super::with_library(|lib| run(Some(&*lib))) {
        Some(released) => released,
        None => run(None),
    }
}

/// One INFO line when the count goes over the cap, and one when it is back under.
fn say_over(over: bool, held: usize, cap: usize) {
    if OVER.swap(over, Relaxed) != over {
        tracing::info!(
            held,
            cap,
            target = target(cap),
            released_total = RELEASED.load(Relaxed),
            "LARP_PIPELINES_CAP: host pipelines held {}",
            if over { "over the cap: the least recently used are released" } else { "back under the cap" }
        );
    }
}

/// A pass over the cap that could release nothing: said once a run.
fn say_stuck(held: usize, cap: usize, why: &str) {
    if !STUCK_SAID.swap(true, Relaxed) {
        tracing::warn!(held, cap, why, "LARP_PIPELINES_CAP: over the cap and nothing released (said once)");
    }
}

/// For the memory watch's summary (`super::release_note`): empty with the switch off.
pub(crate) fn note() -> String {
    let Some(cap) = cap() else { return String::new() };
    let released = RELEASED.load(Relaxed);
    format!(
        "; cap (LARP_PIPELINES_CAP={cap}): held {} at the last look, released {released} (about {} MB; general {}), \
         passes over the cap {}",
        HELD.load(Relaxed),
        released * EST_KB / 1024,
        RELEASED_GENERAL.load(Relaxed),
        PASSES_OVER.load(Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_off_unless_set_and_reads_counts_and_mb() {
        assert_eq!(parse_cap(None), Ok(None));
        for off in ["", " 0 ", "off", "FALSE"] {
            assert_eq!(parse_cap(Some(off)), Ok(None), "{off:?}");
        }
        assert_eq!(parse_cap(Some("1")), Ok(Some(DEFAULT_CAP)));
        assert_eq!(parse_cap(Some("on")), Ok(Some(DEFAULT_CAP)));
        assert_eq!(parse_cap(Some("30000")), Ok(Some(30_000)));
        assert_eq!(parse_cap(Some("10")), Ok(Some(MIN_CAP)), "at least the least cap");
        // 4 GB at 134 KB each.
        assert_eq!(parse_cap(Some("4096MB")), Ok(Some(4096 * 1024 / 134)));
        assert_eq!(parse_cap(Some("1mb")), Ok(Some(MIN_CAP)));
        assert_eq!(parse_cap(Some("lots")), Err(()));
        assert_eq!(parse_cap(Some("-5")), Err(()));
        assert_eq!(parse_cap(Some("xmb")), Err(()));
    }

    #[test]
    fn a_pass_releases_down_to_a_tenth_under_the_cap_in_batches() {
        assert_eq!(target(20_000), 18_000);
        assert_eq!(to_release(0, 20_000), 0);
        assert_eq!(to_release(20_000, 20_000), 0, "at the cap: nothing");
        assert_eq!(to_release(20_001, 20_000), 2_001, "over it: down to the target");
        assert_eq!(to_release(95_000, 20_000), BATCH, "at most a batch a pass");
        assert_eq!(to_release(2_100, MIN_CAP), 2_100 - target(MIN_CAP));
    }
}

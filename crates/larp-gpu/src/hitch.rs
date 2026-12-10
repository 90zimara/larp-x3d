//! Hitches: a time between the title's presents of [`threshold`] or more
//! is said in the log with what the layer did meanwhile, so that a stutter
//! can be put down to its cause. Parts of the layer that can take the
//! render or a title thread a long while note what they did ([`note`]: a
//! DLSS or frame generation feature made, a pipeline waited for, the
//! title's upscaler context made); a hitch line names the notes made within
//! it, and says plainly when there were none (then the time was the
//! title's own, or the card's, or a stall the layer has no note for).
//!
//! `LARP_HITCH_MS` sets the threshold (50 by default, a long frame; 0 turns
//! it off). With no hitch a present costs one compare (and one flag load).
//! At most [`PER_WINDOW`] hitch lines are written in a second; the others of
//! that second are counted and said in one line when it ends ([`Fold`]).
//!
//! Ported from larp-frontier v2026.12.07.RC1 (hitch.rs), GPL-3.0.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Notes kept, at most.
const KEPT: usize = 256;

static NOTES: Mutex<VecDeque<(Instant, String)>> = Mutex::new(VecDeque::new());
static HITCHES: AtomicU64 = AtomicU64::new(0);
static FOLD: Mutex<Fold> = Mutex::new(Fold { from: None, said: 0, folded: 0, longest: Duration::ZERO });
/// Whether [`FOLD`] holds folded hitches to say when their second ends.
static FOLDED: AtomicBool = AtomicBool::new(false);

/// Hitch lines written in full in one window, at most.
const PER_WINDOW: u32 = 5;
const WINDOW: Duration = Duration::from_secs(1);

/// The rate limit: a window starts at a hitch; its first [`PER_WINDOW`]
/// hitches are said in full, the rest counted, with the longest.
struct Fold {
    from: Option<Instant>,
    said: u32,
    folded: u32,
    longest: Duration,
}

impl Fold {
    /// Ends the window when `now` is past it: the hitches folded in it and
    /// the longest of them, if any.
    fn close(&mut self, now: Instant) -> Option<(u32, Duration)> {
        let from = self.from?;
        if now.saturating_duration_since(from) < WINDOW {
            return None;
        }
        let out = (self.folded > 0).then_some((self.folded, self.longest));
        *self = Fold { from: None, said: 0, folded: 0, longest: Duration::ZERO };
        out
    }

    /// A hitch of `gap` at `now` (after [`Fold::close`]): whether to say it
    /// in full; if not, it is counted.
    fn hitch(&mut self, now: Instant, gap: Duration) -> bool {
        self.from.get_or_insert(now);
        if self.said < PER_WINDOW {
            self.said += 1;
            return true;
        }
        self.folded += 1;
        self.longest = self.longest.max(gap);
        false
    }
}

/// The threshold, read once.
fn threshold() -> Option<Duration> {
    static AT: std::sync::OnceLock<Option<Duration>> = std::sync::OnceLock::new();
    *AT.get_or_init(|| {
        let ms = std::env::var("LARP_HITCH_MS").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(50);
        (ms > 0).then(|| Duration::from_millis(ms))
    })
}

/// Notes that the layer did `what` (taking `took`, when known) now.
pub(crate) fn note(what: &str, took: Option<Duration>) {
    if threshold().is_none() {
        return;
    }
    let text = match took {
        Some(t) => format!("{what} ({} ms)", t.as_millis()),
        None => what.to_owned(),
    };
    let mut notes = NOTES.lock().unwrap_or_else(|e| e.into_inner());
    if notes.len() == KEPT {
        notes.pop_front();
    }
    notes.push_back((Instant::now(), text));
}

/// The present at `now` came `gap` after the one before: a hitch when the
/// gap is at least the threshold. Called by the frame meter.
pub(crate) fn presented(now: Instant, gap: Duration) {
    let Some(at) = threshold() else { return };
    if gap < at {
        if FOLDED.load(Relaxed) {
            say_folded(fold(now, None).0, at);
        }
        return;
    }
    let (closed, full) = fold(now, Some(gap));
    say_folded(closed, at);
    let since = now.checked_sub(gap).unwrap_or(now);
    let from = since.checked_sub(Duration::from_millis(5)).unwrap_or(since);
    let what: Vec<String> = {
        let mut notes = NOTES.lock().unwrap_or_else(|e| e.into_inner());
        let within: Vec<String> = notes
            .iter()
            .filter(|(t, _)| *t >= from)
            .map(|(t, w)| format!("+{} ms {w}", t.saturating_duration_since(since).as_millis()))
            .collect();
        notes.retain(|(t, _)| *t > now);
        within
    };
    let n = HITCHES.fetch_add(1, Relaxed) + 1;
    if !full {
        return;
    }
    let frame = crate::frame::current();
    if what.is_empty() {
        tracing::warn!(
            ms = gap.as_millis() as u64,
            frame,
            hitch = n,
            "hitch: no present for this long, and the layer noted nothing it did meanwhile (the title's own work, \
             the card, or loading)"
        );
    } else {
        tracing::warn!(
            ms = gap.as_millis() as u64,
            frame,
            hitch = n,
            "hitch: no present for this long; meanwhile: {}",
            what.join("; ")
        );
    }
}

/// Closes [`FOLD`]'s window if `now` is past it, then takes in the hitch
/// of `gap`, if one: the closed window's folds, and whether to say the hitch.
fn fold(now: Instant, gap: Option<Duration>) -> (Option<(u32, Duration)>, bool) {
    let mut fold = FOLD.lock().unwrap_or_else(|e| e.into_inner());
    let closed = fold.close(now);
    let full = gap.is_some_and(|gap| fold.hitch(now, gap));
    FOLDED.store(fold.folded > 0, Relaxed);
    (closed, full)
}

/// The line for a window's folded hitches ([`Fold::close`]), if any.
fn say_folded(closed: Option<(u32, Duration)>, at: Duration) {
    let Some((folded, longest)) = closed else { return };
    tracing::warn!(
        folded,
        longest_ms = longest.as_millis() as u64,
        "hitch: ... and {folded} more over {} ms in the last 1 s, longest {} ms",
        at.as_millis(),
        longest.as_millis()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hitches_past_five_a_second_fold_into_one_line() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut f = Fold { from: None, said: 0, folded: 0, longest: Duration::ZERO };
        let said: Vec<bool> = (0..9u64).map(|i| f.hitch(t0 + ms(i * 60), ms(50 + i * 10))).collect();
        assert_eq!(said, [true, true, true, true, true, false, false, false, false]);
        assert_eq!(f.close(t0 + ms(999)), None, "the second is not over");
        assert_eq!(f.close(t0 + ms(1000)), Some((4, ms(130))));
        // A new second says its first five again; one with none folded says nothing at its end.
        assert!(f.hitch(t0 + ms(1500), ms(60)));
        assert_eq!(f.close(t0 + ms(2600)), None);
        assert_eq!(f.from, None);
    }
}

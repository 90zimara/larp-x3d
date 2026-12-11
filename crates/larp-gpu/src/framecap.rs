//! The layer's frame cap and frame pacing, both off by default.
//!
//! `frame_cap` (settings.ini, F10's Display page; `LARP_FRAME_CAP`): `off`
//! (the default: the game's own frame rate setting alone), `auto` (just
//! under the monitor's refresh, `refresh - refresh * refresh / 3600`: 240 Hz
//! 224, 144 Hz 138.24, 120 Hz 116, so a screen of variable refresh stays in
//! its range), or a number of pictures a second (30 to 360). The cap counts
//! what the screen shows: with frame generation the game's own frames are
//! held to the cap over the pictures shown for each. The presents are held
//! to it here ([`pace`]): sleep to 0.25 ms short of the time, then yield
//! (`LARP_SHORT_SPIN=0`: sleep to 1.5 ms short, then spin, as up to 1.2.4).
//!
//! `frame_pacing` (`LARP_FRAME_PACING`): `smooth` (the default since 1.3) or `cap` (the cap
//! alone, the default up to the 1.3 playtest). `smooth`: the game's quicker
//! frames are held to about the time it lately takes, so they come at a more
//! even rate rather than alternately quick and slow. Bounded ([`Bounded`]):
//! every 30 frames the limit becomes the time 60 of 100 of the last 120 took,
//! never more than [`MARGIN`] over their median, and at every frame never more
//! than [`MARGIN`] over the median of the last 16: a hitch or a burst of slow
//! frames does not raise it, and it falls with the frames at once. Up to 1.3
//! (`LARP_PACING_FIX=0`, only to compare) it followed the 90th percentile, up
//! to a fifth over the median, rose at once and fell a fifth every 120
//! frames: on a 1.3 playtest drive it held 42 % of the 5 s windows above the
//! game's own time and sat at its 20 fps floor for 10 s after a change of the
//! upscaler's mode (109 of 160 "hitches" were its 50 ms waits). It works with
//! a cap or without one. Smooth pacing follows the frames the layer presents
//! itself (no frame generation, or Streamline's and Skodar's); with the
//! layer's own frame generation (NGX, FSR, MVFG) only the cap holds.
//!
//! From cuddlyblanket/larp-frontier (70710131f, 9eda4bcbe, 3e28436d7,
//! b5214a66d). Theirs gives the cap to Reflex's own limit where Reflex is
//! on; here the presents are always paced.
//! shortcut: no Reflex frame limit (it waits before the game's tick, no
//! latency added). Not for smooth pacing: the driver's sleep cannot be told
//! from the time the game takes (Reflex sleeps there for the card anyway), so
//! a limit learnt from frames it holds would ratchet up on itself, the fault
//! the waits taken off below fixed; and NVAPI, Streamline and Skodar would
//! each need the mode given again at every change. The bounded limit keeps
//! the wait on a present to a few ms.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The monitor's refresh now (`crate::monitor`'s, else the primary one's),
/// Hz (0: not known).
fn refresh_hz() -> u32 {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let device: Option<Vec<u16>> = crate::monitor::chosen_device().map(|d| d.encode_utf16().chain(std::iter::once(0)).collect());
    let name = device.as_ref().map_or(windows::core::PCWSTR::null(), |d| windows::core::PCWSTR(d.as_ptr()));
    // SAFETY: a structure of the size it names; a NUL-ended device name, or
    // none: the primary display's current settings.
    let ok = unsafe { EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode) };
    // (0 and 1 are "the hardware's default".)
    if ok.as_bool() && mode.dmDisplayFrequency > 1 { mode.dmDisplayFrequency } else { 0 }
}

/// `refresh - refresh * (refresh / 3600)`.
fn under_refresh(refresh: f64) -> f64 {
    refresh - refresh * (refresh / 3600.0)
}

/// What a `frame_cap` text asks for: `None` off, `Some(None)` auto, else a
/// number of pictures a second; `Err` for a text it does not take.
fn parse_cap(text: &str) -> Result<Option<Option<f64>>, ()> {
    match text.trim().to_ascii_lowercase().as_str() {
        "" | "off" | "0" | "none" => Ok(None),
        "auto" => Ok(Some(None)),
        n => match n.parse::<f64>() {
            Ok(cap) if (30.0..=360.0).contains(&cap) => Ok(Some(Some(cap))),
            _ => Err(()),
        },
    }
}

/// The settings file's choices (`larp_hle::settings`), given at its load,
/// before the first present; the variables win.
static ASKED_CAP: Mutex<Option<String>> = Mutex::new(None);
/// Smooth by default since the 1.3 playtest (owner: "frametime pacing should be on by default").
static ASKED_SMOOTH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The settings file's `frame_cap`, as its text (`None`: off).
pub fn ask_cap(text: Option<String>) {
    *ASKED_CAP.lock().unwrap_or_else(|e| e.into_inner()) = text;
}

/// The settings file's `frame_pacing`: smooth or not (smooth unless the file says `cap`).
pub fn ask_smooth(on: bool) {
    ASKED_SMOOTH.store(on, Relaxed);
}

/// The cap in pictures shown a second (0: none), found once.
fn cap_fps() -> f64 {
    static CAP: OnceLock<f64> = OnceLock::new();
    *CAP.get_or_init(|| {
        let asked = std::env::var("LARP_FRAME_CAP")
            .ok()
            .or_else(|| ASKED_CAP.lock().unwrap_or_else(|e| e.into_inner()).clone())
            .unwrap_or_default();
        match parse_cap(&asked) {
            Ok(None) => 0.0,
            Ok(Some(None)) => match refresh_hz() {
                0 => {
                    tracing::warn!("frame cap: auto, but the monitor's refresh is not known; no cap");
                    0.0
                }
                hz => {
                    let cap = under_refresh(f64::from(hz));
                    tracing::info!(refresh_hz = hz, cap = format_args!("{cap:.2}"), "frame cap: auto, just under the monitor's refresh");
                    cap
                }
            },
            Ok(Some(Some(cap))) => {
                tracing::info!(cap, "frame cap: pictures shown a second");
                cap
            }
            Err(()) => {
                tracing::warn!(value = asked.trim(), "frame cap: off, auto or 30 to 360 (LARP_FRAME_CAP); no cap");
                0.0
            }
        }
    })
}

/// Whether smooth pacing is asked for (`LARP_FRAME_PACING=smooth`, or the file's).
fn smooth_asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = match std::env::var("LARP_FRAME_PACING") {
            Ok(v) => !v.trim().eq_ignore_ascii_case("cap"),
            Err(_) => ASKED_SMOOTH.load(Relaxed),
        };
        if !on {
            tracing::info!("frame pacing: cap, the presents held to the frame cap alone (if any)");
        } else if fix_on() {
            tracing::info!(
                "frame pacing: smooth (fixed), the game's frames held to the time they have lately taken; with the layer's own frame generation (NGX, FSR, MVFG) the cap alone"
            );
        } else {
            tracing::info!("frame pacing: smooth (as up to 1.3, LARP_PACING_FIX=0), the game's frames held to the time they have lately taken");
        }
        on
    })
}

/// `LARP_PACING_FIX` (on; `=0` smooth pacing as up to 1.3, only to compare):
/// with the layer's own frame generation smooth pacing stands aside (the cap
/// alone holds), as this file's doc says it does.
fn fix_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PACING_FIX").map_or(true, |v| v.trim() != "0"))
}

/// The layer's own frame generation (NGX, FSR, MVFG) runs: its presents are
/// the pictures, and the game's frames never come to [`pace`] as such.
fn own_generation() -> bool {
    crate::dlssfg::running().is_some() && !(crate::streamline::active() || crate::skodar::ready())
}

/// Set while the layer's own frame generation ran: smooth pacing starts
/// again from nothing at the game's next frame [`pace`] sees.
static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The pictures the screen shows for each of the game's frames now.
fn shown_each() -> u32 {
    if crate::dlssfg::running().is_some() { crate::dlssfg::generated_each() + 1 } else { 1 }
}

/// Smooth pacing's least time between the game's frames, microseconds (0: none yet).
static SMOOTH_US: AtomicU32 = AtomicU32::new(0);

/// The least time between the game's frames, microseconds (0: none).
fn frame_interval_us() -> u32 {
    let cap = cap_fps();
    let base = if cap <= 0.0 { 0 } else { (1_000_000.0 * f64::from(shown_each()) / cap).round() as u32 };
    let own = fix_on() && own_generation();
    if own {
        RESTART.store(true, Relaxed);
    }
    interval_with(base, SMOOTH_US.load(Relaxed), own)
}

/// The least time between the game's frames from the cap's `base` and
/// smooth pacing's `smooth` (microseconds): the cap alone while the layer's
/// own frame generation runs (`own_generation`). Up to 1.3 smooth pacing
/// held there too, at the limit it had when generation began (its frames no
/// longer came to [`frame_took`]): every picture waited for half a frozen
/// limit (a 1.3 playtest log: the game at 22-25 fps with 2x NGX against
/// 24-30 just before, frames alternately 14 ms longer and shorter).
fn interval_with(base: u32, smooth: u32, own_generation: bool) -> u32 {
    if own_generation { base } else { base.max(smooth) }
}

/// Smooth pacing's next limit, from the last limit `now` (0: none yet), the
/// 90th percentile `p90` of the game's own recent frame times (the pacing's
/// waits taken off), and how many looks there were: up at once when the frames
/// are clearly slower (5 %), down to them when clearly quicker (a fifth a look
/// at most), down 3 % every fourth look while they keep to it; never slower
/// than 20 frames a second.
fn smooth_next(now: u32, p90: u32, looks: u32) -> u32 {
    let want = f64::from(p90) * 1.03;
    let next = if now == 0 || f64::from(p90) > f64::from(now) * 1.05 {
        want as u32
    } else if want < f64::from(now) * 0.97 {
        // Clearly quicker (after a loading screen's slow frames): down to them, a fifth a look at most.
        want.max(f64::from(now) * 0.8) as u32
    } else if looks.is_multiple_of(4) && f64::from(p90) <= f64::from(now) * 1.01 {
        (f64::from(now) * 0.97) as u32
    } else {
        now
    };
    next.min(50_000)
}

/// The frame time smooth pacing follows: the 90th percentile `p90`, but never
/// more than a fifth over the median `median` (both microseconds). Uneven
/// frames (a slower PC, the zoomed-out map, streaming hitches) put the 90th
/// percentile far above most frames; held to it, every frame waited for the
/// slowest tenth and slower PCs sat at the 20 fps floor (1.3 playtest reports:
/// a 20.0 fps flat line on an 8 GB laptop, 30 fps on the map; `cap` fixed both).
fn held_p90(p90: u32, median: u32) -> u32 {
    let most = (f64::from(median) * 1.2 / 1.03) as u32;
    p90.min(most.max(median))
}

/// How far over the game's recent median frame time the bounded limit may
/// hold it: 3 %.
const MARGIN: f64 = 0.03;
/// The frame times the bounded limit looks at, how many it bounds it by at
/// every frame, and how often it looks.
const WINDOW: usize = 120;
const SHORT: usize = 16;
const LOOK: u32 = 30;
/// Frame times over this (loads, hitches) are not counted.
const COUNTED_US: u32 = 250_000;
/// Never a limit slower than 20 frames a second.
const SLOWEST_US: u32 = 50_000;

fn over(us: u32) -> u32 {
    (f64::from(us) * (1.0 + MARGIN)) as u32
}

fn median(times: impl Iterator<Item = u32>) -> u32 {
    let mut sorted: Vec<u32> = times.collect();
    sorted.sort_unstable();
    sorted.get(sorted.len() / 2).copied().unwrap_or(0)
}

/// Smooth pacing's limit, bounded by what the game takes now
/// (`LARP_PACING_FIX`, on).
struct Bounded {
    /// The game's own last frame times (but those over [`COUNTED_US`]).
    recent: VecDeque<u32>,
    since_look: u32,
    /// The limit at the last look (0: none yet).
    target: u32,
}

impl Bounded {
    const fn new() -> Self {
        Self { recent: VecDeque::new(), since_look: 0, target: 0 }
    }

    /// A game frame took `us` of its own: the limit now, microseconds (0: none).
    fn took(&mut self, us: u32) -> u32 {
        if us > COUNTED_US {
            return self.limit();
        }
        if self.recent.len() == WINDOW {
            self.recent.pop_front();
        }
        self.recent.push_back(us);
        self.since_look += 1;
        if self.since_look >= LOOK {
            self.since_look = 0;
            let mut sorted: Vec<u32> = self.recent.iter().copied().collect();
            sorted.sort_unstable();
            let middle = sorted[sorted.len() / 2];
            // The time 60 of 100 took: slower frames (a hitch, a burst) move neither.
            self.target = sorted[sorted.len() * 6 / 10].min(over(middle));
        }
        self.limit()
    }

    /// The last look's limit, never more than [`MARGIN`] over the median of
    /// the last [`SHORT`] frames.
    fn limit(&self) -> u32 {
        if self.target == 0 {
            return 0;
        }
        let lately = median(self.recent.iter().rev().take(SHORT).copied());
        self.target.min(over(lately)).min(SLOWEST_US)
    }
}

static BOUNDED: Mutex<Bounded> = Mutex::new(Bounded::new());

/// The time [`pace`] waited since the game's last frame, microseconds: taken off
/// that frame's time, so smooth pacing follows the game's own frame time and not
/// its own limit (measuring the limit ratcheted it up to the 20 fps floor, with or
/// without frame generation: a player's report on 1.2.4.2).
static WAITED_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A game frame took `gap` (between its presents): every 120 frames, the
/// last 120 (but loads and hitches over 250 ms) move the smooth limit.
/// The last 120 frame times, frames since the last look, and looks.
static RECENT: Mutex<(VecDeque<u32>, u32, u32)> = Mutex::new((VecDeque::new(), 0, 0));

/// Smooth pacing from nothing (after the layer's own frame generation ran).
fn restart() {
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    *recent = (VecDeque::new(), 0, 0);
    drop(recent);
    *BOUNDED.lock().unwrap_or_else(|e| e.into_inner()) = Bounded::new();
    SMOOTH_US.store(0, Relaxed);
    WAITED_US.store(0, Relaxed);
}

fn frame_took(gap: Duration) {
    let us = gap.as_micros().min(u128::from(u32::MAX)) as u32;
    if fix_on() {
        let next = BOUNDED.lock().unwrap_or_else(|e| e.into_inner()).took(us);
        SMOOTH_US.store(next, Relaxed);
        return;
    }
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    if us <= 250_000 {
        if recent.0.len() == 120 {
            recent.0.pop_front();
        }
        recent.0.push_back(us);
    }
    recent.1 += 1;
    if recent.1 < 120 || recent.0.len() < 120 {
        return;
    }
    recent.1 = 0;
    recent.2 += 1;
    let looks = recent.2;
    let mut sorted: Vec<u32> = recent.0.iter().copied().collect();
    drop(recent);
    sorted.sort_unstable();
    let p90 = held_p90(sorted[sorted.len() * 9 / 10], sorted[sorted.len() / 2]);
    let now = SMOOTH_US.load(Relaxed);
    let next = smooth_next(now, p90, looks);
    if next != now {
        SMOOTH_US.store(next, Relaxed);
        tracing::debug!(interval_us = next, p90_us = p90, "frame pacing: the game's frames held to this");
    }
}

/// Before a present: waits until the cap (and smooth pacing) allows it.
/// `all_pictures`: the present is all of a game frame's pictures
/// (Streamline's or Skodar's swap chain with frame generation), else one
/// picture. `game_frame`: the present ends one of the game's frames (the
/// layer's own present of it, not a generated picture's).
pub(crate) fn pace(all_pictures: bool, game_frame: bool) {
    if cap_fps() <= 0.0 && !smooth_asked() {
        return;
    }
    let _zone = larp_tracy::zone!("frame cap: wait");
    static LAST_GAME: Mutex<Option<Instant>> = Mutex::new(None);
    if game_frame && smooth_asked() {
        let now = Instant::now();
        // After the layer's own frame generation: its pictures' waits and the
        // time since the game's last frame came here are not this frame's.
        let fresh = RESTART.swap(false, Relaxed);
        if fresh {
            restart();
        }
        let waited = Duration::from_micros(WAITED_US.swap(0, Relaxed));
        if let Some(last) = LAST_GAME.lock().unwrap_or_else(|e| e.into_inner()).replace(now)
            && !fresh
        {
            frame_took((now - last).saturating_sub(waited));
        }
    }
    let frame = frame_interval_us();
    let interval = u64::from(if all_pictures { frame } else { frame / shown_each().max(1) });
    if interval == 0 {
        note(0, frame);
        return;
    }
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let step = Duration::from_micros(interval);
    let due = due_at(*next, now, step);
    let mut waited = 0;
    if due > now && crate::perf_flags::short_spin() {
        crate::perf_flags::wait_until(due);
        waited = Instant::now().saturating_duration_since(now).as_micros().min(u128::from(u32::MAX)) as u64;
        WAITED_US.fetch_add(waited, Relaxed);
    } else if due > now {
        let coarse = Duration::from_micros(1500);
        if due - now > coarse {
            std::thread::sleep(due - now - coarse);
        }
        while Instant::now() < due {
            std::hint::spin_loop();
        }
        waited = Instant::now().saturating_duration_since(now).as_micros().min(u128::from(u32::MAX)) as u64;
        WAITED_US.fetch_add(waited, Relaxed);
    }
    *next = Some(due + step);
    drop(next);
    note(waited, frame);
}

/// When a present made `now` is due, its time having been `next` (none
/// yet): behind by more than a `step` (a load, a hitch), now.
fn due_at(next: Option<Instant>, now: Instant, step: Duration) -> Instant {
    match next {
        Some(due) if due + step > now => due,
        _ => now,
    }
}

/// Since the last line: presents paced, those held, their waits in all and
/// the longest (microseconds).
struct Held {
    since: Option<Instant>,
    presents: u64,
    held: u64,
    held_us: u64,
    longest_us: u64,
}

/// A present waited `waited_us` (0: not held) with the game's frames held to
/// `frame_us`; a line every 10 s at most, never one a frame.
fn note(waited_us: u64, frame_us: u32) {
    static HELD: Mutex<Held> = Mutex::new(Held { since: None, presents: 0, held: 0, held_us: 0, longest_us: 0 });
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let since = *held.since.get_or_insert(now);
    held.presents += 1;
    if waited_us > 0 {
        held.held += 1;
        held.held_us += waited_us;
        held.longest_us = held.longest_us.max(waited_us);
    }
    let span = now - since;
    if span < Duration::from_secs(10) {
        return;
    }
    let line = std::mem::replace(&mut *held, Held { since: Some(now), presents: 0, held: 0, held_us: 0, longest_us: 0 });
    drop(held);
    tracing::info!(
        "frame pacing, the last {:.1} s: {} of {} presents held, {:.1} ms in all, {:.2} ms on average of those held, the longest {:.1} ms; the game's frames held to {:.1} ms now (smooth {:.1} ms)",
        span.as_secs_f64(),
        line.held,
        line.presents,
        line.held_us as f64 / 1e3,
        line.held_us as f64 / 1e3 / line.held.max(1) as f64,
        line.longest_us as f64 / 1e3,
        f64::from(frame_us) / 1e3,
        f64::from(SMOOTH_US.load(Relaxed)) / 1e3,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_is_just_under_the_refresh() {
        assert!((under_refresh(240.0) - 224.0).abs() < 1e-9);
        assert!((under_refresh(144.0) - 138.24).abs() < 1e-9);
        assert!((under_refresh(120.0) - 116.0).abs() < 1e-9);
        assert!((under_refresh(60.0) - 59.0).abs() < 1e-9);
    }

    #[test]
    fn cap_texts() {
        assert_eq!(parse_cap("off"), Ok(None));
        assert_eq!(parse_cap(""), Ok(None));
        assert_eq!(parse_cap(" Auto "), Ok(Some(None)));
        assert_eq!(parse_cap("141"), Ok(Some(Some(141.0))));
        assert_eq!(parse_cap("10"), Err(()));
        assert_eq!(parse_cap("fast"), Err(()));
    }

    #[test]
    fn smooth_pacing_follows_at_most_a_fifth_over_the_median() {
        // Even frames: the 90th percentile as before.
        assert_eq!(held_p90(17_000, 16_600), 17_000);
        // Uneven frames (median 30 ms, slowest tenth 49 ms): held near 1.2 x the median, not the 50 ms floor.
        let held = held_p90(49_000, 30_000);
        assert!(held < 35_000 && held > 34_000, "{held}");
        assert!(f64::from(smooth_next(0, held, 1)) <= 30_000.0 * 1.2 + 1.0);
        // Never below the median itself.
        assert_eq!(held_p90(10_000, 20_000), 10_000);
    }

    /// Feeds `times` to a bounded limit; at every frame the limit is never
    /// more than [`MARGIN`] over the median of the last [`SHORT`] counted
    /// frames, nor over 50 ms. Returns the limits.
    fn feed(bounded: &mut Bounded, times: &[u32]) -> Vec<u32> {
        times
            .iter()
            .map(|&us| {
                let limit = bounded.took(us);
                let lately = median(bounded.recent.iter().rev().take(SHORT).copied());
                assert!(limit <= over(lately), "held to {limit} us with the last frames' median {lately} us");
                assert!(limit <= SLOWEST_US);
                limit
            })
            .collect()
    }

    /// A repeatable spread of frame times around `mid` (+- `spread`).
    fn jitter(n: usize, mid: u32, spread: u32, seed: u32) -> Vec<u32> {
        let mut x = seed.max(1);
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                mid - spread + x % (2 * spread + 1)
            })
            .collect()
    }

    #[test]
    fn bounded_even_frames_held_to_them() {
        let mut b = Bounded::new();
        let limits = feed(&mut b, &jitter(600, 33_000, 500, 7));
        // Nothing before the first look, then about the frames' own time.
        assert_eq!(limits[0], 0);
        let last = *limits.last().unwrap();
        assert!((32_500..=33_000 * 103 / 100).contains(&last), "{last}");
    }

    #[test]
    fn bounded_isolated_hitches_do_not_raise_it() {
        let mut b = Bounded::new();
        let mut times = jitter(900, 33_000, 3_000, 11);
        for (i, t) in times.iter_mut().enumerate() {
            // One frame in 15 takes 60-120 ms, one in 200 is a 400 ms load.
            if i % 15 == 7 {
                *t = 60_000 + (i as u32 % 7) * 10_000;
            }
            if i % 200 == 99 {
                *t = 400_000;
            }
        }
        let limits = feed(&mut b, &times);
        let most = limits.iter().copied().max().unwrap();
        // Never near the 50 ms floor; never above the frames' median and 3 %.
        assert!(most <= over(36_000), "{most}");
    }

    #[test]
    fn bounded_falls_at_once_after_a_slow_burst() {
        // A change of the upscaler's mode: 90 frames at 48-52 ms, then 30-36 ms again.
        let mut b = Bounded::new();
        let mut times = jitter(240, 33_000, 3_000, 3);
        times.extend(jitter(90, 50_000, 2_000, 5));
        times.extend(jitter(300, 33_000, 3_000, 9));
        let limits = feed(&mut b, &times);
        // Ten frames after the burst ends: back to the quick frames' time.
        let after = limits[240 + 90 + 10];
        assert!(after <= over(36_000), "{after}");
        // The old limit, on the same frames, sat at 50 ms for seconds.
        let mut old = 0;
        let mut held_long = 0;
        for i in 0..times.len() {
            if (i + 1) % 120 == 0 {
                let mut sorted = times[i + 1 - 120..=i].to_vec();
                sorted.sort_unstable();
                old = smooth_next(old, held_p90(sorted[108], sorted[60]), (i as u32 + 1) / 120);
            }
            if i > 340 && old > 40_000 {
                held_long += 1;
            }
        }
        assert!(held_long > 0, "the old limit was expected to stay high after the burst");
    }

    #[test]
    fn bounded_follows_a_slower_regime_without_holding_over_it() {
        // 25 ms frames, then 33 ms ones (out of a tunnel into the city), and back.
        let mut b = Bounded::new();
        let mut times = jitter(300, 25_000, 2_000, 13);
        times.extend(jitter(300, 33_000, 3_000, 17));
        times.extend(jitter(300, 25_000, 2_000, 19));
        let limits = feed(&mut b, &times);
        assert!(limits[599] >= 30_000, "{}", limits[599]);
        assert!(limits[899] <= over(27_000), "{}", limits[899]);
    }

    #[test]
    fn bounded_costs_little_average_frame_rate() {
        // A drive: 30-36 ms frames, one in eight 8 ms slower. Each frame is
        // ready its own time after the last present and waits as [`pace`]
        // has it; its own time (the wait taken off) goes to the limit.
        let mut times = jitter(6_000, 33_000, 3_000, 31);
        for (i, t) in times.iter_mut().enumerate() {
            if i % 8 == 3 {
                *t += 8_000;
            }
        }
        let start = Instant::now();
        let mut b = Bounded::new();
        let (mut present, mut next, mut limit, mut waited) = (start, None, 0u32, Duration::ZERO);
        let mut most_held = Duration::ZERO;
        for &us in &times {
            let ready = present + Duration::from_micros(u64::from(us));
            let step = Duration::from_micros(u64::from(limit));
            let shown = if limit == 0 {
                ready
            } else {
                let due = due_at(next, ready, step);
                next = Some(due + step);
                due.max(ready)
            };
            waited += shown - ready;
            most_held = most_held.max(shown - ready);
            present = shown;
            limit = b.took(us);
        }
        let own: u64 = times.iter().map(|&t| u64::from(t)).sum();
        let lost = waited.as_micros() as f64 / own as f64;
        assert!(lost < 0.02, "{:.2} % of the frame rate lost", lost * 100.0);
        assert!(most_held < Duration::from_millis(12), "{most_held:?}");
    }

    #[test]
    fn bounded_restarts_after_own_frame_generation() {
        let mut b = Bounded::new();
        feed(&mut b, &jitter(300, 40_000, 2_000, 23));
        // While the layer's own generation runs smooth pacing stands aside...
        assert_eq!(interval_with(0, b.limit(), true), 0);
        // ...and afterwards it starts from nothing, then follows the new frames.
        b = Bounded::new();
        let limits = feed(&mut b, &jitter(120, 28_000, 2_000, 29));
        assert_eq!(limits[0], 0);
        assert!(limits[119] <= over(30_000), "{}", limits[119]);
    }

    #[test]
    fn own_frame_generation_holds_to_the_cap_alone() {
        // No frame generation (or Streamline's, Skodar's): the slower of the two.
        assert_eq!(interval_with(0, 40_000, false), 40_000);
        assert_eq!(interval_with(16_667, 12_000, false), 16_667);
        // The layer's own: the cap alone, whatever limit smooth pacing had.
        assert_eq!(interval_with(0, 40_000, true), 0);
        assert_eq!(interval_with(14_467, 40_000, true), 14_467);
    }

    #[test]
    fn smooth_limit_rises_at_once_and_falls_slowly() {
        // First look: the 90th percentile and 3 %.
        assert_eq!(smooth_next(0, 20_000, 1), 20_600);
        // Clearly slower frames: up at once.
        assert_eq!(smooth_next(20_000, 22_000, 2), 22_660);
        // Keeping to it: down 3 % only every fourth look.
        assert_eq!(smooth_next(20_000, 19_500, 3), 20_000);
        assert_eq!(smooth_next(20_000, 19_500, 4), 19_400);
        // Clearly quicker (after a loading screen held it at the 20 fps floor):
        // down to them, a fifth a look at most.
        assert_eq!(smooth_next(50_000, 15_000, 1), 40_000);
        assert_eq!(smooth_next(20_000, 18_000, 1), 18_540);
        // Never slower than 20 frames a second.
        assert_eq!(smooth_next(0, 80_000, 1), 50_000);
    }
}

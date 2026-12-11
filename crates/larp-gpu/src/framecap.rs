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
//! alone, the default up to the 1.3 playtest). `smooth`: the game's frames are held to the time 90 of 100 of its last
//! 120 frames took (and 3 % more), so they come at one even rate it can hold
//! rather than alternately quick and slow, which frame generation spreads
//! over its pictures as judder. It costs average frame rate where the game's
//! frames are uneven. It works with a cap or without one. Smooth pacing
//! follows the frames the layer presents itself (no frame generation, or
//! Streamline's and Skodar's); with the layer's own frame generation (NGX,
//! FSR, MVFG) only the cap holds.
//!
//! From cuddlyblanket/larp-frontier (70710131f, 9eda4bcbe, 3e28436d7,
//! b5214a66d). Theirs gives the cap to Reflex's own limit where Reflex is
//! on; here the presents are always paced.
//! shortcut: no Reflex frame limit (it waits before the game's tick, no
//! latency added); give `frame_interval_us` to NVAPI/Streamline if the cap
//! leaves A/B tests with a latency cost.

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
    SMOOTH_US.store(0, Relaxed);
    WAITED_US.store(0, Relaxed);
}

fn frame_took(gap: Duration) {
    let us = gap.as_micros().min(u128::from(u32::MAX)) as u32;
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
        return;
    }
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let step = Duration::from_micros(interval);
    let due = match *next {
        // Behind by more than a step (a load, a hitch): start again from now.
        Some(due) if due + step > now => due,
        _ => now,
    };
    if due > now && crate::perf_flags::short_spin() {
        crate::perf_flags::wait_until(due);
        WAITED_US.fetch_add(Instant::now().saturating_duration_since(now).as_micros().min(u128::from(u32::MAX)) as u64, Relaxed);
    } else if due > now {
        let coarse = Duration::from_micros(1500);
        if due - now > coarse {
            std::thread::sleep(due - now - coarse);
        }
        while Instant::now() < due {
            std::hint::spin_loop();
        }
        WAITED_US.fetch_add(Instant::now().saturating_duration_since(now).as_micros().min(u128::from(u32::MAX)) as u64, Relaxed);
    }
    *next = Some(due + step);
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

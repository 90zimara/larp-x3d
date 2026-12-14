//! The heartbeat (1.3: one player log explains a bug): [`FIRST`] after the
//! first frame in the world, then every [`EVERY`] (before the world: every
//! [`EVERY`] from the first present), one info line with the frames of that
//! stretch (average rate, the slowest hundredth as a rate, frames over 50 ms and the longest), the card's and
//! the process's memory at the memory watch's last look (`crate::memwatch`),
//! and the settings fingerprint (`larp_hle::settings`, said in the log when it
//! changes); and the shader cache's counts when the player first reaches the
//! world and every [`SHADERS_EVERY`] heartbeats after.
//!
//! Kept in a log at `LARP_LOG=warn` (`larp_core::logging::KEPT_AT_WARN`).
//!
//! Fed by the frame meter at each present ([`presented`]): an uncontended
//! lock and a push; the figures are made once per line.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Time between heartbeat lines.
const EVERY: Duration = Duration::from_secs(300);
/// Time from the first frame in the world to the first line after it.
const FIRST: Duration = Duration::from_secs(60);
/// Heartbeats between shader cache lines (10 minutes).
const SHADERS_EVERY: u32 = 2;
/// A long frame, µs.
const LONG_US: u32 = 50_000;
/// Gaps kept for one line, at most (5 minutes at 1000 frames a second).
const KEPT: usize = 300_000;

struct Beat {
    since: Instant,
    /// The times between presents since `since`, µs.
    gaps: Vec<u32>,
    beats: u32,
    world: bool,
    /// Lines written since the first frame in the world.
    world_beats: u32,
}

static BEAT: Mutex<Option<Beat>> = Mutex::new(None);
/// The settings fingerprint, `u64::MAX` before one is set.
static SETTINGS: AtomicU64 = AtomicU64::new(u64::MAX);

/// Sets the settings fingerprint the heartbeat names; true when it changed.
pub fn set_settings(fingerprint: u32) -> bool {
    SETTINGS.swap(u64::from(fingerprint), Relaxed) != u64::from(fingerprint)
}

/// The present at `now` came `gap` after the one before. Called by the frame meter.
pub(crate) fn presented(now: Instant, gap: Duration) {
    let mut guard = BEAT.lock().unwrap_or_else(|e| e.into_inner());
    let b = guard.get_or_insert_with(|| Beat { since: now, gaps: Vec::new(), beats: 0, world: false, world_beats: 0 });
    if b.gaps.len() < KEPT {
        b.gaps.push(gap.as_micros().min(u128::from(u32::MAX)) as u32);
    }
    if !b.world && crate::capture::in_world() {
        b.world = true;
        // The first stretch starts in the world: the loading screens' frames are not in it.
        b.since = now;
        b.gaps.clear();
        tracing::info!("{}", shader_line("at world entry"));
    }
    let took = now - b.since;
    if took < every(b.world, b.world_beats) {
        return;
    }
    let mut gaps = std::mem::take(&mut b.gaps);
    b.since = now;
    b.beats += 1;
    if b.world {
        b.world_beats += 1;
    }
    let shaders = b.beats.is_multiple_of(SHADERS_EVERY);
    let world = b.world;
    drop(guard);
    tracing::info!("{}", line(&mut gaps, took, world));
    if shaders {
        tracing::info!("{}", shader_line("every 10 min"));
    }
}

/// The stretch a heartbeat line covers: [`FIRST`] for the first line after
/// the first frame in the world (`world`, `world_beats` lines since), else
/// [`EVERY`].
fn every(world: bool, world_beats: u32) -> Duration {
    if world && world_beats == 0 { FIRST } else { EVERY }
}

/// The heartbeat's text for the gaps of a stretch of `took`.
fn line(gaps: &mut [u32], took: Duration, world: bool) -> String {
    let (low, long, longest) = frames(gaps);
    let fingerprint = SETTINGS.load(Relaxed);
    format!(
        "heartbeat: last {} s: {:.1} fps average, 1% low {:.1} fps, {long} frames over 50 ms (longest {} ms); {}; settings {}; {}",
        took.as_secs(),
        gaps.len() as f64 / took.as_secs_f64(),
        low,
        longest / 1000,
        match crate::memwatch::last() {
            Some([used, budget, private]) => {
                format!("card memory {} of {} MB, private {} MB", used >> 20, budget >> 20, private >> 20)
            }
            None => "memory not looked at yet".to_owned(),
        },
        if fingerprint == u64::MAX { "not read".to_owned() } else { format!("{fingerprint:08x}") },
        if world { "in the world" } else { "not in the world yet" },
    )
}

/// Of frame gaps (µs, reordered): the 1% low as a rate (the mean of the
/// slowest hundredth, as the performance panel has it), the count over
/// [`LONG_US`] and the longest.
fn frames(gaps: &mut [u32]) -> (f64, usize, u32) {
    if gaps.is_empty() {
        return (0.0, 0, 0);
    }
    let long = gaps.iter().filter(|&&g| g > LONG_US).count();
    let k = gaps.len().div_ceil(100);
    gaps.select_nth_unstable_by(k - 1, |a, b| b.cmp(a));
    let slowest = &gaps[..k];
    let mean = slowest.iter().map(|&g| u64::from(g)).sum::<u64>() as f64 / k as f64;
    let longest = slowest.iter().copied().max().unwrap_or(0);
    (if mean > 0.0 { 1e6 / mean } else { 0.0 }, long, longest)
}

fn shader_line(when: &str) -> String {
    let (hits, misses) = crate::shader_cache::counts();
    // (`LARP_SHADER_CACHE_KEEP`: translations kept in memory, the disk refusing them)
    let unkept = match crate::shader_cache::store_failures() {
        0 => String::new(),
        n => format!(", {n} not written (kept in memory)"),
    };
    format!(
        "shader cache ({when}): {hits} from the cache, {misses} translated{unkept}, {} failed; {} pipelines made",
        crate::pipeline::TRANSLATE_FAILED.load(Relaxed),
        crate::pipeline::created_total()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slowest_hundredth_and_long_frames() {
        let mut gaps: Vec<u32> = std::iter::repeat_n(10_000, 198).chain([60_000, 100_000]).collect();
        let (low, long, longest) = frames(&mut gaps);
        assert_eq!((long, longest), (2, 100_000));
        assert!((low - 1e6 / 80_000.0).abs() < 1e-6, "{low}");
        assert_eq!(frames(&mut []), (0.0, 0, 0));
    }

    /// The seconds after the first frame in the world of the first `n` lines.
    fn schedule(n: usize) -> Vec<u64> {
        let (mut at, mut beats) = (0, 0);
        (0..n)
            .map(|_| {
                at += every(true, beats).as_secs();
                beats += 1;
                at
            })
            .collect()
    }

    #[test]
    fn first_a_minute_into_the_world_then_every_5_minutes() {
        assert_eq!(schedule(4), [60, 360, 660, 960]);
        assert_eq!(every(false, 0), EVERY);
        assert_eq!(every(false, 7), EVERY);
    }

    #[test]
    fn the_line_says_what_it_has() {
        let mut gaps = vec![20_000u32; 100];
        let text = line(&mut gaps, Duration::from_secs(2), false);
        assert!(text.starts_with("heartbeat: last 2 s: 50.0 fps average, 1% low 50.0 fps, 0 frames over 50 ms (longest 20 ms);"), "{text}");
    }
}

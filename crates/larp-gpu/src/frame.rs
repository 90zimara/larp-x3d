//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);

struct Clock {
    start: Instant,
    /// The interval the title asked for (before `LARP_RATE_FLOOR`).
    asked: Duration,
    interval: Duration,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
/// `LARP_RATE_FLOOR`: the least interval, from the title's frame-rate cap,
/// microseconds (0: none).
static RATE_FLOOR_US: AtomicU64 = AtomicU64::new(0);

/// `LARP_RATE_FLOOR=1` (off by default): the clock never ticks faster than
/// the title's frame-rate cap (settings.ini `frame_rate`, the least step of
/// its game clock). At a cap of 40 the title can still ask for a sixtieth,
/// and in light scenes frames then come at 60 a second with game steps of
/// a fortieth: the game runs 1.5 times too fast. A longer interval asked
/// (a 30 a second cutscene at a cap of 60) is kept. Ported from funk-larp
/// c705f19 (finn, GPL-3.0).
pub fn set_rate_floor(fps: u32) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("LARP_RATE_FLOOR").is_some_and(|v| v == "1")) {
        return;
    }
    let floor_us = rate_floor_us(fps);
    if RATE_FLOOR_US.swap(floor_us, Ordering::Relaxed) == floor_us {
        return;
    }
    tracing::info!(fps, floor_us, "frame interval: the least interval follows the title's frame-rate cap (LARP_RATE_FLOOR)");
    let mut clock = clock();
    if let Some(c) = clock.as_mut()
        && floored(c.asked, floor_us) != c.interval
    {
        *c = Clock { start: Instant::now(), asked: c.asked, interval: floored(c.asked, floor_us), first: last_tick() };
    }
}

/// The least interval of a frame-rate cap of `fps`, microseconds (0: none).
fn rate_floor_us(fps: u32) -> u64 {
    match fps {
        0 => 0,
        60 => 16_667,
        30 => 33_333,
        n => 1_000_000 / u64::from(n),
    }
}

/// `asked`, at least `floor_us` microseconds.
fn floored(asked: Duration, floor_us: u64) -> Duration {
    asked.max(Duration::from_micros(floor_us))
}

/// The last tick a wait of any kind ended on.
fn last_tick() -> u64 {
    LAST.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0)
}
static FRAME: AtomicU64 = AtomicU64::new(0);
/// Under `LARP_EVEN_PACING`: when the last frame began ([`even_begin`]).
static LAST_BEGIN: Mutex<Option<Instant>> = Mutex::new(None);

/// `LARP_EVEN_PACING=1` (off by default), read once: a blocking origin wait
/// ends one interval after the last frame began instead of at once after a
/// late frame (no catching up in a burst). From VIda-LARP (Zelbrad), via
/// larp-frontier, CNF's larp source of 2026-12-07 and DelusionFix v1.6.0.
fn even_pacing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_EVEN_PACING").is_some_and(|v| v == "1"))
}

/// Under `LARP_EVEN_PACING`: when a frame due at `target` that begins `now`
/// counts as begun: its target where the sleep only overshot it (under
/// 2 ms), so the cadence holds; `now` after a missed start, which begins a
/// new cadence.
fn even_begin(target: Instant, now: Instant) -> Instant {
    if now.saturating_duration_since(target) < Duration::from_millis(2) { target } else { now }
}

fn last_begin() -> std::sync::MutexGuard<'static, Option<Instant>> {
    LAST_BEGIN.lock().unwrap_or_else(|e| e.into_inner())
}

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
///
/// The title takes `length` from a table of its two display modes (60 Hz:
/// 16667, 33333, 50000, 66667 us; 120 Hz: 8333 up), the shortest being the
/// mode's refresh: on its 60 Hz mode no frame-rate cap above 60 reaches the
/// clock. A cap above 60 from the settings ([`ask_frame_rate`]) shortens the
/// interval here (cuddlyblanket/larp-frontier 6a4495c).
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    TITLE_US.store(length, Ordering::Relaxed);
    restart_clock("asked by the title");
    S_OK
}

/// The interval the title last asked for, in microseconds (0: a sixtieth).
static TITLE_US: AtomicU32 = AtomicU32::new(0);
/// The settings' frame-rate cap, frames a second (0: the title's own).
static ASKED_FPS: AtomicU32 = AtomicU32::new(0);

/// The settings' frame-rate cap (`frame_rate`: settings.ini, F10, the
/// launcher; 0 at default), given at each apply of the title's settings: a
/// cap above 60 shortens the title's interval to it; 60 or less leaves the
/// title's interval as it is.
pub fn ask_frame_rate(fps: u32) {
    if ASKED_FPS.swap(fps, Ordering::Relaxed) != fps && clock().is_some() {
        restart_clock("frame-rate cap changed");
    }
}

/// The clock's interval for the title's `title_us` and a cap of `fps`: the
/// title's, or shorter for a cap above 60.
fn interval_for(title_us: u32, fps: u32) -> Duration {
    let title = match title_us {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    if fps > 60 { title.min(Duration::from_micros(1_000_000 / u64::from(fps))) } else { title }
}

/// A new interval, from now, after the last tick handed out: the title's (or a cap above 60's, [`interval_for`]),
/// then held to the frame-rate cap's floor (`LARP_RATE_FLOOR`, [`floored`]).
fn restart_clock(why: &str) {
    let title_us = TITLE_US.load(Ordering::Relaxed);
    let asked = interval_for(title_us, ASKED_FPS.load(Ordering::Relaxed));
    let interval = floored(asked, RATE_FLOOR_US.load(Ordering::Relaxed));
    let fps = 1.0 / interval.as_secs_f64();
    if interval == asked {
        tracing::info!(?interval, fps = format_args!("{fps:.1}"), title_us, "frame interval: {why}");
    } else {
        tracing::info!(?asked, ?interval, fps = format_args!("{fps:.1}"), title_us, "frame interval: {why}, held to its frame-rate cap (LARP_RATE_FLOOR)");
    }
    *clock() = Some(Clock {
        start: Instant::now(),
        asked,
        interval,
        first: last_tick(),
    });
    *last_begin() = None;
}

/// The clock's interval now (a sixtieth before the title set one).
fn clock_interval() -> Duration {
    clock().as_ref().map_or(SIXTIETH, |c| c.interval)
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Draws a frame over the last second (0 until a second was measured):
/// `host::meter`'s figure, for choices that depend on how heavy a scene is.
pub fn draws_per_frame() -> u32 {
    DRAWS_PER_FRAME.load(Ordering::Relaxed)
}

pub(crate) static DRAWS_PER_FRAME: AtomicU32 = AtomicU32::new(0);

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

/// The next tick after now and after the last one a wait for `kind` ended
/// on (an event happens once per tick: a wait woken a little early must not
/// let the next one end on the same tick), and how long until it.
fn next_tick(kind: u32) -> (u64, Duration) {
    let mut clock = clock();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        asked: SIXTIETH,
        interval: floored(SIXTIETH, RATE_FLOOR_US.load(Ordering::Relaxed)),
        first: 0,
    });
    let elapsed = c.start.elapsed().as_nanos();
    let interval = c.interval.as_nanos().max(1);
    let tick =
        (c.first + (elapsed / interval + 1) as u64).max(last(kind).load(Ordering::Relaxed) + 1);
    let at = u128::from(tick - c.first) * interval;
    (
        tick,
        Duration::from_nanos(at.saturating_sub(elapsed) as u64),
    )
}

/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. Ticks are absolute (start plus whole intervals), so
/// lateness never accumulates.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    larp_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let origin = kind == ORIGIN;
    let (mut tick, mut wait) = next_tick(kind);
    let limit = Duration::from_millis(u64::from(timeout_ms));
    let interval = clock_interval();
    // A poll: its time is up before the clock's next tick can come.
    let _timed = crate::framewaits::call(if limit < interval {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    // `LARP_EVEN_PACING`: a blocking origin wait ends one interval after the
    // last frame began (at once where that is past), not at the clock's tick.
    let target = (origin && limit >= interval && even_pacing()).then(|| {
        let target = last_begin().map_or_else(Instant::now, |begun| begun + interval);
        wait = target.saturating_duration_since(Instant::now());
        target
    });
    // A blocking wait for an event that has happened since the last wait
    // for it ended (a frame took longer than a tick) ends at once, on the
    // tick that passed: sleeping on to the next one cost 17 ms of every
    // 730 ms frame (one run: "2.0 frame waits sleeping 16.8 ms"). Polls (a
    // time-out shorter than a tick) answer as before.
    if target.is_none()
        && limit >= wait
        && tick > last(kind).load(Ordering::Relaxed) + 1
    {
        tick -= 1;
        wait = Duration::ZERO;
    }
    crate::framewaits::slept(wait.min(limit).as_micros() as u64);
    let hr = if wait > limit {
        crate::perf_flags::frame_sleep(limit);
        TIMEOUT
    } else {
        crate::perf_flags::frame_sleep(wait);
        last(kind).fetch_max(tick, Ordering::Relaxed);
        if let Some(target) = target {
            *last_begin() = Some(even_begin(target, Instant::now()));
        }
        S_OK
    };
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait.min(limit).as_micros() as u64);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if origin && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        // The title's frame as it begins one: the origin event's new token.
        larp_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::stall::start();
        crate::cpusample::start();
        crate::reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Device method: no statistics are kept, so none are returned.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

#[cfg(test)]
#[test]
fn even_pacing_keeps_the_cadence_through_overshoot_only() {
    let target = Instant::now();
    let late = |ms| target + Duration::from_micros(ms);
    assert_eq!(even_begin(target, target), target);
    assert_eq!(even_begin(target, late(1_500)), target); // timer overshoot: same cadence
    assert_eq!(even_begin(target, late(2_000)), late(2_000)); // a missed start: a new one
    assert_eq!(even_begin(late(1_000), target), late(1_000)); // woken early: still the target
}

#[cfg(test)]
#[test]
fn the_rate_floor_slows_a_sixtieth_to_the_cap_but_never_speeds_up() {
    let us = Duration::from_micros;
    assert_eq!(floored(SIXTIETH, rate_floor_us(40)), us(25_000)); // a sixtieth asked at a cap of 40
    assert_eq!(floored(SIXTIETH, rate_floor_us(30)), us(33_333));
    assert_eq!(floored(SIXTIETH, rate_floor_us(60)), SIXTIETH);
    assert_eq!(floored(us(33_333), rate_floor_us(60)), us(33_333)); // a 30 a second cutscene at a cap of 60
    assert_eq!(floored(SIXTIETH, rate_floor_us(0)), SIXTIETH);
}

#[cfg(test)]
#[test]
fn a_cap_above_60_shortens_the_titles_interval() {
    let us = |d: Duration| d.as_micros();
    assert_eq!(us(interval_for(16_667, 0)), 16_667); // at default: the title's
    assert_eq!(us(interval_for(33_333, 60)), 33_333); // 60 or less: the title's
    assert_eq!(us(interval_for(16_667, 120)), 8_333);
    assert_eq!(us(interval_for(16_667, 300)), 3_333);
    assert_eq!(us(interval_for(0, 0)), 16_667); // none asked yet: a sixtieth
    assert_eq!(us(interval_for(8_333, 90)), 8_333); // the title's shorter one stays
}

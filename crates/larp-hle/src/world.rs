//! The World page's options (`larp_game::settings::World`; Skodar's creative in-game tools
//! from his larp-dilih 1.2.2): the choices the menu or the settings file make, kept here for
//! `apps/larp` to take (`weather_pick`, in the title's weather update; `fov`, where the title
//! sets the camera's perspective), and the lines those give back for the menu. Every default
//! leaves the game's own.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use larp_game::settings::{DAY_LENGTHS, GAME_MINUTE_MS, HOLD_DEFAULT, HOLDS, SEASONS, TIMES, WEATHERS};

/// The chosen index of [`WEATHERS`] and of [`SEASONS`] (0 the game's own).
static WANT: AtomicUsize = AtomicUsize::new(0);
static SEASON: AtomicUsize = AtomicUsize::new(0);
/// Counts the weather and season choices made, so a choice made again is a new one: the
/// weather update does not set again a weather something else let go of until one is.
static ASKED: AtomicU32 = AtomicU32::new(0);
/// The minutes of play a chosen weather lasts ([`HOLDS`]).
static HOLD: AtomicU32 = AtomicU32::new(HOLD_DEFAULT);
/// The choice (`ASKED`) Clear weather gave back (u32::MAX none).
static RELEASED: AtomicU32 = AtomicU32::new(u32::MAX);
/// The chosen index of [`TIMES`] (0 the game's clock) and the count of time choices.
static TIME: AtomicUsize = AtomicUsize::new(0);
static TIME_ASKED: AtomicU32 = AtomicU32::new(0);
/// The game minute's length chosen in ms (0 the game's own).
static DAY: AtomicU32 = AtomicU32::new(0);
/// The field of view multiple, as f32 bits.
static FOV: AtomicU32 = AtomicU32::new(0x3F80_0000);

/// The lines for the menu: weather, time of day, day length, field of view.
pub enum Line {
    Weather,
    Time,
    Day,
    Fov,
}
static LINES: [Mutex<String>; 4] = [const { Mutex::new(String::new()) }; 4];

/// What `apps/larp` says it did, for the menu.
pub fn set_status(line: Line, text: String) {
    *LINES[line as usize].lock().unwrap_or_else(|e| e.into_inner()) = text;
}

pub fn status(line: Line) -> String {
    LINES[line as usize].lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn index(value: Option<f64>, len: usize) -> usize {
    value.map(|v| v as usize).filter(|&i| i < len).unwrap_or(0)
}

/// The weather option's value (`None`: the game's own); a new choice.
pub fn ask_weather(value: Option<f64>) {
    WANT.store(index(value, WEATHERS.len()), Ordering::Relaxed);
    ASKED.fetch_add(1, Ordering::Relaxed);
}

/// The season option's value (`None`: the game's own lookup); a new choice too.
pub fn ask_season(value: Option<f64>) {
    SEASON.store(index(value, SEASONS.len()), Ordering::Relaxed);
    ASKED.fetch_add(1, Ordering::Relaxed);
}

/// How many weather and season choices have been made (see [`ASKED`]).
pub fn asked() -> u32 {
    ASKED.load(Ordering::Relaxed)
}

/// The base weather's name chosen, or `None` for the game's own.
pub fn weather() -> Option<&'static str> {
    match WANT.load(Ordering::Relaxed) {
        0 => None,
        i => WEATHERS.get(i).map(|c| c.text),
    }
}

/// The season chosen: its name and the ending of the game's names for its versions
/// (`AM_Rain_W`), or `None` for the game's own lookup.
pub fn season() -> Option<(&'static str, &'static str)> {
    let i = SEASON.load(Ordering::Relaxed);
    let ending = ["", "_W", "_Sp", "_SU", "_AU"].get(i).filter(|e| !e.is_empty())?;
    SEASONS.get(i).map(|c| (c.text, *ending))
}

/// The weather hold option's value: minutes of play, 0 until cleared (`None`: [`HOLD_DEFAULT`]).
/// Not a new choice: the weather held keeps its time.
pub fn ask_hold(value: Option<f64>) {
    HOLD.store(value.map_or(HOLD_DEFAULT, |v| v as u32), Ordering::Relaxed);
}

/// How long a chosen weather is held, in minutes of play (0 until cleared), and its text.
pub fn hold() -> (u32, String) {
    let minutes = HOLD.load(Ordering::Relaxed);
    let text = HOLDS.iter().find(|c| c.value == f64::from(minutes)).map_or_else(|| format!("{minutes} min"), |c| c.text.to_owned());
    (minutes, text)
}

/// Gives the weather back to the game's own cycle now (the menu's Clear weather): the choice
/// made last is not set again until a weather or season is chosen again.
pub fn release() {
    RELEASED.store(ASKED.load(Ordering::Relaxed), Ordering::Relaxed);
}

/// The choice (`asked`) Clear weather gave back, if any.
pub fn released() -> u32 {
    RELEASED.load(Ordering::Relaxed)
}

/// The time of day option's value (`None`: the game's clock left alone); a new choice.
pub fn ask_time(value: Option<f64>) {
    TIME.store(index(value, TIMES.len()), Ordering::Relaxed);
    TIME_ASKED.fetch_add(1, Ordering::Relaxed);
}

/// The hour chosen (`None`: the game's clock) and how many time choices have been made, so
/// one made again is set again.
pub fn time() -> (Option<u32>, u32) {
    let hour = TIME.load(Ordering::Relaxed).checked_sub(1).map(|h| h as u32);
    (hour, TIME_ASKED.load(Ordering::Relaxed))
}

/// The day length option's value: a multiple of the game's own day (`None`: the game's own).
pub fn ask_day(value: Option<f64>) {
    let ms = value.filter(|v| v.is_finite() && *v > 0.0).map_or(0, |x| (x * f64::from(GAME_MINUTE_MS)).round() as u32);
    DAY.store(ms, Ordering::Relaxed);
}

/// The milliseconds a game minute is to last (`None`: the game's own) and the choice's text.
pub fn day() -> (Option<u32>, String) {
    let ms = DAY.load(Ordering::Relaxed);
    if ms == 0 {
        return (None, String::new());
    }
    let x = f64::from(ms) / f64::from(GAME_MINUTE_MS);
    let text = DAY_LENGTHS.iter().find(|c| (c.value - x).abs() < 1e-6).map_or_else(|| format!("{x}x"), |c| c.text.to_owned());
    (Some(ms), text)
}

/// The field of view option's value: the multiple (`None`: 1, the game's own).
pub fn ask_fov(value: Option<f64>) {
    let scale = value.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0) as f32;
    FOV.store(scale.to_bits(), Ordering::Relaxed);
}

/// The field of view multiple asked for.
pub fn fov() -> f32 {
    f32::from_bits(FOV.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_games_own() {
        ask_fov(Some(1.25));
        assert_eq!(fov(), 1.25);
        ask_fov(None);
        assert_eq!(fov(), 1.0);
        ask_fov(Some(0.0));
        assert_eq!(fov(), 1.0);

        ask_weather(Some(6.0));
        assert_eq!(weather(), Some("rain"));
        ask_weather(Some(99.0));
        assert_eq!(weather(), None);
        ask_weather(None);
        assert_eq!(weather(), None);

        ask_season(Some(1.0));
        assert_eq!(season(), Some(("winter", "_W")));
        ask_season(Some(4.0));
        assert_eq!(season(), Some(("autumn", "_AU")));
        ask_season(None);
        assert_eq!(season(), None);

        ask_time(Some(23.0));
        assert_eq!(time().0, Some(22));
        ask_time(Some(1.0));
        assert_eq!(time().0, Some(0));
        ask_time(None);
        assert_eq!(time().0, None);

        ask_day(Some(0.5));
        assert_eq!(day(), (Some(2500), "0.5x (1 h)".to_owned()));
        ask_day(None);
        assert_eq!(day().0, None);

        ask_hold(Some(5.0));
        assert_eq!(hold(), (5, "5 min".to_owned()));
        ask_hold(Some(0.0));
        assert_eq!(hold(), (0, "until cleared".to_owned()));
        ask_hold(None);
        assert_eq!(hold().0, HOLD_DEFAULT);
    }
}

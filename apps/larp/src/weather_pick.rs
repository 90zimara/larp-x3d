//! The World page's weather, season, weather lasts, time of day and day length options
//! (`larp_hle::world`; Skodar's, from his larp-dilih 1.2.2). Every site's bytes are compared
//! first, so another build of the title is left alone; at the default settings the hook does
//! nothing but say so.
//!
//! In the title's weather update, every frame the game is not paused or loading (+0xb0c990's
//! call of the weather step +0x2370f50, at +0xb0c9bd; 1.2.4's weather fix detours that step,
//! which runs after this), the choice is made the game's own way:
//! - a base weather: the game's "set weather now, persist" (+0x2371e60(index, 0): before and
//!   after both that weather, held in the override +0xab461cc, any change over time cancelled),
//!   with the index from the game's name lookup (+0x1cd5210, the hash of the name), as the
//!   script natives (+0x3e95100) do. Set again whenever nothing holds the weather (a mission's
//!   end, a save loading); while a mission or script holds another one it is left alone. The
//!   weather fix's free-roam watchdog leaves a weather held here alone ([`holds`]).
//! - the game's own: the game's clear (+0x2370e70: override -1, the cycle steps on again), once,
//!   and only when the weather held is the one set here.
//! - the clock set (+0x3cde5e0) and the minute length set (+0x30138d0), as the script natives.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
use std::time::Instant;

use larp_game::settings::GAME_MINUTE_MS;
use larp_hle::world::{self, Line};
use larp_loader::callhook::{self, Regs};

/// The weather update's call of the weather step.
const STEP_SITE: usize = 0xb0_c9bd;
const STEP: usize = 0x237_0f50;
const SET_NOW: usize = 0x237_1e60;
const SET_NOW_PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
const CLEAR: usize = 0x237_0e70;
const CLEAR_PROLOGUE: [u8; 8] = [0x48, 0x83, 0xec, 0x28, 0xc5, 0xf0, 0x57, 0xc9];
const LOOKUP: usize = 0x1cd_5210;
const LOOKUP_PROLOGUE: [u8; 2] = [0x8b, 0x05];
/// The weather held (i32, -1 none): the weather fix's `force_type_idx`.
const OVERRIDE: usize = 0xab4_61cc;
/// The base weathers: their count (u32) and records (0x38 bytes, the name's hash at +0).
const BASE_COUNT: usize = 0xab4_5e80;
const BASES: usize = 0xab4_5eb8;
const BASE_STRIDE: u64 = 0x38;
/// The day types (80 bytes: the name's string at +0, the keyframes' base weathers at +0x20,
/// their count, u16, at +0x28) and their count (u16).
const TYPES: usize = 0xab4_6528;
const TYPE_COUNT: usize = 0xab4_6530;
/// The game's clock set as its script native does it (+0x3cde5e0(hour, minute, second,
/// network sync): the clock's set, which also restarts its minute and tells the time's users
/// of the jump).
const SET_CLOCK: usize = 0x3cd_e5e0;
const SET_CLOCK_PROLOGUE: [u8; 10] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x45, 0x84, 0xc9];
/// The in-game clock's time: hour, minute, second (i32).
const CLOCK_HMS: usize = 0xab5_cdd0;
/// The game's minute length set as its script native does it (+0x30138d0(ms): 0 ignored).
const SET_MINUTE: usize = 0x301_38d0;
const SET_MINUTE_PROLOGUE: [u8; 7] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x85, 0xc9];
/// The game minute's length in ms (u32; its own, 5000, set at the clock's start).
const MINUTE_MS: usize = 0x7f0_28e4;
/// When the clock's current minute started (u32 ms of the game's counter at +0xabbef40).
const MINUTE_START: usize = 0x7f0_28ec;
const NOW_MS: usize = 0xabb_ef40;

static BASE: AtomicUsize = AtomicUsize::new(0);
static DUMPED: AtomicBool = AtomicBool::new(false);
/// The base weather set here and held (-1 none).
static OURS: AtomicI32 = AtomicI32::new(-1);
/// The choice last resolved (`world::asked`), its base weather and its line.
static RESOLVED: Mutex<Option<(u32, Option<(u32, String)>)>> = Mutex::new(None);
/// What the menu was last told, so it is told once a change: 0 nothing yet, 1 the game's,
/// 2 set, 3 waiting for a mission's, 4 not in the list, 5 let go by something else, 6 its
/// time up, 7 cleared from the menu.
static SAID: AtomicU32 = AtomicU32::new(0);
/// The choice (`world::asked`) last seen, so a new one is told again.
static SEEN: AtomicU32 = AtomicU32::new(u32::MAX);
/// The choice whose weather something else let go of: not set again until a weather is
/// chosen again.
static LET_GO: AtomicU32 = AtomicU32::new(u32::MAX);
static SETS: AtomicU32 = AtomicU32::new(0);
/// The choice whose weather lasted its time and was given back to the game's cycle.
static ENDED: AtomicU32 = AtomicU32::new(u32::MAX);
/// The choice timed, its seconds of play since first set, and its last frame.
static HOLD_TIME: Mutex<(u32, f64, Option<Instant>)> = Mutex::new((u32::MAX, 0.0, None));
/// The time choice handled (`world::time`).
static TIME_SEEN: AtomicU32 = AtomicU32::new(0);
/// The hour set from the settings at the start, set again at the clock's first jump (the
/// save's load setting its own time); -1 none.
static TIME_AGAIN: AtomicI32 = AtomicI32::new(-1);
/// The clock's second of the day at the last frame (-1 not read yet).
static TIME_LAST: AtomicI32 = AtomicI32::new(-1);
/// The clock set and the minute length set are the ones expected (checked at install).
static CLOCK_OK: AtomicBool = AtomicBool::new(false);
static DAY_OK: AtomicBool = AtomicBool::new(false);
/// The minute length set here (0 none), the game's before it, and what the menu was told
/// (0 nothing, 1 the game's, 2 set, 3 a script's own).
static DAY_OURS: AtomicU32 = AtomicU32::new(0);
static DAY_PREV: AtomicU32 = AtomicU32::new(0);
static DAY_SAID: AtomicU32 = AtomicU32::new(0);

/// Whether the weather held, `force` (the title's `force_type_idx`), is the one set here: then
/// the weather fix's free-roam watchdog leaves it alone, so a chosen weather lasts its time.
pub fn holds(force: i32) -> bool {
    holds_index(OURS.load(Ordering::Relaxed), force)
}

fn holds_index(ours: i32, force: i32) -> bool {
    ours >= 0 && ours == force
}

/// The image's bytes at `at`, if they are `want`.
pub(crate) fn matches(base: usize, size: usize, at: usize, want: &[u8]) -> bool {
    if at.checked_add(want.len()).is_none_or(|end| end > size) {
        return false;
    }
    // SAFETY: inside the mapped image (checked against its size).
    unsafe { std::slice::from_raw_parts((base + at) as *const u8, want.len()) == want }
}

fn global<T: Copy>(rva: usize) -> T {
    // SAFETY: inside the mapped image (the title's globals).
    unsafe { ((BASE.load(Ordering::Relaxed) + rva) as *const T).read_volatile() }
}

fn at<T: Copy>(p: u64) -> Option<T> {
    // SAFETY: the title's weather data, kept for the whole run once loaded.
    (0x1_0000..0x8000_0000_0000).contains(&p).then(|| unsafe { (p as *const T).read_unaligned() })
}

fn day_say(code: u32, text: impl FnOnce() -> String) {
    if DAY_SAID.swap(code, Ordering::Relaxed) != code {
        let text = text();
        tracing::info!(target: "weather", "day length option: {text}");
        world::set_status(Line::Day, text);
    }
}

fn set_minute(ms: u32) {
    // SAFETY: the game's minute length set (+0x30138d0, checked at install), on its update's
    // thread, with a length above 0.
    let f: extern "system" fn(u32) = unsafe { std::mem::transmute(BASE.load(Ordering::Relaxed) + SET_MINUTE) };
    f(ms);
    // The minute starts now, as the game's own set does when far into one: else the clock's
    // update counts the time since the last minute in the new length at once.
    let now: u32 = global(NOW_MS);
    // SAFETY: the clock's u32 minute start in the title's globals, on its update's thread.
    unsafe { ((BASE.load(Ordering::Relaxed) + MINUTE_START) as *mut u32).write_volatile(now) };
}

/// The day length option, once a frame: the minute length chosen is set, and set again when
/// the game's own is back (a save's load, a script done with its own); a script's own is left.
fn day_step() {
    let (want, text) = world::day();
    let now: u32 = global(MINUTE_MS);
    let ours = DAY_OURS.load(Ordering::Relaxed);
    match want {
        Some(ms) if ms != ours => {
            if ours == 0 {
                DAY_PREV.store(now, Ordering::Relaxed);
            }
            set_minute(ms);
            DAY_OURS.store(ms, Ordering::Relaxed);
            DAY_SAID.store(0, Ordering::Relaxed);
            day_say(2, || format!("days at {text} (a game minute every {} s; was every {} s)", f64::from(ms) / 1000.0, f64::from(now) / 1000.0));
        }
        Some(ms) if now == ms => day_say(2, || format!("days at {text} (a game minute every {} s)", f64::from(ms) / 1000.0)),
        Some(ms) if now == GAME_MINUTE_MS => {
            set_minute(ms);
            tracing::info!(target: "weather", "day length option: the game's own minute length was back, set to {ms} ms again");
        }
        Some(_) => day_say(3, || format!("a mission or script set its own (a game minute every {} s); yours comes back after", f64::from(now) / 1000.0)),
        None => {
            if ours != 0 {
                if now == ours {
                    let prev = DAY_PREV.load(Ordering::Relaxed);
                    set_minute(if prev > 0 { prev } else { GAME_MINUTE_MS });
                }
                DAY_OURS.store(0, Ordering::Relaxed);
            }
            day_say(1, || "the game's own".into());
        }
    }
}

fn day_second() -> i32 {
    let h: i32 = global(CLOCK_HMS);
    let m: i32 = global(CLOCK_HMS + 4);
    let s: i32 = global(CLOCK_HMS + 8);
    h * 3600 + m * 60 + s
}

fn set_clock(hour: u32) {
    // SAFETY: the game's clock set (+0x3cde5e0, checked at install), on its update's thread,
    // with an hour of 0-23 and no network sync.
    let f: extern "system" fn(u32, u32, u32, bool) = unsafe { std::mem::transmute(BASE.load(Ordering::Relaxed) + SET_CLOCK) };
    f(hour, 0, 0, false);
    TIME_LAST.store(day_second(), Ordering::Relaxed);
}

/// The time of day option, once a frame before the weather's: a new choice sets the clock
/// once; one from the settings at the start is set again when the clock first jumps.
fn clock_step() {
    let (hour, asked) = world::time();
    if TIME_SEEN.swap(asked, Ordering::Relaxed) != asked {
        TIME_AGAIN.store(-1, Ordering::Relaxed);
        match hour {
            None => world::set_status(Line::Time, "the game's clock".into()),
            Some(h) => {
                set_clock(h);
                // The settings' first apply is the first choice; the menu's come after.
                if asked == 1 {
                    TIME_AGAIN.store(h as i32, Ordering::Relaxed);
                }
                tracing::info!(target: "weather", "time of day option: clock set to {h:02}:00");
                world::set_status(Line::Time, format!("set to {h:02}:00; the clock runs on"));
            }
        }
        return;
    }
    let now = day_second();
    let last = TIME_LAST.swap(now, Ordering::Relaxed);
    let again = TIME_AGAIN.load(Ordering::Relaxed);
    // Two game hours or more in one frame is a jump, not the clock running.
    if again >= 0 && last >= 0 && (now - last).rem_euclid(86_400) >= 2 * 3600 {
        TIME_AGAIN.store(-1, Ordering::Relaxed);
        set_clock(again as u32);
        tracing::info!(target: "weather", "time of day option: the clock jumped ({last}s to {now}s of the day), set to {again:02}:00 again");
    }
}

/// The title's string hash (lower case, one at a time), as its weather names are hashed.
fn joaat(s: &str) -> u32 {
    let mut h: u32 = 0;
    for b in s.bytes() {
        h = h.wrapping_add(u32::from(b.to_ascii_lowercase()));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// Names tried against the base weathers' hashes for the log (the title keeps only hashes).
const NAMES: &[&str] = &[
    "EXTRASUNNY", "CLEAR", "CLOUDS", "OVERCAST", "SMOG", "FOGGY", "CLEARING", "RAIN", "THUNDER", "XMAS", "SNOW", "SNOWLIGHT",
    "BLIZZARD", "HALLOWEEN", "NEUTRAL", "RAIN_HALLOWEEN", "SNOW_HALLOWEEN", "STORM", "THUNDERSTORM", "HURRICANE", "TROPICAL_STORM",
    "DRIZZLE", "LIGHT_RAIN", "HEAVY_RAIN", "SHOWERS", "MIST", "HAZE", "HUMID", "SUNNY", "CLOUDY", "PARTLY_CLOUDY", "MOSTLY_CLOUDY",
    "WINDY", "FOG", "DUST", "SANDSTORM", "SHOWER", "HAIL",
];

fn base_count() -> u32 {
    let n: u32 = global(BASE_COUNT);
    if n > 4096 { 0 } else { n }
}

fn type_name(index: u64) -> String {
    let rec = global::<u64>(TYPES) + index * 80;
    let inline = at::<i8>(rec + 15).is_some_and(|f| f < 0);
    let Some(from) = (if inline { Some(rec) } else { at::<u64>(rec) }) else { return String::new() };
    let mut name = Vec::new();
    for i in 0..if inline { 15 } else { 96 } {
        match at::<u8>(from + i) {
            Some(b) if b.is_ascii_graphic() || b == b' ' => name.push(b),
            _ => break,
        }
    }
    String::from_utf8_lossy(&name).into_owned()
}

/// Every base weather: index, hash, a name of [`NAMES`] that hashes to it, and the first day
/// types whose keyframes use it (logged once, when a weather is first chosen).
fn dump(count: u32) {
    let bases = global::<u64>(BASES);
    let types = u64::from(global::<u16>(TYPE_COUNT));
    let mut used: Vec<Vec<String>> = vec![Vec::new(); count as usize];
    for t in 0..types {
        let rec = global::<u64>(TYPES) + t * 80;
        let (Some(keys), Some(n)) = (at::<u64>(rec + 0x20), at::<u16>(rec + 0x28)) else { continue };
        let mut seen = Vec::new();
        for k in 0..u64::from(n.min(64)) {
            if let Some(b) = at::<u32>(keys + k * 4).filter(|b| *b < count && !seen.contains(b)) {
                seen.push(b);
                if used[b as usize].len() < 4 {
                    used[b as usize].push(type_name(t));
                }
            }
        }
    }
    for i in 0..count {
        let hash = at::<u32>(bases + u64::from(i) * BASE_STRIDE).unwrap_or(0);
        let name = NAMES.iter().find(|n| joaat(n) == hash).copied().unwrap_or("?");
        tracing::info!(target: "weather", "base weather {i}: {hash:#010x} {name}, in day types {:?}", used[i as usize]);
    }
}

fn say(code: u32, text: impl FnOnce() -> String) {
    if SAID.swap(code, Ordering::Relaxed) != code {
        let text = text();
        tracing::info!(target: "weather", "weather option: {text}");
        world::set_status(Line::Weather, text);
    }
}

/// The base weather of a hash, by the game's own lookup (aliases first, as its natives).
fn lookup(hash: u32) -> Option<u32> {
    // SAFETY: the game's name lookup (+0x1cd5210(hash) -> index or -1), reading its globals.
    let f: extern "system" fn(u32) -> u32 = unsafe { std::mem::transmute(BASE.load(Ordering::Relaxed) + LOOKUP) };
    let i = f(hash);
    (i < base_count()).then_some(i)
}

/// The word of a choice in the game's names for its day types' and seasons' versions
/// (`AM_Thunder_Storm`, `AM_Shower_W`; build 1.0.2.1's).
fn am_word(name: &str) -> Option<&'static str> {
    Some(match name {
        "sunny" => "Sunny",
        "clouds" => "Clouds",
        "overcast" => "Overcast",
        "fog" => "Fog",
        "drizzle" => "Drizzle",
        "rain" => "Rain",
        "thunder" => "Thunder",
        "thunderstorm" => "Thunder_Storm",
        "hurricane" => "Hurricane",
        "clear" => "Clear",
        "haze" => "Haze",
        "shower" => "Shower",
        "convection" => "Convection",
        "sea fog" => "Seafog",
        "lightning" => "Thunder_Lightning",
        "tropical storm" => "Tropical_Storm",
        _ => return None,
    })
}

/// The base weather to set for `name` in the season chosen, and how the menu tells it. With
/// no season: the game's lookup of the name, else its all-year `AM_` one. With one: its
/// `AM_<word><ending>` version, else the all-year one, said so.
fn resolve(name: &str) -> Option<(u32, String)> {
    let all_year = || lookup(joaat(name)).or_else(|| am_word(name).and_then(|w| lookup(joaat(&format!("AM_{w}")))));
    match world::season() {
        None => all_year().map(|i| (i, format!("{name} (base weather {i})"))),
        Some((season, ending)) => match am_word(name).and_then(|w| lookup(joaat(&format!("AM_{w}{ending}")))) {
            Some(i) => Some((i, format!("{season} {name} (base weather {i})"))),
            None => all_year().map(|i| (i, format!("{name} (base weather {i}): {season} has no {name}, the all-year one"))),
        },
    }
}

/// [`resolve`] once a choice (`world::asked`).
fn resolved(asked: u32, name: &str) -> Option<(u32, String)> {
    let mut r = RESOLVED.lock().unwrap_or_else(|e| e.into_inner());
    if r.as_ref().is_none_or(|(a, _)| *a != asked) {
        *r = Some((asked, resolve(name)));
    }
    r.as_ref().and_then(|(_, v)| v.clone())
}

/// The game's clear (+0x2370e70()): the weather back to its cycle, if the one held is ours.
fn give_back(held: i32, ours: i32) {
    if ours >= 0 && held == ours {
        // SAFETY: the game's clear (checked at install), on its weather update's thread.
        let clear: extern "system" fn() = unsafe { std::mem::transmute(BASE.load(Ordering::Relaxed) + CLEAR) };
        clear();
    }
    OURS.store(-1, Ordering::Relaxed);
}

unsafe extern "C" fn step_called(_regs: *mut Regs) {
    let count = base_count();
    if count == 0 {
        return;
    }
    if CLOCK_OK.load(Ordering::Relaxed) {
        clock_step();
    }
    if DAY_OK.load(Ordering::Relaxed) {
        day_step();
    }
    let held: i32 = global(OVERRIDE);
    let ours = OURS.load(Ordering::Relaxed);
    let asked = world::asked();
    if SEEN.swap(asked, Ordering::Relaxed) != asked {
        SAID.store(0, Ordering::Relaxed);
    }
    let Some(name) = world::weather() else {
        if ours >= 0 {
            give_back(held, ours);
        }
        say(1, || "the game's own".into());
        return;
    };
    if !DUMPED.swap(true, Ordering::Relaxed) {
        dump(count);
    }
    let Some((index, line)) = resolved(asked, name) else {
        say(4, || format!("{name} is not one of this game's weathers"));
        return;
    };
    let index = index as i32;
    let let_go = || format!("{name} was let go by the game or an add-on: choose a weather or season again to set it");
    let (minutes, limit_text) = world::hold();
    let ended = || format!("{name} lasted {limit_text}; the game's own cycle again: choose a weather or season again to set it");
    if ENDED.load(Ordering::Relaxed) == asked {
        say(6, ended);
        return;
    }
    // Clear weather in the menu: given back now, as when its time is up.
    if world::released() == asked {
        give_back(held, ours);
        say(7, || format!("{name} cleared: the game's own cycle again; choose a weather or season again to set it"));
        return;
    }
    // The hold: play since this choice was first set (frames more than a quarter second apart
    // count a quarter second, so the game paused or loading is not counted).
    let played = {
        let mut t = HOLD_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if t.0 != asked {
            *t = (asked, 0.0, None);
        }
        if let Some(last) = t.2 {
            t.1 += now.duration_since(last).as_secs_f64().min(0.25);
        }
        if ours >= 0 {
            t.2 = Some(now);
        }
        t.1
    };
    if minutes > 0 && ours >= 0 && played >= f64::from(minutes) * 60.0 {
        give_back(held, ours);
        ENDED.store(asked, Ordering::Relaxed);
        say(6, ended);
        return;
    }
    if LET_GO.load(Ordering::Relaxed) == asked {
        say(5, let_go);
        return;
    }
    if held < 0 && ours == index {
        // Ours, held until now, cleared by something else: the game's weather is left to it.
        LET_GO.store(asked, Ordering::Relaxed);
        OURS.store(-1, Ordering::Relaxed);
        say(5, let_go);
        return;
    }
    if held == index {
        OURS.store(index, Ordering::Relaxed);
        say(2, || line.clone());
    } else if held < 0 || held == ours {
        // SAFETY: the game's "set weather now, persist" (+0x2371e60(index, flags)), index
        // checked against its list, on its weather update's thread before the weather step.
        let set_now: extern "system" fn(u32, u32) = unsafe { std::mem::transmute(BASE.load(Ordering::Relaxed) + SET_NOW) };
        set_now(index as u32, 0);
        OURS.store(index, Ordering::Relaxed);
        let n = SETS.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 20 || n.is_multiple_of(100) {
            tracing::info!(target: "weather", "weather option: set {line}, time {n}, was {held}");
        }
        say(2, || line.clone());
    } else {
        say(3, || format!("{name}, after the mission's or script's own weather ({held}) ends"));
    }
}

/// Hooks the weather update's call of its step in the title image of `size` bytes at `base`,
/// after every site was compared. Call before the title runs.
pub fn install(base: usize, size: usize) {
    let site_ok = STEP_SITE + 5 <= size
        // SAFETY: inside the mapped image (checked just before).
        && callhook::is_call_to(unsafe { std::slice::from_raw_parts((base + STEP_SITE) as *const u8, 5) }, base + STEP_SITE, base + STEP);
    let line = if !site_ok
        || !matches(base, size, SET_NOW, &SET_NOW_PROLOGUE)
        || !matches(base, size, CLEAR, &CLEAR_PROLOGUE)
        || !matches(base, size, LOOKUP, &LOOKUP_PROLOGUE)
    {
        "weather options left out: the title's code is not the one expected (another build?)".to_owned()
    } else {
        BASE.store(base, Ordering::Relaxed);
        CLOCK_OK.store(matches(base, size, SET_CLOCK, &SET_CLOCK_PROLOGUE), Ordering::Relaxed);
        DAY_OK.store(matches(base, size, SET_MINUTE, &SET_MINUTE_PROLOGUE), Ordering::Relaxed);
        // SAFETY: the mapped image of the build checked above, before the title runs.
        match unsafe { callhook::redirect_call(base + STEP_SITE, base + STEP, step_called) } {
            Ok(()) if CLOCK_OK.load(Ordering::Relaxed) && DAY_OK.load(Ordering::Relaxed) => {
                "weather, season, time of day and day length options (F10, World) ready".to_owned()
            }
            Ok(()) => "weather options ready; time of day or day length left out (the clock's code is not the one expected)".to_owned(),
            Err(e) => format!("weather options: not hooked: {e}"),
        }
    };
    tracing::info!(target: "weather", "{line}");
    for l in [Line::Weather, Line::Time, Line::Day] {
        world::set_status(l, line.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watchdog_skips_only_the_weather_held_here() {
        assert!(holds_index(6, 6));
        assert!(!holds_index(6, 7), "another's weather");
        assert!(!holds_index(-1, -1), "nothing held");
        assert!(!holds_index(-1, 6), "none set here");
        assert!(!holds(-1));
    }

    #[test]
    fn other_bytes_are_left_alone() {
        let image = vec![0xccu8; 0x100];
        assert!(!matches(image.as_ptr() as usize, image.len(), 0x10, &[0x56, 0x57]));
        assert!(!matches(image.as_ptr() as usize, image.len(), 0xff, &[0xcc, 0xcc]), "past the end");
        assert!(matches(image.as_ptr() as usize, image.len(), 0x10, &[0xcc, 0xcc]));
    }

    #[test]
    fn names_hash_as_the_title_hashes_them() {
        // GTA V's own hashes of its weather names, case ignored.
        assert_eq!(joaat("RAIN"), 0x54a6_9840);
        assert_eq!(joaat("clear"), 0x36a8_3d84);
        assert_eq!(joaat("EXTRASUNNY"), 0x97aa_0a79);
    }
}

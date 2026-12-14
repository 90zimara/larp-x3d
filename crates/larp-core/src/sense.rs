//! Safe settings (owner, 2026-12-07: "dont allow anyone to set settings that break the game", "never
//! ever allow the game to run on settings that dont make sense"): one log line for every value the
//! layer replaces, the `LARP_*` switches known to break the game, and the launch's memory budgets.
//!
//! - [`blocked`]: a value known to break the game (a GPU hang, a crash, a black or blocky picture)
//!   was asked for; the safe one runs.
//! - [`fixed`]: a value that makes no sense (out of range, not a choice, contradicting another
//!   setting, needing a card feature that is not there) was asked for; the nearest sensible one runs.
//! - [`scrub_env`]: the switches in [`BREAKING`] are taken out of the environment at the start,
//!   unless `LARP_DEV=1`, so no reader anywhere sees them.
//!
//! Each line is said once per key and asked value. The game is never stopped over a setting.
//!
//! **The developer override** (owner, 2026-12-09: "dev mode doesnt allow users to use locked out
//! settings give me an override"): with `LARP_DEV=1` every guard lets the value or switch through.
//! A guard asks [`refuse`] (or [`locked`]) before it holds a value back, so a new guard respects the
//! override by default; what it lets through says so once ([`allowed`]).

use std::cell::Cell;
use std::collections::HashSet;
use std::fmt::Display;
use std::sync::Mutex;

/// Said once per (key, asked).
fn first(key: &str, asked: &str) -> bool {
    static SAID: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    said.get_or_insert_with(HashSet::new).insert(format!("{key}\0{asked}"))
}

/// `key` asked `asked`, which breaks `breaks`; `safe` runs instead.
pub fn blocked(key: &str, asked: impl Display, breaks: &str, safe: impl Display) {
    let asked = asked.to_string();
    if first(key, &asked) {
        tracing::warn!("settings: {key} {asked} is not allowed (breaks {breaks}); using {safe}");
    }
}

/// `key` asked `asked`, which makes no sense (`why`); `using` runs instead.
pub fn fixed(key: &str, asked: impl Display, why: &str, using: impl Display) {
    let asked = asked.to_string();
    if first(key, &asked) {
        tracing::warn!("settings: {key} {asked} makes no sense ({why}); using {using}");
    }
}

/// A developer's run (`LARP_DEV=1`): every guard is off ([`locked`]) and the switches in
/// [`BREAKING`] take effect. Read once (a thread's [`dev_for_this_thread`] wins, for tests).
pub fn dev() -> bool {
    static DEV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    DEV_HERE.with(Cell::get).unwrap_or_else(|| *DEV.get_or_init(|| crate::switch::on("LARP_DEV")))
}

thread_local! {
    /// [`dev_for_this_thread`]'s answer for this thread.
    static DEV_HERE: Cell<Option<bool>> = const { Cell::new(None) };
}

/// For tests: [`dev`] answers `on` on this thread (`None`: the environment's again), so a test of a
/// guard with and without the override never races another test over the process's environment.
#[doc(hidden)]
pub fn dev_for_this_thread(on: Option<bool>) {
    DEV_HERE.with(|d| d.set(on));
}

/// Whether the guards hold `key` to its safe values: in every player's run; not in a developer's
/// run (`LARP_DEV=1`). The one check every guard of a setting or switch goes through (`key` names
/// what is guarded, for a later rule that unlocks one key alone).
pub fn locked(key: &str) -> bool {
    let _ = key;
    !dev()
}

/// A guard of `key` would refuse `asked`, which breaks `breaks`, for `safe`: whether it holds it
/// back. In a player's run it does, with [`blocked`]'s line; in a developer's run (`LARP_DEV=1`)
/// it does not, with [`allowed`]'s line, and `asked` runs.
#[must_use]
pub fn refuse(key: &str, asked: impl Display, breaks: &str, safe: impl Display) -> bool {
    if locked(key) {
        blocked(key, asked, breaks, safe);
        true
    } else {
        allowed(key, asked, breaks);
        false
    }
}

/// A developer's run (`LARP_DEV=1`) let `key`'s `asked` through, which a player's run refuses
/// because it breaks `breaks`: one warning, once per key and value.
pub fn allowed(key: &str, asked: impl Display, breaks: &str) {
    let asked = asked.to_string();
    if first(&format!("dev\0{key}"), &asked) {
        tracing::warn!("LARP_DEV=1: {key}={asked} allowed (normally refused: breaks {breaks})");
    }
}

/// The start's line of a developer's run: one, at the start (`apps/larp` `main`).
pub fn say_dev() {
    if dev() {
        tracing::info!("LARP_DEV=1: every settings guard is off (developer override)");
    }
}

/// A `LARP_*` switch known to break the game, and the evidence.
pub struct Breaking {
    pub name: &'static str,
    /// The values that break; empty: any value that turns a switch on (not `0`/`off`/empty).
    pub bad: &'static [&'static str],
    pub breaks: &'static str,
    pub evidence: &'static str,
}

/// The switches that take effect only with `LARP_DEV=1` (README, "Safe settings").
/// (`LARP_NVIDIA_SHADOW_REPLACE=1`, the hand-written replacement of 191ecaed66eea3b1, left this list
/// on 14-dic-2026: it is off unless set, and a player's run that sets it gets it without `LARP_DEV=1`,
/// which turns every guard off; played with it since x3d-8, -2.7 % frame time.)
pub const BREAKING: &[Breaking] = &[
    Breaking {
        name: "LARP_AMD_GLASS_PREPASS",
        bad: &["1"],
        breaks: "the game on AMD cards: amdxc64 crashes compiling the breakable-glass prepass",
        evidence: "c4d9f9c4f (gamingwithhomie dfb445b01)",
    },
    Breaking {
        name: "LARP_CVV",
        bad: &[],
        breaks: "speed: NVIDIA CPU-visible VRAM is slower than Windows' GPU upload heaps (23.3 against 25.5 fps on an RTX 5080)",
        evidence: "PERF-CM runs, 2026-12-03; removed as an option in 1.2.4 (owner)",
    },
    // Held On until the bilateral-grid copy of the gradient is found for every player; the launcher's row too.
    Breaking {
        name: "LARP_NO_SCREEN_GRADIENT",
        bad: &["1"],
        breaks: "the sky: blocks around the sun for some players",
        evidence: "#203",
    },
    // Modes 3 and 4 (uwutaube's PR #272): PREFER_FAST_BUILD on bottom levels. 1 and 2 (fast trace) pass.
    Breaking {
        name: "LARP_RT_FAST_TRACE",
        bad: &["3", "4"],
        breaks: "reflections: PREFER_FAST_BUILD on bottom levels gives possibly blocky reflections",
        evidence: "BLAS FAST_BUILD, run AO177 (2026-12-03)",
    },
];

/// Whether `value` of switch `b` is one that breaks.
fn breaks(b: &Breaking, value: &str) -> bool {
    let v = value.trim();
    if b.bad.is_empty() {
        !matches!(v.to_ascii_lowercase().as_str(), "" | "0" | "off" | "false" | "no")
    } else {
        b.bad.iter().any(|bad| v.eq_ignore_ascii_case(bad))
    }
}

/// The switches of [`BREAKING`] set to a breaking value in `env`, with that value.
fn held_back<'a>(env: impl Fn(&str) -> Option<String>) -> Vec<(&'a Breaking, String)> {
    BREAKING
        .iter()
        .filter_map(|b| env(b.name).filter(|v| breaks(b, v)).map(|v| (b, v)))
        .collect()
}

/// Takes the switches of [`BREAKING`] that would break the game out of this process's environment,
/// one line each, unless `LARP_DEV=1` (then one line each that they run).
///
/// # Safety
/// Call at the start, before any other thread runs (it changes the environment).
pub unsafe fn scrub_env() {
    for (b, value) in held_back(|name| std::env::var(name).ok()) {
        let breaks = format!("{} ({})", b.breaks, b.evidence);
        if refuse(b.name, &value, &breaks, "it unset (LARP_DEV=1 lets a developer try it)") {
            // SAFETY: the caller's: no other thread yet.
            unsafe { std::env::remove_var(b.name) };
        }
    }
}

/// Other forks' names for switches of ours, no longer read (14-dic-2026): `(old, use)`.
pub const RENAMED: &[(&str, &str)] = &[
    ("DARNER_HDR", "LARP_HDR"),
    ("DARNER_HDR_PAPER_WHITE", "LARP_HDR_PAPER_WHITE"),
    ("DARNER_HDR_MAX_NITS", "LARP_HDR_MAX_NITS"),
    ("DARNER_DSTORAGE_STAGING_MB", "LARP_DSTORAGE_STAGING_MB"),
    ("DARNER_DSTORAGE_WORKERS", "LARP_DSTORAGE_WORKERS"),
    ("DARNER_TRAINER", "LARP_TRAINER"),
    ("DARNER_CONTROLS", "LARP_CONTROLS"),
    ("DARNER_DARK_TITLE", "LARP_DARK_TITLE"),
    ("DARNER_MOUSE_SENS", "LARP_MOUSE_SENS"),
    ("DARNER_MOUSE_INVERT_Y", "LARP_MOUSE_INVERT_Y"),
    ("DARNER_WHEEL_SCROLL_INVERT", "LARP_WHEEL_SCROLL_INVERT"),
    ("DARNER_CONTROL_SCHEME", "LARP_CONTROL_SCHEME"),
    ("DARNER_DS_TRIGGER_RUMBLE", "LARP_DS_TRIGGER_RUMBLE"),
    ("VICTORY_OWNED_DURABLES", "LARP_OWNED"),
];

/// One warning at the start for each name of [`RENAMED`] the environment still sets.
pub fn say_renamed() {
    for (old, new) in renamed_set(|n| std::env::var_os(n).is_some()) {
        tracing::warn!("{old} is no longer read: use {new}");
    }
}

/// The entries of [`RENAMED`] whose old name `is_set` says is set.
fn renamed_set(is_set: impl Fn(&str) -> bool) -> Vec<(&'static str, &'static str)> {
    RENAMED.iter().copied().filter(|(old, _)| is_set(old)).collect()
}

/// Switches from dilih-stable 1.4.1 that are on by default there and that this fork keeps off unless
/// asked (noche141, 13-dic-2026): `(name, why)`. Measured on an RTX 5080 at 4K DLSS Quality (the
/// bench's scene, two rounds each, `larp-tools\notas\noche141.md`). `LARP_FAST_FP` and
/// `LARP_SHADER_D2` left the list on 14-dic-2026 (on by default, as their readers say; `=0` still
/// turns each off): played with both on since x3d-8, measured -1.8 ms and -0.7 ms a frame.
pub const FORK_OFF: &[(&str, &str)] = &[
    // VODKA's compute replacements: no gain measured (-0.8 %, rounds disagree) and two leave
    // material branches out.
    ("LARP_VODKA_SHADERS", "no gain measured; two leave material branches out"),
    // Mesh programs with their own counts: slower here (+2.7 % with the clean-up passes), the
    // meshes leave the one-wave fold.
    ("LARP_MESH_EXACT", "slower here: meshes leave the one-wave fold"),
    // vodka's clean-up passes: no gain measured alone (+0.3 %).
    ("LARP_VODKA_PASSES", "no gain measured"),
];

/// Sets each switch of [`FORK_OFF`] to `0` where the environment leaves it unset, one line each, so
/// a run and a `precompile` of the same executable key the shader cache alike. A value set wins.
///
/// # Safety
/// Call at the start, before any other thread runs (it changes the environment).
pub unsafe fn fork_defaults() {
    for (name, why) in unset_of(FORK_OFF, |n| std::env::var_os(n).is_some()) {
        tracing::info!("{name}=0 (this fork's default; set {name}=1 to run it): {why}");
        // SAFETY: the caller's: no other thread yet.
        unsafe { std::env::set_var(name, "0") };
    }
}

/// The entries of `list` whose switch `is_set` says is unset.
fn unset_of<'a>(list: &'a [(&'a str, &'a str)], is_set: impl Fn(&str) -> bool) -> Vec<(&'a str, &'a str)> {
    list.iter().copied().filter(|(n, _)| !is_set(n)).collect()
}
/// The least memory budget a launch may ask, in MB: below it the title's streaming starves
/// (larpcity/larp #2136, the floor `LARP_STREAM_AUTO` keeps).
pub const LEAST_BUDGET_MB: u64 = 1536;

/// A launch's `--card-budget` or `--stream-budget` (`option`), in MB, as it runs: 0 is none (the
/// system's or the title's), under [`LEAST_BUDGET_MB`] is raised to it.
pub fn budget_mb(option: &str, asked: Option<u64>) -> Option<u64> {
    match asked? {
        0 => {
            fixed(option, "0", "a budget of no memory", "none (the default)");
            None
        }
        mb if mb < LEAST_BUDGET_MB => {
            fixed(option, mb, "too little memory for the title's streaming", LEAST_BUDGET_MB);
            Some(LEAST_BUDGET_MB)
        }
        mb => Some(mb),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fork_defaults_leave_a_set_switch_alone() {
        let set = |n: &str| n == "LARP_VODKA_PASSES";
        let off: Vec<&str> = unset_of(FORK_OFF, set).into_iter().map(|(n, _)| n).collect();
        assert!(!off.contains(&"LARP_VODKA_PASSES"), "set: its own value wins");
        assert_eq!(off.len(), FORK_OFF.len() - 1);
    }
    fn env<'a>(set: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| set.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned())
    }

    fn names(set: &[(&str, &str)]) -> Vec<&'static str> {
        held_back(env(set)).into_iter().map(|(b, _)| b.name).collect()
    }

    #[test]
    fn breaking_values_are_held_back_and_others_pass() {
        // Off the list: a player's run takes it as it is.
        assert!(names(&[("LARP_NVIDIA_SHADOW_REPLACE", "1")]).is_empty());
        assert_eq!(names(&[("LARP_AMD_GLASS_PREPASS", "1")]), ["LARP_AMD_GLASS_PREPASS"]);
        assert_eq!(names(&[("LARP_AMD_GLASS_PREPASS", " 1 ")]), ["LARP_AMD_GLASS_PREPASS"]);
        assert!(names(&[("LARP_AMD_GLASS_PREPASS", "0")]).is_empty());
        assert_eq!(names(&[("LARP_NO_SCREEN_GRADIENT", "1")]), ["LARP_NO_SCREEN_GRADIENT"]);
        assert!(names(&[("LARP_NO_SCREEN_GRADIENT", "0")]).is_empty());
        // Any on word of a plain switch.
        assert_eq!(names(&[("LARP_CVV", "on")]), ["LARP_CVV"]);
        assert!(names(&[("LARP_CVV", "0"), ("LARP_CVV", "off"), ("LARP_RT_FAST_TRACE", "1")]).is_empty());
        // A mode of a switch: fast trace passes, fast build is held back.
        assert!(names(&[("LARP_RT_FAST_TRACE", "2")]).is_empty());
        assert!(names(&[("LARP_RT_FAST_TRACE", "0")]).is_empty());
        assert_eq!(names(&[("LARP_RT_FAST_TRACE", "3")]), ["LARP_RT_FAST_TRACE"]);
        assert_eq!(names(&[("LARP_RT_FAST_TRACE", " 4 ")]), ["LARP_RT_FAST_TRACE"]);
        assert!(names(&[]).is_empty());
    }

    #[test]
    fn a_renamed_switch_is_said_with_its_new_name() {
        assert_eq!(renamed_set(|n| n == "DARNER_HDR"), [("DARNER_HDR", "LARP_HDR")]);
        assert!(renamed_set(|n| n == "LARP_HDR").is_empty());
        for (old, new) in RENAMED {
            assert!(!old.starts_with("LARP_") && new.starts_with("LARP_"), "{old}");
        }
    }

    #[test]
    fn every_breaking_switch_has_its_reason_and_evidence() {
        for b in BREAKING {
            assert!(b.name.starts_with("LARP_") && !b.breaks.is_empty() && !b.evidence.is_empty(), "{}", b.name);
        }
    }

    #[test]
    fn budgets_have_a_floor_and_zero_is_none() {
        assert_eq!(budget_mb("--card-budget", None), None);
        assert_eq!(budget_mb("--card-budget", Some(0)), None);
        assert_eq!(budget_mb("--card-budget", Some(64)), Some(LEAST_BUDGET_MB));
        assert_eq!(budget_mb("--stream-budget", Some(1536)), Some(1536));
        assert_eq!(budget_mb("--stream-budget", Some(6144)), Some(6144));
    }

    #[test]
    fn the_developer_override_lets_a_refused_value_through() {
        dev_for_this_thread(Some(false));
        assert!(locked("rt_local_shadows"));
        assert!(refuse("test_refuse", "high", "the test", "medium"));
        dev_for_this_thread(Some(true));
        assert!(!locked("rt_local_shadows"));
        assert!(!refuse("test_refuse", "high", "the test", "medium"));
        dev_for_this_thread(None);
    }

    #[test]
    fn a_line_is_said_once_per_key_and_value() {
        assert!(first("test_key", "1"));
        assert!(!first("test_key", "1"));
        assert!(first("test_key", "2"));
    }
}

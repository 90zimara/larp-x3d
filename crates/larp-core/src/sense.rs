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

/// A developer's run (`LARP_DEV=1`): the switches in [`BREAKING`] take effect.
pub fn dev() -> bool {
    crate::switch::on("LARP_DEV")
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
pub const BREAKING: &[Breaking] = &[
    Breaking {
        name: "LARP_NVIDIA_SHADOW_REPLACE",
        bad: &["1"],
        breaks: "the shadows: 16 x 16 blocks with soft or lamp shadows above Low; NVIDIA 616.x drivers run out of memory compiling it",
        evidence: "#180, 6049d96b2, gamingwithhomie/larp #249",
    },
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
    // Not in 1.2.4 (perf/shader-overhead, d39461caf); here so they are held back the day they land.
    Breaking {
        name: "LARP_SHIFT_CLAMP",
        bad: &[],
        breaks: "the card: device removed at load",
        evidence: "runs PERF-SO-arm1 and PERF-SO-arm2 (with LARP_CLAMP_RANGE), 2026-12-06",
    },
    Breaking {
        name: "LARP_CLAMP_RANGE",
        bad: &[],
        breaks: "the card: device removed at load",
        evidence: "runs PERF-SO-arm1 and PERF-SO-arm2 (with LARP_SHIFT_CLAMP), 2026-12-06",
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
    let dev = dev();
    for (b, value) in held_back(|name| std::env::var(name).ok()) {
        if dev {
            tracing::warn!("settings: {}={value} breaks {} ({}); used because LARP_DEV=1", b.name, b.breaks, b.evidence);
        } else {
            blocked(b.name, &value, b.breaks, "it unset (LARP_DEV=1 lets a developer try it)");
            // SAFETY: the caller's: no other thread yet.
            unsafe { std::env::remove_var(b.name) };
        }
    }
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

    fn env<'a>(set: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| set.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned())
    }

    fn names(set: &[(&str, &str)]) -> Vec<&'static str> {
        held_back(env(set)).into_iter().map(|(b, _)| b.name).collect()
    }

    #[test]
    fn breaking_values_are_held_back_and_others_pass() {
        assert_eq!(names(&[("LARP_NVIDIA_SHADOW_REPLACE", "1")]), ["LARP_NVIDIA_SHADOW_REPLACE"]);
        assert_eq!(names(&[("LARP_NVIDIA_SHADOW_REPLACE", " 1 ")]), ["LARP_NVIDIA_SHADOW_REPLACE"]);
        assert!(names(&[("LARP_NVIDIA_SHADOW_REPLACE", "0")]).is_empty());
        assert_eq!(names(&[("LARP_AMD_GLASS_PREPASS", "1")]), ["LARP_AMD_GLASS_PREPASS"]);
        assert_eq!(names(&[("LARP_NO_SCREEN_GRADIENT", "1")]), ["LARP_NO_SCREEN_GRADIENT"]);
        assert!(names(&[("LARP_NO_SCREEN_GRADIENT", "0")]).is_empty());
        // Any on word of a plain switch.
        assert_eq!(names(&[("LARP_SHIFT_CLAMP", "on"), ("LARP_CLAMP_RANGE", "1")]), ["LARP_SHIFT_CLAMP", "LARP_CLAMP_RANGE"]);
        assert!(names(&[("LARP_SHIFT_CLAMP", "0"), ("LARP_CLAMP_RANGE", "off"), ("LARP_RT_FAST_TRACE", "1")]).is_empty());
        assert!(names(&[]).is_empty());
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
    fn a_line_is_said_once_per_key_and_value() {
        assert!(first("test_key", "1"));
        assert!(!first("test_key", "1"));
        assert!(first("test_key", "2"));
    }
}

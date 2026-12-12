//! `LARP_MEM_GUARD` (on by default; `=0` as before): the card-memory
//! give-backs written for small cards (1.4, each off by default) on every
//! card, for a 16 GB card whose budget is held down by a second screen and
//! other programs.
//!
//! On a 16 GB card at 4K (DLSS, frame generation, ray tracing) with the
//! system's budget at 13.1-13.7 GB the title and the layer sit at 92-97% of
//! the budget for the whole session. The memory watch's trim waits for 100%
//! (a full card is not trimmed, 1.2.4.1), where it holds nothing; a burst of
//! placed buffers (geometry, ray tracing) at 96% made four 128 MiB card heaps
//! on demand (+536 MB) with 124 MB free in the 16 held, the system's budget
//! then fell 400 MB, and the card stayed past it for the rest of the run with
//! 1.75 GB free inside the layer's heaps: 30-44 ms a frame waiting for the
//! card, 15-20 fps (12-dic, x3d-7). With the guard, where their own variable
//! is unset:
//! - `LARP_HEAPS_BUDGET`: a card heap past the target is 32 MiB, after a
//!   second look at the free space and a trim;
//! - `LARP_HEAPS_FREE_RANGES`: at 95% idle chunks go back after 250 ms and
//!   every empty card heap is released;
//! - `LARP_SPIKE_GIVE_BACK`: what a burst left empty goes back once under
//!   the budget;
//! - `LARP_KEPT_AGAIN`: kept textures asked for again are protected (858 of
//!   every 1,000 dropped were asked for again, 246 GB in 70 minutes).
//!
//! The memory watch's trim is left at 100%: a card that sits at 92-97% by
//! design would hold a trim at 95% for good (it lets go 5 points under), as the
//! 90% trim did on a 4090 (1.2.4.1); `LARP_MEM_TRIM_PCT` sets it.
//!
//! A switch's own value wins: `1` on, anything else off.

use std::sync::OnceLock;

/// `LARP_MEM_GUARD` (on unless `0`), read once.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = guard_value(std::env::var("LARP_MEM_GUARD").ok().as_deref());
        tracing::info!(
            on,
            "card memory guard (LARP_MEM_GUARD, on by default; =0 as before): LARP_HEAPS_BUDGET, \
             LARP_HEAPS_FREE_RANGES, LARP_SPIKE_GIVE_BACK and LARP_KEPT_AGAIN on where their own variable is unset"
        );
        on
    })
}

fn guard_value(v: Option<&str>) -> bool {
    v.is_none_or(|v| v.trim() != "0")
}

/// Whether the switch `name` is on: its own value where set (`1` on,
/// anything else off), else the guard's ([`on`]).
pub(crate) fn switch(name: &str) -> bool {
    switch_value(std::env::var(name).ok().as_deref(), on)
}

fn switch_value(own: Option<&str>, guard: impl FnOnce() -> bool) -> bool {
    match own {
        Some(v) => v.trim() == "1",
        None => guard(),
    }
}

#[cfg(test)]
#[test]
fn a_switch_set_wins_over_the_guard() {
    assert!(guard_value(None), "on by default");
    assert!(!guard_value(Some(" 0 ")));
    assert!(guard_value(Some("1")));
    assert!(switch_value(Some("1"), || false));
    assert!(!switch_value(Some("0"), || true), "=0 turns one piece off under the guard");
    assert!(!switch_value(Some(""), || true));
    assert!(switch_value(None, || true));
    assert!(!switch_value(None, || false), "LARP_MEM_GUARD=0: as before");
}

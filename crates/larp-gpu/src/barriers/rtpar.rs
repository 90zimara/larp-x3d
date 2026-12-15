//! `LARP_RT_PARALLEL_BUILDS` (on by default, `0` turns it off; the Atlas package's Loom C50A, C65A, C66 and
//! C67A, GPL-3.0-or-later, CREDITS.md): back-to-back host ray-tracing build calls of the same
//! level overlap on the card.
//!
//! Each build call of the layer's ([`crate::rt`] `record_jobs`) is fenced by a global barrier
//! before its builds and one after them, so the title's one-structure-a-call bottom levels run
//! one at a time. With the switch, the barrier after a call's builds is not recorded at once:
//! it is held on the list ([`defer`]) with the GPU address ranges the builds wrote (their
//! destinations and scratch). A next call of the same level (bottom after bottom, top after
//! top) whose ranges meet none of those, with nothing of the title's recorded in between,
//! leaves out its barrier before the builds ([`prepare`]) and adds its ranges to the held
//! ones, so both calls' builds run side by side. The held barrier is recorded ([`settle`])
//! before anything else goes into the list: any title call that records work, a title
//! barrier, a wait of the layer's own, the layer's work in the middle of the list, a call of
//! the other level, a call whose ranges meet the held ones, and the list's close.
//!
//! What a call's builds read that the layer wrote in the same call (decoded indices,
//! positions, instance descriptions: buffers new to the call) is ordered by the call's own
//! barriers after those passes; the copies of positions it writes are read by no build.
//! Scratch and destinations are the only memory two builds share, hence the ranges.
//!
//! Only with `LARP_RT_ENHANCED_BARRIERS` (on by default): the held barrier is an enhanced
//! global one, with the syncs of the barrier it stands for (`crate::rt` `post_build_syncs`:
//! with `LARP_RT_POST_BUILD_SYNC`, on by default, the position copies' compute writes before
//! and every shader stage after on a direct list), widened by structure copies. Picture risk: a structure read before its build finished shows as missing or
//! flickering ray-traced shadows or reflections; a card fault at worst. Line every 30 s.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use super::{
    ACCESS_COPY_SOURCE, ACCESS_RTAS_READ, ACCESS_RTAS_WRITE, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, Global,
    SYNC_BUILD_RTAS, SYNC_COMPUTE_SHADING, SYNC_COPY, SYNC_COPY_RTAS,
};
use crate::host::HostList;

/// Whether the switch is on (read once; logged once).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on_by_default("LARP_RT_PARALLEL_BUILDS");
        if on {
            tracing::info!(
                "ray tracing: back-to-back build calls of the same level overlap on the card (LARP_RT_PARALLEL_BUILDS, on by default)"
            );
        }
        on
    })
}

/// A host list's held barrier after builds.
#[derive(Default)]
pub(crate) struct RtState {
    held: AtomicBool,
    inner: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    /// The held builds are of top levels.
    top: bool,
    /// The GPU address ranges `[start, end)` the held builds write.
    ranges: Vec<(u64, u64)>,
    /// The syncs (before, after) of the barrier each held call stands for, together.
    syncs: [u32; 2],
}

/// Why a call's builds did or did not overlap the held ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Prep {
    /// Same level, disjoint ranges: the barrier before the builds is left out.
    Overlap,
    /// Nothing held (the first call, or something was recorded in between).
    First,
    /// Builds of the other level are held: recorded first.
    Level,
    /// The ranges meet the held ones: recorded first.
    Ranges,
}

const C_OVERLAP_BOTTOM: usize = 0;
const C_OVERLAP_TOP: usize = 1;
const C_FIRST: usize = 2;
const C_LEVEL: usize = 3;
const C_RANGES: usize = 4;
const C_SETTLED: usize = 5;
static C: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// The barrier held after builds whose own barrier would have had `syncs` (before, after;
/// `crate::rt` `post_build_syncs`): those, and the builds (and a compute or structure copy
/// before them) to compute, builds and copies after.
pub(crate) fn post_global(syncs: [u32; 2]) -> Global {
    Global {
        sync: [
            syncs[0] | SYNC_BUILD_RTAS | SYNC_COPY_RTAS | SYNC_COMPUTE_SHADING,
            syncs[1] | SYNC_COMPUTE_SHADING | SYNC_BUILD_RTAS | SYNC_COPY_RTAS | SYNC_COPY,
        ],
        access: [
            ACCESS_RTAS_WRITE | ACCESS_UNORDERED_ACCESS,
            ACCESS_RTAS_READ | ACCESS_SHADER_RESOURCE | ACCESS_UNORDERED_ACCESS | ACCESS_COPY_SOURCE,
        ],
    }
}

/// Whether any range of `a` meets any of `b` (half-open).
pub(crate) fn ranges_meet(a: &[(u64, u64)], b: &[(u64, u64)]) -> bool {
    a.iter().any(|&(s1, e1)| b.iter().any(|&(s2, e2)| s1 < e2 && s2 < e1))
}

/// What [`prepare`] decides for a call of level `top` writing `ranges` over `held` (`None`:
/// nothing held).
fn decide(held: Option<(bool, &[(u64, u64)])>, top: bool, ranges: &[(u64, u64)]) -> Prep {
    match held {
        None => Prep::First,
        Some((held_top, _)) if held_top != top => Prep::Level,
        Some((_, held)) if ranges_meet(held, ranges) => Prep::Ranges,
        Some(_) => Prep::Overlap,
    }
}

/// A build call of level `top` writing `ranges` is about to be recorded into `list`, after its
/// input passes: on [`Prep::Overlap`] its ranges join the held ones and the caller leaves out
/// its barrier before the builds; otherwise anything held is recorded now.
pub(crate) fn prepare(list: &HostList, ranges: &[(u64, u64)], top: bool) -> Prep {
    let s = &list.loom.rt;
    let prep = if s.held.load(Relaxed) {
        let mut h = s.inner.lock().unwrap_or_else(|e| e.into_inner());
        let prep = decide(Some((h.top, &h.ranges)), top, ranges);
        if prep == Prep::Overlap {
            h.ranges.extend_from_slice(ranges);
        }
        prep
    } else {
        Prep::First
    };
    let i = match prep {
        Prep::Overlap if top => C_OVERLAP_TOP,
        Prep::Overlap => C_OVERLAP_BOTTOM,
        Prep::First => C_FIRST,
        Prep::Level => C_LEVEL,
        Prep::Ranges => C_RANGES,
    };
    C[i].fetch_add(1, Relaxed);
    if prep != Prep::Overlap {
        settle(list);
    }
    prep
}

/// The barrier after a call's builds of level `top` that wrote `ranges` is held on `list`
/// (recorded by [`settle`]); `syncs`: the syncs that barrier would have had.
pub(crate) fn defer(list: &HostList, ranges: &[(u64, u64)], top: bool, syncs: [u32; 2]) {
    let s = &list.loom.rt;
    let mut h = s.inner.lock().unwrap_or_else(|e| e.into_inner());
    if s.held.load(Relaxed) {
        // (an overlapped call: its ranges joined in [`prepare`])
        h.syncs = [h.syncs[0] | syncs[0], h.syncs[1] | syncs[1]];
    } else {
        h.top = top;
        h.ranges.clear();
        h.ranges.extend_from_slice(ranges);
        h.syncs = syncs;
        s.held.store(true, Relaxed);
    }
}

/// Anything else is about to be recorded into `list`: a held barrier is recorded first.
#[inline]
pub(crate) fn settle(list: &HostList) {
    if list.loom.rt.held.load(Relaxed) {
        settle_slow(list);
    }
}

#[cold]
fn settle_slow(list: &HostList) {
    let s = &list.loom.rt;
    let mut h = s.inner.lock().unwrap_or_else(|e| e.into_inner());
    if !s.held.swap(false, Relaxed) {
        return;
    }
    h.ranges.clear();
    let global = post_global(h.syncs);
    super::record(&list.list7, &[global], &[]);
    super::edges::called(list, super::edges::Site::RtHeld, &[global], &[]);
    C[C_SETTLED].fetch_add(1, Relaxed);
}

/// The list was opened (or reset): nothing held.
pub(crate) fn opened(list: &HostList) {
    let s = &list.loom.rt;
    if s.held.swap(false, Relaxed) {
        s.inner.lock().unwrap_or_else(|e| e.into_inner()).ranges.clear();
    }
}

/// Every 30 s while on (the Loom line's clock), what it did per frame.
pub(crate) fn report(frames: f64) {
    if !on() {
        return;
    }
    let per = |i: usize| C[i].swap(0, Relaxed) as f64 / frames.max(1.0);
    let [bottom, top, first, level, ranges, settled] =
        [C_OVERLAP_BOTTOM, C_OVERLAP_TOP, C_FIRST, C_LEVEL, C_RANGES, C_SETTLED].map(per);
    tracing::info!(
        overlapped_bottom = format_args!("{bottom:.1}"),
        overlapped_top = format_args!("{top:.1}"),
        nothing_held = format_args!("{first:.1}"),
        other_level = format_args!("{level:.1}"),
        ranges_met = format_args!("{ranges:.1}"),
        held_barriers_recorded = format_args!("{settled:.1}"),
        "ray tracing: LARP_RT_PARALLEL_BUILDS per frame over the last 30 s (build calls)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_meet_half_open() {
        assert!(!ranges_meet(&[(0x1000, 0x2000)], &[(0x2000, 0x3000)]));
        assert!(ranges_meet(&[(0x1000, 0x2000)], &[(0x1fff, 0x3000)]));
        assert!(ranges_meet(&[(0x1000, 0x2000), (0x5000, 0x6000)], &[(0x5800, 0x5900)]));
        assert!(!ranges_meet(&[], &[(0x1000, 0x2000)]));
    }

    #[test]
    fn a_call_overlaps_only_the_same_level_and_disjoint_ranges() {
        let held = [(0x1000u64, 0x2000u64)];
        assert_eq!(decide(None, false, &[(0x3000, 0x4000)]), Prep::First);
        assert_eq!(decide(Some((false, &held)), false, &[(0x3000, 0x4000)]), Prep::Overlap);
        assert_eq!(decide(Some((true, &held)), true, &[(0x3000, 0x4000)]), Prep::Overlap);
        assert_eq!(decide(Some((false, &held)), true, &[(0x3000, 0x4000)]), Prep::Level);
        assert_eq!(decide(Some((true, &held)), false, &[(0x3000, 0x4000)]), Prep::Level);
        assert_eq!(decide(Some((false, &held)), false, &[(0x1800, 0x1900)]), Prep::Ranges);
    }

    #[test]
    fn the_held_barrier_orders_builds_and_structure_copies_for_compute_builds_and_copies() {
        let g = post_global([SYNC_BUILD_RTAS, SYNC_COMPUTE_SHADING | SYNC_BUILD_RTAS | SYNC_COPY]);
        assert_ne!(g.sync[0] & SYNC_BUILD_RTAS, 0);
        assert_ne!(g.sync[0] & SYNC_COPY_RTAS, 0);
        for s in [SYNC_COMPUTE_SHADING, SYNC_BUILD_RTAS, SYNC_COPY_RTAS, SYNC_COPY] {
            assert_ne!(g.sync[1] & s, 0);
        }
        assert_ne!(g.access[0] & ACCESS_RTAS_WRITE, 0);
        assert_ne!(g.access[1] & ACCESS_RTAS_READ, 0);
        assert_ne!(g.access[1] & ACCESS_COPY_SOURCE, 0);
    }

    #[test]
    fn the_held_barrier_keeps_the_post_build_syncs() {
        // (`LARP_RT_POST_BUILD_SYNC` on a direct list: every shader stage after, the position
        // copies' compute writes before)
        let g = post_global([SYNC_BUILD_RTAS | SYNC_COMPUTE_SHADING, SYNC_COMPUTE_SHADING | SYNC_BUILD_RTAS | SYNC_COPY | super::super::SYNC_ALL_SHADING]);
        assert_ne!(g.sync[1] & super::super::SYNC_ALL_SHADING, 0);
        assert_ne!(g.sync[0] & SYNC_COMPUTE_SHADING, 0);
        // (on a compute list no graphics stage: D3D12 refuses one there)
        let c = post_global([SYNC_BUILD_RTAS | SYNC_COMPUTE_SHADING, SYNC_COMPUTE_SHADING | SYNC_BUILD_RTAS | SYNC_COPY]);
        assert_eq!(c.sync[1] & super::super::SYNC_ALL_SHADING, 0);
    }
}

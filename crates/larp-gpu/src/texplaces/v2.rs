//! `LARP_MIDLAYER_BUDGET=atlas` (the default since 1.3 RC4; `=0` turns the budget off): the Atlas package's
//! mid-layer budget v2 (its updates C36, C37 and C40), the drop order of the
//! kept textures by the map's places and the play-learned ones, ported from
//! the Atlas package (GPL-3.0-or-later, CREDITS.md).
//!
//! - **The map's places first** (`crate::texatlas`): each texture's cells
//!   from the map's objects; then the cells learned in play
//!   ([`super::Places`], `tex-places-v2.tsv`), learned only at fine hand-outs
//!   and growths (first level [`FINE_FIRST`] or finer: a coarse hand-out of a
//!   far object says nothing of where it is). Learned `general` (cells
//!   [`GENERAL_M`] apart or [`super::MOST_CELLS`] of them) wins over one map
//!   cell: props and terrain the title places at run time.
//! - **Range by level:** a kept level set whose first level is `f` is wanted
//!   within `keep_m * 2^min(f, 3)` ([`range_m`]): each band of the title
//!   doubles the distance, so distant coarse levels are not taken for far.
//! - **Young ones kept:** a far texture kept for fewer than
//!   [`MIN_AGE_FRAMES`] frames, and an unknown one kept for fewer than
//!   [`UNKNOWN_MIN_AGE_FRAMES`], waits at the back of `general` instead.
//! - **General families:** mip files listed in `tex-general-pools.txt` (peds,
//!   vehicles, weapons, effects, UI) are general.
//! - **Tier, then age (C40):** in `general` and `unknown` the fine levels
//!   (first 0, 1: the large ones) go before the small shared base levels
//!   (2, 3), least recently kept first within a tier ([`tier_age_key`]).
//! - **Off the handles' lock:** the order is made on the place thread
//!   ([`tick`], about four times a second, only when the kept bytes are near
//!   their cap, the player's cell changed or the last order ran out) from a
//!   copy of the kept side (`crate::mips::kept_snapshot`); `Store::drop_next`
//!   takes the newest one ([`take_order`]).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{FAR, GENERAL, NEAR, Places, UNKNOWN};

/// The table of places learned in play under this order (fine levels only).
pub(super) const FILE: &str = "tex-places-v2.tsv";
/// Mip files of the general families (`path_hash[<TAB>pool]`, hex).
pub(super) const POOLS_FILE: &str = "tex-general-pools.txt";
/// A texture whose learned cells span this many metres is general.
pub(super) const GENERAL_M: f32 = 300.0;
/// Hand-outs and growths at this first level or finer teach a place.
pub(super) const FINE_FIRST: u32 = 1;
/// Frames a texture is kept before it may go as far (younger: kept back).
const MIN_AGE_FRAMES: u64 = 150;
/// Frames an unknown texture is kept before it may go as unknown (~20 s).
const UNKNOWN_MIN_AGE_FRAMES: u64 = 600;
/// Seconds between orders when nothing else asks for one.
const REORDER_S: u64 = 3;

const CELL: f32 = crate::place::CELL_XY;

/// The general families' mip files (`tex-general-pools.txt`): the pipeline
/// cache folder's if there is one there, else the program's
/// (`crate::texatlas::embedded_pools`).
pub(super) fn read_pools() -> std::collections::HashSet<u32> {
    let text = crate::pipeline::cache_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join(POOLS_FILE)).ok())
        .or_else(crate::texatlas::embedded_pools);
    let mut pools = std::collections::HashSet::new();
    for line in text.as_deref().unwrap_or("").lines() {
        if let Some(h) = line.split('\t').next().and_then(|h| u32::from_str_radix(h.trim(), 16).ok()) {
            pools.insert(h);
        }
    }
    pools
}

/// The keep range of a kept level set whose first level is `first`.
pub(super) fn range_m(keep: f32, first: u32) -> f32 {
    keep * f32::from(1u16 << first.min(3))
}

/// The sort key in `general` and `unknown` (lower goes first): the mip tier
/// (first level 0..3), then `since` (least recently kept first).
fn tier_age_key(first: u32, since: u64) -> f32 {
    let tier = first.min(3) as f32;
    tier * 1.0e7 + (since.min(9_999_999) as f32)
}

/// Squared distance from the centre of cell `c` to `p`.
fn cell_dist2(c: (i32, i32), p: [f32; 2]) -> f32 {
    let dx = c.0 as f32 * CELL + CELL * 0.5 - p[0];
    let dy = c.1 as f32 * CELL + CELL * 0.5 - p[1];
    dx * dx + dy * dy
}

/// The class of the kept level set `name` (path, index, first level), kept
/// `age` frames, and its key within the class (lower goes first), for the
/// player at `at` (position, point ahead, keep range; none: unknown).
pub(super) fn rank(
    at: Option<([f32; 2], Option<[f32; 2]>, f32)>,
    places: &Places,
    name: (u32, u32, u32),
    since: u64,
    age: u64,
) -> (u8, f32) {
    let by_age = tier_age_key(name.2, since);
    let Some((p, q, keep)) = at else { return (UNKNOWN, by_age) };
    if places.pools.contains(&name.0) {
        return (GENERAL, by_age);
    }
    let learned = places.map.get(&(name.0, name.1));
    if learned.is_some_and(|p| p.general) {
        return (GENERAL, by_age);
    }
    let atlas = crate::texatlas::get((name.0, name.1));
    if atlas.is_some_and(|p| p.general) {
        return (GENERAL, by_age);
    }
    if atlas.is_none() && learned.is_none() {
        return if age < UNKNOWN_MIN_AGE_FRAMES { (GENERAL, by_age) } else { (UNKNOWN, by_age) };
    }
    let mut d2 = f32::INFINITY;
    for src in [atlas, learned].into_iter().flatten() {
        for &c in &src.cells {
            d2 = d2.min(cell_dist2(c, p));
            if let Some(q) = q {
                d2 = d2.min(cell_dist2(c, q));
            }
        }
    }
    let range = range_m(keep, name.2);
    let limit = range + CELL * 0.71;
    let d = d2.sqrt();
    if d2 > limit * limit {
        if age < MIN_AGE_FRAMES {
            return (GENERAL, by_age);
        }
        return (FAR, -d / range);
    }
    (NEAR, -d / range)
}

/// A drop order: the kept level sets (path, index, first) with their
/// `since`, class and distance (m; NaN unless far or near), the first to go
/// last (to pop).
pub(crate) type Order = Vec<((u32, u32, u32), u64, u8, f32)>;

/// The newest order made on the place thread, not taken yet.
static ORDER: Mutex<Option<Order>> = Mutex::new(None);
/// The last order ran out: make one at the next [`tick`].
static WANT: AtomicBool = AtomicBool::new(true);
/// Copies of the kept side taken (under the handles' lock): µs, sum and most.
pub(super) static SNAP_US: AtomicU64 = AtomicU64::new(0);
pub(super) static SNAP_US_MAX: AtomicU64 = AtomicU64::new(0);

/// The newest order, if one was made since the last take.
pub(crate) fn take_order() -> Option<Order> {
    ORDER.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// The order in use ran out.
pub(crate) fn want_order() {
    WANT.store(true, Relaxed);
}

/// On the place thread, about four times a second (`crate::place::publish`):
/// a new order when the player's cell changed, the last ran out, or
/// [`REORDER_S`] passed, and only while the kept bytes are near their cap
/// (`crate::mips::kept_near_cap`) or an order was asked for.
pub(crate) fn tick() {
    static LAST: Mutex<Option<(u64, Instant)>> = Mutex::new(None);
    if super::mode() != super::Mode::Atlas {
        return;
    }
    if !WANT.load(Relaxed) && !crate::mips::kept_near_cap() {
        return;
    }
    let generation = crate::place::generation();
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let due = match *last {
            None => true,
            Some((g, at)) => g != generation || WANT.load(Relaxed) || at.elapsed() >= Duration::from_secs(REORDER_S),
        };
        if !due {
            return;
        }
        *last = Some((generation, Instant::now()));
    }
    WANT.store(false, Relaxed);
    let began = Instant::now();
    let (kept, ticks, frame) = crate::mips::kept_snapshot();
    let snap_us = u64::try_from(began.elapsed().as_micros()).unwrap_or(u64::MAX);
    SNAP_US.fetch_add(snap_us, Relaxed);
    SNAP_US_MAX.fetch_max(snap_us, Relaxed);
    if kept.is_empty() {
        return;
    }
    let began = Instant::now();
    let order = order_of(&kept, &ticks, frame);
    let us = u64::try_from(began.elapsed().as_micros()).unwrap_or(u64::MAX);
    super::ORDERS.fetch_add(1, Relaxed);
    super::ORDER_US.fetch_add(us, Relaxed);
    super::ORDER_US_MAX.fetch_max(us, Relaxed);
    super::ORDER_LEN_MAX.fetch_max(kept.len() as u64, Relaxed);
    *ORDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(order);
}

/// The frame a texture kept at `since` was kept in, from the (tick, frame)
/// samples `ticks` (oldest first); none: older than the samples.
fn frame_of(ticks: &[(u64, u64)], since: u64) -> Option<u64> {
    let i = ticks.partition_point(|&(t, _)| t <= since);
    (i > 0).then(|| ticks[i - 1].1)
}

fn order_of(kept: &[((u32, u32, u32), u64)], ticks: &[(u64, u64)], frame: u64) -> Order {
    let ranker = super::Ranker::now();
    let mut ranked: Vec<(u8, f32, usize)> = super::with_places(|places| {
        kept.iter()
            .enumerate()
            .map(|(i, &(name, since))| {
                let age = frame_of(ticks, since).map_or(u64::MAX, |f| frame.saturating_sub(f));
                let (class, key) = rank(ranker.at, places, name, since, age);
                (class, key, i)
            })
            .collect()
    });
    ranked.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
    let keep = ranker.at.map_or(0.0, |a| a.2);
    ranked
        .into_iter()
        .map(|(class, key, i)| {
            let (name, since) = kept[i];
            let d = if class == FAR || class == NEAR { -key * range_m(keep, name.2) } else { f32::NAN };
            (name, since, class, d)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::{Place, Places};
    use super::*;

    #[test]
    fn ranks_by_range_of_the_level_and_keeps_young_ones() {
        let mut places = Places::default();
        places.map.insert((1, 0), Place { cells: vec![(40, 0)], general: false }); // 1 km away
        places.map.insert((1, 1), Place { cells: vec![(1, 0)], general: false }); // 37 m away
        places.map.insert((1, 2), Place { cells: Vec::new(), general: true });
        places.pools.insert(7);
        let at = Some(([0.0, 0.0], None, 300.0));
        let old = MIN_AGE_FRAMES;
        assert_eq!(rank(at, &places, (1, 0, 0), 5, old).0, FAR);
        // Young far and unknown ones wait in general.
        assert_eq!(rank(at, &places, (1, 0, 0), 5, 10).0, GENERAL);
        assert_eq!(rank(at, &places, (9, 9, 0), 5, 10).0, GENERAL);
        // A coarse set (first 2: range 1,200 m) of the 1 km texture is near.
        assert_eq!(rank(at, &places, (1, 0, 2), 5, old).0, NEAR);
        assert_eq!(rank(at, &places, (1, 1, 0), 5, old).0, NEAR);
        assert_eq!(rank(at, &places, (1, 2, 0), 5, old).0, GENERAL);
        // A general family's mip file.
        assert_eq!(rank(at, &places, (7, 3, 0), 5, old).0, GENERAL);
        assert_eq!(rank(at, &places, (9, 9, 0), 5, 300).0, GENERAL);
        assert_eq!(rank(at, &places, (9, 9, 0), 5, UNKNOWN_MIN_AGE_FRAMES).0, UNKNOWN);
        // No position: unknown.
        assert_eq!(rank(None, &places, (1, 0, 0), 5, old).0, UNKNOWN);
        // Ahead of a car: near the point ahead is near.
        let car = Some(([0.0, 0.0], Some([1000.0, 0.0]), 400.0));
        assert_eq!(rank(car, &places, (1, 0, 0), 5, old).0, NEAR);
    }

    #[test]
    fn frames_of_kept_ticks() {
        let ticks = [(10, 100), (20, 101), (30, 105)];
        assert_eq!(frame_of(&ticks, 5), None);
        assert_eq!(frame_of(&ticks, 10), Some(100));
        assert_eq!(frame_of(&ticks, 25), Some(101));
        assert_eq!(frame_of(&ticks, 99), Some(105));
    }

    #[test]
    fn fine_large_levels_go_before_coarse_base_levels() {
        assert!(tier_age_key(0, 5000) < tier_age_key(1, 10));
        assert!(tier_age_key(1, 5000) < tier_age_key(2, 10));
        assert!(tier_age_key(2, 5000) < tier_age_key(3, 10));
        assert!(tier_age_key(0, 10) < tier_age_key(0, 5000));
        assert!(tier_age_key(3, 10) < tier_age_key(3, 5000));
    }

    #[test]
    fn range_doubles_per_level_up_to_three() {
        assert_eq!(range_m(300.0, 0), 300.0);
        assert_eq!(range_m(300.0, 2), 1200.0);
        assert_eq!(range_m(300.0, 9), 2400.0);
    }
}

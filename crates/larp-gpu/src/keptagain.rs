//! Kept textures asked for again soon after their drop keep their place
//! (`LARP_KEPT_AGAIN=0|1`, off; 1.4, larp-dilih #61).
//!
//! **Why.** The kept mip textures are a cache (`crate::mips` `Store`): a
//! texture no handle shows any more stays on the card until the kept cap or
//! the card's budget drops it, the oldest (or by `LARP_MIDLAYER_BUDGET`'s
//! order) first. On small cards nearly every drop came back: 868 of every
//! 1,000 dropped textures were asked for again on #313's 3070 (29 GB dropped
//! and read again in 14 minutes), 908 on #311's 9070 XT, 902-923 on the
//! parlour's 3070, and 713-802 on a 5080 inside the parlour. A drop that comes
//! back is an IO read, a decode and a copy for nothing, and the texture is on
//! the card again at once: the cache is cycling a working set larger than
//! itself, where least-recently-kept keeps none of it.
//!
//! **What.** A texture whose name (mip file, index, first level) is asked for
//! again within [`AGAIN_MS`] of its drop is protected (a segmented cache's
//! protected part, as SLRU or 2Q): while it is, and it is found again (or
//! asked again) within [`PROTECT_MS`] each time, it is passed over when it
//! comes up to be dropped: kept as if just kept, and the next one goes in its
//! place. The protected names are at most [`PROTECTED_SHARE`] of the kept
//! textures' count, so a cycle larger than the cache keeps that part of
//! itself instead of none, and one-off textures still go first. A pass over
//! is bounded: at most one per kept texture each frame (`crate::mips`), so a
//! cache of protected textures still drops when the budget asks, and no drop
//! is refused outright.
//!
//! **Measure.** `again_per_1000_drops` of the mid-layer's 30 s line
//! (`crate::texplaces`), the same in every mode (aim: from about 900 to well
//! under 300 on a small card), and this module's own 30 s line with the switch:
//! drops, asked again (per 1,000; within [`AGAIN_MS`]), second chances given
//! and the bytes they kept. Compare with `LARP_MIDLAYER_BUDGET=age` (oldest
//! first, counted) as the baseline arm.
//!
//! Everything here runs under the handles' lock (`crate::mips`), as the store
//! does; the counts are atomics the 30 s line reads.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// A kept texture's name: mip file (path hash), index, first level.
pub(crate) type Key = (u32, u32, u32);

/// A re-ask within this long of the drop is a thrash (protects the name).
const AGAIN_MS: u64 = 60_000;
/// A protected name not found or asked again in this long is not any more.
const PROTECT_MS: u64 = 300_000;
/// The protected names' most share of the kept textures' count, as a
/// fraction (numerator, denominator).
pub(crate) const PROTECTED_SHARE: (usize, usize) = (3, 4);
/// Names remembered in each table; past it the oldest half goes.
const MOST_NAMES: usize = 65_536;

/// `LARP_KEPT_AGAIN` (off unless `1`), read once.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_KEPT_AGAIN").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!(
                "LARP_KEPT_AGAIN=1: a kept texture asked for again within {} s of its drop is protected while it is used \
                 at least every {} s (at most {} of {} of the kept textures): when it comes up to be dropped it is kept \
                 as if new and the next one goes",
                AGAIN_MS / 1000,
                PROTECT_MS / 1000,
                PROTECTED_SHARE.0,
                PROTECTED_SHARE.1
            );
        }
        on
    })
}

/// Milliseconds since the first call.
pub(crate) fn now_ms() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// The names dropped lately and the protected ones (under the handles' lock).
#[derive(Default)]
pub(crate) struct Guard {
    /// Dropped: when (ms).
    dropped: HashMap<Key, u64>,
    /// Protected: when last found or asked again (ms).
    protected: HashMap<Key, u64>,
}

impl Guard {
    /// `name` left the card at `now` (no longer protected).
    pub(crate) fn dropped(&mut self, name: Key, now: u64) {
        add(DROPS, 1);
        self.protected.remove(&name);
        if self.dropped.len() >= MOST_NAMES {
            prune(&mut self.dropped, |&at| at);
        }
        self.dropped.insert(name, now);
    }

    /// A change asked for `name` at `now` and the store had none: if it was
    /// dropped within [`AGAIN_MS`], it is protected, where fewer than `limit`
    /// names are ([`limit`]).
    pub(crate) fn asked(&mut self, name: Key, now: u64, limit: usize) {
        let Some(at) = self.dropped.remove(&name) else { return };
        add(AGAIN, 1);
        if now.saturating_sub(at) > AGAIN_MS {
            return;
        }
        add(AGAIN_SOON, 1);
        if self.protected.len() >= limit {
            self.protected.retain(|_, &mut last| now.saturating_sub(last) <= PROTECT_MS);
        }
        if self.protected.len() < limit.min(MOST_NAMES) {
            self.protected.insert(name, now);
        }
    }

    /// A change found `name` kept at `now`: a protected one stays so.
    pub(crate) fn found(&mut self, name: Key, now: u64) {
        if let Some(last) = self.protected.get_mut(&name) {
            *last = now;
        }
    }

    /// `name` (of `bytes`) comes up to be dropped at `now`: whether it is
    /// protected, so passed over (counted).
    pub(crate) fn pass_over(&mut self, name: Key, bytes: u64, now: u64) -> bool {
        let Some(&last) = self.protected.get(&name) else { return false };
        if now.saturating_sub(last) > PROTECT_MS {
            self.protected.remove(&name);
            return false;
        }
        add(CHANCES, 1);
        add(CHANCE_BYTES, bytes);
        true
    }

    /// Names protected now.
    pub(crate) fn holding(&self) -> usize {
        self.protected.len()
    }
}

/// The most names protected with `kept` textures kept ([`PROTECTED_SHARE`]).
pub(crate) fn limit(kept: usize) -> usize {
    kept * PROTECTED_SHARE.0 / PROTECTED_SHARE.1
}

/// Drops the older half of `map` by `at` (a table past [`MOST_NAMES`]).
fn prune<V>(map: &mut HashMap<Key, V>, at: impl Fn(&V) -> u64) {
    let mut times: Vec<u64> = map.values().map(&at).collect();
    let mid = times.len() / 2;
    let (_, &mut cut, _) = times.select_nth_unstable(mid);
    let before = map.len();
    map.retain(|_, v| at(v) >= cut);
    // All of one time: nothing older to drop, so the table starts again.
    if map.len() == before {
        map.clear();
    }
}

/// Counts since the start: drops, asked again (any time, within
/// [`AGAIN_MS`]), drops passed over and their bytes.
const DROPS: usize = 0;
const AGAIN: usize = 1;
const AGAIN_SOON: usize = 2;
const CHANCES: usize = 3;
const CHANCE_BYTES: usize = 4;
static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
/// Names protected at the last trim (for the line).
pub(crate) static HOLDING: AtomicU64 = AtomicU64::new(0);

fn add(at: usize, n: u64) {
    COUNTS[at].fetch_add(n, Relaxed);
}

/// Once a second (the frame line's): the line every 30 s, with the switch.
pub(crate) fn second() {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    static WAS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
    if !on() {
        return;
    }
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let t = last.get_or_insert_with(std::time::Instant::now);
        if t.elapsed() < std::time::Duration::from_secs(30) {
            return;
        }
        *t = std::time::Instant::now();
    }
    let c: [u64; 5] = std::array::from_fn(|i| COUNTS[i].load(Relaxed));
    let d: [u64; 5] = std::array::from_fn(|i| c[i] - WAS[i].swap(c[i], Relaxed));
    tracing::info!("{}", line(&c, &d, HOLDING.load(Relaxed)));
}

fn per_1000(n: u64, of: u64) -> f64 {
    n as f64 * 1000.0 / of.max(1) as f64
}

/// The 30 s line: the run's counts `c` and the last 30 s's `d`.
fn line(c: &[u64; 5], d: &[u64; 5], holding: u64) -> String {
    format!(
        "kept textures asked again (LARP_KEPT_AGAIN=1): the last 30 s: drops {}, asked again {} ({:.1} per 1000 drops; \
         within {} s {}), drops passed over (protected) {} ({} MB kept); the run: drops {}, asked again {} ({:.1} per \
         1000), passed over {} ({} MB); textures protected now {holding}",
        d[DROPS],
        d[AGAIN],
        per_1000(d[AGAIN], d[DROPS]),
        AGAIN_MS / 1000,
        d[AGAIN_SOON],
        d[CHANCES],
        d[CHANCE_BYTES] >> 20,
        c[DROPS],
        c[AGAIN],
        per_1000(c[AGAIN], c[DROPS]),
        c[CHANCES],
        c[CHANCE_BYTES] >> 20,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Key = (1, 2, 0);
    const B: Key = (3, 4, 1);

    #[test]
    fn a_texture_asked_again_soon_is_protected_while_used() {
        let mut g = Guard::default();
        g.dropped(A, 1_000);
        g.asked(A, 5_000, 10);
        assert_eq!(g.holding(), 1);
        assert!(g.pass_over(A, 1 << 20, 6_000));
        assert!(g.pass_over(A, 1 << 20, 7_000), "protected, not a one-time chance");
        // Found again keeps it; unused past PROTECT_MS it is not.
        g.found(A, 100_000);
        assert!(g.pass_over(A, 0, 100_000 + PROTECT_MS));
        assert!(!g.pass_over(A, 0, 100_001 + PROTECT_MS));
        assert_eq!(g.holding(), 0);
    }

    #[test]
    fn a_late_re_ask_or_one_never_dropped_earns_nothing() {
        let mut g = Guard::default();
        g.dropped(A, 0);
        g.asked(A, AGAIN_MS + 1, 10);
        assert!(!g.pass_over(A, 0, AGAIN_MS + 2));
        // Asked with no drop before (a first read): nothing.
        g.asked(B, 10, 10);
        assert!(!g.pass_over(B, 0, 11));
    }

    #[test]
    fn the_protected_names_are_bounded_and_a_drop_ends_protection() {
        let mut g = Guard::default();
        for i in 0..5u32 {
            g.dropped((i, 0, 0), 0);
            g.asked((i, 0, 0), 10, 3);
        }
        assert_eq!(g.holding(), 3);
        assert!(!g.pass_over((4, 0, 0), 0, 20), "past the limit: not protected");
        g.dropped((0, 0, 0), 30);
        assert_eq!(g.holding(), 2);
        assert_eq!(limit(4), 3);
        assert_eq!(limit(1), 0);
    }

    #[test]
    fn a_cycle_larger_than_the_cache_keeps_its_protected_part() {
        // A cache of 4 kept textures, a working set of 6 asked in turn: oldest
        // first misses every ask after the first round; with protection 3 of
        // them stay and only the rest cycle.
        fn run(protect: bool) -> (u64, u64) {
            let mut g = Guard::default();
            let mut kept: std::collections::VecDeque<Key> = std::collections::VecDeque::new();
            let (mut misses, mut asks) = (0u64, 0u64);
            let mut now = 0;
            for _round in 0..50 {
                for i in 0..6u32 {
                    now += 100;
                    let k = (i, 0, 0);
                    asks += 1;
                    if let Some(p) = kept.iter().position(|&x| x == k) {
                        kept.remove(p);
                        g.found(k, now);
                    } else {
                        misses += 1;
                        g.asked(k, now, limit(4));
                    }
                    kept.push_back(k);
                    // Over the cap of 4: drop, passing over the protected (at most once each a pass).
                    let mut passes = 0;
                    while kept.len() > 4 {
                        let oldest = kept.pop_front().unwrap();
                        if protect && passes < kept.len() + 1 && g.pass_over(oldest, 0, now) {
                            kept.push_back(oldest);
                            passes += 1;
                            continue;
                        }
                        g.dropped(oldest, now);
                    }
                }
            }
            (misses, asks)
        }
        let (lru, asks) = run(false);
        let (guarded, _) = run(true);
        assert_eq!(lru, asks, "oldest first misses every ask of a cycle past the cache");
        assert!(guarded * 10 < lru * 6, "protection keeps part of the cycle: {guarded} of {asks} missed");
    }

    #[test]
    fn the_table_is_pruned_to_its_newer_half() {
        let mut m: HashMap<Key, u64> = (0..10u32).map(|i| ((i, 0, 0), u64::from(i))).collect();
        prune(&mut m, |&at| at);
        assert_eq!(m.len(), 5);
        assert!(m.values().all(|&at| at > 4));
    }

    #[test]
    fn the_line_gives_the_rate_per_1000_drops() {
        let c = [1000, 300, 250, 40, 80 << 20];
        let l = line(&c, &c, 12);
        assert!(l.contains("drops 1000, asked again 300 (300.0 per 1000 drops; within 60 s 250)"), "{l}");
        assert!(l.contains("drops passed over (protected) 40 (80 MB kept)"), "{l}");
        assert!(l.ends_with("textures protected now 12"), "{l}");
    }
}

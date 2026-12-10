//! `LARP_FAST_HEAP_PASS=1` (off; A/B) and `LARP_HEAP_HELD_SNAP=1` (off;
//! A/B; with the first): the once-a-frame pass over a heap's buffer views
//! (`crate::draw`, `State::heap_pass`) made cheaper, its result the same.
//!
//! With `LARP_FAST_HEAP_PASS=1` the pass's kept slots (`Picks`) also keep
//! - the watched ranges in an index by start ([`WatchIndex`]): the slots a
//!   change of host copies names are found by a range search, not by a look
//!   at each of some 60,000 watched ranges;
//! - each copy's span as a list ([`Fast::spans`]) changed as slots are put
//!   and taken, not made anew from the spans map at every pass;
//! - and the refreshes go to the list under one lock of its deferred work
//!   (`HostList::refresh_heap_spans`), not one each (some 6,000 a pass).
//!
//! With `LARP_HEAP_HELD_SNAP=1` as well (not in diagnostics builds) the
//! copies only held (`Shadow::only_held`) go to the list as one shared set
//! ([`crate::host::heapspans::HeapHeldSet`]), of 64 buckets of which only
//! those that changed are made again, instead of one `copies_held` entry
//! each; the submission's overlap check (`Touch`, `meet`) reads the set.
//! Such copies are then held even by a second pass in a frame whose
//! whole-copy refreshes are skipped (more holds, never fewer).
//!
//! From LarpCeption (github.com/larpalpatin/LarpCeption, GPL-3.0; commits
//! 53abddc `WatchIndex`, `spans_vec` and f4064c7 `WatchSlots`,
//! `held_snapshot`; there both are on by default, with 2% more frames in
//! its A/B), kept beside this layer's own `Picks` maps, which stay as they
//! are and decide what the pass does when the switches are off.

use std::sync::{Arc, OnceLock};

use crate::host::FastMap;
use crate::shadow::Shadow;

/// Whether `LARP_FAST_HEAP_PASS=1` (asked once).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_FAST_HEAP_PASS").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("LARP_FAST_HEAP_PASS=1: the heap's buffer view pass searches watched ranges by index and refreshes under one lock");
        }
        on
    })
}

/// Whether `LARP_HEAP_HELD_SNAP=1` with [`on`] (asked once; never in
/// diagnostics builds, whose repeat checks look for each held copy).
pub(super) fn held_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var("LARP_HEAP_HELD_SNAP").is_ok_and(|v| v.trim() == "1");
        let on = asked && on() && cfg!(not(feature = "diagnostics"));
        if on {
            tracing::info!(
                "LARP_HEAP_HELD_SNAP=1: the heap pass's held copies go to a list as one shared set"
            );
        } else if asked {
            tracing::warn!(
                "LARP_HEAP_HELD_SNAP=1 needs LARP_FAST_HEAP_PASS=1 (and no diagnostics build): off"
            );
        }
        on
    })
}

/// The slots of one watched range: almost always one.
enum WatchSlots {
    One(u32),
    Many(Vec<u32>),
}

impl WatchSlots {
    fn insert(&mut self, slot: u32) {
        match self {
            WatchSlots::One(s) if *s == slot => {}
            WatchSlots::One(s) => *self = WatchSlots::Many(vec![*s, slot]),
            WatchSlots::Many(v) => {
                if !v.contains(&slot) {
                    v.push(slot);
                }
            }
        }
    }

    /// Takes `slot` out; whether none is left.
    fn remove(&mut self, slot: u32) -> bool {
        match self {
            WatchSlots::One(s) => *s == slot,
            WatchSlots::Many(v) => {
                if let Some(at) = v.iter().position(|&x| x == slot) {
                    v.swap_remove(at);
                }
                if v.len() == 1 {
                    *self = WatchSlots::One(v[0]);
                    false
                } else {
                    v.is_empty()
                }
            }
        }
    }

    fn extend_to(&self, out: &mut Vec<u32>) {
        match self {
            WatchSlots::One(s) => out.push(*s),
            WatchSlots::Many(v) => out.extend_from_slice(v),
        }
    }
}

const SMALL: u64 = 64 << 10;
const MEDIUM: u64 = 4 << 20;

/// The watched ranges `(start, end)` and their slots in three tiers by
/// length: up to 64 KiB and up to 4 MiB by start (with the longest each has
/// held, so a range that meets a change starts at most that far before
/// it), longer ones looked at one by one.
#[derive(Default)]
struct WatchIndex {
    small: std::collections::BTreeMap<(u64, u64), WatchSlots>,
    longest_small: u64,
    medium: std::collections::BTreeMap<(u64, u64), WatchSlots>,
    longest_medium: u64,
    large: FastMap<(u64, u64), WatchSlots>,
}

impl WatchIndex {
    fn insert(&mut self, watch: (u64, u64), slot: u32) {
        let len = watch.1.saturating_sub(watch.0);
        let at = if len <= SMALL {
            self.longest_small = self.longest_small.max(len);
            self.small.entry(watch)
        } else if len <= MEDIUM {
            self.longest_medium = self.longest_medium.max(len);
            self.medium.entry(watch)
        } else {
            match self.large.entry(watch) {
                std::collections::hash_map::Entry::Occupied(mut o) => o.get_mut().insert(slot),
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(WatchSlots::One(slot));
                }
            }
            return;
        };
        match at {
            std::collections::btree_map::Entry::Occupied(mut o) => o.get_mut().insert(slot),
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(WatchSlots::One(slot));
            }
        }
    }

    fn remove(&mut self, watch: (u64, u64), slot: u32) {
        let len = watch.1.saturating_sub(watch.0);
        if len <= SMALL {
            if let Some(at) = self.small.get_mut(&watch)
                && at.remove(slot)
            {
                self.small.remove(&watch);
            }
        } else if len <= MEDIUM {
            if let Some(at) = self.medium.get_mut(&watch)
                && at.remove(slot)
            {
                self.medium.remove(&watch);
            }
        } else if let Some(at) = self.large.get_mut(&watch)
            && at.remove(slot)
        {
            self.large.remove(&watch);
        }
    }

    /// The slots of the ranges that meet one of `changes` (sorted and
    /// joined, `draw::joined`) onto `out`, as `draw::meets` finds them.
    fn meeting(&self, changes: &[(u64, u64)], out: &mut Vec<u32>) {
        for (tier, longest) in [
            (&self.small, self.longest_small),
            (&self.medium, self.longest_medium),
        ] {
            if tier.is_empty() {
                continue;
            }
            for &(start, end) in changes {
                // A range meets [start, end) when it begins before `end` and
                // ends after `start`, so it begins after `start - longest`.
                let lo = start.saturating_sub(longest);
                for (&(_, w_end), at) in tier.range((lo, 0)..(end, 0)) {
                    if w_end > start {
                        at.extend_to(out);
                    }
                }
            }
        }
        for (&watch, at) in &self.large {
            if super::meets(changes, watch) {
                at.extend_to(out);
            }
        }
    }
}

/// What `LARP_FAST_HEAP_PASS` keeps beside a heap's `Picks`.
#[derive(Default)]
pub(super) struct Fast {
    index: WatchIndex,
    /// (copy, lowest start, highest end) of each copy the picked views
    /// read, and where each copy (by pointer) is in it.
    spans: Vec<(Arc<Shadow>, u64, u64)>,
    at: FastMap<usize, usize>,
    /// `LARP_HEAP_HELD_SNAP`.
    held: Option<Held>,
}

/// The copies only held, by bucket, and the set made of them last.
struct Held {
    buckets: [FastMap<usize, Arc<Shadow>>; crate::host::heapspans::BUCKETS],
    /// Buckets changed since the set was made.
    dirty: u64,
    set: Option<Arc<crate::host::heapspans::HeapHeldSet>>,
}

impl Fast {
    pub(super) fn new() -> Fast {
        Fast {
            held: held_on().then(|| Held {
                buckets: std::array::from_fn(|_| FastMap::default()),
                dirty: 0,
                set: None,
            }),
            ..Fast::default()
        }
    }

    pub(super) fn watch_put(&mut self, watch: (u64, u64), slot: u32) {
        self.index.insert(watch, slot);
    }

    pub(super) fn watch_take(&mut self, watch: (u64, u64), slot: u32) {
        self.index.remove(watch, slot);
    }

    pub(super) fn meeting(&self, changes: &[(u64, u64)], out: &mut Vec<u32>) {
        self.index.meeting(changes, out);
    }

    /// The span of the copy at `key` is now `now` (copy, lowest start,
    /// highest end), or gone.
    pub(super) fn span(&mut self, key: usize, now: Option<(&Arc<Shadow>, u64, u64)>) {
        match (self.at.get(&key).copied(), now) {
            (Some(i), Some((_, from, to))) => {
                self.spans[i].1 = from;
                self.spans[i].2 = to;
            }
            (None, Some((shadow, from, to))) => {
                self.at.insert(key, self.spans.len());
                self.spans.push((shadow.clone(), from, to));
                if let Some(held) = &mut self.held
                    && shadow.only_held()
                {
                    let b = crate::host::heapspans::bucket(key);
                    held.buckets[b].insert(key, shadow.clone());
                    held.dirty |= 1 << b;
                }
            }
            (Some(i), None) => {
                let (shadow, ..) = self.spans.swap_remove(i);
                self.at.remove(&key);
                if let Some((moved, ..)) = self.spans.get(i) {
                    self.at.insert(Arc::as_ptr(moved) as usize, i);
                }
                if let Some(held) = &mut self.held
                    && shadow.only_held()
                {
                    let b = crate::host::heapspans::bucket(key);
                    held.buckets[b].remove(&key);
                    held.dirty |= 1 << b;
                }
            }
            (None, None) => {}
        }
    }

    /// With `LARP_HEAP_HELD_SNAP`: the copies only held as a set, the
    /// buckets that did not change shared with the set before.
    #[cfg_attr(feature = "diagnostics", allow(dead_code))]
    pub(super) fn held_set(&mut self) -> Option<Arc<crate::host::heapspans::HeapHeldSet>> {
        use crate::host::heapspans::{HeapHeldSet, HeldBucket};
        let held = self.held.as_mut()?;
        if let Some(set) = &held.set
            && held.dirty == 0
        {
            return Some(set.clone());
        }
        let mut buckets: [Arc<HeldBucket>; crate::host::heapspans::BUCKETS] = match &held.set {
            Some(set) => set.buckets.clone(),
            None => {
                held.dirty = u64::MAX;
                std::array::from_fn(|_| Arc::new(HeldBucket::default()))
            }
        };
        while held.dirty != 0 {
            let b = held.dirty.trailing_zeros() as usize;
            held.dirty &= held.dirty - 1;
            let from = &held.buckets[b];
            let mut bucket = HeldBucket {
                shadows: Vec::with_capacity(from.len()),
                keys: crate::host::FastSet::with_capacity_and_hasher(
                    from.len(),
                    Default::default(),
                ),
                uploaded: Vec::new(),
            };
            for (&k, shadow) in from {
                bucket.keys.insert(k);
                bucket.shadows.push(shadow.clone());
                if let Some(object) = shadow.uploaded_object() {
                    bucket.uploaded.push(object.clone());
                }
            }
            buckets[b] = Arc::new(bucket);
        }
        let set = Arc::new(HeapHeldSet {
            has_uploaded: buckets.iter().any(|b| !b.uploaded.is_empty()),
            total: buckets.iter().map(|b| b.keys.len()).sum(),
            buckets,
        });
        held.set = Some(set.clone());
        Some(set)
    }
}

impl super::State {
    /// The end of the pass with [`Fast`]: each copy's span asked of `list`
    /// (a copy not write-watched at most once a frame, as without it), under
    /// one lock of the list's work. The copies and their bytes.
    pub(super) fn heap_pass_fast(
        fast: &mut Fast,
        list: &crate::host::HostList,
        frame: u64,
    ) -> (usize, u64) {
        static WHOLE: std::sync::Mutex<Option<(u64, FastMap<usize, u64>)>> =
            std::sync::Mutex::new(None);
        let mut whole = WHOLE.lock().unwrap_or_else(|e| e.into_inner());
        let (seen_frame, whole) = whole.get_or_insert_with(Default::default);
        if *seen_frame != frame {
            *seen_frame = frame;
            whole.clear();
        }
        // By the copy's number, at most one whole refresh of it a frame.
        let mut asked = |shadow: &Shadow| {
            !shadow.unwatched()
                || whole
                    .insert(shadow.id() as usize, frame)
                    .is_none_or(|last| frame > last)
        };
        let bytes = fast.spans.iter().map(|s| s.2 - s.1).sum();
        let copies = fast.spans.len();
        #[cfg(not(feature = "diagnostics"))]
        if let Some(set) = fast.held_set() {
            list.refresh_heap_held(
                &set,
                fast.spans
                    .iter()
                    .filter(|s| !s.0.only_held() && asked(&s.0)),
            );
            return (copies, bytes);
        }
        list.refresh_heap_spans(fast.spans.iter().filter(|s| asked(&s.0)));
        (copies, bytes)
    }

    /// The pass's counts and its log line, as without [`Fast`].
    pub(super) fn heap_pass_said(
        slots: usize,
        views: u32,
        copies: usize,
        bytes: u64,
        started: std::time::Instant,
    ) {
        use std::sync::atomic::{AtomicU64, Ordering};
        super::HEAP_PASS_VIEWS[0].fetch_add(slots as u64, Ordering::Relaxed);
        super::HEAP_PASS_VIEWS[1].fetch_add(copies as u64, Ordering::Relaxed);
        super::HEAP_BUFFER_PASSES.fetch_add(1, Ordering::Relaxed);
        super::HEAP_BUFFER_MICROS
            .fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
        static LOGGED: AtomicU64 = AtomicU64::new(0);
        // The first pass and every growth of the set by half.
        let seen = LOGGED.load(Ordering::Relaxed);
        if u64::from(views) > seen + seen / 2 {
            LOGGED.store(u64::from(views), Ordering::Relaxed);
            tracing::debug!(
                slots,
                views,
                copies,
                mb = bytes >> 20,
                ms = started.elapsed().as_millis(),
                "buffer views picked by index: those of the heap made ready"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The index finds what a look at every range with `draw::meets` finds.
    #[test]
    fn index_meets_as_the_linear_look() {
        let mut index = WatchIndex::default();
        let mut all: Vec<((u64, u64), u32)> = Vec::new();
        let mut state = 0x1234_5678_9abc_def0u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let edges = [
            (0, 1),
            (0, SMALL),
            (0, SMALL + 1),
            (100, 100),
            (1000, 1000 + MEDIUM),
            (1000, 1000 + MEDIUM + 1),
            (u64::MAX - 10, u64::MAX),
            (u64::MAX - SMALL, u64::MAX),
            (500, 600),
            (600, 700),
        ];
        for (slot, &w) in edges.iter().enumerate() {
            index.insert(w, slot as u32);
            all.push((w, slot as u32));
        }
        for slot in 10..3010u32 {
            let base = (next() % 100_000_000) & !0xfff;
            let len = match next() % 3 {
                0 => (next() % SMALL).max(1),
                1 => SMALL + 1 + next() % (MEDIUM - SMALL),
                _ => MEDIUM + 1 + next() % (8 << 20),
            };
            let w = (base, base.saturating_add(len));
            // Some ranges shared by two slots.
            let w = if slot % 17 == 0 {
                all[all.len() - 1].0
            } else {
                w
            };
            index.insert(w, slot);
            all.push((w, slot));
        }
        for _ in 0..700 {
            let k = (next() % all.len() as u64) as usize;
            let (w, slot) = all.swap_remove(k);
            index.remove(w, slot);
        }
        let mut sets: Vec<Vec<(u64, u64)>> = vec![
            vec![(0, 0)],
            vec![(0, 1)],
            vec![(100, 100)],
            vec![(599, 600)],
            vec![(600, 601)],
            vec![(u64::MAX - 1, u64::MAX)],
        ];
        for _ in 0..200 {
            sets.push(
                (0..1 + next() % 12)
                    .map(|_| {
                        let s = (next() % 100_000_000) & !0xfff;
                        (s, s.saturating_add((next() % (2 << 20)).max(1)))
                    })
                    .collect(),
            );
        }
        for raw in sets {
            let changes = super::super::joined(raw);
            let mut found = Vec::new();
            index.meeting(&changes, &mut found);
            found.sort_unstable();
            found.dedup();
            let mut want: Vec<u32> = all
                .iter()
                .filter(|(w, _)| super::super::meets(&changes, *w))
                .map(|&(_, slot)| slot)
                .collect();
            want.sort_unstable();
            want.dedup();
            assert_eq!(found, want, "changes {changes:?}");
        }
    }
}

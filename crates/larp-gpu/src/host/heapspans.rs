//! The heap pass's refreshes in one lock (`LARP_FAST_HEAP_PASS=1`) and its
//! held copies as one shared set (`LARP_HEAP_HELD_SNAP=1`): `crate::draw`'s
//! `heappass`. A child module of `host`, split out of it to keep that file
//! under the asset policy's size limit.
//!
//! After LarpCeption (github.com/larpalpatin/LarpCeption, GPL-3.0; commits
//! 53abddc `HostList::refresh_heap_spans` and f4064c7 `HeapHeldSet`,
//! `HostList::refresh_heap_held`), fitted to this layer's lists.

use std::sync::Arc;

use super::{Deferred, FastSet, HostList, Touch};
#[cfg(not(feature = "diagnostics"))]
use super::{HELD_LATELY, Step};
use crate::askwhy::{Ask, Who};
use crate::shadow::Shadow;

/// Buckets of a [`HeapHeldSet`]: a copy added or let go rebuilds one.
pub(crate) const BUCKETS: usize = 64;

/// The bucket of the copy at `key` (its pointer).
pub(crate) fn bucket(key: usize) -> usize {
    ((key >> 6).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (usize::BITS - 6)) & (BUCKETS - 1)
}

/// One bucket of a [`HeapHeldSet`].
#[derive(Default)]
pub(crate) struct HeldBucket {
    /// The copies, kept alive while a list holds the set (not read).
    #[allow(dead_code)]
    pub(crate) shadows: Vec<Arc<Shadow>>,
    pub(crate) keys: FastSet<usize>,
    /// Their buffer objects (`crate::bufobj`), for the open-lock note.
    pub(crate) uploaded: Vec<Arc<crate::bufobj::Object>>,
}

/// The copies whose card buffer is the layer's (`Shadow::only_held`) that a
/// heap's picked views read, as of a pass: held by a list in one piece
/// instead of one `copies_held` entry each, and named by its submission's
/// [`Touch`] the same way. Buckets that did not change are shared with the
/// set before.
pub(crate) struct HeapHeldSet {
    pub(crate) buckets: [Arc<HeldBucket>; BUCKETS],
    pub(crate) has_uploaded: bool,
    pub(crate) total: usize,
}

impl HeapHeldSet {
    pub(crate) fn contains(&self, key: usize) -> bool {
        self.buckets[bucket(key)].keys.contains(&key)
    }

    fn overlaps(&self, other: &Self) -> bool {
        if self.total == 0 || other.total == 0 {
            return false;
        }
        if std::ptr::eq(self, other) {
            return true;
        }
        self.buckets.iter().zip(&other.buckets).any(|(a, b)| {
            if a.keys.is_empty() || b.keys.is_empty() {
                return false;
            }
            if Arc::ptr_eq(a, b) {
                return true;
            }
            let (small, big) = if a.keys.len() <= b.keys.len() {
                (&a.keys, &b.keys)
            } else {
                (&b.keys, &a.keys)
            };
            small.iter().any(|k| big.contains(k))
        })
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = usize> + '_ {
        self.buckets.iter().flat_map(|b| b.keys.iter().copied())
    }
}

/// Whether a key of `t`'s reads, writes, steps, card or fills is in `set`.
fn others_meet(t: &Touch, set: &HeapHeldSet) -> bool {
    t.reads.keys().any(|k| set.contains(*k))
        || t.writes.keys().any(|k| set.contains(*k))
        || t.steps.keys().any(|k| set.contains(*k))
        || t.card.iter().any(|k| set.contains(*k))
        || t.fills.iter().any(|k| set.contains(*k))
}

/// [`super::meet`]'s held share for the held sets: one submission's set
/// meets anything the other names. (Nothing without sets.)
pub(super) fn sets_meet(a: &Touch, b: &Touch) -> bool {
    a.held_sets
        .iter()
        .any(|s| b.held.iter().any(|k| s.contains(*k)) || others_meet(b, s))
        || b.held_sets
            .iter()
            .any(|s| a.held.iter().any(|k| s.contains(*k)) || others_meet(a, s))
        || a.held_sets
            .iter()
            .any(|s| b.held_sets.iter().any(|t| s.overlaps(t)))
}

/// The sets `deferred` holds into `t` ([`Touch::of`]), each once.
pub(super) fn touch_sets(t: &mut Touch, deferred: &Deferred) {
    for set in &deferred.heap_held {
        if !t.held_sets.iter().any(|s| Arc::ptr_eq(s, set)) {
            t.held_sets.push(set.clone());
        }
    }
}

impl HostList {
    /// The heap pass's ask of each `(copy, from, to)` of `spans`, as
    /// `Shadow::refresh(self, from, to - from, Ask::sized(Who::HeapViews,
    /// to - from))` each, under one lock of the list's deferred work instead
    /// of one each (some 6,000 a pass).
    pub(crate) fn refresh_heap_spans<'a>(
        &self,
        spans: impl Iterator<Item = &'a (Arc<Shadow>, u64, u64)>,
    ) {
        #[cfg(feature = "diagnostics")]
        for (shadow, from, to) in spans {
            shadow.refresh(
                self,
                *from,
                to - from,
                Ask::sized(Who::HeapViews, to - from),
            );
        }
        #[cfg(not(feature = "diagnostics"))]
        {
            let mut deferred = self.deferred();
            for (shadow, from, to) in spans {
                if shadow.only_held() {
                    self.hold_copy_locked(&mut deferred, shadow);
                } else {
                    self.refresh_locked(&mut deferred, shadow, *from, *to);
                }
            }
        }
    }

    /// The heap pass's held copies as the shared `set` (held once by the
    /// list, `LARP_HEAP_HELD_SNAP`), its buffer objects' open-lock notes,
    /// and the refreshes of the other copies of `spans`, under one lock.
    #[cfg(not(feature = "diagnostics"))]
    pub(crate) fn refresh_heap_held<'a>(
        &self,
        set: &Arc<HeapHeldSet>,
        others: impl Iterator<Item = &'a (Arc<Shadow>, u64, u64)>,
    ) {
        let mut deferred = self.deferred();
        if set.total > 0 && !deferred.heap_held.iter().any(|s| Arc::ptr_eq(s, set)) {
            deferred.heap_held.push(set.clone());
        }
        if set.has_uploaded {
            for object in set.buckets.iter().flat_map(|b| b.uploaded.iter()) {
                Self::open_use_locked(&mut deferred, object);
            }
        }
        for (shadow, from, to) in others {
            self.refresh_locked(&mut deferred, shadow, *from, *to);
        }
    }

    /// `Shadow::owned_use` (without diagnostics) with the lock held:
    /// [`HostList::hold_copy`], then the open-lock note of its buffer object.
    #[cfg(not(feature = "diagnostics"))]
    fn hold_copy_locked(&self, deferred: &mut Deferred, shadow: &Arc<Shadow>) {
        let copy = Arc::as_ptr(shadow) as usize;
        let lately = &self.held_lately[(copy >> 6) % HELD_LATELY];
        if lately.load(std::sync::atomic::Ordering::Relaxed) != copy {
            deferred
                .copies_held
                .entry(copy)
                .or_insert_with(|| shadow.clone());
            lately.store(copy, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(object) = shadow.uploaded_object() {
            Self::open_use_locked(deferred, object);
        }
    }

    /// [`HostList::note_open_use`] with the lock held, if the lock is open.
    #[cfg(not(feature = "diagnostics"))]
    fn open_use_locked(deferred: &mut Deferred, object: &Arc<crate::bufobj::Object>) {
        if object.lock_open() && !deferred.open_uses.iter().any(|o| Arc::ptr_eq(o, object)) {
            deferred.open_uses.push(object.clone());
        }
    }

    /// `Shadow::refresh` of a copy that is not only held, with the lock held:
    /// [`HostList::defer_refresh`] of its bytes in `[from, to)`.
    #[cfg(not(feature = "diagnostics"))]
    fn refresh_locked(&self, deferred: &mut Deferred, shadow: &Arc<Shadow>, from: u64, to: u64) {
        let asked = to - from;
        let len = shadow.clamp_len(from, asked) as usize;
        let key = (Arc::as_ptr(shadow) as usize, from as usize, len);
        if deferred.refreshed.insert(key) {
            deferred.copies.push(Step::Refresh(
                shadow.clone(),
                from as usize,
                len,
                Ask::sized(Who::HeapViews, asked),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_of(keys: &[usize]) -> HeapHeldSet {
        let mut raw: Vec<HeldBucket> = (0..BUCKETS).map(|_| HeldBucket::default()).collect();
        for &k in keys {
            raw[bucket(k)].keys.insert(k);
        }
        let buckets: Vec<Arc<HeldBucket>> = raw.into_iter().map(Arc::new).collect();
        HeapHeldSet {
            buckets: buckets.try_into().ok().unwrap(),
            has_uploaded: false,
            total: keys.len(),
        }
    }

    /// The held share with sets is what it is with their keys put in `held`.
    #[test]
    fn sets_meet_as_their_keys_held() {
        let mut rng = 0xfeed_face_cafe_babe_u64;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for _ in 0..2000 {
            let mut pair = [
                (Touch::default(), Touch::default()),
                (Touch::default(), Touch::default()),
            ];
            for (t, plain) in &mut pair {
                for _ in 0..next() % 4 {
                    let k = ((next() % 40) as usize) << 6;
                    t.held.insert(k);
                    plain.held.insert(k);
                }
                for _ in 0..next() % 3 {
                    let k = ((next() % 40) as usize) << 6;
                    t.reads.entry(k).or_default().push((0, 64));
                    plain.reads.entry(k).or_default().push((0, 64));
                }
                for _ in 0..next() % 3 {
                    let k = ((next() % 40) as usize) << 6;
                    t.card.insert(k);
                    plain.card.insert(k);
                }
                if next() % 2 == 0 {
                    let keys: Vec<usize> = (0..next() % 6)
                        .map(|_| ((next() % 40) as usize) << 6)
                        .collect();
                    plain.held.extend(keys.iter().copied());
                    t.held_sets.push(Arc::new(set_of(&keys)));
                }
            }
            let [(a, pa), (b, pb)] = &pair;
            let plain =
                pa.held.iter().any(|k| pb.names(*k)) || pb.held.iter().any(|k| pa.names(*k));
            let with_sets = a.held.iter().any(|k| b.names(*k))
                || b.held.iter().any(|k| a.names(*k))
                || sets_meet(a, b);
            assert_eq!(plain, with_sets);
        }
    }
}

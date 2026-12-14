//! The slots of the heap buffer pass's [`super::Picks`] by the range of
//! title memory each watches (`descriptor::host::buffer_copy_watched`).
//!
//! A pass asks which watched ranges the copy changes since the last pass
//! meet: every range is asked in turn.

use super::meets;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Watches {
    /// Every range, asked each at a pass.
    flat: crate::host::FastMap<(u64, u64), BTreeSet<u32>>,
}

impl Watches {
    pub(super) fn insert(&mut self, watch: (u64, u64), slot: u32) {
        self.flat.entry(watch).or_default().insert(slot);
    }

    pub(super) fn remove(&mut self, watch: (u64, u64), slot: u32) {
        if let Some(at) = self.flat.get_mut(&watch) {
            at.remove(&slot);
            if at.is_empty() {
                self.flat.remove(&watch);
            }
        }
    }

    /// Adds to `slots` the slots of each range that meets one of `changes`
    /// (in the order and form [`super::joined`] gives them), once per range.
    pub(super) fn meeting(&self, changes: &[(u64, u64)], slots: &mut Vec<u32>) {
        for (watch, at) in &self.flat {
            if meets(changes, *watch) {
                slots.extend(at.iter().copied());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Watches;
    use crate::draw::{joined, meets};

    #[test]
    fn one_watch_crossing_several_changes_is_counted_once() {
        let mut watches = Watches::default();
        watches.insert((0, 10), 3);
        watches.insert((2, 4), 4);
        watches.insert((2, 4), 5);
        watches.remove((2, 4), 5);
        let mut found = Vec::new();
        watches.meeting(&[(0, 2), (4, 6), (8, 10)], &mut found);
        assert_eq!(found, [3]);
        found.clear();
        watches.meeting(&[(2, 4)], &mut found);
        found.sort_unstable();
        assert_eq!(found, [3, 4]);
    }

    /// The slots found for a pass's changes are those the look at every
    /// range finds: ranges short and long, empty ones, ones that touch a
    /// change at one end only.
    #[test]
    fn the_ranges_a_change_meets_are_found_as_by_asking_each() {
        // A small generator: the same ranges every run.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move |most: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % most
        };
        let mut watches = Watches::default();
        let mut all: Vec<((u64, u64), u32)> = Vec::new();
        for slot in 0..4000u32 {
            let start = next(64 << 20);
            let len = match slot % 50 {
                0 => next(48 << 20),
                1 => 0,
                2 => (1 << 20) + u64::from(slot) % 3 - 1,
                _ => next(8192),
            };
            let watch = (start, start + len);
            watches.insert(watch, slot);
            all.push((watch, slot));
        }
        // Some leave again, as slots do between passes.
        for &(watch, slot) in all.iter().filter(|w| w.1 % 7 == 0) {
            watches.remove(watch, slot);
        }
        all.retain(|w| w.1 % 7 != 0);
        assert!(!watches.flat.is_empty());
        for round in 0..40 {
            let mut raw: Vec<(u64, u64)> = (0..1 + round % 30)
                .map(|_| {
                    let start = next(64 << 20);
                    (start, start + next(if round % 4 == 0 { 4 << 20 } else { 4096 }))
                })
                .collect();
            // Changes that end exactly where a kept range begins or
            // begin where one ends: touching is not meeting.
            if let Some(&((start, end), _)) = all.get(round as usize * 13) {
                raw.push((start.saturating_sub(64), start));
                raw.push((end, end + 64));
            }
            let changes = joined(raw);
            let mut found = Vec::new();
            watches.meeting(&changes, &mut found);
            found.sort_unstable();
            let mut asked: Vec<u32> = all.iter().filter(|w| meets(&changes, w.0)).map(|w| w.1).collect();
            asked.sort_unstable();
            assert_eq!(found, asked, "round {round}");
        }
    }
}

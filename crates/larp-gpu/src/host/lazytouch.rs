//! `LARP_LAZY_TOUCH=1` (off by default; ExzoTikStyle, larpcity #1447,
//! GPL-3.0-or-later): a flight's [`Touch`] made only when the other host
//! queue asks, or at once when that queue has flights in the air; the
//! declared ranges gathered once, by a map. A child module of `host`, split
//! out of it to keep that file under the asset policy's size limit.

use super::{Flight, Host, HostList, PreludeNotes, Step, Touch, lean};
use std::sync::atomic::Ordering;

impl Flight {
    /// What the flight's lists touch ([`FlightTouch`]), made now if it was
    /// left for when asked. Called under the line's lock.
    pub(super) fn touch_ref(&self) -> Option<&Touch> {
        Some(self.touch.as_ref()?.get_or_make(|noted, from| {
            let runs: Vec<&HostList> = self.order.iter().map(|&i| self.lists[i].host()).collect();
            Touch::of(&runs, self.card.as_ref(), noted, from)
        }))
    }
}

/// What a flight's lists touch ([`Touch`]): made at its submission, or with
/// `LARP_LAZY_TOUCH` (ExzoTikStyle, larpcity #1447) left for the first time
/// the other host queue asks ([`Host::flights`]) when that queue had no
/// flight in the air at the submission (most submissions: nothing asks
/// before they land). What it is made of stays as it was until the flight
/// lands: the flight holds its host lists (taken from the title's), whose
/// notes are cleared only when they run again or are reset, and its card
/// plan. A submission whose lists the flight does not hold (the layer's
/// own, [`Host::execute_own`]) makes it at once.
pub(super) enum FlightTouch {
    Ready(Box<Touch>),
    Later {
        noted: PreludeNotes,
        from: u64,
        made: std::sync::OnceLock<Box<Touch>>,
    },
}

impl FlightTouch {
    fn get_or_make(&self, make: impl FnOnce(&PreludeNotes, u64) -> Touch) -> &Touch {
        match self {
            FlightTouch::Ready(t) => t,
            FlightTouch::Later { noted, from, made } => made.get_or_init(|| Box::new(make(noted, *from))),
        }
    }
}

impl Host {
    /// Whether host queue `of` may still be running work signalled above
    /// `floor`: false exactly where [`Host::flights`] gives `None` before it
    /// looks at the line (`LARP_LAZY_TOUCH`; no lock taken).
    pub(super) fn flies_above(&self, of: usize, floor: u64) -> bool {
        let latest = self.signalled[of].load(Ordering::Acquire);
        if latest <= floor {
            return false;
        }
        // SAFETY: a plain query.
        let done = unsafe { self.fences[of].GetCompletedValue() };
        latest > floor.max(done)
    }

    /// [`Host::compute_lists`] with no graphics flight in the air above
    /// `floor` ([`Host::flies_above`]): the same wait, with no [`Touch`].
    pub(super) fn compute_lists_no_flights(&self, title: u64, setup: bool) {
        use crate::queues::{COMPUTE, GRAPHICS};
        let mut need = (title, crate::queues::WHY_TITLE);
        let mut raise = |value: u64, why: usize| {
            if value > need.0 {
                need = (value, why);
            }
        };
        if setup {
            raise(self.signalled[GRAPHICS].load(Ordering::Acquire), crate::queues::WHY_SETUP);
        }
        raise(self.sends_at.load(Ordering::Acquire), crate::queues::WHY_SEND);
        let (value, why) = need;
        self.order(COMPUTE, value, why);
    }
}

/// [`super::declared_writes`] with each copy found by a map of those
/// gathered so far, not a search of them: the same list in the same order.
pub(super) fn declared_by_map(runs: &[&HostList]) -> Vec<super::Declared> {
    let mut back = lean::Declared::<crate::shadow::Shadow>::with(true);
    for list in runs {
        for step in &list.deferred().copies {
            if let Step::GpuWrite(shadow, address, len) = step {
                back.add(shadow, (*address, *address + *len));
            }
        }
        for (shadow, address, len) in list.card_declared.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            back.add(shadow, (*address, *address + *len));
        }
    }
    back.list
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One left for later is made once, at the first ask, from what the
    /// submission noted, and the same one is given at every ask after.
    #[test]
    fn a_later_touch_is_made_once_when_asked() {
        let touch = FlightTouch::Later { noted: PreludeNotes { moves: vec![11, 22], read: vec![33] }, from: 42, made: std::sync::OnceLock::new() };
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let first = touch.get_or_make(|noted, from| {
            calls.fetch_add(1, Ordering::Relaxed);
            Touch::of(&[], None, noted, from)
        }) as *const Touch;
        let second = touch.get_or_make(|_, _| panic!("made twice")) as *const Touch;
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(std::ptr::eq(first, second));
        let t = touch.get_or_make(|_, _| unreachable!());
        assert_eq!(t.from, 42);
        assert!(t.textures.get(&11).is_some_and(|u| u.bracket && !u.write));
        assert!(t.fills.contains(&33));
        assert!(t.names(33));
    }

    /// One made at the submission is given as it is.
    #[test]
    fn a_ready_touch_is_not_made_again() {
        let touch = FlightTouch::Ready(Box::new(Touch { from: 99, ..Touch::default() }));
        assert_eq!(touch.get_or_make(|_, _| panic!("made again")).from, 99);
    }
}

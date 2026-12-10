//! `pad_first_person_hold` (`LARP_PAD_FIRST_PERSON_HOLD`, off by default; owner, 1.3): the
//! pad's camera button, View (Xbox View or Back, PlayStation Create or the touchpad press, all
//! the one `VIEW` bit), held [`HOLD`] switches larp's first person as F7 does
//! (`crate::firstperson`, by the same `crate::settings::FIRST_PERSON` action, so the switch-off's
//! View guard holds too), whether or not the game's View cycle has First Person in it
//! (`LARP_VIEW_FIRST_PERSON`): with it out, this is the controller's way into first person. The
//! game does not see that press. A shorter press still steps the game's camera: the button is held back from the game while it is down and given as a short
//! press of [`TAP`] when it comes up. In the game's menus, the map, pause and the F10 menu
//! (`crate::mouselook::menu_now`, [`super::f10_open`]) a press goes through untouched, as with the
//! option off.
//!
//! It works on the host pads joined ([`super::merged`]), before the keyboard's stand-in presses
//! are added: SDL's pads (XInput's, the DualShock 4 and DualSense), XInput without SDL and the
//! PlayStation reader (`playstation.rs`, read through `sdl.rs`) alike, whatever reaches the game
//! from the keys (stand-in pad or native input: the pad's buttons reach the game only through
//! this module's readings either way). A key bound to View (M, Tab) is the keyboard's and is
//! never held back.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::{PadState, VIEW};

/// How long View is held to switch first person.
pub(crate) const HOLD: Duration = Duration::from_millis(500);
/// How long the short press given to the game for a tap stays down: two frames at 30 fps.
pub(crate) const TAP: Duration = Duration::from_millis(70);

static ON: AtomicBool = AtomicBool::new(false);

/// The option's value (`crate::settings`), live.
pub(crate) fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on {
        tracing::info!(
            "input: holding the pad's View button {} first person (pad_first_person_hold {})",
            if on { "switches" } else { "no longer switches" },
            if on { "on" } else { "off" }
        );
    }
}

fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Where a press of View stands.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Press {
    #[default]
    Up,
    /// The game's: given as it is until it comes up (the option off, or a menu at the press).
    Passing,
    /// Held back since then, the hold not yet long enough.
    Waiting(Instant),
    /// The hold switched first person; nothing more of this press is the game's.
    Taken,
    /// A tap given to the game, down until then.
    Tap(Instant),
}

/// The View button's presses: what the game gets of them and when a hold switches first person.
/// Pure; the times are the caller's.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ViewHold {
    press: Press,
}

/// One poll's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Step {
    /// View is down on the pad the game gets.
    pub view: bool,
    /// First person is switched now (once a hold).
    pub toggle: bool,
}

const GIVE: Step = Step { view: true, toggle: false };
const HOLD_BACK: Step = Step { view: false, toggle: false };

impl ViewHold {
    pub(crate) const fn new() -> Self {
        Self { press: Press::Up }
    }

    /// A poll at `now`: View `down` on the host pads, the option `on`, a menu of the game's or
    /// larp's open (`menu`, looked at when a press starts).
    pub(crate) fn step(&mut self, down: bool, on: bool, menu: bool, now: Instant) -> Step {
        match self.press {
            Press::Tap(until) if now < until => GIVE,
            // The tap is over: one poll up, so a press held after it is a new one to the game.
            Press::Tap(_) => {
                self.press = Press::Up;
                HOLD_BACK
            }
            Press::Up if !down => HOLD_BACK,
            Press::Up if !on || menu => {
                self.press = Press::Passing;
                GIVE
            }
            Press::Up => {
                self.press = Press::Waiting(now);
                HOLD_BACK
            }
            Press::Passing => {
                if !down {
                    self.press = Press::Up;
                }
                Step { view: down, toggle: false }
            }
            Press::Waiting(_) if !down => {
                self.press = Press::Tap(now + TAP);
                GIVE
            }
            Press::Waiting(at) if now.saturating_duration_since(at) >= HOLD => {
                self.press = Press::Taken;
                Step { view: false, toggle: true }
            }
            Press::Waiting(_) => HOLD_BACK,
            Press::Taken => {
                if !down {
                    self.press = Press::Up;
                }
                HOLD_BACK
            }
        }
    }
}

static STATE: Mutex<ViewHold> = Mutex::new(ViewHold::new());

/// The host pads joined, `pad`, as the game is to get them this poll, and whether a hold switches
/// first person now. With the option off and no press of its under way, `pad` as it is.
pub(super) fn poll(mut pad: PadState) -> (PadState, bool) {
    let on = on();
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !on && state.press == Press::Up {
        return (pad, false);
    }
    let down = pad.buttons & VIEW != 0;
    let menu = on && down && state.press == Press::Up && (super::f10_open() || crate::mouselook::menu_now());
    let step = state.step(down, on, menu, Instant::now());
    drop(state);
    if step.view {
        pad.buttons |= VIEW;
    } else {
        pad.buttons &= !VIEW;
    }
    if step.toggle {
        tracing::info!(
            "first person: the pad's View button held {} ms: switched {} (pad_first_person_hold)",
            HOLD.as_millis(),
            if crate::firstperson::on() { "off" } else { "on" }
        );
    }
    (pad, step.toggle)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);
    const POLL: Duration = Duration::from_millis(8);

    /// Polls every 8 ms from `t` while View is `down` for `held`, then up for `after`: the polls
    /// the game had View down in, and the switches.
    fn press(h: &mut ViewHold, t: &mut Instant, held: Duration, after: Duration, on: bool, menu: bool) -> (Vec<bool>, u32) {
        let (mut seen, mut toggles) = (Vec::new(), 0);
        let start = *t;
        while t.duration_since(start) < held + after {
            let down = t.duration_since(start) < held;
            let s = h.step(down, on, menu, *t);
            seen.push(s.view);
            toggles += u32::from(s.toggle);
            *t += POLL;
        }
        (seen, toggles)
    }

    /// The game's presses in a run of polls: each rise of View.
    fn presses(seen: &[bool]) -> usize {
        seen.iter().zip(std::iter::once(&false).chain(seen)).filter(|(now, was)| **now && !**was).count()
    }

    fn down_for(seen: &[bool]) -> Duration {
        POLL * seen.iter().filter(|v| **v).count() as u32
    }

    #[test]
    fn a_tap_under_half_a_second_gives_the_game_one_short_press_and_no_switch() {
        for held in [16 * MS, 120 * MS, 480 * MS] {
            let (mut h, mut t) = (ViewHold::new(), Instant::now());
            let (seen, toggles) = press(&mut h, &mut t, held, 300 * MS, true, false);
            assert_eq!((presses(&seen), toggles), (1, 0), "held {held:?}");
            let down = down_for(&seen);
            assert!((64 * MS..=80 * MS).contains(&down), "about two frames down, held {held:?}: {down:?}");
            // Nothing of it while the button is down: the press is the game's at the release.
            let held_polls = held.as_millis().div_ceil(8) as usize;
            assert!(seen[..held_polls].iter().all(|v| !v), "held back while down, held {held:?}");
            assert_eq!(h.press, Press::Up);
        }
    }

    #[test]
    fn a_hold_switches_once_and_gives_the_game_no_press() {
        let (mut h, mut t) = (ViewHold::new(), Instant::now());
        let (seen, toggles) = press(&mut h, &mut t, 1500 * MS, 300 * MS, true, false);
        assert_eq!((presses(&seen), toggles), (0, 1));
        // Switched at half a second, not at the release.
        let (mut h, mut t) = (ViewHold::new(), Instant::now());
        let (_, before) = press(&mut h, &mut t, 504 * MS, Duration::ZERO, true, false);
        assert_eq!(before, 0);
        assert_eq!(h.step(true, true, false, t), Step { view: false, toggle: true });
        assert_eq!(h.step(true, true, false, t + POLL), HOLD_BACK);
        assert_eq!(h.step(false, true, false, t + POLL * 2), HOLD_BACK);
        // A second hold switches again (back to third person by the same path as F7).
        let (seen, toggles) = press(&mut h, &mut t, 700 * MS, 100 * MS, true, false);
        assert_eq!((presses(&seen), toggles), (0, 1));
    }

    #[test]
    fn with_the_option_off_view_passes_straight_through() {
        let (mut h, mut t) = (ViewHold::new(), Instant::now());
        for held in [16 * MS, 200 * MS, 1500 * MS] {
            let (seen, toggles) = press(&mut h, &mut t, held, 100 * MS, false, false);
            assert_eq!(toggles, 0);
            let polls = held.as_millis().div_ceil(8) as usize;
            assert!(seen[..polls].iter().all(|v| *v) && seen[polls..].iter().all(|v| !v), "no delay, held {held:?}");
        }
    }

    #[test]
    fn in_a_menu_view_passes_straight_through() {
        let (mut h, mut t) = (ViewHold::new(), Instant::now());
        for held in [16 * MS, 200 * MS, 1500 * MS] {
            let (seen, toggles) = press(&mut h, &mut t, held, 100 * MS, true, true);
            assert_eq!(toggles, 0);
            let polls = held.as_millis().div_ceil(8) as usize;
            assert!(seen[..polls].iter().all(|v| *v) && seen[polls..].iter().all(|v| !v), "no delay, held {held:?}");
        }
        // A press that started in a menu stays the game's when the menu closes under it.
        let (mut h, t) = (ViewHold::new(), Instant::now());
        assert_eq!(h.step(true, true, true, t), GIVE);
        assert_eq!(h.step(true, true, false, t + 600 * MS), GIVE);
        assert_eq!(h.step(false, true, false, t + 700 * MS), HOLD_BACK);
    }

    #[test]
    fn a_press_held_through_the_end_of_a_tap_is_a_new_press() {
        let (mut h, t) = (ViewHold::new(), Instant::now());
        assert_eq!(h.step(true, true, false, t), HOLD_BACK);
        assert_eq!(h.step(false, true, false, t + 100 * MS), GIVE);
        assert_eq!(h.step(true, true, false, t + 140 * MS), GIVE, "the tap runs its course");
        assert_eq!(h.step(true, true, false, t + 180 * MS), HOLD_BACK, "a poll up after it");
        assert_eq!(h.step(true, true, false, t + 188 * MS), HOLD_BACK, "the new press is held back");
        assert_eq!(h.step(true, true, false, t + 700 * MS), Step { view: false, toggle: true });
    }
}

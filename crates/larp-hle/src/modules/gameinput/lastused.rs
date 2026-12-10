//! The input device used last, for the button prompts (`button_prompts = auto`, the default since
//! 1.3 RC4; owner: "auto select keys depending on input device"): key caps after the keyboard or
//! mouse, the pad's own pictures after a pad (PlayStation symbols for a DualSense or DualShock 4,
//! Xbox's otherwise). `larp_core::pad` holds the answer; `larp_game::prompts::hook` reads it for
//! every menu or HUD part that loads its button pictures.
//!
//! It switches at once, on the poll the input comes in, but only on a new press or a deliberate
//! move, so a resting pad or mouse never flips it:
//! - a pad: a button newly down, a trigger newly past a quarter, or a stick newly pushed past half
//!   way (a stick counts again once it came back inside XInput's dead zone, so a drifting stick
//!   that never leaves the dead zone, or rests a little past it, never counts);
//! - the keyboard and mouse: a key or a mouse button newly down, or the mouse moved
//!   [`MOUSE_COUNTS`] counts in one burst (a resting mouse's jitter and a bumped desk stay below).
//!   Windows' gamepad keys (`super::pad_key`) are an Xbox pad's, not keys.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use super::{PADS, PadState};

/// Mouse travel (raw counts, both axes added up) in one burst that counts as using the mouse.
pub(super) const MOUSE_COUNTS: u32 = 12;
/// The longest pause within a burst (µs).
const MOUSE_GAP_US: u64 = 100_000;
/// A stick counts when pushed past this (radially) ...
const STICK_USED: f32 = 0.5;
/// ... after having been back inside this (XInput's left dead zone, 7849 / 32767).
const STICK_REST: f32 = 0.24;
/// A trigger counts when pressed past this, after having been let go below [`TRIGGER_REST`].
const TRIGGER_USED: f32 = 0.25;
const TRIGGER_REST: f32 = 0.1;

/// The device a poll found used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Used {
    /// A key, a mouse button or the mouse's motion.
    Keyboard,
    /// A host pad.
    Pad,
}

/// What [`LastUsed::step`] keeps between polls.
#[derive(Debug, Default)]
pub(super) struct LastUsed {
    /// The pad's buttons held at the last poll.
    buttons: u32,
    /// The triggers (left, right) and sticks (left, right) held at the last poll, with their
    /// hysteresis.
    analog: [bool; 4],
    /// The keys and mouse buttons held at the last poll.
    keys: Vec<u8>,
    mouse_buttons: u32,
    /// The mouse's travel in the current burst, and when it last moved (µs).
    travel: u32,
    moved_at: u64,
}

impl LastUsed {
    /// One poll at `now` (µs): `pad` the host pads joined, `keys` the keyboard's held virtual keys,
    /// `mouse_buttons` a bit per held mouse button, `travel` the mouse's counts since the last
    /// poll. The device newly used, if any; a pad over the keyboard when both are.
    pub(super) fn step(&mut self, pad: &PadState, keys: &[u8], mouse_buttons: u32, travel: u32, now: u64) -> Option<Used> {
        let pad_used = self.pad(pad);
        let new_key = keys.iter().any(|k| !self.keys.contains(k));
        self.keys.clear();
        self.keys.extend_from_slice(keys);
        let new_button = mouse_buttons & !self.mouse_buttons != 0;
        self.mouse_buttons = mouse_buttons;
        let moved = self.mouse(travel, now);
        if pad_used {
            Some(Used::Pad)
        } else if new_key || new_button || moved {
            Some(Used::Keyboard)
        } else {
            None
        }
    }

    /// Whether `pad` pressed something new: a button newly down, a trigger or stick newly past
    /// its mark (see the module's notes).
    fn pad(&mut self, pad: &PadState) -> bool {
        let new_button = pad.buttons & !self.buttons != 0;
        self.buttons = pad.buttons;
        let levels = [
            (pad.left_trigger, TRIGGER_USED, TRIGGER_REST),
            (pad.right_trigger, TRIGGER_USED, TRIGGER_REST),
            (pad.left_x.hypot(pad.left_y), STICK_USED, STICK_REST),
            (pad.right_x.hypot(pad.right_y), STICK_USED, STICK_REST),
        ];
        let mut pushed = false;
        for (held, (level, used, rest)) in self.analog.iter_mut().zip(levels) {
            let now = if *held { level > rest } else { level > used };
            pushed |= now && !*held;
            *held = now;
        }
        new_button || pushed
    }

    /// Whether the mouse's `travel` (counts since the last poll) completes a burst at `now`.
    fn mouse(&mut self, travel: u32, now: u64) -> bool {
        if travel == 0 {
            return false;
        }
        if now.saturating_sub(self.moved_at) > MOUSE_GAP_US {
            self.travel = 0;
        }
        self.moved_at = now;
        self.travel = self.travel.saturating_add(travel);
        if self.travel < MOUSE_COUNTS {
            return false;
        }
        self.travel = 0;
        true
    }
}

/// Per host slot: whether the pad there is a PlayStation pad (a DualSense or DualShock 4 on
/// larp's own HID reader, or one SDL names so), set by the host's source as it reads the slot.
static SLOT_PLAYSTATION: [AtomicBool; PADS] = [const { AtomicBool::new(false) }; PADS];

/// The host's source read `slot`: a PlayStation pad there or not.
pub(super) fn note_slot(slot: usize, playstation: bool) {
    if let Some(s) = SLOT_PLAYSTATION.get(slot) {
        s.store(playstation, Relaxed);
    }
}

/// Whether the pad that was used in `pads` (the first one pressing anything, else the first one
/// there) is a PlayStation pad.
pub(super) fn playstation_used(pads: &[Option<PadState>; PADS]) -> bool {
    let slot = pads
        .iter()
        .position(|p| p.is_some_and(|p| p.pressed()))
        .or_else(|| pads.iter().position(Option::is_some));
    slot.is_some_and(|s| SLOT_PLAYSTATION[s].load(Relaxed))
}

/// The mouse buttons held (bit per virtual key 1, 2, 4, 5, 6) while the game's window has the
/// focus; none without it.
pub(super) fn mouse_buttons() -> u32 {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    if !super::host::focused() {
        return 0;
    }
    [1u8, 2, 4, 5, 6]
        .into_iter()
        // SAFETY: plain queries.
        .filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0)
        .fold(0, |all, vk| all | 1 << vk)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000;

    fn step(w: &mut LastUsed, pad: PadState, keys: &[u8], at_ms: u64) -> Option<Used> {
        w.step(&pad, keys, 0, 0, at_ms * MS)
    }

    #[test]
    fn a_key_or_a_mouse_button_turns_it_to_the_keyboard_at_once() {
        let mut w = LastUsed::default();
        assert_eq!(step(&mut w, PadState::default(), b"W", 0), Some(Used::Keyboard));
        assert_eq!(step(&mut w, PadState::default(), b"W", 8), None, "held: once");
        assert_eq!(step(&mut w, PadState::default(), b"WE", 16), Some(Used::Keyboard), "another key");
        assert_eq!(w.step(&PadState::default(), &[], 1 << 1, 0, 24 * MS), Some(Used::Keyboard), "left mouse button");
        assert_eq!(w.step(&PadState::default(), &[], 1 << 1, 0, 32 * MS), None);
    }

    #[test]
    fn a_pad_press_turns_it_to_the_pad_at_once() {
        let mut w = LastUsed::default();
        let a = PadState { buttons: super::super::A, ..Default::default() };
        assert_eq!(step(&mut w, a, &[], 0), Some(Used::Pad));
        assert_eq!(step(&mut w, a, &[], 8), None, "held: once");
        let trigger = PadState { right_trigger: 0.6, ..Default::default() };
        assert_eq!(step(&mut w, trigger, &[], 16), Some(Used::Pad));
        let stick = PadState { right_x: 0.8, ..Default::default() };
        assert_eq!(step(&mut w, stick, &[], 24), Some(Used::Pad));
    }

    #[test]
    fn a_pad_and_a_key_in_the_same_poll_is_the_pad() {
        let mut w = LastUsed::default();
        let a = PadState { buttons: super::super::A, ..Default::default() };
        assert_eq!(step(&mut w, a, b"W", 0), Some(Used::Pad));
    }

    #[test]
    fn stick_drift_never_switches() {
        let mut w = LastUsed::default();
        // Drift inside the dead zone, and a worn stick resting a little past it, wobbling.
        for (i, x) in [0.1, 0.2, 0.15, 0.3, 0.45, 0.35, 0.49].into_iter().enumerate() {
            let pad = PadState { left_x: x, right_y: -x * 0.5, ..Default::default() };
            assert_eq!(step(&mut w, pad, &[], i as u64 * 8), None, "{x}");
        }
        // A real push counts once, and again only after coming back inside the dead zone.
        let push = PadState { left_x: 0.9, ..Default::default() };
        assert_eq!(step(&mut w, push, &[], 100), Some(Used::Pad));
        assert_eq!(step(&mut w, PadState { left_x: 0.4, ..Default::default() }, &[], 108), None);
        assert_eq!(step(&mut w, push, &[], 116), None, "never back in the dead zone");
        assert_eq!(step(&mut w, PadState::default(), &[], 124), None);
        assert_eq!(step(&mut w, push, &[], 132), Some(Used::Pad));
    }

    #[test]
    fn a_mouse_nudge_does_not_switch_but_a_move_does() {
        let mut w = LastUsed::default();
        let pad = PadState::default();
        // Jitter: a count now and then, each burst over before it adds up.
        for i in 0..20 {
            assert_eq!(w.step(&pad, &[], 0, 1, i * 200 * MS), None);
        }
        // A nudge of a few counts.
        assert_eq!(w.step(&pad, &[], 0, 3, 10_000 * MS), None);
        assert_eq!(w.step(&pad, &[], 0, 4, 10_008 * MS), None);
        // A move: the burst goes past MOUSE_COUNTS.
        assert_eq!(w.step(&pad, &[], 0, 6, 10_016 * MS), Some(Used::Keyboard));
        assert_eq!(w.step(&pad, &[], 0, 2, 10_024 * MS), None, "the burst starts again");
        assert_eq!(w.step(&pad, &[], 0, MOUSE_COUNTS, 10_032 * MS), Some(Used::Keyboard));
    }

    #[test]
    fn the_pad_that_was_used_names_the_pictures() {
        let a = PadState { buttons: super::super::A, ..Default::default() };
        note_slot(0, false);
        note_slot(1, true);
        assert!(!playstation_used(&[Some(PadState::default()), Some(PadState::default()), None, None]), "none pressing: the first");
        assert!(playstation_used(&[Some(PadState::default()), Some(a), None, None]), "the DualSense pressed");
        assert!(!playstation_used(&[Some(a), Some(PadState::default()), None, None]), "the Xbox pad pressed");
        assert!(!playstation_used(&[None; PADS]));
        note_slot(1, false);
    }
}

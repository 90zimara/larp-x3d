//! A short key or mouse-button tap (bindings.ini, `mnk`) kept pressed until
//! the title reads the pad once. With an 8 ms poll, a press and its release
//! can both fall between two of the title's frames, and the title never saw
//! the tap. A tap is kept until the title reads it, at most 500 ms, and only
//! for the pad's own reading; sticks are left as they are. 100 ms (the value
//! taken from larpcity) dropped clicks during hitches of 100–260 ms: the tap
//! expired before the title's next frame read the pad.
//!
//! From gamingwithhomie's larp (1.1.8, `gameinput/taps.rs`, GPL-3.0), by way of
//! cuddlyblanket/larp-frontier (9f414d87d). `LARP_KEY_TAPS=0` turns it off.

use super::PadState;

/// How long an unread tap is kept, microseconds.
const KEEP_US: u64 = 500_000;

#[derive(Default)]
pub(super) struct Taps {
    previous: u16,
    pending: u16,
    expires: [u64; 16],
}

/// Whether taps are kept (`LARP_KEY_TAPS`, on unless `0`).
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_KEY_TAPS").map_or(true, |v| v.trim() != "0"))
}

/// The 14 buttons and the two triggers (as pressed past half way), one bit each.
fn bits(p: PadState) -> u16 {
    (p.buttons & 0x3fff) as u16 | (u16::from(p.left_trigger > 0.5) << 14) | (u16::from(p.right_trigger > 0.5) << 15)
}

impl Taps {
    /// Drops every tap not read yet: the game's window lost the focus (or the settings menu has
    /// the input), so no tap from before may reach the title after it (`mnk::sample`,
    /// `LARP_MNK_FOCUS_RESET`; VODKA 0.7.1). A press at the next poll is a tap again.
    pub(super) fn reset(&mut self) {
        *self = Taps::default();
    }

    /// The keys' pad state `keys` at a poll at `now` (microseconds), with
    /// the taps not read yet still pressed. `active`: the keys drive the pad
    /// (else nothing is kept, and what was is dropped).
    pub(super) fn poll(&mut self, mut keys: PadState, active: bool, now: u64) -> PadState {
        if !active {
            self.previous = 0;
            self.pending = 0;
            return keys;
        }
        let down = bits(keys);
        let rising = down & !std::mem::replace(&mut self.previous, down);
        self.pending |= rising;
        let mut check = self.pending;
        while check != 0 {
            let i = check.trailing_zeros() as usize;
            let bit = 1u16 << i;
            check &= !bit;
            if rising & bit != 0 {
                self.expires[i] = now.saturating_add(KEEP_US);
            } else if now >= self.expires[i] {
                self.pending &= !bit;
            }
        }
        keys.buttons |= u32::from(self.pending & 0x3fff);
        if self.pending & (1 << 14) != 0 {
            keys.left_trigger = 1.0;
        }
        if self.pending & (1 << 15) != 0 {
            keys.right_trigger = 1.0;
        }
        keys
    }

    /// The title read `pad`: the taps it showed are done.
    pub(super) fn read(&mut self, pad: PadState) {
        self.pending &= !bits(pad);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::gameinput::A;

    #[test]
    fn a_16ms_press_reaches_a_30fps_reader_once() {
        let neutral = PadState::default();
        let held = PadState { buttons: A, right_trigger: 1., ..neutral };
        let mut t = Taps::default();
        t.poll(held, true, 8_000);
        // Released before the title read it: still pressed.
        let read = t.poll(neutral, true, 24_000);
        assert_eq!(read, held);
        t.read(read);
        assert_eq!(t.poll(neutral, true, 32_000), neutral);
    }

    #[test]
    fn unread_taps_expire_and_turning_off_drops_them() {
        let mut t = Taps::default();
        let rest = PadState::default();
        t.poll(PadState { left_trigger: 1., right_x: 0.8, ..rest }, true, 5);
        let second = PadState { buttons: A, ..rest };
        t.poll(second, true, 400_005);
        // The trigger's tap expired at 500 ms; A's (from 400 ms) is still kept.
        assert_eq!(t.poll(rest, true, 500_005), second);
        assert_eq!(t.poll(rest, false, 505_005), rest);
        assert_eq!(t.poll(rest, true, 515_005), rest);
    }

    #[test]
    fn a_reset_drops_unread_taps_but_a_press_at_the_same_poll_is_kept() {
        let rest = PadState::default();
        let click = PadState { buttons: A, ..rest };
        let mut t = Taps::default();
        t.poll(click, true, 1_000);
        // Focus lost and back between polls: the click not read yet is dropped.
        t.reset();
        assert_eq!(t.poll(rest, true, 9_000), rest);
        // A click sampled on the poll of the reset (after it) is a tap as any.
        t.reset();
        t.poll(click, true, 17_000);
        assert_eq!(t.poll(rest, true, 25_000), click);
    }

    #[test]
    fn a_click_survives_a_260ms_hitch() {
        let rest = PadState::default();
        let click = PadState { buttons: A, ..rest };
        let mut t = Taps::default();
        t.poll(click, true, 1_000);
        // Released 60 ms later, read by the title only after a 260 ms frame.
        t.poll(rest, true, 61_000);
        assert_eq!(t.poll(rest, true, 261_000), click);
    }
}

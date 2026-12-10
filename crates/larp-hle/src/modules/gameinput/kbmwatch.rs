//! The keyboard and mouse staying the game's (`LARP_KBM_STAYS`, on; `=0` behaves as 1.2.4.2), and
//! the log lines that pin it when they do not.
//!
//! Players: "mouse and keyboard controls break after some time of playing"; "movement works, but
//! mouse input does not" (#243). With `controls.ini` the mouse was let go on any focus loss (Alt+Tab,
//! an overlay, a pop-up) and on any pad press, and only a left click in the window took it again;
//! meanwhile the keys fell back to a fixed table (WASD still moved; E, F, Space, Shift and the mouse
//! did nothing). With this on: the mouse is taken back when it moves in the window again
//! (`mouse::handle_window_message`), the keys keep `controls.ini`'s binds while it is let go
//! (`fallback`), raw mouse input is registered again on every focus gain and when the mouse moves
//! over the window but no raw input came for 5 s.
//!
//! Always (the switch or not): an INFO line when the focus, the capture or the device in use
//! (keyboard or pad) changes, and a WARN (at most once a minute) when the mouse moves over the window
//! but no raw input came for 5 s. With the switch on, also a WARN when keys or mouse buttons are held
//! 5 s in the focused window but the pad the game gets presses nothing.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering::Relaxed};

use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use super::{KeyState, PadState};

/// How long input may go without reaching the game before it is said (µs).
const STUCK_US: u64 = 5_000_000;
/// The "no raw mouse input" WARN at most this often (µs): with `LARP_KBM_STAYS=0` nothing registers
/// raw input again, and it would come every 5 s.
const RAW_WARN_US: u64 = 60_000_000;
/// When that WARN was last said (µs, `super::now`); 0: never.
static RAW_WARNED_US: AtomicU64 = AtomicU64::new(0);

/// Whether the "no raw mouse input" WARN is said at `now`, last said at `warned` (0: never).
fn raw_warn_due(now: u64, warned: u64) -> bool {
    warned == 0 || now.saturating_sub(warned) >= RAW_WARN_US
}

/// `LARP_KBM_STAYS` is not `0`.
pub(crate) fn stays() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_KBM_STAYS").map_or(true, |v| v.trim() != "0"))
}

/// When raw mouse input last came, or was registered (µs, `super::now`); 0: never registered.
static LAST_RAW_US: AtomicU64 = AtomicU64::new(0);
/// The client position of the last `WM_MOUSEMOVE`.
static LAST_MOVE: AtomicIsize = AtomicIsize::new(-1);

/// Raw mouse input was registered (`mouse`, `crate::mouselook`): the 5 s wait starts again.
pub(crate) fn raw_registered() {
    LAST_RAW_US.store(super::now().max(1), Relaxed);
}

/// Raw input is lost: the mouse moved over the focused window (`pos` other than `last_pos`) and no
/// raw input came for [`STUCK_US`] since `last_raw` (0: never registered, nothing to lose).
fn raw_lost(now: u64, last_raw: u64, pos: isize, last_pos: isize) -> bool {
    last_raw != 0 && pos != last_pos && now.saturating_sub(last_raw) > STUCK_US
}

/// Every message to the game's windows (`mnk::window_message`, either keyboard and mouse).
pub(super) fn window_message(hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) {
    match message {
        wm::WM_ACTIVATE => tracing::info!(
            window = format_args!("{hwnd:p}"),
            "input: focus {}",
            if wparam & 0xFFFF == 0 { "lost" } else { "gained" }
        ),
        wm::WM_SETFOCUS if stays() => {
            // Registered again for the window now in front: whatever took the mouse's raw input
            // meanwhile (another window, an overlay) gives it back.
            super::mouse::forget_raw_window();
            crate::mouselook::forget_raw_window();
        }
        wm::WM_INPUT => LAST_RAW_US.store(super::now().max(1), Relaxed),
        wm::WM_MOUSEMOVE => {
            let last = LAST_MOVE.swap(lparam, Relaxed);
            // SAFETY: a plain query.
            let front = unsafe { wm::GetForegroundWindow() } == hwnd;
            let now = super::now();
            if front && raw_lost(now, LAST_RAW_US.load(Relaxed), lparam, last) {
                if raw_warn_due(now, RAW_WARNED_US.load(Relaxed)) {
                    RAW_WARNED_US.store(now.max(1), Relaxed);
                    tracing::warn!(
                        again = stays(),
                        "input: the mouse moves over the game's window but no raw mouse input came for 5 s (mouse look gets nothing); registered again unless LARP_KBM_STAYS=0 (said at most once a minute)"
                    );
                }
                raw_registered();
                if stays() {
                    super::mouse::forget_raw_window();
                    crate::mouselook::forget_raw_window();
                }
            }
        }
        _ => {}
    }
}

/// Input held that does not reach the game, as a run of polls.
#[derive(Default)]
struct Stuck {
    since: Option<u64>,
    said: bool,
}

impl Stuck {
    /// A poll at `now` (µs): `held` input held, `reached` the game's pad presses something. True
    /// once a run of [`STUCK_US`] without it reaching, then not again until it reaches or is let go.
    fn step(&mut self, held: bool, reached: bool, now: u64) -> bool {
        if !held || reached {
            *self = Self::default();
            return false;
        }
        let since = *self.since.get_or_insert(now);
        if self.said || now.saturating_sub(since) < STUCK_US {
            return false;
        }
        self.said = true;
        true
    }
}

static STUCK: std::sync::Mutex<Stuck> = std::sync::Mutex::new(Stuck { since: None, said: false });
static SAID_ANY: AtomicBool = AtomicBool::new(false);

/// A poll (`State::poll`): `keys` the keyboard's held keys (none without the focus), `typed` the
/// pad the keyboard and mouse press. Native input's keys go to the game itself and are left out.
pub(super) fn poll(keys: &[KeyState], typed: &PadState, now: u64) {
    if crate::native::enabled() || super::f10_open() {
        return;
    }
    let wasd = keys.iter().any(|k| matches!(k.virtual_key, b'W' | b'A' | b'S' | b'D'));
    // SAFETY: plain queries.
    let buttons = || unsafe {
        windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(1) < 0
            || windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(2) < 0
    };
    let held = wasd || (super::host::focused() && buttons());
    if STUCK.lock().unwrap_or_else(|e| e.into_inner()).step(held, typed.pressed(), now) {
        tracing::warn!(
            first = !SAID_ANY.swap(true, Relaxed),
            pad_in_use = super::HOST_PAD_USED.load(Relaxed),
            mouse_captured = super::mouse::mouse_captured(),
            wasd,
            "input: keys or mouse buttons held 5 s in the focused game window, but the pad the game gets presses nothing"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_input_that_reaches_nothing_is_said_once_after_5_s() {
        let mut s = Stuck::default();
        assert!(!s.step(true, false, 1_000));
        assert!(!s.step(true, false, 1_000 + STUCK_US - 1));
        assert!(s.step(true, false, 1_000 + STUCK_US));
        assert!(!s.step(true, false, 1_000 + 3 * STUCK_US), "said once a run");
        assert!(!s.step(true, true, 1_000 + 4 * STUCK_US), "it reached: a new run");
        assert!(!s.step(true, false, 1_000 + 4 * STUCK_US));
        assert!(s.step(true, false, 1_000 + 5 * STUCK_US));
        assert!(!s.step(false, false, 1_000 + 6 * STUCK_US));
        assert!(!s.step(true, false, 1_000 + 6 * STUCK_US + 1), "let go: a new run");
    }

    #[test]
    fn raw_input_is_lost_only_after_5_s_of_moves_without_it() {
        assert!(!raw_lost(10 * STUCK_US, 0, 5, 4), "never registered");
        assert!(!raw_lost(STUCK_US, 1, 5, 4), "not 5 s yet");
        assert!(raw_lost(STUCK_US + 2, 1, 5, 4));
        assert!(!raw_lost(STUCK_US + 2, 1, 5, 5), "same position: a synthetic move");
    }

    #[test]
    fn the_raw_input_warning_comes_once_a_minute_at_most() {
        assert!(raw_warn_due(STUCK_US, 0), "never said");
        assert!(!raw_warn_due(RAW_WARN_US, 1));
        assert!(raw_warn_due(RAW_WARN_US + 1, 1));
    }
}

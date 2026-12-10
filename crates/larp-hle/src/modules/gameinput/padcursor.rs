//! The cursor hidden while a pad plays and the game's window has the focus
//! (`pad_hides_cursor`, on by default since 1.3, owner: "if the window is in
//! focus and a user is using a controller then it hides the mouse";
//! `pad_hides_cursor = off` or `LARP_PAD_HIDES_CURSOR=0` keeps the cursor).
//!
//! A pad's use ([`poll`]) hides the system cursor over the game's window
//! while that window is the one in front (any size: windowed, borderless or
//! covering its monitor). Moving the mouse past a few pixels, a mouse
//! button or a key shows it again. Everywhere: the world, the menus and the
//! map, with bindings.ini or without.
//!
//! From CNF's larp (2026-12-06e), by way of cuddlyblanket/larp-frontier
//! (9f414d87d).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

/// The mouse must move this far (pixels, either way) to show the cursor
/// again: a resting mouse's jitter stays below it.
const MOVE_PX: i32 = 3;

/// A pad was the input used last.
static PAD: AtomicBool = AtomicBool::new(false);
/// The game's window, as the last message came to it.
static WINDOW: AtomicUsize = AtomicUsize::new(0);
/// Where the cursor stood when the pad took over.
static AT_X: AtomicI32 = AtomicI32::new(0);
static AT_Y: AtomicI32 = AtomicI32::new(0);

/// Whether `text` (the variable's or settings.ini's) leaves it on: on unless
/// `off` / `0` (nothing or `default`: on).
fn asked(text: Option<&str>) -> bool {
    !text.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let env = std::env::var("LARP_PAD_HIDES_CURSOR").ok();
        let on = asked(env.as_deref().or_else(|| crate::settings::chosen("pad_hides_cursor")));
        if on {
            tracing::info!("input: the cursor hides over the focused window while a pad plays (pad_hides_cursor)");
        }
        on
    })
}

fn cursor() -> Option<POINT> {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: a plain query into a local.
    (unsafe { wm::GetCursorPos(&mut p) } != 0).then_some(p)
}

/// Whether `hwnd` is the window in front (has the focus).
fn focused(hwnd: *mut std::ffi::c_void) -> bool {
    // SAFETY: a plain query.
    let front = unsafe { wm::GetForegroundWindow() };
    !front.is_null() && front == hwnd
}

/// Whether a host pad is in use: a button, a trigger past a quarter or a
/// stick past half way (a resting stick's drift stays below).
fn in_use(pad: &super::PadState) -> bool {
    pad.buttons != 0
        || pad.left_trigger > 0.25
        || pad.right_trigger > 0.25
        || [pad.left_x, pad.left_y, pad.right_x, pad.right_y].iter().any(|v| v.abs() > 0.5)
}

/// A host pad at a poll (the poll's thread). The first use after the mouse
/// and keyboard hides the cursor at once: the window is sent the message
/// the cursor's move would send, which [`window_message`] answers.
pub(super) fn poll(pad: &super::PadState) {
    if !in_use(pad) || !on() || PAD.swap(true, Relaxed) {
        return;
    }
    if let Some(p) = cursor() {
        AT_X.store(p.x, Relaxed);
        AT_Y.store(p.y, Relaxed);
    }
    let hwnd = WINDOW.load(Relaxed) as *mut std::ffi::c_void;
    if !hwnd.is_null() {
        let lparam = (wm::HTCLIENT as isize) | ((wm::WM_MOUSEMOVE as isize) << 16);
        // SAFETY: a posted message to a window of this process.
        unsafe { wm::PostMessageW(hwnd, wm::WM_SETCURSOR, hwnd as usize, lparam) };
    }
}

fn give_back(why: &str) {
    if PAD.swap(false, Relaxed) {
        tracing::debug!("input: the cursor shows again ({why})");
    }
}

/// A message to the game's window, before anything else sees it: `Some(1)`
/// when the cursor was hidden (the message is answered).
pub(super) fn window_message(hwnd: *mut std::ffi::c_void, message: u32, lparam: isize) -> Option<isize> {
    if !on() {
        return None;
    }
    WINDOW.store(hwnd as usize, Relaxed);
    match message {
        wm::WM_KEYDOWN | wm::WM_SYSKEYDOWN => give_back("a key"),
        wm::WM_LBUTTONDOWN | wm::WM_RBUTTONDOWN | wm::WM_MBUTTONDOWN | wm::WM_XBUTTONDOWN | wm::WM_MOUSEWHEEL => {
            give_back("a mouse button")
        }
        wm::WM_SETCURSOR if PAD.load(Relaxed) && (lparam & 0xFFFF) as u32 == wm::HTCLIENT => {
            let moved = cursor().is_some_and(|p| {
                (p.x - AT_X.load(Relaxed)).abs() >= MOVE_PX || (p.y - AT_Y.load(Relaxed)).abs() >= MOVE_PX
            });
            if moved {
                give_back("the mouse moved");
            } else if focused(hwnd) {
                // SAFETY: a plain Win32 call on the window's thread.
                unsafe { wm::SetCursor(std::ptr::null_mut()) };
                return Some(1);
            }
        }
        _ => {}
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_unless_turned_off() {
        assert!(asked(None));
        assert!(asked(Some("default")));
        assert!(!asked(Some("off")));
        assert!(!asked(Some(" 0 ")));
        assert!(asked(Some(" On ")));
        assert!(asked(Some("1")));
    }

    #[test]
    fn a_resting_stick_is_not_use() {
        let rest = super::super::PadState { left_x: 0.3, right_trigger: 0.2, ..Default::default() };
        assert!(!in_use(&rest));
        assert!(in_use(&super::super::PadState { right_y: -0.7, ..Default::default() }));
        assert!(in_use(&super::super::PadState { buttons: 1, ..Default::default() }));
    }
}

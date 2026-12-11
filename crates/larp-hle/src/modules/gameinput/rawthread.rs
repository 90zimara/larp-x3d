//! `LARP_MOUSE_THREAD` (on by default since the camera fix; `0` / `off` as before): the mouse's raw
//! input on a thread of its own at the highest priority, a message-only window registered with
//! `RIDEV_INPUTSINK`, instead of on the game's window, whose messages wait for the title's loop (once
//! a frame: at 30-40 fps a 1000-8000 Hz mouse's packets came in bursts). The look takes the counts
//! gathered up to its own moment; read on the game window they were those of the loop's last run,
//! which falls at another moment of the frame than the look and slips across it, so a steady hand
//! turned the camera by none in one frame and by two frames' worth in the next: in pieces, the more
//! visible the more a scope magnifies it (`crate::mousediag` measures it). Adapted from LarpCeption
//! d2f1ae8 (larpalpatin, GPL-3.0-or-later), by way of DelusionalWizard/Delusion d81f6c1
//! (GPL-3.0-or-later).
//!
//! Windows keeps one raw mouse registration a process: whichever registered last gets every packet
//! and the others none ("the mouse stops working", #243). So this thread is the only owner while it
//! runs: both registrations (`mouse::register_raw_mouse` for `controls.ini`, `mouselook::register_raw`
//! for `bindings.ini`) hand over to [`take_over`] instead of registering the game's window, also when
//! `kbmwatch` asks for raw input again (a focus gain, or none for 5 s while the mouse moves over the
//! window): the thread registers its own window again. The thread fans every packet out to what the
//! game window's `WM_INPUT` fed before: `kbmwatch`'s "raw input came", then `bindings.ini`'s look
//! (`mouselook::raw_counts`) or `controls.ini`'s mouse (`mouse::thread_motion`: the prompts' travel,
//! the hand-back from a pad, native input, the look or the stick). `RIDEV_INPUTSINK` delivers in the
//! background too: packets count only while a window of ours is in front, as before. Where the
//! thread does not start, the game's window registers as before.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Once, OnceLock};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

/// The thread's message: register raw input again (its window, on its thread).
const REGISTER_AGAIN: u32 = wm::WM_APP + 0x2c1;
/// How long the in-front check holds (µs): the thread does not ask Windows at every packet.
const FRONT_CHECK_US: u64 = 4_000;

/// The thread runs and has the mouse's raw input.
static OWNS: AtomicBool = AtomicBool::new(false);
/// Its message-only window.
static SINK: AtomicUsize = AtomicUsize::new(0);

/// `LARP_MOUSE_THREAD` is on (the default; `0`, `off`, `false` or `no` turn it off).
fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| wanted_of(std::env::var("LARP_MOUSE_THREAD").ok().as_deref()))
}

/// [`wanted`] for the variable's text: on unless `0`, `off`, `false` or `no`.
fn wanted_of(given: Option<&str>) -> bool {
    !given.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// Instead of registering raw mouse input for the game's window (on its thread, in front): with
/// `LARP_MOUSE_THREAD` on, the thread is started the first time and registers its own window again
/// each time after. True when the thread has the mouse (the caller registers nothing); false to
/// register the game's window as before (switch off, or the thread did not start).
pub(crate) fn take_over() -> bool {
    if !wanted() {
        return false;
    }
    static START: Once = Once::new();
    let mut first = false;
    START.call_once(|| {
        first = true;
        start();
    });
    if !OWNS.load(Ordering::Acquire) {
        return false;
    }
    if !first {
        // SAFETY: a message to our own window; a closed one refuses it.
        unsafe { wm::PostMessageW(SINK.load(Ordering::Acquire) as _, REGISTER_AGAIN, 0, 0) };
    }
    super::kbmwatch::raw_registered();
    true
}

/// The thread's window while it has the mouse, else 0 (`crate::mousediag`'s probe).
pub(crate) fn sink_window() -> usize {
    if OWNS.load(Ordering::Acquire) { SINK.load(Ordering::Acquire) } else { 0 }
}

/// Registers the mouse's raw input for `hwnd` (the thread's window), in the background too.
fn register(hwnd: HWND) -> bool {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RIDEV_INPUTSINK, RegisterRawInputDevices};
    let rid = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
    // SAFETY: one device entry for a window of this thread.
    unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0 }
}

/// A window of ours is in front, asked at most every [`FRONT_CHECK_US`] (on the thread only).
fn in_front() -> bool {
    use std::cell::Cell;
    thread_local! {
        /// When it was last asked (µs, `super::now`), and the answer.
        static LAST: Cell<(u64, bool)> = const { Cell::new((0, false)) };
    }
    let now = super::now();
    LAST.with(|last| {
        let (at, front) = last.get();
        if at != 0 && now.saturating_sub(at) < FRONT_CHECK_US {
            return front;
        }
        let front = super::host::focused();
        last.set((now.max(1), front));
        front
    })
}

/// A packet's motion to what the game window's `WM_INPUT` fed before (the module's doc).
fn fan_out(dx: i32, dy: i32) {
    if !in_front() {
        return;
    }
    if super::mnk::enabled() {
        crate::mouselook::raw_counts(dx, dy);
    } else {
        super::mouse::thread_motion(dx, dy);
    }
}

unsafe extern "system" fn sink(hwnd: HWND, message: u32, wparam: usize, lparam: isize) -> isize {
    // `LARP_MOUSE_DIAG`'s probe (its own message), and the packets' times.
    if crate::mousediag::thread_message(message, lparam) {
        return 0;
    }
    match message {
        wm::WM_INPUT => {
            // The quiet watch's clock, as the game window's `WM_INPUT` set it.
            super::kbmwatch::raw_registered();
            if let Some((dx, dy)) = crate::mouselook::raw_motion(lparam) {
                let _ = std::panic::catch_unwind(|| fan_out(dx, dy));
            }
        }
        REGISTER_AGAIN => {
            if !register(hwnd) {
                tracing::warn!(error = %std::io::Error::last_os_error(), "mouse: the raw input thread's registration was refused");
            }
            return 0;
        }
        _ => {}
    }
    // SAFETY: the default handling of our own window's message.
    unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// Starts the thread and waits (2 s at most) until it has the mouse or gave up.
fn start() {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<(), &'static str>>(1);
    let spawned = std::thread::Builder::new().name("larp raw mouse".into()).spawn(move || {
        // SAFETY: a message-only window of ours on this thread, and its message loop.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let instance = GetModuleHandleW(std::ptr::null());
            let class: Vec<u16> = "LarpRawMouse\0".encode_utf16().collect();
            let wc = wm::WNDCLASSW { lpfnWndProc: Some(sink), hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            if wm::RegisterClassW(&wc) == 0 {
                let _ = tx.send(Err("its window class was refused"));
                return;
            }
            let hwnd = wm::CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                wm::HWND_MESSAGE,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                let _ = tx.send(Err("its window was refused"));
                return;
            }
            if !register(hwnd) {
                wm::DestroyWindow(hwnd);
                let _ = tx.send(Err("raw input was refused"));
                return;
            }
            SINK.store(hwnd as usize, Ordering::Release);
            OWNS.store(true, Ordering::Release);
            let _ = tx.send(Ok(()));
            let mut msg: wm::MSG = std::mem::zeroed();
            while wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                wm::DispatchMessageW(&msg);
            }
            OWNS.store(false, Ordering::Release);
        }
    });
    if spawned.is_err() {
        tracing::warn!("mouse: the raw input thread did not start; raw input on the game window");
        return;
    }
    match rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(Ok(())) => {
            tracing::info!("mouse: raw mouse input on its own thread (LARP_MOUSE_THREAD, on; 0 puts it back on the game window), the game window registers none")
        }
        Ok(Err(why)) => tracing::warn!(why, "mouse: the raw input thread did not start; raw input on the game window"),
        Err(_) => tracing::warn!("mouse: the raw input thread did not answer; raw input on the game window"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_is_on_unless_turned_off() {
        assert!(wanted_of(None));
        assert!(wanted_of(Some("")));
        assert!(wanted_of(Some("1")));
        assert!(wanted_of(Some(" On ")));
        assert!(!wanted_of(Some("0")));
        assert!(!wanted_of(Some(" OFF ")));
        assert!(!wanted_of(Some("false")));
        assert!(!wanted_of(Some("no")));
    }
}

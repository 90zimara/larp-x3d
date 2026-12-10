//! Keeps the screen on and the PC awake while the game runs
//! (`LARP_KEEP_AWAKE=1`, off by default; read once).
//!
//! A pad read through SDL or GameInput is not input Windows sees: its idle
//! timer runs on during a long drive with the pad alone, and the screen can
//! go dark or the PC sleep in the middle of play. For as long as the
//! [`Awake`] that `run` holds lives, a power request asks for the display
//! and the system (`powercfg /requests`, run as administrator, lists it under
//! DISPLAY and SYSTEM with this module's reason). Where a power request
//! cannot be made, `SetThreadExecutionState` on the holding thread asks the
//! same. Dropped (or the process gone), the request goes with it.
//!
//! The game's own display deferrals (`modules::display`) hold the display
//! only while the game asks (cutscenes); this one is held for the whole run.
//! From the earlier DILIH runtime (`DILIH_KEEP_AWAKE`, on there).

/// Whether the switch asks for it: `1`, as every new switch.
fn wanted(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// The request held; let go when dropped.
#[derive(Debug)]
pub struct Awake {
    how: How,
}

#[derive(Debug)]
enum How {
    /// A power request's handle.
    Request(windows_sys::Win32::Foundation::HANDLE),
    /// The holding thread's execution state.
    ThreadState,
}

// SAFETY: a kernel handle, usable from any thread; the thread state is let
// go wherever the guard ends up (a call from another thread only clears that
// thread's, which is harmless).
unsafe impl Send for Awake {}

/// Asks Windows to keep the screen on and the PC awake until the returned
/// guard is dropped; `None` unless `LARP_KEEP_AWAKE=1`, or when nothing
/// could be asked (said in the log).
pub fn hold() -> Option<Awake> {
    if !wanted(std::env::var("LARP_KEEP_AWAKE").ok().as_deref()) {
        return None;
    }
    let awake = request().or_else(thread_state);
    match &awake {
        Some(Awake { how: How::Request(_) }) => tracing::info!(
            "keep awake: the screen stays on and the PC awake while the game runs (a power request; LARP_KEEP_AWAKE=1)"
        ),
        Some(Awake { how: How::ThreadState }) => tracing::info!(
            "keep awake: the screen stays on and the PC awake while the game runs (SetThreadExecutionState; LARP_KEEP_AWAKE=1)"
        ),
        None => tracing::warn!("keep awake: Windows took neither a power request nor an execution state; the screen may go dark"),
    }
    awake
}

/// A power request for the display and the system.
fn request() -> Option<Awake> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Power::{
        PowerCreateRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired, PowerSetRequest,
    };
    use windows_sys::Win32::System::Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT};
    let mut reason: Vec<u16> =
        "larp-dilih: the game is running (pad input does not reset the idle timer)\0".encode_utf16().collect();
    let mut context = REASON_CONTEXT { Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING, ..Default::default() };
    context.Reason.SimpleReasonString = reason.as_mut_ptr();
    // SAFETY: a filled structure whose string lives through the call (the system copies it).
    let handle = unsafe { PowerCreateRequest(&context) };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: our own request's handle.
    let set = unsafe {
        PowerSetRequest(handle, PowerRequestDisplayRequired) != 0 && PowerSetRequest(handle, PowerRequestSystemRequired) != 0
    };
    if !set {
        // SAFETY: as above; nothing else holds it.
        unsafe { CloseHandle(handle) };
        return None;
    }
    Some(Awake { how: How::Request(handle) })
}

/// The holding thread's execution state, where no power request was made.
fn thread_state() -> Option<Awake> {
    use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
    // SAFETY: a plain call; 0 says it failed.
    let before = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED) };
    (before != 0).then_some(Awake { how: How::ThreadState })
}

impl Drop for Awake {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Power::{
            ES_CONTINUOUS, PowerClearRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired, SetThreadExecutionState,
        };
        // SAFETY: our own request's handle, closed once; a plain call otherwise.
        unsafe {
            match self.how {
                How::Request(handle) => {
                    PowerClearRequest(handle, PowerRequestDisplayRequired);
                    PowerClearRequest(handle, PowerRequestSystemRequired);
                    CloseHandle(handle);
                }
                How::ThreadState => {
                    SetThreadExecutionState(ES_CONTINUOUS);
                }
            }
        }
        tracing::info!("keep awake: let go");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_asked() {
        assert!(!wanted(None));
        assert!(!wanted(Some("")));
        assert!(!wanted(Some("0")));
        assert!(!wanted(Some("on")));
        assert!(wanted(Some("1")) && wanted(Some(" 1")));
    }

    /// A request is made and let go (Windows takes it from any process, no rights needed).
    #[test]
    fn a_request_is_made_and_let_go() {
        let awake = request().or_else(thread_state);
        assert!(awake.is_some());
        drop(awake);
    }
}

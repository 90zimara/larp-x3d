//! Native keyboard and mouse (`crate::native_input`, `LARP_NATIVE_INPUT=1`):
//! shared state between `native_input` and `gameinput` / `mouselook` so keys
//! and mouse clicks reach the game natively instead of through the stand-in
//! gamepad.
//!
//! From Night6767/native-truekeys (`Night6767/src/native.rs`, MIT, (c) the
//! truekeys contributors: Night6767 and FiveNine), adapted: `mousehook` is our
//! `mouselook`, the map's native click is not made (our map mouse presses A),
//! and the bindings file defaults to one made from controls.ini
//! ([`bindings_path`]).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, PoisonError};

/// GameInput pad buttons now read natively from their keys, plus the bits
/// below.
pub static NATIVE_BUTTONS: AtomicU32 = AtomicU32::new(0);
/// Left trigger, right trigger (the mouse buttons native), left stick (WASD native).
pub const NATIVE_LT: u32 = 0x1_0000;
pub const NATIVE_RT: u32 = 0x2_0000;
pub const NATIVE_LEFT_STICK: u32 = 0x4_0000;

static DX: AtomicI32 = AtomicI32::new(0);
static DY: AtomicI32 = AtomicI32::new(0);
static TL_DX: AtomicI32 = AtomicI32::new(0);
static TL_DY: AtomicI32 = AtomicI32::new(0);
static TL_WHEEL: AtomicI32 = AtomicI32::new(0);
static MENU_SCROLL: AtomicI32 = AtomicI32::new(0);
static WHEEL_HELD: AtomicBool = AtomicBool::new(false);
static WHEEL: Mutex<(f32, f32)> = Mutex::new((0.0, 0.0));

/// Native input is on (`LARP_NATIVE_INPUT=1`): the keyboard's stand-in pad is
/// then off entirely (no key or click presses a pretend controller button), so
/// what native input misses shows as missing.
pub fn enabled() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os("LARP_NATIVE_INPUT").is_some_and(|v| v == "1"));
    *ON
}

/// The mouse camera goes through the game's look actions (`LARP_NATIVE_CAMERA=1`);
/// `mousehook` then only observes and disables the game's look acceleration.
pub fn native_camera() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os("LARP_NATIVE_CAMERA").is_some_and(|v| v == "1"));
    *ON
}

/// Called from `gameinput::mouse` on every relative `WM_INPUT` mouse packet.
pub(crate) fn on_raw_motion(dx: i32, dy: i32, captured: bool) {
    TL_DX.fetch_add(dx, Relaxed);
    TL_DY.fetch_add(dy, Relaxed);
    if captured {
        DX.fetch_add(dx, Relaxed);
        DY.fetch_add(dy, Relaxed);
    }
}

/// Called from `gameinput::mouse` on `WM_MOUSEWHEEL` (both captured and in menus).
pub(crate) fn on_wheel(delta: i32) {
    TL_WHEEL.fetch_add(delta, Relaxed);
    MENU_SCROLL.fetch_add(delta, Relaxed);
}

/// The weapon wheel's pointing from the mouse while `held` (unit length);
/// `None` when not held or the mouse is not captured.
pub fn wheel(held: bool) -> Option<(f32, f32)> {
    if !mouse_captured() {
        WHEEL_HELD.store(false, Relaxed);
        return None;
    }
    let was = WHEEL_HELD.swap(held, Relaxed);
    held.then(|| {
        let mut at = WHEEL.lock().unwrap_or_else(PoisonError::into_inner);
        if !was {
            *at = (0.0, 0.0);
            DX.store(0, Relaxed);
            DY.store(0, Relaxed);
        }
        let x = at.0 + DX.swap(0, Relaxed) as f32 / 120.0;
        let y = at.1 - DY.swap(0, Relaxed) as f32 / 120.0;
        let length = x.hypot(y).max(1.0);
        *at = (x / length, y / length);
        *at
    })
}

/// Whether the game holds the mouse (play, not a menu): native mouse buttons
/// are fed only then; in menus the clicks stay the menu's.
pub fn mouse_captured() -> bool {
    crate::modules::gameinput::mouse_captured()
}

/// The native bindings file: `LARP_NATIVE_BINDINGS`, else the one larp makes from
/// controls.ini (the owner's keymap with the user's lines over it) the first time it is
/// asked for, in the temporary folder; `None` if it could not be written.
pub fn bindings_path() -> Option<std::ffi::OsString> {
    static MADE: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
    if let Some(given) = std::env::var_os("LARP_NATIVE_BINDINGS") {
        return Some(given);
    }
    MADE.get_or_init(|| {
        let text = crate::modules::gameinput::native_bindings_text()?;
        let path = std::env::temp_dir().join("larp-native-bindings.ini");
        match std::fs::write(&path, text) {
            Ok(()) => {
                tracing::info!(path = %path.display(), "native input: bindings made from controls.ini");
                Some(path.into_os_string())
            }
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "native input: the bindings made from controls.ini were not written");
                None
            }
        }
    })
    .clone()
}

/// The world map's short click as a native accept: not made here (our map mouse,
/// `gameinput::menumouse`, presses A for it), so never.
pub fn take_native_click() -> bool {
    false
}

/// Scroll wheel notches since the last call (up positive, 120 units per notch).
pub fn menu_scroll_notches() -> i32 {
    let mut d = MENU_SCROLL.load(Relaxed);
    loop {
        let notches = d / 120;
        if notches == 0 {
            return 0;
        }
        match MENU_SCROLL.compare_exchange(d, d - notches * 120, Relaxed, Relaxed) {
            Ok(_) => return notches,
            Err(now) => d = now,
        }
    }
}

/// Mouse counts since the last call for the native camera (0 in menus / while the
/// weapon wheel is held).
pub fn camera_delta() -> (i32, i32) {
    if !mouse_captured() || WHEEL_HELD.load(Relaxed) {
        return (0, 0);
    }
    (DX.swap(0, Relaxed), DY.swap(0, Relaxed))
}

/// Raw mouse counts and wheel delta since the last call (input timeline).
pub fn timeline_mouse() -> (i32, i32, i32) {
    (TL_DX.swap(0, Relaxed), TL_DY.swap(0, Relaxed), TL_WHEEL.swap(0, Relaxed))
}

/// The camera look block's processed heading / pitch at the last look call, and the count.
pub fn look_out() -> (f32, f32, u32) {
    crate::mouselook::look_out()
}

/// The camera look block the look function last filled (0 before the first call).
pub fn look_block() -> u64 {
    crate::mouselook::look_block()
}

/// The active look block's zoom scale (`block + 0x20`, ~1.0 on foot, ~0.5 in binoculars).
pub fn look_zoom() -> f32 {
    crate::mouselook::look_zoom()
}

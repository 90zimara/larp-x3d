//! Mouse and keyboard as a pad, from `bindings.ini` (`LARP_MNK_BINDINGS`,
//! the file's path; unset or a file that does not read: off). The package
//! ships one beside `larp.exe` (`bindings.txt` here), the launcher's
//! "Simple controller layout" (1.3; controls.ini stays the default). Ported from
//! Darner's `mnk.rs` (v2026.12.04.01): keys and mouse buttons press the
//! pad's buttons, triggers and left stick as the file binds them; the
//! mouse's motion is the right stick (the cursor kept at the window's
//! centre and hidden while the game window has the focus); each wheel notch
//! is a short press of `WheelUp` or `WheelDown`.
//!
//! Keys are read from the keyboard state the poll already has, so the F10
//! menu, which takes the keys while open, takes these too; the mouse's look
//! rests while it is open.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use super::menumouse::UiMode;
use super::taps::Taps;
use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP,
    VIEW, X, Y,
};

/// The settings menu (F10) takes the input: the mouse rests and the cursor
/// is left free. Set by the poll (`menu_input`).
pub(super) static MENU_OPEN: AtomicBool = AtomicBool::new(false);

/// Whether `vk` names a mouse button (`Mouse1`..`Mouse5` are the virtual
/// keys 1, 2, 4, 5 and 6).
fn is_mouse_button(vk: u8) -> bool {
    matches!(vk, 1..=6)
}

/// The mouse buttons the window's message loop has seen down, a bit per
/// virtual key: a press the 8 ms poll races with is still seen, and a
/// release is the real button-up.
static LATCHED: AtomicU32 = AtomicU32::new(0);

/// The mouse buttons' bits in [`LATCHED`] (virtual keys 1 to 6).
const MOUSE_BITS: u32 = 0b111_1110;

/// Whether a poll reconciles [`LATCHED`] with the mouse's buttons as they are
/// (`LARP_MNK_BUTTON_RECONCILE`, on unless `0`; [`reconcile_latched`]).
fn button_reconcile() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_MNK_BUTTON_RECONCILE").map_or(true, |v| v.trim() != "0"))
}

/// The buttons held by [`LATCHED`] at a poll that found `physical` held (logical buttons, as the
/// window's messages name them), and the latch let go of each the mouse has up. A button-up the
/// window never saw (the release came while the cursor was outside the window: VODKA 0.7.1,
/// Kal0s-design #1125) held the button until the next press or focus loss; now a press the poll
/// did not see held (down and up between two polls, or its up still on its way) is still held for
/// this one poll, then the latch follows the mouse.
fn reconcile_latched(latched: &AtomicU32, physical: u32) -> u32 {
    latched.fetch_and(physical | !MOUSE_BITS, Relaxed) & MOUSE_BITS
}

/// The mouse buttons held now, a bit per virtual key as the window's messages name them, `down`
/// asking `GetAsyncKeyState` for a virtual key. It reads the physical buttons: with `swapped`
/// (`SM_SWAPBUTTON`, a left-handed mouse) the left and right are asked for each other
/// (`mouse::physical_button_vk`).
fn buttons_down(swapped: bool, down: impl Fn(u8) -> bool) -> u32 {
    [1u8, 2, 4, 5, 6]
        .into_iter()
        .filter(|&vk| down(super::mouse::physical_button_vk(vk, swapped)))
        .fold(0u32, |v, vk| v | 1 << vk)
}

/// Whether the focus left the game's window since the last poll that read it (`sample`): set by
/// the window's messages (`WM_KILLFOCUS`, `WM_ACTIVATE` inactive), so a focus lost and back
/// between two polls is still seen.
static FOCUS_LOST: AtomicBool = AtomicBool::new(false);

/// Whether a focus loss drops the mouse's state and the taps not read yet
/// (`LARP_MNK_FOCUS_RESET`, on unless `0`).
fn focus_reset() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_MNK_FOCUS_RESET").map_or(true, |v| v.trim() != "0"))
}

/// Whether window message `message` (with `wparam`) takes the focus from the window.
fn loses_focus(message: u32, wparam: usize) -> bool {
    message == wm::WM_KILLFOCUS || (message == wm::WM_ACTIVATE && wparam & 0xffff == wm::WA_INACTIVE as usize)
}

/// Forgets every button: the focus is gone, so no button-up is coming.
pub(crate) fn forget_buttons() {
    LATCHED.store(0, Relaxed);
}

/// A mouse message from the window's loop. Returns whether it was a button's.
pub(crate) fn note_button(message: u32, wparam: usize) -> bool {
    let (vk, held) = match message {
        wm::WM_LBUTTONDOWN => (1u8, true),
        wm::WM_LBUTTONUP => (1u8, false),
        wm::WM_RBUTTONDOWN => (2, true),
        wm::WM_RBUTTONUP => (2, false),
        wm::WM_MBUTTONDOWN => (4, true),
        wm::WM_MBUTTONUP => (4, false),
        // The high word of `wparam`: XBUTTON1 is Mouse4, XBUTTON2 Mouse5.
        wm::WM_XBUTTONDOWN | wm::WM_XBUTTONUP => {
            let which = ((wparam >> 16) & 0xffff) as u16;
            (if which == 2 { 6 } else { 5 }, message == wm::WM_XBUTTONDOWN)
        }
        _ => return false,
    };
    if held {
        LATCHED.fetch_or(1 << vk, Relaxed);
    } else {
        LATCHED.fetch_and(!(1 << vk), Relaxed);
    }
    true
}

const BUTTONS: &[(&str, u32)] = &[
    ("A", A),
    ("B", B),
    ("X", X),
    ("Y", Y),
    ("LB", LEFT_SHOULDER),
    ("RB", RIGHT_SHOULDER),
    ("LS", LEFT_STICK),
    ("RS", RIGHT_STICK),
    ("Menu", MENU),
    ("View", VIEW),
    ("DpadUp", UP),
    ("DpadDown", DOWN),
    ("DpadLeft", LEFT),
    ("DpadRight", RIGHT),
];
/// The triggers, the left stick's four ways and the right stick's (look,
/// beside the mouse).
const AXES: [&str; 10] =
    ["LT", "RT", "MoveLeft", "MoveRight", "MoveDown", "MoveUp", "LookLeft", "LookRight", "LookDown", "LookUp"];

/// The wheel as two pseudo virtual keys (0x0E and 0x0F are unassigned).
const WHEEL_UP: u8 = 0x0E;
const WHEEL_DOWN: u8 = 0x0F;
/// One notch, as `WM_MOUSEWHEEL` counts.
const WHEEL_DELTA: i32 = 120;
/// A notch presses its key this long, then lets go this long.
const WHEEL_PULSE_MS: u64 = 70;
const WHEEL_GAP_MS: u64 = 40;
/// Notches waiting, at most.
const WHEEL_QUEUE_MAX: usize = 16;

/// Wheel deltas as presses: each whole notch one short press, one after
/// another.
#[derive(Default)]
struct Wheel {
    /// Delta short of a whole notch.
    rest: i32,
    queue: VecDeque<u8>,
    /// The key being pressed, and until when (ms).
    now: Option<(u8, u64)>,
    /// No new press before this (ms).
    free_at: u64,
}

impl Wheel {
    /// A delta (positive: up); a turn the other way drops what was left.
    fn scroll(&mut self, delta: i32) {
        if delta != 0 && self.rest != 0 && (delta < 0) != (self.rest < 0) {
            self.rest = 0;
        }
        self.rest = self.rest.saturating_add(delta);
        let key = if self.rest > 0 { WHEEL_UP } else { WHEEL_DOWN };
        let n = (self.rest / WHEEL_DELTA).unsigned_abs() as usize;
        self.rest %= WHEEL_DELTA;
        for _ in 0..n {
            if self.queue.len() < WHEEL_QUEUE_MAX {
                self.queue.push_back(key);
            }
        }
    }

    /// The pseudo key pressed at `ms`, if any.
    fn poll(&mut self, ms: u64) -> Option<u8> {
        if let Some((key, until)) = self.now {
            if ms < until {
                return Some(key);
            }
            self.now = None;
            self.free_at = until + WHEEL_GAP_MS;
        }
        if ms >= self.free_at
            && let Some(key) = self.queue.pop_front()
        {
            self.now = Some((key, ms + WHEEL_PULSE_MS));
            return Some(key);
        }
        None
    }
}

fn wheel() -> MutexGuard<'static, Wheel> {
    static WHEEL: OnceLock<Mutex<Wheel>> = OnceLock::new();
    WHEEL.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// A `WM_MOUSEWHEEL` delta from the window procedure: counted while mouse
/// and keyboard is on, the window has the focus and F10 is closed.
pub(crate) fn wheel_scroll(hwnd: HWND, delta: i32) {
    if enabled() && !MENU_OPEN.load(Relaxed) && unsafe { wm::GetForegroundWindow() } == hwnd {
        wheel().scroll(delta);
    }
}

/// The native look's settings (`crate::mouselook`): `NativeAim` (1, or 0
/// for the right stick only), `AimSensitivity` (radians per mouse count,
/// unset: 0.0015), `InvertY` (0 or 1) and `MenuMouse` (1, or 0 for the
/// pad's way on menus and the map). `map`: the world map's mouse alone, the
/// menus left to the pad's way (controls.ini's `map_mouse`, `LARP_MAP_MOUSE`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AimSettings {
    pub native: bool,
    pub sensitivity: Option<f32>,
    pub invert_y: bool,
    pub menus: bool,
    pub map: bool,
}

impl Default for AimSettings {
    fn default() -> Self {
        Self { native: true, sensitivity: None, invert_y: false, menus: true, map: false }
    }
}

/// The native look's settings; `None` while mouse and keyboard is off. Its sensitivity is the
/// file's times the settings file's look row ([`look_sensitivity`]).
pub(crate) fn aim_settings() -> Option<AimSettings> {
    config().map(|b| AimSettings { sensitivity: Some(look_sensitivity()), ..b.aim })
}

/// The 1:1 look's radians a mouse count: the file's `AimSensitivity` (the look hook's default
/// without one) times the launcher's and F10's look sensitivity (1 at default: the file's own).
pub(crate) fn look_sensitivity() -> f32 {
    look_rate(config().and_then(|b| b.aim.sensitivity), super::mouse::bindings_sens(0))
}

fn look_rate(file: Option<f32>, look: f32) -> f32 {
    file.unwrap_or(crate::mouselook::DEFAULT_SENS) * look
}

/// The mouse as the right stick (menus, the weapon wheel, `NativeAim = 0`): the file's
/// `Sensitivity` times the look row and the situation's row (1 and 1 at default).
fn stick_rate(file: f32, look: f32, situation: f32) -> f32 {
    file * look * situation
}

fn flag(input: &str) -> Option<bool> {
    match input.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

struct Bindings {
    buttons: Vec<(u8, u32)>,
    axes: [Vec<u8>; 10],
    sensitivity: f32,
    /// Keys that sprint: the left stick clicked as the player starts moving with one held.
    sprint: Vec<u8>,
    sprint_mode: SprintMode,
    aim: AimSettings,
}

fn key(name: &str) -> Option<u8> {
    let name = name.trim().to_ascii_uppercase();
    if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(name.as_bytes()[0]);
    }
    if let Some(hex) = name.strip_prefix("0X") {
        return u8::from_str_radix(hex, 16).ok().filter(|v| *v > 0 && *v < 255);
    }
    Some(match name.as_str() {
        "MOUSE1" => 1,
        "MOUSE2" => 2,
        "MOUSE3" => 4,
        "MOUSE4" => 5,
        "MOUSE5" => 6,
        "WHEELUP" => WHEEL_UP,
        "WHEELDOWN" => WHEEL_DOWN,
        "BACKSPACE" => 8,
        "TAB" => 9,
        "ENTER" => 13,
        "SHIFT" => 16,
        "CTRL" => 17,
        "ALT" => 18,
        "ESC" => 27,
        "SPACE" => 32,
        "LEFT" => 37,
        "UP" => 38,
        "RIGHT" => 39,
        "DOWN" => 40,
        _ => return None,
    })
}

fn parse(file: &str) -> Result<Bindings, String> {
    let mut b = Bindings { buttons: Vec::new(), axes: Default::default(), sensitivity: 0.045, sprint: Vec::new(), sprint_mode: SprintMode::default(), aim: AimSettings::default() };
    for (i, line) in file.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let err = || format!("line {}: {}", i + 1, line);
        let (out, input) = line.split_once('=').ok_or_else(err)?;
        let out = out.trim();
        if out.eq_ignore_ascii_case("Sensitivity") {
            b.sensitivity =
                input.trim().parse::<f32>().ok().filter(|s| s.is_finite() && *s > 0.0).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("AimSensitivity") {
            b.aim.sensitivity = Some(
                input.trim().parse::<f32>().ok().filter(|s| s.is_finite() && *s > 0.0).ok_or_else(err)?,
            );
            continue;
        }
        if out.eq_ignore_ascii_case("NativeAim") {
            b.aim.native = flag(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("MenuMouse") {
            b.aim.menus = flag(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("SprintMode") {
            b.sprint_mode = SprintMode::parse(input).ok_or_else(err)?;
            continue;
        }
        if out.eq_ignore_ascii_case("InvertY") {
            b.aim.invert_y = flag(input).ok_or_else(err)?;
            continue;
        }
        let keys = input.split(',').map(|k| key(k).ok_or_else(err)).collect::<Result<Vec<_>, _>>()?;
        if out.eq_ignore_ascii_case("Sprint") {
            b.sprint.extend(keys);
        } else if let Some((_, bit)) = BUTTONS.iter().find(|(name, _)| name.eq_ignore_ascii_case(out)) {
            b.buttons.extend(keys.into_iter().map(|k| (k, *bit)));
        } else {
            let index = AXES.iter().position(|s| s.eq_ignore_ascii_case(out)).ok_or_else(err)?;
            b.axes[index].extend(keys);
        }
    }
    Ok(b)
}

/// The bindings, read once (`LARP_MNK_BINDINGS`); `None`: off.
fn config() -> Option<&'static Bindings> {
    static CONFIG: OnceLock<Option<Bindings>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let file = std::env::var_os("LARP_MNK_BINDINGS")?;
            match std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|s| parse(&s)) {
                Ok(b) => {
                    tracing::info!(
                        file = %std::path::Path::new(&file).display(),
                        buttons = b.buttons.len(),
                        sensitivity = b.sensitivity,
                        sprint = ?b.sprint_mode,
                        "mouse and keyboard: on, as bindings.ini binds them"
                    );
                    Some(b)
                }
                Err(e) => {
                    tracing::warn!(
                        "bindings.ini ({}) not used, it does not read: {e}; controls.ini's keyboard and mouse instead (1:1 look). Set the launcher's Folders > Mouse and keys row to its default or controls.ini",
                        std::path::Path::new(&file).display()
                    );
                    None
                }
            }
        })
        .as_ref()
}

/// The keys `bindings.ini` binds to each pad control, first choice first, for the key-cap prompts
/// (`larp_game::prompts::use_bound_keys`): a prompt then shows the key the player presses (F for
/// Y, Interact), not the stand-in pad's. The sprint keys come first for the left stick (they click
/// it); the wheel has no cap and is passed over there. `None` with mouse and keyboard off.
pub(crate) fn prompt_keys() -> Option<Vec<(larp_core::pad::PadControl, Vec<u8>)>> {
    use larp_core::pad::PadControl as P;
    let b = config()?;
    let button = |name: &str| -> Vec<u8> {
        let bit = BUTTONS.iter().find(|(n, _)| *n == name).map(|(_, bit)| *bit);
        b.buttons.iter().filter(|(_, at)| Some(*at) == bit).map(|(vk, _)| *vk).collect()
    };
    let axis = |name: &str| -> Vec<u8> {
        AXES.iter().position(|n| *n == name).map(|i| b.axes[i].clone()).unwrap_or_default()
    };
    let mut left_stick = b.sprint.clone();
    left_stick.extend(button("LS"));
    Some(vec![
        (P::A, button("A")),
        (P::B, button("B")),
        (P::X, button("X")),
        (P::Y, button("Y")),
        (P::LeftShoulder, button("LB")),
        (P::RightShoulder, button("RB")),
        (P::LeftStick, left_stick),
        (P::RightStick, button("RS")),
        (P::Menu, button("Menu")),
        (P::View, button("View")),
        (P::Up, button("DpadUp")),
        (P::Down, button("DpadDown")),
        (P::Left, button("DpadLeft")),
        (P::Right, button("DpadRight")),
        (P::LeftTrigger, axis("LT")),
        (P::RightTrigger, axis("RT")),
        (P::LeftStickUp, axis("MoveUp")),
        (P::LeftStickDown, axis("MoveDown")),
        (P::LeftStickLeft, axis("MoveLeft")),
        (P::LeftStickRight, axis("MoveRight")),
        (P::RightStickUp, axis("LookUp")),
        (P::RightStickDown, axis("LookDown")),
        (P::RightStickLeft, axis("LookLeft")),
        (P::RightStickRight, axis("LookRight")),
    ])
}

pub(crate) fn enabled() -> bool {
    config().is_some()
}

/// The cursor is hidden: mouse and keyboard on, F10 closed, the cursor held
/// at the window's centre for the look.
pub(crate) fn hides_cursor() -> bool {
    enabled() && !MENU_OPEN.load(Relaxed) && (crate::mouselook::captured() || mouse().centered)
}

#[derive(Default)]
struct Mouse {
    window: usize,
    velocity: [f32; 2],
    stick: [f32; 2],
    last: Option<Instant>,
    last_motion: Option<Instant>,
    centered: bool,
}

fn mouse() -> MutexGuard<'static, Mouse> {
    static STATE: OnceLock<Mutex<Mouse>> = OnceLock::new();
    STATE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The cursor's displacement from the client area's centre, and the cursor
/// put back there; `None` without the focus, or with the cursor outside
/// the client area before the look has it.
fn recenter(hwnd: HWND, centered: bool) -> Option<[i32; 2]> {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: plain Win32 queries on a window of this process.
    unsafe {
        if wm::GetClientRect(hwnd, &mut rect) == 0 || rect.right <= 0 || rect.bottom <= 0 {
            return None;
        }
        let mut top_left = POINT { x: 0, y: 0 };
        let mut bottom_right = POINT { x: rect.right, y: rect.bottom };
        if windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut top_left) == 0
            || windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut bottom_right) == 0
            || wm::GetCursorPos(&mut cursor) == 0
            || wm::GetForegroundWindow() != hwnd
        {
            return None;
        }
        // Not pulled from the title bar or outside before the look has it.
        if !centered
            && (cursor.x < top_left.x || cursor.x >= bottom_right.x || cursor.y < top_left.y || cursor.y >= bottom_right.y)
        {
            return None;
        }
        let center = POINT {
            x: top_left.x + (bottom_right.x - top_left.x) / 2,
            y: top_left.y + (bottom_right.y - top_left.y) / 2,
        };
        let delta = [cursor.x - center.x, cursor.y - center.y];
        if delta != [0, 0] && wm::SetCursorPos(center.x, center.y) == 0 {
            return None;
        }
        Some(delta)
    }
}

impl Mouse {
    /// The mouse's state for a poll in window `window`: anew if the window changed or `focus_lost`,
    /// and then `taps` (`LARP_MNK_FOCUS_RESET`) dropped too, before this poll's buttons are read,
    /// so a press at this poll is still a tap. Returns whether it was anew.
    fn sync_window(&mut self, window: usize, focus_lost: bool, taps: Option<&mut Taps>) -> bool {
        if !focus_lost && self.window == window {
            return false;
        }
        *self = Mouse { window, ..Default::default() };
        if let Some(taps) = taps {
            taps.reset();
        }
        true
    }

    fn update_look(&mut self, delta: [i32; 2], now: Instant, elapsed: Duration, sensitivity: f32) {
        if delta != [0, 0] {
            self.last_motion = Some(now);
        }
        if self.last_motion.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(40)) {
            self.velocity = [0.0; 2];
            self.stick = [0.0; 2];
            return;
        }
        let seconds = elapsed.as_secs_f32().max(0.001);
        let weight = 1.0 - (-seconds / 0.020).exp();
        // Velocity filtered before it is limited: clamping bursts first
        // loses motion at low frame rates.
        for (v, d) in self.velocity.iter_mut().zip([delta[0] as f32, -(delta[1] as f32)]) {
            let target = d * sensitivity * 0.008 / seconds;
            *v += weight * (target - *v);
        }
        let length = self.velocity[0].hypot(self.velocity[1]);
        if length <= 0.001 {
            self.stick = [0.0; 2];
        } else {
            // Small movements past the controller's dead zone, direction kept.
            let gain = (0.24 + 0.76 * length.min(1.0)) / length;
            self.stick = self.velocity.map(|v| v * gain);
        }
    }
}

/// The pad mouse and keyboard make now, `keys` the keyboard's held keys as
/// the poll has them; `None` while off. `taps`: the poll's ([`Taps`]), dropped with a focus loss,
/// while the settings menu has the input and away from the window (`LARP_MNK_FOCUS_RESET`).
pub(super) fn sample(keys: &[KeyState], taps: &mut Taps) -> Option<PadState> {
    let b = config()?;
    let mut m = mouse();
    // SAFETY: plain Win32 queries.
    let hwnd = unsafe { wm::GetForegroundWindow() };
    let mut pid = 0;
    unsafe { wm::GetWindowThreadProcessId(hwnd, &mut pid) };
    if MENU_OPEN.load(Relaxed) || hwnd.is_null() || pid != std::process::id() {
        capture(hwnd, false);
        *m = Mouse::default();
        *wheel() = Wheel::default();
        if focus_reset() {
            // A tap from before is not the title's after the menu or another window (VODKA 0.7.1).
            FOCUS_LOST.store(false, Relaxed);
            taps.reset();
        }
        return Some(PadState::default());
    }
    // The focus lost and back between two polls (the same window) counts too (VODKA 0.7.1).
    let reset = focus_reset();
    let focus_lost = reset && FOCUS_LOST.swap(false, Acquire);
    m.sync_window(hwnd as usize, focus_lost, if reset { Some(taps) } else { None });
    // The title's look takes the mouse 1:1 in the world; on its menus the
    // cursor is free, and on the weapon wheel the mouse is the stick.
    // As this poll read them (`mouselook::refresh_ui_state`).
    let native = crate::mouselook::installed() && !crate::mouselook::menu_now();
    capture(hwnd, native);
    let native = native && !crate::mouselook::wheel_now();
    let now = Instant::now();
    let elapsed = m.last.map_or(Duration::from_millis(8), |last| now.duration_since(last));
    if native {
        m.velocity = [0.0; 2];
        m.stick = [0.0; 2];
        m.centered = false;
        m.last = Some(now);
    } else if crate::mouselook::installed() && !crate::mouselook::captured() {
        // A menu: the cursor is the title's and the player's, not the look's.
        *m = Mouse { window: hwnd as usize, ..Default::default() };
    } else if elapsed >= Duration::from_millis(8) {
        let displacement = recenter(hwnd, m.centered);
        let delta = if m.centered { displacement.unwrap_or_default() } else { [0, 0] };
        m.centered = displacement.is_some();
        let sensitivity = stick_rate(b.sensitivity, super::mouse::bindings_sens(0), super::look_scale());
        m.update_look(delta, now, elapsed, sensitivity);
        m.last = Some(now);
    }
    // The mouse buttons held now, a bit per virtual key: the logical buttons, as the window's
    // messages name them, with LARP_MNK_BUTTON_RECONCILE (before, the physical ones).
    let reconcile = button_reconcile();
    // SAFETY: plain Win32 queries.
    let swapped = reconcile && unsafe { wm::GetSystemMetrics(wm::SM_SWAPBUTTON) } != 0;
    // SAFETY: plain Win32 queries.
    let physical = buttons_down(swapped, |vk| unsafe { GetAsyncKeyState(vk.into()) } < 0);
    // On the title's menus and map the mouse is theirs (`menumouse`): its
    // buttons and wheel are not the bindings'. Back in the world, a button
    // still held from a menu's click does nothing until let go.
    let ui = crate::mouselook::ui_mode();
    let was_ui = UI_WAS_ON.swap(ui != UiMode::None, Relaxed);
    if ui != UiMode::None && !was_ui {
        forget_buttons();
        *wheel() = Wheel::default();
    } else if ui == UiMode::None && was_ui {
        SWALLOWED.store(physical, Relaxed);
        forget_buttons();
    }
    let swallowed = SWALLOWED.fetch_and(physical, Relaxed) & physical;
    // The buttons the window's messages hold, the latch reconciled with the mouse (#1125).
    let latched = if reconcile { reconcile_latched(&LATCHED, physical) } else { LATCHED.load(Relaxed) & MOUSE_BITS };
    let ui_pad = super::menumouse::pad(ui, physical);
    static START: OnceLock<Instant> = OnceLock::new();
    let ms = now.duration_since(*START.get_or_init(|| now)).as_millis() as u64;
    let wheel_key = wheel().poll(ms);
    let held = |vk: u8| match vk {
        _ if ui != UiMode::None && (is_mouse_button(vk) || vk == WHEEL_UP || vk == WHEEL_DOWN) => false,
        WHEEL_UP | WHEEL_DOWN => wheel_key == Some(vk),
        _ if is_mouse_button(vk) => swallowed & (1 << vk) == 0 && (latched | physical) & (1 << vk) != 0,
        _ => key_held(keys, vk),
    };
    let axes = b.axes.each_ref().map(|keys| u8::from(keys.iter().copied().any(held)) as f32);
    // The look's situation for its sensitivity rows: aiming while the left trigger's keys are held.
    super::mouse::note_bindings_situation(axes[0] != 0.0);
    let moving = axes[2..6].iter().any(|a| *a != 0.0);
    let sprint_wanted = ui == UiMode::None && moving && b.sprint.iter().copied().any(held);
    let sprint_buttons = lock_sprint().step(sprint_wanted, now, b.sprint_mode);
    // The keys' sticks within the circle: a diagonal no stronger than a straight push (`binds::within_circle`).
    let left = super::binds::within_circle([axes[3] - axes[2], axes[5] - axes[4]]);
    let look = super::binds::within_circle([axes[7] - axes[6], axes[9] - axes[8]]);
    Some(PadState {
        buttons: b.buttons.iter().filter(|(vk, _)| held(*vk)).fold(ui_pad.buttons, |v, (_, bit)| v | bit)
            | sprint_buttons,
        left_trigger: axes[0].max(ui_pad.left_trigger),
        right_trigger: axes[1].max(ui_pad.right_trigger),
        left_x: left[0],
        left_y: left[1],
        // The look keys over the mouse while one is held.
        right_x: if look[0] != 0.0 { look[0] } else { m.stick[0] },
        right_y: if look[1] != 0.0 { look[1] } else { m.stick[1] },
    })
}


/// The look's capture (`crate::mouselook::set_captured`, each poll), a line when it changes.
fn capture(hwnd: HWND, on: bool) {
    if crate::mouselook::captured() != on {
        tracing::info!("input: mouse {} (bindings.ini)", if on { "captured" } else { "let go" });
    }
    crate::mouselook::set_captured(hwnd, on);
}

/// Whether `vk` is held in `keys`. The poll reports Shift, Ctrl and Alt by
/// side only (`0xA0`..=`0xA5`, as devices do), so their generic keys
/// (`0x10`..=`0x12`, the names Shift, Ctrl and Alt) are either side's.
fn key_held(keys: &[KeyState], vk: u8) -> bool {
    let sides = match vk {
        0x10 => [0xA0, 0xA1],
        0x11 => [0xA2, 0xA3],
        0x12 => [0xA4, 0xA5],
        _ => [vk, vk],
    };
    keys.iter().any(|k| sides.contains(&k.virtual_key))
}

/// A sprint click starts this long after the player starts moving (the
/// stick already pushed when the game sees it in), and holds this long.
const SPRINT_DELAY: Duration = Duration::from_millis(60);
const SPRINT_CLICK: Duration = Duration::from_millis(120);
/// `tap`: A pressed this long, then let go this long, over and over.
const SPRINT_TAP_ON: Duration = Duration::from_millis(70);
const SPRINT_TAP_OFF: Duration = Duration::from_millis(90);

/// How the pad sprints (`SprintMode` in bindings.ini).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SprintMode {
    /// The left stick clicked once as the player starts moving.
    #[default]
    Click,
    /// The left stick held in while moving.
    HoldLs,
    /// A tapped over and over while moving (GTA V's way).
    TapA,
    /// A held while moving.
    HoldA,
}

impl SprintMode {
    fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "click" => Self::Click,
            "hold" | "holdls" => Self::HoldLs,
            "tap" | "tapa" => Self::TapA,
            "holda" => Self::HoldA,
            _ => return None,
        })
    }
}

/// Sprint as the pad does it, while the player moves with a sprint key held
/// (never standing still, where the stick's click is another action).
#[derive(Default)]
struct Sprint {
    /// Since when sprint has been wanted.
    since: Option<Instant>,
}

impl Sprint {
    /// The pad buttons sprint presses now.
    fn step(&mut self, wanted: bool, now: Instant, mode: SprintMode) -> u32 {
        if !wanted {
            self.since = None;
            return 0;
        }
        let since = *self.since.get_or_insert(now);
        let t = now.duration_since(since);
        match mode {
            SprintMode::Click => {
                if t >= SPRINT_DELAY && t < SPRINT_DELAY + SPRINT_CLICK {
                    LEFT_STICK
                } else {
                    0
                }
            }
            SprintMode::HoldLs => LEFT_STICK,
            SprintMode::HoldA => A,
            SprintMode::TapA => {
                let period = (SPRINT_TAP_ON + SPRINT_TAP_OFF).as_micros();
                if t.as_micros() % period < SPRINT_TAP_ON.as_micros() { A } else { 0 }
            }
        }
    }
}

fn lock_sprint() -> MutexGuard<'static, Sprint> {
    static SPRINT: OnceLock<Mutex<Sprint>> = OnceLock::new();
    SPRINT.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The `hide_cursor` option (F10, World; Skodar's): no cursor over the game's window at all
/// times, in its menus, its map and F10 too.
pub(crate) static HIDE_CURSOR: AtomicBool = AtomicBool::new(false);

/// The mouse was the menus' at the last poll.
static UI_WAS_ON: AtomicBool = AtomicBool::new(false);
/// Mouse buttons held since a menu let the mouse go: ignored until let go.
static SWALLOWED: AtomicU32 = AtomicU32::new(0);

/// The windows' message handler (`larp_gpu::on_window_input`): mouse
/// buttons and the wheel noted, the buttons forgotten with the focus, and
/// the cursor hidden over the client area while the look holds it. Every
/// message but a hidden cursor's goes on to the window as before.
pub(crate) fn window_message(hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) -> Option<isize> {
    // The focus gone, maybe back before the next poll (`sample`, LARP_MNK_FOCUS_RESET).
    if loses_focus(message, wparam) {
        FOCUS_LOST.store(true, Release);
    }
    // `LARP_MOUSE_DIAG`'s probe (its own message), and the packets' times.
    if crate::mousediag::window_message(hwnd, message, lparam) {
        return Some(0);
    }
    // Focus lines, raw input registered again on a focus gain or when it went quiet (`kbmwatch`).
    super::kbmwatch::window_message(hwnd, message, wparam, lparam);
    if message == wm::WM_SETCURSOR && (lparam & 0xFFFF) as u32 == wm::HTCLIENT && HIDE_CURSOR.load(Relaxed) {
        // SAFETY: a plain Win32 call on the window's thread.
        unsafe { wm::SetCursor(std::ptr::null_mut()) };
        return Some(1);
    }
    // A pad in use and the window fullscreen: no cursor (`padcursor`, pad_hides_cursor).
    if let Some(answer) = super::padcursor::window_message(hwnd, message, lparam) {
        return Some(answer);
    }
    // Without bindings.ini: the keyboard and mouse of `LARP_CONTROLS` (`mouse`).
    if !enabled() {
        return super::mouse::handle_window_message(hwnd, message, wparam, lparam).then_some(0);
    }
    crate::mouselook::window_message(hwnd, message, lparam);
    // The title's menus and map: the cursor shows and is theirs.
    let ui = crate::mouselook::ui_mode();
    if ui != UiMode::None {
        match message {
            wm::WM_SETCURSOR if (lparam & 0xFFFF) as u32 == wm::HTCLIENT => {
                // SAFETY: plain Win32 calls on the window's thread; a system cursor.
                unsafe { wm::SetCursor(wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW)) };
                return Some(1);
            }
            wm::WM_KILLFOCUS => forget_buttons(),
            _ => {
                super::menumouse::window_message(ui, hwnd, message, wparam, lparam);
            }
        }
        return None;
    }
    match message {
        wm::WM_MOUSEWHEEL => wheel_scroll(hwnd, i32::from((wparam >> 16) as u16 as i16)),
        wm::WM_KILLFOCUS => forget_buttons(),
        wm::WM_SETCURSOR if (lparam & 0xFFFF) as u32 == wm::HTCLIENT && hides_cursor() => {
            // SAFETY: a plain Win32 call on the window's thread.
            unsafe { wm::SetCursor(std::ptr::null_mut()) };
            return Some(1);
        }
        _ => {
            note_button(message, wparam);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bindings the package ships as `bin\bindings.ini` (the launcher's simple controller layout, 1.3).
    const SHIPPED: &str = include_str!("bindings.txt");

    fn keys_of(b: &Bindings, bit: u32) -> Vec<u8> {
        b.buttons.iter().filter(|(_, at)| *at == bit).map(|(vk, _)| *vk).collect()
    }

    fn axis(b: &Bindings, name: &str) -> Vec<u8> {
        b.axes[AXES.iter().position(|n| *n == name).unwrap()].clone()
    }

    #[test]
    fn the_shipped_bindings_read_whole() {
        let b = parse(SHIPPED).expect("the shipped bindings.ini reads");
        assert!((b.sensitivity - 0.135).abs() < 1e-6, "Sensitivity = 0.135, got {}", b.sensitivity);
        // Every button line, for the game's default control scheme (1.3): A (jump) Space and Enter, B
        // (crouch) Ctrl and Backspace, X (melee, reload) R, RS the middle button (Mouse3), the D-pad the arrows.
        assert_eq!(keys_of(&b, A), [32, 13]);
        assert_eq!(keys_of(&b, B), [17, 8]);
        assert_eq!(keys_of(&b, X), [b'R']);
        assert_eq!(keys_of(&b, Y), [b'F']);
        assert_eq!(keys_of(&b, LEFT_SHOULDER), [9]);
        assert_eq!(keys_of(&b, RIGHT_SHOULDER), [b'Q']);
        assert_eq!(keys_of(&b, LEFT_STICK), [b'H']);
        assert_eq!(keys_of(&b, RIGHT_STICK), [4]);
        assert_eq!(keys_of(&b, MENU), [27]);
        assert_eq!(keys_of(&b, VIEW), [b'V']);
        assert_eq!([keys_of(&b, UP), keys_of(&b, DOWN), keys_of(&b, LEFT), keys_of(&b, RIGHT)], [[38], [40], [37], [39]]);
        assert_eq!(b.buttons.len(), 16);
        // The triggers on the mouse buttons, WASD the left stick, I K J L the right stick; Shift sprints (the
        // left stick clicked as the player starts moving: the default scheme's run).
        assert_eq!(axis(&b, "RT"), [1]);
        assert_eq!(axis(&b, "LT"), [2]);
        assert_eq!([axis(&b, "MoveUp"), axis(&b, "MoveDown"), axis(&b, "MoveLeft"), axis(&b, "MoveRight")].concat(), b"WSAD");
        assert_eq!([axis(&b, "LookUp"), axis(&b, "LookDown"), axis(&b, "LookLeft"), axis(&b, "LookRight")].concat(), b"IKJL");
        assert_eq!(b.sprint, [16]);
        assert_eq!(b.sprint_mode, SprintMode::Click);
        // No NativeAim, AimSensitivity, InvertY or MenuMouse lines: the 1:1 look at its defaults.
        assert!(b.aim.native && b.aim.menus && !b.aim.invert_y);
        assert_eq!(b.aim.sensitivity, None);
    }

    #[test]
    fn the_sensitivity_rows_scale_the_files_look() {
        let d = crate::mouselook::DEFAULT_SENS;
        // At 1.0 (the rows' default) exactly the file's: the shipped file has no AimSensitivity.
        let shipped = parse(SHIPPED).unwrap();
        assert_eq!(look_rate(shipped.aim.sensitivity, 1.0), d);
        assert_eq!(look_rate(Some(0.003), 1.0), 0.003);
        assert_eq!(stick_rate(shipped.sensitivity, 1.0, 1.0), shipped.sensitivity);
        // Else times the look row, and the stick times the situation's row too.
        assert_eq!(look_rate(None, 2.0), 2.0 * d);
        assert_eq!(look_rate(Some(0.003), 0.5), 0.0015);
        assert_eq!(stick_rate(0.135, 2.0, 1.0), 0.27);
        assert_eq!(stick_rate(0.1, 0.5, 2.0), 0.1);
    }

    #[test]
    fn a_line_that_does_not_read_says_so() {
        assert_eq!(parse("A = Shift\nRS = Mouse9\n").err().as_deref(), Some("line 2: RS = Mouse9"));
        assert_eq!(parse("Jump = Space").err().as_deref(), Some("line 1: Jump = Space"));
    }

    #[test]
    fn a_release_the_window_missed_holds_the_button_one_poll_only() {
        // After VODKA 0.7.1's missed_mouse_up_keeps_only_unread_taps (Kal0s-design #1125).
        let (left, right) = (1u32 << 1, 1u32 << 2);
        let latch = AtomicU32::new(0);
        // Right pressed inside the window, let go outside it: no WM_RBUTTONUP.
        latch.fetch_or(right, Relaxed);
        // The poll that missed the press still sees it once, then the latch follows the mouse.
        assert_eq!(reconcile_latched(&latch, 0), right);
        assert_eq!(reconcile_latched(&latch, 0), 0);
        // A button held is kept while the mouse holds it, whatever else lets go.
        latch.fetch_or(left | right, Relaxed);
        assert_eq!(reconcile_latched(&latch, left), left | right);
        assert_eq!(reconcile_latched(&latch, left), left);
        assert_eq!(latch.load(Relaxed), left);
        // Bits past the mouse's are left as they are.
        latch.fetch_or(1 << 9, Relaxed);
        assert_eq!(reconcile_latched(&latch, 0), left);
        assert_eq!(latch.load(Relaxed), 1 << 9);
    }

    #[test]
    fn swapped_buttons_are_read_as_the_window_names_them() {
        let (left, right, middle) = (1u32 << 1, 1u32 << 2, 1u32 << 4);
        // The physical left button (VK_LBUTTON) held, and the middle.
        let physical = |vk: u8| vk == 1 || vk == 4;
        assert_eq!(buttons_down(false, physical), left | middle);
        // Left-handed (SM_SWAPBUTTON): the physical left is the messages' right button.
        assert_eq!(buttons_down(true, physical), right | middle);
        // A left-handed player's held right click (WM_RBUTTONDOWN, the physical left) is not let go
        // by the reconcile, and a stale left (the physical right, up) is.
        let latch = AtomicU32::new(right | left);
        let held = buttons_down(true, physical);
        assert_eq!(reconcile_latched(&latch, held), right | left);
        assert_eq!(reconcile_latched(&latch, held), right);
        assert_eq!(super::super::mouse::physical_button_vk(5, true), 5);
    }

    #[test]
    fn a_focus_lost_and_back_between_polls_drops_the_mouse_and_the_unread_taps() {
        use super::super::A;
        let rest = PadState::default();
        let click = PadState { buttons: A, ..rest };
        assert!(loses_focus(wm::WM_KILLFOCUS, 0));
        assert!(loses_focus(wm::WM_ACTIVATE, wm::WA_INACTIVE as usize));
        assert!(!loses_focus(wm::WM_ACTIVATE, wm::WA_ACTIVE as usize));
        assert!(!loses_focus(wm::WM_SETFOCUS, 0));

        let mut m = Mouse { window: 7, stick: [0.5, 0.0], centered: true, ..Default::default() };
        let mut taps = Taps::default();
        // The same window, the focus kept: nothing changes, an unread click stays.
        taps.poll(click, true, 1_000);
        assert!(!m.sync_window(7, false, Some(&mut taps)));
        assert_eq!(m.stick, [0.5, 0.0]);
        assert_eq!(taps.poll(rest, true, 9_000), click);
        // The focus lost and back to the same window between polls: both dropped.
        assert!(m.sync_window(7, true, Some(&mut taps)));
        assert_eq!((m.window, m.stick, m.centered), (7, [0.0; 2], false));
        assert_eq!(taps.poll(rest, true, 17_000), rest);
        // Another window: the same.
        taps.poll(click, true, 25_000);
        assert!(m.sync_window(8, false, Some(&mut taps)));
        assert_eq!(taps.poll(rest, true, 33_000), rest);
        // LARP_MNK_FOCUS_RESET=0: the mouse anew for another window as before, the taps kept.
        taps.poll(click, true, 41_000);
        assert!(m.sync_window(9, false, None));
        assert_eq!(taps.poll(rest, true, 49_000), click);
    }
}

//! Full Mouse & Keyboard support (`LARP_CONTROLS=auto|mnk|pad`), ported
//! from gamingwithhomie/larp (`6ad6d8778`, GPL-3.0-or-later). The keyboard
//! stand-in for a pad when `bindings.ini` (`mnk`, `LARP_MNK_BINDINGS`) is
//! not set; with it set, `mnk` has the keyboard and mouse and this is off.
//!
//! - Raw Input (`WM_INPUT`) mouse look: 1:1 through the title's look camera
//!   (`crate::mouselook`, `mouse_mode = direct`, the default) where the title runs it, else
//!   (menus, the weapon wheel, Alt held, `mouse_mode = stick`) the right analog stick; on the
//!   world map the mouse is let go and is the map's (`map_mouse`, `LARP_MAP_MOUSE`: `menumouse`)
//! - Keys, mouse buttons and wheel notches press the pad as `controls.ini` binds them
//!   (`binds.rs`: two keys an action, tap / long / held / toggle); the defaults are
//!   the owner's keymap: LMB = RT (shoot), RMB = LT (aim), MMB = R3 (look behind),
//!   Mouse4 = LB, Mouse5 = RB, the wheel D-pad Up/Down. Mouse buttons bindable after
//!   gamingwithhomie/larp d2a79dd64, `focus` (LS+RS) after c5b085494 by greedtv92
//! - `controls.ini`: `LARP_CONTROLS_INI`, else the folder above `larp.exe`'s, else
//!   `larp.exe`'s own; `sensitivity`, `invert_y`, `wheel_invert` beside the bindings
//! - Cursor captured on a click in the window (in `mnk` mode, or `auto` before a
//!   pad has pressed anything); let go on focus loss, `F10`, `F2`, `Alt+Tab`, or once a
//!   pad presses something (the keyboard and mouse no longer press the pad then)

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use super::binds::{self, Binds};
use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ControlsMode {
    Auto,
    Mnk,
    Pad,
}

pub(super) fn controls_mode() -> ControlsMode {
    static MODE: OnceLock<ControlsMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let v = std::env::var("LARP_CONTROLS")
            .or_else(|_| std::env::var("DARNER_CONTROLS"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        match v.as_str() {
            "mnk" | "kbm" | "kb" | "mouse" | "keyboard" => ControlsMode::Mnk,
            "pad" | "controller" | "gamepad" => ControlsMode::Pad,
            _ => ControlsMode::Auto,
        }
    })
}

fn mnk_enabled() -> bool {
    controls_mode() != ControlsMode::Pad
}

static RAW_DX: AtomicI32 = AtomicI32::new(0);
static RAW_DY: AtomicI32 = AtomicI32::new(0);
static WHEEL_ACCUM: AtomicI32 = AtomicI32::new(0);
static MOUSE_BUTTONS: AtomicU32 = AtomicU32::new(0);
static CAPTURED: AtomicBool = AtomicBool::new(false);
/// The window raw input was last registered for.
static RAW_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// The window in front raw input was last asked for (kept when [`RAW_WINDOW`] is forgotten): the
/// raw input thread's motion keeps the cursor clipped to it ([`thread_motion`]).
static FRONT_WINDOW: AtomicUsize = AtomicUsize::new(0);
/// The mouse look's sensitivities as controls.ini gives them (`f32` bits): [look] the base
/// (`sensitivity`, `LARP_MOUSE_SENS` over it), then the multipliers over it for aiming, vehicles
/// (bicycles too) and aircraft (`aim_sensitivity`, `vehicle_sensitivity`, `aircraft_sensitivity`).
static INI_SENS: [AtomicU32; 4] = [const { AtomicU32::new(0x3f80_0000) }; 4];
/// The same from the settings file (the F10 menu's and the launcher's rows), which win; NaN: none.
static SET_SENS: [AtomicU32; 4] = [const { AtomicU32::new(f32::NAN.to_bits()) }; 4];
/// Which of them the situation of the last poll takes ([`sens_kind`]).
static LOOK_KIND: AtomicUsize = AtomicUsize::new(0);
static INVERT_Y: AtomicBool = AtomicBool::new(false);
static WHEEL_INVERT: AtomicBool = AtomicBool::new(false);

const MB_LEFT: u32 = 1 << 0;
const MB_RIGHT: u32 = 1 << 1;
const MB_MIDDLE: u32 = 1 << 2;
const MB_X1: u32 = 1 << 3;
const MB_X2: u32 = 1 << 4;

/// When each mouse button (the `MB_` bits in order) last went down by its
/// window message (µs, `super::now`).
static BUTTON_DOWN_AT: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
/// A button held by its window message longer than this is checked against
/// the mouse itself ([`release_buttons_let_go`]).
const BUTTON_STUCK_US: u64 = 150_000;

/// Notes `bit` down from its window message.
fn button_down(bit: u32) {
    if bit == 0 {
        return;
    }
    BUTTON_DOWN_AT[bit.trailing_zeros() as usize].store(super::now(), Ordering::Relaxed);
    MOUSE_BUTTONS.fetch_or(bit, Ordering::Relaxed);
}

/// The buttons of `held` to let go at `now` (µs): those down by their window
/// message (`down_at`, per `MB_` bit in order) longer than [`BUTTON_STUCK_US`]
/// that the mouse itself has up (`physically_down`).
fn buttons_let_go(held: u32, now: u64, down_at: &[u64; 5], physically_down: impl Fn(u32) -> bool) -> u32 {
    [MB_LEFT, MB_RIGHT, MB_MIDDLE, MB_X1, MB_X2]
        .into_iter()
        .filter(|&bit| {
            held & bit != 0 && now.saturating_sub(down_at[bit.trailing_zeros() as usize]) > BUTTON_STUCK_US && !physically_down(bit)
        })
        .fold(0, |out, bit| out | bit)
}

/// The virtual key `GetAsyncKeyState` answers for mouse button `vk` as the window's messages name
/// it (1 left, 2 right, 4 middle, 5 and 6 the side buttons): it reads the physical buttons, and
/// with `swapped` (`SM_SWAPBUTTON`) the messages' left is the physical right and their right the
/// left (larpcity #1889; `mnk::buttons_down` too).
pub(super) fn physical_button_vk(vk: u8, swapped: bool) -> u8 {
    match vk {
        1 if swapped => 2,
        2 if swapped => 1,
        _ => vk,
    }
}

/// Lets go of the buttons held by their window messages that the mouse itself
/// has up (larpcity/larp #1889 by Anon0ne). A button's up message goes to the
/// window under the cursor: when it came while the cursor was outside the
/// title's window (focus taken for a moment, the clip lost), the title's window
/// never saw it and a left or right click stuck on until pressed again. Only
/// after [`BUTTON_STUCK_US`], so a click whose up message has not come yet
/// still reaches the title.
fn release_buttons_let_go() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    let held = MOUSE_BUTTONS.load(Ordering::Relaxed);
    if held == 0 {
        return;
    }
    let down_at = std::array::from_fn(|i| BUTTON_DOWN_AT[i].load(Ordering::Relaxed));
    // `GetAsyncKeyState` reads the physical buttons; the window messages are
    // the logical ones, left and right swapped by that setting.
    // SAFETY: a plain query.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let vk = |bit: u32| -> i32 {
        let logical = match bit {
            MB_LEFT => 0x01,
            MB_RIGHT => 0x02,
            MB_MIDDLE => 0x04,
            MB_X1 => 0x05,
            _ => 0x06,
        };
        physical_button_vk(logical, swapped).into()
    };
    // SAFETY: a plain query of a virtual key's state.
    let gone = buttons_let_go(held, super::now(), &down_at, |bit| unsafe { GetAsyncKeyState(vk(bit)) } < 0);
    if gone != 0 {
        MOUSE_BUTTONS.fetch_and(!gone, Ordering::Relaxed);
    }
}

/// Sensitivity `i` (0 look, 1 aim, 2 vehicle, 3 aircraft): the settings file's, else controls.ini's.
fn sens(i: usize) -> f32 {
    let _ = load_config();
    let set = f32::from_bits(SET_SENS[i].load(Ordering::Relaxed));
    if set.is_finite() { set } else { f32::from_bits(INI_SENS[i].load(Ordering::Relaxed)) }
}

/// The sensitivity a situation's mouse look takes over the base: 1 aiming, 2 a vehicle or
/// bicycle, 3 an aircraft, else 0 (the base alone).
fn sens_kind(ctx: binds::Ctx) -> usize {
    use binds::Ctx;
    match ctx {
        Ctx::Aim => 1,
        Ctx::Vehicle | Ctx::Bicycle => 2,
        Ctx::Aircraft => 3,
        _ => 0,
    }
}

/// The multiplier of the situation's own sensitivity (`crate::mouselook` turns the look by it):
/// 1 on foot. With `bindings.ini` (`mnk`) the settings file's rows alone, 1 where left at
/// default: the file's own look is the reference, controls.ini's multipliers are not read.
pub(crate) fn look_scale() -> f32 {
    scale_for(LOOK_KIND.load(Ordering::Relaxed), super::mnk::enabled())
}

/// [`look_scale`] for situation `kind` ([`sens_kind`]), `bindings`: bindings.ini in charge.
fn scale_for(kind: usize, bindings: bool) -> f32 {
    match kind {
        0 => 1.0,
        k if bindings => bindings_sens(k),
        k => sens(k),
    }
}

/// Sensitivity `i` (0 look, 1 aim, 2 vehicle, 3 aircraft) for `bindings.ini`: the settings
/// file's (the launcher's and F10's rows), else 1 (the file's own; not controls.ini's).
pub(super) fn bindings_sens(i: usize) -> f32 {
    let set = f32::from_bits(SET_SENS[i].load(Ordering::Relaxed));
    if set.is_finite() { set } else { 1.0 }
}

/// The situation of `bindings.ini`'s look at a poll (`mnk::sample`), for [`look_scale`]:
/// aiming on foot while the left trigger's keys are held.
pub(super) fn note_bindings_situation(aiming: bool) {
    LOOK_KIND.store(bindings_kind(situation(), aiming), Ordering::Relaxed);
}

fn bindings_kind(ctx: binds::Ctx, aiming: bool) -> usize {
    if ctx == binds::Ctx::Foot && aiming { 1 } else { sens_kind(ctx) }
}

/// A mouse look sensitivity from the settings file (the F10 menu's look, aim, vehicle and
/// aircraft rows, at once): `None` gives controls.ini's back (bindings.ini's own with it).
/// The look's base goes to the title's look hook: controls.ini's keyboard and mouse's, or
/// `bindings.ini`'s (its AimSensitivity times the row).
pub(crate) fn set_mouse_sens(kind: larp_game::settings::MouseSens, value: Option<f32>) {
    use larp_game::settings::MouseSens;
    let i = match kind {
        MouseSens::Look => 0,
        MouseSens::Aim => 1,
        MouseSens::Vehicle => 2,
        MouseSens::Aircraft => 3,
    };
    let v = value.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(f32::NAN);
    SET_SENS[i].store(v.to_bits(), Ordering::Relaxed);
    if i == 0 && super::mnk::enabled() {
        crate::mouselook::set_sensitivity(super::mnk::look_sensitivity());
    } else if i == 0 && mnk_enabled() {
        crate::mouselook::set_sensitivity(crate::mouselook::DEFAULT_SENS * sens(0));
    }
}

/// The native keyboard and mouse's bindings file made from controls.ini ([`native_bindings_text`]).
static NATIVE_TEXT: OnceLock<String> = OnceLock::new();

/// The native keyboard and mouse's bindings made from controls.ini (`crate::native::bindings_path`);
/// `None` unless native input is on without `LARP_NATIVE_BINDINGS`.
pub(crate) fn native_bindings_text() -> Option<String> {
    let _ = load_config();
    NATIVE_TEXT.get().cloned()
}

/// `controls.ini`'s `key = value` lines, read once with the bindings.
static INI: OnceLock<HashMap<String, String>> = OnceLock::new();

/// A setting: `controls.ini`'s `name`, else the variable `var`.
pub(crate) fn setting(name: &str, var: &str) -> Option<String> {
    let _ = load_config();
    INI.get().and_then(|ini| ini.get(name).cloned()).or_else(|| std::env::var(var).ok())
}

/// `mouse_mode` (`LARP_MOUSE_MODE`): `stick` (or `pad`, `emulated`) makes the mouse the right
/// stick as before; anything else, unset too, is `direct` (the title's look turned 1:1).
fn direct_mode(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "stick" | "pad" | "emulated"))
}

/// The title's look hook's settings (`crate::mouselook`) for the keyboard and mouse of
/// `controls.ini`: radians per count `sensitivity` times the hook's default, `invert_y`; the
/// title's menus keep the stick. `None` (the mouse stays the right stick): pads only,
/// `bindings.ini` in charge (`mnk`), or `mouse_mode = stick`.
pub(crate) fn direct_aim() -> Option<super::mnk::AimSettings> {
    // A bindings.ini that does not read (a leftover path, a controls.ini) leaves this on (#231).
    if !mnk_enabled() || super::mnk::enabled() {
        return None;
    }
    if !direct_mode(setting("mouse_mode", "LARP_MOUSE_MODE").as_deref()) {
        tracing::info!("mouse aiming: through the right stick (mouse_mode = stick)");
        return None;
    }
    let map = map_mouse_on();
    if map {
        // The map's middle click as [menu]'s Mouse3 (the keymap's rs_click: the 2D view), not X.
        super::menumouse::set_middle_click(RIGHT_STICK);
    } else {
        tracing::info!("map mouse: off (map_mouse = 0 / LARP_MAP_MOUSE=0): the map takes the keys and the stick");
    }
    Some(super::mnk::AimSettings {
        native: true,
        sensitivity: Some(crate::mouselook::DEFAULT_SENS * sens(0)),
        invert_y: INVERT_Y.load(Ordering::Relaxed),
        menus: false,
        map,
    })
}

/// `map_mouse` (`LARP_MAP_MOUSE` over controls.ini's line): the world map takes the mouse, as
/// larpcity's (`crate::mouselook`'s map hooks, `menumouse`'s map share): the cursor shows, a left
/// or middle drag pans the map, the wheel zooms about the cursor, a click presses A (left), R3
/// (middle: [menu]'s Mouse3) or B (right). On unless `0` / `off`; the other menus keep the
/// pad's way either way.
fn map_mouse_on() -> bool {
    let env = std::env::var("LARP_MAP_MOUSE").ok();
    let ini = || INI.get().and_then(|ini| ini.get("map_mouse").cloned());
    map_mouse_wanted(env.or_else(ini).as_deref())
}

/// [`map_mouse_on`]'s rule: on unless `0`, `off`, `false` or `no`.
fn map_mouse_wanted(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// The mouse was let go for the world map (`map_mouse`) and not taken back yet.
static MAP_RELEASED: AtomicBool = AtomicBool::new(false);

/// The world map has the mouse now: its hooks are in (`map_mouse`) and it is open.
fn map_has_mouse() -> bool {
    crate::mouselook::ui_mode() == super::menumouse::UiMode::Map
}

/// Whether the keys still make the pad while the mouse is let go for the map
/// (`LARP_KBM_STAYS=0` reads the keys only while captured).
pub(super) fn map_released() -> bool {
    MAP_RELEASED.load(Ordering::Relaxed)
}

/// What the open world map does with a window message (larpcity's `map_route`): `Some(taken)`
/// for the map's (the cursor over the client area, the mouse's moves, buttons and wheel, given to
/// `menumouse`; the title still gets them), `None` for the play handling (keys, focus, raw input).
fn map_message(hwnd: *mut c_void, message: u32, wparam: usize, lparam: isize) -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    match message {
        wm::WM_SETCURSOR if (lparam & 0xFFFF) as u32 == wm::HTCLIENT => {
            // SAFETY: plain Win32 calls on the window's thread; a system cursor.
            unsafe { wm::SetCursor(wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW)) };
            Some(true)
        }
        wm::WM_MOUSEMOVE
        | wm::WM_LBUTTONDOWN
        | wm::WM_LBUTTONUP
        | wm::WM_RBUTTONDOWN
        | wm::WM_RBUTTONUP
        | wm::WM_MBUTTONDOWN
        | wm::WM_MBUTTONUP
        | wm::WM_XBUTTONDOWN
        | wm::WM_XBUTTONUP
        | wm::WM_MOUSEWHEEL => {
            super::menumouse::window_message(super::menumouse::UiMode::Map, hwnd, message, wparam, lparam);
            Some(false)
        }
        _ => None,
    }
}

/// The map's share of a poll (`menumouse::pad`), nothing where the map's mouse is off.
fn map_pad() -> PadState {
    // Here (controls.ini) the menus' mouse is never on: only the map's (`direct_aim`'s `map`).
    if !crate::mouselook::menus_on() {
        return PadState::default();
    }
    let ui = if map_has_mouse() { super::menumouse::UiMode::Map } else { super::menumouse::UiMode::None };
    super::menumouse::pad(ui, if ui == super::menumouse::UiMode::None { 0 } else { physical_buttons() })
}

/// The physical mouse buttons held now, a bit per virtual key (1, 2, 4, 5, 6), as `menumouse` takes them.
fn physical_buttons() -> u32 {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // SAFETY: plain queries.
    [1u8, 2, 4, 5, 6].into_iter().filter(|vk| unsafe { GetAsyncKeyState((*vk).into()) } < 0).fold(0u32, |v, vk| v | 1 << vk)
}

/// controls.ini's bindings as the stand-in pad runs them (`run`: with the native keyboard and
/// mouse, less what its table takes) and as the file has them (`file`: F10's Controls page).
struct Loaded {
    run: Arc<Binds>,
    file: Arc<Binds>,
}

/// The bindings in use, swapped whole by an F10 rebind ([`reload_controls`]); each reader keeps its
/// own copy until the revision moves (`binds::rebind::Live`, after DelusionalWizard/Delusion's
/// `CONFIG_REV`, DelusionFix v1.7.2, `5651802`, GPL-3.0-or-later, itself from gamingwithhomie/larp
/// and Darner, TrustNo1, GPL-3.0).
static CONFIG: binds::rebind::Live<Loaded> = binds::rebind::Live::new();
/// Where controls.ini was read from (or, with none, where a rebind writes it).
static CONTROLS_PATH: OnceLock<PathBuf> = OnceLock::new();
/// The game's control scheme the pad is laid out for, as read at the start.
static SCHEME: OnceLock<binds::Scheme> = OnceLock::new();

fn loaded() -> Arc<Loaded> {
    thread_local! {
        static COPY: std::cell::RefCell<Option<(u64, Arc<Loaded>)>> = const { std::cell::RefCell::new(None) };
    }
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| {
        CONFIG.set(first_config());
    });
    COPY.with(|copy| CONFIG.cached(copy)).expect("the bindings are read once before any reader")
}

/// The stand-in pad's bindings now.
fn load_config() -> Arc<Binds> {
    Arc::clone(&loaded().run)
}

/// controls.ini's bindings as the file has them now (F10's Controls page).
pub(super) fn file_binds() -> Arc<Binds> {
    Arc::clone(&loaded().file)
}

/// The revision of the bindings in use: one more each F10 rebind.
fn config_rev() -> u64 {
    CONFIG.rev()
}

/// Where F10's Controls page writes controls.ini: where it was read from, else the first place
/// the start looks (`LARP_CONTROLS_INI`, else the folder above larp.exe's).
pub(super) fn controls_path() -> PathBuf {
    let _ = loaded();
    CONTROLS_PATH.get().cloned().unwrap_or_else(|| PathBuf::from("controls.ini"))
}

/// The scheme the run lays the pad out for.
pub(super) fn run_scheme() -> binds::Scheme {
    let _ = loaded();
    SCHEME.get().copied().unwrap_or(binds::Scheme::Default)
}

/// The native keyboard and mouse take controls.ini's actions of their table this run (their
/// table made from controls.ini once, at the start).
pub(super) fn native_from_controls() -> bool {
    crate::native::enabled() && std::env::var_os("LARP_NATIVE_BINDINGS").is_none()
}

/// Why the keyboard and mouse do not run from controls.ini in this run; `None` when they do.
pub(super) fn controls_ini_not_in_use() -> Option<&'static str> {
    if !mnk_enabled() {
        Some("Pads only this run (LARP_CONTROLS=pad): controls.ini is written for the next start with the keyboard.")
    } else if super::mnk::enabled() {
        Some("bindings.ini has the keyboard this run (the simple layout): controls.ini is written for when it does not.")
    } else {
        None
    }
}

/// `text`, controls.ini as F10's Controls page has just written it, in use from the next poll:
/// the stand-in pad's bindings and the prompts' key caps swapped whole. The settings read at the
/// start (sensitivity, invert, the scheme) stay. With the native keyboard and mouse the game's
/// table stays as the start made it: its actions take their new keys at the next start, and their
/// keys stay off the stand-in pad as before. The revision now.
pub(super) fn reload_controls(text: &str) -> u64 {
    let _ = loaded();
    let mut file = Binds::from_text(text);
    file.use_scheme(run_scheme());
    let mut run = file.clone();
    if native_from_controls() {
        let _ = run.take_native();
    }
    let keys = (mnk_enabled() && !super::mnk::enabled()).then(|| all_bound_keys(&run));
    let rev = CONFIG.set(Loaded { run: Arc::new(run), file: Arc::new(file) });
    if let Some(keys) = keys
        && larp_game::prompts::replace_bound_keys(keys)
    {
        tracing::info!(rev, "controls.ini: the prompts' key caps follow the new keys from their next load");
    }
    rev
}

fn first_config() -> Loaded {
    {
        let mut text = String::new();
        if let Ok(exe) = std::env::current_exe() {
            // `LARP_CONTROLS_INI` (the path the gamingwithhomie launcher templates set) first.
            let candidates = [
                std::env::var_os("LARP_CONTROLS_INI").map(std::path::PathBuf::from),
                exe.parent()
                    .and_then(|p| p.parent())
                    .map(|r| r.join("controls.ini")),
                exe.parent().map(|p| p.join("controls.ini")),
            ];
            let mut tried: Vec<String> = Vec::new();
            let mut found = false;
            // With no file, a rebind in F10 writes the first place looked.
            if let Some(first) = candidates.iter().flatten().next() {
                let _ = CONTROLS_PATH.set(first.clone());
            }
            for path in candidates.into_iter().flatten() {
                tried.push(path.display().to_string());
                if let Ok(read) = std::fs::read_to_string(&path) {
                    tracing::info!(path = %path.display(), "loaded custom controls.ini");
                    text = read;
                    found = true;
                    let _ = CONTROLS_PATH.set(path);
                    break;
                }
            }
            if !found {
                tracing::warn!(
                    searched = %tried.join("; "),
                    "no controls.ini found (the owner's keymap, the default, in use); put one in larp.exe's folder or the folder above it, or set LARP_CONTROLS_INI to its full path"
                );
            }
        }
        let env = |name: &str| std::env::var(name).or_else(|_| std::env::var(name.replacen("LARP_", "DARNER_", 1)));
        let truthy = |v: &str| v == "1" || v.eq_ignore_ascii_case("true");

        let custom = binds::parse_ini(&text);
        // The launcher's mouse rows (the environment) over controls.ini: the package
        // ships the keymap as controls.ini, with its own sensitivity and invert_y.
        let sens = env("LARP_MOUSE_SENS")
            .ok()
            .or_else(|| custom.get("sensitivity").cloned())
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.05)
            .unwrap_or(1.0);
        let invert_y = env("LARP_MOUSE_INVERT_Y").map_or_else(
            |_| custom.get("invert_y").is_some_and(|v| truthy(v.trim())),
            |v| v.trim() == "1",
        );
        let wheel_inv = custom.get("wheel_invert").map_or_else(
            || env("LARP_WHEEL_SCROLL_INVERT").is_ok_and(|v| v.trim() == "1"),
            |v| truthy(v),
        );
        INI_SENS[0].store(sens.to_bits(), Ordering::Relaxed);
        for (i, name) in [(1, "aim_sensitivity"), (2, "vehicle_sensitivity"), (3, "aircraft_sensitivity")] {
            let v = custom.get(name).and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite() && (0.05..=10.0).contains(v));
            INI_SENS[i].store(v.unwrap_or(1.0).to_bits(), Ordering::Relaxed);
        }
        INVERT_Y.store(invert_y, Ordering::Relaxed);
        WHEEL_INVERT.store(wheel_inv, Ordering::Relaxed);
        let mut binds = Binds::from_text(&text);
        // The game's control scheme the pad is laid out for: its default, or Classic as up to 1.2.4.2
        // (the variable over controls.ini, as the rows above).
        let scheme = binds::scheme(env("LARP_CONTROL_SCHEME").ok().or_else(|| custom.get("control_scheme").cloned()).as_deref());
        binds.use_scheme(scheme);
        let _ = SCHEME.set(scheme);
        tracing::info!(
            "controls.ini: the pad is laid out for the game's {} control scheme (Settings > Controls > Control scheme; control_scheme = default or classic)",
            if scheme == binds::Scheme::Classic { "Classic" } else { "default" }
        );
        // 1.3 RC4: melee is X everywhere and the bindings are as the files say; an old file's line is said once.
        if custom.contains_key("melee_on_mouse1") {
            tracing::info!("controls.ini: melee_on_mouse1 is no longer used (1.3 RC4); the bindings are as the file says");
        }
        let file = binds.clone();
        // Native keyboard and mouse with no bindings file of the user's: one made from these
        // bindings, which then leave the stand-in pad.
        if native_from_controls() {
            let _ = NATIVE_TEXT.set(binds.take_native());
        }
        let _ = INI.set(custom);
        Loaded { run: Arc::new(binds), file: Arc::new(file) }
    }
}

/// The situations in `binds::Ctx`'s order: a key-cap list each ([`bound_keys`]).
const CONTEXTS: [binds::Ctx; 13] = {
    use binds::Ctx::*;
    [General, Foot, Aim, Vehicle, Phone, TabMenu, Aircraft, Bicycle, Swim, Parachute, Minigame, Menu, Unknown]
};

/// The keys and mouse buttons `controls.ini` (or the defaults) bind to each pad
/// control in each situation (`binds::Ctx as usize`), first choice first: what the
/// key-cap prompts show (`larp_game::prompts::use_bound_keys`, after gamingwithhomie/larp's
/// `bound_keys`); the poll tells the prompts the situation (`set_key_context`), unknown
/// until it does. The right stick's directions are the mouse and are left out, so their
/// prompts keep the stick's picture.
pub(super) fn bound_keys() -> Vec<Vec<(larp_core::pad::PadControl, Vec<u8>)>> {
    let b = load_config();
    larp_game::prompts::set_key_context(binds::Ctx::Unknown as usize);
    all_bound_keys(&b)
}

/// [`bound_keys`] of `b`, every situation's.
fn all_bound_keys(b: &Binds) -> Vec<Vec<(larp_core::pad::PadControl, Vec<u8>)>> {
    CONTEXTS.iter().map(|&ctx| bound_keys_of(b, ctx)).collect()
}

fn bound_keys_of(b: &Binds, ctx: binds::Ctx) -> Vec<(larp_core::pad::PadControl, Vec<u8>)> {
    use binds::{Dir, Out};
    use larp_core::pad::PadControl as C;
    let buttons = [
        (C::Menu, MENU),
        (C::View, VIEW),
        (C::A, A),
        (C::B, B),
        (C::X, X),
        (C::Y, Y),
        (C::Up, UP),
        (C::Down, DOWN),
        (C::Left, LEFT),
        (C::Right, RIGHT),
        (C::LeftShoulder, LEFT_SHOULDER),
        (C::RightShoulder, RIGHT_SHOULDER),
        (C::LeftStick, LEFT_STICK),
        (C::RightStick, RIGHT_STICK),
    ];
    let keys = |out| b.keys_in(ctx, out);
    let mut all: Vec<_> = buttons.iter().map(|&(c, bit)| (c, keys(Out::Buttons(bit)))).collect();
    all.extend([
        (C::LeftTrigger, keys(Out::LeftTrigger)),
        (C::RightTrigger, keys(Out::RightTrigger)),
        (C::LeftStickUp, keys(Out::LeftStick(Dir::Up))),
        (C::LeftStickDown, keys(Out::LeftStick(Dir::Down))),
        (C::LeftStickLeft, keys(Out::LeftStick(Dir::Left))),
        (C::LeftStickRight, keys(Out::LeftStick(Dir::Right))),
    ]);
    all
}

/// The mouse is the right stick in the situation of the last poll ([mouse]'s
/// `point` or `hold`, the weapon wheel's and minigames' by default).
static MOUSE_IS_STICK: AtomicBool = AtomicBool::new(false);

/// A puzzle drag key was held at the last poll (`left_stick_drag`, `right_stick_drag`): the mouse
/// places that stick, not the camera ([`super::stickdrag`]).
static DRAGGING: AtomicBool = AtomicBool::new(false);
static DRAG: std::sync::Mutex<super::stickdrag::Drag> = std::sync::Mutex::new(super::stickdrag::Drag::new());

/// `stick_drag_range` (controls.ini, else `LARP_STICK_DRAG_RANGE`): mouse counts to a full stick.
fn drag_range() -> f32 {
    static RANGE: OnceLock<f32> = OnceLock::new();
    *RANGE.get_or_init(|| super::stickdrag::range(setting("stick_drag_range", "LARP_STICK_DRAG_RANGE").as_deref()))
}

/// The situation the title is in, as far as it can be read (`binds::Ctx`): its menus,
/// pause and map; the weapon wheel; driving, flying or cycling (`crate::vehicle::seat_kind`);
/// else on foot. Not told apart (no signal for them in our code or the forks'): the phone,
/// swimming and a parachute (on foot). Without the look hook (another build,
/// `mouse_mode = stick`): unknown, on foot with the menus' keys.
fn world_context() -> binds::Ctx {
    use binds::Ctx;
    static SAID: std::sync::Once = std::sync::Once::new();
    if !crate::mouselook::installed() {
        SAID.call_once(|| {
            tracing::info!("controls.ini: the game's situation is not read here (no look hook): [foot], [general] and [menu] keys everywhere")
        });
        return Ctx::Unknown;
    }
    SAID.call_once(|| {
        tracing::info!(
            "controls.ini: situations read: menus and map, weapon wheel, driving, flying, cycling, on foot, aiming (RMB); not told apart: phone, swimming and parachute ([foot]); [minigame] by its mini_game key. The keys press a pad laid out for the game's default control scheme (larp cannot read or set the game's scheme): leave Settings > Controls > Control scheme at its default, or set control_scheme = classic in controls.ini for Classic"
        )
    });
    situation()
}

/// [`world_context`] without its lines in the log (`bindings.ini`'s look reads it too).
fn situation() -> binds::Ctx {
    use binds::Ctx;
    if !crate::mouselook::installed() {
        Ctx::Unknown
    } else if crate::mouselook::menu_now() {
        Ctx::Menu
    } else if crate::mouselook::wheel_now() {
        Ctx::TabMenu
    } else {
        // The camera director, read once a poll (`crate::camdirector`; its log). The vehicle's
        // cinematic camera stays [vehicle]: its keys already press that camera's prompts (auto
        // drive, X: refuel, and melee on the default scheme; speed, LT / RT: brake / accelerate).
        let _ = crate::camdirector::active();
        use crate::vehicle::Seat;
        match crate::vehicle::seat_kind() {
            Some(Seat::Aircraft) => Ctx::Aircraft,
            Some(Seat::Bicycle) => Ctx::Bicycle,
            Some(Seat::Vehicle) => Ctx::Vehicle,
            None => Ctx::Foot,
        }
    }
}

/// The mouse button bit of a virtual key, `None` for a keyboard key.
fn mouse_bit(vk: u8) -> Option<u32> {
    match vk {
        0x01 => Some(MB_LEFT),
        0x02 => Some(MB_RIGHT),
        0x04 => Some(MB_MIDDLE),
        0x05 => Some(MB_X1),
        0x06 => Some(MB_X2),
        _ => None,
    }
}

pub(crate) fn mouse_captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
}

/// Raw mouse input for `hwnd`, again each time the focus moves to another
/// of the process's windows (the title's, or the one the picture is shown in).
fn register_raw_mouse(hwnd: *mut c_void) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    // SAFETY: a plain query.
    let foreground = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if foreground != hwnd || RAW_WINDOW.swap(hwnd as usize, Ordering::Relaxed) == hwnd as usize {
        return;
    }
    let _ = load_config();
    FRONT_WINDOW.store(hwnd as usize, Ordering::Relaxed);
    // `LARP_MOUSE_THREAD=1`: the raw input thread has the mouse (registered again there), the window
    // never: one registration a process, the last one taking the mouse from the others (#243).
    if super::rawthread::take_over() {
        return;
    }
    // The mouse (generic desktop page, usage 2), its messages to `hwnd`.
    let rid = RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: 0x02,
        dwFlags: 0,
        hwndTarget: hwnd,
    };
    // SAFETY: one device entry for a window of this process, on its thread.
    if unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        tracing::warn!("mouse: RegisterRawInputDevices failed");
    } else {
        super::kbmwatch::raw_registered();
        tracing::info!("mouse: Raw Input registered for KB+M camera control");
    }
}

/// Raw mouse input is registered again at the next message to a window in front
/// (`kbmwatch`: a focus gain, or raw input gone quiet).
pub(super) fn forget_raw_window() {
    RAW_WINDOW.store(0, Ordering::Relaxed);
}

/// The capture was let go by a focus loss or a pad, not asked away (F10, F2): it is taken back when
/// the mouse moves in the focused window again (`LARP_KBM_STAYS`). Before 1.3 only a left click
/// took it back, and until then the mouse did nothing and the keys pressed a fixed table.
static RESUME: AtomicBool = AtomicBool::new(false);

/// Whether the cursor is in `hwnd`'s client area.
fn cursor_in_client(hwnd: *mut c_void) -> bool {
    let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    // SAFETY: a plain query into a local.
    let got = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) } != 0;
    got && client_clip(hwnd).is_some_and(|r| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom)
}

/// Whether a let-go capture is taken back now: it was let go by a focus loss or a pad
/// (`resume`), the mouse moved in the window (`moved_inside`), which is in front, no pad holds
/// control and F10 is closed.
fn resume_due(resume: bool, moved_inside: bool, front: bool, pad_used: bool, f10: bool) -> bool {
    resume && moved_inside && front && !pad_used && !f10
}

/// Mouse travel that hands control back from a pad: this many counts (either axis, added up) in
/// one burst, gaps under [`HANDBACK_GAP_US`] (a bumped desk stays below).
const HANDBACK_COUNTS: u32 = 300;
const HANDBACK_GAP_US: u64 = 250_000;

/// The mouse's travel towards a hand-back ([`HANDBACK_COUNTS`]).
#[derive(Default)]
struct Handback {
    sum: u32,
    last: u64,
}

impl Handback {
    /// Motion `dx`, `dy` at `now` (µs): true when the burst reaches [`HANDBACK_COUNTS`].
    fn push(&mut self, dx: i32, dy: i32, now: u64) -> bool {
        if now.saturating_sub(self.last) > HANDBACK_GAP_US {
            self.sum = 0;
        }
        self.last = now;
        self.sum = self.sum.saturating_add(dx.unsigned_abs() + dy.unsigned_abs());
        if self.sum < HANDBACK_COUNTS {
            return false;
        }
        self.sum = 0;
        true
    }
}

static HANDBACK: std::sync::Mutex<Handback> = std::sync::Mutex::new(Handback { sum: 0, last: 0 });

/// A `WM_INPUT`'s relative mouse motion, `None` for anything else (a tablet's absolute position).
fn raw_motion(lparam: isize) -> Option<(i32, i32)> {
    use windows_sys::Win32::UI::Input::{GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE};
    let mut raw = std::mem::MaybeUninit::<RAWINPUT>::zeroed();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: a buffer of a whole RAWINPUT, its size given.
    let got = unsafe {
        GetRawInputData(lparam as HRAWINPUT, RID_INPUT, raw.as_mut_ptr().cast(), &mut size, size_of::<RAWINPUTHEADER>() as u32)
    };
    if got == u32::MAX {
        return None;
    }
    // SAFETY: zeroed, then filled by the system.
    let raw = unsafe { raw.assume_init() };
    // SAFETY: a mouse's input when its type says so.
    (raw.header.dwType == RIM_TYPEMOUSE && unsafe { raw.data.mouse.usFlags } & 1 == 0)
        .then_some(unsafe { (raw.data.mouse.lLastX, raw.data.mouse.lLastY) })
}

/// The window's client area on screen, where a captured cursor is kept;
/// `None` for an empty one (a minimized window).
fn client_clip(hwnd: *mut c_void) -> Option<windows_sys::Win32::Foundation::RECT> {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
    let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: plain Win32 calls on the title's window, with locals.
    unsafe {
        if GetClientRect(hwnd, &mut rc) == 0 || rc.right <= rc.left || rc.bottom <= rc.top {
            return None;
        }
        let mut tl = POINT { x: rc.left, y: rc.top };
        let mut br = POINT { x: rc.right, y: rc.bottom };
        ClientToScreen(hwnd, &mut tl);
        ClientToScreen(hwnd, &mut br);
        Some(RECT { left: tl.x, top: tl.y, right: br.x, bottom: br.y })
    }
}

/// When the captured cursor's clip was last checked (µs, `super::now`).
static CLIP_CHECKED_AT: AtomicU64 = AtomicU64::new(0);
/// How often [`keep_clipped`] checks the clip at most, unless forced.
const CLIP_CHECK_US: u64 = 50_000;

/// Whether a check of the clip is due at `now`, the last at `last` (µs).
fn clip_check_due(now: u64, last: u64, force: bool) -> bool {
    force || now.saturating_sub(last) >= CLIP_CHECK_US
}

/// Puts the captured cursor's clip back if it is not the window's any more
/// (larpcity/larp #1890 by Anon0ne), at most every [`CLIP_CHECK_US`] unless
/// `force`, and only while the window is in front. [`set_capture`] clips the
/// cursor once; Windows drops or replaces a clip whenever another window takes
/// the front even for a moment (a notification, an overlay) or the window
/// moves, resizes or changes display. The hidden cursor then went where the
/// mouse took it and clicks landed on the windows behind the game.
fn keep_clipped(hwnd: *mut c_void, force: bool) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ClipCursor, GetClipCursor, GetForegroundWindow};
    if !CAPTURED.load(Ordering::Relaxed) {
        return;
    }
    let now = super::now();
    if !clip_check_due(now, CLIP_CHECKED_AT.load(Ordering::Relaxed), force) {
        return;
    }
    CLIP_CHECKED_AT.store(now, Ordering::Relaxed);
    // SAFETY: plain calls with local out values.
    unsafe {
        if GetForegroundWindow() != hwnd {
            return;
        }
        let Some(want) = client_clip(hwnd) else { return };
        let mut clip = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let same = GetClipCursor(&mut clip) != 0
            && (clip.left, clip.top, clip.right, clip.bottom) == (want.left, want.top, want.right, want.bottom);
        if !same {
            ClipCursor(&want);
        }
    }
}

fn set_capture(hwnd: *mut c_void, capture: bool, why: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ClipCursor, ShowCursor};
    if capture {
        RESUME.store(false, Ordering::Relaxed);
    }
    if CAPTURED.swap(capture, Ordering::Relaxed) == capture {
        return;
    }
    tracing::info!("input: mouse {} ({why})", if capture { "captured" } else { "let go" });
    // SAFETY: plain Win32 calls on the window's thread, with locals.
    unsafe {
        if capture {
            if let Some(clip) = client_clip(hwnd) {
                ClipCursor(&clip);
            }
            while ShowCursor(0) >= 0 {}
        } else {
            ClipCursor(std::ptr::null());
            crate::mouselook::set_captured(hwnd, false);
            while ShowCursor(1) < 0 {}
            MOUSE_BUTTONS.store(0, Ordering::Relaxed);
            RAW_DX.store(0, Ordering::Relaxed);
            RAW_DY.store(0, Ordering::Relaxed);
        }
    }
}

/// Whether a pad-only window message hides the cursor: `WM_SETCURSOR` over the
/// client area of the window in front.
fn should_hide_pad_cursor(message: u32, lparam: isize, foreground: bool) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    message == wm::WM_SETCURSOR && foreground && (lparam as u16) == wm::HTCLIENT as u16
}

/// A window message (through `mnk::window_message`, only while `bindings.ini`
/// is off): true when it was taken (the click that captures the cursor).
pub(super) fn handle_window_message(
    hwnd: *mut c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    if hwnd.is_null() {
        return false;
    }
    if !mnk_enabled() {
        // Pad only (`LARP_CONTROLS=pad`): no cursor over the game's picture while its window is in front;
        // the title bar's and borders' stay Windows' (larpcity/larp #1538 by vanya890).
        // SAFETY: plain queries and a null cursor, on the window's thread.
        let foreground = unsafe { wm::GetForegroundWindow() } == hwnd;
        if should_hide_pad_cursor(message, lparam, foreground) {
            unsafe { wm::SetCursor(std::ptr::null_mut()) };
            return true;
        }
        return false;
    }
    register_raw_mouse(hwnd);
    // F10's Controls page listening for a key: a mouse button or wheel notch is its, not the game's.
    if binds::rebind::window_message(message, wparam) {
        return true;
    }
    let stays = super::kbmwatch::stays();
    // `LARP_KBM_STAYS=0` as 1.2.4.2: raw input read only while captured, and its motion does not
    // turn the prompts to the keyboard's.
    let read = message == wm::WM_INPUT && (stays || CAPTURED.load(Ordering::Relaxed));
    let motion = if read { raw_motion(lparam) } else { None };
    if stays && let Some((dx, dy)) = motion {
        crate::mouselook::note_motion(dx, dy);
    }
    // A key or a mouse button hands control back to the keyboard and mouse (a pad takes it again
    // with its next press); with `LARP_KBM_STAYS` a burst of mouse travel too.
    let moved_away = stays
        && motion.is_some_and(|(dx, dy)| HANDBACK.lock().unwrap_or_else(|e| e.into_inner()).push(dx, dy, super::now()));
    if (moved_away
        || matches!(
            message,
            wm::WM_KEYDOWN | wm::WM_SYSKEYDOWN | wm::WM_LBUTTONDOWN | wm::WM_RBUTTONDOWN | wm::WM_MBUTTONDOWN | wm::WM_XBUTTONDOWN
        ))
        // An Xbox pad's own key presses (`VK_GAMEPAD_*`) are the pad's, not the keyboard's.
        && !(matches!(message, wm::WM_KEYDOWN | wm::WM_KEYUP) && wparam <= 0xFF && super::pad_key(wparam as u8))
        && super::HOST_PAD_USED.swap(false, Ordering::Relaxed)
    {
        tracing::info!("input: the keyboard and mouse are in use again");
    }
    let pad_used = super::HOST_PAD_USED.load(Ordering::Relaxed);
    // With a pad in the user's hands the mouse presses nothing: the cursor is theirs again.
    if pad_used && CAPTURED.load(Ordering::Relaxed) {
        set_capture(hwnd, false, "a pad is in use");
        RESUME.store(true, Ordering::Relaxed);
    }
    // The world map (`map_mouse`): the mouse is let go there and is the map's; once the map closes
    // the mouse moving in the window takes it back (a click on the map is the map's, never a shot).
    let on_map = map_has_mouse();
    if on_map {
        if CAPTURED.load(Ordering::Relaxed) {
            set_capture(hwnd, false, "the map");
            MAP_RELEASED.store(true, Ordering::Relaxed);
        }
        if let Some(taken) = map_message(hwnd, message, wparam, lparam) {
            return taken;
        }
    } else if MAP_RELEASED.swap(false, Ordering::Relaxed) {
        RESUME.store(true, Ordering::Relaxed);
    }
    // Back from a focus loss or a pad: the mouse moving in the window takes it again (a click is
    // left to the window: it would shoot).
    if stays && !on_map && !CAPTURED.load(Ordering::Relaxed) && matches!(message, wm::WM_INPUT | wm::WM_MOUSEMOVE) {
        // SAFETY: a plain query.
        let front = unsafe { wm::GetForegroundWindow() } == hwnd;
        if resume_due(RESUME.load(Ordering::Relaxed), front && cursor_in_client(hwnd), front, pad_used, super::f10_open()) {
            set_capture(hwnd, true, "the mouse is back in the window");
        }
    }

    let x_bit = || match (wparam >> 16) as u16 {
        1 => MB_X1,
        2 => MB_X2,
        _ => 0,
    };
    match message {
        wm::WM_KILLFOCUS | wm::WM_ACTIVATE if message == wm::WM_KILLFOCUS || (wparam & 0xFFFF) == 0 => {
            if CAPTURED.load(Ordering::Relaxed) {
                RESUME.store(true, Ordering::Relaxed);
            }
            set_capture(hwnd, false, "focus lost");
        }
        wm::WM_LBUTTONDOWN => {
            if !CAPTURED.load(Ordering::Relaxed) && !pad_used {
                set_capture(hwnd, true, "a click in the window");
                return true;
            }
            button_down(MB_LEFT);
        }
        wm::WM_LBUTTONUP => _ = MOUSE_BUTTONS.fetch_and(!MB_LEFT, Ordering::Relaxed),
        wm::WM_RBUTTONDOWN => button_down(MB_RIGHT),
        wm::WM_RBUTTONUP => _ = MOUSE_BUTTONS.fetch_and(!MB_RIGHT, Ordering::Relaxed),
        wm::WM_MBUTTONDOWN => button_down(MB_MIDDLE),
        wm::WM_MBUTTONUP => _ = MOUSE_BUTTONS.fetch_and(!MB_MIDDLE, Ordering::Relaxed),
        wm::WM_XBUTTONDOWN => button_down(x_bit()),
        wm::WM_XBUTTONUP => _ = MOUSE_BUTTONS.fetch_and(!x_bit(), Ordering::Relaxed),
        wm::WM_MOUSEWHEEL if crate::native::enabled() && !CAPTURED.load(Ordering::Relaxed) => {
            crate::native::on_wheel(i32::from((wparam >> 16) as u16 as i16));
        }
        wm::WM_MOUSEWHEEL if CAPTURED.load(Ordering::Relaxed) => {
            let delta = i32::from((wparam >> 16) as u16 as i16);
            if crate::native::enabled() {
                crate::native::on_wheel(delta);
            }
            let signed = if WHEEL_INVERT.load(Ordering::Relaxed) {
                -delta
            } else {
                delta
            };
            WHEEL_ACCUM.fetch_add(signed, Ordering::Relaxed);
        }
        // F10 (larp's settings menu) and F2 give the cursor back; a click takes it again.
        wm::WM_KEYDOWN if wparam == 0x79 || wparam == 0x71 => {
            RESUME.store(false, Ordering::Relaxed);
            set_capture(hwnd, false, if wparam == 0x79 { "F10" } else { "F2" });
        }
        wm::WM_SIZE | wm::WM_MOVE | wm::WM_WINDOWPOSCHANGED | wm::WM_DISPLAYCHANGE => keep_clipped(hwnd, true),
        wm::WM_INPUT if CAPTURED.load(Ordering::Relaxed) => {
            keep_clipped(hwnd, false);
            if let Some((dx, dy)) = motion {
                captured_motion(dx, dy);
            }
        }
        _ => {}
    }
    false
}

/// Captured relative motion (the game window's `WM_INPUT`, or the raw input thread's): native
/// input's share, then the title's look 1:1 where it can take it, else the right stick.
fn captured_motion(dx: i32, dy: i32) {
    if crate::native::enabled() {
        crate::native::on_raw_motion(dx, dy, true);
    }
    // Relative motion only: the title's look takes it 1:1 where it can
    // (Alt held keeps it on the stick, for mini-games that read the stick).
    if alt_held() || MOUSE_IS_STICK.load(Ordering::Relaxed) || DRAGGING.load(Ordering::Relaxed) || !crate::mouselook::feed(dx, dy) {
        RAW_DX.fetch_add(dx, Ordering::Relaxed);
        RAW_DY.fetch_add(dy, Ordering::Relaxed);
    }
}

/// A packet of the raw input thread (`rawthread`, `LARP_MOUSE_THREAD=1`; a window of ours in
/// front): what [`handle_window_message`] does with a `WM_INPUT`'s motion. The prompts' travel and
/// the hand-back from a pad (`LARP_KBM_STAYS`), then while captured the clip kept and
/// [`captured_motion`]. What needs the game window's own thread (the capture taken back, the
/// cursor shown or hidden) stays with its other messages: the capture comes back on a
/// `WM_MOUSEMOVE` in the window, and is let go for a pad at its next message.
pub(super) fn thread_motion(dx: i32, dy: i32) {
    if !mnk_enabled() {
        return;
    }
    let stays = super::kbmwatch::stays();
    let captured = CAPTURED.load(Ordering::Relaxed);
    if !stays && !captured {
        return;
    }
    if stays {
        crate::mouselook::note_motion(dx, dy);
        if HANDBACK.lock().unwrap_or_else(|e| e.into_inner()).push(dx, dy, super::now())
            && super::HOST_PAD_USED.swap(false, Ordering::Relaxed)
        {
            tracing::info!("input: the keyboard and mouse are in use again");
        }
    }
    if captured {
        let hwnd = FRONT_WINDOW.load(Ordering::Relaxed) as *mut c_void;
        if !hwnd.is_null() {
            keep_clipped(hwnd, false);
        }
        captured_motion(dx, dy);
    }
}

/// A notch is `WHEEL_DELTA` (120) of the wheel; a high-resolution wheel sends parts of one.
const WHEEL_NOTCH: i32 = 120;
/// Presses from notches that came together at most: a free-spinning wheel does not press for
/// seconds after.
const WHEEL_QUEUED: i32 = 3;
/// A notch every this long at most (µs): a notch holds its pad input 100 ms (`binds`), and
/// the title must see it let go before the next.
const WHEEL_GAP_US: u64 = 150_000;

/// The wheel's travel into notches, one a press: parts of a notch add up, notches that come
/// together (a fast spin, a poll that took long) wait their turn instead of merging into one.
#[derive(Debug, Default)]
struct WheelSteps {
    rest: i32,
    queued: i32,
    next_at: u64,
}

impl WheelSteps {
    /// The wheel's travel `delta` since the last poll at `now` (µs): the notch pressed now
    /// (1 up, -1 down, 0 none).
    fn step(&mut self, delta: i32, now: u64) -> i32 {
        self.rest += delta;
        let whole = self.rest / WHEEL_NOTCH;
        self.rest -= whole * WHEEL_NOTCH;
        // Turned the other way: what waited is dropped.
        if whole != 0 && self.queued != 0 && whole.signum() != self.queued.signum() {
            self.queued = 0;
        }
        self.queued = (self.queued + whole).clamp(-WHEEL_QUEUED, WHEEL_QUEUED);
        if self.queued == 0 || now < self.next_at {
            return 0;
        }
        let dir = self.queued.signum();
        self.queued -= dir;
        self.next_at = now + WHEEL_GAP_US;
        dir
    }
}

static WHEEL_STEPS: std::sync::Mutex<WheelSteps> = std::sync::Mutex::new(WheelSteps { rest: 0, queued: 0, next_at: 0 });

/// Alt is held: the mouse is the right stick meanwhile (after gamingwithhomie/larp 449414335's
/// `right_stick_mouse`, by greedtv92: lock picking, car jacking, fishing). Not for Windows' Alt+Tab
/// and Alt+Enter (switch windows, borderless): from the Tab or Enter until Alt is let go the camera
/// stays the mouse's (after DelusionalWizard/Delusion's exclusions, GPL-3.0-or-later).
fn alt_held() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    static SYSTEM: AtomicBool = AtomicBool::new(false);
    // SAFETY: plain queries.
    let down = |vk: i32| unsafe { GetAsyncKeyState(vk) } < 0;
    let alt = down(0x12);
    let mut system = SYSTEM.load(Ordering::Relaxed);
    let stick = alt_stick(alt, alt && (down(0x09) || down(0x0D)), &mut system);
    SYSTEM.store(system, Ordering::Relaxed);
    stick
}

/// [`alt_held`]'s rule: Alt held is the stick unless Tab or Enter came with it (`system`: since then,
/// until Alt is let go).
fn alt_stick(alt: bool, tab_or_enter: bool, system: &mut bool) -> bool {
    *system = alt && (*system || tab_or_enter);
    alt && !*system
}

/// The pad as the keyboard and mouse press it, when `LARP_CONTROLS=mnk` or the
/// mouse is captured (`fallback`).
pub(super) fn mnk_pad(keys: &[KeyState]) -> PadState {
    static STATE: std::sync::Mutex<binds::State> = std::sync::Mutex::new(binds::State::new());
    // The bindings' revision the state was kept for: an F10 rebind starts it afresh (the menu
    // had every key meanwhile, so nothing is held).
    static STATE_REV: AtomicU64 = AtomicU64::new(0);
    let cfg = load_config();
    let rev = config_rev();
    let mb = if CAPTURED.load(Ordering::Relaxed) {
        release_buttons_let_go();
        MOUSE_BUTTONS.load(Ordering::Relaxed)
    } else {
        0
    };
    let wheel = WHEEL_STEPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .step(WHEEL_ACCUM.swap(0, Ordering::Relaxed), super::now());
    // Shift, Ctrl and Alt also by side (0xA0..0xA5), as devices report them.
    let sides = |vk: u8| match vk {
        0x10 => [0x10, 0xA0, 0xA1],
        0x11 => [0x11, 0xA2, 0xA3],
        0x12 => [0x12, 0xA4, 0xA5],
        _ => [vk; 3],
    };
    let held = |vk: u8| match mouse_bit(vk) {
        Some(bit) => mb & bit != 0,
        None => keys.iter().any(|k| sides(vk).contains(&k.virtual_key)),
    };
    let notch = |vk: u8| (vk == binds::WHEEL_UP && wheel > 0) || (vk == binds::WHEEL_DOWN && wheel < 0);
    let pressed = {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if STATE_REV.swap(rev, Ordering::Relaxed) != rev {
            *state = binds::State::new();
        }
        let ctx = state.ctx(cfg.context(world_context(), held));
        LOOK_KIND.store(sens_kind(ctx), Ordering::Relaxed);
        // The key caps of prompts loaded from now on are this situation's.
        larp_game::prompts::set_key_context(ctx as usize);
        MOUSE_IS_STICK.store(cfg.mouse_mode(ctx) != binds::MouseMode::Camera, Ordering::Relaxed);
        state.step(&cfg, ctx, held, notch, std::time::Instant::now())
    };

    let dx = RAW_DX.swap(0, Ordering::Relaxed) as f32;
    let dy = RAW_DY.swap(0, Ordering::Relaxed) as f32;
    let sens = (sens(0) * look_scale()).max(0.05);
    // Raw mouse counts per poll to [-1, 1] stick deflection.
    let scale = 0.045 * sens * cfg.stick_speed;
    let mut rx = (dx * scale).clamp(-1.0, 1.0);
    let y_sign = if INVERT_Y.load(Ordering::Relaxed) {
        1.0
    } else {
        -1.0
    };
    let mut ry = (dy * scale * y_sign).clamp(-1.0, 1.0);

    // The puzzle drag (captured only: on the map the mouse is the map's): the mouse places that stick.
    let held = if CAPTURED.load(Ordering::Relaxed) { pressed.drag } else { [false; 2] };
    if held != [false; 2] && !DRAGGING.swap(true, Ordering::Relaxed) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!(range = drag_range(), "controls.ini: puzzle drag: the mouse places the stick while its key is held"));
    }
    DRAGGING.store(held != [false; 2], Ordering::Relaxed);
    let [left_drag, right_drag] =
        DRAG.lock().unwrap_or_else(|e| e.into_inner()).advance(held, dx, dy, drag_range(), INVERT_Y.load(Ordering::Relaxed));
    if let Some([x, y]) = right_drag {
        (rx, ry) = (x, y);
    } else if left_drag.is_some() {
        (rx, ry) = (0.0, 0.0);
    }
    let [left_x, left_y] = left_drag.unwrap_or(pressed.left);

    // Keys bound to the right stick while the mouse is still.
    if rx == 0.0 {
        rx = pressed.right[0];
    }
    if ry == 0.0 {
        ry = pressed.right[1];
    }

    // The world map's clicks and, without its zoom call, its wheel (`map_mouse`, `menumouse`): the
    // mouse is let go there, so its buttons and wheel press nothing else.
    let map = map_pad();
    // The keys moving the map's cursor (the left stick): it stops following the mouse until the mouse moves.
    if (pressed.left[0] != 0.0 || pressed.left[1] != 0.0) && crate::mouselook::menus_on() && map_has_mouse() {
        super::menumouse::set_map_cursor_active(false);
    }
    let pad = PadState {
        buttons: pressed.buttons | map.buttons,
        left_trigger: pressed.left_trigger.max(map.left_trigger),
        right_trigger: pressed.right_trigger.max(map.right_trigger),
        left_x,
        left_y,
        right_x: rx,
        right_y: ry,
    };
    if crate::native::enabled() { without_native(pad, crate::native::NATIVE_BUTTONS.load(Ordering::Relaxed)) } else { pad }
}

/// The stand-in pad leaves out what the native keyboard and mouse bind (`crate::native`'s
/// `NATIVE_BUTTONS`: pad buttons, and its bits for the triggers and the left stick), so no key
/// does a thing twice.
fn without_native(mut pad: PadState, native: u32) -> PadState {
    use crate::native::{NATIVE_LEFT_STICK, NATIVE_LT, NATIVE_RT};
    pad.buttons &= !(native & 0xFFFF);
    if native & NATIVE_LT != 0 {
        pad.left_trigger = 0.0;
    }
    if native & NATIVE_RT != 0 {
        pad.right_trigger = 0.0;
    }
    if native & NATIVE_LEFT_STICK != 0 {
        (pad.left_x, pad.left_y) = (0.0, 0.0);
    }
    pad
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `map_mouse` / `LARP_MAP_MOUSE`: on unless said off.
    #[test]
    fn map_mouse_is_on_unless_said_off() {
        for v in [None, Some(""), Some("1"), Some("on"), Some("default"), Some(" yes ")] {
            assert!(map_mouse_wanted(v), "{v:?}");
        }
        for v in ["0", "off", "OFF", " false ", "no"] {
            assert!(!map_mouse_wanted(Some(v)), "{v}");
        }
    }

    #[test]
    fn prompts_show_the_bound_keys() {
        use binds::Ctx;
        use larp_core::pad::PadControl as C;
        let of = |b: &Binds, ctx: Ctx, c: C| bound_keys_of(b, ctx).into_iter().find(|(k, _)| *k == c).map(|(_, v)| v);
        // Each situation's own keys: A is Space (jump, the game's default scheme) on foot, then
        // [general]'s Enter; Enter (select) first in menus.
        let b = Binds::from_text("");
        assert_eq!(of(&b, Ctx::Foot, C::A), Some(vec![0x20, 0x0D]));
        assert_eq!(of(&b, Ctx::Menu, C::A), Some(vec![0x0D, 0x20, 0x01]));
        // 1.3 RC5: Shift leans forward on a bike, no longer the handbrake.
        assert_eq!(of(&b, Ctx::Vehicle, C::A), Some(vec![0x20, 0x0D]));
        assert_eq!(of(&b, Ctx::Vehicle, C::RightTrigger), Some(vec![b'W']));
        assert_eq!(of(&b, Ctx::Foot, C::RightTrigger), Some(vec![0x01]));
        assert_eq!(of(&b, Ctx::Foot, C::X), Some(vec![b'X', b'R']));
        assert_eq!(of(&b, Ctx::Foot, C::LeftStick), Some(vec![0x10]));
        assert_eq!(of(&b, Ctx::Foot, C::LeftShoulder), Some(vec![0x09, 0x05]));
        assert_eq!(of(&b, Ctx::Foot, C::LeftStickUp), Some(vec![b'W']));
        // Unknown: on foot, then the menus' keys foot leaves free (Space jumps, Mouse1 shoots).
        assert_eq!(of(&b, Ctx::Unknown, C::A), Some(vec![0x20, 0x0D]));
        let b = Binds::from_text("melee = Mouse4
shoot_key = Mouse5
");
        assert_eq!(of(&b, Ctx::Foot, C::X), Some(vec![0x05, b'R']));
        assert_eq!(of(&b, Ctx::Foot, C::B), Some(vec![0x11, b'C', b'Z', 0x08]));
        assert_eq!(of(&b, Ctx::Foot, C::RightTrigger), Some(vec![0x06]));
        // One list a situation, in `Ctx`'s order.
        for (i, ctx) in CONTEXTS.iter().enumerate() {
            assert_eq!(*ctx as usize, i);
        }
    }

    #[test]
    fn a_button_held_past_the_wait_and_up_on_the_mouse_is_let_go() {
        let down_at = [1_000, 1_000, 1_000, 0, 0];
        let later = 1_000 + BUTTON_STUCK_US + 1;
        assert_eq!(buttons_let_go(MB_LEFT | MB_RIGHT, later, &down_at, |_| false), MB_LEFT | MB_RIGHT);
        // Still down on the mouse (a drag, a held aim): kept.
        assert_eq!(buttons_let_go(MB_LEFT | MB_RIGHT, later, &down_at, |b| b == MB_RIGHT), MB_LEFT);
        assert_eq!(buttons_let_go(0, later, &down_at, |_| false), 0);
    }

    #[test]
    fn a_click_whose_up_message_has_not_come_yet_is_kept() {
        let down_at = [1_000, 0, 0, 0, 0];
        assert_eq!(buttons_let_go(MB_LEFT, 1_000 + BUTTON_STUCK_US, &down_at, |_| false), 0);
        assert_eq!(buttons_let_go(MB_LEFT, 1_000 + 10_000, &down_at, |_| false), 0);
    }

    #[test]
    fn the_clip_is_checked_at_most_every_50_ms_unless_forced() {
        assert!(clip_check_due(1_000_000, 0, false));
        assert!(!clip_check_due(1_000_000 + CLIP_CHECK_US - 1, 1_000_000, false));
        assert!(clip_check_due(1_000_000 + CLIP_CHECK_US, 1_000_000, false));
        assert!(clip_check_due(1_000_001, 1_000_000, true));
    }

    #[test]
    fn pad_only_hides_the_cursor_only_over_the_front_windows_client_area() {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        assert!(should_hide_pad_cursor(wm::WM_SETCURSOR, wm::HTCLIENT as isize, true));
        assert!(!should_hide_pad_cursor(wm::WM_SETCURSOR, wm::HTCAPTION as isize, true));
        assert!(!should_hide_pad_cursor(wm::WM_SETCURSOR, wm::HTLEFT as isize, true));
        assert!(!should_hide_pad_cursor(wm::WM_SETCURSOR, wm::HTCLIENT as isize, false));
        assert!(!should_hide_pad_cursor(wm::WM_MOUSEMOVE, wm::HTCLIENT as isize, true));
    }

    #[test]
    fn the_stand_in_pad_leaves_out_what_is_native() {
        use crate::native::{NATIVE_LEFT_STICK, NATIVE_RT};
        let pad = PadState { buttons: A | X, left_trigger: 1.0, right_trigger: 1.0, left_x: 1.0, left_y: -1.0, right_x: 0.5, right_y: 0.0 };
        let out = without_native(pad, X | NATIVE_RT | NATIVE_LEFT_STICK);
        assert_eq!((out.buttons, out.left_trigger, out.right_trigger), (A, 1.0, 0.0));
        assert_eq!((out.left_x, out.left_y, out.right_x), (0.0, 0.0, 0.5));
        assert_eq!(without_native(pad, 0), pad);
    }

    #[test]
    fn wheel_notches_one_a_press() {
        let mut w = WheelSteps::default();
        let ms = |n: u64| 1_000_000 + n * 1000;
        // A notch presses at once.
        assert_eq!(w.step(120, ms(0)), 1);
        // A high-resolution wheel's parts add up to one.
        assert_eq!(w.step(40, ms(200)), 0);
        assert_eq!(w.step(40, ms(210)), 0);
        assert_eq!(w.step(40, ms(220)), 1);
        // Five notches in one poll: three presses (the rest dropped), 150 ms apart.
        assert_eq!(w.step(600, ms(400)), 1);
        assert_eq!(w.step(0, ms(450)), 0);
        assert_eq!(w.step(0, ms(550)), 1);
        assert_eq!(w.step(0, ms(700)), 1);
        assert_eq!(w.step(0, ms(850)), 0);
        // Turned the other way: what waited is dropped.
        assert_eq!(w.step(360, ms(1100)), 1);
        assert_eq!(w.step(-120, ms(1150)), 0);
        assert_eq!(w.step(0, ms(1250)), -1);
        assert_eq!(w.step(0, ms(1400)), 0);
    }

    /// An F10 rebind swaps the bindings whole: the poll's next read has them (its own copy is
    /// taken again once the revision moves), the Controls page's too.
    #[test]
    fn a_rebind_is_in_use_at_the_next_read() {
        use binds::{Ctx, Key};
        let run = |b: &Binds| b.list.iter().find(|x| x.ctx == Ctx::Foot && x.name == "run").unwrap().keys.clone();
        let before = load_config();
        let rev = config_rev();
        let now = reload_controls("[foot]\nrun = V\n");
        assert!(now > rev, "the revision moves");
        assert_eq!(config_rev(), now);
        assert_eq!(run(&load_config()), vec![Key { vk: b'V', with: 0 }]);
        assert_eq!(run(&file_binds()), vec![Key { vk: b'V', with: 0 }]);
        assert_ne!(run(&before), run(&load_config()), "the old copy is not what is read");
        // Back to the shipped keys for the other tests.
        reload_controls("");
        assert_eq!(run(&load_config()), vec![Key { vk: 0x10, with: 0 }]);
    }

    /// Alt held: the mouse is the right stick, but not for Alt+Tab or Alt+Enter (until Alt is let go).
    #[test]
    fn alt_tab_and_alt_enter_leave_the_camera_alone() {
        let mut system = false;
        assert!(!alt_stick(false, false, &mut system));
        assert!(alt_stick(true, false, &mut system), "Alt alone: the stick");
        assert!(!alt_stick(true, true, &mut system), "Alt+Enter / Alt+Tab");
        assert!(!alt_stick(true, false, &mut system), "Enter let go, Alt still held: still not");
        assert!(!alt_stick(false, false, &mut system));
        assert!(alt_stick(true, false, &mut system), "Alt again: the stick");
    }

    #[test]
    fn each_situation_takes_its_sensitivity() {
        use binds::Ctx;
        assert_eq!(sens_kind(Ctx::Foot), 0);
        assert_eq!(sens_kind(Ctx::Menu), 0);
        assert_eq!(sens_kind(Ctx::Aim), 1);
        assert_eq!(sens_kind(Ctx::Vehicle), 2);
        assert_eq!(sens_kind(Ctx::Bicycle), 2);
        assert_eq!(sens_kind(Ctx::Aircraft), 3);
        // The settings file's wins over controls.ini's; none gives it back.
        let _ = load_config();
        INI_SENS[1].store(0.5f32.to_bits(), Ordering::Relaxed);
        assert_eq!(sens(1), 0.5);
        set_mouse_sens(larp_game::settings::MouseSens::Aim, Some(1.5));
        assert_eq!(sens(1), 1.5);
        LOOK_KIND.store(1, Ordering::Relaxed);
        assert_eq!(look_scale(), 1.5);
        set_mouse_sens(larp_game::settings::MouseSens::Aim, None);
        assert_eq!(look_scale(), 0.5);
        LOOK_KIND.store(0, Ordering::Relaxed);
        assert_eq!(look_scale(), 1.0);
    }

    #[test]
    fn bindings_ini_takes_the_settings_rows_alone() {
        use binds::Ctx;
        let _ = load_config();
        // controls.ini's multipliers are not bindings.ini's: 1 (the file's own look) until a row is set.
        INI_SENS[2].store(0.5f32.to_bits(), Ordering::Relaxed);
        assert_eq!(bindings_sens(2), 1.0);
        assert_eq!(scale_for(2, true), 1.0);
        assert_eq!(scale_for(2, false), 0.5);
        set_mouse_sens(larp_game::settings::MouseSens::Vehicle, Some(1.5));
        assert_eq!((scale_for(2, true), scale_for(2, false)), (1.5, 1.5));
        set_mouse_sens(larp_game::settings::MouseSens::Vehicle, None);
        INI_SENS[2].store(1.0f32.to_bits(), Ordering::Relaxed);
        assert_eq!(scale_for(0, true), 1.0, "on foot: the base alone");
        set_mouse_sens(larp_game::settings::MouseSens::Look, Some(2.0));
        assert_eq!(bindings_sens(0), 2.0);
        set_mouse_sens(larp_game::settings::MouseSens::Look, None);
        assert_eq!(bindings_sens(0), 1.0);
        // The situations: aiming is the left trigger's keys held on foot.
        assert_eq!(bindings_kind(Ctx::Foot, true), 1);
        assert_eq!(bindings_kind(Ctx::Foot, false), 0);
        assert_eq!(bindings_kind(Ctx::Vehicle, true), 2);
        assert_eq!(bindings_kind(Ctx::Bicycle, false), 2);
        assert_eq!(bindings_kind(Ctx::Aircraft, false), 3);
        assert_eq!(bindings_kind(Ctx::Menu, true), 0);
        assert_eq!(bindings_kind(Ctx::Unknown, true), 0);
    }

    #[test]
    fn a_let_go_mouse_comes_back_when_it_moves_in_the_front_window() {
        assert!(resume_due(true, true, true, false, false));
        assert!(!resume_due(false, true, true, false, false), "asked away (F10, F2) or never captured");
        assert!(!resume_due(true, false, true, false, false), "outside the client area");
        assert!(!resume_due(true, true, false, false, false), "another window in front");
        assert!(!resume_due(true, true, true, true, false), "a pad holds control");
        assert!(!resume_due(true, true, true, false, true), "F10 open");
    }

    #[test]
    fn a_burst_of_mouse_travel_hands_back_but_a_bump_does_not() {
        let mut h = Handback::default();
        assert!(!h.push(20, -10, 1_000_000), "a bump");
        assert!(!h.push(100, 0, 1_000_000 + HANDBACK_GAP_US + 1), "after a gap the bump is forgotten");
        assert!(!h.push(0, 150, 1_000_000 + HANDBACK_GAP_US + 2));
        assert!(h.push(-60, 0, 1_000_000 + HANDBACK_GAP_US + 3), "300 counts in one burst");
        assert!(!h.push(10, 0, 1_000_000 + HANDBACK_GAP_US + 4), "counted afresh");
    }

    #[test]
    fn mouse_mode_is_direct_unless_stick() {
        assert!(direct_mode(None));
        assert!(direct_mode(Some("direct")));
        assert!(direct_mode(Some("")));
        assert!(!direct_mode(Some("stick")));
        assert!(!direct_mode(Some(" Stick ")));
        assert!(!direct_mode(Some("emulated")));
    }
}

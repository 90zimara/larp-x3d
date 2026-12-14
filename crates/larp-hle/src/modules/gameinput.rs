//! `gameinput.dll`: input devices from the host. The title gets two: one
//! gamepad and the keyboard, both connected from the start to the end.
//!
//! The host's pads (host slots 0-3) come from SDL3 when its DLL is there
//! and starts (`sdl`: XInput's pads and the DualShock 4 and DualSense
//! too), else from XInput (`host`). Every poll they are joined into the one
//! gamepad ([`merged`]), with the keyboard's and mouse's stand-in presses
//! on top (`FALLBACK_BUTTONS`, or `mnk` with a bindings file). The title
//! is one player's: which host slot a pad sits in, what else the host lists
//! as a pad ahead of it (a keyboard's analog-joystick interface, a virtual
//! pad), and a pad that sleeps, goes and comes back in another slot are
//! then nothing the title has to follow: its device never changes.
//!
//! A poll thread turns host state into readings (a new one per change).
//! `LARP_INPUT_SCRIPT` plays a script of presses on host slot 0 (`script`).
#![allow(non_snake_case)]
// Title code calls these through the objects, passing pointers the real API
// would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::VecDeque;
use std::ffi::c_void;
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use super::xasync::{E_INVALIDARG, E_NOTIMPL};
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleExport, HleModule};

mod binds;
pub(crate) use binds::rebind;
mod kbmwatch;
pub(crate) use kbmwatch::raw_registered;
pub(crate) mod menumouse;
pub(crate) mod mnk;
mod mouse;
mod padcursor;
mod stickdrag;
pub(crate) mod rawthread;
pub(crate) use mnk::aim_settings;
pub(crate) use mouse::{direct_aim, look_scale, mouse_captured, native_bindings_text, set_mouse_sens, setting};

/// The F10 settings menu has the input.
pub(crate) fn f10_open() -> bool {
    mnk::MENU_OPEN.load(Ordering::Relaxed)
}
mod bt_haptics;
mod haptics;
mod hidwatch;
mod lastused;
mod playstation;
mod ps5_trigger;
mod script;
mod sdl;
mod stats;
mod taps;
mod viewhold;
pub(crate) use viewhold::set as set_view_hold;

/// The keys the key-cap prompts show for each pad control, a list a situation:
/// Darner's `bindings.ini`'s where it has the keyboard (`LARP_MNK_BINDINGS`, as the
/// launcher's simple controller layout: the package's `bin\bindings.ini`; one list, the
/// first key bound to each control, the sprint key for running; larp-frontier),
/// else `controls.ini`'s (or its defaults) for each of its situations; `None`
/// with pads only (`LARP_CONTROLS=pad`).
pub fn prompt_keys() -> Option<Vec<Vec<(larp_core::pad::PadControl, Vec<u8>)>>> {
    if mnk::enabled() {
        return mnk::prompt_keys().map(|keys| vec![keys]);
    }
    (mouse::controls_mode() != mouse::ControlsMode::Pad).then(mouse::bound_keys)
}

/// Whether a PlayStation pad (DualSense, DualSense Edge, or DualShock 4) is connected over HID.
pub fn playstation_pad_present() -> bool {
    playstation::present()
}

/// Whether a pad is connected now: a PlayStation pad over HID, or one XInput lists (slow on empty
/// XInput slots: for the start, where the button prompts begin with the pad's pictures if so).
pub fn pad_connected() -> bool {
    playstation_pad_present() || !host::xinput_slots().is_empty()
}

/// Installs the DualSense hooks: the adaptive triggers, light bar, R2 notch and PS5 rumble curve
/// (`ds_triggers`, on by default while a DualSense is connected) and the haptics (`ds_haptics`, on
/// by default since 1.3), and a console handler so Ctrl+C or closing the console releases the triggers
/// (larp 1.2.0, by way of larp-frontier).
pub fn install_dualsense_triggers() {
    playstation::install_hook();
    haptics::install();
    console_release();
}

/// Gives a knob of the F10 DualSense page its value (StrangerIX's rows; `None`: the default), live.
/// Percent rows carry percents, the strength 0 to 10, the haptics' volume dB, the trigger rows steps.
pub fn ds_knob(knob: larp_game::settings::DsKnob, value: Option<f64>) {
    use larp_game::settings::DsKnob;
    let on = |default: bool| value.map_or(default, |v| v >= 0.5);
    let share = |default: f64| (value.unwrap_or(default) / 100.0) as f32;
    let steps = || value.unwrap_or(0.0).round() as i8;
    match knob {
        DsKnob::MenuQuiet => playstation::set_menu_quiet(on(true)),
        DsKnob::Strength => playstation::set_vibration_strength((value.unwrap_or(10.0) / 10.0) as f32),
        DsKnob::Comfort => ps5_trigger::set_comfort(share(100.0)),
        DsKnob::HapticsVolume => haptics::set_gain_db(value.map(|v| v as f32)),
        DsKnob::HapticsBoost => haptics::set_lift(share(0.0)),
        DsKnob::HapticsSoftening => haptics::set_tame(on(false)),
        DsKnob::BtHaptics => bt_haptics::set_enabled(on(true)),
        DsKnob::Turbulence => haptics::set_turbulence(share(0.0)),
        DsKnob::MotorRumble => playstation::set_motor_share(share(100.0)),
        DsKnob::RumbleBoost => playstation::set_rumble_boost(share(100.0)),
        DsKnob::TriggerResistance => ps5_trigger::set_switches(Some(on(true)), None),
        DsKnob::TriggerBuzz => ps5_trigger::set_switches(None, Some(on(true))),
        DsKnob::ClassForce(class) => ps5_trigger::set_class_force(class, steps()),
        DsKnob::FootForce => ps5_trigger::set_foot_force(steps()),
        DsKnob::SpeedLimiter => larp_loader::vehicle_notch::set_speed_limiter(on(true)),
        DsKnob::BrakeClick => ps5_trigger::set_brake_click(on(false)),
        DsKnob::DebugLog => playstation::set_diag(on(false)),
        DsKnob::DebugPictures => larp_gpu::capture::set_snapshots(on(false)),
    }
}

/// Lets go of the pads before the process ends: DualSense triggers released (`0x05`), every
/// motor still, the haptics stopped (larp 1.2.0's #875, by way of larp-frontier). For every way
/// out (the title's exit, a window close, a GPU failure, Ctrl+C); more than once is fine, and
/// before the pads were ever opened it does next to nothing.
pub fn shutdown() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        haptics::stop();
        playstation::release();
        sdl::release();
        // The rumble thread stops XInput's motors at its next turn (8 ms; `Hub::rumble`).
        std::thread::sleep(POLL * 2);
    });
}

/// Ctrl+C, Ctrl+Break and closing the console run [`shutdown`] before the default handler ends us.
fn console_release() {
    unsafe extern "system" fn on_ctrl(kind: u32) -> windows_sys::core::BOOL {
        // CTRL_C_EVENT (0), CTRL_BREAK_EVENT (1), CTRL_CLOSE_EVENT (2).
        if kind <= 2 {
            shutdown();
        }
        0
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: a handler for the process's lifetime.
    ONCE.call_once(|| unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(on_ctrl), 1);
    });
}

/// `pad_rumble` (`LARP_RUMBLE`): the pads' motors, on unless `off` (or `0`).
fn rumble_on() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| {
        let given = std::env::var("LARP_RUMBLE").ok().or_else(|| crate::settings::chosen("pad_rumble").map(str::to_owned));
        !given.is_some_and(|v| matches!(v.trim(), "off" | "0"))
    });
    *ON
}

/// `larp pads` (`--test`): the host's pads, a line each to `say`, for the launcher's Controls page
/// and support; with `test` each rumbles and a PlayStation pad shows the game's light bar colours.
/// See [`sdl::pads`].
pub fn list_pads(test: bool, say: &mut dyn FnMut(&str)) {
    sdl::pads(test, say);
}

/// The documented errors.
pub const DEVICE_DISCONNECTED: HRESULT = 0x838A_0001_u32 as i32;
pub const DEVICE_NOT_FOUND: HRESULT = 0x838A_0002_u32 as i32;
pub const READING_NOT_FOUND: HRESULT = 0x838A_0003_u32 as i32;
pub const REFERENCE_TOO_OLD: HRESULT = 0x838A_0004_u32 as i32;
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;

/// Input kinds (bits) our devices have.
const KEYBOARD_KIND: u32 = 0x10;
const GAMEPAD_KIND: u32 = 0x4_0000;
/// Device status of a connected device: connected, input enabled.
const STATUS_CONNECTED: u32 = 0x3;
const ASYNC_ENUMERATION: u32 = 1;

/// Gamepad buttons; the title maps each bit to one of its pad buttons.
const MENU: u32 = 0x1;
const VIEW: u32 = 0x2;
const A: u32 = 0x4;
const B: u32 = 0x8;
const X: u32 = 0x10;
const Y: u32 = 0x20;
const UP: u32 = 0x40;
const DOWN: u32 = 0x80;
const LEFT: u32 = 0x100;
const RIGHT: u32 = 0x200;
const LEFT_SHOULDER: u32 = 0x400;
const RIGHT_SHOULDER: u32 = 0x800;
const LEFT_STICK: u32 = 0x1000;
const RIGHT_STICK: u32 = 0x2000;

/// Windows' gamepad virtual keys (`VK_GAMEPAD_A` 0xC3 to `VK_GAMEPAD_RIGHT_THUMBSTICK_LEFT` 0xDA),
/// which an Xbox pad can send the window in front as key presses: they are the pad's, not the
/// keyboard's. They are kept from the title's keyboard, do not hand control back to the keyboard
/// and mouse, and do not turn the button prompts to key caps.
pub(crate) fn pad_key(vk: u8) -> bool {
    (0xC3..=0xDA).contains(&vk)
}

/// Host pad slots: what the host's source lists, joined into [`PAD`].
const PADS: usize = 4;
/// The title's devices: the gamepad, the keyboard.
const PAD: usize = 0;
const KEYBOARD: usize = 1;
const DEVICES: usize = 2;

/// Readings kept per device for next/previous lookups.
const HISTORY: usize = 32;

/// `LARP_INPUT_HISTORY=<n>` (8 to 4096; unset: [`HISTORY`], 32): readings
/// kept per device. A reading is kept per change, polled every 8 ms, so with
/// sticks moving 32 last about 256 ms: a title frame longer than that asks
/// for readings already let go (`REFERENCE_TOO_OLD`, counted in the input
/// stats) and loses those presses. The earlier DILIH runtime kept 256
/// (04512df48). Read once.
fn history_len() -> usize {
    static LEN: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *LEN.get_or_init(|| {
        let Some(raw) = std::env::var_os("LARP_INPUT_HISTORY") else {
            return HISTORY;
        };
        match raw.to_str().and_then(|v| v.trim().parse::<usize>().ok()) {
            Some(n @ 8..=4096) => {
                tracing::info!(target: "larp_hle::gameinput", "gameinput: LARP_INPUT_HISTORY={n} readings kept per device (default {HISTORY})");
                n
            }
            _ => {
                tracing::warn!(target: "larp_hle::gameinput", "gameinput: LARP_INPUT_HISTORY={raw:?} is not 8 to 4096: {HISTORY} kept");
                HISTORY
            }
        }
    })
}
const POLL: Duration = Duration::from_millis(8);

/// The keyboard's stand-in gamepad (virtual key, button); README lists it.
/// Sticks: W/A/S/D left, I/J/K/L right; triggers Z and C.
const FALLBACK_BUTTONS: [(u8, u32); 14] = [
    (0x1B, MENU), // Esc
    (0x09, VIEW), // Tab
    (0x0D, A),    // Enter
    (0x08, B),    // Backspace
    (b'X', X),
    (b'Y', Y),
    (0x26, UP), // arrows
    (0x28, DOWN),
    (0x25, LEFT),
    (0x27, RIGHT),
    (b'Q', LEFT_SHOULDER),
    (b'E', RIGHT_SHOULDER),
    (b'F', LEFT_STICK),
    (b'H', RIGHT_STICK),
];

/// A gamepad reading: triggers 0 to 1, sticks -1 to 1 (up positive).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PadState {
    buttons: u32,
    left_trigger: f32,
    right_trigger: f32,
    left_x: f32,
    left_y: f32,
    right_x: f32,
    right_y: f32,
}

impl PadState {
    /// Whether anything on the pad is pressed or held off its rest.
    fn pressed(&self) -> bool {
        self.buttons != 0
            || [self.left_trigger, self.right_trigger, self.left_x, self.left_y, self.right_x, self.right_y]
                .iter()
                .any(|v| v.abs() > 0.25)
    }
}

/// A pad of the host's (not the script, not the keyboard) is the device in use: set when one
/// presses something new ([`taken_by_pad`]), cleared when the keyboard or a mouse button is used
/// (`mouse::handle_window_message`). Before 1.1 it was set once for the whole run, so a pad's
/// first touch (or a drifting stick, or a virtual pad) left the mouse and keyboard dead.
static HOST_PAD_USED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `down` (XInput's button bits, the triggers at 16 and 17) with bit 18 set while a stick is past
/// half way (a resting stick's drift stays well below that).
fn with_stick(down: u32, pad: &PadState) -> u32 {
    let pushed = [pad.left_x, pad.left_y, pad.right_x, pad.right_y].iter().any(|v| v.abs() > 0.5);
    down | u32::from(pushed) << 18
}

/// A read takes control for the pad: a button or trigger newly down, or a stick newly pushed past
/// half way ([`with_stick`]'s `down` against the one before). A stick held there does not take it
/// again after a key or a mouse button took it back (it did each read, so the keyboard stayed dead
/// while a thumb rested on a pushed stick, or a pad or virtual pad held an axis off centre).
fn taken_by_pad(before: u32, down: u32) -> bool {
    down & !before != 0
}
/// Per host slot: the times the host's state for it changed (its packet
/// number), since the last report.
static HOST_PACKETS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];
/// Per host slot: by how much its packet number rose, since the last
/// report (above [`HOST_PACKETS`]: the host's state changed more than once
/// between two polls).
static HOST_PACKET_STEPS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];

/// What a read of a host slot with a pad feeds besides its state, for
/// either host source: the counts of its packet number ([`HOST_PACKETS`],
/// [`HOST_PACKET_STEPS`]), a debug line per press and release, and
/// [`HOST_PAD_USED`].
#[derive(Default)]
struct Packets {
    /// The packet number last seen per slot.
    packet: [Option<u32>; PADS],
    /// Per slot, what was down when last read: XInput's button bits, and
    /// above them the two triggers past half way.
    down: [u32; PADS],
}

impl Packets {
    /// A read of `slot`: its packet number (a count of the host state's
    /// changes), what is down (in [`Packets::down`]'s layout), its state.
    fn read(&mut self, slot: usize, packet: u32, down: u32, pad: &PadState) {
        let down = with_stick(down, pad);
        let steps = self.packet[slot].map_or(0, |before| packet.wrapping_sub(before));
        if self.packet[slot] != Some(packet) {
            self.packet[slot] = Some(packet);
            stats::host_packet(slot, steps);
        }
        // A line per press and release, with the log's own time: beside
        // the kernel's time for the same event (`evtest` on the pad) it
        // gives the delay below this read.
        let before = self.down[slot];
        if down != self.down[slot] {
            tracing::debug!(
                "input edge: host slot {slot} buttons {:#06x} -> {:#06x}, triggers down (left, right) {:?} -> {:?}, \
                 packet number up {steps}",
                self.down[slot] & 0xffff,
                down & 0xffff,
                (self.down[slot] >> 16 & 1, self.down[slot] >> 17 & 1),
                (down >> 16 & 1, down >> 17 & 1),
            );
            self.down[slot] = down;
        }
        if !HOST_PAD_USED.load(Ordering::Relaxed) && taken_by_pad(before, down) {
            HOST_PAD_USED.store(true, Ordering::Relaxed);
            tracing::info!(slot, "input: a host pad is in use, the keyboard no longer presses the pads");
        }
    }

    /// `slot` was found empty: the next pad there starts a count of its own.
    fn gone(&mut self, slot: usize) {
        self.packet[slot] = None;
    }
}

/// One key held down: scan code (0xE0xx when extended), character, key.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct KeyState {
    scan_code: u32,
    code_point: u32,
    virtual_key: u8,
    dead_key: bool,
}

const _: () = assert!(size_of::<KeyState>() == 12 && size_of::<PadState>() == 28);

/// The host's input.
trait Source: Send {
    /// The pad in host slot `slot`, `None` when the slot is empty.
    fn pad(&mut self, slot: usize) -> Option<PadState>;
    /// Keys held down; none while the title's window lacks focus.
    fn keys(&mut self) -> Vec<KeyState>;
    /// What sets a pad's motor speeds on the host (slot; low frequency,
    /// left; high frequency, right). Apart from the source: the host's call
    /// can block, and must not hold up the readings.
    fn rumbler(&self) -> Rumbler;
}

type Rumbler = Box<dyn FnMut(usize, u16, u16) + Send>;

fn fallback(keys: &[KeyState]) -> PadState {
    // `LARP_KBM_STAYS`: controls.ini's keys whether the mouse is captured or not (a focus loss or a
    // pad let it go, and the keys fell back to the table below: WASD moved, nothing else did).
    let auto_keys = mouse::controls_mode() == mouse::ControlsMode::Auto && kbmwatch::stays();
    // The mouse let go for the world map (`map_mouse`): the keys still press [menu]'s.
    if mouse::controls_mode() == mouse::ControlsMode::Mnk || mouse::mouse_captured() || auto_keys || mouse::map_released() {
        return mouse::mnk_pad(keys);
    }
    let on = |vk: u8| {
        if keys.iter().any(|k| k.virtual_key == vk) {
            1.0
        } else {
            0.0
        }
    };
    PadState {
        buttons: FALLBACK_BUTTONS
            .iter()
            .filter(|(vk, _)| on(*vk) != 0.0)
            .fold(0, |all, (_, bit)| all | bit),
        left_trigger: on(b'Z'),
        right_trigger: on(b'C'),
        left_x: on(b'D') - on(b'A'),
        left_y: on(b'W') - on(b'S'),
        right_x: on(b'L') - on(b'J'),
        right_y: on(b'I') - on(b'K'),
    }
}

/// The host's pads as one: every button held on any of them, each trigger
/// its furthest press, each stick the one pushed furthest. It is how the
/// title itself joins the devices of one player, so a second pad in the
/// player's hands, or lying on the desk, acts as it would there.
fn merged(pads: &[Option<PadState>; PADS]) -> PadState {
    let reach = |x: f32, y: f32| x * x + y * y;
    let mut all = PadState::default();
    for pad in pads.iter().flatten() {
        all.buttons |= pad.buttons;
        all.left_trigger = all.left_trigger.max(pad.left_trigger);
        all.right_trigger = all.right_trigger.max(pad.right_trigger);
        if reach(pad.left_x, pad.left_y) > reach(all.left_x, all.left_y) {
            (all.left_x, all.left_y) = (pad.left_x, pad.left_y);
        }
        if reach(pad.right_x, pad.right_y) > reach(all.right_x, all.right_y) {
            (all.right_x, all.right_y) = (pad.right_x, pad.right_y);
        }
    }
    all
}

/// A pad with the keyboard's and mouse's stand-in state on top: its buttons added, each trigger
/// the further pressed, and each stick axis the two added up (clamped to -1..1), so the mouse as
/// the right stick (menus, the weapon wheel, Alt held, `mouse_mode = stick`), look keys or WASD
/// add to what a pad's sticks do. Up to 1.3 RC3 a stand-in axis that was not exactly 0 took the
/// pad's place outright: a mouse at rest gave 0 and the pad got through, but any count of mouse
/// travel (a nudge, a sensor's jitter, the 40 ms tail of bindings.ini's mouse filter) or a held
/// look key replaced a pad's full push with its own small value (RC4 player report: the right
/// stick did not turn the camera while the mouse did).
fn with_keys(pad: PadState, keys: &PadState) -> PadState {
    let add = |pad: f32, key: f32| (pad + key).clamp(-1.0, 1.0);
    PadState {
        buttons: pad.buttons | keys.buttons,
        left_trigger: pad.left_trigger.max(keys.left_trigger),
        right_trigger: pad.right_trigger.max(keys.right_trigger),
        left_x: add(pad.left_x, keys.left_x),
        left_y: add(pad.left_y, keys.left_y),
        right_x: add(pad.right_x, keys.right_x),
        right_y: add(pad.right_y, keys.right_y),
    }
}

#[cfg(test)]
mod merge_tests {
    use super::{PadState, with_keys};

    fn right(pad: &PadState) -> (f32, f32) {
        (pad.right_x, pad.right_y)
    }

    #[test]
    fn the_pad_alone_reaches_the_title() {
        let pad = PadState { right_x: 1.0, right_y: -0.6, left_y: 0.8, ..Default::default() };
        assert_eq!(with_keys(pad, &PadState::default()), pad);
    }

    #[test]
    fn the_mouse_alone_reaches_the_title() {
        let mouse = PadState { right_x: 0.4, right_y: -0.2, ..Default::default() };
        assert_eq!(right(&with_keys(PadState::default(), &mouse)), (0.4, -0.2));
    }

    #[test]
    fn a_pad_and_the_mouse_together_add_up_and_neither_is_lost() {
        let pad = PadState { right_x: 0.7, ..Default::default() };
        // The mouse turning the same way: more, never past a full push.
        let same = PadState { right_x: 0.6, right_y: 0.3, ..Default::default() };
        assert_eq!(right(&with_keys(pad, &same)), (1.0, 0.3));
        // A small mouse nudge the other way no longer takes the pad's place (RC3 gave -0.05).
        let full = PadState { right_x: 1.0, ..Default::default() };
        let nudge = PadState { right_x: -0.05, ..Default::default() };
        let given = with_keys(full, &nudge);
        assert!((given.right_x - 0.95).abs() < 1e-6, "{given:?}");
    }

    #[test]
    fn a_pad_with_the_mouse_at_rest_is_untouched() {
        let pad = PadState { right_x: -0.9, right_y: 0.9, left_x: 0.3, right_trigger: 0.5, ..Default::default() };
        let idle = PadState::default();
        assert_eq!(with_keys(pad, &idle), pad);
        // Keys add to the left stick and press the triggers as before.
        let keys = PadState { buttons: super::A, left_x: 1.0, right_trigger: 1.0, ..Default::default() };
        let given = with_keys(pad, &keys);
        assert_eq!((given.buttons, given.left_x, given.right_trigger, right(&given)), (super::A, 1.0, 1.0, (-0.9, 0.9)));
    }

    /// 1.3 RC4 owner report (DualShock 4, R2 did not shoot): the pad's trigger reaches the title's
    /// pad while the mouse and keyboard are idle, and Mouse1 (the stand-in's right trigger) still
    /// shoots; the further pressed wins.
    #[test]
    fn the_pads_trigger_and_mouse1_both_shoot() {
        let r2 = PadState { right_trigger: 0.8, left_trigger: 0.3, ..Default::default() };
        let idle = PadState::default();
        let given = with_keys(r2, &idle);
        assert_eq!((given.left_trigger, given.right_trigger), (0.3, 0.8), "the pad alone");
        let mouse1 = PadState { right_trigger: 1.0, ..Default::default() };
        assert_eq!(with_keys(idle, &mouse1).right_trigger, 1.0, "Mouse1 alone");
        assert_eq!(with_keys(r2, &mouse1).right_trigger, 1.0, "both");
        // A stand-in at rest never pulls a pressed trigger back.
        assert_eq!(with_keys(PadState { right_trigger: 0.2, ..Default::default() }, &idle).right_trigger, 0.2);
    }
}

/// The performance panel's keys, F1 and F9 (`larp_gpu::overlay::perf`):
/// each press shows or hides the panel. The title is not given them (nor
/// are controls.ini's bindings). F1 stays the first-person key's if
/// `LARP_FIRST_PERSON_KEY=F1` asks for it.
fn perf_key(mut keys: Vec<KeyState>) -> Vec<KeyState> {
    const F1: u8 = 0x70;
    const F9: u8 = 0x78;
    static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let f1 = first_person_key() != Some(F1);
    let ours = |vk: u8| vk == F9 || (f1 && vk == F1);
    let held = keys.iter().any(|k| ours(k.virtual_key));
    if HELD.swap(held, Ordering::Relaxed) != held && held {
        larp_gpu::overlay::perf::toggle();
    }
    keys.retain(|k| !ours(k.virtual_key));
    keys
}

/// Diagnostics: F7 captures the next frame with its targets
/// (`larp_gpu::capture::key`); F8, while the pass recorder is on
/// (`larp_gpu::passrec`), starts or stops its continuous recording. The
/// title is not given a key taken here.
#[cfg(feature = "diagnostics")]
fn record_keys(mut keys: Vec<KeyState>) -> Vec<KeyState> {
    const KEYS: [u8; 2] = [0x76, 0x77];
    static HELD: [std::sync::atomic::AtomicBool; 2] = [const { std::sync::atomic::AtomicBool::new(false) }; 2];
    let taken = [true, larp_gpu::passrec::on()];
    for (i, key) in KEYS.into_iter().enumerate() {
        if !taken[i] {
            continue;
        }
        let held = keys.iter().any(|k| k.virtual_key == key);
        if HELD[i].swap(held, Ordering::Relaxed) != held && held {
            if i == 0 {
                larp_gpu::capture::key();
            } else {
                larp_gpu::passrec::key();
            }
        }
    }
    keys.retain(|k| !KEYS.iter().zip(taken).any(|(&key, taken)| taken && k.virtual_key == key));
    keys
}

/// The settings menu's share of a poll (`crate::settings`): the actions
/// held on the host's pads (joined) and keyboard. While the menu takes the
/// input the title gets a pad at rest and no keys.
/// `view_hold`: the pad's View button was held to switch first person this poll (`viewhold`), as
/// F7 does.
fn menu_input(pad: PadState, keys: Vec<KeyState>, view_hold: bool) -> (PadState, Vec<KeyState>) {
    use crate::settings as menu;
    // Virtual keys: F10, the arrows, Enter, Escape, Tab, Page Up, Page Down, Delete, Backspace.
    const KEYS: [(u8, u32); 12] = [
        (0x79, menu::TOGGLE),
        (0x26, menu::UP),
        (0x28, menu::DOWN),
        (0x25, menu::LEFT),
        (0x27, menu::RIGHT),
        (0x0D, menu::CONFIRM),
        (0x1B, menu::BACK),
        (0x09, menu::NEXT_PAGE),
        (0x21, menu::PREV_PAGE),
        (0x22, menu::NEXT_PAGE),
        (0x2E, menu::DEFAULT),
        (0x08, menu::DEFAULT),
    ];
    const BUTTONS: [(u32, u32); 9] = [
        (UP, menu::UP),
        (DOWN, menu::DOWN),
        (LEFT, menu::LEFT),
        (RIGHT, menu::RIGHT),
        (A, menu::CONFIRM),
        (B, menu::BACK),
        (LEFT_SHOULDER, menu::PREV_PAGE),
        (RIGHT_SHOULDER, menu::NEXT_PAGE),
        (Y, menu::DEFAULT),
    ];
    let mut held = KEYS
        .iter()
        .filter(|(vk, _)| keys.iter().any(|k| k.virtual_key == *vk))
        .fold(0, |all, (_, action)| all | action);
    held |= BUTTONS.iter().filter(|(bit, _)| pad.buttons & bit != 0).fold(0, |all, (_, action)| all | action);
    if pad.buttons & (MENU | LEFT_STICK) == (MENU | LEFT_STICK) {
        held |= menu::TOGGLE;
    }
    if view_hold || first_person_key().is_some_and(|vk| keys.iter().any(|k| k.virtual_key == vk)) {
        held |= menu::FIRST_PERSON;
    }
    // The left stick as a d-pad.
    for (on, action) in [(pad.left_y > 0.5, menu::UP), (pad.left_y < -0.5, menu::DOWN), (pad.left_x < -0.5, menu::LEFT), (pad.left_x > 0.5, menu::RIGHT)] {
        if on {
            held |= action;
        }
    }
    let anything = !keys.is_empty() || pad.pressed();
    let down: Vec<u8> = keys.iter().map(|k| k.virtual_key).collect();
    let taken = menu::input(held, anything, &down);
    mnk::MENU_OPEN.store(taken, Ordering::Relaxed);
    if taken { (PadState::default(), Vec::new()) } else { (pad, keys) }
}

/// The key that switches first person (`first_person`): F7, or what
/// `LARP_FIRST_PERSON_KEY` names (`F1`..`F12`, a letter or digit; `off` for
/// none), e.g. where a mod menu (Kerosene) opens on F7 too.
fn first_person_key() -> Option<u8> {
    static KEY: std::sync::OnceLock<Option<u8>> = std::sync::OnceLock::new();
    *KEY.get_or_init(|| first_person_key_of(std::env::var("LARP_FIRST_PERSON_KEY").ok().as_deref()))
}

/// [`first_person_key`] for the variable's text (`None`: unset, F7).
fn first_person_key_of(text: Option<&str>) -> Option<u8> {
    let Some(text) = text else { return Some(0x76) };
    let key = parse_key(text);
    if key.is_none() && !matches!(text.trim().to_ascii_lowercase().as_str(), "off" | "none" | "0" | "") {
        tracing::warn!("LARP_FIRST_PERSON_KEY={text}: not F1..F12, a letter or a digit; first person has no key");
    }
    key
}

/// A virtual key by name: `F1`..`F12`, or one letter or digit.
fn parse_key(text: &str) -> Option<u8> {
    let t = text.trim().to_ascii_uppercase();
    if let Some(n) = t.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=12).contains(n)) {
        return Some(0x6F + n);
    }
    match t.as_bytes() {
        [c] if c.is_ascii_alphanumeric() => Some(*c),
        _ => None,
    }
}

/// While the layer makes the title's pipelines the title gets a pad at
/// rest and no keys (`larp_gpu::pipeline::holding_input`): it stands at
/// its menu, and its world starts with a press made after the last
/// pipeline. The layer's own menu and keys are served before this.
fn held_at_menu((pad, keys): (PadState, Vec<KeyState>)) -> (PadState, Vec<KeyState>) {
    if larp_gpu::pipeline::holding_input() { (PadState::default(), Vec::new()) } else { (pad, keys) }
}

#[repr(C)]
struct Table<const N: usize>([*const (); N]);
// SAFETY: function addresses only.
unsafe impl<const N: usize> Sync for Table<N> {}

/// The input object; one per hub.
#[repr(C)]
pub struct Object {
    vtable: &'static Table<22>,
    hub: *const Hub,
}

#[repr(C)]
pub struct Device {
    vtable: &'static Table<21>,
    hub: *const Hub,
    index: usize,
    info: DeviceInfo,
}

/// What a device says about itself. The title reads `id` (+0x20); the rest
/// follows the public layout and is zero where we have nothing to say.
#[repr(C)]
#[derive(Default)]
#[allow(dead_code)] // read by title code
struct DeviceInfo {
    size: u32,
    vendor: u16,
    product: u16,
    revision: u16,
    interface: u8,
    collection: u8,
    usage: [u16; 2],
    versions: [u16; 8],
    id: [u8; 32],
    root_id: [u8; 32],
    family: i32,
    capabilities: u32,
    supported_input: u32,
    rumble_motors: u32,
    /// Counts and optional detail pointers.
    rest: [u64; 26],
}

const _: () = assert!(std::mem::offset_of!(DeviceInfo, id) == 0x20);

fn kind(index: usize) -> u32 {
    if index == KEYBOARD {
        KEYBOARD_KIND
    } else {
        GAMEPAD_KIND
    }
}

impl Device {
    fn new(index: usize) -> Device {
        let mut id = [0; 32];
        id[..4].copy_from_slice(b"larp");
        id[31] = index as u8 + 1;
        let info = DeviceInfo {
            size: size_of::<DeviceInfo>() as u32,
            id,
            root_id: id,
            supported_input: kind(index),
            // Low and high frequency.
            rumble_motors: if index == PAD {
                if playstation::enabled() { 0xF } else { 0x3 }
            } else {
                0
            },
            ..Default::default()
        };
        Device {
            vtable: &DEVICE,
            hub: std::ptr::null(),
            index,
            info,
        }
    }

    fn hub(&self) -> &'static Hub {
        // SAFETY: set by `Hub::new`; hubs are never freed.
        unsafe { &*self.hub }
    }
}

#[derive(PartialEq)]
enum Value {
    Pad(PadState),
    Keys(Vec<KeyState>),
}

#[repr(C)]
pub struct Reading {
    vtable: &'static Table<25>,
    refs: AtomicU32,
    device: *const Device,
    sequence: u64,
    timestamp: u64,
    value: Value,
}

impl Reading {
    fn kind(&self) -> u32 {
        match self.value {
            Value::Pad(_) => GAMEPAD_KIND,
            Value::Keys(_) => KEYBOARD_KIND,
        }
    }
}

/// A counted reference to a reading.
struct Ref(NonNull<Reading>);

impl Ref {
    fn new(reading: Reading) -> Ref {
        Ref(NonNull::from(Box::leak(Box::new(reading))))
    }

    /// Another reference, for the title.
    fn share(&self) -> *const Reading {
        reading_add_ref(self.0.as_ptr());
        self.0.as_ptr()
    }
}

impl Deref for Ref {
    type Target = Reading;
    fn deref(&self) -> &Reading {
        // SAFETY: we hold a reference, so it is alive.
        unsafe { self.0.as_ref() }
    }
}

impl Drop for Ref {
    fn drop(&mut self) {
        reading_release(self.0.as_ptr());
    }
}

type DeviceCallback = extern "system" fn(u64, *mut c_void, *const Device, u64, u32, u32);

#[derive(Clone, Copy)]
struct Registration {
    token: u64,
    /// One device's address, or 0 for any.
    device: usize,
    kind: u32,
    status: u32,
    context: usize,
    callback: DeviceCallback,
}

impl Registration {
    fn matches(&self, devices: &[Device; DEVICES], index: usize) -> bool {
        kind(index) & self.kind != 0
            && (self.device == 0 || self.device == &devices[index] as *const Device as usize)
    }

    fn event(&self, device: usize, timestamp: u64, current: u32, previous: u32) -> Event {
        Event {
            registration: *self,
            device,
            timestamp,
            current,
            previous,
        }
    }
}

struct Event {
    registration: Registration,
    device: usize,
    timestamp: u64,
    current: u32,
    previous: u32,
}

#[derive(Default)]
struct Slot {
    connected: bool,
    sequence: u64,
    history: VecDeque<Ref>,
}

struct State {
    slots: [Slot; DEVICES],
    callbacks: Vec<Registration>,
    /// Asynchronous enumerations, delivered by the next poll.
    pending: Vec<Event>,
    /// Device callbacks running now: token and thread.
    running: Vec<(u64, ThreadId)>,
    /// Key and mouse-button taps kept until the title reads the pad ([`taps`]).
    taps: taps::Taps,
    /// The input device used last, for the button prompts ([`lastused`]).
    last_used: lastused::LastUsed,
    /// The sticks' way to the title, logged every 10 s ([`StickLog`]).
    stick_log: StickLog,
    /// The triggers' way to the title, logged each second with `LARP_INPUT_LOG=1` ([`TriggerLog`]).
    trigger_log: TriggerLog,
}

/// `LARP_INPUT_LOG=1` (1.3 RC4 report: R2 did not shoot on a DualShock 4): each second, the peak
/// of the triggers (left, right) of the host pads joined, of the keyboard/mouse stand-in, of the pad
/// given to the title, and what native input fed the game's trigger entries.
#[derive(Default)]
struct TriggerLog {
    at: u64,
    pad: [f32; 2],
    keys: [f32; 2],
    given: [f32; 2],
}

impl TriggerLog {
    fn on() -> bool {
        static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("LARP_INPUT_LOG").is_some_and(|v| v == "1"));
        *ON
    }

    fn poll(&mut self, pad: &PadState, keys: &PadState, given: &PadState, now: u64) {
        if !Self::on() {
            return;
        }
        let peak = |a: &mut [f32; 2], p: &PadState| *a = [a[0].max(p.left_trigger), a[1].max(p.right_trigger)];
        peak(&mut self.pad, pad);
        peak(&mut self.keys, keys);
        peak(&mut self.given, given);
        if now.saturating_sub(self.at) < 1_000_000 {
            return;
        }
        let fed = crate::native::take_pad_trigger_fed_peak();
        tracing::info!(
            "input triggers (1 s peak, left/right): host pads {:.2}/{:.2}, keyboard/mouse stand-in {:.2}/{:.2}, given to the title's pad {:.2}/{:.2}; native input {}, pad triggers fed to its trigger entries {:.2}",
            self.pad[0], self.pad[1], self.keys[0], self.keys[1], self.given[0], self.given[1],
            if crate::native::enabled() { "on" } else { "off" },
            fed,
        );
        *self = TriggerLog { at: now, ..Default::default() };
    }
}

/// Where the host's pads come from ([`host`]), for [`StickLog`]'s line.
static HOST_SOURCE: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Issue 240 (sticks ignored, buttons fine): every 10 s while a host pad is connected, one line
/// with how far the sticks went at each step on the way to the title, so a player's log shows
/// where they stop. At warn for the first minute and whenever a pushed stick was lost, so a
/// `LARP_LOG=warn` log has it too.
#[derive(Default)]
struct StickLog {
    since: Option<Instant>,
    lines: u32,
    /// Peak |axis| of the host pads as read, of the pads joined (after the F10 menu and the
    /// pipeline hold), and of the pad given to the title (keyboard and mouse stand-in on top).
    read: f32,
    joined: f32,
    given: f32,
    /// Polls in which the stand-in moved a stick axis of the joined pads (added to it, since 1.3
    /// RC4; before, it replaced it), and the keys held at the last of them.
    replaced: u32,
    keys: Vec<u8>,
}

/// The largest |axis| of `pad`'s sticks.
fn stick_peak(pad: &PadState) -> f32 {
    [pad.left_x, pad.left_y, pad.right_x, pad.right_y].iter().fold(0.0, |m, v| m.max(v.abs()))
}

impl StickLog {
    fn poll(&mut self, pads: usize, read: f32, joined: &PadState, given: &PadState, keys: &[KeyState]) {
        if pads == 0 {
            self.since = None;
            return;
        }
        let now = Instant::now();
        let since = *self.since.get_or_insert(now);
        self.read = self.read.max(read);
        self.joined = self.joined.max(stick_peak(joined));
        self.given = self.given.max(stick_peak(given));
        let sticks = |p: &PadState| [p.left_x, p.left_y, p.right_x, p.right_y];
        if sticks(joined) != sticks(given) {
            self.replaced += 1;
            self.keys = keys.iter().map(|k| k.virtual_key).collect();
        }
        if now.duration_since(since) < Duration::from_secs(10) {
            return;
        }
        self.lines += 1;
        let native = crate::native::enabled();
        let fed = crate::native::take_pad_fed_peak();
        // With native input the game's stick mappings read its sources, not the pad (`native_input`).
        let reached = if native { fed } else { self.given };
        let lost = self.joined > 0.5 && reached < 0.25;
        let line = format!(
            "input sticks (10 s): {pads} host pad(s) from {}; peak |axis| read {:.2}, joined {:.2}, given to the title's pad {:.2};              the keyboard/mouse stand-in added to a stick in {} polls (keys held then: {:02x?}); native input {}, pad sticks fed to its sources {:.2}{}",
            HOST_SOURCE.get().copied().unwrap_or("a script"),
            self.read,
            self.joined,
            self.given,
            self.replaced,
            self.keys,
            if native { "on" } else { "off" },
            fed,
            if lost { "; A PUSHED STICK DID NOT REACH THE GAME" } else { "" },
        );
        if self.lines <= 6 || lost {
            tracing::warn!("{line}");
        } else {
            tracing::info!("{line}");
        }
        *self = StickLog { lines: self.lines, since: Some(now), ..Default::default() };
    }
}

pub struct Hub {
    object: Object,
    devices: [Device; DEVICES],
    /// Apart from the state: XInput can be slow, and the title reads
    /// readings every frame.
    source: Mutex<Box<dyn Source>>,
    /// Sets motor speeds on the host; taken by the rumble thread alone.
    rumbler: Mutex<Rumbler>,
    /// The motor levels the title asked for last and the rumble thread has
    /// not set yet: [`RUMBLE_SET`], the low motor's level << 16, the high's.
    rumble: AtomicU64,
    state: Mutex<State>,
    /// A device callback returned.
    returned: Condvar,
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// SAFETY: the back pointers are set before the hub is shared and never
// change; what changes sits behind the mutex or is atomic.
unsafe impl Send for Hub {}
// SAFETY: as above.
unsafe impl Sync for Hub {}

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Microseconds, the clock of every timestamp we hand out.
fn now() -> u64 {
    START.elapsed().as_micros() as u64
}

impl Hub {
    fn new(source: Box<dyn Source>) -> &'static Hub {
        let hub = Box::into_raw(Box::new(Hub {
            object: Object {
                vtable: &INPUT,
                hub: std::ptr::null(),
            },
            devices: std::array::from_fn(Device::new),
            rumbler: Mutex::new(source.rumbler()),
            rumble: AtomicU64::new(0),
            source: Mutex::new(source),
            state: Mutex::new(State {
                slots: Default::default(),
                callbacks: Vec::new(),
                pending: Vec::new(),
                running: Vec::new(),
                taps: Default::default(),
                last_used: lastused::LastUsed::default(),
                stick_log: StickLog::default(),
                trigger_log: TriggerLog::default(),
            }),
            returned: Condvar::new(),
        }));
        // SAFETY: just allocated and never freed; nothing else sees it yet.
        unsafe {
            (*hub).object.hub = hub;
            for device in &mut (*hub).devices {
                device.hub = hub;
            }
            &*hub
        }
    }

    /// A hub over the host's input, polled from now on.
    fn start(source: Box<dyn Source>) -> &'static Hub {
        let hub = Hub::new(source);
        larp_gpu::on_every_report(stats::report);
        larp_gpu::queue::on_present(stats::presented);
        hub.poll();
        std::thread::spawn(move || {
            larp_tracy::thread_name("gameinput: poll");
            super::placement::title_thread();
            loop {
                std::thread::sleep(POLL);
                hub.poll();
            }
        });
        std::thread::spawn(move || {
            larp_tracy::thread_name("gameinput: rumble");
            let mut last = (0, false);
            loop {
                std::thread::sleep(POLL);
                hub.rumble(&mut last);
            }
        });
        hub
    }

    /// Sets on the host the newest motor levels the title asked for since
    /// the last time, on every host pad: they are all the one pad's. With
    /// rumble off (`pad_rumble`), the game not in front or ending, the
    /// motors are stopped once; the levels asked for last come back with the
    /// focus. `last`: those levels, and whether the motors are held still.
    fn rumble(&self, last: &mut (u64, bool)) {
        let wanted = self.rumble.swap(0, Ordering::Relaxed);
        if wanted & RUMBLE_SET != 0 {
            last.0 = wanted;
        }
        let still = !rumble_on() || playstation::let_go();
        let send = if still {
            (!last.1).then_some(0)
        } else {
            (wanted & RUMBLE_SET != 0 || last.1).then_some(last.0)
        };
        last.1 = still;
        if let Some(levels) = send {
            let mut rumbler = lock(&self.rumbler);
            for slot in 0..PADS {
                rumbler(slot, (levels >> 16) as u16, levels as u16);
            }
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Reads the host once; device callbacks run on the calling thread.
    fn poll(&self) {
        stats::poll_begins();
        let (pads, keys) = {
            let asked = Instant::now();
            let mut source = lock(&self.source);
            let wait = asked.elapsed();
            let mut pads: [_; PADS] = std::array::from_fn(|slot| source.pad(slot));
            // `LARP_TRAINER=1`: the host pads' buttons to Z-ROX's page, its menu's buttons held back while it is open.
            let held_by_trainer = menu_share::exchange(pads.iter().flatten().fold(0u32, |b, p| b | p.buttons));
            if held_by_trainer != 0 {
                for pad in pads.iter_mut().flatten() {
                    pad.buttons &= !held_by_trainer;
                }
            }
            let typed = Instant::now();
            let keys = source.keys();
            stats::poll_host(wait, typed.elapsed());
            (pads, keys)
        };
        stats::host_pads(&pads, now());
        #[cfg(feature = "diagnostics")]
        let keys = record_keys(keys);
        for pad in pads.iter().flatten() {
            padcursor::poll(pad);
        }
        // The pad's View button held for first person (`pad_first_person_hold`), before the keys' stand-in presses.
        let (pad, view_hold) = viewhold::poll(merged(&pads));
        let (mut pad, keys) = held_at_menu(menu_input(pad, perf_key(keys), view_hold));
        crate::benchfly::pad_hold(&mut pad.buttons, &mut pad.left_y, A); // LARP_DRIVE_BENCH's presses (off: one load)
        let read = pads.iter().flatten().fold(0.0, |m: f32, p| m.max(stick_peak(p)));
        let host = (pads.iter().flatten().count(), read, lastused::playstation_used(&pads));
        let events = self.state().poll(&self.devices, pad, keys, host);
        stats::polled();
        self.deliver(events);
    }

    /// Runs callbacks, never under our lock: they call back into us. One
    /// unregistered since the event was taken does not run, and
    /// `UnregisterCallback` waits for one that runs.
    fn deliver(&self, events: Vec<Event>) {
        let me = std::thread::current().id();
        for e in events {
            let r = e.registration;
            {
                let mut state = self.state();
                if !state.callbacks.iter().any(|c| c.token == r.token) {
                    continue;
                }
                state.running.push((r.token, me));
            }
            (r.callback)(
                r.token,
                r.context as *mut c_void,
                &self.devices[e.device],
                e.timestamp,
                e.current,
                e.previous,
            );
            let mut state = self.state();
            if let Some(i) = state.running.iter().position(|&x| x == (r.token, me)) {
                state.running.swap_remove(i);
            }
            self.returned.notify_all();
        }
    }

    fn index(&self, device: *const Device) -> Option<usize> {
        self.devices.iter().position(|d| std::ptr::eq(d, device))
    }
}

impl State {
    /// A poll's state for the two devices: `pad` the host's pads joined,
    /// `keys` the keyboard's.
    /// `host`: the host pads connected and their sticks' peak |axis| as read ([`StickLog`]), and
    /// whether the one pressing something is a PlayStation pad ([`lastused`]).
    fn poll(&mut self, devices: &[Device; DEVICES], pad: PadState, keys: Vec<KeyState>, host: (usize, f32, bool)) -> Vec<Event> {
        let now = now();
        let mut events = std::mem::take(&mut self.pending);
        // The title's menus and weapon wheel, read once a poll: the raw mouse packets (1000-8000 a
        // second) and this poll's own situation take them from here (`mouselook::menu_now`).
        crate::mouselook::refresh_ui_state();
        // The keyboard's and mouse's presses on the pad: from bindings.ini
        // when it is on (`mnk`), with a host pad or without; else the fixed
        // table's keys until a host pad has pressed something (with a pad
        // in the user's hands the keyboard is a keyboard).
        let typed = match mnk::sample(&keys, &mut self.taps) {
            Some(pad) => pad,
            None if HOST_PAD_USED.load(Ordering::Relaxed) => PadState::default(),
            None => fallback(&keys),
        };
        // A tap shorter than a title frame stays pressed until the title reads it (`taps`).
        let typed = self.taps.poll(typed, taps::on() && mnk::enabled(), now);
        // The input device used last, for the button prompts (`button_prompts = auto`): a new
        // press or a deliberate move of a host pad, or of the keyboard and mouse (`lastused`).
        let held: Vec<u8> = keys.iter().map(|k| k.virtual_key).collect();
        // bindings.ini's mouse moves the cursor, not raw input: its look past a quarter is travel too.
        let mnk_look = mnk::enabled() && typed.right_x.hypot(typed.right_y) > 0.25;
        let travel = crate::mouselook::take_travel().saturating_add(if mnk_look { lastused::MOUSE_COUNTS } else { 0 });
        match self.last_used.step(&pad, &held, lastused::mouse_buttons(), travel, now) {
            Some(lastused::Used::Keyboard) => {
                if larp_core::pad::note_input(true) {
                    tracing::debug!("input: the keyboard and mouse are the input used last (button prompts)");
                }
            }
            Some(lastused::Used::Pad) => {
                let changed = larp_core::pad::note_input(false);
                if larp_core::pad::note_pad(host.2) || changed {
                    tracing::debug!(playstation = host.2, "input: a pad is the input used last (button prompts)");
                }
            }
            None => {}
        }
        let given = with_keys(pad, &typed);
        if kbmwatch::stays() {
            kbmwatch::poll(&keys, &typed, now);
        }
        // Native input's sources stand in for the sticks in the game's mappings (`crate::native`):
        // with `LARP_KBM_STAYS` the sticks as given, so the mouse as the right stick (`mouse_mode =
        // stick`, Alt held, where the look hook does not run) and look keys reach them too.
        let sticks = if kbmwatch::stays() { &given } else { &pad };
        crate::native::set_pad_sticks([sticks.left_x, sticks.left_y, sticks.right_x, sticks.right_y]);
        // And the host pads' triggers, for the trigger entries whose second source the mouse
        // buttons took (`native_input::trigger_combo_source`; 1.3 RC4: R2 did not shoot).
        crate::native::set_pad_triggers([pad.left_trigger, pad.right_trigger]);
        // And the title's pad buttons (the stand-in's too: [tab_menu]'s keep_open holds the weapon wheel on LB), for
        // the button entries whose second source an action's keys took (`native_input::button_combo_source`).
        crate::native::set_pad_buttons(given.buttons);
        self.stick_log.poll(host.0, host.1, &pad, &given, &keys);
        self.trigger_log.poll(&pad, &typed, &given, now);
        self.update(devices, PAD, Some(Value::Pad(given)), now, &mut events);
        self.update(devices, KEYBOARD, Some(Value::Keys(keys)), now, &mut events);
        events
    }

    /// Records a device's state: a reading when it changed, callbacks when
    /// the device came or went.
    fn update(
        &mut self,
        devices: &[Device; DEVICES],
        index: usize,
        value: Option<Value>,
        now: u64,
        events: &mut Vec<Event>,
    ) {
        let slot = &mut self.slots[index];
        let was = slot.connected;
        slot.connected = value.is_some();
        if let Some(value) = value
            && (!was || slot.history.back().is_none_or(|r| r.value != value))
        {
            slot.sequence += 1;
            if matches!(value, Value::Pad(_)) {
                stats::changed(index, slot.sequence, now);
            }
            if slot.history.len() >= history_len() {
                slot.history.pop_front();
            }
            slot.history.push_back(Ref::new(Reading {
                vtable: &READING,
                refs: AtomicU32::new(1),
                device: &devices[index],
                sequence: slot.sequence,
                timestamp: now,
                value,
            }));
        }
        if was != slot.connected {
            tracing::debug!(device = index, connected = !was, "input device: connection changed");
            let (current, previous) = if was {
                (0, STATUS_CONNECTED)
            } else {
                (STATUS_CONNECTED, 0)
            };
            events.extend(
                self.callbacks
                    .iter()
                    .filter(|r| r.matches(devices, index) && r.status & STATUS_CONNECTED != 0)
                    .map(|r| r.event(index, now, current, previous)),
            );
        }
    }
}

/// The host's input: pads from SDL when it starts, else from XInput; the
/// keyboard either way.
fn host() -> Box<dyn Source> {
    match sdl::start() {
        Ok(sdl) => {
            let _ = HOST_SOURCE.set("SDL3");
            sdl
        }
        Err(why) => {
            let _ = HOST_SOURCE.set("XInput (PlayStation pads: larp's own reader)");
            tracing::warn!(
                "host pads: from XInput, and PlayStation pads from larp's own reader while XInput lists none (SDL3.dll beside larp.exe reads both together, with the DualSense's triggers): {why}"
            );
            Box::new(host::Host::default())
        }
    }
}

static HUB: LazyLock<&'static Hub> = LazyLock::new(|| Hub::start(script::wrap(host())));

type This = *const Object;
type Out = *mut *const c_void;

/// The DLL's only export (ordinal 1): the input object, static and shared.
pub extern "system" fn GameInputCreate(out: *mut This) -> HRESULT {
    tracing::debug!("GameInputCreate: called");
    larp_gpu::on_window_input(mnk::window_message);
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes room for a pointer.
    unsafe { out.write(&HUB.object) };
    S_OK
}

fn hub(this: This) -> &'static Hub {
    // SAFETY: `this` is a hub's object; hubs are never freed.
    unsafe { &*(*this).hub }
}

/// Clears a COM out pointer and returns `hr`.
fn fail(out: Out, hr: HRESULT) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null; the title passes room for a pointer.
        unsafe { out.write(std::ptr::null()) };
    }
    hr
}

/// Gives the title a reference to `reading`, or fails as with none.
fn hand(out: Out, reading: Option<&Ref>) -> HRESULT {
    match reading {
        _ if out.is_null() => E_INVALIDARG,
        Some(reading) => {
            // SAFETY: checked non-null; the title passes room for a pointer.
            unsafe { out.write(reading.share().cast()) };
            S_OK
        }
        None => fail(out, READING_NOT_FOUND),
    }
}

extern "system" fn no_interface(_: *const c_void, _iid: *const c_void, out: Out) -> HRESULT {
    tracing::warn!("input: QueryInterface not implemented");
    fail(out, E_NOINTERFACE)
}
/// The input object and devices live as long as the process.
extern "system" fn add_ref(_: *const c_void) -> u32 {
    1
}

extern "system" fn timestamp(_: This) -> u64 {
    stats::timestamp();
    now()
}

extern "system" fn current_reading(
    this: This,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    stats::call(stats::Call::Current, hub.index(device));
    let mut state = hub.state();
    let newest = |i: usize| {
        state.slots[i]
            .history
            .back()
            .filter(|r| r.kind() & kind != 0)
    };
    let found = if device.is_null() {
        (0..DEVICES)
            .filter(|&i| state.slots[i].connected)
            .filter_map(newest)
            .max_by_key(|r| r.timestamp)
    } else {
        match hub.index(device) {
            None => return fail(out, E_INVALIDARG),
            Some(i) if !state.slots[i].connected => return fail(out, DEVICE_DISCONNECTED),
            Some(i) => newest(i),
        }
    };
    tracing::trace!(
        kind = format_args!("{kind:#x}"),
        device = ?hub.index(device),
        sequence = found.map(|r| r.sequence),
        "input: current reading"
    );
    counted(&state, hub.index(device), found, true);
    let seen = found.and_then(|r| match r.value {
        Value::Pad(p) => Some(p),
        _ => None,
    });
    let result = hand(out, found);
    // The taps this reading showed are done (`taps`).
    if result == S_OK
        && let Some(pad) = seen
    {
        state.taps.read(pad);
    }
    result
}

/// Counts what a reading call on `device` answers (`stats`).
fn counted(state: &State, device: Option<usize>, found: Option<&Ref>, current: bool) {
    match found {
        Some(r) if matches!(r.value, Value::Pad(_)) => {
            // SAFETY: our readings name one of the hub's devices.
            let index = unsafe { (*r.device).index };
            let newest = state.slots[index].sequence;
            stats::pad_reading(index, r.sequence, r.timestamp, newest, current);
        }
        Some(_) => {}
        None => stats::failed(device, false),
    }
}

/// The reading after (`forward`) or before `reference` on its device.
fn relative(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
    forward: bool,
) -> HRESULT {
    if reference.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let hub = hub(this);
    // SAFETY: a reading we handed out and the title still holds.
    let reference = unsafe { &*reference };
    let call = if forward {
        stats::Call::Next
    } else {
        stats::Call::Previous
    };
    stats::call(call, hub.index(reference.device));
    // shortcut: with no device given only the reference's device is walked,
    // not every device's readings in time order; the title walks
    // only keyboard readings (one device) and the current pad's previous one.
    let Some(index) = hub.index(reference.device) else {
        return fail(out, E_INVALIDARG);
    };
    if !device.is_null() && !std::ptr::eq(device, reference.device) {
        return fail(out, E_INVALIDARG);
    }
    let state = hub.state();
    let history = &state.slots[index].history;
    if history
        .front()
        .is_none_or(|oldest| reference.sequence < oldest.sequence)
    {
        stats::failed(Some(index), true);
        return fail(out, REFERENCE_TOO_OLD);
    }
    let wanted = |r: &&Ref| r.kind() & kind != 0;
    let found = if forward {
        history
            .iter()
            .filter(|r| r.sequence > reference.sequence)
            .find(wanted)
    } else {
        history
            .iter()
            .rev()
            .filter(|r| r.sequence < reference.sequence)
            .find(wanted)
    };
    counted(&state, Some(index), found, false);
    hand(out, found)
}
extern "system" fn next_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, true)
}
extern "system" fn previous_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, false)
}
/// The device's reading at `time`, among those still kept.
extern "system" fn temporal_reading(
    this: This,
    time: u64,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    stats::call(stats::Call::Temporal, hub.index(device));
    let Some(index) = hub.index(device) else {
        return fail(out, E_INVALIDARG);
    };
    let state = hub.state();
    let history = &state.slots[index].history;
    let found = history.iter().rev().find(|r| r.timestamp <= time);
    counted(&state, Some(index), found, false);
    hand(out, found)
}

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

fn token(out: *mut u64) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)) };
    }
    S_OK
}

// shortcut: reading callbacks never run; the title registers none
// (it polls).
extern "system" fn register_reading(
    _: This,
    _device: *const c_void,
    _kind: u32,
    _threshold: f32,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    tracing::warn!("input: reading callbacks are never called");
    token(out)
}

/// Device callbacks run on our poll thread when a device comes or goes.
/// Enumeration reports the devices already there: blocking on the caller's
/// thread before we return (the title registers holding a lock its callback
/// takes again), asynchronous on the next poll.
extern "system" fn register_device(
    this: This,
    device: *const Device,
    kind: u32,
    status: u32,
    enumeration: u32,
    context: *mut c_void,
    callback: Option<DeviceCallback>,
    out: *mut u64,
) -> HRESULT {
    let Some(callback) = callback else {
        return E_INVALIDARG;
    };
    let hub = hub(this);
    let registration = Registration {
        token: NEXT_TOKEN.fetch_add(1, Ordering::Relaxed),
        device: device as usize,
        kind,
        status,
        context: context as usize,
        callback,
    };
    let mut found = Vec::new();
    {
        let mut state = hub.state();
        if enumeration != 0 && status & STATUS_CONNECTED != 0 {
            let now = now();
            found = (0..DEVICES)
                .filter(|&i| state.slots[i].connected && registration.matches(&hub.devices, i))
                .map(|i| registration.event(i, now, STATUS_CONNECTED, 0))
                .collect();
        }
        tracing::debug!(
            kind = format_args!("{kind:#x}"),
            enumeration,
            devices = found.len(),
            "input: device callback registered"
        );
        state.callbacks.push(registration);
        if enumeration == ASYNC_ENUMERATION {
            state.pending.append(&mut found);
        }
    }
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(registration.token) };
    }
    hub.deliver(found);
    S_OK
}
/// Guide button and keyboard layout callbacks: neither ever changes here.
extern "system" fn register_other(
    _: This,
    _device: *const c_void,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    token(out)
}

fn forget(this: This, token: u64) {
    let mut state = hub(this).state();
    state.callbacks.retain(|r| r.token != token);
    state.pending.retain(|e| e.registration.token != token);
}
extern "system" fn stop_callback(this: This, token: u64) {
    forget(this, token);
}
/// Stops the callback, then waits up to `timeout` µs for a call of it that
/// is running; false on time-out, or from inside that callback (it cannot
/// wait for itself), as documented. Either way it is never called again.
extern "system" fn unregister_callback(this: This, token: u64, timeout: u64) -> bool {
    forget(this, token);
    let hub = hub(this);
    let me = std::thread::current().id();
    let deadline = Instant::now().checked_add(Duration::from_micros(timeout));
    let mut state = hub.state();
    loop {
        let running = state.running.iter().filter(|r| r.0 == token);
        if running.clone().any(|r| r.1 == me) {
            return false;
        }
        if running.count() == 0 {
            return true;
        }
        state = match deadline {
            None => hub.returned.wait(state).unwrap_or_else(PoisonError::into_inner),
            Some(deadline) => {
                let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                    return false;
                };
                let waited = hub.returned.wait_timeout(state, left);
                waited.unwrap_or_else(PoisonError::into_inner).0
            }
        };
    }
}

/// Dispatcher and aggregate device: no title of ours asks for them.
extern "system" fn create_dispatcher(_: This, out: Out) -> HRESULT {
    tracing::warn!("input: dispatcher not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn create_aggregate(_: This, _kind: u32, out: Out) -> HRESULT {
    tracing::warn!("input: aggregate device not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn find_by_id(this: This, id: *const [u8; 32], out: Out) -> HRESULT {
    if id.is_null() || out.is_null() {
        return fail(out, E_INVALIDARG);
    }
    // SAFETY: checked non-null; the title passes a device id.
    let id = unsafe { &*id };
    match hub(this).devices.iter().find(|d| d.info.id == *id) {
        Some(device) => {
            // SAFETY: checked non-null.
            unsafe { out.write((device as *const Device).cast()) };
            S_OK
        }
        None => fail(out, DEVICE_NOT_FOUND),
    }
}
/// Lookup by object, platform handle or platform string: our devices have
/// none of these.
extern "system" fn find_device(_: This, _value: *const c_void, out: Out) -> HRESULT {
    fail(out, DEVICE_NOT_FOUND)
}
extern "system" fn enable_oem_device(
    _: This,
    _vendor: u16,
    _product: u16,
    _interface: u8,
    _collection: u8,
) -> HRESULT {
    S_OK
}
extern "system" fn set_focus_policy(_: This, _policy: u32) {}

static INPUT: Table<22> = Table([
    no_interface as *const (),        // 0x00
    add_ref as *const (),             // 0x08 AddRef
    add_ref as *const (),             // 0x10 Release
    timestamp as *const (),           // 0x18
    current_reading as *const (),     // 0x20
    next_reading as *const (),        // 0x28
    previous_reading as *const (),    // 0x30
    temporal_reading as *const (),    // 0x38
    register_reading as *const (),    // 0x40
    register_device as *const (),     // 0x48
    register_other as *const (),      // 0x50 guide button
    register_other as *const (),      // 0x58 keyboard layout
    stop_callback as *const (),       // 0x60
    unregister_callback as *const (), // 0x68
    create_dispatcher as *const (),   // 0x70
    create_aggregate as *const (),    // 0x78
    find_by_id as *const (),          // 0x80
    find_device as *const (),         // 0x88 by object
    find_device as *const (),         // 0x90 by platform handle
    find_device as *const (),         // 0x98 by platform string
    enable_oem_device as *const (),   // 0xa0
    set_focus_policy as *const (),    // 0xa8
]);

extern "system" fn device_info(this: *const Device) -> *const DeviceInfo {
    // SAFETY: one of our devices.
    unsafe { &(*this).info }
}
extern "system" fn device_status(this: *const Device) -> u32 {
    // SAFETY: one of our devices.
    let device = unsafe { &*this };
    if device.hub().state().slots[device.index].connected {
        STATUS_CONNECTED
    } else {
        0
    }
}
// The trigger levels go to a DualSense's adaptive triggers (`playstation`)
// and, through SDL, to the trigger motors of an Xbox One or Series pad
// (`sdl::trigger_levels`); XInput has none. The title sends trigger levels in slot 0x50.
extern "system" fn set_rumble(this: *const Device, params: *const [f32; 4]) {
    // SAFETY: one of our devices.
    let device = unsafe { &*this };
    if device.index != PAD {
        return;
    }
    let [low, high, left_trigger, right_trigger] = if params.is_null() {
        [0.0; 4]
    } else {
        // SAFETY: checked non-null; four motor levels.
        unsafe { *params }
    };
    if playstation::enabled() {
        playstation::set_levels(left_trigger, right_trigger);
        playstation::diag_rumble([low, high, left_trigger, right_trigger]);
    }
    sdl::trigger_levels(left_trigger, right_trigger);
    let speed = |level: f32| (level.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
    // The call returns at once, as the API's does: the levels are left for
    // the rumble thread, which sets the newest on the host. The title calls
    // this from its input update; the host's call can block, and under the
    // source's lock it held up the readings as well.
    let asked = Instant::now();
    let wanted = RUMBLE_SET | u64::from(speed(low)) << 16 | u64::from(speed(high));
    device.hub().rumble.store(wanted, Ordering::Relaxed);
    stats::rumble(asked.elapsed());
}

const RUMBLE_SET: u64 = 1 << 32;
extern "system" fn unsupported<const SLOT: usize>(_: *const c_void) -> HRESULT {
    tracing::warn!(
        slot = format_args!("{SLOT:#x}"),
        "input device: method not implemented"
    );
    E_NOTIMPL
}

static DEVICE: Table<21> = Table([
    no_interface as *const (),        // 0x00
    add_ref as *const (),             // 0x08 AddRef
    add_ref as *const (),             // 0x10 Release
    device_info as *const (),         // 0x18
    device_status as *const (),       // 0x20
    unsupported::<0x28> as *const (), // battery
    unsupported::<0x30> as *const (), // force feedback
    unsupported::<0x38> as *const (), //
    unsupported::<0x40> as *const (), //
    unsupported::<0x48> as *const (), // haptics
    set_rumble as *const (),          // 0x50
    unsupported::<0x58> as *const (), // input synchronization
    unsupported::<0x60> as *const (), //
    unsupported::<0x68> as *const (), // power off
    unsupported::<0x70> as *const (), // raw device access
    unsupported::<0x78> as *const (), //
    unsupported::<0x80> as *const (), //
    unsupported::<0x88> as *const (), //
    unsupported::<0x90> as *const (), //
    unsupported::<0x98> as *const (), //
    unsupported::<0xa0> as *const (), //
]);

fn reading<'a>(this: *const Reading) -> &'a Reading {
    // SAFETY: a reading we handed out and the title still holds.
    unsafe { &*this }
}
extern "system" fn reading_add_ref(this: *const Reading) -> u32 {
    reading(this).refs.fetch_add(1, Ordering::Relaxed) + 1
}
extern "system" fn reading_release(this: *const Reading) -> u32 {
    let left = reading(this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        // SAFETY: the last reference is gone; `Ref::new` boxed it.
        drop(unsafe { Box::from_raw(this.cast_mut()) });
    }
    left
}
extern "system" fn input_kind(this: *const Reading) -> u32 {
    reading(this).kind()
}
extern "system" fn sequence_number(this: *const Reading, kind: u32) -> u64 {
    let reading = reading(this);
    if reading.kind() & kind != 0 {
        reading.sequence
    } else {
        0
    }
}
extern "system" fn reading_timestamp(this: *const Reading) -> u64 {
    reading(this).timestamp
}
extern "system" fn reading_device(this: *const Reading, out: *mut *const Device) {
    if !out.is_null() {
        // SAFETY: checked non-null; devices need no reference.
        unsafe { out.write(reading(this).device) };
    }
}
extern "system" fn key_count(this: *const Reading) -> u32 {
    match &reading(this).value {
        Value::Keys(keys) => keys.len() as u32,
        Value::Pad(_) => 0,
    }
}
extern "system" fn key_state(this: *const Reading, count: u32, out: *mut KeyState) -> u32 {
    let Value::Keys(keys) = &reading(this).value else {
        return 0;
    };
    if out.is_null() {
        return 0;
    }
    let n = keys.len().min(count as usize);
    // SAFETY: the title passes room for `count` keys.
    unsafe { std::ptr::copy_nonoverlapping(keys.as_ptr(), out, n) };
    n as u32
}
extern "system" fn gamepad_state(this: *const Reading, out: *mut PadState) -> bool {
    match &reading(this).value {
        Value::Pad(state) if !out.is_null() => {
            // SAFETY: checked non-null.
            unsafe { out.write(*state) };
            true
        }
        _ => false,
    }
}
/// Kinds our devices do not have: no count, no state.
extern "system" fn nothing(_: *const c_void) -> usize {
    0
}

static READING: Table<25> = Table([
    no_interface as *const (),      // 0x00
    reading_add_ref as *const (),   // 0x08
    reading_release as *const (),   // 0x10
    input_kind as *const (),        // 0x18
    sequence_number as *const (),   // 0x20
    reading_timestamp as *const (), // 0x28
    reading_device as *const (),    // 0x30
    nothing as *const (),           // 0x38 raw report
    nothing as *const (),           // 0x40 controller axes, buttons, switches
    nothing as *const (),           // 0x48
    nothing as *const (),           // 0x50
    nothing as *const (),           // 0x58
    nothing as *const (),           // 0x60
    nothing as *const (),           // 0x68
    key_count as *const (),         // 0x70
    key_state as *const (),         // 0x78
    nothing as *const (),           // 0x80 mouse
    nothing as *const (),           // 0x88 touch
    nothing as *const (),           // 0x90
    nothing as *const (),           // 0x98 motion
    nothing as *const (),           // 0xa0 arcade stick
    nothing as *const (),           // 0xa8 flight stick
    gamepad_state as *const (),     // 0xb0
    nothing as *const (),           // 0xb8 racing wheel
    nothing as *const (),           // 0xc0 UI navigation
]);

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "gameinput",
        dlls: &["gameinput.dll"],
        // Titles import it by ordinal only.
        exports: vec![HleExport {
            name: "#1",
            address: GameInputCreate as *const () as usize,
        }],
    }
}

/// Host input: XInput pads, the keyboard while our process has focus.
mod host {
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
    };
    use windows_sys::Win32::UI::Input::XboxController::{
        XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK,
        XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
        XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB,
        XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_RIGHT_THUMB, XINPUT_GAMEPAD_START,
        XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE, XINPUT_VIBRATION, XInputGetState,
        XInputSetState,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    use super::*;

    /// Asking XInput about an empty slot is slow (up to 67 ms),
    /// so a thread of its own does it, this often
    /// ([`empty_slots`]); the poll thread asks only about slots with a pad.
    const EMPTY_SLOT_RECHECK: Duration = Duration::from_secs(1);
    /// Per host slot: a pad was there when it was last asked about.
    static CONNECTED: [std::sync::atomic::AtomicBool; PADS] = [const { std::sync::atomic::AtomicBool::new(false) }; PADS];
    /// A trigger pressed past this counts as down in the edge lines.
    const TRIGGER_DOWN: u8 = 128;

    /// Asks XInput about every slot that had no pad when last asked.
    fn empty_slots() {
        for (slot, connected) in CONNECTED.iter().enumerate() {
            if connected.load(Ordering::Relaxed) {
                continue;
            }
            let mut state = XINPUT_STATE::default();
            let asked = Instant::now();
            // SAFETY: room for the state.
            let found = unsafe { XInputGetState(slot as u32, &mut state) } == 0;
            stats::get_state(asked.elapsed(), false);
            if found {
                tracing::info!(slot, kind = "xinput", "host pads: connected (XInput): XInput controller {}", slot + 1);
            }
            connected.store(found, Ordering::Relaxed);
        }
    }

    /// The XInput slots with a pad now (`larp pads`); slow on empty slots.
    pub(super) fn xinput_slots() -> Vec<usize> {
        (0..PADS)
            .filter(|&slot| {
                let mut state = XINPUT_STATE::default();
                // SAFETY: room for the state.
                unsafe { XInputGetState(slot as u32, &mut state) == 0 }
            })
            .collect()
    }

    const BUTTONS: [(u16, u32); 14] = [
        (XINPUT_GAMEPAD_START, MENU),
        (XINPUT_GAMEPAD_BACK, VIEW),
        (XINPUT_GAMEPAD_A, A),
        (XINPUT_GAMEPAD_B, B),
        (XINPUT_GAMEPAD_X, X),
        (XINPUT_GAMEPAD_Y, Y),
        (XINPUT_GAMEPAD_DPAD_UP, UP),
        (XINPUT_GAMEPAD_DPAD_DOWN, DOWN),
        (XINPUT_GAMEPAD_DPAD_LEFT, LEFT),
        (XINPUT_GAMEPAD_DPAD_RIGHT, RIGHT),
        (XINPUT_GAMEPAD_LEFT_SHOULDER, LEFT_SHOULDER),
        (XINPUT_GAMEPAD_RIGHT_SHOULDER, RIGHT_SHOULDER),
        (XINPUT_GAMEPAD_LEFT_THUMB, LEFT_STICK),
        (XINPUT_GAMEPAD_RIGHT_THUMB, RIGHT_STICK),
    ];

    /// Raw values, no dead zone: titles apply their own.
    pub(super) fn convert(pad: &XINPUT_GAMEPAD) -> PadState {
        let stick = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
        PadState {
            buttons: BUTTONS
                .iter()
                .filter(|(host, _)| pad.wButtons & host != 0)
                .fold(0, |all, (_, bit)| all | bit),
            left_trigger: f32::from(pad.bLeftTrigger) / 255.0,
            right_trigger: f32::from(pad.bRightTrigger) / 255.0,
            left_x: stick(pad.sThumbLX),
            left_y: stick(pad.sThumbLY),
            right_x: stick(pad.sThumbRX),
            right_y: stick(pad.sThumbRY),
        }
    }

    /// Our button bits as XInput's.
    pub(super) fn xinput_buttons(buttons: u32) -> u16 {
        BUTTONS.iter().filter(|(_, bit)| buttons & bit != 0).fold(0, |all, (host, _)| all | host)
    }

    /// Native PlayStation HID pad IDs currently assigned to each slot.
    static PS_SLOT_IDS: [AtomicU64; PADS] = [const { AtomicU64::new(u64::MAX) }; PADS];

    #[derive(Default)]
    pub(super) struct Host {
        packets: Packets,
        ps_cache: Vec<(u64, PadState)>,
    }

    impl Source for Host {
        fn pad(&mut self, slot: usize) -> Option<PadState> {
            // The slots are asked about once here, so that the first poll
            // sees the pads there are, then by a thread of their own.
            static EMPTY: std::sync::Once = std::sync::Once::new();
            EMPTY.call_once(|| {
                empty_slots();
                std::thread::spawn(|| {
                    larp_tracy::thread_name("gameinput: empty slots");
                    loop {
                        std::thread::sleep(EMPTY_SLOT_RECHECK);
                        empty_slots();
                    }
                });
            });
            if slot == 0 {
                self.ps_cache = if super::playstation::mode() == super::playstation::Mode::Off {
                    Vec::new()
                } else {
                    super::playstation::pads()
                };
            }
            if CONNECTED[slot].load(Ordering::Relaxed) {
                let mut state = XINPUT_STATE::default();
                let asked = Instant::now();
                // SAFETY: room for the state.
                let failed = unsafe { XInputGetState(slot as u32, &mut state) } != 0;
                stats::get_state(asked.elapsed(), !failed);
                if !failed {
                    PS_SLOT_IDS[slot].store(u64::MAX, Ordering::Relaxed);
                    let down = u32::from(state.Gamepad.wButtons)
                        | (u32::from(state.Gamepad.bLeftTrigger >= TRIGGER_DOWN) << 16)
                        | (u32::from(state.Gamepad.bRightTrigger >= TRIGGER_DOWN) << 17);
                    let pad = convert(&state.Gamepad);
                    self.packets.read(slot, state.dwPacketNumber, down, &pad);
                    super::lastused::note_slot(slot, false);
                    return Some(pad);
                }
                CONNECTED[slot].store(false, Ordering::Relaxed);
                tracing::info!(slot, kind = "xinput", "host pads: disconnected (XInput): XInput controller {}", slot + 1);
                self.packets.gone(slot);
            }
            // Fall back to native PlayStation HID pads (DualSense / DualShock 4) in empty slots.
            let empty_before = (0..slot)
                .filter(|&i| !CONNECTED[i].load(Ordering::Relaxed))
                .count();
            if let Some(&(ps_id, ps_pad)) = self.ps_cache.get(empty_before) {
                PS_SLOT_IDS[slot].store(ps_id, Ordering::Relaxed);
                super::lastused::note_slot(slot, true);
                return Some(ps_pad);
            }
            PS_SLOT_IDS[slot].store(u64::MAX, Ordering::Relaxed);
            None
        }

        fn keys(&mut self) -> Vec<KeyState> {
            keys()
        }

        fn rumbler(&self) -> Rumbler {
            Box::new(|slot, low, high| {
                let ps_id = PS_SLOT_IDS[slot].load(Ordering::Relaxed);
                if ps_id != u64::MAX {
                    super::playstation::rumble(ps_id, low, high);
                    return;
                }
                // Every slot is asked to rumble; XInput is slow on an empty one.
                if !CONNECTED[slot].load(Ordering::Relaxed) {
                    return;
                }
                let speeds = XINPUT_VIBRATION {
                    wLeftMotorSpeed: low,
                    wRightMotorSpeed: high,
                };
                let asked = Instant::now();
                // SAFETY: a valid vibration; an empty slot just fails.
                unsafe { XInputSetState(slot as u32, &speeds) };
                stats::set_state(asked.elapsed());
            })
        }
    }

    /// Keys held down while our process has focus, none without it.
    pub(super) fn keys() -> Vec<KeyState> {
        let mut down = Vec::new();
        if focused() {
            // Left/right modifier keys only, as devices report them; no
            // mouse buttons (below 0x08), no pad keys ([`super::pad_key`]).
            let held: Vec<u8> = (0x08..=0xFE_u8)
                .filter(|&vk| !(0x10..=0x12).contains(&vk) && !super::pad_key(vk) && !down.contains(&vk))
                // SAFETY: plain queries.
                .filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0)
                .collect();
            down.extend(held);
        }
        down.into_iter()
            .map(|vk| KeyState {
                // SAFETY: plain query.
                scan_code: native_scan(vk, unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC_EX) }),
                virtual_key: vk,
                // shortcut: no characters (code point 0);
                // the title reads scan codes and virtual keys only.
                ..Default::default()
            })
            .collect()
    }

    /// With native keyboard and mouse (`crate::native`, where the title reads the keyboard
    /// itself) the extended keys' scan codes (0xE0xx): `MapVirtualKeyW(.., MAPVK_VK_TO_VSC_EX)`
    /// can leave the 0xE0 off, and the title then took the arrows, Page Up / Down, Home, End,
    /// Insert and Delete for the numpad keys of the same code. From FiveNine's truekeys larp
    /// patch (native-truekeys, MIT).
    fn native_scan(vk: u8, mapped: u32) -> u32 {
        if crate::native::enabled() { extended_scan(vk, mapped) } else { mapped }
    }

    pub(super) fn extended_scan(vk: u8, mapped: u32) -> u32 {
        let code = match vk {
            0x21 => 0xE049, // Page Up
            0x22 => 0xE051, // Page Down
            0x23 => 0xE04F, // End
            0x24 => 0xE047, // Home
            0x25 => 0xE04B, // Left
            0x26 => 0xE048, // Up
            0x27 => 0xE04D, // Right
            0x28 => 0xE050, // Down
            0x2D => 0xE052, // Insert
            0x2E => 0xE053, // Delete
            0x5B => 0xE05B, // left Windows
            0x5C => 0xE05C, // right Windows
            0x5D => 0xE05D, // menu
            0x6F => 0xE035, // numpad /
            0xA3 => 0xE01D, // right Ctrl
            0xA5 => 0xE038, // right Alt
            _ => return mapped,
        };
        if mapped & 0xFF00 == 0 { code } else { mapped }
    }

    #[cfg(test)]
    #[test]
    fn the_arrows_are_extended_keys() {
        assert_eq!(extended_scan(0x26, 0x48), 0xE048);
        assert_eq!(extended_scan(0x26, 0xE048), 0xE048);
        assert_eq!(extended_scan(b'W', 0x11), 0x11);
    }

    /// The foreground window is one of ours (the title's or our fallback).
    pub(super) fn focused() -> bool {
        let mut process = 0;
        // SAFETY: plain queries; a null window gives process 0.
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
            process == GetCurrentProcessId()
        }
    }

}

#[cfg(test)]
mod first_person_key_tests {
    use super::first_person_key_of;

    #[test]
    fn f7_unless_the_variable_names_another_key_or_none() {
        assert_eq!(first_person_key_of(None), Some(0x76));
        assert_eq!(first_person_key_of(Some("F8")), Some(0x77));
        assert_eq!(first_person_key_of(Some(" f12 ")), Some(0x7B));
        assert_eq!(first_person_key_of(Some("v")), Some(b'V'));
        assert_eq!(first_person_key_of(Some("off")), None);
        assert_eq!(first_person_key_of(Some("F13")), None);
    }
}

#[cfg(test)]
mod taken_tests {
    use super::{PadState, taken_by_pad, with_stick};

    #[test]
    fn a_pad_takes_control_on_a_new_press_or_a_full_push_only() {
        let rest = with_stick(0, &PadState::default());
        assert!(!taken_by_pad(rest, rest));
        assert!(taken_by_pad(rest, with_stick(0x1000, &PadState::default()))); // A newly down
        assert!(!taken_by_pad(0x1000, 0x1000)); // still held: no new press
        let drift = with_stick(0, &PadState { right_x: 0.3, ..PadState::default() });
        assert!(!taken_by_pad(rest, drift)); // a drifting stick does not take the mouse away
        let push = with_stick(0, &PadState { left_y: -0.8, ..PadState::default() });
        assert!(taken_by_pad(rest, push)); // pushed past half way
        // Held there while the keyboard took control back: it stays with the keyboard.
        assert!(!taken_by_pad(push, push));
        assert!(taken_by_pad(drift, push)); // back to rest and pushed again
    }
}

/// `LARP_TRAINER=1` (off by default): a page shared with a mod menu running inside the title
/// (the Z-ROX trainer). The host pads' buttons are published there, and while the menu says it is
/// open, the buttons that drive it (D-pad, A, B, LB, RB) are held back from the title, so they
/// move the menu and not the game. The menu writes a heartbeat; one that stops (the menu gone)
/// ends the hold within a second. Without the switch no page is mapped and nothing changes.
/// Keyboard and mouse are not touched.
///
/// From gamingwithhomie/larp dfb445b01 (gamingwithhomie), ported there from Darner / Zettrox's
/// `cgbj-controller-hold.patch` (Z-ROX), GPL-3.0.
mod menu_share {
    use super::{A, B, DOWN, LEFT, LEFT_SHOULDER, RIGHT, RIGHT_SHOULDER, UP};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{LazyLock, Mutex};
    use std::time::{Duration, Instant};

    /// "ZROX" in the address, 64 KiB aligned; the menu looks for the page here.
    const ADDRESS: usize = 0x5A52_4F58_0000;
    const MAGIC: u32 = 0x5A52_4F58;
    const MENU_BUTTONS: u32 = UP | DOWN | LEFT | RIGHT | A | B | LEFT_SHOULDER | RIGHT_SHOULDER;

    #[repr(C)]
    struct Page {
        magic: AtomicU32,
        version: AtomicU32,
        buttons: AtomicU32,
        menu_open: AtomicU32,
        heartbeat: AtomicU32,
    }

    static PAGE: LazyLock<Option<&'static Page>> = LazyLock::new(|| {
        // trimmed: cmd keeps the space in `set LARP_TRAINER=1 && larp ...`
        let on = ["LARP_TRAINER", "DARNER_TRAINER"]
            .iter()
            .any(|v| std::env::var(v).is_ok_and(|v| v.trim() == "1"));
        if on { map() } else { None }
    });
    static BEAT: Mutex<(u32, Option<Instant>)> = Mutex::new((0, None));

    fn map() -> Option<&'static Page> {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        // SAFETY: a fresh committed page at a fixed address, or null if it is taken.
        let at = unsafe { VirtualAlloc(ADDRESS as *const _, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
        if at as usize != ADDRESS {
            tracing::info!("trainer menu page not mapped (address taken)");
            return None;
        }
        // SAFETY: committed, zeroed, ours for the process' life; only atomics live there.
        let page = unsafe { &*(at as *const Page) };
        page.version.store(1, Ordering::Relaxed);
        page.magic.store(MAGIC, Ordering::Release);
        tracing::info!("trainer menu page mapped (LARP_TRAINER=1)");
        Some(page)
    }

    /// Publishes the host pads' `buttons`; returns the buttons to hold back from the title.
    pub(super) fn exchange(buttons: u32) -> u32 {
        let Some(page) = *PAGE else { return 0 };
        page.buttons.store(buttons, Ordering::Release);
        if page.menu_open.load(Ordering::Acquire) != 1 {
            return 0;
        }
        let beat = page.heartbeat.load(Ordering::Acquire);
        let mut last = BEAT.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if last.0 != beat || last.1.is_none() {
            *last = (beat, Some(now));
        }
        if last.1.is_some_and(|t| now.duration_since(t) > Duration::from_secs(1)) {
            return 0;
        }
        MENU_BUTTONS
    }
}

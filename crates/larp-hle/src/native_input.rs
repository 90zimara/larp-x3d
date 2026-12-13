//! Ported from Night6767/native-truekeys (`Night6767/src/native_input.rs`, MIT
//! licence, (c) 2026 the truekeys contributors: Night6767, on FiveNine's truekeys),
//! for larp-dilih 1.2.4: kept as it was written and tested on this build, with only
//! the glue changed (`larp_hle::` paths, the map's state from `crate::mouselook`, the
//! bindings file from [`crate::native::bindings_path`]). Off unless
//! `LARP_NATIVE_INPUT=1`.
//!
//! Native keyboard and mouse (`LARP_NATIVE_INPUT=1`): the game's own input
//! system reads keys and mouse buttons as what they are, not as a pretend
//! controller. Researched in the larp tree of the "New launcher" (see
//! DEV-NOTES-native-input-CLEAN.txt):
//!
//! 1. The control system (`0xab77b90`) is subscribed to the keyboard/mouse
//!    device (input registry slot 0) with the game's own `0x41c9310(0)`.
//! 2. Every mapping whose source set holds a bound pad button gets its OWN
//!    copy of the set with the button's keys added (`{key, 0xf000, mode}`;
//!    stick axes `{positive key, negative key, mode}`) and a per-entry state
//!    array of the same length, from the game's allocator. Where the game lists
//!    a mapping under the pad button, it is listed under the keys too.
//! 3. Mouse buttons are fed as the device's own sources 0x1000.. through its
//!    set-source `0xa75a50`.
//! The stand-in pad (`larp_hle::modules::gameinput`) then leaves out what is
//! native (`larp_hle::native`). All of it runs on the game's per-frame input
//! update (`0x2232ff0`) thread, under the control system's lock.

#![allow(clippy::all, clippy::pedantic, dead_code, unused)]

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

/// The one build these addresses are for.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
static BASE: AtomicUsize = AtomicUsize::new(0);
/// The per-frame input update (`0x142232ff0`), on the game's update thread.
const INPUT_UPDATE: usize = 0x223_2ff0;
const INPUT_UPDATE_ENTRY: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x48];

/// Places native input when `LARP_NATIVE_INPUT=1` and the title is the build it knows.
pub fn install(hash: &str, base: usize) {
    if !crate::native::enabled() {
        return;
    }
    if !hash.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("native input: written for build {BUILD}, this is {hash}; not placed");
        return;
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: the mapped title's code bytes.
    if unsafe { std::slice::from_raw_parts((base + SUBSCRIBE) as *const u8, 4) } != SUBSCRIBE_ENTRY {
        tracing::warn!("native input: 0x41c9310 is not the expected function; not placed");
        return;
    }
    if native_bindings().is_empty() {
        return;
    }
    // SAFETY: this build; 6 whole instructions: push rsi, push rdi, sub rsp,0x48.
    match unsafe { larp_loader::callhook::hook_entry(base + INPUT_UPDATE, &INPUT_UPDATE_ENTRY, input_update) } {
        Ok(()) => {
            tracing::info!("native input: on (keyboard subscribed and bound each frame on the input update)");
            install_menu_pointer(base);
            install_reads_probe(base);
            weapon_slots::install(base);
        }
        Err(e) => tracing::warn!(error = %e, "native input: input update not hooked; off"),
    }
}

unsafe extern "C" fn input_update(_regs: *mut larp_loader::callhook::Regs) {
    subscribe_keyboard();
    if KBM_SUBSCRIBED.load(Ordering::Relaxed) {
        feed_mouse_buttons();
        if analog_movement() {
            feed_movement();
        }
        feed_wheel();
        feed_axes();
        feed_key_values();
        feed_combos();
        feed_action_buttons();
        feed_cursor();
        feed_menu_scroll();
        weapon_slots::tick();
        press_log();
        // F7: the read-only binding report (`dump`).
        static F7: AtomicBool = AtomicBool::new(false);
        // SAFETY: a plain query.
        let f7 = our_window_in_front() && unsafe { GetAsyncKeyState(0x76) } < 0;
        if f7 && !F7.swap(true, Ordering::Relaxed) {
            dump();
            name_scan_start();
            hover_dump_ask();
            if crate::native::mouse_captured() {
                camera_dump();
                weapon_slots::dump_inventory();
            }
        } else if !f7 {
            F7.store(false, Ordering::Relaxed);
        }
        if BIND_FRAME.fetch_add(1, Ordering::Relaxed) % 10 == 0 {
            bind_keyboard();
        }
    }
}

const CONTROLS_COUNT: usize = 0xab7_7bd4;
const CONTROL_SIZE: usize = 0x160;
const SOURCES_CAP: usize = 0xab7_7e80;

/// Copies `len` bytes at `at` of this process, or `None`.
fn copy(at: u64, len: usize) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if at < 0x1_0000 || (at >> 47) != 0 || len == 0 || len > (64 << 20) {
        return None;
    }
    let mut buf = vec![0u8; len];
    let mut done = 0usize;
    // SAFETY: a copy of our own process's memory into our buffer; a missing
    // page makes the call fail.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, buf.as_mut_ptr().cast(), len, &mut done) };
    (ok != 0 && done == len).then_some(buf)
}

fn rd_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn rd_u64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}



/// Bind mode (upstream's `LARP_CAMERA_PROBE=bind`; this port reads no
/// `LARP_CAMERA_PROBE`): subscribe mode, plus NATIVE KEYBOARD
/// BINDINGS. Every 60 frames, on the game's input-update thread, under the
/// control system's lock: every mapping's SOURCE SET (mapping+0x10: {cap,
/// count, ptr to 12-byte entries {source, second, mode}}, shared between
/// mappings) that holds a pad button source gets that button's keys from
/// `bindings.ini` as more entries {VK, 0xf000, same mode}, in a new buffer
/// from the game's own allocator. Active mappings (+0x41 = 1) are also listed
/// under each key's source record at once, as the game's context activation
/// (`0x1d67c0`) does with `0x1d69d0`; inactive ones get listed by the game
/// when their context activates. Buttons only (no sticks or triggers).
static BIND_FRAME: AtomicU64 = AtomicU64::new(0);
const SYSTEM_LOCK: usize = 0xab7_7b98;
const LOCK_FN: usize = 0x4b40;
const UNLOCK_FN: usize = 0x4d9_dab0;
const GAME_ALLOC: usize = 0x4d9_c140;
const MAP_FIND_INSERT: usize = 0x509_1ff0;
const LIST_APPEND: usize = 0x1d6_9d0;
/// No second source.
const NO_SOURCE: u32 = 0xf000;
/// The pad buttons and their sources: GameInput bit (what larp's stand-in pad
/// sets, for the emulation mask), source id, bindings.ini name. The pad object's
/// +0x30 word that `0x323930` turns into sources holds RAGE ioPad bits, NOT
/// GameInput bits: L2 0x1, R2 0x2, L1 0x4 -> 0x3008, R1 0x8 -> 0x300b, Y 0x10 ->
/// 0x3004, B 0x20 -> 0x3005, A 0x40 -> 0x3006, X 0x80 -> 0x3007, Select 0x100 ->
/// 0x300e, L3 0x200 -> 0x300a, R3 0x400 -> 0x300d, Start 0x800 -> 0x300f, Up
/// 0x1000 -> 0x3000, Right 0x2000 -> 0x3001, Down 0x4000 -> 0x3002, Left 0x8000
/// -> 0x3003 (bind test 7: Q bound as RB acted as Start, E as Y acted as B with
/// the GameInput reading). The L2/R2 bits (0x323c10) are the triggers' digital side.
const NATIVE_PAD: [(u32, u32, &str); 14] = [
    (0x4, 0x3006, "A"),
    (0x8, 0x3005, "B"),
    (0x10, 0x3007, "X"),
    (0x20, 0x3004, "Y"),
    (0x40, 0x3000, "DpadUp"),
    (0x80, 0x3002, "DpadDown"),
    (0x100, 0x3003, "DpadLeft"),
    (0x200, 0x3001, "DpadRight"),
    (0x400, 0x3008, "LB"),
    (0x800, 0x300b, "RB"),
    (0x1000, 0x300a, "LS"),
    (0x2000, 0x300d, "RS"),
    (0x1, 0x300f, "Menu"),
    (0x2, 0x300e, "View"),
];

/// Keyboard source ids (virtual-key codes as the keyboard device reports them:
/// left/right Shift, Ctrl, Alt apart) for one key name of bindings.ini; mouse
/// buttons and the wheel give none (not keyboard sources).
fn key_sources(name: &str) -> Vec<u32> {
    let n = name.trim().to_ascii_uppercase();
    if n.len() == 1 && n.as_bytes()[0].is_ascii_alphanumeric() {
        return vec![u32::from(n.as_bytes()[0])];
    }
    if let Some(hex) = n.strip_prefix("0X") {
        return u32::from_str_radix(hex, 16).ok().filter(|v| *v > 6 && *v < 255).into_iter().collect();
    }
    // 22f: Numpad0..Numpad9 (VK_NUMPAD0 0x60 ..; NumLock on).
    if let Some(d) = n.strip_prefix("NUMPAD").and_then(|d| d.parse::<u32>().ok()).filter(|d| *d <= 9) {
        return vec![0x60 + d];
    }
    match n.as_str() {
        "BACKSPACE" => vec![0x08],
        "TAB" => vec![0x09],
        "ENTER" => vec![0x0d],
        "SHIFT" => vec![0xa0, 0xa1],
        "CTRL" => vec![0xa2, 0xa3],
        "ALT" => vec![0xa4, 0xa5],
        "ESC" => vec![0x1b],
        "SPACE" => vec![0x20],
        "LEFT" => vec![0x25],
        "UP" => vec![0x26],
        "RIGHT" => vec![0x27],
        "DOWN" => vec![0x28],
        "MOUSE1" => vec![0x1000],
        "MOUSE2" => vec![0x1001],
        "MOUSE3" => vec![0x1002],
        "MOUSE4" => vec![0x1003],
        "MOUSE5" => vec![0x1004],
        // 21m: the scroll wheel as two virtual keys (codes Windows leaves unassigned), held for a
        // short pulse per notch in menus; bind them by action name (INPUT_FRONTEND_UP = WheelUp).
        "WHEELUP" => vec![WHEEL_UP_VK],
        "WHEELDOWN" => vec![WHEEL_DOWN_VK],
        _ => Vec::new(),
    }
}

/// (pad source, GameInput bit, keyboard sources) from `LARP_NATIVE_BINDINGS`.
/// Pad source -> (mask bit, entries to add as (first, second) sources). A
/// button or trigger gets (key, none) per key; a stick axis gets one (positive
/// key, negative key) pair: the game's two-source entry is first - second
/// (`0x41c26d0`). Mouse buttons are the KBM device's sources 0x1000.. (fed by
/// [`feed_mouse_buttons`]).
type Native = (u32, u32, Vec<(u32, u32)>);
/// The triggers (analog sources) and the left stick's axes.
const LT_SOURCE: u32 = 0x3009;
const RT_SOURCE: u32 = 0x300c;
const LEFT_X: u32 = 0x3010;
const LEFT_Y: u32 = 0x3011;
const RIGHT_X: u32 = 0x3012;
const RIGHT_Y: u32 = 0x3013;
/// The weapon wheel's pointing: the mouse while the wheel key is held, as two more
/// analog sources of the KBM device (bound as second sources of the right stick).
const WHEEL_X: u32 = 0x2004;
const WHEEL_Y: u32 = 0x2005;
static WHEEL_STATE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// The movement keys' stick, as two analog sources of the KBM device (its
/// mouse-axis ids, which this build's device update only ever feeds 0, and
/// only on a change of its own state, so these values stay ours).
const MOVE_X: u32 = 0x2000;
const MOVE_Y: u32 = 0x2001;
/// Up, down, left, right keys (virtual keys; 0 none), from bindings.ini.
static MOVE_KEYS: OnceLock<[u32; 4]> = OnceLock::new();
static MOVE_STATE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

/// Each frame: the movement keys as the stick, x = right - left, y = down - up
/// (this game's stick Y is + down: native test 2, W as +1 walked backwards),
/// sent through the KBM device's set-source as analog values (flags 3), while
/// the game's window is in front.
fn feed_movement() {
    let Some(&[up, down, left, right]) = MOVE_KEYS.get() else { return };
    if up == 0 {
        return;
    }
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the game's own function at its address in this build.
    let set: extern "win64" fn(usize, *mut f32, u32, *const u32, f32) = unsafe { std::mem::transmute(base + KBM_SET_SOURCE) };
    let front = our_window_in_front();
    // SAFETY: plain queries.
    let held = |vk: u32| front && unsafe { GetAsyncKeyState(vk as i32) } < 0;
    let axis = |plus: u32, minus: u32| f32::from(u8::from(held(plus))) - f32::from(u8::from(held(minus)));
    let keys = [axis(right, left), axis(down, up)];
    // No movement key held: the pad's left stick, whose entries these sources took over.
    let values = if keys != [0.0; 2] { keys } else { crate::native::pad_stick(false) };
    for (n, (&source, value)) in [MOVE_X, MOVE_Y].iter().zip(values).enumerate() {
        let mut state = f32::from_bits(MOVE_STATE[n].load(Ordering::Relaxed));
        if state == value {
            continue;
        }
        let flags: u32 = 3;
        set(base + KBM_DEVICE, &mut state, source, &flags, value);
        MOVE_STATE[n].store(value.to_bits(), Ordering::Relaxed);
    }
}

/// 22f: per-action stick axes. A bindings line "Axis INPUT_<NAME> = <plus key>, <minus key>"
/// gives that action's left-stick entries their own signed source (plus = stick right / down,
/// like D / S) instead of the WASD movement source, e.g. aircraft pitch / roll on the numpad.
/// (action hash, plus vk, minus vk, source 0x2020 + n); one source per key pair.
const AXIS_BASE: u32 = 0x2020;
const AXIS_MAX: usize = 16;
static AXIS_STATE: [AtomicU32; AXIS_MAX] = [const { AtomicU32::new(0) }; AXIS_MAX];
/// 22m: per axis source, the right-stick axis it replaced (0 none / left, 1 X, 2 Y): with no key
/// held, such an axis carries the mouse pointing's value (while pointing is on).
static AXIS_RIGHT: [AtomicU8; AXIS_MAX] = [const { AtomicU8::new(0) }; AXIS_MAX];
/// Per axis source, the pad stick axis it took over (0 none; 1 left x, 2 left y, 3 right x,
/// 4 right y): with no key held it carries that axis of the pad (the last mapping's, if several).
static AXIS_STICK: [AtomicU8; AXIS_MAX] = [const { AtomicU8::new(0) }; AXIS_MAX];
/// The mouse pointing's stick values fed last (x, y as the game reads them; 0 when off).
static POINT_FED: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

fn axis_bindings() -> &'static [(u32, u32, u32, u32)] {
    static A: OnceLock<Vec<(u32, u32, u32, u32)>> = OnceLock::new();
    A.get_or_init(|| {
        let Some(path) = crate::native::bindings_path() else { return Vec::new() };
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut out: Vec<(u32, u32, u32, u32)> = Vec::new();
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        for line in text.lines() {
            let line = line.split(['#', ';']).next().unwrap_or("").trim();
            let Some((name, keys)) = line.split_once('=') else { continue };
            let mut words = name.split_whitespace();
            let (Some(kw), Some(action), None) = (words.next(), words.next(), words.next()) else { continue };
            if !kw.eq_ignore_ascii_case("AXIS") || !action.to_ascii_uppercase().starts_with("INPUT_") {
                continue;
            }
            let vks: Vec<u32> = keys.split(',').map(|k| key_sources(k).first().copied().map_or(0, source_vk)).collect();
            let (Some(&plus), Some(&minus)) = (vks.first(), vks.get(1)) else { continue };
            if plus == 0 || minus == 0 {
                tracing::warn!(line, "native input: axis line needs two keys (plus, minus); skipped");
                continue;
            }
            let n = pairs.iter().position(|p| *p == (plus, minus)).unwrap_or_else(|| {
                pairs.push((plus, minus));
                pairs.len() - 1
            });
            if n >= AXIS_MAX {
                continue;
            }
            out.push((action_hash(action), plus, minus, AXIS_BASE + n as u32));
        }
        let txt: Vec<String> = out.iter().map(|(h, p, m, s)| format!("{h:#010x} +{p:#x} -{m:#x} -> {s:#x}")).collect();
        tracing::info!(axes = %txt.join("; "), "native input: per-action stick axes");
        out
    })
}

fn axis_source_for(hash: u32) -> Option<u32> {
    axis_bindings().iter().find(|a| a.0 == hash).map(|a| a.3)
}

/// Each frame: every per-action axis as plus - minus (analog, flags 3), while in front.
fn feed_axes() {
    let axes = axis_bindings();
    if axes.is_empty() {
        return;
    }
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the game's own function at its address in this build.
    let set: extern "win64" fn(usize, *mut f32, u32, *const u32, f32) = unsafe { std::mem::transmute(base + KBM_SET_SOURCE) };
    let front = our_window_in_front();
    // SAFETY: plain queries.
    let held = |vk: u32| front && unsafe { GetAsyncKeyState(vk as i32) } < 0;
    let mut done: Vec<u32> = Vec::new();
    for &(_, plus, minus, source) in axes {
        if done.contains(&source) {
            continue;
        }
        done.push(source);
        let n = (source - AXIS_BASE) as usize;
        let mut value = f32::from(u8::from(held(plus))) - f32::from(u8::from(held(minus)));
        let right = AXIS_RIGHT[n].load(Ordering::Relaxed);
        if value == 0.0 && right != 0 {
            value = f32::from_bits(POINT_FED[usize::from(right - 1)].load(Ordering::Relaxed));
        }
        // Still nothing: the pad stick axis this source took over (issue 240).
        let stick = AXIS_STICK[n].load(Ordering::Relaxed);
        if value == 0.0 && stick != 0 {
            value = crate::native::pad_stick(stick > 2)[usize::from(stick + 1) % 2];
        }
        let mut state = f32::from_bits(AXIS_STATE[n].load(Ordering::Relaxed));
        if state == value {
            continue;
        }
        let flags: u32 = 3;
        set(base + KBM_DEVICE, &mut state, source, &flags, value);
        AXIS_STATE[n].store(value.to_bits(), Ordering::Relaxed);
    }
}

/// Whether the window in front belongs to this process (the game's).
fn our_window_in_front() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: plain queries.
    unsafe {
        let window = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, &mut pid);
        !window.is_null() && pid == windows_sys::Win32::System::Threading::GetCurrentProcessId()
    }
}

fn native_bindings() -> &'static [Native] {
    static B: OnceLock<Vec<Native>> = OnceLock::new();
    B.get_or_init(|| {
        let Some(path) = crate::native::bindings_path() else {
            tracing::warn!("native input: native_input needs native_bindings in options.ini; nothing bound");
            return Vec::new();
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut out: Vec<Native> = Vec::new();
        let mut moves: [Option<u32>; 4] = [None; 4]; // up, down, left, right: first key
        for line in text.lines() {
            let line = line.split(['#', ';']).next().unwrap_or("").trim();
            let Some((name, keys)) = line.split_once('=') else { continue };
            let name = name.trim();
            let srcs: Vec<u32> = keys.split(',').flat_map(key_sources).collect();
            if srcs.is_empty() {
                continue;
            }
            if let Some(d) = ["MoveUp", "MoveDown", "MoveLeft", "MoveRight"].iter().position(|n| n.eq_ignore_ascii_case(name)) {
                moves[d] = Some(srcs[0]);
                continue;
            }
            let target = if name.eq_ignore_ascii_case("LT") {
                Some((crate::native::NATIVE_LT, LT_SOURCE))
            } else if name.eq_ignore_ascii_case("RT") {
                Some((crate::native::NATIVE_RT, RT_SOURCE))
            } else {
                NATIVE_PAD.iter().find(|p| p.2.eq_ignore_ascii_case(name)).map(|p| (p.0, p.1))
            };
            if let Some((bit, source)) = target {
                out.push((source, bit, srcs.into_iter().map(|s| (s, NO_SOURCE)).collect()));
            }
        }
        // Left stick: keys only (two-key entries; [`feed_movement`] is not used now). MOVE_KEYS
        // is kept for the analog-source variant (build 3), off.
        let _ = MOVE_KEYS.set(moves.map(|k| k.unwrap_or(0)));
        if moves.iter().all(Option::is_some) {
            if analog_movement() {
                // The keys as two analog sources of the KBM device ([`feed_movement`]).
                out.push((LEFT_X, crate::native::NATIVE_LEFT_STICK, vec![(MOVE_X, NO_SOURCE)]));
                out.push((LEFT_Y, crate::native::NATIVE_LEFT_STICK, vec![(MOVE_Y, NO_SOURCE)]));
                // The right stick's entries take the wheel's pointing (only non-zero while the
                // wheel key is held; the camera stays on the mouse camera hook).
                out.push((RIGHT_X, 0, vec![(WHEEL_X, NO_SOURCE)]));
                out.push((RIGHT_Y, 0, vec![(WHEEL_Y, NO_SOURCE)]));
            } else {
                // Keys only: (positive key, negative key); this game's stick is + right and + down.
                // Native test 4: the game keeps a key positive, so only one way per axis moves.
                out.push((LEFT_X, crate::native::NATIVE_LEFT_STICK, vec![(moves[3].unwrap_or(0), moves[2].unwrap_or(0))]));
                out.push((LEFT_Y, crate::native::NATIVE_LEFT_STICK, vec![(moves[1].unwrap_or(0), moves[0].unwrap_or(0))]));
            }
        }
        // Every bound key's value copy registered at once, so its record exists before any
        // set names it (stage mappings take these as second sources).
        for (_, _, pairs) in &out {
            for &(key, _) in pairs {
                if key != 0 && key < 0x100 {
                    let _ = key_value_source(key);
                }
            }
        }
        let txt: Vec<String> = out.iter().map(|(s, _, k)| format!("{s:#x}<-{k:x?}")).collect();
        tracing::info!(path = %path.to_string_lossy(), bindings = %txt.join(" "), "native input: native bindings (pad source <- (source, second))");
        out
    })
}

/// The KBM device's mouse button sources: Mouse1 (left) .. Mouse5, as
/// `key_sources` names them. (0x1008/0x1009 wheel, 0x100a/0x100b and
/// 0x2000/0x2001 movement are the device's own, fed 0 by its update 0x5457890.)
const MOUSE_SOURCES: [(u32, i32); 5] = [(0x1000, 0x01), (0x1001, 0x02), (0x1002, 0x04), (0x1003, 0x05), (0x1004, 0x06)];
const KBM_SET_SOURCE: usize = 0xa7_5a50;
const KBM_DEVICE: usize = 0x9ab_1bc0;
static MOUSE_STATE: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];
static MOUSE_FED: AtomicU64 = AtomicU64::new(0);

/// Each frame on the input-update thread: the mouse buttons into the KBM
/// device as its own sources, through the device's own set-source function
/// `0xa75a50(device, &state, source, &flags, value)` (sends an event to the
/// device's listeners, the control system, when the value changes) - the path
/// its update feeds the wheel and movement through. Only while the game holds
/// the mouse (gameplay); in menus the menu mouse keeps clicks.
fn feed_mouse_buttons() {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the game's own function at its address in this build.
    let set: extern "win64" fn(usize, *mut f32, u32, *const u32, f32) = unsafe { std::mem::transmute(base + KBM_SET_SOURCE) };
    let captured = crate::native::mouse_captured();
    for (n, &(source, vk)) in MOUSE_SOURCES.iter().enumerate() {
        // SAFETY: a plain query.
        let down = captured && unsafe { GetAsyncKeyState(vk) } < 0;
        let value: f32 = if down { 1.0 } else { 0.0 };
        let held = f32::from_bits(MOUSE_STATE[n].load(Ordering::Relaxed));
        if held == value {
            continue;
        }
        // Pressed 7 / released 0xb, as the keyboard's events (0x43a1890).
        let flags: u32 = if down { 7 } else { 0xb };
        let mut state = held;
        set(base + KBM_DEVICE, &mut state, source, &flags, value);
        MOUSE_STATE[n].store(value.to_bits(), Ordering::Relaxed);
        if MOUSE_FED.fetch_add(1, Ordering::Relaxed) < 4 {
            tracing::info!(source = format_args!("{source:#x}"), down, "native input: native mouse button event");
        }
    }
}


/// List a mapping under its keys where the game listed it under their pad button.
const MIRROR_LISTING: bool = true;

/// The value (key + 8) of `key`'s source record, found or made by the game's
/// own find-or-insert; checked to hold `key`.
fn record_value(find_insert: extern "win64" fn(usize, *mut u8, *const u32) -> usize, base: usize, key: u32) -> Option<u64> {
    let mut out = [0u8; 0x40];
    find_insert(base + SOURCES_CAP, out.as_mut_ptr(), &key);
    let gbase = u64::from_le_bytes(out[0..8].try_into().unwrap());
    let idx = u64::from(u32::from_le_bytes(out[0xc..0x10].try_into().unwrap()));
    if gbase == 0 {
        return None;
    }
    let val = gbase + (idx >> 4) * 0x790 + (idx & 0xf) * 0x78 + 0x18;
    let k = copy(val - 8, 4)?;
    (rd_u32(&k, 0) == key).then_some(val)
}

/// Whether the record list at `list` ({cap, count, ptr}) holds mapping `m`.
fn list_has(list: u64, m: u64) -> bool {
    let Some(h) = copy(list, 0x10) else { return true }; // unreadable: never append
    let (n, p) = (rd_u32(&h, 4) as usize, rd_u64(&h, 8));
    if n == 0 {
        return false;
    }
    if n > 4096 {
        return true;
    }
    copy(p, n * 8).map_or(true, |l| (0..n).any(|q| rd_u64(&l, q * 8) == m))
}

/// List active mappings under their keys ourselves (crashed; see `bind_keyboard`).
static SETS_PATCHED: AtomicU64 = AtomicU64::new(0);
static ENTRIES_ADDED: AtomicU64 = AtomicU64::new(0);
static MAPPINGS_LISTED: AtomicU64 = AtomicU64::new(0);

fn bind_keyboard() {
    let table = native_bindings();
    if table.is_empty() {
        return;
    }
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the game's own functions at their checked addresses (this build).
    let (lock, unlock): (extern "win64" fn(usize), extern "win64" fn(usize)) = unsafe { (std::mem::transmute(base + LOCK_FN), std::mem::transmute(base + UNLOCK_FN)) };
    let alloc: extern "win64" fn(usize, usize) -> usize = unsafe { std::mem::transmute(base + GAME_ALLOC) };
    let find_insert: extern "win64" fn(usize, *mut u8, *const u32) -> usize = unsafe { std::mem::transmute(base + MAP_FIND_INSERT) };
    let append: extern "win64" fn(usize, usize, usize) = unsafe { std::mem::transmute(base + LIST_APPEND) };
    lock(base + SYSTEM_LOCK);
    // Every bound key gets its source record NOW, before any set names it: the
    // game's per-source walk (0xeeae10) looks up a mapping's other sources with
    // find-or-insert while it still holds a pointer into the map; inserting a
    // key's first record there can grow the map and leave that pointer dangling
    // (test 2, 20:07: same crash at 0xee8e15 with no listing of ours).
    let _ = action_bindings();
    let button_count = ACTION_BUTTONS.lock().map_or(0, |c| c.len());
    for i in 0..button_count {
        let key = button_src(i);
        let mut out = [0u8; 0x40];
        find_insert(base + SOURCES_CAP, out.as_mut_ptr(), &key);
    }
    let combo_count = COMBOS.lock().map_or(0, |c| c.len());
    for i in 0..combo_count {
        let key = 0x2200 + i as u32;
        let mut out = [0u8; 0x40];
        find_insert(base + SOURCES_CAP, out.as_mut_ptr(), &key);
    }
    for slot in &KEY_VALUES {
        let vk = slot.load(Ordering::Relaxed);
        if vk != 0 {
            let key = 0x2100 + vk;
            let mut out = [0u8; 0x40];
            find_insert(base + SOURCES_CAP, out.as_mut_ptr(), &key);
        }
    }
    for &(_, _, _, key) in axis_bindings() {
        let mut out = [0u8; 0x40];
        find_insert(base + SOURCES_CAP, out.as_mut_ptr(), &key);
    }
    for (_, _, pairs) in table {
        for &(first, second) in pairs {
            for key in [first, second] {
                if key != NO_SOURCE {
                    let mut out = [0u8; 0x40];
                    find_insert(base + SOURCES_CAP, out.as_mut_ptr(), &key);
                }
            }
        }
    }
    let (mut sets, mut added, mut listed, mut bits) = (0u64, 0u64, 0u64, 0u32);
    if let Some(h) = copy((base + CONTROLS_COUNT) as u64, 12) {
        let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
        if count > 0 && count < 100_000 {
            if let Some(c) = copy(cptr, count * CONTROL_SIZE) {
                // Every mapping: those on the controls' own lists, and those the pad sources'
                // records list (context mappings, e.g. the car's: native test 15, VEH_BRAKE's
                // active mapping was not on its control's list).
                let cands = mapping_candidates(base as u64, &c, count);
                {
                    for m in cands {
                        let Some(mb) = copy(m, 0x48) else { continue };
                        let ctl = usize::from(u16::from_le_bytes([mb[0x18], mb[0x19]]));
                        if ctl >= count {
                            continue;
                        }
                        let obj = &c[ctl * CONTROL_SIZE..(ctl + 1) * CONTROL_SIZE];
                        let set = rd_u64(&mb, 0x10);
                        let Some(sh) = copy(set, 0x10) else { continue };
                        let (cap, cnt, eptr) = (rd_u32(&sh, 0) as usize, rd_u32(&sh, 4) as usize, rd_u64(&sh, 8));
                        if cnt == 0 || cnt > 32 || cap < cnt {
                            continue;
                        }
                        let Some(e) = copy(eptr, cnt * 12) else { continue };
                        let entries: Vec<(u32, u32, u32)> = (0..cnt).map(|j| (rd_u32(&e, j * 12), rd_u32(&e, j * 12 + 4), rd_u32(&e, j * 12 + 8))).collect();
                        // Keys this set should also hold: per pad button entry without a second source.
                        let mut want: Vec<(u32, u32, u32)> = Vec::new(); // (first, second, mode)
                        let mut _keys_of_set: Vec<u32> = Vec::new();
                        // Sticks (both classes): the pad entry itself takes the movement / wheel
                        // source (or a key) as its SECOND source, count unchanged. 0x41c26d0 then
                        // gives the larger of the two WITH its sign, as entry 0's result (native
                        // tests 5-7: appended entries' values were dropped, and growing the result
                        // array broke the mappings). Buttons of stage mappings likewise.
                        let vt_now = rd_u64(&mb, 0).wrapping_sub(base as u64);
                        // Keys bound to this ACTION by name (INPUT_... = key in the bindings: the
                        // control's +0x128 is joaat of its name, native test 11).
                        note_pointing_mapping(m, ctl as u16, rd_u32(obj, 0x128));
                        let action_keys = action_keys_for(rd_u32(obj, 0x128));
                        // 22h: "none" in its line: no pad-line keys for this action.
                        let blocked = action_blocked(rd_u32(obj, 0x128));
                        if !action_keys.is_empty() || blocked {
                            note_action_found(rd_u32(obj, 0x128));
                        }
                        let has_stick = entries.iter().any(|x| is_stick(x.0) && x.1 == NO_SOURCE && table.iter().any(|t| t.0 == x.0));
                        if (has_stick && vt_now == CLASS_PLAIN) || vt_now == CLASS_STEPS || vt_now == CLASS_THRESHOLD {
                            for x in &entries {
                                if let Some(t) = table.iter().find(|t| t.0 == x.0) {
                                    bits |= t.1;
                                }
                            }
                            if patch_seconds(m, &entries, table, alloc, vt_now == CLASS_PLAIN, &action_keys, axis_source_for(rd_u32(obj, 0x128)), blocked) {
                                sets += 1;
                                added += 1;
                            }
                            continue;
                        }
                        for &(src, second, mode) in &entries {
                            if second != NO_SOURCE || is_stick(src) || blocked {
                                continue;
                            }
                            if let Some((_, bit, pairs)) = table.iter().find(|t| t.0 == src) {
                                bits |= bit;
                                // Buttons of plain mappings: each key appended with the pad entry's mode.
                                let adds: Vec<(u32, u32, u32)> = pairs.iter().map(|&(key, _)| (key, NO_SOURCE, mode)).collect();
                                for (key, second, key_mode) in adds {
                                    _keys_of_set.push(key);
                                    if !entries.iter().any(|x| x.0 == key && x.1 == second) && !want.iter().any(|w| w.0 == key && w.1 == second) {
                                        want.push((key, second, key_mode));
                                    }
                                }
                            }
                        }
                        // An action's own keys: a combined value copy APPENDED as an entry of its own,
                        // with the pad entry's mode, like the buttons' keys (native test 12: as a second
                        // source, W did not drive VEH_ACCELERATE, while LMB, an appended entry, did).
                        if !action_keys.is_empty() && vt_now == CLASS_PLAIN {
                            let combo = action_button_source(&action_keys);
                            let pad_mode = entries.iter().find(|x| x.0 >= 0x3000 && !is_stick(x.0)).map_or(0, |x| x.2);
                            if !entries.iter().any(|x| x.0 == combo || x.1 == combo) && !want.iter().any(|w| w.0 == combo) {
                                want.push((combo, NO_SOURCE, pad_mode));
                            }
                        }
                        if !want.is_empty() {
                            // Test 5 (20:16) found it: a mapping (0x60, built by 0x1405630)
                            // keeps one 8-byte STATE per source entry (+0x48 cap, +0x4c count,
                            // +0x50 ptr, inline at +0x58), sized to its set's count; 0xee8c00
                            // evaluates entry n with state n (0xee9340 writes state+4), so
                            // growing the SHARED set overran every user's state array into
                            // the next mapping's vtable. Now: this mapping alone gets its own
                            // set (old entries + keys) and a state array of the same length.
                            let vtable = rd_u64(&mb, 0).wrapping_sub(base as u64);
                            if vtable == CLASS_STEPS {
                                // Stage mappings (0x1405930, evaluated by 0xee9550): their stages
                                // name set entries by index, so entries are not added; each pad
                                // entry gets the key as its SECOND source instead (the game
                                // combines the two, larger wins), the count unchanged.
                                if patch_steps(m, &mb, &entries, table, alloc) {
                                    sets += 1;
                                    added += 1;
                                }
                                continue;
                            }
                            if vtable != CLASS_PLAIN {
                                note_skipped(m);
                                continue;
                            }
                            let total = cnt + want.len();
                            let Some(st) = copy(m + 0x48, 0x10) else { continue };
                            let (st_cnt, st_ptr) = (rd_u32(&st, 4) as usize, rd_u64(&st, 8));
                            // The per-entry RESULT array (+0x28 cap, +0x2c count, +0x30 ptr, inline
                            // at +0x38): 0x41c2690 writes entry n's source and value there, only if
                            // n < its count (0x1405720 sizes it to the set, 0x00f000ff each). Native
                            // test 5: not grown, the keys' values were dropped (all one direction).
                            let Some(rs) = copy(m + 0x28, 0x10) else { continue };
                            let (rs_cnt, rs_ptr) = (rd_u32(&rs, 4) as usize, rd_u64(&rs, 8));
                            if st_cnt != cnt || st_cnt > 32 || rs_cnt != cnt {
                                note_skipped(m);
                                continue;
                            }
                            let Some(old_results) = copy(rs_ptr, rs_cnt * 8) else { continue };
                            // Only a stick mapping needs its result array grown (the value's sign gives the
                            // direction). Native test 6: grown on button mappings too, Space no longer picked
                            // the character (the A mapping sat in state 1); buttons work without it (test 5).
                            let grow_results = false; // test 7: growing it broke stick mappings too
                            let Some(old_states) = copy(st_ptr, st_cnt * 8) else { continue };
                            // New states as the constructor makes them: (u64) owner+0x10.
                            let owner = rd_u64(&mb, 0x8);
                            let Some(ow) = copy(owner + 0x10, 4) else { continue };
                            let fresh = u64::from(rd_u32(&ow, 0));
                            let states = alloc(8, total * 8);
                            let new_set = alloc(8, 0x10 + total * 12);
                            let results = alloc(8, total * 8);
                            if states == 0 || new_set == 0 || results == 0 {
                                continue;
                            }
                            // SAFETY: `states` and `new_set` are the game's fresh allocations of
                            // the sizes asked; the mapping is the game's, written on its input
                            // thread under its lock: the state array first (pointer, capacity,
                            // count), then the set pointer, so entries never outnumber states.
                            unsafe {
                                std::ptr::copy_nonoverlapping(old_states.as_ptr(), states as *mut u8, st_cnt * 8);
                                for j in st_cnt..total {
                                    ((states + j * 8) as *mut u64).write_unaligned(fresh);
                                }
                                let hdr = new_set as *mut u32;
                                hdr.write_unaligned(total as u32);
                                hdr.add(1).write_unaligned(total as u32);
                                ((new_set + 8) as *mut u64).write_unaligned((new_set + 0x10) as u64);
                                let ents = new_set + 0x10;
                                std::ptr::copy_nonoverlapping(e.as_ptr(), ents as *mut u8, cnt * 12);
                                for (j, &(first, sec, mode)) in want.iter().enumerate() {
                                    let at = (ents + (cnt + j) * 12) as *mut u32;
                                    at.write_unaligned(first);
                                    at.add(1).write_unaligned(sec);
                                    at.add(2).write_unaligned(mode);
                                }
                                std::ptr::copy_nonoverlapping(old_results.as_ptr(), results as *mut u8, rs_cnt * 8);
                                for j in rs_cnt..total {
                                    ((results + j * 8) as *mut u64).write_unaligned(0x00f0_00ff);
                                }
                                std::sync::atomic::fence(Ordering::Release);
                                if grow_results {
                                    ((m + 0x30) as *mut u64).write_volatile(results as u64);
                                    ((m + 0x28) as *mut u32).write_volatile(total as u32);
                                    ((m + 0x2c) as *mut u32).write_volatile(total as u32);
                                }
                                ((m + 0x50) as *mut u64).write_volatile(states as u64);
                                ((m + 0x48) as *mut u32).write_volatile(total as u32);
                                ((m + 0x4c) as *mut u32).write_volatile(total as u32);
                                std::sync::atomic::fence(Ordering::Release);
                                ((m + 0x10) as *mut u64).write_volatile(new_set as u64);
                            }
                            sets += 1;
                            added += want.len() as u64;
                        }
                        // Mirror the game's own listing: wherever the game lists this mapping
                        // under one of its pad buttons (record list A or B), list it under that
                        // button's keys in the same list. Contexts activated before the patch
                        // (boot menus, a cutscene that just started) otherwise never hear the
                        // keys (bind test 6). Only mappings the game itself listed (test 1
                        // listed 232 unlisted ones -> dangling pointers).
                        if MIRROR_LISTING && mb[0x41] == 1 && !blocked {
                            for &(src, second, _) in &entries {
                                if second != NO_SOURCE {
                                    continue;
                                }
                                let Some((_, _, pairs)) = table.iter().find(|t| t.0 == src) else { continue };
                                let vks: Vec<u32> = pairs.iter().flat_map(|&(a, b)| [a, b]).filter(|k| *k != NO_SOURCE).collect();
                                let Some(pval) = record_value(find_insert, base, src) else { continue };
                                for which in 0..2u64 {
                                    if !list_has(pval + which * 0x10, m) {
                                        continue;
                                    }
                                    for &vk in &vks {
                                        let Some(kval) = record_value(find_insert, base, vk) else { continue };
                                        if !list_has(kval + which * 0x10, m) {
                                            append(kval as usize, (kval + which * 0x10) as usize, m as usize);
                                            listed += 1;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // 22n: mappings for bound actions the game left without one (records first, then make).
    {
        let button_count = ACTION_BUTTONS.lock().map_or(0, |c| c.len());
        for i in 0..button_count {
            let key = button_src(i);
            let mut out = [0u8; 0x40];
            find_insert(base + SOURCES_CAP, out.as_mut_ptr(), &key);
        }
        if let Some(h) = copy((base + CONTROLS_COUNT) as u64, 12) {
            let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
            if let Some(c) = (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten() {
                created_mappings_pass(base as u64, &c, count, alloc, find_insert, append);
                alias_pass(base as u64, &c, count);
            }
        }
    }
    // Menu pointer experiment: cursor mappings (made once, kept active with the frontend).
    if menu_pointer_enabled() {
        for key in [CURSOR_X_SRC, CURSOR_Y_SRC, CURSOR_LMB_SRC, CURSOR_RMB_SRC] {
            let mut out = [0u8; 0x40];
            find_insert(base + SOURCES_CAP, out.as_mut_ptr(), &key);
        }
        if let Some(h) = copy((base + CONTROLS_COUNT) as u64, 12) {
            let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
            if let Some(c) = (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten() {
                menu_pointer_pass(base as u64, &c, count, alloc, find_insert, append);
            }
        }
    }
    unlock(base + SYSTEM_LOCK);
    if bits != 0 {
        crate::native::NATIVE_BUTTONS.fetch_or(bits, Ordering::Relaxed);
    }
    if sets + listed > 0 {
        SETS_PATCHED.fetch_add(sets, Ordering::Relaxed);
        ENTRIES_ADDED.fetch_add(added, Ordering::Relaxed);
        MAPPINGS_LISTED.fetch_add(listed, Ordering::Relaxed);
        tracing::info!(sets, entries = added, active_mappings_listed = listed, native_buttons = format_args!("{bits:#x}"), "native input: NATIVE KEYBOARD BINDINGS written");
    }
}


/// Subscribe mode (upstream's `LARP_CAMERA_PROBE=subscribe`, not read
/// here): dump mode, plus each frame
/// (on the game's input-update thread, from the entry of `0x2232ff0`) the
/// game's own `0x41c9310(registry index 0)` = subscribe the control system to
/// the keyboard/mouse device. Idempotent in the game (an index already in one
/// of its 8 subscription slots returns at once). Only called once the game has
/// subscribed its own pad (slot 0 byte holds a registry index 1..31), so the
/// control system and its lock are built.
const SUBSCRIBE: usize = 0x41c_9310;
const SUBSCRIBE_ENTRY: [u8; 4] = [0x56, 0x57, 0x53, 0x48];
/// The control system's 8 subscription slots: 0x30 each, device index byte at +0x28 (0xff free).
const SUB_SLOTS: usize = 0xab7_a0c0;
static SUBSCRIBE_CALLS: AtomicU64 = AtomicU64::new(0);
static KBM_SUBSCRIBED: AtomicBool = AtomicBool::new(false);

fn subscribe_keyboard() {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: bytes of the mapped title's .data (always mapped).
    let slots: [u8; 8] = std::array::from_fn(|n| unsafe { ((base + SUB_SLOTS + n * 0x30 + 0x28) as *const u8).read_volatile() });
    let pad = slots.iter().any(|s| (1..0x20).contains(s));
    if pad && slots.contains(&0) {
        if !KBM_SUBSCRIBED.swap(true, Ordering::AcqRel) {
            tracing::info!(slots = ?slots, calls = SUBSCRIBE_CALLS.load(Ordering::Relaxed), "native input: KEYBOARD/MOUSE DEVICE SUBSCRIBED to the control system");
        }
        return;
    }
    if KBM_SUBSCRIBED.swap(false, Ordering::AcqRel) {
        tracing::info!(slots = ?slots, "native input: keyboard subscription gone (the game reset its slots); subscribing again");
    }
    // Wait until the game itself has subscribed a pad (an index 1..31 in some slot).
    if !pad {
        return;
    }
    // SAFETY: the entry was checked at install; the game's own function, on its
    // own input thread, with a registry index it range-checks itself.
    let f: extern "win64" fn(u8) = unsafe { std::mem::transmute(base + SUBSCRIBE) };
    SUBSCRIBE_CALLS.fetch_add(1, Ordering::Relaxed);
    f(0);
}

/// The keys native-bindings.ini gives each controller button, for the key
/// pictures in the title's prompts (`larp_game::prompts::use_bound_keys`);
/// `None` when native input is off.
pub fn prompt_keys() -> Option<Vec<(larp_core::pad::PadControl, Vec<u8>)>> {
    use larp_core::pad::PadControl as P;
    if !crate::native::enabled() {
        return None;
    }
    let text = std::fs::read_to_string(crate::native::bindings_path()?).ok()?;
    let names: [(&str, P); 22] = [
        ("A", P::A), ("B", P::B), ("X", P::X), ("Y", P::Y), ("LB", P::LeftShoulder), ("RB", P::RightShoulder),
        ("LS", P::LeftStick), ("RS", P::RightStick), ("Menu", P::Menu), ("View", P::View), ("DpadUp", P::Up),
        ("DpadDown", P::Down), ("DpadLeft", P::Left), ("DpadRight", P::Right), ("LT", P::LeftTrigger),
        ("RT", P::RightTrigger), ("MoveUp", P::LeftStickUp), ("MoveDown", P::LeftStickDown),
        ("MoveLeft", P::LeftStickLeft), ("MoveRight", P::LeftStickRight), ("LookUp", P::RightStickUp),
        ("LookDown", P::RightStickDown),
    ];
    let mut out: Vec<(P, Vec<u8>)> = Vec::new();
    for line in text.lines() {
        let line = line.split(['#', ';']).next().unwrap_or("").trim();
        let Some((name, keys)) = line.split_once('=') else { continue };
        let Some(&(_, control)) = names.iter().find(|(n, _)| n.eq_ignore_ascii_case(name.trim())) else { continue };
        // As virtual keys for the pictures: the mouse's buttons 1/2/4/5/6, Shift/Ctrl/Alt as one key.
        let vks: Vec<u8> = keys
            .split(',')
            .filter_map(|k| key_sources(k).first().copied())
            .map(|s| match s {
                0x1000 => 0x01,
                0x1001 => 0x02,
                0x1002 => 0x04,
                0x1003 => 0x05,
                0x1004 => 0x06,
                0xa0 => 0x10,
                0xa2 => 0x11,
                0xa4 => 0x12,
                other => other as u8,
            })
            .collect();
        if !vks.is_empty() {
            out.push((control, vks));
        }
    }
    Some(out)
}

/// F7: a read-only report of the bindings, to %APPDATA%\larp-native\logs\native-dump.txt
/// (copies through `ReadProcessMemory`: nothing can fault, nothing is written).
/// For the sources below: every control with a mapping that holds one (control
/// id, mapping, active flag, state, entries), and each source's record (value
/// bytes, and the controls its lists A and B name).
fn dump() {
    use std::fmt::Write;
    const WATCHED: [(u32, &str); 18] = [
        (0x3000, "pad up"), (0x3002, "pad down"), (0x3003, "pad left"), (0x3001, "pad right"),
        (0x3010, "pad LX"), (0x3011, "pad LY"), (0x3008, "pad LB"), (0x3006, "pad A"), (0x3005, "pad B"),
        (MOVE_X, "keys X"), (MOVE_Y, "keys Y"), (0x26, "key Up"), (0x28, "key Down"), (0x09, "key Tab"),
        (0x20, "key Space"), (0x52, "key R"), (0x57, "key W"), (0x1000, "mouse 1"),
    ];
    let base = BASE.load(Ordering::Relaxed) as u64;
    let name = |s: u32| WATCHED.iter().find(|w| w.0 == s).map_or(String::new(), |w| format!(" ({})", w.1));
    let mut out = String::new();
    let _ = writeln!(out, "native input dump  (subscribed {}, mappings patched {}, key entries {}, listed {}, native bits {:#x})",
        KBM_SUBSCRIBED.load(Ordering::Relaxed), SETS_PATCHED.load(Ordering::Relaxed), ENTRIES_ADDED.load(Ordering::Relaxed),
        MAPPINGS_LISTED.load(Ordering::Relaxed), crate::native::NATIVE_BUTTONS.load(Ordering::Relaxed));
    let _ = writeln!(out, "\n== CONTROLS WITH A MAPPING ON A WATCHED SOURCE");
    if let Some(h) = copy(base + CONTROLS_COUNT as u64, 12) {
        let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
        if let Some(c) = (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten() {
            for i in 0..count {
                let obj = &c[i * CONTROL_SIZE..(i + 1) * CONTROL_SIZE];
                let (n, mptr) = (rd_u32(obj, 4) as usize, rd_u64(obj, 8));
                if n == 0 || n > 16 {
                    continue;
                }
                let Some(list) = copy(mptr, n * 8) else { continue };
                for k in 0..n {
                    let m = rd_u64(&list, k * 8);
                    let Some(mb) = copy(m, 0x48) else { continue };
                    let Some(sh) = copy(rd_u64(&mb, 0x10), 0x10) else { continue };
                    let (cnt, eptr) = (rd_u32(&sh, 4) as usize, rd_u64(&sh, 8));
                    let Some(e) = (cnt > 0 && cnt <= 32).then(|| copy(eptr, cnt * 12)).flatten() else { continue };
                    let entries: Vec<(u32, u32, u32)> = (0..cnt).map(|j| (rd_u32(&e, j * 12), rd_u32(&e, j * 12 + 4), rd_u32(&e, j * 12 + 8))).collect();
                    if !entries.iter().any(|x| WATCHED.iter().any(|w| w.0 == x.0)) {
                        continue;
                    }
                    let txt: Vec<String> = entries.iter().map(|(s, sec, md)| format!("{s:#x}{}{} m{}", name(*s), if *sec != NO_SOURCE { format!("+{sec:#x}") } else { String::new() }, md & 0xff)).collect();
                    let vt = rd_u64(&mb, 0).wrapping_sub(base);
                    let _ = writeln!(out, "  ctl {i:#05x} mapping {m:#x} vt +{vt:#x} active {} state {}: {}", mb[0x41], rd_u32(&mb, 0x1c), txt.join(", "));
                }
            }
        }
    }
    dump_atlas(&mut out, base);
    dump_all_controls(&mut out, base);
    dump_skipped(&mut out, base);
    dump_scaleform(&mut out, base);
    let _ = writeln!(out, "\n== SOURCE RECORDS (value bytes at key+0x30; controls listed in A / B)");
    for &(src, label) in &WATCHED {
        let Some(h) = copy(base + SOURCES_CAP as u64, 16) else { break };
        let (groups, gptr) = (rd_u32(&h, 0) as usize & 0x0fff_ffff, rd_u64(&h, 8));
        let Some(m) = (groups > 0 && groups < 4096).then(|| copy(gptr, groups * 0x790)).flatten() else { break };
        let mut found = false;
        for g in 0..groups {
            let blk = &m[g * 0x790..(g + 1) * 0x790];
            for j in 0..16 {
                let r = &blk[0x10 + j * 0x78..0x10 + (j + 1) * 0x78];
                if blk[j] >= 0x80 || rd_u32(r, 0) != src {
                    continue;
                }
                found = true;
                let ctls = |n: usize, p: u64| -> String {
                    if n == 0 || n > 64 {
                        return format!("{n}");
                    }
                    copy(p, n * 8).map_or("?".into(), |l| {
                        (0..n).map(|q| copy(rd_u64(&l, q * 8) + 0x18, 2).map_or("?".into(), |b| format!("{:#x}", u16::from_le_bytes([b[0], b[1]])))).collect::<Vec<_>>().join(" ")
                    })
                };
                let value: Vec<String> = r[0x30..0x40].iter().map(|b| format!("{b:02x}")).collect();
                let _ = writeln!(out, "  {src:#06x} {label:10} value [{}]  A: {}  B: {}", value.join(" "), ctls(rd_u32(r, 0xc) as usize, rd_u64(r, 0x10)), ctls(rd_u32(r, 0x1c) as usize, rd_u64(r, 0x20)));
            }
        }
        if !found {
            let _ = writeln!(out, "  {src:#06x} {label:10} no record");
        }
    }
    let dir = std::path::Path::new(&std::env::var_os("APPDATA").unwrap_or_default()).join("larp-native").join("logs");
    static DUMPS: AtomicU32 = AtomicU32::new(0);
    let path = dir.join(format!("native-dump-{}.txt", DUMPS.fetch_add(1, Ordering::Relaxed) + 1));
    let _ = std::fs::create_dir_all(&dir);
    match std::fs::write(&path, out) {
        Ok(()) => tracing::info!(path = %path.display(), "native input: F7 dump written"),
        Err(e) => tracing::warn!(error = %e, "native input: F7 dump not written"),
    }
}

/// `LARP_NATIVE_MOVEMENT=analog` (options.ini native_movement): the movement
/// keys reach the stick's mappings as two analog sources of the KBM device
/// (x = right - left, y = down - up); `keys`: as keys (only one way per axis
/// moves: the game keeps a key's value positive, native test 4).
fn analog_movement() -> bool {
    static ANALOG: OnceLock<bool> = OnceLock::new();
    *ANALOG.get_or_init(|| std::env::var_os("LARP_NATIVE_MOVEMENT").is_none_or(|v| v != "keys"))
}

/// Mappings left alone because their layout is not the known one (first 16).
static SKIPPED: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];

fn note_skipped(m: u64) {
    for slot in &SKIPPED {
        let held = slot.load(Ordering::Relaxed);
        if held == m {
            return;
        }
        if held == 0 && slot.compare_exchange(0, m, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
            tracing::info!(mapping = format_args!("{m:#x}"), "native input: a mapping of an unknown layout left alone (see the F7 dump)");
            return;
        }
    }
}

/// The skipped mappings for the dump: vtable, control, and 0xa0 raw bytes each.
fn dump_skipped(out: &mut String, base: u64) {
    use std::fmt::Write;
    let _ = writeln!(out, "\n== MAPPINGS LEFT ALONE (unknown layout): 0xa0 bytes each");
    for slot in &SKIPPED {
        let m = slot.load(Ordering::Relaxed);
        if m == 0 {
            continue;
        }
        let Some(b) = copy(m, 0xa0) else {
            let _ = writeln!(out, "  {m:#x}: not readable (freed?)");
            continue;
        };
        let vt = rd_u64(&b, 0);
        let rel = if vt >= base && vt < base + 0x1000_0000 { format!("title+{:#x}", vt - base) } else { format!("{vt:#x}") };
        let _ = writeln!(out, "  {m:#x}: vtable {rel} control {:#x} active {} state {}", u16::from_le_bytes([b[0x18], b[0x19]]), b[0x41], rd_u32(&b, 0x1c));
        for (row, chunk) in b.chunks(16).enumerate() {
            let hex: Vec<String> = chunk.iter().map(|x| format!("{x:02x}")).collect();
            let _ = writeln!(out, "    +{:03x}: {}", row * 16, hex.join(" "));
        }
    }
}

/// Mapping classes (vtable RVAs): plain (0x60, ctor 0x1405630, evaluated by
/// 0xee8c00) and stages (0x78, ctor 0x1405930, 0xee9550: stages from the
/// owner name set entries by index, e.g. the menus' press-and-repeat).
const CLASS_PLAIN: u64 = 0x65b_4c80;
const CLASS_STEPS: u64 = 0x65b_4e00;
/// Threshold mappings (0x50, ctor 0x575aec0, evaluated by 0xeeb2d0): fire when an entry's VALUE
/// reaches +0x4c (INPUT_ATTACK on the trigger); no per-entry arrays, result array of 1. Keys go
/// in as combined value copies in the second-source slot, as for stage mappings.
const CLASS_THRESHOLD: u64 = 0x65b_4f20;

/// A stage mapping gets its own copy of its set in which each pad entry with
/// no second source takes the bound key as its second source; the count stays,
/// so no array of the mapping changes. `true` if a copy was put in.

/// Kept for the old call site: stage mappings, every bound entry.
fn patch_steps(m: u64, _mb: &[u8], entries: &[(u32, u32, u32)], table: &[Native], alloc: extern "win64" fn(usize, usize) -> usize) -> bool {
    patch_seconds(m, entries, table, alloc, false, &[], None, false)
}

/// The stick sources: left (movement) and right (camera; the weapon wheel).
fn is_stick(src: u32) -> bool {
    matches!(src, LEFT_X | LEFT_Y | RIGHT_X | RIGHT_Y)
}

/// A mapping gets its own copy of its set in which each bound pad entry with
/// no second source takes a SECOND source (`sticks_only`: stick entries only);
/// the count stays, so no array of the mapping changes. Stick entries take the
/// signed movement / wheel source, except a negative half (mode 1) of the left
/// stick, which takes its key (native test 7: menu up did not take -1 there).
/// `true` if a copy was put in.
fn patch_seconds(m: u64, entries: &[(u32, u32, u32)], table: &[Native], alloc: extern "win64" fn(usize, usize) -> usize, sticks_only: bool, action_keys: &[u32], axis: Option<u32>, blocked: bool) -> bool {
    let keys = MOVE_KEYS.get().copied().unwrap_or([0; 4]);
    let mut changed = false;
    let new_entries: Vec<(u32, u32, u32)> = entries
        .iter()
        .map(|&(src, second, mode)| {
            if second != NO_SOURCE || (sticks_only && !is_stick(src)) {
                return (src, second, mode);
            }
            // 22f: an action with its own axis keys ("Axis INPUT_.. = plus, minus"): its
            // left-stick entries take that signed source as their own (like moveX / moveY).
            if let (Some(axis), LEFT_X | LEFT_Y | RIGHT_X | RIGHT_Y) = (axis, src) {
                // 22m: right-stick entries too; remember which right axis (mouse pointing
                // fallback in feed_axes when no key of the axis is held).
                if let Some(slot) = AXIS_STICK.get(axis.wrapping_sub(AXIS_BASE) as usize) {
                    slot.store((src - LEFT_X + 1) as u8, Ordering::Relaxed);
                }
                if let Some(slot) = AXIS_RIGHT.get(axis.wrapping_sub(AXIS_BASE) as usize) {
                    match src {
                        RIGHT_X => slot.store(1, Ordering::Relaxed),
                        RIGHT_Y => slot.store(2, Ordering::Relaxed),
                        _ => {}
                    }
                }
                changed = true;
                return (axis, NO_SOURCE, mode);
            }
            // 22h: a blocked action keeps its pad sticks (no WASD) unless it has its own axis.
            if blocked && is_stick(src) {
                return (src, second, mode);
            }
            // Buttons of stage mappings: one combined value copy of the button's keys and the
            // action's own keys (one second-source slot per entry).
            if !sticks_only && !is_stick(src) {
                let mut ks: Vec<u32> = if blocked { Vec::new() } else { table.iter().find(|t| t.0 == src).map(|t| t.2.iter().map(|p| p.0).filter(|k| *k != 0).collect()).unwrap_or_default() };
                ks.extend_from_slice(action_keys);
                if ks.is_empty() {
                    return (src, second, mode);
                }
                changed = true;
                // A trigger's second source carries the pad's trigger too: with one, the entry no
                // longer heard the pad (1.3 RC4: R2 on INPUT_ATTACK's threshold mapping, no shot).
                // The buttons likewise: the pad's button in the combo with the keys.
                let combo = trigger_combo_source(&ks, src).or_else(|| button_combo_source(&ks, src));
                return (src, combo.unwrap_or_else(|| combo_source(&ks)), mode);
            }
            let Some((_, _, pairs)) = table.iter().find(|t| t.0 == src) else { return (src, second, mode) };
            let Some(&(first, neg)) = pairs.first() else { return (src, second, mode) };
            // A full-axis stick entry (mode byte 2) takes the signed source as its OWN source:
            // native test 8, a second source only pushes positive (S/D moved, W/A did not; the
            // wheel reached one quadrant). The pad's stick no longer drives these mappings.
            // Native test 9: the half-axis entries too (menu up did not take the key or -1 as a
            // second source): the signed source as their own, as the pad stick is (0xee9030 reads
            // a single source's half by its sign).
            if is_stick(src) && (analog_movement() || src == RIGHT_X || src == RIGHT_Y) {
                changed = true;
                return (first, NO_SOURCE, mode);
            }
            // A key as a second source: keyboard sources carry no value (only pressed /
            // released flags; native test 9 dump: Space's record value 0.0), and a second
            // source counts by value. So the key's value copy (an analog source fed 1.0 while
            // the key is held, [`feed_key_values`]) goes there.
            if !sticks_only && !is_stick(src) && first < 0x100 {
                changed = true;
                return (src, key_value_source(first), mode);
            }
            let key = if (src == LEFT_X || src == LEFT_Y) && !analog_movement() {
                match mode & 0xff {
                    0 => first,
                    1 => neg,
                    _ => return (src, second, mode),
                }
            } else if (src == LEFT_X || src == LEFT_Y) && mode & 0xff == 1 {
                // [up, down, left, right]: the negative half is up (Y) or left (X).
                let k = if src == LEFT_Y { keys[0] } else { keys[2] };
                if k == 0 {
                    return (src, second, mode);
                }
                k
            } else {
                first
            };
            changed = true;
            (src, key, mode)
        })
        .collect();
    if !changed {
        return false;
    }
    let cnt = new_entries.len();
    let new_set = alloc(8, 0x10 + cnt * 12);
    if new_set == 0 {
        return false;
    }
    // SAFETY: the game's fresh allocation of that size; the mapping is the game's, written on
    // its input thread under its lock; same count, so its arrays stay as they are.
    unsafe {
        let hdr = new_set as *mut u32;
        hdr.write_unaligned(cnt as u32);
        hdr.add(1).write_unaligned(cnt as u32);
        ((new_set + 8) as *mut u64).write_unaligned((new_set + 0x10) as u64);
        for (j, &(a, b, c)) in new_entries.iter().enumerate() {
            let at = (new_set + 0x10 + j * 12) as *mut u32;
            at.write_unaligned(a);
            at.add(1).write_unaligned(b);
            at.add(2).write_unaligned(c);
        }
        std::sync::atomic::fence(Ordering::Release);
        ((m + 0x10) as *mut u64).write_volatile(new_set as u64);
    }
    true
}

/// Each frame: while the weapon wheel's key (LB's first key) is held in front,
/// the mouse's accumulated pointing (`crate::native::wheel`, unit length)
/// as WHEEL_X / WHEEL_Y (this game's stick Y is + down), else 0.
/// 22l: "MousePointing = INPUT_<name or 0xhash>, ..." (bindings): actions that read the right
/// stick as a POSITION to hold (hotwire right ring: 0xbd2044f6 X / 0x1aaae62a Y, active only
/// while the minigame runs - sweep 22j). While the game has any of their mappings ACTIVE, the
/// mouse is the right stick's position (accumulated, unit circle, stays when the mouse stops;
/// the weapon wheel's pointing) instead of per-frame camera counts. The game's own context
/// switches it on and off.
fn pointing_hashes() -> &'static [u32] {
    static H: OnceLock<Vec<u32>> = OnceLock::new();
    H.get_or_init(|| {
        let Some(path) = crate::native::bindings_path() else { return Vec::new() };
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let h: Vec<u32> = text
            .lines()
            .filter_map(|l| l.split(['#', ';']).next().unwrap_or("").trim().split_once('='))
            .filter(|(n, _)| n.trim().eq_ignore_ascii_case("MousePointing"))
            .flat_map(|(_, v)| v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(action_hash).collect::<Vec<_>>())
            .collect();
        tracing::info!(actions = format_args!("{h:#010x?}"), "native input: mouse pointing actions (mouse = held stick position while active)");
        h
    })
}

/// Mappings of the pointing actions seen so far: (mapping, control index).
static POINTING_MAPS: std::sync::Mutex<Vec<(u64, u16)>> = std::sync::Mutex::new(Vec::new());

fn note_pointing_mapping(m: u64, ctl: u16, hash: u32) {
    if hash == 0 || !pointing_hashes().contains(&hash) {
        return;
    }
    let mut maps = POINTING_MAPS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !maps.iter().any(|x| x.0 == m) {
        maps.push((m, ctl));
        tracing::info!(mapping = format_args!("{m:#x}"), ctl = format_args!("{ctl:#x}"), hash = format_args!("{hash:#010x}"), "native input: mouse pointing mapping found");
    }
}

/// Whether any pointing action's mapping is active now (+0x41 == 1, control index unchanged).
fn pointing_active() -> bool {
    let maps = POINTING_MAPS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    maps.iter().any(|&(m, ctl)| copy(m + 0x18, 0x30).is_some_and(|b| u16::from_le_bytes([b[0], b[1]]) == ctl && b[0x29] == 1))
}

/// The camera's sources (the right stick's entries) with the pad's right stick `pad(true)` added
/// outside the weapon wheel and pointing (`held`): the mouse and a pad together, neither lost.
/// Before 1.3 RC4 the pad's stick got there only while the mouse's values were exactly 0.
fn with_pad_stick(values: [f32; 2], held: bool, pad: impl FnOnce(bool) -> [f32; 2]) -> [f32; 2] {
    if held {
        return values;
    }
    let stick = pad(true);
    [values[0] + stick[0], values[1] + stick[1]]
}

#[cfg(test)]
#[test]
fn the_pads_right_stick_adds_to_the_mouse_outside_the_wheel() {
    let pad = |right: bool| if right { [0.5, -1.0] } else { [0.0; 2] };
    assert_eq!(with_pad_stick([0.0; 2], false, pad), [0.5, -1.0], "pad only");
    assert_eq!(with_pad_stick([0.25, 0.0], false, |_| [0.0; 2]), [0.25, 0.0], "mouse only");
    assert_eq!(with_pad_stick([0.25, 0.5], false, pad), [0.75, -0.5], "both");
    assert_eq!(with_pad_stick([0.3, 0.4], true, pad), [0.3, 0.4], "the wheel points with the mouse alone");
}

fn feed_wheel() {
    // No key for LB (the weapon wheel) is no wheel key; the camera's sources are fed all the same
    // (before 1.3 RC4 this returned, and a pad's right stick never reached the camera).
    let lb_key = native_bindings().iter().find(|t| t.0 == 0x3008).and_then(|t| t.2.first()).map_or(0, |p| p.0);
    // SAFETY: a plain query.
    let wheel_key = our_window_in_front() && lb_key != 0 && lb_key < 0x100 && unsafe { GetAsyncKeyState(lb_key as i32) } < 0;
    let pointing = pointing_active();
    static WAS_POINTING: AtomicBool = AtomicBool::new(false);
    if WAS_POINTING.swap(pointing, Ordering::Relaxed) != pointing {
        tracing::info!(on = pointing, "native input: mouse pointing (hotwire-style stick) switched by the game's context");
        timeline_mark(if pointing { "mouse pointing ON (pointing action active)" } else { "mouse pointing OFF" });
    }
    let held = wheel_key || pointing;
    let (x, y) = crate::native::wheel(held).unwrap_or((0.0, 0.0));
    // Native camera (LARP_NATIVE_CAMERA=1): outside the weapon wheel the same sources - the
    // right stick's entries in the game's mappings, so LOOK_LR / LOOK_UD - carry this frame's
    // mouse counts x scale, unclamped.
    let camera = (!held && crate::native::native_camera()).then(crate::native::camera_delta);
    let values = match camera {
        Some((dx, dy)) => {
            let mut s = native_look_scale();
            // Aiming (RMB held) or zoomed/binoculars (look block +0x20 < 0.95): extra sensitivity reduction.
            // SAFETY: plain key query.
            let rmb = unsafe { GetAsyncKeyState(0x02) } < 0;
            let zoom = crate::native::look_zoom();
            if rmb || zoom < 0.95 {
                s *= native_aim_scale();
            }
            let vy = if native_look_invert_y() { -dy } else { dy };
            [dx as f32 * s, vy as f32 * s * native_look_y_factor()]
        }
        None => [x, -y],
    };
    // Outside the wheel and pointing: the pad's right stick added, whose entries these sources
    // took over (issue 240: the camera's and the menus' right stick).
    let values = with_pad_stick(values, held, crate::native::pad_stick);
    // 22m: the pointing position for right-stick axis sources (feed_axes, no key held).
    let point = if pointing { [x, -y] } else { [0.0, 0.0] };
    for (slot, v) in POINT_FED.iter().zip(point) {
        slot.store(v.to_bits(), Ordering::Relaxed);
    }
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the game's own function at its address in this build.
    let set: extern "win64" fn(usize, *mut f32, u32, *const u32, f32) = unsafe { std::mem::transmute(base + KBM_SET_SOURCE) };
    if let Some((dx, dy)) = camera {
        native_camera_xref(dx, dy, values);
    }
    for (n, (&source, value)) in [WHEEL_X, WHEEL_Y].iter().zip(values).enumerate() {
        let mut state = f32::from_bits(WHEEL_STATE[n].load(Ordering::Relaxed));
        if state == value {
            continue;
        }
        let flags: u32 = 3;
        set(base + KBM_DEVICE, &mut state, source, &flags, value);
        WHEEL_STATE[n].store(value.to_bits(), Ordering::Relaxed);
    }
}

/// Keys given a value copy (virtual keys; 0 free), and each copy's last value.
static KEY_VALUES: [AtomicU32; 32] = [const { AtomicU32::new(0) }; 32];
static KEY_VALUE_STATE: [AtomicU32; 32] = [const { AtomicU32::new(0) }; 32];

/// The analog source that carries `vk`'s value (1.0 held, 0.0 not): 0x2100 + vk,
/// on the KBM device; the key is registered for [`feed_key_values`].
fn key_value_source(vk: u32) -> u32 {
    for slot in &KEY_VALUES {
        let held = slot.load(Ordering::Relaxed);
        if held == vk || (held == 0 && slot.compare_exchange(0, vk, Ordering::AcqRel, Ordering::Relaxed).is_ok()) {
            break;
        }
    }
    0x2100 + vk
}

/// Each frame: every registered key's value copy, through the KBM device's set-source.
fn feed_key_values() {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the game's own function at its address in this build.
    let set: extern "win64" fn(usize, *mut f32, u32, *const u32, f32) = unsafe { std::mem::transmute(base + KBM_SET_SOURCE) };
    let front = our_window_in_front();
    for (n, slot) in KEY_VALUES.iter().enumerate() {
        let vk = slot.load(Ordering::Relaxed);
        if vk == 0 {
            break;
        }
        let value: f32 = if front && vk_down(vk) { 1.0 } else { 0.0 };
        let mut state = f32::from_bits(KEY_VALUE_STATE[n].load(Ordering::Relaxed));
        if state == value {
            continue;
        }
        let flags: u32 = 3;
        set(base + KBM_DEVICE, &mut state, 0x2100 + vk, &flags, value);
        KEY_VALUE_STATE[n].store(value.to_bits(), Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------------------
// Press log (F8 on/off): which actions each bound input drives, in play.log.
// ---------------------------------------------------------------------------

static PRESS_LOG: AtomicBool = AtomicBool::new(false);
/// Inputs watched: (virtual key, source) - keys and mouse buttons.
static PRESS_HELD: [AtomicBool; 64] = [const { AtomicBool::new(false) }; 64];
/// Pending second looks: (slot, frames left).
static PRESS_LATER: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];

/// The watched inputs: every bound key and mouse button, as (virtual key, source).
fn press_inputs() -> &'static [(u32, u32)] {
    static P: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    P.get_or_init(|| {
        let mut v: Vec<(u32, u32)> = Vec::new();
        for (_, _, pairs) in native_bindings() {
            for &(a, b) in pairs {
                for s in [a, b] {
                    let vk = match s {
                        0x1000 => 0x01,
                        0x1001 => 0x02,
                        0x1002 => 0x04,
                        0x1003 => 0x05,
                        0x1004 => 0x06,
                        s if s > 0 && s < 0x100 => s,
                        _ => continue,
                    };
                    if !v.iter().any(|x| x.0 == vk) && v.len() < 64 {
                        v.push((vk, s));
                    }
                }
            }
        }
        for (vk, s) in [(0x57, 0x57), (0x41, 0x41), (0x53, 0x53), (0x44, 0x44)] {
            if !v.iter().any(|x| x.0 == vk) && v.len() < 64 {
                v.push((vk, s));
            }
        }
        // 22g: keys bound only by action name or as an axis (H, G, numpad) too.
        let named = action_bindings().iter().flat_map(|a| a.2.iter().copied());
        let axes = axis_bindings().iter().flat_map(|a| [a.1, a.2]);
        for vk in named.chain(axes) {
            if vk > 6 && vk < 0x100 && !v.iter().any(|x| x.0 == vk) && v.len() < 64 {
                v.push((vk, vk));
            }
        }
        v
    })
}

/// Each frame while on: an input's press or release logs the actions listed
/// under it (and under its pad button), and again 8 frames later.
fn press_log() {
    static F8: AtomicBool = AtomicBool::new(false);
    // SAFETY: plain queries.
    let f8 = our_window_in_front() && unsafe { GetAsyncKeyState(0x77) } < 0;
    if f8 && !F8.swap(true, Ordering::Relaxed) {
        let on = !PRESS_LOG.fetch_xor(true, Ordering::Relaxed);
        tracing::info!("native input: press log {}", if on { "ON (F8 again: off)" } else { "off" });
        start_timeline();
        timeline_mark(if on { "recording started: atlas dump" } else { "recording stopped: atlas dump" });
        dump();
        reads_dump(if on { "before recording" } else { "recording stopped" });
        equip_watch_arm(on);
        ped_diff::arm(on);
    } else if !f8 {
        F8.store(false, Ordering::Relaxed);
    }
    if !PRESS_LOG.load(Ordering::Relaxed) {
        STREAM.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        return;
    }
    fire_tick();
    auto_dump_tick();
    action_stream_tick();
    equip_watch_tick();
    ped_diff::tick();
    let front = our_window_in_front();
    for (n, &(vk, src)) in press_inputs().iter().enumerate() {
        // SAFETY: a plain query.
        let down = front && unsafe { GetAsyncKeyState(vk as i32) } < 0;
        if PRESS_HELD[n].swap(down, Ordering::Relaxed) != down {
            log_input(vk, src, if down { "pressed" } else { "released" });
            if down {
                fire_begin(vk);
            }
            PRESS_LATER[n].store(8, Ordering::Relaxed);
        } else if PRESS_LATER[n].load(Ordering::Relaxed) > 0 && PRESS_LATER[n].fetch_sub(1, Ordering::Relaxed) == 1 {
            log_input(vk, src, if down { "held 8 frames" } else { "8 frames after release" });
        }
    }
}

// ---------------------------------------------------------------------------
// 22i ACTION STREAM (with F8 recording): every frame, every mapping's state (+0x1c) and active
// byte (+0x41); each change -> one line in logs\action-stream.txt with UTC time, frame, the keys /
// mouse buttons held at that moment, old -> new, and the mapping (action name / hash, ctl, kind,
// entries). Catches tap / hold stages, releases and context switches that the 8-frame "FIRED"
// window misses, and actions driven by unbound keys. F6 while recording: a numbered SITUATION
// MARK in the stream and the timeline (press it when entering a new situation).
// ---------------------------------------------------------------------------

struct Stream {
    file: std::fs::File,
    frame: u64,
    cands: Vec<u64>,
    states: std::collections::HashMap<u64, (u32, u8)>,
    marks: u32,
    f6: bool,
}

static STREAM: std::sync::Mutex<Option<Stream>> = std::sync::Mutex::new(None);

fn held_keys_text() -> String {
    let mut v: Vec<String> = Vec::new();
    for vk in 1u32..255 {
        if matches!(vk, 0x10 | 0x11 | 0x12) {
            continue;
        }
        // SAFETY: a plain query.
        if unsafe { GetAsyncKeyState(vk as i32) } < 0 {
            v.push(vk_name(vk));
        }
    }
    if v.is_empty() { "-".into() } else { v.join("+") }
}

fn action_stream_tick() {
    use std::io::Write;
    let base = BASE.load(Ordering::Relaxed) as u64;
    let mut guard = STREAM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.is_none() {
        let dir = std::path::Path::new(&std::env::var_os("APPDATA").unwrap_or_default()).join("larp-native").join("logs");
        let _ = std::fs::create_dir_all(&dir);
        let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("action-stream.txt")) else { return };
        let _ = writeln!(file, "{}  ==== recording ON (F8) ====", utc_ms());
        *guard = Some(Stream { file, frame: 0, cands: Vec::new(), states: std::collections::HashMap::new(), marks: 0, f6: false });
    }
    let Some(s) = guard.as_mut() else { return };
    s.frame += 1;
    let front = our_window_in_front();
    // F6: situation mark.
    // SAFETY: a plain query.
    let f6 = front && unsafe { GetAsyncKeyState(0x75) } < 0;
    if f6 && !s.f6 {
        s.marks += 1;
        let _ = writeln!(s.file, "{}  #{} ==== SITUATION MARK {} (F6) ====", utc_ms(), s.frame, s.marks);
        timeline_mark(&format!("SITUATION MARK {} (F6): atlas dump", s.marks));
        let marks_now = s.marks;
        s.f6 = f6;
        drop(guard);
        dump();
        reads_dump(&format!("up to SITUATION MARK {marks_now}"));
        ped_diff::mark(marks_now);
        return;
    }
    s.f6 = f6;
    let Some(h) = copy(base + CONTROLS_COUNT as u64, 12) else { return };
    let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
    let Some(c) = (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten() else { return };
    if s.cands.is_empty() || s.frame % 30 == 1 {
        s.cands = mapping_candidates_of(base, &c, count, true);
    }
    let first = s.states.is_empty();
    let mut lines: Vec<String> = Vec::new();
    for &m in &s.cands {
        let Some(b) = copy(m + 0x18, 0x30) else { continue };
        let now = (rd_u32(&b, 4), b[0x29]);
        let old = s.states.insert(m, now);
        if first {
            continue;
        }
        match old {
            Some(o) if o == now => {}
            Some(o) => {
                if let Some((_, _, line)) = mapping_line(base, &c, count, m) {
                    let act = if o.1 != now.1 { format!(" act {}->{}", o.1, now.1) } else { String::new() };
                    lines.push(format!("{}->{}{act} {line}", o.0, now.0));
                }
            }
            None => {
                if let Some((_, _, line)) = mapping_line(base, &c, count, m) {
                    lines.push(format!("new {line}"));
                }
            }
        }
    }
    if first {
        let _ = writeln!(s.file, "{}  #{} baseline: {} mappings", utc_ms(), s.frame, s.states.len());
    }
    if !lines.is_empty() {
        let held = held_keys_text();
        let t = utc_ms();
        for l in lines {
            let _ = writeln!(s.file, "{t}  #{} [{held}] {l}", s.frame);
        }
    }
}

// ---------------------------------------------------------------------------
// 22n NAME SCAN (F7, read only, background thread): every committed readable page of this
// process (the game's heap: text tables, UI strings, metadata) is copied in 4 MB pieces and
// searched for "INPUT_<A-Z0-9_>" in ASCII and UTF-16; each distinct name is hashed (joaat) and
// matched against the controls' +0x128. Output logs\input-names-scan-N.txt: matched names (with
// control index and mapping count: 0 = a PC-only action), unmatched names, and the still-unnamed
// controls without mappings. New names go into action-names.txt (no rebuild).
// ---------------------------------------------------------------------------

static NAME_SCAN_RUNNING: AtomicBool = AtomicBool::new(false);

fn name_scan_start() {
    if NAME_SCAN_RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let base = BASE.load(Ordering::Relaxed) as u64;
    // Snapshot of the controls on this thread: (index, hash, own mapping count).
    let ctls: Vec<(usize, u32, u32)> = copy(base + CONTROLS_COUNT as u64, 12)
        .and_then(|h| {
            let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
            (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten().map(|c| {
                (0..count).map(|i| (i, rd_u32(&c[i * CONTROL_SIZE..], 0x128), rd_u32(&c[i * CONTROL_SIZE..], 4))).collect()
            })
        })
        .unwrap_or_default();
    timeline_mark("name scan started (F7)");
    let spawned = std::thread::Builder::new().name("larp-name-scan".into()).spawn(move || {
        name_scan(&ctls);
        NAME_SCAN_RUNNING.store(false, Ordering::Release);
    });
    if spawned.is_err() {
        NAME_SCAN_RUNNING.store(false, Ordering::Release);
    }
}

fn name_scan(ctls: &[(usize, u32, u32)]) {
    use std::collections::BTreeMap;
    use std::io::Write;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, PAGE_NOCACHE, PAGE_WRITECOMBINE, MEM_PRIVATE, MEM_IMAGE, VirtualQuery};
    let started = std::time::Instant::now();
    let mut found: BTreeMap<String, (u32, bool)> = BTreeMap::new(); // name -> (count, utf16)
    let name_char = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_';
    let mut scanned: u64 = 0;
    let mut at: usize = 0x1_0000;
    const PIECE: usize = 4 << 20;
    const OVERLAP: usize = 256;
    while at < 0x7FFF_FFFF_0000 {
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a query about our own address space into our struct.
        if unsafe { VirtualQuery(at as *const core::ffi::c_void, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        let (rbase, size) = (info.BaseAddress as usize, info.RegionSize);
        let next = rbase.saturating_add(size).max(at + 0x1000);
        // 22o: private (heap) or image memory only, all sizes (progress in play.log; 22n read every
        // committed region and never finished before the game was closed).
        let kind_ok = info.Type == MEM_PRIVATE || info.Type == MEM_IMAGE;
        let readable = kind_ok
            && info.State == MEM_COMMIT
            && info.Protect & (PAGE_NOACCESS | PAGE_GUARD | PAGE_NOCACHE | PAGE_WRITECOMBINE) == 0
            && info.Protect != 0;
        if readable && scanned >> 30 != (scanned + size as u64) >> 30 {
            tracing::info!(gb = (scanned + size as u64) >> 30, names = found.len(), secs = started.elapsed().as_secs(), "native input: name scan progress");
        }
        if readable {
            let mut off = 0usize;
            while off < size {
                let len = PIECE.min(size - off);
                if let Some(buf) = copy((rbase + off) as u64, len) {
                    scanned += len as u64;
                    // ASCII
                    let mut i = 0;
                    while let Some(p) = buf[i..].windows(6).position(|w| w == b"INPUT_") {
                        let s = i + p;
                        let mut e = s + 6;
                        while e < buf.len() && name_char(buf[e]) {
                            e += 1;
                        }
                        if e - s > 8 && e - s < 80 {
                            let n = String::from_utf8_lossy(&buf[s..e]).into_owned();
                            found.entry(n).or_insert((0, false)).0 += 1;
                        }
                        i = s + 6;
                        if i + 6 > buf.len() {
                            break;
                        }
                    }
                    // UTF-16 LE
                    const W: &[u8] = b"I\0N\0P\0U\0T\0_\0";
                    let mut i = 0;
                    while let Some(p) = buf[i..].windows(W.len()).position(|w| w == W) {
                        let s = i + p;
                        let mut e = s + W.len();
                        while e + 1 < buf.len() && buf[e + 1] == 0 && name_char(buf[e]) {
                            e += 2;
                        }
                        if (e - s) / 2 > 8 && (e - s) / 2 < 80 {
                            let n: String = buf[s..e].iter().step_by(2).map(|&b| b as char).collect();
                            let entry = found.entry(n).or_insert((0, true));
                            entry.0 += 1;
                            entry.1 = true;
                        }
                        i = s + W.len();
                        if i + W.len() > buf.len() {
                            break;
                        }
                    }
                }
                if len <= OVERLAP || off + len >= size {
                    off += len;
                } else {
                    off += len - OVERLAP;
                }
            }
        }
        at = next;
    }
    // Write the report.
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed) + 1;
    let dir = std::path::Path::new(&std::env::var_os("APPDATA").unwrap_or_default()).join("larp-native").join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let Ok(mut f) = std::fs::File::create(dir.join(format!("input-names-scan-{n}.txt"))) else { return };
    let _ = writeln!(f, "INPUT_ name scan {n}: {} MB scanned in {:.1} s, {} distinct names", scanned >> 20, started.elapsed().as_secs_f32(), found.len());
    let _ = writeln!(f, "\n== NAMES THAT ARE CONTROLS (name  hash  ctl  mappings  occurrences  [utf16])");
    let mut named: Vec<u32> = Vec::new();
    let mut other: Vec<String> = Vec::new();
    for (name, (cnt, wide)) in &found {
        let h = joaat(name);
        match ctls.iter().find(|c| c.1 == h) {
            Some(&(i, _, maps)) => {
                named.push(h);
                // NEW = not yet in KNOWN_NAMES / action-names.txt (those strings are also in our own
                // memory, so known names always show up).
                let new = if action_name(h).starts_with("0x") { "  NEW" } else { "" };
                let _ = writeln!(f, "{name:<48} {h:#010x}  ctl {i:#05x}  maps {maps}{}  x{cnt}{}{new}", if maps == 0 { " (PC-only)" } else { "" }, if *wide { " utf16" } else { "" });
            }
            None => other.push(format!("{name:<48} {h:#010x}  x{cnt}{}", if *wide { " utf16" } else { "" })),
        }
    }
    let _ = writeln!(f, "\n== NAMES THAT ARE NOT CONTROLS ({})", other.len());
    for l in &other {
        let _ = writeln!(f, "{l}");
    }
    let _ = writeln!(f, "\n== CONTROLS WITHOUT MAPPINGS, STILL UNNAMED (ctl  hash)");
    for &(i, h, maps) in ctls {
        if maps == 0 && h != 0 && !named.contains(&h) && action_name(h).starts_with("0x") {
            let _ = writeln!(f, "ctl {i:#05x}  {h:#010x}");
        }
    }
    tracing::info!(n, distinct = found.len(), matched = named.len(), mb = scanned >> 20, "native input: INPUT_ name scan written");
}

/// The pad source a key is bound to (first found), if any.
fn pad_of(src: u32) -> Option<u32> {
    native_bindings().iter().find(|t| t.2.iter().any(|p| p.0 == src || p.1 == src)).map(|t| t.0)
}

fn log_input(vk: u32, src: u32, what: &str) {
    let mut parts = vec![format!("key {vk:#x} {what}")];
    let mut sources = vec![src];
    if src < 0x100 {
        sources.push(0x2100 + src);
    }
    if let Some(pad) = pad_of(src) {
        sources.push(pad);
    }
    for s in sources {
        parts.push(format!("[{s:#x}: {}]", listed_actions(s)));
    }
    tracing::info!("native input: press log: {}", parts.join(" "));
    log_action_states(vk);
}

/// The actions the source's record lists (A and B): "ctl/kind/active/state", active ones first.
fn listed_actions(src: u32) -> String {
    let base = BASE.load(Ordering::Relaxed) as u64;
    let Some(h) = copy(base + SOURCES_CAP as u64, 16) else { return "?".into() };
    let (groups, gptr) = (rd_u32(&h, 0) as usize & 0x0fff_ffff, rd_u64(&h, 8));
    let Some(m) = (groups > 0 && groups < 4096).then(|| copy(gptr, groups * 0x790)).flatten() else { return "?".into() };
    for g in 0..groups {
        let blk = &m[g * 0x790..(g + 1) * 0x790];
        for j in 0..16 {
            let r = &blk[0x10 + j * 0x78..0x10 + (j + 1) * 0x78];
            if blk[j] >= 0x80 || rd_u32(r, 0) != src {
                continue;
            }
            let mut out: Vec<(bool, String)> = Vec::new();
            for (n, p) in [(rd_u32(r, 0xc) as usize, rd_u64(r, 0x10)), (rd_u32(r, 0x1c) as usize, rd_u64(r, 0x20))] {
                if n == 0 || n > 64 {
                    continue;
                }
                let Some(l) = copy(p, n * 8) else { continue };
                for q in 0..n {
                    let mp = rd_u64(&l, q * 8);
                    let Some(mb) = copy(mp, 0x48) else { continue };
                    let kind = match rd_u64(&mb, 0).wrapping_sub(base) {
                        CLASS_PLAIN => "p",
                        CLASS_STEPS => "s",
                        _ => "o",
                    };
                    let active = mb[0x41] == 1;
                    out.push((active, format!("{:#x}/{kind}/{}/{}", u16::from_le_bytes([mb[0x18], mb[0x19]]), u8::from(active), rd_u32(&mb, 0x1c))));
                }
            }
            out.sort_by_key(|o| !o.0);
            let value: Vec<String> = r[0x30..0x40].iter().map(|b| format!("{b:02x}")).collect();
            return format!("{} | value {}", out.into_iter().map(|o| o.1).collect::<Vec<_>>().join(" "), value.join(""));
        }
    }
    "no record".into()
}

// ---------------------------------------------------------------------------
// Bindings by action name: `INPUT_VEH_ACCELERATE = W` in the bindings file.
// A control's +0x128 is joaat of its name (native test 11: INPUT_VEH_MOVE_UD =
// control 6, INPUT_VEH_MOVE_LR = 62), so only that action gets the keys.
// ---------------------------------------------------------------------------

/// Rockstar's one-at-a-time hash of the lower-cased name.
fn joaat(name: &str) -> u32 {
    let mut h: u32 = 0;
    for b in name.bytes() {
        h = h.wrapping_add(u32::from(b.to_ascii_lowercase()));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// 22h: an action's hash from its bindings name: "INPUT_0x1234ABCD" is the hash itself (actions
/// whose name is not known: the hex names of INPUT-ACTIONS-LIST.txt), else joaat of the name.
fn action_hash(name: &str) -> u32 {
    let up = name.trim().to_ascii_uppercase();
    up.strip_prefix("INPUT_0X").and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or_else(|| joaat(name.trim()))
}

/// 22h: actions with "none" among their keys: the pad-button lines' keys are NOT given to them
/// (only their own by-name keys, if any), e.g. "INPUT_VEH_ATTACK = none, LMB" takes Q (RB) off.
static BLOCKED: OnceLock<Vec<u32>> = OnceLock::new();
/// 22n: (action hash, anchor action hash) from "@ INPUT_..." in a bindings line.
static CREATE_ANCHORS: OnceLock<Vec<(u32, u32)>> = OnceLock::new();

// ---------------------------------------------------------------------------
// 22n CREATED MAPPINGS: an action bound by name whose control has NO mapping at all (the PC-only
// leftovers of this console build, e.g. INPUT_NEXT_WEAPON / INPUT_PREV_WEAPON) gets one, made by
// the game's own constructor (0x1405630, as the menu-pointer cursor mappings): one entry = the
// action's button copy (0x1020+n, mode 0), owner = the context of the anchor action's mapping
// ("@ INPUT_X" in the line; default INPUT_ATTACK = on-foot weapons). It is switched active with
// that anchor mapping (0x1d6990) and listed under its source while active.
// ---------------------------------------------------------------------------

/// (action hash, created mapping, source, anchor hash); mapping 0 = could not be made.
static CREATED_MAPS: std::sync::Mutex<Vec<(u32, u64, u32, u32)>> = std::sync::Mutex::new(Vec::new());

// ---------------------------------------------------------------------------
// 22r READS PROBE (read only): every read of an action by id goes through 0x501bda0(control data,
// x, &out, control index (r9), stamp) - the id -> control table lookup's tail (also the pressed
// bit path 0x7ccb30). A hook at its entry counts, while F8 records, the reads per control index and
// keeps up to 4 calling code addresses (return RVAs) per control. Each F6 mark and the F8 stop write
// logs\action-reads-N.txt with the counts since the previous dump (then reset): which actions the
// game really reads in a situation, and from where.
// ---------------------------------------------------------------------------

const CONTROL_FROM_INDEX: usize = 0x501_bda0;
const CONTROL_FROM_INDEX_ENTRY: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x20];
const READS_MAX: usize = 1024;
static READS: [AtomicU32; READS_MAX] = [const { AtomicU32::new(0) }; READS_MAX];
static READ_CALLERS: [AtomicU32; READS_MAX * 4] = [const { AtomicU32::new(0) }; READS_MAX * 4];

// 22s EQUIP PROBE (read only): 0x749bc0(sel, int slot, bool force) = the weapon selector's "select
// slot" (research\weapon-equip-research.md: stores sel+0xb0, calls the item selector 0x253ae00;
// callers: cycle 0x1463b00, equip-by-id 0x255a9e0, auto best weapon 0x49b6f30 ...). Every call is
// logged (play.log + timeline, max 300): sel, slot, force, caller - to see which slot numbers the
// weapon wheel uses before calling it from keys 1-9.
const SELECT_SLOT: usize = 0x74_9bc0;
const SELECT_SLOT_ENTRY: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];

unsafe extern "C" fn select_slot_hook(regs: *mut larp_loader::callhook::Regs) {
    static N: AtomicU32 = AtomicU32::new(0);
    if N.fetch_add(1, Ordering::Relaxed) >= 300 {
        return;
    }
    // SAFETY: callhook's saved registers.
    let r = unsafe { &*regs };
    let base = BASE.load(Ordering::Relaxed) as u64;
    let line = format!("equip probe: SelectSlot(sel {:#x}, slot {}, force {}) from {:#x}", r.rcx, r.rdx as u32 as i32, r.r8 & 0xff, r.ret.wrapping_sub(base));
    tracing::info!("native input: {line}");
    timeline_mark(&line);
}

// 22u EQUIP WATCH (read only, while F8 records): the player's equipment block, found exactly as
// 0x51cada0(pedId) does it (copied reads, no game call): ped = [0xab56e38], id = u32 ped+0x9c;
// valid if (id & 0x3e0000) == 0x60000; slot = u16 [[0xabbeed8] + ((id & 0x1ffff) * u32 [0xabbeecc]
// + 0x4b) * 2] (0xffff = none); equip = slot * [[0xabbeee8] + 0x4b8] + [[0xabbeee8] + 0x4b0].
// Each frame: the window equip+0x1400..+0x1500 (Sel +0x1410, item selector +0x1428, current slot
// +0x14c0); every changed dword is written to the timeline / play.log as "equip watch".
static EQUIP_LAST: std::sync::Mutex<Option<(u64, Vec<u8>)>> = std::sync::Mutex::new(None);

fn equip_block(base: u64) -> Option<u64> {
    ecs_component(base, 0x4b)
}

/// 22aa: ECS component `comp_idx` of the local player ped (same math as 0x51cada0 / 0x50e1520):
/// 0x4b = equipment block, 0x19 = CPedEquippedWeapons (`+0x88`/`+0x90` active gun pointers).
fn ecs_component(base: u64, comp_idx: u64) -> Option<u64> {
    let ped = rd_u64(&copy(base + 0xab5_6e38, 8)?, 0);
    let id = rd_u32(&copy(ped + 0x9c, 4)?, 0);
    if id & 0x3e_0000 != 0x6_0000 {
        return None;
    }
    let tab = rd_u64(&copy(base + 0xabb_eed8, 8)?, 0);
    let stride = u64::from(rd_u32(&copy(base + 0xabb_eecc, 4)?, 0));
    let slot = u64::from(u16::from_le_bytes(copy(tab + ((u64::from(id) & 0x1ffff) * stride + comp_idx) * 2, 2)?.try_into().ok()?));
    if slot == 0xffff {
        return None;
    }
    let pool = rd_u64(&copy(base + 0xabb_eee8, 8)?, 0);
    let start = rd_u64(&copy(pool + comp_idx * 16, 8)?, 0);
    let sz = rd_u64(&copy(pool + comp_idx * 16 + 8, 8)?, 0);
    if start < 0x1_0000 || sz == 0 {
        return None;
    }
    Some(slot * sz + start)
}

fn probe_log_dir() -> std::path::PathBuf {
    if let Some(p) = crate::native::bindings_path() {
        let path = std::path::PathBuf::from(p);
        if let Some(parent) = path.parent() {
            let d = parent.join("logs");
            let _ = std::fs::create_dir_all(&d);
            return d;
        }
    }
    let d = std::path::Path::new(&std::env::var_os("APPDATA").unwrap_or_default())
        .join("larp-native")
        .join("logs");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn equip_watch_tick() {
    let base = BASE.load(Ordering::Relaxed) as u64;
    let mut last = EQUIP_LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(eq) = equip_block(base) else {
        if last.take().is_some() {
            timeline_mark("equip watch: no player equipment block");
        }
        return;
    };
    let Some(now) = copy(eq + 0x1400, 0x100) else { return };
    match last.as_ref() {
        Some((at, before)) if *at == eq => {
            let mut changes: Vec<String> = Vec::new();
            for o in (0..0x100).step_by(4) {
                let (a, b) = (rd_u32(before, o), rd_u32(&now, o));
                if a != b {
                    changes.push(format!("+{:#x}: {a:#x} -> {b:#x}", 0x1400 + o));
                }
            }
            if !changes.is_empty() && changes.len() <= 24 {
                let line = format!("equip watch: slot now {} | {}", rd_u32(&now, 0xc0) as i32, changes.join(", "));
                tracing::info!("native input: {line}");
                timeline_mark(&line);
            }
        }
        _ => {
            let line = format!("equip watch: player equipment block {eq:#x}, current slot (+0x14c0) {}", rd_u32(&now, 0xc0) as i32);
            tracing::info!("native input: {line}");
            timeline_mark(&line);
        }
    }
    *last = Some((eq, now));
}

// 22v WRITE WATCH (research; F8 arms, F8 again disarms): hardware data breakpoints (DR0 / DR1,
// write, 8 bytes) on the player's equipment block +0x1490 (count) and +0x1498 (slot bytes), set on
// every thread of the process (each suspended briefly; from a thread of ours, as the 2026-12-05
// research did) and on the arming thread itself. A vectored handler records each write: the
// instruction after the write (RIP), thread id, and return addresses on the stack (title range),
// then continues. Disarm writes logs\equip-writers.txt. A watch hit after disarm is cleared, never
// passed on (an unhandled single step ends the process).
mod hwwatch {
    use super::*;
    use windows_sys::Win32::Foundation::{CloseHandle, EXCEPTION_SINGLE_STEP, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, CONTEXT, CONTEXT_DEBUG_REGISTERS_AMD64, EXCEPTION_POINTERS, GetThreadContext, SetThreadContext};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
    use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThread, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME};

    #[repr(C, align(16))]
    struct Aligned(CONTEXT);

    /// DR0 / DR1 enabled locally, write-only (RW = 01), length 8 bytes (LEN = 10).
    const DR7_BITS: u64 = 0b01 | 0b0100 | (0b1001 << 16) | (0b1001 << 20);
    const DR7_MASK: u64 = 0xff | (0xff << 16);
    pub static TARGETS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    pub static ARMED: AtomicBool = AtomicBool::new(false);
    const HITS: usize = 64;
    static HIT_N: AtomicUsize = AtomicUsize::new(0);
    // per hit: address, value after, rip, tid, up to 8 return addresses
    static HIT: [[AtomicU64; 12]; HITS] = [const { [const { AtomicU64::new(0) }; 12] }; HITS];

    fn apply(c: &mut CONTEXT, on: bool) {
        if on {
            c.Dr0 = TARGETS[0].load(Ordering::Relaxed);
            c.Dr1 = TARGETS[1].load(Ordering::Relaxed);
            c.Dr7 = (c.Dr7 & !DR7_MASK) | DR7_BITS;
        } else {
            c.Dr7 &= !DR7_MASK;
        }
        c.Dr6 = 0;
        c.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
    }

    /// Every thread of the process except the caller, then the caller itself.
    pub fn set_all(on: bool) -> usize {
        // SAFETY: plain queries; a snapshot walked and closed; each thread suspended only while its
        // debug registers are read and written (nothing allocated meanwhile).
        unsafe {
            let (pid, me) = (GetCurrentProcessId(), GetCurrentThreadId());
            let mut ids = Vec::with_capacity(512);
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snap == INVALID_HANDLE_VALUE {
                return 0;
            }
            let mut e: THREADENTRY32 = std::mem::zeroed();
            e.dwSize = size_of::<THREADENTRY32>() as u32;
            let mut more = Thread32First(snap, &mut e) != 0;
            while more {
                if e.th32OwnerProcessID == pid && e.th32ThreadID != me {
                    ids.push(e.th32ThreadID);
                }
                more = Thread32Next(snap, &mut e) != 0;
            }
            CloseHandle(snap);
            let mut ctx: Box<Aligned> = Box::new(Aligned(std::mem::zeroed()));
            let mut n = 0;
            for id in ids {
                let t = OpenThread(THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME | THREAD_QUERY_INFORMATION, 0, id);
                if t.is_null() {
                    continue;
                }
                if SuspendThread(t) != u32::MAX {
                    let c = &mut ctx.0;
                    *c = std::mem::zeroed();
                    c.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
                    if GetThreadContext(t, c) != 0 {
                        apply(c, on);
                        if SetThreadContext(t, c) != 0 {
                            n += 1;
                        }
                    }
                    ResumeThread(t);
                }
                CloseHandle(t);
            }
            let c = &mut ctx.0;
            *c = std::mem::zeroed();
            c.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
            if GetThreadContext(GetCurrentThread(), c) != 0 {
                apply(c, on);
                SetThreadContext(GetCurrentThread(), c);
            }
            n
        }
    }

    pub fn install_handler() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        // SAFETY: registering our handler (first in line).
        ONCE.call_once(|| unsafe {
            AddVectoredExceptionHandler(1, Some(on_exception));
        });
    }

    unsafe extern "system" fn on_exception(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes valid exception pointers.
        let (rec, ctx) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
        let (t0, t1) = (TARGETS[0].load(Ordering::Relaxed), TARGETS[1].load(Ordering::Relaxed));
        if rec.ExceptionCode != EXCEPTION_SINGLE_STEP || (t0 == 0 && t1 == 0) {
            return 0; // EXCEPTION_CONTINUE_SEARCH
        }
        // 22x: the exception context's debug registers first (22w read them from the thread inside
        // the handler, got DR6 = 0 and let the hit through: crash); the thread's only if missing.
        let mut own = Aligned(unsafe { std::mem::zeroed() });
        if ctx.ContextFlags & CONTEXT_DEBUG_REGISTERS_AMD64 == CONTEXT_DEBUG_REGISTERS_AMD64 {
            own.0.Dr0 = ctx.Dr0;
            own.0.Dr1 = ctx.Dr1;
            own.0.Dr2 = ctx.Dr2;
            own.0.Dr3 = ctx.Dr3;
            own.0.Dr6 = ctx.Dr6;
            own.0.Dr7 = ctx.Dr7;
        } else {
            own.0.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
            // SAFETY: the calling thread's own registers.
            if unsafe { GetThreadContext(GetCurrentThread(), &mut own.0) } == 0 {
                return 0;
            }
        }
        let dr6 = own.0.Dr6;
        let drs = [own.0.Dr0, own.0.Dr1];
        let mut hit = (0..2).find(|&n| dr6 & (1 << n) != 0 && drs[n] != 0 && (drs[n] == t0 || drs[n] == t1));
        // Safety net: DR6 unreadable but our watch is set on this thread -> claim it (a single step
        // we do not handle ends the process).
        if hit.is_none() && (drs[0] == t0 && t0 != 0 || drs[1] == t1 && t1 != 0) && own.0.Dr7 & DR7_BITS != 0 && dr6 & 0x4000 == 0 {
            hit = Some(if drs[0] == t0 { 0 } else { 1 });
        }
        let Some(n) = hit else { return 0 };
        if ARMED.load(Ordering::Relaxed) {
            let k = HIT_N.fetch_add(1, Ordering::AcqRel);
            if k < HITS {
                let base = BASE.load(Ordering::Relaxed) as u64;
                let h = &HIT[k];
                h[0].store(drs[n], Ordering::Relaxed);
                h[1].store(copy(drs[n], 8).map_or(0, |b| rd_u64(&b, 0)), Ordering::Relaxed);
                h[2].store(ctx.Rip.wrapping_sub(base), Ordering::Relaxed);
                // SAFETY: a plain query.
                h[3].store(u64::from(unsafe { GetCurrentThreadId() }), Ordering::Relaxed);
                if let Some(s) = copy(ctx.Rsp, 0x400) {
                    let mut j = 4;
                    for q in 0..0x80 {
                        let v = rd_u64(&s, q * 8);
                        if j < 12 && v > base && v < base + 0x1000_0000 {
                            h[j].store(v - base, Ordering::Relaxed);
                            j += 1;
                        }
                    }
                }
            }
        }
        // Continue: DR6 cleared; the watch stays while armed, is removed when not.
        ctx.Dr0 = own.0.Dr0;
        ctx.Dr1 = own.0.Dr1;
        ctx.Dr2 = own.0.Dr2;
        ctx.Dr3 = own.0.Dr3;
        ctx.Dr7 = if ARMED.load(Ordering::Relaxed) { own.0.Dr7 } else { own.0.Dr7 & !DR7_MASK };
        ctx.Dr6 = 0;
        ctx.ContextFlags |= CONTEXT_DEBUG_REGISTERS_AMD64;
        -1 // EXCEPTION_CONTINUE_EXECUTION
    }

    pub fn report() {
        use std::io::Write;
        let n = HIT_N.swap(0, Ordering::AcqRel).min(HITS);
        let dir = probe_log_dir();
        let Ok(mut f) = std::fs::File::create(dir.join("equip-writers.txt")) else { return };
        let _ = writeln!(f, "CPedEquippedWeapons (comp 0x19 +0x88/+0x90) write watch: {n} hit(s) (targets {:#x} {:#x})", TARGETS[0].load(Ordering::Relaxed), TARGETS[1].load(Ordering::Relaxed));
        for h in HIT.iter().take(n) {
            let v: Vec<u64> = h.iter().map(|x| x.swap(0, Ordering::Relaxed)).collect();
            let rets: Vec<String> = v[4..].iter().filter(|x| **x != 0).map(|x| format!("{x:#x}")).collect();
            let _ = writeln!(f, "addr {:#x} now {:#018x} rip {:#x} tid {} stack {}", v[0], v[1], v[2], v[3], rets.join(" "));
        }
        tracing::info!(hits = n, path = %dir.join("equip-writers.txt").display(), "native input: comp 0x19 write watch report written (equip-writers.txt)");
    }
}

/// F8 start: arm the CPedEquippedWeapons (comp 0x19 +0x88 / +0x90) write watch; F8 stop: disarm and report.
fn equip_watch_arm(on: bool) {
    let base = BASE.load(Ordering::Relaxed) as u64;
    if on {
        let Some(ew) = ecs_component(base, 0x19) else {
            tracing::warn!("native input: equip write watch: no player CPedEquippedWeapons (comp 0x19)");
            return;
        };
        hwwatch::install_handler();
        hwwatch::TARGETS[0].store(ew + 0x88, Ordering::Release);
        hwwatch::TARGETS[1].store(ew + 0x90, Ordering::Release);
        hwwatch::ARMED.store(true, Ordering::Release);
        tracing::info!(comp19 = format_args!("{ew:#x}"), "native input: arming hardware write watch on CPedEquippedWeapons +0x88 / +0x90");
    } else {
        if hwwatch::TARGETS[0].load(Ordering::Relaxed) == 0 {
            return;
        }
        hwwatch::ARMED.store(false, Ordering::Release);
    }
    let _ = std::thread::Builder::new().name("larp-equip-watch".into()).spawn(move || {
        let n = hwwatch::set_all(on);
        tracing::info!(on, threads = n, "native input: equip write watch {}", if on { "ARMED" } else { "disarmed" });
        timeline_mark(&format!("equip write watch (comp 0x19 +0x88/+0x90) {} on {n} threads", if on { "armed" } else { "disarmed" }));
        if !on {
            hwwatch::report();
        }
    });
}

// 22y PED & ECS COMPONENT DIFF PROBE (read only, while F8 records):
// Snapshots the player ped object (ped+0x0..0x1800) and EVERY attached ECS component
// (same table as 0x51cada0 / equip_block: slot row at [0xabbeed8], pool at [0xabbeee8]).
// Noisy dwords (>12 changes: timers, coordinates, animations) auto-mute, leaving only
// discrete state transitions (such as switching guns on the weapon wheel -> CPedEquippedWeapons).
// F6 inserts situation marks; F8 stop writes logs\ped-weapon-diff.txt.
mod ped_diff {
    use super::*;
    use std::io::Write;
    use std::sync::Mutex;

    const PED_WATCH_LEN: usize = 0x1800;
    const COMP_MAX_WATCH: usize = 0x2000;
    const MAX_COMPONENTS: usize = 512;
    const NOISY_THRESHOLD: u8 = 12;
    const WARMUP_FRAMES: u32 = 120;
    const MAX_EVENTS: usize = 16000;

    struct Block {
        /// None = player ped itself; Some(idx) = ECS component index.
        comp_idx: Option<usize>,
        addr: u64,
        full_size: u64,
        prev: Vec<u8>,
        hits: Vec<u8>,
        quiet_changes: u32,
        noisy_dwords: u32,
    }

    struct State {
        ped: u64,
        ped_id: u32,
        stride: usize,
        frame: u32,
        blocks: Vec<Block>,
        events: Vec<String>,
        dropped_events: u32,
    }

    static STATE: Mutex<Option<State>> = Mutex::new(None);

    fn log_dir() -> std::path::PathBuf {
        if let Some(p) = crate::native::bindings_path() {
            let path = std::path::PathBuf::from(p);
            if let Some(parent) = path.parent() {
                let d = parent.join("logs");
                let _ = std::fs::create_dir_all(&d);
                return d;
            }
        }
        let d = std::path::Path::new(&std::env::var_os("APPDATA").unwrap_or_default())
            .join("larp-native")
            .join("logs");
        let _ = std::fs::create_dir_all(&d);
        d
    }

    fn init_state(base: u64) -> Option<State> {
        let ped = rd_u64(&copy(base + 0xab5_6e38, 8)?, 0);
        if ped < 0x1_0000 {
            return None;
        }
        let ped_id = rd_u32(&copy(ped + 0x9c, 4)?, 0);
        let mut blocks = Vec::new();
        if let Some(ped_bytes) = copy(ped, PED_WATCH_LEN) {
            let dwords = ped_bytes.len() / 4;
            blocks.push(Block {
                comp_idx: None,
                addr: ped,
                full_size: PED_WATCH_LEN as u64,
                prev: ped_bytes,
                hits: vec![0; dwords],
                quiet_changes: 0,
                noisy_dwords: 0,
            });
        }
        let mut stride_out = 0usize;
        if ped_id & 0x3e_0000 == 0x6_0000 {
            if let (Some(tab_b), Some(stride_b), Some(pool_b)) = (
                copy(base + 0xabb_eed8, 8),
                copy(base + 0xabb_eecc, 4),
                copy(base + 0xabb_eee8, 8),
            ) {
                let tab = rd_u64(&tab_b, 0);
                let stride = (rd_u32(&stride_b, 0) as usize).min(MAX_COMPONENTS);
                let pool = rd_u64(&pool_b, 0);
                stride_out = stride;
                let row_addr = tab + ((u64::from(ped_id) & 0x1ffff) * stride as u64) * 2;
                if let (Some(slots), Some(pools)) = (copy(row_addr, stride * 2), copy(pool, stride * 16)) {
                    for ci in 0..stride {
                        let slot = u16::from_le_bytes([slots[ci * 2], slots[ci * 2 + 1]]) as u64;
                        if slot == 0xffff {
                            continue;
                        }
                        let start = rd_u64(&pools, ci * 16);
                        let sz = rd_u64(&pools, ci * 16 + 8);
                        if start < 0x1_0000 || sz == 0 || sz > 0x10_0000 {
                            continue;
                        }
                        let addr = slot.saturating_mul(sz).saturating_add(start);
                        let watch_len = (sz as usize).min(COMP_MAX_WATCH) & !3;
                        if watch_len < 4 {
                            continue;
                        }
                        if let Some(bytes) = copy(addr, watch_len) {
                            let dwords = bytes.len() / 4;
                            blocks.push(Block {
                                comp_idx: Some(ci),
                                addr,
                                full_size: sz,
                                prev: bytes,
                                hits: vec![0; dwords],
                                quiet_changes: 0,
                                noisy_dwords: 0,
                            });
                        }
                    }
                }
            }
        }
        Some(State {
            ped,
            ped_id,
            stride: stride_out,
            frame: 0,
            blocks,
            events: Vec::new(),
            dropped_events: 0,
        })
    }

    pub fn arm(on: bool) {
        let mut guard = STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if on {
            let base = BASE.load(Ordering::Relaxed) as u64;
            match init_state(base) {
                Some(st) => {
                    tracing::info!(
                        ped = format_args!("{:#x}", st.ped),
                        ped_id = format_args!("{:#x}", st.ped_id),
                        blocks = st.blocks.len(),
                        "native input: ped/component diff probe ARMED (ped + {} ECS components)",
                        st.blocks.len().saturating_sub(1)
                    );
                    *guard = Some(st);
                }
                None => {
                    tracing::warn!("native input: ped/component diff probe: no local player ped");
                    *guard = None;
                }
            }
        } else if let Some(st) = guard.take() {
            write_report(&st);
        }
    }

    pub fn mark(n: u32) {
        let mut guard = STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(st) = guard.as_mut() {
            st.events.push(format!("{}  #{} ==== SITUATION MARK {n} (F6) ====", utc_ms(), st.frame));
        }
    }

    pub fn tick() {
        let mut guard = STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(st) = guard.as_mut() else { return };
        st.frame = st.frame.wrapping_add(1);
        if st.frame & 1 != 0 {
            return;
        }
        let frame = st.frame;
        let warming = frame <= WARMUP_FRAMES;
        for b in &mut st.blocks {
            let Some(now) = copy(b.addr, b.prev.len()) else { continue };
            let n = b.hits.len();
            for i in 0..n {
                if b.hits[i] == u8::MAX {
                    continue;
                }
                let off = i * 4;
                let a = rd_u32(&b.prev, off);
                let v = rd_u32(&now, off);
                if a != v {
                    if warming {
                        // Any dword that moves during stand-still warm-up is noisy -> mute immediately.
                        b.hits[i] = u8::MAX;
                        b.noisy_dwords += 1;
                        continue;
                    }
                    b.hits[i] = b.hits[i].saturating_add(1);
                    if b.hits[i] > NOISY_THRESHOLD {
                        b.hits[i] = u8::MAX;
                        b.noisy_dwords += 1;
                    } else {
                        b.quiet_changes += 1;
                        if st.events.len() < MAX_EVENTS {
                            let label = match b.comp_idx {
                                None => format!("ped+{off:#x}"),
                                Some(ci) => format!("comp 0x{ci:02x} +{off:#x} (@{:#x})", b.addr + off as u64),
                            };
                            st.events.push(format!("{}  #{frame}  {label}: {a:#010x} -> {v:#010x}  (hit #{})", utc_ms(), b.hits[i]));
                        } else {
                            st.dropped_events += 1;
                        }
                    }
                }
            }
            b.prev = now;
        }
        if frame == WARMUP_FRAMES {
            let muted: u32 = st.blocks.iter().map(|b| b.noisy_dwords).sum();
            let line = format!("{}  #{frame} ==== WARM-UP DONE ({muted} noisy dwords muted) - RECORDING QUIET CHANGES ====", utc_ms());
            tracing::info!("native input: ped diff warm-up done ({muted} noisy dwords muted)");
            st.events.push(line);
        }
    }

    fn write_report(st: &State) {
        let path = log_dir().join("ped-weapon-diff.txt");
        let Ok(mut f) = std::fs::File::create(&path) else { return };
        let _ = writeln!(
            f,
            "PED & ECS COMPONENT DIFF REPORT (build 22z)\nped = {:#x}  ped_id = {:#x}  stride = {}  frames = {}  blocks = {}  events = {} (dropped {})\n",
            st.ped,
            st.ped_id,
            st.stride,
            st.frame,
            st.blocks.len(),
            st.events.len(),
            st.dropped_events
        );
        let _ = writeln!(f, "=== BLOCKS SUMMARY (sorted by quiet_changes desc) ===");
        let mut order: Vec<usize> = (0..st.blocks.len()).collect();
        order.sort_by(|&a, &b| st.blocks[b].quiet_changes.cmp(&st.blocks[a].quiet_changes));
        for idx in order {
            let b = &st.blocks[idx];
            let name = match b.comp_idx {
                None => "PED".to_string(),
                Some(ci) => format!("comp 0x{ci:02x}"),
            };
            let _ = writeln!(
                f,
                "  {name:<10} addr={:#018x}  size={:#6x} (watched {:#6x})  quiet_changes={:<5} noisy_dwords={}",
                b.addr,
                b.full_size,
                b.prev.len(),
                b.quiet_changes,
                b.noisy_dwords
            );
        }
        let _ = writeln!(f, "\n=== QUIET CHANGES TIMELINE ===");
        for line in &st.events {
            let _ = writeln!(f, "{line}");
        }
        tracing::info!(
            path = %path.display(),
            events = st.events.len(),
            "native input: ped/component diff report written"
        );
    }
}

// 22t: more equip candidates (22s: the weapon wheel never called SelectSlot 0x749bc0).
macro_rules! equip_probe {
    ($fname:ident, $label:expr) => {
        unsafe extern "C" fn $fname(regs: *mut larp_loader::callhook::Regs) {
            static N: AtomicU32 = AtomicU32::new(0);
            if N.fetch_add(1, Ordering::Relaxed) >= 200 {
                return;
            }
            // SAFETY: callhook's saved registers.
            let r = unsafe { &*regs };
            let base = BASE.load(Ordering::Relaxed) as u64;
            let line = format!("equip probe: {}(rcx {:#x}, rdx {:#x}, r8 {:#x}, r9 {:#x}) from {:#x}", $label, r.rcx, r.rdx, r.r8, r.r9, r.ret.wrapping_sub(base));
            tracing::info!("native input: {line}");
            timeline_mark(&line);
        }
    };
}
equip_probe!(probe_item_selector, "ItemSelector 0x253ae00");
equip_probe!(probe_equip_by_id, "EquipById 0x255a9e0");
equip_probe!(probe_255cfc0, "0x255cfc0");
equip_probe!(probe_cycle, "Cycle 0x1463b00");
equip_probe!(probe_7494e0, "0x7494e0");
equip_probe!(probe_id_to_slot, "IdToSlot 0x749930");

// 22w: the static trace's equip path (research\weapon-wheel-equip-trace.md): logs args and the
// 16-byte item id passed (rdx -> id, or rdx = item, id at item+8).
macro_rules! equip_probe_id {
    ($fname:ident, $label:expr, $id_off:expr) => {
        unsafe extern "C" fn $fname(regs: *mut larp_loader::callhook::Regs) {
            static N: AtomicU32 = AtomicU32::new(0);
            if N.fetch_add(1, Ordering::Relaxed) >= 200 {
                return;
            }
            // SAFETY: callhook's saved registers.
            let r = unsafe { &*regs };
            let base = BASE.load(Ordering::Relaxed) as u64;
            let id = copy(r.rdx.wrapping_add($id_off), 16).map_or_else(|| "unreadable".to_owned(), |b| b.iter().map(|x| format!("{x:02x}")).collect::<String>());
            let line = format!("equip probe: {}(rcx {:#x}, rdx {:#x}, r8 {:#x}, r9 {:#x}) id {id} from {:#x}", $label, r.rcx, r.rdx, r.r8, r.r9, r.ret.wrapping_sub(base));
            tracing::info!("native input: {line}");
            timeline_mark(&line);
        }
    };
}
equip_probe_id!(probe_equip_queue, "EquipQueue 0x25258d0", 0);
equip_probe_id!(probe_equip_ped, "EquipPed 0x2556840", 0);
equip_probe_id!(probe_equip_sync, "EquipSync 0x5bb2730", 0);
equip_probe_id!(probe_equip_core, "EquipCore 0x1db9c70", 8);
equip_probe!(probe_reequip, "ReEquip 0x2556890");
equip_probe!(probe_equip_slot, "EquipSlot 0x2562c20");

fn install_equip_probes(base: usize) {
    let list2: [(usize, &[u8], larp_loader::callhook::Before); 6] = [
        (0x252_58d0, &[0x41, 0x56, 0x56, 0x57, 0x55], probe_equip_queue), // push r14; rsi; rdi; rbp
        (0x255_6840, &[0x56, 0x57, 0x48, 0x83, 0xec, 0x48], probe_equip_ped), // push rsi; rdi; sub rsp,0x48
        (0x5bb_2730, &[0x41, 0x57, 0x41, 0x56, 0x56], probe_equip_sync),
        (0x1db_9c70, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], probe_equip_core),
        (0x255_6890, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54], probe_reequip),
        (0x256_2c20, &[0x41, 0x57, 0x41, 0x56, 0x56], probe_equip_slot),
    ];
    for (rva, prologue, f) in list2 {
        // SAFETY: this build; prologue checked by hook_entry.
        match unsafe { larp_loader::callhook::hook_entry(base + rva, prologue, f) } {
            Ok(()) => tracing::info!(rva = format_args!("{rva:#x}"), "native input: equip probe placed"),
            Err(e) => tracing::warn!(rva = format_args!("{rva:#x}"), error = %e, "native input: equip probe not placed"),
        }
    }
    const P6: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55]; // push r15; push r14; push r13
    let list: [(usize, &[u8], larp_loader::callhook::Before); 6] = [
        (0x253_ae00, &P6, probe_item_selector),
        (0x255_a9e0, &[0x41, 0x56, 0x56, 0x57, 0x55], probe_equip_by_id), // push r14; rsi; rdi; rbp
        (0x255_cfc0, &P6, probe_255cfc0),
        (0x146_3b00, &[0x41, 0x57, 0x41, 0x56, 0x56], probe_cycle), // push r15; r14; rsi
        (0x74_94e0, &P6, probe_7494e0),
        (0x74_9930, &[0x41, 0x57, 0x41, 0x56, 0x56], probe_id_to_slot),
    ];
    for (rva, prologue, f) in list {
        // SAFETY: this build; prologue checked by hook_entry.
        match unsafe { larp_loader::callhook::hook_entry(base + rva, prologue, f) } {
            Ok(()) => tracing::info!(rva = format_args!("{rva:#x}"), "native input: equip probe placed"),
            Err(e) => tracing::warn!(rva = format_args!("{rva:#x}"), error = %e, "native input: equip probe not placed"),
        }
    }
}

fn install_reads_probe(base: usize) {
    install_equip_probes(base);
    // SAFETY: this build (prologue checked: push r15; push r14; push r13).
    match unsafe { larp_loader::callhook::hook_entry(base + SELECT_SLOT, &SELECT_SLOT_ENTRY, select_slot_hook) } {
        Ok(()) => tracing::info!("native input: equip probe placed (0x749bc0)"),
        Err(e) => tracing::warn!(error = %e, "native input: equip probe not placed"),
    }
    // SAFETY: this build (prologue checked by hook_entry: push rsi; sub rsp,0x20).
    match unsafe { larp_loader::callhook::hook_entry(base + CONTROL_FROM_INDEX, &CONTROL_FROM_INDEX_ENTRY, reads_hook) } {
        Ok(()) => tracing::info!("native input: reads probe placed (0x501bda0; counts while F8 records)"),
        Err(e) => tracing::warn!(error = %e, "native input: reads probe not placed"),
    }
}

unsafe extern "C" fn reads_hook(regs: *mut larp_loader::callhook::Regs) {
    if !PRESS_LOG.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: callhook's saved registers.
    let r = unsafe { &*regs };
    let ctl = (r.r9 & 0xffff) as usize;
    if ctl >= READS_MAX {
        return;
    }
    READS[ctl].fetch_add(1, Ordering::Relaxed);
    let base = BASE.load(Ordering::Relaxed) as u64;
    let ret = r.ret.wrapping_sub(base) as u32;
    for slot in &READ_CALLERS[ctl * 4..ctl * 4 + 4] {
        let v = slot.load(Ordering::Relaxed);
        if v == ret {
            break;
        }
        if v == 0 && slot.compare_exchange(0, ret, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            break;
        }
    }
}

fn reads_dump(what: &str) {
    use std::io::Write;
    static N: AtomicU32 = AtomicU32::new(0);
    let base = BASE.load(Ordering::Relaxed) as u64;
    let hashes: Vec<u32> = copy(base + CONTROLS_COUNT as u64, 12)
        .and_then(|h| {
            let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
            (count > 0 && count < READS_MAX).then(|| copy(cptr, count * CONTROL_SIZE)).flatten().map(|c| (0..count).map(|i| rd_u32(&c[i * CONTROL_SIZE..], 0x128)).collect())
        })
        .unwrap_or_default();
    let mut rows: Vec<(u32, usize, String)> = Vec::new();
    for (i, n) in READS.iter().enumerate() {
        let n = n.swap(0, Ordering::Relaxed);
        if n == 0 {
            continue;
        }
        let callers: Vec<String> = READ_CALLERS[i * 4..i * 4 + 4].iter().map(|s| s.swap(0, Ordering::Relaxed)).filter(|v| *v != 0).map(|v| format!("{v:#x}")).collect();
        let name = hashes.get(i).map_or_else(|| "?".into(), |&h| action_name(h));
        rows.push((n, i, format!("{name:<44} ctl {i:#05x}  reads {n:>7}  from {}", callers.join(" "))));
    }
    if rows.is_empty() {
        return;
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    let n = N.fetch_add(1, Ordering::Relaxed) + 1;
    let dir = std::path::Path::new(&std::env::var_os("APPDATA").unwrap_or_default()).join("larp-native").join("logs");
    let Ok(mut f) = std::fs::File::create(dir.join(format!("action-reads-{n}.txt"))) else { return };
    let _ = writeln!(f, "action reads {n} ({what}, {}): {} controls read", utc_ms(), rows.len());
    for (_, _, l) in &rows {
        let _ = writeln!(f, "{l}");
    }
    timeline_mark(&format!("action reads written: action-reads-{n}.txt ({what})"));
}

// ---------------------------------------------------------------------------
// 22q ALIASES: the game has 858 actions (hash table 0x6191240) but the pad's control set has only
// ~700 controls; the rest (e.g. INPUT_SELECT_WEAPON_* = weapon slots) have no control. The pad's
// action table (pad 0xAB778D0, +0x2A50 + 4 * action id: {u16 control, u8 stamp, u8 0}) says which
// control each action reads. "Alias INPUT_<A> = INPUT_<B>" points action A at action B's control
// with the game's own binder 0x2232a50(pad, hash A, control, stamp) (id from 0x2232aa0(hash)).
// B is a carrier: a control with keys of its own (e.g. an unused PC-only control with a created
// mapping). Checked first: INPUT_JUMP's entry must name the JUMP control. Re-applied when changed.
// ---------------------------------------------------------------------------

const PAD_ONE: usize = 0xAB7_78D0;
const ACTION_HASHES: usize = 0x619_1240;
const ACTION_COUNT: usize = 0x35a;
const ACTION_BIND: usize = 0x223_2a50;

fn alias_bindings() -> &'static [(u32, u32, String)] {
    static A: OnceLock<Vec<(u32, u32, String)>> = OnceLock::new();
    A.get_or_init(|| {
        let Some(path) = crate::native::bindings_path() else { return Vec::new() };
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut out = Vec::new();
        for line in text.lines() {
            let line = line.split(['#', ';']).next().unwrap_or("").trim();
            let Some((name, carrier)) = line.split_once('=') else { continue };
            let mut words = name.split_whitespace();
            let (Some(kw), Some(action), None) = (words.next(), words.next(), words.next()) else { continue };
            if !kw.eq_ignore_ascii_case("ALIAS") {
                continue;
            }
            out.push((action_hash(action), action_hash(carrier.trim()), action.to_ascii_uppercase()));
        }
        tracing::info!(aliases = %out.iter().map(|a| format!("{} ({:#010x}) -> {:#010x}", a.2, a.0, a.1)).collect::<Vec<_>>().join("; "), "native input: action aliases");
        out
    })
}

fn alias_pass(base: u64, c: &[u8], count: usize) {
    let aliases = alias_bindings();
    if aliases.is_empty() {
        return;
    }
    static STATE: AtomicU32 = AtomicU32::new(0); // 0 unchecked, 1 ok, 2 refused
    if STATE.load(Ordering::Relaxed) == 2 {
        return;
    }
    let Some(hb) = copy(base + ACTION_HASHES as u64, ACTION_COUNT * 4) else { return };
    let id_of = |hash: u32| (1..ACTION_COUNT).find(|&i| rd_u32(&hb, i * 4) == hash);
    let entry = |id: usize| copy(base + (PAD_ONE + 0x2A50 + id * 4) as u64, 4).map(|b| rd_u32(&b, 0));
    if STATE.load(Ordering::Relaxed) == 0 {
        // Layout check: JUMP's table entry names the control whose +0x128 is joaat(INPUT_JUMP).
        let jump = joaat("INPUT_JUMP");
        let ctl = (0..count).find(|&i| rd_u32(&c[i * CONTROL_SIZE..], 0x128) == jump);
        let got = id_of(jump).and_then(entry).map(|e| (e & 0xffff) as usize);
        let ok = ctl.is_some() && got == ctl;
        tracing::info!(ok, jump_ctl = ?ctl, table = ?got, "native input: action table check (aliases)");
        STATE.store(if ok { 1 } else { 2 }, Ordering::Relaxed);
        if !ok {
            return;
        }
    }
    // SAFETY: the game's own binder at its address in this build (checked layout above).
    let bind: extern "win64" fn(usize, u32, u16, u8) = unsafe { std::mem::transmute(base as usize + ACTION_BIND) };
    static LOGGED: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
    for (target, carrier, name) in aliases {
        let (Some(tid), Some(cid)) = (id_of(*target), id_of(*carrier)) else {
            if LOGGED.lock().map(|mut l| if l.contains(target) { false } else { l.push(*target); true }).unwrap_or(false) {
                tracing::warn!(action = %name, "native input: alias: action or carrier not in the game's action table");
            }
            continue;
        };
        let (Some(want), Some(now)) = (entry(cid), entry(tid)) else { continue };
        let ctl = (want & 0xffff) as u16;
        if usize::from(ctl) >= count || want == now {
            continue;
        }
        bind(base as usize + PAD_ONE, *target, ctl, (want >> 16) as u8);
        tracing::info!(action = %name, id = format_args!("{tid:#x}"), carrier_id = format_args!("{cid:#x}"), ctl = format_args!("{ctl:#x}"), before = format_args!("{now:#010x}"), after = format_args!("{want:#010x}"), "native input: action ALIASED to a carrier control");
    }
}

fn created_mappings_pass(
    base: u64,
    c: &[u8],
    count: usize,
    alloc: extern "win64" fn(usize, usize) -> usize,
    find_insert: extern "win64" fn(usize, *mut u8, *const u32) -> usize,
    append: extern "win64" fn(usize, usize, usize),
) {
    let ctl_of = |hash: u32| (0..count).find(|&i| rd_u32(&c[i * CONTROL_SIZE..(i + 1) * CONTROL_SIZE], 0x128) == hash);
    let anchor_of = |hash: u32| CREATE_ANCHORS.get().and_then(|a| a.iter().find(|x| x.0 == hash).map(|x| x.1)).unwrap_or_else(|| joaat("INPUT_ATTACK"));
    // The anchor's mapping: (owner context, active, stamp), an active one first.
    let anchor_mapping = |anchor: u32| -> Option<(u64, bool, u8)> {
        let mut found: Option<(u64, bool, u8)> = None;
        for m in mapping_candidates(base, c, count) {
            let Some(mb) = copy(m, 0x48) else { continue };
            let ctl = usize::from(u16::from_le_bytes([mb[0x18], mb[0x19]]));
            if ctl >= count || rd_u32(&c[ctl * CONTROL_SIZE..(ctl + 1) * CONTROL_SIZE], 0x128) != anchor {
                continue;
            }
            let active = mb[0x41] == 1;
            if found.is_none() || active {
                found = Some((rd_u64(&mb, 8), active, mb[0x1a]));
            }
            if active {
                break;
            }
        }
        found
    };
    let mut made = CREATED_MAPS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // Make the missing ones (once per action).
    for (hash, name, keys) in action_bindings() {
        if made.iter().any(|x| x.0 == *hash) {
            continue;
        }
        // 22o: only lines with an explicit "@ INPUT_ANCHOR" (22n also made on-foot mappings for
        // INPUT_CURSOR_ACCEPT / _CANCEL = Mouse1 / Mouse2, meant for menus).
        if !CREATE_ANCHORS.get().is_some_and(|a| a.iter().any(|x| x.0 == *hash)) {
            continue;
        }
        let Some(ctl) = ctl_of(*hash) else { continue };
        let obj = &c[ctl * CONTROL_SIZE..(ctl + 1) * CONTROL_SIZE];
        if rd_u32(obj, 4) != 0 {
            continue; // the game has mappings for it: the normal binding handles it
        }
        let anchor = anchor_of(*hash);
        let Some((ctx, _, stamp)) = anchor_mapping(anchor) else { continue };
        let src = action_button_source(keys);
        let set = alloc(8, 0x10 + 12);
        if set == 0 {
            continue;
        }
        // SAFETY: the game's fresh allocation; a one-entry set as the game lays them out.
        unsafe {
            let h = set as *mut u32;
            h.write_unaligned(1);
            h.add(1).write_unaligned(1);
            ((set + 8) as *mut u64).write_unaligned((set + 0x10) as u64);
            let e = (set + 0x10) as *mut u32;
            e.write_unaligned(src);
            e.add(1).write_unaligned(NO_SOURCE);
            e.add(2).write_unaligned(0);
        }
        // SAFETY: the game's own constructor at its address in this build (as the cursor mappings).
        let ctor: extern "win64" fn(usize, usize, *const u8) -> usize = unsafe { std::mem::transmute(base as usize + MAPPING_CTOR) };
        let id = [ctl as u8, (ctl >> 8) as u8, stamp, 0];
        let m = ctor(ctx as usize, set, id.as_ptr()) as u64;
        tracing::info!(action = %name, ctl = format_args!("{ctl:#x}"), source = format_args!("{src:#x}"), mapping = format_args!("{m:#x}"), context = format_args!("{ctx:#x}"), anchor = %action_name(anchor), "native input: mapping CREATED for an action the game left without one");
        made.push((*hash, m, src, anchor));
    }
    // Keep each active with its anchor, listed under its source while active.
    // SAFETY: the game's own function at its address in this build.
    let set_active: extern "win64" fn(usize, u8) = unsafe { std::mem::transmute(base as usize + MAPPING_SET_ACTIVE) };
    for &(_, m, src, anchor) in made.iter() {
        if m == 0 {
            continue;
        }
        let Some((_, anchor_active, _)) = anchor_mapping(anchor) else { continue };
        let Some(mb) = copy(m, 0x48) else { continue };
        let active = mb[0x41] == 1;
        if anchor_active != active {
            set_active(m as usize, u8::from(anchor_active));
        }
        if anchor_active {
            if let Some(val) = record_value(find_insert, base as usize, src) {
                if !list_has(val, m) {
                    append(val as usize, val as usize, m as usize);
                }
            }
        }
    }
}

fn action_blocked(hash: u32) -> bool {
    let _ = action_bindings();
    hash != 0 && BLOCKED.get().is_some_and(|b| b.contains(&hash))
}

/// (name hash, name, virtual keys) of every `INPUT_... = keys` line.
fn action_bindings() -> &'static [(u32, String, Vec<u32>)] {
    static A: OnceLock<Vec<(u32, String, Vec<u32>)>> = OnceLock::new();
    A.get_or_init(|| {
        let Some(path) = crate::native::bindings_path() else { return Vec::new() };
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut out = Vec::new();
        let mut blocked: Vec<u32> = Vec::new();
        let mut anchors: Vec<(u32, u32)> = Vec::new();
        for line in text.lines() {
            let line = line.split(['#', ';']).next().unwrap_or("").trim();
            let Some((name, keys)) = line.split_once('=') else { continue };
            let name = name.trim();
            if !name.to_ascii_uppercase().starts_with("INPUT_") {
                continue;
            }
            let hash = action_hash(name);
            // 22n: "... @ INPUT_<anchor>": the context that owns the anchor action's mapping owns
            // the mapping made for this action when the game has none (CREATE_ANCHORS).
            let keys = match keys.split_once('@') {
                Some((k, anchor)) => {
                    anchors.push((hash, action_hash(anchor.trim())));
                    k
                }
                None => keys,
            };
            if keys.split(',').any(|k| k.trim().eq_ignore_ascii_case("NONE")) && !blocked.contains(&hash) {
                blocked.push(hash);
            }
            let vks: Vec<u32> = keys.split(',').flat_map(key_sources).map(source_vk).filter(|v| *v != 0).collect();
            if !vks.is_empty() {
                out.push((hash, name.to_ascii_uppercase(), vks));
            }
        }
        for (_, _, vks) in &out {
            let _ = combo_source(vks);
            let _ = action_button_source(vks);
        }
        let txt: Vec<String> = out.iter().map(|(h, n, k)| format!("{n} ({h:#010x}) <- {k:x?}")).collect();
        tracing::info!(actions = %txt.join("; "), blocked = format_args!("{blocked:#010x?}"), "native input: bindings by action name (blocked: no pad-line keys)");
        let _ = BLOCKED.set(blocked);
        let _ = CREATE_ANCHORS.set(anchors);
        out
    })
}

/// A key source as the virtual key GetAsyncKeyState reads (mouse buttons 1/2/4/5/6).
fn source_vk(s: u32) -> u32 {
    match s {
        0x1000 => 0x01,
        0x1001 => 0x02,
        0x1002 => 0x04,
        0x1003 => 0x05,
        0x1004 => 0x06,
        s if s < 0x100 => s,
        _ => 0,
    }
}

fn action_keys_for(hash: u32) -> Vec<u32> {
    if hash == 0 {
        return Vec::new();
    }
    action_bindings().iter().filter(|a| a.0 == hash).flat_map(|a| a.2.iter().copied()).collect()
}

/// Logs each bound action name once when its control is first seen.
fn note_action_found(hash: u32) {
    static SEEN: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !seen.contains(&hash) {
        seen.push(hash);
        if let Some(a) = action_bindings().iter().find(|a| a.0 == hash) {
            tracing::info!(action = %a.1, blocked = action_blocked(hash), "native input: action found in the game's controls; bound");
        } else if action_blocked(hash) {
            tracing::info!(action = format_args!("{hash:#010x}"), "native input: action found in the game's controls; pad-line keys blocked");
        }
    }
}

/// Combined value copies: one analog source per key set (0x2200 + index), fed
/// 1.0 while ANY of its keys is held ([`feed_combos`]).
static COMBOS: std::sync::Mutex<Vec<Vec<u32>>> = std::sync::Mutex::new(Vec::new());
static COMBO_STATE: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];

/// In a combo's key set: the host pads' left / right trigger ([`crate::native::pad_trigger`]),
/// not a key (outside the virtual keys and the sources).
const PAD_LT_VK: u32 = 0x1_0000;
const PAD_RT_VK: u32 = 0x1_0001;

fn combo_source(keys: &[u32]) -> u32 {
    combo_of(keys.iter().map(|&k| source_vk(k)).filter(|v| *v != 0).collect())
}

/// For a pad trigger entry (`src` LT or RT): the combo of `keys` and that pad trigger, so the
/// pad's trigger still reaches the entry once the keys are its second source; `None` for others.
fn trigger_combo_source(keys: &[u32], src: u32) -> Option<u32> {
    let pad = match src {
        LT_SOURCE => PAD_LT_VK,
        RT_SOURCE => PAD_RT_VK,
        _ => return None,
    };
    let mut vks: Vec<u32> = keys.iter().map(|&k| source_vk(k)).filter(|v| *v != 0).collect();
    vks.push(pad);
    Some(combo_of(vks))
}

/// In a combo's key set: a pad button, `PAD_BUTTON_VK | ` its GameInput bit ([`NATIVE_PAD`]'s), held while the
/// title's pad has it ([`crate::native::pad_button`]).
const PAD_BUTTON_VK: u32 = 0x2_0000;

/// For a pad button entry (`src` one of [`NATIVE_PAD`]'s sources): the combo of `keys` and that button, so the
/// pad's button still reaches the entry once the keys are its second source (the R2 lesson of 1.3 RC4 for the
/// buttons: an INPUT_ action's by-name keys, such as the weapon wheel's, go on its LB entry); `None` for others.
fn button_combo_source(keys: &[u32], src: u32) -> Option<u32> {
    let bit = NATIVE_PAD.iter().find(|p| p.1 == src)?.0;
    let mut vks: Vec<u32> = keys.iter().map(|&k| source_vk(k)).filter(|v| *v != 0).collect();
    vks.push(PAD_BUTTON_VK | bit);
    Some(combo_of(vks))
}

/// A combo's value: 1.0 while any of its keys is `held`, else the largest of its pad triggers.
#[cfg(test)]
fn combo_value(vks: &[u32], held: impl Fn(u32) -> bool, trigger: impl Fn(bool) -> f32) -> f32 {
    combo_value_with(vks, held, trigger, |_| false)
}

/// [`combo_value`], its pad buttons `button(bit)` too (1.0 while held).
fn combo_value_with(vks: &[u32], held: impl Fn(u32) -> bool, trigger: impl Fn(bool) -> f32, button: impl Fn(u32) -> bool) -> f32 {
    vks.iter().fold(0.0, |v: f32, &vk| {
        v.max(match vk {
            PAD_LT_VK => trigger(false),
            PAD_RT_VK => trigger(true),
            _ if vk & PAD_BUTTON_VK != 0 => f32::from(u8::from(button(vk & !PAD_BUTTON_VK))),
            _ if held(vk) => 1.0,
            _ => 0.0,
        })
    })
}

/// Every pad entry `patch_seconds` gives a second source still hears the pad input it replaced: the triggers and
/// the buttons through their combo, the sticks through the sources fed with the pad's sticks (issue 240).
#[cfg(test)]
#[test]
fn every_second_source_hears_its_pad_input() {
    for &(bit, src, name) in &NATIVE_PAD {
        let combo = button_combo_source(&[0x51], src).unwrap();
        let vks = COMBOS.lock().unwrap()[(combo - 0x2200) as usize].clone();
        assert_eq!(vks, vec![0x51, PAD_BUTTON_VK | bit], "{name}");
        // The pad's button alone, the key alone, neither.
        assert_eq!(combo_value_with(&vks, |_| false, |_| 0.0, |b| b == bit), 1.0, "{name}: the pad");
        assert_eq!(combo_value_with(&vks, |vk| vk == 0x51, |_| 0.0, |_| false), 1.0, "{name}: the key");
        assert_eq!(combo_value_with(&vks, |_| false, |_| 0.0, |b| b != bit), 0.0, "{name}: another button");
    }
    // The triggers keep theirs (1.3 RC4); the sticks are no button.
    assert_eq!(button_combo_source(&[0x01], RT_SOURCE), None);
    assert!(trigger_combo_source(&[0x01], RT_SOURCE).is_some());
    for src in [LEFT_X, LEFT_Y, RIGHT_X, RIGHT_Y] {
        assert_eq!(button_combo_source(&[0x51], src), None);
        assert!(is_stick(src));
    }
}

#[cfg(test)]
#[test]
fn a_trigger_combo_hears_the_pad_and_the_mouse() {
    let rt = [0x01, PAD_RT_VK];
    // The pad's R2 alone, the mouse and keyboard idle: R2's value reaches the entry (RC4: none did).
    assert_eq!(combo_value(&rt, |_| false, |right| if right { 0.7 } else { 0.0 }), 0.7);
    // Mouse1 alone still shoots.
    assert_eq!(combo_value(&rt, |vk| vk == 0x01, |_| 0.0), 1.0);
    // Both, and neither.
    assert_eq!(combo_value(&rt, |vk| vk == 0x01, |_| 0.4), 1.0);
    assert_eq!(combo_value(&rt, |_| false, |_| 0.0), 0.0);
    // L2 is not R2's; a key-only combo hears no pad.
    assert_eq!(combo_value(&rt, |_| false, |right| if right { 0.0 } else { 1.0 }), 0.0);
    assert_eq!(combo_value(&[0x01], |_| false, |_| 1.0), 0.0);
    // Only the trigger entries get the pad in their combo.
    assert_eq!(trigger_combo_source(&[0x1000], 0x3007), None);
    let with_pad = trigger_combo_source(&[0x1000], RT_SOURCE).unwrap();
    assert_ne!(with_pad, combo_source(&[0x1000]), "Mouse1 alone elsewhere stays a key-only combo");
    assert_eq!(COMBOS.lock().unwrap()[(with_pad - 0x2200) as usize], vec![0x01, PAD_RT_VK]);
}

fn combo_of(vks: Vec<u32>) -> u32 {
    let mut combos = COMBOS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(i) = combos.iter().position(|c| *c == vks) {
        return 0x2200 + i as u32;
    }
    if combos.len() >= COMBO_STATE.len() {
        return 0x2200;
    }
    combos.push(vks);
    0x2200 + (combos.len() - 1) as u32
}

fn feed_combos() {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the game's own function at its address in this build.
    let set: extern "win64" fn(usize, *mut f32, u32, *const u32, f32) = unsafe { std::mem::transmute(base + KBM_SET_SOURCE) };
    let front = our_window_in_front();
    let combos = COMBOS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    for (n, vks) in combos.iter().enumerate() {
        // Keys while the game is in front; a pad trigger or button as the title's pad has it (as the sticks).
        let value = combo_value_with(vks, |vk| front && vk_down(vk), crate::native::pad_trigger, crate::native::pad_button);
        let mut state = f32::from_bits(COMBO_STATE[n].load(Ordering::Relaxed));
        if state == value {
            continue;
        }
        let flags: u32 = 3;
        set(base + KBM_DEVICE, &mut state, 0x2200 + n as u32, &flags, value);
        COMBO_STATE[n].store(value.to_bits(), Ordering::Relaxed);
    }
}

/// A plain mapping's pad entry (first one with a free second source, not a
/// stick) takes `combo` as its second source; same count. `true` if done.
fn patch_action(m: u64, entries: &[(u32, u32, u32)], combo: u32, alloc: extern "win64" fn(usize, usize) -> usize) -> bool {
    if entries.iter().any(|x| x.1 == combo) {
        return false;
    }
    let Some(idx) = entries.iter().position(|x| x.1 == NO_SOURCE && x.0 >= 0x3000 && !is_stick(x.0)) else { return false };
    let mut new_entries = entries.to_vec();
    new_entries[idx].1 = combo;
    let cnt = new_entries.len();
    let new_set = alloc(8, 0x10 + cnt * 12);
    if new_set == 0 {
        return false;
    }
    // SAFETY: the game's fresh allocation of that size; the mapping is the game's, written on
    // its input thread under its lock; same count, so its arrays stay as they are.
    unsafe {
        let hdr = new_set as *mut u32;
        hdr.write_unaligned(cnt as u32);
        hdr.add(1).write_unaligned(cnt as u32);
        ((new_set + 8) as *mut u64).write_unaligned((new_set + 0x10) as u64);
        for (j, &(a, b, c)) in new_entries.iter().enumerate() {
            let at = (new_set + 0x10 + j * 12) as *mut u32;
            at.write_unaligned(a);
            at.add(1).write_unaligned(b);
            at.add(2).write_unaligned(c);
        }
        std::sync::atomic::fence(Ordering::Release);
        ((m + 0x10) as *mut u64).write_volatile(new_set as u64);
    }
    true
}

/// Every control: id, name hash (+0x128, joaat of its INPUT_ name), and the
/// sources of its mappings, for naming them offline.
fn dump_all_controls(out: &mut String, base: u64) {
    use std::fmt::Write;
    let _ = writeln!(out, "\n== ALL CONTROLS: id, name hash, mapping sources");
    let Some(h) = copy(base + CONTROLS_COUNT as u64, 12) else { return };
    let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
    let Some(c) = (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten() else { return };
    for i in 0..count {
        let obj = &c[i * CONTROL_SIZE..(i + 1) * CONTROL_SIZE];
        let (n, mptr) = (rd_u32(obj, 4) as usize, rd_u64(obj, 8));
        let mut srcs: Vec<String> = Vec::new();
        if n > 0 && n <= 16 {
            if let Some(list) = copy(mptr, n * 8) {
                for k in 0..n {
                    let Some(mb) = copy(rd_u64(&list, k * 8), 0x18) else { continue };
                    let Some(sh) = copy(rd_u64(&mb, 0x10), 0x10) else { continue };
                    let (cnt, eptr) = (rd_u32(&sh, 4) as usize, rd_u64(&sh, 8));
                    if let Some(e) = (cnt > 0 && cnt <= 32).then(|| copy(eptr, cnt * 12)).flatten() {
                        for j in 0..cnt {
                            let (s, s2) = (rd_u32(&e, j * 12), rd_u32(&e, j * 12 + 4));
                            srcs.push(if s2 != NO_SOURCE { format!("{s:#x}+{s2:#x}") } else { format!("{s:#x}") });
                        }
                    }
                }
            }
        }
        let _ = writeln!(out, "  {i:#05x} {:#010x} {}", rd_u32(obj, 0x128), srcs.join(" "));
    }
}

/// Named actions' keys on plain mappings, as BUTTON-type sources of the KBM
/// device (0x1020 + n, the mouse-button range) with pressed 7 / released 0xb
/// events and 1.0 / 0.0, exactly as a mouse button arrives (native test 13:
/// W as an axis-type copy 0x2200 did not drive VEH_ACCELERATE; LMB 0x1000 did).
static ACTION_BUTTONS: std::sync::Mutex<Vec<Vec<u32>>> = std::sync::Mutex::new(Vec::new());
static ACTION_BUTTON_STATE: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];
/// 22o: button copy n as a KBM source: 0x1020..0x103f for 0..31, 0x1060..0x107f for 32..63
/// (0x1040 / 0x1041 are the menu-pointer cursor buttons; 22o needs more than 32 key sets).
fn button_src(n: usize) -> u32 {
    if n < 32 { 0x1020 + n as u32 } else { 0x1060 + (n - 32) as u32 }
}

fn action_button_source(keys: &[u32]) -> u32 {
    let vks: Vec<u32> = keys.iter().map(|&k| source_vk(k)).filter(|v| *v != 0).collect();
    let mut all = ACTION_BUTTONS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(i) = all.iter().position(|c| *c == vks) {
        return button_src(i);
    }
    if all.len() >= ACTION_BUTTON_STATE.len() {
        tracing::warn!("native input: more than 64 different by-name key sets; extra ones share slot 0");
        return button_src(0);
    }
    all.push(vks);
    button_src(all.len() - 1)
}

fn feed_action_buttons() {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the game's own function at its address in this build.
    let set: extern "win64" fn(usize, *mut f32, u32, *const u32, f32) = unsafe { std::mem::transmute(base + KBM_SET_SOURCE) };
    let front = our_window_in_front();
    let all = ACTION_BUTTONS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    for (n, vks) in all.iter().enumerate() {
        let down = front && vks.iter().any(|&vk| vk_down(vk));
        let value: f32 = if down { 1.0 } else { 0.0 };
        let mut state = f32::from_bits(ACTION_BUTTON_STATE[n].load(Ordering::Relaxed));
        if state == value {
            continue;
        }
        let flags: u32 = if down { 7 } else { 0xb };
        set(base + KBM_DEVICE, &mut state, button_src(n), &flags, value);
        ACTION_BUTTON_STATE[n].store(value.to_bits(), Ordering::Relaxed);
    }
}

/// Press log, for keys and mouse buttons near the named actions: each named
/// action's control result list (+0xd0: cap, count, ptr; 8-byte entries, what
/// game code reads) and each of its mappings' entries and per-entry result list
/// (+0x28), to see where a key's press stops (native test 14: W in VEH_ACCELERATE).
fn log_action_states(vk: u32) {
    if !(vk <= 0x06 || action_bindings().iter().any(|a| a.2.contains(&vk))) {
        return;
    }
    let base = BASE.load(Ordering::Relaxed) as u64;
    let Some(h) = copy(base + CONTROLS_COUNT as u64, 12) else { return };
    let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
    let Some(c) = (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten() else { return };
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    for i in 0..count {
        let obj = &c[i * CONTROL_SIZE..(i + 1) * CONTROL_SIZE];
        let hash = rd_u32(obj, 0x128);
        let Some(a) = action_bindings().iter().find(|a| a.0 == hash) else { continue };
        if !a.1.starts_with("INPUT_VEH") {
            continue;
        }
        let (rn, rp) = (rd_u32(obj, 0xd4) as usize, rd_u64(obj, 0xd8));
        let results = (rn > 0 && rn <= 8).then(|| copy(rp, rn * 8)).flatten().map_or("?".into(), |b| hex(&b));
        let mut parts = vec![format!("{} ctl {i:#x} flags158 {:#x} results[{rn}] {results} raw d0 {}", a.1, rd_u32(obj, 0x158), hex(&obj[0xd0..0x100]))];
        let (n, mptr) = (rd_u32(obj, 4) as usize, rd_u64(obj, 8));
        if let Some(list) = (n > 0 && n <= 16).then(|| copy(mptr, n * 8)).flatten() {
            for k in 0..n {
                let m = rd_u64(&list, k * 8);
                let Some(mb) = copy(m, 0x60) else { continue };
                let Some(sh) = copy(rd_u64(&mb, 0x10), 0x10) else { continue };
                let (cnt, eptr) = (rd_u32(&sh, 4) as usize, rd_u64(&sh, 8));
                let ents = (cnt > 0 && cnt <= 16).then(|| copy(eptr, cnt * 12)).flatten().map_or(String::new(), |e| {
                    (0..cnt).map(|j| format!("{:#x}+{:#x}", rd_u32(&e, j * 12), rd_u32(&e, j * 12 + 4))).collect::<Vec<_>>().join(",")
                });
                let (mrn, mrp) = (rd_u32(&mb, 0x2c) as usize, rd_u64(&mb, 0x30));
                let mres = (mrn > 0 && mrn <= 16).then(|| copy(mrp, mrn * 8)).flatten().map_or("?".into(), |b| hex(&b));
                parts.push(format!("map {m:#x} vt+{:#x} act {} st {} ents [{ents}] res[{mrn}] {mres} st48 {}/{}", rd_u64(&mb, 0).wrapping_sub(base), mb[0x41], rd_u32(&mb, 0x1c), rd_u32(&mb, 0x48), rd_u32(&mb, 0x4c)));
            }
        }
        tracing::info!("native input: action state: {}", parts.join(" | "));
    }
}

/// Mapping objects to patch: every control's own list, plus every mapping the
/// records of the pad sources (0x3000-0x3013) list in A or B. Deduplicated.
fn mapping_candidates(base: u64, c: &[u8], count: usize) -> Vec<u64> {
    mapping_candidates_of(base, c, count, false)
}

/// As [`mapping_candidates`]; `all_sources`: the records of every source, not only the pad's.
fn mapping_candidates_of(base: u64, c: &[u8], count: usize, all_sources: bool) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    for i in 0..count {
        let obj = &c[i * CONTROL_SIZE..(i + 1) * CONTROL_SIZE];
        let (n, mptr) = (rd_u32(obj, 4) as usize, rd_u64(obj, 8));
        if n == 0 || n > 16 {
            continue;
        }
        if let Some(list) = copy(mptr, n * 8) {
            out.extend((0..n).map(|k| rd_u64(&list, k * 8)));
        }
    }
    if let Some(h) = copy(base + SOURCES_CAP as u64, 16) {
        let (groups, gptr) = (rd_u32(&h, 0) as usize & 0x0fff_ffff, rd_u64(&h, 8));
        if let Some(m) = (groups > 0 && groups < 4096).then(|| copy(gptr, groups * 0x790)).flatten() {
            for g in 0..groups {
                let blk = &m[g * 0x790..(g + 1) * 0x790];
                for j in 0..16 {
                    let r = &blk[0x10 + j * 0x78..0x10 + (j + 1) * 0x78];
                    if blk[j] >= 0x80 || (!all_sources && !(0x3000..=0x3013).contains(&rd_u32(r, 0))) {
                        continue;
                    }
                    for (n, p) in [(rd_u32(r, 0xc) as usize, rd_u64(r, 0x10)), (rd_u32(r, 0x1c) as usize, rd_u64(r, 0x20))] {
                        if n == 0 || n > 256 {
                            continue;
                        }
                        if let Some(l) = copy(p, n * 8) {
                            out.extend((0..n).map(|q| rd_u64(&l, q * 8)));
                        }
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out.retain(|&m| m > 0x1_0000 && (m >> 47) == 0);
    out
}

// ---------------------------------------------------------------------------
// Input atlas (F7) and "what fired" (F8): names, contexts, live states.
// ---------------------------------------------------------------------------

/// GTA V's INPUT_ names (GTA VI keeps the scheme: names hash to a control's
/// +0x128). Unknown hashes stay hex.
const KNOWN_NAMES: &[&str] = &[
    "NEXT_CAMERA", "LOOK_LR", "LOOK_UD", "LOOK_UP_ONLY", "LOOK_DOWN_ONLY", "LOOK_LEFT_ONLY", "LOOK_RIGHT_ONLY",
    "CINEMATIC_SLOWMO", "SCRIPTED_FLY_UD", "SCRIPTED_FLY_LR", "SCRIPTED_FLY_ZUP", "SCRIPTED_FLY_ZDOWN",
    "WEAPON_WHEEL_UD", "WEAPON_WHEEL_LR", "WEAPON_WHEEL_NEXT", "WEAPON_WHEEL_PREV", "SELECT_NEXT_WEAPON",
    "SELECT_PREV_WEAPON", "SKIP_CUTSCENE", "CHARACTER_WHEEL", "MULTIPLAYER_INFO", "SPRINT", "JUMP", "ENTER",
    "ATTACK", "AIM", "LOOK_BEHIND", "PHONE", "SPECIAL_ABILITY", "SPECIAL_ABILITY_SECONDARY", "MOVE_LR", "MOVE_UD",
    "MOVE_UP_ONLY", "MOVE_DOWN_ONLY", "MOVE_LEFT_ONLY", "MOVE_RIGHT_ONLY", "DUCK", "SELECT_WEAPON", "PICKUP",
    "SNIPER_ZOOM", "SNIPER_ZOOM_IN_ONLY", "SNIPER_ZOOM_OUT_ONLY", "SNIPER_ZOOM_IN_SECONDARY", "SNIPER_ZOOM_OUT_SECONDARY",
    "COVER", "RELOAD", "TALK", "DETONATE", "HUD_SPECIAL", "ARREST", "ACCURATE_AIM", "CONTEXT", "CONTEXT_SECONDARY",
    "WEAPON_SPECIAL", "WEAPON_SPECIAL_TWO", "DIVE", "DROP_WEAPON", "DROP_AMMO", "THROW_GRENADE", "VEH_MOVE_LR",
    "VEH_MOVE_UD", "VEH_MOVE_UP_ONLY", "VEH_MOVE_DOWN_ONLY", "VEH_MOVE_LEFT_ONLY", "VEH_MOVE_RIGHT_ONLY",
    "VEH_SPECIAL", "VEH_GUN_LR", "VEH_GUN_UD", "VEH_AIM", "VEH_ATTACK", "VEH_ATTACK2", "VEH_ACCELERATE", "VEH_BRAKE",
    "VEH_DUCK", "VEH_HEADLIGHT", "VEH_EXIT", "VEH_HANDBRAKE", "VEH_HOTWIRE_LEFT", "VEH_HOTWIRE_RIGHT", "VEH_LOOK_BEHIND",
    "VEH_CIN_CAM", "VEH_NEXT_RADIO", "VEH_PREV_RADIO", "VEH_NEXT_RADIO_TRACK", "VEH_PREV_RADIO_TRACK", "VEH_RADIO_WHEEL",
    "VEH_HORN", "VEH_FLY_THROTTLE_UP", "VEH_FLY_THROTTLE_DOWN", "VEH_FLY_YAW_LEFT", "VEH_FLY_YAW_RIGHT",
    "VEH_PASSENGER_AIM", "VEH_PASSENGER_ATTACK", "VEH_SPECIAL_ABILITY_FRANKLIN", "VEH_STUNT_UD", "VEH_CINEMATIC_UD",
    "VEH_CINEMATIC_UP_ONLY", "VEH_CINEMATIC_DOWN_ONLY", "VEH_CINEMATIC_LR", "VEH_SELECT_NEXT_WEAPON",
    "VEH_SELECT_PREV_WEAPON", "VEH_ROOF", "VEH_JUMP", "VEH_GRAPPLING_HOOK", "VEH_SHUFFLE", "VEH_DROP_PROJECTILE",
    "VEH_MOUSE_CONTROL_OVERRIDE", "VEH_FLY_ROLL_LR", "VEH_FLY_ROLL_LEFT_ONLY", "VEH_FLY_ROLL_RIGHT_ONLY",
    "VEH_FLY_PITCH_UD", "VEH_FLY_PITCH_UP_ONLY", "VEH_FLY_PITCH_DOWN_ONLY", "VEH_FLY_UNDERCARRIAGE",
    "VEH_FLY_ATTACK", "VEH_FLY_SELECT_NEXT_WEAPON", "VEH_FLY_SELECT_PREV_WEAPON", "VEH_FLY_SELECT_TARGET_LEFT",
    "VEH_FLY_SELECT_TARGET_RIGHT", "VEH_FLY_ATTACK_CAMERA", "VEH_FLY_DUCK", "VEH_FLY_ATTACK2", "VEH_FLY_MOUSE_CONTROL_OVERRIDE",
    "VEH_SUB_TURN_LR", "VEH_SUB_TURN_LEFT_ONLY", "VEH_SUB_TURN_RIGHT_ONLY", "VEH_SUB_PITCH_UD", "VEH_SUB_THROTTLE_UP",
    "VEH_SUB_THROTTLE_DOWN", "VEH_SUB_ASCEND", "VEH_SUB_DESCEND", "VEH_PUSHBIKE_PEDAL", "VEH_PUSHBIKE_SPRINT",
    "VEH_PUSHBIKE_FRONT_BRAKE", "VEH_PUSHBIKE_REAR_BRAKE", "VEH_BIKE_WINGS", "VEH_TRANSFORM", "VEH_PARACHUTE",
    "VEH_FLY_TRANSFORM", "VEH_CAR_JUMP", "VEH_ROCKET_BOOST", "VEH_FLY_BOOST", "VEH_HYDRAULICS_CONTROL_TOGGLE",
    "MELEE_ATTACK_LIGHT", "MELEE_ATTACK_HEAVY", "MELEE_ATTACK_ALTERNATE", "MELEE_BLOCK", "MELEE_ATTACK1",
    "MELEE_ATTACK2", "PARACHUTE_DEPLOY", "PARACHUTE_DETACH", "PARACHUTE_TURN_LR", "PARACHUTE_TURN_LEFT_ONLY",
    "PARACHUTE_TURN_RIGHT_ONLY", "PARACHUTE_PITCH_UD", "PARACHUTE_PITCH_UP_ONLY", "PARACHUTE_PITCH_DOWN_ONLY",
    "PARACHUTE_BRAKE_LEFT", "PARACHUTE_BRAKE_RIGHT", "PARACHUTE_SMOKE", "PARACHUTE_PRECISION_LANDING",
    "MAP", "SELECT_WEAPON_UNARMED", "SELECT_WEAPON_MELEE", "SELECT_WEAPON_HANDGUN", "SELECT_WEAPON_SHOTGUN",
    "SELECT_WEAPON_SMG", "SELECT_WEAPON_AUTO_RIFLE", "SELECT_WEAPON_SNIPER", "SELECT_WEAPON_HEAVY",
    "SELECT_WEAPON_SPECIAL", "SELECT_CHARACTER_MICHAEL", "SELECT_CHARACTER_FRANKLIN", "SELECT_CHARACTER_TREVOR",
    "SELECT_CHARACTER_MULTIPLAYER", "SAVE_REPLAY_CLIP", "SPECIAL_ABILITY_PC", "CELLPHONE_UP", "CELLPHONE_DOWN",
    "CELLPHONE_LEFT", "CELLPHONE_RIGHT", "CELLPHONE_SELECT", "CELLPHONE_CANCEL", "CELLPHONE_OPTION",
    "CELLPHONE_EXTRA_OPTION", "CELLPHONE_SCROLL_FORWARD", "CELLPHONE_SCROLL_BACKWARD", "CELLPHONE_CAMERA_FOCUS_LOCK",
    "CELLPHONE_CAMERA_GRID", "CELLPHONE_CAMERA_SELFIE", "CELLPHONE_CAMERA_DOF", "CELLPHONE_CAMERA_EXPRESSION",
    "FRONTEND_DOWN", "FRONTEND_UP", "FRONTEND_LEFT", "FRONTEND_RIGHT", "FRONTEND_RDOWN", "FRONTEND_RUP",
    "FRONTEND_RLEFT", "FRONTEND_RRIGHT", "FRONTEND_AXIS_X", "FRONTEND_AXIS_Y", "FRONTEND_RIGHT_AXIS_X",
    "FRONTEND_RIGHT_AXIS_Y", "FRONTEND_PAUSE", "FRONTEND_PAUSE_ALTERNATE", "FRONTEND_ACCEPT", "FRONTEND_CANCEL",
    "FRONTEND_X", "FRONTEND_Y", "FRONTEND_LB", "FRONTEND_RB", "FRONTEND_LT", "FRONTEND_RT", "FRONTEND_LS",
    "FRONTEND_RS", "FRONTEND_LEADERBOARD", "FRONTEND_SOCIAL_CLUB", "FRONTEND_SOCIAL_CLUB_SECONDARY",
    "FRONTEND_DELETE", "FRONTEND_ENDSCREEN_ACCEPT", "FRONTEND_ENDSCREEN_EXPAND", "FRONTEND_SELECT",
    "SCRIPT_LEFT_AXIS_X", "SCRIPT_LEFT_AXIS_Y", "SCRIPT_RIGHT_AXIS_X", "SCRIPT_RIGHT_AXIS_Y", "SCRIPT_RUP",
    "SCRIPT_RDOWN", "SCRIPT_RLEFT", "SCRIPT_RRIGHT", "SCRIPT_LB", "SCRIPT_RB", "SCRIPT_LT", "SCRIPT_RT",
    "SCRIPT_LS", "SCRIPT_RS", "SCRIPT_PAD_UP", "SCRIPT_PAD_DOWN", "SCRIPT_PAD_LEFT", "SCRIPT_PAD_RIGHT",
    "SCRIPT_SELECT", "CURSOR_ACCEPT", "CURSOR_CANCEL", "CURSOR_X", "CURSOR_Y", "CURSOR_SCROLL_UP",
    "CURSOR_SCROLL_DOWN", "ENTER_CHEAT_CODE", "INTERACTION_MENU", "MP_TEXT_CHAT_ALL", "MP_TEXT_CHAT_TEAM",
    "MP_TEXT_CHAT_FRIENDS", "MP_TEXT_CHAT_CREW", "PUSH_TO_TALK", "CREATOR_LS", "CREATOR_RS", "CREATOR_LT",
    "CREATOR_RT", "CREATOR_MENU_TOGGLE", "CREATOR_ACCEPT", "CREATOR_DELETE", "ATTACK2", "RAPPEL_JUMP",
    "RAPPEL_LONG_JUMP", "RAPPEL_SMASH_WINDOW", "PREV_WEAPON", "NEXT_WEAPON", "MELEE_ATTACK3", "MELEE_ATTACK4",
    "WHISTLE", "FEED_INTERACT_HOLD", "HORSE_SPRINT", "HORSE_JUMP", "INTERACT", "INTERACT_HOLD", "INSPECT",
    "PLAYER_MENU", "QUICK_SELECT", "PARTNER", "PARTNER_COMMAND", "RADIO_WHEEL", "LOADOUT", "REST", "CROUCH",
    "VEH_SIGNAL_LEFT", "VEH_SIGNAL_RIGHT", "VEH_INDICATOR_LEFT", "VEH_INDICATOR_RIGHT", "VEH_CRUISE_CONTROL",
    "VEH_SPEED_LIMITER", "VEH_LIGHTS", "VEH_GEAR_UP", "VEH_GEAR_DOWN", "VEH_DRIFT", "VEH_GESTURE", "GESTURE",
    "EMOTE", "PHOTO_MODE", "CAMERA", "PHONE_CAMERA",
];

/// "NAME" for a known hash, else the hash in hex.
fn action_name(hash: u32) -> String {
    // 22j: plus every name in action-names.txt next to the bindings file (285 found names).
    static TABLE: OnceLock<Vec<(u32, String)>> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t: Vec<(u32, String)> = KNOWN_NAMES.iter().map(|n| (joaat(&format!("INPUT_{n}")), (*n).to_owned())).collect();
        let file = crate::native::bindings_path().and_then(|p| std::path::Path::new(&p).parent().map(|d| d.join("action-names.txt")));
        let text = file.and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        let before = t.len();
        for line in text.lines() {
            let n = line.split(['#', ';']).next().unwrap_or("").trim();
            let Some(short) = n.strip_prefix("INPUT_").or_else(|| n.strip_prefix("input_")) else { continue };
            let h = joaat(n);
            if !t.iter().any(|x| x.0 == h) {
                t.push((h, short.to_ascii_uppercase()));
            }
        }
        tracing::info!(known = before, added = t.len() - before, "native input: action names for the probes (KNOWN_NAMES + action-names.txt)");
        t
    });
    t.iter().find(|x| x.0 == hash).map_or_else(|| format!("{hash:#010x}"), |x| x.1.clone())
}

/// A source id in words: pad buttons, keys (virtual key), mouse, our sources.
fn source_name(s: u32) -> String {
    const PAD: [&str; 20] = ["LS?", "RS?", "pad+2", "pad+3", "Y", "B", "A", "X", "LB", "LT", "LS", "RB", "RT", "RS", "View", "Menu", "LX", "LY", "RX", "RY"];
    match s {
        0x3000 => "Dpad-Up".into(),
        0x3001 => "Dpad-Right".into(),
        0x3002 => "Dpad-Down".into(),
        0x3003 => "Dpad-Left".into(),
        0x3004..=0x3013 => format!("pad-{}", PAD[(s - 0x3000) as usize]),
        0x1000..=0x1007 => format!("mouse{}", s - 0x1000 + 1),
        0x1020..=0x103f => format!("keybtn{}", s - 0x1020),
        0x1060..=0x107f => format!("keybtn{}", s - 0x1060 + 32),
        0x2000 => "moveX".into(),
        0x2001 => "moveY".into(),
        0x2020..=0x202f => format!("axis{}", s - 0x2020),
        0x2004 => "wheelX".into(),
        0x2005 => "wheelY".into(),
        0x2100..=0x21ff => format!("val({:#x})", s - 0x2100),
        0x2200..=0x223f => format!("combo{}", s - 0x2200),
        0x0001..=0x00ff => format!("key{s:#x}"),
        NO_SOURCE => "-".into(),
        _ => format!("{s:#x}"),
    }
}

/// One line per mapping for the atlas: action, kind, active, state, entries.
fn mapping_line(base: u64, c: &[u8], count: usize, m: u64) -> Option<(u64, bool, String)> {
    let mb = copy(m, 0x48)?;
    let ctl = usize::from(u16::from_le_bytes([mb[0x18], mb[0x19]]));
    let hash = if ctl < count { rd_u32(&c[ctl * CONTROL_SIZE..(ctl + 1) * CONTROL_SIZE], 0x128) } else { 0 };
    let kind = match rd_u64(&mb, 0).wrapping_sub(base) {
        CLASS_PLAIN => "plain",
        CLASS_STEPS => "steps",
        CLASS_THRESHOLD => "thresh",
        _ => "other",
    };
    let sh = copy(rd_u64(&mb, 0x10), 0x10)?;
    let (cnt, eptr) = (rd_u32(&sh, 4) as usize, rd_u64(&sh, 8));
    let ents = (cnt > 0 && cnt <= 32).then(|| copy(eptr, cnt * 12)).flatten().map_or(String::new(), |e| {
        (0..cnt)
            .map(|j| {
                let (a, b, md) = (rd_u32(&e, j * 12), rd_u32(&e, j * 12 + 4), rd_u32(&e, j * 12 + 8) & 0xff);
                if b == NO_SOURCE { format!("{} m{md}", source_name(a)) } else { format!("{}+{} m{md}", source_name(a), source_name(b)) }
            })
            .collect::<Vec<_>>()
            .join(", ")
    });
    let active = mb[0x41] == 1;
    Some((rd_u64(&mb, 8), active, format!("{:<28} ctl {ctl:#05x} {kind:<6} {} st {} : {ents}", action_name(hash), if active { "ACTIVE" } else { "off   " }, rd_u32(&mb, 0x1c))))
}

/// F7 atlas: every mapping (controls' lists and every source record's lists),
/// grouped by its owner (the input context), active contexts first.
fn dump_atlas(out: &mut String, base: u64) {
    use std::fmt::Write;
    let Some(h) = copy(base + CONTROLS_COUNT as u64, 12) else { return };
    let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
    let Some(c) = (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten() else { return };
    let cands = mapping_candidates_of(base, &c, count, true);
    let mut groups: std::collections::BTreeMap<u64, Vec<(bool, String)>> = Default::default();
    for m in cands {
        if let Some((owner, active, line)) = mapping_line(base, &c, count, m) {
            groups.entry(owner).or_default().push((active, line));
        }
    }
    let mut order: Vec<(u64, usize, usize)> = groups.iter().map(|(o, v)| (*o, v.iter().filter(|x| x.0).count(), v.len())).collect();
    order.sort_by_key(|x| (std::cmp::Reverse(x.1), x.0));
    let _ = writeln!(out, "\n== ATLAS: every mapping by owner (input context); {} contexts", order.len());
    for (owner, act, total) in order {
        let ob = copy(owner, 0x140);
        let ovt = ob.as_ref().map_or(0, |b| rd_u64(b, 0).wrapping_sub(base));
        let extra = ob.as_ref().map_or(String::new(), |b| format!("type {:#x} prio {:#x}/{:#x}", rd_u32(b, 0x10), rd_u32(b, 0x130), rd_u32(b, 0x134)));
        let _ = writeln!(out, "\n-- context {owner:#x} vt+{ovt:#x} {extra}: {act} active of {total}");
        let mut lines = groups.remove(&owner).unwrap_or_default();
        lines.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for (_, l) in lines {
            let _ = writeln!(out, "   {l}");
        }
    }
}

// F8 "what fired": per press, the mappings whose state changed within 8 frames.
static FIRE_SNAPSHOT: std::sync::Mutex<Vec<(u64, u32)>> = std::sync::Mutex::new(Vec::new());
static FIRE_PENDING: AtomicU32 = AtomicU32::new(0);
static FIRE_KEY: AtomicU32 = AtomicU32::new(0);

fn fire_states() -> Vec<(u64, u32)> {
    let base = BASE.load(Ordering::Relaxed) as u64;
    let Some(h) = copy(base + CONTROLS_COUNT as u64, 12) else { return Vec::new() };
    let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
    let Some(c) = (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten() else { return Vec::new() };
    mapping_candidates_of(base, &c, count, true)
        .into_iter()
        .filter_map(|m| copy(m + 0x1c, 4).map(|b| (m, rd_u32(&b, 0))))
        .collect()
}

/// Called on a press (press log on): snapshot now, compare in 8 frames.
fn fire_begin(vk: u32) {
    *FIRE_SNAPSHOT.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = fire_states();
    FIRE_KEY.store(vk, Ordering::Relaxed);
    FIRE_PENDING.store(8, Ordering::Relaxed);
}

/// Each frame: when the 8 frames are up, log the mappings whose state changed.
fn fire_tick() {
    let left = FIRE_PENDING.load(Ordering::Relaxed);
    if left == 0 {
        return;
    }
    FIRE_PENDING.store(left - 1, Ordering::Relaxed);
    if left != 1 {
        return;
    }
    let before = std::mem::take(&mut *FIRE_SNAPSHOT.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    let after = fire_states();
    let base = BASE.load(Ordering::Relaxed) as u64;
    let Some(h) = copy(base + CONTROLS_COUNT as u64, 12) else { return };
    let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
    let Some(c) = (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten() else { return };
    let mut fired: Vec<String> = Vec::new();
    for (m, st) in &after {
        let old = before.iter().find(|b| b.0 == *m).map_or(u32::MAX, |b| b.1);
        if old != *st {
            if let Some((_, _, line)) = mapping_line(base, &c, count, *m) {
                fired.push(format!("{old}->{st} {line}"));
            }
        }
    }
    tracing::info!("native input: FIRED by key {:#x}: {} change(s){}", FIRE_KEY.load(Ordering::Relaxed), fired.len(), fired.iter().map(|l| format!("\n      {l}")).collect::<String>());
}

// ---------------------------------------------------------------------------
// Input timeline (with the F8 press log): every key and mouse button down/up,
// polled each millisecond on a thread of its own, UTC with milliseconds (the
// same clock as play.log), to input-timeline.txt in the logs folder.
// ---------------------------------------------------------------------------

static TIMELINE_STARTED: std::sync::Once = std::sync::Once::new();

/// UTC time of day as HH:MM:SS.mmm (play.log's clock).
fn utc_ms() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let ms = now.as_millis() % 86_400_000;
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

fn vk_name(vk: u32) -> String {
    let named = match vk {
        0x01 => "Mouse1(LMB)", 0x02 => "Mouse2(RMB)", 0x04 => "Mouse3(MMB)", 0x05 => "Mouse4", 0x06 => "Mouse5",
        0x08 => "Backspace", 0x09 => "Tab", 0x0d => "Enter", 0x10 => "Shift", 0x11 => "Ctrl", 0x12 => "Alt",
        0x14 => "CapsLock", 0x1b => "Esc", 0x20 => "Space", 0x25 => "Left", 0x26 => "Up", 0x27 => "Right", 0x28 => "Down",
        0xa0 => "LShift", 0xa1 => "RShift", 0xa2 => "LCtrl", 0xa3 => "RCtrl", 0xa4 => "LAlt", 0xa5 => "RAlt",
        0x70..=0x87 => return format!("F{}", vk - 0x6f),
        0x30..=0x39 | 0x41..=0x5a => return char::from(vk as u8).to_string(),
        _ => return format!("vk{vk:#04x}"),
    };
    named.into()
}

fn start_timeline() {
    TIMELINE_STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("larp-input-timeline".into()).spawn(|| {
            use std::io::Write;
            use windows_sys::Win32::Foundation::POINT;
            use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
            let dir = std::path::Path::new(&std::env::var_os("APPDATA").unwrap_or_default()).join("larp-native").join("logs");
            let _ = std::fs::create_dir_all(&dir);
            let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("input-timeline.txt")) else { return };
            let mut held = [false; 256];
            let mut was_on = false;
            let mut last_pos = (i32::MIN, i32::MIN);
            loop {
                let on = PRESS_LOG.load(Ordering::Relaxed);
                // Raw mouse counts / wheel since the last tick (drained also when not recording).
                let (mx, my, mw) = crate::native::timeline_mouse();
                for mark in std::mem::take(&mut *TIMELINE_MARKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)) {
                    let _ = writeln!(file, "{mark}");
                }
                if on != was_on {
                    let _ = writeln!(file, "{}  ==== recording {} ====", utc_ms(), if on { "ON (F8)" } else { "OFF (F8)" });
                    let _ = file.flush();
                    was_on = on;
                }
                if !on {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                }
                let front = our_window_in_front();
                for vk in 1u32..255 {
                    // Skip the generic Shift/Ctrl/Alt (the left/right ones are logged).
                    if matches!(vk, 0x10 | 0x11 | 0x12) {
                        continue;
                    }
                    // SAFETY: a plain query.
                    let down = front && unsafe { GetAsyncKeyState(vk as i32) } < 0;
                    if down != held[vk as usize] {
                        held[vk as usize] = down;
                        let note = match (vk, down) {
                            (0x76, true) => "   <- F7 dump",
                            _ => "",
                        };
                        let _ = writeln!(file, "{}  {:<4} {}{note}", utc_ms(), if down { "down" } else { "up" }, vk_name(vk));
                    }
                }
                if mx != 0 || my != 0 || mw != 0 {
                    let _ = writeln!(file, "{}  mouse raw {mx} {my}{}", utc_ms(), if mw != 0 { format!(" wheel {mw}") } else { String::new() });
                }
                if front && !crate::native::mouse_captured() {
                    let mut p = POINT { x: 0, y: 0 };
                    // SAFETY: a plain query into our POINT.
                    if unsafe { GetCursorPos(&mut p) } != 0 && (p.x, p.y) != last_pos {
                        last_pos = (p.x, p.y);
                        let _ = writeln!(file, "{}  pointer {} {}", utc_ms(), p.x, p.y);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "native input: no input timeline thread");
        }
    });
}

/// While recording: the set of input contexts with an active mapping, as a
/// signature; a change (car, menu, cutscene) writes an atlas dump by itself.
fn context_signature() -> u64 {
    let base = BASE.load(Ordering::Relaxed) as u64;
    let Some(h) = copy(base + CONTROLS_COUNT as u64, 12) else { return 0 };
    let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
    let Some(c) = (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten() else { return 0 };
    let mut owners: Vec<u64> = mapping_candidates_of(base, &c, count, true)
        .into_iter()
        .filter_map(|m| copy(m, 0x48).filter(|mb| mb[0x41] == 1).map(|mb| rd_u64(&mb, 8)))
        .collect();
    owners.sort_unstable();
    owners.dedup();
    owners.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, o| (h ^ o).wrapping_mul(0x100_0000_01b3))
}

/// Each frame while recording: every 30 frames, dump when the contexts changed
/// (at most once per 2 s).
fn auto_dump_tick() {
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    static LAST: AtomicU64 = AtomicU64::new(0);
    static LAST_AT: OnceLock<std::sync::Mutex<std::time::Instant>> = OnceLock::new();
    if FRAMES.fetch_add(1, Ordering::Relaxed) % 30 != 0 {
        return;
    }
    let sig = context_signature();
    if sig == 0 || LAST.swap(sig, Ordering::Relaxed) == sig {
        return;
    }
    let at = LAST_AT.get_or_init(|| std::sync::Mutex::new(std::time::Instant::now() - std::time::Duration::from_secs(10)));
    let mut at = at.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if at.elapsed() >= std::time::Duration::from_secs(2) {
        *at = std::time::Instant::now();
        drop(at);
        timeline_mark("situation changed: atlas dump");
        dump();
    }
}

/// A marker line in the input timeline.
static TIMELINE_MARKS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
fn timeline_mark(what: &str) {
    TIMELINE_MARKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!("{}  ==== {what} ====", utc_ms()));
}

// ---------------------------------------------------------------------------
// Menu pointer (LARP_MENU_POINTER=1, options.ini menu_pointer = on): EXPERIMENT.
// GTA VI keeps the PC cursor actions (INPUT_CURSOR_X / _Y / _ACCEPT / _CANCEL)
// with NO mappings on console. Native input creates one mapping for each with
// the game's own constructor (0x1405630, owner = the frontend context), bound
// to our sources (cursor position 0..1, mouse buttons), activates it while the
// frontend context is active (0x1d6990) and lists it under its sources. The UI
// message ctor (0x57e5c30) is hooked to set its pointer flag, so screens run
// their pointer loop (0x22bf310) instead of pad navigation.
// ---------------------------------------------------------------------------

const MAPPING_CTOR: usize = 0x140_5630;
const MAPPING_SET_ACTIVE: usize = 0x1d_6990;
const UI_MSG_CTOR: usize = 0x57e_5c30;
const UI_MSG_CTOR_ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20];
const CURSOR_X_SRC: u32 = 0x2010;
const CURSOR_Y_SRC: u32 = 0x2011;
const CURSOR_LMB_SRC: u32 = 0x1040;
const CURSOR_RMB_SRC: u32 = 0x1041;
/// (action name, source, mode): the cursor actions and what drives them.
const CURSOR_ACTIONS: [(&str, u32, u32); 6] = [
    ("INPUT_CURSOR_X", CURSOR_X_SRC, 2),
    ("INPUT_CURSOR_Y", CURSOR_Y_SRC, 2),
    ("INPUT_CURSOR_ACCEPT", CURSOR_LMB_SRC, 0),
    ("INPUT_CURSOR_CANCEL", CURSOR_RMB_SRC, 0),
    ("INPUT_CURSOR_ACCEPT_HOLD", CURSOR_LMB_SRC, 0),
    ("INPUT_CURSOR_CANCEL_HOLD", CURSOR_RMB_SRC, 0),
];
static CURSOR_MAPS: std::sync::Mutex<Vec<(u64, u32)>> = std::sync::Mutex::new(Vec::new());
static CURSOR_STATE: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

pub fn menu_pointer_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_MENU_POINTER").is_some_and(|v| v == "1"))
}

/// Install: the UI message ctor hook (pointer flag), or with
/// `LARP_MENU_POINTER=scaleform` the Scaleform movie mouse test instead.
pub fn install_menu_pointer(base: usize) {
    install_scaleform_pointer(base);
    install_menu_hover(base);
    if !menu_pointer_enabled() {
        return;
    }
    // SAFETY: this build (checked by the caller); 7 whole instructions: push rsi, push rdi,
    // push rbx, sub rsp,0x20.
    match unsafe { larp_loader::callhook::hook_entry(base + UI_MSG_CTOR, &UI_MSG_CTOR_ENTRY, ui_msg_ctor) } {
        Ok(()) => tracing::info!("native input: MENU POINTER experiment on (UI messages get the pointer flag; cursor actions bound)"),
        Err(e) => tracing::warn!(error = %e, "native input: UI message ctor not hooked; menu pointer off"),
    }
}

/// Entry of 0x57e5c30(msg, target, flag): the flag (r8 low byte) set to 1 while
/// the pointer is free (a menu), so the UI takes its pointer loop.
unsafe extern "C" fn ui_msg_ctor(regs: *mut larp_loader::callhook::Regs) {
    if !crate::native::mouse_captured() {
        // SAFETY: callhook's saved registers; restored into the registers after this returns.
        unsafe { (*regs).r8 = ((*regs).r8 & !0xff) | 1 };
    }
}

/// In the bind pass (game input thread, control system lock held): create the
/// cursor mappings once the frontend context is known, then keep them active
/// while it is active and listed under their sources.
fn menu_pointer_pass(
    base: u64,
    c: &[u8],
    count: usize,
    alloc: extern "win64" fn(usize, usize) -> usize,
    find_insert: extern "win64" fn(usize, *mut u8, *const u32) -> usize,
    append: extern "win64" fn(usize, usize, usize),
) {
    if !menu_pointer_enabled() {
        return;
    }
    // The frontend context: owner of an INPUT_FRONTEND_ACCEPT mapping (an active one first).
    let accept = joaat("INPUT_FRONTEND_ACCEPT");
    let mut owner: Option<(u64, bool, u8)> = None;
    for m in mapping_candidates(base, c, count) {
        let Some(mb) = copy(m, 0x48) else { continue };
        let ctl = usize::from(u16::from_le_bytes([mb[0x18], mb[0x19]]));
        if ctl >= count || rd_u32(&c[ctl * CONTROL_SIZE..(ctl + 1) * CONTROL_SIZE], 0x128) != accept {
            continue;
        }
        let active = mb[0x41] == 1;
        if owner.is_none() || active {
            owner = Some((rd_u64(&mb, 8), active, mb[0x1a]));
        }
        if active {
            break;
        }
    }
    let Some((ctx, ctx_active, stamp)) = owner else { return };
    let mut maps = CURSOR_MAPS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if maps.is_empty() {
        // SAFETY: the game's own functions at their addresses in this build.
        let ctor: extern "win64" fn(usize, usize, *const u8) -> usize = unsafe { std::mem::transmute(base as usize + MAPPING_CTOR) };
        for (name, src, mode) in CURSOR_ACTIONS {
            let hash = joaat(name);
            let Some(ctl) = (0..count).find(|&i| rd_u32(&c[i * CONTROL_SIZE..(i + 1) * CONTROL_SIZE], 0x128) == hash) else {
                tracing::info!(action = name, "native input: menu pointer: action not in the game");
                continue;
            };
            let set = alloc(8, 0x10 + 12);
            if set == 0 {
                continue;
            }
            // SAFETY: the game's fresh allocation; a one-entry set as the game lays them out.
            unsafe {
                let h = set as *mut u32;
                h.write_unaligned(1);
                h.add(1).write_unaligned(1);
                ((set + 8) as *mut u64).write_unaligned((set + 0x10) as u64);
                let e = (set + 0x10) as *mut u32;
                e.write_unaligned(src);
                e.add(1).write_unaligned(NO_SOURCE);
                e.add(2).write_unaligned(mode);
            }
            let id = [ctl as u8, (ctl >> 8) as u8, stamp, 0];
            let m = ctor(ctx as usize, set, id.as_ptr()) as u64;
            tracing::info!(action = name, ctl = format_args!("{ctl:#x}"), mapping = format_args!("{m:#x}"), context = format_args!("{ctx:#x}"), "native input: menu pointer: cursor mapping created");
            if m != 0 {
                maps.push((m, src));
            }
        }
        if maps.is_empty() {
            maps.push((0, 0)); // nothing to make: do not try again
        }
    }
    // SAFETY: the game's own function at its address in this build.
    let set_active: extern "win64" fn(usize, u8) = unsafe { std::mem::transmute(base as usize + MAPPING_SET_ACTIVE) };
    for &(m, src) in maps.iter() {
        if m == 0 {
            continue;
        }
        let Some(mb) = copy(m, 0x48) else { continue };
        let active = mb[0x41] == 1;
        if ctx_active && !active {
            set_active(m as usize, 1);
        } else if !ctx_active && active {
            set_active(m as usize, 0);
        }
        if ctx_active {
            if let Some(val) = record_value(find_insert, base as usize, src) {
                if !list_has(val, m) {
                    append(val as usize, val as usize, m as usize);
                }
            }
        }
    }
}

/// Each frame (menu pointer on): the cursor position in the game window as
/// 0..1 (CURSOR_X / _Y) and the mouse buttons for the cursor actions, while
/// the pointer is free; else released.
fn feed_cursor() {
    if !menu_pointer_enabled() {
        return;
    }
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, GetCursorPos, GetForegroundWindow};
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the game's own function at its address in this build.
    let set: extern "win64" fn(usize, *mut f32, u32, *const u32, f32) = unsafe { std::mem::transmute(base + KBM_SET_SOURCE) };
    let free = our_window_in_front() && !crate::native::mouse_captured();
    let (mut x, mut y) = (0.5f32, 0.5f32);
    if free {
        // SAFETY: plain queries into our own structures.
        unsafe {
            let w = GetForegroundWindow();
            let mut p = POINT { x: 0, y: 0 };
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if GetCursorPos(&mut p) != 0 && ScreenToClient(w, &mut p) != 0 && GetClientRect(w, &mut r) != 0 && r.right > 0 && r.bottom > 0 {
                x = (p.x as f32 / r.right as f32).clamp(0.0, 1.0);
                y = (p.y as f32 / r.bottom as f32).clamp(0.0, 1.0);
            }
        }
    }
    // SAFETY: plain queries.
    let (lmb, rmb) = unsafe { (free && GetAsyncKeyState(0x01) < 0, free && GetAsyncKeyState(0x02) < 0) };
    let feeds = [
        (CURSOR_X_SRC, x, 3u32),
        (CURSOR_Y_SRC, y, 3),
        (CURSOR_LMB_SRC, if lmb { 1.0 } else { 0.0 }, if lmb { 7 } else { 0xb }),
        (CURSOR_RMB_SRC, if rmb { 1.0 } else { 0.0 }, if rmb { 7 } else { 0xb }),
    ];
    for (n, (src, value, flags)) in feeds.into_iter().enumerate() {
        let mut state = f32::from_bits(CURSOR_STATE[n].load(Ordering::Relaxed));
        if state == value {
            continue;
        }
        set(base + KBM_DEVICE, &mut state, src, &flags, value);
        CURSOR_STATE[n].store(value.to_bits(), Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------------------
// Scaleform movie mouse (LARP_MENU_POINTER=scaleform, options.ini menu_pointer =
// scaleform): EXPERIMENT (build 20). Every GFx::MovieImpl is created with a mouse
// cursor count of 0 (+0x23D8) and nothing in this build raises it, so Scaleform
// drops all mouse input. A callhook at MovieImpl::Advance (0x51889f0, per movie,
// per frame) gives each movie one mouse while the pointer is free (a menu) and
// passes it the cursor with the movie's own NotifyMouseState before it advances;
// Scaleform then does the hit-test and sends hover / click events to the menu's
// ActionScript itself. Back to 0 mice when the pointer is captured again.
// ---------------------------------------------------------------------------

const MOVIE_VTABLE: usize = 0x663_6ac0;
const MOVIE_ADVANCE: usize = 0x518_89f0;
/// push r15; push r14; push r13.
const MOVIE_ADVANCE_ENTRY: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];
/// (vtable offset, function): the slots used, checked before anything is placed.
const MOVIE_SLOTS: [(usize, usize); 6] = [
    (0x68, 0x45b_bef0),  // GetViewport(out)
    (0xb0, MOVIE_ADVANCE), // Advance(dt, catchUp, capture)
    (0x118, 0x45b_cac0), // GetMouseState(mouseIndex, &x, &y, &buttons)
    (0x120, 0x45b_cb40), // NotifyMouseState(x, y, buttons, mouseIndex)
    (0x150, 0x45b_cf80), // SetMouseCursorCount(n)
    (0x158, 0x45b_cfa0), // GetMouseCursorCount()
];
/// Movies given a mouse (to take it back), and movies already logged.
static SF_RAISED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
static SF_LOGGED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
/// Movie mouse state: movie + 0x21F8 + index * 0x50 (GetMouseState 0x45bcac0 reads
/// buttons at +0x30, x / y in twips at +0x38 / +0x3C). The first 0x30 bytes hold
/// the state's pointers (the hit-test result: what is under the cursor).
const MOVIE_MOUSE_STATE: u64 = 0x21f8;
const MOVIE_MOUSE_STATE_LEN: usize = 0x50;
const MOVIE_MOUSE_COUNT: u64 = 0x23d8;
const MOVIE_VIEWPORT: u64 = 0xa8;
/// For the F8 recording and the dumps: what each movie was last sent and its
/// mouse state as last seen (before its Advance: the previous frame's result).
struct SfMovie {
    movie: u64,
    sent: (f32, f32, u32),
    state: [u8; MOVIE_MOUSE_STATE_LEN],
    raised: bool,
    seen: std::time::Instant,
    first: std::time::Instant,
}
static SF_MOVIES: std::sync::Mutex<Vec<SfMovie>> = std::sync::Mutex::new(Vec::new());

// Gates (build 20c; build 20 crashed at boot: the first movie got a mouse while
// its viewport was still 1x1 and Scaleform's AS3 mouse-event code read a null
// class slot, 0x4d890b0 -> 0xd04945). A movie gets a mouse only when:
//  - the game has captured the pointer at least once (boot and loading are over),
//  - the pointer has been free for SF_MENU_SETTLE (the menu has opened),
//  - the movie has been advancing for SF_MOVIE_AGE (its AS3 side is loaded),
//  - its viewport has a real size (wider and taller than 1 pixel).
const SF_MENU_SETTLE: std::time::Duration = std::time::Duration::from_millis(750);
const SF_MOVIE_AGE: std::time::Duration = std::time::Duration::from_secs(2);
static SF_EVER_CAPTURED: AtomicBool = AtomicBool::new(false);
/// When the pointer became free (ms since SF_EPOCH; 0 = captured).
static SF_FREE_SINCE: AtomicU64 = AtomicU64::new(0);
static SF_EPOCH: OnceLock<std::time::Instant> = OnceLock::new();

fn sf_now_ms() -> u64 {
    SF_EPOCH.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1
}

/// How long the movie has been seen advancing (registers it on first sight).
fn sf_age(movie: u64) -> std::time::Duration {
    let mut movies = SF_MOVIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(m) = movies.iter_mut().find(|m| m.movie == movie) {
        m.seen = std::time::Instant::now();
        return m.first.elapsed();
    }
    if movies.len() >= 256 {
        if let Some(old) = (0..movies.len()).min_by_key(|&k| movies[k].seen) {
            movies.swap_remove(old);
        }
    }
    let now = std::time::Instant::now();
    movies.push(SfMovie { movie, sent: (f32::NAN, f32::NAN, u32::MAX), state: [0; MOVIE_MOUSE_STATE_LEN], raised: false, seen: now, first: now });
    std::time::Duration::ZERO
}

/// A plain line in the input timeline (only while F8 recording is on).
fn timeline_line(what: std::fmt::Arguments) {
    if PRESS_LOG.load(Ordering::Relaxed) {
        TIMELINE_MARKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!("{}  {what}", utc_ms()));
    }
}

fn hex_bytes(b: &[u8]) -> String {
    b.chunks(8).map(|c| c.iter().map(|x| format!("{x:02x}")).collect::<String>()).collect::<Vec<_>>().join(" ")
}

/// Each Advance of a movie: its entry in SF_MOVIES (made on first sight), and
/// the timeline line when its mouse state changed since the last frame.
fn sf_track(movie: u64, raised: Option<bool>) {
    let state = copy(movie + MOVIE_MOUSE_STATE, MOVIE_MOUSE_STATE_LEN);
    let mut movies = SF_MOVIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let i = match movies.iter().position(|m| m.movie == movie) {
        Some(i) => i,
        None => {
            if movies.len() >= 256 {
                // Forget the longest unseen (a freed movie).
                if let Some(old) = (0..movies.len()).min_by_key(|&k| movies[k].seen) {
                    movies.swap_remove(old);
                }
            }
            movies.push(SfMovie { movie, sent: (f32::NAN, f32::NAN, u32::MAX), state: [0; MOVIE_MOUSE_STATE_LEN], raised: false, seen: std::time::Instant::now(), first: std::time::Instant::now() });
            movies.len() - 1
        }
    };
    let m = &mut movies[i];
    m.seen = std::time::Instant::now();
    if let Some(r) = raised {
        if r != m.raised {
            m.raised = r;
            let vp = copy(movie + MOVIE_VIEWPORT, 0x34);
            let vp = vp.map(|b| format!("buffer {}x{} at {},{} size {}x{}", rd_u32(&b, 0) as i32, rd_u32(&b, 4) as i32, rd_u32(&b, 8) as i32, rd_u32(&b, 0xc) as i32, rd_u32(&b, 0x10) as i32, rd_u32(&b, 0x14) as i32)).unwrap_or_default();
            timeline_line(format_args!("scaleform {movie:#x} {}  ({vp})", if r { "GETS the mouse" } else { "mouse taken back (pointer captured)" }));
        }
    }
    if let Some(s) = state {
        if s[..] != m.state[..] {
            let (pre, buttons, x, y) = (&s[..0x30], rd_u32(&s, 0x30), f32::from_bits(rd_u32(&s, 0x38)) / 20.0, f32::from_bits(rd_u32(&s, 0x3c)) / 20.0);
            if pre != &m.state[..0x30] {
                timeline_line(format_args!("scaleform {movie:#x} mouse state PTRS changed (hit-test result): {}", hex_bytes(pre)));
            }
            if s[0x30..] != m.state[0x30..] {
                timeline_line(format_args!("scaleform {movie:#x} mouse state: stage {x:.1},{y:.1} buttons {buttons:#x}  tail {}", hex_bytes(&s[0x30..])));
            }
            m.state.copy_from_slice(&s);
        }
    }
}

/// After NotifyMouseState: the timeline line when what we sent changed, with
/// what Scaleform stored (GetMouseState, back in viewport pixels).
fn sf_sent(movie: u64, sent: (f32, f32, u32), stored: (f32, f32, u32)) {
    let mut movies = SF_MOVIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(m) = movies.iter_mut().find(|m| m.movie == movie) else { return };
    if m.sent.0.to_bits() == sent.0.to_bits() && m.sent.1.to_bits() == sent.1.to_bits() && m.sent.2 == sent.2 {
        return;
    }
    let buttons_changed = m.sent.2 != sent.2;
    m.sent = sent;
    drop(movies);
    timeline_line(format_args!(
        "scaleform {movie:#x} sent {:.0},{:.0} buttons {:#x}{} -> stored {:.1},{:.1} buttons {:#x}",
        sent.0, sent.1, sent.2, if buttons_changed { " (BUTTONS)" } else { "" }, stored.0, stored.1, stored.2
    ));
}

/// Dumps (F7 / F8): every movie seen by the Scaleform pointer, read only.
fn dump_scaleform(out: &mut String, base: u64) {
    use std::fmt::Write;
    if !scaleform_pointer_enabled() {
        return;
    }
    let movies = SF_MOVIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let _ = writeln!(out, "\n== SCALEFORM MOVIES (menu_pointer = scaleform; {} seen; mouse state = movie+0x21f8, 0x50 bytes)", movies.len());
    let mut list: Vec<&SfMovie> = movies.iter().collect();
    list.sort_by_key(|m| std::cmp::Reverse(m.seen));
    for m in list {
        let ago = m.seen.elapsed().as_millis();
        let Some(head) = copy(m.movie, 8).filter(|h| rd_u64(h, 0) == base + MOVIE_VTABLE as u64) else {
            let _ = writeln!(out, "  {:#x}: gone (not a movie any more), last seen {ago} ms ago", m.movie);
            continue;
        };
        let _ = head;
        let mice = copy(m.movie + MOVIE_MOUSE_COUNT, 8).map(|b| (rd_u32(&b, 0), rd_u32(&b, 4)));
        let vp = copy(m.movie + MOVIE_VIEWPORT, 0x34);
        let _ = writeln!(out, "  {:#x}: seen {ago} ms ago, raised by us {}, mice {}, controllers {}", m.movie, m.raised,
            mice.map_or("?".into(), |v| v.0.to_string()), mice.map_or("?".into(), |v| v.1.to_string()));
        if let Some(b) = vp {
            let v: Vec<i32> = (0..13).map(|k| rd_u32(&b, k * 4) as i32).collect();
            let _ = writeln!(out, "    viewport buffer {}x{} at {},{} size {}x{} scissor {},{} {}x{} flags {:#x} scale {} aspect {}",
                v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9], v[10], f32::from_bits(v[11] as u32), f32::from_bits(v[12] as u32));
        }
        let _ = writeln!(out, "    last sent {:.0},{:.0} buttons {:#x}", m.sent.0, m.sent.1, m.sent.2);
        match sf_vm_of(base, m.movie) {
            Some((root, vm)) => {
                let _ = writeln!(out, "    AS3 MovieRoot {root:#x}, ASVM {vm:#x}:");
                for l in sf_vm_report(base, vm) {
                    let _ = writeln!(out, "    {l}");
                }
            }
            None => {
                let _ = writeln!(out, "    (no AS3 MovieRoot / ASVM found)");
            }
        }
        if let Some(s) = copy(m.movie + MOVIE_MOUSE_STATE, MOVIE_MOUSE_STATE_LEN) {
            let _ = writeln!(out, "    mouse state now: stage {:.1},{:.1} buttons {:#x}", f32::from_bits(rd_u32(&s, 0x38)) / 20.0, f32::from_bits(rd_u32(&s, 0x3c)) / 20.0, rd_u32(&s, 0x30));
            for (row, chunk) in s.chunks(16).enumerate() {
                let _ = writeln!(out, "      +{:02x}: {}", row * 16, chunk.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" "));
            }
        }
    }
}

pub fn scaleform_pointer_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_MENU_POINTER").is_some_and(|v| v == "scaleform" || v == "scaleform-probe"))
}

/// `menu_pointer = scaleform-probe`: the Advance hook only READS (no mice, no
/// cursor): each movie's AS3 VM class slots, logged (build 20d).
pub fn scaleform_probe_only() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_MENU_POINTER").is_some_and(|v| v == "scaleform-probe"))
}

// ---------------------------------------------------------------------------
// VM class-slot probe (build 20d). movie + 0x18 = AS3::MovieRoot (vtable
// 0x663e450); MovieRoot + 0x88 = ASVM (vtable 0x663e438, 0x400 bytes, ctor
// 0x1d642f0 zeroes +0x308..+0x3F8); ASVM + 0x300 = MovieRoot. The event code
// takes its classes from ASVM slots: +0x340/+0x348 MouseEvent / MouseEventEx
// (by ExtensionsEnabled at +0x3F8; 0x4d890b0), +0x350/+0x358 keyboard
// (0x4d88fd0), +0x360 (0x4d89250), +0x3B0 (0x4d89380), +0x3B8 (0x4d89450).
// Build 20c crashed on an empty +0x340/+0x348. This reads them all, read-only.
// ---------------------------------------------------------------------------

const MOVIE_ROOT_OFF: u64 = 0x18;
const MOVIE_ROOT_VTABLE: u64 = 0x663_e450;
const ROOT_VM_OFF: u64 = 0x88;
const VM_VTABLE: u64 = 0x663_e438;
const VM_SLOTS_FIRST: u64 = 0x300;
const VM_SLOTS_LEN: usize = 0x100;
static SF_VM_SEEN: std::sync::Mutex<Vec<(u64, u64)>> = std::sync::Mutex::new(Vec::new());
static SF_VM_LOGS: AtomicU32 = AtomicU32::new(0);

/// The movie's ASVM, if the chain checks out (vtables).
fn sf_vm_of(base: u64, movie: u64) -> Option<(u64, u64)> {
    let root = rd_u64(&copy(movie + MOVIE_ROOT_OFF, 8)?, 0);
    if root == 0 || rd_u64(&copy(root, 8)?, 0) != base + MOVIE_ROOT_VTABLE {
        return None;
    }
    let vm = rd_u64(&copy(root + ROOT_VM_OFF, 8)?, 0);
    if vm == 0 || rd_u64(&copy(vm, 8)?, 0) != base + VM_VTABLE {
        return None;
    }
    Some((root, vm))
}

/// An ASCII string at `at` (up to 64 bytes), if it is one.
fn ascii_at(at: u64) -> Option<String> {
    let b = copy(at, 64)?;
    let end = b.iter().position(|&c| c == 0)?;
    (end >= 2 && b[..end].iter().all(|c| c.is_ascii_graphic() || *c == b' ')).then(|| String::from_utf8_lossy(&b[..end]).into_owned())
}

/// The AS3 class name behind a class pointer: a breadth-first walk (3 levels,
/// 64 objects) for a TypeInfo in the image (+0x10 name, +0x18 package).
fn sf_class_name(base: u64, p: u64) -> Option<String> {
    let image = base..base + 0x0c00_0000;
    let mut queue = std::collections::VecDeque::from([(p, 0u32)]);
    let mut seen = 0;
    while let Some((at, depth)) = queue.pop_front() {
        seen += 1;
        if seen > 64 {
            break;
        }
        let Some(b) = copy(at, 0x80) else { continue };
        for k in 0..0x10 {
            let q = rd_u64(&b, k * 8);
            if image.contains(&q) {
                if let Some(t) = copy(q, 0x20) {
                    let (n, pk) = (rd_u64(&t, 0x10), rd_u64(&t, 0x18));
                    if image.contains(&n) && image.contains(&pk) {
                        if let (Some(n), Some(pk)) = (ascii_at(n), ascii_at(pk)) {
                            return Some(format!("{pk}.{n}  (TypeInfo title+{:#x}, {depth} deep)", q - base));
                        }
                    }
                }
            } else if depth < 3 && q > 0x1_0000 && q < 0x7fff_0000_0000 && q % 8 == 0 {
                queue.push_back((q, depth + 1));
            }
        }
    }
    None
}

/// The slot report of one VM, one line per slot.
fn sf_vm_report(base: u64, vm: u64) -> Vec<String> {
    let Some(b) = copy(vm + VM_SLOTS_FIRST, VM_SLOTS_LEN) else { return vec!["  (VM slots not readable)".into()] };
    let mut out = vec![format!("  ExtensionsEnabled (+0x3f8) = {}", b[0xf8])];
    for k in 0..0x1f {
        let off = VM_SLOTS_FIRST + k * 8;
        let q = rd_u64(&b, (k * 8) as usize);
        let what = match off {
            0x300 => " MovieRoot",
            0x340 => " MouseEvent (crash slot, ext 0)",
            0x348 => " MouseEventEx (crash slot, ext 1)",
            0x350 => " keyboard (ext 0)",
            0x358 => " keyboard (ext 1)",
            0x360 => " used by 0x4d89250",
            0x3b0 => " used by 0x4d89380",
            0x3b8 => " used by 0x4d89450",
            _ => "",
        };
        let name = if q == 0 || off == 0x300 { String::new() } else { sf_class_name(base, q).map_or("  ?".into(), |n| format!("  {n}")) };
        out.push(format!("  +{off:#05x}{what}: {q:#x}{name}"));
    }
    out
}

/// Each Advance (probe on): log a movie's VM slots on first sight and when the
/// mouse-event slots change (at most 600 logs).
// ---------------------------------------------------------------------------
// Mouse event classes (build 20e). The VM caches classes lazily; console menus
// never use mouse events, so +0x340 / +0x348 stay empty and Scaleform's mouse
// event code reads a null class. We make them with the VM's own lookup, as
// 0x45e86e0 does for ArgumentError:
//   name   = 0xd3da50(stringMgr = [[vm+0x10]+0x218], chars, len, 0)   (refcount +0x18)
//   ns     = 0x5b86720(vm, package)                                   (public namespace)
//   traits = 0xd3e660(vm, &name, ns, appDomain = [vm+0x1C8])          (cache or make)
//   itraits = [traits + 0xD0]   (ClassTraits -> InstanceTraits, linked by 0xbd81c0)
//   class   = 0xd64af0(itraits) (= itraits+0xA0, made via its vtable +0x58 if empty;
//             the Class base ctor 0x1213db0 stores itself there). Build 20f stored the
//             InstanceTraits by mistake: its +0x60 is not Class::Construct -> crash 0x4d43a1a.
//   class refcount at +8 (&0x8FFFFFFF).
// ---------------------------------------------------------------------------

const AS3_MAKE_STRING: usize = 0xd3_da50;
const AS3_PUBLIC_NS: usize = 0x5b8_6720;
const AS3_GET_TRAITS: usize = 0xd3_e660;
const AS3_STRING_FREE: usize = 0xd0_a190;
const AS3_CLASS_OF_ITRAITS: usize = 0xd6_4af0;
/// Class::Construct(result, &argc, argv, ...): what the event code calls at the slot
/// object's vtable +0x60 (Class vtable 0x663e7d0 +0x60).
const AS3_CLASS_CONSTRUCT: u64 = 0xd0_4b00;
/// (VM slot, class name, package), NUL-terminated: 0xd3da50 keeps the POINTER (no
/// copy) and the lookup 0xd3f4c0 reads it with strlen / strcmp (build 20e passed
/// the name unterminated: every lookup failed).
const SF_MOUSE_CLASSES: [(u64, &[u8], &[u8]); 2] = [
    (0x340, b"MouseEvent\0", b"flash.events\0"),
    (0x348, b"MouseEventEx\0", b"scaleform.gfx\0"),
];
static SF_FILLED: std::sync::Mutex<Vec<(u64, bool)>> = std::sync::Mutex::new(Vec::new());

/// Makes the movie's VM mouse event classes if they are missing (movie's own
/// Advance thread, before it advances). True when both slots hold a class.
fn sf_fill_mouse_classes(base: u64, movie: u64) -> bool {
    let Some((_, vm)) = sf_vm_of(base, movie) else { return false };
    {
        let done = SF_FILLED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(&(_, ok)) = done.iter().find(|d| d.0 == vm) {
            if !ok {
                return false;
            }
            // Filled earlier: still there?
            if let Some(b) = copy(vm + 0x340, 0x10) {
                if rd_u64(&b, 0) != 0 && rd_u64(&b, 8) != 0 {
                    return true;
                }
            }
        }
    }
    let ok = sf_fill_now(base, vm);
    let mut done = SF_FILLED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    done.retain(|d| d.0 != vm);
    if done.len() >= 512 {
        done.remove(0);
    }
    done.push((vm, ok));
    ok
}

fn sf_fill_now(base: u64, vm: u64) -> bool {
    let rd = |at: u64| copy(at, 8).map(|b| rd_u64(&b, 0));
    let (Some(strings_at), Some(app), Some(global)) = (rd(vm + 0x10), rd(vm + 0x1c8), rd(vm + 0x2c0)) else { return false };
    let Some(strings) = (strings_at != 0).then(|| rd(strings_at + 0x218)).flatten() else { return false };
    if strings == 0 || app == 0 || global == 0 {
        tracing::warn!(vm = format_args!("{vm:#x}"), strings = format_args!("{strings:#x}"), app = format_args!("{app:#x}"), global = format_args!("{global:#x}"), "native input: scaleform: VM not ready for class lookup");
        return false;
    }
    let b = base as usize;
    // SAFETY: the game's own functions at their addresses in this build.
    let (make_string, public_ns, get_traits, string_free, class_of) = unsafe {
        (
            std::mem::transmute::<usize, extern "win64" fn(u64, *const u8, usize, u32) -> u64>(b + AS3_MAKE_STRING),
            std::mem::transmute::<usize, extern "win64" fn(u64, *const u8) -> u64>(b + AS3_PUBLIC_NS),
            std::mem::transmute::<usize, extern "win64" fn(u64, *mut u64, u64, u64) -> u64>(b + AS3_GET_TRAITS),
            std::mem::transmute::<usize, extern "win64" fn(u64)>(b + AS3_STRING_FREE),
            std::mem::transmute::<usize, extern "win64" fn(u64) -> u64>(b + AS3_CLASS_OF_ITRAITS),
        )
    };
    let mut all = true;
    for (slot, name, package) in SF_MOUSE_CLASSES {
        let Some(have) = rd(vm + slot) else { return false };
        if have != 0 {
            continue;
        }
        let node = make_string(strings, name.as_ptr(), name.len() - 1, 0);
        if node == 0 {
            all = false;
            continue;
        }
        // SAFETY: the string node the game just returned (refcount i32 at +0x18), as 0x45e86e0 holds it.
        unsafe { *((node + 0x18) as *mut i32) += 1 };
        let ns = public_ns(vm, package.as_ptr());
        let mut name_ref = node;
        let traits = if ns != 0 { get_traits(vm, &mut name_ref, ns, app) } else { 0 };
        // SAFETY: as above; released the way the game does.
        unsafe {
            let rc = (node + 0x18) as *mut i32;
            *rc -= 1;
            if *rc == 0 {
                string_free(node);
            }
        }
        let itraits = if traits != 0 { rd(traits + 0xd0).unwrap_or(0) } else { 0 };
        let mut class = if itraits != 0 { class_of(itraits) } else { 0 };
        // Only a real Class (its +0x60 is Class::Construct) may go into the slot.
        let construct = class.checked_add(0).and_then(rd).and_then(|vt| rd(vt + 0x60)).unwrap_or(0);
        if class != 0 && construct != base + AS3_CLASS_CONSTRUCT {
            tracing::warn!(vm = format_args!("{vm:#x}"), object = format_args!("{class:#x}"), construct = format_args!("{construct:#x}"), "native input: scaleform: the object is not a Class (vtable +0x60 is not Class::Construct); not used");
            class = 0;
        }
        let label = String::from_utf8_lossy(&name[..name.len() - 1]);
        if class == 0 {
            // What the lookup saw: the name behind the node, the namespace kind (+0x28 low 4
            // bits, 0 = public) and its URI (+0x38 node).
            let seen_name = rd(node).and_then(ascii_at).unwrap_or_else(|| "?".into());
            let ns_kind = if ns != 0 { rd(ns + 0x28).map_or(-1, |k| (k & 0xf) as i64) } else { -1 };
            let ns_uri = if ns != 0 { rd(ns + 0x38).and_then(rd).and_then(ascii_at).unwrap_or_else(|| "?".into()) } else { "?".into() };
            tracing::warn!(vm = format_args!("{vm:#x}"), class = %label, traits = format_args!("{traits:#x}"), ns = format_args!("{ns:#x}"), seen_name = %seen_name, ns_kind, ns_uri = %ns_uri, "native input: scaleform: could not make the class; no mouse for this movie");
            all = false;
            continue;
        }
        // SAFETY: the class object the VM made (refcount u32 at +8, GC bits kept as the game does);
        // the VM slot is ours to set: it was empty, and the VM releases it with the VM.
        unsafe {
            let rc = (class + 8) as *mut u32;
            *rc = (*rc).wrapping_add(1) & 0x8fff_ffff;
            *((vm + slot) as *mut u64) = class;
        }
        let named = sf_class_name(base, class).unwrap_or_else(|| "?".into());
        tracing::info!(vm = format_args!("{vm:#x}"), slot = format_args!("{slot:#x}"), class = %label, object = format_args!("{class:#x}"), class_vtable = format_args!("title+{:#x}", rd(class).unwrap_or(0).wrapping_sub(base)), traits = format_args!("{traits:#x}"), itraits = format_args!("{itraits:#x}"), found = %named, "native input: scaleform: mouse event class made and cached in the VM");
        timeline_line(format_args!("scaleform VM {vm:#x} +{slot:#x} <- {label} class {class:#x}"));
    }
    all
}

fn sf_probe_vm(base: u64, movie: u64) {
    let Some((root, vm)) = sf_vm_of(base, movie) else { return };
    let Some(b) = copy(vm + 0x340, 0x10) else { return };
    let sig = rd_u64(&b, 0) ^ rd_u64(&b, 8).rotate_left(17) ^ vm;
    {
        let mut seen = SF_VM_SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match seen.iter_mut().find(|e| e.0 == movie) {
            Some(e) if e.1 == sig => return,
            Some(e) => e.1 = sig,
            None => {
                if seen.len() >= 512 {
                    seen.remove(0);
                }
                seen.push((movie, sig));
            }
        }
    }
    if SF_VM_LOGS.fetch_add(1, Ordering::Relaxed) >= 600 {
        return;
    }
    let report = sf_vm_report(base, vm);
    tracing::info!(movie = format_args!("{movie:#x}"), root = format_args!("{root:#x}"), vm = format_args!("{vm:#x}"), "native input: scaleform probe: VM class slots\n{}", report.join("\n"));
    timeline_line(format_args!("scaleform {movie:#x} VM {vm:#x} slots: +340 {:#x} +348 {:#x}", rd_u64(&b, 0), rd_u64(&b, 8)));
}

fn install_scaleform_pointer(base: usize) {
    if !scaleform_pointer_enabled() {
        return;
    }
    for (off, f) in MOVIE_SLOTS {
        // SAFETY: the mapped title's read-only data (checked build).
        let slot = unsafe { ((base + MOVIE_VTABLE + off) as *const u64).read_unaligned() };
        if slot != (base + f) as u64 {
            tracing::warn!(slot = format_args!("{off:#x}"), found = format_args!("{slot:#x}"), "native input: Scaleform movie table not as expected; scaleform pointer off");
            return;
        }
    }
    // SAFETY: this build (checked by the caller); 6 whole instructions, position independent.
    match unsafe { larp_loader::callhook::hook_entry(base + MOVIE_ADVANCE, &MOVIE_ADVANCE_ENTRY, movie_advance) } {
        Ok(()) if scaleform_probe_only() => tracing::info!("native input: SCALEFORM PROBE on (read only: each movie's AS3 VM class slots; no mouse given)"),
        Ok(()) => tracing::info!("native input: SCALEFORM POINTER experiment on (menu movies get 1 mouse and the cursor through NotifyMouseState)"),
        Err(e) => tracing::warn!(error = %e, "native input: MovieImpl::Advance not hooked; scaleform pointer off"),
    }
}

/// Entry of MovieImpl::Advance(movie, dt, catchUp, capture): before the movie
/// advances, its mouse count and the cursor.
unsafe extern "C" fn movie_advance(regs: *mut larp_loader::callhook::Regs) {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: callhook's saved registers.
    let movie = unsafe { (*regs).rcx } as usize;
    if base == 0 || movie == 0 {
        return;
    }
    // Only the MovieImpl itself (its own vtable), never a derived or adjusted pointer.
    let Some(head) = copy(movie as u64, 8) else { return };
    if rd_u64(&head, 0) != (base + MOVIE_VTABLE) as u64 {
        return;
    }
    sf_probe_vm(base as u64, movie as u64);
    if scaleform_probe_only() {
        let _ = sf_age(movie as u64); // listed in the dumps
        return;
    }
    // SAFETY: the game's own functions at their addresses in this build (checked at install).
    let (get_viewport, notify, set_count, get_count) = unsafe {
        (
            std::mem::transmute::<usize, extern "win64" fn(usize, *mut [i32; 13])>(base + 0x45b_bef0),
            std::mem::transmute::<usize, extern "win64" fn(usize, f32, f32, u32, u32)>(base + 0x45b_cb40),
            std::mem::transmute::<usize, extern "win64" fn(usize, u32)>(base + 0x45b_cf80),
            std::mem::transmute::<usize, extern "win64" fn(usize) -> u32>(base + 0x45b_cfa0),
        )
    };
    let captured = crate::native::mouse_captured();
    if captured {
        SF_EVER_CAPTURED.store(true, Ordering::Relaxed);
    }
    let free = our_window_in_front() && !captured;
    if free {
        let _ = SF_FREE_SINCE.compare_exchange(0, sf_now_ms(), Ordering::Relaxed, Ordering::Relaxed);
    } else {
        SF_FREE_SINCE.store(0, Ordering::Relaxed);
    }
    let age = sf_age(movie as u64);
    let mut raised = SF_RAISED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let was_raised = raised.contains(&(movie as u64));
    if !free {
        if was_raised {
            if get_count(movie) == 1 {
                set_count(movie, 0);
            }
            raised.retain(|&m| m != movie as u64);
            drop(raised);
            sf_track(movie as u64, Some(false));
        }
        return;
    }
    let mut vp = [0i32; 13];
    get_viewport(movie, &mut vp);
    if !was_raised {
        let free_for = sf_now_ms().saturating_sub(SF_FREE_SINCE.load(Ordering::Relaxed));
        let ready = SF_EVER_CAPTURED.load(Ordering::Relaxed)
            && free_for >= SF_MENU_SETTLE.as_millis() as u64
            && age >= SF_MOVIE_AGE
            && vp[4] > 1
            && vp[5] > 1;
        if !ready {
            return;
        }
        // Build 20e: the VM's mouse event classes must exist first (build 20c crashed on
        // the empty slot); no mouse for this movie if they cannot be made.
        if !sf_fill_mouse_classes(base as u64, movie as u64) {
            return;
        }
    }
    let before = get_count(movie);
    if before == 0 {
        set_count(movie, 1);
        if !was_raised {
            raised.push(movie as u64);
        }
    }
    let ours = was_raised || before == 0;
    drop(raised);
    sf_track(movie as u64, Some(ours));
    let (bw, bh) = if vp[0] > 0 && vp[1] > 0 { (vp[0], vp[1]) } else { (vp[2] + vp[4], vp[3] + vp[5]) };
    let Some((cx, cy)) = cursor_in_client() else { return };
    let (x, y) = (cx * bw as f32, cy * bh as f32);
    // SAFETY: plain queries.
    let buttons = unsafe {
        u32::from(GetAsyncKeyState(0x01) < 0) | u32::from(GetAsyncKeyState(0x02) < 0) << 1 | u32::from(GetAsyncKeyState(0x04) < 0) << 2
    };
    {
        let mut logged = SF_LOGGED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !logged.contains(&(movie as u64)) && logged.len() < 128 {
            logged.push(movie as u64);
            tracing::info!(
                movie = format_args!("{movie:#x}"),
                mice_before = before,
                mice_now = get_count(movie),
                viewport = format_args!("buffer {}x{} at {},{} size {}x{} flags {:#x}", vp[0], vp[1], vp[2], vp[3], vp[4], vp[5], vp[10]),
                cursor = format_args!("{x:.0},{y:.0}"),
                "native input: scaleform pointer: movie gets the mouse"
            );
        }
    }
    notify(movie, x, y, buttons, 0);
    if PRESS_LOG.load(Ordering::Relaxed) {
        // SAFETY: the game's own GetMouseState (0x45bcac0, slot +0x118) in this build.
        let get_state: extern "win64" fn(usize, u32, *mut f32, *mut f32, *mut u32) = unsafe { std::mem::transmute(base + 0x45b_cac0) };
        let (mut sx, mut sy, mut sb) = (f32::NAN, f32::NAN, u32::MAX);
        get_state(movie, 0, &mut sx, &mut sy, &mut sb);
        sf_sent(movie as u64, (x, y, buttons), (sx, sy, sb));
    }
}

/// The cursor in the game window's client area as 0..1, if it can be read.
fn cursor_in_client() -> Option<(f32, f32)> {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, GetCursorPos, GetForegroundWindow};
    // SAFETY: plain queries into our own structures.
    unsafe {
        let w = GetForegroundWindow();
        let mut p = POINT { x: 0, y: 0 };
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if GetCursorPos(&mut p) != 0 && ScreenToClient(w, &mut p) != 0 && GetClientRect(w, &mut r) != 0 && r.right > 0 && r.bottom > 0 {
            Some(((p.x as f32 / r.right as f32).clamp(0.0, 1.0), (p.y as f32 / r.bottom as f32).clamp(0.0, 1.0)))
        } else {
            None
        }
    }
}

// ---------------------------------------------------------------------------
// Menu hover (LARP_MENU_POINTER=hover, options.ini menu_pointer = hover): build 21.
// The fallback after the Scaleform route (build 20g: Scaleform takes the mouse but
// its hit-test finds no interactive object in any menu movie). Our own hit-test
// over the game's focus trees, with the game's own focus setters - a hardened
// port of the Darner hover (GPL-3.0, TrustNo1; via New launcher's
// larp-hle/src/mousehook/hover.rs):
//  - entry hook on the pad screens loop 0x583fe50 (and the pointer loop
//    0x22bf310, which runs only with the UI pointer flag): ecx = screen count,
//    rdx = the screens' focus wrappers {object, u8 kind: 0 controller, 1 manager};
//  - only when the cursor moved, the menu has been open >= 1.5 s and the screens
//    have held still for 30 calls (the old pad-loop crash came from a walk while a
//    screen was being built);
//  - every structure read is a safe copy; the game's helpers are only called on
//    objects whose vtable lies in the game image.
// 1.4.1 (players crashed opening the pause menu, Options or F10 with keyboard and mouse;
// the launcher no longer turns hover on, LARP_MENU_POINTER=hover opts in): no walk while
// our F10 menu is open or for HOVER_F10_SETTLE_MS after it opens or closes; the screens'
// signature covers each screen's top node and root widget (their children's arrays and
// counts) and must hold for HOVER_STEADY_MS, and again after the walk before any focus
// setter runs; an object is trusted only with an 8-aligned vtable in the image whose
// first entry and the entry the game's helper calls are in the image too; the tree dump
// at each new steady menu is LARP_NATIVE_DIAG=1 only (it called the game's helpers on
// every node of every screen and wrote a file from the game's UI thread).
// ---------------------------------------------------------------------------

const HOVER_PAD_LOOP: usize = 0x583_fe50;
const HOVER_PTR_LOOP: usize = 0x22b_f310;
const HOVER_LOOP_ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20];
const FWUI_GET_BOUNDS: usize = 0x108_abf0;
const FWUI_IS_FOCUSABLE_1: usize = 0x232_f250;
const FWUI_IS_FOCUSABLE_2: usize = 0x2a2_95f0;
const FWUI_DYN_LIST_WIDGET: usize = 0x8e_84e0;
const FWUI_LIST_ITEM_ID0: usize = 0x2a2_bc50;
const FWUI_CTRL_PROCESS_FOCUS: usize = 0x232_e580;
const FWUI_CTRL_SET_TARGET: usize = 0x232_f300;
const FWUI_MGR_PROCESS_FOCUS: usize = 0x2a2_8670;
const FWUI_MGR_SET_TARGET: usize = 0x2a2_8820;
/// (rva, first bytes) of every helper: checked before anything is placed.
const HOVER_HELPERS: [(usize, [u8; 8]); 9] = [
    (FWUI_GET_BOUNDS, [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40, 0x48]),
    (FWUI_IS_FOCUSABLE_1, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d]),
    (FWUI_IS_FOCUSABLE_2, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d]),
    (FWUI_DYN_LIST_WIDGET, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d]),
    (FWUI_LIST_ITEM_ID0, [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x89, 0xd6]),
    (FWUI_CTRL_PROCESS_FOCUS, [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57]),
    (FWUI_CTRL_SET_TARGET, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54]),
    (FWUI_MGR_PROCESS_FOCUS, [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53]),
    (FWUI_MGR_SET_TARGET, [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57]),
];
const HOVER_MIN_OPEN_MS: u64 = 400;
/// After our F10 menu opens or closes, the walk waits this long (1.4.1).
const HOVER_F10_SETTLE_MS: u64 = 1000;
/// When the F10 menu was last seen open or opening ([`f10_quiet`]); 0 never.
static HOVER_F10_SEEN_MS: AtomicU64 = AtomicU64::new(0);
/// The span of the title's image the hover trusts vtables and code in.
const HOVER_IMAGE_SPAN: u64 = 0x0c00_0000;
static HOVER_FREE_SINCE: AtomicU64 = AtomicU64::new(0);
static HOVER_WALKS: AtomicU64 = AtomicU64::new(0);

pub fn menu_hover_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_MENU_POINTER").is_some_and(|v| v == "hover"))
}

/// `menu_pointer = hover-probe` (build 21d research): only the UI message handler
/// hook, which records WHO calls it (stack scan) and how often - no walk.
pub fn menu_hover_probe() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_MENU_POINTER").is_some_and(|v| v == "hover-probe"))
}

fn install_menu_hover(base: usize) {
    if !menu_hover_enabled() && !menu_hover_probe() {
        return;
    }
    if menu_hover_probe() {
        install_frame_probe(base);
    } else {
        // SAFETY: this build; 3 whole instructions (push rsi, push rdi, sub rsp,0x28).
        match unsafe { larp_loader::callhook::hook_entry(base + UI_FRAME_JOB, &UI_FRAME_JOB_ENTRY, ui_frame_job) } {
            Ok(()) => tracing::info!("native input: MENU HOVER: per-frame input broadcaster 0xcab350 hooked (the walk runs there)"),
            Err(e) => {
                tracing::warn!(error = %e, "native input: menu hover: 0xcab350 not hooked; hover off");
                return;
            }
        }
    }
    for (rva, entry) in HOVER_HELPERS {
        // SAFETY: the mapped title's code bytes (checked build).
        if unsafe { std::slice::from_raw_parts((base + rva) as *const u8, 8) } != entry {
            tracing::warn!(at = format_args!("{rva:#x}"), "native input: menu hover: a UI helper is not as expected; hover off");
            return;
        }
    }
    // SAFETY: this build; 6 whole instructions (push r15, push r14, push rsi, push rdi).
    match unsafe { larp_loader::callhook::hook_entry(base + UI_SYS_HANDLER, &UI_SYS_HANDLER_ENTRY, ui_sys_handler) } {
        Ok(()) => tracing::info!("native input: MENU HOVER: UI system message handler hooked (captures the screen stack)"),
        Err(e) => {
            tracing::warn!(error = %e, "native input: menu hover: UI message handler not hooked; hover off");
            return;
        }
    }
    for (rva, name) in [(HOVER_PAD_LOOP, "pad screens loop"), (HOVER_PTR_LOOP, "pointer screens loop")] {
        // SAFETY: this build; 7 whole instructions (push rsi, push rdi, push rbx, sub rsp,0x20).
        match unsafe { larp_loader::callhook::hook_entry(base + rva, &HOVER_LOOP_ENTRY, hover_loop) } {
            Ok(()) => tracing::info!(at = format_args!("{rva:#x}"), "native input: MENU HOVER on ({name} hooked)"),
            Err(e) => tracing::warn!(error = %e, at = format_args!("{rva:#x}"), "native input: menu hover: {name} not hooked"),
        }
    }
}

// Safe reads (a copy; None when the memory is not there).
fn h64(at: u64) -> u64 {
    copy(at, 8).map_or(0, |b| rd_u64(&b, 0))
}
fn h32(at: u64) -> u32 {
    copy(at, 4).map_or(0, |b| rd_u32(&b, 0))
}
fn h16(at: u64) -> u16 {
    copy(at, 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}
fn h8(at: u64) -> u8 {
    copy(at, 1).map_or(0, |b| b[0])
}
fn hptr(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && at % 4 == 0
}
/// An object the game's helpers may be called on: readable, vtable in the game image.
fn hobj(base: u64, at: u64) -> bool {
    obj_ok(base, at, 0, h64)
}
/// [`hobj`], and the vtable's entry at `slot` (the virtual a game helper calls on it) is code
/// in the image too.
fn hobj_calls(base: u64, at: u64, slot: u64) -> bool {
    obj_ok(base, at, slot, h64)
}
/// Whether `at` looks like an object of the title (1.4.1): 8-aligned, its vtable 8-aligned in
/// the image, the vtable's first entry and its entry at `slot` in the image. `read` is a safe
/// read (0 where the memory is not there).
fn obj_ok(base: u64, at: u64, slot: u64, read: impl Fn(u64) -> u64) -> bool {
    if !hptr(at) || at % 8 != 0 {
        return false;
    }
    let in_image = |v: u64| v >= base && v < base + HOVER_IMAGE_SPAN;
    let vt = read(at);
    in_image(vt) && vt % 8 == 0 && in_image(read(vt)) && (slot == 0 || in_image(read(vt + slot)))
}
/// Whether the walk waits for our F10 menu (1.4.1): it is open (or its key is down), or it
/// opened or closed less than [`HOVER_F10_SETTLE_MS`] ago. `seen` keeps when it was last open.
fn f10_quiet(open: bool, now: u64, seen: &AtomicU64) -> bool {
    if open {
        seen.store(now.max(1), Ordering::Relaxed);
        return true;
    }
    let s = seen.load(Ordering::Relaxed);
    s != 0 && now.saturating_sub(s) < HOVER_F10_SETTLE_MS
}

#[cfg(test)]
mod hover_guard_tests {
    use super::*;
    use std::collections::HashMap;

    const BASE: u64 = 0x1_4000_0000;

    fn reader(mem: &HashMap<u64, u64>) -> impl Fn(u64) -> u64 + '_ {
        |at| mem.get(&at).copied().unwrap_or(0)
    }

    /// An object is trusted only with an aligned vtable in the image whose first entry, and the
    /// entry a game helper calls, are in the image (1.4.1: the menu hover crash).
    #[test]
    fn an_object_needs_its_vtable_and_its_called_entry_in_the_image() {
        let (obj, vt) = (0x2_0000_1000, BASE + 0x61a_0f90);
        let mut mem = HashMap::from([(obj, vt), (vt, BASE + 0x108_abf0), (vt + 0x18, BASE + 0x232_f250)]);
        assert!(obj_ok(BASE, obj, 0, reader(&mem)));
        assert!(obj_ok(BASE, obj, 0x18, reader(&mem)));
        // Not a pointer, or not 8-aligned.
        assert!(!obj_ok(BASE, 0, 0, reader(&mem)));
        assert!(!obj_ok(BASE, 0x8000, 0, reader(&mem)));
        assert!(!obj_ok(BASE, obj + 4, 0, reader(&mem)));
        // The called entry outside the image (a freed object's vtable reused as data).
        mem.insert(vt + 0x18, 0x7ff0_dead_0000);
        assert!(obj_ok(BASE, obj, 0, reader(&mem)));
        assert!(!obj_ok(BASE, obj, 0x18, reader(&mem)));
        // The first entry not code of the image.
        mem.insert(vt, 0x1234);
        assert!(!obj_ok(BASE, obj, 0, reader(&mem)));
        // The vtable outside the image, past its end, or not aligned.
        for bad in [0x2_0000_2000, BASE + HOVER_IMAGE_SPAN, BASE - 8, vt + 4] {
            mem.insert(obj, bad);
            mem.insert(bad, BASE + 0x1000);
            assert!(!obj_ok(BASE, obj, 0, reader(&mem)), "{bad:#x}");
        }
        // Memory that is not there reads 0.
        assert!(!obj_ok(BASE, 0x3_0000_0000, 0, reader(&mem)));
    }

    /// No walk while F10 is open or opening, nor for a second after it opens or closes.
    #[test]
    fn the_walk_waits_for_the_f10_menu() {
        let seen = AtomicU64::new(0);
        assert!(!f10_quiet(false, 5_000, &seen), "never opened");
        assert!(f10_quiet(true, 10_000, &seen));
        assert!(f10_quiet(true, 12_000, &seen));
        assert!(f10_quiet(false, 12_000 + HOVER_F10_SETTLE_MS - 1, &seen), "just closed");
        assert!(!f10_quiet(false, 12_000 + HOVER_F10_SETTLE_MS, &seen));
        assert!(f10_quiet(true, 0, &seen), "open at the clock's start still counts");
        assert!(f10_quiet(false, 1, &seen));
    }
}

fn h_widget_of(holder: u64) -> Option<u64> {
    if !hptr(holder) {
        return None;
    }
    let w = h64(holder + 0x10);
    hptr(w).then_some(w)
}
fn h_visible(base: u64, w: u64) -> bool {
    // 22ai: drop b153 == 1 (hover-tree-6 showed active dyn-list row [0] has b153=0, b155=1, flags148=0x2001).
    hobj(base, w) && h32(w + 0x148) & 0x400 == 0 && h8(w + 0x155) == 1
}
fn h_focus_active(node: u64) -> bool {
    hptr(node) && {
        let p = h64(node + 0x48);
        hptr(p) && h8(p + 0x20) != 0
    }
}
fn h_top_root(mut w: u64) -> u64 {
    for _ in 0..16 {
        let parent = h64(w + 0x70);
        if !hptr(parent) || parent == w {
            break;
        }
        w = parent;
    }
    w
}

#[repr(C, align(16))]
struct HoverRect([f32; 4]);
#[repr(C)]
struct HoverTarget {
    widget: u64,
    slot_idx: i32,
    sub_idx: i32,
    item_id0: i32,
    item_id1: i32,
}

/// Whether fwui_get_bounds may be called on `w` (build 21g): it walks the parent
/// chain (+0x70) calling each parent's vtable +0x18 (0x108ac70 -> 0x108acd0) until one
/// answers; a parent with a garbage vtable crashed the 21f tree dump (0x108acf4).
fn h_bounds_safe(base: u64, w: u64) -> bool {
    if !hobj_calls(base, w, 0x18) {
        return false;
    }
    let mut p = h64(w + 0x70);
    for _ in 0..32 {
        if p == 0 {
            return true;
        }
        if !hobj_calls(base, p, 0x18) {
            return false;
        }
        let next = h64(p + 0x70);
        if next == p {
            return true;
        }
        p = next;
    }
    false
}

fn h_bounds(base: u64, w: u64) -> Option<[f32; 4]> {
    if !h_bounds_safe(base, w) {
        return None;
    }
    let mut r = HoverRect([0.0; 4]);
    // SAFETY: the game's fwui_get_bounds (checked) on a widget with an in-image vtable.
    let f: extern "win64" fn(u64, *mut [f32; 4]) = unsafe { std::mem::transmute((base as usize) + FWUI_GET_BOUNDS) };
    f(w, &mut r.0);
    (r.0.iter().all(|v| v.is_finite()) && r.0[2] > 1e-4 && r.0[3] > 1e-4).then_some(r.0)
}
fn h_contains(r: [f32; 4], px: f32, py: f32) -> Option<f32> {
    let [x, y, w, h] = r;
    const EPS: f32 = 0.001;
    (px >= x - EPS && px <= x + w + EPS && py >= y - EPS && py <= y + h + EPS).then_some(w * h)
}

#[derive(Clone, Copy)]
enum HoverAct {
    Widget { root: u64, widget: u64, mgr: bool },
    Item { root: u64, list: u64, list_widget: u64, id0: i32, mgr: bool },
}
struct HoverPick {
    area: f32,
    clipped: bool,
    act: HoverAct,
}
fn h_consider(best: &mut Option<HoverPick>, area: f32, clipped: bool, act: HoverAct) {
    if area > 0.0 && best.as_ref().is_none_or(|b| area < b.area) {
        *best = Some(HoverPick { area, clipped, act });
    }
}

/// Whether `r` lies entirely inside `clip` (1 px slack); no clip = yes (build 21j: a row
/// only partly inside its list's visible area made the game scroll under a still cursor,
/// and two rows took turns).
fn h_inside(r: [f32; 4], clip: Option<[f32; 4]>) -> bool {
    let Some([cx, cy, cw, ch]) = clip else { return true };
    let [x, y, w, h] = r;
    x >= cx - 1.0 && y >= cy - 1.0 && x + w <= cx + cw + 1.0 && y + h <= cy + ch + 1.0
}

fn h_list_item(base: u64, root_w: u64, px: f32, py: f32, depth: usize, clip: Option<[f32; 4]>) -> Option<(i32, f32, bool)> {
    if depth > 5 || !h_visible(base, root_w) {
        return None;
    }
    let count = h32(root_w + 0x16c) as i32;
    let arr = h64(root_w + 0x170);
    if !(1..=512).contains(&count) || !hptr(arr) {
        return None;
    }
    // SAFETY: the game's helpers (checked) on a visible widget with an in-image vtable.
    let (dyn_list, item_id0) = unsafe {
        (
            std::mem::transmute::<usize, extern "win64" fn(u64) -> u64>((base as usize) + FWUI_DYN_LIST_WIDGET),
            std::mem::transmute::<usize, extern "win64" fn(u64, i32) -> i32>((base as usize) + FWUI_LIST_ITEM_ID0),
        )
    };
    let is_list = dyn_list(root_w) != 0;
    let mut best: Option<(i32, f32, bool)> = None;
    for i in 0..count as u64 {
        let child = h64(arr + i * 8);
        if !h_visible(base, child) {
            continue;
        }
        if let Some((id, area, clipped)) = h_list_item(base, child, px, py, depth + 1, clip) {
            if best.is_none_or(|(_, b, _)| area < b) {
                best = Some((id, area, clipped));
            }
        }
        if is_list && h_selectable_row(base, child) {
            if let Some(r) = h_bounds(base, child).filter(|r| h_visible_in_clip(*r, clip, px, py)) {
                if let Some(area) = h_contains(r, px, py) {
                    if best.is_none_or(|(_, b, _)| area < b) {
                        let id0 = item_id0(root_w, i as i32);
                        if id0 != -1 {
                            best = Some((id0, area, !h_inside(r, clip)));
                        }
                    }
                }
            }
        }
    }
    best
}

/// Whether the game's is_focusable may be called on `node` (build 21e): it walks the
/// list at node+0x78 ({+0 entries, +8 u16 count}) and calls each entry's vtable +0x18
/// unchecked; in some nodes an entry is a hash-like value (crash 0x230a693 in 21b / 21c).
fn h_focusable_safe(base: u64, node: u64) -> bool {
    let list = h64(node + 0x78);
    if list == 0 {
        return true; // 0xc80c30 returns 0 for an empty list
    }
    if !hptr(list) {
        return false;
    }
    let entries = h64(list);
    let count = h16(list + 8) as u64;
    if count == 0 {
        return true;
    }
    if count > 64 || !hptr(entries) {
        return false;
    }
    (0..count).all(|i| {
        let e = h64(entries + i * 8);
        e == 0 || hobj_calls(base, e, 0x18)
    })
}

/// One focus tree (controller kind: children +0x60/+0x68 u16, list flag +0x1a8,
/// focusable 0x232f250; manager kind: +0x58/+0x60, +0x198, 0x2a295f0).
fn h_walk(base: u64, root: u64, node: u64, mgr: bool, px: f32, py: f32, depth: usize, best: &mut Option<HoverPick>) {
    if depth > 6 || !hobj(base, node) || !h_focus_active(node) {
        return;
    }
    let (kids_at, count_at, list_at, focusable) =
        if mgr { (0x58, 0x60, 0x198, FWUI_IS_FOCUSABLE_2) } else { (0x60, 0x68, 0x1a8, FWUI_IS_FOCUSABLE_1) };
    // SAFETY: the game's focusable check (checked) on objects with an in-image vtable.
    let is_focusable: extern "win64" fn(u64) -> u8 = unsafe { std::mem::transmute((base as usize) + focusable) };
    let count = h16(node + count_at) as u64;
    let kids = h64(node + kids_at);
    if count > 0 && count <= 256 && hptr(kids) {
        for i in 0..count {
            let child = h64(kids + i * 8);
            if !hobj(base, child) || !h_focus_active(child) {
                continue;
            }
            let Some(cw) = h_widget_of(h64(child + 0x30)) else { continue };
            if !h_visible(base, cw) {
                continue;
            }
            let sub = h16(child + count_at);
            if sub > 0 {
                h_walk(base, root, child, mgr, px, py, depth + 1, best);
            }
            if !h_focusable_safe(base, child) || is_focusable(child) == 0 {
                continue;
            }
            if h32(child + list_at) != 0 {
                if let Some((id0, area, clipped)) = h_list_item(base, cw, px, py, 0, h_bounds(base, cw)) {
                    h_consider(best, area, clipped, HoverAct::Item { root, list: child, list_widget: cw, id0, mgr });
                }
            } else if sub == 0 {
                if let Some(area) = h_bounds(base, cw).and_then(|r| h_contains(r, px, py)) {
                    h_consider(best, area, false, HoverAct::Widget { root, widget: cw, mgr });
                }
            }
        }
    } else if h32(node + list_at) != 0 {
        if let Some(nw) = h_widget_of(h64(node + 0x30)) {
            let safe = h_focusable_safe(base, node);
            let listed = if safe && is_focusable(node) != 0 { h_list_item(base, nw, px, py, 0, h_bounds(base, nw)) } else { None };
            match listed {
                Some((id0, area, clipped)) => h_consider(best, area, clipped, HoverAct::Item { root, list: node, list_widget: nw, id0, mgr }),
                // Build 21h: a list controller whose is_focusable cannot be called (the pause
                // menu's: unsafe +0x78 list) - the visible direct row of its root widget under
                // the cursor, by index (tree dumps of 21g: rows are the root widget's children).
                None if !safe => {
                    // 21i: the game's dyn-list ids first (nested rows, e.g. Settings: rows inside a
                    // scroll container), the direct row index only when there are none (pause menu).
                    if let Some((id0, area, clipped)) = h_list_item(base, nw, px, py, 0, h_bounds(base, nw)) {
                        h_consider(best, area, clipped, HoverAct::Item { root, list: node, list_widget: nw, id0, mgr });
                    } else if let Some((idx, area, clipped)) = h_row_under(base, nw, px, py) {
                        h_consider(best, area, clipped, HoverAct::Item { root, list: node, list_widget: nw, id0: idx, mgr });
                    }
                }
                None => {}
            }
        }
    }
}

/// The visible direct child of `w` (count +0x16c, array +0x170) whose bounds hold the
/// point, smallest first: (index, area).
/// The highlight background every selectable menu row has as a child (21k: pause menu rows,
/// Settings items, left tab rail; 22ai: huge achievement/story cards nest it 2 levels deep,
/// and phone app grid icons use 0x61a7660 at depth 0).
const ROW_HIGHLIGHT_VTABLE: u64 = 0x61a_0f90;
const ICON_HIGHLIGHT_VTABLE: u64 = 0x61a_7660;

fn h_has_highlight(base: u64, w: u64, depth: usize) -> bool {
    let count = h32(w + 0x16c) as u64;
    let arr = h64(w + 0x170);
    if count == 0 || count > 64 || !hptr(arr) {
        return false;
    }
    for i in 0..count {
        let c = h64(arr + i * 8);
        if !hptr(c) {
            continue;
        }
        let vt = h64(c);
        if vt == base + ROW_HIGHLIGHT_VTABLE || (depth == 0 && vt == base + ICON_HIGHLIGHT_VTABLE) {
            return true;
        }
        if depth < 2 && h_has_highlight(base, c, depth + 1) {
            return true;
        }
    }
    false
}

fn h_selectable_row(base: u64, row: u64) -> bool {
    h_has_highlight(base, row, 0)
}

/// Whether `r` is hoverable inside `clip`: fully inside for normal rows, or >= 40% visible
/// inside `clip` (with cursor inside `clip`) for large horizontal/grid cards (22ai).
fn h_visible_in_clip(r: [f32; 4], clip: Option<[f32; 4]>, px: f32, py: f32) -> bool {
    if h_inside(r, clip) {
        return true;
    }
    let Some([cx, cy, cw, ch]) = clip else { return true };
    if h_contains([cx, cy, cw, ch], px, py).is_none() {
        return false;
    }
    let [x, y, w, h] = r;
    if w < 300.0 || h < 300.0 {
        return false;
    }
    let ox = (x + w).min(cx + cw) - x.max(cx);
    let oy = (y + h).min(cy + ch) - y.max(cy);
    ox > 0.0 && oy > 0.0 && (ox * oy) >= 0.40 * (w * h)
}

fn h_row_under(base: u64, mut w: u64, px: f32, py: f32) -> Option<(i32, f32, bool)> {
    let clip = h_bounds(base, w);
    if !h_visible(base, w) {
        return None;
    }
    // 22ak: unwrap scroll-viewport -> inner strip/grid containers (hover-tree-5/23: vt +0x6311fe0 ->
    // 1 child vt +0x631ad00 holding 14 huge cards) while keeping the outer viewport as `clip`.
    // Do NOT check `!h_selectable_row(only)` here because `h_has_highlight` recurses depth 2 into cards!
    for _ in 0..2 {
        let count = h32(w + 0x16c) as i32;
        let arr = h64(w + 0x170);
        if count == 1 && hptr(arr) {
            let only = h64(arr);
            if h_visible(base, only) && h32(only + 0x16c) > 1 {
                w = only;
                continue;
            }
        }
        break;
    }
    let count = h32(w + 0x16c) as i32;
    let arr = h64(w + 0x170);
    if !(1..=512).contains(&count) || !hptr(arr) {
        return None;
    }
    let mut best: Option<(i32, f32, bool)> = None;
    for i in 0..count {
        let c = h64(arr + i as u64 * 8);
        if !h_visible(base, c) || !h_selectable_row(base, c) {
            continue;
        }
        if let Some(r) = h_bounds(base, c).filter(|r| h_visible_in_clip(*r, clip, px, py)) {
            if let Some(area) = h_contains(r, px, py) {
                if best.is_none_or(|(_, b, _)| area < b) {
                    best = Some((i, area, !h_inside(r, clip)));
                }
            }
        }
    }
    best
}

static HOVER_LAST_REQ: std::sync::Mutex<(u64, i32)> = std::sync::Mutex::new((0, i32::MIN));
/// The list controller and its widget the hover last focused (for the wheel, 21k).
static HOVER_LAST_LIST: std::sync::Mutex<(u64, u64)> = std::sync::Mutex::new((0, 0));
/// Where the cursor was (nx, ny bits) when the wheel last moved the selection: hover
/// waits until the cursor moves away from there (21l: the list scrolled under the still
/// cursor and the next walk snapped the selection back to the row under it).
static WHEEL_LOCK: std::sync::Mutex<Option<(f32, f32)>> = std::sync::Mutex::new(None);
const WHEEL_LOCK_MOVE: f32 = 0.012;

static HOVER_REQ_LOGS: AtomicU32 = AtomicU32::new(0);

fn hd_fields(list: u64) -> String {
    copy(list + 0x170, 0x40).map_or("?".into(), |b| {
        b.chunks(4).enumerate().map(|(i, c)| format!("+{:x}={:08x}", 0x170 + i * 4, u32::from_le_bytes([c[0], c[1], c[2], c[3]]))).collect::<Vec<_>>().join(" ")
    })
}

/// Entry of either screens loop (ecx = count, rdx = focus wrappers): message
/// driven (build 21 test), so it only counts now; the walk runs per frame.
static HOVER_LOOP_CALLS: AtomicU64 = AtomicU64::new(0);
unsafe extern "C" fn hover_loop(_regs: *mut larp_loader::callhook::Regs) {
    HOVER_LOOP_CALLS.fetch_add(1, Ordering::Relaxed);
}

/// The UI system (this of the message handler 0x583f9b0, vtable 0x619e180) and
/// the thread it runs on.
const UI_SYS_HANDLER: usize = 0x583_f9b0;
const UI_SYS_HANDLER_ENTRY: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57];
const UI_SYS_VTABLE: u64 = 0x619_e180;
static UI_SYS: AtomicU64 = AtomicU64::new(0);
static UI_SYS_TID: AtomicU32 = AtomicU32::new(0);
unsafe extern "C" fn ui_sys_handler(regs: *mut larp_loader::callhook::Regs) {
    let base = BASE.load(Ordering::Relaxed) as u64;
    // SAFETY: callhook's saved registers.
    let this = unsafe { (*regs).rcx };
    if base == 0 || !hptr(this) || h64(this) != base + UI_SYS_VTABLE {
        return;
    }
    let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let old = UI_SYS.swap(this, Ordering::Relaxed);
    let old_tid = UI_SYS_TID.swap(tid, Ordering::Relaxed);
    if (old != this || old_tid != tid) && HOVER_SEEN_LOGS.fetch_add(1, Ordering::Relaxed) < 40 {
        tracing::info!(ui_system = format_args!("{this:#x}"), thread = tid, "native input: menu hover: UI system (message handler) seen");
    }
    if menu_hover_probe() {
        // SAFETY: callhook's saved registers; &ret is the handler's entry rsp.
        let (sp, msg) = unsafe { (std::ptr::addr_of!((*regs).ret) as u64, (*regs).rdx) };
        hover_probe(base, this, tid, sp, msg);
        return;
    }
    // Build 21e: the handler only records the UI systems; the walk runs once per frame at the
    // entry of the menus' input broadcaster 0xcab350 (21c showed the handler is message-driven).
    if menu_hover_enabled() {
        let mut uis = UI_SYSTEMS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !uis.contains(&this) {
            if uis.len() >= 16 {
                uis.remove(0);
            }
            uis.push(this);
        }
    }
}
static UI_SYSTEMS: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

/// The menus' per-frame input broadcaster (job at rcx): its entry is the hover's place.
const UI_FRAME_JOB: usize = 0xca_b350;
const UI_FRAME_JOB_ENTRY: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
static UI_FRAME_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static UI_FRAME_CALLS: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn ui_frame_job(_regs: *mut larp_loader::callhook::Regs) {
    let base = BASE.load(Ordering::Relaxed) as u64;
    if base == 0 || !menu_hover_enabled() || UI_FRAME_BUSY.swap(true, Ordering::Acquire) {
        return;
    }
    if UI_FRAME_CALLS.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!("native input: menu hover: per-frame input broadcaster running (the walk runs here)");
    }
    let uis: Vec<u64> = UI_SYSTEMS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let mut gone = Vec::new();
    for ui in uis {
        if !hptr(ui) || h64(ui) != base + UI_SYS_VTABLE {
            gone.push(ui);
            continue;
        }
        let depth = h32(ui + 0x5c) as u64;
        let stack = h64(ui + 0x60);
        if depth == 0 || depth > 64 || !hptr(stack) {
            continue;
        }
        // Every entry of the screen stack (21f), top first.
        let mut entries: Vec<(u64, u64)> = Vec::new();
        for k in (0..depth).rev() {
            let e = h64(stack + k * 8);
            if !hptr(e) {
                continue;
            }
            let (c, sc) = (h32(e + 0x2c) as u64, h64(e + 0x30));
            if (1..=64).contains(&c) && hptr(sc) {
                entries.push((c, sc));
            }
        }
        hover_walk(base, ui, &entries);
    }
    if !gone.is_empty() {
        UI_SYSTEMS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|u| !gone.contains(u));
    }
    UI_FRAME_BUSY.store(false, Ordering::Release);
}
static HOVER_SEEN_LOGS: AtomicU32 = AtomicU32::new(0);

/// Per UI system (build 21c): screens signature and since when, last cursor
/// walked, handler calls in the current second.
struct HoverUi {
    ui: u64,
    sig: (u64, u64, u64, u64),
    sig_since_ms: u64,
    cursor: u64,
    calls: u32,
    calls_since_ms: u64,
}
static HOVER_UIS: std::sync::Mutex<Vec<HoverUi>> = std::sync::Mutex::new(Vec::new());
const HOVER_STEADY_MS: u64 = 250;
static HOVER_RATE_LOGS: AtomicU32 = AtomicU32::new(0);
/// 22ak: true when the cursor is currently over a selectable menu widget; gates LMB clicks in menus
/// so clicking empty space never accidentally activates a focused item.
static HOVER_ON_ITEM: AtomicBool = AtomicBool::new(false);
static HOVER_MENU_ACTIVE: AtomicBool = AtomicBool::new(false);

/// `LARP_NATIVE_DIAG=1` (1.4.1's research switch): the hover tree dump at each new steady menu.
fn hover_diag() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_NATIVE_DIAG").is_some_and(|v| v == "1"))
}

/// The screens' signature: every stack entry's count, array, first wrapper and its object,
/// and (1.4.1) each screen's shape ([`screen_shape`]).
fn hover_sig(entries: &[(u64, u64)]) -> (u64, u64, u64, u64) {
    entries.iter().fold((0u64, 0u64, 0u64, 0u64), |a, &(c, sc)| {
        let first = if c > 0 && hptr(sc) { h64(sc) } else { 0 };
        let obj = if hptr(first) { h64(first) } else { 0 };
        let shape = if hptr(sc) { (0..c.min(64)).fold(0u64, |s, i| s.wrapping_mul(31) ^ screen_shape(h64(sc + i * 8))) } else { 0 };
        (a.0.wrapping_mul(31) ^ c, a.1.wrapping_mul(31) ^ sc, a.2.wrapping_mul(31) ^ first, a.3.wrapping_mul(31) ^ obj ^ shape.rotate_left(17))
    })
}

/// One screen's shape (1.4.1): its wrapper, kind and object, the object's children array and
/// count, its root widget and the root widget's children array and count. A screen being built
/// or torn down changes it.
fn screen_shape(wrapper: u64) -> u64 {
    if !hptr(wrapper) {
        return 0;
    }
    let kind = h8(wrapper + 8);
    let obj = h64(wrapper);
    if !hptr(obj) {
        return wrapper ^ u64::from(kind);
    }
    let (kids_at, count_at) = if kind == 1 { (0x58, 0x60) } else { (0x60, 0x68) };
    let holder = h64(obj + 0x30);
    let w = if hptr(holder) { h64(holder + 0x10) } else { 0 };
    let (wc, wa) = if hptr(w) { (u64::from(h32(w + 0x16c)), h64(w + 0x170)) } else { (0, 0) };
    [wrapper, u64::from(kind), obj, h64(obj + kids_at), u64::from(h16(obj + count_at)), holder, w, wc, wa]
        .iter()
        .fold(0u64, |s, v| s.rotate_left(9).wrapping_mul(0x100_0000_01b3) ^ v)
}

fn hover_walk(base: u64, ui: u64, entries: &[(u64, u64)]) {
    let count: u64 = entries.iter().map(|e| e.0).sum();
    let free = our_window_in_front() && !crate::native::mouse_captured();
    let now = sf_now_ms();
    // 1.4.1: never while our F10 menu is open, opening (its key down) or just closed.
    // SAFETY: a plain query.
    let f10 = crate::modules::gameinput::f10_open() || unsafe { GetAsyncKeyState(0x79) } < 0;
    if !free || f10_quiet(f10, now, &HOVER_F10_SEEN_MS) {
        HOVER_FREE_SINCE.store(0, Ordering::Relaxed);
        HOVER_ON_ITEM.store(false, Ordering::Relaxed);
        HOVER_MENU_ACTIVE.store(false, Ordering::Relaxed);
        return;
    }
    let _ = HOVER_FREE_SINCE.compare_exchange(0, now, Ordering::Relaxed, Ordering::Relaxed);
    // The screens must hold still (every stack entry: count, array, first wrapper, its
    // object, each screen's shape) for HOVER_STEADY_MS.
    let sig = hover_sig(entries);
    let cursor = cursor_in_client();
    let key = cursor.map_or(u64::MAX, |(x, y)| (u64::from(x.to_bits()) << 32) | u64::from(y.to_bits()));
    let (steady, moved) = {
        let mut uis = HOVER_UIS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let i = match uis.iter().position(|u| u.ui == ui) {
            Some(i) => i,
            None => {
                if uis.len() >= 32 {
                    uis.remove(0);
                }
                uis.push(HoverUi { ui, sig, sig_since_ms: now, cursor: u64::MAX, calls: 0, calls_since_ms: now });
                uis.len() - 1
            }
        };
        let u = &mut uis[i];
        // Handler calls per second, per UI system (how often the walk can run).
        u.calls += 1;
        if now.saturating_sub(u.calls_since_ms) >= 1000 {
            if HOVER_RATE_LOGS.fetch_add(1, Ordering::Relaxed) < 60 {
                tracing::info!(ui_system = format_args!("{ui:#x}"), calls_per_s = u.calls, screens = count, "native input: menu hover: UI system message rate while the menu is open");
            }
            u.calls = 0;
            u.calls_since_ms = now;
        }
        if u.sig != sig {
            u.sig = sig;
            u.sig_since_ms = now;
        }
        let steady = now.saturating_sub(u.sig_since_ms) >= HOVER_STEADY_MS;
        let moved = steady && key != u64::MAX && u.cursor != key;
        if moved {
            u.cursor = key;
        }
        (steady, moved)
    };
    let open_ms = now.saturating_sub(HOVER_FREE_SINCE.load(Ordering::Relaxed));
    if !steady || open_ms < HOVER_MIN_OPEN_MS || !(1..=256).contains(&count) {
        return;
    }
    HOVER_MENU_ACTIVE.store(true, Ordering::Relaxed);
    // The full tree dump: once per steady menu (per UI system and screens), and on F7.
    {
        let sig_hash = sig.0 ^ sig.1.rotate_left(13) ^ sig.2.rotate_left(29) ^ sig.3.rotate_left(41);
        let f7 = {
            let generation = HOVER_DUMP_GEN.load(Ordering::Relaxed);
            let mut done = HOVER_DUMP_DONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match done.iter_mut().find(|d| d.0 == ui) {
                Some(d) if d.1 == generation => false,
                Some(d) => {
                    d.1 = generation;
                    true
                }
                None => {
                    if done.len() >= 64 {
                        done.remove(0);
                    }
                    // First sight: no F7 owed for presses before this UI system existed.
                    done.push((ui, generation));
                    false
                }
            }
        };
        let first_time = {
            let mut d = HOVER_DUMPED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if d.contains(&(ui, sig_hash)) {
                false
            } else {
                if d.len() >= 64 {
                    d.remove(0);
                }
                d.push((ui, sig_hash));
                true
            }
        };
        // 1.4.1: the dump at each new steady menu is research (LARP_NATIVE_DIAG=1) only.
        if f7 || (first_time && hover_diag()) {
            let (nx, ny) = cursor.unwrap_or((0.5, 0.5));
            hover_dump(base, ui, entries, nx, ny, if f7 { "F7" } else { "menu steady" });
        }
    }
    if !moved {
        return;
    }
    let Some((nx, ny)) = cursor else { return };
    {
        let mut lock = WHEEL_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((lx, ly)) = *lock {
            if (nx - lx).abs() < WHEEL_LOCK_MOVE && (ny - ly).abs() < WHEEL_LOCK_MOVE {
                return; // the wheel's selection stands until the cursor really moves
            }
            *lock = None;
        }
    }
    let walk = HOVER_WALKS.fetch_add(1, Ordering::Relaxed);
    let log_this = walk < 30 || walk % 200 == 0;
    let mut best: Option<HoverPick> = None;
    for &(n, screens) in entries {
    for i in 0..n {
        let wrapper = h64(screens + i * 8);
        if !hptr(wrapper) {
            continue;
        }
        let kind = h8(wrapper + 8);
        let obj = h64(wrapper);
        if !hobj(base, obj) || !h_focus_active(obj) {
            continue;
        }
        let Some(root_w) = h_widget_of(h64(obj + 0x30)) else { continue };
        if !h_visible(base, root_w) {
            continue;
        }
        let (px, py) = match h_bounds(base, h_top_root(root_w)) {
            Some([rx, ry, rw, rh]) => (rx + nx * rw, ry + ny * rh),
            None => (nx, ny),
        };
        match kind {
            0 => h_walk(base, obj, obj, false, px, py, 0, &mut best),
            1 => h_walk(base, obj, obj, true, px, py, 0, &mut best),
            _ => {}
        }
    }
    }
    // 1.4.1: the screens changed while the walk ran: none of the game's setters on what it found.
    if hover_sig(entries) != sig {
        HOVER_ON_ITEM.store(false, Ordering::Relaxed);
        if log_this {
            tracing::info!(nx, ny, walk, "native input: menu hover: the screens changed during the walk; nothing focused");
        }
        return;
    }
    let Some(HoverPick { act, clipped, .. }) = best else {
        HOVER_ON_ITEM.store(false, Ordering::Relaxed);
        if log_this {
            tracing::info!(nx, ny, screens = count, walk, loop_calls = HOVER_LOOP_CALLS.load(Ordering::Relaxed), "native input: menu hover: nothing focusable under the cursor");
        }
        timeline_line(format_args!("hover {nx:.3},{ny:.3}: nothing focusable"));
        return;
    };
    // 1.4.1: what the setters are called on is still an object of the title.
    let alive = match act {
        HoverAct::Widget { root, widget, .. } => hobj(base, root) && hobj(base, widget),
        HoverAct::Item { root, list, list_widget, .. } => hobj(base, root) && hobj(base, list) && hobj(base, list_widget),
    };
    if !alive {
        HOVER_ON_ITEM.store(false, Ordering::Relaxed);
        return;
    }
    HOVER_ON_ITEM.store(true, Ordering::Relaxed);
    // 22al: if hovering a partially-clipped edge card (like ANIMALS [3] in Progress), lock hover
    // at (nx, ny) so the carousel smoothly brings it into view and STOPS instead of chaining to the end.
    if clipped {
        *WHEEL_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((nx, ny));
    }
    let b = base as usize;
    // SAFETY: the game's focus setters (checked), as the Darner hover calls them.
    let (ctrl_set, ctrl_focus, mgr_set, mgr_focus) = unsafe {
        (
            std::mem::transmute::<usize, extern "win64" fn(u64, *const HoverTarget, u32)>(b + FWUI_CTRL_SET_TARGET),
            std::mem::transmute::<usize, extern "win64" fn(u64, u32, u8)>(b + FWUI_CTRL_PROCESS_FOCUS),
            std::mem::transmute::<usize, extern "win64" fn(u64, *const HoverTarget, u32)>(b + FWUI_MGR_SET_TARGET),
            std::mem::transmute::<usize, extern "win64" fn(u64, u32, u8)>(b + FWUI_MGR_PROCESS_FOCUS),
        )
    };
    let target = |w: u64| HoverTarget { widget: w, slot_idx: -1, sub_idx: -1, item_id0: -1, item_id1: -1 };
    let what = match act {
        HoverAct::Widget { root, widget, mgr } => {
            let t = target(widget);
            if mgr { mgr_set(root, &t, 2) } else { ctrl_set(root, &t, 3) }
            format!("{} widget {widget:#x}", if mgr { "manager" } else { "control" })
        }
        HoverAct::Item { root, list, list_widget, id0, mgr } => {
            if list != root {
                let t = target(list_widget);
                if mgr { mgr_set(root, &t, 2) } else { ctrl_set(root, &t, 3) }
            }
            // Current item (+0x19c ctrl / +0x190 mgr); request (+0x180/+0x184 ctrl, +0x178/+0x17c mgr).
            let (cur, req) = if mgr { (0x190, 0x178) } else { (0x19c, 0x180) };
            // Not again for the same list and item (21h: +0x19c read -1 with an item selected,
            // so it cannot tell "already there").
            if !mgr {
                *HOVER_LAST_LIST.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = (list, list_widget);
            }
            let repeat = {
                let mut last = HOVER_LAST_REQ.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let same = *last == (list, id0);
                *last = (list, id0);
                same
            };
            if !repeat && h32(list + cur) as i32 != id0 {
                let log_req = HOVER_REQ_LOGS.fetch_add(1, Ordering::Relaxed) < 12;
                let before = if log_req { hd_fields(list) } else { String::new() };
                // SAFETY: the list's own request fields, written as the Darner hover does, then the
                // game's ProcessFocus reads them.
                unsafe {
                    ((list + req) as *mut u32).write_unaligned(id0 as u32);
                    ((list + req + 4) as *mut u32).write_unaligned(u32::MAX);
                }
                if mgr { mgr_focus(list, 2, 1) } else { ctrl_focus(list, 3, 1) }
                if log_req {
                    tracing::info!(list = format_args!("{list:#x}"), id0, before = %before, after = %hd_fields(list), "native input: menu hover: focus request (controller fields +0x170..+0x1af)");
                }
            }
            format!("{} list item {id0} of {list:#x}", if mgr { "manager" } else { "control" })
        }
    };
    if log_this {
        tracing::info!(nx, ny, walk, target = %what, "native input: menu hover: focus moves to the item under the cursor");
    }
    timeline_line(format_args!("hover {nx:.3},{ny:.3}: focus -> {what}"));
}

// ---------------------------------------------------------------------------
// Hover probe (menu_pointer = hover-probe, build 21d research). Who calls the UI
// message handler 0x583f9b0, and how often: the per-frame job that turns input
// into UI messages is the place for a live hover walk. Stack scan from the
// handler's entry rsp: values that point into the game image right after a call
// instruction (E8 rel32; FF /2 with ModRM reg/mem forms) are return addresses.
// ---------------------------------------------------------------------------

static HOVER_PROBE_PATHS: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
static HOVER_PROBE_RATE: std::sync::Mutex<Vec<(u64, u32, u64)>> = std::sync::Mutex::new(Vec::new());
static HOVER_PROBE_LOGS: AtomicU32 = AtomicU32::new(0);

/// Whether `ret` (in the image) follows a call instruction.
fn after_call(ret: u64) -> bool {
    let Some(b) = copy(ret - 7, 7) else { return false };
    // b[i] is the byte at ret - 7 + i.
    b[2] == 0xe8 // call rel32 (5)
        || (b[5] == 0xff && (b[6] & 0x38) == 0x10 && b[6] >= 0xc0) // call reg (2)
        || (b[4] == 0xff && (b[5] & 0x38) == 0x10 && (b[5] & 0xc0) == 0x40) // call [reg+d8] (3)
        || (b[3] == 0xff && (b[4] & 0x38) == 0x10 && (b[4] & 0xc0) == 0x40) // call [reg+sib+d8] (4)
        || (b[1] == 0xff && (b[2] & 0x38) == 0x10 && ((b[2] & 0xc0) == 0x80 || b[2] == 0x15)) // call [reg+d32] / [rip+d32] (6)
        || (b[0] == 0xff && (b[1] & 0x38) == 0x10 && (b[1] & 0xc0) == 0x80) // call [reg+sib+d32] (7)
}

fn hover_probe(base: u64, ui: u64, tid: u32, sp: u64, msg: u64) {
    let now = sf_now_ms();
    // Calls per second per UI system, while the pointer is free (a menu), <= 80 lines.
    {
        let mut r = HOVER_PROBE_RATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let i = match r.iter().position(|e| e.0 == ui) {
            Some(i) => i,
            None => {
                if r.len() >= 32 {
                    r.remove(0);
                }
                r.push((ui, 0, now));
                r.len() - 1
            }
        };
        r[i].1 += 1;
        if now.saturating_sub(r[i].2) >= 1000 {
            let free = !crate::native::mouse_captured();
            if HOVER_PROBE_LOGS.fetch_add(1, Ordering::Relaxed) < 80 {
                tracing::info!(ui_system = format_args!("{ui:#x}"), calls_per_s = r[i].1, menu = free, thread = tid, "native input: hover probe: UI message handler rate");
            }
            r[i].1 = 0;
            r[i].2 = now;
        }
    }
    // The call path: return addresses on the stack (up to 24, scanning 0x1000 bytes).
    let Some(stack) = copy(sp, 0x1000) else { return };
    let image = base..base + 0x0c00_0000;
    let mut path: Vec<u64> = Vec::new();
    for k in 0..(0x1000 / 8) {
        let v = rd_u64(&stack, k * 8);
        if image.contains(&v) && v > base + 0x1000 && after_call(v) {
            path.push(v - base);
            if path.len() >= 24 {
                break;
            }
        }
    }
    let key = path.iter().take(4).fold(0xcbf2_9ce4_8422_2325u64, |h, a| (h ^ a).wrapping_mul(0x100_0000_01b3));
    {
        let mut seen = HOVER_PROBE_PATHS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen.contains(&key) || seen.len() >= 40 {
            return;
        }
        seen.push(key);
    }
    let msg_vt = h64(msg).wrapping_sub(base);
    let text: Vec<String> = path.iter().map(|a| format!("{a:#x}")).collect();
    tracing::info!(ui_system = format_args!("{ui:#x}"), thread = tid, message_vtable = format_args!("title+{msg_vt:#x}"), menu = !crate::native::mouse_captured(), path = %text.join(" <- "), "native input: hover probe: new call path into the UI message handler");
    timeline_line(format_args!("hover probe: UI {ui:#x} called via {}", text.iter().take(6).cloned().collect::<Vec<_>>().join(" <- ")));
}

// ---------------------------------------------------------------------------
// Hover probe 2 (menu_pointer = hover-probe): which function of the browsing
// chain runs at frame rate (the UI's per-frame job). Entry counters only.
// ---------------------------------------------------------------------------

/// (rva, whole-instruction prologue, name).
const FRAME_CANDIDATES: [(usize, &[u8], &str); 7] = [
    (0x22b_3210, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], "0x22b3210 UI module driver"),
    (0xca_b350, &[0x56, 0x57, 0x48, 0x83, 0xec, 0x28], "0xcab350"),
    (0xca_c070, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54], "0xcac070"),
    (0xc7_0410, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], "0xc70410"),
    (0x225_4680, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], "0x2254680"),
    (0x4de_8620, &[0x56, 0x48, 0x83, 0xec, 0x20], "0x4de8620 job wrapper"),
    (0x583_f0d0, &[0x41, 0x56, 0x56, 0x57, 0x55], "0x583f0d0 message dispatcher"),
];
struct FrameCount {
    calls: AtomicU32,
    since_ms: AtomicU64,
    threads: std::sync::Mutex<Vec<u32>>,
}
static FRAME_COUNTS: [FrameCount; 7] = [const { FrameCount { calls: AtomicU32::new(0), since_ms: AtomicU64::new(0), threads: std::sync::Mutex::new(Vec::new()) } }; 7];
static FRAME_LOGS: AtomicU32 = AtomicU32::new(0);

fn frame_count(i: usize) {
    let c = &FRAME_COUNTS[i];
    let n = c.calls.fetch_add(1, Ordering::Relaxed) + 1;
    let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    {
        let mut t = c.threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !t.contains(&tid) && t.len() < 16 {
            t.push(tid);
        }
    }
    let now = sf_now_ms();
    let since = c.since_ms.load(Ordering::Relaxed);
    if since == 0 {
        c.since_ms.store(now, Ordering::Relaxed);
    } else if now.saturating_sub(since) >= 1000 && c.since_ms.compare_exchange(since, now, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
        c.calls.store(0, Ordering::Relaxed);
        let threads = std::mem::take(&mut *c.threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        if FRAME_LOGS.fetch_add(1, Ordering::Relaxed) < 400 {
            tracing::info!(function = FRAME_CANDIDATES[i].2, calls_per_s = n, threads = threads.len(), thread_ids = ?threads, menu = !crate::native::mouse_captured(), "native input: hover probe 2: call rate");
        }
    }
}
macro_rules! frame_hook {
    ($name:ident, $i:expr) => {
        unsafe extern "C" fn $name(_regs: *mut larp_loader::callhook::Regs) {
            frame_count($i);
        }
    };
}
frame_hook!(frame_hook_0, 0);
frame_hook!(frame_hook_1, 1);
frame_hook!(frame_hook_2, 2);
frame_hook!(frame_hook_3, 3);
frame_hook!(frame_hook_4, 4);
frame_hook!(frame_hook_5, 5);
frame_hook!(frame_hook_6, 6);

fn install_frame_probe(base: usize) {
    let hooks: [larp_loader::callhook::Before; 7] = [frame_hook_0, frame_hook_1, frame_hook_2, frame_hook_3, frame_hook_4, frame_hook_5, frame_hook_6];
    for (i, (rva, entry, name)) in FRAME_CANDIDATES.iter().enumerate() {
        // SAFETY: this build; the listed bytes are whole, position-independent instructions.
        match unsafe { larp_loader::callhook::hook_entry(base + rva, entry, hooks[i]) } {
            Ok(()) => tracing::info!(function = name, "native input: hover probe 2: counting calls"),
            Err(e) => tracing::warn!(function = name, error = %e, "native input: hover probe 2: not hooked"),
        }
    }
}

// ---------------------------------------------------------------------------
// Hover tree dump (build 21f): the whole focus tree of every screen of every
// stack entry of a UI system, to hover-tree-N.txt in the logs folder - written
// from the per-frame job (0xcab350 entry), once per steady menu and on F7.
// Read-only apart from the game's own bounds / list-id / is_focusable calls
// (is_focusable only when h_focusable_safe).
// ---------------------------------------------------------------------------

/// F7 generation: every UI system dumps once per F7 (21k; before, the first UI system
/// to walk took the request - always the hidden pause menu while Settings was up).
static HOVER_DUMP_GEN: AtomicU32 = AtomicU32::new(0);
static HOVER_DUMP_DONE: std::sync::Mutex<Vec<(u64, u32)>> = std::sync::Mutex::new(Vec::new());
static HOVER_DUMPED: std::sync::Mutex<Vec<(u64, u64)>> = std::sync::Mutex::new(Vec::new());
static HOVER_DUMPS: AtomicU32 = AtomicU32::new(0);
const HOVER_DUMP_LINES: usize = 6000;

/// F7 in a menu asks for a hover tree dump (taken by the next walk).
pub fn hover_dump_ask() {
    if menu_hover_enabled() {
        HOVER_DUMP_GEN.fetch_add(1, Ordering::Relaxed);
    }
}

fn hd_rel(base: u64, v: u64) -> String {
    if v >= base && v < base + 0x0c00_0000 { format!("title+{:#x}", v - base) } else { format!("{v:#x}") }
}

fn hd_widget(base: u64, w: u64, px: f32, py: f32) -> String {
    if !hptr(w) {
        return format!("widget {w:#x} (not a pointer)");
    }
    let vt = h64(w);
    let flags = h32(w + 0x148);
    let (b153, b155) = (h8(w + 0x153), h8(w + 0x155));
    let bounds = h_bounds(base, w);
    let inside = bounds.and_then(|r| h_contains(r, px, py)).is_some();
    format!(
        "widget {w:#x} vt {} flags148 {flags:#x}{} b153 {b153} b155 {b155} visible {} bounds {} {}",
        hd_rel(base, vt),
        if flags & 0x400 != 0 { " (HIDDEN bit 0x400)" } else { "" },
        h_visible(base, w),
        bounds.map_or("none".into(), |[x, y, bw, bh]| format!("[{x:.1},{y:.1} {bw:.1}x{bh:.1}]")),
        if inside { "<== CURSOR INSIDE" } else { "" }
    )
}

fn hd_list(base: u64, w: u64, px: f32, py: f32, depth: usize, out: &mut Vec<String>) {
    if depth > 5 || out.len() >= HOVER_DUMP_LINES || !hobj(base, w) {
        return;
    }
    let count = h32(w + 0x16c) as i32;
    let arr = h64(w + 0x170);
    if !(1..=512).contains(&count) || !hptr(arr) {
        return;
    }
    // SAFETY: the game's helpers (checked at install) on a widget with an in-image vtable.
    let (dyn_list, item_id0) = unsafe {
        (
            std::mem::transmute::<usize, extern "win64" fn(u64) -> u64>((base as usize) + FWUI_DYN_LIST_WIDGET),
            std::mem::transmute::<usize, extern "win64" fn(u64, i32) -> i32>((base as usize) + FWUI_LIST_ITEM_ID0),
        )
    };
    let is_list = dyn_list(w) != 0;
    let pad = "  ".repeat(depth + 3);
    out.push(format!("{pad}children of {w:#x}: {count} (dyn list: {is_list})"));
    for i in 0..count as u64 {
        if out.len() >= HOVER_DUMP_LINES {
            return;
        }
        let c = h64(arr + i * 8);
        let id = if is_list && hobj(base, c) { format!(" id0 {}", item_id0(w, i as i32)) } else { String::new() };
        out.push(format!("{pad}  [{i}]{id} {}", hd_widget(base, c, px, py)));
        hd_list(base, c, px, py, depth + 1, out);
    }
}

fn hd_node(base: u64, node: u64, mgr: bool, px: f32, py: f32, depth: usize, out: &mut Vec<String>) {
    if depth > 8 || out.len() >= HOVER_DUMP_LINES {
        return;
    }
    let pad = "  ".repeat(depth + 2);
    if !hobj(base, node) {
        out.push(format!("{pad}node {node:#x}: not an object (vtable {})", hd_rel(base, if hptr(node) { h64(node) } else { 0 })));
        return;
    }
    let (kids_at, count_at, list_at, focusable_fn) =
        if mgr { (0x58, 0x60, 0x198, FWUI_IS_FOCUSABLE_2) } else { (0x60, 0x68, 0x1a8, FWUI_IS_FOCUSABLE_1) };
    let p48 = h64(node + 0x48);
    let active = h_focus_active(node);
    let kids = h64(node + kids_at);
    let count = h16(node + count_at) as u64;
    let list_flag = h32(node + list_at);
    let safe = h_focusable_safe(base, node);
    let focusable = if safe {
        // SAFETY: the game's is_focusable (checked) on a node that passed h_focusable_safe.
        let f: extern "win64" fn(u64) -> u8 = unsafe { std::mem::transmute((base as usize) + focusable_fn) };
        format!("{}", f(node))
    } else {
        "SKIPPED (unsafe +0x78 list)".into()
    };
    let holder = h64(node + 0x30);
    let w = h_widget_of(holder).unwrap_or(0);
    let cur = if mgr { h32(node + 0x190) as i32 } else { h32(node + 0x19c) as i32 };
    out.push(format!(
        "{pad}{} node {node:#x} vt {} active {active} (+0x48 {p48:#x} -> +0x20 {}) children {count} list_flag {list_flag:#x} focusable {focusable} current_item {cur}",
        if mgr { "MGR" } else { "CTRL" },
        hd_rel(base, h64(node)),
        if hptr(p48) { h8(p48 + 0x20) } else { 0 }
    ));
    out.push(format!("{pad}  holder {holder:#x} -> {}", hd_widget(base, w, px, py)));
    if list_flag != 0 && w != 0 {
        hd_list(base, w, px, py, 0, out);
    }
    if count > 0 && count <= 256 && hptr(kids) {
        for i in 0..count {
            hd_node(base, h64(kids + i * 8), mgr, px, py, depth + 1, out);
        }
    }
}

/// Dumps visible header/tab-bar widgets (y + h <= 360) under `top root` up to depth 8 so F7
/// captures Settings/Pause horizontal Tab/Q bars that live outside the active list controller.
fn hd_top_bar(base: u64, w: u64, px: f32, py: f32, depth: usize, out: &mut Vec<String>) {
    if depth > 8 || out.len() >= HOVER_DUMP_LINES || !hobj(base, w) {
        return;
    }
    let count = h32(w + 0x16c) as u64;
    let arr = h64(w + 0x170);
    if count == 0 || count > 256 || !hptr(arr) {
        return;
    }
    let pad = "  ".repeat(depth + 2);
    for i in 0..count {
        if out.len() >= HOVER_DUMP_LINES {
            return;
        }
        let c = h64(arr + i * 8);
        if !h_visible(base, c) {
            continue;
        }
        if let Some([_, y, _, h]) = h_bounds(base, c) {
            if y >= 360.0 {
                continue;
            }
            if y + h <= 360.0 {
                out.push(format!("{pad}[{i}] {}", hd_widget(base, c, px, py)));
            }
        }
        hd_top_bar(base, c, px, py, depth + 1, out);
    }
}

fn hover_dump(base: u64, ui: u64, entries: &[(u64, u64)], nx: f32, ny: f32, why: &str) {
    let dir = std::path::Path::new(&std::env::var_os("APPDATA").unwrap_or_default()).join("larp-native").join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let n = HOVER_DUMPS.fetch_add(1, Ordering::Relaxed) + 1;
    let path = dir.join(format!("hover-tree-{n}.txt"));
    // Written as it goes (after the header and after every screen), so a crash in a game
    // helper still leaves what was gathered.
    let save = |out: &Vec<String>| {
        let _ = std::fs::write(&path, out.join("\n"));
    };
    tracing::info!(path = %path.display(), why, ui_system = format_args!("{ui:#x}"), "native input: menu hover: tree dump started");
    let mut out: Vec<String> = Vec::new();
    out.push(format!("hover tree dump ({why})  UTC {}  ui_system {ui:#x} vt {}  cursor nx {nx:.4} ny {ny:.4}", utc_ms(), hd_rel(base, h64(ui))));
    let depth = h32(ui + 0x5c) as u64;
    let stack = h64(ui + 0x60);
    out.push(format!("screen stack depth {depth} (all entries, top first): {}", entries.len()));
    if depth > 1 && depth <= 64 && hptr(stack) {
        for k in (0..depth).rev() {
            let e = h64(stack + k * 8);
            let (c, sc) = if hptr(e) { (h32(e + 0x2c), h64(e + 0x30)) } else { (0, 0) };
            out.push(format!("  raw stack[{k}]: entry {e:#x} count {c} screens {sc:#x}"));
        }
    }
    save(&out);
    let mut dumped_top = 0u64;
    for (k, &(n, screens)) in entries.iter().enumerate() {
        out.push(format!("== stack entry {k}: {n} screens at {screens:#x}"));
        for i in 0..n {
            let wrapper = h64(screens + i * 8);
            if !hptr(wrapper) {
                out.push(format!("  screen {i}: wrapper {wrapper:#x} (not a pointer)"));
                continue;
            }
            let kind = h8(wrapper + 8);
            let obj = h64(wrapper);
            let root = h_widget_of(h64(obj + 0x30)).unwrap_or(0);
            let top = if root != 0 { h_top_root(root) } else { 0 };
            let tb = h_bounds(base, top);
            let (px, py) = match tb {
                Some([rx, ry, rw, rh]) => (rx + nx * rw, ry + ny * rh),
                None => (nx, ny),
            };
            out.push(format!("  screen {i}: wrapper {wrapper:#x} kind {kind} ({}) object {obj:#x} vt {}", match kind { 0 => "controller", 1 => "manager", _ => "?" }, hd_rel(base, h64(obj))));
            out.push(format!("    root {}", hd_widget(base, root, px, py)));
            out.push(format!("    top root {top:#x} bounds {}  -> cursor point px {px:.1} py {py:.1}", tb.map_or("none".into(), |[x, y, w, h]| format!("[{x:.1},{y:.1} {w:.1}x{h:.1}]"))));
            if kind <= 1 {
                hd_node(base, obj, kind == 1, px, py, 0, &mut out);
            }
            if top != 0 && top != dumped_top {
                dumped_top = top;
                out.push(format!("  == top-bar widgets under top root {top:#x} (y < 360) =="));
                hd_top_bar(base, top, px, py, 0, &mut out);
            }
            save(&out);
        }
    }
    if out.len() >= HOVER_DUMP_LINES {
        out.push(format!("... cut at {HOVER_DUMP_LINES} lines"));
    }
    match std::fs::write(&path, out.join("\n")) {
        Ok(()) => tracing::info!(path = %path.display(), lines = out.len(), why, ui_system = format_args!("{ui:#x}"), "native input: menu hover: tree dump written"),
        Err(e) => tracing::warn!(error = %e, "native input: menu hover: tree dump not written"),
    }
    timeline_line(format_args!("hover tree dump {n} ({why}) ui {ui:#x}"));
}

// ---------------------------------------------------------------------------
// Menu scroll wheel (21j read the notches; 21k): the notches are handed to the
// frame job (hover_wheel), which moves the hovered list's selection.
// ---------------------------------------------------------------------------

/// The wheel's virtual keys (21m), plus 22al native map short-click (0x0c).
const WHEEL_UP_VK: u32 = 0x0a;
const WHEEL_DOWN_VK: u32 = 0x0b;
const MAP_CLICK_VK: u32 = 0x0c;
static WHEEL_UP_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static WHEEL_DOWN_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static WHEEL_PENDING: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// Frames left in the current pulse: > 2 held, 1..=2 released (gap), 0 idle.
static WHEEL_PULSE: AtomicU32 = AtomicU32::new(0);
static MAP_CLICK_HELD: AtomicBool = AtomicBool::new(false);
static MAP_CLICK_T: AtomicU64 = AtomicU64::new(0);

/// A key as the action-button feed reads it: the wheel's virtual keys from the pulse, the
/// rest from the keyboard. In menus (not gameplay, not world map), LMB only registers when
/// hovering a selectable menu item (22ak).
fn vk_down(vk: u32) -> bool {
    match vk {
        WHEEL_UP_VK => WHEEL_UP_HELD.load(Ordering::Relaxed),
        WHEEL_DOWN_VK => WHEEL_DOWN_HELD.load(Ordering::Relaxed),
        MAP_CLICK_VK => MAP_CLICK_HELD.load(Ordering::Relaxed),
        0x01 if menu_hover_enabled()
            && our_window_in_front()
            && !crate::native::mouse_captured()
            && !crate::mouselook::map_active()
            && HOVER_MENU_ACTIVE.load(Ordering::Relaxed)
            && !HOVER_ON_ITEM.load(Ordering::Relaxed) =>
        {
            false
        }
        // SAFETY: a plain query.
        _ => (unsafe { GetAsyncKeyState(vk as i32) }) < 0,
    }
}

/// Each frame (input update): wheel notches in a menu become pulses of the WheelUp /
/// WheelDown virtual keys, and World Map short LMB clicks pulse `MAP_CLICK_VK` (0x0c).
fn feed_menu_scroll() {
    let notches = crate::native::menu_scroll_notches();
    // 22n: in play too (the wheel's virtual keys drive whatever is bound to them there).
    let front = our_window_in_front();
    let captured = front && crate::native::mouse_captured();
    let menu = front && !captured;
    if !front {
        WHEEL_PENDING.store(0, Ordering::Relaxed);
        WHEEL_PULSE.store(0, Ordering::Relaxed);
        WHEEL_UP_HELD.store(false, Ordering::Relaxed);
        WHEEL_DOWN_HELD.store(false, Ordering::Relaxed);
        MAP_CLICK_HELD.store(false, Ordering::Relaxed);
        return;
    }
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    let now = EPOCH.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
    // 22al: pump native World Map short LMB click -> INPUT_MAP_MENU_ACCEPT (0x0c, 100ms hold).
    if crate::native::take_native_click() {
        MAP_CLICK_HELD.store(true, Ordering::Relaxed);
        MAP_CLICK_T.store(now, Ordering::Relaxed);
    }
    if MAP_CLICK_HELD.load(Ordering::Relaxed) && now.saturating_sub(MAP_CLICK_T.load(Ordering::Relaxed)) >= 100 {
        MAP_CLICK_HELD.store(false, Ordering::Relaxed);
    }
    // 22ad: on-foot mouse wheel weapon cycling via native equip API (0x5332f0) when not in a menu,
    // not holding Tab (weapon wheel), not aiming (RMB), and not zoomed (binoculars/scope).
    if notches != 0 && captured {
        // SAFETY: plain key queries.
        let tab = unsafe { GetAsyncKeyState(0x09) } < 0;
        let rmb = unsafe { GetAsyncKeyState(0x02) } < 0;
        let zoomed = crate::native::look_zoom() < 0.95;
        if !tab && !rmb && !zoomed && weapon_slots::cycle(notches) {
            return;
        }
    }
    let pending = (WHEEL_PENDING.load(Ordering::Relaxed) + notches).clamp(-10, 10);
    WHEEL_PENDING.store(pending, Ordering::Relaxed);
    // 22o: time-based pulse (state 1 = held, 2 = gap, 0 = idle): each notch is a key held
    // WHEEL_HOLD_MS, then released for WHEEL_GAP_MS. 22n / 21m held it 2 input updates - too
    // short for the game's control update to see (nothing ever reacted to it).
    const WHEEL_HOLD_MS: u64 = 100;
    const WHEEL_GAP_MS: u64 = 60;
    static WHEEL_T: AtomicU64 = AtomicU64::new(0);
    let pulse = WHEEL_PULSE.load(Ordering::Relaxed);
    let since = now.saturating_sub(WHEEL_T.load(Ordering::Relaxed));
    if pulse == 1 {
        if since >= WHEEL_HOLD_MS {
            WHEEL_UP_HELD.store(false, Ordering::Relaxed);
            WHEEL_DOWN_HELD.store(false, Ordering::Relaxed);
            WHEEL_PULSE.store(2, Ordering::Relaxed);
            WHEEL_T.store(now, Ordering::Relaxed);
        }
        return;
    }
    if pulse == 2 {
        if since < WHEEL_GAP_MS {
            return;
        }
        WHEEL_PULSE.store(0, Ordering::Relaxed);
    }
    if pending == 0 {
        return;
    }
    let up = pending > 0;
    WHEEL_PENDING.store(pending - pending.signum(), Ordering::Relaxed);
    if up {
        WHEEL_UP_HELD.store(true, Ordering::Relaxed);
    } else {
        WHEEL_DOWN_HELD.store(true, Ordering::Relaxed);
    }
    WHEEL_PULSE.store(1, Ordering::Relaxed);
    WHEEL_T.store(now, Ordering::Relaxed);
    // Hover keeps out until the cursor really moves (the list scrolls under it).
    if menu {
        *WHEEL_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(cursor_in_client().unwrap_or((-1.0, -1.0)));
    }
    static LOGS: AtomicU32 = AtomicU32::new(0);
    if LOGS.fetch_add(1, Ordering::Relaxed) < 20 {
        tracing::info!(up, queued = pending, menu, "native input: wheel: notch -> {}", if up { "WheelUp" } else { "WheelDown" });
    }
    timeline_line(format_args!("wheel ({}): {}", if menu { "menu" } else { "play" }, if up { "WheelUp" } else { "WheelDown" }));
}

// ---------------------------------------------------------------------------
// Native camera experiment (build 22, options.ini native_camera = on,
// LARP_NATIVE_CAMERA=1): the GIMZZY look hook only observes; the mouse counts per
// frame x LARP_NATIVE_LOOK_SCALE go to 0x2004 / 0x2005, which the game's right-stick
// entries (and so LOOK_LR / LOOK_UD) read. While F8 records: every frame one
// cross-reference line (counts, values fed, the look controls' result entries, the
// camera look block's processed heading / pitch), and the timeline thread logs the
// raw mouse counts / wheel every 1 ms.
// ---------------------------------------------------------------------------

fn native_look_scale() -> f32 {
    static S: OnceLock<f32> = OnceLock::new();
    *S.get_or_init(|| {
        std::env::var("LARP_NATIVE_LOOK_SCALE").ok().and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0015)
    })
}

fn native_aim_scale() -> f32 {
    static S: OnceLock<f32> = OnceLock::new();
    *S.get_or_init(|| {
        std::env::var("LARP_NATIVE_AIM_SCALE").ok().and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite() && *v > 0.05 && *v <= 2.0).unwrap_or(0.45)
    })
}

/// The vertical feed's extra factor (1 with the game's acceleration off; ~3 was needed only
/// while the acceleration curve shaped the input, build 22b).
fn native_look_y_factor() -> f32 {
    static F: OnceLock<f32> = OnceLock::new();
    *F.get_or_init(|| {
        std::env::var("LARP_NATIVE_LOOK_Y_FACTOR").ok().and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0)
    })
}

fn native_look_invert_y() -> bool {
    static I: OnceLock<bool> = OnceLock::new();
    *I.get_or_init(|| std::env::var_os("LARP_NATIVE_LOOK_INVERT_Y").is_some_and(|v| v == "1"))
}

/// A control's index by name hash (found once, kept).
fn control_index(hash: u32, slot: &AtomicU32) -> Option<usize> {
    let cached = slot.load(Ordering::Relaxed);
    if cached != 0 {
        return Some(cached as usize - 1);
    }
    let base = BASE.load(Ordering::Relaxed) as u64;
    let h = copy(base + CONTROLS_COUNT as u64, 12)?;
    let (count, cptr) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
    let c = (count > 0 && count < 100_000).then(|| copy(cptr, count * CONTROL_SIZE)).flatten()?;
    let i = (0..count).find(|&i| rd_u32(&c[i * CONTROL_SIZE..(i + 1) * CONTROL_SIZE], 0x128) == hash)?;
    slot.store(i as u32 + 1, Ordering::Relaxed);
    Some(i)
}

/// A control's result list (+0xd4 count, +0xd8 entries, 8 bytes each), first two entries:
/// hex and the first four bytes as a float.
fn control_results(hash: u32, slot: &AtomicU32) -> String {
    let base = BASE.load(Ordering::Relaxed) as u64;
    let Some(i) = control_index(hash, slot) else { return "?".into() };
    let Some(h) = copy(base + CONTROLS_COUNT as u64, 12) else { return "?".into() };
    let cptr = rd_u64(&h, 4);
    let Some(obj) = copy(cptr + (i * CONTROL_SIZE) as u64, CONTROL_SIZE) else { return "?".into() };
    let (rn, rp) = (rd_u32(&obj, 0xd4) as usize, rd_u64(&obj, 0xd8));
    let shown = rn.min(2);
    let entries = (shown > 0).then(|| copy(rp, shown * 8)).flatten();
    let txt = entries.map_or(String::new(), |e| {
        (0..shown).map(|k| format!("{}({:.4})", e[k * 8..k * 8 + 8].iter().map(|b| format!("{b:02x}")).collect::<String>(), f32::from_le_bytes([e[k * 8], e[k * 8 + 1], e[k * 8 + 2], e[k * 8 + 3]]))).collect::<Vec<_>>().join(" ")
    });
    format!("ctl {i:#x} flags158 {:#x} results[{rn}] {txt}", rd_u32(&obj, 0x158))
}

/// Each frame of the native camera (while F8 records): the cross-reference line.
fn native_camera_xref(dx: i32, dy: i32, fed: [f32; 2]) {
    static FIRST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !FIRST.swap(true, Ordering::Relaxed) {
        tracing::info!(scale = native_look_scale(), y_factor = native_look_y_factor(), invert_y = native_look_invert_y(), "native input: NATIVE CAMERA on (mouse -> 0x2004 / 0x2005 -> LOOK_LR / LOOK_UD; the GIMZZY look hook only observes)");
    }
    if !PRESS_LOG.load(Ordering::Relaxed) {
        return;
    }
    static LR: AtomicU32 = AtomicU32::new(0);
    static UD: AtomicU32 = AtomicU32::new(0);
    static LAST_CALLS: AtomicU32 = AtomicU32::new(0);
    let (h, p, calls) = crate::native::look_out();
    let new_calls = calls.wrapping_sub(LAST_CALLS.swap(calls, Ordering::Relaxed));
    timeline_line(format_args!(
        "look frame: mouse {dx} {dy} -> fed {:.4} {:.4} | LOOK_LR {} | LOOK_UD {} | look block out heading {h:.5} pitch {p:.5} (look calls +{new_calls})",
        fed[0],
        fed[1],
        control_results(joaat("INPUT_LOOK_LR"), &LR),
        control_results(joaat("INPUT_LOOK_UD"), &UD),
    ));
}

// ---------------------------------------------------------------------------
// Camera dump (build 22c; F7 in play): the live look block the look function
// (0xe4e3d0) last filled, and its signal-graph nodes - to find the look
// threshold and smoothing parameters. Read only (safe copies), no game calls.
// ---------------------------------------------------------------------------

const LOOK_NODE_OFFSETS: [u64; 12] = [0xa0, 0x140, 0x1c0, 0x240, 0x2c0, 0x340, 0x3d0, 0x450, 0x4d0, 0x550, 0x5f0, 0x670];
static CAMERA_DUMPS: AtomicU32 = AtomicU32::new(0);

fn cd_rows(out: &mut Vec<String>, at: u64, len: usize, pad: &str) {
    let Some(b) = copy(at, len) else {
        out.push(format!("{pad}(not readable)"));
        return;
    };
    for (row, c) in b.chunks(16).enumerate() {
        let hex = c.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ");
        let floats = c.chunks(4).filter(|f| f.len() == 4).map(|f| {
            let v = f32::from_le_bytes([f[0], f[1], f[2], f[3]]);
            if v.is_finite() && (v == 0.0 || (v.abs() > 1e-6 && v.abs() < 1e7)) { format!("{v:>12.5}") } else { "           -".into() }
        }).collect::<Vec<_>>().join(" ");
        out.push(format!("{pad}+{:03x}: {hex:<47}  {floats}", row * 16));
    }
}

fn cd_object(out: &mut Vec<String>, base: u64, obj: u64, len: usize, pad: &str) {
    if !hptr(obj) {
        out.push(format!("{pad}{obj:#x} (not a pointer)"));
        return;
    }
    let vt = h64(obj);
    let in_image = vt >= base && vt < base + 0x0c00_0000;
    let slots = if in_image {
        format!(" slots +8 {} +0x20 {} +0x28 {} +0x30 {}", hd_rel(base, h64(vt + 8)), hd_rel(base, h64(vt + 0x20)), hd_rel(base, h64(vt + 0x28)), hd_rel(base, h64(vt + 0x30)))
    } else {
        String::new()
    };
    out.push(format!("{pad}object {obj:#x} vtable {}{slots}", hd_rel(base, vt)));
    cd_rows(out, obj, len, &format!("{pad}  "));
}

fn camera_dump() {
    let base = BASE.load(Ordering::Relaxed) as u64;
    let block = crate::native::look_block();
    if base == 0 || !hptr(block) {
        tracing::info!("native input: camera dump: no look block yet");
        return;
    }
    let mut out = Vec::new();
    let (h, p, calls) = crate::native::look_out();
    out.push(format!("camera dump  UTC {}  look block {block:#x}  last out heading {h:.5} pitch {p:.5}  look calls {calls}", utc_ms()));
    out.push(format!("native camera {}  scale {}  y factor {}", crate::native::native_camera(), native_look_scale(), native_look_y_factor()));
    out.push("== LOOK BLOCK (0x700 bytes)".into());
    cd_rows(&mut out, block, 0x700, "  ");
    for off in LOOK_NODE_OFFSETS {
        let node = block + off;
        let count = h32(node + 0xc);
        let inputs = h64(node + 0x10);
        let core = h64(node + 0x38);
        out.push(format!("== NODE block+{off:#x} ({node:#x}) vtable {} inputs {count} at {inputs:#x} core {core:#x} flags40 {:#x}", hd_rel(base, h64(node)), h8(node + 0x40)));
        cd_rows(&mut out, node, 0x48, "    ");
        if hptr(core) {
            out.push("    core:".into());
            cd_object(&mut out, base, core, 0x80, "      ");
        }
        if count > 0 && count <= 8 && hptr(inputs) {
            for i in 0..count as u64 {
                let inp = h64(inputs + i * 8);
                out.push(format!("    input {i}:"));
                cd_object(&mut out, base, inp, 0x60, "      ");
                let inner = if hptr(inp) { h64(inp + 0x38) } else { 0 };
                if hptr(inner) && inner != core {
                    out.push("      its core:".into());
                    cd_object(&mut out, base, inner, 0x60, "        ");
                }
            }
        }
    }
    let dir = probe_log_dir();
    let n = CAMERA_DUMPS.fetch_add(1, Ordering::Relaxed) + 1;
    let path = dir.join(format!("camera-dump-{n}.txt"));
    match std::fs::write(&path, out.join("\n")) {
        Ok(()) => tracing::info!(path = %path.display(), lines = out.len(), "native input: camera dump written"),
        Err(e) => tracing::warn!(error = %e, "native input: camera dump not written"),
    }
    timeline_mark(&format!("camera dump {n}"));
}

// ---------------------------------------------------------------------------
// 22ad NATIVE WEAPON SLOTS (keys 1-9 + on-foot wheel cycle) via 0x5332f0:
//   - Auto-populates keys 2..9 from comp 0x26 (player inventory SwissTable,
//     verified via 0x54164a0) filtered by the game's native equip-slot check
//     (0x1138570 -> 0x11385c0 -> 0x11385d0, mask 0x60f).
//   - Also hooks 0x5332f0(comp19 + 0x10, guid_ptr, slot, opts_ptr) to learn
//     newly picked weapons dynamically and keep active index in sync.
//   - Key 1 = Unarmed (WEAPON_UNARMED 0xa2719263).
//   - Keys 2..9 & mouse wheel on foot = native equip via 0x5332f0.
// ---------------------------------------------------------------------------
mod weapon_slots {
    use super::*;
    use std::sync::Mutex;

    const EQUIP_API: usize = 0x53_32f0;
    const EQUIP_API_ENTRY: [u8; 7] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53]; // push r15, r14, rsi, rdi, rbx
    const WEAPON_UNARMED: u32 = 0xa271_9263;

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct WeaponItem {
        guid_lo: u64,
        guid_hi: u64,
        hash: u32,
        slot: u32,
        /// Pie-menu category key (`2..=9`):
        ///   2 = Melee (!firearm && primary_slot != 0)
        ///   3 = Sidearm/Pistol (firearm && primary_slot == 2)
        ///   4 = Equipment/Gadgets (!firearm && primary_slot == 0, e.g. Binoculars + Flashlight)
        ///   5..=9 = Longarms / Throwables / Extra categories
        cat_key: u8,
        primary_slot: u32,
        is_firearm: bool,
        weapon_hash: u32,
        ammo_hash: u32,
    }

    impl WeaponItem {
        const fn unarmed() -> Self {
            Self {
                guid_lo: 0,
                guid_hi: 0,
                hash: WEAPON_UNARMED,
                slot: 0,
                cat_key: 1,
                primary_slot: 0,
                is_firearm: false,
                weapon_hash: WEAPON_UNARMED,
                ammo_hash: 0,
            }
        }
    }

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    static IN_OUR_CALL: AtomicBool = AtomicBool::new(false);
    /// 8 category buckets for keys `2..=9` (index `0` = key 2, ..., index `7` = key 9).
    /// Pressing a key with multiple items in its bucket cycles through them (GTA V PC style).
    static BUCKETS: Mutex<[Vec<WeaponItem>; 8]> = Mutex::new([
        Vec::new(), Vec::new(), Vec::new(), Vec::new(),
        Vec::new(), Vec::new(), Vec::new(), Vec::new(),
    ]);
    static BUCKET_CURSOR: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
    static ACTIVE_KEY: AtomicUsize = AtomicUsize::new(1); // 1 = Unarmed, 2..=9 = bucket key
    static KEY_HELD: [AtomicBool; 9] = [const { AtomicBool::new(false) }; 9];
    static SYNC_TICKS: AtomicU32 = AtomicU32::new(0);

    pub fn install(base: usize) {
        // SAFETY: checking 7-byte prologue of 0x5332f0 in known build 1.0.2.1.
        match unsafe { larp_loader::callhook::hook_entry(base + EQUIP_API, &EQUIP_API_ENTRY, equip_api_hook) } {
            Ok(()) => {
                INSTALLED.store(true, Ordering::Release);
                tracing::info!("native input: weapon slots (1-9 category cycling + wheel) ready via 0x5332f0");
            }
            Err(e) => tracing::warn!(error = %e, "native input: 0x5332f0 hook failed; weapon slots 1-9 off"),
        }
    }

    struct HandWeaponMeta {
        def: u64,
        def40: u64,
        holster_slot: u32,
        is_firearm: bool,
        weapon_hash: u32,
        ammo_hash: u32,
        all_slots: [u32; 6],
        all_slots_len: usize,
    }

    /// Checks whether a SwissTable inventory item (`item_ptr`) can be equipped in the active
    /// right hand (`slot == 0`) via `0xc59a70 (+0x78) -> 0x1138570 -> 0x11385c0 -> 0x11385d0`,
    /// and reads its `CWeaponInfo` (`*(def + 0x10)`) metadata verified from `0x2ec1e50` /
    /// `0x2ec2430` / `0x2ee4600`:
    ///   - `info + 0x20`  : weapon hash
    ///   - `info + 0x364` : bit 1 (`0x02`) = firearm / uses ammo
    ///   - `info + 0x110` : ammo-type pointer array (u16 count at `+0x118`) -> `[0]+0x28 -> +0x20`
    fn item_hand_weapon_meta(item_ptr: u64) -> Option<HandWeaponMeta> {
        if !hptr(item_ptr) {
            return None;
        }
        let eq = h64(item_ptr + 0x78);
        if !hptr(eq) {
            return None;
        }
        let def = h64(eq + 0x28);
        let mut cfg = h64(eq + 0x30);
        if cfg == 0 {
            if !hptr(def) {
                return None;
            }
            cfg = h64(def + 0x100);
        }
        if !hptr(cfg) {
            return None;
        }
        let mut has_hand_slot = false;
        let mut holster_slot = 0u32;
        let mut all_slots = [0u32; 6];
        let mut all_slots_len = 0usize;
        for table_idx in 0u64..3 {
            let holder = h64(cfg + 0x28 + table_idx * 8);
            if !hptr(holder) {
                continue;
            }
            let list = h64(holder + 0x10);
            if !hptr(list) {
                continue;
            }
            let count = h32(list + 0x14).min(16);
            let arr = h64(list + 0x18);
            if count == 0 || !hptr(arr) {
                continue;
            }
            for k in 0..count as u64 {
                let s = h32(arr + k * 4);
                if s == 0 {
                    has_hand_slot = true;
                } else if holster_slot == 0 {
                    holster_slot = s;
                }
                if all_slots_len < all_slots.len() && !all_slots[..all_slots_len].contains(&s) {
                    all_slots[all_slots_len] = s;
                    all_slots_len += 1;
                }
            }
        }
        if !has_hand_slot {
            return None;
        }
        let mut is_firearm = false;
        let mut weapon_hash = 0u32;
        let mut ammo_hash = 0u32;
        let mut def40 = 0u64;
        if hptr(def) {
            def40 = h64(def + 0x40);
            let info = h64(def + 0x10);
            if hptr(info) {
                weapon_hash = h32(info + 0x20);
                is_firearm = (h8(info + 0x364) & 2) != 0;
                if h16(info + 0x118) != 0 {
                    let ammo_arr = h64(info + 0x110);
                    if hptr(ammo_arr) {
                        let first = h64(ammo_arr);
                        if hptr(first) {
                            let sub = h64(first + 0x28);
                            if hptr(sub) {
                                ammo_hash = h32(sub + 0x20);
                            }
                        }
                    }
                }
            }
        }
        Some(HandWeaponMeta {
            def: if hptr(def) { def } else { eq },
            def40,
            holster_slot,
            is_firearm,
            weapon_hash,
            ammo_hash,
            all_slots,
            all_slots_len,
        })
    }

    /// Maps an item's native metadata to a fixed GTA-style pie-menu category key (`2..=9`):
    ///   2 = Melee (one-handed non-holstered weapon: Knife `0x7155cd2c`, etc.)
    ///   3 = Sidearm (has holster slot 2 or 3: Handgun `0x32e2eb0a`, Revolvers, etc.)
    ///   4 = Equipment / Gadgets (Binoculars `0x316c3f7e`, Flashlight `0x44e775a3`,
    ///       Fishing Rod `0x6260cdb7`, or hand-only `[0]` non-firearms — skipped by mouse wheel!)
    ///   5 = Longarms (has back/sling slot >= 4: Rifles, Shotguns, SMGs, Snipers)
    fn classify_cat_key(meta: &HandWeaponMeta) -> u8 {
        const EQUIP_BINOCULARS: u32 = 0x316c_3f7e;
        const EQUIP_FLASHLIGHT: u32 = 0x44e7_75a3;
        const EQUIP_FISHING_ROD: u32 = 0x6260_cdb7;
        let slots = &meta.all_slots[..meta.all_slots_len];
        if matches!(meta.weapon_hash, EQUIP_BINOCULARS | EQUIP_FLASHLIGHT | EQUIP_FISHING_ROD) {
            return 4;
        }
        if slots.iter().any(|&s| s >= 4) {
            return 5; // Longarms (back/sling)
        }
        if slots.iter().any(|&s| s == 2 || s == 3) {
            return 3; // Sidearm (holster)
        }
        if slots == [0] && !meta.is_firearm && meta.ammo_hash == 0 {
            return 4; // Two-handed non-firearm gadget (e.g. Fishing Rod)
        }
        if meta.is_firearm || meta.ammo_hash != 0 {
            return 6; // Hand-only firearm / throwable with ammo
        }
        2 // Melee (one-handed non-holstered weapon like Knife)
    }

    /// Walks player inventory `comp 0x26` SwissTable (`0x54164a0` layout) and returns
    /// `(WeaponItem, item_ptr, HandWeaponMeta)` for each unique handheld weapon/gadget.
    fn scan_inventory_weapons(base: u64) -> Vec<(WeaponItem, u64, HandWeaponMeta)> {
        let Some(comp26) = ecs_component(base, 0x26) else { return Vec::new() };
        let inv = h64(comp26 + 0x18);
        if !hptr(inv) {
            return Vec::new();
        }
        let tab = h64(inv + 0x10);
        if !hptr(tab) {
            return Vec::new();
        }
        let Some(hdr) = copy(tab + 0x60, 16) else { return Vec::new() };
        let groups = rd_u32(&hdr, 0) as usize;
        let table_ptr = rd_u64(&hdr, 8);
        if groups == 0 || groups > 1024 || !groups.is_power_of_two() || !hptr(table_ptr) {
            return Vec::new();
        }
        const GROUP_STRIDE: usize = 0x190;
        let Some(raw) = copy(table_ptr, groups * GROUP_STRIDE) else { return Vec::new() };
        let mut out: Vec<(WeaponItem, u64, HandWeaponMeta)> = Vec::new();
        let mut seen_defs: Vec<u64> = Vec::new();
        for g in 0..groups {
            let goff = g * GROUP_STRIDE;
            for i in 0..16usize {
                if (raw[goff + i] & 0x80) != 0 {
                    continue;
                }
                let eoff = goff + 0x10 + i * 0x18;
                let guid_lo = rd_u64(&raw, eoff);
                let guid_hi = rd_u64(&raw, eoff + 8);
                let item_ptr = rd_u64(&raw, eoff + 16);
                if (guid_lo == 0 && guid_hi == 0) || !hptr(item_ptr) {
                    continue;
                }
                if let Some(meta) = item_hand_weapon_meta(item_ptr) {
                    if !seen_defs.contains(&meta.def)
                        && !out.iter().any(|(e, _, _)| e.guid_lo == guid_lo && e.guid_hi == guid_hi)
                    {
                        seen_defs.push(meta.def);
                        let cat_key = classify_cat_key(&meta);
                        out.push((
                            WeaponItem {
                                guid_lo,
                                guid_hi,
                                hash: 0,
                                slot: 0,
                                cat_key,
                                primary_slot: meta.holster_slot,
                                is_firearm: meta.is_firearm || meta.ammo_hash != 0,
                                weapon_hash: meta.weapon_hash,
                                ammo_hash: meta.ammo_hash,
                            },
                            item_ptr,
                            meta,
                        ));
                    }
                }
            }
        }
        out
    }

    fn sync_from_inventory(base: u64) {
        let mut found = scan_inventory_weapons(base);
        if found.is_empty() {
            return;
        }
        // 22ak safety: if every single item classified as key 4 (Equipment), promote items with a
        // distinct def+0x40 (firearm archetype) to key 3, and if still no non-4 items exist, spread
        // them across keys 2..=9 so 1-9 and mouse wheel never break.
        let any_weapon = found.iter().any(|(w, _, _)| w.cat_key != 4);
        if !any_weapon && found.len() > 1 {
            // Find the most common def40 (shared by gadgets/non-firearms).
            let mut promoted = false;
            for idx in 0..found.len() {
                let d40 = found[idx].2.def40;
                let peers = found.iter().filter(|(_, _, m)| m.def40 == d40).count();
                if peers == 1 && d40 != 0 {
                    found[idx].0.cat_key = 3;
                    promoted = true;
                }
            }
            if !promoted {
                for (idx, (w, _, _)) in found.iter_mut().enumerate() {
                    w.cat_key = ((idx % 8) + 2) as u8;
                }
            }
        }
        let mut fresh: [Vec<WeaponItem>; 8] = [
            Vec::new(), Vec::new(), Vec::new(), Vec::new(),
            Vec::new(), Vec::new(), Vec::new(), Vec::new(),
        ];
        for (w, _, _) in &found {
            let bi = (w.cat_key.clamp(2, 9) - 2) as usize;
            fresh[bi].push(*w);
        }
        // Stable deterministic ordering within each bucket by weapon_hash then guid_hi.
        for b in &mut fresh {
            b.sort_by_key(|w| (w.weapon_hash, w.guid_hi));
        }
        let mut buckets = BUCKETS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *buckets != fresh {
            let summary: String = fresh
                .iter()
                .enumerate()
                .filter(|(_, b)| !b.is_empty())
                .map(|(i, b)| format!("key{}={}", i + 2, b.len()))
                .collect::<Vec<_>>()
                .join(" ");
            *buckets = fresh;
            tracing::info!(buckets = %summary, "native input: weapon_slots synced category buckets from comp 0x26");
            for (idx, (w, _, m)) in found.iter().enumerate() {
                tracing::info!(
                    idx,
                    key = w.cat_key,
                    holster_slot = m.holster_slot,
                    slots = ?&m.all_slots[..m.all_slots_len],
                    firearm = m.is_firearm,
                    whash = format_args!("{:#010x}", m.weapon_hash),
                    ammo = format_args!("{:#010x}", m.ammo_hash),
                    def40 = format_args!("{:#x}", m.def40),
                    guid_hi = format_args!("{:#018x}", w.guid_hi),
                    "native input: weapon_slots item"
                );
            }
        }
    }

    unsafe extern "C" fn equip_api_hook(regs: *mut larp_loader::callhook::Regs) {
        if IN_OUR_CALL.load(Ordering::Relaxed) {
            return;
        }
        // SAFETY: `callhook` saved registers at entry of 0x5332f0(mgr, guid_ptr, slot, opts_ptr).
        let r = unsafe { &*regs };
        let mgr = r.rcx;
        let base = BASE.load(Ordering::Relaxed) as u64;
        if base == 0 {
            return;
        }
        // Ignore NPC peds: only track the local player's CPedEquippedWeapons (comp 0x19 + 0x10).
        let Some(comp19) = ecs_component(base, 0x19) else { return };
        if mgr != comp19 + 0x10 {
            return;
        }
        let guid_ptr = r.rdx;
        let slot = r.r8 as u32;
        let opts_ptr = r.r9;
        let Some(gb) = copy(guid_ptr, 16) else { return };
        let guid_lo = rd_u64(&gb, 0);
        let guid_hi = rd_u64(&gb, 8);
        let hash = copy(opts_ptr + 0x20, 4).map(|b| rd_u32(&b, 0)).unwrap_or(0);
        tracing::info!(
            mgr = format_args!("{mgr:#x}"),
            guid_lo = format_args!("{guid_lo:#018x}"),
            guid_hi = format_args!("{guid_hi:#018x}"),
            slot,
            hash = format_args!("{hash:#x}"),
            "native input: weapon_slots saw player 0x5332f0 equip"
        );
        if hash == WEAPON_UNARMED && guid_lo == 0 && guid_hi == 0 {
            ACTIVE_KEY.store(1, Ordering::Relaxed);
            return;
        }
        if slot == 0 && (guid_lo != 0 || guid_hi != 0) {
            let buckets = BUCKETS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for (bi, b) in buckets.iter().enumerate() {
                if let Some(pos) = b.iter().position(|w| w.guid_lo == guid_lo && w.guid_hi == guid_hi) {
                    ACTIVE_KEY.store(bi + 2, Ordering::Relaxed);
                    BUCKET_CURSOR[bi].store(pos, Ordering::Relaxed);
                    break;
                }
            }
        }
    }

    fn call_equip(base: usize, item: WeaponItem) {
        let Some(comp19) = ecs_component(base as u64, 0x19) else {
            tracing::warn!("native input: weapon_slots: no CPedEquippedWeapons (comp 0x19)");
            return;
        };
        let mgr = comp19 + 0x10;
        let guid: [u64; 2] = [item.guid_lo, item.guid_hi];
        // Exact 48-byte options struct from 0x4aa2f10 (line 476-484):
        //   +0x00..+0x08 = 0x300000002 (normal animated equip)
        //   +0x0d..+0x0f = 0x101
        //   +0x20..+0x24 = hash (0 for GUID equip, WEAPON_UNARMED for unarmed)
        let mut opts = [0u8; 48];
        opts[0..8].copy_from_slice(&0x0000_0003_0000_0002u64.to_le_bytes());
        opts[0x0d..0x0f].copy_from_slice(&0x0101u16.to_le_bytes());
        opts[0x20..0x24].copy_from_slice(&item.hash.to_le_bytes());
        // SAFETY: prologue of 0x5332f0 was verified at install; called on the game's input thread.
        let f: extern "win64" fn(u64, *const u64, u32, *const u8) -> u32 =
            unsafe { std::mem::transmute(base + EQUIP_API) };
        IN_OUR_CALL.store(true, Ordering::Release);
        let ret = f(mgr, guid.as_ptr(), 0, opts.as_ptr()); // always slot 0 = active right hand
        IN_OUR_CALL.store(false, Ordering::Release);
        tracing::info!(
            mgr = format_args!("{mgr:#x}"),
            key = item.cat_key,
            guid_lo = format_args!("{:#018x}", item.guid_lo),
            guid_hi = format_args!("{:#018x}", item.guid_hi),
            hash = format_args!("{:#x}", item.hash),
            weapon_hash = format_args!("{:#x}", item.weapon_hash),
            ret = format_args!("{ret:#x}"),
            "native input: weapon_slots called 0x5332f0"
        );
    }

    /// Cycles equipped weapon on foot using mouse wheel notches (+up / -down).
    /// Walks a flat ring of `[Unarmed, ...all items across buckets 2..=9]`.
    pub fn cycle(notches: i32) -> bool {
        if !INSTALLED.load(Ordering::Acquire) || notches == 0 {
            return false;
        }
        let base = BASE.load(Ordering::Relaxed);
        if base == 0 {
            return false;
        }
        {
            let empty = BUCKETS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().all(Vec::is_empty);
            if empty {
                sync_from_inventory(base as u64);
            }
        }
        let (total, target, next_key, next_cursor) = {
            let buckets = BUCKETS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut ring: Vec<(usize, usize, WeaponItem)> = Vec::new();
            ring.push((1, 0, WeaponItem::unarmed()));
            for (bi, b) in buckets.iter().enumerate() {
                let key = bi + 2;
                // 22aj/22ak: mouse wheel only cycles weapons (Unarmed, Melee, Sidearms, Longarms, etc.);
                // skip key 4 (Equipment / Gadgets like Binoculars & Flashlight — use key 4 or PIE menu).
                if key == 4 {
                    continue;
                }
                for (ci, &w) in b.iter().enumerate() {
                    ring.push((key, ci, w));
                }
            }
            // Fallback: if the player has no non-gadget weapons yet, include key 4 so wheel isn't dead.
            if ring.len() <= 1 {
                for (ci, &w) in buckets[2].iter().enumerate() {
                    ring.push((4, ci, w));
                }
            }
            if ring.len() <= 1 {
                return false;
            }
            let cur_key = ACTIVE_KEY.load(Ordering::Relaxed);
            let cur_sub = if cur_key >= 2 && cur_key <= 9 {
                BUCKET_CURSOR[cur_key - 2].load(Ordering::Relaxed)
            } else {
                0
            };
            let cur_pos = ring
                .iter()
                .position(|&(k, c, _)| k == cur_key && c == cur_sub)
                .unwrap_or(0);
            let step = if notches > 0 { 1isize } else { -1isize };
            let next_pos = (cur_pos as isize + step).rem_euclid(ring.len() as isize) as usize;
            let (nk, nc, item) = ring[next_pos];
            (ring.len(), item, nk, nc)
        };
        ACTIVE_KEY.store(next_key, Ordering::Relaxed);
        if next_key >= 2 && next_key <= 9 {
            BUCKET_CURSOR[next_key - 2].store(next_cursor, Ordering::Relaxed);
        }
        call_equip(base, target);
        tracing::info!(key = next_key, sub = next_cursor, total, notches, "native input: weapon_slots wheel cycle");
        true
    }

    pub fn tick() {
        if !INSTALLED.load(Ordering::Acquire) || !our_window_in_front() || !crate::native::mouse_captured() {
            for h in &KEY_HELD {
                h.store(false, Ordering::Relaxed);
            }
            return;
        }
        let base = BASE.load(Ordering::Relaxed);
        if base == 0 {
            return;
        }
        // Auto-populate weapon slots from comp 0x26 every ~2 seconds (120 input ticks).
        if SYNC_TICKS.fetch_add(1, Ordering::Relaxed) % 120 == 0 {
            sync_from_inventory(base as u64);
        }
        // Skip while Tab (weapon wheel) is held.
        // SAFETY: plain key query.
        if unsafe { GetAsyncKeyState(0x09) } < 0 {
            return;
        }
        for i in 0..9usize {
            let vk = 0x31 + i as i32; // '1'..='9'
            // SAFETY: plain key query.
            let down = unsafe { GetAsyncKeyState(vk) } < 0;
            if down && !KEY_HELD[i].swap(true, Ordering::Relaxed) {
                let key_num = i + 1;
                if key_num == 1 {
                    ACTIVE_KEY.store(1, Ordering::Relaxed);
                    call_equip(base, WeaponItem::unarmed());
                    continue;
                }
                let bi = key_num - 2;
                {
                    let empty = BUCKETS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().all(Vec::is_empty);
                    if empty {
                        sync_from_inventory(base as u64);
                    }
                }
                let picked = {
                    let buckets = BUCKETS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let b = &buckets[bi];
                    if b.is_empty() {
                        None
                    } else {
                        let was_active = ACTIVE_KEY.load(Ordering::Relaxed) == key_num;
                        let cur = BUCKET_CURSOR[bi].load(Ordering::Relaxed) % b.len();
                        let next = if was_active && b.len() > 1 { (cur + 1) % b.len() } else { cur };
                        BUCKET_CURSOR[bi].store(next, Ordering::Relaxed);
                        Some((b[next], next, b.len()))
                    }
                };
                if let Some((item, idx, len)) = picked {
                    ACTIVE_KEY.store(key_num, Ordering::Relaxed);
                    call_equip(base, item);
                    if len > 1 {
                        tracing::info!(key = key_num, item_idx = idx + 1, item_total = len, "native input: weapon_slots category cycle");
                    }
                } else {
                    tracing::info!(key = key_num, "native input: weapon_slots key {} unbound yet (no weapon in category)", key_num);
                }
            } else if !down {
                KEY_HELD[i].store(false, Ordering::Relaxed);
            }
        }
    }

    /// F7: read-only dump of comp 0x26 (player inventory) and comp 0x19 (CPedEquippedWeapons)
    /// plus every equippable item discovered by our SwissTable walker to logs\inventory-dump.txt.
    pub fn dump_inventory() {
        let base = BASE.load(Ordering::Relaxed) as u64;
        if base == 0 {
            return;
        }
        sync_from_inventory(base);
        let mut out = Vec::new();
        out.push(format!("INVENTORY & EQUIPPED WEAPONS DUMP  UTC {}", utc_ms()));
        let scanned = scan_inventory_weapons(base);
        out.push(format!("\n== SWISSTABLE EQUIPPABLE ITEMS ({} found) ==", scanned.len()));
        for (idx, (w, ptr, m)) in scanned.iter().enumerate() {
            let eq = h64(ptr + 0x78);
            let def = if hptr(eq) { h64(eq + 0x28) } else { 0 };
            let info = if hptr(def) { h64(def + 0x10) } else { 0 };
            out.push(format!(
                "  [{idx}] cat_key={} hslot={} slots={:?} firearm={} whash={:#010x} ammo={:#010x} def40={:#x} ptr={ptr:#x} eq={eq:#x} def={def:#x} info={info:#x} guid={:#018x}:{:#018x}",
                w.cat_key, m.holster_slot, &m.all_slots[..m.all_slots_len], w.is_firearm, w.weapon_hash, w.ammo_hash, m.def40, w.guid_lo, w.guid_hi
            ));
        }
        if let Some(comp19) = ecs_component(base, 0x19) {
            out.push(format!("\n== CPedEquippedWeapons (comp 0x19) at {comp19:#x} =="));
            cd_rows(&mut out, comp19, 0x1d0, "  ");
            if let Some(hdr) = copy(comp19 + 0x178, 16) {
                let cnt = rd_u32(&hdr, 4);
                let ptr = rd_u64(&hdr, 8);
                out.push(format!("  comp19 +0x17c count={cnt} +0x180 ptr={ptr:#x}"));
                if hptr(ptr) && cnt > 0 && cnt <= 64 {
                    cd_rows(&mut out, ptr, (cnt as usize * 0x28).min(0x400), "    ");
                }
            }
        }
        {
            let buckets = BUCKETS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            out.push("\n== CATEGORY WEAPON BUCKETS (key 1 = Unarmed; repeated press cycles items in bucket) ==".into());
            for (bi, b) in buckets.iter().enumerate() {
                if b.is_empty() {
                    continue;
                }
                out.push(format!("  key {} ({} item(s)):", bi + 2, b.len()));
                for (ci, w) in b.iter().enumerate() {
                    out.push(format!(
                        "    [{ci}] whash={:#010x} firearm={} pslot={} ammo={:#010x} guid={:#018x}:{:#018x}",
                        w.weapon_hash, w.is_firearm, w.primary_slot, w.ammo_hash, w.guid_lo, w.guid_hi
                    ));
                }
            }
        }
        let path = probe_log_dir().join("inventory-dump.txt");
        match std::fs::write(&path, out.join("\n")) {
            Ok(()) => tracing::info!(path = %path.display(), lines = out.len(), "native input: inventory dump written"),
            Err(e) => tracing::warn!(error = %e, "native input: inventory dump not written"),
        }
    }
}

//! Host pads through SDL3's gamepad API: XInput's pads, and those XInput
//! does not see, the DualShock 4 and the DualSense over USB and Bluetooth.
//! `SDL3.dll` is loaded at run time from the folder `LARP_SDL_PATH` names,
//! else from beside the executable; without it, or when SDL's gamepads do
//! not start, the pads come from XInput (`super::host`). The keyboard is
//! read as with XInput (`host::keys`).
//!
//! One thread owns SDL. It starts it, then every [`TICK`] updates the pads,
//! opens those that came and closes those that went, writes each slot's
//! state into a snapshot, and applies the motor speeds the title asked for.
//! [`Sdl::pad`] reads the snapshot and never calls SDL. Pads take the lowest
//! free slot in the order SDL lists them (the order they connected); a slot
//! is free again when its pad goes. A pad beyond the slots gets one when
//! one is free.
//!
//! SDL has no packet number: the thread counts the changes of each pad's
//! state it sees, and that count stands in for XInput's in the counters and
//! the edge lines ([`super::Packets`]): it rises by more than one between
//! two polls when the pad changed more than once between them.
//!
//! SDL's video subsystem is not started, so SDL makes no window to show;
//! its joystick code makes message-only windows, which no enumeration of
//! windows lists.
//!
//! A DualSense here gets the title's adaptive-trigger effects and light bar
//! from `super::playstation` (`SDL_SendGamepadEffect`, `SDL_SetGamepadLED`),
//! an Xbox One or Series pad the title's trigger levels on its trigger motors
//! (`SDL_RumbleGamepadTriggers`); both are let go while the game is not in
//! front and when it ends ([`release`]). [`list`] is `larp pads`.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};

use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PADS, Packets, PadState, RIGHT,
    RIGHT_SHOULDER, RIGHT_STICK, Rumbler, Source, UP, VIEW, X, Y, host, lock,
};

/// The thread's period. XInput is read at each poll (`super::POLL`, 8 ms);
/// a snapshot is at most this much older than SDL's state when a poll
/// reads it.
const TICK: Duration = Duration::from_millis(1);
/// How long the hub's start waits for SDL to start before it gives up on it.
const START_WAIT: Duration = Duration::from_secs(10);
/// SDL runs a rumble for a duration; the title, as XInput, sets a speed
/// that holds until the next. A speed is sent for this long and sent again
/// after [`RUMBLE_RESEND`] (SDL then only moves its end), so it holds until
/// the title changes it, and ends by itself should this thread stop.
const RUMBLE_HOLD_MS: u32 = 2000;
const RUMBLE_RESEND: Duration = Duration::from_secs(1);
/// A trigger at least this far down (of 32767) counts as down in the edge
/// lines: half way, as XInput's 128 of 255.
const TRIGGER_DOWN: i16 = 16384;

const SDL_INIT_GAMEPAD: u32 = 0x2000;

/// `SDL_GamepadType`s with a word for the log and `larp pads` (the launcher reads these words).
const TYPES: [(c_int, &str); 8] = [
    (0, "unknown"),
    (1, "standard"),
    (2, "xbox360"),
    (3, "xboxone"),
    (4, "ps3"),
    (5, "ps4"),
    (6, "ps5"),
    (7, "switch"),
];
const TYPE_XBOXONE: c_int = 3;
const TYPE_PS4: c_int = 5;
const TYPE_PS5: c_int = 6;

fn type_word(kind: c_int) -> &'static str {
    TYPES
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("other", |(_, w)| w)
}

/// The title's trigger levels (`set_rumble`), as two u16 in one word, for the trigger motors.
static TRIGGER_LEVELS: AtomicU32 = AtomicU32::new(0);
/// The SDL thread runs, and it has let go of every pad since [`release`] asked.
static RUNNING: AtomicBool = AtomicBool::new(false);
static RELEASED: AtomicBool = AtomicBool::new(false);

/// The title's trigger levels, 0 to 1, for an Xbox One or Series pad's trigger motors.
pub(super) fn trigger_levels(left: f32, right: f32) {
    let speed = |level: f32| (level.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u32;
    TRIGGER_LEVELS.store(speed(left) << 16 | speed(right), Ordering::Relaxed);
}

/// Waits (up to 150 ms) for the SDL thread to release every pad's triggers and stop its motors,
/// once `super::playstation::release` has asked for it; at once without SDL.
pub(super) fn release() {
    let end = Instant::now() + Duration::from_millis(150);
    while RUNNING.load(Ordering::Acquire)
        && !RELEASED.load(Ordering::Acquire)
        && Instant::now() < end
    {
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// `SDL_GamepadButton` by position (south: Xbox A, PlayStation cross), and
/// our bit for it. Not given to the title: guide, paddles, misc. The touchpad's
/// press is View, as on the PlayStation version (it opens the map) and as the
/// DualSense's own reader has it (`playstation.rs`, "touchpad click"; owner 12-08).
const BUTTONS: [(c_int, u32); 15] = [
    (0, A), // south
    (1, B), // east
    (2, X), // west
    (3, Y), // north
    (4, VIEW),
    (6, MENU), // start
    (7, LEFT_STICK),
    (8, RIGHT_STICK),
    (9, LEFT_SHOULDER),
    (10, RIGHT_SHOULDER),
    (11, UP),
    (12, DOWN),
    (13, LEFT),
    (14, RIGHT),
    (20, VIEW), // touchpad press: the map
];
/// `SDL_GamepadAxis`: left x and y, right x and y, left and right trigger.
const AXES: usize = 6;

/// SDL's hints for a process that is not SDL's app, set before it starts
/// (`SDL_hints.h`).
const HINTS: [(&CStr, &CStr); 3] = [
    // SDL would set the system timer to 1 ms for the process: the title's
    // timing would then differ with SDL3.dll there or not.
    (c"SDL_TIMER_RESOLUTION", c"0"),
    // SDL would turn SIGINT and SIGTERM into a quit event nobody here reads
    // (documented for POSIX; set wherever).
    (c"SDL_NO_SIGNAL_HANDLERS", c"1"),
    // The pads are read whatever window has focus, as XInput reads them;
    // focus is the layer's to judge (the keyboard's).
    (c"SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", c"1"),
];

type Gamepad = *mut c_void;
type Export = unsafe extern "system" fn() -> isize;

/// The SDL functions used, with their signatures from SDL 3.4's headers.
macro_rules! api {
    ($($field:ident: $name:literal => $ty:ty,)*) => {
        struct Api {
            $($field: $ty,)*
        }

        impl Api {
            fn bind(find: impl Fn(&CStr) -> Result<Export, String>) -> Result<Api, String> {
                Ok(Api {
                    $($field: {
                        let f = find($name)?;
                        // SAFETY: SDL's export of that name, of that signature.
                        unsafe { std::mem::transmute::<Export, $ty>(f) }
                    },)*
                })
            }
        }
    };
}

api! {
    get_version: c"SDL_GetVersion" => unsafe extern "C" fn() -> c_int,
    set_main_ready: c"SDL_SetMainReady" => unsafe extern "C" fn(),
    set_hint: c"SDL_SetHint" => unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    init: c"SDL_Init" => unsafe extern "C" fn(u32) -> bool,
    quit: c"SDL_Quit" => unsafe extern "C" fn(),
    get_error: c"SDL_GetError" => unsafe extern "C" fn() -> *const c_char,
    free: c"SDL_free" => unsafe extern "C" fn(*mut c_void),
    set_joystick_events_enabled: c"SDL_SetJoystickEventsEnabled" => unsafe extern "C" fn(bool),
    set_gamepad_events_enabled: c"SDL_SetGamepadEventsEnabled" => unsafe extern "C" fn(bool),
    update_gamepads: c"SDL_UpdateGamepads" => unsafe extern "C" fn(),
    get_gamepads: c"SDL_GetGamepads" => unsafe extern "C" fn(*mut c_int) -> *mut u32,
    open_gamepad: c"SDL_OpenGamepad" => unsafe extern "C" fn(u32) -> Gamepad,
    close_gamepad: c"SDL_CloseGamepad" => unsafe extern "C" fn(Gamepad),
    gamepad_connected: c"SDL_GamepadConnected" => unsafe extern "C" fn(Gamepad) -> bool,
    get_gamepad_name: c"SDL_GetGamepadName" => unsafe extern "C" fn(Gamepad) -> *const c_char,
    get_gamepad_button: c"SDL_GetGamepadButton" => unsafe extern "C" fn(Gamepad, c_int) -> bool,
    get_gamepad_axis: c"SDL_GetGamepadAxis" => unsafe extern "C" fn(Gamepad, c_int) -> i16,
    rumble_gamepad: c"SDL_RumbleGamepad" => unsafe extern "C" fn(Gamepad, u16, u16, u32) -> bool,
    rumble_gamepad_triggers: c"SDL_RumbleGamepadTriggers" => unsafe extern "C" fn(Gamepad, u16, u16, u32) -> bool,
    get_gamepad_type: c"SDL_GetGamepadType" => unsafe extern "C" fn(Gamepad) -> c_int,
    get_gamepad_name_for_id: c"SDL_GetGamepadNameForID" => unsafe extern "C" fn(u32) -> *const c_char,
    get_gamepad_type_for_id: c"SDL_GetGamepadTypeForID" => unsafe extern "C" fn(u32) -> c_int,
    send_gamepad_effect: c"SDL_SendGamepadEffect" => unsafe extern "C" fn(Gamepad, *const c_void, c_int) -> bool,
    set_gamepad_led: c"SDL_SetGamepadLED" => unsafe extern "C" fn(Gamepad, u8, u8, u8) -> bool,
    get_gamepad_connection_state: c"SDL_GetGamepadConnectionState" => unsafe extern "C" fn(Gamepad) -> c_int,
}

impl Api {
    /// `SDL3.dll` from `LARP_SDL_PATH`'s folder or the executable's, and its
    /// path.
    fn load() -> Result<(Api, PathBuf), String> {
        let folder = match std::env::var_os("LARP_SDL_PATH").filter(|p| !p.is_empty()) {
            Some(folder) => PathBuf::from(folder),
            None => std::env::current_exe()
                .map_err(|e| format!("no SDL3.dll: the executable's folder is not known ({e})"))?
                .parent()
                .map(PathBuf::from)
                .unwrap_or_default(),
        };
        let path = folder.join("SDL3.dll");
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            return Err(format!(
                "SDL3.dll not loaded from {} ({}; LARP_SDL_PATH names its folder)",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }
        let api = Api::bind(|name| {
            // SAFETY: a loaded module and a terminated name.
            unsafe { GetProcAddress(module, name.as_ptr().cast()) }
                .ok_or_else(|| format!("{} has no {}", path.display(), name.to_string_lossy()))
        })?;
        Ok((api, path))
    }

    /// SDL's message for the last error on this thread.
    fn error(&self) -> String {
        // SAFETY: SDL's own string, valid until its next call on this thread.
        unsafe { text((self.get_error)()) }
    }

    /// The pads SDL lists now, in the order they connected; `None` when SDL
    /// fails to say.
    fn gamepads(&self) -> Option<Vec<u32>> {
        let mut count = 0;
        // SAFETY: room for the count.
        let list = unsafe { (self.get_gamepads)(&mut count) };
        if list.is_null() {
            return None;
        }
        // SAFETY: SDL's array of `count` ids, freed with SDL_free.
        let ids = unsafe { std::slice::from_raw_parts(list, count.max(0) as usize) }.to_vec();
        // SAFETY: as above.
        unsafe { (self.free)(list.cast()) };
        Some(ids)
    }
}

/// Whether SDL's pad of type `kind` named `name` is a DualSense or DualShock 4 (by its type, or by its name when
/// SDL reads it without its own Sony driver).
fn playstation_pad(kind: c_int, name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    kind == TYPE_PS4
        || kind == TYPE_PS5
        || ["dualsense", "dualshock", "ps4 controller", "ps5 controller", "wireless controller"]
            .iter()
            .any(|word| name.contains(word))
}

/// A C string of SDL's, or "" for none.
///
/// # Safety
/// `s` is null or a terminated string.
unsafe fn text(s: *const c_char) -> String {
    if s.is_null() {
        String::new()
    } else {
        // SAFETY: the caller's.
        unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
    }
}

/// A slot's pad as the poll reads it.
#[derive(Clone, Copy)]
struct Snapshot {
    state: PadState,
    /// What is down, in [`Packets`]' layout.
    down: u32,
    /// The changes of the slot's state the thread has seen.
    changes: u32,
    /// A DualSense or DualShock 4 (by SDL's type or name), for the button prompts (`lastused`).
    playstation: bool,
}

/// Between the thread and the source.
struct Shared {
    pads: Mutex<[Option<Snapshot>; PADS]>,
    /// The motor speeds the title asked for last per slot (low, high) that
    /// the thread has not sent yet.
    rumble: Mutex<[Option<(u16, u16)>; PADS]>,
}

/// The source: SDL's pads, the keyboard as with XInput; with `LARP_DS_HID` (on by default) the
/// PlayStation pads from larp's own HID reader in the slots SDL leaves empty.
pub(super) struct Sdl {
    shared: Arc<Shared>,
    packets: Packets,
    /// The HID reader's pads (`LARP_DS_HID`, on by default), read at slot 0's poll.
    hid: Vec<(u64, PadState)>,
}

/// The HID reader's pad id in each slot (`u64::MAX`: none), for the rumble.
static HID_SLOT_IDS: [AtomicU64; PADS] = [const { AtomicU64::new(u64::MAX) }; PADS];

impl Source for Sdl {
    fn pad(&mut self, slot: usize) -> Option<PadState> {
        let hid_first = super::playstation::hid_first();
        if hid_first && slot == 0 {
            self.hid = super::playstation::pads();
        }
        let pads = *lock(&self.shared.pads);
        let Some(pad) = pads[slot] else {
            self.packets.gone(slot);
            // `LARP_DS_HID` (on by default; `0` gives them to SDL): the HID reader's pads fill the
            // slots SDL leaves empty, in their order.
            if hid_first {
                let empty_before = (0..slot).filter(|&i| pads[i].is_none()).count();
                if let Some(&(id, state)) = self.hid.get(empty_before) {
                    HID_SLOT_IDS[slot].store(id, Ordering::Relaxed);
                    super::lastused::note_slot(slot, true);
                    return Some(state);
                }
            }
            HID_SLOT_IDS[slot].store(u64::MAX, Ordering::Relaxed);
            return None;
        };
        HID_SLOT_IDS[slot].store(u64::MAX, Ordering::Relaxed);
        self.packets.read(slot, pad.changes, pad.down, &pad.state);
        super::lastused::note_slot(slot, pad.playstation);
        Some(pad.state)
    }

    fn keys(&mut self) -> Vec<KeyState> {
        host::keys()
    }

    /// Leaves the speeds for the thread, which owns SDL.
    fn rumbler(&self) -> Rumbler {
        let shared = self.shared.clone();
        Box::new(move |slot, low, high| {
            let hid = HID_SLOT_IDS[slot].load(Ordering::Relaxed);
            if hid != u64::MAX {
                super::playstation::rumble(hid, low, high);
                return;
            }
            lock(&shared.rumble)[slot] = Some((low, high));
        })
    }
}

/// Starts SDL on a thread of its own and, once its gamepads run and the pads
/// there are open, the source over them; why not, when it does not start.
pub(super) fn start() -> Result<Box<dyn Source>, String> {
    let shared = Arc::new(Shared {
        pads: Mutex::new([None; PADS]),
        rumble: Mutex::new([None; PADS]),
    });
    // Unbuffered: a thread that starts after the wait gave up finds no one
    // to tell, and stops SDL.
    let (ready, started) = std::sync::mpsc::sync_channel(0);
    let theirs = shared.clone();
    std::thread::spawn(move || {
        larp_tracy::thread_name("gameinput: sdl");
        run(ready, &theirs);
    });
    match started.recv_timeout(START_WAIT) {
        Ok(Ok(what)) => {
            tracing::info!("host pads: from {what}");
            Ok(Box::new(Sdl {
                shared,
                packets: Packets::default(),
                hid: Vec::new(),
            }))
        }
        Ok(Err(why)) => Err(why),
        Err(RecvTimeoutError::Timeout) => Err(format!(
            "SDL's gamepads did not start within {} s",
            START_WAIT.as_secs()
        )),
        Err(RecvTimeoutError::Disconnected) => Err("SDL's thread ended before SDL started".into()),
    }
}

/// SDL loaded, its hints set and its gamepads started.
fn sdl() -> Result<(Api, String), String> {
    let (api, path) = Api::load()?;
    // SAFETY: SDL's functions, called on the one thread that calls SDL, with
    // terminated strings.
    unsafe {
        // SDL_Init refuses a process whose entry point is not SDL's without it.
        (api.set_main_ready)();
        for (name, value) in HINTS {
            (api.set_hint)(name.as_ptr(), value.as_ptr());
        }
        // `LARP_DS_HID` (on by default; `0` gives them to SDL): SDL's own DualSense and DualShock 4
        // drivers off, so SDL writes nothing to these pads (the HID reader drives them); [`Thread::plug`] leaves them out too.
        if super::playstation::hid_first() {
            for name in [c"SDL_JOYSTICK_HIDAPI_PS5", c"SDL_JOYSTICK_HIDAPI_PS4"] {
                (api.set_hint)(name.as_ptr(), c"0".as_ptr());
            }
        }
        if !(api.init)(SDL_INIT_GAMEPAD) {
            let why = api.error();
            (api.quit)();
            return Err(format!("SDL's gamepads did not start: {why}"));
        }
        // Nothing reads SDL's events here: the state is read from the pads.
        (api.set_joystick_events_enabled)(false);
        (api.set_gamepad_events_enabled)(false);
    }
    // SAFETY: as above.
    let version = unsafe { (api.get_version)() };
    let what = format!(
        "SDL {}.{}.{} ({})",
        version / 1_000_000,
        version / 1000 % 1000,
        version % 1000,
        path.display()
    );
    Ok((api, what))
}

/// A pad SDL opened, in a slot.
struct Pad {
    id: u32,
    gamepad: Gamepad,
    name: String,
    /// Its `SDL_GamepadType`.
    kind: c_int,
    /// A DualSense or DualShock 4 ([`playstation_pad`]).
    playstation: bool,
    raw: Raw,
    /// The speeds being held, and when they were last sent.
    rumble: Option<((u16, u16), Instant)>,
    /// A DualSense's trigger effects and light bar as last sent.
    triggers: super::playstation::Triggers,
    lightbar: Option<[u8; 3]>,
    /// The trigger effects' sends in the log (#239).
    send_log: super::playstation::SendLog,
    /// The trigger motors' speeds as last sent, and when.
    trigger_rumble: Option<((u16, u16), Instant)>,
}

/// A pad's state as SDL gives it: our button bits, the axes.
#[derive(Clone, Copy, Default, PartialEq)]
struct Raw {
    buttons: u32,
    axes: [i16; AXES],
}

impl Raw {
    fn read(api: &Api, gamepad: Gamepad) -> Raw {
        // SAFETY: an open gamepad and SDL's button and axis numbers.
        unsafe {
            Raw {
                buttons: BUTTONS
                    .iter()
                    .filter(|&&(button, _)| (api.get_gamepad_button)(gamepad, button))
                    .fold(0, |all, (_, bit)| all | bit),
                axes: std::array::from_fn(|axis| (api.get_gamepad_axis)(gamepad, axis as c_int)),
            }
        }
    }

    /// Raw values, no dead zone, as XInput's (`host::convert`): sticks -1
    /// to 1 with up positive (SDL's y is positive down), triggers 0 to 1.
    fn state(&self) -> PadState {
        let [
            left_x,
            left_y,
            right_x,
            right_y,
            left_trigger,
            right_trigger,
        ] = self.axes.map(f32::from);
        let stick = |v: f32| (v / 32767.0).clamp(-1.0, 1.0);
        let trigger = |v: f32| (v / 32767.0).clamp(0.0, 1.0);
        PadState {
            buttons: self.buttons,
            left_trigger: trigger(left_trigger),
            right_trigger: trigger(right_trigger),
            left_x: stick(left_x),
            left_y: stick(-left_y),
            right_x: stick(right_x),
            right_y: stick(-right_y),
        }
    }

    /// What is down, in [`Packets`]' layout: XInput's button bits, the
    /// triggers past half way above them.
    fn down(&self) -> u32 {
        u32::from(host::xinput_buttons(self.buttons))
            | u32::from(self.axes[4] >= TRIGGER_DOWN) << 16
            | u32::from(self.axes[5] >= TRIGGER_DOWN) << 17
    }
}

/// What the thread keeps across ticks.
struct Thread<'a> {
    api: Api,
    shared: &'a Shared,
    pads: [Option<Pad>; PADS],
    /// Per slot, the changes of its state seen, a pad coming counting as
    /// one: it only rises, whichever pad is in the slot.
    changes: [u32; PADS],
    /// Pads SDL did not open, not tried again while it lists them.
    refused: Vec<u32>,
    /// SDL refused a rumble (said once).
    rumble_refused: bool,
}

/// The thread that owns SDL: starts it, tells `ready` how it went, then
/// ticks for as long as the process runs.
fn run(ready: SyncSender<Result<String, String>>, shared: &Shared) {
    let (api, what) = match sdl() {
        Ok(started) => started,
        Err(why) => {
            let _ = ready.send(Err(why));
            return;
        }
    };
    RUNNING.store(true, Ordering::Release);
    let mut thread = Thread {
        api,
        shared,
        pads: [const { None }; PADS],
        changes: [0; PADS],
        refused: Vec::new(),
        rumble_refused: false,
    };
    // The first poll sees the pads there are.
    thread.tick();
    if ready.send(Ok(what)).is_err() {
        thread.stop();
        return;
    }
    loop {
        std::thread::sleep(TICK);
        thread.tick();
    }
}

impl Thread<'_> {
    fn tick(&mut self) {
        pump();
        // SAFETY: SDL's call, on its thread.
        unsafe { (self.api.update_gamepads)() };
        self.plug();
        let open = |kind| self.pads.iter().flatten().any(|pad| pad.kind == kind);
        super::playstation::opened(super::playstation::Reader::Sdl, open(TYPE_PS5), open(TYPE_PS4));
        self.read();
        let releasing = super::playstation::releasing();
        self.rumble();
        if releasing {
            for pad in self.pads.iter_mut().flatten() {
                // SAFETY: an open gamepad.
                unsafe { (self.api.rumble_gamepad)(pad.gamepad, 0, 0, 0) };
                pad.rumble = None;
            }
        }
        self.effects();
        if releasing {
            RELEASED.store(true, Ordering::Release);
        }
    }

    /// A DualSense's trigger effects and light bar, an Xbox One pad's trigger
    /// motors: sent when they change (the trigger motors held as the motors
    /// are, [`RUMBLE_RESEND`]); while the game is not in front or ends, let go.
    fn effects(&mut self) {
        if self.pads.iter().all(Option::is_none) {
            return;
        }
        let let_go = super::playstation::let_go();
        for pad in self.pads.iter_mut().flatten() {
            // A DualShock 4 gets the light bar; a DualSense also the trigger effects.
            if pad.kind == TYPE_PS4 || pad.kind == TYPE_PS5 {
                let lightbar = super::playstation::lightbar();
                if lightbar != pad.lightbar
                    && let Some([r, g, b]) = lightbar
                {
                    // SAFETY: an open gamepad.
                    unsafe { (self.api.set_gamepad_led)(pad.gamepad, r, g, b) };
                    pad.lightbar = lightbar;
                }
            }
            if pad.kind == TYPE_PS5 && !super::playstation::enabled() {
                pad.send_log.note("SDL_SendGamepadEffect", false, false, None, "");
            }
            if pad.kind == TYPE_PS5 && super::playstation::enabled() {
                let wanted = super::playstation::triggers();
                if wanted != pad.triggers {
                    let out = super::playstation::resolve_trigger_transition(pad.triggers, wanted);
                    let effect = super::playstation::sdl_effect(out);
                    let ok = effect[0] == 0
                        // SAFETY: an open gamepad; SDL copies the bytes.
                        || unsafe {
                            (self.api.send_gamepad_effect)(
                                pad.gamepad,
                                effect.as_ptr().cast(),
                                effect.len() as c_int,
                            )
                        };
                    if effect[0] != 0 {
                        let error = if ok { String::new() } else { self.api.error() };
                        pad.send_log.note(
                            "SDL_SendGamepadEffect",
                            true,
                            super::playstation::carries_effect(out),
                            Some(ok),
                            &error,
                        );
                    }
                    if ok {
                        pad.triggers = wanted;
                    }
                }
            }
            if pad.kind == TYPE_XBOXONE {
                let levels = if let_go || !super::rumble_on() {
                    0
                } else {
                    TRIGGER_LEVELS.load(Ordering::Relaxed)
                };
                let speeds = ((levels >> 16) as u16, levels as u16);
                let held = pad.trigger_rumble.is_some_and(|(sent, at)| {
                    sent == speeds && (speeds == (0, 0) || at.elapsed() < RUMBLE_RESEND)
                });
                if !held && (speeds != (0, 0) || pad.trigger_rumble.is_some()) {
                    let stop = speeds == (0, 0);
                    // SAFETY: an open gamepad; a pad without trigger motors just refuses.
                    unsafe {
                        (self.api.rumble_gamepad_triggers)(
                            pad.gamepad,
                            speeds.0,
                            speeds.1,
                            if stop { 0 } else { RUMBLE_HOLD_MS },
                        )
                    };
                    pad.trigger_rumble = (!stop).then(|| (speeds, Instant::now()));
                }
            }
        }
    }

    /// Closes the pads that went, opens those that came.
    fn plug(&mut self) {
        let Some(listed) = self.api.gamepads() else {
            return;
        };
        for slot in 0..PADS {
            let Some(pad) = &self.pads[slot] else {
                continue;
            };
            // SAFETY: an open gamepad.
            if listed.contains(&pad.id) && unsafe { (self.api.gamepad_connected)(pad.gamepad) } {
                continue;
            }
            tracing::info!(slot, "host pads: disconnected: {}", pad.name);
            // SAFETY: an open gamepad, closed once.
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
            self.pads[slot] = None;
            lock(&self.shared.pads)[slot] = None;
        }
        self.refused.retain(|id| listed.contains(id));
        for id in listed {
            if self.refused.contains(&id) || self.pads.iter().flatten().any(|p| p.id == id) {
                continue;
            }
            // `LARP_DS_HID` (on by default; `0` gives them to SDL): a DualSense or DualShock 4 is
            // the HID reader's (`playstation`), never SDL's.
            if super::playstation::hid_first() {
                // SAFETY: an id SDL listed; its name or null.
                let (kind, name) = unsafe {
                    ((self.api.get_gamepad_type_for_id)(id), text((self.api.get_gamepad_name_for_id)(id)))
                };
                if playstation_pad(kind, &name) {
                    tracing::info!(
                        kind = type_word(kind),
                        "host pads: left to larp's HID reader (LARP_DS_HID=0 gives it to SDL): {name}"
                    );
                    self.refused.push(id);
                    continue;
                }
            }
            let Some(slot) = self.pads.iter().position(Option::is_none) else {
                return;
            };
            // SAFETY: an id SDL listed.
            let gamepad = unsafe { (self.api.open_gamepad)(id) };
            if gamepad.is_null() {
                tracing::warn!(
                    id,
                    "host pads: SDL did not open a pad, it is left out: {}",
                    self.api.error()
                );
                self.refused.push(id);
                continue;
            }
            // SAFETY: an open gamepad; its name or null.
            let name = unsafe { text((self.api.get_gamepad_name)(gamepad)) };
            // SAFETY: an open gamepad.
            let kind = unsafe { (self.api.get_gamepad_type)(gamepad) };
            // SAFETY: an open gamepad.
            let link = match unsafe { (self.api.get_gamepad_connection_state)(gamepad) } {
                1 => "usb",
                2 => "bluetooth",
                _ => "unknown",
            };
            tracing::info!(
                slot,
                kind = type_word(kind),
                link,
                "host pads: connected (SDL): {name}"
            );
            let raw = Raw::read(&self.api, gamepad);
            let playstation = playstation_pad(kind, &name);
            self.pads[slot] = Some(Pad {
                id,
                gamepad,
                name,
                kind,
                playstation,
                raw,
                rumble: None,
                triggers: Default::default(),
                lightbar: None,
                send_log: Default::default(),
                trigger_rumble: None,
            });
            self.changes[slot] = self.changes[slot].wrapping_add(1);
            lock(&self.shared.pads)[slot] = Some(Snapshot {
                state: raw.state(),
                down: raw.down(),
                changes: self.changes[slot],
                playstation,
            });
        }
    }

    /// The open pads' states into the snapshot.
    fn read(&mut self) {
        let mut changed = [None; PADS];
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            let raw = Raw::read(&self.api, pad.gamepad);
            if raw != pad.raw {
                pad.raw = raw;
                if pad.kind == TYPE_PS5 || pad.kind == TYPE_PS4 {
                    let state = raw.state();
                    super::playstation::set_left_stick(state.left_x, state.left_y);
                }
                self.changes[slot] = self.changes[slot].wrapping_add(1);
                changed[slot] = Some(Snapshot {
                    state: raw.state(),
                    down: raw.down(),
                    changes: self.changes[slot],
                    playstation: pad.playstation,
                });
            }
        }
        if changed.iter().any(Option::is_some) {
            let mut snapshot = lock(&self.shared.pads);
            for (slot, pad) in changed.into_iter().enumerate() {
                if pad.is_some() {
                    snapshot[slot] = pad;
                }
            }
        }
    }

    /// Sends the speeds the title asked for, and again those held (a request
    /// for an empty slot is dropped, as XInput's fails); 0, 0 stops.
    fn rumble(&mut self) {
        let asked = std::mem::take(&mut *lock(&self.shared.rumble));
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            let held = pad
                .rumble
                .filter(|(_, sent)| sent.elapsed() >= RUMBLE_RESEND)
                .map(|(speeds, _)| speeds);
            let Some(speeds) = asked[slot].or(held) else {
                continue;
            };
            let stop = speeds == (0, 0);
            // A PlayStation pad: the DualSense page's motor share and quiet menus.
            let (low, high) =
                if pad.kind == TYPE_PS5 || pad.kind == TYPE_PS4 { super::playstation::motors(speeds) } else { speeds };
            // SAFETY: an open gamepad.
            let sent = unsafe {
                (self.api.rumble_gamepad)(
                    pad.gamepad,
                    low,
                    high,
                    if stop { 0 } else { RUMBLE_HOLD_MS },
                )
            };
            if !sent && !self.rumble_refused {
                self.rumble_refused = true;
                tracing::warn!(
                    slot,
                    "host pads: SDL refused a rumble, the pad stays still: {}",
                    self.api.error()
                );
            }
            pad.rumble = (!stop).then(|| (speeds, Instant::now()));
        }
    }

    /// Closes the pads and stops SDL.
    fn stop(&mut self) {
        for pad in self.pads.iter_mut().filter_map(Option::take) {
            // SAFETY: an open gamepad, closed once.
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
        }
        // SAFETY: SDL's call, on the thread that started it.
        unsafe { (self.api.quit)() };
    }
}

/// The game's light bar colours `larp pads --test` shows in turn, and the PlayStation pads' own blue after.
const TEST_COLOURS: [(&str, [u8; 3]); 5] = [
    ("magenta", [0xF3, 0x30, 0xD9]),
    ("red", [0xFF, 0x00, 0x00]),
    ("blue", [0x00, 0x00, 0xFF]),
    ("amber", [0x94, 0x4F, 0x00]),
    ("white", [0xFF, 0xFF, 0xFF]),
];
const PAD_BLUE: [u8; 3] = [0x00, 0x00, 0x40];

/// `larp pads`: a line for SDL (`sdl <version> <path>`, or `sdl missing <why>`), then one per pad
/// (`pad <type> <source> <name>`: type a word of [`TYPES`], source `sdl-usb` / `sdl-bluetooth`, or
/// without SDL `xinput` and `hid-usb` / `hid-bluetooth` for larp's own PlayStation reader). With
/// `test` (`larp pads --test`) each pad then rumbles (heavy, then light) and a PlayStation pad shows
/// the game's light bar colours, each step said as it happens. SDL is started for this alone and stopped.
pub(super) fn pads(test: bool, say: &mut dyn FnMut(&str)) {
    match sdl() {
        Ok((api, what)) => {
            say(&format!("sdl {what}"));
            // Pads SDL finds at its start are listed at once; a moment more for those it finds after.
            settle(&api, Duration::from_millis(300));
            let mut open = Vec::new();
            for id in api.gamepads().unwrap_or_default() {
                // SAFETY: an id SDL listed; the name is SDL's string or null.
                let gamepad = unsafe { (api.open_gamepad)(id) };
                let name = unsafe { text((api.get_gamepad_name_for_id)(id)) };
                let kind = unsafe { (api.get_gamepad_type_for_id)(id) };
                // SAFETY: an open gamepad (or null: unknown).
                let link = match (!gamepad.is_null())
                    .then(|| unsafe { (api.get_gamepad_connection_state)(gamepad) })
                {
                    Some(1) => "sdl-usb",
                    Some(2) => "sdl-bluetooth",
                    _ => "sdl",
                };
                say(&format!(
                    "pad {} {link} {}",
                    type_word(kind),
                    one_line(&name)
                ));
                if !gamepad.is_null() {
                    open.push((gamepad, kind, one_line(&name)));
                }
            }
            if test {
                for &(gamepad, kind, ref name) in &open {
                    sdl_test(
                        &api,
                        gamepad,
                        kind == TYPE_PS4 || kind == TYPE_PS5,
                        name,
                        say,
                    );
                }
            }
            for (gamepad, _, _) in open {
                // SAFETY: open above, closed once.
                unsafe { (api.close_gamepad)(gamepad) };
            }
            // SAFETY: as above.
            unsafe { (api.quit)() };
        }
        Err(why) => {
            say(&format!("sdl missing {}", one_line(&why)));
            for slot in host::xinput_slots() {
                say(&format!(
                    "pad xboxone xinput XInput controller {}",
                    slot + 1
                ));
            }
            for path in super::playstation::hid_paths() {
                let path = String::from_utf16_lossy(&path).to_ascii_lowercase();
                let link = if path.contains("{00001124-") {
                    "hid-bluetooth"
                } else {
                    "hid-usb"
                };
                match super::playstation::in_path(&path) {
                    Some(super::playstation::Sony::DualSense) => {
                        say(&format!("pad ps5 {link} DualSense"))
                    }
                    Some(super::playstation::Sony::DualShock4) => {
                        say(&format!("pad ps4 {link} DualShock 4"))
                    }
                    None => {}
                }
            }
            if test {
                hid_test(say);
            }
        }
    }
}

/// Lets SDL run for `time` (its pads' reports read, its rumble's end kept).
fn settle(api: &Api, time: Duration) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        pump();
        // SAFETY: SDL's call, on the thread that started it.
        unsafe { (api.update_gamepads)() };
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// `larp pads --test` on one pad SDL opened.
fn sdl_test(api: &Api, gamepad: Gamepad, playstation: bool, name: &str, say: &mut dyn FnMut(&str)) {
    say(&format!("test {name}: rumble, heavy motor"));
    // SAFETY: an open gamepad, on SDL's thread (this one).
    unsafe { (api.rumble_gamepad)(gamepad, u16::MAX, 0, 600) };
    settle(api, Duration::from_millis(500));
    say(&format!("test {name}: rumble, light motor"));
    unsafe { (api.rumble_gamepad)(gamepad, 0, u16::MAX, 600) };
    settle(api, Duration::from_millis(500));
    unsafe { (api.rumble_gamepad)(gamepad, 0, 0, 0) };
    say(&format!("test {name}: rumble off"));
    if !playstation {
        return;
    }
    for (colour, [r, g, b]) in TEST_COLOURS {
        say(&format!("test {name}: light bar {colour}"));
        // SAFETY: as above.
        unsafe { (api.set_gamepad_led)(gamepad, r, g, b) };
        settle(api, Duration::from_secs(1));
    }
    let [r, g, b] = PAD_BLUE;
    unsafe { (api.set_gamepad_led)(gamepad, r, g, b) };
    settle(api, Duration::from_millis(100));
    say(&format!("test {name}: light bar back to the pad's blue"));
}

/// `larp pads --test` without SDL: the PlayStation pads through larp's own HID reader (its reports, a
/// Bluetooth one with its CRC).
fn hid_test(say: &mut dyn FnMut(&str)) {
    let end = Instant::now() + Duration::from_secs(3);
    let mut pads = super::playstation::pads();
    while pads.is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        pads = super::playstation::pads();
    }
    if pads.is_empty() {
        say("test: no PlayStation pad answered larp's own reader");
        return;
    }
    let each = |low: u16, high: u16| {
        pads.iter()
            .for_each(|&(id, _)| super::playstation::rumble(id, low, high))
    };
    say(&format!(
        "test {} PlayStation pad(s), larp's own reader: rumble, heavy motor",
        pads.len()
    ));
    each(u16::MAX, 0);
    std::thread::sleep(Duration::from_millis(500));
    say("test: rumble, light motor");
    each(0, u16::MAX);
    std::thread::sleep(Duration::from_millis(500));
    each(0, 0);
    say("test: rumble off");
    for (colour, rgb) in TEST_COLOURS {
        say(&format!("test: light bar {colour}"));
        super::playstation::test_lightbar(Some(rgb));
        std::thread::sleep(Duration::from_secs(1));
    }
    super::playstation::test_lightbar(Some(PAD_BLUE));
    std::thread::sleep(Duration::from_millis(150));
    say("test: light bar back to the pad's blue");
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The messages of this thread's windows: any window SDL made on it gets
/// them here, as an app's event loop would give them.
fn pump() {
    // SAFETY: room for a message; a message taken is handed on as is.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn playstation_pads_are_known_by_type_or_name() {
        use super::{TYPE_PS4, TYPE_PS5, playstation_pad};
        assert!(playstation_pad(TYPE_PS5, ""));
        assert!(playstation_pad(TYPE_PS4, "x"));
        assert!(playstation_pad(1, "DualSense Wireless Controller"));
        assert!(playstation_pad(0, "PS4 Controller"));
        assert!(!playstation_pad(3, "Xbox Series X Controller"));
        assert!(!playstation_pad(1, "8BitDo Pro 2"));
    }
}

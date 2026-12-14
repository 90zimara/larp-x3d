//! PlayStation pads read straight from HID: the PS4's DualShock 4 (both
//! revisions and Sony's wireless adapter) and the PS5's DualSense and
//! DualSense Edge. They are not XInput devices, so without a remapper (Steam
//! Input, DS4Windows) XInput never lists them. Reports can be USB or
//! Bluetooth. A scan thread looks for new pads every [`SCAN`]; each pad has a
//! reader thread that keeps its latest state until the pad goes away, and
//! sends the pad the motor speeds the title last asked for. By default XInput
//! has priority over HID, since a remapper can present the same pad twice.
//!
//! A DualSense also gets the title's adaptive-trigger effects and light bar
//! colours (`ds_triggers`, on by default while a DualSense is connected), from
//! the reader here or, with SDL3, from `super::sdl`; both release the
//! triggers when the game loses focus and when it ends ([`release`]).
//! The effects' decoding (`ps5_trigger`), the light bar targets, the R2
//! notch and the PS5 rumble curve are larp 1.2.0's (lobomfz/VIctory-xmem#273),
//! by way of larp-frontier RC1, GPL-3.0-or-later.
//!
//! The DualShock 4 reading and the rumble reports (both pads, with the CRC
//! that Bluetooth output reports carry) are ported from
//! FrancescoGelosoEterea/VIscosity, commit d8db7a0 (`gameinput/hid.rs`, by
//! marquezini), GPL-3.0 like this crate. Its report layouts are the ones
//! Linux's `hid-playstation` and `hid-sony` drivers read and write. This
//! reader opens Sony's pads only; other HID pads are [`super::generic`]'s.

use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

const SONY: u16 = 0x054C;
/// The DualShock 4 wireless adapter: a USB device that sends the USB
/// reports of the pad paired with it, and reports while no pad is.
const DONGLE: u16 = 0x0BA0;

/// The pads we read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sony {
    DualShock4,
    DualSense,
}

impl Sony {
    /// The pad with this vendor and product id, `None` for anything else.
    pub(super) fn of(vendor: u16, product: u16) -> Option<Sony> {
        match (vendor, product) {
            // Both revisions, and the wireless adapter.
            (SONY, 0x05C4 | 0x09CC | DONGLE) => Some(Sony::DualShock4),
            // DualSense and DualSense Edge.
            (SONY, 0x0CE6 | 0x0DF2) => Some(Sony::DualSense),
            _ => None,
        }
    }

    /// The calibration feature report: asking for it switches a pad on
    /// Bluetooth from its short reports to the full ones.
    #[cfg(windows)]
    fn full_reports_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x02,
            Sony::DualSense => 0x05,
        }
    }

    /// The feature report with the pad's Bluetooth address at 1..7: the
    /// DualSense's on both transports, the DualShock 4's over USB only.
    #[cfg(windows)]
    fn pairing_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x12,
            Sony::DualSense => 0x09,
        }
    }

    #[cfg(windows)]
    fn name(self) -> &'static str {
        match self {
            Sony::DualShock4 => "DualShock 4",
            Sony::DualSense => "DualSense",
        }
    }
}

/// One DualSense adaptive-trigger effect: the eleven bytes Sony's output
/// report carries (mode, then ten parameters).
pub(super) type Trigger = [u8; 11];

/// The latest effect on each trigger. Zero mode means no active effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Triggers {
    pub left: Trigger,
    pub right: Trigger,
}

/// Real adaptive-trigger & lightbar presets as the title's PlayStation version sets them
/// (its control settings), for the 1.0.2.1 build.
pub(super) mod title_presets {
    use super::{Trigger, encode_multi_position};

    /// 10-zone `Strength` curves (`0` = disabled, `1..=8` = resistance level).
    pub const RIFLE_SHOTGUN_SNIPER: [u8; 10] = [1, 1, 1, 1, 1, 1, 1, 2, 2, 1];
    pub const VEH_BRAKE_HEAVY: [u8; 10] = [0, 0, 0, 2, 3, 5, 5, 3, 2, 2];

    /// Lightbar RGB colors from `<Category>lightEffects</Category>`.
    pub const LIGHTBAR_MAGENTA: [u8; 3] = [0xF3, 0x30, 0xD9];
    pub const LIGHTBAR_RED: [u8; 3] = [0xFF, 0x00, 0x00];
    pub const LIGHTBAR_AMBER: [u8; 3] = [0x94, 0x4F, 0x00];
    pub const LIGHTBAR_WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];

    pub fn resistance(strengths: [u8; 10]) -> Trigger {
        encode_multi_position(0x21, strengths, 0)
    }
}

/// `LARP_DS_TRIGGERS=1`: forward the title's DualSense effects & trigger rumble.
/// `LARP_DS_TRIGGERS=2`: fixed strong feedback test on both triggers.
/// `LARP_DS_TRIGGERS=3`: the title's PlayStation preset demo (left = brake curve, right = rifle break).
/// `LARP_DS_TRIGGERS=0` (or `off`): never. Unset: the settings file's `ds_triggers` (the F10 menu's Controller
/// page), else on while a DualSense is connected, at the start or later (owner 2026-12-07: "flip the switches on
/// if the user is using a ps controller"; #239: a pad plugged in or woken later).
pub(super) fn enabled() -> bool {
    triggers_on(given_triggers(), dualsense_now())
}

/// `LARP_DS_TRIGGERS`, else the settings file's `ds_triggers`, as `1` / `0`; `None` when neither gives one.
fn given_triggers() -> Option<&'static str> {
    static GIVEN: std::sync::LazyLock<Option<String>> = std::sync::LazyLock::new(|| {
        std::env::var("LARP_DS_TRIGGERS")
            .ok()
            .or_else(|| crate::settings::chosen("ds_triggers").map(|t| if t == "on" { "1" } else { "0" }.to_owned()))
    });
    GIVEN.as_deref()
}

/// The PlayStation pads open now, a bit each per reader: [`HID_DUALSENSE`], [`HID_DUALSHOCK`], and the
/// same two shifted by [`Reader::Sdl`]. A pad connected after the start, or a Bluetooth pad that wakes
/// late, turns the automatic triggers, light bar, R2 notch and rumble curve on (#239).
static OPEN_NOW: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
const HID_DUALSENSE: u8 = 1;
const HID_DUALSHOCK: u8 = 2;

/// Who reads the pads: the HID reader here, or SDL3 (`super::sdl`).
#[derive(Clone, Copy)]
pub(super) enum Reader {
    Hid = 0,
    Sdl = 2,
}

/// `open` with `reader`'s bits replaced by the PlayStation pads it has open now.
fn open_bits(open: u8, reader: Reader, dualsense: bool, dualshock: bool) -> u8 {
    let mask = (HID_DUALSENSE | HID_DUALSHOCK) << reader as u8;
    let mine = ((u8::from(dualsense) * HID_DUALSENSE) | (u8::from(dualshock) * HID_DUALSHOCK)) << reader as u8;
    (open & !mask) | mine
}

/// Whether `open` holds a DualSense (from either reader).
fn has_dualsense(open: u8) -> bool {
    open & (HID_DUALSENSE | HID_DUALSENSE << Reader::Sdl as u8) != 0
}

/// A reader's PlayStation pads changed: turns the DualSense hooks on or off to match ([`sync_hooks`]).
pub(super) fn opened(reader: Reader, dualsense: bool, dualshock: bool) {
    use std::sync::atomic::Ordering;
    let was_on = enabled();
    let before = OPEN_NOW
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |open| Some(open_bits(open, reader, dualsense, dualshock)))
        .unwrap_or_default();
    if before == open_bits(before, reader, dualsense, dualshock) {
        return;
    }
    sync_hooks();
    let on = enabled();
    if on != was_on {
        tracing::info!(
            "adaptive triggers: {}",
            if on {
                "on, a DualSense connected after the start (with the R2 notch and the PS5 rumble curve)"
            } else {
                "off, the DualSense connected after the start went away"
            }
        );
    }
}

/// Turns the R2 notch and the PS5 rumble curve on or off for the pads open now: both are placed in standby at
/// the start ([`install_hook`]) and only act while this says so.
fn sync_hooks() {
    let on = enabled();
    larp_loader::vehicle_notch::set_active(on);
    larp_loader::ps5_rumble::set_active(rumble_curve_on(on, dualsense_now()));
}

/// A DualSense at the start ([`dualsense_at_start`]) or open now ([`opened`]).
fn dualsense_now() -> bool {
    dualsense_at_start() || has_dualsense(OPEN_NOW.load(std::sync::atomic::Ordering::Acquire))
}

/// A PlayStation pad at the start or open now: the light bar follows the game.
fn playstation_now() -> bool {
    !at_start().is_empty() || OPEN_NOW.load(std::sync::atomic::Ordering::Acquire) != 0
}

/// [`enabled`]'s rule: a value given decides; none follows the DualSense.
fn triggers_on(given: Option<&str>, dualsense: bool) -> bool {
    match given.map(str::trim) {
        Some("1" | "2" | "3") => true,
        Some(_) => false,
        None => dualsense,
    }
}

/// A DualSense (or DualSense Edge) among the HID devices when first asked, read from the device paths without
/// opening one (as [`present`]); none with `LARP_DUALSENSE=0`. A pad plugged in later counts once a reader
/// opens it ([`opened`]).
fn dualsense_at_start() -> bool {
    at_start().contains(&Sony::DualSense)
}

/// The PlayStation pads among the HID devices when first asked (as [`dualsense_at_start`]): a
/// DualShock 4 there turns the light bar on as a DualSense does, nothing else.
#[cfg(windows)]
fn at_start() -> &'static [Sony] {
    static AT: std::sync::LazyLock<Vec<Sony>> = std::sync::LazyLock::new(|| {
        let found: Vec<Sony> = if mode() == Mode::Off {
            Vec::new()
        } else {
            super::hidwatch::paths(std::time::Duration::from_secs(1))
                .iter()
                .filter_map(|path| in_path(&String::from_utf16_lossy(path)))
                .collect()
        };
        if found.contains(&Sony::DualSense) {
            tracing::info!("DualSense connected: adaptive triggers and the lightbar on (LARP_DS_TRIGGERS=0 / LARP_DS_LIGHTBAR=off to turn off)");
        } else if found.contains(&Sony::DualShock4) {
            tracing::info!("DualShock 4 connected: the light bar on (LARP_DS_LIGHTBAR=off to turn it off)");
        }
        found
    });
    &AT
}

#[cfg(not(windows))]
fn at_start() -> &'static [Sony] {
    &[]
}

fn trigger_mode_override() -> Option<&'static str> {
    static MODE: std::sync::LazyLock<Option<&'static str>> = std::sync::LazyLock::new(|| {
        match std::env::var("LARP_DS_TRIGGERS").as_deref() {
            Ok("2") => Some("2"),
            Ok("3") => Some("3"),
            _ => None,
        }
    });
    *MODE
}

/// The adaptive triggers' strength in percent: `LARP_DS_TRIGGER_STRENGTH`, else the settings file's
/// `ds_trigger_strength` (`100%`, `75%`, `50%`, `25%`); full by default.
pub(super) fn strength() -> u8 {
    static STRENGTH: std::sync::LazyLock<u8> = std::sync::LazyLock::new(|| {
        let given = std::env::var("LARP_DS_TRIGGER_STRENGTH").ok().or_else(|| crate::settings::chosen("ds_trigger_strength").map(str::to_owned));
        parse_strength(given.as_deref())
    });
    *STRENGTH
}

fn parse_strength(given: Option<&str>) -> u8 {
    given
        .and_then(|v| v.trim().trim_end_matches('%').trim().parse::<u8>().ok())
        .map_or(100, |p| p.clamp(10, 100))
}

/// Set once the process ends ([`release`]): every pad is sent its triggers' release and still motors.
static RELEASING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The process is ending ([`release`]).
pub(super) fn releasing() -> bool {
    RELEASING.load(std::sync::atomic::Ordering::Acquire)
}

/// Whether the triggers are to be let go now: the game is ending, or it is not the window in front
/// (no trigger stays stiff while the player is in another window).
pub(super) fn let_go() -> bool {
    RELEASING.load(std::sync::atomic::Ordering::Acquire) || !super::host::focused()
}

/// Asks every PlayStation pad to release its adaptive triggers and stop its motors, and waits a
/// little for the reports to go out (SDL's pads: [`super::sdl::release`]). For each way the
/// process ends (larp 1.2.0's #875 release on exit, by way of larp-frontier). More than once is fine.
pub(super) fn release() {
    RELEASING.store(true, std::sync::atomic::Ordering::Release);
    #[cfg(windows)]
    host::wait_released(std::time::Duration::from_millis(150));
}

/// The light bar of a DualSense or DualShock 4 via `LARP_DS_LIGHTBAR` (`#RRGGBB`, `RRGGBB`, `red`, `amber`,
/// `magenta`, `white`: that colour, fixed; `off` or `0`: left as the pad has it). Unset: the settings file's
/// `ds_lightbar`, else, with a PlayStation pad connected (at the start or later), the game's colours (the
/// PlayStation version's magenta, and what the game sets: police lights). The colour, and whether the game's
/// colours show.
pub(super) fn configured_lightbar() -> Option<([u8; 3], bool)> {
    lightbar_for(given_lightbar(), playstation_now())
}

/// `LARP_DS_LIGHTBAR`, else the settings file's `ds_lightbar`; `None` when neither gives one.
fn given_lightbar() -> Option<&'static str> {
    static GIVEN: std::sync::LazyLock<Option<String>> = std::sync::LazyLock::new(|| {
        std::env::var("LARP_DS_LIGHTBAR").ok().or_else(|| crate::settings::chosen("ds_lightbar").map(str::to_owned))
    });
    GIVEN.as_deref()
}

/// Which DualSense hooks to place at the start, given the settings and whether PlayStation pads are read at all:
/// (the pad apply hook, the R2 notch and rumble curve). Placed whenever a pad connected later could turn them
/// on (#239); in standby until it does ([`sync_hooks`]).
fn hooks_to_place(triggers: Option<&str>, lightbar: Option<&str>, read: bool) -> (bool, bool) {
    let triggers = triggers_on(triggers, read);
    (triggers || lightbar_for(lightbar, read).is_some_and(|(_, game)| game), triggers)
}

/// [`configured_lightbar`]'s rule: a value given decides (fixed); none follows the game with a PlayStation pad.
fn lightbar_for(given: Option<&str>, playstation: bool) -> Option<([u8; 3], bool)> {
    match given.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("off") || v == "0" => None,
        Some(v) => parse_lightbar_color(v).map(|c| (c, false)),
        None => playstation.then_some((title_presets::LIGHTBAR_MAGENTA, true)),
    }
}

fn parse_lightbar_color(raw: &str) -> Option<[u8; 3]> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("red") {
        return Some(title_presets::LIGHTBAR_RED);
    }
    if s.eq_ignore_ascii_case("amber") || s.eq_ignore_ascii_case("orange") {
        return Some(title_presets::LIGHTBAR_AMBER);
    }
    if s.eq_ignore_ascii_case("magenta") || s.eq_ignore_ascii_case("pink") {
        return Some(title_presets::LIGHTBAR_MAGENTA);
    }
    if s.eq_ignore_ascii_case("white") {
        return Some(title_presets::LIGHTBAR_WHITE);
    }
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

/// A strong vibration on both triggers: full force on every zone. It stays
/// until the process ends, so a pad that takes it is easy to tell from one
/// that does not.
fn test_effect() -> Triggers {
    Triggers {
        left: zone_effect(0x21, 7, 0),
        right: zone_effect(0x21, 7, 0),
    }
}

/// Sends real the title's own PlayStation presets (left = heavy brake curve, right = rifle break).
fn title_demo_effect() -> Triggers {
    Triggers {
        left: title_presets::resistance(title_presets::VEH_BRAKE_HEAVY),
        right: title_presets::resistance(title_presets::RIFLE_SHOTGUN_SNIPER),
    }
}

/// The DualSense's vibration mode (`0x26`).
const VIBRATION_MODE: u8 = 0x26;

/// Cleanly disables an adaptive trigger motor (DualSense mode `0x05`).
pub(super) const fn effect_off() -> Trigger {
    [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}

/// Encodes a 10-zone `Strength` array (`0` = zone inactive, `1..=8` = force)
/// into DualSense's 11-byte multi-position payload (`0x21` Feedback,
/// `0x25` Weapon, or `0x26` Vibration with `frequency_hz` at byte 9).
pub(super) fn encode_multi_position(mode: u8, strengths: [u8; 10], frequency_hz: u8) -> Trigger {
    let mut effect = [0u8; 11];
    let mut mask = 0u16;
    let mut packed = 0u32;
    for (zone, &strength) in strengths.iter().enumerate() {
        if strength == 0 {
            continue;
        }
        mask |= 1u16 << zone;
        let force = u32::from(strength.min(8) - 1);
        packed |= force << (3 * zone);
    }
    if mask == 0 {
        return effect_off();
    }
    effect[0] = mode;
    effect[1] = (mask & 0xFF) as u8;
    effect[2] = ((mask >> 8) & 0x03) as u8;
    effect[3..7].copy_from_slice(&packed.to_le_bytes());
    effect[9] = frequency_hz;
    effect
}

/// Sony's uniform zone-bitmask form across all 10 zones (`force` in `0..=7`).
fn zone_effect(mode: u8, force: u8, frequency: u8) -> Trigger {
    let mut effect = [0u8; 11];
    effect[0] = mode;
    effect[1] = 0xFF; // zones 0..7
    effect[2] = 0x03; // zones 8..9
    let force = u32::from(force.min(7));
    let mut bits = 0u32;
    for zone in 0..10 {
        bits |= force << (3 * zone);
    }
    effect[3..7].copy_from_slice(&bits.to_le_bytes());
    effect[9] = frequency;
    effect
}

/// The title's last effect on L2 and R2 (`None`: released), kept as it sent it: the knobs of the DualSense
/// page apply when the pad is sent its triggers ([`title_triggers`]), so a change there reaches an effect
/// already held.
static TITLE_EFFECTS: std::sync::Mutex<[Option<super::ps5_trigger::Trigger>; 2]> = std::sync::Mutex::new([None; 2]);
static LEVELS: std::sync::Mutex<Triggers> = std::sync::Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});

fn lock_triggers(slot: &'static std::sync::Mutex<Triggers>) -> Triggers {
    *slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The effects to send: the title's own effects (from the hook) when it
/// built any this frame, otherwise the trigger levels GameInput's
/// `SetRumble` carries.
pub(super) fn triggers() -> Triggers {
    if let_go() || !enabled() {
        return Triggers::default();
    }
    match trigger_mode_override() {
        Some("2") => return test_effect(),
        Some("3") => return title_demo_effect(),
        _ => {}
    }
    // Nothing on the title's menus, map, pause or weapon wheel (`ds_menu_quiet`).
    if menu_quiet() {
        return Triggers::default();
    }
    let levels = if super::ps5_trigger::vibration_on() { lock_triggers(&LEVELS) } else { Triggers::default() };
    per_trigger(title_triggers(), levels)
}

/// The title's effects as the pad gets them now: each through the DualSense page's knobs, by the vehicle
/// the player is in (`larp_loader::vehicle_notch::vehicle`) or on foot.
fn title_triggers() -> Triggers {
    let held = *TITLE_EFFECTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let knobs = super::ps5_trigger::Knobs::now(strength());
    let vehicle = larp_loader::vehicle_notch::vehicle();
    let bytes = |effect, target| {
        super::ps5_trigger::shaped(effect, target, vehicle, &knobs).map_or([0; 11], super::ps5_trigger::encode)
    };
    Triggers { left: bytes(held[0], 2), right: bytes(held[1], 3) }
}

/// Each trigger's effect: the title's own vibration (from the hook) when it has
/// one on that trigger; else, while `SetRumble` carries a level for that
/// trigger, its trigger rumble as vibration; else the title's own effect (a
/// resistance). The title keeps an effect until it changes or releases it:
/// its weapon resistance on R2 while a gun is out, its light hold on both
/// triggers all the time in a vehicle. Letting that held resistance win hid
/// every trigger rumble (gunfire, the engine, the road) whenever it was held,
/// that is nearly always, so the trigger vibration never reached the pad. Now
/// the rumble buzzes over the held resistance and the resistance comes back
/// when it ends, as the PS5's trigger vibration plays over its resistance. An
/// effect on one trigger still leaves the other trigger's level alone.
fn per_trigger(built: Triggers, levels: Triggers) -> Triggers {
    let pick = |own: Trigger, level: Trigger| {
        if own[0] == VIBRATION_MODE || level[0] == 0 {
            if own[0] != 0 { own } else { level }
        } else {
            level
        }
    };
    Triggers {
        left: pick(built.left, levels.left),
        right: pick(built.right, levels.right),
    }
}

/// Resolves the hardware report triggers from the previous sent state and the
/// newly desired state: if a previously active trigger (`mode != 0 && mode != 0x05`)
/// drops to zero, emit `effect_off()` (`0x05`) so the hardware releases it.
pub(super) fn resolve_trigger_transition(sent: Triggers, wanted: Triggers) -> Triggers {
    let transition = |prev: Trigger, next: Trigger| -> Trigger {
        if next[0] != 0 {
            next
        } else if prev[0] != 0 && prev[0] != 0x05 {
            effect_off()
        } else {
            [0u8; 11]
        }
    };
    Triggers {
        left: transition(sent.left, wanted.left),
        right: transition(sent.right, wanted.right),
    }
}

/// Whether `t` holds an effect on either trigger (not just a release).
pub(super) fn carries_effect(t: Triggers) -> bool {
    [t.left[0], t.right[0]].iter().any(|&mode| mode != 0 && mode != 0x05)
}

/// A DualSense's trigger effects in the log, once and then on change (#239): whether they are sent and whether
/// the write (the HID report, or `SDL_SendGamepadEffect`) went out; and the first effect that reached the pad.
#[derive(Default)]
pub(super) struct SendLog {
    last: Option<(bool, Option<bool>)>,
    first: bool,
}

impl SendLog {
    /// What to log now: the state line when (`on`, `ok`) changed, the first-effect line once. `ok` is `None`
    /// when nothing was written.
    fn changes(&mut self, on: bool, carried: bool, ok: Option<bool>) -> (bool, bool) {
        let state = self.last != Some((on, ok));
        self.last = Some((on, ok));
        let first = on && carried && ok == Some(true) && !self.first;
        self.first |= first;
        (state, first)
    }

    /// After a write to the pad through `via` (or none, `ok` `None`): `on`, the trigger effects are forwarded
    /// to it; `carried`, this write held an effect ([`carries_effect`]); `error`, why a write failed.
    pub(super) fn note(&mut self, via: &str, on: bool, carried: bool, ok: Option<bool>, error: &str) {
        let (state, first) = self.changes(on, carried, ok);
        if state {
            let sent = if on { "sent" } else { "not sent (ds_triggers off, or no DualSense counted)" };
            match ok {
                Some(false) => tracing::warn!(via, error, "DualSense trigger effects: {sent}; the write failed"),
                Some(true) => tracing::info!(via, "DualSense trigger effects: {sent}; the write went out"),
                None => tracing::info!(via, "DualSense trigger effects: {sent}; nothing written"),
            }
        }
        if first {
            tracing::info!(via, "DualSense trigger effects: the first effect reached the pad");
        }
    }
}

/// The title's trigger levels from `SetRumble` (`params[2]`, `params[3]`).
pub(super) fn set_levels(left: f32, right: f32) {
    let mut levels = LEVELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *levels = Triggers {
        left: vibration(left),
        right: vibration(right),
    };
}

/// Maps a scalar trigger rumble level (`0.0..=1.0`) to DualSense adaptive-trigger
/// vibration (`0x26`) with dynamic frequency (`28..=80` Hz), or `0x21` rigid wall
/// when `LARP_DS_TRIGGER_RUMBLE=wall` (Darner's `DARNER_DS_TRIGGER_RUMBLE`).
fn vibration(level: f32) -> Trigger {
    if level <= 0.0 {
        return [0u8; 11];
    }
    let clamped = level.clamp(0.0, 1.0);
    let force = (clamped * 7.0 * f32::from(strength()) / 100.0).round() as u8;
    // #875 (larp 1.2.0): every zone on at force 0 is what a DualSense keeps as resistance level 1.
    if force == 0 {
        return [0u8; 11];
    }
    if std::env::var("LARP_DS_TRIGGER_RUMBLE").as_deref() == Ok("wall") {
        zone_effect(0x21, force, 0)
    } else {
        let freq = (28.0 + clamped * 52.0).round() as u8;
        zone_effect(0x26, force, freq)
    }
}

/// Where the title's `pad` class apply lives in the 1.0.2.1 image, and the
/// vtable slot that holds it (also the base vtable's slot 22).
#[cfg(windows)]
const APPLY_RVA: usize = 0xc16250;
#[cfg(windows)]
const APPLY_SLOT_RVA: usize = 0x65f1cf0;
/// Upper bound on the mapped image, for validating pointers the title passes.
#[cfg(windows)]
pub(super) const IMAGE_MAX: usize = 0xb06c200;

/// The light bar colour the title's own effects asked for last (target 4 of its effect objects:
/// type 1 sets the colour from the bytes at +0x10, type 2 puts the pad's back), as the PS5 build
/// shows it (police lights and the like; lobomfz/VIctory-xmem#273, by way of larp-frontier).
static TITLE_LIGHTBAR: std::sync::Mutex<Option<[u8; 3]>> = std::sync::Mutex::new(None);

/// `larp pads --test`'s colour, ahead of every other.
static TEST_LIGHTBAR: std::sync::Mutex<Option<[u8; 3]>> = std::sync::Mutex::new(None);

pub(super) fn test_lightbar(colour: Option<[u8; 3]>) {
    *TEST_LIGHTBAR.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = colour;
}

/// The light bar to show (a DualSense's or a DualShock 4's): with the game's colours, the title's
/// while it sets one, else magenta; a fixed `ds_lightbar` colour; none (the pad's own) with
/// `ds_lightbar = off`.
pub(super) fn lightbar() -> Option<[u8; 3]> {
    if let Some(test) = *TEST_LIGHTBAR.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
        return Some(test);
    }
    let title = *TITLE_LIGHTBAR.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    configured_lightbar().map(|(chosen, game)| if game { title.unwrap_or(chosen) } else { chosen })
}

/// The PS5 build's split of single-strength rumble is for a DualSense's motors: not with a DualShock 4 alone.
fn rumble_curve_on(triggers: bool, dualsense: bool) -> bool {
    triggers && dualsense
}

/// Points the title's pad apply at [`apply_hook`], which forwards the effects
/// it builds (trigger effects, light bar colours) and then runs the original,
/// and places the PS5 build's R2 notch and rumble curve
/// (`larp_loader::vehicle_notch`, `ps5_rumble`) for the adaptive triggers.
/// Whenever the triggers or the light bar following the game (a DualShock 4
/// too) could come on, with a pad at the start or one connected later
/// ([`hooks_to_place`]), and only when the slot still holds the expected
/// function. Without a DualSense yet the notch and curve wait in standby.
#[cfg(windows)]
pub(super) fn install_hook() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let (apply, notch) = hooks_to_place(given_triggers(), given_lightbar(), mode() != Mode::Off);
    if !apply {
        tracing::info!("adaptive triggers and light bar: off (ds_triggers / ds_lightbar, LARP_DUALSENSE=0)");
        return;
    }
    let Some(base) = crate::runtime::main_image() else {
        return;
    };
    let slot = (base + APPLY_SLOT_RVA) as *mut usize;
    let original = base + APPLY_RVA;
    // SAFETY: the slot is in the mapped image's read-only data.
    if unsafe { std::ptr::read_volatile(slot) } != original {
        tracing::debug!("adaptive triggers: the pad apply slot is not this build's");
        return;
    }
    let mut old = 0;
    // SAFETY: the slot is inside the mapped image.
    if unsafe {
        VirtualProtect(
            slot.cast(),
            std::mem::size_of::<usize>(),
            PAGE_READWRITE,
            &mut old,
        )
    } == 0
    {
        tracing::warn!("adaptive triggers: could not make the pad apply slot writable");
        return;
    }
    // SAFETY: writable now, and the original is called before it is replaced.
    unsafe { std::ptr::write_volatile(slot, apply_hook as *const () as usize) };
    // SAFETY: restore the page's protection.
    unsafe {
        VirtualProtect(
            slot.cast(),
            std::mem::size_of::<usize>(),
            old,
            &mut old,
        )
    };
    ORIGINAL.store(original, std::sync::atomic::Ordering::Release);
    if !notch {
        tracing::info!("light bar: following the game's colours with a PlayStation pad");
        return;
    }
    let on = enabled();
    if on {
        tracing::info!(strength = strength(), "adaptive triggers: forwarding the title's DualSense effects");
    } else {
        tracing::info!(
            strength = strength(),
            "adaptive triggers: hooks in standby until a DualSense connects (USB or Bluetooth)"
        );
    }
    let log = std::env::var("LARP_PAD_EFFECTS_LOG").is_ok_and(|v| v.trim() == "1");
    // SAFETY: the mapped title image, before its code runs.
    unsafe {
        larp_loader::vehicle_notch::install(base, IMAGE_MAX, log, on);
        larp_loader::ps5_rumble::install(base, IMAGE_MAX, rumble_curve_on(on, dualsense_now()));
    }
    // A reader may have opened a pad while the hooks were being placed.
    sync_hooks();
}

#[cfg(windows)]
static ORIGINAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(windows)]
unsafe extern "system" fn apply_hook(
    pad: *mut std::ffi::c_void,
    list: *const std::ffi::c_void,
) -> u8 {
    use std::sync::atomic::Ordering;
    let original = ORIGINAL.load(Ordering::Acquire);
    if original == 0 {
        return 0;
    }
    // SAFETY: the slot held this function until [`install_hook`] replaced it.
    let original: unsafe extern "system" fn(*mut std::ffi::c_void, *const std::ffi::c_void) -> u8 =
        unsafe { std::mem::transmute(original) };
    larp_loader::vehicle_notch::set_pad(pad as usize);
    // SAFETY: forwarded from the title's call.
    let result = unsafe { original(pad, list) };
    if let Some(base) = crate::runtime::main_image() {
        // SAFETY: the list is the title's, and `capture` checks every pointer.
        unsafe { capture(base, list) };
    }
    result
}

/// Reads the effect objects the title built and keeps the last one of each
/// trigger. The list is `{ pointer, count }` at `list`.
#[cfg(windows)]
unsafe fn capture(base: usize, list: *const std::ffi::c_void) {
    // The title sends an effect when it changes, not every frame: a trigger
    // keeps its effect until the title sends another or releases it.
    if list.is_null() {
        return;
    }
    // SAFETY: the title passes this layout.
    let objects =
        unsafe { std::ptr::read_unaligned(list.cast::<*const *const std::ffi::c_void>()) };
    let count = unsafe { std::ptr::read_unaligned((list as *const u8).add(8).cast::<u32>()) };
    if objects.is_null() || count == 0 || count > 64 {
        return;
    }
    let in_image = |address: usize, size: usize| {
        address >= base && address.saturating_add(size) <= base.saturating_add(IMAGE_MAX)
    };
    let mut found = *TITLE_EFFECTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for index in 0..count as usize {
        // SAFETY: checked pointer array.
        let object = unsafe { std::ptr::read_unaligned(objects.add(index)) };
        // The objects are heap allocations; only their vtable and getter
        // have to be in the title image.
        if object.is_null() {
            continue;
        }
        // SAFETY: the object starts with its vtable.
        let vtable = unsafe { std::ptr::read_unaligned(object.cast::<usize>()) };
        if !in_image(vtable, 16) {
            continue;
        }
        // SAFETY: the type getter is the object's second vtable method.
        let getter = unsafe { std::ptr::read_unaligned((vtable as *const usize).add(1)) };
        if !in_image(getter, 1) {
            continue;
        }
        let getter: unsafe extern "system" fn(*const std::ffi::c_void) -> i32 =
            unsafe { std::mem::transmute(getter) };
        // SAFETY: a method of this object's vtable.
        let ty = unsafe { getter(object) };
        // SAFETY: the object has its target at +8 and its values from +0x10.
        let target = unsafe { std::ptr::read_unaligned((object as *const u8).add(8).cast::<u32>()) };
        let values = unsafe { std::ptr::read_unaligned((object as *const u8).add(0x10).cast::<[u8; 16]>()) };
        note_target(ty, target);
        // Targets: 0 and 1 the motors (they reach the pad as rumble already),
        // 2 L2, 3 R2, 4 the light bar (lobomfz/VIctory-xmem#273).
        if target == 4 {
            let colour = match ty {
                1 => Some([values[0], values[1], values[2]]),
                2 => None,
                _ => continue,
            };
            *TITLE_LIGHTBAR.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = colour;
            continue;
        }
        let side = match target {
            2 => 0,
            3 => 1,
            _ => continue,
        };
        let Some(effect) = super::ps5_trigger::decode(ty, &values) else {
            continue;
        };
        // A release is no effect: the pad loop sends the pad its release.
        let effect = (effect != super::ps5_trigger::Trigger::Off).then_some(effect);
        if diag() && found[side] != effect {
            tracing::info!(
                trigger = if side == 0 { "L2" } else { "R2" },
                kind = ty,
                ?effect,
                vehicle_class = ?larp_loader::vehicle_notch::vehicle(),
                "DualSense: the title's trigger effect"
            );
        }
        found[side] = effect;
    }
    *TITLE_EFFECTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = found;
}

/// Logs each effect kind and target the first time the title sends it (with `ds_debug_log`).
#[cfg(windows)]
fn note_target(ty: i32, target: u32) {
    static SEEN: std::sync::Mutex<Vec<(i32, u32)>> = std::sync::Mutex::new(Vec::new());
    if !diag() {
        return;
    }
    let mut seen = SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if seen.len() < 64 && !seen.contains(&(ty, target)) {
        seen.push((ty, target));
        tracing::info!(
            kind = ty,
            target,
            "DualSense: first effect of this kind for this target (0/1 motors, 2 L2, 3 R2, 4 light bar)"
        );
    }
}

/// A knob of the DualSense page kept as f32 bits.
struct Share(std::sync::atomic::AtomicU32);

impl Share {
    const fn new(v: f32) -> Share {
        Share(std::sync::atomic::AtomicU32::new(v.to_bits()))
    }
    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(std::sync::atomic::Ordering::Relaxed))
    }
    fn set(&self, v: f32) {
        self.0.store(v.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }
}

/// The PS5's "Vibration & Haptics Strength" (`ds_strength`, 0 to 10, default 10) as a share, and the motors'
/// share of the title's rumble (`ds_motor_rumble`, default all of it): StrangerIX.
static STRENGTH: Share = Share::new(1.0);
static MOTORS: Share = Share::new(1.0);
/// The motors raised over the title's (`ds_rumble_boost`, 1 to 3, default 1): a player's ask, for pads whose
/// motors feel weak at the title's levels.
static BOOST: Share = Share::new(1.0);

/// The vibration and haptics share now, 0 to 1.
pub(super) fn vibration_strength() -> f32 {
    STRENGTH.get()
}

pub(super) fn set_vibration_strength(share: f32) {
    STRENGTH.set(share.clamp(0.0, 1.0));
}

pub(super) fn set_motor_share(share: f32) {
    MOTORS.set(share.clamp(0.0, 1.0));
}

/// `ds_rumble_boost` as a share, 1 to 3 (100% to 300%).
pub(super) fn set_rumble_boost(share: f32) {
    BOOST.set(if share.is_finite() { share.clamp(1.0, 3.0) } else { 1.0 });
}

/// The motor speeds a PlayStation pad gets for the title's `wanted`: none on the title's menus
/// (`ds_menu_quiet`), else times the motor share, the boost, the strength and the comfort.
pub(super) fn motors(wanted: (u16, u16)) -> (u16, u16) {
    if wanted == (0, 0) || menu_quiet() {
        return (0, 0);
    }
    scale_motors(wanted, MOTORS.get() * BOOST.get() * vibration_strength() * super::ps5_trigger::comfort())
}

/// `wanted` times `share`, each motor at most its full speed (a boost raises the weaker rumble, the strongest
/// stays full).
fn scale_motors(wanted: (u16, u16), share: f32) -> (u16, u16) {
    let scale = |v: u16| (f32::from(v) * share.max(0.0)).min(f32::from(u16::MAX)) as u16;
    (scale(wanted.0), scale(wanted.1))
}

/// `ds_debug_log` (`LARP_DS_DIAG=1`; StrangerIX): the title's trigger effects, its motor and trigger
/// rumble, the vehicle class, the haptics' levels and a state line are logged, and F8 drops a numbered
/// mark in the log.
static DIAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn diag() -> bool {
    DIAG.load(std::sync::atomic::Ordering::Relaxed)
}

pub(super) fn set_diag(on: bool) {
    DIAG.store(on, std::sync::atomic::Ordering::Relaxed);
    static MARKER: std::sync::Once = std::sync::Once::new();
    if on {
        #[cfg(windows)]
        MARKER.call_once(|| {
            start_marker();
            tracing::info!("DualSense diagnosis on (ds_debug_log): press F8 to mark the log");
        });
    }
}

/// `ds_menu_quiet` (on by default).
static MENU_QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub(super) fn set_menu_quiet(on: bool) {
    MENU_QUIET.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The title's screen [`menu_quiet`] last saw: `None` in play.
static WHY: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

/// The title is on a menu, its map, a pause, a loading screen, a shop, a modal
/// (`crate::mouselook::menu_or_paused`) or the weapon wheel, with `ds_menu_quiet` on: no trigger effect,
/// motor rumble or haptics on a PlayStation pad then, as on the PS5 (StrangerIX). Looked up at most every
/// 20 ms; each change is logged with `ds_debug_log`.
pub(crate) fn menu_quiet() -> bool {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    static AT_MS: AtomicU64 = AtomicU64::new(u64::MAX);
    static QUIET: AtomicBool = AtomicBool::new(false);
    if !MENU_QUIET.load(Ordering::Relaxed) {
        return false;
    }
    let now = START.elapsed().as_millis() as u64;
    let at = AT_MS.load(Ordering::Relaxed);
    if at == u64::MAX || now.saturating_sub(at) >= 20 {
        AT_MS.store(now, Ordering::Relaxed);
        // The weapon wheel too: the title rumbles as each weapon is drawn under it (not on the PS5).
        let why = crate::mouselook::menu_or_paused()
            .or_else(|| crate::mouselook::radial_wheel_active().then_some("weapon_wheel"));
        QUIET.store(why.is_some(), Ordering::Relaxed);
        let mut last = WHY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *last != why {
            *last = why;
            if diag() {
                tracing::info!(screen = why.unwrap_or("play"), "DualSense: menu quiet (effects, rumble and haptics held off outside play)");
            }
        }
    }
    QUIET.load(Ordering::Relaxed)
}

/// The left stick of the PlayStation pad, as f32 bits (x, y): the haptics' plane turbulence follows it.
static PAD_LEFT_STICK: [std::sync::atomic::AtomicU32; 2] = [const { std::sync::atomic::AtomicU32::new(0) }; 2];

pub(super) fn set_left_stick(x: f32, y: f32) {
    PAD_LEFT_STICK[0].store(x.to_bits(), std::sync::atomic::Ordering::Relaxed);
    PAD_LEFT_STICK[1].store(y.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// The left stick now, -1 to 1 each (0, 0 without a PlayStation pad).
pub(super) fn left_stick() -> (f32, f32) {
    let v = |i: usize| f32::from_bits(PAD_LEFT_STICK[i].load(std::sync::atomic::Ordering::Relaxed));
    (v(0), v(1))
}

/// F8 marks with `ds_debug_log`: a thread that watches the key (read only, nothing is sent).
#[cfg(windows)]
fn start_marker() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    let _ = std::thread::Builder::new().name("larp-ds-marker".into()).spawn(|| {
        let mut held = false;
        let mut n = 0u32;
        loop {
            // SAFETY: plain query of a virtual key (VK_F8).
            let now = unsafe { GetAsyncKeyState(0x77) } < 0;
            if now && !held && diag() {
                n += 1;
                let picture = larp_gpu::capture::snapshot().map(|f| format!("ds-{f}.png"));
                tracing::info!(mark = n, vehicle_class = ?larp_loader::vehicle_notch::vehicle(), ?picture, "DualSense diagnosis: MARK (F8)");
            }
            held = now;
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    });
}

/// With `ds_debug_log`: the title's rumble levels (motors and triggers) as they change, by more than 0.05
/// or to or from rest.
pub(super) fn diag_rumble(levels: [f32; 4]) {
    if !diag() {
        return;
    }
    static LAST: std::sync::Mutex<[f32; 4]> = std::sync::Mutex::new([0.0; 4]);
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let moved = levels.iter().zip(last.iter()).any(|(&a, &b)| (a - b).abs() > 0.05 || ((a == 0.0) != (b == 0.0)));
    if !moved {
        return;
    }
    *last = levels;
    tracing::info!(
        low = levels[0],
        high = levels[1],
        left_trigger = levels[2],
        right_trigger = levels[3],
        vehicle_class = ?larp_loader::vehicle_notch::vehicle(),
        "DualSense diagnosis: the title's rumble"
    );
}

/// With `ds_debug_log` (StrangerIX): every quarter second at most, a line with where the player is (screen,
/// vehicle class), how far each trigger is pulled, the effect bytes each trigger was sent and the motors,
/// when any of these moved or a trigger is held (then each second); and with `ds_debug_pictures` (or
/// `LARP_CAPTURE=<folder>`) a small picture of the screen (`ds-<frame>.png`, named in the line) when the
/// place changes, when the effects change on foot (a weapon drawn; at most each 4 s) and every 12 s in play.
pub(super) fn diag_state(pulls: (f32, f32), sent: Triggers, motors: (u16, u16)) {
    use std::time::{Duration, Instant};
    struct Seen {
        at: Instant,
        logged: Instant,
        place: String,
        pulls: (u8, u8),
        sent: Triggers,
        motors: (u8, u8),
        snap: Instant,
        effect_snap: Instant,
    }
    static SEEN: std::sync::Mutex<Option<Seen>> = std::sync::Mutex::new(None);
    if !diag() {
        return;
    }
    let now = Instant::now();
    let mut guard = SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let long_ago = now.checked_sub(Duration::from_secs(60)).unwrap_or(now);
    let seen = guard.get_or_insert_with(|| Seen {
        at: long_ago,
        logged: long_ago,
        place: String::new(),
        pulls: (0, 0),
        sent: Triggers::default(),
        motors: (0, 0),
        snap: long_ago,
        effect_snap: long_ago,
    });
    if now.duration_since(seen.at) < Duration::from_millis(250) {
        return;
    }
    seen.at = now;
    let screen = *WHY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let vehicle = larp_loader::vehicle_notch::vehicle();
    let place = match (screen, vehicle) {
        (Some(s), _) => format!("menu:{s}"),
        (None, Some(c)) => format!("vehicle:{c}"),
        (None, None) => "foot".to_owned(),
    };
    // In tenths, so the line moves only on a real change.
    let tenths = |v: f32| (v.clamp(0.0, 1.0) * 10.0).round() as u8;
    let pulls = (tenths(pulls.0), tenths(pulls.1));
    let motors = ((u32::from(motors.0) * 10 / 65535) as u8, (u32::from(motors.1) * 10 / 65535) as u8);
    let moved_place = place != seen.place;
    let changed = moved_place || pulls != seen.pulls || sent != seen.sent || motors != seen.motors;
    let held = pulls.0 > 0 || pulls.1 > 0;
    if !changed && !(held && now.duration_since(seen.logged) >= Duration::from_secs(1)) {
        return;
    }
    let reason = if moved_place {
        Some("place")
    } else if screen.is_none() && vehicle.is_none() && sent != seen.sent && now.duration_since(seen.effect_snap) >= Duration::from_secs(4) {
        seen.effect_snap = now;
        Some("effect")
    } else if screen.is_none() && now.duration_since(seen.snap) >= Duration::from_secs(12) {
        Some("every 12 s")
    } else {
        None
    };
    let picture = reason.and_then(|_| larp_gpu::capture::snapshot());
    if picture.is_some() {
        seen.snap = now;
    }
    let hex = |b: &[u8; 11]| b[..7].iter().map(|x| format!("{x:02x}")).collect::<String>();
    tracing::info!(
        place = place.as_str(),
        l2 = pulls.0,
        r2 = pulls.1,
        l2_fx = hex(&sent.left).as_str(),
        r2_fx = hex(&sent.right).as_str(),
        motors = format_args!("{}/{}", motors.0, motors.1),
        picture = ?picture.map(|f| format!("ds-{f}.png")),
        why = reason.unwrap_or(""),
        "DualSense diagnosis: state"
    );
    seen.logged = now;
    seen.place = place;
    seen.pulls = pulls;
    seen.sent = sent;
    seen.motors = motors;
}

/// The D-pad hat (low nibble of the first button byte): 0 up, clockwise in
/// eighths, 8 and above centred.
fn hat(value: u8) -> u32 {
    match value & 0xF {
        0 => UP,
        1 => UP | RIGHT,
        2 => RIGHT,
        3 => RIGHT | DOWN,
        4 => DOWN,
        5 => DOWN | LEFT,
        6 => LEFT,
        7 => LEFT | UP,
        _ => 0,
    }
}

/// Face buttons in the first button byte, the rest in the second and third
/// (the PS button and the mute button have no console pad button). Both pads
/// lay the three bytes out alike; the DualShock 4's Share is the
/// DualSense's Create.
const BUTTONS: [(usize, u8, u32); 11] = [
    (0, 0x10, X), // square
    (0, 0x20, A), // cross
    (0, 0x40, B), // circle
    (0, 0x80, Y), // triangle
    (1, 0x01, LEFT_SHOULDER),
    (1, 0x02, RIGHT_SHOULDER),
    (1, 0x10, VIEW), // create
    (1, 0x20, MENU), // options
    (1, 0x40, LEFT_STICK),
    (1, 0x80, RIGHT_STICK),
    (2, 0x02, VIEW), // touchpad click
];

/// The pad in one input report, `None` for a report of another kind.
/// `bluetooth`: the pad is connected over Bluetooth, where the DualSense's
/// full report is 0x31 (one byte further in) and 0x01 is the short report
/// the pad sends before it was asked for the full one. The DualShock 4's
/// 0x01 is the same report over USB and Bluetooth (buttons before the
/// triggers, as in the DualSense's short one), and its full Bluetooth report
/// 0x11 is that two bytes further in; 0x11 is never a USB report, so it
/// needs no transport.
pub(super) fn parse(pad: Sony, report: &[u8], bluetooth: bool) -> Option<PadState> {
    // Offsets of the sticks (LX LY RX RY), the triggers (L2 R2) and the
    // three button bytes.
    let (sticks, triggers, buttons) = match (pad, report.first()?, bluetooth) {
        (Sony::DualSense, 0x01, false) => (1, 5, 8),
        (Sony::DualSense, 0x31, true) => (2, 6, 9),
        (Sony::DualSense, 0x01, true) => (1, 8, 5),
        (Sony::DualShock4, 0x01, _) => (1, 8, 5),
        (Sony::DualShock4, 0x11, _) => (3, 10, 7),
        _ => return None,
    };
    if report.len() < sticks + 4 || report.len() < triggers + 2 || report.len() < buttons + 3 {
        return None;
    }
    let bytes = &report[buttons..buttons + 3];
    // 0 to 255 with 128 centred; down is positive on the pad, up here.
    let axis = |v: u8| ((f32::from(v) - 127.5) / 127.5).clamp(-1.0, 1.0);
    Some(PadState {
        buttons: BUTTONS
            .iter()
            .filter(|&&(byte, mask, _)| bytes[byte] & mask != 0)
            .fold(hat(bytes[0]), |all, &(_, _, bit)| all | bit),
        left_trigger: f32::from(report[triggers]) / 255.0,
        right_trigger: f32::from(report[triggers + 1]) / 255.0,
        left_x: axis(report[sticks]),
        left_y: -axis(report[sticks + 1]),
        right_x: axis(report[sticks + 2]),
        right_y: -axis(report[sticks + 3]),
    })
}

/// The Bluetooth address in a pairing feature report (0x09, the address at
/// 1..7 on both transports), `None` when it is too short or all zeros.
fn mac(pairing: &[u8]) -> Option<[u8; 6]> {
    let mac: [u8; 6] = pairing.get(1..7)?.try_into().ok()?;
    (mac != [0; 6]).then_some(mac)
}

/// The Bluetooth address in the serial number Windows gives a Bluetooth HID
/// device (twelve hex digits, the first byte first as the address is
/// written; separators allowed), in the pairing report's order (last byte
/// first), `None` for anything else. A DualShock 4 on Bluetooth has no
/// pairing report to ask, and without the address its USB twin is not
/// recognised: only that is lost when this reads nothing.
fn serial_mac(serial: &str) -> Option<[u8; 6]> {
    let digits: Vec<u8> = serial
        .bytes()
        .filter(|c| !matches!(c, b':' | b'-'))
        .map(|c| char::from(c).to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    if digits.len() != 12 {
        return None;
    }
    let mut mac = [0u8; 6];
    // Last byte first.
    for (byte, pair) in mac.iter_mut().rev().zip(digits.chunks(2)) {
        *byte = pair[0] << 4 | pair[1];
    }
    (mac != [0; 6]).then_some(mac)
}

/// The DualShock 4 adapter's report while no pad is paired with it: bit 2
/// of byte 31 of its 64-byte USB report, which a pad (wired or through the
/// adapter) leaves clear (as Linux's `hid-sony` reads it).
fn dongle_empty(report: &[u8]) -> bool {
    report.len() >= 64 && report[0] == 0x01 && report[31] & 0x04 != 0
}

/// The DualSense effects for `SDL_SendGamepadEffect` (SDL's `DS5EffectsState_t`, the part of the
/// output report after its id): the trigger effects with their enable bits, nothing else, so
/// SDL's own rumble and light bar stay as SDL set them.
pub(super) fn sdl_effect(triggers: Triggers) -> [u8; 32] {
    let mut e = [0u8; 32];
    if triggers.right[0] != 0 {
        e[0] |= 0x04;
        e[10..21].copy_from_slice(&triggers.right);
    }
    if triggers.left[0] != 0 {
        e[0] |= 0x08;
        e[21..32].copy_from_slice(&triggers.left);
    }
    e
}

/// CRC-32 (IEEE) as Sony's Bluetooth output reports carry it.
pub(super) fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for byte in parts.iter().flat_map(|p| p.iter()) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// The output report that sets the motors (`low` the left, heavy one;
/// `high` the right, light one) and, on a DualSense, the adaptive-trigger
/// effects in `triggers`. Over Bluetooth the report is 78 bytes ending in
/// its CRC (seeded with 0xA2, the HID output header). Windows takes a write
/// as long as the device's longest output report (`length`, 547 bytes for
/// these pads over Bluetooth), so the report is padded with zeros to that
/// after the CRC, which stays at 74.
#[cfg(test)]
pub(super) fn rumble_report(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
) -> Vec<u8> {
    rumble_report_with_lightbar(pad, bluetooth, length, low, high, triggers, None)
}

pub(super) fn rumble_report_with_lightbar(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
) -> Vec<u8> {
    let (low, high) = ((low >> 8) as u8, (high >> 8) as u8);
    let min_usb = if pad == Sony::DualSense && lightbar.is_some() {
        48
    } else {
        32
    };
    let mut r = vec![0u8; if bluetooth { 78 } else { length.max(min_usb) }];
    // Where the part both transports share (flags, then the motors) starts.
    let common = match (pad, bluetooth) {
        (Sony::DualSense, false) => {
            r[0] = 0x02;
            1
        }
        (Sony::DualSense, true) => {
            r[0] = 0x31;
            r[1] = 0x00; // sequence 0
            r[2] = 0x10; // the tag Sony's driver sends
            3
        }
        (Sony::DualShock4, false) => {
            r[0] = 0x05;
            1
        }
        (Sony::DualShock4, true) => {
            r[0] = 0x11;
            r[1] = 0xC0; // a HID report, with a CRC
            3
        }
    };
    // DualSense: compatible vibration and haptics select while a motor runs,
    // plus the triggers that carry an effect. The haptics select (0x02) puts
    // the actuators on the motors' emulation and mutes the audio haptics
    // (USB's audio device, Bluetooth's haptics reports): with both motors
    // still it is left off, as SDL does, so the haptics play again and the
    // emulation stops. DualShock 4: the motors (its light bar below).
    r[common] = match pad {
        Sony::DualSense if low != 0 || high != 0 => 0x03,
        Sony::DualSense => 0x00,
        Sony::DualShock4 => 0x01,
    };
    let motors = match pad {
        Sony::DualSense => common + 2,
        Sony::DualShock4 => common + 3,
    };
    r[motors] = high;
    r[motors + 1] = low;
    if pad == Sony::DualSense {
        if triggers.right[0] != 0 {
            r[common] |= 0x04;
            r[common + 10..common + 21].copy_from_slice(&triggers.right);
        }
        if triggers.left[0] != 0 {
            r[common] |= 0x08;
            r[common + 21..common + 32].copy_from_slice(&triggers.left);
        }
        if let Some([red, green, blue]) = lightbar
            && r.len() > common + 46
        {
            // DS_OUTPUT_VALID_FLAG1_LIGHTBAR_CONTROL_ENABLE (0x04)
            r[common + 1] |= 0x04;
            r[common + 38] |= 0x02; // lightbar setup enable
            r[common + 41] = 0x02; // enable LEDs immediately
            r[common + 44] = red;
            r[common + 45] = green;
            r[common + 46] = blue;
            // DS_OUTPUT_VALID_FLAG1_PLAYER_INDICATOR_CONTROL_ENABLE (0x10): the
            // first player's light (the middle one, 0x04; 0x20 at once, not
            // faded), as SDL and the PS5 show it.
            r[common + 1] |= 0x10;
            r[common + 43] = 0x04 | 0x20;
        }
    }
    // DualShock 4: the light bar's flag, then its colour after the motors (as Linux's hid-playstation).
    if pad == Sony::DualShock4
        && let Some([red, green, blue]) = lightbar
    {
        r[common] |= 0x02;
        r[common + 5] = red;
        r[common + 6] = green;
        r[common + 7] = blue;
    }
    if bluetooth {
        let crc = crc32(&[&[0xA2], &r[..74]]);
        r[74..].copy_from_slice(&crc.to_le_bytes());
        r.resize(length.max(78), 0);
    }
    r
}

#[cfg(windows)]
pub(super) use host::{hid_paths, pads, rumble};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Off,
    Auto,
    Both,
}

/// `LARP_DS_HID` (on by default since 1.3; `0` / `off` gives these pads back to SDL): a DualSense or
/// DualShock 4 is read and driven by larp's own HID reader even with SDL3.dll there (SDL keeps every
/// other pad and leaves these alone), so the pad gets our own output report (motors at their full
/// range with the legacy rumble emulation, trigger effects, light bar, player light) as when SDL3.dll
/// is missing. Nothing with `LARP_DUALSENSE=0`.
#[cfg(windows)]
pub(super) fn hid_first() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        parse_hid_first(std::env::var("LARP_DS_HID").ok().as_deref()) && mode() != Mode::Off
    });
    *ON
}

fn parse_hid_first(given: Option<&str>) -> bool {
    let off = |v: &str| {
        v == "0" || ["off", "false", "no"].iter().any(|w| v.eq_ignore_ascii_case(w))
    };
    given.map(str::trim).is_none_or(|v| !off(v))
}

/// `LARP_DUALSENSE`, named before the DualShock 4 was read and kept for
/// both: 0 reads no PlayStation pad, 1 reads them beside XInput's pads, and
/// anything else only while XInput lists none.
#[cfg(windows)]
pub(super) fn mode() -> Mode {
    static MODE: std::sync::LazyLock<Mode> =
        std::sync::LazyLock::new(|| match std::env::var("LARP_DUALSENSE").as_deref() {
            Ok("0") => Mode::Off,
            Ok("1") => Mode::Both,
            _ => Mode::Auto,
        });
    *MODE
}

/// Whether a PlayStation pad (DualSense, DualSense Edge or DualShock 4) is
/// connected, read from the HID device paths alone, without opening one:
/// the runner draws PlayStation prompts at the start when it is (unless
/// `LARP_PROMPTS=xbox`).
/// None with `LARP_DUALSENSE=0`, which reads no PlayStation pad.
#[cfg(windows)]
pub(super) fn present() -> bool {
    mode() != Mode::Off
        && super::hidwatch::paths(std::time::Duration::from_secs(1))
            .iter()
            .any(|path| in_path(&String::from_utf16_lossy(path)).is_some())
}

/// The PlayStation pad a HID device path names by its vendor and product
/// id: `vid_054c&pid_0ce6` on USB, `vid&0002054c_pid&0ce6` on Bluetooth.
pub(super) fn in_path(path: &str) -> Option<Sony> {
    let path = path.to_ascii_lowercase();
    let hex = |key: &str| -> Option<u16> {
        let at = path.find(key)? + key.len();
        u16::from_str_radix(path.get(at..at + 4)?, 16).ok()
    };
    let vendor = hex("vid_").or_else(|| hex("vid&0002"))?;
    let product = hex("pid_").or_else(|| hex("pid&"))?;
    Sony::of(vendor, product)
}

#[cfg(windows)]
mod host {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{LazyLock, Mutex, PoisonError};
    use std::time::Duration;

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    };
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData,
        HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid, HidD_GetPreparsedData,
        HidD_GetSerialNumberString, HidP_GetCaps,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
    };
    use windows_sys::Win32::System::Threading::CreateEventW;

    use super::{
        DONGLE, PadState, RELEASING, SONY, Sony, Triggers, dongle_empty, effect_off, lightbar, mac,
        parse, resolve_trigger_transition, rumble_report_with_lightbar, serial_mac, triggers,
    };

    /// How often to look for newly connected pads, for the first 30 s after the start or a HID device
    /// coming or going; then every 30 s, and at once when Windows says a HID device came or went
    /// ([`super::super::hidwatch`]).
    const SCAN: Duration = Duration::from_secs(2);

    /// A pad in full-report mode sends reports all the time (hundreds a
    /// second); this long without one and we ask it whether it is still
    /// there. Over Bluetooth Windows can keep the device after the pad is
    /// switched off or out of range, and a read then waits for ever.
    const QUIET_MS: u32 = 500;

    /// The longest a reader waits for a rumble report to go out before it
    /// gives up on it and reads on.
    const WRITE_MS: u32 = 100;

    struct Pad {
        /// This connection's: a pad that reconnects gets a new one.
        id: u64,
        path: Vec<u16>,
        /// The pad's Bluetooth address, the same over USB and Bluetooth:
        /// one pad seen through both is opened once.
        mac: Option<[u8; 6]>,
        /// `None` until the first report, and while the pad is silent.
        state: Option<PadState>,
        /// The motor speeds (low, high) the title asked for last; the
        /// reader sends them when they change.
        rumble: (u16, u16),
        /// The reader sent the release ([`super::release`]).
        released: bool,
        kind: Sony,
    }

    /// The open pads, in the order they were found.
    static PADS: Mutex<Vec<Pad>> = Mutex::new(Vec::new());

    fn lock() -> std::sync::MutexGuard<'static, Vec<Pad>> {
        PADS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells [`super::opened`] which PlayStation pads are open now, after one came or went (#239).
    fn opened_now() {
        let (dualsense, dualshock) = {
            let pads = lock();
            let has = |kind| pads.iter().any(|pad| pad.kind == kind);
            (has(Sony::DualSense), has(Sony::DualShock4))
        };
        super::opened(super::Reader::Hid, dualsense, dualshock);
    }

    /// Paths found to be a pad already open over its other transport, with
    /// its address: not opened again on every scan (two feature reports
    /// and a log line each time) while that pad stays open.
    static TWINS: Mutex<Vec<(Vec<u16>, [u8; 6])>> = Mutex::new(Vec::new());

    /// The open pads' latest states with their connection ids, oldest
    /// connection first, without the pads that are silent or yet to report;
    /// the first call starts looking for them.
    pub(in super::super) fn pads() -> Vec<(u64, PadState)> {
        static STARTED: LazyLock<()> = LazyLock::new(|| {
            std::thread::spawn(|| {
                use super::super::hidwatch;
                let mut since = std::time::Instant::now();
                loop {
                    let seen = hidwatch::changes();
                    scan();
                    if hidwatch::wait(seen, hidwatch::pace(SCAN, since.elapsed())) {
                        since = std::time::Instant::now();
                    }
                }
            });
        });
        LazyLock::force(&STARTED);
        lock()
            .iter()
            .filter_map(|pad| Some((pad.id, pad.state?)))
            .collect()
    }

    /// Waits up to `most` for every open pad's reader to send the release
    /// (each sends it with its next report, a few ms apart while the pad reports).
    pub(super) fn wait_released(most: Duration) {
        let end = std::time::Instant::now() + most;
        while lock().iter().any(|pad| !pad.released) && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Asks pad `id` (a connection id from [`pads`]) to run its motors at
    /// these speeds; its reader sends them with the next report. A pad that
    /// went away is ignored.
    pub(in super::super) fn rumble(id: u64, low: u16, high: u16) {
        if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
            pad.rumble = (low, high);
        }
    }

    /// Windows sizes each report buffer for its top-level HID collection.
    /// The calibration and pairing reports use the same feature buffer; an
    /// output report is written as long as `output`, 0 when the pad
    /// declares none (then it does not rumble).
    struct Reports {
        input: Vec<u8>,
        feature: Vec<u8>,
        output: usize,
    }

    impl Reports {
        fn for_device(handle: HANDLE) -> Option<Self> {
            let mut data = 0;
            // SAFETY: the device is open and the output is writable.
            if !unsafe { HidD_GetPreparsedData(handle, &mut data) } {
                return None;
            }
            let mut caps = HIDP_CAPS::default();
            // SAFETY: `data` was obtained above and is released after its last use.
            let status = unsafe { HidP_GetCaps(data, &mut caps) };
            unsafe { HidD_FreePreparsedData(data) };
            if status != HIDP_STATUS_SUCCESS
                || caps.InputReportByteLength == 0
                || caps.FeatureReportByteLength == 0
            {
                return None;
            }
            Some(Self {
                input: vec![0; usize::from(caps.InputReportByteLength)],
                feature: vec![0; usize::from(caps.FeatureReportByteLength)],
                output: usize::from(caps.OutputReportByteLength),
            })
        }
    }

    /// Feature report `id` into `buffer` (its first byte), `false` when the
    /// pad did not answer. A round trip to the pad, so over Bluetooth it also
    /// tells whether the pad is still there.
    fn feature(handle: HANDLE, id: u8, buffer: &mut [u8]) -> bool {
        buffer.fill(0);
        buffer[0] = id;
        // SAFETY: the buffer is as long as we say.
        unsafe { HidD_GetFeature(handle, buffer.as_mut_ptr().cast(), buffer.len() as u32) }
    }

    /// Asks for the calibration report: it switches a pad on Bluetooth to
    /// full reports (DualSense 0x31, DualShock 4 0x11), again after it
    /// reconnected; over USB it changes nothing. `false` when the pad did
    /// not answer.
    fn full_reports(handle: HANDLE, pad: Sony, buffer: &mut [u8]) -> bool {
        feature(handle, pad.full_reports_feature(), buffer)
    }

    /// The pad's Bluetooth address, `None` when it does not tell: from its
    /// pairing report, or for a DualShock 4 on Bluetooth (no pairing report
    /// there) from the serial number Windows gives the device.
    fn address(handle: HANDLE, pad: Sony, bluetooth: bool, buffer: &mut [u8]) -> Option<[u8; 6]> {
        if pad == Sony::DualShock4 && bluetooth {
            let mut serial = [0u16; 128];
            // SAFETY: the buffer is as long as we say, in bytes.
            let ok = unsafe {
                HidD_GetSerialNumberString(
                    handle,
                    serial.as_mut_ptr().cast(),
                    size_of_val(&serial) as u32,
                )
            };
            let end = serial.iter().position(|&c| c == 0).unwrap_or(serial.len());
            return ok
                .then(|| serial_mac(&String::from_utf16_lossy(&serial[..end])))
                .flatten();
        }
        feature(handle, pad.pairing_feature(), buffer)
            .then(|| mac(buffer))
            .flatten()
    }

    /// Writes one output report, waiting at most [`WRITE_MS`] for it;
    /// `false` when it did not go out (the reader then notices a pad that
    /// went away on its own).
    fn write(handle: HANDLE, event: HANDLE, report: &[u8]) -> bool {
        // SAFETY: plain data; only the event is set.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;
        let mut put = 0;
        // SAFETY: the report and `overlapped` outlive the write: every way
        // out below waits for it to end first.
        let started = unsafe {
            WriteFile(
                handle,
                report.as_ptr(),
                report.len() as u32,
                std::ptr::null_mut(),
                &mut overlapped,
            )
        };
        // SAFETY: plain query.
        if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
            return false;
        }
        // SAFETY: the write started above.
        if unsafe { GetOverlappedResultEx(handle, &overlapped, &mut put, WRITE_MS, 0) } != 0 {
            return true;
        }
        // SAFETY: cancel the write and wait for it to end, so nothing reads
        // the report once we return.
        unsafe {
            CancelIoEx(handle, &overlapped);
            GetOverlappedResult(handle, &overlapped, &mut put, 1);
        }
        false
    }

    /// Opens the pads not open yet, each with a reader thread.
    fn scan() {
        // The list the other scans share ([`super::super::hidwatch::paths`]): one enumeration at a time.
        let paths = super::super::hidwatch::paths(Duration::from_secs(1));
        {
            let pads = lock();
            // A twin whose pad went away is opened again: over USB, say,
            // after the Bluetooth link dropped with the cable still in.
            TWINS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(path, mac)| {
                    paths.contains(path) && pads.iter().any(|pad| pad.mac == Some(*mac))
                });
        }
        for path in paths.iter().cloned() {
            // Cheap filter before opening anything: Sony's vendor id is in
            // the path, as `vid_054c` (USB) or `vid&0002054c` (Bluetooth).
            let lower = String::from_utf16_lossy(&path).to_ascii_lowercase();
            if !lower.contains("054c") {
                continue;
            }
            if lock().iter().any(|pad| pad.path == path)
                || TWINS
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .iter()
                    .any(|(twin, _)| *twin == path)
            {
                continue;
            }
            let Some((handle, mut reports, pad, dongle)) = open(&path) else {
                continue;
            };
            // The Bluetooth HID service in the path; reports longer than USB's
            // 64 bytes are Bluetooth's too.
            let bluetooth = lower.contains("{00001124-") || reports.input.len() > 64;
            let link = Link {
                pad,
                dongle,
                bluetooth,
            };
            let name = pad.name();
            // A paired pad that is switched off can still be listed over
            // Bluetooth, and the DualShock 4 adapter without a pad: it does
            // not answer.
            if !full_reports(handle, pad, &mut reports.feature) {
                tracing::debug!(path = %lower, pad = name, "PlayStation pad listed but not answering");
                // SAFETY: just opened, nothing else has it.
                unsafe { CloseHandle(handle) };
                continue;
            }
            let mac = address(handle, pad, bluetooth, &mut reports.feature);
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let id = {
                let mut pads = lock();
                let twin = mac.is_some() && pads.iter().any(|pad| pad.mac == mac);
                (!twin).then(|| {
                    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                    pads.push(Pad {
                        id,
                        path: path.clone(),
                        mac,
                        state: None,
                        rumble: (0, 0),
                        released: false,
                        kind: pad,
                    });
                    id
                })
            };
            let Some(id) = id else {
                tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad already open over the other transport");
                if let Some(mac) = mac {
                    TWINS
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((path, mac));
                }
                // SAFETY: just opened, nothing else has it.
                unsafe { CloseHandle(handle) };
                continue;
            };
            tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad connected");
            opened_now();
            let raw = handle as usize;
            if let Err(error) = std::thread::Builder::new()
                .name("PlayStation pad reader".into())
                .spawn(move || read(raw as HANDLE, id, link, reports))
            {
                lock().retain(|pad| pad.id != id);
                opened_now();
                // SAFETY: just opened, and no reader has it.
                unsafe { CloseHandle(handle) };
                tracing::warn!(%error, "could not start a PlayStation pad reader");
            }
        }
    }

    /// What a reader needs to know about its pad.
    #[derive(Clone, Copy)]
    struct Link {
        pad: Sony,
        /// The DualShock 4 adapter, which reports while no pad is paired.
        dongle: bool,
        bluetooth: bool,
    }

    /// Reads reports until the pad goes away, then forgets it. Between
    /// reports it sends the pad the motor speeds the title asked for, when
    /// they changed: here rather than on the title's thread, which a write
    /// to a pad that went quiet would hold up.
    fn read(handle: HANDLE, id: u64, link: Link, mut reports: Reports) {
        let Link {
            pad: kind,
            dongle,
            bluetooth,
        } = link;
        // Sets the state, and tells the motor speeds the title wants.
        let set = |state: Option<PadState>| {
            lock().iter_mut().find(|pad| pad.id == id).map(|pad| {
                pad.state = state;
                if RELEASING.load(Ordering::Acquire) { (0, 0) } else { pad.rumble }
            })
        };
        // SAFETY: unnamed manual-reset events; no security attributes.
        let (event, wrote) = unsafe {
            (
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
            )
        };
        // The speeds and effects the pad was sent last (a new connection's
        // motors are still) and the ones the title wants.
        let (mut sent, mut wanted) = ((0, 0), (0, 0));
        let mut sent_triggers = Triggers::default();
        let mut sent_lightbar = None;
        let mut write_failed = false;
        let mut send_log = super::SendLog::default();
        // How far L2 and R2 are pulled (the diagnosis).
        let mut pulls = (0f32, 0f32);
        // Clear any leftover adaptive-trigger resistance from a previous
        // session before the title sets new effects (#1285).
        release_adaptive_triggers(handle, wrote, kind, bluetooth, reports.output);
        let why = 'pad: loop {
            if event.is_null() {
                break 'pad "no event";
            }
            // Released already: nothing more goes to the pad (it marks itself released).
            if RELEASING.load(Ordering::Acquire)
                && sent == (0, 0)
                && sent_triggers == Triggers::default()
                && let Some(pad) = lock().iter_mut().find(|pad| pad.id == id)
            {
                pad.released = true;
            }
            let releasing = RELEASING.load(Ordering::Acquire);
            if releasing {
                wanted = (0, 0);
            }
            // A DualShock 4 has no adaptive triggers: none is ever sent it.
            let wanted_triggers = if kind == Sony::DualSense { triggers() } else { Triggers::default() };
            let lightbar = lightbar();
            let need_lightbar = lightbar.is_some() && lightbar != sent_lightbar;
            // The DualSense page's motor share and quiet menus, looked at every report.
            let speeds = super::motors(wanted);
            super::diag_state(pulls, wanted_triggers, speeds);
            if (speeds != sent || wanted_triggers != sent_triggers || need_lightbar)
                && reports.output > 0
                && !wrote.is_null()
            {
                let outgoing_triggers = resolve_trigger_transition(sent_triggers, wanted_triggers);
                sent = speeds;
                sent_triggers = wanted_triggers;
                sent_lightbar = lightbar;
                let report = rumble_report_with_lightbar(
                    kind,
                    bluetooth,
                    reports.output,
                    speeds.0,
                    speeds.1,
                    outgoing_triggers,
                    lightbar,
                );
                let ok = write(handle, wrote, &report);
                if kind == Sony::DualSense {
                    send_log.note(
                        if bluetooth { "HID (Bluetooth)" } else { "HID (USB)" },
                        super::enabled(),
                        super::carries_effect(outgoing_triggers),
                        Some(ok),
                        "",
                    );
                }
                if releasing && let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
                    pad.released = true;
                }
                if !ok && !write_failed {
                    write_failed = true;
                    tracing::info!(
                        pad = kind.name(),
                        bluetooth,
                        "a PlayStation pad rumble report did not go out"
                    );
                }
            }
            // SAFETY: plain data; only the event is set.
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            overlapped.hEvent = event;
            let mut got = 0;
            // SAFETY: the buffer and `overlapped` outlive the read: every way
            // out below waits for it to end first.
            let started = unsafe {
                ReadFile(
                    handle,
                    reports.input.as_mut_ptr(),
                    reports.input.len() as u32,
                    std::ptr::null_mut(),
                    &mut overlapped,
                )
            };
            // SAFETY: plain query.
            if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
                break 'pad "read failed";
            }
            loop {
                // SAFETY: the read started above.
                let done =
                    unsafe { GetOverlappedResultEx(handle, &overlapped, &mut got, QUIET_MS, 0) };
                if done != 0 {
                    if got == 0 {
                        break 'pad "read nothing";
                    }
                    break;
                }
                // SAFETY: plain query.
                if unsafe { GetLastError() } != WAIT_TIMEOUT {
                    break 'pad "read failed";
                }
                // Silent: whatever was held is not held any more, and the
                // pad may be gone without the read failing.
                set(None);
                if !full_reports(handle, kind, &mut reports.feature) {
                    // SAFETY: cancel the read and wait for it to end, so
                    // nothing writes into the input buffer once we return.
                    unsafe {
                        CancelIoEx(handle, &overlapped);
                        GetOverlappedResult(handle, &overlapped, &mut got, 1);
                    }
                    break 'pad "not answering";
                }
            }
            let report = &reports.input[..got as usize];
            // The adapter without a pad: nothing held, and no pad listed.
            let state = if dongle && dongle_empty(report) {
                Some(None)
            } else {
                parse(kind, report, bluetooth).map(Some)
            };
            if let Some(Some(pad)) = &state {
                pulls = (pad.left_trigger, pad.right_trigger);
                super::set_left_stick(pad.left_x, pad.left_y);
            }
            if let Some(state) = state
                && let Some(asked) = set(state)
            {
                wanted = asked;
            }
        };
        tracing::info!(
            why,
            pad = kind.name(),
            bluetooth,
            "PlayStation pad disconnected"
        );
        // Release adaptive triggers before closing the HID handle so resistance
        // does not stick until the pad is power-cycled (#1285).
        release_adaptive_triggers(handle, wrote, kind, bluetooth, reports.output);
        lock().retain(|pad| pad.id != id);
        opened_now();
        // SAFETY: ours, and nothing uses them any more.
        unsafe {
            for event in [event, wrote] {
                if !event.is_null() {
                    CloseHandle(event);
                }
            }
            CloseHandle(handle);
        }
    }

    /// Writes DualSense `effect_off` (mode `0x05`) on both triggers. No-op for
    /// DualShock 4 or when output reports / write event are unavailable.
    fn release_adaptive_triggers(
        handle: HANDLE,
        wrote: HANDLE,
        kind: Sony,
        bluetooth: bool,
        output_len: usize,
    ) {
        if kind != Sony::DualSense || output_len == 0 || wrote.is_null() {
            return;
        }
        let off = Triggers {
            left: effect_off(),
            right: effect_off(),
        };
        let report = rumble_report_with_lightbar(kind, bluetooth, output_len, 0, 0, off, None);
        if !write(handle, wrote, &report) {
            tracing::debug!(
                pad = kind.name(),
                bluetooth,
                "DualSense adaptive-trigger release report did not go out"
            );
        }
    }

    /// The pad at `path` opened for reading and writing, which pad it is and
    /// whether it is the DualShock 4 adapter; `None` when it is something
    /// else or cannot be opened.
    fn open(path: &[u16]) -> Option<(HANDLE, Reports, Sony, bool)> {
        let mut name = path.to_vec();
        name.push(0);
        // SAFETY: a terminated path; no security attributes or template.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut attributes = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        // SAFETY: an open device and room for its attributes.
        let ours = unsafe { HidD_GetAttributes(handle, &mut attributes) }
            .then(|| Sony::of(attributes.VendorID, attributes.ProductID))
            .flatten();
        if let Some(pad) = ours
            && let Some(reports) = Reports::for_device(handle)
        {
            let dongle = attributes.VendorID == SONY && attributes.ProductID == DONGLE;
            return Some((handle, reports, pad, dongle));
        }
        // SAFETY: just opened.
        unsafe { CloseHandle(handle) };
        None
    }

    /// The device paths of the HID devices present, without terminators
    /// (also [`super::super::generic`]'s scan).
    pub(in super::super) fn hid_paths() -> Vec<Vec<u16>> {
        let mut paths = Vec::new();
        // SAFETY: plain queries into buffers we own; the list is destroyed
        // before returning.
        unsafe {
            let mut guid = std::mem::zeroed();
            HidD_GetHidGuid(&mut guid);
            let set = SetupDiGetClassDevsW(
                &guid,
                std::ptr::null(),
                std::ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            );
            if set == INVALID_HANDLE_VALUE as isize {
                return paths;
            }
            for index in 0.. {
                let mut interface = SP_DEVICE_INTERFACE_DATA {
                    cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                    ..std::mem::zeroed()
                };
                if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, index, &mut interface)
                    == 0
                {
                    break;
                }
                let mut size = 0;
                SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &interface,
                    std::ptr::null_mut(),
                    0,
                    &mut size,
                    std::ptr::null_mut(),
                );
                if size == 0 {
                    continue;
                }
                // u64s keep the detail's alignment.
                let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
                let detail = buffer
                    .as_mut_ptr()
                    .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
                (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &interface,
                    detail,
                    size,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ) == 0
                {
                    continue;
                }
                let start = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
                let room = (size as usize
                    - std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath))
                    / 2;
                let wide = std::slice::from_raw_parts(start, room);
                let end = wide.iter().position(|&c| c == 0).unwrap_or(room);
                paths.push(wide[..end].to_vec());
            }
            SetupDiDestroyDeviceInfoList(set);
        }
        paths
    }
}

#[cfg(test)]
mod auto_tests {
    use super::{
        Reader, SendLog, Triggers, carries_effect, effect_off, has_dualsense, hooks_to_place, lightbar_for, open_bits,
        title_presets, triggers_on, zone_effect,
    };

    #[test]
    fn triggers_follow_the_dualsense_unless_a_value_is_given() {
        assert!(triggers_on(None, true));
        assert!(!triggers_on(None, false));
        assert!(!triggers_on(Some("0"), true));
        assert!(!triggers_on(Some("off"), true));
        assert!(triggers_on(Some("1"), false));
        assert!(triggers_on(Some("3"), false));
    }

    #[test]
    fn the_lightbar_follows_the_dualsense_unless_a_value_is_given() {
        // Unset with a PlayStation pad (DualSense or DualShock 4): the game's colours, magenta first.
        assert_eq!(lightbar_for(None, true), Some((title_presets::LIGHTBAR_MAGENTA, true)));
        assert_eq!(lightbar_for(None, false), None);
        assert_eq!(lightbar_for(Some("off"), true), None);
        assert_eq!(lightbar_for(Some("0"), true), None);
        // A colour given is fixed.
        assert_eq!(lightbar_for(Some("red"), false), Some((title_presets::LIGHTBAR_RED, false)));
        assert_eq!(lightbar_for(Some("#00FF00"), true), Some(([0, 255, 0], false)));
    }

    /// #239: the hooks are placed at the start whenever a pad connected later could turn them on, so a
    /// DualSense plugged in or woken after the start gets its effects; not when settings rule them out.
    #[test]
    fn hooks_are_placed_for_a_pad_that_connects_later() {
        // Nothing given, PlayStation pads read: apply hook and the notch/curve, in standby.
        assert_eq!(hooks_to_place(None, None, true), (true, true));
        // LARP_DUALSENSE=0 and nothing given: none.
        assert_eq!(hooks_to_place(None, None, false), (false, false));
        // Triggers off but the light bar following the game: the apply hook alone.
        assert_eq!(hooks_to_place(Some("0"), None, true), (true, false));
        // Both off, or a fixed colour (the pad reader sets it, no hook): none.
        assert_eq!(hooks_to_place(Some("0"), Some("off"), true), (false, false));
        assert_eq!(hooks_to_place(Some("0"), Some("red"), true), (false, false));
        // Triggers forced on: everything, whatever is connected.
        assert_eq!(hooks_to_place(Some("1"), Some("off"), false), (true, true));
    }

    /// Each reader's pads count on their own: a DualSense opened by either turns the triggers on, and they go
    /// off only once neither has one.
    #[test]
    fn a_dualsense_opened_later_by_either_reader_counts() {
        let open = open_bits(0, Reader::Hid, false, false);
        assert!(!has_dualsense(open));
        let open = open_bits(open, Reader::Hid, true, false);
        assert!(has_dualsense(open));
        assert!(triggers_on(None, has_dualsense(open)));
        let open = open_bits(open, Reader::Sdl, true, true);
        let open = open_bits(open, Reader::Hid, false, false);
        assert!(has_dualsense(open), "SDL still has one");
        let open = open_bits(open, Reader::Sdl, false, true);
        assert!(!has_dualsense(open), "a DualShock 4 alone has no triggers");
        assert_ne!(open, 0, "but it keeps the light bar");
        assert_eq!(open_bits(open, Reader::Sdl, false, false), 0);
    }

    /// The send log says the state once, then only when it changes; the first effect that reaches the pad once.
    #[test]
    fn the_send_log_speaks_once_and_on_change() {
        let mut log = SendLog::default();
        assert_eq!(log.changes(false, false, None), (true, false));
        assert_eq!(log.changes(false, false, None), (false, false));
        // A DualSense came: a release first, then an effect that went out.
        assert_eq!(log.changes(true, false, Some(true)), (true, false));
        assert_eq!(log.changes(true, true, Some(true)), (false, true));
        assert_eq!(log.changes(true, true, Some(true)), (false, false));
        // A write failed, then worked again.
        assert_eq!(log.changes(true, true, Some(false)), (true, false));
        assert_eq!(log.changes(true, true, Some(true)), (true, false));
    }

    #[test]
    fn a_release_is_not_an_effect() {
        let release = Triggers { left: effect_off(), right: [0; 11] };
        assert!(!carries_effect(release));
        assert!(!carries_effect(Triggers::default()));
        assert!(carries_effect(Triggers { left: effect_off(), right: zone_effect(0x21, 3, 0) }));
    }
}

#[cfg(test)]
mod tests {
    /// An effect the title keeps on one trigger leaves the other trigger
    /// to `SetRumble`'s level; a trigger with an effect of its own and no
    /// level keeps it.
    #[test]
    fn an_effect_on_one_trigger_leaves_the_other_to_its_level() {
        use super::{Triggers, per_trigger};
        let mut weapon = [0u8; 11];
        weapon[..4].copy_from_slice(&[0x25, 0x44, 0x00, 0x07]);
        let mut level = [0u8; 11];
        level[0] = 0x26;
        level[9] = 40;
        let built = Triggers { left: [0; 11], right: weapon };
        let levels = Triggers { left: level, right: [0; 11] };
        assert_eq!(per_trigger(built, levels), Triggers { left: level, right: weapon });
        assert_eq!(per_trigger(Triggers::default(), levels), levels, "no effect: the levels");
        assert_eq!(per_trigger(built, Triggers::default()), built, "no level: the effects");
    }

    /// The trigger rumble buzzes over a resistance the title holds on the same trigger (a gun's on R2, the
    /// light hold in a vehicle), and the resistance is back once the rumble stops; the title's own vibration
    /// still wins over the level.
    #[test]
    fn the_trigger_rumble_plays_over_a_held_resistance() {
        use super::{Triggers, effect_off, per_trigger, zone_effect};
        let weapon = zone_effect(0x25, 3, 0);
        let hold = zone_effect(0x21, 0, 0);
        let buzz = zone_effect(0x26, 4, 40);
        let own_buzz = zone_effect(0x26, 7, 30);
        let held = Triggers { left: hold, right: weapon };
        let rumble = Triggers { left: buzz, right: buzz };
        assert_eq!(per_trigger(held, rumble), rumble);
        assert_eq!(per_trigger(held, Triggers::default()), held);
        assert_eq!(per_trigger(Triggers { left: own_buzz, right: weapon }, rumble), Triggers { left: own_buzz, right: buzz });
        // A released trigger (0x05) gives way to the level too.
        assert_eq!(per_trigger(Triggers { left: effect_off(), right: [0; 11] }, rumble), rumble);
    }

    #[test]
    fn a_playstation_pad_is_found_by_its_device_path() {
        use super::{Sony, in_path};
        let usb = r"\\?\HID#VID_054C&PID_0CE6&MI_03#8&1a2b3c&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let bluetooth = r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#9&2b3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let edge = r"\\?\HID#VID_054C&PID_0DF2#7&aa&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let ds4 = r"\\?\HID#VID_054C&PID_09CC#7&bb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let xbox = r"\\?\HID#VID_045E&PID_0B13&IG_00#7&cc&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let sony_other = r"\\?\HID#VID_054C&PID_1234#7&dd&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(in_path(usb), Some(Sony::DualSense));
        assert_eq!(in_path(bluetooth), Some(Sony::DualSense));
        assert_eq!(in_path(edge), Some(Sony::DualSense));
        assert_eq!(in_path(ds4), Some(Sony::DualShock4));
        assert_eq!(in_path(xbox), None);
        assert_eq!(in_path(sony_other), None);
        // Sony headphones share the vendor id: not a pad.
        let headphones = r"\\?\hid#{0000111e-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0d58#a&2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(in_path(headphones), None);
        assert_eq!(in_path("no ids here"), None);
    }

    use super::*;

    #[test]
    fn the_pairing_report_holds_the_address() {
        let mut pairing = [0u8; 20];
        pairing[0] = 0x09;
        pairing[1..7].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(mac(&pairing), Some([1, 2, 3, 4, 5, 6]));
        // a pad that answered with nothing cannot be told apart
        assert_eq!(mac(&[0x09; 1]), None);
        assert_eq!(mac(&[0x09, 0, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn a_usb_report_reads_as_a_pad() {
        let mut report = [0u8; 64];
        report[0] = 0x01;
        report[1..5].copy_from_slice(&[0, 255, 128, 128]); // left stick: left, down
        report[5] = 255; // L2
        report[8] = 0x20 | 2; // cross, D-pad right
        report[9] = 0x20 | 0x01; // options, L1
        let pad = parse(Sony::DualSense, &report, false).unwrap();
        assert_eq!(pad.buttons, A | RIGHT | MENU | LEFT_SHOULDER);
        assert_eq!(
            (pad.left_x, pad.left_y, pad.left_trigger),
            (-1.0, -1.0, 1.0)
        );
        assert!(pad.right_x.abs() < 0.01 && pad.right_y.abs() < 0.01);
    }

    #[test]
    fn bluetooth_reports_read_one_byte_further_in() {
        let mut report = [0u8; 78];
        report[0] = 0x31;
        report[2..6].copy_from_slice(&[128, 0, 255, 128]); // left up, right right
        report[7] = 255; // R2
        report[9] = 0x80 | 8; // triangle, D-pad centred
        let pad = parse(Sony::DualSense, &report, true).unwrap();
        assert_eq!(pad.buttons, Y);
        assert_eq!(
            (pad.left_y, pad.right_x, pad.right_trigger),
            (1.0, 1.0, 1.0)
        );
        // the same bytes over USB are not a pad report
        assert_eq!(parse(Sony::DualSense, &report, false), None);
    }

    #[test]
    fn the_short_bluetooth_report_reads_too() {
        let mut report = [0u8; 78];
        report[0] = 0x01;
        report[1..5].copy_from_slice(&[128; 4]);
        report[5] = 0x40 | 4; // circle, D-pad down
        report[7] = 0x02; // touchpad click
        report[8] = 128; // L2 halfway
        let pad = parse(Sony::DualSense, &report, true).unwrap();
        assert_eq!(pad.buttons, B | DOWN | VIEW);
        assert!((pad.left_trigger - 0.5).abs() < 0.01);
    }

    // Ported from VIscosity's hid.rs tests (commit d8db7a0), adapted to
    // this reader: sticks centre at 127.5 here, so 128 reads as nearly 0.

    /// A DualSense USB report: sticks, triggers, counter, three button
    /// bytes, the rest zero.
    fn dualsense_usb(sticks: [u8; 4], triggers: [u8; 2], buttons: [u8; 3]) -> Vec<u8> {
        let mut r = vec![0u8; 64];
        r[0] = 0x01;
        r[1..5].copy_from_slice(&sticks);
        r[5..7].copy_from_slice(&triggers);
        r[8..11].copy_from_slice(&buttons);
        r
    }

    fn at_rest(v: f32) -> bool {
        v.abs() < 0.01
    }

    #[test]
    fn a_dualsense_on_usb_reads_as_a_console_pad() {
        // Cross, R1, Options, D-pad down-left; left stick fully up and
        // left, right stick at rest, L2 full.
        let r = dualsense_usb([0, 0, 128, 128], [255, 0], [0x20 | 5, 0x02 | 0x20, 0]);
        let pad = parse(Sony::DualSense, &r, false).unwrap();
        assert_eq!(pad.buttons, A | RIGHT_SHOULDER | MENU | DOWN | LEFT);
        assert_eq!((pad.left_x, pad.left_y), (-1.0, 1.0));
        assert!(at_rest(pad.right_x) && at_rest(pad.right_y));
        assert_eq!((pad.left_trigger, pad.right_trigger), (1.0, 0.0));
    }

    #[test]
    fn a_dualsense_on_bluetooth_reads_in_both_report_forms() {
        // The full report: the USB layout one byte later.
        let usb = dualsense_usb([255, 255, 0, 255], [0, 128], [0x80 | 8, 0x40, 0x02]);
        let mut full = vec![0x31, 0x00];
        full.extend(&usb[1..]);
        full.resize(78, 0);
        let pad = parse(Sony::DualSense, &full, true).unwrap();
        assert_eq!(pad, parse(Sony::DualSense, &usb, false).unwrap());
        assert_eq!(pad.buttons, Y | LEFT_STICK | VIEW);
        assert_eq!(
            (pad.left_x, pad.left_y, pad.right_x, pad.right_y),
            (1.0, -1.0, -1.0, -1.0)
        );
        // The short report before the full ones are asked for: buttons
        // before triggers.
        let short = [0x01, 128, 128, 128, 128, 0x10, 0x01, 0, 0, 255];
        let pad = parse(Sony::DualSense, &short, true).unwrap();
        assert_eq!(pad.buttons, X | UP | LEFT_SHOULDER);
        assert_eq!(pad.right_trigger, 1.0);
    }

    #[test]
    fn a_dualshock_4_reads_on_usb_and_bluetooth() {
        let mut usb = vec![0u8; 64];
        usb[0] = 0x01;
        usb[1..5].copy_from_slice(&[128, 128, 255, 0]);
        usb[5] = 0x40 | 2; // circle, D-pad right
        usb[6] = 0x10 | 0x80; // share, R3
        usb[7] = 0x02; // touchpad click
        usb[8] = 0;
        usb[9] = 255;
        let pad = parse(Sony::DualShock4, &usb, false).unwrap();
        assert_eq!(pad.buttons, B | RIGHT | VIEW | RIGHT_STICK);
        assert_eq!(
            (pad.right_x, pad.right_y, pad.right_trigger),
            (1.0, 1.0, 1.0)
        );
        assert!(at_rest(pad.left_x) && at_rest(pad.left_y) && pad.left_trigger == 0.0);
        // The same 0x01 report on Bluetooth, before the full ones: the 10
        // bytes the pad sends then.
        assert_eq!(parse(Sony::DualShock4, &usb[..10], true), Some(pad));
        // The full Bluetooth report: two bytes further in.
        let mut bt = vec![0x11, 0xC0, 0x00];
        bt.extend(&usb[1..]);
        bt.resize(547, 0);
        assert_eq!(parse(Sony::DualShock4, &bt, true), Some(pad));
        // Reports that are not input state, or too short.
        assert_eq!(parse(Sony::DualShock4, &[0x05, 0, 0], false), None);
        assert_eq!(parse(Sony::DualShock4, &usb[..9], false), None);
        assert_eq!(parse(Sony::DualSense, &[], false), None);
        // A DualShock 4 report is not a DualSense's, nor the other way.
        assert_eq!(parse(Sony::DualSense, &bt, true), None);
        assert_eq!(parse(Sony::DualShock4, &[0x31; 78], true), None);
    }

    #[test]
    fn the_adapter_without_a_pad_reads_as_no_pad() {
        let mut report = [0u8; 64];
        report[0] = 0x01;
        assert!(!dongle_empty(&report));
        report[31] = 0x04;
        assert!(dongle_empty(&report));
        // only the 64-byte USB report says so
        assert!(!dongle_empty(&report[..32]));
    }

    #[test]
    fn a_bluetooth_serial_number_holds_the_address_last_byte_first() {
        let pairing = Some([0x56, 0x34, 0x12, 0xEF, 0xCD, 0xAB]);
        assert_eq!(serial_mac("abcdef123456"), pairing);
        assert_eq!(serial_mac("AB:CD:EF:12:34:56"), pairing);
        assert_eq!(serial_mac("ab-cd-ef-12-34-56"), pairing);
        assert_eq!(serial_mac("000000000000"), None);
        assert_eq!(serial_mac("abcdef12345"), None);
        assert_eq!(serial_mac("abcdef1234567"), None);
        assert_eq!(serial_mac("Wireless Controller"), None);
        assert_eq!(serial_mac(""), None);
    }

    #[test]
    fn the_crc_is_ieee_crc_32() {
        assert_eq!(crc32(&[b"1234", b"56789"]), 0xCBF4_3926);
    }

    #[test]
    fn rumble_reports_put_the_motors_where_sony_reads_them() {
        let r = rumble_report(Sony::DualSense, false, 48, 0xFF00, 0x8000, Triggers::default());
        assert_eq!(r.len(), 48);
        assert_eq!(&r[..5], &[0x02, 0x03, 0x00, 0x80, 0xFF]);
        let r = rumble_report(Sony::DualShock4, false, 32, 0x1000, 0x2000, Triggers::default());
        assert_eq!(r.len(), 32);
        assert_eq!(&r[..6], &[0x05, 0x01, 0x00, 0x00, 0x20, 0x10]);
        // Over Bluetooth the CRC ends the 78-byte report however long the
        // write is.
        for pad in [Sony::DualSense, Sony::DualShock4] {
            for length in [78, 547] {
                let r = rumble_report(pad, true, length, 0xFFFF, 0, Triggers::default());
                assert_eq!(r.len(), length);
                let crc = crc32(&[&[0xA2], &r[..74]]);
                assert_eq!(&r[74..78], &crc.to_le_bytes());
                assert!(r[78..].iter().all(|&b| b == 0));
            }
        }
        let r = rumble_report(Sony::DualSense, true, 547, 0xFFFF, 0, Triggers::default());
        assert_eq!(&r[..7], &[0x31, 0x00, 0x10, 0x03, 0x00, 0x00, 0xFF]);
        let r = rumble_report(Sony::DualShock4, true, 547, 0xFFFF, 0, Triggers::default());
        assert_eq!(&r[..8], &[0x11, 0xC0, 0x00, 0x01, 0x00, 0x00, 0x00, 0xFF]);
    }

    #[test]
    fn dualsense_reports_carry_trigger_effects() {
        let triggers = Triggers {
            right: [0x06, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            left: [0x03, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20],
        };
        let r = rumble_report(Sony::DualSense, false, 48, 0, 0, triggers);
        // Motors still: no rumble emulation, so the audio haptics play.
        assert_eq!(r[1], 0x04 | 0x08);
        assert_eq!(&r[11..22], &triggers.right);
        assert_eq!(&r[22..33], &triggers.left);

        // Bluetooth moves the shared part three bytes in, so the effects do
        // too.
        let r = rumble_report(Sony::DualSense, true, 547, 0, 0, triggers);
        assert_eq!(r[3], 0x04 | 0x08);
        // A motor running: the emulation and the haptics select with them.
        let r = rumble_report(Sony::DualSense, true, 547, 0, 0x0100, triggers);
        assert_eq!(r[3], 0x03 | 0x04 | 0x08);
        assert_eq!(&r[13..24], &triggers.right);
        assert_eq!(&r[24..35], &triggers.left);

        // The DualShock 4 has no adaptive triggers; only the motors.
        let r = rumble_report(Sony::DualShock4, false, 32, 0, 0, triggers);
        assert_eq!(r[1], 0x01);
        assert!(r[2..].iter().all(|&b| b == 0));
    }

    #[test]
    fn hid_first_is_on_unless_turned_off() {
        assert!(super::parse_hid_first(None));
        assert!(super::parse_hid_first(Some("")));
        assert!(super::parse_hid_first(Some("1 ")));
        assert!(super::parse_hid_first(Some("on")));
        assert!(!super::parse_hid_first(Some("0")));
        assert!(!super::parse_hid_first(Some("0 ")));
        assert!(!super::parse_hid_first(Some("off")));
        assert!(!super::parse_hid_first(Some("FALSE")));
    }

    #[test]
    fn strength_reads_percent_and_defaults_to_full() {
        assert_eq!(super::parse_strength(None), 100);
        assert_eq!(super::parse_strength(Some("50%")), 50);
        assert_eq!(super::parse_strength(Some(" 25 ")), 25);
        assert_eq!(super::parse_strength(Some("200%")), 100);
        assert_eq!(super::parse_strength(Some("full")), 100);
    }

    #[test]
    fn the_rumble_boost_raises_the_motors_up_to_full() {
        use super::scale_motors;
        assert_eq!(scale_motors((10_000, 40_000), 1.0), (10_000, 40_000));
        assert_eq!(scale_motors((10_000, 40_000), 1.5), (15_000, 60_000));
        // Each motor at most full speed.
        assert_eq!(scale_motors((10_000, 40_000), 3.0), (30_000, u16::MAX));
        assert_eq!(scale_motors((u16::MAX, 0), 2.0), (u16::MAX, 0));
        assert_eq!(scale_motors((10_000, 40_000), 0.5), (5_000, 20_000));
    }

    #[test]
    fn sdl_effects_carry_only_the_triggers() {
        let weapon = [0x25, 0x44, 0, 7, 0, 0, 0, 0, 0, 0, 0];
        let e = super::sdl_effect(Triggers { left: effect_off(), right: weapon });
        assert_eq!(e[0], 0x04 | 0x08);
        assert_eq!(&e[10..21], &weapon);
        assert_eq!(&e[21..32], &effect_off());
        // No rumble, light bar or other enable bit: SDL's own stay.
        assert!(e[1..10].iter().all(|&b| b == 0));
        assert_eq!(super::sdl_effect(Triggers::default()), [0; 32]);
    }

    #[test]
    fn a_dualshock_4_report_carries_the_light_bar() {
        let colour = Some(title_presets::LIGHTBAR_MAGENTA);
        // USB: report 0x05, motors and light bar flags, the motors (light, heavy), then the colour.
        let usb = rumble_report_with_lightbar(Sony::DualShock4, false, 32, 0xFF00, 0x8000, Triggers::default(), colour);
        assert_eq!(usb.len(), 32);
        assert_eq!(&usb[..9], &[0x05, 0x03, 0, 0, 0x80, 0xFF, 0xF3, 0x30, 0xD9]);
        assert!(usb[9..].iter().all(|&b| b == 0));
        // Bluetooth: report 0x11 with its CRC flag, the same fields three bytes in, the CRC at 74.
        let bt = rumble_report_with_lightbar(Sony::DualShock4, true, 547, 0xFF00, 0x8000, Triggers::default(), colour);
        assert_eq!(&bt[..12], &[0x11, 0xC0, 0, 0x03, 0, 0, 0x80, 0xFF, 0xF3, 0x30, 0xD9, 0]);
        assert_eq!(bt[74..78], crc32(&[&[0xA2], &bt[..74]]).to_le_bytes());
        assert_eq!(bt.len(), 547);
        // No light bar asked: the motors' flag alone, the colour left as the pad has it.
        let plain = rumble_report_with_lightbar(Sony::DualShock4, false, 32, 0, 0, Triggers::default(), None);
        assert_eq!(&plain[..2], &[0x05, 0x01]);
        assert!(plain[6..9].iter().all(|&b| b == 0));
    }

    #[test]
    fn a_dualshock_4_gets_no_trigger_effects_and_no_ps5_rumble_split() {
        let weapon = Triggers { left: effect_off(), right: [0x25, 0x44, 0, 7, 0, 0, 0, 0, 0, 0, 0] };
        let r = rumble_report_with_lightbar(Sony::DualShock4, false, 32, 0x1234, 0xABCD, weapon, None);
        // The game's speeds as they are: heavy (low) at 5, light (high) at 4; nothing of the triggers.
        assert_eq!(&r[..6], &[0x05, 0x01, 0, 0, 0xAB, 0x12]);
        assert!(r[6..].iter().all(|&b| b == 0));
        assert!(!super::rumble_curve_on(true, false), "the PS5 split is the DualSense's");
        assert!(super::rumble_curve_on(true, true));
        assert!(!super::rumble_curve_on(false, true));
    }

    #[test]
    fn a_weak_trigger_level_is_no_effect() {
        // #875: every zone at force 0 would stay on the pad as resistance.
        assert_eq!(vibration(0.05), [0u8; 11]);
    }

    #[test]
    fn trigger_levels_use_the_vibration_form_and_release_cleanly() {
        let eff = vibration(1.0);
        assert_eq!(eff[0], 0x26);
        assert_eq!(&eff[1..3], &[0xFF, 0x03]);
        assert_eq!(&eff[3..7], &[0xFF, 0xFF, 0xFF, 0x3F]);
        assert_eq!(eff[9], 80);
        assert_eq!(vibration(0.0), [0u8; 11]);

        let active = Triggers {
            left: eff,
            right: [0u8; 11],
        };
        let released = resolve_trigger_transition(active, Triggers::default());
        assert_eq!(released.left, effect_off());
        assert_eq!(released.right, [0u8; 11]);
    }

    #[test]
    fn title_presets_encode_multi_position_and_lightbar() {
        let pistol = title_presets::resistance([1, 1, 1, 1, 1, 1, 1, 1, 2, 1]);
        assert_eq!(pistol[0], 0x21);
        assert_eq!(&pistol[1..3], &[0xFF, 0x03]);
        // Zone 8 has strength 2 (encoded 1), others have strength 1 (encoded 0).
        let packed = u32::from_le_bytes(pistol[3..7].try_into().unwrap());
        assert_eq!((packed >> (3 * 8)) & 0x7, 1);
        assert_eq!((packed >> (3 * 7)) & 0x7, 0);

        let brake = title_presets::resistance(title_presets::VEH_BRAKE_HEAVY);
        assert_eq!(brake[0], 0x21);
        // Zones 0..=2 disabled (0), zones 3..=9 enabled -> 0b11_1111_1000 = 0x03F8.
        assert_eq!(&brake[1..3], &[0xF8, 0x03]);

        let usb = rumble_report_with_lightbar(
            Sony::DualSense,
            false,
            48,
            0,
            0,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_MAGENTA),
        );
        assert_eq!(usb[2] & 0x04, 0x04);
        assert_eq!(&usb[45..48], &[0xF3, 0x30, 0xD9]);
        // The first player's light with it.
        assert_eq!(usb[2] & 0x10, 0x10);
        assert_eq!(usb[44], 0x24);
        assert_eq!(usb[1], 0x00);

        let bt = rumble_report_with_lightbar(
            Sony::DualSense,
            true,
            547,
            0,
            0,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_RED),
        );
        assert_eq!(bt[4] & 0x04, 0x04);
        assert_eq!(&bt[47..50], &[0xFF, 0x00, 0x00]);
    }

    #[test]
    fn sony_pads_are_known_by_vendor_and_product() {
        assert_eq!(Sony::of(0x054C, 0x0CE6), Some(Sony::DualSense));
        assert_eq!(Sony::of(0x054C, 0x0DF2), Some(Sony::DualSense));
        assert_eq!(Sony::of(0x054C, 0x05C4), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x09CC), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x0BA0), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x0268), None); // DualShock 3
        assert_eq!(Sony::of(0x045E, 0x0B12), None);
    }

    /// With a pad connected: sends the fixed test effect (feedback on the
    /// right trigger, a weapon stop on the left) for a few seconds. A pad that
    /// takes it is easy to tell from one that does not.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a pad: cargo test -p darner-hle connected_playstation_triggers -- --ignored --nocapture"]
    fn connected_playstation_triggers() {
        use std::time::{Duration, Instant};
        // `test_mode` is read once, and nothing else has asked yet.
        // SAFETY: this test runs by itself; no other thread reads the environment.
        unsafe { std::env::set_var("LARP_DS_TRIGGERS", "2") };
        let found = Instant::now();
        while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("sending the fixed trigger effect for 8 seconds");
        std::thread::sleep(Duration::from_secs(8));
    }

    /// With a pad connected: rumbles each PlayStation pad for a second, then
    /// prints every change of state for `LARP_PAD_SECONDS` (default 20).
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a pad: cargo test -p larp-hle connected_playstation_pads -- --ignored --nocapture"]
    fn connected_playstation_pads() {
        use std::time::{Duration, Instant};
        let found = Instant::now();
        while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let ids: Vec<u64> = pads().iter().map(|&(id, _)| id).collect();
        eprintln!("PlayStation pads: {ids:?}");
        for &id in &ids {
            rumble(id, 0xFFFF, 0x8000);
        }
        std::thread::sleep(Duration::from_secs(1));
        for &id in &ids {
            rumble(id, 0, 0);
        }
        let seconds = std::env::var("LARP_PAD_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(20);
        let end = Instant::now() + Duration::from_secs(seconds);
        let mut last = Vec::new();
        while Instant::now() < end {
            let now = pads();
            if now != last {
                for (id, pad) in &now {
                    eprintln!(
                        "pad {id}: buttons {:#06x} lt {:.2} rt {:.2} left ({:.2}, {:.2}) right ({:.2}, {:.2})",
                        pad.buttons,
                        pad.left_trigger,
                        pad.right_trigger,
                        pad.left_x,
                        pad.left_y,
                        pad.right_x,
                        pad.right_y
                    );
                }
                last = now;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

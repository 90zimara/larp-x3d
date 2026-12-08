//! `controls.ini`'s bindings for the keyboard and mouse pad (`mouse.rs`): which keys,
//! mouse buttons and wheel notches press which pad input, how, and in which situation.
//!
//! The defaults are the owner's keymap (`keymap.txt`, the `keymap.ini` of another larp
//! build's key mapper, preset 6), whole: the package ships it as `controls.ini`, and
//! without a file it is what runs. A user's `controls.ini` wins line by line.
//!
//! A line is `action = keys | how`: keys separated by commas (`Ctrl, C`), each a key
//! (A-Z, 0-9, F1-F24, Num0-Num9, Space, Shift, Ctrl, Alt, Tab, Enter, Esc, Backspace,
//! CapsLock, Up/Down/Left/Right, Insert, Delete, Home, End, PgUp, PgDn,
//! `; = , - . / ` [ \ ] '` or their names Semicolon .. Quote), a mouse button
//! (Mouse1-Mouse5), a wheel notch (WheelUp, WheelDown) or a combination with Shift,
//! Ctrl or Alt (`Shift+WheelUp`); nothing leaves the action unbound. How: `held` (the
//! pad input while the key is, the default), `tap` (a short press for each press of
//! the key; where the same key also has a `long` action, on a release before
//! `long_press_ms`), `long` (once held `long_press_ms`, 600, while it is) or `toggle`
//! (each press switches it on or off).
//!
//! Sections are situations ([`Ctx`]): [general] works in every one, under the
//! situation's own (a key the situation binds is the situation's). Lines before any
//! section (an older `controls.ini`) bind [general], [foot] and [menu]. A key bound in a
//! section leaves the defaults it had in that section. A trigger bound to keys alone
//! keeps its mouse button (RMB aims, LMB shoots) unless bound to another mouse button.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::{A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP, VIEW, X, Y};

/// The owner's keymap: the defaults, and the package's `controls.ini`.
pub(super) const KEYMAP: &str = include_str!("keymap.txt");

/// Virtual keys for a wheel notch (unassigned in Windows).
pub(super) const WHEEL_UP: u8 = 0x0E;
pub(super) const WHEEL_DOWN: u8 = 0x0F;
/// How long a `tap` (and a wheel notch) holds the pad input.
const TAP: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Held,
    Tap,
    Long,
    Toggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// The pad input an action presses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Out {
    Buttons(u32),
    LeftTrigger,
    RightTrigger,
    LeftStick(Dir),
    RightStick(Dir),
    /// The [minigame] section on or off (`mini_game`, a toggle).
    MiniGame,
    /// Known to the keymap; no pad input of this game is known for it yet.
    Nothing,
}

/// A situation: a section of the file. [`Ctx::Unknown`] is no section: the title's
/// state cannot be read (another build, the look hook not placed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Ctx {
    General,
    Foot,
    Aim,
    Vehicle,
    Phone,
    TabMenu,
    Aircraft,
    Bicycle,
    Swim,
    Parachute,
    Minigame,
    Menu,
    Unknown,
}

/// The sections, by their names in the file.
const SECTIONS: [(Ctx, &str); 12] = [
    (Ctx::General, "general"),
    (Ctx::Foot, "foot"),
    (Ctx::Aim, "aim"),
    (Ctx::Vehicle, "vehicle"),
    (Ctx::Phone, "phone"),
    (Ctx::TabMenu, "tab_menu"),
    (Ctx::Aircraft, "aircraft"),
    (Ctx::Bicycle, "bicycle"),
    (Ctx::Swim, "swim"),
    (Ctx::Parachute, "parachute"),
    (Ctx::Minigame, "minigame"),
    (Ctx::Menu, "menu"),
];

impl Ctx {
    pub(super) fn name(self) -> &'static str {
        SECTIONS.iter().find(|(c, _)| *c == self).map_or("unknown", |(_, n)| n)
    }

    /// The sections in play, first first: a key bound in one is not a later one's.
    fn layers(self) -> &'static [Ctx] {
        use Ctx::*;
        match self {
            General => &[General],
            Foot => &[Foot, General],
            Aim => &[Aim, Foot, General],
            Vehicle => &[Vehicle, General],
            Phone => &[Phone, General],
            TabMenu => &[TabMenu, General],
            Aircraft => &[Aircraft, General],
            Bicycle => &[Bicycle, General],
            Swim => &[Swim, General],
            Parachute => &[Parachute, General],
            Minigame => &[Minigame, General],
            Menu => &[Menu, General],
            // The title's state unread: on foot, the menus' keys where no other has them.
            Unknown => &[Foot, General, Menu],
        }
    }
}

/// What the mouse does in a situation ([mouse]'s `foot = camera` ..).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MouseMode {
    /// It turns the camera (the title's look 1:1, else the right stick).
    Camera,
    /// It points: the right stick (the weapon wheel).
    Point,
    /// The right stick, as a minigame's (`hold`).
    Hold,
}

/// An action: its names in the file (the first is the keymap's; the rest are other
/// builds' or older names for it) and what it presses.
struct Action {
    names: &'static [&'static str],
    out: Out,
}

const fn a(names: &'static [&'static str], out: Out) -> Action {
    Action { names, out }
}

use Out::{Buttons as P, LeftTrigger as LT, Nothing, RightTrigger as RT};
const fn ls(d: Dir) -> Out {
    Out::LeftStick(d)
}
const fn rs(d: Dir) -> Out {
    Out::RightStick(d)
}
use Dir::{Down as Dn, Left as Lf, Right as Rt, Up};

// The pad side follows the game's Classic control scheme (Settings > Controls), as
// larp-frontier's classic.ini: run A, jump X, crouch L3, melee B. Where a comment names
// "the game's actions", the pad input is that action's in ShirkNeko1/larp's
// `keymap_default.tsv` (made from the title's own control data, build 1.0.2.1; its
// Default scheme, whose D-pad, shoulders, triggers and vehicle buttons this layout
// shares). "Assumed": no source yet. `pad_*` and `dpad_*` ([`RAW`]) bind any pad input
// directly, in every section. [general]'s pad_a (Enter) and pad_b (Backspace) confirm and go
// back on the phone and keypads, which are no situation of their own (#231).
const GENERAL: &[Action] = &[
    a(&["pause", "menu", "start"], P(MENU)),
    a(&["map", "view"], P(VIEW)),
    a(&["weapon_menu", "weapon_wheel"], P(LEFT_SHOULDER)),
    // LB tapped holsters, held opens the wheel: larp-frontier's README, larpcity's
    // Classic PC test; the game's actions VEH_ / PARACHUTE_TOGGLE_HOLSTER are LB.
    // After the wheel, so LB's key-cap prompt stays Tab.
    a(&["holster"], P(LEFT_SHOULDER)),
    // Tapped: the phone; held: its waink (the same pad button).
    a(&["phone"], P(UP)),
    a(&["waink"], P(UP)),
    // D-pad Down tapped, held the partner menu (larp-frontier's README; the game's
    // MAINTAIN_RADAR_MODE).
    a(&["objective"], P(DOWN)),
    // No pad input known (none in the game's actions or the forks'): presses nothing.
    a(&["quick_nav"], Nothing),
    // The game's ON_FOOT_RADIO_ON_OFF, VEH_RADIO_ON_OFF and VEH_OPEN_VEHICLE_MENU:
    // D-pad Left (larpcity's radio / vehicle menu key, #1207 by Kadir Ates).
    a(&["radio"], P(LEFT)),
    a(&["radio_menu"], P(LEFT)),
    // The game's DETONATE: D-pad Right (larp-frontier's README too).
    a(&["detonate"], P(RIGHT)),
    a(&["partner_menu"], P(DOWN)),
    a(&["look_behind"], P(RIGHT_STICK)),
    a(&["focus"], P(LEFT_STICK | RIGHT_STICK)),
    a(&["look_up", "rs_up"], rs(Up)),
    a(&["look_down", "rs_down"], rs(Dn)),
    a(&["look_left", "rs_left"], rs(Lf)),
    a(&["look_right", "rs_right"], rs(Rt)),
    a(&["mini_game"], Out::MiniGame),
    a(&["pad_a"], P(A)),
    a(&["pad_b"], P(B)),
    a(&["pad_x"], P(X)),
    a(&["pad_y"], P(Y)),
    a(&["pad_lb"], P(LEFT_SHOULDER)),
    a(&["pad_rb"], P(RIGHT_SHOULDER)),
    a(&["pad_ls"], P(LEFT_STICK)),
    a(&["pad_rs"], P(RIGHT_STICK)),
    a(&["pad_view"], P(VIEW)),
    a(&["pad_menu"], P(MENU)),
    a(&["pad_lt"], LT),
    a(&["pad_rt"], RT),
];
const FOOT: &[Action] = &[
    a(&["move_forward", "move_up"], ls(Up)),
    a(&["move_back", "move_down"], ls(Dn)),
    a(&["move_left"], ls(Lf)),
    a(&["move_right"], ls(Rt)),
    a(&["run", "sprint"], P(A)),
    a(&["jump"], P(X)),
    a(&["crouch"], P(LEFT_STICK)),
    a(&["rest"], P(LEFT_STICK)), // assumed: L3 held
    a(&["interact", "enter_exit", "enter_vehicle"], P(Y)),
    a(&["melee"], P(B)),
    a(&["reload"], P(B)),
    a(&["aim", "aim_key"], LT),
    a(&["shoot", "shoot_key"], RT),
    a(&["cover"], P(RIGHT_SHOULDER)),
    // Older names, from before sections.
    a(&["horn"], P(LEFT_STICK)),
    a(&["headlights"], P(B)),
];
const AIM: &[Action] = &[
    // The game's SNIPER_ZOOM_IN / _OUT_SECONDARY (modeape's LARP_SCROLL_SCOPE_ZOOM too).
    a(&["scope_in"], P(UP)),
    a(&["scope_out"], P(DOWN)),
    a(&["target_left"], rs(Lf)),  // assumed: a right-stick flick
    a(&["target_right"], rs(Rt)), // assumed
    // The game's SWITCH_SHOULDER: D-pad Left (RB, before, is cover).
    a(&["switch_shoulder"], P(LEFT)),
];
const VEHICLE: &[Action] = &[
    a(&["accelerate"], RT),
    a(&["brake"], LT),
    a(&["steer_left"], ls(Lf)),
    a(&["steer_right"], ls(Rt)),
    a(&["lean_forward"], ls(Up)),
    a(&["lean_back"], ls(Dn)),
    a(&["handbrake"], P(A)),
    a(&["horn"], P(LEFT_STICK)), // the game's VEH_HORN
    a(&["enter_exit"], P(Y)),
    // GTA VI's vehicle layout: fire RB (larp-frontier's and Darner's vehicle keys).
    a(&["shoot"], P(RIGHT_SHOULDER)),
    a(&["melee"], P(B)),
    a(&["look_behind"], P(RIGHT_STICK)),
    // B tapped: the game's VEH_HEADLIGHT_NEXT, held VEH_DUCK. Night6767's native-truekeys
    // found in play that VEH_HEADLIGHT (D-pad Right) does not switch the headlights.
    a(&["headlights"], P(B)),
    a(&["duck"], P(B)),
    // X: the petrol pump's refuel / repair (#230: its prompt named [foot]'s X key, Space,
    // and no [vehicle] key pressed X).
    a(&["refuel"], P(X)),
];
const PHONE: &[Action] = &[
    a(&["close"], P(B)),
    a(&["back"], P(B)),
    a(&["select"], P(A)),
    a(&["up"], P(UP)),
    a(&["down"], P(DOWN)),
    a(&["left"], P(LEFT)),
    a(&["right"], P(RIGHT)),
    a(&["x"], P(X)),
    a(&["y"], P(Y)),
    a(&["lb"], P(LEFT_SHOULDER)),
    a(&["rb"], P(RIGHT_SHOULDER)),
];
const TAB_MENU: &[Action] = &[
    a(&["keep_open"], P(LEFT_SHOULDER)),
    a(&["select"], P(A)),
    a(&["use_first"], P(X)),
    a(&["use_second"], P(Y)),
    // Assumed: LT, what the game's PC layout gives the right mouse button in the wheel
    // (HUD_QUICK_SELECT_PREV_ITEM).
    a(&["wear_other"], LT),
    a(&["up"], P(UP)),
    a(&["down"], P(DOWN)),
    a(&["prev_page"], P(LEFT)),
    a(&["next_page"], P(RIGHT)),
    a(&["info_page"], P(RIGHT_STICK)),
    // The game's RADIAL_MENU_SLOT_NAV_PREV / _NEXT (LT / RT), which its PC layout puts
    // on the mouse wheel.
    a(&["category_prev"], LT),
    a(&["category_next"], RT),
    a(&["back"], P(B)),
    // RB: weapons or items (#231: the wheel's prompt named Q, [foot]'s cover).
    a(&["switch_tab"], P(RIGHT_SHOULDER)),
];
const AIRCRAFT: &[Action] = &[
    // larp-frontier's flying layout: the move keys the throttle and yaw (X, B), the
    // look keys pitch and roll on the left stick.
    a(&["throttle_up"], RT),
    a(&["throttle_down"], LT),
    a(&["yaw_left"], P(X)),
    a(&["yaw_right"], P(B)),
    a(&["pitch_down"], ls(Up)),
    a(&["pitch_up"], ls(Dn)),
    a(&["roll_left"], ls(Lf)),
    a(&["roll_right"], ls(Rt)),
    // L3: larpcity's flight_gear (#1458 by Kadir Ates, after upstream PRs #482 / #794).
    a(&["undercarriage"], P(LEFT_STICK)),
    a(&["exit"], P(Y)),
    a(&["shoot"], P(RIGHT_SHOULDER)),
    a(&["look_behind"], P(RIGHT_STICK)),
];
const BICYCLE: &[Action] = &[
    a(&["pedal"], RT),
    a(&["brake"], LT),
    a(&["turn_left"], ls(Lf)),
    a(&["turn_right"], ls(Rt)),
    a(&["lean_forward"], ls(Up)),
    a(&["lean_back"], ls(Dn)),
    a(&["sprint"], P(A)),
    a(&["bunnyhop"], P(X)), // assumed (the game's Default scheme: B)
    a(&["bell"], P(LEFT_STICK)),
    a(&["dismount"], P(Y)),
    a(&["shoot"], P(RIGHT_SHOULDER)),
    a(&["melee"], P(B)),
    a(&["look_behind"], P(RIGHT_STICK)),
];
const SWIM: &[Action] = &[
    a(&["move_forward"], ls(Up)),
    a(&["move_back"], ls(Dn)),
    a(&["move_left"], ls(Lf)),
    a(&["move_right"], ls(Rt)),
    a(&["swim_faster"], P(A)),
    a(&["surface"], P(X)),
    a(&["dive"], P(LEFT_STICK)),
    a(&["aim"], LT),
    a(&["shoot"], RT),
    a(&["melee"], P(B)),
    a(&["look_behind"], P(RIGHT_STICK)),
];
const PARACHUTE: &[Action] = &[
    a(&["turn_forward"], ls(Up)),
    a(&["turn_back"], ls(Dn)),
    a(&["turn_left"], ls(Lf)),
    a(&["turn_right"], ls(Rt)),
    // The game's PARACHUTE_DEPLOY, _DETACH, _BRAKE_LEFT / _RIGHT and _ATTACK.
    a(&["open"], P(A)),
    a(&["detach"], P(Y)),
    a(&["brake_left"], LT),
    a(&["brake_right"], RT),
    a(&["shoot"], P(RIGHT_SHOULDER)),
    a(&["look_behind"], P(RIGHT_STICK)),
];
const MINIGAME: &[Action] = &[
    a(&["ls_up"], ls(Up)),
    a(&["ls_down"], ls(Dn)),
    a(&["ls_left"], ls(Lf)),
    a(&["ls_right"], ls(Rt)),
    a(&["rb"], P(RIGHT_SHOULDER)),
    a(&["lb"], P(LEFT_SHOULDER)),
    a(&["rt"], RT),
    a(&["lt"], LT),
    a(&["a"], P(A)),
    a(&["b"], P(B)),
    a(&["x"], P(X)),
    a(&["y"], P(Y)),
    a(&["ls_click"], P(LEFT_STICK)),
    a(&["rs_click"], P(RIGHT_STICK)),
    a(&["rs_up"], rs(Up)),
    a(&["rs_down"], rs(Dn)),
    a(&["rs_left"], rs(Lf)),
    a(&["rs_right"], rs(Rt)),
    a(&["dpad_up"], P(UP)),
    a(&["dpad_down"], P(DOWN)),
    a(&["dpad_left"], P(LEFT)),
    a(&["dpad_right"], P(RIGHT)),
    a(&["mini_game"], Out::MiniGame),
];
const MENU_KEYS: &[Action] = &[
    a(&["select", "confirm"], P(A)),
    a(&["back", "cancel"], P(B)),
    a(&["x"], P(X)),
    a(&["y"], P(Y)),
    a(&["tab_left"], P(LEFT_SHOULDER)),
    a(&["tab_right"], P(RIGHT_SHOULDER)),
    a(&["lt"], LT),
    a(&["rt"], RT),
    a(&["up"], ls(Up)),
    a(&["down"], ls(Dn)),
    a(&["left"], ls(Lf)),
    a(&["right"], ls(Rt)),
    a(&["dpad_up"], P(UP)),
    a(&["dpad_down"], P(DOWN)),
    a(&["dpad_left"], P(LEFT)),
    a(&["dpad_right"], P(RIGHT)),
    a(&["ls_click"], P(LEFT_STICK)),
    a(&["rs_click"], P(RIGHT_STICK)),
    a(&["view"], P(VIEW)),
    a(&["menu"], P(MENU)),
];

/// What a binding is to the native keyboard and mouse (`crate::native_input`, Night6767's
/// native-truekeys, `LARP_NATIVE_INPUT=1`), in its bindings file's words: a pad line (the keys
/// added wherever the game reads that pad input: the movement keys and the mouse's triggers), or
/// the game's actions by name (`clear`: the pad line's keys taken off them first, as
/// native-truekeys' own file does for the actions on the triggers).
enum Native {
    Pad(&'static str),
    Act(&'static [&'static str]),
    Clear(&'static [&'static str]),
}

/// The keymap's actions the native keyboard and mouse take over (names and layout from
/// native-truekeys' `native-bindings.ini`, which its author tested in play on this build); the
/// rest (tap, long and toggle keys among them: crouch and rest, holster, the radio, menus,
/// minigames) stay the stand-in pad's.
const NATIVE: &[(Ctx, &str, Native)] = {
    use Ctx::*;
    use Native::{Act, Clear, Pad};
    &[
        (Foot, "move_forward", Pad("MoveUp")),
        (Foot, "move_back", Pad("MoveDown")),
        (Foot, "move_left", Pad("MoveLeft")),
        (Foot, "move_right", Pad("MoveRight")),
        (Foot, "shoot", Pad("RT")),
        (Foot, "aim", Pad("LT")),
        (Foot, "jump", Act(&["INPUT_JUMP"])),
        (Foot, "run", Act(&["INPUT_SPRINT"])),
        (Foot, "interact", Act(&["INPUT_ENTER"])),
        (Foot, "reload", Act(&["INPUT_RELOAD"])),
        (Foot, "cover", Act(&["INPUT_COVER"])),
        (Foot, "melee", Act(&["INPUT_MELEE_ATTACK", "INPUT_MELEE_ATTACK_LIGHT", "INPUT_MELEE_ATTACK_HEAVY"])),
        (General, "look_behind", Act(&["INPUT_LOOK_BEHIND"])),
        (General, "map", Act(&["INPUT_MAP"])),
        (General, "phone", Act(&["INPUT_PHONE"])),
        (General, "waink", Act(&["INPUT_PHONE"])),
        (General, "weapon_menu", Act(&["INPUT_OPEN_WHEEL_MENU"])),
        (General, "detonate", Act(&["INPUT_DETONATE"])),
        (Aim, "switch_shoulder", Act(&["INPUT_SWITCH_SHOULDER"])),
        (Vehicle, "accelerate", Clear(&["INPUT_VEH_ACCELERATE", "INPUT_VEH_CAR_ACCELERATE", "INPUT_VEH_BOAT_ACCELERATE"])),
        (Vehicle, "brake", Clear(&["INPUT_VEH_BRAKE", "INPUT_VEH_CAR_BRAKE", "INPUT_VEH_BOAT_BRAKE"])),
        (Vehicle, "shoot", Clear(&["INPUT_VEH_ATTACK", "INPUT_VEH_CAR_ATTACK"])),
        (Vehicle, "handbrake", Act(&["INPUT_VEH_HANDBRAKE"])),
        (Vehicle, "horn", Act(&["INPUT_VEH_HORN"])),
        (Vehicle, "headlights", Act(&["INPUT_VEH_HEADLIGHT_NEXT"])),
        (Vehicle, "duck", Act(&["INPUT_VEH_DUCK"])),
        (Vehicle, "enter_exit", Act(&["INPUT_ENTER"])),
        (Aircraft, "throttle_up", Clear(&["INPUT_VEH_FLY_THROTTLE_UP", "INPUT_VEH_PLANE_THROTTLE_UP"])),
        (Aircraft, "throttle_down", Clear(&["INPUT_VEH_FLY_THROTTLE_DOWN", "INPUT_VEH_PLANE_THROTTLE_DOWN"])),
        (Aircraft, "yaw_left", Clear(&["INPUT_VEH_FLY_YAW_LEFT", "INPUT_VEH_PLANE_YAW_LEFT"])),
        (Aircraft, "yaw_right", Clear(&["INPUT_VEH_FLY_YAW_RIGHT", "INPUT_VEH_PLANE_YAW_RIGHT"])),
        (Aircraft, "shoot", Clear(&["INPUT_VEH_FLY_ATTACK", "INPUT_VEH_PLANE_ATTACK"])),
        (Parachute, "open", Act(&["INPUT_PARACHUTE_DEPLOY"])),
        (Parachute, "detach", Clear(&["INPUT_PARACHUTE_DETACH"])),
        (Parachute, "brake_left", Clear(&["INPUT_PARACHUTE_BRAKE_LEFT"])),
        (Parachute, "brake_right", Clear(&["INPUT_PARACHUTE_BRAKE_RIGHT"])),
        (Swim, "dive", Clear(&["INPUT_DIVE"])),
        (Bicycle, "pedal", Clear(&["INPUT_VEH_PUSHBIKE_PEDAL_ALT"])),
        (Bicycle, "brake", Clear(&["INPUT_VEH_PUSHBIKE_FRONT_BRAKE"])),
    ]
};

/// The aircraft's pitch and roll as the native file's per-action stick axes (plus: stick
/// down / right, minus: up / left), from [aircraft]'s pitch and roll keys.
const NATIVE_AXES: &[(&str, &str, &[&str])] = &[
    ("pitch_up", "pitch_down", &["VEH_FLY_PITCH_UD", "VEH_FLY_PITCH_UP_ONLY", "VEH_FLY_PITCH_DOWN_ONLY", "VEH_PLANE_PITCH_UD", "VEH_PLANE_PITCH_UP_ONLY", "VEH_PLANE_PITCH_DOWN_ONLY"]),
    ("roll_right", "roll_left", &["VEH_FLY_ROLL_LR", "VEH_FLY_ROLL_LEFT_ONLY", "VEH_FLY_ROLL_RIGHT_ONLY", "VEH_PLANE_ROLL_LR", "VEH_PLANE_ROLL_LEFT_ONLY", "VEH_PLANE_ROLL_RIGHT_ONLY"]),
];

/// A key as the native bindings file names it; `None` for a combination (it has none).
fn native_key(k: Key) -> Option<String> {
    if k.with != 0 {
        return None;
    }
    Some(match k.vk {
        b'A'..=b'Z' | b'0'..=b'9' => (k.vk as char).to_string(),
        0x60..=0x69 => format!("Numpad{}", k.vk - 0x60),
        0x01 => "Mouse1".into(),
        0x02 => "Mouse2".into(),
        0x04 => "Mouse3".into(),
        0x05 => "Mouse4".into(),
        0x06 => "Mouse5".into(),
        WHEEL_UP => "WheelUp".into(),
        WHEEL_DOWN => "WheelDown".into(),
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x10 => "Shift".into(),
        0x11 => "Ctrl".into(),
        0x12 => "Alt".into(),
        0x1B => "Esc".into(),
        0x20 => "Space".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        vk => format!("0x{vk:02X}"),
    })
}

/// Any pad input by its name, bindable in every section (#231); in a section that has no
/// action of the name it joins the list only when the file binds it.
const RAW: &[Action] = &[
    a(&["pad_a"], P(A)),
    a(&["pad_b"], P(B)),
    a(&["pad_x"], P(X)),
    a(&["pad_y"], P(Y)),
    a(&["pad_lb"], P(LEFT_SHOULDER)),
    a(&["pad_rb"], P(RIGHT_SHOULDER)),
    a(&["pad_ls"], P(LEFT_STICK)),
    a(&["pad_rs"], P(RIGHT_STICK)),
    a(&["pad_view"], P(VIEW)),
    a(&["pad_menu"], P(MENU)),
    a(&["pad_lt"], LT),
    a(&["pad_rt"], RT),
    a(&["dpad_up"], P(UP)),
    a(&["dpad_down"], P(DOWN)),
    a(&["dpad_left"], P(LEFT)),
    a(&["dpad_right"], P(RIGHT)),
];

/// [`RAW`]'s actions `ctx` has none of the name of.
fn raw_extra(ctx: Ctx) -> impl Iterator<Item = &'static Action> {
    RAW.iter().filter(move |r| !actions(ctx).iter().any(|a| a.names.contains(&r.names[0])))
}

fn actions(ctx: Ctx) -> &'static [Action] {
    match ctx {
        Ctx::General => GENERAL,
        Ctx::Foot => FOOT,
        Ctx::Aim => AIM,
        Ctx::Vehicle => VEHICLE,
        Ctx::Phone => PHONE,
        Ctx::TabMenu => TAB_MENU,
        Ctx::Aircraft => AIRCRAFT,
        Ctx::Bicycle => BICYCLE,
        Ctx::Swim => SWIM,
        Ctx::Parachute => PARACHUTE,
        Ctx::Minigame => MINIGAME,
        Ctx::Menu => MENU_KEYS,
        Ctx::Unknown => &[],
    }
}

/// A key: its virtual key, with a modifier (Shift, Ctrl or Alt) held, or none (0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub(super) vk: u8,
    pub(super) with: u8,
}

/// One binding: its section, keys, how, and the pad input.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Bind {
    pub(super) ctx: Ctx,
    /// The action's name in the file (its first).
    pub(super) name: &'static str,
    pub(super) keys: Vec<Key>,
    pub(super) mode: Mode,
    pub(super) out: Out,
}

#[derive(Debug, Clone)]
pub(super) struct Binds {
    pub(super) list: Vec<Bind>,
    long: Duration,
    mouse: HashMap<Ctx, MouseMode>,
    /// [mouse]'s `stick_speed`: the mouse as the right stick, times this.
    pub(super) stick_speed: f32,
}

/// `controls.ini`'s `key = value` lines, of every section (keys lowercased; `;` and `#`
/// start a comment, so `;` as a key is written `Semicolon`): for the settings it holds
/// (`sensitivity`, `mouse_mode`..).
pub(super) fn parse_ini(text: &str) -> HashMap<String, String> {
    sections(text).into_iter().map(|(_, k, v)| (k, v)).collect()
}

/// The file's lines as `(section, key, value)`, the section `""` before the first.
fn sections(text: &str) -> Vec<(String, String, String)> {
    let mut section = String::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split([';', '#']).next().unwrap_or("").trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_ascii_lowercase();
        } else if let Some((k, v)) = line.split_once('=') {
            out.push((section.clone(), k.trim().to_ascii_lowercase(), v.trim().to_owned()));
        }
    }
    out
}

pub(super) fn is_mouse(vk: u8) -> bool {
    matches!(vk, 0x01 | 0x02 | 0x04 | 0x05 | 0x06)
}

/// A key by its name, a combination too (`Shift+WheelUp`).
fn parse_key(name: &str) -> Option<Key> {
    match name.rsplit_once('+') {
        Some((with, key)) if !key.trim().is_empty() => {
            let with = parse_vk(with).filter(|m| matches!(m, 0x10..=0x12))?;
            Some(Key { vk: parse_vk(key)?, with })
        }
        _ => Some(Key { vk: parse_vk(name)?, with: 0 }),
    }
}

/// A key's virtual key by its name.
pub(super) fn parse_vk(name: &str) -> Option<u8> {
    let s = name.trim().to_ascii_uppercase();
    if let [b] = s.as_bytes() {
        if b.is_ascii_alphanumeric() {
            return Some(*b);
        }
        return punctuation(*b as char);
    }
    let numbered = |prefix: &str, first: u8, count: u8| {
        s.strip_prefix(prefix).and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=count).contains(n)).map(|n| first + n - 1)
    };
    if let Some(vk) = numbered("F", 0x70, 24) {
        return Some(vk);
    }
    if let Some(n) = s.strip_prefix("NUM").and_then(|n| n.parse::<u8>().ok()).filter(|n| *n <= 9) {
        return Some(0x60 + n);
    }
    Some(match s.as_str() {
        "SPACE" => 0x20,
        "SHIFT" | "LSHIFT" => 0x10,
        "CTRL" | "LCTRL" | "CONTROL" => 0x11,
        "ALT" | "LALT" => 0x12,
        "TAB" => 0x09,
        "ENTER" | "RETURN" => 0x0D,
        "ESC" | "ESCAPE" => 0x1B,
        "BACKSPACE" | "BACK" => 0x08,
        "UP" => 0x26,
        "DOWN" => 0x28,
        "LEFT" => 0x25,
        "RIGHT" => 0x27,
        "CAPSLOCK" | "CAPS" => 0x14,
        "INSERT" | "INS" => 0x2D,
        "DELETE" | "DEL" => 0x2E,
        "HOME" => 0x24,
        "END" => 0x23,
        "PGUP" | "PAGEUP" => 0x21,
        "PGDN" | "PAGEDOWN" => 0x22,
        "SEMICOLON" => 0xBA,
        "EQUALS" => 0xBB,
        "COMMA" => 0xBC,
        "MINUS" => 0xBD,
        "PERIOD" => 0xBE,
        "SLASH" => 0xBF,
        "GRAVE" | "BACKTICK" => 0xC0,
        "LBRACKET" => 0xDB,
        "BACKSLASH" => 0xDC,
        "RBRACKET" => 0xDD,
        "QUOTE" | "APOSTROPHE" => 0xDE,
        "MOUSE1" | "LMB" | "LEFTMOUSE" => 0x01,
        "MOUSE2" | "RMB" | "RIGHTMOUSE" => 0x02,
        "MOUSE3" | "MMB" | "MIDDLEMOUSE" => 0x04,
        "MOUSE4" | "XBUTTON1" => 0x05,
        "MOUSE5" | "XBUTTON2" => 0x06,
        "WHEELUP" => WHEEL_UP,
        "WHEELDOWN" => WHEEL_DOWN,
        _ => return None,
    })
}

fn punctuation(c: char) -> Option<u8> {
    Some(match c {
        ';' => 0xBA,
        '=' => 0xBB,
        ',' => 0xBC,
        '-' => 0xBD,
        '.' => 0xBE,
        '/' => 0xBF,
        '`' => 0xC0,
        '[' => 0xDB,
        '\\' => 0xDC,
        ']' => 0xDD,
        '\'' => 0xDE,
        _ => return None,
    })
}

/// A value: its keys and its how (`None`: not said), and the words that are not
/// keys or hows (left out; the caller says them).
fn parse_value(text: &str) -> (Vec<Key>, Option<Mode>, Vec<String>) {
    let mut bad = Vec::new();
    let (keys, how) = match text.split_once('|') {
        Some((keys, how)) => (keys, Some(how.trim().to_ascii_lowercase())),
        None => (text, None),
    };
    let mode = how.and_then(|how| match how.as_str() {
        "held" | "hold" => Some(Mode::Held),
        "tap" => Some(Mode::Tap),
        "long" => Some(Mode::Long),
        "toggle" => Some(Mode::Toggle),
        _ => {
            bad.push(format!("how `{how}`"));
            None
        }
    });
    let mut found = Vec::new();
    for key in keys.split(',').map(str::trim).filter(|k| !k.is_empty()) {
        match parse_key(key) {
            Some(k) if !found.contains(&k) => found.push(k),
            Some(_) => {}
            None => bad.push(format!("key `{key}`")),
        }
    }
    (found, mode, bad)
}

/// `controls.ini` settings outside [mouse] that its readers take (`mouse.rs`, `vehicle.rs`).
const SETTINGS: &[&str] = &[
    "preset",
    "sensitivity",
    "invert_y",
    "wheel_invert",
    "mouse_mode",
    "long_press_ms",
    "stick_speed",
    "vehicle_auto_center",
    "keyboard_driving",
    "melee_on_mouse1",
    "aim_sensitivity",
    "vehicle_sensitivity",
    "aircraft_sensitivity",
];

/// `melee_on_mouse1` (`LARP_MELEE_ON_MOUSE1`): `separate` (true), the default since 1.2.4 (the
/// owner's choice: a left click on foot shoots, melee is V), or `with_shoot` (the keymap as
/// written: a left click is melee and shoot together).
pub(super) fn melee_separate(value: Option<&str>) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("with_shoot") => false,
        None | Some("" | "separate") => true,
        Some(other) => {
            tracing::warn!("controls.ini: melee_on_mouse1 = {other}: not with_shoot or separate; separate");
            true
        }
    }
}

impl Binds {
    /// The keymap's bindings, with `controls.ini`'s text `custom` over them (`""`:
    /// the keymap alone). Lines that do not read are said in the log.
    pub(super) fn from_text(custom: &str) -> Binds {
        let (binds, problems) = Self::parse(custom);
        for p in problems {
            tracing::warn!("controls.ini: {p}");
        }
        binds
    }

    /// [`Self::from_text`] without the log: the bindings and what did not read.
    fn parse(custom: &str) -> (Binds, Vec<String>) {
        let mut problems = Vec::new();
        let defaults = sections(KEYMAP);
        let user = sections(custom);
        let value = |lines: &[(String, String, String)], ctx: Ctx, names: &[&str]| -> Vec<String> {
            lines
                .iter()
                .filter(|(s, k, _)| {
                    let here = s == ctx.name() || (s.is_empty() && matches!(ctx, Ctx::General | Ctx::Foot | Ctx::Menu));
                    here && names.contains(&k.as_str())
                })
                .map(|(_, _, v)| v.clone())
                .collect()
        };
        // Every line names an action of its section, or a setting.
        let action_of = |c: Ctx, k: &str| actions(c).iter().chain(RAW).any(|a| a.names.contains(&k));
        for (s, k, _) in &user {
            let known = match s.as_str() {
                "mouse" => true,
                "" => [Ctx::General, Ctx::Foot, Ctx::Menu].iter().any(|&c| action_of(c, k)) || SETTINGS.contains(&k.as_str()),
                _ => SECTIONS.iter().find(|(_, n)| n == s).is_some_and(|&(c, _)| action_of(c, k)),
            };
            if !known {
                problems.push(format!("`{k}` is not an action of [{s}]; ignored"));
            }
        }
        let mut list = Vec::new();
        for (ctx, _) in SECTIONS {
            let mut table = Vec::new();
            // Keys the file binds in this section, which leave the defaults they had there.
            let mut taken: Vec<Key> = Vec::new();
            let own = actions(ctx).len();
            for (i, action) in actions(ctx).iter().chain(raw_extra(ctx)).enumerate() {
                let mut read = |text: &String| {
                    let (keys, mode, bad) = parse_value(text);
                    problems.extend(
                        bad.into_iter().map(|b| format!("[{}] {}: {b} is not one this reader knows; left out", ctx.name(), action.names[0])),
                    );
                    (keys, mode)
                };
                let mut default_keys = Vec::new();
                let mut default_mode = None;
                for v in value(&defaults, ctx, &action.names[..1]) {
                    let (k, m) = read(&v);
                    default_keys.extend(k);
                    default_mode = default_mode.or(m);
                }
                let values = value(&user, ctx, action.names);
                if values.is_empty() && i >= own {
                    continue;
                }
                if values.is_empty() {
                    table.push((
                        Bind { ctx, name: action.names[0], keys: default_keys, mode: default_mode.unwrap_or(Mode::Held), out: action.out },
                        false,
                    ));
                    continue;
                }
                let mut keys: Vec<Key> = Vec::new();
                let mut mode = None;
                for v in &values {
                    let (more, how) = read(v);
                    for k in more {
                        if !keys.contains(&k) {
                            keys.push(k);
                        }
                    }
                    mode = mode.or(how);
                }
                taken.extend(keys.iter().copied());
                // A trigger bound to keys alone keeps its mouse button.
                if matches!(action.out, LT | RT) && !keys.iter().any(|k| is_mouse(k.vk)) {
                    keys.extend(default_keys.into_iter().filter(|k| is_mouse(k.vk)));
                }
                table.push((Bind { ctx, name: action.names[0], keys, mode: mode.or(default_mode).unwrap_or(Mode::Held), out: action.out }, true));
            }
            for (mut bind, from_file) in table {
                if !from_file {
                    bind.keys.retain(|k| !taken.contains(k));
                }
                list.push(bind);
            }
        }
        let setting = |name: &str| {
            user.iter()
                .chain(defaults.iter())
                .find(|(s, k, _)| (s == "mouse" || s.is_empty()) && k == name)
                .map(|(_, _, v)| v.trim().to_ascii_lowercase())
        };
        let long = setting("long_press_ms").and_then(|v| v.parse::<u64>().ok()).filter(|ms| (100..=5000).contains(ms)).unwrap_or(600);
        let stick_speed =
            setting("stick_speed").and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite() && (0.1..=10.0).contains(v)).unwrap_or(1.0);
        let mut mouse = HashMap::new();
        for (ctx, name) in SECTIONS {
            let mode = match setting(name).as_deref() {
                Some("point") => MouseMode::Point,
                Some("hold") => MouseMode::Hold,
                Some("camera") | None => MouseMode::Camera,
                Some(other) => {
                    problems.push(format!("[mouse] {name} = {other}: not camera, point or hold; camera"));
                    MouseMode::Camera
                }
            };
            mouse.insert(ctx, mode);
        }
        (Binds { list, long: Duration::from_millis(long), mouse, stick_speed }, problems)
    }

    /// `melee_on_mouse1 = separate`: [foot]'s melee lets Mouse1 go (left to shoot), on its
    /// other keys (the keymap's V), or on F if it had no other.
    pub(super) fn separate_melee(&mut self) {
        let mouse1 = Key { vk: 0x01, with: 0 };
        for b in self.list.iter_mut().filter(|b| b.ctx == Ctx::Foot && b.name == "melee") {
            b.keys.retain(|k| *k != mouse1);
            if b.keys.is_empty() {
                b.keys.push(Key { vk: b'F', with: 0 });
            }
        }
    }

    /// The native keyboard and mouse's bindings file for these bindings ([`NATIVE`]), and the
    /// bindings taken over left without keys here (the stand-in pad no longer presses them).
    pub(super) fn take_native(&mut self) -> String {
        let names = |keys: &[Key]| keys.iter().filter_map(|&k| native_key(k)).collect::<Vec<_>>();
        let mut out = String::from(
            "# Made by larp from controls.ini for the native keyboard and mouse (LARP_NATIVE_INPUT=1).\n\
             # Set LARP_NATIVE_BINDINGS to a file of your own to use that instead.\n",
        );
        // The game's actions in the table's order, each with its keys (several bindings may name one).
        let mut acts: Vec<(&str, bool, Vec<String>)> = Vec::new();
        for (ctx, name, native) in NATIVE {
            let Some(b) = self.list.iter_mut().find(|b| b.ctx == *ctx && b.name == *name) else { continue };
            let keys = names(&b.keys);
            if keys.is_empty() {
                continue;
            }
            match native {
                Native::Pad(pad) => {
                    // The stick's lines take one key each.
                    let keys = if pad.starts_with("Move") { &keys[..1] } else { &keys[..] };
                    out.push_str(&format!("{pad} = {}\n", keys.join(", ")));
                }
                Native::Act(inputs) | Native::Clear(inputs) => {
                    let clear = matches!(native, Native::Clear(_));
                    for input in *inputs {
                        match acts.iter_mut().find(|a| a.0 == *input) {
                            Some(a) => a.2.extend(keys.iter().filter(|k| !a.2.contains(k)).cloned().collect::<Vec<_>>()),
                            None => acts.push((input, clear, keys.clone())),
                        }
                    }
                }
            }
            b.keys.retain(|k| native_key(*k).is_none());
        }
        for (input, clear, keys) in acts {
            out.push_str(&format!("{input} = {}{}\n", if clear { "none, " } else { "" }, keys.join(", ")));
        }
        for (plus, minus, inputs) in NATIVE_AXES {
            let first = |name: &str| self.list.iter().find(|b| b.ctx == Ctx::Aircraft && b.name == name).and_then(|b| b.keys.first().copied()).and_then(native_key);
            let (Some(p), Some(m)) = (first(plus), first(minus)) else { continue };
            for input in *inputs {
                out.push_str(&format!("Axis INPUT_{input} = {p}, {m}\n"));
            }
            for b in self.list.iter_mut().filter(|b| b.ctx == Ctx::Aircraft && (b.name == *plus || b.name == *minus)) {
                b.keys.clear();
            }
        }
        out
    }

    /// What the mouse does in `ctx` (camera where not said; [foot]'s while aiming
    /// says nothing else).
    pub(super) fn mouse_mode(&self, ctx: Ctx) -> MouseMode {
        self.mouse.get(&ctx).copied().unwrap_or(MouseMode::Camera)
    }

    /// The situation the keys are in: `world` as the title's state tells it, aiming
    /// on foot while [foot]'s aim (the left trigger) is held.
    pub(super) fn context(&self, world: Ctx, held: impl Fn(u8) -> bool) -> Ctx {
        let aiming = || {
            self.list
                .iter()
                .any(|b| b.ctx == Ctx::Foot && b.out == LT && b.keys.iter().any(|k| held(k.vk) && (k.with == 0 || held(k.with))))
        };
        if world == Ctx::Foot && aiming() { Ctx::Aim } else { world }
    }

    /// The plain keys that press `out` in situation `ctx` (the prompts' key caps): its
    /// sections first first, in the actions' order; a key an earlier section binds is not
    /// a later one's.
    pub(super) fn keys_in(&self, ctx: Ctx, out: Out) -> Vec<u8> {
        let layers = ctx.layers();
        let mut keys = Vec::new();
        for (i, &layer) in layers.iter().enumerate() {
            let earlier = |k: &Key| self.list.iter().any(|o| layers[..i].contains(&o.ctx) && o.keys.contains(k));
            for bind in self.list.iter().filter(|b| b.ctx == layer && b.out == out) {
                for k in bind.keys.iter().filter(|k| k.with == 0 && !earlier(k)) {
                    if !keys.contains(&k.vk) {
                        keys.push(k.vk);
                    }
                }
            }
        }
        keys
    }
}

/// What the bound keys press, a poll's worth.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Pressed {
    pub(super) buttons: u32,
    pub(super) left_trigger: f32,
    pub(super) right_trigger: f32,
    pub(super) left: [f32; 2],
    pub(super) right: [f32; 2],
}

/// One binding's state between polls.
#[derive(Debug, Default, Clone, Copy)]
struct Each {
    /// Since when its keys are down.
    down_since: Option<Instant>,
    /// A tap or a notch holds until.
    until: Option<Instant>,
    /// A toggle is on.
    on: bool,
}

/// Each binding's state between polls, whether [minigame] is on, the situations said.
#[derive(Debug, Default, Clone)]
pub(super) struct State {
    each: Vec<Each>,
    minigame: bool,
    said: Vec<Ctx>,
}

impl State {
    pub(super) const fn new() -> State {
        State { each: Vec::new(), minigame: false, said: Vec::new() }
    }

    /// The situation to bind in: [minigame] while its toggle is on (menus stay menus).
    pub(super) fn ctx(&self, ctx: Ctx) -> Ctx {
        if self.minigame && ctx != Ctx::Menu { Ctx::Minigame } else { ctx }
    }

    /// A poll in situation `ctx`: `held(vk)` whether a key or mouse button is down,
    /// `notch(vk)` whether a wheel notch of `vk` came since the last poll.
    pub(super) fn step(&mut self, binds: &Binds, ctx: Ctx, held: impl Fn(u8) -> bool, notch: impl Fn(u8) -> bool, now: Instant) -> Pressed {
        let layers = ctx.layers();
        if !self.said.contains(&ctx) {
            self.said.push(ctx);
            let names: Vec<&str> = layers.iter().map(|c| c.name()).collect();
            tracing::info!("controls.ini: {} keys from [{}]", ctx.name(), names.join("], ["));
        }
        self.each.resize(binds.list.len(), Each::default());
        let rank = |c: Ctx| layers.iter().position(|&l| l == c);
        // A key of an earlier layer is not a later one's.
        let mut owner: HashMap<Key, usize> = HashMap::new();
        for b in &binds.list {
            if let Some(r) = rank(b.ctx) {
                for &k in &b.keys {
                    let o = owner.entry(k).or_insert(r);
                    *o = (*o).min(r);
                }
            }
        }
        let live = |b: &Bind, k: &Key| rank(b.ctx).is_some_and(|r| owner.get(k) == Some(&r));
        // A plain key whose combination with a held modifier is bound is the combination's.
        let combined: Vec<u8> = owner.keys().filter(|k| k.with != 0 && held(k.with)).map(|k| k.vk).collect();
        let key_down = |k: &Key| held(k.vk) && if k.with == 0 { !combined.contains(&k.vk) } else { held(k.with) };
        let key_notch = |k: &Key| notch(k.vk) && if k.with == 0 { !combined.contains(&k.vk) } else { held(k.with) };
        // Keys with a `long` action here: their `tap` actions wait for the release.
        let long_keys: Vec<Key> = binds
            .list
            .iter()
            .filter(|b| b.mode == Mode::Long)
            .flat_map(|b| b.keys.iter().filter(|k| live(b, k)).copied())
            .collect();
        let mut out = Pressed::default();
        let mut toggled_minigame = false;
        for (bind, each) in binds.list.iter().zip(self.each.iter_mut()) {
            let keys: Vec<&Key> = bind.keys.iter().filter(|k| live(bind, k)).collect();
            let down = keys.iter().any(|k| key_down(k));
            let notched = keys.iter().any(|k| key_notch(k));
            let pressed = down && each.down_since.is_none();
            // Released now: since when it was down.
            let released = if down { None } else { each.down_since };
            each.down_since = if down { each.down_since.or(Some(now)) } else { None };
            if keys.is_empty() {
                continue;
            }
            let waits = bind.mode == Mode::Tap && keys.iter().any(|k| long_keys.contains(k));
            match bind.mode {
                Mode::Held if notched => each.until = Some(now + TAP),
                Mode::Tap if waits => {
                    if released.is_some_and(|at| now.duration_since(at) < binds.long) {
                        each.until = Some(now + TAP);
                    }
                }
                Mode::Tap if pressed || notched => each.until = Some(now + TAP),
                Mode::Toggle if pressed => {
                    each.on = !each.on;
                    toggled_minigame |= bind.out == Out::MiniGame;
                }
                _ => {}
            }
            let pulse = each.until.is_some_and(|t| now < t);
            let active = match bind.mode {
                Mode::Held => down || pulse,
                Mode::Tap => pulse,
                Mode::Long => each.down_since.is_some_and(|at| now.duration_since(at) >= binds.long),
                Mode::Toggle => each.on,
            };
            if !active {
                continue;
            }
            let stick = |axes: &mut [f32; 2], dir: Dir| match dir {
                Dir::Up => axes[1] += 1.0,
                Dir::Down => axes[1] -= 1.0,
                Dir::Left => axes[0] -= 1.0,
                Dir::Right => axes[0] += 1.0,
            };
            match bind.out {
                Out::Buttons(b) => out.buttons |= b,
                LT => out.left_trigger = 1.0,
                RT => out.right_trigger = 1.0,
                Out::LeftStick(dir) => stick(&mut out.left, dir),
                Out::RightStick(dir) => stick(&mut out.right, dir),
                Out::MiniGame | Nothing => {}
            }
        }
        if toggled_minigame {
            self.minigame = !self.minigame;
            // One switch for every `mini_game` binding.
            for (bind, each) in binds.list.iter().zip(self.each.iter_mut()) {
                if bind.out == Out::MiniGame {
                    each.on = self.minigame;
                }
            }
            tracing::info!(on = self.minigame, "controls.ini: [minigame] keys (mini_game)");
        }
        for axes in [&mut out.left, &mut out.right] {
            for v in axes.iter_mut() {
                *v = v.clamp(-1.0, 1.0);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binds(text: &str) -> Binds {
        let (b, problems) = Binds::parse(text);
        assert!(problems.is_empty(), "{problems:?}");
        b
    }

    fn bind(b: &Binds, ctx: Ctx, name: &str) -> Bind {
        b.list.iter().find(|x| x.ctx == ctx && x.name == name).unwrap().clone()
    }

    fn keys(b: &Binds, ctx: Ctx, name: &str) -> Vec<Key> {
        bind(b, ctx, name).keys
    }

    fn ks(names: &[&str]) -> Vec<Key> {
        names.iter().map(|n| parse_key(n).unwrap()).collect()
    }

    #[test]
    fn keys_modes_combinations() {
        assert_eq!(parse_value("Ctrl, C | tap"), (ks(&["Ctrl", "C"]), Some(Mode::Tap), vec![]));
        assert_eq!(parse_value(".,  / | tap").0, vec![Key { vk: 0xBE, with: 0 }, Key { vk: 0xBF, with: 0 }]);
        assert_eq!(parse_value(" | held"), (vec![], Some(Mode::Held), vec![]));
        assert_eq!(parse_value("Shift+WheelUp").0, vec![Key { vk: WHEEL_UP, with: 0x10 }]);
        assert_eq!(parse_value("Ctrl+Mouse4").0, vec![Key { vk: 0x05, with: 0x11 }]);
        assert_eq!(parse_value("Q+E, Nope | sometimes").2, vec!["how `sometimes`", "key `Q+E`", "key `Nope`"]);
        assert_eq!(parse_vk("F24"), Some(0x87));
        assert_eq!(parse_vk("Num7"), Some(0x67));
        assert_eq!(parse_vk("F25"), None);
    }

    /// The whole keymap reads, every line into its section's table; the defaults are it.
    #[test]
    fn the_keymap_reads_whole_and_is_the_default() {
        let (b, problems) = Binds::parse("");
        assert!(problems.is_empty(), "{problems:?}");
        // The shipped file as the user's: the same bindings, and nothing unread.
        let (same, problems) = Binds::parse(KEYMAP);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(b.list, same.list);
        let mut n = 0;
        for (s, key, v) in sections(KEYMAP).iter().filter(|(s, _, _)| !s.is_empty() && s != "mouse") {
            let ctx = SECTIONS.iter().find(|(_, name)| name == s).unwrap().0;
            let (want, mode, bad) = parse_value(v);
            assert!(bad.is_empty(), "[{s}] {key}: {bad:?}");
            let got = bind(&b, ctx, key);
            assert_eq!((got.keys, got.mode), (want, mode.unwrap_or(Mode::Held)), "[{s}] {key}");
            n += 1;
        }
        assert_eq!(n, 169);
        assert_eq!(keys(&b, Ctx::Aim, "scope_in"), vec![Key { vk: WHEEL_UP, with: 0x10 }]);
        assert_eq!(keys(&b, Ctx::Vehicle, "accelerate"), ks(&["W"]));
        assert_eq!(b.mouse_mode(Ctx::TabMenu), MouseMode::Point);
        assert_eq!(b.mouse_mode(Ctx::Minigame), MouseMode::Hold);
        assert_eq!(b.mouse_mode(Ctx::Foot), MouseMode::Camera);
        assert_eq!((b.long, b.stick_speed), (Duration::from_millis(600), 1.0));
    }

    #[test]
    fn a_bound_key_leaves_its_defaults_in_its_section_and_triggers_keep_their_mouse_button() {
        let b = binds("[foot]\nreload = Mouse4\n");
        assert_eq!(keys(&b, Ctx::Foot, "reload"), ks(&["Mouse4"]));
        // R stays [general]'s radio menu: another section.
        assert_eq!(keys(&b, Ctx::General, "radio_menu"), ks(&["R"]));
        let b = binds("[foot]\naim = Z\nshoot = Mouse4\n");
        assert_eq!(keys(&b, Ctx::Foot, "aim"), ks(&["Z", "Mouse2"]));
        assert_eq!(keys(&b, Ctx::Foot, "rest"), ks(&["Ctrl"]));
        assert_eq!(keys(&b, Ctx::Foot, "shoot"), ks(&["Mouse4"]));
        // Lines before any section (an older controls.ini): [general], [foot], [menu].
        let b = binds("pause = P\nmove_up = Up\n");
        assert_eq!(keys(&b, Ctx::General, "pause"), ks(&["P"]));
        assert_eq!(keys(&b, Ctx::Foot, "move_forward"), ks(&["Up"]));
        assert_eq!(keys(&b, Ctx::Vehicle, "accelerate"), ks(&["W"]));
        let (_, problems) = Binds::parse("[vehicle]\nfly = W\n[nowhere]\njump = Space\n");
        assert_eq!(problems.len(), 2, "{problems:?}");
    }

    fn at(b: &Binds, s: &mut State, ctx: Ctx, down: &[&str], t: Instant) -> Pressed {
        let vks: Vec<u8> = down.iter().map(|d| parse_vk(d).unwrap()).collect();
        s.step(b, ctx, |vk| vks.contains(&vk), |_| false, t)
    }

    #[test]
    fn the_situation_picks_the_table() {
        let b = binds("");
        let t = Instant::now();
        let mut s = State::new();
        // W: on foot the left stick, driving the throttle; R: reload on foot, the radio menu driving.
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["W"], t).left, [0.0, 1.0]);
        let p = at(&b, &mut s, Ctx::Vehicle, &["W"], t);
        assert_eq!((p.left, p.right_trigger), ([0.0, 0.0], 1.0));
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["R"], t).buttons, B);
        // R driving: the radio / vehicle menu (D-pad Left).
        assert_eq!(at(&b, &mut s, Ctx::Vehicle, &["R"], t).buttons, LEFT);
        // Mouse1: fire (RB) driving.
        assert_eq!(at(&b, &mut s, Ctx::Vehicle, &["Mouse1"], t).buttons, RIGHT_SHOULDER);
        // Menus: Esc goes back, Enter selects.
        assert_eq!(at(&b, &mut s, Ctx::Menu, &["Esc"], t).buttons, B);
        assert_eq!(at(&b, &mut s, Ctx::Menu, &["Enter"], t).buttons, A);
        // Flying: A yaws (X).
        assert_eq!(at(&b, &mut s, Ctx::Aircraft, &["A"], t).buttons, X);
        // Aiming: RMB held on foot.
        assert_eq!(b.context(Ctx::Foot, |vk| vk == 0x02), Ctx::Aim);
        assert_eq!(b.context(Ctx::Vehicle, |vk| vk == 0x02), Ctx::Vehicle);
        assert_eq!(b.context(Ctx::Foot, |_| false), Ctx::Foot);
        // The state unread: on foot, the menus' Enter too.
        assert_eq!(at(&b, &mut s, Ctx::Unknown, &["Enter"], t).buttons, A);
        assert_eq!(at(&b, &mut s, Ctx::Unknown, &["W"], t).left, [0.0, 1.0]);
    }

    #[test]
    fn a_combination_takes_its_key_from_the_plain_binding() {
        let b = binds("");
        let mut s = State::new();
        let t = Instant::now();
        let mut notch = |shift: bool, t: Instant| s.step(&b, Ctx::Aim, |vk| shift && vk == 0x10, |vk| vk == WHEEL_UP, t);
        // WheelUp: the target to the left; Shift+WheelUp: scope in (D-pad Up), not both.
        let p = notch(false, t);
        assert_eq!((p.right[0], p.buttons & UP), (-1.0, 0));
        let p = notch(true, t + Duration::from_secs(1));
        assert_eq!((p.right[0], p.buttons & UP), (0.0, UP));
    }

    #[test]
    fn tap_and_long_on_one_key() {
        // Ctrl: crouch on a short press (at its release), rest once held 600 ms; both L3.
        let b = binds("");
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut s = State::new();
        let l3 = |s: &mut State, down: &[&str], t| at(&b, s, Ctx::Foot, down, t).buttons & LEFT_STICK;
        assert_eq!(l3(&mut s, &["Ctrl"], ms(0)), 0);
        assert_eq!(l3(&mut s, &[], ms(100)), LEFT_STICK);
        assert_eq!(l3(&mut s, &[], ms(250)), 0);
        assert_eq!(l3(&mut s, &["Ctrl"], ms(1000)), 0);
        assert_eq!(l3(&mut s, &["Ctrl"], ms(1500)), 0);
        assert_eq!(l3(&mut s, &["Ctrl"], ms(1650)), LEFT_STICK);
        // Released after the long press: no tap.
        assert_eq!(l3(&mut s, &[], ms(1700)), 0);
    }

    #[test]
    fn modes_over_polls() {
        let b = binds("pad_a = K | tap\npad_b = O | long\npad_y = P | toggle\npad_x = I\nlong_press_ms = 300\n");
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut s = State::default();
        let at = |s: &mut State, down: &[u8], t: Instant| s.step(&b, Ctx::General, |k| down.contains(&k), |_| false, t).buttons;
        assert_eq!(at(&mut s, b"I", ms(0)) & X, X);
        assert_eq!(at(&mut s, &[], ms(10)) & X, 0);
        // Tap: 100 ms whatever the key does.
        assert_eq!(at(&mut s, b"K", ms(20)) & A, A);
        assert_eq!(at(&mut s, b"K", ms(200)) & A, 0);
        assert_eq!(at(&mut s, &[], ms(210)) & A, 0);
        // Long: once held 300 ms, while held.
        assert_eq!(at(&mut s, b"O", ms(300)) & B, 0);
        assert_eq!(at(&mut s, b"O", ms(601)) & B, B);
        assert_eq!(at(&mut s, &[], ms(650)) & B, 0);
        // Toggle: each press.
        assert_eq!(at(&mut s, b"P", ms(700)) & Y, Y);
        assert_eq!(at(&mut s, &[], ms(710)) & Y, Y);
        assert_eq!(at(&mut s, b"P", ms(720)) & Y, 0);
        // A wheel notch is a short press, even of a held binding.
        let b = binds("pad_x = WheelUp\n");
        let mut s = State::default();
        assert_eq!(s.step(&b, Ctx::General, |_| false, |k| k == WHEEL_UP, ms(800)).buttons & X, X);
        assert_eq!(s.step(&b, Ctx::General, |_| false, |_| false, ms(850)).buttons & X, X);
        assert_eq!(s.step(&b, Ctx::General, |_| false, |_| false, ms(950)).buttons & X, 0);
    }

    #[test]
    fn the_minigame_toggle_switches_to_its_table_and_back() {
        let b = binds("");
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut s = State::new();
        at(&b, &mut s, Ctx::Foot, &["U"], ms(0));
        assert_eq!(s.ctx(Ctx::Foot), Ctx::Minigame);
        // C is RB in the minigame (crouch on foot).
        assert_eq!(at(&b, &mut s, Ctx::Minigame, &["C"], ms(10)).buttons, RIGHT_SHOULDER);
        at(&b, &mut s, Ctx::Minigame, &[], ms(20));
        at(&b, &mut s, Ctx::Minigame, &["U"], ms(30));
        assert_eq!(s.ctx(Ctx::Foot), Ctx::Foot);
        // Menus stay menus.
        at(&b, &mut s, Ctx::Foot, &[], ms(40));
        at(&b, &mut s, Ctx::Foot, &["U"], ms(50));
        assert_eq!(s.ctx(Ctx::Menu), Ctx::Menu);
    }

    #[test]
    fn sticks_and_triggers() {
        let b = binds("[general]\nlook_left = J\n");
        let mut s = State::default();
        let p = s.step(&b, Ctx::Foot, |k| [b'W', b'D', b'J', 0x02].contains(&k), |_| false, Instant::now());
        assert_eq!((p.left, p.right, p.left_trigger, p.right_trigger), ([1.0, 1.0], [-1.0, 0.0], 1.0, 0.0));
        // J was detonate's: no longer.
        assert_eq!(keys(&b, Ctx::General, "detonate"), Vec::<Key>::new());
    }

    /// The pad inputs fixed in 1.2.4 against the game's actions (see the tables' comments).
    #[test]
    fn checked_pad_inputs() {
        let b = binds("");
        let out = |ctx: Ctx, name: &str| bind(&b, ctx, name).out;
        assert_eq!(out(Ctx::General, "holster"), P(LEFT_SHOULDER));
        assert_eq!(out(Ctx::General, "objective"), P(DOWN));
        assert_eq!(out(Ctx::General, "quick_nav"), Nothing);
        assert_eq!(out(Ctx::General, "radio_menu"), P(LEFT));
        assert_eq!(out(Ctx::General, "detonate"), P(RIGHT));
        assert_eq!(out(Ctx::Aim, "switch_shoulder"), P(LEFT));
        assert_eq!(out(Ctx::Vehicle, "duck"), P(B));
        assert_eq!(out(Ctx::Vehicle, "headlights"), P(B));
        // #230: Q at the petrol pump presses X, and the car's prompt for X names it.
        assert_eq!(out(Ctx::Vehicle, "refuel"), P(X));
        assert_eq!(b.keys_in(Ctx::Vehicle, P(X)), vec![b'Q']);
        // #231: Q switches the wheel's tab (RB); Enter and Backspace are A and B everywhere.
        assert_eq!(out(Ctx::TabMenu, "switch_tab"), P(RIGHT_SHOULDER));
        assert_eq!(at(&b, &mut State::new(), Ctx::Foot, &["Enter"], Instant::now()).buttons, A);
        assert_eq!(at(&b, &mut State::new(), Ctx::Foot, &["Backspace"], Instant::now()).buttons, B);
        // pad_* and dpad_* read in every section, and only a bound one joins the list.
        let (mine, problems) = Binds::parse("[bicycle]
pad_rt = W
[general]
dpad_right = Right
");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(mine.list.len(), b.list.len() + 2);
        assert_eq!(at(&mine, &mut State::new(), Ctx::Foot, &["Right"], Instant::now()).buttons, RIGHT);
        assert_eq!(keys(&mine, Ctx::Bicycle, "pad_rt"), ks(&["W"]));
        assert_eq!(out(Ctx::TabMenu, "wear_other"), LT);
        assert_eq!((out(Ctx::TabMenu, "category_prev"), out(Ctx::TabMenu, "category_next")), (LT, RT));
        assert_eq!((out(Ctx::Parachute, "open"), out(Ctx::Parachute, "shoot")), (P(A), P(RIGHT_SHOULDER)));
        assert_eq!((out(Ctx::Parachute, "brake_left"), out(Ctx::Parachute, "brake_right")), (LT, RT));
        // X taps LB (holster); Tab held is LB too, and stays LB's first key cap.
        let t = Instant::now();
        let mut s = State::new();
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["X"], t).buttons, LEFT_SHOULDER);
        assert_eq!(b.keys_in(Ctx::Foot, P(LEFT_SHOULDER))[0], 0x09);
        // Ctrl in a car: duck (B); G: objective (D-pad Down); J: detonate (D-pad Right).
        assert_eq!(at(&b, &mut s, Ctx::Vehicle, &["Ctrl"], t + Duration::from_secs(3)).buttons, B);
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["G"], t + Duration::from_secs(1)).buttons, DOWN);
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["J"], t + Duration::from_secs(2)).buttons, RIGHT);
        // Every action presses something but quick_nav.
        let none: Vec<&str> = b.list.iter().filter(|x| x.out == Nothing).map(|x| x.name).collect();
        assert_eq!(none, ["quick_nav"]);
    }

    #[test]
    fn melee_on_mouse1() {
        // Separate unless with_shoot is asked for.
        assert!(melee_separate(None));
        assert!(!melee_separate(Some(" With_Shoot ")));
        assert!(melee_separate(Some("separate")));
        assert!(melee_separate(Some("sometimes")));
        // The owner's keymap: a left click on foot is melee (B) and shoot (RT) together.
        let mut b = binds("");
        let t = Instant::now();
        let p = at(&b, &mut State::new(), Ctx::Foot, &["Mouse1"], t);
        assert_eq!((p.buttons & B, p.right_trigger), (B, 1.0));
        // Separate: Mouse1 shoots alone, V is melee.
        b.separate_melee();
        assert_eq!(keys(&b, Ctx::Foot, "melee"), ks(&["V"]));
        let p = at(&b, &mut State::new(), Ctx::Foot, &["Mouse1"], t);
        assert_eq!((p.buttons & B, p.right_trigger), (0, 1.0));
        // A file whose melee is Mouse1 alone: melee goes to F.
        let mut b = binds("[foot]\nmelee = Mouse1\n");
        b.separate_melee();
        assert_eq!(keys(&b, Ctx::Foot, "melee"), ks(&["F"]));
        // Other sections keep theirs.
        assert_eq!(keys(&b, Ctx::Vehicle, "melee"), ks(&["V"]));
    }

    #[test]
    fn native_bindings_from_the_keymap() {
        let mut b = binds("");
        let text = b.take_native();
        for line in [
            "MoveUp = W\n",
            "RT = Mouse1\n",
            "LT = Mouse2\n",
            "INPUT_JUMP = Space\n",
            "INPUT_SPRINT = Shift\n",
            "INPUT_ENTER = E, F\n",
            "INPUT_MELEE_ATTACK = Mouse1, V\n",
            "INPUT_PHONE = Y\n",
            "INPUT_VEH_ACCELERATE = none, W\n",
            "INPUT_VEH_ATTACK = none, Mouse1\n",
            "INPUT_VEH_HEADLIGHT_NEXT = L\n",
            "INPUT_VEH_DUCK = Ctrl\n",
            "Axis INPUT_VEH_FLY_PITCH_UD = K, I\n",
            "Axis INPUT_VEH_PLANE_ROLL_LR = L, J\n",
        ] {
            assert!(text.contains(line), "{line:?} not in\n{text}");
        }
        // One line an action: E (and F) interacts on foot and gets in and out of vehicles.
        assert_eq!(text.matches("INPUT_ENTER =").count(), 1);
        // What is native the stand-in pad no longer presses; the rest it still does.
        assert!(keys(&b, Ctx::Foot, "jump").is_empty());
        assert!(keys(&b, Ctx::Aircraft, "pitch_up").is_empty());
        assert_eq!(keys(&b, Ctx::Foot, "crouch"), ks(&["Ctrl", "C"]));
        assert_eq!(keys(&b, Ctx::General, "holster"), ks(&["X"]));
        // A combination has no native name: it stays the stand-in pad's.
        assert_eq!(keys(&b, Ctx::Aim, "scope_in"), vec![Key { vk: WHEEL_UP, with: 0x10 }]);
        assert_eq!(native_key(Key { vk: 0xBE, with: 0 }).as_deref(), Some("0xBE"));
        assert_eq!(native_key(Key { vk: 0x63, with: 0 }).as_deref(), Some("Numpad3"));
    }
}

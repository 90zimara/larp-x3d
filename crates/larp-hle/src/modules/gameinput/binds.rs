//! `controls.ini`'s bindings for the keyboard and mouse pad (`mouse.rs`): which keys,
//! mouse buttons and wheel notches press which pad input, how, and in which situation.
//!
//! The defaults are the owner's keymap (`keymap.txt`, the `keymap.ini` of another larp
//! build's key mapper, preset 6), whole: the package ships it as `controls.ini`, and
//! without a file it is what runs. A user's `controls.ini` wins line by line.
//!
//! A line is `action = keys | how`: keys separated by commas (`Ctrl, C`), each a key
//! (A-Z, 0-9, F1-F24, Num0-Num9, NumAdd, NumSubtract, NumMultiply, NumDivide, NumDecimal,
//! Space, Shift, Ctrl, Alt, Tab, Enter, Esc, Backspace,
//! CapsLock, Up/Down/Left/Right, Insert, Delete, Home, End, PgUp, PgDn,
//! `; = , - . / ` [ \ ] '` or their names Semicolon .. Quote), a mouse button
//! (Mouse1-Mouse5), a wheel notch (WheelUp, WheelDown) or a combination with Shift,
//! Ctrl or Alt (`Shift+WheelUp`); nothing leaves the action unbound (F1, F2, F7, F9 and F10
//! are larp's first: bound, they press nothing; Alt+Enter and Alt+Tab are Windows'). How: `held` (the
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

/// F10's Controls page: rebinding while the game runs (#213).
pub(crate) mod rebind;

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
    /// Walking slowly while held: the left stick shortened to [`Binds::walk_scale`] (larpcity's
    /// `walk`, release/v1.3.0 f2d29fea).
    Walk,
    /// The puzzle drag while held: the mouse places the left / right stick (`stickdrag`,
    /// larpcity's `left_stick_drag` / `right_stick_drag`).
    LeftDrag,
    RightDrag,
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

// The pad side follows the game's default control scheme (Settings > Controls > Control
// scheme as the game starts; 1.3, the owner's choice: most players never change it): run L3,
// jump A, crouch B (rest: B held), melee and reload X. Sources: ShirkNeko1/larp's
// `keymap_default.tsv` (made from the title's own control data, build 1.0.2.1, its Default
// scheme) and its controls page (Sprint L3, Jump A, Crouch B, Melee X), and a player's report
// on 1.2.4.2 (on the default scheme Shift, then A, jumped; Ctrl, L3, ran; V, B, crouched; R and
// Mouse1 held, B, rested; Space, X, did melee). Where a comment names "the game's actions",
// the pad input is that action's in `keymap_default.tsv`. Up to 1.2.4.2 the tables followed
// the Classic scheme (larp-frontier's classic.ini: run A, jump X, crouch L3, melee B); the
// buttons that differ are [`CLASSIC`], kept for `control_scheme = classic`. The D-pad,
// shoulders, triggers, Y and the vehicles' buttons are the same on both. "Assumed": no source yet. `pad_*` and `dpad_*` ([`RAW`]) bind any pad input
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
    // Held: the mouse places that stick, which stays where it leaves it (puzzles; larpcity's Classic PC
    // profile: Mouse4, and R or Mouse5 where a puzzle shows the R stick). Unbound in the keymap.
    a(&["left_stick_drag"], Out::LeftDrag),
    a(&["right_stick_drag"], Out::RightDrag),
];
const FOOT: &[Action] = &[
    a(&["move_forward", "move_up"], ls(Up)),
    a(&["move_back", "move_down"], ls(Dn)),
    a(&["move_left"], ls(Lf)),
    a(&["move_right"], ls(Rt)),
    a(&["run", "sprint"], P(LEFT_STICK)), // INPUT_SPRINT; seen in play (1.2.4.2's crouch key ran)
    a(&["jump"], P(A)),                    // INPUT_JUMP; seen in play
    a(&["crouch"], P(B)),                  // INPUT_DUCK; seen in play (tapped)
    a(&["rest"], P(B)),                    // INPUT_DYNAMIC_REST_SCENARIO; seen in play (held)
    a(&["interact", "enter_exit", "enter_vehicle"], P(Y)),
    a(&["melee"], P(X)),  // INPUT_MELEE_ATTACK; seen in play
    a(&["reload"], P(X)), // INPUT_RELOAD; from the control data, not yet seen in play
    a(&["aim", "aim_key"], LT),
    a(&["shoot", "shoot_key"], RT),
    a(&["cover"], P(RIGHT_SHOULDER)),
    // Older names, from before sections.
    a(&["horn"], P(LEFT_STICK)),
    a(&["headlights"], P(B)),
    // Held: walk slowly, the move keys' left stick shortened to `walk_scale` (larpcity's `walk`,
    // its Classic PC profile's G). Unbound in the keymap.
    a(&["walk"], Out::Walk),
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
    a(&["look_behind"], P(RIGHT_STICK)),
    // B tapped: the game's VEH_HEADLIGHT_NEXT, held VEH_DUCK. Night6767's native-truekeys
    // found in play that VEH_HEADLIGHT (D-pad Right) does not switch the headlights.
    a(&["headlights"], P(B)),
    a(&["duck"], P(B)),
    // X: the petrol pump's refuel / repair (#230: its prompt named [foot]'s X key, Space,
    // and no [vehicle] key pressed X). Before melee (X too on the default scheme), so an X
    // prompt at the pump shows refuel's key.
    a(&["refuel"], P(X)),
    a(&["melee"], P(X)), // INPUT_VEHICLE_MELEE (Classic: B)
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
    a(&["bunnyhop"], P(B)), // INPUT_VEH_PUSHBIKE_JUMP (Classic: X, assumed)
    a(&["bell"], P(LEFT_STICK)),
    a(&["dismount"], P(Y)),
    a(&["shoot"], P(RIGHT_SHOULDER)),
    a(&["melee"], P(X)), // INPUT_VEHICLE_MELEE (Classic: B)
    a(&["look_behind"], P(RIGHT_STICK)),
];
const SWIM: &[Action] = &[
    a(&["move_forward"], ls(Up)),
    a(&["move_back"], ls(Dn)),
    a(&["move_left"], ls(Lf)),
    a(&["move_right"], ls(Rt)),
    // Assumed, as on foot: faster INPUT_SPRINT, surface the jump button, dive the crouch button
    // ([swim] is not told apart from [foot] yet).
    a(&["swim_faster"], P(LEFT_STICK)),
    a(&["surface"], P(A)),
    a(&["dive"], P(B)),
    a(&["aim"], LT),
    a(&["shoot"], RT),
    a(&["melee"], P(X)),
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

/// The game's control scheme the stand-in pad is laid out for (`control_scheme` in controls.ini,
/// `LARP_CONTROL_SCHEME`): larp can neither read nor set the game's own setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scheme {
    /// The game's default scheme (the tables above), 1.3's default.
    Default,
    /// The game's Classic scheme, as up to 1.2.4.2 ([`CLASSIC`]).
    Classic,
}

/// `control_scheme`: `default` (also `standard`, the default) or `classic`.
pub(super) fn scheme(value: Option<&str>) -> Scheme {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("" | "default" | "standard") => Scheme::Default,
        Some("classic") => Scheme::Classic,
        Some(other) => {
            tracing::warn!("controls.ini: control_scheme = {other}: not default or classic; default");
            Scheme::Default
        }
    }
}

/// The pad buttons that differ on the game's Classic scheme (the tables up to 1.2.4.2), for
/// `control_scheme = classic`.
const CLASSIC: &[(Ctx, &str, Out)] = {
    use Ctx::*;
    &[
        (Foot, "run", P(A)),
        (Foot, "jump", P(X)),
        (Foot, "crouch", P(LEFT_STICK)),
        (Foot, "rest", P(LEFT_STICK)), // assumed: L3 held
        (Foot, "melee", P(B)),
        (Foot, "reload", P(B)),
        (Vehicle, "melee", P(B)),
        (Bicycle, "bunnyhop", P(X)), // assumed
        (Bicycle, "melee", P(B)),
        (Swim, "swim_faster", P(A)),
        (Swim, "surface", P(X)),
        (Swim, "dive", P(LEFT_STICK)),
        (Swim, "melee", P(B)),
    ]
};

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

/// A key's name for the log (`Q`, `Shift+WheelUp`, `0xBE`).
fn key_name(k: Key) -> String {
    let plain = |vk: u8| native_key(Key { vk, with: 0 }).unwrap_or_default();
    if k.with == 0 { plain(k.vk) } else { format!("{}+{}", plain(k.with), plain(k.vk)) }
}

/// Any pad input by its name, bindable in every section (#231); in a section that has no
/// action of the name it joins the list only when the file binds it. `none`: keys that press nothing in
/// the section (they leave [general]'s there: Q fires no gun on a bicycle, 1.3 RC5).
const RAW: &[Action] = &[
    a(&["none"], Nothing),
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
    /// [mouse]'s `walk_scale`: the left stick's length while a `walk` key is held (0.1 - 0.95, 0.4).
    pub(super) walk_scale: f32,
    /// The weapon wheel's keys [tab_menu]'s keep_open took (#280: the file's keep_open lacked them).
    kept_open: Vec<Key>,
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
        // The numeric keypad's other keys, by larpcity's names (its flight keys: NUMADD, NUMSUBTRACT).
        "NUMMULTIPLY" | "MULTIPLY" => 0x6A,
        "NUMADD" | "ADD" | "NUMPLUS" => 0x6B,
        "NUMSUBTRACT" | "SUBTRACT" | "NUMMINUS" => 0x6D,
        "NUMDECIMAL" | "DECIMAL" => 0x6E,
        "NUMDIVIDE" | "DIVIDE" => 0x6F,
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

/// `controls.ini` settings outside [mouse] that its readers take (`mouse.rs`, `vehicle.rs`), and
/// `melee_on_mouse1`, no longer read (1.3 RC4: melee is X everywhere), so an old file's line is not
/// called unknown.
const SETTINGS: &[&str] = &[
    "preset",
    "sensitivity",
    "invert_y",
    "wheel_invert",
    "mouse_mode",
    "map_mouse",
    "long_press_ms",
    "stick_speed",
    "vehicle_auto_center",
    "keyboard_driving",
    "melee_on_mouse1",
    "control_scheme",
    "aim_sensitivity",
    "vehicle_sensitivity",
    "aircraft_sensitivity",
    "walk_scale",
    "stick_drag_range",
];

impl Binds {
    /// The keymap's bindings, with `controls.ini`'s text `custom` over them (`""`:
    /// the keymap alone). Lines that do not read are said in the log.
    pub(super) fn from_text(custom: &str) -> Binds {
        let (binds, problems) = Self::parse(custom);
        for p in problems {
            tracing::warn!("controls.ini: {p}");
        }
        if !binds.kept_open.is_empty() {
            let names: Vec<String> = binds.kept_open.iter().map(|&k| key_name(k)).collect();
            tracing::info!("controls: weapon wheel keys kept open in tab_menu ({})", names.join(", "));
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
        let mut kept_open = Vec::new();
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
                // A pad input the section has no action for (`pad_*`, `dpad_*`): only where a file binds it,
                // the keymap's own lines too ([general]'s D-pad arrows, 1.3).
                if values.is_empty() && i >= own && default_keys.is_empty() {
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
            // #280: the weapon wheel's keys ([general]'s weapon_menu) also hold it open ([tab_menu]'s
            // keep_open): an older file has no keep_open line, a remapped wheel key (Q) is not Tab. As if
            // the file bound them there: they leave the section's defaults.
            let mut wheel_keys = Vec::new();
            if ctx == Ctx::TabMenu {
                // keep_open's keys as they end up: a default's less the keys the file gave elsewhere.
                let mut keep: Vec<Key> = Vec::new();
                for (b, from_file) in table.iter().filter(|(b, _)| b.name == "keep_open") {
                    keep.extend(b.keys.iter().filter(|k| *from_file || !taken.contains(k)));
                }
                for b in list.iter().filter(|b: &&Bind| b.ctx == Ctx::General && b.name == "weapon_menu") {
                    wheel_keys.extend(b.keys.iter().copied().filter(|k| !keep.contains(k)));
                }
                taken.extend(wheel_keys.iter().copied());
            }
            for (mut bind, from_file) in table {
                if !from_file {
                    bind.keys.retain(|k| !taken.contains(k));
                }
                if bind.name == "keep_open" && !wheel_keys.is_empty() {
                    bind.keys.extend(wheel_keys.iter().copied());
                    kept_open = wheel_keys.clone();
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
        // larpcity's walk_scale: 0.4, held within 0.1 - 0.95.
        let walk_scale = setting("walk_scale").and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).map_or(0.4, |v| v.clamp(0.1, 0.95));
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
        (Binds { list, long: Duration::from_millis(long), mouse, stick_speed, walk_scale, kept_open }, problems)
    }

    /// The pad buttons of the game's `scheme`: the tables' (the default scheme's) or [`CLASSIC`]'s.
    pub(super) fn use_scheme(&mut self, scheme: Scheme) {
        if scheme == Scheme::Classic {
            for b in &mut self.list {
                if let Some(&(_, _, out)) = CLASSIC.iter().find(|(c, n, _)| *c == b.ctx && *n == b.name) {
                    b.out = out;
                }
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
    /// A `walk` key is held: the left stick is shortened (already, in `left`).
    pub(super) walk: bool,
    /// The puzzle drag's keys held: left, right (the mouse places that stick: `mouse.rs`).
    pub(super) drag: [bool; 2],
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

/// Keys Windows uses with Alt (Enter: borderless, Tab: switch windows): with Alt held they press no plain
/// binding (`Alt+Enter` bound in the file still does).
const SYSTEM_WITH_ALT: [u8; 2] = [0x0D, 0x09];

/// A key held down and the bindings it pressed when it went down (indices in [`Binds::list`], all of
/// one section, `ctx`: the section that had the key then; `None`: no binding yet).
#[derive(Debug, Clone)]
struct Hold {
    key: Key,
    ctx: Option<Ctx>,
    binds: Vec<usize>,
}

/// Each binding's state between polls, whether [minigame] is on, the situations said, the keys held.
#[derive(Debug, Default, Clone)]
pub(super) struct State {
    each: Vec<Each>,
    minigame: bool,
    said: Vec<Ctx>,
    /// Sticky holds (#280): a held key keeps the bindings it pressed (see [`State::step`]).
    holds: Vec<Hold>,
    /// The last poll was in [menu].
    in_menu: bool,
}

/// A stick pushed by keys stays within the circle a real stick moves in: a diagonal (W+D, I+L) is as
/// long as a straight push, not 1.41. The idea after DelusionalWizard/Delusion (GPL-3.0-or-later),
/// written anew here.
pub(super) fn within_circle([x, y]: [f32; 2]) -> [f32; 2] {
    let len = x.hypot(y);
    if len > 1.0 { [x / len, y / len] } else { [x, y] }
}

/// The left stick while walking: its direction kept, its length `scale` (still: still). After
/// larpcity's `walk_stick` (release/v1.3.0 f2d29fea, GPL-3.0).
fn walk_stick([x, y]: [f32; 2], scale: f32) -> [f32; 2] {
    let len = x.hypot(y);
    if len <= 0.001 { [x, y] } else { [x / len * scale, y / len * scale] }
}

impl State {
    pub(super) const fn new() -> State {
        State { each: Vec::new(), minigame: false, said: Vec::new(), holds: Vec::new(), in_menu: false }
    }

    /// The situation to bind in: [minigame] while its toggle is on (menus stay menus).
    pub(super) fn ctx(&self, ctx: Ctx) -> Ctx {
        if self.minigame && ctx != Ctx::Menu { Ctx::Minigame } else { ctx }
    }

    /// A poll in situation `ctx`: `held(vk)` whether a key or mouse button is down,
    /// `notch(vk)` whether a wheel notch of `vk` came since the last poll.
    ///
    /// Sticky holds (#280): a key keeps the bindings it pressed when it went down until it is let go,
    /// while their section is still in play: the weapon wheel's key (a [general] key) stays the wheel's
    /// once [tab_menu] opens, even where [tab_menu] binds that key to something else. A situation change
    /// gives a held key to the new situation only where its section is no longer in play (W held while
    /// getting out of a car walks, it does not go on pressing the throttle, RT, which shoots on foot), and
    /// on a menu opening or closing (a right click that backs out of the map does not go on pressing
    /// [menu]'s B in the world). New presses always take the situation's bindings. A key let go (all of
    /// them on a focus loss: `held` is then false) ends its hold.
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
        // The situation's own binding of a key (who a new press goes to).
        let fresh = |b: &Bind, k: &Key| rank(b.ctx).is_some_and(|r| owner.get(k) == Some(&r));
        // A key (with its modifier) is down.
        let raw = |k: &Key| held(k.vk) && (k.with == 0 || held(k.with));
        // Holds lose their bindings across a menu opening or closing, and where their section left play (the
        // key stays held and takes the situation's bindings below). A key let go ends its hold after this poll
        // (a tap at the release still goes to the binding pressed).
        let in_menu = ctx == Ctx::Menu;
        let menu_edge = self.in_menu != in_menu;
        self.in_menu = in_menu;
        for h in &mut self.holds {
            if menu_edge || h.ctx.is_some_and(|c| rank(c).is_none()) {
                h.ctx = None;
                h.binds.clear();
            }
        }
        // A plain key whose combination with a held modifier is bound (here, or held) is the combination's;
        // Windows' Alt+Enter (borderless) and Alt+Tab are no plain Enter (pad_a, A: a jump) or Tab.
        let mut combined: Vec<u8> = owner
            .keys()
            .chain(self.holds.iter().map(|h| &h.key))
            .filter(|k| k.with != 0 && held(k.with))
            .map(|k| k.vk)
            .collect();
        if held(0x12) {
            combined.extend(SYSTEM_WITH_ALT);
        }
        let down_now = |k: &Key| raw(k) && (k.with != 0 || !combined.contains(&k.vk));
        // A key pressed now: a new hold.
        let before = self.holds.len();
        for b in &binds.list {
            for k in &b.keys {
                if down_now(k) && !self.holds.iter().any(|h| h.key == *k) {
                    self.holds.push(Hold { key: *k, ctx: None, binds: Vec::new() });
                }
            }
        }
        // Holds without bindings (new, or held over) take the situation's own (none: they wait for one).
        let filling: Vec<bool> = self.holds.iter().map(|h| h.ctx.is_none() && raw(&h.key)).collect();
        for (i, b) in binds.list.iter().enumerate() {
            for k in b.keys.iter().filter(|k| fresh(b, k)) {
                if let Some(n) = self.holds.iter().position(|h| h.key == *k).filter(|&n| filling[n]) {
                    self.holds[n].ctx = Some(b.ctx);
                    self.holds[n].binds.push(i);
                }
            }
        }
        // A key held over is no new press: the bindings it takes now count as down since now (a `tap` or
        // `toggle` waits for the key's next press; `held` ones press at once).
        for (_, h) in self.holds.iter().enumerate().filter(|&(n, _)| n < before && filling[n]) {
            for &i in &h.binds {
                self.each[i].down_since.get_or_insert(now);
            }
        }
        let holds = &self.holds;
        let hold = |k: &Key| holds.iter().find(|h| h.key == *k);
        // A held key's bindings: those it pressed, and the situation's `held` ones of the same pad input (so
        // [tab_menu]'s keep_open, LB, also has a wheel key whose own binding the stand-in pad no longer
        // presses: native input's, or a tapped holster on the same key).
        let live = |i: usize, b: &Bind, k: &Key| match hold(k) {
            Some(h) => h.binds.contains(&i) || (b.mode == Mode::Held && fresh(b, k) && h.binds.iter().any(|&j| binds.list[j].out == b.out)),
            None => fresh(b, k),
        };
        let key_down = |k: &Key| if hold(k).is_some() { raw(k) } else { down_now(k) };
        let key_notch = |k: &Key| notch(k.vk) && if k.with == 0 { !combined.contains(&k.vk) } else { held(k.with) };
        // Keys with a `long` action here: their `tap` actions wait for the release.
        let mut long_keys: Vec<Key> = Vec::new();
        for (i, b) in binds.list.iter().enumerate().filter(|(_, b)| b.mode == Mode::Long) {
            long_keys.extend(b.keys.iter().filter(|k| live(i, b, k)).copied());
        }
        let mut out = Pressed::default();
        let mut toggled_minigame = false;
        for (i, (bind, each)) in binds.list.iter().zip(self.each.iter_mut()).enumerate() {
            let keys: Vec<&Key> = bind.keys.iter().filter(|k| live(i, bind, k)).collect();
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
                Out::Walk => out.walk = true,
                Out::LeftDrag => out.drag[0] = true,
                Out::RightDrag => out.drag[1] = true,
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
            *axes = within_circle(*axes);
        }
        if out.walk {
            out.left = walk_stick(out.left, binds.walk_scale);
        }
        self.holds.retain(|h| raw(&h.key));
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
        // larpcity's flight keys' names for the keypad's + and -.
        assert_eq!((parse_vk("NUMADD"), parse_vk("NumSubtract"), parse_vk("NumMultiply")), (Some(0x6B), Some(0x6D), Some(0x6A)));
        assert_eq!((parse_vk("NumDivide"), parse_vk("NumDecimal"), parse_vk("Num10")), (Some(0x6F), Some(0x6E), None));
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
        assert_eq!(n, 178);
        assert_eq!(keys(&b, Ctx::Aim, "scope_in"), vec![Key { vk: WHEEL_UP, with: 0x10 }]);
        assert_eq!(keys(&b, Ctx::Vehicle, "accelerate"), ks(&["W"]));
        assert_eq!(b.mouse_mode(Ctx::TabMenu), MouseMode::Point);
        // 1.3 RC4 keymap: the mouse turns the camera in minigames too (was hold).
        assert_eq!(b.mouse_mode(Ctx::Minigame), MouseMode::Camera);
        assert_eq!(b.mouse_mode(Ctx::Foot), MouseMode::Camera);
        assert_eq!((b.long, b.stick_speed), (Duration::from_millis(600), 1.0));
    }

    /// 1.3: the simple controller layout's keys of then (bindings.txt, Classic's) merged into the keymap where they pressed the
    /// same pad input and take no situation's own key. 1.3 RC4: V left map (M alone), the look keys are I K J L.
    #[test]
    fn the_merged_keymap_has_the_simple_layouts_keys() {
        let b = binds("");
        assert_eq!(keys(&b, Ctx::General, "pad_y"), ks(&["F"]));
        assert_eq!(keys(&b, Ctx::General, "pad_rb"), ks(&["Q"]));
        assert_eq!(keys(&b, Ctx::General, "pad_ls"), ks(&["Ctrl"]));
        assert_eq!(keys(&b, Ctx::General, "map"), ks(&["M"]));
        for (name, key) in [("dpad_up", "Up"), ("dpad_down", "Down"), ("dpad_left", "Left"), ("dpad_right", "Right")] {
            assert_eq!(keys(&b, Ctx::General, name), ks(&[key]), "{name}");
        }
        // 1.3 RC5 (owner): Shift leans forward on a bike, the handbrake is Space alone.
        assert_eq!(keys(&b, Ctx::Vehicle, "handbrake"), ks(&["Space"]));
        // Detonate J; the look keys (the right stick) I K J L as the shipped controls.ini binds them (its rs_* lines);
        // the situations' own keys; melee X (1.3 RC4).
        assert_eq!(keys(&b, Ctx::General, "detonate"), ks(&["J"]));
        let shipped = binds(KEYMAP);
        for (look, key) in [("look_up", "I"), ("look_down", "K")] {
            assert_eq!(keys(&shipped, Ctx::General, look), ks(&[key]), "{look}");
        }
        // RC4 owner: no look left/right keys on mouse and keyboard (the mouse looks); J stays detonate alone.
        assert!(keys(&shipped, Ctx::General, "look_left").is_empty() && keys(&shipped, Ctx::General, "look_right").is_empty());
        assert_eq!(keys(&b, Ctx::Aircraft, "pitch_down"), ks(&["I"]));
        assert_eq!(keys(&b, Ctx::Vehicle, "refuel"), ks(&["Q"]));
        assert_eq!(keys(&b, Ctx::Foot, "melee"), ks(&["X"]));
        // A 1.2 controls.ini (the keymap of then, whole) has no lines for the new [general] inputs: the
        // keymap's come in; its own map and handbrake lines stay as they are.
        let general = KEYMAP.find("[general]").unwrap();
        let foot = KEYMAP.find("[foot]").unwrap();
        let old_general: String = KEYMAP[general..foot]
            .lines()
            .filter(|l| !(l.starts_with("pad_y") || l.starts_with("pad_rb") || l.starts_with("pad_ls") || l.starts_with("dpad_") || l.starts_with("rs_")))
            .map(|l| format!("{}\n", if l.starts_with("map =") { "map = M | held" } else { l }))
            .collect();
        let old = format!("{}{}{}", &KEYMAP[..general], old_general, &KEYMAP[foot..]).replace("handbrake = Space, Shift |", "handbrake = Space |");
        let o = binds(&old);
        assert_eq!(keys(&o, Ctx::General, "pad_y"), ks(&["F"]));
        assert_eq!(keys(&o, Ctx::General, "dpad_left"), ks(&["Left"]));
        assert_eq!(keys(&o, Ctx::General, "map"), ks(&["M"]));
        assert_eq!(keys(&o, Ctx::Vehicle, "handbrake"), ks(&["Space"]));
        // A key the file binds in [general] leaves the new line there: F as its phone.
        let mine = binds("[general]\nphone = F | tap\n");
        assert!(keys(&mine, Ctx::General, "pad_y").is_empty());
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
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["R"], t).buttons, X);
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
        // Ctrl: crouch on a short press (at its release), rest once held 600 ms; both B on the
        // game's default scheme ([general]'s Ctrl, L3, is not [foot]'s), both L3 on Classic.
        for (scheme, button) in [(Scheme::Default, B), (Scheme::Classic, LEFT_STICK)] {
            let mut b = binds("");
            b.use_scheme(scheme);
            let t0 = Instant::now();
            let ms = |n: u64| t0 + Duration::from_millis(n);
            let mut s = State::new();
            let pressed = |s: &mut State, down: &[&str], t| at(&b, s, Ctx::Foot, down, t).buttons;
            assert_eq!(pressed(&mut s, &["Ctrl"], ms(0)), 0);
            assert_eq!(pressed(&mut s, &[], ms(100)), button);
            assert_eq!(pressed(&mut s, &[], ms(250)), 0);
            assert_eq!(pressed(&mut s, &["Ctrl"], ms(1000)), 0);
            assert_eq!(pressed(&mut s, &["Ctrl"], ms(1500)), 0);
            assert_eq!(pressed(&mut s, &["Ctrl"], ms(1650)), button);
            // Released after the long press: no tap.
            assert_eq!(pressed(&mut s, &[], ms(1700)), 0);
        }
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
        let d = std::f32::consts::FRAC_1_SQRT_2;
        assert_eq!((p.left, p.right, p.left_trigger, p.right_trigger), ([d, d], [-1.0, 0.0], 1.0, 0.0));
        // J was detonate's: no longer.
        assert_eq!(keys(&b, Ctx::General, "detonate"), Vec::<Key>::new());
    }

    /// R5: a diagonal from keys is as long as a straight push (W+D walks no faster than W).
    #[test]
    fn a_diagonal_stays_within_the_circle() {
        let b = binds("");
        let t = Instant::now();
        let len = |v: [f32; 2]| v[0].hypot(v[1]);
        let straight = at(&b, &mut State::new(), Ctx::Foot, &["W"], t).left;
        assert_eq!(straight, [0.0, 1.0]);
        for down in [&["W", "D"][..], &["W", "A"], &["S", "D"], &["S", "A"]] {
            let p = at(&b, &mut State::new(), Ctx::Foot, down, t);
            assert!(len(p.left) <= 1.0 + 1e-6 && len(p.left) > 0.999, "{down:?}: {:?}", p.left);
        }
        // The look keys (I and L in [minigame]) too.
        let p = at(&b, &mut State::new(), Ctx::Minigame, &["I", "L"], t);
        assert!(len(p.right) <= 1.0 + 1e-6, "{:?}", p.right);
        assert_eq!(within_circle([0.5, 0.5]), [0.5, 0.5], "inside the circle: as it is");
        assert_eq!(within_circle([-1.0, 0.0]), [-1.0, 0.0]);
    }

    /// The weapon wheel's key held: the wheel opens ([tab_menu]) and the key stays the wheel's (LB) until let go,
    /// even where [tab_menu] gives that key to something else (#280's file: Q long for the wheel, Q tab switch).
    #[test]
    fn a_held_key_survives_a_situation_change() {
        let file = "[general]\nholster = Q | tap\nweapon_menu = Q | long\n[foot]\ncover = E\n[tab_menu]\nkeep_open = Tab | held\nswitch_tab = Q | held\n";
        let b = binds(file);
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut s = State::new();
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["Q"], ms(0)).buttons, 0, "holster waits for the release");
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["Q"], ms(650)).buttons, LEFT_SHOULDER, "long: the wheel opens");
        // The wheel is open: [tab_menu]. Q stays LB (the wheel open), not RB (switch_tab).
        for n in [660, 700, 1500, 3000] {
            assert_eq!(at(&b, &mut s, Ctx::TabMenu, &["Q"], ms(n)).buttons, LEFT_SHOULDER, "{n} ms");
        }
        // Let go: no holster tap (held past the long press), the wheel closes.
        assert_eq!(at(&b, &mut s, Ctx::TabMenu, &[], ms(3010)).buttons, 0);
        // The keymap's Tab: LB on foot and in the wheel.
        let b = binds("");
        let mut s = State::new();
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["Tab"], ms(0)).buttons, LEFT_SHOULDER);
        assert_eq!(at(&b, &mut s, Ctx::TabMenu, &["Tab"], ms(10)).buttons, LEFT_SHOULDER);
        // W held from before the wheel: [foot] is not in play there, so W is [tab_menu]'s D-pad Up at once, as
        // before; the [general] key (Tab) keeps its binding.
        let mut s = State::new();
        let p = at(&b, &mut s, Ctx::Foot, &["Tab", "W"], ms(0));
        assert_eq!((p.buttons, p.left), (LEFT_SHOULDER, [0.0, 1.0]));
        let p = at(&b, &mut s, Ctx::TabMenu, &["Tab", "W"], ms(10));
        assert_eq!((p.buttons, p.left), (LEFT_SHOULDER | UP, [0.0, 0.0]));
        // Mouse4, the keymap's other wheel key, the same.
        let mut s = State::new();
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["Mouse4"], ms(0)).buttons, LEFT_SHOULDER);
        assert_eq!(at(&b, &mut s, Ctx::TabMenu, &["Mouse4"], ms(10)).buttons, LEFT_SHOULDER);
    }

    /// After a situation change a new press takes the new situation's binding; a held key whose section left
    /// play takes the new one's at once (W out of a car walks, it does not keep pressing the throttle, RT).
    #[test]
    fn a_new_press_after_the_change_uses_the_new_section() {
        let file = "[general]\nweapon_menu = Q | held\n[foot]\ncover = E\n[tab_menu]\nswitch_tab = Q | held\n";
        let b = binds(file);
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut s = State::new();
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["Q"], ms(0)).buttons, LEFT_SHOULDER);
        assert_eq!(at(&b, &mut s, Ctx::TabMenu, &["Q"], ms(10)).buttons & LEFT_SHOULDER, LEFT_SHOULDER);
        // Let go: nothing held over.
        assert_eq!(at(&b, &mut s, Ctx::TabMenu, &[], ms(20)).buttons, 0);
        // A key let go in the poll the situation changed: its tap (at the release) still comes.
        let t = binds("[general]\nholster = Q | tap\nweapon_menu = Q | long\n[foot]\ncover = E\n[tab_menu]\nswitch_tab = Q\n");
        let mut h = State::new();
        assert_eq!(at(&t, &mut h, Ctx::Foot, &["Q"], ms(0)).buttons, 0);
        assert_eq!(at(&t, &mut h, Ctx::TabMenu, &[], ms(50)).buttons, LEFT_SHOULDER, "holster's tap");
        // Pressed again in the wheel (opened by a pad): [tab_menu]'s Q, RB, and keep_open's LB (the wheel's key).
        assert_eq!(at(&b, &mut s, Ctx::TabMenu, &["Q"], ms(30)).buttons, LEFT_SHOULDER | RIGHT_SHOULDER);
        // Out of a car with W held: the throttle stops, W walks.
        let b = binds("");
        let mut s = State::new();
        assert_eq!(at(&b, &mut s, Ctx::Vehicle, &["W"], ms(0)).right_trigger, 1.0);
        let p = at(&b, &mut s, Ctx::Foot, &["W"], ms(10));
        assert_eq!((p.right_trigger, p.left), (0.0, [0.0, 1.0]));
        // A menu opening or closing: held keys take the new situation's binding (a right click that closed the
        // map does not go on pressing [menu]'s B, crouch, in the world: it aims).
        let mut s = State::new();
        assert_eq!(at(&b, &mut s, Ctx::Menu, &["Mouse2"], ms(0)).buttons, B);
        let p = at(&b, &mut s, Ctx::Foot, &["Mouse2"], ms(10));
        assert_eq!((p.buttons, p.left_trigger), (0, 1.0));
        // Esc into the pause menu: [menu]'s back, as before.
        let mut s = State::new();
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["Esc"], ms(0)).buttons, MENU);
        assert_eq!(at(&b, &mut s, Ctx::Menu, &["Esc"], ms(10)).buttons, B);
        // A focus loss lets every key go (nothing held reaches `step`); back, the situation's own binding.
        let mut s = State::new();
        at(&b, &mut s, Ctx::Foot, &["Q"], ms(0));
        assert_eq!(at(&b, &mut s, Ctx::Foot, &[], ms(10)), Pressed::default());
        assert_eq!(at(&b, &mut s, Ctx::Vehicle, &["Q"], ms(20)).buttons, X, "refuel: Q in a car");
    }

    /// The minigame toggle held over several polls switches once (before 1.3 RC5 the [minigame] section's own
    /// mini_game took the held key at the next poll and switched back).
    #[test]
    fn a_held_toggle_switches_once() {
        let b = binds("");
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut s = State::new();
        for n in [0, 8, 16, 24, 80] {
            let ctx = s.ctx(Ctx::Foot);
            at(&b, &mut s, ctx, &["U"], ms(n));
            assert_eq!(s.ctx(Ctx::Foot), Ctx::Minigame, "{n} ms");
        }
        at(&b, &mut s, Ctx::Minigame, &[], ms(100));
        at(&b, &mut s, Ctx::Minigame, &["U"], ms(200));
        at(&b, &mut s, Ctx::Foot, &["U"], ms(208));
        assert_eq!(s.ctx(Ctx::Foot), Ctx::Foot);
    }

    /// 1.3 RC5's added keys (after Delusion main's hardwired ones, bindable here): P pauses, CapsLock focuses, Mouse4
    /// opens the wheel, Mouse5 takes cover; each the only binding of its key in its section and the situations over it.
    #[test]
    fn the_added_default_keys_clash_with_nothing() {
        let b = binds(KEYMAP);
        for (ctx, name, key, out) in [
            (Ctx::General, "pause", "P", P(MENU)),
            (Ctx::General, "focus", "CapsLock", P(LEFT_STICK | RIGHT_STICK)),
            (Ctx::General, "weapon_menu", "Mouse4", P(LEFT_SHOULDER)),
            (Ctx::TabMenu, "keep_open", "Mouse4", P(LEFT_SHOULDER)),
            (Ctx::Foot, "cover", "Mouse5", P(RIGHT_SHOULDER)),
        ] {
            let k = ks(&[key])[0];
            assert!(keys(&b, ctx, name).contains(&k), "[{}] {name}", ctx.name());
            let with: Vec<(Ctx, &str)> = b.list.iter().filter(|x| x.keys.contains(&k)).map(|x| (x.ctx, x.name)).collect();
            // [general]'s key: no situation binds it (but [menu], whose own tab keys are Mouse4 and Mouse5, and
            // [tab_menu]'s keep_open: the wheel's); [foot]'s: nor [aim] over it.
            for &(c, n) in &with {
                let fine = (c, n) == (ctx, name) || c == Ctx::Menu || (c, n) == (Ctx::TabMenu, "keep_open") || (c, n) == (Ctx::General, "weapon_menu");
                assert!(fine, "{key}: [{}] {n} too", c.name());
            }
            let pressed_in = if ctx == Ctx::General { Ctx::Foot } else { ctx };
            let p = at(&b, &mut State::new(), pressed_in, &[key], Instant::now());
            assert_eq!(p.buttons, if let P(bits) = out { bits } else { 0 }, "{key}");
        }
    }

    /// No key does two things in one section of the keymap: one action a key, or one pad input by its hows (a tap
    /// and its long press: crouch and rest on Ctrl, the phone and waink on Y).
    #[test]
    fn no_key_clashes_within_a_section() {
        let b = binds(KEYMAP);
        for (ctx, _) in SECTIONS {
            let here: Vec<&Bind> = b.list.iter().filter(|x| x.ctx == ctx).collect();
            for x in &here {
                for k in &x.keys {
                    for y in here.iter().filter(|y| y.name != x.name && y.keys.contains(k)) {
                        assert!(x.out == y.out && x.mode != y.mode, "[{}] {}: {} and {}", ctx.name(), key_name(*k), x.name, y.name);
                    }
                }
            }
        }
        // 1.3 RC5 (owner): Shift / Ctrl lean on bikes; G the landing gear and H the bell, Q and Ctrl nothing else there;
        // F detaches the parachute, E brakes it.
        let t = Instant::now();
        let press = |ctx: Ctx, key: &str| at(&b, &mut State::new(), ctx, &[key], t);
        for ctx in [Ctx::Vehicle, Ctx::Bicycle] {
            assert_eq!(press(ctx, "Shift").left, [0.0, 1.0], "{ctx:?} Shift");
            assert_eq!(press(ctx, "Ctrl").left, [0.0, -1.0], "{ctx:?} Ctrl");
            assert_eq!(press(ctx, "Ctrl").buttons, 0, "{ctx:?} Ctrl: no L3");
        }
        assert_eq!((press(Ctx::Vehicle, "Space").buttons, press(Ctx::Vehicle, "Z").buttons, press(Ctx::Bicycle, "V").buttons), (A, B, A));
        assert_eq!((press(Ctx::Aircraft, "G").buttons, press(Ctx::Bicycle, "H").buttons), (LEFT_STICK, LEFT_STICK));
        for ctx in [Ctx::Aircraft, Ctx::Bicycle] {
            assert_eq!(press(ctx, "Q"), Pressed::default(), "{ctx:?} Q fires nothing");
        }
        assert_eq!(press(Ctx::Aircraft, "Ctrl"), Pressed::default(), "no L3 (landing gear) on Ctrl");
        assert_eq!((press(Ctx::Parachute, "F").buttons, press(Ctx::Parachute, "E").right_trigger), (Y, 1.0));
        // Q is still RB where it was: cover on foot.
        assert_eq!(press(Ctx::Foot, "Q").buttons, RIGHT_SHOULDER);
    }

    /// Windows' Alt+Enter (borderless) presses no pad_a (Enter, A: a jump); Alt+Tab no wheel. Enter alone does.
    #[test]
    fn alt_enter_is_windows_not_a_jump() {
        let b = binds("");
        let t = Instant::now();
        assert_eq!(at(&b, &mut State::new(), Ctx::Foot, &["Enter"], t).buttons, A);
        assert_eq!(at(&b, &mut State::new(), Ctx::Foot, &["Alt", "Enter"], t).buttons, 0);
        assert_eq!(at(&b, &mut State::new(), Ctx::Foot, &["Alt", "Tab"], t).buttons, 0);
        // Enter held first, then Alt: the hold stays (the key was pressed as itself).
        let mut s = State::new();
        at(&b, &mut s, Ctx::Foot, &["Enter"], t);
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["Enter", "Alt"], t + Duration::from_millis(10)).buttons, A);
        // A file's own Alt+Enter binding still gets it.
        let b = binds("[general]\npad_x = Alt+Enter\n");
        assert_eq!(at(&b, &mut State::new(), Ctx::Foot, &["Alt", "Enter"], t).buttons, X);
    }

    /// #280: [tab_menu]'s keep_open has the wheel's keys: an older file's (no keep_open line), a remapped key.
    #[test]
    fn the_wheel_keys_keep_it_open() {
        // The keymap: Tab and Mouse4 both, nothing added.
        let b = binds("");
        assert_eq!(keys(&b, Ctx::TabMenu, "keep_open"), ks(&["Tab", "Mouse4"]));
        assert!(b.kept_open.is_empty());
        // A 1.2 controls.ini: no sections, the wheel on Tab and Mouse3; no [tab_menu] lines.
        let b = binds("weapon_wheel = Tab, Mouse3\n");
        assert_eq!(keys(&b, Ctx::TabMenu, "keep_open"), ks(&["Tab", "Mouse4", "Mouse3"]));
        assert_eq!(b.kept_open, ks(&["Mouse3"]));
        // An RC4.1 controls.ini (keep_open = Tab) with the new wheel line: Mouse4 added.
        let b = binds("[general]\nweapon_menu = Tab, Mouse4 | held\n[tab_menu]\nkeep_open = Tab | held\n");
        assert_eq!(keys(&b, Ctx::TabMenu, "keep_open"), ks(&["Tab", "Mouse4"]));
        assert_eq!(b.kept_open, ks(&["Mouse4"]));
        // A file whose [tab_menu] gave Tab elsewhere and has no keep_open: Tab back on keep_open.
        let b = binds("[tab_menu]\nback = Tab\n");
        assert_eq!(keys(&b, Ctx::TabMenu, "keep_open"), ks(&["Mouse4", "Tab"]));
        // Remapped to Q (#280's tester): keep_open Tab and Q; Q leaves no default of [tab_menu].
        let b = binds("[general]\nweapon_menu = Q | long\n[tab_menu]\nkeep_open = Tab | held\n");
        assert_eq!(keys(&b, Ctx::TabMenu, "keep_open"), ks(&["Tab", "Q"]));
        assert_eq!(key_name(b.kept_open[0]), "Q");
        assert!(b.list.iter().filter(|x| x.ctx == Ctx::TabMenu && x.name != "keep_open").all(|x| !x.keys.contains(&ks(&["Q"])[0])));
        // The wheel prompt's LB shows Q too; a new press of Q in the wheel holds it open.
        assert_eq!(b.keys_in(Ctx::TabMenu, P(LEFT_SHOULDER)), vec![0x09, b'Q']);
        assert_eq!(at(&b, &mut State::new(), Ctx::TabMenu, &["Q"], Instant::now()).buttons, LEFT_SHOULDER);
        // With native input the wheel's open key is the game's (INPUT_OPEN_WHEEL_MENU = Q) and keep_open, on the
        // stand-in pad, keeps Q: held into the wheel it presses LB there (native's open key has no binding here).
        let mut n = binds("[general]\nweapon_menu = Q\n[foot]\ncover = E\n");
        let text = n.take_native();
        assert!(text.contains("INPUT_OPEN_WHEEL_MENU = Q\n"), "{text}");
        assert!(keys(&n, Ctx::General, "weapon_menu").is_empty());
        assert_eq!(keys(&n, Ctx::TabMenu, "keep_open"), ks(&["Tab", "Mouse4", "Q"]));
        let t0 = Instant::now();
        let mut s = State::new();
        assert_eq!(at(&n, &mut s, Ctx::Foot, &["Q"], t0).buttons, 0);
        assert_eq!(at(&n, &mut s, Ctx::TabMenu, &["Q"], t0 + Duration::from_millis(10)).buttons, LEFT_SHOULDER);
        // ... and where Q also holsters (a tap, held over): keep_open (LB, held) still joins.
        let mut n = binds("[general]\nholster = Q | tap\nweapon_menu = Q | long\n[foot]\ncover = E\n");
        n.take_native();
        let mut s = State::new();
        at(&n, &mut s, Ctx::Foot, &["Q"], t0);
        assert_eq!(at(&n, &mut s, Ctx::TabMenu, &["Q"], t0 + Duration::from_millis(700)).buttons & LEFT_SHOULDER, LEFT_SHOULDER);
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
        assert_eq!(b.keys_in(Ctx::Vehicle, P(X)), vec![b'Q', b'X']);
        // #231: the wheel's tab switches on RB (E since 1.3 RC4, Q before); Enter and Backspace are A and B everywhere.
        assert_eq!(out(Ctx::TabMenu, "switch_tab"), P(RIGHT_SHOULDER));
        assert_eq!(at(&b, &mut State::new(), Ctx::TabMenu, &["E"], Instant::now()).buttons, RIGHT_SHOULDER);
        assert_eq!(at(&b, &mut State::new(), Ctx::Foot, &["Enter"], Instant::now()).buttons, A);
        assert_eq!(at(&b, &mut State::new(), Ctx::Foot, &["Backspace"], Instant::now()).buttons, B);
        // pad_* and dpad_* read in every section, and only a bound one joins the list ([general]'s D-pad
        // arrows are the keymap's own since 1.3).
        let (mine, problems) = Binds::parse("[bicycle]
pad_rt = W
[foot]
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
        // 1.3 RC4: holster (LB tapped) has no key, X is melee (X); Tab held is LB, and LB's only key cap.
        let t = Instant::now();
        let mut s = State::new();
        assert!(keys(&b, Ctx::General, "holster").is_empty());
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["X"], t).buttons, X);
        assert_eq!(b.keys_in(Ctx::Foot, P(LEFT_SHOULDER)), vec![0x09, 0x05]);
        // Z in a car: duck (B; Ctrl leans back since 1.3 RC5); G: objective (D-pad Down); J: detonate (D-pad Right).
        assert_eq!(at(&b, &mut s, Ctx::Vehicle, &["Z"], t + Duration::from_secs(3)).buttons, B);
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["G"], t + Duration::from_secs(1)).buttons, DOWN);
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["J"], t + Duration::from_secs(2)).buttons, RIGHT);
        // Every action presses something but quick_nav (and `none`, which is for that).
        let none: Vec<&str> = b.list.iter().filter(|x| x.out == Nothing && x.name != "none").map(|x| x.name).collect();
        assert_eq!(none, ["quick_nav"]);
    }

    /// 1.3: the keys press the game's default control scheme's buttons (a player's report on 1.2.4.2
    /// and the game's control data); `control_scheme = classic` the Classic scheme's, as up to 1.2.4.2.
    #[test]
    fn the_keys_press_the_game_schemes_buttons() {
        assert_eq!(scheme(None), Scheme::Default);
        assert_eq!(scheme(Some(" Standard ")), Scheme::Default);
        assert_eq!(scheme(Some("default")), Scheme::Default);
        assert_eq!(scheme(Some("CLASSIC")), Scheme::Classic);
        assert_eq!(scheme(Some("modern")), Scheme::Default);
        let t = Instant::now();
        let press = |b: &Binds, ctx: Ctx, key: &str| at(b, &mut State::new(), ctx, &[key], t).buttons;
        // Default: Shift runs (L3), Space jumps (A), X is melee (V up to 1.3 RC3) and R reload (X), E interacts (Y),
        // Q is cover (RB); C crouches and Z rests (B, at the release of a tap / once held).
        let b = binds("");
        for (key, button) in [("Shift", LEFT_STICK), ("Space", A), ("X", X), ("R", X), ("E", Y), ("Q", RIGHT_SHOULDER)] {
            assert_eq!(press(&b, Ctx::Foot, key), button, "{key}");
        }
        // C shares crouch with Ctrl, whose long press is rest: the tap comes at the release.
        let mut s = State::new();
        at(&b, &mut s, Ctx::Foot, &["C"], t);
        assert_eq!(at(&b, &mut s, Ctx::Foot, &[], t + Duration::from_millis(50)).buttons, B);
        let mut s = State::new();
        at(&b, &mut s, Ctx::Foot, &["Z"], t);
        assert_eq!(at(&b, &mut s, Ctx::Foot, &["Z"], t + Duration::from_millis(700)).buttons, B);
        let out = |b: &Binds, ctx: Ctx, name: &str| bind(b, ctx, name).out;
        assert_eq!(out(&b, Ctx::Foot, "rest"), P(B));
        // The other sections: melee X (key X) in a car, on a bicycle and swimming; Space bunnyhops (B); swimming as on foot.
        assert_eq!([press(&b, Ctx::Vehicle, "X"), press(&b, Ctx::Bicycle, "X"), press(&b, Ctx::Swim, "X")], [X, X, X]);
        assert_eq!(press(&b, Ctx::Bicycle, "Space"), B);
        assert_eq!([press(&b, Ctx::Swim, "Shift"), press(&b, Ctx::Swim, "Space"), press(&b, Ctx::Swim, "Ctrl")], [LEFT_STICK, A, B]);
        // The same on both: the vehicles' handbrake (A), headlights (B), refuel (X, Q its prompt's key).
        assert_eq!(press(&b, Ctx::Vehicle, "Space"), A);
        assert_eq!(b.keys_in(Ctx::Vehicle, P(X)), vec![b'Q', b'X']);
        // The prompts' key caps follow: A is Space on foot, L3 Shift, X X then R, B Ctrl.
        assert_eq!(b.keys_in(Ctx::Foot, P(A))[0], 0x20);
        assert_eq!(b.keys_in(Ctx::Foot, P(LEFT_STICK))[0], 0x10);
        assert_eq!(b.keys_in(Ctx::Foot, P(X)), vec![b'X', b'R']);
        assert_eq!(b.keys_in(Ctx::Foot, P(B))[0], 0x11);
        // Classic: as up to 1.2.4.2.
        let mut c = binds("");
        c.use_scheme(Scheme::Classic);
        for (key, button) in [("Shift", A), ("Space", X), ("X", B), ("R", B), ("E", Y), ("Q", RIGHT_SHOULDER)] {
            assert_eq!(press(&c, Ctx::Foot, key), button, "{key}");
        }
        assert_eq!((out(&c, Ctx::Foot, "crouch"), out(&c, Ctx::Foot, "rest")), (P(LEFT_STICK), P(LEFT_STICK)));
        assert_eq!((press(&c, Ctx::Vehicle, "X"), press(&c, Ctx::Bicycle, "Space"), press(&c, Ctx::Bicycle, "X")), (B, X, B));
        assert_eq!([press(&c, Ctx::Swim, "Shift"), press(&c, Ctx::Swim, "Space")], [A, X]);
        // Only those actions differ.
        let differ: Vec<(Ctx, &str)> = b.list.iter().zip(&c.list).filter(|(d, k)| d.out != k.out).map(|(d, _)| (d.ctx, d.name)).collect();
        assert_eq!(differ.len(), CLASSIC.len(), "{differ:?}");
        // 1.2.4.2's controls.ini for the default scheme (its tables were Classic's): its lines give the keys
        // to the actions whose Classic button does the wanted thing, and carry control_scheme = classic,
        // so 1.3 reads it as 1.2.4.2 did; the keys then press what 1.3's default does with its keys for the same
        // actions (melee: V then, X everywhere in 1.3 RC4's keymap).
        let workaround = "[mouse]\ncontrol_scheme = classic\n[foot]\nrun = Space\njump = V, R\ncrouch = Shift\nrest =\n\
                          melee = Ctrl, C | tap\nreload = Ctrl, Z | long\n[vehicle]\nmelee =\npad_x = V\n\
                          [bicycle]\nbunnyhop = V\nmelee = Space\n";
        let ini = parse_ini(workaround);
        let mut w = binds(workaround);
        w.use_scheme(scheme(ini.get("control_scheme").map(String::as_str)));
        for (ctx, then, now) in [
            (Ctx::Foot, "Shift", "Shift"),
            (Ctx::Foot, "Space", "Space"),
            (Ctx::Foot, "V", "X"),
            (Ctx::Foot, "R", "R"),
            (Ctx::Vehicle, "V", "X"),
            (Ctx::Bicycle, "Space", "Space"),
            (Ctx::Bicycle, "V", "X"),
        ] {
            assert_eq!(press(&w, ctx, then), press(&b, ctx, now), "{ctx:?} {then} / {now}");
        }
        let mut s = State::new();
        at(&w, &mut s, Ctx::Foot, &["C"], t);
        assert_eq!(at(&w, &mut s, Ctx::Foot, &[], t + Duration::from_millis(50)).buttons, B);
        let mut s = State::new();
        at(&w, &mut s, Ctx::Foot, &["Z"], t);
        assert_eq!(at(&w, &mut s, Ctx::Foot, &["Z"], t + Duration::from_millis(700)).buttons, B);
    }

    #[test]
    fn mouse1_melee_as_written() {
        let t = Instant::now();
        // The keymap (1.3 RC4): melee is X alone, so a left click on foot shoots (RT) alone.
        let b = binds("");
        let p = at(&b, &mut State::new(), Ctx::Foot, &["Mouse1"], t);
        assert_eq!((p.buttons & X, p.right_trigger), (0, 1.0));
        // A file with Mouse1 on melee and shoot (as the keymap had it up to 1.3 RC3, melee Mouse1 and V; shoot's line
        // too, or the file's Mouse1 would leave [foot]'s shoot) does what it says: a left click is melee (X) and shoot (RT).
        let b = binds("[foot]\nmelee = Mouse1, X\nshoot = Mouse1\n");
        assert_eq!(keys(&b, Ctx::Foot, "melee"), ks(&["Mouse1", "X"]));
        let p = at(&b, &mut State::new(), Ctx::Foot, &["Mouse1"], t);
        assert_eq!((p.buttons & X, p.right_trigger), (X, 1.0));
        // An old file's melee_on_mouse1 line is no longer read and is no unknown line.
        let (b, problems) = Binds::parse("melee_on_mouse1 = separate\n[mouse]\nmelee_on_mouse1 = with_shoot\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(keys(&b, Ctx::Foot, "melee"), ks(&["X"]));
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
            "INPUT_MELEE_ATTACK = X\n",
            "INPUT_MAP = M\n",
            "INPUT_PHONE = Y\n",
            "INPUT_VEH_ACCELERATE = none, W\n",
            "INPUT_VEH_ATTACK = none, Mouse1\n",
            "INPUT_VEH_HEADLIGHT_NEXT = L\n",
            "INPUT_VEH_DUCK = Z\n",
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
        // 1.3 RC4 keymap: holster unbound (X melees).
        assert!(keys(&b, Ctx::General, "holster").is_empty());
        // A combination has no native name: it stays the stand-in pad's.
        assert_eq!(keys(&b, Ctx::Aim, "scope_in"), vec![Key { vk: WHEEL_UP, with: 0x10 }]);
        assert_eq!(native_key(Key { vk: 0xBE, with: 0 }).as_deref(), Some("0xBE"));
        assert_eq!(native_key(Key { vk: 0x63, with: 0 }).as_deref(), Some("Numpad3"));
    }

    /// larpcity's walk: held, the move keys' left stick is as long as `walk_scale` (0.4 unless said), its
    /// direction kept; alone it moves nothing; in a vehicle the key is the section's (G: the horn there).
    #[test]
    fn walk_shortens_the_left_stick() {
        let t = Instant::now();
        let b = binds("[foot]\nwalk = G\n[vehicle]\nhorn = G\n");
        assert_eq!(b.walk_scale, 0.4);
        let len = |v: [f32; 2]| v[0].hypot(v[1]);
        let p = at(&b, &mut State::new(), Ctx::Foot, &["W", "G"], t);
        assert!(p.walk && (p.left[1] - 0.4).abs() < 1e-6 && p.left[0] == 0.0, "{p:?}");
        let p = at(&b, &mut State::new(), Ctx::Foot, &["W", "D", "G"], t);
        assert!((len(p.left) - 0.4).abs() < 1e-5 && (p.left[0] - p.left[1]).abs() < 1e-6, "{p:?}");
        assert_eq!(at(&b, &mut State::new(), Ctx::Foot, &["G"], t), Pressed { walk: true, ..Pressed::default() });
        // Aiming on foot walks too ([aim] lies over [foot]); in a vehicle G is the horn.
        assert!((len(at(&b, &mut State::new(), Ctx::Aim, &["S", "G"], t).left) - 0.4).abs() < 1e-6);
        let p = at(&b, &mut State::new(), Ctx::Vehicle, &["G"], t);
        assert_eq!((p.walk, p.buttons), (false, LEFT_STICK));
        // walk_scale from [mouse], held within 0.1 - 0.95.
        assert_eq!(binds("[mouse]\nwalk_scale = 0.6\n").walk_scale, 0.6);
        assert_eq!(binds("[mouse]\nwalk_scale = 3\n").walk_scale, 0.95);
        assert_eq!(binds("walk_scale = 0.05\n").walk_scale, 0.1);
        assert_eq!(walk_stick([0.0, 0.0], 0.4), [0.0, 0.0]);
    }

    /// larpcity's puzzle drag keys: [general]'s, held in every situation (a section's own key wins), pressing
    /// no pad input of their own.
    #[test]
    fn the_drag_keys_say_which_stick() {
        let t = Instant::now();
        let b = binds("[general]\nleft_stick_drag = Mouse4\nright_stick_drag = R, Mouse5\n[foot]\nreload = B\n[mouse]\nstick_drag_range = 800\n");
        let p = at(&b, &mut State::new(), Ctx::Foot, &["R"], t);
        assert_eq!(p, Pressed { drag: [false, true], ..Pressed::default() }, "R, no longer reload's (X) nor the radio's");
        // A section's own key wins: the keymap's [foot] reload is R.
        let own = binds("[general]\nright_stick_drag = R\n");
        assert_eq!(at(&own, &mut State::new(), Ctx::Foot, &["R"], t).buttons, X);
        assert_eq!(at(&b, &mut State::new(), Ctx::Minigame, &["Mouse4"], t).drag, [true, false]);
        assert_eq!(at(&b, &mut State::new(), Ctx::Vehicle, &["Mouse5", "Mouse4"], t).drag, [true, true]);
        // The keymap binds none.
        assert_eq!(at(&binds(""), &mut State::new(), Ctx::Foot, &["Mouse4", "Mouse5"], t).drag, [false, false]);
    }

    /// larpcity's Classic PC keys, translated (`binds/larpcity_classic.txt`).
    const LARPCITY: &str = include_str!("binds/larpcity_classic.txt");

    /// The first key of each pad control that a key cap can name (as `larp_game::prompts` picks it: the
    /// keypad, the punctuation and the wheel have no cap), in situation `ctx`.
    fn caps(b: &Binds, ctx: Ctx) -> Vec<(Out, Option<u8>)> {
        let named = |vk: &u8| !matches!(*vk, WHEEL_UP | WHEEL_DOWN | 0x60..=0x6F | 0xBA..=0xDF);
        let buttons = [MENU, VIEW, A, B, X, Y, UP, DOWN, LEFT, RIGHT, LEFT_SHOULDER, RIGHT_SHOULDER, LEFT_STICK, RIGHT_STICK];
        let mut outs: Vec<Out> = buttons.iter().map(|&bit| Out::Buttons(bit)).collect();
        outs.extend([LT, RT, ls(Up), ls(Dn), ls(Lf), ls(Rt)]);
        outs.into_iter().map(|out| (out, b.keys_in(ctx, out).iter().copied().find(named))).collect()
    }

    /// larpcity's Classic PC layout reads whole, and its keys press what they pressed there.
    #[test]
    fn larpcitys_classic_keys_read_whole_and_press_its_pad() {
        let (b, problems) = Binds::parse(LARPCITY);
        assert!(problems.is_empty(), "{problems:#?}");
        let t = Instant::now();
        let press = |ctx: Ctx, key: &str| at(&b, &mut State::new(), ctx, &[key], t);
        for (key, out) in [
            ("Space", A),
            ("Shift", LEFT_STICK),
            ("Ctrl", B),
            ("B", X),
            ("F", Y),
            ("E", Y),
            ("Tab", LEFT_SHOULDER),
            ("Q", RIGHT_SHOULDER),
            ("Mouse3", RIGHT_SHOULDER),
            ("C", RIGHT_STICK),
            ("CapsLock", LEFT_STICK | RIGHT_STICK),
            ("V", VIEW),
            ("M", VIEW),
            ("Esc", MENU),
            ("P", MENU),
            ("T", UP),
            ("Enter", A),
            ("Backspace", B),
        ] {
            assert_eq!(press(Ctx::Foot, key).buttons, out, "on foot: {key}");
        }
        assert_eq!((press(Ctx::Foot, "Mouse2").left_trigger, press(Ctx::Foot, "Z").left_trigger), (1.0, 1.0));
        assert_eq!((press(Ctx::Foot, "Mouse1").right_trigger, press(Ctx::Foot, "X").right_trigger), (1.0, 1.0));
        assert_eq!((press(Ctx::Foot, "I").right, press(Ctx::Foot, "J").right), ([0.0, 1.0], [-1.0, 0.0]));
        // The wheel: the D-pad left (up) and right (down), a notch at a time.
        let notch = |ctx: Ctx, vk: u8| State::new().step(&b, ctx, |_| false, |n| n == vk, t).buttons;
        assert_eq!((notch(Ctx::Foot, WHEEL_UP), notch(Ctx::Foot, WHEEL_DOWN), notch(Ctx::Menu, WHEEL_UP)), (LEFT, RIGHT, LEFT));
        // At the wheel: W / X gas, S / Z / the right button the brake (LT), Space the handbrake, G the horn, Q the radio
        // (D-pad left), the left and middle buttons fire (RB), Shift / Ctrl lean (no L3, no B).
        let v = |key: &str| press(Ctx::Vehicle, key);
        assert_eq!((v("W").right_trigger, v("X").right_trigger), (1.0, 1.0));
        assert_eq!((v("S").left_trigger, v("Z").left_trigger, v("Mouse2").left_trigger), (1.0, 1.0, 1.0));
        assert_eq!((v("Space").buttons, v("G").buttons, v("Q").buttons, v("B").buttons), (A, LEFT_STICK, LEFT, X));
        assert_eq!((v("Mouse1").buttons, v("Mouse1").right_trigger, v("Mouse3").buttons), (RIGHT_SHOULDER, 0.0, RIGHT_SHOULDER));
        assert_eq!((v("Shift").left, v("Shift").buttons, v("Ctrl").left, v("Ctrl").buttons), ([0.0, 1.0], 0, [0.0, -1.0], 0));
        // Walking (G on foot) and the puzzle drag.
        assert!(press(Ctx::Foot, "G").walk && !press(Ctx::Vehicle, "G").walk);
        assert_eq!((press(Ctx::Foot, "Mouse4").drag, press(Ctx::Foot, "R").drag, press(Ctx::Menu, "Mouse5").drag), ([true, false], [false, true], [false, true]));
        assert_eq!(press(Ctx::Foot, "R").buttons, 0, "R is the drag's alone");
        // The pilot's seat: the numpad and W / S, the buttons the throttle, Space and Q fire, A / D the rudder (X / B).
        let f = |key: &str| press(Ctx::Aircraft, key);
        assert_eq!((f("Mouse1").right_trigger, f("NumAdd").right_trigger, f("Mouse2").left_trigger, f("NumSubtract").left_trigger), (1.0, 1.0, 1.0, 1.0));
        assert_eq!((f("Space").buttons, f("Q").buttons, f("A").buttons, f("Num9").buttons, f("G").buttons), (RIGHT_SHOULDER, RIGHT_SHOULDER, X, B, LEFT_STICK));
        assert_eq!((f("Num8").left, f("K").left, f("Num4").left), ([0.0, 1.0], [0.0, -1.0], [-1.0, 0.0]));
        // In menus the buttons are the triggers too (larpcity's), Ctrl goes back.
        assert_eq!((press(Ctx::Menu, "Mouse2").left_trigger, press(Ctx::Menu, "Mouse1").right_trigger, press(Ctx::Menu, "Ctrl").buttons), (1.0, 1.0, B));
    }

    /// The key caps: the icon movie is drawn as the situation is when the title loads it (the start's menus, a
    /// loading screen) and stays so, in the world too. With larpcity's keys the caps are larpcity's own list
    /// in the menus, on foot and with the situation unread alike, and the left trigger is the right button in a
    /// vehicle too (the taxi's "talk to the driver": a cap of Z, [menu]'s key in the keymap, before).
    #[test]
    fn larpcitys_key_caps_are_the_same_in_menus_and_on_foot() {
        let b = binds(LARPCITY);
        let k = |name: &str| Some(parse_vk(name).unwrap());
        let want: Vec<Option<u8>> = [
            "Esc", "V", "Space", "Ctrl", "B", "F", "Up", "Down", "Left", "Right", "Tab", "Q", "Shift", "C", "Mouse2", "Mouse1", "W", "S", "A",
            "D",
        ]
        .iter()
        .map(|n| k(n))
        .collect();
        for ctx in [Ctx::Menu, Ctx::Foot, Ctx::Unknown, Ctx::Aim] {
            let got: Vec<Option<u8>> = caps(&b, ctx).into_iter().map(|(_, vk)| vk).collect();
            assert_eq!(got, want, "{ctx:?}");
        }
        for ctx in [Ctx::Vehicle, Ctx::Bicycle, Ctx::TabMenu, Ctx::Swim, Ctx::Parachute, Ctx::Minigame] {
            assert_eq!(caps(&b, ctx).into_iter().find(|(o, _)| *o == LT).unwrap().1, k("Mouse2"), "{ctx:?}");
        }
        // The keymap's caps differ: LT is Z in [menu], the right button on foot.
        let keymap = binds("");
        let lt = |ctx| caps(&keymap, ctx).into_iter().find(|(o, _)| *o == LT).unwrap().1;
        assert_eq!((lt(Ctx::Menu), lt(Ctx::Foot), lt(Ctx::Vehicle)), (k("Z"), k("Mouse2"), k("S")));
    }

    /// A player's controls.ini on disk (`LARP_CHECK_CONTROLS_INI`, its path) reads whole: none of its
    /// lines would be said in the log as `controls.ini: ...` (an action unknown to its section, a key
    /// or a how this reader does not know, a [mouse] mode). Without the variable there is nothing to check.
    #[test]
    fn the_file_named_reads_whole() {
        let Ok(path) = std::env::var("LARP_CHECK_CONTROLS_INI") else {
            return;
        };
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let (_, problems) = Binds::parse(&text);
        assert!(problems.is_empty(), "{path}: {} lines this reader leaves out:\n{}", problems.len(), problems.join("\n"));
    }
}

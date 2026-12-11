//! Rebinding `controls.ini` while the game runs (F10's Controls page, `crate::settings`'s
//! `controls`, #213): the keys of each section's actions as they run, a key captured for an
//! action, the other actions of the section that already have that key, and the change written
//! into the file and given to the stand-in pad at once.
//!
//! After DelusionalWizard/Delusion (DelusionFix v1.7.2, `5651802`,
//! `larp-src/crates/larp-hle/src/modules/gameinput/mouse.rs` and `settings/menu.rs`,
//! GPL-3.0-or-later), itself from gamingwithhomie/larp and Darner (TrustNo1, GPL-3.0): its
//! capture of mouse buttons from window messages, its atomic save (a `.new` file, then a rename)
//! and its revision counter with a per-thread copy of the bindings ([`Live`]). Ours differs where
//! our file does: the writer ([`set_line`], [`reset_section`]) edits one line of one section and
//! keeps the rest of the file as it was (Delusion's file has no sections), and a key another action
//! of the section has is said before it is written (Delusion says nothing).
//!
//! With the native keyboard and mouse (`LARP_NATIVE_INPUT=1`, `crate::native_input`) the game's own
//! mapping table is patched once at the start: a rebind of an action that table takes
//! ([`super::NATIVE`]) is written to the file but takes effect at the next start.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use super::{Bind, Binds, Ctx, Dir, KEYMAP, Key, Mode, Out, SECTIONS, actions, parse_key, raw_extra, sections};
use super::super::{A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP, VIEW, X, Y};

/// A value swapped whole while readers run, with a revision each swap: a reader keeps its own copy
/// (a thread's [`RefCell`]) and takes the store's lock only when the revision moved, so the input
/// poll never waits on a rebind (Delusion's `CONFIG_REV`).
pub(in crate::modules::gameinput) struct Live<T> {
    rev: AtomicU64,
    slot: RwLock<Option<Arc<T>>>,
}

impl<T> Live<T> {
    pub(in crate::modules::gameinput) const fn new() -> Self {
        Self { rev: AtomicU64::new(0), slot: RwLock::new(None) }
    }

    /// The revision: 0 before the first value, one more each [`Self::set`].
    pub(in crate::modules::gameinput) fn rev(&self) -> u64 {
        self.rev.load(Ordering::Acquire)
    }

    /// `value` in place of the store's; its revision.
    pub(in crate::modules::gameinput) fn set(&self, value: T) -> u64 {
        let mut slot = self.slot.write().unwrap_or_else(PoisonError::into_inner);
        *slot = Some(Arc::new(value));
        self.rev.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// The value now, through the reader's `cache`: its copy while the revision has not moved.
    pub(in crate::modules::gameinput) fn cached(&self, cache: &RefCell<Option<(u64, Arc<T>)>>) -> Option<Arc<T>> {
        let rev = self.rev();
        if let Some((at, value)) = cache.borrow().as_ref()
            && *at == rev
        {
            return Some(Arc::clone(value));
        }
        let value = self.slot.read().unwrap_or_else(PoisonError::into_inner).clone()?;
        // A swap between the two reads leaves the copy one revision behind: the next read takes it.
        *cache.borrow_mut() = Some((rev, Arc::clone(&value)));
        Some(value)
    }
}

/// A key as the Controls page captures it: its virtual key, with Shift, Ctrl or Alt held (0: none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Captured {
    pub(crate) vk: u8,
    pub(crate) with: u8,
}

impl From<Captured> for Key {
    fn from(c: Captured) -> Key {
        Key { vk: c.vk, with: c.with }
    }
}

/// The sections the page offers, in the file's order, with the names it shows.
pub(crate) const SECTION_LABELS: [(&str, &str); 12] = [
    ("general", "General (every situation)"),
    ("foot", "On foot"),
    ("aim", "Aiming"),
    ("vehicle", "Driving"),
    ("phone", "Phone"),
    ("tab_menu", "Weapon wheel"),
    ("aircraft", "Flying"),
    ("bicycle", "Cycling"),
    ("swim", "Swimming"),
    ("parachute", "Parachute"),
    ("minigame", "Minigame"),
    ("menu", "Menus and map"),
];

fn ctx_of(section: &str) -> Option<Ctx> {
    SECTIONS.iter().find(|(_, n)| *n == section).map(|&(c, _)| c)
}

/// The sections lines before any section bind (an older `controls.ini`).
const PREAMBLE_SECTIONS: [&str; 3] = ["general", "foot", "menu"];

/// Whether `key` names an action of section `section` (its own names, older ones and `pad_*`).
fn action_of(section: &str, key: &str) -> bool {
    ctx_of(section).is_some_and(|c| actions(c).iter().chain(super::RAW).any(|a| a.names.contains(&key)))
}

/// A virtual key's name as `controls.ini` writes it (`parse_vk` reads it back); `None` for a key
/// the file cannot name.
pub(crate) fn vk_name(vk: u8) -> Option<String> {
    let named = match vk {
        b'A'..=b'Z' | b'0'..=b'9' => return Some((vk as char).to_string()),
        0x70..=0x87 => return Some(format!("F{}", vk - 0x6F)),
        0x60..=0x69 => return Some(format!("Num{}", vk - 0x60)),
        0x6A => "NumMultiply",
        0x6B => "NumAdd",
        0x6D => "NumSubtract",
        0x6E => "NumDecimal",
        0x6F => "NumDivide",
        0x01 => "Mouse1",
        0x02 => "Mouse2",
        0x04 => "Mouse3",
        0x05 => "Mouse4",
        0x06 => "Mouse5",
        super::WHEEL_UP => "WheelUp",
        super::WHEEL_DOWN => "WheelDown",
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x10 => "Shift",
        0x11 => "Ctrl",
        0x12 => "Alt",
        0x14 => "CapsLock",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "PgUp",
        0x22 => "PgDn",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x2D => "Insert",
        0x2E => "Delete",
        // `;` starts a comment, `,` separates keys and `=` the value: by name.
        0xBA => "Semicolon",
        0xBB => "Equals",
        0xBC => "Comma",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        _ => return None,
    };
    Some(named.to_owned())
}

/// A key's name, a combination too (`Shift+E`).
pub(crate) fn key_name(k: Captured) -> Option<String> {
    let key = vk_name(k.vk)?;
    Some(if k.with == 0 { key } else { format!("{}+{key}", vk_name(k.with)?) })
}

/// A key the keyboard reports by side (left and right Shift, Ctrl, Alt) as the file names it.
pub(crate) fn generic(vk: u8) -> u8 {
    match vk {
        0xA0 | 0xA1 => 0x10,
        0xA2 | 0xA3 => 0x11,
        0xA4 | 0xA5 => 0x12,
        vk => vk,
    }
}

pub(crate) fn is_modifier(vk: u8) -> bool {
    matches!(generic(vk), 0x10..=0x12)
}

fn mode_text(mode: Mode) -> &'static str {
    match mode {
        Mode::Held => "held",
        Mode::Tap => "tap",
        Mode::Long => "long",
        Mode::Toggle => "toggle",
    }
}

/// A line's value: the keys, then how (`Space, Shift | held`; no keys: ` | tap`, as the shipped file).
fn value_text(keys: &[Key], mode: Mode) -> String {
    let names: Vec<String> = keys.iter().filter_map(|&k| key_name(Captured { vk: k.vk, with: k.with })).collect();
    format!("{} | {}", names.join(", "), mode_text(mode))
}

/// The pad input an action presses, as the page shows it.
fn out_text(out: Out) -> String {
    let stick = |side: &str, d: Dir| {
        format!(
            "{side} stick {}",
            match d {
                Dir::Up => "up",
                Dir::Down => "down",
                Dir::Left => "left",
                Dir::Right => "right",
            }
        )
    };
    match out {
        Out::Buttons(bits) => {
            const NAMES: [(u32, &str); 14] = [
                (A, "A"),
                (B, "B"),
                (X, "X"),
                (Y, "Y"),
                (LEFT_SHOULDER, "LB"),
                (RIGHT_SHOULDER, "RB"),
                (LEFT_STICK, "L3"),
                (RIGHT_STICK, "R3"),
                (VIEW, "View"),
                (MENU, "Menu"),
                (UP, "D-pad up"),
                (DOWN, "D-pad down"),
                (LEFT, "D-pad left"),
                (RIGHT, "D-pad right"),
            ];
            NAMES.iter().filter(|(b, _)| bits & b != 0).map(|(_, n)| *n).collect::<Vec<_>>().join(" + ")
        }
        Out::LeftTrigger => "LT".into(),
        Out::RightTrigger => "RT".into(),
        Out::LeftStick(d) => stick("left", d),
        Out::RightStick(d) => stick("right", d),
        Out::MiniGame => "[minigame] on or off".into(),
        Out::Walk => "walk (the left stick shortened)".into(),
        Out::LeftDrag => "the left stick follows the mouse".into(),
        Out::RightDrag => "the right stick follows the mouse".into(),
        Out::Nothing => "no pad input known yet".into(),
    }
}

/// An action's name as the page shows it: `move_forward` as "Move forward".
pub(crate) fn label(name: &str) -> String {
    // The raw pad inputs by their buttons: `pad_rb` "Pad RB", `dpad_up` "D-pad up".
    if let Some(button) = name.strip_prefix("pad_") {
        return format!("Pad {}", button.to_ascii_uppercase());
    }
    if let Some(dir) = name.strip_prefix("dpad_") {
        return format!("D-pad {dir}");
    }
    let mut text = name.replace('_', " ");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

// ---- The file: one line of one section, the rest as it was. ----

/// The text of a line before any comment, trimmed.
fn code(line: &str) -> &str {
    line.split([';', '#']).next().unwrap_or("").trim()
}

/// A section header's name, lowercased.
fn header(line: &str) -> Option<String> {
    let c = code(line);
    c.strip_prefix('[').and_then(|l| l.strip_suffix(']')).map(|n| n.trim().to_ascii_lowercase())
}

/// A `key = value` line's key, lowercased.
fn line_key(line: &str) -> Option<String> {
    let c = code(line);
    if c.starts_with('[') {
        return None;
    }
    c.split_once('=').map(|(k, _)| k.trim().to_ascii_lowercase())
}

/// The file's lines, with what it ends lines with and whether it starts with a byte order mark.
struct Lines {
    lines: Vec<String>,
    eol: &'static str,
    bom: bool,
}

impl Lines {
    fn of(text: &str) -> Lines {
        let bom = text.starts_with('\u{FEFF}');
        let body = text.trim_start_matches('\u{FEFF}');
        let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };
        Lines { lines: body.lines().map(str::to_owned).collect(), eol, bom }
    }

    fn text(&self) -> String {
        let mut out = String::new();
        if self.bom {
            out.push('\u{FEFF}');
        }
        for line in &self.lines {
            out.push_str(line);
            out.push_str(self.eol);
        }
        out
    }

    /// Each line's section (`""` before the first header; a header is its own section's).
    fn owners(&self) -> Vec<String> {
        let mut now = String::new();
        self.lines
            .iter()
            .map(|l| {
                if let Some(h) = header(l) {
                    now = h;
                }
                now.clone()
            })
            .collect()
    }

    /// Where a new line of `section` goes: after its last line that is not blank (its header
    /// at least); `None` without the section.
    fn insert_at(&self, section: &str) -> Option<usize> {
        let owners = self.owners();
        (0..self.lines.len()).rev().find(|&i| owners[i] == section && !self.lines[i].trim().is_empty()).map(|i| i + 1)
    }

    /// `line` into `section`, the section added at the end if the file has none.
    fn push_into(&mut self, section: &str, line: String) {
        match self.insert_at(section) {
            Some(at) => self.lines.insert(at, line),
            None => {
                if self.lines.last().is_some_and(|l| !l.trim().is_empty()) {
                    self.lines.push(String::new());
                }
                self.lines.push(format!("[{section}]"));
                self.lines.push(line);
            }
        }
    }

    /// Lines before any section whose key `picked` takes, out of the preamble: they bound
    /// [general], [foot] and [menu]; each goes on as a line of the other two of those where it
    /// names an action and that section has no line of its own for it, so the change of
    /// `section` leaves them as they were.
    fn detach_preamble(&mut self, section: &str, picked: &dyn Fn(&str) -> bool) {
        let owners = self.owners();
        let moved: Vec<usize> =
            (0..self.lines.len()).filter(|&i| owners[i].is_empty() && line_key(&self.lines[i]).is_some_and(|k| picked(&k))).collect();
        let lines: Vec<String> = moved.iter().map(|&i| self.lines[i].trim().to_owned()).collect();
        for &i in moved.iter().rev() {
            self.lines.remove(i);
        }
        for line in lines {
            let Some(key) = line_key(&line) else { continue };
            for other in PREAMBLE_SECTIONS.iter().filter(|&&o| o != section && action_of(o, &key)) {
                let owners = self.owners();
                let has = (0..self.lines.len()).any(|i| owners[i] == *other && line_key(&self.lines[i]).as_deref() == Some(key.as_str()));
                if !has {
                    self.push_into(other, line.clone());
                }
            }
        }
    }
}

/// `text` with action `names[0]` (or any of its other names, `names`) of `section` set to
/// `value`: the section's first line of it changed in place (its key as written, any comment
/// after it kept), any further ones of the section dropped (the reader would join them), a line
/// added at the end of the section if it has none, the section added if the file has none.
/// Every other line stays as it was: comments, order, other sections, unknown keys. A line
/// before any section that binds the action is moved out of the way ([`Lines::detach_preamble`]).
pub(crate) fn set_line(text: &str, section: &str, names: &[&str], value: &str) -> String {
    let mut f = Lines::of(text);
    let is_name = |k: &str| names.iter().any(|n| n.eq_ignore_ascii_case(k));
    if PREAMBLE_SECTIONS.contains(&section) {
        f.detach_preamble(section, &is_name);
    }
    let owners = f.owners();
    let found: Vec<usize> =
        (0..f.lines.len()).filter(|&i| owners[i] == section && line_key(&f.lines[i]).is_some_and(|k| is_name(&k))).collect();
    match found.split_first() {
        Some((&first, rest)) => {
            let raw = &f.lines[first];
            let eq = raw.find('=').unwrap_or(raw.len());
            let tail = raw.get(eq + 1..).unwrap_or("");
            // A comment after the value, with the room before it.
            let comment = tail.find([';', '#']).map_or("", |at| &tail[tail[..at].trim_end().len()..]);
            f.lines[first] = format!("{} = {value}{comment}", raw[..eq].trim_end());
            for &i in rest.iter().rev() {
                f.lines.remove(i);
            }
        }
        None => f.push_into(section, format!("{} = {value}", names[0])),
    }
    f.text()
}

/// `text` with section `section` as `default` has it (the shipped `controls.ini`): its lines
/// between its header and the next replaced by the default's (comments too), further headers of
/// it in the file dropped with their lines, the section added if the file has none. Lines before
/// any section that bind it are moved out of the way; the rest of the file stays as it was.
pub(crate) fn reset_section(text: &str, default: &str, section: &str) -> String {
    let d = Lines::of(default);
    let downers = d.owners();
    let block: Vec<String> = (0..d.lines.len()).filter(|&i| downers[i] == section).map(|i| d.lines[i].clone()).collect();
    let mut f = Lines::of(text);
    if PREAMBLE_SECTIONS.contains(&section) {
        f.detach_preamble(section, &|k| action_of(section, k));
    }
    let owners = f.owners();
    let mine: Vec<usize> = (0..f.lines.len()).filter(|&i| owners[i] == section).collect();
    match mine.first() {
        Some(&at) => {
            for &i in mine.iter().rev() {
                f.lines.remove(i);
            }
            // The default's block ends in the blank line before its next header (if any); keep
            // one blank line before the file's next header.
            let mut block = block;
            let next_is_header = f.lines.get(at).is_some_and(|l| header(l).is_some());
            while block.last().is_some_and(|l| l.trim().is_empty()) {
                block.pop();
            }
            if next_is_header {
                block.push(String::new());
            }
            for (k, line) in block.into_iter().enumerate() {
                f.lines.insert(at + k, line);
            }
        }
        None if !block.is_empty() => {
            if f.lines.last().is_some_and(|l| !l.trim().is_empty()) {
                f.lines.push(String::new());
            }
            let mut block = block;
            while block.last().is_some_and(|l| l.trim().is_empty()) {
                block.pop();
            }
            f.lines.extend(block);
        }
        None => {}
    }
    f.text()
}

/// [`reset_section`] for every section of bindings; `[mouse]` and the settings stay.
pub(crate) fn reset_all(text: &str, default: &str) -> String {
    SECTIONS.iter().fold(text.to_owned(), |t, (_, name)| reset_section(&t, default, name))
}

/// Writes `text` to `path` whole or not at all: a `.new` file beside it, then renamed over it
/// (Delusion's `save_atomic`).
pub(crate) fn save_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".new");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

// ---- What the page shows and asks. ----

/// One action of a section as the page shows it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ActionRow {
    /// Its name in the file.
    pub(crate) name: &'static str,
    /// Its keys (`none`), and how when not held.
    pub(crate) keys: String,
    /// The pad input it presses.
    pub(crate) pad: String,
    /// How: held, tap, long or toggle.
    pub(crate) how: &'static str,
    /// Its keys differ from the shipped file's.
    pub(crate) changed: bool,
    /// The native keyboard and mouse take it: a change takes effect at the next start.
    pub(crate) native: bool,
}

fn keys_text(keys: &[Key]) -> String {
    let names: Vec<String> = keys.iter().filter_map(|&k| key_name(Captured { vk: k.vk, with: k.with })).collect();
    if names.is_empty() { "none".to_owned() } else { names.join(", ") }
}

/// The bindings with the shipped file alone, laid out for the run's scheme.
fn defaults() -> &'static Binds {
    static DEFAULTS: std::sync::OnceLock<Binds> = std::sync::OnceLock::new();
    DEFAULTS.get_or_init(|| {
        let mut b = Binds::from_text("");
        b.use_scheme(super::super::mouse::run_scheme());
        b
    })
}

/// Whether the native keyboard and mouse take action `name` of `ctx` in this run (its keys reach
/// the game through its own table, made once at the start).
fn native_takes(ctx: Ctx, name: &str) -> bool {
    super::super::mouse::native_from_controls() && super::NATIVE.iter().any(|(c, n, _)| *c == ctx && *n == name)
}

fn bind_of<'a>(b: &'a Binds, ctx: Ctx, name: &str) -> Option<&'a Bind> {
    b.list.iter().find(|x| x.ctx == ctx && x.name == name)
}

/// Section `section`'s actions in `binds` as rows, against `defaults`.
fn rows_of(binds: &Binds, defaults: &Binds, section: &str, native: &dyn Fn(Ctx, &str) -> bool) -> Vec<ActionRow> {
    let Some(ctx) = ctx_of(section) else { return Vec::new() };
    binds
        .list
        .iter()
        .filter(|b| b.ctx == ctx)
        .map(|b| ActionRow {
            name: b.name,
            keys: keys_text(&b.keys),
            pad: out_text(b.out),
            how: mode_text(b.mode),
            changed: bind_of(defaults, ctx, b.name).is_none_or(|d| d.keys != b.keys || d.mode != b.mode),
            native: native(ctx, b.name),
        })
        .collect()
}

/// Section `section`'s actions as the file binds them now.
pub(crate) fn rows(section: &str) -> Vec<ActionRow> {
    rows_of(&super::super::mouse::file_binds(), defaults(), section, &native_takes)
}

/// How many actions of section `section` differ from the shipped file.
pub(crate) fn changed(section: &str) -> usize {
    rows(section).iter().filter(|r| r.changed).count()
}

/// The other actions of `ctx` in `binds` that `key` is bound to (not `name`).
fn conflicts_in(binds: &Binds, ctx: Ctx, name: &str, key: Key) -> Vec<&'static str> {
    binds.list.iter().filter(|b| b.ctx == ctx && b.name != name && b.keys.contains(&key)).map(|b| b.name).collect()
}

/// What a key captured for action `name` of `section` meets: the section's other actions with it
/// (to keep or swap), and, in a situation's own section, [general]'s (which it takes the place of
/// in that situation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Meets {
    pub(crate) here: Vec<&'static str>,
    pub(crate) general: Vec<&'static str>,
}

fn meets_in(binds: &Binds, section: &str, name: &str, key: Captured) -> Meets {
    let Some(ctx) = ctx_of(section) else { return Meets { here: Vec::new(), general: Vec::new() } };
    let general = if ctx == Ctx::General { Vec::new() } else { conflicts_in(binds, Ctx::General, name, key.into()) };
    Meets { here: conflicts_in(binds, ctx, name, key.into()), general }
}

pub(crate) fn meets(section: &str, name: &str, key: Captured) -> Meets {
    meets_in(&super::super::mouse::file_binds(), section, name, key)
}

/// What a captured key does to an action's keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Edit {
    /// The action's keys become this one.
    Replace(Captured),
    /// This one joins the action's keys.
    Add(Captured),
    /// The action has no key.
    Clear,
    /// The action's keys and how as the shipped file has them.
    Default,
}

/// `text` with action `name` of `section` edited as `edit` says over `binds` (the file's as they
/// run), and with `swap` the section's other actions that had the key giving it up (and taking
/// the action's old keys, for a replace). The lines changed, by action.
fn edit_text(text: &str, binds: &Binds, section: &str, name: &str, edit: Edit, swap: bool) -> Result<(String, Vec<&'static str>), String> {
    let ctx = ctx_of(section).ok_or_else(|| format!("[{section}] is no section of controls.ini"))?;
    let action = actions(ctx)
        .iter()
        .chain(raw_extra(ctx))
        .find(|a| a.names[0] == name)
        .ok_or_else(|| format!("{name} is no action of [{section}]"))?;
    let bind = bind_of(binds, ctx, name);
    let old: Vec<Key> = bind.map(|b| b.keys.clone()).unwrap_or_default();
    let mode = bind.map_or(Mode::Held, |b| b.mode);
    let mut changed = vec![action.names[0]];
    let value = match edit {
        Edit::Replace(k) => value_text(&[k.into()], mode),
        Edit::Add(k) => {
            let mut keys = old.clone();
            if !keys.contains(&k.into()) {
                keys.push(k.into());
            }
            value_text(&keys, mode)
        }
        Edit::Clear => value_text(&[], mode),
        Edit::Default => sections(KEYMAP)
            .into_iter()
            .find(|(s, k, _)| s == section && k == name)
            .map_or_else(|| value_text(&[], Mode::Held), |(_, _, v)| default_value(&v)),
    };
    let mut text = set_line(text, section, action.names, &value);
    if swap && let Edit::Replace(k) | Edit::Add(k) = edit {
        let key: Key = k.into();
        for other in binds.list.iter().filter(|b| b.ctx == ctx && b.name != name && b.keys.contains(&key)) {
            let mut keys: Vec<Key> = other.keys.iter().copied().filter(|x| *x != key).collect();
            if matches!(edit, Edit::Replace(_)) {
                for &x in &old {
                    if x != key && !keys.contains(&x) {
                        keys.push(x);
                    }
                }
            }
            let names = actions(ctx).iter().chain(raw_extra(ctx)).find(|a| a.names[0] == other.name).map_or(&[][..], |a| a.names);
            let names: Vec<&str> = if names.is_empty() { vec![other.name] } else { names.to_vec() };
            text = set_line(&text, section, &names, &value_text(&keys, other.mode));
            changed.push(other.name);
        }
    }
    Ok((text, changed))
}

/// The shipped file's value of a line as the writer writes values (its keys by the writer's names).
fn default_value(v: &str) -> String {
    let (keys, how) = match v.split_once('|') {
        Some((k, h)) => (k, h.trim().to_ascii_lowercase()),
        None => (v, "held".to_owned()),
    };
    let keys: Vec<Key> = keys.split(',').map(str::trim).filter(|k| !k.is_empty()).filter_map(parse_key).collect();
    let mode = match how.as_str() {
        "tap" => Mode::Tap,
        "long" => Mode::Long,
        "toggle" => Mode::Toggle,
        _ => Mode::Held,
    };
    value_text(&keys, mode)
}

/// Where controls.ini is, and its text now (the shipped file's where there is none yet, so a first
/// rebind writes it whole, comments and all).
fn file_text() -> (PathBuf, String) {
    let path = super::super::mouse::controls_path();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| KEYMAP.to_owned());
    (path, text)
}

/// What a change did, for the page's status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Done {
    pub(crate) saved: Result<PathBuf, String>,
    /// The native keyboard and mouse take a changed action: the game sees it at the next start.
    pub(crate) next_start: bool,
}

/// `new` written to the file and given to the stand-in pad and the prompts at once.
fn commit(path: PathBuf, new: &str, next_start: bool) -> Done {
    let saved = save_atomic(&path, new).map(|()| path.clone()).map_err(|e| e.to_string());
    let rev = super::super::mouse::reload_controls(new);
    match &saved {
        Ok(p) => tracing::info!(path = %p.display(), rev, "controls.ini: rebound in F10, written and in use"),
        Err(e) => tracing::warn!(path = %path.display(), rev, "controls.ini: rebound in F10 and in use, not written ({e})"),
    }
    Done { saved, next_start }
}

/// Action `name` of `section` edited as `edit` says (with `swap`, the section's other actions with
/// the key give it up), written and in use.
pub(crate) fn apply(section: &str, name: &str, edit: Edit, swap: bool) -> Result<Done, String> {
    let (path, text) = file_text();
    let binds = super::super::mouse::file_binds();
    let (new, changed) = edit_text(&text, &binds, section, name, edit, swap)?;
    let ctx = ctx_of(section).unwrap_or(Ctx::General);
    let next_start = changed.iter().any(|n| native_takes(ctx, n));
    Ok(commit(path, &new, next_start))
}

/// Section `section` as the shipped file has it, written and in use.
pub(crate) fn reset(section: &str) -> Done {
    let (path, text) = file_text();
    let new = reset_section(&text, KEYMAP, section);
    let next_start = ctx_of(section).is_some_and(|c| super::NATIVE.iter().any(|(n, _, _)| *n == c)) && super::super::mouse::native_from_controls();
    commit(path, &new, next_start)
}

/// Every section as the shipped file has it, written and in use.
pub(crate) fn reset_everything() -> Done {
    let (path, text) = file_text();
    let new = reset_all(&text, KEYMAP);
    commit(path, &new, super::super::mouse::native_from_controls())
}

/// Where the page writes.
pub(crate) fn path() -> PathBuf {
    super::super::mouse::controls_path()
}

/// Why the keyboard and mouse do not run from controls.ini in this run (`bindings.ini` has them,
/// or pads only); `None` when they do.
pub(crate) fn not_in_use() -> Option<&'static str> {
    super::super::mouse::controls_ini_not_in_use()
}

// ---- Mouse buttons and wheel notches while a key is listened for. ----

static LISTENING: AtomicBool = AtomicBool::new(false);
static MOUSE_VK: AtomicU8 = AtomicU8::new(0);

/// The page listens for a key (or stops): mouse buttons and wheel notches go to it, not the game.
pub(crate) fn listen(on: bool) {
    LISTENING.store(on, Ordering::Relaxed);
    MOUSE_VK.store(0, Ordering::Relaxed);
}

/// A window message while listening (`mouse.rs`'s window handler): a mouse button or a wheel notch
/// is the key; true when taken.
pub(in crate::modules::gameinput) fn window_message(message: u32, wparam: usize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    if !LISTENING.load(Ordering::Relaxed) {
        return false;
    }
    let vk = match message {
        wm::WM_LBUTTONDOWN => 0x01,
        wm::WM_RBUTTONDOWN => 0x02,
        wm::WM_MBUTTONDOWN => 0x04,
        wm::WM_XBUTTONDOWN => match (wparam >> 16) as u16 {
            1 => 0x05,
            2 => 0x06,
            _ => return true,
        },
        wm::WM_MOUSEWHEEL => {
            if ((wparam >> 16) as u16 as i16) > 0 {
                super::WHEEL_UP
            } else {
                super::WHEEL_DOWN
            }
        }
        wm::WM_LBUTTONUP | wm::WM_RBUTTONUP | wm::WM_MBUTTONUP | wm::WM_XBUTTONUP => return true,
        _ => return false,
    };
    let _ = MOUSE_VK.compare_exchange(0, vk, Ordering::Relaxed, Ordering::Relaxed);
    true
}

/// The mouse button or wheel notch that came while listening, once; else a mouse button held now
/// over one of the game's windows (where the window's messages do not come here: `bindings.ini`).
pub(crate) fn take_mouse() -> Option<u8> {
    match MOUSE_VK.swap(0, Ordering::Relaxed) {
        0 => held_mouse(),
        vk => Some(vk),
    }
}

/// Whether a mouse button is held now (for the wait for everything to be let go).
pub(crate) fn mouse_held() -> bool {
    held_mouse().is_some()
}

#[cfg(windows)]
fn held_mouse() -> Option<u8> {
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: plain queries.
    unsafe {
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        if pid != GetCurrentProcessId() {
            return None;
        }
        [0x01u8, 0x02, 0x04, 0x05, 0x06].into_iter().find(|&vk| GetAsyncKeyState(i32::from(vk)) < 0)
    }
}

#[cfg(not(windows))]
fn held_mouse() -> Option<u8> {
    None
}

/// Whether `name` parses back to `vk` (the names this writes are ones the reader knows).
#[cfg(test)]
fn round_trips(vk: u8) -> bool {
    vk_name(vk).is_some_and(|n| super::parse_vk(&n) == Some(vk))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "# my keys\r\n; edited by hand\r\npreset = 6\r\n\r\n[mouse]\r\nsensitivity = 1.5\r\n\r\n[general]\r\nmap = M | held\r\nmystery = 7\r\n\r\n[foot]\r\n# moving\r\nmove_forward = W | held\r\nrun = Shift | held ; sprint\r\njump = Space | held\r\nnot_an_action = Q\r\n\r\n[vehicle]\r\nhorn = H | held\r\nrun = Ctrl\r\n";

    #[test]
    fn the_writer_changes_one_line_of_one_section_and_keeps_the_rest() {
        let out = set_line(FILE, "foot", &["run", "sprint"], "V | held");
        let want = FILE.replace("run = Shift | held ; sprint", "run = V | held ; sprint");
        assert_eq!(out, want, "only [foot]'s run changed, its comment and the CRLF kept");
        // The same action name in another section is left alone.
        assert!(out.contains("[vehicle]\r\nhorn = H | held\r\nrun = Ctrl\r\n"));
        // Written again: the same file (nothing moves or doubles).
        assert_eq!(set_line(&out, "foot", &["run", "sprint"], "V | held"), out);
        // Reads back as the change.
        let b = Binds::from_text(&out);
        assert_eq!(bind_of(&b, Ctx::Foot, "run").unwrap().keys, vec![Key { vk: b'V', with: 0 }]);
    }

    #[test]
    fn the_writer_adds_a_missing_line_or_section_and_drops_doubles() {
        // No line yet: at the end of the section, before its blank line.
        let out = set_line(FILE, "foot", &["crouch"], "C | tap");
        assert!(out.contains("not_an_action = Q\r\ncrouch = C | tap\r\n\r\n[vehicle]"), "{out}");
        // No section yet: added at the end.
        let out = set_line(FILE, "aircraft", &["exit"], "G | held");
        assert!(out.ends_with("run = Ctrl\r\n\r\n[aircraft]\r\nexit = G | held\r\n"), "{out}");
        // An older name and a second line of the action: one line, by the name the file used.
        let doubled = "[foot]\nsprint = Shift\nrun = Alt\njump = Space\n";
        assert_eq!(set_line(doubled, "foot", &["run", "sprint"], "V | held"), "[foot]\nsprint = V | held\njump = Space\n");
        // An empty file: the section and the line.
        assert_eq!(set_line("", "foot", &["jump"], "J | held"), "[foot]\njump = J | held\n");
        // A byte order mark stays.
        assert!(set_line("\u{FEFF}[foot]\njump = Space\n", "foot", &["jump"], "J | held").starts_with("\u{FEFF}[foot]\njump = J | held"));
    }

    #[test]
    fn a_line_before_any_section_is_moved_where_it_still_binds() {
        // `x` before any section binds [menu]'s x; `jump` binds [foot]'s.
        let old = "jump = Space\nx = X\n\n[general]\nmap = M\n";
        let out = set_line(old, "foot", &["jump"], "J | held");
        assert!(!out.starts_with("jump"), "{out}");
        assert!(out.contains("[foot]\njump = J | held\n"), "{out}");
        assert!(out.starts_with("x = X\n"), "x is not [foot]'s: it stays");
        let b = Binds::from_text(&out);
        assert_eq!(bind_of(&b, Ctx::Foot, "jump").unwrap().keys, vec![Key { vk: b'J', with: 0 }], "not joined with the old Space");
        assert_eq!(bind_of(&b, Ctx::Menu, "x").unwrap().keys, vec![Key { vk: b'X', with: 0 }]);
    }

    #[test]
    fn a_section_back_to_default_keeps_the_others_and_the_settings() {
        let km = &KEYMAP.replace("\r\n", "\n");
        let edited = set_line(km, "foot", &["run", "sprint"], "V | held");
        let edited = set_line(&edited, "vehicle", &["horn"], "J | held");
        let edited = edited.replace("sensitivity = 1\n", "sensitivity = 2.5\n");
        let out = reset_section(&edited, km, "foot");
        assert!(out.contains("[foot]\nmove_forward = W | held\nmove_back = S | held"), "{out}");
        let b = Binds::from_text(&out);
        assert_eq!(bind_of(&b, Ctx::Foot, "run").unwrap().keys, vec![Key { vk: 0x10, with: 0 }]);
        assert_eq!(bind_of(&b, Ctx::Vehicle, "horn").unwrap().keys, vec![Key { vk: b'J', with: 0 }], "[vehicle] kept");
        assert!(out.contains("sensitivity = 2.5"), "[mouse] kept");
        // Reset everything: the shipped bindings, the settings as they were.
        let all = reset_all(&edited, km);
        assert_eq!(Binds::from_text(&all).list, Binds::from_text("").list);
        assert!(all.contains("sensitivity = 2.5"));
        assert_eq!(all, km.replace("sensitivity = 1\n", "sensitivity = 2.5\n"), "the shipped file's lines, in its order");
        // A section the file lacks comes from the default.
        let out = reset_section("[foot]\njump = J\n", km, "aircraft");
        assert!(out.contains("[aircraft]\nthrottle_up = W | held"), "{out}");
    }

    #[test]
    fn a_key_another_action_of_the_section_has_is_said() {
        let b = Binds::from_text("");
        let e = Captured { vk: b'E', with: 0 };
        // E is [foot]'s interact and [aim]'s switch_shoulder.
        let m = meets_in(&b, "foot", "jump", e);
        assert_eq!(m.here, vec!["interact"]);
        assert!(m.general.is_empty());
        // Not the action itself.
        assert!(meets_in(&b, "foot", "interact", e).here.is_empty());
        // Q: [foot]'s cover, and [general]'s pad_rb under it.
        let q = Captured { vk: b'Q', with: 0 };
        assert_eq!(meets_in(&b, "foot", "jump", q), Meets { here: vec!["cover"], general: vec!["pad_rb"] });
        // A combination is its own key.
        assert!(meets_in(&b, "foot", "jump", Captured { vk: b'E', with: 0x10 }).here.is_empty());
        // Mouse buttons too: Mouse1 shoots.
        assert_eq!(meets_in(&b, "foot", "jump", Captured { vk: 0x01, with: 0 }).here, vec!["shoot"]);
    }

    #[test]
    fn keep_or_swap_a_key_another_action_has() {
        let b = Binds::from_text(KEYMAP);
        let e = Captured { vk: b'E', with: 0 };
        // Keep: jump is E, interact keeps E (and F).
        let (kept, changed) = edit_text(KEYMAP, &b, "foot", "jump", Edit::Replace(e), false).unwrap();
        assert_eq!(changed, vec!["jump"]);
        let k = Binds::from_text(&kept);
        assert_eq!(bind_of(&k, Ctx::Foot, "jump").unwrap().keys, vec![Key { vk: b'E', with: 0 }]);
        assert!(bind_of(&k, Ctx::Foot, "interact").unwrap().keys.contains(&Key { vk: b'E', with: 0 }));
        // Swap: interact gives up E and takes jump's Space.
        let (swapped, changed) = edit_text(KEYMAP, &b, "foot", "jump", Edit::Replace(e), true).unwrap();
        assert_eq!(changed, vec!["jump", "interact"]);
        let s = Binds::from_text(&swapped);
        assert_eq!(bind_of(&s, Ctx::Foot, "interact").unwrap().keys, vec![Key { vk: b'F', with: 0 }, Key { vk: 0x20, with: 0 }]);
        assert!(swapped.contains("interact = F, Space | held"), "{swapped}");
        // Add: jump is Space and E; with swap interact only gives E up.
        let (added, _) = edit_text(KEYMAP, &b, "foot", "jump", Edit::Add(e), true).unwrap();
        let a = Binds::from_text(&added);
        assert_eq!(bind_of(&a, Ctx::Foot, "jump").unwrap().keys, vec![Key { vk: 0x20, with: 0 }, Key { vk: b'E', with: 0 }]);
        assert_eq!(bind_of(&a, Ctx::Foot, "interact").unwrap().keys, vec![Key { vk: b'F', with: 0 }]);
        // How stays: crouch is still a tap; Clear leaves it without keys; Default back to Ctrl, C.
        let (cleared, _) = edit_text(KEYMAP, &b, "foot", "crouch", Edit::Clear, false).unwrap();
        assert!(cleared.contains("crouch =  | tap"), "{cleared}");
        let c = Binds::from_text(&cleared);
        assert!(bind_of(&c, Ctx::Foot, "crouch").unwrap().keys.is_empty());
        let (back, _) = edit_text(&cleared, &c, "foot", "crouch", Edit::Default, false).unwrap();
        assert_eq!(back, KEYMAP);
        // A combination with Shift, written as the reader takes it.
        let (combo, _) = edit_text(KEYMAP, &b, "foot", "jump", Edit::Replace(Captured { vk: 0x05, with: 0x11 }), false).unwrap();
        assert!(combo.contains("jump = Ctrl+Mouse4 | held"));
    }

    #[test]
    fn every_key_name_reads_back() {
        for vk in 0..=255u8 {
            if vk_name(vk).is_some() {
                assert!(round_trips(vk), "{vk:#04x} {:?}", vk_name(vk));
            }
        }
        assert_eq!(key_name(Captured { vk: super::super::WHEEL_UP, with: 0x10 }).as_deref(), Some("Shift+WheelUp"));
        assert_eq!(vk_name(0xBC).as_deref(), Some("Comma"));
        assert_eq!(generic(0xA1), 0x10);
        assert!(is_modifier(0xA4) && !is_modifier(b'A'));
        assert_eq!(label("move_forward"), "Move forward");
        assert_eq!(label("pad_rb"), "Pad RB");
        assert_eq!(label("dpad_up"), "D-pad up");
    }

    #[test]
    fn a_reader_sees_a_new_revision_at_its_next_read() {
        let live: Live<u32> = Live::new();
        let cache = RefCell::new(None);
        assert_eq!(live.cached(&cache), None);
        assert_eq!(live.set(1), 1);
        assert_eq!(live.cached(&cache).as_deref(), Some(&1));
        // A second reader on its own copy.
        let other = RefCell::new(None);
        assert_eq!(live.cached(&other).as_deref(), Some(&1));
        assert_eq!(live.set(2), 2);
        assert_eq!(live.rev(), 2);
        assert_eq!(live.cached(&cache).as_deref(), Some(&2), "the copy is taken again after a swap");
        assert_eq!(live.cached(&other).as_deref(), Some(&2));
        // No swap: the copy is the same value, not read again.
        let a = live.cached(&cache).unwrap();
        let b = live.cached(&cache).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[test]
    fn the_rows_show_keys_how_and_what_changed() {
        let d = Binds::from_text("");
        let mine = Binds::from_text("[foot]\nrun = V\n");
        let rows = rows_of(&mine, &d, "foot", &|_, _| false);
        let run = rows.iter().find(|r| r.name == "run").unwrap();
        assert_eq!((run.keys.as_str(), run.pad.as_str(), run.how, run.changed), ("V", "L3", "held", true));
        let crouch = rows.iter().find(|r| r.name == "crouch").unwrap();
        assert_eq!((crouch.keys.as_str(), crouch.how, crouch.changed), ("Ctrl, C", "tap", false));
        let focus = rows_of(&d, &d, "general", &|_, _| false).into_iter().find(|r| r.name == "focus").unwrap();
        assert_eq!(focus.pad, "L3 + R3");
        assert!(rows_of(&d, &d, "nowhere", &|_, _| false).is_empty());
    }
}

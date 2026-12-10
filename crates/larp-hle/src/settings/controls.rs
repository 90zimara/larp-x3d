//! F10's Controls page (#213): controls.ini's keys, changed while the game runs. Pick a situation
//! (a section of the file), then an action: A listens for a key that replaces the action's keys,
//! Right for one added to them (Esc cancels, Delete clears; Shift, Ctrl or Alt held with a key or
//! mouse button makes a combination, one let go alone is the key). A key another action of the
//! section already has is said, to keep on both or swap. The change is written into controls.ini
//! (that line of that section, the rest of the file as it was) and pressed by the stand-in pad
//! from the next poll; the prompts that load from then on show it. Y sets an action back to the
//! shipped keys; each section's last row sets the section back, and the situations' last row
//! every section.
//!
//! After DelusionalWizard/Delusion (DelusionFix v1.7.2, `5651802`,
//! `larp-src/crates/larp-hle/src/settings/menu.rs`, GPL-3.0-or-later), itself from
//! gamingwithhomie/larp and Darner (TrustNo1, GPL-3.0): its capture (wait for the confirming key
//! to be let go, then take the next key; modifiers alone only when nothing else comes; Esc cancels,
//! Delete clears; mouse buttons from window messages). The sections, combinations, conflicts and
//! resets are ours (`crate::modules::gameinput::rebind`).

use larp_gpu::overlay::{MenuRow, Tag, VISIBLE_ROWS};

use super::menu::{BACK, CONFIRM, DEFAULT, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RIGHT, UP};
use crate::modules::gameinput::rebind::{self, ActionRow, Captured, Done, Edit, SECTION_LABELS};

/// Keys larp keeps for itself: F1 and F9 (the performance panel), F10 (this menu).
const OURS: [u8; 3] = [0x70, 0x78, 0x79];
const ESC: u8 = 0x1B;
const DELETE: u8 = 0x2E;
const F10: u8 = 0x79;

/// The page's state between polls.
#[derive(Default)]
pub(super) struct Page {
    /// The section open (an index of [`SECTION_LABELS`]); `None`: the list of sections.
    open: Option<usize>,
    /// The cursor and the first row shown: in the sections' list, in the section open.
    cursor: [usize; 2],
    top: [usize; 2],
    listen: Option<Listen>,
    ask: Option<Ask>,
    /// "Reset all" asked once: the next A does it.
    armed: bool,
    /// The status line: what the last change did, and whether it warns.
    note: Option<(String, bool)>,
}

/// Listening for a key for an action.
struct Listen {
    section: usize,
    action: &'static str,
    add: bool,
    /// The key that started it is still down.
    wait: bool,
    /// A modifier came alone and is still down: it is the key if it is let go alone.
    modifier: Option<u8>,
}

/// A key another action of the section has: keep it on both, swap, or cancel.
struct Ask {
    section: usize,
    action: &'static str,
    key: Captured,
    add: bool,
    choice: usize,
}

const KEEP: usize = 0;
const SWAP: usize = 1;
const CANCEL: usize = 2;

/// What the menu does after an action of this page.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum After {
    Stay,
    Close,
    /// To the next page (`true`) or the one before.
    Turn(bool),
}

/// The page as the overlay draws it.
pub(super) struct Shown {
    pub(super) title: String,
    pub(super) hint: String,
    pub(super) rows: Vec<MenuRow>,
    pub(super) selected: usize,
    pub(super) top: usize,
    pub(super) editing: bool,
    pub(super) about_title: String,
    pub(super) about: String,
    pub(super) status: String,
    pub(super) warn: bool,
}

/// A row of the page.
#[derive(Debug, Clone, PartialEq)]
enum Row {
    Section(usize),
    ResetAll,
    Action(ActionRow),
    ResetSection,
}

fn section_name(i: usize) -> &'static str {
    SECTION_LABELS[i].0
}

fn section_label(i: usize) -> &'static str {
    SECTION_LABELS[i].1
}

impl Page {
    /// Listening for a key: the menu gives this page every key ([`Page::capture`]).
    pub(super) fn listening(&self) -> bool {
        self.listen.is_some()
    }

    /// The menu closes: no key is listened for, nothing is asked.
    pub(super) fn cancel(&mut self) {
        if self.listen.take().is_some() {
            rebind::listen(false);
        }
        self.ask = None;
        self.armed = false;
        self.note = None;
    }

    fn level(&self) -> usize {
        usize::from(self.open.is_some())
    }

    fn rows(&self) -> Vec<Row> {
        match self.open {
            None => (0..SECTION_LABELS.len()).map(Row::Section).chain([Row::ResetAll]).collect(),
            Some(s) => rebind::rows(section_name(s)).into_iter().map(Row::Action).chain([Row::ResetSection]).collect(),
        }
    }

    /// A poll while listening: `held` the menu's actions held (a pad's B cancels, its Y clears),
    /// `pressed` those new at this poll, `keys` the keyboard's keys down. True when the page changed.
    pub(super) fn capture(&mut self, held: u32, pressed: u32, keys: &[u8]) -> bool {
        let Some(l) = self.listen.as_mut() else { return false };
        let mut down: Vec<u8> = keys.iter().map(|&k| rebind::generic(k)).collect();
        down.dedup();
        if l.wait {
            let _ = rebind::take_mouse();
            if down.is_empty() && held & (CONFIRM | RIGHT) == 0 && !rebind::mouse_held() {
                l.wait = false;
            }
            return false;
        }
        if down.contains(&ESC) || down.contains(&F10) || (pressed & BACK != 0 && down.is_empty()) {
            self.stop_listening();
            self.note = Some(("Cancelled: the keys are as they were.".into(), false));
            return true;
        }
        let (section, action, add) = (l.section, l.action, l.add);
        if down.contains(&DELETE) || (pressed & DEFAULT != 0 && down.is_empty()) {
            self.stop_listening();
            self.apply(section, action, Edit::Clear, false, &[]);
            return true;
        }
        let modifier = [0x10u8, 0x11, 0x12].into_iter().find(|m| down.contains(m));
        let key = rebind::take_mouse().or_else(|| down.iter().copied().find(|&k| !rebind::is_modifier(k)));
        let key = match (key, modifier, l.modifier) {
            (Some(vk), m, _) => Captured { vk, with: m.unwrap_or(0) },
            (None, Some(m), _) => {
                l.modifier = Some(m);
                return false;
            }
            // A modifier let go with nothing else: it is the key.
            (None, None, Some(m)) => Captured { vk: m, with: 0 },
            (None, None, None) => return false,
        };
        let name = rebind::key_name(key);
        if OURS.contains(&key.vk) || name.is_none() {
            let why = match name {
                Some(n) => format!("{n} is larp's own key (F1 and F9 the performance panel, F10 this menu): press another."),
                None => "controls.ini cannot name that key: press another (Esc cancels).".to_owned(),
            };
            self.note = Some((why, true));
            l.modifier = None;
            l.wait = true;
            return true;
        }
        self.stop_listening();
        let meets = rebind::meets(section_name(section), action, key);
        if meets.here.is_empty() {
            let edit = if add { Edit::Add(key) } else { Edit::Replace(key) };
            self.apply(section, action, edit, false, &meets.general);
        } else {
            self.note = Some((
                format!(
                    "{} is also bound to {} in this section: keep it on both, or swap ({}), or cancel.",
                    name.unwrap_or_default(),
                    meets.here.iter().map(|n| rebind::label(n)).collect::<Vec<_>>().join(", "),
                    if add { "theirs given up" } else { "they take this action's old keys" }
                ),
                true,
            ));
            self.ask = Some(Ask { section, action, key, add, choice: KEEP });
        }
        true
    }

    fn stop_listening(&mut self) {
        self.listen = None;
        rebind::listen(false);
    }

    fn start_listening(&mut self, section: usize, action: &'static str, add: bool) {
        rebind::listen(true);
        self.listen = Some(Listen { section, action, add, wait: true, modifier: None });
        self.note = Some((
            format!(
                "Press a key or mouse button {} {} (Shift, Ctrl or Alt with it for a combination; Esc cancels, Delete clears).",
                if add { "to add to" } else { "for" },
                rebind::label(action)
            ),
            false,
        ));
    }

    /// `edit` written and in use; the status line says what it did. `general`: [general]'s actions
    /// the key takes the place of in this situation.
    fn apply(&mut self, section: usize, action: &'static str, edit: Edit, swap: bool, general: &[&str]) {
        let what = match edit {
            Edit::Replace(k) => format!("{} is now {}", rebind::label(action), rebind::key_name(k).unwrap_or_default()),
            Edit::Add(k) => format!("{} added to {}", rebind::key_name(k).unwrap_or_default(), rebind::label(action)),
            Edit::Clear => format!("{} has no key now", rebind::label(action)),
            Edit::Default => format!("{} has the shipped keys again", rebind::label(action)),
        };
        let shadow = if general.is_empty() {
            String::new()
        } else {
            format!(
                " In this situation it is no longer [general]'s {}.",
                general.iter().map(|n| rebind::label(n)).collect::<Vec<_>>().join(", ")
            )
        };
        self.note = Some(match rebind::apply(section_name(section), action, edit, swap) {
            Ok(done) => said(&what, &done, &shadow),
            Err(e) => (format!("Not changed: {e}."), true),
        });
    }

    /// The menu's actions on this page (not while listening: [`Page::capture`]).
    pub(super) fn act(&mut self, act: u32) -> After {
        if let Some(mut ask) = self.ask.take() {
            if act & (LEFT | RIGHT) != 0 {
                ask.choice = if act & RIGHT != 0 { (ask.choice + 1) % 3 } else { (ask.choice + 2) % 3 };
                self.ask = Some(ask);
            } else if act & CONFIRM != 0 {
                match ask.choice {
                    CANCEL => self.note = Some(("Cancelled: the keys are as they were.".into(), false)),
                    choice => {
                        let edit = if ask.add { Edit::Add(ask.key) } else { Edit::Replace(ask.key) };
                        self.apply(ask.section, ask.action, edit, choice == SWAP, &[]);
                    }
                }
            } else if act & BACK != 0 {
                self.note = Some(("Cancelled: the keys are as they were.".into(), false));
            } else {
                self.ask = Some(ask);
            }
            return After::Stay;
        }
        let rows = self.rows();
        let level = self.level();
        let at = self.cursor[level].min(rows.len().saturating_sub(1));
        let armed = std::mem::take(&mut self.armed);
        if act & (UP | DOWN | PREV_PAGE | NEXT_PAGE | BACK) != 0 {
            self.note = None;
        }
        if act & UP != 0 {
            self.cursor[level] = (at + rows.len() - 1) % rows.len();
        } else if act & DOWN != 0 {
            self.cursor[level] = (at + 1) % rows.len();
        } else if act & PREV_PAGE != 0 {
            return After::Turn(false);
        } else if act & NEXT_PAGE != 0 {
            return After::Turn(true);
        } else {
            match (rows.get(at), self.open) {
                (Some(&Row::Section(i)), _) if act & (CONFIRM | RIGHT) != 0 => {
                    self.open = Some(i);
                    self.cursor[1] = 0;
                    self.top[1] = 0;
                    self.note = None;
                }
                (Some(Row::ResetAll), _) if act & CONFIRM != 0 => {
                    if armed {
                        let done = rebind::reset_everything();
                        self.note = Some(said("Every section has the shipped keys again", &done, ""));
                    } else {
                        self.armed = true;
                        self.note = Some(("Press A (Enter) again to give every section the shipped keys; anything else keeps them.".into(), true));
                    }
                }
                (Some(Row::Action(row)), Some(s)) if act & CONFIRM != 0 => self.start_listening(s, row.name, false),
                (Some(Row::Action(row)), Some(s)) if act & RIGHT != 0 => self.start_listening(s, row.name, true),
                (Some(Row::Action(row)), Some(s)) if act & DEFAULT != 0 => self.apply(s, row.name, Edit::Default, false, &[]),
                (Some(Row::ResetSection), Some(s)) if act & CONFIRM != 0 => {
                    let done = rebind::reset(section_name(s));
                    self.note = Some(said(&format!("{} has the shipped keys again", section_label(s)), &done, ""));
                }
                (_, Some(s)) if act & (LEFT | BACK) != 0 => {
                    self.open = None;
                    self.cursor[0] = s;
                }
                (_, None) if act & BACK != 0 => return After::Close,
                _ => {}
            }
        }
        let level = self.level();
        let n = self.rows().len();
        self.cursor[level] = self.cursor[level].min(n.saturating_sub(1));
        self.top[level] = in_view(self.top[level], self.cursor[level]);
        After::Stay
    }

    /// The page as it stands, for the overlay.
    pub(super) fn shown(&self) -> Shown {
        let rows = self.rows();
        let level = self.level();
        let at = self.cursor[level].min(rows.len().saturating_sub(1));
        let listening = self.listen.as_ref().map(|l| (l.section, l.action, l.add));
        let asking = self.ask.as_ref().map(|a| (a.action, a.choice, a.add));
        let shown_rows = rows
            .iter()
            .map(|row| match row {
                Row::Section(i) => {
                    let changed = rebind::changed(section_name(*i));
                    MenuRow {
                        label: section_label(*i).to_owned(),
                        tags: Vec::new(),
                        value: if changed == 0 { "shipped keys".to_owned() } else { format!("{changed} changed") },
                        arrows: false,
                        idle: None,
                    }
                }
                Row::ResetAll => MenuRow {
                    label: "Reset all to default".into(),
                    tags: Vec::new(),
                    value: if self.armed { "press A again" } else { "press A" }.into(),
                    arrows: false,
                    idle: None,
                },
                Row::Action(a) => {
                    let value = match (listening, asking) {
                        (Some((_, action, add)), _) if action == a.name => (if add { "add: press a key" } else { "press a key" }).to_owned(),
                        (_, Some((action, choice, add))) if action == a.name => {
                            ["keep both", if add { "move here" } else { "swap" }, "cancel"][choice].to_owned()
                        }
                        _ => a.keys.clone(),
                    };
                    let mut label = rebind::label(a.name);
                    if a.how != "held" {
                        label = format!("{label} ({})", a.how);
                    }
                    if a.changed {
                        label.push_str(" *");
                    }
                    MenuRow {
                        label,
                        tags: if a.native { vec![Tag::Restart] } else { Vec::new() },
                        arrows: asking.is_some_and(|(action, _, _)| action == a.name),
                        value,
                        idle: None,
                    }
                }
                Row::ResetSection => MenuRow {
                    label: format!("Reset {} to default", self.open.map_or("", section_label)),
                    tags: Vec::new(),
                    value: "press A".into(),
                    arrows: false,
                    idle: None,
                },
            })
            .collect();
        let path = rebind::path();
        let file = path.file_name().map_or_else(|| "controls.ini".to_owned(), |f| f.to_string_lossy().into_owned());
        let (about_title, about, status) = match rows.get(at) {
            Some(Row::Section(i)) => (
                section_label(*i).to_owned(),
                format!(
                    "The keys of [{}]. {} A opens it. Changes are written to {} at once and work at once.",
                    section_name(*i),
                    if *i == 0 { "They work in every situation, under a situation's own keys." } else { "Its keys come before [general]'s in this situation." },
                    path.display()
                ),
                String::new(),
            ),
            Some(Row::ResetAll) => (
                "Reset all to default".to_owned(),
                format!("Every section's keys back to the shipped {file}'s; [mouse] and the settings stay as they are."),
                String::new(),
            ),
            Some(Row::Action(a)) => (
                rebind::label(a.name),
                format!(
                    "Presses {} ({}) in {}. Keys: {}. A: press a new key for it. Right: add a key. Y or Delete: the shipped keys. Left or B: back to the situations.",
                    a.pad,
                    a.how,
                    self.open.map_or("", section_label),
                    a.keys
                ),
                if a.native {
                    "Native keys this run: the game's own table takes this action, so a change takes effect at the next start.".to_owned()
                } else {
                    String::new()
                },
            ),
            Some(Row::ResetSection) => (
                format!("Reset {}", self.open.map_or("", section_label)),
                format!("This section's lines back to the shipped {file}'s, comments too; the other sections stay as they are."),
                String::new(),
            ),
            None => (String::new(), String::new(), String::new()),
        };
        let (status, warn) = match &self.note {
            Some((n, w)) => (n.clone(), *w),
            None => (status, false),
        };
        Shown {
            title: match self.open {
                Some(s) => format!("Controls: {}", section_label(s)),
                None => "Controls".to_owned(),
            },
            hint: rebind::not_in_use().map_or_else(
                || if self.open.is_some() { "A: new key \u{b7} Right: add a key \u{b7} Y: shipped keys" } else { "Pick a situation, then an action" }.to_owned(),
                str::to_owned,
            ),
            rows: shown_rows,
            selected: at,
            top: self.top[level].min(at),
            editing: listening.is_some() || asking.is_some(),
            about_title,
            about,
            status,
            warn,
        }
    }
}

/// What a change did, for the status line: `what`, where it was written, when the game takes it.
fn said(what: &str, done: &Done, more: &str) -> (String, bool) {
    let when = if done.next_start { "now, and the game's native keys at the next start" } else { "now" };
    match &done.saved {
        Ok(path) => (
            format!("{what}: saved to {}, works {when}.{more}", path.file_name().map_or_else(|| path.display().to_string(), |f| f.to_string_lossy().into_owned())),
            false,
        ),
        Err(e) => (format!("{what}: works {when}, but {} could not be written ({e}): gone at the next start.{more}", rebind::path().display()), true),
    }
}

/// The first row shown so that row `at` is in view, from `top`.
fn in_view(top: usize, at: usize) -> usize {
    if at < top {
        at
    } else if at >= top + VISIBLE_ROWS {
        at + 1 - VISIBLE_ROWS
    } else {
        top
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listening(add: bool) -> Page {
        Page {
            open: Some(1),
            listen: Some(Listen { section: 1, action: "jump", add, wait: false, modifier: None }),
            ..Page::default()
        }
    }

    #[test]
    fn listening_waits_for_the_starting_key_to_be_let_go() {
        let mut p = Page { open: Some(1), listen: Some(Listen { section: 1, action: "jump", add: false, wait: true, modifier: None }), ..Page::default() };
        // Enter still down: nothing is taken.
        assert!(!p.capture(CONFIRM, 0, &[0x0D]));
        assert!(p.listen.as_ref().unwrap().wait);
        assert!(!p.capture(0, 0, &[]));
        assert!(!p.listen.as_ref().unwrap().wait);
    }

    #[test]
    fn esc_or_a_pads_b_cancels() {
        let mut p = listening(false);
        assert!(p.capture(BACK, BACK, &[ESC]));
        assert!(p.listen.is_none() && p.ask.is_none());
        assert!(p.note.as_ref().unwrap().0.starts_with("Cancelled"));
        let mut p = listening(false);
        assert!(p.capture(BACK, BACK, &[]), "the pad's B");
        assert!(p.listen.is_none());
    }

    #[test]
    fn a_modifier_alone_waits_and_is_the_key_when_let_go_alone() {
        let mut p = listening(false);
        // Left Shift down: wait for a key with it.
        assert!(!p.capture(0, 0, &[0xA0]));
        assert_eq!(p.listen.as_ref().unwrap().modifier, Some(0x10));
        // F9 is larp's (the performance panel): refused, listening goes on.
        assert!(p.capture(0, 0, &[0xA0, 0x78]));
        assert!(p.listen.is_some());
        assert!(p.note.as_ref().unwrap().1, "said as a warning");
    }

    #[test]
    fn the_rows_are_the_situations_then_reset_all() {
        let p = Page::default();
        let rows = p.rows();
        assert_eq!(rows.len(), SECTION_LABELS.len() + 1);
        assert_eq!(rows.last(), Some(&Row::ResetAll));
        // Reset all asks once more before it acts.
        let mut p = Page { cursor: [SECTION_LABELS.len(), 0], ..Page::default() };
        assert_eq!(p.act(CONFIRM), After::Stay);
        assert!(p.armed);
        p.act(DOWN);
        assert!(!p.armed, "anything else keeps the keys");
        // B on the situations closes the menu; on a section, back to the situations.
        let mut p = Page::default();
        assert_eq!(p.act(BACK), After::Close);
        assert_eq!(p.act(NEXT_PAGE), After::Turn(true));
    }

    #[test]
    fn the_view_keeps_the_cursor_in_view() {
        assert_eq!(in_view(0, VISIBLE_ROWS), 1);
        assert_eq!(in_view(4, 2), 2);
        assert_eq!(in_view(0, 3), 0);
    }
}

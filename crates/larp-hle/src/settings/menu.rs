//! The settings menu over the game: toggled with F10, driven by a pad's
//! d-pad or left stick, A, B, Y and the shoulders, or by the keyboard's
//! arrows, Enter, Escape, Delete, Tab and the page keys
//! (`crate::modules::gameinput` gives the buttons held at each of its
//! polls). While it is open, and after it closes until the closing press
//! (F10, Escape, B) is let go, the title is given no pad or keyboard input;
//! anything else still held after it closes (stick drift, a resting
//! trigger, another key) keeps the title waiting for at most
//! `LARP_MENU_CLOSE_GRACE_MS` ([`CloseHold`]). Drawn by
//! `larp_gpu::overlay` (its `menu`): pages by topic in a rail, the page's
//! rows, the selected row's description and the pad's prompts.
//!
//! Up and down move between rows; left and right (or A) start choosing the
//! row's value and step it, A sets it, B cancels; Y sets the default; the
//! shoulders change the page; B closes.

use std::time::{Duration, Instant};

use larp_game::settings::{Page, TOPICS, Target, When, World};
use larp_gpu::overlay::{self, Menu as View, MenuRow, Pad, Tag, VISIBLE_ROWS};

use super::{Pick, QUEUED, State, file, save, state};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// Not the menu's: F7 (`LARP_FIRST_PERSON_KEY`) switches the `first_person` option, menu open or not.
pub const FIRST_PERSON: u32 = 0x200;
/// The selected option back to its default (Y, Delete, Backspace).
pub const DEFAULT: u32 = 0x400;

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// How long after the menu closes anything held but the closing press keeps the title waiting
/// (`LARP_MENU_CLOSE_GRACE_MS`'s default; VODKA 0.7.1, #1078 and #1118).
const CLOSE_GRACE_MS: u64 = 2000;

/// [`CloseHold`]'s bound on input held after the menu closes: `LARP_MENU_CLOSE_GRACE_MS` (2000 by
/// default); `0`, none: the title waits for nothing to be held, however long, as before.
fn close_grace() -> Option<Duration> {
    static GRACE: std::sync::OnceLock<Option<Duration>> = std::sync::OnceLock::new();
    *GRACE.get_or_init(|| {
        let text = std::env::var("LARP_MENU_CLOSE_GRACE_MS").ok();
        let ms = match text.as_deref().map(str::trim) {
            None | Some("") => CLOSE_GRACE_MS,
            Some(t) => t.parse::<u64>().unwrap_or_else(|_| {
                tracing::warn!("LARP_MENU_CLOSE_GRACE_MS={t}: not a number of milliseconds; {CLOSE_GRACE_MS} taken");
                CLOSE_GRACE_MS
            }),
        };
        if ms == 0 { None } else { Some(Duration::from_millis(ms)) }
    })
}

/// After the menu closes: what keeps the title from the input. The closing press (its actions
/// held since the close) is held back until it is let go, however long, so it never reaches the
/// title; anything else held (stick drift or a resting trigger past the pad's rest, a key held for
/// something else) only until `until`. Before, the title waited for nothing at all to be held, so a
/// drifting stick left it with no input after F10 (VODKA 0.7.1: oVolkra #1118, chooranBaba #1078).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CloseHold {
    /// The closing press's actions held without a break since the close.
    sources: u32,
    /// Until when anything else held keeps the title waiting; `None`: as long as it is held
    /// (`LARP_MENU_CLOSE_GRACE_MS=0`, as before).
    until: Option<Instant>,
}

impl CloseHold {
    /// The menu closed at `now` with `held` held, by a press of `sources`.
    fn new(held: u32, sources: u32, now: Instant, grace: Option<Duration>) -> Self {
        CloseHold { sources: held & sources, until: grace.map(|g| now + g) }
    }

    /// Whether the title still gets nothing at a poll at `now` where `held` (the menu's actions)
    /// is held and `anything` is pressed. A closing action let go once no longer counts.
    fn keeps(&mut self, held: u32, anything: bool, now: Instant) -> bool {
        self.sources &= held;
        self.sources != 0 || (anything && self.until.is_none_or(|t| now < t))
    }
}

/// The pages: one for each topic, then Controls, then About.
const PAGES: usize = TOPICS.len() + 2;
/// The Controls page (`super::controls`): controls.ini's keys, rebound live (#213).
const CONTROLS: usize = TOPICS.len();

#[derive(Default)]
pub(super) struct Menu {
    open: bool,
    page: usize,
    /// Per page: the row the cursor is on and the first one shown.
    cursor: [usize; PAGES],
    top: [usize; PAGES],
    /// While a value is being chosen: its index in the option's picks
    /// (0 the default).
    edit: Option<usize>,
    /// What was held at the last poll.
    held: u32,
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    /// Closed, and the title gets nothing until the closing press is let go ([`CloseHold`]).
    swallow: Option<CloseHold>,
    /// A line for the next panel (a refused change, the log folder opened), and whether it warns.
    note: Option<(String, bool)>,
    /// The prompts' pad, found as the menu opens.
    playstation: bool,
    /// The Controls page's own state.
    controls: super::controls::Page,
    /// While the value being chosen waits for a second A after its warning ([`warning`]): its index.
    asking: Option<usize>,
    /// The marks (`Mark::short`) of the values applied after a warning this session, by option: a
    /// setting is asked about once, again only for another known issue.
    warned: Vec<(usize, &'static str)>,
}

/// A row of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    /// An option, by index into the state's.
    Opt(usize),
    OpenLog,
    /// The add-ons the game asked about and those granted (read only; the
    /// launcher's Owned add-ons row or settings.ini's `owned_addons` sets them).
    OwnedAddons,
    Version,
    /// The World page's Clear weather (Skodar's): the weather back to the game's own cycle now.
    ClearWeather,
    /// The Controls page, whose rows are its own (`super::controls`).
    Controls,
}

/// The line after a page's last row where a player's run hides some of its rows ([`hidden`]).
const HIDDEN_HINT: &str = "Some settings are hidden: DEV=1 in the launcher's Further switches shows all.";

/// Whether a player's run hides option `o`'s row from F10 as one the menu cannot change: it offers one
/// value or none but default on this card ([`offered`]; owner, 1.3.1: "don't even offer the option if
/// there is only one option for a setting": default and Low, Low the default, are one), a
/// variable of the environment fixes it for the run (the launcher's Further switches, a launch
/// variable), or it is experimental ([`larp_game::settings::Setting::experimental`]: the untested
/// group, the rows labelled "(untested)"). A developer's run (`LARP_DEV=1`) shows every row. Only the
/// row is hidden: the option's value applies as before (settings.ini, the defaults, the guards).
/// A row greyed out by another ([`idle`]) stays: it can change once that one does.
fn hidden(s: &State, o: usize) -> bool {
    let opt = &s.opts[o];
    !larp_core::sense::dev() && (offered(opt.def) < 2 || opt.env.is_some() || opt.def.experimental())
}

/// The values of `def` the menu offers on this card (`super::coherent::offered`), default aside.
fn offered(def: &larp_game::settings::Setting) -> usize {
    let card = card();
    def.choices.iter().filter(|c| super::coherent::offered(def.key, c.value, card)).count()
}

/// The host card's features the menu's lists depend on.
fn card() -> super::coherent::Card {
    super::coherent::Card {
        nvidia: larp_gpu::vendor::nvidia_features(),
        dlss: larp_gpu::vendor::dlss_card(),
        dlss_fg: larp_gpu::vendor::dlss_fg_card(),
        skodar: larp_gpu::vendor::skodar_card(),
        rtx_40: larp_gpu::vendor::rtx_40_card(),
    }
}

/// The rows of page `page` as F10 shows them: [`every_item`] less the options a player's run hides
/// ([`hidden`]).
fn items(s: &State, page: usize) -> Vec<Item> {
    let mut list = every_item(s, page);
    list.retain(|&i| !matches!(i, Item::Opt(o) if hidden(s, o)));
    list
}

/// Whether a player's run hides any row of page `page` (its footnote says so).
fn hides(s: &State, page: usize) -> bool {
    items(s, page).len() != every_item(s, page).len()
}

/// The pages F10 offers, in order: those with a row to show (a player's run can hide every row of
/// one); About always.
fn pages(s: &State) -> Vec<usize> {
    (0..PAGES).filter(|&p| !items(s, p).is_empty()).collect()
}

/// The page offered after `page` (before it, not `forward`), round the end.
fn turn(s: &State, page: usize, forward: bool) -> usize {
    let offered = pages(s);
    (1..=PAGES)
        .map(|k| if forward { (page + k) % PAGES } else { (page + PAGES - k % PAGES) % PAGES })
        .find(|p| offered.contains(p))
        .unwrap_or(PAGES - 1)
}

/// The menu off a page with nothing to show, to the next one offered.
fn settle(s: &mut State) {
    if items(s, s.menu.page).is_empty() {
        s.menu.page = turn(s, s.menu.page, true);
    }
}

/// Every row of page `page`: a topic's options (not one given at the launch
/// alone), in the table's order; About's three.
fn every_item(s: &State, page: usize) -> Vec<Item> {
    match TOPICS.get(page) {
        Some(&topic) => {
            let mut list: Vec<Item> =
                (0..s.opts.len()).filter(|&i| s.opts[i].def.topic() == topic && !s.opts[i].def.at_launch()).map(Item::Opt).collect();
            // Clear weather under Weather lasts.
            if let Some(at) = list.iter().position(|&i| matches!(i, Item::Opt(o) if s.opts[o].def.target == Target::World(World::WeatherHold))) {
                list.insert(at + 1, Item::ClearWeather);
            }
            list
        }
        None if page == CONTROLS => vec![Item::Controls],
        None => vec![Item::OpenLog, Item::OwnedAddons, Item::Version],
    }
}

fn page_name(page: usize) -> &'static str {
    TOPICS.get(page).map_or(if page == CONTROLS { "Controls" } else { "About" }, |t| t.name())
}

/// The Owned add-ons row's text: each add-on the game asked about, granted
/// or not, and where the owned ones are set.
fn owned_addons_about(asked: &[(String, bool)]) -> String {
    let each: Vec<String> = asked.iter().map(|(id, owned)| format!("{id} {}", if *owned { "granted" } else { "not owned" })).collect();
    format!(
        "{} Add-ons you own on your Xbox account go in the launcher's Owned add-ons row (store ids, commas between; settings.ini's owned_addons), taken at the next start.",
        if each.is_empty() { "The game has asked about no add-on yet.".to_owned() } else { format!("Asked: {}.", each.join(", ")) }
    )
}

/// larp-dilih's version, as the launcher gives it (`LARP_VERSION`), else this build's own (the
/// workspace's crate version, started without the launcher).
fn version() -> String {
    std::env::var("LARP_VERSION").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

/// The header's version: [`version`], and in a developer's run (`LARP_DEV=1`, every settings guard
/// off) that it is one.
fn header_version(version: &str, dev: bool) -> String {
    if dev { format!("{version} (dev mode: settings unlocked)") } else { version.to_owned() }
}

/// Where the open-the-log-folder row points: the launcher's log folder
/// (`LARP_LOG_DIR`), else the settings file's.
fn log_folder(s: &State) -> std::path::PathBuf {
    std::env::var_os("LARP_LOG_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| s.path.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default()
}

/// Where `pick` stands in an option's picks: the default first.
fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

/// Whether the prompts are PlayStation's: the `button_prompts` option (or
/// `LARP_PROMPTS`) as the run took it, else (auto) the pad used last's, before any a PlayStation
/// pad connected now.
fn playstation(s: &State) -> bool {
    let chosen = s.opts.iter().find(|o| o.def.target == Target::Pad(larp_game::settings::PadPart::Prompts)).and_then(|o| {
        o.env.as_ref().map(|e| e.0.to_ascii_lowercase()).or_else(|| o.running.map(|i| o.def.choices[i].text.to_owned()))
    });
    match chosen.as_deref() {
        Some("playstation" | "ps" | "dualsense") => true,
        Some("xbox" | "keys" | "keycaps" | "keyboard" | "kb") => false,
        _ => larp_core::pad::pad_last_playstation().unwrap_or_else(crate::modules::gameinput::playstation_pad_present),
    }
}

/// The menu's share of a poll of the input: `held`, the actions held now,
/// whether anything at all is pressed, and the keyboard's keys down (the Controls page's
/// key capture). True if the title is to get no input from this poll.
pub fn input(held: u32, anything: bool, keys: &[u8]) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    poll(s, held, anything, keys)
}

/// [`input`] on the menu's state `s`.
fn poll(s: &mut State, held: u32, anything: bool, keys: &[u8]) -> bool {
    let pressed = held & !s.menu.held;
    s.menu.held = held;
    // The Controls page listening for a key has every key (F10 and Esc cancel it).
    if s.menu.open && s.menu.controls.listening() {
        if s.menu.controls.capture(held, pressed, keys) {
            show(s);
        }
        return true;
    }
    if pressed & FIRST_PERSON != 0
        && let Some(o) = s.opts.iter().position(|o| o.def.target == Target::FirstPerson)
    {
        // Its choices are off, on.
        change(s, o, Some(usize::from(!crate::firstperson::on())), true);
        if s.menu.open {
            show(s);
        }
    }
    // LARP_OVERLAY=0: no menu is drawn, so none opens (an unseen one would take the input).
    if pressed & TOGGLE != 0 && overlay::enabled() {
        if s.menu.open {
            // F10 closes: only F10 (or the pad's Menu and left stick) is the closing press.
            close_with(s, TOGGLE);
        } else {
            s.menu.open = true;
            s.menu.swallow = None;
            settle(s);
            s.menu.playstation = playstation(s);
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        if let Some(hold) = &mut s.menu.swallow {
            if hold.keeps(held, anything, Instant::now()) {
                return true;
            }
            if anything {
                tracing::warn!(
                    actions = held,
                    keys = keys.len(),
                    "settings menu: input still held after closing, given back to the title (LARP_MENU_CLOSE_GRACE_MS)"
                );
            }
            s.menu.swallow = None;
        }
        return false;
    }
    let now = Instant::now();
    let mut act = pressed;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act != 0 {
        act_on(s, act);
        if s.menu.open {
            show(s);
        }
    }
    true
}

/// Closes the menu on a Back press (Escape, B), the Controls page's included.
fn close(s: &mut State) {
    close_with(s, BACK | TOGGLE);
}

/// Closes the menu on a press of `sources`, held back from the title until let go ([`CloseHold`]).
fn close_with(s: &mut State, sources: u32) {
    s.menu.controls.cancel();
    s.menu.open = false;
    s.menu.edit = None;
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.swallow = Some(CloseHold::new(s.menu.held, sources, Instant::now(), close_grace()));
    overlay::hide();
}

/// The number option `key` asks for as it stands: the environment's, else the file's, else the
/// title's own as the layer lets it run (`super::floor`; `None`: the default where the title's is
/// not known), for [`super::coherent::idle`].
fn asked(s: &State, key: &str) -> Option<f64> {
    let o = s.opts.iter().find(|o| o.def.key == key)?;
    if let Some((_, v)) = &o.env {
        return Some(*v);
    }
    let wanted = o.wanted.map(|i| o.def.choices[i].value);
    match o.title {
        Some(title) => super::floor(key, wanted, title).or(wanted).or(Some(title)),
        None => wanted,
    }
}

/// Why option `o` can do nothing as the other options stand ([`super::coherent::idle`]): its row is
/// greyed out and its value is left alone.
fn idle(s: &State, o: usize) -> Option<super::coherent::Idle> {
    super::coherent::idle(s.opts[o].def.key, &|k| asked(s, k), s.hdr)
}

/// Whether option `o` is fixed by the environment (then not changed here).
fn fixed(s: &State, o: usize) -> Option<&'static str> {
    s.opts[o].def.env.filter(|_| s.opts[o].env.is_some())
}

fn act_on(s: &mut State, act: u32) {
    settle(s);
    let page = s.menu.page;
    if page == CONTROLS {
        s.menu.note = None;
        match s.menu.controls.act(act) {
            super::controls::After::Stay => {}
            super::controls::After::Close => close(s),
            super::controls::After::Turn(forward) => s.menu.page = turn(s, page, forward),
        }
        return;
    }
    let list = items(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let Some(&item) = list.get(at) else { return };
    s.menu.note = None;
    // A warning waits for this press: A applies, anything else lets it go.
    let asked = s.menu.asking.take();
    if let (Some(e), Item::Opt(o)) = (s.menu.edit, item) {
        let n = s.opts[o].def.choices.len() + 1;
        if act & LEFT != 0 {
            s.menu.edit = Some(step(s, o, e, n - 1));
            return;
        } else if act & RIGHT != 0 {
            s.menu.edit = Some(step(s, o, e, 1));
            return;
        } else if act & CONFIRM != 0 {
            // A value no console runs by default asks first (owner, 1.3): A again applies, B keeps the old one.
            let to = pick(e);
            if asked != Some(e)
                && let Some(text) = warning(s, o, to)
            {
                s.menu.asking = Some(e);
                s.menu.note = Some((text, true));
                return;
            }
            if let Some(m) = s.opts[o].mark(to) {
                s.menu.warned.push((o, m.short()));
            }
            s.menu.edit = None;
            change(s, o, to, true);
            return;
        } else if act & BACK != 0 {
            s.menu.edit = None;
            return;
        }
        // Anything else lets the choice go and does what it does.
        s.menu.edit = None;
    }
    if act & UP != 0 {
        s.menu.cursor[page] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[page] = (at + 1) % list.len();
    } else if act & PREV_PAGE != 0 {
        s.menu.page = turn(s, page, false);
    } else if act & NEXT_PAGE != 0 {
        s.menu.page = turn(s, page, true);
    } else if act & (LEFT | RIGHT | CONFIRM | DEFAULT) != 0 {
        match item {
            Item::Opt(o) => match fixed(s, o) {
                // A greyed-out row: nothing changes, and no frame reset is asked for.
                _ if let Some(i) = idle(s, o) => {
                    s.menu.note = Some((format!("{} Kept as {} for when it applies.", i.why, s.opts[o].text(s.opts[o].wanted)), false));
                }
                Some(var) => s.menu.note = Some((format!("Fixed by {var} in the environment: not changed here."), true)),
                None if act & DEFAULT != 0 => change(s, o, None, true),
                None => {
                    let n = s.opts[o].def.choices.len() + 1;
                    let e = index(s.opts[o].wanted);
                    s.menu.edit = Some(match act {
                        a if a & LEFT != 0 => step(s, o, e, n - 1),
                        a if a & RIGHT != 0 => step(s, o, e, 1),
                        _ => e,
                    });
                }
            },
            Item::OpenLog if act & CONFIRM != 0 => {
                let dir = log_folder(s);
                s.menu.note = Some(match std::process::Command::new("explorer.exe").arg(&dir).spawn() {
                    Ok(_) => (format!("Opened {} in Explorer.", dir.display()), false),
                    Err(e) => (format!("{} could not be opened ({e}).", dir.display()), true),
                });
            }
            Item::ClearWeather if act & CONFIRM != 0 => clear_weather(s),
            Item::OpenLog | Item::OwnedAddons | Item::Version | Item::ClearWeather | Item::Controls => {}
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    // The cursor's row stays in view, and on the last row the footnote too.
    let page = s.menu.page;
    let at = s.menu.cursor[page];
    s.menu.top[page] = view_top(s.menu.top[page], at, items(s, page).len(), hides(s, page));
}

/// The next place from `e` by `by` (1 right, the list's length less one left) in option `o`'s list
/// (0: default) that the menu offers: not what the card cannot run (`super::coherent::offered`).
fn step(s: &State, o: usize, e: usize, by: usize) -> usize {
    let def = s.opts[o].def;
    let n = def.choices.len() + 1;
    let card = card();
    let mut at = e;
    for _ in 0..n {
        at = (at + by) % n;
        if at == 0 || super::coherent::offered(def.key, def.choices[at - 1].value, card) {
            return at;
        }
    }
    e
}

/// Clear weather: Weather back to the game's (written to the file) unless the environment fixes
/// it; either way the weather held now goes back to the game's own cycle.
fn clear_weather(s: &mut State) {
    let fixed = match s.opts.iter().position(|o| o.def.target == Target::World(World::Weather)) {
        Some(w) if s.opts[w].env.is_none() => {
            change(s, w, None, true);
            None
        }
        Some(w) => s.opts[w].def.env,
        None => None,
    };
    crate::world::release();
    println!("settings       menu: clear_weather: the weather back to the game's own cycle");
    s.menu.note = Some((
        match fixed {
            None => "Weather given back to the game's own cycle.".to_owned(),
            Some(var) => format!("Weather given back to the game's own cycle ({var} sets it again at the next start)."),
        },
        false,
    ));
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

/// The first row shown so that row `at` of `len` is in view, from `top`; with a footnote after the
/// last row (`footnote`), the last row brings it into view too.
fn view_top(top: usize, at: usize, len: usize, footnote: bool) -> usize {
    let below = if footnote && at + 1 >= len { at + 1 } else { at };
    in_view(in_view(top, below), at)
}

/// The file's value of option `o` becomes `to`: written to the file at
/// once (unless not `write`, the settings script's), and given to the title at once or at the next start.
pub(super) fn change(s: &mut State, o: usize, to: Pick, write: bool) {
    let opt = &mut s.opts[o];
    if opt.wanted == to {
        return;
    }
    let (was, def) = (opt.text(opt.wanted), opt.def);
    opt.wanted = to;
    let text = to.map_or("default", |i| def.choices[i].text);
    s.file.set(def.key, text, def.page);
    let saved = match write.then(|| save(&s.path, &s.file.text())) {
        None => "not written (LARP_SETTINGS_SCRIPT)".to_owned(),
        Some(Ok(())) => format!("written to {}", s.path.display()),
        Some(Err(e)) => format!("not written to {} ({e})", s.path.display()),
    };
    let opt = &mut s.opts[o];
    let when = match opt.when(s.live, s.hdr) {
        w @ (When::Now | When::Reset) if !def.target.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
            if w == When::Now { "at once, by the layer" } else { "at the title's frame reset, which the layer asks for" }
                .to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now { "at once" } else { "at once, by the title's frame reset" }.to_owned()
        }
        When::Start(why) | When::Restart(why) => format!("at the next start ({why})"),
    };
    println!("settings       menu: {} {} -> {}, {when}; {saved}", def.key, was, opt.text(to));
    if matches!(def.target, Target::Upscaler | Target::UpscalerScale | Target::FrameGeneration | Target::FrameGenerator) {
        super::cohere(&mut s.opts, true);
    }
    super::fingerprint(&s.opts);
}

/// The question before value `to` of option `o` is applied from F10, if it asks one: for a value no
/// console runs by default (`Opt::mark`), once a setting a session, and again for another known issue
/// (Medium, High, Ultra of lamp shadows ask once; GI High, then Ultra's PR #248, twice). settings.ini
/// and the settings script never ask (the session's line names their values).
fn warning(s: &State, o: usize, to: Pick) -> Option<String> {
    let opt = &s.opts[o];
    // The value it has already: nothing changes, nothing to ask.
    let m = opt.mark(to).filter(|_| opt.env.is_none() && opt.wanted != to)?;
    let seen: Vec<&str> = s.menu.warned.iter().filter(|(w, _)| *w == o).map(|(_, short)| *short).collect();
    let again = seen.is_empty() || (matches!(m, larp_game::settings::Mark::Known(_)) && !seen.contains(&m.short()));
    again.then(|| m.warning(opt.def.label, &opt.text(to)))
}

/// The description's sentence for value `shown` of `opt` where no console runs it by default: the
/// value and its mark in words (a known issue by its number).
fn marked_about(opt: &super::Opt, shown: Pick) -> Option<String> {
    let m = opt.mark(shown).filter(|_| opt.env.is_none())?;
    Some(format!("{}: {}.", opt.text(shown), m.long()))
}

/// The menu as it stands, shown from the next present.
fn show(s: &State) {
    let page = s.menu.page;
    let ps = s.menu.playstation;
    if page == CONTROLS {
        let c = s.menu.controls.shown();
        let offered = pages(s);
        overlay::show_menu(View {
            version: header_version(&version(), larp_core::sense::dev()),
            pages: offered.iter().map(|&p| page_name(p).to_owned()).collect(),
            page: offered.iter().position(|&p| p == page).unwrap_or(0),
            title: c.title,
            hint: c.hint,
            rows: c.rows,
            footnote: String::new(),
            selected: c.selected,
            top: c.top,
            editing: c.editing,
            about_title: c.about_title,
            about: c.about,
            status: c.status,
            warn: c.warn,
            pad: if ps { Pad::PlayStation } else { Pad::Xbox },
        });
        return;
    }
    let list = items(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let rows = list
        .iter()
        .enumerate()
        .map(|(i, &item)| match item {
            Item::Opt(o) => {
                let opt = &s.opts[o];
                let mut tags = Vec::new();
                if matches!(opt.when(s.live, s.hdr), When::Start(_) | When::Restart(_)) {
                    tags.push(Tag::Restart);
                }
                if opt.def.page == Page::Untested {
                    tags.push(Tag::Untested);
                }
                if opt.env.is_some() {
                    tags.push(Tag::Env);
                }
                // A value no console runs by default has its mark beside it (`Opt::shown`).
                let value = match (&opt.env, s.menu.edit.filter(|_| i == at)) {
                    (Some((text, _)), _) => text.clone(),
                    (None, Some(e)) => opt.shown(pick(e)),
                    (None, None) => opt.shown(opt.wanted),
                };
                let idle = idle(s, o).map(|i| i.short.to_owned());
                MenuRow { label: opt.def.label.to_owned(), tags, arrows: opt.env.is_none() && idle.is_none(), value, idle }
            }
            Item::OpenLog => MenuRow {
                label: "Open the log folder".into(),
                tags: Vec::new(),
                value: if ps { "press \u{2715}" } else { "press A" }.into(),
                arrows: false,
                idle: None,
            },
            Item::OwnedAddons => {
                let asked = crate::modules::xstore::asked();
                let granted = asked.iter().filter(|(_, owned)| *owned).count();
                MenuRow { label: "Owned add-ons".into(), tags: Vec::new(), value: format!("{granted} of {} asked", asked.len()), arrows: false, idle: None }
            }
            Item::Version => MenuRow { label: "Version".into(), tags: Vec::new(), value: version(), arrows: false, idle: None },
            Item::ClearWeather => MenuRow {
                label: "Clear weather".into(),
                tags: Vec::new(),
                value: if ps { "press \u{2715}" } else { "press A" }.into(),
                arrows: false,
                idle: None,
            },
            Item::Controls => MenuRow { label: "Controls".into(), tags: Vec::new(), value: String::new(), arrows: false, idle: None },
        })
        .collect();
    let (about_title, about, mut status, mut warn) = match list.get(at) {
        Some(&Item::Opt(o)) => {
            let opt = &s.opts[o];
            let (status, warn) = match (&opt.env, opt.def.env) {
                _ if let Some(i) = idle(s, o) => (i.why.to_owned(), false),
                (Some((text, _)), Some(var)) => (format!("Fixed by {var}={text} in the environment; the file's value is not used."), false),
                _ if s.manager.is_none() && opt.def.target.in_block() => {
                    ("No hooks for this build: the title's settings are not changed.".to_owned(), true)
                }
                _ => {
                    let when = opt.when(s.live, s.hdr);
                    let running = if opt.wanted != opt.running && !matches!(when, When::Now | When::Reset) {
                        format!("This run: {}.", opt.text(opt.running))
                    } else {
                        super::ours_status(opt.def.target)
                    };
                    (format!("{} {running}", file::when(when)).trim_end().to_owned(), false)
                }
            };
            let about = match s.menu.edit {
                Some(_) => format!("{} Now: {}.", opt.def.about, opt.text(opt.wanted)),
                None => opt.def.about.to_owned(),
            };
            // The value shown, if no console runs it by default: its mark in words.
            let about = match marked_about(opt, s.menu.edit.map_or(opt.wanted, pick)) {
                Some(mark) => format!("{about} {mark}"),
                None => about,
            };
            (opt.def.label.to_owned(), about, status, warn)
        }
        Some(Item::OpenLog) => (
            "Open the log folder".to_owned(),
            format!("Opens {} in Explorer: one log a run, for bug reports.", log_folder(s).display()),
            String::new(),
            false,
        ),
        Some(Item::OwnedAddons) => (
            "Owned add-ons".to_owned(),
            owned_addons_about(&crate::modules::xstore::asked()),
            String::new(),
            false,
        ),
        Some(Item::Version) => (
            "Version".to_owned(),
            "larp-dilih: CNF's larp, DropItLikeItsHot's work and the community's fixes. GPL-3.0-or-later.".to_owned(),
            String::new(),
            false,
        ),
        Some(Item::Controls) => (String::new(), String::new(), String::new(), false),
        Some(Item::ClearWeather) => (
            "Clear weather".to_owned(),
            "The weather goes back to the game's own cycle now, and Weather to the game's.".to_owned(),
            crate::world::status(crate::world::Line::Weather),
            false,
        ),
        None => (String::new(), String::new(), String::new(), false),
    };
    if let Some((note, w)) = &s.menu.note {
        (status, warn) = (note.clone(), *w);
    }
    let topic = TOPICS.get(page).copied();
    let offered = pages(s);
    overlay::show_menu(View {
        version: header_version(&version(), larp_core::sense::dev()),
        pages: offered.iter().map(|&p| page_name(p).to_owned()).collect(),
        page: offered.iter().position(|&p| p == page).unwrap_or(0),
        title: page_name(page).to_owned(),
        hint: match topic {
            None => format!("larp-dilih {}", version()),
            Some(t) => t.hint().to_owned(),
        },
        rows,
        footnote: if hides(s, page) { HIDDEN_HINT.to_owned() } else { String::new() },
        selected: at,
        top: s.menu.top[page].min(at),
        editing: s.menu.edit.is_some(),
        about_title,
        about,
        status,
        warn,
        pad: if ps { Pad::PlayStation } else { Pad::Xbox },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_game::settings::Topic;

    #[test]
    fn the_cursor_stays_in_view() {
        assert_eq!(in_view(0, 0), 0);
        assert_eq!(in_view(0, VISIBLE_ROWS - 1), 0);
        assert_eq!(in_view(0, VISIBLE_ROWS), 1);
        assert_eq!(in_view(5, 2), 2);
        assert_eq!(in_view(3, 20), 21 - VISIBLE_ROWS);
    }

    #[test]
    fn every_option_of_the_file_is_on_exactly_one_page() {
        use larp_game::settings::SETTINGS;
        let menu: Vec<&str> = SETTINGS.iter().filter(|s| !s.at_launch()).map(|s| s.key).collect();
        let mut on_pages = Vec::new();
        for t in TOPICS {
            on_pages.extend(SETTINGS.iter().filter(|s| !s.at_launch() && s.topic() == t).map(|s| s.key));
        }
        on_pages.sort_unstable();
        let mut want = menu.clone();
        want.sort_unstable();
        assert_eq!(on_pages, want);
        assert_eq!(PAGES, 11);
        assert_eq!(page_name(CONTROLS), "Controls");
        assert_eq!(page_name(PAGES - 1), "About");
    }

    /// The menu's state over the table's options as this run offers them (`super::super::unlocked`, as
    /// `load` makes them), at their defaults but for `wanted`.
    fn state_with(wanted: &[(&str, &str)]) -> State {
        state_of(wanted, super::super::unlocked)
    }

    /// [`state_with`] over the table's options as `of` makes them.
    fn state_of(wanted: &[(&str, &str)], of: impl Fn(&'static larp_game::settings::Setting) -> &'static larp_game::settings::Setting) -> State {
        let opts = larp_game::settings::SETTINGS
            .iter()
            .map(of)
            .map(|def| {
                let pick = wanted.iter().find(|(k, _)| *k == def.key).map(|(_, text)| def.choices.iter().position(|c| c.text == *text).unwrap());
                super::super::Opt { def, wanted: pick, running: pick, queued: None, title: None, env: None }
            })
            .collect();
        State {
            path: std::env::temp_dir().join("larp-f10-rows-test-never-written.ini"),
            file: file::File::parse(""),
            opts,
            menu: Menu::default(),
            manager: None,
            live: true,
            applied: true,
            hdr: super::super::coherent::Hdr { on: true, tone_mapping: true },
        }
    }

    /// The cursor on option `key`'s row of its page.
    fn on_row(s: &mut State, key: &str) -> usize {
        let o = s.opts.iter().position(|o| o.def.key == key).unwrap();
        let page = TOPICS.iter().position(|&t| t == s.opts[o].def.topic()).unwrap();
        s.menu.page = page;
        s.menu.cursor[page] = items(s, page).iter().position(|&i| i == Item::Opt(o)).unwrap();
        o
    }

    #[test]
    fn a_greyed_out_row_takes_no_change_and_keeps_its_value() {
        let mut s = state_with(&[("upscaler", "off"), ("upscaler_mode", "ultra quality")]);
        let mode = on_row(&mut s, "upscaler_mode");
        let ultra = s.opts[mode].wanted;
        assert_eq!(idle(&s, mode).map(|i| i.short), Some("needs an upscaler"));
        for press in [LEFT, RIGHT, CONFIRM, DEFAULT] {
            act_on(&mut s, press);
            assert_eq!(s.menu.edit, None, "no value is chosen on a greyed-out row");
            assert_eq!(s.opts[mode].wanted, ultra, "kept");
            assert_eq!(s.opts[mode].queued, None, "nothing for the title");
            let note = &s.menu.note.as_ref().expect("says why").0;
            assert!(note.starts_with("Needs an upscaler") && note.contains("ultra quality"), "{note}");
        }
        assert!(!s.path.exists(), "the file was not written");
        // With an upscaler the row works again, the value chosen as it was.
        let up = s.opts.iter().position(|o| o.def.key == "upscaler").unwrap();
        s.opts[up].wanted = Some(1);
        assert_eq!(idle(&s, mode), None);
        assert_eq!(s.opts[mode].text(s.opts[mode].wanted), "ultra quality");
    }

    #[test]
    fn the_rows_a_rule_greys_out_follow_the_file() {
        let s = state_with(&[("hdr_tonemap", "renodrt"), ("frame_generation", "2x"), ("weather", "sunny")]);
        let row = |key: &str| idle(&s, s.opts.iter().position(|o| o.def.key == key).unwrap()).map(|i| i.short);
        assert_eq!(row("upscaler_mode"), None, "the default upscaler is DLSS or FSR");
        assert_eq!(row("scaling_mode"), Some("only with upscaler off"));
        assert_eq!(row("frame_generator"), None);
        assert_eq!(row("hdr_peak_nits"), None);
        assert_eq!(row("season"), None);
        assert_eq!(row("first_person_fov"), Some("needs first person"));
        let s = state_with(&[]);
        let row = |key: &str| idle(&s, s.opts.iter().position(|o| o.def.key == key).unwrap()).map(|i| i.short);
        assert_eq!(row("frame_generator"), Some("needs frame generation"));
        assert_eq!(row("hdr_vignette"), Some("needs a tone mapper"));
        assert_eq!(row("weather_hold"), Some("needs a weather"));
        assert_eq!(row("upscaler"), None);
    }

    /// The short idle label of option `key`'s row.
    fn row_idle(s: &State, key: &str) -> Option<&'static str> {
        idle(s, s.opts.iter().position(|o| o.def.key == key).unwrap()).map(|i| i.short)
    }

    #[test]
    fn a_tone_mapper_turned_on_in_a_run_without_its_shaders_waits_for_the_next_start() {
        use super::super::coherent::Hdr;
        let mut s = state_writing(&[("hdr_tonemap", "off"), ("hdr_contrast", "1.1")], "tonemap-restart");
        s.hdr = Hdr { on: true, tone_mapping: false };
        let t = on_row(&mut s, "hdr_tonemap");
        assert_eq!(s.opts[t].when(s.live, s.hdr), When::Restart("its shaders are read once, at start"));
        assert_eq!(row_idle(&s, "hdr_tonemap"), None, "it can be chosen");
        assert_eq!(row_idle(&s, "hdr_contrast"), Some("needs a tone mapper"));
        // Off -> RenoDRT: written for the next start; this run keeps off, nothing given to the layer.
        let renodrt = s.opts[t].def.choices.iter().position(|c| c.text == "renodrt");
        change(&mut s, t, renodrt, true);
        assert_eq!((s.opts[t].wanted, s.opts[t].running, s.opts[t].queued), (renodrt, Some(0), None));
        assert!(gone(&s).contains("hdr_tonemap = renodrt"), "the next start reads it");
        // Its rows say so instead of looking as if they worked.
        for key in ["hdr_peak_nits", "hdr_contrast", "hdr_vignette"] {
            assert_eq!(row_idle(&s, key), Some("restart to apply"), "{key}");
        }
        let c = on_row(&mut s, "hdr_contrast");
        act_on(&mut s, RIGHT);
        assert_eq!(s.menu.edit, None, "no value is chosen on a row that waits");
        let note = &s.menu.note.as_ref().expect("says why").0;
        assert!(note.starts_with("Restart to apply") && note.contains("1.1"), "{note}");
        assert_eq!(s.opts[c].text(s.opts[c].wanted), "1.1", "kept");
        // Back to off: a tone mapper first again.
        change(&mut s, t, Some(0), false);
        assert_eq!(row_idle(&s, "hdr_contrast"), Some("needs a tone mapper"));
    }

    #[test]
    fn with_the_tone_mappings_shaders_read_a_tone_mapper_changes_at_once() {
        use super::super::coherent::Hdr;
        let mut s = state_with(&[("hdr_tonemap", "renodrt")]);
        s.hdr = Hdr { on: true, tone_mapping: true };
        let t = on_row(&mut s, "hdr_tonemap");
        assert_eq!(s.opts[t].when(s.live, s.hdr), When::Now);
        assert_eq!(row_idle(&s, "hdr_saturation"), None);
        // RenoDRT -> ACES -> off -> the game's curve, each given to the layer at once (no restart).
        for (text, rows) in [("aces", None), ("off", Some("needs a tone mapper")), ("game", None)] {
            let to = s.opts[t].def.choices.iter().position(|c| c.text == text);
            change(&mut s, t, to, false);
            assert_eq!((s.opts[t].wanted, s.opts[t].running), (to, to), "{text}");
            assert_eq!(row_idle(&s, "hdr_saturation"), rows, "{text}");
        }
    }

    #[test]
    fn with_hdr_off_the_tone_mapper_is_chosen_for_a_start_with_hdr_and_its_rows_need_hdr_on() {
        use super::super::coherent::Hdr;
        for (from, to) in [("off", "aces"), ("aces", "renodrt")] {
            let mut s = state_writing(&[("hdr_tonemap", from)], &format!("tonemap-hdr-off-{from}"));
            s.hdr = Hdr { on: false, tone_mapping: false };
            for key in ["hdr_peak_nits", "hdr_black_floor", "hdr_vignette"] {
                assert_eq!(row_idle(&s, key), Some("needs HDR on"), "{key} {from}");
            }
            // The tone mapper itself stays editable (owner, 1.3): marked RESTART, its choice written.
            assert_eq!(row_idle(&s, "hdr_tonemap"), None, "{from}");
            let t = on_row(&mut s, "hdr_tonemap");
            assert_eq!(s.opts[t].when(s.live, s.hdr), When::Restart("it needs HDR on, and its shaders are read once, at start"));
            let was = s.opts[t].wanted;
            act_on(&mut s, RIGHT);
            assert!(s.menu.edit.is_some(), "a value can be chosen: {from}");
            let to = s.opts[t].def.choices.iter().position(|c| c.text == to);
            change(&mut s, t, to, true);
            assert_eq!((s.opts[t].wanted, s.opts[t].running, s.opts[t].queued), (to, was, None), "{from}");
            let text = gone(&s);
            assert!(text.contains(&format!("hdr_tonemap = {}", s.opts[t].text(to))), "{text}");
            // Its rows still wait for HDR.
            assert_eq!(row_idle(&s, "hdr_contrast"), Some("needs HDR on"));
        }
    }

    /// What RIGHT steps through on option `key`'s row from `from`, in a developer's run (`dev`) or not,
    /// each value as F10 shows it (with its mark).
    fn steps(dev: bool, key: &str, from: &str) -> Vec<String> {
        larp_core::sense::dev_for_this_thread(Some(dev));
        let mut s = state_with(&[(key, from)]);
        let o = on_row(&mut s, key);
        let n = s.opts[o].def.choices.len() + 1;
        let stepped = (0..n)
            .map(|_| {
                act_on(&mut s, RIGHT);
                s.opts[o].shown(s.menu.edit.and_then(pick))
            })
            .collect();
        larp_core::sense::dev_for_this_thread(None);
        stepped
    }

    #[test]
    fn f10_offers_every_value_with_the_non_console_ones_marked() {
        for dev in [false, true] {
            assert_eq!(steps(dev, "shadow_soft_shadows", "high"), ["ultra (#180)", "title", "low", "medium (#180)", "high"]);
            assert_eq!(
                steps(dev, "global_illumination_quality", "medium"),
                ["high (non-console)", "ultra (PR #248)", "title", "low (non-console)", "medium"]
            );
            assert_eq!(steps(dev, "rt_dynamic_shadows", "on"), ["title", "off (non-console)", "on"]);
            assert_eq!(steps(dev, "rt_lod_light_shadows", "off"), ["on (non-console)", "title", "off"]);
        }
        // A developer's run (Developer mode) has the whole list of the three a player's run holds at Low.
        assert_eq!(steps(true, "rt_local_shadows", "low"), ["medium (#244)", "high (#244)", "ultra (#244)", "title", "low"]);
        assert_eq!(steps(true, "rt_directional_shadows", "low"), ["medium (known issue)", "high (known issue)", "ultra (known issue)", "title", "low"]);
        // The structures: Series S's (and larp's) Low and Series X's High unmarked.
        assert_eq!(steps(true, "bvh_quality", "low"), ["medium (non-console)", "high", "ultra (non-console)", "ultra+ (non-console)", "title", "low"]);
    }

    #[test]
    fn a_players_f10_holds_the_structures_and_sun_and_lamp_shadows_at_low() {
        // 1.3.1, as in 1.3 RC4: default and low alone, so the row is one a player's F10 does not show; a
        // developer's shows it with the whole list.
        for dev in [false, true] {
            larp_core::sense::dev_for_this_thread(Some(dev));
            let s = state_with(&[]);
            for key in ["bvh_quality", "rt_directional_shadows", "rt_local_shadows"] {
                let o = s.opts.iter().position(|o| o.def.key == key).unwrap();
                let texts: Vec<&str> = s.opts[o].def.choices.iter().map(|c| c.text).collect();
                assert_eq!(texts == ["low"], !dev, "{key}: {texts:?}");
                assert_eq!(hidden(&s, o), !dev, "{key}");
            }
            let soft = s.opts.iter().position(|o| o.def.key == "shadow_soft_shadows").unwrap();
            assert!(!hidden(&s, soft), "soft shadows: the whole list in either run");
            larp_core::sense::dev_for_this_thread(None);
        }
    }

    #[test]
    fn a_row_of_one_choice_is_hidden_from_a_player_and_shown_in_developer_mode() {
        // Owner, 1.3.1: "don't even offer the option if there is only one option for a setting". Default and one
        // value (Low the default) is one choice; so is a list the card cuts to one (Reflex off a card without it).
        let s = state_with(&[]);
        let row = |key: &str| s.opts.iter().position(|o| o.def.key == key).unwrap();
        let reflex = row("reflex");
        let one_here = offered(s.opts[reflex].def) < 2;
        assert_eq!(one_here, !larp_gpu::vendor::nvidia_features(), "Reflex: off alone off NVIDIA");
        for dev in [false, true] {
            larp_core::sense::dev_for_this_thread(Some(dev));
            for (o, opt) in s.opts.iter().enumerate().filter(|(_, o)| !o.def.at_launch() && o.env.is_none() && !o.def.experimental()) {
                assert_eq!(hidden(&s, o), !dev && offered(opt.def) < 2, "{} (dev {dev})", opt.def.key);
            }
            assert_eq!(hidden(&s, reflex), !dev && one_here, "reflex (dev {dev})");
            larp_core::sense::dev_for_this_thread(None);
        }
    }

    /// [`state_with`] writing its file to a path of its own (`name`), removed by [`gone`].
    fn state_writing(wanted: &[(&str, &str)], name: &str) -> State {
        let mut s = state_with(wanted);
        s.path = std::env::temp_dir().join(format!("larp-console-mark-{name}-{}.ini", std::process::id()));
        s
    }

    /// The file `s` wrote, removed.
    fn gone(s: &State) -> String {
        let text = std::fs::read_to_string(&s.path).unwrap_or_default();
        let _ = std::fs::remove_file(&s.path);
        text
    }

    #[test]
    fn a_marked_value_asks_first_and_a_applies_it() {
        // A developer's run: a player's holds the lamp shadows at Low (1.3.1).
        larp_core::sense::dev_for_this_thread(Some(true));
        let mut s = state_writing(&[("rt_local_shadows", "low")], "asks");
        let o = on_row(&mut s, "rt_local_shadows");
        act_on(&mut s, RIGHT);
        assert_eq!(s.opts[o].shown(s.menu.edit.and_then(pick)), "medium (#244)");
        assert_eq!(marked_about(&s.opts[o], s.menu.edit.and_then(pick)).as_deref(), Some("medium: known issue #244: black 16 x 16 blocks in lamp shadows."));
        // A: the warning, nothing applied yet; the choice stays open (A sets, B cancels).
        act_on(&mut s, CONFIRM);
        let (text, warns) = s.menu.note.clone().expect("a warning");
        assert_eq!(text, "Ray-traced local shadows medium: known issue #244, black 16 x 16 blocks in lamp shadows. Not a console default. Apply anyway?");
        assert!(warns);
        assert_eq!((s.menu.edit, s.opts[o].wanted, s.opts[o].queued), (Some(2), Some(0), None));
        // A again: applied.
        act_on(&mut s, CONFIRM);
        assert_eq!((s.menu.edit, s.opts[o].wanted, s.menu.note.is_none()), (None, Some(1), true));
        // Once a setting a session: High (the same #244) applies at once.
        act_on(&mut s, RIGHT);
        assert_eq!(s.opts[o].shown(s.menu.edit.and_then(pick)), "high (#244)");
        act_on(&mut s, CONFIRM);
        assert_eq!((s.menu.edit, s.opts[o].wanted, s.menu.note.is_none()), (None, Some(2), true));
        assert!(gone(&s).contains("rt_local_shadows = high"));
        larp_core::sense::dev_for_this_thread(None);
    }

    #[test]
    fn cancel_keeps_the_old_value_and_an_unmarked_value_asks_nothing() {
        // A developer's run: a player's holds the lamp shadows and the structures at Low (1.3.1).
        larp_core::sense::dev_for_this_thread(Some(true));
        let mut s = state_writing(&[("rt_local_shadows", "low")], "cancel");
        let o = on_row(&mut s, "rt_local_shadows");
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert!(s.menu.note.as_ref().is_some_and(|n| n.1), "asked");
        act_on(&mut s, BACK);
        assert_eq!((s.menu.edit, s.opts[o].wanted, s.menu.asking), (None, Some(0), None), "cancelled: Low kept");
        assert!(!s.path.exists(), "nothing written");
        // Cancelled, so asked again; stepping on lets the question go.
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert!(s.menu.asking.is_some());
        act_on(&mut s, RIGHT);
        assert_eq!(s.menu.asking, None);
        // A console's (or larp's) default applies at once: soft shadows Low (larp's), High (the consoles').
        let mut s = state_writing(&[("shadow_soft_shadows", "medium")], "unmarked");
        let soft = on_row(&mut s, "shadow_soft_shadows");
        act_on(&mut s, LEFT);
        assert_eq!(s.opts[soft].shown(s.menu.edit.and_then(pick)), "low");
        act_on(&mut s, CONFIRM);
        assert_eq!((s.menu.edit, s.opts[soft].wanted, s.menu.note.is_none()), (None, Some(0), true));
        act_on(&mut s, RIGHT);
        act_on(&mut s, RIGHT);
        assert_eq!(s.opts[soft].shown(s.menu.edit.and_then(pick)), "high");
        act_on(&mut s, CONFIRM);
        assert_eq!((s.opts[soft].wanted, s.menu.note.is_none()), (Some(2), true));
        let _ = gone(&s);
        // Default (Y) never asks.
        let mut s = state_writing(&[("bvh_quality", "ultra+")], "default");
        let bvh = on_row(&mut s, "bvh_quality");
        act_on(&mut s, DEFAULT);
        assert_eq!((s.opts[bvh].wanted, s.menu.note.is_none()), (None, true));
        let _ = gone(&s);
        larp_core::sense::dev_for_this_thread(None);
    }

    #[test]
    fn another_known_issue_asks_again() {
        larp_core::sense::dev_for_this_thread(Some(false));
        let mut s = state_writing(&[("global_illumination_quality", "medium")], "again");
        let gi = on_row(&mut s, "global_illumination_quality");
        // High: not a console default, asked.
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!(s.menu.note.as_ref().map(|n| n.0.as_str()), Some("Global illumination quality high: not a console default. Apply anyway?"));
        act_on(&mut s, CONFIRM);
        assert_eq!(s.opts[gi].wanted, Some(2));
        // Ultra: PR #248, asked again.
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!(
            s.menu.note.as_ref().map(|n| n.0.as_str()),
            Some("Global illumination quality ultra: known issue PR #248, an 8 x 8 grid on cars and glass. Not a console default. Apply anyway?")
        );
        act_on(&mut s, CONFIRM);
        assert_eq!(s.opts[gi].wanted, Some(3));
        // Low (not a console default either): no new known issue, asked no more.
        act_on(&mut s, RIGHT);
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!((s.opts[gi].wanted, s.menu.note.is_none()), (Some(0), true));
        let _ = gone(&s);
        // The marked values of the other settings' rows read in words too.
        assert_eq!(marked_about(&s.opts[gi], Some(3)).as_deref(), Some("ultra: known issue PR #248: an 8 x 8 grid on cars and glass."));
        assert_eq!(marked_about(&s.opts[gi], Some(2)).as_deref(), Some("high: non-console: neither Series S's nor Series X's default."));
        assert_eq!(marked_about(&s.opts[gi], Some(1)), None);
        larp_core::sense::dev_for_this_thread(None);
    }

    /// The options F10 shows over every page, by key.
    fn shown_keys(s: &State) -> Vec<&'static str> {
        (0..PAGES).flat_map(|p| items(s, p)).filter_map(|i| if let Item::Opt(o) = i { Some(s.opts[o].def.key) } else { None }).collect()
    }

    /// [`state_with`] with the upscaler fixed off by `LARP_UPSCALER`, as a launch variable would.
    fn state_with_the_upscaler_fixed() -> State {
        let mut s = state_with(&[]);
        let up = s.opts.iter().position(|o| o.def.key == "upscaler").unwrap();
        assert_eq!(s.opts[up].def.env, Some("LARP_UPSCALER"));
        s.opts[up].env = Some(("off".into(), 0.0));
        s
    }

    #[test]
    fn a_players_f10_hides_the_rows_it_cannot_change() {
        larp_core::sense::dev_for_this_thread(Some(false));
        let s = state_with_the_upscaler_fixed();
        let shown = shown_keys(&s);
        // Fixed by the environment, experimental: hidden.
        for key in ["upscaler", "water_quality", "rt_clarity", "gi_high_plus"] {
            assert!(!shown.contains(&key), "{key} is hidden");
        }
        // The settings with console defaults: a player's rows, every value offered; but the structures and
        // sun and lamp shadows, held at Low (default and low alone, 1.3.1 as in 1.3 RC4): hidden.
        let held = ["bvh_quality", "rt_directional_shadows", "rt_local_shadows"];
        for d in larp_game::settings::CONSOLE_DEFAULTS {
            assert_eq!(shown.contains(&d.key), !held.contains(&d.key), "{} is shown unless held", d.key);
        }
        // Greyed out by another row: shown, with why.
        for key in ["upscaler_mode", "frame_generator", "weather_hold", "hdr_vignette", "first_person_fov"] {
            assert!(shown.contains(&key), "{key} is shown");
            assert!(idle(&s, s.opts.iter().position(|o| o.def.key == key).unwrap()).is_some(), "{key} is greyed out");
        }
        // Exactly the rows the rule leaves: one value offered on this card or none (but default) is no choice.
        for (o, opt) in s.opts.iter().enumerate().filter(|(_, o)| !o.def.at_launch()) {
            let locked = offered(opt.def) < 2 || opt.env.is_some() || opt.def.experimental();
            assert_eq!(shown.contains(&opt.def.key), !locked, "{}", opt.def.key);
            assert_eq!(hidden(&s, o), locked, "{}", opt.def.key);
        }
        // The pages with hidden rows say so; About hides nothing.
        let rt = TOPICS.iter().position(|&t| t == Topic::RayTracing).unwrap();
        assert!(hides(&s, rt), "the untested rows of the page");
        assert!(pages(&s).contains(&rt), "the Ray tracing page has a player's rows");
        assert!(!hides(&s, PAGES - 1));
        // A developer's run shows every row of the file, the same state.
        larp_core::sense::dev_for_this_thread(Some(true));
        let mut got = shown_keys(&s);
        larp_core::sense::dev_for_this_thread(None);
        let mut want: Vec<&str> = s.opts.iter().filter(|o| !o.def.at_launch()).map(|o| o.def.key).collect();
        want.sort_unstable();
        got.sort_unstable();
        assert_eq!(got, want);
        larp_core::sense::dev_for_this_thread(Some(true));
        assert!((0..PAGES).all(|p| !hides(&s, p)));
        assert_eq!(pages(&s), (0..PAGES).collect::<Vec<_>>());
        larp_core::sense::dev_for_this_thread(None);
    }

    #[test]
    fn moving_through_a_page_skips_its_hidden_rows() {
        larp_core::sense::dev_for_this_thread(Some(false));
        let mut s = state_with_the_upscaler_fixed();
        // The Controls page moves through its own rows (`super::super::controls`).
        for page in pages(&s).into_iter().filter(|&p| p != CONTROLS) {
            s.menu.page = page;
            let list = items(&s, page);
            let n = list.len();
            assert!(n > 0, "{} offered with no row", page_name(page));
            // Down round the page: every row once, each a shown one, back to the first.
            let mut seen = Vec::new();
            for _ in 0..n {
                act_on(&mut s, DOWN);
                let at = s.menu.cursor[page];
                assert!(at < n, "{}: cursor {at} of {n}", page_name(page));
                assert!(!matches!(list[at], Item::Opt(o) if hidden(&s, o)));
                // The cursor's row in view; on the last row the footnote's slot too.
                let top = s.menu.top[page];
                assert!(top <= at && at < top + VISIBLE_ROWS, "{}: row {at} from {top}", page_name(page));
                if at + 1 == n && hides(&s, page) {
                    assert!(n < top + VISIBLE_ROWS, "{}: the footnote is in view", page_name(page));
                }
                seen.push(at);
            }
            assert_eq!(s.menu.cursor[page], 0);
            seen.sort_unstable();
            assert_eq!(seen, (0..n).collect::<Vec<_>>());
            // Up from the first goes to the last.
            act_on(&mut s, UP);
            assert_eq!(s.menu.cursor[page], n - 1);
            act_on(&mut s, DOWN);
        }
        larp_core::sense::dev_for_this_thread(None);
    }

    #[test]
    fn a_page_with_every_row_hidden_is_skipped() {
        larp_core::sense::dev_for_this_thread(Some(false));
        // Every row of the Upscaling page fixed by the environment.
        let mut s = state_with(&[]);
        let up = TOPICS.iter().position(|&t| t == Topic::Upscaling).unwrap();
        for o in s.opts.iter_mut().filter(|o| o.def.topic() == Topic::Upscaling) {
            o.env = Some(("1".into(), 1.0));
        }
        assert!(items(&s, up).is_empty());
        let offered = pages(&s);
        assert!(!offered.contains(&up) && offered.contains(&(up - 1)) && offered.contains(&(PAGES - 1)));
        // The pages round, either way: the offered ones in order, never the empty one.
        s.menu.page = offered[0];
        for k in 1..=offered.len() {
            act_on(&mut s, NEXT_PAGE);
            assert_eq!(s.menu.page, offered[k % offered.len()]);
        }
        for k in (0..offered.len()).rev() {
            act_on(&mut s, PREV_PAGE);
            assert_eq!(s.menu.page, offered[k]);
        }
        // Left on the empty page, the next press moves off it.
        s.menu.page = up;
        act_on(&mut s, DOWN);
        assert_eq!(s.menu.page, turn(&s, up, true));
        assert_ne!(s.menu.page, up);
        // A developer's run offers it.
        larp_core::sense::dev_for_this_thread(Some(true));
        assert!(pages(&s).contains(&up));
        larp_core::sense::dev_for_this_thread(None);
    }

    #[test]
    fn the_last_row_brings_the_footnote_into_view() {
        assert_eq!(view_top(0, 2, 3, true), 0);
        assert_eq!(view_top(0, VISIBLE_ROWS - 1, VISIBLE_ROWS, true), 1);
        assert_eq!(view_top(0, VISIBLE_ROWS - 1, VISIBLE_ROWS, false), 0);
        assert_eq!(view_top(0, 9, 10, true), 10 + 1 - VISIBLE_ROWS);
        assert_eq!(view_top(5, 0, 10, true), 0);
    }

    #[test]
    fn the_header_says_dev_mode_only_in_a_developers_run() {
        assert_eq!(header_version("1.3.0", false), "1.3.0");
        assert_eq!(header_version("1.3.0", true), "1.3.0 (dev mode: settings unlocked)");
    }

    #[test]
    fn the_owned_addons_row_names_each_asked() {
        assert!(owned_addons_about(&[]).starts_with("The game has asked about no add-on yet."));
        let t = owned_addons_about(&[("9PN4LLBR8RCH".into(), true), ("9ABCDEFGHIJK".into(), false)]);
        assert!(t.starts_with("Asked: 9PN4LLBR8RCH granted, 9ABCDEFGHIJK not owned."), "{t}");
    }

    /// The menu open on a topic's page, with the prompts fixed to Xbox's (opening it asks no pad).
    fn open_menu() -> State {
        let mut s = state_with(&[("button_prompts", "xbox")]);
        s.menu.open = true;
        settle(&mut s);
        s
    }

    /// The close hold's grace over as of now: the next poll is past it.
    fn grace_over(s: &mut State) {
        s.menu.swallow.as_mut().expect("a close hold").until = Some(Instant::now());
    }

    #[test]
    fn close_waits_for_the_original_press_even_past_the_deadline() {
        // After VODKA 0.7.1's test of the same name.
        for (action, keys) in [(TOGGLE, &[0x79u8][..]), (BACK, &[0x1b][..])] {
            let mut s = open_menu();
            assert!(poll(&mut s, action, true, keys));
            assert!(!s.menu.open, "{action:#x} closes");
            assert!(poll(&mut s, action, true, keys));
            grace_over(&mut s);
            assert!(poll(&mut s, action, true, keys), "the closing press is held back however long");
            assert!(!poll(&mut s, 0, false, &[]));
            assert!(s.menu.swallow.is_none());
            // A new Escape is the title's.
            assert!(!poll(&mut s, BACK, true, &[0x1b]));
        }
    }

    #[test]
    fn a_neutral_poll_releases_immediately_but_drift_and_unrelated_holds_are_bounded() {
        let mut s = open_menu();
        assert!(poll(&mut s, TOGGLE, true, &[0x79]));
        assert!(!poll(&mut s, 0, false, &[]));
        assert!(!poll(&mut s, 0, true, b"W"));

        // A trigger or mild drift is only "anything"; a stick past half way is a direction too;
        // a key held for the game; Escape held with F10 (F10 closed the menu, not Escape).
        for (held, keys) in [(0, &[][..]), (UP, &[][..]), (0, &b"W"[..]), (BACK, &[0x1b][..])] {
            let mut s = open_menu();
            assert!(poll(&mut s, TOGGLE | held, true, &[0x79]));
            assert!(!s.menu.open);
            assert!(poll(&mut s, held, true, keys), "{held:#x}: held back within the grace");
            grace_over(&mut s);
            assert!(!poll(&mut s, held, true, keys), "{held:#x}: given back after it");
            assert!(s.menu.swallow.is_none());
            assert!(!poll(&mut s, held, true, keys));
        }
    }

    #[test]
    fn reopening_cancels_the_previous_hold_and_a_new_back_press_is_not_the_old_one() {
        let mut s = open_menu();
        assert!(poll(&mut s, TOGGLE, true, &[0x79]));
        assert!(poll(&mut s, 0, true, &[]), "drift within the grace");
        assert!(poll(&mut s, TOGGLE, true, &[0x79]));
        assert!(s.menu.open && s.menu.swallow.is_none());
        assert!(poll(&mut s, 0, false, &[]));
        assert!(poll(&mut s, BACK, true, &[0x1b]));
        assert!(!s.menu.open, "Back closes");
        assert!(poll(&mut s, 0, true, &[]));
        grace_over(&mut s);
        // Escape let go, then pressed again: the title's, not the closing press.
        assert!(!poll(&mut s, BACK, true, &[0x1b]));
    }

    #[test]
    fn a_close_hold_follows_only_the_closing_press_and_zero_grace_waits_as_before() {
        let t0 = Instant::now();
        let later = t0 + Duration::from_secs(10);
        // Only the closing press's actions held at the close are followed.
        let mut h = CloseHold::new(BACK | UP, BACK | TOGGLE, t0, Some(Duration::from_secs(2)));
        assert_eq!(h.sources, BACK);
        assert!(h.keeps(BACK | UP, true, later));
        assert!(h.keeps(UP, true, t0 + Duration::from_secs(1)), "within the grace");
        assert!(!h.keeps(UP, true, later), "Back let go, past the grace");
        assert!(!h.keeps(BACK, true, later), "a new Back press is not the closing one");
        // LARP_MENU_CLOSE_GRACE_MS=0: anything held keeps the title waiting, however long.
        let mut h = CloseHold::new(TOGGLE, TOGGLE, t0, None);
        assert!(h.keeps(0, true, t0 + Duration::from_secs(3600)));
        assert!(!h.keeps(0, false, t0 + Duration::from_secs(3600)));
    }
}

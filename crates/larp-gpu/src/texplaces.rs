//! The Atlas mid-layer's budget: which kept mip textures leave the card first
//! when larp's limit says bytes must go (`crate::mips` `Store::trim`), chosen
//! by where each texture is used instead of by age (the Atlas mid-layer
//! package's steps M1 and M2). `LARP_MIDLAYER_BUDGET` chooses the mode
//! ([`Mode`]); unset it is `atlas` (budget v2, on by default since 1.3 RC4).
//! `=0` (or `off`) turns it off, the order before RC4: with it and
//! `LARP_TEX_LINKS` off, nothing here runs but the switch's check, and the
//! store drops least recently kept first.
//!
//! **Places (M1).** A streamed texture is named by its mip file's path hash
//! and its index in that file (`crate::mips::Content`), the same pair for the
//! whole run and across runs (the Atlas mid-layer's bridge, 99.85 % matched to
//! the game's pools). At each hand-out ([`seen`]) the 25 m cell the player
//! stands in is added to the texture's places: where the title wanted it.
//! At most [`MOST_CELLS`] cells are kept per texture; one whose cells lie
//! [`GENERAL_M`] or more apart is **general** (peds, vehicles, weapons,
//! effects, UI: wanted anywhere) and has no place. The table is read from
//! `tex-places.tsv` beside the pipeline library at the first use and written
//! back once a minute when it grew ([`second`]): it learns over runs, as the
//! pipelines' `chunk-general.txt` does.
//!
//! **The order (M2, `LARP_MIDLAYER_BUDGET=1`).** When bytes must go, the kept
//! textures go in this order ([`Ranker::rank`]; the whole kept list sorted
//! about once a second, under the handles' lock: timed):
//!
//! 1. known, every place beyond the keep range ([`crate::place::keep_m`]: 300 m on foot,
//!    400 m in a vehicle, the pipelines' release range), farthest first;
//! 2. unknown (no place yet), least recently kept first (larp's old order);
//! 3. general, least recently kept first;
//! 4. known with a place within the keep range, farthest first.
//!
//! Distance is to the nearer of the player and the point the chunk loader
//! looks ahead to in a vehicle (`crate::place`): what lies behind
//! a car goes before what lies ahead. With no position (menu, loading) all
//! are unknown: the old order. The limit itself (how many bytes go) is
//! larp's, unchanged: this only chooses which.
//!
//! **Hybrid (`LARP_MIDLAYER_BUDGET=hybrid`).** The package's order above
//! re-read more than oldest first in its runs (297 against 83 per 1,000
//! drops): it dropped young textures with no place yet before old ones.
//! Hybrid keeps oldest first and only passes over, among the oldest
//! [`window`] (an eighth of the kept list, 1 to 64), textures whose places
//! are all near the player or the point ahead; all near, the oldest goes
//! ([`pick`]). At most 64 look-ups a drop, timed.
//!
//! **The measure.** A dropped texture whose name is asked for again (a
//! change for it finds nothing: read from storage again) is counted by the
//! class it was dropped in ([`asked_again`]), and the 30 s line gives the
//! total per 1,000 drops (`again_per_1000_drops`). Fewer re-reads for the
//! same bytes dropped is the gain. Every mode counts the same way, and
//! `LARP_MIDLAYER_BUDGET=age` (oldest first, places learned, drops counted)
//! is the baseline arm; `LARP_TEX_LINKS=1` alone counts too.
//!
//! Places are learned with any mode on (positions from the chunks' thread,
//! `crate::place`).
//!
//! **Atlas v2 (`LARP_MIDLAYER_BUDGET=atlas`).** The Atlas package's budget
//! v2 (its C36, C37, C40; [`v2`]): the map's places first
//! (`crate::texatlas`), fine-level learning in `tex-places-v2.tsv`, keep
//! range by mip level, young textures kept back, the general families' mip
//! files, tier-then-age order, and the order made off the handles' lock on
//! the place thread.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const FILE: &str = "tex-places.tsv";
const CELL: f32 = 25.0;
/// Cells kept per texture.
const MOST_CELLS: usize = 16;
/// A texture whose cells span this many metres (their box's diagonal) is general.
const GENERAL_M: f32 = 1000.0;
/// Dropped names remembered for [`asked_again`].
const MOST_DROPPED: usize = 200_000;

/// `LARP_MIDLAYER_BUDGET`: which kept texture leaves next. Every mode but
/// [`Mode::Off`] learns the places and counts the drops and re-reads the
/// same way, so the arms of an A/B differ only in the pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// `0` (or `off`): oldest first, nothing learned or counted (the default before 1.3 RC4).
    Off,
    /// `age`: oldest first, as off, with the places learned and the drops counted (the A/B's baseline).
    Age,
    /// `1` (or `place`): the package's order over the whole kept list ([`order`]).
    Place,
    /// `hybrid`: oldest first, but within the oldest [`window`] one whose
    /// places are all near (or near the point ahead) is passed over ([`pick`]).
    Hybrid,
    /// `atlas` (or `v2`; also unset or any other value: the default since 1.3 RC4):
    /// the Atlas package's budget v2 ([`v2`]).
    Atlas,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Off | Mode::Age => "by age",
            Mode::Place => "by place",
            Mode::Hybrid => "hybrid",
            Mode::Atlas => "atlas v2",
        }
    }
}

/// The mode `LARP_MIDLAYER_BUDGET` asks for (read once).
pub(crate) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = parse_mode(std::env::var("LARP_MIDLAYER_BUDGET").ok().as_deref());
        if mode != Mode::Off {
            tracing::info!(
                mode = mode.name(),
                "mid-layer budget (LARP_MIDLAYER_BUDGET, atlas on by default (=0 turns it off, =age the old order counted)): kept textures' drops and re-reads counted, places learned in {}",
                file_for(mode)
            );
        }
        mode
    })
}

/// [`mode`] from the switch's value: `atlas` unless another mode is named.
fn parse_mode(value: Option<&str>) -> Mode {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off") => Mode::Off,
        Some("1" | "place") => Mode::Place,
        Some("hybrid") => Mode::Hybrid,
        Some("age") => Mode::Age,
        _ => Mode::Atlas,
    }
}

/// Whether `LARP_MIDLAYER_BUDGET` is set to a mode ([`mode`]).
pub(crate) fn on() -> bool {
    mode() != Mode::Off
}

/// The table of learned places `mode` reads and writes.
fn file_for(mode: Mode) -> &'static str {
    if mode == Mode::Atlas { v2::FILE } else { FILE }
}

mod v2;
pub(crate) use v2::{take_order, tick, want_order};

/// The oldest kept textures [`Mode::Hybrid`] looks among: an eighth of
/// `kept`, at least one and at most [`HYBRID_WINDOW`] (its work per drop is
/// bounded).
pub(crate) fn window(kept: usize) -> usize {
    (kept / 8).clamp(1, HYBRID_WINDOW).min(kept)
}
const HYBRID_WINDOW: usize = 64;


#[derive(Clone, Default)]
pub(crate) struct Place {
    pub(crate) cells: Vec<(i32, i32)>,
    pub(crate) general: bool,
}

#[derive(Default)]
struct Places {
    map: HashMap<(u32, u32), Place>,
    /// [`Mode::Atlas`]: the general families' mip files ([`v2::POOLS_FILE`]).
    pools: HashSet<u32>,
    /// Places added or changed since the last write.
    changed: u64,
}

static PLACES: Mutex<Option<Places>> = Mutex::new(None);

fn with_places<R>(f: impl FnOnce(&mut Places) -> R) -> R {
    let mut g = PLACES.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(read))
}

fn read() -> Places {
    let mut map = HashMap::new();
    if let Some(dir) = crate::pipeline::cache_dir()
        && let Ok(text) = std::fs::read_to_string(dir.join(file_for(mode())))
    {
        for line in text.lines() {
            if let Some((key, place)) = parse(line) {
                map.insert(key, place);
            }
        }
    }
    let general = map.values().filter(|p| p.general).count();
    let pools = if mode() == Mode::Atlas { v2::read_pools() } else { HashSet::new() };
    tracing::info!(textures = map.len(), general, general_files = pools.len(), "mid-layer budget: texture places read");
    Places { map, pools, changed: 0 }
}

/// `path_hash<TAB>index<TAB>G` or `path_hash<TAB>index<TAB>x,y;x,y...` (cells).
pub(crate) fn parse(line: &str) -> Option<((u32, u32), Place)> {
    let mut f = line.split('\t');
    let path = u32::from_str_radix(f.next()?, 16).ok()?;
    let index = f.next()?.parse().ok()?;
    let rest = f.next()?;
    let place = if rest == "G" {
        Place { cells: Vec::new(), general: true }
    } else {
        let cells: Vec<(i32, i32)> = rest
            .split(';')
            .filter_map(|c| {
                let (x, y) = c.split_once(',')?;
                Some((x.parse().ok()?, y.parse().ok()?))
            })
            .take(MOST_CELLS)
            .collect();
        if cells.is_empty() {
            return None;
        }
        Place { cells, general: false }
    };
    Some(((path, index), place))
}

fn format(key: (u32, u32), p: &Place) -> String {
    if p.general {
        return format!("{:08x}\t{}\tG\n", key.0, key.1);
    }
    let cells: Vec<String> = p.cells.iter().map(|c| format!("{},{}", c.0, c.1)).collect();
    format!("{:08x}\t{}\t{}\n", key.0, key.1, cells.join(";"))
}

fn spread(cells: &[(i32, i32)]) -> f32 {
    let (mut x0, mut x1, mut y0, mut y1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    for c in cells {
        x0 = x0.min(c.0);
        x1 = x1.max(c.0);
        y0 = y0.min(c.1);
        y1 = y1.max(c.1);
    }
    (((x1 - x0) as f32 * CELL).powi(2) + ((y1 - y0) as f32 * CELL).powi(2)).sqrt()
}

/// Adds `cell` to `place`; whether it changed.
#[cfg(test)]
fn add_cell(place: &mut Place, cell: (i32, i32)) -> bool {
    add_cell_as(place, cell, false)
}

/// [`add_cell`]; `v2` ([`Mode::Atlas`]): general at [`v2::GENERAL_M`], or
/// when [`MOST_CELLS`] are full.
fn add_cell_as(place: &mut Place, cell: (i32, i32), v2: bool) -> bool {
    if place.general || place.cells.contains(&cell) {
        return false;
    }
    if place.cells.len() >= MOST_CELLS {
        if v2 {
            place.general = true;
            place.cells = Vec::new();
            return true;
        }
        return false;
    }
    place.cells.push(cell);
    if spread(&place.cells) >= if v2 { v2::GENERAL_M } else { GENERAL_M } {
        place.general = true;
        place.cells = Vec::new();
    }
    true
}

static LEARNED: AtomicU64 = AtomicU64::new(0);

/// A mip handle was handed out for `content` at first level `first`
/// (`crate::mips::hand_out`): the player's cell is one of its places
/// ([`Mode::Atlas`]: only at a fine level).
pub(crate) fn seen(content: Option<crate::mips::Content>, first: u32) {
    if !on() {
        return;
    }
    let Some(c) = content else { return };
    let v2 = mode() == Mode::Atlas;
    if v2 && first > v2::FINE_FIRST {
        COARSE_SKIPPED.fetch_add(1, Relaxed);
        return;
    }
    let Some((p, _)) = crate::place::player() else { return };
    let cell = crate::place::cell_xy(p);
    with_places(|ps| {
        if v2 && ps.pools.contains(&c.path) {
            return;
        }
        let place = ps.map.entry((c.path, c.index)).or_default();
        if add_cell_as(place, cell, v2) {
            ps.changed += 1;
            LEARNED.fetch_add(1, Relaxed);
        }
    });
}

/// [`Mode::Atlas`]: the handle of `content` grew to first level `first`
/// (`crate::mips::set_levels`): the object came near, learned as a hand-out.
pub(crate) fn grown(content: Option<crate::mips::Content>, first: u32) {
    if mode() == Mode::Atlas {
        seen(content, first);
    }
}

/// [`Mode::Atlas`]: hand-outs at a coarse level, not learned.
static COARSE_SKIPPED: AtomicU64 = AtomicU64::new(0);

/// The drop classes, in the order they go ([module docs](self)); [`AGE`]
/// with the order off.
const FAR: u8 = 0;
const UNKNOWN: u8 = 1;
const GENERAL: u8 = 2;
const NEAR: u8 = 3;
pub(crate) const AGE: u8 = 4;
const CLASSES: usize = 5;
const CLASS_NAMES: [&str; CLASSES] = ["far", "unknown", "general", "near", "by_age"];

/// Where the player is now, for [`Ranker::rank`]: the position, the point
/// ahead, the keep range. None: no position.
struct Ranker {
    at: Option<([f32; 2], Option<[f32; 2]>, f32)>,
}

impl Ranker {
    fn now() -> Ranker {
        let at = crate::place::now().map(|n| ([n.pos[0], n.pos[1]], n.ahead(), crate::place::keep_m(n.car)));
        Ranker { at }
    }

    /// `content`'s class and its sort key within the class (lower goes
    /// first): far and near by distance, farthest first; the others by
    /// `since` (least recently kept first).
    fn rank(&self, places: &Places, content: (u32, u32), since: u64) -> (u8, f32) {
        let age = since as f32;
        let Some((p, q, keep)) = self.at else { return (UNKNOWN, age) };
        let Some(place) = places.map.get(&content) else { return (UNKNOWN, age) };
        if place.general {
            return (GENERAL, age);
        }
        let mut d = f32::INFINITY;
        for c in &place.cells {
            let dp = crate::place::to_cell(*c, p);
            let dq = q.map_or(f32::INFINITY, |q| crate::place::to_cell(*c, q));
            d = d.min(dp).min(dq);
        }
        let class = if d > keep + CELL * 0.71 { FAR } else { NEAR };
        (class, -d)
    }
}

/// The kept textures `kept` ((content, since), any order) in the order they
/// go ([module docs](self)), as indexes into `kept`, the first to go last
/// (to pop), each with its class and its distance (m; NaN unless far or near).
pub(crate) fn order(kept: &[((u32, u32), u64)]) -> Vec<(usize, u8, f32)> {
    let began = Instant::now();
    let out = order_of(kept);
    // Made under the handles' lock: its cost is said ([`second`]).
    let us = u64::try_from(began.elapsed().as_micros()).unwrap_or(u64::MAX);
    ORDERS.fetch_add(1, Relaxed);
    ORDER_US.fetch_add(us, Relaxed);
    ORDER_US_MAX.fetch_max(us, Relaxed);
    ORDER_LEN_MAX.fetch_max(kept.len() as u64, Relaxed);
    out
}

/// Orders made, their time (µs, sum and most) and the most kept textures ordered at once.
static ORDERS: AtomicU64 = AtomicU64::new(0);
static ORDER_US: AtomicU64 = AtomicU64::new(0);
static ORDER_US_MAX: AtomicU64 = AtomicU64::new(0);
static ORDER_LEN_MAX: AtomicU64 = AtomicU64::new(0);

fn order_of(kept: &[((u32, u32), u64)]) -> Vec<(usize, u8, f32)> {
    let ranker = Ranker::now();
    let mut ranked: Vec<(u8, f32, usize)> = {
        let g = PLACES.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_ref() {
            Some(places) => kept
                .iter()
                .enumerate()
                .map(|(i, &(content, since))| {
                    let (class, key) = ranker.rank(places, content, since);
                    (class, key, i)
                })
                .collect(),
            None => kept.iter().enumerate().map(|(i, &(_, since))| (UNKNOWN, since as f32, i)).collect(),
        }
    };
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
    ranked
        .into_iter()
        .map(|(class, key, i)| (i, class, if class == FAR || class == NEAR { -key } else { f32::NAN }))
        .collect()
}

/// [`Mode::Hybrid`]: of `oldest` ((content, since), the oldest kept
/// textures, oldest first, at most [`window`] of them), the one to drop: the
/// oldest whose places are not near the player nor the point ahead, else
/// (all near) the oldest. Its index in `oldest`, its class and distance (m;
/// NaN unless far or near). None: nothing kept. Work bounded by the window,
/// timed ([`second`]).
pub(crate) fn pick(oldest: &[((u32, u32), u64)]) -> Option<(usize, u8, f32)> {
    let began = Instant::now();
    let ranker = Ranker::now();
    let picked = {
        let g = PLACES.lock().unwrap_or_else(|e| e.into_inner());
        pick_of(&ranker, g.as_ref(), oldest)
    };
    let us = u64::try_from(began.elapsed().as_micros()).unwrap_or(u64::MAX);
    PICKS.fetch_add(1, Relaxed);
    PICK_US.fetch_add(us, Relaxed);
    PICK_US_MAX.fetch_max(us, Relaxed);
    if picked.is_some_and(|(_, class, _)| class == NEAR) {
        PICKS_ALL_NEAR.fetch_add(1, Relaxed);
    }
    if picked.is_some_and(|(i, _, _)| i > 0) {
        PICKS_PASSED_OVER.fetch_add(1, Relaxed);
    }
    picked
}

/// Hybrid picks, their time (µs, sum and most), those whose window was all
/// near (the oldest went), and those that passed the oldest over.
static PICKS: AtomicU64 = AtomicU64::new(0);
static PICK_US: AtomicU64 = AtomicU64::new(0);
static PICK_US_MAX: AtomicU64 = AtomicU64::new(0);
static PICKS_ALL_NEAR: AtomicU64 = AtomicU64::new(0);
static PICKS_PASSED_OVER: AtomicU64 = AtomicU64::new(0);

fn pick_of(ranker: &Ranker, places: Option<&Places>, oldest: &[((u32, u32), u64)]) -> Option<(usize, u8, f32)> {
    let ranked = |&(content, since): &((u32, u32), u64)| {
        let (class, key) = places.map_or((UNKNOWN, since as f32), |p| ranker.rank(p, content, since));
        (class, if class == FAR || class == NEAR { -key } else { f32::NAN })
    };
    if let Some((i, (class, d))) = oldest.iter().map(ranked).enumerate().find(|(_, (class, _))| *class != NEAR) {
        return Some((i, class, d));
    }
    let (class, d) = ranked(oldest.first()?);
    Some((0, class, d))
}

/// Names dropped, by (path, index, first level): the class each went in.
static DROPPED: Mutex<Option<HashMap<(u32, u32, u32), u8>>> = Mutex::new(None);
static DROPS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static DROP_BYTES: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static AGAIN: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

/// A kept texture of `name` (path, index, first level) left the card in
/// `class`, its nearest place `d` m away (NaN: none).
pub(crate) fn dropped(name: (u32, u32, u32), class: u8, bytes: u64, d: f32) {
    // Neither switch: nothing counted, nothing remembered (the old path).
    if !log_on() {
        return;
    }
    let i = usize::from(class).min(CLASSES - 1);
    DROPS[i].fetch_add(1, Relaxed);
    DROP_BYTES[i].fetch_add(bytes, Relaxed);
    log_row("drop", name, class, bytes, d);
    let mut g = DROPPED.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() >= MOST_DROPPED {
        m.clear();
    }
    m.insert(name, class);
}

/// A change asked for `name` and found nothing in the store: counted if it
/// was dropped before.
pub(crate) fn asked_again(name: (u32, u32, u32)) {
    if !log_on() {
        return;
    }
    let mut g = DROPPED.lock().unwrap_or_else(|e| e.into_inner());
    let Some(class) = g.as_mut().and_then(|m| m.remove(&name)) else { return };
    drop(g);
    AGAIN[usize::from(class).min(CLASSES - 1)].fetch_add(1, Relaxed);
    log_row("again", name, class, 0, f32::NAN);
}

/// `tex-drops.tsv` beside the pipeline library, for checking the order
/// offline (the mid-layer package's `tools/midlayer_budget.py`): one row per drop
/// and per name asked for again after its drop, with the player's position.
/// Written with the order on or with `LARP_TEX_LINKS=1` (the old order's
/// rows, for A/B); the file is started anew each run.
const LOG_FILE: &str = "tex-drops.tsv";
static LOG_ROWS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LOG_T0: OnceLock<Instant> = OnceLock::new();

fn log_on() -> bool {
    on() || crate::texlinks::on()
}

fn log_row(event: &str, name: (u32, u32, u32), class: u8, bytes: u64, d: f32) {
    if !log_on() {
        return;
    }
    let t = LOG_T0.get_or_init(Instant::now).elapsed().as_secs_f64();
    let (x, y, car) = match crate::pipeline::player_position() {
        Some((p, car)) => (format!("{:.0}", p[0]), format!("{:.0}", p[1]), u8::from(car).to_string()),
        None => (String::new(), String::new(), String::new()),
    };
    let d = if d.is_finite() { format!("{d:.0}") } else { String::new() };
    let row = format!(
        "{t:.2}\t{x}\t{y}\t{car}\t{event}\t{:08x}\t{}\t{}\t{}\t{d}\t{bytes}\n",
        name.0,
        name.1,
        name.2,
        CLASS_NAMES[usize::from(class).min(CLASSES - 1)]
    );
    LOG_ROWS.lock().unwrap_or_else(|e| e.into_inner()).push(row);
}

fn write_log() {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !log_on() {
        return;
    }
    let Some(dir) = crate::pipeline::cache_dir() else { return };
    let path = dir.join(LOG_FILE);
    if !STARTED.swap(true, Relaxed) {
        let _ = std::fs::write(&path, "t_s\tx\ty\tin_vehicle\tevent\tpath_hash\tindex\tfirst\tclass\tdistance_m\tbytes\n");
    }
    let rows = std::mem::take(&mut *LOG_ROWS.lock().unwrap_or_else(|e| e.into_inner()));
    if rows.is_empty() {
        return;
    }
    use std::io::Write;
    if std::fs::OpenOptions::new().append(true).open(&path).and_then(|mut f| f.write_all(rows.concat().as_bytes())).is_err() {
        tracing::warn!("mid-layer budget: {LOG_FILE} rows not written");
    }
}

/// Once a second (the frame line's): the line every 30 s, the table written
/// once a minute when it grew.
pub(crate) fn second() {
    static LAST_LINE: Mutex<Option<Instant>> = Mutex::new(None);
    static LAST_SAVE: Mutex<Option<Instant>> = Mutex::new(None);
    if !log_on() {
        return;
    }
    let due = |m: &Mutex<Option<Instant>>, every: Duration| {
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        let t = g.get_or_insert_with(Instant::now);
        if t.elapsed() >= every {
            *t = Instant::now();
            true
        } else {
            false
        }
    };
    write_log();
    let drops: u64 = DROPS.iter().map(|a| a.load(Relaxed)).sum();
    if (on() || drops > 0) && due(&LAST_LINE, Duration::from_secs(30)) {
        let by = |a: &[AtomicU64; CLASSES], mb: bool| {
            (0..CLASSES)
                .filter(|&i| DROPS[i].load(Relaxed) > 0)
                .map(|i| {
                    let v = a[i].load(Relaxed);
                    if mb { format!("{} {:.0} MB", CLASS_NAMES[i], v as f64 / 1048576.0) } else { format!("{} {v}", CLASS_NAMES[i]) }
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (known, general) = if on() {
            with_places(|ps| (ps.map.len(), ps.map.values().filter(|p| p.general).count()))
        } else {
            (0, 0)
        };
        // The A/B's measure, the same in every mode: names asked for again
        // after their drop, per 1,000 drops, over every class.
        let again: u64 = AGAIN.iter().map(|a| a.load(Relaxed)).sum();
        let dropped_mb = DROP_BYTES.iter().map(|a| a.load(Relaxed)).sum::<u64>() as f64 / 1048576.0;
        let picks = PICKS.load(Relaxed);
        tracing::info!(
            order = mode().name(),
            drops,
            dropped_mb = format_args!("{dropped_mb:.0}"),
            asked_again = again,
            again_per_1000_drops = format_args!("{:.1}", again as f64 * 1000.0 / drops.max(1) as f64),
            places_known = known,
            general,
            cells_learned_this_run = LEARNED.load(Relaxed),
            orders = ORDERS.load(Relaxed),
            order_ms_mean = format_args!("{:.2}", ORDER_US.load(Relaxed) as f64 / 1e3 / ORDERS.load(Relaxed).max(1) as f64),
            order_ms_most = format_args!("{:.2}", ORDER_US_MAX.load(Relaxed) as f64 / 1e3),
            order_kept_most = ORDER_LEN_MAX.load(Relaxed),
            picks,
            pick_ms_mean = format_args!("{:.3}", PICK_US.load(Relaxed) as f64 / 1e3 / picks.max(1) as f64),
            pick_ms_most = format_args!("{:.2}", PICK_US_MAX.load(Relaxed) as f64 / 1e3),
            picks_passed_oldest_over = PICKS_PASSED_OVER.load(Relaxed),
            picks_all_near = PICKS_ALL_NEAR.load(Relaxed),
            atlas_known = crate::texatlas::known(),
            coarse_not_learned = COARSE_SKIPPED.load(Relaxed),
            copy_ms_mean = format_args!("{:.2}", v2::SNAP_US.load(Relaxed) as f64 / 1e3 / ORDERS.load(Relaxed).max(1) as f64),
            copy_ms_most = format_args!("{:.2}", v2::SNAP_US_MAX.load(Relaxed) as f64 / 1e3),
            "mid-layer budget: kept textures dropped [{}] ({}); asked again after their drop [{}]",
            by(&DROPS, false),
            by(&DROP_BYTES, true),
            by(&AGAIN, false),
        );
    }
    if on() && due(&LAST_SAVE, Duration::from_secs(60)) {
        save();
    }
}

/// Writes the table if it changed, on a thread of its own.
fn save() {
    let Some(dir) = crate::pipeline::cache_dir() else { return };
    let text = {
        let mut g = PLACES.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ps) = g.as_mut() else { return };
        if ps.changed == 0 {
            return;
        }
        ps.changed = 0;
        let mut text = String::with_capacity(ps.map.len() * 32);
        for (k, p) in &ps.map {
            if p.general || !p.cells.is_empty() {
                text.push_str(&format(*k, p));
            }
        }
        text
    };
    let file = file_for(mode());
    let path = dir.join(file);
    let _ = std::thread::Builder::new().name("larp tex places".into()).spawn(move || {
        let tmp = path.with_extension("tsv.tmp");
        if std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path)).is_err() {
            tracing::warn!("mid-layer budget: {file} not written");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_is_atlas_unless_another_mode_is_named() {
        assert_eq!(parse_mode(None), Mode::Atlas);
        assert_eq!(parse_mode(Some("atlas")), Mode::Atlas);
        assert_eq!(parse_mode(Some("v2")), Mode::Atlas);
        assert_eq!(parse_mode(Some("0")), Mode::Off);
        assert_eq!(parse_mode(Some(" Off ")), Mode::Off);
        assert_eq!(parse_mode(Some("age")), Mode::Age);
        assert_eq!(parse_mode(Some("1")), Mode::Place);
        assert_eq!(parse_mode(Some("hybrid")), Mode::Hybrid);
    }

    #[test]
    fn a_place_reads_back() {
        let p = Place { cells: vec![(-100, -240), (-101, -240)], general: false };
        let line = format((0xab12, 7), &p);
        let (k, q) = parse(line.trim_end()).unwrap();
        assert_eq!(k, (0xab12, 7));
        assert_eq!(q.cells, p.cells);
        let (_, g) = parse("0000ab12\t7\tG").unwrap();
        assert!(g.general);
    }

    #[test]
    fn far_apart_cells_make_it_general() {
        let mut p = Place::default();
        assert!(add_cell(&mut p, (0, 0)));
        assert!(!add_cell(&mut p, (0, 0)));
        assert!(add_cell(&mut p, (10, 10)));
        assert!(!p.general);
        assert!(add_cell(&mut p, (40, 0)));
        assert!(p.general);
    }

    #[test]
    fn far_ones_go_first_near_ones_last() {
        let mut places = Places::default();
        places.map.insert((1, 0), Place { cells: vec![(40, 0)], general: false }); // 1 km away
        places.map.insert((1, 1), Place { cells: vec![(1, 0)], general: false }); // 37 m away
        places.map.insert((1, 2), Place { cells: Vec::new(), general: true });
        let r = Ranker { at: Some(([0.0, 0.0], None, 300.0)) };
        assert_eq!(r.rank(&places, (1, 0), 5).0, FAR);
        assert_eq!(r.rank(&places, (1, 1), 5).0, NEAR);
        assert_eq!(r.rank(&places, (1, 2), 5).0, GENERAL);
        assert_eq!(r.rank(&places, (9, 9), 5).0, UNKNOWN);
        // Ahead of a car: its place near the point ahead is near.
        let r = Ranker { at: Some(([0.0, 0.0], Some([900.0, 0.0]), 400.0)) };
        assert_eq!(r.rank(&places, (1, 0), 5).0, NEAR);
    }

    /// Places for the hybrid tests: (1, 0) 1 km away, (1, 1) 40 m away,
    /// (1, 2) general, (1, 3) 64 m away.
    fn hybrid_places() -> Places {
        let mut places = Places::default();
        places.map.insert((1, 0), Place { cells: vec![(40, 0)], general: false });
        places.map.insert((1, 1), Place { cells: vec![(1, 0)], general: false });
        places.map.insert((1, 2), Place { cells: Vec::new(), general: true });
        places.map.insert((1, 3), Place { cells: vec![(2, 0)], general: false });
        places
    }

    #[test]
    fn hybrid_passes_over_near_ones_among_the_oldest() {
        let places = hybrid_places();
        let r = Ranker { at: Some(([0.0, 0.0], None, 300.0)) };
        // Oldest first: two near ones, then the far one, which goes.
        let oldest = [((1, 1), 1), ((1, 3), 2), ((1, 0), 3), ((1, 2), 4)];
        let (i, class, d) = pick_of(&r, Some(&places), &oldest).unwrap();
        assert_eq!((i, class), (2, FAR));
        assert!(d > 900.0);
        // An unknown or general one is not near: the oldest of those goes.
        let oldest = [((1, 1), 1), ((9, 9), 2), ((1, 0), 3)];
        assert_eq!(pick_of(&r, Some(&places), &oldest).unwrap().0, 1);
        let oldest = [((1, 1), 1), ((1, 2), 2)];
        assert_eq!(pick_of(&r, Some(&places), &oldest).unwrap().1, GENERAL);
        // Near the point ahead of a car counts as near: (1, 0) survives.
        let r = Ranker { at: Some(([0.0, 0.0], Some([1000.0, 0.0]), 400.0)) };
        let oldest = [((1, 0), 1), ((9, 9), 2)];
        assert_eq!(pick_of(&r, Some(&places), &oldest).unwrap().0, 1);
    }

    #[test]
    fn hybrid_drops_the_oldest_when_all_are_near_or_nothing_is_known() {
        let places = hybrid_places();
        let r = Ranker { at: Some(([0.0, 0.0], None, 300.0)) };
        let oldest = [((1, 1), 1), ((1, 3), 2)];
        assert_eq!(pick_of(&r, Some(&places), &oldest).map(|p| (p.0, p.1)), Some((0, NEAR)));
        // No position, or no table: the oldest (the old order).
        let nowhere = Ranker { at: None };
        assert_eq!(pick_of(&nowhere, Some(&places), &oldest).map(|p| p.0), Some(0));
        assert_eq!(pick_of(&r, None, &oldest).map(|p| p.0), Some(0));
        assert!(pick_of(&r, Some(&places), &[]).is_none());
    }

    #[test]
    fn hybrid_window_is_an_eighth_of_the_kept_within_1_to_64() {
        assert_eq!(window(0), 0);
        assert_eq!(window(3), 1);
        assert_eq!(window(100), 12);
        assert_eq!(window(512), 64);
        assert_eq!(window(200_000), 64);
    }
}

//! `LARP_CHUNKS` (on by default since 1.3, `=0` off): pipelines made ahead of their first
//! draw by where the player stands, as a block game loads the chunks around
//! its player.
//!
//! A pipeline's first draw makes it ([`super::make`]): from its blob, a few
//! to tens of milliseconds, on the title's thread that waits for it. A room
//! entered for the first time in a run asks for dozens at once and the
//! frame stalls. So each first ask in play is written down with the cell
//! the player stood in (25 m x 25 m, 8 m high: rooms above and below are
//! cells of their own), in `chunk-pipelines.txt` beside the pipeline
//! blobs, a list that grows with play. While the player moves, the
//! pipelines of the cells around are made by the workers before a draw asks,
//! and kept:
//!
//! - near ring (made at once, two workers at most): 50 m on foot, 100 m in
//!   a vehicle;
//! - far ring (lazily, one worker, only while nothing else is asked for):
//!   to 100 m on foot, 150 m in a vehicle.
//!
//! The player's position is read from the title's globals
//! (`larp_game::hooks::PlayerPosition`) on a thread of this module, every
//! read through `ReadProcessMemory`, so a stale pointer reads as nothing.
//! The ped keeps it packed: x and y within a 32 m sector, then the sector's
//! x and y as two signed 16-bit numbers (found with `LARP_CHUNKS_PROBE`).
//! General pipelines (`chunk-general.txt`, grows with play) are the ones not
//! tied to a place: asked for in a run's first [`ENTRY_SECS`] in the world,
//! seen in places [`SPREAD_M`] or more apart, used in half the frames since
//! their first ask, or asked for late after a release. They are made at the
//! menu, wherever the run starts, and never released.
//!
//! Every place a pipeline is used is learned, not only its first: one used
//! again after [`AGAIN_FRAMES`] idle frames is written down in the cell the
//! player stands in then (`make::ready` → [`note_again`]).
//!
//! Released (`LARP_CHUNKS_RELEASE`, on with the chunks; `=0` keeps all): a
//! graphics pipeline that is not general, idle [`IDLE_FRAMES`] or more, and
//! whose cells are all [`RELEASE_FOOT_M`] (on foot) or [`RELEASE_CAR_M`] (in
//! a vehicle) or more away gives its host pipeline back
//! (`make::release_idle`); it is made ahead again from its blob when the
//! player comes back. Never released: compute pipelines, ones not in the
//! library. Idle alone is not "away": indoors, the outdoor pipelines idle
//! while the player is still there (test B2: released, asked again on
//! leaving the house, a 4 s freeze). [`budget`] caps how many are held made
//! ahead at once.
//!
//! Research lists beside the library (tab-separated, one run each):
//!
//! - `chunk-asks.tsv`: each first ask in play, where the player stood, what
//!   it was (ready, late, not ahead, made otherwise; back after a release),
//!   how far the nearest cell the library knew it in was, and how far and
//!   how long before the ask it was handed to the workers;
//! - `chunk-slow.tsv`: makings of 100 ms or more;
//! - `chunk-timeline.tsv` (`LARP_CHUNKS_ACTIVE=1`): every 10 s, the position,
//!   pipelines held, used, used in nearly every frame, released, the
//!   process's memory;
//! - `chunk-usage.tsv` (`LARP_CHUNKS_ACTIVE=1`): every asked pipeline, its
//!   names and in how many frames it was used.
//!
//! From the pipeline chunks package (larp v2.1.3 based, 2026-12-07), given by
//! the owner; ported by meaning to larp-dilih. The maker's side is
//! `make/chunked.rs`. Here, with the chunks on, the graphics pipelines of the
//! used list (`LARP_WARM=used`, the default) are no longer all made at the
//! menu and kept: the chunks make them by place (the package's
//! `LARP_KEEP_USED` off under the chunks). The offsets come from Menyoo
//! DX12's `rvas.json` for this exe; the packed position was checked against
//! the gtadb.org community map.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A cell of the world: x, y (25 m), z (8 m).
type Cell = (i32, i32, i32);

const CELL_XY: f32 = 25.0;
const CELL_Z: f32 = 8.0;
const FILE: &str = "chunk-pipelines.txt";

/// The Atlas, a second source beside the library (`LARP_CHUNKS_ATLAS`).
mod atlas;
/// `LARP_PIPELINES_RELEASE`: idle host pipelines given back under memory pressure.
pub(super) mod pressure;
/// `LARP_PIPELINES_CAP` (off): host pipelines held for draws bounded by count, least recently used released.
mod cap;

/// Whether the running exe is the one the built-in Atlas tables fit (`crate::texatlas`).
pub(super) fn atlas_title_fits() -> bool {
    atlas::title_fits()
}

/// The two texts of a blob packed as the Atlas tables are (`crate::texatlas`).
pub(super) fn atlas_unpack(blob: &[u8]) -> Option<(String, String)> {
    atlas::unpack(blob)
}

use super::make::Ahead;

/// Whether the chunks are on: `LARP_CHUNKS` (not `0`), and started for an exe whose
/// player position is known ([`install`]).
pub(crate) fn on() -> bool {
    wanted() && INSTALLED.load(Relaxed)
}

fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_CHUNKS").map_or(true, |v| v.trim() != "0"))
}

/// [`install`] found a player position for this exe.
static INSTALLED: AtomicBool = AtomicBool::new(false);
/// The maker keeps the usage counters (`make::chunked::used`): chunks or lists on.
pub(super) static COUNTING: AtomicBool = AtomicBool::new(false);

/// Most pipelines held made ahead and not asked for yet (`LARP_CHUNKS_MAX`,
/// default 8000): a pass makes room by dropping those behind ([`make_room`]).
fn budget() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("LARP_CHUNKS_MAX")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(8000)
    })
}

/// `LARP_CHUNKS_ACTIVE=1`: the timeline and usage lists, and the counts of
/// first asks (with or without the chunks themselves).
pub(crate) fn active_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_CHUNKS_ACTIVE").is_ok_and(|v| v.trim() == "1"))
}

/// Release out of range ([`release`]): on with the chunks unless `LARP_CHUNKS_RELEASE=0`.
fn release_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on() && !std::env::var("LARP_CHUNKS_RELEASE").is_ok_and(|v| v.trim() == "0"))
}

/// Frames a pipeline must have gone unused before its release.
const IDLE_FRAMES: u64 = 600;
/// Released only when every cell it was seen in is this far, m.
const RELEASE_FOOT_M: f32 = 300.0;
const RELEASE_CAR_M: f32 = 400.0;
/// Asked for within this many seconds of entering the world: general.
const ENTRY_SECS: f64 = 30.0;
/// Seen in cells this far apart: general.
const SPREAD_M: f32 = 100.0;
/// Used again after this many idle frames: its place is written down again.
pub(super) const AGAIN_FRAMES: u64 = 300;
const GENERAL_FILE: &str = "chunk-general.txt";

/// General pipelines (see the module's notes), with the ones not on disk yet.
struct General {
    keys: HashSet<String>,
    fresh: Vec<(String, &'static str)>,
}
static GENERAL: Mutex<Option<General>> = Mutex::new(None);
/// General keys added this run, by why: entry, spread, share, late after release.
static GENERAL_NEW: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// When the player's position was first known in this run (world entry).
static ENTERED: OnceLock<Instant> = OnceLock::new();
/// Keys used again after being idle, for [`learn_again`].
static AGAIN: Mutex<Vec<String>> = Mutex::new(Vec::new());
static NOTED_AGAIN: AtomicU64 = AtomicU64::new(0);

/// The general set's file: its keys (`key why` a line).
fn parse_general(text: &str) -> HashSet<String> {
    text.lines()
        .filter_map(|line| line.split_ascii_whitespace().next())
        .map(str::to_owned)
        .collect()
}

fn with_general<R>(f: impl FnOnce(&mut General) -> R) -> R {
    let mut g = GENERAL.lock().unwrap_or_else(|e| e.into_inner());
    let g = g.get_or_insert_with(|| {
        let keys = super::blobs::dir()
            .and_then(|dir| std::fs::read_to_string(dir.join(GENERAL_FILE)).ok())
            .map_or_else(HashSet::new, |text| parse_general(&text));
        tracing::info!(keys = keys.len(), "pipeline chunks: general pipelines read");
        General {
            keys,
            fresh: Vec::new(),
        }
    });
    f(g)
}

/// Adds `key` to the general pipelines; `why` 0 entry, 1 spread, 2 share, 3 late after release.
fn general_add(key: &str, why: usize) {
    const WHY: [&str; 4] = ["entry", "spread", "share", "late_after_release"];
    let added = with_general(|g| {
        let added = g.keys.insert(key.to_owned());
        if added {
            g.fresh.push((key.to_owned(), WHY[why]));
        }
        added
    });
    if added {
        GENERAL_NEW[why].fetch_add(1, Relaxed);
    }
}

/// Why a first ask's key joins the general pipelines, if it does: 0 asked
/// within [`ENTRY_SECS`] of world entry, 1 its cells spread ([`spread`]).
fn general_why(recorded: bool, since_entry_s: Option<f64>, spread_now: bool) -> Option<usize> {
    if recorded && since_entry_s.is_some_and(|s| s < ENTRY_SECS) {
        Some(0)
    } else {
        spread_now.then_some(1)
    }
}

/// Used in half the frames or more since its first ask, [`IDLE_FRAMES`] on: general (`share`).
fn shared_often(frames_used: u64, since_first: u64) -> bool {
    since_first >= IDLE_FRAMES && frames_used * 2 >= since_first
}

/// Whether cells lie [`SPREAD_M`] or more apart (their bounding box's diagonal).
fn spread(cells: &[Cell]) -> bool {
    let (mut x0, mut x1, mut y0, mut y1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    for c in cells {
        x0 = x0.min(c.0);
        x1 = x1.max(c.0);
        y0 = y0.min(c.1);
        y1 = y1.max(c.1);
    }
    let dx = (x1 - x0) as f32 * CELL_XY;
    let dy = (y1 - y0) as f32 * CELL_XY;
    cells.len() > 1 && (dx * dx + dy * dy).sqrt() >= SPREAD_M
}

/// A pipeline was used again after [`AGAIN_FRAMES`] idle frames (`make::ready`).
pub(crate) fn note_again(key: &str) {
    if !on() || !STARTED.load(Relaxed) {
        return;
    }
    AGAIN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(key.to_owned());
}

/// Writes down the place of the pipelines used again (on the chunks' thread).
fn learn_again(p: [f32; 3]) {
    let keys = std::mem::take(&mut *AGAIN.lock().unwrap_or_else(|e| e.into_inner()));
    if keys.is_empty() {
        return;
    }
    let cell = cell_of(p);
    let spread_now: Vec<String> = with_library(|lib| {
        let mut spread_now = Vec::new();
        for key in keys {
            if lib.add(cell, &key) {
                lib.fresh.push((cell, key.clone()));
                NOTED_AGAIN.fetch_add(1, Relaxed);
                if spread(&lib.key_cells[&key]) {
                    spread_now.push(key);
                }
            }
        }
        spread_now
    })
    .unwrap_or_default();
    for key in spread_now {
        general_add(&key, 1);
    }
}

/// Hands the general pipelines to the workers (at the menu).
fn ahead_general() {
    let keys: Vec<String> = with_general(|g| g.keys.iter().cloned().collect());
    let (mut queued, mut made, mut full) = (0u32, 0u32, false);
    {
        let mut ahead = AHEAD.lock().unwrap_or_else(|e| e.into_inner());
        let ahead = ahead.get_or_insert_with(HashMap::new);
        let at = Instant::now();
        for key in keys {
            if ahead.contains_key(&key) {
                continue;
            }
            if ahead.len() >= budget() {
                full = true;
                break;
            }
            if super::make::ahead(&key, true) == Ahead::Queued {
                ahead.insert(key, ([0.0; 3], at));
                QUEUED_AHEAD.fetch_add(1, Relaxed);
                queued += 1;
            } else {
                made += 1;
            }
        }
    }
    tracing::info!(
        queued,
        made_already = made,
        budget_full = full,
        "pipeline chunks: general pipelines queued at the menu"
    );
}

/// The player's position now and whether in a vehicle.
static POS: Mutex<Option<([f32; 3], bool)>> = Mutex::new(None);
/// When the chunks' thread started (the lists' seconds).
static T0: OnceLock<Instant> = OnceLock::new();

fn secs() -> f64 {
    T0.get().map_or(0.0, |t| t.elapsed().as_secs_f64())
}

#[derive(Default)]
struct Library {
    cells: HashMap<Cell, HashSet<String>>,
    /// The cells each key is in.
    key_cells: HashMap<String, Vec<Cell>>,
    /// Pairs not on disk yet.
    fresh: Vec<(Cell, String)>,
    keys: usize,
}

impl Library {
    /// Adds the pair; whether it is new.
    fn add(&mut self, cell: Cell, key: &str) -> bool {
        if !self.cells.entry(cell).or_default().insert(key.to_owned()) {
            return false;
        }
        self.keys += 1;
        self.key_cells.entry(key.to_owned()).or_default().push(cell);
        true
    }

    /// The library file's pairs (`cx cy cz key` a line; others passed over).
    fn parse(text: &str) -> Library {
        let mut lib = Library::default();
        for line in text.lines() {
            let mut it = line.split_ascii_whitespace();
            let (Some(x), Some(y), Some(z), Some(key)) =
                (it.next(), it.next(), it.next(), it.next())
            else {
                continue;
            };
            let (Ok(x), Ok(y), Ok(z)) = (x.parse(), y.parse(), z.parse()) else {
                continue;
            };
            lib.add((x, y, z), key);
        }
        lib
    }
}

/// The lines appended to the library file for `pairs`.
fn library_lines(pairs: &[(Cell, String)]) -> String {
    pairs
        .iter()
        .map(|((x, y, z), key)| format!("{x} {y} {z} {key}\n"))
        .collect()
}

static LIBRARY: Mutex<Option<Library>> = Mutex::new(None);
/// Keys handed to the workers ahead of a draw (and held made), with where
/// the player stood and when.
static AHEAD: Mutex<Option<HashMap<String, ([f32; 3], Instant)>>> = Mutex::new(None);

/// Rows for the research lists, written by the chunks' thread ([`flush`]).
static ASKS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SLOW: Mutex<Vec<String>> = Mutex::new(Vec::new());

static RELEASED: AtomicU64 = AtomicU64::new(0);
static BACK_READY: AtomicU64 = AtomicU64::new(0);
static BACK_LATE: AtomicU64 = AtomicU64::new(0);

static QUEUED_AHEAD: AtomicU64 = AtomicU64::new(0);
static MADE_AHEAD: AtomicU64 = AtomicU64::new(0);
/// Handed over, never asked for, and dropped to make room for a pass's
/// nearer keys ([`make_room`]).
static EVICTED_AHEAD: AtomicU64 = AtomicU64::new(0);
/// Keys a pass passed over for want of a blob on disk (`make::Ahead::NoBlob`).
static NO_BLOB: AtomicU64 = AtomicU64::new(0);
/// Handed over, never asked for, and dropped out of range ([`release`]).
static DROPPED_AHEAD: AtomicU64 = AtomicU64::new(0);
static HITS: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
/// First uses made before they were asked for, not ahead by place (compute
/// pipelines and quad variants the menu keeps; with the chunks off, the used
/// list's): not written down, nothing to make ahead.
static MADE_OTHERWISE: AtomicU64 = AtomicU64::new(0);
static NOTED: AtomicU64 = AtomicU64::new(0);
static NO_POSITION: AtomicU64 = AtomicU64::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);

fn with_library<R>(f: impl FnOnce(&mut Library) -> R) -> Option<R> {
    // Library-less (`LARP_CHUNKS_ATLAS=only`): the learned library is not
    // read, learned nor written (the general set still is).
    if atlas::only() {
        return None;
    }
    let mut lib = LIBRARY.lock().unwrap_or_else(|e| e.into_inner());
    if lib.is_none() {
        let dir = super::blobs::dir()?;
        let read = std::fs::read_to_string(dir.join(FILE))
            .map_or_else(|_| Library::default(), |t| Library::parse(&t));
        tracing::info!(
            cells = read.cells.len(),
            pairs = read.keys,
            "pipeline chunks: library read"
        );
        *lib = Some(read);
    }
    lib.as_mut().map(f)
}

/// A draw or dispatch asked for the pipeline with `key` for the first time
/// in this run; `made` whether it was made already. Counted with the chunks
/// or the lists on; written down only with the chunks.
pub(crate) fn note(key: &str, made: bool) {
    if !STARTED.load(Relaxed) {
        return;
    }
    // Asked for: the title's now, out of the budget of those made ahead
    // (asked ones were never dropped and in one run held it full).
    let ahead = AHEAD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|a| a.remove(key));
    let kind = match (ahead.is_some(), made) {
        (true, true) => {
            HITS.fetch_add(1, Relaxed);
            "ready"
        }
        (true, false) => {
            LATE.fetch_add(1, Relaxed);
            "late"
        }
        (false, true) => {
            MADE_OTHERWISE.fetch_add(1, Relaxed);
            "made_otherwise"
        }
        (false, false) => {
            MISSES.fetch_add(1, Relaxed);
            "not_ahead"
        }
    };
    let pos = *POS.lock().unwrap_or_else(|e| e.into_inner());
    let Some((p, car)) = pos else {
        NO_POSITION.fetch_add(1, Relaxed);
        return;
    };
    let cell = cell_of(p);
    let record = on() && kind != "made_otherwise";
    let (nearest, spread_now) = with_library(|lib| {
        let nearest = nearest_known(lib, key, p);
        let mut spread_now = false;
        if record && lib.add(cell, key) {
            lib.fresh.push((cell, key.to_owned()));
            spread_now = spread(&lib.key_cells[key]);
            NOTED.fetch_add(1, Relaxed);
        }
        (nearest, spread_now)
    })
    .unwrap_or((None, false));
    if on()
        && let Some(why) = general_why(
            record,
            ENTERED.get().map(|t| t.elapsed().as_secs_f64()),
            spread_now,
        )
    {
        general_add(key, why);
    }
    ask_row(kind, p, car, nearest, ahead, key);
}

/// The next ask for a pipeline released out of range ([`release`]) or
/// under memory pressure ([`pressure`], `waits`: its ask waits for it, the
/// draw is not skipped): `made` whether it was made ahead again by then.
pub(crate) fn note_back(key: &str, made: bool, waits: bool) {
    if !on() {
        return;
    }
    let kind = if made {
        BACK_READY.fetch_add(1, Relaxed);
        "back_ready"
    } else if waits {
        // Wanted again here after five idle minutes: kept from now on; with
        // `LARP_PIPELINES_CAP` it is not (it may be released again).
        if !cap::on() {
            general_add(key, 3);
        }
        "back_wait"
    } else {
        BACK_LATE.fetch_add(1, Relaxed);
        // Released and wanted again before it was made: never again.
        general_add(key, 3);
        "back_late"
    };
    let ahead = AHEAD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|a| a.remove(key));
    let Some((p, car)) = *POS.lock().unwrap_or_else(|e| e.into_inner()) else {
        return;
    };
    let nearest = with_library(|lib| nearest_known(lib, key, p)).flatten();
    ask_row(kind, p, car, nearest, ahead, key);
}

/// How far the nearest cell the library has `key` in is from `p`
/// (horizontally, to the cell's middle), m.
fn nearest_known(lib: &Library, key: &str, p: [f32; 3]) -> Option<f32> {
    lib.key_cells
        .get(key)?
        .iter()
        .map(|c| horizontal(*c, p))
        .min_by(f32::total_cmp)
}

fn horizontal(c: Cell, p: [f32; 3]) -> f32 {
    let mx = c.0 as f32 * CELL_XY + CELL_XY / 2.0;
    let my = c.1 as f32 * CELL_XY + CELL_XY / 2.0;
    ((mx - p[0]).powi(2) + (my - p[1]).powi(2)).sqrt()
}

fn ask_row(
    kind: &str,
    p: [f32; 3],
    car: bool,
    nearest: Option<f32>,
    ahead: Option<([f32; 3], Instant)>,
    key: &str,
) {
    let (lead_m, lead_s) = ahead.map_or((String::new(), String::new()), |(q, at)| {
        let d = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
        (
            format!("{d:.1}"),
            format!("{:.2}", at.elapsed().as_secs_f64()),
        )
    });
    let row = format!(
        "{:.2}\t{:.1}\t{:.1}\t{:.1}\t{}\t{kind}\t{}\t{lead_m}\t{lead_s}\t{key}\n",
        secs(),
        p[0],
        p[1],
        p[2],
        u8::from(car),
        nearest.map_or(String::new(), |d| format!("{d:.1}")),
    );
    ASKS.lock().unwrap_or_else(|e| e.into_inner()).push(row);
}

/// A making took 100 ms or more (`make::chunked::timed_make`). (The
/// package's `how`, blob or compiled, is not told apart here: left empty.)
pub(super) fn slow(ms: f64, here: bool, key: &str, name: &str) {
    let pos = *POS.lock().unwrap_or_else(|e| e.into_inner());
    let (x, y, z) = pos.map_or((String::new(), String::new(), String::new()), |(p, _)| {
        (
            format!("{:.1}", p[0]),
            format!("{:.1}", p[1]),
            format!("{:.1}", p[2]),
        )
    });
    let row = format!(
        "{:.2}\t{ms:.1}\t\t{}\t{x}\t{y}\t{z}\t{key}\t{name}\n",
        secs(),
        u8::from(here)
    );
    SLOW.lock().unwrap_or_else(|e| e.into_inner()).push(row);
}

const ASKS_FILE: &str = "chunk-asks.tsv";
const SLOW_FILE: &str = "chunk-slow.tsv";
const TIMELINE_FILE: &str = "chunk-timeline.tsv";
const USAGE_FILE: &str = "chunk-usage.tsv";

/// Starts this run's lists with their headers.
fn begin_lists() {
    let Some(dir) = super::blobs::dir() else {
        return;
    };
    let heads = [
        (
            ASKS_FILE,
            "t_s\tx\ty\tz\tin_vehicle\tkind\tnearest_known_m\tlead_m\tlead_s\tkey\n",
        ),
        (
            SLOW_FILE,
            "t_s\tms\thow\ton_title_thread\tx\ty\tz\tkey\tname\n",
        ),
        (
            TIMELINE_FILE,
            "t_s\tframe\tfps\tx\ty\tz\tin_vehicle\tasked\theld_graphics\theld_compute\tused\talways\thalf\treleased\tgraved\tback_ready\tback_late\tready\tlate\tnot_ahead\tprivate_gb\n",
        ),
    ];
    for (file, head) in heads {
        let _ = std::fs::write(dir.join(file), head);
    }
}

fn append(file: &str, rows: &[String]) {
    let Some(dir) = super::blobs::dir() else {
        return;
    };
    if rows.is_empty() {
        return;
    }
    let text: String = rows.concat();
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(file))
        .and_then(|mut f| f.write_all(text.as_bytes()));
}

/// Writes the rows gathered since the last call.
fn flush() {
    let asks = std::mem::take(&mut *ASKS.lock().unwrap_or_else(|e| e.into_inner()));
    append(ASKS_FILE, &asks);
    let slow = std::mem::take(&mut *SLOW.lock().unwrap_or_else(|e| e.into_inner()));
    append(SLOW_FILE, &slow);
}

/// Every asked pipeline's use (`chunk-usage.tsv`, written whole).
fn write_usage() {
    let Some(dir) = super::blobs::dir() else {
        return;
    };
    let now = crate::frame::current();
    let cells: HashMap<String, usize> = with_library(|lib| {
        lib.key_cells
            .iter()
            .map(|(k, v)| (k.clone(), v.len()))
            .collect()
    })
    .unwrap_or_default();
    let mut text = String::from(
        "key\tname\tcompute\tframes_used\tframes_since_first\tshare\tlast_ago\tlibrary_cells\theld\treleased\n",
    );
    for u in super::make::usage() {
        let since = now.saturating_sub(u.first).max(1);
        let ago = if u.last == u64::MAX {
            String::new()
        } else {
            now.saturating_sub(u.last).to_string()
        };
        text.push_str(&format!(
            "{}\t{}\t{}\t{}\t{since}\t{:.3}\t{ago}\t{}\t{}\t{}\n",
            u.key,
            u.name.replace(['\t', '\n'], " "),
            u8::from(u.compute),
            u.frames_used,
            (u.frames_used as f64 / since as f64).min(1.0),
            cells.get(&u.key).copied().unwrap_or(0),
            u8::from(u.held),
            u.released,
        ));
    }
    let _ = std::fs::write(dir.join(USAGE_FILE), text);
}

/// What is kept around the player: [`RELEASE_FOOT_M`] / [`RELEASE_CAR_M`].
fn keep_radius(car: bool) -> f32 {
    if car { RELEASE_CAR_M } else { RELEASE_FOOT_M }
}

/// Whether a pipeline seen in `cells` stays held with the player at `p`:
/// one of its cells is nearer than [`keep_radius`].
fn in_range(cells: &[Cell], p: [f32; 3], car: bool) -> bool {
    within(cells, p, keep_radius(car))
}

/// Whether one of `cells` is nearer `p` than `r` m.
fn within(cells: &[Cell], p: [f32; 3], r: f32) -> bool {
    cells.iter().any(|c| horizontal(*c, p) < r)
}

/// Whether an idle pipeline is still wanted with the player at `p`, by the
/// Atlas (`in_atlas`: in it, and in range, [`atlas::Atlas::wants`]) or the
/// library (its `cells`); `None` if neither knows it (kept: nothing would make
/// it ahead again).
fn wanted_here(in_atlas: Option<bool>, cells: Option<&[Cell]>, p: [f32; 3], car: bool) -> Option<bool> {
    if in_atlas.is_none() && cells.is_none() {
        return None;
    }
    Some(in_atlas == Some(true) || cells.is_some_and(|c| in_range(c, p, car)))
}

/// Whether a pipeline handed over at `at` and never asked for is dropped
/// with the player at `p`: out of [`keep_radius`] of where it was handed
/// over, and `wanted` by nothing in range (the general set, a library or
/// Atlas cell). Before the budget fix such keys stayed in `AHEAD` for good,
/// and in one run filled `LARP_CHUNKS_MAX` at 150 s: nothing was made ahead
/// for the rest of the drive.
fn drops_ahead(at: [f32; 3], p: [f32; 3], car: bool, wanted: bool) -> bool {
    !wanted && ((at[0] - p[0]).powi(2) + (at[1] - p[1]).powi(2)).sqrt() >= keep_radius(car)
}

/// Releases what is idle and out of range of `p` ([`release_on`]).
fn release(p: [f32; 3], car: bool) {
    let now = crate::frame::current();
    let general: HashSet<String> = with_general(|g| g.keys.clone());
    let mut share = Vec::new();
    // The Atlas's keys within the keep range: one of them is still wanted here.
    let atlas_near = atlas::get().map(|a| (a, a.within(p, keep_radius(car))));
    let in_atlas = |key: &str| atlas_near.as_ref().and_then(|(a, near)| a.wants(key, near));
    let mut run = |lib: Option<&Library>| {
        let mut keep = |key: &str, frames_used: u64, first: u64| -> bool {
            if general.contains(key) {
                return true;
            }
            let cells = lib.and_then(|lib| lib.key_cells.get(key)).map(Vec::as_slice);
            let Some(wanted) = wanted_here(in_atlas(key), cells, p, car) else {
                return true;
            };
            if shared_often(frames_used, now.saturating_sub(first)) {
                share.push(key.to_owned());
                return true;
            }
            wanted
        };
        super::make::release_idle(&mut keep, IDLE_FRAMES)
    };
    let released = match with_library(|lib| run(Some(&*lib))) {
        Some(released) => released,
        // Library-less: the Atlas alone.
        None => run(None),
    };
    for key in share {
        general_add(&key, 2);
    }
    // Handed over and never asked for, out of range now: off the queue or
    // released, and out of the budget ([`drops_ahead`]).
    let near_lib: HashSet<String> = with_library(|lib| {
        lib.key_cells
            .iter()
            .filter(|(_, cells)| in_range(cells, p, car))
            .map(|(k, _)| k.clone())
            .collect()
    })
    .unwrap_or_default();
    let mut dropped = 0u64;
    if let Some(ahead) = AHEAD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        ahead.retain(|key, (at, _)| {
            let wanted = general.contains(key) || near_lib.contains(key) || in_atlas(key) == Some(true);
            if !drops_ahead(*at, p, car, wanted) || !super::make::drop_ahead(key) {
                return true;
            }
            dropped += 1;
            false
        });
    }
    if dropped > 0 {
        DROPPED_AHEAD.fetch_add(dropped, Relaxed);
        tracing::info!(
            dropped,
            dropped_total = DROPPED_AHEAD.load(Relaxed),
            x = format_args!("{:.0}", p[0]),
            y = format_args!("{:.0}", p[1]),
            "pipeline chunks: made ahead and never asked for, out of range: dropped"
        );
    }
    if released.is_empty() {
        return;
    }
    RELEASED.fetch_add(released.len() as u64, Relaxed);
    if let Some(ahead) = AHEAD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        for key in &released {
            ahead.remove(key);
        }
    }
    tracing::info!(
        released = released.len(),
        released_total = RELEASED.load(Relaxed),
        x = format_args!("{:.0}", p[0]),
        y = format_args!("{:.0}", p[1]),
        "pipeline chunks: released out of range"
    );
}

/// The releases in one line, for the memory watch's summary: those under
/// memory pressure ([`pressure`]) and those out of range ([`release`]).
pub(crate) fn release_note() -> String {
    format!(
        "{}{}; out of range: released {}, asked again {} ({} made ahead, {} late: draws skipped)",
        pressure::note(),
        cap::note(),
        RELEASED.load(Relaxed),
        BACK_READY.load(Relaxed) + BACK_LATE.load(Relaxed),
        BACK_READY.load(Relaxed),
        BACK_LATE.load(Relaxed),
    )
}

/// Appends the pairs not on disk yet (with the other lists' save).
pub(crate) fn save() {
    if !on() {
        return;
    }
    let Some(dir) = super::blobs::dir() else {
        return;
    };
    save_general(dir);
    let fresh = with_library(|lib| std::mem::take(&mut lib.fresh)).unwrap_or_default();
    if fresh.is_empty() {
        return;
    }
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(FILE))
        .and_then(|mut f| f.write_all(library_lines(&fresh).as_bytes()));
    if let Err(e) = written {
        tracing::warn!(error = %e, "pipeline chunks: library not saved");
        with_library(|lib| lib.fresh.extend(fresh));
    }
}

/// Appends the general keys not on disk yet (`key why` per line).
fn save_general(dir: &std::path::Path) {
    let fresh = with_general(|g| std::mem::take(&mut g.fresh));
    if fresh.is_empty() {
        return;
    }
    let text: String = fresh
        .iter()
        .map(|(key, why)| format!("{key} {why}\n"))
        .collect();
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(GENERAL_FILE))
        .and_then(|mut f| f.write_all(text.as_bytes()));
    if let Err(e) = written {
        tracing::warn!(error = %e, "pipeline chunks: general pipelines not saved");
        with_general(|g| g.fresh.extend(fresh));
    }
}

/// A pipeline made ahead was made (by a worker).
pub(super) fn made_ahead() {
    MADE_AHEAD.fetch_add(1, Relaxed);
}

/// Reads `T` at `at` in this process, or nothing where it is not readable.
fn read<T: Copy + Default>(at: usize) -> Option<T> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if at < 0x10000 {
        return None;
    }
    let mut out = T::default();
    let mut n = 0usize;
    // SAFETY: the copy goes into `out`, of `size_of::<T>()` bytes; the
    // source is checked by the call, which fails on an unreadable page.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            at as *const _,
            (&mut out as *mut T).cast(),
            std::mem::size_of::<T>(),
            &mut n,
        )
    };
    (ok != 0 && n == std::mem::size_of::<T>()).then_some(out)
}

struct Addresses {
    ped: usize,
    position_at: usize,
    vehicle: usize,
    camera: usize,
}

/// Raw words for finding the position field (`chunk-probe.csv` beside the
/// pipeline blobs, 4 rows a second): the ped's first 0x200 bytes, its
/// physics instance's, the camera global's (in place and through it as a
/// pointer), the vehicle global's (through it), each 0x100 bytes; u32 hex.
fn probe(a: &Addresses, out: &mut Option<std::fs::File>, t0: Instant) {
    let Some(f) = out.as_mut() else { return };
    let words = |at: Option<usize>, n: usize| -> String {
        let mut s = String::new();
        for i in 0..n {
            let w: Option<u32> = at.and_then(|at| read(at + i * 4));
            match w {
                Some(w) => s.push_str(&format!(",{w:08x}")),
                None => s.push(','),
            }
        }
        s
    };
    let ped: Option<usize> = read(a.ped);
    let phys: Option<usize> = ped.and_then(|p| read(p + 0x38));
    let cam_ptr: Option<usize> = read(a.camera);
    let veh: Option<usize> = read(a.vehicle);
    let t = t0.elapsed().as_secs_f64();
    let line = format!(
        "{t:.2},ped{}\n{t:.2},phys{}\n{t:.2},cam{}\n{t:.2},camptr{}\n{t:.2},veh{}\n",
        words(ped, 128),
        words(phys, 64),
        words(Some(a.camera), 64),
        words(cam_ptr, 64),
        words(veh, 64)
    );
    let _ = f.write_all(line.as_bytes());
}

/// The world position in the ped's packed words: x and y within a 32 m
/// sector ([-32, 0]), z as it is, then the sector's x and y as two signed
/// 16-bit numbers (low half x); world = sector * 32 + local. `None` while
/// the world loads (the sector word 0) or for values no place has.
fn unpack(packed: [u32; 4]) -> Option<[f32; 3]> {
    if packed[3] == 0 {
        return None;
    }
    let local = f32::from_bits;
    let sector_x = f32::from(packed[3] as u16 as i16);
    let sector_y = f32::from((packed[3] >> 16) as u16 as i16);
    let p = [
        sector_x * 32.0 + local(packed[0]),
        sector_y * 32.0 + local(packed[1]),
        local(packed[2]),
    ];
    let sane = p.iter().all(|v| v.is_finite() && v.abs() < 50_000.0) && p.iter().any(|v| *v != 0.0);
    sane.then_some(p)
}

/// The player's position and whether they are in a vehicle.
fn position(a: &Addresses) -> Option<([f32; 3], bool)> {
    let ped: usize = read(a.ped)?;
    let p = unpack(read(ped.checked_add(a.position_at)?)?)?;
    let vehicle: usize = read(a.vehicle).unwrap_or(0);
    Some((p, vehicle != 0))
}

fn cell_of(p: [f32; 3]) -> Cell {
    (
        (p[0] / CELL_XY).floor() as i32,
        (p[1] / CELL_XY).floor() as i32,
        (p[2] / CELL_Z).floor() as i32,
    )
}

/// Starts the chunks for the title mapped at `base` (`LARP_CHUNKS`, or the
/// lists alone with `LARP_CHUNKS_ACTIVE=1`): `title` the BLAKE3 of its exe
/// (hex), `at` the offsets of this exe's player globals (ped, position in the
/// ped, vehicle, camera), `None` if this exe has none (the chunks stay off).
pub(crate) fn install(base: usize, title: &str, at: Option<(usize, usize, usize, usize)>) {
    // The Atlas mid-layer (`crate::place::wanted`, off by default) reads the
    // position too: with the chunks and lists off, on a thread of its own.
    let chunks_or_lists = wanted() || active_on();
    if !chunks_or_lists && !crate::place::wanted() {
        return;
    }
    atlas::set_title(title);
    let Some((ped, position_at, vehicle, camera)) = at else {
        tracing::warn!("pipeline chunks: no player position known for this exe, they stay off");
        return;
    };
    let a = Addresses {
        ped: base + ped,
        position_at,
        vehicle: base + vehicle,
        camera: base + camera,
    };
    if !chunks_or_lists {
        places_only(a);
        return;
    }
    let _ = T0.set(Instant::now());
    begin_lists();
    if !super::make::chunks_take_over() {
        if crate::place::wanted() {
            places_only(a);
        }
        return;
    }
    INSTALLED.store(true, Relaxed);
    COUNTING.store(true, Relaxed);
    let spawned = std::thread::Builder::new()
        .name("larp-chunks".into())
        .spawn(move || run(a));
    match spawned {
        Ok(_) => tracing::info!(
            chunks = on(),
            release = release_on(),
            active_lists = active_on(),
            budget = budget(),
            atlas = atlas::on(),
            library_less = atlas::only(),
            "pipeline chunks: on (beta); near ring 50 m on foot / 100 m in a vehicle, far ring 100 m / 150 m"
        ),
        Err(e) => {
            INSTALLED.store(false, Relaxed);
            COUNTING.store(false, Relaxed);
            tracing::warn!(error = %e, "pipeline chunks: no thread");
        }
    }
}

/// The Atlas mid-layer alone (`LARP_TEX_LINKS` / `LARP_MIDLAYER_BUDGET` with
/// the chunks and their lists off): a thread that only reads the player's
/// position for `crate::place`, four times a second (none at the menu).
fn places_only(a: Addresses) {
    let spawned = std::thread::Builder::new().name("larp-place".into()).spawn(move || {
        use windows_sys::Win32::System::Threading::*;
        // SAFETY: a plain call on our own thread.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        loop {
            std::thread::sleep(Duration::from_millis(250));
            crate::place::publish(if super::make::holding() { None } else { position(&a) });
        }
    });
    match spawned {
        Ok(_) => tracing::info!("atlas mid-layer: the player's position is read for it (the chunks are off)"),
        Err(e) => tracing::warn!(error = %e, "atlas mid-layer: no thread for the player's position"),
    }
}

/// Whether the rings are scanned again: a new cell (or on foot / in a
/// vehicle changed), or [`RESCAN`] in the same one.
fn rescan_due(last: Option<(Cell, bool)>, now: (Cell, bool), since_last: Duration) -> bool {
    last != Some(now) || since_last >= RESCAN
}
const RESCAN: Duration = Duration::from_secs(5);

fn run(a: Addresses) {
    use windows_sys::Win32::System::Threading::*;
    // SAFETY: a plain call on our own thread.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    let mut last_cell: Option<(Cell, bool)> = None;
    let mut last_said = Instant::now() - Duration::from_secs(10);
    let mut last_report = Instant::now();
    let mut last_pos: Option<([f32; 3], Instant)> = None;
    let mut last_rescan = Instant::now();
    let t0 = Instant::now();
    // The Atlas mid-layer wants the position too (`crate::place`).
    let places = crate::place::wanted();
    // (`LARP_CHUNKS_PROBE=1`: the raw words, as the position field was found with)
    let mut probe_file = std::env::var("LARP_CHUNKS_PROBE")
        .is_ok_and(|v| v.trim() == "1")
        .then(|| {
            super::blobs::dir().and_then(|d| std::fs::File::create(d.join("chunk-probe.csv")).ok())
        })
        .flatten();
    let mut warmed_last = false;
    let mut last_saved = Instant::now();
    let mut last_flush = Instant::now();
    let mut last_window = Instant::now();
    let mut window_frame = crate::frame::current();
    let mut window_prev: HashMap<usize, u64> = HashMap::new();
    let mut last_usage = Instant::now();
    let mut last_release = Instant::now();
    let mut last_learned_saved = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(250));
        if last_flush.elapsed() >= Duration::from_secs(2) {
            last_flush = Instant::now();
            flush();
        }
        if active_on() && last_window.elapsed() >= Duration::from_secs(10) {
            let secs_w = last_window.elapsed().as_secs_f64();
            last_window = Instant::now();
            let frame = crate::frame::current();
            let frames = frame.saturating_sub(window_frame);
            window_frame = frame;
            timeline_row(frame, frames, secs_w, &mut window_prev);
        }
        if active_on() && last_usage.elapsed() >= Duration::from_secs(60) {
            last_usage = Instant::now();
            write_usage();
        }
        // At the menu, once the title's pipelines stand in the lookup: the
        // general ones (needed wherever the save starts), then the cells
        // around where the last run ended, where its save most likely starts
        // the next. Not tied to the hold: with the used list's graphics
        // pipelines left to the chunks, the hold can end before this looks.
        if on() && !warmed_last && super::make::listed_queued() {
            warmed_last = true;
            ahead_general();
            if let Some(p) = read_last() {
                ahead(p, false, "the last run's position, at the menu");
            }
        }
        if super::make::holding() {
            if places {
                crate::place::publish(None);
            }
            continue;
        }
        if on() {
            probe(&a, &mut probe_file, t0);
        }
        let now = Instant::now();
        let got = position(&a);
        if !STARTED.load(Relaxed) && got.is_some() {
            STARTED.store(true, Relaxed);
            let _ = ENTERED.set(Instant::now());
            with_library(|_| ());
        }
        *POS.lock().unwrap_or_else(|e| e.into_inner()) = got;
        // The Atlas mid-layer's place service (off by default).
        if places {
            crate::place::publish(got);
        }
        if now - last_report >= Duration::from_secs(30) {
            last_report = now;
            report();
        }
        if !on() {
            // The lists and the counts only.
            continue;
        }
        if now - last_said >= Duration::from_secs(2) {
            last_said = now;
            match got {
                Some((p, car)) => {
                    let speed = last_pos.map_or(0.0, |(q, at): ([f32; 3], Instant)| {
                        let d =
                            ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2))
                                .sqrt();
                        d / (now - at).as_secs_f32().max(0.001)
                    });
                    last_pos = Some((p, now));
                    let c = cell_of(p);
                    tracing::info!(
                        x = format_args!("{:.1}", p[0]),
                        y = format_args!("{:.1}", p[1]),
                        z = format_args!("{:.1}", p[2]),
                        in_vehicle = car,
                        speed_m_s = format_args!("{speed:.1}"),
                        cell = format_args!("{},{},{}", c.0, c.1, c.2),
                        "pipeline chunks: player"
                    );
                }
                None => tracing::info!("pipeline chunks: player position not readable"),
            }
        }
        let Some((p, car)) = got else { continue };
        learn_again(p);
        if now - last_saved >= Duration::from_secs(5) {
            last_saved = now;
            save_last(p);
        }
        // The title is often ended by force: keep what was learned on disk.
        if now - last_learned_saved >= Duration::from_secs(30) {
            last_learned_saved = now;
            save();
        }
        if now - last_release >= Duration::from_secs(5) {
            last_release = now;
            if release_on() {
                release(p, car);
            }
            // (`LARP_PIPELINES_RELEASE`, on its own switch; acts every 30 s at most.)
            pressure::pass(p, car);
            // (`LARP_PIPELINES_CAP`, off unless set; acts every 30 s at most.)
            cap::pass(p, car);
        }
        let c = (cell_of(p), car);
        // A new cell, or a while in one (pipelines noted since, by this run).
        if !rescan_due(last_cell, c, now - last_rescan) {
            continue;
        }
        last_cell = Some(c);
        last_rescan = now;
        ahead(p, car, "moved");
    }
}

/// The cells of the rings around `p`, by distance from the player to the
/// cell's middle (and 8 m a floor), with whether each is in the near ring:
/// on foot 50 m near (floors two up and down) and 100 m far (one), in a
/// vehicle 100 m and 150 m.
fn ring_cells(p: [f32; 3], car: bool) -> Vec<(f32, bool, Cell)> {
    let (near, far) = if car {
        (100.0f32, 150.0f32)
    } else {
        (50.0, 100.0)
    };
    let c = cell_of(p);
    let reach = (far / CELL_XY).ceil() as i32 + 1;
    let mut out = Vec::new();
    for dx in -reach..=reach {
        for dy in -reach..=reach {
            let mx = (c.0 + dx) as f32 * CELL_XY + CELL_XY / 2.0;
            let my = (c.1 + dy) as f32 * CELL_XY + CELL_XY / 2.0;
            let d = ((mx - p[0]).powi(2) + (my - p[1]).powi(2)).sqrt();
            if d > far + CELL_XY * 0.71 {
                continue;
            }
            let is_near = d <= near + CELL_XY * 0.71;
            let dz: i32 = if is_near { 2 } else { 1 };
            for z in -dz..=dz {
                out.push((
                    d + z.unsigned_abs() as f32 * CELL_Z,
                    is_near,
                    (c.0 + dx, c.1 + dy, c.2 + z),
                ));
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Most keys a pass plans ([`plan`]): the Atlas puts every pass of an
/// effect in each cell it is placed in, 200k-300k keys around a driver
/// (2026-12-08), which filled the budget at once and nothing new was made.
const PLAN_MAX: usize = 4000;
/// Most keys a pass hands to the workers: two of them load some 200-400 blobs
/// a second, and a pass comes every cell (about a second in a vehicle).
const PASS_MAX: usize = 1000;

/// The keys to make ahead around `p`, each once, in the order they are
/// wanted, [`PLAN_MAX`] at most: the library's (near ring, then far; nearest
/// cell first), then the Atlas's by ring ([`atlas::Atlas::order`]); with how
/// many distinct Atlas keys the rings hold.
fn plan(p: [f32; 3], car: bool) -> (Vec<(bool, Cow<'static, str>)>, usize) {
    let rings = ring_cells(p, car);
    let lib: [Vec<String>; 2] = with_library(|lib| {
        let mut seen = HashSet::new();
        let mut out: [Vec<String>; 2] = Default::default();
        for &(_, near, cell) in &rings {
            for key in lib.cells.get(&cell).into_iter().flatten() {
                if seen.insert(key) {
                    out[usize::from(!near)].push(key.clone());
                }
            }
        }
        out
    })
    .unwrap_or_default();
    let atlas = atlas::get();
    // The Atlas's cells are x, y only: the player's floor stands for all.
    let floor = cell_of(p).2;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut atlas_keys = 0;
    // The library's first (asked for there in a run), then the Atlas's.
    for (ring, lib) in lib.into_iter().enumerate() {
        for key in lib {
            // (A library key the Atlas has too is seen: not the Atlas's again.)
            if let Some(&k) = atlas.and_then(|a| a.index.get(&key)) {
                seen.insert(k);
            }
            out.push((ring == 0, Cow::Owned(key)));
        }
    }
    for near in [true, false] {
        if let Some(a) = atlas {
            let cells: Vec<(i32, i32)> = rings
                .iter()
                .filter(|r| r.1 == near && r.2.2 == floor)
                .map(|r| (r.2.0, r.2.1))
                .collect();
            let ids = a.order(&cells, super::make::used_before, &mut seen);
            atlas_keys += ids.len();
            out.extend(ids.into_iter().map(|k| (near, Cow::Borrowed(a.keys[k as usize].as_str()))));
        }
    }
    out.truncate(PLAN_MAX);
    (out, atlas_keys)
}

/// Which of `held` (key, where the player stood when it was handed over) to
/// drop for room, in order: not in this pass's `plan` nor `general`, the
/// farthest hand-over from `p` first (behind a player on the move).
fn evict_order<'a>(
    held: impl Iterator<Item = (&'a String, [f32; 3])>,
    plan: &HashSet<&str>,
    general: &HashSet<String>,
    p: [f32; 3],
) -> Vec<&'a String> {
    let mut out: Vec<(f32, &String)> = held
        .filter(|(k, _)| !plan.contains(k.as_str()) && !general.contains(*k))
        .map(|(k, at)| (((at[0] - p[0]).powi(2) + (at[1] - p[1]).powi(2)).sqrt(), k))
        .collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().map(|(_, k)| k).collect()
}

/// Drops made-ahead keys out of this pass's `plan` until `need` more fit
/// the budget ([`evict_order`]); how many. Before, nothing but a 400 m rule
/// dropped them, and the Atlas wanted nearly every key within 400 m: the
/// budget stayed full for a whole drive.
fn make_room(ahead: &mut HashMap<String, ([f32; 3], Instant)>, plan: &HashSet<&str>, p: [f32; 3], need: usize) -> usize {
    let over = (ahead.len() + need).saturating_sub(budget());
    if over == 0 {
        return 0;
    }
    let order: Vec<String> = with_general(|g| {
        evict_order(ahead.iter().map(|(k, (at, _))| (k, *at)), plan, &g.keys, p)
            .into_iter()
            .cloned()
            .collect()
    });
    let mut dropped = 0;
    for key in order {
        if dropped == over {
            break;
        }
        // (Not when asked for or being made now.)
        if super::make::drop_ahead(&key) {
            ahead.remove(&key);
            dropped += 1;
        }
    }
    EVICTED_AHEAD.fetch_add(dropped as u64, Relaxed);
    dropped
}

/// Hands the pipelines of the cells around `p` to the workers ([`plan`]),
/// [`PASS_MAX`] new ones at most, room made in the budget ([`make_room`]).
fn ahead(p: [f32; 3], car: bool, why: &str) {
    let (plan, atlas_keys) = plan(p, car);
    let planned = plan.len();
    let [mut near_new, mut far_new, mut known, mut made, mut unknown, mut no_blob] = [0u32; 6];
    let mut full = false;
    let (evicted, room, held) = {
        let mut ahead = AHEAD.lock().unwrap_or_else(|e| e.into_inner());
        let ahead = ahead.get_or_insert_with(HashMap::new);
        let evicted = {
            let wanted: HashSet<&str> = plan.iter().map(|(_, k)| k.as_ref()).collect();
            let new = plan.iter().filter(|(_, k)| !ahead.contains_key(k.as_ref())).count();
            make_room(ahead, &wanted, p, new.min(PASS_MAX))
        };
        let room = budget().saturating_sub(ahead.len()).min(PASS_MAX);
        let at = Instant::now();
        for (is_near, key) in plan {
            if ahead.contains_key(key.as_ref()) {
                known += 1;
                continue;
            }
            if (near_new + far_new) as usize >= room {
                full = true;
                break;
            }
            match super::make::ahead(&key, is_near) {
                Ahead::Queued => {
                    ahead.insert(key.into_owned(), (p, at));
                    QUEUED_AHEAD.fetch_add(1, Relaxed);
                    if is_near { near_new += 1 } else { far_new += 1 }
                }
                Ahead::Made => made += 1,
                Ahead::Unknown => unknown += 1,
                Ahead::NoBlob => no_blob += 1,
            }
        }
        (evicted, room, ahead.len())
    };
    NO_BLOB.fetch_add(u64::from(no_blob), Relaxed);
    if near_new + far_new > 0 || full || evicted > 0 {
        tracing::info!(
            why,
            x = format_args!("{:.0}", p[0]),
            y = format_args!("{:.0}", p[1]),
            z = format_args!("{:.0}", p[2]),
            in_vehicle = car,
            atlas_keys_around = atlas_keys,
            planned,
            queued_near = near_new,
            queued_far = far_new,
            queued_before = known,
            made_already = made,
            not_the_titles = unknown,
            no_blob,
            dropped_for_room = evicted,
            room,
            held_ahead = held,
            title_waiting = super::make::title_wants(),
            budget_full = held >= budget(),
            stopped_at_room = full,
            "pipeline chunks: ahead"
        );
    }
}

const LAST_FILE: &str = "chunk-last-position.txt";

/// The last position of the run, for the next start's menu ([`run`]).
fn save_last(p: [f32; 3]) {
    if let Some(dir) = super::blobs::dir() {
        let _ = std::fs::write(dir.join(LAST_FILE), format!("{} {} {}\n", p[0], p[1], p[2]));
    }
}

fn read_last() -> Option<[f32; 3]> {
    let text = std::fs::read_to_string(super::blobs::dir()?.join(LAST_FILE)).ok()?;
    let v: Vec<f32> = text
        .split_ascii_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect();
    (v.len() == 3 && v.iter().all(|f| f.is_finite())).then(|| [v[0], v[1], v[2]])
}

fn report() {
    let (cells, pairs) = with_library(|lib| (lib.cells.len(), lib.keys)).unwrap_or((0, 0));
    let (waits, waited_ms, longest_ms) = super::make::title_waited();
    tracing::info!(
        chunks = on(),
        library_cells = cells,
        library_pairs = pairs,
        noted_this_run = NOTED.load(Relaxed),
        queued_ahead = QUEUED_AHEAD.load(Relaxed),
        made_ahead = MADE_AHEAD.load(Relaxed),
        first_uses_ready = HITS.load(Relaxed),
        first_uses_ahead_not_ready = LATE.load(Relaxed),
        first_uses_not_ahead = MISSES.load(Relaxed),
        first_uses_made_otherwise = MADE_OTHERWISE.load(Relaxed),
        first_uses_without_position = NO_POSITION.load(Relaxed),
        draws_skipped_while_made = super::make::skipped(),
        released_out_of_range = RELEASED.load(Relaxed),
        dropped_ahead_out_of_range = DROPPED_AHEAD.load(Relaxed),
        dropped_ahead_for_room = EVICTED_AHEAD.load(Relaxed),
        passed_over_no_blob = NO_BLOB.load(Relaxed),
        title_waits = waits,
        title_waited_ms = format_args!("{waited_ms:.0}"),
        title_wait_longest_ms = format_args!("{longest_ms:.1}"),
        asked_again_after_release_ready = BACK_READY.load(Relaxed),
        asked_again_after_release_late = BACK_LATE.load(Relaxed),
        released_under_pressure = pressure::counts().0,
        asked_again_after_pressure_release = pressure::counts().1.iter().sum::<u64>(),
        noted_again = NOTED_AGAIN.load(Relaxed),
        general = with_general(|g| g.keys.len()),
        general_new_entry = GENERAL_NEW[0].load(Relaxed),
        general_new_spread = GENERAL_NEW[1].load(Relaxed),
        general_new_share = GENERAL_NEW[2].load(Relaxed),
        general_new_late_after_release = GENERAL_NEW[3].load(Relaxed),
        held_ahead = AHEAD
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map_or(0, HashMap::len),
        private_gb = format_args!("{:.2}", crate::host::private_resident() as f64 / 1e9),
        budget = budget(),
        "pipeline chunks: since the start"
    );
}

/// One row of `chunk-timeline.tsv`: the window of `frames` frames over
/// `secs_w` seconds that ends at `frame`.
fn timeline_row(frame: u64, frames: u64, secs_w: f64, prev: &mut HashMap<usize, u64>) {
    let w = super::make::window(prev, frames);
    let pos = *POS.lock().unwrap_or_else(|e| e.into_inner());
    let (x, y, z, car) = pos.map_or(
        (String::new(), String::new(), String::new(), String::new()),
        |(p, c)| {
            (
                format!("{:.1}", p[0]),
                format!("{:.1}", p[1]),
                format!("{:.1}", p[2]),
                u8::from(c).to_string(),
            )
        },
    );
    let row = format!(
        "{:.1}\t{frame}\t{:.1}\t{x}\t{y}\t{z}\t{car}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.2}\n",
        secs(),
        frames as f64 / secs_w.max(0.001),
        w.asked,
        w.held[0],
        w.held[1],
        w.used,
        w.always,
        w.half,
        RELEASED.load(Relaxed),
        super::make::graved(),
        BACK_READY.load(Relaxed),
        BACK_LATE.load(Relaxed),
        HITS.load(Relaxed),
        LATE.load(Relaxed),
        MISSES.load(Relaxed),
        crate::host::private_resident() as f64 / 1e9,
    );
    append(TIMELINE_FILE, &[row]);
}

#[cfg(test)]
mod tests;

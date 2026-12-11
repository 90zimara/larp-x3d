//! The memory watch: a failsafe for slow leaks that costs the frame nothing.
//!
//! A thread of its own sleeps [`PERIOD`] seconds between looks. Each look reads
//! the card's own and shared memory against the system's budget (DXGI
//! `QueryVideoMemoryInfo`, `Host::video_memory_groups`), the process's private
//! bytes and working set, the PC's commit and its limit, and the layer's own
//! counts, read only: the memory account by pool (`crate::hostmem`, atomics and
//! the texture allocator's counts), the kept mip textures (`crate::mips`, under
//! its lock taken with `try_lock`: a look that would wait uses the last figure),
//! the layer's own allocations (`crate::heapcount`) and the pipelines made. An
//! hour of looks is kept ([`SAMPLES`]).
//!
//! - Every [`LINE_EVERY`] seconds one info line: the use, the slope over the last
//!   [`WINDOW`] seconds in MB a minute and the three categories that grew most.
//! - A warning when the card's use or the private bytes grow faster than
//!   `LARP_MEM_WATCH_WARN_MB_MIN` over a whole window after the first [`SETTLE`]
//!   seconds, or one category grows by [`WARN_CATEGORY`] in a window; once, and
//!   again only after the slope fell under half the limit ([`Latch`]).
//! - The trim: while the card's use is over `LARP_MEM_TRIM_PCT` of the budget,
//!   the budget `crate::cardmem` goes by is held at the use (`cardmem::press`),
//!   so its own logic gives up what can be made again: kept mip textures are
//!   dropped, empty texture heaps past two go back to the driver, the empty
//!   geometry and ray-tracing heaps go too (`crate::heaps::trim_for_watch`,
//!   `LARP_HEAPS_GIVE_BACK`), and no new heap or card copy is made past it. At most one trim per [`TRIM_EVERY`] seconds,
//!   released once the use is [`RELEASE_BELOW`] points under the limit.
//! - The notice: the use still over [`NOTICE_PCT`] after a trim, or the commit
//!   over [`NOTICE_COMMIT_PCT`] of its limit, at [`NOTICE_LOOKS`] looks in a
//!   row, shows "Memory running low - save and restart soon" at the top for
//!   [`NOTICE_FOR`] seconds, at most once per [`NOTICE_EVERY`] seconds, logged.
//! - What acted against the card's memory ([`Acted`]: the kept textures' cap
//!   and what it and the budget dropped, the texture heaps' spares cut, the
//!   trims) is in the info line, the trim's line and the summary.
//! - A one-line summary ([`summary`]) at exit and in every crash report
//!   (`larp_core::CRASH_NOTE`).
//!
//! The frame pays nothing new: the trim is the budget the once-a-frame look of
//! `crate::cardmem` already loads, and the notice is a panel of the overlay,
//! whose one flag the present already reads. The thread takes no lock the render
//! paths hold for long (the texture allocator's budget lock for a moment, as the
//! performance panel does four times a second).
//!
//! `LARP_MEM_WATCH=0` turns all of it off.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::hostmem::{POOLS, Place, Pool};

/// Seconds between looks.
const PERIOD: u64 = 60;
/// Looks kept: an hour of them.
const SAMPLES: usize = 60;
/// Seconds between info lines.
const LINE_EVERY: u64 = 600;
/// The slope's window, seconds.
const WINDOW: u64 = 1800;
/// Seconds at the start the warnings leave out (caches fill).
const SETTLE: u64 = 600;

// Defaults from the 1.2.3 leak check (2026-12-07; RTX 5080 16 GB, 64 GB commit
// limit, defaults, 49 minutes of continuous pans; run 20261207-050509-PERF-123-hour):
// the card's use grew +323 MB in 44 minutes, about 7 MB/min, in steps of
// 30-130 MB with 10-15 minutes flat between (so 30-minute windows; short ones
// false-alarm); +39 MB/min in the first 5 minutes while caches fill (so the first
// 10 are left out); private bytes +3 MB/min; about 62% of the card's budget and
// 75% of the commit limit in use. Warn at 20 MB/min (3x the average) or one
// category +1 GB in 30 minutes; trim at 90%; notice at 95% after a trim or the
// commit over 92%. To be checked again on an 8 GB card.
//
// Checked (DelusionFix v1.7.2, e7fcdccd0 by DelusionalWizard, GPL-3.0; ported
// in larp-dilih 1.2.4.1, where a 4090's log had the trim at 90% of a 22 GB
// budget fire every minute for an hour and never win): an 8 GB card sits at
// 90-98% of its budget by design, as streaming fills it, so a trim at 90% held
// the budget for good (the use never fell the 5 points under it that let go):
// kept mip textures were dropped and
// no texture heap was made, lower frame rates and a notice every 10 minutes
// on a card that was fine. The trim now waits for the use to pass the budget
// itself (`LARP_MEM_TRIM_PCT=90` for the old point), and the notice needs the
// use over the budget, or the commit over its point, at
// [`NOTICE_LOOKS`] looks in a row.
const WARN_MB_MIN: f64 = 20.0;
const WARN_CATEGORY: u64 = 1 << 30;
const TRIM_PCT: u64 = 100;
const TRIM_EVERY: u64 = 30;
/// Points under the trim limit at which the held budget is let go.
const RELEASE_BELOW: u64 = 5;
const NOTICE_PCT: u64 = 100;
const NOTICE_COMMIT_PCT: u64 = 92;
/// Looks in a row (a minute apart) the use or the commit must stay over its
/// point before the notice shows.
const NOTICE_LOOKS: u32 = 3;
/// The same on a small card with `LARP_SMALL_CARD_TRIM` ([`small_card_trim`]):
/// the 3070 of #313 went past its budget 6-12 minutes in and was at 3-5 fps
/// two minutes later, when its log ended with no notice shown.
const NOTICE_LOOKS_SMALL: u32 = 2;
const NOTICE_FOR: u64 = 15;
const NOTICE_EVERY: u64 = 600;
const NOTICE: &str = "Memory running low - save and restart soon";

/// The categories: the account's pools, then what follows in [`category`].
const CATS: usize = POOLS.len() + 5;

fn category(i: usize) -> &'static str {
    match i.checked_sub(POOLS.len()) {
        None => POOLS[i].name(),
        Some(0) => "kept mip textures",
        Some(1) => "free in the layer's heaps",
        Some(2) => "card, in no pool (runtime, driver)",
        Some(3) => "the layer's own allocations",
        _ => "other private bytes (title, runtime, driver)",
    }
}

/// One look, bytes.
#[derive(Debug, Clone, Copy, Default)]
struct Sample {
    /// Seconds since the watch started.
    at: u64,
    /// The card's own memory: budget, use; the PC's shared with it: budget, use.
    card: [u64; 4],
    private: u64,
    working: u64,
    /// The PC's commit and its limit.
    commit: [u64; 2],
    pipelines: u64,
    cats: [u64; CATS],
    acted: Acted,
    /// Empty texture heaps kept now.
    spares: u64,
}

/// What the layer did against the card's memory, for the lines: the kept
/// textures' cap (`None`: none), then since the start the kept textures'
/// bytes dropped by it and for the budget (`crate::mips`), the times the
/// texture heaps' spares were cut (`crate::texheap::spare_cuts`), the
/// watch's trims and the empty geometry and ray-tracing heaps released near
/// the budget (`crate::heaps::given_back`).
#[derive(Debug, Clone, Copy, Default)]
struct Acted {
    cap: Option<u64>,
    /// The kept textures' bytes dropped by the cap and for the budget, spare
    /// cuts, trims, geometry heaps released and their bytes.
    totals: [u64; 6],
}

/// What acted from `from` to `to`, said in the info line and at a trim.
fn acted(from: &Acted, to: &Acted) -> String {
    let d = |i: usize| to.totals[i].saturating_sub(from.totals[i]);
    format!(
        "kept textures dropped by their cap ({}) {} MB, for the budget {} MB; empty texture heaps cut to {} {} times; \
         trims {}; geometry heaps released {} ({} MB)",
        to.cap.map_or("none".to_owned(), |c| format!("{} MB", c >> 20)),
        d(0) >> 20,
        d(1) >> 20,
        crate::cardmem::SPARES_TIGHT,
        d(2),
        d(3),
        d(4),
        d(5) >> 20,
    )
}

/// Whole percent of `part` in `whole`; 0 with no whole.
fn pct(part: u64, whole: u64) -> u64 {
    if whole == 0 { 0 } else { (part as u128 * 100 / whole as u128) as u64 }
}

/// Least-squares slope of `points` (seconds, bytes) in MB a minute; 0 with fewer
/// than two seconds apart.
fn slope(points: &[(u64, u64)]) -> f64 {
    let n = points.len() as f64;
    if points.len() < 2 {
        return 0.0;
    }
    let mx = points.iter().map(|p| p.0 as f64).sum::<f64>() / n;
    let my = points.iter().map(|p| p.1 as f64).sum::<f64>() / n;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for &(x, y) in points {
        let dx = x as f64 - mx;
        sxy += dx * (y as f64 - my);
        sxx += dx * dx;
    }
    if sxx == 0.0 { 0.0 } else { sxy / sxx * 60.0 / f64::from(1 << 20) }
}

/// Categories by growth from `first` to `last`, the most first.
fn growth(first: &[u64; CATS], last: &[u64; CATS]) -> Vec<(usize, i64)> {
    let mut g: Vec<(usize, i64)> = (0..CATS).map(|i| (i, last[i] as i64 - first[i] as i64)).collect();
    g.sort_by_key(|&(_, d)| std::cmp::Reverse(d));
    g
}

/// Fires once when a value passes its limit; armed again once it falls under
/// half of it.
#[derive(Debug, Default, Clone, Copy)]
struct Latch(bool);

impl Latch {
    fn passes(&mut self, value: f64, limit: f64) -> bool {
        if self.0 {
            self.0 = value >= limit / 2.0;
            false
        } else {
            self.0 = value > limit;
            self.0
        }
    }
}

/// Allows a thing at most once per a number of seconds.
#[derive(Debug, Default)]
struct Every(Option<u64>);

impl Every {
    fn allows(&mut self, now: u64, every: u64) -> bool {
        if self.0.is_some_and(|last| now < last + every) {
            return false;
        }
        self.0 = Some(now);
        true
    }
}

/// What a look asks of the card's budget.
#[derive(Debug, PartialEq, Eq)]
enum Press {
    Keep,
    /// Hold the budget at these bytes (the use now).
    Hold(u64),
    Release,
}

/// The watch's state: the looks, and what was said and done.
struct Watch {
    ring: VecDeque<Sample>,
    warn_mb_min: f64,
    /// 0: no trim.
    trim_pct: u64,
    trims: Every,
    notices: Every,
    /// Looks in a row with the card's use, and the commit, over the notice's
    /// points.
    high: [u32; 2],
    held: bool,
    /// When the budget was last held.
    trimmed_at: Option<u64>,
    next_line: u64,
    /// The card's use and the private bytes.
    slope_warn: [Latch; 2],
    cat_warn: [Latch; CATS],
    /// A small card with `LARP_SMALL_CARD_TRIM`: the notice after
    /// [`NOTICE_LOOKS_SMALL`] looks over the budget.
    small: bool,
}

impl Watch {
    fn new(warn_mb_min: f64, trim_pct: u64) -> Watch {
        Watch {
            ring: VecDeque::with_capacity(SAMPLES),
            warn_mb_min,
            trim_pct,
            trims: Every::default(),
            notices: Every::default(),
            high: [0; 2],
            held: false,
            trimmed_at: None,
            next_line: LINE_EVERY,
            slope_warn: [Latch::default(); 2],
            cat_warn: [Latch::default(); CATS],
            small: false,
        }
    }

    fn push(&mut self, s: Sample) {
        if self.ring.len() == SAMPLES {
            self.ring.pop_front();
        }
        self.ring.push_back(s);
    }

    /// The looks at or after `from` seconds.
    fn since(&self, from: u64) -> Vec<Sample> {
        self.ring.iter().filter(|s| s.at >= from).copied().collect()
    }

    /// Slopes of the card's use and the private bytes over `w`, MB a minute.
    fn slopes(w: &[Sample]) -> [f64; 2] {
        let card: Vec<(u64, u64)> = w.iter().map(|s| (s.at, s.card[1])).collect();
        let private: Vec<(u64, u64)> = w.iter().map(|s| (s.at, s.private)).collect();
        [slope(&card), slope(&private)]
    }

    /// The info line, every [`LINE_EVERY`] seconds.
    fn line(&mut self, s: &Sample) -> Option<String> {
        if s.at < self.next_line {
            return None;
        }
        self.next_line = s.at - s.at % LINE_EVERY + LINE_EVERY;
        let w = self.since(s.at.saturating_sub(WINDOW));
        let first = w.first()?;
        let [card, private] = Watch::slopes(&w);
        let mb = |b: u64| b >> 20;
        let top: Vec<String> = growth(&first.cats, &s.cats)
            .into_iter()
            .take(3)
            .map(|(i, d)| format!("{} {:+}", category(i), d / (1 << 20)))
            .collect();
        Some(format!(
            "memory watch: the card's memory {} of a budget of {} MB ({}%), shared {} MB; private {} MB, working set {} MB; \
             commit {} of {} MB; over the last {} minutes the card's use {card:+.1} MB/min, private {private:+.1} MB/min; \
             grew most (MB): {}; pipelines {} ({:+}); acted: {}; empty texture heaps kept {}",
            mb(s.card[1]),
            mb(s.card[0]),
            pct(s.card[1], s.card[0]),
            mb(s.card[3]),
            mb(s.private),
            mb(s.working),
            mb(s.commit[0]),
            mb(s.commit[1]),
            (s.at - first.at) / 60,
            top.join(", "),
            s.pipelines,
            s.pipelines as i64 - first.pipelines as i64,
            acted(&first.acted, &s.acted),
            s.spares,
        ))
    }

    /// Warnings over the last whole window after the first [`SETTLE`] seconds.
    fn warnings(&mut self, s: &Sample) -> Vec<String> {
        let mut said = Vec::new();
        if s.at < SETTLE + WINDOW {
            return said;
        }
        let w = self.since((s.at - WINDOW).max(SETTLE));
        let Some(first) = w.first() else { return said };
        let g = growth(&first.cats, &s.cats);
        let slopes = Watch::slopes(&w);
        for (k, what) in ["the card's use", "private bytes"].into_iter().enumerate() {
            if self.slope_warn[k].passes(slopes[k], self.warn_mb_min) {
                said.push(format!(
                    "memory watch: {what} grew {:.1} MB/min over the last 30 minutes (over LARP_MEM_WATCH_WARN_MB_MIN {}); \
                     grew most: {} {:+} MB",
                    slopes[k],
                    self.warn_mb_min,
                    category(g[0].0),
                    g[0].1 / (1 << 20)
                ));
            }
        }
        for &(i, d) in &g {
            if self.cat_warn[i].passes(d as f64, WARN_CATEGORY as f64) {
                said.push(format!("memory watch: {} grew {:+} MB in the last 30 minutes", category(i), d / (1 << 20)));
            }
        }
        said
    }

    /// Whether to show the notice: the use still over [`NOTICE_PCT`] after a
    /// trim (the budget still held), or the commit near its limit, at
    /// [`NOTICE_LOOKS`] looks in a row.
    fn notice(&mut self, s: &Sample) -> bool {
        let after_trim = self.held && self.trimmed_at.is_some_and(|t| t < s.at);
        let card = after_trim && pct(s.card[1], s.card[0]) > NOTICE_PCT;
        let commit = pct(s.commit[0], s.commit[1]) > NOTICE_COMMIT_PCT;
        for (high, over) in self.high.iter_mut().zip([card, commit]) {
            *high = if over { high.saturating_add(1) } else { 0 };
        }
        let looks = [if self.small { NOTICE_LOOKS_SMALL } else { NOTICE_LOOKS }, NOTICE_LOOKS];
        self.high.iter().zip(looks).any(|(&n, looks)| n >= looks) && self.notices.allows(s.at, NOTICE_EVERY)
    }

    /// What this look asks of the card's budget.
    fn press(&mut self, s: &Sample) -> Press {
        let [budget, used, ..] = s.card;
        if self.trim_pct == 0 || budget == 0 {
            return Press::Keep;
        }
        let p = pct(used, budget);
        if p >= self.trim_pct && self.trims.allows(s.at, TRIM_EVERY) {
            (self.held, self.trimmed_at) = (true, Some(s.at));
            return Press::Hold(used);
        }
        if self.held && p + RELEASE_BELOW <= self.trim_pct {
            self.held = false;
            return Press::Release;
        }
        Press::Keep
    }
}

// The last look's figures for [`summary`], which a crash report reads with no lock:
// the card's budget, its use, the shared use, private bytes, commit, its limit,
// minutes watched, then the slopes (f64 bits) and counts.
const L_BUDGET: usize = 0;
const L_USED: usize = 1;
const L_SHARED: usize = 2;
const L_PRIVATE: usize = 3;
const L_COMMIT: usize = 4;
const L_LIMIT: usize = 5;
const L_MINUTES: usize = 6;
const L_SLOPE_CARD: usize = 7;
const L_SLOPE_PRIVATE: usize = 8;
const L_TRIMS: usize = 9;
const L_WARNINGS: usize = 10;
const L_NOTICES: usize = 11;
static LAST: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];

/// The memory in one line, from the last look: at exit and in crash reports.
/// The card's use, its budget and the private bytes at the last look; `None` before one.
pub(crate) fn last() -> Option<[u64; 3]> {
    (LAST[L_MINUTES].load(Relaxed) > 0).then(|| [L_USED, L_BUDGET, L_PRIVATE].map(|i| LAST[i].load(Relaxed)))
}

/// The private bytes, the commit and its limit at the last look; `None`
/// before one (the pipelines' release under memory pressure).
pub(crate) fn commit_figures() -> Option<[u64; 3]> {
    (LAST[L_MINUTES].load(Relaxed) > 0).then(|| [L_PRIVATE, L_COMMIT, L_LIMIT].map(|i| LAST[i].load(Relaxed)))
}

/// The summary with the pipelines' releases after it.
fn summary() -> String {
    format!("{}; {}", summary_memory(), crate::pipeline::release_note())
}

fn summary_memory() -> String {
    let l: [u64; 12] = std::array::from_fn(|i| LAST[i].load(Relaxed));
    if l[L_MINUTES] == 0 {
        return "memory watch: no look yet".to_owned();
    }
    let mb = |b: u64| b >> 20;
    format!(
        "memory watch, last look: the card's memory {} of a budget of {} MB ({}%), shared {} MB; private {} MB; commit {} \
         of {} MB; over the last 30 minutes the card's use {:+.1} MB/min, private {:+.1} MB/min; {} minutes watched, {} \
         trims, {} warnings, {} low-memory notices; since the start {}",
        mb(l[L_USED]),
        mb(l[L_BUDGET]),
        pct(l[L_USED], l[L_BUDGET]),
        mb(l[L_SHARED]),
        mb(l[L_PRIVATE]),
        mb(l[L_COMMIT]),
        mb(l[L_LIMIT]),
        f64::from_bits(l[L_SLOPE_CARD]),
        f64::from_bits(l[L_SLOPE_PRIVATE]),
        l[L_MINUTES],
        l[L_TRIMS],
        l[L_WARNINGS],
        l[L_NOTICES],
        {
            let (cap, [by_cap, for_budget]) = crate::mips::cap_and_dropped();
            acted(
                &Acted::default(),
                &Acted {
                    cap,
                    totals: [
                        by_cap,
                        for_budget,
                        crate::texheap::spare_cuts(),
                        l[L_TRIMS],
                        crate::heaps::given_back(),
                        crate::heaps::given_back_bytes(),
                    ],
                },
            )
        },
    )
}

fn env_num<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

/// `LARP_SMALL_CARD_TRIM=0|1|<90-95>` (0, off; 1.4): on a card of 12 GB or
/// less (`crate::cardmem::small_card`, the launch's budget counted, so
/// `LARP_VRAM_BUDGET_MB=7000` makes a 16 GB card one) the trim comes at
/// [`SMALL_TRIM_PCT`] (`1`) or the percentage given instead of at the
/// budget itself, and the notice shows after two looks over the budget
/// instead of three. Since 1.2.4.1 the trim waited for the budget, as an 8 GB
/// card sits at 90-98% by design; on 1.3 the small cards went past it in
/// minutes and paged (#302 117%, #313 3-5 fps 6-12 minutes in, #318 116%
/// after the map), and a trim at the budget holds nothing (the hold is the
/// use, over the system's budget). `LARP_MEM_TRIM_PCT` still wins. The
/// percentage, `None` when off.
fn small_card_trim(value: Option<&str>) -> Option<u64> {
    match value.map(str::trim)? {
        "1" | "on" => Some(SMALL_TRIM_PCT),
        v => v.parse::<u64>().ok().filter(|p| (90..=95).contains(p)),
    }
}

/// The small cards' trim with `LARP_SMALL_CARD_TRIM=1`.
const SMALL_TRIM_PCT: u64 = 93;

/// The trim's percentage: `LARP_MEM_TRIM_PCT` where set (`asked`), else the
/// small card's ([`small_card_trim`], `small`), else [`TRIM_PCT`].
fn trim_pct(asked: Option<u64>, small: Option<u64>) -> u64 {
    asked.or(small).unwrap_or(TRIM_PCT).min(100)
}

/// Starts the thread once (the frame line's second calls this).
pub(crate) fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        if std::env::var_os("LARP_MEM_WATCH").is_some_and(|v| v == "0") {
            tracing::info!("memory watch: off (LARP_MEM_WATCH=0)");
            return;
        }
        let warn = env_num("LARP_MEM_WATCH_WARN_MB_MIN", WARN_MB_MIN);
        let asked = std::env::var("LARP_MEM_TRIM_PCT").ok().and_then(|v| v.trim().parse::<u64>().ok());
        let small_switch = small_card_trim(std::env::var("LARP_SMALL_CARD_TRIM").ok().as_deref());
        let small = small_switch.filter(|_| crate::cardmem::small_card());
        let trim = trim_pct(asked, small);
        tracing::info!(
            "memory watch: a look a minute; warns at {warn} MB/min over 30 minutes (LARP_MEM_WATCH_WARN_MB_MIN) or a \
             category +1 GB; trims at {} (LARP_MEM_TRIM_PCT){}",
            if trim == 0 { "never".to_owned() } else { format!("{trim}% of the card's budget") },
            match (small_switch, small) {
                (None, _) => String::new(),
                (Some(_), Some(p)) => format!(
                    "; a small card ({} MB, LARP_SMALL_CARD_TRIM): trims at {p}%{}, the low-memory notice after \
                     {NOTICE_LOOKS_SMALL} looks over the budget",
                    crate::cardmem::card_size().unwrap_or(0) >> 20,
                    if asked.is_some() { " unless LARP_MEM_TRIM_PCT is set (it is)" } else { "" }
                ),
                (Some(_), None) => format!(
                    "; not a small card ({} MB): LARP_SMALL_CARD_TRIM changes nothing",
                    crate::cardmem::card_size().unwrap_or(0) >> 20
                ),
            }
        );
        let _ = larp_core::CRASH_NOTE.set(summary);
        crate::stall::on_exit(|| tracing::info!("{} (at exit)", summary()));
        let mut watch = Watch::new(warn, trim);
        watch.small = small.is_some();
        let _ = std::thread::Builder::new().name("larp memory watch".into()).spawn(move || run(watch));
    });
}

fn run(mut w: Watch) {
    let start = Instant::now();
    let mut kept = 0u64;
    let mut wait = PERIOD;
    loop {
        std::thread::sleep(Duration::from_secs(wait));
        wait = PERIOD;
        let s = read(start.elapsed().as_secs(), &mut kept);
        w.push(s);
        let recent = w.since(s.at.saturating_sub(WINDOW));
        let [card, private] = Watch::slopes(&recent);
        // The budget Windows gives moves with other programs' use of the card: said when it moves 5% or more.
        let was = LAST[L_BUDGET].load(Relaxed);
        if was > 0 && s.card[0] > 0 && s.card[0].abs_diff(was) >= was / 20 {
            tracing::info!("memory watch: the card's budget changed: {} -> {} MB", was >> 20, s.card[0] >> 20);
        }
        for (i, v) in [
            (L_BUDGET, s.card[0]),
            (L_USED, s.card[1]),
            (L_SHARED, s.card[3]),
            (L_PRIVATE, s.private),
            (L_COMMIT, s.commit[0]),
            (L_LIMIT, s.commit[1]),
            (L_MINUTES, s.at.div_ceil(60)),
            (L_SLOPE_CARD, card.to_bits()),
            (L_SLOPE_PRIVATE, private.to_bits()),
        ] {
            LAST[i].store(v, Relaxed);
        }
        if let Some(line) = w.line(&s) {
            tracing::info!("{line}");
        }
        for warning in w.warnings(&s) {
            LAST[L_WARNINGS].fetch_add(1, Relaxed);
            tracing::warn!("{warning}");
        }
        let notice = w.notice(&s);
        let mb = |b: u64| b >> 20;
        let before = w.ring.iter().rev().nth(1).map_or(s.acted, |p| p.acted);
        match w.press(&s) {
            Press::Hold(used) => {
                LAST[L_TRIMS].fetch_add(1, Relaxed);
                crate::cardmem::press(used);
                let geometry = crate::heaps::trim_for_watch();
                // (The views' table's empty pages held as spares go too.)
                crate::descriptor::give_back_table_spares();
                tracing::info!(
                    "memory watch: trim: the card's use {} of a budget of {} MB ({}%) is at or over LARP_MEM_TRIM_PCT {}%: \
                     the layer's budget is held at {} MB until the use is under {}% (kept mip textures dropped, empty \
                     texture heaps past two given back, empty geometry heaps given back, no new heap or card copy past \
                     it); geometry heaps released now {} ({} MB); in the last minute: {}",
                    mb(used),
                    mb(s.card[0]),
                    pct(used, s.card[0]),
                    w.trim_pct,
                    mb(used),
                    w.trim_pct.saturating_sub(RELEASE_BELOW),
                    geometry,
                    mb(if geometry > 0 { crate::heaps::last_swept_bytes() } else { 0 }),
                    acted(&before, &s.acted)
                );
            }
            Press::Release => {
                crate::cardmem::press(0);
                tracing::info!(
                    "memory watch: the card's use {} of {} MB ({}%) is back under {}%: the budget is the system's again",
                    mb(s.card[1]),
                    mb(s.card[0]),
                    pct(s.card[1], s.card[0]),
                    w.trim_pct.saturating_sub(RELEASE_BELOW)
                );
            }
            Press::Keep => {}
        }
        if notice {
            LAST[L_NOTICES].fetch_add(1, Relaxed);
            tracing::warn!(
                "memory watch: \"{NOTICE}\" shown for {NOTICE_FOR} s: the card's memory {} of {} MB ({}%), commit {} of {} MB ({}%)",
                mb(s.card[1]),
                mb(s.card[0]),
                pct(s.card[1], s.card[0]),
                mb(s.commit[0]),
                mb(s.commit[1]),
                pct(s.commit[0], s.commit[1]),
            );
            let shown = crate::overlay::show_at_top(crate::overlay::Panel {
                columns: NOTICE.len() as u16,
                rows: vec![crate::overlay::Row {
                    band: crate::overlay::Band::Plain,
                    spans: vec![crate::overlay::Span { column: 0, text: NOTICE.into(), tone: crate::overlay::Tone::Text }],
                }],
            });
            std::thread::sleep(Duration::from_secs(NOTICE_FOR));
            crate::overlay::hide_top_if(shown);
            wait = PERIOD - NOTICE_FOR;
        }
    }
}

/// One look at `at` seconds; `kept` holds the kept mip textures' last bytes.
fn read(at: u64, kept: &mut u64) -> Sample {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut s = Sample { at, ..Default::default() };
    if let Some([own, shared]) = crate::host::host().and_then(|h| h.video_memory_groups()) {
        s.card = [own[0], own[1], shared[0], shared[1]];
    }
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: our own process and a sized structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (s.private, s.working) = (c.PagefileUsage as u64, c.WorkingSetSize as u64);
    // SAFETY: plain data the call fills in.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: a sized structure.
    if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
        s.commit = [m.ullTotalPageFile.saturating_sub(m.ullAvailPageFile), m.ullTotalPageFile];
    }
    s.pipelines = crate::pipeline::created_total();
    let (cap, [by_cap, for_budget]) = crate::mips::cap_and_dropped();
    s.acted = Acted {
        cap,
        totals: [
            by_cap,
            for_budget,
            crate::texheap::spare_cuts(),
            LAST[L_TRIMS].load(Relaxed),
            crate::heaps::given_back(),
            crate::heaps::given_back_bytes(),
        ],
    };
    s.spares = crate::texheap::blocks().map_or(0, |b| b[3]);
    let a = crate::hostmem::now();
    if let Some(k) = crate::mips::kept_bytes_now() {
        *kept = k;
    }
    for (cat, pool) in s.cats.iter_mut().zip(&a.pools) {
        *cat = pool[0] + pool[1];
    }
    // The kept textures are in the streamed pool: counted apart.
    let k = (*kept).min(s.cats[Pool::Streamed as usize]);
    s.cats[Pool::Streamed as usize] -= k;
    let n = POOLS.len();
    let ours = own_allocations();
    s.cats[n] = k;
    s.cats[n + 1] = a.free[0] + a.free[1];
    s.cats[n + 2] = s.card[1].saturating_sub(a.total(Place::Card));
    s.cats[n + 3] = ours;
    s.cats[n + 4] = s.private.saturating_sub(ours + a.total(Place::Pc));
    s
}

#[cfg(not(feature = "diagnostics"))]
fn own_allocations() -> u64 {
    crate::heapcount::live()
}

/// Diagnostics builds count the layer's allocations with their own allocator.
#[cfg(feature = "diagnostics")]
fn own_allocations() -> u64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    fn sample(at: u64, used_mb: u64, budget_mb: u64) -> Sample {
        Sample { at, card: [budget_mb * MB, used_mb * MB, 0, 0], commit: [10 * MB, 100 * MB], ..Default::default() }
    }

    #[test]
    fn slope_is_mb_a_minute() {
        let flat: Vec<(u64, u64)> = (0..30).map(|m| (m * 60, 5000 * MB)).collect();
        assert_eq!(slope(&flat), 0.0);
        let rising: Vec<(u64, u64)> = (0..30).map(|m| (m * 60, (5000 + 7 * m) * MB)).collect();
        assert!((slope(&rising) - 7.0).abs() < 1e-9, "{}", slope(&rising));
        let falling: Vec<(u64, u64)> = (0..30).map(|m| (m * 60, (5000 - 3 * m) * MB)).collect();
        assert!((slope(&falling) + 3.0).abs() < 1e-9);
        assert_eq!(slope(&[]), 0.0);
        assert_eq!(slope(&[(60, MB)]), 0.0);
        assert_eq!(slope(&[(60, MB), (60, 2 * MB)]), 0.0);
    }

    #[test]
    fn steps_like_the_leak_check_stay_under_the_warning() {
        // +100 MB every 15 minutes, flat between: about 7 MB/min, as on 1.2.3.
        let steps: Vec<(u64, u64)> = (0..=30).map(|m| (m * 60, (9700 + 100 * (m / 15)) * MB)).collect();
        let s = slope(&steps);
        assert!(s > 3.0 && s < WARN_MB_MIN, "{s}");
    }

    #[test]
    fn latch_fires_once_and_rearms_under_half() {
        let mut l = Latch::default();
        let fired: Vec<bool> = [5.0, 25.0, 30.0, 12.0, 25.0, 9.0, 21.0].map(|v| l.passes(v, 20.0)).to_vec();
        assert_eq!(fired, [false, true, false, false, false, false, true]);
    }

    #[test]
    fn warns_only_after_settling_and_a_whole_window() {
        let mut w = Watch::new(WARN_MB_MIN, TRIM_PCT);
        let mut said = Vec::new();
        // 30 MB/min from the start, for an hour.
        for m in 1..=60 {
            let s = sample(m * 60, 4000 + 30 * m, 16000);
            w.push(s);
            said.push((m, w.warnings(&s)));
        }
        let first = said.iter().find(|(_, v)| !v.is_empty()).map(|(m, _)| *m);
        assert_eq!(first, Some((SETTLE + WINDOW) / 60));
        let total: usize = said.iter().map(|(_, v)| v.len()).sum();
        assert_eq!(total, 1, "{said:?}");
        assert!(said[39].1[0].contains("the card's use grew 30.0 MB/min"), "{:?}", said[39].1);
    }

    #[test]
    fn a_category_growing_a_gigabyte_is_named() {
        let mut w = Watch::new(1000.0, TRIM_PCT);
        let mut said = Vec::new();
        for m in 1..=45 {
            let mut s = sample(m * 60, 4000, 16000);
            s.cats[Pool::RayTracing as usize] = m * 40 * MB;
            w.push(s);
            said.extend(w.warnings(&s));
        }
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("memory watch: ray tracing grew +1200 MB"), "{said:?}");
    }

    #[test]
    fn info_line_every_ten_minutes_names_the_top_growth() {
        let mut w = Watch::new(WARN_MB_MIN, TRIM_PCT);
        let mut lines = Vec::new();
        for m in 1..=30 {
            let mut s = sample(m * 60, 9000 + m, 16000);
            s.cats[Pool::Copies as usize] = m * 10 * MB;
            s.cats[Pool::Bind as usize] = m * MB;
            w.push(s);
            lines.extend(w.line(&s).map(|l| (m, l)));
        }
        assert_eq!(lines.iter().map(|l| l.0).collect::<Vec<_>>(), [10, 20, 30]);
        assert!(lines[2].1.contains("grew most (MB): title memory copies +290, bind scratch, tables +29"), "{}", lines[2].1);
        assert!(lines[2].1.contains("the card's use +1.0 MB/min"), "{}", lines[2].1);
    }

    #[test]
    fn the_ring_holds_an_hour() {
        let mut w = Watch::new(WARN_MB_MIN, TRIM_PCT);
        for m in 1..=100 {
            w.push(sample(m * 60, 1, 2));
        }
        assert_eq!(w.ring.len(), SAMPLES);
        assert_eq!(w.ring.front().unwrap().at, 41 * 60);
    }

    #[test]
    fn trims_at_most_every_thirty_seconds_and_releases_with_hysteresis() {
        let mut w = Watch::new(WARN_MB_MIN, 90);
        assert_eq!(w.press(&sample(60, 8900, 10000)), Press::Keep);
        assert_eq!(w.press(&sample(120, 9000, 10000)), Press::Hold(9000 * MB));
        // Still over within 30 s: no second trim.
        assert_eq!(w.press(&sample(149, 9500, 10000)), Press::Keep);
        assert_eq!(w.press(&sample(150, 9500, 10000)), Press::Hold(9500 * MB));
        // Under the limit but not 5 points under: held.
        assert_eq!(w.press(&sample(210, 8600, 10000)), Press::Keep);
        assert_eq!(w.press(&sample(270, 8500, 10000)), Press::Release);
        assert_eq!(w.press(&sample(330, 8000, 10000)), Press::Keep);
    }

    #[test]
    fn no_trim_when_off_or_without_a_budget() {
        let mut off = Watch::new(WARN_MB_MIN, 0);
        assert_eq!(off.press(&sample(60, 9900, 10000)), Press::Keep);
        let mut on = Watch::new(WARN_MB_MIN, 90);
        assert_eq!(on.press(&sample(60, 9900, 0)), Press::Keep);
    }

    #[test]
    fn notice_after_a_trim_held_three_looks_at_most_every_ten_minutes() {
        let mut w = Watch::new(WARN_MB_MIN, TRIM_PCT);
        // Over the budget with no trim before: no notice yet.
        let s = sample(60, 10200, 10000);
        assert!(!w.notice(&s));
        assert_eq!(w.press(&s), Press::Hold(10200 * MB));
        // Still over after the trim: shown at the third look in a row.
        assert!(!w.notice(&sample(120, 10200, 10000)));
        assert!(!w.notice(&sample(180, 10200, 10000)));
        assert!(w.notice(&sample(240, 10200, 10000)));
        // Not again within ten minutes.
        assert!(!w.notice(&sample(300, 10300, 10000)));
        assert!(!w.notice(&sample(839, 10300, 10000)));
        assert!(w.notice(&sample(840, 10300, 10000)));
        // A look under the budget starts the count again.
        let mut r = Watch::new(WARN_MB_MIN, TRIM_PCT);
        r.press(&sample(60, 10200, 10000));
        assert!(!r.notice(&sample(120, 10200, 10000)));
        assert!(!r.notice(&sample(180, 10200, 10000)));
        assert!(!r.notice(&sample(240, 9900, 10000)));
        assert!(!r.notice(&sample(300, 10200, 10000)));
        // After the release, the use near the budget alone shows nothing.
        let mut q = Watch::new(WARN_MB_MIN, TRIM_PCT);
        q.press(&sample(60, 10200, 10000));
        assert_eq!(q.press(&sample(120, 9400, 10000)), Press::Release);
        for m in 3..8 {
            assert!(!q.notice(&sample(m * 60, 9900, 10000)));
        }
    }

    #[test]
    fn an_8gb_card_full_by_design_is_left_alone() {
        // 7.2-7.8 GB of a 7.9 GB budget for an hour: no trim, no notice.
        let mut w = Watch::new(WARN_MB_MIN, TRIM_PCT);
        for m in 1..=60 {
            let s = sample(m * 60, 7200 + (m * 37) % 600, 7900);
            assert_eq!(w.press(&s), Press::Keep, "minute {m}");
            assert!(!w.notice(&s), "minute {m}");
        }
    }

    #[test]
    fn a_large_card_at_90_percent_is_left_alone_unless_asked() {
        // The 4090 of larp-dilih 1.2.4's log: 20.0-20.5 GB of a 22.2 GB budget
        // for an hour. No trim by default; LARP_MEM_TRIM_PCT=90 trims as before.
        let mut w = Watch::new(WARN_MB_MIN, TRIM_PCT);
        let mut old = Watch::new(WARN_MB_MIN, 90);
        let mut old_trims = 0;
        for m in 1..=60 {
            let s = sample(m * 60, 20_000 + m * 8, 22_200);
            assert_eq!(w.press(&s), Press::Keep, "minute {m}");
            assert!(!w.notice(&s), "minute {m}");
            old_trims += usize::from(matches!(old.press(&s), Press::Hold(_)));
        }
        assert_eq!(old_trims, 60);
        // Past the budget it trims.
        assert_eq!(w.press(&sample(3660, 22_300, 22_200)), Press::Hold(22_300 * MB));
    }

    #[test]
    fn the_info_line_says_what_acted_over_its_window() {
        let mut w = Watch::new(WARN_MB_MIN, TRIM_PCT);
        let mut last = None;
        for m in 1..=10 {
            let mut s = sample(m * 60, 9000, 16000);
            s.acted = Acted { cap: Some(640 * MB), totals: [m * 30 * MB, m * MB, m / 5, 0, m / 2, m / 2 * 128 * MB] };
            s.spares = 2;
            w.push(s);
            last = w.line(&s).or(last);
        }
        let line = last.unwrap();
        assert!(
            line.contains(
                "acted: kept textures dropped by their cap (640 MB) 270 MB, for the budget 9 MB; empty texture heaps \
                 cut to 2 2 times; trims 0; geometry heaps released 5 (640 MB); empty texture heaps kept 2"
            ),
            "{line}"
        );
        let none = acted(&Acted::default(), &Acted::default());
        assert!(none.starts_with("kept textures dropped by their cap (none) 0 MB"), "{none}");
    }

    #[test]
    fn small_card_trim_parses_and_yields_to_the_trim_pct() {
        assert_eq!(small_card_trim(None), None);
        assert_eq!(small_card_trim(Some("0")), None);
        assert_eq!(small_card_trim(Some("1")), Some(SMALL_TRIM_PCT));
        assert_eq!(small_card_trim(Some(" 90 ")), Some(90));
        assert_eq!(small_card_trim(Some("95")), Some(95));
        assert_eq!(small_card_trim(Some("89")), None, "under 90: off");
        assert_eq!(small_card_trim(Some("100")), None);
        assert_eq!(trim_pct(None, None), TRIM_PCT);
        assert_eq!(trim_pct(None, Some(93)), 93);
        assert_eq!(trim_pct(Some(0), Some(93)), 0, "LARP_MEM_TRIM_PCT wins");
        assert_eq!(trim_pct(Some(97), Some(93)), 97);
        assert_eq!(trim_pct(Some(150), None), 100);
    }

    #[test]
    fn a_small_card_trims_at_93_and_shows_the_notice_after_two_looks_over() {
        // #313's 3070 (a budget of 7,046 MB): 89% at load, 92% at 8 minutes, then over.
        let mut w = Watch::new(WARN_MB_MIN, trim_pct(None, Some(SMALL_TRIM_PCT)));
        w.small = true;
        let mut old = Watch::new(WARN_MB_MIN, TRIM_PCT);
        let uses = [6287, 6400, 6530, 6600, 6700, 7200, 7250, 7300];
        let mut trims = (0, 0);
        let mut notices = Vec::new();
        for (m, &used) in uses.iter().enumerate() {
            let s = sample((m as u64 + 1) * 60, used, 7046);
            let n = w.notice(&s);
            if matches!(w.press(&s), Press::Hold(_)) {
                trims.0 += 1;
            }
            if n {
                notices.push(m + 1);
            }
            let _ = old.notice(&s);
            if matches!(old.press(&s), Press::Hold(_)) {
                trims.1 += 1;
            }
        }
        // 93% of 7,046 MB is 6,553 MB: from the 4th look on.
        assert_eq!(trims, (5, 3), "the small card trims from 93%, the default only over the budget");
        assert_eq!(notices, [7], "two looks over the budget after a trim");
    }

    #[test]
    fn notice_when_the_commit_stays_near_its_limit() {
        let mut w = Watch::new(WARN_MB_MIN, TRIM_PCT);
        let mut s = sample(60, 1000, 10000);
        s.commit = [92 * MB, 100 * MB];
        assert!(!w.notice(&s));
        s.commit = [93 * MB, 100 * MB];
        for at in [120, 180] {
            s.at = at;
            assert!(!w.notice(&s));
        }
        s.at = 240;
        assert!(w.notice(&s));
        s.at = 300;
        assert!(!w.notice(&s));
    }

    #[test]
    fn every_allows_once_per_period() {
        let mut e = Every::default();
        let allowed: Vec<bool> = [0, 10, 29, 30, 59, 61].map(|t| e.allows(t, 30)).to_vec();
        assert_eq!(allowed, [true, false, false, true, false, true]);
    }

    #[test]
    fn the_summary_before_and_after_a_look() {
        assert!(summary().starts_with("memory watch"));
    }
}

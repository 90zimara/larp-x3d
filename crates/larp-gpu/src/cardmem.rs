//! The card's memory as one budget for the whole layer: what the system
//! allows, what the layer aims to stay under, and what each pool may be
//! asked to give up for it.
//!
//! The system accounts a budget of the card's own memory to the process and
//! does not refuse what goes past it: it moves the excess to the PC's
//! memory, the card then reads it from there, and frames take seconds until
//! the device is removed (two release runs on a card with a budget of
//! 7.1 GB, as a Series S: 11.8 and 13.6 GB in use at the removal). Nothing
//! of the title's sizes itself by the host's card (its budgets are constants
//! by console), so the bound is the layer's to keep. `crate::hostmem` is
//! the account of what each pool holds; this module is what is done with it.
//!
//! **The figures.** The system's budget and use ([`figures`]) are asked once
//! a frame and held: every reader in a frame goes by the same figures, and
//! a copy made on a title thread costs no call into the system. The launch
//! may name a lower budget (`larp run --card-budget`, [`ask`]): for a
//! card other programs share, and for a run on a large card that is to
//! behave as a small one. The player may hold it to a share of the card's
//! own memory (`vram_limit`, F10 and the launcher, [`ask_percent`]; live),
//! and the memory watch holds it at the use for a while (`crate::memwatch`,
//! [`press`]). The budget is the lowest of the four ([`bound`]), each kept
//! apart, so none overwrites another; the log says which one bounds.
//!
//! **The target** is the budget less a margin ([`Figures::target`]): the
//! system's budget moves by hundreds of MB while a title runs, and what no
//! pool names (the runtime's and the driver's own) grows with it. The layer
//! aims to keep the use at or under the target.
//!
//! **The classes.** A pool is of one class ([`Class`]), which says what is
//! done with it when the use nears the target, in this order:
//! - a cache is dropped (the kept mip textures, `crate::mips` `Store::trim`;
//!   free space of the layer's heaps);
//! - what can be placed in the PC's memory instead is placed there
//!   ([`may_place`], asked when a copy is made);
//! - the title's own demand is left to the title, which bounds it by its
//!   stream budget: that budget stepped down while the world ran had the
//!   title retry refused loads tens of thousands of times a frame and shed
//!   slowly, so nothing here moves it; the player can ask for coarser
//!   streamed textures (the texture detail, [`ask_texture_drop`]), which the
//!   title then streams by its own level choice;
//! - the rest is required and is never refused.
//!
//! What was given up is counted in every build and said with the account's
//! line ([`line`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::hostmem::Pool;

/// What may be done with a pool's memory when the use nears the target
/// (module comment), in the order it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// Held to save work, made again from what the title or the layer still
    /// has: dropped first.
    Cache = 0,
    /// On the card for speed, with a variant in the PC's memory.
    Placeable,
    /// What the title streams, bounded by its own stream budget.
    TitleDemand,
    /// What the title's frame cannot do without.
    Required,
}

/// Every class, in [`Class`]'s order, with its name in the line.
pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "the title's streaming"),
    (Class::Required, "required"),
];

/// The class of `pool`'s memory on the card. The streamed textures are two
/// classes in one pool: the kept ones are a cache, counted apart by the
/// caller (`crate::mips::kept_bytes`).
pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

/// The budget the launch asked for (`--card-budget`, [`ask`]), in bytes; 0: none.
static LAUNCH: AtomicU64 = AtomicU64::new(0);
/// The memory watch's hold ([`press`]), in bytes; 0: none.
static HOLD: AtomicU64 = AtomicU64::new(0);
/// The player's video memory limit ([`ask_percent`]): a share of the card's
/// own memory, 50 to 90; 0: none.
static PERCENT: AtomicU32 = AtomicU32::new(0);

/// The memory watch's trim (`crate::memwatch`): the budget is held at
/// `budget` bytes, where that is the lowest (0: the hold ends). The
/// once-a-frame look takes it with the other bounds ([`bound`]), so what this
/// module does near the target follows with nothing added to the frame: kept
/// mip textures dropped, empty heaps past [`SPARES_TIGHT`] given back, no new
/// heap or card copy past it. It never touches the launch's budget or the
/// player's limit.
pub(crate) fn press(budget: u64) {
    HOLD.store(budget, Relaxed);
}

/// The video memory limit (`vram_limit` in settings.ini and F10, the
/// launcher, `LARP_CARD_BUDGET_PERCENT`; larp-frontier): the budget held to
/// `percent` of the card's own memory, 50 to 90 (0: none). Taken at the next
/// look; the lowest of it, the system's, the launch's and the memory
/// watch's hold is the budget ([`bound`]).
pub fn ask_percent(percent: u32) {
    let p = if percent == 0 { 0 } else { percent.clamp(50, 90) };
    if PERCENT.swap(p, Relaxed) != p {
        tracing::info!(percent = p, "card memory: video memory limit (0: none), of the card's own memory");
    }
}

/// [`PERCENT`] of the card's own memory, in bytes; 0 for none (or where the
/// card's size is not known).
fn limit_bytes() -> u64 {
    let percent = u64::from(PERCENT.load(Relaxed));
    if percent == 0 {
        return 0;
    }
    static TOTAL: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let total = match TOTAL.get() {
        Some(t) => *t,
        None => {
            let Some(t) = crate::host::host().and_then(|h| h.dedicated_video_memory()) else { return 0 };
            *TOTAL.get_or_init(|| t)
        }
    };
    total / 100 * percent
}

/// What bounds the budget ([`bound`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bound {
    /// Windows' budget for the process.
    System,
    /// The launch's `--card-budget`.
    Launch,
    /// The player's video memory limit (`vram_limit`).
    Limit,
    /// The memory watch's hold (`crate::memwatch`).
    Watch,
}

impl Bound {
    fn name(self) -> &'static str {
        match self {
            Bound::System => "the system's budget",
            Bound::Launch => "--card-budget",
            Bound::Limit => "the video memory limit (vram_limit)",
            Bound::Watch => "the memory watch's trim",
        }
    }
}

/// The budget: the lowest of the system's and of the launch's, the player's
/// limit and the memory watch's hold where each is set (0: not set), and
/// which of them it is (the first of equals, in that order).
pub(crate) fn bound(system: u64, launch: u64, limit: u64, hold: u64) -> (u64, Bound) {
    [(launch, Bound::Launch), (limit, Bound::Limit), (hold, Bound::Watch)]
        .into_iter()
        .filter(|&(b, _)| b != 0)
        .fold((system, Bound::System), |low, b| if b.0 < low.0 { b } else { low })
}

#[cfg(test)]
#[test]
fn the_budget_is_the_lowest_bound_and_none_overwrites_another() {
    const GB: u64 = 1 << 30;
    // Nothing set: the system's.
    assert_eq!(bound(10 * GB, 0, 0, 0), (10 * GB, Bound::System));
    // Each alone, where it is lower than the system's; not where it is higher.
    assert_eq!(bound(10 * GB, 8 * GB, 0, 0), (8 * GB, Bound::Launch));
    assert_eq!(bound(10 * GB, 0, 7 * GB, 0), (7 * GB, Bound::Limit));
    assert_eq!(bound(10 * GB, 0, 0, 9 * GB), (9 * GB, Bound::Watch));
    assert_eq!(bound(6 * GB, 8 * GB, 7 * GB, 9 * GB), (6 * GB, Bound::System));
    // A limit and the watch: the lower holds, and the other comes back when it goes.
    assert_eq!(bound(10 * GB, 0, 7 * GB, 9 * GB), (7 * GB, Bound::Limit));
    assert_eq!(bound(10 * GB, 0, 8 * GB, 6 * GB), (6 * GB, Bound::Watch));
    assert_eq!(bound(10 * GB, 0, 8 * GB, 0), (8 * GB, Bound::Limit), "the watch's release leaves the limit");
    assert_eq!(bound(10 * GB, 0, 0, 6 * GB), (6 * GB, Bound::Watch), "the limit off leaves the watch's hold");
    // All four.
    assert_eq!(bound(10 * GB, 9 * GB, 8 * GB, 7 * GB), (7 * GB, Bound::Watch));
    assert_eq!(bound(10 * GB, 5 * GB, 8 * GB, 7 * GB), (5 * GB, Bound::Launch));
}

/// The launch names a budget of the card's memory (`larp run
/// --card-budget`), in bytes: it takes the place of the system's where it
/// is lower. Call before the title runs. `LARP_PRETEND_GPU=pascal` holds it
/// to an 11 GB card's (`crate::hostcaps`), and `LARP_VRAM_BUDGET_MB` to its
/// MB ([`vram_budget_switch`]).
pub fn ask(budget: Option<u64>) {
    let pascal = crate::hostcaps::pretend_pascal().then_some(crate::hostcaps::PASCAL_BUDGET_MB << 20);
    let test_aid = vram_budget_switch();
    let budget = budget.into_iter().chain(pascal).chain(test_aid).min();
    LAUNCH.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!(
            "card memory: budget {} MB (--card-budget{}); the lower of it and the system's holds",
            b >> 20,
            if test_aid == Some(b) { ", LARP_VRAM_BUDGET_MB" } else { "" }
        );
    }
}

/// A card of this much memory or less is a small card (`crate::memwatch`,
/// `LARP_SMALL_CARD_TRIM`): 12 GB cards report 12,288 MiB, so the bound has
/// room above it; 16 GB cards are not small.
pub(crate) const SMALL_CARD: u64 = 12_800 << 20;

/// The card's size for the small-card rules: its own memory (`DXGI`'s
/// dedicated video memory), or the launch's budget where that is lower
/// (`--card-budget`, `LARP_VRAM_BUDGET_MB`: a large card run as a small one).
/// `None` with neither known.
pub(crate) fn card_size() -> Option<u64> {
    let own = crate::host::host().and_then(|h| h.dedicated_video_memory()).filter(|&b| b > 0);
    size_of_card(own, LAUNCH.load(Relaxed))
}

fn size_of_card(own: Option<u64>, launch: u64) -> Option<u64> {
    own.into_iter().chain((launch > 0).then_some(launch)).min()
}

/// Whether the card is a small one ([`SMALL_CARD`], [`card_size`]).
pub(crate) fn small_card() -> bool {
    card_size().is_some_and(|b| b <= SMALL_CARD)
}

#[cfg(test)]
#[test]
fn small_cards_by_their_memory_or_the_launch_budget() {
    const MB: u64 = 1 << 20;
    let small = |own: Option<u64>, launch: u64| size_of_card(own, launch).is_some_and(|b| b <= SMALL_CARD);
    assert!(small(Some(8_192 * MB), 0), "8 GB");
    assert!(small(Some(6_144 * MB), 0), "6 GB");
    assert!(small(Some(12_288 * MB), 0), "12 GB");
    assert!(!small(Some(16_376 * MB), 0), "16 GB");
    assert!(small(Some(16_376 * MB), 7_000 * MB), "16 GB run with LARP_VRAM_BUDGET_MB=7000");
    assert!(!small(Some(16_376 * MB), 20_000 * MB), "a launch budget over the card's memory");
    assert!(small(None, 7_000 * MB));
    assert!(!small(None, 0), "nothing known");
}

/// `LARP_VRAM_BUDGET_MB=<n>` (test aid, 1.4; off): the card's budget is
/// treated as n MB (at least `larp_core::sense::LEAST_BUDGET_MB`), the same
/// as `larp run --card-budget n` (the lower of the two holds), so that a run
/// on a large card meets the trims, give-backs and small-card rules of a
/// small one: `7000` on a 16 GB card is about an 8 GB card's budget (a
/// 3070's system budget was 7,250 MB). It bounds the layer's own budget
/// only: the card does not page past it, so the frame rate past it is not
/// a small card's. The bench harness sets switches as environment
/// variables, not run options, hence the second name. Read once.
fn vram_budget_switch() -> Option<u64> {
    let v = std::env::var("LARP_VRAM_BUDGET_MB").unwrap_or_default();
    let mb = parse_vram_budget_mb(&v);
    if mb.is_none() && !matches!(v.trim(), "" | "0" | "off") {
        tracing::warn!("LARP_VRAM_BUDGET_MB: {v:?} is not a number of MB; off");
    }
    larp_core::sense::budget_mb("LARP_VRAM_BUDGET_MB", mb).map(|mb| mb << 20)
}

fn parse_vram_budget_mb(v: &str) -> Option<u64> {
    v.trim().parse::<u64>().ok().filter(|&mb| mb > 0)
}

#[cfg(test)]
#[test]
fn vram_budget_mb_parses_a_positive_number_only() {
    assert_eq!(parse_vram_budget_mb(" 7000 "), Some(7000));
    assert_eq!(parse_vram_budget_mb("0"), None);
    assert_eq!(parse_vram_budget_mb("off"), None);
    assert_eq!(parse_vram_budget_mb("7 GB"), None);
    // The floor is the run option's (`--card-budget`).
    assert_eq!(larp_core::sense::budget_mb("LARP_VRAM_BUDGET_MB", Some(1000)), Some(larp_core::sense::LEAST_BUDGET_MB));
    assert_eq!(larp_core::sense::budget_mb("LARP_VRAM_BUDGET_MB", Some(7000)), Some(7000));
}

/// The card's memory as the layer goes by it, in bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    /// The budget: the lowest of the system's and the set bounds ([`bound`]).
    pub(crate) budget: u64,
    /// The system's own budget.
    pub(crate) system: u64,
    /// The card's own memory in use, by the system's count.
    pub(crate) used: u64,
    /// What bounds the budget ([`bound`]).
    pub(crate) bound: Bound,
}

impl Figures {
    /// What the layer aims to stay under: the budget less a sixteenth of
    /// it, at least [`MARGIN_LEAST`].
    pub(crate) fn target(&self) -> u64 {
        self.budget.saturating_sub((self.budget / 16).max(MARGIN_LEAST))
    }

    /// The free space the streamed textures' heaps are held at while the
    /// use is near the target (`crate::mips` `Store::trim`): what the
    /// textures of the next frames take with no heap made. A sixteenth of
    /// the budget, between [`RESERVE_LEAST`] and [`RESERVE_MOST`]; `LARP_CARD_RESERVE_MB`
    /// in its place where set ([`reserve_switch`]).
    pub(crate) fn reserve(&self) -> u64 {
        reserve_switch().unwrap_or_else(|| (self.budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST))
    }
}

/// `LARP_CARD_RESERVE_MB=<n>` (dev, from GIMZZY's larp fork v3.0.0; MB, 1 to 4096): the
/// texture heaps' reserve near the target is n MB, no clamp, in place of a sixteenth of the
/// budget. Unset, `0` or anything else: today's. Read once. (GIMZZY's `report` line needs its
/// texture heap counts, which this tree does not have; not ported.)
fn reserve_switch() -> Option<u64> {
    static SET: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *SET.get_or_init(|| {
        let v = std::env::var("LARP_CARD_RESERVE_MB").unwrap_or_default();
        let mb = parse_reserve_mb(&v);
        match mb {
            Some(mb) => tracing::info!("LARP_CARD_RESERVE_MB={mb}: the texture heaps' reserve near the target is {mb} MB"),
            None if !matches!(v.trim(), "" | "0" | "off") => {
                tracing::warn!("LARP_CARD_RESERVE_MB: {v:?} is not 1-4096 MB; off");
            }
            None => {}
        }
        mb.map(|mb| mb << 20)
    })
}

fn parse_reserve_mb(v: &str) -> Option<u64> {
    v.trim().parse::<u64>().ok().filter(|mb| (1..=4096).contains(mb))
}

#[cfg(test)]
#[test]
fn reserve_mb_parses_in_range_only() {
    assert_eq!(parse_reserve_mb(" 512 "), Some(512));
    assert_eq!(parse_reserve_mb("4096"), Some(4096));
    assert_eq!(parse_reserve_mb("0"), None);
    assert_eq!(parse_reserve_mb("4097"), None);
    assert_eq!(parse_reserve_mb("report"), None);
}

/// The least margin between the budget and the target.
const MARGIN_LEAST: u64 = 256 << 20;
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);

/// The last look at the system: the frame and the time of it, what it
/// gave, and the bytes of the streamed textures' heaps then.
struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
    heaps: u64,
}

static LOOK: Mutex<Look> = Mutex::new(Look { frame: 0, at: None, figures: None, heaps: 0 });

/// The figures of this frame and the streamed textures' heaps' bytes at the
/// look that gave them; the system is asked at the first call of a frame
/// (and after [`HELD`] where none begins). `None`: the system reports none.
fn look() -> (Option<Figures>, u64) {
    let frame = crate::frame::current();
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return (l.figures, l.heaps);
    }
    let (launch, limit, hold) = (LAUNCH.load(Relaxed), limit_bytes(), HOLD.load(Relaxed));
    l.figures = crate::host::host().and_then(|h| h.video_memory()).map(|[system, used, ..]| {
        if launch > system {
            larp_core::sense::fixed("--card-budget", launch >> 20, "more than the system gives the game on the card", system >> 20);
        }
        let (budget, bound) = bound(system, launch, limit, hold);
        Figures { budget, system, used, bound }
    });
    // Which bound holds the budget, said when it changes (not each frame).
    static SAID: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(u8::MAX);
    if let Some(f) = l.figures
        && SAID.swap(f.bound as u8, Relaxed) != f.bound as u8
    {
        tracing::info!(
            budget_mb = f.budget >> 20,
            system_mb = f.system >> 20,
            launch_mb = launch >> 20,
            limit_mb = limit >> 20,
            watch_mb = hold >> 20,
            "card memory: the budget is now bounded by {}",
            f.bound.name()
        );
    }
    l.heaps = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps);
    PLACED_SINCE.store(0, Relaxed);
    (l.frame, l.at) = (frame, Some(Instant::now()));
    add(LOOKS, 1);
    if l.figures.is_some_and(|f| f.used > f.target()) {
        add(LOOKS_OVER, 1);
    }
    let (figures, heaps) = (l.figures, l.heaps);
    drop(l);
    note_over(figures);
    note_spike(figures);
    // (`LARP_SPIKE_GIVE_BACK=1`: few spares while a burst's extra memory goes back.)
    crate::texheap::keep_spares(if settling() { SPARES_TIGHT } else { spare_blocks(figures) });
    note_pressure(figures);
    (figures, heaps)
}

// ------------------------------------------------------------ time over the budget

/// Milliseconds since the first call (the clock of the spike rules and the
/// time over the budget).
fn now_ms() -> u64 {
    static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// The last look's time (ms) and whether its use was over the budget, and the
/// milliseconds over the budget since the start: between two looks the time
/// counts as the earlier look found it. In every run (a few atomics a frame),
/// for the bench's measure of the small-card switches.
static OVER_LAST: AtomicU64 = AtomicU64::new(u64::MAX);
static OVER_MS: AtomicU64 = AtomicU64::new(0);

fn note_over(figures: Option<Figures>) {
    let now = now_ms();
    let was = OVER_LAST.swap(match figures {
        Some(f) if f.used > f.budget => now << 1 | 1,
        _ => now << 1,
    }, Relaxed);
    if was != u64::MAX && was & 1 == 1 {
        // At most a second between looks counts (a load with no frames).
        OVER_MS.fetch_add(now.saturating_sub(was >> 1).min(1_000), Relaxed);
    }
}

/// Milliseconds the card's use was over its budget since the start.
pub(crate) fn over_ms() -> u64 {
    OVER_MS.load(Relaxed)
}

// ------------------------------------------------------------ memory back after spikes

// `LARP_SPIKE_GIVE_BACK=0|1` (0, off; 1.4, #318). A burst (the map opened, an
// interior entered) fills the card's free room: heaps are made ahead for the
// burst's rate and kept as spares (`crate::heaps`, two empty card heaps for a
// minute after a kind grew twice, the line of up to 256 MB), the streamed
// textures' pools keep up to 64 empty heaps while the use is under 85% of the
// budget (`SPARES_ROOM`), and the reserved buffers keep idle chunks. On 1.3 a
// 4050 (6 GB) went to 116% with the map open and the frame rate stayed low
// after it closed. With `1`, a burst is a use past the budget or a rise of a
// tenth of the budget within [`SPIKE_WINDOW_MS`]; once the use is back under
// the budget (and down a twentieth of the budget from the burst's peak, or
// the burst [`BURST_MOST_MS`] old) for [`SETTLE_MS`] in a row, for
// [`HOLD_MS`] the texture pools keep [`SPARES_TIGHT`] empty heaps, the card
// heaps keep none and make none ahead, and the reserved buffers' idle chunks
// are short-held: what the burst left empty goes back, once, instead of
// standing for the next one. A new burst in the hold starts over.

/// The window a rise of a tenth of the budget counts as a burst in, ms.
const SPIKE_WINDOW_MS: u64 = 10_000;
/// How long the use must stay back under the budget before the give-back, ms.
const SETTLE_MS: u64 = 10_000;
/// A burst this old with the use under the budget is over even with no fall, ms.
const BURST_MOST_MS: u64 = 60_000;
/// How long the give-back holds, ms.
const HOLD_MS: u64 = 60_000;

/// `LARP_SPIKE_GIVE_BACK` (off unless `1`), read once.
pub(crate) fn spike_give_back() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::memguard::switch("LARP_SPIKE_GIVE_BACK");
        if on {
            tracing::info!(
                "LARP_SPIKE_GIVE_BACK=1: after a burst of card memory (past the budget, or up a tenth of it within {} s), \
                 once the use is back under the budget for {} s, for {} s the empty heaps and spares are given back \
                 (texture pools keep {SPARES_TIGHT}, card heaps none, none made ahead, idle chunks short-held)",
                SPIKE_WINDOW_MS / 1000,
                SETTLE_MS / 1000,
                HOLD_MS / 1000
            );
        }
        on
    })
}

/// Where the spike rules stand.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// No burst: the lowest use in the window and when it was seen.
    Calm { low: u64, low_at: u64 },
    /// A burst: its peak, when it began, and since when the use has been back
    /// (none: not back).
    Burst { peak: u64, began: u64, back_since: Option<u64> },
    /// The give-back, until then.
    Hold { until: u64 },
}

/// What a look did to the spike rules.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    None,
    /// A burst began at this use.
    Began(u64),
    /// The use is back: the give-back begins, after a burst whose peak this was.
    Settled(u64),
}

impl Phase {
    /// The rules at a look at `now` (ms) with `used` of `budget`.
    fn step(&mut self, used: u64, budget: u64, now: u64) -> Step {
        let rise = budget / 10;
        let burst = |low: u64| used > budget || used >= low.saturating_add(rise);
        match *self {
            Phase::Calm { low, low_at } => {
                if burst(low) {
                    *self = Phase::Burst { peak: used, began: now, back_since: None };
                    return Step::Began(used);
                }
                *self = if used <= low || now.saturating_sub(low_at) > SPIKE_WINDOW_MS {
                    Phase::Calm { low: used, low_at: now }
                } else {
                    Phase::Calm { low, low_at }
                };
                Step::None
            }
            Phase::Burst { peak, began, back_since } => {
                let peak = peak.max(used);
                let back = used <= budget && (peak - used >= budget / 20 || now.saturating_sub(began) >= BURST_MOST_MS);
                let back_since = if back { Some(back_since.unwrap_or(now)) } else { None };
                if back_since.is_some_and(|t| now.saturating_sub(t) >= SETTLE_MS) {
                    *self = Phase::Hold { until: now + HOLD_MS };
                    return Step::Settled(peak);
                }
                *self = Phase::Burst { peak, began, back_since };
                Step::None
            }
            Phase::Hold { until } => {
                if used > budget {
                    *self = Phase::Burst { peak: used, began: now, back_since: None };
                    return Step::Began(used);
                }
                if now >= until {
                    *self = Phase::Calm { low: used, low_at: now };
                }
                Step::None
            }
        }
    }
}

static SPIKE: Mutex<Option<Phase>> = Mutex::new(None);
/// Until when (ms) the give-back holds; 0 none.
static SETTLING_UNTIL: AtomicU64 = AtomicU64::new(0);

/// Whether the give-back after a burst holds now (`LARP_SPIKE_GIVE_BACK=1`):
/// one atomic load, for `crate::heaps` and the look.
pub(crate) fn settling() -> bool {
    let until = SETTLING_UNTIL.load(Relaxed);
    (until != 0 && now_ms() < until) || resetting()
}

// ------------------------------------------------------------ the title's frame reset for a new upscaler mode

// `LARP_RESET_TRIM` (on; `=0` as before). An upscaler mode changed in play makes the title remake its render-size
// targets at its frame reset, and the old ones stay on the card until no list in flight can name their view slots
// (`crate::slotfree`, three frames): with DLSS and frame generation made again too, a 16 GB card at 4K went from 12.7
// to 15.3 GB with a budget of 14.1 (13-dic, cambiomodo). With the switch, at the reset (`crate::dlss::resetting`, the
// choice changed) the layer makes room first and keeps it for [`RESET_MS`]: the card heaps left empty are released at
// once and by the heaps' worker within 100 ms; the texture pools keep [`SPARES_TIGHT`] empty heaps; no card heap is
// made ahead; the reserved buffers' idle chunks are short-held (all as [`settling`]). The kept textures (a cache) stay:
// dropped at the reset (`LARP_RESET_TRIM_KEPT=1`, for A/B) they freed nothing at once, as they share their heaps with
// the textures in use and leave holes there, and were asked for again (3,494 in the next 30 s in play, 13-dic), with
// the card waited on at 4-8 ms for minutes instead of 0-3.

/// How long the room is kept after the reset, ms.
const RESET_MS: u64 = 20_000;
/// Until when (ms) the reset's room is kept; 0 none.
static RESET_UNTIL: AtomicU64 = AtomicU64::new(0);
/// The kept textures are to go at the next look (`crate::mips`; `LARP_RESET_TRIM_KEPT=1`).
static RESET_FLUSH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `LARP_RESET_TRIM` (on unless `0`), read once.
pub(crate) fn reset_trim() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_RESET_TRIM").map_or(true, |v| v.trim() != "0");
        tracing::info!(
            on,
            kept = reset_trim_kept(),
            "card memory: at the title's frame reset for a new upscaler mode the empty heaps go first and room is kept \
             for {} s (LARP_RESET_TRIM, on by default; =0 as before); the kept textures too with LARP_RESET_TRIM_KEPT=1",
            RESET_MS / 1000
        );
        on
    })
}

/// `LARP_RESET_TRIM_KEPT=1` (off): at that reset the kept textures go too, none protected by `LARP_KEPT_AGAIN` while
/// the room is kept (A/B; [`reset_trim`]'s note).
fn reset_trim_kept() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_RESET_TRIM_KEPT").is_ok_and(|v| v.trim() == "1"))
}

/// The title's frame reset takes a new upscaler choice (`crate::dlss::resetting`): room first ([`reset_trim`]).
pub(crate) fn title_reset() {
    if !reset_trim() {
        return;
    }
    RESET_UNTIL.store(now_ms() + RESET_MS, Relaxed);
    RESET_FLUSH.store(reset_trim_kept(), Relaxed);
    let released = crate::heaps::release_empty_card_heaps();
    let (used, budget) = look().0.map_or((0, 0), |f| (f.used >> 20, f.budget >> 20));
    tracing::info!(
        "card memory: the title's frame reset for a new upscaler mode ({used} of a budget of {budget} MB): {released} \
         empty card heaps released, room kept for {} s{} (LARP_RESET_TRIM)",
        RESET_MS / 1000,
        if reset_trim_kept() { ", the kept textures go at the next look (LARP_RESET_TRIM_KEPT=1)" } else { "" }
    );
}

/// Whether the reset's room is kept now ([`title_reset`]).
pub(crate) fn resetting() -> bool {
    let until = RESET_UNTIL.load(Relaxed);
    until != 0 && now_ms() < until
}

/// Whether `LARP_KEPT_AGAIN` protects no kept texture now (the reset's room with `LARP_RESET_TRIM_KEPT=1`).
pub(crate) fn kept_unprotected() -> bool {
    reset_trim_kept() && resetting()
}

/// Whether the kept textures are to go now (once a reset; `crate::mips`).
pub(crate) fn take_reset_flush() -> bool {
    RESET_FLUSH.swap(false, Relaxed)
}

fn note_spike(figures: Option<Figures>) {
    if !spike_give_back() {
        return;
    }
    let Some(f) = figures else { return };
    let now = now_ms();
    let step = {
        let mut g = SPIKE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let phase = g.get_or_insert(Phase::Calm { low: f.used, low_at: now });
        let step = phase.step(f.used, f.budget, now);
        if let Phase::Hold { until } = *phase {
            SETTLING_UNTIL.store(until, Relaxed);
        } else {
            SETTLING_UNTIL.store(0, Relaxed);
        }
        step
    };
    match step {
        Step::None => {}
        Step::Began(used) => {
            spike_add(SP_BURSTS, 1);
            tracing::info!(
                "card memory: a burst ({} of a budget of {} MB): its extra memory goes back once the use is under the \
                 budget for {} s (LARP_SPIKE_GIVE_BACK)",
                used >> 20,
                f.budget >> 20,
                SETTLE_MS / 1000
            );
        }
        Step::Settled(peak) => {
            spike_add(SP_SETTLED, 1);
            // The texture pools' spares past the tight count go at this look.
            let spares = crate::texheap::blocks().map_or(0, |b| b[3]).saturating_sub(SPARES_TIGHT as u64);
            spike_add(SP_TEX_BYTES, spares * crate::texheap::block_now());
            tracing::info!(
                "card memory: back under the budget for {} s after a burst (peak {} MB, now {} of {} MB): for {} s the \
                 empty heaps and spares go back ({} texture heaps, {} MB, now; card heaps by the heaps' worker) \
                 (LARP_SPIKE_GIVE_BACK)",
                SETTLE_MS / 1000,
                peak >> 20,
                f.used >> 20,
                f.budget >> 20,
                HOLD_MS / 1000,
                spares,
                (spares * crate::texheap::block_now()) >> 20
            );
        }
    }
}

/// Spike counts, window [0] and run [1]: bursts, give-backs begun, texture
/// heap spares' bytes and card heaps' bytes given back by them.
const SP_BURSTS: usize = 0;
const SP_SETTLED: usize = 1;
const SP_TEX_BYTES: usize = 2;
const SP_HEAP_BYTES: usize = 3;
static SP_COUNTS: [[AtomicU64; 4]; 2] = [const { [const { AtomicU64::new(0) }; 4] }; 2];

fn spike_add(at: usize, n: u64) {
    for w in &SP_COUNTS {
        w[at].fetch_add(n, Relaxed);
    }
}

/// The heaps' worker released `bytes` of card heaps in a give-back.
pub(crate) fn spike_heaps_given(bytes: u64) {
    spike_add(SP_HEAP_BYTES, bytes);
}

/// The time over the budget and (`LARP_SPIKE_GIVE_BACK=1`) the spike rules'
/// counts, for the heaps' 5 s line (`crate::heaps`): the last window's, or at
/// exit (`exit`) the run's.
pub(crate) fn over_and_spike_part(exit: bool) -> String {
    static OVER_WAS: AtomicU64 = AtomicU64::new(0);
    let over = over_ms();
    let window = if exit { over } else { over - OVER_WAS.swap(over, Relaxed).min(over) };
    let mut part = format!(
        "; the card over its budget {:.1} s {} ({:.1} s in the run)",
        window as f64 / 1000.0,
        if exit { "in the run" } else { "of the last 5 s" },
        over as f64 / 1000.0
    );
    if spike_give_back() {
        let c: [u64; 4] =
            std::array::from_fn(|i| if exit { SP_COUNTS[1][i].load(Relaxed) } else { SP_COUNTS[0][i].swap(0, Relaxed) });
        part += &format!(
            "; spikes (LARP_SPIKE_GIVE_BACK=1): bursts {}, given back after them {} (texture heap spares {} MB, card \
             heaps {} MB), giving back now {}",
            c[SP_BURSTS],
            c[SP_SETTLED],
            c[SP_TEX_BYTES] >> 20,
            c[SP_HEAP_BYTES] >> 20,
            if settling() { "yes" } else { "no" },
        );
    }
    part
}

/// The share of the budget, percent, at which the card counts as near it
/// ([`near_budget`]).
pub(crate) const NEAR_PCT: u64 = 90;

/// Whether the card's use is near or over its budget: at [`NEAR_PCT`] of it,
/// or past the target (lower than that on a budget under 4 GB). The memory
/// watch's trim holds the budget at the use (`press`), so a held budget is
/// near too.
pub(crate) fn near_budget(f: &Figures) -> bool {
    f.used >= f.budget / 100 * NEAR_PCT || f.used > f.target()
}

/// [`near_budget`] at the last look, and the use and budget then (bytes; 0
/// before figures): read by the layer's heaps of placed buffers
/// (`crate::heaps`, `LARP_HEAPS_GIVE_BACK`) with no lock and no call.
static NEAR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static NEAR_USED: AtomicU64 = AtomicU64::new(0);
static NEAR_BUDGET: AtomicU64 = AtomicU64::new(0);

fn note_pressure(figures: Option<Figures>) {
    NEAR.store(figures.as_ref().is_some_and(near_budget), Relaxed);
    if let Some(f) = figures {
        NEAR_USED.store(f.used, Relaxed);
        NEAR_BUDGET.store(f.budget, Relaxed);
    }
}

/// Whether the card was near or over its budget at the last look
/// ([`near_budget`]); false with no figures. One atomic load.
pub(crate) fn pressed() -> bool {
    NEAR.load(Relaxed)
}

/// The use and the budget at the last look, bytes (0 before figures).
pub(crate) fn pressure_figures() -> (u64, u64) {
    (NEAR_USED.load(Relaxed), NEAR_BUDGET.load(Relaxed))
}

/// Whether `bytes` more would take the use past the target, by the last
/// look's figures ([`pressure_figures`]): two atomic loads, no lock and no
/// call into the system, for a take on any thread (`crate::heaps`,
/// `LARP_HEAPS_BUDGET=1`). False before figures.
pub(crate) fn past_target_with(bytes: u64) -> bool {
    let (used, budget) = pressure_figures();
    past_target(used, budget, bytes)
}

fn past_target(used: u64, budget: u64, bytes: u64) -> bool {
    budget > 0 && used + bytes > Figures { budget, system: budget, used, bound: Bound::System }.target()
}

#[cfg(test)]
#[test]
fn past_the_target_with_a_heap() {
    const MB: u64 = 1 << 20;
    // 8 GB: a budget of 7,250 MB, its target 6,797 MB.
    assert!(!past_target(6_000 * MB, 7_250 * MB, 128 * MB));
    assert!(past_target(6_700 * MB, 7_250 * MB, 128 * MB));
    assert!(past_target(7_735 * MB, 7_250 * MB, 0), "the parlour's 3070, over the budget");
    assert!(!past_target(9_000 * MB, 0, 128 * MB), "no figures yet");
}

/// Empty heaps each of the streamed textures' pools keeps while the use is
/// at or under [`SPARES_ROOM_PCT`] of the budget and the target: 64 of them,
/// 4 GiB of a pool.
pub(crate) const SPARES_ROOM: usize = 64;
/// The same past it, or while the system reports no figures.
pub(crate) const SPARES_TIGHT: usize = 2;
/// The share of the budget, percent, past which only [`SPARES_TIGHT`] empty
/// heaps are kept even under the target. With the target alone (93.75% of the
/// budget) a 4090 at 90% of a 22 GB budget held 2.5 GB more empty heaps after
/// 40 minutes, and the memory watch's trim never gave them back (larp-dilih
/// 1.2.4).
const SPARES_ROOM_PCT: u64 = 85;

/// How many empty heaps each of the streamed textures' pools keeps, by the
/// card's memory: [`SPARES_ROOM`] with the use at or under the target and
/// [`SPARES_ROOM_PCT`] of the budget (the kept heaps are in the use, so they
/// go as soon as it passes), else [`SPARES_TIGHT`]. Said to the allocator at
/// each look (`crate::texheap` `keep_spares`, which passes on a change only:
/// no heap is made by it, so a use near the line costs a lock, not heaps), the
/// one place the layer reads the use against the target once a frame.
pub(crate) fn spare_blocks(figures: Option<Figures>) -> usize {
    match figures {
        Some(f) if f.used <= f.target().min(f.budget / 100 * SPARES_ROOM_PCT) => SPARES_ROOM,
        _ => SPARES_TIGHT,
    }
}

/// The card's memory as the layer goes by it this frame; `None`: the
/// system reports no figures.
pub(crate) fn figures() -> Option<Figures> {
    look().0
}

/// The texture detail the player asked for (`larp_game` `settings.rs`
/// `Target::TextureDetail`): how many levels below the title's choice every
/// streamed texture is asked for, 0 to 2. The title's own band choice is
/// replaced whole by one that takes this many bands off its answer
/// (`apps/larp` `hooks.rs` `stream_band`); the title then drops the
/// levels through its own jobs and sets its own views. Textures loaded
/// whole with their resource have no bands and keep every level.
static TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);

/// Whether the title's band choice is the layer's (`stream_band` placed).
static TEXTURE_DROP_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The player's texture detail: `levels` below the title's choice.
pub fn ask_texture_drop(levels: u32) {
    let levels = levels.min(MOST_TEXTURE_DROP);
    if TEXTURE_DROP.swap(u64::from(levels), Relaxed) != u64::from(levels) {
        tracing::info!("card memory: streamed textures {levels} levels below the title's choice");
    }
}

/// The most levels [`ask_texture_drop`] takes: the bands are four, and the
/// coarsest stays.
const MOST_TEXTURE_DROP: u32 = 2;

/// The levels below the title's choice; read at every band the title
/// chooses.
pub fn texture_drop() -> u32 {
    TEXTURE_DROP.load(Relaxed) as u32
}

/// The title's band choice is the layer's: [`ask_texture_drop`] reaches it.
pub fn texture_drop_placed() {
    TEXTURE_DROP_PLACED.store(true, Relaxed);
}

/// The texture detail's line for the menu: empty when it takes effect.
pub fn texture_drop_status() -> String {
    if TEXTURE_DROP_PLACED.load(Relaxed) {
        String::new()
    } else {
        "not in effect: the title's band choice is not the layer's on this build".to_owned()
    }
}

/// Whether the streamed textures' heaps may grow by `bytes`: the use, with
/// what those heaps grew by since the frame's look, stays at or under the
/// target. With no figures, they may.
pub(crate) fn may_grow(bytes: u64) -> bool {
    let (Some(f), at_look) = look() else { return true };
    let grown = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps.saturating_sub(at_look));
    f.used + grown + bytes <= f.target()
}

/// Room asked of the cache ([`Class::Cache`]: the kept mip textures) by a
/// card heap made past the target (`crate::heaps`, `LARP_HEAPS_BUDGET=1`),
/// bytes; taken by the next frame's trim (`crate::mips` `Store::trim`).
static ROOM_ASKED: AtomicU64 = AtomicU64::new(0);

/// A take short of room past the target asks the cache for `bytes`, with no
/// lock and no wait: the kept textures make that much more room at the next
/// frame's trim. Asks add up to [`MOST_ROOM_ASKED`] between two trims.
pub(crate) fn ask_room(bytes: u64) {
    let _ = ROOM_ASKED.fetch_update(Relaxed, Relaxed, |r| Some(r.saturating_add(bytes).min(MOST_ROOM_ASKED)));
}

/// The most room asked between two trims: a burst of takes asks once a
/// heap, and the kept textures are a cache of a few hundred MB on a small card.
const MOST_ROOM_ASKED: u64 = 512 << 20;

/// The room asked since the last trim ([`ask_room`]), taken.
pub(crate) fn take_room_asked() -> u64 {
    ROOM_ASKED.swap(0, Relaxed)
}

#[cfg(test)]
#[test]
fn room_asked_adds_up_to_a_bound_and_is_taken_once() {
    let _ = take_room_asked();
    ask_room(128 << 20);
    ask_room(128 << 20);
    assert_eq!(take_room_asked(), 256 << 20);
    assert_eq!(take_room_asked(), 0);
    for _ in 0..10 {
        ask_room(128 << 20);
    }
    assert_eq!(take_room_asked(), MOST_ROOM_ASKED);
}

/// Whether a copy of title memory of `bytes` may be made in the card's
/// memory instead of the PC's (`crate::shadow`): with it the use stays
/// under four fifths of the budget. Copies are made as the world loads,
/// before its textures and targets are on the card: the fifth is theirs.
/// With no figures, it may. What was allowed since the frame's look is
/// counted with the use: a load makes many copies between two looks.
pub(crate) fn may_place(bytes: u64) -> bool {
    let Some(f) = figures() else { return true };
    if place_atomic() {
        return place_counted(f.used, f.budget / 10 * 8, bytes);
    }
    let may = f.used + PLACED_SINCE.load(Relaxed) + bytes <= f.budget / 10 * 8;
    if may {
        PLACED_SINCE.fetch_add(bytes, Relaxed);
    }
    may
}

/// `LARP_PLACE_ATOMIC=1` (off; after LarpCeption f23fa82, from NoxVI):
/// [`may_place`]'s check and its count of what it allowed are one step, so
/// threads making copies at once cannot each pass the check on the same
/// count and together go past four fifths of the budget.
fn place_atomic() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PLACE_ATOMIC").is_ok_and(|v| v.trim() == "1"))
}

/// With [`place_atomic`]: whether `bytes` more stay within `limit` with `used`
/// and what was allowed since the look, counted if so.
fn place_counted(used: u64, limit: u64, bytes: u64) -> bool {
    PLACED_SINCE
        .fetch_update(Relaxed, Relaxed, |since| (used + since + bytes <= limit).then_some(since + bytes))
        .is_ok()
}

/// Whether the host copies of the title's alias pool share memory as the
/// title's resources share pages (`crate::poolheap`): on a card whose
/// budget is under [`SHARE_UNDER`]. Sharing saves memory and nothing else,
/// so a card with room keeps a host copy of its own for each resource.
/// `LARP_ALIAS_SHARE=1` or `0` says it for the run, whatever the card.
pub(crate) fn share_pool() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match std::env::var("LARP_ALIAS_SHARE").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    // By the first figures there are, and then for the run: the budget
    // moves while the title runs, and a pool laid out is not taken apart.
    static BY_BUDGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ASKED.unwrap_or_else(|| match BY_BUDGET.get() {
        Some(&share) => share,
        None => figures().is_some_and(|f| *BY_BUDGET.get_or_init(|| f.budget < SHARE_UNDER)),
    })
}

/// The budget under which the alias pool's host copies share memory
/// ([`share_pool`]): as a Series S, with a host copy each, the layer held
/// 9.4 to 9.7 GB on the card. (The system's budget is under the card's
/// size: a card of 10 GB has about 9.)
const SHARE_UNDER: u64 = 10 << 30;

/// The bytes [`may_place`] allowed since the last look at the system.
static PLACED_SINCE: AtomicU64 = AtomicU64::new(0);

// What was given up and what went past the target, since the last line.
const LOOKS: usize = 0;
const LOOKS_OVER: usize = 1;
/// Kept textures dropped for the target, and their bytes.
pub(crate) const KEPT_DROPPED: usize = 2;
pub(crate) const KEPT_DROPPED_BYTES: usize = 3;
/// Textures placed in a heap made past the target (no room in the heaps
/// there were), and textures larger than a heap, given one of their own.
pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;
/// Streamed textures placed; those of them placed on 4 KiB, and the bytes
/// that took less than the default alignment would have
/// (`crate::texheap`).
pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
const COUNTS: usize = 9;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Counts `n` of `what` (one of the constants above).
pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

/// The budget's part of the account's line (`crate::hostmem` `line`), with
/// `kept` bytes of kept textures and the account `a`; the counts are since
/// the last call.
pub(crate) fn line(a: &crate::hostmem::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded".to_owned();
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::hostmem::Place::Card) {
        by[class(pool) as usize] += bytes;
    }
    // The kept textures are the streamed pool's cache; the heaps' free
    // space is nobody's.
    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::hostmem::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += f.used.saturating_sub(named);
    let classes = CLASSES.iter().map(|&(class, name)| format!("{name} {}", mb(by[class as usize]))).collect::<Vec<_>>().join(", ");
    let heaps = crate::texheap::blocks().map_or(String::new(), |[blocks, pooled, all, spare]| {
        format!(
            "; the streamed textures' heaps: {blocks} of {} MB, {spare} of them empty and kept, {} MB in heaps of one texture",
            mb(crate::texheap::block_now()),
            mb(all.saturating_sub(pooled))
        )
    });
    format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; since the last line: {} of {} looks over the target, {} kept textures dropped for \
         it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
         placed {} on 4 KiB, {} MB less than at 64 KiB",
        mb(f.target()),
        mb(f.budget),
        match f.bound {
            Bound::System => "",
            Bound::Launch => " (--card-budget)",
            Bound::Limit => " (the video memory limit)",
            Bound::Watch => " (held by the memory watch's trim)",
        },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        c[LOOKS_OVER],
        c[LOOKS],
        c[KEPT_DROPPED],
        mb(c[KEPT_DROPPED_BYTES]),
        c[PAST_TARGET],
        c[OWN_HEAP],
        c[PLACED],
        c[PLACED_SMALL],
        mb(c[PLACED_SMALL_SAVED]),
    )
}

#[cfg(test)]
mod tests {
    use super::{Bound, Figures, SPARES_ROOM, SPARES_TIGHT, spare_blocks};

    const GB: u64 = 1 << 30;

    fn figures(budget: u64, used: u64) -> Option<Figures> {
        Some(Figures { budget, system: budget, used, bound: Bound::System })
    }

    #[test]
    fn heaps_are_kept_while_the_use_is_under_the_target() {
        let f = figures(16 * GB, 8 * GB);
        assert!(8 * GB < f.unwrap().target());
        assert_eq!(spare_blocks(f), SPARES_ROOM);
    }

    #[test]
    fn heaps_are_kept_up_to_85_percent_of_the_budget() {
        assert_eq!(spare_blocks(figures(16 * GB, 16 * GB / 100 * 85)), SPARES_ROOM);
        assert_eq!(spare_blocks(figures(16 * GB, 16 * GB / 100 * 85 + 1)), SPARES_TIGHT);
        // Under the target (93.75%) but past 85%: few, as the 4090 at 90% of
        // a 22.2 GB budget.
        let f = figures(22_200 << 20, 19_980 << 20);
        assert!(f.unwrap().used < f.unwrap().target());
        assert_eq!(spare_blocks(f), SPARES_TIGHT);
    }

    #[test]
    fn few_heaps_are_kept_once_the_use_passes_the_target() {
        let target = figures(16 * GB, 0).unwrap().target();
        assert_eq!(spare_blocks(figures(16 * GB, target + 1)), SPARES_TIGHT);
        assert_eq!(spare_blocks(figures(16 * GB, 16 * GB)), SPARES_TIGHT);
    }

    #[test]
    fn the_count_drops_when_the_use_rises_and_returns_when_it_falls() {
        let counts = [8 * GB, 15 * GB + GB / 2, 9 * GB].map(|used| spare_blocks(figures(16 * GB, used)));
        assert_eq!(counts, [SPARES_ROOM, SPARES_TIGHT, SPARES_ROOM]);
    }

    #[test]
    fn few_heaps_are_kept_with_no_figures() {
        assert_eq!(spare_blocks(None), SPARES_TIGHT);
    }

    #[test]
    fn near_the_budget_from_90_percent_or_past_the_target() {
        use super::near_budget;
        let near = |budget: u64, used: u64| near_budget(&figures(budget, used).unwrap());
        assert!(!near(16 * GB, 16 * GB / 100 * 89));
        assert!(near(16 * GB, 16 * GB / 100 * 90));
        assert!(near(16 * GB, 17 * GB), "over the budget");
        // The 3070 of the parlour log: 7,735 of 7,250 MB.
        assert!(near(7_250 << 20, 7_735 << 20));
        // A small budget: the target (budget less 256 MB) is under 90%.
        let f = figures(2 * GB, 2 * GB - (230 << 20)).unwrap();
        assert!(f.used < f.budget / 100 * 90 && f.used > f.target());
        assert!(near_budget(&f));
        // The memory watch's hold: the budget is the use.
        assert!(near(9 * GB, 9 * GB));
    }

    #[test]
    fn a_burst_gives_back_once_the_use_is_back_under_the_budget() {
        use super::{HOLD_MS, Phase, SETTLE_MS, Step};
        const MB: u64 = 1 << 20;
        let b = 5_600 * MB; // a 4050 (6 GB)
        let mut p = Phase::Calm { low: 4_800 * MB, low_at: 0 };
        // Calm at 86%.
        assert_eq!(p.step(4_800 * MB, b, 1_000), Step::None);
        // The map opens: 116%.
        assert_eq!(p.step(6_500 * MB, b, 2_000), Step::Began(6_500 * MB));
        // Closed: back under the budget, down from the peak; 10 s later the give-back.
        assert_eq!(p.step(5_300 * MB, b, 5_000), Step::None);
        assert_eq!(p.step(5_300 * MB, b, 5_000 + SETTLE_MS - 1), Step::None);
        assert_eq!(p.step(5_300 * MB, b, 5_000 + SETTLE_MS), Step::Settled(6_500 * MB));
        assert!(matches!(p, Phase::Hold { until } if until == 5_000 + SETTLE_MS + HOLD_MS));
        // Over the budget in the hold: a burst again.
        assert_eq!(p.step(5_700 * MB, b, 20_000), Step::Began(5_700 * MB));
    }

    #[test]
    fn a_burst_that_stays_over_the_budget_gives_nothing_back_and_a_rise_counts() {
        use super::{BURST_MOST_MS, Phase, SETTLE_MS, Step};
        const MB: u64 = 1 << 20;
        let b = 7_000 * MB;
        let mut p = Phase::Calm { low: 5_000 * MB, low_at: 0 };
        // A rise of a tenth of the budget within the window is a burst, under the budget too.
        assert_eq!(p.step(5_500 * MB, b, 1_000), Step::None);
        assert_eq!(p.step(5_700 * MB, b, 2_000), Step::Began(5_700 * MB));
        // It stays at the new level (an interior): no fall, but past BURST_MOST_MS it counts as back.
        for t in (3..60).map(|s| s * 1_000) {
            assert_eq!(p.step(5_700 * MB, b, t), Step::None, "{t}");
        }
        assert_eq!(p.step(5_700 * MB, b, 2_000 + BURST_MOST_MS), Step::None);
        assert_eq!(p.step(5_700 * MB, b, 2_000 + BURST_MOST_MS + SETTLE_MS), Step::Settled(5_700 * MB));
        // Over the budget for good: never settles.
        let mut q = Phase::Calm { low: 6_900 * MB, low_at: 0 };
        assert_eq!(q.step(7_100 * MB, b, 0), Step::Began(7_100 * MB));
        for t in (1..300).map(|s| s * 1_000) {
            assert_eq!(q.step(7_050 * MB, b, t), Step::None);
        }
        // The hold ends back to calm.
        let mut h = Phase::Hold { until: 100 };
        assert_eq!(h.step(5_000 * MB, b, 100), Step::None);
        assert!(matches!(h, Phase::Calm { .. }));
    }

    #[test]
    fn a_small_card_follows_its_own_target() {
        let f = figures(4 * GB, 3 * GB);
        assert!(3 * GB < f.unwrap().target());
        assert_eq!(spare_blocks(f), SPARES_ROOM);
        assert_eq!(spare_blocks(figures(4 * GB, 4 * GB - (200 << 20))), SPARES_TIGHT);
    }
}

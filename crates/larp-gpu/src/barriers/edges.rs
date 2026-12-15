//! The edges of host lists (barreras2): which barrier calls a list starts
//! and ends with, and what a submission sends around them.
//!
//! A frame of the title (14-dic trace) has 871 barrier calls on the host
//! against GTA V's 278 on PC, and about two thirds of the time the card
//! sits idle at barriers (0.65 of 0.96 ms) is at the edges of lists: a
//! barrier at a list's start or end, or a list holding nothing but one
//! barrier, costs 4-10 µs of idle card there against well under 1 µs
//! between two dispatches of one list. The title sends 84 lists a frame
//! holding nothing but barriers, one ahead of most of its 89 lists with
//! work, and 44 holding nothing.
//!
//! - `LARP_BARRIER_CENSUS=1` (off by default): every 30 s, per frame, the
//!   host barrier calls the layer records into title lists by site, those
//!   recorded right behind another with no work between, the lists sent by
//!   kind, and how many barrier calls at the edges of lists are covered by
//!   the barrier calls next to them in the same group of a submission
//!   (nothing but barrier calls between): those of a barrier-only list
//!   (droppable), and those of a list with work (in a closed list; counted
//!   only). One uncontended lock per command while on.
//! - `LARP_BARRIER_DROP_COVERED=1` (off by default): a list that holds
//!   nothing but global barriers (no texture barrier, no work, no other
//!   command), each covered by a global barrier of the calls that end the
//!   list sent right before it in the same group (nothing but barrier calls
//!   since its last work, none of them a texture barrier), or by one of the
//!   calls that start the list sent right after it (before any work), is
//!   not sent: no work runs between the two, so the covering barrier orders
//!   everything the dropped one did ([`Global::subsumes`]). The layer's own
//!   such list, the title's wait recorded again for a list submitted again
//!   (`crate::host` `sync_list`), likewise. A title list with nothing
//!   recorded at all is not sent either. A list that ends a group at a
//!   value write is always sent.
//!
//! "Work" is anything that goes through Loom's hooks for work
//! (`loom::work`, `loom::dispatch`, `loom::layer`): every title command
//! that records anything but barriers, and the layer's work in the middle
//! of a list. A list where something else is recorded that is not one of
//! the barrier calls counted here (a legacy barrier of the title's, the
//! layer's own textures' transitions) is opaque: never dropped, and its
//! edges are unknown.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{FULL, Global, Texture};
use crate::host::HostList;

fn switch(name: &str) -> bool {
    let on = std::env::var(name).is_ok_and(|v| matches!(v.trim(), "1" | "on"));
    if on {
        tracing::info!("barriers: {name} on (barreras2)");
    }
    on
}

/// `LARP_BARRIER_CENSUS=1`.
pub(crate) fn census() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch("LARP_BARRIER_CENSUS"))
}

/// `LARP_BARRIER_DROP_COVERED=1`.
pub(crate) fn drop_covered() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch("LARP_BARRIER_DROP_COVERED"))
}

/// Whether lists' edges are followed (either switch).
#[inline]
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // (Loom's hooks are where work is seen: without them every list would look bare)
    *ON.get_or_init(|| (census() || drop_covered()) && super::loom::on())
}

/// Where a host barrier call into a title list comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Site {
    /// The title's barrier entries, as Loom buffered them (with an owed
    /// graphics-side wait).
    Title = 0,
    /// The title's barrier entries recorded at once (Loom not buffering).
    TitleNow,
    /// The title's wait for earlier work (`sync_wait`).
    Sync,
    /// A wait of the layer's own (`barriers::wait`), by kind.
    ClampAfter,
    ClampBefore,
    CopyBefore,
    CopyBetween,
    CopyAfter,
    /// The barrier held after ray-tracing builds (`rtpar`).
    RtHeld,
}
const SITES: usize = 9;
const SITE_NAMES: [&str; SITES] =
    ["title", "title_now", "sync", "clamp_after", "clamp_before", "copy_before", "copy_between", "copy_after", "rt_held"];

impl Site {
    pub(super) fn of_wait(wait: super::Wait) -> Site {
        use super::Wait;
        match wait {
            Wait::ClampAfter => Site::ClampAfter,
            Wait::ClampBefore => Site::ClampBefore,
            Wait::CopyBefore | Wait::BufferCopyBefore => Site::CopyBefore,
            Wait::CopyBetween => Site::CopyBetween,
            Wait::CopyAfter | Wait::BufferCopyAfter => Site::CopyAfter,
            #[cfg(feature = "diagnostics")]
            Wait::Dump => Site::CopyBefore,
        }
    }
}

/// Barrier calls with no work between them: the union of their global
/// barriers (up to [`MOST_GLOBALS`]) and how many texture barriers.
#[derive(Default, Clone)]
pub(crate) struct Run {
    globals: Vec<Global>,
    textures: u32,
    calls: u32,
    /// More globals than kept: covers nothing, covered by nothing.
    wide: bool,
}
const MOST_GLOBALS: usize = 16;

impl Run {
    fn add(&mut self, globals: &[Global], textures: usize) {
        self.calls += 1;
        self.textures += textures as u32;
        for g in globals {
            if !self.globals.contains(g) {
                if self.globals.len() == MOST_GLOBALS {
                    self.wide = true;
                } else {
                    self.globals.push(*g);
                }
            }
        }
    }

    /// `other`'s calls added (no work between).
    fn join(&mut self, other: &Run) {
        for g in &other.globals {
            if !self.globals.contains(g) {
                if self.globals.len() == MOST_GLOBALS {
                    self.wide = true;
                } else {
                    self.globals.push(*g);
                }
            }
        }
        self.textures += other.textures;
        self.calls += other.calls;
        self.wide |= other.wide;
    }

    fn clear(&mut self) {
        self.globals.clear();
        self.textures = 0;
        self.calls = 0;
        self.wide = false;
    }

    fn is_empty(&self) -> bool {
        self.calls == 0
    }

    /// Whether every global barrier of `self` is covered by one of
    /// `other`'s, `self` naming no texture: then, with no work between,
    /// `self` orders nothing `other` does not.
    fn covered_by(&self, other: &Run) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.textures == 0
            && !self.wide
            && !other.wide
            && self.globals.iter().all(|g| other.globals.iter().any(|o| o == g || o.subsumes(g)))
    }

    /// The FULL wait alone.
    fn full() -> Run {
        Run { globals: vec![FULL], textures: 0, calls: 1, wide: false }
    }
}

/// A host list's edges since it was opened.
#[derive(Default)]
struct Edges {
    /// Work recorded (see the module's notes).
    works: u32,
    /// Something recorded that is neither work nor a counted barrier call.
    opaque: bool,
    /// The barrier calls before the first work.
    head: Run,
    /// The barrier calls since the last work (all of them without work).
    tail: Run,
    /// The last barrier call's site, if no work came after it.
    last: Option<Site>,
}

/// What [`HostList`] keeps of its edges (`HostList::edges`).
#[derive(Default)]
pub(crate) struct OnList {
    e: Mutex<Edges>,
}

impl OnList {
    fn lock(&self) -> std::sync::MutexGuard<'_, Edges> {
        self.e.lock().unwrap_or_else(|e| e.into_inner())
    }
}

// Counters, summed over 30 s.
const C_CALLS: usize = 0; // + site
const C_BEHIND: usize = C_CALLS + SITES; // + site: recorded right behind another call
const C_PAIRS: usize = C_BEHIND + SITES; // + 3 most common pairs: title>copy_before, copy_after>title, other
const C_LISTS_EMPTY: usize = C_PAIRS + 3;
const C_LISTS_BARRIERS: usize = C_LISTS_EMPTY + 1;
const C_LISTS_FULL: usize = C_LISTS_BARRIERS + 1;
const C_LISTS_TEXTURES: usize = C_LISTS_FULL + 1;
const C_LISTS_WORK: usize = C_LISTS_TEXTURES + 1;
const C_LISTS_OPAQUE: usize = C_LISTS_WORK + 1;
const C_LISTS_RELEASED: usize = C_LISTS_OPAQUE + 1;
const C_SYNC_LISTS: usize = C_LISTS_RELEASED + 1;
const C_HEADS: usize = C_SYNC_LISTS + 1;
const C_TAILS: usize = C_HEADS + 1;
const C_DROP_BY_PREV: usize = C_TAILS + 1;
const C_DROP_BY_NEXT: usize = C_DROP_BY_PREV + 1;
const C_HEAD_COVERED: usize = C_DROP_BY_NEXT + 1;
const C_TAIL_COVERED: usize = C_HEAD_COVERED + 1;
const C_DROPPED: usize = C_TAIL_COVERED + 1;
const C_DROPPED_EMPTY: usize = C_DROPPED + 1;
const C_N: usize = C_DROPPED_EMPTY + 1;
static C: [AtomicU64; C_N] = [const { AtomicU64::new(0) }; C_N];

#[inline]
fn count(i: usize, n: u64) {
    C[i].fetch_add(n, Relaxed);
}

/// The list was opened: nothing recorded.
pub(crate) fn opened(list: &HostList) {
    if !on() {
        return;
    }
    *list.edges.lock() = Edges::default();
}

/// Work is about to be recorded into `list`.
#[inline]
pub(crate) fn work(list: &HostList) {
    if !on() {
        return;
    }
    let mut e = list.edges.lock();
    e.works += 1;
    e.tail.clear();
    e.last = None;
}

/// Something that is neither work nor a counted barrier call was recorded
/// into `list` (a legacy barrier of the title's).
pub(crate) fn opaque(list: &HostList) {
    if !on() {
        return;
    }
    list.edges.lock().opaque = true;
}

/// A barrier call of `globals` and `textures` from `site` was recorded into `list`.
pub(crate) fn called(list: &HostList, site: Site, globals: &[Global], textures: &[Texture]) {
    if !on() {
        return;
    }
    let mut e = list.edges.lock();
    if census() {
        count(C_CALLS + site as usize, 1);
        if let Some(before) = e.last {
            count(C_BEHIND + site as usize, 1);
            let pair = match (before, site) {
                (Site::Title, Site::CopyBefore) => 0,
                (Site::CopyAfter, Site::Title) => 1,
                _ => 2,
            };
            count(C_PAIRS + pair, 1);
        }
    }
    if e.works == 0 {
        e.head.add(globals, textures.len());
    }
    e.tail.add(globals, textures.len());
    e.last = Some(site);
}

/// One item of a submission's lists, as [`Sending`] sees it.
pub(crate) enum Item<'a> {
    /// A title host list about to be sent; whether it may be left out
    /// (it ends no group at a value write).
    Title(&'a HostList, bool),
    /// The layer's list with the title's wait alone (`sync_list`).
    Sync,
    /// Any other list of the layer's (preludes, checks, lists behind).
    Other,
}

/// What [`Sending::item`] says of an item.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Verdict {
    /// Send it.
    Send,
    /// Leave it out: every barrier it holds is covered by those that end the list before it.
    Drop,
}

/// A submission's walk over the lists it sends, in order (one per group
/// of an `ExecuteCommandLists` call; [`Sending::group_ends`] between).
#[derive(Default)]
pub(crate) struct Sending {
    /// The barrier calls the lists sent so far end with, since the last
    /// work (empty: work, an opaque list or a group's start).
    tail: Run,
    /// The last item sent, if it holds nothing but global barriers
    /// (droppable): its place in the submission's lists, its run and the
    /// run the lists before it ended with.
    last_bare: Option<(usize, Run, Run)>,
}

impl Sending {
    /// The item about to be sent at place `at` of the submission's lists.
    /// `Drop`: leave it out. Otherwise, if the place given back is
    /// `Some`, the list sent before it at that place is to be left out
    /// (its barriers are covered by this one's head).
    pub(crate) fn item(&mut self, item: Item<'_>, at: usize) -> (Verdict, Option<usize>) {
        if !on() {
            return (Verdict::Send, None);
        }
        // (head, tail, works, opaque) of the item
        let mut may_drop = true;
        let (head, tail, works, opaque) = match item {
            Item::Title(list, droppable) => {
                may_drop = droppable;
                let e = list.edges.lock();
                if census() {
                    let kind = if e.opaque {
                        C_LISTS_OPAQUE
                    } else if e.works > 0 {
                        C_LISTS_WORK
                    } else if e.head.is_empty() {
                        C_LISTS_EMPTY
                    } else if e.head.textures > 0 {
                        C_LISTS_TEXTURES
                    } else if e.head.globals == [FULL] {
                        C_LISTS_FULL
                    } else {
                        C_LISTS_BARRIERS
                    };
                    count(kind, 1);
                    if e.works > 0 && !e.opaque {
                        count(C_HEADS, u64::from(!e.head.is_empty()));
                        count(C_TAILS, u64::from(!e.tail.is_empty()));
                    }
                }
                (e.head.clone(), e.tail.clone(), e.works, e.opaque)
            }
            Item::Sync => {
                if census() {
                    count(C_SYNC_LISTS, 1);
                }
                (Run::full(), Run::full(), 0, false)
            }
            Item::Other => {
                self.tail.clear();
                self.last_bare = None;
                return (Verdict::Send, None);
            }
        };
        if opaque {
            self.tail.clear();
            self.last_bare = None;
            return (Verdict::Send, None);
        }
        if works == 0 && head.is_empty() {
            // An empty list: nothing between its neighbours; not sent.
            if drop_covered() && may_drop {
                count(C_DROPPED_EMPTY, 1);
                return (Verdict::Drop, None);
            }
            return (Verdict::Send, None);
        }
        let bare = works == 0 && head.textures == 0 && may_drop;
        // Covered by what the lists before end with.
        if head.covered_by(&self.tail) {
            if bare {
                count(C_DROP_BY_PREV, 1);
                if drop_covered() {
                    count(C_DROPPED, 1);
                    return (Verdict::Drop, None);
                }
            } else {
                count(C_HEAD_COVERED, 1);
            }
        }
        // A bare list right before, covered by this one's head: left out.
        let mut drop_before = None;
        match self.last_bare.take() {
            Some((before, run, under)) if run.covered_by(&head) => {
                count(C_DROP_BY_NEXT, 1);
                if drop_covered() {
                    count(C_DROPPED, 1);
                    drop_before = Some(before);
                    // (what ended the lists before it is what ends them now)
                    self.tail = under;
                }
            }
            _ => {
                if self.tail.covered_by(&head) {
                    count(C_TAIL_COVERED, 1);
                }
            }
        }
        if works > 0 {
            self.tail = tail;
        } else {
            // (barriers only: they add to the run of the lists before)
            let under = self.tail.clone();
            self.tail.join(&head);
            if bare {
                // (in the place of the one left out, if one was)
                self.last_bare = Some((drop_before.unwrap_or(at), head, under));
            }
        }
        (Verdict::Send, drop_before)
    }

    /// A title list not run (given back): nothing.
    pub(crate) fn released(&mut self) {
        if census() {
            count(C_LISTS_RELEASED, 1);
        }
    }

    /// The group of lists of one `ExecuteCommandLists` call ends here.
    pub(crate) fn group_ends(&mut self) {
        self.tail.clear();
        self.last_bare = None;
    }
}

/// Once a second with the frames since (Loom's line): every 30 s while the
/// census is on, the counts per frame.
pub(crate) fn second(frames: f64) {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    static FRAMES: Mutex<f64> = Mutex::new(0.0);
    if !census() {
        return;
    }
    let total = {
        let mut f = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
        *f += frames;
        *f
    };
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let t = last.get_or_insert_with(std::time::Instant::now);
        if t.elapsed() < std::time::Duration::from_secs(30) {
            return;
        }
        *t = std::time::Instant::now();
    }
    *FRAMES.lock().unwrap_or_else(|e| e.into_inner()) = 0.0;
    let per = |i: usize| C[i].swap(0, Relaxed) as f64 / total.max(1.0);
    let mut sites = String::new();
    let mut behind = String::new();
    let (mut all, mut all_behind) = (0.0, 0.0);
    for (i, name) in SITE_NAMES.iter().enumerate() {
        let (n, b) = (per(C_CALLS + i), per(C_BEHIND + i));
        all += n;
        all_behind += b;
        sites.push_str(&format!(" {name}={n:.1}"));
        behind.push_str(&format!(" {name}={b:.1}"));
    }
    let pairs = [per(C_PAIRS), per(C_PAIRS + 1), per(C_PAIRS + 2)];
    let lists = [
        per(C_LISTS_WORK),
        per(C_LISTS_EMPTY),
        per(C_LISTS_FULL),
        per(C_LISTS_BARRIERS),
        per(C_LISTS_TEXTURES),
        per(C_LISTS_OPAQUE),
        per(C_LISTS_RELEASED),
        per(C_SYNC_LISTS),
    ];
    let edges = [per(C_HEADS), per(C_TAILS)];
    let covered = [
        per(C_DROP_BY_PREV),
        per(C_DROP_BY_NEXT),
        per(C_HEAD_COVERED),
        per(C_TAIL_COVERED),
        per(C_DROPPED),
        per(C_DROPPED_EMPTY),
    ];
    tracing::info!(
        frames = format_args!("{total:.0}"),
        "barriers census per frame (barreras2): calls {all:.1} by site:{sites}; right behind another {all_behind:.1}:{behind}; pairs title>copy_before {:.1} copy_after>title {:.1} other {:.1}; lists: work {:.1} empty {:.1} full-only {:.1} globals-only {:.1} with-textures {:.1} opaque {:.1} released {:.1} sync-lists {:.1}; work lists with a head {:.1}, with a tail {:.1}; covered: barrier-only by the list before {:.1}, by the list after {:.1}, heads of work lists {:.1}, tails of work lists {:.1}; dropped {:.1}, empty lists dropped {:.1}",
        pairs[0], pairs[1], pairs[2],
        lists[0], lists[1], lists[2], lists[3], lists[4], lists[5], lists[6], lists[7],
        edges[0], edges[1],
        covered[0], covered[1], covered[2], covered[3], covered[4], covered[5],
    );
}

#[cfg(test)]
mod tests {
    use super::super::{ACCESS_COMMON, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, SYNC_ALL, SYNC_COMPUTE_SHADING};
    use super::*;

    fn run(globals: &[Global], textures: usize) -> Run {
        let mut r = Run::default();
        r.add(globals, textures);
        r
    }

    const UAV: Global = Global {
        sync: [SYNC_COMPUTE_SHADING, SYNC_COMPUTE_SHADING],
        access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE],
    };

    #[test]
    fn full_covers_a_compute_wait_and_not_the_reverse() {
        assert!(run(&[UAV], 0).covered_by(&Run::full()));
        assert!(!Run::full().covered_by(&run(&[UAV], 0)));
        assert!(run(&[FULL], 0).covered_by(&Run::full()));
    }

    #[test]
    fn textures_and_empty_runs_cover_nothing_dropped() {
        // A run naming a texture is never covered (a layout change is not a global's).
        assert!(!run(&[UAV], 1).covered_by(&Run::full()));
        assert!(!Run::default().covered_by(&Run::full()));
        assert!(!run(&[UAV], 0).covered_by(&Run::default()));
        // A render-target access before is not COMMON's.
        let rt = Global { sync: [SYNC_ALL, SYNC_ALL], access: [0x8, ACCESS_COMMON] };
        assert!(!run(&[rt], 0).covered_by(&Run::full()));
    }

    #[test]
    fn other_lists_reset_the_walk() {
        let mut s = Sending::default();
        assert_eq!(s.item(Item::Other, 0), (Verdict::Send, None));
        assert!(s.tail.is_empty());
        s.group_ends();
        assert!(s.last_bare.is_none());
    }
}

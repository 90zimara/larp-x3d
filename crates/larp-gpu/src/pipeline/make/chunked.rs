//! The pipeline maker's side of the pipeline chunks (`super::super::chunks`,
//! `LARP_CHUNKS=1`): pipelines queued ahead of their first draw by place,
//! the use counters, and the release of host pipelines out of range. From the
//! pipeline chunks package (larp v2.1.3 based, 2026-12-07), given by the owner.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use super::{
    AVAILABLE, FAR, HOLD, KEPT_FOR_DRAWS, LISTED_QUEUED, MAKING, NEAR, NOT_QUEUED, Pending, QUEUE, QUEUED, REQUESTED,
    WAITING, entry_name, say_drained, workers,
};
use crate::pipeline::chunks;
use crate::pipeline::host::HostPipeline;

/// A pipeline's host pipeline once made: set once, and taken back only by
/// [`release_idle`], whose dropping waits ([`GRAVE`]) past every draw that
/// could still hold what `ready` gave it. (The host list keeps its own
/// reference to the host objects it records with, `draw::bind`.)
pub(super) struct Made(AtomicPtr<Option<HostPipeline>>);

impl Made {
    pub(super) const fn new() -> Made {
        Made(AtomicPtr::new(std::ptr::null_mut()))
    }

    pub(super) fn get(&self) -> Option<&Option<HostPipeline>> {
        let p = self.0.load(Ordering::Acquire);
        // SAFETY: set from a leaked box and freed only after `GRAVE`'s delay.
        (!p.is_null()).then(|| unsafe { &*p })
    }

    /// Sets it if it is not set (as `OnceLock::set`).
    pub(super) fn set(&self, v: Option<HostPipeline>) {
        let b = Box::into_raw(Box::new(v));
        if self
            .0
            .compare_exchange(std::ptr::null_mut(), b, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            // SAFETY: ours, never shared.
            drop(unsafe { Box::from_raw(b) });
        }
    }

    fn take(&self) -> Option<Box<Option<HostPipeline>>> {
        let p = self.0.swap(std::ptr::null_mut(), Ordering::AcqRel);
        // SAFETY: the box `set` leaked, taken out once by the swap.
        (!p.is_null()).then(|| unsafe { Box::from_raw(p) })
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        drop(self.take());
    }
}

/// A pipeline's use, for the chunks: the last frame a draw or dispatch asked
/// for it and in how many frames one did; times released out of range and
/// whether the next ask after a release is still to be counted; its
/// shaders' names, worked out once.
#[derive(Default)]
pub(super) struct Use {
    last_used: AtomicU64Max,
    frames_used: AtomicU64,
    released: AtomicU64,
    back: AtomicBool,
    /// Released under memory pressure (`chunks::pressure`): its next ask
    /// waits for it to be made again from its blob instead of skipping the draw.
    pressed: AtomicBool,
    name: OnceLock<String>,
}

/// An `AtomicU64` that starts at `u64::MAX` (never used).
struct AtomicU64Max(AtomicU64);

impl Default for AtomicU64Max {
    fn default() -> Self {
        AtomicU64Max(AtomicU64::new(u64::MAX))
    }
}

/// At every ask (`make::ready`), while the chunks or their lists are on: the
/// use counters (one load a draw, a swap when the frame changed), a place
/// learned again after an idle gap, and the first ask after a release.
#[inline]
pub(super) fn used(p: &Pending, frame: u64) {
    if !chunks::COUNTING.load(Ordering::Relaxed) {
        return;
    }
    let u = &p.chunk;
    if u.last_used.0.load(Ordering::Relaxed) != frame {
        let prev = u.last_used.0.swap(frame, Ordering::Relaxed);
        if prev != frame {
            u.frames_used.fetch_add(1, Ordering::Relaxed);
            // Used again after a while: maybe somewhere else (the chunks learn every place).
            if prev != u64::MAX && frame.saturating_sub(prev) >= chunks::AGAIN_FRAMES {
                chunks::note_again(&p.key);
            }
        }
    }
    if u.back.load(Ordering::Relaxed) && u.back.swap(false, Ordering::Relaxed) {
        let made = p.made.get().is_some();
        let pressed = u.pressed.load(Ordering::Relaxed);
        if pressed {
            chunks::pressure::asked_again(made);
            if made {
                u.pressed.store(false, Ordering::Relaxed);
            }
        }
        chunks::note_back(&p.key, made, pressed);
    }
}

/// Whether `p`, released under memory pressure and not made again yet, is
/// to be waited for at its ask (`make::ready`) rather than its draw skipped.
#[inline]
pub(super) fn waits_back(p: &Pending) -> bool {
    p.chunk.pressed.load(Ordering::Relaxed)
}

/// The ask that waited for `p` ([`waits_back`]) is through, `waited` long.
pub(super) fn back_waited(p: &Pending, waited: std::time::Duration) {
    let made = matches!(p.made.get(), Some(Some(_)));
    if made {
        p.chunk.pressed.store(false, Ordering::Relaxed);
    }
    chunks::pressure::waited(waited, made, &p.key, p.name());
}

/// A draw or dispatch asked for `p` the first time in the run (`make::ready`).
pub(super) fn first_ask(p: &Arc<Pending>) {
    if !chunks::COUNTING.load(Ordering::Relaxed) {
        return;
    }
    ASKED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(p.clone());
    chunks::note(&p.key, p.made.get().is_some());
}

/// Makes `p` (a worker, or a title thread that waits: `here`), and says a
/// making of 100 ms or more while the chunks or their lists are on.
pub(super) fn timed_make(p: &Pending, here: bool) {
    let began = Instant::now();
    p.make();
    let ms = began.elapsed().as_secs_f64() * 1e3;
    if ms >= 100.0 && chunks::COUNTING.load(Ordering::Relaxed) {
        let asked = p.asked.load(Ordering::Relaxed) != u64::MAX;
        tracing::info!(
            ms = format_args!("{ms:.1}"),
            on_title_thread = here,
            asked,
            key = %p.key,
            shaders = ?p.shaders,
            "pipelines: a making took long"
        );
        chunks::slow(ms, here, &p.key, p.name());
    }
}

/// The pipeline chunks start (`chunks::install`): the workers run.
pub(crate) fn chunks_take_over() -> bool {
    workers()
}

/// Whether the list of earlier runs is queued (`make::listed`): the title's
/// pipelines all stand in `SHARED`.
pub(crate) fn listed_queued() -> bool {
    LISTED_QUEUED.load(Ordering::Relaxed)
}

/// Whether the title is still held at its menu (`make::holding_input`).
pub(crate) fn holding() -> bool {
    HOLD.load(Ordering::Relaxed)
}

/// The pipeline with `key`, if the title or the list made one.
fn lookup(key: &str) -> Option<Arc<Pending>> {
    super::SHARED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()?
        .get(key)
        .cloned()
}

/// Workers making a pipeline ahead of its first draw now (`Queue::pop`).
pub(super) static AHEAD_BUSY: AtomicU64 = AtomicU64::new(0);
/// At most this many workers make pipelines of the near ring at once; the
/// far ring gets one, and only while no draw asks for one.
pub(super) const AHEAD_NEAR_WORKERS: u64 = 2;
pub(super) const AHEAD_FAR_WORKERS: u64 = 1;

/// Title asks under way: title threads waiting for a pipeline or making one
/// ([`TitleWait`]), and workers making one a draw asked for (`Queue::pop`).
/// Nothing is made ahead while one is: ahead makes share the driver with
/// them (2026-12-08, Atlas on: two blob loads of 7.3 s, one on a title
/// thread, beside a compile; without the Atlas no blob load over 0.2 s).
pub(super) static TITLE_WANTS: AtomicU64 = AtomicU64::new(0);
/// The title's waits for a pipeline being made: how many, their total and
/// the longest, in µs (the chunks' report).
static TITLE_WAITED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// A title thread waits for a pipeline (`make::ready`), timed and counted in
/// [`TITLE_WANTS`] while it lives.
pub(super) struct TitleWait(Instant);

impl TitleWait {
    pub(super) fn new() -> TitleWait {
        TITLE_WANTS.fetch_add(1, Ordering::Relaxed);
        TitleWait(Instant::now())
    }
}

impl Drop for TitleWait {
    fn drop(&mut self) {
        let us = self.0.elapsed().as_micros() as u64;
        TITLE_WAITED[0].fetch_add(1, Ordering::Relaxed);
        TITLE_WAITED[1].fetch_add(us, Ordering::Relaxed);
        TITLE_WAITED[2].fetch_max(us, Ordering::Relaxed);
        title_done();
    }
}

/// One title ask of [`TITLE_WANTS`] ended: the last wakes the workers held
/// back from ahead work (and from background work, `LARP_DEFER_UNUSED_COMPUTE`).
pub(super) fn title_done() {
    if TITLE_WANTS.fetch_sub(1, Ordering::Relaxed) == 1 && (chunks::on() || super::defer_unused()) {
        // Under the queue's lock: a worker between `pop` and its wait sees the count or the call.
        drop(QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
        AVAILABLE.notify_all();
    }
}

/// Title asks under way now ([`TITLE_WANTS`]).
pub(crate) fn title_wants() -> u64 {
    TITLE_WANTS.load(Ordering::Relaxed)
}

/// The title's waits for pipelines being made so far: how many, total ms, longest ms.
pub(crate) fn title_waited() -> (u64, f64, f64) {
    let ms = |i: usize| TITLE_WAITED[i].load(Ordering::Relaxed) as f64 / 1e3;
    (TITLE_WAITED[0].load(Ordering::Relaxed), ms(1), ms(2))
}

/// What [`ahead`] did with a key.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Ahead {
    /// Queued (or being made) ahead: kept once made.
    Queued,
    /// Made already, or not to be made (no shaders, skipped).
    Made,
    /// No pipeline of the title's with this key.
    Unknown,
    /// Its blob is not known to be on disk: a compile from scratch, which
    /// holds the driver for seconds (left to its first draw).
    NoBlob,
}

/// Hands the pipeline with `key` to the workers ahead of its first draw
/// (`chunks`), kept once made (marked used: not made for its blob alone and
/// released, `Pending::make`); `near` for the near ring. Not counted in
/// `WAITING`: the title's wait for all its pipelines (`wait_until_all_made`)
/// and the watchdog's feeding do not wait for these. Only one whose blob is
/// on disk: listed (a whole precompile made every listed one's,
/// `precompile::covers_all`, a used-only one the used ones'), or made in this run.
pub(crate) fn ahead(key: &str, near: bool) -> Ahead {
    let Some(p) = lookup(key) else { return Ahead::Unknown };
    if p.made.get().is_some()
        || p.shaders.is_empty()
        || crate::pipeline::skipped_shader(&p.shaders).is_some()
    {
        return Ahead::Made;
    }
    let listed = p.listed.load(Ordering::Relaxed)
        && (crate::pipeline::precompile::covers_all() || super::used_before(key));
    if !listed && !p.warmed.load(Ordering::Relaxed) {
        return Ahead::NoBlob;
    }
    p.used.store(true, Ordering::Relaxed);
    if !workers() {
        return Ahead::Made;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let priority = if near { NEAR } else { FAR };
    let prev = p.queue_state.load(Ordering::Relaxed);
    // Asked for and being made: the title's, not ahead (never dropped, it would hold the budget).
    if prev >= REQUESTED && p.asked.load(Ordering::Relaxed) != u64::MAX {
        return Ahead::Made;
    }
    // Being made, or ahead at this priority already: kept when made.
    if prev >= priority {
        return Ahead::Queued;
    }
    // A listed one (`QUEUED`, counted in `WAITING`) waits behind every other
    // listed one (in the package's runs 10k Atlas keys sat there unmade while
    // the player drove past): it moves up among those made ahead, and out of
    // `WAITING` as those are.
    queue.push(&p, priority);
    if prev == QUEUED && WAITING.fetch_sub(1, Ordering::Relaxed) == 1 {
        say_drained();
    }
    AVAILABLE.notify_one();
    Ahead::Queued
}

/// Drops a pipeline handed over by [`ahead`] that no draw has asked for
/// (the chunks, once it is out of range): off the queue if not made yet,
/// released (through [`GRAVE`]) if made. Whether it was dropped.
pub(crate) fn drop_ahead(key: &str) -> bool {
    let Some(p) = lookup(key) else { return false };
    if p.computes() {
        return false;
    }
    let taken = {
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if p.asked.load(Ordering::Relaxed) != u64::MAX {
            return false;
        }
        match p.queue_state.load(Ordering::Relaxed) {
            NEAR | FAR => {
                // Still queued: `Queue::pop` passes it over.
                p.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
                return true;
            }
            MAKING if matches!(p.made.get(), Some(Some(_))) => {
                let taken = p.made.take();
                p.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
                taken
            }
            _ => return false,
        }
    };
    let Some(taken) = taken else { return false };
    KEPT_FOR_DRAWS.fetch_sub(1, Ordering::Relaxed);
    GRAVE.lock().unwrap_or_else(|e| e.into_inner()).push_back((crate::frame::current(), Graved(taken)));
    true
}

/// Pipelines a draw or dispatch has asked for, in the order first asked
/// ([`first_ask`]): what the chunks count and release.
static ASKED: Mutex<Vec<Arc<Pending>>> = Mutex::new(Vec::new());

/// Host pipelines released out of range, with the frame of their release:
/// dropped (through `crate::host::retire`) once [`GRAVE_FRAMES`] have
/// begun since, past any draw that took one from `ready` before.
static GRAVE: Mutex<VecDeque<(u64, Graved)>> = Mutex::new(VecDeque::new());
const GRAVE_FRAMES: u64 = 300;

struct Graved(#[allow(dead_code)] Box<Option<HostPipeline>>);
// SAFETY: D3D12 objects are free-threaded (as `Pending`'s).
unsafe impl Send for Graved {}

impl Pending {
    /// Its shaders' names (`PS_<name>_Wrapped`, else stage and hash), joined.
    fn name(&self) -> &str {
        self.chunk.name.get_or_init(|| {
            let names: Vec<String> = self
                .shaders
                .iter()
                .map(|s| {
                    entry_name(&s.container)
                        .map_or_else(|| format!("{} {}", s.stage, s.hash), str::to_owned)
                })
                .collect();
            let mut name = names.join(" + ");
            if self.base.is_some() {
                name.push_str(" (quad mask)");
            }
            name
        })
    }
}

/// One asked pipeline's use, for the chunks' lists.
pub(crate) struct Usage {
    pub(crate) key: String,
    pub(crate) name: String,
    pub(crate) compute: bool,
    pub(crate) frames_used: u64,
    pub(crate) first: u64,
    pub(crate) last: u64,
    pub(crate) held: bool,
    pub(crate) released: u64,
}

/// Every asked pipeline's use so far.
pub(crate) fn usage() -> Vec<Usage> {
    let asked: Vec<Arc<Pending>> = ASKED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    asked
        .iter()
        .map(|p| Usage {
            key: p.key.clone(),
            name: p.name().to_owned(),
            compute: p.computes(),
            frames_used: p.chunk.frames_used.load(Ordering::Relaxed),
            first: p.asked.load(Ordering::Relaxed),
            last: p.chunk.last_used.0.load(Ordering::Relaxed),
            held: matches!(p.made.get(), Some(Some(_))),
            released: p.chunk.released.load(Ordering::Relaxed),
        })
        .collect()
}

/// A window's counts ([`window`]).
#[derive(Default)]
pub(crate) struct Window {
    /// Asked pipelines held made: graphics, compute.
    pub(crate) held: [u64; 2],
    /// Pipelines used in the window at all, in 95 % or more of its frames,
    /// in half or more.
    pub(crate) used: u64,
    pub(crate) always: u64,
    pub(crate) half: u64,
    pub(crate) asked: u64,
}

/// Counts over the window since the last call (`frames` long), with `prev`
/// each pipeline's frames used at that call (by address).
pub(crate) fn window(prev: &mut HashMap<usize, u64>, frames: u64) -> Window {
    let asked: Vec<Arc<Pending>> = ASKED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut w = Window {
        asked: asked.len() as u64,
        ..Window::default()
    };
    for p in &asked {
        if matches!(p.made.get(), Some(Some(_))) {
            w.held[usize::from(p.computes())] += 1;
        }
        let now = p.chunk.frames_used.load(Ordering::Relaxed);
        let before = prev.insert(Arc::as_ptr(p) as usize, now).unwrap_or(0);
        let n = now.saturating_sub(before);
        if n == 0 || frames == 0 {
            continue;
        }
        w.used += 1;
        if n * 100 >= frames * 95 {
            w.always += 1;
        }
        if n * 2 >= frames {
            w.half += 1;
        }
    }
    w
}

/// Releases the host pipelines of graphics pipelines asked for and idle
/// for `idle_frames` or more that `keep` does not keep (by key, frames
/// used, first frame asked): each stands as not queued again, and its next
/// ask makes it again from its blob, as at a first use (or the chunks make
/// it ahead when the player comes back). Never compute pipelines, nor
/// those whose loss would last (`Pending::lasting`). Returns the keys.
pub(crate) fn release_idle(
    keep: &mut dyn FnMut(&str, u64, u64) -> bool,
    idle_frames: u64,
) -> Vec<String> {
    let frame = crate::frame::current();
    bury(frame);
    let asked: Vec<Arc<Pending>> = ASKED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut released = Vec::new();
    for p in &asked {
        if !matches!(p.made.get(), Some(Some(_))) || p.computes() || p.lasting() {
            continue;
        }
        let last = p.chunk.last_used.0.load(Ordering::Relaxed);
        if last == u64::MAX || frame.saturating_sub(last) < idle_frames {
            continue;
        }
        if keep(
            &p.key,
            p.chunk.frames_used.load(Ordering::Relaxed),
            p.asked.load(Ordering::Relaxed),
        ) {
            continue;
        }
        if take_back(p, frame) {
            released.push(p.key.clone());
        }
    }
    released
}

/// Takes `p`'s host pipeline back (made and kept: `MAKING`, no worker or
/// title thread has it) into [`GRAVE`]: it stands as not queued again and
/// its next ask makes it again from its blob. Whether it was taken.
fn take_back(p: &Pending, frame: u64) -> bool {
    let taken = {
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        // Made and kept stands as MAKING (no worker or title thread has it then).
        if p.queue_state.load(Ordering::Relaxed) != MAKING {
            return false;
        }
        let taken = p.made.take();
        p.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
        p.chunk.back.store(true, Ordering::Relaxed);
        // Made once: its blob is on disk now ([`ahead`] may make it again).
        p.warmed.store(true, Ordering::Relaxed);
        taken
    };
    let Some(taken) = taken else { return false };
    p.chunk.released.fetch_add(1, Ordering::Relaxed);
    KEPT_FOR_DRAWS.fetch_sub(1, Ordering::Relaxed);
    GRAVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push_back((frame, Graved(taken)));
    true
}

/// The candidates [`release_oldest`] takes: of `cands` (the frame each was
/// last used in, and whether it is kept), the indices of those not kept and
/// last used in frame `cutoff` or before, oldest first, at most `max`.
pub(crate) fn pick_oldest(cands: &[(u64, bool)], cutoff: u64, max: usize) -> Vec<usize> {
    let mut picked: Vec<usize> = (0..cands.len())
        .filter(|&i| {
            let (last, kept) = cands[i];
            !kept && last != u64::MAX && last <= cutoff
        })
        .collect();
    picked.sort_by_key(|&i| cands[i].0);
    picked.truncate(max);
    picked
}

/// The release under memory pressure (`chunks::pressure`): the host
/// pipelines of graphics pipelines last used in frame `cutoff` or before
/// that `keep` does not keep (by key), oldest first, at most `max`, taken
/// back as [`release_idle`] does. Never compute pipelines, those whose loss
/// would last, nor quad mask variants (one not made is drawn whole with its
/// base, which shows). Each is marked so that its next ask waits for it to be
/// made again from its blob instead of skipping its draw ([`waits_back`]).
pub(crate) fn release_oldest(keep: &mut dyn FnMut(&str) -> bool, cutoff: u64, max: usize) -> Vec<String> {
    let frame = crate::frame::current();
    bury(frame);
    let asked: Vec<Arc<Pending>> = ASKED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let idle: Vec<&Arc<Pending>> = asked
        .iter()
        .filter(|p| {
            let last = p.chunk.last_used.0.load(Ordering::Relaxed);
            matches!(p.made.get(), Some(Some(_)))
                && !p.computes()
                && !p.lasting()
                && p.base.is_none()
                && last != u64::MAX
                && last <= cutoff
        })
        .collect();
    let cands: Vec<(u64, bool)> =
        idle.iter().map(|p| (p.chunk.last_used.0.load(Ordering::Relaxed), keep(&p.key))).collect();
    let mut released = Vec::new();
    for i in pick_oldest(&cands, cutoff, max) {
        let p = idle[i];
        // Marked before it is taken: an ask between the two finds it made
        // or waits, never skips.
        p.chunk.pressed.store(true, Ordering::Relaxed);
        if take_back(p, frame) {
            released.push(p.key.clone());
        } else {
            p.chunk.pressed.store(false, Ordering::Relaxed);
        }
    }
    released
}

/// Graphics pipelines a draw asked for whose host pipeline is held made now
/// (`chunks::cap`, `LARP_PIPELINES_CAP`): what the cap bounds.
pub(crate) fn held_for_draws() -> usize {
    let asked: Vec<Arc<Pending>> = ASKED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    asked.iter().filter(|p| !p.computes() && matches!(p.made.get(), Some(Some(_)))).count()
}

/// Drops the released host pipelines [`GRAVE_FRAMES`] old (frame `now`).
fn bury(now: u64) {
    let mut grave = GRAVE.lock().unwrap_or_else(|e| e.into_inner());
    while grave
        .front()
        .is_some_and(|(at, _)| now.saturating_sub(*at) >= GRAVE_FRAMES)
    {
        if let Some((_, g)) = grave.pop_front() {
            crate::host::retire(g);
        }
    }
}

/// Released host pipelines not dropped yet ([`GRAVE`]).
pub(crate) fn graved() -> usize {
    GRAVE.lock().unwrap_or_else(|e| e.into_inner()).len()
}

#[cfg(test)]
mod tests {
    use super::super::{QUEUED, Queue, REQUESTED};
    use super::*;

    fn pending() -> Arc<Pending> {
        Arc::new(Pending::new(Vec::new(), None))
    }

    /// Asked for first; then the near ring with two workers at most making
    /// ahead, the far ring only while none does; then the queued.
    #[test]
    fn the_workers_take_ahead_ones_at_their_limits() {
        let mut q = Queue::new();
        let [r, n1, n2, n3, f, queued] = std::array::from_fn(|_| pending());
        q.push(&queued, QUEUED);
        q.push(&f, FAR);
        for n in [&n1, &n2, &n3] {
            q.push(n, NEAR);
        }
        q.push(&r, REQUESTED);
        AHEAD_BUSY.store(0, Ordering::Relaxed);
        let mut next = || q.pop(0).map(|(p, ahead, _)| (Arc::as_ptr(&p), ahead));
        assert_eq!(next(), Some((Arc::as_ptr(&r), false)));
        // (Its make ended: ahead work goes on.)
        TITLE_WANTS.store(0, Ordering::Relaxed);
        assert_eq!(next(), Some((Arc::as_ptr(&n1), true)));
        assert_eq!(
            next(),
            Some((Arc::as_ptr(&n2), true)),
            "a second worker on the near ring"
        );
        assert_eq!(
            next(),
            Some((Arc::as_ptr(&queued), false)),
            "two make ahead: the queued go on"
        );
        assert_eq!(
            next(),
            None,
            "the rest wait for a worker making ahead to finish"
        );
        AHEAD_BUSY.store(1, Ordering::Relaxed);
        assert_eq!(next(), Some((Arc::as_ptr(&n3), true)));
        AHEAD_BUSY.store(1, Ordering::Relaxed);
        assert_eq!(next(), None, "the far ring only while none makes ahead");
        AHEAD_BUSY.store(0, Ordering::Relaxed);
        assert_eq!(next(), Some((Arc::as_ptr(&f), true)));
        AHEAD_BUSY.store(0, Ordering::Relaxed);
    }

    /// Nothing ahead while the title waits for a make or a worker makes one
    /// it asked for; the queued go on.
    #[test]
    fn ahead_work_waits_while_the_title_wants_a_make() {
        let mut q = Queue::new();
        let [r, n, queued] = std::array::from_fn(|_| pending());
        q.push(&n, NEAR);
        q.push(&queued, QUEUED);
        q.push(&r, REQUESTED);
        AHEAD_BUSY.store(0, Ordering::Relaxed);
        TITLE_WANTS.store(0, Ordering::Relaxed);
        let mut next = || q.pop(0).map(|(p, ahead, title)| (Arc::as_ptr(&p), ahead, title));
        assert_eq!(next(), Some((Arc::as_ptr(&r), false, true)), "asked for: counted as the title's");
        assert_eq!(TITLE_WANTS.load(Ordering::Relaxed), 1);
        assert_eq!(next(), Some((Arc::as_ptr(&queued), false, false)), "the near ring waits");
        assert_eq!(next(), None);
        TITLE_WANTS.store(0, Ordering::Relaxed);
        assert_eq!(next(), Some((Arc::as_ptr(&n), true, false)));
        AHEAD_BUSY.store(0, Ordering::Relaxed);
    }

    /// One queued ahead is not in `WAITING`: asked for, it enters as a new one.
    #[test]
    fn an_ask_counts_an_ahead_one_as_new() {
        let mut q = Queue::new();
        let [a, b, c] = std::array::from_fn(|_| pending());
        assert_eq!(q.push(&a, NEAR), Some(true));
        assert_eq!(q.push(&a, REQUESTED), Some(true));
        assert_eq!(q.push(&b, QUEUED), Some(true));
        assert_eq!(q.push(&b, REQUESTED), Some(false), "counted when queued");
        assert_eq!(q.push(&b, NEAR), None, "never lowered");
        c.queue_state.store(MAKING, Ordering::Relaxed);
        assert_eq!(q.push(&c, REQUESTED), None);
        assert_eq!(q.push(&c, NEAR), None);
    }

    #[test]
    fn the_pressure_release_takes_the_oldest_unkept_first_in_a_batch() {
        // (last used frame, kept)
        let cands = [(500, false), (100, false), (300, true), (200, false), (u64::MAX, false), (900, false)];
        assert_eq!(pick_oldest(&cands, 600, 10), vec![1, 3, 0], "oldest first; kept, never used and too recent left");
        assert_eq!(pick_oldest(&cands, 600, 2), vec![1, 3], "at most the batch");
        assert_eq!(pick_oldest(&cands, 600, 0), Vec::<usize>::new());
        assert_eq!(pick_oldest(&cands, 50, 10), Vec::<usize>::new(), "nothing idle long enough");
        assert_eq!(pick_oldest(&cands, 1000, 10), vec![1, 3, 0, 5]);
    }

    #[test]
    fn made_is_set_once_and_taken_back() {
        let m = Made::new();
        assert!(m.get().is_none());
        m.set(None);
        assert!(matches!(m.get(), Some(None)));
        m.set(None);
        assert!(m.take().is_some());
        assert!(m.get().is_none());
        assert!(m.take().is_none());
    }
}

//! Host pipelines are made by workers, from the start on: every pipeline
//! the list of an earlier run names that an earlier run drew with ([`warm`];
//! `LARP_WARM=all`: every one) ([`listed`], `super::created`) and
//! every one the title creates is queued at once, and the title is kept at
//! its menu until the queue is empty ([`holding_input`]), with the count
//! across the top of the picture ([`progress`]). Translating a shader and
//! the host driver's compile take from milliseconds to seconds each, and
//! the title draws with any of its 84,000 pipelines with no word before:
//! made at the first draw, each held the title's thread for its making
//! (one run: 1,050 first uses in 19 minutes of driving, 809 made by
//! title threads).
//!
//! A draw or dispatch whose pipeline is still not made (a first run has no
//! list, and the title creates its second batch 23 s before its world)
//! asks for it ahead of the queue and waits ([`ready`]).
//!
//! A graphics pipeline made before any draw asked for it is released as
//! soon as it is made ([`Pending::make`]): what its making leaves is its
//! cached blob on disk (`super::blobs`), compiled if the host had none or
//! refused the one it had, and the first draw with it makes it again from
//! that blob, in milliseconds, on the thread that asks ([`claim`]). Kept
//! alive, each of the 95,000 held its own cache of the driver's code and
//! its SPIR-V in the host's memory for the whole run (11.7 GB resident in
//! one run, the size of the blobs on disk), for the few thousand a
//! session draws with.
//!
//! A compute pipeline is kept from its making on, as the title holds its
//! own: it creates each of its few thousand before its world. They are the
//! slowest to make again from a blob, a thread that dispatches with one not
//! made makes it itself, and a dispatch dropped meanwhile loses what later
//! passes and frames read ([`Pending::lasting`]).

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Shader;
use super::host::{GraphicsState, HostPipeline};

/// The pipeline chunks' side of the maker (`super::chunks`, `LARP_CHUNKS`).
mod chunked;
/// `LARP_MESH_WARM`: mesh pipelines made in play drawn with once on their worker.
mod meshwarm;
pub(super) use chunked::{
    Ahead, ahead, chunks_take_over, drop_ahead, graved, held_for_draws, holding, listed_queued, release_idle, release_oldest,
    title_waited, title_wants, usage, window,
};

/// What a host pipeline is made from, and the host pipeline once made.
pub(crate) struct Pending {
    shaders: Vec<Arc<Shader>>,
    pub(crate) graphics: Option<Box<GraphicsState>>,
    queue_state: AtomicU8,
    /// Set once made; taken back only by the chunks' release ([`chunked::Made`]).
    made: chunked::Made,
    /// What identifies it across runs (shader containers and state).
    key: String,
    /// The frame a draw or dispatch first asked for it in ([`first_ask`]).
    asked: AtomicU64,
    /// It was made with nothing asking for it and released
    /// ([`Pending::make`]): the title's creation of it queues it no more
    /// ([`queue`]), the first draw or dispatch with it does.
    warmed: AtomicBool,
    /// A draw or dispatch of an earlier run used it ([`used`]): made before
    /// the title's world and kept, not released for its blob.
    used: AtomicBool,
    /// Named by the list of earlier runs ([`listed`]): its blob is on disk
    /// after a whole precompile (`chunked::ahead` makes ahead only such ones).
    listed: AtomicBool,
    /// Draws and dispatches dropped while it was being made: how many, the
    /// first and the last frame ([`note_dropped`]).
    #[cfg(feature = "diagnostics")]
    dropped: Mutex<Option<(u64, u64, u64)>>,
    /// A budgeted wait already dropped a draw or dispatch with this
    /// pipeline: never budget-drop it again (`ready` waits in full), so a
    /// one-time draw unknown to [`Pending::lasting`] can only be lost once
    /// per pipeline, not forever (#335).
    dropped_once: AtomicBool,
    /// Queued in the background ([`BACKGROUND`], `LARP_DEFER_UNUSED_COMPUTE`):
    /// a dispatch dropped for want of it is said ([`note_deferred_drop`]).
    deferred: AtomicBool,
    /// The quad mask variant of this one's pipeline ([`Pending::quad_of`]),
    /// made with its graphics state.
    base: Option<Arc<Pending>>,
    /// Its use, for the pipeline chunks ([`chunked::used`]).
    chunk: chunked::Use,
}

// SAFETY: D3D12 objects are free-threaded; the graphics state (whose input
// elements point into its own names) is only read after creation.
unsafe impl Send for Pending {}
// SAFETY: as above.
unsafe impl Sync for Pending {}

impl Pending {
    pub(crate) fn new(shaders: Vec<Arc<Shader>>, graphics: Option<Box<GraphicsState>>) -> Pending {
        let key = key_of(shaders.iter().map(|s| (s.stage, s.hash.as_str())), graphics.as_deref());
        Pending {
            shaders,
            graphics,
            queue_state: AtomicU8::new(NOT_QUEUED),
            made: chunked::Made::new(),
            key,
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            used: AtomicBool::new(false),
            listed: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            dropped_once: AtomicBool::new(false),
            deferred: AtomicBool::new(false),
            base: None,
            chunk: chunked::Use::default(),
        }
    }

    /// What the quad mask variant of `base`'s host pipeline is made from
    /// (`super::quad_pipeline`): the same shaders and graphics state, and a key
    /// of its own.
    pub(crate) fn quad_of(base: &Arc<Pending>) -> Pending {
        Pending {
            shaders: base.shaders.clone(),
            graphics: None,
            queue_state: AtomicU8::new(NOT_QUEUED),
            made: chunked::Made::new(),
            key: quad_key(&base.key),
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            used: AtomicBool::new(false),
            listed: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            dropped_once: AtomicBool::new(false),
            deferred: AtomicBool::new(false),
            base: Some(base.clone()),
            chunk: chunked::Use::default(),
        }
    }

    /// What identifies it across runs ([`key_of`]).
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// Makes the host pipeline, and keeps it if it is a compute pipeline,
    /// if a draw has asked for it or if it cannot be made (which is kept
    /// as the answer); a graphics pipeline nothing has asked for is
    /// released, its blob on disk, and stands as not queued again. That
    /// choice is made under the queue's lock, where a first ask queues it
    /// ([`start`]): an ask before the choice is seen by it, and one after
    /// finds the pipeline not queued.
    pub(super) fn make(&self) {
        if self.made.get().is_some() {
            return;
        }
        if let Some(why) = left_out(&self.shaders) {
            tracing::info!(pipeline = %self.key, reason = why, "pipeline: left out");
            self.made.set(None);
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
            return;
        }
        let host = || match &self.base {
            None => HostPipeline::new(&self.shaders, self.graphics.as_deref(), false),
            Some(base) => {
                let made = HostPipeline::new(&self.shaders, base.graphics.as_deref(), true);
                if let Some(p) = &made {
                    tracing::debug!(shaders = ?self.shaders, pixel_stage_added = p.quad_stage, "quad mask variant: made");
                    #[cfg(feature = "diagnostics")]
                    crate::draw::quad_variant_made(p.quad_stage);
                }
                made
            }
        };
        // A graphics pipeline nothing has asked for is made only for its
        // blob (released below), so not at all when its blob is there
        // already (`super::blobs::unless_on_disk`): at a start after the
        // first, the listed ones were all read and created from their blobs
        // and released again, 102,687 in 43 to 47 s of the menu's hold
        // (two runs: 17 GB of blobs read). A draw asking for it
        // since makes it now; one asking later finds it released.
        // A quad mask variant a draw of an earlier run asked for is kept once
        // made (`used`, [`listed`]), as a compute pipeline is: the runs list a
        // few hundred (`super::created::note_quad`) and make them while the
        // title is held; released there, each was made again at its first
        // draw and drawn whole with its base pipeline until then
        // ([`skips_while_made`]), which shows (dithered clouds flickering).
        // The other variants made ahead are made for their blob alone.
        let quad = self.base.is_some();
        let warming = !self.computes()
            && !self.used.load(Ordering::Relaxed)
            && self.asked.load(Ordering::Relaxed) == u64::MAX;
        // `LARP_SCRATCH_ASYNC`: in play, a variant without a blob is not compiled.
        let blob_only = quad && scratch_async() && in_play();
        let _ = super::blobs::take_scratch();
        let ((mut made, passed), no_blob) =
            super::blobs::blob_only(blob_only, || super::blobs::unless_on_disk(warming, host));
        if no_blob {
            note_no_blob(&self.key);
        }
        if passed {
            let released = {
                let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                let asked = self.asked.load(Ordering::Relaxed) != u64::MAX;
                if !asked {
                    self.warmed.store(true, Ordering::Relaxed);
                    self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
                }
                !asked
            };
            if released {
                let (lock, done) = &DONE;
                let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
                done.notify_all();
                return;
            }
            made = host();
        }
        meshwarm::after_make(made.as_ref(), in_play());
        if let Some((kind, ms)) = super::blobs::take_scratch()
            && in_play()
        {
            note_scratch(&self.key, kind, ms, quad);
        }
        let compute = made.is_some() && self.computes();
        let keep = made.is_none() || compute || self.used.load(Ordering::Relaxed) || {
            let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            let asked = self.asked.load(Ordering::Relaxed) != u64::MAX;
            if !asked {
                self.warmed.store(true, Ordering::Relaxed);
                self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
            }
            asked
        };
        if keep {
            let kept = if compute { &KEPT_COMPUTE } else { &KEPT_FOR_DRAWS };
            kept.fetch_add(u64::from(made.is_some()), Ordering::Relaxed);
            self.made.set(made);
        } else {
            RELEASED.fetch_add(1, Ordering::Relaxed);
            drop(made);
        }
        {
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
        }
        #[cfg(feature = "diagnostics")]
        if let Some((count, first, last)) = self.dropped.lock().unwrap_or_else(|e| e.into_inner()).take() {
            tracing::debug!(
                count,
                first,
                last,
                shaders = %self.named(),
                "pipeline: made after draws or dispatches with it were dropped while it was being made"
            );
        }
    }

    /// What the host driver compiles for it, one key per shader ([`Queue::pop`],
    /// `LARP_PIPELINE_SHADER_ONCE`): the shader's address (the title's shaders live as
    /// long as the process), with the low bit set for a quad mask variant's pixel stage,
    /// which runs a program of its own (`Shader::quad_translated`).
    fn stage_keys(&self) -> impl Iterator<Item = usize> + '_ {
        let quad = self.base.is_some();
        self.shaders
            .iter()
            .map(move |s| Arc::as_ptr(s) as usize | usize::from(quad && s.stage == "pixel"))
    }

    /// Whether it is a compute pipeline.
    pub(super) fn computes(&self) -> bool {
        matches!(self.shaders.as_slice(), [only] if only.stage == "compute")
    }

    /// Whether what a draw or dispatch with it would have written can be
    /// lost for good when it is dropped ([`wait_lasting`]): a dispatch's
    /// results are read by later passes and frames, and the title's
    /// decoration bake draws its characters' skin once, while it loads.
    fn lasting(&self) -> bool {
        self.computes()
            || self.shaders.iter().any(|s| crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str()))
    }

    /// Its shaders with the title's names for them, from their containers
    /// (diagnostics).
    #[cfg(feature = "diagnostics")]
    fn named(&self) -> String {
        let named: Vec<String> = self
            .shaders
            .iter()
            .map(|s| format!("{} {} {}", s.stage, s.hash, entry_name(&s.container).unwrap_or("?")))
            .collect();
        named.join(", ")
    }
}

/// What identifies a title pipeline across runs: its shaders, by stage and
/// container hash, and all its graphics state holds.
pub(crate) fn key_of<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>, graphics: Option<&GraphicsState>) -> String {
    let mut key = blake3::Hasher::new();
    for (stage, hash) in shaders {
        key.update(stage.as_bytes());
        key.update(hash.as_bytes());
    }
    key.update(graphics.map(|g| g.describe()).unwrap_or_default().as_bytes());
    key.finalize().to_hex()[..32].to_owned()
}

/// The title's name of a shader (`PS_<name>_<hash>_Wrapped`), as its
/// container holds it.
pub(crate) fn entry_name(container: &[u8]) -> Option<&str> {
    const END: &[u8] = b"_Wrapped";
    let end = container.windows(END.len()).position(|w| w == END)? + END.len();
    let start = container[..end]
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
        .map_or(0, |i| i + 1);
    std::str::from_utf8(&container[start..end]).ok()
}

/// A draw or dispatch with `p` was dropped while it was being made
/// (diagnostics): its first such drop is said at once, with the shaders'
/// names; how many there were, and in which frames, when it is made. (The
/// frame lines' counts of drops by reason cover one second in five.)
#[cfg(feature = "diagnostics")]
pub(crate) fn note_dropped(p: &Pending) {
    let frame = crate::frame::current();
    let mut dropped = p.dropped.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((count, _, last)) = dropped.as_mut() {
        *count += 1;
        *last = frame;
        return;
    }
    *dropped = Some((1, frame, frame));
    drop(dropped);
    tracing::debug!(
        frame,
        lasting = p.lasting(),
        shaders = %p.named(),
        "pipeline: a draw or dispatch dropped while it is being made (the first with this pipeline)"
    );
}

/// Whether the host refused `p` for good (or a shader of it does not translate): it was made
/// and has no host pipeline.
pub(crate) fn refused(p: &Pending) -> bool {
    matches!(p.made.get(), Some(None))
}

/// Why a pipeline has no host pipeline (diagnostics): its shaders that do
/// not translate, else "refused" or "being made"; `None` if it has one.
#[cfg(feature = "diagnostics")]
pub(crate) fn missing(p: &Pending) -> Option<String> {
    match p.made.get() {
        Some(Some(_)) => None,
        None => Some("being made".into()),
        Some(None) => {
            let failed: Vec<String> = p
                .shaders
                .iter()
                .filter(|s| matches!(s.translated.get(), Some(None)))
                .map(|s| format!("{} {}", s.stage, s.hash))
                .collect();
            Some(if failed.is_empty() {
                format!("refused {:?}", p.shaders)
            } else {
                failed.join(" + ")
            })
        }
    }
}

/// Graphics pipelines kept for the draws that asked for them, compute
/// pipelines (all kept), and the graphics pipelines released as soon as
/// made because nothing had asked ([`Pending::make`]).
static KEPT_FOR_DRAWS: AtomicU64 = AtomicU64::new(0);
static KEPT_COMPUTE: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);

/// Signalled whenever a worker has made a pipeline.
static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// Waiting allowed per title frame, over all threads.
const WAIT_BUDGET: Duration = Duration::from_millis(500);

/// Pipelines queued and not made yet.
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Pipelines queued and not made yet (for the frame line).
pub(crate) fn waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

/// The host pipeline if it is made (or is made within the frame's budget);
/// queues it on first use.
pub(crate) fn ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    let frame = crate::frame::current();
    chunked::used(p, frame);
    if p.asked.load(Ordering::Relaxed) == u64::MAX
        && p.asked.compare_exchange(u64::MAX, frame, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    {
        match &p.base {
            // The next start makes the variant with its pipeline ([`listed`]).
            Some(base) => super::created::note_quad(&base.key),
            // And this one before the title's world, kept.
            None => super::created::note_used(&p.key),
        }
        chunked::first_ask(p);
    }
    if p.made.get().is_none() {
        start(p, REQUESTED);
        let cull = p.shaders.iter().any(|s| s.cull) && crate::cullfirst::on();
        // Released under memory pressure (`chunks::pressure`): made again
        // from its blob within the frame's wait, not skipped (a pop).
        let back = chunked::waits_back(p);
        if !back && skips_while_made(p, cull) {
            note_skip();
            return None;
        }
        let began = back.then(Instant::now);
        // The title waits from here: ahead work pauses meanwhile (`Queue::pop`).
        let _title = chunked::TitleWait::new();
        // (`LARP_CULL_FIRST`) The culling chain waits however long, the title's watchdog fed or not.
        let full = waits_for_all() || cull;
        if !full
            && !p.lasting()
            && !p.dropped_once.load(Ordering::Relaxed)
            && let Some(budget) = pipeline_wait_budget()
        {
            wait_budgeted(p, frame, budget);
            if p.made.get().is_none() {
                // This pipeline has now lost a draw to the budget once;
                // the next ask waits in full (below), so an unknown
                // one-time draw can only be lost once, never forever.
                p.dropped_once.store(true, Ordering::Relaxed);
            }
        } else if full {
            wait_for(p, frame);
        } else {
            wait(p, frame);
            if p.made.get().is_none() && p.lasting() && p.asked.load(Ordering::Relaxed) == frame {
                wait_lasting(p, frame);
            }
        }
        if p.made.get().is_none() && p.deferred.load(Ordering::Relaxed) {
            note_deferred_drop(p, frame);
        }
        if let Some(began) = began {
            chunked::back_waited(p, began.elapsed());
        }
    }
    p.made.get()?.as_ref()
}

fn parse_wait_budget(raw: Option<&str>) -> Option<Duration> {
    let ms = raw?.trim().parse::<u64>().ok()?;
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// Opt-in per-frame wait budget (`LARP_PIPELINE_WAIT_MS=<ms>`) for
/// non-lasting graphics pipelines. Unset or 0 keeps the default wait path.
fn pipeline_wait_budget() -> Option<Duration> {
    static BUDGET: OnceLock<Option<Duration>> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let budget = parse_wait_budget(std::env::var("LARP_PIPELINE_WAIT_MS").ok().as_deref());
        if let Some(d) = budget {
            tracing::info!(
                budget_ms = d.as_millis() as u64,
                "pipelines: graphics pipelines use opt-in per-frame wait budget (LARP_PIPELINE_WAIT_MS)"
            );
        }
        budget
    })
}

/// `LARP_COMPILE_ASYNC` (on; `=0`: every draw waits as before): an ordinary
/// draw whose pipeline is not made yet is skipped while the workers make it
/// (asked for ahead of the queue, [`start`]), so no title thread compiles
/// at a first draw (a first start's world entry: a 7.7 s frame and 108
/// frames over 50 ms in its first five minutes, LP2). What would be lost
/// for good still waits: the culling chain (`cull`, `crate::cullfirst`:
/// trees and objects flicker without it), compute and bake draws
/// ([`Pending::lasting`]) and passes over the screen
/// (`GraphicsState::screen_pass`). A quad mask variant not made yet is
/// drawn whole meanwhile (`State::quad_pipeline`).
fn skips_while_made(p: &Pending, cull: bool) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let on = *ON.get_or_init(|| {
        let on = crate::switch_on("LARP_COMPILE_ASYNC");
        tracing::info!(on, "pipelines: a draw whose pipeline is not made yet is skipped while the workers make it (LARP_COMPILE_ASYNC)");
        on
    });
    let graphics = p.graphics.as_deref().or_else(|| p.base.as_ref().and_then(|b| b.graphics.as_deref()));
    on && !cull && !p.lasting() && graphics.is_some_and(|g| !g.screen_pass())
}

/// Whether the title is in play: the start's hold is over (not the menu's
/// making, not a precompile, which holds nothing).
fn in_play() -> bool {
    LISTED_QUEUED.load(Ordering::Relaxed) && !HOLD.load(Ordering::Relaxed)
}

/// `LARP_SCRATCH_ASYNC=1` (off unless set): in play, a quad mask variant
/// with no blob on disk is not compiled; it stays drawn whole with its base
/// pipeline for the session (as while one is made, `State::quad_pipeline`),
/// and the quad list names it for the next precompile. One mesh variant
/// compiled from scratch in play took the driver 8 s, and two blob loads of
/// other pipelines waited 7.3 s behind it in the driver, one on a title
/// thread (2026-12-08): no lock of ours is held around the creations; the
/// driver maps a new cache file at a session's first compile without a blob.
fn scratch_async() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_SCRATCH_ASYNC");
        if on {
            tracing::info!("pipelines: in play a quad mask variant without a blob is drawn whole, not compiled (LARP_SCRATCH_ASYNC)");
        }
        on
    })
}

/// Pipelines compiled from scratch in play, and quad mask variants left
/// unmade for want of a blob ([`scratch_async`]).
static SCRATCH: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A pipeline compiled from scratch (no usable blob) in play: said each time,
/// with the count so far, so a test shows how many.
fn note_scratch(key: &str, kind: &str, ms: f64, quad_mask: bool) {
    let n = SCRATCH[0].fetch_add(1, Ordering::Relaxed) + 1;
    tracing::info!(
        key,
        kind,
        ms = format_args!("{ms:.1}"),
        quad_mask,
        in_play_so_far = n,
        "pipelines: compiled from scratch in play (no blob)"
    );
}

fn note_no_blob(key: &str) {
    let n = SCRATCH[1].fetch_add(1, Ordering::Relaxed) + 1;
    tracing::info!(
        key,
        so_far = n,
        "pipelines: a quad mask variant without a blob is drawn whole this session, not compiled (LARP_SCRATCH_ASYNC)"
    );
}

/// Draws skipped while their pipeline was made ([`skips_while_made`]);
/// said at the first and then every 1,000th (their frames' drops are in the
/// frame lines' "without a host pipeline" too).
static SKIPPED: AtomicU64 = AtomicU64::new(0);

/// Draws skipped so far while their pipeline was made (`super::chunks`' report).
pub(super) fn skipped() -> u64 {
    SKIPPED.load(Ordering::Relaxed)
}

fn note_skip() {
    let n = SKIPPED.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || n.is_multiple_of(1000) {
        tracing::info!(skipped = n, being_made = WAITING.load(Ordering::Relaxed), "pipelines: draws skipped while their pipeline is made on the workers");
    }
}

/// Whether a draw or dispatch whose pipeline is being made waits for it,
/// however long that takes: nothing is dropped for a pipeline that is
/// being made. On where the title's watchdog can be fed
/// ([`feed_watchdog_at`]: this build of the title); otherwise the frame's
/// budget ([`wait`]) and the waits past it ([`wait_lasting`]).
///
/// Two cold runs dropped the first frames of work the title
/// sets up once and then carries from frame to frame (hair strands, the
/// sky's and the lights' caches), and stayed wrong minutes after every
/// pipeline was made (hair broken, the scene darker); a warm run,
/// same build, dropped almost nothing and was right. A warm run's late
/// pipeline is rare (18 first drops in all of it) and costs one load or
/// compile (a tenth of a second mostly; graphics ones are made on the
/// waiting thread), so it is waited for too.
fn waits_for_all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = HEARTBEAT.load(Ordering::Relaxed) != 0;
        tracing::info!(
            on,
            "pipelines: draws and dispatches wait for every pipeline being made, however long (where the title's \
             watchdog is fed)"
        );
        on
    })
}

/// The title's watchdog heartbeat (0: not known for this build).
static HEARTBEAT: AtomicUsize = AtomicUsize::new(0);

/// The title's watchdog heartbeat is at `at` (`larp_loader::watchdog_heartbeat`).
pub(crate) fn feed_watchdog_at(at: usize) {
    HEARTBEAT.store(at, Ordering::Relaxed);
    feeder();
}

/// Whether the watchdog is fed for the whole run and not only while a title
/// thread waits for a pipeline: with GPU-based validation on
/// (`LARP_D3D12_GBV` with the debug layer; [`crate::host::d3d12_gbv_on`]). Validation
/// patches every shader, a pipeline's first use then takes a third of a
/// second to a second with no title thread in [`wait_for`], and the
/// world's first frame outlasts the watchdog's 30 seconds (one run
/// was ended by the watchdog). A frame's time under validation
/// says nothing the watchdog should judge.
fn feeds_always() -> bool {
    crate::host::d3d12_gbv_on()
}

/// Title threads waiting in [`wait_for`] now.
static IN_WAIT: AtomicU64 = AtomicU64::new(0);

/// A stretch of time in which title threads waited for pipelines
/// ([`wait_for`]), from the first wait to the last one's end with less
/// than a second between waits.
struct Episode {
    began: Instant,
    frame: u64,
    /// Library loads and compiles so far when it began, and those made by
    /// title threads ([`MADE_HERE`]).
    made: u64,
    here: u64,
    waits: u64,
    longest: Duration,
    /// When the last wait ended (`None` while one is under way).
    ended: Option<Instant>,
    /// When it was last said while under way ([`tell_episode`]).
    told: Option<Instant>,
}

static EPISODE: Mutex<Option<Episode>> = Mutex::new(None);

/// Library loads and compiles so far.
fn made_so_far() -> u64 {
    super::blobs::MADE.load(Ordering::Relaxed) + super::blobs::LOADED.load(Ordering::Relaxed)
}

/// Episodes under a second, and their milliseconds (said in the
/// "host pipelines: all made" line).
static SHORT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Waits for `p` until it is made: on this thread if no worker has taken
/// it, else until the worker is done. The watchdog is fed meanwhile
/// ([`feeder`]).
///
/// A compute pipeline is made here too, not put at the front of the queue
/// for a worker: in one cold run a thread that waited hid the title's next
/// dispatch, so one pipeline was made at a time (240 compute
/// pipelines, one or two in flight, 7 of the 8 workers idle). With every
/// pipeline queued at creation ([`created`]) the workers are all busy, and
/// a pipeline put at the front waited for one of them to come free; made
/// here, the title's next need is a compiler of its own beside the
/// workers. (The budgeted waits leave compute to the workers: a compile
/// can take many seconds, and those waits can end.)
fn wait_for(p: &Arc<Pending>, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait until made");
    feeder();
    if IN_WAIT.fetch_add(1, Ordering::Relaxed) == 0 {
        let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
        match episode.as_mut() {
            Some(e) => e.ended = None,
            None => {
                *episode = Some(Episode {
                    began: Instant::now(),
                    frame,
                    made: made_so_far(),
                    here: MADE_HERE.load(Ordering::Relaxed),
                    waits: 0,
                    longest: Duration::ZERO,
                    ended: None,
                    told: None,
                })
            }
        }
    }
    let started = Instant::now();
    if claim(p) {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineMake, frame);
        make_here(p);
    } else {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineWait, frame);
        let (lock, done) = &DONE;
        let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut said = Duration::from_secs(60);
        while p.made.get().is_none() {
            held = done.wait_timeout(held, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
            if started.elapsed() >= said {
                said *= 2;
                tracing::warn!(
                    s = started.elapsed().as_secs(),
                    being_made = waiting(),
                    shaders = ?p.shaders,
                    "pipeline: a draw or dispatch is still waiting for it"
                );
            }
        }
    }
    let waited = started.elapsed();
    if waited >= Duration::from_millis(20) {
        crate::hitch::note("a draw or dispatch waited for its pipeline", Some(waited));
    }
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = episode.as_mut() {
        e.waits += 1;
        e.longest = e.longest.max(waited);
        if IN_WAIT.fetch_sub(1, Ordering::Relaxed) == 1 {
            e.ended = Some(Instant::now());
        }
    } else {
        IN_WAIT.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Ends the episode if no wait is under way and the last ended a second
/// ago or more: said in a line if it took a second or more.
fn end_episode() {
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_ref() else { return };
    let Some(ended) = e.ended else { return };
    if IN_WAIT.load(Ordering::Relaxed) != 0 || ended.elapsed() < Duration::from_secs(1) {
        return;
    }
    let took = ended.duration_since(e.began);
    if took >= Duration::from_secs(1) {
        tracing::debug!(
            frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
            first_frame = e.frame,
            s = format_args!("{:.1}", took.as_secs_f64()),
            pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
            waits = e.waits,
            longest_s = format_args!("{:.1}", e.longest.as_secs_f64()),
            still_being_made = waiting(),
            "pipelines: title threads waited for pipelines being made"
        );
    } else {
        SHORT[0].fetch_add(1, Ordering::Relaxed);
        SHORT[1].fetch_add(took.as_millis() as u64, Ordering::Relaxed);
    }
    *episode = None;
}

/// Says an episode under way every 30 s (its end is said by
/// [`end_episode`]; in one run it never ended, and no single wait reached
/// the minute that [`wait_for`] warns at): how long so far, the pipelines
/// made meanwhile (by anyone: loaded or compiled), and who is making what.
fn tell_episode() {
    const EVERY: Duration = Duration::from_secs(30);
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_mut() else { return };
    if e.told.unwrap_or(e.began).elapsed() < EVERY {
        return;
    }
    e.told = Some(Instant::now());
    let workers = WORKERS.load(Ordering::Relaxed);
    let busy = BUSY.load(Ordering::Relaxed);
    tracing::debug!(
        s = e.began.elapsed().as_secs(),
        first_frame = e.frame,
        frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
        pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
        made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
        waits_ended = e.waits,
        title_threads_waiting = IN_WAIT.load(Ordering::Relaxed),
        title_threads_making = HERE_NOW.load(Ordering::Relaxed),
        workers_making = busy,
        workers_idle = workers.saturating_sub(busy),
        being_made = waiting(),
        "pipelines: title threads are waiting for pipelines being made (every 30 s while it lasts)"
    );
}

/// Starts, once, the thread that feeds the title's watchdog twice a second
/// while pipelines are queued or being made ([`WAITING`], [`BACKGROUND_NOW`]) or a title thread
/// waits for one, or all the time ([`feeds_always`]) (its heartbeat changes,
/// as when the title advances: the watchdog ends the title after 30 seconds
/// without a change), and ends the wait episodes ([`end_episode`]).
///
/// While the queue is not empty, and not only while a title thread waits
/// in here: at its start the title maps its memory pool for some hundred
/// frames' worth of time without ending a frame, in no call of ours, and
/// that stretch grows with what the workers compile beside it (2.3 s with
/// every pipeline loaded from its blob in one run; with the blobs refused
/// and compiled anew, 88 s in another, and three more were ended by
/// the watchdog 30 s into it with no wait of ours under way).
fn feeder() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("larp-watchdog-feed".into()).spawn(|| {
            let mut fed = false;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let at = HEARTBEAT.load(Ordering::Relaxed);
                if at != 0
                    && (WAITING.load(Ordering::Relaxed) != 0
                        || BACKGROUND_NOW.load(Ordering::Relaxed) != 0
                        || IN_WAIT.load(Ordering::Relaxed) != 0
                        || AT_PHASES.load(Ordering::Relaxed)
                        || feeds_always())
                {
                    // SAFETY: the heartbeat of this build of the title
                    // (`larp_loader::watchdog_heartbeat`), an aligned
                    // 8-byte value in its mapped data; the title only
                    // stores times there and compares them.
                    unsafe { (*(at as *const AtomicU64)).fetch_add(1, Ordering::Relaxed) };
                    FEEDS.fetch_add(1, Ordering::Relaxed);
                    if !fed {
                        fed = true;
                        if feeds_always() {
                            tracing::info!("title's watchdog: fed for the whole run (GPU-based validation is on)");
                        } else {
                            tracing::info!("title's watchdog: fed while pipelines are being made");
                        }
                    }
                }
                end_episode();
                tell_episode();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "title's watchdog: no thread to feed it");
        }
    });
}

/// Times the watchdog was fed ([`feeder`]).
static FEEDS: AtomicU64 = AtomicU64::new(0);

/// The waits past the frame's budget ([`wait_lasting`]) go only to work
/// the title asks for once (as first made they did not):
///
/// - Only in the frame a pipeline is first asked for. A program the title
///   runs every frame asks again in the next one and loses one frame's
///   output; one it runs once has no next frame. At world entry in one cold run
///   753 pipelines' lasting work and 562 others
///   were dropped in one frame; "made after drops" showed most of them
///   running every frame (CS_ComputeImposterTransform: 16,294 dispatches
///   dropped over 54 frames), and 15 of the 17 waits were lost, at
///   4 s a frame, until the 60 s the run had were gone.
/// - The pipeline waited for goes to the front of the queue: it waited
///   behind the 1,145 asked for before it, which a 4 s wait cannot outlast.
/// - In place of 60 s per run: waits bank a quarter of the time that
///   passes, up to this, so later once-work (a character baked as it
///   streams in) still finds some, and frames are held for no more than a
///   quarter of any long stretch.
const LASTING_BANK: Duration = Duration::from_secs(8);

/// Puts `p`, asked for and not taken by a worker yet, at the front of the queue.
fn bump(p: &Arc<Pending>) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if p.queue_state.load(Ordering::Relaxed) == REQUESTED {
        // The entry further back is passed over once a worker has taken it.
        queue.requested.push_front(p.clone());
    }
}

/// A draw or dispatch keeps what it would write when its pipeline is still
/// being made:
///
/// - A graphics pipeline no worker has taken yet is made by the title's
///   thread that waits for it, within the frame's wait ([`wait`]), not
///   behind the queued ones. In one run the workers were
///   at the compute programs a change had made new (1,757 queued), and the
///   decoration bake's first draw (`PS_BakeDecorations`) waited
///   its 500 ms for one of them to come free and was dropped: its pipeline
///   was made 0.8 s after its first bind, the driver's part in 11 ms.
///   Graphics pipelines took a driver at most 2.1 s in those runs
///   (90% under 0.45 s); compute pipelines up to 14 s (90% under 2.6 s),
///   and are left to the workers.
/// - A draw or dispatch whose loss lasts ([`Pending::lasting`]) waits on
///   past the frame's wait ([`wait_lasting`]).
///
/// Takes `p` from the queue for the calling thread to make, if it is queued
/// and no worker has taken it ([`Queue::pop`] passes it over then); whether
/// it did.
fn claim(p: &Pending) -> bool {
    let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let state = p.queue_state.load(Ordering::Relaxed);
    if state != QUEUED && state != REQUESTED && state != NEAR && state != FAR {
        return false;
    }
    if state == NEAR || state == FAR {
        // Queued ahead and not in `WAITING`: [`make_here`]'s `finished` counts it out.
        WAITING.fetch_add(1, Ordering::Relaxed);
    }
    p.queue_state.store(MAKING, Ordering::Relaxed);
    true
}

/// Makes `p` on this thread ([`claim`]ed): counted as a worker counts it,
/// and the last one made says the queue ran out as a worker would (in one run
/// title threads made the last ones of world entry, and the "all
/// made" line after it never came).
fn make_here(p: &Pending) {
    HERE_NOW.fetch_add(1, Ordering::Relaxed);
    chunked::timed_make(p, true);
    HERE_NOW.fetch_sub(1, Ordering::Relaxed);
    MADE_HERE.fetch_add(1, Ordering::Relaxed);
    finished();
}

/// Pipelines made by the title's threads that waited for them ([`claim`]).
static MADE_HERE: AtomicU64 = AtomicU64::new(0);
/// Title threads making a pipeline now ([`make_here`]), workers making one
/// now, and workers started ([`workers`]).
static HERE_NOW: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
static WORKERS: AtomicU64 = AtomicU64::new(0);

/// Pipelines being made now, by workers and by title threads.
pub(crate) fn making_now() -> u64 {
    BUSY.load(Ordering::Relaxed) + HERE_NOW.load(Ordering::Relaxed)
}

/// What all of a frame's waits past its budget may take ([`wait_lasting`]).
const LASTING_FRAME: Duration = Duration::from_secs(4);

/// Waits on for `p` after the frame's budget ([`wait`]) when what its draw
/// or dispatch writes would be lost for good: up to [`LASTING_FRAME`] for
/// all of a frame's such waits together, and what is banked
/// ([`LASTING_BANK`]), so no frame is held anywhere near the title's watchdog (about 30 s
/// without its main thread advancing, `larp-loader` `hooks`). A compute
/// pipeline is waited for, not made here: one can take a driver many
/// seconds, and a wait can end.
fn wait_lasting(p: &Arc<Pending>, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait past the frame's budget");
    /// The frame `frame_spent` is of; what was taken of it; what is
    /// banked ([`LASTING_BANK`]) and when that was last counted.
    struct Spent {
        frame: u64,
        frame_spent: Duration,
        bank: Option<(Duration, Instant)>,
    }
    static SPENT: Mutex<Spent> = Mutex::new(Spent {
        frame: u64::MAX,
        frame_spent: Duration::ZERO,
        bank: None,
    });
    let left = {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame != frame {
            (spent.frame, spent.frame_spent) = (frame, Duration::ZERO);
        }
        let now = Instant::now();
        let (banked, at) = spent.bank.unwrap_or((LASTING_BANK, now));
        let room = (banked + now.duration_since(at) / 4).min(LASTING_BANK);
        spent.bank = Some((room, now));
        let left = LASTING_FRAME.saturating_sub(spent.frame_spent).min(room);
        spent.frame_spent += left;
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = banked.saturating_sub(left);
        }
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    if !p.computes() && claim(p) {
        make_here(p);
    } else {
        bump(p);
        until_made(p, left);
    }
    let waited = started.elapsed().min(left);
    {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame == frame {
            spent.frame_spent = spent.frame_spent.saturating_sub(left - waited);
        }
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = (*banked + (left - waited)).min(LASTING_BANK);
        }
    }
    let kept = p.made.get().is_some();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::debug!(
            frame,
            ms = waited.as_millis() as u64,
            kept,
            "pipeline: a draw or dispatch whose loss would last waited for it past the frame's budget (the first)"
        );
    });
    KEPT[usize::from(!kept)].fetch_add(1, Ordering::Relaxed);
    KEPT_MS.fetch_add(waited.as_millis() as u64, Ordering::Relaxed);
}

/// Waits past the frames' budgets ([`wait_lasting`]) that ended with the
/// pipeline made, and those that did not; and their milliseconds.
static KEPT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static KEPT_MS: AtomicU64 = AtomicU64::new(0);

/// Waits until `p` is made or `left` has passed.
fn until_made(p: &Pending, left: Duration) {
    let started = Instant::now();
    let (lock, done) = &DONE;
    let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
    while p.made.get().is_none() {
        let rest = left.saturating_sub(started.elapsed());
        if rest.is_zero() {
            break;
        }
        held = done.wait_timeout(held, rest).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// The key of the quad mask variant of the pipeline with `key`.
fn quad_key(key: &str) -> String {
    blake3::hash(format!("{key} quad mask").as_bytes()).to_hex()[..32].to_owned()
}

/// Title pipelines by key: the title's creation of one the list named
/// gets the one queued or made already, and so does a second creation of
/// the same.
static SHARED: Mutex<Option<HashMap<String, Arc<Pending>>>> = Mutex::new(None);

/// The one pipeline with `p`'s key.
pub(crate) fn shared(p: Pending) -> Arc<Pending> {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    shared.get_or_insert_with(HashMap::new).entry(p.key.clone()).or_insert_with(|| Arc::new(p)).clone()
}

/// Hands `p` to the workers unless it is queued or made, or one of its
/// shaders is skipped (`LARP_SKIP_PIPELINES`).
fn queue(p: &Arc<Pending>) {
    // One made and released already has its blob: its first draw makes it.
    if p.warmed.load(Ordering::Relaxed) {
        return;
    }
    // Only the used ones ([`warm`]): the rest are made at their first draw.
    if !p.computes() && p.base.is_none() && !is_used(p) {
        return;
    }
    // `LARP_CHUNKS`: the used graphics ones are made by place (`super::chunks`), not all at the menu and kept.
    if !p.computes() && p.base.is_none() && super::chunks::on() {
        return;
    }
    if super::skipped_shader(&p.shaders).is_none() && !p.shaders.is_empty() {
        if background(p) {
            // Once each: the title's own creation queues a listed one again.
            if p.queue_state.load(Ordering::Relaxed) == NOT_QUEUED && !p.deferred.swap(true, Ordering::Relaxed) {
                BACKGROUND_QUEUED.fetch_add(1, Ordering::Relaxed);
            }
            start(p, BACKGROUND);
        } else {
            start(p, QUEUED);
        }
    }
}

/// At the title's creation of a pipeline: the one with its key, queued for
/// the workers. The first creation starts the listed ones ([`listed`]).
pub(crate) fn created(p: Pending) -> Arc<Pending> {
    static LISTED: std::sync::Once = std::sync::Once::new();
    LISTED.call_once(listed);
    CREATED[usize::from(p.computes())].fetch_add(1, Ordering::Relaxed);
    let p = shared(p);
    if first_draw()
        && crate::cpus::WARM_OVER.load(Ordering::Relaxed)
        && p.made.get().is_none()
        && !p.shaders.is_empty()
        && super::skipped_shader(&p.shaders).is_none()
    {
        // Kept when made, as a used one is, so its first draw finds it.
        p.used.store(true, Ordering::Relaxed);
        start(&p, REQUESTED);
    } else {
        queue(&p);
    }
    p
}

/// `LARP_FIRST_DRAW=verify` (or `1`; from GIMZZY's larp fork v3.0.0, off
/// unless set): a pipeline the title creates in play (after the menu's warm)
/// is asked for at once, ahead of the queue, and kept when made, so its
/// first draw finds it made instead of being skipped (`LARP_COMPILE_ASYNC`)
/// or waiting while it is made. GIMZZY's urgent threads and report counts
/// are not ported: here the workers already take asked-for ones first.
fn first_draw() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_FIRST_DRAW").is_ok_and(|v| matches!(v.trim(), "verify" | "1"));
        if on {
            tracing::info!("pipelines: creations in play are made at once and kept (LARP_FIRST_DRAW)");
        }
        on
    })
}

/// Queues every pipeline the list of earlier runs names
/// (`super::created`), on a thread of its own, and starts the progress
/// ([`progress`]). The title creates its first pipelines in its first
/// seconds, before its menu; from then the workers have the whole set, the
/// second batch included, which the title itself creates only when its
/// world loads.
///
/// Prewarm the quad mask variants ([`Pending::quad_of`]) of the used
/// graphics pipelines: kept for the keys a previous draw requested one of,
/// made for their blob alone for the others (a first ask in play then loads
/// it, not compiles it: those compiles froze play for seconds). A first
/// request for any other variant is handled by [`ready`], including its usual
/// cache lookup.
fn listed() {
    HOLD.store(true, Ordering::Relaxed);
    let spawned = std::thread::Builder::new().name("larp-pipelines-listed".into()).spawn(|| {
        let began = Instant::now();
        if warm() == Warm::Off {
            tracing::info!("pipelines: none of the listed ones made at the start (LARP_WARM=0)");
            LISTED_QUEUED.store(true, Ordering::Relaxed);
            return;
        }
        let list = super::created::list();
        let bytes = super::created::container_bytes();
        let mut stored = super::created::ListedShaders::new(&bytes);
        let with_variant = super::created::keys(super::created::QUAD);
        let rule = quad_rule();
        // `LARP_QUAD_WARM=targets`: what the pipelines a draw asked a variant of draw to.
        let target_sets: HashSet<super::host::TargetSet> = if rule == QuadRule::Targets {
            list.iter()
                .filter_map(|l| {
                    let g = l.graphics()?;
                    let key = key_of(l.shaders.iter().map(|(stage, hash)| (*stage, hash.as_str())), Some(&*g));
                    with_variant.contains(&key).then(|| g.target_set())
                })
                .collect()
        } else {
            HashSet::new()
        };
        let [mut queued, mut variants, mut asked_variants, mut without_shader] = [0u64; 4];
        let mut order: Vec<_> = list
            .iter()
            .map(|listed| {
                let shaders: Option<Vec<Arc<Shader>>> =
                    listed.shaders.iter().map(|(stage, hash)| stored.resolve(stage, hash)).collect();
                (listed, shaders)
            })
            .collect();
        // Compute pipelines first, the slowest to compile (up to 34 s each);
        // and of each kind the largest first, so no long compile starts last
        // and holds the title alone at the end (uwutaube, PR #261). The size
        // of the title's programs ranks their driver compile times (Spearman
        // 0.90 over 150 compute programs on one PC); in a simulation of 8
        // workers over those 150, largest first ended at 20.1 s, as ordering
        // by their measured times did (19.9 s), the list's order at 22.1 s.
        order.sort_by_cached_key(|(listed, shaders)| {
            let size: usize = shaders.iter().flatten().map(|s| s.container.len()).sum();
            (listed.graphics().is_some(), std::cmp::Reverse(size))
        });
        for (listed, shaders) in order {
            let Some(shaders) = shaders else {
                without_shader += 1;
                continue;
            };
            let p = shared(Pending::new(shaders, listed.graphics()));
            p.listed.store(true, Ordering::Relaxed);
            queue(&p);
            // Not used by any run: made at its first draw.
            let made = p.computes() || used_keys().is_none() || p.used.load(Ordering::Relaxed);
            queued += u64::from(made);
            // Every used graphics pipeline's variant: those a draw asked for
            // are kept, the others made for their blob alone (passed over when
            // a precompile made it), so a first ask in play loads it.
            let asked = with_variant.contains(p.key());
            if let Some(g) = &p.graphics
                && quad_ahead(rule, made, asked, || used_before(p.key()), || target_sets.contains(&g.target_set()))
            {
                let variant = shared(Pending::quad_of(&p));
                if asked {
                    variant.used.store(true, Ordering::Relaxed);
                    asked_variants += 1;
                }
                queue(&variant);
                variants += 1;
            }
        }
        tracing::info!(
            listed = list.len(),
            queued,
            in_the_background = BACKGROUND_QUEUED.load(Ordering::Relaxed),
            warm = ?warm(),
            used_listed = used_keys().map_or(0, HashSet::len),
            quad_mask_variants = variants,
            quad_mask_variants_asked_before = asked_variants,
            quad_rule = ?rule,
            quad_target_sets = target_sets.len(),
            without_a_stored_shader = without_shader,
            ms = began.elapsed().as_millis() as u64,
            "pipelines: those of the title's creations in earlier runs are queued"
        );
        if defer_unused() {
            tracing::info!(
                deferred = BACKGROUND_QUEUED.load(Ordering::Relaxed),
                background_makers = background_makers(),
                "pipelines: listed compute pipelines no earlier run dispatched with are made in the background, \
                 behind the rest, the title not held for them (LARP_DEFER_UNUSED_COMPUTE)"
            );
        }
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread to queue the listed ones");
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    }
    progress();
}

/// What the start makes before the title's world (`LARP_WARM`), as DILIH's
/// `warm --used` did: unset, every compute pipeline and the graphics
/// pipelines a draw of an earlier run used (`used-pipelines.txt`), the
/// latter kept rather than released for their blobs, so the world's first
/// frames load none on the title's threads; the others are made at their
/// first draw, and listed as used from then on (a first run, with no list,
/// holds for the compute pipelines only and makes its world's at their
/// first draws). `all`: every listed one, released (as before). `0`: none.
///
/// With every listed one, a start after a translator switch held the menu
/// for some 40,000 new compiles (about an hour); runs draw with a few
/// thousand.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Warm {
    Used,
    All,
    Off,
}

fn warm() -> Warm {
    static WARM: OnceLock<Warm> = OnceLock::new();
    *WARM.get_or_init(|| match std::env::var("LARP_WARM").unwrap_or_default().trim() {
        "0" | "off" => Warm::Off,
        "all" => Warm::All,
        _ => Warm::Used,
    })
}

/// `LARP_QUAD_WARM`: which listed graphics pipelines get their quad mask
/// variant made ahead at the start. Unset or `keys`: the used ones, and those
/// a draw of an earlier run asked a variant of (`quad-pipelines.txt`).
/// `targets` (off by default; a patch for larp-dilih 1.2.1 via the owner):
/// also every listed one drawing to the target set (render target and depth
/// formats) of one of those, used or not, made for its blob alone. Some
/// 13,000 more variants: first-start menu time, memory, driver cache.
#[derive(Clone, Copy, Debug, PartialEq)]
enum QuadRule {
    Keys,
    Targets,
}

fn quad_rule() -> QuadRule {
    static RULE: OnceLock<QuadRule> = OnceLock::new();
    *RULE.get_or_init(|| match std::env::var("LARP_QUAD_WARM").unwrap_or_default().trim() {
        "targets" => QuadRule::Targets,
        _ => QuadRule::Keys,
    })
}

/// Whether [`listed`] makes a graphics pipeline's quad mask variant: one
/// `made` at the start (not left to its first draw) when a draw `asked` a
/// variant of it or it was used before; under [`QuadRule::Targets`] also any
/// asked one, or one drawing to an asked one's target set.
fn quad_ahead(
    rule: QuadRule,
    made: bool,
    asked: bool,
    used_before: impl FnOnce() -> bool,
    same_targets: impl FnOnce() -> bool,
) -> bool {
    (made && (asked || used_before())) || (rule == QuadRule::Targets && (asked || same_targets()))
}

/// The keys of the used list under [`Warm::Used`]; `None` (every pipeline
/// queued, as before) otherwise.
///
/// A first start held for every listed one when no list was written yet:
/// after a translator change, 39,000 translations at about 20 a second.
fn used_keys() -> Option<&'static HashSet<String>> {
    static USED: OnceLock<Option<HashSet<String>>> = OnceLock::new();
    USED.get_or_init(|| (warm() == Warm::Used).then(|| super::created::keys(super::created::USED))).as_ref()
}

/// Whether `p` is to be queued under the used list ([`used_keys`]), and
/// marks it used if so.
fn is_used(p: &Pending) -> bool {
    used_keys().is_none_or(|keys| {
        let used = keys.contains(&p.key);
        if used {
            p.used.store(true, Ordering::Relaxed);
        }
        used
    })
}

/// Whether a draw of an earlier run used the pipeline with `key` (the used
/// list, under [`Warm::Used`]).
pub(super) fn used_before(key: &str) -> bool {
    used_keys().is_some_and(|keys| keys.contains(key))
}

/// Whether [`listed`] has queued all it had.
static LISTED_QUEUED: AtomicBool = AtomicBool::new(false);

/// Whether the title is kept at its menu ([`holding_input`]).
static HOLD: AtomicBool = AtomicBool::new(false);

/// Whether the title gets no input yet: from its first creation of a
/// pipeline until the workers' queue has been empty for [`HOLD_EMPTY`]
/// with the listed pipelines queued. The title's menu shows and its world
/// does not start; the menu's own first batch is created within 4 s of
/// the first creation (58,003 graphics pipelines), far
/// faster than the workers make it, so a queue that long empty has no
/// more coming before a button is pressed. Held once: the pipelines the title creates
/// later (the second batch of a first run, with no list; tens in play)
/// are made beside the title.
pub fn holding_input() -> bool {
    HOLD.load(Ordering::Relaxed)
}

const HOLD_EMPTY: Duration = Duration::from_secs(3);

/// Whether the title stands in [`wait_until_all_made`] (its watchdog is
/// fed meanwhile, [`feeder`]).
static AT_PHASES: AtomicBool = AtomicBool::new(false);

/// Returns when no pipeline is queued or being made: called on the
/// title's thread where the title itself waits for all its pipeline jobs,
/// at the end of the routine that builds its render phases
/// (`frame_render_phases_create`).
/// That routine's constructors create the
/// title's second batch, some 23,500 pipelines, after the start is
/// pressed, and then wait with no limit for the console's compiles; here
/// a creation returns at once, so that wait is over at once and the world
/// started 23 s later with the batch still being made. In a run whose
/// list named the batch ([`listed`]) the queue is empty by then, and this
/// returns at once; in a first run the title stands on its loading screen
/// until the batch is made, the count at the top ([`progress`]).
pub fn wait_until_all_made() {
    let began = Instant::now();
    let waiting = WAITING.load(Ordering::Relaxed);
    feeder();
    AT_PHASES.store(true, Ordering::Relaxed);
    while WAITING.load(Ordering::Relaxed) > 0 {
        std::thread::sleep(Duration::from_millis(50));
    }
    AT_PHASES.store(false, Ordering::Relaxed);
    tracing::info!(
        queued_at_its_start = waiting,
        ms = began.elapsed().as_millis() as u64,
        "pipelines: the title's render phases are built, it was held until every queued pipeline was made"
    );
}

/// Pipelines made of those ever queued (by workers and by title threads).
static FINISHED: AtomicU64 = AtomicU64::new(0);

/// One left the queue made.
fn finished() {
    FINISHED.fetch_add(1, Ordering::Relaxed);
    if WAITING.fetch_sub(1, Ordering::Relaxed) == 1 {
        say_drained();
    }
}

/// Starts the thread that shows the queue's progress across the top of
/// the picture while pipelines are being made, a bar and "made / of" for
/// the batch since the queue was last empty (while the title is held, and
/// later for a batch of [`SHOWN_FROM`] or more), and that ends the hold.
fn progress() {
    /// A batch smaller than this after the hold is not shown: a handful
    /// made in play would flash the bar.
    const SHOWN_FROM: u64 = 10;
    let spawned = std::thread::Builder::new().name("larp-pipelines-progress".into()).spawn(|| {
        // What was finished when the batch began, and since when the queue is empty.
        let mut batch_from = FINISHED.load(Ordering::Relaxed);
        let mut batch_made_from = super::blobs::MADE.load(Ordering::Relaxed);
        let mut batch_loaded_from = super::blobs::LOADED.load(Ordering::Relaxed);
        let mut empty_since: Option<Instant> = None;
        let mut shown: Option<(u64, u64, bool)> = None;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let waiting = WAITING.load(Ordering::Relaxed);
            let made = FINISHED.load(Ordering::Relaxed).saturating_sub(batch_from);
            let of = made + waiting;
            // Mostly read from the driver's cache, not compiled: said so.
            let compiled = super::blobs::MADE.load(Ordering::Relaxed).saturating_sub(batch_made_from);
            let loaded = super::blobs::LOADED.load(Ordering::Relaxed).saturating_sub(batch_loaded_from);
            let loading_cache = loaded > 0 && loaded >= compiled;
            let hold = HOLD.load(Ordering::Relaxed);
            if waiting == 0 {
                let since = *empty_since.get_or_insert_with(Instant::now);
                if hold && LISTED_QUEUED.load(Ordering::Relaxed) && since.elapsed() >= HOLD_EMPTY {
                    HOLD.store(false, Ordering::Relaxed);
                    crate::cpus::WARM_OVER.store(true, Ordering::Relaxed);
                    tracing::info!(
                        made,
                        workers_at_the_menu = MENU_WORKERS.load(Ordering::Relaxed),
                        workers_in_play = PLAY_WORKERS.load(Ordering::Relaxed),
                        "pipelines: every queued one is made, the title gets its input"
                    );
                    if defer_unused() {
                        tracing::info!(
                            deferred = BACKGROUND_QUEUED.load(Ordering::Relaxed),
                            made_in_the_background = BACKGROUND_MADE.load(Ordering::Relaxed),
                            requested_ahead_at_the_menu = REQUESTED_AHEAD[0].load(Ordering::Relaxed),
                            "pipelines: deferred compute at the end of the hold (LARP_DEFER_UNUSED_COMPUTE)"
                        );
                    }
                    if preload_asked(std::env::var("LARP_PRELOAD").ok().as_deref()) {
                        preload_done(made);
                    }
                }
                if !HOLD.load(Ordering::Relaxed) {
                    batch_from = FINISHED.load(Ordering::Relaxed);
                    batch_made_from = super::blobs::MADE.load(Ordering::Relaxed);
                    batch_loaded_from = super::blobs::LOADED.load(Ordering::Relaxed);
                    if shown.take().is_some() {
                        crate::overlay::hide_top();
                    }
                    continue;
                }
            } else {
                empty_since = None;
            }
            if (hold || of >= SHOWN_FROM) && shown != Some((made, of, loading_cache)) {
                shown = Some((made, of, loading_cache));
                crate::overlay::show_at_top(progress_panel(made, of, loading_cache));
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread for their progress, the title is not held at its menu");
        HOLD.store(false, Ordering::Relaxed);
    }
}

/// The progress panel: the count, and a bar under it.
fn progress_panel(made: u64, of: u64, loading_cache: bool) -> crate::overlay::Panel {
    use crate::overlay::{Band, Panel, Row, Span, Tone};
    const COLUMNS: u16 = 40;
    let count = format!("{made} / {of}");
    let filled = (made * u64::from(u16::MAX)).checked_div(of).map_or(u16::MAX, |f| f as u16);
    Panel {
        columns: COLUMNS,
        rows: vec![
            Row {
                band: Band::Plain,
                spans: vec![
                    Span {
                        column: 0,
                        text: if loading_cache { "Loading cached pipelines" } else { "Compiling pipelines" }.into(),
                        tone: Tone::Text,
                    },
                    Span { column: COLUMNS - count.len() as u16, text: count, tone: Tone::Value },
                ],
            },
            Row { band: Band::Meter { parts: vec![(filled, crate::overlay::EMBER)], mark: None, thick: 4 }, spans: Vec::new() },
        ],
    }
}

/// Title pipelines created (with shaders): graphics and mesh, compute.
static CREATED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Title pipelines created, both kinds (the memory watch, `crate::memwatch`).
pub(crate) fn created_total() -> u64 {
    CREATED.iter().map(|c| c.load(Ordering::Relaxed)).sum()
}

/// Waits for `p` while frame `frame` has budget left ([`WAIT_BUDGET`]).
///
/// The frame's budget is one for all threads together: a thread that
/// waits takes what is left of it and gives back what it did not use.
/// Counted only when a wait had ended, the budget was one per thread: each
/// of the title's five recording threads began its first wait of a frame
/// with nothing counted yet and waited the whole half second, 2.5 s of
/// waiting in every frame in which pipelines were being made (several runs:
/// "2504 ms waiting for pipelines" in each such frame).
fn run_with_frame_budget(
    spent_lock: &Mutex<(u64, Duration)>,
    budget: Duration,
    frame: u64,
    f: impl FnOnce(Duration),
) {
    let left = {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        if spent.0 != frame {
            *spent = (frame, Duration::ZERO);
        }
        let left = budget.saturating_sub(spent.1);
        spent.1 += left;
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    f(left);
    let waited = started.elapsed().min(left);
    {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        // A frame that began meanwhile has its own budget.
        if spent.0 == frame {
            spent.1 = spent.1.saturating_sub(left - waited);
        }
    }
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(
        crate::copystat::C::PipelineWaitUs,
        started.elapsed().as_micros() as u64,
    );
}

/// `LARP_PIPELINE_BUDGET_FIX` (on by default since 1.4.1, `=0` turns it off; after LarpCeption
/// 57fa115, from LarpCity #4270/#4283): the wait budget is the newest frame's
/// ([`budget_take_newest`]). Without it a thread on frame N and one on
/// N + 1 each find the other's frame in the budget and begin it anew, so
/// one frame can be given more than the budget (1.4's run). Read once.
fn budget_fix() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = budget_fix_from(std::env::var_os("LARP_PIPELINE_BUDGET_FIX").as_deref());
        if on {
            tracing::info!(
                "LARP_PIPELINE_BUDGET_FIX (on by default, =0 turns it off): the pipeline wait budget is the newest frame's; \
                 a thread on an older frame gets none"
            );
        }
        on
    })
}

/// [`budget_fix`] from the switch's value (`None`: unset, on).
fn budget_fix_from(value: Option<&std::ffi::OsStr>) -> bool {
    larp_core::switch::value_on_by_default("LARP_PIPELINE_BUDGET_FIX", value)
}

/// [`budget_fix`]'s share of the frame budget for a thread on `frame`, taken
/// whole (given back in part by [`run_with_newest_frame_budget`]). `spent.0`
/// is the newest frame a wait began in (`u64::MAX`: none yet): a newer frame
/// begins its budget, the same frame takes what is left, an older one gets
/// nothing and leaves the newest frame's count as it is.
fn budget_take_newest(spent: &mut (u64, Duration), budget: Duration, frame: u64) -> Duration {
    if spent.0 == u64::MAX || frame > spent.0 {
        *spent = (frame, budget);
        budget
    } else if frame == spent.0 {
        let left = budget.saturating_sub(spent.1);
        spent.1 += left;
        left
    } else {
        Duration::ZERO
    }
}

/// [`run_with_frame_budget`] with [`budget_take_newest`] (`LARP_PIPELINE_BUDGET_FIX`, on by default).
fn run_with_newest_frame_budget(
    spent_lock: &Mutex<(u64, Duration)>,
    budget: Duration,
    frame: u64,
    f: impl FnOnce(Duration),
) {
    let left = {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        budget_take_newest(&mut spent, budget, frame)
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    f(left);
    let waited = started.elapsed().min(left);
    {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        // (a newer frame that began meanwhile has its own budget)
        if spent.0 == frame {
            spent.1 = spent.1.saturating_sub(left - waited);
        }
    }
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(
        crate::copystat::C::PipelineWaitUs,
        started.elapsed().as_micros() as u64,
    );
}

/// The frame budget's run: the newest frame's with [`budget_fix`], else 1.4's.
fn run_in_budget(spent_lock: &Mutex<(u64, Duration)>, budget: Duration, frame: u64, f: impl FnOnce(Duration)) {
    if budget_fix() {
        run_with_newest_frame_budget(spent_lock, budget, frame, f);
    } else {
        run_with_frame_budget(spent_lock, budget, frame, f);
    }
}

fn wait(p: &Pending, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait in the frame's budget");
    // The frame the budget belongs to, and what was waited of it (or is
    // taken by a thread waiting now).
    static SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
    run_in_budget(&SPENT, WAIT_BUDGET, frame, |left| {
        // (A graphics pipeline takes a driver well under the budget mostly;
        // one made here can take longer, and the frame's budget is spent then.)
        if !p.computes() && claim(p) {
            make_here(p);
        } else {
            until_made(p, left);
        }
    });
}

/// Waits up to `budget` per title frame (shared across all threads) for a
/// worker to finish `p`, never calling `make_here()` on the title thread.
fn wait_budgeted(p: &Pending, frame: u64, budget: Duration) {
    let _zone = larp_tracy::zone!("pipeline: budgeted worker wait");
    static SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
    run_in_budget(&SPENT, budget, frame, |left| {
        until_made(p, left);
    });
}

/// Where a pipeline stands with the makers.
const NOT_QUEUED: u8 = 0;
/// A compute pipeline no earlier run dispatched with ([`background`],
/// `LARP_DEFER_UNUSED_COMPUTE`): made behind every other, by at most
/// [`background_makers`] workers at once, and not counted among those the
/// title is held for ([`WAITING`]).
const BACKGROUND: u8 = 1;
/// Listed, or created by the title, and asked for by nothing yet.
const QUEUED: u8 = 2;
/// Made ahead of its first draw, for the far and the near ring of the
/// pipeline chunks ([`ahead`]): after those asked for, before the queued.
const FAR: u8 = 3;
const NEAR: u8 = 4;
/// A draw or dispatch asks for it now ([`ready`]): ahead of the queued.
const REQUESTED: u8 = 5;
const MAKING: u8 = 6;
/// A worker makes a [`BACKGROUND`] one ([`BACKGROUND_NOW`]); `MAKING` again once made.
const MAKING_BACKGROUND: u8 = 7;

/// Workers making a [`BACKGROUND`] pipeline now.
static BACKGROUND_NOW: AtomicU64 = AtomicU64::new(0);
/// Pipelines queued in the background, and those of them a background maker made.
static BACKGROUND_QUEUED: AtomicU64 = AtomicU64::new(0);
static BACKGROUND_MADE: AtomicU64 = AtomicU64::new(0);
/// Background ones a dispatch asked for before they were made, at the menu
/// and in play ([`note_requested_ahead`]); dispatches dropped for want of one
/// ([`note_deferred_drop`]).
static REQUESTED_AHEAD: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static DEFERRED_DROPS: AtomicU64 = AtomicU64::new(0);

/// `LARP_DEFER_UNUSED_COMPUTE=1` (off unless set; uwutaube's PR #261, whose
/// `LARP_HOLD_UNUSED_COMPUTE=1` was the way back): the compute pipelines not
/// in the used list of earlier runs are made in the background
/// ([`background`]) and the title is not held at its menu for them. Off,
/// the title is held for every compute pipeline, as before.
fn defer_unused() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_DEFER_UNUSED_COMPUTE");
        if on {
            tracing::info!("pipelines: compute pipelines no earlier run dispatched with are made in the background (LARP_DEFER_UNUSED_COMPUTE)");
        }
        on
    })
}

/// How many workers may make [`BACKGROUND`] pipelines at once: a quarter of
/// those making now ([`active_workers`]), at least one, so a run that plays
/// while they are made keeps the rest for what it asks.
fn background_makers() -> u64 {
    (active_workers() / 4).max(1)
}

/// Whether `p` is made in the background ([`BACKGROUND`]) rather than before
/// the title's world (`LARP_DEFER_UNUSED_COMPUTE`): a compute pipeline that is
/// not in the used list of earlier runs (`super::created::USED`), when there
/// is such a list. A first start (no list) holds for all of them.
///
/// From uwutaube's PR #261: the title creates all of its 2,682 compute
/// pipelines before its world; runs dispatch with about half of them (1,419
/// in the used list of many sessions on one PC), and the other half took a
/// third of the compute pipelines' making on a start whose translations had
/// all changed (the driver's compile, 150 sampled: 73 of 215 s). A dispatch
/// with one that is not made asks for it ahead of the queue ([`ready`]), as
/// one the title creates in play does, and its key joins the list for the
/// next start.
fn background(p: &Pending) -> bool {
    p.computes() && defer_unused() && used_keys().is_some_and(|keys| !keys.is_empty() && !keys.contains(&p.key))
}

/// A dispatch asked for `p`, queued in the background and not made yet
/// (under the queue's lock): counted, and said (the first 20, then every
/// 50th), so a test sees how many the early frames wanted.
fn note_requested_ahead(p: &Pending) {
    let play = in_play();
    let n = REQUESTED_AHEAD[usize::from(play)].fetch_add(1, Ordering::Relaxed) + 1;
    if n <= 20 || n.is_multiple_of(50) {
        tracing::info!(
            in_play = play,
            so_far = n,
            frame = crate::frame::current(),
            key = %p.key,
            "pipelines: a deferred compute pipeline was asked for before it was made, ahead of the queue now (LARP_DEFER_UNUSED_COMPUTE)"
        );
    }
}

/// A dispatch with `p`, a deferred one, went without it (not made after its
/// waits): counted, and said for the first 10 and then every 100th.
fn note_deferred_drop(p: &Pending, frame: u64) {
    let n = DEFERRED_DROPS.fetch_add(1, Ordering::Relaxed) + 1;
    if n <= 10 || n.is_multiple_of(100) {
        tracing::info!(
            so_far = n,
            frame,
            in_play = in_play(),
            key = %p.key,
            "pipelines: a dispatch dropped, its deferred compute pipeline not made yet (LARP_DEFER_UNUSED_COMPUTE)"
        );
    }
}

/// How far into the queued lane [`Queue::pop`] looks for a pipeline none of whose new
/// shaders another worker is compiling (`LARP_PIPELINE_SHADER_ONCE`): the title creates a
/// material's variants one after another, more than 64 of them in its world's load
/// (larpcity's model of the queue over 22,882 pipelines: 441 starts beside a compile at
/// 64, 4 at 256).
const SHADER_ONCE_SCAN: usize = 256;

/// `LARP_PIPELINE_SHADER_ONCE` (on unless `=0`; larpcity/larp #4434, aptenstudio): the
/// queued lane is taken out of order so that no worker starts a pipeline whose new
/// shader another worker is compiling ([`Queue::pop_queued`]). `=0`: strictly in order.
fn shader_once() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch_on("LARP_PIPELINE_SHADER_ONCE"))
}

/// Pipelines taken from the queued lane past its front one, and those taken from its front
/// with one of their new shaders being compiled by another worker all the same (none to
/// pass to within [`SHADER_ONCE_SCAN`]): `LARP_PIPELINE_SHADER_ONCE`, said with the
/// drained line ([`say_drained`]).
static SHADER_ONCE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

struct Queue {
    queued: VecDeque<Arc<Pending>>,
    requested: VecDeque<Arc<Pending>>,
    near: VecDeque<Arc<Pending>>,
    far: VecDeque<Arc<Pending>>,
    background: VecDeque<Arc<Pending>>,
    /// Every shader a taken pipeline had ([`Pending::stage_keys`]): the driver compiles
    /// each at the first pipeline it comes with (`LARP_PIPELINE_SHADER_ONCE`).
    started: BTreeSet<usize>,
    /// Of those, the ones that first pipeline is still being made with, and by which
    /// worker: until that worker asks again ([`Queue::done`]).
    compiling: Vec<(usize, usize)>,
}

impl Queue {
    const fn new() -> Self {
        Self {
            queued: VecDeque::new(),
            requested: VecDeque::new(),
            near: VecDeque::new(),
            far: VecDeque::new(),
            background: VecDeque::new(),
            started: BTreeSet::new(),
            compiling: Vec::new(),
        }
    }

    /// Worker `worker` made what it took last (it asks again, [`next`]).
    fn done(&mut self, worker: usize) {
        self.compiling.retain(|&(w, _)| w != worker);
    }

    /// `p`, taken by worker `worker`: its shaders that no pipeline came with before are
    /// compiled by it now (`LARP_PIPELINE_SHADER_ONCE`).
    fn note_taken(&mut self, p: &Pending, worker: usize) {
        if !shader_once() {
            return;
        }
        for key in p.stage_keys() {
            if self.started.insert(key) {
                self.compiling.push((worker, key));
            }
        }
    }

    /// The next queued one ([`QUEUED`]): the first, within [`SHADER_ONCE_SCAN`] of the
    /// front, none of whose shaders another worker is compiling for the first time; else
    /// the front one (`LARP_PIPELINE_SHADER_ONCE`; off, the front one). The host driver
    /// compiles each new shader at the pipeline it first comes with and reuses it whatever
    /// the partner or state (larpcity's measure, NVIDIA, cold cache: 5.0 s for a pipeline
    /// with a new mesh and pixel shader, 37 ms with both compiled), and the title creates
    /// a material's variants one after another: taken in order, 12 workers started 5,943 of
    /// a world load's 22,882 pipelines while one of their shaders was compiled elsewhere,
    /// and the driver compiled it again (8,354 s of process time; 7,164 s, -14 %, with
    /// this). Only the order changes, never what is made.
    fn pop_queued(&mut self) -> Option<Arc<Pending>> {
        // A queued entry can have been asked for since, and claimed.
        while self.queued.front().is_some_and(|p| p.queue_state.load(Ordering::Relaxed) != QUEUED) {
            self.queued.pop_front();
        }
        let front = self.queued.front()?;
        let busy = |p: &Pending| p.stage_keys().any(|k| self.compiling.iter().any(|&(_, c)| c == k));
        if !shader_once() || self.compiling.is_empty() || !busy(front) {
            return self.queued.pop_front();
        }
        let at = self
            .queued
            .iter()
            .take(SHADER_ONCE_SCAN)
            .position(|p| p.queue_state.load(Ordering::Relaxed) == QUEUED && !busy(p));
        SHADER_ONCE[usize::from(at.is_none())].fetch_add(1, Ordering::Relaxed);
        self.queued.remove(at.unwrap_or(0))
    }

    /// Queues a pipeline, or puts a queued one among those asked for.
    /// Returns whether it is new to the queue, or `None` if nothing changed.
    fn push(&mut self, p: &Arc<Pending>, priority: u8) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        if prev >= priority {
            return None;
        }
        p.queue_state.store(priority, Ordering::Relaxed);
        match priority {
            REQUESTED => self.requested.push_back(p.clone()),
            NEAR => self.near.push_back(p.clone()),
            FAR => self.far.push_back(p.clone()),
            BACKGROUND => self.background.push_back(p.clone()),
            _ => self.queued.push_back(p.clone()),
        }
        // (One queued ahead or in the background and asked for now enters
        // `WAITING` as a new one; [`start`] does not count a background one.)
        Some(prev == NOT_QUEUED || prev == NEAR || prev == FAR || prev == BACKGROUND)
    }

    /// The next to make, and whether it is made ahead ([`ahead`]) or asked
    /// for (counted in `chunked::TITLE_WANTS` until made): those asked for,
    /// then the near ring (while fewer than two workers make ahead), the far
    /// ring (while none does), then the queued, then the background ones
    /// (while fewer than [`background_makers`] make one; `MAKING_BACKGROUND`).
    /// Nothing ahead or in the background while the title waits for a make or
    /// one it asked for is being made: those share the driver (a 7.3 s title
    /// make beside ahead work, 2026-12-08). The queued are taken by
    /// [`Queue::pop_queued`]; what worker `worker` takes is noted as compiled by it
    /// ([`Queue::note_taken`]).
    fn pop(&mut self, worker: usize) -> Option<(Arc<Pending>, bool, bool)> {
        let found = self.pop_lanes();
        if let Some((p, _, _)) = &found {
            self.note_taken(p, worker);
        }
        found
    }

    fn pop_lanes(&mut self) -> Option<(Arc<Pending>, bool, bool)> {
        let take = |q: &mut VecDeque<Arc<Pending>>, state: u8| {
            std::iter::from_fn(|| q.pop_front()).find(|p| p.queue_state.load(Ordering::Relaxed) == state)
        };
        // A requested entry can have been claimed by a title thread ([`claim`]).
        if let Some(p) = take(&mut self.requested, REQUESTED) {
            chunked::TITLE_WANTS.fetch_add(1, Ordering::Relaxed);
            p.queue_state.store(MAKING, Ordering::Relaxed);
            return Some((p, false, true));
        }
        let mut found = None;
        let busy = chunked::AHEAD_BUSY.load(Ordering::Relaxed);
        let title = chunked::TITLE_WANTS.load(Ordering::Relaxed) != 0;
        if !title && busy < chunked::AHEAD_NEAR_WORKERS {
            found = take(&mut self.near, NEAR).map(|p| (p, true));
        }
        if found.is_none() && !title && busy < chunked::AHEAD_FAR_WORKERS {
            found = take(&mut self.far, FAR).map(|p| (p, true));
        }
        if found.is_none() {
            found = self.pop_queued().map(|p| (p, false));
        }
        if found.is_none() && !title && BACKGROUND_NOW.load(Ordering::Relaxed) < background_makers() {
            let p = take(&mut self.background, BACKGROUND)?;
            p.queue_state.store(MAKING_BACKGROUND, Ordering::Relaxed);
            BACKGROUND_NOW.fetch_add(1, Ordering::Relaxed);
            return Some((p, false, false));
        }
        let (p, ahead) = found?;
        if ahead {
            chunked::AHEAD_BUSY.fetch_add(1, Ordering::Relaxed);
        }
        p.queue_state.store(MAKING, Ordering::Relaxed);
        Some((p, ahead, false))
    }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
static AVAILABLE: Condvar = Condvar::new();

/// Queues `p`, or puts it ahead of the queued for a draw that asks. Queue
/// changes and worker claims happen under the same lock.
fn start(p: &Arc<Pending>, priority: u8) {
    // An ask looks under the lock ([`Queue::push`]): a worker may be about
    // to release the pipeline it is making ([`Pending::make`]).
    if priority != REQUESTED && p.queue_state.load(Ordering::Relaxed) >= priority {
        return;
    }
    if !workers() {
        if p.queue_state.swap(MAKING, Ordering::Relaxed) == NOT_QUEUED {
            p.make();
        }
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let prev = p.queue_state.load(Ordering::Relaxed);
    if let Some(new) = queue.push(p, priority) {
        // (A background one is counted once asked for.)
        if new && priority != BACKGROUND {
            PEAK.fetch_max(WAITING.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
        }
        if prev == BACKGROUND && priority == REQUESTED {
            note_requested_ahead(p);
        }
        AVAILABLE.notify_one();
    }
}

/// Workers that took a pipeline from the queue and are making it ([`next`]).
static TAKEN: AtomicU64 = AtomicU64::new(0);
/// How many workers make pipelines at once while the title is held at its
/// menu, and after ([`worker_count`]).
static MENU_WORKERS: AtomicU64 = AtomicU64::new(0);
static PLAY_WORKERS: AtomicU64 = AtomicU64::new(0);

/// How many workers may make pipelines at once now: one per logical
/// processor while the title is held at its menu for its pipelines (it has
/// little to do itself there), three quarters after, so play keeps its
/// headroom (the workers make the chunks' and the Atlas' pipelines and the
/// title's new ones in play). The workers above it wait in [`next`]; each
/// one that finishes takes the next pipeline itself, so none is left queued.
fn active_workers() -> u64 {
    let menu = HOLD.load(Ordering::Relaxed);
    let n = if menu { &MENU_WORKERS } else { &PLAY_WORKERS };
    let n = n.load(Ordering::Relaxed);
    let world = WORLD_WORKERS.load(Ordering::Relaxed);
    workers_now(n, menu, world, world != 0 && crate::capture::in_world())
}

/// `LARP_PLAY_COMPILERS=<n>` (test switch, default off; `2` in the A/B):
/// once the title's world is in (a frame of 500 draws or more presented,
/// `crate::capture::in_world`, after the menu's hold), at most `n` workers
/// make pipelines at once, a third tier after the menu's and the loading's
/// ([`active_workers`]). In play the workers make the few pipelines the
/// title creates there and the chunks' ahead of their use; a dozen compiles
/// in the driver at once take CPU and memory the title's own threads want
/// (larping-clanker's larp PR #3740, there after the render phases were
/// built). `LARP_PRELOAD_THREADS` keeps setting the menu's and loading's
/// counts. 0: off.
static WORLD_WORKERS: AtomicU64 = AtomicU64::new(0);

/// The workers that may make pipelines at once: `n` (the menu's or the
/// loading's, [`worker_count`]), at most `world` ([`WORLD_WORKERS`], 0: no
/// limit) once `in_world` and the menu's hold is over; at least one.
fn workers_now(n: u64, menu: bool, world: u64, in_world: bool) -> u64 {
    let n = if !menu && in_world && world > 0 { n.min(world) } else { n };
    n.max(1)
}

/// [`WORLD_WORKERS`] as `LARP_PLAY_COMPILERS` asks: a count 1 to 32, else 0.
fn world_workers_asked(v: Option<&str>) -> u64 {
    v.and_then(|v| v.trim().parse::<u64>().ok()).filter(|n| (1..=32).contains(n)).unwrap_or(0)
}

/// The next pipeline for worker `worker` to make; what it took before is made
/// ([`Queue::done`]).
fn next(worker: usize) -> (Arc<Pending>, bool, bool) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    queue.done(worker);
    loop {
        if TAKEN.load(Ordering::Relaxed) < active_workers()
            && let Some(p) = queue.pop(worker)
        {
            TAKEN.fetch_add(1, Ordering::Relaxed);
            return p;
        }
        queue = AVAILABLE.wait(queue).unwrap_or_else(|e| e.into_inner());
    }
}

/// How many workers make pipelines, at the menu and in play
/// ([`active_workers`]): while the title is held at its menu for its
/// pipelines ([`holding_input`]), one per logical processor the process may
/// run on, 2 to 32 (`crate::cpus::Pool::MenuPipelines`, uwutaube's PR #261:
/// on an 8-core, 16-thread PC 500 compute pipelines the driver had never
/// seen took 141-150 s with 8 workers, 114 s with 12, 93-101 s with 16 and
/// 96 s with 24 or 32); after it three quarters of them, 2 to 24, as
/// before. A worker is busy for the whole of a compile (the driver's
/// compiler runs on the calling thread), and the whole set is made while the
/// title stands at its menu, where it has little to do itself. On a 32-thread PC (16 cores) the
/// driver's compiles run side by side, at a cost each: the 176 compute
/// pipelines over 0.2 s that one run made one or two at a time took 344 s
/// there, 427 s with eight in flight (1.24 times as long each)
/// and 710 s with 24 (an offline warm of that time on an empty cache, our
/// translation on the same threads, 2.06 times): 8 / 1.24 = 6.5 and
/// 24 / 2.06 = 11.7 compiles' worth at once. Offline, 32 threads made the
/// 83,579 listed pipelines anew in 253 s.
fn worker_count() -> (usize, usize) {
    // `LARP_PRELOAD_THREADS` (a count or low/medium/high/max of the process's processors)
    // wins, at the menu and in play; else the pools' sizes from `cpus` (`LARP_THREADS_AUTO`;
    // `=0`: as many at the menu as in play, as before).
    let logical = crate::cpus::usable();
    let auto = || crate::cpus::threads(crate::cpus::Pool::Pipelines);
    let menu = || crate::cpus::threads(crate::cpus::Pool::MenuPipelines);
    let env_val = std::env::var("LARP_PRELOAD_THREADS")
        .or_else(|_| std::env::var("LARP_PRELOAD_CPU"))
        .ok();
    let workers = match env_val.as_deref().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("low") => (logical / 4).max(1),
        Some("medium" | "med") => (logical / 2).max(2),
        Some("high") => (logical * 3 / 4).clamp(2, 24),
        Some("max" | "full") => logical.clamp(2, 32),
        Some(n) => n.parse::<usize>().ok().map(|v| v.clamp(1, 32)).unwrap_or_else(auto),
        None => auto(),
    };
    let at_the_menu = if env_val.is_none() { menu().max(workers) } else { workers };
    tracing::info!(workers = at_the_menu, in_play = workers, "host pipeline workers: started (all of them while the title is held at its menu)");
    (at_the_menu, workers)
}

/// The pipeline workers' stack size, if not the default (2 MiB).
///
/// The host driver compiles on these threads: under Wine, vkd3d-proton's
/// DXIL to SPIR-V translation recurses deep enough to pass 2 MiB on some of
/// the title's programs (taken from the Darner fork, `0a7cc751e`).
/// `LARP_WORKER_STACK_MB=<n>` sets it (`0`: the default); unset, 64 MiB
/// under Wine, the default elsewhere. Reserved, not committed: it costs
/// address space, not memory.
fn worker_stack() -> Option<usize> {
    let mb = std::env::var("LARP_WORKER_STACK_MB").ok().and_then(|v| v.trim().parse::<usize>().ok());
    match mb {
        Some(0) => None,
        Some(mb) => Some(mb.min(1024) << 20),
        None => crate::host::on_wine().then_some(64 << 20),
    }
}

/// What Windows has free of commit and of physical memory, in bytes.
fn memory_free() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain data, its length set before the call.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: a valid, sized structure.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some((m.ullAvailPageFile, m.ullAvailPhys))
}

/// [`wait_for_memory`]'s thresholds: commit and physical memory free under
/// which workers past the first two stop taking pipelines, and what lets them
/// go again (vodka's: 4 and 6 GiB of commit, 2 and 3 GiB of memory).
const COMMIT_LOW: u64 = 4 << 30;
const COMMIT_RESUME: u64 = 6 << 30;
const PHYS_LOW: u64 = 2 << 30;
const PHYS_RESUME: u64 = 3 << 30;

/// Whether `free` (commit, physical) is too low for more than two compilers.
fn memory_low(free: (u64, u64)) -> bool {
    free.0 < COMMIT_LOW || free.1 < PHYS_LOW
}

/// Whether `free` (commit, physical) lets the held workers go again.
fn memory_recovered(free: (u64, u64)) -> bool {
    free.0 >= COMMIT_RESUME && free.1 >= PHYS_RESUME
}

/// Workers held by [`wait_for_memory`] now, and their time held in ms since the start.
static MEMORY_HELD: AtomicUsize = AtomicUsize::new(0);
static MEMORY_HELD_MS: AtomicU64 = AtomicU64::new(0);

/// `LARP_PIPELINE_COMMIT_GUARD` (on unless `=0`). Ported from GIMZZY's larp (V4.6 and V4.7,
/// `pipeline/make.rs` `wait_for_commit`, GPL-3.0-or-later), which took it from skuza-oss/vodka
/// 5120b1b (#129, commit) and 0.5.4 (#239, physical memory: a 32 GB PC with commit to spare
/// still thrashed its page file while the listed pipelines were compiled, the compilers having
/// taken the physical memory).
///
/// While the title is held at its menu and the listed pipelines are made (the first start
/// after a change of the translation: tens of thousands, 16 compilers at once on an 8-core,
/// 16-thread PC), workers past the first two wait before they take a pipeline while commit
/// runs under 4 GiB or physical memory under 2 GiB, until 6 and 3 GiB are free again or the
/// hold ends. A waiting worker holds no pipeline, so nothing waits on it; the first two go on.
/// The pipelines made are the same, only fewer at once: the picture does not change.
fn wait_for_memory(worker: usize) {
    if worker < 2 || !HOLD.load(Ordering::Relaxed) {
        return;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| crate::switch_on("LARP_PIPELINE_COMMIT_GUARD")) {
        return;
    }
    let Some(free) = memory_free().filter(|&free| memory_low(free)) else { return };
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            commit_mb = free.0 >> 20,
            memory_mb = free.1 >> 20,
            "host pipeline workers: Windows is low on memory, compiling with two until it recovers \
             (LARP_PIPELINE_COMMIT_GUARD, said once; the held time is in the line when they go again)"
        );
    }
    let began = Instant::now();
    MEMORY_HELD.fetch_add(1, Ordering::Relaxed);
    while HOLD.load(Ordering::Relaxed) && !memory_free().is_some_and(memory_recovered) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
    let all_ms = MEMORY_HELD_MS.fetch_add(ms, Ordering::Relaxed).saturating_add(ms);
    if MEMORY_HELD.fetch_sub(1, Ordering::Relaxed) == 1 {
        let now = memory_free().unwrap_or_default();
        tracing::info!(
            held_ms_all_workers = all_ms,
            commit_mb = now.0 >> 20,
            memory_mb = now.1 >> 20,
            "host pipeline workers: memory recovered or the hold ended, all of them compile again"
        );
    }
}

/// `p` made on a worker (`chunked::timed_make`), a panic in it caught
/// (`LARP_MAKE_PANIC_GUARD`, on unless `=0`; from GIMZZY's larp V4.7
/// `make_guarded`, after Legend 9439cdb, GPL-3.0-or-later): the pipeline is
/// left out (made `None`, as one [`left_out`] is), whoever waits for it is
/// woken, and the worker goes on. Uncaught, the panic ended the worker's
/// thread, and a draw or the menu's hold waiting for that pipeline waited for
/// good. Nothing changes where nothing panics.
fn make_on_worker(p: &Pending) {
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| crate::switch_on("LARP_MAKE_PANIC_GUARD")) {
        make_guarded(p, || chunked::timed_make(p, false));
    } else {
        chunked::timed_make(p, false);
    }
}

/// [`make_on_worker`]'s guard around `make`: whether it panicked.
fn make_guarded(p: &Pending, make: impl FnOnce()) -> bool {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)).is_ok() {
        return false;
    }
    tracing::error!(pipeline = %p.key, "host pipeline worker: a make panicked, the pipeline is left out (LARP_MAKE_PANIC_GUARD)");
    p.made.set(None);
    let (lock, done) = &DONE;
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    done.notify_all();
    true
}

/// Starts the workers ([`worker_count`]) on first use.
fn workers() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(|| {
        let mut running = false;
        let (workers, in_play) = worker_count();
        MENU_WORKERS.store(workers as u64, Ordering::Relaxed);
        PLAY_WORKERS.store(in_play as u64, Ordering::Relaxed);
        let world = world_workers_asked(std::env::var("LARP_PLAY_COMPILERS").ok().as_deref());
        if world > 0 {
            WORLD_WORKERS.store(world, Ordering::Relaxed);
            tracing::info!(in_world = world, "LARP_PLAY_COMPILERS: at most {world} pipeline workers make pipelines at once once the world is in");
        }
        crate::cpus::bulk_pool("pipeline makers", workers);
        for i in 0..workers {
            let mut builder = std::thread::Builder::new().name(format!("larp-pipelines-{i}"));
            if let Some(stack) = worker_stack() {
                builder = builder.stack_size(stack);
            }
            let spawned = builder.spawn(move || {
                    // Below the title's own threads (loading, recording).
                    // SAFETY: a plain call on our own thread.
                    unsafe {
                        use windows::Win32::System::Threading::*;
                        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                    }
                    // `LARP_BULK_CORES`: off a hybrid PC's fast cores.
                    crate::cpus::bulk_thread("pipeline makers");
                    meshwarm::worker_started();
                    loop {
                        // `LARP_PIPELINE_COMMIT_GUARD`: past the first two, none taken while memory is short at the menu.
                        wait_for_memory(i);
                        let asked = Instant::now();
                        let (p, made_ahead, for_title) = next(i);
                        crate::cpus::bulk_thread("pipeline makers");
                        let began = Instant::now();
                        BUSY.fetch_add(1, Ordering::Relaxed);
                        let background = p.queue_state.load(Ordering::Relaxed) == MAKING_BACKGROUND;
                        make_on_worker(&p);
                        BUSY.fetch_sub(1, Ordering::Relaxed);
                        TAKEN.fetch_sub(1, Ordering::Relaxed);
                        if for_title {
                            chunked::title_done();
                        }
                        if background {
                            // Not in `WAITING` ([`BACKGROUND`]).
                            background_made(&p);
                            continue;
                        }
                        if made_ahead {
                            // Not in `WAITING` ([`ahead`]); a worker held back by the
                            // limit of those made ahead may take the next.
                            chunked::AHEAD_BUSY.fetch_sub(1, Ordering::Relaxed);
                            super::chunks::made_ahead();
                            AVAILABLE.notify_all();
                            continue;
                        }
                        let ns = |d: Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
                        WORKER_NS[0].fetch_add(ns(began - asked), Ordering::Relaxed);
                        WORKER_NS[1].fetch_add(ns(began.elapsed()), Ordering::Relaxed);
                        finished();
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "host pipeline workers: one not started");
            } else {
                WORKERS.fetch_add(1, Ordering::Relaxed);
                running = true;
            }
        }
        running
    })
}

/// A worker made `p`, a [`BACKGROUND`] one: it stands as made (`MAKING`),
/// and the last of them says so.
fn background_made(p: &Pending) {
    let queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    p.queue_state.store(MAKING, Ordering::Relaxed);
    BACKGROUND_NOW.fetch_sub(1, Ordering::Relaxed);
    AVAILABLE.notify_one();
    let made = BACKGROUND_MADE.fetch_add(1, Ordering::Relaxed) + 1;
    let left = queue.background.iter().any(|q| q.queue_state.load(Ordering::Relaxed) == BACKGROUND);
    drop(queue);
    if BACKGROUND_NOW.load(Ordering::Relaxed) == 0 && !left {
        tracing::info!(
            made,
            deferred = BACKGROUND_QUEUED.load(Ordering::Relaxed),
            requested_ahead_at_the_menu = REQUESTED_AHEAD[0].load(Ordering::Relaxed),
            requested_ahead_in_play = REQUESTED_AHEAD[1].load(Ordering::Relaxed),
            dispatches_dropped = DEFERRED_DROPS.load(Ordering::Relaxed),
            "pipelines: the deferred compute pipelines are made, behind the rest (LARP_DEFER_UNUSED_COMPUTE)"
        );
    }
}

/// The workers' time since the start, in ns: waiting for a pipeline to
/// make, and making them (of which the translations' and the host's are
/// `TRANSLATION_NS` and the blobs' counts). Read by [`say_drained`].
static WORKER_NS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The most pipelines waiting at once since the workers last ran out.
static PEAK: AtomicU64 = AtomicU64::new(0);

/// The workers ran out of work: the "host pipelines: all made" line, after
/// a batch of 10 or more.
fn say_drained() {
    use super::blobs::{LOADED, MADE};
    if PEAK.swap(0, Ordering::Relaxed) >= 10 {
        tracing::debug!(
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed),
            kept_for_draws = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
            kept_compute = KEPT_COMPUTE.load(Ordering::Relaxed),
            released_unasked = RELEASED.load(Ordering::Relaxed),
            not_made_blob_on_disk = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
            lasting_waits_kept = KEPT[0].load(Ordering::Relaxed),
            lasting_waits_lost = KEPT[1].load(Ordering::Relaxed),
            lasting_wait_ms = KEPT_MS.load(Ordering::Relaxed),
            created_graphics = CREATED[0].load(Ordering::Relaxed),
            created_compute = CREATED[1].load(Ordering::Relaxed),
            short_wait_episodes = SHORT[0].load(Ordering::Relaxed),
            short_wait_episode_ms = SHORT[1].load(Ordering::Relaxed),
            watchdog_feeds = FEEDS.load(Ordering::Relaxed),
            resident_gb = format_args!("{:.1}", crate::host::private_resident() as f64 / 1e9),
            workers_waiting_s = WORKER_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            workers_making_s = WORKER_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            translating_s = super::TRANSLATION_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            waiting_for_translations_s =
                super::TRANSLATION_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            "host pipelines: all made"
        );
        let [passed, front] = [&SHADER_ONCE[0], &SHADER_ONCE[1]].map(|n| n.load(Ordering::Relaxed));
        if passed + front > 0 {
            tracing::info!(
                taken_past_the_front = passed,
                taken_beside_a_compile = front,
                "host pipelines: queued ones taken out of order so that no new shader is compiled by two workers \
                 at once (LARP_PIPELINE_SHADER_ONCE; totals since the start)"
            );
        }
    }
}

/// Breakable-glass alpha prepass pixel shader that crashes AMD's `amdxc64`
/// shader compiler on RX 9060 XT / 9070 XT (RDNA 3/4). Skipped automatically
/// on AMD GPUs unless `LARP_AMD_GLASS_PREPASS=1`.
const AMD_GLASS_PREPASS: &str = "cad3ecfdcdcf2a7d";

/// Shader hashes whose pipelines are skipped via `LARP_LEAVE_OUT=<hash>[,...]`.
fn leave_out() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        std::env::var("LARP_LEAVE_OUT")
            .unwrap_or_default()
            .split(',')
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .collect()
    })
}

fn amd_glass_left_out(shaders: &[Arc<Shader>]) -> bool {
    static KEEP: OnceLock<bool> = OnceLock::new();
    if *KEEP.get_or_init(|| std::env::var_os("LARP_AMD_GLASS_PREPASS").is_some_and(|v| v == "1")) {
        return false;
    }
    static IS_AMD: OnceLock<bool> = OnceLock::new();
    let is_amd = *IS_AMD.get_or_init(|| crate::host::host().is_some_and(|h| h.is_amd()));
    is_amd && shaders.iter().any(|s| s.hash.eq_ignore_ascii_case(AMD_GLASS_PREPASS))
}

fn left_out(shaders: &[Arc<Shader>]) -> Option<&'static str> {
    if !leave_out().is_empty() && shaders.iter().any(|s| leave_out().contains(&s.hash)) {
        return Some("named in LARP_LEAVE_OUT");
    }
    if amd_glass_left_out(shaders) {
        return Some("AMD amdxc64 breakable-glass prepass crash workaround (LARP_AMD_GLASS_PREPASS=1 with LARP_DEV=1 keeps it)");
    }
    None
}

/// `LARP_PRELOAD=1` (off unless set): the run only makes the pipelines the
/// list of earlier runs names, then leaves before any input, once the
/// list and the blobs are on disk; the next start finds them all and its
/// hold at the menu is short. `LARP_PRELOAD_FLUSH_S` (default 10): how long
/// it waits for the blob writer before leaving.
fn preload_done(made: u64) {
    super::blobs::save_created();
    // The blobs are written by their own thread: give it time to drain.
    std::thread::sleep(Duration::from_secs(
        std::env::var("LARP_PRELOAD_FLUSH_S").ok().and_then(|s| s.trim().parse().ok()).unwrap_or(10),
    ));
    tracing::info!(made, "pipelines: preload done, leaving");
    std::process::exit(0);
}

/// Whether `LARP_PRELOAD`'s value asks for a preload run, which leaves
/// before any input: only `1` (or `on`, `true`, `yes`), case and
/// surrounding spaces aside; `0`, empty or anything else is a normal run.
fn preload_asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `LARP_PLAY_COMPILERS`: the third tier only once the world is in and
    /// the hold is over; never more than the tier below it; off at 0.
    #[test]
    fn play_compilers_cap_only_in_the_world() {
        // (n, menu, world, in_world) -> workers
        assert_eq!(workers_now(16, true, 2, true), 16);
        assert_eq!(workers_now(12, false, 2, false), 12);
        assert_eq!(workers_now(12, false, 2, true), 2);
        assert_eq!(workers_now(12, false, 0, true), 12);
        assert_eq!(workers_now(1, false, 2, true), 1);
        assert_eq!(workers_now(0, false, 0, false), 1);
        assert_eq!(world_workers_asked(None), 0);
        assert_eq!(world_workers_asked(Some("2")), 2);
        assert_eq!(world_workers_asked(Some(" 3 ")), 3);
        assert_eq!(world_workers_asked(Some("0")), 0);
        assert_eq!(world_workers_asked(Some("99")), 0);
        assert_eq!(world_workers_asked(Some("on")), 0);
    }

    #[test]
    fn quad_variants_by_target_set_only_when_asked_for() {
        use QuadRule::{Keys, Targets};
        // (made, asked, used_before, same_targets) -> [keys, targets]
        let cases = [
            ((true, true, false, false), [true, true]),
            ((true, false, true, false), [true, true]),
            ((true, false, false, false), [false, false]),
            ((true, false, false, true), [false, true]),
            ((false, true, false, false), [false, true]),
            ((false, false, true, true), [false, true]),
            ((false, false, false, false), [false, false]),
        ];
        for ((made, asked, used, same), want) in cases {
            let got = [Keys, Targets].map(|rule| quad_ahead(rule, made, asked, || used, || same));
            assert_eq!(got, want, "{:?}", (made, asked, used, same));
        }
    }

    #[test]
    fn preload_runs_only_when_asked_for() {
        assert!(!preload_asked(None));
        // `set LARP_PRELOAD=0 && larp ...` in cmd keeps the space before `&&`.
        for off in ["0", "0 ", " 0", "", " ", "off", "OFF", "false", "no"] {
            assert!(!preload_asked(Some(off)), "{off:?}");
        }
        for on in ["1", " 1 ", "on", "True", "yes"] {
            assert!(preload_asked(Some(on)), "{on:?}");
        }
    }

    /// Background ones come after every other, at most
    /// [`background_makers`] at once and not while the title wants a make; one
    /// asked for leaves the background for the front.
    #[test]
    fn background_ones_wait_behind_the_rest() {
        let made = || Arc::new(Pending::new(Vec::new(), None));
        let (b1, q, b2, asked) = (made(), made(), made(), made());
        let mut queue = Queue::new();
        chunked::TITLE_WANTS.store(0, Ordering::Relaxed);
        // As many making in the background as may, but one.
        BACKGROUND_NOW.store(background_makers() - 1, Ordering::Relaxed);
        for (p, priority) in [(&b1, BACKGROUND), (&q, QUEUED), (&b2, BACKGROUND), (&asked, BACKGROUND)] {
            assert_eq!(queue.push(p, priority), Some(true));
        }
        let next = |queue: &mut Queue| queue.pop(0).map(|(p, ahead, title)| (Arc::as_ptr(&p), ahead, title));
        assert_eq!(next(&mut queue), Some((Arc::as_ptr(&q), false, false)));
        assert_eq!(queue.push(&asked, REQUESTED), Some(true), "counted once asked for");
        assert_eq!(next(&mut queue), Some((Arc::as_ptr(&asked), false, true)));
        assert_eq!(asked.queue_state.load(Ordering::Relaxed), MAKING);
        chunked::TITLE_WANTS.store(1, Ordering::Relaxed);
        assert_eq!(next(&mut queue), None, "not while the title wants a make");
        chunked::TITLE_WANTS.store(0, Ordering::Relaxed);
        assert_eq!(next(&mut queue), Some((Arc::as_ptr(&b1), false, false)));
        assert_eq!(b1.queue_state.load(Ordering::Relaxed), MAKING_BACKGROUND);
        // Every background maker is busy: b2 waits.
        assert_eq!(next(&mut queue), None);
        BACKGROUND_NOW.fetch_sub(1, Ordering::Relaxed);
        assert_eq!(next(&mut queue), Some((Arc::as_ptr(&b2), false, false)));
        // The passed-over entry of the one asked for is gone with it.
        BACKGROUND_NOW.fetch_sub(1, Ordering::Relaxed);
        assert_eq!(next(&mut queue), None);
        // Queued or background again while being made: not taken twice.
        assert_eq!(queue.push(&b2, QUEUED), None);
        assert_eq!(queue.push(&b2, REQUESTED), None);
        BACKGROUND_NOW.store(0, Ordering::Relaxed);
    }

    /// `LARP_PIPELINE_SHADER_ONCE` (larpcity #4434's test, fitted): the queued lane
    /// passes over a pipeline whose new shader another worker is compiling, takes the
    /// front one when there is none to pass to, and a quad mask variant shares its base's
    /// mesh program, not its pixel one.
    #[test]
    fn queued_lane_passes_over_a_shader_another_worker_compiles_first() {
        if !shader_once() {
            return;
        }
        let shader = |stage: &'static str, name: &str| {
            super::super::shader(stage, format!("larp-test {stage} {name} (shader once)").as_bytes())
        };
        let [m1, m2, m3, m4] = ["m1", "m2", "m3", "m4"].map(|n| shader("mesh", n));
        let [pa, pb, pc, pd, pf, pg] = ["pa", "pb", "pc", "pd", "pf", "pg"].map(|n| shader("pixel", n));
        let of = |m: &Arc<Shader>, p: &Arc<Shader>| Arc::new(Pending::new(vec![m.clone(), p.clone()], None));
        let names = |p: &Pending| {
            let id = |s: &Arc<Shader>| {
                [(&m1, "m1"), (&m2, "m2"), (&m3, "m3"), (&m4, "m4"), (&pa, "pa"), (&pb, "pb"), (&pc, "pc")]
                    .into_iter()
                    .chain([(&pd, "pd"), (&pf, "pf"), (&pg, "pg")])
                    .find(|(k, _)| Arc::ptr_eq(k, s))
                    .map_or("?", |(_, n)| n)
            };
            p.shaders.iter().map(id).collect::<Vec<_>>().join("+")
        };
        // (Nothing asked for here: `chunked::TITLE_WANTS` is another test's.)
        let mut queue = Queue::new();
        let took = |queue: &mut Queue, worker: usize| {
            queue.done(worker);
            let (p, _, _) = queue.pop(worker).expect("a pipeline queued");
            names(&p)
        };
        let [a1, a2, b1, c1] = [of(&m1, &pa), of(&m1, &pb), of(&m2, &pc), of(&m3, &pd)];
        for p in [&a1, &a2, &b1, &c1] {
            queue.push(p, QUEUED);
        }
        assert_eq!(took(&mut queue, 0), "m1+pa");
        // m1 is being compiled by worker 0: a2 waits, not compiled twice.
        assert_eq!(took(&mut queue, 1), "m2+pc");
        // Worker 0 made a1: m1 is compiled, a2 is next again, in order.
        assert_eq!(took(&mut queue, 0), "m1+pb");
        assert_eq!(took(&mut queue, 1), "m3+pd");
        // With none to pass to, the front one is made anyway.
        let [e1, e2] = [of(&m4, &pf), of(&m4, &pg)];
        queue.push(&e1, QUEUED);
        queue.push(&e2, QUEUED);
        assert_eq!(took(&mut queue, 0), "m4+pf");
        assert_eq!(took(&mut queue, 1), "m4+pg");
        assert!(queue.pop(2).is_none());
        // A quad mask variant shares its base's mesh program, not its pixel one.
        let quad = Pending::quad_of(&a1);
        let [base, variant] = [a1.stage_keys().collect::<Vec<_>>(), quad.stage_keys().collect::<Vec<_>>()];
        assert_eq!(base[0], variant[0]);
        assert_ne!(base[1], variant[1]);
    }

    /// Off (the default), a compute pipeline is never put in the background.
    #[test]
    fn nothing_is_deferred_unless_asked() {
        if std::env::var_os("LARP_DEFER_UNUSED_COMPUTE").is_none() {
            assert!(!defer_unused());
            assert!(!background(&Pending::new(Vec::new(), None)));
        }
    }

    #[test]
    fn parse_wait_budget_handles_opt_in_values() {
        assert_eq!(parse_wait_budget(None), None);
        assert_eq!(parse_wait_budget(Some("")), None);
        assert_eq!(parse_wait_budget(Some("0")), None);
        assert_eq!(parse_wait_budget(Some(" 0 ")), None);
        assert_eq!(parse_wait_budget(Some("-5")), None);
        assert_eq!(parse_wait_budget(Some("invalid")), None);
        assert_eq!(parse_wait_budget(Some("8")), Some(Duration::from_millis(8)));
        assert_eq!(parse_wait_budget(Some(" 12 ")), Some(Duration::from_millis(12)));
    }

    /// `LARP_PIPELINE_COMMIT_GUARD`: held on either kind of memory short, let
    /// go only once both are back (a gap between, so it does not flap).
    #[test]
    fn the_memory_guard_holds_on_either_and_lets_go_on_both() {
        const G: u64 = 1 << 30;
        assert!(!memory_low((20 * G, 10 * G)));
        assert!(memory_low((3 * G, 10 * G)), "commit short");
        assert!(memory_low((20 * G, G)), "physical memory short");
        assert!(!memory_recovered((5 * G, 10 * G)), "commit between the two");
        assert!(!memory_recovered((20 * G, 2 * G + G / 2)), "memory between the two");
        assert!(memory_recovered((6 * G, 3 * G)));
        assert!(memory_free().is_some_and(|(commit, phys)| commit > 0 && phys > 0));
    }

    /// `LARP_MAKE_PANIC_GUARD`: a make that panics leaves the pipeline out
    /// (`None`, as a left-out one) instead of ending the worker.
    #[test]
    fn a_panicking_make_leaves_the_pipeline_out() {
        let p = Pending::new(Vec::new(), None);
        assert!(!make_guarded(&p, || ()));
        assert!(p.made.get().is_none(), "a make that returns sets nothing here");
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let panicked = make_guarded(&p, || panic!("a make that panics"));
        std::panic::set_hook(hook);
        assert!(panicked);
        assert!(matches!(p.made.get(), Some(None)));
    }

    /// `LARP_PIPELINE_BUDGET_FIX` (on by default): an older frame takes nothing and leaves the newest
    /// frame's count; the newest frame takes what is left; a newer one begins anew.
    #[test]
    fn the_newest_frame_owns_the_budget() {
        let budget = Duration::from_millis(500);
        let mut spent = (u64::MAX, Duration::ZERO);
        assert_eq!(budget_take_newest(&mut spent, budget, 11), budget);
        spent.1 = Duration::from_millis(200);
        assert_eq!(budget_take_newest(&mut spent, budget, 10), Duration::ZERO);
        assert_eq!(spent, (11, Duration::from_millis(200)));
        assert_eq!(budget_take_newest(&mut spent, budget, 11), Duration::from_millis(300));
        assert_eq!(budget_take_newest(&mut spent, budget, 11), Duration::ZERO);
        assert_eq!(budget_take_newest(&mut spent, budget, 12), budget);
        assert_eq!(spent, (12, budget));
    }

    /// Two threads on frames N + 1 and N: with the fix the one on N gets no budget while
    /// N + 1's is taken (and does not begin N's anew); 1.4's run (the switch off) gives it a
    /// whole budget, the bug.
    #[test]
    fn threads_on_adjacent_frames_cannot_reset_each_others_budget() {
        use std::sync::mpsc;
        let budget = Duration::from_millis(500);
        for fixed in [true, false] {
            let spent: Arc<Mutex<(u64, Duration)>> = Arc::new(Mutex::new((u64::MAX, Duration::ZERO)));
            let run = move |s: &Mutex<(u64, Duration)>, frame: u64, f: &mut dyn FnMut(Duration)| {
                if fixed {
                    run_with_newest_frame_budget(s, budget, frame, f);
                } else {
                    run_with_frame_budget(s, budget, frame, f);
                }
            };
            let (taken_tx, taken_rx) = mpsc::channel();
            let (go_tx, go_rx) = mpsc::channel::<()>();
            let newer = {
                let spent = spent.clone();
                std::thread::spawn(move || {
                    run(&spent, 8, &mut |left| {
                        taken_tx.send(left).unwrap();
                        go_rx.recv().unwrap();
                    });
                })
            };
            // Frame 8's thread holds the whole budget while it waits.
            assert_eq!(taken_rx.recv().unwrap(), budget);
            let mut older = None;
            run(&spent, 7, &mut |left| older = Some(left));
            let mut same = None;
            run(&spent, 8, &mut |left| same = Some(left));
            go_tx.send(()).unwrap();
            newer.join().unwrap();
            if fixed {
                assert_eq!(older, None, "a thread on the older frame waited");
                assert_eq!(same, None, "frame 8's budget was given twice");
                assert_eq!(spent.lock().unwrap().0, 8);
            } else {
                // 1.4: frame 7 began its budget anew over frame 8's, and frame 8 again over 7's.
                assert_eq!(older, Some(budget));
                assert_eq!(same, Some(budget));
            }
        }
    }

    /// On by default since 1.4.1: unset, `1` or `on` is the fix; `0` or `off` is 1.4's run.
    #[test]
    fn budget_fix_is_on_unless_turned_off() {
        use std::ffi::OsStr;
        let on = |v: Option<&str>| budget_fix_from(v.map(OsStr::new));
        assert!(on(None) && on(Some("1")) && on(Some(" on ")));
        assert!(!on(Some("0")) && !on(Some(" 0 ")) && !on(Some("off")));
    }

    /// With the switch unset the budget is the newest frame's: a thread on an older frame,
    /// between two of the newer one's, gets none.
    #[test]
    fn budget_switch_unset_is_the_fix() {
        if std::env::var_os("LARP_PIPELINE_BUDGET_FIX").is_some() {
            return;
        }
        assert!(budget_fix());
        let budget = Duration::from_millis(2);
        let spent = Mutex::new((u64::MAX, Duration::ZERO));
        let mut frames = Vec::new();
        for frame in [5, 4, 5] {
            run_in_budget(&spent, budget, frame, |_| frames.push(frame));
        }
        assert!(!frames.contains(&4), "the older frame waited: {frames:?}");
        assert_eq!(spent.lock().unwrap().0, 5);
    }

    /// With `0`, 1.4's run: frames that alternate each begin the budget anew.
    #[test]
    fn budget_switch_off_is_the_old_run() {
        let budget = Duration::from_millis(2);
        let spent = Mutex::new((u64::MAX, Duration::ZERO));
        let mut given = Vec::new();
        for frame in [5, 4, 5] {
            run_with_frame_budget(&spent, budget, frame, |left| given.push(left));
        }
        assert_eq!(given, [budget; 3]);
    }
}

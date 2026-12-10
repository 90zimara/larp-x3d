//! `LARP_TEX_EARLY=1` (off by default; larpcity/larp #3092 by muffincobra,
//! GPL-3.0-or-later): a mip handle's host texture is made ahead of the
//! drain that records its upload (`Host::mips_send`), on one thread of its
//! own (`larp-mips-textures`), once its upload was detiled
//! (`crate::mips::landed`) or a loaded texture's was
//! (`crate::mips::hand_out_loaded`).
//!
//! Without it the drain makes each texture the first time it records its
//! upload, on the submit thread, in the middle of recording a list: tens of
//! microseconds each, thousands at once while the city streams in.
//! `LARP_TEX_AHEAD=1` makes them on the sixteen storage threads instead,
//! where all of them wait on the allocator's lock (`crate::texheap`) at
//! once; this funnels every making through one thread, and bounds what is
//! made ahead of the drain: at most [`EARLY_MOST`] textures wait to be made
//! or, made, wait for their drain, and at most [`EARLY_BYTES_MOST`] bytes of
//! them. Past that, or with no thread, the drain makes the texture as
//! before. A making early the host has no memory for is not kept: the drain
//! tries again. With both switches on, this one is taken.
//!
//! Off, nothing here runs: [`on`] is read before every use.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::texevents::Hosted;

/// `LARP_TEX_EARLY=1`, read once.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_TEX_EARLY");
        if on {
            tracing::info!(
                "mip handles: textures are made ahead of their drain on one thread of their own, at most {EARLY_MOST} \
                 and {} MB waiting (LARP_TEX_EARLY=1)",
                EARLY_BYTES_MOST >> 20
            );
        }
        on
    })
}

/// Textures that wait to be made early, or made early wait for their
/// drain, at most ([`give`]): bounds what making early puts on the card
/// ahead of the drain. The drive that streamed the city in drained about 56
/// a frame.
pub(crate) const EARLY_MOST: u64 = 256;

/// Bytes of textures made early and waiting for their drain, at most
/// ([`give`]): what making early may put on the card ahead of the drain,
/// whatever their sizes (the count alone would let 256 large ones through).
/// Under 1% of a card of 8 GB.
pub(crate) const EARLY_BYTES_MOST: u64 = 64 << 20;

/// What a [`Hosted`] keeps for making its texture early: the slot the
/// texture made early waits in for `made` to take it, and where making it
/// early stands.
#[derive(Default)]
pub(crate) struct Slot {
    pub(crate) early: Early<(ID3D12Resource, u64)>,
    pub(crate) track: EarlyTrack,
}

/// Has `hosted`'s host texture made ahead of the drain that records its
/// upload. Made on one thread of its own ([`Ahead`]), not here: the threads
/// that detile reads are the storage threads, sixteen of them, and all
/// making textures at once they wait on the allocator's lock about five
/// times as long as one alone.
///
/// Each is given once, and at most [`EARLY_MOST`] wait to be made, or
/// wait for their drain once made early; past that, and if there is no
/// thread, it is left to the drain.
pub(crate) fn give(hosted: &Arc<Hosted>) {
    if hosted.made().is_some() || hosted.unmade() || !hosted.early().track.give() {
        return;
    }
    static MAKER: OnceLock<Option<Ahead<Arc<Hosted>>>> = OnceLock::new();
    let maker = MAKER.get_or_init(|| Ahead::start("larp-mips-textures", EARLY_MOST as usize, make_early));
    let given = maker.as_ref().map_or(Given::Stopped, |maker| maker.give(hosted.clone()));
    if given != Given::Queued {
        add(if given == Given::Full { FULL } else { NO_THREAD });
        hosted.early().track.not_given();
    }
}

/// Makes the texture of one given to [`give`], on its thread.
fn make_early(hosted: Arc<Hosted>) {
    // (Given once, the queue held one reference: one no change or op holds
    // any more needs none.)
    if Arc::strong_count(&hosted) <= 1 {
        add(UNHELD);
        hosted.early().track.dealt_with();
        return;
    }
    // (As many, or as many bytes, made early wait for their drain already,
    // or its size is not known: the drain makes this one, as it would
    // with none made early. Only this thread adds to them: what it lets
    // in stays within both.)
    let room = hosted.bytes_estimate().is_some_and(|bytes| UNDRAINED.has_room(bytes, EARLY_MOST, EARLY_BYTES_MOST));
    if !room {
        let full = UNDRAINED.get().count >= EARLY_MOST;
        add(if full { HELD_BACK } else { HELD_BYTES });
        hosted.early().track.not_given();
        return;
    }
    add(match hosted.make_early() {
        MadeEarly::Made => MADE,
        MadeEarly::NotMade => NOT_MADE,
        MadeEarly::Already => ALREADY,
    });
    hosted.early().track.dealt_with();
}

/// [`Hosted::make_early`]'s making: the texture by `make`, counted in
/// [`UNDRAINED`] under the slot's lock before a drain can take it.
pub(crate) fn make_counted(slot: &Slot, make: impl FnOnce() -> Option<(ID3D12Resource, u64)>) -> MadeEarly {
    make_early_counted(&slot.early, &slot.track, &UNDRAINED, make, |(_, bytes)| *bytes)
}

/// The drain takes what was made early in `slot`, if anything (waiting for
/// a making under way); none is made early from then on.
pub(crate) fn take(slot: &Slot) -> Option<(ID3D12Resource, u64)> {
    let (made, waited) = slot.early.close_timed();
    if let Some(waited) = waited {
        let ns = u64::try_from(waited.as_nanos()).unwrap_or(u64::MAX);
        EARLY_WAITS[0].fetch_add(1, Relaxed);
        EARLY_WAITS[1].fetch_add(ns, Relaxed);
        EARLY_WAITS[2].fetch_max(ns, Relaxed);
    }
    made
}

/// One made early in `slot` had its drain, or went without one.
pub(crate) fn drained(slot: &Slot) {
    slot.track.drained(&UNDRAINED);
}

/// What [`Ahead::give`] did with a thing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Given {
    /// It is done after what was given before it.
    Queued,
    /// As many as the queue holds wait already: not taken.
    Full,
    /// The thread is not running: not taken.
    Stopped,
}

/// Work given from any thread and done on one thread of its own, in the
/// order given, with at most a set number waiting ([`give`]).
struct Ahead<T> {
    to: std::sync::mpsc::SyncSender<T>,
    name: &'static str,
    /// It was said that the thread stopped.
    stop_said: AtomicBool,
}

impl<T: Send + 'static> Ahead<T> {
    /// The thread, named `name`, doing `work` with each thing given, at
    /// most `most` waiting; `None`, said once, if it could not be started.
    /// A panic in `work` is said once and counted, and the thread goes on
    /// to the next thing.
    fn start(name: &'static str, most: usize, work: impl Fn(T) + Send + 'static) -> Option<Ahead<T>> {
        let (to, from) = std::sync::mpsc::sync_channel::<T>(most);
        let run = move || {
            larp_tracy::thread_name(name);
            let mut panics = 0u64;
            while let Ok(thing) = from.recv() {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(thing))).is_err() {
                    panics += 1;
                    if panics == 1 {
                        tracing::error!("{name}: its work panicked; it goes on with the next (said once; counted)");
                    }
                    add(PANICKED);
                }
            }
        };
        match std::thread::Builder::new().name(name.into()).spawn(run) {
            Ok(_) => Some(Ahead { to, name, stop_said: AtomicBool::new(false) }),
            Err(e) => {
                tracing::warn!(error = %e, "{name}: no thread of its own: its work is left undone");
                None
            }
        }
    }

    /// `thing` is done after what was given before it, if it was taken.
    fn give(&self, thing: T) -> Given {
        match self.to.try_send(thing) {
            Ok(()) => Given::Queued,
            Err(std::sync::mpsc::TrySendError::Full(_)) => Given::Full,
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                if !self.stop_said.swap(true, Relaxed) {
                    let name = self.name;
                    tracing::error!("{name}: its thread stopped: its work is left undone from here on (said once)");
                }
                Given::Stopped
            }
        }
    }
}

/// A thing made early, ahead of the one that needs it: that one takes it
/// ([`Early::close`]), waiting for one being made, and from then on none is
/// made early. A making early that fails is not kept.
pub(crate) struct Early<T>(Mutex<EarlyState<T>>);

enum EarlyState<T> {
    /// None yet; one may be made.
    Open,
    /// Made, for the one that needs it to take.
    Made(T),
    /// Taken, or none taken: none is made early.
    Closed,
}

impl<T> Default for Early<T> {
    fn default() -> Self {
        Early(Mutex::new(EarlyState::Open))
    }
}

impl<T> Early<T> {
    /// Makes it with `make`, unless it was made or closed. A `None` from
    /// `make` is not kept: it may be made again.
    fn make(&self, make: impl FnOnce() -> Option<T>) -> MadeEarly {
        // (Held while it is made: a `close` meanwhile waits for it.)
        let mut state = lock(&self.0);
        if !matches!(*state, EarlyState::Open) {
            return MadeEarly::Already;
        }
        match make() {
            Some(made) => {
                *state = EarlyState::Made(made);
                MadeEarly::Made
            }
            None => MadeEarly::NotMade,
        }
    }

    /// The one made early, if any (waiting for one being made); none is
    /// made early from now on.
    pub(crate) fn close(&self) -> Option<T> {
        self.close_timed().0
    }

    /// As [`Early::close`], with how long it waited for a making under
    /// way (`None`: it did not wait).
    fn close_timed(&self) -> (Option<T>, Option<std::time::Duration>) {
        let (mut state, waited) = match self.0.try_lock() {
            Ok(state) => (state, None),
            Err(std::sync::TryLockError::Poisoned(e)) => (e.into_inner(), None),
            Err(std::sync::TryLockError::WouldBlock) => {
                let _zone = larp_tracy::zone!("texture events: a drain waits for one made early");
                let started = std::time::Instant::now();
                let state = lock(&self.0);
                (state, Some(started.elapsed()))
            }
        };
        let made = match std::mem::replace(&mut *state, EarlyState::Closed) {
            EarlyState::Made(made) => Some(made),
            _ => None,
        };
        (made, waited)
    }
}

/// What a making early did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MadeEarly {
    /// Made it.
    Made,
    /// The host had no memory for it (not kept: the drain asks again).
    NotMade,
    /// It was made, or a drain is making it, already.
    Already,
}

/// Things made early and not drained yet: now, and the most since the
/// start.
struct Undrained {
    now: AtomicU64,
    most: AtomicU64,
    bytes: AtomicU64,
    bytes_most: AtomicU64,
}

/// [`Undrained`]'s counts (the most since the start: for diagnostics
/// builds' line).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
struct UndrainedNow {
    count: u64,
    count_most: u64,
    bytes: u64,
    bytes_most: u64,
}

impl Undrained {
    const fn new() -> Self {
        Undrained { now: AtomicU64::new(0), most: AtomicU64::new(0), bytes: AtomicU64::new(0), bytes_most: AtomicU64::new(0) }
    }

    fn get(&self) -> UndrainedNow {
        UndrainedNow {
            count: self.now.load(Relaxed),
            count_most: self.most.load(Relaxed),
            bytes: self.bytes.load(Relaxed),
            bytes_most: self.bytes_most.load(Relaxed),
        }
    }

    /// Whether one more of `bytes` keeps them within `most` things and
    /// `bytes_most` bytes. With one thread that makes them (the only one
    /// that adds; drains only take away), what it lets in stays within
    /// both.
    fn has_room(&self, bytes: u64, most: u64, bytes_most: u64) -> bool {
        let now = self.get();
        now.count < most && now.bytes.saturating_add(bytes) <= bytes_most
    }

    fn add(&self, bytes: u64) {
        let now = self.now.fetch_add(1, Relaxed) + 1;
        self.most.fetch_max(now, Relaxed);
        let bytes = self.bytes.fetch_add(bytes, Relaxed) + bytes;
        self.bytes_most.fetch_max(bytes, Relaxed);
    }

    fn take(&self, bytes: u64) {
        self.now.fetch_sub(1, Relaxed);
        self.bytes.fetch_sub(bytes, Relaxed);
    }
}

/// Textures made early and not drained yet ([`give`] holds making early
/// back past a limit).
static UNDRAINED: Undrained = Undrained::new();

/// Drains that waited for a making early under way ([`take`]): how many,
/// and their nanoseconds in all and at most, since the last [`line`].
static EARLY_WAITS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Where making one thing early stands, for an [`Undrained`]: not given
/// (0), given to be made early, made early and not drained yet, and dealt
/// with. One made early is counted from its making on
/// ([`EarlyTrack::made`], under its [`Early`]'s lock, before a drain can
/// take it) until its drain ([`EarlyTrack::drained`]), whichever thread
/// gets there first after.
#[derive(Default)]
pub(crate) struct EarlyTrack(AtomicU8, AtomicU64);

const GIVEN: u8 = 1;
const UNDRAINED_STATE: u8 = 2;
const DONE: u8 = 3;

impl EarlyTrack {
    /// Given to be made early: `false` if it was before (and not handed
    /// back by [`EarlyTrack::not_given`]).
    fn give(&self) -> bool {
        self.0.compare_exchange(0, GIVEN, Relaxed, Relaxed).is_ok()
    }

    /// Not made early after all (no room for it): it may be given again.
    fn not_given(&self) {
        let _ = self.0.compare_exchange(GIVEN, 0, Relaxed, Relaxed);
    }

    /// Made early, of `bytes`: counted in `undrained` until its drain.
    /// Called before what was made can be taken.
    fn made(&self, undrained: &Undrained, bytes: u64) {
        // (Its bytes before its state: a drain counts them off once it
        // sees the state.)
        self.1.store(bytes, Relaxed);
        if self.0.compare_exchange(GIVEN, UNDRAINED_STATE, Ordering::Release, Relaxed).is_ok() {
            undrained.add(bytes);
        }
    }

    /// What was given was dealt with, made early ([`EarlyTrack::made`]
    /// counted it) or not: not given again.
    fn dealt_with(&self) {
        let _ = self.0.compare_exchange(GIVEN, DONE, Relaxed, Relaxed);
    }

    /// It had its drain, or went without one (dropped).
    fn drained(&self, undrained: &Undrained) {
        if self.0.compare_exchange(UNDRAINED_STATE, DONE, Ordering::Acquire, Relaxed).is_ok() {
            undrained.take(self.1.load(Relaxed));
        }
    }
}

/// Makes a thing early into `early` with `make`, counting it, of the
/// bytes `bytes` gives, in `undrained` (`track`) under `early`'s lock,
/// before one that needs it can take it: a drain that takes it and is done
/// before the maker returns finds it counted, and counts it off.
fn make_early_counted<T>(
    early: &Early<T>,
    track: &EarlyTrack,
    undrained: &Undrained,
    make: impl FnOnce() -> Option<T>,
    bytes: impl FnOnce(&T) -> u64,
) -> MadeEarly {
    early.make(|| {
        let made = make()?;
        track.made(undrained, bytes(&made));
        Some(made)
    })
}

/// `mutex`'s lock, whether or not a thread panicked holding it.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

const MADE: usize = 0;
const NOT_MADE: usize = 1;
const ALREADY: usize = 2;
const UNHELD: usize = 3;
const HELD_BACK: usize = 4;
const FULL: usize = 5;
const NO_THREAD: usize = 6;
const PANICKED: usize = 7;
const HELD_BYTES: usize = 8;
const COUNTS: usize = 9;

/// What making early did since the last [`line`].
static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

fn add(i: usize) {
    FRAME[i].fetch_add(1, Relaxed);
}

/// Diagnostics builds, beside the mip handles' line (`crate::mips::line`):
/// what making early did per frame, when it did anything.
pub(crate) fn line(frames: f64) {
    #[cfg(feature = "diagnostics")]
    {
        let c: [f64; COUNTS] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed) as f64 / frames);
        let [waits, wait_ns, wait_most_ns] = EARLY_WAITS.each_ref().map(|n| n.swap(0, Relaxed));
        if c.iter().any(|&n| n > 0.0) || waits > 0 {
            let u = UNDRAINED.get();
            tracing::debug!(
                "mip handles' textures made early per frame (LARP_TEX_EARLY): made {:.2}, the host had no memory for \
                 {:.2} (left to the drain), made already {:.2}, held by nothing {:.2}; not made early: {EARLY_MOST} \
                 waiting for their drain {:.2}, {} MB of them {:.2}, the queue full {:.2}, no thread {:.2}; panics \
                 {:.2}; made early and not drained now {} ({:.1} MB), at most {} and {:.1} MB; drains that waited for \
                 one being made early {:.3} ({waits} in all, {:.1} us each, at most {:.1} us)",
                c[MADE],
                c[NOT_MADE],
                c[ALREADY],
                c[UNHELD],
                c[HELD_BACK],
                EARLY_BYTES_MOST >> 20,
                c[HELD_BYTES],
                c[FULL],
                c[NO_THREAD],
                c[PANICKED],
                u.count,
                u.bytes as f64 / 1048576.0,
                u.count_most,
                u.bytes_most as f64 / 1048576.0,
                waits as f64 / frames,
                wait_ns as f64 / 1e3 / waits.max(1) as f64,
                wait_most_ns as f64 / 1e3,
            );
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = (frames, &EARLY_WAITS);
}

#[cfg(test)]
mod tests {
    use super::{Ahead, Early, EarlyTrack, Given, MadeEarly, Undrained, make_early_counted};
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use std::sync::{Arc, Mutex, OnceLock, mpsc};

    /// Things now and at most.
    fn counts(u: &Undrained) -> (u64, u64) {
        let now = u.get();
        (now.count, now.count_most)
    }

    /// What threads give is done on the one thread, each giver's in the
    /// order it gave them, none lost.
    #[test]
    fn work_given_from_many_threads_is_done_on_one_in_each_givers_order() {
        let done: Arc<Mutex<Vec<(std::thread::ThreadId, usize, usize)>>> = Arc::default();
        let (finished, all_done) = mpsc::channel();
        let ahead = {
            let done = done.clone();
            Ahead::start("ahead-test", 16 * 500, move |(giver, n): (usize, usize)| {
                let mut done = done.lock().unwrap();
                done.push((std::thread::current().id(), giver, n));
                if done.len() == 16 * 500 {
                    finished.send(()).unwrap();
                }
            })
            .expect("a thread")
        };
        let ahead = Arc::new(ahead);
        let givers: Vec<_> = (0..16)
            .map(|giver| {
                let ahead = ahead.clone();
                std::thread::spawn(move || {
                    for n in 0..500 {
                        assert_eq!(ahead.give((giver, n)), Given::Queued);
                    }
                    std::thread::current().id()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect();
        all_done.recv_timeout(std::time::Duration::from_secs(10)).expect("all done");
        let done = done.lock().unwrap();
        assert_eq!(done.len(), 16 * 500);
        let worker = done[0].0;
        assert!(done.iter().all(|&(t, _, _)| t == worker), "all on one thread");
        assert!(!givers.contains(&worker) && worker != std::thread::current().id(), "not a giver's thread");
        for giver in 0..16 {
            let order: Vec<usize> = done.iter().filter(|d| d.1 == giver).map(|d| d.2).collect();
            assert_eq!(order, (0..500).collect::<Vec<_>>(), "giver {giver} in order");
        }
    }

    /// No more than the most given wait: past that a thing is not taken
    /// (the drain makes its texture), and what was taken is still done.
    #[test]
    fn past_the_most_waiting_a_thing_is_not_taken() {
        let (go, wait) = mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let (done, all_done) = mpsc::channel();
        let ahead = Ahead::start("ahead-test-most", 2, move |n: u32| {
            wait.lock().unwrap().recv().unwrap();
            done.send(n).unwrap();
        })
        .expect("a thread");
        let given: Vec<Given> = (0..8).map(|n| ahead.give(n)).collect();
        // One may be taken off the queue already: at most 3 in all.
        let queued = given.iter().filter(|&&g| g == Given::Queued).count();
        assert!((2..=3).contains(&queued), "{given:?}");
        assert!(given[queued..].iter().all(|&g| g == Given::Full), "{given:?}");
        for _ in 0..queued {
            go.send(()).unwrap();
        }
        let ten = std::time::Duration::from_secs(10);
        let got: Vec<u32> = (0..queued).map(|_| all_done.recv_timeout(ten).unwrap()).collect();
        assert_eq!(got, (0..queued as u32).collect::<Vec<_>>());
    }

    /// A panic in the work is not the thread's end: it goes on with the
    /// next thing, and takes more.
    #[test]
    fn a_panic_in_the_work_does_not_stop_the_thread() {
        let (done, all_done) = mpsc::channel();
        let ahead = Ahead::start("ahead-test-panic", 4, move |n: u32| {
            if n == 0 {
                panic!("the work panics");
            }
            done.send(n).unwrap();
        })
        .expect("a thread");
        assert_eq!(ahead.give(0), Given::Queued);
        assert_eq!(ahead.give(1), Given::Queued);
        assert_eq!(all_done.recv_timeout(std::time::Duration::from_secs(10)).unwrap(), 1);
        assert_eq!(ahead.give(2), Given::Queued);
        assert_eq!(all_done.recv_timeout(std::time::Duration::from_secs(10)).unwrap(), 2);
    }

    /// A making early that fails is not kept: the drain's later ask makes
    /// it, where a failure kept would have left the texture unmade for good.
    #[test]
    fn a_failed_making_early_is_not_kept_and_the_drain_makes_it() {
        let early = Early::default();
        let made: OnceLock<Option<u32>> = OnceLock::new();
        assert_eq!(early.make(|| None), MadeEarly::NotMade);
        assert!(made.get().is_none(), "the failure is not kept");
        let drained = made.get_or_init(|| early.close().or(Some(7)));
        assert_eq!(*drained, Some(7));
        assert_eq!(early.make(|| Some(1)), MadeEarly::Already, "none made early once the drain took it");
    }

    /// A failed making early may be made early again, and the drain takes
    /// what was made.
    #[test]
    fn one_made_early_after_a_failure_is_what_the_drain_takes() {
        let early = Early::default();
        assert_eq!(early.make(|| None), MadeEarly::NotMade);
        assert_eq!(early.make(|| Some(3)), MadeEarly::Made);
        assert_eq!(early.make(|| Some(4)), MadeEarly::Already);
        assert_eq!(early.close(), Some(3));
        assert_eq!(early.close(), None);
    }

    /// The maker is held after its making returns and before it says the
    /// thing dealt with; meanwhile a drain takes it and is done with it.
    /// The count goes back to 0 and stays there.
    #[test]
    fn a_drain_done_before_the_maker_says_so_leaves_none_counted() {
        let early = Arc::new(Early::default());
        let track = Arc::new(EarlyTrack::default());
        let undrained = Arc::new(Undrained::new());
        assert!(track.give());
        let (returned, has_returned) = mpsc::channel();
        let (go, wait) = mpsc::channel::<()>();
        let maker = {
            let (early, track, undrained) = (early.clone(), track.clone(), undrained.clone());
            std::thread::spawn(move || {
                let made = make_early_counted(&early, &track, &undrained, || Some(5u32), |_| 10);
                returned.send(made).unwrap();
                wait.recv().unwrap();
                track.dealt_with();
            })
        };
        assert_eq!(has_returned.recv().unwrap(), MadeEarly::Made);
        assert_eq!(counts(&undrained), (1, 1), "counted at its making");
        assert_eq!(undrained.get().bytes, 10);
        assert_eq!(early.close(), Some(5));
        track.drained(&undrained);
        assert_eq!(counts(&undrained).0, 0);
        assert_eq!(undrained.get().bytes, 0);
        go.send(()).unwrap();
        maker.join().unwrap();
        assert_eq!(counts(&undrained), (0, 1), "not counted again after its drain");
        assert_eq!(undrained.get().bytes, 0);
        assert!(!track.give(), "not given again");
        let (early, track) = (Early::default(), EarlyTrack::default());
        assert!(track.give());
        assert_eq!(make_early_counted(&early, &track, &undrained, || Some(6u32), |_| 20), MadeEarly::Made);
        track.dealt_with();
        assert_eq!(counts(&undrained).0, 1);
        assert_eq!(undrained.get().bytes, 20);
        assert_eq!(early.close(), Some(6));
        track.drained(&undrained);
        assert_eq!(counts(&undrained), (0, 1));
        assert_eq!((undrained.get().bytes, undrained.get().bytes_most), (0, 20));
    }

    /// One whose making early fails, or that was made already, is not
    /// counted; nor is one dropped before it was made.
    #[test]
    fn only_one_made_early_is_counted() {
        let undrained = Undrained::new();
        let (early, track) = (Early::<u32>::default(), EarlyTrack::default());
        assert!(track.give());
        assert_eq!(make_early_counted(&early, &track, &undrained, || None, |_| 1), MadeEarly::NotMade);
        track.dealt_with();
        assert_eq!(early.close(), None);
        assert_eq!(make_early_counted(&early, &track, &undrained, || Some(1), |_| 1), MadeEarly::Already);
        track.drained(&undrained);
        assert_eq!(counts(&undrained), (0, 0));
        assert_eq!(undrained.get().bytes_most, 0);
    }

    /// Mixed small and large things given to be made early: only as many
    /// bytes as the budget holds are let in, whatever their sizes; one
    /// larger than the budget alone never is; drained, the bytes go back
    /// to 0.
    #[test]
    fn the_bytes_made_early_stay_within_the_budget_whatever_their_sizes() {
        const MOST: u64 = 256;
        const BUDGET: u64 = 64 << 20;
        let undrained = Undrained::new();
        let sizes = [64 << 10, 1 << 20, 22 << 20, 256 << 10, 9 << 20];
        let mut waiting: std::collections::VecDeque<(Early<u64>, EarlyTrack)> = Default::default();
        let (mut let_in, mut held) = (0, 0);
        for n in 0..600usize {
            let bytes = sizes[n % sizes.len()];
            let (early, track) = (Early::default(), EarlyTrack::default());
            assert!(track.give());
            if undrained.has_room(bytes, MOST, BUDGET) {
                let made = make_early_counted(&early, &track, &undrained, || Some(bytes), |&b| b);
                assert_eq!(made, MadeEarly::Made);
                track.dealt_with();
                waiting.push_back((early, track));
                let_in += 1;
            } else {
                track.not_given();
                held += 1;
            }
            let now = undrained.get();
            assert!(now.bytes <= BUDGET, "{now:?} after {n}");
            assert!(now.count <= MOST);
            if n % 3 == 0
                && let Some((early, track)) = waiting.pop_front()
            {
                assert!(early.close().is_some());
                track.drained(&undrained);
            }
        }
        assert!(let_in > 0 && held > 0, "{let_in} let in, {held} held");
        let most = undrained.get().bytes_most;
        assert!(most <= BUDGET && most > BUDGET / 2, "{most}");
        assert!(!Undrained::new().has_room(BUDGET + 1, MOST, BUDGET));
        for (early, track) in waiting.drain(..) {
            assert!(early.close().is_some());
            track.drained(&undrained);
        }
        assert_eq!((undrained.get().count, undrained.get().bytes), (0, 0));
    }

    /// A drain that asks while one is made early waits for that making and
    /// takes it: nothing is made twice.
    #[test]
    fn a_drain_asking_while_one_is_made_early_waits_for_it() {
        let early = Arc::new(Early::default());
        let makings = Arc::new(AtomicU32::new(0));
        let (started, has_started) = mpsc::channel();
        let (go, wait) = mpsc::channel::<()>();
        let maker = {
            let (early, makings) = (early.clone(), makings.clone());
            std::thread::spawn(move || {
                early.make(|| {
                    started.send(()).unwrap();
                    wait.recv().unwrap();
                    makings.fetch_add(1, Relaxed);
                    Some(5)
                })
            })
        };
        has_started.recv().unwrap();
        let made: Arc<OnceLock<Option<u32>>> = Arc::default();
        let drain = {
            let (early, made, makings) = (early.clone(), made.clone(), makings.clone());
            std::thread::spawn(move || {
                let mut waited = None;
                let made = *made.get_or_init(|| {
                    let (early, w) = early.close_timed();
                    waited = w;
                    early.or_else(|| {
                        makings.fetch_add(1, Relaxed);
                        Some(9)
                    })
                });
                (made, waited)
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!drain.is_finished(), "the drain waits for the making early");
        go.send(()).unwrap();
        assert_eq!(maker.join().unwrap(), MadeEarly::Made);
        let (made, waited) = drain.join().unwrap();
        assert_eq!(made, Some(5), "the drain took the one made early");
        assert!(waited.is_some_and(|w| w >= std::time::Duration::from_millis(40)), "its wait is timed: {waited:?}");
        assert_eq!(makings.load(Relaxed), 1, "made once");
    }
}

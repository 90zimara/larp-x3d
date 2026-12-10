//! The exposure value targets' reads (`LARP_EXPOSURE_READ_SYNC`, off by
//! default; `LARP_EXPOSURE_READ_LOG=1` counts them without changing them).
//!
//! The title's auto-exposure is a loop through the CPU: the card writes the
//! scene's measured light into small float targets (1x1 and the like), and
//! the title Maps one with a read lock a frame after recording its write,
//! with no fence, alternating between two targets, so on the console it
//! reads the previous write of the same target: a fixed delay. Here a read
//! Map is answered with the texture's readback buffer (`super::buffers`),
//! which holds whichever copy has run: the newest write's when the card has
//! finished it, else an older one (the same target's, two frames older a
//! step), zeros before the first. A loop whose delay changes from read to
//! read overshoots: the picture dims and brightens in turn, most at night.
//!
//! With the switch, each such target ([`is_target`]) has [`RING`] slots in
//! its buffer, one copy each, and the read gets a copy of the layer's
//! choosing ([`choose`]) through a buffer of its own (`present`, the copy's
//! bytes copied in at the Map):
//! - `=1` (wait): the newest write's copy (the console's read); if it has
//!   not run, its fence is waited for up to [`WAIT_MOST`] (said once if that
//!   runs out), then the newest copy that has run, never an older one than
//!   the last read got.
//! - `=hold`: never waits; if the newest write's copy has not run, the last
//!   read's value again, at most [`HOLD_MOST`] reads in a row (then the
//!   newest copy that has run, not older than the last): a hold that never
//!   ends would freeze the exposure while the card runs a frame behind.
//!
//! Either way (and with the log alone) a line every 5 s counts the reads by
//! what they got.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Copies kept per target with the switch: a slot is read only while no
/// later copy was recorded into it (`newest - n < RING`).
pub(super) const RING: u64 = 8;
/// The longest a read waits for its copy (`=1`).
pub(super) const WAIT_MOST: Duration = Duration::from_millis(4);
/// Reads in a row `=hold` gives the last value again.
pub(super) const HOLD_MOST: u32 = 2;

/// What the switch asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Off: the buffer the copies land in, as before.
    Off,
    /// `=1`: the newest write's copy, waited for a short while.
    Wait,
    /// `=hold`: the newest write's copy if it has run, else the last value.
    Hold,
}

/// `LARP_EXPOSURE_READ_SYNC`'s value: `1`, `on`, `true` or `wait`; `hold`;
/// anything else off.
fn parse(value: Option<&str>) -> Mode {
    match value.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("1" | "on" | "true" | "wait") => Mode::Wait,
        Some("hold") => Mode::Hold,
        _ => Mode::Off,
    }
}

pub(super) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = parse(std::env::var("LARP_EXPOSURE_READ_SYNC").ok().as_deref());
        match mode {
            Mode::Off => {}
            Mode::Wait => tracing::info!(
                "exposure reads (LARP_EXPOSURE_READ_SYNC=1): a read of an exposure value target gets the copy of the \
                 newest write, waited for up to {} ms",
                WAIT_MOST.as_millis()
            ),
            Mode::Hold => tracing::info!(
                "exposure reads (LARP_EXPOSURE_READ_SYNC=hold): a read of an exposure value target gets the copy of \
                 the newest write if it has run, else the last value again (at most {HOLD_MOST} reads in a row)"
            ),
        }
        mode
    })
}

/// Whether the reads are counted: with the switch, or `LARP_EXPOSURE_READ_LOG=1`.
fn log_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var("LARP_EXPOSURE_READ_LOG")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"));
        if asked && mode() == Mode::Off {
            tracing::info!("exposure reads (LARP_EXPOSURE_READ_LOG=1): counted, a line every 5 s; not changed");
        }
        asked || mode() != Mode::Off
    })
}

/// Whether the exposure targets' copies are followed at all: with the
/// switch or the log. Off, nothing of this module runs.
pub(super) fn tracked() -> bool {
    log_on()
}

/// Whether a texture read through a read Map is an exposure value target:
/// a float colour format (or its typeless family) and at most 16 texels in
/// one slice. The trail map's byte grids and the 1k block are neither.
pub(super) fn is_target(format: i32, width: u64, height: u32, slices: u16) -> bool {
    // DXGI: R32G32B32A32 typeless/float 1-2, R16G16B16A16 typeless/float
    // 9-10, R32G32 15-16, R11G11B10 float 26, R16G16 33-34, R32 39/41, R16
    // 53-54.
    let float = matches!(format, 1 | 2 | 9 | 10 | 15 | 16 | 26 | 33 | 34 | 39 | 41 | 53 | 54);
    float && slices <= 1 && width.saturating_mul(u64::from(height)) <= 16
}

// ----- The choice -----

/// What a read gets ([`choose`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// The copy of write `n` (1 the first).
    Copy(u64),
    /// Wait for write `n`'s copy, then choose again (`Ask::waited`).
    Wait(u64),
    /// The last read's value again.
    Hold,
    /// No copy has run (zeros).
    Nothing,
}

/// What [`choose`] knows of a target.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ask {
    pub(crate) mode: Mode,
    /// The newest write whose copy was recorded behind a submission (0:
    /// none).
    pub(crate) newest: u64,
    /// The write the last read got.
    pub(crate) given: Option<u64>,
    /// Reads in a row that held.
    pub(crate) held: u32,
    /// The wait for the newest write's copy is over.
    pub(crate) waited: bool,
}

/// Which copy a read gets, given which have run (`landed(n)`; a write older
/// than the slots are kept for counts as run). Off: the buffer the copies
/// land in, in order, holds the newest that has run. With the switch, a
/// slot is read only while no later copy has been recorded into it, and
/// never one older than the last read got.
pub(crate) fn choose(ask: Ask, landed: impl Fn(u64) -> bool) -> Pick {
    let newest = ask.newest;
    if newest == 0 {
        return Pick::Nothing;
    }
    let window = if ask.mode == Mode::Off { RING + 1 } else { RING };
    let newest_landed = (newest.saturating_sub(window - 1).max(1)..=newest).rev().find(|&n| landed(n));
    let fallback = || match newest_landed {
        Some(n) if ask.given.is_none_or(|g| n >= g) => Pick::Copy(n),
        _ if ask.given.is_some() => Pick::Hold,
        _ => Pick::Nothing,
    };
    match ask.mode {
        Mode::Off => newest_landed.map_or(Pick::Nothing, Pick::Copy),
        Mode::Wait if landed(newest) => Pick::Copy(newest),
        Mode::Wait if !ask.waited => Pick::Wait(newest),
        Mode::Wait => fallback(),
        Mode::Hold if landed(newest) => Pick::Copy(newest),
        Mode::Hold if ask.given.is_some() && ask.held < HOLD_MOST => Pick::Hold,
        Mode::Hold => fallback(),
    }
}

// ----- A target -----

/// A copy recorded into a slot.
#[derive(Clone, Copy, Default)]
struct Slot {
    /// Its write (0: none).
    seq: u64,
    /// The frame it was recorded in.
    frame: u64,
    /// The submission it was recorded behind, and the fence value (host
    /// queue, value) signalled behind it once known.
    submission: u64,
    fence: Option<(usize, u64)>,
    /// It has run.
    landed: bool,
}

struct State {
    newest: u64,
    slots: [Slot; RING as usize],
    given: Option<u64>,
    held: u32,
    /// What the read is answered with (the switch on): the chosen copy's
    /// bytes.
    present: Box<[u8]>,
}

impl State {
    fn slot(&self, n: u64) -> Option<&Slot> {
        let s = &self.slots[(n % RING) as usize];
        (n != 0 && s.seq == n).then_some(s)
    }

    /// Whether write `n`'s copy has run: one older than the slots kept has.
    fn landed(&self, n: u64) -> bool {
        match self.slot(n) {
            Some(s) => s.landed,
            None => n != 0 && n <= self.newest,
        }
    }

    fn ask(&self, mode: Mode, waited: bool) -> Ask {
        Ask { mode, newest: self.newest, given: self.given, held: self.held, waited }
    }

    /// Notes the copies the card has finished (by their fences).
    fn refresh(&mut self, host: Option<&crate::host::Host>) {
        let Some(host) = host else { return };
        for s in &mut self.slots {
            if s.seq != 0
                && !s.landed
                && let Some((queue, value)) = s.fence
                && host.card_reached(queue, value, Duration::ZERO)
            {
                s.landed = true;
            }
        }
    }
}

/// An exposure value target's copies (`super::buffers::Kept`).
pub(super) struct Expo {
    /// The buffer holds [`RING`] slots `stride` bytes apart (the switch on),
    /// each `len` bytes; else one, as for any other texture.
    ring: bool,
    stride: u64,
    len: usize,
    state: Mutex<State>,
}

impl Expo {
    pub(super) fn new(ring: bool, stride: u64, len: usize) -> Expo {
        Expo {
            ring,
            stride,
            len,
            state: Mutex::new(State {
                newest: 0,
                slots: [Slot::default(); RING as usize],
                given: None,
                held: 0,
                present: vec![0u8; if ring { len } else { 0 }].into_boxed_slice(),
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A copy of the texture is recorded behind submission `number`: its
    /// write, and the offset of its slot in the buffer.
    pub(super) fn recorded(&self, number: u64) -> (u64, u64) {
        let mut st = self.lock();
        st.newest += 1;
        let seq = st.newest;
        let at = (seq % RING) as usize;
        st.slots[at] = Slot { seq, frame: crate::frame::current(), submission: number, fence: None, landed: false };
        (seq, if self.ring { at as u64 * self.stride } else { 0 })
    }

    /// Submission `number` was sent with host queue `queue`'s fence value
    /// `fence` signalled behind it.
    pub(super) fn signalled(&self, number: u64, queue: usize, fence: u64) {
        let mut st = self.lock();
        for s in &mut st.slots {
            if s.seq != 0 && s.submission == number && s.fence.is_none() {
                s.fence = Some((queue, fence));
            }
        }
    }

    /// Write `seq`'s copy has run (its submission landed).
    pub(super) fn ran(&self, seq: u64) {
        let mut st = self.lock();
        let at = (seq % RING) as usize;
        if seq != 0 && st.slots[at].seq == seq {
            st.slots[at].landed = true;
        }
    }

    /// A read Map of the texture, whose buffer starts at `data`: the
    /// address to answer with, counted.
    pub(super) fn read(&self, data: usize) -> usize {
        let mode = mode();
        let host = crate::host::host();
        let mut st = self.lock();
        st.refresh(host);
        let mut pick = choose(st.ask(mode, false), |n| st.landed(n));
        if let Pick::Wait(n) = pick {
            let fence = st.slot(n).and_then(|s| s.fence);
            drop(st);
            let started = Instant::now();
            let reached = match (fence, host) {
                (Some((queue, value)), Some(host)) => host.card_reached(queue, value, WAIT_MOST),
                _ => {
                    add(NO_FENCE, 1);
                    false
                }
            };
            add(WAITS, 1);
            add(WAIT_US, started.elapsed().as_micros() as u64);
            if !reached && fence.is_some() {
                add(CAPPED, 1);
                static ONCE: std::sync::Once = std::sync::Once::new();
                ONCE.call_once(|| {
                    tracing::warn!(
                        ms = WAIT_MOST.as_millis() as u64,
                        "exposure reads: the newest write's copy had not run after the wait; the newest copy that has \
                         run is given (said once; the 5 s line counts them)"
                    )
                });
            }
            st = self.lock();
            if reached && let Some(at) = st.slot(n).map(|s| (s.seq % RING) as usize) {
                st.slots[at].landed = true;
            }
            st.refresh(host);
            pick = choose(st.ask(mode, true), |n| st.landed(n));
        }
        let got = match pick {
            Pick::Copy(n) => {
                if self.ring {
                    let from = data + (n % RING) as usize * self.stride as usize;
                    // SAFETY: the buffer is mapped for its life and holds
                    // RING slots of `len` bytes; slot `n`'s copy has run and
                    // no later copy was recorded into it (`choose`), and
                    // none can be while the lock is held.
                    let bytes = unsafe { std::slice::from_raw_parts(from as *const u8, self.len) };
                    st.present.copy_from_slice(bytes);
                }
                st.given = Some(n);
                st.held = 0;
                Some(n)
            }
            Pick::Hold => {
                st.held += 1;
                add(HELD, 1);
                st.given
            }
            Pick::Wait(_) | Pick::Nothing => None,
        };
        count(&st, got);
        let answer = if self.ring { st.present.as_ptr() as usize } else { data };
        drop(st);
        report();
        answer
    }
}

// ----- Counts and the line -----

const READS: usize = 0;
const MATCHING: usize = 1;
const OLDER_1: usize = 2;
const OLDER_2: usize = 3;
const NEVER: usize = 4;
const HELD: usize = 5;
const WAITS: usize = 6;
const WAIT_US: usize = 7;
const CAPPED: usize = 8;
const NO_FENCE: usize = 9;
/// Reads while the title's submissions were still queued for the submit
/// thread (`crate::submitahead`): the newest write may not be sent yet.
const QUEUED: usize = 10;
/// Frames from the recording of the copy given to the read: 0, 1, 2, 3, 4+.
const FRAMES: usize = 11;
const N: usize = FRAMES + 5;

static EVER: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

fn add(i: usize, n: u64) {
    EVER[i].fetch_add(n, Relaxed);
}

/// Counts a read that got write `got`'s copy (`None`: zeros).
fn count(st: &State, got: Option<u64>) {
    add(READS, 1);
    if crate::submitahead::busy() {
        add(QUEUED, 1);
    }
    let Some(n) = got else {
        add(NEVER, 1);
        return;
    };
    add(
        match st.newest.saturating_sub(n) {
            0 => MATCHING,
            1 => OLDER_1,
            _ => OLDER_2,
        },
        1,
    );
    let frames = st.slot(n).map_or(4, |s| crate::frame::current().saturating_sub(s.frame).min(4));
    add(FRAMES + frames as usize, 1);
}

/// Every 5 s, the line.
fn report() {
    static LAST: Mutex<Option<(Instant, [u64; N])>> = Mutex::new(None);
    let now = Instant::now();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let ever: [u64; N] = std::array::from_fn(|i| EVER[i].load(Relaxed));
    let Some((since, before)) = last.as_ref() else {
        *last = Some((now, [0; N]));
        return;
    };
    if now.duration_since(*since) < Duration::from_secs(5) {
        return;
    }
    let d: [u64; N] = std::array::from_fn(|i| ever[i] - before[i]);
    *last = Some((now, ever));
    drop(last);
    let mode = match mode() {
        Mode::Off => "off",
        Mode::Wait => "1 (wait)",
        Mode::Hold => "hold",
    };
    tracing::info!(
        "exposure reads (LARP_EXPOSURE_READ_SYNC={mode}), last 5 s: {} reads; got the newest write {}, 1 write older \
         {}, 2+ older {}, never written (zeros) {}; held the last value {}; waits {} ({:.1} ms, ran out {}, no fence \
         to wait on {}); frames since the copy given was recorded 0/1/2/3/4+: {}/{}/{}/{}/{}; while submissions were \
         queued for the submit thread {}",
        d[READS],
        d[MATCHING],
        d[OLDER_1],
        d[OLDER_2],
        d[NEVER],
        d[HELD],
        d[WAITS],
        d[WAIT_US] as f64 / 1000.0,
        d[CAPPED],
        d[NO_FENCE],
        d[FRAMES],
        d[FRAMES + 1],
        d[FRAMES + 2],
        d[FRAMES + 3],
        d[FRAMES + 4],
        d[QUEUED],
    );
}

#[cfg(test)]
mod tests {
    use super::{Ask, HOLD_MOST, Mode, Pick, RING, choose, is_target, parse};

    fn ask(mode: Mode, newest: u64, given: Option<u64>) -> Ask {
        Ask { mode, newest, given, held: 0, waited: false }
    }

    /// Writes up to `upto` have run, later ones not.
    fn upto(upto: u64) -> impl Fn(u64) -> bool {
        move |n| n <= upto
    }

    #[test]
    fn the_switch_reads() {
        assert_eq!(parse(None), Mode::Off);
        assert_eq!(parse(Some("0")), Mode::Off);
        assert_eq!(parse(Some("1")), Mode::Wait);
        assert_eq!(parse(Some(" On ")), Mode::Wait);
        assert_eq!(parse(Some("wait")), Mode::Wait);
        assert_eq!(parse(Some("HOLD")), Mode::Hold);
        assert_eq!(parse(Some("2")), Mode::Off);
    }

    #[test]
    fn only_small_float_targets_are_exposure_targets() {
        assert!(is_target(10, 1, 1, 1), "1x1 RGBA16F");
        assert!(is_target(2, 1, 1, 1), "1x1 RGBA32F");
        assert!(is_target(41, 4, 4, 1), "4x4 R32F");
        assert!(!is_target(61, 1, 1, 1), "R8 (a byte grid)");
        assert!(!is_target(28, 1, 1, 1), "RGBA8");
        assert!(!is_target(10, 32, 32, 1), "a bigger float target");
        assert!(!is_target(41, 1024, 1, 1), "a 1k row");
        assert!(!is_target(10, 1, 1, 6), "slices");
    }

    #[test]
    fn off_gets_the_newest_copy_that_ran() {
        // The newest write's copy has run: the console's read.
        assert_eq!(choose(ask(Mode::Off, 5, None), upto(5)), Pick::Copy(5));
        // It has not: the one before, a write (two frames) older.
        assert_eq!(choose(ask(Mode::Off, 5, None), upto(4)), Pick::Copy(4));
        assert_eq!(choose(ask(Mode::Off, 5, None), upto(3)), Pick::Copy(3));
        // None has run: zeros.
        assert_eq!(choose(ask(Mode::Off, 3, None), upto(0)), Pick::Nothing);
        assert_eq!(choose(ask(Mode::Off, 0, None), upto(0)), Pick::Nothing);
        // Off never waits nor holds.
        assert_eq!(choose(ask(Mode::Off, 5, Some(5)), upto(4)), Pick::Copy(4));
    }

    #[test]
    fn wait_gets_the_newest_write_or_waits_for_it() {
        assert_eq!(choose(ask(Mode::Wait, 5, Some(4)), upto(5)), Pick::Copy(5));
        assert_eq!(choose(ask(Mode::Wait, 5, Some(4)), upto(4)), Pick::Wait(5));
        assert_eq!(choose(ask(Mode::Wait, 0, None), upto(0)), Pick::Nothing);
        // The wait ran out: the newest copy that has run.
        let waited = Ask { waited: true, ..ask(Mode::Wait, 5, Some(3)) };
        assert_eq!(choose(waited, upto(4)), Pick::Copy(4));
        // It landed during the wait.
        assert_eq!(choose(waited, upto(5)), Pick::Copy(5));
        // Never older than the last read: the copies ran out of order.
        let waited = Ask { waited: true, ..ask(Mode::Wait, 6, Some(5)) };
        assert_eq!(choose(waited, |n| n <= 4), Pick::Hold);
        // Nothing has run and nothing was given: zeros.
        let waited = Ask { waited: true, ..ask(Mode::Wait, 2, None) };
        assert_eq!(choose(waited, upto(0)), Pick::Nothing);
    }

    #[test]
    fn a_slot_taken_by_a_later_copy_is_not_read() {
        // Write 3's slot was taken by write 3 + RING.
        let newest = 3 + RING;
        let waited = Ask { waited: true, ..ask(Mode::Wait, newest, Some(3)) };
        assert_eq!(choose(waited, |n| n == 3), Pick::Hold);
        let waited = Ask { waited: true, ..ask(Mode::Wait, newest, None) };
        assert_eq!(choose(waited, |n| n == 3), Pick::Nothing);
        // The oldest slot still its own is read.
        assert_eq!(choose(waited, |n| n == 4), Pick::Copy(4));
    }

    #[test]
    fn hold_gives_the_last_value_while_the_newest_has_not_run() {
        assert_eq!(choose(ask(Mode::Hold, 5, Some(4)), upto(5)), Pick::Copy(5));
        assert_eq!(choose(ask(Mode::Hold, 5, Some(3)), upto(4)), Pick::Hold, "not write 4: no newer one out of turn");
        assert_eq!(choose(ask(Mode::Hold, 5, Some(3)), upto(3)), Pick::Hold);
        // Never waits.
        assert!(!matches!(choose(ask(Mode::Hold, 5, Some(3)), upto(4)), Pick::Wait(_)));
        // Nothing given yet: the newest that has run, or zeros.
        assert_eq!(choose(ask(Mode::Hold, 5, None), upto(4)), Pick::Copy(4));
        assert_eq!(choose(ask(Mode::Hold, 5, None), upto(0)), Pick::Nothing);
        // After HOLD_MOST holds in a row: the newest that has run, never older.
        let long = Ask { held: HOLD_MOST, ..ask(Mode::Hold, 7, Some(4)) };
        assert_eq!(choose(long, upto(6)), Pick::Copy(6));
        assert_eq!(choose(long, upto(4)), Pick::Copy(4));
        assert_eq!(choose(long, upto(3)), Pick::Hold);
    }
}

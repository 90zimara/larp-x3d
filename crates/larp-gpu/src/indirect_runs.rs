//! Runs of the title's indirect draws (`LARP_INDIRECT_BATCH`, on by default;
//! `=0` turns it off): consecutive `ExecuteIndirect` calls of one title list
//! that read consecutive records of one signature, with no other call of the
//! list between them, are executed on the host as one `ExecuteIndirect`
//! whose maximum is the sum of theirs.
//!
//! Why: a GPU Trace of S1 (10-dic-2026, `larp-tools\notas\perfil-gpu.md`
//! §7) has 5,266 indirect draws a frame, 4,790 of them shorter than 1 µs,
//! in runs of the same pipeline with no barrier or pipeline change between
//! them (3,312 of the 5,266 follow one of the same pipeline). Each host
//! `ExecuteIndirect` costs the card's front end a start of its own.
//!
//! Why it is the same work: with no other call of the title's list between
//! them, everything the title set for the first one (pipeline, roots,
//! tables, index and vertex buffers, targets, viewports) holds for all of
//! them, and nothing was recorded between them on the host list. A
//! signature of one draw argument has no root argument of its own, so a
//! record of it is a draw and nothing else; D3D12 runs an execution's
//! records in order, record `i` at `offset + i * stride`
//! (`ID3D12GraphicsCommandList::ExecuteIndirect`). Executions of `m` then
//! `n` records at consecutive places are therefore the one execution of
//! `m + n` records at the first place, in the same order.
//!
//! What joins (the rules, [`holdable`] and [`Run::joins`]):
//! - draws, indexed draws and mesh dispatches (PC kinds 0, 1, 10) of a
//!   signature of one argument; never a dispatch (the host splits some and
//!   bounds others one by one, `crate::draw::State::execute_indirect`);
//! - without a count buffer (a count bounds each execution by itself, so
//!   two of them are not one count);
//! - at least one record, at most [`MAX_RECORDS`] in a run and
//!   [`MAX_PIECES`] calls;
//! - the same signature object, its records right after the run's last one
//!   (address arithmetic checked, no wrap);
//! - while no indirect record is bounded (`crate::indirect::guarded`): once
//!   it is, every execution goes alone, as before.
//!
//! How: a call that may join is held by its list ([`Held`]) instead of being
//! executed. The next call of the list decides: an indirect draw that joins
//! is added to the run; any other call, or an indirect execution that does
//! not join, first executes the run (`crate::list` sends it at the first
//! touch of the host list, `host_list`, and at every place that records into
//! the host list without it), then does its own work. So the run lands on
//! the host list exactly where its first call would have, before anything
//! that came after its last one. If the joined execution cannot run on the
//! host (a joined range that leaves the title buffer that holds its first
//! record, a pipeline not made yet), each call is executed alone, as without
//! the switch.

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The records one run may hold: the joined range must lie in one title
/// buffer's host copy, and a run this long is already one start in many.
pub(crate) const MAX_RECORDS: u32 = 1 << 16;
/// The title calls one run may join.
pub(crate) const MAX_PIECES: u32 = 4096;

/// PC indirect argument kinds that may join: draw, indexed draw, mesh dispatch.
const DRAW: u32 = 0;
const INDEXED: u32 = 1;
const MESH: u32 = 10;

/// `LARP_INDIRECT_BATCH` (on unless `0` or `off`).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_INDIRECT_BATCH", "consecutive indirect draws executed as one")
}

/// One title `ExecuteIndirect` call: its signature, PC argument kind and
/// stride, its record count (`max`), its argument buffer and offset as the
/// title passed them, and the address of its first record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    pub(crate) signature: usize,
    pub(crate) kind: u32,
    pub(crate) stride: u32,
    pub(crate) max: u32,
    pub(crate) arguments: usize,
    pub(crate) offset: u64,
    pub(crate) address: u64,
}

/// Whether a call of PC kind `kind` with `max` records may be held for a run:
/// a draw kind, no count buffer, between 1 and [`MAX_RECORDS`] records, a
/// stride, and no indirect record bounded on the card.
pub(crate) fn holdable(kind: u32, stride: u32, max: u32, counted: bool, guarded: bool) -> bool {
    matches!(kind, DRAW | INDEXED | MESH) && !counted && !guarded && stride != 0 && (1..=MAX_RECORDS).contains(&max)
}

/// Calls of one title list held to be executed as one: the first, and how
/// many records and calls the run has.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub(crate) pieces: Vec<Piece>,
    pub(crate) records: u32,
}

impl Run {
    pub(crate) fn new(first: Piece) -> Run {
        Run { pieces: vec![first], records: first.max }
    }

    /// The run's first call (the one it executes as).
    pub(crate) fn first(&self) -> &Piece {
        &self.pieces[0]
    }

    /// Whether `next`, the list's next call, executes the records right
    /// after the run's: the same signature (so the same kind and stride),
    /// its first record where the run's last one ends, and room left.
    pub(crate) fn joins(&self, next: &Piece) -> bool {
        let first = self.first();
        let end = u64::from(first.stride)
            .checked_mul(u64::from(self.records))
            .and_then(|bytes| first.address.checked_add(bytes));
        next.signature == first.signature
            && next.kind == first.kind
            && next.stride == first.stride
            && end == Some(next.address)
            && self.pieces.len() < MAX_PIECES as usize
            && self.records.checked_add(next.max).is_some_and(|r| r <= MAX_RECORDS)
    }

    /// Adds `next` (which [`Run::joins`]).
    pub(crate) fn push(&mut self, next: Piece) {
        self.records += next.max;
        self.pieces.push(next);
    }
}

/// A title list's held run, with a flag read without the lock at every
/// touch of its host list.
#[derive(Default)]
pub(crate) struct Held {
    any: AtomicBool,
    run: Mutex<Option<Run>>,
}

impl Held {
    /// Whether a run is held (one load).
    #[inline]
    pub(crate) fn any(&self) -> bool {
        self.any.load(Ordering::Acquire)
    }

    /// The held run, taken.
    pub(crate) fn take(&self) -> Option<Run> {
        if !self.any() {
            return None;
        }
        let mut run = self.run.lock().unwrap_or_else(|e| e.into_inner());
        self.any.store(false, Ordering::Release);
        run.take()
    }

    /// Adds `piece` to the held run if it joins it: true. Otherwise false,
    /// and nothing changes.
    pub(crate) fn join(&self, piece: Piece) -> bool {
        if !self.any() {
            return false;
        }
        let mut run = self.run.lock().unwrap_or_else(|e| e.into_inner());
        match run.as_mut() {
            Some(r) if r.joins(&piece) => {
                r.push(piece);
                true
            }
            _ => false,
        }
    }

    /// Holds a new run of `piece` (none is held: taken before).
    pub(crate) fn start(&self, piece: Piece) {
        let mut run = self.run.lock().unwrap_or_else(|e| e.into_inner());
        debug_assert!(run.is_none());
        *run = Some(Run::new(piece));
        self.any.store(true, Ordering::Release);
    }
}

// The counts of the report line, since the last one.
/// Title indirect executions, by what they were: draws of a draw kind
/// without a count buffer, with one, dispatches and other kinds.
static SEEN: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// Runs executed, the calls in them, runs of two or more calls executed
/// joined and the calls in those, runs executed call by call (the joined
/// one could not run), runs let go without executing (a reset list).
static RUNS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// A title indirect execution of PC kind `kind` (`counted`: with a count buffer).
pub(crate) fn seen(kind: u32, counted: bool) {
    let i = match (matches!(kind, DRAW | INDEXED | MESH), counted) {
        (true, false) => 0,
        (true, true) => 1,
        (false, _) => 2,
    };
    SEEN[i].fetch_add(1, Ordering::Relaxed);
}

/// A run of `pieces` calls was executed; `alone`: call by call.
pub(crate) fn executed(pieces: usize, alone: bool) {
    let n = pieces as u64;
    RUNS[0].fetch_add(1, Ordering::Relaxed);
    RUNS[1].fetch_add(n, Ordering::Relaxed);
    if n > 1 && !alone {
        RUNS[2].fetch_add(1, Ordering::Relaxed);
        RUNS[3].fetch_add(n, Ordering::Relaxed);
    }
    if alone {
        RUNS[4].fetch_add(1, Ordering::Relaxed);
    }
}

/// A held run was let go with its list's recording (a reset with no close).
pub(crate) fn discarded() {
    RUNS[5].fetch_add(1, Ordering::Relaxed);
}

/// The host executions the title's indirect calls became: one per call,
/// less one for every call a run joined.
fn host_executions(seen: u64, joined_calls: u64, joined_runs: u64) -> u64 {
    seen.saturating_sub(joined_calls.saturating_sub(joined_runs))
}

/// The line of the last 5 s (`crate::host::meter`), per frame.
pub(crate) fn report(frames: f64) {
    let seen = SEEN.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    let runs = RUNS.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    if !on() {
        return;
    }
    let frames = frames.max(1e-9);
    let per = |v: u64| v as f64 / frames;
    let title = seen[0] + seen[1] + seen[2];
    // (a run executed call by call joined nothing: not in runs[2] and runs[3])
    let host = host_executions(title, runs[3], runs[2]);
    tracing::info!(
        "indirect runs (LARP_INDIRECT_BATCH=1) the last 5 s, per frame: title indirect executions {:.0} (draws without a \
         count buffer {:.0}, with one {:.0}, dispatches and others {:.0}); on the host {:.0} executions: {:.0} runs of \
         {:.0} calls, {:.0} of them joined from two or more calls holding {:.0}; runs executed call by call {:.1}, let go with a \
         reset {:.1}",
        per(title),
        per(seen[0]),
        per(seen[1]),
        per(seen[2]),
        per(host),
        per(runs[0]),
        per(runs[1]),
        per(runs[2]),
        per(runs[3]),
        per(runs[4]),
        per(runs[5]),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(signature: usize, kind: u32, stride: u32, max: u32, address: u64) -> Piece {
        Piece { signature, kind, stride, max, arguments: 0x1000, offset: 0, address }
    }

    #[test]
    fn only_draw_kinds_without_a_count_are_held() {
        assert!(holdable(0, 16, 1, false, false));
        assert!(holdable(1, 20, 3, false, false));
        assert!(holdable(10, 12, 1, false, false));
        // A dispatch never: the host splits and bounds them one by one.
        assert!(!holdable(2, 12, 1, false, false));
        assert!(!holdable(105, 12, 1, false, false));
        // A count buffer bounds an execution by itself.
        assert!(!holdable(0, 16, 1, true, false));
        // Records bounded on the card: every execution alone, as before.
        assert!(!holdable(0, 16, 1, false, true));
        // No records, too many, or no stride.
        assert!(!holdable(0, 16, 0, false, false));
        assert!(!holdable(0, 16, MAX_RECORDS + 1, false, false));
        assert!(holdable(0, 16, MAX_RECORDS, false, false));
        assert!(!holdable(0, 0, 1, false, false));
    }

    #[test]
    fn consecutive_records_join_in_order() {
        let mut run = Run::new(piece(1, 1, 20, 1, 0x10_000));
        let second = piece(1, 1, 20, 2, 0x10_000 + 20);
        assert!(run.joins(&second));
        run.push(second);
        assert_eq!(run.records, 3);
        let third = piece(1, 1, 20, 1, 0x10_000 + 60);
        assert!(run.joins(&third));
        run.push(third);
        assert_eq!(run.records, 4);
        assert_eq!(run.pieces.len(), 3);
        // The run executes as its first call with the sum of the records.
        assert_eq!(run.first().address, 0x10_000);
    }

    #[test]
    fn a_gap_an_overlap_or_a_step_back_does_not_join() {
        let run = Run::new(piece(1, 0, 16, 2, 0x2000));
        assert!(!run.joins(&piece(1, 0, 16, 1, 0x2000 + 16 * 2 + 16)), "a gap");
        assert!(!run.joins(&piece(1, 0, 16, 1, 0x2000 + 16)), "an overlap");
        assert!(!run.joins(&piece(1, 0, 16, 1, 0x2000)), "the same records again");
        assert!(!run.joins(&piece(1, 0, 16, 1, 0x2000 - 16)), "the record before");
        assert!(run.joins(&piece(1, 0, 16, 1, 0x2000 + 32)));
    }

    #[test]
    fn another_signature_kind_or_stride_does_not_join() {
        let run = Run::new(piece(1, 0, 16, 1, 0x2000));
        assert!(!run.joins(&piece(2, 0, 16, 1, 0x2010)), "another signature");
        assert!(!run.joins(&piece(1, 1, 16, 1, 0x2010)), "another kind");
        assert!(!run.joins(&piece(1, 0, 20, 1, 0x2010)), "another stride");
    }

    #[test]
    fn runs_stop_at_their_limits_and_never_wrap() {
        let mut run = Run::new(piece(1, 0, 16, MAX_RECORDS - 1, 0x4000));
        let end = 0x4000 + 16 * u64::from(MAX_RECORDS - 1);
        assert!(run.joins(&piece(1, 0, 16, 1, end)));
        assert!(!run.joins(&piece(1, 0, 16, 2, end)), "past the records a run holds");
        run.push(piece(1, 0, 16, 1, end));
        assert!(!run.joins(&piece(1, 0, 16, 1, end + 16)));

        let mut run = Run::new(piece(1, 0, 16, 1, 0x4000));
        for i in 1..MAX_PIECES {
            let next = piece(1, 0, 16, 1, 0x4000 + 16 * u64::from(i));
            assert!(run.joins(&next));
            run.push(next);
        }
        assert!(!run.joins(&piece(1, 0, 16, 1, 0x4000 + 16 * u64::from(MAX_PIECES))), "past the calls a run holds");

        // An end past the address space is no place.
        let run = Run::new(piece(1, 0, 16, 1, u64::MAX - 8));
        assert!(!run.joins(&piece(1, 0, 16, 1, 7)));
    }

    #[test]
    fn a_held_run_is_joined_taken_and_started() {
        let held = Held::default();
        assert!(!held.any());
        assert!(!held.join(piece(1, 0, 16, 1, 0x2000)), "nothing held: nothing to join");
        held.start(piece(1, 0, 16, 1, 0x2000));
        assert!(held.any());
        assert!(held.join(piece(1, 0, 16, 1, 0x2010)));
        assert!(!held.join(piece(1, 0, 16, 1, 0x2040)), "a gap: not joined, the run unchanged");
        let run = held.take().expect("held");
        assert!(!held.any());
        assert_eq!((run.records, run.pieces.len()), (2, 2));
        assert!(held.take().is_none());
    }

    #[test]
    fn host_executions_count_a_run_once() {
        // 10 calls, two runs of 3 and 4 calls joined: 10 - (7 - 2) = 5.
        assert_eq!(host_executions(10, 7, 2), 5);
        assert_eq!(host_executions(10, 0, 0), 10);
    }
}

//! Diagnostics: whether the title rewrites fed-heap bytes the card may still
//! read: measured before any direct write (`heapfeed::direct`; Nipeno, PR #289).
//!
//! On the console the CPU writes this memory in place, and the title waits
//! on its own fences before it rewrites a record the card still reads. Here
//! every announcement goes up by a queued copy, just ahead of the
//! submission that needs it, which would hide a title that does not wait.
//! Writing in place instead is only as safe as that protocol, so it is
//! counted first.
//!
//! Per [`SPAN`]-byte stripe of the heap, the newest submission whose copies
//! wrote it ([`sent`]). An announcement that touches a stripe whose
//! submission has not finished (`crate::host::finished`) is "in the air":
//! a write in place there could change bytes that submission's lists read.
//! The heap is bindless, so which stripes a submission reads is not known;
//! the stripe its own copies wrote is the best proxy for what it reads.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::Queued;
use super::lanes::SPAN;

/// Per stripe: the newest submission number whose copies wrote it.
static SENT: OnceLock<Box<[AtomicU64]>> = OnceLock::new();

/// Announcements and their bytes: all; those made while any submission was
/// in the air; those touching a stripe in the air (and the bytes in such
/// stripes).
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

fn stripes(heap_len: usize) -> &'static [AtomicU64] {
    SENT.get_or_init(|| (0..heap_len.div_ceil(SPAN)).map(|_| AtomicU64::new(0)).collect())
}

/// Submission `number`'s copies are `queued` (heap offsets `at..at + len`).
pub(super) fn sent(heap_len: usize, queued: &[Queued], number: u64) {
    if heap_len == 0 {
        return;
    }
    let stripes = stripes(heap_len);
    for q in queued {
        let (from, to) = (q.at as usize, (q.at + q.len) as usize);
        if from >= to {
            continue;
        }
        for s in from / SPAN..=(to - 1) / SPAN {
            if let Some(slot) = stripes.get(s) {
                slot.fetch_max(number, Relaxed);
            }
        }
    }
}

/// The title announced heap offsets `[from, to)`.
pub(super) fn announced(heap_len: usize, from: usize, to: usize) {
    if heap_len == 0 || from >= to {
        return;
    }
    let finished = crate::host::finished();
    let stripes = stripes(heap_len);
    let len = (to - from) as u64;
    COUNTS[0].fetch_add(1, Relaxed);
    COUNTS[1].fetch_add(len, Relaxed);
    if crate::host::started() > finished {
        COUNTS[2].fetch_add(1, Relaxed);
        COUNTS[3].fetch_add(len, Relaxed);
    }
    let mut air_bytes = 0;
    for s in from / SPAN..=(to - 1) / SPAN {
        if stripes.get(s).is_some_and(|slot| slot.load(Relaxed) > finished) {
            let (a, b) = (from.max(s * SPAN), to.min((s + 1) * SPAN));
            air_bytes += (b - a) as u64;
        }
    }
    if air_bytes > 0 {
        COUNTS[4].fetch_add(1, Relaxed);
        COUNTS[5].fetch_add(air_bytes, Relaxed);
    }
}

/// The meter's line (`heapfeed::line`): per frame, and the shares.
pub(super) fn line(frames: f64) {
    let c: [u64; 6] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
    if c[0] == 0 {
        return;
    }
    let pct = |a: u64, b: u64| if b == 0 { 0.0 } else { 100.0 * a as f64 / b as f64 };
    tracing::debug!(
        "the fed graphics heap's announcements per frame: {:.0} ({:.2} MB); made while a submission was in the air \
         {:.1} %; touching a stripe whose submission was in the air {:.1} % of announcements ({:.1} % of bytes; {:.0} a frame)",
        c[0] as f64 / frames,
        c[1] as f64 / 1e6 / frames,
        pct(c[2], c[0]),
        pct(c[4], c[0]),
        pct(c[5], c[1]),
        c[4] as f64 / frames,
    );
}

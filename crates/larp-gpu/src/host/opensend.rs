//! Buffer objects a submission's lists used under an open write lock
//! (`crate::bufobj`): the title wrote the bytes a list reads before it
//! recorded the use, and the close that would send them up has not come or
//! comes later, so the object's bytes as they are now go up ahead of the
//! submission, as the console's GPU reads them when the list runs.
//!
//! `LARP_OPEN_SEND_ONCE=1` (off by default): each object once a submission
//! however many of its lists used it (read after the last list is taken,
//! so its bytes are as new as the last of the old reads), and not at all
//! when its lock closed since the use and that close's upload is queued
//! already (it read the bytes after the use, and goes up ahead of this
//! submission too). A lock open again now still sends.
//!
//! One line each 5 s says what whole-buffer uploads cost ([`line`]).
//! A child module of `host`, split out of it to keep that file under the
//! asset policy's size limit.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};

use crate::bufobj::Object;

/// `LARP_OPEN_SEND_ONCE=1`.
fn once() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_OPEN_SEND_ONCE").is_ok_and(|v| v == "1"))
}

/// Since the last [`line`]: sends not made as a repeat in one submission
/// (count, bytes), as the lock closed and its upload was queued (count,
/// bytes).
static SKIPPED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// The uses of `runs`' lists under an open write lock, taken; their objects'
/// bytes up (`crate::shadow::object_written`), ahead of this submission.
pub(super) fn send(runs: &[&super::HostList]) {
    let mut uses: Vec<Arc<Object>> = Vec::new();
    for l in runs {
        // Diagnostics: the list's uses of textures against the title's
        // barriers, in the order of submission.
        #[cfg(feature = "diagnostics")]
        crate::barriers::submitted(l);
        let used = l.take_open_uses();
        for object in used.iter().filter(|o| o.in_class()) {
            crate::bufobj::lock_event(object);
            uses.push(object.clone());
        }
        #[cfg(feature = "diagnostics")]
        if !used.is_empty() {
            crate::bufobj::submitting(used);
        }
    }
    let (up, skipped) = plan(&uses, once());
    for (count, n) in SKIPPED.iter().zip(skipped) {
        count.fetch_add(n, Relaxed);
    }
    for object in &up {
        send_one(object);
    }
}

/// Which of a submission's open-lock uses (`uses`, in submission order) go
/// up: every one; with `once` each object once, and not one whose close
/// queued its upload since. With what was not sent: repeats, their bytes,
/// closed, their bytes.
fn plan(uses: &[Arc<Object>], once: bool) -> (Vec<Arc<Object>>, [u64; 4]) {
    let mut skipped = [0u64; 4];
    if !once {
        return (uses.to_vec(), skipped);
    }
    let mut each = Vec::new();
    for o in uses {
        if !push_new(&mut each, o) {
            skipped[0] += 1;
            skipped[1] += o.len as u64;
        }
    }
    each.retain(|o| {
        let closed = o.close_queued();
        if closed {
            skipped[2] += 1;
            skipped[3] += o.len as u64;
        }
        !closed
    });
    (each, skipped)
}

fn send_one(object: &Arc<Object>) {
    if matches!(crate::shadow::object_written(object), crate::bufobj::Closed::Sent) {
        crate::bufobj::sent_at_submission(object.len as u64);
    }
}

/// Pushes `item` unless `each` holds it already; whether it was pushed.
fn push_new<T>(each: &mut Vec<Arc<T>>, item: &Arc<T>) -> bool {
    if each.iter().any(|o| Arc::ptr_eq(o, item)) {
        return false;
    }
    each.push(item.clone());
    true
}

/// The 5 s line (every build): whole-buffer uploads from title memory a
/// frame, by what sent them.
pub(super) fn line(frames: f64) {
    static LAST: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
    let [closes, close_bytes, open, open_bytes] = crate::bufobj::whole_uploads();
    let taken = crate::shadow::OWNED_UPLOADS[2].load(Relaxed);
    let taken_bytes = crate::shadow::OWNED_UPLOADS[3].load(Relaxed);
    let d: Vec<f64> = [closes, close_bytes, open, open_bytes, taken, taken_bytes]
        .iter()
        .zip(&LAST)
        .map(|(&now, last)| now.saturating_sub(last.swap(now, Relaxed)) as f64 / frames)
        .collect();
    let s: Vec<f64> = SKIPPED.iter().map(|c| c.swap(0, Relaxed) as f64 / frames).collect();
    if crate::perf_flags::page_sends() {
        static PAGES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
        let p: Vec<f64> = crate::shadow::PAGE_SENDS
            .iter()
            .zip(&PAGES)
            .map(|(c, last)| {
                let now = c.load(Relaxed);
                now.saturating_sub(last.swap(now, Relaxed)) as f64 / frames
            })
            .collect();
        tracing::info!(
            "LARP_PAGE_SENDS a frame: buffer object closes with no page changed {:.1}, sent by pages {:.1} ({:.2} MB of {:.2} MB whole)",
            p[0],
            p[1],
            p[2] / 1e6,
            p[3] / 1e6,
        );
    }
    // A send at a submission counts as a close's too (`crate::bufobj::sent`).
    tracing::info!(
        "whole-buffer uploads a frame: buffer objects at a write lock's close {:.1} ({:.2} MB), at a submission of a list \
         that used one under an open write lock {:.1} ({:.2} MB); taken buffers at a close {:.1} ({:.2} MB); \
         LARP_OPEN_SEND_ONCE={}: not sent as repeats in one submission {:.1} ({:.2} MB), as its close sent it {:.1} \
         ({:.2} MB)",
        (d[0] - d[2]).max(0.0),
        (d[1] - d[3]).max(0.0) / 1e6,
        d[2],
        d[3] / 1e6,
        d[4],
        d[5] / 1e6,
        u8::from(once()),
        s[0],
        s[1] / 1e6,
        s[2],
        s[3] / 1e6,
    );
}

#[cfg(test)]
mod tests {
    use super::{plan, push_new};
    use crate::bufobj::{Heap, Object, close_begins, close_ends, lock_closing, lock_opened};
    use std::sync::Arc;

    /// Uses of two objects by three lists of one submission: each sent once,
    /// in the order of its first use; equal values that are not the same
    /// object are both sent.
    #[test]
    fn each_object_once_in_first_use_order() {
        let (a, b, a_twin) = (Arc::new(7u32), Arc::new(9u32), Arc::new(7u32));
        let uses = [&a, &b, &a, &b, &a_twin, &a];
        let mut each = Vec::new();
        let pushed: Vec<bool> = uses.iter().map(|o| push_new(&mut each, o)).collect();
        assert_eq!(pushed, [true, true, false, false, true, false]);
        assert_eq!(each.len(), 3);
        assert!(Arc::ptr_eq(&each[0], &a) && Arc::ptr_eq(&each[1], &b) && Arc::ptr_eq(&each[2], &a_twin));
    }

    fn object(start: usize, len: usize) -> Arc<Object> {
        let o = Object::new(start, len, 0x8, 0, Heap::WcHeap, true, false);
        lock_opened(&o);
        o
    }

    /// The pattern of one submission in the #238 logs: two ring members kept
    /// open across the frame (2.5 MiB, 156 KiB), each used by two lists; two
    /// objects used under their lock and closed (their close's upload
    /// queued) before the submission (928 KiB, 12 KiB); one whose close is
    /// under way (its upload not queued yet) and one opened again after its
    /// close.
    #[test]
    fn report_pattern_volume() {
        let ring = object(0x1000_0000, 2_621_440);
        let small_ring = object(0x2000_0000, 159_744);
        let closed = object(0x3000_0000, 950_272);
        let tiny = object(0x4000_0000, 12_288);
        let closing = object(0x5000_0000, 65_536);
        let again = object(0x6000_0000, 4096);
        for o in [&closed, &tiny, &again] {
            close_begins(o);
            lock_closing(o);
            close_ends(o);
        }
        close_begins(&closing);
        lock_closing(&closing);
        lock_opened(&again);
        let uses = [&ring, &closed, &small_ring, &ring, &tiny, &small_ring, &closing, &again].map(Arc::clone);
        let bytes = |v: &[Arc<Object>]| v.iter().map(|o| o.len as u64).sum::<u64>();

        let (all, none) = plan(&uses, false);
        assert_eq!((all.len(), none), (8, [0; 4]));
        let (up, skipped) = plan(&uses, true);
        assert_eq!(up.len(), 4);
        assert!([&ring, &small_ring, &closing, &again].iter().all(|o| up.iter().any(|u| Arc::ptr_eq(u, o))));
        assert_eq!(skipped, [2, 2_621_440 + 159_744, 2, 950_272 + 12_288]);
        assert_eq!(bytes(&all), bytes(&up) + skipped[1] + skipped[3]);
        // 6.59 MB before, 2.85 MB after.
        assert_eq!((bytes(&all), bytes(&up)), (6_594_560, 2_850_816));
        close_ends(&closing);
    }
}

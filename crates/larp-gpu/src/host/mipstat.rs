//! With `LARP_SUBMIT_TIMES=1`: what the mip handles' part of a submission
//! (`Host::mips_send`, the place `TexMips`) did a frame, beside its time
//! split into `MipsTrim` (the kept store's look and the ops' taking),
//! `TexMips` (recording and sending the list) and `MipsRemake` (the slots
//! showing a handle made again). For #238, where `TexMips` was 9-15 ms a
//! frame on one PC and 0.4 ms on another.
//! A child module of `host`, split out of it to keep that file under the
//! asset policy's size limit.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Submissions with ops, uploads, their regions, card copies, their
/// regions, shows, slots made again.
pub(super) const SENDS: usize = 0;
pub(super) const UPLOADS: usize = 1;
pub(super) const UPLOAD_REGIONS: usize = 2;
pub(super) const COPIES: usize = 3;
pub(super) const COPY_REGIONS: usize = 4;
pub(super) const SHOWS: usize = 5;
pub(super) const REMADE: usize = 6;
static COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

pub(super) fn add(what: usize, n: usize) {
    if crate::submitzones::timed() {
        COUNTS[what].fetch_add(n as u64, Relaxed);
    }
}

/// The line over `frames` frames (with `LARP_SUBMIT_TIMES`).
pub(super) fn line(frames: f64) {
    static LAST_MADE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
    let c: Vec<f64> = COUNTS.iter().map(|c| c.swap(0, Relaxed) as f64 / frames).collect();
    let made: Vec<f64> = crate::texevents::made_by()
        .iter()
        .zip(&LAST_MADE)
        .map(|(&now, last)| now.saturating_sub(last.swap(now, Relaxed)) as f64 / frames)
        .collect();
    tracing::info!(
        "mip handles a frame (LARP_SUBMIT_TIMES): {:.1} sends with ops; uploads {:.1} ({:.1} regions), card copies {:.1} \
         ({:.1} regions), shows {:.1}, slots made again {:.1}; host textures made by the texture thread {:.1}, a drain \
         (the submitting thread) {:.1}, a bind {:.1}",
        c[SENDS],
        c[UPLOADS],
        c[UPLOAD_REGIONS],
        c[COPIES],
        c[COPY_REGIONS],
        c[SHOWS],
        c[REMADE],
        made[0],
        made[1],
        made[2],
    );
}

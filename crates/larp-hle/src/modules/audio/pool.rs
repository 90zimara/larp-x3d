//! Two XMA decoder switches from Dan's Nerr fork (larp-dan/nerr-fork
//! eb8337b, GPL-3.0-or-later; there from larp-dan's `larp-dan-src` 5842903
//! and 6f43247, the pool after gamingwithhomie's larp PR #763 by DavidDsz),
//! both off by default for A/B:
//!
//! - `LARP_XMA_POOL=1`: no allocation or free on the audio threads' way for a
//!   voice once there are buffers. A disabled voice's sample buffers go back
//!   to a pool made with the context array (one pair per context), the next
//!   voice enabled takes them, and each voice decodes its frames into a
//!   buffer it keeps. The process heap's lock is every thread's, and a long
//!   session makes it slow to get. The samples are the same.
//! - `LARP_XMA_RESCAN=1`: a voice enabled while a decoding pass runs is taken
//!   into that pass. A pass over many voices lasts up to tens of ms and the
//!   title's voices are chains of contexts some 20 to 30 ms long: a context
//!   enabled behind the pass's list waited for the pass's end for its first
//!   block (larp-dan measured 4 to 9 % of voices over 3 ms, some over 12 ms).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use larp_formats::xma;

use super::{SAMPLES_PER_BLOCK, lock, tuning};

/// Whether `LARP_XMA_POOL=1` (asked once).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_XMA_POOL").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("LARP_XMA_POOL=1: XMA voices' sample buffers are pooled and kept");
        }
        on
    })
}

/// Whether `LARP_XMA_RESCAN=1` (asked once).
pub(super) fn rescan() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_XMA_RESCAN").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("LARP_XMA_RESCAN=1: a voice enabled during a decoding pass is taken into that pass");
        }
        on
    })
}

/// The sample buffers of disabled voices, for the next ones enabled.
static BUFFERS: Mutex<Vec<(VecDeque<i16>, Vec<i16>)>> = Mutex::new(Vec::new());

/// Room for a frame and a block on their way out, per channel.
const VOICE_SAMPLES: usize = 2 * (xma::FRAME_SAMPLES + SAMPLES_PER_BLOCK);

/// A voice's buffers with room for two channels: its PCM (with what is kept
/// decoded ahead, `LARP_AUDIO_BUFFER_MS`, at the highest rate) and the frame
/// being decoded.
fn new_buffers() -> (VecDeque<i16>, Vec<i16>) {
    let ahead = 48 * tuning().lead_ms as usize;
    (VecDeque::with_capacity(2 * (VOICE_SAMPLES + ahead)), Vec::with_capacity(2 * xma::FRAME_SAMPLES))
}

/// Makes buffers for `contexts` voices now, rather than as the voices play.
pub(super) fn prefill(contexts: usize) {
    let mut spare = lock(&BUFFERS);
    let more = contexts.saturating_sub(spare.len());
    spare.reserve(more);
    while spare.len() < contexts {
        spare.push(new_buffers());
    }
}

/// Buffers for a voice being enabled: `old`'s if it is enabled again
/// without a disable between, else a pair from the pool (or new ones).
pub(super) fn take(old: Option<(VecDeque<i16>, Vec<i16>)>) -> (VecDeque<i16>, Vec<i16>) {
    match old {
        Some((mut pcm, mut frame)) => {
            pcm.clear();
            frame.clear();
            (pcm, frame)
        }
        None => lock(&BUFFERS).pop().unwrap_or_else(new_buffers),
    }
}

/// A disabled voice's buffers back to the pool, emptied (dropped when the
/// pool holds one pair per context already).
pub(super) fn give(mut pcm: VecDeque<i16>, mut frame: Vec<i16>) {
    pcm.clear();
    frame.clear();
    let mut spare = lock(&BUFFERS);
    if spare.len() < spare.capacity() {
        spare.push((pcm, frame));
    } else {
        drop(spare);
        drop((pcm, frame));
    }
}

/// Enable commands so far (`LARP_XMA_RESCAN`).
static ENABLES: AtomicU64 = AtomicU64::new(0);

/// An enable command was run (`LARP_XMA_RESCAN`).
pub(super) fn enabled() {
    ENABLES.fetch_add(1, Ordering::Release);
}

/// Enable commands so far (`LARP_XMA_RESCAN`).
pub(super) fn enables() -> u64 {
    ENABLES.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::{BUFFERS, give, take};
    use crate::modules::audio::lock;

    /// A voice enabled again (without a disable between) keeps its own
    /// buffers, emptied; disabled, it gives them back emptied.
    #[test]
    fn reenabled_voices_reuse_cleared_buffers() {
        let (mut pcm, mut frame) = take(None);
        pcm.extend([1i16; 300]);
        frame.extend([2i16; 300]);
        let (room, at) = (pcm.capacity(), frame.as_ptr() as usize);
        let (pcm, frame) = take(Some((pcm, frame)));
        assert_eq!((pcm.len(), frame.len()), (0, 0), "old samples are gone");
        assert_eq!((pcm.capacity(), frame.as_ptr() as usize), (room, at), "the same buffers, not new ones");
        // (Room in the pool, as the context array makes it.)
        lock(&BUFFERS).reserve(1);
        give(pcm, frame);
        let spare = lock(&BUFFERS);
        let back = spare.iter().find(|(_, f)| f.as_ptr() as usize == at);
        assert!(back.is_some_and(|(p, f)| p.is_empty() && f.is_empty()), "given back emptied");
    }
}

//! `LARP_SUBMIT_TRIMS=1` (off by default; uwutaube, PR #272 "Wave 16"): what sends and sweeps
//! let go of goes to the reaper thread in batches, and the reaper has more room.

use super::{REAPER_BYTE_BUDGET, retire, retire_release};

/// [`REAPER_BYTE_BUDGET`] with `LARP_SUBMIT_TRIMS=1`.
const REAPER_BYTE_BUDGET_TRIMS: usize = 256 * 1024 * 1024;

/// The reaper's byte budget: [`REAPER_BYTE_BUDGET`], or [`REAPER_BYTE_BUDGET_TRIMS`] with
/// `LARP_SUBMIT_TRIMS=1`.
pub(super) fn reaper_budget() -> usize {
    if crate::perf_flags::submit_trims() { REAPER_BYTE_BUDGET_TRIMS } else { REAPER_BYTE_BUDGET }
}

/// `objects`, let go of by a send or a sweep, once every submission running now has finished:
/// with `LARP_SUBMIT_TRIMS=1` as one [`retire_release`] entry of `bytes` (dropped on the reaper
/// thread), else each by [`retire`], as before (PR #272 "Wave 16"). Only for objects whose drop
/// does nothing but release (no completion work such as `rt::Remake`).
pub(crate) fn retire_all<T: Send + 'static>(bytes: usize, objects: Vec<T>) {
    if objects.is_empty() {
        return;
    }
    if crate::perf_flags::submit_trims() {
        retire_release(bytes, objects);
    } else {
        for object in objects {
            retire(object);
        }
    }
}

/// [`retire`], or with `LARP_SUBMIT_TRIMS=1` [`retire_release`] (dropped on the reaper thread):
/// for one object whose drop does nothing but release.
pub(crate) fn retire_one<T: Send + 'static>(bytes: usize, object: T) {
    if crate::perf_flags::submit_trims() {
        retire_release(bytes, object);
    } else {
        retire(object);
    }
}

//! A thread of the title's parked until something it may be polling for
//! has moved (`LARP_RENDER_FENCE_WAIT`, on; `=0` off; the title's side is in
//! `larp_hle::modules::waits`).
//!
//! The title's render thread waits for its fence by reading the fence's
//! memory in a loop with `Sleep(0)` between the reads: about 8,000 calls and
//! 4.75 ms of a processor a frame at priority 15 (measured 10 Dec 2026).
//! The layer moves every fence value with [`crate::fence::set`] and stores
//! every value a list writes into title memory with
//! `crate::queue::Written::write`; both call [`moved`]. A waiter parks on
//! [`EPOCH`] with `WaitOnAddress` and is woken by any of them: one that
//! wakes for a move it does not wait for looks at its memory again and
//! parks again, which is correct; one that is never woken ends at its
//! timeout. Not woken at all is only possible for memory written some
//! other way (the title's own CPU stores), hence the timeout.
//!
//! No lost wake: the waiter is counted in [`PARKED`] and reads [`EPOCH`]
//! before it looks at its memory; a mover stores its value, then bumps
//! [`EPOCH`], then wakes if anyone is parked (all sequentially consistent).
//! A store the waiter's look missed comes after that look, so its bump comes
//! after the waiter's read of [`EPOCH`] and its wake after the waiter was
//! counted: `WaitOnAddress` then either sees the new epoch at once or gets
//! the wake.

use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

use windows_sys::Win32::System::Threading::{WaitOnAddress, WakeByAddressAll};

/// Bumped by every move ([`moved`]); the word waiters park on.
static EPOCH: AtomicU32 = AtomicU32::new(0);

/// Threads parked or about to park on [`EPOCH`]: a move with none wakes
/// nobody (no call into Windows).
static PARKED: AtomicU32 = AtomicU32::new(0);

/// A fence's value or a value in title memory has moved: parked waiters
/// look again.
#[inline]
pub(crate) fn moved() {
    EPOCH.fetch_add(1, SeqCst);
    if PARKED.load(SeqCst) != 0 {
        // SAFETY: the address of a static.
        unsafe { WakeByAddressAll((&raw const EPOCH).cast()) };
    }
}

/// How a [`park_unless`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parked {
    /// `done` held before parking: not parked.
    Ready,
    /// Woken by a move (or spuriously).
    Woken,
    /// Its timeout passed with no wake.
    TimedOut,
}

/// Parks this thread until something moves ([`moved`]) or `timeout_ms`
/// passes, unless `done` (the caller's look at its memory) holds first.
/// The caller looks again after it returns: a wake says only that
/// something moved.
pub fn park_unless(done: impl FnOnce() -> bool, timeout_ms: u32) -> Parked {
    PARKED.fetch_add(1, SeqCst);
    let seen = EPOCH.load(SeqCst);
    if done() {
        PARKED.fetch_sub(1, SeqCst);
        return Parked::Ready;
    }
    // SAFETY: both addresses are valid for 4 bytes for the call.
    let woken = unsafe {
        WaitOnAddress((&raw const EPOCH).cast(), (&raw const seen).cast(), 4, timeout_ms)
    };
    PARKED.fetch_sub(1, SeqCst);
    // A wait that returns false has timed out (the only failure it has):
    // unless the epoch moved anyway, count it so.
    if woken != 0 || EPOCH.load(SeqCst) != seen {
        Parked::Woken
    } else {
        Parked::TimedOut
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;
    use std::time::{Duration, Instant};

    #[test]
    fn ready_does_not_park() {
        let began = Instant::now();
        assert_eq!(park_unless(|| true, 1_000), Parked::Ready);
        assert!(began.elapsed() < Duration::from_millis(500));
        assert_eq!(PARKED.load(SeqCst), 0);
    }

    #[test]
    fn nothing_moving_times_out() {
        // Other tests may move the epoch meanwhile: then it is woken, also
        // fine; loop until a quiet try.
        for _ in 0..50 {
            if park_unless(|| false, 5) == Parked::TimedOut {
                return;
            }
        }
        panic!("never timed out");
    }

    #[test]
    fn a_move_wakes_the_parked_thread() {
        let word = Arc::new(AtomicU64::new(0));
        let w = word.clone();
        let mover = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            w.store(7, SeqCst);
            moved();
        });
        let began = Instant::now();
        // As the title does: look, park, look again.
        loop {
            if word.load(SeqCst) >= 7 {
                break;
            }
            let r = park_unless(|| word.load(SeqCst) >= 7, 10_000);
            assert_ne!(r, Parked::TimedOut);
        }
        // Well before the 10 s timeout.
        assert!(began.elapsed() < Duration::from_secs(5));
        mover.join().unwrap();
    }

    #[test]
    fn no_wake_is_lost_under_many_moves() {
        // A mover steps a counter 2,000 times, each step with a move; the
        // waiter waits for each value in turn with a long timeout. A lost
        // wake would cost the whole timeout.
        let word = Arc::new(AtomicU64::new(0));
        let w = word.clone();
        let mover = std::thread::spawn(move || {
            for i in 1..=2_000u64 {
                w.store(i, SeqCst);
                moved();
                if i % 64 == 0 {
                    std::thread::yield_now();
                }
            }
        });
        let began = Instant::now();
        let mut timeouts = 0;
        for want in [1u64, 500, 1_000, 1_999, 2_000] {
            while word.load(SeqCst) < want {
                if park_unless(|| word.load(SeqCst) >= want, 2_000) == Parked::TimedOut {
                    timeouts += 1;
                }
            }
        }
        mover.join().unwrap();
        assert_eq!(timeouts, 0);
        assert!(began.elapsed() < Duration::from_secs(2));
    }
}

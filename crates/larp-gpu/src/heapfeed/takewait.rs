//! `LARP_HEAPFEED_WAIT=block` (off; with `LARP_HEAPFEED_UNLOCKED=1`): a send
//! that waits for an epoch's copies to take their bytes spins 64 times, then
//! sleeps on a condition variable that the last copy taken wakes, instead of
//! spinning 2,000 times and then yielding in a loop. On Windows a yield
//! hands the processor only to threads of the same or higher priority, so a
//! raised submitting thread could keep yielding while the lower-priority
//! title thread that holds the bytes waits for a processor.
//!
//! After LarpCeption (github.com/larpalpatin/LarpCeption, GPL-3.0; commit
//! c884a22, `crates/larp-gpu/src/heapfeed.rs` `wait_in_flight`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

/// Whether `LARP_HEAPFEED_WAIT=block` (asked once).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_HEAPFEED_WAIT").is_ok_and(|v| v.trim() == "block");
        if on {
            tracing::info!("LARP_HEAPFEED_WAIT=block: a send waiting for the fed heap's bytes sleeps until they are taken");
        }
        on
    })
}

/// Threads asleep in [`wait`].
static WAITERS: AtomicU64 = AtomicU64::new(0);
static LOCK: Mutex<()> = Mutex::new(());
static WOKEN: Condvar = Condvar::new();

/// `n` copies counted in `taking` hold their bytes; the last wakes the waiters.
pub(super) fn taken(taking: &AtomicU64, n: u64) {
    // SeqCst with the waiters' count in `wait`: one of the two sees the other.
    if taking.fetch_sub(n, Ordering::SeqCst) == n && WAITERS.load(Ordering::SeqCst) != 0 {
        let _held = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        WOKEN.notify_all();
    }
}

/// Until `taking` is 0: a short spin, then asleep.
pub(super) fn wait(taking: &AtomicU64) {
    for _ in 0..64 {
        if taking.load(Ordering::Acquire) == 0 {
            return;
        }
        std::hint::spin_loop();
    }
    WAITERS.fetch_add(1, Ordering::SeqCst);
    let mut held = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    while taking.load(Ordering::SeqCst) != 0 {
        // A bound on the sleep as well, should a wake be missed.
        held = WOKEN
            .wait_timeout(held, Duration::from_millis(2))
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    drop(held);
    WAITERS.fetch_sub(1, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn waiter_wakes_when_the_last_copy_is_taken() {
        let taking = Arc::new(AtomicU64::new(0));
        for round in 0..200u64 {
            let n = 1 + round % 7;
            taking.fetch_add(n, Ordering::SeqCst);
            let workers: Vec<_> = (0..n)
                .map(|k| {
                    let taking = taking.clone();
                    std::thread::spawn(move || {
                        if (round + k) % 3 == 0 {
                            std::thread::sleep(Duration::from_micros(200));
                        }
                        taken(&taking, 1);
                    })
                })
                .collect();
            wait(&taking);
            assert_eq!(taking.load(Ordering::SeqCst), 0, "round {round}");
            for w in workers {
                w.join().unwrap();
            }
        }
    }
}

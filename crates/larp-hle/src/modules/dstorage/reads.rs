//! `LARP_DSTORAGE_FILE_READS=1..64` (unset: no limit): how many archive reads run at once,
//! apart from the workers that decode them; `2` for a game on a hard disk or a slow SSD, where
//! many reads at once seek against each other. From larp-amd 4.6.1 (GPL-3.0-or-later), via
//! larp-frontier v2026.12.08-exp2.

use std::sync::{Condvar, Mutex, OnceLock};

pub(super) struct Limit {
    available: Mutex<usize>,
    ready: Condvar,
}

/// A read's turn: given back when dropped.
pub(super) struct Permit(&'static Limit);

impl Drop for Permit {
    fn drop(&mut self) {
        *self.0.available.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.0.ready.notify_one();
    }
}

/// Waits for a read's turn; `None` (at once) without a limit.
pub(super) fn permit() -> Option<Permit> {
    let limit = limit()?;
    let available = limit.available.lock().unwrap_or_else(|e| e.into_inner());
    let mut available = limit.ready.wait_while(available, |n| *n == 0).unwrap_or_else(|e| e.into_inner());
    *available -= 1;
    Some(Permit(limit))
}

fn limit() -> Option<&'static Limit> {
    static LIMIT: OnceLock<Option<Limit>> = OnceLock::new();
    LIMIT
        .get_or_init(|| {
            let value = std::env::var("LARP_DSTORAGE_FILE_READS").ok()?;
            let Some(reads) = reads_of(&value) else {
                tracing::warn!(%value, "dstorage: LARP_DSTORAGE_FILE_READS must be between 1 and 64; no limit");
                return None;
            };
            tracing::info!(reads, "dstorage: archive reads at once limited (LARP_DSTORAGE_FILE_READS)");
            Some(Limit { available: Mutex::new(reads), ready: Condvar::new() })
        })
        .as_ref()
}

fn reads_of(value: &str) -> Option<usize> {
    value.trim().parse().ok().filter(|n| (1..=64).contains(n))
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_between_1_and_64() {
        assert_eq!(super::reads_of(" 2 "), Some(2));
        assert_eq!(super::reads_of("64"), Some(64));
        assert_eq!(super::reads_of("0"), None);
        assert_eq!(super::reads_of("65"), None);
        assert_eq!(super::reads_of("x"), None);
    }
}

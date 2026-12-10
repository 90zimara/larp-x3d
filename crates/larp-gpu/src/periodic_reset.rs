//! `LARP_FRAME_RESET_MINUTES=<n>` (off by default): the title's frame reset asked for every `n`
//! minutes of play, with no setting changed.
//!
//! Soft shadows above Low draw 16 x 16 blocks that grow over a session, and changing the setting
//! clears them until they come back. Soft shadows are a field of the title's restart list
//! (`larp_game::settings::When::Reset`): the change raises `g_frame_reset_request`, and at its next
//! frame boundary the render thread gives its alias pool back and makes its targets, pools and
//! passes again (`crate::dlss`, which raises the same byte for an upscaler change). So whatever
//! grows lives in what that remakes. This switch asks for the same reset on a timer: if the blocks
//! go at each reset, what grows is reset-made state; and it is a way round them until its cause is
//! fixed. Each reset is a hitch (the targets made again), so the interval is in minutes.
//!
//! The timer counts from the start or the last frame reset of any cause ([`reset_ran`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// The minutes between resets: `LARP_FRAME_RESET_MINUTES`, 1 to 600; `None` (off) otherwise.
fn minutes(value: Option<&str>) -> Option<u32> {
    value?.trim().parse::<u32>().ok().filter(|m| (1..=600).contains(m))
}

fn interval() -> Option<Duration> {
    static ON: std::sync::OnceLock<Option<Duration>> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let m = minutes(std::env::var("LARP_FRAME_RESET_MINUTES").ok().as_deref())?;
        tracing::info!(minutes = m, "periodic frame reset (LARP_FRAME_RESET_MINUTES): the title's frame reset every {m} min");
        Some(Duration::from_secs(u64::from(m) * 60))
    })
}

/// The last frame reset, or the first frame.
static LAST: Mutex<Option<Instant>> = Mutex::new(None);
/// Asked and not yet run.
static PENDING: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicU32 = AtomicU32::new(0);

/// The render thread begins a frame: whether the request byte is to be raised for this switch
/// (from when the interval has passed until the reset runs).
pub(crate) fn due() -> bool {
    let Some(every) = interval() else {
        return false;
    };
    if PENDING.load(Relaxed) {
        return true;
    }
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let since = last.get_or_insert_with(Instant::now);
    if since.elapsed() < every {
        return false;
    }
    PENDING.store(true, Relaxed);
    let n = ASKED.fetch_add(1, Relaxed) + 1;
    tracing::info!(n, "periodic frame reset (LARP_FRAME_RESET_MINUTES): asked");
    true
}

/// The title's frame reset runs (any cause): the timer starts again.
pub(crate) fn reset_ran() {
    if interval().is_none() {
        return;
    }
    *LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
    if PENDING.swap(false, Relaxed) {
        tracing::info!("periodic frame reset (LARP_FRAME_RESET_MINUTES): ran");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_from_one_to_six_hundred() {
        assert_eq!(minutes(None), None);
        assert_eq!(minutes(Some("0")), None);
        assert_eq!(minutes(Some(" 10 ")), Some(10));
        assert_eq!(minutes(Some("600")), Some(600));
        assert_eq!(minutes(Some("601")), None);
        assert_eq!(minutes(Some("x")), None);
    }
}

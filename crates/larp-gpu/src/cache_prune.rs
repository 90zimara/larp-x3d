//! The start of a run cleans the cache folder of what no run will use again
//! (`larp_pipeline::prune`: the rule, the switches), on a thread of its own in
//! Windows' background mode (lowest CPU and disk priority), some minutes into
//! the run, never in the game's way.
//!
//! The shader cache and the pipeline blobs say which sets this run uses
//! ([`current`]) when they open them; the pipeline blobs say which entries a
//! run read whose time is over a week old ([`touch_later`]), and this thread
//! touches them (their time is the last read then, give or take a week), so
//! the pipelines of older translations can be told from those still read.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime};

use larp_pipeline::prune::{self, Mode, Used};

/// The sets this run uses, with their use before it.
static CURRENT: Mutex<Vec<(PathBuf, Option<Used>)>> = Mutex::new(Vec::new());
/// Entries read whose time is to be set to now.
static TOUCH: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// [`start`] was called: a run (not `larp precompile`), whose thread takes [`TOUCH`].
static STARTED: AtomicBool = AtomicBool::new(false);

/// The shader set or the pipeline folder `dir` is this run's (opened and
/// marked: `before`, its use before).
pub(crate) fn current(dir: PathBuf, before: Option<Used>) {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).push((dir, before));
}

/// Whether an entry with this time is touched when read.
pub(crate) fn stale(time: SystemTime) -> bool {
    SystemTime::now().duration_since(time).is_ok_and(|d| d > Duration::from_secs(prune::TOUCH_DAYS * 24 * 3600))
}

/// Has the pruning thread set the time of the entry `path` to now (a run read it).
pub(crate) fn touch_later(path: PathBuf) {
    if !STARTED.load(Relaxed) {
        return;
    }
    TOUCH.lock().unwrap_or_else(|e| e.into_inner()).push(path);
}

fn touch_now() -> usize {
    let paths = std::mem::take(&mut *TOUCH.lock().unwrap_or_else(|e| e.into_inner()));
    let now = SystemTime::now();
    paths.iter().filter(|p| prune::set_time(p, now).is_ok()).count()
}

/// Starts the cleaning of the cache folder `root` (`LARP_CACHE_DIR`) for
/// this run: once both sets are open (or 5 minutes in), and at least
/// 2 minutes into the run, then the touches every minute. `LARP_CACHE_PRUNE=0`:
/// nothing is deleted (the touches go on: they keep the next cleaning right).
pub fn start(root: PathBuf) {
    if STARTED.swap(true, Relaxed) {
        return;
    }
    let mode = Mode::from_env();
    let max_bytes = prune::max_bytes_from_env();
    let spawned = std::thread::Builder::new().name("larp-cache-prune".into()).spawn(move || {
        // SAFETY: plain calls on our own thread.
        unsafe {
            use windows::Win32::System::Threading::*;
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
        let began = Instant::now();
        loop {
            let open = CURRENT.lock().unwrap_or_else(|e| e.into_inner()).len() >= 2;
            let since = began.elapsed();
            if (open || since >= Duration::from_secs(300)) && since >= Duration::from_secs(120) {
                break;
            }
            std::thread::sleep(Duration::from_secs(5));
        }
        let touched = touch_now();
        if mode != Mode::Off {
            let current = CURRENT.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let options = prune::Options { dry: mode == Mode::Dry, max_bytes, current, now: SystemTime::now() };
            let report = prune::prune(&root, &options);
            tracing::info!(touched, "{}", report.line());
        } else {
            tracing::info!("cache: LARP_CACHE_PRUNE=0, nothing deleted");
        }
        loop {
            std::thread::sleep(Duration::from_secs(60));
            touch_now();
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "cache: no thread to clean it");
    }
}

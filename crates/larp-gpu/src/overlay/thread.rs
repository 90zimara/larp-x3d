//! `LARP_OVERLAY_THREAD=1` (test switch, off by default): the small panels
//! (the performance panel in its corner, the pipelines' progress and the
//! notices at the top) are rasterized on a thread of the overlay's own, and
//! the present draws the last finished picture of the panel shown now, not
//! one it rasterizes itself (after ninjsi's larpcity #2505; GPL-3.0-or-later).
//! The menu in the middle is still drawn on the present, at once.
//!
//! A finished picture is drawn only if it is of the panel the place shows
//! now (its number: one more at every show, over all places) and of the
//! output now; any other is dropped and the current one asked for. A panel
//! shown or changed is so drawn one present or so later than on the present.
//! If the thread cannot be started the present draws as before.

use std::sync::{Condvar, Mutex};

use super::{Content, Picture, Place, SLOTS};

/// An output as `draw_on` keeps it: width, height, squeeze, style.
type Output = (u32, u32, (u32, u32), u32);

/// Whether the switch is on (read once; one INFO line then).
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_OVERLAY_THREAD").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("LARP_OVERLAY_THREAD=1: the performance panel and the top panels are drawn on the overlay's own thread");
        }
        on
    })
}

/// A picture finished on the thread: for `output`, of panel `number`.
struct Ready {
    output: Output,
    number: u64,
    picture: Picture,
    inset: u32,
}

static READY: [Mutex<Option<Ready>>; 3] = [const { Mutex::new(None) }; 3];
/// The panel and output last asked of the thread, per place.
static ASKED: [Mutex<Option<(u64, Output)>>; 3] = [const { Mutex::new(None) }; 3];

type Job = Box<dyn FnOnce() + Send>;

/// One job waiting per place at most: a later one takes its place.
static JOBS: Mutex<[Option<Job>; 3]> = Mutex::new([None, None, None]);
static WAKE: Condvar = Condvar::new();

/// Whether the thread runs, started at the first ask.
fn running() -> bool {
    static UP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UP.get_or_init(|| {
        let spawned = std::thread::Builder::new().name("larp overlay".into()).spawn(|| {
            loop {
                let job = {
                    let mut jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if let Some(job) = jobs.iter_mut().find_map(Option::take) {
                            break job;
                        }
                        jobs = WAKE.wait(jobs).unwrap_or_else(|e| e.into_inner());
                    }
                };
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                    tracing::warn!("overlay: a panel's drawing panicked on the overlay's thread");
                }
            }
        });
        match spawned {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!(error = %e, "overlay: its thread could not be started; panels are drawn on the present");
                false
            }
        }
    })
}

/// What the present takes of a finished picture `ready`, with the place
/// showing panel `now` on `output` and having drawn panel `drawn`.
fn takes(ready: (u64, Output), now: Option<u64>, output: Output, drawn: u64) -> bool {
    let (number, made_for) = ready;
    made_for == output && now == Some(number) && number != drawn
}

/// Whether a picture is to be asked of the thread: the place shows panel
/// `now`, `drawn` is drawn, and `asked` was asked last.
fn asks(now: Option<u64>, output: Output, drawn: u64, asked: Option<(u64, Output)>) -> bool {
    now.is_some_and(|n| n != drawn && asked != Some((n, output)))
}

/// The picture for `place` to draw now in place of panel `drawn`, as
/// `draw_on::picture` gives it, if the thread has finished one of the panel
/// shown; else none, and the panel shown is asked for if it was not yet.
/// `draw` draws a content (on the thread).
pub(super) fn made(
    place: Place,
    drawn: u64,
    output: Output,
    draw: impl Fn(&Content) -> Option<(Picture, u32)> + Send + 'static,
) -> Option<(u64, Picture, u32)> {
    let i = place as usize;
    let now = SLOTS[i].panel.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|p| p.0);
    let ready = READY[i].lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(r) = ready
        && takes((r.number, r.output), now, output, drawn)
    {
        return Some((r.number, r.picture, r.inset));
    }
    let mut asked = ASKED[i].lock().unwrap_or_else(|e| e.into_inner());
    if !asks(now, output, drawn, *asked) {
        return None;
    }
    if !running() {
        return super::draw_on::picture(place, drawn, draw);
    }
    *asked = now.map(|n| (n, output));
    drop(asked);
    // Nothing to draw (gone, or does not fit): asked again at its next change.
    let job: Job = Box::new(move || {
        if let Some((number, picture, inset)) = super::draw_on::picture(place, 0, draw) {
            *READY[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(Ready { output, number, picture, inset });
        }
    });
    JOBS.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(job);
    WAKE.notify_one();
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT: Output = (2560, 1440, (4096, 4096), 0);
    const OTHER: Output = (1920, 1080, (4096, 4096), 0);

    /// A finished picture is drawn only for the panel shown now and the
    /// output now, and not again once drawn.
    #[test]
    fn only_the_current_panel_is_taken() {
        assert!(takes((7, OUT), Some(7), OUT, 3));
        assert!(!takes((7, OUT), Some(8), OUT, 3), "an older panel");
        assert!(!takes((7, OUT), None, OUT, 3), "the place is empty");
        assert!(!takes((7, OTHER), Some(7), OUT, 3), "another output");
        assert!(!takes((7, OUT), Some(7), OUT, 7), "drawn already");
    }

    /// The panel shown is asked for once per output, not at every present.
    #[test]
    fn each_panel_is_asked_for_once() {
        assert!(asks(Some(7), OUT, 3, None));
        assert!(!asks(Some(7), OUT, 3, Some((7, OUT))));
        assert!(asks(Some(8), OUT, 3, Some((7, OUT))));
        assert!(asks(Some(7), OTHER, 3, Some((7, OUT))));
        assert!(!asks(Some(7), OUT, 7, None), "drawn already");
        assert!(!asks(None, OUT, 3, None));
    }
}

//! `LARP_MOUSE_DIAG=1` (off by default): how the mouse's counts reach the title's look
//! (`crate::mouselook`), measured without a mouse, plus the real mouse's way when one moves. A line
//! every 5 s while the look runs ("mouse diag").
//!
//! A probe thread stands in for a 1000 Hz mouse moving at a constant speed: every millisecond it adds
//! one "count" to a real-time tally ([`IDEAL`], what a reader taking packets the moment they come
//! would have) and posts one message ([`PROBE`]) to the title's window and one to the raw input
//! thread's (`gameinput::rawthread`, `LARP_MOUSE_THREAD`), whose handlers add it to their own tally
//! ([`WINDOW`], [`THREAD`]) when they get to it. Each fresh run of the look (not a second camera in
//! the same engine tick) takes the three tallies, as it takes the mouse's counts. A reader that
//! delivers each frame its own motion gives every look as many counts as the real-time tally; one
//! whose packets wait for a message loop running at another moment than the look gives some looks
//! none and the next two frames' worth: the camera turns in pieces at a steady hand. The report says
//! how much of the motion landed in another look than its own ("wrong look", 0 % is perfect), how
//! many looks got none, and how long the messages waited.
//!
//! With a real mouse it also counts where its counts went (the look, or the right stick and why:
//! F10, the look not running, a menu or the weapon wheel), and the window's `WM_INPUT` packets.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// The probe's message (the title's window and the raw input thread's): `lparam` the µs it was posted.
pub const PROBE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 0x2c3;
/// Probes posted and not yet handled, past which the probe waits (a window not pumping).
const OUTSTANDING_MAX: u64 = 200;
/// The report's period (µs).
const REPORT_US: u64 = 5_000_000;

/// `LARP_MOUSE_DIAG` is on (`1`, `on`, `true`, `yes`).
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on_of(std::env::var("LARP_MOUSE_DIAG").ok().as_deref()))
}

fn on_of(given: Option<&str>) -> bool {
    given.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

fn now_us() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64 + 1
}

fn thread_id() -> u32 {
    // SAFETY: a plain query.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

/// The title's window the probe posts to (the first one in front that sent a message).
static TITLE_HWND: AtomicUsize = AtomicUsize::new(0);
/// The probe's real-time tally, and the window's and the raw input thread's.
static IDEAL: AtomicU32 = AtomicU32::new(0);
static WINDOW: AtomicU32 = AtomicU32::new(0);
static THREAD: AtomicU32 = AtomicU32::new(0);
static POSTED_WINDOW: AtomicU64 = AtomicU64::new(0);
static HANDLED_WINDOW: AtomicU64 = AtomicU64::new(0);
static POSTED_THREAD: AtomicU64 = AtomicU64::new(0);
static HANDLED_THREAD: AtomicU64 = AtomicU64::new(0);
/// The look ran (µs), for the probe's start.
static LOOK_AT: AtomicU64 = AtomicU64::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);

/// Where a real mouse packet's counts went ([`fed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fed {
    Look,
    F10,
    Stale,
    Menu,
    Wheel,
}

/// One fresh run of the look: the probe tallies taken (real time, window, thread), the µs since the
/// last one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Take {
    ideal: u32,
    window: u32,
    thread: u32,
}

#[derive(Default)]
struct Report {
    takes: Vec<Take>,
    latched: u32,
    intervals: Vec<u32>,
    window_delay: Vec<u32>,
    thread_delay: Vec<u32>,
    look_tid: u32,
    pump_tid: u32,
    zoom: Option<(f32, f32, f32, f32)>,
    fed: [u64; 5],
    menu_reasons: Vec<(&'static str, u32)>,
    /// Real counts per fresh look (|dx| + |dy|), and how many looks between two with counts had none.
    real: Vec<u32>,
    real_gaps: u32,
    real_dropped: u64,
    packets: u32,
    burst_packets: u32,
    last_packet_us: u64,
}

static REPORT: Mutex<Option<Report>> = Mutex::new(None);

fn with_report(f: impl FnOnce(&mut Report)) {
    let mut guard = REPORT.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Report::default));
}

/// A message to the title's window (`gameinput::mnk::window_message`, before anything else): true
/// for the probe's, which the window does not see.
pub fn window_message(hwnd: *mut std::ffi::c_void, message: u32, lparam: isize) -> bool {
    if !on() {
        return false;
    }
    if TITLE_HWND.load(Ordering::Relaxed) == 0 && !hwnd.is_null() {
        // SAFETY: a plain query.
        if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } == hwnd {
            TITLE_HWND.store(hwnd as usize, Ordering::Relaxed);
            start();
        }
    }
    match message {
        PROBE => {
            WINDOW.fetch_add(1, Ordering::Relaxed);
            HANDLED_WINDOW.fetch_add(1, Ordering::Relaxed);
            let delay = now_us().saturating_sub(lparam as u64);
            let tid = thread_id();
            with_report(|r| {
                r.window_delay.push(delay.min(u64::from(u32::MAX)) as u32);
                r.pump_tid = tid;
            });
            true
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_INPUT => {
            packet();
            false
        }
        _ => false,
    }
}

/// A message to the raw input thread's window: true for the probe's.
pub fn thread_message(message: u32, lparam: isize) -> bool {
    if !on() {
        return false;
    }
    match message {
        PROBE => {
            THREAD.fetch_add(1, Ordering::Relaxed);
            HANDLED_THREAD.fetch_add(1, Ordering::Relaxed);
            let delay = now_us().saturating_sub(lparam as u64);
            with_report(|r| r.thread_delay.push(delay.min(u64::from(u32::MAX)) as u32));
            true
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_INPUT => {
            packet();
            false
        }
        _ => false,
    }
}

/// A real mouse packet came (the window's or the thread's `WM_INPUT`): a packet within 0.25 ms of
/// the last counts as one of a burst (packets that waited for the message loop).
fn packet() {
    let now = now_us();
    with_report(|r| {
        r.packets += 1;
        if r.last_packet_us != 0 && now.saturating_sub(r.last_packet_us) < 250 {
            r.burst_packets += 1;
        }
        r.last_packet_us = now;
    });
}

/// A real packet's counts went to `to` (`mouselook::feed`).
pub fn fed(to: Fed, dx: i32, dy: i32) {
    if !on() {
        return;
    }
    let n = u64::from(dx.unsigned_abs()) + u64::from(dy.unsigned_abs());
    with_report(|r| r.fed[to as usize] += n);
}

/// A run of the look (`mouselook`'s return hook) on `block`: `fresh` unless it is a second camera in
/// the engine tick of the last; the look block's zoom scales (`+0x20`, `+0x30`).
pub fn on_look(fresh: bool, zoom20: f32, zoom30: f32) {
    if !on() {
        return;
    }
    let now = now_us();
    let last = LOOK_AT.swap(now, Ordering::Relaxed);
    let tid = thread_id();
    let take = fresh.then(|| Take {
        ideal: IDEAL.swap(0, Ordering::Relaxed),
        window: WINDOW.swap(0, Ordering::Relaxed),
        thread: THREAD.swap(0, Ordering::Relaxed),
    });
    with_report(|r| {
        r.look_tid = tid;
        match take {
            Some(t) => {
                r.takes.push(t);
                if last != 0 {
                    r.intervals.push(now.saturating_sub(last).min(u64::from(u32::MAX)) as u32);
                }
            }
            None => r.latched += 1,
        }
        if zoom20.is_finite() && zoom30.is_finite() {
            r.zoom = Some(match r.zoom {
                None => (zoom20, zoom20, zoom30, zoom30),
                Some((a, b, c, d)) => (a.min(zoom20), b.max(zoom20), c.min(zoom30), d.max(zoom30)),
            });
        }
    });
}

/// The real counts a fresh look took (`dropped`: gathered but dropped there).
pub fn taken(dx: i32, dy: i32, dropped: bool) {
    if !on() {
        return;
    }
    let n = dx.unsigned_abs().saturating_add(dy.unsigned_abs());
    with_report(|r| {
        if dropped {
            r.real_dropped += u64::from(n);
        } else {
            r.real.push(n);
        }
    });
}

/// The menu the look's poll read where the look runs (`menu_or_paused`), counted.
fn menu_reason(reason: &'static str) {
    with_report(|r| match r.menu_reasons.iter_mut().find(|(n, _)| *n == reason) {
        Some((_, c)) => *c += 1,
        None => r.menu_reasons.push((reason, 1)),
    });
}

/// Starts the probe thread, once.
fn start() {
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let spawned = std::thread::Builder::new().name("larp mouse diag".into()).spawn(probe);
    match spawned {
        Ok(_) => tracing::info!("mouse diag: on (LARP_MOUSE_DIAG): a 1000 Hz probe through the title's window and the raw input thread, a line every 5 s while the look runs"),
        Err(e) => tracing::warn!("mouse diag: its thread did not start: {e}"),
    }
}

fn probe() {
    use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
    let mut next_report = now_us() + REPORT_US;
    let mut tick: u64 = 0;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(1));
        tick += 1;
        let now = now_us();
        // Only while the look runs (in the world): before, the window may not pump.
        let look = LOOK_AT.load(Ordering::Relaxed);
        if look != 0 && now.saturating_sub(look) < 100_000 {
            let window = TITLE_HWND.load(Ordering::Relaxed);
            let thread = crate::modules::gameinput::rawthread::sink_window();
            let window_ok = window != 0
                && POSTED_WINDOW.load(Ordering::Relaxed).saturating_sub(HANDLED_WINDOW.load(Ordering::Relaxed)) < OUTSTANDING_MAX;
            let thread_ok = thread == 0
                || POSTED_THREAD.load(Ordering::Relaxed).saturating_sub(HANDLED_THREAD.load(Ordering::Relaxed)) < OUTSTANDING_MAX;
            if window_ok && thread_ok {
                IDEAL.fetch_add(1, Ordering::Relaxed);
                // SAFETY: messages to windows of this process; a closed one refuses them.
                unsafe {
                    if PostMessageW(window as _, PROBE, 0, now as isize) != 0 {
                        POSTED_WINDOW.fetch_add(1, Ordering::Relaxed);
                    }
                    if thread != 0 && PostMessageW(thread as _, PROBE, 0, now as isize) != 0 {
                        POSTED_THREAD.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            // The menus as the look's feed reads them, where the look runs: a menu read here takes the
            // mouse from the look (to the stick).
            if tick.is_multiple_of(8) && crate::mouselook::menu_now() {
                menu_reason(crate::mouselook::menu_or_paused().unwrap_or("menu (read by the poll)"));
            }
        }
        if now >= next_report {
            next_report = now + REPORT_US;
            let report = REPORT.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(r) = report
                && !r.takes.is_empty()
            {
                tracing::info!("{}", line(r, crate::modules::gameinput::rawthread::sink_window() != 0));
            }
        }
    }
}

/// Median and worst of `v` (µs) as "median/worst ms", "-" for none.
fn ms(v: &mut [u32]) -> String {
    if v.is_empty() {
        return "-".into();
    }
    v.sort_unstable();
    format!("{:.1}/{:.1}", f64::from(v[v.len() / 2]) / 1e3, f64::from(v[v.len() - 1]) / 1e3)
}

/// How a reader's tally (`got`) fits the real-time one over the fresh looks: the share of the motion
/// that landed in another look than its own (half the summed differences over the sum), looks with
/// none while the real-time tally had some, and looks with more than 1.5 times it.
#[derive(Debug, PartialEq)]
struct Fit {
    wrong_pct: f64,
    none: usize,
    over: usize,
}

fn fit(takes: &[Take], got: impl Fn(&Take) -> u32) -> Fit {
    let ideal: u64 = takes.iter().map(|t| u64::from(t.ideal)).sum();
    let diff: u64 = takes.iter().map(|t| u64::from(got(t).abs_diff(t.ideal))).sum();
    Fit {
        wrong_pct: if ideal == 0 { 0.0 } else { 50.0 * diff as f64 / ideal as f64 },
        none: takes.iter().filter(|t| t.ideal > 0 && got(t) == 0).count(),
        over: takes.iter().filter(|t| f64::from(got(t)) > 1.5 * f64::from(t.ideal)).count(),
    }
}

fn line(mut r: Report, thread: bool) -> String {
    let n = r.takes.len();
    let mut ideal: Vec<u32> = r.takes.iter().map(|t| t.ideal).collect();
    ideal.sort_unstable();
    let window = fit(&r.takes, |t| t.window);
    let mut text = format!(
        "mouse diag (5 s): {n} fresh looks (+{} second cameras), look every {} ms, look thread {} {} the window's pump thread {}; \
         1 kHz probe per look median {}; title window: {:.0} % of the motion in another look, {} looks with none, {} with over 1.5x, waited {} ms",
        r.latched,
        ms(&mut r.intervals),
        r.look_tid,
        if r.look_tid == r.pump_tid { "=" } else { "!=" },
        r.pump_tid,
        ideal[n / 2],
        window.wrong_pct,
        window.none,
        window.over,
        ms(&mut r.window_delay),
    );
    if thread {
        let t = fit(&r.takes, |t| t.thread);
        text += &format!(
            "; raw input thread: {:.0} % in another look, {} with none, {} with over 1.5x, waited {} ms",
            t.wrong_pct,
            t.none,
            t.over,
            ms(&mut r.thread_delay)
        );
    }
    if let Some((a, b, c, d)) = r.zoom {
        text += &format!("; zoom +0x20 {a:.3}..{b:.3}, +0x30 {c:.3}..{d:.3}");
    }
    if !r.menu_reasons.is_empty() {
        let reasons: Vec<String> = r.menu_reasons.iter().map(|(n, c)| format!("{n} {c}")).collect();
        text += &format!("; a menu read while the look ran (8 ms reads): {}", reasons.join(", "));
    }
    let [look, f10, stale, menu, wheel] = r.fed;
    if look + f10 + stale + menu + wheel > 0 || r.packets > 0 {
        let moving = r.real.iter().filter(|&&c| c > 0).count();
        // Looks with none between two with counts: the hand moving, the look given nothing.
        let first = r.real.iter().position(|&c| c > 0);
        let last = r.real.iter().rposition(|&c| c > 0);
        r.real_gaps = match (first, last) {
            (Some(a), Some(b)) => r.real[a..=b].iter().filter(|&&c| c == 0).count() as u32,
            _ => 0,
        };
        text += &format!(
            "; real mouse: {} packets ({} within 0.25 ms of the last), counts to the look {look}, to the stick: F10 {f10}, look not running {stale}, menu {menu}, wheel {wheel}; \
             looks with counts {moving}, with none between them {}, dropped at the look {}",
            r.packets, r.burst_packets, r.real_gaps, r.real_dropped
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_asked_for() {
        assert!(!on_of(None));
        assert!(!on_of(Some("0")));
        assert!(on_of(Some("1")));
        assert!(on_of(Some(" Yes ")));
    }

    #[test]
    fn a_reader_in_step_with_the_look_lands_nothing_elsewhere() {
        let t = |ideal, window| Take { ideal, window, thread: ideal };
        let steady = [t(33, 33), t(34, 34), t(33, 33)];
        assert_eq!(fit(&steady, |t| t.window), Fit { wrong_pct: 0.0, none: 0, over: 0 });
        // Bursts out of step: none, then two looks' worth.
        let bursts = [t(33, 0), t(33, 66), t(33, 0), t(33, 66)];
        assert_eq!(fit(&bursts, |t| t.window), Fit { wrong_pct: 50.0, none: 2, over: 2 });
        // The raw input thread's tally of the same looks is in step.
        assert_eq!(fit(&bursts, |t| t.thread).wrong_pct, 0.0);
    }
}

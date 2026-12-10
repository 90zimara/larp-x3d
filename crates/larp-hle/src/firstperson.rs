//! The title's first-person view, which no control of its reaches
//! (`larp_game::hooks::FirstPerson`): the settings' `first_person`, its
//! row of the menu, F7, or with `pad_first_person_hold` the pad's View button
//! held half a second (`modules::gameinput::viewhold`; the game gets no press
//! of that hold, and the guard below works as after F7).
//!
//! The title's own test for that view is true when its view mode is 2; its
//! camera selector then picks the first-person camera. While the option is
//! on, the mode is kept at 2 from the selector's entry ([`selecting`]),
//! which runs on the title's camera thread; switched off, the value found
//! there is put back. A short black cut, as when the title changes view.
//! The hook: `apps/larp` `hooks.rs` `first_person`.
//!
//! The game's own View button (its camera switch; `apps/larp`
//! `graphics_menu.rs` puts first person in its cycle) is kept from undoing
//! the switch-off: while larp holds first person the button does not run the
//! game's first-person toggle, its first press within [`GUARD_WINDOW`] after
//! the switch-off does not cycle into first person, and should the game's
//! view still turn first person within [`GUARD_GRACE`] of that press, the
//! view given back is written again, once ([`Guard`]; a player report on
//! 1.3 RC4: F7 on, F7 off, then the View button forced first person).
//! `LARP_FIRST_PERSON_LOG=1` logs every change of the view mode and the
//! fields around it, from the camera selector and the game's view mode
//! update ([`look`]), and the switch's and the View button's events.
//!
//! The first-person field of view (`first_person_fov`; larpcity/larp #1871
//! by reqlay, GPL-3.0-or-later): a hook on the first-person camera's
//! finalize routine ([`install_fov`]) writes the vertical field of view at
//! `cam + vfov_at` after the title has, from a horizontal one at 16:9
//! (Hor+), keeping the share aiming and sprinting take of it. Ported
//! without the PR's separate vehicle field of view: one value on foot and
//! at the wheel.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use larp_loader::callhook::{self, Regs};

const FIRST_PERSON: u32 = 2;

static ON: AtomicBool = AtomicBool::new(false);
/// The mode is ours, and what the title's was.
static HELD: AtomicBool = AtomicBool::new(false);
static SAVED: AtomicU32 = AtomicU32::new(0);
/// The option was switched off and the camera selector has not looked since: at its next look the
/// view is given back once, even when larp never held it (the title can come up in first person on
/// its own, e.g. from a session that saved in it, and then there is no mode of the title's to give
/// back; a player reported being stuck in first person).
static OFF_PENDING: AtomicBool = AtomicBool::new(false);
/// The view given back when larp holds no mode of the title's: its third person. Mode 0: the
/// title's view mode update cycles the third-person distances only at 0 (`cmp dword [rsi+98h],0`
/// before its cycle, title+0x42243cd, compared byte for byte by `graphics_menu.rs`), and the View
/// button leaves first person to 0 (ReVIctory). Up to 1.3 RC4 this was 1, a value of the first
/// test's, under which the View button cycled nothing.
const THIRD_PERSON: u32 = 0;

/// How long after first person is switched off the game's View button's first press is watched.
pub const GUARD_WINDOW: Duration = Duration::from_secs(10);
/// How long after that press the game's view turning first person counts as the press's.
pub const GUARD_GRACE: Duration = Duration::from_millis(2000);

/// The View button after first person was switched off: the first press within [`GUARD_WINDOW`] is
/// not to land the game in first person. Pure; the times are the caller's.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Guard {
    /// When first person was switched off, and the view mode then given back.
    off: Option<(Instant, u32)>,
    /// The View button's first press since.
    press: Option<Instant>,
}

impl Guard {
    pub const fn new() -> Self {
        Self { off: None, press: None }
    }

    /// First person was switched off at `at` and `mode` given back.
    pub fn switched_off(&mut self, at: Instant, mode: u32) {
        *self = Self { off: Some((at, mode)), press: None };
    }

    /// The game's View button is down at `at` (each frame it is). True for its first press in the
    /// window, which is the one watched.
    pub fn view_pressed(&mut self, at: Instant) -> bool {
        match self.off {
            Some((off, _)) if self.press.is_none() && at.saturating_duration_since(off) < GUARD_WINDOW => {
                self.press = Some(at);
                true
            }
            _ => false,
        }
    }

    /// Whether a View press at `at` is the watched one: the game's cycle is not to go to first
    /// person.
    pub fn holds_off_first_person(&self, at: Instant) -> bool {
        self.off.is_some() && self.press.is_some_and(|p| at.saturating_duration_since(p) < GUARD_GRACE)
    }

    /// The game's view mode is `now` at `at`, larp holding none: the mode to write back when it is
    /// first person from the watched press. Ends the guard then, or once its time is up.
    pub fn stale(&mut self, at: Instant, now: u32) -> Option<u32> {
        let (off, mode) = self.off?;
        let over = match self.press {
            Some(p) => at.saturating_duration_since(p) >= GUARD_GRACE,
            None => at.saturating_duration_since(off) >= GUARD_WINDOW,
        };
        if over {
            *self = Self::new();
            return None;
        }
        if self.press.is_some() && now == FIRST_PERSON {
            *self = Self::new();
            return Some(mode);
        }
        None
    }
}

static GUARD: Mutex<Guard> = Mutex::new(Guard::new());

fn guard() -> std::sync::MutexGuard<'static, Guard> {
    GUARD.lock().unwrap_or_else(|e| e.into_inner())
}

/// The option's value (`crate::settings`).
pub fn set(on: bool) {
    let was = ON.swap(on, Ordering::AcqRel);
    if was && !on {
        OFF_PENDING.store(true, Ordering::Release);
    }
    if was != on {
        tracing::info!("first person: switched {} (F7, View held, F10 or settings)", if on { "on" } else { "off" });
    }
}

pub fn on() -> bool {
    ON.load(Ordering::Acquire)
}

/// Whether larp has first person: the option is on, or the camera selector has not given the
/// game's view back yet. The game's View button then does not run the game's own first-person
/// toggle (`graphics_menu.rs`): the selector would hold first person again at once, and the game's
/// toggle state would be left behind.
pub fn holding() -> bool {
    on() || HELD.load(Ordering::Acquire)
}

/// The game's View button is down this frame (its view mode update, `graphics_menu.rs`).
pub fn native_view_press() {
    if guard().view_pressed(Instant::now()) {
        tracing::info!("first person: the View button's first press since first person was switched off; first person is kept off for it");
    } else if log_on() {
        tracing::info!("first person log: the View button is down");
    }
}

/// Whether the game's View cycle is not to go to first person now: it is the View button's first
/// press after first person was switched off (`graphics_menu.rs`).
pub fn view_press_holds_off_first_person() -> bool {
    guard().holds_off_first_person(Instant::now())
}

/// `LARP_FIRST_PERSON_LOG=1`: [`look`] logs, and the events.
pub fn log_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_FIRST_PERSON_LOG").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("first person log (LARP_FIRST_PERSON_LOG=1): every change of the view mode and the fields around it");
        }
        on
    })
}

/// Bytes [`look`] keeps of the view mode's object: from `LOOK_BEFORE` before the mode on.
const LOOK_BEFORE: usize = 0x18;
const LOOK_LEN: usize = 0x70;
const LOOK_WORDS: usize = LOOK_LEN / 4;
/// A field (not the mode) that changed this often is not logged after.
const LOOK_MUTE_AFTER: u16 = 40;
/// Lines a second, at most.
const LOOK_LINES_PER_SEC: u32 = 60;

struct Looked {
    /// The object's address (the selector's and the update's should be the same).
    object: usize,
    /// Looks that found another object than the last look (logged the first few times).
    object_switches: u32,
    bytes: [u8; LOOK_LEN],
    from: &'static str,
    at: Instant,
    changes: [u16; LOOK_WORDS],
    second: Instant,
    lines: u32,
    dropped: u32,
}

static LOOKED: Mutex<Option<Looked>> = Mutex::new(None);

/// `LARP_FIRST_PERSON_LOG=1`: the view mode at `mode` (at `mode_at` in its object) and the bytes
/// around it, from `from` (`caller_rva` the title's return address, 0 none): a line for each change
/// since the last look from anywhere, with the whole range when the mode changed. Nothing when off.
///
/// # Safety
/// `mode` points `mode_at` bytes into the title's live view mode object, of which `LOOK_BEFORE`
/// bytes before the mode and `LOOK_LEN - LOOK_BEFORE` from it are readable (`mode_at >= 0x18`).
pub unsafe fn look(mode: *const u32, mode_at: usize, from: &'static str, caller_rva: usize) {
    if !log_on() || mode.is_null() || mode_at < LOOK_BEFORE {
        return;
    }
    let mut bytes = [0u8; LOOK_LEN];
    // SAFETY: the caller's promise.
    unsafe { std::ptr::copy_nonoverlapping(mode.cast::<u8>().sub(LOOK_BEFORE), bytes.as_mut_ptr(), LOOK_LEN) };
    let now = Instant::now();
    let object = mode as usize - mode_at;
    let mut last = LOOKED.lock().unwrap_or_else(|e| e.into_inner());
    let Some(l) = last.as_mut() else {
        tracing::info!("first person log: the view mode's object at {object:#x} ({from}): {}", hex_fields(&bytes, mode_at));
        *last = Some(Looked { object, object_switches: 0, bytes, from, at: now, changes: [0; LOOK_WORDS], second: now, lines: 1, dropped: 0 });
        return;
    };
    if l.object != object {
        l.object_switches = l.object_switches.saturating_add(1);
        if l.object_switches <= 8 {
            tracing::info!(
                "first person log: the view mode's object at {object:#x} ({from}), the last look's at {:#x} ({}): {}",
                l.object,
                l.from,
                hex_fields(&bytes, mode_at)
            );
        }
        l.object = object;
        l.bytes = bytes;
        l.from = from;
        l.at = now;
        return;
    }
    if l.bytes == bytes {
        l.from = from;
        l.at = now;
        return;
    }
    let word = |b: &[u8; LOOK_LEN], i: usize| u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
    let mode_word = LOOK_BEFORE / 4;
    let mut changed = String::new();
    for i in 0..LOOK_WORDS {
        let (was, is) = (word(&l.bytes, i), word(&bytes, i));
        if was == is {
            continue;
        }
        l.changes[i] = l.changes[i].saturating_add(1);
        if i != mode_word && l.changes[i] > LOOK_MUTE_AFTER {
            continue;
        }
        let muted = if i != mode_word && l.changes[i] == LOOK_MUTE_AFTER { " (changes often: not logged after)" } else { "" };
        changed.push_str(&format!(" +{:#x} {was:#x} -> {is:#x}{muted};", mode_at - LOOK_BEFORE + i * 4));
    }
    let mode_changed = word(&l.bytes, mode_word) != word(&bytes, mode_word);
    if now.duration_since(l.second) >= Duration::from_secs(1) {
        if l.dropped > 0 {
            tracing::info!("first person log: {} lines left out (over {LOOK_LINES_PER_SEC} a second)", l.dropped);
        }
        l.second = now;
        l.lines = 0;
        l.dropped = 0;
    }
    if !changed.is_empty() {
        if l.lines < LOOK_LINES_PER_SEC || mode_changed {
            l.lines += 1;
            let caller = if caller_rva != 0 { format!(" (called from title+{caller_rva:#x})") } else { String::new() };
            let gap = now.duration_since(l.at).as_secs_f64() * 1000.0;
            tracing::info!(
                "first person log: seen at {from}{caller}, {gap:.1} ms after the last look ({}), switch {}, larp holding {}:{changed}{}",
                l.from,
                if on() { "on" } else { "off" },
                HELD.load(Ordering::Relaxed),
                if mode_changed { format!(" the whole range: {}", hex_fields(&bytes, mode_at)) } else { String::new() }
            );
        } else {
            l.dropped += 1;
        }
    }
    l.bytes = bytes;
    l.from = from;
    l.at = now;
}

/// The range [`look`] keeps as `+offset=value` dwords.
fn hex_fields(bytes: &[u8; LOOK_LEN], mode_at: usize) -> String {
    bytes
        .chunks_exact(4)
        .enumerate()
        .map(|(i, c)| format!("+{:#x}={:#x}", mode_at - LOOK_BEFORE + i * 4, u32::from_le_bytes([c[0], c[1], c[2], c[3]])))
        .collect::<Vec<_>>()
        .join(" ")
}

const MIN_HFOV_DEG: f32 = 70.0;
const MAX_HFOV_DEG: f32 = 120.0;

/// The horizontal field of view asked for, 16:9 degrees (0: the title's).
static TARGET_HFOV_BITS: AtomicU32 = AtomicU32::new(0);
/// The unzoomed hip-fire vertical field of view last seen (0: none yet).
static HIPFIRE_VFOV_BITS: AtomicU32 = AtomicU32::new(0);
static FP_AFTER: AtomicUsize = AtomicUsize::new(0);
static FP_VFOV_AT: AtomicUsize = AtomicUsize::new(0);
static FP_FOV_MULT_AT: AtomicUsize = AtomicUsize::new(0);
static FP_ZOOM_X_AT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Finalize calls under way on this thread: `(real_ret, camera)`.
    static FP_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// The `first_person_fov` option (`crate::settings`): a horizontal field of
/// view in 16:9 degrees, 70 to 120; anything else the title's own.
pub fn set_fov(hfov_deg: Option<f32>) {
    let v = hfov_deg.filter(|v| (MIN_HFOV_DEG..=MAX_HFOV_DEG).contains(v)).unwrap_or(0.0);
    TARGET_HFOV_BITS.store(v.to_bits(), Ordering::Release);
}

/// The field of view asked for, `None` for the title's own.
pub fn fov() -> Option<f32> {
    let v = f32::from_bits(TARGET_HFOV_BITS.load(Ordering::Acquire));
    (MIN_HFOV_DEG..=MAX_HFOV_DEG).contains(&v).then_some(v)
}

/// A 16:9 horizontal field of view as the vertical one (degrees).
fn hfov_16_9_to_vfov(hfov_deg: f32) -> f32 {
    let tan_v = (hfov_deg * 0.5).to_radians().tan() * (9.0 / 16.0);
    (2.0 * tan_v.atan()).to_degrees()
}

/// A vertical field of view with `tan(vfov / 2)` times `scale`.
fn scale_vfov(vfov_deg: f32, scale: f32) -> f32 {
    let scaled = ((vfov_deg * 0.5).to_radians().tan() * scale).atan() * 2.0;
    scaled.to_degrees().clamp(1.0, 145.0)
}

/// The vertical field of view to write in place of the title's `orig_vfov`:
/// the target's, zoomed as the title zoomed its own against its hip-fire
/// `hipfire_vfov` (aiming down to 1/16, a sprint's widening up to +35%).
fn compute_fp_vfov(orig_vfov: f32, hipfire_vfov: f32, target_hfov: Option<f32>) -> f32 {
    let Some(hfov) = target_hfov else {
        return orig_vfov;
    };
    let hip = if hipfire_vfov > 10.0 { hipfire_vfov } else { orig_vfov };
    let orig_tan = (orig_vfov.clamp(1.0, 130.0) * 0.5).to_radians().tan();
    let hip_tan = (hip.clamp(20.0, 110.0) * 0.5).to_radians().tan();
    let tan_scale = (orig_tan / hip_tan.max(1e-4)).clamp(1.0 / 16.0, 1.35);
    scale_vfov(hfov_16_9_to_vfov(hfov), tan_scale)
}

fn ptr_ok(addr: u64) -> bool {
    (0x10000..0x0000_7FFF_FFFF_0000).contains(&addr)
}

unsafe extern "C" fn fp_finalize_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers and return slot.
    let regs = unsafe { &mut *regs };
    if fov().is_none() || !ptr_ok(regs.rcx) {
        return;
    }
    FP_CALLS.with(|c| c.borrow_mut().push((regs.ret, regs.rcx)));
    regs.ret = FP_AFTER.load(Ordering::Acquire) as u64;
}

unsafe extern "C" fn fp_finalize_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, cam)) = FP_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: the stub's return-address slot.
    unsafe { *slot = ret };
    let Some(target) = fov() else { return };
    let (vfov_at, mult_at, zoom_at) =
        (FP_VFOV_AT.load(Ordering::Acquire), FP_FOV_MULT_AT.load(Ordering::Acquire), FP_ZOOM_X_AT.load(Ordering::Acquire));
    // SAFETY: `cam` is the live first-person camera whose finalize just wrote `cam + vfov_at`.
    unsafe {
        let p = cam as *mut u8;
        let field = p.add(vfov_at).cast::<f32>();
        let orig = field.read_unaligned();
        if !orig.is_finite() || !(1.0..=130.0).contains(&orig) {
            return;
        }
        let mult = p.add(mult_at).cast::<f32>().read_unaligned();
        let zoom_x = p.add(zoom_at).cast::<f32>().read_unaligned();
        // Unzoomed hip fire: the base the title's own zoom is measured against.
        if mult.is_finite() && (mult - 1.0).abs() < 0.03 && (!zoom_x.is_finite() || zoom_x >= 0.96) && orig >= 35.0 {
            HIPFIRE_VFOV_BITS.store(orig.clamp(35.0, 95.0).to_bits(), Ordering::Relaxed);
        }
        let hip = f32::from_bits(HIPFIRE_VFOV_BITS.load(Ordering::Relaxed));
        field.write_unaligned(compute_fp_vfov(orig, hip, Some(target)));
    }
}

/// Hooks the first-person camera's finalize routine at `base + rva` (its
/// prologue `entry` checked) for [`set_fov`]; it does nothing while the
/// option is the title's own.
///
/// # Safety
/// `base` is the mapped title image the table is for, and no title thread runs yet.
pub unsafe fn install_fov(base: usize, rva: usize, entry: &[u8], vfov_at: usize, fov_mult_at: usize, zoom_x_at: usize) {
    let Ok(stub) = callhook::after_stub(fp_finalize_returned) else {
        tracing::warn!("first-person field of view: no return stub; the option does nothing");
        return;
    };
    FP_VFOV_AT.store(vfov_at, Ordering::Release);
    FP_FOV_MULT_AT.store(fov_mult_at, Ordering::Release);
    FP_ZOOM_X_AT.store(zoom_x_at, Ordering::Release);
    FP_AFTER.store(stub, Ordering::Release);
    // SAFETY: the caller's promise; `hook_entry` checks the prologue.
    match unsafe { callhook::hook_entry(base + rva, entry, fp_finalize_entered) } {
        Ok(()) => tracing::debug!("hook: the first-person camera's finalize at title+{rva:#x} (first_person_fov)"),
        Err(e) => tracing::warn!("hook: the first-person camera's finalize at title+{rva:#x} not placed: {e}; first_person_fov does nothing"),
    }
}

/// At the entry of the title's camera selector: the view mode at `mode`
/// is made first person while the option is on, and the title's own again
/// once it is off.
///
/// # Safety
/// `mode` is the title's view mode, readable and writable, on the thread
/// that selects the camera.
pub unsafe fn selecting(mode: *mut u32) {
    // SAFETY: the caller's view mode.
    let now = unsafe { mode.read_unaligned() };
    if on() && !settling() {
        if now != FIRST_PERSON {
            if !HELD.swap(true, Ordering::Relaxed) {
                SAVED.store(now, Ordering::Relaxed);
            }
            // SAFETY: as above.
            unsafe { mode.write_unaligned(FIRST_PERSON) };
        }
    } else if HELD.swap(false, Ordering::Relaxed) {
        OFF_PENDING.store(false, Ordering::Release);
        let back = SAVED.load(Ordering::Relaxed);
        // SAFETY: as above.
        unsafe { mode.write_unaligned(back) };
        // Not when only a vehicle's get-in or get-out took the view back for a while.
        if !on() {
            guard().switched_off(Instant::now(), back);
            tracing::info!("first person: switched off; the game's view mode {back} given back");
        }
    } else if !on() && OFF_PENDING.swap(false, Ordering::AcqRel) {
        let back = if now == FIRST_PERSON {
            // Switched off while the title's own mode was first person and larp held nothing: once,
            // at the switch, third person (the phone's own first-person camera in a car later is the
            // title's and is left alone: this runs only at the switch).
            tracing::info!("first person: switched off with the game's own view in first person; third person given back");
            // SAFETY: as above.
            unsafe { mode.write_unaligned(THIRD_PERSON) };
            THIRD_PERSON
        } else {
            now
        };
        guard().switched_off(Instant::now(), back);
    } else if !on() {
        let stale = guard().stale(Instant::now(), now);
        if let Some(back) = stale {
            // The View button's first press after the switch-off took the game to first person: a
            // copy of the view the game keeps besides this one, or its cycle from a stale state.
            tracing::info!(
                "first person: the View button's first press after first person was switched off went to first person; the game's view mode {back} given back again"
            );
            // SAFETY: as above.
            unsafe { mode.write_unaligned(back) };
        }
    }
}

/// How long the title's own view is kept after the player's vehicle state changed.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(2500);

/// Whether the player is getting in or out of a vehicle: either of its two states
/// (`crate::vehicle::seat`) changed less than [`SETTLE`] ago. The first-person camera, inside
/// the head, swings with the get-in and get-out animations, which the title films from outside;
/// meanwhile its own view is kept (Skodar's). Each change is logged.
fn settling() -> bool {
    static LAST: std::sync::Mutex<(Option<(bool, bool)>, Option<std::time::Instant>)> = std::sync::Mutex::new((None, None));
    let seat = crate::vehicle::seat();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.0.is_some_and(|was| was != seat) {
        tracing::info!("first person: vehicle state {:?} -> {seat:?}; the game's own view for {} ms", last.0.unwrap_or_default(), SETTLE.as_millis());
        last.1 = Some(std::time::Instant::now());
    }
    last.0 = Some(seat);
    last.1.is_some_and(|at| at.elapsed() < SETTLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_first_person_and_gives_the_titles_mode_back() {
        // SAFETY: a u32 of the test's own.
        let select = |mode: &mut u32| unsafe {
            selecting(mode);
            *mode
        };
        let mut mode = THIRD_PERSON;
        assert_eq!(select(&mut mode), THIRD_PERSON);
        set(true);
        assert!(holding());
        assert_eq!(select(&mut mode), FIRST_PERSON);
        // Held: a second look does not take 2 for the title's mode.
        assert_eq!(select(&mut mode), FIRST_PERSON);
        set(false);
        // Switched off, not given back yet: still larp's (the View button leaves the game's toggle alone).
        assert!(holding());
        assert_eq!(select(&mut mode), THIRD_PERSON);
        assert!(!holding());
        assert_eq!(select(&mut mode), THIRD_PERSON);

        // The player report (1.3 RC4): F7 on, F7 off, then the game's View button (its camera switch)
        // took the game to first person. Its first press does not cycle into first person, and should
        // the game's view still turn first person from it, the third person is written again, once.
        assert!(!view_press_holds_off_first_person());
        native_view_press();
        assert!(view_press_holds_off_first_person());
        native_view_press(); // still down the next frame: the same press
        mode = FIRST_PERSON; // the game's switch, from a copy of the view larp's hold left behind
        assert_eq!(select(&mut mode), THIRD_PERSON);
        assert_eq!(select(&mut mode), THIRD_PERSON);
        // Once only: the cycle's own first person, later, is the player's.
        native_view_press();
        assert!(!view_press_holds_off_first_person());
        mode = FIRST_PERSON;
        assert_eq!(select(&mut mode), FIRST_PERSON);

        // A start in the title's own first person (e.g. a session saved in it) with the option on:
        // switching it off gives third person back once, and later first person of the title's own
        // (the phone in a car) is left alone (owner 2026-12-09: a player stuck in first person).
        // In this test, not one of its own: the option and the held mode are the process's.
        let mut own = FIRST_PERSON;
        set(true);
        assert_eq!(select(&mut own), FIRST_PERSON);
        set(false);
        assert_eq!(select(&mut own), THIRD_PERSON);
        own = FIRST_PERSON; // the title's own, later, with no View press
        assert_eq!(select(&mut own), FIRST_PERSON);
    }

    #[test]
    fn the_guard_watches_the_first_view_press_after_the_switch_off_only() {
        let t = Instant::now();
        let s = Duration::from_secs;
        let ms = Duration::from_millis;
        let mut g = Guard::new();
        // Nothing switched off: nothing watched.
        assert!(!g.view_pressed(t));
        assert_eq!(g.stale(t, FIRST_PERSON), None);

        // A press, then first person within the grace: the view given back.
        g.switched_off(t, 0);
        assert_eq!(g.stale(t + ms(100), FIRST_PERSON), None, "no press yet: the game's own first person");
        assert!(g.view_pressed(t + s(3)));
        assert!(!g.view_pressed(t + s(3) + ms(16)), "held: the same press");
        assert!(g.holds_off_first_person(t + s(3) + ms(16)));
        assert_eq!(g.stale(t + s(3) + ms(50), 0), None);
        assert_eq!(g.stale(t + s(3) + ms(100), FIRST_PERSON), Some(0));
        assert_eq!(g, Guard::new(), "once");

        // The press passed without first person: over.
        g.switched_off(t, 0);
        assert!(g.view_pressed(t + s(1)));
        assert_eq!(g.stale(t + s(1) + GUARD_GRACE, FIRST_PERSON), None);
        assert!(!g.holds_off_first_person(t + s(1) + GUARD_GRACE));
        assert!(!g.view_pressed(t + s(4)));

        // No press within the window: over.
        g.switched_off(t, 0);
        assert!(!g.view_pressed(t + GUARD_WINDOW));
        assert_eq!(g.stale(t + GUARD_WINDOW, FIRST_PERSON), None);
        assert_eq!(g, Guard::new());
    }

    #[test]
    fn converts_16_9_horizontal_fov_and_keeps_aiming_and_sprint_zoom() {
        let v70 = hfov_16_9_to_vfov(70.0);
        assert!((v70 - 42.98).abs() < 0.05);
        assert!((hfov_16_9_to_vfov(90.0) - 58.7155).abs() < 0.05);
        assert!((hfov_16_9_to_vfov(120.0) - 88.497).abs() < 0.05);
        assert_eq!(compute_fp_vfov(v70, v70, None), v70);
        // No hip fire seen yet: the title's value is the base, not a narrower one.
        assert!((compute_fp_vfov(v70, 0.0, Some(95.0)) - hfov_16_9_to_vfov(95.0)).abs() < 0.05);
        // Hip fire maps 1:1 to the target.
        assert!((compute_fp_vfov(v70, v70, Some(110.0)) - hfov_16_9_to_vfov(110.0)).abs() < 0.05);
        // Aiming (half the tangent) and a sprint (+10%) keep their share.
        let ads = compute_fp_vfov(scale_vfov(v70, 0.5), v70, Some(110.0));
        assert!((ads - scale_vfov(hfov_16_9_to_vfov(110.0), 0.5)).abs() < 0.1);
        let sprint = compute_fp_vfov(scale_vfov(v70, 1.1), v70, Some(100.0));
        assert!((sprint - scale_vfov(hfov_16_9_to_vfov(100.0), 1.1)).abs() < 0.1);
    }

    #[test]
    fn the_option_takes_70_to_120_else_the_titles_own() {
        set_fov(Some(90.0));
        assert_eq!(fov(), Some(90.0));
        set_fov(Some(60.0));
        assert_eq!(fov(), None);
        set_fov(None);
        assert_eq!(fov(), None);
    }
}

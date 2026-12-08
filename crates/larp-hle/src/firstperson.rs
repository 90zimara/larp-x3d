//! The title's first-person view, which no control of its reaches
//! (`larp_game::hooks::FirstPerson`): the settings' `first_person`, its
//! row of the menu, or F7.
//!
//! The title's own test for that view is true when its view mode is 2; its
//! camera selector then picks the first-person camera. While the option is
//! on, the mode is kept at 2 from the selector's entry ([`selecting`]),
//! which runs on the title's camera thread; switched off, the value found
//! there is put back. A short black cut, as when the title changes view.
//! The hook: `apps/larp` `hooks.rs` `first_person`.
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

use larp_loader::callhook::{self, Regs};

const FIRST_PERSON: u32 = 2;

static ON: AtomicBool = AtomicBool::new(false);
/// The mode is ours, and what the title's was.
static HELD: AtomicBool = AtomicBool::new(false);
static SAVED: AtomicU32 = AtomicU32::new(0);

/// The option's value (`crate::settings`).
pub fn set(on: bool) {
    ON.store(on, Ordering::Release);
}

pub fn on() -> bool {
    ON.load(Ordering::Acquire)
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
    if on() {
        if now != FIRST_PERSON {
            if !HELD.swap(true, Ordering::Relaxed) {
                SAVED.store(now, Ordering::Relaxed);
            }
            // SAFETY: as above.
            unsafe { mode.write_unaligned(FIRST_PERSON) };
        }
    } else if HELD.swap(false, Ordering::Relaxed) {
        // SAFETY: as above.
        unsafe { mode.write_unaligned(SAVED.load(Ordering::Relaxed)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_first_person_and_gives_the_titles_mode_back() {
        let mut mode = 1u32;
        // SAFETY: a u32 of the test's own.
        let mut select = || unsafe {
            selecting(&mut mode);
            mode
        };
        assert_eq!(select(), 1);
        set(true);
        assert_eq!(select(), FIRST_PERSON);
        // Held: a second look does not take 2 for the title's mode.
        assert_eq!(select(), FIRST_PERSON);
        set(false);
        assert_eq!(select(), 1);
        assert_eq!(select(), 1);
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

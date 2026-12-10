//! The World page's field of view option (`larp_hle::world::fov`; Skodar's, from his
//! larp-dilih 1.2.2).
//!
//! The title sets every perspective viewport through one function (game_scarlett_master.exe
//! 1.0.2.1, image offset +0x51d15d0): `(viewport, fov_y_degrees, aspect, near, far, flag)`. It
//! stores the four values at +0x6d0 in the viewport (near, far, fov, aspect: the record frame
//! generation reads) and builds the projection from them, so a field of view changed on the
//! way in is the one the whole frame uses (drawing, culling, frame generation's camera).
//!
//! Only the game camera's calls are changed: the call sites in [`CAMERA_SITES`] (the return
//! addresses of their calls). The other callers (the phone camera, menus, mirrors and the like)
//! keep their own. At 1x (the default) every call goes on unchanged. `LARP_FOV_PROBE=1` logs
//! every caller with the values it passes, every 2 s.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use larp_hle::world::{self, Line};
use larp_loader::detour;

/// The perspective setter and its first bytes: push rsi; sub rsp, 30h.
const PERSPECTIVE: usize = 0x51d_15d0;
const PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xEC, 0x30];

/// The return addresses (image offsets) of the game camera's calls of the setter: the main
/// viewport's two paths, each with the camera frame's field of view (Skodar, 2026-12-07: they
/// follow aiming, driving and cutscenes, 27 to 56 degrees).
const CAMERA_SITES: &[usize] = &[0x87_5b69, 0x87_5592];

/// The widest vertical field of view the option makes (degrees): about 107 horizontal at 16:9.
/// Wider, a flat picture stretches so much toward its edges that it seems to warp as the
/// camera moves. A view the game makes wider by itself is left as it is.
const MAX_FOV: f32 = 75.0;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static PROBE: AtomicBool = AtomicBool::new(false);

type Perspective = extern "win64" fn(usize, f32, f32, f32, f32, u64);

/// Per caller: calls, the last viewport, fov, aspect, near and far.
type Seen = HashMap<usize, (u64, usize, f32, f32, f32, f32)>;
static SEEN: Mutex<Option<(Instant, Seen)>> = Mutex::new(None);

/// The game's field of view `fov` (vertical degrees) times `scale`, at least 5 degrees and at
/// most [`MAX_FOV`] (or the game's own, where that is wider).
fn scaled(fov: f32, scale: f32) -> f32 {
    if scale == 1.0 { fov } else { (fov * scale).clamp(5.0, fov.max(MAX_FOV)) }
}

/// In place of the setter (through [`shim`], which adds the return address).
extern "win64" fn perspective(viewport: usize, fov: f32, aspect: f32, near: f32, far: f32, flag: u64, ret: usize) {
    let site = ret.wrapping_sub(BASE.load(Ordering::Relaxed));
    let probe_on = PROBE.load(Ordering::Relaxed);
    if probe_on {
        probe(site, viewport, fov, aspect, near, far);
    }
    let camera = CAMERA_SITES.contains(&site);
    let given = fov;
    let fov = if camera { scaled(fov, world::fov()) } else { fov };
    if camera {
        // The title gives its upscaler the camera's own: the upscaler is to take the
        // viewport's instead (`larp_gpu::dlssfg::dispatch_fov`).
        larp_hle::dlssfg::set_fov_changed(fov != given);
        if probe_on {
            probe(site | 1 << 40, viewport, fov, aspect, near, far);
        }
    }
    // SAFETY: the title's setter as it was, with its own arguments.
    let original = unsafe { std::mem::transmute::<usize, Perspective>(ORIGINAL.load(Ordering::Acquire)) };
    original(viewport, fov, aspect, near, far, flag);
}

fn probe(site: usize, viewport: usize, fov: f32, aspect: f32, near: f32, far: f32) {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let (since, map) = seen.get_or_insert_with(|| (Instant::now(), HashMap::new()));
    let e = map.entry(site).or_insert((0, 0, 0.0, 0.0, 0.0, 0.0));
    *e = (e.0 + 1, viewport, fov, aspect, near, far);
    if since.elapsed().as_secs() >= 2 {
        let mut rows: Vec<_> = map.iter().collect();
        rows.sort_by_key(|(s, _)| **s);
        for (s, (n, vp, fov, aspect, near, far)) in rows {
            tracing::info!("fov probe: title+{s:#x} x{n} vp {vp:#x} fov {fov:.2} aspect {aspect:.3} near {near:.3} far {far:.1}");
        }
        map.clear();
        *since = Instant::now();
    }
}

/// The setter's callers come here: the return address goes in as a seventh argument and the
/// other five keep their registers and stack slots.
#[unsafe(naked)]
extern "win64" fn shim() {
    core::arch::naked_asm!(
        "mov rax, [rsp]",
        "sub rsp, 0x48",
        "mov r10, [rsp + 0x70]",
        "mov [rsp + 0x20], r10",
        "mov r10, [rsp + 0x78]",
        "mov [rsp + 0x28], r10",
        "mov [rsp + 0x30], rax",
        "call {hook}",
        "add rsp, 0x48",
        "ret",
        hook = sym perspective,
    )
}

/// Hooks the setter in the title image of `size` bytes at `base`. Call before the title runs.
pub fn install(base: usize, size: usize) {
    PROBE.store(std::env::var("LARP_FOV_PROBE").is_ok_and(|v| v == "1"), Ordering::Relaxed);
    let line = if !crate::weather_pick::matches(base, size, PERSPECTIVE, &PROLOGUE) {
        "field of view option left out: the title's code is not the one expected (another build?)".to_owned()
    } else {
        BASE.store(base, Ordering::Relaxed);
        // SAFETY: the setter of the build checked above (its first bytes are whole instructions
        // no branch enters), before the title runs; the shim keeps its arguments.
        match unsafe { detour(base + PERSPECTIVE, &PROLOGUE, &[], shim as *const () as usize, &ORIGINAL) } {
            Ok(()) => "field of view option (F10, World) ready".to_owned(),
            Err(e) => format!("field of view option: not hooked: {e}"),
        }
    };
    tracing::info!("{line}");
    world::set_status(Line::Fov, line);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_of_view_is_scaled_up_to_75_degrees() {
        assert_eq!(scaled(50.0, 1.0), 50.0);
        assert_eq!(scaled(80.0, 1.0), 80.0, "1x leaves even a wide view alone");
        assert!((scaled(50.0, 1.25) - 62.5).abs() < 1e-4);
        assert_eq!(scaled(70.0, 1.4), MAX_FOV);
        // A view the game makes wider by itself is not narrowed by a wider choice.
        assert_eq!(scaled(80.0, 1.2), 80.0);
        assert!((scaled(40.0, 0.7) - 28.0).abs() < 1e-4);
        assert_eq!(scaled(6.0, 0.7), 5.0);
    }
}

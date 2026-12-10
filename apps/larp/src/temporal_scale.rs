//! The render size with the upscaler off: the game's own anti-aliasing (TAA) at the render scale
//! chosen for it, 1/1 native (settings `scaling_mode`, "Render scale (upscaler off)";
//! `larp_gpu::dlss` `ask_own_scale`).
//!
//! With its own upscaler (mode 6) the title draws its scene at its temporal pass's scene scale of
//! the output and that pass (`CS_TAA2_Resolve`) resolves and scales it up: two thirds as the image
//! ships, a constant of the retail image ([`TEMPORAL_SCALE`]) that the title's frame reset reads
//! when it sets the render size and makes the render-size targets. DexNom's Darner (`DARNER_NATIVE_4K`,
//! GPL-3.0-or-later) set it to 1 for a scene at the output's size with no upscaler, the stock path
//! otherwise: "its own temporal pass still resolves the picture". `apps/larp` already sets it to the
//! most a native ultrawide output renders (`hooks::ultrawide_output`).
//!
//! Here it is written before the title runs ([`install`]: the scale asked, else the image's) and
//! again at each frame reset ([`apply`], from the reset's callback that sets the sizes, before the
//! title's own code reads it), so a change in F10 is a frame reset that makes every render-size
//! target at the new size. While DLSS or FSR answers it stays the image's (their render size is
//! `upscaler_mode`'s, set where they answer). Held under the most the title lights
//! (`larp_gpu::dlss::most_render_scale`: 4K's width and pixels).
//!
//! Only the retail build's place is known; on another build nothing is written and the row's
//! status says the title's own size runs.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

/// Offset in the retail image of the title's temporal scene scale, an `f32` (2/3 as it ships).
pub(crate) const TEMPORAL_SCALE: usize = 0x028f_1e7e;

/// The scale's address in the mapped image; 0 where it is not known.
static AT: AtomicUsize = AtomicUsize::new(0);
/// The image's own value at the start (after `hooks::ultrawide_output`), as bits.
static DEFAULT: AtomicU32 = AtomicU32::new(0);
/// The most the title lights at the output size chosen, as bits (1.0 up to 4K's width).
static MOST: AtomicU32 = AtomicU32::new(0x3F80_0000);

/// Finds the title's scene scale in the image at `base` (the retail build only) and writes the
/// scale asked for its own upscaler. Call before the title runs, after `hooks::ultrawide_output`.
pub fn install(hash: &str, base: usize) {
    if hash != crate::hooks::RETAIL_BUILD {
        tracing::debug!("temporal scale: not the retail build; the title's own upscaler keeps its own size");
        return;
    }
    let at = base + TEMPORAL_SCALE;
    // SAFETY: the mapped retail image (its hash), 4 bytes inside it; no title thread runs yet.
    let was = f32::from_le_bytes(unsafe { (at as *const [u8; 4]).read_unaligned() });
    if !(was.is_finite() && (0.1..=1.0).contains(&was)) {
        tracing::warn!(value = was, "temporal scale: not a scene scale at its place; left as it is");
        return;
    }
    if let Some((w, h)) = larp_hle::settings::output_size().filter(|&(w, h)| w > 0 && h > 0) {
        let most = larp_hle::dlss::most_render_scale(w as i32, h as i32) as f32;
        MOST.store(most.to_bits(), Relaxed);
    }
    DEFAULT.store(was.to_bits(), Relaxed);
    larp_hle::dlss::own_scale_default(was);
    AT.store(at, Relaxed);
    apply();
}

/// The scale to write: `asked` for the title's own upscaler (`None`: DLSS or FSR answers), held
/// under `most`; else the image's own (`default`).
fn wanted(asked: Option<f32>, default: f32, most: f32) -> f32 {
    match asked {
        Some(s) if s.is_finite() && s > 0.0 => s.min(most).clamp(0.1, 1.0),
        _ => default,
    }
}

/// Writes the scale asked for the title's own upscaler into the title's scene scale, or its own
/// back while DLSS or FSR answers: at the start ([`install`]) and at the title's frame reset, on
/// its thread, before the reset reads it (`hooks::reset_sizes`).
pub fn apply() {
    let at = AT.load(Relaxed);
    if at == 0 {
        return;
    }
    let default = f32::from_bits(DEFAULT.load(Relaxed));
    let scale = wanted(larp_hle::dlss::own_scale(), default, f32::from_bits(MOST.load(Relaxed)));
    // SAFETY: the place `install` found in the mapped image.
    let now = unsafe { (at as *const [u8; 4]).read_unaligned() };
    let new = scale.to_le_bytes();
    if now == new {
        return;
    }
    // SAFETY: the 4 bytes of the scale in the mapped image, as they are now; written by the
    // reset's own thread before it reads them (or before the title runs).
    match unsafe { larp_loader::patch(at, &now, &new) } {
        Ok(()) => println!(
            "upscaler       the game's TAA renders at {:.0}% of the output a side{} (scene scale {} -> {scale})",
            scale * 100.0,
            if scale >= 0.9999 { ", native" } else { "" },
            f32::from_le_bytes(now)
        ),
        Err(e) => tracing::warn!("temporal scale: not written ({e}); the title keeps {}", f32::from_le_bytes(now)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_asked_for_the_titles_own_is_written() {
        let own = 2.0 / 3.0;
        assert_eq!(wanted(Some(1.0), own, 1.0), 1.0, "native");
        assert_eq!(wanted(Some(0.75), own, 1.0), 0.75);
        // DLSS or FSR answers: the image's own.
        assert_eq!(wanted(None, own, 1.0), own);
        assert_eq!(wanted(None, 0.75, 0.75), 0.75, "a native ultrawide output's");
        // Held under what the title lights (5120x2160: 75%).
        assert_eq!(wanted(Some(1.0), 0.75, 0.75), 0.75);
        assert_eq!(wanted(Some(f32::NAN), own, 1.0), own);
    }
}

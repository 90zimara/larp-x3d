//! The title's G-buffer, watched while DLSS Ray Reconstruction is the
//! upscaler (`crate::dlss`): its guides (diffuse and specular albedo,
//! normals, roughness) come from the targets of the title's opaque deferred
//! pass. Ported from DropItLikeItsHot (`dilih-gpu` `streamline/rr.rs`).
//!
//! The set (`known-pipelines.bin`: 5,427 opaque deferred pipelines declare
//! it) is `[29, 28, 28, 28, 34, 28]` with depth: RGBA8 sRGB, RGBA8 x3,
//! RG16F, RGBA8. Read from its pixel shaders' translations:
//!
//! - 0 (sRGB): `base * (1 - metalness)`, the diffuse albedo.
//! - 1: red smoothness (`1 - roughness`); green, blue, alpha a 24-bit
//!   octahedral world normal, 12 bits a side, low byte in green.
//! - 2: `sqrt(1 - sqrt(1 - F0))` per channel: the specular albedo, encoded.
//! - 4 (RG16F): motion vectors; 3 and 5: no guide.
//!
//! Slots 0 to 2 go through [`crate::rrdecode`] before they are handed to
//! ray reconstruction.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use crate::object::This;

// DXGI formats of the title's deferred pass.
const RGBA8_UNORM: u32 = 28;
const RGBA8_UNORM_SRGB: u32 = 29;
const RG16_FLOAT: u32 = 34;
/// The G-buffer's colour targets.
const COLOUR_TARGETS: usize = 6;
/// The slot of the motion vectors.
const MOTION_SLOT: usize = 4;
/// The slots the guides are read from: albedo, normals with smoothness,
/// specular.
const GUIDE_SLOTS: [usize; 3] = [0, 1, 2];

/// Frames a G-buffer seen stays good for the upscaling (its targets are the
/// same textures from frame to frame; this drops a set the title stopped
/// binding: a menu, a load).
pub(crate) const FRESH_FRAMES: u64 = 8;

/// Whether a render target set (eight colour formats, then depth's) is the
/// title's G-buffer: RGBA8 (sRGB or not) in slots 0 to 3 and 5, RG16F in
/// slot 4, nothing in 6 and 7, with depth. Its blended decal pipelines draw
/// into six RGBA8 targets instead.
pub(crate) fn is_gbuffer(formats: &[u32; 9]) -> bool {
    let rgba8 = |f: u32| f == RGBA8_UNORM || f == RGBA8_UNORM_SRGB;
    (0..COLOUR_TARGETS).all(|s| {
        if s == MOTION_SLOT {
            formats[s] == RG16_FLOAT
        } else {
            rgba8(formats[s])
        }
    }) && formats[COLOUR_TARGETS..8].iter().all(|&f| f == 0)
        && formats[8] != 0
}

/// Whether a G-buffer seen at frame `seen` of `size` can guide an upscaling
/// at frame `now` of a `render`-sized scene (the tests' name for [`usable_within`] with
/// [`FRESH_FRAMES`]).
#[cfg(test)]
fn usable(
    seen: u64,
    now: u64,
    size: [u32; 2],
    render: [u32; 2],
) -> Result<(), &'static str> {
    usable_within(seen, now, size, render, FRESH_FRAMES)
}

/// [`usable`] with `fresh` frames instead of [`FRESH_FRAMES`].
fn usable_within(seen: u64, now: u64, size: [u32; 2], render: [u32; 2], fresh: u64) -> Result<(), &'static str> {
    if now.saturating_sub(seen) > fresh {
        return Err(if fresh < FRESH_FRAMES {
            "a camera reset with no G-buffer bound in this frame (LARP_RR_RESET_GUIDES)"
        } else {
            "no G-buffer bound in the last frames"
        });
    }
    if size[0] < render[0] || size[1] < render[1] {
        return Err("the G-buffer is smaller than the scene");
    }
    Ok(())
}

/// Binds are watched (ray reconstruction was asked for and can run).
static WATCHING: AtomicBool = AtomicBool::new(false);

pub(crate) fn watch(on: bool) {
    WATCHING.store(on, Relaxed);
}

/// Whether render target binds are to be shown to [`targets_bound`].
pub(crate) fn watching() -> bool {
    WATCHING.load(Relaxed)
}

/// A G-buffer bound: the title resources in the guide slots, whether the
/// albedo target was bound sRGB, its size and the frame.
struct Seen {
    slots: [usize; 3],
    albedo_srgb: bool,
    size: [u32; 2],
    frame: u64,
}

/// The G-buffers bound lately, one per size, the newest last. The title also
/// binds a smaller set of the G-buffer's formats on some frames (#214: in
/// the first seconds of the world, after a cut-scene); taken as the last one
/// bound it put ray reconstruction off for that frame.
static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());
const SIZES_KEPT: usize = 4;

/// Forgets the G-buffers seen (`LARP_RR_FIXES=reset`: at the title's frame reset and its upscaler
/// context's making and end).
pub(crate) fn clear() {
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// `LARP_RR_GBUFFER_BY_SIZE=0`: only the last G-buffer bound is a guide (as
/// before #214).
fn by_size() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_RR_GBUFFER_BY_SIZE").map_or(true, |v| v.trim() != "0"))
}

/// Render targets were bound (`crate::draw`): `formats` as [`is_gbuffer`]
/// takes them, `slots` the title's resources in the colour slots (0 where
/// none). Kept if they are the G-buffer.
pub(crate) fn targets_bound(formats: &[u32; 9], slots: &[usize; 8]) {
    if !watching() || !is_gbuffer(formats) {
        return;
    }
    let Some(first) = crate::resource::host_resource(slots[0] as This) else {
        return;
    };
    // SAFETY: a live texture.
    let desc = unsafe { first.GetDesc() };
    let seen = Seen {
        slots: GUIDE_SLOTS.map(|s| slots[s]),
        albedo_srgb: formats[0] == RGBA8_UNORM_SRGB,
        size: [desc.Width as u32, desc.Height],
        frame: crate::frame::current(),
    };
    let mut list = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if list.is_empty() {
        tracing::info!(size = ?seen.size, ?formats, "DLSS Ray Reconstruction: the title's G-buffer found (its guides come from it)");
    } else if !list.iter().any(|s| s.size == seen.size) {
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Relaxed) < 8 {
            let others: Vec<_> = list.iter().map(|s| s.size).collect();
            tracing::info!(
                size = ?seen.size,
                ?others,
                frame = seen.frame,
                "DLSS Ray Reconstruction: a set of the G-buffer's formats bound at another size (each guides only a                  scene it covers; the first 8 said)"
            );
        }
    }
    if by_size() {
        list.retain(|s| s.size != seen.size);
    } else {
        list.clear();
    }
    list.push(seen);
    let over = list.len().saturating_sub(SIZES_KEPT);
    list.drain(..over);
}

/// The G-buffer targets the guides come from.
pub(crate) struct Guides {
    /// Title resources: albedo, normals with smoothness, specular.
    pub targets: [This; 3],
    /// The albedo target was bound sRGB (read through an sRGB view).
    pub albedo_srgb: bool,
    /// The targets' size.
    pub size: [u32; 2],
}

/// Which of `seen` (frame and size, the newest last) guides a `render`-sized
/// scene at frame `now`: the newest that can; else why the newest cannot.
/// `fresh`: the frames a G-buffer seen stays good for.
fn pick(seen: &[(u64, [u32; 2])], now: u64, render: [u32; 2], fresh: u64) -> Result<usize, &'static str> {
    let newest = seen.len().checked_sub(1).ok_or("no G-buffer bound yet")?;
    (0..seen.len())
        .rev()
        .find(|&i| usable_within(seen[i].0, now, seen[i].1, render, fresh).is_ok())
        .ok_or_else(|| usable_within(seen[newest].0, now, seen[newest].1, render, fresh).unwrap_err())
}

/// Frames a G-buffer seen stays good for on a camera reset (`LARP_RR_RESET_GUIDES`): this
/// frame's, or the one before when the frame counter turned between the bind and the
/// dispatch (as `crate::rrspec`'s); one bound before the cut is not this scene's.
const RESET_FRESH_FRAMES: u64 = 1;

/// `LARP_RR_RESET_GUIDES` (on; `=0` as before): a ray reconstruction dispatch that resets the
/// upscaler's history (a camera cut, a teleport, a load) takes no guides from a G-buffer bound
/// frames before ([`RESET_FRESH_FRAMES`] instead of [`FRESH_FRAMES`]), and no held guides of
/// the last frame (`crate::rrhold`): that frame is upscaled by Super Resolution instead of being
/// reconstructed from the scene before the cut. After skuza-oss/vodka 0.7.0 (ad61e45, "discard
/// old reflection inputs on a camera reset"), fitted to this fork's RR (DropItLikeItsHot's).
pub(crate) fn reset_guides_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_RR_RESET_GUIDES").map_or(true, |v| v.trim() != "0"))
}

/// The guides for a `render`-sized scene; why not if there are none. `reset`: the dispatch
/// resets the upscaler's history ([`reset_guides_on`]).
pub(crate) fn guides(render: [u32; 2], reset: bool) -> Result<Guides, &'static str> {
    let fresh = if reset && reset_guides_on() { RESET_FRESH_FRAMES } else { FRESH_FRAMES };
    let list = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let found: Vec<_> = list.iter().map(|s| (s.frame, s.size)).collect();
    let seen = &list[pick(&found, crate::frame::current(), render, fresh)?];
    let targets = seen.slots.map(|s| s as This);
    // The title may have let a target go since (a slot is a resource noted
    // up to [`FRESH_FRAMES`] ago).
    if targets.iter().any(|&t| !crate::resource::is_resource(t)) {
        return Err("a G-buffer target of a guide is gone");
    }
    Ok(Guides {
        targets,
        albedo_srgb: seen.albedo_srgb,
        size: seen.size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gbuffer_is_recognised() {
        let mut f = [29, 28, 28, 28, 34, 28, 0, 0, 45];
        assert!(is_gbuffer(&f));
        f[0] = 28;
        assert!(is_gbuffer(&f));
        // Without depth, a seventh target, RG16F last, the decals' six
        // RGBA8, the lit scene's targets: not it.
        assert!(!is_gbuffer(&[29, 28, 28, 28, 34, 28, 0, 0, 0]));
        assert!(!is_gbuffer(&[29, 28, 28, 28, 34, 28, 28, 0, 45]));
        assert!(!is_gbuffer(&[28, 28, 28, 28, 28, 34, 0, 0, 45]));
        assert!(!is_gbuffer(&[29, 28, 28, 28, 28, 28, 0, 0, 45]));
        assert!(!is_gbuffer(&[10, 42, 0, 0, 0, 0, 0, 0, 45]));
    }

    #[test]
    fn a_gbuffer_guides_while_fresh_and_large_enough() {
        assert!(usable(100, 100, [1707, 960], [1707, 960]).is_ok());
        assert!(usable(100, 100 + FRESH_FRAMES, [2560, 1440], [1707, 960]).is_ok());
        assert!(usable(100, 101 + FRESH_FRAMES, [2560, 1440], [1707, 960]).is_err());
        assert!(usable(100, 100, [1280, 720], [1707, 960]).is_err());
    }

    #[test]
    fn a_smaller_set_bound_later_does_not_hide_the_scene_gbuffer() {
        let (scene, small) = ([1712, 960], [512, 512]);
        // #214: the smaller set bound last in the frame; the scene's still guides.
        assert_eq!(pick(&[(100, scene), (100, small)], 100, scene, FRESH_FRAMES), Ok(0));
        // As before the fix (the last one only): the frame fell to Super Resolution.
        assert_eq!(pick(&[(100, small)], 100, scene, FRESH_FRAMES), Err("the G-buffer is smaller than the scene"));
        // The scene's gone stale: the newest's reason.
        assert_eq!(pick(&[(10, scene), (100, small)], 100, scene, FRESH_FRAMES), Err("the G-buffer is smaller than the scene"));
        assert_eq!(pick(&[], 100, scene, FRESH_FRAMES), Err("no G-buffer bound yet"));
        // A larger newer one (a settings change up) is taken over the older.
        assert_eq!(pick(&[(99, scene), (100, [2560, 1440])], 100, scene, FRESH_FRAMES), Ok(1));
    }

    /// `LARP_RR_RESET_GUIDES`: on a camera reset only this frame's G-buffer (or the last
    /// frame's, the counter turning between bind and dispatch) guides; one bound before the cut
    /// does not, though it would on any other frame.
    #[test]
    fn a_camera_reset_takes_no_gbuffer_bound_before_the_cut() {
        let scene = [1712, 960];
        assert_eq!(pick(&[(95, scene)], 100, scene, FRESH_FRAMES), Ok(0));
        assert!(pick(&[(95, scene)], 100, scene, RESET_FRESH_FRAMES).is_err());
        assert_eq!(pick(&[(99, scene)], 100, scene, RESET_FRESH_FRAMES), Ok(0));
        assert_eq!(pick(&[(100, scene)], 100, scene, RESET_FRESH_FRAMES), Ok(0));
        // the scene's from before the cut, a smaller set this frame: none guides
        assert!(pick(&[(95, scene), (100, [512, 512])], 100, scene, RESET_FRESH_FRAMES).is_err());
    }
}

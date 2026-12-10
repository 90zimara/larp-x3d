//! Minimap placement and scale on a native ultrawide output, applied before
//! HUD composition (gamingwithhomie/larp 1558f093c by Kassadd, GPL-3.0-or-later).
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static EDGES: AtomicBool = AtomicBool::new(false);
static SCALE: AtomicU32 = AtomicU32::new(1.0f32.to_bits());

pub fn ask_placement(value: f64) {
    EDGES.store(value == 1.0, Ordering::Relaxed);
}

pub fn ask_scale(value: f64) {
    let value = if value.is_finite() { value.clamp(0.5, 1.5) as f32 } else { 1.0 };
    SCALE.store(value.to_bits(), Ordering::Relaxed);
}

/// On a native output wider than 16:9 (`larp_core::NATIVE_OUTPUT`) with the radar
/// at the screen's edge or not at 100%. (Upstream's experimental virtual HUD,
/// `LARP_EXPERIMENTAL_VIRTUAL_HUD`, is not ported.)
pub(crate) fn active() -> bool {
    larp_core::NATIVE_OUTPUT.get().is_some_and(|&(w, h)| u64::from(w) * 9 > u64::from(h) * 16)
        && (EDGES.load(Ordering::Relaxed) || f32::from_bits(SCALE.load(Ordering::Relaxed)) != 1.0)
}

/// Virtual dimensions used for layout. A larger virtual surface makes the
/// authored UI proportionally smaller when the title maps it to the output.
/// The centered mode uses the 16:9 authored stage, while the edge mode
/// spans the actual output aspect ratio.
pub(crate) fn virtual_size(output: (u32, u32), edges: bool, scale: f32) -> Option<(u32, u32)> {
    let (width, height) = output;
    if width == 0 || height == 0 || !scale.is_finite() || !(0.5..=1.5).contains(&scale) {
        return None;
    }
    let base_height = 2160.0_f64 / f64::from(scale);
    let base_width = if edges {
        base_height * f64::from(width) / f64::from(height)
    } else {
        base_height * 16.0 / 9.0
    };
    if base_width > 16384.0 || base_height > 16384.0 {
        return None;
    }
    Some((base_width.round() as u32, base_height.round() as u32))
}

pub(crate) fn viewport(
    original: windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT,
    minimap: bool,
) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT> {
    if !active() { return None; }
    let &(width, height) = larp_core::NATIVE_OUTPUT.get()?;
    let (stage_width, stage_height) = virtual_size((width, height), false, 1.0)?;
    let ratio = (height as f32 * stage_width as f32) / (width as f32 * stage_height as f32);
    let scale = if minimap { f32::from_bits(SCALE.load(Ordering::Relaxed)) } else { 1.0 };
    let edges = minimap && EDGES.load(Ordering::Relaxed);
    virtual_size((width, height), edges, scale)?;
    let left = if edges { 0.0 } else { 1920.0 * (1.0 - ratio) };
    Some(windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT {
        TopLeftX: left,
        TopLeftY: 2160.0 * (1.0 - scale),
        Width: 3840.0 * ratio * scale,
        Height: 2160.0 * scale,
        ..original
    })
}

/// Where a HUD draw sits on the 16:9 stage, from the 2D transform at the start
/// of its vertex constants: x scale (word 0), x translation (word 3), y scale
/// (word 5), y translation (word 7), in clip space. The radar's stencil quad
/// has x scale 0.3229167 and translation -0.97083336 (a unit quad at the
/// stage's left edge).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    pub(crate) sx: f32,
    pub(crate) tx: f32,
    pub(crate) sy: f32,
    pub(crate) ty: f32,
}

impl Placement {
    pub(crate) fn from_bytes(bytes: &[u8; 32]) -> Self {
        let word = |i: usize| f32::from_le_bytes([bytes[i * 4], bytes[i * 4 + 1], bytes[i * 4 + 2], bytes[i * 4 + 3]]);
        Self { sx: word(0), tx: word(3), sy: word(5), ty: word(7) }
    }

    /// The draw's middle in clip space: a scale of a quad's size (a unit
    /// quad from the translation) adds half of it; a scale of pixels (under
    /// 0.01) leaves the translation, the object's origin.
    pub(crate) fn centre(&self) -> (f32, f32) {
        let middle = |s: f32, t: f32| if s.abs() >= 0.01 { t + s / 2.0 } else { t };
        (middle(self.sx, self.tx), middle(self.sy, self.ty))
    }
}

/// The right end of the radar's region: a draw whose middle lies in the left
/// 37.5% of the stage (clip x below -0.25) is the radar's. The radar itself
/// spans -0.97 to -0.65; the crosshair, reticle, hit markers and weapon
/// wheel sit around 0.
const RADAR_RIGHT: f32 = -0.25;
/// The radar sits low: a draw in the stage's top quarter (clip y above 0.5)
/// is not the radar's.
const RADAR_TOP: f32 = 0.5;

/// Whether a draw submitted in the radar's group (after the radar's stencil
/// quad or texture, until the next stencil group) moves with the radar: only
/// when its transform puts it in the radar's region, the bottom-left of the
/// 16:9 stage (the clock and mouse glyph beside the radar). A draw with no
/// transform to read, or one that is not finite, keeps the centred stage, as
/// the crosshair must.
pub(crate) fn moves_with_radar(placement: Option<Placement>) -> bool {
    let Some(placement) = placement else { return false };
    let (x, y) = placement.centre();
    if !x.is_finite() || x >= RADAR_RIGHT || x < -1.5 {
        return false;
    }
    // A y row that does not look like a transform says nothing either way.
    let y_known = y.is_finite() && placement.sy.abs() <= 4.0 && placement.ty.abs() <= 2.0;
    !(y_known && y > RADAR_TOP)
}

/// `LARP_HUD_GROUP=old`: every draw of the radar's group moves with it, as
/// before 1.3 (the crosshair too, on an ultrawide output with the radar at the
/// edge); for comparison.
pub(crate) fn old_group() -> bool {
    static OLD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OLD.get_or_init(|| std::env::var("LARP_HUD_GROUP").is_ok_and(|v| v.trim().eq_ignore_ascii_case("old")))
}

/// `LARP_HUD_LOG=1`: what the radar's group does with each of its draws.
pub(crate) fn log_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_HUD_LOG").is_ok_and(|v| v.trim() == "1"))
}

/// Radar textures drawn so far (a frame each): the log's frame count.
static RADAR_FRAMES: AtomicU32 = AtomicU32::new(0);

pub(crate) fn radar_drawn() {
    if log_on() {
        RADAR_FRAMES.fetch_add(1, Ordering::Relaxed);
    }
}

/// Frames logged whole after the radar is found; after them, only a draw
/// unlike any logged before (shaders, rounded place, verdict), up to
/// [`LOG_DISTINCT`] lines, so a crosshair that shows up later is still seen.
const LOG_FRAMES: u32 = 10;
const LOG_DISTINCT: usize = 300;

/// `LARP_HUD_LOG=1`: one line for a draw of the radar's group.
pub(crate) fn log_draw(shaders: &str, source: &str, placement: Option<Placement>, moves: bool, old: bool) {
    let frame = RADAR_FRAMES.load(Ordering::Relaxed);
    let place = match placement {
        Some(p) => {
            let (x, y) = p.centre();
            format!("sx {:.5} tx {:.5} sy {:.5} ty {:.5} centre ({x:.3}, {y:.3})", p.sx, p.tx, p.sy, p.ty)
        }
        None => "no transform".to_owned(),
    };
    let key = match placement {
        Some(p) => {
            let (x, y) = p.centre();
            format!("{shaders} {:.1} {:.1} {moves}", x, y)
        }
        None => format!("{shaders} none {moves}"),
    };
    static SEEN: std::sync::Mutex<Option<std::collections::HashSet<String>>> = std::sync::Mutex::new(None);
    let Ok(mut seen) = SEEN.lock() else { return };
    let seen = seen.get_or_insert_with(Default::default);
    let new = seen.len() < LOG_DISTINCT && seen.insert(key);
    if frame > LOG_FRAMES && !new {
        return;
    }
    let rule = if old { "old (LARP_HUD_GROUP=old: moves)" } else if moves { "moves" } else { "stays centred" };
    tracing::info!(
        "hud group: radar frame {frame} shaders {shaders} constants {source} {place}: new rule {} -> {rule}",
        if moves { "moves" } else { "keeps" }
    );
}

#[cfg(test)]
mod tests {
    use super::{Placement, moves_with_radar, virtual_size};

    fn at(sx: f32, tx: f32, sy: f32, ty: f32) -> Option<Placement> {
        Some(Placement { sx, tx, sy, ty })
    }

    #[test]
    fn radar_region_draws_move_and_centred_ones_stay() {
        // The radar's stencil quad: a unit quad at the stage's left edge, low.
        assert!(moves_with_radar(at(0.3229167, -0.97083336, 0.4, -0.95)));
        // A clock beside the radar, its scale in pixels: its origin decides.
        assert!(moves_with_radar(at(2.0 / 3840.0, -0.9, -2.0 / 2160.0, -0.4)));
        // The crosshair: a small quad on the middle, or its origin on the middle.
        assert!(!moves_with_radar(at(0.02, -0.01, 0.035, -0.0175)));
        assert!(!moves_with_radar(at(2.0 / 3840.0, 0.0, -2.0 / 2160.0, 0.0)));
        // A hit marker just off the middle; the weapon wheel around it.
        assert!(!moves_with_radar(at(0.05, -0.08, 0.09, 0.02)));
        assert!(!moves_with_radar(at(0.6, -0.3, 1.0, -0.5)));
        // A full-stage overlay (damage tint) is centred.
        assert!(!moves_with_radar(at(2.0, -1.0, 2.0, -1.0)));
        // Left but at the top of the stage: not the radar's.
        assert!(!moves_with_radar(at(0.2, -0.95, 0.1, 0.8)));
    }

    #[test]
    fn unreadable_transforms_stay_centred() {
        assert!(!moves_with_radar(None));
        assert!(!moves_with_radar(at(f32::NAN, f32::NAN, 0.0, 0.0)));
        assert!(!moves_with_radar(at(0.1, f32::INFINITY, 0.0, 0.0)));
        // Far off the stage: not a placement.
        assert!(!moves_with_radar(at(0.1, -40.0, 0.1, -0.5)));
        // A y row that is not a transform does not stop a left draw moving.
        assert!(moves_with_radar(at(0.3229167, -0.97083336, f32::NAN, 1.0e9)));
    }

    #[test]
    fn placement_reads_the_rows_words() {
        let mut bytes = [0u8; 32];
        for (i, v) in [0.5f32, 9.0, 9.0, -0.75, 9.0, -0.25, 9.0, 0.125].iter().enumerate() {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        assert_eq!(Placement::from_bytes(&bytes), Placement { sx: 0.5, tx: -0.75, sy: -0.25, ty: 0.125 });
        assert_eq!(Placement::from_bytes(&bytes).centre(), (-0.5, 0.0));
    }

    #[test]
    fn virtual_dimensions_preserve_layout_across_aspects_and_scales() {
        assert_eq!(virtual_size((3440, 1440), false, 1.0), Some((3840, 2160)));
        assert_eq!(virtual_size((3440, 1440), true, 1.0), Some((5160, 2160)));
        assert_eq!(virtual_size((3440, 1440), true, 0.75), Some((6880, 2880)));
        assert_eq!(virtual_size((5120, 1440), true, 1.0), Some((7680, 2160)));
        assert_eq!(virtual_size((2560, 1440), true, 1.0), Some((3840, 2160)));
        assert_eq!(virtual_size((0, 1440), true, 1.0), None);
        assert_eq!(virtual_size((3440, 1440), true, f32::NAN), None);
        assert_eq!(virtual_size((16384, 360), true, 0.5), None);
    }
}

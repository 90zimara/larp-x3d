//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    border: [f32; 4],
}

impl Fields {
    fn host(&self) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        let aniso = self.mag >= 2 || self.min >= 2;
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            0x55
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(self.address[0] as i32),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(self.address[1] as i32),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(self.address[2] as i32),
            MipLODBias: self.bias,
            MaxAnisotropy: if aniso {
                crate::aniso16::console(self.anisotropy)
            } else {
                1
            },
            ComparisonFunc: D3D12_COMPARISON_FUNC(self.compare.max(1) as i32),
            BorderColor: self.border,
            MinLOD: self.min_lod,
            // Without a mip filter the console samples mip 0 only.
            MaxLOD: if self.mip == 0 {
                self.min_lod
            } else {
                self.max_lod
            },
        }
    }
}

/// What is done with the title's upscaler bias (`LARP_TEXTURE_BIAS`, read once).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Bias {
    /// `off`: the secondary bias left out, as before this port (textures sampled at the render size's level).
    Off,
    /// Unset or `auto` (the default): eased by the upscaler's mode ([`auto_offset`]).
    Auto,
    /// A number, 0 to 2 levels: that much eased (0: the title's own bias whole).
    Fixed(f32),
}

fn bias_mode() -> Bias {
    static MODE: OnceLock<Bias> = OnceLock::new();
    *MODE.get_or_init(|| {
        let v = std::env::var("LARP_TEXTURE_BIAS").unwrap_or_default();
        let v = v.trim();
        let mode = if v.is_empty() || v.eq_ignore_ascii_case("auto") {
            Bias::Auto
        } else if ["off", "none", "no"].iter().any(|w| v.eq_ignore_ascii_case(w)) {
            Bias::Off
        } else if let Some(n) = v.parse::<f32>().ok().filter(|n| n.is_finite()) {
            Bias::Fixed(n.clamp(0.0, 2.0))
        } else {
            tracing::warn!("LARP_TEXTURE_BIAS={v}: none of auto, off or a number 0-2; auto");
            Bias::Auto
        };
        tracing::info!(?mode, "samplers: the upscaler's texture bias (LARP_TEXTURE_BIAS: auto, off, or 0-2 levels eased)");
        mode
    })
}

/// The host's level bias for the console description's two, its LOD bias
/// (word 11) and its secondary LOD bias (word 12): their sum, within what
/// the host takes, the secondary eased as [`bias_mode`] says.
///
/// The console's sampler has both: `LOD_BIAS` (bits 0-13 of word 2, signed
/// 5.8) and `LOD_BIAS_SEC` (bits 14-19, signed 1.4), each added to the
/// computed level. The second holds no more than -2 to 1.9375, so a larger
/// one stops there as the hardware's field does. A word that is no number
/// is no bias.
///
/// The second is where the title puts the bias of its upscaler. When that
/// bias changes (`log2` of the render size over the output's, less one:
/// -1.58 at the console's own two thirds, -2 at half), the title makes its
/// samplers again, those it marks for the bias with the value in this word
/// and nothing in the first (read in its code: +0x12B96B0 stores its one
/// bias at +0x30 of the description). Left out, every texture is sampled
/// as the render size would sample it, not the output's, and the upscaler
/// has a level or two less to work with.
///
/// From larp-frontier (cuddlyblanket, GPL-3.0-or-later): 6d88d32 (the secondary reaching the host, itself from
/// a fork of larp 6c72989 by way of larp-xmem 255065e) and 7fef5b8 (RC11, the easing by the upscaler's mode).
fn level_bias(first: f32, second: f32, mode: Bias) -> f32 {
    /// `LOD_BIAS_SEC`'s range: six bits, four of them fraction.
    const SECOND: (f32, f32) = (-2.0, 31.0 / 16.0);
    let number = |v: f32| if v.is_finite() { v } else { 0.0 };
    let second = match mode {
        Bias::Off => 0.0,
        _ => {
            let second = number(second).clamp(SECOND.0, SECOND.1);
            // Eased only on samplers the title marks for its upscaler (a second bias below 0), never past 0.
            if second < 0.0 {
                let offset = match mode {
                    Bias::Fixed(n) => n,
                    _ => auto_offset(crate::dlss::render_scale(), second),
                };
                (second + offset).min(0.0)
            } else {
                second
            }
        }
    };
    (number(first) + second).clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
}

/// The easing in auto (larp-frontier RC11, its user's figures on DLSS at 4K): by how far the mode renders under
/// the output, x = -log2(render / display): DLAA (x 0) 0, the game's own; Quality (0.58) and Balanced (0.79) as
/// much as x; Performance (1) 1; past it a quarter level more by Ultra Performance (x 1.58: 1.25). At DLSS
/// Performance the title's bias is -2 levels and fine regular textures (shirts' weave, awnings, grilles, sand)
/// stood in moire; NVIDIA's DLSS guide and AMD's FSR guide both allow easing a bias on content that flickers or
/// shows moire. `scale` is the render size asked for (`crate::dlss::render_scale`); out of range, x comes from the
/// title's bias, which holds -(x + 1) but stops at -2.
fn auto_offset(scale: f32, second: f32) -> f32 {
    let x = if scale > 0.2 && scale <= 1.0 { -scale.log2() } else { (-(second + 1.0)).max(0.0) }.max(0.0);
    let v = if x <= 1.0 { x } else { 1.0 + (x - 1.0) * (0.25 / 0.585) };
    (v * 100.0).round() / 100.0
}

/// The upscaler's samplers made so far: their slot (a CPU handle of a sampler heap of ours) and the console's
/// description they were made from, so a change of the render size can make them again ([`render_scale_changed`]).
static MARKED: Mutex<Option<HashMap<usize, [u32; 27]>>> = Mutex::new(None);
/// Our sampler heaps (first handle, end, the heap itself kept alive), so a slot is only written while it is one.
static HEAPS: Mutex<Vec<(usize, usize, ID3D12DescriptorHeap)>> = Mutex::new(Vec::new());

/// A sampler heap of ours, `bytes` long from `start` (`crate::descriptor::host`).
pub(crate) fn note_heap(heap: &ID3D12DescriptorHeap, start: usize, bytes: usize) {
    if bias_mode() != Bias::Auto {
        return;
    }
    HEAPS.lock().unwrap_or_else(|e| e.into_inner()).push((start, start + bytes, heap.clone()));
}

/// The slot at `at` now holds the console sampler `words` (or, `None`, another kind): kept where it is one of the
/// upscaler's, so a change of the render size can make it again. Only in auto: the other modes never change.
pub(crate) fn written(at: usize, words: Option<&[u32; 27]>) {
    if bias_mode() != Bias::Auto {
        return;
    }
    let marked = words.filter(|w| f32::from_bits(w[12]).is_finite() && f32::from_bits(w[12]) < 0.0);
    let mut m = MARKED.lock().unwrap_or_else(|e| e.into_inner());
    match marked {
        Some(w) => {
            m.get_or_insert_with(HashMap::new).insert(at, *w);
        }
        None => {
            if let Some(m) = m.as_mut() {
                m.remove(&at);
            }
        }
    }
}

/// The render size asked for changed (`crate::dlss::ask_scale`): in auto, every upscaler sampler made so far made
/// again with the new easing, at once (the title makes its own again too when its bias changes).
pub(crate) fn render_scale_changed() {
    if bias_mode() != Bias::Auto {
        return;
    }
    // No sampler heap of ours yet, so nothing to make again. The settings file asks for its render size before the
    // host exists (an upscaler mode other than the default's); `host()` here would make the host then, before the
    // frame generator is asked for, and Skodar, taken when the host is made, would never be chosen (cpucapa,
    // 13-dic-2026: x3d-2026.12.13 at 1080p Ultra Performance ran the layer's own frame generation, dilih 1.4.1 Skodar).
    if HEAPS.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        return;
    }
    let Some(host) = crate::host::host() else { return };
    let heaps = HEAPS.lock().unwrap_or_else(|e| e.into_inner());
    let marked = MARKED.lock().unwrap_or_else(|e| e.into_inner());
    let mut made = 0;
    for (&at, words) in marked.iter().flatten() {
        if !heaps.iter().any(|(start, end, _)| (*start..*end).contains(&at)) {
            continue;
        }
        // SAFETY: a slot of a sampler heap of ours, kept alive in `HEAPS`.
        unsafe { host.device.CreateSampler(&console(words), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: at }) };
        made += 1;
    }
    tracing::info!(scale = crate::dlss::render_scale(), samplers = made, "samplers: the upscaler's texture bias follows the render size");
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
pub(crate) fn console(words: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: level_bias(f(11), f(12), bias_mode()),
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host()
}

#[cfg(test)]
mod tests {
    use super::{Bias, auto_offset, level_bias};

    #[test]
    fn the_secondary_bias_reaches_the_host_eased_as_asked() {
        // Whole (0 eased), as the title writes its upscaler's bias: the second word alone.
        assert_eq!(level_bias(0.0, -2.0, Bias::Fixed(0.0)), -2.0);
        assert_eq!(level_bias(0.0, -1.585, Bias::Fixed(0.0)), -1.585);
        assert_eq!(level_bias(0.5, -1.5, Bias::Fixed(0.0)), -1.0);
        // None has none; the first alone as before.
        assert_eq!(level_bias(0.0, 0.0, Bias::Fixed(1.0)), 0.0);
        assert_eq!(level_bias(0.5, 0.0, Bias::Fixed(1.0)), 0.5);
        // Eased, never past 0.
        assert_eq!(level_bias(0.0, -2.0, Bias::Fixed(1.0)), -1.0);
        assert_eq!(level_bias(0.0, -1.0, Bias::Fixed(2.0)), 0.0);
        // Off: the second left out (as before the port).
        assert_eq!(level_bias(0.5, -2.0, Bias::Off), 0.5);
        assert_eq!(level_bias(0.0, -1.585, Bias::Off), 0.0);
    }

    #[test]
    fn a_bias_stays_within_what_the_hardware_and_the_host_take() {
        let whole = Bias::Fixed(0.0);
        assert_eq!(level_bias(0.0, -2.585, whole), -2.0);
        assert_eq!(level_bias(0.0, 3.0, whole), 1.9375);
        assert_eq!(level_bias(-15.0, -2.0, whole), -16.0);
        assert_eq!(level_bias(15.0, 1.0, whole), 15.99);
        assert_eq!(level_bias(f32::NAN, -2.0, whole), -2.0);
        assert_eq!(level_bias(0.5, f32::INFINITY, whole), 0.5);
    }

    #[test]
    fn auto_eases_by_the_upscalers_mode() {
        // DLAA, Quality, Balanced, Performance, Ultra Performance (render scale of the output).
        assert_eq!(auto_offset(1.0, -1.0), 0.0);
        assert_eq!(auto_offset(2.0 / 3.0, -1.585), 0.58);
        assert_eq!(auto_offset(0.58, -1.79), 0.79);
        assert_eq!(auto_offset(0.5, -2.0), 1.0);
        assert_eq!(auto_offset(1.0 / 3.0, -2.0), 1.25);
        // No scale known: from the title's bias.
        assert_eq!(auto_offset(0.0, -2.0), 1.0);
    }
}

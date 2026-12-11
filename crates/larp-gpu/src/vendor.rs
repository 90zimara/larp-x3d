//! The host card's maker, and what the layer does differently by it
//! (`docs/vendor-support.md`). Decided once, when the host device is made
//! ([`at_device`], before Streamline and before the first translation):
//!
//! - NVIDIA only: DLSS, DLSS Ray Reconstruction, DLSS frame generation,
//!   Streamline, Reflex and the driver profile ([`nvidia_only`]). On another
//!   card the upscaler and the frame generator fall back to AMD's FSR
//!   (`crate::dlss`, `crate::dlssfg`), whatever the settings say.
//! - Wave size: the console's wave64 compute programs run as they are on a
//!   card whose waves reach 64 lanes (AMD), in 32-lane forms elsewhere
//!   (NVIDIA, Intel). `LARP_HOST_MAX_WAVE=32` asks for the 32-lane forms on
//!   AMD too, for comparing ([`effective_max_wave`]).
//! - AMD only: the translator's switches for AMD's shader compiler
//!   (`larp_shader::emit::set_host_vendor`).
//! - AMD and Intel: the guard around the driver's pipeline compiler is on by
//!   default (`LARP_COMPILER_GUARD`, `crate::pipeline::say_compiler_guard`, #296).
//!
//! Under Wine the card's maker is what vkd3d-proton says, which may hide an
//! NVIDIA card as AMD's: there [`nvidia_only`] lets everything be tried, as
//! before, and the translator's AMD switches stay off.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

pub const NVIDIA: u32 = 0x10DE;
pub const AMD: u32 = 0x1002;
pub const INTEL: u32 = 0x8086;

/// The host card's PCI vendor id; 0 until the device is made or where it
/// cannot be asked.
static VENDOR: AtomicU32 = AtomicU32::new(0);
/// The host card's PCI device id; 0 until the device is made.
static DEVICE: AtomicU32 = AtomicU32::new(0);
/// The line [`at_device`] wrote.
static LINE: OnceLock<String> = OnceLock::new();
/// The host card's own memory, MiB; 0 until the device is made.
static OWN_MB: AtomicU32 = AtomicU32::new(0);

/// The host card's own (dedicated) memory, MiB; 0 until the device is made.
pub fn own_mb() -> u32 {
    OWN_MB.load(std::sync::atomic::Ordering::Relaxed)
}

/// The maker's name for vendor id `id`.
pub fn name(id: u32) -> &'static str {
    match id {
        NVIDIA => "NVIDIA",
        AMD => "AMD",
        INTEL => "Intel",
        0x1414 => "Microsoft (software)",
        0 => "unknown",
        _ => "other",
    }
}

/// The host card's PCI vendor id (0: not known).
pub fn vendor() -> u32 {
    VENDOR.load(Relaxed)
}

/// Ok where NVIDIA's features may be tried: an NVIDIA card, a card not
/// known, or any card under Wine (module comment); else why not.
pub(crate) fn nvidia_only() -> Result<(), String> {
    nvidia_only_for(vendor(), crate::host::on_wine())
}

/// Whether NVIDIA's features may be tried ([`nvidia_only`]), for the settings menu's choices.
pub fn nvidia_features() -> bool {
    nvidia_only().is_ok()
}

/// An NVIDIA card with tensor cores, which DLSS Super Resolution and Ray Reconstruction run on: RTX 20
/// (Turing TU10x) and every later family, by PCI device id (pci-ids, pciutils/pciids): not Pascal and
/// before (under 0x1E00), nor Turing's GTX 16 / MX chips TU116 (0x2180-0x21FF) and TU117
/// (0x1F80-0x1FFF), nor the two GTX cards on TU106 (GTX 1660 SUPER 0x1F09, GTX 1650 0x1F0A).
pub(crate) fn rtx(device: u32) -> bool {
    device >= 0x1e00
        && !(0x1f80..=0x1fff).contains(&device)
        && !(0x2180..=0x21ff).contains(&device)
        && !matches!(device, 0x1f09 | 0x1f0a)
}

/// An NVIDIA RTX 40 (Ada, AD10x) or RTX 50 (Blackwell, GB20x) card: PCI device ids 0x2680 to 0x2FFF
/// (RTX 30, Ampere, ends below 0x2600), the cards DLSS frame generation runs on.
pub(crate) fn ada_or_blackwell(vendor: u32, device: u32) -> bool {
    vendor == NVIDIA && (0x2680..=0x2fff).contains(&device)
}

/// An NVIDIA RTX 40 card (Ada, AD102 to AD107: PCI device ids 0x2680 to 0x28FF; RTX 50's start past them).
pub(crate) fn ada(vendor: u32, device: u32) -> bool {
    vendor == NVIDIA && (0x2680..=0x28ff).contains(&device)
}

/// The host card is an RTX 40 one ([`ada`]), for the settings menu: the cards the layer's own DLSS 3x and
/// 4x unlock (`crate::mfg_unlock`) is for (RTX 50 has them, RTX 20/30 make 2x at most).
pub fn rtx_40_card() -> bool {
    ada(vendor(), DEVICE.load(Relaxed))
}

/// An NVIDIA RTX 20 (Turing) or RTX 30 (Ampere) card: tensor cores ([`rtx`]) without the FP8 paths of
/// RTX 40/50 ([`ada_or_blackwell`]), where DLSS's transformer models cost 3 to 5 times the CNN model
/// (`crate::dlss`'s default preset). Later families (ids past RTX 50's) are not.
pub(crate) fn turing_or_ampere(vendor: u32, device: u32) -> bool {
    vendor == NVIDIA && rtx(device) && device < 0x2680
}

/// The host card's PCI device id (0: not known).
pub(crate) fn device() -> u32 {
    DEVICE.load(Relaxed)
}

/// The host card runs DLSS Super Resolution and Ray Reconstruction (for the settings menu): NGX
/// said so where it is ready, else its device id says so
/// ([`rtx`]); a card whose maker is not known to be NVIDIA where NVIDIA's features are tried
/// ([`nvidia_only`]) too. Not under `LARP_PRETEND_GPU=pascal`.
pub fn dlss_card() -> bool {
    nvidia_only().is_ok()
        && !crate::hostcaps::pretend_pascal()
        && (crate::dlss::ngx().is_some() || vendor() != NVIDIA || rtx(DEVICE.load(Relaxed)))
}

/// The host card runs DLSS frame generation (the layer's own or Skodar's): NGX said so where it
/// answered yes (RTX 40/50, or RTX 20/30 with the MFG Unlocker loaded), or its device id says it is an RTX 40/50 card ([`ada_or_blackwell`]); as
/// [`dlss_card`] for a card not known to be NVIDIA's.
pub fn dlss_fg_card() -> bool {
    nvidia_only().is_ok()
        && !crate::hostcaps::pretend_pascal()
        && (crate::dlss::ngx().is_some_and(|ngx| ngx.fg.is_ok())
            || vendor() != NVIDIA
            || ada_or_blackwell(NVIDIA, DEVICE.load(Relaxed)))
}

/// The host card runs Skodar (DLSS frame generation through Streamline, which checks the card itself):
/// Streamline took it in this run (Skodar chosen at the start), or its device id says it is an RTX 40/50
/// card ([`ada_or_blackwell`]); as [`dlss_fg_card`] for a card not known to be NVIDIA's. Streamline has
/// refused RTX 20/30 cards with the MFG Unlocker loaded too (#247).
pub fn skodar_card() -> bool {
    nvidia_only().is_ok()
        && !crate::hostcaps::pretend_pascal()
        && (crate::skodar::offered().is_ok() || vendor() != NVIDIA || ada_or_blackwell(NVIDIA, DEVICE.load(Relaxed)))
}

fn nvidia_only_for(vendor: u32, wine: bool) -> Result<(), String> {
    if wine || vendor == 0 || vendor == NVIDIA {
        Ok(())
    } else {
        Err(format!("the host card is {}'s, not NVIDIA's", name(vendor)))
    }
}

/// The widest wave the translations are made for: the card's own
/// `WaveLaneCountMax`, or what `LARP_HOST_MAX_WAVE` asks where the card can
/// run it (a power of two within its range; 32 on AMD gives the 32-lane
/// forms NVIDIA and Intel get).
fn effective_max_wave(min: u32, max: u32, asked: Option<&str>) -> u32 {
    asked
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|&w| w.is_power_of_two() && (min..=max).contains(&w))
        .unwrap_or(max)
}

/// The driver's version as its maker shows it: NVIDIA's as `572.42`,
/// others' as Windows' four numbers.
fn driver_text(vendor: u32, umd: u64) -> String {
    let [a, b, c, d] = [48, 32, 16, 0].map(|s| (umd >> s) as u16);
    if vendor == NVIDIA {
        let n = u32::from(c % 10) * 10_000 + u32::from(d);
        format!("{}.{:02}", n / 100, n % 100)
    } else {
        format!("{a}.{b}.{c}.{d}")
    }
}

/// What the layer does differently on a card of `vendor`, for the line.
fn plan(vendor: u32, native_wave64: bool) -> String {
    let nvidia = vendor == NVIDIA || vendor == 0;
    let mut said = vec![if nvidia {
        "upscaler DLSS where the driver has it, else FSR; DLSS-RR, DLSS-FG, Reflex, driver profile where present"
    } else {
        "upscaler and frame generation FSR (DLSS, DLSS-RR, DLSS-FG, Streamline, Reflex, driver profile: NVIDIA only)"
    }];
    said.push(if native_wave64 { "console wave64 compute at wave64" } else { "console wave64 compute in 32-lane forms" });
    if vendor == AMD {
        said.push("AMD shader switches on unless 0 (LARP_LOOP_EXIT, LARP_JOIN_EDGES, LARP_MAD64_CARRY_DWORDS, LARP_I64_COMPARE_DWORDS, LARP_BVH_FENCES, LARP_NO_LIVE_QUADS)");
    }
    said.join("; ")
}

/// Says once, when the host vendor is known, which form the translator gives pixel programs
/// whose killed lanes would go on with their quad, and why: `LARP_NO_LIVE_QUADS`, or its
/// default (on for AMD cards under Windows, #286; off on NVIDIA and Intel). Warns about list
/// entries it could not read.
fn say_no_live_quads() {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::info!("shader translation: {}", larp_shader::emit::no_live_quads_said());
        let unread = larp_shader::emit::no_live_quads_unread();
        if !unread.is_empty() {
            tracing::warn!(
                ?unread,
                "LARP_NO_LIVE_QUADS: entries that are no 16-digit shader hash (nor all); the value is read as unset unless all is in it"
            );
        }
    });
}

/// The host device is made: finds its card's maker and features, tells the
/// translator its vendor and wave size, and says it all in one line (the
/// log, and [`line`] for the start's output).
pub(crate) fn at_device(device: &ID3D12Device) {
    // SAFETY: plain factory and adapter queries.
    let adapter = unsafe {
        CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
            .and_then(|f| f.EnumAdapterByLuid::<IDXGIAdapter1>(device.GetAdapterLuid()))
            .ok()
    };
    // SAFETY: as above.
    let desc = adapter.as_ref().and_then(|a| unsafe { a.GetDesc1() }.ok()).unwrap_or_default();
    // SAFETY: the driver package version (as `host::windows_pipeline_identity` asks it).
    let umd = adapter.as_ref().and_then(|a| unsafe { a.CheckInterfaceSupport(&IDXGIDevice::IID) }.ok()).unwrap_or(0) as u64;
    VENDOR.store(desc.VendorId, Relaxed);
    DEVICE.store(desc.DeviceId, Relaxed);
    larp_shader::emit::set_host_vendor(desc.VendorId);
    // (the f16 narrowing's host form is proven by card and driver: `larp_shader::emit::f16native`)
    larp_shader::emit::set_host_driver(&driver_text(desc.VendorId, umd));
    tracing::info!("translation (fork defaults): {}", larp_shader::emit::fork_translation_line());
    say_no_live_quads();
    // On by default on AMD and Intel (#296): decided and said here, before any pipeline is made.
    crate::pipeline::say_compiler_guard();

    // The features, from the one query of `crate::hostcaps` (less what LARP_PRETEND_GPU hides).
    let caps = crate::hostcaps::of(device);
    let asked = std::env::var("LARP_HOST_MAX_WAVE").ok();
    let wave = effective_max_wave(caps.waves.0, caps.waves.1, asked.as_deref());
    larp_shader::emit::set_host_max_wave(wave);
    // The narrowest wave: where every wave has one size, the retry after a refusal leaves the
    // wave-size pin out (`crate::pipeline::host`).
    larp_shader::emit::set_host_min_wave(caps.waves.0);
    let card = String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_owned();
    let sm = caps.shader_model;
    let line = format!(
        "{} {card} (vendor {:#06x}, device {:#06x}), driver {}; SM {}.{}, waves {}-{} lanes{}, mesh shaders {}, ray \
         tracing tier {}.{}, int64 ops {}, GPU upload heaps (ReBAR) {}, {} MiB own memory; {}",
        name(desc.VendorId),
        desc.VendorId,
        desc.DeviceId,
        driver_text(desc.VendorId, umd),
        sm >> 4,
        sm & 0xf,
        caps.waves.0,
        caps.waves.1,
        if wave == caps.waves.1 { String::new() } else { format!(" (made for {wave}: LARP_HOST_MAX_WAVE)") },
        if caps.mesh { "yes" } else { "no" },
        caps.rt_tier / 10,
        caps.rt_tier % 10,
        if caps.int64 { "yes" } else { "no" },
        if caps.upload_heaps { "yes" } else { "no" },
        {
            OWN_MB.store(u32::try_from(desc.DedicatedVideoMemory >> 20).unwrap_or(u32::MAX), std::sync::atomic::Ordering::Relaxed);
            desc.DedicatedVideoMemory >> 20
        },
        plan(desc.VendorId, wave >= 64),
    );
    let missing = caps.missing();
    let line = if missing.is_empty() {
        format!("{line}; has every device feature the translations use")
    } else {
        format!("{line}; lacks {}", missing.join(", "))
    };
    tracing::info!("host GPU: {line}");
    caps.warn_missing();
    let _ = LINE.set(line);
}

/// The host card's line (module comment), making the host device first;
/// `None` without one.
pub fn line() -> Option<&'static str> {
    crate::host::host()?;
    LINE.get().map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_features_only_on_nvidia_or_unknown_or_wine() {
        assert!(nvidia_only_for(NVIDIA, false).is_ok());
        assert!(nvidia_only_for(0, false).is_ok());
        assert!(nvidia_only_for(AMD, true).is_ok());
        assert_eq!(nvidia_only_for(AMD, false).unwrap_err(), "the host card is AMD's, not NVIDIA's");
        assert!(nvidia_only_for(INTEL, false).is_err());
    }

    #[test]
    fn nvidia_cards_by_device_id() {
        // (device id, tensor cores: DLSS SR/RR, RTX 40/50: DLSS frame generation)
        for (id, sr, fg, card) in [
            (0x1b06, false, false, "GTX 1080 Ti"),
            (0x1f82, false, false, "GTX 1650 (TU117)"),
            (0x1f0a, false, false, "GTX 1650 (TU106)"),
            (0x1f09, false, false, "GTX 1660 SUPER (TU106)"),
            (0x21c4, false, false, "GTX 1660 SUPER"),
            (0x2182, false, false, "GTX 1660 Ti"),
            (0x1f08, true, false, "RTX 2060"),
            (0x1e07, true, false, "RTX 2080 Ti"),
            (0x2503, true, false, "RTX 3060"),
            (0x2206, true, false, "RTX 3080"),
            (0x2204, true, false, "RTX 3090"),
            (0x2482, true, false, "RTX 3070 Ti"),
            (0x2786, true, true, "RTX 4070"),
            (0x2684, true, true, "RTX 4090"),
            (0x2c02, true, true, "RTX 5080"),
            (0x2f58, true, true, "RTX 5070 Ti laptop"),
        ] {
            assert_eq!(rtx(id), sr, "{card} DLSS");
            assert_eq!(ada_or_blackwell(NVIDIA, id), fg, "{card} DLSS frame generation");
            assert_eq!(turing_or_ampere(NVIDIA, id), sr && !fg, "{card} DLSS CNN preset");
        }
        assert!(!ada_or_blackwell(AMD, 0x2c02));
        // RTX 40 alone: AD102 4090, AD104 4070, AD106 4060 Ti, AD107 4060 laptop; not RTX 30 or 50.
        for id in [0x2684, 0x2786, 0x2803, 0x28e0] {
            assert!(ada(NVIDIA, id), "{id:#x}");
        }
        for id in [0x2503, 0x2c02, 0x2f58, 0x2b85] {
            assert!(!ada(NVIDIA, id), "{id:#x}");
        }
        assert!(!ada(AMD, 0x2684));
        assert!(!turing_or_ampere(AMD, 0x2503));
        assert!(!turing_or_ampere(NVIDIA, 0x3000));
    }

    #[test]
    fn the_wave_override_takes_what_the_card_runs() {
        // AMD RDNA: 32..64; NVIDIA 32..32; Intel Arc 8..32 (or 16..32).
        assert_eq!(effective_max_wave(32, 64, None), 64);
        assert_eq!(effective_max_wave(32, 64, Some(" 32 ")), 32);
        assert_eq!(effective_max_wave(32, 32, Some("64")), 32);
        assert_eq!(effective_max_wave(8, 32, Some("16")), 16);
        assert_eq!(effective_max_wave(32, 64, Some("48")), 64);
        assert_eq!(effective_max_wave(32, 64, Some("x")), 64);
    }

    #[test]
    fn driver_versions_read_as_their_maker_shows_them() {
        let umd = |a: u64, b: u64, c: u64, d: u64| a << 48 | b << 32 | c << 16 | d;
        assert_eq!(driver_text(NVIDIA, umd(32, 0, 15, 7242)), "572.42");
        assert_eq!(driver_text(NVIDIA, umd(32, 0, 16, 1742)), "617.42");
        assert_eq!(driver_text(AMD, umd(32, 0, 21025, 1)), "32.0.21025.1");
    }

    #[test]
    fn the_plan_names_the_vendors_paths() {
        assert!(plan(NVIDIA, false).starts_with("upscaler DLSS"));
        assert!(plan(NVIDIA, false).contains("32-lane forms"));
        let amd = plan(AMD, true);
        assert!(amd.contains("FSR") && amd.contains("at wave64") && amd.contains("LARP_LOOP_EXIT"));
        let intel = plan(INTEL, false);
        assert!(intel.contains("NVIDIA only") && !intel.contains("LARP_LOOP_EXIT"));
        assert!(amd.contains("LARP_NO_LIVE_QUADS"));
        assert!(!plan(NVIDIA, false).contains("LARP_NO_LIVE_QUADS") && !intel.contains("LARP_NO_LIVE_QUADS"));
    }
}

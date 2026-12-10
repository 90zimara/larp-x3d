//! Which camera director the title renders through (build 1.0.2.1 only): the gameplay
//! camera, the cinematic camera in a vehicle, or another director (cut-scenes, scripted
//! cameras). Read only; nothing in the title is changed.
//!
//! After DelusionalWizard/Delusion (DelusionFix v1.7.2, 5651802, GPL-3.0-or-later):
//! `larp-src/crates/larp-hle/src/vehicle.rs` `is_cinematic_camera_active`, which compares
//! the dominant rendered director with the gameplay director and two cinematic directors
//! (in a file Delusion ports in part from gamingwithhomie/larp and Darner, TrustNo1, GPL-3.0).
//! Here it is a module of its own: the director as an enum ([`Director`]), read at most once a
//! poll ([`active`]), with the title's state unread on menus, pause, the map and other builds ([`Director::Unknown`]).
//!
//! The globals (RVAs from the preferred base `0x140000000`), Delusion's for this build:
//! - `0x099f_ece8`: the gameplay director (`camGameplayDirector*`; ReVIctory's
//!   `graphics_menu.rs` has the same global for build 1.0.2.1)
//! - `0x098c_1470`, `0x098c_1478`: the cinematic director and a second cinematic director
//! - `0x098c_14e8`: the dominant rendered director (`camInterface::ms_DominantRenderedDirector`)
//!
//! A director's `+0x258` (u32) is its render state (0 rendering, 1 blending in, 2 blending out,
//! 3 not rendering) and `+0x25e` (u8) its paused flag. A cinematic director rendering or
//! blending, not paused, counts as in charge, as in Delusion.
//!
//! `LARP_CAMERA_DIRECTOR=0` turns the read off ([`active`] then says `Unknown`);
//! `LARP_CAMERA_DIRECTOR_LOG=1` logs each change (with the directors' pointers, the first time).
//!
//! Its users: the keymap's situation (`gameinput::mouse::situation`) reads it once a poll. The
//! cinematic camera's prompts there (auto drive on X, speed on LT / RT) are [vehicle]'s keys
//! already (melee / refuel press X, accelerate / brake RT / LT), so no key changes with it yet.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// The gameplay director (`camGameplayDirector*`).
const GAMEPLAY: usize = 0x099f_ece8;
/// The cinematic director (`camCinematicDirector*`).
const CINEMATIC: usize = 0x098c_1470;
/// A second cinematic director.
const CINEMATIC_ALT: usize = 0x098c_1478;
/// `camInterface::ms_DominantRenderedDirector`.
const DOMINANT: usize = 0x098c_14e8;
/// `camBaseDirector::m_RenderState` (u32): below 3 rendering or blending.
const RENDER_STATE_AT: u64 = 0x258;
const NOT_RENDERING: u32 = 3;
/// `camBaseDirector::m_Paused` (u8).
const PAUSED_AT: u64 = 0x25e;

/// The highest global read, for the image-size check.
const LAST_GLOBAL: usize = GAMEPLAY;
/// A director's vtable counts as the title's within this many bytes of its base.
const IMAGE_SPAN: u64 = 0x2000_0000;

/// One read is kept this long: callers in one input poll share it.
const POLL_US: u64 = 4_000;

/// The director the title renders through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Director {
    /// The normal gameplay camera (on foot, aiming, the vehicle's follow camera).
    Gameplay,
    /// The cinematic camera while the player sits in a vehicle (`crate::vehicle::seat_kind`).
    VehicleCinematic,
    /// Another director in charge: a cut-scene, a scripted camera, the cinematic camera on
    /// foot. The value tells them apart: the director's vtable RVA (0 when unread).
    Other(u32),
    /// Not read: another build, switched off, menus, pause, the map, or no director yet.
    Unknown,
}

impl Director {
    fn encode(self) -> u64 {
        match self {
            Self::Unknown => 0,
            Self::Gameplay => 1,
            Self::VehicleCinematic => 2,
            Self::Other(id) => (3 << 32) | u64::from(id),
        }
    }

    fn decode(v: u64) -> Self {
        match v >> 32 {
            3 => Self::Other(v as u32),
            _ => match v {
                1 => Self::Gameplay,
                2 => Self::VehicleCinematic,
                _ => Self::Unknown,
            },
        }
    }
}

/// The image of build 1.0.2.1 when the read is on; 0 otherwise.
static BASE: AtomicUsize = AtomicUsize::new(0);
/// The last read ([`Director::encode`]) and when (µs since start; 0 never).
static LAST: AtomicU64 = AtomicU64::new(0);
static LAST_AT: AtomicU64 = AtomicU64::new(0);

fn now_us() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64 + 1
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// `LARP_CAMERA_DIRECTOR`: on unless `0`, `off`, `false` or `no`.
fn wanted_by(text: Option<&str>) -> bool {
    !matches!(text.map(|t| t.trim().to_ascii_lowercase()).as_deref(), Some("0" | "off" | "false" | "no"))
}

/// The globals are this build's: the image hash is our look hook's build (1.0.2.1), and
/// the image reaches past the last global.
fn for_build(blake3_hex: &str, size_of_image: usize) -> bool {
    blake3_hex == crate::mouselook::BUILD && size_of_image >= LAST_GLOBAL + 8
}

fn logging() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("LARP_CAMERA_DIRECTOR_LOG").is_some_and(|v| v == "1"));
    *ON
}

/// Turns the read on for the image (`blake3_hex`, mapped at `base`, `size_of_image` bytes)
/// when it is build 1.0.2.1 and `LARP_CAMERA_DIRECTOR` is not `0`. Reads nothing yet.
pub fn install(blake3_hex: &str, base: usize, size_of_image: usize) {
    if !wanted_by(std::env::var("LARP_CAMERA_DIRECTOR").ok().as_deref()) {
        tracing::info!("camera director: not read (LARP_CAMERA_DIRECTOR=0)");
        return;
    }
    if !for_build(blake3_hex, size_of_image) {
        tracing::info!("camera director: unknown on this game build (1.0.2.1 only); not read");
        return;
    }
    BASE.store(base, Ordering::Release);
    tracing::info!(log = logging(), "camera director: read once a poll (gameplay, the vehicle's cinematic camera, others)");
}

/// The director in charge, read at most once a poll (4 ms): [`Director::Unknown`] unless
/// installed and in play.
pub fn active() -> Director {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return Director::Unknown;
    }
    let now = now_us();
    let at = LAST_AT.load(Ordering::Relaxed);
    if at != 0 && now.saturating_sub(at) < POLL_US {
        return Director::decode(LAST.load(Ordering::Relaxed));
    }
    let (director, dirs) = if crate::mouselook::menu_or_paused().is_some() {
        (Director::Unknown, None)
    } else {
        // SAFETY: `BASE` is set only for the image of build 1.0.2.1, whose `.data` holds the
        // globals (`for_build`); every director pointer is checked before it is read through.
        let dirs = unsafe { read(base) };
        (classify(&dirs, crate::vehicle::seat_kind().is_some()), Some(dirs))
    };
    LAST_AT.store(now, Ordering::Relaxed);
    let before = Director::decode(LAST.swap(director.encode(), Ordering::Relaxed));
    if before != director {
        if logging() {
            static FIRST: std::sync::Once = std::sync::Once::new();
            if let Some(d) = &dirs {
                FIRST.call_once(|| {
                    tracing::info!(
                        gameplay = format_args!("{:#x}", d.gameplay),
                        cinematic = format_args!("{:#x}", d.cinematic[0].ptr),
                        cinematic_alt = format_args!("{:#x}", d.cinematic[1].ptr),
                        dominant = format_args!("{:#x}", d.dominant),
                        "camera director: the directors"
                    )
                });
            }
            tracing::info!(?before, now = ?director, "camera director: changed");
        } else {
            tracing::debug!(?before, now = ?director, "camera director: changed");
        }
    }
    director
}

/// Not the normal gameplay camera: the vehicle's cinematic camera or another director.
pub fn non_gameplay() -> bool {
    matches!(active(), Director::VehicleCinematic | Director::Other(_))
}

/// A cinematic director as read.
#[derive(Clone, Copy, Debug, Default)]
struct Cinematic {
    ptr: u64,
    /// `m_RenderState`, [`NOT_RENDERING`] when unread.
    render_state: u32,
    paused: bool,
    vtable: u32,
}

/// The directors as read.
#[derive(Clone, Copy, Debug, Default)]
struct Dirs {
    dominant: u64,
    dominant_vtable: u32,
    gameplay: u64,
    cinematic: [Cinematic; 2],
}

/// The director's vtable RVA (from `base`), 0 when it is not the image's.
///
/// # Safety
/// `dir` passed [`ptr_ok`] and is a live director.
unsafe fn vtable_rva(base: usize, dir: u64) -> u32 {
    // SAFETY: the caller's.
    let vt = unsafe { (dir as *const u64).read_unaligned() };
    match vt.checked_sub(base as u64) {
        Some(rva) if rva < IMAGE_SPAN => rva as u32,
        _ => 0,
    }
}

/// # Safety
/// `base` is the image of build 1.0.2.1.
unsafe fn read(base: usize) -> Dirs {
    // SAFETY: the caller's: `.data` globals of the image, then pointer-checked directors
    // (the title's long-lived singletons).
    unsafe {
        let global = |rva: usize| ((base + rva) as *const u64).read_unaligned();
        let cinematic = |ptr: u64| {
            if !ptr_ok(ptr) {
                return Cinematic { ptr, render_state: NOT_RENDERING, ..Cinematic::default() };
            }
            Cinematic {
                ptr,
                render_state: ((ptr + RENDER_STATE_AT) as *const u32).read_unaligned(),
                paused: ((ptr + PAUSED_AT) as *const u8).read() != 0,
                vtable: vtable_rva(base, ptr),
            }
        };
        let dominant = global(DOMINANT);
        Dirs {
            dominant,
            dominant_vtable: if ptr_ok(dominant) { vtable_rva(base, dominant) } else { 0 },
            gameplay: global(GAMEPLAY),
            cinematic: [cinematic(global(CINEMATIC)), cinematic(global(CINEMATIC_ALT))],
        }
    }
}

/// The director in charge from a read, the player `seated` in a vehicle or not. As Delusion's:
/// a cinematic director that is the dominant one, or rendering / blending and not paused,
/// first; else the dominant director when it is not the gameplay one.
fn classify(d: &Dirs, seated: bool) -> Director {
    let in_charge = |c: &Cinematic| ptr_ok(c.ptr) && (c.ptr == d.dominant || (!c.paused && c.render_state < NOT_RENDERING));
    if let Some(c) = d.cinematic.iter().find(|c| in_charge(c)) {
        return if seated { Director::VehicleCinematic } else { Director::Other(c.vtable) };
    }
    if !ptr_ok(d.dominant) || !ptr_ok(d.gameplay) {
        return Director::Unknown;
    }
    if d.dominant == d.gameplay { Director::Gameplay } else { Director::Other(d.dominant_vtable) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: u64 = 0x2000_1000;
    const CIN: u64 = 0x2000_2000;
    const CIN_ALT: u64 = 0x2000_3000;
    const SCRIPTED: u64 = 0x2000_4000;

    fn idle(ptr: u64, vtable: u32) -> Cinematic {
        Cinematic { ptr, render_state: NOT_RENDERING, paused: false, vtable }
    }

    fn dirs(dominant: u64) -> Dirs {
        Dirs {
            dominant,
            dominant_vtable: if dominant == SCRIPTED { 0x0321_0000 } else { 0 },
            gameplay: GAME,
            cinematic: [idle(CIN, 0x0111_0000), idle(CIN_ALT, 0x0222_0000)],
        }
    }

    #[test]
    fn the_gameplay_director_in_charge_is_gameplay() {
        assert_eq!(classify(&dirs(GAME), false), Director::Gameplay);
        assert_eq!(classify(&dirs(GAME), true), Director::Gameplay);
    }

    #[test]
    fn a_cinematic_director_in_a_vehicle_is_the_vehicle_cinematic_camera() {
        // Dominant.
        assert_eq!(classify(&dirs(CIN), true), Director::VehicleCinematic);
        assert_eq!(classify(&dirs(CIN_ALT), true), Director::VehicleCinematic);
        // Blending in while the gameplay director is still the dominant one.
        let mut d = dirs(GAME);
        d.cinematic[1].render_state = 1;
        assert_eq!(classify(&d, true), Director::VehicleCinematic);
        // Paused: not in charge.
        d.cinematic[1].paused = true;
        assert_eq!(classify(&d, true), Director::Gameplay);
        // On foot: another director, told apart by its vtable.
        assert_eq!(classify(&dirs(CIN), false), Director::Other(0x0111_0000));
    }

    #[test]
    fn another_dominant_director_is_other() {
        assert_eq!(classify(&dirs(SCRIPTED), true), Director::Other(0x0321_0000));
        assert_eq!(classify(&dirs(SCRIPTED), false), Director::Other(0x0321_0000));
    }

    #[test]
    fn no_director_yet_is_unknown() {
        assert_eq!(classify(&dirs(0), false), Director::Unknown);
        let mut d = dirs(GAME);
        d.gameplay = 0;
        assert_eq!(classify(&d, false), Director::Unknown);
        // Pointer-shaped only: odd or above user space.
        assert_eq!(classify(&dirs(0x2000_1001), false), Director::Unknown);
        assert_eq!(classify(&dirs(1 << 47), false), Director::Unknown);
        // A null cinematic director is never in charge, whatever its state read.
        let mut d = dirs(GAME);
        d.cinematic[0] = Cinematic { ptr: 0, render_state: 0, paused: false, vtable: 0 };
        assert_eq!(classify(&d, true), Director::Gameplay);
    }

    #[test]
    fn the_cache_keeps_each_director() {
        for d in [Director::Unknown, Director::Gameplay, Director::VehicleCinematic, Director::Other(0), Director::Other(0x0abc_def0), Director::Other(u32::MAX)] {
            assert_eq!(Director::decode(d.encode()), d);
        }
    }

    #[test]
    fn build_1_0_2_1_only() {
        // The address source's build guard (Delusion's `BUILD_1_0_2_1`) is our look hook's build.
        assert!(crate::mouselook::BUILD.starts_with("b99f876b74d4a77f"));
        let size = 0x0b00_0000;
        assert!(for_build(crate::mouselook::BUILD, size));
        assert!(!for_build("b99f876b74d4a77f", size));
        assert!(!for_build(&crate::mouselook::BUILD.replace('b', "c"), size));
        assert!(!for_build("", size));
        // An image too small for the globals.
        assert!(!for_build(crate::mouselook::BUILD, LAST_GLOBAL));
        assert!(for_build(crate::mouselook::BUILD, LAST_GLOBAL + 8));
    }

    #[test]
    fn on_unless_switched_off() {
        assert!(wanted_by(None));
        assert!(wanted_by(Some("1")));
        assert!(wanted_by(Some("")));
        assert!(!wanted_by(Some("0")));
        assert!(!wanted_by(Some(" OFF ")));
        assert!(!wanted_by(Some("no")));
    }

    #[test]
    fn unread_without_the_build() {
        // Never installed in tests: nothing is read.
        assert_eq!(active(), Director::Unknown);
        assert!(!non_gameplay());
    }
}

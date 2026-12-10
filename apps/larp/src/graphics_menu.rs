//! The title's own hidden menus, back (`LARP_GRAPHICS_MENU=1`; off by default, owner 1.3: they show
//! the game's own graphics and dev settings, not for the average player), and the View
//! button's camera cycle (owner, 1.3: "those are 2 separate things"; [`Parts`]): third-person
//! views only, first person in it with `LARP_VIEW_FIRST_PERSON=1`. Ported from
//! ReVIctory by ReTerryDavis (github.com/ReTerryDavis/ReVIctory, GPL-3.0,
//! `crates/victory-loader/src/graphics_menu.rs`, commits 36463abfb and 32ee28981, 2026-12-05).
//!
//! What it does in `game_scarlett_master.exe` 1.0.2.1 (image offsets; every site's bytes are
//! compared before anything is placed, so another build is left alone):
//!
//! 1. **Graphics and Dev settings tabs**: the tab list (+0x23a5590) registers Display but never
//!    Graphics (`0x7a62ca2d`) or Dev (`0xea7b6536`: Sharpness, Autosave, ...). The Display call
//!    (+0x23a5665) also registers those two.
//! 2. **Text fallback**: the text lookup (+0x37580d0) answers a stripped label from English
//!    text of ours when the title's own database has none (the title's always wins).
//! 3. **Hidden settings**: the widget visibility check (+0x23a36d0) shows the 21 First-Person /
//!    secondary control settings (visibility condition 29), titles four untitled Advanced
//!    Graphics switches and hides ten internal fields. ReVIctory also shows the Mouse
//!    Sensitivity sliders (condition 5) and the in-game HDR switch (condition 19): those stay
//!    hidden here, see [`UNLOCKED_CONDITIONS`].
//! 4. **Dev tab, Developer Tools**: one On/Off row, the title's own FPS / CPU / GPU counter
//!    (+0xcac030 its gate, +0xcabe40 its per-frame update, attached and detached live).
//!    ReVIctory's Ultimate Edition row is left out on purpose: it grants paid content, and larp
//!    grants only the add-ons the player owns (`xstore` owned add-ons). Its Enable First Person
//!    row is left out too: larp's first-person switch (F7, the F10 row, `first_person`) is the
//!    one.
//! 5. **The View button's cycle** (+0x42242de, +0x42243d9, +0x4224467): Close, Medium, Far,
//!    Close, on foot and in a vehicle (the hood view is passed over), by default (owner, 1.3:
//!    first person is F7, or holding View on a controller). With `LARP_VIEW_FIRST_PERSON=1`
//!    Close, Medium, Far, First Person, Close (in a vehicle First Person takes the hood view's
//!    place). The metadata flag that turns first person off everywhere is ignored while the cycle
//!    has first person or larp's first person (F7) holds the view, and only then: the game would
//!    throw any first person back out every frame; the title's own short-lived blocks (cutscenes,
//!    ragdoll, cover) are kept. Leaving it is the View button
//!    again. The hood test (+0x510c6b0) answers no while first person is on, and in a vehicle
//!    the first-person camera sits at the driver's head (+0x427e590: seat and hood attach points
//!    replaced by the head bone in the vehicle's space; 32ee28981). Both help F7's first person
//!    too, which uses the same view mode. While F7's first person holds the view, the View button
//!    does not run the title's first-person toggle, and its first press after F7 switched first
//!    person off does not cycle into first person (`larp_hle::firstperson`; a player report on
//!    1.3 RC4).
//!
//! ReVIctory's pause menu Exit Game hook is not ported: larp's own (`larp_hle::exitgame`,
//! `exit_game`) shows the item and also makes it quit the game rather than reload a save.

use std::ffi::c_char;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// Native category / name / title hashes.
const CAT_GRAPHICS: u32 = 0x7a62_ca2d;
const NAME_GRAPHICS: u32 = 0xbc09_8ed9; // joaat_lo("graphics")
const TITLE_GRAPHICS: u32 = 0x9a46_cdb1; // "Graphics"
const CAT_DEV: u32 = 0xea7b_6536; // joaat_lit("Dev")
const NAME_DEV: u32 = 0xa159_0312; // joaat_lo("dev")
const LAYOUT_DEFAULT: u32 = 0xe4df_46d5; // DEFAULT list layout

/// `boolDefault` value conversion of the native On/Off widgets.
const VCR_BOOL_DEFAULT: u32 = 0x471b_54f1;
/// joaat_lit("Toggle"): `settings_list_item_toggle`.
const TYPE_TOGGLE: u32 = 0x21fd_55a2;

/// Label hashes of ours: the untitled Advanced Graphics switches and the Dev tab's rows.
const SYNTH_TITLE_MOTION_BLUR: u32 = 0x7100_0001;
const SYNTH_DESC_MOTION_BLUR: u32 = 0x7100_0002;
const SYNTH_TITLE_SHARPEN_ENABLED: u32 = 0x7100_0003;
const SYNTH_DESC_SHARPEN_ENABLED: u32 = 0x7100_0004;
const SYNTH_TITLE_WATER_SSR: u32 = 0x7100_0005;
const SYNTH_DESC_WATER_SSR: u32 = 0x7100_0006;
const SYNTH_TITLE_VOL_UNCLAMPED: u32 = 0x7100_0007;
const SYNTH_DESC_VOL_UNCLAMPED: u32 = 0x7100_0008;
const SYNTH_TITLE_DEV: u32 = 0x7100_0010;
const SYNTH_SEC_DEV_TOOLS: u32 = 0x7100_0011;
const SYNTH_TITLE_FPS_COUNTER: u32 = 0x7100_0012;
const SYNTH_DESC_FPS_COUNTER: u32 = 0x7100_0013;

/// The View button's input actions, as the view mode update (+0x42240e0) reads them.
const ACTION_VIEW_CYCLE_NEXT: u32 = 0xbd4a_4d8d;
const ACTION_VIEW_CYCLE_ALT: u32 = 0xb363_75c2;

/// The title's view mode for first person (`camViewModeManager + 0x98`; F7 holds the same one).
const FIRST_PERSON: i32 = 2;

/// Visibility conditions (`[enable cond, enable exp, visible cond, visible exp]`, `visible exp`
/// = 1) whose settings are shown. Only 29, the First-Person / secondary controls. Not 5, the
/// Mouse Sensitivity sliders: larp's mouse look adds its own turn (controls.ini [mouse], the
/// launcher, F10) after the title's look input, and whether the title's slider would scale it
/// a second time is not known, so ours is the one. Not 19, the in-game HDR switch: larp's HDR
/// (`hdr`, `LARP_HDR`) sets the swap chain at the start, and the title's switch is not wired to
/// it.
const UNLOCKED_CONDITIONS: &[u8] = &[29];

static FPS_COUNTER_ENABLED: AtomicBool = AtomicBool::new(false);
/// The `persistent_assets/fps_counter` view is attached to the UI's draw layer (main thread).
static FPS_COUNTER_ATTACHED: AtomicBool = AtomicBool::new(false);
/// The last frame's QPC and an 8-frame ring of frame times, fed to the counter's FPS and CPU.
static FPS_LAST_QPC: AtomicU64 = AtomicU64::new(0);
static FPS_RING_IDX: AtomicUsize = AtomicUsize::new(0);
static FPS_RING_DT: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
/// The view mode manager last seen (every gameplay frame).
static LAST_VIEW_MODE_MGR: AtomicUsize = AtomicUsize::new(0);
/// A View press left first person this frame: the cycle then lands on Close.
static FP_JUST_EXITED: AtomicBool = AtomicBool::new(false);
/// First person is in the View cycle (`LARP_VIEW_FIRST_PERSON=1`; [`Parts`]).
static CYCLE_FIRST_PERSON: AtomicBool = AtomicBool::new(false);
static FP_WAS_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Attach modes already logged (one line each).
static FP_LOGGED_MODES: AtomicU32 = AtomicU32::new(0);
/// The on-foot head attach's metadata (`mode == 0`: head bone tag at +0x20, eye offset +0x40).
static FP_HEAD_META_PTR: AtomicUsize = AtomicUsize::new(0);

/// Head metadata for a vehicle frame before any on-foot one was seen: `SKEL_Head` (`0x796e`)
/// at +0x20.
#[repr(C, align(16))]
struct FallbackHeadMeta([u8; 0xc0]);

const fn make_fallback_head_meta() -> FallbackHeadMeta {
    let mut buf = [0u8; 0xc0];
    let bone = 0x796eu32.to_le_bytes();
    buf[0x20] = bone[0];
    buf[0x21] = bone[1];
    buf[0x22] = bone[2];
    buf[0x23] = bone[3];
    FallbackHeadMeta(buf)
}

static FALLBACK_HEAD_META: FallbackHeadMeta = make_fallback_head_meta();

/// The title's functions and globals the hooks use: their image offsets, and in [`ADDR`] their
/// addresses once placed (the tests put fakes there).
mod at {
    pub const REGISTER_TAB: usize = 0;
    pub const COUNT_SECTIONS: usize = 1;
    pub const GET_SECTION: usize = 2;
    pub const GROW_VEC: usize = 3;
    pub const TOGGLE_BASE_CTOR: usize = 4;
    pub const TOGGLE_VT1: usize = 5;
    pub const TOGGLE_VT2: usize = 6;
    pub const COND_ATTR_ID: usize = 7;
    pub const FPS_LOADED_FLAG: usize = 8;
    pub const FPS_LAYER_ID: usize = 9;
    pub const FPS_FRAME_TICKS: usize = 10;
    pub const FPS_WAIT_TICKS: usize = 11;
    pub const FPS_WAIT_START: usize = 12;
    pub const FPS_WAIT_END: usize = 13;
    pub const GET_UI_MGR: usize = 14;
    pub const GET_MOVIE_VIEW: usize = 15;
    pub const ATTACH_MOVIE_VIEW: usize = 16;
    pub const DETACH_MOVIE_VIEW: usize = 17;
    pub const HAS_INPUT_ACTION: usize = 18;
    pub const CYCLE_VIEW_MODE: usize = 19;
    pub const ENFORCE_FP: usize = 20;
    pub const SET_VIEW_MODE: usize = 21;
    pub const FP_HEAD_POS: usize = 22;
    pub const FP_PITCH_OFFSET: usize = 23;
    pub const COUNT: usize = 24;

    pub const RVAS: [usize; COUNT] = [
        0x23a_5790, // register a settings tab
        0x239_e0a0, // sort and count a tab's items
        0x239_e120, // a tab's section by name
        0x22b_e480, // grow an atArray
        0x239_ef50, // settings widget base constructor
        0x61c_5df0, // toggle widget vtable 1
        0x61c_5e20, // toggle widget vtable 2
        0x98c_bba0, // the visibility condition attribute's id
        0x752_80aa, // the fps counter is loaded
        0x688_53f0, // its draw layer id
        0x752_80b0, // its frame ticks [u64; 5]
        0x752_80e0, // its wait ticks [u64; 5]
        0xa21_0d98, // wait start (QPC)
        0xa21_0da0, // wait end (QPC)
        0x114_07a0, // the UI manager
        0x225_9650, // a movie's view
        0x5a3_55b0, // attach a view to a layer
        0x2a8_1960, // detach it
        0x014_c9a0, // an input action is active
        0x422_45c0, // cycle the third-person distance
        0x422_4620, // the view mode's restrictions
        0x571_1080, // set the view mode
        0x427_e850, // first person: the head attach point
        0x427_f050, // first person: the pitch curve
    ];
}

static ADDR: [AtomicUsize; at::COUNT] = [const { AtomicUsize::new(0) }; at::COUNT];

fn addr(i: usize) -> usize {
    ADDR[i].load(Ordering::Acquire)
}

/// The toggle widget's vtables (10 and 14 slots), cloned with our slots in.
const VT0_AT: usize = 0x61c_5f50;
const VT9_AT: usize = 0x61c_5fa0;
const VT0_SLOTS: usize = 10;
const VT9_SLOTS: usize = 14;
static CUSTOM_VT0: [AtomicUsize; VT0_SLOTS] = [const { AtomicUsize::new(0) }; VT0_SLOTS];
static CUSTOM_VT9: [AtomicUsize; VT9_SLOTS] = [const { AtomicUsize::new(0) }; VT9_SLOTS];

/// Case-sensitive joaat member hashes of internal Graphics fields (no title or unbounded) hidden.
const HIDDEN_MEMBER_HASHES: &[u32] = &[
    0x091f_9f90, // video.uiOverlay (no Title)
    0x7c9e_4cac, // video.adapterIndex (unbounded UINT 0..u32::MAX)
    0xe666_7002, // video.outputIndex (unbounded UINT 0..u32::MAX)
    0xf4e9_3d4c, // advancedGraphics.textureStreamingQuality (no Title, 0..0 enum)
    0x0af3_377d, // advancedGraphics.lensFlaresScreenResDivExponent (no Title, unbounded INT)
    0xa8d2_e681, // advancedGraphics.pedMaxTextureQuality (no Title, 0..0 enum)
    0xb449_51e0, // advancedGraphics.pedPropMaxTextureQuality (no Title, 0..0 enum)
    0x6cba_1e7f, // advancedGraphics.imposterQuality (no Title, 0..0 enum)
    0xe63a_6729, // advancedGraphics.waterReflectionResX (no Title, unbounded INT)
    0xe071_5b97, // advancedGraphics.waterReflectionResY (no Title, unbounded INT)
];

/// Untitled `advancedGraphics` switches given titles of ours: (member, title, description).
const SYNTH_TITLED_MEMBERS: &[(u32, u32, u32)] = &[
    (0x7d93_2e4b, SYNTH_TITLE_MOTION_BLUR, SYNTH_DESC_MOTION_BLUR),         // motionBlur
    (0x9f90_65ee, SYNTH_TITLE_SHARPEN_ENABLED, SYNTH_DESC_SHARPEN_ENABLED), // sharpenEnabled
    (0x3140_9a4f, SYNTH_TITLE_WATER_SSR, SYNTH_DESC_WATER_SSR),             // waterReflectionSSR
    (0x8ac8_9895, SYNTH_TITLE_VOL_UNCLAMPED, SYNTH_DESC_VOL_UNCLAMPED),     // volumetricsRaymarchResolutionUnclamped
];

/// The five virtual slots of a `CTextEntry` the title calls (`CText::TryGet` +0x375d280, the
/// fwui text +0xc3f3e0 and its variants +0xc3f6b0).
#[repr(C)]
#[allow(dead_code)] // the title reads the slots
struct FakeTextEntryVtable {
    dtor: extern "system" fn(*const FakeTextEntry),
    get_text: extern "system" fn(*const FakeTextEntry, u8, *mut u8) -> u8,
    get_flag_10: extern "system" fn(*const FakeTextEntry) -> u8,
    get_flag_18: extern "system" fn(*const FakeTextEntry) -> u8,
    get_flag_20: extern "system" fn(*const FakeTextEntry) -> u8,
    get_flag_28: extern "system" fn(*const FakeTextEntry) -> u8,
}

#[repr(C)]
struct FakeTextEntry {
    vtable: &'static FakeTextEntryVtable,
    text: *const c_char,
}

// SAFETY: immutable, pointing at 'static NUL-terminated literals and a 'static vtable.
unsafe impl Sync for FakeTextEntry {}

extern "system" fn fake_dtor(_this: *const FakeTextEntry) {}

extern "system" fn fake_get_text(this: *const FakeTextEntry, _variant: u8, out_buf: *mut u8) -> u8 {
    if this.is_null() || out_buf.is_null() {
        return 0;
    }
    // SAFETY: the title passes a 32-byte result whose `const char*` slot is at +0x18.
    unsafe { out_buf.add(0x18).cast::<*const c_char>().write((*this).text) };
    1
}

extern "system" fn fake_flag_zero(_this: *const FakeTextEntry) -> u8 {
    0
}

static FAKE_VTABLE: FakeTextEntryVtable = FakeTextEntryVtable {
    dtor: fake_dtor,
    get_text: fake_get_text,
    get_flag_10: fake_flag_zero,
    get_flag_18: fake_flag_zero,
    get_flag_20: fake_flag_zero,
    get_flag_28: fake_flag_zero,
};

struct TextItem {
    hash: u32,
    entry: FakeTextEntry,
}

const fn item(hash: u32, text: &'static [u8]) -> TextItem {
    assert!(!text.is_empty() && text[text.len() - 1] == 0, "text must be NUL-terminated");
    TextItem { hash, entry: FakeTextEntry { vtable: &FAKE_VTABLE, text: text.as_ptr().cast() } }
}

/// English labels for the stripped Graphics, Dev and First-Person entries, sorted by hash
/// (ReVIctory's table, less the Mouse rows and the rows not ported).
static TEXT_TABLE: &[TextItem] = &[
    // 0x00..0x0f
    item(0x0026_e7f8, b"Adjusts overall water rendering quality.\0"), // waterQuality desc
    item(0x01f0_6877, b"First Person Vehicle Field of View\0"), // cond 29 FP vehicle FOV
    item(0x0406_ae28, b"Adjusts deep-surface material detail and blending quality.\0"), // deepsurfaceQuality desc
    item(0x053f_8e3b, b"Directional Screen Space Shadows\0"), // directionalScreenSpaceShadowQuality
    item(0x0612_7053, b"Adjusts volumetric lighting quality for fog and clouds.\0"), // volumetricsLightingQuality desc
    item(0x0651_dd7e, b"Adjusts ambient lighting quality and indirect shading detail.\0"), // ambientLightingQuality desc
    item(0x07ba_ef5d, b"Scales overall graphics quality between Performance and Quality.\0"), // graphicsQualityPreset desc
    item(0x0a00_2f12, b"Terrain Shadow Quality\0"), // terrainShadowQuality
    item(0x0b25_dfcf, b"FSR Quality\0"), // fsrQuality
    item(0x0bd3_a384, b"Water Lighting Quality\0"), // waterLightingQuality
    item(0x0bf6_1c5c, b"Resolution Scaling Mode\0"), // scalingMode
    item(0x0e57_fd01, b"Adjusts water surface wave simulation detail.\0"), // waterSurfaceWaveSimQuality desc
    item(0x0f98_6bb4, b"Tessellation\0"), // tessellation
    // 0x10..0x1f
    item(0x104a_c344, b"Adjusts resolution and detail of mirror reflections.\0"), // mirrorQuality desc
    item(0x133d_df31, b"Enables asynchronous compute queues on the GPU.\0"), // asyncComputeEnabled desc
    item(0x1501_c237, b"Ray-Traced Directional Shadows\0"), // rtDirectionalShadows
    item(0x1551_c556, b"Enables first-person camera movement during combat rolls.\0"), // cond 29 combat roll desc
    item(0x17ff_61df, b"Adjusts lighting accuracy on particle effects.\0"), // particleLightingQuality desc
    item(0x1861_e5a6, b"Target Frame Rate\0"), // desiredFPS
    item(0x18ec_72d6, b"Selects the display output.\0"), // outputIndex desc
    item(0x1968_611c, b"First Person Control Scheme\0"), // cond 29 FP control scheme
    item(0x19c1_ad65, b"Anisotropic Filtering\0"), // anisotropicFiltering
    item(0x1a2c_3409, b"Special\0"), // QualityEnum[5]
    item(0x1c34_418e, b"Adjusts real-time global illumination quality.\0"), // globalIlluminationQuality desc
    item(0x1e97_cf85, b"FSR Sharpening\0"), // fsrSharpen
    // 0x20..0x2f
    item(0x207c_42a3, b"Automatically levels the first-person camera while moving.\0"), // cond 29 auto-level desc
    item(0x21ea_1218, b"Alpha Transmission\0"), // alphaTransmission
    item(0x2282_abf1, b"Grass Shadows\0"), // shadowGrassShadows
    item(0x2468_2e0b, b"Enables geometric tessellation on trees.\0"), // treeTessellationEnabled desc
    item(0x24cb_1f6c, b"Water Reflection Quality\0"), // waterReflectionQuality
    item(0x24e6_fd43, b"Ray-Traced Local Shadows\0"), // rtLocalShadows
    item(0x28a4_3c76, b"Video\0"), // Section: Video
    item(0x29c3_9892, b"Enables extended long shadows during sunrise and sunset.\0"), // shadowLongShadows desc
    item(0x29cb_2e71, b"Damage Models\0"), // damageModelsEnabled
    item(0x2aa5_adda, b"Grass LOD Scale\0"), // grassLod
    item(0x2e08_b6ee, b"Selects fullscreen display resolution.\0"), // resolutionFullscreen desc
    item(0x2fe9_195e, b"Adjusts local light shadow map resolution and quality.\0"), // localShadowQuality desc
    // 0x30..0x3f
    item(0x328d_c9f4, b"BVH Quality\0"), // bvhQuality
    item(0x32ac_bb73, b"Deep Surface Quality\0"), // deepsurfaceQuality
    item(0x33b7_0478, b"Enables head bobbing motion while moving in first person.\0"), // cond 29 head bob desc
    item(0x3591_e44e, b"Adjusts volumetric fog, clouds, and atmosphere quality.\0"), // volumetricsQuality desc
    item(0x3a79_f82a, b"Scales geometry level-of-detail distance across the world.\0"), // lodScale desc
    item(0x3df5_6743, b"Water Refraction Quality\0"), // waterRefractionQuality
    item(0x3e8c_994e, b"Hair Quality\0"), // hairQuality
    item(0x3f5a_ef60, b"First Person Head Bobbing\0"), // cond 29 FP head bob
    item(0x3fd4_5547, b"Lighting Quality\0"), // lightingQuality
    // 0x40..0x4f
    item(0x41f7_2f8c, b"Enables shadows cast onto and by particle effects.\0"), // shadowParticleShadows desc
    item(0x4228_4d54, b"Keeps the camera in first person while ragdolling.\0"), // cond 29 ragdoll desc
    item(0x4399_8925, b"Triple Buffering\0"), // tripleBuffered
    item(0x479c_9364, b"Vehicle LOD Bias\0"), // vehicleLodBias
    item(0x4823_f6ea, b"Adjusts the on-foot field of view in first person.\0"), // cond 29 FP on-foot FOV desc
    item(0x4b91_c0f1, b"Water Wave Simulation\0"), // waterSurfaceWaveSimQuality
    item(0x4c71_6b1d, b"Adjusts overall direct and dynamic lighting quality.\0"), // lightingQuality desc
    item(0x4cad_0abe, b"Adjusts physics simulation accuracy for strand hair.\0"), // hairSimulationQuality desc
    item(0x4cc0_bc67, b"Adjusts vehicle level-of-detail switching distance.\0"), // vehicleLodBias desc
    item(0x4d02_1b51, b"Particle Lighting Quality\0"), // particleLightingQuality
    item(0x4d14_a412, b"Adjusts planar and screen-space water reflection quality.\0"), // waterReflectionQuality desc
    item(0x4e4c_6a04, b"Adjusts skin and translucent material subsurface scattering quality.\0"), // subsurfaceScatterQuality desc
    // 0x50..0x5f
    item(0x50a5_e9c8, b"Ultra\0"), // QualityEnum[3]
    item(0x51b0_58b3, b"Output Monitor\0"), // outputIndex
    item(0x544b_440f, b"Particle Quality\0"), // particleQuality
    item(0x56b9_4203, b"First Person Auto-Center Delay\0"), // cond 29 FP auto-center
    item(0x588b_587f, b"Global Illumination Quality\0"), // globalIlluminationQuality
    item(0x58c6_a7b7, b"Adjusts parallax occlusion mapping detail on surfaces.\0"), // POMQuality desc
    item(0x5c7b_b3e9, b"Adjusts character strand hair rendering quality.\0"), // hairQuality desc
    item(0x5c98_9df7, b"Medium\0"), // QualityEnum[1]
    // 0x60..0x6f
    item(0x601b_87d8, b"Parallax Occlusion Mapping\0"), // POMQuality
    item(0x64b6_7320, b"Adjusts screen-space directional contact shadow detail.\0"), // directionalScreenSpaceShadowQuality desc
    item(0x6834_d987, b"Particle Shadows\0"), // shadowParticleShadows
    item(0x6896_de76, b"Ambient Lighting Quality\0"), // ambientLightingQuality
    item(0x690e_11f7, b"Synchronizes frame presentation with display refresh.\0"), // vSync desc
    item(0x6aba_c474, b"Adjusts terrain geometry and surface shading detail.\0"), // terrainQuality desc
    item(0x6bf1_43e4, b"Refresh Rate\0"), // refreshRate
    // 0x70..0x7f
    item(0x70a9_f115, b"Adjusts water lighting and scattering detail.\0"), // waterLightingQuality desc
    SYNTH_ITEM_71000001,
    SYNTH_ITEM_71000002,
    SYNTH_ITEM_71000003,
    SYNTH_ITEM_71000004,
    SYNTH_ITEM_71000005,
    SYNTH_ITEM_71000006,
    SYNTH_ITEM_71000007,
    SYNTH_ITEM_71000008,
    SYNTH_ITEM_71000010,
    SYNTH_ITEM_71000011,
    SYNTH_ITEM_71000012,
    SYNTH_ITEM_71000013,
    item(0x713d_c7eb, b"Adjusts sun and moon directional shadow cascade resolution.\0"), // directionalShadowQuality desc
    item(0x727f_c65c, b"Graphics Quality Preset\0"), // graphicsQualityPreset
    item(0x73c2_58a0, b"Soft Shadows\0"), // shadowSoftShadows
    item(0x7444_526c, b"Adjusts distant world heightfield shadow quality.\0"), // worldHeightShadowQuality desc
    item(0x75c7_0485, b"Scattering Volume Quality\0"), // scatteringVolumeQuality
    item(0x75f8_0ed6, b"Adjusts GPU memory budget allocated to strand hair.\0"), // hairGpuMemoryBudget desc
    item(0x78f7_6acc, b"Texture Quality\0"), // textureQuality
    item(0x7913_3599, b"First Person Ragdoll\0"), // cond 29 FP ragdoll
    item(0x79fb_2767, b"Fur Quality\0"), // furDisplayQuality
    item(0x7cc2_c84b, b"Controls first-person camera behavior while swimming underwater.\0"), // cond 29 underwater desc
    item(0x7eb7_28dd, b"Ray-Traced LOD Light Shadows\0"), // rtLODLightShadows
    // 0x80..0x8f
    item(0x82cb_a269, b"Local Shadow Quality\0"), // localShadowQuality
    item(0x8916_3eb1, b"Directional Shadow Quality\0"), // directionalShadowQuality
    item(0x893e_9ed3, b"Volumetrics Quality\0"), // volumetricsQuality
    item(0x8956_da84, b"Adjusts geometric tessellation detail on water surfaces.\0"), // waterTessellationQuality desc
    item(0x8a44_6cc3, b"Volumetrics Raymarch Quality\0"), // volumetricsRaymarchQuality
    item(0x8d01_bf56, b"Enables MSAA smoothing on the in-game map.\0"), // mapMSAA desc
    item(0x8df8_8222, b"Hair Simulation Quality\0"), // hairSimulationQuality
    item(0x8ef0_e277, b"Ray-Traced Dynamic Shadows\0"), // rtDynamicShadows
    // 0x90..0x9f
    item(0x9016_bdb5, b"Adjusts temporal anti-aliasing quality.\0"), // taa desc
    item(0x949a_6d1e, b"Temporal Anti-Aliasing (TAA)\0"), // taa
    item(0x965f_44b5, b"Adjusts particle density and rendering quality.\0"), // particleQuality desc
    item(0x975c_4ddd, b"Selects fullscreen display refresh rate.\0"), // refreshRate desc
    item(0x9781_55a1, b"Map MSAA\0"), // mapMSAA
    item(0x9a2d_44bb, b"First Person Auto-Level Camera\0"), // cond 29 FP auto-level
    item(0x9a46_cdb1, b"Graphics\0"), // Tab & Section: Graphics
    item(0x9c1c_c48d, b"High\0"), // QualityEnum[2]
    item(0x9c47_ea42, b"Terrain Quality\0"), // terrainQuality
    item(0x9d5c_3548, b"Enables colored shadow tinting through semi-transparent surfaces.\0"), // shadowAlphaTintedShadows desc
    item(0x9e79_b35c, b"Adjusts surface geometric tessellation detail.\0"), // tessellation desc
    item(0x9fc8_6f40, b"Sharpen Intensity\0"), // sharpenIntensity
    // 0xa0..0xaf
    item(0xa0c6_63f9, b"Adjusts the aiming response curve for camera input.\0"), // cond 29 aim response curve desc
    item(0xa16c_8c72, b"Enables detailed mesh deformation and damage models.\0"), // damageModelsEnabled desc
    item(0xa178_3cb0, b"Tree Tessellation\0"), // treeTessellationEnabled
    item(0xa7f0_9a54, b"Adjusts water physics simulation complexity.\0"), // waterSimulationQuality desc
    item(0xaa79_3d00, b"Adjusts shadow quality for alpha-tested foliage and decals.\0"), // shadowAlphaShadowQuality desc
    item(0xaadb_87cf, b"Volumetrics Lighting Quality\0"), // volumetricsLightingQuality
    item(0xac7d_ca88, b"World Height Shadow Quality\0"), // worldHeightShadowQuality
    item(0xaf06_fc15, b"Adjusts shadow casting quality for grass and ground foliage.\0"), // shadowGrassShadows desc
    // 0xb0..0xbf
    item(0xb287_b54a, b"Fullscreen Resolution\0"), // resolutionFullscreen
    item(0xb520_3db4, b"Adjusts shadow edge softening and penumbra quality.\0"), // shadowSoftShadows desc
    item(0xb95f_c799, b"LOD Scale\0"), // lodScale
    item(0xb96b_da6d, b"Mirror Quality\0"), // mirrorQuality
    item(0xba2b_2657, b"Tree Quality\0"), // treeQuality
    item(0xbc82_3ad0, b"Adjusts anisotropic texture filtering level.\0"), // anisotropicFiltering desc
    item(0xbed6_0833, b"Adjusts animal and clothing fur rendering detail.\0"), // furDisplayQuality desc
    // 0xc0..0xcf
    item(0xc01f_7b03, b"Adjusts the vehicle field of view in first person.\0"), // cond 29 FP vehicle FOV desc
    item(0xc43d_3b9f, b"Water Quality\0"), // waterQuality
    item(0xc463_1129, b"Selects internal render resolution scaling ratio.\0"), // scalingMode desc
    item(0xc527_c1e7, b"Decal Quality\0"), // decalQuality
    item(0xc750_6fee, b"Custom\0"), // QualityEnum[4]
    item(0xc7a6_d2dd, b"First Person Combat Roll\0"), // cond 29 FP combat roll
    item(0xca83_aa05, b"Water Tessellation Quality\0"), // waterTessellationQuality
    item(0xcb87_dff1, b"Adjusts ray-tracing BVH acceleration structure detail.\0"), // bvhQuality desc
    item(0xcd67_6af6, b"Reflection Quality\0"), // reflectionQuality
    item(0xcf76_9761, b"Adjusts underwater light refraction detail.\0"), // waterRefractionQuality desc
    // 0xd0..0xdf
    item(0xd06f_3e3c, b"Enables triple-buffered frame presentation.\0"), // tripleBuffered desc
    item(0xd196_8c6c, b"Adjusts atmospheric scattering volume resolution.\0"), // scatteringVolumeQuality desc
    item(0xd1cc_b6de, b"Async Compute\0"), // asyncComputeEnabled
    item(0xd4f7_38df, b"Low\0"), // QualityEnum[0]
    item(0xd562_56b3, b"Selects the graphics adapter.\0"), // adapterIndex desc
    item(0xd5c4_a187, b"Water Simulation Quality\0"), // waterSimulationQuality
    item(0xd683_24f2, b"Adjusts volumetric raymarching sample quality.\0"), // volumetricsRaymarchQuality desc
    item(0xd822_7d6b, b"Adjusts post-process image sharpening strength.\0"), // sharpenIntensity desc
    item(0xd933_1a9f, b"Sets the target frame rate for dynamic resolution scaling.\0"), // desiredFPS desc
    item(0xd95a_c7f9, b"First Person On-Foot Field of View\0"), // cond 29 FP on-foot FOV
    item(0xda15_102a, b"Selects AMD FidelityFX Super Resolution quality preset.\0"), // fsrQuality desc
    item(0xdb35_8169, b"Adjusts terrain self-shadowing quality.\0"), // terrainShadowQuality desc
    item(0xdbb5_0da8, b"Adjusts world decal density and fade distance.\0"), // decalQuality desc
    // 0xe0..0xef
    item(0xe017_741f, b"Switches to third-person view while taking cover in first person.\0"), // cond 29 FP cover desc
    item(0xe0b5_f504, b"Alpha Shadow Quality\0"), // shadowAlphaShadowQuality
    item(0xe0fd_16f8, b"Long Shadows\0"), // shadowLongShadows
    item(0xe195_934b, b"Advanced Graphics\0"), // Section: Advanced Graphics
    item(0xe2fa_d124, b"Adjusts how quickly the first-person camera auto-centers.\0"), // cond 29 auto-center desc
    item(0xe79c_3f8f, b"Alpha-Tinted Shadows\0"), // shadowAlphaTintedShadows
    item(0xe8f5_471e, b"Adjusts environment and ray-traced reflection quality.\0"), // reflectionQuality desc
    item(0xee79_4b6c, b"Scales grass drawing distance and density.\0"), // grassLod desc
    item(0xefd8_009a, b"First Person Third-Person Cover\0"), // cond 29 FP third-person cover
    // 0xf0..0xff
    item(0xf3ad_0f6f, b"Adjusts texture resolution and streaming detail.\0"), // textureQuality desc
    item(0xf45e_fb84, b"Adjusts FSR contrast-adaptive sharpening strength.\0"), // fsrSharpen desc
    item(0xf77d_32f9, b"Hair GPU Memory Budget\0"), // hairGpuMemoryBudget
    item(0xfa0f_3db5, b"Subsurface Scattering\0"), // subsurfaceScatterQuality
    item(0xfb0e_70c2, b"VSync\0"), // vSync
    item(0xff7f_05de, b"Graphics Adapter\0"), // adapterIndex
    item(0xffeb_863e, b"Adjusts tree foliage density and rendering quality.\0"), // treeQuality desc
];

const SYNTH_ITEM_71000001: TextItem = item(SYNTH_TITLE_MOTION_BLUR, b"Motion Blur\0");
const SYNTH_ITEM_71000002: TextItem = item(SYNTH_DESC_MOTION_BLUR, b"Enables camera and object motion blur.\0");
const SYNTH_ITEM_71000003: TextItem = item(SYNTH_TITLE_SHARPEN_ENABLED, b"Image Sharpening\0");
const SYNTH_ITEM_71000004: TextItem = item(SYNTH_DESC_SHARPEN_ENABLED, b"Enables post-process image sharpening.\0");
const SYNTH_ITEM_71000005: TextItem = item(SYNTH_TITLE_WATER_SSR, b"Water Screen-Space Reflections\0");
const SYNTH_ITEM_71000006: TextItem = item(SYNTH_DESC_WATER_SSR, b"Enables screen-space reflections on water surfaces.\0");
const SYNTH_ITEM_71000007: TextItem = item(SYNTH_TITLE_VOL_UNCLAMPED, b"Unclamped Volumetrics Resolution\0");
const SYNTH_ITEM_71000008: TextItem =
    item(SYNTH_DESC_VOL_UNCLAMPED, b"Allows volumetric raymarching resolution to scale unclamped.\0");
const SYNTH_ITEM_71000010: TextItem = item(SYNTH_TITLE_DEV, b"Dev\0");
const SYNTH_ITEM_71000011: TextItem = item(SYNTH_SEC_DEV_TOOLS, b"Developer Tools\0");
const SYNTH_ITEM_71000012: TextItem = item(SYNTH_TITLE_FPS_COUNTER, b"FPS / CPU / GPU Counter\0");
const SYNTH_ITEM_71000013: TextItem =
    item(SYNTH_DESC_FPS_COUNTER, b"Displays the game's own FPS, CPU and GPU counter over the picture.\0");

/// Our text entry for label `hash`, or null.
extern "system" fn text_entry_fallback(hash: u32) -> *const u8 {
    match TEXT_TABLE.binary_search_by_key(&hash, |it| it.hash) {
        Ok(idx) => std::ptr::from_ref(&TEXT_TABLE[idx].entry).cast(),
        Err(_) => std::ptr::null(),
    }
}

/// A native On/Off settings widget (the title's layout, bytes 0x00..0x55), allocated by us.
#[repr(C, align(16))]
struct CustomToggleWidget([u8; 0x70]);

extern "system" fn custom_toggle_dtor_vt0(this: *mut u8, delete_flag: i32) -> *mut u8 {
    if !this.is_null() && delete_flag != 0 {
        // SAFETY: made by `Box::into_raw` in [`make_custom_toggle`].
        drop(unsafe { Box::from_raw(this.cast::<CustomToggleWidget>()) });
    }
    this
}

extern "system" fn custom_toggle_dtor_vt9(this_plus_48: *mut u8, delete_flag: i32) -> *mut u8 {
    if this_plus_48.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: vtable 9 lives at +0x48 of the widget.
    custom_toggle_dtor_vt0(unsafe { this_plus_48.sub(0x48) }, delete_flag)
}

extern "system" fn custom_toggle_is_visible(this: *mut u8) -> u32 {
    if !this.is_null() {
        // SAFETY: +0x38 is the widget's visibility state (0 visible and enabled).
        unsafe { this.add(0x38).write(0) };
    }
    1
}

extern "system" fn custom_toggle_on_changed(this_plus_48: *mut u8, _a2: usize, _a3: usize, val_ptr: *const u8) {
    // SAFETY: vtable 9 at +0x48, the bool value at +0x54 (`this_plus_48 + 0x0c`).
    if this_plus_48.is_null() || val_ptr != unsafe { this_plus_48.add(0x0c) } {
        return;
    }
    // SAFETY: as above.
    let enabled = unsafe { *val_ptr } != 0;
    FPS_COUNTER_ENABLED.store(enabled, Ordering::Release);
    tracing::info!("native menus: the game's FPS / CPU / GPU counter {}", if enabled { "on" } else { "off" });
}

/// A native On/Off widget (`TYPE_TOGGLE`) with our vtables.
///
/// # Safety
/// [`ADDR`] and the cloned vtables are set ([`install`]).
unsafe fn make_custom_toggle(title_hash: u32, desc_hash: u32, initial: bool) -> *mut u8 {
    type BaseCtor = unsafe extern "system" fn(*mut u8, *const u32, u32, u32, u32, u8, u8, u8, u8, u32);
    let ctor = addr(at::TOGGLE_BASE_CTOR);
    if ctor == 0 {
        return std::ptr::null_mut();
    }
    let ptr = Box::into_raw(Box::new(CustomToggleWidget([0; 0x70]))).cast::<u8>();
    // SAFETY: a fresh zeroed widget; the title's base constructor with the toggle template, then
    // our vtables and value, then slots 7 and 8 as the title's Account rows are set up.
    unsafe {
        let ctor: BaseCtor = std::mem::transmute(ctor);
        let template_id = TYPE_TOGGLE;
        ctor(ptr, &template_id, title_hash, desc_hash, 0, 0, 0, 0, 0, 0);
        ptr.cast::<usize>().write(CUSTOM_VT0.as_ptr() as usize);
        ptr.add(0x08).cast::<usize>().write(addr(at::TOGGLE_VT1));
        ptr.add(0x10).cast::<usize>().write(addr(at::TOGGLE_VT2));
        ptr.add(0x48).cast::<usize>().write(CUSTOM_VT9.as_ptr() as usize);
        ptr.add(0x50).cast::<u32>().write(VCR_BOOL_DEFAULT);
        ptr.add(0x54).write(u8::from(initial));
        let slot7 = CUSTOM_VT0[7].load(Ordering::Acquire);
        if slot7 != 0 {
            std::mem::transmute::<usize, unsafe extern "system" fn(*mut u8)>(slot7)(ptr);
        }
        let slot8 = CUSTOM_VT0[8].load(Ordering::Acquire);
        if slot8 != 0 {
            std::mem::transmute::<usize, unsafe extern "system" fn(*mut u8) -> u32>(slot8)(ptr);
        }
    }
    ptr
}

/// Appends `widget` to a section's `atArray<Widget*>` (`[cap, len, ptr]`), grown when full.
///
/// # Safety
/// `section` is a settings section from the title's section lookup.
unsafe fn push_section_widget(section: *mut u8, widget: *mut u8) {
    type GrowVec = unsafe extern "system" fn(*mut u8, u32);
    if section.is_null() || widget.is_null() {
        return;
    }
    // SAFETY: `{ cap: u32, len: u32, ptr: *mut *mut u8 }`, as the tab builder (+0x239d470) uses it.
    unsafe {
        let cap = section.cast::<u32>().read();
        let mut len = section.add(4).cast::<u32>().read();
        if len == cap {
            let grow = addr(at::GROW_VEC);
            if grow == 0 {
                return;
            }
            std::mem::transmute::<usize, GrowVec>(grow)(section, len.saturating_add((len >> 1).max(1)));
            len = section.add(4).cast::<u32>().read();
        }
        section.add(4).cast::<u32>().write(len + 1);
        let data = section.add(8).cast::<*mut *mut u8>().read();
        if !data.is_null() {
            data.add(len as usize).write(widget);
        }
    }
}

/// In place of the tab builder's call of "sort and count" (+0x239d631): building the Dev tab,
/// the Developer Tools section and its counter row go in first.
unsafe extern "system" fn dev_tab_populate_and_count(this: *mut u8, out_count: *mut i32) -> i32 {
    type CountSections = unsafe extern "system" fn(*mut u8, *mut i32) -> i32;
    type GetSection = unsafe extern "system" fn(*mut u8, *const [u32; 2]) -> *mut u8;
    // SAFETY: `this + 0x22c` holds the tab being built; the title's own functions after.
    unsafe {
        if !this.is_null() && this.add(0x22c).cast::<u32>().read() == CAT_DEV && addr(at::GET_SECTION) != 0 {
            let get_section: GetSection = std::mem::transmute(addr(at::GET_SECTION));
            let section = get_section(this, &[SYNTH_SEC_DEV_TOOLS, 0]);
            if !section.is_null() {
                let w = make_custom_toggle(SYNTH_TITLE_FPS_COUNTER, SYNTH_DESC_FPS_COUNTER, FPS_COUNTER_ENABLED.load(Ordering::Acquire));
                push_section_widget(section, w);
            }
        }
        std::mem::transmute::<usize, CountSections>(addr(at::COUNT_SECTIONS))(this, out_count)
    }
}

/// In place of the counter's gate (+0xcac030, a tunable that is off on this build).
extern "system" fn fps_counter_gate() -> u8 {
    u8::from(FPS_COUNTER_ENABLED.load(Ordering::Acquire))
}

/// Before the counter's per-frame update (+0xcabe40) on the main thread: 1 runs it, 0 skips it.
/// Switched on, the counter's view is attached (or loaded by the update itself), and the frame
/// and CPU ticks it shows are fed (the title's recorder leaves them stale on PC); switched off,
/// the view is detached.
///
/// # Safety
/// `fps_mgr` is the counter's singleton.
unsafe fn fps_counter_pre_update(fps_mgr: *mut u8) -> u8 {
    type GetUiMgr = unsafe extern "system" fn() -> *mut u8;
    type GetMovieView = unsafe extern "system" fn(*mut u8) -> *mut u8;
    type LayerOp = unsafe extern "system" fn(*mut u8, *const u32, *mut u8);

    let enabled = FPS_COUNTER_ENABLED.load(Ordering::Acquire);
    let attached = FPS_COUNTER_ATTACHED.load(Ordering::Acquire);
    let loaded = addr(at::FPS_LOADED_FLAG) as *const u8;
    // SAFETY: the flag in the mapped image.
    let already_loaded = !loaded.is_null() && unsafe { *loaded != 0 };
    // The UI manager, the counter's view and its layer id, or nulls.
    let view = || -> Option<(*mut u8, *mut u8, *const u32)> {
        let layer = addr(at::FPS_LAYER_ID) as *const u32;
        if fps_mgr.is_null() || addr(at::GET_UI_MGR) == 0 || addr(at::GET_MOVIE_VIEW) == 0 || layer.is_null() {
            return None;
        }
        // SAFETY: `*(fps_mgr + 8)` is the streamed counter's handle, its movie at +8.
        unsafe {
            let handle = fps_mgr.add(8).cast::<*mut u8>().read();
            let inner = if handle.is_null() { std::ptr::null_mut() } else { handle.add(8).cast::<*mut u8>().read() };
            if inner.is_null() {
                return None;
            }
            let ui = std::mem::transmute::<usize, GetUiMgr>(addr(at::GET_UI_MGR))();
            let mv = std::mem::transmute::<usize, GetMovieView>(addr(at::GET_MOVIE_VIEW))(inner);
            (!ui.is_null() && !mv.is_null()).then_some((ui, mv, layer))
        }
    };
    if !enabled {
        FPS_LAST_QPC.store(0, Ordering::Relaxed);
        if attached {
            if already_loaded && addr(at::DETACH_MOVIE_VIEW) != 0
                && let Some((ui, mv, layer)) = view()
            {
                // SAFETY: the title's detach, with its UI manager, layer and view.
                unsafe { std::mem::transmute::<usize, LayerOp>(addr(at::DETACH_MOVIE_VIEW))(ui, layer, mv) };
            }
            FPS_COUNTER_ATTACHED.store(false, Ordering::Release);
        }
        return 0;
    }
    if !attached {
        // Not loaded yet: the update loads and attaches it itself.
        if already_loaded && addr(at::ATTACH_MOVIE_VIEW) != 0
            && let Some((ui, mv, layer)) = view()
        {
            // SAFETY: the title's attach, as above.
            unsafe { std::mem::transmute::<usize, LayerOp>(addr(at::ATTACH_MOVIE_VIEW))(ui, layer, mv) };
        }
        FPS_COUNTER_ATTACHED.store(true, Ordering::Release);
    }
    let mut now = 0i64;
    // SAFETY: writes `now`.
    unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut now) };
    let now = now.max(0) as u64;
    let prev = FPS_LAST_QPC.swap(now, Ordering::Relaxed);
    if prev != 0 && now > prev {
        let dt = now - prev;
        FPS_RING_DT[FPS_RING_IDX.fetch_add(1, Ordering::Relaxed) & 7].store(dt, Ordering::Relaxed);
        let (sum, n) = FPS_RING_DT.iter().map(|e| e.load(Ordering::Relaxed)).filter(|&v| v != 0).fold((0u64, 0u64), |(s, n), v| (s.saturating_add(v), n + 1));
        let avg = sum.checked_div(n).unwrap_or(dt);
        let (ws, we) = (addr(at::FPS_WAIT_START) as *const u64, addr(at::FPS_WAIT_END) as *const u64);
        let wait = if ws.is_null() || we.is_null() {
            0
        } else {
            // SAFETY: two u64 globals in the mapped image.
            let (ws, we) = unsafe { (*ws, *we) };
            we.checked_sub(ws).filter(|&w| w < avg).unwrap_or(0)
        };
        let (frames, waits) = (addr(at::FPS_FRAME_TICKS) as *mut u64, addr(at::FPS_WAIT_TICKS) as *mut u64);
        if !frames.is_null() && !waits.is_null() {
            for i in 0..5 {
                // SAFETY: two [u64; 5] globals in the mapped image.
                unsafe {
                    frames.add(i).write(avg);
                    waits.add(i).write(wait);
                }
            }
        }
    }
    1
}

/// `LARP_FIRST_PERSON_LOG=1`: the view mode manager's fields around the mode, seen at `from`
/// (`larp_hle::firstperson::look`).
///
/// # Safety
/// `mgr` is null or the title's view mode manager.
unsafe fn fp_look(mgr: *const u8, from: &'static str) {
    if !mgr.is_null() {
        // SAFETY: the manager's fields up to +0xe7 are the update's own; the look reads +0x80..+0xf0.
        unsafe { larp_hle::firstperson::look(mgr.add(0x98).cast(), 0x98, from, 0) };
    }
}

/// In place of the view mode update's "is ToggleFirstPerson pressed" (+0x42242de): the title's
/// own answer, and also yes for the View button while in first person (leaving it). Not while
/// larp's first person (F7) holds the view: the camera selector would hold it again at once, and
/// the title's toggle would be left in first person's state. A View press is told to
/// `larp_hle::firstperson` (the first after F7 switched it off is kept out of first person).
///
/// # Safety
/// `(count, arr)` are the active inputs the title passes.
unsafe extern "system" fn fp_toggle_input_check(count: u32, arr: *const *const u8, action_hash: u32) -> u8 {
    type HasInputAction = unsafe extern "system" fn(u32, *const *const u8, u32) -> u8;
    // SAFETY: the title's lookup with its own arguments; the manager last seen.
    unsafe {
        let has_action: HasInputAction = std::mem::transmute(addr(at::HAS_INPUT_ACTION));
        let mgr = LAST_VIEW_MODE_MGR.load(Ordering::Acquire) as *const u8;
        fp_look(mgr, "the view mode update (its first-person toggle check)");
        if has_action(count, arr, action_hash) != 0 {
            return 1;
        }
        let view = has_action(count, arr, ACTION_VIEW_CYCLE_NEXT) != 0 || has_action(count, arr, ACTION_VIEW_CYCLE_ALT) != 0;
        if !view {
            return 0;
        }
        larp_hle::firstperson::native_view_press();
        if !mgr.is_null() && mgr.add(0x98).cast::<i32>().read() == FIRST_PERSON {
            if larp_hle::firstperson::holding() {
                if larp_hle::firstperson::log_on() {
                    tracing::info!("first person log: the View button in larp's first person: the game's toggle not run");
                }
                return 0;
            }
            FP_JUST_EXITED.store(true, Ordering::Release);
            return 1;
        }
    }
    0
}

/// In place of the third-person distance cycle (+0x42243d9; Close, Medium, Far, and in a
/// vehicle Hood): just out of first person it lands on Close; when the cycle wraps (or reaches
/// Hood) first person comes next, unless the title's own blocks (`+0xd3`, `+0xde`, `+0xd6` with
/// `+0xa8`) hold it off.
///
/// # Safety
/// `mgr` is the title's view mode manager.
unsafe extern "system" fn fp_cycle_view_mode(mgr: *mut u8) {
    type SetModeFn = unsafe extern "system" fn(*mut u8, i32);
    if mgr.is_null() {
        return;
    }
    // SAFETY: the manager's fields as the update (+0x42240e0) uses them, the title's functions.
    unsafe {
        fp_look(mgr, "the view mode update (its View cycle, before)");
        if FP_JUST_EXITED.swap(false, Ordering::AcqRel) {
            mgr.add(0xac).cast::<i32>().write(0);
            mgr.add(0xd9).write(0);
            fp_look(mgr, "the view mode update (out of first person onto Close)");
            return;
        }
        let prev_ac = mgr.add(0xac).cast::<i32>().read();
        let prev_d9 = mgr.add(0xd9).read();
        std::mem::transmute::<usize, unsafe extern "system" fn(*mut u8)>(addr(at::CYCLE_VIEW_MODE))(mgr);
        fp_look(mgr, "the view mode update (the game's View cycle)");
        let new_ac = mgr.add(0xac).cast::<i32>().read();
        let new_d9 = mgr.add(0xd9).read();
        if !CYCLE_FIRST_PERSON.load(Ordering::Acquire) {
            // Third-person views only (the default): the hood view is passed over, onto Close.
            if new_d9 != 0 {
                mgr.add(0xac).cast::<i32>().write(0);
                mgr.add(0xd9).write(0);
                fp_look(mgr, "the view mode update (the hood view passed over, onto Close)");
            }
            return;
        }
        if new_d9 != 0 || prev_d9 != 0 || new_ac <= prev_ac {
            let d3 = mgr.add(0xd3).read();
            let de = mgr.add(0xde).read();
            let d6 = mgr.add(0xd6).read();
            let a8 = mgr.add(0xa8).cast::<i32>().read();
            if larp_hle::firstperson::view_press_holds_off_first_person() {
                // The first press after larp's first person (F7) was switched off: the game's own
                // next third-person view, not first person (a player report on 1.3 RC4).
                tracing::info!(
                    "native menus: the View button's first press after first person was switched off: the game's next view (distance {new_ac}, hood {new_d9}), not first person"
                );
            } else if d3 == 0 && de == 0 && !(d6 == 1 && a8 == 0) {
                std::mem::transmute::<usize, SetModeFn>(addr(at::SET_VIEW_MODE))(mgr, FIRST_PERSON);
                mgr.add(0xac).cast::<i32>().write(0);
                mgr.add(0xd9).write(0);
                fp_look(mgr, "the view mode update (first person from the View cycle)");
            }
        }
    }
}

/// In place of the view mode's restrictions (+0x4224467), every gameplay frame: run with the
/// metadata flag that turns first person off everywhere (`+0x30` / `+0x38`) hidden for the
/// call while first person is in the View cycle or larp's first person (F7) holds the view
/// ([`hides_first_person_block`]), the title's short-lived blocks kept; in first person the hood flag and a distance past
/// Far are cleared, so the hood view's rules do not take over in a vehicle.
///
/// # Safety
/// `mgr` is the title's view mode manager.
unsafe extern "system" fn fp_enforce_restrictions(mgr: *mut u8) {
    if mgr.is_null() {
        return;
    }
    LAST_VIEW_MODE_MGR.store(mgr as usize, Ordering::Release);
    FP_JUST_EXITED.store(false, Ordering::Release);
    // SAFETY: the manager's fields as the restrictions (+0x4224620) use them.
    unsafe {
        fp_look(mgr, "the view mode update (before its restrictions)");
        if hides_first_person_block(CYCLE_FIRST_PERSON.load(Ordering::Acquire), larp_hle::firstperson::holding()) {
            let meta_expr = mgr.add(0x30).cast::<usize>().read();
            mgr.add(0x30).cast::<usize>().write(0);
            std::mem::transmute::<usize, unsafe extern "system" fn(*mut u8)>(addr(at::ENFORCE_FP))(mgr);
            mgr.add(0x30).cast::<usize>().write(meta_expr);
        } else {
            std::mem::transmute::<usize, unsafe extern "system" fn(*mut u8)>(addr(at::ENFORCE_FP))(mgr);
        }
        fp_look(mgr, "the view mode update (its restrictions)");
        let now_fp = mgr.add(0x98).cast::<i32>().read() == FIRST_PERSON;
        if now_fp {
            mgr.add(0xd9).write(0);
            if mgr.add(0xac).cast::<i32>().read() > 2 {
                mgr.add(0xac).cast::<i32>().write(0);
            }
        }
        if FP_WAS_ACTIVE.swap(now_fp, Ordering::AcqRel) != now_fp {
            tracing::info!("native menus: the game's view is {}", if now_fp { "first person" } else { "third person" });
        }
    }
}

/// Whether the view mode's restrictions run with the game's "first person off everywhere" flag
/// hidden: while first person is in the View cycle (`LARP_VIEW_FIRST_PERSON=1`), or while larp's
/// first person (F7, the hold-View toggle) holds the view, which the flag would throw out every
/// frame. Otherwise the game's flag stands and nothing but larp's switch reaches first person.
fn hides_first_person_block(cycle_first_person: bool, larp_holds: bool) -> bool {
    cycle_first_person || larp_holds
}

/// In place of the hood test (+0x510c6b0, a leaf of 49 bytes): no while in first person, else
/// the title's own answer, mirrored.
///
/// # Safety
/// `mgr` is null or the title's view mode manager.
unsafe extern "system" fn fp_is_hood_cam(mgr: *const u8) -> u8 {
    if mgr.is_null() {
        return 0;
    }
    // SAFETY: the fields the title's leaf reads.
    unsafe {
        if mgr.add(0x98).cast::<i32>().read() == FIRST_PERSON {
            0
        } else if mgr.add(0xdc).read() == 1 {
            mgr.add(0xdb).read()
        } else if mgr.add(0xe7).read() != 0 {
            0
        } else if mgr.add(0xe6).read() != 0 {
            1
        } else {
            mgr.add(0xd9).read()
        }
    }
}

static ATTACH_ORIG: AtomicUsize = AtomicUsize::new(0);

/// In place of the first-person camera's attach point (+0x427e590, by `*(meta + 0x1c)`: 0 the
/// ped's head, 1 the vehicle's seat, 2 its animated seat bone, 3 its hood). While the game's
/// view is first person and the camera is attached to a vehicle, seat and hood give way to the
/// driver's head bone in the vehicle's space (+0x427e850, the head case) with the head's eye
/// offset and the pitch curve (+0x427f050): many cars' seat offsets are zero in 1.0.2.1, which
/// left the camera at the seat cushion.
///
/// # Safety
/// The title's arguments.
unsafe extern "system" fn fp_veh_attach_pos(behavior: *mut u8, out_pos: *mut [f32; 4], ped: *const u8, veh: *const u8, offset: *mut [f32; 4]) {
    type AttachFn = unsafe extern "system" fn(*mut u8, *mut [f32; 4], *const u8, *const u8, *mut [f32; 4]);
    type PitchCurveFn = unsafe extern "system" fn(*mut u8, *mut [f32; 4]);
    // SAFETY: `*(behavior + 0x48)` is the attach metadata, its mode at +0x1c, head bone at +0x20.
    let (meta, mode) = unsafe {
        let meta = if behavior.is_null() { std::ptr::null() } else { behavior.add(0x48).cast::<*const u8>().read() };
        (meta, if meta.is_null() { u32::MAX } else { meta.add(0x1c).cast::<u32>().read() })
    };
    // SAFETY: as above.
    if mode == 0 && unsafe { meta.add(0x20).cast::<u32>().read() } != 0 {
        FP_HEAD_META_PTR.store(meta as usize, Ordering::Release);
    }
    let mgr = LAST_VIEW_MODE_MGR.load(Ordering::Acquire) as *const u8;
    // SAFETY: the manager last seen, live for the run.
    let first_person = !mgr.is_null() && unsafe { mgr.add(0x98).cast::<i32>().read() } == FIRST_PERSON;
    if matches!(mode, 1..=3) && first_person && !out_pos.is_null() && !ped.is_null() && !veh.is_null() && ped != veh {
        let cached = FP_HEAD_META_PTR.load(Ordering::Acquire);
        let head_meta = if cached != 0 { cached as *const u8 } else { std::ptr::addr_of!(FALLBACK_HEAD_META).cast::<u8>() };
        // The head case reads only `*(behavior + 0x48)`: a scratch behavior leaves the title's alone.
        let mut scratch = [0usize; 12];
        scratch[0x48 / size_of::<usize>()] = head_meta as usize;
        let mut head = [0.0f32; 4];
        let mut head_off = [0.0f32; 4];
        // SAFETY: the title's head case; with `ped != veh` it gives the head in the vehicle's space.
        unsafe { std::mem::transmute::<usize, AttachFn>(addr(at::FP_HEAD_POS))(scratch.as_mut_ptr().cast(), &mut head, ped, veh, &mut head_off) };
        if head[..3].iter().all(|v| v.is_finite()) && head[..3].iter().any(|&v| v != 0.0) {
            // SAFETY: the title's out-parameters; the head metadata's eye offset at +0x40.
            unsafe {
                out_pos.write(head);
                if !offset.is_null() {
                    offset.write(head_meta.add(0x40).cast::<[f32; 4]>().read());
                }
                std::mem::transmute::<usize, PitchCurveFn>(addr(at::FP_PITCH_OFFSET))(behavior, offset);
            }
            if FP_LOGGED_MODES.fetch_or(1 << mode, Ordering::AcqRel) & (1 << mode) == 0 {
                tracing::info!("native menus: first person in a vehicle: attach mode {mode} moved to the driver's head {head:?} (head data {})", if cached != 0 { "the game's" } else { "SKEL_Head" });
            }
            return;
        }
    }
    // SAFETY: the function as it was, with the title's arguments.
    unsafe { std::mem::transmute::<usize, AttachFn>(ATTACH_ORIG.load(Ordering::Acquire))(behavior, out_pos, ped, veh, offset) };
}

/// Before the widget visibility check (+0x23a36d0): 0 hidden, 2 shown, 1 the title decides.
///
/// # Safety
/// `widget` is null or the title's settings widget.
unsafe fn widget_vis_filter(widget: *mut u8) -> u8 {
    type GetAttr = unsafe extern "system" fn(*const *const usize, u32) -> *const [u8; 4];
    if widget.is_null() {
        return 1;
    }
    // SAFETY: `+0x40` the `parMember*` (or null), `*(parMember + 8)` its `parMemberData*`
    // (member hash +0x18, attribute list +0); else `+0x48`'s attribute list at +0x10.
    unsafe {
        let par_member = widget.add(0x40).cast::<*const u8>().read();
        let attr_list: *const *const usize = if !par_member.is_null() {
            let member = par_member.add(8).cast::<*const u8>().read();
            if member.is_null() {
                std::ptr::null()
            } else {
                let m_hash = member.add(0x18).cast::<u32>().read();
                if HIDDEN_MEMBER_HASHES.contains(&m_hash) {
                    widget.add(0x38).write(2);
                    return 0;
                }
                let title = widget.add(0x1c).cast::<u32>();
                if title.read() == 0
                    && let Some(&(_, t, d)) = SYNTH_TITLED_MEMBERS.iter().find(|m| m.0 == m_hash)
                {
                    title.write(t);
                    widget.add(0x20).cast::<u32>().write(d);
                }
                member.cast::<*const *const usize>().read()
            }
        } else {
            let alt = widget.add(0x48).cast::<*const u8>().read();
            if alt.is_null() { std::ptr::null() } else { alt.add(0x10).cast::<*const *const usize>().read() }
        };
        let cond_id = addr(at::COND_ATTR_ID) as *const u32;
        if attr_list.is_null() || cond_id.is_null() || (*attr_list).is_null() {
            return 1;
        }
        let get_attr = *(*attr_list).add(1);
        if get_attr == 0 {
            return 1;
        }
        let cond = std::mem::transmute::<usize, GetAttr>(get_attr)(attr_list, *cond_id);
        if !cond.is_null() {
            let [en_cond, _, vis_cond, vis_exp] = *cond;
            if en_cond == 0 && vis_exp == 1 && UNLOCKED_CONDITIONS.contains(&vis_cond) {
                widget.add(0x38).write(0);
                return 2;
            }
        }
    }
    1
}

type Fn4 = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;
static TEXT_ORIG: AtomicUsize = AtomicUsize::new(0);
static VIS_ORIG: AtomicUsize = AtomicUsize::new(0);
static FPS_UPDATE_ORIG: AtomicUsize = AtomicUsize::new(0);
/// The gate's copy: never called (the gate is replaced whole).
static GATE_ORIG: AtomicUsize = AtomicUsize::new(0);
static HOOD_ORIG: AtomicUsize = AtomicUsize::new(0);

/// In place of the Display tab's registration: Display, then Graphics and Dev.
unsafe extern "system" fn register_tabs(this: usize, cat: *const u32, name: usize, title: usize, layout: u32) -> usize {
    type RegisterTab = unsafe extern "system" fn(usize, *const u32, usize, usize, u32) -> usize;
    // SAFETY: the title's registration, with its own arguments, then with ours.
    unsafe {
        let register: RegisterTab = std::mem::transmute(addr(at::REGISTER_TAB));
        let r = register(this, cat, name, title, layout);
        for (cat, name, title) in [(CAT_GRAPHICS, NAME_GRAPHICS, TITLE_GRAPHICS), (CAT_DEV, NAME_DEV, SYNTH_TITLE_DEV)] {
            register(this, &cat, name as usize, title as usize, LAYOUT_DEFAULT);
        }
        r
    }
}

/// In place of the text lookup: the title's entry, else ours.
unsafe extern "system" fn text_lookup(a: usize, hash: usize, c: usize, d: usize) -> usize {
    // SAFETY: the function as it was.
    let found = unsafe { std::mem::transmute::<usize, Fn4>(TEXT_ORIG.load(Ordering::Acquire))(a, hash, c, d) };
    if found != 0 { found } else { text_entry_fallback(hash as u32) as usize }
}

/// In place of the widget visibility check.
unsafe extern "system" fn vis_check(widget: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: the title's widget; the function as it was.
    match unsafe { widget_vis_filter(widget as *mut u8) } {
        0 => 0,
        2 => 1,
        _ => unsafe { std::mem::transmute::<usize, Fn4>(VIS_ORIG.load(Ordering::Acquire))(widget, b, c, d) },
    }
}

/// In place of the counter's per-frame update.
unsafe extern "system" fn fps_update(mgr: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: the counter's singleton; the function as it was.
    unsafe {
        if fps_counter_pre_update(mgr as *mut u8) == 0 {
            return 0;
        }
        std::mem::transmute::<usize, Fn4>(FPS_UPDATE_ORIG.load(Ordering::Acquire))(mgr, b, c, d)
    }
}

/// A call site: the bytes from `at` (whole instructions), the call at `call` in them, its target.
struct CallSite {
    at: usize,
    bytes: &'static [u8],
    call: usize,
    target: usize,
}

impl CallSite {
    fn call_bytes(&self) -> [u8; 5] {
        self.bytes[self.call..self.call + 5].try_into().expect("five bytes")
    }

    fn consistent(&self) -> bool {
        larp_loader::callhook::is_call_to(&self.bytes[self.call..], self.at + self.call, self.target)
    }
}

/// A function entry: its first bytes as compared (`head`), the first `displaced` of them moved.
struct Entry {
    at: usize,
    head: &'static [u8],
    displaced: usize,
}

/// 1423a5647: lea rdx,[rsp+44h]; mov rcx,rsi; mov r8d,..; mov r9d,..; mov [rsp+20h],edi;
/// mov dword [rdx],..; call +0x23a5790 (Display).
const DISPLAY: CallSite = CallSite {
    at: 0x23a_5647,
    bytes: &[
        0x48, 0x8d, 0x54, 0x24, 0x44, 0x48, 0x89, 0xf1, 0x41, 0xb8, 0x47, 0x2a, 0xd8, 0x17, 0x41, 0xb9, 0x17, 0xa7, 0x99, 0xc3,
        0x89, 0x7c, 0x24, 0x20, 0xc7, 0x02, 0xf1, 0x18, 0xb1, 0x8c, 0xe8, 0x26, 0x01, 0x00, 0x00,
    ],
    call: 30,
    target: at::RVAS[at::REGISTER_TAB],
};
/// 14239d627: lea rdx,[rsp+34h]; mov rcx,rsi; mov [rdx],ebp; call +0x239e0a0.
const DEV_COUNT: CallSite = CallSite {
    at: 0x239_d627,
    bytes: &[0x48, 0x8d, 0x54, 0x24, 0x34, 0x48, 0x89, 0xf1, 0x89, 0x2a, 0xe8, 0x6a, 0x0a, 0x00, 0x00],
    call: 10,
    target: at::RVAS[at::COUNT_SECTIONS],
};
/// 1442242c6: mov r8d,0x5596a781; mov edi,[rax+e94h]; mov rbx,[rax+e98h]; mov ecx,edi;
/// mov rdx,rbx; call +0x14c9a0.
const FP_INPUT: CallSite = CallSite {
    at: 0x422_42c6,
    bytes: &[
        0x41, 0xb8, 0x81, 0xa7, 0x96, 0x55, 0x8b, 0xb8, 0x94, 0x0e, 0x00, 0x00, 0x48, 0x8b, 0x98, 0x98, 0x0e, 0x00, 0x00, 0x89,
        0xf9, 0x48, 0x89, 0xda, 0xe8, 0xbd, 0x86, 0xf2, 0xfb,
    ],
    call: 24,
    target: at::RVAS[at::HAS_INPUT_ACTION],
};
/// 1442243cd: cmp dword [rsi+98h],0; jnz +0fh; mov rcx,rsi; call +0x42245c0; mov byte [rsi+d4h],0.
const FP_CYCLE: CallSite = CallSite {
    at: 0x422_43cd,
    bytes: &[
        0x83, 0xbe, 0x98, 0x00, 0x00, 0x00, 0x00, 0x75, 0x0f, 0x48, 0x89, 0xf1, 0xe8, 0xe2, 0x01, 0x00, 0x00, 0xc6, 0x86, 0xd4,
        0x00, 0x00, 0x00, 0x00,
    ],
    call: 12,
    target: at::RVAS[at::CYCLE_VIEW_MODE],
};
/// 14422445c: mov rcx,rsi; call +0x20b96e0; mov rcx,rsi; call +0x4224620; mov rcx,rsi; call +0xae2580.
const FP_ENFORCE: CallSite = CallSite {
    at: 0x422_445c,
    bytes: &[
        0x48, 0x89, 0xf1, 0xe8, 0x7c, 0x52, 0xe9, 0xfd, 0x48, 0x89, 0xf1, 0xe8, 0xb4, 0x01, 0x00, 0x00, 0x48, 0x89, 0xf1, 0xe8,
        0x0c, 0xe1, 0x8b, 0xfc,
    ],
    call: 11,
    target: at::RVAS[at::ENFORCE_FP],
};
/// 1437580d0: push r15; push r14; push r13; push r12; push rsi/rdi/rbp/rbx; sub rsp,78h; vmovdqa [rsp+60h],xmm6.
const TEXT: Entry = Entry {
    at: 0x375_80d0,
    head: &[
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x78, 0xc5, 0xf9, 0x7f, 0x74,
        0x24, 0x60,
    ],
    displaced: 8,
};
/// 1423a36d0: push r14; push rsi; push rdi; push rbx; sub rsp,28h; mov rax,[rcx+40h]; mov rsi,rcx; test rax,rax; jz +9.
const VIS: Entry = Entry {
    at: 0x23a_36d0,
    head: &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8b, 0x41, 0x40, 0x48, 0x89, 0xce, 0x48, 0x85, 0xc0, 0x74, 0x09],
    displaced: 9,
};
/// 140cac030: sub rsp,28h; cmp byte [rip+..],0; jz +0bh; mov al,[rip+..]; add rsp,28h; ret.
const FPS_GATE: Entry = Entry {
    at: 0x0ca_c030,
    head: &[
        0x48, 0x83, 0xec, 0x28, 0x80, 0x3d, 0x6e, 0xc0, 0x87, 0x06, 0x00, 0x74, 0x0b, 0x8a, 0x05, 0x65, 0xc0, 0x87, 0x06, 0x48,
        0x83, 0xc4, 0x28, 0xc3,
    ],
    displaced: 11,
};
/// 140cabe40: push r14; push rsi; push rdi; push rbx; sub rsp,68h; vmovaps [rsp+50h],xmm7; vmovaps [rsp+40h],xmm6; mov rsi,rcx.
const FPS_UPDATE: Entry = Entry {
    at: 0x0ca_be40,
    head: &[
        0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x68, 0xc5, 0xf8, 0x29, 0x7c, 0x24, 0x50, 0xc5, 0xf8, 0x29, 0x74, 0x24,
        0x40, 0x48, 0x89, 0xce,
    ],
    displaced: 9,
};
/// 14510c6b0: the whole 49-byte hood test (reads +dc, +db, +e7, +e6, +d9); its first
/// instruction, cmp byte [rcx+0dch],1, is moved (no branch of it comes back there).
const HOOD: Entry = Entry {
    at: 0x510_c6b0,
    head: &[
        0x80, 0xb9, 0xdc, 0x00, 0x00, 0x00, 0x01, 0x74, 0x1c, 0x80, 0xb9, 0xe7, 0x00, 0x00, 0x00, 0x00, 0x75, 0x10, 0x80, 0xb9,
        0xe6, 0x00, 0x00, 0x00, 0x00, 0x75, 0x12, 0x8a, 0x81, 0xd9, 0x00, 0x00, 0x00, 0xc3, 0x31, 0xc0, 0xc3, 0x8a, 0x81, 0xdb,
        0x00, 0x00, 0x00, 0xeb, 0xf4, 0xb0, 0x01, 0xeb, 0xf0,
    ],
    displaced: 7,
};
/// 14427e590: push rsi; push rdi; sub rsp,28h; vxorps xmm0,xmm0,xmm0; mov rdi,[rsp+60h]; mov rsi,rcx; vmovaps [rdx],xmm0.
const ATTACH: Entry = Entry {
    at: 0x427_e590,
    head: &[
        0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0xc5, 0xf8, 0x57, 0xc0, 0x48, 0x8b, 0x7c, 0x24, 0x60, 0x48, 0x89, 0xce, 0xc5, 0xf8,
        0x29, 0x02, 0x48, 0x8b,
    ],
    displaced: 10,
};

/// Whether every site of the image of `size` bytes at `base` is the 1.0.2.1 code expected.
fn all_sites_match(base: usize, size: usize) -> bool {
    let m = |at, bytes| crate::weather_pick::matches(base, size, at, bytes);
    [&DISPLAY, &DEV_COUNT, &FP_INPUT, &FP_CYCLE, &FP_ENFORCE].iter().all(|s| s.consistent() && m(s.at, s.bytes))
        && [&TEXT, &VIS, &FPS_GATE, &FPS_UPDATE, &HOOD, &ATTACH].iter().all(|e| m(e.at, e.head))
        && VT0_AT + VT0_SLOTS * 8 <= size
        && VT9_AT + VT9_SLOTS * 8 <= size
}

/// What [`install`] places, on the 1.0.2.1 build alone: the hidden menus (1 to 4 of the module's
/// comment; off by default, `LARP_GRAPHICS_MENU=1` places them), and always the View button's
/// cycle and first person's supports (5): the cycle third-person only, with first person in it
/// for `LARP_VIEW_FIRST_PERSON=1` (off by default; owner, 1.3: first person is F7, or holding View
/// on a controller); the restrictions, hood test and driver's-head camera serve larp's first
/// person (F7) too. Two separate things: the menus never put first person in the cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Parts {
    menus: bool,
    cycle_first_person: bool,
}

impl Parts {
    fn from_env() -> Parts {
        Parts {
            menus: larp_core::switch::on("LARP_GRAPHICS_MENU"),
            cycle_first_person: larp_core::switch::on("LARP_VIEW_FIRST_PERSON"),
        }
    }

    /// The groups of hooks placed, by the names the log line gives them.
    fn groups(self) -> Vec<&'static str> {
        let mut g = Vec::new();
        if self.menus {
            g.extend(MENU_GROUPS);
        }
        g.push(if self.cycle_first_person { "View cycle with first person" } else { "View cycle, third person only" });
        g.extend(FIRST_PERSON_GROUPS);
        g
    }
}

const MENU_GROUPS: [&str; 4] = ["labels", "First-Person settings", "FPS counter row", "Graphics and Dev tabs"];
const FIRST_PERSON_GROUPS: [&str; 1] = ["driver's-head camera"];

/// Places the hooks in the title image of `size` bytes at `base` ([`Parts`]: the hidden menus with
/// `LARP_GRAPHICS_MENU=1`; the View cycle third-person only, first person in it with
/// `LARP_VIEW_FIRST_PERSON=1`), on the 1.0.2.1 build alone, and logs one line naming what was
/// placed. Call before the title runs.
pub fn install(base: usize, size: usize) {
    let parts = Parts::from_env();
    if !parts.menus {
        tracing::info!("native menus: off (the default; LARP_GRAPHICS_MENU=1 places them)");
    }
    CYCLE_FIRST_PERSON.store(parts.cycle_first_person, Ordering::Release);
    if !all_sites_match(base, size) {
        tracing::info!("native menus and first person in the View cycle left out: the title's code is not the one expected (another build?)");
        return;
    }
    for (slot, rva) in ADDR.iter().zip(at::RVAS) {
        slot.store(base + rva, Ordering::Release);
    }
    // SAFETY: inside the image (checked above); the title's vtables, read before it runs.
    unsafe {
        for (i, slot) in CUSTOM_VT0.iter().enumerate() {
            slot.store(((base + VT0_AT) as *const usize).add(i).read(), Ordering::Release);
        }
        for (i, slot) in CUSTOM_VT9.iter().enumerate() {
            slot.store(((base + VT9_AT) as *const usize).add(i).read(), Ordering::Release);
        }
    }
    CUSTOM_VT0[0].store(custom_toggle_dtor_vt0 as *const () as usize, Ordering::Release);
    CUSTOM_VT0[8].store(custom_toggle_is_visible as *const () as usize, Ordering::Release);
    CUSTOM_VT9[0].store(custom_toggle_dtor_vt9 as *const () as usize, Ordering::Release);
    CUSTOM_VT9[1].store(custom_toggle_on_changed as *const () as usize, Ordering::Release);

    let mut placed = Vec::new();
    let mut failed = Vec::new();
    let mut note = |what: &'static str, r: Result<(), larp_loader::DetourError>| match r {
        Ok(()) => placed.push(what),
        Err(e) => failed.push(format!("{what} ({e})")),
    };
    let entry = |e: &Entry, hook: usize, original: &AtomicUsize| {
        let rip: &[usize] = if e.at == FPS_GATE.at { &[6] } else { &[] };
        // SAFETY: the 1.0.2.1 entry checked above, its first `displaced` bytes whole instructions
        // no branch enters (the gate's cmp is RIP-relative at 6, and never runs from the copy);
        // the hooks keep the functions' signatures; no title thread runs yet.
        unsafe { larp_loader::detour(base + e.at, &e.head[..e.displaced], rip, hook, original) }
    };
    // SAFETY: the 1.0.2.1 calls checked above; the hooks take the callees' arguments.
    let call = |s: &CallSite, hook: usize| unsafe { larp_loader::call_site(base + s.at + s.call, &s.call_bytes(), hook) };
    // Labels and visibility first, the tabs last: a tab never shows without its labels.
    if parts.menus {
        note("labels", entry(&TEXT, text_lookup as *const () as usize, &TEXT_ORIG));
        note("First-Person settings", entry(&VIS, vis_check as *const () as usize, &VIS_ORIG));
        let counter = [
            entry(&FPS_GATE, fps_counter_gate as *const () as usize, &GATE_ORIG),
            entry(&FPS_UPDATE, fps_update as *const () as usize, &FPS_UPDATE_ORIG),
            call(&DEV_COUNT, dev_tab_populate_and_count as *const () as usize),
        ];
        note("FPS counter row", counter.into_iter().collect());
    }
    {
        let cycle = [
            call(&FP_INPUT, fp_toggle_input_check as *const () as usize),
            call(&FP_CYCLE, fp_cycle_view_mode as *const () as usize),
            call(&FP_ENFORCE, fp_enforce_restrictions as *const () as usize),
            entry(&HOOD, fp_is_hood_cam as *const () as usize, &HOOD_ORIG),
        ];
        note(parts.groups()[if parts.menus { 4 } else { 0 }], cycle.into_iter().collect());
        note("driver's-head camera", entry(&ATTACH, fp_veh_attach_pos as *const () as usize, &ATTACH_ORIG));
    }
    if parts.menus {
        note("Graphics and Dev tabs", call(&DISPLAY, register_tabs as *const () as usize));
    }
    if failed.is_empty() {
        tracing::info!("native menus (LARP_GRAPHICS_MENU) / first person in the View cycle (LARP_VIEW_FIRST_PERSON): placed {}", placed.join(", "));
    } else {
        tracing::warn!(
            "native menus (LARP_GRAPHICS_MENU) / first person in the View cycle (LARP_VIEW_FIRST_PERSON): placed {}; not placed: {}",
            placed.join(", "),
            failed.join(", ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    /// The hidden menus and the View cycle are separate (owner, 1.3): by default the menus and a
    /// third-person-only cycle; `LARP_VIEW_FIRST_PERSON=1` puts first person in it; the menus never
    /// do. First person's supports (restrictions, hood test, driver's head) are placed either way.
    #[test]
    fn menus_and_first_person_are_separate() {
        let default = Parts { menus: true, cycle_first_person: false }.groups();
        assert!(default.contains(&"Graphics and Dev tabs") && default.contains(&"View cycle, third person only"));
        assert!(!default.contains(&"View cycle with first person"));
        assert_eq!(default[4], "View cycle, third person only", "install names the cycle by this index");
        let wanted = Parts { menus: true, cycle_first_person: true }.groups();
        assert_eq!(wanted[4], "View cycle with first person");
        let menus_off = Parts { menus: false, cycle_first_person: false }.groups();
        assert_eq!(menus_off, ["View cycle, third person only", "driver's-head camera"]);
        // The flag that throws first person out is hidden for the cycle's first person or larp's (F7) alone.
        assert!(!hides_first_person_block(false, false));
        assert!(hides_first_person_block(false, true));
        assert!(hides_first_person_block(true, false));
    }

    fn label(h: u32) -> Option<&'static str> {
        let ptr = text_entry_fallback(h).cast::<FakeTextEntry>();
        if ptr.is_null() {
            return None;
        }
        let mut buf = [0u8; 32];
        // SAFETY: a 'static entry; `get_text` writes a 'static C string pointer at +0x18.
        unsafe {
            assert_eq!(((*ptr).vtable.get_text)(ptr, 0, buf.as_mut_ptr()), 1);
            Some(CStr::from_ptr(buf.as_ptr().add(0x18).cast::<*const c_char>().read()).to_str().unwrap())
        }
    }

    #[test]
    fn the_labels_are_sorted_and_found() {
        for w in TEXT_TABLE.windows(2) {
            assert!(w[0].hash < w[1].hash, "not sorted at {:#010x}", w[1].hash);
        }
        assert_eq!(label(TITLE_GRAPHICS), Some("Graphics"));
        assert_eq!(label(SYNTH_TITLE_DEV), Some("Dev"));
        assert_eq!(label(SYNTH_SEC_DEV_TOOLS), Some("Developer Tools"));
        assert_eq!(label(SYNTH_TITLE_FPS_COUNTER), Some("FPS / CPU / GPU Counter"));
        assert_eq!(label(0xd95a_c7f9), Some("First Person On-Foot Field of View"));
        assert_eq!(label(SYNTH_TITLE_MOTION_BLUR), Some("Motion Blur"));
        assert_eq!(label(0x7100_0014), None, "no Ultimate Edition row");
        assert_eq!(label(0xdead_beef), None);
    }

    #[test]
    fn the_call_sites_call_what_they_are_said_to() {
        for s in [&DISPLAY, &DEV_COUNT, &FP_INPUT, &FP_CYCLE, &FP_ENFORCE] {
            assert!(s.consistent(), "site {:#x}", s.at);
        }
        for e in [&TEXT, &VIS, &FPS_GATE, &FPS_UPDATE, &HOOD, &ATTACH] {
            assert!((5..=e.head.len()).contains(&e.displaced), "entry {:#x}", e.at);
        }
        // Another build (here: no code at all) is left alone.
        let image = vec![0u8; 0x1000];
        assert!(!all_sites_match(image.as_ptr() as usize, image.len()));
    }

    #[test]
    fn only_the_first_person_settings_are_unhidden() {
        static mut COND: [u8; 4] = [0, 0, 29, 1];
        static COND_ID: u32 = 0xabcd_1234;
        extern "system" fn get_attr(_this: *const *const usize, id: u32) -> *const [u8; 4] {
            if id == COND_ID { std::ptr::addr_of!(COND) } else { std::ptr::null() }
        }
        ADDR[at::COND_ATTR_ID].store(std::ptr::addr_of!(COND_ID) as usize, Ordering::Release);
        let vt = [0usize, get_attr as *const () as usize];
        let list = vt.as_ptr();
        let mut member = [0u8; 0x20];
        let mut par = [0u8; 0x10];
        let mut widget = [0u8; 0x60];
        // SAFETY: the test's own buffers, laid out as the title's.
        unsafe {
            member.as_mut_ptr().cast::<usize>().write(&list as *const *const usize as usize);
            par.as_mut_ptr().add(8).cast::<*const u8>().write(member.as_ptr());
            widget.as_mut_ptr().add(0x40).cast::<*const u8>().write(par.as_ptr());
            for (cond, shown) in [([0, 0, 29, 1], true), ([0, 0, 5, 1], false), ([0, 0, 19, 1], false), ([0, 0, 29, 0], false)] {
                COND = cond;
                widget[0x38] = 2;
                assert_eq!(widget_vis_filter(widget.as_mut_ptr()), if shown { 2 } else { 1 }, "{cond:?}");
                assert_eq!(widget[0x38] == 0, shown);
            }
            // An internal field is hidden; an untitled switch gets its title.
            member.as_mut_ptr().add(0x18).cast::<u32>().write(0x7c9e_4cac);
            assert_eq!(widget_vis_filter(widget.as_mut_ptr()), 0);
            member.as_mut_ptr().add(0x18).cast::<u32>().write(0x7d93_2e4b);
            widget_vis_filter(widget.as_mut_ptr());
            assert_eq!(widget.as_ptr().add(0x1c).cast::<u32>().read(), SYNTH_TITLE_MOTION_BLUR);
        }
        ADDR[at::COND_ATTR_ID].store(0, Ordering::Release);
    }

    #[test]
    fn the_counter_row_and_the_view_cycle() {
        static IN_VEHICLE: AtomicBool = AtomicBool::new(false);
        static LOG: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());
        static mut SECTION: [u64; 2] = [0; 2];
        static mut ITEMS: [usize; 4] = [0; 4];
        #[allow(clippy::too_many_arguments)]
        extern "system" fn ctor(w: *mut u8, id: *const u32, title: u32, _: u32, _: u32, _: u8, _: u8, _: u8, _: u8, _: u32) {
            // SAFETY: a fresh widget.
            unsafe {
                w.add(0x34).cast::<u32>().write(*id);
                w.add(0x1c).cast::<u32>().write(title);
            }
        }
        extern "system" fn get_section(_: *mut u8, _: *const [u32; 2]) -> *mut u8 {
            // SAFETY: the test's statics.
            unsafe {
                let s = std::ptr::addr_of_mut!(SECTION).cast::<u8>();
                s.cast::<u32>().write(4);
                s.add(8).cast::<usize>().write(std::ptr::addr_of_mut!(ITEMS) as usize);
                s
            }
        }
        extern "system" fn count(_: *mut u8, out: *mut i32) -> i32 {
            // SAFETY: the test's statics.
            unsafe { *out = std::ptr::addr_of!(SECTION).cast::<u32>().add(1).read() as i32 };
            7
        }
        extern "system" fn ui_mgr() -> *mut u8 {
            8 as *mut u8
        }
        extern "system" fn movie_view(inner: *mut u8) -> *mut u8 {
            inner
        }
        extern "system" fn attach(_: *mut u8, _: *const u32, _: *mut u8) {
            LOG.lock().unwrap().push("attach");
        }
        extern "system" fn detach(_: *mut u8, _: *const u32, _: *mut u8) {
            LOG.lock().unwrap().push("detach");
        }
        extern "system" fn noop(_: *mut u8) {}
        extern "system" fn has_action(n: u32, arr: *const *const u8, hash: u32) -> u8 {
            // SAFETY: `n` records with the action's hash at +0x24.
            unsafe { u8::from((0..n as usize).any(|i| (*arr.add(i)).add(0x24).cast::<u32>().read() == hash)) }
        }
        extern "system" fn set_mode(mgr: *mut u8, mode: i32) {
            // SAFETY: the test's manager.
            unsafe { mgr.add(0x98).cast::<i32>().write(mode) };
        }
        extern "system" fn cycle(mgr: *mut u8) {
            // SAFETY: the test's manager: on foot 0 1 2 0, in a vehicle 0 1 2 hood(3) 0.
            unsafe {
                let cur = mgr.add(0xac).cast::<i32>().read();
                let hood = mgr.add(0xd9).read() != 0;
                mgr.add(0xd9).write(0);
                let next = if hood {
                    0
                } else if cur >= 2 && IN_VEHICLE.load(Ordering::Relaxed) {
                    mgr.add(0xd9).write(1);
                    3
                } else if cur >= 2 {
                    0
                } else {
                    cur + 1
                };
                mgr.add(0xac).cast::<i32>().write(next);
            }
        }
        extern "system" fn enforce(mgr: *mut u8) {
            // SAFETY: the test's manager: the metadata flag set kicks first person out.
            unsafe {
                let p = mgr.add(0x38).cast::<*const u8>().read();
                if mgr.add(0x30).cast::<usize>().read() != 0 && *p != 0 {
                    set_mode(mgr, 0);
                }
            }
        }
        extern "system" fn head_pos(b: *mut u8, out: *mut [f32; 4], _: *const u8, _: *const u8, _: *mut [f32; 4]) {
            // SAFETY: the scratch behavior's metadata, bone tag at +0x20.
            unsafe {
                let bone = b.add(0x48).cast::<*const u8>().read().add(0x20).cast::<u32>().read();
                out.write([bone as f32, 0.2, 0.72, 0.0]);
            }
        }
        extern "system" fn pitch(_: *mut u8, off: *mut [f32; 4]) {
            // SAFETY: the offset.
            unsafe { (*off)[2] += 0.25 };
        }
        extern "system" fn attach_orig(_: *mut u8, out: *mut [f32; 4], _: *const u8, _: *const u8, _: *mut [f32; 4]) {
            // SAFETY: the out-parameter.
            unsafe { (*out)[0] = 99.0 };
        }
        let mut flag = 1u8;
        let mut ticks = [0u64; 12];
        let fakes: [(usize, usize); 14] = [
            (at::TOGGLE_BASE_CTOR, ctor as *const () as usize),
            (at::GET_SECTION, get_section as *const () as usize),
            (at::COUNT_SECTIONS, count as *const () as usize),
            (at::GET_UI_MGR, ui_mgr as *const () as usize),
            (at::GET_MOVIE_VIEW, movie_view as *const () as usize),
            (at::ATTACH_MOVIE_VIEW, attach as *const () as usize),
            (at::DETACH_MOVIE_VIEW, detach as *const () as usize),
            (at::FPS_LOADED_FLAG, &mut flag as *mut u8 as usize),
            (at::FPS_LAYER_ID, ticks.as_mut_ptr() as usize + 88),
            (at::FPS_FRAME_TICKS, ticks.as_mut_ptr() as usize),
            (at::FPS_WAIT_TICKS, ticks.as_mut_ptr() as usize + 40),
            (at::HAS_INPUT_ACTION, has_action as *const () as usize),
            (at::CYCLE_VIEW_MODE, cycle as *const () as usize),
            (at::ENFORCE_FP, enforce as *const () as usize),
        ];
        for (i, f) in fakes {
            ADDR[i].store(f, Ordering::Release);
        }
        for (i, f) in [(at::SET_VIEW_MODE, set_mode as *const () as usize), (at::FP_HEAD_POS, head_pos as *const () as usize), (at::FP_PITCH_OFFSET, pitch as *const () as usize)] {
            ADDR[i].store(f, Ordering::Release);
        }
        ATTACH_ORIG.store(attach_orig as *const () as usize, Ordering::Release);
        for slot in CUSTOM_VT0.iter().chain(&CUSTOM_VT9) {
            slot.store(noop as *const () as usize, Ordering::Release);
        }
        CUSTOM_VT0[0].store(custom_toggle_dtor_vt0 as *const () as usize, Ordering::Release);
        CUSTOM_VT9[1].store(custom_toggle_on_changed as *const () as usize, Ordering::Release);

        // SAFETY: the fakes above stand in for the title's functions; the buffers are the test's.
        unsafe {
            // The Dev tab gets the one counter row; other tabs nothing.
            let mut tab = [0u8; 0x300];
            let mut n = 0;
            assert_eq!(dev_tab_populate_and_count(tab.as_mut_ptr(), &mut n), 7);
            assert_eq!(n, 0);
            tab.as_mut_ptr().add(0x22c).cast::<u32>().write(CAT_DEV);
            dev_tab_populate_and_count(tab.as_mut_ptr(), &mut n);
            assert_eq!(n, 1);
            let w = std::ptr::addr_of!(ITEMS).cast::<usize>().read() as *mut u8;
            assert_eq!(w.add(0x34).cast::<u32>().read(), TYPE_TOGGLE);
            assert_eq!(w.add(0x1c).cast::<u32>().read(), SYNTH_TITLE_FPS_COUNTER);

            // The row switches the counter: attached, fed, detached.
            let mut inner = [0u8; 16];
            let handle = [0usize, inner.as_mut_ptr() as usize];
            let mut mgr = [0usize; 4];
            mgr[1] = handle.as_ptr() as usize;
            let mgr = mgr.as_mut_ptr().cast::<u8>();
            assert_eq!((fps_counter_gate(), fps_counter_pre_update(mgr)), (0, 0));
            w.add(0x54).write(1);
            custom_toggle_on_changed(w.add(0x48), 0, 0, w.add(0x54));
            assert_eq!((fps_counter_gate(), fps_counter_pre_update(mgr)), (1, 1));
            std::thread::sleep(std::time::Duration::from_millis(2));
            fps_counter_pre_update(mgr);
            assert!(ticks[0] > 0, "frame ticks fed");
            w.add(0x54).write(0);
            custom_toggle_on_changed(w.add(0x48), 0, 0, w.add(0x54));
            assert_eq!(fps_counter_pre_update(mgr), 0);
            assert_eq!(*LOG.lock().unwrap(), ["attach", "detach"]);
            custom_toggle_dtor_vt0(w, 1);

            // The View cycle with LARP_VIEW_FIRST_PERSON=1: on foot Close, Medium, Far, First Person, Close.
            CYCLE_FIRST_PERSON.store(true, Ordering::Release);
            let block = 1u8;
            let mut vm = [0u8; 0x100];
            let vm = vm.as_mut_ptr();
            vm.add(0x30).cast::<usize>().write(1);
            vm.add(0x38).cast::<*const u8>().write(&block);
            fp_enforce_restrictions(vm);
            let state = |vm: *mut u8| (vm.add(0x98).cast::<i32>().read(), vm.add(0xac).cast::<i32>().read(), vm.add(0xd9).read());
            for want in [(0, 1, 0), (0, 2, 0), (FIRST_PERSON, 0, 0)] {
                fp_cycle_view_mode(vm);
                assert_eq!(state(vm), want);
            }
            // The metadata flag does not throw it out; it is put back after; a hood flag is cleared.
            vm.add(0xd9).write(1);
            fp_enforce_restrictions(vm);
            assert_eq!(state(vm), (FIRST_PERSON, 0, 0));
            assert_eq!(vm.add(0x30).cast::<usize>().read(), 1);
            vm.add(0xdc).write(1);
            vm.add(0xdb).write(1);
            assert_eq!(fp_is_hood_cam(vm), 0);

            // In a vehicle the seat and hood attach points become the driver's head.
            let mut head_meta = [0u8; 0xc0];
            head_meta.as_mut_ptr().add(0x20).cast::<u32>().write(0x1234);
            head_meta.as_mut_ptr().add(0x40).cast::<[f32; 4]>().write([0.0, 0.08, 0.05, 0.0]);
            let mut beh = [0usize; 12];
            beh[9] = head_meta.as_ptr() as usize;
            let (ped, veh) = ([1u8; 4], [2u8; 4]);
            let (mut pos, mut off) = ([0.0f32; 4], [0.0f32; 4]);
            fp_veh_attach_pos(beh.as_mut_ptr().cast(), &mut pos, ped.as_ptr(), ped.as_ptr(), &mut off);
            assert_eq!(pos[0], 99.0, "on foot: the game's own");
            let mut veh_meta = [0u8; 0xc0];
            veh_meta.as_mut_ptr().add(0x1c).cast::<u32>().write(2);
            beh[9] = veh_meta.as_ptr() as usize;
            fp_veh_attach_pos(beh.as_mut_ptr().cast(), &mut pos, ped.as_ptr(), veh.as_ptr(), &mut off);
            assert_eq!((pos, off), ([0x1234 as f32, 0.2, 0.72, 0.0], [0.0, 0.08, 0.30, 0.0]));

            // The View button in first person leaves it, onto Close.
            let mut rec = [0u8; 0x28];
            rec.as_mut_ptr().add(0x24).cast::<u32>().write(ACTION_VIEW_CYCLE_NEXT);
            let recs = [rec.as_ptr()];
            assert_eq!(fp_toggle_input_check(1, recs.as_ptr(), 0x5596_a781), 1);
            set_mode(vm, 0);
            vm.add(0xac).cast::<i32>().write(2);
            fp_cycle_view_mode(vm);
            assert_eq!(state(vm), (0, 0, 0));
            assert_eq!(fp_is_hood_cam(vm), 1, "third person: the game's own answer");
            // Out of first person the vehicle's attach points are the game's again.
            fp_veh_attach_pos(beh.as_mut_ptr().cast(), &mut pos, ped.as_ptr(), veh.as_ptr(), &mut off);
            assert_eq!(pos[0], 99.0);

            // In a vehicle First Person takes the hood view's place.
            IN_VEHICLE.store(true, Ordering::Relaxed);
            vm.add(0xdc).write(0);
            for want in [(0, 1, 0), (0, 2, 0), (FIRST_PERSON, 0, 0)] {
                fp_cycle_view_mode(vm);
                assert_eq!(state(vm), want);
            }

            // The default (owner, 1.3): third person only. In a vehicle Close, Medium, Far, Close (the
            // hood view passed over); on foot the same.
            CYCLE_FIRST_PERSON.store(false, Ordering::Release);
            set_mode(vm, 0);
            vm.add(0xac).cast::<i32>().write(0);
            vm.add(0xd9).write(0);
            for want in [(0, 1, 0), (0, 2, 0), (0, 0, 0), (0, 1, 0)] {
                fp_cycle_view_mode(vm);
                assert_eq!(state(vm), want);
            }
            IN_VEHICLE.store(false, Ordering::Relaxed);
            for want in [(0, 2, 0), (0, 0, 0)] {
                fp_cycle_view_mode(vm);
                assert_eq!(state(vm), want);
            }
            // The game's flag throws a first person out that larp does not hold...
            set_mode(vm, FIRST_PERSON);
            fp_enforce_restrictions(vm);
            assert_eq!(state(vm).0, 0, "the game's flag stands: first person out");
            // ...and keeps F7's: while larp holds first person the flag is hidden for the call.
            larp_hle::firstperson::set(true);
            set_mode(vm, FIRST_PERSON);
            fp_enforce_restrictions(vm);
            assert_eq!(state(vm).0, FIRST_PERSON, "F7's first person stays with the cycle's first person off");
            assert_eq!(vm.add(0x30).cast::<usize>().read(), 1, "the flag put back");
            // The View button in F7's first person does not run the game's toggle.
            assert_eq!(fp_toggle_input_check(1, recs.as_ptr(), 0x5596_a781), 0);
            larp_hle::firstperson::set(false);
        }
        for slot in ADDR.iter().chain(&CUSTOM_VT0).chain(&CUSTOM_VT9) {
            slot.store(0, Ordering::Release);
        }
        LAST_VIEW_MODE_MGR.store(0, Ordering::Release);
        FP_HEAD_META_PTR.store(0, Ordering::Release);
    }
}

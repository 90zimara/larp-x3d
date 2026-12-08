//! The title's graphics settings the layer offers the player (the
//! settings file and the menu over the game, `larp_hle::settings`):
//! where each lies in the title's settings block, its type, the values
//! offered, and when a change reaches the picture.
//!
//! The block (0x6F8 bytes) is the one `frame_settings_mgr_apply` takes
//! and makes current: a profile part at +0x10 and the system part at
//! +0x450, whose graphics part is at +0x460, its advanced graphics part
//! at +0x4E0 and its video part at +0x628. Offsets here are of the
//! block, as read in the title's code.

/// The size of a settings block.
pub const BLOCK_SIZE: usize = 0x6F8;

/// How a field is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One byte, 0 or 1.
    Bool,
    U32,
    I32,
    F32,
}

/// What an option sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A field of the title's settings block, at this offset.
    Field { at: usize, kind: Kind },
    /// The render size while an upscaler of ours answers the title's, as
    /// a part of the output size (`apps/larp` `fsr_render_size`).
    UpscalerScale,
    /// The driver's low latency mode (`larp_gpu::reflex`): 0 off, 1 on,
    /// 2 on with boost.
    Reflex,
    /// What answers the title's upscaler (`larp_gpu::dlss`): 0 the
    /// title's own, 1 DLSS, 2 FSR.
    Upscaler,
    /// The upscaled picture's sharpening (`larp_gpu::sharpen`): 0 off
    /// to 1.
    Sharpening,
    /// Live exposure brightness offset in EV (`larp_gpu::planes`): -2.0 to +2.0.
    Exposure,
    /// The radar on a native ultrawide output (`larp_gpu::hud_layout`):
    /// 0 centered with the rest of the HUD, 1 at the screen's left edge.
    HudPlacement,
    /// The radar's size there (`larp_gpu::hud_layout`): 0.5 to 1.5.
    HudScale,
    /// The pictures frame generation makes to each of the title's frames
    /// (`larp_gpu::dlssfg`): 0 none, 1 to 3.
    FrameGeneration,
    /// What generates them (`larp_gpu::dlssfg`): 1 DLSS, 2 FSR.
    FrameGenerator,
    /// The levels below the title's choice every streamed texture is asked
    /// for (`larp_gpu::cardmem` `ask_texture_drop`): 0 to 2.
    TextureDetail,
    /// The title's first-person view (`larp_hle::firstperson`): 0 off,
    /// 1 on.
    FirstPerson,
    /// Opt-in NVAPI CPU-Visible VRAM (CVV) for NVIDIA GPUs with Resizable BAR /
    /// expanded BAR1 (> 256 MiB) when D3D12 `GPU_UPLOAD` is unavailable: 0 off, 1 on.
    NvapiCvv,
    /// A size, two u32 fields of the title's settings block: the width at
    /// `width_at`, the height at `height_at`. Its choices' values are
    /// [`size`]'s.
    OutputSize { width_at: usize, height_at: usize },
    /// The performance panel (`larp_gpu::overlay::perf`): where it goes,
    /// its size, what it shows and its background. Its choices' values
    /// are the panel's own numbers.
    Perf(Perf),
    /// The pads (`larp_hle` gameinput, `apps/larp` prompts): read once at
    /// the start, by the text of the choice.
    Pad(PadPart),
    /// Game options of the layer's own (`larp_hle`): [`Extra`].
    Extra(Extra),
    /// The monitor the window opens on (`larp_gpu::monitor`): 0 the primary
    /// one, else its number in Windows' order.
    Monitor,
    /// DLSS multi frame generation past 2x on RTX 40 cards
    /// (`larp_gpu::mfg_unlock`): 0 off, 1 on.
    MfgUnlock,
    /// The layer's cap on pictures shown a second (`larp_gpu::framecap`):
    /// 0 off, 1 auto (just under the monitor's refresh), else the number.
    FrameCap,
    /// The layer's frame pacing (`larp_gpu::framecap`): 0 the cap alone,
    /// 1 smooth.
    FramePacing,
    /// One setting of the HDR tone mapping before the interface
    /// (`larp_gpu::tonemap`, hdr-larp's): `field` its dword
    /// (`larp_gpu::tonemap::Field`), the tone mapper's with -1 for off.
    HdrTonemap { field: u8 },
    /// The video memory limit (`larp_gpu::cardmem::ask_percent`): 0 none, else
    /// 50 to 90 percent of the card's own memory.
    VramLimit,
    /// The kept textures' cap (`larp_gpu::mips::ask_kept`): MiB.
    KeptTextures,
    /// The automatic kept textures' cap
    /// (`larp_gpu::mips::ask_auto_cap`): 0 off, 1 on.
    KeptAutoCap,
    /// Read by the launcher, not the game: whether Play prepares the
    /// shaders first (`larp precompile`), by the text of the choice.
    Launcher,
}

/// A setting of the performance panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Perf {
    /// 0 top left to 5 bottom right.
    Position,
    /// In percent.
    Size,
    /// 0 full, 1 compact.
    Layout,
    /// 0 see-through, 1 solid.
    Background,
}

/// A setting of the pads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadPart {
    /// The title's button pictures (`LARP_PROMPTS`).
    Prompts,
    /// A DualSense's adaptive triggers (`LARP_DS_TRIGGERS`).
    Triggers,
    /// A DualSense's lightbar (`LARP_DS_LIGHTBAR`).
    Lightbar,
    /// The pads' motors (`LARP_RUMBLE`).
    Rumble,
    /// How strong a DualSense's trigger effects are (`LARP_DS_TRIGGER_STRENGTH`).
    TriggerStrength,
    /// A DualSense's haptics on its actuators (`LARP_DS_HAPTICS`).
    Haptics,
    /// The cursor hidden in fullscreen while a pad plays (`LARP_PAD_HIDES_CURSOR`).
    HidesCursor,
}

/// A game option of the layer's own (QoL ports for 1.2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extra {
    /// The first-person camera's horizontal field of view at 16:9, in
    /// degrees (`larp_hle::firstperson`): 0 the game's own, 70 to 120.
    FirstPersonFov,
    /// The pause menu's Exit Game (`larp_hle::exitgame`): read once at the
    /// start, 0 off, 1 on.
    ExitGame,
    /// A mouse look sensitivity of controls.ini's keyboard and mouse
    /// (`larp_hle` gameinput), taken at once: a multiplier, 0.1 to 5.
    MouseSens(MouseSens),
}

/// Which mouse look sensitivity: the base, or the one over it while aiming,
/// in a vehicle (a bicycle too) or in an aircraft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseSens {
    Look,
    Aim,
    Vehicle,
    Aircraft,
}

impl Target {
    /// The text of what the layer does with one of its own options left
    /// at default; `None` for a field of the title's, whose default is the
    /// title's value.
    pub const fn layer_default(self) -> Option<&'static str> {
        match self {
            Target::Field { .. } => None,
            Target::OutputSize { .. } => Some("auto: this display's size"),
            Target::Upscaler => Some("DLSS where the card has it, else FSR"),
            Target::UpscalerScale => Some("performance"),
            Target::Sharpening => Some("off"),
            Target::Exposure => Some("0.0 EV"),
            Target::HudPlacement => Some("centered"),
            Target::HudScale => Some("100%"),
            Target::Reflex => Some("off; on with frame generation"),
            Target::FrameGeneration => Some("off"),
            Target::FrameGenerator => Some("DLSS where the card has it, else FSR"),
            Target::TextureDetail => Some("full"),
            Target::FirstPerson => Some("off"),
            Target::NvapiCvv => Some("off"),
            Target::Perf(Perf::Position) => Some("top left"),
            Target::Perf(Perf::Size) => Some("100%"),
            Target::Perf(Perf::Layout) => Some("full"),
            Target::Perf(Perf::Background) => Some("see-through"),
            Target::Pad(PadPart::Prompts) => Some("PlayStation with a DualSense or DS4, else Xbox"),
            Target::Pad(PadPart::Triggers) => Some("on with a DualSense at the start"),
            Target::Pad(PadPart::Lightbar) => Some("the game's colours with a PlayStation pad at the start"),
            Target::Pad(PadPart::Rumble) => Some("on"),
            Target::Pad(PadPart::TriggerStrength) => Some("100%"),
            Target::Pad(PadPart::Haptics) => Some("off"),
            Target::Extra(Extra::FirstPersonFov) => Some("the game's"),
            Target::Extra(Extra::ExitGame) => Some("off"),
            Target::Extra(Extra::MouseSens(_)) => Some("controls.ini's, else 1"),
            Target::Pad(PadPart::HidesCursor) => Some("off"),
            Target::Monitor => Some("primary"),
            Target::MfgUnlock => Some("off"),
            Target::FrameCap => Some("off"),
            Target::FramePacing => Some("cap"),
            Target::HdrTonemap { field: 0 } => Some("off"),
            Target::HdrTonemap { field: 1 } => Some("the display's peak"),
            Target::HdrTonemap { .. } => Some("neutral (hdr-larp's Reference preset)"),
            Target::VramLimit => Some("off: the system's budget"),
            Target::KeptTextures => Some("a 24th of the target (128 MB to 1 GB)"),
            Target::KeptAutoCap => Some("on"),
            Target::Launcher => Some("auto"),
        }
    }

    /// Whether it sets fields of the title's settings block (else it is one
    /// of the layer's own options).
    pub const fn in_block(self) -> bool {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => true,
            Target::UpscalerScale
            | Target::Reflex
            | Target::Upscaler
            | Target::Sharpening
            | Target::HudPlacement
            | Target::HudScale
            | Target::Exposure
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::FirstPerson
            | Target::NvapiCvv
            | Target::Perf(_)
            | Target::Pad(_)
            | Target::Extra(_)
            | Target::Monitor
            | Target::MfgUnlock
            | Target::FrameCap
            | Target::FramePacing
            | Target::HdrTonemap { .. }
            | Target::VramLimit
            | Target::KeptTextures
            | Target::KeptAutoCap
            | Target::Launcher => false,
        }
    }
}

/// A size as one number, a [`Choice`]'s value for [`Target::OutputSize`]:
/// width x 65536 + height. Both sides are below 65536, so the number is
/// below 2^32 and an f64 holds it exactly; [`size_of`] gives the two back.
pub const fn size(width: u32, height: u32) -> f64 {
    (width as u64 * 65536 + height as u64) as f64
}

/// The width and the height of a number made by [`size`].
pub fn size_of(v: f64) -> (u32, u32) {
    let n = v as u64;
    ((n >> 16) as u32, (n & 0xFFFF) as u32)
}

/// When a changed value reaches the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// While it runs: the title does not list the field among those
    /// whose change needs a restart (`frame_settings_needs_restart_cmp`),
    /// and the change goes the way the title's own changes go (its
    /// settings manager's set, then its commit at the manager's update).
    Now,
    /// While it runs, by the title's frame reset: the title lists the
    /// field among those whose change it keeps apart
    /// (`frame_settings_needs_restart_cmp`). Its settings manager's set
    /// puts such a change into its restart-pending block and asks for a
    /// frame reset; at the next frame boundary the render thread commits
    /// the block, gives the alias pool back, runs the 48 callbacks that
    /// make the targets, pools and passes again from the current
    /// settings, and builds the pool anew (the frame reset).
    /// The change goes to the same set as one that takes
    /// effect at once.
    Reset,
    /// At the next start, for the reason given: the field's only reader
    /// runs once. An option declared so is given at the launch alone
    /// ([`Setting::at_launch`]).
    Start(&'static str),
    /// At the next start, for the reason given, as [`When::Start`]; but in
    /// the file and the menu (marked RESTART there): what reads it at the
    /// start reads the file's value.
    Restart(&'static str),
}

/// A page of the menu: the options of one topic ([`Setting::topic`]). The
/// file keeps its sections ([`Page`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Display,
    Upscaling,
    RayTracing,
    /// The title's own detail settings that belong to no other topic.
    Detail,
    FrameGeneration,
    Controller,
    PerfOverlay,
}

/// The topics in the menu's order.
pub const TOPICS: [Topic; 7] =
    [Topic::Display, Topic::Upscaling, Topic::RayTracing, Topic::Detail, Topic::FrameGeneration, Topic::Controller, Topic::PerfOverlay];

impl Topic {
    /// The page's name in the menu's rail and title.
    pub const fn name(self) -> &'static str {
        match self {
            Topic::Display => "Display",
            Topic::Upscaling => "Upscaling",
            Topic::RayTracing => "Ray tracing",
            Topic::Detail => "Detail",
            Topic::FrameGeneration => "Frame generation",
            Topic::Controller => "Controller",
            Topic::PerfOverlay => "Performance overlay",
        }
    }

    /// The line beside the page's title.
    pub const fn hint(self) -> &'static str {
        match self {
            Topic::Display => "Output, frame pacing and the picture",
            Topic::Upscaling => "DLSS, Ray Reconstruction, FSR",
            Topic::RayTracing => "Settings that break shadows are not offered",
            Topic::Detail => "The game's own detail settings, most untested here",
            Topic::FrameGeneration => "Extra frames in between (not counted as game fps)",
            Topic::Controller => "Pads, prompts, DualSense, mouse",
            Topic::PerfOverlay => "Move and size the panel (F1 or F9 shows it)",
        }
    }
}

/// The page of the menu and the section of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Fields whose effect was read in the title's code, and the layer's
    /// own option.
    Picture,
    /// Fields the title reads whose effect on this host is not known.
    Untested,
}

/// One value offered: its text in the file and the menu, and the number
/// stored (as the field's kind; for one of the layer's own options, as its
/// [`Target`] says).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub text: &'static str,
    pub value: f64,
}

/// One option: of the file and the menu, or given at the launch alone
/// ([`Setting::at_launch`]).
#[derive(Debug, Clone, Copy)]
pub struct Setting {
    /// The file's key (ours, not the title's); the option's name in the log.
    pub key: &'static str,
    pub page: Page,
    pub label: &'static str,
    /// What it does, in one line.
    pub about: &'static str,
    pub target: Target,
    pub choices: &'static [Choice],
    pub when: When,
    /// An environment variable that sets the same thing and wins over
    /// the file.
    pub env: Option<&'static str>,
}

impl Setting {
    /// The menu page the option is on.
    pub fn topic(&self) -> Topic {
        match self.target {
            Target::Perf(_) => return Topic::PerfOverlay,
            Target::Pad(_) | Target::Extra(Extra::MouseSens(_)) => return Topic::Controller,
            Target::Extra(_) => return Topic::Display,
            _ => {}
        }
        match self.key {
            "resolution" | "frame_rate" | "sync_interval" | "desired_fps" | "exposure" | "gamma" | "hud_placement" | "hud_scale"
            | "first_person" | "prepare_shaders" | "motion_blur" | "motion_blur_limit" | "motion_blur_scale" | "monitor" | "frame_cap"
            | "frame_pacing" => Topic::Display,
            "hdr_tonemap" | "hdr_peak_nits" | "hdr_game_nits" | "hdr_black_floor" | "hdr_highlights" | "hdr_shadows" | "hdr_contrast" | "hdr_saturation" | "hdr_vignette" => Topic::Display,
            "upscaler" | "upscaler_mode" | "upscaler_sharpening" | "scaling_mode" | "taa" | "sharpen_intensity" | "texture_detail" => {
                Topic::Upscaling
            }
            "rt_directional_shadows" | "rt_local_shadows" | "rt_lod_light_shadows" | "rt_dynamic_shadows" | "shadow_soft_shadows"
            | "bvh_quality" => Topic::RayTracing,
            "frame_generation" | "frame_generator" | "reflex" | "dlss_mfg_unlock" => Topic::FrameGeneration,
            _ => Topic::Detail,
        }
    }

    /// Whether the option is given at the launch alone, by its environment
    /// variable: one the title takes only at its start ([`When::Start`]).
    /// It is in neither the file nor the menu, where a choice would do
    /// nothing until the game is started again; what starts the game names
    /// it.
    pub const fn at_launch(&self) -> bool {
        matches!(self.when, When::Start(_))
    }
}

/// An option given at the launch alone has a variable to be given by.
const _: () = {
    let mut i = 0;
    while i < SETTINGS.len() {
        assert!(!SETTINGS[i].at_launch() || SETTINGS[i].env.is_some());
        i += 1;
    }
};

const fn c(text: &'static str, value: f64) -> Choice {
    Choice { text, value }
}

const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
/// A mouse look sensitivity's multipliers (the launcher's rows offer the same).
const MOUSE_SENS: &[Choice] =
    &[c("0.1", 0.1), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.25", 1.25), c("1.5", 1.5), c("2", 2.0), c("3", 3.0)];
/// The title's quality levels (its enum table 0x146D70D18 also has
/// Custom 4 and Special 5, which are not offered).
const QUALITY: &[Choice] = &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("ultra", 3.0)];
/// Medium and up only (owner, 2026-12-06): the title's own value is Low. The 16 x 16 tile
/// blocks on lit floors, walls and people are not this setting's doing (seen at Medium too);
/// ISSUES.md tracks them.
const QUALITY_MEDIUM_UP: &[Choice] = &[c("medium", 1.0), c("high", 2.0), c("ultra", 3.0)];

const fn field(at: usize, kind: Kind) -> Target {
    Target::Field { at, kind }
}

const fn untested(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    at: usize,
    kind: Kind,
    choices: &'static [Choice],
    when: When,
) -> Setting {
    Setting { key, page: Page::Untested, label, about, target: field(at, kind), choices, when, env: None }
}

/// Every option: those of the file and the menu in their order there, and
/// the one given at the launch alone. Left out of the
/// title's graphics, advanced graphics and video parts: what the layer's
/// presentation decides on this host (adapter and output, the other
/// resolutions, refresh rate, the window, triple buffering) and the HDR
/// fields (the layer's swap chain is not an HDR one).
pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "resolution",
        page: Page::Picture,
        label: "Resolution",
        about: "Output size the title renders at: its window, its back buffers and the targets sized from the output (the render size is a part of it). auto: this display's size. Any WxH works in the file (1440p, 4k too); odd sides are rounded (larp_hle::settings::resolution).",
        // Any size but the title's own five (these, the display's modes and
        // any `WxH` given, `larp_hle::settings::resolution`) is made the
        // title's own mode by `apps/larp` `ultrawide_output`.
        // video.resolutionFullscreen: frame_settings_fill_device_cfg copies
        // it into the device config and takes the mode of that size from
        // the title's own fixed list (these five sizes; one not in it
        // becomes a listed one there, while the frame resets take the
        // setting as it is). rdev_init makes the window and the back
        // buffers at the config's size, once; nothing makes the back
        // buffers again for a changed size.
        target: Target::OutputSize { width_at: 0x654, height_at: 0x658 },
        // The run's list is `resolution::setting`'s: auto's value is the
        // display's size, and the display's own modes join these.
        choices: &[
            c("auto", 0.0),
            c("7680x4320", size(7680, 4320)),
            c("7680x2160", size(7680, 2160)),
            c("5120x2880", size(5120, 2880)),
            c("5120x2160", size(5120, 2160)),
            c("3840x2400", size(3840, 2400)),
            c("3840x2160", size(3840, 2160)),
            c("5120x1440", size(5120, 1440)),
            c("3840x1600", size(3840, 1600)),
            c("3440x1440", size(3440, 1440)),
            c("2560x1600", size(2560, 1600)),
            c("3840x1080", size(3840, 1080)),
            c("2560x1440", size(2560, 1440)),
            c("2560x1080", size(2560, 1080)),
            c("1920x1200", size(1920, 1200)),
            c("1920x1080", size(1920, 1080)),
            c("1664x936", size(1664, 936)),
            c("1280x720", size(1280, 720)),
        ],
        when: When::Restart("the title makes its window and back buffers at this size once, at start"),
        env: Some("LARP_RESOLUTION"),
    },
    Setting {
        key: "frame_rate",
        page: Page::Picture,
        label: "Frame-rate cap",
        about: "Frames a second the title aims for: the frame interval it asks for and the least step of its game clock.",
        // video.frameRateLimit: frame_settings_apply_display_q makes the
        // target interval and the game timer's least step from it at
        // every apply.
        target: field(0x660, Kind::U32),
        choices: &[c("30", 30.0), c("40", 40.0), c("60", 60.0)],
        when: When::Now,
        env: Some("LARP_FRAME_RATE"),
    },
    Setting {
        key: "upscaler",
        page: Page::Picture,
        label: "Upscaler",
        about: "What upscales the picture: NVIDIA DLSS, or AMD FSR (FSR 4 on the AMD cards that have it, else FSR 3.1), in place of the title's own, which renders at two thirds of the output size (off). dlss-rr: DLSS Ray Reconstruction (denoises and upscales from the G-buffer's guides; Super Resolution stands in where they or the camera are missing). DLSS and dlss-rr on a card without them (AMD, Intel) give FSR. dittosr: DittoSR (its folder dittosr beside larp.exe, or LARP_DITTOSR_PATH; not shipped with larp).",
        target: Target::Upscaler,
        choices: &[c("off", 0.0), c("dlss", 1.0), c("fsr", 2.0), c("dlss-rr", 3.0), c("dittosr", 4.0)],
        when: When::Reset,
        env: Some("LARP_UPSCALER"),
    },
    Setting {
        key: "upscaler_mode",
        page: Page::Picture,
        label: "Upscaler mode",
        about: "Render size while DLSS or FSR upscales, each side as a part of the output's: DLAA 1.0 (the output's size, anti-aliasing only), quality 0.667, balanced 0.58, performance 0.5, ultra performance 0.333, to the nearest multiple of 16 pixels.",
        target: Target::UpscalerScale,
        choices: &[
            c("dlaa", 1.0),
            c("ultra quality", 0.77),
            c("quality", 2.0 / 3.0),
            c("balanced", 0.58),
            c("performance", 0.5),
            c("ultra performance", 1.0 / 3.0),
        ],
        when: When::Reset,
        env: Some("LARP_UPSCALER_SCALE"),
    },
    Setting {
        key: "upscaler_sharpening",
        page: Page::Picture,
        label: "Upscaler sharpening",
        about: "Sharpening of the upscaled picture: FSR's own under FSR, NVIDIA Image Scaling's under DLSS, none with the title's own upscaler. The title's own sharpening never runs with an upscaler.",
        target: Target::Sharpening,
        choices: &[
            c("off", 0.0),
            c("0.1", 0.1),
            c("0.2", 0.2),
            c("0.3", 0.3),
            c("0.4", 0.4),
            c("0.5", 0.5),
            c("0.6", 0.6),
            c("0.7", 0.7),
            c("0.8", 0.8),
            c("0.9", 0.9),
            c("1", 1.0),
        ],
        when: When::Now,
        env: Some("LARP_SHARPENING"),
    },
    Setting {
        key: "hud_placement",
        page: Page::Picture,
        label: "HUD placement",
        about: "Experimental radar placement on native ultrawide output.",
        target: Target::HudPlacement,
        choices: &[c("centered", 0.0), c("screen edges", 1.0)],
        when: When::Now,
        env: Some("LARP_HUD_PLACEMENT"),
    },
    Setting {
        key: "hud_scale",
        page: Page::Picture,
        label: "HUD scale",
        about: "Experimental radar size, anchored at the bottom left.",
        target: Target::HudScale,
        choices: &[c("50%", 0.5), c("75%", 0.75), c("100%", 1.0), c("125%", 1.25), c("150%", 1.5)],
        when: When::Now,
        env: Some("LARP_HUD_SCALE"),
    },
    Setting {
        key: "exposure",
        page: Page::Picture,
        label: "Exposure (EV)",
        about: "Live brightness offset in EV for the finished picture (-2.0 to +2.0 EV). Works immediately without restarting.",
        target: Target::Exposure,
        choices: &[
            c("-2.0", -2.0),
            c("-1.5", -1.5),
            c("-1.0", -1.0),
            c("-0.75", -0.75),
            c("-0.5", -0.5),
            c("-0.25", -0.25),
            c("0.0", 0.0),
            c("+0.25", 0.25),
            c("+0.5", 0.5),
            c("+0.75", 0.75),
            c("+1.0", 1.0),
            c("+1.5", 1.5),
            c("+2.0", 2.0),
        ],
        when: When::Now,
        env: Some("LARP_EXPOSURE"),
    },
    Setting {
        key: "frame_generation",
        page: Page::Picture,
        label: "Frame generation",
        about: "Pictures generated between the title's frames: one, two or three to each (2x to 4x; FSR makes one). Needs DLSS or FSR upscaling.",
        target: Target::FrameGeneration,
        choices: &[c("off", 0.0), c("2x", 1.0), c("3x", 2.0), c("4x", 3.0)],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATION"),
    },
    Setting {
        key: "frame_generator",
        page: Page::Picture,
        label: "Frame generator",
        about: "What generates the pictures between the title's frames: NVIDIA DLSS frame generation (RTX 40 and 50 cards; 3x and 4x on RTX 50; through NGX, shown and paced by the layer, or through NVIDIA Streamline with LARP_FG_BACKEND=streamline) AMD FSR's (any card; shown by the layer), or MVFG, the layer's own from the title's motion vectors (any card, up to 4x), or Skodar: DLSS frame generation through NVIDIA Streamline, whose swap chain shows and paces the frames (RTX 40 and 50; Streamline's files in the streamline folder; taken at the next start). Each works with either upscaler; DLSS on an AMD or Intel card gives FSR's.",
        target: Target::FrameGenerator,
        choices: &[c("dlss", 1.0), c("fsr", 2.0), c("mvfg", 3.0), c("ditto", 4.0), c("skodar", 5.0)],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATOR"),
    },
    Setting {
        key: "dlss_mfg_unlock",
        page: Page::Picture,
        label: "RTX 40: DLSS 3x and 4x",
        about: "Lets DLSS frame generation make 3x and 4x on RTX 40 cards, through Streamline or Skodar: NVIDIA's model and Streamline are changed in memory, never on disk, and nothing changes where their versions do not match. RTX 40 has no hardware frame pacing past 2x; RTX 50 has 3x and 4x already. Taken at the next start (CNF's larp, after dashdogy's MFG Unlocker).",
        target: Target::MfgUnlock,
        choices: SWITCH,
        when: When::Restart("Streamline's maximum is read at its start"),
        env: Some("LARP_DLSSG_UNLOCK"),
    },
    Setting {
        key: "reflex",
        page: Page::Picture,
        label: "NVIDIA Reflex",
        about: "The driver starts each frame's game tick as late as the card can take the frame, so what the pad does shows sooner. Boost also holds the card at its highest clock. NVIDIA cards.",
        target: Target::Reflex,
        choices: &[c("off", 0.0), c("on", 1.0), c("boost", 2.0)],
        when: When::Now,
        env: Some("LARP_REFLEX"),
    },
    Setting {
        key: "texture_detail",
        page: Page::Picture,
        label: "Texture detail",
        about: "Streamed textures one or two levels coarser than the title asks for, at every distance: each level down takes about three quarters off the nearest textures' memory on the card. For a card whose memory fills (the VRAM row of the performance panel, F1 or F9).",
        target: Target::TextureDetail,
        choices: &[c("full", 0.0), c("1 level down", 1.0), c("2 levels down", 2.0)],
        when: When::Now,
        env: Some("LARP_TEXTURE_DETAIL"),
    },
    Setting {
        key: "first_person",
        page: Page::Picture,
        label: "First-person view",
        about: "The view from the character's eyes, on foot and driving (the title has it, no control of its reaches it). F7 switches it too (LARP_FIRST_PERSON_KEY names another key, or off). Game build 1.0.2.1 only.",
        target: Target::FirstPerson,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_FIRST_PERSON"),
    },
    Setting {
        key: "first_person_fov",
        page: Page::Picture,
        label: "First-person field of view",
        about: "The first-person camera's horizontal field of view, in degrees at 16:9 (wider screens see more at the sides); aiming and sprinting zoom keep their share of it. game leaves the game's own. Game build 1.0.2.1 only (larpcity/larp #1871 by reqlay).",
        target: Target::Extra(Extra::FirstPersonFov),
        choices: &[
            c("game", 0.0),
            c("70", 70.0),
            c("75", 75.0),
            c("80", 80.0),
            c("85", 85.0),
            c("90", 90.0),
            c("95", 95.0),
            c("100", 100.0),
            c("105", 105.0),
            c("110", 110.0),
            c("115", 115.0),
            c("120", 120.0),
        ],
        when: When::Now,
        env: Some("LARP_FIRST_PERSON_FOV"),
    },
    Setting {
        key: "mouse_sensitivity",
        page: Page::Picture,
        label: "Mouse look sensitivity",
        about: "How far the camera turns for a mouse movement with controls.ini's keyboard and mouse: 1 is 0.086 degrees a mouse count (0.1 for a mouse of very high DPI). Taken at once; controls.ini's sensitivity where left at default.",
        target: Target::Extra(Extra::MouseSens(MouseSens::Look)),
        choices: MOUSE_SENS,
        when: When::Now,
        env: Some("LARP_MOUSE_SENS"),
    },
    Setting {
        key: "aim_sensitivity",
        page: Page::Picture,
        label: "Mouse aiming sensitivity",
        about: "The look sensitivity times this while aiming on foot (the right mouse button held); a scope's zoom slows it further, as the game does. Taken at once; controls.ini's aim_sensitivity where left at default.",
        target: Target::Extra(Extra::MouseSens(MouseSens::Aim)),
        choices: MOUSE_SENS,
        when: When::Now,
        env: Some("LARP_MOUSE_SENS_AIM"),
    },
    Setting {
        key: "vehicle_sensitivity",
        page: Page::Picture,
        label: "Mouse vehicle sensitivity",
        about: "The look sensitivity times this in a car, on a motorbike, a boat or a bicycle. Taken at once; controls.ini's vehicle_sensitivity where left at default.",
        target: Target::Extra(Extra::MouseSens(MouseSens::Vehicle)),
        choices: MOUSE_SENS,
        when: When::Now,
        env: Some("LARP_MOUSE_SENS_VEHICLE"),
    },
    Setting {
        key: "aircraft_sensitivity",
        page: Page::Picture,
        label: "Mouse aircraft sensitivity",
        about: "The look sensitivity times this in a plane, a helicopter or a blimp. Taken at once; controls.ini's aircraft_sensitivity where left at default.",
        target: Target::Extra(Extra::MouseSens(MouseSens::Aircraft)),
        choices: MOUSE_SENS,
        when: When::Now,
        env: Some("LARP_MOUSE_SENS_AIRCRAFT"),
    },
    Setting {
        key: "exit_game",
        page: Page::Picture,
        label: "Exit Game in the pause menu",
        about: "Pause, Game shows the game's own Exit item (hidden on consoles); after its Quit Game warning the game closes to the desktop as the window's close button closes it, instead of loading the last save. Game build 1.0.2.1 only (larpcity/larp #613 by muhammed-aksoy).",
        target: Target::Extra(Extra::ExitGame),
        choices: SWITCH,
        when: When::Restart("the pause menu's hook is placed once, at the start"),
        env: Some("LARP_EXIT_GAME"),
    },
    Setting {
        key: "frame_cap",
        page: Page::Picture,
        label: "Pictures-shown cap",
        about: "The layer's cap on the pictures the screen shows a second, frame generation's included (the game's own frame-rate cap above holds the game's frames): off; auto, just under the monitor's refresh (144 Hz: 138) so variable refresh (G-SYNC, FreeSync) stays in its range; or a number. LARP_FRAME_CAP also takes any number from 30 to 360 (larp-frontier).",
        target: Target::FrameCap,
        choices: &[
            c("off", 0.0),
            c("auto", 1.0),
            c("60", 60.0),
            c("90", 90.0),
            c("120", 120.0),
            c("138", 138.0),
            c("144", 144.0),
            c("165", 165.0),
            c("225", 225.0),
            c("240", 240.0),
        ],
        when: When::Restart("read once, at the first present"),
        env: Some("LARP_FRAME_CAP"),
    },
    Setting {
        key: "frame_pacing",
        page: Page::Picture,
        label: "Frame pacing",
        about: "cap: the game runs as fast as it can under the caps. smooth: its frames are held to the time they have lately taken, so they come at one even rate (and frame generation's pictures with them), at some cost in average frame rate where they are uneven (larp-frontier).",
        target: Target::FramePacing,
        choices: &[c("cap", 0.0), c("smooth", 1.0)],
        when: When::Restart("read once, at the first present"),
        env: Some("LARP_FRAME_PACING"),
    },
    Setting {
        key: "hdr_tonemap",
        page: Page::Picture,
        label: "HDR tone mapper",
        about: "Tone mapping and grading of the game's HDR scene before its HUD (hdr-larp's, after RenoDX; built in). RenoDRT is the reference; game keeps the game's own curve with the grading below; off leaves the game's picture untouched. Only with HDR on, and only where a tone mapper was chosen at the start (its shaders are read then); the rows below change at once (larp-frontier).",
        target: Target::HdrTonemap { field: 0 },
        choices: &[c("off", -1.0), c("game", 0.0), c("renodrt", 1.0), c("aces", 2.0), c("dice", 3.0), c("reinhard", 4.0)],
        when: When::Now,
        env: Some("LARP_HDR_TONEMAP"),
    },
    Setting {
        key: "hdr_peak_nits",
        page: Page::Picture,
        label: "HDR tone mapper peak",
        about: "The brightest the tone mapper lets highlights go, in nits; display: what Windows reports for the monitor (or LARP_HDR_MAX_NITS). Run Windows HDR Calibration for it to be right.",
        target: Target::HdrTonemap { field: 1 },
        choices: &[c("display", 0.0), c("400", 400.0), c("600", 600.0), c("800", 800.0), c("1000", 1000.0), c("1500", 1500.0), c("2000", 2000.0), c("4000", 4000.0)],
        when: When::Now,
        env: Some("LARP_HDR_PEAK_NITS"),
    },
    Setting {
        key: "hdr_game_nits",
        page: Page::Picture,
        label: "HDR scene paper white",
        about: "How bright the scene's white is, in nits (203 the reference). The HUD's own is LARP_HDR_PAPER_WHITE.",
        target: Target::HdrTonemap { field: 2 },
        choices: &[c("150", 150.0), c("175", 175.0), c("203", 203.0), c("250", 250.0), c("300", 300.0)],
        when: When::Now,
        env: Some("LARP_HDR_GAME_NITS"),
    },
    Setting {
        key: "hdr_black_floor",
        page: Page::Picture,
        label: "HDR black floor",
        about: "Lowers raised blacks toward true black without crushing shadows (OLEDs: 0.05 to 0.2).",
        target: Target::HdrTonemap { field: 11 },
        choices: &[c("0", 0.0), c("0.05", 0.05), c("0.1", 0.1), c("0.15", 0.15), c("0.2", 0.2), c("0.3", 0.3)],
        when: When::Now,
        env: Some("LARP_HDR_FLARE"),
    },
    Setting {
        key: "hdr_highlights",
        page: Page::Picture,
        label: "HDR highlights",
        about: "Highlight gain (1 neutral).",
        target: Target::HdrTonemap { field: 5 },
        choices: &[c("0.5", 0.5), c("0.75", 0.75), c("0.9", 0.9), c("1", 1.0), c("1.1", 1.1), c("1.25", 1.25), c("1.5", 1.5)],
        when: When::Now,
        env: Some("LARP_HDR_HIGHLIGHTS"),
    },
    Setting {
        key: "hdr_shadows",
        page: Page::Picture,
        label: "HDR shadows",
        about: "Shadow lift or depth (1 neutral).",
        target: Target::HdrTonemap { field: 6 },
        choices: &[c("0.5", 0.5), c("0.75", 0.75), c("0.9", 0.9), c("1", 1.0), c("1.1", 1.1), c("1.25", 1.25), c("1.5", 1.5)],
        when: When::Now,
        env: Some("LARP_HDR_SHADOWS"),
    },
    Setting {
        key: "hdr_contrast",
        page: Page::Picture,
        label: "HDR contrast",
        about: "Contrast around mid grey (1 neutral).",
        target: Target::HdrTonemap { field: 7 },
        choices: &[c("0.75", 0.75), c("0.9", 0.9), c("1", 1.0), c("1.1", 1.1), c("1.25", 1.25)],
        when: When::Now,
        env: Some("LARP_HDR_CONTRAST"),
    },
    Setting {
        key: "hdr_saturation",
        page: Page::Picture,
        label: "HDR saturation",
        about: "Global saturation (1 neutral).",
        target: Target::HdrTonemap { field: 8 },
        choices: &[c("0.75", 0.75), c("0.9", 0.9), c("1", 1.0), c("1.1", 1.1), c("1.25", 1.25)],
        when: When::Now,
        env: Some("LARP_HDR_SATURATION"),
    },
    Setting {
        key: "hdr_vignette",
        page: Page::Picture,
        label: "HDR vignette",
        about: "The game's vignette in the tone mapped picture: 0 removed (hdr-larp's reference), 1 as the game draws it.",
        target: Target::HdrTonemap { field: 14 },
        choices: &[c("0", 0.0), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0)],
        when: When::Now,
        env: Some("LARP_HDR_VIGNETTE"),
    },
    Setting {
        key: "vram_limit",
        page: Page::Picture,
        label: "Video memory limit",
        about: "Keeps larp under a share of the card's own memory: its kept textures and pools stay under it, leaving room for OBS, a browser or a second program. Off: the budget Windows gives. Taken at once; Windows' budget still holds where it is lower, and the memory watch may hold it lower for a while. The game's own streaming is not changed (larp-frontier).",
        target: Target::VramLimit,
        choices: &[c("off", 0.0), c("90%", 90.0), c("85%", 85.0), c("80%", 80.0), c("75%", 75.0), c("70%", 70.0), c("65%", 65.0), c("60%", 60.0), c("55%", 55.0), c("50%", 50.0)],
        when: When::Now,
        env: Some("LARP_CARD_BUDGET_PERCENT"),
    },
    Setting {
        key: "kept_textures",
        page: Page::Picture,
        label: "Kept texture cache",
        about: "The most video memory the cache of texture detail the game let go may keep. By default a 24th of the target (128 MB to 1 GB), on every card since 1.2.4.1. Taken at the next start (DelusionFix 1.6.0, larp-frontier).",
        target: Target::KeptTextures,
        choices: &[c("2 GB", 2048.0), c("4 GB", 4096.0), c("8 GB", 8192.0), c("16 GB", 16384.0)],
        when: When::Restart("read once, at the first trim"),
        env: Some("LARP_KEPT_MAX_MB"),
    },
    Setting {
        key: "kept_auto_cap",
        page: Page::Picture,
        label: "Automatic kept texture cap",
        about: "The texture cache is capped by default (a 24th of the target, 128 MB to 1 GB) so it does not crowd out what the game streams nor grow for hours on large cards; off keeps as much as the budget leaves. Taken at the next start (larp-frontier).",
        target: Target::KeptAutoCap,
        choices: SWITCH,
        when: When::Restart("read once, at the first trim"),
        env: Some("LARP_KEPT_AUTO_CAP"),
    },
    Setting {
        key: "monitor",
        page: Page::Picture,
        label: "Monitor",
        about: "The monitor the game's window opens on, in its middle: primary (where Windows puts it), or its number in Windows' order (Settings > System > Display). LARP_MONITOR also takes a device name such as \\\\.\\DISPLAY2.",
        target: Target::Monitor,
        choices: &[c("primary", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)],
        when: When::Restart("the window is made once, at the start"),
        env: Some("LARP_MONITOR"),
    },
    Setting {
        key: "prepare_shaders",
        page: Page::Picture,
        label: "Prepare shaders before play",
        about: "The launcher's Play first makes the game's shaders and pipelines with the game closed, on every core, so the game does not stutter making them. Auto: only when something changed (first install, a larp, game or driver update, new pipelines the last session used). On: a full check at every Play. Off: the game makes them itself while it plays.",
        target: Target::Launcher,
        choices: &[c("auto", 0.0), c("on", 1.0), c("off", 2.0)],
        when: When::Restart("the launcher reads it at the next Play"),
        env: None,
    },
    Setting {
        key: "button_prompts",
        page: Page::Picture,
        label: "Button prompts",
        about: "The button pictures in the game's prompts: auto shows PlayStation symbols when a DualSense or DualShock 4 is connected at the start, else Xbox's; keys shows the keyboard keys controls.ini binds; last follows the input used last (key caps after the keyboard or mouse, the pad's pictures after a pad) in each menu or HUD part loaded after the switch.",
        target: Target::Pad(PadPart::Prompts),
        choices: &[c("auto", 0.0), c("xbox", 1.0), c("playstation", 2.0), c("keys", 3.0), c("last", 4.0)],
        when: When::Restart("the title loads its button pictures once, at start"),
        env: Some("LARP_PROMPTS"),
    },
    Setting {
        key: "ds_triggers",
        page: Page::Picture,
        label: "Adaptive triggers",
        about: "A DualSense's adaptive triggers carry the game's effects (the PlayStation version's resistance and trigger rumble). By default on while a DualSense is connected, also one plugged in or woken after the start.",
        target: Target::Pad(PadPart::Triggers),
        choices: &[c("on", 1.0), c("off", 0.0)],
        when: When::Restart("read once, when the pads are first opened"),
        env: Some("LARP_DS_TRIGGERS"),
    },
    Setting {
        key: "pad_rumble",
        page: Page::Picture,
        label: "Rumble",
        about: "The controller's vibration motors (a DualSense's and DualShock 4's too). Off keeps every pad still. While the game is not the window in front the motors stop.",
        target: Target::Pad(PadPart::Rumble),
        choices: &[c("on", 1.0), c("off", 0.0)],
        when: When::Restart("read once, when the pads are first opened"),
        env: Some("LARP_RUMBLE"),
    },
    Setting {
        key: "ds_trigger_strength",
        page: Page::Picture,
        label: "Trigger strength",
        about: "How hard a DualSense's adaptive triggers push back: the game's own strength, or three quarters, half or a quarter of it. Every effect stays, only weaker.",
        target: Target::Pad(PadPart::TriggerStrength),
        choices: &[c("100%", 100.0), c("75%", 75.0), c("50%", 50.0), c("25%", 25.0)],
        when: When::Restart("read once, when the pads are first opened"),
        env: Some("LARP_DS_TRIGGER_STRENGTH"),
    },
    Setting {
        key: "ds_haptics",
        page: Page::Picture,
        label: "Haptics",
        about: "A DualSense on USB plays the PlayStation version's haptic effects on its actuators (the game's PadHaptics sounds, through the controller's audio device). Off by default; Bluetooth has no such device.",
        target: Target::Pad(PadPart::Haptics),
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Restart("hooked once, at the start"),
        env: Some("LARP_DS_HAPTICS"),
    },
    Setting {
        key: "ds_lightbar",
        page: Page::Picture,
        label: "Light bar",
        about: "The light bar of a DualSense or DualShock 4: by default the game's colours (the PlayStation version's magenta, police red and blue) while a PlayStation pad is connected (also one plugged in later); a colour picked stays fixed; off leaves it as the pad has it. LARP_DS_LIGHTBAR also takes any #RRGGBB.",
        target: Target::Pad(PadPart::Lightbar),
        choices: &[c("magenta", 0.0), c("red", 1.0), c("amber", 2.0), c("white", 3.0), c("off", 4.0)],
        when: When::Restart("read once, when the pads are first opened"),
        env: Some("LARP_DS_LIGHTBAR"),
    },
    Setting {
        key: "pad_hides_cursor",
        page: Page::Picture,
        label: "Hide cursor on controller",
        about: "In fullscreen the mouse cursor hides while a pad plays; moving the mouse, a mouse button or a key shows it again (CNF's larp, by way of larp-frontier).",
        target: Target::Pad(PadPart::HidesCursor),
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Restart("read once, when the pads are first opened"),
        env: Some("LARP_PAD_HIDES_CURSOR"),
    },
    Setting {
        key: "perf_position",
        page: Page::Picture,
        label: "Position",
        about: "Where the performance panel (F1 or F9) sits on the picture. It moves at once.",
        target: Target::Perf(Perf::Position),
        choices: &[
            c("top left", 0.0),
            c("top centre", 1.0),
            c("top right", 2.0),
            c("bottom left", 3.0),
            c("bottom centre", 4.0),
            c("bottom right", 5.0),
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "perf_size",
        page: Page::Picture,
        label: "Size",
        about: "The performance panel's size: its text is drawn at that size, sharp at every one.",
        target: Target::Perf(Perf::Size),
        choices: &[c("75%", 75.0), c("100%", 100.0), c("125%", 125.0), c("150%", 150.0), c("175%", 175.0), c("200%", 200.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "perf_layout",
        page: Page::Picture,
        label: "Layout",
        about: "Full: frame rate, the frames' graph, lows, the card, the processor (the game's share and the system's), memory and pipelines. Compact: the frame rate, the game's processor share and the frame time.",
        target: Target::Perf(Perf::Layout),
        choices: &[c("full", 0.0), c("compact", 1.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "perf_background",
        page: Page::Picture,
        label: "Background",
        about: "See-through lets the game show behind the performance panel; solid hides it.",
        target: Target::Perf(Perf::Background),
        choices: &[c("see-through", 0.0), c("solid", 1.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "scaling_mode",
        page: Page::Picture,
        label: "Render scale (title's)",
        about: "The title's own render size as a part of the output size; while DLSS or FSR upscales its size is used instead.",
        // advancedGraphics.scalingMode: frame_render_ratio_by_mode_q.
        target: field(0x594, Kind::I32),
        choices: &[
            c("1/1", 0.0),
            c("1/2", 1.0),
            c("2/3", 2.0),
            c("3/4", 3.0),
            c("4/5", 4.0),
            c("5/6", 5.0),
            c("7/8", 6.0),
            c("9/10", 7.0),
            c("11/12", 8.0),
            c("14/15", 9.0),
            c("29/30", 10.0),
        ],
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "taa",
        page: Page::Picture,
        label: "Temporal anti-aliasing",
        about: "The title's temporal anti-aliasing: 0 turns it off, above 0 on (1 is the title's default).",
        // graphics.taa: frame_settings_apply_sharpen_taa_fsr (> 0, == 1).
        target: field(0x4CC, Kind::I32),
        choices: &[c("0", 0.0), c("1", 1.0), c("2", 2.0)],
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "motion_blur",
        page: Page::Picture,
        label: "Motion blur",
        about: "The title's motion blur.",
        // advancedGraphics.motionBlur: frame_settings_apply_motion_blur.
        target: field(0x56C, Kind::Bool),
        choices: SWITCH,
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "motion_blur_limit",
        page: Page::Picture,
        label: "Motion blur limit",
        about: "Longest blur, the limit of the motion blur's length (the title's default is 16).",
        // advancedGraphics.motionBlurLimit: read every frame by
        // frame_settings_apply_motion_blur.
        target: field(0x570, Kind::F32),
        choices: &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "motion_blur_scale",
        page: Page::Picture,
        label: "Motion blur scale",
        about: "Strength of the motion blur, a factor on its length (the title's default is 1).",
        target: field(0x574, Kind::F32),
        choices: &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "gamma",
        page: Page::Picture,
        label: "Gamma",
        about: "The picture's gamma, 2.4 at the title's default of 15 (gamma x 0.0533 + 1.6).",
        // graphics.gamma: frame_render_settings_init_q at the renderer's
        // start, and frame_settings_listener_gamma_q, a listener of the
        // settings manager's, at every apply that changes it.
        target: field(0x490, Kind::U32),
        choices: &[
            c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("5", 5.0), c("6", 6.0), c("7", 7.0),
            c("8", 8.0), c("9", 9.0), c("10", 10.0), c("11", 11.0), c("12", 12.0), c("13", 13.0), c("14", 14.0),
            c("15", 15.0), c("16", 16.0), c("17", 17.0), c("18", 18.0), c("19", 19.0), c("20", 20.0), c("21", 21.0),
            c("22", 22.0), c("23", 23.0), c("24", 24.0), c("25", 25.0), c("26", 26.0), c("27", 27.0), c("28", 28.0),
            c("29", 29.0), c("30", 30.0),
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "sync_interval",
        page: Page::Picture,
        label: "Sync interval",
        about: "Display refreshes a frame; it sets the frame rate only while the frame-rate cap is 0.",
        // video.vSync: frame_settings_target_fps.
        target: field(0x664, Kind::U32),
        choices: &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)],
        when: When::Reset,
        env: None,
    },
    untested("desired_fps", "Desired frame rate", "A frame rate the title keeps beside the cap; no reader of it was found.", 0x49c, Kind::U32, &[c("30", 30.0), c("40", 40.0), c("60", 60.0)], When::Now),
    untested("directional_shadow_quality", "Sun shadow quality", "Quality of the sun's shadows.", 0x4a0, Kind::I32, QUALITY, When::Reset),
    untested("global_illumination_quality", "Global illumination quality", "Quality of the global illumination.", 0x4a8, Kind::I32, QUALITY, When::Reset),
    untested("graphics_quality_preset", "Graphics quality preset", "The title's graphics preset number; no reader of it was found.", 0x4ac, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("lighting_quality", "Lighting quality", "Quality of the lighting.", 0x4b4, Kind::I32, QUALITY, When::Now),
    untested("local_shadow_quality", "Local shadow quality", "Quality of the shadows of local lights.", 0x4b8, Kind::I32, QUALITY, When::Reset),
    untested("mirror_quality", "Mirror quality", "Quality of mirror reflections.", 0x4bc, Kind::I32, QUALITY, When::Reset),
    untested("particle_quality", "Particle quality", "Quality of particles.", 0x4c0, Kind::I32, QUALITY, When::Now),
    untested("reflection_quality", "Reflection quality", "Quality of reflections.", 0x4c4, Kind::I32, QUALITY, When::Reset),
    untested("subsurface_scatter_quality", "Subsurface scattering", "Quality of subsurface scattering (skin and the like).", 0x4c8, Kind::I32, QUALITY, When::Reset),
    untested("tessellation", "Tessellation", "Tessellation level.", 0x4d0, Kind::I32, QUALITY, When::Now),
    untested("texture_quality", "Texture quality", "Texture quality; no reader of it was found.", 0x4d4, Kind::I32, QUALITY, When::Now),
    untested("volumetrics_quality", "Volumetrics quality", "Quality of volumetric effects (fog, light shafts).", 0x4d8, Kind::I32, QUALITY, When::Now),
    untested("water_quality", "Water quality", "Quality of water.", 0x4dc, Kind::I32, QUALITY, When::Now),
    untested("async_compute_enabled", "Asynchronous compute", "Lets the title run work on its asynchronous compute queue.", 0x4f0, Kind::Bool, SWITCH, When::Now),
    untested("alpha_transmission", "Light through thin surfaces", "Quality of light through thin surfaces (leaves, cloth).", 0x4f4, Kind::I32, QUALITY, When::Now),
    untested("bvh_quality", "Ray-tracing structure quality", "Quality of the ray-tracing structures (default: Low).", 0x4f8, Kind::I32, QUALITY, When::Now),
    untested("damage_models_enabled", "Damage models", "Damage models of vehicles and objects.", 0x4fc, Kind::Bool, SWITCH, When::Now),
    untested("decal_quality", "Decal quality", "Quality of decals.", 0x500, Kind::I32, QUALITY, When::Now),
    untested("decoration_resolution_shift", "Decoration texture shift", "Resolution of decoration textures, as a power-of-two shift down.", 0x504, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Reset),
    untested("deepsurface_quality", "Deep surface quality", "Quality of deep surfaces (snow, mud, sand that deforms).", 0x508, Kind::I32, QUALITY, When::Reset),
    untested("directional_screen_space_shadow_quality", "Sun screen-space shadows", "Quality of the sun's screen-space shadows.", 0x50c, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("fur_display_quality", "Fur display quality", "Quality of fur.", 0x514, Kind::I32, QUALITY, When::Now),
    untested("grass_lod", "Grass detail distance", "Distance scale of grass detail.", 0x518, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("hair_gpu_memory_budget", "Hair memory budget", "Memory budget of hair on the card.", 0x51c, Kind::I32, QUALITY, When::Now),
    untested("hair_simulation_quality", "Hair simulation quality", "Quality of the hair simulation.", 0x520, Kind::I32, QUALITY, When::Now),
    untested("lod_scale", "Object detail distance", "Distance scale of object detail.", 0x524, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_global", "Texture distance, all", "Texture detail distance scale, all textures.", 0x528, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_mat_high", "Texture distance, high mat.", "Texture detail distance scale, high-detail materials.", 0x52c, Kind::F32, &[c("0.0625", 0.0625), c("0.125", 0.125), c("0.1875", 0.1875), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("1", 1.0)], When::Now),
    untested("tex_lod_scale_mat_med", "Texture distance, medium mat.", "Texture detail distance scale, medium-detail materials.", 0x530, Kind::F32, &[c("0.125", 0.125), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("2", 2.0)], When::Now),
    untested("tex_lod_scale_mat_low", "Texture distance, low mat.", "Texture detail distance scale, low-detail materials.", 0x534, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_buildings", "Texture distance, buildings", "Texture detail distance scale, buildings.", 0x538, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_objects", "Texture distance, objects", "Texture detail distance scale, objects.", 0x53c, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_hd", "Texture distance, HD models", "Texture detail distance scale, high-detail models.", 0x540, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_orphan_hd", "Texture distance, lone HD", "Texture detail distance scale, high-detail models without a parent.", 0x544, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_lod", "Texture distance, distant", "Texture detail distance scale, distant models.", 0x548, Kind::F32, &[c("0.5", 0.5), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("8", 8.0)], When::Now),
    untested("tex_lod_scale_slod1", "Texture distance, far 1", "Texture detail distance scale, far models, level 1.", 0x54c, Kind::F32, &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("16", 16.0)], When::Now),
    untested("tex_lod_scale_slod2", "Texture distance, far 2", "Texture detail distance scale, far models, level 2.", 0x550, Kind::F32, &[c("2", 2.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("32", 32.0)], When::Now),
    untested("tex_lod_scale_slod3", "Texture distance, far 3", "Texture detail distance scale, far models, level 3.", 0x554, Kind::F32, &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("64", 64.0)], When::Now),
    untested("tex_lod_scale_slod4", "Texture distance, far 4", "Texture detail distance scale, far models, level 4.", 0x558, Kind::F32, &[c("8", 8.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("48", 48.0), c("64", 64.0), c("128", 128.0)], When::Now),
    untested("small_cull_threshold", "Small object cull size", "Size under which small objects are not drawn.", 0x55c, Kind::F32, &[c("0", 0.0), c("0.5", 0.5), c("1", 1.0), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("max_tex_upgrades_per_frame", "Texture upgrades a frame", "Texture detail upgrades the streamer makes a frame at most.", 0x560, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("5", 5.0), c("10", 10.0), c("20", 20.0), c("40", 40.0)], When::Now),
    untested("texture_streaming_quality", "Texture streaming quality", "Quality of texture streaming.", 0x564, Kind::I32, QUALITY, When::Now),
    untested("lens_flares_screen_res_div_exponent", "Lens flare resolution shift", "Resolution of lens flares, as a power-of-two division of the screen.", 0x568, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)], When::Now),
    untested("ped_max_texture_quality", "People texture limit", "Highest texture quality of people.", 0x57c, Kind::I32, QUALITY, When::Now),
    untested("ped_prop_max_texture_quality", "People props texture limit", "Highest texture quality of people's props.", 0x580, Kind::I32, QUALITY, When::Now),
    untested("pom_quality", "Parallax occlusion quality", "Quality of parallax occlusion mapping.", 0x584, Kind::I32, QUALITY, When::Now),
    untested("rt_directional_shadows", "Ray-traced sun shadows", "Ray-traced shadows of the sun: Medium at least.", 0x588, Kind::I32, QUALITY_MEDIUM_UP, When::Now),
    untested("rt_local_shadows", "Ray-traced local shadows", "Ray-traced shadows of local lights.", 0x58c, Kind::I32, QUALITY, When::Now),
    untested("rt_lod_light_shadows", "Ray-traced distant lights", "Ray-traced shadows of distant lights.", 0x590, Kind::Bool, SWITCH, When::Now),
    untested("rt_dynamic_shadows", "Ray-traced moving shadows", "Ray-traced shadows of moving objects.", 0x591, Kind::Bool, SWITCH, When::Now),
    untested("shadow_alpha_shadow_quality", "See-through shadow quality", "Quality of shadows of see-through surfaces.", 0x59c, Kind::I32, QUALITY, When::Now),
    untested("shadow_alpha_tinted_shadows", "Tinted see-through shadows", "Tinted shadows of see-through surfaces.", 0x5a0, Kind::Bool, SWITCH, When::Now),
    untested("shadow_grass_shadows", "Grass shadows", "Quality of grass shadows.", 0x5a4, Kind::I32, QUALITY, When::Now),
    untested("shadow_long_shadows", "Long shadows", "Long shadows.", 0x5a8, Kind::Bool, SWITCH, When::Now),
    untested("shadow_particle_shadows", "Particle shadows", "Shadows of particles.", 0x5a9, Kind::Bool, SWITCH, When::Now),
    untested("shadow_soft_shadows", "Soft shadows", "Soft shadows (default: Low).", 0x5ac, Kind::I32, QUALITY, When::Reset),
    untested("sharpen_intensity", "Sharpening strength (adv.)", "A second sharpening strength, of the advanced part; no reader of it was found.", 0x5b4, Kind::F32, &[c("0", 0.0), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.25", 1.25), c("1.5", 1.5), c("2", 2.0)], When::Now),
    untested("ssro_sample_count", "Screen-space samples", "Samples of the screen-space reflection and occlusion.", 0x5b8, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("4", 4.0), c("8", 8.0)], When::Now),
    untested("transfer_queues_enabled", "Transfer queues", "Lets the title use its transfer queues.", 0x5c4, Kind::Bool, SWITCH, When::Now),
    untested("tree_quality", "Tree quality", "Quality of trees.", 0x5c8, Kind::I32, QUALITY, When::Now),
    untested("tree_tessellation_enabled", "Tree tessellation", "Tessellation of trees.", 0x5cc, Kind::Bool, SWITCH, When::Now),
    untested("imposter_quality", "Imposter quality", "Quality of imposters (flat stand-ins for distant objects).", 0x5d0, Kind::I32, QUALITY, When::Now),
    untested("vehicle_lod_bias", "Vehicle detail bias", "Detail bias of vehicles.", 0x5d4, Kind::F32, &[c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
    untested("vehicle_max_texture_quality", "Vehicle texture limit", "Highest texture quality of vehicles.", 0x5d8, Kind::I32, QUALITY, When::Now),
    untested("vehicle_hd_count", "High-detail vehicles", "Vehicles in high detail at once.", 0x5dc, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0)], When::Now),
    untested("volumetrics_lighting_quality", "Volumetric lighting quality", "Quality of the lighting of volumetric effects.", 0x5e0, Kind::I32, QUALITY, When::Reset),
    untested("volumetrics_raymarch_resolution_unclamped", "Volumetric full resolution", "Ray marching of volumetric effects at an unclamped resolution.", 0x5e8, Kind::Bool, SWITCH, When::Reset),
    untested("water_lighting_quality", "Water lighting quality", "Quality of the lighting of water.", 0x5ec, Kind::I32, QUALITY, When::Reset),
    untested("water_reflection_res_x", "Water reflection width", "Width of the water reflection.", 0x5f0, Kind::I32, &[c("256", 256.0), c("512", 512.0), c("1024", 1024.0), c("2048", 2048.0)], When::Now),
    untested("water_reflection_res_y", "Water reflection height", "Height of the water reflection.", 0x5f4, Kind::I32, &[c("128", 128.0), c("256", 256.0), c("512", 512.0), c("1024", 1024.0)], When::Now),
    untested("water_reflection_ssr", "Water screen-space reflection", "Screen-space reflections on water.", 0x5f8, Kind::Bool, SWITCH, When::Now),
    untested("water_simulation_quality", "Water simulation quality", "Quality of the water simulation.", 0x604, Kind::I32, QUALITY, When::Reset),
    untested("water_surface_wave_sim_quality", "Water wave simulation", "Quality of the water surface wave simulation.", 0x608, Kind::I32, QUALITY, When::Now),
    untested("water_tessellation_quality", "Water tessellation", "Tessellation of water.", 0x60c, Kind::I32, QUALITY, When::Now),
    untested("weapon_max_texture_quality", "Weapon texture limit", "Highest texture quality of weapons.", 0x610, Kind::I32, QUALITY, When::Now),
    untested("world_height_shadow_quality", "Height-map shadow quality", "Quality of the world height-map shadows.", 0x614, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("map_msaa", "Map multisampling", "Multisampling of the map.", 0x618, Kind::Bool, SWITCH, When::Now),
    untested("vrs_enabled", "Variable-rate shading", "Variable-rate shading.", 0x619, Kind::Bool, SWITCH, When::Now),
    untested("timecycle_quality", "Time-of-day quality", "Quality of the time-of-day effects.", 0x61c, Kind::I32, QUALITY, When::Now),
    untested("manual_mip_bias", "Texture level bias", "Texture level bias added by hand (below 0 sharper, above 0 blurrier).", 0x620, Kind::F32, &[c("-2", -2.0), c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_every_menu_option_is_on_a_topic_page() {
        let mut keys: Vec<&str> = SETTINGS.iter().map(|s| s.key).collect();
        keys.sort_unstable();
        let n = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), n, "a key twice");
        for s in SETTINGS.iter().filter(|s| !s.at_launch()) {
            assert!(TOPICS.contains(&s.topic()), "{}", s.key);
        }
        // Every topic page has options.
        for t in TOPICS {
            assert!(SETTINGS.iter().any(|s| !s.at_launch() && s.topic() == t), "{} is empty", t.name());
        }
    }

    #[test]
    fn options_land_on_the_pages_of_their_topic() {
        let topic = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap().topic();
        assert_eq!(topic("frame_rate"), Topic::Display);
        assert_eq!(topic("upscaler"), Topic::Upscaling);
        assert_eq!(topic("texture_detail"), Topic::Upscaling);
        assert_eq!(topic("rt_directional_shadows"), Topic::RayTracing);
        assert_eq!(topic("shadow_soft_shadows"), Topic::RayTracing);
        assert_eq!(topic("bvh_quality"), Topic::RayTracing);
        assert_eq!(topic("water_quality"), Topic::Detail);
        assert_eq!(topic("reflex"), Topic::FrameGeneration);
        assert_eq!(topic("ds_triggers"), Topic::Controller);
        assert_eq!(topic("button_prompts"), Topic::Controller);
        assert_eq!(topic("first_person_fov"), Topic::Display);
        assert_eq!(topic("exit_game"), Topic::Display);
        assert_eq!(topic("pad_hides_cursor"), Topic::Controller);
        for key in ["mouse_sensitivity", "aim_sensitivity", "vehicle_sensitivity", "aircraft_sensitivity"] {
            assert_eq!(topic(key), Topic::Controller);
        }
        assert_eq!(topic("pad_rumble"), Topic::Controller);
        assert_eq!(topic("ds_trigger_strength"), Topic::Controller);
        assert_eq!(topic("ds_haptics"), Topic::Controller);
        assert_eq!(topic("monitor"), Topic::Display);
        assert_eq!(topic("frame_cap"), Topic::Display);
        assert_eq!(topic("frame_pacing"), Topic::Display);
        assert_eq!(topic("hdr_tonemap"), Topic::Display);
        assert_eq!(topic("dlss_mfg_unlock"), Topic::FrameGeneration);
        for key in ["perf_position", "perf_size", "perf_layout", "perf_background"] {
            assert_eq!(topic(key), Topic::PerfOverlay);
        }
    }

    #[test]
    fn restart_options_are_in_the_file_and_the_menu() {
        let s = SETTINGS.iter().find(|s| s.key == "button_prompts").unwrap();
        assert!(matches!(s.when, When::Restart(_)) && !s.at_launch());
        let r = SETTINGS.iter().find(|s| s.key == "resolution").unwrap();
        assert!(matches!(r.when, When::Restart(_)) && !r.at_launch());
    }
}

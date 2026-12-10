//! DualSense haptics (`ds_haptics` in settings.ini, `LARP_DS_HAPTICS`; on
//! by default since 1.3, `off` / `0` turns them off): the PS5 build's haptic
//! sounds, played on the controller's actuators. Ported from
//! lobomfz/VIctory-xmem#273 (`crates/victory-loader/src/haptics.rs`, f9b5585),
//! Windows only, by way of larp 1.2.0 and larp-frontier RC1
//! (GPL-3.0-or-later). It hooks the title's mixer; without a DualSense on USB
//! (or one on Bluetooth with `ds_bt_haptics`) the hook copies nothing, and the
//! player lists the audio endpoints only while a DualSense's HID device is on
//! USB, looking again when a HID device comes or goes ([`super::hidwatch`]).
//!
//! Sounds meant for the pad's actuators carry effect route 7, which both
//! builds' mixers send to the `PadHaptics` mix group. A mix group is one of
//! the title's software submixes: per channel, a buffer of 256 floats each
//! mixer frame (pointers at group+0x670, channel count at group+0x7d0). The
//! PS5 build hands that stereo submix to its pad's haptics port; the Xbox
//! build makes the same group but gives it no output (no sends, nothing at
//! group+0x7b0), so it reaches no speaker.
//!
//! A hook in front of the mixer's per-group output step (`0x144e59960`, run
//! on the title's mixer thread once per frame for each live group) copies
//! that group's two channels into a ring; a thread of ours plays the ring on
//! channels 3 and 4 (the actuators) of the controller's 4-channel USB audio
//! endpoint, "Speakers (DualSense Wireless Controller)", through WASAPI in
//! shared mode. Channels 1 and 2 (the pad's speaker) stay silent. When the
//! group has nothing to play the title skips it, and the endpoint plays
//! silence. Bluetooth gives the pad no audio endpoint: there the same stream,
//! shaped the same way ([`Shaper`]), goes to the pad in HID reports with
//! `ds_bt_haptics` ([`super::bt_haptics`], on by default since 1.3, a test).
//!
//! Gain: the title's audio settings give haptics +14 dB on PC with a PS5
//! controller (`Haptics_PC_With_PS5_Controller_Gain`, our case: Windows
//! audio to the controller) and +20 dB on the PS5 (`Haptics_PS5_Gain`); the
//! Xbox build applies neither. The default is +8 dB: in play the group peaks
//! around -5 dBFS, so +14 clips the loudest events, and +8 felt right on a
//! wired pad. `LARP_HAPTICS_GAIN_DB` overrides it. `LARP_HAPTICS_LOG=1`
//! logs the group's state once and the levels and frame counts every few
//! seconds.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

/// The mixer's per-group output step (title offset) and its first 17 bytes
/// (`push rsi; push rdi; push rbx; sub rsp, 0xa0; mov rsi, [rcx+0x7b0]`, all
/// position independent).
const OUTPUT_STEP: usize = 0x4e5_9960;
const OUTPUT_PROLOGUE: [u8; 17] = [
    0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0xa0, 0x00, 0x00, 0x00, 0x48, 0x8b, 0xb1, 0xb0, 0x07, 0x00,
    0x00,
];
/// The mix group manager (a pointer, title offset) and the `PadHaptics`
/// group's index (u16, a field of the audio engine object at 0x14aa31d00).
const MANAGER: usize = 0xa92_4088;
const PAD_HAPTICS_ID: usize = 0xaa3_6944;
/// In the manager: group count (u32) and the groups (pointer).
const GROUP_COUNT: usize = 0x14;
const GROUPS: usize = 0x18;
const GROUP_SIZE: usize = 0x820;
/// In a group: channel buffer pointers, channel count, output object,
/// output (send) count.
const GROUP_BUFFERS: usize = 0x670;
const GROUP_CHANNELS: usize = 0x7d0;
const GROUP_OUTPUT: usize = 0x7b0;
const GROUP_SENDS: usize = 0x7cc;

/// Samples per channel in a mixer frame.
const FRAME: usize = 256;
/// The mixer's and the controller's rate.
const RATE: u32 = 48_000;
/// Ring capacity in stereo frames (~85 ms); older audio is dropped beyond it.
const RING: usize = 4096;
const DEFAULT_GAIN_DB: f32 = 8.0;

/// How far ahead of the pad the player keeps the endpoint, in frames (`LARP_HAPTICS_MS`, 4 to 40, default
/// 10; StrangerIX: the player kept 25 ms and up to 43 ms more waiting, so a haptic sound came up to ~70 ms
/// late). The ring keeps this and two mixer frames more waiting.
fn latency_frames() -> u32 {
    static MS: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| {
        std::env::var("LARP_HAPTICS_MS").ok().and_then(|v| v.trim().parse::<u32>().ok()).map_or(10, |v| v.clamp(4, 40))
    });
    RATE / 1000 * *MS
}

/// The F10 DualSense page gave the gain (`ds_haptics_volume`): the variable's is then not read at the hook.
static GAIN_GIVEN: AtomicBool = AtomicBool::new(false);

/// The haptics' gain in dB, live; `None`: `LARP_HAPTICS_GAIN_DB`, else +8 dB.
pub(super) fn set_gain_db(db: Option<f32>) {
    GAIN_GIVEN.store(db.is_some(), Ordering::Relaxed);
    let gain = db.filter(|db| db.is_finite()).map_or_else(gain_from_env, |db| 10f32.powf(db.clamp(-20.0, 20.0) / 20.0));
    GAIN.store(gain.to_bits(), Ordering::Relaxed);
}

/// The DualSense page's haptics knobs (StrangerIX), as f32 bits: the quiet-sound boost's scale (0 to 2), the
/// plane turbulence's level (0 to 2), the hit softening (0 off, 1 on). All off by default, as the console.
static LIFT_KNOB: AtomicU32 = AtomicU32::new(0);
static TURBULENCE_KNOB: AtomicU32 = AtomicU32::new(0);
static TAME_KNOB: AtomicBool = AtomicBool::new(false);

fn knob(cell: &AtomicU32) -> f32 {
    f32::from_bits(cell.load(Ordering::Relaxed))
}

pub(super) fn set_lift(scale: f32) {
    LIFT_KNOB.store(scale.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
}

pub(super) fn set_turbulence(level: f32) {
    TURBULENCE_KNOB.store(level.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
}

pub(super) fn set_tame(on: bool) {
    TAME_KNOB.store(on, Ordering::Relaxed);
}

/// Whether the haptics log: `LARP_HAPTICS_LOG=1`, or `ds_debug_log` now.
pub(super) fn logging() -> bool {
    LOG.load(Ordering::Relaxed) || super::playstation::diag()
}

/// An upward compressor for the haptics (StrangerIX, `ds_haptics_boost`). The quiet, steady sounds (an
/// engine, the road, the hull on water) come at -45 to -25 dB and are hardly felt, while shots and hits come
/// near 0 dB: a level under `TARGET_DB` is lifted by `amount` of its distance to it, at most `max` dB;
/// nothing under -62 dB (silence, the mixer's noise) is lifted, and the lift fades in over the 10 dB above
/// that. The level follows the louder channel (3 ms up, 250 ms down); the gain moves over ~10 ms. In a
/// vehicle more.
struct Lift {
    env: f32,
    gain_db: f32,
    attack: f32,
    release: f32,
    glide: f32,
}

impl Lift {
    const TARGET_DB: f32 = -16.0;
    const FLOOR_DB: f32 = -62.0;

    fn new(rate: f32) -> Self {
        let coef = |seconds: f32| 1.0 - (-1.0 / (seconds * rate.max(1.0))).exp();
        Self { env: 0.0, gain_db: 0.0, attack: coef(0.003), release: coef(0.25), glide: coef(0.01) }
    }

    fn process(&mut self, frames: &mut [[f32; 2]], in_vehicle: bool, scale: f32) {
        let (amount, max) = if in_vehicle { (0.35, 8.0) } else { (0.2, 5.0) };
        let (amount, max) = ((amount * scale).min(1.0), max * scale);
        if max <= 0.0 {
            return;
        }
        for f in frames {
            let x = f[0].abs().max(f[1].abs());
            let k = if x > self.env { self.attack } else { self.release };
            self.env += (x - self.env) * k;
            let level = 20.0 * self.env.max(1e-9).log10();
            let fade = ((level - Self::FLOOR_DB) / 10.0).clamp(0.0, 1.0);
            let want = ((Self::TARGET_DB - level) * amount).clamp(0.0, max) * fade;
            self.gain_db += (want - self.gain_db) * self.glide;
            let g = 10f32.powf(self.gain_db / 20.0);
            f[0] *= g;
            f[1] *= g;
        }
    }
}

/// The air in a plane (StrangerIX, `ds_turbulence`). The title's haptics in a plane come and go with its
/// sounds: while the left stick is held off centre (a bank, a climb, a dive) a low rumble of noise (~60 Hz),
/// slowly swelling and easing, is laid under them, stronger the further the stick is held, on the side the
/// plane banks to, and it eases out over a second when the stick comes back.
struct Turbulence {
    held: f32,
    low: [f32; 2],
    swell: f32,
    swell_to: f32,
    seed: u32,
    rate: f32,
    countdown: u32,
}

impl Turbulence {
    /// The vehicle producer's class of a plane.
    const PLANE: u8 = 1;

    fn new(rate: f32) -> Self {
        Self { held: 0.0, low: [0.0; 2], swell: 0.5, swell_to: 0.5, seed: 0x9e37_79b9, rate: rate.max(1.0), countdown: 0 }
    }

    fn noise(&mut self) -> f32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// Adds the air to `frames` at `level`: `stick` the left stick, `air` in a plane.
    fn process(&mut self, frames: &mut [[f32; 2]], air: bool, stick: (f32, f32), level: f32) {
        let want = if air && level > 0.0 { stick.0.abs().max(stick.1.abs()).clamp(0.0, 1.0) } else { 0.0 };
        if want == 0.0 && self.held < 1e-4 {
            self.held = 0.0;
            return;
        }
        let up = 1.0 - (-1.0 / (0.15 * self.rate)).exp();
        let down = 1.0 - (-1.0 / (0.8 * self.rate)).exp();
        let lowpass = 1.0 - (-2.0 * std::f32::consts::PI * 60.0 / self.rate).exp();
        let swell_rate = 1.0 - (-1.0 / (0.3 * self.rate)).exp();
        // At full stick about -29 dB before the gain (a plane's own haptics run at -30 to -18 dB): the
        // low-passed noise is about 0.036 RMS.
        let level = 0.05 / 0.036 * level;
        let side = stick.0.clamp(-1.0, 1.0) * 0.5;
        for f in frames {
            self.held += (want - self.held) * if want > self.held { up } else { down };
            if self.countdown == 0 {
                // A new swell target 2 to 4 times a second.
                self.swell_to = 0.35 + 0.65 * (self.noise() * 0.5 + 0.5);
                self.countdown = (self.rate * (0.25 + 0.25 * (self.noise() * 0.5 + 0.5))) as u32;
            }
            self.countdown -= 1;
            self.swell += (self.swell_to - self.swell) * swell_rate;
            let a = self.held * self.swell * level;
            for (ch, weight) in [(0usize, 1.0 - side), (1, 1.0 + side)] {
                let n = self.noise();
                self.low[ch] += (n - self.low[ch]) * lowpass;
                f[ch] += self.low[ch] * a * weight;
            }
        }
    }
}

/// What tires the hand taken out of the haptics, last before the gain (StrangerIX, `ds_haptics_softening`):
/// below 30 Hz cut (thumps the actuators give as weight more than texture), and the loud hits (shots,
/// crashes, landings) held down, 3 to 1 above -14 dB (1 ms to bite, 150 ms to let go), so the strongest
/// events come 6-9 dB lower and the quiet texture stays.
struct Tame {
    hp: [f32; 2],
    last: [f32; 2],
    a: f32,
    env: f32,
    attack: f32,
    release: f32,
}

impl Tame {
    const THRESHOLD_DB: f32 = -14.0;
    const RATIO: f32 = 3.0;

    fn new(rate: f32) -> Self {
        let rate = rate.max(1.0);
        let coef = |seconds: f32| 1.0 - (-1.0 / (seconds * rate)).exp();
        let rc = 1.0 / (2.0 * std::f32::consts::PI * 30.0);
        Self { hp: [0.0; 2], last: [0.0; 2], a: rc / (rc + 1.0 / rate), env: 0.0, attack: coef(0.001), release: coef(0.15) }
    }

    fn process(&mut self, frames: &mut [[f32; 2]], on: bool) {
        if !on {
            return;
        }
        for f in frames {
            for ch in 0..2 {
                let x = f[ch];
                self.hp[ch] = self.a * (self.hp[ch] + x - self.last[ch]);
                self.last[ch] = x;
                f[ch] = self.hp[ch];
            }
            let x = f[0].abs().max(f[1].abs());
            let k = if x > self.env { self.attack } else { self.release };
            self.env += (x - self.env) * k;
            let level = 20.0 * self.env.max(1e-9).log10();
            if level > Self::THRESHOLD_DB {
                let over = level - Self::THRESHOLD_DB;
                let g = 10f32.powf(-(over - over / Self::RATIO) / 20.0);
                f[0] *= g;
                f[1] *= g;
            }
        }
    }
}

/// What the DualSense page does to the haptics before they reach the pad, the same over USB and Bluetooth
/// ([`super::bt_haptics`]): the boost, the plane turbulence and the softening on the frames, then the gain to
/// play them at (the volume times the strength, the comfort share and the menu quiet's fade), which the player
/// applies with [`soft_clip`].
pub(super) struct Shaper {
    lift: Lift,
    air: Turbulence,
    tame: Tame,
    /// 0 on the title's menus (`ds_menu_quiet`), faded over ~20 ms (no click).
    menu_gate: f32,
}

impl Shaper {
    pub(super) fn new(rate: f32) -> Self {
        Self { lift: Lift::new(rate), air: Turbulence::new(rate), tame: Tame::new(rate), menu_gate: 1.0 }
    }

    /// Shapes `frames` (stereo, at the rate given to [`Shaper::new`]) in place; returns the gain to play them at.
    pub(super) fn process(&mut self, frames: &mut [[f32; 2]]) -> f32 {
        let open = if super::playstation::menu_quiet() { 0.0 } else { 1.0 };
        self.menu_gate += (open - self.menu_gate).clamp(-0.25, 0.25);
        // Times the PS5's Vibration & Haptics Strength and the comfort share (DualSense page).
        let gain = f32::from_bits(GAIN.load(Ordering::Relaxed))
            * super::playstation::vibration_strength()
            * super::ps5_trigger::comfort()
            * self.menu_gate;
        let class = larp_loader::vehicle_notch::vehicle();
        self.lift.process(frames, class.is_some(), knob(&LIFT_KNOB));
        let stick = super::playstation::left_stick();
        self.air.process(frames, class == Some(Turbulence::PLANE), stick, knob(&TURBULENCE_KNOB));
        self.tame.process(frames, TAME_KNOB.load(Ordering::Relaxed));
        gain
    }
}

/// Up to 0.8 as it is, above that bent smoothly towards 1 (StrangerIX), so a gain that lifts the quiet events
/// does not square off the loud ones (a hard clip feels as a harsh buzz on the actuators).
pub(super) fn soft_clip(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let a = x.abs();
    if a <= KNEE {
        return x;
    }
    let over = (a - KNEE) / (1.0 - KNEE);
    (KNEE + (1.0 - KNEE) * over.tanh()).copysign(x)
}

static IMAGE: AtomicUsize = AtomicUsize::new(0);
static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
static PLAYER_STARTED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static STOPPING: AtomicBool = AtomicBool::new(false);
static LOG: AtomicBool = AtomicBool::new(false);
/// The USB player has the controller's audio endpoint and plays on it now: the Bluetooth sender then sends
/// nothing (a pad on both, while it switches over, does not get the haptics twice).
static USB_PLAYING: AtomicBool = AtomicBool::new(false);
static DESCRIBED: AtomicBool = AtomicBool::new(false);
/// Linear gain, as f32 bits.
static GAIN: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HapticsSetting {
    Off,
    Auto,
    ForceOn,
}

/// Whether the haptics are on: unless turned off (on by default since 1.3).
fn haptics_on(raw: Option<&str>) -> bool {
    parse_haptics_setting(raw) != HapticsSetting::Off
}

fn parse_haptics_setting(raw: Option<&str>) -> HapticsSetting {
    let Some(val) = raw.map(str::trim) else {
        return HapticsSetting::Auto;
    };
    if val.is_empty() {
        return HapticsSetting::Auto;
    }
    if val == "0"
        || val.eq_ignore_ascii_case("off")
        || val.eq_ignore_ascii_case("false")
        || val.eq_ignore_ascii_case("no")
    {
        return HapticsSetting::Off;
    }
    if val == "1"
        || val.eq_ignore_ascii_case("on")
        || val.eq_ignore_ascii_case("true")
        || val.eq_ignore_ascii_case("yes")
    {
        return HapticsSetting::ForceOn;
    }
    HapticsSetting::Auto
}

/// Whether the USB player plays on the controller's audio endpoint now.
pub(super) fn usb_playing() -> bool {
    USB_PLAYING.load(Ordering::Acquire)
}

/// Whether the haptics are stopping (the process ends).
pub(super) fn stopping() -> bool {
    STOPPING.load(Ordering::Acquire)
}

/// Stereo frames from the mixer to a player.
pub(super) struct Ring {
    data: Box<[[f32; 2]]>,
    start: usize,
    len: usize,
    /// For the log: mixer frames seen, frames dropped, peak before gain.
    frames: u64,
    dropped: u64,
    peak: f32,
}

impl Ring {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            data: vec![[0.0; 2]; capacity].into_boxed_slice(),
            start: 0,
            len: 0,
            frames: 0,
            dropped: 0,
            peak: 0.0,
        }
    }

    pub(super) fn push(&mut self, left: &[f32], right: &[f32]) {
        let cap = self.data.len();
        for (&l, &r) in left.iter().zip(right) {
            if self.len == cap {
                self.start = (self.start + 1) % cap;
                self.len -= 1;
                self.dropped += 1;
            }
            self.data[(self.start + self.len) % cap] = [l, r];
            self.len += 1;
            self.peak = self.peak.max(l.abs()).max(r.abs());
        }
        self.frames += 1;
    }

    /// Frames waiting.
    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// Frames dropped (the ring was full, or trimmed) since the last [`Ring::take_dropped`].
    pub(super) fn take_dropped(&mut self) -> u64 {
        std::mem::take(&mut self.dropped)
    }

    /// Takes up to `out.len()` frames; returns how many.
    pub(super) fn pop_into(&mut self, out: &mut [[f32; 2]]) -> usize {
        let n = out.len().min(self.len);
        let cap = self.data.len();
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = self.data[(self.start + i) % cap];
        }
        self.start = (self.start + n) % cap;
        self.len -= n;
        n
    }

    /// Drops the oldest frames beyond `max`, so latency stays bounded when
    /// the mixer runs a little faster than the controller.
    pub(super) fn trim(&mut self, max: usize) {
        if self.len > max {
            let extra = self.len - max;
            self.start = (self.start + extra) % self.data.len();
            self.len = max;
            self.dropped += extra as u64;
        }
    }

    pub(super) fn clear(&mut self) {
        self.start = 0;
        self.len = 0;
    }
}

static RING_STATE: Mutex<Option<Ring>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Ring>> {
    RING_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes `frames` (stereo, before gain) into `out`, an interleaved buffer of
/// `channels` channels, on channels 3 and 4; every other channel is zero.
fn interleave(frames: &[[f32; 2]], gain: f32, channels: usize, out: &mut [f32]) {
    out.fill(0.0);
    if channels < 4 {
        return;
    }
    for (frame, o) in frames.iter().zip(out.chunks_exact_mut(channels)) {
        o[2] = soft_clip(frame[0] * gain);
        o[3] = soft_clip(frame[1] * gain);
    }
}

fn gain_from_env() -> f32 {
    let db = std::env::var("LARP_HAPTICS_GAIN_DB")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|db| db.is_finite())
        .unwrap_or(DEFAULT_GAIN_DB);
    10f32.powf(db / 20.0)
}

/// The `PadHaptics` group, once the title has made it.
///
/// # Safety
/// The title's image is mapped at `base`.
unsafe fn pad_haptics_group(base: usize) -> Option<usize> {
    // SAFETY: globals of the mapped image; the manager and its groups are the
    // title's, alive while its mixer runs.
    unsafe {
        let manager = std::ptr::read_volatile((base + MANAGER) as *const usize);
        if manager == 0 {
            return None;
        }
        let id = std::ptr::read_volatile((base + PAD_HAPTICS_ID) as *const u16);
        let count = std::ptr::read_volatile((manager + GROUP_COUNT) as *const u32);
        let groups = std::ptr::read_volatile((manager + GROUPS) as *const usize);
        (id != 0xffff && u32::from(id) < count && groups != 0)
            .then(|| groups + usize::from(id) * GROUP_SIZE)
    }
}

/// Whether the mixer's hook copies anything: only while a player plays (the USB one on the controller's
/// endpoint, the Bluetooth sender to a pad); with no DualSense the hook is two loads and the title's own step.
fn mixer_work(active: bool, usb_playing: bool, bt_feeding: bool) -> bool {
    active && (usb_playing || bt_feeding)
}

/// In front of the mixer's per-group output step.
unsafe extern "system" fn output_step(group: usize) -> usize {
    if mixer_work(
        ACTIVE.load(Ordering::Relaxed),
        USB_PLAYING.load(Ordering::Relaxed),
        super::bt_haptics::feeding(),
    ) {
        let base = IMAGE.load(Ordering::Relaxed);
        // SAFETY: the title's group, on its mixer thread, after the frame's mix and effects.
        unsafe {
            if pad_haptics_group(base) == Some(group) {
                take(group);
            }
        }
    }
    let original = TRAMPOLINE.load(Ordering::Relaxed);
    // SAFETY: our trampoline executes the displaced prologue and jumps back.
    unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> usize>(original)(group)
    }
}

/// Copies the group's frame into the ring.
///
/// # Safety
/// `group` is the title's `PadHaptics` group, during its output step.
unsafe fn take(group: usize) {
    // SAFETY: fields of the title's group; its buffers hold FRAME floats each.
    unsafe {
        let channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32) as usize;
        let buffers = (group + GROUP_BUFFERS) as *const *const f32;
        if logging() && !DESCRIBED.swap(true, Ordering::Relaxed) {
            tracing::info!(
                group = format_args!("{group:#x}"),
                channels,
                output = format_args!(
                    "{:#x}",
                    std::ptr::read_volatile((group + GROUP_OUTPUT) as *const usize)
                ),
                sends = std::ptr::read_volatile((group + GROUP_SENDS) as *const u32),
                "haptics: first PadHaptics frame"
            );
        }
        if channels == 0 {
            return;
        }
        let left = *buffers;
        let right = if channels >= 2 { *buffers.add(1) } else { left };
        if left.is_null() || right.is_null() {
            return;
        }
        let left = std::slice::from_raw_parts(left, FRAME);
        let right = std::slice::from_raw_parts(right, FRAME);
        // The USB player's copy while it plays; never waits on the mixer's thread (a frame is dropped while the
        // player holds the ring, a few microseconds).
        if USB_PLAYING.load(Ordering::Relaxed) {
            match RING_STATE.try_lock() {
                Ok(mut guard) => {
                    if let Some(ring) = guard.as_mut() {
                        ring.push(left, right);
                    }
                }
                Err(std::sync::TryLockError::Poisoned(e)) => {
                    if let Some(ring) = e.into_inner().as_mut() {
                        ring.push(left, right);
                    }
                }
                Err(std::sync::TryLockError::WouldBlock) => {}
            }
        }
        // The Bluetooth sender's copy, when it streams to a pad (never waits for it).
        super::bt_haptics::feed(left, right);
    }
}

/// Starts the WASAPI player thread and enables ring capture once.
#[cfg(windows)]
fn start_player() {
    if STOPPING.load(Ordering::Acquire) || PLAYER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    *lock() = Some(Ring::new(RING));
    ACTIVE.store(true, Ordering::Release);
    if let Err(e) = std::thread::Builder::new()
        .name("larp-haptics".into())
        .spawn(player::run)
    {
        ACTIVE.store(false, Ordering::Release);
        PLAYER_STARTED.store(false, Ordering::Release);
        tracing::warn!(error = %e, "haptics: the player thread did not start");
        return;
    }
    tracing::info!(
        gain_db = format_args!(
            "{:.1}",
            20.0 * f32::from_bits(GAIN.load(Ordering::Relaxed)).log10()
        ),
        log = LOG.load(Ordering::Relaxed),
        "haptics: the PadHaptics submix goes to the DualSense's actuators (LARP_DS_HAPTICS, LARP_HAPTICS_GAIN_DB, LARP_HAPTICS_LOG)"
    );
    // Over Bluetooth: idle unless `ds_bt_haptics` is on and a DualSense is on Bluetooth.
    super::bt_haptics::start();
}

/// Stops ring capture and signals the WASAPI player thread to stop on exit.
/// Safe and idempotent when called repeatedly or when haptics was never started.
#[cfg(windows)]
pub(super) fn stop() {
    STOPPING.store(true, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
    if let Some(ring) = lock().as_mut() {
        ring.clear();
    }
}

/// Puts the hook in front of the mixer's output step and starts the player
/// unless turned off (on by default since 1.3; the player waits for a
/// DualSense's endpoint, one connected later too; `ds_haptics = off` or
/// `LARP_DS_HAPTICS=0` turns it off).
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and nothing of it runs yet.
#[cfg(windows)]
pub(super) unsafe fn apply_asked(base: usize, size: usize) {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualProtect,
    };
    let given = std::env::var("LARP_DS_HAPTICS")
        .ok()
        .or_else(|| crate::settings::chosen("ds_haptics").map(str::to_owned));
    if !haptics_on(given.as_deref()) {
        tracing::info!("haptics: off (ds_haptics = off or LARP_DS_HAPTICS=0)");
        return;
    }
    LOG.store(
        std::env::var("LARP_HAPTICS_LOG").is_ok_and(|v| v.trim() == "1"),
        Ordering::Relaxed,
    );
    if OUTPUT_STEP + OUTPUT_PROLOGUE.len() > size {
        return;
    }
    let at = base + OUTPUT_STEP;
    // SAFETY: inside the mapped image (checked above); nothing runs yet.
    let found = unsafe { std::slice::from_raw_parts(at as *const u8, OUTPUT_PROLOGUE.len()) };
    if found != OUTPUT_PROLOGUE {
        tracing::warn!(
            "haptics: not hooked, the mixer's output step is not the expected code (another build?)"
        );
        return;
    }
    let jump = |to: usize| -> [u8; 14] {
        let mut j = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        j[6..].copy_from_slice(&(to as u64).to_le_bytes());
        j
    };
    // SAFETY: a fresh page of our own for the trampoline.
    let trampoline = unsafe {
        VirtualAlloc(
            std::ptr::null(),
            64,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_EXECUTE_READWRITE,
        )
    }
    .cast::<u8>();
    if trampoline.is_null() {
        return;
    }
    // SAFETY: our page: the displaced prologue, then a jump back after it.
    unsafe {
        std::ptr::copy_nonoverlapping(OUTPUT_PROLOGUE.as_ptr(), trampoline, OUTPUT_PROLOGUE.len());
        let back = jump(at + OUTPUT_PROLOGUE.len());
        std::ptr::copy_nonoverlapping(
            back.as_ptr(),
            trampoline.add(OUTPUT_PROLOGUE.len()),
            back.len(),
        );
    }
    if !GAIN_GIVEN.load(Ordering::Relaxed) {
        GAIN.store(gain_from_env().to_bits(), Ordering::Relaxed);
    }
    TRAMPOLINE.store(trampoline as usize, Ordering::Relaxed);
    IMAGE.store(base, Ordering::Relaxed);
    let mut patch = [0x90u8; OUTPUT_PROLOGUE.len()];
    patch[..14].copy_from_slice(&jump(
        output_step as unsafe extern "system" fn(usize) -> usize as usize,
    ));
    let mut old = 0;
    // SAFETY: the title's function head (checked above), made writable for the write and put back.
    unsafe {
        if VirtualProtect(
            at as *const _,
            patch.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        ) == 0
        {
            tracing::warn!("haptics: not hooked, the mixer's code would not become writable");
            return;
        }
        std::ptr::copy_nonoverlapping(patch.as_ptr(), at as *mut u8, patch.len());
        VirtualProtect(at as *const _, patch.len(), old, &mut old);
    }
    HOOKED.store(true, Ordering::Release);
    // The player waits for the controller's endpoint by itself (a DualSense plugged in later too).
    start_player();
}

/// Plays the ring on the controller's audio endpoint.
#[cfg(windows)]
mod player {
    use super::{FRAME, RATE, STOPPING, Shaper, USB_PLAYING, interleave, latency_frames, lock};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{
        AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, IAudioClient, IAudioRenderClient, IMMDevice,
        IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        STGM_READ,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::core::GUID;

    /// `PKEY_Device_FriendlyName`.
    const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };
    /// Buffer asked of WASAPI and how full we keep it (100 ns units / frames).
    /// (StrangerIX: 20 ms asked; the player keeps [`latency_frames`] of it filled.)
    const BUFFER_HNS: i64 = 200_000;
    /// `WAVE_FORMAT_IEEE_FLOAT` and `WAVE_FORMAT_EXTENSIBLE`.
    const FLOAT_TAG: u16 = 3;
    const EXTENSIBLE_TAG: u16 = 0xfffe;
    /// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
    const FLOAT_SUBTYPE: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    pub fn run() {
        // SAFETY: COM on this thread of ours.
        if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
            tracing::warn!(error = %e, "haptics: no COM; not played");
            return;
        }
        let mut announced = false;
        // Since the start or a HID device's last coming or going: the pace of the search.
        let mut since = Instant::now();
        while !STOPPING.load(Ordering::Acquire) {
            let seen = super::super::hidwatch::changes();
            // The audio endpoints are listed only while a DualSense is on USB (its HID device is there):
            // never with no pad, where listing them every few seconds cost long frames (1.3 RC).
            let usb_pad = super::super::hidwatch::paths(Duration::from_secs(1))
                .iter()
                .any(|path| usb_dualsense(&String::from_utf16_lossy(path)));
            // SAFETY: COM calls with parameters built here.
            match if usb_pad { unsafe { find() } } else { Ok(None) } {
                Ok(Some((device, name))) => {
                    announced = false;
                    // SAFETY: as above.
                    if let Err(e) = unsafe { play(&device, &name) }
                        && !STOPPING.load(Ordering::Acquire)
                    {
                        tracing::warn!(error = %e, "haptics: playback stopped; looking for the controller again");
                    }
                }
                Ok(None) if !announced => {
                    tracing::info!(
                        usb_pad,
                        "haptics: no 4-channel DualSense audio endpoint (a DualSense on USB has one); looking again when a HID device comes or goes"
                    );
                    announced = true;
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(error = %e, "haptics: could not list audio endpoints"),
            }
            if let Some(ring) = lock().as_mut() {
                ring.clear();
            }
            if STOPPING.load(Ordering::Acquire) {
                break;
            }
            let wait = super::super::hidwatch::pace(Duration::from_secs(3), since.elapsed());
            if super::super::hidwatch::wait(seen, wait) {
                since = Instant::now();
            }
        }
    }

    /// Whether a HID device path is a DualSense (or Edge) on USB, which has the 4-channel audio endpoint.
    pub(super) fn usb_dualsense(path: &str) -> bool {
        let lower = path.to_ascii_lowercase();
        !lower.contains("{00001124-")
            && super::super::playstation::in_path(&lower) == Some(super::super::playstation::Sony::DualSense)
    }

    /// Whether an endpoint name is the controller's.
    pub(super) fn is_dualsense(name: &str) -> bool {
        name.contains("DualSense") || name.contains("Wireless Controller")
    }

    /// The controller's endpoint: a render endpoint by its name, with 4 channels.
    unsafe fn find() -> windows::core::Result<Option<(IMMDevice, String)>> {
        // SAFETY: COM calls with parameters built here; the property and the
        // mix format are read, then freed.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..list.GetCount()? {
                let device = list.Item(i)?;
                let Ok(store) = device.OpenPropertyStore(STGM_READ) else {
                    continue;
                };
                let Ok(mut value) = store.GetValue(&FRIENDLY_NAME) else {
                    continue;
                };
                let inner = &value.Anonymous.Anonymous;
                let name = if inner.vt == VT_LPWSTR && !inner.Anonymous.pwszVal.is_null() {
                    inner.Anonymous.pwszVal.to_string().unwrap_or_default()
                } else {
                    String::new()
                };
                let _ = PropVariantClear(&mut value);
                if !is_dualsense(&name) {
                    continue;
                }
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                let format = client.GetMixFormat()?;
                let channels = (*format).nChannels;
                CoTaskMemFree(Some(format as *const _));
                if channels == 4 {
                    return Ok(Some((device, name)));
                }
            }
            Ok(None)
        }
    }

    unsafe fn play(device: &IMMDevice, name: &str) -> windows::core::Result<()> {
        // SAFETY: COM calls with parameters built here; the render buffer is
        // written only between `GetBuffer` and `ReleaseBuffer`.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            let f = *format;
            let float = f.wFormatTag == FLOAT_TAG
                || (f.wFormatTag == EXTENSIBLE_TAG && f.cbSize >= 22 && {
                    // WAVEFORMATEXTENSIBLE: SubFormat after the 18-byte header and 6 more bytes.
                    let sub = (format as *const u8)
                        .add(24)
                        .cast::<GUID>()
                        .read_unaligned();
                    sub == FLOAT_SUBTYPE
                });
            let channels = usize::from(f.nChannels);
            let rate = f.nSamplesPerSec;
            let bits = f.wBitsPerSample;
            let result =
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, BUFFER_HNS, 0, format, None);
            CoTaskMemFree(Some(format as *const _));
            result?;
            if !(float && bits == 32 || !float && bits == 16) {
                tracing::warn!(
                    bits,
                    float,
                    "haptics: the controller's mix format is not 32-bit float or 16-bit; not played"
                );
                return Ok(());
            }
            if rate != RATE {
                tracing::warn!(
                    rate,
                    "haptics: the controller's rate is not 48 kHz; haptics will play off pitch"
                );
            }
            let size = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            client.Start()?;
            tracing::info!(
                name,
                channels,
                rate,
                bits,
                buffer = size,
                "haptics: playing on the controller's channels 3 and 4"
            );
            let target = latency_frames().min(size);
            let backlog = target as usize + 2 * FRAME;
            let mut frames = vec![[0f32; 2]; size as usize];
            let mut mixed = vec![0f32; size as usize * channels];
            let mut logged = Instant::now();
            // Every second with `ds_debug_log`.
            let every = || if super::super::playstation::diag() { Duration::from_secs(1) } else { Duration::from_secs(5) };
            let (mut played, mut starved) = (0u64, 0u64);
            let mut shaper = Shaper::new(rate as f32);
            // The Bluetooth sender stands down while this plays.
            struct Playing;
            impl Drop for Playing {
                fn drop(&mut self) {
                    USB_PLAYING.store(false, Ordering::Release);
                }
            }
            USB_PLAYING.store(true, Ordering::Release);
            let _playing = Playing;
            while !STOPPING.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(3));
                if STOPPING.load(Ordering::Acquire) {
                    break;
                }
                let padding = client.GetCurrentPadding()?;
                if padding >= target {
                    continue;
                }
                let want = (target - padding) as usize;
                let (got, stats) = {
                    let mut guard = lock();
                    let Some(ring) = guard.as_mut() else {
                        return Ok(());
                    };
                    ring.trim(backlog);
                    let got = ring.pop_into(&mut frames[..want]);
                    let stats = (ring.frames, ring.dropped, ring.peak);
                    if super::logging() && logged.elapsed() >= every() {
                        ring.frames = 0;
                        ring.dropped = 0;
                        ring.peak = 0.0;
                    }
                    (got, stats)
                };
                // Nothing to play: let the endpoint run dry (it plays silence)
                // rather than add latency ahead of the next haptic sound.
                if got > 0 {
                    let data = render.GetBuffer(got as u32)?;
                    let frames = &mut frames[..got];
                    let gain = shaper.process(frames);
                    let out = &mut mixed[..got * channels];
                    interleave(frames, gain, channels, out);
                    if float {
                        std::ptr::copy_nonoverlapping(out.as_ptr(), data.cast::<f32>(), out.len());
                    } else {
                        let data = std::slice::from_raw_parts_mut(data.cast::<i16>(), out.len());
                        for (d, &s) in data.iter_mut().zip(out.iter()) {
                            *d = (s * 32767.0) as i16;
                        }
                    }
                    render.ReleaseBuffer(got as u32, 0)?;
                    played += got as u64;
                } else if padding == 0 {
                    starved += 1;
                }
                if super::logging() && logged.elapsed() >= every() {
                    let secs = logged.elapsed().as_secs_f32();
                    tracing::info!(
                        mixer_frames_per_s = stats.0 as f32 / secs,
                        dropped = stats.1,
                        peak_db = 20.0 * stats.2.max(1e-9).log10(),
                        played_per_s = played as f32 / secs,
                        starved,
                        "haptics: levels"
                    );
                    logged = Instant::now();
                    played = 0;
                    starved = 0;
                }
            }
            let _ = client.Stop();
            Ok(())
        }
    }
}

/// Hooks the mixer when `ds_haptics` / `LARP_DS_HAPTICS` is on, once, in the main image.
#[cfg(windows)]
pub(super) fn install() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(base) = crate::runtime::main_image() else {
        return;
    };
    // SAFETY: called while the HLE modules are set up, before the title runs.
    unsafe { apply_asked(base, super::playstation::IMAGE_MAX) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mixer_hook_works_only_while_a_player_plays() {
        assert!(!mixer_work(true, false, false), "no DualSense: nothing on the mixer's thread");
        assert!(mixer_work(true, true, false));
        assert!(mixer_work(true, false, true));
        assert!(!mixer_work(false, true, true), "stopping");
    }

    #[cfg(windows)]
    #[test]
    fn only_a_dualsense_on_usb_has_the_audio_endpoint() {
        use player::usb_dualsense;
        assert!(usb_dualsense(r"\\?\hid#vid_054c&pid_0ce6&mi_03#8&1a2b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"));
        assert!(!usb_dualsense(
            r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#9&2b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
        ));
        assert!(!usb_dualsense(r"\\?\hid#vid_045e&pid_028e&ig_00#..."), "an Xbox pad");
        assert!(!usb_dualsense(r"\\?\hid#vid_054c&pid_05c4#..."), "a DualShock 4 has none");
    }

    #[test]
    fn ring_keeps_order_and_drops_oldest() {
        let mut r = Ring::new(4);
        r.push(&[1.0, 2.0, 3.0], &[-1.0, -2.0, -3.0]);
        r.push(&[4.0, 5.0], &[-4.0, -5.0]);
        assert_eq!(r.dropped, 1);
        assert_eq!(r.frames, 2);
        assert_eq!(r.peak, 5.0);
        let mut out = [[0.0; 2]; 8];
        assert_eq!(r.pop_into(&mut out), 4);
        assert_eq!(
            out[..4],
            [[2.0, -2.0], [3.0, -3.0], [4.0, -4.0], [5.0, -5.0]]
        );
        assert_eq!(r.pop_into(&mut out), 0);
        r.push(&[1.0, 2.0, 3.0], &[0.0; 3]);
        r.trim(1);
        assert_eq!(r.pop_into(&mut out), 1);
        assert_eq!(out[0], [3.0, 0.0]);
    }

    #[test]
    fn lift_raises_quiet_steady_sound_and_leaves_loud_and_silence() {
        let run = |amp: f32, in_vehicle: bool| {
            let mut lift = Lift::new(48_000.0);
            let mut frames = vec![[amp, -amp]; 48_000];
            lift.process(&mut frames, in_vehicle, 1.0);
            frames[47_999][0] / amp.max(1e-12)
        };
        // An engine at -36 dB in a vehicle: lifted 7 dB (0.35 of 20); on foot 0.2 of 20, 4 dB.
        let engine = run(10f32.powf(-36.0 / 20.0), true);
        assert!((20.0 * engine.log10() - 7.0).abs() < 0.5, "{engine}");
        let foot = run(10f32.powf(-36.0 / 20.0), false);
        assert!((20.0 * foot.log10() - 4.0).abs() < 0.5, "{foot}");
        // A shot near 0 dB and the noise floor stay as they are.
        assert!((run(0.9, true) - 1.0).abs() < 1e-3);
        assert!((run(1e-4, true) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn softening_holds_down_loud_hits() {
        let mut tame = Tame::new(48_000.0);
        let mut frames = vec![[0.9f32, 0.9]; 4_800];
        // Off: untouched.
        tame.process(&mut frames, false);
        assert_eq!(frames[4_799], [0.9, 0.9]);
        // On, a steady loud level (after the 30 Hz high-pass lets a step through) comes down.
        let mut frames: Vec<[f32; 2]> = (0..4_800).map(|i| if i % 200 < 100 { [0.9, 0.9] } else { [-0.9, -0.9] }).collect();
        tame.process(&mut frames, true);
        let peak = frames[2_400..].iter().map(|f| f[0].abs()).fold(0.0, f32::max);
        assert!(peak < 0.75, "{peak}");
    }

    #[test]
    fn interleaves_on_channels_3_and_4() {
        let mut out = [9.0f32; 8];
        interleave(&[[0.1, -0.2], [0.5, 0.9]], 2.0, 4, &mut out);
        assert_eq!(&out[..6], &[0.0, 0.0, 0.2, -0.4, 0.0, 0.0]);
        // Past the knee: bent towards 1, never over it, the order kept.
        assert!(out[6] > 0.9 && out[6] < out[7] && out[7] <= 1.0);
        // Fewer than 4 channels: nothing is played.
        let mut out = [9.0f32; 4];
        interleave(&[[0.1, 0.2], [0.3, 0.4]], 1.0, 2, &mut out);
        assert_eq!(out, [0.0; 4]);
    }

    #[cfg(windows)]
    #[test]
    fn endpoint_names() {
        assert!(player::is_dualsense(
            "Speakers (DualSense Wireless Controller)"
        ));
        assert!(player::is_dualsense("Speakers (Wireless Controller)"));
        assert!(!player::is_dualsense("Speakers (Realtek(R) Audio)"));
    }

    #[test]
    fn haptics_env_parser_trims_whitespace() {
        assert_eq!(parse_haptics_setting(None), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("")), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("   ")), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("0")), HapticsSetting::Off);
        // Windows cmd `set LARP_DS_HAPTICS=0 && ...` leaves a trailing space.
        assert_eq!(parse_haptics_setting(Some("0 ")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some(" off ")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some("FALSE")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some("1")), HapticsSetting::ForceOn);
        assert_eq!(parse_haptics_setting(Some("1 ")), HapticsSetting::ForceOn);
        assert_eq!(
            parse_haptics_setting(Some(" true ")),
            HapticsSetting::ForceOn
        );
    }

    #[test]
    fn haptics_on_by_default_off_when_asked() {
        assert!(haptics_on(None));
        assert!(haptics_on(Some("default")));
        assert!(haptics_on(Some("on")));
        assert!(!haptics_on(Some("off")));
        assert!(!haptics_on(Some("0 ")));
    }
}

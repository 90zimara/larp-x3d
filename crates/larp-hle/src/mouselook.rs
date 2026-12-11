//! Native 1:1 mouse aiming for retail b99f876b, ported from Darner's
//! `mousehook.rs` (v2026.12.04.01; RVAs from the preferred base
//! `0x140000000`).
//!
//! `look_pull` (`0x140e4e3d0`) fills the `LookInputBlock` both cameras read
//! (`camOrbitAimRigNode::Update`, `camFirstPersonOrFreeCam::Update`) with
//! their heading and pitch deltas in radians. Its entry is hooked
//! (`larp_loader::callhook`) to take its return; when it returns, the raw
//! mouse counts gathered since (`WM_INPUT`) are scaled by the sensitivity
//! and the camera's own zoom scale (`+0x30`, `+0x34`) and added to its
//! heading (`+0x00`) and pitch (`+0x04`).
//!
//! The mouse is captured (hidden, held in the client area, its counts
//! taken) while the window has the focus, F10 is closed and the title is
//! in the world and not on a pause, frontend, shop or modal screen (its
//! globals, as Darner reads them). The weapon wheel gives the mouse back to
//! the right stick (`gameinput::mnk`).
//!
//! Without `bindings.ini`, `controls.ini`'s keyboard and mouse (`gameinput::mouse`) hand their
//! captured counts to [`feed`]: the look takes them while the title runs it (in the last 100 ms)
//! out of its menus and the weapon wheel, the right stick the rest; their menus stay the stick's.
//!
//! On the title's menus and map the cursor shows and points (Darner's map
//! and fwui hooks, below; the input side is `gameinput::menumouse`): the
//! menu item under it is selected, and the map's cursor follows it, a drag
//! pans the map and the wheel zooms about it. The vehicle camera's
//! auto-centre: `crate::vehicle`.
//!
//! Fast swipes ([`take_delta`]): a second look camera gets the counts the first took in the same
//! engine tick ([`same_tick`]), and counts are kept for [`TAKE_STALE_US`] (350 ms) between runs of
//! the look; with `LARP_MOUSE_THREAD` (on by default) the raw counts come from a thread of their own
//! (`gameinput::rawthread`). Adapted from LarpCeption d2f1ae8 (larpalpatin, GPL-3.0-or-later),
//! by way of DelusionalWizard/Delusion d81f6c1 (GPL-3.0-or-later). The title's menus and weapon
//! wheel are read once a poll for the raw counts ([`refresh_ui_state`]; the idea from
//! Delusion's DelusionFix v1.7.2, 5651802).

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use larp_loader::callhook::{self, Regs};

/// The build these offsets are of.
pub const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const PREFERRED: usize = 0x1_4000_0000;
const LOOK_PULL: usize = 0x00e4_e3d0;
const LOOK_PULL_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
/// The engine's millisecond clock (u32), as `look_pull` reads it.
const ENGINE_TIME_MS: usize = 0x0abb_ef40;
const UI_FRONTEND_ACTIVE: usize = 0x0984_8c01;
const USER_PAUSE: usize = 0x0abb_e2e0;
const MENU_PAUSE: usize = 0x0abb_e2e1;
const SYS_PAUSE: usize = 0x0744_6278;
const EXTRA_PAUSE: usize = 0x0745_3ed0;
const UI_MODAL_MGR: usize = 0x09e2_4df8;
const LOCAL_PLAYER: usize = 0x0ab5_6e38;
const UI_HUD_MGR: usize = 0x0999_abd8;
const HUD_STD_STATE_VFN: usize = 0x04df_8430;
/// `joaat` hashes of HUD components.
const HUD_QUICK_SELECT: u32 = 0x2c79_0e9c;
const HUD_PAUSE_MENU: u32 = 0x01c4_6ad2;
const HUD_SHOP_MENU: u32 = 0x4ce0_2008;

/// Radians per mouse count at a zoom scale of 1 (Darner's default).
pub const DEFAULT_SENS: f32 = 0.0015;
/// The look counts as running ([`look_live`]: [`feed`] gives it the counts, not the stick) while
/// it ran this recently; past it the cameras did not run (a map, a cut-scene).
const STALE_US: u64 = 100_000;
/// [`take_delta`]'s own staleness, apart from [`STALE_US`] (which still decides, in [`look_live`]
/// for [`feed`], whether counts go to the look or the stick): the counts gathered since the look
/// last ran are dropped only after a gap this long. At 100 ms a frame or streaming hitch dropped a
/// whole fast swipe, the camera skipping it (LarpCeption d2f1ae8, via Delusion d81f6c1).
const TAKE_STALE_US: u64 = 350_000;
/// A second look camera (the orbit and the first-person camera both run while one blends into the
/// other) gets the counts the first took when it runs in the same engine tick (the engine's clock,
/// [`ENGINE_TIME_MS`], unchanged) within [`BLEND_MAX_US`], or within [`BLEND_US`] by the wall clock
/// where the engine's clock reads 0. Before, 1.5 ms by the wall clock alone: a slow frame put the
/// second camera past it, one camera turned by a fast swipe and the other not, and the character
/// flicked between them (adapted from LarpCeption d2f1ae8, larpalpatin, GPL-3.0-or-later, by way of
/// DelusionalWizard/Delusion d81f6c1, GPL-3.0-or-later).
const BLEND_US: u64 = 2_500;
const BLEND_MAX_US: u64 = 45_000;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// The image of [`BUILD`] even when the look hook is not in (a pad only), for
/// [`menu_or_paused`] and [`radial_wheel_active`]: a DualSense goes quiet on
/// menus (StrangerIX).
static STATE_BASE: AtomicUsize = AtomicUsize::new(0);

/// [`BASE`], else [`STATE_BASE`].
fn state_base() -> usize {
    match BASE.load(Ordering::Acquire) {
        0 => STATE_BASE.load(Ordering::Acquire),
        b => b,
    }
}
static AFTER: AtomicUsize = AtomicUsize::new(0);
static SENS_BITS: AtomicU32 = AtomicU32::new(0);
static INVERT_Y: AtomicBool = AtomicBool::new(false);
static CAPTURED: AtomicBool = AtomicBool::new(false);
static RAW_DX: AtomicI32 = AtomicI32::new(0);
static RAW_DY: AtomicI32 = AtomicI32::new(0);
/// When the look last ran (µs since start).
static LAST_LOOK_US: AtomicU64 = AtomicU64::new(0);
/// The last hand-out of counts, for a second camera in the same engine tick ([`same_tick`]).
static LATCH: std::sync::Mutex<Latch> = std::sync::Mutex::new(Latch::new());
/// The window raw input was registered for.
static RAW_WINDOW: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Active `look_pull` calls on this thread: (real return, block).
    static LOOK_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

fn now_us() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// The look hook is in: the mouse aims 1:1.
pub fn installed() -> bool {
    BASE.load(Ordering::Acquire) != 0
}

/// Installs the look hook if mouse and keyboard is on (`bindings.ini`), its
/// `NativeAim` not off and the image (`blake3_hex`) is [`BUILD`]. Call
/// before the title runs.
pub fn install_for(blake3_hex: &str, base: usize) {
    if blake3_hex == BUILD {
        STATE_BASE.store(base, Ordering::Release);
    }
    let Some(aim) = crate::modules::gameinput::aim_settings().or_else(crate::modules::gameinput::direct_aim) else {
        return;
    };
    if !aim.native {
        tracing::info!("mouse aiming: through the right stick (NativeAim = 0)");
        return;
    }
    if blake3_hex != BUILD {
        tracing::info!("mouse aiming: through the right stick (no look hook for this build)");
        return;
    }
    // SAFETY: the image of [`BUILD`] at `base`, before the title runs.
    unsafe { install(base, aim.sensitivity, aim.invert_y, aim.menus, aim.map) };
}

/// Installs the look hook: `base` the title's image, of [`BUILD`];
/// `sensitivity` radians per count (`None`: the default), `invert_y` up and
/// down swapped; `menus` the menus' and the map's mouse, `map` the map's alone.
///
/// # Safety
/// `base` is the mapped title image of [`BUILD`], and no title thread runs.
pub unsafe fn install(base: usize, sensitivity: Option<f32>, invert_y: bool, menus: bool, map: bool) {
    let sens = sensitivity.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(DEFAULT_SENS).clamp(0.00005, 0.05);
    SENS_BITS.store(sens.to_bits(), Ordering::Relaxed);
    INVERT_Y.store(invert_y, Ordering::Relaxed);
    let stub = match callhook::after_stub(look_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!("mouse aiming: not in, its return stub was not made: {e}");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    BASE.store(base, Ordering::Release);
    // SAFETY: the caller's promise; `hook_entry` compares the prologue first.
    match unsafe { callhook::hook_entry(base + LOOK_PULL, &LOOK_PULL_PROLOGUE, look_entered) } {
        Ok(()) => {
            tracing::info!(
                at = format_args!("{:#x}", PREFERRED + LOOK_PULL),
                sensitivity = sens,
                invert_y,
                "mouse aiming: 1:1 through the title's look (released on its menus, F10 and the weapon wheel)"
            );
            // SAFETY: as this function.
            if menus || map {
                unsafe { install_menus(base, menus) };
            }
            // SAFETY: as this function.
            unsafe { crate::vehicle::install(base) };
        }
        Err(e) => {
            BASE.store(0, Ordering::Release);
            tracing::warn!("mouse aiming: not in, the look's entry is not the code expected: {e}");
        }
    }
}

unsafe extern "C" fn look_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers and return slot.
    let regs = unsafe { &mut *regs };
    let block = regs.rcx;
    if !ptr_ok(block) {
        return;
    }
    LOOK_CALLS.with(|c| c.borrow_mut().push((regs.ret, block)));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

unsafe extern "C" fn look_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, block)) = LOOK_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: the stub's return-address slot.
    unsafe { *slot = ret };
    LOOK_BLOCK.store(block, Ordering::Relaxed);
    LOOK_RUNS.fetch_add(1, Ordering::Relaxed);
    diag_look(block as usize);
    let (dx, dy) = take_delta(block as usize);
    if dx == 0 && dy == 0 {
        return;
    }
    crate::vehicle::note_mouse_motion();
    let _ = std::panic::catch_unwind(|| {
        let base = BASE.load(Ordering::Relaxed);
        // The situation's own sensitivity (aiming, a vehicle, an aircraft) over the base.
        let sens = f32::from_bits(SENS_BITS.load(Ordering::Relaxed)) * crate::modules::gameinput::look_scale();
        // SAFETY: `block` is the live `LookInputBlock` the look just filled;
        // the engine clock lies in the image's data.
        unsafe {
            let zoom = |at: usize| (block as *const u8).add(at).cast::<f32>().read_unaligned();
            let zoom = first_person_car(zoom(0x30), zoom(0x34));
            let (dh, dp) = look_delta(dx, dy, sens, zoom, INVERT_Y.load(Ordering::Relaxed));
            let heading = (block as *mut u8).cast::<f32>();
            let pitch = (block as *mut u8).add(0x04).cast::<f32>();
            let (h, p) = (heading.read_unaligned(), pitch.read_unaligned());
            heading.write_unaligned(if h.is_finite() { h + dh } else { dh });
            pitch.write_unaligned(if p.is_finite() { p + dp } else { dp });
            // As a pad's look would leave it: the input fresh, now.
            let now_ms = ((base + ENGINE_TIME_MS) as *const u32).read_unaligned();
            (block as *mut u8).add(0x8c).cast::<f32>().write_unaligned(1.0);
            (block as *mut u8).add(0x90).cast::<u32>().write_unaligned(now_ms);
            (block as *mut u8).add(0x94).write(1);
        }
    });
}

/// The look's zoom scales as the turn uses them: the camera's own, but in a vehicle with the
/// first-person option on (`crate::firstperson`) none below 1, so the car's first-person camera
/// turns as fast as the camera on foot (Skodar's). The first values seen there are logged once.
fn first_person_car(heading: f32, pitch: f32) -> (f32, f32) {
    if !crate::firstperson::on() || crate::vehicle::seat_kind().is_none() {
        return (heading, pitch);
    }
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::info!("mouse aiming: first person in a vehicle: the camera's zoom scales {heading} {pitch}, none below 1 used");
    }
    let lift = |z: f32| if z.is_finite() && z < 1.0 { 1.0 } else { z };
    (lift(heading), lift(pitch))
}

/// The look block the title's look last filled (0 before its first run), and how often it ran.
static LOOK_BLOCK: AtomicU64 = AtomicU64::new(0);
static LOOK_RUNS: AtomicU32 = AtomicU32::new(0);

/// The look block the look last filled (`crate::native`; 0 before the first run).
pub fn look_block() -> u64 {
    LOOK_BLOCK.load(Ordering::Relaxed)
}

fn block_f32(at: u64) -> Option<f32> {
    let block = LOOK_BLOCK.load(Ordering::Relaxed);
    // SAFETY: a look block the title filled (it lives as long as its camera), pointer-checked.
    (ptr_ok(block)).then(|| unsafe { ((block + at) as *const f32).read_unaligned() })
}

/// The look block's zoom scale at `+0x20` (about 1 on foot, 0.5 in binoculars; native-truekeys'
/// reading), 1 before the first run.
pub fn look_zoom() -> f32 {
    block_f32(0x20).filter(|z| z.is_finite()).unwrap_or(1.0)
}

/// The look block's heading and pitch after the last run, and the runs so far.
pub fn look_out() -> (f32, f32, u32) {
    (block_f32(0).unwrap_or(0.0), block_f32(4).unwrap_or(0.0), LOOK_RUNS.load(Ordering::Relaxed))
}

/// The radians a mouse count turns the look from now on (the F10 menu's look sensitivity).
pub fn set_sensitivity(sens: f32) {
    if sens.is_finite() && sens > 0.0 {
        SENS_BITS.store(sens.clamp(0.00005, 0.05).to_bits(), Ordering::Relaxed);
    }
}

/// The heading and pitch (radians) `dx`, `dy` mouse counts turn the look: `sens` radians a count,
/// times the camera's own zoom scale (aiming and scopes slow it; out of range: 1). No dead zone,
/// no curve. RAGE axes: mouse right turns clockwise (heading down), mouse up (dy < 0) raises the
/// pitch, unless `invert_y`.
fn look_delta(dx: i32, dy: i32, sens: f32, zoom: (f32, f32), invert_y: bool) -> (f32, f32) {
    let scale = |z: f32| if z.is_finite() && (0.02..=2.0).contains(&z) { z } else { 1.0 };
    let dh = -(dx as f32) * sens * scale(zoom.0);
    let dp = if invert_y { dy as f32 } else { -(dy as f32) } * sens * scale(zoom.1);
    (dh, dp)
}

/// The title ran the look `last` (µs; 0 never) recently enough at `now` for counts to go to it.
fn look_live(last: u64, now: u64) -> bool {
    last != 0 && now.saturating_sub(last) < STALE_US
}

/// Counts from `gameinput::mouse`'s capture (`controls.ini`): the look's (`true`) while the
/// title runs it, out of its menus, F10 and the weapon wheel; otherwise (`false`) the caller's stick
/// has them. Marks the look captured, so [`take_delta`] hands them out.
pub fn feed(dx: i32, dy: i32) -> bool {
    // The menus and the wheel as the input poll last read them ([`refresh_ui_state`]): this runs
    // for every raw mouse packet (1000-8000 a second, in bursts), and their reads walk the pause
    // globals and the HUD table.
    if !installed() {
        return false;
    }
    let to_stick = if crate::modules::gameinput::f10_open() {
        Some(crate::mousediag::Fed::F10)
    } else if !look_live(LAST_LOOK_US.load(Ordering::Relaxed), now_us()) {
        Some(crate::mousediag::Fed::Stale)
    } else if menu_now() {
        Some(crate::mousediag::Fed::Menu)
    } else if wheel_now() {
        Some(crate::mousediag::Fed::Wheel)
    } else {
        None
    };
    crate::mousediag::fed(to_stick.unwrap_or(crate::mousediag::Fed::Look), dx, dy);
    if to_stick.is_some() {
        return false;
    }
    CAPTURED.store(true, Ordering::Relaxed);
    RAW_DX.fetch_add(dx, Ordering::Relaxed);
    RAW_DY.fetch_add(dy, Ordering::Relaxed);
    true
}

/// The look last ran `last` (µs; 0 never) recently enough at `now` for the counts gathered since
/// to be handed out ([`TAKE_STALE_US`]); else they are dropped.
fn take_live(last: u64, now: u64) -> bool {
    last != 0 && now.saturating_sub(last) < TAKE_STALE_US
}

/// Whether a run of the look on `block` belongs to the engine tick of the last hand-out (on
/// `last_block`, `elapsed_us` ago): it is another camera, the engine's clock (`engine_ms`; 0 where
/// it cannot be read) unchanged since (`last_engine_ms`) within [`BLEND_MAX_US`], or within
/// [`BLEND_US`] by the wall clock. It then gets the same counts.
fn same_tick(block: usize, last_block: usize, engine_ms: u32, last_engine_ms: u32, elapsed_us: u64) -> bool {
    if block == last_block || last_block == 0 || elapsed_us >= BLEND_MAX_US {
        return false;
    }
    (engine_ms != 0 && engine_ms == last_engine_ms) || elapsed_us < BLEND_US
}

/// The last hand-out of counts: the look block it went to, when (µs), the engine's clock then, the
/// counts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Latch {
    block: usize,
    at_us: u64,
    engine_ms: u32,
    dx: i32,
    dy: i32,
}

impl Latch {
    const fn new() -> Self {
        Self { block: 0, at_us: 0, engine_ms: 0, dx: 0, dy: 0 }
    }

    /// The counts for a run of the look on `block` at `now` (µs), the engine's clock `engine_ms`:
    /// the last hand-out's for another camera in its engine tick ([`same_tick`]), else those
    /// `take` gathers, kept for such a camera. Each count is taken once: a camera's next tick
    /// takes only what came since.
    fn hand_out(&mut self, block: usize, now: u64, engine_ms: u32, take: impl FnOnce() -> (i32, i32)) -> (i32, i32) {
        if same_tick(block, self.block, engine_ms, self.engine_ms, now.saturating_sub(self.at_us)) {
            return (self.dx, self.dy);
        }
        let (dx, dy) = take();
        *self = Self { block, at_us: now, engine_ms, dx, dy };
        (dx, dy)
    }
}

/// The engine's clock now (0 before the look hook is in).
fn engine_ms() -> u32 {
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 {
        return 0;
    }
    // SAFETY: the engine clock lies in the mapped image's data.
    unsafe { ((base + ENGINE_TIME_MS) as *const u32).read_unaligned() }
}

/// The counts for one run of the look on `block`.
fn take_delta(block: usize) -> (i32, i32) {
    let now = now_us();
    let last = LAST_LOOK_US.swap(now, Ordering::Relaxed);
    if !CAPTURED.load(Ordering::Relaxed) || wheel_now() || !take_live(last, now) {
        let (dx, dy) = (RAW_DX.swap(0, Ordering::Relaxed), RAW_DY.swap(0, Ordering::Relaxed));
        crate::mousediag::taken(dx, dy, true);
        return (0, 0);
    }
    let engine = engine_ms();
    let mut latch = LATCH.lock().unwrap_or_else(|e| e.into_inner());
    latch.hand_out(block, now, engine, || {
        let (dx, dy) = (RAW_DX.swap(0, Ordering::AcqRel), RAW_DY.swap(0, Ordering::AcqRel));
        crate::mousediag::taken(dx, dy, false);
        (dx, dy)
    })
}

/// `LARP_MOUSE_DIAG`: a run of the look on `block` for `crate::mousediag`, fresh unless a second
/// camera in the engine tick of the last fresh one ([`same_tick`]), with the block's zoom scales.
fn diag_look(block: usize) {
    if !crate::mousediag::on() {
        return;
    }
    static LAST: std::sync::Mutex<(usize, u64, u32)> = std::sync::Mutex::new((0, 0, 0));
    let (now, engine) = (now_us(), engine_ms());
    let fresh = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let fresh = !same_tick(block, last.0, engine, last.2, now.saturating_sub(last.1));
        if fresh {
            *last = (block, now, engine);
        }
        fresh
    };
    // SAFETY: the live look block the look just filled.
    let zoom = |at: usize| unsafe { (block as *const u8).add(at).cast::<f32>().read_unaligned() };
    crate::mousediag::on_look(fresh, zoom(0x20), zoom(0x30));
}

/// The title's menus or pause ([`menu_or_paused`] is some) and its weapon wheel
/// ([`radial_wheel_active`]) as the input poll last read them: bit 0 and bit 1.
static UI_STATE: AtomicU32 = AtomicU32::new(0);
/// When the poll last read them (µs since start); 0: never.
static UI_STATE_US: AtomicU64 = AtomicU64::new(0);
/// Older than this (the poll held up), they are read again where asked.
const UI_STATE_MAX_US: u64 = 50_000;

/// Reads the title's menus and weapon wheel for the raw mouse counts ([`feed`], [`take_delta`],
/// [`ui_mode`]) and the poll itself: once a poll (every 8 ms, `gameinput`'s poll thread), not at
/// every raw mouse packet. Only with the look hook in, whose readers these are (without it
/// nothing is read here that was not before).
pub fn refresh_ui_state() {
    if !installed() {
        return;
    }
    let bits = u32::from(menu_or_paused().is_some()) | (u32::from(radial_wheel_active()) << 1);
    UI_STATE.store(bits, Ordering::Relaxed);
    UI_STATE_US.store(now_us().max(1), Ordering::Release);
}

/// The bit `bit` of [`UI_STATE`] (`bits`), read at `read_at` (µs; 0 never), if still fresh at `now`.
fn ui_state_of(bits: u32, bit: u32, read_at: u64, now: u64) -> Option<bool> {
    (read_at != 0 && now.saturating_sub(read_at) <= UI_STATE_MAX_US).then_some(bits & (1 << bit) != 0)
}

fn ui_state(bit: u32) -> Option<bool> {
    let read_at = UI_STATE_US.load(Ordering::Acquire);
    ui_state_of(UI_STATE.load(Ordering::Relaxed), bit, read_at, now_us())
}

/// The title is on a menu, paused or the map ([`menu_or_paused`]), as the poll last read it; read
/// now when the poll has not (in 50 ms).
pub fn menu_now() -> bool {
    ui_state(0).unwrap_or_else(|| menu_or_paused().is_some())
}

/// The weapon wheel shows ([`radial_wheel_active`]), as the poll last read it; read now when the
/// poll has not (in 50 ms).
pub fn wheel_now() -> bool {
    ui_state(1).unwrap_or_else(radial_wheel_active)
}

/// Whether the mouse is captured for the look now.
pub fn captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
}

/// Captures the mouse (`on`) for the look in `hwnd`, or lets it go: held in
/// the client area while captured. Called every poll; the counts gathered
/// while not captured are dropped.
#[allow(clippy::not_unsafe_ptr_arg_deref)] // `hwnd` is only handed to Win32 as a handle, never dereferenced
pub fn set_captured(hwnd: *mut std::ffi::c_void, on: bool) {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ClipCursor, GetClientRect};
    let was = CAPTURED.swap(on, Ordering::Relaxed);
    if !on {
        RAW_DX.store(0, Ordering::Relaxed);
        RAW_DY.store(0, Ordering::Relaxed);
        if was {
            // SAFETY: releases the clip.
            unsafe { ClipCursor(std::ptr::null()) };
        }
        return;
    }
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a window of this process; plain queries and a clip.
    unsafe {
        if GetClientRect(hwnd, &mut rect) == 0 {
            return;
        }
        let mut tl = POINT { x: rect.left, y: rect.top };
        let mut br = POINT { x: rect.right, y: rect.bottom };
        if ClientToScreen(hwnd, &mut tl) == 0 || ClientToScreen(hwnd, &mut br) == 0 || br.x - tl.x <= 4 || br.y - tl.y <= 4 {
            return;
        }
        let clip = RECT { left: tl.x + 1, top: tl.y + 1, right: br.x - 1, bottom: br.y - 1 };
        // `LARP_CLIP_ONCE` (on by default): set only when Windows does not hold this clip already (this runs at
        // every poll of the title's input; a clip set again each time is a trip into win32k).
        if clip_once() {
            let mut now = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if windows_sys::Win32::UI::WindowsAndMessaging::GetClipCursor(&mut now) != 0
                && (now.left, now.top, now.right, now.bottom) == (clip.left, clip.top, clip.right, clip.bottom)
            {
                return;
            }
        }
        ClipCursor(&clip);
    }
}

/// `LARP_CLIP_ONCE` (on by default since 1.3, `0` sets the clip at every poll as before; larp-frontier
/// RC6): [`set_captured`] skips the clip Windows already holds.
fn clip_once() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| clip_once_of(std::env::var("LARP_CLIP_ONCE").ok().as_deref()))
}

/// [`clip_once`] for the variable's text: on unless `0` / `off`.
fn clip_once_of(given: Option<&str>) -> bool {
    given.map(str::trim).is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"))
}

/// A window message for the look: raw input registered for the window the
/// first time it sends one, and `WM_INPUT`'s counts gathered while
/// captured. Every message goes on to the window.
pub fn window_message(hwnd: *mut std::ffi::c_void, message: u32, lparam: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_INPUT;
    if !installed() || hwnd.is_null() {
        return;
    }
    // The window with the focus (the title's or the one shown in), on its
    // own thread; again only when the focus moves to another of ours.
    // SAFETY: a plain query.
    let foreground = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if foreground == hwnd && RAW_WINDOW.swap(hwnd as usize, Ordering::Relaxed) != hwnd as usize {
        register_raw(hwnd);
    }
    if message == WM_INPUT && CAPTURED.load(Ordering::Relaxed) {
        raw_input(lparam);
    }
}

fn register_raw(hwnd: *mut std::ffi::c_void) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    // `LARP_MOUSE_THREAD` (on by default): the raw input thread has the mouse (registered again there), the window
    // never: one registration a process, the last one taking the mouse from the others.
    if crate::modules::gameinput::rawthread::take_over() {
        return;
    }
    // The mouse (generic desktop page, usage 2), its messages to `hwnd`.
    let rid = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: 0, hwndTarget: hwnd };
    // SAFETY: one device entry for a window of this process, on its thread.
    if unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        tracing::warn!(error = %std::io::Error::last_os_error(), "mouse aiming: raw mouse input not registered");
    } else {
        crate::modules::gameinput::raw_registered();
        tracing::info!("mouse aiming: raw mouse input registered on the game window");
    }
}

/// Raw mouse input is registered again at the next message to a window in front (focus gained, or
/// raw input gone quiet: `gameinput::kbmwatch`).
pub fn forget_raw_window() {
    RAW_WINDOW.store(0, Ordering::Relaxed);
}

fn raw_input(lparam: isize) {
    if let Some((dx, dy)) = raw_motion(lparam) {
        raw_counts(dx, dy);
    }
}

/// A `WM_INPUT`'s (`lparam`) relative mouse motion, on the thread it came to; `None` for anything
/// else (a tablet's absolute positions are left out).
pub(crate) fn raw_motion(lparam: isize) -> Option<(i32, i32)> {
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE,
    };
    let mut buf = [0u64; 8];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: a buffer as large as a mouse's RAWINPUT (48 bytes on x64).
    let read = unsafe {
        GetRawInputData(lparam as HRAWINPUT, RID_INPUT, buf.as_mut_ptr().cast(), &mut size, size_of::<RAWINPUTHEADER>() as u32)
    };
    if read == u32::MAX || (read as usize) < size_of::<RAWINPUTHEADER>() {
        return None;
    }
    // SAFETY: aligned, and at least the header was read.
    let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
    if raw.header.dwType != RIM_TYPEMOUSE {
        return None;
    }
    // SAFETY: a mouse's input.
    let mouse = unsafe { &raw.data.mouse };
    (mouse.usFlags & MOUSE_MOVE_ABSOLUTE == 0).then_some((mouse.lLastX, mouse.lLastY))
}

/// `bindings.ini`'s raw counts (its window's `WM_INPUT`, or `gameinput::rawthread`'s): gathered for
/// the look while it has the mouse captured.
pub(crate) fn raw_counts(dx: i32, dy: i32) {
    if !CAPTURED.load(Ordering::Relaxed) {
        return;
    }
    RAW_DX.fetch_add(dx, Ordering::Relaxed);
    RAW_DY.fetch_add(dy, Ordering::Relaxed);
    note_motion(dx, dy);
}

/// Relative mouse motion from either keyboard and mouse, for [`moved_lately`] (`controls.ini`'s
/// counts did not count before 1.3: its mouse alone never turned the prompts to the keyboard's).
pub fn note_motion(dx: i32, dy: i32) {
    let travel = dx.unsigned_abs().saturating_add(dy.unsigned_abs());
    TRAVEL.fetch_add(travel.min(1 << 16), Ordering::Relaxed);
    if travel > 2 {
        MOVED_US.store(now_us(), Ordering::Relaxed);
    }
}

/// The mouse's travel (raw counts, both axes added up) since the last [`take_travel`].
static TRAVEL: AtomicU32 = AtomicU32::new(0);

/// The mouse's travel since the last call, for the input used last (`gameinput`'s `lastused`:
/// the button prompts follow the device in use, a burst of a few counts being no use).
pub fn take_travel() -> u32 {
    TRAVEL.swap(0, Ordering::Relaxed)
}

/// When the mouse last moved more than a jitter (raw input), microseconds.
static MOVED_US: AtomicU64 = AtomicU64::new(0);

/// Whether the mouse moved in the last 100 ms (the input used last, for the
/// button prompts; larp-frontier).
pub fn moved_lately() -> bool {
    let at = MOVED_US.load(Ordering::Relaxed);
    at != 0 && now_us().saturating_sub(at) < 100_000
}

/// Whether a HUD component of `hash` shows, in the HUD manager's sorted
/// table (`entries`, `count` 16-byte entries), as the title's
/// `0x1452295a0` judges it.
///
/// # Safety
/// `entries` points at `count` entries of the live table.
unsafe fn hud_comp_visible(base: usize, entries: u64, count: usize, hash: u32) -> bool {
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let entry = entries + (mid * 16) as u64;
        // SAFETY: inside the table (the caller).
        let entry_hash = unsafe { (entry as *const u32).read_unaligned() };
        match entry_hash.cmp(&hash) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                // SAFETY: pointers checked before each read.
                unsafe {
                    let comp = ((entry + 8) as *const u64).read_unaligned();
                    if !ptr_ok(comp) {
                        return false;
                    }
                    let vtbl = (comp as *const u64).read_unaligned();
                    if !ptr_ok(vtbl) || ((vtbl + 0x28) as *const u64).read_unaligned() != (base + HUD_STD_STATE_VFN) as u64 {
                        return false;
                    }
                    if ((comp + 0x3a) as *const u8).read() != 2 || ((comp + 0x38) as *const u16).read_unaligned() != 0 {
                        return false;
                    }
                    let vis = ((comp + 0x34) as *const u32).read_unaligned();
                    return (vis & 2) != 0 || (vis & 1) == 0;
                }
            }
        }
    }
    false
}

/// The HUD manager's table: (entries, count), where it reads.
///
/// # Safety
/// `base` is the title's image of [`BUILD`].
unsafe fn hud_table(base: usize) -> Option<(u64, usize)> {
    // SAFETY: the image's data (the caller), pointers checked.
    unsafe {
        let mgr = ((base + UI_HUD_MGR) as *const u64).read_unaligned();
        if !ptr_ok(mgr) {
            return None;
        }
        let entries = ((mgr + 0x20) as *const u64).read_unaligned();
        let count = ((mgr + 0x28) as *const u16).read_unaligned() as usize;
        ((1..=4096).contains(&count) && ptr_ok(entries)).then_some((entries, count))
    }
}

/// The weapon / equipment / radio wheel shows (and no pause or shop menu).
pub fn radial_wheel_active() -> bool {
    let base = state_base();
    if base == 0 || map_active() {
        return false;
    }
    // SAFETY: `BASE` and `STATE_BASE` are set only for the image of [`BUILD`].
    unsafe {
        let byte = |rva: usize| *((base + rva) as *const u8);
        if byte(UI_FRONTEND_ACTIVE) != 0
            || byte(USER_PAUSE) != 0
            || byte(MENU_PAUSE) != 0
            || byte(SYS_PAUSE) != 0
            || ((base + LOCAL_PLAYER) as *const u64).read_unaligned() == 0
        {
            return false;
        }
        let Some((entries, count)) = hud_table(base) else { return false };
        if hud_comp_visible(base, entries, count, HUD_PAUSE_MENU) || hud_comp_visible(base, entries, count, HUD_SHOP_MENU) {
            return false;
        }
        hud_comp_visible(base, entries, count, HUD_QUICK_SELECT)
    }
}

/// Why the mouse is not the look's now, of the title's screens: frontend,
/// pause, no player yet, the pause or shop menu, a modal; `None` in the
/// world (the weapon wheel included).
pub fn menu_or_paused() -> Option<&'static str> {
    let base = state_base();
    if base == 0 {
        return None;
    }
    if map_active() {
        return Some("map");
    }
    // SAFETY: `BASE` and `STATE_BASE` are set only for the image of [`BUILD`].
    unsafe {
        let byte = |rva: usize| *((base + rva) as *const u8);
        if byte(UI_FRONTEND_ACTIVE) != 0 {
            return Some("frontend");
        }
        if byte(USER_PAUSE) != 0 {
            return Some("user_pause");
        }
        if byte(MENU_PAUSE) != 0 {
            return Some("menu_pause");
        }
        if byte(SYS_PAUSE) != 0 {
            return Some("sys_pause");
        }
        if ((base + LOCAL_PLAYER) as *const u64).read_unaligned() == 0 {
            return Some("no_local_player");
        }
        if let Some((entries, count)) = hud_table(base) {
            if hud_comp_visible(base, entries, count, HUD_PAUSE_MENU) {
                return Some("pause_menu");
            }
            if hud_comp_visible(base, entries, count, HUD_SHOP_MENU) {
                return Some("shop_menu");
            }
            if hud_comp_visible(base, entries, count, HUD_QUICK_SELECT) {
                return None;
            }
        }
        if ((base + EXTRA_PAUSE) as *const u32).read_unaligned() != 0 {
            return Some("extra_pause");
        }
        let modal = ((base + UI_MODAL_MGR) as *const u64).read_unaligned();
        if ptr_ok(modal) && ((modal + 0x14) as *const u32).read_unaligned() != 0 {
            return Some("modal");
        }
    }
    None
}

// ---- The map and the menus (Darner's map and fwui hooks) ----

const MAP_MGR: usize = 0x074f_c260;
const MAP_INPUT_HANDLER_VTABLE: usize = 0x061b_ae50;
const MAP_UPDATE_ENTRY: usize = 0x0232_2ea0;
const MAP_UPDATE_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const MAP_BIND_INPUT: usize = 0x0232_3df0;
const MAP_BIND_PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40];
const MAP_UNBIND_INPUT: usize = 0x0232_2a20;
const MAP_UNBIND_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x20];
const MAP_UNBIND_CHECK: [u8; 10] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x83, 0x79, 0x48, 0x00];
const MAP_DTOR_ENTRY: usize = 0x0232_2dc0;
const MAP_DTOR_PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
const MAP_GET_CAM_SITE: usize = 0x0232_2ec3;
const MAP_GET_CAM_TARGET: usize = 0x0232_4020;
const MAP_CENTER_CURSOR_SITE: usize = 0x0232_3392;
const MAP_ADD_TARGET_DELTA: usize = 0x022d_aac0;
const MAP_ADD_TARGET_DELTA_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x60];
const MAP_ZOOM_STEP_PIVOT: usize = 0x022d_af20;
const MAP_ZOOM_STEP_PIVOT_PROLOGUE: [u8; 12] = [0x48, 0x83, 0xec, 0x28, 0x48, 0x83, 0xb9, 0xc0, 0x01, 0x00, 0x00, 0x00];
const MAP_SCREEN_NORM_TO_WORLD: usize = 0x022d_a8c0;
const MAP_SCREEN_NORM_TO_WORLD_PROLOGUE: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x30, 0x48, 0x89, 0xce];
const MAP_SET_INTERIOR_MODE: usize = 0x022d_a980;
const MAP_SET_INTERIOR_MODE_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48];
const MAP_ON_DRAG_POST: usize = 0x022c_9be0;
const MAP_ON_DRAG_POST_PROLOGUE: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x40, 0xc4, 0xe2, 0x79];
const MAP_SET_CURSOR_NORM: usize = 0x0232_46d0;
const MAP_SET_CURSOR_NORM_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x50, 0xc5];
const MAP_INIT_CURSOR: usize = 0x0232_4060;
const MAP_INIT_CURSOR_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x48, 0x48, 0x89];
const MAP_SET_CURSOR_ACTIVE: usize = 0x0232_40c0;
const MAP_SET_CURSOR_ACTIVE_PROLOGUE: [u8; 8] = [0x48, 0x81, 0xc1, 0x59, 0x01, 0x00, 0x00, 0x45];
const MAP_MARK_PANNED: usize = 0x0232_4120;
const MAP_MARK_PANNED_PROLOGUE: [u8; 8] = [0x38, 0x91, 0x5b, 0x01, 0x00, 0x00, 0x75, 0x01];
const MAP_MGR_RESET_IDLE: usize = 0x022d_dfc0;
const MAP_MGR_RESET_IDLE_PROLOGUE: [u8; 8] = [0xc7, 0x81, 0xb8, 0x04, 0x00, 0x00, 0x00, 0x00];
/// The map counts as open this long after its handler last updated.
const MAP_UPDATE_STALE_US: u64 = 250_000;
/// Map drag: Darner's default 2.5, at which the map follows the cursor 1:1.
const MAP_DRAG_SENS: f32 = 2.5;

const UI_SCREENS_LOOP: usize = 0x022b_f310;
const UI_SCREENS_LOOP_PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20];
const FWUI_GET_BOUNDS: usize = 0x0108_abf0;
const FWUI_GET_BOUNDS_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40, 0x48];
const FWUI_IS_FOCUSABLE_1: usize = 0x0232_f250;
const FWUI_IS_FOCUSABLE_1_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d];
const FWUI_IS_FOCUSABLE_2: usize = 0x02a2_95f0;
const FWUI_IS_FOCUSABLE_2_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d];
const FWUI_DYN_LIST_WIDGET: usize = 0x008e_84e0;
const FWUI_DYN_LIST_WIDGET_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d];
const FWUI_LIST_ITEM_ID0: usize = 0x02a2_bc50;
const FWUI_LIST_ITEM_ID0_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x89, 0xd6];
const FWUI_CTRL_PROCESS_FOCUS: usize = 0x0232_e580;
const FWUI_CTRL_PROCESS_FOCUS_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57];
const FWUI_CTRL_SET_TARGET: usize = 0x0232_f300;
const FWUI_CTRL_SET_TARGET_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const FWUI_MGR_PROCESS_FOCUS: usize = 0x02a2_8670;
const FWUI_MGR_PROCESS_FOCUS_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
const FWUI_MGR_SET_TARGET: usize = 0x02a2_8820;
const FWUI_MGR_SET_TARGET_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57];

static MAP_CAM_AFTER: AtomicUsize = AtomicUsize::new(0);
static LIVE_MAP_HANDLER: AtomicUsize = AtomicUsize::new(0);
static LIVE_MAP_CAM: AtomicUsize = AtomicUsize::new(0);
static LAST_MAP_UPDATE_US: AtomicU64 = AtomicU64::new(0);
static MAP_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_ZOOM_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_HELPERS_OK: AtomicBool = AtomicBool::new(false);
static MAP_RAYCAST_OK: AtomicBool = AtomicBool::new(false);
static LOGGED_MAP: AtomicBool = AtomicBool::new(false);
/// The menus' and the map's mouse is on (`MenuMouse`, its hooks tried), or
/// the map's alone (controls.ini's `map_mouse`).
static MENUS_ON: AtomicBool = AtomicBool::new(false);
/// The menus' share is on too (`MenuMouse`: the item under the cursor selected).
static HOVER_ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Active `get_map_cam` calls from the map's update on this thread: the real return.
    static MAP_CAM_CALLS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

use crate::modules::gameinput::menumouse::{self as mm, UiMode};

/// What the mouse is for now: the map, a menu, or the world (also with F10
/// open, or without the hooks).
pub fn ui_mode() -> UiMode {
    if !MENUS_ON.load(Ordering::Relaxed) || crate::modules::gameinput::f10_open() {
        return UiMode::None;
    }
    if map_active() {
        return UiMode::Map;
    }
    // As the poll last read it (this runs at every window message, raw mouse packets included).
    ui_mode_off_map(HOVER_ON.load(Ordering::Relaxed), menu_now())
}

/// [`ui_mode`] off the map: a menu is the mouse's only with the menus' share on (`hover`).
fn ui_mode_off_map(hover: bool, menu: bool) -> UiMode {
    if hover && menu { UiMode::Menu } else { UiMode::None }
}

/// The map's mouse (and, with `MenuMouse`, the menus') had its hooks tried.
pub fn menus_on() -> bool {
    MENUS_ON.load(Ordering::Relaxed)
}

/// The wheel zooms the map about the cursor (else the triggers zoom it).
pub fn map_zoom_hooked() -> bool {
    MAP_ZOOM_HOOKED.load(Ordering::Relaxed)
}

fn image_bytes(base: usize, rva: usize, n: usize) -> &'static [u8] {
    // SAFETY: inside the image of [`BUILD`] (its offsets).
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct Vec4([f32; 4]);

#[repr(C)]
struct HitTarget {
    widget: u64,
    slot_idx: i32,
    sub_idx: i32,
    item_id0: i32,
    item_id1: i32,
}

impl HitTarget {
    fn widget(widget: u64) -> Self {
        Self { widget, slot_idx: -1, sub_idx: -1, item_id0: -1, item_id1: -1 }
    }
}

unsafe fn widget_from_holder(holder: u64) -> Option<u64> {
    if !ptr_ok(holder) {
        return None;
    }
    // SAFETY: a widget holder (`0x14530dc70` reads `+0x10`).
    let w = unsafe { ((holder + 0x10) as *const u64).read_unaligned() };
    ptr_ok(w).then_some(w)
}

unsafe fn widget_visible(w: u64) -> bool {
    if !ptr_ok(w) {
        return false;
    }
    // SAFETY: an `fwuiWidget`; as `0x14530e200` reads its visibility.
    unsafe {
        ptr_ok((w as *const u64).read_unaligned())
            && ((w + 0x148) as *const u32).read_unaligned() & 0x400 == 0
            && ((w + 0x153) as *const u8).read() == 1
            && ((w + 0x155) as *const u8).read() == 1
    }
}

unsafe fn map_handler_bound(base: usize, handler: u64) -> bool {
    if base == 0 || !ptr_ok(handler) {
        return false;
    }
    // SAFETY: checked pointer; the handler's vtable, its behaviour active
    // (`+0x3c`) and its input bound (`+0x48`).
    unsafe {
        (handler as *const u64).read_unaligned() == (base + MAP_INPUT_HANDLER_VTABLE) as u64
            && ((handler + 0x3c) as *const u8).read() != 0
            && ptr_ok(((handler + 0x48) as *const u64).read_unaligned())
    }
}

unsafe fn map_active_at(base: usize, handler: u64, cam: u64, recent: bool) -> bool {
    // SAFETY: the handler checked first; the camera a visible widget with a viewport.
    unsafe {
        if !recent || !map_handler_bound(base, handler) {
            return false;
        }
        let cam = if ptr_ok(cam) && cam & 0x0f == 0 {
            cam
        } else {
            match widget_from_holder(((handler + 0x30) as *const u64).read_unaligned()) {
                Some(c) => c,
                None => return false,
            }
        };
        widget_visible(cam) && ptr_ok(((cam + 0x1c0) as *const u64).read_unaligned())
    }
}

/// The title's map is open and updating.
pub fn map_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !MAP_HOOKED.load(Ordering::Relaxed) {
        return false;
    }
    let last = LAST_MAP_UPDATE_US.load(Ordering::Acquire);
    let recent = last != 0 && now_us().saturating_sub(last) <= MAP_UPDATE_STALE_US;
    // SAFETY: the image of [`BUILD`].
    unsafe {
        map_active_at(
            base,
            LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64,
            LIVE_MAP_CAM.load(Ordering::Acquire) as u64,
            recent,
        )
    }
}

fn forget_map() {
    LIVE_MAP_HANDLER.store(0, Ordering::Release);
    LIVE_MAP_CAM.store(0, Ordering::Release);
    LAST_MAP_UPDATE_US.store(0, Ordering::Release);
    mm::set_map_cursor_active(false);
}

unsafe extern "C" fn map_update_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: checked pointers.
    unsafe {
        if base == 0
            || !ptr_ok(handler)
            || (handler as *const u64).read_unaligned() != (base + MAP_INPUT_HANDLER_VTABLE) as u64
        {
            return;
        }
        if map_handler_bound(base, handler) {
            LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
            LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
        } else if LIVE_MAP_HANDLER.load(Ordering::Relaxed) == handler as usize {
            forget_map();
        }
    }
}

unsafe extern "C" fn map_bind_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: checked pointers.
    unsafe {
        if !map_handler_bound(base, handler) {
            return;
        }
        LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
        LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
        if let Some(cam) = widget_from_holder(((handler + 0x30) as *const u64).read_unaligned())
            && cam & 0x0f == 0
        {
            LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
        }
    }
}

unsafe extern "C" fn map_unbound(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx as usize };
    if handler != 0 && LIVE_MAP_HANDLER.load(Ordering::Acquire) == handler {
        forget_map();
    }
}

/// The map re-centres its cursor (`call MAP_SET_CURSOR_NORM` at
/// `0x142323392`): to the mouse's, while the mouse has the map.
unsafe extern "C" fn map_center_cursor_before(regs: *mut Regs) {
    if ui_mode() != UiMode::Map || !mm::map_cursor_active() {
        return;
    }
    // SAFETY: `callhook`'s saved registers.
    let regs = unsafe { &*regs };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !ptr_ok(regs.rcx) || !ptr_ok(regs.rdx) {
        return;
    }
    // SAFETY: `rdx` the call's cursor buffer (`[f32; 4]` on its stack).
    unsafe {
        (regs.rdx as *mut [f32; 2]).write_unaligned(mm::cursor_norm());
        if MAP_HELPERS_OK.load(Ordering::Relaxed) && ((regs.rcx + 0x159) as *const u8).read() == 0 {
            let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            set_active(regs.rcx, 1);
        }
    }
}

unsafe extern "C" fn map_get_cam_before(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers and return slot.
    let regs = unsafe { &mut *regs };
    MAP_CAM_CALLS.with(|c| c.borrow_mut().push(regs.ret));
    regs.ret = MAP_CAM_AFTER.load(Ordering::Relaxed) as u64;
}

unsafe fn ensure_map_cursor(base: usize, handler: u64) {
    if !MAP_HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: a live handler on the map's thread; as `0x1423237a6` starts its cursor.
    unsafe {
        if ((handler + 0x159) as *const u8).read() == 0 {
            let init: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_INIT_CURSOR);
            let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            init(handler);
            set_active(handler, 1);
        }
    }
}

unsafe fn after_pan_or_zoom(base: usize, handler: u64, cam: u64) {
    if !MAP_HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: live handler and camera; the helpers' prologues checked.
    unsafe {
        ((cam + 0x48b) as *mut u8).write(2);
        let on_drag_post: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_ON_DRAG_POST);
        on_drag_post(cam);
        let mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
        if ptr_ok(mgr) {
            let reset_idle: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_MGR_RESET_IDLE);
            reset_idle(mgr);
        }
        let mark_panned: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_MARK_PANNED);
        mark_panned(handler, 1);
    }
}

unsafe fn cancel_pan_lerp(cam: u64) {
    // SAFETY: a live camera.
    unsafe {
        if ((cam + 0x350) as *const u32).read_unaligned() != 0 {
            ((cam + 0x350) as *mut u32).write_unaligned(0);
            ((cam + 0x478) as *mut u32).write_unaligned(0);
        }
    }
}

/// A drag as the world's motion under the cursor: both cursor points cast
/// onto the map's plane.
unsafe fn drag_world_delta(base: usize, cam: u64, step: mm::DragStep) -> Option<[f32; 2]> {
    if !MAP_RAYCAST_OK.load(Ordering::Relaxed) || step.prev_norm == step.cur_norm {
        return None;
    }
    let safe = |p: [f32; 2]| (0.02..=0.98).contains(&p[0]) && (0.12..=0.98).contains(&p[1]);
    let (a, b) = if safe(step.prev_norm) && safe(step.cur_norm) {
        (step.prev_norm, step.cur_norm)
    } else {
        let dx = (step.cur_norm[0] - step.prev_norm[0]).clamp(-0.8, 0.8);
        let dy = (step.cur_norm[1] - step.prev_norm[1]).clamp(-0.7, 0.7);
        ([0.5 - 0.5 * dx, 0.5 - 0.5 * dy], [0.5 + 0.5 * dx, 0.5 + 0.5 * dy])
    };
    // SAFETY: a live camera; the cast's prologue checked.
    unsafe {
        let viewport = ((cam + 0x1c0) as *const u64).read_unaligned();
        let plane = ((cam + 0x308) as *const f32).read_unaligned();
        if !ptr_ok(viewport) || !plane.is_finite() {
            return None;
        }
        let to_world: unsafe extern "C" fn(u64, *const [f32; 4], f32, *mut [f32; 4]) -> u8 =
            std::mem::transmute(base + MAP_SCREEN_NORM_TO_WORLD);
        let (pa, pb) = (Vec4([a[0], a[1], 0.0, 0.0]), Vec4([b[0], b[1], 0.0, 0.0]));
        let (mut wa, mut wb) = (Vec4([f32::NAN; 4]), Vec4([f32::NAN; 4]));
        if to_world(viewport, &pa.0, plane, &mut wa.0) == 0 || to_world(viewport, &pb.0, plane, &mut wb.0) == 0 {
            return None;
        }
        let k = MAP_DRAG_SENS / 2.5;
        let (dx, dy) = ((wa.0[0] - wb.0[0]) * k, (wa.0[1] - wb.0[1]) * k);
        (dx.is_finite() && dy.is_finite() && (dx != 0.0 || dy != 0.0) && dx.hypot(dy) <= 8_000.0).then_some([dx, dy])
    }
}

/// Without the cast: pixels rotated by the map's heading over its zoom.
fn drag_pixels_delta(dx: i32, dy: i32, heading_deg: f32, zoom: f32) -> [f32; 2] {
    let (u, v) = (-(dx as f32), dy as f32);
    let zoom = if zoom.is_finite() && zoom > 0.05 { zoom } else { 1.0 };
    let (s, c) = if heading_deg.is_finite() { heading_deg.to_radians().sin_cos() } else { (0.0, 1.0) };
    let k = MAP_DRAG_SENS / zoom;
    [(u * c + v * s) * k, (v * c - u * s) * k]
}

unsafe extern "C" fn map_cam_returned(rax: u64, slot: *mut u64) {
    let Some(ret) = MAP_CAM_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: the stub's return-address slot.
    unsafe { *slot = ret };
    let base = BASE.load(Ordering::Acquire);
    let handler = LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64;
    let cam = rax;
    // SAFETY: pointers checked before the map's state is read.
    if base == 0 || !ptr_ok(cam) || cam & 0x0f != 0 || !unsafe { map_active_at(base, handler, cam, true) } {
        let _ = (mm::take_drag(), mm::take_zoom_wheel());
        return;
    }
    LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
    LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
    if !LOGGED_MAP.swap(true, Ordering::Relaxed) {
        tracing::info!("menu mouse: the map is open, its cursor follows the mouse");
    }
    if ui_mode() != UiMode::Map {
        let _ = (mm::take_drag(), mm::take_zoom_wheel());
        return;
    }
    // Opening: what is queued waits.
    // SAFETY: a live camera.
    if unsafe { ((cam + 0x450) as *const u32).read_unaligned() } != 0 {
        return;
    }
    let drag = mm::take_drag();
    let wheel = mm::take_zoom_wheel();
    let follow = mm::map_cursor_active();
    if !follow && drag.is_none() && wheel == 0 {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: handler and camera live on this, the map's, thread; every
        // function called had its prologue checked at install.
        unsafe {
            if follow && MAP_HELPERS_OK.load(Ordering::Relaxed) {
                ensure_map_cursor(base, handler);
                // Not locked onto a blip or pulled toward one while the mouse points.
                ((cam + 0x48b) as *mut u8).write(2);
                let norm = mm::cursor_norm();
                let set_norm: unsafe extern "C" fn(u64, *const [f32; 2]) =
                    std::mem::transmute(base + MAP_SET_CURSOR_NORM);
                let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                set_norm(handler, &norm);
                set_active(handler, 1);
            }
            if let Some(step) = drag {
                ensure_map_cursor(base, handler);
                cancel_pan_lerp(cam);
                let delta = drag_world_delta(base, cam, step).unwrap_or_else(|| {
                    let heading = ((cam + 0x238) as *const f32).read_unaligned();
                    let zoom = ((cam + 0x314) as *const f32).read_unaligned();
                    drag_pixels_delta(step.dx_px, step.dy_px, heading, zoom)
                });
                if delta.iter().all(|d| d.is_finite()) && delta != [0.0, 0.0] {
                    let d = Vec4([delta[0], delta[1], 0.0, 0.0]);
                    let add: unsafe extern "C" fn(u64, *const [f32; 4]) -> u8 =
                        std::mem::transmute(base + MAP_ADD_TARGET_DELTA);
                    let _ = add(cam, &d.0);
                    after_pan_or_zoom(base, handler, cam);
                }
            }
            if wheel != 0 && MAP_ZOOM_HOOKED.load(Ordering::Relaxed) {
                ensure_map_cursor(base, handler);
                cancel_pan_lerp(cam);
                if ((cam + 0x3cc) as *const u8).read() != 0 {
                    // An interior's map: out of it on a wheel down (unless the title locks it).
                    let mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
                    let locked = ptr_ok(mgr) && ((mgr + 0x486) as *const u8).read() != 0;
                    if wheel < 0 && !locked && MAP_HELPERS_OK.load(Ordering::Relaxed) {
                        let set_interior: unsafe extern "C" fn(u64, u8, u8) =
                            std::mem::transmute(base + MAP_SET_INTERIOR_MODE);
                        let set_active: unsafe extern "C" fn(u64, u8) =
                            std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                        set_interior(cam, 0, 1);
                        set_active(handler, 1);
                        after_pan_or_zoom(base, handler, cam);
                    }
                } else {
                    let factor = 1.24_f32.powf((wheel as f32 / 120.0).clamp(-12.0, 12.0));
                    if factor.is_finite() && factor > 0.0 {
                        let [x, y] = mm::cursor_norm();
                        let pivot = Vec4([x, y, 0.0, 0.0]);
                        let zoom: unsafe extern "C" fn(u64, f32, *const [f32; 4]) -> u8 =
                            std::mem::transmute(base + MAP_ZOOM_STEP_PIVOT);
                        let _ = zoom(cam, factor, &pivot.0);
                        after_pan_or_zoom(base, handler, cam);
                    }
                }
            }
        }
    });
}

unsafe fn focus_input_active(node: u64) -> bool {
    // SAFETY: checked pointers; as `0x14232f2f0`.
    unsafe {
        ptr_ok(node) && {
            let p = ((node + 0x48) as *const u64).read_unaligned();
            ptr_ok(p) && ((p + 0x20) as *const u8).read() != 0
        }
    }
}

unsafe fn top_root_widget(mut w: u64) -> u64 {
    for _ in 0..16 {
        // SAFETY: checked pointers; the parent at `+0x70`.
        let parent = unsafe { ((w + 0x70) as *const u64).read_unaligned() };
        if !ptr_ok(parent) || parent == w {
            break;
        }
        w = parent;
    }
    w
}

unsafe fn widget_bounds(base: usize, w: u64) -> Option<[f32; 4]> {
    let mut rect = Vec4::default();
    // SAFETY: a live widget; the prologue checked.
    unsafe {
        let get: unsafe extern "C" fn(u64, *mut [f32; 4]) = std::mem::transmute(base + FWUI_GET_BOUNDS);
        get(w, &mut rect.0);
    }
    (rect.0.iter().all(|v| v.is_finite()) && rect.0[2] > 1e-4 && rect.0[3] > 1e-4).then_some(rect.0)
}

/// The area of `rect` (x, y, w, h) if it holds the point.
fn rect_area_at(rect: [f32; 4], px: f32, py: f32) -> Option<f32> {
    let [x, y, w, h] = rect;
    const EPS: f32 = 0.001;
    (w > 0.0 && h > 0.0 && px >= x - EPS && px <= x + w + EPS && py >= y - EPS && py <= y + h + EPS)
        .then_some(w * h)
}

#[derive(Clone, Copy)]
enum Hover {
    /// A focus controller's (`mgr == false`) or a focus manager's widget.
    Widget { mgr: bool, root: u64, widget: u64 },
    /// An item of a list.
    ListItem { mgr: bool, root: u64, list: u64, list_widget: u64, id0: i32 },
}

/// The smallest under the cursor wins.
fn consider(best: &mut Option<(f32, Hover)>, area: f32, hover: Hover) {
    if area > 0.0 && best.is_none_or(|(a, _)| area < a) {
        *best = Some((area, hover));
    }
}

unsafe fn hovered_list_item(base: usize, root: u64, px: f32, py: f32, depth: usize) -> Option<(i32, f32)> {
    // SAFETY: live widgets; the prologues checked.
    unsafe {
        if depth > 5 || !widget_visible(root) {
            return None;
        }
        let count = ((root + 0x16c) as *const i32).read_unaligned();
        let children = ((root + 0x170) as *const u64).read_unaligned();
        if !(1..=512).contains(&count) || !ptr_ok(children) {
            return None;
        }
        let dyn_list: unsafe extern "C" fn(u64) -> u64 = std::mem::transmute(base + FWUI_DYN_LIST_WIDGET);
        let item_id0: unsafe extern "C" fn(u64, i32) -> i32 = std::mem::transmute(base + FWUI_LIST_ITEM_ID0);
        let is_list = dyn_list(root) != 0;
        let mut best: Option<(i32, f32)> = None;
        for i in 0..count as usize {
            let child = ((children + (i * 8) as u64) as *const u64).read_unaligned();
            if !widget_visible(child) {
                continue;
            }
            if let Some((id, area)) = hovered_list_item(base, child, px, py, depth + 1)
                && best.is_none_or(|(_, a)| area < a)
            {
                best = Some((id, area));
            }
            if is_list
                && let Some(bounds) = widget_bounds(base, child)
                && let Some(area) = rect_area_at(bounds, px, py)
                && best.is_none_or(|(_, a)| area < a)
            {
                let id = item_id0(root, i as i32);
                if id != -1 {
                    best = Some((id, area));
                }
            }
        }
        best
    }
}

/// Walks a focus controller's (`mgr == false`) or a sibling focus
/// manager's tree for what is under the cursor; their layouts differ by a
/// few offsets.
#[allow(clippy::too_many_arguments)]
unsafe fn walk_focus(
    base: usize,
    mgr: bool,
    root: u64,
    node: u64,
    px: f32,
    py: f32,
    depth: usize,
    best: &mut Option<(f32, Hover)>,
) {
    let (children_at, count_at, list_at, focusable) =
        if mgr { (0x58, 0x60, 0x198, base + FWUI_IS_FOCUSABLE_2) } else { (0x60, 0x68, 0x1a8, base + FWUI_IS_FOCUSABLE_1) };
    // SAFETY: live focus nodes (checked as they are reached); prologues checked.
    unsafe {
        if depth > 6 || !focus_input_active(node) {
            return;
        }
        let focusable: unsafe extern "C" fn(u64) -> u8 = std::mem::transmute(focusable);
        let count = ((node + count_at) as *const u16).read_unaligned() as usize;
        let children = ((node + children_at) as *const u64).read_unaligned();
        if (1..=256).contains(&count) && ptr_ok(children) {
            for i in 0..count {
                let child = ((children + (i * 8) as u64) as *const u64).read_unaligned();
                if !focus_input_active(child) {
                    continue;
                }
                let Some(w) = widget_from_holder(((child + 0x30) as *const u64).read_unaligned()) else { continue };
                if !widget_visible(w) {
                    continue;
                }
                let sub = ((child + count_at) as *const u16).read_unaligned();
                if sub > 0 {
                    walk_focus(base, mgr, root, child, px, py, depth + 1, best);
                }
                if focusable(child) == 0 {
                    continue;
                }
                if ((child + list_at) as *const u32).read_unaligned() != 0 {
                    if let Some((id0, area)) = hovered_list_item(base, w, px, py, 0) {
                        consider(best, area, Hover::ListItem { mgr, root, list: child, list_widget: w, id0 });
                    }
                } else if sub == 0
                    && let Some(bounds) = widget_bounds(base, w)
                    && let Some(area) = rect_area_at(bounds, px, py)
                {
                    consider(best, area, Hover::Widget { mgr, root, widget: w });
                }
            }
        } else if ((node + list_at) as *const u32).read_unaligned() != 0
            && focusable(node) != 0
            && let Some(w) = widget_from_holder(((node + 0x30) as *const u64).read_unaligned())
            && let Some((id0, area)) = hovered_list_item(base, w, px, py, 0)
        {
            consider(best, area, Hover::ListItem { mgr, root, list: node, list_widget: w, id0 });
        }
    }
}

/// The title's screens take their focus (`0x1422bf310`, `ecx` the count,
/// `rdx` the screens): first, what the cursor moved onto is selected.
unsafe extern "C" fn ui_screens_before(regs: *mut Regs) {
    if ui_mode() != UiMode::Menu {
        return;
    }
    let Some([nx, ny]) = mm::take_hover_if_moved() else { return };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: `callhook`'s saved registers.
    let regs = unsafe { &*regs };
    let count = regs.rcx as u32 as usize;
    let screens = regs.rdx;
    if base == 0 || !(1..=64).contains(&count) || !ptr_ok(screens) {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: the screens' live focus objects, checked as read; every
        // function called had its prologue checked at install.
        unsafe {
            let mut best = None;
            for i in 0..count {
                let wrapper = ((screens + (i * 8) as u64) as *const u64).read_unaligned();
                if !ptr_ok(wrapper) {
                    continue;
                }
                let kind = ((wrapper + 8) as *const u8).read();
                let obj = (wrapper as *const u64).read_unaligned();
                if kind > 1 || !focus_input_active(obj) {
                    continue;
                }
                let Some(root_w) = widget_from_holder(((obj + 0x30) as *const u64).read_unaligned()) else {
                    continue;
                };
                if !widget_visible(root_w) {
                    continue;
                }
                let (px, py) = match widget_bounds(base, top_root_widget(root_w)) {
                    Some([rx, ry, rw, rh]) => (rx + nx * rw, ry + ny * rh),
                    None => (nx, ny),
                };
                walk_focus(base, kind == 1, obj, obj, px, py, 0, &mut best);
            }
            let Some((_, hover)) = best else { return };
            let set_target = |mgr: bool, root: u64, widget: u64| {
                let (at, how) = if mgr { (FWUI_MGR_SET_TARGET, 2) } else { (FWUI_CTRL_SET_TARGET, 3) };
                let f: unsafe extern "C" fn(u64, *const HitTarget, u32) = std::mem::transmute(base + at);
                let target = HitTarget::widget(widget);
                f(root, &target, how);
            };
            match hover {
                Hover::Widget { mgr, root, widget } => set_target(mgr, root, widget),
                Hover::ListItem { mgr, root, list, list_widget, id0 } => {
                    if list != root {
                        set_target(mgr, root, list_widget);
                    }
                    let (current, wanted, how, process) =
                        if mgr { (0x190, 0x178, 2, FWUI_MGR_PROCESS_FOCUS) } else { (0x19c, 0x180, 3, FWUI_CTRL_PROCESS_FOCUS) };
                    if ((list + current) as *const i32).read_unaligned() != id0 {
                        ((list + wanted) as *mut u32).write_unaligned(id0 as u32);
                        ((list + wanted + 4) as *mut u32).write_unaligned(u32::MAX);
                        let f: unsafe extern "C" fn(u64, u32, u8) = std::mem::transmute(base + process);
                        f(list, how, 1);
                    }
                }
            }
        }
    });
}

/// The map's hooks and, with `hover` (`MenuMouse`), the menus', after the look's.
///
/// # Safety
/// As [`install`].
unsafe fn install_menus(base: usize, hover: bool) {
    MENUS_ON.store(true, Ordering::Release);
    HOVER_ON.store(hover, Ordering::Release);
    let same = |rva: usize, bytes: &[u8]| image_bytes(base, rva, bytes.len()) == bytes;
    // SAFETY (each hook below): the image of [`BUILD`] before the title
    // runs; each entry's prologue (or call site's target) is compared first.
    match unsafe { callhook::hook_entry(base + MAP_UPDATE_ENTRY, &MAP_UPDATE_PROLOGUE, map_update_entered) } {
        Ok(()) => {
            let bind = unsafe { callhook::hook_entry(base + MAP_BIND_INPUT, &MAP_BIND_PROLOGUE, map_bind_entered) };
            let unbind = if same(MAP_UNBIND_INPUT, &MAP_UNBIND_CHECK) {
                unsafe { callhook::hook_entry(base + MAP_UNBIND_INPUT, &MAP_UNBIND_PROLOGUE, map_unbound) }
            } else {
                Ok(())
            };
            let dtor = unsafe { callhook::hook_entry(base + MAP_DTOR_ENTRY, &MAP_DTOR_PROLOGUE, map_unbound) };
            if let Err(e) = bind.and(unbind).and(dtor) {
                tracing::warn!("menu mouse: a map hook is not in ({e}); the map may keep the mouse a moment longer");
            }
            MAP_HOOKED.store(true, Ordering::Release);
        }
        Err(e) => tracing::warn!("menu mouse: no map (its update is not the code expected: {e})"),
    }
    if MAP_HOOKED.load(Ordering::Relaxed) && same(MAP_ADD_TARGET_DELTA, &MAP_ADD_TARGET_DELTA_PROLOGUE) {
        match callhook::after_stub(map_cam_returned) {
            Ok(stub) => {
                MAP_CAM_AFTER.store(stub, Ordering::Relaxed);
                match unsafe {
                    callhook::redirect_call(base + MAP_GET_CAM_SITE, base + MAP_GET_CAM_TARGET, map_get_cam_before)
                } {
                    Ok(()) => {
                        MAP_ZOOM_HOOKED
                            .store(same(MAP_ZOOM_STEP_PIVOT, &MAP_ZOOM_STEP_PIVOT_PROLOGUE), Ordering::Release);
                        MAP_RAYCAST_OK.store(
                            same(MAP_SCREEN_NORM_TO_WORLD, &MAP_SCREEN_NORM_TO_WORLD_PROLOGUE),
                            Ordering::Release,
                        );
                        let helpers = same(MAP_SET_INTERIOR_MODE, &MAP_SET_INTERIOR_MODE_PROLOGUE)
                            && same(MAP_ON_DRAG_POST, &MAP_ON_DRAG_POST_PROLOGUE)
                            && same(MAP_SET_CURSOR_NORM, &MAP_SET_CURSOR_NORM_PROLOGUE)
                            && same(MAP_INIT_CURSOR, &MAP_INIT_CURSOR_PROLOGUE)
                            && same(MAP_SET_CURSOR_ACTIVE, &MAP_SET_CURSOR_ACTIVE_PROLOGUE)
                            && same(MAP_MARK_PANNED, &MAP_MARK_PANNED_PROLOGUE)
                            && same(MAP_MGR_RESET_IDLE, &MAP_MGR_RESET_IDLE_PROLOGUE);
                        MAP_HELPERS_OK.store(helpers, Ordering::Release);
                        if helpers
                            && let Err(e) = unsafe {
                                callhook::redirect_call(
                                    base + MAP_CENTER_CURSOR_SITE,
                                    base + MAP_SET_CURSOR_NORM,
                                    map_center_cursor_before,
                                )
                            }
                        {
                            tracing::warn!("menu mouse: the map's cursor re-centring is not hooked ({e})");
                        }
                        tracing::info!(
                            zoom = map_zoom_hooked(),
                            raycast = MAP_RAYCAST_OK.load(Ordering::Relaxed),
                            helpers,
                            "menu mouse: map cursor, drag and wheel zoom hooked"
                        );
                    }
                    Err(e) => tracing::warn!("menu mouse: no map drag (its call is not the code expected: {e})"),
                }
            }
            Err(e) => tracing::warn!("menu mouse: no map drag (no return stub: {e})"),
        }
    }
    if !hover {
        tracing::info!("menu mouse: the world map's only (controls.ini's map_mouse); the menus keep the keys and the stick");
        return;
    }
    let fwui = same(FWUI_GET_BOUNDS, &FWUI_GET_BOUNDS_PROLOGUE)
        && same(FWUI_IS_FOCUSABLE_1, &FWUI_IS_FOCUSABLE_1_PROLOGUE)
        && same(FWUI_IS_FOCUSABLE_2, &FWUI_IS_FOCUSABLE_2_PROLOGUE)
        && same(FWUI_DYN_LIST_WIDGET, &FWUI_DYN_LIST_WIDGET_PROLOGUE)
        && same(FWUI_LIST_ITEM_ID0, &FWUI_LIST_ITEM_ID0_PROLOGUE)
        && same(FWUI_CTRL_PROCESS_FOCUS, &FWUI_CTRL_PROCESS_FOCUS_PROLOGUE)
        && same(FWUI_CTRL_SET_TARGET, &FWUI_CTRL_SET_TARGET_PROLOGUE)
        && same(FWUI_MGR_PROCESS_FOCUS, &FWUI_MGR_PROCESS_FOCUS_PROLOGUE)
        && same(FWUI_MGR_SET_TARGET, &FWUI_MGR_SET_TARGET_PROLOGUE);
    if !fwui {
        tracing::warn!("menu mouse: no hover-to-select (the menus' code is not as expected)");
    } else {
        match unsafe { callhook::hook_entry(base + UI_SCREENS_LOOP, &UI_SCREENS_LOOP_PROLOGUE, ui_screens_before) } {
            Ok(()) => tracing::info!("menu mouse: hover-to-select on the title's menus hooked"),
            Err(e) => tracing::warn!("menu mouse: no hover-to-select ({e})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Off the map a menu is the mouse's only with `MenuMouse`'s share: controls.ini's map mouse
    /// leaves the menus to the keys and the stick.
    #[test]
    fn menus_are_the_mouses_only_with_hover() {
        assert_eq!(ui_mode_off_map(true, true), UiMode::Menu);
        assert_eq!(ui_mode_off_map(false, true), UiMode::None);
        assert_eq!(ui_mode_off_map(true, false), UiMode::None);
        assert_eq!(ui_mode_off_map(false, false), UiMode::None);
    }

    #[test]
    fn clip_once_is_on_unless_turned_off() {
        assert!(clip_once_of(None));
        assert!(clip_once_of(Some("1")));
        assert!(!clip_once_of(Some("0 ")));
        assert!(!clip_once_of(Some("off")));
    }

    #[test]
    fn counts_turn_the_look_linearly() {
        let s = DEFAULT_SENS;
        // Right turns clockwise (heading down), up raises the pitch; twice the counts, twice the turn.
        assert_eq!(look_delta(100, -50, s, (1.0, 1.0), false), (-100.0 * s, 50.0 * s));
        assert_eq!(look_delta(200, -100, s, (1.0, 1.0), false), (-200.0 * s, 100.0 * s));
        // One count turns as much at any speed: no dead zone, no curve.
        assert_eq!(look_delta(1, 0, s, (1.0, 1.0), false).0, -s);
        // Sensitivity scales, invert_y flips the pitch only.
        assert_eq!(look_delta(100, -50, 2.0 * s, (1.0, 1.0), false), (-200.0 * s, 100.0 * s));
        assert_eq!(look_delta(100, -50, s, (1.0, 1.0), true), (-100.0 * s, -50.0 * s));
        // The camera's zoom (a scope) slows it; a zoom out of range counts as 1.
        assert_eq!(look_delta(100, 100, s, (0.5, 0.25), false), (-50.0 * s, -25.0 * s));
        assert_eq!(look_delta(100, 100, s, (f32::NAN, 9.0), false), (-100.0 * s, -100.0 * s));
    }

    #[test]
    fn counts_go_to_the_look_only_while_it_runs() {
        assert!(!look_live(0, 50_000));
        assert!(look_live(1_000, 50_000));
        assert!(!look_live(1_000, 1_000 + STALE_US));
        // Without the hook (no title here) the counts stay the stick's.
        assert!(!feed(10, 10));
    }

    /// Hands out for `block` at `now` with the engine's clock `engine`; `take` the counts gathered
    /// since the last take; also how often the counts were taken.
    fn hand(latch: &mut Latch, block: usize, now: u64, engine: u32, take: (i32, i32), takes: &mut u32) -> (i32, i32) {
        latch.hand_out(block, now, engine, || {
            *takes += 1;
            take
        })
    }

    #[test]
    fn the_second_camera_gets_the_same_counts_in_one_engine_tick() {
        let (orbit, first) = (0x1000, 0x2000);
        let mut l = Latch::new();
        let mut takes = 0;
        assert_eq!(hand(&mut l, orbit, 100_000, 5_000, (30, -4), &mut takes), (30, -4));
        // 12 ms later in a slow frame, the engine's clock unchanged: the same tick, the same counts,
        // nothing taken again (the old 1.5 ms by the wall clock gave this camera nothing).
        assert_eq!(hand(&mut l, first, 112_000, 5_000, (99, 99), &mut takes), (30, -4));
        assert_eq!(takes, 1);
        // Where the engine's clock reads 0: 2.5 ms by the wall clock.
        let mut l = Latch::new();
        hand(&mut l, orbit, 100_000, 0, (7, 0), &mut takes);
        assert_eq!(hand(&mut l, first, 102_000, 0, (99, 0), &mut takes), (7, 0));
        let mut l = Latch::new();
        hand(&mut l, orbit, 100_000, 0, (7, 0), &mut takes);
        assert_eq!(hand(&mut l, first, 103_000, 0, (1, 0), &mut takes), (1, 0));
        // Never past 45 ms, the clock unchanged or not (a paused clock).
        let mut l = Latch::new();
        hand(&mut l, orbit, 100_000, 5_000, (7, 0), &mut takes);
        assert_eq!(hand(&mut l, first, 145_000, 5_000, (2, 0), &mut takes), (2, 0));
    }

    /// A steady hand on a 1000 Hz mouse, one count a millisecond for `ms` ms, read as each packet
    /// comes (`read_at(t)` the ms a packet sent at `t` reaches the counts), and the looks at the
    /// times `looks` (ms; a second camera 6 ms after each in the same engine tick): the counts each
    /// fresh look took, and what the second cameras got.
    fn steady_hand(ms: u64, looks: &[u64], read_at: impl Fn(u64) -> u64) -> (Vec<i32>, Vec<i32>) {
        let (orbit, first) = (0x1000, 0x2000);
        let mut l = Latch::new();
        let mut gathered = 0i32;
        let mut read = 0u64;
        let (mut fresh, mut second) = (Vec::new(), Vec::new());
        for (i, &at) in looks.iter().enumerate() {
            // The packets read by now: sent at `t` < `ms`, read at or before this look.
            let upto = (read..ms).take_while(|&t| read_at(t) <= at).count() as u64;
            gathered += upto as i32;
            read += upto;
            let engine = 5_000 + i as u32 * 33;
            fresh.push(l.hand_out(orbit, at * 1_000, engine, || (std::mem::take(&mut gathered), 0)).0);
            second.push(l.hand_out(first, (at + 6) * 1_000, engine, || (std::mem::take(&mut gathered), 0)).0);
        }
        (fresh, second)
    }

    #[test]
    fn small_moves_reach_the_look_whole_and_in_step() {
        // 30-36 fps, uneven frames; one count a millisecond (a slow aim in a scope).
        let looks: Vec<u64> = [0u64, 33, 61, 97, 128, 162, 190, 226, 259, 288, 322, 355]
            .iter()
            .map(|t| t + 40)
            .collect();
        let ms = *looks.last().unwrap() + 1;
        // Read as they come (the raw input thread): each look takes the counts of its own frame.
        let (fresh, second) = steady_hand(ms, &looks, |t| t);
        assert_eq!(fresh.iter().sum::<i32>() as u64, ms, "every count, once");
        assert_eq!(second, fresh, "the second camera of a tick turns by the same counts");
        for (i, w) in looks.windows(2).enumerate() {
            assert_eq!(fresh[i + 1] as u64, w[1] - w[0], "look {} gets its own frame's motion", i + 1);
        }
        // The turn they make: full resolution, linear in the counts and the zoom (a scope at 0.1):
        // one count in a scope turns a tenth of one on foot, and the looks add up to the whole.
        let s = DEFAULT_SENS;
        let scope = (0.1, 0.1);
        let turned: f32 = fresh.iter().map(|&c| look_delta(c, 0, s, scope, false).0).sum();
        assert!((turned - (-(ms as f32) * s * 0.1)).abs() < 1e-6, "{turned}");
        assert_eq!(look_delta(1, 0, s, scope, false).0, -s * 0.1);
        for (i, w) in looks.windows(2).enumerate() {
            let per_ms = look_delta(fresh[i + 1], 0, s, scope, false).0 / (w[1] - w[0]) as f32;
            assert!((per_ms - (-s * 0.1)).abs() < 1e-9, "a steady turn per ms in every frame");
        }
    }

    #[test]
    fn packets_that_wait_for_a_message_loop_out_of_step_reach_the_look_in_pieces() {
        // The cause, modelled: the game window's packets are read when the title's message loop
        // runs, here every 33 ms at another moment than the look (a frame that slipped puts two
        // loops in one look, the next none). The total arrives, but frames get 0 or 2x.
        let looks: Vec<u64> = [0u64, 33, 61, 97, 128, 162, 190, 226, 259, 288, 322, 355]
            .iter()
            .map(|t| t + 40)
            .collect();
        let ms = *looks.last().unwrap() + 1;
        // The loop at 35 ms and every 33 ms after: a packet is read at the first loop after it.
        let pump = |t: u64| if t < 35 { 35 } else { 35 + 33 * ((t - 35) / 33 + 1) };
        let (fresh, _) = steady_hand(ms, &looks, pump);
        let steady: Vec<i32> = looks.windows(2).map(|w| (w[1] - w[0]) as i32).collect();
        let off: i32 = fresh[1..].iter().zip(&steady).map(|(a, b)| (a - b).abs()).sum();
        assert!(fresh[1..].contains(&0), "a look with none: {fresh:?}");
        assert!(fresh[1..].contains(&66), "and one with two frames' worth: {fresh:?}");
        assert!(off * 4 > steady.iter().sum::<i32>(), "much of the motion in another frame: {fresh:?}");
    }

    #[test]
    fn no_count_is_handed_out_twice_across_ticks() {
        let (orbit, first) = (0x1000, 0x2000);
        let mut l = Latch::new();
        let mut takes = 0;
        // The gathered counts: 30 in the first tick, 5 in the second, 0 in the third.
        let mut turned = [0, 0];
        for (tick, (gathered, engine)) in [(30, 5_000), (5, 5_033), (0, 5_066)].into_iter().enumerate() {
            let at = 100_000 + tick as u64 * 33_000;
            turned[0] += hand(&mut l, orbit, at, engine, (gathered, 0), &mut takes).0;
            turned[1] += hand(&mut l, first, at + 8_000, engine, (999, 0), &mut takes).0;
        }
        // Each camera turned by every count once: 35, not more.
        assert_eq!(turned, [35, 35]);
        assert_eq!(takes, 3, "taken once a tick");
        // The same camera twice in one tick (no blend): the second run takes only what came since.
        let mut l = Latch::new();
        assert_eq!(hand(&mut l, orbit, 100_000, 5_000, (30, 0), &mut takes), (30, 0));
        assert_eq!(hand(&mut l, orbit, 101_000, 5_000, (2, 0), &mut takes), (2, 0));
        // A new tick of the clock: a fresh take for the other camera too.
        assert_eq!(hand(&mut l, first, 110_000, 5_010, (3, 0), &mut takes), (3, 0));
        assert!(!same_tick(first, 0, 5_000, 5_000, 1), "nothing handed out yet");
    }

    #[test]
    fn counts_are_kept_350_ms_for_the_look_but_the_stick_decides_at_100() {
        // A 200 ms hitch keeps a swipe's counts (it dropped them at 100 ms)...
        assert!(take_live(1_000, 1_000 + 200_000));
        assert!(take_live(1_000, 1_000 + TAKE_STALE_US - 1));
        assert!(!take_live(1_000, 1_000 + TAKE_STALE_US));
        assert!(!take_live(0, 50_000), "the look never ran");
        // ...while whether counts go to the look or the stick still decides at 100 ms.
        assert!(!look_live(1_000, 1_000 + 200_000));
    }

    #[test]
    fn the_menus_and_wheel_are_taken_as_the_poll_read_them_while_fresh() {
        // Bit 0 the menus, bit 1 the wheel; read at 1 000 µs.
        assert_eq!(ui_state_of(0b10, 0, 1_000, 1_000), Some(false));
        assert_eq!(ui_state_of(0b10, 1, 1_000, 1_000 + UI_STATE_MAX_US), Some(true));
        assert_eq!(ui_state_of(0b01, 0, 1_000, 9_000), Some(true));
        // Not read yet, or the poll held up past 50 ms: read again where asked.
        assert_eq!(ui_state_of(0b11, 0, 0, 1_000), None);
        assert_eq!(ui_state_of(0b11, 1, 1_000, 1_001 + UI_STATE_MAX_US), None);
        // No title here: without the look hook the poll reads nothing, and a live read shows nothing.
        refresh_ui_state();
        assert_eq!(ui_state(0), None);
        assert!(!menu_now() && !wheel_now());
    }
}

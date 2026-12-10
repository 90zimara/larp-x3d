//! The vehicle camera's auto-centre against the 1:1 mouse (`crate::mouselook`), retail
//! b99f876b only (installed with the look hook, which checks the build; RVAs from the
//! preferred base `0x140000000`).
//!
//! The follow camera pulls the view back behind the vehicle, which fights a mouse that turns
//! the camera directly. Its call to the auto-centre update (`0x1407c5ee1`) is hooked; while the
//! player is in a vehicle (`vehicle_auto_center` in `controls.ini`, or
//! `LARP_VEHICLE_AUTO_CENTER`):
//! - `auto` (the default): the camera stays where the mouse left it until the mouse has been
//!   still 1.5 s, then the title centres it (GTA V on PC)
//! - `off`: the camera stays where the mouse left it
//! - `on`: the title's own auto-centre, as with a pad
//!
//! Ported (reduced: no keyboard driving, handbrake, cinematic camera or F8) from
//! gamingwithhomie/larp `vehicle.rs` (cb4b72167 by r32601366, the `auto` mode 449414335 by
//! greedtv92), from Darner's `mousehook.rs` (TrustNo1, GPL-3.0): the in-vehicle read of the
//! title's entity state and the auto-centre hold.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};

use larp_loader::callhook::{self, Regs};

const LOCAL_PLAYER: usize = 0x0ab5_6e38;
/// The follow camera's call to its auto-centre update (`0x1407c5ee1: call 0x140b69900`).
const AUTO_CENTER_CALL_SITE: usize = 0x007c_5ee1;
const AUTO_CENTER_UPDATE: usize = 0x00b6_9900;
/// `auto`: the camera is held this long after the mouse last moved.
const AUTO_CENTER_IDLE_US: u64 = 1_500_000;

const ENTITY_TYPE_VEHICLE: u8 = 2;
const ENTITY_TYPE_PED: u8 = 3;
const INVALID_HANDLE_IDX: u32 = 0x0001_ffff;
/// The peds' component table: stride (u32), map (*u16), pools.
const PED_COMP_STRIDE: usize = 0x0abb_eecc;
const PED_COMP_MAP: usize = 0x0abb_eed8;
const PED_COMP_POOLS: usize = 0x0abb_eee8;
const PED_COMP_VEH_ALT: usize = 0x46;
const PED_COMP_VEHICLE: usize = 0x47;
const PED_IN_VEHICLE_BIT: u32 = 0x20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoCenter {
    On = 0,
    Auto = 1,
    Off = 2,
}

impl AutoCenter {
    /// `on` / `1`, `off` / `0`, anything else `auto`.
    fn parse(value: Option<&str>) -> Self {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("on" | "1" | "true") => Self::On,
            Some("off" | "0" | "false") => Self::Off,
            _ => Self::Auto,
        }
    }

    /// Whether the title's auto-centre is held back now, the mouse last moved at `last_move`
    /// (µs; 0 never).
    fn holds(self, last_move: u64, now: u64) -> bool {
        match self {
            Self::On => false,
            Self::Off => true,
            Self::Auto => last_move != 0 && now.saturating_sub(last_move) < AUTO_CENTER_IDLE_US,
        }
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
/// The image, for [`seat_kind`] (the keymap's contexts), whether or not the
/// auto-centre is hooked.
static PLAY_BASE: AtomicUsize = AtomicUsize::new(0);
static AFTER: AtomicUsize = AtomicUsize::new(0);
static MODE: AtomicU8 = AtomicU8::new(AutoCenter::On as u8);
static HOOKED: AtomicBool = AtomicBool::new(false);
static LAST_MOVE_US: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Auto-centre updates under way on this thread, held: `(real_ret, auto_center, heading, pitch)`.
    static CALLS: RefCell<Vec<(u64, u64, f32, f32)>> = const { RefCell::new(Vec::new()) };
}

fn now_us() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64 + 1
}

fn mode() -> AutoCenter {
    match MODE.load(Ordering::Relaxed) {
        1 => AutoCenter::Auto,
        2 => AutoCenter::Off,
        _ => AutoCenter::On,
    }
}

/// The mouse turned the look (`crate::mouselook`), for `auto`.
pub fn note_mouse_motion() {
    if HOOKED.load(Ordering::Relaxed) {
        LAST_MOVE_US.store(now_us(), Ordering::Relaxed);
    }
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

fn ptr_ok_u16(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 1) == 0
}

/// Hooks the auto-centre call unless `vehicle_auto_center = on`.
///
/// # Safety
/// `base` is the mapped title image of `crate::mouselook::BUILD`, and no title thread runs.
pub unsafe fn install(base: usize) {
    PLAY_BASE.store(base, Ordering::Release);
    let mode = AutoCenter::parse(crate::modules::gameinput::setting("vehicle_auto_center", "LARP_VEHICLE_AUTO_CENTER").as_deref());
    if mode == AutoCenter::On {
        tracing::info!("vehicle camera: the title's auto-centre (vehicle_auto_center = on)");
        return;
    }
    let stub = match callhook::after_stub(returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!("vehicle camera: the title's auto-centre stays, its return stub was not made: {e}");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    BASE.store(base, Ordering::Release);
    MODE.store(mode as u8, Ordering::Relaxed);
    // SAFETY: the caller's promise; `redirect_call` checks the 5 bytes are that call.
    match unsafe { callhook::redirect_call(base + AUTO_CENTER_CALL_SITE, base + AUTO_CENTER_UPDATE, entered) } {
        Ok(()) => {
            HOOKED.store(true, Ordering::Release);
            tracing::info!(?mode, "vehicle camera: auto-centre held while the mouse turns it");
        }
        Err(e) => {
            BASE.store(0, Ordering::Release);
            tracing::warn!("vehicle camera: the title's auto-centre stays, its call is not the code expected: {e}");
        }
    }
}

/// Before the auto-centre update (`rcx` the auto-centre, `dl` a flag): when it is to be held,
/// the heading and pitch it follows now are kept and its return taken.
unsafe extern "C" fn entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers and return slot.
    let regs = unsafe { &mut *regs };
    let Ok(Some((h, p))) = std::panic::catch_unwind(|| held_state(regs.rcx, regs.rdx)) else {
        return;
    };
    CALLS.with(|c| c.borrow_mut().push((regs.ret, regs.rcx, h, p)));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

unsafe extern "C" fn returned(_rax: u64, slot: *mut u64) {
    let Some((ret, ac, h, p)) = CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: the stub's return-address slot.
    unsafe { *slot = ret };
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: `ac` was checked in `held_state` for this call.
        unsafe { hold(ac, h, p) };
    });
}

/// The heading and pitch the auto-centre at `ac` follows, when its update is to be held
/// (flag 0, the player in a vehicle, the mode says so).
fn held_state(ac: u64, flag: u64) -> Option<(f32, f32)> {
    if !mode().holds(LAST_MOVE_US.load(Ordering::Relaxed), now_us()) || flag & 0xff != 0 || !ptr_ok(ac) || !in_vehicle()
    {
        return None;
    }
    // SAFETY: `ac + 0xd8` / `ac + 0xe0` point at the current heading and pitch (the
    // auto-centre's layout in this build), each checked.
    let (h, p) = unsafe {
        let h_ptr = ((ac + 0xd8) as *const u64).read_unaligned();
        let p_ptr = ((ac + 0xe0) as *const u64).read_unaligned();
        if !ptr_ok(h_ptr) || !ptr_ok(p_ptr) {
            return None;
        }
        ((h_ptr as *const f32).read_unaligned(), (p_ptr as *const f32).read_unaligned())
    };
    (h.is_finite() && p.is_finite()).then_some((h, p))
}

/// A damped spring (0x1c bytes) at rest at `val`.
///
/// # Safety
/// `spring` is one.
unsafe fn reset_spring(spring: *mut u8, val: f32) {
    // SAFETY: the caller's.
    unsafe {
        spring.cast::<f32>().write_unaligned(val);
        spring.add(0x04).cast::<f32>().write_unaligned(0.0);
        spring.add(0x10).cast::<f32>().write_unaligned(val);
        spring.add(0x18).cast::<f32>().write_unaligned(1.0);
    }
}

/// The auto-centre's outputs held at `(h, p)`, its springs at rest.
///
/// # Safety
/// `ac` is the live auto-centre whose update just returned.
unsafe fn hold(ac: u64, h: f32, p: f32) {
    let out = [h, p, 0.0f32, 0.0f32];
    // SAFETY: the caller's; the output pointer is checked before use.
    unsafe {
        let out_ptr = ((ac + 0xe8) as *const u64).read_unaligned();
        if ptr_ok(out_ptr) {
            (out_ptr as *mut [f32; 4]).write_unaligned(out);
        }
        let a = ac as *mut u8;
        a.add(0xf0).cast::<[f32; 4]>().write_unaligned(out);
        reset_spring(a.add(0x48), 0.0);
        reset_spring(a.add(0x64), 0.0);
        reset_spring(a.add(0x80), h);
        reset_spring(a.add(0x9c), p);
        a.add(0x178).cast::<f32>().write_unaligned(0.0);
    }
}

/// The local player sits in a vehicle (in play: no menu, pause or map).
fn in_vehicle() -> bool {
    let base = BASE.load(Ordering::Acquire);
    base != 0 && crate::mouselook::menu_or_paused().is_none() && vehicle_of_player(base).is_some()
}

/// What the local player sits in, for the keymap's contexts (`gameinput::binds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seat {
    /// A car, a motorbike, a boat or any other vehicle.
    Vehicle,
    /// A plane, a helicopter or a blimp.
    Aircraft,
    Bicycle,
}

/// What the local player sits in: `None` on foot, out of play or before the look hook is placed.
pub fn seat_kind() -> Option<Seat> {
    let base = PLAY_BASE.load(Ordering::Acquire);
    if base == 0 || crate::mouselook::menu_or_paused().is_some() {
        return None;
    }
    vehicle_of_player(base).map(|veh| seat_of(vehicle_type(veh)))
}

/// The vehicle the local player is in, if any.
fn vehicle_of_player(base: usize) -> Option<u64> {
    let (main, alt) = vehicles_of_player(base);
    main.or(alt)
}

/// The local player's two vehicle states, menus or not (`crate::firstperson` watches both, as
/// which one changes first when getting in or out is not known; Skodar's): whether the vehicle
/// component and the other component each say the player is in a vehicle. Both false before
/// the look hook is placed.
pub(crate) fn seat() -> (bool, bool) {
    match PLAY_BASE.load(Ordering::Acquire) {
        0 => (false, false),
        base => {
            let (main, alt) = vehicles_of_player(base);
            (main.is_some(), alt.is_some())
        }
    }
}

/// The vehicle of the local player by the vehicle component, and by the other component.
fn vehicles_of_player(base: usize) -> (Option<u64>, Option<u64>) {
    // SAFETY: the image's local player, then its entity state, each pointer checked.
    unsafe {
        let player = ((base + LOCAL_PLAYER) as *const u64).read_unaligned();
        if !ptr_ok(player) || ((player + 0x30) as *const u8).read() != ENTITY_TYPE_PED {
            return (None, None);
        }
        let handle = ((player + 0x9c) as *const u32).read_unaligned();
        let is_vehicle = |veh: u64| ptr_ok(veh) && ((veh + 0x30) as *const u8).read() == ENTITY_TYPE_VEHICLE;
        let main = ped_comp(base, handle, PED_COMP_VEHICLE).and_then(|comp| {
            let veh = ((comp + 0x898) as *const u64).read_unaligned();
            (((comp + 0x10) as *const u32).read_unaligned() & PED_IN_VEHICLE_BIT != 0 && is_vehicle(veh)).then_some(veh)
        });
        let alt = ped_comp(base, handle, PED_COMP_VEH_ALT).and_then(|comp| {
            let veh = ((comp + 0xda0) as *const u64).read_unaligned();
            (((comp + 0xdb2) as *const u8).read() & 1 != 0 && is_vehicle(veh)).then_some(veh)
        });
        (main, alt)
    }
}

/// A vehicle's model info (`[veh + 0x20]`): `(u8 [+0x99] & 7) == 5` is a
/// vehicle's; `u32 [+0x1dc]` its type, 1 plane, 5 helicopter, 6 blimp
/// (larp-frontier's `vehicle.rs` `is_aircraft`, GPL-3.0-or-later, from
/// gamingwithhomie/larp and Darner), 8 a bicycle (the type list of Darner's
/// mousehook by Elijah Rosen, 2f0b541b5 in SandBar-developer/VIctory-SandBar,
/// GPL-3.0: 0 car, 1 plane, 2 quad, 5 heli, 6 blimp, 7 bike, 8 bicycle, 9-11 boat,
/// 12-13 train).
const VEH_TYPE_AIRCRAFT_MASK: u32 = 0x62;
const VEH_TYPE_BICYCLE: u32 = 8;

/// The vehicle `veh`'s type, where its model info reads.
fn vehicle_type(veh: u64) -> Option<u32> {
    // SAFETY: the vehicle's model info, pointer-checked.
    unsafe {
        let info = ((veh + 0x20) as *const u64).read_unaligned();
        if !ptr_ok(info) || ((info + 0x99) as *const u8).read() & 7 != 5 {
            return None;
        }
        Some(((info + 0x1dc) as *const u32).read_unaligned())
    }
}

/// The seat for a vehicle of type `kind` (unread: a vehicle).
fn seat_of(kind: Option<u32>) -> Seat {
    match kind {
        Some(k) if k <= 6 && (VEH_TYPE_AIRCRAFT_MASK >> k) & 1 != 0 => Seat::Aircraft,
        Some(VEH_TYPE_BICYCLE) => Seat::Bicycle,
        _ => Seat::Vehicle,
    }
}

/// # Safety
/// `base` is the title's image.
unsafe fn ped_comp(base: usize, ped_handle: u32, comp_id: usize) -> Option<u64> {
    if ped_handle & 0x003e_0000 != 0x0006_0000 {
        return None;
    }
    let ent_idx = (ped_handle & INVALID_HANDLE_IDX) as usize;
    // SAFETY: `.data` globals of the image, then pointer-shaped tables, checked.
    unsafe {
        let stride = ((base + PED_COMP_STRIDE) as *const u32).read_unaligned() as usize;
        let map = ((base + PED_COMP_MAP) as *const u64).read_unaligned();
        let pools = ((base + PED_COMP_POOLS) as *const u64).read_unaligned();
        if ent_idx == INVALID_HANDLE_IDX as usize
            || !(1..=512).contains(&stride)
            || comp_id >= stride
            || !ptr_ok_u16(map)
            || !ptr_ok(pools)
        {
            return None;
        }
        let slot = (map as *const u16).add(ent_idx * stride + comp_id).read_unaligned();
        if slot == 0xffff {
            return None;
        }
        let pool_base = ((pools + (comp_id * 16) as u64) as *const u64).read_unaligned();
        let elem_size = ((pools + (comp_id * 16 + 8) as u64) as *const u64).read_unaligned();
        if !ptr_ok(pool_base) || !(1..=0x4_0000).contains(&elem_size) {
            return None;
        }
        let comp = pool_base.checked_add(u64::from(slot).checked_mul(elem_size)?)?;
        ptr_ok(comp).then_some(comp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seats_by_vehicle_type() {
        for k in [1, 5, 6] {
            assert_eq!(seat_of(Some(k)), Seat::Aircraft);
        }
        assert_eq!(seat_of(Some(8)), Seat::Bicycle);
        for k in [0, 2, 3, 4, 7, 9, 12, 40] {
            assert_eq!(seat_of(Some(k)), Seat::Vehicle);
        }
        assert_eq!(seat_of(None), Seat::Vehicle);
    }

    #[test]
    fn auto_holds_for_1_5_s_after_the_mouse_moves() {
        assert_eq!(AutoCenter::parse(None), AutoCenter::Auto);
        assert_eq!(AutoCenter::parse(Some(" ON ")), AutoCenter::On);
        assert_eq!(AutoCenter::parse(Some("1")), AutoCenter::On);
        assert_eq!(AutoCenter::parse(Some("0")), AutoCenter::Off);
        assert!(!AutoCenter::On.holds(100, 200));
        assert!(AutoCenter::Off.holds(0, 10_000_000));
        // No mouse motion yet: the title centres.
        assert!(!AutoCenter::Auto.holds(0, 500_000));
        assert!(AutoCenter::Auto.holds(1_000_000, 2_499_999));
        assert!(!AutoCenter::Auto.holds(1_000_000, 2_500_000));
    }
}

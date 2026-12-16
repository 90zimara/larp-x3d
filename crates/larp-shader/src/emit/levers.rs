//! Translation levers from DropItLikeItsHot (GPL-3.0-or-later; CREDITS.md), each off
//! unless its `LARP_*` switch is `1`. Every switch is in [`crate::SWITCHES`], so the
//! shader cache keys on it.
//!
//! This fork (`opt/7800x3d`, for one machine) turns three of them on by default, each off
//! with `=0`: `LARP_MINMAX_NONZERO`, `LARP_BFE_NATIVE` and `LARP_LEGACY_NEUTRAL` (with a
//! normal constant only, [`zero_test`]), and two of its own, `LARP_SHIFT_FOLD`
//! ([`shift_fold_on`]) and `LARP_TABLE_UNCLAMPED` ([`table_unclamped_on`]); [`fork_line`]
//! says what is on.
//!
//! - `LARP_MINMAX_NONZERO`: `max`/`min` of floats without the two-zeros test where one
//!   operand is a constant that is no zero. Exact.
//! - `LARP_BFE_NATIVE`: `v_bfe_*`/`s_bfe_*` as DXIL `Ibfe`/`Ubfe`. Exact.
//! - `LARP_COLOUR_GUARD`: a pixel program's float colour export with NaN made 0 and a
//!   magnitude past 64512 (the largest 10-bit float) held to it. Changes the picture
//!   where a program exports a NaN or an overflow, and is wrong for a 32-bit float target
//!   (the translation does not know the format) that holds values past 64512 or NaN marks.
//! - `LARP_BARRIER_UAV`: a group barrier fences UAVs only where a device memory access (a
//!   write, or a read another thread may overwrite after the barrier) reaches it.
//!
//! This fork's own, on by default (`=0` turns it off):
//!
//! - `LARP_SPLIT_LDS_FAST`: a console wave64 compute program run as two host waves of 32
//!   (NVIDIA) gets a group barrier before an LDS access only where an access since the two
//!   last met can conflict with it (`lanes::lds_left_fast`): not before a write nothing came
//!   before, nor between accesses whose threads keep to bytes of their own or atomics that
//!   commute. Exact.
//!
//! From Darner (cafe's commits; GPL-3.0; CREDITS.md):
//!
//! - `LARP_LEGACY_NEUTRAL`: a legacy multiply (`v_mul_legacy_f32` and kin) by a finite
//!   constant other than 0 is a plain product; elsewhere one `min(|a|, |b|) == 0` test
//!   (Darner 6f070e3, `rdna::NEUTRAL`). A zero may be -0 where the console gives +0.
//! - `LARP_LEGACY_MUL=fast`: every legacy multiply as a plain product whose NaN result is 0
//!   (Darner #304, `rdna::NEUTRAL`, via larp-frontier v2026.12.08-exp1): one compare. The same
//!   as the rule where it matters (0 times an infinity or a NaN); differs for a NaN times a
//!   number that is not 0 (NaN on the console, 0 here) and the sign of a zero product.
//!   Taken before the two below.
//! - `LARP_LEGACY_FINITE`: constant buffer, texture and buffer reads, and float sums,
//!   products and selects of them, are taken as finite there: two such factors give a
//!   plain product, one such factor is tested alone (Darner de329bf,
//!   `DARNER_LEGACY_FINITE`; Darner turned it off by default after dark speckles on roads
//!   at sunset on an RTX 5090). Changes the picture where such a value is not finite.
//! - `LARP_MOVREL_WATERFALL`: waterfall loops over an M0 register index
//!   (`v_movrels`/`v_movreld`) proven like a descriptor's and run once for every lane
//!   (Darner de329bf, `DARNER_MOVREL_WATERFALL`). In `resource.rs`.
//! - `LARP_TILE_BALANCE_CAP` (off unless `1`, or a number of rounds): `CS_ShadowTileBalanceRTCost`'s loops stop
//!   after 1,024 rounds instead of the compute stage's 4,096 (Darner de329bf,
//!   `DARNER_SHADER_LOOP_LIMIT_OF`'s default). Off by default: on here (LA2, 2026-12-05) the
//!   sun shadow showed 16 x 16 tile staircases that grew over the run.

//!
//! From larpcity/larp's open pull requests (GPL-3.0-or-later; CREDITS.md), translation fixes
//! that change the picture only where the old translation was wrong, each off unless `1`:
//!
//! - `LARP_W32_DST_READS` (#2096 by egemego): on wave32 hosts, an instruction that also reads
//!   its destination (`v_fmac`/`v_mac`, `v_swap`, `v_dot*`), or a multi-dword scalar operand,
//!   VCCZ/EXECZ/SCC/LDS_DIRECT or an interpolation attribute, makes no wave-uniform value
//!   unless what it reads is; `v_div_fmas` none at all. DPP row and bank write masks test the
//!   console lane (0..63), so the upper half of a split wave64 reads row-mask bits 2..3.
//! - `LARP_ISA_EXACT` (#2095 by egemego): `abs`/`neg` on `v_mov_b32` and `v_cndmask_b32` are
//!   sign-bit moves on the bits (a host `fabs`/`fneg` may flush a denormal or quiet a
//!   signalling NaN), and `v_cvt_rpi_i32_f32` floors the exact `x + 0.5` (an f32 add first
//!   rounds 0.49999997 up to 1.0 and moves odd integers in [2^23, 2^24) by one).
//!
//! From vodka (skuza-oss, a3afc7a; GPL-3.0-or-later; CREDITS.md) via dilih-stable 1.4.1, on
//! unless `0`:
//!
//! - `LARP_FAST_FP`: vodka's `FAST_FP` and `FAST_MUL_LEGACY` lowering. LLVM `fast` on f32
//!   adds, subtractions, products and quotients outside the strict cone (`bitcode::fastfp`:
//!   what position, depth, render-target and viewport index, clip and cull outputs, NaN/infinity
//!   tests and quotients read, and arithmetic on a possible infinity); a 16-bit narrowing as one
//!   `legacyF32ToF16` (the host rounds as it likes: NVIDIA toward zero); `max`/`min` without
//!   the two-zeros test; `med3` as a clamp by two finite constants (`saturate` for 0 and 1) or
//!   a median without the NaN test; sine and cosine of turns without the zero and exact
//!   half/quarter-turn tests; a legacy multiply as a plain product where the program has no
//!   class test and neither operand comes from a quotient, `log2`, `exp2`, `rsqrt` or an
//!   infinite constant (vodka's water foam fix), else as our other switches give it. Takes the
//!   place of `LARP_MINMAX_NONZERO`, `LARP_F16_NATIVE`, `LARP_LEGACY_NEUTRAL` and
//!   `LARP_LEGACY_MUL` at those sites. Changes the picture where a NaN, an infinity, a zero's
//!   sign or a last bit matters. vodka's clean-up folds under fast math and its `FMad`
//!   contraction are not ported (nor 1.4's `LARP_FMA_SPLIT`, which this fork does not have).
//!
//! From larpcity/larp PR #272 (uwutaube; GPL-3.0-or-later; CREDITS.md), off unless `1`:
//!
//! - `LARP_DXIL_EXACT`: integer `max`/`min`/`min3`/`max3`/`med3` (32- and 16-bit) as DXIL
//!   `IMax`/`IMin`/`UMax`/`UMin` instead of a compare and a select; `v_mul_u32_u24` and
//!   `v_mad_u32_u24` take their 24-bit operands by one mask instead of two shifts; packed
//!   16-bit float halves are not masked to 16 bits again (the narrowing gives no more);
//!   with `LARP_F16_NATIVE=1` too, an f16 result that is already a half (`max`, `min`,
//!   `min3`, `max3`, `med3` and the roundings of halves, clamped or not, no output
//!   modifier) is narrowed without rounding (GIMZZY's exact `f16_short`). The same switch
//!   adds `bitcode::opt::EXACT`. Exact: the same bits for every input.

use std::collections::HashSet;

use super::{Attr, Bin, Fields, Inst, Lower, Program, V, pred};
use crate::emit::bitcode::Module;

fn switch(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| v == "1")
}

macro_rules! once {
    ($name:literal) => {{
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| switch($name))
    }};
}

/// A switch this fork (`opt/7800x3d`, one machine) turns on by default: on unless `=0`.
macro_rules! once_on {
    ($name:literal) => {{
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| on_unless_zero($name))
    }};
}

/// Whether `name` is not `0`: the picture fixes on by default.
fn on_unless_zero(name: &str) -> bool {
    !std::env::var_os(name).is_some_and(|v| v == "0")
}

/// `LARP_ISA_EXACT` (on; `=0` turns it off): see the module comment (larpcity/larp #2095).
pub(super) fn isa_exact() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| on_unless_zero("LARP_ISA_EXACT"))
}

/// `LARP_W32_DST_READS` (on; `=0` turns it off): see the module comment (larpcity/larp #2096).
pub(super) fn w32_dst_reads() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| on_unless_zero("LARP_W32_DST_READS"))
}

/// `LARP_FAST_FP` (on unless `=0`): see the module comment (vodka's `FAST_FP` and `FAST_MUL_LEGACY`).
pub(super) fn fast_fp() -> bool {
    crate::emit::fast_fp()
}

/// Whether the maximum or minimum of `a` and `b` needs no two-zeros test
/// (`LARP_MINMAX_NONZERO=1`): one of them is a constant whose magnitude bits are not
/// all zero (a denormal or NaN counts), so the two are never both zeros.
pub(super) fn minmax_skips(m: &Module, a: V, b: V) -> bool {
    minmax_nonzero_on() && never_both_zero(m.float_k(a), m.float_k(b))
}

fn never_both_zero(a: Option<f32>, b: Option<f32>) -> bool {
    let nonzero = |k: Option<f32>| k.is_some_and(|k| k.to_bits() & 0x7FFF_FFFF != 0);
    nonzero(a) || nonzero(b)
}

/// What this fork's default-on levers are, for the start's line.
pub(crate) fn fork_line() -> String {
    let say = |on: bool| if on { "on" } else { "off (=0)" };
    format!(
        "LARP_MINMAX_NONZERO {}, LARP_BFE_NATIVE {}, LARP_LEGACY_NEUTRAL {}, LARP_SPLIT_LDS_FAST {}, LARP_SHIFT_FOLD {}, LARP_TABLE_UNCLAMPED {}, LARP_FAULT_COLD {}, LARP_CLASS_SHORT {}, LARP_SHIFT_PACKED {}, LARP_MESH_FOLD {}, LARP_AUTO_ALIKE {}",
        say(minmax_nonzero_on()),
        say(bfe_native_on()),
        say(legacy_neutral_on()),
        say(split_lds_fast_on()),
        say(shift_fold_on()),
        say(table_unclamped_on()),
        say(fault_cold_on()),
        say(class_short_on()),
        say(crate::emit::shift_packed_on()),
        say(mesh_fold_on()),
        say(auto_alike_on())
    )
}

/// `LARP_SHIFT_FOLD` (this fork's own; on by default, `=0` turns it off): a raw access at an
/// offset moved by its view's shift (`Lower::shifted`: `off + shift`, or `off` where the sum
/// passes 2^32) takes the offset already clamped, `umin(off, LAST - s) + s` with
/// `s = umin(shift, LAST)`, in place of the sum, its wrap test and the access's own clamp to
/// `LAST` (`Shader::op`): two operations an access where there were four. The same offset
/// for every `off` and every shift up to `LAST` (`shader::shift_fold`'s tests), which every
/// shift the host writes is (its views' 0 to 15 bytes, `SHIFT_STRUCTURE`, and offsets in the
/// heap view below `CONSTANTS_REACH`); for any other shift the offset still stays at or
/// below `LAST`. Not perf/shader-overhead's `LARP_SHIFT_CLAMP` (not ported: device removed at
/// load in its runs): no clamp is dropped that a value can pass.
pub(crate) fn shift_fold_on() -> bool {
    once_on!("LARP_SHIFT_FOLD")
}

/// `LARP_SHIFT_MAX` (off unless `1`; dariusnv 5256fe2, from advantyx/VIctyx 2d31d802,
/// GPL-3.0-or-later): the offset `off` through a view that begins `shift` bytes
/// early (`Shader::shifted_offset`: `off + shift`, or `off` where the sum passes 2^32) is
/// `UMax(off + shift, off)`, one operation where there were a compare and a select. The sum
/// wraps to below `off` exactly where it passes 2^32 (`shift` is below 2^32), so the greater
/// of the two, unsigned, is the same offset for every `off` and every `shift`: exact. Only
/// the offsets `LARP_SHIFT_FOLD` leaves (another use than a raw access's offset: a byte or
/// 16-bit access's dword, a structure's node byte plus its fields) keep the form in the
/// program; the rest were folded already. Within [`with_shift_max`] on this thread, the
/// value it was given.
pub(crate) fn shift_max_on() -> bool {
    if let Some(on) = SHIFT_MAX_HERE.get() {
        return on;
    }
    once!("LARP_SHIFT_MAX")
}

thread_local! {
    /// [`with_shift_max`]'s value on this thread while it runs.
    static SHIFT_MAX_HERE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `f` run with `LARP_SHIFT_MAX` as `on` on this thread, whatever the environment says: a
/// translation beside the run's own (tests; an A/B inside one run). The caller keys what it
/// caches of such a translation apart (`LARP_SHIFT_MAX` is in the cache's key, the value
/// given here is not).
pub fn with_shift_max<T>(on: bool, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SHIFT_MAX_HERE.set(self.0);
        }
    }
    let _restore = Restore(SHIFT_MAX_HERE.replace(Some(on)));
    f()
}

/// `LARP_T252_ONCE` (off unless `1`; this fork's own): a view table's word in the stage's
/// lists (`t<SLOT_TABLES>`) that a descriptor load at a fixed site reads is read and taken
/// apart once for the program, at the end of the load's block (which is above every use of
/// what it loads), in place of once in each block that uses it: the slot and the heap handle,
/// the shift and the constants' place of `Lower::handle`, `Lower::view_shift` and
/// `Lower::table_constants`. The same arithmetic on the same word, moved up: exact. A word read
/// there runs on paths that do not use it, as `opt::TABLES_UP`'s reads do (the lists' view
/// bounds its reads, the handle's index keeps its clamp). Not for a waterfall loop's load nor
/// for samplers. Within [`with_t252_once`] on this thread, the value it was given.
pub(crate) fn t252_once_on() -> bool {
    if let Some(on) = T252_ONCE_HERE.get() {
        return on;
    }
    once!("LARP_T252_ONCE")
}

thread_local! {
    /// [`with_t252_once`]'s value on this thread while it runs.
    static T252_ONCE_HERE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `f` run with `LARP_T252_ONCE` as `on` on this thread, whatever the environment says: a
/// translation beside the run's own (tests; an A/B inside one run). The caller keys what it
/// caches of such a translation apart (`LARP_T252_ONCE` is in the cache's key, the value
/// given here is not).
pub fn with_t252_once<T>(on: bool, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            T252_ONCE_HERE.set(self.0);
        }
    }
    let _restore = Restore(T252_ONCE_HERE.replace(Some(on)));
    f()
}

/// `LARP_TABLE_UNCLAMPED` (this fork's own; on by default, `=0` turns it off): the reads of
/// the host's own tables (a view table's list of slots, `SLOT_TABLES`; the views' shifts and
/// strides by slot, `SLOT_SHIFTS`, `SLOT_STRIDES`) at a byte their lowering keeps far below
/// `shader::RAW_LAST` for every input (`(addr >> 5) << 2`, `umin(slot, 2^21 - 1) << 2`) leave
/// out the access's clamp to `RAW_LAST` (`Shader::op`), which gives that byte itself: one
/// operation less a read, the same offset. Only those three bytes, by how they are made; not
/// a clamp dropped by a bound worked out from the code (perf/shader-overhead's `LARP_CLAMP_RANGE`,
/// not ported).
pub(crate) fn table_unclamped_on() -> bool {
    once_on!("LARP_TABLE_UNCLAMPED")
}

/// `LARP_FAULT_COLD` (on by default, `=0` turns it off; larpcity/larp #5518 by larp-local,
/// GPL-3.0-or-later, CREDITS.md): a title memory access (`Lower::memory`) computes the fault
/// ring's place of a page without a copy (`page % (MEMORY_FAULTS - 1)`, plus one, times
/// four) in the block only the lanes that store the fault enter, not on the path every
/// access takes. The same store; bit-identical results.
pub(crate) fn fault_cold_on() -> bool {
    once_on!("LARP_FAULT_COLD")
}

/// `LARP_CLASS_SHORT` (on by default, `=0` turns it off; SomeRandomGame 4f515f8 by
/// NoneNameDev, GPL-3.0-or-later, CREDITS.md): a class compare (`v_cmp_class_f32/f16`) whose
/// mask is a constant naming each class for both signs alike is one unsigned compare of
/// `bits & !sign` with infinity's bits ([`class_by_magnitude`]) in place of the whole class
/// decode (~22 operations). Exact: the classes are read from the same bits.
pub(crate) fn class_short_on() -> bool {
    once_on!("LARP_CLASS_SHORT")
}

/// [`class_by_magnitude`] where `LARP_CLASS_SHORT` is on.
pub(super) fn class_short(mask: u32) -> Option<u8> {
    if class_short_on() { class_by_magnitude(mask) } else { None }
}

/// For a constant class mask (bit k: class k, signalling NaN, quiet NaN, -inf, -normal,
/// -denormal, -0, +0, +denormal, +normal, +inf; bits past the tenth name none), the
/// unsigned compare of the magnitude's bits against infinity's that answers it, where the
/// mask names each class for both signs alike: NaN (3: above), infinity (0x204: equal),
/// finite (0x1F8: below), NaN or infinity (0x207: at or above).
pub(super) fn class_by_magnitude(mask: u32) -> Option<u8> {
    match mask & 0x3FF {
        0x003 => Some(pred::IUGT),
        0x204 => Some(pred::EQ),
        0x1F8 => Some(pred::IULT),
        0x207 => Some(pred::IUGE),
        _ => None,
    }
}

/// `LARP_MESH_FOLD` (on by default, `=0` turns it off; larpcity/larp #5449 by BeegSchmooze,
/// after #773 by Bud-Open, GPL-3.0-or-later, CREDITS.md): on waves of 32, a mesh shader of
/// 64, 96 or 128 lanes whose lanes never meet (no LDS, barriers, quad or wave exchanges but
/// `waveReadLaneFirst`, no memory writes, one return where it reads the first lane) runs
/// as one wave of 32 that takes the lanes 32 at a time, each pass the lanes one host wave
/// of the group had (`bitcode::Module::fold_mesh_wave32`); and `v_mbcnt` of the all-ones
/// mask in a mesh shader is the console lane itself. The same values for every lane.
pub(crate) fn mesh_fold_on() -> bool {
    once_on!("LARP_MESH_FOLD")
}

/// `LARP_AUTO_ALIKE` (on by default, `=0` turns it off; SomeRandomGame 4f515f8 by NoneNameDev,
/// from VIKit, GPL-3.0-or-later, CREDITS.md): the wave-alike analysis (`alike.rs`, otherwise
/// only for the programs `by_hash::ALIKE` names) for every console wave64 compute program of
/// one wave per group on a host of 32-lane waves with at least four `v_readfirstlane_b32`
/// (`lower::use_alike`). A first-lane read of a value the analysis proves alike in every lane
/// of the console wave is then the lane's own (no exchange between the host waves, no group
/// barrier for it). Exact where the analysis is (its rules: `alike.rs`).
pub(crate) fn auto_alike_on() -> bool {
    once_on!("LARP_AUTO_ALIKE")
}

/// `LARP_DXIL_EXACT=1`: see the module comment (one switch with `bitcode::opt::EXACT`).
pub(super) fn dxil_exact_on() -> bool {
    crate::emit::dxil_exact_on()
}

/// `LARP_MINMAX_NONZERO`: on by default in this fork (`=0` turns it off).
pub(super) fn minmax_nonzero_on() -> bool {
    once_on!("LARP_MINMAX_NONZERO")
}

/// `LARP_BFE_NATIVE`: on by default in this fork (`=0` turns it off).
pub(super) fn bfe_native_on() -> bool {
    once_on!("LARP_BFE_NATIVE")
}

/// `LARP_LEGACY_NEUTRAL`: on by default in this fork (`=0` turns it off).
pub(super) fn legacy_neutral_on() -> bool {
    once_on!("LARP_LEGACY_NEUTRAL")
}

/// `LARP_SPLIT_LDS_FAST`: on by default in this fork (`=0` turns it off). A console wave64
/// program run as two host waves of 32 gets a group barrier before an LDS access only where
/// an access since the two last met can conflict with it (`lanes::lds_left_fast`) instead of
/// before every write and every read behind a write (`lanes::lds_left_out`). Exact.
pub(super) fn split_lds_fast_on() -> bool {
    #[cfg(test)]
    if let Some(on) = super::TEST_SPLIT_LDS_FAST.get() {
        return on;
    }
    once_on!("LARP_SPLIT_LDS_FAST")
}

fn colour_guard_on() -> bool {
    once!("LARP_COLOUR_GUARD")
}

fn barrier_uav_on() -> bool {
    once!("LARP_BARRIER_UAV")
}

/// `CS_ShadowTileBalanceRTCost` (title build 1.0.2.1), by its hash (`by_hash::hash`): it
/// walks an index range whose loop ran toward the compute stage's 4,096 rounds; at 1,024
/// (four times what Darner's boat scene needed; 256 drew the same) an RTX 2080 Ti's
/// replayed frame took 0.88 ms less, picture unchanged (cafe, 2026-12-02).
const TILE_BALANCE: u64 = 0x7b2c_3c1d_b229_8f44;

/// The loop limit of the program `hash` of its own (`LARP_TILE_BALANCE_CAP`, [`cap_rounds`];
/// `1`: tiles were left without their ray-traced shadow work, as 16 x 16 staircases).
pub(super) fn own_loop_limit(hash: u64) -> Option<u32> {
    static LIMIT: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    let limit = *LIMIT.get_or_init(|| cap_rounds(std::env::var("LARP_TILE_BALANCE_CAP").ok().as_deref()));
    limit.filter(|_| hash == TILE_BALANCE)
}

/// `LARP_TILE_BALANCE_CAP`'s rounds: unset or `0` none (the compute stage's 4,096); `1`
/// cafe's 1,024; another number that many (above 4,096 to test whether the stage's own
/// limit cuts the walk short: its range grows over a run).
fn cap_rounds(value: Option<&str>) -> Option<u32> {
    match value?.trim().parse::<u32>().ok()? {
        0 => None,
        1 => Some(1024),
        n => Some(n),
    }
}

/// The zero test a legacy product keeps ([`Lower::legacy_mul_lever`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZeroTest {
    /// None: the plain product.
    Plain,
    /// The first factor alone (the second is finite), or the second alone.
    A,
    B,
    /// `min(|a|, |b|) == 0`.
    Min,
    /// The lowering's own two tests.
    Both,
}

/// What [`ZeroTest`] a legacy product of `a` and `b` takes: `neutral`, `finite`: the
/// switches; `fa`, `fb`: the factors are taken as finite; `ka`, `kb`: their constants.
/// The product differs from the plain one only where one factor is 0 and the other an
/// infinity or NaN (and in the sign of a zero), so two finite factors or a finite constant
/// other than 0 need no test, and one finite factor is the one to test.
///
/// A constant counts as no zero only when it is a normal number (this fork): a denormal
/// constant read as 0 by a card that flushes f32 denormals would make 0 x infinity a NaN in
/// the plain product where the console gives +0; with a normal one, the plain product
/// differs from the console's only in the sign of a zero.
fn zero_test(neutral: bool, finite: bool, (fa, ka): (bool, Option<f32>), (fb, kb): (bool, Option<f32>)) -> ZeroTest {
    let nonzero = |k: Option<f32>| k.is_some_and(f32::is_normal);
    let (fa, fb) = (finite && fa, finite && fb);
    if fa && fb || neutral && (nonzero(ka) || nonzero(kb)) {
        ZeroTest::Plain
    } else if fa {
        ZeroTest::A
    } else if fb {
        ZeroTest::B
    } else if neutral {
        ZeroTest::Min
    } else {
        ZeroTest::Both
    }
}

/// The largest magnitude a guarded colour export keeps: the largest 10-bit float (the
/// blue of R11G11B10), below the largest 11-bit float (65024) and half (65504), so one
/// bound serves every float target. The console keeps an overflow at the format's
/// largest; the host makes it an infinity, which the title's temporal passes and
/// exposure turn into NaNs that spread.
const HDR_MAX: f32 = 64512.0;

/// What the guard makes of a colour's bits: NaN 0, a magnitude past [`HDR_MAX`] held to it.
fn guarded_bits(bits: u32) -> u32 {
    let abs = bits & 0x7FFF_FFFF;
    if abs > 0x7F80_0000 {
        0
    } else if abs > HDR_MAX.to_bits() {
        bits & 0x8000_0000 | HDR_MAX.to_bits()
    } else {
        bits
    }
}

impl Lower<'_> {
    /// [`Lower::bfe`] with DXIL's bit field extract: `[iu]bfe` takes width and offset
    /// mod 32, gives 0 for width 0 and `src >> offset` (arithmetic for `Ibfe`) where the
    /// field runs to or past bit 31, which is the hardware's rule. Only widths from 32 on
    /// differ (here every bit from the offset): the select takes the shift there.
    pub(super) fn bfe_native(&mut self, a: V, off: V, width: V, signed: bool) -> V {
        let c = self.cur;
        let (k31, k32) = (self.s.m.i32(31), self.s.m.i32(32));
        let off = self.s.m.bin(c, Bin::And, off, k31);
        let i32t = self.s.t.i32;
        let op = if signed { 51 } else { 52 };
        let field = self.s.op(c, "tertiary.i32", Attr::ReadNone, i32t, op, &[width, off, a]);
        let shifted = self.s.m.bin(c, if signed { Bin::AShr } else { Bin::LShr }, a, off);
        let full = self.s.m.cmp(c, pred::IUGE, width, k32);
        self.s.m.select(c, full, shifted, field)
    }

    /// `LARP_COLOUR_GUARD=1`: a float colour export as [`guarded_bits`] makes it; done on
    /// the bits, so a host compiler that takes floats as never NaN cannot fold it away.
    pub(super) fn colour_guard(&mut self, f: V) -> V {
        if !colour_guard_on() {
            return f;
        }
        if let Some(k) = self.s.m.float_k(f) {
            return self.s.m.f32(guarded_bits(k.to_bits()));
        }
        let c = self.cur;
        let bits = self.as_int(f);
        let mag = self.s.m.i32(0x7FFF_FFFF);
        let abs = self.s.m.bin(c, Bin::And, bits, mag);
        let inf = self.s.m.i32(0x7F80_0000);
        let nan = self.s.m.cmp(c, pred::IUGT, abs, inf);
        // (Unsigned on the magnitude's bits: the order of non-negative floats; a NaN is
        // past it too, which the select after this one takes.)
        let bound = self.s.m.i32(HDR_MAX.to_bits());
        let over = self.s.m.cmp(c, pred::IUGT, abs, bound);
        let sign_bit = self.s.m.i32(0x8000_0000);
        let sign = self.s.m.bin(c, Bin::And, bits, sign_bit);
        let big = self.s.m.bin(c, Bin::Or, sign, bound);
        let zero = self.s.m.i32(0);
        let r = self.s.m.select(c, over, big, bits);
        let r = self.s.m.select(c, nan, zero, r);
        self.as_float(r)
    }

    /// `LARP_LEGACY_NEUTRAL=1` / `LARP_LEGACY_FINITE=1`: the legacy product (0 × anything
    /// = +0) of `a` and `b` with fewer tests ([`zero_test`]); `None`: the lowering's own
    /// form. A zero may come out as -0 where the console gives +0.
    pub(super) fn legacy_mul_lever(&mut self, a: V, b: V) -> Option<V> {
        if legacy_mul_fast() {
            let c = self.cur;
            let m = self.s.m.bin(c, Bin::Mul, a, b);
            let zero = self.s.m.f32(0);
            let nan = self.s.m.cmp(c, pred::UNO, m, m);
            return Some(self.s.m.select(c, nan, zero, m));
        }
        let (neutral, finite) = (legacy_neutral_on(), once!("LARP_LEGACY_FINITE"));
        if !neutral && !finite {
            return None;
        }
        let m = &self.s.m;
        let side = |x: V| (finite && m.assumed_finite(x, 8), m.float_k(x));
        let test = zero_test(neutral, finite, side(a), side(b));
        let c = self.cur;
        let tested = match test {
            ZeroTest::Both => return None,
            ZeroTest::Plain => return Some(self.s.m.bin(c, Bin::Mul, a, b)),
            ZeroTest::A => a,
            ZeroTest::B => b,
            ZeroTest::Min => {
                // (DXIL FMin of a NaN and a number is the number: a NaN beside a 0 tests as 0.)
                let f32t = self.s.t.f32;
                let aa = self.s.op(c, "unary.f32", Attr::ReadNone, f32t, 6, &[a]);
                let ab = self.s.op(c, "unary.f32", Attr::ReadNone, f32t, 6, &[b]);
                self.s.op(c, "binary.f32", Attr::ReadNone, f32t, 36, &[aa, ab])
            }
        };
        let m = self.s.m.bin(c, Bin::Mul, a, b);
        let zero = self.s.m.f32(0);
        let z = self.s.m.cmp(c, pred::OEQ, tested, zero);
        Some(self.s.m.select(c, z, zero, m))
    }
}

/// `LARP_LEGACY_MUL=fast` (read once; in `crate::SWITCHES`).
fn legacy_mul_fast() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_LEGACY_MUL").is_ok_and(|v| v.trim().eq_ignore_ascii_case("fast")))
}

/// `LARP_BARRIER_UAV=1`: the `s_barrier`s of a program that writes UAVs (`writes`) that
/// keep the UAV fence, as `(block, instruction)`; `None`: every one (the switch off, or no
/// UAV writes: the old rule decides). On the console `s_barrier` follows the waits that
/// make earlier memory accesses complete, so every barrier of a writing program got the
/// fence (a stall on device memory). One that no device memory access reaches without a
/// fenced barrier between (a groupshared reduction after the loads) orders nothing in device
/// memory. A read counts as much as a write: without the fence a load still in flight at the
/// barrier may return what another thread stores after it (a scan that reads `buf[i - s]`,
/// meets, then writes `buf[i]`); the waits a device memory barrier puts before the
/// console's `s_barrier` rule that out.
/// Barriers of `no_barrier` blocks are not emitted and clear nothing.
pub(super) fn uav_fences(p: &Program, writes: bool, no_barrier: &HashSet<usize>) -> Option<HashSet<(usize, usize)>> {
    (barrier_uav_on() && writes).then(|| needed(p, |b, _| !no_barrier.contains(&b)))
}

/// Whether `inst` reads, writes or atomically changes device memory (any buffer, image,
/// scalar or global/flat memory instruction; samples too: an image may be a UAV's memory).
fn touches_memory(inst: &Inst) -> bool {
    matches!(inst.fields, Fields::Image { .. } | Fields::Buffer { .. } | Fields::Smem { .. } | Fields::Flat { .. })
}

/// The emitted barriers that a device memory access reaches along some path without an
/// emitted barrier between.
fn needed(p: &Program, emitted: impl Fn(usize, usize) -> bool) -> HashSet<(usize, usize)> {
    let barrier = |b: usize, i: usize, inst: &Inst| {
        matches!(inst.fields, Fields::Sopp { .. }) && inst.name() == "s_barrier" && emitted(b, i)
    };
    // Whether a block ends with an access not fenced since.
    let walk = |b: usize, mut dirty: bool, mut at: Option<&mut HashSet<(usize, usize)>>| {
        for (i, inst) in p.blocks[b].insts.iter().enumerate() {
            if touches_memory(inst) {
                dirty = true;
            } else if barrier(b, i, inst) {
                if dirty && let Some(set) = at.as_deref_mut() {
                    set.insert((b, i));
                }
                dirty = false;
            }
        }
        dirty
    };
    let n = p.blocks.len();
    let mut dirty_in = vec![false; n];
    let mut changed = true;
    while changed {
        changed = false;
        for b in 0..n {
            if walk(b, dirty_in[b], None) {
                for s in p.blocks[b].exit.successors() {
                    if s < n && !dirty_in[s] {
                        dirty_in[s] = true;
                        changed = true;
                    }
                }
            }
        }
    }
    let mut out = HashSet::new();
    for b in 0..n {
        walk(b, dirty_in[b], Some(&mut out));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir;

    /// `LARP_CLASS_SHORT`: the magnitude compare answers the class mask as the decode does,
    /// for every f16 and for f32 at every class edge and a stride through all 2^32 bits.
    #[test]
    fn a_symmetric_class_mask_is_a_magnitude_compare() {
        // The class number of `bits` as `Lower::compare` decodes it (0..=9).
        fn class(bits: u32, f16: bool) -> u32 {
            let (exp_sh, sign_sh, emax, mant, quiet) =
                if f16 { (10, 15, 0x1F, 0x3FF, 0x200) } else { (23, 31, 0xFF, 0x7F_FFFF, 0x40_0000) };
            let (e, m, neg) = ((bits >> exp_sh) & emax, bits & mant, bits >> sign_sh & 1 != 0);
            if e == emax && m != 0 {
                return u32::from(bits & quiet != 0);
            }
            let t = if e == emax { 9 } else if e != 0 { 8 } else if m == 0 { 6 } else { 7 };
            if neg { 11 - t } else { t }
        }
        let answer = |p: u8, a: u32, inf: u32| match p {
            pred::IUGT => a > inf,
            pred::EQ => a == inf,
            pred::IULT => a < inf,
            pred::IUGE => a >= inf,
            _ => unreachable!(),
        };
        let masks = [0x003u32, 0x204, 0x1F8, 0x207, 0xFFFF_F003, 0x400 | 0x1F8];
        for mask in masks {
            let p = class_by_magnitude(mask).expect("a symmetric mask");
            for bits in 0..=0xFFFFu32 {
                let want = mask >> class(bits, true) & 1 != 0;
                assert_eq!(answer(p, bits & 0x7FFF, 0x7C00), want, "f16 {bits:#x} mask {mask:#x}");
            }
            let edges = [0u32, 1, 0x7F_FFFF, 0x80_0000, 0x7F7F_FFFF, 0x7F80_0000, 0x7F80_0001, 0x7FBF_FFFF, 0x7FC0_0000, 0x7FFF_FFFF];
            let strided = (0..=u32::MAX / 65_521).map(|i| i * 65_521);
            for bits in edges.into_iter().chain(edges.map(|e| e | 0x8000_0000)).chain(strided) {
                let want = mask >> class(bits, false) & 1 != 0;
                assert_eq!(answer(p, bits & 0x7FFF_FFFF, 0x7F80_0000), want, "f32 {bits:#x} mask {mask:#x}");
            }
        }
        // A mask that tells the signs apart, or names other sets, keeps the decode.
        for mask in [0x001u32, 0x002, 0x004, 0x200, 0x060, 0x3FF, 0x000, 0x0F8, 0x100] {
            assert_eq!(class_by_magnitude(mask), None, "{mask:#x}");
        }
    }

    #[test]
    fn only_a_constant_off_zero_spares_the_minmax_test() {
        assert!(never_both_zero(Some(1.0), None));
        assert!(never_both_zero(None, Some(-0.5)));
        assert!(never_both_zero(Some(f32::from_bits(1)), None), "a denormal is no zero");
        assert!(never_both_zero(Some(f32::NAN), None));
        assert!(!never_both_zero(Some(0.0), None));
        assert!(!never_both_zero(Some(-0.0), Some(0.0)));
        assert!(!never_both_zero(None, None));
    }

    /// Every [`ZeroTest`] gives the legacy product (up to the sign of a zero) wherever its
    /// assumptions hold: factors taken as finite are finite.
    #[test]
    fn the_legacy_product_keeps_its_zero() {
        let legacy = |a: f32, b: f32| if a == 0.0 || b == 0.0 { 0.0 } else { a * b };
        let made = |t: ZeroTest, a: f32, b: f32| match t {
            ZeroTest::Plain => a * b,
            ZeroTest::A => if a == 0.0 { 0.0 } else { a * b },
            ZeroTest::B => if b == 0.0 { 0.0 } else { a * b },
            ZeroTest::Min => if a.abs().min(b.abs()) == 0.0 { 0.0 } else { a * b },
            ZeroTest::Both => legacy(a, b),
        };
        let same = |x: f32, y: f32| x == y || x.is_nan() && y.is_nan();
        let values = [0.0, -0.0, 1.0, -2.5, 1e-40, 3e38, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
        for neutral in [false, true] {
            for finite in [false, true] {
                for (a, b) in values.iter().flat_map(|&a| values.iter().map(move |&b| (a, b))) {
                    for (fa, fb) in [(false, false), (true, false), (false, true), (true, true)] {
                        if fa && !a.is_finite() || fb && !b.is_finite() {
                            continue;
                        }
                        for (ka, kb) in [(None, None), (Some(a), None), (None, Some(b))] {
                            let t = zero_test(neutral, finite, (fa, ka), (fb, kb));
                            let r = made(t, a, b);
                            assert!(same(r, legacy(a, b)), "{t:?} {a} {b}: {r}");
                        }
                    }
                }
            }
        }
        assert_eq!(zero_test(false, false, (true, Some(2.0)), (true, None)), ZeroTest::Both, "both switches off");
        assert_eq!(zero_test(true, false, (true, None), (true, None)), ZeroTest::Min, "finite off");
        assert_eq!(zero_test(false, true, (false, Some(2.0)), (true, None)), ZeroTest::B, "neutral off");
        // (this fork) a denormal constant is no proof of a factor other than 0: tested
        let tiny = f32::from_bits(1);
        assert_eq!(zero_test(true, false, (false, Some(tiny)), (false, None)), ZeroTest::Min, "denormal constant");
        assert_eq!(zero_test(true, false, (false, Some(2.0)), (false, None)), ZeroTest::Plain, "normal constant");
    }

    /// The hardware's bit field extract, as [`Lower::bfe`] writes it.
    fn hardware(a: u32, off: u32, width: u32, signed: bool) -> u32 {
        let off = off & 31;
        let shifted = if signed { ((a as i32) >> off) as u32 } else { a >> off };
        if width >= 32 {
            return shifted;
        }
        let r = shifted & ((1u32 << width) - 1);
        if !signed || width == 0 {
            return r;
        }
        (((r << (32 - width)) as i32) >> (32 - width)) as u32
    }

    /// DXIL `[iu]bfe` (the D3D11 rule) with [`Lower::bfe_native`]'s select for widths
    /// from 32 on.
    fn native(a: u32, off: u32, width: u32, signed: bool) -> u32 {
        let off = off & 31;
        let shifted = if signed { ((a as i32) >> off) as u32 } else { a >> off };
        if width >= 32 {
            return shifted;
        }
        let w = width & 31;
        if w == 0 {
            0
        } else if w + off < 32 {
            let left = 32 - w - off;
            if signed {
                (((a << left) as i32) >> (32 - w)) as u32
            } else {
                (a << left) >> (32 - w)
            }
        } else {
            shifted
        }
    }

    #[test]
    fn native_bit_fields_match_the_hardware() {
        for a in [0u32, 1, 0x8000_0000, 0xFFFF_FFFF, 0x1234_5678, 0xDEAD_BEEF, 0x7FFF_FFFF] {
            for off in [0u32, 1, 7, 15, 16, 31, 32, 33, 63] {
                for width in [0u32, 1, 5, 16, 17, 31, 32, 33, 64, 127] {
                    for signed in [false, true] {
                        assert_eq!(
                            native(a, off, width, signed),
                            hardware(a, off, width, signed),
                            "{a:#x} off {off} width {width} signed {signed}"
                        );
                    }
                }
            }
        }
    }

    /// The skip leaves out only a select whose test is false: two operands are zeros by
    /// their magnitude bits only where neither is a constant the skip takes.
    #[test]
    fn the_minmax_skip_changes_no_result() {
        let values = [0.0f32, -0.0, f32::from_bits(1), f32::from_bits(0x8000_0001), 1.0, -1.0, f32::INFINITY, f32::NAN, -f32::NAN];
        for a in values {
            for b in values {
                let zeros = (a.to_bits() | b.to_bits()) & 0x7FFF_FFFF == 0;
                for (ka, kb) in [(Some(a), None), (None, Some(b)), (Some(a), Some(b))] {
                    assert!(!(never_both_zero(ka, kb) && zeros), "{a} {b}");
                }
            }
        }
    }

    #[test]
    fn a_colour_export_is_held_to_what_every_float_target_keeps() {
        let colour = |x: f32| f32::from_bits(guarded_bits(x.to_bits()));
        assert_eq!(colour(1.5), 1.5);
        assert_eq!(colour(-2.0), -2.0);
        assert_eq!(colour(HDR_MAX), HDR_MAX);
        assert_eq!(colour(65500.0), HDR_MAX);
        assert_eq!(colour(f32::INFINITY), HDR_MAX);
        assert_eq!(colour(f32::NEG_INFINITY), -HDR_MAX);
        assert_eq!(colour(-1e30), -HDR_MAX);
        assert_eq!(guarded_bits(f32::NAN.to_bits()), 0);
        assert_eq!(guarded_bits(0xFFC0_0001), 0);
        assert_eq!(guarded_bits(0x8000_0000), 0x8000_0000, "-0 stays");
        assert_eq!(guarded_bits(1), 1, "denormals stay");
        // The largest 10-bit float, under the largest 11-bit float and half.
        assert_eq!(2f32.powi(15) * (1.0 + 31.0 / 32.0), HDR_MAX);
        assert!(HDR_MAX < 2f32.powi(15) * (1.0 + 63.0 / 64.0));
    }

    const S_BARRIER: u32 = 0xBF8A_0000;
    const S_ENDPGM: u32 = 0xBF81_0000;
    // `buffer_store_dword v0, off, s[0:3], 0`
    const STORE: [u32; 2] = [0xE070_0000, 0x8000_0000];
    // `buffer_load_dword v0, off, s[0:3], 0`
    const LOAD: [u32; 2] = [0xE030_0000, 0x8000_0000];

    fn build(words: &[u32]) -> Program {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        ir::build(&bytes, false, 4).expect("ir::build")
    }

    fn barriers(p: &Program) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (b, blk) in p.blocks.iter().enumerate() {
            for (i, inst) in blk.insts.iter().enumerate() {
                if inst.name() == "s_barrier" {
                    out.push((b, i));
                }
            }
        }
        out
    }

    #[test]
    fn uav_fence_only_after_a_write() {
        let mut w = vec![S_BARRIER];
        w.extend(STORE);
        w.extend([S_BARRIER, S_BARRIER, S_ENDPGM]);
        let p = build(&w);
        let at = barriers(&p);
        let set = needed(&p, |_, _| true);
        assert_eq!(at.len(), 3);
        assert!(!set.contains(&at[0]));
        assert!(set.contains(&at[1]));
        assert!(!set.contains(&at[2]));
    }

    /// A scan in device memory: read `buf[i - s]`, meet, write `buf[i]`. Without the fence the
    /// read may still be in flight when another thread's write lands.
    #[test]
    fn a_read_another_thread_overwrites_keeps_its_fence() {
        let mut w = LOAD.to_vec();
        w.push(S_BARRIER);
        w.extend(STORE);
        w.extend([S_BARRIER, S_BARRIER, S_ENDPGM]);
        let p = build(&w);
        let at = barriers(&p);
        let set = needed(&p, |_, _| true);
        assert_eq!(at.len(), 3);
        assert!(set.contains(&at[0]), "the read before the write");
        assert!(set.contains(&at[1]));
        assert!(!set.contains(&at[2]), "nothing in between");
    }

    #[test]
    fn a_loop_carries_the_write_back_to_its_barrier() {
        // `s_mov_b32 s0, 0`, then a loop: barrier, store, branch back.
        let mut w = vec![0xBE80_0380, S_BARRIER];
        w.extend(STORE);
        w.extend([0xBF85_0000 | (-4i16 as u16 as u32), S_ENDPGM]);
        let p = build(&w);
        let at = barriers(&p);
        assert!(needed(&p, |_, _| true).contains(&at[0]), "the back edge must fence");
    }

    #[test]
    fn a_barrier_left_out_clears_nothing() {
        let mut w = STORE.to_vec();
        w.extend([S_BARRIER, S_BARRIER, S_ENDPGM]);
        let p = build(&w);
        let at = barriers(&p);
        let first = at[0];
        let set = needed(&p, |b, i| (b, i) != first);
        assert!(set.contains(&at[1]));
        assert!(!set.contains(&first));
    }

    /// Every DXBC container in the file `LARP_BOOK` names (a local shader book; nothing of
    /// it is kept) translated as on a 32-lane host and checked by `dxil.dll`: counts per
    /// outcome. Run once with the `LARP_*` switches unset and once with them `1`; the
    /// validated counts must match.
    #[test]
    #[ignore = "needs LARP_BOOK and dxil.dll"]
    fn the_book_validates_with_the_levers() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let path = std::env::var_os("LARP_BOOK").expect("LARP_BOOK");
        let data = std::fs::read(path).expect("the book");
        let mut seen = HashSet::new();
        let containers: Vec<&[u8]> = (0..data.len().saturating_sub(4))
            .filter(|&at| &data[at..at + 4] == b"DXBC")
            .filter_map(|at| {
                let size = crate::Container::parse(&data[at..]).ok()?.size;
                Some(&data[at..at + size])
            })
            .filter(|c| seen.insert(*c))
            .collect();
        crate::emit::set_host_max_wave(32);
        let dll = crate::emit::validator::Validator::default_path();
        let [next, translated, valid, invalid] = std::array::from_fn::<_, 4, _>(|_| AtomicUsize::new(0));
        // (offset in the book, digest of the translation), for `LARP_BOOK_DIGESTS`
        let digests = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    let mut v = crate::emit::validator::Validator::load(dll.as_deref()).expect("dxil.dll");
                    while let Some(c) = containers.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let Ok(mut shader) = crate::emit::translate(c) else { continue };
                        translated.fetch_add(1, Ordering::Relaxed);
                        let mut h = std::hash::DefaultHasher::new();
                        std::hash::Hash::hash(&shader.dxil, &mut h);
                        let ok = v.validate(&mut shader.dxil).is_ok();
                        digests.lock().unwrap().push((c.as_ptr() as usize - data.as_ptr() as usize, std::hash::Hasher::finish(&h), ok));
                        if ok { valid.fetch_add(1, Ordering::Relaxed) } else { invalid.fetch_add(1, Ordering::Relaxed) };
                    }
                });
            }
        });
        // Digests to compare two runs by: the programs a switch changes.
        if let Some(out) = std::env::var_os("LARP_BOOK_DIGESTS") {
            let mut d = digests.into_inner().unwrap();
            d.sort_unstable();
            // (` invalid` after a translation the validator refuses)
            let text: String =
                d.iter().map(|(at, h, ok)| format!("{at} {h:016x}{}\n", if *ok { "" } else { " invalid" })).collect();
            std::fs::write(out, text).expect("digests");
        }
        let switches: Vec<String> = crate::SWITCHES
            .iter()
            .filter_map(|n| std::env::var(n).ok().map(|v| format!("{n}={v}")))
            .collect();
        println!(
            "book: {} containers, {} translated, {} validated, {} invalid; switches {switches:?}",
            containers.len(),
            translated.into_inner(),
            valid.into_inner(),
            invalid.into_inner()
        );
    }

    #[test]
    fn off_or_no_writes_leaves_it_to_the_old_rule() {
        let p = build(&[S_BARRIER, S_ENDPGM]);
        assert!(uav_fences(&p, false, &HashSet::new()).is_none());
    }

    #[test]
    fn the_tile_balance_cap_reads_rounds() {
        assert_eq!(cap_rounds(None), None);
        assert_eq!(cap_rounds(Some("0")), None);
        assert_eq!(cap_rounds(Some("1")), Some(1024));
        assert_eq!(cap_rounds(Some("65536")), Some(65536));
        assert_eq!(cap_rounds(Some("x")), None);
    }
}

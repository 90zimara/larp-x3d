//! Clean-up of a finished module before it is written: the lowering emits
//! one instruction after another as the console code names them, and
//! nothing stands between it and the driver's compiler. Every pass here is
//! exact: the module computes the same values and has the same effects for
//! every input.
//!
//! - [`DEAD`]: instructions without an effect whose result nothing reads
//!   are left out (the lowering computes every dword of every register a
//!   console instruction writes; a guarded write reads the register's old
//!   value whether anything reads the new one or not).
//! - [`FOLD`]: integer arithmetic on constants is done here, and identities
//!   (`x + 0`, `x & -1`, a select between a value and itself, a cast there
//!   and back, a join of one value) give their operand. Float arithmetic is
//!   left alone: `x + 0.0` and `x * 1.0` are not `x` for every `x`; but with
//!   `LARP_MUL_PLAIN=exact` a legacy multiply's zero guard is the product where
//!   the factors' signs and bounds make it give the same bits with and without
//!   denormals flushed, and a float that cannot be zero or a denormal is not
//!   equal to zero (dariusnv f9b588a and 344c903).
//! - [`REUSE`]: an instruction without an effect whose operands are those
//!   of an earlier one that every path to it has run gives that one's
//!   result (a descriptor handle made again in each block, an index clamped
//!   again, a register read as a float again).
//! - [`FACTS`]: in the blocks only one side of a branch leads to, the
//!   branch's condition is that side's constant, and so is what the
//!   condition was made of (both terms of an `and` that held, the opposite
//!   comparison). The lowering branches on a lane's condition and then
//!   guards each instruction behind the branch with the same condition.
//! - [`LOADS`]: within a block, a read of the same place as an earlier read
//!   gives that one's result while no store, atomic, barrier or other call
//!   with an effect stands between them (another thread's unsynchronised
//!   store may fall between any two reads or before both: the title's code
//!   cannot tell which).
//! - [`FIXED`]: a read of a buffer the program cannot change gives the
//!   result of the same read in a block above it (one every path to it has
//!   run), as a value without an effect does: in a program that stores to
//!   no buffer, every buffer read; in any program, the reads of the host's
//!   own tables (the lists of view slots, the views' shifts and strides).
//!   The handles and bounds made from a slot so read are then one value
//!   for [`REUSE`]. A read whose first place is inside a branch or a loop
//!   stays there. Not by the view's kind alone: a program can hold a
//!   writable view of memory its read-only views lie in (one of the whole
//!   graphics heap, where its constants are).
//!
//! - [`TABLES_UP`]: reads of the host's own tables at the same place (by
//!   how it is made) in blocks none of which is above the others are made
//!   once, at the end of the lowest block above them all.
//!
//! Which passes run is `emit::shader_opt()` (`LARP_SHADER_OPT`), part of
//! the translation and so of the shader cache's key.

use std::hash::{Hash, Hasher};

use super::{
    Attr, Bin, Cast, Const, Func, FxHashMap, FxHasher, Inst, MdDef, Module, Op, Term, Ty, TypeDef,
    V, for_each_operand, pred, successors,
};
use crate::emit::shader::{ROOT_CBV_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES};

/// Dead-code elimination.
pub const DEAD: u32 = 1;
/// Constants folded, identities removed.
pub const FOLD: u32 = 2;
/// One instruction for one value.
pub const REUSE: u32 = 4;
/// What a branch taken says about its condition.
pub const FACTS: u32 = 8;
/// One read for one place within a block, while nothing is stored.
pub const LOADS: u32 = 16;
/// One read for one place of a buffer the program cannot change, over the
/// blocks above it.
pub const FIXED: u32 = 64;
/// Not a pass over the module: the lowering of a first-lane read in a
/// wave64 program run as two host waves skips the exchange that asks which
/// half has a lane where every lane is in EXEC (`lower.rs`,
/// `v_readfirstlane_b32`).
pub const FIRST: u32 = 32;
/// Loop-invariant code motion: arithmetic inside a loop whose operands are
/// all made before the loop is made once, in the block that enters it
/// (inner loops first, so a chain leaves nested loops). Only arithmetic and
/// calls without effects (`readnone`) move, no division and no read of
/// memory: what moves may run where it did not, and must not fault there.
/// Off by default (`LARP_DXIL_OPT=1`; from NoneNameDev/SomeRandomGame f15bdec).
pub const LICM: u32 = 256;
/// More of [`FOLD`]'s identities: `x - x` and `x ^ x` are 0, the constants
/// of two adds, ands, ors, xors or logical shifts in a row are one, and
/// `select(c, k, 0) != 0` (`k` not 0) is `c`. Off by default
/// (`LARP_DXIL_OPT=1`; from NoneNameDev/SomeRandomGame f15bdec).
pub const FOLD_MORE: u32 = 512;
/// The passes `LARP_DXIL_OPT=1` adds to the default.
pub const DXIL_OPT: u32 = LICM | FOLD_MORE;
/// With [`FOLD`], larpcity/larp PR #272's exact integer folds (uwutaube): bounds
/// ([`Module::upper_bound`]) that decide unsigned compares and drop masks that keep
/// every bit a value can have, bit packing and unpacking through disjoint masks,
/// complements and absorption, distributed masks, sums and differences that cancel,
/// constants of the same operation or shift in a row made one, compares with a
/// constant moved through an add, sub or xor, inverted select conditions, boolean
/// selects as `and`/`or`, bit casts through a select, cast chains, constant `UMin`/
/// `UMax`/`IMin`/`IMax`/`Ubfe`, nested `UMin`s, and compares and integer min/max
/// with their operands in one order (so [`REUSE`] finds them). Not the PR's fold of a
/// clamp (`UMin`) whose operand's bound is within it: that is the PR's `LARP_CLAMP_RANGE`
/// (not ported: device removed at load). Off by default (`LARP_DXIL_EXACT=1`).
pub const EXACT: u32 = 1024;
/// Reads of the host's own tables ([`FIXED`]'s: the lists of view slots, the
/// views' shifts and strides) at one place, made the same way in sibling
/// blocks (the sides of a branch, the arms of a chain of them), are made once
/// at the end of the lowest block above all of them, with the arithmetic that
/// makes their place; [`REUSE`] and [`FIXED`] then give that one to the
/// others. Exact: the host does not change those tables while the program
/// runs, and the place is the same value on every path (made of the same
/// values the same way). A read so moved may run where it did not: the list
/// view bounds its reads (one past it reads 0), the shifts and strides are
/// read at a slot clamped below their length, and nothing else moves but
/// arithmetic without division. `LARP_TABLE_HOIST=0` turns it off (this
/// fork's own, 11-dec-2026).
pub const TABLES_UP: u32 = 2048;
/// With [`TABLES_UP`]: only where every path on from the block above them
/// meets one of the reads before the program ends, so that no path runs a
/// read it did not (`LARP_TABLE_HOIST=2`; fewer reads made one).
pub const TABLES_MET: u32 = 4096;
// The passes ported from vodka (skuza-oss/vodka 0.6.1 a3afc7a, [`vodka`]), via dilih-stable
// 1.4.1 (e8a552a). In 1.4.1 they are bits 1 << 12 to 1 << 22; here 1 << 13 to 1 << 23, since
// [`TABLES_UP`] (2048) and [`TABLES_MET`] (4096) are this fork's own.
/// From vodka: a loop of one block that reads one lane's values at a time
/// (`waveReadLaneFirst`) until its own match, the payload made of what the lane had before the
/// loop, is that payload made once before it. Off by default.
pub const WATERFALL: u32 = 1 << 13;
/// From vodka: reads of consecutive dwords of one read-only raw buffer in one block, with no
/// write between them, are one read of up to 4 dwords. Off by default.
pub const WIDE: u32 = 1 << 14;
/// From vodka: a loop that looks up the 176-byte record whose `[start, start + length)` holds
/// the thread's number, one record at a time, in a compute program of waves of 32, is the
/// same lookup with the records shared out over the wave's lanes. Off by default.
pub const SCAN: u32 = 1 << 15;
/// From vodka: one heap handle made the same way in two blocks beside each other is made once
/// in the block above both. Off by default.
pub const HEAP_HOIST: u32 = 1 << 16;
/// From vodka: a first-lane read of a value every lane holds alike is the value; a heap
/// handle whose index every lane holds alike is not marked non-uniform. Off by default.
pub const WAVE_UNIFORM: u32 = 1 << 17;
/// From vodka: a raw buffer read of more dwords than are used reads those up to the last
/// used one. Off by default.
pub const NARROW: u32 = 1 << 18;
/// From vodka: a branch to one block both ways is a jump; blocks reached by one jump join
/// the block before them; jumps through empty blocks go to where they lead. Off by default.
pub const CFG: u32 = 1 << 19;
/// From vodka: a two-armed branch whose arms hold a few instructions without an effect is
/// the arms run in the block above, and selects at the join. Off by default.
pub const DIAMONDS: u32 = 1 << 20;
/// From vodka: a block reached by one jump alone joins the block before it. Off by default.
pub const LINEAR: u32 = 1 << 21;
/// From vodka: selects of selects under two conditions are one select under both; equal
/// operations on both sides of a select are one operation of the select. Off by default.
pub const SELECT_TREES: u32 = 1 << 22;
/// From vodka: a barrier right after one that covers it, with no memory access between, is
/// left out. Off by default.
pub const BARRIERS: u32 = 1 << 23;
/// The passes ported from vodka (`LARP_VODKA_PASSES`, on since 1.4.1 unless `0`, adds them all).
pub const VODKA: u32 = WATERFALL
    | WIDE
    | SCAN
    | HEAP_HOIST
    | WAVE_UNIFORM
    | NARROW
    | CFG
    | DIAMONDS
    | LINEAR
    | SELECT_TREES
    | BARRIERS;
/// The passes over the module.
pub const MODULE: u32 =
    DEAD | FOLD | REUSE | FACTS | LOADS | FIXED | DXIL_OPT | EXACT | TABLES_UP | TABLES_MET | VODKA;
/// Every pass.
pub const ALL: u32 = MODULE | FIRST;
/// The passes when `LARP_SHADER_OPT` is unset: all but [`DXIL_OPT`]'s, [`EXACT`],
/// [`TABLES_MET`] and [`VODKA`]'s (`LARP_VODKA_PASSES` adds those).
pub const DEFAULT: u32 = ALL & !DXIL_OPT & !EXACT & !TABLES_MET & !VODKA;

mod vodka;

// The D2 passes (`d2.rs`, Atlas Loom C47 from VIKit) run unless `LARP_SHADER_D2=0`, not by a
// bit of `LARP_SHADER_OPT`; these bits, which are no real pass's and outside `ALL`, name them in
// the tests and in `LARP_SHADER_D2_PASSES` (this fork's, `super::super::shader_d2_passes`).
pub const BARRIER: u32 = 1 << 24;
pub const LDSRANGE: u32 = 1 << 25;
pub const WAVESPLIT: u32 = 1 << 26;
pub const DESCHOIST: u32 = 1 << 27;
pub const MEMFENCE: u32 = 1 << 28;
/// The D2 passes' bits.
pub const D2_TEST: u32 = BARRIER | LDSRANGE | WAVESPLIT | DESCHOIST | MEMFENCE;

/// What the shader is, for the D2 passes (`LARP_SHADER_D2`; from `Shader::finish`).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct OptContext {
    pub is_compute: bool,
    pub is_mesh: bool,
    pub threads: Option<[u32; 3]>,
    pub wave_size: Option<u32>,
    pub host_wave: u32,
    pub title_lds_dwords: u32,
    pub total_lds_dwords: u32,
}

/// What the instructions a module writes use, of the features a shader
/// declares by flag (the validator's "flags must match usage").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    /// A wave or quad operation.
    pub wave_ops: bool,
    /// A 64-bit integer, as a result or an operand.
    pub int64: bool,
    /// A typed load of several components from a UAV.
    pub typed_uav_loads: bool,
    /// A handle from the view heap.
    pub heap_views: bool,
    /// A handle from the sampler heap.
    pub heap_samplers: bool,
    /// A 64-bit atomic.
    pub atomic64: bool,
    /// A rasterizer ordered view's handle (its annotation's kind has bit 13).
    pub rovs: bool,
}

const EMPTY_SLOT: u32 = u32::MAX;

/// What is known of an `f32` value for [`Module::fold_legacy_mul_select`].
#[derive(Clone, Copy, Default)]
struct FloatNonNeg {
    /// `Some(e)`: the value is finite (never an infinity or a NaN) with
    /// `|v| <= 2^e`.
    bound: Option<f32>,
    /// The sign bit is 0 for every outcome that is not a NaN (never `-0.0`,
    /// never negative, never a negative denormal that flushes to `-0.0`).
    nonneg_zero: bool,
    /// The value is finite in `[+0.0, 1.0]` with the sign bit 0.
    unit_interval: bool,
}

/// Result of looking up (and inserting on miss) an instruction in [`InstSet`].
#[derive(Debug)]
enum Lookup {
    /// Identical earlier instruction already present in the set.
    Hit(V),
    /// Newly inserted with this hash (pass `(hash, inst_idx)` to [`InstSet::remove`]).
    Inserted(u64),
    /// Instruction kind is not value-numbered (Phi, Store, AtomicRmw, CmpXchg).
    Unkeyable,
}

/// Open-addressed hash set of instruction indices (`u32`) keyed by structural
/// value-numbering equality over `insts` and `types`, with backward-shift
/// deletion (zero tombstones, zero `Key`/`Vec<V>` heap allocations).
#[derive(Default)]
struct InstSet {
    slots: Vec<(u64, u32)>,
    len: usize,
}

#[inline]
fn inst_key_hash(insts: &[Inst], types: &[TypeDef], i: u32) -> Option<u64> {
    let inst = &insts[i as usize];
    let mut h = FxHasher::default();
    match &inst.op {
        Op::Bin(op, a, b) => {
            // Integer sums, products and bit operations whichever way round;
            // float ones as written (which NaN an operation of two NaNs gives
            // is the hardware's choice by operand).
            let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && matches!(types[inst.ty.0 as usize], TypeDef::Int(_));
            let (a, b) = if commutes && b < a { (*b, *a) } else { (*a, *b) };
            h.add(0);
            h.add(u64::from(*op as u8));
            a.hash(&mut h);
            b.hash(&mut h);
        }
        Op::Cast(op, v) => {
            h.add(1);
            h.add(u64::from(*op as u8));
            h.add(u64::from(inst.ty.0));
            v.hash(&mut h);
        }
        Op::Cmp(p, a, b) => {
            h.add(2);
            h.add(u64::from(*p));
            a.hash(&mut h);
            b.hash(&mut h);
        }
        Op::Select(c, t, f) => {
            h.add(3);
            c.hash(&mut h);
            t.hash(&mut h);
            f.hash(&mut h);
        }
        Op::Extract(a, n) => {
            h.add(4);
            a.hash(&mut h);
            h.add(u64::from(*n));
        }
        Op::Call(f, args) => {
            h.add(5);
            h.add(u64::from(*f));
            h.add(args.len() as u64);
            for a in args {
                a.hash(&mut h);
            }
        }
        Op::Gep(ty, p, idx) => {
            h.add(6);
            h.add(u64::from(ty.0));
            p.hash(&mut h);
            h.add(idx.len() as u64);
            for x in idx {
                x.hash(&mut h);
            }
        }
        Op::Load(p) => {
            h.add(7);
            p.hash(&mut h);
        }
        _ => return None,
    }
    Some(h.finish())
}

#[inline]
fn inst_key_eq(insts: &[Inst], types: &[TypeDef], a_idx: u32, b_idx: u32) -> bool {
    let ia = &insts[a_idx as usize];
    let ib = &insts[b_idx as usize];
    match (&ia.op, &ib.op) {
        (Op::Bin(op1, x1, y1), Op::Bin(op2, x2, y2)) => {
            if op1 != op2 {
                return false;
            }
            let c1 = matches!(op1, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && matches!(types[ia.ty.0 as usize], TypeDef::Int(_));
            let c2 = matches!(op2, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && matches!(types[ib.ty.0 as usize], TypeDef::Int(_));
            let (x1, y1) = if c1 && y1 < x1 { (*y1, *x1) } else { (*x1, *y1) };
            let (x2, y2) = if c2 && y2 < x2 { (*y2, *x2) } else { (*x2, *y2) };
            x1 == x2 && y1 == y2
        }
        (Op::Cast(op1, v1), Op::Cast(op2, v2)) => op1 == op2 && ia.ty == ib.ty && v1 == v2,
        (Op::Cmp(p1, x1, y1), Op::Cmp(p2, x2, y2)) => p1 == p2 && x1 == x2 && y1 == y2,
        (Op::Select(c1, t1, f1), Op::Select(c2, t2, f2)) => c1 == c2 && t1 == t2 && f1 == f2,
        (Op::Extract(x1, n1), Op::Extract(x2, n2)) => x1 == x2 && n1 == n2,
        (Op::Call(f1, args1), Op::Call(f2, args2)) => f1 == f2 && args1 == args2,
        (Op::Gep(ty1, p1, idx1), Op::Gep(ty2, p2, idx2)) => {
            ty1 == ty2 && p1 == p2 && idx1 == idx2
        }
        (Op::Load(p1), Op::Load(p2)) => p1 == p2,
        _ => false,
    }
}

impl InstSet {
    fn grow(&mut self) {
        let new_cap = (self.slots.len() * 2).max(16);
        let mask = new_cap - 1;
        let mut next = vec![(0u64, EMPTY_SLOT); new_cap];
        for &(h, cur) in &self.slots {
            if cur == EMPTY_SLOT {
                continue;
            }
            let mut idx = (h as usize) & mask;
            while next[idx].1 != EMPTY_SLOT {
                idx = (idx + 1) & mask;
            }
            next[idx] = (h, cur);
        }
        self.slots = next;
    }

    fn get_or_insert(&mut self, insts: &[Inst], types: &[TypeDef], i: u32) -> Lookup {
        let Some(hash) = inst_key_hash(insts, types, i) else {
            return Lookup::Unkeyable;
        };
        if !self.slots.is_empty() {
            let mask = self.slots.len() - 1;
            let mut idx = (hash as usize) & mask;
            loop {
                let (h, cur) = self.slots[idx];
                if cur == EMPTY_SLOT {
                    if (self.len + 1) * 10 < self.slots.len() * 7 {
                        self.slots[idx] = (hash, i);
                        self.len += 1;
                        return Lookup::Inserted(hash);
                    }
                    break;
                }
                if h == hash && inst_key_eq(insts, types, cur, i) {
                    return Lookup::Hit(V::Inst(cur));
                }
                idx = (idx + 1) & mask;
            }
        }
        self.grow();
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        while self.slots[idx].1 != EMPTY_SLOT {
            idx = (idx + 1) & mask;
        }
        self.slots[idx] = (hash, i);
        self.len += 1;
        Lookup::Inserted(hash)
    }

    fn remove(&mut self, hash: u64, i: u32) {
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let cur = self.slots[idx].1;
            debug_assert_ne!(cur, EMPTY_SLOT, "InstSet::remove of absent entry");
            if cur == i {
                break;
            }
            idx = (idx + 1) & mask;
        }
        let mut hole = idx;
        let mut next = (hole + 1) & mask;
        loop {
            let (h, cur) = self.slots[next];
            if cur == EMPTY_SLOT {
                break;
            }
            let ideal = (h as usize) & mask;
            let dist_hole = hole.wrapping_sub(ideal) & mask;
            let dist_next = next.wrapping_sub(ideal) & mask;
            if dist_hole < dist_next {
                self.slots[hole] = (h, cur);
                hole = next;
            }
            next = (next + 1) & mask;
        }
        self.slots[hole] = (0, EMPTY_SLOT);
        self.len -= 1;
    }

    #[inline]
    fn clear(&mut self) {
        if self.len > 0 {
            self.slots.fill((0, EMPTY_SLOT));
            self.len = 0;
        }
    }
}

/// Precomputed per-function flags for [`Module::merge`]'s [`FIXED`] pass so
/// instruction loops compare integer IDs instead of matching `dx.op.` strings.
struct FixedFuncs {
    buf_load: Vec<bool>,
    annotate: Option<u32>,
    binding: Option<u32>,
}

/// Precomputed per-function category for [`Module::usage`].
#[derive(Clone, Copy)]
enum UsageCall {
    Other,
    Wave,
    Heap,
    Atomic64,
    TypedLoad,
}

/// The blocks reached from the entry, each after the blocks that dominate
/// it, and each block's children in the dominator tree.
pub(super) struct Tree {
    pub(super) order: Vec<usize>,
    pub(super) children: Vec<Vec<usize>>,
    /// Per block: the reached blocks that branch to it, once per edge.
    pub(super) preds: Vec<Vec<usize>>,
    /// Per block: its immediate dominator (the entry its own; `usize::MAX` not reached).
    pub(super) idom: Vec<usize>,
    /// Per block: its depth in the tree (the entry 0).
    pub(super) depth: Vec<usize>,
    /// Per block: its place in `order` (`usize::MAX` not reached; the D2 passes).
    pub(super) rpo: Vec<usize>,
}

impl Tree {
    /// Whether block `a` dominates block `b` (both reachable).
    pub(super) fn dominates(&self, a: usize, mut b: usize) -> bool {
        if self.rpo[a] == usize::MAX || self.rpo[b] == usize::MAX {
            return false;
        }
        while self.rpo[b] > self.rpo[a] {
            let parent = self.idom[b];
            if parent == b || parent == usize::MAX {
                break;
            }
            b = parent;
        }
        b == a
    }
}

/// The comparison that holds exactly when `p` does not (floats 0-15,
/// integers 32-41).
fn opposite(p: u8) -> u8 {
    match p {
        0..=15 => 15 - p,
        pred::EQ => pred::NE,
        pred::NE => pred::EQ,
        pred::IUGT => pred::IULE,
        pred::IULE => pred::IUGT,
        pred::IUGE => pred::IULT,
        pred::IULT => pred::IUGE,
        pred::SGT => pred::SLE,
        pred::SLE => pred::SGT,
        pred::SGE => pred::SLT,
        _ => pred::SGE,
    }
}

/// What holds in the block being walked: values that are a known bit there
/// (direct-indexed by instruction ID: `0 = unknown, 1 = false, 2 = true`), and
/// comparisons (by their operands) with a known outcome, backed by flat undo
/// stacks to avoid per-block heap allocations during the dominator-tree walk.
struct Facts {
    bits: Vec<u8>,
    bits_undo: Vec<u32>,
    compares: FxHashMap<(u8, V, V), bool>,
    compares_undo: Vec<(u8, V, V)>,
}

impl Facts {
    fn new(num_insts: usize) -> Self {
        Self {
            bits: vec![0; num_insts],
            bits_undo: Vec::new(),
            compares: FxHashMap::default(),
            compares_undo: Vec::new(),
        }
    }
}

pub(super) fn mask(bits: u32) -> u64 {
    if bits >= 64 { !0 } else { (1 << bits) - 1 }
}

/// `x` of `bits` bits as a signed number.
fn signed(bits: u32, x: u64) -> i64 {
    if bits < 64 && x >> (bits - 1) & 1 != 0 {
        (x | !mask(bits)) as i64
    } else {
        x as i64
    }
}

/// What `v` stands for after the replacements so far.
pub(super) fn resolve(repl: &[Option<V>], mut v: V) -> V {
    while let V::Inst(i) = v {
        match repl[i as usize] {
            Some(r) => v = r,
            None => break,
        }
    }
    v
}

/// Replaces every value `op` reads by `f` of it.
pub(super) fn map_operands(op: &mut Op, mut f: impl FnMut(V) -> V) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            *a = f(*a);
            *b = f(*b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => *v = f(*v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            *a = f(*a);
            *b = f(*b);
            *c = f(*c);
        }
        Op::Call(_, args) => args.iter_mut().for_each(|a| *a = f(*a)),
        Op::Phi(inc) => inc.iter_mut().for_each(|x| x.0 = f(x.0)),
        Op::Gep(_, p, idx) => {
            *p = f(*p);
            idx.iter_mut().for_each(|i| *i = f(*i));
        }
    }
}

/// What a call does besides returning its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    /// Nothing, and the result depends on the arguments alone for the whole
    /// run of the shader (arithmetic, handles, inputs, constant buffers,
    /// resource sizes).
    Pure,
    /// Nothing, but the result depends on memory a store may change
    /// (buffer and texture reads).
    Reads,
    /// Nothing, but the result depends on which lanes run the instruction
    /// (wave and quad operations).
    Lanes,
    /// Stores, atomics, barriers, outputs, discards: always kept.
    Writes,
}

pub(super) fn effect(f: &Func) -> Effect {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    match f.attr {
        Some(Attr::ReadNone) => Effect::Pure,
        // A shader cannot write a constant buffer or resize a resource.
        Some(Attr::ReadOnly)
            if name.starts_with("cbufferLoadLegacy") || name.starts_with("getDimensions") =>
        {
            Effect::Pure
        }
        Some(Attr::ReadOnly) if name.starts_with("wave") => Effect::Lanes,
        Some(Attr::ReadOnly) => Effect::Reads,
        // Declared with the attribute of calls that have effects, and have
        // none: they read the other lanes' values.
        _ if name.starts_with("wave") || name.starts_with("quad") => Effect::Lanes,
        _ => Effect::Writes,
    }
}

impl Module {
    /// Runs the clean-up passes named in `passes` ([`ALL`]: every one).
    #[cfg(test)]
    pub(crate) fn optimise(&mut self, passes: u32) {
        self.optimise_in(passes, false);
    }

    /// [`Self::optimise`] of a compute program that requires waves of 32 lanes (`wave32`),
    /// which [`SCAN`] asks for.
    #[cfg(test)]
    pub(crate) fn optimise_in(&mut self, passes: u32, wave32: bool) {
        self.optimise_full(passes, wave32, &OptContext::default());
    }

    /// [`Self::optimise`] with what the shader is, for the D2 passes (their tests).
    #[cfg(test)]
    pub(crate) fn optimise_with(&mut self, passes: u32, ctx: &OptContext) {
        self.optimise_full(passes, false, ctx);
    }

    /// [`Self::optimise`] of a program: a compute program that requires waves of 32 lanes
    /// (`wave32`), which [`SCAN`] asks for, and what the shader is (`ctx`), which the D2 passes
    /// (`LARP_SHADER_D2`, on by default, after the others) read; in a test the D2 passes run
    /// when `passes` names them ([`D2_TEST`]).
    pub(crate) fn optimise_full(&mut self, passes: u32, wave32: bool, ctx: &OptContext) {
        // vodka's passes that join the rounds below.
        let in_rounds = passes & (SELECT_TREES | CFG | WIDE | HEAP_HOIST | WAVE_UNIFORM | WATERFALL | SCAN);
        let rounds = |m: &mut Self| {
            if passes & (FOLD | REUSE | FACTS | LOADS | FIXED) != 0 || in_rounds != 0 {
                // Values merged in one round can make two joins the same in
                // the next (a loop's registers that only go round), and a
                // branch that goes one way leaves blocks with one way in.
                for _ in 0..4 {
                    let mut changed = m.merge(passes);
                    if passes & FOLD != 0 {
                        changed |= m.prune();
                    }
                    if in_rounds != 0 {
                        changed |= m.vodka_round(in_rounds, wave32);
                    }
                    if !changed {
                        break;
                    }
                }
            }
        };
        rounds(self);
        if passes & TABLES_UP != 0 && self.hoist_table_reads(passes & TABLES_MET != 0) {
            rounds(self);
        }
        // What left its loops merged with what was already above them.
        if passes & LICM != 0 && self.hoist_loop_invariants() {
            rounds(self);
        }
        if passes & (DIAMONDS | LINEAR) != 0 {
            self.vodka_blocks(passes);
        }
        // (a test names the D2 passes by their bits; the switches, on by default, are not read)
        // (the book test, `levers.rs`: `LARP_SHADER_D2=1` set runs them as a translation does)
        #[cfg(test)]
        let d2 = passes & D2_TEST | super::super::shader_d2_in_tests();
        #[cfg(not(test))]
        let d2 = if super::super::shader_d2() { super::super::shader_d2_passes() } else { 0 };
        if d2 != 0 {
            let mut d2_changed = false;
            if d2 & WAVESPLIT != 0 {
                d2_changed |= self.pass_wavesplit(ctx);
            }
            if d2 & LDSRANGE != 0 {
                d2_changed |= self.pass_ldsrange(ctx);
            }
            if d2 & DESCHOIST != 0 {
                d2_changed |= self.pass_deschoist(ctx);
            }
            if d2 & BARRIER != 0 {
                d2_changed |= self.pass_barrier(ctx);
            }
            if d2 & MEMFENCE != 0 {
                d2_changed |= self.pass_memfence(ctx);
            }
            if d2_changed && passes & (FOLD | REUSE | FACTS | LOADS | FIXED) != 0 {
                for _ in 0..4 {
                    let mut changed = self.merge(passes);
                    if passes & FOLD != 0 {
                        changed |= self.prune();
                    }
                    if !changed {
                        break;
                    }
                }
            }
        }
        if passes & DEAD != 0 {
            self.drop_dead();
        }
        if passes & (NARROW | BARRIERS) != 0 {
            self.vodka_last(passes);
        }
        // A pass of vodka's can take the last call of a function away; its declaration, left,
        // is refused by the validator.
        if passes & VODKA != 0 && passes & DEAD == 0 {
            self.drop_unused_functions();
        }
    }

    /// Per function: what a call of it does.
    pub(super) fn effects(&self) -> Vec<Effect> {
        self.funcs.iter().map(effect).collect()
    }

    /// The blocks reached from the entry.
    pub(super) fn reached(&self) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        if self.blocks.is_empty() {
            return seen;
        }
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(b) = stack.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if !seen[s] {
                    seen[s] = true;
                    stack.push(s);
                }
            }
        }
        seen
    }

    pub(super) fn dominator_tree(&self) -> Tree {
        let n = self.blocks.len();
        let succs = |b: usize| successors(self.blocks[b].term);
        // Reverse postorder, as `write` lays the blocks out.
        let mut seen = vec![false; n];
        let mut post = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(top) = stack.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match succs(b).get(k) {
                Some(&s) if !seen[s] => {
                    seen[s] = true;
                    stack.push((s, 0));
                }
                Some(_) => {}
                None => {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        let order = post;
        let mut number = vec![usize::MAX; n];
        for (k, &b) in order.iter().enumerate() {
            number[b] = k;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &order {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        // Immediate dominators (Cooper, Harvey and Kennedy's iteration).
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &order[1..] {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    if new == usize::MAX {
                        new = p;
                        continue;
                    }
                    let (mut x, mut y) = (p, new);
                    while x != y {
                        while number[x] > number[y] {
                            x = idom[x];
                        }
                        while number[y] > number[x] {
                            y = idom[y];
                        }
                    }
                    new = x;
                }
                if idom[b] != new {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        let mut children = vec![Vec::new(); n];
        let mut depth = vec![0; n];
        for &b in &order[1..] {
            children[idom[b]].push(b);
            depth[b] = depth[idom[b]] + 1;
        }
        Tree {
            order,
            children,
            preds,
            idom,
            depth,
            rpo: number,
        }
    }

    /// Notes that `v` (an i1) is `holds` in the block being walked, and what
    /// follows from it for the values `v` was made of.
    fn learn(&self, v: V, holds: bool, facts: &mut Facts, depth: u32) {
        let V::Inst(i) = v else { return };
        if facts.bits[i as usize] != 0 {
            return;
        }
        facts.bits[i as usize] = if holds { 2 } else { 1 };
        facts.bits_undo.push(i);
        if depth == 0 {
            return;
        }
        match self.insts[i as usize].op {
            // Both terms of an `and` that holds hold; neither of an `or`
            // that does not.
            Op::Bin(Bin::And, a, b) if holds => {
                self.learn(a, true, facts, depth - 1);
                self.learn(b, true, facts, depth - 1);
            }
            Op::Bin(Bin::Or, a, b) if !holds => {
                self.learn(a, false, facts, depth - 1);
                self.learn(b, false, facts, depth - 1);
            }
            Op::Bin(Bin::Xor, a, b) => {
                let (x, k) = match (self.int_k(a), self.int_k(b)) {
                    (None, Some((1, k))) => (a, k),
                    (Some((1, k)), None) => (b, k),
                    _ => return,
                };
                self.learn(x, holds != (k != 0), facts, depth - 1);
            }
            // The opposite comparison of the same operands.
            Op::Cmp(p, a, b) => {
                let key = (opposite(p), a, b);
                if let std::collections::hash_map::Entry::Vacant(e) = facts.compares.entry(key) {
                    e.insert(!holds);
                    facts.compares_undo.push(key);
                }
            }
            _ => {}
        }
    }

    pub(super) fn int_bits(&self, ty: Ty) -> Option<u32> {
        match self.types[ty.0 as usize] {
            TypeDef::Int(bits) => Some(bits),
            _ => None,
        }
    }

    /// An integer constant's width and value (the bits of that width).
    pub(crate) fn int_k(&self, v: V) -> Option<(u32, u64)> {
        let V::Const(i) = v else { return None };
        let (ty, Const::Int(x)) = &self.consts[i as usize] else {
            return None;
        };
        let bits = self.int_bits(*ty)?;
        Some((bits, *x as u64 & mask(bits)))
    }

    /// Whether `v` is a positive normal finite `f32` constant: never `±0.0`
    /// (flushed or not), never negative, an infinity or a NaN.
    fn is_pos_normal_f32_const(&self, v: V) -> bool {
        matches!(
            v,
            V::Const(c) if matches!(
                self.consts[c as usize].1,
                Const::Float(bits) if (0x0080_0000..0x7f80_0000).contains(&bits)
            )
        )
    }

    /// The exponent `e` of the least power of two `2^e >= |x|` for a finite
    /// `x` (a rounded logarithm can miss the bit just above a power of two);
    /// every denormal is bounded by `2^-126`.
    fn magnitude_ceiling(x: f32) -> f32 {
        let bits = x.abs().to_bits();
        let biased = bits >> 23;
        if biased == 0 {
            return -126.0;
        }
        (biased + u32::from(bits & 0x7f_ffff != 0)) as f32 - 127.0
    }

    /// Whether `v` is the constant `+0.0` (not `-0.0`).
    fn is_pos_zero_f32_const(&self, v: V) -> bool {
        matches!(v, V::Const(c) if matches!(self.consts[c as usize].1, Const::Float(0)))
    }

    /// What holds of the `f32` value `v` whether denormals are flushed or
    /// not, looking `depth` instructions deep.
    fn float_nonneg_info(&self, v: V, depth: u32) -> FloatNonNeg {
        if let V::Const(c) = v {
            if let Const::Float(bits) = self.consts[c as usize].1 {
                let f = f32::from_bits(bits);
                let sign0 = (bits >> 31) == 0;
                if f.is_finite() {
                    return FloatNonNeg {
                        bound: Some(Self::magnitude_ceiling(f)),
                        nonneg_zero: sign0,
                        unit_interval: sign0 && f <= 1.0,
                    };
                }
                return FloatNonNeg {
                    bound: None,
                    nonneg_zero: !f.is_nan() && sign0,
                    unit_interval: false,
                };
            }
            return FloatNonNeg::default();
        }
        let V::Inst(i) = v else {
            return FloatNonNeg::default();
        };
        if !matches!(self.types[self.insts[i as usize].ty.0 as usize], TypeDef::Float) {
            return FloatNonNeg::default();
        }
        let Some(depth) = depth.checked_sub(1) else {
            return FloatNonNeg::default();
        };
        let info = |x: V| self.float_nonneg_info(x, depth);
        // Computed bounds stay below 2^126: no sum or product of them
        // reaches an infinity.
        let held = |e: f32| (e < 126.0).then_some(e);
        match &self.insts[i as usize].op {
            Op::Cast(Cast::UiToFp, x) => match self.int_bits(self.type_of(*x)) {
                Some(bits) if bits <= 64 => FloatNonNeg {
                    bound: Some(bits as f32),
                    nonneg_zero: true,
                    unit_interval: bits == 1,
                },
                _ => FloatNonNeg::default(),
            },
            Op::Cast(Cast::SiToFp, x) => match self.int_bits(self.type_of(*x)) {
                Some(bits) if bits <= 64 => FloatNonNeg {
                    bound: Some(bits as f32),
                    nonneg_zero: false,
                    unit_interval: false,
                },
                _ => FloatNonNeg::default(),
            },
            Op::Cast(Cast::Bitcast, x) => {
                if let V::Inst(j) = *x
                    && let Op::Cast(Cast::Bitcast, y) = self.insts[j as usize].op
                    && self.type_of(y) == self.insts[i as usize].ty
                {
                    return info(y);
                }
                FloatNonNeg::default()
            }
            Op::Bin(Bin::Add, a, b) => {
                let (pa, pb) = (info(*a), info(*b));
                FloatNonNeg {
                    bound: pa.bound.zip(pb.bound).and_then(|(ea, eb)| held(ea.max(eb) + 1.0)),
                    nonneg_zero: pa.nonneg_zero && pb.nonneg_zero,
                    unit_interval: false,
                }
            }
            Op::Bin(Bin::Sub, a, b) => {
                let (pa, pb) = (info(*a), info(*b));
                // `k - u` with `k >= 1` and `u` in `[0, 1]`.
                if pb.unit_interval
                    && let Some(ka) = self.float_k(*a)
                    && ka.is_finite()
                    && ka >= 1.0
                {
                    return FloatNonNeg {
                        bound: pa.bound,
                        nonneg_zero: true,
                        unit_interval: ka == 1.0,
                    };
                }
                FloatNonNeg {
                    bound: pa.bound.zip(pb.bound).and_then(|(ea, eb)| held(ea.max(eb) + 1.0)),
                    nonneg_zero: false,
                    unit_interval: false,
                }
            }
            Op::Bin(Bin::Mul, a, b) => {
                let (pa, pb) = (info(*a), info(*b));
                let same = a == b;
                FloatNonNeg {
                    bound: pa.bound.zip(pb.bound).and_then(|(ea, eb)| held(ea + eb)),
                    nonneg_zero: same || (pa.nonneg_zero && pb.nonneg_zero),
                    unit_interval: (pa.unit_interval && pb.unit_interval)
                        || (same && pa.bound.is_some_and(|e| e <= 0.0)),
                }
            }
            // A float division (`SDiv` of floats).
            Op::Bin(Bin::SDiv, a, b) => {
                let Some(k) = self.float_k(*b).filter(|k| k.is_normal()) else {
                    return FloatNonNeg::default();
                };
                // The exponent field: the power of two at or below `|k|`.
                let lower = (k.abs().to_bits() >> 23) as f32 - 127.0;
                let bound = info(*a).bound.and_then(|e| held(e - lower));
                // A whole number (an unsigned conversion, `+0.0` or at least
                // 1) over `k < 2^125`: a quotient that is not zero is normal,
                // so no flush makes it `-0.0` or `+0.0`.
                let whole = match *a {
                    V::Inst(i) => matches!(self.insts[i as usize].op, Op::Cast(Cast::UiToFp, _)),
                    _ => self.float_k(*a).is_some_and(|x| x.to_bits() == 0 || x >= 1.0),
                };
                FloatNonNeg {
                    bound,
                    nonneg_zero: bound.is_some() && whole && k > 0.0 && lower < 125.0,
                    unit_interval: false,
                }
            }
            Op::Select(_, a, b) => {
                let (pa, pb) = (info(*a), info(*b));
                FloatNonNeg {
                    bound: pa.bound.zip(pb.bound).map(|(ea, eb)| ea.max(eb)),
                    nonneg_zero: pa.nonneg_zero && pb.nonneg_zero,
                    unit_interval: pa.unit_interval && pb.unit_interval,
                }
            }
            Op::Phi(incoming) => {
                if incoming.is_empty() || incoming.len() > 8 {
                    return FloatNonNeg::default();
                }
                let mut acc = info(incoming[0].0);
                for &(val, _) in &incoming[1..] {
                    let p = info(val);
                    acc.bound = acc.bound.zip(p.bound).map(|(ea, eb)| ea.max(eb));
                    acc.nonneg_zero &= p.nonneg_zero;
                    acc.unit_interval &= p.unit_interval;
                    if acc.bound.is_none() && !acc.nonneg_zero {
                        return FloatNonNeg::default();
                    }
                }
                acc
            }
            Op::Call(f, args) => {
                let Some((_, code)) = args.first().and_then(|&a| self.int_k(a)) else {
                    return FloatNonNeg::default();
                };
                match (self.funcs[*f as usize].name.as_str(), code, &args[1..]) {
                    // Saturate: `[+0.0, 1.0]`, a NaN and `-0.0` give `+0.0`.
                    ("dx.op.unary.f32", 7, [_]) => FloatNonNeg {
                        bound: Some(0.0),
                        nonneg_zero: true,
                        unit_interval: true,
                    },
                    // FAbs clears the sign bit.
                    ("dx.op.unary.f32", 6, [x]) => {
                        let px = info(*x);
                        FloatNonNeg {
                            bound: px.bound,
                            nonneg_zero: true,
                            unit_interval: px.unit_interval,
                        }
                    }
                    // Exp (`2^x`): never negative; `|x| <= 2^e <= 64` bounds it
                    // by `2^(2^e)`.
                    ("dx.op.unary.f32", 21, [x]) => {
                        let px = info(*x);
                        FloatNonNeg {
                            bound: px.bound.and_then(|e| (e <= 6.0).then(|| 2f32.powf(e).ceil())),
                            nonneg_zero: true,
                            unit_interval: false,
                        }
                    }
                    // Rsqrt: of `-0.0` it is `-inf`, so only of a value
                    // already known not negative.
                    ("dx.op.unary.f32", 25, [x]) => FloatNonNeg {
                        bound: None,
                        nonneg_zero: info(*x).nonneg_zero,
                        unit_interval: false,
                    },
                    // Sqrt: of `-0.0` it is `-0.0`, likewise.
                    ("dx.op.unary.f32", 24, [x]) => {
                        let px = info(*x);
                        if px.nonneg_zero {
                            FloatNonNeg {
                                bound: px.bound.map(|e| (e * 0.5).ceil()),
                                nonneg_zero: true,
                                unit_interval: px.unit_interval,
                            }
                        } else {
                            FloatNonNeg::default()
                        }
                    }
                    // Frc of a finite value: `[+0.0, 1.0)`.
                    ("dx.op.unary.f32", 22, [x]) => {
                        let px = info(*x);
                        if px.bound.is_some() {
                            FloatNonNeg {
                                bound: Some(0.0),
                                nonneg_zero: px.nonneg_zero,
                                unit_interval: px.nonneg_zero,
                            }
                        } else {
                            FloatNonNeg::default()
                        }
                    }
                    // Cos, Sin of a finite value: `[-1.0, 1.0]`.
                    ("dx.op.unary.f32", 12 | 13, [x]) => FloatNonNeg {
                        bound: info(*x).bound.map(|_| 0.0),
                        nonneg_zero: false,
                        unit_interval: false,
                    },
                    // Round_ne, Round_ni, Round_pi, Round_z.
                    ("dx.op.unary.f32", 26..=29, [x]) => {
                        let px = info(*x);
                        FloatNonNeg {
                            bound: px.bound.map(|e| e.ceil().max(0.0)),
                            nonneg_zero: px.nonneg_zero,
                            unit_interval: px.unit_interval,
                        }
                    }
                    // FMax, FMin. FMax with a positive normal constant is at
                    // least that constant (of `-0.0`, `-inf` or a NaN too);
                    // FMax with `+0.0` is not taken as not negative.
                    ("dx.op.binary.f32", 35 | 36, [a, b]) => {
                        let (pa, pb) = (info(*a), info(*b));
                        let mut bound = pa.bound.zip(pb.bound).map(|(ea, eb)| ea.max(eb));
                        let mut clamp_unit = false;
                        if bound.is_none() {
                            // A clamp between two finite constants.
                            let other = if code == 35 { 36 } else { 35 };
                            let (inner, outer_k) =
                                if self.float_k(*b).is_some() { (*a, *b) } else { (*b, *a) };
                            if let Some(ko) = self.float_k(outer_k).filter(|k| k.is_finite())
                                && let V::Inst(j) = inner
                                && let Op::Call(ifn, iargs) = &self.insts[j as usize].op
                                && self.funcs[*ifn as usize].name == "dx.op.binary.f32"
                                && iargs.first().and_then(|&x| self.int_k(x)).map(|x| x.1)
                                    == Some(other)
                                && let Some(&inner_k) =
                                    iargs[1..].iter().find(|&&x| self.float_k(x).is_some())
                                && let Some(ki) = self.float_k(inner_k).filter(|k| k.is_finite())
                            {
                                let eo = Self::magnitude_ceiling(ko);
                                let ei = Self::magnitude_ceiling(ki);
                                bound = Some(eo.max(ei));
                                clamp_unit = self.is_pos_normal_f32_const(outer_k)
                                    && self.is_pos_normal_f32_const(inner_k)
                                    && ko <= 1.0
                                    && ki <= 1.0;
                            }
                        }
                        let nonneg_zero = if code == 35 {
                            (pa.nonneg_zero && pb.nonneg_zero)
                                || self.is_pos_normal_f32_const(*a)
                                || self.is_pos_normal_f32_const(*b)
                        } else {
                            pa.nonneg_zero && pb.nonneg_zero
                        };
                        FloatNonNeg {
                            bound,
                            nonneg_zero,
                            unit_interval: (pa.unit_interval && pb.unit_interval) || clamp_unit,
                        }
                    }
                    // FMad: `a * b + c`.
                    ("dx.op.tertiary.f32", 46, [a, b, c]) => {
                        let (pa, pb, pc) = (info(*a), info(*b), info(*c));
                        let ab_nonneg = (a == b) || (pa.nonneg_zero && pb.nonneg_zero);
                        FloatNonNeg {
                            bound: pa
                                .bound
                                .zip(pb.bound)
                                .zip(pc.bound)
                                .and_then(|((ea, eb), ec)| held((ea + eb).max(ec) + 1.0)),
                            nonneg_zero: ab_nonneg && pc.nonneg_zero,
                            unit_interval: false,
                        }
                    }
                    _ => FloatNonNeg::default(),
                }
            }
            _ => FloatNonNeg::default(),
        }
    }

    /// A legacy multiply's zero guard `select(z, +0.0, fmul(a, b))`:
    /// `(x, other, true)` for one factor's guard `fcmp oeq x, +0.0`, and
    /// `(a, b, false)` for both factors' `(a == +0.0) || (b == +0.0)`.
    fn match_legacy_mul_select(&self, cond: V, t: V, f: V) -> Option<(V, V, bool)> {
        if !self.is_pos_zero_f32_const(t) {
            return None;
        }
        let V::Inst(mul_id) = f else { return None };
        if self.types[self.insts[mul_id as usize].ty.0 as usize] != TypeDef::Float {
            return None;
        }
        let Op::Bin(Bin::Mul, a, b) = self.insts[mul_id as usize].op else {
            return None;
        };
        let is_oeq_zero = |v: V| -> Option<V> {
            let V::Inst(id) = v else { return None };
            let Op::Cmp(pred::OEQ, x, y) = self.insts[id as usize].op else {
                return None;
            };
            if self.is_pos_zero_f32_const(y) {
                Some(x)
            } else if self.is_pos_zero_f32_const(x) {
                Some(y)
            } else {
                None
            }
        };
        if let Some(asked) = is_oeq_zero(cond) {
            if asked == a || asked == b {
                let (x, other) = if asked == a { (a, b) } else { (b, a) };
                return Some((x, other, true));
            }
            return None;
        }
        if let V::Inst(cid) = cond
            && let Op::Bin(Bin::Or, c1, c2) = self.insts[cid as usize].op
            && let (Some(x1), Some(x2)) = (is_oeq_zero(c1), is_oeq_zero(c2))
            && ((x1 == a && x2 == b) || (x1 == b && x2 == a))
        {
            return Some((a, b, false));
        }
        None
    }

    /// `x` where `v` is `FAbs(x)` (`dx.op.unary.f32` 6).
    fn fabs_of(&self, v: V) -> Option<V> {
        let V::Inst(i) = v else { return None };
        let Op::Call(f, args) = &self.insts[i as usize].op else { return None };
        match (self.funcs[*f as usize].name.as_str(), &args[..]) {
            ("dx.op.unary.f32", &[op, x]) if self.int_k(op) == Some((32, 6)) => Some(x),
            _ => None,
        }
    }

    /// Whether `cond` is this fork's `LARP_LEGACY_NEUTRAL` guard of `fmul(a, b)`
    /// (`levers::ZeroTest::Min`): `fcmp oeq FMin(FAbs a, FAbs b), +0.0`, which holds
    /// where `a == 0 || b == 0` does (DXIL `FMin` of a NaN and a number is the number).
    fn match_neutral_guard(&self, cond: V, a: V, b: V) -> bool {
        let V::Inst(id) = cond else { return false };
        let Op::Cmp(pred::OEQ, x, y) = self.insts[id as usize].op else { return false };
        let m = if self.is_pos_zero_f32_const(y) {
            x
        } else if self.is_pos_zero_f32_const(x) {
            y
        } else {
            return false;
        };
        let V::Inst(mi) = m else { return false };
        let Op::Call(f, args) = &self.insts[mi as usize].op else { return false };
        let ("dx.op.binary.f32", &[op, p, q]) = (self.funcs[*f as usize].name.as_str(), &args[..]) else {
            return false;
        };
        if self.int_k(op) != Some((32, 36)) {
            return false;
        }
        let (Some(p), Some(q)) = (self.fabs_of(p), self.fabs_of(q)) else { return false };
        (p == a && q == b) || (p == b && q == a)
    }

    /// A legacy multiply's zero guard `select(z, +0.0, fmul(a, b))` (`z` in either form
    /// above or [`Module::match_neutral_guard`]'s) is `fmul(a, b)` where every input gives the same bits both ways, with
    /// denormals flushed and without (the sign of a zero, denormals,
    /// infinities and NaNs included).
    fn fold_legacy_mul_select(&self, cond: V, t: V, f: V) -> Option<V> {
        let (a, b, single) = self.match_legacy_mul_select(cond, t, f).or_else(|| {
            let V::Inst(mul_id) = f else { return None };
            let Op::Bin(Bin::Mul, a, b) = self.insts[mul_id as usize].op else { return None };
            (self.is_pos_zero_f32_const(t)
                && self.types[self.insts[mul_id as usize].ty.0 as usize] == TypeDef::Float
                && self.match_neutral_guard(cond, a, b))
            .then_some((a, b, false))
        })?;
        if a == b {
            return Some(f);
        }
        const DEPTH: u32 = 8;
        let pa = self.float_nonneg_info(a, DEPTH);
        let pb = self.float_nonneg_info(b, DEPTH);
        let safe = if single {
            pa.nonneg_zero && pb.nonneg_zero && pb.bound.is_some()
        } else {
            (pa.nonneg_zero && pa.bound.is_some() && pb.nonneg_zero && pb.bound.is_some())
                || (self.is_pos_normal_f32_const(a) && pb.nonneg_zero)
                || (self.is_pos_normal_f32_const(b) && pa.nonneg_zero)
        };
        safe.then_some(f)
    }

    /// Whether the `f32` value `v` is never `±0.0` nor a denormal (so never
    /// equal to zero, denormals flushed or not), looking `depth`
    /// instructions deep: a normal constant, `FMax` with a positive normal
    /// constant (at least that constant, of a NaN too), and `FMax`, `FMin`,
    /// a select, `FAbs` or a negation of such values.
    fn never_zero_f32(&self, v: V, depth: u32) -> bool {
        if let Some(k) = self.float_k(v) {
            return k.is_normal();
        }
        let (V::Inst(i), Some(depth)) = (v, depth.checked_sub(1)) else {
            return false;
        };
        let of = |x: V| self.never_zero_f32(x, depth);
        match &self.insts[i as usize].op {
            Op::Select(_, a, b) => of(*a) && of(*b),
            // `-0.0 - x`: the negation.
            Op::Bin(Bin::Sub, z, x) if self.float_k(*z).is_some_and(|k| k.to_bits() == 0x8000_0000) => {
                of(*x)
            }
            Op::Call(f, args) => match (self.funcs[*f as usize].name.as_str(), &args[..]) {
                ("dx.op.unary.f32", &[op, x]) if self.int_k(op) == Some((32, 6)) => of(x),
                ("dx.op.binary.f32", &[op, a, b]) => match self.int_k(op) {
                    Some((32, 35)) => {
                        self.is_pos_normal_f32_const(a) || self.is_pos_normal_f32_const(b) || (of(a) && of(b))
                    }
                    Some((32, 36)) => of(a) && of(b),
                    _ => false,
                },
                _ => false,
            },
            _ => false,
        }
    }

    /// The value of a 32-bit float that is a constant, given as one or as a
    /// cast of an integer constant.
    pub(crate) fn float_k(&self, v: V) -> Option<f32> {
        let (v, cast) = match v {
            V::Inst(i) => match self.insts[i as usize].op {
                Op::Cast(Cast::Bitcast, x) => (x, true),
                _ => return None,
            },
            _ => (v, false),
        };
        let V::Const(i) = v else { return None };
        match &self.consts[i as usize].1 {
            Const::Float(bits) if !cast => Some(f32::from_bits(*bits)),
            Const::Int(_) if cast => {
                let (bits, x) = self.int_k(v)?;
                (bits == 32).then_some(f32::from_bits(x as u32))
            }
            _ => None,
        }
    }

    /// Whether `v` is taken as a number and no infinity (`LARP_LEGACY_FINITE`, from Darner's
    /// `assumed_finite`): a finite constant, a constant buffer, texture or buffer read, a sum,
    /// product or select of such values (an overflow to infinity taken not to happen), or
    /// another lane's copy of one; `depth` instructions deep at most. An assumption, not a
    /// proof: a float texture or buffer can hold an infinity or NaN.
    pub(crate) fn assumed_finite(&self, v: V, depth: u32) -> bool {
        if self.float_k(v).is_some_and(f32::is_finite) {
            return true;
        }
        let (Some(depth), V::Inst(i)) = (depth.checked_sub(1), v) else { return false };
        let of = |x: V| self.assumed_finite(x, depth);
        let opcode = |args: &[V]| args.first().and_then(|a| self.int_k(*a)).map(|k| k.1);
        let inst = &self.insts[i as usize];
        // (integer arithmetic on a float's bits makes any bits)
        let float = self.int_bits(inst.ty).is_none();
        match &inst.op {
            Op::Cast(Cast::Bitcast, x) => of(*x),
            Op::Extract(V::Inst(j), _) => match &self.insts[*j as usize].op {
                // cbufferLoadLegacy; sample, load and gather; bufferLoad, rawBufferLoad
                Op::Call(_, args) => matches!(opcode(args), Some(59..=66 | 73 | 68 | 139)),
                _ => false,
            },
            Op::Bin(Bin::Mul | Bin::Add | Bin::Sub, a, b) if float => of(*a) && of(*b),
            Op::Select(_, a, b) => of(*a) && of(*b),
            // WaveReadLaneAt/First, QuadReadLaneAt, QuadOp: a lane read moves a value, it makes none.
            Op::Call(_, args) if args.len() >= 2 && matches!(opcode(args), Some(117 | 118 | 122 | 123)) => {
                of(args[1])
            }
            _ => false,
        }
    }

    /// The constant `x` of the integer type `ty`, kept sign-extended as
    /// [`Module::i32`] and [`Module::bool`] keep theirs.
    fn k(&mut self, ty: Ty, bits: u32, x: u64) -> V {
        self.int_const(ty, signed(bits, x & mask(bits)))
    }

    /// The value instruction `i` is known to have without it, if any: a
    /// constant or an earlier value. May instead give `i` simpler operands
    /// (`changed` says so).
    fn simplify(&mut self, i: u32, more: bool, changed: &mut bool) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        match self.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                // Floats: `x + 0.0`, `x * 1.0` and the like are not `x` for
                // every `x` (a negative zero, a signalling NaN).
                let bits = self.int_bits(ty)?;
                let (ka, kb) = (self.int_k(a).map(|k| k.1), self.int_k(b).map(|k| k.1));
                let all = mask(bits);
                if let (Some(x), Some(y)) = (ka, kb) {
                    // A shift by the width or more and a division by zero
                    // have no defined result: left as they are.
                    let amount = u32::try_from(y).ok().filter(|&y| y < bits);
                    let r = match op {
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::And => x & y,
                        Bin::Or => x | y,
                        Bin::Xor => x ^ y,
                        Bin::Shl => x << amount?,
                        Bin::LShr => x >> amount?,
                        Bin::AShr => (signed(bits, x) >> amount?) as u64,
                        Bin::UDiv if y != 0 => x / y,
                        Bin::URem if y != 0 => x % y,
                        _ => return None,
                    };
                    return Some(self.k(ty, bits, r));
                }
                match (op, ka, kb) {
                    (
                        Bin::Add | Bin::Sub | Bin::Or | Bin::Xor | Bin::Shl | Bin::LShr | Bin::AShr,
                        _,
                        Some(0),
                    ) => Some(a),
                    (Bin::Add | Bin::Or | Bin::Xor, Some(0), _) => Some(b),
                    (Bin::Mul | Bin::UDiv, _, Some(1)) => Some(a),
                    (Bin::Mul, Some(1), _) => Some(b),
                    (Bin::Mul | Bin::And, _, Some(0)) => Some(b),
                    (Bin::Mul | Bin::And, Some(0), _) => Some(a),
                    (Bin::And, _, Some(m)) if m == all => Some(a),
                    (Bin::And, Some(m), _) if m == all => Some(b),
                    (Bin::Or, _, Some(m)) if m == all => Some(b),
                    (Bin::Or, Some(m), _) if m == all => Some(a),
                    (Bin::And | Bin::Or, _, _) if a == b => Some(a),
                    (Bin::Sub | Bin::Xor, _, _) if more && a == b => Some(self.k(ty, bits, 0)),
                    _ if more => self.gather_constants(i, op, a, b, ka, kb, bits, changed),
                    _ => None,
                }
            }
            Op::Cmp(p, a, b) if p <= pred::TRUE => {
                // `LARP_MUL_PLAIN=exact` (dariusnv 344c903): a value that is never zero nor a
                // denormal is not equal to zero.
                let zero = |v: V| self.float_k(v).is_some_and(|k| k.to_bits() & 0x7fff_ffff == 0);
                if p == pred::OEQ
                    && crate::emit::mul_plain() == crate::emit::MulPlain::Exact
                    && ((zero(b) && self.never_zero_f32(a, 4)) || (zero(a) && self.never_zero_f32(b, 4)))
                {
                    return Some(self.bool(false));
                }
                // Two float constants compare one way (`v_mul_legacy` asks
                // whether its constant factor is zero).
                let (V::Const(x), V::Const(y)) = (a, b) else {
                    return None;
                };
                let (Const::Float(x), Const::Float(y)) =
                    (&self.consts[x as usize].1, &self.consts[y as usize].1)
                else {
                    return None;
                };
                let (x, y) = (f32::from_bits(*x), f32::from_bits(*y));
                let unordered = x.is_nan() || y.is_nan();
                // Bits 0-2 of a predicate: equal, greater, less; bit 3:
                // or unordered.
                let holds = if unordered {
                    p & 8 != 0
                } else {
                    (p & 1 != 0 && x == y) || (p & 2 != 0 && x > y) || (p & 4 != 0 && x < y)
                };
                Some(self.bool(holds))
            }
            Op::Cmp(p, a, b) => {
                if !(pred::EQ..=pred::SLE).contains(&p) {
                    return None;
                }
                let holds = |x: u64, y: u64, bits: u32| {
                    let (sx, sy) = (signed(bits, x), signed(bits, y));
                    match p {
                        pred::EQ => x == y,
                        pred::NE => x != y,
                        pred::IUGT => x > y,
                        pred::IUGE => x >= y,
                        pred::IULT => x < y,
                        pred::IULE => x <= y,
                        pred::SGT => sx > sy,
                        pred::SGE => sx >= sy,
                        pred::SLT => sx < sy,
                        _ => sx <= sy,
                    }
                };
                if let (Some((bits, x)), Some((_, y))) = (self.int_k(a), self.int_k(b)) {
                    return Some(self.bool(holds(x, y, bits)));
                }
                if a == b {
                    return Some(self.bool(holds(0, 0, 32)));
                }
                // A bit widened and tested again is the bit.
                if p == pred::NE
                    && self.int_k(b).is_some_and(|k| k.1 == 0)
                    && let V::Inst(z) = a
                {
                    match self.insts[z as usize].op {
                        Op::Cast(Cast::ZExt, x) if self.type_of(x) == ty => return Some(x),
                        // A select of a constant that is not 0 and 0, tested again, is its condition.
                        Op::Select(c, t, f)
                            if more
                                && self.type_of(c) == ty
                                && self.int_k(t).is_some_and(|k| k.1 != 0)
                                && self.int_k(f).is_some_and(|k| k.1 == 0) =>
                        {
                            return Some(c);
                        }
                        _ => {}
                    }
                }
                None
            }
            Op::Select(c, mut t, mut f) => {
                if let Some((_, c)) = self.int_k(c) {
                    return Some(if c != 0 { t } else { f });
                }
                // Under the same condition an inner select is one of its
                // operands (two guarded writes of one register in a row).
                let mut inner = false;
                while let V::Inst(x) = t
                    && let Op::Select(c2, t2, _) = self.insts[x as usize].op
                    && c2 == c
                {
                    (t, inner) = (t2, true);
                }
                while let V::Inst(x) = f
                    && let Op::Select(c2, _, f2) = self.insts[x as usize].op
                    && c2 == c
                {
                    (f, inner) = (f2, true);
                }
                if t == f {
                    return Some(t);
                }
                if self.int_bits(ty) == Some(1)
                    && self.int_k(t).is_some_and(|k| k.1 == 1)
                    && self.int_k(f).is_some_and(|k| k.1 == 0)
                {
                    return Some(c);
                }
                // `LARP_MUL_PLAIN=exact` (dariusnv f9b588a): a legacy multiply's zero guard
                // is the product where both give the same bits.
                if crate::emit::mul_plain() == crate::emit::MulPlain::Exact
                    && matches!(self.types[ty.0 as usize], TypeDef::Float)
                    && let Some(prod) = self.fold_legacy_mul_select(c, t, f)
                {
                    return Some(prod);
                }
                if inner {
                    self.insts[i as usize].op = Op::Select(c, t, f);
                    *changed = true;
                }
                None
            }
            Op::Cast(op, x) => {
                let from = self.type_of(x);
                let through = match x {
                    V::Inst(y) => match self.insts[y as usize].op {
                        Op::Cast(op2, z) => Some((op2, z)),
                        _ => None,
                    },
                    _ => None,
                };
                match op {
                    Cast::Bitcast => {
                        if from == ty {
                            return Some(x);
                        }
                        // There and back: the bits are the same.
                        if let Some((Cast::Bitcast, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        let V::Const(c) = x else { return None };
                        let to_float = matches!(self.types[ty.0 as usize], TypeDef::Float);
                        match self.consts[c as usize].1 {
                            Const::Int(bits) if to_float && self.int_bits(from) == Some(32) => {
                                Some(self.f32(bits as u32))
                            }
                            Const::Float(bits) if self.int_bits(ty) == Some(32) => {
                                Some(self.int_const(ty, i64::from(bits as i32)))
                            }
                            _ => None,
                        }
                    }
                    Cast::ZExt | Cast::SExt | Cast::Trunc => {
                        let to = self.int_bits(ty)?;
                        if let Some((bits, k)) = self.int_k(x) {
                            let k = if op == Cast::SExt {
                                signed(bits, k) as u64
                            } else {
                                k
                            };
                            return Some(self.k(ty, to, k));
                        }
                        // Widened and narrowed again.
                        if op == Cast::Trunc
                            && let Some((Cast::ZExt | Cast::SExt, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// An upper bound on the unsigned value of the 32-bit integer `v` (`u32::MAX` where
    /// none is known), from constants, clamps (`UMin`), masks, bit field extracts, thread
    /// numbers, and the shifts, sums and products of those that cannot wrap; `depth`
    /// instructions deep at most. A join is unknown (its operands may come later); so is a
    /// division by what may be zero (D3D gives all ones). [`EXACT`] (PR #272, uwutaube).
    pub(crate) fn upper_bound(&self, v: V, depth: u32) -> u64 {
        const ANY: u64 = 0xFFFF_FFFF;
        if let Some((_, k)) = self.int_k(v) {
            return k.min(ANY);
        }
        let (Some(depth), V::Inst(i)) = (depth.checked_sub(1), v) else { return ANY };
        let ub = |x: V| self.upper_bound(x, depth);
        let fit = |b: u64| b.min(ANY);
        let k = |x: V| self.int_k(x).map(|k| k.1);
        let inst = &self.insts[i as usize];
        if self.int_bits(inst.ty) != Some(32) {
            return ANY;
        }
        match &inst.op {
            Op::Bin(op, a, b) => match op {
                Bin::And => ub(*a).min(ub(*b)),
                // (a | b and a ^ b are at most a + b; a bound past 2^32 - 1 is none)
                Bin::Add | Bin::Or | Bin::Xor => fit(ub(*a).saturating_add(ub(*b))),
                Bin::Mul => fit(ub(*a).saturating_mul(ub(*b))),
                Bin::Shl => match k(*b) {
                    Some(s) if s < 32 => fit(ub(*a) << s),
                    _ => ANY,
                },
                Bin::LShr => match k(*b) {
                    Some(s) if s < 32 => ub(*a) >> s,
                    _ => ANY,
                },
                Bin::UDiv => match k(*b) {
                    Some(d) if d > 0 => ub(*a) / d,
                    _ => ANY,
                },
                Bin::URem => match k(*b) {
                    Some(d) if d > 0 => ub(*a).min(d - 1),
                    _ => ANY,
                },
                _ => ANY,
            },
            Op::Select(_, a, b) => ub(*a).max(ub(*b)),
            Op::Cast(Cast::ZExt, x) => self.int_bits(self.type_of(*x)).map_or(ANY, |bits| ub(*x).min(mask(bits))),
            Op::Call(f, args) if self.funcs[*f as usize].name.starts_with("dx.op.") => {
                match args.first().and_then(|a| k(*a)) {
                    // UMax(a, b)
                    Some(39) if args.len() == 3 => ub(args[1]).max(ub(args[2])),
                    // UMin(a, b)
                    Some(40) if args.len() == 3 => ub(args[1]).min(ub(args[2])),
                    // Ubfe(width, offset, value): the width taken mod 32, 0 giving 0
                    Some(52) if args.len() == 4 => k(args[1]).map_or(ANY, |w| (1u64 << (w & 31)) - 1),
                    // ThreadIdInGroup, FlattenedThreadIdInGroup: below a group's 1,024 threads
                    Some(95 | 96) => 1023,
                    // LegacyF32ToF16: the half in the low 16 bits
                    Some(130) => 0xFFFF,
                    _ => ANY,
                }
            }
            _ => ANY,
        }
    }

    /// [`EXACT`]'s folds of instruction `i`, as [`Self::simplify`]: the value it is known
    /// to have, or simpler operands for it (`changed`).
    fn simplify_exact(&mut self, i: u32, changed: &mut bool) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        match &self.insts[i as usize].op {
            &Op::Bin(op, a, b) => self.exact_bin(i, ty, op, a, b, changed),
            &Op::Cmp(p, a, b) => self.exact_cmp(i, p, a, b, changed),
            &Op::Select(c, t, f) => self.exact_select(i, ty, c, t, f, changed),
            &Op::Cast(op, x) => self.exact_cast(i, ty, op, x, changed),
            Op::Call(f, args) if args.len() >= 3 => {
                let (f, args) = (*f, args.clone());
                self.exact_call(i, ty, f, &args, changed)
            }
            _ => None,
        }
    }

    /// Gives instruction `i` the operation `op` (equal in value), and says so.
    fn exact_set(&mut self, i: u32, op: Op, changed: &mut bool) -> Option<V> {
        self.insts[i as usize].op = op;
        *changed = true;
        None
    }

    /// A constant and the other operand of `x op y`, when exactly one is a constant.
    fn exact_split(&self, x: V, y: V) -> Option<(V, u64)> {
        match (self.int_k(x), self.int_k(y)) {
            (None, Some((_, c))) => Some((x, c)),
            (Some((_, c)), None) => Some((y, c)),
            _ => None,
        }
    }

    fn exact_bin(&mut self, i: u32, ty: Ty, op: Bin, a: V, b: V, changed: &mut bool) -> Option<V> {
        let bits = self.int_bits(ty)?;
        let (ka, kb) = (self.int_k(a).map(|k| k.1), self.int_k(b).map(|k| k.1));
        if ka.is_some() && kb.is_some() {
            return None;
        }
        let all = mask(bits);
        if matches!(op, Bin::Sub | Bin::Xor) && a == b {
            return Some(self.k(ty, bits, 0));
        }
        let bin = |m: &Self, v: V| match v {
            V::Inst(x) => match m.insts[x as usize].op {
                Op::Bin(o, p, q) => Some((o, p, q)),
                _ => None,
            },
            _ => None,
        };
        // A mask that keeps every bit the value can have; a mask of bits one side of an or
        // cannot have.
        if op == Bin::And
            && let Some((val, m)) = self.exact_split(a, b)
            && m != 0
        {
            if let V::Inst(vi) = val
                && let Op::Cast(Cast::ZExt, src) = self.insts[vi as usize].op
                && let Some(src_bits) = self.int_bits(self.type_of(src))
                && m & mask(src_bits) == mask(src_bits)
            {
                return Some(val);
            }
            if bits == 32 && m & (m + 1) == 0 && self.upper_bound(val, 4) <= m {
                return Some(val);
            }
            if let Some((Bin::Or, p, q)) = bin(self, val) {
                let disjoint = |x: V| match bin(self, x) {
                    Some((Bin::And, r, s)) => {
                        self.int_k(r).is_some_and(|k| k.1 & m == 0) || self.int_k(s).is_some_and(|k| k.1 & m == 0)
                    }
                    Some((Bin::Shl, _, s)) => {
                        self.int_k(s).is_some_and(|k| k.1 < u64::from(bits) && (all << k.1) & all & m == 0)
                    }
                    _ => false,
                };
                let keep = if disjoint(p) {
                    Some(q)
                } else if disjoint(q) {
                    Some(p)
                } else {
                    None
                };
                if let Some(keep) = keep {
                    let mk = self.k(ty, bits, m);
                    return self.exact_set(i, Op::Bin(Bin::And, keep, mk), changed);
                }
            }
        }
        // The high half of an or whose other side is below the shift: `(low | hi) >> s`.
        if op == Bin::LShr
            && bits == 32
            && let Some(s) = kb
            && s > 0
            && s < 32
            && let Some((Bin::Or, p, q)) = bin(self, a)
        {
            let limit = 1u64 << s;
            if self.upper_bound(p, 3) < limit {
                return self.exact_set(i, Op::Bin(Bin::LShr, q, b), changed);
            }
            if self.upper_bound(q, 3) < limit {
                return self.exact_set(i, Op::Bin(Bin::LShr, p, b), changed);
            }
        }
        // Complements, absorption, idempotence: `a & !a`, `a | !a`, `a & (a | z)`,
        // `a | (a & z)`, `(a & z) & a`, `(a | z) | a`.
        if matches!(op, Bin::And | Bin::Or) {
            let is_not = |x: V, y: V| match bin(self, y) {
                Some((Bin::Xor, p, q)) => {
                    (p == x && self.int_k(q).is_some_and(|k| k.1 == all))
                        || (q == x && self.int_k(p).is_some_and(|k| k.1 == all))
                }
                _ => false,
            };
            if is_not(a, b) || is_not(b, a) {
                return Some(self.k(ty, bits, if op == Bin::And { 0 } else { all }));
            }
            let pair = |x: V, y: V| match bin(self, y) {
                Some((op2, p, q)) if p == x || q == x => {
                    if op2 == op {
                        Some(y)
                    } else if matches!(op2, Bin::And | Bin::Or) {
                        Some(x)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(r) = pair(a, b).or_else(|| pair(b, a)) {
                return Some(r);
            }
        }
        // Masks distributed: `(x & c1) | (x & c2)` and `(x & c1) ^ (x & c2)`.
        if matches!(op, Bin::Or | Bin::Xor)
            && let (Some((Bin::And, p1, q1)), Some((Bin::And, p2, q2))) = (bin(self, a), bin(self, b))
            && let (Some((x1, c1)), Some((x2, c2))) = (self.exact_split(p1, q1), self.exact_split(p2, q2))
            && x1 == x2
        {
            let merged = if op == Bin::Or { c1 | c2 } else { c1 ^ c2 };
            let mk = self.k(ty, bits, merged);
            return self.exact_set(i, Op::Bin(Bin::And, x1, mk), changed);
        }
        // Sums and differences that cancel (modulo 2^bits): `(x + y) - y`, `(x + y) - x`,
        // `x - (x - y)`, `(x - y) + y`, `y + (x - y)`.
        if op == Bin::Sub {
            if let Some((Bin::Add, x, y)) = bin(self, a) {
                if b == y {
                    return Some(x);
                }
                if b == x {
                    return Some(y);
                }
            }
            if let Some((Bin::Sub, x, y)) = bin(self, b)
                && a == x
            {
                return Some(y);
            }
        } else if op == Bin::Add {
            if let Some((Bin::Sub, x, y)) = bin(self, a)
                && b == y
            {
                return Some(x);
            }
            if let Some((Bin::Sub, x, y)) = bin(self, b)
                && a == y
            {
                return Some(x);
            }
        }
        // A constant right operand: shift and mask idioms, constants of one operation in a row.
        let (Some(c2), Some((op2, ix, iy))) = (kb, bin(self, a)) else { return None };
        let small = |c: u64| c < u64::from(bits);
        match (op, op2) {
            // `(x << s) >> s`, `(x >> s) << s` (logical): a mask.
            (Bin::LShr, Bin::Shl) | (Bin::Shl, Bin::LShr) if small(c2) && self.int_k(iy).is_some_and(|k| k.1 == c2) => {
                let m = if op == Bin::LShr { all >> c2 } else { (all << c2) & all };
                let mk = self.k(ty, bits, m);
                self.exact_set(i, Op::Bin(Bin::And, ix, mk), changed)
            }
            (Bin::Shl, Bin::Shl) | (Bin::LShr, Bin::LShr)
                if small(c2) && let Some((_, c1)) = self.int_k(iy) && small(c1) =>
            {
                if c1 + c2 >= u64::from(bits) {
                    return Some(self.k(ty, bits, 0));
                }
                let k = self.k(ty, bits, c1 + c2);
                self.exact_set(i, Op::Bin(op, ix, k), changed)
            }
            (Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor, _) if op2 == op => {
                let (x, c1) = self.exact_split(ix, iy)?;
                let c = match op {
                    Bin::Add => c1.wrapping_add(c2),
                    Bin::Mul => c1.wrapping_mul(c2),
                    Bin::And => c1 & c2,
                    Bin::Or => c1 | c2,
                    _ => c1 ^ c2,
                };
                let k = self.k(ty, bits, c & all);
                self.exact_set(i, Op::Bin(op, x, k), changed)
            }
            // `(x + c1) - c2`
            (Bin::Sub, Bin::Add) => {
                let (x, c1) = self.exact_split(ix, iy)?;
                let k = self.k(ty, bits, c1.wrapping_sub(c2) & all);
                self.exact_set(i, Op::Bin(Bin::Add, x, k), changed)
            }
            // `(x - c1) - c2`, `(x - c1) + c2`
            (Bin::Sub | Bin::Add, Bin::Sub) if self.int_k(ix).is_none() => {
                let (_, c1) = self.int_k(iy)?;
                let (o, c) = if op == Bin::Sub { (Bin::Sub, c1.wrapping_add(c2)) } else { (Bin::Add, c2.wrapping_sub(c1)) };
                let k = self.k(ty, bits, c & all);
                self.exact_set(i, Op::Bin(o, ix, k), changed)
            }
            _ => None,
        }
    }

    fn exact_cmp(&mut self, i: u32, p: u8, a: V, b: V, changed: &mut bool) -> Option<V> {
        if !(pred::EQ..=pred::SLE).contains(&p) {
            return None;
        }
        // `(x + c1) == c2` is `x == c2 - c1`; `(x - c1) == c2`, `(x ^ c1) == c2` likewise (and `!=`).
        if matches!(p, pred::EQ | pred::NE)
            && let (V::Inst(ai), Some((bits, c2))) = (a, self.int_k(b))
        {
            let all = mask(bits);
            let moved = match self.insts[ai as usize].op {
                Op::Bin(Bin::Add, ix, iy) => self.exact_split(ix, iy).map(|(x, c1)| (x, c2.wrapping_sub(c1) & all)),
                Op::Bin(Bin::Sub, x, iy) if self.int_k(x).is_none() => {
                    self.int_k(iy).map(|(_, c1)| (x, c2.wrapping_add(c1) & all))
                }
                Op::Bin(Bin::Xor, ix, iy) => self.exact_split(ix, iy).map(|(x, c1)| (x, c2 ^ c1)),
                _ => None,
            };
            if let Some((x, c)) = moved {
                let k = self.k(self.type_of(a), bits, c);
                return self.exact_set(i, Op::Cmp(p, x, k), changed);
            }
        }
        // Unsigned 32-bit compares a bound decides.
        if let Some((32, kb)) = self.int_k(b) {
            let ub = self.upper_bound(a, 8);
            let holds = match p {
                pred::IULT | pred::NE if ub < kb => Some(true),
                pred::IULE if ub <= kb => Some(true),
                pred::IUGT if ub <= kb => Some(false),
                pred::IUGE | pred::EQ if ub < kb => Some(false),
                _ => None,
            };
            if let Some(holds) = holds {
                return Some(self.bool(holds));
            }
        }
        // Two values compared in one order (for [`REUSE`]).
        if let (V::Inst(_), V::Inst(_)) = (a, b)
            && b < a
        {
            let swapped = match p {
                pred::EQ | pred::NE => p,
                pred::IUGT => pred::IULT,
                pred::IULT => pred::IUGT,
                pred::IUGE => pred::IULE,
                pred::IULE => pred::IUGE,
                pred::SGT => pred::SLT,
                pred::SLT => pred::SGT,
                pred::SGE => pred::SLE,
                _ => pred::SGE,
            };
            return self.exact_set(i, Op::Cmp(swapped, b, a), changed);
        }
        None
    }

    fn exact_select(&mut self, i: u32, ty: Ty, c: V, t: V, f: V, changed: &mut bool) -> Option<V> {
        // `select(!c, t, f)` is `select(c, f, t)`.
        if let V::Inst(cx) = c
            && let Op::Bin(Bin::Xor, xa, xb) = self.insts[cx as usize].op
        {
            let inner = if self.int_k(xb) == Some((1, 1)) {
                Some(xa)
            } else if self.int_k(xa) == Some((1, 1)) {
                Some(xb)
            } else {
                None
            };
            if let Some(inner) = inner {
                return self.exact_set(i, Op::Select(inner, f, t), changed);
            }
        }
        // Booleans: `select(c, t, false)` is `c & t`, `select(c, true, f)` is `c | f`.
        if self.int_bits(ty) == Some(1) {
            if self.int_k(f).is_some_and(|k| k.1 == 0) {
                return self.exact_set(i, Op::Bin(Bin::And, c, t), changed);
            }
            if self.int_k(t).is_some_and(|k| k.1 == 1) {
                return self.exact_set(i, Op::Bin(Bin::Or, c, f), changed);
            }
        }
        None
    }

    fn exact_cast(&mut self, i: u32, ty: Ty, op: Cast, x: V, changed: &mut bool) -> Option<V> {
        let V::Inst(xi) = x else { return None };
        let from = self.type_of(x);
        let inner = match self.insts[xi as usize].op {
            Op::Select(c, t, f) => Op::Select(c, t, f),
            Op::Cast(o, z) => Op::Cast(o, z),
            Op::Bin(o, p, q) => Op::Bin(o, p, q),
            _ => return None,
        };
        match (op, inner) {
            // `bitcast(select(c, bitcast(a), bitcast(b)))` is `select(c, a, b)` (a float
            // select made on the bits, `v_cndmask_b32`).
            (Cast::Bitcast, Op::Select(c, t, f)) => {
                let to_float = matches!(self.types[ty.0 as usize], TypeDef::Float);
                let to_i32 = self.int_bits(ty) == Some(32);
                let unwrap = |m: &mut Self, v: V| -> Option<V> {
                    match v {
                        V::Inst(vi) => match m.insts[vi as usize].op {
                            Op::Cast(Cast::Bitcast, z) if m.type_of(z) == ty => Some(z),
                            _ => None,
                        },
                        V::Const(ci) => match m.consts[ci as usize].1 {
                            Const::Int(bits) if to_float && m.int_bits(from) == Some(32) => Some(m.f32(bits as u32)),
                            Const::Float(bits) if to_i32 => Some(m.int_const(ty, i64::from(bits as i32))),
                            _ => None,
                        },
                        _ => None,
                    }
                };
                let (Some(ta), Some(fa)) = (unwrap(self, t), unwrap(self, f)) else { return None };
                self.exact_set(i, Op::Select(c, ta, fa), changed)
            }
            // `zext(zext x)`, `sext(zext x)`: `zext x`; `trunc(trunc x)`: `trunc x`.
            (Cast::ZExt | Cast::SExt, Op::Cast(Cast::ZExt, z)) => self.exact_set(i, Op::Cast(Cast::ZExt, z), changed),
            (Cast::Trunc, Op::Cast(Cast::Trunc, z)) => self.exact_set(i, Op::Cast(Cast::Trunc, z), changed),
            // `trunc(x & m)` where `m` keeps every bit the result has: `trunc x`.
            (Cast::Trunc, Op::Bin(Bin::And, p, q)) => {
                let low = mask(self.int_bits(ty)?);
                let keep = if self.int_k(q).is_some_and(|k| k.1 & low == low) {
                    p
                } else if self.int_k(p).is_some_and(|k| k.1 & low == low) {
                    q
                } else {
                    return None;
                };
                self.exact_set(i, Op::Cast(Cast::Trunc, keep), changed)
            }
            _ => None,
        }
    }

    fn exact_call(&mut self, i: u32, ty: Ty, func: u32, args: &[V], changed: &mut bool) -> Option<V> {
        let bits = self.int_bits(ty)?;
        let all = mask(bits);
        let opcode = self.int_k(args[0])?.1;
        let (binary, tertiary) = {
            let name = self.funcs[func as usize].name.as_str();
            (name.starts_with("dx.op.binary."), name.starts_with("dx.op.tertiary."))
        };
        if binary && args.len() == 3 && (37..=40).contains(&opcode) {
            let (a, b) = (args[1], args[2]);
            let (ka, kb) = (self.int_k(a).map(|k| k.1), self.int_k(b).map(|k| k.1));
            if let (Some(x), Some(y)) = (ka, kb) {
                let (sx, sy) = (signed(bits, x), signed(bits, y));
                let r = match opcode {
                    37 => sx.max(sy) as u64,
                    38 => sx.min(sy) as u64,
                    39 => x.max(y),
                    _ => x.min(y),
                };
                return Some(self.k(ty, bits, r));
            }
            if a == b {
                return Some(a);
            }
            match opcode {
                // UMin: of 0, 0; of all ones, the other; of an inner UMin by a constant, the
                // smaller constant.
                40 => {
                    if kb == Some(0) || ka == Some(all) {
                        return Some(b);
                    }
                    if ka == Some(0) || kb == Some(all) {
                        return Some(a);
                    }
                    if let Some((val, k2)) = self.exact_split(a, b)
                        && let V::Inst(vi) = val
                        && let Op::Call(f2, inner) = &self.insts[vi as usize].op
                        && *f2 == func
                        && inner.len() == 3
                        && self.int_k(inner[0]).is_some_and(|k| k.1 == 40)
                        && let Some((x, k1)) = self.exact_split(inner[1], inner[2])
                    {
                        if k1 <= k2 {
                            return Some(val);
                        }
                        let km = self.k(ty, bits, k2);
                        return self.exact_set(i, Op::Call(func, vec![args[0], x, km]), changed);
                    }
                }
                // UMax: of 0, the other; of all ones, all ones.
                39 => {
                    if kb == Some(0) || ka == Some(all) {
                        return Some(a);
                    }
                    if ka == Some(0) || kb == Some(all) {
                        return Some(b);
                    }
                }
                _ => {}
            }
            // Two values in one order (for [`REUSE`]).
            if let (V::Inst(_), V::Inst(_)) = (a, b)
                && b < a
            {
                return self.exact_set(i, Op::Call(func, vec![args[0], b, a]), changed);
            }
            return None;
        }
        // Ubfe(width, offset, value) of constants.
        if tertiary && opcode == 52 && bits == 32 && args.len() == 4 {
            let w = self.int_k(args[1])?.1 & 31;
            if w == 0 {
                return Some(self.k(ty, 32, 0));
            }
            let off = self.int_k(args[2])?.1 & 31;
            let val = self.int_k(args[3])?.1;
            return Some(self.k(ty, 32, (val >> off) & ((1u64 << w) - 1)));
        }
        None
    }

    /// What kind of instruction `i` is for merging.
    pub(super) fn class(&self, effects: &[Effect], i: u32) -> Effect {
        match &self.insts[i as usize].op {
            Op::Bin(..)
            | Op::Cast(..)
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..)
            | Op::Gep(..) => Effect::Pure,
            Op::Load(p) => {
                // A constant table reads the same whatever is stored.
                let base = match *p {
                    V::Inst(g) => match &self.insts[g as usize].op {
                        Op::Gep(_, base, _) => *base,
                        _ => *p,
                    },
                    _ => *p,
                };
                match base {
                    V::Global(g) if self.globals[g as usize].init.is_some() => Effect::Pure,
                    _ => Effect::Reads,
                }
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => Effect::Writes,
            Op::Phi(_) => Effect::Lanes,
            Op::Call(f, _) => effects[*f as usize],
        }
    }

    /// Whether the program holds a store to a buffer or an atomic (texture
    /// stores change no buffer).
    fn stores_to_buffers(&self) -> bool {
        let is_store: Vec<bool> = self
            .funcs
            .iter()
            .map(|f| {
                let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
                name.starts_with("bufferStore")
                    || name.starts_with("rawBufferStore")
                    || name.starts_with("atomic")
            })
            .collect();
        if !is_store.iter().any(|&s| s) {
            return false;
        }
        self.blocks.iter().flat_map(|blk| &blk.body).any(|&i| {
            matches!(self.insts[i as usize].op, Op::Call(f, _) if is_store[f as usize])
        })
    }

    fn fixed_funcs(&self) -> FixedFuncs {
        let mut buf_load = Vec::with_capacity(self.funcs.len());
        let mut annotate = None;
        let mut binding = None;
        for (idx, f) in self.funcs.iter().enumerate() {
            let name = f.name.as_str();
            let short = name.strip_prefix("dx.op.").unwrap_or(name);
            buf_load.push(short.starts_with("rawBufferLoad") || short.starts_with("bufferLoad"));
            if name == "dx.op.annotateHandle" {
                annotate = Some(idx as u32);
            } else if name == "dx.op.createHandleFromBinding" {
                binding = Some(idx as u32);
            }
        }
        FixedFuncs { buf_load, annotate, binding }
    }

    /// [`FIXED`]: whether `i` reads a buffer the program cannot change:
    /// any buffer read where the program stores to none (`every`), else a
    /// read of one of the host's own tables, which no view of the title's
    /// lies in.
    fn fixed_read(&self, i: u32, every: bool, ff: &FixedFuncs) -> bool {
        let call = |v: V, expected_fn: Option<u32>| -> Option<&[V]> {
            let target = expected_fn?;
            let V::Inst(a) = v else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            (*f == target).then_some(&args[..])
        };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        if !ff.buf_load[*f as usize] {
            return false;
        }
        if every {
            return true;
        }
        // The handle's binding: (first, last, space, class), class 0 an SRV.
        let binding = || -> Option<bool> {
            let annotated = call(*args.get(1)?, ff.annotate)?;
            let made = call(*annotated.get(1)?, ff.binding)?;
            let V::Const(bind) = *made.get(1)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
                return None;
            };
            let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
                Const::Int(x) => Some(x as u64 & 0xffff_ffff),
                _ => None,
            };
            let tables = [SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES].map(u64::from);
            Some(tables.contains(&field(0)?) && field(2)? == u64::from(ROOT_CBV_SPACE) && field(3)? == 0)
        };
        binding().unwrap_or(false)
    }

    /// [`FOLD`], [`REUSE`], [`FACTS`], [`LOADS`] and [`FIXED`]: one walk over the
    /// dominator tree. Returns whether anything changed.
    /// [`FOLD_MORE`]: `(x op k1) op k2` made `x op (k1 op k2)` in place for
    /// a wrapping add, and, or, xor (either side constant), and two logical
    /// shifts of the same way one shift (0 for the width or more). Returns a
    /// value for `i` only where the shifts leave none of `x`.
    #[allow(clippy::too_many_arguments)]
    fn gather_constants(
        &mut self,
        i: u32,
        op: Bin,
        a: V,
        b: V,
        ka: Option<u64>,
        kb: Option<u64>,
        bits: u32,
        changed: &mut bool,
    ) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        let all = mask(bits);
        let (var, k2) = match (ka, kb) {
            (None, Some(k2)) => (a, k2),
            (Some(k2), None) if !matches!(op, Bin::Shl | Bin::LShr) => (b, k2),
            _ => return None,
        };
        let V::Inst(j) = var else { return None };
        let Op::Bin(inner, x, y) = self.insts[j as usize].op else { return None };
        if inner != op || self.int_bits(self.insts[j as usize].ty) != Some(bits) {
            return None;
        }
        let (base, k1) = match (self.int_k(x), self.int_k(y)) {
            (None, Some((_, k1))) => (x, k1),
            (Some((_, k1)), None) if !matches!(op, Bin::Shl | Bin::LShr) => (y, k1),
            _ => return None,
        };
        let k = match op {
            Bin::Add => k1.wrapping_add(k2) & all,
            Bin::And => k1 & k2,
            Bin::Or => k1 | k2,
            Bin::Xor => k1 ^ k2,
            Bin::Shl | Bin::LShr => {
                let total = k1.saturating_add(k2);
                if total >= u64::from(bits) {
                    return Some(self.k(ty, bits, 0));
                }
                total
            }
            _ => return None,
        };
        let k = self.k(ty, bits, k);
        self.insts[i as usize].op = Op::Bin(op, base, k);
        *changed = true;
        None
    }

    /// [`LICM`]: in each loop (a header that a block it dominates branches
    /// back to) with one block outside that enters it, by a plain branch,
    /// the arithmetic made of values from outside the loop is moved to the
    /// end of that block. Inner loops first. Returns whether any moved.
    fn hoist_loop_invariants(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let effects = self.effects();
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        for &b in &tree.order {
            for &c in &tree.children[b] {
                idom[c] = b;
            }
        }
        let dominates = |a: usize, mut b: usize| {
            if idom[a] == usize::MAX || idom[b] == usize::MAX {
                return false;
            }
            loop {
                if b == a {
                    return true;
                }
                if b == 0 {
                    return false;
                }
                b = idom[b];
            }
        };
        let mut latches_of: Vec<(usize, Vec<usize>)> = Vec::new();
        for &latch in &tree.order {
            for &header in successors(self.blocks[latch].term).iter() {
                if dominates(header, latch) {
                    match latches_of.iter_mut().find(|(h, _)| *h == header) {
                        Some((_, l)) => l.push(latch),
                        None => latches_of.push((header, vec![latch])),
                    }
                }
            }
        }
        // (blocks in dominator order, which are in the loop, the block that enters it)
        let mut loops: Vec<(Vec<usize>, Vec<bool>, usize)> = Vec::new();
        for (header, latches) in latches_of {
            let mut in_loop = vec![false; n];
            in_loop[header] = true;
            let mut stack = Vec::new();
            for latch in latches {
                if !in_loop[latch] {
                    in_loop[latch] = true;
                    stack.push(latch);
                }
            }
            while let Some(b) = stack.pop() {
                for &p in &tree.preds[b] {
                    if !in_loop[p] {
                        in_loop[p] = true;
                        stack.push(p);
                    }
                }
            }
            let mut outside = tree.preds[header].iter().copied().filter(|&p| !in_loop[p]);
            let (Some(pre), None) = (outside.next(), outside.next()) else { continue };
            if !matches!(self.blocks[pre].term, Some(Term::Br(h)) if h == header) {
                continue;
            }
            let blocks: Vec<usize> = tree.order.iter().copied().filter(|&b| in_loop[b]).collect();
            loops.push((blocks, in_loop, pre));
        }
        loops.sort_by_key(|(blocks, _, _)| (blocks.len(), blocks[0]));
        let mut block_of = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                block_of[i as usize] = b;
            }
        }
        let movable = |m: &Self, i: u32| match &m.insts[i as usize].op {
            Op::Bin(Bin::UDiv | Bin::SDiv | Bin::URem, ..) | Op::Load(_) => false,
            Op::Call(f, _) => m.funcs[*f as usize].attr == Some(Attr::ReadNone),
            _ => m.class(&effects, i) == Effect::Pure,
        };
        let mut moved = false;
        for (blocks, in_loop, pre) in &loops {
            let mut again = true;
            while again {
                again = false;
                for &b in blocks {
                    let body = std::mem::take(&mut self.blocks[b].body);
                    let mut kept = Vec::with_capacity(body.len());
                    for i in body {
                        let mut outside = movable(self, i);
                        if outside {
                            for_each_operand(&self.insts[i as usize].op, |v| {
                                if let V::Inst(d) = v
                                    && block_of.get(d as usize).is_none_or(|&db| db == usize::MAX || in_loop[db])
                                {
                                    outside = false;
                                }
                            });
                        }
                        if outside {
                            self.blocks[*pre].body.push(i);
                            block_of[i as usize] = *pre;
                            again = true;
                            moved = true;
                        } else {
                            kept.push(i);
                        }
                    }
                    self.blocks[b].body = kept;
                }
            }
        }
        moved
    }

    /// [`TABLES_UP`]: the host-table reads made the same way in blocks of
    /// which none is above the others, made once at the end of the lowest
    /// block above them all (with the arithmetic that makes their place).
    /// `met`: only where every path on meets one of them ([`TABLES_MET`]).
    /// Returns whether any moved.
    fn hoist_table_reads(&mut self, met: bool) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let effects = self.effects();
        let ff = self.fixed_funcs();
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        let mut idom = vec![usize::MAX; n];
        let mut depth = vec![0usize; n];
        idom[0] = 0;
        for &b in &tree.order {
            for &c in &tree.children[b] {
                idom[c] = b;
                depth[c] = depth[b] + 1;
            }
        }
        let dominates = |a: usize, mut b: usize| {
            if idom[a] == usize::MAX || idom[b] == usize::MAX {
                return false;
            }
            loop {
                if b == a {
                    return true;
                }
                if b == 0 {
                    return false;
                }
                b = idom[b];
            }
        };
        let above_both = |mut a: usize, mut b: usize| {
            while a != b {
                if depth[a] >= depth[b] {
                    a = idom[a];
                } else {
                    b = idom[b];
                }
            }
            a
        };
        let mut block_of = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                block_of[i as usize] = b;
            }
        }
        let table_read = |m: &Self, i: u32| m.class(&effects, i) == Effect::Reads && m.fixed_read(i, false, &ff);
        // What may move: arithmetic without division (as [`LICM`]'s) and the host-table reads.
        let movable = |m: &Self, i: u32| match &m.insts[i as usize].op {
            Op::Bin(Bin::UDiv | Bin::SDiv | Bin::URem, ..) | Op::Load(_) | Op::Phi(_) => false,
            Op::Call(f, _) => m.funcs[*f as usize].attr == Some(Attr::ReadNone) || table_read(m, i),
            _ => m.class(&effects, i) == Effect::Pure,
        };
        // How a value is made, by number: an instruction that may move by its
        // operation and how its operands are made; anything else by itself.
        let mut made: Vec<u32> = vec![u32::MAX; self.insts.len()];
        let mut names: FxHashMap<String, u32> = FxHashMap::default();
        let mut how = |m: &Self, made: &mut Vec<u32>, root: u32| -> u32 {
            let mut stack = vec![root];
            while let Some(&i) = stack.last() {
                if made[i as usize] != u32::MAX {
                    stack.pop();
                    continue;
                }
                let inst = &m.insts[i as usize];
                if !movable(m, i) {
                    let k = names.len() as u32;
                    made[i as usize] = *names.entry(format!("i{i}")).or_insert(k);
                    stack.pop();
                    continue;
                }
                let mut ready = true;
                for_each_operand(&inst.op, |v| {
                    if let V::Inst(d) = v
                        && made[d as usize] == u32::MAX
                    {
                        ready = false;
                        stack.push(d);
                    }
                });
                if !ready {
                    continue;
                }
                let mut op = inst.op.clone();
                map_operands(&mut op, |v| match v {
                    V::Inst(d) => V::Global(u32::MAX - made[d as usize]),
                    other => other,
                });
                let k = names.len() as u32;
                made[i as usize] = *names.entry(format!("{:?}|{:?}", inst.ty, op)).or_insert(k);
                stack.pop();
            }
            made[root as usize]
        };
        // Whether a path from `from` ends the program without meeting `stops`.
        let anywhere_but = |m: &Self, from: usize, stops: &[usize]| {
            let mut seen = vec![false; m.blocks.len()];
            let mut stack = vec![from];
            seen[from] = true;
            while let Some(b) = stack.pop() {
                let next = successors(m.blocks[b].term);
                if next.is_empty() {
                    return true;
                }
                for &s in next.iter() {
                    if !seen[s] && !stops.contains(&s) {
                        seen[s] = true;
                        stack.push(s);
                    }
                }
            }
            false
        };
        let mut groups: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        let mut keys: Vec<u32> = Vec::new();
        for &b in &tree.order {
            if b == 0 {
                continue;
            }
            for &i in &self.blocks[b].body {
                if table_read(self, i) {
                    let k = how(self, &mut made, i);
                    groups.entry(k).or_insert_with(|| {
                        keys.push(k);
                        Vec::new()
                    });
                    groups.get_mut(&k).expect("group").push(i);
                }
            }
        }
        let mut moved = false;
        for k in keys {
            let reads = &groups[&k];
            if reads.len() < 2 {
                continue;
            }
            let blocks: Vec<usize> = reads.iter().map(|&r| block_of[r as usize]).collect();
            let to = blocks[1..].iter().fold(blocks[0], |a, &b| above_both(a, b));
            if blocks.contains(&to) {
                continue;
            }
            // Only where every path on from `to` meets one of the reads
            // before the program ends: no path runs a read it did not.
            if met && anywhere_but(self, to, &blocks) {
                continue;
            }
            // The first read and what makes its place, down from the block `to`.
            let mut chain = Vec::new();
            let mut feasible = true;
            let mut stack = vec![(reads[0], false)];
            let mut visited: FxHashMap<u32, ()> = FxHashMap::default();
            while let Some((i, done)) = stack.pop() {
                if done {
                    chain.push(i);
                    continue;
                }
                if visited.insert(i, ()).is_some() {
                    continue;
                }
                let bi = block_of[i as usize];
                if bi == usize::MAX || dominates(bi, to) {
                    continue;
                }
                if !movable(self, i) {
                    feasible = false;
                    break;
                }
                stack.push((i, true));
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(d) = v {
                        stack.push((d, false));
                    }
                });
            }
            if !feasible {
                continue;
            }
            for i in chain {
                let bi = block_of[i as usize];
                self.blocks[bi].body.retain(|&x| x != i);
                self.blocks[to].body.push(i);
                block_of[i as usize] = to;
            }
            moved = true;
        }
        moved
    }

    fn merge(&mut self, passes: u32) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let effects = self.effects();
        let tree = self.dominator_tree();
        let fixed = (passes & FIXED != 0).then(|| (!self.stores_to_buffers(), self.fixed_funcs()));
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;
        // Joins of one value: until none is left (one gone can leave
        // another with one value).
        if passes & FOLD != 0 {
            let mut again = true;
            while again {
                again = false;
                for &b in &tree.order {
                    for &p in &self.blocks[b].phis {
                        if repl[p as usize].is_some() {
                            continue;
                        }
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            continue;
                        };
                        let mut one = None;
                        let mut same = true;
                        for &(v, _) in incoming {
                            let v = resolve(&repl, v);
                            if v == V::Inst(p) {
                                continue;
                            }
                            match one {
                                None => one = Some(v),
                                Some(o) if o == v => {}
                                Some(_) => same = false,
                            }
                        }
                        if let (true, Some(v)) = (same, one) {
                            repl[p as usize] = Some(v);
                            again = true;
                            changed = true;
                        }
                    }
                }
            }
        }
        // The values every path to the block being walked has computed
        // (those of the blocks above it in the tree, and its own so far).
        let mut known = InstSet::default();
        let mut known_undo: Vec<(u64, u32)> = Vec::new();
        // The reads of the block being walked since its last store.
        let mut read = InstSet::default();
        let mut facts = Facts::new(self.insts.len());
        let mut joins: FxHashMap<Vec<(usize, V)>, V> = FxHashMap::default();
        let (yes, no) = (self.bool(true), self.bool(false));
        enum Step {
            Enter(usize),
            Leave(usize, usize, usize),
        }
        let mut steps = vec![Step::Enter(0)];
        while let Some(step) = steps.pop() {
            let b = match step {
                Step::Enter(b) => b,
                Step::Leave(known_mark, bits_mark, cmp_mark) => {
                    for (hash, idx) in known_undo.drain(known_mark..) {
                        known.remove(hash, idx);
                    }
                    for idx in facts.bits_undo.drain(bits_mark..) {
                        facts.bits[idx as usize] = 0;
                    }
                    for k in facts.compares_undo.drain(cmp_mark..) {
                        facts.compares.remove(&k);
                    }
                    continue;
                }
            };
            let known_mark = known_undo.len();
            let bits_mark = facts.bits_undo.len();
            let cmp_mark = facts.compares_undo.len();
            // Reached from one block alone, by one side of its branch: the
            // condition is that side's, here and in every block below.
            if passes & FACTS != 0
                && let [p] = tree.preds[b][..]
                && let Some(Term::CondBr(c, t, f)) = self.blocks[p].term
                && t != f
            {
                self.learn(resolve(&repl, c), b == t, &mut facts, 8);
            }
            let has_bits = !facts.bits_undo.is_empty();
            let known_bit = |facts_bits: &[u8], v: V| match v {
                V::Inst(idx) => match facts_bits[idx as usize] {
                    2 => yes,
                    1 => no,
                    _ => v,
                },
                _ => v,
            };
            read.clear();
            // Two joins of the same values from the same blocks are one.
            if passes & REUSE != 0 && self.blocks[b].phis.len() > 1 {
                joins.clear();
                for &p in &self.blocks[b].phis {
                    if repl[p as usize].is_some() {
                        continue;
                    }
                    let ty = self.insts[p as usize].ty;
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        continue;
                    };
                    let mut key: Vec<(usize, V)> = Vec::with_capacity(incoming.len() + 1);
                    for &(v, from) in incoming {
                        key.push((from, resolve(&repl, v)));
                    }
                    key.sort_unstable();
                    // The type too: an undefined value of one type is not
                    // that of another.
                    key.push((ty.0 as usize, V::Global(u32::MAX)));
                    match joins.get(&key) {
                        Some(&first) => {
                            repl[p as usize] = Some(first);
                            changed = true;
                        }
                        None => {
                            joins.insert(key, V::Inst(p));
                        }
                    }
                }
            }
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut kept = Vec::with_capacity(body.len());
            for i in body {
                map_operands(&mut self.insts[i as usize].op, |v| {
                    let v = resolve(&repl, v);
                    if !has_bits {
                        return v;
                    }
                    let bit = known_bit(&facts.bits, v);
                    changed |= bit != v;
                    bit
                });
                if !facts.compares.is_empty()
                    && let Op::Cmp(p, x, y) = self.insts[i as usize].op
                    && let Some(&holds) = facts.compares.get(&(p, x, y))
                {
                    repl[i as usize] = Some(if holds { yes } else { no });
                    changed = true;
                    continue;
                }
                if passes & FOLD != 0
                    && let Some(v) = self.simplify(i, passes & FOLD_MORE != 0, &mut changed).or_else(|| {
                        if passes & EXACT != 0 { self.simplify_exact(i, &mut changed) } else { None }
                    })
                {
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                let class = self.class(&effects, i);
                let unchanging = match class {
                    Effect::Pure => passes & REUSE != 0,
                    Effect::Reads => fixed
                        .as_ref()
                        .is_some_and(|(every, ff)| self.fixed_read(i, *every, ff)),
                    _ => false,
                };
                if unchanging {
                    match known.get_or_insert(&self.insts, &self.types, i) {
                        Lookup::Hit(first) => {
                            repl[i as usize] = Some(first);
                            changed = true;
                            continue;
                        }
                        Lookup::Inserted(hash) => known_undo.push((hash, i)),
                        Lookup::Unkeyable => {}
                    }
                }
                // Reads of memory, and wave operations (the same lanes run
                // the whole block): the block's own earlier one.
                if passes & LOADS != 0
                    && matches!(class, Effect::Reads | Effect::Lanes)
                    && let Lookup::Hit(first) = read.get_or_insert(&self.insts, &self.types, i)
                {
                    repl[i as usize] = Some(first);
                    changed = true;
                    continue;
                }
                if class == Effect::Writes {
                    read.clear();
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
            if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                let c = resolve(&repl, c);
                let c = if has_bits { known_bit(&facts.bits, c) } else { c };
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
            }
            steps.push(Step::Leave(known_mark, bits_mark, cmp_mark));
            for &c in tree.children[b].iter().rev() {
                steps.push(Step::Enter(c));
            }
        }
        if !changed {
            return false;
        }
        // Everything that read a replaced value reads its replacement
        // (joins read values from blocks walked after them).
        for blk in &mut self.blocks {
            blk.phis.retain(|&p| repl[p as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }

    /// [`FOLD`]: a branch on a constant goes one way. The side not taken
    /// loses the branching block's values at its joins, and so do the joins
    /// of blocks that nothing reaches any more. Returns whether a branch
    /// changed.
    fn prune(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(c, t, f)) = self.blocks[b].term else {
                continue;
            };
            // Both sides one block: two edges into it, left as they are.
            if t == f {
                continue;
            }
            let Some((_, k)) = self.int_k(c) else {
                continue;
            };
            let (taken, not) = if k != 0 { (t, f) } else { (f, t) };
            self.blocks[b].term = Some(Term::Br(taken));
            changed = true;
            for n in 0..self.blocks[not].phis.len() {
                let p = self.blocks[not].phis[n];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    incoming.retain(|&(_, from)| from != b);
                }
            }
        }
        if !changed {
            return false;
        }
        let reached = self.reached();
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for (_, blk) in blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &p in &blk.phis {
                if let Op::Phi(incoming) = &mut insts[p as usize].op {
                    incoming.retain(|&(_, from)| reached[from]);
                }
            }
        }
        true
    }

    /// Whether instruction `i` must stay whatever reads it.
    fn has_effect(&self, effects: &[Effect], i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
            Op::Call(f, _) => effects[*f as usize] == Effect::Writes,
            _ => false,
        }
    }

    /// [`DEAD`]: keeps the instructions with an effect, the branch
    /// conditions, and what they read, transitively; the rest leave their
    /// blocks. Blocks no branch reaches are emptied (they are not written).
    fn drop_dead(&mut self) {
        let effects = self.effects();
        let reached = self.reached();
        let mut live = vec![false; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        let mark = |live: &mut [bool], work: &mut Vec<u32>, v: V| {
            if let V::Inst(i) = v
                && !live[i as usize]
            {
                live[i as usize] = true;
                work.push(i);
            }
        };
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if self.has_effect(&effects, i) {
                    mark(&mut live, &mut work, V::Inst(i));
                }
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                mark(&mut live, &mut work, c);
            }
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                mark(&mut live, &mut work, v)
            });
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if reached[b] {
                blk.body.retain(|&i| live[i as usize]);
                blk.phis.retain(|&i| live[i as usize]);
            } else {
                blk.body.clear();
                blk.phis.clear();
            }
        }
        self.drop_unused_functions();
        self.drop_unused_tables();
    }

    /// See [`Usage`]: over the blocks reached from the entry.
    pub(crate) fn usage(&self) -> Usage {
        let mut u = Usage::default();
        let reached = self.reached();
        let wide = |ty: Ty| self.types[ty.0 as usize] == TypeDef::Int(64);
        let mut call_kind = Vec::with_capacity(self.funcs.len());
        let mut annotate_id = None;
        for (idx, f) in self.funcs.iter().enumerate() {
            let full = f.name.as_str();
            if full == "dx.op.annotateHandle" {
                annotate_id = Some(idx as u32);
            }
            let name = full.strip_prefix("dx.op.").unwrap_or(full);
            let kind = if name.starts_with("wave") || name.starts_with("quad") {
                UsageCall::Wave
            } else if name == "createHandleFromHeap" {
                UsageCall::Heap
            } else if name.starts_with("atomic") && name.ends_with(".i64") {
                UsageCall::Atomic64
            } else if name.starts_with("textureLoad") || name.starts_with("bufferLoad") {
                UsageCall::TypedLoad
            } else {
                UsageCall::Other
            };
            call_kind.push(kind);
        }
        // The first field of a handle's annotation: its kind, with the UAV
        // bit; the second: the component type and count.
        let annotation = |h: V| -> Option<(i64, i64)> {
            let target = annotate_id?;
            let V::Inst(a) = h else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            if *f != target {
                return None;
            }
            let V::Const(props) = *args.get(2)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[props as usize].1 else {
                return None;
            };
            match (
                &self.consts[fields[0] as usize].1,
                &self.consts[fields[1] as usize].1,
            ) {
                (Const::Int(kind), Const::Int(components)) => Some((*kind, *components)),
                _ => None,
            }
        };
        for (_, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &i in blk.phis.iter().chain(&blk.body) {
                let inst = &self.insts[i as usize];
                u.int64 |= wide(inst.ty);
                for_each_operand(&inst.op, |v| u.int64 |= wide(self.type_of(v)));
                let Op::Call(f, args) = &inst.op else {
                    continue;
                };
                match call_kind[*f as usize] {
                    UsageCall::Wave => u.wave_ops = true,
                    UsageCall::Heap => match args.get(2).and_then(|&s| self.int_k(s)) {
                        Some((_, 0)) => u.heap_views = true,
                        _ => u.heap_samplers = true,
                    },
                    UsageCall::Atomic64 => u.atomic64 = true,
                    UsageCall::TypedLoad => {
                        u.typed_uav_loads |= args.get(1).and_then(|&h| annotation(h)).is_none_or(
                            |(kind, components)| kind & 0x1000 != 0 && components >> 8 & 0xff > 1,
                        );
                    }
                    UsageCall::Other => {
                        if Some(*f) == annotate_id {
                            u.rovs |= annotation(V::Inst(i)).is_some_and(|(kind, _)| kind & 0x2000 != 0);
                        }
                    }
                }
            }
        }
        u
    }

    /// A constant table no remaining load reads leaves the module (the
    /// validator refuses an internal declaration nothing uses). Shared
    /// memory stays declared whether it is read or not.
    fn drop_unused_tables(&mut self) {
        let mut used: Vec<bool> = self.globals.iter().map(|g| g.init.is_none()).collect();
        if used.iter().all(|&u| u) {
            return;
        }
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Global(g) = v {
                        used[g as usize] = true;
                    }
                });
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Global(g)) = md {
                used[*g as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.globals.retain(|_| {
            old += 1;
            used[old - 1]
        });
        let renumber = |v: V| match v {
            V::Global(g) if used[g as usize] => V::Global(new[g as usize]),
            v => v,
        };
        for inst in &mut self.insts {
            map_operands(&mut inst.op, renumber);
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, v) = md {
                *v = renumber(*v);
            }
        }
    }

    /// Declarations no remaining call names leave the module (the validator
    /// refuses an external function nothing uses); the others keep their
    /// order, so `main` stays function 0.
    fn drop_unused_functions(&mut self) {
        let mut used: Vec<bool> = self.funcs.iter().map(|f| f.body).collect();
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                if let Op::Call(f, _) = self.insts[i as usize].op {
                    used[f as usize] = true;
                }
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                used[*f as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.funcs.retain(|_| {
            old += 1;
            used[old - 1]
        });
        self.func_ids = self
            .funcs
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.clone(), i as u32))
            .collect();
        // Instructions that left their block keep a stale number: nothing
        // reads them again.
        for inst in &mut self.insts {
            if let Op::Call(f, _) = &mut inst.op
                && used[*f as usize]
            {
                *f = new[*f as usize];
            }
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                *f = new[*f as usize];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    enum RefKey {
        Bin(u8, V, V),
        Cast(u8, Ty, V),
        Cmp(u8, V, V),
        Select(V, V, V),
        Extract(V, u32),
        Call(u32, Vec<V>),
        Gep(Ty, V, Vec<V>),
        Load(V),
    }

    fn ref_key(insts: &[Inst], types: &[TypeDef], i: u32) -> Option<RefKey> {
        let inst = &insts[i as usize];
        Some(match &inst.op {
            Op::Bin(op, a, b) => {
                let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                    && matches!(types[inst.ty.0 as usize], TypeDef::Int(_));
                let (a, b) = if commutes && b < a { (*b, *a) } else { (*a, *b) };
                RefKey::Bin(*op as u8, a, b)
            }
            Op::Cast(op, v) => RefKey::Cast(*op as u8, inst.ty, *v),
            Op::Cmp(p, a, b) => RefKey::Cmp(*p, *a, *b),
            Op::Select(c, t, f) => RefKey::Select(*c, *t, *f),
            Op::Extract(a, n) => RefKey::Extract(*a, *n),
            Op::Call(f, args) => RefKey::Call(*f, args.clone()),
            Op::Gep(ty, p, idx) => RefKey::Gep(*ty, *p, idx.clone()),
            Op::Load(p) => RefKey::Load(*p),
            _ => return None,
        })
    }

    #[test]
    fn inst_set_backward_shift_matches_hashmap_across_stress_ops() {
        let types = vec![TypeDef::Int(32), TypeDef::Float, TypeDef::Int(1)];
        let (i32t, f32t, i1t) = (Ty(0), Ty(1), Ty(2));

        // Build a diverse pool of instructions covering all 8 keyable Op variants
        // (including commutative int vs non-commutative float Bin, duplicate Calls/Geps)
        // plus unkeyable Phi/Store.
        let mut insts = Vec::new();
        let vals = [V::Const(0), V::Const(1), V::Const(2), V::Const(3), V::Const(4), V::Const(5)];
        for round in 0..3 {
            for &a in &vals {
                for &b in &vals {
                    // Commutative int Add (reversed on round 1 -> must collide!)
                    let (x, y) = if round == 1 { (b, a) } else { (a, b) };
                    insts.push(Inst { ty: i32t, op: Op::Bin(Bin::Add, x, y) });
                    // Non-commutative float Add (reversed -> must NOT collide when a != b!)
                    insts.push(Inst { ty: f32t, op: Op::Bin(Bin::Add, x, y) });
                    // Non-commutative int Sub
                    insts.push(Inst { ty: i32t, op: Op::Bin(Bin::Sub, x, y) });
                }
            }
            for k in 0..16u32 {
                insts.push(Inst { ty: f32t, op: Op::Cast(Cast::Bitcast, vals[(k % 6) as usize]) });
                insts.push(Inst { ty: i1t, op: Op::Cmp(pred::EQ, vals[(k % 6) as usize], vals[((k + 1) % 6) as usize]) });
                insts.push(Inst { ty: i32t, op: Op::Select(vals[0], vals[(k % 6) as usize], vals[((k + 2) % 6) as usize]) });
                insts.push(Inst { ty: i32t, op: Op::Extract(vals[(k % 6) as usize], k % 4) });
                insts.push(Inst { ty: i32t, op: Op::Call(k % 3, vec![vals[0], vals[(k % 6) as usize], vals[((k + 3) % 6) as usize]]) });
                insts.push(Inst { ty: i32t, op: Op::Gep(i32t, V::Global(0), vec![vals[0], vals[(k % 6) as usize]]) });
                insts.push(Inst { ty: i32t, op: Op::Load(vals[(k % 6) as usize]) });
            }
            insts.push(Inst { ty: i32t, op: Op::Phi(vec![(vals[0], 0)]) });
            insts.push(Inst { ty: i32t, op: Op::Store(vals[0], vals[1]) });
        }

        let mut set = InstSet::default();
        let mut ref_map: HashMap<RefKey, V> = HashMap::new();
        let mut active: Vec<(u64, u32, RefKey)> = Vec::new();
        let mut rng = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        for step in 0..2_000 {
            let action = next() % 10;
            if action == 0 && !active.is_empty() && step % 37 == 0 {
                set.clear();
                ref_map.clear();
                active.clear();
                assert_eq!(set.len, 0);
            } else if action < 4 && !active.is_empty() {
                // Remove from arbitrary position to exercise backward-shift across wrap boundaries.
                let pos = (next() as usize) % active.len();
                let (hash, idx, key) = active.swap_remove(pos);
                set.remove(hash, idx);
                let removed = ref_map.remove(&key);
                assert_eq!(removed, Some(V::Inst(idx)));
                assert_eq!(set.len, ref_map.len());
            } else {
                let idx = (next() as usize % insts.len()) as u32;
                let rk = ref_key(&insts, &types, idx);
                match (set.get_or_insert(&insts, &types, idx), rk) {
                    (Lookup::Unkeyable, None) => {}
                    (Lookup::Hit(got), Some(key)) => {
                        assert_eq!(ref_map.get(&key).copied(), Some(got));
                    }
                    (Lookup::Inserted(hash), Some(key)) => {
                        assert!(ref_map.insert(key.clone(), V::Inst(idx)).is_none());
                        active.push((hash, idx, key));
                    }
                    other => panic!("InstSet/HashMap divergence at step {step}: {other:?}"),
                }
                assert_eq!(set.len, ref_map.len());
            }
        }
        // Drain everything in reverse (LIFO dominator-tree pattern).
        while let Some((hash, idx, key)) = active.pop() {
            set.remove(hash, idx);
            assert_eq!(ref_map.remove(&key), Some(V::Inst(idx)));
        }
        assert_eq!(set.len, 0);
        assert!(ref_map.is_empty());
    }

    pub(super) fn build_random_module(seed: u64) -> Module {
        let mut rng = seed ^ 0x517c_c1b7_2722_0a95;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i8t = m.int(8);
        let i32t = m.int(32);
        let f32t = m.float();
        let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let ptr_i8 = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![ptr_i8]);
        let res_ret = m.named_struct("dx.types.ResRet.i32", vec![i32t, i32t, i32t, i32t, i32t]);

        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let f_bind_ty = m.func_ty(handle_ty, vec![i32t, bind_ty, i32t, i1t]);
        m.ptr(f_bind_ty);
        let f_bind = m.function("dx.op.createHandleFromBinding", f_bind_ty, Some(Attr::ReadNone), false);

        let f_ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        m.ptr(f_ann_ty);
        let f_ann = m.function("dx.op.annotateHandle", f_ann_ty, Some(Attr::ReadNone), false);

        let f_load_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        m.ptr(f_load_ty);
        let f_load = m.function("dx.op.rawBufferLoad.i32", f_load_ty, Some(Attr::ReadOnly), false);

        let f_store_ty = m.func_ty(void, vec![i32t, handle_ty, i32t, i32t, i32t, i32t, i32t, i32t, i8t, i32t]);
        m.ptr(f_store_ty);
        let f_store = m.function("dx.op.rawBufferStore.i32", f_store_ty, Some(Attr::NoUnwind), false);

        let f_bin_ty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
        m.ptr(f_bin_ty);
        let f_bin = m.function("dx.op.binary.i32", f_bin_ty, Some(Attr::ReadNone), false);

        let f_wave_ty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(f_wave_ty);
        let f_wave = m.function("dx.op.waveReadLaneFirst.i32", f_wave_ty, Some(Attr::ReadOnly), false);

        // Unused function + unused constant table to exercise DEAD cleanup.
        let f_dead_ty = m.func_ty(i32t, vec![i32t]);
        m.ptr(f_dead_ty);
        let _f_dead = m.function("dx.op.unusedHelper", f_dead_ty, Some(Attr::ReadNone), false);
        let arr_ty = m.array(4, i32t);
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c2 = m.i32(2);
        let c3 = m.i32(3);
        let tbl_init = m.aggregate(arr_ty, &[c0, c1, c2, c3]);
        let live_tbl = m.constant_global("live_tbl", tbl_init);
        let _dead_tbl = m.constant_global("dead_tbl", tbl_init);
        let lds = m.global("lds", arr_ty, 3);

        let b_entry = m.new_block();
        let b_then = m.new_block();
        let b_else = m.new_block();
        let b_join = m.new_block();
        let b_loop = m.new_block();
        let b_exit = m.new_block();

        let slot = m.i32(u32::from(SLOT_TABLES));
        let space = m.i32(ROOT_CBV_SPACE);
        let srv_cls = m.i8(0);
        let uav_cls = m.i8(1);
        let bind_srv = m.aggregate(bind_ty, &[slot, slot, space, srv_cls]);
        let bind_uav = m.aggregate(bind_ty, &[c1, c1, space, uav_cls]);
        let c11 = m.i32(11);
        let c16 = m.i32(16);
        let op_bind = m.i32(217);
        let op_ann = m.i32(216);
        let op_load = m.i32(139);
        let op_store = m.i32(140);
        let op_bin = m.i32(40);
        let op_wave = m.i32(118);
        let b_false = m.bool(false);
        let props = m.aggregate(props_ty, &[c11, c0]);
        let h_raw = m.call(b_entry, f_bind, vec![op_bind, bind_srv, slot, b_false]);
        let h_srv = m.call(b_entry, f_ann, vec![op_ann, h_raw, props]);
        let h_uav_raw = m.call(b_entry, f_bind, vec![op_bind, bind_uav, c1, b_false]);
        let h_uav = m.call(b_entry, f_ann, vec![op_ann, h_uav_raw, props]);

        let undef = m.undef(i32t);
        let mask15 = m.i8(15);
        let four = m.i32(4);
        let mut pool: Vec<V> = vec![c0, c1, c2, c3];

        // Entry: fixed loads, ALU, branch facts (And / Cmp).
        for k in 0..8 {
            let off = m.i32(((next() % 4) as u32) * 4);
            let r = m.call(b_entry, f_load, vec![op_load, h_srv, off, undef, mask15, four]);
            let v = m.extract(b_entry, r, (k % 4) as u32);
            pool.push(v);
        }
        let cmp_a = m.cmp(b_entry, pred::IULT, pool[4], pool[5]);
        let cmp_b = m.cmp(b_entry, pred::NE, pool[6], c0);
        let cond = m.bin(b_entry, Bin::And, cmp_a, cmp_b);
        m.terminate(b_entry, Term::CondBr(cond, b_then, b_else));

        // Both branches emit redundant ALU, opposite compares, selects, casts, GEPs, loads, waves.
        let mut branch_out = [c0; 2];
        for (bi, &blk) in [b_then, b_else].iter().enumerate() {
            let mut local = pool.clone();
            for _ in 0..24 {
                let a = local[next() as usize % local.len()];
                let b = local[next() as usize % local.len()];
                let v = match next() % 8 {
                    0 => m.bin(blk, Bin::Add, a, b),
                    1 => m.bin(blk, Bin::Xor, a, b),
                    2 => m.bin(blk, Bin::And, a, b),
                    3 => {
                        let f = m.cast(blk, Cast::Bitcast, a, f32t);
                        m.cast(blk, Cast::Bitcast, f, i32t)
                    }
                    4 => {
                        let c = m.cmp(blk, pred::IUGE, pool[4], pool[5]);
                        m.select(blk, c, a, b)
                    }
                    5 => {
                        let off = m.i32(((next() % 4) as u32) * 4);
                        let r = m.call(blk, f_load, vec![op_load, h_srv, off, undef, mask15, four]);
                        m.extract(blk, r, 0)
                    }
                    6 => m.call(blk, f_bin, vec![op_bin, a, b]),
                    _ => {
                        let p = m.element(blk, live_tbl, c1);
                        m.load(blk, p)
                    }
                };
                local.push(v);
            }
            let last_v = *local.last().unwrap();
            let w1 = m.call(blk, f_wave, vec![op_wave, last_v]);
            let w2 = m.call(blk, f_wave, vec![op_wave, last_v]);
            let sum = m.bin(blk, Bin::Add, w1, w2);
            if bi == 0 && seed.is_multiple_of(2) {
                let p = m.element(blk, lds, c0);
                m.store(blk, p, sum);
            }
            branch_out[bi] = sum;
            m.terminate(blk, Term::Br(b_join));
        }

        // Duplicate phis in join block -> REUSE deduplicates them.
        let p1 = m.phi(b_join, i32t);
        let p2 = m.phi(b_join, i32t);
        m.set_phi(p1, vec![(branch_out[0], b_then), (branch_out[1], b_else)]);
        m.set_phi(p2, vec![(branch_out[1], b_else), (branch_out[0], b_then)]);
        let joined = m.bin(b_join, Bin::Add, p1, p2);
        // Constant branch on some seeds to exercise prune().
        if seed.is_multiple_of(3) {
            let always = m.bool(true);
            m.terminate(b_join, Term::CondBr(always, b_loop, b_exit));
        } else {
            m.terminate(b_join, Term::Br(b_loop));
        }

        // Loop with induction phi + invariant table read.
        let l_phi = m.phi(b_loop, i32t);
        let inv_r = m.call(b_loop, f_load, vec![op_load, h_srv, c0, undef, mask15, four]);
        let inv_v = m.extract(b_loop, inv_r, 0);
        let l_next = m.bin(b_loop, Bin::Add, l_phi, inv_v);
        let l_cmp = m.cmp(b_loop, pred::IULT, l_next, c16);
        m.set_phi(l_phi, vec![(joined, b_join), (l_next, b_loop)]);
        m.terminate(b_loop, Term::CondBr(l_cmp, b_loop, b_exit));

        let exit_phi = m.phi(b_exit, i32t);
        if seed.is_multiple_of(3) {
            m.set_phi(exit_phi, vec![(joined, b_join), (l_next, b_loop)]);
        } else {
            m.set_phi(exit_phi, vec![(l_next, b_loop)]);
        }
        m.call(
            b_exit,
            f_store,
            vec![op_store, h_uav, c0, undef, exit_phi, exit_phi, exit_phi, exit_phi, mask15, four],
        );
        m.terminate(b_exit, Term::Ret);
        m
    }

    /// A module with a source and a sink of an i32 (`dx.op.src` without
    /// effects, `dx.op.sink` with), for [`LICM`] and [`FOLD_MORE`].
    fn src_sink() -> (Module, Ty, Ty, V, V) {
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let sink_ty = m.func_ty(void, vec![i32t]);
        let src_ty = m.func_ty(i32t, vec![]);
        let sink = m.function("dx.op.sink", sink_ty, None, false);
        let src = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
        (m, i32t, void, src, sink)
    }

    fn id(v: V) -> u32 {
        let V::Inst(i) = v else { panic!("{v:?}") };
        i
    }

    /// A loop of `iv` from 1 to 10 adding `(base + 4) << 1` (invariant),
    /// `base / 8` (invariant, a division) and `iv` (not); the blocks before,
    /// of and after the loop, and those four values.
    fn invariant_loop() -> (Module, [usize; 2], [V; 4]) {
        let (mut m, i32t, void, src, sink) = src_sink();
        let V::Func(src) = src else { unreachable!() };
        let V::Func(sink) = sink else { unreachable!() };
        let (pre, hdr, exit) = (m.new_block(), m.new_block(), m.new_block());
        let base = m.push(pre, i32t, Op::Call(src, vec![]));
        let (c1, c4, c8, limit) = (m.i32(1), m.i32(4), m.i32(8), m.i32(10));
        m.terminate(pre, Term::Br(hdr));
        let iv = m.phi(hdr, i32t);
        let inv1 = m.bin(hdr, Bin::Add, base, c4);
        let inv2 = m.bin(hdr, Bin::Shl, inv1, c1);
        let div = m.bin(hdr, Bin::UDiv, base, c8);
        let sum1 = m.bin(hdr, Bin::Add, iv, inv2);
        let sum2 = m.bin(hdr, Bin::Add, sum1, div);
        m.push(hdr, void, Op::Call(sink, vec![sum2]));
        let next = m.bin(hdr, Bin::Add, iv, c1);
        m.set_phi(iv, vec![(c1, pre), (next, hdr)]);
        let cond = m.cmp(hdr, pred::IULT, next, limit);
        m.terminate(hdr, Term::CondBr(cond, hdr, exit));
        m.terminate(exit, Term::Ret);
        (m, [pre, hdr], [inv1, inv2, div, sum1])
    }

    #[test]
    fn licm_moves_invariant_arithmetic_out_and_keeps_division_and_the_rest() {
        let (mut off, [_, hdr], [inv1, ..]) = invariant_loop();
        off.optimise(DEFAULT);
        assert!(off.blocks[hdr].body.contains(&id(inv1)), "not moved without LICM");
        let (mut m, [pre, hdr], [inv1, inv2, div, sum1]) = invariant_loop();
        m.optimise(ALL);
        for v in [inv1, inv2] {
            assert!(m.blocks[pre].body.contains(&id(v)) && !m.blocks[hdr].body.contains(&id(v)));
        }
        assert!(m.blocks[hdr].body.contains(&id(div)), "a division stays in its loop");
        assert!(m.blocks[hdr].body.contains(&id(sum1)), "what the loop changes stays");
    }

    #[test]
    fn fold_more_gathers_constants_and_drops_a_select_tested_again() {
        let (mut m, i32t, _, src, sink) = src_sink();
        let V::Func(src) = src else { unreachable!() };
        let b = m.new_block();
        let x = m.push(b, i32t, Op::Call(src, vec![]));
        let (c0, c1, c4, c8, c20) = (m.i32(0), m.i32(1), m.i32(4), m.i32(8), m.i32(20));
        let a1 = m.bin(b, Bin::Add, x, c4);
        let a2 = m.bin(b, Bin::Add, a1, c8);
        let s1 = m.bin(b, Bin::Shl, x, c20);
        let s2 = m.bin(b, Bin::Shl, s1, c20);
        let xz = m.bin(b, Bin::Xor, x, x);
        let cmp0 = m.cmp(b, pred::NE, x, c0);
        let sel = m.select(b, cmp0, c1, c0);
        let cmp1 = m.cmp(b, pred::NE, sel, c0);
        let out = m.select(b, cmp1, a2, xz);
        let out = m.bin(b, Bin::Or, out, s2);
        m.call(b, sink, vec![out]);
        m.terminate(b, Term::Ret);
        m.optimise(ALL);
        for v in [a1, xz, sel, cmp1, s1, s2] {
            assert!(!m.blocks[b].body.contains(&id(v)), "{v:?} left");
        }
        let Op::Bin(Bin::Add, base, k) = m.insts[id(a2) as usize].op else { panic!() };
        assert_eq!((base, m.int_k(k).map(|k| k.1)), (x, Some(12)));
    }

    #[test]
    fn optimise_usage_and_write_are_deterministic_across_random_modules() {
        for seed in 0..50u64 {
            let mut m1 = build_random_module(seed);
            let mut m2 = build_random_module(seed);
            m1.optimise(ALL);
            m2.optimise(ALL);
            assert_eq!(m1.usage(), m2.usage());
            m1.single_latches();
            m2.single_latches();
            let b1 = m1.write();
            let b2 = m2.write();
            assert_eq!(b1, b2, "non-deterministic output on seed {seed}");
            assert!(b1.starts_with(b"BC\xC0\xDE"));
            // Unused helper function & unused constant table must be dropped.
            assert!(!m1.funcs.iter().any(|f| f.name == "dx.op.unusedHelper"));
            assert!(!m1.globals.iter().any(|g| g.name == "dead_tbl"));
        }
    }

    #[test]
    #[ignore = "release microbenchmark"]
    fn benchmark_bitcode_opt_and_write() {
        use std::hint::black_box;
        use std::time::Instant;

        // 1) Print combined digest of 50 seeded modules (for cross-branch bit-exact checks).
        let mut digest = blake3::Hasher::new();
        for seed in 0..50u64 {
            let mut m = build_random_module(seed);
            m.optimise(ALL);
            let u = m.usage();
            m.single_latches();
            let bytes = m.write();
            digest.update(&[
                u8::from(u.wave_ops),
                u8::from(u.int64),
                u8::from(u.typed_uav_loads),
                u8::from(u.heap_views),
                u8::from(u.heap_samplers),
                u8::from(u.atomic64),
            ]);
            digest.update(&(bytes.len() as u64).to_le_bytes());
            digest.update(&bytes);
        }
        println!("50-module blake3={}", digest.finalize().to_hex());

        // 2) Benchmark building + optimising + writing 2,000 complex modules.
        let t0 = Instant::now();
        let mut total_bytes = 0usize;
        for seed in 0..2_000u64 {
            let mut m = build_random_module(seed);
            m.optimise(ALL);
            let _ = black_box(m.usage());
            m.single_latches();
            total_bytes += black_box(m.write()).len();
        }
        let elapsed_mod = t0.elapsed();

        // 3) Benchmark large single-shader lowering + opt + write (200 shaders × 400 loop steps).
        let mut big_digest = blake3::Hasher::new();
        let t1 = Instant::now();
        let mut big_bytes = 0usize;
        for k in 0..200u32 {
            let mut s = crate::emit::shader::Shader::new(false);
            s.threads = Some([64, 1, 1]);
            let b = s.entry;
            let h_srv = s.root_srv_handle(0);
            let h_uav = s.root_uav_handle(1);
            let undef = s.m.undef(s.t.i32);
            let mask = s.m.i8(15);
            let four = s.m.i32(4);
            let mut acc = s.m.i32(k);
            for step in 0..400u32 {
                let off = s.m.i32((step % 32) * 4);
                let r = s.op(b, "rawBufferLoad.i32", Attr::ReadOnly, s.t.res_ret, 139, &[h_srv, off, undef, mask, four]);
                let v0 = s.m.extract(b, r, 0);
                let v1 = s.m.extract(b, r, 1);
                let m0 = s.op(b, "binary.i32", Attr::ReadNone, s.t.i32, 40, &[v0, v1]);
                let m1 = s.op(b, "binary.i32", Attr::ReadNone, s.t.i32, 40, &[v0, v1]);
                let sum = s.m.bin(b, Bin::Add, m0, m1);
                acc = s.m.bin(b, Bin::Xor, acc, sum);
            }
            let out_off = s.m.i32(0);
            s.op(b, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[h_uav, out_off, undef, acc, acc, acc, acc, mask, four]);
            s.m.terminate(b, Term::Ret);
            let dxil = black_box(s.finish());
            if k < 4 {
                big_digest.update(&dxil);
            }
            big_bytes += dxil.len();
        }
        let elapsed_big = t1.elapsed();
        println!("large-shader blake3={}", big_digest.finalize().to_hex());

        println!(
            "2000 complex modules (build+opt+usage+write): {:.2}ms ({total_bytes} bytes)",
            elapsed_mod.as_secs_f64() * 1e3
        );
        println!(
            "200 large shaders (Shader::op+opt+write+md5): {:.2}ms ({big_bytes} bytes)",
            elapsed_big.as_secs_f64() * 1e3
        );
    }
}

/// [`EXACT`]'s folds (larpcity/larp PR #272's tests, uwutaube, on this module's API).
#[cfg(test)]
mod exact_tests {
    use super::*;
    use crate::emit::shader::Shader;

    /// [`Module::simplify`] then, where it gives nothing, [`Module::simplify_exact`].
    fn fold(m: &mut Module, v: V, changed: &mut bool) -> Option<V> {
        let V::Inst(i) = v else { panic!("{v:?}") };
        m.simplify(i, false, changed).or_else(|| m.simplify_exact(i, changed))
    }

    fn op_of(m: &Module, v: V) -> Op {
        let V::Inst(i) = v else { panic!("{v:?}") };
        m.insts[i as usize].op.clone()
    }

    #[test]
    fn upper_bounds_follow_the_arithmetic() {
        const ANY: u64 = 0xFFFF_FFFF;
        let mut s = Shader::new(false);
        let (b, i32t) = (s.entry, s.t.i32);
        let x = s.m.undef(i32t);
        let k = |s: &mut Shader, v: u32| s.m.i32(v);
        let (k0, k2, k5, k255, k304) = (k(&mut s, 0), k(&mut s, 2), k(&mut s, 5), k(&mut s, 255), k(&mut s, 304));
        let low = s.m.bin(b, Bin::LShr, x, k5);
        let table = s.m.bin(b, Bin::Shl, low, k2);
        assert_eq!(s.m.upper_bound(table, 12), (ANY >> 5) << 2);
        let byte = s.m.bin(b, Bin::And, x, k255);
        let at = s.m.bin(b, Bin::Add, byte, k304);
        assert_eq!(s.m.upper_bound(at, 12), 255 + 304);
        let kmax = k(&mut s, 0x7fff_ffc0);
        let clamp = s.op(b, "binary.i32", Attr::ReadNone, i32t, 40, &[x, kmax]);
        assert_eq!(s.m.upper_bound(clamp, 12), 0x7fff_ffc0);
        let (k4, k24) = (k(&mut s, 4), k(&mut s, 24));
        let field = s.op(b, "tertiary.i32", Attr::ReadNone, i32t, 52, &[k4, k24, x]);
        assert_eq!(s.m.upper_bound(field, 12), 15);
        let tid = s.op(b, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
        let four = s.m.bin(b, Bin::Shl, tid, k2);
        assert_eq!(s.m.upper_bound(four, 12), 1023 * 4);
        let c = s.m.cmp(b, pred::IULT, x, k5);
        let pick = s.m.select(b, c, byte, k5);
        assert_eq!(s.m.upper_bound(pick, 12), 255);
        let wide = s.m.cast(b, Cast::ZExt, c, i32t);
        assert_eq!(s.m.upper_bound(wide, 12), 1);
        // (none where an operation may wrap, nor for a division by what may be zero)
        assert_eq!(s.m.upper_bound(x, 12), ANY);
        let shifted = s.m.bin(b, Bin::Shl, x, k2);
        assert_eq!(s.m.upper_bound(shifted, 12), ANY);
        let twice = s.m.bin(b, Bin::Add, clamp, kmax);
        assert_eq!(s.m.upper_bound(twice, 12), 2 * 0x7fff_ffc0);
        let past = s.m.bin(b, Bin::Add, clamp, x);
        assert_eq!(s.m.upper_bound(past, 12), ANY);
        let less = s.m.bin(b, Bin::Sub, byte, k5);
        assert_eq!(s.m.upper_bound(less, 12), ANY);
        let by_x = s.m.bin(b, Bin::UDiv, byte, x);
        assert_eq!(s.m.upper_bound(by_x, 12), ANY, "x may be 0: D3D gives all ones");
        let by_zero = s.m.bin(b, Bin::UDiv, byte, k0);
        assert_eq!(s.m.upper_bound(by_zero, 12), ANY);
        let by_five = s.m.bin(b, Bin::UDiv, byte, k5);
        assert_eq!(s.m.upper_bound(by_five, 12), 51);
    }

    #[test]
    fn exact_folds_algebra_compares_and_clamps() {
        let mut s = Shader::new(false);
        let (b, i32t) = (s.entry, s.t.i32);
        let x = s.m.undef(i32t);
        let (k16, k32, k255, k4) = (s.m.i32(16), s.m.i32(32), s.m.i32(255), s.m.i32(4));
        let k_raw = s.m.i32(0x7fff_ffc0);
        let mut ch = false;
        // x - x, x ^ x
        for op in [Bin::Sub, Bin::Xor] {
            let v = s.m.bin(b, op, x, x);
            assert_eq!(fold(&mut s.m, v, &mut ch).and_then(|v| s.m.int_k(v)), Some((32, 0)));
        }
        // (x + 16) + 32 -> x + 48
        let add1 = s.m.bin(b, Bin::Add, x, k16);
        let add2 = s.m.bin(b, Bin::Add, add1, k32);
        ch = false;
        assert!(fold(&mut s.m, add2, &mut ch).is_none() && ch);
        let Op::Bin(Bin::Add, l, r) = op_of(&s.m, add2) else { panic!() };
        assert_eq!((l, s.m.int_k(r)), (x, Some((32, 48))));
        // (x >> 4) << 4 -> x & 0xffff_fff0
        let shr = s.m.bin(b, Bin::LShr, x, k4);
        let shl = s.m.bin(b, Bin::Shl, shr, k4);
        ch = false;
        assert!(fold(&mut s.m, shl, &mut ch).is_none() && ch);
        let Op::Bin(Bin::And, l, r) = op_of(&s.m, shl) else { panic!() };
        assert_eq!((l, s.m.int_k(r)), (x, Some((32, 0xffff_fff0))));
        // UMin of constants; nested UMin
        let umin_const = s.op(b, "binary.i32", Attr::ReadNone, i32t, 40, &[k32, k_raw]);
        assert_eq!(fold(&mut s.m, umin_const, &mut ch).and_then(|v| s.m.int_k(v)), Some((32, 32)));
        let umin_inner = s.op(b, "binary.i32", Attr::ReadNone, i32t, 40, &[x, k32]);
        let umin_outer = s.op(b, "binary.i32", Attr::ReadNone, i32t, 40, &[umin_inner, k_raw]);
        assert_eq!(fold(&mut s.m, umin_outer, &mut ch), Some(umin_inner));
        // A clamp whose operand's bound is within it stays (the PR's LARP_CLAMP_RANGE, not ported).
        let masked = s.m.bin(b, Bin::And, x, k255);
        let umin_masked = s.op(b, "binary.i32", Attr::ReadNone, i32t, 40, &[masked, k_raw]);
        ch = false;
        assert_eq!(fold(&mut s.m, umin_masked, &mut ch), None);
        assert!(!ch, "the clamp is kept as it was");
        // select(!c, 16, 32) -> select(c, 32, 16)
        let c = s.m.cmp(b, pred::IULT, x, k32);
        let t = s.m.bool(true);
        let not_c = s.m.bin(b, Bin::Xor, c, t);
        let sel = s.m.select(b, not_c, k16, k32);
        ch = false;
        assert!(fold(&mut s.m, sel, &mut ch).is_none() && ch);
        assert!(matches!(op_of(&s.m, sel), Op::Select(sc, st, sf) if sc == c && st == k32 && sf == k16));
        // compares a bound decides
        let k300 = s.m.i32(300);
        let lt = s.m.cmp(b, pred::IULT, masked, k300);
        let eq = s.m.cmp(b, pred::EQ, masked, k300);
        assert_eq!(fold(&mut s.m, lt, &mut ch).and_then(|v| s.m.int_k(v)), Some((1, 1)));
        assert_eq!(fold(&mut s.m, eq, &mut ch).and_then(|v| s.m.int_k(v)), Some((1, 0)));
        // complements, absorption, boolean selects
        let tid = s.op(b, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
        let c1 = s.m.cmp(b, pred::IULT, x, tid);
        let and_not = s.m.bin(b, Bin::And, c, not_c);
        let or_not = s.m.bin(b, Bin::Or, c, not_c);
        let or_c = s.m.bin(b, Bin::Or, c, c1);
        let absorb = s.m.bin(b, Bin::And, c, or_c);
        assert_eq!(fold(&mut s.m, and_not, &mut ch).and_then(|v| s.m.int_k(v)), Some((1, 0)));
        assert_eq!(fold(&mut s.m, or_not, &mut ch).and_then(|v| s.m.int_k(v)), Some((1, 1)));
        assert_eq!(fold(&mut s.m, absorb, &mut ch), Some(c));
        let f = s.m.bool(false);
        let sel_and = s.m.select(b, c, c1, f);
        ch = false;
        assert!(fold(&mut s.m, sel_and, &mut ch).is_none() && ch);
        assert!(matches!(op_of(&s.m, sel_and), Op::Bin(Bin::And, p, q) if p == c && q == c1));
        // (x + 16) == 48 -> x == 32
        let k48 = s.m.i32(48);
        let cmp_off = s.m.cmp(b, pred::EQ, add1, k48);
        ch = false;
        assert!(fold(&mut s.m, cmp_off, &mut ch).is_none() && ch);
        let Op::Cmp(pred::EQ, l, r) = op_of(&s.m, cmp_off) else { panic!() };
        assert_eq!((l, s.m.int_k(r)), (x, Some((32, 32))));
        // compares and min/max of two values in one order
        let cc1 = s.m.cmp(b, pred::IULT, masked, tid);
        let cc2 = s.m.cmp(b, pred::IUGT, tid, masked);
        let u1 = s.op(b, "binary.i32", Attr::ReadNone, i32t, 40, &[masked, tid]);
        let u2 = s.op(b, "binary.i32", Attr::ReadNone, i32t, 40, &[tid, masked]);
        for v in [cc1, cc2, u1, u2] {
            let _ = fold(&mut s.m, v, &mut ch);
        }
        assert!(inst_key_eq(&s.m.insts, &s.m.types, id(cc1), id(cc2)), "{:?} {:?}", op_of(&s.m, cc1), op_of(&s.m, cc2));
        assert!(inst_key_eq(&s.m.insts, &s.m.types, id(u1), id(u2)));
    }

    fn id(v: V) -> u32 {
        let V::Inst(i) = v else { panic!("{v:?}") };
        i
    }

    #[test]
    fn exact_folds_bit_packing_cancellation_and_casts() {
        let mut s = Shader::new(false);
        let (b, i32t, f32t) = (s.entry, s.t.i32, s.t.f32);
        let (x, y, old) = (s.m.undef(i32t), s.m.undef(i32t), s.m.undef(i32t));
        let (fa, fb) = (s.m.undef(f32t), s.m.undef(f32t));
        let c = s.m.undef(s.t.i1);
        let mut ch = false;
        // the low half of a pack whose high half keeps the old bits
        let h = s.op(b, "legacyF32ToF16", Attr::ReadNone, i32t, 130, &[fa]);
        let (k16, klo, khi) = (s.m.i32(16), s.m.i32(0xFFFF), s.m.i32(0xFFFF_0000));
        let keep_hi = s.m.bin(b, Bin::And, old, khi);
        let pack_lo = s.m.bin(b, Bin::Or, keep_hi, h);
        let unpack_lo = s.m.bin(b, Bin::And, pack_lo, klo);
        assert!(fold(&mut s.m, unpack_lo, &mut ch).is_none() && ch);
        assert_eq!(fold(&mut s.m, unpack_lo, &mut ch), Some(h));
        // the high half
        let keep_lo = s.m.bin(b, Bin::And, old, klo);
        let sh_hi = s.m.bin(b, Bin::Shl, h, k16);
        let pack_hi = s.m.bin(b, Bin::Or, keep_lo, sh_hi);
        let unpack_hi = s.m.bin(b, Bin::LShr, pack_hi, k16);
        ch = false;
        assert!(fold(&mut s.m, unpack_hi, &mut ch).is_none() && ch);
        assert!(matches!(op_of(&s.m, unpack_hi), Op::Bin(Bin::LShr, p, _) if p == sh_hi));
        // distributed masks
        let (k0f, kf0, kff) = (s.m.i32(0x0F), s.m.i32(0xF0), s.m.i32(0xFF));
        let m1 = s.m.bin(b, Bin::And, x, k0f);
        let m2 = s.m.bin(b, Bin::And, x, kf0);
        let m3 = s.m.bin(b, Bin::And, x, kff);
        let or_m = s.m.bin(b, Bin::Or, m1, m2);
        let xor_m = s.m.bin(b, Bin::Xor, m3, m1);
        for (v, want) in [(or_m, 0xFF), (xor_m, 0xF0)] {
            ch = false;
            assert!(fold(&mut s.m, v, &mut ch).is_none() && ch);
            assert!(matches!(op_of(&s.m, v), Op::Bin(Bin::And, l, r) if l == x && s.m.int_k(r) == Some((32, want))));
        }
        // sums and differences that cancel
        let add_xy = s.m.bin(b, Bin::Add, x, y);
        let sub_xy = s.m.bin(b, Bin::Sub, x, y);
        let c1 = s.m.bin(b, Bin::Sub, add_xy, y);
        let c2 = s.m.bin(b, Bin::Sub, add_xy, x);
        let c3 = s.m.bin(b, Bin::Sub, x, sub_xy);
        let c4 = s.m.bin(b, Bin::Add, sub_xy, y);
        let c5 = s.m.bin(b, Bin::Add, y, sub_xy);
        for (v, want) in [(c1, x), (c2, y), (c3, y), (c4, x), (c5, x)] {
            assert_eq!(fold(&mut s.m, v, &mut ch), Some(want));
        }
        // a pack's low half masked again
        let hi = s.m.bin(b, Bin::Shl, y, k16);
        let lo = s.m.bin(b, Bin::And, x, klo);
        let packed = s.m.bin(b, Bin::Or, hi, lo);
        let unpacked = s.m.bin(b, Bin::And, packed, klo);
        ch = false;
        assert!(fold(&mut s.m, unpacked, &mut ch).is_none() && ch);
        assert_eq!(fold(&mut s.m, unpacked, &mut ch), Some(lo));
        // a float select made on the bits
        let ba = s.m.cast(b, Cast::Bitcast, fa, i32t);
        let bb = s.m.cast(b, Cast::Bitcast, fb, i32t);
        let sel = s.m.select(b, c, ba, bb);
        let out = s.m.cast(b, Cast::Bitcast, sel, f32t);
        ch = false;
        assert!(fold(&mut s.m, out, &mut ch).is_none() && ch);
        assert!(matches!(op_of(&s.m, out), Op::Select(sc, st, sf) if sc == c && st == fa && sf == fb));
        // Ubfe of constants; IMin/IMax of constants (signed)
        let (k4, k8, kv) = (s.m.i32(4), s.m.i32(8), s.m.i32(0x1234_5678));
        let field = s.op(b, "tertiary.i32", Attr::ReadNone, i32t, 52, &[k4, k8, kv]);
        assert_eq!(fold(&mut s.m, field, &mut ch).and_then(|v| s.m.int_k(v)), Some((32, 6)));
        let kneg = s.m.i32(u32::MAX);
        let imin = s.op(b, "binary.i32", Attr::ReadNone, i32t, 38, &[kneg, k4]);
        let umin = s.op(b, "binary.i32", Attr::ReadNone, i32t, 40, &[kneg, k4]);
        assert_eq!(fold(&mut s.m, imin, &mut ch).and_then(|v| s.m.int_k(v)), Some((32, 0xFFFF_FFFF)));
        assert_eq!(fold(&mut s.m, umin, &mut ch).and_then(|v| s.m.int_k(v)), Some((32, 4)));
    }

    /// Entry reads `x`, then branches to `then` (a read of the list at
    /// `((x + 32) >> 5) << 2`) or `other`, which branches to `deep` (the same
    /// read made again) or the end; and the read's function.
    fn table_reads_in_sibling_blocks() -> (Module, [usize; 4], u32) {
        let mut m = Module::default();
        let void = m.void();
        let (i1t, i8t, i32t) = (m.int(1), m.int(8), m.int(32));
        let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let ptr_i8 = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![ptr_i8]);
        let res_ret = m.named_struct("dx.types.ResRet.i32", vec![i32t, i32t, i32t, i32t, i32t]);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let f_bind_ty = m.func_ty(handle_ty, vec![i32t, bind_ty, i32t, i1t]);
        m.ptr(f_bind_ty);
        let f_bind = m.function("dx.op.createHandleFromBinding", f_bind_ty, Some(Attr::ReadNone), false);
        let f_ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        m.ptr(f_ann_ty);
        let f_ann = m.function("dx.op.annotateHandle", f_ann_ty, Some(Attr::ReadNone), false);
        let f_load_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        m.ptr(f_load_ty);
        let f_load = m.function("dx.op.rawBufferLoad.i32", f_load_ty, Some(Attr::ReadOnly), false);
        let (src, sink) = {
            let src_ty = m.func_ty(i32t, vec![]);
            let sink_ty = m.func_ty(void, vec![i32t]);
            (
                m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false),
                m.function("dx.op.sink", sink_ty, None, false),
            )
        };
        let (V::Func(src), V::Func(sink), V::Func(load)) = (src, sink, f_load) else { unreachable!() };
        let (entry, then, other, deep, end) = (m.new_block(), m.new_block(), m.new_block(), m.new_block(), m.new_block());
        let slot = m.i32(u32::from(SLOT_TABLES));
        let space = m.i32(ROOT_CBV_SPACE);
        let (c0, c2, c4, c5, c11, c32) = (m.i32(0), m.i32(2), m.i32(4), m.i32(5), m.i32(11), m.i32(32));
        let srv = m.i8(0);
        let bind = m.aggregate(bind_ty, &[slot, slot, space, srv]);
        let props = m.aggregate(props_ty, &[c11, c0]);
        let (op_bind, op_ann, op_load) = (m.i32(217), m.i32(216), m.i32(139));
        let no = m.bool(false);
        let raw = m.call(entry, f_bind, vec![op_bind, bind, slot, no]);
        let h = m.call(entry, f_ann, vec![op_ann, raw, props]);
        let x = m.push(entry, i32t, Op::Call(src, vec![]));
        let (undef, mask) = (m.undef(i32t), m.i8(1));
        let cond = m.cmp(entry, pred::IULT, x, c32);
        m.terminate(entry, Term::CondBr(cond, then, other));
        for b in [then, deep] {
            let sum = m.bin(b, Bin::Add, x, c32);
            let shr = m.bin(b, Bin::LShr, sum, c5);
            let at = m.bin(b, Bin::Shl, shr, c2);
            let r = m.call(b, f_load, vec![op_load, h, at, undef, mask, c4]);
            let v = m.extract(b, r, 0);
            m.push(b, void, Op::Call(sink, vec![v]));
            m.terminate(b, Term::Br(end));
        }
        let cond2 = m.cmp(other, pred::NE, x, c0);
        m.terminate(other, Term::CondBr(cond2, deep, end));
        m.terminate(end, Term::Ret);
        (m, [entry, then, other, deep], load)
    }

    fn table_reads_at(m: &Module, b: usize, load: u32) -> usize {
        m.blocks[b].body.iter().filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if *f == load)).count()
    }

    #[test]
    fn tables_up_makes_one_read_of_a_place_read_in_sibling_blocks() {
        let (mut off, [entry, then, _, deep], load) = table_reads_in_sibling_blocks();
        off.optimise(DEFAULT & !TABLES_UP);
        assert_eq!([entry, then, deep].map(|b| table_reads_at(&off, b, load)), [0, 1, 1]);
        let (mut on, [entry, then, other, deep], load) = table_reads_in_sibling_blocks();
        on.optimise(DEFAULT);
        assert_eq!([entry, then, other, deep].map(|b| table_reads_at(&on, b, load)), [1, 0, 0, 0]);
        // A path from the entry meets neither read: `TABLES_MET` leaves them.
        let (mut met, [entry, then, _, deep], load) = table_reads_in_sibling_blocks();
        met.optimise(DEFAULT | TABLES_MET);
        assert_eq!([entry, then, deep].map(|b| table_reads_at(&met, b, load)), [0, 1, 1]);
    }

    #[test]
    fn tables_up_is_in_the_default_passes_and_met_is_not() {
        assert_ne!(DEFAULT & TABLES_UP, 0);
        assert_eq!(DEFAULT & TABLES_MET, 0);
    }

    #[test]
    fn the_default_passes_leave_out_exact_and_exact_writes_alike() {
        assert_eq!(DEFAULT & EXACT, 0);
        assert_ne!(ALL & EXACT, 0);
        for seed in 0..30u64 {
            let mut m1 = super::tests::build_random_module(seed);
            let mut m2 = super::tests::build_random_module(seed);
            m1.optimise(DEFAULT | EXACT);
            m2.optimise(DEFAULT | EXACT);
            m1.single_latches();
            m2.single_latches();
            let (b1, b2) = (m1.write(), m2.write());
            assert_eq!(b1, b2, "seed {seed}");
            assert!(b1.starts_with(b"BC\xC0\xDE"));
        }
    }
}

//! Console wave64 compute programs with LDS run as two host waves of 32 (`lower::Lower::split_lds`):
//! synthetic kernels whose LDS accesses cross the halves (exchanges, a reduction, a prefix sum,
//! atomics, a lane branch) and kernels whose threads keep to their own bytes or where one
//! thread alone writes. Each is checked
//! three ways: where the meetings fall against every pair of accesses that can conflict
//! (worked out per thread from the kernel's own addresses, not by the analysis under test),
//! how many there are with `LARP_SPLIT_LDS_FAST` and without, and on the card, where every
//! lane counts what it read wrong (0 wanted, with and without the switch). With every meeting
//! left out (`TEST_LDS_DROP`) the checker, and on the card the exchanges, show what the
//! meetings are for.

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::host::{GPU_TEST_LOCK, Host};
use super::{HostShader, lower};
use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
use crate::{io, ir, resource, structure};

// --- encodings (GFX10) ---

const S_ENDPGM: u32 = 0xBF81_0000;
/// Inline constant operand of `k` (0..=64).
const fn k(n: u32) -> u16 {
    128 + n as u16
}
const LITERAL: u16 = 255;
const fn v(n: u8) -> u16 {
    256 + n as u16
}
const fn sop1(op: u8, sdst: u8, src0: u16) -> u32 {
    0xBE80_0000 | (sdst as u32) << 16 | (op as u32) << 8 | (src0 as u32 & 0xFF)
}
const fn sop2(op: u8, sdst: u8, src0: u16, src1: u16) -> u32 {
    0x8000_0000 | (op as u32) << 23 | (sdst as u32) << 16 | (src1 as u32 & 0xFF) << 8 | (src0 as u32 & 0xFF)
}
const fn sopp(op: u8, imm: u16) -> u32 {
    0xBF80_0000 | (op as u32) << 16 | imm as u32
}
const fn vop1(op: u8, vdst: u8, src0: u16) -> u32 {
    0x7E00_0000 | (vdst as u32) << 17 | (op as u32) << 9 | (src0 as u32 & 0x1FF)
}
const fn vop2(op: u8, vdst: u8, src0: u16, vsrc1: u8) -> u32 {
    (op as u32) << 25 | (vdst as u32) << 17 | (vsrc1 as u32) << 9 | (src0 as u32 & 0x1FF)
}
const fn vopc(op: u8, src0: u16, vsrc1: u8) -> u32 {
    0x7C00_0000 | (op as u32) << 17 | (vsrc1 as u32) << 9 | (src0 as u32 & 0x1FF)
}
fn ds(op: u8, vdst: u8, addr: u8, data0: u8, data1: u8, offset0: u8, offset1: u8) -> [u32; 2] {
    [
        0xD800_0000 | u32::from(op) << 18 | u32::from(offset1) << 8 | u32::from(offset0),
        u32::from(vdst) << 24 | u32::from(data1) << 16 | u32::from(data0) << 8 | u32::from(addr),
    ]
}
/// MUBUF `buffer_atomic_add vdata, off, s[srsrc:srsrc+3], 0 offset:byte_off`.
fn buffer_atomic_add(vdata: u8, srsrc: u8, byte_off: u16) -> [u32; 2] {
    [0x38 << 26 | 0x32 << 18 | u32::from(byte_off & 0xFFF), 0x80 << 24 | u32::from(srsrc >> 2) << 16 | u32::from(vdata) << 8]
}

const DS_ADD_U32: u8 = 0x00;
const DS_WRITE_B32: u8 = 0x0D;
const DS_WRITE2_B32: u8 = 0x0E;
const DS_READ_B32: u8 = 0x36;
const DS_READ2_B32: u8 = 0x37;
const V_MOV_B32: u8 = 0x01;
const V_CNDMASK_B32: u8 = 0x01;
const V_LSHRREV_B32: u8 = 0x16;
const V_LSHLREV_B32: u8 = 0x1A;
const V_AND_B32: u8 = 0x1B;
const V_XOR_B32: u8 = 0x1D;
const V_ADD_NC_U32: u8 = 0x25;
const V_SUBREV_NC_U32: u8 = 0x27;
const V_MUL_U32_U24: u8 = 0x0B;
const V_CMP_EQ_U32: u8 = 0xC2;
const V_CMP_LE_U32: u8 = 0xC3;
const V_CMP_GT_U32: u8 = 0xC4;
const V_CMP_NE_U32: u8 = 0xC5;
const S_MOV_B32: u8 = 0x03;
const S_MOV_B64: u8 = 0x04;
const S_AND_SAVEEXEC_B64: u8 = 0x24;
const S_ADD_U32: u8 = 0x00;
const S_MUL_I32: u8 = 0x26;
const S_CBRANCH_EXECZ: u8 = 0x08;
const EXEC: u8 = 126;
const VCC: u16 = 106;

/// What one LDS access of a kernel touches, per thread of the group (its byte range, `None`
/// where the thread is not in EXEC), whether it writes, and its commuting family if it is an
/// atomic without a return (`lanes::commuting_family`'s).
struct Touch {
    bytes: Vec<Option<(u32, u32)>>,
    writes: bool,
    family: Option<u8>,
}

/// A kernel: its body (after the prologue) and, in program order, its LDS accesses.
struct Kernel {
    name: &'static str,
    body: Vec<u32>,
    touches: Vec<Touch>,
    /// A lane branch with an LDS access: the meetings around it are not the accesses' own
    /// (only the card checks it).
    branchy: bool,
}

/// Registers the prologue sets: `v0` the thread index, `s12` the group's index, `v1` the
/// thread's dword `4 * t`, `v20` = 1, `v21` = 0, `v9` = 0 (the lane's count of wrong reads).
const THREADS: u32 = 64;
fn each(f: impl Fn(u32) -> Option<(u32, u32)>) -> Vec<Option<(u32, u32)>> {
    (0..THREADS).map(f).collect()
}

/// `v9 += (va != vb)`.
fn count_wrong(body: &mut Vec<u32>, va: u8, vb: u16) {
    body.push(vopc(V_CMP_NE_U32, vb, va));
    body.push(vop2(V_CNDMASK_B32, 7, k(0), 20));
    body.push(vop2(V_ADD_NC_U32, 9, v(7), 9));
}

/// `vdst = src0 + vsrc1` with a literal `src0`.
fn add_literal(body: &mut Vec<u32>, vdst: u8, lit: u32, vsrc1: u8) {
    body.push(vop2(V_ADD_NC_U32, vdst, LITERAL, vsrc1));
    body.push(lit);
}

/// Each round every thread writes `g + t + 1000 r` to its dword and reads the dword of
/// thread `t ^ 32`, the other half's.
fn exchange(rounds: u32) -> Kernel {
    let mut body = vec![vop2(V_XOR_B32, 3, k(32), 0), vop2(V_LSHLREV_B32, 4, k(2), 3)];
    let mut touches = Vec::new();
    for r in 0..rounds {
        body.push(vop2(V_ADD_NC_U32, 2, 12, 0));
        add_literal(&mut body, 2, 1000 * r, 2);
        body.extend(ds(DS_WRITE_B32, 0, 1, 2, 0, 0, 0));
        touches.push(Touch { bytes: each(|t| Some((4 * t, 4 * t + 4))), writes: true, family: None });
        body.extend(ds(DS_READ_B32, 5, 4, 0, 0, 0, 0));
        touches.push(Touch { bytes: each(|t| Some((4 * (t ^ 32), 4 * (t ^ 32) + 4))), writes: false, family: None });
        body.push(vop2(V_ADD_NC_U32, 6, 12, 3));
        add_literal(&mut body, 6, 1000 * r, 6);
        count_wrong(&mut body, 5, v(6));
    }
    Kernel { name: "exchange", body, touches, branchy: false }
}

/// Each thread keeps to its own 16 bytes: writes them (one dword, then a pair), reads them
/// back, each round anew.
fn private(rounds: u32) -> Kernel {
    let mut body = vec![vop2(V_LSHLREV_B32, 10, k(4), 0)];
    let mut touches = Vec::new();
    for r in 0..rounds {
        body.push(vop2(V_ADD_NC_U32, 2, 12, 0));
        add_literal(&mut body, 2, 1000 * r, 2);
        add_literal(&mut body, 3, 7, 2);
        body.extend(ds(DS_WRITE_B32, 0, 10, 2, 0, 0, 0));
        touches.push(Touch { bytes: each(|t| Some((16 * t, 16 * t + 4))), writes: true, family: None });
        body.extend(ds(DS_WRITE2_B32, 0, 10, 3, 2, 1, 3));
        touches.push(Touch { bytes: each(|t| Some((16 * t + 4, 16 * t + 16))), writes: true, family: None });
        body.extend(ds(DS_READ_B32, 5, 10, 0, 0, 4, 0));
        touches.push(Touch { bytes: each(|t| Some((16 * t + 4, 16 * t + 8))), writes: false, family: None });
        count_wrong(&mut body, 5, v(3));
        body.extend(ds(DS_READ2_B32, 5, 10, 0, 0, 0, 3));
        touches.push(Touch { bytes: each(|t| Some((16 * t, 16 * t + 16))), writes: false, family: None });
        count_wrong(&mut body, 5, v(2));
        count_wrong(&mut body, 6, v(2));
    }
    Kernel { name: "private", body, touches, branchy: false }
}

/// A sum over the group by halving steps under EXEC (`t < s`: LDS[t] += LDS[t + s]), then
/// every thread reads LDS[0] against `64 g + 2016`.
fn reduction() -> Kernel {
    let mut body = vec![vop2(V_ADD_NC_U32, 2, 12, 0)];
    let mut touches = Vec::new();
    body.extend(ds(DS_WRITE_B32, 0, 1, 2, 0, 0, 0));
    touches.push(Touch { bytes: each(|t| Some((4 * t, 4 * t + 4))), writes: true, family: None });
    for s in [32u32, 16, 8, 4, 2, 1] {
        body.push(vopc(V_CMP_GT_U32, k(s), 0));
        body.push(sop1(S_AND_SAVEEXEC_B64, 14, VCC));
        add_literal(&mut body, 10, 4 * s, 1);
        let active = move |t: u32| t < s;
        body.extend(ds(DS_READ_B32, 11, 10, 0, 0, 0, 0));
        touches.push(Touch { bytes: each(|t| active(t).then_some((4 * (t + s), 4 * (t + s) + 4))), writes: false, family: None });
        body.extend(ds(DS_READ_B32, 12, 1, 0, 0, 0, 0));
        touches.push(Touch { bytes: each(|t| active(t).then_some((4 * t, 4 * t + 4))), writes: false, family: None });
        body.push(vop2(V_ADD_NC_U32, 12, v(11), 12));
        body.extend(ds(DS_WRITE_B32, 0, 1, 12, 0, 0, 0));
        touches.push(Touch { bytes: each(|t| active(t).then_some((4 * t, 4 * t + 4))), writes: true, family: None });
        body.push(sop1(S_MOV_B64, EXEC, 14));
    }
    body.extend(ds(DS_READ_B32, 13, 21, 0, 0, 0, 0));
    touches.push(Touch { bytes: each(|_| Some((0, 4))), writes: false, family: None });
    // s13 = 64 g + 2016
    body.push(sop2(S_MUL_I32, 13, 12, k(64)));
    body.push(sop2(S_ADD_U32, 13, 13, LITERAL));
    body.push(2016);
    count_wrong(&mut body, 13, 13);
    Kernel { name: "reduction", body, touches, branchy: false }
}

/// An inclusive prefix sum over the group by doubling steps (every thread reads
/// LDS[(t - s) & 63], keeps it where `s <= t`, adds, writes LDS[t]), against
/// `(t + 1) g + t (t + 1) / 2`.
fn prefix() -> Kernel {
    let mut body = vec![vop2(V_ADD_NC_U32, 2, 12, 0)];
    let mut touches = Vec::new();
    body.extend(ds(DS_WRITE_B32, 0, 1, 2, 0, 0, 0));
    touches.push(Touch { bytes: each(|t| Some((4 * t, 4 * t + 4))), writes: true, family: None });
    for s in [1u32, 2, 4, 8, 16, 32] {
        body.push(vop2(V_SUBREV_NC_U32, 10, k(s), 0));
        body.push(vop2(V_AND_B32, 10, k(63), 10));
        body.push(vop2(V_LSHLREV_B32, 10, k(2), 10));
        body.extend(ds(DS_READ_B32, 11, 10, 0, 0, 0, 0));
        touches.push(Touch {
            bytes: each(|t| {
                let at = 4 * (t.wrapping_sub(s) & 63);
                Some((at, at + 4))
            }),
            writes: false,
            family: None,
        });
        body.push(vopc(V_CMP_LE_U32, k(s), 0));
        body.push(vop2(V_CNDMASK_B32, 11, k(0), 11));
        body.push(vop2(V_ADD_NC_U32, 2, v(11), 2));
        body.extend(ds(DS_WRITE_B32, 0, 1, 2, 0, 0, 0));
        touches.push(Touch { bytes: each(|t| Some((4 * t, 4 * t + 4))), writes: true, family: None });
    }
    // v15 = (t + 1) g + t (t + 1) / 2
    body.push(vop2(V_ADD_NC_U32, 14, k(1), 0));
    body.push(vop2(V_MUL_U32_U24, 15, v(0), 14));
    body.push(vop2(V_LSHRREV_B32, 15, k(1), 15));
    body.push(vop2(V_MUL_U32_U24, 16, 12, 14));
    body.push(vop2(V_ADD_NC_U32, 15, v(16), 15));
    count_wrong(&mut body, 2, v(15));
    Kernel { name: "prefix", body, touches, branchy: false }
}

/// Every thread zeroes dword 0, adds 1 to it `rounds` times (`ds_add_u32`, no return), and
/// reads it against `64 rounds`.
fn atomics(rounds: u32) -> Kernel {
    let mut body = Vec::new();
    let mut touches = Vec::new();
    body.extend(ds(DS_WRITE_B32, 0, 21, 21, 0, 0, 0));
    touches.push(Touch { bytes: each(|_| Some((0, 4))), writes: true, family: None });
    for _ in 0..rounds {
        body.extend(ds(DS_ADD_U32, 0, 21, 20, 0, 0, 0));
        touches.push(Touch { bytes: each(|_| Some((0, 4))), writes: true, family: Some(1) });
    }
    body.extend(ds(DS_READ_B32, 13, 21, 0, 0, 0, 0));
    touches.push(Touch { bytes: each(|_| Some((0, 4))), writes: false, family: None });
    add_literal(&mut body, 14, THREADS * rounds, 21);
    count_wrong(&mut body, 13, v(14));
    Kernel { name: "atomics", body, touches, branchy: false }
}

/// Threads 0..15 write their dword in a lane branch (`s_cbranch_execz` past it); then every
/// thread reads the dword of thread `t & 15` against `g + (t & 15)`.
fn branch() -> Kernel {
    let mut body = vec![vop2(V_ADD_NC_U32, 2, 12, 0), vopc(V_CMP_GT_U32, k(16), 0), sop1(S_AND_SAVEEXEC_B64, 14, VCC)];
    body.push(sopp(S_CBRANCH_EXECZ, 2));
    body.extend(ds(DS_WRITE_B32, 0, 1, 2, 0, 0, 0));
    body.push(sop1(S_MOV_B64, EXEC, 14));
    body.push(vop2(V_AND_B32, 3, k(15), 0));
    body.push(vop2(V_LSHLREV_B32, 4, k(2), 3));
    body.extend(ds(DS_READ_B32, 5, 4, 0, 0, 0, 0));
    body.push(vop2(V_ADD_NC_U32, 6, 12, 3));
    count_wrong(&mut body, 5, v(6));
    let touches = vec![
        Touch { bytes: each(|t| (t < 16).then_some((4 * t, 4 * t + 4))), writes: true, family: None },
        Touch { bytes: each(|t| Some((4 * (t & 15), 4 * (t & 15) + 4))), writes: false, family: None },
    ];
    Kernel { name: "branch", body, touches, branchy: true }
}

/// Thread 0 alone (under EXEC) writes `g + 100 j` to dwords 0..7; then every thread reads
/// dword `t & 7` against that.
fn single() -> Kernel {
    let mut body = vec![vop2(V_ADD_NC_U32, 2, 12, 0), vopc(V_CMP_EQ_U32, k(0), 0), sop1(S_AND_SAVEEXEC_B64, 14, VCC)];
    let mut touches = Vec::new();
    for j in 0..8u32 {
        add_literal(&mut body, 3, 100 * j, 2);
        body.extend(ds(DS_WRITE_B32, 0, 21, 3, 0, (4 * j) as u8, 0));
        touches.push(Touch { bytes: each(|t| (t == 0).then_some((4 * j, 4 * j + 4))), writes: true, family: None });
    }
    body.push(sop1(S_MOV_B64, EXEC, 14));
    body.push(vop2(V_AND_B32, 3, k(7), 0));
    body.push(vop2(V_LSHLREV_B32, 4, k(2), 3));
    body.extend(ds(DS_READ_B32, 5, 4, 0, 0, 0, 0));
    touches.push(Touch { bytes: each(|t| Some((4 * (t & 7), 4 * (t & 7) + 4))), writes: false, family: None });
    body.push(vop2(V_MUL_U32_U24, 6, LITERAL, 3));
    body.push(100);
    body.push(vop2(V_ADD_NC_U32, 6, 12, 6));
    count_wrong(&mut body, 5, v(6));
    Kernel { name: "single", body, touches, branchy: false }
}

/// A kernel translated: the program, the shader, the meetings made and left out, and where
/// they were made.
struct Built {
    p: ir::Program,
    shader: HostShader,
    meetings: [u32; 2],
    made: Vec<(usize, usize)>,
}

/// `kernel` as a console wave64 program of one 64-thread group with 1 KiB of LDS: user data
/// `s0..s3` (constants) and `s4` (the table of the counters' buffer), the group's index in
/// `s5`; translated for host waves of 32 with `LARP_SPLIT_LDS_FAST` as `fast`, every meeting
/// left out with `drop`. The epilogue adds each lane's count of wrong reads to dword 0 of the
/// buffer and 1 to dword 1.
fn build(kernel: &Kernel, fast: bool, drop: bool) -> Built {
    let mut words = vec![
        sop1(S_MOV_B32, 12, 5),
        sop1(S_MOV_B32, 5, k(0)),
        0xF408_0000 | 8 << 6 | 4 >> 1, // s_load_dwordx4 s[8:11], s[4:5], 0
        0xFA00_0000,                   // (offset 0, soffset null)
        vop2(V_LSHLREV_B32, 1, k(2), 0),
        vop1(V_MOV_B32, 20, k(1)),
        vop1(V_MOV_B32, 21, k(0)),
        vop1(V_MOV_B32, 9, k(0)),
    ];
    words.extend(&kernel.body);
    words.extend(buffer_atomic_add(9, 8, 0));
    words.extend(buffer_atomic_add(20, 8, 4));
    words.push(S_ENDPGM);
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: true,
        vgprs: 24,
        layout: vec![
            RootParam { root: RootType::Constants, table_offset_dwords: 0, sgprs: 4, base_register: 0, user_data: 0, slot: 0 },
            RootParam { root: RootType::Table, table_offset_dwords: 0, sgprs: 1, base_register: 0, user_data: 4, slot: 1 },
        ],
        used: vec![UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 0,
            dwords: 4,
            user_data: 4,
            slot: 1,
        }],
        // 5 user SGPRs, the group's x index, 1 KiB of LDS
        io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1 | 1 << 7 | 2 << 15, threads: [THREADS, 1, 1] }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        postfx: Vec::new(),
    };
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
    let io = io::raise(&p, &native).expect("io::raise");
    let was = (
        lower::TEST_HOST_WAVE32.replace(Some(true)),
        lower::TEST_SPLIT_LDS_FAST.replace(Some(fast)),
        lower::TEST_LDS_DROP.replace(drop),
    );
    let l = lower::lower(&lower::Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &io,
        res: &res,
        inputs: Vec::new(),
        outputs: Vec::new(),
        prims: Vec::new(),
        mesh_stride: 0,
    });
    lower::TEST_HOST_WAVE32.set(was.0);
    lower::TEST_SPLIT_LDS_FAST.set(was.1);
    lower::TEST_LDS_DROP.set(was.2);
    let l = l.unwrap_or_else(|e| panic!("{}: lower: {e:?}", kernel.name));
    if let Ok(mut val) = super::validator::Validator::load(super::validator::Validator::default_path().as_deref()) {
        let mut copy = l.dxil.clone();
        val.validate(&mut copy).unwrap_or_else(|e| panic!("{}: DXIL validation: {e}", kernel.name));
    }
    let shader = HostShader {
        stage: HwStage::Cs,
        dxil: l.dxil,
        user_data: l.user_data,
        static_samplers: Vec::new(),
        samplers: l.samplers,
        root_cbvs: l.root_cbvs,
        root_srvs: l.root_srvs,
        root_uavs: l.root_uavs,
        root_indexed_views: res.root_indexed_views.clone(),
        half_views: l.half_views,
        half_accesses: l.half_accesses,
        lds_meetings: l.lds_meetings,
        constant_reads: l.constant_reads,
        slot_views: l.slot_views,
        direct_constants: l.direct_constants,
    };
    Built { p, shader, meetings: l.lds_meetings, made: l.lds_made }
}

/// The pairs of accesses (by their place in `kernel.touches`) that two different threads can
/// make touch a byte in common, one of them writing, with no meeting between them: none is
/// wanted. Every LDS access of these kernels lies in one block, in program order; a meeting
/// made before access `y` lies between `x` and `z` when `x < y <= z`.
fn unordered(kernel: &Kernel, b: &Built) -> Vec<(usize, usize)> {
    let sites: Vec<(usize, usize)> = b
        .p
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(bi, blk)| {
            blk.insts.iter().enumerate().filter(|(_, i)| {
                matches!(i.fields, crate::gfx10::Fields::Ds { .. })
            }).map(move |(ii, _)| (bi, ii))
        })
        .collect();
    assert_eq!(sites.len(), kernel.touches.len(), "{}: the LDS accesses", kernel.name);
    let met: Vec<bool> = sites.iter().map(|s| b.made.contains(s)).collect();
    let conflict = |x: &Touch, z: &Touch| {
        if !x.writes && !z.writes || x.family.is_some() && x.family == z.family {
            return false;
        }
        (0..THREADS).any(|t| {
            (0..THREADS).filter(|&u| u != t).any(|u| match (x.bytes[t as usize], z.bytes[u as usize]) {
                (Some((a0, a1)), Some((b0, b1))) => a0 < b1 && b0 < a1,
                _ => false,
            })
        })
    };
    let mut out = Vec::new();
    for x in 0..kernel.touches.len() {
        for z in x + 1..kernel.touches.len() {
            if conflict(&kernel.touches[x], &kernel.touches[z]) && !(x + 1..=z).any(|y| met[y]) {
                out.push((x, z));
            }
        }
    }
    out
}

fn kernels() -> Vec<Kernel> {
    vec![exchange(8), private(8), reduction(), prefix(), atomics(8), single(), branch()]
}

/// Every pair of accesses that can conflict between two threads keeps a meeting between them,
/// with the switch and without; the switch makes no more meetings than the old rule, and
/// none in the kernel whose threads keep to their own bytes.
#[test]
fn split_lds_meetings_order_every_conflict() {
    for kernel in kernels() {
        let slow = build(&kernel, false, false);
        let fast = build(&kernel, true, false);
        assert!(slow.meetings[0] > 0, "{}: not split ({:?})", kernel.name, slow.meetings);
        assert!(
            fast.meetings[0] <= slow.meetings[0],
            "{}: {} meetings with the switch, {} without",
            kernel.name,
            fast.meetings[0],
            slow.meetings[0]
        );
        if kernel.branchy {
            continue;
        }
        for (b, what) in [(&slow, "without"), (&fast, "with")] {
            let open = unordered(&kernel, b);
            assert!(open.is_empty(), "{} {what} the switch: accesses not ordered {open:?}", kernel.name);
        }
    }
    let (slow, fast) = (build(&private(8), false, false), build(&private(8), true, false));
    assert_eq!(fast.meetings[0], 0, "private: {:?} (without the switch {:?})", fast.meetings, slow.meetings);
    let (slow, fast) = (build(&atomics(8), false, false), build(&atomics(8), true, false));
    assert_eq!(fast.meetings[0], 2, "atomics: {:?} (without the switch {:?})", fast.meetings, slow.meetings);
    let (slow, fast) = (build(&single(), false, false), build(&single(), true, false));
    assert_eq!(fast.meetings[0], 1, "single: {:?} (without the switch {:?})", fast.meetings, slow.meetings);
}

/// The checker sees a meeting left out that is needed: with none made, the kernels that
/// exchange between the halves show unordered pairs.
#[test]
fn split_lds_checker_sees_a_missing_meeting() {
    for kernel in [exchange(2), reduction(), prefix(), atomics(2)] {
        let b = build(&kernel, true, true);
        assert_eq!(b.meetings[0], 0, "{}", kernel.name);
        assert!(!unordered(&kernel, &b).is_empty(), "{}: the checker saw nothing", kernel.name);
    }
}

fn buffer(device: &ID3D12Device, bytes: u64, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
    let props = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: if heap == D3D12_HEAP_TYPE_DEFAULT {
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        } else {
            D3D12_RESOURCE_FLAG_NONE
        },
        ..Default::default()
    };
    let mut r: Option<ID3D12Resource> = None;
    // SAFETY: valid descriptions and out pointer.
    unsafe { device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r) }
        .expect("CreateCommittedResource");
    r.expect("a buffer")
}

/// Runs `shader` over `groups` groups, `times` dispatches; the counters' two dwords (wrong
/// reads, lanes run). The table's descriptor is a raw view of the counters at heap slot 0;
/// every other root view the translation declares reads zeros.
fn run(host: &Host, shader: &HostShader, groups: u32, times: u32) -> Result<[u32; 2], String> {
    let (root, pso) = host.compute_pipeline(shader)?;
    let device = &host.device;
    let e = |e: windows::core::Error| e.to_string();
    // SAFETY: D3D12 calls on live objects with valid descriptions; the list's resources
    // outlive its execution (waited for below).
    unsafe {
        let queue: ID3D12CommandQueue = device
            .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
            .map_err(e)?;
        let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(e)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).map_err(e)?;
        let target = buffer(device, 256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        let zeros = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
        let back = buffer(device, 8, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
        let heap: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 4,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .map_err(e)?;
        let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_UAV { FirstElement: 0, NumElements: 64, Flags: D3D12_BUFFER_UAV_FLAG_RAW, ..Default::default() },
            },
        };
        device.CreateUnorderedAccessView(&target, None, Some(&uav), heap.GetCPUDescriptorHandleForHeapStart());
        list.SetDescriptorHeaps(&[Some(heap.clone())]);
        list.SetComputeRootSignature(&root);
        list.SetPipelineState(&pso);
        // Root views after the user data, by slot then kind, as `Host::root_signature_for`
        // declares them.
        let mut views: Vec<(u8, u8)> = shader
            .root_cbvs
            .iter()
            .map(|&r| (r, 0))
            .chain(shader.root_srvs.iter().map(|&r| (r, 1)))
            .chain(shader.root_uavs.iter().map(|&r| (r, 2)))
            .collect();
        views.sort_unstable();
        views.dedup();
        let mut scratch = Vec::new();
        for (n, &(_, kind)) in views.iter().enumerate() {
            let param = 1 + n as u32;
            match kind {
                0 => list.SetComputeRootConstantBufferView(param, zeros.GetGPUVirtualAddress()),
                1 => list.SetComputeRootShaderResourceView(param, zeros.GetGPUVirtualAddress()),
                _ => {
                    let b = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                    list.SetComputeRootUnorderedAccessView(param, b.GetGPUVirtualAddress());
                    scratch.push(b);
                }
            }
        }
        let mut ud = vec![0u32; shader.user_data_dwords().max(1) as usize];
        for u in &shader.user_data {
            ud[u.index as usize] = match (u.root, u.slot) {
                (RootType::Constants, 0) | (RootType::Table, 1) => 0,
                // (the first group's number, and the host's zero)
                (RootType::Other(super::USER_GROUP_BASE | super::USER_ZERO), 0) => 0,
                other => return Err(format!("unexpected user data {other:?}")),
            };
        }
        list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
        for _ in 0..times {
            list.Dispatch(groups, 1, 1);
            let uav_barrier = D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                        pResource: std::mem::transmute_copy(&target),
                    }),
                },
            };
            list.ResourceBarrier(&[uav_barrier]);
        }
        let to_copy = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: std::mem::transmute_copy(&target),
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    StateAfter: D3D12_RESOURCE_STATE_COPY_SOURCE,
                }),
            },
        };
        list.ResourceBarrier(&[to_copy]);
        list.CopyBufferRegion(&back, 0, &target, 0, 8);
        list.Close().map_err(e)?;
        queue.ExecuteCommandLists(&[Some(list.cast().map_err(e)?)]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(e)?;
        queue.Signal(&fence, 1).map_err(e)?;
        let start = std::time::Instant::now();
        while fence.GetCompletedValue() < 1 {
            if let Err(err) = device.GetDeviceRemovedReason() {
                return Err(format!("device removed: {err}"));
            }
            if start.elapsed().as_secs() > 60 {
                return Err("the dispatches did not complete".to_owned());
            }
            std::thread::yield_now();
        }
        let mut p = std::ptr::null_mut();
        back.Map(0, None, Some(&mut p)).map_err(e)?;
        let out = std::slice::from_raw_parts(p.cast::<u32>(), 2);
        let out = [out[0], out[1]];
        back.Unmap(0, None);
        Ok(out)
    }
}

const GROUPS: u32 = 4096;
const TIMES: u32 = 4;

/// The hardware adapter, or `None` (no card: the card tests have nothing to run on).
fn card() -> Option<Host> {
    match Host::new() {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("split LDS on the card: skipped ({e})");
            None
        }
    }
}

/// On the card, every kernel reads what the console would, with the switch and without.
#[test]
fn split_lds_kernels_on_the_card_read_what_the_console_does() {
    let _lock = GPU_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(host) = card() else { return };
    for kernel in kernels() {
        for fast in [false, true] {
            let b = build(&kernel, fast, false);
            let [wrong, lanes] = run(&host, &b.shader, GROUPS, TIMES).unwrap_or_else(|e| panic!("{}: {e}", kernel.name));
            assert_eq!(lanes, THREADS * GROUPS * TIMES, "{} (switch {fast}): lanes run", kernel.name);
            assert_eq!(wrong, 0, "{} (switch {fast}): wrong reads, meetings {:?}", kernel.name, b.meetings);
        }
    }
}

/// With every meeting left out, the card shows the reads they order: each kernel that passes
/// values between the halves reads wrong somewhere (on an RTX 5080, 621.01: millions of wrong
/// reads in the exchange, hundreds of thousands in the others).
#[test]
fn split_lds_card_shows_the_meetings_are_needed() {
    let _lock = GPU_TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(host) = card() else { return };
    let mut seen = Vec::new();
    for kernel in [exchange(32), branch(), prefix(), reduction()] {
        let b = build(&kernel, true, true);
        let [wrong, lanes] = run(&host, &b.shader, GROUPS, TIMES).unwrap_or_else(|e| panic!("{}: {e}", kernel.name));
        assert_eq!(lanes, THREADS * GROUPS * TIMES, "{}: lanes run", kernel.name);
        eprintln!("split LDS, no meetings: {} read wrong {wrong} times", kernel.name);
        seen.push((kernel.name, wrong));
    }
    assert!(seen.iter().all(|&(_, w)| w > 0), "a kernel read right without its meetings: {seen:?}");
}

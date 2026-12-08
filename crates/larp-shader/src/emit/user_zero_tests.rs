//! The host's zero added to each user-data row on NVIDIA (`super::super::shader::USER_ZERO`,
//! larpcity/larp#2811 by cafeoh, tests by PoPoGH from #3112). A module of its own: `lower.rs`
//! is near the repository's size limit.

use super::{Lowered, Parts, SigElement, TEST_HOST_NVIDIA, TEST_USER_ZERO, lower, user_zero_for};
use crate::emit::USER_ZERO;
use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
use crate::{io, ir, resource, structure};

const S_ENDPGM: u32 = 0xBF81_0000;

/// SOP1 `s_mov_b32 sdst, src0`.
const fn s_mov_b32(sdst: u8, src0: u8) -> u32 {
    0xBE80_0000 | (sdst as u32) << 16 | 0x03 << 8 | src0 as u32
}

/// SMEM `s_load_dwordx4 s[dst:dst+3], s[base:base+1], 0` (soffset = null).
const fn s_load_dwordx4(dst: u8, base: u8) -> [u32; 2] {
    [0x3D << 26 | 0x02 << 18 | (dst as u32) << 6 | (base as u32 >> 1), 125 << 25]
}

/// VOP1 `op vdst, src0` (`src0`: 0..105 = SGPR, 256..511 = VGPR).
const fn vop1(op: u16, vdst: u8, src0: u16) -> u32 {
    0x7E00_0000 | (vdst as u32) << 17 | (op as u32) << 9 | (src0 as u32 & 0x1FF)
}

/// MUBUF `buffer_store_dword vdata, off, s[srsrc:srsrc+3], 0 offset:byte_off`.
const fn buffer_store_dword(vdata: u8, srsrc: u8, byte_off: u16) -> [u32; 2] {
    [
        0x38 << 26 | 0x1C << 18 | (byte_off as u32 & 0xFFF),
        0x80 << 24 | ((srsrc as u32 >> 2) & 0x1F) << 16 | (vdata as u32) << 8,
    ]
}

fn lower_native(native: &NativeProgram, outputs: Vec<SigElement>) -> Lowered {
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
    let io = io::raise(&p, native).expect("io::raise");
    lower(&Parts {
        native,
        p: &p,
        st: &st,
        io: &io,
        res: &res,
        inputs: Vec::new(),
        outputs,
        prims: Vec::new(),
        mesh_stride: 0,
    })
    .expect("lower")
}

/// A compute program that reads its four root constants (user data 0 to 3, row 0) and its
/// UAV table (user data 4, row 1), and stores to the UAV.
fn lower_cs() -> Lowered {
    let mut words = vec![s_mov_b32(5, 0x80)];
    words.extend_from_slice(&s_load_dwordx4(8, 4));
    words.extend((0..4u8).map(|i| vop1(0x001, i + 1, u16::from(i))));
    words.extend_from_slice(&buffer_store_dword(1, 8, 0));
    words.push(S_ENDPGM);
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 8,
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
        io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [1, 1, 1] }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        postfx: Vec::new(),
    };
    lower_native(&native, Vec::new())
}

/// [`lower_cs`] with user-data rows adding the host's zero (`wanted`) or not.
fn lower_cs_with_user_zero(wanted: bool) -> Lowered {
    TEST_USER_ZERO.set(Some(wanted));
    let lowered = lower_cs();
    TEST_USER_ZERO.set(None);
    lowered
}

/// A pixel program that reads its four root constants (user data 0 to 3, `s0..s3`) and
/// writes them to its target, lowered on a host that is NVIDIA's (`nvidia`) or not: the
/// stage and vendor go through `user_zero_wanted` as on a real host.
fn lower_user_data_ps(nvidia: bool) -> Lowered {
    // v_mov_b32 v4..v7, s0..s3; exp mrt0 v4, v5, v6, v7 done vm
    let mut words: Vec<u32> = (0..4u8).map(|i| vop1(0x001, 4 + i, u16::from(i))).collect();
    words.extend_from_slice(&[0xF800_180F, 0x0706_0504, S_ENDPGM]);
    let native = NativeProgram {
        stage: HwStage::Ps,
        wave64: false,
        vgprs: 8,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: 4,
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used: Vec::new(),
        io: StageIo::Ps { inputs: Vec::new(), input_addr: 0, db_shader_control: 0, patches: Vec::new() },
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        postfx: Vec::new(),
    };
    let target = SigElement {
        name: "SV_Target".into(),
        index: 0,
        kind: 16,
        comp: 9,
        interp: 0,
        row: Some(0),
        col: 0,
        cols: 4,
        usage: 15,
        half: false,
    };
    TEST_HOST_NVIDIA.set(Some(nvidia));
    let lowered = lower_native(&native, vec![target]);
    TEST_HOST_NVIDIA.set(None);
    lowered
}

/// The user-data reads of `l` (its loads but the zero's own), as (row, whether the row is
/// `row + USER_ZERO`), checking that every added value is the same one (the zero, loaded
/// once, at a constant row).
fn user_reads(l: &Lowered) -> Vec<(i64, bool)> {
    let added: std::collections::BTreeSet<_> = l.user_rows.iter().filter_map(|&(_, z)| z).collect();
    assert!(added.len() <= 1, "one zero, added to each row: {:?}", l.user_rows);
    let zero_loads = l.user_rows.iter().filter(|&&(_, z)| z.is_none()).count();
    let mut reads: Vec<_> = l.user_rows.iter().map(|&(row, z)| (row, z.is_some())).collect();
    if !added.is_empty() {
        // The zero's own load is the one at a constant row (and only that one).
        assert_eq!(zero_loads, 1, "a read left at its constant row: {:?}", l.user_rows);
        reads.retain(|&(_, adds)| adds);
    }
    reads
}

#[test]
fn user_data_rows_add_the_host_zero() {
    // When wanted, every user-data read adds the host's zero dword to its row (`USER_ZERO`,
    // #433): the program reads several user-data dwords and asks for the zero once.
    let zero = RootType::Other(USER_ZERO);
    let on = lower_cs_with_user_zero(true);
    assert_eq!(on.user_data.iter().filter(|u| u.root == zero).count(), 1, "{:?}", on.user_data);
    assert!(on.user_data.iter().any(|u| u.root != zero), "{:?}", on.user_data);
    // Otherwise the translation is the one without it: no zero dword, the same DXIL as
    // with the host's own choice for a compute program (never wanted).
    let off = lower_cs_with_user_zero(false);
    assert!(off.user_data.iter().all(|u| u.root != zero), "{:?}", off.user_data);
    assert_eq!(off.dxil, lower_cs().dxil);
}

#[test]
fn each_user_data_row_adds_the_host_zero() {
    // The rows themselves, not only the zero dword being asked for: with the zero wanted,
    // every user-data read of the lowered IR loads at `row + USER_ZERO`, and none does
    // without it. Without the `add` the reads would stay at the constant rows the driver
    // can see (#433). (The IR is checked before its clean-up, which folds `0 + zero` and
    // merges equal loads, so the emitted DXIL no longer shows one `add` per read.)
    let (on, off) = (lower_cs_with_user_zero(true), lower_cs_with_user_zero(false));
    let (on, off) = (user_reads(&on), user_reads(&off));
    let rows = |r: &[(i64, bool)]| r.iter().map(|&(row, _)| row).collect::<Vec<_>>();
    assert!(rows(&on).iter().collect::<std::collections::BTreeSet<_>>().len() >= 2, "reads on more than one row: {on:?}");
    assert!(on.iter().all(|&(_, adds)| adds), "{on:?}");
    assert_eq!(rows(&on), rows(&off));
    assert!(off.iter().all(|&(_, adds)| !adds), "{off:?}");
}

#[test]
fn an_nvidia_pixel_program_adds_the_host_zero_to_each_row() {
    // A graphics stage through the real predicate: on an NVIDIA host the pixel program
    // asks for the zero once and loads each of its four root constants at `row + zero`;
    // on another host it is translated as before, with no zero and no `add`.
    let zero = RootType::Other(USER_ZERO);
    let (nv, other) = (lower_user_data_ps(true), lower_user_data_ps(false));
    assert_eq!(nv.user_data.iter().filter(|u| u.root == zero).count(), 1, "{:?}", nv.user_data);
    assert_eq!(user_reads(&nv), [(0, true); 4], "{:?}", nv.user_rows);
    assert!(other.user_data.iter().all(|u| u.root != zero), "{:?}", other.user_data);
    assert_eq!(user_reads(&other), [(0, false); 4], "{:?}", other.user_rows);
    // The vendor alone does not turn it on for compute: the same NVIDIA predicate leaves
    // a compute program as it was.
    TEST_HOST_NVIDIA.set(Some(true));
    let cs = lower_cs();
    TEST_HOST_NVIDIA.set(None);
    assert!(cs.user_data.iter().all(|u| u.root != zero), "{:?}", cs.user_data);
    assert!(cs.user_rows.iter().all(|&(_, z)| z.is_none()), "{:?}", cs.user_rows);
}

#[test]
fn user_zero_is_for_nvidia_graphics_stages_only() {
    for (nvidia, stage, wanted) in [
        (true, HwStage::Ps, true),
        (true, HwStage::Ms, true),
        (true, HwStage::Vs, true),
        (true, HwStage::Cs, false),
        (false, HwStage::Ps, false),
        (false, HwStage::Ms, false),
        (false, HwStage::Cs, false),
    ] {
        assert_eq!(user_zero_for(nvidia, stage), wanted, "nvidia {nvidia}, {stage:?}");
    }
}

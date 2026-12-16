//! Xbox Series shaders to host shaders.
//!
//! An Xbox Series shader is a standard DXBC container ([`dxbc`]). Its `DXIL`
//! part ([`dxil`]) may carry Xbox additions around the LLVM bitcode: an
//! `XDAT` table before it indexing blobs after it, among them `xbop`
//! (compiler options) and the zlib-compressed GFX10 code. The bitcode may use
//! console-only intrinsics, so the GFX10 code is translated in general.

pub mod bvh;
pub mod dxbc;
pub mod dxil;
pub mod emit;
pub mod gfx10;
pub mod io;
pub mod ir;
pub mod native;
pub mod resource;
pub mod spill;
pub mod structure;
mod tile_alloc;

pub use dxbc::{Container, FourCC, Part};
pub use dxil::{DxilProgram, ShaderKind, XboxExtras};
pub use native::{
    HwStage, NativeProgram, ResourceType, RootParam, RootType, UsedResource, native_programs,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShaderError {
    #[error("not a DXBC container")]
    NotDxbc,
    #[error("malformed shader: {0}")]
    Malformed(&'static str),
    #[error("GFX10 code at {offset:#x}: {reason}")]
    Isa { offset: usize, reason: &'static str },
    /// Valid code the translator cannot handle yet: an opcode name or a construct.
    #[error("GFX10 code at {offset:#x}: {what} is not supported")]
    Unsupported { offset: usize, what: &'static str },
}

/// The translator's own sources, by which translations kept on disk tell
/// whether this translator made them (`larp-gpu` `shader_cache`): a
/// rebuild that changed no file here keeps them (the fork larp-amd,
/// 4436f8f1). Every source file of the crate but the data files of the
/// rules by hash (`emit/by_hash/*.rs` and `emit/sites/table.rs`, the
/// tables read by the code of `emit::by_hash` and `emit::sites`): each
/// translation is kept by what of them applies to its program instead
/// ([`emit::rules_for`]).
pub fn sources() -> &'static [&'static str] {
    &[
        include_str!("bvh.rs"),
        include_str!("dxbc.rs"),
        include_str!("dxil.rs"),
        include_str!("emit/alike.rs"),
        include_str!("emit/bitcode.rs"),
        include_str!("emit/bitcode/d2.rs"),
        include_str!("emit/bitcode/fastfp.rs"),
        include_str!("emit/bitcode/opt.rs"),
        include_str!("emit/bitcode/opt/vodka.rs"),
        include_str!("emit/bitcode/opt/vodka/lanes.rs"),
        include_str!("emit/bitcode/opt/vodka/scan.rs"),
        include_str!("emit/bitcode/opt/vodka/tests.rs"),
        include_str!("emit/bitcode/pairs.rs"),
        include_str!("emit/buffer_tests.rs"),
        include_str!("emit/by_hash.rs"),
        include_str!("emit/container.rs"),
        include_str!("emit/counted.rs"),
        include_str!("emit/f16native.rs"),
        include_str!("emit/halves.rs"),
        include_str!("emit/host.rs"),
        include_str!("emit/interphigh.rs"),
        include_str!("emit/lanes.rs"),
        include_str!("emit/intersect.rs"),
        include_str!("emit/levers.rs"),
        include_str!("emit/lower.rs"),
        include_str!("emit/lower/perm.rs"),
        include_str!("emit/lower/rcp.rs"),
        include_str!("emit/lower/nancount.rs"),
        include_str!("emit/lower/nanexact.rs"),
        include_str!("emit/lower/tminbias.rs"),
        include_str!("emit/lower/valu.rs"),
        include_str!("emit/made.rs"),
        include_str!("emit/meshexact.rs"),
        include_str!("emit/mod.rs"),
        include_str!("emit/own_bits.rs"),
        include_str!("emit/postfx.rs"),
        include_str!("emit/rect.rs"),
        include_str!("emit/rayquery.rs"),
        include_str!("emit/sampler.rs"),
        include_str!("emit/shader.rs"),
        include_str!("emit/sites.rs"),
        include_str!("emit/threading.rs"),
        include_str!("emit/validator.rs"),
        include_str!("emit/wave.rs"),
        include_str!("gfx10/fields.rs"),
        include_str!("gfx10/mod.rs"),
        include_str!("gfx10/opcodes.rs"),
        include_str!("gfx10/sp3.rs"),
        include_str!("io.rs"),
        include_str!("ir.rs"),
        include_str!("ir/tests.rs"),
        include_str!("lib.rs"),
        include_str!("native.rs"),
        include_str!("resource.rs"),
        include_str!("spill.rs"),
        include_str!("structure.rs"),
        include_str!("tile_alloc.rs"),
    ]
}

/// The switches the translation of a shader reads (`LARP_...`): part of
/// what a kept translation was made with.
pub const SWITCHES: &[&str] = &[
    "LARP_AUTO_ALIKE",
    "LARP_BARRIER_UAV",
    "LARP_BFE_NATIVE",
    "LARP_BVH_FENCES",
    "LARP_CLASS_SHORT",
    "LARP_COLOUR_GUARD",
    "LARP_CONSTANTS_CACHED",
    "LARP_CVT_SATURATE",
    "LARP_DXIL_EXACT",
    "LARP_DXIL_OPT",
    "LARP_DXIL_SALT",
    "LARP_EXEC_LOAD_SKIPS",
    "LARP_FAST_FP",
    "LARP_F16_NATIVE",
    "LARP_FAULT_COLD",
    "LARP_I64_COMPARE_DWORDS",
    "LARP_INTERP_HIGH_HALF",
    "LARP_ISA_EXACT",
    "LARP_JOIN_EDGES",
    "LARP_LEGACY_FINITE",
    "LARP_LEGACY_MUL",
    "LARP_LEGACY_NEUTRAL",
    "LARP_LOOP_EXIT",
    "LARP_LOOP_REPORT",
    "LARP_MAD64_CARRY_DWORDS",
    "LARP_MESH_EDGE_FLAGS",
    "LARP_MESH_EXACT",
    "LARP_MESH_FOLD",
    "LARP_MINMAX_NONZERO",
    "LARP_MOVREL_WATERFALL",
    "LARP_MUL_PLAIN",
    "LARP_NAN_COUNT",
    "LARP_NAN_EXACT",
    "LARP_NAN_SCRUB",
    "LARP_NO_LIVE_QUADS",
    "LARP_NV_USER_ZERO",
    "LARP_PAIR_HAZARDS",
    "LARP_RCP_ROUNDED",
    "LARP_RT_TMIN_BIAS",
    "LARP_RT_TMIN_CLAMP",
    "LARP_SHADER_D2",
    "LARP_SHADER_D2_PASSES",
    "LARP_SHADER_FLAGS_EXACT",
    "LARP_SHADER_LOOP_LIMIT",
    "LARP_SHADER_OPT",
    "LARP_SHADOW_RAYS_LDS_GUARD",
    "LARP_SHIFT_FOLD",
    "LARP_SHIFT_MAX",
    "LARP_SHIFT_PACKED",
    "LARP_SMEM_VEC",
    "LARP_SPLIT_LDS_FAST",
    "LARP_T252_ONCE",
    "LARP_TABLE_HOIST",
    "LARP_TABLE_UNCLAMPED",
    "LARP_TILED_GUARD",
    "LARP_TILE_ALLOC_PATCH",
    "LARP_TILE_BALANCE_CAP",
    "LARP_UNSPILL_FALLBACK",
    "LARP_VODKA_PASSES",
    "LARP_W32_DST_READS",
];

//! DXIL emission (decision 0003, step 3): a console vertex, pixel, compute
//! or mesh shader as a PC DXIL container (SM 6.6) that host D3D12 accepts.
//! Compute shaders keep the console's thread-group size; one that depends
//! on the lane layout (cross-lane operations) declares the console's wave
//! size (`WaveSize`), so the host device must support it.
//!
//! What the host binds for a translated shader ([`HostShader`]):
//!
//! * **User data** at `b0, space 0` (32-bit root constants or a constant
//!   buffer, per stage): dword `index` holds a root parameter's value, as
//!   [`UserData`] lists. A root-constant dword is the constant. A view
//!   table (CBV/SRV/UAV) is the byte offset of its list in
//!   `t<`[`SLOT_TABLES`]`>` times 8 (below); a sampler table is the byte
//!   offset of its first descriptor in its heap, the descriptor index times
//!   16 (the console's descriptor size). The code adds offsets in the
//!   console's units (32 bytes a view descriptor, 16 a sampler). The heap
//!   bases of dynamic resources are 0 and not listed.
//! * **Descriptors** through SM 6.6 `ResourceDescriptorHeap[]` and
//!   `SamplerDescriptorHeap[]`. The root signature needs
//!   `CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED` and `SAMPLER_HEAP_DIRECTLY_INDEXED`.
//!   - A view descriptor loaded through a root parameter of type `Table` is
//!     the view at the heap slot the host wrote in dword (address / 32) of
//!     the raw buffer `t<`[`SLOT_TABLES`]`>` in [`ROOT_CBV_SPACE`] (listed
//!     in [`HostShader::root_srvs`]): the stage's lists of host view slots,
//!     one per view table.
//!   - A table's constant view is no descriptor of its own: the dword of
//!     its list says where its constants lie, in the raw view of the title
//!     memory the card reads in place ([`heap_view_slot`], by offset:
//!     [`CONSTANTS_IN_HEAP`]) or at the start of a raw view the host made
//!     for them, and the scalar loads of the console code read raw bytes
//!     there.
//!   - A sampler descriptor through a table, and any descriptor through the
//!     heap itself (root types `ResourceHeap`, `SamplerHeap`: an index the
//!     program computes), is at the index the console address gives: the
//!     host heaps keep the title's order for the title's own slots. A
//!     computed view index is clamped to [`view_title_limit`], the null
//!     slot that ends the title's slots in the host heap.
//! * **Immediate samplers** as static samplers `s<n>, space 0`, `n` the
//!   position in [`HostShader::samplers`] (the console sampler words) and
//!   [`HostShader::static_samplers`] (the same decoded into a D3D12 static
//!   sampler description). Comparison sampling: an
//!   immediate sampler it uses has a comparison filter there (bit 0x80);
//!   a heap sampler it uses must be a comparison sampler on the host.
//! * **Root CBVs and root SRVs** (raw buffers) as root descriptors
//!   `b<i>` / `t<i>` in [`ROOT_CBV_SPACE`], `i` the title's root parameter
//!   index ([`HostShader::root_cbvs`], [`HostShader::root_srvs`]); the
//!   address the title sets is the buffer's.
//! * **Vertex fetch**. The title's mesh and
//!   vertex programs fetch vertices themselves with typed-format loads
//!   (`tbuffer_load_format_*`): the format (8_8_8_8 unorm, 16_16 snorm,
//!   2_10_10_10 unorm, 8_8_8_8 and 16_16_16_16 uint...) is in the
//!   instruction, so the translation reads raw bytes and converts them
//!   itself. Their descriptors are built around a root SRV (stride 1, no
//!   record limit): the host binds the root SRV `t<slot>` above with the
//!   address the title sets, nothing more. The vertex index, the stride
//!   and the attribute offset are the shader's own arithmetic on data in
//!   that buffer (per-stream headers), not descriptor fields.
//! * **Buffer views in the heap** are declared by how the shader reads
//!   them: raw (ByteAddressBuffer) for dword loads and stores, atomics and
//!   typed-format loads without an index; structured with the used-resource
//!   entry's stride when indexed; typed with four 32-bit float channels for
//!   `buffer_load_format_*` and `buffer_store_format_*`. The host's view at
//!   that index must be of that kind and start at the console descriptor's
//!   base address (raw: `R32_TYPELESS` with the raw flag), whatever kind the
//!   title's view description says. Typed-format loads from heap
//!   descriptors (1,024 world compute programs, ray-tracing material
//!   resolves) read raw views this way.
//!
//! * **Texture atomics** use a scalar integer UAV. The host binds R32_UINT
//!   for 32-bit operations and R32G32_UINT for 64-bit operations. The latter
//!   require SM 6.6 atomic support on typed and descriptor-heap resources.
//!
//! Entry points: [`translate`] (container bytes as the title passes them
//! at pipeline creation → [`HostShader`]), [`emit`] (the same with the
//! earlier stages already run). The root constants of each stage must
//! cover [`HostShader::user_data_dwords`]. Stability: these types and the
//! binding scheme are what pipeline creation builds on; changes are
//! announced.
//! * **Signatures** as the console container has them (same semantics,
//!   registers and masks), so the input layout and stage linking are the
//!   title's; pixel outputs are plain 32-bit values.
//! * **Mesh shaders** ([`HwStage::Ms`], `ms_6_6`): user data and
//!   descriptors as above (the root constants visible to the mesh stage);
//!   the pipeline is a mesh pipeline (pipeline-state stream, no input
//!   layout) with the title's pixel shader. The thread group is the
//!   console's in lanes (`[numthreads]` in the DXIL), the vertex and
//!   primitive maxima its own, triangles only, no wave size required. The
//!   console numbers groups in x only: the draw path passes the title's
//!   count as `DispatchMesh(x, 1, 1)`. Per-primitive outputs (`PSG1`) are
//!   the console's, without `SV_PrimitiveID` and `SV_CullPrimitive` (the
//!   console never exports them).
//! * **Rectangle lists** ([`rect_list_gs`], `gs_6_6`): the console draws a
//!   rectangle from three vertices; the host has no such topology. A
//!   pipeline the title makes for rectangles (topology type 19) gets a
//!   geometry shader of ours between the translated vertex and pixel
//!   shaders and draws triangle lists with the title's own vertex counts.
//!   It binds nothing.

mod alike;
#[cfg(test)]
mod approx_survey;
mod bitcode;
/// Typed buffer accesses run on the host GPU (normalized codes, d16 data).
#[cfg(test)]
mod buffer_tests;
pub(crate) mod by_hash;
pub use by_hash::{code_key, rules_for, shadow_atlas_layout};
pub mod sites;
mod container;
mod counted;
#[cfg(any(feature = "host", all(test, windows)))]
pub mod host;
mod f16native;
pub use f16native::{f16_form_name, f16_host_form, set_host_driver};
mod interphigh;
#[cfg(test)]
mod lds_survey;
mod lower;
mod made;
mod own_bits;
mod postfx;
mod rect;
mod sampler;
mod shader;
/// Console wave64 programs with LDS in two host waves of 32, checked and run on the card.
#[cfg(all(test, windows))]
mod split_lds_tests;
mod threading;
pub mod validator;
mod wave;

use crate::dxbc::{Container, FourCC};
use crate::native::{HwStage, NativeProgram, RootType};
use crate::{ShaderError, io, ir, resource, structure};

pub use sampler::StaticSampler;
pub use lower::{host_uses_wave32, pin_droppable, set_host_max_wave, set_host_min_wave, with_shift_max, with_t252_once};
pub use lower::nancount::{NAN_TABLE, SLOT_NAN_COUNTS, nan_count_on, slots as nan_slots};
pub use rect::rect_list_gs;
pub use interphigh::{InterpHigh, interp_high_half, interp_high_half_setting, summary as interp_high_half_summary};
pub use shader::{
    BYTES_IN_HEAP, CONSTANTS_IN_HEAP, CONSTANTS_REACH, MEMORY_FAULTS, MEMORY_PAGES, ROOT_CBV_SPACE, SAMPLER_SPACE, SLOT_FAULTS, SLOT_MEMORY, SHIFT_STRUCTURE, SLOT_SHIFTS, SLOT_STRIDES,
    SLOT_STRIDES_COUNT, SLOT_TABLES, SLOT_CONSTANTS, CONSTANTS_VIEWS, CONSTANTS_DIRECT_END, USER_CONSTANTS_SKEW,
    constants_cached_on, is_constants_slot, PACKED_SHIFT_MASK, pack_table_word, shift_packed_on, table_word_slot, USER_DATA_SPACE, USER_GROUP_BASE, USER_MEMORY_BASE, USER_QUAD_MASK, USER_ZERO,
    USER_VIEW_ADDRESS, USER_VIEW_BIAS, VIEW_INTEGER, VIEW_SIGNED, VIEW_STRIDE_BITS, heap_view_slot, set_view_heap_limit, set_view_title_limit, view_heap_limit, view_title_limit,
};
pub use shader::{LOOP_REPORT_ENTRIES, loop_report_read, loop_report_slot};

/// The loop limit without an override: 2^20.
pub const DEFAULT_LOOP_LIMIT: u32 = lower::LOOP_LIMIT;

/// The iteration count after which a translated loop is left, per lane and
/// per entry into the loop: [`DEFAULT_LOOP_LIMIT`].
///
/// With the `diagnostics` feature, `LARP_SHADER_LOOP_LIMIT` (decimal or
/// `0x` hex, at least 1) sets it instead. A loop that hits the limit in
/// every lane of a full-screen pass still runs for seconds (2^20 times a
/// 4K screen is about 10^13 iterations); a much lower limit shows whether
/// such loops are what makes a frame slow. The value is part of the
/// translation, so the shader cache must key on it (`larp-gpu`'s does).
pub fn loop_limit() -> u32 {
    static LIMIT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        if cfg!(feature = "diagnostics") {
            parse_loop_limit(std::env::var("LARP_SHADER_LOOP_LIMIT").ok().as_deref())
        } else {
            lower::LOOP_LIMIT
        }
    })
}

/// Whether a lane stopped by the iteration limit ([`loop_limit`]) says so:
/// with the `diagnostics` feature and `LARP_LOOP_REPORT` set (not `0`),
/// the back edge that stops it stores the program's hash and the loop
/// header's console offset into the host's report buffer
/// ([`loop_report_slot`], `shader::Shader::report_loop`), and the host says
/// each loop once (`larp-gpu`'s `loopreport`). So one run names every
/// program whose loop ends at the limit and not by its own test: a
/// translation that does not end (a value two host waves do not share), or
/// a count read from data the host has not got. The store changes the
/// translation, so the switch is part of the shader cache's key
/// ([`crate::SWITCHES`]); a pixel program with it writes a view, which the
/// card may run without early depth tests.
pub fn loop_report() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        cfg!(feature = "diagnostics") && std::env::var_os("LARP_LOOP_REPORT").is_some_and(|v| v != "0")
    })
}

/// Whether this process runs under Wine (ntdll exports `wine_get_version`), as `larp-gpu`'s
/// `host::on_wine` tells: the AMD switches below were measured on Windows only.
fn on_wine() -> bool {
    static WINE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WINE.get_or_init(|| {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
            // SAFETY: plain lookups in ntdll, always loaded.
            unsafe {
                let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
                !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
            }
        }
        #[cfg(not(windows))]
        {
            false
        }
    })
}

/// AMD's PCI vendor id.
const AMD: u32 = 0x1002;

/// The host GPU's PCI vendor id (0x1002 AMD, 0x10DE NVIDIA, 0x8086 Intel; 0 not known): set by
/// `larp-gpu` when the host device is made, before the first translation.
static HOST_VENDOR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Tells the translator the host GPU's PCI vendor id, for the AMD switches below.
pub fn set_host_vendor(id: u32) {
    HOST_VENDOR.store(id, std::sync::atomic::Ordering::Relaxed);
}

/// What this fork (`opt/7800x3d`) translates differently by default, for the start's line:
/// the f16 narrowing's form (`LARP_F16_NATIVE`) and the default-on levers. Call it after
/// [`set_host_vendor`] and [`set_host_driver`].
pub fn fork_translation_line() -> String {
    format!("f16 narrowing {}; {}", f16_form_name(), lower::fork_line())
}

/// The host GPU's PCI vendor id ([`set_host_vendor`]; 0 not known).
pub(crate) fn host_vendor() -> u32 {
    HOST_VENDOR.load(std::sync::atomic::Ordering::Relaxed)
}

/// The default of a switch for AMD's D3D12 shader compiler: what is asked (`1` / `0`), else on
/// where the host GPU is AMD's on Windows (never measured under vkd3d-proton), off elsewhere.
fn amd_default(asked: Option<bool>, vendor: u32, wine: bool) -> bool {
    asked.unwrap_or(vendor == AMD && !wine)
}

/// Whether this host's graphics stages add the host's zero to their user-data rows
/// ([`USER_ZERO`] says why): on an NVIDIA card, unless `LARP_NV_USER_ZERO=0`. Part of the
/// translation: the shader cache keys on it (and the switch is in [`crate::SWITCHES`]).
pub fn nv_user_zero() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    HOST_VENDOR.load(std::sync::atomic::Ordering::Relaxed) == 0x10DE
        && !*OFF.get_or_init(|| std::env::var("LARP_NV_USER_ZERO").is_ok_and(|v| v.trim() == "0"))
}

/// A switch for AMD's compiler ([`amd_default`]); `asked` keeps what the environment says.
fn amd_switch(asked: &std::sync::OnceLock<Option<bool>>, name: &str) -> bool {
    let asked = *asked.get_or_init(|| match std::env::var(name).ok().as_deref().map(str::trim) {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    });
    amd_default(asked, HOST_VENDOR.load(std::sync::atomic::Ordering::Relaxed), on_wine())
}

/// `LARP_LOOP_EXIT`: a loop whose back edge is a block of its own (a latch reached from one
/// branch whose other side leaves the loop) meets its iteration limit ([`loop_limit`]) in that
/// branch and leaves through the loop's own exit, as a loop whose branch goes straight back
/// already does, instead of returning from the program at the latch. That return inside each
/// loop made AMD's compiler keep the values of the whole program live through its loops
/// (CS_Gather_Classified_19: 256 VGPRs and spills, 144 without). A lane stopped by the limit
/// then goes on after the loop (a pixel lane is no longer discarded there). On by default on
/// AMD cards on Windows (measured on an RX 7900 XT; [`amd_default`]); `0` / `1` say
/// otherwise. Part of the translation: the shader cache keys on it ([`crate::SWITCHES`], and
/// its value as this host takes it). Ported from cool_fox 6becc5fc2 (homie amd-test ca64b8f7f).
pub fn loop_exit() -> bool {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    amd_switch(&ASKED, "LARP_LOOP_EXIT")
}

/// `LARP_JOIN_EDGES`: empty edge blocks are left out of the module
/// ([`bitcode::Module::skip_empty_edges`]), so that a loop whose exits all lead to one join
/// has one exit block, as DXC's code has, not one empty block per exit, which the AMD
/// compiler joined behind per-lane flags (CS 8cb27ccf 144 -> 72 VGPRs, 57724872 96 -> 45).
/// Exact: no instruction moves. On by default on AMD cards on Windows (measured on an RX
/// 7900 XT; [`amd_default`]); `0` / `1` say otherwise. Part of the translation: the shader
/// cache keys on it. Ported from cool_fox 1e316adbe (homie amd-test ca64b8f7f).
pub fn join_edges() -> bool {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    amd_switch(&ASKED, "LARP_JOIN_EDGES")
}

/// `LARP_MAD64_CARRY_DWORDS`: the carry out of `v_mad_u64_u32` (`r < c` unsigned, `r` the low
/// 64 bits of `a * b + c`) compared dword by dword, high first. As one 64-bit compare AMD's
/// D3D12 compiler answered wrong where the addend shares a register with the second factor
/// (124 of 324 cases on an RX 7900 XT; WARP is right either way). Exact on every host; on by
/// default on AMD cards ([`amd_default`]). Ported from DILIH 79c0c93f9.
pub fn mad64_carry_dwords() -> bool {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    amd_switch(&ASKED, "LARP_MAD64_CARRY_DWORDS")
}

/// `LARP_I64_COMPARE_DWORDS`: `v_cmp_*_u64`/`_i64` compared dword by dword (the high dwords
/// decide, equal ones leave it to the low dwords, unsigned), not as one 64-bit compare, which
/// AMD's D3D12 compiler orders as if the dwords were swapped when the operands share a dword
/// (an RX 9070, a gfx1036 iGPU and an R9700; WARP and NVIDIA are right). Exact on every host;
/// on by default on AMD cards ([`amd_default`]). Ported from tomasoft/larp 1c7f13e89 (Tom
/// Stefanou, after Victory-Nvidia-optimized).
pub fn i64_compare_dwords() -> bool {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    amd_switch(&ASKED, "LARP_I64_COMPARE_DWORDS")
}

/// `LARP_BVH_FENCES`: in the console's ray-tracing structure builder (the programs that read a
/// spilled user-data table, `crate::spill::is_spilled`), a device memory fence before each
/// buffer or global atomic, so the node writes before it are seen by other groups first. On by
/// default on AMD cards ([`amd_default`]; Belobug's AMD fork 72e748ea, Darner
/// `builder_fences`, homie amd-test 63a8adf4b).
pub fn bvh_fences() -> bool {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    amd_switch(&ASKED, "LARP_BVH_FENCES")
}

#[cfg(test)]
#[test]
fn amd_switches_default_on_amd_windows_only() {
    assert!(amd_default(None, AMD, false));
    assert!(!amd_default(None, AMD, true));
    assert!(!amd_default(None, 0x10DE, false));
    assert!(!amd_default(None, 0x8086, false));
    assert!(!amd_default(None, 0, false));
    assert!(amd_default(Some(true), 0x10DE, false));
    assert!(!amd_default(Some(false), AMD, false));
}

/// The clean-up passes that run over a translated program before it is
/// written (`bitcode::opt`): a set of that module's pass bits. Every pass
/// is exact, so the switch is for telling a translator fault from a
/// clean-up fault, and for measuring what the clean-up is worth.
/// `LARP_SHADER_OPT`:
/// - unset: every pass.
/// - `0`: none (the module as the lowering made it).
/// - a number (decimal or `0x` hex): those passes; 1 dead code, 2 constants
///   and identities, 4 one instruction for one value, 8 what a branch taken
///   says about its condition, 16 one read for one place within a block,
///   32 a first-lane read of two host waves without the round that asks
///   which half has a lane (where every lane has one).
///   64 one read for one place of a buffer the program cannot change,
///   over the blocks above it; 256 loop-invariant arithmetic moved out of
///   its loops (only with `LARP_DXIL_OPT=1`, whatever the number), 512 more
///   constant identities (only when asked: by number, or by `LARP_DXIL_OPT=1`),
///   1024 PR #272's exact integer folds (only when asked: by number, or by
///   `LARP_DXIL_EXACT=1`).
///
/// `LARP_DXIL_OPT=1` adds 256 and 512 to what `LARP_SHADER_OPT` gives;
/// `LARP_DXIL_EXACT=1` adds 1024.
///
/// Part of the translation: the shader cache keys on it (`larp-gpu`'s
/// does).
pub fn shader_opt() -> u32 {
    #[cfg(test)]
    if let Some(passes) = TEST_SHADER_OPT.get() {
        return passes;
    }
    static PASSES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let all = *PASSES.get_or_init(|| {
        let more = std::env::var("LARP_DXIL_OPT").is_ok_and(|v| v.trim() == "1");
        let asked = parse_shader_opt(std::env::var("LARP_SHADER_OPT").ok().as_deref());
        // The loop pass moves code where it did not run: an A/B of its own, not in an "every pass" number.
        let asked = if more { asked | bitcode::opt::DXIL_OPT } else { asked & !bitcode::opt::LICM };
        let asked = match table_hoist() {
            0 => asked & !(bitcode::opt::TABLES_UP | bitcode::opt::TABLES_MET),
            2 => asked | bitcode::opt::TABLES_MET,
            _ => asked,
        };
        let asked = if vodka_passes_on(std::env::var("LARP_VODKA_PASSES").ok().as_deref()) {
            asked | bitcode::opt::VODKA
        } else {
            asked
        };
        if dxil_exact_on() { asked | bitcode::opt::EXACT } else { asked }
    });
    // A program [`by_hash`]'s `OPT_PASSES` names: held to its entry's passes too.
    match by_hash::opt_passes_of(by_hash::current_hash()) {
        Some(passes) => all & passes,
        None => all,
    }
}

/// `LARP_TABLE_HOIST` (this fork's own; on by default, `=0` turns it off): the clean-up pass
/// [`bitcode::opt::TABLES_UP`]; `=2`: with [`bitcode::opt::TABLES_MET`]. Part of the
/// translation: in [`crate::SWITCHES`].
fn table_hoist() -> u8 {
    static MODE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| parse_table_hoist(std::env::var("LARP_TABLE_HOIST").ok().as_deref()))
}

fn parse_table_hoist(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("0") => 0,
        Some("2") => 2,
        _ => 1,
    }
}

/// `LARP_DXIL_EXACT=1` (off): PR #272's exact translation forms (uwutaube): the
/// lowering's (`lower::levers`) and the clean-up pass [`bitcode::opt::EXACT`]. Part of
/// the translation: in [`crate::SWITCHES`].
pub(crate) fn dxil_exact_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse_dxil_exact(std::env::var("LARP_DXIL_EXACT").ok().as_deref()))
}

fn parse_dxil_exact(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

#[cfg(test)]
#[test]
fn dxil_exact_is_off_unless_one() {
    assert!(!parse_dxil_exact(None));
    assert!(!parse_dxil_exact(Some("0")));
    assert!(!parse_dxil_exact(Some("on")));
    assert!(parse_dxil_exact(Some(" 1 ")));
    // Not in the passes an unset `LARP_SHADER_OPT` gives.
    assert_eq!(parse_shader_opt(None) & bitcode::opt::EXACT, 0);
    assert_eq!(bitcode::opt::DEFAULT & bitcode::opt::EXACT, 0);
}

/// What `LARP_MUL_PLAIN` makes of the legacy multiplies (`v_mul_legacy_f32`,
/// `v_mac_legacy_f32`, `v_mad_legacy_f32`; dariusnv's 2ae5d66): off unless set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MulPlain {
    /// The lowering's own forms (`LARP_FAST_FP`, `LARP_LEGACY_NEUTRAL`).
    Off,
    /// `exact`: those forms, and the clean-up's [`bitcode::opt::FOLD`] gives the plain
    /// product for a zero guard where both give the same bits for every input, denormals
    /// flushed or not (dariusnv f9b588a: both factors finite with the sign bit 0, by an
    /// analysis of how they are made), and a float that is never zero nor a denormal is
    /// not equal to zero (dariusnv 344c903). Exact, with one assumption taken from
    /// f9b588a: `Saturate(-0.0)` is `+0.0`.
    Exact,
    /// `1` or `plain`: every legacy multiply is the plain product. Not exact: `0 x Inf`
    /// and `0 x NaN` give NaN where the console gives +0, and a zero product keeps its
    /// sign. Changes the picture where a program multiplies a zero by an infinity or NaN.
    Plain,
}

/// `LARP_MUL_PLAIN` (off; read once). Part of the translation: in [`crate::SWITCHES`].
pub(crate) fn mul_plain() -> MulPlain {
    static ON: std::sync::OnceLock<MulPlain> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse_mul_plain(std::env::var("LARP_MUL_PLAIN").ok().as_deref()))
}

fn parse_mul_plain(value: Option<&str>) -> MulPlain {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "plain") => MulPlain::Plain,
        Some("exact") => MulPlain::Exact,
        _ => MulPlain::Off,
    }
}

#[cfg(test)]
#[test]
fn mul_plain_is_off_unless_set() {
    assert_eq!(parse_mul_plain(None), MulPlain::Off);
    assert_eq!(parse_mul_plain(Some("0")), MulPlain::Off);
    assert_eq!(parse_mul_plain(Some("on")), MulPlain::Off);
    assert_eq!(parse_mul_plain(Some(" 1 ")), MulPlain::Plain);
    assert_eq!(parse_mul_plain(Some("Plain")), MulPlain::Plain);
    assert_eq!(parse_mul_plain(Some("exact")), MulPlain::Exact);
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`fast_fp`] as if `LARP_FAST_FP` were unset or `1`
    /// (`Some(true)`) or `0` (`Some(false)`), whatever the environment says.
    pub(crate) static TEST_FAST_FP: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_FAST_FP` (on, as in dilih-stable 1.4.1; `0` or `off` turns it off, [`on_by_default`]):
/// vodka's `FAST_FP` and `FAST_MUL_LEGACY` lowering (`levers.rs`'s module comment,
/// `bitcode/fastfp.rs`). With `0`, every translation is the same, byte for byte, as before.
/// Changes the picture where a NaN, an infinity, a zero's sign or a last bit matters. Part of
/// the translation: the shader cache keys on it.
pub(crate) fn fast_fp() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_FAST_FP.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| on_by_default(std::env::var("LARP_FAST_FP").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`pair_hazards_on`] as if `LARP_PAIR_HAZARDS` were unset
    /// (`Some(true)`) or `0` (`Some(false)`), whatever the environment says.
    pub(crate) static TEST_PAIR_HAZARDS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_PAIR_HAZARDS` (on; `0` or `off` turns it off, [`on_by_default`]), from skuza-oss/vodka
/// 0.7.1 (after larpcity #4326, #6131 and #6509): a compute program of one console wave whose
/// chosen form runs it as two 32-lane host waves with a group barrier in a loop each lane leaves
/// on its own (the halves can reach different numbers of barriers: a possible GPU hang), or
/// with two or more returning LDS counter atomics (each half takes them in its own order:
/// particle emitters matched to the wrong textures, blinking smoke), is translated once more as
/// lane pairs ([`lane_pairs`], one host wave carrying the whole console wave, its group memory
/// now carried lane by lane, `bitcode::pairs`); where that cannot be done, a host of 32-lane
/// waves refuses the program (a replacement with an `.interface` still runs). With `0`, every
/// translation is the same, byte for byte, as before. Part of the translation: in
/// [`crate::SWITCHES`].
pub(crate) fn pair_hazards_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_PAIR_HAZARDS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| on_by_default(std::env::var("LARP_PAIR_HAZARDS").ok().as_deref()))
}

/// A compute program of one 64-lane console wave per group.
fn one_console_wave(native: &NativeProgram) -> bool {
    native.wave64 && matches!(native.io, crate::native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() == 64)
}

/// The hazards of a form ([`lower::Lowered::loop_barriers`], `split_lds_atomics`).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Hazards {
    loop_barriers: bool,
    split_lds_atomics: bool,
}

thread_local! {
    /// `LARP_PAIR_HAZARDS`: the hazards of each form [`emit_program`] made of the program now
    /// translated on this thread, by its DXIL's length and digest: [`emit_forms`] looks up the
    /// form that stands (only the winning attempt matters; an earlier one may have had a
    /// divergent barrier, as 2cc4c197ee29e291's).
    static FORM_HAZARDS: std::cell::RefCell<Vec<((usize, u64), Hazards)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn dxil_key(dxil: &[u8]) -> (usize, u64) {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    dxil.hash(&mut h);
    (dxil.len(), h.finish())
}

#[cfg(test)]
thread_local! {
    /// The passes [`shader_opt`] gives on this thread, over the switches (tests).
    pub(crate) static TEST_SHADER_OPT: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// A translation switch's value where the switch is on by default (`LARP_VODKA_PASSES`,
/// `LARP_MESH_EXACT`, `LARP_FAST_FP`, since dilih-stable 1.4.1): off with `0`, `off`, `false`,
/// `no` or an empty value (trimmed, any case), else on; unset is on.
pub(crate) fn on_by_default(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "" | "0" | "off" | "false" | "no"))
}

/// `LARP_VODKA_PASSES` (on, as in dilih-stable 1.4.1; `0` or `off` turns it off,
/// [`on_by_default`]): [`shader_opt`] adds every pass ported from vodka (`bitcode::opt::VODKA`)
/// to what `LARP_SHADER_OPT` gives. With `0`, the passes are those of before (or the number's),
/// and every translation is the same, byte for byte. Part of the translation: in
/// [`crate::SWITCHES`].
fn vodka_passes_on(value: Option<&str>) -> bool {
    on_by_default(value)
}

/// `LARP_SHADER_D2` (Atlas Loom C47/C64/C65B, adapted from jaylikesbunda/VIKit; dilih-stable
/// 1.4.1): the D2 DXIL passes (`BARRIER`, `LDSRANGE`, `WAVESPLIT`, `DESCHOIST`, `MEMFENCE`) in
/// `bitcode::d2`, after the passes `LARP_SHADER_OPT` gives. On by default; `0`, `off` or `false`
/// turn it off, and then every translation is the same as without the passes, byte for byte.
/// Part of the translation: in [`crate::SWITCHES`], so the shader cache keys on it.
pub(crate) fn shader_d2() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_SHADER_D2").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false"))
    })
}

/// `LARP_SHADER_D2_PASSES` (this fork's): which of the D2 passes run with `LARP_SHADER_D2` on,
/// by name (`barrier`, `ldsrange`, `wavesplit`, `deschoist`, `memfence`, comma-separated), to
/// tell one from another; unset, empty or unreadable: all five. Part of the translation.
pub(crate) fn shader_d2_passes() -> u32 {
    static PASSES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *PASSES.get_or_init(|| parse_d2_passes(std::env::var("LARP_SHADER_D2_PASSES").ok().as_deref()))
}

/// In a test build: the D2 passes [`shader_d2_passes`] names where `LARP_SHADER_D2` is set to
/// `1` or `on` (the book test, `levers.rs`, translating as a translation does), else none: the
/// other tests name the passes they run by their bits.
#[cfg(test)]
pub(crate) fn shader_d2_in_tests() -> u32 {
    let asked = std::env::var("LARP_SHADER_D2").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on"));
    if asked { shader_d2_passes() } else { 0 }
}

/// [`shader_d2_passes`]' reading of its value.
fn parse_d2_passes(value: Option<&str>) -> u32 {
    use bitcode::opt::{BARRIER, D2_TEST, DESCHOIST, LDSRANGE, MEMFENCE, WAVESPLIT};
    let mut bits = 0;
    for name in value.unwrap_or("").split(',').map(str::trim).filter(|n| !n.is_empty()) {
        bits |= match name.to_ascii_lowercase().as_str() {
            "barrier" => BARRIER,
            "ldsrange" => LDSRANGE,
            "wavesplit" => WAVESPLIT,
            "deschoist" => DESCHOIST,
            "memfence" => MEMFENCE,
            _ => return D2_TEST,
        };
    }
    if bits == 0 { D2_TEST } else { bits }
}

#[cfg(test)]
#[test]
fn shader_d2_passes_by_name() {
    use bitcode::opt::{BARRIER, D2_TEST, MEMFENCE};
    assert_eq!(parse_d2_passes(None), D2_TEST);
    assert_eq!(parse_d2_passes(Some("")), D2_TEST);
    assert_eq!(parse_d2_passes(Some("barrier")), BARRIER);
    assert_eq!(parse_d2_passes(Some(" Barrier , memfence")), BARRIER | MEMFENCE);
    assert_eq!(parse_d2_passes(Some("barrier,nope")), D2_TEST);
}

#[cfg(test)]
#[test]
fn vodka_passes_are_on_unless_turned_off() {
    assert!(vodka_passes_on(None));
    assert!(vodka_passes_on(Some(" 1 ")));
    assert!(vodka_passes_on(Some("on")));
    assert!(!vodka_passes_on(Some("0")));
    assert!(!vodka_passes_on(Some(" 0 ")));
    assert!(!vodka_passes_on(Some("off")));
    assert!(!vodka_passes_on(Some("")));
    // Not in the passes an unset `LARP_SHADER_OPT` gives: [`shader_opt`] adds them from
    // `LARP_VODKA_PASSES`, not from `DEFAULT`, which is as before.
    assert_eq!(parse_shader_opt(None) & bitcode::opt::VODKA, 0);
    assert_eq!(bitcode::opt::DEFAULT & bitcode::opt::VODKA, 0);
    // By number: each of them alone (this fork's bits: 1 << 13 to 1 << 23).
    assert_eq!(parse_shader_opt(Some("8192")), bitcode::opt::WATERFALL);
    assert_eq!(parse_shader_opt(Some("0x800000")), bitcode::opt::BARRIERS);
    // None of them is one of the fork's own table passes (2048, 4096).
    assert_eq!(bitcode::opt::VODKA & (bitcode::opt::TABLES_UP | bitcode::opt::TABLES_MET), 0);
}

#[cfg(test)]
#[test]
fn shader_d2_bits_are_their_own() {
    // The D2 passes' test bits (`bitcode::opt::D2_TEST`) are no bit of a real pass: a test
    // that asks for `ALL` does not run D2.
    assert_eq!(bitcode::opt::D2_TEST & bitcode::opt::ALL, 0);
    assert_eq!(parse_shader_opt(Some("0x7FFFFFFF")) & bitcode::opt::D2_TEST, 0);
    assert_eq!(bitcode::opt::D2_TEST & bitcode::opt::VODKA, 0);
}

/// `LARP_SHADER_OPT`'s value; every pass but `LARP_DXIL_OPT`'s and
/// `LARP_DXIL_EXACT`'s when it is unset or unreadable.
fn parse_shader_opt(value: Option<&str>) -> u32 {
    let parsed = value
        .map(str::trim)
        .and_then(|v| match v.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => v.parse().ok(),
        });
    parsed.map_or(bitcode::opt::DEFAULT, |n| n & bitcode::opt::ALL)
}

/// `LARP_SHADER_LOOP_LIMIT`'s value; the default when it is unset,
/// unreadable or 0.
fn parse_loop_limit(value: Option<&str>) -> u32 {
    let parsed = value
        .map(str::trim)
        .and_then(|v| match v.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => v.parse().ok(),
        });
    match parsed {
        Some(n) if n > 0 => n,
        _ => lower::LOOP_LIMIT,
    }
}

/// The digest D3D12 checks in a DXBC container's header (bytes 4..20): the
/// hash of the container's bytes from 20 on, as translations carry it
/// (`container::hash`). For containers made elsewhere (shader replacement).
pub fn container_digest(container: &[u8]) -> [u8; 16] {
    container::hash(container.get(20..).unwrap_or_default())
}

/// A translated shader and what the host binds for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostShader {
    pub stage: HwStage,
    /// The DXIL container, hashed as D3D12 expects.
    pub dxil: Vec<u8>,
    /// The user-data dwords the shader reads.
    pub user_data: Vec<UserData>,
    /// Immediate samplers: the four sampler words of `s<n>`.
    pub samplers: Vec<[u32; 4]>,
    /// The same samplers decoded, `s<n>` at position n: the static sampler
    /// descriptions the host's root signature declares.
    pub static_samplers: Vec<StaticSampler>,
    /// Root CBVs the shader reads: root parameter indices, each bound as
    /// `b<index>` in [`ROOT_CBV_SPACE`].
    pub root_cbvs: Vec<u8>,
    /// Root SRVs (raw buffers) the shader reads: `t<index>` in
    /// [`ROOT_CBV_SPACE`].
    pub root_srvs: Vec<u8>,
    /// Root UAVs (raw buffers) the shader reads or writes: `u<index>` in
    /// [`ROOT_CBV_SPACE`].
    pub root_uavs: Vec<u8>,
    /// Heap descriptors that can be selected from root state at bind time.
    pub root_indexed_views: Vec<crate::resource::RootIndexedView>,
    /// Table descriptors (root parameter, dword in the table), in order,
    /// whose buffer the shader moves sixteen bits a channel through as
    /// unsigned integers, through an unsigned handle: every access through
    /// the place is a d16
    /// typed access (`buffer_load_format_d16_*`, `buffer_store_format_d16_*`)
    /// or a format load whose result the code reads only as halves, and the
    /// program picks nothing from that table at run time. On the console
    /// those 16 bits move as they are through a 16-bit integer view (the
    /// title's `R16G16B16A16_UINT` and `R16_UINT` buffers) and a 16-bit
    /// float one alike; an unsigned view carries them unchanged, and the
    /// host shows a 16-bit float or signed buffer view at these places as
    /// the unsigned format of the same layout.
    pub half_views: Vec<(u8, u32)>,
    /// The accesses lowered so, for the log.
    pub half_accesses: u32,
    /// A console wave64 compute program run as two host waves of 32 that meet at a group
    /// barrier around its LDS accesses (`lower::Lower::split_lds`): the meetings made, and
    /// those left out where no LDS write can lie since the halves last met
    /// (`lower::lds_left_out`). Zero for every other program.
    pub lds_meetings: [u32; 2],
    /// The tables' constant views the program reads, each one it loads from
    /// a fixed place in a table ([`SLOT_TABLES`]): root parameter, dword of
    /// the view in its table, the end of the bytes it reads there at
    /// offsets fixed in its code, and the number of its reads at offsets
    /// the code computes. For the host's diagnostics: the reads past a
    /// view's size.
    pub constant_reads: Vec<(u8, u32, u32, u32)>,
    /// The table entries (root parameter, entry) whose dword the program
    /// takes as a view's heap slot alone: it reads the view's descriptor as
    /// numbers (its size), or reads or writes the view through a handle that
    /// is no raw shader view's. With
    /// [`EVERY_ENTRY`] for the entry: any entry of the table (it reaches
    /// the table for such a use at a place its code does not fix). At
    /// every other entry the host may name a buffer view's bytes where they
    /// lie in place of a view ([`BYTES_IN_HEAP`]): the program makes only
    /// raw handles of it, which take the dword either way, or none.
    pub slot_views: Vec<(u8, u32)>,
    /// The tables' constant views the program reads through root constant buffer
    /// views of their own ([`SLOT_CONSTANTS`], `LARP_CONSTANTS_CACHED`), not through
    /// the lists; by slot.
    pub direct_constants: Vec<DirectConstant>,
}

/// A table's constant view the program reads only by scalar loads at offsets fixed in
/// its code, from one fixed place in its table: through root CBV `b<slot>` in
/// [`ROOT_CBV_SPACE`] ([`SLOT_CONSTANTS`]). The host binds it at the view's constants
/// taken down to 256 bytes, with their skew in [`USER_CONSTANTS_SKEW`], where the bytes
/// up to `end` read as they read through the view the lists name (the raw view of
/// [`SLOT_TABLES`]: zeros past what that view shows).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectConstant {
    /// [`SLOT_CONSTANTS`] + k.
    pub slot: u8,
    /// The table's root parameter.
    pub table: u8,
    /// The view's entry in the table (its byte offset over 32).
    pub entry: u32,
    /// The end of the bytes the program reads of it (1..=[`CONSTANTS_DIRECT_END`]).
    pub end: u32,
}

/// The entry of [`HostShader::slot_views`] that stands for every entry of
/// its table.
pub const EVERY_ENTRY: u32 = u32::MAX;

impl HostShader {
    /// Size of the user-data buffer the shader declares, in dwords (a
    /// multiple of 4; 0 when it reads none). Root constants must cover it.
    pub fn user_data_dwords(&self) -> u32 {
        let n = self
            .user_data
            .iter()
            .map(|u| u.index + 1)
            .max()
            .unwrap_or(0);
        n.next_multiple_of(4)
    }
}

/// One dword of user data and the root parameter that fills it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserData {
    /// Dword in the user-data buffer (the console's user-data index).
    pub index: u32,
    /// Root parameter index in the title's root signature.
    pub slot: u8,
    /// `Constants` or `Table` (see the module notes for the value).
    pub root: RootType,
    /// Dword within the parameter.
    pub dword: u32,
}

/// Translates the vertex, pixel, compute or mesh program of a console
/// shader container.
pub fn translate(container: &[u8]) -> Result<HostShader, ShaderError> {
    let first = translate_for_host(container);
    // A host whose widest waves are 64 lanes (AMD RDNA) runs waves of 32 too: a program
    // that does not translate for 64 lanes is translated once more with the forms for 32
    // lanes, the ones tested on NVIDIA. Every program that translates stays as it was.
    if matches!(first, Err(ShaderError::Unsupported { .. }))
        && lower::host_runs_wave64()
        && !host_uses_wave32()
        && let Ok(shader) = lower::with_forced_wave32(|| translate_for_host(container))
    {
        return Ok(shader);
    }
    first
}

/// [`translate`] with the forms of the host's wave size (or those [`lower::with_forced_wave32`]
/// asks for).
fn translate_for_host(container: &[u8]) -> Result<HostShader, ShaderError> {
    let _zone = larp_tracy::zone!("shader: translate");
    let c = Container::parse(container)?;
    let native = translated_program(&c)?;
    let p = crate::spill::build(&native)?;
    // Host ray queries in place of listed structure walks ([`sites`]); as before if that
    // form does not translate.
    if let Some(q) = sites::substituted(&c, &native, &p) {
        match translate_built(&c, &native, &q) {
            Ok(shader) => return Ok(shader),
            Err(e) => sites::note(by_hash::hash(&c), &format!("translated with its walks: {e}")),
        }
    }
    translate_built(&c, &native, &p)
}

/// [`translate`] as the retry after the host refused the program's pipeline: the same
/// translation, bindings and all, without the `WaveSize` pin where every host wave has that
/// size anyway ([`pin_droppable`]), so the pin cannot be what a driver refuses. The same
/// bytes as [`translate`]'s where nothing is left out.
pub fn translate_conservative(container: &[u8]) -> Result<HostShader, ShaderError> {
    conservatively(|| translate(container))
}

/// Runs `f` (translations on this thread) as [`translate_conservative`] translates.
pub fn conservatively<R>(f: impl FnOnce() -> R) -> R {
    lower::with_unpinned(f)
}

/// [`translate`] of a pixel program's container, as the variant that takes the
/// quad sample mask: the program begins by killing every pixel whose bit of the
/// [`USER_QUAD_MASK`] dword is clear, and is depth-tested after it runs
/// (`lower::with_quad_mask`). Programs of other stages translate as by [`translate`].
pub fn translate_quad_masked(container: &[u8]) -> Result<HostShader, ShaderError> {
    lower::with_quad_mask(|| translate(container))
}

/// [`translate`] with every table's constant view read through the lists
/// ([`SLOT_TABLES`]), none through a root view of its own: no
/// [`HostShader::direct_constants`]. For a pipeline whose stages together would pass
/// the root signature's 64 dwords, and the interface a replacement written for the
/// lists reads its views by (`larp-gpu`'s `shader_replace`).
pub fn translate_with_lists(container: &[u8]) -> Result<HostShader, ShaderError> {
    lower::with_lists(|| translate(container))
}

/// The pixel stage of the quad mask variant of a pipeline that has none (depth or
/// stencil only): it reads the position the first stage writes (`first`, its
/// translation's container, at the same row of its signature), kills the pixels
/// whose bit of the [`USER_QUAD_MASK`] dword is clear and writes no target.
pub fn quad_mask_ps(first: &[u8]) -> Result<HostShader, ShaderError> {
    let c = Container::parse(first)?;
    let outputs = match c.part(FourCC::OSG1) {
        Some(part) => signature(part.data)?,
        None => Vec::new(),
    };
    let mut position = outputs
        .into_iter()
        .find(|e| e.kind == 3)
        .ok_or(ShaderError::Malformed("a first stage that writes no position"))?;
    position.interp = 4;
    position.usage = 0;
    let mut s = shader::Shader::new(true);
    s.inputs = vec![position];
    let b = s.entry;
    let h = s.user_data_handle();
    s.user_data = 1;
    let row = s.m.i32(0);
    let r = s.op(b, "cbufferLoadLegacy.i32", bitcode::Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, row]);
    let mask = s.m.extract(b, r, 0);
    s.kill_by_quad_mask(b, 0, mask);
    s.m.terminate(b, bitcode::Term::Ret);
    Ok(HostShader {
        stage: HwStage::Ps,
        dxil: s.finish(),
        user_data: vec![UserData { index: 0, slot: 0, root: RootType::Other(USER_QUAD_MASK), dword: 0 }],
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        direct_constants: Vec::new(),
        lds_meetings: [0; 2],
    })
}

/// (`LARP_LATEZ=ps`) The pixel stage given to a depth-only pipeline that has none: it
/// reads the position the first stage writes (`first`, its translation's container, at
/// the same row of its signature, as [`quad_mask_ps`]), does nothing and writes no target,
/// and is declared ForceEarlyDepthStencil (HLSL's `[earlydepthstencil]`). The pipeline's
/// depth and stencil results are the same as without it; what it changes is that the
/// host's driver must test before the (empty) stage, where without a pixel stage it may
/// test after it (larp-gpu's `pipeline::latez`).
pub fn early_depth_ps(first: &[u8]) -> Result<HostShader, ShaderError> {
    let c = Container::parse(first)?;
    let outputs = match c.part(FourCC::OSG1) {
        Some(part) => signature(part.data)?,
        None => Vec::new(),
    };
    let mut position = outputs
        .into_iter()
        .find(|e| e.kind == 3)
        .ok_or(ShaderError::Malformed(
            "a first stage that writes no position",
        ))?;
    position.interp = 4;
    position.usage = 0;
    let mut s = shader::Shader::new(true);
    s.inputs = vec![position];
    s.flags |= shader::flags::EARLY_DEPTH;
    let b = s.entry;
    s.m.terminate(b, bitcode::Term::Ret);
    Ok(HostShader {
        stage: HwStage::Ps,
        dxil: s.finish(),
        user_data: Vec::new(),
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        direct_constants: Vec::new(),
        lds_meetings: [0; 2],
    })
}

#[test]
fn the_early_depth_stage_reads_the_position_alone_and_validates() {
    let first = host::stub_vs(&host::stub_ps()).expect("a first stage");
    let ps = early_depth_ps(&first.dxil).expect("the empty stage");
    assert_eq!(ps.stage, HwStage::Ps);
    assert!(
        ps.user_data.is_empty() && ps.root_cbvs.is_empty() && ps.static_samplers.is_empty(),
        "binds nothing"
    );
    let c = Container::parse(&ps.dxil).expect("a container");
    let inputs = signature(c.part(FourCC::ISG1).expect("inputs").data).expect("its rows");
    assert_eq!(inputs.len(), 1);
    assert_eq!(
        (inputs[0].kind, inputs[0].cols),
        (3, 4),
        "the position, as the first stage writes it"
    );
    let outputs = c
        .part(FourCC::OSG1)
        .map(|p| signature(p.data).expect("rows"))
        .unwrap_or_default();
    assert!(outputs.is_empty(), "writes no target, depth or coverage");
    if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
        let mut copy = ps.dxil.clone();
        v.validate(&mut copy).expect("dxil.dll takes it");
    }
    // A first stage without a position has no such stage.
    assert!(early_depth_ps(&host::stub_ps().dxil).is_err());
}

/// The program of `c` that [`translate`] translates: its vertex, pixel, compute or mesh
/// program.
fn translated_program(c: &Container) -> Result<NativeProgram, ShaderError> {
    let dxil = c
        .part(FourCC::DXIL)
        .ok_or(ShaderError::Malformed("no DXIL part"))?;
    let mut native = crate::native_programs(dxil.data)?
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Cs | HwStage::Ms
            )
        })
        .ok_or(ShaderError::Unsupported {
            offset: 0,
            what: "a container without a vertex, pixel, compute or mesh program",
        })?;
    native.postfx = postfx::words_for(c.raw, &native);
    Ok(native)
}

/// Whether [`translate`] of `container` can differ between builds with and without the
/// `diagnostics` feature: in a diagnostics build, for a program with a site with a candidate body
/// in [`sites`]' table, which such a build counts ([`sites::counted`], for no other program).
/// The translation reads the feature nowhere else but in [`loop_limit`], whose value is a setting
/// of its own. The shader cache keys on it.
pub fn differs_by_diagnostics(container: &[u8]) -> bool {
    sites::counted() && Container::parse(container).is_ok_and(|c| sites::has_bodies(by_hash::hash(&c)))
}

/// What `LARP_NO_LIVE_QUADS` says of the pixel programs whose killed lanes go on with their
/// quad ([`structure::live_quad_sources`]: an `s_wqm` of the live mask after a kill): which of
/// them are translated with those lanes leaving at the kill instead
/// ([`structure::without_live_quads`]), without the first form being tried.
///
/// On AMD cards under Windows a pixel program in the first form removed the device
/// (0x887A0006, a page fault at an address inside no allocation): its kill reads the live bit
/// of the four lanes of the quad and the lanes of a quad without a live lane leave there.
/// With every such program in the other form the world ran on (larpcity/larp #353, #430; here
/// #286, an RX 7800 XT drawing some weapons). Why the driver faults on it is not known. The
/// other form is the one a program falls back to when the first does not translate: a killed
/// lane is no quad partner past the kill, so derivatives at the edge of an alpha-tested
/// surface can differ. Ported from larpcity/larp's AMD builds (release/amd-v1.2.4).
#[derive(Debug, Clone, PartialEq, Eq)]
enum NoLiveQuads {
    /// Not set, or not readable: every such program on an AMD host under Windows, none on
    /// another (NVIDIA, Intel) nor under Wine ([`live_quads_host_for`]).
    ByHost,
    /// `0`, `off`, `none`, `false`, `no`.
    None,
    /// `1`, `on`, `all`, `true`, `yes`, also as one entry of a list (`all,<hash>`).
    All,
    /// A list of program hashes (16 hex digits each, `0x` before them allowed, by commas), in order.
    Named(Vec<u64>),
}

/// The words for every program and for none, as `LARP_NO_LIVE_QUADS` takes them (case aside).
const NO_LIVE_QUADS_ALL: [&str; 5] = ["1", "on", "all", "true", "yes"];
const NO_LIVE_QUADS_NONE: [&str; 5] = ["0", "off", "none", "false", "no"];

/// [`NoLiveQuads`] of a `LARP_NO_LIVE_QUADS` value, and the entries of a list that are no
/// program hash and no word for every program, as written (for the log, [`no_live_quads_unread`]).
fn read_no_live_quads(value: Option<&str>) -> (NoLiveQuads, Vec<String>) {
    let v = value.map(str::trim).unwrap_or_default();
    let word = v.to_ascii_lowercase();
    if word.is_empty() {
        return (NoLiveQuads::ByHost, Vec::new());
    }
    if NO_LIVE_QUADS_NONE.contains(&word.as_str()) {
        return (NoLiveQuads::None, Vec::new());
    }
    if NO_LIVE_QUADS_ALL.contains(&word.as_str()) {
        return (NoLiveQuads::All, Vec::new());
    }
    let hash = |h: &str| {
        let digits = h.strip_prefix("0x").or_else(|| h.strip_prefix("0X")).unwrap_or(h);
        (digits.len() == 16).then(|| u64::from_str_radix(digits, 16).ok()).flatten()
    };
    let (mut named, mut unread, mut all) = (Vec::new(), Vec::new(), false);
    for entry in v.split(',').map(str::trim).filter(|h| !h.is_empty()) {
        if NO_LIVE_QUADS_ALL.contains(&entry.to_ascii_lowercase().as_str()) {
            all = true;
        } else if let Some(h) = hash(entry) {
            named.push(h);
        } else {
            unread.push(entry.to_owned());
        }
    }
    let asked = if all {
        // Every program: the hashes beside it name some of them.
        NoLiveQuads::All
    } else if named.is_empty() || !unread.is_empty() {
        // An entry that is no hash: as not set, so an AMD host keeps its default.
        NoLiveQuads::ByHost
    } else {
        named.sort_unstable();
        named.dedup();
        NoLiveQuads::Named(named)
    };
    (asked, unread)
}

impl NoLiveQuads {
    /// Whether the pixel program `hash` is translated with its killed lanes leaving at the kill.
    fn takes(&self, host_amd: bool, hash: u64) -> bool {
        match self {
            NoLiveQuads::ByHost => host_amd,
            NoLiveQuads::None => false,
            NoLiveQuads::All => true,
            NoLiveQuads::Named(named) => named.binary_search(&hash).is_ok(),
        }
    }

    /// What the translation cache keys: nothing when no program is taken (as before the
    /// switch), else one spelling of each choice (`all`, or the hashes in order).
    fn key(&self, host_amd: bool) -> Option<String> {
        match self {
            NoLiveQuads::ByHost => host_amd.then(|| "all".to_owned()),
            NoLiveQuads::None => None,
            NoLiveQuads::All => Some("all".to_owned()),
            NoLiveQuads::Named(named) => {
                Some(named.iter().map(|h| format!("{h:016x}")).collect::<Vec<_>>().join(","))
            }
        }
    }

    /// The start's line: which form the pixel programs with live-quad kills get, and why.
    fn said(&self, vendor: u32, wine: bool) -> String {
        let card = match vendor {
            AMD => "an AMD card",
            0x10DE => "an NVIDIA card",
            0x8086 => "an Intel card",
            _ => "this card",
        };
        let leave = "killed pixels leave at the kill, not with their quad";
        let stay = "killed pixels go on with their quad";
        match self {
            NoLiveQuads::ByHost if live_quads_host_for(vendor, wine) => {
                format!("{leave} (default on AMD cards under Windows; LARP_NO_LIVE_QUADS=0 turns it off)")
            }
            NoLiveQuads::ByHost => format!(
                "{stay} (default on {card}{}; LARP_NO_LIVE_QUADS=1 for the other form)",
                if wine { " under Wine" } else { "" }
            ),
            NoLiveQuads::None => format!("{stay} (LARP_NO_LIVE_QUADS=0)"),
            NoLiveQuads::All => format!("{leave} (LARP_NO_LIVE_QUADS=1)"),
            NoLiveQuads::Named(named) => format!(
                "{leave} in the {} pixel programs LARP_NO_LIVE_QUADS names; the others go on with their quad",
                named.len()
            ),
        }
    }
}

fn no_live_quads_read() -> &'static (NoLiveQuads, Vec<String>) {
    static ASKED: std::sync::OnceLock<(NoLiveQuads, Vec<String>)> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| read_no_live_quads(std::env::var("LARP_NO_LIVE_QUADS").ok().as_deref()))
}

fn no_live_quads() -> &'static NoLiveQuads {
    &no_live_quads_read().0
}

/// The entries of `LARP_NO_LIVE_QUADS` that were not read (no program hash, no word for every
/// program), as written: for the log, which this crate does not write.
pub fn no_live_quads_unread() -> &'static [String] {
    &no_live_quads_read().1
}

/// `LARP_NO_LIVE_QUADS` as it comes out on this host ([`NoLiveQuads`]), for the translation
/// cache's key: `all`, a list of hashes, or nothing (no program taken). The host's vendor is
/// read at each call ([`set_host_vendor`], when the host device is made), not kept.
pub fn no_live_quads_key() -> Option<String> {
    no_live_quads().key(live_quads_host())
}

/// The line for the log at start: which form pixel programs with live-quad kills are
/// translated in on this host, and why (the vendor's default or the switch).
pub fn no_live_quads_said() -> String {
    no_live_quads().said(HOST_VENDOR.load(std::sync::atomic::Ordering::Relaxed), on_wine())
}

/// The host [`NoLiveQuads::ByHost`] takes programs on: an AMD card under Windows only, as
/// [`amd_default`] has it for the other AMD switches. The device losses were AMD's Windows
/// driver's; under Wine the programs go to vkd3d-proton, which runs the first form (and the
/// other form gave coloured spots there, larpcity/larp #1087).
fn live_quads_host_for(vendor: u32, wine: bool) -> bool {
    amd_default(None, vendor, wine)
}

fn live_quads_host() -> bool {
    live_quads_host_for(HOST_VENDOR.load(std::sync::atomic::Ordering::Relaxed), on_wine())
}

/// Whether pixel program `p` (hash `hash`) goes straight to the form with killed lanes leaving
/// at the kill: `LARP_NO_LIVE_QUADS` takes it and it has a kill its quad goes on past
/// ([`structure::live_quad_sources`]). A program without one is translated as before. The
/// hash is worked out only for a list of hashes.
fn leaves_at_kills_first(asked: &NoLiveQuads, host_amd: bool, hash: impl FnOnce() -> u64, p: &ir::Program) -> bool {
    let taken = match asked {
        NoLiveQuads::Named(_) => asked.takes(host_amd, hash()),
        _ => asked.takes(host_amd, 0),
    };
    taken && !structure::live_quad_sources(p).is_empty()
}

/// [`translate`] of the program built. A pixel program whose killed lanes go on with their
/// quad ([`structure::live_quad_sources`]) and does not translate so is translated with them
/// leaving at the kill ([`structure::without_live_quads`]), as before they went on; so is
/// one `LARP_NO_LIVE_QUADS` takes ([`NoLiveQuads`]), without the first form being tried.
fn translate_built(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<HostShader, ShaderError> {
    FELL_BACK.with(|f| f.set(None));
    if native.stage != HwStage::Ps {
        // Whole-quad mode is a pixel program's: no other stage has a kill that goes on.
        return structure::without_live_quads(|| translate_structured(c, native, p));
    }
    if leaves_at_kills_first(no_live_quads(), live_quads_host(), || by_hash::hash(c), p) {
        return structure::without_live_quads(|| translate_structured(c, native, p));
    }
    match translate_structured(c, native, p) {
        Err(e) if !structure::live_quad_sources(p).is_empty() => {
            FELL_BACK.with(|f| f.set(Some(e)));
            structure::without_live_quads(|| translate_structured(c, native, p))
        }
        r => r,
    }
}

thread_local! {
    /// Why the last [`translate_built`] on this thread left its killed lanes leaving at the
    /// kill, if it did ([`live_quads_fell_back`]).
    static FELL_BACK: std::cell::Cell<Option<ShaderError>> = const { std::cell::Cell::new(None) };
}

/// Whether the last translation on this thread fell back to killed lanes leaving at the kill,
/// with the error of the attempt that had them go on; taken once.
pub fn live_quads_fell_back() -> Option<ShaderError> {
    FELL_BACK.take()
}

/// The kills of the last emission on this thread ([`emit`]) whose branch a lane takes by its
/// quad ([`structure::live_quad_sources`]): those where a quad with no live lane leaves, and
/// those where every lane goes on (the kill sits where a quad's lanes may be apart).
pub fn live_quads_lowered() -> [u32; 2] {
    lower::take_live_quads()
}

/// The kills of `container`'s pixel program whose killed lanes go on with their quad
/// ([`structure::live_quad_sources`]): mask operations whose result an `s_wqm` reads and whose
/// SCC a branch reads. Zero for any other program, and for one that does not build.
pub fn live_quad_kills(container: &[u8]) -> usize {
    let Ok(c) = Container::parse(container) else { return 0 };
    let Ok(native) = translated_program(&c) else { return 0 };
    if native.stage != HwStage::Ps {
        return 0;
    }
    let Ok(p) = crate::spill::build(&native) else { return 0 };
    let sources = structure::live_quad_sources(&p);
    let read: std::collections::HashSet<_> = p
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.name().starts_with("s_cbranch_scc"))
        .filter_map(|i| i.read(ir::Reg::Scc))
        .collect();
    p.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.write(ir::Reg::Scc).is_some_and(|s| read.contains(&s)))
        .filter(|i| i.writes.iter().any(|&(r, v)| matches!(r, ir::Reg::S(_)) && sources.contains(&v)))
        .count()
}

/// The instructions of `container`'s program that read other lanes as the console's lanes:
/// [pixel reads within a quad, compute samples with implicit derivatives, `ds_bpermute_b32` in a
/// compute wave of 64] ([`lower::lane_reads`]). Zeros for a program that does not build.
pub fn lane_reads(container: &[u8]) -> [usize; 3] {
    let Ok(c) = Container::parse(container) else { return [0; 3] };
    let Ok(native) = translated_program(&c) else { return [0; 3] };
    let Ok(p) = crate::spill::build(&native) else { return [0; 3] };
    lower::lane_reads(&p, native.stage, native.wave64)
}

fn exec_load_skips_override(value: Option<&str>) -> Option<bool> {
    match value {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    static TEST_EXEC_LOAD_SKIPS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Entry function name from PSV version 3 and later (offset into the string table).
fn psv_entry_name(d: &[u8]) -> Option<&[u8]> {
    use crate::dxbc::u32_at;
    let read = |at| u32_at(d, at).ok().map(|n| n as usize);
    let info_size = read(0)?;
    if info_size < 52 {
        return None;
    }
    let name_offset = read(52)?;
    let mut at = 4usize.checked_add(info_size)?;
    let resources = read(at)?;
    at += 4;
    if resources != 0 {
        let resource_size = read(at)?;
        at = at.checked_add(4)?.checked_add(resources.checked_mul(resource_size)?)?;
    }
    let strings = read(at)?;
    at += 4;
    let name = d.get(at..at.checked_add(strings)?)?.get(name_offset..)?;
    let end = name.iter().position(|&b| b == 0)?;
    Some(&name[..end])
}

// The entry-point prefix covers one material family (24 archived variants, 14 with matching
// skips) whose hashes change with each permutation, so a by-hash list would need an entry
// for each variant and miss new ones. Per-program rules still win because this lowering
// runs only when no `by_hash` rule applies.
fn terrain_producer(c: &Container) -> bool {
    c.part(FourCC::PSV0).and_then(|part| psv_entry_name(part.data))
        .is_some_and(|name| name.starts_with(b"MSTS_VS_TerrainTransformPassthrough_"))
}

fn exec_load_skips_enabled(c: &Container) -> bool {
    #[cfg(test)]
    if let Some(enabled) = TEST_EXEC_LOAD_SKIPS.get() {
        return enabled;
    }
    static OVERRIDE: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    OVERRIDE
        .get_or_init(|| exec_load_skips_override(std::env::var("LARP_EXEC_LOAD_SKIPS").ok().as_deref()))
        .unwrap_or_else(|| host_uses_wave32() && terrain_producer(c))
}

#[test]
fn exec_load_skips_switch_respects_host_and_family_default() {
    for wave32 in [false, true] {
        for terrain in [false, true] {
            let default = wave32 && terrain;
            assert_eq!(exec_load_skips_override(None).unwrap_or(default), default);
            assert!(exec_load_skips_override(Some("1")).unwrap_or(default));
            assert!(!exec_load_skips_override(Some("0")).unwrap_or(default));
        }
    }
}

#[test]
fn psv_entry_name_uses_the_entry_offset() {
    let mut psv = vec![0; 56];
    psv[0] = 52;
    psv[52] = 6;
    let strings = b"other\0MSTS_VS_TerrainTransformPassthrough_test\0";
    psv.extend(0u32.to_le_bytes()); // Resource count.
    psv.extend((strings.len() as u32).to_le_bytes());
    psv.extend(strings);
    assert_eq!(psv_entry_name(&psv), Some(&strings[6..strings.len() - 1]));
    psv.pop();
    assert_eq!(psv_entry_name(&psv), None);
}

/// [`translate_built`] of one structurisation.
fn translate_structured(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<HostShader, ShaderError> {
    // Structurisation first: tracing per-lane descriptors needs it (its
    // failure is reported after the earlier stages').
    let st = structure::structure(p);
    let res = resource::track(p, &native.layout, native.stage, st.as_ref().ok())?;
    let io = io::raise(p, native)?;
    let st = st?;
    emit(c, native, p, &st, &io, &res)
}

/// Emits a program whose earlier stages already ran.
pub fn emit(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<HostShader, ShaderError> {
    let _zone = larp_tracy::zone!("shader: emit");
    // `LARP_INTERP_HIGH_HALF` (report or 1): the program's f16 interpolations counted once.
    if interphigh::interp_high_half() != interphigh::InterpHigh::Off {
        interphigh::scan(by_hash::hash(c), native.stage, p);
    }
    ir::with_gone(by_hash::stripped_gone(c), || {
        ir::with_loops_open(by_hash::loops_open(c), || match emit_forms(c, native, p, st, io, res) {
            // A descriptor only measured: once more with eight-dword loads taken for 2D
            // images ([`lower::with_measured_descriptors`]).
            Err(ShaderError::Unsupported { what, .. }) if what == lower::ONLY_DATA => {
                lower::with_measured_descriptors(|| emit_forms(c, native, p, st, io, res))
            }
            r => r,
        })
    })
}

thread_local! {
    /// Whether the last [`emit`] on this thread gave its program in an approximate form: a
    /// console wave64 compute program with each 32-lane host wave as a wave of its own where
    /// that is not proven exact, so a wave-wide result (a tile's OR, sum or count) becomes two
    /// half-wave ones.
    static APPROXIMATE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// See [`APPROXIMATE`]: read right after [`translate`] on the same thread.
pub fn last_approximate() -> bool {
    APPROXIMATE.get()
}

/// [`emit`]: the forms tried ([`choose_form`]), and with `LARP_PAIR_HAZARDS` the form that
/// stands checked for the hazards of two 32-lane host waves running one console wave: then lane
/// pairs, or on a host of 32-lane waves no translation (adapted from skuza-oss/vodka 0.7.1).
fn emit_forms(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<HostShader, ShaderError> {
    if !pair_hazards_on() {
        return choose_form(c, native, p, st, io, res);
    }
    let outer = FORM_HAZARDS.with_borrow_mut(std::mem::take);
    let chosen = choose_form(c, native, p, st, io, res);
    let made = FORM_HAZARDS.with_borrow_mut(|f| std::mem::replace(f, outer));
    let Ok(shader) = chosen else { return chosen };
    let key = dxil_key(&shader.dxil);
    let hazards = made.iter().rev().find(|(k, _)| *k == key).map(|&(_, h)| h).unwrap_or_default();
    if hazards == Hazards::default() {
        return Ok(shader);
    }
    let paired = lane_pairs(c, native, p);
    let hazard = if hazards.loop_barriers {
        "a group barrier in a loop each lane leaves on its own"
    } else {
        "multiple returning LDS counter atomics"
    };
    paired_or_refused(shader, paired, by_hash::current_hash(), host_uses_wave32(), hazard)
}

/// `LARP_PAIR_HAZARDS` (skuza-oss/vodka 0.7.1, after larpcity #6131 and #6509): the lane-pair
/// form of a program whose chosen form has a hazard, or the chosen form on a host of 64-lane
/// waves (where the console wave is one host wave already), or no translation: never a known
/// unsafe split form on a 32-lane host.
fn paired_or_refused(
    chosen: HostShader,
    paired: Result<(HostShader, Option<u32>), ShaderError>,
    hash: u64,
    host_wave32: bool,
    hazard: &str,
) -> Result<HostShader, ShaderError> {
    let why = match paired {
        Ok((shader, wave)) if wave != Some(64) => return Ok(shader),
        _ if !host_wave32 => return Ok(chosen),
        Err(e @ ShaderError::Unsupported { what: lower::ONLY_DATA, .. }) => return Err(e),
        Ok(_) => "the paired form asks for 64-lane waves".to_owned(),
        Err(ShaderError::Unsupported { what, .. }) => what.to_owned(),
        Err(e) => e.to_string(),
    };
    Err(ShaderError::Unsupported {
        offset: 0,
        what: kept_text(format!(
            "program {hash:016x}: {hazard}, in a group of one console wave run as two 32-lane host \
             waves; lane pairs refused: {why}"
        )),
    })
}

/// `text` as the `&'static str` a [`ShaderError`] holds: each distinct text is allocated once
/// and kept for the life of the process (one per program [`paired_or_refused`] refuses).
fn kept_text(text: String) -> &'static str {
    static KEPT: std::sync::Mutex<std::collections::BTreeSet<&'static str>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    let mut kept = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(&known) = kept.get(text.as_str()) {
        return known;
    }
    let new: &'static str = Box::leak(text.into_boxed_str());
    kept.insert(new);
    new
}

/// [`emit_forms`]: the forms tried.
fn choose_form(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<HostShader, ShaderError> {
    // (what an earlier program's lowering on this thread left behind)
    lower::take_needs();
    lower::take_live_quads();
    APPROXIMATE.set(false);
    // the rules of this one program, for every form of it tried below
    let _rules = by_hash::enter(by_hash::rules(c));
    let _hash = by_hash::enter_hash(by_hash::hash(c));
    // (`LARP_NAN_SCRUB`) whether this program is scrubbed
    let _scrub = lower::nancount::enter(by_hash::current_hash(), c.raw);
    // and its lowering details by its own hash ([`by_hash::Lowering`])
    let _lowering = by_hash::enter_lowering(by_hash::lowering(c));
    // A program named in [`by_hash`]: each host wave as a wave of its own, where its wave-wide
    // values are the allocation idiom's ([`lower::wave_local`]), before the form that has the
    // two host waves exchange them.
    if by_hash::rule(c) == Some(by_hash::Rule::LocalWaves)
        && native.stage == HwStage::Cs
        && native.wave64
        && host_uses_wave32()
        && lower::wave_local(p, st).is_ok()
    {
        let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
        if matches!(&local, Ok((_, wave)) if *wave != Some(64)) {
            return local.map(|(shader, _)| shader);
        }
    }
    // A scalar constant load can affect vector results even when its SGPRs
    // are dead at the join. The descriptor-join retry below does not see it.
    if native.stage == HwStage::Cs && native.wave64 && exec_load_skips_enabled(c)
        && by_hash::rules_for_program(c, Some(native)) == by_hash::NO_RULES
    {
        let scalar_loads = ir::with_scalar_load_skips(|| {
            let p = ir::without_scalar_load_skips(p)?;
            let st = structure::structure(&p).ok()?;
            let io = io::raise(&p, native).ok()?;
            let res = resource::track(&p, &native.layout, native.stage, Some(&st)).ok()?;
            let (shader, wave) = emit_program(c, native, &p, &st, &io, &res).ok()?;
            // Leave the usual retry ladder in charge of wave64-only forms
            // on a wave32 host.
            (!host_uses_wave32() || wave != Some(64)).then_some(shader)
        });
        if let Some(shader) = scalar_loads {
            return Ok(shader);
        }
        // The retry must start with the needs from its own lowering.
        lower::take_needs();
    }
    let original = emit_program(c, native, p, st, io, res);
    // A console wave64 compute program on a host that runs the console's waves (64 lanes,
    // AMD) refused where not every lane runs: once more without its early-outs, then
    // without its skips, as the 32-lane forms below do. Both forms are the program as it
    // is (EXEC still masks every vector instruction and effect, and a wave with no lane
    // left walks the region inert), so the cross-lane code then sits where every lane
    // runs. Only for programs that do not translate otherwise; every other program's
    // translation stays as it was. Without this, such programs (16-bit wave sums under a
    // per-lane branch, lane masks read as data) were dropped on such a host.
    if !host_uses_wave32()
        && native.stage == HwStage::Cs
        && native.wave64
        && matches!(&original, Err(ShaderError::Unsupported { what, .. }) if lower::needs_every_lane(what))
    {
        for form in [ir::without_early_outs(p), ir::without_skips(p, false), ir::without_skips(p, true)] {
            let Some(p) = form else { continue };
            let Ok(st) = structure::structure(&p) else { continue };
            let Ok(io) = io::raise(&p, native) else { continue };
            let Ok(res) = resource::track(&p, &native.layout, native.stage, Some(&st)) else { continue };
            let again = emit_program(c, native, &p, &st, &io, &res);
            if again.is_ok() {
                return again.map(|(shader, _)| shader);
            }
        }
    }
    // A console wave64 compute program on a host of 32-lane waves that
    // still needs 64 lanes, or whose cross-lane code sits where not every
    // lane runs: once more with its early-outs left out
    // ([`ir::without_early_outs`]), which is what usually keeps the whole
    // body from being a block every lane runs.
    let stuck = match &original {
        Ok((_, wave)) => *wave == Some(64),
        Err(ShaderError::Unsupported { what, .. }) => lower::needs_every_lane(what),
        Err(_) => false,
    };
    // (a mask with lanes elsewhere is only helped by the exact forms: not by each half-wave
    // on its own)
    let exact_only = matches!(&original, Err(ShaderError::Unsupported { what, .. }) if *what == lower::MASK_ELSEWHERE);
    if stuck && native.stage == HwStage::Cs && native.wave64 && host_uses_wave32() {
        let done = |r: &Result<(HostShader, Option<u32>), ShaderError>| matches!(r, Ok((_, wave)) if *wave != Some(64));
        // A program named in [`by_hash`]: as the console runs it, two console lanes to a
        // host thread ([`lane_pairs`]).
        if by_hash::rule(c) == Some(by_hash::Rule::LanePairs) {
            let paired = lane_pairs(c, native, p);
            if done(&paired) {
                return paired.map(|(shader, _)| shader);
            }
        }
        // Each host wave as a wave of its own (`lower::with_local_waves`),
        // for programs still stopped where not every lane runs. Where the
        // wave operations are the allocation idiom ([`lower::wave_local`])
        // that is exact. Other programs are taken the same way last of all,
        // each half-wave giving its own results (approximate: a tile-wide
        // result becomes two half-tile ones).
        let idiom = |p: &ir::Program, st: &structure::Structured| match lower::wave_local(p, st) {
            Ok(()) => true,
            Err(_) => false,
        };
        // The program in two other forms: without its early-outs, and
        // without any branch that only skips code no lane is left for.
        let form = |p: Option<ir::Program>| {
            p.and_then(|p| {
                let st = structure::structure(&p).ok()?;
                let io = io::raise(&p, native).ok()?;
                let res = resource::track(&p, &native.layout, native.stage, Some(&st)).ok()?;
                Some((p, st, io, res))
            })
        };
        // A program named in [`by_hash`]: as the console runs it. No skip is left out (a
        // lane the console keeps out of a region stays out of it), the per-lane branches
        // around its cross-lane code are the whole wave's ([`widen`]), and the two host
        // waves exchange there.
        if by_hash::rule(c) == Some(by_hash::Rule::WaveWide) {
            let again = widen(c, native, p, false);
            if done(&again) {
                return again.map(|(shader, _)| shader);
            }
        }
        // A program named in [`by_hash`]: as the console runs it. No skip is left out (a
        // lane the console keeps out of a region stays out of it), the per-lane branches
        // around its cross-lane code are the whole wave's ([`widen`]), the two host waves
        // exchange there, and first-lane reads of values made of scalars need no exchange
        // ([`lower::with_made`]).
        if by_hash::rule(c) == Some(by_hash::Rule::WaveWideMade) {
            let again = lower::with_made(|| widen(c, native, p, false));
            if done(&again) {
                return again.map(|(shader, _)| shader);
            }
        }
        let forms = [form(ir::without_early_outs(p)), form(ir::without_skips(p, false))];
        for (p, st, io, res) in forms.iter().flatten() {
            let again = emit_program(c, native, p, st, io, res);
            if done(&again) {
                return again.map(|(shader, _)| shader);
            }
        }
        // exact first: each host wave on its own where that is exact (the idiom, every
        // form; no barriers), then the other exact forms; then approximate
        for exact in [true, false] {
            if !exact {
                // Before anything approximate, the exact forms that cost group barriers.
                // Every skip left out that the code after it cannot see
                // ([`ir::without_skips`], `deep`): most of the body is then code every
                // lane runs, where the two host waves can exchange.
                let deep = form(ir::without_skips(p, true));
                if let Some((p, st, io, res)) = &deep {
                    let again = emit_program(c, native, p, st, io, res);
                    if done(&again) {
                        return again.map(|(shader, _)| shader);
                    }
                }
                // A program named in [`by_hash`]: as the console runs it. The branches around
                // its wave-wide values are taken by the whole console wave ([`widen`], on the
                // program as it is: no skip is left out, so a wave with no lane left for a
                // region stays out of it as on the console), and the two host waves exchange
                // those values there.
                if by_hash::rule(c) == Some(by_hash::Rule::ConsoleBranches) {
                    let again = lower::with_console_branches(|| widen(c, native, p, true));
                    if done(&again) {
                        return again.map(|(shader, _)| shader);
                    }
                }
            }
            if exact_only {
                continue;
            }
            // The program as it is before its other forms: a host wave on
            // its own may leave at an early-out as the console's wave does,
            // so nothing is gained by leaving the early-outs out, and
            // without them the lanes and groups the console drops after a
            // few loads walk every loop on whatever their records hold
            // (CS_Prop_BatchCull and CS_Tree_BatchCull: counts and offsets
            // read from the heap, in loops nested three deep).
            if idiom(p, st) == exact {
                let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                if done(&local) {
                    APPROXIMATE.set(!exact);
                    return local.map(|(shader, _)| shader);
                }
            }
            for f in &forms {
                if let Some((p, st, io, res)) = f
                    && idiom(p, st) == exact
                {
                    let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                    if done(&local) {
                        APPROXIMATE.set(!exact);
                        return local.map(|(shader, _)| shader);
                    }
                }
            }
        }
        if !exact_only {
            // Last: every mask and lane read per host wave.
            for (p, st, io, res) in forms.iter().flatten() {
                let local = lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res));
                if done(&local) {
                    APPROXIMATE.set(true);
                    return local.map(|(shader, _)| shader);
                }
            }
            let local = lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res));
            if done(&local) {
                APPROXIMATE.set(true);
                return local.map(|(shader, _)| shader);
            }
        }
        // Last of all: the per-lane branches around the places still stopped taken as the
        // console takes them, by the whole wave at once ([`widen`]), at two group barriers per
        // such branch, for a program every other form left at 64 lanes. It comes after every
        // other form because it puts group barriers inside branches and loops, and four runs
        // lost the card in a submission of two programs that had just moved to it
        // (`ptfx_CS_lightAtlas_Sprite` and `_Trail`); those programs are taken by an earlier
        // form and never get here. A program left at 64 lanes is refused by a host of 32-lane
        // waves (its pipeline fails, E_INVALIDARG on an RTX 5070), so it never runs either
        // way. On an RTX 5070 this brings `CS_Tiling_Generate_Opaque` and `CS_Visibility` to
        // 32 lanes.
        let deep = form(ir::without_skips(p, true));
        let bases = [
            deep.as_ref().map(|f| &f.0),
            forms[1].as_ref().map(|f| &f.0),
            forms[0].as_ref().map(|f| &f.0),
            Some(p),
        ];
        if let Some(base) = bases.into_iter().flatten().next() {
            let again = widen(c, native, base, false);
            if done(&again) {
                return again.map(|(shader, _)| shader);
            }
        }
        // Still at 64 lanes: the host refuses the pipeline (E_INVALIDARG) and the program
        // never runs. Once more without the cautious half of the stall guard of
        // `ir::without_skips` (a skip kept in front of any region that reads lanes and has a
        // loop; one in front of a loop that provably never ends for an empty wave stays): with
        // it CS_CalcRasterClassificationListCounts (eae3498e6553afa8) and its two variants
        // (67353810417f6c19, 4e9b58cc637d9272) keep the skip in front of the thread-0 prefix sum
        // over the group's waves (0xfb8 in eae3...), whose two loops are bounded by scalar
        // counters and end on any wave, and an RTX 4070 refused all three.
        if matches!(&original, Ok((_, Some(64)))) {
            if ir::stall_guard_off() {
                ir::note_still_wide();
            } else {
                let (again, wide) =
                    ir::without_stall_guard(|| choose_form(c, native, p, st, io, res));
                if again.is_ok() && !wide {
                    return again;
                }
            }
        }
    }
    // SCC of a mask operation joined with a scalar test behind a per-lane skip (the 32-lane
    // trace programs), or a scalar descriptor joined there (`lower::Lower::split_join`): right
    // once the wave takes that skip together ([`widen`]; the lowering has named the skipped
    // blocks).
    let original = match original {
        Err(ShaderError::Unsupported { what, .. })
            if native.stage == HwStage::Cs && what == lower::LANE_MASK =>
        {
            let again = widen(c, native, p, false);
            match again {
                Ok(_) => again,
                // (a descriptor joined after a per-lane skip: each lane's own, non-uniform,
                // rather than no translation)
                Err(_) => lower::with_split_joins(|| emit_program(c, native, p, st, io, res)),
            }
        }
        other => other,
    };
    let original = original.map(|(shader, _)| shader);
    // Retry unsupported programs only. Threading can separate an unknown
    // register value from its apparent use on a mutually exclusive path.
    if !matches!(original, Err(ShaderError::Unsupported { .. })) {
        return original;
    }
    let edges = threading::constant_edges(p, st);
    if edges.is_empty() {
        return original;
    }
    let p = ir::thread_edges(p, &edges)?;
    let st = structure::structure(&p)?;
    let io = io::raise(&p, native)?;
    let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
    match emit_program(c, native, &p, &st, &io, &res) {
        // (a descriptor joined after a per-lane skip, as above: each lane's own rather than
        // no translation)
        Err(ShaderError::Unsupported { what, .. }) if what == lower::LANE_MASK => {
            lower::with_split_joins(|| emit_program(c, native, &p, &st, &io, &res))
        }
        r => r,
    }
    .map(|(shader, _)| shader)
}

#[cfg(test)]
thread_local! {
    /// How many branches the last [`widen`] on this thread took wave-wide, for tests.
    pub(super) static WIDENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `p` (a console wave64 compute program on a host of 32-lane waves) with the per-lane
/// branches around its cross-lane code taken wave-wide ([`structure::structure_wide`]): the
/// lowering names the blocks where the two host waves must meet and could not
/// (`lower::take_needs`), the branches whose regions hold them are widened, and so on until
/// it translates or a branch cannot be widened. Only where a thread group is one console
/// wave: with several, the waves of a group would decide differently and a barrier inside
/// such a branch would wait for threads that never come.
///
/// `per_lane_resources`: the resources are tracked on the per-lane form of the program
/// instead of the widened one. A waterfall loop is proven on what a lane knows where it
/// enters the loop ([`resource::track`]); inside a widened branch a lane knows nothing of
/// its own EXEC bit, the proof fails, and the loop's first-lane read would be exchanged
/// between the host waves inside a loop each lane leaves on its own. The loop is the same
/// console code either way: a lane in EXEC is served on the pass that reads its own value,
/// and a lane outside EXEC (which the per-lane form does not bring there) has every
/// instruction of the loop masked off and leaves after one pass.
fn widen(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    per_lane_resources: bool,
) -> Result<(HostShader, Option<u32>), ShaderError> {
    const NOT: ShaderError = ShaderError::Unsupported {
        offset: 0,
        what: "wave-wide branches in a thread group of several console waves",
    };
    match native.io {
        // (a program whose waves are the host's meets no one: no barrier, any group)
        crate::native::StageIo::Cs(_) if !(native.wave64 && host_uses_wave32()) => {}
        crate::native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() == 64 => {}
        _ => return Err(NOT),
    }
    let mut wide = std::collections::HashSet::new();
    let per_lane = if per_lane_resources {
        let st = structure::structure(p)?;
        Some(resource::track(p, &native.layout, native.stage, Some(&st))?)
    } else {
        None
    };
    loop {
        let st = structure::structure_wide(p, &wide)?;
        let io = io::raise(p, native)?;
        let tracked;
        let res = match &per_lane {
            Some(res) => res,
            None => {
                tracked = resource::track(p, &native.layout, native.stage, Some(&st))?;
                &tracked
            }
        };
        lower::take_needs();
        let r = emit_program(c, native, p, &st, &io, res);
        let needs = lower::take_needs();
        // (or translated for 64-lane waves still: shared memory read and written where not
        // every lane runs, whose blocks the lowering names too)
        let stuck = matches!(&r, Err(ShaderError::Unsupported { what, .. })
                if lower::needs_every_lane(what) || *what == lower::LANE_MASK && !needs.is_empty())
            || matches!(&r, Ok((_, Some(64)))) && !needs.is_empty();
        if !stuck {
            // The console-wave form ([`lower::with_made`]) gives every thread the console
            // wave's scalars only if none written where some lanes run is read where the
            // others run too (a thread that skipped the writer would hold another value):
            // refused otherwise.
            if lower::made_on() && r.is_ok() {
                let escapes = lower::scalar_escapes(p, &st);
                if escapes.is_none_or(|e| !e.is_empty()) {
                    return Err(ShaderError::Unsupported {
                        offset: 0,
                        what: "a scalar written where some lanes run, read where the others run",
                    });
                }
            }
            #[cfg(test)]
            WIDENED.set(wide.len());
            return r;
        }
        let more: Vec<usize> = lower::branches_around_of(p, &st, res, native, &needs)
            .unwrap_or_default()
            .into_iter()
            .filter(|b| !wide.contains(b))
            .collect();
        if more.is_empty() {
            #[cfg(test)]
            WIDENED.set(wide.len());
            return r;
        }
        wide.extend(more);
    }
}

/// The bits of a corner's vertex index in a mesh primitive export. The hardware's export
/// gives each corner ten bits: a 9-bit index and above it the corner's edge flag (bits 9,
/// 19 and 29), which is no part of the index. `LARP_MESH_EDGE_FLAGS=1` reads it so;
/// without it all ten bits are taken as the index, and a primitive with an edge flag set
/// names a vertex past the declared count and is culled.
fn corner_index_mask() -> u32 {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("LARP_MESH_EDGE_FLAGS").is_some_and(|v| v == "1")) {
        0x1FF
    } else {
        0x3FF
    }
}

/// A console wave64 compute program for a host of 32-lane waves, exact and without a group
/// barrier in its body: the program as the console runs it, each host thread running two
/// console lanes.
///
/// Every branch on a lane mask is taken by the whole wave ([`structure::structure_wide`]
/// with all of them), so the lanes of a wave stay together from the first instruction to the
/// last as on the console, EXEC is a guard on each vector instruction, and a scalar register
/// holds the wave's one value. Lowered as for a host of 64-lane waves, that is the console's
/// program lane for lane. [`lower::with_lane_pairs`] then gives each host thread lanes `n` and
/// `n + 32` of a console wave: a host wave of 32 holds all 64, and a ballot, a reduction, a
/// first-lane read is the console wave's without anything crossing between host waves.
///
/// For a thread group of whole console waves that uses no group memory (the console waves of
/// a group then share nothing; each is a host wave of the group's `threads / 2` host
/// threads).
fn lane_pairs(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<(HostShader, Option<u32>), ShaderError> {
    let per_lane = structure::structure(p)?;
    let wide: std::collections::HashSet<usize> =
        (0..p.blocks.len()).filter(|&b| per_lane.wave_any.get(b).copied().flatten().is_some()).collect();
    let st = structure::structure_wide(p, &wide)?;
    let io = io::raise(p, native)?;
    let res = resource::track(p, &native.layout, native.stage, Some(&st))?;
    lower::take_needs();
    let r = lower::with_lane_pairs(|| emit_program(c, native, p, &st, &io, &res));
    lower::take_needs();
    r
}

/// The translated program, and the wave size it requires of the host.
fn emit_program(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<(HostShader, Option<u32>), ShaderError> {
    let sig = |fourcc| -> Result<Vec<container::SigElement>, ShaderError> {
        match c.part(fourcc) {
            Some(part) => signature(part.data),
            None => Ok(Vec::new()),
        }
    };
    let pixel = native.stage == HwStage::Ps;
    let mut inputs = sig(FourCC::ISG1)?;
    let mut outputs = sig(FourCC::OSG1)?;
    // Interpolation as the console container's PSV0 declares it, falling back
    // to DXC's defaults when no PSV0 is present; pixel inputs that are read
    // also get the mode their barycentrics say.
    let psv_modes = c
        .part(FourCC::PSV0)
        .and_then(|p| psv_interps(p.data, pixel));
    let interpolated = if pixel { &mut inputs } else { &mut outputs };
    for e in interpolated {
        let from_psv = psv_modes.as_ref().and_then(|m| {
            let key = match e.row {
                Some(r) => (true, r, e.col, 0),
                None => (false, 0, 0, e.kind),
            };
            m.get(&key).copied().filter(|&mode| mode != 0)
        });
        e.interp = from_psv.unwrap_or(match (e.kind, e.comp) {
            (3, _) => 4,
            // Constant, as DXC declares it (the AMD compiler crashed on a
            // front face without a mode).
            (13, _) => 1,
            // Until a read says which mode (`lower`).
            (28, _) => 2,
            (0 | 6 | 7, 9) => 2,
            (0, _) => 1,
            _ => 0,
        });
    }
    // With a conservative depth output (SV_DepthLessEqual, GreaterEqual) DXIL
    // wants the position centroid (or per sample), as DXC declares it then.
    if pixel && outputs.iter().any(|e| matches!(e.kind, 18 | 19)) {
        for e in inputs.iter_mut().filter(|e| e.kind == 3) {
            if !matches!(e.interp, 5 | 7) {
                e.interp = 5;
            }
        }
    }
    // Per-primitive outputs are constant. The console never exports a
    // primitive id or cull flag a mesh shader writes (it culls with the
    // primitive export), so those rows are left out.
    let mut prims = sig(FourCC::PSG1)?;
    prims.retain(|e| !matches!(e.kind, 10 | 30));
    for e in &mut prims {
        e.interp = 1;
    }
    // A mesh group's id arrives multiplied by max(threads, vertices,
    // primitives) (the code divides by that); the thread count is in PSV0
    // from runtime info version 2 on.
    // shortcut: older containers fall back to the group's lane count, right
    // when the HLSL group fills its waves (the title's do).
    let mesh_stride = match &native.io {
        crate::native::StageIo::Ms(ms) => {
            let psv = c.part(FourCC::PSV0).map(|p| p.data);
            let threads = psv
                .filter(|d| crate::dxbc::u32_at(d, 0).is_ok_and(|n| n >= 48))
                .and_then(|d| crate::dxbc::u32_at(d, 4 + 36).ok());
            threads.map_or(ms.threads, |t| {
                t.max(ms.max_vertices).max(ms.max_primitives)
            })
        }
        _ => 0,
    };
    let parts = lower::Parts {
        native,
        p,
        st,
        io,
        res,
        inputs,
        outputs,
        prims,
        mesh_stride,
    };
    let l = lower::with_idle_lds_reads(by_hash::idle_lds_reads(c), || lower::lower(&parts))?;
    let wave_size = l.wave_size;
    let hazards = Hazards { loop_barriers: l.loop_barriers, split_lds_atomics: l.split_lds_atomics };
    let shader = HostShader {
        stage: native.stage,
        dxil: l.dxil,
        user_data: l.user_data,
        static_samplers: l
            .samplers
            .iter()
            .enumerate()
            .map(|(n, &w)| {
                let mut s = StaticSampler::from_words(w);
                if l.cmp_samplers >> n & 1 != 0 {
                    s.filter |= 0x80;
                }
                s
            })
            .collect(),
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
    if hazards != Hazards::default() {
        FORM_HAZARDS.with_borrow_mut(|f| f.push((dxil_key(&shader.dxil), hazards)));
    }
    Ok((shader, wave_size))
}

/// Per-element interpolation modes from a console container's `PSV0` part,
/// keyed by `(allocated, row, col, unallocated_kind)`.
fn psv_interps(
    d: &[u8],
    inputs: bool,
) -> Option<std::collections::HashMap<(bool, u32, u8, u8), u8>> {
    use crate::dxbc::u32_at;
    let info_sz = u32_at(d, 0).ok()? as usize;
    if info_sz < 36 || 4 + info_sz > d.len() {
        return None;
    }
    let in_el = usize::from(*d.get(4 + 28)?);
    let out_el = usize::from(*d.get(4 + 29)?);
    let mut pos = 4 + info_sz;
    let res_cnt = u32_at(d, pos).ok()? as usize;
    pos += 4;
    if res_cnt > 0 {
        let res_sz = u32_at(d, pos).ok()? as usize;
        pos = pos.checked_add(4)?.checked_add(res_cnt.checked_mul(res_sz)?)?;
    }
    let str_len = u32_at(d, pos).ok()? as usize;
    pos = pos.checked_add(4)?.checked_add(str_len)?;
    let idx_cnt = u32_at(d, pos).ok()? as usize;
    pos = pos.checked_add(4)?.checked_add(idx_cnt.checked_mul(4)?)?;
    if pos >= d.len() {
        return Some(std::collections::HashMap::new());
    }
    let el_sz = u32_at(d, pos).ok()? as usize;
    pos += 4;
    if el_sz < 14 {
        return None;
    }
    let (start, count) = if inputs { (0, in_el) } else { (in_el, out_el) };
    let end = start.checked_add(count)?;
    if pos.checked_add(end.checked_mul(el_sz)?)? > d.len() {
        return None;
    }
    let mut out = std::collections::HashMap::with_capacity(count);
    for k in start..end {
        let e = &d[pos + k * el_sz..pos + (k + 1) * el_sz];
        let alloc = e[10] >> 6 & 1 != 0;
        let key = if alloc {
            (true, u32::from(e[9]), (e[10] >> 4) & 3, 0)
        } else {
            (false, 0, 0, e[11])
        };
        out.insert(key, e[13]);
    }
    Some(out)
}

/// The rows of an `ISG1`/`OSG1` part.
fn signature(part: &[u8]) -> Result<Vec<container::SigElement>, ShaderError> {
    use crate::dxbc::u32_at;
    let count = u32_at(part, 0)? as usize;
    let base = u32_at(part, 4)? as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let at = base + 32 * i;
        let name_at = u32_at(part, at + 4)? as usize;
        let name = part
            .get(name_at..)
            .and_then(|s| s.split(|&b| b == 0).next())
            .ok_or(ShaderError::Malformed("signature name out of bounds"))?;
        let mask = *part
            .get(at + 24)
            .ok_or(ShaderError::Malformed("truncated"))?;
        if u32_at(part, at + 28)? != 0 {
            return Err(ShaderError::Unsupported {
                offset: 0,
                what: "a minimum-precision signature element",
            });
        }
        if u32_at(part, at)? != 0 {
            return Err(ShaderError::Unsupported {
                offset: 0,
                what: "a signature element of another stream",
            });
        }
        let kind = match u32_at(part, at + 12)? {
            0 => 0,
            1 => 3,
            2 => 6,
            3 => 7,
            4 => 4,
            5 => 5,
            6 => 1,
            7 => 10,
            8 => 2,
            9 => 13,
            10 => 12,
            64 => 16,
            65 => 17,
            66 => 14,
            67 => 19,
            68 => 18,
            69 => 20,
            70 => 15,
            23 => 28, // barycentrics
            25 => 30, // cull primitive
            _ => {
                return Err(ShaderError::Unsupported {
                    offset: 0,
                    what: "a system value in the signature",
                });
            }
        };
        // 16-bit elements are declared 32-bit; reading or writing one
        // converts (16-bit values travel packed on the console).
        let raw = u32_at(part, at + 16)?;
        let comp = match (kind, raw) {
            // DXIL declares the front face a uint (the validator insists).
            (13, _) => 5,
            (_, 1 | 4) => 5,
            (_, 2 | 5) => 4,
            (_, 3 | 6) => 9,
            (_, c) => {
                return Err(ShaderError::Unsupported {
                    offset: 0,
                    what: match c {
                        0 => "a signature element of unknown type",
                        _ => "a 64-bit signature element",
                    },
                });
            }
        };
        let register = u32_at(part, at + 20)?;
        out.push(container::SigElement {
            name: String::from_utf8_lossy(name).into_owned(),
            index: u32_at(part, at + 8)?,
            kind,
            comp,
            interp: 0,
            row: (register != u32::MAX).then_some(register),
            col: mask.trailing_zeros().min(3) as u8,
            cols: mask.count_ones().max(1) as u8,
            usage: 0,
            half: (4..=6).contains(&raw),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod no_live_quads_tests {
    use super::{AMD, NoLiveQuads, ir, leaves_at_kills_first, live_quads_host_for, read_no_live_quads};

    const NVIDIA: u32 = 0x10DE;
    const INTEL: u32 = 0x8086;
    const A: u64 = 0xc10e_7d95_d826_6d2a;
    const B: u64 = 0x43fc_2af1_f709_20f1;

    fn parse(value: Option<&str>) -> NoLiveQuads {
        read_no_live_quads(value).0
    }

    /// The IR of a wave64 program of `words` and `s_endpgm`.
    fn program(words: &[u32]) -> ir::Program {
        let code: Vec<u8> = words.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
        ir::build(&code, true, 16).expect("ir::build")
    }

    #[test]
    fn unset_is_on_for_amd_under_windows_and_off_for_nvidia_and_intel() {
        assert!(live_quads_host_for(AMD, false));
        assert!(!live_quads_host_for(AMD, true), "under Wine");
        // This PC's card: unset changes nothing on NVIDIA.
        assert!(!live_quads_host_for(NVIDIA, false));
        assert!(!live_quads_host_for(INTEL, false));
        assert!(!live_quads_host_for(0, false));
        for unset in [None, Some(""), Some("  ")] {
            let asked = parse(unset);
            assert_eq!(asked, NoLiveQuads::ByHost);
            assert!(asked.takes(live_quads_host_for(AMD, false), A));
            assert!(!asked.takes(live_quads_host_for(NVIDIA, false), A));
            assert!(!asked.takes(live_quads_host_for(INTEL, false), A));
            assert_eq!(asked.key(live_quads_host_for(NVIDIA, false)), None);
            assert_eq!(asked.key(live_quads_host_for(AMD, false)).as_deref(), Some("all"));
        }
    }

    #[test]
    fn the_switch_overrides_the_vendor() {
        for off in ["0", "off", "none", " OFF ", "false", "No"] {
            let asked = parse(Some(off));
            assert_eq!(asked, NoLiveQuads::None, "{off:?}");
            assert!(!asked.takes(live_quads_host_for(AMD, false), A), "{off:?} on AMD");
        }
        for all in ["1", "on", "all", "All", "true", " YES "] {
            let asked = parse(Some(all));
            assert_eq!(asked, NoLiveQuads::All, "{all:?}");
            assert!(asked.takes(live_quads_host_for(NVIDIA, false), A), "{all:?} on NVIDIA");
            assert!(asked.takes(live_quads_host_for(AMD, true), A), "{all:?} under Wine");
        }
    }

    #[test]
    fn a_list_takes_the_programs_it_names_only_on_any_host() {
        let asked = parse(Some(" C10E7D95D8266D2A , 43fc2af1f70920f1,c10e7d95d8266d2a,"));
        assert_eq!(asked, NoLiveQuads::Named(vec![B, A]));
        for amd in [false, true] {
            assert!(asked.takes(amd, A) && asked.takes(amd, B));
            assert!(!asked.takes(amd, A + 1));
        }
        assert_eq!(parse(Some("0xc10e7d95d8266d2a, 0X43FC2AF1F70920F1")), NoLiveQuads::Named(vec![B, A]));
        for all in ["all,c10e7d95d8266d2a", "c10e7d95d8266d2a, ALL", "all,xyz"] {
            assert_eq!(parse(Some(all)), NoLiveQuads::All, "{all:?}");
        }
    }

    #[test]
    fn a_value_that_is_no_list_of_hashes_is_as_unset_and_its_entries_are_named() {
        for bad in ["maybe", "c10e7d95", "c10e7d95d8266d2a,xyz", "c10e7d95d8266d2a;43fc2af1f70920f1", ",", "0,c10e7d95d8266d2a", "0x0c10e7d95d8266d2a"] {
            assert_eq!(parse(Some(bad)), NoLiveQuads::ByHost, "{bad:?}");
        }
        let unread = |value: &str| read_no_live_quads(Some(value)).1;
        assert_eq!(unread("c10e7d95d8266d2a, XYZ ,c10e7d95"), ["XYZ", "c10e7d95"]);
        assert_eq!(unread("0,c10e7d95d8266d2a"), ["0"]);
        for read_all in ["", "0", "true", "all,c10e7d95d8266d2a", "0xc10e7d95d8266d2a,", ","] {
            assert!(unread(read_all).is_empty(), "{read_all:?}");
        }
    }

    /// The cache's key holds the switch only where it takes a program, one spelling of each
    /// choice: AMD's default and NVIDIA's, and the on and off arms, are never served each
    /// other's translations, and a host it changes nothing for keys as before.
    #[test]
    fn the_cache_key_differs_exactly_where_the_translations_do() {
        let key = |value: Option<&str>, vendor: u32| parse(value).key(live_quads_host_for(vendor, false));
        assert_eq!(key(None, NVIDIA), None);
        assert_eq!(key(Some("0"), NVIDIA), None);
        assert_eq!(key(Some("0"), AMD), None);
        assert_eq!(key(None, AMD).as_deref(), Some("all"));
        assert_ne!(key(None, AMD), key(None, NVIDIA));
        assert_ne!(key(Some("1"), AMD), key(Some("0"), AMD));
        assert_ne!(key(Some("1"), NVIDIA), key(Some("0"), NVIDIA));
        assert_eq!(key(Some("ALL"), NVIDIA), key(None, AMD));
        assert_eq!(key(Some("all,c10e7d95d8266d2a"), INTEL), key(None, AMD));
        let list = key(Some("c10e7d95d8266d2a,43fc2af1f70920f1"), AMD);
        assert_eq!(list.as_deref(), Some("43fc2af1f70920f1,c10e7d95d8266d2a"));
        assert_eq!(key(Some(" 43FC2AF1F70920F1 ,c10e7d95d8266d2a, 43fc2af1f70920f1"), NVIDIA), list);
        assert_ne!(list, key(Some("all"), AMD));
        assert_ne!(key(Some("c10e7d95d8266d2a"), AMD), list);
        for value in [None, Some("0"), Some("all"), Some("c10e7d95d8266d2a"), Some("junk")] {
            for amd in [false, true] {
                let asked = parse(value);
                let takes_some = asked.takes(amd, A) || asked.takes(amd, B);
                assert_eq!(asked.key(amd).is_some(), takes_some, "{value:?} amd={amd}");
            }
        }
    }

    /// Only pixel programs with a kill their quad goes on past (an `s_wqm` of the live mask)
    /// change form: one without is translated as before, whatever the switch and the card.
    #[test]
    fn a_pixel_program_without_live_quad_kills_is_translated_as_before() {
        let plain = program(&[0x7E02_0281]); // v_mov_b32 v1, 1
        let killing = program(&[
            0xBEFE_0A0C, // s_wqm_b64 exec, s[12:13]
            0x7E02_0281, // v_mov_b32 v1, 1
        ]);
        assert!(super::structure::live_quad_sources(&plain).is_empty());
        assert!(!super::structure::live_quad_sources(&killing).is_empty());
        let named = NoLiveQuads::Named(vec![A]);
        for asked in [parse(None), parse(Some("1")), parse(Some("0")), named.clone()] {
            for amd in [false, true] {
                assert!(!leaves_at_kills_first(&asked, amd, || A, &plain), "{asked:?} amd={amd}");
            }
        }
        // A program with such a kill: by the card unless the switch says.
        assert!(leaves_at_kills_first(&parse(None), live_quads_host_for(AMD, false), || A, &killing));
        assert!(!leaves_at_kills_first(&parse(None), live_quads_host_for(NVIDIA, false), || panic!("no hash asked"), &killing));
        assert!(leaves_at_kills_first(&parse(Some("1")), live_quads_host_for(NVIDIA, false), || A, &killing));
        assert!(!leaves_at_kills_first(&parse(Some("0")), live_quads_host_for(AMD, false), || A, &killing));
        assert!(leaves_at_kills_first(&named, false, || A, &killing));
        assert!(!leaves_at_kills_first(&named, true, || B, &killing));
    }

    #[test]
    fn the_start_line_says_which_form_and_why() {
        let said = |value: Option<&str>, vendor: u32, wine: bool| parse(value).said(vendor, wine);
        let amd = said(None, AMD, false);
        assert!(amd.contains("leave at the kill") && amd.contains("default on AMD"), "{amd}");
        let nv = said(None, NVIDIA, false);
        assert!(nv.contains("go on with their quad") && nv.contains("default on an NVIDIA card"), "{nv}");
        assert!(said(None, AMD, true).contains("under Wine"));
        assert!(said(Some("0"), AMD, false).contains("go on with their quad (LARP_NO_LIVE_QUADS=0)"));
        let on = said(Some("1"), NVIDIA, false);
        assert!(on.contains("leave at the kill") && on.ends_with("(LARP_NO_LIVE_QUADS=1)"), "{on}");
        assert!(said(Some("c10e7d95d8266d2a"), INTEL, false).contains("the 1 pixel programs LARP_NO_LIVE_QUADS names"));
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_SMEM_VEC: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_SMEM_VEC` (on, as in dilih-stable 1.4 from sozialamt's PR #354; `0` turns it off): multi-dword
/// `s_buffer_load_dwordx2/x4/x8/x16` (SRV, heap-picked buffer, table constants at offsets the code computes)
/// and `global_load_dwordx2/x3/x4` emit vectorized `rawBufferLoad` calls (up to 4 dwords,
/// `mask = (1 << len) - 1, align = 4`) instead of one 1-dword load (plus offset add, `shifted` wrap check,
/// and `UMin` clamp) per dword. Exact: D3D12 `rawBufferLoad` bounds-checks per 32-bit component. The
/// fixed-offset table constants keep `LARP_CONSTANTS_CACHED`'s path. Part of the translation: the shader
/// cache keys on it.
pub fn smem_vec() -> bool {
    #[cfg(test)]
    if let Some(v) = TEST_SMEM_VEC.get() {
        return v;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SMEM_VEC").map_or(true, |v| v.trim() != "0"))
}

/// `LARP_PAIR_HAZARDS`: which result stands for a program whose chosen form has a hazard
/// (after skuza-oss/vodka 0.7.1's `paired_retry_tests`).
#[cfg(test)]
mod pair_hazard_tests {
    use super::*;

    fn host_shader(stage: HwStage) -> HostShader {
        HostShader {
            stage,
            dxil: Vec::new(),
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            direct_constants: Vec::new(),
        }
    }

    const HAZARD: &str = "multiple returning LDS counter atomics";

    #[test]
    fn a_paired_form_of_32_lanes_stands_in_for_the_split_one() {
        let paired = Ok((host_shader(HwStage::Ps), Some(32)));
        let r = paired_or_refused(host_shader(HwStage::Cs), paired, 0x1234, true, HAZARD);
        assert_eq!(r.map(|s| s.stage), Ok(HwStage::Ps), "the paired form");
    }

    #[test]
    fn on_a_32_lane_host_a_program_that_does_not_pair_is_refused() {
        let paired = Err(ShaderError::Unsupported { offset: 0, what: "lane pairs: a per-lane loop" });
        let Err(ShaderError::Unsupported { what, .. }) =
            paired_or_refused(host_shader(HwStage::Cs), paired, 0x369c_be90_6ea7_2764, true, HAZARD)
        else {
            panic!("refused")
        };
        assert!(what.starts_with("program 369cbe906ea72764: multiple returning LDS counter atomics"), "{what}");
        assert!(what.ends_with("lane pairs refused: lane pairs: a per-lane loop"), "{what}");
        // a form that still asks for 64 lanes is no pairing either
        let wide = Ok((host_shader(HwStage::Cs), Some(64)));
        assert!(paired_or_refused(host_shader(HwStage::Cs), wide, 1, true, HAZARD).is_err());
    }

    #[test]
    fn a_64_lane_host_keeps_the_chosen_form() {
        let paired = Err(ShaderError::Unsupported { offset: 0, what: "lane pairs: a per-lane loop" });
        let r = paired_or_refused(host_shader(HwStage::Cs), paired, 1, false, HAZARD);
        assert_eq!(r.map(|s| s.stage), Ok(HwStage::Cs));
    }

    #[test]
    fn a_data_refusal_of_the_paired_form_stands_for_the_measured_retry() {
        let paired = Err(ShaderError::Unsupported { offset: 0x2F, what: lower::ONLY_DATA });
        assert_eq!(
            paired_or_refused(host_shader(HwStage::Cs), paired, 1, true, HAZARD),
            Err(ShaderError::Unsupported { offset: 0x2F, what: lower::ONLY_DATA })
        );
    }

    /// With the switch off, a group of one console wave keeps refusing group memory in the
    /// pairing, as before 0.7.1.
    #[test]
    fn off_one_wave_pairs_refuse_group_memory_as_before() {
        use super::bitcode::{Module, Term};
        let was = TEST_PAIR_HAZARDS.replace(Some(false));
        let mut m = Module::default();
        let i32t = m.int(32);
        let arr = m.array(4, i32t);
        let _lds = m.global("lds", arr, 3);
        let entry = m.new_block();
        m.terminate(entry, Term::Ret);
        let off = m.pair_lanes(None);
        TEST_PAIR_HAZARDS.set(Some(true));
        let on = m.pair_lanes(None);
        TEST_PAIR_HAZARDS.set(was);
        assert_eq!(off, Err("lane pairs: thread-group memory"));
        assert!(on.is_ok(), "{on:?}");
    }
}

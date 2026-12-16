//! A DXIL vertex, pixel, compute or mesh shader under construction: the module,
//! the `dx.op` declarations it calls, its signatures and bound resources,
//! and the metadata and container that wrap it up (SM 6.6, validator 1.6).

use super::bitcode::{Attr, Bin, Md, Module, Ty, V, pred};
use super::container::{self, Binding, Psv, SigElement};

#[cfg(test)]
thread_local! {
    /// `(sampler, nonuniform)` of each view-heap handle made on this thread
    /// ([`Shader::heap_handle`]), for tests.
    pub(crate) static HEAP_HANDLES: std::cell::RefCell<Vec<(bool, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Where the shader reads its user data: `b0` in this space.
pub const USER_DATA_SPACE: u32 = 0;
/// Where immediate samplers are bound: `s<n>` in this space.
pub const SAMPLER_SPACE: u32 = 0;
/// Where root CBVs and SRVs are bound: `b<root parameter index>` and
/// `t<root parameter index>` in this space.
pub const ROOT_CBV_SPACE: u32 = 1;

/// The root SRV `t<SLOT_STRIDES>` in [`ROOT_CBV_SPACE`] of a shader that
/// reads buffers through descriptors it picks from the view heap at an
/// index it computes (SM 6.6 dynamic resources): a raw buffer of
/// [`SLOT_STRIDES_COUNT`] dwords the host keeps, dword `i` the bytes per
/// element of the buffer view at heap slot `i` (0: none or not a buffer).
/// The console's descriptor holds that stride and its hardware multiplies
/// the element index by it; the program's code does not say it, and the
/// used-resource list only names what tables hold. A shader that has this
/// root SRV also tells the host that the buffer views of the whole heap
/// must be ready when it runs, not only those its tables name. The dword's
/// top bits say more of a typed buffer view ([`VIEW_INTEGER`],
/// [`VIEW_SIGNED`]): a reader of the stride takes [`VIEW_STRIDE_BITS`].
pub const SLOT_STRIDES: u8 = 255;
/// Dwords of the [`SLOT_STRIDES`] buffer: heap indices are clamped to it.
pub const SLOT_STRIDES_COUNT: u32 = 1 << 21;
/// The bits of a [`SLOT_STRIDES`] dword that hold the stride.
pub const VIEW_STRIDE_BITS: u32 = (1 << 30) - 1;
/// In a [`SLOT_STRIDES`] dword: a typed buffer view of an integer format
/// (`UINT` or `SINT`), whose 16-bit typed accesses (`_d16`) move the
/// channels' low 16 bits, not halves converted to and from floats (the
/// face network keeps its tensors in `R16G16B16A16_UINT` and `R16_UINT`
/// views). After commit 4243a96a (by cool_fox 9a6c829d6).
pub const VIEW_INTEGER: u32 = 1 << 31;
/// With [`VIEW_INTEGER`]: a signed (`SINT`) format.
pub const VIEW_SIGNED: u32 = 1 << 30;

/// The root SRV `t<SLOT_SHIFTS>` in [`ROOT_CBV_SPACE`] of a shader that
/// reads a buffer through a descriptor from a table or the view heap: a raw
/// buffer of [`SLOT_STRIDES_COUNT`] dwords the host keeps, dword `i` the
/// bytes (0, 4, 8 or 12) by which the raw view at host view heap slot `i`
/// begins before the console's view it was made from (0 for any other
/// kind of view). D3D12 requires a raw view to begin on 16 bytes; the
/// console's untyped views (structured and raw) begin on any dword (the
/// instance culling's index lists), so the host makes each from
/// the 16 bytes at or below its start. The shader adds the dword to every
/// byte offset through such a view, except where the sum passes 2^32 (an
/// offset the console finds outside the view stays outside it), and takes
/// it from the bytes a size query reports. Root views have their own
/// dword for it ([`USER_VIEW_BIAS`]).
///
/// A slot that shows a host ray-tracing structure has [`SHIFT_STRUCTURE`]
/// there instead.
pub const SLOT_SHIFTS: u8 = 253;

/// The [`SLOT_SHIFTS`] dword of a host view heap slot that shows a host
/// ray-tracing structure (`larp_gpu::rt::show`), and of no other slot. A
/// replacement that picks a structure from the view heap by a slot it reads
/// from memory (a light record's) traces only a slot with it
/// (`shaders/replace/trace_shadow_rays.hlsli` `shows_structure`): any other
/// descriptor read as a structure is undefined, and on AMD RDNA 2 the walk
/// took its bytes as a node address, page-faulted in the descriptor range
/// and removed the device, or never ended and hung the GPU, at the world's
/// first frames. No raw read goes through such a slot, so no offset takes it.
pub const SHIFT_STRUCTURE: u32 = 0x80;

/// `LARP_SHIFT_PACKED` (on by default, `=0` turns it off; after larpcity/larp #5478 by
/// xinsys, GPL-3.0-or-later, CREDITS.md): the host writes a raw view's shift of 4, 8 or 12
/// bytes (its [`SLOT_SHIFTS`] dword) also into bits 28..29 of the view's word in a table's
/// list ([`SLOT_TABLES`]), as `shift / 4`, where the word is a slot (no [`BYTES_IN_HEAP`]);
/// any other shift leaves them 0 (the views it is written for have none: [`SHIFT_STRUCTURE`]
/// is never read as an offset). A translation then takes the shift of a view it reads
/// through a list from the word it already loaded (`(word >> 26) & 12`) instead of a load
/// from [`SLOT_SHIFTS`], and takes the word's slot with those bits cleared
/// ([`PACKED_SHIFT_MASK`]). Views picked from the view heap read [`SLOT_SHIFTS`] as before.
/// Host and translation must agree: the switch is in `SWITCHES` (cache key), and the host
/// gives a replacement's lists the words with the bits cleared.
pub fn shift_packed_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var_os("LARP_SHIFT_PACKED").is_some_and(|v| v == "0"))
}

/// The bits of a table list's slot word that hold its raw view's shift over 4
/// ([`shift_packed_on`]).
pub const PACKED_SHIFT_MASK: u32 = 0x3000_0000;
/// A table list's slot word without [`PACKED_SHIFT_MASK`] (bit 31 kept).
pub const PACKED_WORD_KEEP: u32 = !PACKED_SHIFT_MASK;

/// The word a table's list holds for the view at host slot `word` whose [`SLOT_SHIFTS`]
/// dword is `shift` ([`shift_packed_on`]): a word with [`BYTES_IN_HEAP`] as it is; a slot
/// with `shift / 4` in bits 28..29 where `shift` is 4, 8 or 12 and the switch is on.
pub fn pack_table_word(word: u32, shift: u32) -> u32 {
    if word & BYTES_IN_HEAP != 0 {
        return word;
    }
    let slot = word & PACKED_WORD_KEEP;
    if shift_packed_on() && matches!(shift, 4 | 8 | 12) { slot | (shift >> 2) << 28 } else { slot }
}

/// The slot of a table list's word ([`pack_table_word`]): bits 28..29 cleared where it
/// names a slot; a word with [`BYTES_IN_HEAP`] as it is.
pub fn table_word_slot(word: u32) -> u32 {
    if word & BYTES_IN_HEAP != 0 { word } else { word & PACKED_WORD_KEEP }
}

/// `t<SLOT_TABLES>` in [`ROOT_CBV_SPACE`] is a raw buffer of host view
/// slots the host binds for the stage: a view table's user-data dword is
/// the byte offset of the table's list there times 8, and the descriptor at
/// byte `b` of the table (its address as the console code computes it) is
/// the view at the heap slot in dword `b / 32` of the list. A stage that
/// reads a view table's descriptor lists the slot in
/// [`super::HostShader::root_srvs`]. Sampler tables are not read through
/// lists.
///
/// The dword of a constant view says where its constants lie, and the
/// shader reads them as raw bytes: with [`CONSTANTS_IN_HEAP`] set, at the
/// offset in its low 28 bits, in units of 16 bytes, of the raw view at
/// heap slot [`heap_view_slot`]; otherwise at byte 0 of the raw view at the
/// heap slot the dword names.
///
/// The dword of a buffer view may say the same of the view's bytes
/// ([`BYTES_IN_HEAP`]), except where the shader takes the dword as a slot
/// alone ([`super::HostShader::slot_views`]): the host then makes no view
/// of them.
pub const SLOT_TABLES: u8 = 252;

/// The bit of a constant view's dword in a table's list ([`SLOT_TABLES`])
/// that says its constants lie in title memory the card reads in place.
pub const CONSTANTS_IN_HEAP: u32 = 1 << 31;

/// `b<SLOT_CONSTANTS + k>` in [`ROOT_CBV_SPACE`]: a root constant buffer view the host
/// binds at the constants of a table's constant view the shader reads only at offsets
/// fixed in its code, from one fixed place in its table ([`super::DirectConstant`];
/// [`constants_cached_on`]). The shader reads it with `cbufferLoadLegacy` (the card's
/// constant path) in place of the raw reads through the view's dword in the lists
/// ([`SLOT_TABLES`]). Clear of the title's root parameters (below 64) and of our own
/// root views (from [`super::SLOT_NAN_COUNTS`] up).
pub const SLOT_CONSTANTS: u8 = 128;
/// How many [`SLOT_CONSTANTS`] views a shader may take.
pub const CONSTANTS_VIEWS: u8 = 16;

/// Whether root CBV `slot` is a table constant view's ([`SLOT_CONSTANTS`]).
pub const fn is_constants_slot(slot: u8) -> bool {
    slot >= SLOT_CONSTANTS && slot < SLOT_CONSTANTS + CONSTANTS_VIEWS
}

/// The end (in bytes from the view's start) past which a shader reads no
/// [`SLOT_CONSTANTS`] view: the 64 KiB a constant buffer view shows less the 240 bytes
/// of its skew ([`USER_CONSTANTS_SKEW`]), so every row read is inside what the view
/// shows.
pub const CONSTANTS_DIRECT_END: u32 = (1 << 16) - 256;

/// `LARP_CONSTANTS_CACHED` (on; `=0` off): a table's constant view read only at
/// offsets fixed in the code, from one fixed place in its table, through a root
/// constant buffer view of its own ([`SLOT_CONSTANTS`]) and the card's constant path,
/// in place of raw reads through the lists (the list's dword, the view's descriptor
/// and then the bytes: two dependent reads in front of each). Host and translation
/// agree by [`super::HostShader::direct_constants`]; the switch is in `SWITCHES`
/// (cache key). Off: the translation of before.
pub fn constants_cached_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var_os("LARP_CONSTANTS_CACHED").is_some_and(|v| v == "0"))
}

/// The bit of a buffer view's dword in a table's list ([`SLOT_TABLES`])
/// that says its bytes lie in title memory the card reads in place, in the
/// form of [`CONSTANTS_IN_HEAP`]: the view's first byte is at the offset in
/// the dword's low 28 bits, in units of 16 bytes, of the raw view at heap
/// slot [`heap_view_slot`]. The view has no end there: a read past its
/// bytes reads what lies after them in the title's memory. At no entry of
/// [`super::HostShader::slot_views`].
pub const BYTES_IN_HEAP: u32 = CONSTANTS_IN_HEAP;

/// The most bytes the view at [`heap_view_slot`] may show: a list's dword
/// names an offset in 28 bits of 16 bytes ([`CONSTANTS_IN_HEAP`]), and the
/// translation keeps the byte offset of every raw load below 2^31 - 64.
pub const CONSTANTS_REACH: u64 = 0x7fff_0000;

/// The last byte offset a raw access takes ([`Shader::op`] clamps every one to it).
pub const RAW_LAST: u32 = 0x7fff_ffc0;

// Every shift the host writes (an offset in the heap view among them) is at or below
// [`RAW_LAST`]: what `LARP_SHIFT_FOLD`'s offset needs to be the old one ([`shift_fold`]).
const _: () = assert!(CONSTANTS_REACH <= RAW_LAST as u64);

/// The view-heap slot of the raw view of the title memory the card reads
/// in place (the title's graphics heap), which a table's constants are
/// read through by offset ([`CONSTANTS_IN_HEAP`]): the first slot past the
/// null slot that ends the title's slots ([`view_title_limit`]), the same
/// in every shader translated under one limit. The host makes the view
/// there once and never again.
pub fn heap_view_slot() -> u32 {
    view_title_limit() + 1
}

/// Entries of the loop report's buffer ([`loop_report_slot`]), a power of
/// two; an entry is four dwords.
pub const LOOP_REPORT_ENTRIES: u32 = 1 << 16;

/// The view-heap slot of the loop report's buffer ([`super::loop_report`]):
/// the slot after [`heap_view_slot`], the same in every shader translated
/// under one limit. The host shows the buffer there, writable; where it
/// does not, the slot is null and the stores do nothing.
pub fn loop_report_slot() -> u32 {
    heap_view_slot() + 1
}

/// What the loop at console offset `offset` of program `hash` stores when a
/// lane of it is stopped by the iteration limit: the entry it stores to,
/// and the entry's dwords (the hash's halves, the offset, and the three
/// exclusive-ored with a mark, by which [`loop_report_read`] tells an entry
/// two programs wrote at once from a whole one).
pub fn loop_report_entry(hash: u64, offset: u32) -> (u32, [u32; 4]) {
    let (hi, lo) = ((hash >> 32) as u32, hash as u32);
    let entry = (lo ^ offset.wrapping_mul(0x9e37_79b1)) & (LOOP_REPORT_ENTRIES - 1);
    (entry, [hi, lo, offset, hi ^ lo ^ offset ^ LOOP_REPORT_MARK])
}

const LOOP_REPORT_MARK: u32 = 0x4c4f_4f50;

/// The program and loop offset of a loop report entry, if it is whole
/// ([`loop_report_entry`]).
pub fn loop_report_read(d: [u32; 4]) -> Option<(u64, u32)> {
    (d[3] == d[0] ^ d[1] ^ d[2] ^ LOOP_REPORT_MARK).then(|| (u64::from(d[0]) << 32 | u64::from(d[1]), d[2]))
}

/// Title memory by address (`resource::MEMORY`): console code reads and
/// writes through raw 40-bit addresses it takes from root constants,
/// descriptors and other memory (the ray-tracing structure builder and the
/// programs that walk its structures). The host keeps copies of the title
/// memory shaders use; a shader with such an access finds the copy by the
/// address:
///
/// - the root SRV `t<SLOT_MEMORY>` in [`ROOT_CBV_SPACE`] is a directory of
///   [`MEMORY_PAGES`] entries of two dwords, one per 64 KiB of title
///   address space: the number of the host copy holding that page (0: none
///   yet) and the page's byte offset in that copy;
/// - copy `n` is the raw buffer view at view-heap slot `base + n`, `base`
///   the user-data dword of kind [`USER_MEMORY_BASE`]; slot `base` itself
///   reads zeros and drops writes;
/// - the root UAV `u<SLOT_FAULTS>` takes the page numbers of accesses that
///   found no copy ([`MEMORY_FAULTS`] dwords, dword 0 a sink), which the
///   host reads afterwards to make those copies for the frames to come.
pub const SLOT_MEMORY: u8 = 254;
/// See [`SLOT_MEMORY`].
pub const SLOT_FAULTS: u8 = 253;
/// Entries of the [`SLOT_MEMORY`] directory: title addresses below 128 GiB.
pub const MEMORY_PAGES: u32 = 1 << 21;
/// Dwords of the [`SLOT_FAULTS`] buffer.
pub const MEMORY_FAULTS: u32 = 4096;
/// `RootType::Other` code of a user-data dword the host computes: the view
/// heap slot of the memory copies' views ([`SLOT_MEMORY`]).
pub const USER_MEMORY_BASE: u32 = 0x100;
/// `RootType::Other` code of a user-data dword the host computes: the low
/// 32 bits of the title address of the buffer view at dword `dword` of the
/// descriptor table of root parameter `slot`; [`USER_VIEW_ADDRESS`] + 1:
/// its bits from 32 up. (Console code reads the address out of a buffer
/// descriptor and uses it as a pointer.)
pub const USER_VIEW_ADDRESS: u32 = 0x101;
/// `RootType::Other` code of a user-data dword the host computes: the
/// bytes (0 to 15) by which the raw view the host binds for the root view
/// of root parameter `slot` begins before the title's address. A raw view
/// begins on 16 bytes of its host buffer; the console's root views begin
/// anywhere (the structure builder's counters sit at addresses ending in
/// 4 and c). The shader adds the dword to every byte offset through that
/// view. Asked for every root UAV, and for the root SRVs of programs with
/// a spilled user-data table.
pub const USER_VIEW_BIAS: u32 = 0x103;
/// `RootType::Other` code of a user-data dword the host sets: the number of
/// the first thread group in x. The console dispatches any number of groups
/// in one dimension; the host at most 65,535, so a larger dispatch runs in
/// parts, each with the groups before it here. Asked for by compute programs
/// that are told the x number alone (the one-dimensional ones).
pub const USER_GROUP_BASE: u32 = 0x104;
/// `RootType::Other` code of a user-data dword the host sets: the pixels of
/// a 2 x 2 quad the draw enables (the title's quad sample mask), bit
/// `(x & 1) | (y & 1) << 1` for the pixel at window position (x, y). Asked
/// for by the quad mask variant of a pixel program
/// (`super::translate_quad_masked`) and by the pixel stage a pipeline
/// without one gets in its variant (`super::quad_mask_ps`).
/// (`sites::USER_RTAS` takes 0x105 to 0x108.)
pub const USER_QUAD_MASK: u32 = 0x109;
/// `RootType::Other` code of a user-data dword the host sets to 0. On NVIDIA,
/// every other user-data read of a graphics stage adds it to its row
/// (`lower.rs` `user_at`, `user_zero_wanted`), so the
/// row is one the driver cannot know when it compiles the program: NVIDIA
/// drivers (seen on generations 20 to 50, drivers 566 to 621) return stale
/// values for some reads of root constants at a row the code names, in pixel
/// programs of mesh-shader pipelines (objects drawn black or flashing). The
/// same rows read at an unknown row are always right. `LARP_NV_USER_ZERO=0`
/// reads them at the named rows again (`super::nv_user_zero`). Ported from
/// larpcity/larp#2811 (cafeoh).
pub const USER_ZERO: u32 = 0x10a;

/// A user-data dword the host sets for the shader's [`SLOT_CONSTANTS`] views: dword `d`
/// holds, in bits `4k..4k + 3`, the skew of view `8d + k`, the rows of 16 bytes its
/// constants begin past the start of the root view (the host binds the view at their
/// address taken down to 256 bytes, which a constant buffer view must lie on). The
/// shader adds it to each row it reads.
pub const USER_CONSTANTS_SKEW: u32 = 0x10b;

/// `ShaderFlags` bits (metadata) and their `SFI0` feature bits.
pub(crate) mod flags {
    pub const RAW_BUFFERS: u64 = 1 << 4;
    pub const DOUBLES: u64 = 1 << 2;
    /// ForceEarlyDepthStencil (no `SFI0` bit).
    pub const EARLY_DEPTH: u64 = 1 << 3;
    pub const STENCIL_REF: u64 = 1 << 11;
    pub const TYPED_UAV_LOADS: u64 = 1 << 13;
    pub const WAVE_OPS: u64 = 1 << 19;
    pub const BARYCENTRICS: u64 = 1 << 22;
    /// LowPrecisionPresent and UseNativeLowPrecision: native 16-bit types (a narrowing
    /// `fptrunc` to `half`, `super::f16native`); `SFI0` Native16BitOps.
    pub const NATIVE_16BIT: u64 = 1 << 5 | 1 << 23;
    pub const INT64: u64 = 1 << 20;
    pub const ATOMIC_TYPED64: u64 = 1 << 27;
    pub const ATOMIC_HEAP64: u64 = 1 << 32;
    /// Inline ray queries (`crate::emit::sites`).
    pub const RAYTRACING_TIER_1_1: u64 = 1 << 25;
    /// Rasterizer-ordered views (`Shader::ordered_views`).
    pub const ROVS: u64 = 1 << 18;
    pub const RESOURCE_HEAP: u64 = 1 << 30;
    pub const SAMPLER_HEAP: u64 = 1 << 31;
}

pub(crate) struct Types {
    pub void: Ty,
    pub i1: Ty,
    pub i32: Ty,
    pub f32: Ty,
    pub handle: Ty,
    pub props: Ty,
    pub bind: Ty,
    pub cbuf_ret: Ty,
    pub res_ret: Ty,
}

/// What a mesh shader declares beyond its thread-group size.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mesh {
    pub max_vertices: u32,
    pub max_primitives: u32,
    /// 1 lines, 2 triangles.
    pub topology: u8,
}

/// What a geometry shader declares: triangles in, triangle strips out on
/// stream 0, one instance.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Geometry {
    pub max_vertices: u32,
}

/// The null slot every host view heap keeps at its end (0: no limit). Shaders translated while
/// it is set read that slot for any view index at or past it. A read past a heap's end is
/// undefined: a host that caps its heap (NVIDIA at 1 000 000 views; a retail game's heap is
/// larger) hung its GPU (GPU-based validation: "descriptor heap index out of bounds"), and AMD
/// RDNA3 took a page fault and removed the device.
static VIEW_LIMIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// See [`VIEW_LIMIT`]: `null_slot` is the last slot of the host's view heap, kept null.
pub fn set_view_heap_limit(null_slot: u32) {
    VIEW_LIMIT.store(null_slot, std::sync::atomic::Ordering::Relaxed);
}

/// See [`VIEW_LIMIT`]: the null slot shaders translated now clamp view indices to (0: none).
pub fn view_heap_limit() -> u32 {
    VIEW_LIMIT.load(std::sync::atomic::Ordering::Relaxed)
}

/// The end of the title's slots in the host's view heap, itself a null
/// slot (0: none). The host's own regions lie past it,
/// so an index a program computes into the heap (root type `ResourceHeap`)
/// is clamped to it; indices read from a table's list are not.
static TITLE_LIMIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// See [`TITLE_LIMIT`].
pub fn set_view_title_limit(null_slot: u32) {
    TITLE_LIMIT.store(null_slot, std::sync::atomic::Ordering::Relaxed);
}

/// See [`TITLE_LIMIT`].
pub fn view_title_limit() -> u32 {
    TITLE_LIMIT.load(std::sync::atomic::Ordering::Relaxed)
}

/// `LARP_SHADER_FLAGS_EXACT=1` (off; part of the translation, in
/// [`crate::SWITCHES`]): after the clean-up, the rasterizer-ordered-views
/// flag is cleared when no ordered view is left in the code, and the wave
/// operations flag is set when the code has one, so the flags match what
/// the code uses (the validator's rule). From LarpCeption (f23fa82, from
/// NoxVI; GPL-3.0).
fn flags_exact() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SHADER_FLAGS_EXACT").is_ok_and(|v| v.trim() == "1"))
}

pub(crate) struct Shader {
    pub m: Module,
    pub t: Types,
    pub pixel: bool,
    pub inputs: Vec<SigElement>,
    pub outputs: Vec<SigElement>,
    /// A mesh shader's per-primitive outputs.
    pub prims: Vec<SigElement>,
    /// A mesh shader (`threads` is its thread-group size).
    pub mesh: Option<Mesh>,
    /// A geometry shader (the rectangle stage, `rect.rs`); `pixel` is false.
    pub geometry: Option<Geometry>,
    /// Dwords of user data the shader reads (0: no user-data buffer).
    pub user_data: u32,
    /// Immediate samplers, bound as `s0..` in [`SAMPLER_SPACE`].
    pub samplers: u32,
    /// Bit n: immediate sampler n is a comparison sampler.
    pub cmp_samplers: u64,
    /// Root CBVs read, by root parameter index, with their handles.
    pub root_cbvs: Vec<(u8, V)>,
    /// Root SRVs (raw buffers) read, likewise.
    pub root_srvs: Vec<(u8, V)>,
    /// Root UAVs (raw buffers) read or written, likewise.
    pub root_uavs: Vec<(u8, V)>,
    pub flags: u64,
    /// Every UAV heap handle is rasterizer ordered (`by_hash::ORDERED_VIEWS`).
    pub ordered_views: bool,
    /// A compute shader with this thread-group size.
    pub threads: Option<[u32; 3]>,
    /// The wave size a compute shader requires (`WaveSize`).
    pub wave_size: Option<u32>,
    /// Thread-group shared memory, in dwords.
    pub lds_dwords: u32,
    lds: Option<V>,
    main: V,
    pub entry: usize,
    /// The offsets [`Shader::shifted_offset`] made (the pick of `off + shift`, or `off`
    /// where the sum wraps), with their `off` and `shift`: a raw access at one of them
    /// takes [`shift_fold`]'s offset instead (`LARP_SHIFT_FOLD`).
    shifted: std::collections::HashMap<V, (V, V)>,
    /// Byte offsets the lowering made at or below a bound for every input, with the bound
    /// ([`Shader::within_raw`]): a raw access at one within its clamp takes it as it is
    /// (`LARP_TABLE_UNCLAMPED`).
    within: std::collections::HashMap<V, u32>,
}

impl Shader {
    /// Whether a compute shader's thread group is declared as one row (see
    /// [`Shader::host_threads`]).
    pub fn flat_group(&self) -> bool {
        match (self.threads, self.wave_size, self.mesh) {
            (Some(t), Some(wave), None) => {
                wave != 0 && t[0] % wave != 0 && t.iter().product::<u32>() % wave == 0
            }
            _ => false,
        }
    }

    /// The thread group the DXIL declares: the console's, except that a
    /// compute shader requiring a wave size its group's width is not a
    /// multiple of (8x4 threads in waves of 32) declares the same threads
    /// in one row, and takes each thread's place in the console's group
    /// from its flat index.
    ///
    /// Such a shader takes a host wave to hold a wave-aligned run of the
    /// group's flat thread indices (`Lower::thread_id`). D3D12 drivers form
    /// waves that way. Vulkan promises full subgroups only to a compute
    /// shader whose group width is a multiple of the subgroup size, and
    /// vkd3d-proton asks for them only then (`state.c`: `cs_workgroup_size[0]
    /// % subgroup_size_alignment`); otherwise the lanes of a wave are the
    /// driver's choice, two threads can take the same place in the group,
    /// and the title's ray-tracing programs, which keep a stack per thread
    /// in shared memory, never finish (seen
    /// under Proton on an NVIDIA GPU: the submission stood on
    /// the card until the title's watchdog ended the run).
    pub fn host_threads(&self) -> Option<[u32; 3]> {
        let t = self.threads?;
        Some(if self.flat_group() { [t.iter().product(), 1, 1] } else { t })
    }

    pub fn new(pixel: bool) -> Self {
        let mut m = Module::default();
        let void = m.void();
        let i1 = m.int(1);
        let i8 = m.int(8);
        let i32 = m.int(32);
        let f32 = m.float();
        let i8p = m.ptr(i8);
        let handle = m.named_struct("dx.types.Handle", vec![i8p]);
        let props = m.named_struct("dx.types.ResourceProperties", vec![i32, i32]);
        let bind = m.named_struct("dx.types.ResBind", vec![i32, i32, i32, i8]);
        let cbuf_ret = m.named_struct("dx.types.CBufRet.i32", vec![i32, i32, i32, i32]);
        let res_ret = m.named_struct("dx.types.ResRet.f32", vec![f32, f32, f32, f32, i32]);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        let main = m.function("main", main_ty, None, true);
        let entry = m.new_block();
        Shader {
            m,
            t: Types {
                void,
                i1,
                i32,
                f32,
                handle,
                props,
                bind,
                cbuf_ret,
                res_ret,
            },
            pixel,
            inputs: Vec::new(),
            outputs: Vec::new(),
            prims: Vec::new(),
            mesh: None,
            geometry: None,
            user_data: 0,
            samplers: 0,
            cmp_samplers: 0,
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            flags: 0,
            ordered_views: false,
            threads: None,
            wave_size: None,
            lds_dwords: 0,
            lds: None,
            main,
            entry,
            shifted: std::collections::HashMap::new(),
            within: std::collections::HashMap::new(),
        }
    }

    /// `byte`, which its maker built to be at most `bound` whatever its inputs are (a
    /// host table's byte: a shifted or clamped index times four): a raw access at it whose
    /// clamp is no lower than `bound` leaves the clamp out (`LARP_TABLE_UNCLAMPED`), which
    /// would give `byte` itself.
    pub fn within_raw(&mut self, byte: V, bound: u32) -> V {
        if super::lower::table_unclamped_on() {
            self.within.insert(byte, bound);
        }
        byte
    }

    /// The byte offset `off` through a raw view that begins `shift` bytes early, in `block`:
    /// `off + shift`, or `off` itself where the sum passes 2^32 (`Lower::shifted`). A raw
    /// access at it ([`Self::op`]) takes [`shift_fold`]'s offset instead where
    /// `LARP_SHIFT_FOLD` is on; anything else made of it reads this one. With
    /// `LARP_SHIFT_MAX`, the pick is `UMax(off + shift, off)`: the sum wraps to below `off`
    /// exactly where it passes 2^32, so the same offset for every input (the tests of `mod shift_max`).
    pub fn shifted_offset(&mut self, block: usize, off: V, shift: V) -> V {
        let biased = self.m.bin(block, Bin::Add, off, shift);
        let picked = if super::lower::shift_max_on() {
            let i32t = self.t.i32;
            self.op(block, "binary.i32", Attr::ReadNone, i32t, 39, &[biased, off])
        } else {
            let wrapped = self.m.cmp(block, pred::IULT, biased, shift);
            self.m.select(block, wrapped, off, biased)
        };
        if super::lower::shift_fold_on() {
            self.shifted.insert(picked, (off, shift));
        }
        picked
    }

    /// `LARP_SHIFT_FOLD`'s offset for a raw access at `off` through a view that begins
    /// `shift` bytes early, in `block`: `umin(off, RAW_LAST - s) + s` with
    /// `s = umin(shift, RAW_LAST)`. At or below [`RAW_LAST`] for every input, so the access
    /// needs no clamp of its own; for every `off` and every `shift` up to [`RAW_LAST`] the
    /// same offset as the clamp of [`Self::shifted_offset`]'s ([`shift_fold`]'s proof and
    /// tests). `s` and `RAW_LAST - s` are the view's, one for all its accesses (`opt::REUSE`).
    pub(crate) fn shift_fold(&mut self, block: usize, off: V, shift: V) -> V {
        let i32t = self.t.i32;
        let last = self.m.i32(RAW_LAST);
        let s = self.op(block, "binary.i32", Attr::ReadNone, i32t, 40, &[shift, last]);
        let room = self.m.bin(block, Bin::Sub, last, s);
        let low = self.op(block, "binary.i32", Attr::ReadNone, i32t, 40, &[off, room]);
        self.m.bin(block, Bin::Add, low, s)
    }

    /// A compute shader written for waves of 64 lanes, rewritten for host waves of 32 whose
    /// threads each carry console lanes `n` and `n + 32` ([`super::bitcode`]'s lane pairs): it
    /// then requires waves of 32 and declares half the console's threads, in one row (a
    /// width that is a multiple of the wave size, so the host fills its waves). A group of
    /// several console waves gets one dword of group memory, from which its host waves take
    /// their console wave's number behind a group barrier of `mode` in the entry block, and
    /// can have no other group memory. A group of one console wave may have it
    /// (`LARP_PAIR_HAZARDS`, after skuza-oss/vodka 0.7.1): that group is one host wave, which
    /// holds all of the wave's lanes.
    pub fn pair_lanes(&mut self, mode: u32) -> Result<(), &'static str> {
        let threads = self.threads.map(|t| t.iter().product::<u32>());
        let no_memory = self.lds_dwords == 0 && self.lds.is_none();
        let one_wave_memory = super::pair_hazards_on();
        let group = match (threads, self.wave_size, self.mesh) {
            (Some(g), Some(64), None) if g % 64 == 0 && (no_memory || (one_wave_memory && g == 64)) => g,
            _ => {
                return Err(if one_wave_memory {
                    "lane pairs: not a compute program of whole 64-lane waves, with group memory only in one wave"
                } else {
                    "lane pairs: not a compute program of whole 64-lane waves without group memory"
                });
            }
        };
        let counter = if group > 64 {
            self.lds_dwords = 1;
            Some((self.lds(), 0, mode))
        } else {
            None
        };
        self.m.pair_lanes(counter)?;
        self.threads = Some([group / 2, 1, 1]);
        self.wave_size = Some(32);
        self.flags |= flags::WAVE_OPS;
        Ok(())
    }

    /// The thread-group shared memory: `[lds_dwords x i32]` in address
    /// space 3.
    pub fn lds(&mut self) -> V {
        if let Some(g) = self.lds {
            return g;
        }
        #[cfg(test)]
        record(|| format!("lds: {} dwords", self.lds_dwords));
        let arr = self.m.array(self.lds_dwords, self.t.i32);
        let g = self.m.global("lds", arr, 3);
        self.lds = Some(g);
        g
    }

    /// Calls `dx.op.<name>` (class and overload) with `opcode` and `args`.
    pub fn op(
        &mut self,
        block: usize,
        name: &str,
        attr: Attr,
        ret: Ty,
        opcode: u32,
        args: &[V],
    ) -> V {
        #[cfg(test)]
        record(|| name.to_owned());
        // A buffer offset or element index stays below 2 GiB of bytes.
        // Offsets the title computes from data wrap to near 2^32 (a record
        // before the first, `(x - 1) * stride`); the console reads zeros
        // there and so does a host that bounds the access, but NVIDIA's
        // card under vkd3d-proton adds such an offset to the buffer's
        // address without bounding it: an MMU fault on memory that is no
        // buffer's, a submission that never ends, and the title's watchdog
        // (its breadcrumbs named a different program every run; the base
        // project's pull requests 526 and 542 measured the same on an RTX
        // 5090). Clamped, the access is still past every host buffer, which
        // is bounded as before.
        let mut bounded_stack = [V::Const(0); 16];
        let bounded_heap: Vec<V>;
        let args = match opcode {
            // rawBufferLoad, rawBufferStore: bytes. bufferLoad, bufferStore:
            // elements of at most 16 bytes. atomicCompareExchange, atomicBinOp:
            // the first coordinate.
            139 | 140 | 68 | 69 | 79 | 78 => {
                let at = if opcode == 78 { 2 } else { 1 };
                let most = if matches!(opcode, 68 | 69) { 0x07ff_ffff } else { RAW_LAST };
                let i32t = self.t.i32;
                if args.len() > at && self.m.type_of(args[at]) == i32t {
                    // (`LARP_SHIFT_FOLD`: an offset moved by its view's shift, clamped with it)
                    let folded = match self.shifted.get(&args[at]) {
                        Some(&(off, shift)) if most == RAW_LAST => Some((off, shift)),
                        _ => None,
                    };
                    // (`LARP_TABLE_UNCLAMPED`: a byte made at or below the clamp)
                    let within = self.within.get(&args[at]).is_some_and(|&bound| bound <= most);
                    let v = match folded {
                        Some((off, shift)) => self.shift_fold(block, off, shift),
                        None if within => args[at],
                        None => {
                            let last = self.m.i32(most);
                            self.op(block, "binary.i32", Attr::ReadNone, i32t, 40, &[args[at], last])
                        }
                    };
                    if args.len() <= bounded_stack.len() {
                        bounded_stack[..args.len()].copy_from_slice(args);
                        bounded_stack[at] = v;
                        &bounded_stack[..args.len()]
                    } else {
                        let mut all = args.to_vec();
                        all[at] = v;
                        bounded_heap = all;
                        &bounded_heap[..]
                    }
                } else {
                    args
                }
            }
            _ => args,
        };
        let f = if let Some(f) = self.m.existing_dx_op(name, ret, self.t.i32, args) {
            f
        } else {
            let mut params = Vec::with_capacity(1 + args.len());
            params.push(self.t.i32);
            params.extend(args.iter().map(|&a| self.m.type_of(a)));
            let fty = self.m.func_ty(ret, params);
            self.m.ptr(fty);
            self.m
                .function(&format!("dx.op.{name}"), fty, Some(attr), false)
        };
        let mut all = Vec::with_capacity(1 + args.len());
        all.push(self.m.i32(opcode));
        all.extend_from_slice(args);
        self.m.call(block, f, all)
    }

    /// The handle of the user-data constant buffer, made in the entry block.
    pub fn user_data_handle(&mut self) -> V {
        let bind = [
            self.m.i32(0),
            self.m.i32(0),
            self.m.i32(USER_DATA_SPACE),
            self.m.i8(2), // CBV
        ];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let block = self.entry;
        let (i, f) = (self.m.i32(0), self.m.bool(false));
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, i, f],
        );
        // The size is known in `finish`, which fixes this placeholder.
        self.annotate(block, h, 13, u32::MAX)
    }

    /// The handle of the root CBV of root parameter `slot`, made in the
    /// entry block.
    pub fn root_cbv_handle(&mut self, slot: u8) -> V {
        if let Some(&(_, h)) = self.root_cbvs.iter().find(|r| r.0 == slot) {
            return h;
        }
        let r = self.m.i32(u32::from(slot));
        let bind = [r, r, self.m.i32(ROOT_CBV_SPACE), self.m.i8(2)];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let f = self.m.bool(false);
        let block = self.entry;
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, r, f],
        );
        let h = self.annotate(block, h, 13, 65536);
        self.root_cbvs.push((slot, h));
        h
    }

    /// The handle of the root SRV (a raw buffer) of root parameter `slot`.
    pub fn root_srv_handle(&mut self, slot: u8) -> V {
        if let Some(&(_, h)) = self.root_srvs.iter().find(|r| r.0 == slot) {
            return h;
        }
        let r = self.m.i32(u32::from(slot));
        let bind = [r, r, self.m.i32(ROOT_CBV_SPACE), self.m.i8(0)];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let f = self.m.bool(false);
        let block = self.entry;
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, r, f],
        );
        let h = self.annotate(block, h, 11, 0);
        self.flags |= flags::RAW_BUFFERS;
        self.root_srvs.push((slot, h));
        h
    }

    /// The handle of the host ray-tracing structure `t<slot>` in [`ROOT_CBV_SPACE`]
    /// (`crate::emit::sites::SLOT_RTAS`), made in the entry block.
    pub fn rtas_handle(&mut self, slot: u8) -> V {
        if let Some(&(_, h)) = self.root_srvs.iter().find(|r| r.0 == slot) {
            return h;
        }
        let r = self.m.i32(u32::from(slot));
        let bind = [r, r, self.m.i32(ROOT_CBV_SPACE), self.m.i8(0)];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let f = self.m.bool(false);
        let block = self.entry;
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, r, f],
        );
        // (shape 16: a ray-tracing structure)
        let h = self.annotate(block, h, 16, 0);
        self.flags |= flags::RAW_BUFFERS | flags::RAYTRACING_TIER_1_1;
        self.root_srvs.push((slot, h));
        h
    }

    /// The handle of the root UAV (a raw buffer) of root parameter `slot`:
    /// `u<slot>` in [`ROOT_CBV_SPACE`].
    pub fn root_uav_handle(&mut self, slot: u8) -> V {
        if let Some(&(_, h)) = self.root_uavs.iter().find(|r| r.0 == slot) {
            return h;
        }
        let r = self.m.i32(u32::from(slot));
        let bind = [r, r, self.m.i32(ROOT_CBV_SPACE), self.m.i8(1)];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let f = self.m.bool(false);
        let block = self.entry;
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, r, f],
        );
        let h = self.annotate(block, h, 11 | 0x1000, 0);
        self.flags |= flags::RAW_BUFFERS;
        self.root_uavs.push((slot, h));
        h
    }

    /// The handle of immediate sampler `n` (a comparison sampler when its
    /// bit in `cmp_samplers` is set).
    pub fn sampler_handle(&mut self, block: usize, n: u32) -> V {
        let bind = [
            self.m.i32(n),
            self.m.i32(n),
            self.m.i32(SAMPLER_SPACE),
            self.m.i8(3), // sampler
        ];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let (i, f) = (self.m.i32(n), self.m.bool(false));
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, i, f],
        );
        let cmp = if self.cmp_samplers >> n & 1 != 0 {
            0x8000
        } else {
            0
        };
        self.annotate(block, h, 14 | cmp, 0)
    }

    pub fn annotate(&mut self, block: usize, h: V, props0: u32, props1: u32) -> V {
        #[cfg(test)]
        record(|| format!("handle {props0:#x} {props1:#x}"));
        let p = [self.m.i32(props0), self.m.i32(props1)];
        let p = self.m.aggregate(self.t.props, &p);
        self.op(
            block,
            "annotateHandle",
            Attr::ReadNone,
            self.t.handle,
            216,
            &[h, p],
        )
    }

    /// A descriptor heap handle, annotated with `props`; `nonuniform` when
    /// the index may differ between lanes (`NonUniformResourceIndex`).
    pub fn heap_handle(
        &mut self,
        block: usize,
        index: V,
        sampler: bool,
        nonuniform: bool,
        props: (u32, u32),
    ) -> V {
        // a view index past the host heap (`set_view_heap_limit`) reads its null slot instead
        let limit = VIEW_LIMIT.load(std::sync::atomic::Ordering::Relaxed);
        // (as `dx.op.binary` UMin: a compare and select emitted here made the bitcode invalid)
        let index = if !sampler && limit != 0 {
            let null = self.m.i32(limit);
            let i32t = self.t.i32;
            self.op(block, "binary.i32", Attr::ReadNone, i32t, 40, &[index, null])
        } else if sampler {
            // A sampler heap has at most 2,048 samplers on any host: an
            // index past that (a number read from memory the host has not
            // got yet) stays inside the largest heap there is.
            // shortcut: not the bound heap's own count, which a title
            // heap smaller than 2,048 would need.
            let last = self.m.i32(2047);
            let i32t = self.t.i32;
            self.op(block, "binary.i32", Attr::ReadNone, i32t, 40, &[index, last])
        } else {
            index
        };
        self.flags |= if sampler {
            flags::SAMPLER_HEAP
        } else {
            flags::RESOURCE_HEAP
        };
        #[cfg(test)]
        HEAP_HANDLES.with(|h| h.borrow_mut().push((sampler, nonuniform)));
        let (s, n) = (self.m.bool(sampler), self.m.bool(nonuniform));
        let h = self.op(
            block,
            "createHandleFromHeap",
            Attr::ReadNone,
            self.t.handle,
            218,
            &[index, s, n],
        );
        // a UAV (bit 12) of a program of ordered views: rasterizer ordered (bit 13)
        let props0 = if self.ordered_views && props.0 & 0x1000 != 0 {
            self.flags |= flags::ROVS;
            props.0 | 0x2000
        } else {
            props.0
        };
        self.annotate(block, h, props0, props.1)
    }

    /// Stores, in `block`, the loop report's entry of the loop at console
    /// offset `offset` of program `hash` ([`loop_report_entry`]) through the
    /// view at [`loop_report_slot`]. Every lane that gets here stores the
    /// same dwords.
    pub fn report_loop(&mut self, block: usize, hash: u64, offset: u32) {
        let (entry, d) = loop_report_entry(hash, offset);
        let slot = self.m.i32(loop_report_slot());
        let (s, n) = (self.m.bool(false), self.m.bool(false));
        let h = self.op(block, "createHandleFromHeap", Attr::ReadNone, self.t.handle, 218, &[slot, s, n]);
        // (a raw buffer, writable)
        let h = self.annotate(block, h, 11 | 0x1000, 0);
        self.flags |= flags::RESOURCE_HEAP | flags::RAW_BUFFERS;
        let at = self.m.i32(entry * 16);
        let undef = self.m.undef(self.t.i32);
        let [d0, d1, d2, d3] = d.map(|x| self.m.i32(x));
        let (all, align) = (self.m.i8(15), self.m.i32(4));
        let void = self.t.void;
        self.op(block, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &[h, at, undef, d0, d1, d2, d3, all, align]);
    }

    /// Kills the pixel in `block` when its bit of `mask` (a [`USER_QUAD_MASK`]
    /// dword) is clear: bit `(x & 1) | (y & 1) << 1` of its window position,
    /// read from input element `position` (`SV_Position`, the pixel's
    /// centre). A killed pixel goes on as a helper of its quad: it writes no
    /// target, no depth or stencil and stores nothing.
    pub fn kill_by_quad_mask(&mut self, block: usize, position: usize, mask: V) {
        use super::bitcode::{Bin, Cast, pred};
        self.inputs[position].usage |= 0b11;
        let one = self.m.i32(1);
        let parity = |s: &mut Self, col: u8| {
            let args = [s.m.i32(position as u32), s.m.i32(0), s.m.i8(col), s.m.undef(s.t.i32)];
            let f = s.op(block, "loadInput.f32", Attr::ReadNone, s.t.f32, 4, &args);
            let i = s.m.cast(block, Cast::FpToUi, f, s.t.i32);
            s.m.bin(block, Bin::And, i, one)
        };
        let x = parity(self, 0);
        let y = parity(self, 1);
        let y = self.m.bin(block, Bin::Shl, y, one);
        let bit = self.m.bin(block, Bin::Or, x, y);
        let shifted = self.m.bin(block, Bin::LShr, mask, bit);
        let keep = self.m.bin(block, Bin::And, shifted, one);
        let zero = self.m.i32(0);
        let kill = self.m.cmp(block, pred::EQ, keep, zero);
        self.op(block, "discard", Attr::NoUnwind, self.t.void, 82, &[kill]);
    }

    /// On waves of 32 (NVIDIA, Intel): a mesh shader of 64, 96 or 128 lanes
    /// whose lanes never meet (no LDS, barriers, quad or wave exchanges but
    /// `waveReadLaneFirst`, no memory writes) runs as one wave of 32 that
    /// takes the lanes 32 at a time ([`super::bitcode::Module::fold_mesh_wave32`]),
    /// each pass the lanes one wave of the group had. A group then holds one
    /// wave, not four: on an RTX 4080 at the marina, -0.8 ms a frame on main
    /// (-0.3 ms with other open performance changes applied).
    pub(crate) fn try_fold_mesh_wave32(&mut self) -> bool {
        if !super::lower::mesh_fold_on() || !super::host_uses_wave32() {
            return false;
        }
        let Some(mesh) = self.mesh else {
            return false;
        };
        if mesh.topology != 2 || self.lds_dwords != 0 || self.lds.is_some() {
            return false;
        }
        if self.wave_size.is_some_and(|w| w != 32) {
            return false;
        }
        let Some([threads, 1, 1]) = self.threads else {
            return false;
        };
        if threads <= 32 || threads % 32 != 0 || threads > 128 {
            return false;
        }
        let passes = threads / 32;
        if self.m.fold_mesh_wave32(passes, self.t.i32) {
            self.threads = Some([32, 1, 1]);
            #[cfg(test)]
            MESH_FOLDS.set(MESH_FOLDS.get() + 1);
            true
        } else {
            false
        }
    }

    /// The finished container.
    pub fn finish(mut self) -> Vec<u8> {
        let ud_size = (self.user_data * 4).next_multiple_of(16);
        self.fix_user_data_size(ud_size);
        // `LARP_FAST_FP` (`super::fast_fp`): `fast` where the writer may, the position, depth,
        // clip and cull outputs' cones kept strict (`bitcode::fastfp`).
        if super::fast_fp() {
            self.m.set_fast_fp(true);
            let strict = self
                .outputs
                .iter()
                .enumerate()
                .filter(|(_, o)| super::bitcode::strict_kind(u32::from(o.kind)))
                .map(|(id, _)| id as u32);
            self.m.set_strict_outputs(strict.collect());
        }
        // The clean-up, before anything is declared about the code: a
        // feature whose last use it removed must not be declared (the
        // validator compares the flags with what the code uses).
        let passes = super::shader_opt() & super::bitcode::opt::MODULE;
        if passes != 0 {
            // (vodka's `SCAN`, `LARP_VODKA_PASSES`, asks for a compute program that requires
            // waves of 32.)
            let wave32 = self.threads.is_some() && self.mesh.is_none() && self.wave_size == Some(32);
            // What the shader is, for the D2 passes (`LARP_SHADER_D2`; with it off not read).
            let ctx = if super::shader_d2() {
                super::bitcode::opt::OptContext {
                    is_compute: self.threads.is_some() && self.mesh.is_none() && self.geometry.is_none(),
                    is_mesh: self.mesh.is_some(),
                    threads: self.threads,
                    wave_size: self.wave_size,
                    host_wave: if super::host_uses_wave32() { 32 } else { 64 },
                    title_lds_dwords: self.lds_dwords,
                    total_lds_dwords: self.lds_dwords,
                }
            } else {
                super::bitcode::opt::OptContext::default()
            };
            self.m.optimise_full(passes, wave32, &ctx);
            let used = self.m.usage();
            for (flag, used) in [
                (flags::WAVE_OPS, used.wave_ops),
                (flags::INT64, used.int64),
                (flags::TYPED_UAV_LOADS, used.typed_uav_loads),
                (flags::RESOURCE_HEAP, used.heap_views),
                (flags::SAMPLER_HEAP, used.heap_samplers),
                (flags::ATOMIC_TYPED64 | flags::ATOMIC_HEAP64, used.atomic64),
            ] {
                if !used {
                    self.flags &= !flag;
                }
            }
            if flags_exact() {
                if !used.rovs {
                    self.flags &= !flags::ROVS;
                }
                if used.wave_ops {
                    self.flags |= flags::WAVE_OPS;
                }
            }
            // vodka's `SCAN` lookup is made of wave operations.
            if passes & super::bitcode::opt::SCAN != 0 && used.wave_ops {
                self.flags |= flags::WAVE_OPS;
            }
        }
        // Native 16-bit types where a 16-bit float is left in the code (after the clean-up).
        if self.m.uses_half() {
            self.flags |= flags::NATIVE_16BIT;
        }
        // After the clean-up passes and before the metadata and PSV0, which
        // name the group size the fold may change.
        self.try_fold_mesh_wave32();
        let mut resources = None;
        let mut bindings = Vec::new();
        let i32c = |s: &mut Self, v: u32| {
            let c = s.m.i32(v);
            s.m.md_value(c)
        };
        if self.user_data > 0
            || self.samplers > 0
            || !self.root_cbvs.is_empty()
            || !self.root_srvs.is_empty()
            || !self.root_uavs.is_empty()
        {
            let empty = self.m.md_str("");
            let mut cbvs = None;
            let mut cbv_list = Vec::new();
            if self.user_data > 0 {
                let arr = self.m.array(self.user_data.next_multiple_of(4), self.t.i32);
                let ty = self.m.named_struct("UserData", vec![arr]);
                let p = self.m.ptr(ty);
                let u = self.m.undef(p);
                let ops = vec![
                    Some(i32c(&mut self, 0)),
                    Some(self.m.md_value(u)),
                    Some(empty),
                    Some(i32c(&mut self, USER_DATA_SPACE)),
                    Some(i32c(&mut self, 0)),
                    Some(i32c(&mut self, 1)),
                    Some(i32c(&mut self, ud_size)),
                    None,
                ];
                cbv_list.push(Some(self.m.md_node(ops)));
                bindings.push(Binding {
                    kind: 2,
                    space: USER_DATA_SPACE,
                    register: 0,
                    dxil_kind: 13,
                });
            }
            let blob = self.m.array(16384, self.t.i32);
            let ty = self.m.named_struct("RootCbv", vec![blob]);
            let p = self.m.ptr(ty);
            let u = self.m.undef(p);
            for (slot, _) in self.root_cbvs.clone() {
                let ops = vec![
                    Some(i32c(&mut self, cbv_list.len() as u32)),
                    Some(self.m.md_value(u)),
                    Some(empty),
                    Some(i32c(&mut self, ROOT_CBV_SPACE)),
                    Some(i32c(&mut self, u32::from(slot))),
                    Some(i32c(&mut self, 1)),
                    Some(i32c(&mut self, 65536)),
                    None,
                ];
                cbv_list.push(Some(self.m.md_node(ops)));
                bindings.push(Binding {
                    kind: 2,
                    space: ROOT_CBV_SPACE,
                    register: u32::from(slot),
                    dxil_kind: 13,
                });
            }
            if !cbv_list.is_empty() {
                cbvs = Some(self.m.md_node(cbv_list));
            }
            let mut srvs = None;
            if !self.root_srvs.is_empty() {
                let ty = self
                    .m
                    .named_struct("struct.ByteAddressBuffer", vec![self.t.i32]);
                let p = self.m.ptr(ty);
                let u = self.m.undef(p);
                let mut list = Vec::new();
                for (n, (slot, _)) in self.root_srvs.clone().into_iter().enumerate() {
                    // A host ray-tracing structure (`crate::emit::sites`): shape 16, its element
                    // type (tag 0) i32 (4), as the HLSL compiler declares one.
                    let rtas = super::sites::is_rtas_slot(slot);
                    let (u, shape, extra) = if rtas {
                        let ty = self.m.named_struct("struct.RaytracingAccelerationStructure", vec![self.t.i32]);
                        let p = self.m.ptr(ty);
                        let extra = vec![Some(i32c(&mut self, 0)), Some(i32c(&mut self, 4))];
                        (self.m.undef(p), 16, Some(self.m.md_node(extra)))
                    } else {
                        (u, 11, None)
                    };
                    let ops = vec![
                        Some(i32c(&mut self, n as u32)),
                        Some(self.m.md_value(u)),
                        Some(empty),
                        Some(i32c(&mut self, ROOT_CBV_SPACE)),
                        Some(i32c(&mut self, u32::from(slot))),
                        Some(i32c(&mut self, 1)),
                        Some(i32c(&mut self, shape)),
                        Some(i32c(&mut self, 0)),
                        extra,
                    ];
                    list.push(Some(self.m.md_node(ops)));
                    bindings.push(Binding {
                        kind: 4,
                        space: ROOT_CBV_SPACE,
                        register: u32::from(slot),
                        dxil_kind: shape,
                    });
                }
                srvs = Some(self.m.md_node(list));
            }
            let mut uavs = None;
            if !self.root_uavs.is_empty() {
                let ty = self
                    .m
                    .named_struct("struct.RWByteAddressBuffer", vec![self.t.i32]);
                let p = self.m.ptr(ty);
                let u = self.m.undef(p);
                let no = self.m.bool(false);
                let no = self.m.md_value(no);
                let mut list = Vec::new();
                for (n, (slot, _)) in self.root_uavs.clone().into_iter().enumerate() {
                    // Id, variable, name, space, lower bound, range size,
                    // shape (11: raw buffer), globally coherent, counter,
                    // rasterizer ordered, no extra properties.
                    let ops = vec![
                        Some(i32c(&mut self, n as u32)),
                        Some(self.m.md_value(u)),
                        Some(empty),
                        Some(i32c(&mut self, ROOT_CBV_SPACE)),
                        Some(i32c(&mut self, u32::from(slot))),
                        Some(i32c(&mut self, 1)),
                        Some(i32c(&mut self, 11)),
                        Some(no),
                        Some(no),
                        Some(no),
                        None,
                    ];
                    list.push(Some(self.m.md_node(ops)));
                    bindings.push(Binding {
                        kind: 7,
                        space: ROOT_CBV_SPACE,
                        register: u32::from(slot),
                        dxil_kind: 11,
                    });
                }
                uavs = Some(self.m.md_node(list));
            }
            let mut samplers = None;
            if self.samplers > 0 {
                let ty = self.m.named_struct("struct.SamplerState", vec![self.t.i32]);
                let p = self.m.ptr(ty);
                let u = self.m.undef(p);
                let mut list = Vec::new();
                for n in 0..self.samplers {
                    let kind = (self.cmp_samplers >> n & 1) as u32;
                    let ops = vec![
                        Some(i32c(&mut self, n)),
                        Some(self.m.md_value(u)),
                        Some(empty),
                        Some(i32c(&mut self, SAMPLER_SPACE)),
                        Some(i32c(&mut self, n)),
                        Some(i32c(&mut self, 1)),
                        // Sampler kind: 1 comparison.
                        Some(i32c(&mut self, kind)),
                        None,
                    ];
                    list.push(Some(self.m.md_node(ops)));
                    bindings.push(Binding {
                        kind: 1,
                        space: SAMPLER_SPACE,
                        register: n,
                        dxil_kind: 14,
                    });
                }
                samplers = Some(self.m.md_node(list));
            }
            resources = Some(self.m.md_node(vec![srvs, uavs, cbvs, samplers]));
            // PSV0 lists them as the module does: CBVs, samplers, SRVs, UAVs.
            bindings.sort_by_key(|b| match b.kind {
                2 => 0,
                1 => 1,
                7 => 3,
                _ => 2,
            });
        }
        if let Some(r) = resources {
            self.m.named_md("dx.resources", vec![r]);
        }

        let graphics = self.threads.is_none() || self.mesh.is_some();
        if graphics {
            // shortcut: every output is declared to depend on every input; the
            // exact sets need a dependence pass. Drivers read this state.
            let scalars = |els: &[SigElement]| {
                els.iter()
                    .filter_map(|e| e.row.map(|r| r * 4 + u32::from(e.col + e.cols)))
                    .max()
                    .unwrap_or(0)
            };
            let (ni, no) = (scalars(&self.inputs), scalars(&self.outputs));
            let mut view = vec![ni, no];
            // Mesh shaders have no inputs: then the primitive outputs' count.
            if self.mesh.is_some() {
                view.push(scalars(&self.prims));
            }
            for _ in 0..ni {
                for k in 0..no.div_ceil(32) {
                    let bits = (no - 32 * k).min(32);
                    view.push(if bits == 32 {
                        u32::MAX
                    } else {
                        (1 << bits) - 1
                    });
                }
            }
            // A geometry shader lists four streams: the other three have
            // no outputs.
            if self.geometry.is_some() {
                view.extend([0, 0, 0]);
            }
            let arr = self.m.array(view.len() as u32, self.t.i32);
            let elems: Vec<V> = view.iter().map(|&v| self.m.i32(v)).collect();
            let arr = self.m.aggregate(arr, &elems);
            let arr = self.m.md_value(arr);
            let view_node = self.m.md_node(vec![Some(arr)]);
            self.m.named_md("dx.viewIdState", vec![view_node]);
        }

        let sigs = if graphics {
            let ins = self.signature_md(self.inputs.clone());
            let outs = self.signature_md(self.outputs.clone());
            let prims = self.signature_md(self.prims.clone());
            Some(self.m.md_node(vec![ins, outs, prims]))
        } else {
            None
        };
        // A pixel shader with an SV_StencilRef output (as DXC collects it).
        if self.pixel && self.outputs.iter().any(|o| o.kind == 20) {
            self.flags |= flags::STENCIL_REF;
        }
        // Entry properties: shader flags (tag 0), geometry state (1),
        // thread-group size (4), wave size (11).
        let mut props = Vec::new();
        if self.flags != 0 {
            props.push(i32c(&mut self, 0));
            let i64t = self.m.int(64);
            let f = self.m.int_const(i64t, self.flags as i64);
            props.push(self.m.md_value(f));
        }
        if let Some(g) = self.geometry {
            // Input primitive (3: triangles), maximum vertices, stream
            // mask, output topology (5: triangle strips), instances.
            props.push(i32c(&mut self, 1));
            let state = [3, g.max_vertices, 1, 5, 1].map(|n| Some(i32c(&mut self, n)));
            props.push(self.m.md_node(state.to_vec()));
        }
        if let Some(threads) = self.host_threads() {
            let t = threads.map(|n| Some(i32c(&mut self, n)));
            let t = self.m.md_node(t.to_vec());
            match self.mesh {
                // Mesh state (tag 9): threads, maximum vertices and
                // primitives, topology, payload bytes.
                Some(mesh) => {
                    props.push(i32c(&mut self, 9));
                    let state = [
                        mesh.max_vertices,
                        mesh.max_primitives,
                        mesh.topology.into(),
                        0,
                    ]
                    .map(|n| Some(i32c(&mut self, n)));
                    let mut node = vec![Some(t)];
                    node.extend(state);
                    props.push(self.m.md_node(node));
                }
                None => {
                    props.push(i32c(&mut self, 4));
                    props.push(t);
                }
            }
        }
        // (Left out in the retry after a host refusal where the host's waves are all of
        // that size: `super::translate_conservative`.)
        let pinned = self
            .wave_size
            .filter(|&n| !(super::lower::unpinned_on() && super::lower::pin_droppable(n)));
        if let Some(n) = pinned {
            props.push(i32c(&mut self, 11));
            let n = Some(i32c(&mut self, n));
            props.push(self.m.md_node(vec![n]));
        }
        let props =
            (!props.is_empty()).then(|| self.m.md_node(props.into_iter().map(Some).collect()));
        let main = self.m.md_value(self.main);
        let name = self.m.md_str("main");
        let entry = self
            .m
            .md_node(vec![Some(main), Some(name), sigs, resources, props]);

        let ident = self.m.md_str(dxil_ident());
        let ident = self.m.md_node(vec![Some(ident)]);
        self.m.named_md("llvm.ident", vec![ident]);
        let one = i32c(&mut self, 1);
        let six = i32c(&mut self, 6);
        let version = self.m.md_node(vec![Some(one), Some(six)]);
        self.m.named_md("dx.version", vec![version]);
        self.m.named_md("dx.valver", vec![version]);
        // Program kinds: 0 pixel, 1 vertex, 2 geometry, 5 compute, 13 mesh.
        let (name, kind) = match (self.threads, self.pixel) {
            _ if self.mesh.is_some() => ("ms", 13u32),
            _ if self.geometry.is_some() => ("gs", 2),
            (Some(_), _) => ("cs", 5u32),
            (None, true) => ("ps", 0),
            (None, false) => ("vs", 1),
        };
        let name = self.m.md_str(name);
        let sm = self.m.md_node(vec![Some(name), Some(six), Some(six)]);
        self.m.named_md("dx.shaderModel", vec![sm]);
        self.m.named_md("dx.entryPoints", vec![entry]);

        // (`LARP_JOIN_EDGES`: one exit block for a loop whose exits all lead
        // to one join, as DXC writes them; before the latches are made one)
        if super::join_edges() {
            self.m.skip_empty_edges();
        }
        // dxil-spirv's structurizer (vkd3d-proton v3.1-83 and later) takes
        // the module as the lowering made it, once every loop has one latch.
        self.m.single_latches();
        let bitcode = self.m.write();
        let mut dxil = Vec::with_capacity(24 + bitcode.len());
        dxil.extend((kind << 16 | 0x66).to_le_bytes());
        dxil.extend((((24 + bitcode.len()) / 4) as u32).to_le_bytes());
        dxil.extend(b"DXIL");
        dxil.extend(0x106u32.to_le_bytes());
        dxil.extend(16u32.to_le_bytes());
        dxil.extend((bitcode.len() as u32).to_le_bytes());
        dxil.extend(&bitcode);

        let mut features = 0u64;
        if self.flags & flags::DOUBLES != 0 {
            features |= 0x1;
        }
        if self.flags & flags::STENCIL_REF != 0 {
            features |= 0x200;
        }
        if self.flags & flags::TYPED_UAV_LOADS != 0 {
            features |= 0x800;
        }
        if self.flags & flags::ROVS != 0 {
            features |= 0x1000;
        }
        if self.flags & flags::WAVE_OPS != 0 {
            features |= 0x4000;
        }
        if self.flags & flags::INT64 != 0 {
            features |= 0x8000;
        }
        if self.flags & flags::BARYCENTRICS != 0 {
            features |= 0x2_0000;
        }
        if self.flags & flags::NATIVE_16BIT != 0 {
            features |= 0x4_0000;
        }
        if self.flags & flags::RESOURCE_HEAP != 0 {
            features |= 0x200_0000;
        }
        if self.flags & flags::SAMPLER_HEAP != 0 {
            features |= 0x400_0000;
        }
        if self.flags & flags::ATOMIC_TYPED64 != 0 {
            features |= 0x40_0000;
        }
        if self.flags & flags::ATOMIC_HEAP64 != 0 {
            features |= 0x1000_0000;
        }
        if self.flags & flags::RAYTRACING_TIER_1_1 != 0 {
            features |= 0x10_0000;
        }
        let sfi0 = features.to_le_bytes();
        let isg1 = container::signature(&self.inputs, true);
        let osg1 = container::signature(&self.outputs, false);
        let flag = if self.pixel {
            self.outputs.iter().any(|o| (17..=19).contains(&o.kind))
        } else {
            self.outputs.iter().any(|o| o.kind == 3)
        };
        let psv0 = container::psv(&Psv {
            stage: kind as u8,
            flag: flag && self.threads.is_none(),
            inputs: &self.inputs,
            outputs: &self.outputs,
            prims: &self.prims,
            mesh: self.mesh.map(|m| (m, self.lds_dwords * 4)),
            geometry: self.geometry.map(|g| g.max_vertices),
            bindings: &bindings,
            threads: self.host_threads().unwrap_or_default(),
            wave_size: pinned,
        });
        let hash = [0u8; 20];
        let psg1 = container::signature(&self.prims, false);
        let mut parts: Vec<(&[u8; 4], &[u8])> =
            vec![(b"SFI0", &sfi0), (b"ISG1", &isg1), (b"OSG1", &osg1)];
        if self.mesh.is_some() {
            parts.push((b"PSG1", &psg1));
        }
        parts.extend([(b"PSV0", &psv0[..]), (b"HASH", &hash), (b"DXIL", &dxil)]);
        container::build(&parts)
    }

    /// The user-data buffer's annotation carries its size, known only now.
    fn fix_user_data_size(&mut self, size: u32) {
        let old = [self.m.i32(13), self.m.i32(u32::MAX)];
        let old = self.m.aggregate(self.t.props, &old);
        let new = [self.m.i32(13), self.m.i32(size)];
        let new = self.m.aggregate(self.t.props, &new);
        self.m.replace_const(old, new);
    }

    fn signature_md(&mut self, elements: Vec<SigElement>) -> Option<Md> {
        if elements.is_empty() {
            return None;
        }
        let mut list = Vec::new();
        for (id, e) in elements.iter().enumerate() {
            let c32 = |s: &mut Self, v: u32| {
                let c = s.m.i32(v);
                Some(s.m.md_value(c))
            };
            let c8 = |s: &mut Self, v: u8| {
                let c = s.m.i8(v);
                Some(s.m.md_value(c))
            };
            let idx = c32(self, e.index);
            let indices = Some(self.m.md_node(vec![idx]));
            let usage = if e.usage != 0 {
                let (tag, mask) = (c32(self, 3), c32(self, u32::from(e.usage)));
                Some(self.m.md_node(vec![tag, mask]))
            } else {
                None
            };
            let ops = vec![
                c32(self, id as u32),
                Some(self.m.md_str(&e.name)),
                c8(self, e.comp),
                c8(self, e.kind),
                indices,
                c8(self, e.interp),
                c32(self, 1),
                c8(self, e.cols),
                c32(self, e.row.unwrap_or(u32::MAX)),
                c8(self, if e.row.is_some() { e.col } else { u8::MAX }),
                usage,
            ];
            list.push(Some(self.m.md_node(ops)));
        }
        Some(self.m.md_node(list))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::bitcode::{Bin, Term};

    fn slow_op(
        s: &mut Shader,
        block: usize,
        name: &str,
        attr: Attr,
        ret: Ty,
        opcode: u32,
        args: &[V],
    ) -> V {
        let mut params = vec![s.t.i32];
        params.extend(args.iter().map(|&a| s.m.type_of(a)));
        let fty = s.m.func_ty(ret, params);
        s.m.ptr(fty);
        let f = s.m.function(&format!("dx.op.{name}"), fty, Some(attr), false);
        let mut all = vec![s.m.i32(opcode)];
        all.extend(args);
        s.m.call(block, f, all)
    }

    fn build_shader(use_fast: bool) -> Vec<u8> {
        let mut s = Shader::new(false);
        s.threads = Some([64, 1, 1]);
        let b = s.entry;
        let h_srv = s.root_srv_handle(0);
        let h_uav = s.root_uav_handle(1);
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let undef = s.m.undef(s.t.i32);
        let four = s.m.i32(4);
        let mask = s.m.i8(15);
        let i32t = s.t.i32;
        let res_ret = s.t.res_ret;
        let voidt = s.t.void;
        let mut acc = zero;
        for step in 0..16u32 {
            let off = s.m.i32(step * 4);
            let loaded = if use_fast {
                s.op(b, "rawBufferLoad.i32", Attr::ReadOnly, res_ret, 139, &[h_srv, off, undef, mask, four])
            } else {
                let last = s.m.i32(0x7fff_ffc0);
                let clamped = slow_op(&mut s, b, "binary.i32", Attr::ReadNone, i32t, 40, &[off, last]);
                slow_op(&mut s, b, "rawBufferLoad.i32", Attr::ReadOnly, res_ret, 139, &[h_srv, clamped, undef, mask, four])
            };
            let v0 = s.m.extract(b, loaded, 0);
            let sum = if use_fast {
                s.op(b, "binary.i32", Attr::ReadNone, i32t, 40, &[v0, acc])
            } else {
                slow_op(&mut s, b, "binary.i32", Attr::ReadNone, i32t, 40, &[v0, acc])
            };
            acc = s.m.bin(b, Bin::Add, sum, one);
        }
        let store_off = s.m.i32(64);
        if use_fast {
            s.op(b, "rawBufferStore.i32", Attr::NoUnwind, voidt, 140, &[h_uav, store_off, undef, acc, acc, acc, acc, mask, four]);
        } else {
            let last = s.m.i32(0x7fff_ffc0);
            let clamped = slow_op(&mut s, b, "binary.i32", Attr::ReadNone, i32t, 40, &[store_off, last]);
            slow_op(&mut s, b, "rawBufferStore.i32", Attr::NoUnwind, voidt, 140, &[h_uav, clamped, undef, acc, acc, acc, acc, mask, four]);
        }
        s.m.terminate(b, Term::Ret);
        s.finish()
    }

    #[test]
    fn shader_op_fast_path_matches_slow_path_bit_exact() {
        assert_eq!(build_shader(true), build_shader(false));
    }
}

#[cfg(test)]
thread_local! {
    /// While set ([`recording`]): the `dx.op` calls a translation on this
    /// thread emits, by name, and its handles' properties, in order.
    static RECORDED: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn record(what: impl FnOnce() -> String) {
    RECORDED.with(|r| {
        if let Some(all) = r.borrow_mut().as_mut() {
            all.push(what());
        }
    });
}

/// Runs `f`, and gives what it emitted ([`RECORDED`]) with its result.
#[cfg(test)]
pub(crate) fn recording<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
    RECORDED.with(|r| *r.borrow_mut() = Some(Vec::new()));
    let out = f();
    let all = RECORDED.with(|r| r.borrow_mut().take()).unwrap_or_default();
    (out, all)
}

/// The program's `llvm.ident`: `larp`, or with `LARP_DXIL_SALT=<text>` set
/// (a developer switch, off unless set; for uwutaube's cold-start bench of
/// PR #261) `larp salt <text>`. The salt makes every translated program's
/// DXIL bytes, and so its hash, new without changing what it does: the host
/// driver's own shader cache (NVIDIA's DXCache) and larp's pipeline blobs
/// (named by the translated code) have nothing for it, and every pipeline
/// is compiled cold, as on a first start after a translator change. The
/// switch is in [`crate::SWITCHES`], so a salted translation is cached apart.
/// A new salt for each cold run; unset again for normal play.
fn dxil_ident() -> &'static str {
    static IDENT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    IDENT.get_or_init(|| salted_ident(std::env::var("LARP_DXIL_SALT").ok().as_deref()))
}

/// [`dxil_ident`] for a value of `LARP_DXIL_SALT` (unset, empty or `0`: none).
fn salted_ident(salt: Option<&str>) -> String {
    match salt.map(str::trim) {
        Some(s) if !s.is_empty() && s != "0" => format!("larp salt {s}"),
        _ => "larp".to_owned(),
    }
}

#[cfg(test)]
mod salt_tests {
    #[test]
    fn the_salt_names_itself_only_when_set() {
        assert_eq!(super::salted_ident(None), "larp");
        assert_eq!(super::salted_ident(Some("")), "larp");
        assert_eq!(super::salted_ident(Some(" 0 ")), "larp");
        assert_eq!(super::salted_ident(Some(" run7 ")), "larp salt run7");
    }
}

/// `LARP_SHIFT_FOLD` ([`Shader::shift_fold`]): the offset of a raw access through a view that
/// begins `s` bytes early. Before: `umin(off + s < s ? off : off + s, RAW_LAST)` (the sum, its
/// wrap test, the pick, the access's clamp). After: `umin(off, RAW_LAST - s') + s'`,
/// `s' = umin(s, RAW_LAST)`.
///
/// The same for every `off` when `s <= RAW_LAST` (`L`): then `s' = s` and `L - s` does not
/// wrap.
/// - `off < L - s`: `off + s < L < 2^32`, no wrap: before `off + s`, after `off + s`.
/// - `off >= L - s`, the sum not wrapping: `off + s >= L`, before `L`; after `(L - s) + s = L`.
/// - the sum wrapping: `off >= 2^32 - s > L - s` (as `L < 2^32`), before `umin(off, L)`,
///   which is `L` since `off >= 2^32 - s >= 2^32 - L > L` (`L < 2^31`); after `L`.
///
/// Every shift the host writes is at or below `L`: a raw view's 0 to 15 bytes
/// (`larp-gpu` `descriptor/host.rs`, `start % 16`), `SHIFT_STRUCTURE`, and an offset in the
/// heap view below [`CONSTANTS_REACH`] (`heap_view`'s `within`, the view's length clamped to
/// the reach). Above `L` (no shift the host writes) the offset is still at most
/// `(L - L) + L = L`: no access goes past the clamp.
#[cfg(test)]
mod shift_fold {
    use super::{CONSTANTS_REACH, RAW_LAST};

    const L: u32 = RAW_LAST;

    fn before(off: u32, s: u32) -> u32 {
        let sum = off.wrapping_add(s);
        let picked = if sum < s { off } else { sum };
        picked.min(L)
    }

    fn after(off: u32, s: u32) -> u32 {
        let s = s.min(L);
        off.min(L - s) + s
    }

    /// The shifts the host writes, and the edges of the range.
    fn shifts() -> Vec<u32> {
        let mut v: Vec<u32> = (0..=16).chain([0x80, 0x100, 0xFFF0, 0x1_0000]).collect();
        v.extend((0..64u32).map(|k| ((CONSTANTS_REACH as u32) / 64 * k) & !15));
        v.extend([CONSTANTS_REACH as u32 - 16, CONSTANTS_REACH as u32, L - 64, L - 1, L]);
        v
    }

    /// `off` at every edge of either form for `s`, and a stride over the rest.
    fn offsets(s: u32) -> Vec<u32> {
        let mut v = Vec::new();
        for edge in [0u32, L.wrapping_sub(s), L, 0u32.wrapping_sub(s), u32::MAX, 0x8000_0000] {
            for d in 0..8u32 {
                v.push(edge.wrapping_add(d));
                v.push(edge.wrapping_sub(d));
            }
        }
        v.extend((0..1u64 << 20).map(|k| (k * 4093 + u64::from(s)) as u32));
        v
    }

    #[test]
    fn the_fold_is_the_clamp_of_the_shifted_offset() {
        for s in shifts() {
            for off in offsets(s) {
                assert_eq!(after(off, s), before(off, s), "off {off:#x} shift {s:#x}");
            }
        }
    }

    /// A shift past `RAW_LAST` (none the host writes) still leaves every offset at or below it.
    #[test]
    fn no_offset_passes_the_clamp_whatever_the_shift() {
        for s in [L + 1, 0x8000_0000, 0x8000_0040, 0xFFFF_FFF0, u32::MAX] {
            for off in offsets(s) {
                assert!(after(off, s) <= L, "off {off:#x} shift {s:#x}");
            }
        }
    }

    /// Every `off` for the shifts the host writes most: `cargo test --release -p larp-shader
    /// -- --ignored every_offset_folds`.
    #[test]
    #[ignore = "2^32 offsets a shift; run with --release"]
    fn every_offset_folds() {
        let all = [0, 4, 8, 12, 15, 0x80, CONSTANTS_REACH as u32, L];
        std::thread::scope(|t| {
            for s in all {
                t.spawn(move || {
                    for off in 0..=u32::MAX {
                        assert_eq!(after(off, s), before(off, s), "off {off:#x} shift {s:#x}");
                    }
                });
            }
        });
    }

    /// With `LARP_SHIFT_FOLD` on (the default), an access at a shifted offset takes the
    /// fold: no wrap test, no pick, and the access's own clamp left out.
    #[test]
    fn a_shifted_access_takes_the_fold() {
        if !crate::emit::lower::shift_fold_on() {
            return;
        }
        let mut s = super::Shader::new(false);
        s.threads = Some([64, 1, 1]);
        let b = s.entry;
        let h = s.root_srv_handle(0);
        let i32t = s.t.i32;
        let (off, shift) = (s.m.undef(i32t), s.m.undef(i32t));
        let picked = s.shifted_offset(b, off, shift);
        let before = s.m.inst_count();
        let (iu, mask, four) = (s.m.undef(i32t), s.m.i8(1), s.m.i32(4));
        let ((), names) = super::recording(|| {
            s.op(b, "rawBufferLoad.f32", super::Attr::ReadOnly, s.t.res_ret, 139, &[h, picked, iu, mask, four]);
        });
        // umin(shift, L), L - s, umin(off, L - s), + s, the load: no clamp of the sum.
        assert_eq!(s.m.inst_count() - before, 5, "{names:?}");
        assert_eq!(names.iter().filter(|n| *n == "binary.i32").count(), 2, "{names:?}");
    }

    /// The fold and the old offset on the card, every `off` (256 batches of 2^24 threads) for
    /// shifts the host writes and the edges: integer operations only, which D3D fixes; this
    /// checks the emitted code, as `the_fold_is_the_clamp_of_the_shifted_offset` the model.
    #[cfg(windows)]
    #[test]
    fn every_offset_folds_on_the_card() {
        use crate::emit::bitcode::{Term, pred};
        use crate::emit::host::{GPU_TEST_LOCK, Host};
        let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if std::env::var("LARP_WARP").is_ok_and(|v| v == "1") {
            eprintln!("every_offset_folds_on_the_card: WARP asked; skipped");
            return;
        }
        let host = match Host::new() {
            Ok(h) => h,
            Err(e) => {
                eprintln!("every_offset_folds_on_the_card: no hardware SM 6.6 device ({e}); skipped");
                return;
            }
        };
        // (The last run, the sum without its clamp, must differ: the sweep sees a difference.)
        let runs = [0u32, 4, 12, 0x80, CONSTANTS_REACH as u32, L].map(|s| (s, false)).into_iter().chain([(0x80, true)]);
        for (shift, control) in runs {
            let mut s = super::Shader::new(false);
            s.threads = Some([256, 1, 1]);
            s.user_data = 4;
            let b = s.entry;
            let (i32t, zero) = (s.t.i32, s.m.i32(0));
            let h_ud = s.user_data_handle();
            let h_out = s.root_uav_handle(0);
            let row = s.op(b, "cbufferLoadLegacy.i32", super::Attr::ReadOnly, s.t.cbuf_ret, 59, &[h_ud, zero]);
            let batch = s.m.extract(b, row, 0);
            let (c0, c1) = (s.m.i32(0), s.m.i32(1));
            let tx = s.op(b, "threadId.i32", super::Attr::ReadNone, i32t, 93, &[c0]);
            let ty = s.op(b, "threadId.i32", super::Attr::ReadNone, i32t, 93, &[c1]);
            let (k16, k24) = (s.m.i32(16), s.m.i32(24));
            let hi = s.m.bin(b, super::Bin::Shl, ty, k16);
            let top = s.m.bin(b, super::Bin::Shl, batch, k24);
            let off = s.m.bin(b, super::Bin::Or, tx, hi);
            let off = s.m.bin(b, super::Bin::Or, off, top);
            // (the shift from the user data, so the card's compiler sees no constant)
            let k = s.m.extract(b, row, 1);
            let sh = s.m.i32(shift);
            let sh = s.m.bin(b, super::Bin::Or, k, sh);
            let sum = s.m.bin(b, super::Bin::Add, off, sh);
            let wrapped = s.m.cmp(b, pred::IULT, sum, sh);
            let picked = s.m.select(b, wrapped, off, sum);
            let last = s.m.i32(L);
            let old = s.op(b, "binary.i32", super::Attr::ReadNone, i32t, 40, &[picked, last]);
            let new = if control { s.m.bin(b, super::Bin::Add, off, sh) } else { s.shift_fold(b, off, sh) };
            let bad = s.m.cmp(b, pred::NE, old, new);
            let (count, done) = (s.m.new_block(), s.m.new_block());
            s.m.terminate(b, Term::CondBr(bad, count, done));
            let undef = s.m.undef(i32t);
            let one = s.m.i32(1);
            let slot = s.op(count, "atomicBinOp.i32", super::Attr::NoUnwind, i32t, 78, &[h_out, c0, zero, undef, undef, one]);
            let first = s.m.cmp(count, pred::EQ, slot, zero);
            let keep = s.m.new_block();
            s.m.terminate(count, Term::CondBr(first, keep, done));
            let (k16b, mask, four) = (s.m.i32(16), s.m.i8(0xF), s.m.i32(4));
            s.op(keep, "rawBufferStore.i32", super::Attr::NoUnwind, s.t.void, 140, &[h_out, k16b, undef, off, old, new, zero, mask, four]);
            s.m.terminate(keep, Term::Br(done));
            s.m.terminate(done, Term::Ret);
            let program = crate::emit::f16native::card::program(s.finish());
            let start = std::time::Instant::now();
            let words = crate::emit::f16native::card::run(&host, &program, 256, [256, 256], 64);
            if control {
                eprintln!("control (shift {shift:#x}, no clamp): {} offsets differ", words[0]);
                assert!(words[0] > 0, "the sweep saw no difference where there is one");
                continue;
            }
            eprintln!(
                "shift {shift:#x}: {} offsets differ ({} ms){}",
                words[0],
                start.elapsed().as_millis(),
                if words[0] > 0 { format!("; first off {:#x} old {:#x} new {:#x}", words[4], words[5], words[6]) } else { String::new() }
            );
            assert_eq!(words[0], 0, "shift {shift:#x}");
        }
    }
}

/// `LARP_SHIFT_MAX` ([`Shader::shifted_offset`]; dariusnv 5256fe2): the offset through a view
/// that begins `s` bytes early. Before: `off + s < s ? off : off + s`. After:
/// `UMax(off + s, off)`. The same for every `off` and every `s` below 2^32: without a wrap
/// `off + s` is at least `off` (and at least `s`); with one, `off + s - 2^32` is below `off`
/// (and below `s`), so both forms take `off` exactly where the sum wraps.
#[cfg(test)]
mod shift_max {
    fn before(off: u32, s: u32) -> u32 {
        let sum = off.wrapping_add(s);
        if sum < s { off } else { sum }
    }

    fn after(off: u32, s: u32) -> u32 {
        off.wrapping_add(s).max(off)
    }

    #[test]
    fn the_max_is_the_pick_of_the_shifted_offset() {
        let edges = [0u32, 1, 4, 15, 16, 0x80, 0x7fff_0000, 0x7fff_ffc0, 0x8000_0000, u32::MAX - 16, u32::MAX];
        let mut values: Vec<u32> = edges.iter().flat_map(|&e| (0..8u32).flat_map(move |d| [e.wrapping_add(d), e.wrapping_sub(d)])).collect();
        values.extend((0..1u64 << 10).map(|k| (k * 4_194_301) as u32));
        for &s in &values {
            for &off in &values {
                assert_eq!(after(off, s), before(off, s), "off {off:#x} shift {s:#x}");
                // and every offset around the wrap for that shift
                let wrap = 0u32.wrapping_sub(s);
                for d in 0..4u32 {
                    for o in [wrap.wrapping_add(d), wrap.wrapping_sub(d)] {
                        assert_eq!(after(o, s), before(o, s), "off {o:#x} shift {s:#x}");
                    }
                }
            }
        }
    }

    /// Every `off` for the shifts the host writes most: `cargo test --release -p larp-shader
    /// -- --ignored every_offset_maxes`.
    #[test]
    #[ignore = "2^32 offsets a shift; run with --release"]
    fn every_offset_maxes() {
        let all = [0, 4, 8, 12, 15, 0x80, super::CONSTANTS_REACH as u32, super::RAW_LAST, u32::MAX];
        std::thread::scope(|t| {
            for s in all {
                t.spawn(move || {
                    for off in 0..=u32::MAX {
                        assert_eq!(after(off, s), before(off, s), "off {off:#x} shift {s:#x}");
                    }
                });
            }
        });
    }

    /// The shifted offset as the program has it, stored as a value (so no access folds it
    /// away), in a finished program that `dxil.dll` takes where it is; and what was emitted
    /// for the pick.
    fn shifted_and_stored(on: bool) -> (usize, Vec<String>, Vec<u8>) {
        crate::emit::with_shift_max(on, || {
            let mut s = super::Shader::new(false);
            s.threads = Some([64, 1, 1]);
            s.user_data = 4;
            let b = s.entry;
            let (i32t, zero) = (s.t.i32, s.m.i32(0));
            let h_ud = s.user_data_handle();
            let h_out = s.root_uav_handle(0);
            let row = s.op(b, "cbufferLoadLegacy.i32", super::Attr::ReadOnly, s.t.cbuf_ret, 59, &[h_ud, zero]);
            let (off, shift) = (s.m.extract(b, row, 0), s.m.extract(b, row, 1));
            let before = s.m.inst_count();
            let (picked, names) = super::recording(|| s.shifted_offset(b, off, shift));
            let made = s.m.inst_count() - before;
            let (undef, mask, four) = (s.m.undef(i32t), s.m.i8(1), s.m.i32(4));
            s.op(b, "rawBufferStore.i32", super::Attr::NoUnwind, s.t.void, 140, &[h_out, zero, undef, picked, undef, undef, undef, mask, four]);
            s.m.terminate(b, crate::emit::bitcode::Term::Ret);
            (made, names, s.finish())
        })
    }

    /// With `LARP_SHIFT_MAX` the pick is one `UMax` (`binary.i32`) beside the sum; without it,
    /// a compare and a select, and no `binary.i32`. Both validate.
    #[test]
    fn the_switch_makes_the_pick_one_umax() {
        let (made_on, names_on, mut dxil_on) = shifted_and_stored(true);
        assert_eq!(made_on, 2, "the sum and the UMax: {names_on:?}");
        assert_eq!(names_on, ["binary.i32"]);
        let (made_off, names_off, mut dxil_off) = shifted_and_stored(false);
        assert_eq!(made_off, 3, "the sum, the compare and the select: {names_off:?}");
        assert!(names_off.is_empty(), "{names_off:?}");
        assert_ne!(dxil_on, dxil_off);
        let dll = super::super::validator::Validator::default_path();
        match super::super::validator::Validator::load(dll.as_deref()) {
            Ok(mut v) => {
                v.validate(&mut dxil_on).expect("dxil.dll takes the UMax form");
                v.validate(&mut dxil_off).expect("dxil.dll takes the select form");
            }
            Err(e) => eprintln!("no dxil.dll ({e}): not validated"),
        }
    }

    #[test]
    fn the_switch_given_holds_on_this_thread_only_while_it_runs() {
        let outside = crate::emit::lower::shift_max_on();
        assert!(crate::emit::with_shift_max(true, crate::emit::lower::shift_max_on));
        assert!(!crate::emit::with_shift_max(true, || crate::emit::with_shift_max(false, crate::emit::lower::shift_max_on)));
        assert_eq!(
            crate::emit::with_shift_max(true, || std::thread::spawn(crate::emit::lower::shift_max_on).join().ok()),
            Some(outside)
        );
        assert_eq!(crate::emit::lower::shift_max_on(), outside);
    }
}

/// `LARP_TABLE_UNCLAMPED` ([`Shader::within_raw`]): the host tables' bytes are within the clamp
/// for every input, so the clamp gives them unchanged and is left out.
#[cfg(test)]
mod table_unclamped {
    use super::{RAW_LAST, SLOT_STRIDES_COUNT};

    /// The bytes as the lowering makes them, at their largest, are within their bounds and the
    /// bounds within the clamp; the clamp of any of them is the byte itself.
    #[test]
    fn the_table_bytes_lie_within_the_clamp() {
        let list = |addr: u32| (addr >> 5) << 2;
        let by_slot = |index: u32| index.min(SLOT_STRIDES_COUNT - 1) << 2;
        const LIST: u32 = u32::MAX >> 5 << 2;
        const SLOT: u32 = (SLOT_STRIDES_COUNT - 1) << 2;
        const { assert!(LIST <= RAW_LAST && SLOT <= RAW_LAST) };
        let (list_bound, slot_bound) = (LIST, SLOT);
        let edges = (0..1u64 << 16).map(|k| (k * 65_537) as u32).chain([u32::MAX, u32::MAX - 31, 0x8000_0000, 0x7FFF_FFFF]);
        for x in edges {
            assert!(list(x) <= list_bound && by_slot(x) <= slot_bound, "{x:#x}");
            assert_eq!(list(x).min(RAW_LAST), list(x));
            assert_eq!(by_slot(x).min(RAW_LAST), by_slot(x));
        }
    }

    /// A read at such a byte takes no clamp; one at any other byte keeps it.
    #[test]
    fn a_table_read_takes_no_clamp() {
        if !crate::emit::lower::table_unclamped_on() {
            return;
        }
        let mut s = super::Shader::new(false);
        s.threads = Some([64, 1, 1]);
        let b = s.entry;
        let h = s.root_srv_handle(0);
        let i32t = s.t.i32;
        let (x, two, five) = (s.m.undef(i32t), s.m.i32(2), s.m.i32(5));
        let index = s.m.bin(b, super::Bin::LShr, x, five);
        let byte = s.m.bin(b, super::Bin::Shl, index, two);
        let byte = s.within_raw(byte, u32::MAX >> 5 << 2);
        let (iu, mask, four) = (s.m.undef(i32t), s.m.i8(1), s.m.i32(4));
        let ((), names) = super::recording(|| {
            s.op(b, "rawBufferLoad.f32", super::Attr::ReadOnly, s.t.res_ret, 139, &[h, byte, iu, mask, four]);
            s.op(b, "rawBufferLoad.f32", super::Attr::ReadOnly, s.t.res_ret, 139, &[h, index, iu, mask, four]);
        });
        assert_eq!(names, ["rawBufferLoad.f32", "rawBufferLoad.f32", "binary.i32"]);
    }
}

#[cfg(test)]
thread_local! {
    /// How many mesh shaders [`Shader::try_fold_mesh_wave32`] folded on this thread, for tests.
    pub(crate) static MESH_FOLDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod mesh_fold_tests {
    use super::*;
    use super::super::bitcode::Term;

    #[test]
    fn a_mesh_whose_lanes_never_meet_folds_to_one_wave_of_32() {
        use super::super::lower::TEST_HOST_WAVE32;
        struct ResetWave(Option<bool>);
        impl Drop for ResetWave {
            fn drop(&mut self) {
                TEST_HOST_WAVE32.set(self.0);
            }
        }
        let _guard = ResetWave(TEST_HOST_WAVE32.replace(Some(true)));

        let make_mesh = |out_rows: u32, with_lds: bool, with_barrier: bool, with_quad: bool, with_uav_store: bool| {
            let mut s = Shader::new(false);
            s.threads = Some([128, 1, 1]);
            s.mesh = Some(Mesh {
                max_vertices: 128,
                max_primitives: 128,
                topology: 2,
            });
            for row in 0..out_rows {
                s.outputs.push(SigElement {
                    name: if row == 0 { "SV_Position".into() } else { "TEXCOORD".into() },
                    index: if row == 0 { 0 } else { row - 1 },
                    kind: if row == 0 { 3 } else { 0 },
                    comp: 9,
                    interp: 0,
                    row: Some(row),
                    col: 0,
                    cols: 4,
                    usage: 0xF,
                    half: false,
                });
            }
            if with_lds {
                s.lds_dwords = 16;
                let _ = s.lds();
            }
            let b = s.entry;
            let void = s.t.void;
            let i32t = s.t.i32;
            let c128 = s.m.i32(128);
            s.op(b, "setMeshOutputCounts", Attr::NoUnwind, void, 168, &[c128, c128]);
            let tid = s.op(b, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
            if with_barrier {
                let m9 = s.m.i32(9);
                s.op(b, "barrier", Attr::NoDuplicate, void, 80, &[m9]);
            }
            if with_quad {
                let lane0 = s.m.i32(0);
                let _ = s.op(b, "quadReadLaneAt.i32", Attr::NoUnwind, i32t, 122, &[tid, lane0]);
            }
            if with_uav_store {
                let uav = s.root_uav_handle(0);
                let zero = s.m.i32(0);
                let undef = s.m.undef(i32t);
                let mask = s.m.i8(1);
                let align = s.m.i32(4);
                s.op(b, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &[uav, zero, undef, tid, undef, undef, undef, mask, align]);
            }
            let z = s.m.i32(0);
            let zero_f = s.m.f32(0);
            for col in 0..4u8 {
                let col = s.m.i8(col);
                let args = [z, z, col, zero_f, tid];
                s.op(b, "storeVertexOutput.f32", Attr::NoUnwind, void, 171, &args);
            }
            s.op(b, "emitIndices", Attr::NoUnwind, void, 169, &[tid, z, z, z]);
            s.m.terminate(b, Term::Ret);
            s
        };
        // Every row the 32 lanes write over their passes: each of the 128 exactly once,
        // as the vertex of its SV_Position and as its primitive.
        let rows_written = |s: &Shader| {
            let mut vertices = Vec::new();
            let mut primitives = Vec::new();
            for lane in 0..32 {
                for (code, row) in s.m.mesh_rows_of_lane(lane) {
                    if code == 171 {
                        vertices.push(row);
                    } else {
                        primitives.push(row);
                    }
                }
            }
            vertices.sort_unstable();
            vertices.dedup();
            primitives.sort_unstable();
            (vertices, primitives)
        };
        let validate = |dxil: Vec<u8>, what: &str| {
            use super::super::validator::Validator;
            if let Ok(mut v) = Validator::load(Validator::default_path().as_deref()) {
                let mut copy = dxil;
                v.validate(&mut copy)
                    .unwrap_or_else(|e| panic!("{what}: DXIL validation failed: {e:?}"));
            }
        };

        // 1. Waves of 64 (AMD): left as it is.
        TEST_HOST_WAVE32.set(Some(false));
        let mut s_wave64 = make_mesh(1, false, false, false, false);
        assert!(!s_wave64.try_fold_mesh_wave32());
        assert_eq!(s_wave64.threads, Some([128, 1, 1]));
        TEST_HOST_WAVE32.set(Some(true));

        // 2. Waves of 32: folds, whatever its outputs' size.
        for rows in [1, 9, 16] {
            let mut s = make_mesh(rows, false, false, false, false);
            assert!(s.try_fold_mesh_wave32(), "{rows} rows");
            assert_eq!(s.threads, Some([32, 1, 1]));
            let (counts_b0, counts_all, flat_calls, reached) = s.m.mesh_fold_summary();
            assert_eq!((counts_b0, counts_all), (1, 1), "setMeshOutputCounts once, in block 0");
            assert_eq!(flat_calls, 1, "flattenedThreadIdInGroup once, in block 0");
            assert!(reached >= 4, "entry, loop header, body, latch, exit");
            let (vertices, primitives) = rows_written(&s);
            let all: Vec<i64> = (0..128).collect();
            assert_eq!(vertices, all, "{rows} rows: each pass writes its own 32 vertices");
            assert_eq!(primitives, all, "{rows} rows: each primitive exactly once");
            let dxil = s.finish();
            assert!(!dxil.is_empty());
            validate(dxil, "folded");
        }

        // The control: unfolded, one lane writes only its own row.
        let unfolded = make_mesh(1, false, false, false, false);
        let five = vec![(171, 5), (171, 5), (171, 5), (171, 5), (169, 5)];
        assert_eq!(unfolded.m.mesh_rows_of_lane(5), five);
        validate(unfolded.finish(), "unfolded");

        // An early return beside waveReadLaneFirst: refused (the returning lane could start
        // its next pass before the others reconverge). Without waveReadLaneFirst it folds.
        let early_return = |read_first: bool| {
            let mut s = make_mesh(1, false, false, false, false);
            let i32t = s.t.i32;
            let entry = s.entry;
            let tid = s.op(entry, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
            if read_first {
                let _ = s.op(entry, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[tid]);
            }
            // entry: if tid < 64 { early: ret } else { rest: ret }
            assert!(matches!(s.m.term(entry), Some(Term::Ret)), "the fixture ends in Ret");
            let rest = s.m.new_block();
            let early = s.m.new_block();
            let k64 = s.m.i32(64);
            let low = s.m.cmp(entry, super::super::bitcode::pred::IULT, tid, k64);
            s.m.terminate(entry, Term::CondBr(low, early, rest));
            s.m.terminate(early, Term::Ret);
            s.m.terminate(rest, Term::Ret);
            s
        };
        let mut refused = early_return(true);
        assert!(!refused.try_fold_mesh_wave32(), "early return + waveReadLaneFirst: no fold");
        assert_eq!(refused.threads, Some([128, 1, 1]));
        let mut folds = early_return(false);
        assert!(folds.try_fold_mesh_wave32(), "an early return alone still folds");

        // 3. Never folded: LDS, barrier, quad ops, UAV stores,
        //    stateful RayQuery intrinsics, and WaveSize(64) declarations must all be rejected.
        let mut bad_rayquery = make_mesh(1, false, false, false, false);
        {
            let b = bad_rayquery.entry;
            let i32t = bad_rayquery.t.i32;
            let zero = bad_rayquery.m.i32(0);
            // Insert allocateRayQuery (178, Effect::Writes) before Ret.
            let _ = bad_rayquery.op(b, "allocateRayQuery", Attr::NoUnwind, i32t, 178, &[zero]);
        }
        let mut bad_wave64 = make_mesh(1, false, false, false, false);
        bad_wave64.wave_size = Some(64);

        for (label, mut bad) in [
            ("lds", make_mesh(1, true, false, false, false)),
            ("barrier", make_mesh(1, false, true, false, false)),
            ("quad", make_mesh(1, false, false, true, false)),
            ("uav_store", make_mesh(1, false, false, false, true)),
            ("allocateRayQuery", bad_rayquery),
            ("wave_size_64", bad_wave64),
        ] {
            assert!(!bad.try_fold_mesh_wave32(), "{label} mesh must NEVER fold to LS=32");
            assert_eq!(bad.threads, Some([128, 1, 1]), "{label} must preserve threads=[128,1,1]");
        }
    }
}

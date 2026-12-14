//! Rules for single programs, keyed by hash: what the general forms cannot give a program, and
//! what in its console code justifies the exception. The title is never updated, so a program's
//! code never changes and a rule here is for good. A rule belongs here when only that program
//! needs it; what many programs need is a rule of the translation itself.
//!
//! Three kinds of rule, each with the key available where it is consulted:
//!
//! - Replaced code ([`CODE`]): a stretch of the program's GFX10 code is swapped for other
//!   GFX10 code before the program is decoded (a program may have several such stretches),
//!   on a host of 32-lane waves or on every host as the rule says ([`replace_code`],
//!   consulted from [`crate::native::NativeProgram::patched_code`], which every translation
//!   path builds its IR from). What follows – IR, structurisation, lowering – then treats the
//!   program like any other. The key is the length and FNV-1a of the code, the only bytes
//!   that path holds.
//! - Lowering rules ([`Rules`], [`TABLE`]): what the lowering does differently for the
//!   program ([`rules`], entered in `emit` for every form tried). The key is the first 8
//!   bytes of the BLAKE3 hash of the container's `DXIL` part (the console code and its stage
//!   data): the 16 hex digits whose first 8 the `translate` tool prints as `~code` beside a
//!   container's `#hash`.
//!
//! - Rules by the program's own hash ([`Rule`], [`WHOLE`], [`IDLE_LDS_READS`], and the
//!   lowering lists [`ALIKE`], [`HALF_WAVE_LDS`], [`BATCHED_LANE_READS`], [`COUNTED_VIEWS`],
//!   [`CHOSEN_SAMPLERS`], [`OWN_BARRIERS`], [`ORDERED_VIEWS`], [`EXCHANGED_ADDS`],
//!   [`STRIPPED_GONE`]): a
//!   form chosen for the program in `emit`, or a lowering detail ([`rule`], [`idle_lds_reads`],
//!   [`lowering`], [`stripped_gone`]: the lists' analyses are general, the lists say for which
//!   programs they are on). The key is the hash a program is known by ([`hash`]): the first 16 hex digits of the BLAKE3 of
//!   its container, which the saved shaders, the logs and the crash reports name it with.
//!
//! Containers that differ only around the code share either of the first two keys, so such a
//! rule holds for each of them; a rule of the third kind is for the one container.

use crate::dxbc::{Container, FourCC};
use crate::ir::Reg;

/// A stretch of one program's code replaced by other code.
pub(crate) struct Code {
    /// The key: the length in bytes and the FNV-1a (64-bit) of the program's GFX10 code as
    /// stored, which is what is replaced. (Containers that differ only around the code share a
    /// rule.)
    pub len: usize,
    pub fnv: u64,
    /// The bytes replaced, `from..to`: `words`, then `s_nop` up to `to`.
    pub from: usize,
    pub to: usize,
    pub words: &'static [u32],
    /// Whether the rule holds on every host, or only on one of 32-lane waves (code that has
    /// no form there; a host with the console's waves runs the title's code as it is).
    pub every_host: bool,
}

/// The table.
pub(crate) const CODE: &[Code] = include!("by_hash/code.rs");

/// The replacement of CS_DefragHeap_ComputeRelocations' scan (0xcc..0x5dc), for the two builds
/// of the program in [`CODE`]: see the comment of the first.
const DEFRAG_SCAN: &[u32] = include!("by_hash/defrag_scan.rs");

const S_NOP: u32 = 0xBF80_0000;

/// `LARP_NO_VIGNETTE=1`: entries of [`CODE`]'s kind that leave out the title's vignette (the
/// darkening toward the screen's edges); see the file, and `super::postfx` for the rest of
/// what the switch takes out. Off, they apply to no program, so no
/// translation and no cache key changes ([`rules_for`] digests what [`code_rules`] gives).
const NO_VIGNETTE: &[Code] = include!("by_hash/no_vignette.rs");

/// `LARP_NO_SCREEN_GRADIENT=1`: entries of [`CODE`]'s kind that leave out the screen gradient
/// of the six composites `super::postfx` does not find it in; see the file. Off, as
/// [`NO_VIGNETTE`].
const NO_SCREEN_GRADIENT_DM: &[Code] = include!("by_hash/no_screen_gradient_dm.rs");

/// `LARP_NO_LENS_FLARE=1`: entries of [`CODE`]'s kind that leave out the title's lens flares
/// (the ghosts and halos, and the star streaks of bright points); see the file. Off, as
/// [`NO_VIGNETTE`].
const NO_LENS_FLARE: &[Code] = include!("by_hash/no_lens_flare.rs");

fn no_lens_flare() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_NO_LENS_FLARE").is_some_and(|v| v == "1"))
}

/// `LARP_SHADOW_ATLAS_LAYOUT=1`: entries of [`CODE`]'s kind that make the two translated writers of
/// the ray-traced local shadows' atlas store `round(63 sqrt(v)) << 2 | class` (see the file); the
/// replacements of the same atlas take their `.atlas` variants with it (`larp_gpu::shader_replace`).
/// Off, as [`NO_VIGNETTE`].
const SHADOW_ATLAS: &[Code] = include!("by_hash/shadow_atlas.rs");

/// Whether the shadow atlas layout is on (by default; `LARP_SHADOW_ATLAS_LAYOUT=0` turns it off):
/// [`SHADOW_ATLAS`] and the replacements' `.atlas` variants.
pub fn shadow_atlas_layout() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var_os("LARP_SHADOW_ATLAS_LAYOUT").is_some_and(|v| v == "0"))
}

/// `LARP_FOG_TILE_BOUNDS` (on unless `=0`): entries of [`CODE`]'s kind that keep the padding lanes
/// of the fog reconstruction's tile classifier out of its work lists (sky-coloured rectangles left
/// on foreground objects while panning past a bright sky); see the file. larpcity/larp PR #2998.
const FOG_TILE_BOUNDS: &[Code] = include!("by_hash/fog_tile_bounds.rs");
const FOG_TILE_GUARD: &[u32] = include!("by_hash/fog_tile_guard.rs");

fn fog_tile_bounds() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_FOG_TILE_BOUNDS").is_none_or(|v| v != "0"))
}

/// The rules of [`CODE`] (and, switched on, [`NO_VIGNETTE`], [`NO_SCREEN_GRADIENT_DM`],
/// [`NO_LENS_FLARE`] and [`SHADOW_ATLAS`]) for a program's GFX10 code as stored, on this host, in the table's order: a
/// program may have several, each a stretch of its own.
fn code_rules(code: &[u8]) -> impl Iterator<Item = &'static Code> {
    let (len, fnv) = (code.len(), code_key(code));
    let asked = super::postfx::asked();
    let opt_in = [
        (asked.vignette || super::postfx::vignette_tint_only(), NO_VIGNETTE),
        (asked.gradient, NO_SCREEN_GRADIENT_DM),
        (no_lens_flare(), NO_LENS_FLARE),
        (shadow_atlas_layout(), SHADOW_ATLAS),
        (fog_tile_bounds(), FOG_TILE_BOUNDS),
    ];
    CODE.iter()
        .chain(opt_in.into_iter().filter(|&(on, _)| on).flat_map(|(_, entries)| entries))
        .filter(|r| r.every_host || super::host_uses_wave32())
        .filter(move |r| r.len == len && r.fnv == fnv)
}

/// `code` (a program's GFX10 code as stored) with what [`CODE`] replaces in that program on
/// this host.
pub(crate) fn replace_code(code: &mut [u8]) {
    let rules: Vec<&Code> = code_rules(code).collect();
    for rule in rules {
        apply(code, rule);
    }
}

/// `code` with `rule`'s stretch replaced: its words, then `s_nop` up to its end.
fn apply(code: &mut [u8], rule: &Code) {
    let words = rule.words.iter().copied().chain(std::iter::repeat(S_NOP));
    for (at, word) in (rule.from..rule.to).step_by(4).zip(words) {
        code[at..at + 4].copy_from_slice(&word.to_le_bytes());
    }
}

/// The FNV-1a (64-bit) of a program's code as stored: with the code's length, the key of a
/// [`Code`] rule.
pub fn code_key(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// What is overridden for one program. The default overrides nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Rules {
    /// `ds_swizzle_b32` gives 0 for a source lane outside EXEC, as the ISA has it (the
    /// instruction reads `thread_valid[j] ? data[j] : 0`), where every lane of the wave walks
    /// the code and EXEC is each lane's guard. Without the rule a swizzle reads whatever the
    /// source lane's register holds.
    pub swizzle_exec: bool,
    /// Registers whose values coming into a join over one of its edges the console never
    /// reads ([`Unread`]): the lowering takes those edges for dead (`Lower::live_edges`), so a
    /// value without a host form there stops nothing. The entry's comment says why no lane
    /// that comes that way reads them.
    pub unread: &'static [Unread],
}

/// Registers no lane carries to a read over one edge into a join: the join's and the
/// predecessor's block, each by the offset of its first instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unread {
    pub join: usize,
    pub from: usize,
    pub regs: &'static [Reg],
}

/// (code hash, the saved container and the program's name, what is overridden).
const TABLE: &[(u64, &str, Rules)] = include!("by_hash/rules.rs");

/// The key of the program in `c`: see the module notes. None without a `DXIL` part.
fn key(c: &Container) -> Option<u64> {
    let code = c.part(FourCC::DXIL)?.data;
    let hash = blake3::hash(code);
    let mut first = [0u8; 8];
    first.copy_from_slice(&hash.as_bytes()[..8]);
    Some(u64::from_be_bytes(first))
}

/// The rules of the program in `c`.
pub(super) fn rules(c: &Container) -> Rules {
    let Some(key) = key(c) else {
        return Rules::default();
    };
    let Some(row) = TABLE.iter().find(|row| row.0 == key) else {
        return Rules::default();
    };
    row.2
}

thread_local! {
    /// The rules of the program being emitted on this thread ([`enter`]).
    static CURRENT: std::cell::Cell<Rules> =
        const { std::cell::Cell::new(Rules { swizzle_exec: false, unread: &[] }) };
}

/// Restores the rules that held before [`enter`] when dropped.
pub(super) struct Entered(Rules);

impl Drop for Entered {
    fn drop(&mut self) {
        CURRENT.set(self.0);
    }
}

/// Makes `rules` the current ones on this thread until the result is dropped: the lowering
/// reads them ([`current`]) for every form of the program it tries.
pub(super) fn enter(rules: Rules) -> Entered {
    Entered(CURRENT.replace(rules))
}

/// The rules of the program being emitted on this thread; none outside [`enter`].
pub(super) fn current() -> Rules {
    CURRENT.get()
}

thread_local! {
    /// The hash of the program being emitted on this thread ([`enter_hash`]).
    static HASH: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Restores the hash that held before [`enter_hash`] when dropped.
pub(super) struct EnteredHash(u64);

impl Drop for EnteredHash {
    fn drop(&mut self) {
        HASH.set(self.0);
    }
}

/// Makes `hash` ([`hash`]) the current program's on this thread until the result is dropped.
pub(super) fn enter_hash(hash: u64) -> EnteredHash {
    EnteredHash(HASH.replace(hash))
}

/// The hash of the program being emitted on this thread; 0 outside [`enter_hash`].
pub(super) fn current_hash() -> u64 {
    HASH.get()
}

/// What is done differently for a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    /// A console wave64 compute program whose thread group is one console wave, on a host of
    /// 32-lane waves: the program as it is, with the per-lane branches around its cross-lane
    /// code taken by the whole console wave (`widen` in the parent module) and the two host
    /// waves exchanging through group memory – before the forms that leave skips out and
    /// before any approximate form. For a program whose wave is its unit of work (a tile, a probe):
    /// each half-wave on its own would compute half-tile results.
    WaveWide,
    /// A console wave64 compute program on a host of 32-lane waves: before any other form
    /// for such a host, the program as the console runs it with every thread carrying two
    /// console lanes (`lane_pairs` in the parent module). A host wave then is a whole console
    /// wave and gives the wave-wide values itself: no group barrier, no group memory but the
    /// dword the host waves count themselves with. The entry's comment names the wave-wide
    /// values and why each half-wave's own would be wrong.
    LanePairs,
    /// A console wave64 compute program whose thread group is one console wave, on a host of
    /// 32-lane waves: before any approximate form, the program as the console runs it. The
    /// per-lane branches around its wave-wide values are taken by the whole console wave
    /// (`widen` in the parent module, on the program with every skip left in), and the two
    /// host waves exchange those values through group memory. The entry's comment names the
    /// wave-wide values and why each half-wave's own would be wrong.
    ///
    /// Unlike [`Rule::WaveWide`] it is tried after the exact forms, with the resources
    /// (waterfall proofs) tracked on the per-lane form of the program and with the lowering's
    /// rules for console branches (`lower::with_console_branches`: lane loops kept whole in
    /// their regions, values made of scalars read without an exchange).
    ConsoleBranches,
    /// A console wave64 compute program whose thread group is one console wave, on a host of
    /// 32-lane waves: the program as it is, with the per-lane branches around its cross-lane
    /// code taken by the whole console wave (`widen` in the parent module) and the two host
    /// waves exchanging through group memory – before the forms that leave skips out and
    /// before any approximate form – and its first-lane reads of values made of scalars alone
    /// given as what each thread's scalars make (`lower::with_made`, `made`), with no
    /// exchange. For a program whose wave is its unit of work: each half-wave on its own would
    /// compute half-wave results.
    ///
    /// Not `emit`'s own wave-wide form, which starts from the program with its skips left
    /// out: there a wave with no lane in EXEC walks into loops the console never enters with
    /// EXEC empty, and a loop left by a VCC test (`s_cbranch_vccz` back while no lane's compare
    /// holds) never ends, since no lane's compare can hold. It runs to the iteration limit
    /// with every group barrier inside it, which is what stood on the card in four runs
    /// (`ptfx_CS_lightAtlas_Sprite`, 0x3898..0x612c, entered with the skip at 0x377c gone).
    WaveWideMade,
    /// A console wave64 compute program on a host of 32-lane waves whose only wave-wide values
    /// are the allocation idiom's (`lower::wave_local` proves it, or the rule does nothing):
    /// before any other form, each host wave as a wave of its own (`lower::with_local_waves`).
    /// Each host wave counts its own lanes and reserves its own slots with its own atomic add:
    /// no group barrier and no group memory but the dword the host waves count themselves with.
    /// For a program whose first form translates, with the two host waves exchanging lane masks
    /// and the reservation's base through group memory, and loses one host wave's slots on a
    /// host: the entry's comment says what was seen.
    LocalWaves,
}

const WHOLE: &[(u64, Rule)] = include!("by_hash/whole.rs");

/// Programs whose LDS reads stay inside the group's memory in the lanes outside EXEC
/// (`lower::with_idle_lds_reads`). Each of them runs on a host of 32-lane waves in a form that
/// leaves skips or early-outs out, so that every lane walks to the group barriers its LDS
/// accesses need; the lanes the console keeps out of a region then stand at its `ds_read`s
/// with whatever their address registers last held (the places of each program with its
/// entries).
// The same holds for every program that reads LDS under a guard; the rule is by hash only so
// that the other programs' translations stay as they are.
const IDLE_LDS_READS: &[u64] = include!("by_hash/idle_lds_reads.rs");

/// Whether the program in `c` is one of [`IDLE_LDS_READS`].
pub(super) fn idle_lds_reads(c: &Container) -> bool {
    idle_lds_reads_of(hash(c))
}

fn idle_lds_reads_of(h: u64) -> bool {
    IDLE_LDS_READS.contains(&h)
        || (WATER_LDS_GUARDS.contains(&h) && water_lds_guards())
        || (SHADOW_RAYS_LDS_GUARD.contains(&h) && shadow_rays_lds_guard())
}

/// One more of [`IDLE_LDS_READS`]' kind, on unless `LARP_SHADOW_RAYS_LDS_GUARD=0`:
/// CS_TraceShadowRays_ScreenSpaceOnlyFullRes (the local ray-traced shadows' screen-space pass,
/// which runs at local shadows Medium and above), taken whole-wave on 32-lane hosts
/// (`by_hash/whole.rs`): its read of LDS[0] at 0x6324, whose address v1 is set to 0 at 0x631c
/// under the EXEC of 0x6318 only, is walked by lanes outside that EXEC with whatever their v1
/// held. From skuza-oss/vodka 0.7.0 (ad61e45, `idle_lds_reads.rs`; the shadow-mask work of
/// megafist-dragon, vodka #468, after recompdev/tequila 94e3ef88).
const SHADOW_RAYS_LDS_GUARD: &[u64] = &[
    0xeb9a057a81d18c42, // CS_TraceShadowRays_ScreenSpaceOnlyFullRes
];

fn shadow_rays_lds_guard() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_SHADOW_RAYS_LDS_GUARD.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::on_by_default(std::env::var("LARP_SHADOW_RAYS_LDS_GUARD").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    static TEST_SHADOW_RAYS_LDS_GUARD: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[test]
fn the_shadow_rays_lds_guard_follows_its_switch() {
    let h = 0xeb9a057a81d18c42;
    assert!(!IDLE_LDS_READS.contains(&h));
    let was = TEST_SHADOW_RAYS_LDS_GUARD.replace(Some(true));
    assert!(idle_lds_reads_of(h));
    TEST_SHADOW_RAYS_LDS_GUARD.set(Some(false));
    assert!(!idle_lds_reads_of(h));
    TEST_SHADOW_RAYS_LDS_GUARD.set(was);
}

/// More of [`IDLE_LDS_READS`]' kind, each for a captured fault, off unless `LARP_WATER_LDS_GUARD=1`:
/// CS_CullWaterPatchesUsingCalmingInfo (three LDS reads that run for lanes outside EXEC; an NVIDIA
/// Xid 109 report) and the plane shot's program (an out-of-range LDS read caught by Nsight
/// Aftermath). larpcity/larp PR #3531 (BeegSchmooze, carrying #2404 and #2410 by vanya890).
const WATER_LDS_GUARDS: &[u64] = &[
    0xcbf9b65f2249ba96, // CS_CullWaterPatchesUsingCalmingInfo
    0xbad01f53f53248e5, // the plane shot (131-dword LDS array)
];

fn water_lds_guards() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // Off by default since the 1.3 playtest (water reports); `=1` guards the reads again.
    *ON.get_or_init(|| std::env::var_os("LARP_WATER_LDS_GUARD").is_some_and(|v| v == "1"))
}

/// Programs that are one console wave per group and keep wave-uniform data in VGPRs: the
/// lowering asks [`super::alike`] what every lane of the console wave holds alike and which
/// blocks the wave reaches together, instead of the plainer `lower::lane_uniform` and
/// `lower::all_lane_blocks`. A first-lane read of a value alike in every lane is then the
/// lane's own value (no exchange), and a branch on such values is one the wave takes
/// together (the two host waves can meet behind it).
const ALIKE: &[u64] = include!("by_hash/alike.rs");

/// Programs whose LDS is read and written in one lane-branch region that only lanes of one
/// half of the console wave enter (`lower::lds_meetings` with the lane's number): one host wave
/// holds all of them, and the halves meet before and after the region.
const HALF_WAVE_LDS: &[u64] = include!("by_hash/half_wave_lds.rs");

/// Programs whose lane reads (`v_readlane_b32` at a lane of the other host wave, in a block
/// every lane runs) that stand together in one block share their two group barriers, one LDS
/// dword each (`Lower::lane_reads`).
const BATCHED_LANE_READS: &[u64] = include!("by_hash/batched_lane_reads.rs");

/// Programs that load a 4-dword buffer view from their table only to read its record count
/// (dword 2) as a number, and use the view for nothing else (`Lower::descriptor_data`): the
/// count is the host view's size over the stride of the program's used-resource entry, as for
/// a view an instruction uses.
const COUNTED_VIEWS: &[u64] = include!("by_hash/counted_views.rs");

/// Programs whose immediate sampler is one of two constants by the branch the wave took
/// (`Lower::chosen_samplers`): each constant gets a static sampler of its own, the sample is made
/// with each at the same place and coordinates, and each channel is taken from the sample of the
/// edge the wave came into the join by. The host has no sampler handle that control flow picks
/// (neither a phi nor a select of handles), so the program does not translate otherwise. What
/// the console code does, and the places of each program: with the entries.
const CHOSEN_SAMPLERS: &[u64] = include!("by_hash/chosen_samplers.rs");

/// Programs of several console waves per group, on a host of 32-lane waves, whose LDS needs no
/// barrier beyond the console's own when each host wave runs as a wave of its own (local waves,
/// `lower::with_local_waves`): between two of the console's `s_barrier`s, every LDS dword that
/// one lane writes and another lane reads is touched only by atomics, or by one lane alone. The
/// two host waves of a console wave then keep every order the program relies on without the
/// group barriers a console wave split in two otherwise gets before its LDS accesses
/// (`lower::lds_meetings`), and the wave-wide values are the allocation idiom's, whose
/// reservation may be an atomic add on a counter in LDS (`lower::wave_local`), shared by the
/// whole group as a buffer counter is by every group. These programs' local waves reserve no
/// exchange dwords. (The host waves' own count, `wave_base`, keeps its barrier in the prologue.)
///
/// The number is the LDS the program's own arrays take, in dwords (the console allocates in
/// 512-byte steps): the dword the host waves count themselves with (`wave_base`) goes after it,
/// inside the 32 KiB a host group may have. Every form of the program gets its LDS cut to that
/// number, so the program must not reach past it: say in the entry what bounds its addresses.
const OWN_BARRIERS: &[(u64, u32)] = include!("by_hash/own_barriers.rs");

/// Pixel programs whose unordered views are all rasterizer ordered on the console (its
/// primitive-ordered section, which waits for the earlier overlapping waves before it reads
/// and writes them): every UAV handle of the program is declared rasterizer ordered
/// (`Shader::heap_handle`). What in the console code shows which views the section orders:
/// with the entries.
const ORDERED_VIEWS: &[u64] = include!("by_hash/ordered_views.rs");

/// Compute programs whose LDS atomic adds (`ds_add_u32`, `ds_add_rtn_u32`) are emitted as a
/// compare-exchange loop on the dword (`lower::Lower::lds_exchanged_add`) instead of an
/// `atomicrmw add`: the same value stored, the same old value returned, for a host driver that
/// refuses the pipeline of the program with the atomic add. What the program adds and what
/// the driver refuses: with the entries.
const EXCHANGED_ADDS: &[u64] = include!("by_hash/exchanged_adds.rs");

/// The lowering details switched on for one program. The default switches nothing on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Lowering {
    /// [`ALIKE`].
    pub alike: bool,
    /// [`HALF_WAVE_LDS`].
    pub halves: bool,
    /// [`BATCHED_LANE_READS`].
    pub batch: bool,
    /// [`COUNTED_VIEWS`].
    pub counted: bool,
    /// [`CHOSEN_SAMPLERS`].
    pub chosen_samplers: bool,
    /// [`OWN_BARRIERS`]: the dwords of LDS the program's own arrays take.
    pub own_barriers: Option<u32>,
    /// [`ORDERED_VIEWS`].
    pub ordered_views: bool,
    /// [`EXCHANGED_ADDS`].
    pub exchanged_adds: bool,
    /// Table view containing a scalar unsigned UAV: user-data index and table dword.
    pub uint_buffer: Option<(u8, u32)>,
}

/// The lowering details of the program in `c`.
pub(super) fn lowering(c: &Container) -> Lowering {
    lowering_of(hash(c))
}

fn lowering_of(h: u64) -> Lowering {
    Lowering {
        alike: ALIKE.contains(&h),
        halves: HALF_WAVE_LDS.contains(&h),
        batch: BATCHED_LANE_READS.contains(&h),
        counted: COUNTED_VIEWS.contains(&h),
        chosen_samplers: CHOSEN_SAMPLERS.contains(&h),
        own_barriers: OWN_BARRIERS.iter().find(|e| e.0 == h).map(|e| e.1),
        ordered_views: ORDERED_VIEWS.contains(&h),
        exchanged_adds: EXCHANGED_ADDS.contains(&h),
        // The shadow and raster classifiers access packed tile flags through R32_UINT.
        uint_buffer: matches!(h, 0x9991e29feaa26e3e | 0x67353810417f6c19 | 0x4e9b58cc637d9272)
            .then_some((4, 480)),
    }
}

thread_local! {
    /// The lowering details of the program being emitted on this thread ([`enter_lowering`]).
    static LOWERING: std::cell::Cell<Lowering> =
        const { std::cell::Cell::new(Lowering {
            alike: false,
            halves: false,
            batch: false,
            counted: false,
            chosen_samplers: false,
            own_barriers: None,
            ordered_views: false,
            exchanged_adds: false,
            uint_buffer: None,
        }) };
}

/// Restores the details that held before [`enter_lowering`] when dropped.
pub(super) struct EnteredLowering(Lowering);

impl Drop for EnteredLowering {
    fn drop(&mut self) {
        LOWERING.set(self.0);
    }
}

/// Makes `l` the current details on this thread until the result is dropped: the lowering
/// reads them ([`current_lowering`]) for every form of the program it tries.
pub(super) fn enter_lowering(l: Lowering) -> EnteredLowering {
    EnteredLowering(LOWERING.replace(l))
}

/// The lowering details of the program being emitted on this thread; none outside
/// [`enter_lowering`].
pub(super) fn current_lowering() -> Lowering {
    LOWERING.get()
}

/// Programs whose stripped forms (`ir::without_early_outs`, `ir::without_skips`, alone or under
/// the wave-wide branches) keep each `s_cbranch_execz` they leave out as a mark, and keep a wave
/// that has no lane left there from what the console does not run behind it (`ir::gone_on`,
/// `lower::Lower::gone`): at an early-out it ends; behind a skip it loads and stores nothing and
/// leaves every loop at its next test. What in the console code asks for it: with the entries.
///
/// Keyed by hash so that no other program reaches the code: CS_ClusterLightsWorldSpace
/// (d3e5b737ea7cc150), whose APPROXIMATE local-waves form also leaves early-outs out, chose
/// another form with it and stays as it was.
pub(super) const STRIPPED_GONE: &[u64] = include!("by_hash/stripped_gone.rs");

/// Programs of [`STRIPPED_GONE`] whose stripped forms also leave out the cautious half of the
/// stall guard (`ir::loops_open`): the tiled shadow programs, which keep skips to it and fall
/// to the approximate local-waves form with them (5 each in the first three). Their marks already end every loop
/// of a region for a wave with no lane left. Keyed by hash so that the water program the guard
/// was written for (CS_TransmissionVolumetrics_Tiled, dark 8 x 8 slabs without it) keeps it.
///
/// `LARP_TILED_GUARD=whole` (`ir::tiled_guard_whole`, off by default) empties it in effect, as
/// larpcity/larp PR #432's final form (brunofgmag) has it: every one of the nine keeps the whole
/// guard, for leaving its cautious half out (this list, #432's early form) hung an RTX 4080 there
/// (Xid 109). Each choice changes the cache key of these nine (tag 10 in [`rules_for`]); its
/// other half (`ir::unspill_fallback`) reaches every program, so the switch is also in
/// `crate::SWITCHES`.
pub(super) const LOOPS_OPEN: &[u64] = &[
    0xd7db57731ada919b, // CS_ShadowRenderTiledCascadesAlphaPPPC
    0xb4b0427232707598, // CS_ShadowRenderTiledMiscHairPPPC
    0xabd7a22106898c66, // CS_ShadowRenderTiledMiscHairAlphaPPPC
    0xf133e35efed2a48a, // CS_ShadowRenderTiledCascadesAlphaCBPPPC
    0x20b78ee12ecdb57d, // CS_ShadowRenderTiledCascadesCBPPPC
    0xce79e9eba7ae0348, // CS_ShadowRenderTiledCascadesPPPC
    0xfa0bd10a35bfef3c, // CS_ShadowRenderTiledMiscAlphaPPPC
    0x922e1d0ee1e19a85, // CS_ShadowRenderTiledCascadesAlphaCB
    0xbe6ce5d849d51127, // CS_ShadowRenderTiledCascadesCB
];

/// Whether the program in `c` is one of [`LOOPS_OPEN`].
pub(super) fn loops_open(c: &Container) -> bool {
    loops_open_of(hash(c))
}

fn loops_open_of(h: u64) -> bool {
    LOOPS_OPEN.contains(&h)
        && !(HAIR_SHADOWS.contains(&h) && hair_shadows() != HairShadows::Stripped)
        && !pairs_of(h)
        && !crate::ir::tiled_guard_whole()
}

/// The hair's tiled self-shadow programs, for over-bright hair in the sun (backlit). Leaving
/// them out makes the hair brighter still (larp-frontier, RTX 5090), so they shadow, but maybe
/// not enough in their stripped form. Both are also in [`TILED_PAIRS`], lane pairs by default, so
/// this matters only with `LARP_TILED_SHADOWS=0`. `LARP_HAIR_SHADOWS` picks their form for an A/B; each
/// choice changes the cache key of these two only ([`rules_for`]). From larp-frontier
/// v2026.12.08-exp1 (GPL-3.0-or-later).
const HAIR_SHADOWS: &[u64] = &[
    0xb4b0427232707598, // CS_ShadowRenderTiledMiscHairPPPC
    0xabd7a22106898c66, // CS_ShadowRenderTiledMiscHairAlphaPPPC
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum HairShadows {
    /// The default (`stripped`, or `0`): stripped, the stall guard's cautious half left out ([`LOOPS_OPEN`]).
    Stripped,
    /// `guarded`: stripped, the cautious half of the stall guard kept.
    Guarded,
    /// `pairs`: two console lanes to a host thread (the whole console wave), not stripped.
    Pairs,
}

fn hair_shadows_of(value: Option<&str>) -> HairShadows {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("guarded") => HairShadows::Guarded,
        Some("pairs") => HairShadows::Pairs,
        _ => HairShadows::Stripped,
    }
}

/// The tiled shadow programs larpcity/larp PR #2586 (aptenstudio) gives lane pairs on 32-lane
/// hosts (two console lanes to a host thread, so a wave's votes count both halves), as #3121
/// (shapeaep) and clancy-larp b5ee4888a (ka1qux) also do for most of them: there their stripped
/// form drew 16 x 16 stair steps or flickering tile blocks. Here the stripped form ended the
/// blocks once (RTX 4080, 2026-12-05), but with lamp shadows Medium it lit the hair's edges, which
/// lane pairs did not (owner, live, 2026-12-09): lane pairs are the default since 1.3-rc4, and
/// `LARP_TILED_SHADOWS=0` (or `off`) gives these programs the stripped form back. Each choice
/// changes the cache key of these eleven only (the rule, tag 3 of [`rules_for`]). #2586's ten and
/// MiscCB, a data file that `tests/tiled_shadows.rs` also reads.
const TILED_PAIRS: &[u64] = include!("by_hash/tiled_pairs.rs");

/// `LARP_TILED_SHADOWS` (read once): lane pairs for [`TILED_PAIRS`] unless `0` or `off`.
fn tiled_pairs() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_TILED_PAIRS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| tiled_pairs_of(std::env::var("LARP_TILED_SHADOWS").ok().as_deref()))
}

/// Whether `value` of `LARP_TILED_SHADOWS` leaves lane pairs on: unset, `pairs` or any other
/// value but `0`, `off`, `false`, `no` and `stripped` (any case).
fn tiled_pairs_of(value: Option<&str>) -> bool {
    let off = ["0", "off", "false", "no", "stripped"];
    !value.is_some_and(|v| off.iter().any(|o| v.trim().eq_ignore_ascii_case(o)))
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`tiled_pairs`] whatever the environment says.
    static TEST_TILED_PAIRS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether the program with hash `h` takes lane pairs by a switch (`LARP_HAIR_SHADOWS=pairs`,
/// `LARP_TILED_SHADOWS`, on unless `0`) instead of its stripped form.
fn pairs_of(h: u64) -> bool {
    (hair_shadows() == HairShadows::Pairs && HAIR_SHADOWS.contains(&h))
        || (tiled_pairs() && TILED_PAIRS.contains(&h))
}

/// `LARP_HAIR_SHADOWS` (read once): `stripped` (default), `guarded` or `pairs`.
fn hair_shadows() -> HairShadows {
    static MODE: std::sync::OnceLock<HairShadows> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| hair_shadows_of(std::env::var("LARP_HAIR_SHADOWS").ok().as_deref()))
}

/// Clean-up passes held to these bits for these programs (`by_hash/opt_passes.rs`).
const OPT_PASSES: &[(u64, u32)] = include!("by_hash/opt_passes.rs");

/// The clean-up passes [`OPT_PASSES`] holds the program with hash `h` to, if any.
pub(super) fn opt_passes_of(h: u64) -> Option<u32> {
    OPT_PASSES.iter().find(|e| e.0 == h).map(|e| e.1)
}

/// Whether the program in `c` is one of [`STRIPPED_GONE`].
pub(super) fn stripped_gone(c: &Container) -> bool {
    stripped_gone_of(hash(c))
}

fn stripped_gone_of(h: u64) -> bool {
    if pairs_of(h) {
        return false;
    }
    STRIPPED_GONE.contains(&h)
}

/// The hash `c` is known by, as a number (its 16 hex digits).
pub(super) fn hash(c: &Container) -> u64 {
    let h = blake3::hash(c.raw);
    u64::from_be_bytes(h.as_bytes()[..8].try_into().expect("8 bytes"))
}

/// The rule for the program in `c`, if it has one.
pub(super) fn rule(c: &Container) -> Option<Rule> {
    rule_of(hash(c))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_RULE: std::cell::Cell<Option<Rule>> = const { std::cell::Cell::new(None) };
}

fn rule_of(h: u64) -> Option<Rule> {
    #[cfg(test)]
    if let Some(rule) = TEST_RULE.get() {
        return Some(rule);
    }
    if pairs_of(h) {
        return Some(Rule::LanePairs);
    }
    if h == LOCAL_SHADOW_CLASSIFIER && local_shadow_classifier() {
        return Some(Rule::WaveWide);
    }
    if h == RESOLVE_VOLUMETRICS && resolve_volumetrics_whole() {
        return Some(Rule::WaveWide);
    }
    WHOLE.iter().find(|e| e.0 == h).map(|e| e.1)
}

/// shadowmask:CS_RTConstantCostShadowsTileClassificationNormalCones (15 x 9 groups over the
/// 120 x 68 grid of 16 x 16-pixel tiles, one console wave an 8 x 8 block of tiles). It decides
/// per tile whether the local shadow is traced or taken flat, builds the trace passes' tile
/// lists and writes the per-light grid (11520 x 136, R32) they and the light passes read.
/// Without a rule it was taken last of all, as two host waves each with its own results, so
/// each 8 x 4 half of the block decided for itself: flat 16 px blocks in horizontal bands in
/// local-light shadows (frame capture on an RTX 4070 Ti, on a tree with larpcity/larp #432, which
/// larp-dilih has). [`Rule::WaveWide`] unless `LARP_LOCAL_SHADOW_CLASSIFIER=0`; tried first, the
/// translation goes on as before if it does not take. larpcity/larp PR #2941 (BenjaminEmag).
const LOCAL_SHADOW_CLASSIFIER: u64 = 0x2620_6188_6907_2a85;

fn local_shadow_classifier() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_LOCAL_SHADOW_CLASSIFIER").is_none_or(|v| v != "0"))
}

/// CS_ResolveVolumetrics (8 x 8 x 1, one console wave a tile): the volumetrics (fog, sky haze)
/// resolved to the screen. 0x2280-0x22d0 OR the lanes' 3D fog-volume mask words over the wave
/// (`s_or_saveexec_b64 .., -1`, DPP `v_or_b32` rows, `v_permlanex16_b32`, `v_readlane_b32` of
/// lanes 32 and 0) and 0x22f8-0x25b4 walk the OR's bits (`s_ff1_i32_b32`) with every lane in
/// EXEC blending each volume, two words (0x2260-0x25c0). The only program of the sky's and
/// atmosphere's that a host of 32-lane waves takes in an approximate form (each 8 x 4 half of a
/// tile with its own OR; the lanes weigh each volume by their own position, so it should show
/// little). [`Rule::WaveWide`] with `LARP_RESOLVE_VOLUMETRICS_WHOLE=1`; off by default until a
/// run compares the sky with it.
const RESOLVE_VOLUMETRICS: u64 = 0x89ed_0b98_1f99_573c;

fn resolve_volumetrics_whole() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_RESOLVE_VOLUMETRICS_WHOLE").is_some_and(|v| v == "1"))
}

/// [`rules_for`] of a program no table names.
pub const NO_RULES: [u8; 32] = [0; 32];

/// The rules by hash that apply to the program in `container`, as one digest of their values
/// (not of their source text, so that a comment or the order of a table's entries changes
/// nothing): what each lookup above gives for it, the same lookups [`super::translate`]
/// consults, the [`super::sites`] entry ([`super::sites::feed`]) and the PostFX words of the
/// picture switches that are on (`NativeProgram::postfx`), each in a canonical
/// encoding behind a tag of its own; [`NO_RULES`] when none applies. The shader cache keys
/// each translation on it (`larp-gpu` `shader_cache`), and the tables' data files
/// (`by_hash/`, `sites/`) are not among the translator's sources ([`crate::sources`]): an
/// entry edited, added or removed changes the key of the programs it applies to and of no
/// other. What an entry's fields mean is this file's and the lowering's code, which are.
pub fn rules_for(container: &[u8]) -> [u8; 32] {
    let Ok(c) = Container::parse(container) else {
        return NO_RULES;
    };
    let program = super::translated_program(&c).ok();
    rules_for_program(&c, program.as_ref())
}

pub(super) fn rules_for_program(c: &Container, program: Option<&crate::native::NativeProgram>) -> [u8; 32] {
    let h = hash(c);
    let mut f = Feed(blake3::Hasher::new());
    let mut any = false;
    // [`CODE`], by the code of the program `translate` builds from
    // (`NativeProgram::patched_code`), on this host
    for rule in program.into_iter().flat_map(|p| code_rules(&p.code)) {
        let Code { len, fnv, from, to, words, every_host } = rule;
        f.u64(1);
        f.usize(*len);
        f.u64(*fnv);
        f.usize(*from);
        f.usize(*to);
        f.list(words, |f, &w| f.u32(w));
        f.bool(*every_host);
        any = true;
    }
    // [`TABLE`], by the code's key
    let r = rules(c);
    if r != Rules::default() {
        let Rules { swizzle_exec, unread } = r;
        f.u64(2);
        f.bool(swizzle_exec);
        f.list(unread, |f, u| {
            let Unread { join, from, regs } = u;
            f.usize(*join);
            f.usize(*from);
            f.list(regs, |f, &r| f.reg(r));
        });
        any = true;
    }
    // [`WHOLE`]
    if let Some(rule) = rule_of(h) {
        f.u64(3);
        f.u64(match rule {
            Rule::WaveWide => 0,
            Rule::LanePairs => 1,
            Rule::ConsoleBranches => 2,
            Rule::WaveWideMade => 3,
            Rule::LocalWaves => 4,
        });
        any = true;
    }
    // the lowering lists
    let l = lowering_of(h);
    if l != Lowering::default() {
        let Lowering {
            alike, halves, batch, counted, chosen_samplers, own_barriers, ordered_views, exchanged_adds, uint_buffer,
        } = l;
        f.u64(4);
        for on in [alike, halves, batch, counted, chosen_samplers] {
            f.bool(on);
        }
        match own_barriers {
            None => f.u64(0),
            Some(dwords) => {
                f.u64(1);
                f.u32(dwords);
            }
        }
        f.bool(ordered_views);
        f.bool(exchanged_adds);
        if let Some((user_data, dword)) = uint_buffer {
            f.u64(8);
            f.u64(u64::from(user_data));
            f.u32(dword);
        }
        any = true;
    }
    if idle_lds_reads_of(h) {
        f.u64(5);
        any = true;
    }
    if stripped_gone_of(h) {
        f.u64(6);
        any = true;
    }
    // (tag 7)
    any |= super::sites::feed(h, &mut f);
    // [`OPT_PASSES`] (tag 9)
    if let Some(passes) = opt_passes_of(h) {
        f.u64(9);
        f.u32(passes);
        any = true;
    }
    // the stall guard's cautious half kept (`LARP_HAIR_SHADOWS`, `LARP_TILED_GUARD=whole`, tag 10)
    if LOOPS_OPEN.contains(&h) && !loops_open_of(h) {
        f.u64(10);
        any = true;
    }
    // the PostFX words of the picture switches that are on (`super::postfx`)
    if let Some(p) = program.as_ref().filter(|p| !p.postfx.is_empty()) {
        f.u64(8);
        f.list(&p.postfx, |f, &(at, word)| {
            f.usize(at);
            f.u32(word);
        });
        any = true;
    }
    if any { *f.0.finalize().as_bytes() } else { NO_RULES }
}

/// The encoding [`rules_for`] digests: every number as 8 bytes little-endian, a list with its
/// length first, a choice by a number of its own.
pub(super) struct Feed(blake3::Hasher);

impl Feed {
    pub(super) fn u64(&mut self, v: u64) {
        self.0.update(&v.to_le_bytes());
    }

    pub(super) fn usize(&mut self, v: usize) {
        self.u64(v as u64);
    }

    pub(super) fn u32(&mut self, v: u32) {
        self.u64(u64::from(v));
    }

    pub(super) fn u8(&mut self, v: u8) {
        self.u64(u64::from(v));
    }

    pub(super) fn bool(&mut self, v: bool) {
        self.u64(u64::from(v));
    }

    pub(super) fn reg(&mut self, r: Reg) {
        match r {
            Reg::S(n) => {
                self.u64(0);
                self.u8(n);
            }
            Reg::Scc => self.u64(1),
            Reg::V(n) => {
                self.u64(2);
                self.u8(n);
            }
        }
    }

    pub(super) fn list<T>(&mut self, items: &[T], mut each: impl FnMut(&mut Self, &T)) {
        self.usize(items.len());
        for item in items {
            each(self, item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each [`NO_VIGNETTE`] entry turns one `s_cmp_eq_u32 s11, 0` into `s_cmp_eq_u32 0, 0`, a
    /// compare that always sets SCC, in a program no [`CODE`] entry touches.
    #[test]
    fn no_vignette_only_makes_the_strength_test_pass() {
        // (An `s_endpgm` after it, as a program ends.)
        let decode = |w: u32| {
            let code: Vec<u8> = [w, 0xBF81_0000].iter().flat_map(|w| w.to_le_bytes()).collect();
            crate::gfx10::decode(&code).expect("decodes").remove(0)
        };
        let title = decode(0xBF06_800B); // s_cmp_eq_u32 s11, 0
        assert_eq!(title.name(), Some("s_cmp_eq_u32"));
        for (i, r) in NO_VIGNETTE.iter().enumerate() {
            assert_eq!((r.to - r.from, r.words.len()), (4, 1));
            assert_eq!(r.from % 4, 0);
            assert!(r.to <= r.len);
            let ours = decode(r.words[0]);
            assert_eq!((ours.encoding, ours.opcode), (title.encoding, title.opcode));
            assert_eq!(r.words[0] & 0xFFFF, 0x8080, "both operands the inline constant 0");
            assert!(!CODE.iter().any(|c| (c.len, c.fnv) == (r.len, r.fnv)));
            assert!(!NO_VIGNETTE[..i].iter().any(|c| (c.len, c.fnv) == (r.len, r.fnv)));
        }
        assert_eq!(NO_VIGNETTE.len(), 12);
    }

    /// [`NO_SCREEN_GRADIENT_DM`]: six multiplies made multiplies by 1.0 in each of the six
    /// displacement-map builds of the vignette's programs, apart from the vignette's own
    /// stretches; on the title's first: `v_mul_legacy_f32 v6, v6, v16` becomes
    /// `v_mul_legacy_f32 v6, 1.0, v16`.
    #[test]
    fn no_screen_gradient_dm_multiplies_by_one() {
        let decode = |w: u32| {
            let code: Vec<u8> = [w, 0xBF81_0000].iter().flat_map(|w| w.to_le_bytes()).collect();
            crate::gfx10::decode(&code).expect("decodes").remove(0)
        };
        let programs: std::collections::BTreeSet<(usize, u64)> =
            NO_SCREEN_GRADIENT_DM.iter().map(|c| (c.len, c.fnv)).collect();
        assert_eq!(programs.len(), 6);
        for &p in &programs {
            assert!(NO_VIGNETTE.iter().any(|v| (v.len, v.fnv) == p));
            assert_eq!(NO_SCREEN_GRADIENT_DM.iter().filter(|c| (c.len, c.fnv) == p).count(), 6);
        }
        for r in NO_SCREEN_GRADIENT_DM {
            assert_eq!((r.to - r.from, r.words.len(), r.from % 4), (4, 1, 0));
            assert!(r.to <= r.len);
            assert!(!CODE.iter().any(|c| (c.len, c.fnv) == (r.len, r.fnv)));
            let same = |v: &&Code| (v.len, v.fnv) == (r.len, r.fnv);
            assert!(NO_VIGNETTE.iter().filter(same).all(|v| v.to <= r.from || r.to <= v.from));
            assert_eq!(decode(r.words[0]).name(), Some("v_mul_legacy_f32"));
            assert_eq!(r.words[0] & 0x1FF, 0xF2, "src0 the inline constant 1.0");
        }
        assert_eq!(decode(0x0E0C_2106).text(false), "v_mul_legacy_f32 v6, v6, v16");
        let first = &NO_SCREEN_GRADIENT_DM[0];
        assert_eq!(decode(first.words[0]).text(false), "v_mul_legacy_f32 v6, 1.0, v16");
    }

    /// Each [`NO_LENS_FLARE`] entry turns one constant load (the ghosts' two counts, or a glare
    /// element's direction mask) into a move of 0, then `s_nop`, in seventeen programs of their
    /// own; on the title's own loads, as `replace_code` writes it.
    #[test]
    fn no_lens_flare_loads_zero() {
        let texts = |words: &[u32], rule: Option<&Code>| -> Vec<String> {
            let mut code: Vec<u8> = words.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
            if let Some(r) = rule {
                let at = Code { len: code.len(), fnv: code_key(&code), from: 0, to: r.to - r.from, ..*r };
                apply(&mut code, &at);
            }
            crate::gfx10::decode(&code).expect("decodes").iter().map(|i| i.text(false)).collect()
        };
        let programs: std::collections::BTreeSet<(usize, u64)> = NO_LENS_FLARE.iter().map(|c| (c.len, c.fnv)).collect();
        assert_eq!((NO_LENS_FLARE.len(), programs.len()), (17, 17));
        for r in NO_LENS_FLARE {
            assert_eq!((r.to - r.from, r.words.len(), r.from % 4), (8, 1, 0));
            assert!(r.to <= r.len);
            assert!(!CODE.iter().chain(NO_VIGNETTE).chain(NO_SCREEN_GRADIENT_DM).any(|c| (c.len, c.fnv) == (r.len, r.fnv)));
            let t = texts(r.words, None);
            assert!(t[0].starts_with("s_mov_b") && t[0].ends_with(", 0"), "{}", t[0]);
        }
        // A glare pass's direction mask and the ghosts' counts, as the title loads them.
        let glare = [0xF420_02CA, 0xFA00_051C];
        assert_eq!(texts(&glare, None)[0], "s_buffer_load_dword s11, s[20:23], 0x00051c");
        let pass = NO_LENS_FLARE.iter().find(|r| r.from == 0x30).expect("a glare pass");
        let t = texts(&glare, Some(pass));
        assert_eq!((t[0].as_str(), t.len()), ("s_mov_b32 s11, 0", 3));
        assert!(t[1].starts_with("s_nop"));
        let ghosts = [0xF424_0C12, 0xFA00_04A8];
        assert_eq!(texts(&ghosts, None)[0], "s_buffer_load_dwordx2 s[48:49], s[36:39], 0x0004a8");
        assert_eq!(texts(&ghosts, Some(&NO_LENS_FLARE[0]))[0], "s_mov_b64 s[48:49], 0");
    }

    /// Each program once per table: of a hash [`TABLE`], [`WHOLE`] or [`OWN_BARRIERS`] names
    /// twice only the first entry would be read, and a list that names one twice holds a copy
    /// meant for another program. ([`CODE`] may hold several stretches of one program's code.)
    /// The tables are grouped by program family, not sorted; lookups and [`rules_for`] do not
    /// depend on the order.
    #[test]
    fn tables_name_each_program_once() {
        let tables: [(&str, Vec<u64>); 15] = [
            ("TABLE", TABLE.iter().map(|e| e.0).collect()),
            ("WHOLE", WHOLE.iter().map(|e| e.0).collect()),
            ("OWN_BARRIERS", OWN_BARRIERS.iter().map(|e| e.0).collect()),
            ("IDLE_LDS_READS", IDLE_LDS_READS.to_vec()),
            ("ALIKE", ALIKE.to_vec()),
            ("HALF_WAVE_LDS", HALF_WAVE_LDS.to_vec()),
            ("BATCHED_LANE_READS", BATCHED_LANE_READS.to_vec()),
            ("COUNTED_VIEWS", COUNTED_VIEWS.to_vec()),
            ("CHOSEN_SAMPLERS", CHOSEN_SAMPLERS.to_vec()),
            ("ORDERED_VIEWS", ORDERED_VIEWS.to_vec()),
            ("EXCHANGED_ADDS", EXCHANGED_ADDS.to_vec()),
            ("STRIPPED_GONE", STRIPPED_GONE.to_vec()),
            ("OPT_PASSES", OPT_PASSES.iter().map(|e| e.0).collect()),
            ("LOOPS_OPEN", LOOPS_OPEN.to_vec()),
            ("TILED_PAIRS", TILED_PAIRS.to_vec()),
        ];
        for (name, table) in tables {
            let mut seen = std::collections::HashSet::new();
            let twice: Vec<String> = table
                .iter()
                .filter(|&&h| !seen.insert(h))
                .map(|h| format!("{h:016x}"))
                .collect();
            assert!(twice.is_empty(), "{name} names {twice:?} more than once");
        }
    }

    /// A [`WHOLE`] rule is tried before the stripped forms and wins where it translates: a
    /// program [`STRIPPED_GONE`] names must not also have one (the tiled shadow programs left
    /// lane pairs for the stripped form, which ended their dark blocks).
    #[test]
    fn stripped_gone_programs_have_no_whole_rule() {
        let both: Vec<String> = WHOLE
            .iter()
            .filter(|e| STRIPPED_GONE.contains(&e.0))
            .map(|e| format!("{:016x}", e.0))
            .collect();
        assert!(both.is_empty(), "WHOLE and STRIPPED_GONE both name {both:?}");
    }

    /// `LARP_HAIR_SHADOWS` only changes programs that are stripped, keep their loops open and
    /// have no whole-program rule of their own; unknown values keep the default.
    #[test]
    fn hair_shadow_forms() {
        for h in HAIR_SHADOWS {
            assert!(LOOPS_OPEN.contains(h) && STRIPPED_GONE.contains(h), "{h:016x}");
            assert!(!WHOLE.iter().any(|e| e.0 == *h), "{h:016x}");
        }
        assert!(hair_shadows_of(None) == HairShadows::Stripped);
        assert!(hair_shadows_of(Some("x")) == HairShadows::Stripped);
        assert!(hair_shadows_of(Some("stripped")) == HairShadows::Stripped);
        assert!(hair_shadows_of(Some("0")) == HairShadows::Stripped);
        assert!(hair_shadows_of(Some(" Guarded ")) == HairShadows::Guarded);
        assert!(hair_shadows_of(Some("pairs")) == HairShadows::Pairs);
    }

    /// Runs `f` with `LARP_TILED_GUARD=whole` as `on` on this thread.
    fn with_tiled_guard<R>(on: bool, f: impl FnOnce() -> R) -> R {
        let before = crate::ir::TEST_TILED_GUARD.replace(Some(on));
        let r = f();
        crate::ir::TEST_TILED_GUARD.set(before);
        r
    }

    /// The six tiled shadow programs larpcity/larp PR #432 took off lane pairs: in
    /// [`LOOPS_OPEN`], and in neither [`HAIR_SHADOWS`] nor [`TILED_PAIRS`], so no other switch
    /// decides their guard.
    const GUARD_ONLY: [u64; 6] = [
        0xf133e35efed2a48a,
        0x20b78ee12ecdb57d,
        0xce79e9eba7ae0348,
        0xfa0bd10a35bfef3c,
        0x922e1d0ee1e19a85,
        0xbe6ce5d849d51127,
    ];

    /// `LARP_TILED_GUARD=whole` (#432's final form): no tiled shadow program opens its loops,
    /// so each keeps the stall guard's cautious half and its cache key takes tag 10; unset,
    /// the six that only this switch decides open them as before.
    #[test]
    fn tiled_guard_whole_keeps_every_guard() {
        assert_eq!(LOOPS_OPEN.len(), 9);
        for h in GUARD_ONLY {
            assert!(LOOPS_OPEN.contains(&h) && STRIPPED_GONE.contains(&h), "{h:016x}");
            assert!(!HAIR_SHADOWS.contains(&h) && !TILED_PAIRS.contains(&h), "{h:016x}");
            assert!(!WHOLE.iter().any(|e| e.0 == h), "{h:016x}");
            assert!(with_tiled_guard(false, || loops_open_of(h)), "{h:016x} opens by default");
        }
        with_tiled_guard(true, || {
            // (so `rules_for_program` feeds each its tag 10)
            for &h in LOOPS_OPEN {
                assert!(!loops_open_of(h), "{h:016x} keeps the whole guard");
            }
        });
    }

    #[test]
    fn tiled_guard_values() {
        use crate::ir::tiled_guard_whole_of as whole;
        assert!(!whole(None));
        assert!(!whole(Some("")));
        assert!(!whole(Some("0")));
        assert!(!whole(Some("1")));
        assert!(!whole(Some("pairs")));
        assert!(whole(Some("whole")));
        assert!(whole(Some(" Whole ")));
    }

    /// `LARP_TILED_GUARD=whole` also gives parked pairs' codes back (`ir::unspill_fallback`),
    /// as #432's final form does for every program.
    #[test]
    fn tiled_guard_whole_turns_the_unspill_fallback_on() {
        let before = crate::ir::TEST_UNSPILL_FALLBACK.replace(None);
        assert!(with_tiled_guard(true, crate::ir::unspill_fallback));
        crate::ir::TEST_UNSPILL_FALLBACK.set(before);
    }

    /// `LARP_TILED_SHADOWS` (lane pairs by default): larpcity/larp PR #2586's ten (aptenstudio)
    /// and MiscCB, each still in [`STRIPPED_GONE`] (its stripped form keeps its marks should lane
    /// pairs refuse it, or with `LARP_TILED_SHADOWS=0`) and with no [`WHOLE`] rule of its own (a
    /// rule would make it lane pairs whatever the switch says).
    #[test]
    fn tiled_pairs_are_2586s_ten_and_misc_cb() {
        let want: [u64; 11] = [
            0x804b342cb4b9d1e9,
            0x65de113e23fa4fdd,
            0x466ec41d3f9d24c0,
            0x56f3bf2d9388e5a7,
            0x31d703207b51549a,
            0x240cb516c1af0bc3,
            0x1d44a723bdebbf27,
            0xb4b0427232707598,
            0xabd7a22106898c66,
            0xab5455fc6abb804f,
            0xd7db57731ada919b,
        ];
        assert_eq!(TILED_PAIRS.len(), want.len());
        for h in want {
            assert!(TILED_PAIRS.contains(&h), "{h:016x}");
            assert!(STRIPPED_GONE.contains(&h), "{h:016x}");
            assert!(!WHOLE.iter().any(|e| e.0 == h), "{h:016x}");
        }
    }

    /// Runs `f` with `LARP_TILED_SHADOWS` on (`on`) or `0` on this thread.
    fn with_tiled_pairs<R>(on: bool, f: impl FnOnce() -> R) -> R {
        let before = TEST_TILED_PAIRS.replace(Some(on));
        let r = f();
        TEST_TILED_PAIRS.set(before);
        r
    }

    /// Lane pairs by default (unset is on); `0`/`off` give the stripped form back.
    #[test]
    fn tiled_shadows_values() {
        assert!(tiled_pairs_of(None));
        assert!(tiled_pairs_of(Some("pairs")));
        assert!(tiled_pairs_of(Some("1")));
        assert!(tiled_pairs_of(Some("")));
        assert!(!tiled_pairs_of(Some("0")));
        assert!(!tiled_pairs_of(Some(" OFF ")));
        assert!(!tiled_pairs_of(Some("stripped")));
    }

    /// On, each of the eleven is lane pairs and not stripped (its key: tag 3 with lane pairs, no
    /// tag 6); off, it has no rule and is stripped with marks (tag 6), as before 1.3-rc4. The
    /// three of them in [`LOOPS_OPEN`] open their loops only when stripped (tag 10 otherwise).
    #[test]
    fn tiled_shadows_on_and_off_differ_for_the_eleven_only() {
        for &h in TILED_PAIRS {
            with_tiled_pairs(true, || {
                assert!(rule_of(h) == Some(Rule::LanePairs), "{h:016x}");
                assert!(!stripped_gone_of(h) && !loops_open_of(h), "{h:016x}");
            });
            with_tiled_pairs(false, || {
                assert!(rule_of(h).is_none(), "{h:016x}");
                assert!(stripped_gone_of(h), "{h:016x}");
            });
        }
        for h in GUARD_ONLY {
            let on = with_tiled_pairs(true, || (rule_of(h).is_none(), stripped_gone_of(h)));
            let off = with_tiled_pairs(false, || (rule_of(h).is_none(), stripped_gone_of(h)));
            assert!(on == off && on == (true, true), "{h:016x}");
        }
    }
}

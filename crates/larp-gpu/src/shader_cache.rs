//! Translated shaders kept on disk (decision 0003): under the configured
//! cache folder, keyed by the container's content, by the translator
//! that translated it (the BLAKE3 of its sources and settings, [`build`]),
//! and by the rules by hash that apply to the container's program
//! (`larp_shader::emit::rules_for`), so a changed translator never serves
//! an old translation, one that did not change keeps its translations
//! through a rebuild, and a rule by hash edited, added or removed translates
//! again only the programs it applies to. Entries go through
//! `larp-pipeline`'s content-addressed cache, which writes them
//! atomically; an entry that does not read back is translated again.
//!
//! The entry is our own encoding of [`HostShader`]: a field added to it
//! must be added to `encode` and `decode` too (entries of older builds
//! are ignored anyway).
//!
//! Each translator key has a folder of its own under the cache folder, named
//! by the key's first 16 hex digits ([`set`]): a translator or a switch
//! combination is a set the start of a run can delete whole once it is not
//! used any more (`crate::cache_prune`, `larp_pipeline::prune`). Before 1.3
//! the entries of every key were mixed under the cache folder itself.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use larp_pipeline::{Cache, Converter};
use larp_shader::emit::{HostShader, StaticSampler, UserData};
use larp_shader::resource::RootIndexedView;
use larp_shader::{HwStage, RootType};

/// The shaders' folder of the cache (`<LARP_CACHE_DIR>\shaders`).
static ROOT: OnceLock<PathBuf> = OnceLock::new();
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
/// Translations the cache could not keep on disk, used from memory ([`keep_on`]).
static STORE_FAILURES: AtomicU64 = AtomicU64::new(0);

/// Keeps translated shaders in `dir` from now on.
pub fn use_shader_cache(dir: PathBuf) {
    match Cache::open(&dir) {
        Ok(_) => {
            let _ = ROOT.set(dir);
        }
        Err(e) => tracing::warn!(error = %e, "shader cache: cannot be opened, every shader is translated afresh"),
    }
}

/// This translator's set: the folder of its key ([`key_hex`], 16 digits) under
/// [`ROOT`], opened at the first translation (the key needs the host's view
/// heap) and marked used then (`larp_pipeline::prune::mark_used`).
fn set() -> Option<&'static Cache> {
    static SET: OnceLock<Option<Cache>> = OnceLock::new();
    SET.get_or_init(|| {
        let dir = ROOT.get()?.join(&key_hex()[..16]);
        match Cache::open(&dir) {
            Ok(cache) => {
                let before = larp_pipeline::prune::mark_used(&dir);
                crate::cache_prune::current(dir, before);
                Some(cache)
            }
            Err(e) => {
                tracing::warn!(error = %e, "shader cache: cannot be opened, every shader is translated afresh");
                None
            }
        }
    })
    .as_ref()
}

/// Shaders found in the cache and translated since the start.
pub(crate) fn counts() -> (u64, u64) {
    (HITS.load(Ordering::Relaxed), MISSES.load(Ordering::Relaxed))
}

/// Translations the cache could not write to disk since the start, used from memory
/// (`LARP_SHADER_CACHE_KEEP`).
pub fn store_failures() -> u64 {
    STORE_FAILURES.load(Ordering::Relaxed)
}

/// `LARP_SHADER_CACHE_KEEP` (on; `=0` as before): a translation the shader cache cannot write
/// to disk (a full disk, a locked or read-only cache folder) is used from memory, and counted,
/// instead of failing as a shader that does not translate (whose draws were then dropped for
/// the whole run); an unreadable entry is replaced by the next good write instead of deleted by
/// name. Adapted from skuza-oss/vodka 0.7.1 (0585b40), itself after Whiskey v0.1.1 by
/// @frizzynero (nerofrizzy), GPL-3.0-or-later.
fn keep_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_SHADER_CACHE_KEEP").is_ok_and(|v| v.trim() == "0"))
}

/// What identifies this translator: the BLAKE3 of its sources
/// (`larp_shader::sources`: the rules by hash are not among them, each
/// program's key takes its own, [`cached`]), of this file (the entries' encoding), of
/// the package version, and of the translation settings it runs with (the loop limit, the view heap's null slot and the
/// end of the title's slots there, the clean-up passes, and every
/// `LARP_` switch a translation reads, `larp_shader::SWITCHES`).
fn build() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| {
        let limit = larp_shader::emit::loop_limit();
        if limit != larp_shader::emit::DEFAULT_LOOP_LIMIT {
            tracing::info!(
                limit,
                "LARP_SHADER_LOOP_LIMIT: translated loops stop sooner"
            );
        }
        let mut hash = blake3::Hasher::new();
        for source in larp_shader::sources().iter().copied().chain([include_str!("shader_cache.rs")]) {
            hash.update(&(source.len() as u64).to_le_bytes());
            hash.update(source.as_bytes());
        }
        hash.update(env!("CARGO_PKG_VERSION").as_bytes());
        hash.update(&limit.to_le_bytes());
        // So are the view heap's null slot (it differs by host GPU) and the
        // null slot that ends the title's slots there (it follows from the
        // host's own regions, `descriptor/host.rs`): a translation cached
        // with another clamp must not be served.
        crate::descriptor::host::probe_view_limit();
        hash.update(&larp_shader::emit::view_heap_limit().to_le_bytes());
        hash.update(&larp_shader::emit::view_title_limit().to_le_bytes());
        // And whether the host runs waves of 32 (wave64 programs are made
        // for them then), and the switches whose default is the host's
        // vendor (`LARP_LOOP_EXIT` and the other AMD switches): their names
        // in `SWITCHES` below see only what the environment says. Also
        // whether the host is NVIDIA's, whose graphics stages add the host's
        // zero to their user-data rows (`larp_shader::emit::USER_ZERO`).
        hash.update(&[
            u8::from(larp_shader::emit::host_uses_wave32()),
            u8::from(larp_shader::emit::nv_user_zero()),
            u8::from(larp_shader::emit::bvh_fences()),
            u8::from(larp_shader::emit::loop_exit()),
            u8::from(larp_shader::emit::join_edges()),
            u8::from(larp_shader::emit::mad64_carry_dwords()),
            u8::from(larp_shader::emit::i64_compare_dwords()),
            // the f16 narrowing by the host's conversion: by card and driver, not the switch alone
            u8::from(larp_shader::emit::f16_host_form()),
        ]);
        // And `LARP_NO_LIVE_QUADS` as this host takes it (on by default on AMD under Windows).
        key_no_live_quads(&mut hash, larp_shader::emit::no_live_quads_key().as_deref());
        // And whether its waves are all of one size, where the conservative translation
        // leaves the wave-size pin out (`host_shader_conservative`).
        hash.update(&[u8::from(larp_shader::emit::pin_droppable(32)), u8::from(larp_shader::emit::pin_droppable(64))]);
        // So are the switches a translation reads: without them here a
        // run with a translator switch set is served the translations an
        // earlier run of the same executable cached with the switch unset.
        for name in larp_shader::SWITCHES {
            hash.update(name.as_bytes());
            hash.update(b"=");
            if let Some(value) = std::env::var_os(name) {
                hash.update(value.as_encoded_bytes());
            }
            hash.update(&[0]);
        }
        // And which clean-up passes ran over the translated code.
        hash.update(&larp_shader::emit::shader_opt().to_le_bytes());
        *hash.finalize().as_bytes()
    })
}

/// The part of [`build`]'s key for `LARP_NO_LIVE_QUADS` (`larp_shader::emit::no_live_quads_key`):
/// its effective value on this host, the vendor's default included, so the translations of an
/// AMD card's default (pixel programs with live-quad kills leaving at the kill) and of
/// another card's, or of the switch's on and off arms, are never served for each other.
/// `SWITCHES` alone keys only what the environment says.
fn key_no_live_quads(hash: &mut blake3::Hasher, effective: Option<&str>) {
    hash.update(b"LARP_NO_LIVE_QUADS(host)=");
    if let Some(value) = effective {
        hash.update(value.as_bytes());
    }
    hash.update(&[0]);
}

/// `LARP_INTERP_HIGH_HALF` (`report` or `1`, GIMZZY's larp fork v3.0.0): the translation
/// tally (`larp_shader::emit::interp_high_half_summary`) every 20 s while it changes. Started
/// at the first translation asked for, once; off: nothing (an unknown value said once).
fn interp_report_start() {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.load(Ordering::Relaxed) || STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let (mode, unknown) = larp_shader::emit::interp_high_half_setting();
    if let Some(v) = unknown {
        tracing::warn!(value = v, "LARP_INTERP_HIGH_HALF: not report, 1 or 0; off");
    }
    if mode == larp_shader::emit::InterpHigh::Off {
        return;
    }
    tracing::info!(
        "interp high half (LARP_INTERP_HIGH_HALF={}): f16 pixel interpolations counted at translation{}; a line every          20 s while it changes",
        mode.name(),
        if mode == larp_shader::emit::InterpHigh::Live { " and written into the half op_sel[3] names" } else { "" }
    );
    let spawned = std::thread::Builder::new().name("larp-interp-report".into()).spawn(|| {
        let mut last = None;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(20));
            let line = larp_shader::emit::interp_high_half_summary();
            if line.is_some() && line != last {
                tracing::info!("{}", line.as_deref().unwrap_or_default());
            }
            last = line;
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "interp high half: the report thread was not started");
    }
}

/// This translator's key ([`build`]) as hex: what a precompile filled the
/// cache for, to be the same as the run's.
pub(crate) fn key_hex() -> String {
    build().iter().map(|b| format!("{b:02x}")).collect()
}

/// Translates `container` into the cache if it is not there (`larp
/// precompile` over the game's files); whether it translates.
pub fn translate_into_cache(container: &[u8]) -> bool {
    crate::descriptor::host::probe_view_limit();
    host_shader(container).is_ok()
}

/// The translation of a console shader container, from the cache when
/// there is one.
pub(crate) fn host_shader(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| {
        let r = larp_shader::emit::translate(c).map_err(|e| e.to_string());
        // (logged when translated, not on a cache hit: a translator change translates again)
        if r.is_ok() && larp_shader::emit::last_approximate() {
            let h = u64::from_be_bytes(blake3::hash(c).as_bytes()[..8].try_into().expect("8 bytes"));
            tracing::info!(program = format!("{h:016x}"), "shader: wave64 program in an approximate 32-lane form (each half-wave its own wave-wide results)");
        }
        r
    };
    translation(container, "shader.dxil", translate)
}

/// The quad mask variant of a pixel program's translation
/// (`larp_shader::emit::translate_quad_masked`), from the cache when there
/// is one: an entry of its own, beside the program's translation.
pub(crate) fn host_shader_quad_masked(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::translate_quad_masked(c).map_err(|e| e.to_string());
    translation(container, "shader-quad-mask.dxil", translate)
}

/// The translation with every table's constant view read through the lists
/// (`larp_shader::emit::translate_with_lists`), from the cache when there is one: an entry
/// of its own. For a pipeline whose stages would pass the root signature's 64 dwords with
/// views of their own, and for a replacement written for the lists.
pub(crate) fn host_shader_with_lists(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::translate_with_lists(c).map_err(|e| e.to_string());
    translation(container, "shader-lists.dxil", translate)
}

/// The conservative translation (`larp_shader::emit::translate_conservative`), for the retry
/// after the host refused a compute program's pipeline: an entry of its own.
pub(crate) fn host_shader_conservative(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::translate_conservative(c).map_err(|e| e.to_string());
    translation(container, "shader-conservative.dxil", translate)
}

fn translation(
    container: &[u8],
    id: &'static str,
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    interp_report_start();
    match set() {
        Some(cache) => cached(
            cache,
            id,
            build(),
            larp_shader::emit::host_uses_wave32(),
            larp_shader::emit::differs_by_diagnostics(container),
            &larp_shader::emit::rules_for(container),
            container,
            translate,
        ),
        None => translate(container),
    }
}

/// The cache entry's converter: the build, host wave mode, diagnostics mark,
/// rules and container in ([`KEYED`] bytes before the container), the encoded
/// translation out. `ran` tells a miss from a hit.
struct Translate<F> {
    /// The converter's name: the translation or its quad mask variant.
    id: &'static str,
    translate: F,
    ran: AtomicBool,
}

impl<F: Fn(&[u8]) -> Result<HostShader, String> + Send + Sync> Converter for Translate<F> {
    fn id(&self) -> &'static str {
        self.id
    }
    fn version(&self) -> u32 {
        // Version 1 did not distinguish translations made for 32-lane hosts.
        2
    }
    fn convert(&self, input: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.ran.store(true, Ordering::Relaxed);
        let shader = (self.translate)(&input[KEYED..]).map_err(anyhow::Error::msg)?;
        let _zone = larp_tracy::zone!("shader cache: encode");
        Ok(encode(&shader))
    }
}

/// The key's bytes before the container: the build, the host wave mode, the
/// diagnostics mark and the rules.
const KEYED: usize = 32 + 1 + 1 + 32;

/// `diagnostics`: whether this build's translation of the container is one a
/// build without the diagnostics feature does not make
/// (`larp_shader::emit::differs_by_diagnostics`). Only those entries are
/// kept apart: every other translation is the same in both builds, which
/// share them. `rules`: the digest of the rules by hash that apply to the
/// container's program (`larp_shader::emit::rules_for`).
#[allow(clippy::too_many_arguments)] // each part of the cache key, named
fn cached(
    cache: &Cache,
    id: &'static str,
    build: &[u8; 32],
    wave32: bool,
    diagnostics: bool,
    rules: &[u8; 32],
    container: &[u8],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    let input = [&build[..], &[u8::from(wave32)], &[u8::from(diagnostics)], &rules[..], container].concat();
    debug_assert_eq!(input.len(), KEYED + container.len());
    let converter = Translate {
        id,
        translate,
        ran: AtomicBool::new(false),
    };
    if keep_on() {
        return cached_keep(cache, &converter, &input, container);
    }
    for _ in 0..2 {
        let path = cache
            .get_or_convert(&converter, &input)
            .map_err(|e| format!("{e:#}"))?;
        let read = {
            let _zone = larp_tracy::zone!("shader cache: read");
            std::fs::read(&path).ok().and_then(|b| decode(&b))
        };
        if let Some(shader) = read {
            let (counter, what) = if converter.ran.load(Ordering::Relaxed) {
                (&MISSES, "translated and cached")
            } else {
                (&HITS, "from the cache")
            };
            counter.fetch_add(1, Ordering::Relaxed);
            tracing::trace!(path = %path.display(), "shader cache: {what}");
            return Ok(shader);
        }
        tracing::debug!(path = %path.display(), "shader cache: entry unreadable, translated again");
        let _ = std::fs::remove_file(&path);
    }
    MISSES.fetch_add(1, Ordering::Relaxed);
    (converter.translate)(container)
}

/// [`cached`] with `LARP_SHADER_CACHE_KEEP`: the entry read if it is there and whole, else
/// translated and written; a write that fails keeps the translation (skuza-oss/vodka 0.7.1).
fn cached_keep<F: Fn(&[u8]) -> Result<HostShader, String> + Send + Sync>(
    cache: &Cache,
    converter: &Translate<F>,
    input: &[u8],
    container: &[u8],
) -> Result<HostShader, String> {
    let key = larp_pipeline::CacheKey::new(converter, input);
    let path = cache.path_for(&key);
    let read = {
        let _zone = larp_tracy::zone!("shader cache: read");
        std::fs::read(&path).ok().and_then(|b| decode(&b))
    };
    if let Some(shader) = read {
        HITS.fetch_add(1, Ordering::Relaxed);
        tracing::trace!(path = %path.display(), "shader cache: from the cache");
        return Ok(shader);
    }
    // (an unreadable entry is not deleted by name: another worker may have just replaced it
    // with a whole one; the write below replaces it)
    let shader = (converter.translate)(container)?;
    MISSES.fetch_add(1, Ordering::Relaxed);
    let bytes = {
        let _zone = larp_tracy::zone!("shader cache: encode");
        encode(&shader)
    };
    if let Err(e) = cache.store(&key, &bytes) {
        if STORE_FAILURES.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::warn!(path = %path.display(), error = %format!("{e:#}"), "shader cache: write failed, using the translation in memory (counted in the frame line's shader counts)");
        }
    } else {
        tracing::trace!(path = %path.display(), "shader cache: translated and cached");
    }
    Ok(shader)
}

const MAGIC: &[u8; 4] = b"VSH1";
const STAGES: [HwStage; 8] = [
    HwStage::Ls,
    HwStage::Hs,
    HwStage::Es,
    HwStage::Gs,
    HwStage::Vs,
    HwStage::Ps,
    HwStage::Ms,
    HwStage::Cs,
];

fn root_code(r: RootType) -> u32 {
    match r {
        RootType::Constants => 0,
        RootType::Descriptor => 1,
        RootType::Table => 2,
        RootType::ImmediateSampler => 3,
        RootType::ResourceHeap => 4,
        RootType::SamplerHeap => 5,
        RootType::Other(x) => 6 + x,
    }
}

fn root_type(code: u32) -> RootType {
    match code {
        0 => RootType::Constants,
        1 => RootType::Descriptor,
        2 => RootType::Table,
        3 => RootType::ImmediateSampler,
        4 => RootType::ResourceHeap,
        5 => RootType::SamplerHeap,
        x => RootType::Other(x - 6),
    }
}

/// Little-endian words and length-prefixed lists.
fn encode(s: &HostShader) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let word = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    let stage = STAGES.iter().position(|&x| x == s.stage).unwrap_or(0) as u32;
    word(&mut out, stage);
    word(&mut out, s.dxil.len() as u32);
    out.extend(&s.dxil);
    word(&mut out, s.user_data.len() as u32);
    for u in &s.user_data {
        for v in [u.index, u32::from(u.slot), root_code(u.root), u.dword] {
            word(&mut out, v);
        }
    }
    word(&mut out, s.samplers.len() as u32);
    for sampler in &s.samplers {
        for &v in sampler {
            word(&mut out, v);
        }
    }
    word(&mut out, s.static_samplers.len() as u32);
    for t in &s.static_samplers {
        let [u, v, w] = t.address;
        let words = [
            t.filter,
            u,
            v,
            w,
            t.mip_lod_bias.to_bits(),
            t.max_anisotropy,
            t.comparison,
            t.border,
            t.min_lod.to_bits(),
            t.max_lod.to_bits(),
        ];
        for v in words {
            word(&mut out, v);
        }
    }
    for slots in [&s.root_cbvs, &s.root_srvs, &s.root_uavs] {
        word(&mut out, slots.len() as u32);
        out.extend(slots);
    }
    word(&mut out, s.root_indexed_views.len() as u32);
    for view in &s.root_indexed_views {
        for value in [
            u32::from(view.table_slot),
            u32::from(view.constant_slot),
            view.constant_dword,
            view.byte_offset,
            u32::from(view.shift),
        ] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.half_views.len() as u32);
    for &(slot, dword) in &s.half_views {
        word(&mut out, u32::from(slot));
        word(&mut out, dword);
    }
    word(&mut out, s.half_accesses);
    for n in s.lds_meetings {
        word(&mut out, n);
    }
    word(&mut out, s.constant_reads.len() as u32);
    for &(slot, dword, end, computed) in &s.constant_reads {
        for value in [u32::from(slot), dword, end, computed] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.slot_views.len() as u32);
    for &(slot, entry) in &s.slot_views {
        word(&mut out, u32::from(slot));
        word(&mut out, entry);
    }
    word(&mut out, s.direct_constants.len() as u32);
    for d in &s.direct_constants {
        for value in [u32::from(d.slot), u32::from(d.table), d.entry, d.end] {
            word(&mut out, value);
        }
    }
    out
}

fn decode(bytes: &[u8]) -> Option<HostShader> {
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let (head, rest) = self.0.split_at_checked(n)?;
            self.0 = rest;
            Some(head)
        }
        fn word(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
        }
        fn list(&mut self) -> Option<Vec<u8>> {
            let n = self.word()? as usize;
            Some(self.take(n)?.to_vec())
        }
    }
    let mut r = Reader(bytes);
    if r.take(4)? != MAGIC {
        return None;
    }
    let stage = *STAGES.get(r.word()? as usize)?;
    let dxil = r.list()?;
    let n = r.word()? as usize;
    let mut user_data = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        user_data.push(UserData {
            index: r.word()?,
            slot: u8::try_from(r.word()?).ok()?,
            root: root_type(r.word()?),
            dword: r.word()?,
        });
    }
    let n = r.word()? as usize;
    let mut samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        samplers.push([r.word()?, r.word()?, r.word()?, r.word()?]);
    }
    let n = r.word()? as usize;
    let mut static_samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        static_samplers.push(StaticSampler {
            filter: r.word()?,
            address: [r.word()?, r.word()?, r.word()?],
            mip_lod_bias: f32::from_bits(r.word()?),
            max_anisotropy: r.word()?,
            comparison: r.word()?,
            border: r.word()?,
            min_lod: f32::from_bits(r.word()?),
            max_lod: f32::from_bits(r.word()?),
        });
    }
    let root_cbvs = r.list()?;
    let root_srvs = r.list()?;
    let root_uavs = r.list()?;
    let n = r.word()? as usize;
    let mut root_indexed_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        root_indexed_views.push(RootIndexedView {
            table_slot: u8::try_from(r.word()?).ok()?,
            constant_slot: u8::try_from(r.word()?).ok()?,
            constant_dword: r.word()?,
            byte_offset: r.word()?,
            shift: u8::try_from(r.word()?).ok().filter(|&s| s < 32)?,
        });
    }
    let n = r.word()? as usize;
    let mut half_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        half_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let half_accesses = r.word()?;
    let lds_meetings = [r.word()?, r.word()?];
    let n = r.word()? as usize;
    let mut constant_reads = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        constant_reads.push((u8::try_from(r.word()?).ok()?, r.word()?, r.word()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut slot_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        slot_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut direct_constants = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        direct_constants.push(larp_shader::emit::DirectConstant {
            slot: u8::try_from(r.word()?).ok().filter(|&s| larp_shader::emit::is_constants_slot(s))?,
            table: u8::try_from(r.word()?).ok()?,
            entry: r.word()?,
            end: r.word()?,
        });
    }
    r.0.is_empty().then_some(HostShader {
        stage,
        dxil,
        user_data,
        samplers,
        static_samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views,
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
        direct_constants,
    })
}

#[cfg(test)]
#[path = "../../larp-shader/tests/page_boundaries/dispatch.rs"]
mod page_boundary;

#[cfg(test)]
#[test]
#[ignore = "requires D3D12 with shader model 6.6"]
fn page_boundary_shader_cache_replays_dispatch() {
    use larp_shader::emit::{self, host::Host};

    let host = Host::new().expect("D3D12 host");
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("larp-shader-boundary-{}-{unique}", std::process::id()));
    let cache = Cache::open(&dir).expect("create empty shader cache");
    let lookup = |cache: &Cache, container: &[u8], translate: fn(&[u8]) -> Result<HostShader, String>| {
        let build = build();
        cached(
            cache,
            "shader.dxil",
            build,
            emit::host_uses_wave32(),
            emit::differs_by_diagnostics(container),
            &emit::rules_for(container),
            container,
            translate,
        )
        .expect("load shader translation")
    };

    let before = counts();
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |bytes| emit::translate(bytes).map_err(|e| e.to_string()))
    });
    assert_eq!(counts(), (before.0, before.1 + 1), "cold dispatch must translate");

    let cache = Cache::open(&dir).expect("reopen populated shader cache");
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |_| panic!("disk cache did not serve the translation"))
    });
    assert_eq!(counts(), (before.0 + 1, before.1 + 1), "warm dispatch must load from disk");
    std::fs::remove_dir_all(dir).expect("remove test shader cache");
}

#[cfg(test)]
#[test]
fn the_key_differs_by_the_effective_no_live_quads() {
    let key = |effective: Option<&str>| {
        let mut hash = blake3::Hasher::new();
        key_no_live_quads(&mut hash, effective);
        *hash.finalize().as_bytes()
    };
    // NVIDIA and Intel, and AMD with `LARP_NO_LIVE_QUADS=0`: nothing taken.
    let off = key(None);
    // AMD's default, and `=1` on any card.
    let all = key(Some("all"));
    let list = key(Some("43fc2af1f70920f1,c10e7d95d8266d2a"));
    assert_ne!(off, all);
    assert_ne!(off, list);
    assert_ne!(all, list);
    assert_eq!(all, key(Some("all")));
}

#[cfg(test)]
#[test]
fn a_translation_with_constants_through_root_views_of_their_own_reads_back_whole() {
    use larp_shader::emit::{DirectConstant, SLOT_CONSTANTS, USER_CONSTANTS_SKEW};
    let s = HostShader {
        stage: HwStage::Ps,
        dxil: vec![1, 2, 3, 4],
        user_data: vec![UserData { index: 3, slot: 0, root: RootType::Other(USER_CONSTANTS_SKEW), dword: 0 }],
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: vec![SLOT_CONSTANTS, SLOT_CONSTANTS + 1],
        root_srvs: vec![larp_shader::emit::SLOT_TABLES],
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: vec![(1, 8, 0x7F4, 0)],
        slot_views: Vec::new(),
        direct_constants: vec![
            DirectConstant { slot: SLOT_CONSTANTS, table: 1, entry: 1, end: 0x7F4 },
            DirectConstant { slot: SLOT_CONSTANTS + 1, table: 2, entry: 9, end: 4 },
        ],
    };
    assert_eq!(decode(&encode(&s)), Some(s.clone()));
    // A slot that is no table constant view's does not read back.
    let mut bad = s;
    bad.direct_constants[1].slot = larp_shader::emit::SLOT_TABLES;
    assert_eq!(decode(&encode(&bad)), None);
}

/// `LARP_SHADER_CACHE_KEEP` (after skuza-oss/vodka 0.7.1's `failed_publication_keeps_the_shader_
/// and_retries_after_recovery`): a write the disk refuses keeps the translation and is counted;
/// once the disk takes it, the next look writes it, and the one after reads it.
#[cfg(test)]
#[test]
fn a_failed_write_keeps_the_translation_and_a_later_one_publishes_it() {
    let shader = HostShader {
        stage: HwStage::Cs,
        dxil: vec![9, 8, 7, 6],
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
    };
    let dir = std::env::temp_dir().join(format!("larp-shader-keep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = Cache::open(&dir).expect("cache");
    let ran = std::sync::atomic::AtomicUsize::new(0);
    let made = shader.clone();
    let converter = Translate {
        id: "shader.dxil",
        translate: |_: &[u8]| {
            ran.fetch_add(1, Ordering::Relaxed);
            Ok(made.clone())
        },
        ran: AtomicBool::new(false),
    };
    let container = b"DXBC not really";
    let input = [&[0u8; KEYED][..], &container[..]].concat();
    let key = larp_pipeline::CacheKey::new(&converter, &input);
    let entry = cache.path_for(&key);
    let shard = entry.parent().unwrap().to_path_buf();
    // a file where the entry's folder goes: no write can land
    std::fs::write(&shard, b"in the way").unwrap();
    let failures = store_failures();
    assert_eq!(cached_keep(&cache, &converter, &input, container), Ok(shader.clone()));
    assert!(store_failures() > failures, "counted");
    assert!(!entry.is_file());
    // the disk takes it again: written, then read
    std::fs::remove_file(&shard).unwrap();
    assert_eq!(cached_keep(&cache, &converter, &input, container), Ok(shader.clone()));
    assert!(entry.is_file());
    assert_eq!(cached_keep(&cache, &converter, &input, container), Ok(shader.clone()));
    assert_eq!(ran.load(Ordering::Relaxed), 2, "the third look reads the entry");
    // an unreadable entry is translated again and replaced, not left
    std::fs::write(&entry, b"junk").unwrap();
    assert_eq!(cached_keep(&cache, &converter, &input, container), Ok(shader));
    assert_eq!(ran.load(Ordering::Relaxed), 3);
    assert!(decode(&std::fs::read(&entry).unwrap()).is_some(), "replaced by a whole one");
    let _ = std::fs::remove_dir_all(&dir);
}

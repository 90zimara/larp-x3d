//! Our own compiled shaders in place of the translator's output, chosen by
//! the title program's hash (the binding contract: `shaders/replace/README.md`).
//!
//! The folder ([`folder`]) is `LARP_SHADER_REPLACE=<folder>` when that is
//! set, else the first that exists of `shader-replace` in the executable's
//! folder (a distribution's layout) and `..\..\shader-replace` from it (the
//! build tree: the executable is `target\<target>\<profile>\larp.exe`,
//! and the build compiles the replacements into `target\shader-replace`).
//! `larp run` and `translate` stop at their start, with the folders
//! they looked for, when none is found or it cannot be read ([`open`]):
//! the programs the layer runs are those with their replacements.
//!
//! The folder holds `<hash>.<stage>.dxil`: the 16 hex digits the layer
//! prints for a program, and `vertex`, `pixel`, `compute` or `mesh`. Only
//! the code is replaced: the translation still runs (or comes from the
//! shader cache, which therefore never holds a replacement) and its
//! [`HostShader`] is kept, its `dxil` swapped for the file's bytes. So a
//! replacement binds a subset of what the translation binds; that is
//! checked against the container's `PSV0` at the program's first use.
//!
//! The folder is read once per process, at [`open`]; every file is checked
//! then and a file that is not a usable container is refused with one
//! line. A refused file, or a replacement whose bindings the host does not
//! declare, leaves the translation in place.
//!
//! Beside a container, `<hash>.<stage>.views` declares the structure views
//! the replacement traces with ray queries ([`View`]): what the translation
//! of a program in `sites::TABLE` declares when its walk is substituted, for
//! a program whose walk is not. [`apply`] adds them to the translation's
//! interface. A view declared with `positions` also has its top level's
//! instance array and the pool of the triangles' positions (`crate::rt`) and
//! the counters (`u252`) bound, for the replacement's position reads. A
//! `heap` line says the replacement also traces structures it picks from the
//! view heap by index, which the layer shows in their slots (`crate::rt`
//! "heap slots").
//!
//! A program that does not translate has no interface to take. Its
//! replacement comes with `<hash>.<stage>.interface` ([`Interface`]): the
//! interface is made from the console's layout and that file
//! ([`without_translation`]).
//!
//! A replacement made from a translation that reads its tables' constants through root views of
//! its own (`LARP_CONSTANTS_CACHED`, [`HostShader::direct_constants`]) may keep that interface:
//! `<hash>.<stage>.direct` beside it states the translation's user data and constant views
//! ([`direct_lines`]). Without one, the layer gives a replacement the translation through the lists
//! (`crate::pipeline`). With one, [`apply`] takes the replacement only for a translation whose
//! interface is the one stated, so a translator that places the views otherwise leaves the
//! translation in place rather than the replacement reading another view's constants.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use larp_shader::emit::sites::{RTAS_VIEWS, SLOT_RT_COUNTS, SLOT_RTAS, USER_RTAS, is_rtas_slot};
use larp_shader::emit::{
    HostShader, ROOT_CBV_SPACE, SAMPLER_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES, StaticSampler, USER_DATA_SPACE,
    USER_GROUP_BASE, UserData,
};
use larp_shader::{Container, DxilProgram, FourCC, HwStage, NativeProgram, ResourceType, RootType, ShaderKind};

/// The stages a replacement can be for, as the layer names them.
const STAGES: [(&str, ShaderKind); 4] = [
    ("vertex", ShaderKind::Vertex),
    ("pixel", ShaderKind::Pixel),
    ("compute", ShaderKind::Compute),
    ("mesh", ShaderKind::Mesh),
];

/// The layer's name of a translated program's stage.
pub fn stage_name(stage: HwStage) -> Option<&'static str> {
    match stage {
        HwStage::Vs => Some("vertex"),
        HwStage::Ps => Some("pixel"),
        HwStage::Cs => Some("compute"),
        HwStage::Ms => Some("mesh"),
        _ => None,
    }
}

/// A resource bound by register, as `PSV0` lists it.
#[derive(Debug, Clone, Copy)]
struct Binding {
    /// PSV resource type: 1 sampler, 2 CBV, 3 to 5 SRV (typed, raw,
    /// structured), 6 to 9 UAV (the same, and structured with a counter).
    kind: u32,
    space: u32,
    lower: u32,
    upper: u32,
    /// Whether the resource is a `RaytracingAccelerationStructure` (DXIL
    /// resource kind 16, in the records of `PSV0` version 1 and later; a raw
    /// SRV by its type).
    structure: bool,
}

/// DXIL's resource kind of a `RaytracingAccelerationStructure`.
const KIND_STRUCTURE: u32 = 16;

/// A structure view a replacement declares: the host top level bound at
/// `t<SLOT_RTAS + k> space1` is the one the title's view names that begins
/// at dword `dword` of the descriptor table at root parameter `slot`, as the
/// translation of a substituted walk declares it (`emit::sites`: root SRV
/// `SLOT_RTAS + k` and a user-data dword of kind `USER_RTAS + k` naming the
/// table and dword, which the shader does not read).
///
/// With `positions` (the word after the dword): also the root UAVs
/// `u<SLOT_INSTANCES + k> space1`, the instance array of that top level,
/// `u<SLOT_POOL> space1`, the pool of the bottom levels' copies of their
/// triangles' positions, and `u<SLOT_RT_COUNTS> space1`, the counters the
/// replacement adds to (`crate::rt::POSITION_COUNTS_AT`), all read only but
/// the counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct View {
    k: u8,
    slot: u8,
    dword: u32,
    positions: bool,
}

impl std::fmt::Display for Binding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (class, what) = match self.kind {
            4 if self.structure => ('t', "ray-tracing structure"),
            1 => ('s', "sampler"),
            2 => ('b', "constant buffer"),
            3 => ('t', "typed SRV"),
            4 => ('t', "raw SRV"),
            5 => ('t', "structured SRV"),
            6 => ('u', "typed UAV"),
            7 => ('u', "raw UAV"),
            8 => ('u', "structured UAV"),
            9 => ('u', "structured UAV with a counter"),
            _ => ('?', "resource of unknown type"),
        };
        write!(f, "{what} {class}{}", self.lower)?;
        if self.upper != self.lower {
            write!(f, "..{}", self.upper)?;
        }
        write!(f, " space{}", self.space)
    }
}

/// A usable file of the folder.
struct File {
    path: PathBuf,
    /// The container, its digest set if the file's did not match.
    bytes: Vec<u8>,
    /// Whether the file's digest was wrong (zero: compiled without
    /// validation) and was set.
    digest_set: bool,
    bindings: Vec<Binding>,
    /// The structure views its `.views` file declares (none without one).
    views: Vec<View>,
    /// Its `.views` file has a `heap` line: it picks structures from the view heap.
    heap: bool,
    /// Its `.interface` file, for a program that does not translate.
    interface: Option<Interface>,
    /// Its `.direct` file: the lines ([`direct_lines`]) of the translation, with its own constant
    /// views, that it was made for.
    direct: Option<Vec<String>>,
    /// Same program and interface compiled for the 2M-slot descriptor heap.
    wide: Option<Box<File>>,
}

/// The usable files of the folder, or why the folder was not read.
static FOLDER: OnceLock<Result<HashMap<(String, &'static str), File>, String>> = OnceLock::new();

/// Whether a usable file of the folder reads the copies of positions ([`reads_positions`], its
/// wide variant too): set by [`open`]; true until then, so that nothing is left out of a
/// process that never read the folder.
static POSITIONS_READ: AtomicBool = AtomicBool::new(true);

/// Whether a replacement in use may read the copies of positions (`crate::rt`'s pool, which
/// only a replacement whose `.views` declares `positions` is bound): `LARP_RT_REHYDRATE_SLIM`
/// leaves the copies out when none does. True before [`open`] has read the folder.
pub(crate) fn positions_read() -> bool {
    POSITIONS_READ.load(Relaxed)
}

/// Programs replaced; files refused (when the folder was read, or at a
/// program's first use); files whose program does not translate.
static REPLACED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static UNTRANSLATED: AtomicU64 = AtomicU64::new(0);
/// Programs replaced without a translation (an interface from the layout and the file).
static WITHOUT: AtomicU64 = AtomicU64::new(0);

/// The programs whose replacement in use picks structures from the view heap, by hash.
static HEAP: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// What `<hash>.<stage>.interface` declares, one per line (`#` begins a comment):
/// - `user <index> group-base`: user-data dword `index` is the number of the first thread
///   group in x (`USER_GROUP_BASE`), which a dispatch in parts sets;
/// - `strides`: the root SRV `t<SLOT_STRIDES> space1`, the stride table of the view heap's
///   buffer views, which also has those views made ready for the dispatch;
/// - `sampler <n> <w0> <w1> <w2> <w3> [compare]`: the immediate sampler `s<n> space0`, the
///   console's four sampler words in hex (a comparison sampler with `compare`), `n` from 0
///   without gaps.
///
/// The rest of the interface is the console layout's (see [`without_translation`]).
#[derive(Debug, Clone, Default)]
struct Interface {
    group_base: Option<u32>,
    strides: bool,
    samplers: Vec<([u32; 4], bool)>,
}

/// The 6.10 variants of the replacements (`crate::posfetch`, `LARP_RT_POSITION_FETCH=1`): the
/// usable files of [`variants_folder`], read at [`open`] with the switch. Used in place of the
/// folder's own while position fetch is on.
static VARIANTS: OnceLock<HashMap<(String, &'static str), File>> = OnceLock::new();

/// The usable file for program `hash` of `stage`: its 6.10 variant while position fetch is
/// on and there is one, else the folder's.
fn file(hash: &str, stage: &str) -> Option<&'static File> {
    let key = (hash.to_owned(), STAGES.iter().find(|s| s.0 == stage)?.0);
    let variant = crate::posfetch::on().then(|| VARIANTS.get().and_then(|v| v.get(&key))).flatten();
    let file = variant.or_else(|| files().get(&key))?;
    // The wide (2,097,152-view) heap takes the variant built for it, or none.
    if larp_shader::emit::view_heap_limit() == (1 << 21) - 1 {
        return file.wide.as_deref();
    }
    Some(file)
}

/// Reads the folder, once. Called at the start of `larp run` and
/// `translate`, before any program is translated; each stops on the error,
/// which names the folders looked for. With `LARP_RT_POSITION_FETCH=1`, also
/// the 6.10 variants' folder ([`variants`]).
pub fn open() -> Result<(), String> {
    FOLDER
        .get_or_init(|| {
            if switched_off() {
                tracing::info!(
                    "shader replacements: off (LARP_SHADER_REPLACE=0), every shader is the translation's"
                );
                return Ok(HashMap::new());
            }
            folder().and_then(|dir| read(&dir))
        })
        .as_ref()
        .map(|files| {
            let reads = |f: &File| reads_positions(f) || f.wide.as_deref().is_some_and(reads_positions);
            POSITIONS_READ.store(files.values().any(reads), Relaxed);
        })
        .map_err(Clone::clone)?;
    if crate::posfetch::asked() {
        VARIANTS.get_or_init(variants);
    }
    Ok(())
}

/// The 6.10 variants' folder: the folder's name with `-610` (the build's
/// `target\shader-replace-610`, from `LARP_SHADERS_610_DIR`).
fn variants_folder(dir: &Path) -> PathBuf {
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dir.with_file_name(format!("{name}-610"))
}

/// The 6.10 variants, and whether every replacement that reads the copies of positions has
/// one (`crate::posfetch::set_covered`: only then are the copies left out).
fn variants() -> HashMap<(String, &'static str), File> {
    let found = folder().map(|d| variants_folder(&d)).and_then(|d| read(&d));
    let variants = found.unwrap_or_else(|why| {
        tracing::warn!("shader replacements: no 6.10 variants for position fetch ({why}); build with LARP_SHADERS_610_DIR");
        HashMap::new()
    });
    let mut missing: Vec<&str> =
        files().iter().filter(|(k, f)| reads_positions(f) && !variants.contains_key(*k)).map(|(k, _)| k.0.as_str()).collect();
    missing.sort_unstable();
    crate::posfetch::set_covered(missing.is_empty());
    tracing::info!(
        variants = variants.len(),
        missing = ?missing,
        "shader replacements: 6.10 variants for position fetch (LARP_RT_POSITION_FETCH=1); with any that reads the copies of \
         positions missing, the copies are kept"
    );
    variants
}

/// `LARP_SHADER_REPLACE=0` (or `off`): no replacement is read and every
/// shader is the translation's, to tell a fault that goes with a
/// replacement from one that does not without moving the folder.
fn switched_off() -> bool {
    std::env::var("LARP_SHADER_REPLACE").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "none"))
}

/// The usable files, read by [`open`] at the start.
fn files() -> &'static HashMap<(String, &'static str), File> {
    FOLDER.get().and_then(|f| f.as_ref().ok()).expect("shader_replace::open succeeded at the start")
}

/// Active replacements that cannot be used with the wide descriptor heap
/// (the 6.10 variants counted too while position fetch is on).
pub(super) fn missing_wide_variants() -> usize {
    let missing = |files: &HashMap<(String, &'static str), File>| files.values().filter(|f| f.wide.is_none()).count();
    let folder = FOLDER.get().and_then(|folder| folder.as_ref().ok()).map_or(0, missing);
    folder + if crate::posfetch::on() { VARIANTS.get().map_or(0, missing) } else { 0 }
}

/// The replacements' folder: `LARP_SHADER_REPLACE` when set (and not
/// [`switched_off`]), else the
/// first that exists of `<executable's folder>\shader-replace` and
/// `<executable's folder>\..\..\shader-replace`.
fn folder() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("LARP_SHADER_REPLACE") {
        return Ok(PathBuf::from(dir));
    }
    let exe = std::env::current_exe()
        .map_err(|e| format!("no replacement shaders: the executable's folder is not known ({e})"))?;
    let at = exe.parent().unwrap_or(Path::new("."));
    let looked: Vec<PathBuf> =
        [Some(at), at.parent().and_then(Path::parent)].into_iter().flatten().map(|d| d.join("shader-replace")).collect();
    let taken = looked.iter().find(|d| d.is_dir()).cloned().ok_or_else(|| {
        let looked: Vec<String> = looked.iter().map(|d| d.display().to_string()).collect();
        format!(
            "no replacement shaders: none of these folders exists: {} (LARP_SHADER_REPLACE=<folder> names another)",
            looked.join(", ")
        )
    })?;
    // Another set that exists and lost to it (a package's shadowing a newer one was invisible;
    // LarpCity #2918, via larp-frontier).
    let others: Vec<String> = looked.iter().filter(|d| **d != taken && d.is_dir()).map(|d| d.display().to_string()).collect();
    if !others.is_empty() {
        tracing::info!(taken = %taken.display(), others = %others.join(", "), "shader replacements: other sets exist and are not the one taken");
    }
    Ok(taken)
}

fn read(dir: &Path) -> Result<HashMap<(String, &'static str), File>, String> {
    let mut files = HashMap::new();
    let mut refused = 0u64;
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("the replacement shaders' folder {} cannot be read: {e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    paths.sort();
    let (declarations, paths): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| p.extension().is_some_and(|e| e == "views"));
    let (interfaces, paths): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| p.extension().is_some_and(|e| e == "interface"));
    let (directs, paths): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| p.extension().is_some_and(|e| e == "direct"));
    // `<hash>.<stage>.hdr.dxil`: the HDR tone mapping's replacement of the
    // program (`crate::tonemap`), in place of its plain one where tone
    // mapping is on for the run, else not read at all (sorted after the
    // plain one: it takes its place).
    let tonemap = crate::tonemap::wanted();
    // `<hash>.<stage>.atlas.dxil`: the replacement with the ray-traced local shadows' atlas in the
    // layout `LARP_SHADOW_ATLAS_LAYOUT=1` gives every writer of it (`larp_shader` `by_hash`), in
    // place of the plain one where the switch is on, else not read (sorted before the plain one,
    // which then leaves it in place).
    let atlas = larp_shader::emit::shadow_atlas_layout();
    // `<hash>.<stage>.novig.dxil`: the replacement without the game's vignette, in place of the plain
    // one where Vignette is Off (`LARP_NO_VIGNETTE=1`) and tone mapping is not (the HDR replacement
    // has its own vignette strength); sorted after the plain one, it takes its place. Without it a
    // replaced composite kept the vignette: the switch only edits translations.
    let novig = no_vignette_variant(std::env::var("LARP_NO_VIGNETTE").ok().as_deref(), tonemap);
    // On by default since 1.3 RC3 (#257: a tester's game drew the PQ output with the rebuilt program, so
    // without it no tone mapper engaged); `LARP_HDR_PQ_REBUILD=0` leaves the copy out.
    let pq_rebuild = !std::env::var("LARP_HDR_PQ_REBUILD").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false"));
    // `<hash>.<stage>.vodka.dxil`: VODKA's own replacements (`LARP_VODKA_SHADERS`, on by default
    // as in dilih-stable 1.4.1, `=0` turns it off and the files are not read at all). Sorted after
    // the program's other files; unlike 1.4.1, a `.vodka` file only stands where the folder has no
    // replacement of ours for the program ([`vodka_takes_place`]): ours were checked against the
    // translation in this fork (2dc364df, 940c2635).
    let vodka = vodka_on(std::env::var_os("LARP_VODKA_SHADERS").as_deref());
    let mut vodka_kept_ours = 0u64;
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let hdr = name.ends_with(".hdr.dxil");
        if hdr && !tonemap {
            continue;
        }
        if !rebuilt_pq_taken(name, pq_rebuild) {
            tracing::info!(
                file = %path.display(),
                "shader replacement: the rebuilt PQ output's HDR tone mapping left out (LARP_HDR_PQ_REBUILD=0)"
            );
            continue;
        }
        if hdr && REBUILT_PQ_OUTPUT.iter().any(|h| name.starts_with(h)) {
            tracing::info!(
                file = %path.display(),
                "shader replacement: the rebuilt PQ output's HDR tone mapping taken: the game's highlight shoulder is skipped after RenoDRT (LARP_HDR_PQ_REBUILD, on by default)"
            );
        }
        let variant = name.ends_with(".atlas.dxil");
        if variant && !atlas {
            continue;
        }
        let unvignetted = name.ends_with(".novig.dxil");
        if unvignetted && !novig {
            continue;
        }
        let from_vodka = name.ends_with(".vodka.dxil");
        if from_vodka && !vodka {
            continue;
        }
        match load(&path) {
            Ok((key, file)) => {
                if from_vodka {
                    if !vodka_takes_place(files.contains_key(&key)) {
                        vodka_kept_ours += 1;
                        tracing::info!(file = %path.display(), "shader replacement: VODKA's left out, ours for the program kept (LARP_VODKA_SHADERS)");
                        continue;
                    }
                    tracing::info!(file = %path.display(), "shader replacement: VODKA's (LARP_VODKA_SHADERS, on by default (=0 turns it off), skuza-oss/vodka via dilih-stable 1.4.1)");
                }
                if hdr {
                    tracing::info!(file = %path.display(), "shader replacement: the HDR tone mapping's (crate::tonemap)");
                }
                if variant {
                    tracing::info!(file = %path.display(), "shader replacement: the shadow atlas layout's (LARP_SHADOW_ATLAS_LAYOUT=1)");
                }
                if unvignetted {
                    tracing::info!(file = %path.display(), "shader replacement: Vignette Off's (LARP_NO_VIGNETTE=1)");
                }
                if variant || unvignetted || from_vodka || !(atlas && files.contains_key(&key)) {
                    files.insert(key, file);
                }
            }
            Err(why) => {
                refused += 1;
                tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
            }
        }
    }
    if vodka_kept_ours > 0 {
        tracing::info!(kept = vodka_kept_ours, "shader replacements: VODKA's files left out where ours replace the program (LARP_VODKA_SHADERS)");
    }
    for path in declarations {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let declared = key(name, ".views").ok_or_else(|| {
            "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.views".to_owned()
        });
        let declared = declared.and_then(|(hash, stage, _)| {
            let key = (hash, stage);
            if !files.contains_key(&key) {
                return Err(format!(
                    "a declaration of structure views with no usable {}.{}.dxil beside it",
                    key.0, key.1
                ));
            }
            let views = views(&path);
            match views {
                Ok((views, heap)) => {
                    let file = files.get_mut(&key).expect("checked above");
                    file.views = views;
                    file.heap = heap;
                    Ok(())
                }
                Err(why) => {
                    // The container was written to trace these views: without them it is not used.
                    let name = files.remove(&key).map(|f| f.path.display().to_string()).unwrap_or_default();
                    Err(format!("{why}; the replacement {name} beside it is not used"))
                }
            }
        });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
        }
    }
    for path in interfaces {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let declared = key(name, ".interface")
            .ok_or_else(|| "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.interface".to_owned())
            .and_then(|(hash, stage, _)| {
                let key = (hash, stage);
                if !files.contains_key(&key) {
                    return Err(format!("an interface with no usable {}.{}.dxil beside it", key.0, key.1));
                }
                let interface = read_interface(&path)?;
                files.get_mut(&key).expect("checked above").interface = Some(interface);
                Ok(())
            });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement interface refused: {why}");
        }
    }
    for path in directs {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let declared = key(name, ".direct")
            .ok_or_else(|| "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.direct".to_owned())
            .and_then(|(hash, stage, _)| {
                let key = (hash, stage);
                if !files.contains_key(&key) {
                    return Err(format!(
                        "a statement of constant views with no usable {}.{}.dxil beside it",
                        key.0, key.1
                    ));
                }
                let text = std::fs::read_to_string(&path).map_err(|e| format!("unreadable: {e}"))?;
                let lines = direct_text_lines(&text);
                if lines.is_empty() {
                    return Err("it states no constant view".to_owned());
                }
                files.get_mut(&key).expect("checked above").direct = Some(lines);
                Ok(())
            });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
        }
    }
    // A wide variant inherits the portable file's interface and structure views.
    // Only installed replacements qualify, so removing one also removes its variant.
    for file in files.values_mut() {
        let path = dir.join("heap-2097152").join(file.path.file_name().expect("loaded from the folder"));
        if path.is_file() {
            match load(&path) {
                Ok((_, mut wide)) => {
                    wide.views.clone_from(&file.views);
                    wide.interface.clone_from(&file.interface);
                    wide.direct.clone_from(&file.direct);
                    wide.heap = file.heap;
                    file.wide = Some(Box::new(wide));
                }
                Err(why) => {
                    refused += 1;
                    tracing::warn!(file = %path.display(), "wide shader replacement refused: {why}");
                }
            }
        }
    }
    REFUSED.fetch_add(refused, Relaxed);
    tracing::info!(
        folder = %dir.display(),
        usable = files.len(),
        with_structure_views = files.values().filter(|f| !f.views.is_empty()).count(),
        with_interface = files.values().filter(|f| f.interface.is_some()).count(),
        refused,
        "shader replacements: folder read"
    );
    Ok(files)
}

/// The (hash, stage name, stage) a file of the folder is for, by its name:
/// `<16 lower-case hex digits>.<stage><suffix>`.
fn key(name: &str, suffix: &str) -> Option<(String, &'static str, ShaderKind)> {
    name.strip_suffix(suffix)
        .and_then(|stem| stem.split_once('.'))
        .filter(|(hash, _)| hash.len() == 16 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .and_then(|(hash, stage)| STAGES.iter().find(|s| s.0 == stage).map(|s| (hash.to_owned(), s.0, s.1)))
}

/// The structure views a `.views` file declares: one per line, `<k> <root
/// parameter> <dword>` (decimal; `#` begins a comment), `k` below
/// `RTAS_VIEWS` and each at most once, the dword a multiple of 8 (a view
/// descriptor is 32 bytes), optionally followed by the word `positions`
/// ([`View`]); and a line `heap` for a replacement that also picks
/// structures from the view heap. Whether it has that line.
fn views(path: &Path) -> Result<(Vec<View>, bool), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    let mut views: Vec<View> = Vec::new();
    let mut heap = false;
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if line == "heap" {
            heap = true;
            continue;
        }
        let bad =
            |what: &str| format!("line {}: {what} (a line is `<k> <root parameter> <dword>` [positions])", n + 1);
        let mut words: Vec<&str> = line.split_whitespace().collect();
        let positions = words.len() == 4 && words[3] == "positions";
        if positions {
            words.pop();
        }
        let words: Vec<u32> = words
            .into_iter()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| bad("not three decimal numbers"))?;
        let &[k, slot, dword] = words.as_slice() else {
            return Err(bad("not three numbers"));
        };
        if k >= u32::from(RTAS_VIEWS) {
            return Err(bad(&format!("structure view {k}: there are {RTAS_VIEWS} (t{SLOT_RTAS}..)")));
        }
        let slot = u8::try_from(slot).map_err(|_| bad(&format!("root parameter {slot}")))?;
        if dword % 8 != 0 {
            return Err(bad(&format!("dword {dword} is not the start of a descriptor (a multiple of 8)")));
        }
        if views.iter().any(|v| u32::from(v.k) == k) {
            return Err(bad(&format!("structure view {k} declared twice")));
        }
        views.push(View { k: k as u8, slot, dword, positions });
    }
    if views.is_empty() {
        return Err("it declares no structure view".to_owned());
    }
    Ok((views, heap))
}

/// What an `.interface` file declares ([`Interface`]).
fn read_interface(path: &Path) -> Result<Interface, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    let mut f = Interface::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let bad = |what: &str| format!("line {}: {what}", n + 1);
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["user", index, "group-base"] => {
                let index = index.parse().map_err(|_| bad("not a decimal user-data dword"))?;
                if f.group_base.replace(index).is_some() {
                    return Err(bad("the group base declared twice"));
                }
            }
            ["strides"] => f.strides = true,
            ["sampler", at, w @ ..] if (4..=5).contains(&w.len()) => {
                let at: usize = at.parse().map_err(|_| bad("not a decimal sampler number"))?;
                if at != f.samplers.len() {
                    return Err(bad(&format!("sampler {at} where s{} comes next", f.samplers.len())));
                }
                let compare = match w.get(4) {
                    None => false,
                    Some(&"compare") => true,
                    Some(_) => return Err(bad("the word after the sampler's four is not `compare`")),
                };
                let mut words = [0u32; 4];
                for (k, word) in w[..4].iter().enumerate() {
                    words[k] = u32::from_str_radix(word.trim_start_matches("0x"), 16)
                        .map_err(|_| bad("a sampler word that is not hex"))?;
                }
                f.samplers.push((words, compare));
            }
            _ => {
                return Err(bad(
                    "not `user <index> group-base`, `strides` or `sampler <n> <four hex words> [compare]`",
                ));
            }
        }
    }
    Ok(f)
}

/// Whether the `.novig` replacements are read: `LARP_NO_VIGNETTE=1` (Vignette Off; `tint` keeps
/// the radial edge colour, so the plain one) and tone mapping off.
fn no_vignette_variant(value: Option<&str>, tonemap: bool) -> bool {
    !tonemap && value.is_some_and(|v| v.trim() == "1")
}

/// The game's PQ output (`PS_BlitHDRACES`, the HDR10 encode with the game's own highlight shoulder)
/// under the hashes of a rebuild of the program hdr-larp's replacement was written for
/// (`6c948c6e56430fb7.pixel.hdr.hlsl`, the local shaders' `replace-hdr`). larp-frontier's 2026.12.09
/// RC7 found its build drew the PQ output with `76cf21306691cd0c`, the same program built again
/// (checked there against its disassembly: the same table, constants, transfer modes and dither), so
/// the replacement never loaded and the game's shoulder ran after RenoDRT: HDR with a tone mapper
/// looked like the game's default. Its fix ships the same source under the new hash too; here that
/// copy sits in `replace-hdr` beside the first (`76cf21306691cd0c.pixel.hdr.hlsl`), read only where
/// HDR tone mapping is on for the run, as every `.hdr` replacement, and then only with
/// `LARP_HDR_PQ_REBUILD` (on by default since 1.3 RC3: a tester confirmed RenoDRT engages with it, #257; `=0` leaves it out). The
/// log's "shader replaced" line with `76cf21306691cd0c` shows it in use.
const REBUILT_PQ_OUTPUT: [&str; 1] = ["76cf21306691cd0c."];

/// Whether the replacement file `name` is read: anything but a [`REBUILT_PQ_OUTPUT`] HDR
/// replacement, and that only where `LARP_HDR_PQ_REBUILD` is on (`switch`, the default).
/// `LARP_VODKA_SHADERS`' value (on by default, as in dilih-stable 1.4.1; `0` or `off` turns it
/// off).
fn vodka_on(value: Option<&std::ffi::OsStr>) -> bool {
    larp_core::switch::value_on_by_default("LARP_VODKA_SHADERS", value)
}

/// Whether a `.vodka` file read for a program takes its place: only where no file of ours was
/// read for it before (in 1.4.1 it always did). Our 2dc364df and 940c2635 stay ours.
fn vodka_takes_place(ours_read_before: bool) -> bool {
    !ours_read_before
}

/// The (hash, stage name, stage) of a replacement file `<hash>.<stage>[.<variant>].dxil`.
fn file_key(name: &str) -> Option<(String, &'static str, ShaderKind)> {
    [".hdr.dxil", ".atlas.dxil", ".novig.dxil", ".vodka.dxil", ".dxil"].iter().find_map(|v| key(name, v))
}

fn rebuilt_pq_taken(name: &str, switch: bool) -> bool {
    switch || !(name.ends_with(".hdr.dxil") && REBUILT_PQ_OUTPUT.iter().any(|h| name.starts_with(h)))
}

/// A file of the folder: its key (hash, stage) and contents, or why it is
/// refused.
fn load(path: &Path) -> Result<((String, &'static str), File), String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let Some((hash, stage, kind)) = file_key(name) else {
        return Err(
            "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.dxil (or .views, a declaration)".to_owned()
        );
    };
    let mut bytes = std::fs::read(path).map_err(|e| format!("unreadable: {e}"))?;
    let c = Container::parse(&bytes).map_err(|e| format!("its container does not parse ({e})"))?;
    if c.size != bytes.len() {
        return Err(format!("{} bytes, its container {}", bytes.len(), c.size));
    }
    let part = c.part(FourCC::DXIL).ok_or("a container without a DXIL part")?;
    let program = DxilProgram::parse(part.data).map_err(|e| format!("its DXIL part does not parse: {e}"))?;
    if program.kind != kind {
        return Err(format!("a {:?} program, named {stage}", program.kind));
    }
    if c.part(FourCC::RTS0).is_some() {
        return Err("it has a root signature of its own (RTS0); the host's is made from the translation".to_owned());
    }
    let bindings = bindings(&c)?;
    let digest = larp_shader::emit::container_digest(&bytes);
    let digest_set = bytes[4..20] != digest;
    if digest_set {
        bytes[4..20].copy_from_slice(&digest);
    }
    let file = File {
        path: path.to_owned(),
        bytes,
        digest_set,
        bindings,
        views: Vec::new(),
        heap: false,
        interface: None,
        direct: None,
        wide: None,
    };
    Ok(((hash, stage), file))
}

/// The resources a container binds by register (`PSV0`: the runtime
/// info's size and the info, the resource count, the record size, the
/// records, each starting type, space, lower and upper register, from
/// version 1 (24-byte records) then the resource kind and flags).
fn bindings(c: &Container) -> Result<Vec<Binding>, String> {
    let psv = c.part(FourCC::PSV0).ok_or("no PSV0 part: its bindings cannot be checked")?.data;
    let word = |at: usize| {
        psv.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
            .ok_or_else(|| "a PSV0 part cut short".to_owned())
    };
    let info = word(0)? as usize;
    let count = word(4 + info)? as usize;
    if count == 0 {
        return Ok(Vec::new());
    }
    let stride = word(8 + info)? as usize;
    if stride < 16 {
        return Err(format!("PSV0 resource records of {stride} bytes"));
    }
    (0..count)
        .map(|i| {
            let at = 12 + info + i * stride;
            Ok(Binding {
                kind: word(at)?,
                space: word(at + 4)?,
                lower: word(at + 8)?,
                upper: word(at + 12)?,
                structure: stride >= 24 && word(at + 16)? == KIND_STRUCTURE,
            })
        })
        .collect()
}

/// Whether the host's root signature declares register `register` of
/// binding `b`'s kind for a stage translated as `host`
/// (`pipeline::host::HostPipeline::new`): user data as root constants at
/// `b0 space0`, root views at `b/t/u<root parameter> space1` (SRVs and UAVs
/// are raw views or, the layer's own, root descriptors), immediate samplers
/// at `s<n> space0`. A structure binds only at a host structure's slot
/// (`t<SLOT_RTAS + k>`), and nothing else does.
fn declared(host: &HostShader, b: &Binding, register: u32) -> bool {
    let root = |slots: &[u8]| b.space == ROOT_CBV_SPACE && u8::try_from(register).is_ok_and(|r| slots.contains(&r));
    // The layer's constants (`crate::tonemap`): a root parameter the host
    // pipeline adds for a replacement that binds them.
    if layer_constants_binding(b) {
        return register == crate::tonemap::LAYER_CONSTANTS_REGISTER;
    }
    match b.kind {
        2 => {
            (b.space == USER_DATA_SPACE && register == 0 && host.user_data_dwords() > 0) || root(&host.root_cbvs)
        }
        4 => root(&host.root_srvs) && u8::try_from(register).is_ok_and(is_rtas_slot) == b.structure,
        7 => root(&host.root_uavs),
        1 => b.space == SAMPLER_SPACE && (register as usize) < host.static_samplers.len(),
        _ => false,
    }
}

/// The input signature's elements (`ISG1`) a container names: semantic
/// name, index, system value and register, sorted; `None` without one.
fn inputs(bytes: &[u8]) -> Option<Vec<(String, u32, u32, u32)>> {
    let c = Container::parse(bytes).ok()?;
    let part = c.part(FourCC::ISG1)?.data;
    let word = |at: usize| part.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let (count, first) = (word(0)? as usize, word(4)? as usize);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let at = first + i * 32;
        let name_at = word(at + 4)? as usize;
        let name: String = part.get(name_at..)?.iter().take_while(|&&b| b != 0).map(|&b| char::from(b)).collect();
        // (stream at +0; index +8, system value +12, register +20)
        out.push((name.to_ascii_uppercase(), word(at + 8)?, word(at + 12)?, word(at + 20)?));
    }
    out.sort();
    Some(out)
}

/// Why a replacement's inputs are not the translation's (`translation`,
/// `replacement`: their containers), if they are not.
fn inputs_differ(translation: &[u8], replacement: &[u8]) -> Option<String> {
    let (Some(t), Some(r)) = (inputs(translation), inputs(replacement)) else {
        return None;
    };
    // The replacement may read fewer of them; each it names must be one of the translation's.
    // By semantic and index: where a subset packs, its registers may differ.
    let missing: Vec<String> = r
        .iter()
        .filter(|e| !t.iter().any(|f| (&f.0, f.1) == (&e.0, e.1)))
        .map(|e| format!("{}{} v{}", e.0, e.1, e.3))
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "it reads {} that the translation does not have (the translation's: {})",
            missing.join(", "),
            t.iter().map(|e| format!("{}{} v{}", e.0, e.1, e.3)).collect::<Vec<_>>().join(", ")
        )
    })
}

/// Whether `b` is the layer's constants (`b13 space50`, [`crate::tonemap`]).
fn layer_constants_binding(b: &Binding) -> bool {
    b.kind == 2 && b.space == crate::tonemap::LAYER_CONSTANTS_SPACE
}

/// The programs whose replacement in use binds the layer's constants, by hash.
static LAYER: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Whether the replacement in use for program `hash` binds the layer's
/// constants (`crate::tonemap`): its pipelines get the root parameter.
pub fn layer_constants(hash: &str) -> bool {
    LAYER.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|h| h == hash)
}

/// The lines that state a translation's interface with its tables' constants read through root
/// views of their own: one per user-data dword (`user <dword> <root parameter> <type> <dword in
/// it>`) and one per constant view (`constants <register> <table's root parameter> <entry> <end>`,
/// [`larp_shader::emit::DirectConstant`]). A `.direct` file holds them (`#` begins a comment).
fn direct_lines(host: &HostShader) -> Vec<String> {
    let mut user: Vec<&UserData> = host.user_data.iter().collect();
    user.sort_by_key(|u| u.index);
    let user = user.into_iter().map(|u| format!("user {} {} {:?} {}", u.index, u.slot, u.root, u.dword));
    let views =
        host.direct_constants.iter().map(|d| format!("constants {} {} {} {}", d.slot, d.table, d.entry, d.end));
    user.chain(views).collect()
}

/// A `.direct` file's lines, as [`direct_lines`] writes them: comments and blank lines left out,
/// words one space apart.
fn direct_text_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect()
}

/// Whether the replacement for program `hash` of `stage` keeps the translation's own constant
/// views (it has a `.direct` file): the layer then does not give it the translation through the
/// lists.
pub fn keeps_direct(hash: &str, stage: &str) -> bool {
    file(hash, stage).is_some_and(|f| f.direct.is_some())
}

/// What the host declares for a stage translated as `host`, for the log.
fn interface(host: &HostShader) -> String {
    let slots = |s: &[u8]| s.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
    let user = host
        .user_data
        .iter()
        .map(|u| format!("{}:{}/{:?}/{}", u.index, u.slot, u.root, u.dword))
        .collect::<Vec<_>>()
        .join(" ");
    let (structures, raw): (Vec<u8>, Vec<u8>) = host.root_srvs.iter().partition(|&&s| is_rtas_slot(s));
    format!(
        "user data b0 space0 {} dwords [dword:root parameter/type/dword {user}]; root CBVs b space1 [{}]; raw SRVs t \
         space1 [{}]; structures t space1 [{}]; raw UAVs u space1 [{}]; immediate samplers s0..s{} space0",
        host.user_data_dwords(),
        slots(&host.root_cbvs),
        slots(&raw),
        slots(&structures),
        slots(&host.root_uavs),
        host.static_samplers.len() as i64 - 1,
    )
}

/// The declared structure views, for the log: `t<slot>=<root parameter>/<dword>`, and
/// `+positions` for one declared with them.
fn views_text(views: &[View]) -> String {
    if views.is_empty() {
        return "none declared".to_owned();
    }
    let positions = |v: &View| {
        if v.positions {
            format!("+positions(u{},u{})", crate::rt::SLOT_INSTANCES + v.k, crate::rt::SLOT_POOL)
        } else {
            String::new()
        }
    };
    views
        .iter()
        .map(|v| format!("t{}={}/{}{}", SLOT_RTAS + v.k, v.slot, v.dword, positions(v)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a container binds the positions' pool (`u<SLOT_POOL> space1`).
fn reads_positions(file: &File) -> bool {
    file.bindings.iter().any(|b| {
        b.kind == 7 && b.space == ROOT_CBV_SPACE && (b.lower..=b.upper).contains(&u32::from(crate::rt::SLOT_POOL))
    })
}

/// vkd3d-proton's hash of a shader (`vkd3d_shader_hash`, FNV-1 over the
/// bytes): the name of its dumps (`VKD3D_SHADER_DUMP_PATH`).
fn fnv1(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| h.wrapping_mul(0x0000_0100_0000_01b3) ^ u64::from(b))
}

/// `host` with the structure views `views` declared as the translation of a
/// substituted walk declares them (`emit::sites`): root SRV `SLOT_RTAS + k`,
/// and a user-data dword of kind `USER_RTAS + k` naming the view's table and
/// dword, at the first dword after the translation's last (so the root
/// constants, `user_data_dwords`, cover it). A view the translation already
/// declares must be declared at the same place; why not otherwise.
fn with_views(host: &HostShader, views: &[View]) -> Result<HostShader, String> {
    let mut with = host.clone();
    for v in views {
        let root = RootType::Other(USER_RTAS + u32::from(v.k));
        if let Some(u) = host.user_data.iter().find(|u| u.root == root) {
            if (u.slot, u.dword) != (v.slot, v.dword) {
                return Err(format!(
                    "it declares structure view {} at root parameter {} dword {}, the translation at root parameter {} \
                     dword {}",
                    v.k, v.slot, v.dword, u.slot, u.dword
                ));
            }
        } else {
            let index = with.user_data.iter().map(|u| u.index + 1).max().unwrap_or(0);
            with.user_data.push(UserData { index, slot: v.slot, root, dword: v.dword });
        }
        let slot = SLOT_RTAS + v.k;
        if !with.root_srvs.contains(&slot) {
            with.root_srvs.push(slot);
        }
        if v.positions {
            for slot in [crate::rt::SLOT_INSTANCES + v.k, crate::rt::SLOT_POOL, SLOT_RT_COUNTS] {
                if !with.root_uavs.contains(&slot) {
                    with.root_uavs.push(slot);
                }
            }
        }
    }
    Ok(with)
}

/// NVIDIA's version (`61664` for 616.64) of the user-mode driver version DXGI gives
/// (`a.b.1c.dddd`, e.g. 32.0.16.1664): the last digit of `c` and `d`.
pub(crate) fn nvidia_version(umd: u64) -> u32 {
    let (c, d) = ((umd >> 16) & 0xffff, umd & 0xffff);
    ((c % 10) * 10_000 + d) as u32
}

/// Whether the replacement of `CS_ShadowRenderTiledCascades` is left out: by default on every card
/// (`LARP_NVIDIA_SHADOW_REPLACE=1` keeps it), so the translated program runs, as DILIH ran it (it had
/// no replacements; 01c550ed6, 8f0a0c248: the tiled shadows and hair masks exact on 32-lane waves).
/// With the replacement, soft shadows and RT local shadows above Low left 16 x 16 tile blocks
/// (#180), whose edges first show in this program's output; on Low the hair has no shadow and is
/// bleached in sun. 616.x drivers also run out of memory compiling it (gamingwithhomie/larp #249).
fn shadow_replacement_left_out(force: Option<&str>) -> bool {
    force.map(str::trim) != Some("1")
}

/// Puts the replacement for program `hash` of `stage`, if the folder has a
/// usable one, in place of `host`'s code, with the structure views it
/// declares added to the interface. The file's path when it did.
pub fn apply(hash: &str, stage: &str, host: &mut HostShader) -> Option<&'static Path> {
    if hash == "191ecaed66eea3b1" && stage == "compute" {
        let version = crate::host::host().and_then(|h| h.nvidia_driver_version());
        let force = std::env::var("LARP_NVIDIA_SHADOW_REPLACE").ok();
        if shadow_replacement_left_out(force.as_deref()) {
            tracing::info!(
                hash,
                driver = ?version,
                "shader replacement left out: the translation runs (16 x 16 shadow blocks above Low soft and local \
                 shadows with the replacement, #180; LARP_NVIDIA_SHADOW_REPLACE=1 with LARP_DEV=1 keeps it)"
            );
            return None;
        }
    }
    let file = file(hash, stage)?;
    // Made for the translation with its own constant views: only for that one.
    if let Some(stated) = &file.direct {
        let lines = direct_lines(host);
        let why = if host.direct_constants.is_empty() {
            Some(
                "it is made for the translation's own constant views (its .direct file), and this translation reads \
                 them through the lists"
                    .to_owned(),
            )
        } else if *stated != lines {
            Some(format!(
                "its .direct file states another interface than the translation's (the translation's: {})",
                lines.join("; ")
            ))
        } else {
            None
        };
        if let Some(why) = why {
            REFUSED.fetch_add(1, Relaxed);
            tracing::warn!(
                hash,
                stage,
                file = %file.path.display(),
                "shader replacement refused: {why}; the translation is used"
            );
            return None;
        }
    }
    let mut with = match with_views(host, &file.views) {
        Ok(with) => with,
        Err(why) => {
            REFUSED.fetch_add(1, Relaxed);
            tracing::warn!(
                hash,
                stage,
                file = %file.path.display(),
                "shader replacement refused: {why}; the translation is used"
            );
            return None;
        }
    };
    // Translated pure-table shaders decode raw-view shifts from `t252` bits
    // 28..29 and omit `SLOT_SHIFTS` (`t253`) from `root_srvs`. Replacement
    // HLSL shaders receive stripped `t252` words and still read `t253`, which
    // the host always keeps populated.
    if !with.root_srvs.contains(&SLOT_SHIFTS)
        && file.bindings.iter().any(|b| {
            b.kind == 4
                && !b.structure
                && b.space == ROOT_CBV_SPACE
                && b.lower <= u32::from(SLOT_SHIFTS)
                && u32::from(SLOT_SHIFTS) <= b.upper
        })
    {
        with.root_srvs.push(SLOT_SHIFTS);
    }
    let undeclared = file.bindings.iter().find(|b| {
        let unbounded = b.upper < b.lower || b.upper - b.lower >= 256;
        unbounded || (b.lower..=b.upper).any(|r| !declared(&with, b, r))
    });
    if let Some(b) = undeclared {
        REFUSED.fetch_add(1, Relaxed);
        tracing::warn!(
            hash,
            stage,
            file = %file.path.display(),
            "shader replacement refused: it binds {b}, which the host does not declare for this program (it \
             declares: {}); the translation is used",
            interface(&with)
        );
        return None;
    }
    // A pixel program's inputs are the vertex program's outputs: a
    // replacement that names them otherwise makes no pipeline.
    if stage == "pixel"
        && let Some(why) = inputs_differ(&with.dxil, &file.bytes)
    {
        REFUSED.fetch_add(1, Relaxed);
        tracing::warn!(
            hash,
            stage,
            file = %file.path.display(),
            "shader replacement refused: its inputs are not the translation's ({why}); the translation is used"
        );
        return None;
    }
    *host = with;
    host.dxil = file.bytes.clone();
    // The replacement's own code says how it reads its views: no place is
    // shown an unsigned twin for it (`crate::halves`).
    host.half_views.clear();
    host.half_accesses = 0;
    // And it takes every entry of its tables as a view's slot alone: none
    // is named by its bytes' place for it
    // (`larp_shader::emit::BYTES_IN_HEAP`).
    host.slot_views = host
        .user_data
        .iter()
        .filter(|u| u.root == RootType::Table)
        .map(|u| (u.slot, larp_shader::emit::EVERY_ENTRY))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    // (nor are the translation's meetings its)
    host.lds_meetings = [0; 2];
    REPLACED.fetch_add(1, Relaxed);
    let layer = file.bindings.iter().any(layer_constants_binding);
    if layer {
        let mut list = LAYER.lock().unwrap_or_else(|e| e.into_inner());
        if !list.iter().any(|h| h == hash) {
            list.push(hash.to_owned());
        }
    }
    if file.heap {
        let mut heap = HEAP.lock().unwrap_or_else(|e| e.into_inner());
        if !heap.iter().any(|h| h == hash) {
            heap.push(hash.to_owned());
        }
    }
    // The translation's own constant views, as a `.direct` file states them (none: through the lists).
    let own_constant_views = if host.direct_constants.is_empty() { String::new() } else { direct_lines(host).join("; ") };
    tracing::info!(
        hash,
        stage,
        file = %file.path.display(),
        size = file.bytes.len(),
        blake3 = %&blake3::hash(&file.bytes).to_hex()[..16],
        vkd3d_hash = format_args!("{:016x}", fnv1(&file.bytes)),
        digest = if file.digest_set { "set (the file's did not match)" } else { "kept" },
        structure_views = %views_text(&file.views),
        heap_structures = file.heap,
        layer_constants = layer,
        positions = if reads_positions(file) { "read" } else { "not read" },
        direct = file.direct.is_some(),
        own_constant_views = %own_constant_views,
        interface = %interface(host),
        "shader replaced"
    );
    Some(&file.path)
}

/// Program `hash` of `stage` does not translate: said if the folder has a
/// replacement for it, which then is not used.
pub fn untranslated(hash: &str, stage: &str) {
    let Some(file) = file(hash, stage) else {
        return;
    };
    if file.interface.is_some() {
        // Its interface from the layout was refused: said there.
        return;
    }
    UNTRANSLATED.fetch_add(1, Relaxed);
    tracing::warn!(
        hash,
        stage,
        file = %file.path.display(),
        "shader replacement not used: the program does not translate, and its binding interface comes from the \
         translation"
    );
}

/// For program `hash` of `stage`, which does not translate, the interface
/// its replacement's `.interface` file asks for, if the folder has both: what
/// [`apply`] then puts the replacement in. Made from the console layout
/// `native`, as the translation binds the same parameters:
/// - user data for each `Constants` and `Table` parameter: dword `d` of the
///   parameter at index `user_data + d` (a parameter's ranges share it);
/// - the table lists `t<SLOT_TABLES>` when a table holds views;
/// - root descriptors (`Descriptor` parameters) as root views `b`, `t` or
///   `u<root parameter> space1` by the kind the used-resource list gives (a
///   root UAV gets no bias dword: the replacement reads it from its start);
/// - what the file adds ([`Interface`]).
///
/// A program with a spilled user-data table is refused (its parameters'
/// dwords are not where the layout says), as is a layout parameter of another
/// kind.
pub fn without_translation(hash: &str, stage: &str, native: &NativeProgram) -> Option<HostShader> {
    let file = file(hash, stage)?;
    let f = file.interface.as_ref()?;
    let refuse = |why: String| {
        REFUSED.fetch_add(1, Relaxed);
        tracing::warn!(hash, stage, file = %file.path.display(), "shader replacement refused: {why}");
        None
    };
    if larp_shader::spill::is_spilled(native) {
        return refuse("the program does not translate and has a spilled user-data table".to_owned());
    }
    let mut host = HostShader {
        stage: native.stage,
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
    };
    for p in &native.layout {
        match p.root {
            RootType::Constants | RootType::Table => {
                for dword in 0..p.sgprs.max(1) {
                    let index = u32::from(p.user_data) + dword;
                    if !host.user_data.iter().any(|u| u.index == index) {
                        host.user_data.push(UserData { index, slot: p.slot, root: p.root, dword });
                    }
                }
            }
            RootType::Descriptor => {
                let kinds: Vec<ResourceType> =
                    native.used.iter().filter(|u| u.slot == p.slot && u.root == p.root).map(|u| u.kind).collect();
                let list = match kinds.first() {
                    Some(ResourceType::Cbv) => &mut host.root_cbvs,
                    Some(ResourceType::Srv) => &mut host.root_srvs,
                    Some(ResourceType::Uav) => &mut host.root_uavs,
                    _ => return refuse(format!("root descriptor parameter {} is read as {kinds:?}", p.slot)),
                };
                if !list.contains(&p.slot) {
                    list.push(p.slot);
                }
            }
            RootType::ImmediateSampler | RootType::ResourceHeap | RootType::SamplerHeap => {}
            RootType::Other(n) => return refuse(format!("a layout parameter of kind {n}")),
        }
    }
    let views_in_tables =
        native.used.iter().any(|u| u.root == RootType::Table && !matches!(u.kind, ResourceType::Sampler));
    if views_in_tables {
        host.root_srvs.push(SLOT_TABLES);
    }
    if f.strides {
        host.root_srvs.push(SLOT_STRIDES);
    }
    // The bytes each raw buffer view of the heap begins early by, as the
    // translation binds them for a program that reads views from tables or
    // the heap.
    if views_in_tables || f.strides {
        host.root_srvs.push(SLOT_SHIFTS);
    }
    if let Some(index) = f.group_base {
        if host.user_data.iter().any(|u| u.index == index) {
            return refuse(format!("user-data dword {index} is the layout's and the group base's"));
        }
        host.user_data.push(UserData { index, slot: 0, root: RootType::Other(USER_GROUP_BASE), dword: 0 });
    }
    for &(words, compare) in &f.samplers {
        let mut s = StaticSampler::from_words(words);
        if compare {
            s.filter |= 0x80;
        }
        host.samplers.push(words);
        host.static_samplers.push(s);
    }
    host.user_data.sort_by_key(|u| u.index);
    WITHOUT.fetch_add(1, Relaxed);
    tracing::debug!(
        hash,
        stage,
        file = %file.path.display(),
        interface = %interface(&host),
        "shader replacement: the program does not translate, the replacement's interface is made from the console \
         layout and its .interface file"
    );
    Some(host)
}

/// Whether the replacement in use for program `hash` picks structures from
/// the view heap (its `.views` file's `heap` line).
pub fn heap_structures(hash: &str) -> bool {
    HEAP.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|h| h == hash)
}

/// Programs replaced, files refused and files for programs that do not
/// translate (and have no interface of their own), since the start.
pub fn counts() -> [u64; 3] {
    [REPLACED.load(Relaxed), REFUSED.load(Relaxed), UNTRANSLATED.load(Relaxed)]
}

/// The diagnostics report's line.
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    let [replaced, refused, untranslated] = counts();
    let without_translation = WITHOUT.load(Relaxed);
    tracing::debug!(
        replaced,
        without_translation,
        refused,
        untranslated,
        "shader replacements since the start: programs replaced, of which without a translation (an interface \
         from the layout), files refused (when the folder was read or at the program's first use), files for \
         programs that do not translate"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vignette_off_reads_the_novig_replacements_without_hdr() {
        assert!(no_vignette_variant(Some("1"), false));
        assert!(no_vignette_variant(Some(" 1 "), false));
        assert!(!no_vignette_variant(Some("1"), true), "HDR: its own vignette strength");
        assert!(!no_vignette_variant(Some("tint"), false), "tint keeps the edge colour: the plain one");
        assert!(!no_vignette_variant(None, false));
        assert!(!no_vignette_variant(Some("0"), false));
    }

    #[test]
    fn the_rebuilt_pq_output_waits_for_its_switch() {
        assert!(!rebuilt_pq_taken("76cf21306691cd0c.pixel.hdr.dxil", false));
        assert!(rebuilt_pq_taken("76cf21306691cd0c.pixel.hdr.dxil", true));
        // The first build's PQ output, the composite and every other file are read as before.
        assert!(rebuilt_pq_taken("6c948c6e56430fb7.pixel.hdr.dxil", false));
        assert!(rebuilt_pq_taken("7c649c422f6208e4.pixel.hdr.dxil", false));
        assert!(rebuilt_pq_taken("76cf21306691cd0c.pixel.dxil", false));
    }

    #[test]
    fn the_variants_folder_is_beside_the_folder() {
        let at = |d: &str| variants_folder(Path::new(d));
        assert_eq!(at(r"C:\larp\target\shader-replace"), Path::new(r"C:\larp\target\shader-replace-610"));
        assert_eq!(at(r"C:\larp\target\shader-replace\"), Path::new(r"C:\larp\target\shader-replace-610"));
    }

    #[test]
    fn the_shadow_replacement_is_left_out_unless_kept() {
        // 616.64 and 617.42: 32.0.16.1664 and 32.0.16.1742 as DXGI gives them
        let umd = |c: u64, d: u64| 32 << 48 | c << 16 | d;
        assert_eq!(nvidia_version(umd(16, 1664)), 61664);
        assert_eq!(nvidia_version(umd(16, 1742)), 61742);
        assert!(shadow_replacement_left_out(None));
        assert!(shadow_replacement_left_out(Some(" 0")));
        assert!(!shadow_replacement_left_out(Some("1")));
        assert!(!shadow_replacement_left_out(Some(" 1 ")));
    }

    #[test]
    fn a_direct_file_reads_as_the_lines_it_states() {
        let text = "# be6ce5d849d51127\n user 4 0 Table 0\n\nconstants  128 0 5 4096 # a view\n";
        assert_eq!(direct_text_lines(text), ["user 4 0 Table 0", "constants 128 0 5 4096"]);
        assert!(direct_text_lines("# nothing\n\n").is_empty());
        let named = key("be6ce5d849d51127.compute.direct", ".direct").map(|(h, s, _)| (h, s));
        assert_eq!(named, Some(("be6ce5d849d51127".to_owned(), "compute")));
    }

    #[test]
    fn an_atlas_variant_names_its_program_and_is_read_before_the_plain_file() {
        let variant = "07c93bfb77fecebb.compute.atlas.dxil";
        assert_eq!(key(variant, ".atlas.dxil").map(|(h, s, _)| (h, s)), Some(("07c93bfb77fecebb".to_owned(), "compute")));
        assert!(key(variant, ".dxil").is_none());
        // `read` relies on the order: a plain file after its variant leaves the variant in place.
        let mut names = [PathBuf::from("07c93bfb77fecebb.compute.dxil"), PathBuf::from(variant)];
        names.sort();
        assert_eq!(names[0], PathBuf::from(variant));
    }

    #[test]
    fn vodka_files_name_their_program_and_only_fill_programs_without_ours() {
        let named = |n: &str| file_key(n).map(|(h, s, _)| (h, s));
        assert_eq!(named("2dc364df5d3278b8.compute.vodka.dxil"), Some(("2dc364df5d3278b8".to_owned(), "compute")));
        // The names the folder had before are named as before.
        assert_eq!(named("43ce3255529b200a.compute.dxil"), Some(("43ce3255529b200a".to_owned(), "compute")));
        assert_eq!(named("7c649c422f6208e4.pixel.hdr.dxil"), Some(("7c649c422f6208e4".to_owned(), "pixel")));
        assert_eq!(named("07c93bfb77fecebb.compute.atlas.dxil"), Some(("07c93bfb77fecebb".to_owned(), "compute")));
        assert_eq!(named("43ce3255529b200a.compute.other.dxil"), None);
        // Sorted after the plain and `.atlas` files of its program, so ours is read first.
        let mut names = [
            PathBuf::from("2dc364df5d3278b8.compute.vodka.dxil"),
            PathBuf::from("2dc364df5d3278b8.compute.dxil"),
            PathBuf::from("2dc364df5d3278b8.compute.atlas.dxil"),
        ];
        names.sort();
        assert_eq!(names[2], PathBuf::from("2dc364df5d3278b8.compute.vodka.dxil"));
        assert!(vodka_takes_place(false));
        assert!(!vodka_takes_place(true));
        // `LARP_VODKA_SHADERS`: on unset and with `1` or `on`, off with `0` or `off`.
        let on = |v: Option<&str>| vodka_on(v.map(std::ffi::OsStr::new));
        assert!(on(None) && on(Some("1")) && on(Some(" 1 ")) && on(Some("on")));
        assert!(!on(Some("0")) && !on(Some(" 0 ")) && !on(Some("off")));
    }
}

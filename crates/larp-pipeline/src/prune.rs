//! Cleaning the cache folder of what no run will use again.
//!
//! What grows there, and why: the translated shaders (`shaders`) are kept
//! per translator key (the translator's sources, the package version and
//! every translator switch, `larp-gpu` `shader_cache`), so every release
//! that changes the translator, and every switch combination a player tries,
//! writes a whole new set of entries; and the compiled pipelines
//! (`pipelines\blobs-*`) are kept per adapter, driver version and D3D12
//! runtime, so every driver update starts a new folder, and inside one
//! folder every translation that changed leaves its old pipelines behind.
//! Nothing deleted any of it before 1.3.
//!
//! The rule, at every start of the game (and the launcher's Clean old
//! cache), for each kind (shader sets, pipeline folders):
//!
//! - The current set is kept: the one this run uses, or for `larp
//!   clean-cache` (no run), and for a kind a run has not opened yet, the one
//!   used last.
//! - Every other set is deleted: other translators, older versions and other
//!   switch combinations, the shaders of the layout before 1.3, pipeline
//!   folders of other drivers, cards or runtimes. (Switching back costs one
//!   translation and compile of what changed, as an update does.)
//! - In the current pipeline folder, an entry no run read in the
//!   [`ORPHAN_DAYS`] days before the run before this one is deleted (the
//!   pipelines of older translations): a run touches the entries it reads
//!   (once a week each, `larp-gpu` `cache_prune`), and this sweep runs only
//!   once a folder has been watched that long.
//! - Temporary files a crash left behind (`.tmp`) older than a day go.
//! - Then, while the whole cache folder is over the size cap
//!   (`LARP_CACHE_MAX_GB`, [`DEFAULT_MAX_GB`]; 0: no cap), the current
//!   pipeline folder's entries go, the least recently read first, but none
//!   read in the last [`TOUCH_DAYS`] days (those are in use: they would only
//!   be compiled again). The current shader set is never trimmed.
//!
//! "Used" is the time of a set's marker file ([`MARKER`]), written when a run
//! opens the set; a set of an older build without one is dated by its own
//! folder and its subfolders. The DirectStorage store (`dstorage`) caps
//! itself (`LARP_DSTORAGE_CACHE_GB`), and nothing else in the cache folder is
//! deleted (the patched program images, the pipeline lists): they count
//! toward the cap only.
//!
//! Only folders under the cache folder that look like larp's own are
//! deleted: `shaders\<16 hex digits>` (with a marker or entry subfolders),
//! the `shaders\<2 hex digits>` entry folders of the layout before 1.3, and
//! `pipelines\blobs` / `pipelines\blobs-*`. Links are never followed.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The marker file in each set's folder: its time is when a run last opened
/// the set; it holds when the set was first marked (unix seconds).
pub const MARKER: &str = ".larp-last-used";
/// A current pipeline folder's entries not read for this long before the
/// previous run go.
pub const ORPHAN_DAYS: u64 = 60;
/// A run touches an entry it reads when the entry's time is older than this.
pub const TOUCH_DAYS: u64 = 7;
/// Temporary files older than this are a crash's leftovers.
pub const TMP_DAYS: u64 = 1;
/// The size cap's default, GB.
pub const DEFAULT_MAX_GB: u64 = 24;

const DAY: Duration = Duration::from_secs(24 * 3600);

/// `LARP_CACHE_PRUNE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `0` (or `off`): the start of a run deletes nothing.
    Off,
    /// `dry`: says what it would delete, deletes nothing.
    Dry,
    /// Unset or anything else: on.
    On,
}

impl Mode {
    pub fn from_env() -> Mode {
        Mode::parse(std::env::var("LARP_CACHE_PRUNE").ok().as_deref())
    }

    fn parse(value: Option<&str>) -> Mode {
        match value.map(str::trim) {
            Some("0" | "off") => Mode::Off,
            Some("dry") => Mode::Dry,
            _ => Mode::On,
        }
    }
}

/// `LARP_CACHE_MAX_GB` in bytes ([`DEFAULT_MAX_GB`] unset or unreadable; `0`:
/// no cap).
pub fn max_bytes_from_env() -> Option<u64> {
    max_bytes(std::env::var("LARP_CACHE_MAX_GB").ok().as_deref())
}

fn max_bytes(value: Option<&str>) -> Option<u64> {
    let gb = value
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|g| g.is_finite() && *g >= 0.0)
        .unwrap_or(DEFAULT_MAX_GB as f64);
    (gb > 0.0).then_some((gb * (1u64 << 30) as f64) as u64)
}

/// A set's use before this run's: when it was last used, and since when its
/// use is recorded (its first marker).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Used {
    pub last: SystemTime,
    pub since: SystemTime,
}

/// Marks the set in `dir` (an existing folder) as used now; its use before
/// (`None`: never marked).
pub fn mark_used(dir: &Path) -> Option<Used> {
    let marker = dir.join(MARKER);
    let before = read_marker(&marker);
    let since = before.map_or_else(SystemTime::now, |u| u.since);
    let secs = since.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let written = std::fs::File::create(&marker).and_then(|mut f| f.write_all(format!("{secs}\n").as_bytes()));
    if let Err(e) = written {
        tracing::debug!(error = %e, path = %marker.display(), "cache: the set's marker was not written");
    }
    before
}

/// Sets the time of the file or folder `path` (a run touches the pipeline
/// entries it reads with it).
pub fn set_time(path: &Path, time: SystemTime) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_WRITE_ATTRIBUTES only (the file stays readable to others), and
        // FILE_FLAG_BACKUP_SEMANTICS for a folder.
        o.access_mode(0x100).custom_flags(0x0200_0000);
    }
    #[cfg(not(windows))]
    o.write(true);
    o.open(path)?.set_modified(time)
}

fn read_marker(marker: &Path) -> Option<Used> {
    let last = std::fs::metadata(marker).ok()?.modified().ok()?;
    let since = std::fs::read_to_string(marker)
        .ok()
        .and_then(|t| t.trim().parse::<u64>().ok())
        .map_or(last, |s| UNIX_EPOCH + Duration::from_secs(s));
    Some(Used { last, since: since.min(last) })
}

/// What [`prune`] goes by.
#[derive(Debug, Clone)]
pub struct Options {
    /// Say, do not delete.
    pub dry: bool,
    /// The whole cache folder's cap, bytes.
    pub max_bytes: Option<u64>,
    /// The sets this run uses, with their use before it ([`mark_used`]).
    pub current: Vec<(PathBuf, Option<Used>)>,
    pub now: SystemTime,
}

/// What [`prune`] did (or, dry, would do).
#[derive(Debug, Default, Clone)]
pub struct Report {
    pub dry: bool,
    /// The cache folder's size before, bytes.
    pub before: u64,
    pub freed: u64,
    /// The sets deleted, by name, with their bytes.
    pub sets: Vec<(String, u64)>,
    /// Single entries deleted: old pipelines and temporary files.
    pub entries: u64,
    /// Of those, pipelines deleted for the cap.
    pub trimmed: u64,
    pub cap: Option<u64>,
    /// Files or folders that would not delete (in use).
    pub failed: u64,
}

impl Report {
    /// The one line a run logs and `larp clean-cache` prints.
    pub fn line(&self) -> String {
        let gb = |b: u64| format!("{:.2} GB", b as f64 / (1u64 << 30) as f64);
        let verb = if self.dry { "would free" } else { "freed" };
        let mut what = Vec::new();
        if !self.sets.is_empty() {
            let names: Vec<String> = self.sets.iter().map(|(n, b)| format!("{n} {}", gb(*b))).collect();
            what.push(format!("{} old set(s): {}", self.sets.len(), names.join(", ")));
        }
        if self.entries > 0 {
            what.push(format!("{} old pipeline or temporary file(s)", self.entries));
        }
        if self.trimmed > 0 {
            what.push(format!("{} of them over the cap", self.trimmed));
        }
        let what = if what.is_empty() { "nothing old".to_owned() } else { what.join("; ") };
        let cap = self.cap.map_or("no cap".to_owned(), |c| format!("cap {}", gb(c)));
        let failed = if self.failed > 0 { format!(", {} in use left", self.failed) } else { String::new() };
        format!(
            "cache: {verb} {} ({what}); {} left ({cap}{failed}; LARP_CACHE_PRUNE=0 off, =dry only says)",
            gb(self.freed),
            gb(self.before.saturating_sub(self.freed))
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Shaders,
    Pipelines,
}

/// One set: its folders (one, or the entry folders of the old shader layout).
#[derive(Debug)]
struct Set {
    kind: Kind,
    name: String,
    dirs: Vec<PathBuf>,
    used: SystemTime,
    current: Option<Option<Used>>,
}

fn is_hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The folders under `dir` (never links), by name.
fn subdirs(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<(String, PathBuf)> = read
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        .collect();
    out.sort();
    out
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::symlink_metadata(path).ok()?.modified().ok()
}

/// A set's last use: its marker, else the newest time of its folders and
/// their subfolders.
fn last_used(dirs: &[PathBuf]) -> SystemTime {
    if let [dir] = dirs
        && let Some(u) = read_marker(&dir.join(MARKER))
    {
        return u.last;
    }
    dirs.iter()
        .flat_map(|d| std::iter::once(d.clone()).chain(subdirs(d).into_iter().map(|(_, p)| p)))
        .filter_map(|d| modified(&d))
        .max()
        .unwrap_or(UNIX_EPOCH)
}

/// Bytes of the files under `dir` (links not followed).
fn size(dir: &Path) -> u64 {
    let Ok(read) = std::fs::read_dir(dir) else { return 0 };
    read.filter_map(Result::ok)
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() && !t.is_symlink() => size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// Whether `dir` holds entry folders (two hex digits) of a content-addressed cache.
fn has_shards(dir: &Path) -> bool {
    subdirs(dir).iter().any(|(n, _)| is_hex(n, 2))
}

fn sets(root: &Path) -> Vec<Set> {
    let mut out = Vec::new();
    let mut legacy = Vec::new();
    for (name, path) in subdirs(&root.join("shaders")) {
        if is_hex(&name, 2) {
            legacy.push(path);
        } else if is_hex(&name, 16) && (path.join(MARKER).is_file() || has_shards(&path)) {
            out.push(Set { kind: Kind::Shaders, name: format!("shaders {name}"), dirs: vec![path], used: UNIX_EPOCH, current: None });
        }
    }
    if !legacy.is_empty() {
        out.push(Set { kind: Kind::Shaders, name: "shaders (before 1.3)".to_owned(), dirs: legacy, used: UNIX_EPOCH, current: None });
    }
    for (name, path) in subdirs(&root.join("pipelines")) {
        if name == "blobs" || name.starts_with("blobs-") {
            let short: String = name.chars().take(48).collect();
            out.push(Set { kind: Kind::Pipelines, name: format!("pipelines {short}"), dirs: vec![path], used: UNIX_EPOCH, current: None });
        }
    }
    for set in &mut out {
        set.used = last_used(&set.dirs);
    }
    out
}

fn same(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

/// Deletes `dir` and what is in it (dry: only counts); bytes it held, and
/// whether any of it stayed.
fn remove_dir(dir: &Path, dry: bool, failed: &mut u64) -> u64 {
    let bytes = size(dir);
    if !dry && std::fs::remove_dir_all(dir).is_err() {
        // In use (a run of another version holds a file): what went went.
        *failed += 1;
        return bytes.saturating_sub(size(dir));
    }
    bytes
}

/// Single files under `dir` older than their limit: the old entries of a
/// current pipeline folder (`orphans_before`) and temporary files.
fn sweep(dir: &Path, orphans_before: Option<SystemTime>, tmp_before: SystemTime, dry: bool, report: &mut Report) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for e in read.filter_map(Result::ok) {
        let Ok(t) = e.file_type() else { continue };
        let path = e.path();
        if t.is_dir() && !t.is_symlink() {
            sweep(&path, orphans_before, tmp_before, dry, report);
            continue;
        }
        if !t.is_file() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name == MARKER {
            continue;
        }
        let Ok(m) = e.metadata() else { continue };
        let Ok(time) = m.modified() else { continue };
        let tmp = name.starts_with(".tmp-") || name.ends_with(".tmp");
        let old = if tmp { time < tmp_before } else { orphans_before.is_some_and(|b| time < b) };
        if !old {
            continue;
        }
        if dry || std::fs::remove_file(&path).is_ok() {
            report.entries += 1;
            report.freed += m.len();
        } else {
            report.failed += 1;
        }
    }
}

/// Cleans the cache folder `root` by the rule above.
pub fn prune(root: &Path, o: &Options) -> Report {
    let mut report = Report { dry: o.dry, cap: o.max_bytes, before: size(root), ..Report::default() };
    let mut all = sets(root);
    for set in &mut all {
        if let [dir] = set.dirs.as_slice()
            && let Some((_, used)) = o.current.iter().find(|(c, _)| same(c, dir))
        {
            set.current = Some(*used);
        }
    }
    // Newest first.
    all.sort_by_key(|s| std::cmp::Reverse(s.used));
    let mut keep: Vec<bool> = vec![false; all.len()];
    for kind in [Kind::Shaders, Kind::Pipelines] {
        let of: Vec<usize> = (0..all.len()).filter(|&i| all[i].kind == kind).collect();
        let mut current: Vec<usize> = of.iter().copied().filter(|&i| all[i].current.is_some()).collect();
        if current.is_empty()
            && let Some(&newest) = of.first()
        {
            // No run says which: the one used last, with its own marker as its use before.
            all[newest].current = Some(read_marker(&all[newest].dirs[0].join(MARKER)));
            current.push(newest);
        }
        for &i in &current {
            keep[i] = true;
        }
    }
    let mut failed = 0;
    for (i, set) in all.iter().enumerate() {
        if !keep[i] {
            let freed: u64 = set.dirs.iter().map(|d| remove_dir(d, o.dry, &mut failed)).sum();
            report.freed += freed;
            report.sets.push((set.name.clone(), freed));
        }
    }
    report.failed += failed;
    // The current sets: old pipelines, temporary files.
    let tmp_before = o.now.checked_sub(DAY * TMP_DAYS as u32).unwrap_or(UNIX_EPOCH);
    for (i, set) in all.iter().enumerate() {
        if !keep[i] || set.current.is_none() {
            continue;
        }
        let orphans_before = match (set.kind, set.current.flatten()) {
            (Kind::Pipelines, Some(used)) => {
                let before = used.last.checked_sub(DAY * ORPHAN_DAYS as u32).unwrap_or(UNIX_EPOCH);
                // Only once the folder's reads were touched over the whole span.
                (used.since <= before).then_some(before)
            }
            _ => None,
        };
        for d in &set.dirs {
            sweep(d, orphans_before, tmp_before, o.dry, &mut report);
        }
    }
    // Over the cap: the current pipeline folders' entries not read for a week, least recently read first.
    if let Some(cap) = o.max_bytes
        && report.before.saturating_sub(report.freed) > cap
    {
        let read_before = o.now.checked_sub(DAY * TOUCH_DAYS as u32).unwrap_or(UNIX_EPOCH);
        let mut entries = Vec::new();
        for (i, set) in all.iter().enumerate() {
            if keep[i] && set.kind == Kind::Pipelines {
                for d in &set.dirs {
                    files_older(d, read_before, &mut entries);
                }
            }
        }
        entries.sort();
        let mut trimmed = 0u64;
        for (_, len, path) in entries {
            if report.before.saturating_sub(report.freed) <= cap {
                break;
            }
            if o.dry || std::fs::remove_file(&path).is_ok() {
                report.freed += len;
                report.entries += 1;
                trimmed += 1;
            } else {
                report.failed += 1;
            }
        }
        report.trimmed = trimmed;
    }
    report
}

/// The files under `dir` (not the marker) last written or read before `before`: time, bytes, path.
fn files_older(dir: &Path, before: SystemTime, out: &mut Vec<(SystemTime, u64, PathBuf)>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for e in read.filter_map(Result::ok) {
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() && !t.is_symlink() {
            files_older(&e.path(), before, out);
        } else if t.is_file()
            && e.file_name() != MARKER
            && let Ok(m) = e.metadata()
            && let Ok(time) = m.modified()
            && time < before
        {
            out.push((time, m.len(), e.path()));
        }
    }
}

#[cfg(test)]
#[path = "prune/tests.rs"]
mod tests;

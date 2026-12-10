//! `LARP_CHUNKS_ATLAS` (with the chunks; on by default since 1.3, `=0` off,
//! `=only` library-less): a second source of what to
//! make ahead beside the learned library, the Atlas. Two tables beside the
//! pipeline blobs, built offline from the player's own copy of the game with
//! the Atlas package's tools (none of them is in this repository):
//!
//! - `atlas-effects.txt`: `e <effect id> <p|s> <key>`, every pipeline key of an
//!   effect's plain (`p`) or skinned (`s`) passes;
//! - `atlas-cells.txt`: `c <cx> <cy> <all ids|-> <plain ids|->`, per 25 m cell
//!   (x, y only: every floor of a building is one cell), the effects of the
//!   objects placed there: `all` both variants (fragments, drawables with
//!   bones), `plain` the plain variant alone (plain drawables).
//!
//! The cells around the player are expanded to keys at run time and go to
//! the workers in the library's rings, so a place never visited is made ahead
//! too. `=only`: the learned library is not read, learned nor written (the
//! general set stays); `=1`: both. The tables come from the pipeline cache
//! folder if both are there (new tables tried without a rebuild), else from
//! the program (built in from `LARP_ATLAS_DIR`, `build.rs`; for game build
//! 1.0.2.1 only); neither leaves the Atlas off, logged. From the Atlas package
//! (the pipeline chunks package's next version, given by the owner).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

use super::{CELL_XY, cell_of, horizontal};

#[allow(dead_code)] // (`pack` is build.rs's and the tests')
mod pack;

const CELLS_FILE: &str = "atlas-cells.txt";
const EFFECTS_FILE: &str = "atlas-effects.txt";

/// The tables built into the program ([`pack`]ed; empty if built without).
static EMBEDDED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/atlas.bin"));
/// The built-in tables' date.
const EMBEDDED_BUILT: &str = env!("LARP_ATLAS_BUILT");
/// The exe the built-in tables were made from: game build 1.0.2.1 (Xbox Series master).
const EMBEDDED_FOR: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// `LARP_CHUNKS_ATLAS`: 0 off, 1 beside the library (the default), 2 alone (`only`).
fn mode() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("LARP_CHUNKS_ATLAS").as_deref().map(str::trim) {
        Ok("0") => 0,
        Ok("only") => 2,
        _ => 1,
    })
}

/// Whether the running exe is the one the built-in tables fit (set by the chunks' install).
static TITLE_FITS: OnceLock<bool> = OnceLock::new();

/// The running exe's BLAKE3 (hex).
pub(super) fn set_title(blake3_hex: &str) {
    let _ = TITLE_FITS.set(blake3_hex.eq_ignore_ascii_case(EMBEDDED_FOR));
}

/// The two texts of a blob packed as the tables are ([`pack`]; `crate::texatlas`).
pub(super) fn unpack(blob: &[u8]) -> Option<(String, String)> {
    pack::unpack(blob)
}

/// Whether the running exe is the one the built-in tables fit (false before the chunks' install).
pub(super) fn title_fits() -> bool {
    TITLE_FITS.get() == Some(&true)
}

/// Where the tables came from.
#[derive(Debug, PartialEq)]
enum Source<'a> {
    Folder(&'a Path),
    Embedded,
}

/// The two tables' text: from `dir` if both are there, else `embedded()`.
fn tables<'a>(
    dir: Option<&'a Path>,
    embedded: impl FnOnce() -> Option<(String, String)>,
) -> Option<(Source<'a>, String, String)> {
    if let Some(dir) = dir {
        let read = |file: &str| std::fs::read_to_string(dir.join(file));
        if let (Ok(e), Ok(c)) = (read(EFFECTS_FILE), read(CELLS_FILE)) {
            return Some((Source::Folder(dir), e, c));
        }
    }
    embedded().map(|(e, c)| (Source::Embedded, e, c))
}

/// The built-in tables, if the program has them and the running exe is theirs.
fn embedded() -> Option<(String, String)> {
    if EMBEDDED.is_empty() {
        tracing::info!("pipeline chunks: this build has no atlas tables built in");
        return None;
    }
    if TITLE_FITS.get() != Some(&true) {
        tracing::warn!("pipeline chunks: the built-in atlas tables are for game build 1.0.2.1 only, not this exe");
        return None;
    }
    let t = pack::unpack(EMBEDDED);
    if t.is_none() {
        tracing::warn!("pipeline chunks: the built-in atlas tables do not unpack");
    }
    t
}

/// The Atlas is asked for, with the chunks on.
pub(super) fn on() -> bool {
    mode() != 0 && super::on()
}

/// `LARP_CHUNKS_ATLAS=only`: library-less.
pub(super) fn only() -> bool {
    mode() == 2 && super::on()
}

/// The Atlas tables, read once.
#[derive(Default)]
pub(super) struct Atlas {
    /// Per (x, y) cell: effects of fragments and boned drawables (both
    /// variants), effects only on plain drawables (the plain variant).
    cells: HashMap<(i32, i32), (Vec<u16>, Vec<u16>)>,
    /// Per effect: indices into `keys` of its plain and its skinned passes.
    plain: Vec<Vec<u32>>,
    skinned: Vec<Vec<u32>>,
    pub(super) keys: Vec<String>,
    pub(super) index: HashMap<String, u32>,
}

static ATLAS: OnceLock<Option<Atlas>> = OnceLock::new();

/// The Atlas, if it is on and both tables read.
pub(super) fn get() -> Option<&'static Atlas> {
    if !on() {
        return None;
    }
    ATLAS
        .get_or_init(|| {
            // (First asked on the chunks' own thread, so the unpacking keeps off the title's.)
            let dir = super::super::blobs::dir().map(|d| d.as_path());
            let Some((source, effects, cells)) = tables(dir, embedded) else {
                tracing::warn!(
                    folder = ?dir.map(Path::display),
                    "pipeline chunks: no atlas tables (atlas-cells.txt, atlas-effects.txt) beside the pipeline \
                     blobs nor built in, the atlas stays off (LARP_CHUNKS_ATLAS)"
                );
                return None;
            };
            let a = Atlas::parse(&effects, &cells);
            let (effects, cells) = (a.plain.len(), a.cells.len());
            match source {
                Source::Folder(dir) => tracing::info!(
                    effects,
                    cells,
                    keys = a.keys.len(),
                    "pipeline chunks: atlas tables: from {}",
                    dir.display()
                ),
                Source::Embedded => tracing::info!(
                    keys = a.keys.len(),
                    "pipeline chunks: atlas tables: embedded (built {EMBEDDED_BUILT}, {effects} effects, {cells} cells)"
                ),
            }
            Some(a)
        })
        .as_ref()
}

impl Atlas {
    /// The two tables' text; lines that do not read are passed over.
    pub(super) fn parse(effects: &str, cells: &str) -> Atlas {
        let mut a = Atlas::default();
        for line in effects.lines() {
            let mut it = line.split_ascii_whitespace();
            let (Some("e"), Some(id), Some(var @ ("p" | "s")), Some(key)) = (it.next(), it.next(), it.next(), it.next())
            else {
                continue;
            };
            // (A cell names effects as u16: a larger id is no effect of it.)
            let Ok(id) = id.parse::<u16>() else { continue };
            let id = usize::from(id);
            let k = match a.index.get(key) {
                Some(&k) => k,
                None => {
                    let k = a.keys.len() as u32;
                    a.keys.push(key.to_owned());
                    a.index.insert(key.to_owned(), k);
                    k
                }
            };
            if a.plain.len() <= id {
                a.plain.resize_with(id + 1, Vec::new);
                a.skinned.resize_with(id + 1, Vec::new);
            }
            let list = if var == "s" { &mut a.skinned[id] } else { &mut a.plain[id] };
            list.push(k);
        }
        let ids = |s: &str| -> Vec<u16> {
            if s == "-" { Vec::new() } else { s.split(',').filter_map(|v| v.parse().ok()).collect() }
        };
        for line in cells.lines() {
            let mut it = line.split_ascii_whitespace();
            let (Some("c"), Some(x), Some(y), Some(all), Some(plain)) =
                (it.next(), it.next(), it.next(), it.next(), it.next())
            else {
                continue;
            };
            let (Ok(x), Ok(y)) = (x.parse(), y.parse()) else { continue };
            a.cells.insert((x, y), (ids(all), ids(plain)));
        }
        a
    }

    /// The key indices of cell `c`'s objects: their plain passes, or
    /// (`skinned`) the skinned passes of those with both variants.
    pub(super) fn cell_keys(&self, c: (i32, i32), skinned: bool, out: &mut Vec<u32>) {
        let Some((all, plain)) = self.cells.get(&c) else { return };
        let passes = if skinned { &self.skinned } else { &self.plain };
        for &e in all.iter().chain(if skinned { &[][..] } else { plain }) {
            out.extend(passes.get(usize::from(e)).into_iter().flatten());
        }
    }

    /// The key indices of `cells` (nearest first) not in `seen` yet, each
    /// once, in the order they are made ahead: the ones `first` picks (used
    /// by an earlier run: of the Atlas's 22k keys some 1.7k ever were)
    /// before the rest, plain passes before skinned ones, a nearer cell's
    /// before a farther one's. Added to `seen`.
    pub(super) fn order(
        &self,
        cells: &[(i32, i32)],
        first: impl Fn(&str) -> bool,
        seen: &mut HashSet<u32>,
    ) -> Vec<u32> {
        // first plain, first skinned, rest plain, rest skinned
        let mut by: [Vec<u32>; 4] = Default::default();
        let mut ids = Vec::new();
        for skinned in [false, true] {
            for &c in cells {
                ids.clear();
                self.cell_keys(c, skinned, &mut ids);
                for &k in &ids {
                    if seen.insert(k) {
                        let tier = if first(&self.keys[k as usize]) { 0 } else { 2 };
                        by[tier + usize::from(skinned)].push(k);
                    }
                }
            }
        }
        by.concat()
    }

    /// The key indices of the cells within `r` m of `p`.
    pub(super) fn within(&self, p: [f32; 3], r: f32) -> HashSet<u32> {
        let c = cell_of(p);
        let reach = (r / CELL_XY).ceil() as i32 + 1;
        let (mut all, mut plain): (HashSet<u16>, HashSet<u16>) = Default::default();
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                if horizontal((c.0 + dx, c.1 + dy, 0), p) > r + CELL_XY * 0.71 {
                    continue;
                }
                if let Some((a, pl)) = self.cells.get(&(c.0 + dx, c.1 + dy)) {
                    all.extend(a);
                    plain.extend(pl);
                }
            }
        }
        let mut out = HashSet::new();
        for &e in &all {
            out.extend(self.plain.get(usize::from(e)).into_iter().flatten());
            out.extend(self.skinned.get(usize::from(e)).into_iter().flatten());
        }
        for &e in plain.difference(&all) {
            out.extend(self.plain.get(usize::from(e)).into_iter().flatten());
        }
        out
    }

    /// Whether `key` is in the Atlas, and if so whether one of `near` (from
    /// [`Atlas::within`]) is it.
    pub(super) fn wants(&self, key: &str, near: &HashSet<u32>) -> Option<bool> {
        self.index.get(key).map(|k| near.contains(k))
    }
}

#[cfg(test)]
mod embed_tests {
    use super::*;

    const EFFECTS: &str = "e 0 p k0p\ne 0 s k0s\ne 1 p k1p\n";
    const CELLS: &str = "c 0 0 0 -\nc 1 0 - 1\n";

    fn packed() -> Option<(String, String)> {
        pack::unpack(&pack::pack(EFFECTS.as_bytes(), CELLS.as_bytes()))
    }

    #[test]
    fn packed_tables_unpack_and_parse() {
        let (e, c) = packed().expect("unpacks");
        assert_eq!((e.as_str(), c.as_str()), (EFFECTS, CELLS));
        let a = Atlas::parse(&e, &c);
        assert_eq!((a.plain.len(), a.cells.len(), a.keys.len()), (2, 2, 3));
        // A cut or bad blob is no tables.
        let blob = pack::pack(EFFECTS.as_bytes(), CELLS.as_bytes());
        assert!(pack::unpack(&blob[..blob.len() - 4]).is_none());
        assert!(pack::unpack(&[0; 8]).is_none());
    }

    #[test]
    fn the_cache_folder_wins_then_the_built_in_tables() {
        let dir = std::env::temp_dir().join(format!("larp-atlas-source-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // One table alone in the folder: the built-in ones.
        std::fs::write(dir.join(EFFECTS_FILE), "e 5 p folder\n").unwrap();
        let (s, e, _) = tables(Some(dir.as_path()), packed).unwrap();
        assert_eq!((s, e.as_str()), (Source::Embedded, EFFECTS));
        // Both: the folder's.
        std::fs::write(dir.join(CELLS_FILE), "c 9 9 5 -\n").unwrap();
        let (s, e, c) = tables(Some(dir.as_path()), packed).unwrap();
        assert_eq!((s, e.as_str(), c.as_str()), (Source::Folder(dir.as_path()), "e 5 p folder\n", "c 9 9 5 -\n"));
        std::fs::remove_dir_all(&dir).unwrap();
        // No folder: built in; neither: none.
        assert_eq!(tables(None, packed).unwrap().0, Source::Embedded);
        assert!(tables(Some(dir.as_path()), || None).is_none());
    }
}

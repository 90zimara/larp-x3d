//! The Atlas texture layer (the Atlas package's mid-layer M5, its C14 and
//! C36; GPL-3.0-or-later, CREDITS.md): each streamed texture's places from
//! the map's objects, made offline from the player's own copy of the game
//! with the Atlas package's tools (none of them is in this repository) and
//! read from `atlas-textures.txt` in `tex-places` format (`path_hash<TAB>
//! index<TAB>x,y;x,y...` or `G`).
//!
//! Read by the mid-layer budget v2 (`LARP_MIDLAYER_BUDGET=atlas`,
//! `crate::texplaces`): a texture's place from here first, then from what
//! play learned, then by age. Read once, at the first use: from the pipeline
//! cache folder if the file is there (a new table tried without a rebuild),
//! else from the program (built in from `LARP_ATLAS_DIR` by `build.rs` when
//! the folder has the file, with `tex-general-pools.txt` beside it; for game
//! build 1.0.2.1 only, as the pipeline Atlas tables). Neither: no map places
//! (logged), the learned places and the age order stay.

use std::collections::HashMap;
use std::sync::OnceLock;

const FILE: &str = "atlas-textures.txt";

/// `atlas-textures.txt` and `tex-general-pools.txt` built into the program
/// (`pack`ed as the pipeline Atlas tables are; empty if built without).
static EMBEDDED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/atlastex.bin"));

/// Whether the layer is wanted: with the mid-layer budget v2.
pub(crate) fn on() -> bool {
    crate::texplaces::mode() == crate::texplaces::Mode::Atlas
}

/// The built-in texts (textures, general pools), if any and if the running
/// game is the one they were made for.
fn embedded() -> Option<&'static (String, String)> {
    static TEXTS: OnceLock<Option<(String, String)>> = OnceLock::new();
    TEXTS
        .get_or_init(|| {
            if EMBEDDED.is_empty() {
                return None;
            }
            if !crate::pipeline::atlas_title_fits() {
                tracing::info!("mid-layer texture atlas: the built-in table is for game build 1.0.2.1 only: not used");
                return None;
            }
            let texts = crate::pipeline::atlas_unpack(EMBEDDED);
            if texts.is_none() {
                tracing::warn!("mid-layer texture atlas: the built-in table does not unpack");
            }
            texts
        })
        .as_ref()
}

/// The built-in `tex-general-pools.txt`, if any (`crate::texplaces`).
pub(crate) fn embedded_pools() -> Option<String> {
    embedded().map(|t| t.1.clone()).filter(|t| !t.is_empty())
}

static TABLE: OnceLock<HashMap<(u32, u32), crate::texplaces::Place>> = OnceLock::new();

fn table() -> &'static HashMap<(u32, u32), crate::texplaces::Place> {
    TABLE.get_or_init(|| {
        let mut map = HashMap::new();
        let folder = crate::pipeline::cache_dir().and_then(|dir| std::fs::read_to_string(dir.join(FILE)).ok());
        let source = if folder.is_some() { "the pipeline cache folder" } else { "built in" };
        let text = folder.as_deref().or_else(|| embedded().map(|t| t.0.as_str()));
        match text {
            Some(text) => {
                for line in text.lines() {
                    if let Some((key, place)) = crate::texplaces::parse(line) {
                        map.insert(key, place);
                    }
                }
                let general = map.values().filter(|p| p.general).count();
                tracing::info!(textures = map.len(), general, source, "mid-layer texture atlas: places from the map's objects read");
            }
            None => tracing::info!("mid-layer texture atlas: no {FILE} (cache folder or built in): places learned in play only"),
        }
        map
    })
}

/// The texture (path hash, index)'s place from the map, if the atlas has it.
pub(crate) fn get(key: (u32, u32)) -> Option<&'static crate::texplaces::Place> {
    if !on() {
        return None;
    }
    table().get(&key)
}

/// Textures the atlas knows (for the log line).
pub(crate) fn known() -> usize {
    if on() { table().len() } else { 0 }
}

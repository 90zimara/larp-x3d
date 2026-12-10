//! Compiles D3D12 Memory Allocator and the layer's two C functions over it (`d3d12ma/`), for
//! `src/texheap.rs`, and the compiler guard (`d3d12ma/seh_guard.cpp`), and packs the Atlas tables into the program (`src/pipeline/chunks/atlas.rs`,
//! `src/texatlas.rs`).
//! Only a Windows target has D3D12.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[allow(dead_code)] // (`unpack` is the program's)
mod pack {
    include!("src/pipeline/chunks/atlas/pack.rs");
}

fn main() {
    atlas();
    println!("cargo:rerun-if-changed=d3d12ma");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include("d3d12ma")
        .file("d3d12ma/D3D12MemAlloc.cpp")
        .file("d3d12ma/shim.cpp")
        .warnings(false)
        .compile("larp_d3d12ma");
    // The guard around the driver's pipeline compiler (`pipeline/blobs/guard.rs`,
    // `LARP_COMPILER_GUARD`): compiled as C (`/TC`; a `.cpp` for the asset policy's
    // allowlist), for MSVC's `__try`/`__except`.
    cc::Build::new().file("d3d12ma/seh_guard.cpp").flag("/TC").warnings(false).compile("larp_seh_guard");
}

/// The Atlas tables are made from the game's own files and are never in the repository nor shipped
/// as files (docs/asset-policy.md): `LARP_ATLAS_DIR` names the local folder holding
/// `atlas-effects.txt` and `atlas-cells.txt`, which go into the program compressed
/// (`OUT_DIR/atlas.bin`, empty without it; `LARP_ATLAS_BUILT` the tables' date). Set, the tables
/// must be there: a build asked for them never goes out without.
fn atlas() {
    println!("cargo:rerun-if-env-changed=LARP_ATLAS_DIR");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("atlas.bin");
    let tex_out = out.with_file_name("atlastex.bin");
    let Some(dir) = std::env::var_os("LARP_ATLAS_DIR").filter(|d| !d.is_empty()).map(PathBuf::from) else {
        std::fs::write(&out, []).expect("atlas.bin");
        std::fs::write(&tex_out, []).expect("atlastex.bin");
        println!("cargo:rustc-env=LARP_ATLAS_BUILT=");
        return;
    };
    textures(&dir, &tex_out);
    let read = |file: &str| {
        let path = dir.join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        let text = std::fs::read(&path).unwrap_or_else(|e| panic!("LARP_ATLAS_DIR: {}: {e}", path.display()));
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
        (text, modified)
    };
    let (effects, e_modified) = read("atlas-effects.txt");
    let (cells, c_modified) = read("atlas-cells.txt");
    let blob = pack::pack(&effects, &cells);
    std::fs::write(&out, &blob).expect("atlas.bin");
    println!("cargo:rustc-env=LARP_ATLAS_BUILT={}", date(e_modified.max(c_modified)));
    println!(
        "cargo:warning=atlas tables built in: {} + {} bytes, {} compressed",
        effects.len(),
        cells.len(),
        blob.len()
    );
}

/// The mid-layer's texture table (`src/texatlas.rs`), optional: `atlas-textures.txt` and
/// `tex-general-pools.txt` (empty if missing) of `dir`, packed into `out` as the pipeline
/// tables are; without `atlas-textures.txt` an empty blob (none built in).
fn textures(dir: &std::path::Path, out: &std::path::Path) {
    let path = dir.join("atlas-textures.txt");
    let pools_path = dir.join("tex-general-pools.txt");
    println!("cargo:rerun-if-changed={}", path.display());
    println!("cargo:rerun-if-changed={}", pools_path.display());
    let Ok(textures) = std::fs::read(&path) else {
        std::fs::write(out, []).expect("atlastex.bin");
        return;
    };
    let pools = std::fs::read(&pools_path).unwrap_or_default();
    let blob = pack::pack(&textures, &pools);
    std::fs::write(out, &blob).expect("atlastex.bin");
    println!(
        "cargo:warning=atlas texture table built in: {} + {} bytes, {} compressed",
        textures.len(),
        pools.len(),
        blob.len()
    );
}

/// `t` as YYYY-MM-DD (UTC; Howard Hinnant's days-to-civil).
fn date(t: SystemTime) -> String {
    let z = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64 + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

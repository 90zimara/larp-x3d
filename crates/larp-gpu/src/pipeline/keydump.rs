//! Test-only tool (from the Atlas package): every title pipeline our
//! pipeline cache lists, with the key the chunks use (`created::Listed::key`,
//! the code the run looks keys up with), its shaders' names and graphics
//! state, for the Atlas's offline table builder. Reads only our own cache
//! files (`created-pipelines.bin`, `created-shaders.bin`, `quad-pipelines.txt`
//! in `LARP_KEYDUMP_DIR`) and writes `LARP_KEYDUMP_OUT`; nothing else.
//!
//! ```text
//! set LARP_KEYDUMP_DIR=<larp cache>\pipelines
//! set LARP_KEYDUMP_OUT=<work dir>\esle\pipeline-keys-state.tsv
//! cargo test -p larp-gpu --release --lib keydump -- --ignored --nocapture
//! ```
//!
//! Output, tab-separated: key, quad (1 for a quad mask variant key), base
//! key, names (` + ` between stages, `?` for a shader whose container is not
//! in the cache), graphics state (`GraphicsState::describe`, empty for
//! compute), the stages' container hashes (first 16 hex of the container's
//! blake3, as the cache keys them; ` ` between stages).

use std::io::Write;

#[test]
#[ignore = "a tool: needs LARP_KEYDUMP_DIR and LARP_KEYDUMP_OUT"]
fn keydump() {
    let dir = std::env::var_os("LARP_KEYDUMP_DIR").expect("LARP_KEYDUMP_DIR");
    let out = std::env::var_os("LARP_KEYDUMP_OUT").expect("LARP_KEYDUMP_OUT");
    super::blobs::use_pipeline_cache(dir.into());
    let list = super::created::list();
    let bytes = super::created::container_bytes();
    let mut containers = super::created::ListedShaders::new(&bytes);
    let quads = super::created::keys(super::created::QUAD);
    let mut file = std::io::BufWriter::new(std::fs::File::create(out).expect("output file"));
    writeln!(file, "key\tquad\tbase\tnames\tstate\thashes").unwrap();
    let (mut rows, mut unnamed, mut quad_rows) = (0usize, 0usize, 0usize);
    let mut seen = std::collections::HashSet::new();
    for listed in &list {
        let key = listed.key();
        if !seen.insert(key.clone()) {
            continue;
        }
        let names: Vec<String> = listed
            .shaders
            .iter()
            .map(|(stage, hash)| {
                containers
                    .resolve(stage, hash)
                    .and_then(|s| super::make::entry_name(&s.container).map(str::to_owned))
                    .unwrap_or_else(|| "?".to_owned())
            })
            .collect();
        unnamed += names.iter().filter(|n| *n == "?").count();
        let names = names.join(" + ");
        let hashes: Vec<&str> = listed.shaders.iter().map(|(_, hash)| hash.as_str()).collect();
        let state = format!("{}\t{}", listed.graphics().map(|g| g.describe()).unwrap_or_default(), hashes.join(" "));
        writeln!(file, "{key}\t0\t{key}\t{names}\t{state}").unwrap();
        rows += 1;
        if quads.contains(&key) {
            let quad = blake3::hash(format!("{key} quad mask").as_bytes()).to_hex()[..32].to_owned();
            writeln!(file, "{quad}\t1\t{key}\t{names} (quad mask)\t{state}").unwrap();
            quad_rows += 1;
        }
    }
    file.flush().unwrap();
    println!(
        "keydump: {} listed, {rows} distinct keys, {quad_rows} quad mask keys, {unnamed} unnamed shaders",
        list.len()
    );
}

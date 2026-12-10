// The Atlas tables built into larp.exe: packed by `build.rs` (which
// includes this file), unpacked by [`super`]. The two texts' lengths (u64,
// little-endian) and one zlib stream of both.

/// `effects` and `cells`, packed.
pub(super) fn pack(effects: &[u8], cells: &[u8]) -> Vec<u8> {
    let raw = [effects, cells].concat();
    let mut z = vec![0u8; zlib_rs::compress_bound(raw.len())];
    let (z, rc) = zlib_rs::compress_slice(&mut z, &raw, zlib_rs::DeflateConfig::new(9));
    assert_eq!(rc, zlib_rs::ReturnCode::Ok, "atlas tables: not compressed");
    let mut out = Vec::with_capacity(16 + z.len());
    out.extend_from_slice(&(effects.len() as u64).to_le_bytes());
    out.extend_from_slice(&(cells.len() as u64).to_le_bytes());
    out.extend_from_slice(z);
    out
}

/// The effects and cells texts of a [`pack`]ed blob; `None` if it does not unpack.
pub(super) fn unpack(blob: &[u8]) -> Option<(String, String)> {
    let len = |at: usize| usize::try_from(u64::from_le_bytes(blob.get(at..at + 8)?.try_into().ok()?)).ok();
    let (effects, cells) = (len(0)?, len(8)?);
    let mut raw = vec![0u8; effects.checked_add(cells)?];
    let (out, rc) = zlib_rs::decompress_slice(&mut raw, &blob[16..], zlib_rs::InflateConfig::default());
    if rc != zlib_rs::ReturnCode::Ok || out.len() != effects + cells {
        return None;
    }
    let cells = raw.split_off(effects);
    Some((String::from_utf8(raw).ok()?, String::from_utf8(cells).ok()?))
}

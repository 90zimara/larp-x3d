//! The program's icon, made by `build.rs` from the DILIH logo (`larp-gpu` `overlay/logo.rs`, the
//! F10 menu's drop mark and colours): no image file is kept in the repository
//! (docs/asset-policy.md). The ember drop with its graphite hollow on a graphite rounded square,
//! rasterised with anti-aliasing at each size, written as an `.ico` and as the `.res` the linker
//! embeds (icon group 1), without a resource compiler. Std alone: `build.rs` includes this file.

use crate::logo::{EMBER, GRAPHITE, mark};

/// The sizes in the icon, in pixels.
pub(crate) const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// The id of the icon group in the `.res`, which the windows load (`LoadImageW(exe, 1, ...)`).
pub(crate) const GROUP_ID: u16 = 1;

/// How much of each pixel of a `size` x `size` image the polygon covers (even-odd), 0 to 1:
/// exact across a row, 16 rows of samples down each pixel.
fn coverage(points: &[(f32, f32)], size: u32) -> Vec<f32> {
    const ROWS: u32 = 16;
    let (n, w) = (size as usize, size as f32);
    let step = 1.0 / ROWS as f32;
    let mut cover = vec![0.0f32; n * n];
    let mut xs = Vec::new();
    for sub in 0..size * ROWS {
        let y = (sub as f32 + 0.5) * step;
        xs.clear();
        for (i, &(x0, y0)) in points.iter().enumerate() {
            let (x1, y1) = points[(i + 1) % points.len()];
            if (y0 > y) != (y1 > y) {
                xs.push(x0 + (y - y0) * (x1 - x0) / (y1 - y0));
            }
        }
        xs.sort_by(f32::total_cmp);
        let row = &mut cover[(sub / ROWS) as usize * n..][..n];
        for span in xs.chunks_exact(2) {
            let (a, b) = (span[0].clamp(0.0, w), span[1].clamp(0.0, w));
            let (pa, pb) = (a as usize, b as usize);
            if pa == pb {
                if pa < n {
                    row[pa] += (b - a) * step;
                }
                continue;
            }
            row[pa] += ((pa + 1) as f32 - a) * step;
            for p in &mut row[pa + 1..pb] {
                *p += step;
            }
            if pb < n {
                row[pb] += (b - pb as f32) * step;
            }
        }
    }
    cover
}

/// A square of side `side` with corners rounded at `radius`, as a polygon.
fn rounded_square(side: f32, radius: f32) -> Vec<(f32, f32)> {
    let mut pts = Vec::new();
    // Corner centres clockwise from the top right, each corner's quarter from its start angle.
    let (lo, hi) = (radius, side - radius);
    for (k, (cx, cy)) in [(hi, lo), (hi, hi), (lo, hi), (lo, lo)].into_iter().enumerate() {
        for i in 0..=8 {
            let a = std::f32::consts::FRAC_PI_2 * (k as f32 - 1.0 + i as f32 / 8.0);
            pts.push((cx + radius * a.cos(), cy + radius * a.sin()));
        }
    }
    pts
}

/// The icon at `size` x `size`: straight (not premultiplied) RGBA, rows top to bottom.
pub(crate) fn render(size: u32) -> Vec<[u8; 4]> {
    let s = size as f32;
    // The small sizes: the drop fills more of the tile, so its hollow stays open.
    let (pad, round) = if size <= 24 { (0.05, 0.25) } else { (0.12, 0.22) };
    let (outer, hollow) = mark();
    // The drop spans y 1 to 31 of the mark's 26 x 32 box, centred on (13, 16).
    let k = s * (1.0 - 2.0 * pad) / 30.0;
    let place = |pts: Vec<(f32, f32)>| pts.into_iter().map(|(x, y)| (s / 2.0 + (x - 13.0) * k, s / 2.0 + (y - 16.0) * k)).collect::<Vec<_>>();
    let layers = [(rounded_square(s, round * s), GRAPHITE), (place(outer), EMBER), (place(hollow), GRAPHITE)];
    // Premultiplied while laid over each other.
    let mut px = vec![[0.0f32; 4]; (size * size) as usize];
    for (shape, colour) in layers {
        for (p, c) in px.iter_mut().zip(coverage(&shape, size)) {
            let a = c.min(1.0);
            for i in 0..3 {
                p[i] = f32::from(colour[i]) / 255.0 * a + p[i] * (1.0 - a);
            }
            p[3] = a + p[3] * (1.0 - a);
        }
    }
    px.into_iter()
        .map(|[r, g, b, a]| {
            let un = |v: f32| if a > 0.0 { (v / a * 255.0).round().min(255.0) as u8 } else { 0 };
            [un(r), un(g), un(b), (a * 255.0).round() as u8]
        })
        .collect()
}

/// One image as an icon holds it: a 32-bit DIB (height doubled for the mask), rows bottom to
/// top in BGRA, then the AND mask, 1 where the pixel is see-through.
fn dib(size: u32, px: &[[u8; 4]]) -> Vec<u8> {
    let n = size as usize;
    let mask_row = n.div_ceil(32) * 4;
    let mut out = Vec::new();
    for v in [40, size, size * 2] {
        out.extend(v.to_le_bytes());
    }
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(((n * n * 4 + mask_row * n) as u32).to_le_bytes());
    out.extend([0u8; 16]);
    for y in (0..n).rev() {
        for &[r, g, b, a] in &px[y * n..][..n] {
            out.extend([b, g, r, a]);
        }
    }
    for y in (0..n).rev() {
        let mut row = vec![0u8; mask_row];
        for x in 0..n {
            if px[y * n + x][3] == 0 {
                row[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend(row);
    }
    out
}

/// The 6 bytes before an icon's entries, and an entry's first 12 bytes (an .ico's entry ends
/// with the image's offset in the file, a `.res` group's with the image's resource id).
fn icon_dir(count: usize) -> Vec<u8> {
    [0u16, 1, count as u16].iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn entry(size: u32, bytes: usize) -> Vec<u8> {
    let side = if size >= 256 { 0 } else { size as u8 };
    let mut e = vec![side, side, 0, 0];
    e.extend(1u16.to_le_bytes());
    e.extend(32u16.to_le_bytes());
    e.extend((bytes as u32).to_le_bytes());
    e
}

/// The images (`size`, its pixels from [`render`]) as an `.ico` file.
pub(crate) fn ico(images: &[(u32, Vec<[u8; 4]>)]) -> Vec<u8> {
    let dibs: Vec<Vec<u8>> = images.iter().map(|(s, px)| dib(*s, px)).collect();
    let mut out = icon_dir(images.len());
    let mut offset = 6 + 16 * images.len();
    for ((size, _), d) in images.iter().zip(&dibs) {
        out.extend(entry(*size, d.len()));
        out.extend((offset as u32).to_le_bytes());
        offset += d.len();
    }
    dibs.iter().for_each(|d| out.extend(d));
    out
}

/// The images as a `.res` file (what rc.exe makes of `1 ICON "larp.ico"`): one `RT_ICON` per
/// image (ids 1, 2, ...) and the `RT_GROUP_ICON` [`GROUP_ID`] listing them.
pub(crate) fn res(images: &[(u32, Vec<[u8; 4]>)]) -> Vec<u8> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    // A resource: its header (sizes, type and name by number, flags, language neutral), then its data, to 4 bytes.
    fn resource(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(32u32.to_le_bytes());
        for v in [0xFFFF, kind, 0xFFFF, id] {
            out.extend(v.to_le_bytes());
        }
        out.extend(0u32.to_le_bytes());
        out.extend(flags.to_le_bytes());
        out.extend([0u8; 10]);
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let mut out = Vec::new();
    // A .res file starts with an empty resource of type 0 and name 0.
    resource(&mut out, 0, 0, 0, &[]);
    let mut group = icon_dir(images.len());
    for (i, (size, px)) in images.iter().enumerate() {
        let d = dib(*size, px);
        let id = i as u16 + 1;
        resource(&mut out, RT_ICON, id, 0x1010, &d);
        group.extend(entry(*size, d.len()));
        group.extend(id.to_le_bytes());
    }
    resource(&mut out, RT_GROUP_ICON, GROUP_ID, 0x1030, &group);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16_at(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }
    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    fn images() -> Vec<(u32, Vec<[u8; 4]>)> {
        SIZES.iter().map(|&s| (s, render(s))).collect()
    }

    #[test]
    fn every_size_has_the_tile_the_drop_and_see_through_corners() {
        for (size, px) in images() {
            let n = size as usize;
            assert_eq!(px.len(), n * n);
            assert_eq!(px[0][3], 0, "{size}: the corner is see-through");
            assert!(px.iter().filter(|p| p[3] == 255).count() > n * n / 2, "{size}: the tile is mostly opaque");
            // The hollow's middle (the mark's (13, 22)) is graphite; much of the tile is ember.
            assert_eq!(&px[n * 13 / 20 * n + n / 2][..3], &GRAPHITE, "{size}: the hollow");
            let ember = px.iter().filter(|p| p[..3] == EMBER && p[3] == 255).count();
            assert!(ember > n * n / 8, "{size}: {ember} ember pixels");
        }
    }

    #[test]
    fn the_ico_has_a_valid_header_and_directory_with_every_size() {
        let file = ico(&images());
        assert_eq!((u16_at(&file, 0), u16_at(&file, 2), u16_at(&file, 4) as usize), (0, 1, SIZES.len()));
        let mut end = 6 + 16 * SIZES.len();
        for (i, &size) in SIZES.iter().enumerate() {
            let e = 6 + 16 * i;
            assert_eq!(file[e] as u32, size % 256);
            assert_eq!(file[e + 1] as u32, size % 256);
            assert_eq!((u16_at(&file, e + 4), u16_at(&file, e + 6)), (1, 32));
            let (bytes, offset) = (u32_at(&file, e + 8) as usize, u32_at(&file, e + 12) as usize);
            assert_eq!(offset, end, "{size}: images follow each other");
            end += bytes;
            // The image: a BITMAPINFOHEADER of this size, height doubled, then pixels and mask.
            let n = size as usize;
            assert_eq!((u32_at(&file, offset), u32_at(&file, offset + 4), u32_at(&file, offset + 8)), (40, size, size * 2));
            assert_eq!(bytes, 40 + n * n * 4 + n.div_ceil(32) * 4 * n);
            // The AND mask marks the see-through corners and not the middle.
            let mask = &file[offset + 40 + n * n * 4..offset + bytes];
            assert_eq!(mask[0] & 0x80, 0x80, "{size}: the bottom-left corner is masked");
            assert!(mask.contains(&0), "{size}: the middle is not masked");
        }
        assert_eq!(end, file.len());
    }

    #[test]
    fn the_res_holds_each_image_and_the_group() {
        let images = images();
        let file = res(&images);
        // Walk the resources: the empty first one, an RT_ICON per size, the group last.
        let mut at = 0;
        let mut seen = Vec::new();
        while at < file.len() {
            let (data, header) = (u32_at(&file, at) as usize, u32_at(&file, at + 4) as usize);
            assert_eq!(header, 32);
            seen.push((u16_at(&file, at + 10), u16_at(&file, at + 14), data));
            at += (header + data).next_multiple_of(4);
        }
        assert_eq!(at, file.len());
        assert_eq!(seen.len(), SIZES.len() + 2);
        assert_eq!(seen[0], (0, 0, 0));
        assert!(seen[1..=SIZES.len()].iter().enumerate().all(|(i, &(kind, id, _))| kind == 3 && id as usize == i + 1));
        assert_eq!(seen.last().map(|s| (s.0, s.1, s.2)), Some((14, GROUP_ID, 6 + 14 * SIZES.len())));
    }
}

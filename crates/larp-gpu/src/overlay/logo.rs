//! The DILIH logo, in one place: its two colours and the drop mark. The overlay draws it in the
//! menu's header (`draw.rs`, `menu.rs`); `apps/larp/build.rs` makes the program's icon of it
//! (`apps/larp/src/icon.rs`), including this file by its path, so it uses std alone.

/// The DILIH look's ground and accent ("DILIH Heat").
pub(crate) const GRAPHITE: [u8; 3] = [0x12, 0x10, 0x14];
pub(crate) const EMBER: [u8; 3] = [0xFF, 0x5B, 0x1F];

/// The drop mark (the mockup's SVG, a 26 x 32 box): a drop, and the flame-shaped
/// hollow in it, as polygons in that box's units.
pub(crate) fn mark() -> (Vec<(f32, f32)>, Vec<(f32, f32)>) {
    // M13 1 C13 1 2 13 2 20 a11 11 0 0 0 22 0 C24 13 13 1 13 1 Z (and the hollow: centre 13,22, radius 5).
    fn drop(top: f32, side: f32, ctrl_y: f32, cy: f32, r: f32) -> Vec<(f32, f32)> {
        let cubic = |p: [(f32, f32); 4], t: f32| {
            let u = 1.0 - t;
            let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            (k.iter().zip(p).map(|(k, p)| k * p.0).sum::<f32>(), k.iter().zip(p).map(|(k, p)| k * p.1).sum::<f32>())
        };
        let mut pts = Vec::new();
        let (l, rr) = (13.0 - r, 13.0 + r);
        for i in 0..=12 {
            pts.push(cubic([(13.0, top), (13.0, top), (side, ctrl_y), (l, cy)], i as f32 / 12.0));
        }
        // The lower half circle from the left side to the right, through the bottom.
        for i in 1..16 {
            let a = std::f32::consts::PI * i as f32 / 16.0;
            pts.push((13.0 - r * a.cos(), cy + r * a.sin()));
        }
        for i in 0..=12 {
            pts.push(cubic([(rr, cy), (26.0 - side, ctrl_y), (13.0, top), (13.0, top)], i as f32 / 12.0));
        }
        pts
    }
    (drop(1.0, 2.0, 13.0, 20.0, 11.0), drop(13.0, 8.0, 19.0, 22.0, 5.0))
}

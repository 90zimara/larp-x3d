//! `LARP_RT_TMIN_BIAS=<relative>[,<metres>]` (off by default; `1` takes `1e-6,0.002`, the
//! earlier DILIH runtime's default for `DILIH_HW_RT_TMIN_BIAS`, 318fe563a): a host ray
//! query's `TMin` is raised to at least `relative * |origin|_max + metres`, in the ray's own
//! units (divided by the direction's length, as DXR measures `t` along the unnormalised
//! direction), and never past its `TMax`. A `TMin` the game asks for that is already larger
//! is kept; a bias that is not finite (an infinite origin) is none. Uses DXIL's
//! `FMax`/`FMin`, which `emit_ray_valid` avoids for its clamp (a driver may give -0.0 there):
//! with `LARP_RT_TMIN_CLAMP=0` a -0.0 t min can pass, as it could before.
//!
//! Why (a guess, not shown by a run in either runtime): the game's rays start on surfaces
//! (roof edges, eaves, the underside of overhangs) with an offset tuned for the console's
//! structures; the host's are built from the same triangles by another builder, and its
//! watertight test may hit the surface a ray starts on where the console's walk did not:
//! acne, and patches lit or dark at random. A bias that grows with the distance from the
//! world's origin follows the float's precision there (one step of a position 4 km out is
//! about 0.5 mm). Applied after `LARP_RT_TMIN_CLAMP`. A part of `Lower` kept in its own file
//! to keep `lower.rs` under the repository's file size limit; in `crate::SWITCHES`.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The bias: `(relative, metres)`, both finite and 0 or more, not both 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Bias {
    pub relative: f32,
    pub metres: f32,
}

/// What `1` asks for: DILIH's default.
const ONE: Bias = Bias { relative: 1e-6, metres: 0.002 };

/// The bias from the switch's value: `None` (off) when unset, `0`, `off` or anything [`parse`]
/// does not take; `1` is [`ONE`]. Pure, for testing.
fn from_switch(value: Option<&str>) -> Option<Bias> {
    match value.map(str::trim)? {
        "1" => Some(ONE),
        t if t.eq_ignore_ascii_case("off") => None,
        t => parse(t),
    }
}

/// [`Bias`] from `relative[,metres]`; `None` for anything else. Pure, for testing.
fn parse(text: &str) -> Option<Bias> {
    let mut parts = text.split(',').map(|p| p.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.0));
    let relative = parts.next().flatten()?;
    let metres = match parts.next() {
        None => 0.0,
        Some(m) => m?,
    };
    if parts.next().is_some() || (relative == 0.0 && metres == 0.0) {
        return None;
    }
    Some(Bias { relative, metres })
}

/// `LARP_RT_TMIN_BIAS`, read once ([`from_switch`]).
pub(super) fn bias() -> Option<Bias> {
    static SET: std::sync::OnceLock<Option<Bias>> = std::sync::OnceLock::new();
    *SET.get_or_init(|| from_switch(std::env::var("LARP_RT_TMIN_BIAS").ok().as_deref()))
}

/// The `TMin` a query traces with: the reference the emitted code follows, for the tests.
#[cfg(test)]
fn biased(tmin: f32, origin: [f32; 3], dir: [f32; 3], tmax: f32, b: Bias) -> f32 {
    let far = origin[0].abs().max(origin[1].abs()).max(origin[2].abs());
    let len_sq = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
    let inv_len = 1.0 / len_sq.max(1e-30).sqrt();
    let t = far.mul_add(b.relative, b.metres) * inv_len;
    let t = if t.is_finite() { t } else { 0.0 };
    tmin.max(t).min(tmax)
}

impl Lower<'_> {
    /// `tmin` raised by [`bias`] at the current block, or `tmin` when it is off.
    pub(super) fn biased_tmin(&mut self, tmin: V, origin: [V; 3], dir: [V; 3], tmax: V) -> V {
        let Some(b) = bias() else { return tmin };
        let c = self.cur;
        // dx.op.unary FAbs 6, Rsqrt 25; dx.op.binary FMax 35, FMin 36.
        let ax = self.unary(6, origin[0]);
        let ay = self.unary(6, origin[1]);
        let az = self.unary(6, origin[2]);
        let far = self.binary(35, ax, ay);
        let far = self.binary(35, far, az);
        let xx = self.s.m.bin(c, Bin::Mul, dir[0], dir[0]);
        let yy = self.s.m.bin(c, Bin::Mul, dir[1], dir[1]);
        let zz = self.s.m.bin(c, Bin::Mul, dir[2], dir[2]);
        let len_sq = self.s.m.bin(c, Bin::Add, xx, yy);
        let len_sq = self.s.m.bin(c, Bin::Add, len_sq, zz);
        let tiny = self.s.m.f32(1e-30f32.to_bits());
        let len_sq = self.binary(35, len_sq, tiny);
        let inv_len = self.unary(25, len_sq);
        let rel = self.s.m.f32(b.relative.to_bits());
        let metres = self.s.m.f32(b.metres.to_bits());
        let t = self.fmad(far, rel, metres);
        let t = self.s.m.bin(c, Bin::Mul, t, inv_len);
        // A bias that is not finite (an infinite origin) is none: the ray keeps its range.
        let bits = self.as_int(t);
        let mask = self.s.m.i32(0x7FFF_FFFF);
        let abs = self.s.m.bin(c, Bin::And, bits, mask);
        let inf = self.s.m.i32(0x7F80_0000);
        let finite = self.s.m.cmp(c, pred::IULT, abs, inf);
        let zero = self.s.m.f32(0);
        let t = self.s.m.select(c, finite, t, zero);
        let t = self.binary(35, tmin, t);
        self.binary(36, t, tmax)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_set_and_one_is_the_old_default() {
        assert_eq!(from_switch(None), None);
        for off in ["0", "0,0", "off", " OFF ", "", "x", "-1", "1,2,3", "NaN", "inf"] {
            assert_eq!(from_switch(Some(off)), None, "{off:?}");
        }
        assert_eq!(from_switch(Some("1")), Some(ONE));
        assert_eq!(from_switch(Some(" 1e-6 , 0.002 ")), Some(ONE));
        assert_eq!(from_switch(Some("0,0.01")), Some(Bias { relative: 0.0, metres: 0.01 }));
        assert_eq!(from_switch(Some("2e-6")), Some(Bias { relative: 2e-6, metres: 0.0 }));
    }

    #[test]
    fn the_bias_grows_with_distance_and_is_in_the_rays_units() {
        let near = biased(0.0, [1.0, 2.0, 3.0], [0.0, 0.0, 1.0], 100.0, ONE);
        let far = biased(0.0, [4000.0, -10.0, 3.0], [0.0, 0.0, 1.0], 100.0, ONE);
        assert!((near - (3e-6 + 0.002)).abs() < 1e-7, "{near}");
        assert!((far - (0.004 + 0.002)).abs() < 1e-6, "{far}");
        let t = biased(0.0, [0.0; 3], [0.0, 2.0, 0.0], 100.0, ONE);
        assert!((t - 0.001).abs() < 1e-7, "{t}");
    }

    #[test]
    fn a_larger_tmin_is_kept_tmax_bounds_it_and_nan_keeps_it() {
        assert_eq!(biased(0.5, [0.0; 3], [1.0, 0.0, 0.0], 100.0, ONE), 0.5);
        assert_eq!(biased(0.0, [1e9, 0.0, 0.0], [1.0, 0.0, 0.0], 3.0, ONE), 3.0);
        assert_eq!(biased(0.25, [f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0, ONE), 0.25);
        assert_eq!(biased(0.25, [f32::INFINITY, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0, ONE), 0.25);
    }
}

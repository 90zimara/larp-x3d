//! Float compares that tell a NaN by its bits, and float-to-integer conversions clamped
//! first: two translation fixes from the earlier DILIH runtime (39c54d389, `DILIH_NAN_EXACT`
//! and `DILIH_CVT_SATURATE`, on there), each off unless its switch is `1`. A part of `Lower`
//! kept in its own file to keep `lower.rs` under the repository's file size limit.
//!
//! - `LARP_NAN_EXACT`: `v_cmp_*_f32` / `_f16` leave no `fcmp` whose NaN case a driver's fast
//!   math could drop. An ordered compare becomes the ordered `fcmp` and "neither operand is a
//!   NaN" (by the bits: magnitude above infinity's), an unordered one the ordered `fcmp` of its
//!   sense or "an operand is a NaN"; `o` and `u` are the bit tests alone. NVIDIA's compiler
//!   can fold `fcmp uno` and the unordered predicates as if no NaN reached them, and then a NaN
//!   the console's compare would have caught passes on (dark blocks that grow in the temporal
//!   filters, in DILIH's notes).
//! - `LARP_CVT_SATURATE`: `v_cvt_i32_f32`, `_u32_`, `_flr_i32_`, `_rpi_i32_` clamp the float
//!   into the integer range (NaN to 0, above the top to the largest integer) before the
//!   conversion, so it is never out of range, whatever the driver makes of an out-of-range
//!   `fptosi` / `fptoui` (D3D says they saturate; that is the driver's promise only).
//!
//! Both are in `crate::SWITCHES`, so the shader cache keys on them.

#[allow(clippy::wildcard_imports)]
use super::*;

/// `LARP_NAN_EXACT=1` (read once; in `crate::SWITCHES`).
pub(super) fn nan_exact() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_NAN_EXACT").is_some_and(|v| v == "1"))
}

/// `LARP_CVT_SATURATE=1` (read once; in `crate::SWITCHES`).
pub(super) fn cvt_saturate() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_CVT_SATURATE").is_some_and(|v| v == "1"))
}

/// The float range a conversion to 32-bit integers keeps: the lowest and highest floats
/// inside it, and the integer past its top (`unsigned`: `v_cvt_u32_f32`).
pub(super) fn cvt_bounds(unsigned: bool) -> (f32, f32, u32) {
    if unsigned { (0.0, 4_294_967_040.0, u32::MAX) } else { (-2_147_483_648.0, 2_147_483_520.0, i32::MAX as u32) }
}

/// The ordered predicate of a compare's sense and whether a NaN makes it true; `None` for an
/// unknown `op`. `lg` has no single predicate (`olt | ogt`): its sense is `None`.
fn sense(op: &str) -> Option<(Option<u8>, bool)> {
    Some(match op {
        "lt" => (Some(pred::OLT), false),
        "eq" => (Some(pred::OEQ), false),
        "le" => (Some(pred::OLE), false),
        "gt" => (Some(pred::OGT), false),
        "ge" => (Some(pred::OGE), false),
        "lg" => (None, false),
        // Not >= is < or unordered, not <> is == or unordered, and so on.
        "nge" => (Some(pred::OLT), true),
        "nlg" => (Some(pred::OEQ), true),
        "ngt" => (Some(pred::OLE), true),
        "nle" => (Some(pred::OGT), true),
        "neq" => (None, true),
        "nlt" => (Some(pred::OGE), true),
        _ => return None,
    })
}

impl Lower<'_> {
    /// `v_cmp_<op>` of the floats `a` and `b` under [`nan_exact`]; `None` for an unknown `op`
    /// (`f` and `tru` are the caller's constants).
    pub(super) fn f32_compare_exact(&mut self, op: &str, a: V, b: V) -> Option<V> {
        let c = self.cur;
        let nan_a = self.is_nan_f32(a);
        let nan_b = self.is_nan_f32(b);
        let nan = self.s.m.bin(c, Bin::Or, nan_a, nan_b);
        let yes = self.s.m.bool(true);
        let no_nan = self.s.m.bin(c, Bin::Xor, nan, yes);
        match op {
            "o" => return Some(no_nan),
            "u" => return Some(nan),
            _ => {}
        }
        let (p, unordered) = sense(op)?;
        let r = match p {
            Some(p) => self.s.m.cmp(c, p, a, b),
            None => {
                let lt = self.s.m.cmp(c, pred::OLT, a, b);
                let gt = self.s.m.cmp(c, pred::OGT, a, b);
                self.s.m.bin(c, Bin::Or, lt, gt)
            }
        };
        Some(if unordered { self.s.m.bin(c, Bin::Or, r, nan) } else { self.s.m.bin(c, Bin::And, r, no_nan) })
    }

    /// The float `a` (already floored or rounded as the instruction asks) converted to a
    /// 32-bit integer under [`cvt_saturate`]: NaN gives 0, below the range its lowest value,
    /// above it the largest integer.
    pub(super) fn cvt_saturated(&mut self, unsigned: bool, a: V) -> V {
        let c = self.cur;
        let op = if unsigned { Cast::FpToUi } else { Cast::FpToSi };
        let (low, high, top) = cvt_bounds(unsigned);
        let nan = self.is_nan_f32(a);
        let (low, high) = (self.s.m.f32(low.to_bits()), self.s.m.f32(high.to_bits()));
        let over = self.s.m.cmp(c, pred::OGT, a, high);
        let t = self.binary(35, a, low);
        let t = self.binary(36, t, high);
        let zero = self.s.m.f32(0);
        let a = self.s.m.select(c, nan, zero, t);
        let r = self.s.m.cast(c, op, a, self.s.t.i32);
        let top = self.s.m.i32(top);
        self.s.m.select(c, over, top, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bounds are the floats nearest the integer range's ends inside it, and every
    /// compare has a sense.
    #[test]
    fn bounds_and_senses() {
        let (lo, hi, top) = cvt_bounds(false);
        assert_eq!(lo as i64, i64::from(i32::MIN));
        assert!(hi as i64 <= i64::from(i32::MAX) && f32::from_bits(hi.to_bits() + 1) as i64 > i64::from(i32::MAX));
        assert_eq!(top, i32::MAX as u32);
        let (lo, hi, top) = cvt_bounds(true);
        assert_eq!(lo, 0.0);
        assert!(hi as u64 <= u64::from(u32::MAX) && f32::from_bits(hi.to_bits() + 1) as u64 > u64::from(u32::MAX));
        assert_eq!(top, u32::MAX);
        for op in ["lt", "eq", "le", "gt", "ge", "lg", "nge", "nlg", "ngt", "nle", "neq", "nlt"] {
            assert!(sense(op).is_some(), "{op}");
        }
        assert!(sense("xx").is_none());
        assert_eq!(sense("nlt"), Some((Some(pred::OGE), true)));
        assert_eq!(sense("lg"), Some((None, false)));
    }
}

//! `LARP_F16_NATIVE`: the console's 16-bit float results, narrowed from the
//! f32 the lowering computes them in, by a shorter sequence that gives the
//! same bits as the emulation (`Lower::f16_bits`) for every input.
//!
//! What the emulation costs: 43 operations per narrowing (round to nearest
//! even; 27 toward zero), most of them the path of results below the
//! smallest normal half (a variable shift with a sticky bit and a tie test),
//! and the infinity, overflow and NaN selects.
//!
//! Why not the host's own 16-bit conversion everywhere (`fptrunc` to `half`,
//! SM 6.2 native 16-bit types): nothing in D3D fixes how it rounds. The translator
//! already found the legacy conversion (`f32tof16`) rounding toward zero on
//! NVIDIA, AMD and WARP where the console rounds to nearest even; whether
//! half denormals survive and which NaN comes out are not fixed either. So a
//! bare native conversion cannot be shown bit-identical for every input, and
//! is not emitted (see `LARP-BUILD-NOTES.md`, 6 Dec, for what would prove it
//! on the card). The short form below uses only operations whose result D3D
//! fixes exactly: integer arithmetic, bit casts, `Round_ne` / `Round_z` (to
//! an integer, exact by definition) and `fptoui` of an integer-valued float
//! under 2^11. It needs no device feature beyond what every translation
//! already needs (SM 6.6).
//!
//! The short form, on `a` = |x| bits:
//! - normal halves: as the emulation, `(a - 0x3800_0000 + 0xFFF + lsb) >> 13`
//!   (toward zero: `(a - 0x3800_0000) >> 13`), an overflow to infinity
//!   (toward zero: to 0x7BFF, infinity itself kept);
//! - below the smallest normal half (a < 0x3880_0000): `fptoui(round(f))`,
//!   with `f` the float whose bits are `a + 0x0C00_0000`: |x| * 2^24 exactly
//!   (the exponent field moved up by 24, never past 136), rounded to an integer
//!   as the mode says; that integer is the half's bits (1024 is the smallest
//!   normal half, 0x400, which is right). An f32 denormal gives a value under
//!   2^-102 there, so 0, as the emulation's flush;
//! - NaN: the emulation's own NaN (the payload's top 10 bits, quieted);
//! - the sign or'ed back.
//!
//! Results that are already a half (`exact`: max, min, med3, max3, min3,
//! floor, ceil, trunc, rndne, with no output modifier; clamp keeps them one)
//! skip the rounding: `(a - 0x3800_0000) >> 13`, and `fptoui(f)` without the
//! round. These equal the emulation for every f32 that is a half, an
//! infinity or a NaN; the f32 those operations give is always one of these
//! (D3D: min/max return an operand, the rounding operations are exact).
//!
//! The host form (this fork, for one machine; [`host`]): to nearest even
//! `fptrunc` to `half` (native 16-bit types, SM 6.2), toward zero DXIL's
//! `LegacyF32ToF16`, each with the emulation's NaN put back by a select
//! (12 and 11 operations instead of 42 and 26). D3D does not fix how either
//! rounds, so it is taken only where a test on the card itself
//! (`card::every_f32_on_the_card`: all 2^32 f32, both roundings, against the
//! emulation run on the same card) found it identical: the cards and drivers
//! of [`PROVEN`]. On the RTX 5080 with driver 621.01 (10 Dec 2026) the bare
//! conversions differed only on NaNs (16,760,830 of the 16,777,214: the
//! driver gives 0x7FFF for every NaN, either sign) and the host form on none. Elsewhere
//! the short form is the default.
//!
//! Modes of `LARP_F16_NATIVE` (read once; part of the shader cache's key,
//! `larp_shader::SWITCHES`, and the host form's choice too, `f16_host_form`):
//! - unset (this fork's default): the host form on a proven card and driver,
//!   else the short form;
//! - `0` / `off`: the emulation (the base project's translation, byte for byte);
//! - `1` / `on` / `short`: the short form at every narrowing (GIMZZY's);
//! - `host`: the host form wherever the card has native 16-bit types, proven or not.
//!
//! The short form is ported from GIMZZY's larp fork v3.0.0 (GPL-3.0-or-later);
//! GIMZZY's `report` (counts by producing operation) is not ported.

use super::bitcode::{Attr, Bin, Cast, V, pred};
use super::shader::Shader;

/// How a 16-bit float result is narrowed from its f32.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum F16Form {
    /// The integer emulation ([`emulated`], 43 operations to nearest even).
    Emulated,
    /// GIMZZY's short form ([`short`], about 23).
    Short,
    /// The host's conversion ([`host`]).
    Host,
}

/// The cards and drivers the host form was proven on (PCI vendor, the driver as its maker
/// shows it): `card::every_f32_on_the_card` found it identical to the emulation for every
/// f32, both roundings. A driver update compiles `fptrunc` anew: until the test is run
/// again on it and its version added here, the short form is taken.
pub const PROVEN: &[(u32, &str)] = &[(0x10DE, "621.01")];

/// The host's driver as its maker shows it (`larp-gpu` sets it with the vendor, before the
/// first translation).
static HOST_DRIVER: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Tells the translator the host card's driver version (NVIDIA's as `621.01`).
pub fn set_host_driver(text: &str) {
    let _ = HOST_DRIVER.set(text.to_owned());
}

/// `LARP_F16_NATIVE` as asked (`None`: unset or unknown, the default).
fn asked() -> Option<F16Form> {
    static ASKED: std::sync::OnceLock<Option<F16Form>> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| parse(std::env::var("LARP_F16_NATIVE").ok().as_deref()))
}

fn parse(v: Option<&str>) -> Option<F16Form> {
    match v?.trim().to_ascii_lowercase().as_str() {
        "0" | "off" => Some(F16Form::Emulated),
        "1" | "on" | "short" => Some(F16Form::Short),
        "host" => Some(F16Form::Host),
        _ => None,
    }
}

/// Whether the host card and driver are among [`PROVEN`].
fn proven(vendor: u32, driver: Option<&str>) -> bool {
    driver.is_some_and(|d| PROVEN.iter().any(|&(v, p)| v == vendor && p == d))
}

/// The form for what is asked and the host.
fn form_for(asked: Option<F16Form>, vendor: u32, driver: Option<&str>) -> F16Form {
    asked.unwrap_or(if proven(vendor, driver) { F16Form::Host } else { F16Form::Short })
}

/// The narrowing every translation now takes ([`F16Form`]; the module comment).
pub fn f16_form() -> F16Form {
    form_for(asked(), super::host_vendor(), HOST_DRIVER.get().map(String::as_str))
}

/// Whether translations narrow by the host's conversion: the shader cache keys on it (it
/// follows from the host's card and driver, which `SWITCHES` does not see).
pub fn f16_host_form() -> bool {
    f16_form() == F16Form::Host
}

/// [`f16_form`] for the start's line.
pub fn f16_form_name() -> &'static str {
    match f16_form() {
        F16Form::Emulated => "emulated (LARP_F16_NATIVE=0)",
        F16Form::Short => "short form",
        F16Form::Host => "host conversion (proven on this card and driver)",
    }
}

/// The f16 of the f32 whose bits are `x` (an i32), in the low 16 bits of an i32, as `form`
/// makes it in block `c`: rounded toward zero (`rtz`) or to nearest even.
pub(super) fn narrow(s: &mut Shader, c: usize, x: V, rtz: bool, form: F16Form) -> V {
    match form {
        F16Form::Emulated => emulated(s, c, x, rtz),
        F16Form::Short => short(s, c, x, rtz, false),
        F16Form::Host => host(s, c, x, rtz),
    }
}

/// The emulation, on the bits `x` (i32): rounded toward zero (`rtz`) or to nearest even.
/// f32 denormals read as zero (they round to a zero either way); an overflow is infinity
/// to nearest, the largest half toward zero; a NaN keeps the top of its payload, quieted
/// (as RDNA2 converts).
pub(super) fn emulated(s: &mut Shader, c: usize, x: V, rtz: bool) -> V {
    let k = |s: &mut Shader, v: u32| s.m.i32(v);
    let (k13, k16, k31) = (k(s, 13), k(s, 16), k(s, 31));
    let t = s.m.bin(c, Bin::LShr, x, k16);
    let m = k(s, 0x8000);
    let sign = s.m.bin(c, Bin::And, t, m);
    let m = k(s, 0x7FFF_FFFF);
    let a = s.m.bin(c, Bin::And, x, m);
    // Normal halves: the exponent rebased, the mantissa rounded.
    let bias = k(s, 0x3800_0000);
    let rebased = s.m.bin(c, Bin::Sub, a, bias);
    let normal = if rtz {
        s.m.bin(c, Bin::LShr, rebased, k13)
    } else {
        let one = k(s, 1);
        let lsb = s.m.bin(c, Bin::LShr, rebased, k13);
        let lsb = s.m.bin(c, Bin::And, lsb, one);
        let half = k(s, 0xFFF);
        let up = s.m.bin(c, Bin::Add, rebased, half);
        let up = s.m.bin(c, Bin::Add, up, lsb);
        s.m.bin(c, Bin::LShr, up, k13)
    };
    let (inf, big) = (k(s, 0x7C00), k(s, if rtz { 0x7BFF } else { 0x7C00 }));
    let over = s.m.cmp(c, pred::IUGE, normal, inf);
    let normal = s.m.select(c, over, big, normal);
    let infinity = k(s, 0x7F80_0000);
    let is_inf = s.m.cmp(c, pred::EQ, a, infinity);
    let normal = s.m.select(c, is_inf, inf, normal);
    // Denormal halves: the mantissa shifted into units of 2^-24.
    let k23 = k(s, 23);
    let e = s.m.bin(c, Bin::LShr, a, k23);
    let k126 = k(s, 126);
    let sh = s.m.bin(c, Bin::Sub, k126, e);
    let far = s.m.cmp(c, pred::IUGT, sh, k31);
    let sh = s.m.select(c, far, k31, sh);
    let (frac, hidden, zero) = (k(s, 0x7F_FFFF), k(s, 0x80_0000), k(s, 0));
    let mant = s.m.bin(c, Bin::And, a, frac);
    let mant = s.m.bin(c, Bin::Or, mant, hidden);
    let f32_denormal = s.m.cmp(c, pred::EQ, e, zero);
    let mant = s.m.select(c, f32_denormal, zero, mant);
    let q = s.m.bin(c, Bin::LShr, mant, sh);
    let den = if rtz {
        q
    } else {
        let one = k(s, 1);
        let s1 = s.m.bin(c, Bin::Sub, sh, one);
        let half = s.m.bin(c, Bin::LShr, mant, s1);
        let half = s.m.bin(c, Bin::And, half, one);
        let below = s.m.bin(c, Bin::Shl, one, s1);
        let below = s.m.bin(c, Bin::Sub, below, one);
        let rest = s.m.bin(c, Bin::And, mant, below);
        let rest = s.m.cmp(c, pred::NE, rest, zero);
        let rest = s.m.cast(c, Cast::ZExt, rest, s.t.i32);
        let lsb = s.m.bin(c, Bin::And, q, one);
        let tie = s.m.bin(c, Bin::Or, rest, lsb);
        let up = s.m.bin(c, Bin::And, half, tie);
        s.m.bin(c, Bin::Add, q, up)
    };
    let min_normal = k(s, 0x3880_0000);
    let small = s.m.cmp(c, pred::IULT, a, min_normal);
    let r = s.m.select(c, small, den, normal);
    let is_nan = s.m.cmp(c, pred::IUGT, a, infinity);
    let payload = s.m.bin(c, Bin::LShr, a, k13);
    let (low10, quiet) = (k(s, 0x3FF), k(s, 0x7E00));
    let payload = s.m.bin(c, Bin::And, payload, low10);
    let nan = s.m.bin(c, Bin::Or, payload, quiet);
    let r = s.m.select(c, is_nan, nan, r);
    s.m.bin(c, Bin::Or, r, sign)
}

/// The short form ([`emulated`]'s result by operations D3D fixes exactly: integers, bit
/// casts, `Round_ne`/`Round_z` to an integer, `fptoui` of an integer under 2^11): the
/// normal halves as there; below the smallest normal half `fptoui(round(|x| * 2^24))`, the
/// product made exactly by adding 24 to the exponent field; the NaN as there. Proof: this
/// module's tests (every half, a sample of f32, every f32 behind `--ignored`, and every f32
/// on the card).
///
/// `exact` (`x` a half already, `Lower::f16_narrow_exact`): no rounding. A half's mantissa
/// has its low 13 bits clear, so the normal shift drops nothing; a half below the smallest
/// normal one times 2^24 is an integer, so `fptoui` needs no rounding; a half is never past
/// the largest one, so only an infinity is one (toward zero too).
pub(super) fn short(s: &mut Shader, c: usize, x: V, rtz: bool, exact: bool) -> V {
    let k = |s: &mut Shader, v: u32| s.m.i32(v);
    let (k13, k16) = (k(s, 13), k(s, 16));
    let t = s.m.bin(c, Bin::LShr, x, k16);
    let m = k(s, 0x8000);
    let sign = s.m.bin(c, Bin::And, t, m);
    let m = k(s, 0x7FFF_FFFF);
    let a = s.m.bin(c, Bin::And, x, m);
    // Normal halves: the exponent rebased, the mantissa rounded.
    let bias = k(s, 0x3800_0000);
    let rebased = s.m.bin(c, Bin::Sub, a, bias);
    let normal = if exact || rtz {
        s.m.bin(c, Bin::LShr, rebased, k13)
    } else {
        let one = k(s, 1);
        let lsb = s.m.bin(c, Bin::LShr, rebased, k13);
        let lsb = s.m.bin(c, Bin::And, lsb, one);
        let half = k(s, 0xFFF);
        let up = s.m.bin(c, Bin::Add, rebased, half);
        let up = s.m.bin(c, Bin::Add, up, lsb);
        s.m.bin(c, Bin::LShr, up, k13)
    };
    let inf = k(s, 0x7C00);
    let over = s.m.cmp(c, pred::IUGE, normal, inf);
    let infinity = k(s, 0x7F80_0000);
    let normal = if rtz && !exact {
        // An overflow is the largest half toward zero; an infinity stays one.
        let big = k(s, 0x7BFF);
        let normal = s.m.select(c, over, big, normal);
        let is_inf = s.m.cmp(c, pred::EQ, a, infinity);
        s.m.select(c, is_inf, inf, normal)
    } else {
        // (to nearest an infinity is past the largest half too)
        s.m.select(c, over, inf, normal)
    };
    // Below the smallest normal half: |x| * 2^24 (exact: the exponent field moved up by
    // 24), rounded to an integer, is the half's bits; an f32 denormal gives 0.
    let scale = k(s, 0x0C00_0000);
    let scaled = s.m.bin(c, Bin::Add, a, scale);
    let f32t = s.t.f32;
    let scaled = s.m.cast(c, Cast::Bitcast, scaled, f32t);
    // (DXIL unary 29 Round_z, 26 Round_ne; none for a half, an integer here already)
    let scaled = if exact {
        scaled
    } else {
        s.op(c, "unary.f32", Attr::ReadNone, f32t, if rtz { 29 } else { 26 }, &[scaled])
    };
    let den = s.m.cast(c, Cast::FpToUi, scaled, s.t.i32);
    let min_normal = k(s, 0x3880_0000);
    let small = s.m.cmp(c, pred::IULT, a, min_normal);
    let r = s.m.select(c, small, den, normal);
    // NaN: the top of its payload, quieted (as the emulation, as RDNA2 converts).
    let is_nan = s.m.cmp(c, pred::IUGT, a, infinity);
    let payload = s.m.bin(c, Bin::LShr, a, k13);
    let (low10, quiet) = (k(s, 0x3FF), k(s, 0x7E00));
    let payload = s.m.bin(c, Bin::And, payload, low10);
    let nan = s.m.bin(c, Bin::Or, payload, quiet);
    let r = s.m.select(c, is_nan, nan, r);
    s.m.bin(c, Bin::Or, r, sign)
}

/// The host's own conversion of the bits `x`: `fptrunc` to `half`, its bits zero-extended.
pub(super) fn host_raw(s: &mut Shader, c: usize, x: V) -> V {
    let (f32t, i32t) = (s.t.f32, s.t.i32);
    let (half, i16t) = (s.m.half(), s.m.int(16));
    let f = s.m.cast(c, Cast::Bitcast, x, f32t);
    let h = s.m.cast(c, Cast::FpTrunc, f, half);
    let h = s.m.cast(c, Cast::Bitcast, h, i16t);
    s.m.cast(c, Cast::ZExt, h, i32t)
}

/// The host form ([`F16Form::Host`]): the host's conversion, its NaN made the emulation's.
/// To nearest even `fptrunc` ([`host_raw`]); toward zero DXIL's `LegacyF32ToF16` (130),
/// which NVIDIA's driver rounds toward zero. On the proven card (`card::every_f32_on_the_card`)
/// both give the emulation's bits for every f32 that is no NaN (denormal halves, f32
/// denormals, ties to even, overflows and infinities included); a NaN comes out as the
/// canonical 0x7FFF whatever its sign, where the console keeps the sign and the top of the
/// payload, quieted: a select puts the emulation's NaN back (`fcmp uno` and six integer
/// operations).
pub(super) fn host(s: &mut Shader, c: usize, x: V, rtz: bool) -> V {
    let h = if rtz {
        let f = s.m.cast(c, Cast::Bitcast, x, s.t.f32);
        s.op(c, "legacyF32ToF16", Attr::ReadNone, s.t.i32, 130, &[f])
    } else {
        host_raw(s, c, x)
    };
    let f = s.m.cast(c, Cast::Bitcast, x, s.t.f32);
    let is_nan = s.m.cmp(c, pred::UNO, f, f);
    let (k13, k16, low10, sign_bit, quiet) =
        (s.m.i32(13), s.m.i32(16), s.m.i32(0x3FF), s.m.i32(0x8000), s.m.i32(0x7E00));
    let payload = s.m.bin(c, Bin::LShr, x, k13);
    let payload = s.m.bin(c, Bin::And, payload, low10);
    let sign = s.m.bin(c, Bin::LShr, x, k16);
    let sign = s.m.bin(c, Bin::And, sign, sign_bit);
    let nan = s.m.bin(c, Bin::Or, sign, quiet);
    let nan = s.m.bin(c, Bin::Or, nan, payload);
    s.m.select(c, is_nan, nan, h)
}

#[cfg(test)]
pub(crate) mod model {
    pub fn emulated(x: u32, rtz: bool) -> u32 {
        let t = x >> 16;
        let sign = t & 0x8000;
        let a = x & 0x7FFF_FFFF;
        let rebased = a.wrapping_sub(0x3800_0000);
        let normal = if rtz {
            rebased >> 13
        } else {
            let lsb = (rebased >> 13) & 1;
            let up = rebased.wrapping_add(0xFFF).wrapping_add(lsb);
            up >> 13
        };
        let (inf, big) = (0x7C00, if rtz { 0x7BFF } else { 0x7C00 });
        let normal = if normal >= inf { big } else { normal };
        let normal = if a == 0x7F80_0000 { inf } else { normal };
        let e = a >> 23;
        let s = 126u32.wrapping_sub(e);
        let s = if s > 31 { 31 } else { s };
        let mant = (a & 0x7F_FFFF) | 0x80_0000;
        let mant = if e == 0 { 0 } else { mant };
        let q = mant.wrapping_shr(s);
        let den = if rtz {
            q
        } else {
            let s1 = s.wrapping_sub(1);
            let half = mant.wrapping_shr(s1) & 1;
            let below = 1u32.wrapping_shl(s1).wrapping_sub(1);
            let rest = u32::from(mant & below != 0);
            let lsb = q & 1;
            let tie = rest | lsb;
            let up = half & tie;
            q.wrapping_add(up)
        };
        let small = a < 0x3880_0000;
        let r = if small { den } else { normal };
        let is_nan = a > 0x7F80_0000;
        let nan = ((a >> 13) & 0x3FF) | 0x7E00;
        let r = if is_nan { nan } else { r };
        r | sign
    }

    pub fn short(x: u32, rtz: bool, exact: bool) -> u32 {
        let t = x >> 16;
        let sign = t & 0x8000;
        let a = x & 0x7FFF_FFFF;
        let rebased = a.wrapping_sub(0x3800_0000);
        let normal = if exact || rtz {
            rebased >> 13
        } else {
            let lsb = (rebased >> 13) & 1;
            let up = rebased.wrapping_add(0xFFF).wrapping_add(lsb);
            up >> 13
        };
        let inf = 0x7C00;
        let over = normal >= inf;
        let normal = if rtz && !exact {
            let big = if over { 0x7BFF } else { normal };
            if a == 0x7F80_0000 { inf } else { big }
        } else if over {
            inf
        } else {
            normal
        };
        let f = f32::from_bits(a.wrapping_add(0x0C00_0000));
        let f = if exact {
            f
        } else if rtz {
            f.trunc()
        } else {
            f.round_ties_even()
        };
        let den = f as u32;
        let small = a < 0x3880_0000;
        let r = if small { den } else { normal };
        let is_nan = a > 0x7F80_0000;
        let nan = ((a >> 13) & 0x3FF) | 0x7E00;
        let r = if is_nan { nan } else { r };
        r | sign
    }
}

#[cfg(test)]
mod tests {
    use super::model::{emulated, short};
    use super::{F16Form, form_for, parse};

    #[test]
    fn the_switch_parses_or_stays_default() {
        assert_eq!(parse(None), None);
        assert_eq!(parse(Some("report")), None);
        assert_eq!(parse(Some("0")), Some(F16Form::Emulated));
        assert_eq!(parse(Some(" off")), Some(F16Form::Emulated));
        assert_eq!(parse(Some(" 1 ")), Some(F16Form::Short));
        assert_eq!(parse(Some("on")), Some(F16Form::Short));
        assert_eq!(parse(Some("short")), Some(F16Form::Short));
        assert_eq!(parse(Some("HOST")), Some(F16Form::Host));
    }

    /// The default: the host form only on a proven card and driver; what is asked wins.
    #[test]
    fn the_host_form_only_where_proven() {
        let (nv, amd) = (0x10DE, 0x1002);
        assert_eq!(form_for(None, nv, Some("621.01")), F16Form::Host);
        assert_eq!(form_for(None, nv, Some("622.00")), F16Form::Short);
        assert_eq!(form_for(None, nv, None), F16Form::Short);
        assert_eq!(form_for(None, amd, Some("621.01")), F16Form::Short);
        assert_eq!(form_for(None, 0, None), F16Form::Short);
        assert_eq!(form_for(Some(F16Form::Emulated), nv, Some("621.01")), F16Form::Emulated);
        assert_eq!(form_for(Some(F16Form::Host), amd, None), F16Form::Host);
    }

    /// The f32 of half `h`, exactly, built in f64 (independent of both forms).
    fn widen(h: u32) -> u32 {
        let sign = (h & 0x8000) << 16;
        let e = (h >> 10) & 0x1F;
        let m = h & 0x3FF;
        if e == 0x1F {
            return sign | 0x7F80_0000 | m << 13;
        }
        let v = if e == 0 {
            f64::from(m) * 2f64.powi(-24)
        } else {
            f64::from(m + 1024) * 2f64.powi(e as i32 - 25)
        };
        (v as f32).to_bits() | sign
    }

    /// IEEE binary16 of the f32 `x`, from its exact value in f64: to nearest
    /// even, or toward zero (`rtz`: an overflow gives the largest half). As the
    /// console narrows: an f32 denormal reads as zero; a NaN keeps the top of
    /// its payload, quieted.
    fn ieee(x: u32, rtz: bool) -> u32 {
        let sign = (x >> 16) & 0x8000;
        let a = x & 0x7FFF_FFFF;
        if a > 0x7F80_0000 {
            return sign | 0x7E00 | ((a >> 13) & 0x3FF);
        }
        if a == 0x7F80_0000 {
            return sign | 0x7C00;
        }
        if a < 0x80_0000 {
            return sign;
        }
        sign | ieee_magnitude(f64::from(f32::from_bits(a)), rtz)
    }

    /// The binary16 bits of a finite `v >= 0` (no sign), rounded once from `v`.
    fn ieee_magnitude(v: f64, rtz: bool) -> u32 {
        let sign = 0;
        if v.is_infinite() {
            return 0x7C00;
        }
        let round = |q: f64| if rtz { q.trunc() } else { q.round_ties_even() };
        if v < 2f64.powi(-14) {
            return sign | round(v * 2f64.powi(24)) as u32;
        }
        let mut e = v.log2().floor() as i32;
        // (log2 of a value just under a power of two may round up)
        if 2f64.powi(e) > v {
            e -= 1;
        }
        let mut m = round(v / 2f64.powi(e - 10)) as u32;
        if m == 2048 {
            m = 1024;
            e += 1;
        }
        if e > 15 {
            return sign | if rtz { 0x7BFF } else { 0x7C00 };
        }
        sign | ((e + 15) as u32) << 10 | (m - 1024)
    }

    /// Every half, widened, narrows back to itself in every form; NaNs as the console's.
    #[test]
    fn every_half_round_trips_in_every_form() {
        for h in 0..=0xFFFFu32 {
            let x = widen(h);
            let nan = (h & 0x7FFF) > 0x7C00;
            let want = if nan { (h & 0x8000) | 0x7E00 | (h & 0x3FF) } else { h };
            for rtz in [false, true] {
                assert_eq!(ieee(x, rtz), want, "reference h={h:#06x} rtz={rtz}");
                assert_eq!(emulated(x, rtz), want, "emulation h={h:#06x} rtz={rtz}");
                assert_eq!(short(x, rtz, false), want, "short h={h:#06x} rtz={rtz}");
                assert_eq!(short(x, rtz, true), want, "short exact h={h:#06x} rtz={rtz}");
            }
        }
    }

    /// A fixed sample of f32 bit patterns: every top 19 bits (sign, exponent,
    /// top 10 mantissa bits) with the low 13 bits at the rounding edges and
    /// two pseudo-random values.
    fn sample() -> impl Iterator<Item = u32> {
        const LOW: [u32; 12] = [0, 1, 0x7FF, 0x800, 0x801, 0xFFE, 0xFFF, 0x1000, 0x1001, 0x17FF, 0x1800, 0x1FFF];
        let mut seed = 0x9E37_79B9u32;
        (0..1u32 << 19).flat_map(move |hi| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let r = seed >> 19;
            LOW.iter().copied().chain([r, r ^ 0x1555]).map(move |lo| hi << 13 | lo)
        })
    }

    /// The emulation is IEEE (to nearest even and toward zero) and the short
    /// form is the emulation, bit for bit, on the sample.
    #[test]
    fn sampled_f32_short_form_is_the_emulation_is_ieee() {
        for x in sample() {
            for rtz in [false, true] {
                let e = emulated(x, rtz);
                assert_eq!(e, ieee(x, rtz), "emulation vs IEEE x={x:#010x} rtz={rtz}");
                assert_eq!(short(x, rtz, false), e, "short vs emulation x={x:#010x} rtz={rtz}");
            }
        }
    }

    /// The exact form equals the emulation on every NaN payload (sampled) and infinity.
    #[test]
    fn exact_form_on_nans_and_infinities() {
        for m in (1..0x80_0000u32).step_by(7).chain([0x40_0000, 0x7F_FFFF, 0x1FFF, 0x2000]) {
            for s in [0, 0x8000_0000] {
                let x = s | 0x7F80_0000 | m;
                for rtz in [false, true] {
                    assert_eq!(short(x, rtz, true), emulated(x, rtz), "x={x:#010x} rtz={rtz}");
                }
            }
        }
        for x in [0x7F80_0000u32, 0xFF80_0000] {
            for rtz in [false, true] {
                assert_eq!(short(x, rtz, true), emulated(x, rtz));
            }
        }
    }

    /// Per producing operation: f32 results made as the lowering makes them
    /// (from halves, in f32), narrowed by both forms; the IEEE half operation
    /// on the exact values for sums, differences and products.
    #[test]
    fn per_operation_kind_sampled() {
        let f = |h: u32| f32::from_bits(widen(h));
        let mut seed = 0x1234_5678u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 16
        };
        for _ in 0..400_000 {
            let (ha, hb, hc) = (next(), next(), next());
            let (a, b, c) = (f(ha), f(hb), f(hc));
            let nan_in = [ha, hb, hc].iter().any(|h| (h & 0x7FFF) > 0x7C00);
            let rounded: [(&str, f32); 7] = [
                ("v_add_f16", a + b),
                ("v_sub_f16", a - b),
                ("v_mul_f16", a * b),
                ("v_fma_f16", a.mul_add(b, c)),
                ("v_mad_f16", a * b + c),
                ("v_rcp_f16", 1.0 / a),
                ("v_sqrt_f16", a.abs().sqrt()),
            ];
            for (kind, r) in rounded {
                let x = r.to_bits();
                for rtz in [false, true] {
                    assert_eq!(short(x, rtz, false), emulated(x, rtz), "{kind} x={x:#010x} rtz={rtz}");
                }
                // Sums, differences and products of halves are exact in f64; f32 holds
                // 2 x 11 + 2 bits, so its rounding then ours is the IEEE half result.
                if !nan_in && matches!(kind, "v_add_f16" | "v_sub_f16" | "v_mul_f16") {
                    let (a, b) = (f64::from(a), f64::from(b));
                    let exact = match kind {
                        "v_add_f16" => a + b,
                        "v_sub_f16" => a - b,
                        _ => a * b,
                    };
                    if !exact.is_nan() {
                        let s = if exact.is_sign_negative() { 0x8000 } else { 0 };
                        let want = s | ieee_magnitude(exact.abs(), false);
                        assert_eq!(short(x, false, false), want, "{kind} IEEE x={x:#010x}");
                    }
                }
            }
            let exact_kinds: [(&str, f32); 7] = [
                ("v_max_f16", a.max(b)),
                ("v_min_f16", a.min(b)),
                ("v_med3_f16", a.max(b).min(a.min(b).max(c))),
                ("v_trunc_f16", a.trunc()),
                ("v_floor_f16", a.floor()),
                ("v_ceil_f16", a.ceil()),
                ("v_rndne_f16", a.round_ties_even()),
            ];
            for (kind, r) in exact_kinds {
                let x = r.to_bits();
                for rtz in [false, true] {
                    let e = emulated(x, rtz);
                    assert_eq!(short(x, rtz, true), e, "{kind} exact x={x:#010x} rtz={rtz}");
                    assert_eq!(short(x, rtz, false), e, "{kind} x={x:#010x} rtz={rtz}");
                }
            }
            // Any f32 (v_cvt_f16_f32, d16 loads, interpolation, v_cvt_pkrtz toward zero).
            let any = next() << 16 | next();
            for rtz in [false, true] {
                assert_eq!(short(any, rtz, false), emulated(any, rtz), "any x={any:#010x} rtz={rtz}");
            }
        }
    }

    /// Every f32 bit pattern, both roundings: `cargo test --release -p larp-shader
    /// -- --ignored f16_every_f32`.
    #[test]
    #[ignore = "2^32 inputs; run with --release"]
    fn f16_every_f32() {
        for x in 0..=u32::MAX {
            for rtz in [false, true] {
                assert_eq!(short(x, rtz, false), emulated(x, rtz), "x={x:#010x} rtz={rtz}");
            }
        }
    }
}

/// The narrowings on the card itself: every f32, both roundings, each form against the
/// emulation run in the same program (integer operations only, which D3D fixes exactly;
/// the short form's agreement with it on the card closes the loop to the CPU models of
/// the tests above, `f16_every_f32`).
#[cfg(all(test, windows))]
pub(crate) mod card {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::core::Interface;

    use super::{F16Form, PROVEN, emulated, narrow};
    use crate::emit::bitcode::{Attr, Bin, Cast, Term, V, pred};
    use crate::emit::host::{GPU_TEST_LOCK, Host};
    use crate::emit::shader::Shader;
    use crate::emit::{HostShader, UserData};
    use crate::native::{HwStage, RootType};

    /// Mismatch classes: NaN in; below the smallest normal half (f32 denormals included);
    /// at or past the overflow edge (65520, infinity included); the other normals.
    const CLASSES: [&str; 4] = ["nan", "small", "overflow", "normal"];
    /// Samples kept per class.
    const KEEP: u32 = 16;
    /// Bytes of the result buffer: 4 counters, then `KEEP` samples of 4 dwords per class.
    const OUT: u64 = 64 + 4 * KEEP as u64 * 16;

    /// A compute program of 256-thread groups: `x` = thread x | thread y << 16 | user data 0
    /// << 24; where `form(x)` is not `want(x)`, counts it by class and keeps the first
    /// samples (`x`, got, want).
    fn sweep_program(
        form: &dyn Fn(&mut Shader, usize, V) -> V,
        want: &dyn Fn(&mut Shader, usize, V) -> V,
    ) -> (HostShader, bool) {
        let mut s = Shader::new(false);
        s.threads = Some([256, 1, 1]);
        s.user_data = 4;
        let b = s.entry;
        let (i32t, zero) = (s.t.i32, s.m.i32(0));
        let h_ud = s.user_data_handle();
        let h_out = s.root_uav_handle(0);
        let row = s.op(b, "cbufferLoadLegacy.i32", Attr::ReadOnly, s.t.cbuf_ret, 59, &[h_ud, zero]);
        let batch = s.m.extract(b, row, 0);
        let (c0, c1) = (s.m.i32(0), s.m.i32(1));
        let tx = s.op(b, "threadId.i32", Attr::ReadNone, i32t, 93, &[c0]);
        let ty = s.op(b, "threadId.i32", Attr::ReadNone, i32t, 93, &[c1]);
        let (k16, k24) = (s.m.i32(16), s.m.i32(24));
        let hi = s.m.bin(b, Bin::Shl, ty, k16);
        let top = s.m.bin(b, Bin::Shl, batch, k24);
        let x = s.m.bin(b, Bin::Or, tx, hi);
        let x = s.m.bin(b, Bin::Or, x, top);
        let got = form(&mut s, b, x);
        let w = want(&mut s, b, x);
        let half = s.m.uses_half();
        let bad = s.m.cmp(b, pred::NE, got, w);
        let (count, keep, done) = (s.m.new_block(), s.m.new_block(), s.m.new_block());
        s.m.terminate(b, Term::CondBr(bad, count, done));
        // The class: 0 NaN, 1 small, 2 overflow, 3 normal.
        let mag = s.m.i32(0x7FFF_FFFF);
        let a = s.m.bin(count, Bin::And, x, mag);
        let (inf, edge, min_normal) = (s.m.i32(0x7F80_0000), s.m.i32(0x477F_F000), s.m.i32(0x3880_0000));
        let nan = s.m.cmp(count, pred::IUGT, a, inf);
        let small = s.m.cmp(count, pred::IULT, a, min_normal);
        let over = s.m.cmp(count, pred::IUGE, a, edge);
        let (k0, k1, k2, k3) = (s.m.i32(0), s.m.i32(1), s.m.i32(2), s.m.i32(3));
        let class = s.m.select(count, over, k2, k3);
        let class = s.m.select(count, small, k1, class);
        let class = s.m.select(count, nan, k0, class);
        let four = s.m.i32(4);
        let at = s.m.bin(count, Bin::Mul, class, four);
        let undef = s.m.undef(i32t);
        // atomicBinOp Add (0) on the class's counter: the slot.
        let slot = s.op(count, "atomicBinOp.i32", Attr::NoUnwind, i32t, 78, &[h_out, k0, at, undef, undef, k1]);
        let kept = s.m.i32(KEEP);
        let room = s.m.cmp(count, pred::IULT, slot, kept);
        s.m.terminate(count, Term::CondBr(room, keep, done));
        let index = s.m.bin(keep, Bin::Mul, class, kept);
        let index = s.m.bin(keep, Bin::Add, index, slot);
        let sixteen = s.m.i32(16);
        let off = s.m.bin(keep, Bin::Mul, index, sixteen);
        let base = s.m.i32(64);
        let off = s.m.bin(keep, Bin::Add, off, base);
        let mask = s.m.i8(0xF);
        s.op(keep, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[h_out, off, undef, x, got, w, zero, mask, four]);
        s.m.terminate(keep, Term::Br(done));
        s.m.terminate(done, Term::Ret);
        let dxil = s.finish();
        (program(dxil), half)
    }

    pub(crate) fn program(dxil: Vec<u8>) -> HostShader {
        HostShader {
            stage: HwStage::Cs,
            dxil,
            user_data: (0..4).map(|i| UserData { index: i, slot: 0, root: RootType::Constants, dword: i }).collect(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: vec![0],
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            direct_constants: Vec::new(),
        }
    }

    fn buffer(device: &ID3D12Device, bytes: u64, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let props = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: if heap == D3D12_HEAP_TYPE_DEFAULT {
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
            } else {
                D3D12_RESOURCE_FLAG_NONE
            },
            ..Default::default()
        };
        let mut r: Option<ID3D12Resource> = None;
        // SAFETY: a valid buffer description and out pointer.
        unsafe { device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r) }
            .expect("CreateCommittedResource");
        r.expect("buffer")
    }

    /// Runs `program` once per batch (user data 0 = the batch) over `groups`, into a zeroed
    /// buffer of `bytes`, and reads the buffer back.
    pub(crate) fn run(host: &Host, program: &HostShader, batches: u32, groups: [u32; 2], bytes: u64) -> Vec<u32> {
        let (root, pso) = host.compute_pipeline(program).expect("compute pipeline");
        let device = &host.device;
        // SAFETY: plain D3D12 calls; every buffer lives until the fence is passed.
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .expect("queue");
            let alloc: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("allocator");
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).expect("list");
            // (A committed default-heap buffer starts zeroed.)
            let out = buffer(device, bytes, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let back = buffer(device, bytes, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            list.SetComputeRootSignature(&root);
            list.SetPipelineState(&pso);
            list.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
            for batch in 0..batches {
                list.SetComputeRoot32BitConstants(0, 4, [batch, 0, 0, 0].as_ptr().cast(), 0);
                list.Dispatch(groups[0], groups[1], 1);
            }
            let barrier = D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                        // SAFETY: a borrowed pointer the barrier never releases.
                        pResource: std::mem::transmute_copy(&out),
                        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                        StateBefore: D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                        StateAfter: D3D12_RESOURCE_STATE_COPY_SOURCE,
                    }),
                },
            };
            list.ResourceBarrier(&[barrier]);
            list.CopyBufferRegion(&back, 0, &out, 0, bytes);
            list.Close().expect("close");
            queue.ExecuteCommandLists(&[Some(list.cast().expect("list"))]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("fence");
            queue.Signal(&fence, 1).expect("signal");
            let start = std::time::Instant::now();
            while fence.GetCompletedValue() < 1 {
                if let Err(e) = device.GetDeviceRemovedReason() {
                    panic!("device removed: {e}");
                }
                assert!(start.elapsed().as_secs() < 300, "the sweep did not finish");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let mut p = std::ptr::null_mut();
            back.Map(0, None, Some(&mut p)).expect("map");
            let words = std::slice::from_raw_parts(p.cast::<u32>(), (bytes / 4) as usize).to_vec();
            back.Unmap(0, None);
            words
        }
    }

    struct Sweep {
        counts: [u32; 4],
        samples: Vec<(usize, [u32; 3])>,
    }

    impl Sweep {
        fn total(&self) -> u64 {
            self.counts.iter().map(|&c| u64::from(c)).sum()
        }
        fn say(&self, name: &str) -> String {
            let mut t = format!("{name}: {} differ", self.total());
            for (class, n) in CLASSES.iter().zip(self.counts) {
                if n > 0 {
                    t += &format!(", {class} {n}");
                }
            }
            for (class, [x, got, want]) in self.samples.iter().take(24) {
                t += &format!("\n    {} x={x:#010x} got={got:#06x} want={want:#06x}", CLASSES[*class]);
            }
            t
        }
    }

    /// Every f32 (256 batches of 2^24) through `form`, against `want`.
    fn sweep(host: &Host, form: &dyn Fn(&mut Shader, usize, V) -> V, want: &dyn Fn(&mut Shader, usize, V) -> V) -> Sweep {
        let (program, _) = sweep_program(form, want);
        let words = run(host, &program, 256, [256, 256], OUT);
        let counts = [words[0], words[1], words[2], words[3]];
        let mut samples = Vec::new();
        for (class, &n) in counts.iter().enumerate() {
            for k in 0..n.min(KEEP) as usize {
                let at = 16 + (class * KEEP as usize + k) * 4;
                samples.push((class, [words[at], words[at + 1], words[at + 2]]));
            }
        }
        Sweep { counts, samples }
    }

    /// The card's driver as NVIDIA shows it (`larp-gpu`'s `vendor::driver_text`), its vendor,
    /// device id and whether it has native 16-bit shader operations.
    fn card(host: &Host) -> (u32, u32, String, bool) {
        // SAFETY: plain DXGI and D3D12 queries with valid out pointers.
        unsafe {
            let adapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
                .and_then(|f| f.EnumAdapterByLuid::<IDXGIAdapter1>(host.device.GetAdapterLuid()))
                .expect("adapter");
            let desc = adapter.GetDesc1().expect("adapter description");
            let umd = adapter.CheckInterfaceSupport(&IDXGIDevice::IID).unwrap_or(0) as u64;
            let [a, b, c, d] = [48, 32, 16, 0].map(|s| (umd >> s) as u16);
            let driver = if desc.VendorId == 0x10DE {
                let n = u32::from(c % 10) * 10_000 + u32::from(d);
                format!("{}.{:02}", n / 100, n % 100)
            } else {
                format!("{a}.{b}.{c}.{d}")
            };
            let mut o4 = D3D12_FEATURE_DATA_D3D12_OPTIONS4::default();
            let native16 = host
                .device
                .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS4, (&raw mut o4).cast(), size_of_val(&o4) as u32)
                .is_ok()
                && o4.Native16BitShaderOpsSupported.as_bool();
            (desc.VendorId, desc.DeviceId, driver, native16)
        }
    }

    /// Operations per narrowing (instructions the form makes; constants are none).
    fn ops(form: F16Form, rtz: bool) -> usize {
        let mut s = Shader::new(false);
        let b = s.entry;
        let x = s.m.i32(0x1234_5678);
        let f = s.m.cast(b, Cast::Bitcast, x, s.t.f32);
        let x = s.m.cast(b, Cast::Bitcast, f, s.t.i32);
        let before = s.m.inst_count();
        narrow(&mut s, b, x, rtz, form);
        s.m.inst_count() - before
    }

    /// Every f32, both roundings, on the hardware device (skipped without one: WARP would
    /// take hours): the short form must be the emulation everywhere; the host form must be
    /// on a card and driver of [`PROVEN`] (elsewhere it is said, not asserted). WARP is not
    /// asked.
    #[test]
    fn every_f32_on_the_card() {
        let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if std::env::var("LARP_WARP").is_ok_and(|v| v == "1") {
            eprintln!("every_f32_on_the_card: WARP asked; skipped");
            return;
        }
        let host = match Host::new() {
            Ok(h) => h,
            Err(e) => {
                eprintln!("every_f32_on_the_card: no hardware SM 6.6 device ({e}); skipped");
                return;
            }
        };
        let (vendor, device, driver, native16) = card(&host);
        let proven = PROVEN.iter().any(|&(v, d)| v == vendor && d == driver);
        eprintln!("card: vendor {vendor:#06x} device {device:#06x} driver {driver}; native 16-bit {native16}; proven {proven}");
        for form in [F16Form::Emulated, F16Form::Short, F16Form::Host] {
            eprintln!("ops {form:?}: to nearest even {}, toward zero {}", ops(form, false), ops(form, true));
        }
        // The host form's program declares native 16-bit types: dxil.dll's word on it, where
        // there is one (the runtime takes the layer's own hash; the validator is not asked in play).
        let dll = crate::emit::validator::Validator::default_path();
        if dll.is_some() || std::env::var_os("LARP_DXIL").is_some() {
            let mut v = crate::emit::validator::Validator::load(dll.as_deref()).expect("dxil.dll");
            for rtz in [false, true] {
                let want = move |s: &mut Shader, c: usize, x: V| emulated(s, c, x, rtz);
                let (mut p, half) =
                    sweep_program(&move |s: &mut Shader, c: usize, x: V| narrow(s, c, x, rtz, F16Form::Host), &want);
                assert_eq!(half, !rtz, "a half type only to nearest even");
                v.validate(&mut p.dxil).unwrap_or_else(|e| panic!("dxil.dll refuses the host form (rtz {rtz}): {e}"));
            }
            eprintln!("dxil.dll accepts the host form's programs");
        }
        let mut report = Vec::new();
        let mut failed = Vec::new();
        for rtz in [false, true] {
            let mode = if rtz { "toward zero" } else { "to nearest even" };
            let want = move |s: &mut Shader, c: usize, x: V| emulated(s, c, x, rtz);
            let start = std::time::Instant::now();
            let short = sweep(&host, &move |s: &mut Shader, c: usize, x: V| narrow(s, c, x, rtz, F16Form::Short), &want);
            report.push(format!("{} ({} ms)", short.say(&format!("short, {mode}")), start.elapsed().as_millis()));
            if short.total() != 0 {
                failed.push(format!("short, {mode}"));
            }
            if !native16 {
                continue;
            }
            for (name, f) in candidates(rtz) {
                let start = std::time::Instant::now();
                let r = sweep(&host, &*f, &want);
                report.push(format!("{} ({} ms)", r.say(&format!("{name}, {mode}")), start.elapsed().as_millis()));
            }
            let start = std::time::Instant::now();
            let host_form = sweep(&host, &move |s: &mut Shader, c: usize, x: V| narrow(s, c, x, rtz, F16Form::Host), &want);
            report.push(format!("{} ({} ms)", host_form.say(&format!("HOST FORM, {mode}")), start.elapsed().as_millis()));
            if proven && host_form.total() != 0 {
                failed.push(format!("host form, {mode}"));
            }
        }
        eprintln!("{}", report.join("\n"));
        assert!(failed.is_empty(), "not the emulation on this card: {failed:?}");
    }

    type Form = Box<dyn Fn(&mut Shader, usize, V) -> V>;

    /// Other conversions the host has, said for the record (not asserted).
    fn candidates(rtz: bool) -> Vec<(&'static str, Form)> {
        let _ = rtz;
        vec![
            ("fptrunc bare", Box::new(|s: &mut Shader, c: usize, x: V| super::host_raw(s, c, x)) as Form),
            (
                "legacyF32ToF16 bare",
                Box::new(|s: &mut Shader, c: usize, x: V| {
                    let f = s.m.cast(c, Cast::Bitcast, x, s.t.f32);
                    s.op(c, "legacyF32ToF16", Attr::ReadNone, s.t.i32, 130, &[f])
                }),
            ),
        ]
    }
}

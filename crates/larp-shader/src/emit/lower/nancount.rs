//! NaNs: which programs store them (`LARP_NAN_COUNT=1`) and a scrub for named programs
//! (`LARP_NAN_SCRUB`), both off unless set. A port of the earlier DILIH runtime's
//! `DILIH_NAN_METER` / `DILIH_NAN_SCRUB` (b497c91dd), made for larp's program hashes.
//!
//! - `LARP_NAN_COUNT=1`: every translated pixel program's float colour export and every image
//!   store of floats counts, where a channel it stores is a NaN, one in each of its program's two
//!   dwords of the root UAV `u<SLOT_NAN_COUNTS> space1` ([`slots`]: two tables of
//!   [`NAN_TABLE`] dwords, indexed by two separate parts of the hash a program is known by); the
//!   host reads them and names the programs (`crate::nancount` in larp-gpu): a program's count is
//!   the smaller of its two, so a program that only shares one of them with another counts
//!   nothing it did not store (both shared: about 1 in 2,700 for 20,000 programs). Only
//!   lanes that store a NaN touch the counters.
//! - `LARP_NAN_SCRUB=<hash or name>[,...]` or `auto`: in the programs named (16 hex digits: the
//!   hash a program is known by; anything else: a part of a program name in its container;
//!   `auto`: DILIH's two, `CS_ScreenSpaceBentConesCheckerboard` and `PS_Trail_Static_Geo`), a
//!   NaN is stopped where a float operation makes it: a multiply-add whose result is NaN gives its
//!   addend (a NaN addend: 0), any other operation that can make one from numbers (products, sums,
//!   `v_rsq`, `v_sqrt`, `v_log`, `v_sin`, `v_cos`, `v_fract`, the division steps) gives 0, and an
//!   image store of a NaN stores 0.5 (the bent cones pass's "no vector", `0.5 * v + 0.5`).
//!   Numbers and infinities are left exactly as they were. Why: DILIH's run AO103 found the bent
//!   cones pass writing about 16,800 NaNs a frame (`0 * inf` in `fma(w * v, rsq(|v|^2), sum)`
//!   where a neighbour left a zero vector), dark smudges where they spread, and the trail decals
//!   15 to 45 (black specks).
//!
//! Both are in `crate::SWITCHES`, so the shader cache keys on them. A part of `Lower` kept in its
//! own file to keep `lower.rs` under the repository's file size limit.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The root UAV the counts go to (`u247 space1`; the slots above are the host's own).
pub const SLOT_NAN_COUNTS: u8 = 247;
/// Dwords of each of the two tables of counts ([`slots`]); the buffer holds both.
pub const NAN_TABLE: u32 = 1 << 20;

/// `LARP_NAN_SCRUB=auto`'s names.
const AUTO: [&str; 2] = ["CS_ScreenSpaceBentConesCheckerboard", "PS_Trail_Static_Geo"];
/// What a scrubbed program's image store holds where its value is NaN.
const NEUTRAL: f32 = 0.5;

/// `LARP_NAN_COUNT=1` (read once; in `crate::SWITCHES`).
pub fn nan_count_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_NAN_COUNT").is_some_and(|v| v == "1"))
}

/// A program's two dwords among the counts: in the first table by the hash's low bits, in the
/// second (from [`NAN_TABLE`] on) by its top bits.
pub fn slots(hash: u64) -> [u32; 2] {
    let t = u64::from(NAN_TABLE);
    [(hash % t) as u32, (t + (hash >> 40) % t) as u32]
}

/// `LARP_NAN_SCRUB`'s entries (`auto` expanded); empty when unset or `0`. Pure, for testing.
fn parse_list(value: Option<&str>) -> Vec<String> {
    match value.map(str::trim) {
        None | Some("" | "0") => Vec::new(),
        Some(v) => v
            .split(',')
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .flat_map(|e| if e.eq_ignore_ascii_case("auto") { AUTO.map(str::to_owned).to_vec() } else { vec![e.to_owned()] })
            .collect(),
    }
}

fn scrub_list() -> &'static [String] {
    static LIST: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| parse_list(std::env::var("LARP_NAN_SCRUB").ok().as_deref()))
}

/// Whether `list` names the program with hash `hash` whose container is `raw`. Pure, for testing.
fn named(list: &[String], hash: u64, raw: &[u8]) -> bool {
    list.iter().any(|e| {
        if e.len() == 16 && e.bytes().all(|b| b.is_ascii_hexdigit()) {
            u64::from_str_radix(e, 16).is_ok_and(|h| h == hash)
        } else {
            raw.windows(e.len()).any(|w| w == e.as_bytes())
        }
    })
}

thread_local! {
    /// Whether the program being emitted on this thread is scrubbed ([`enter`]).
    static SCRUB: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Restores the scrub flag that held before [`enter`] when dropped.
pub(in crate::emit) struct Entered(bool);

impl Drop for Entered {
    fn drop(&mut self) {
        SCRUB.set(self.0);
    }
}

/// Notes whether the program with hash `hash` and container `raw`, about to be emitted on this
/// thread, is scrubbed, until the result is dropped.
pub(in crate::emit) fn enter(hash: u64, raw: &[u8]) -> Entered {
    let list = scrub_list();
    let on = !list.is_empty() && named(list, hash, raw);
    Entered(SCRUB.replace(on))
}

fn scrub_here() -> bool {
    SCRUB.get()
}

/// Whether the VALU instruction `name`, writing an f32, can make a NaN from numbers (and is
/// scrubbed). Not the legacy product (0 times anything is 0), the reciprocal, moves, selects,
/// maximums, minimums, medians, roundings or conversions: those only pass a NaN on.
fn makes_nan(name: &str) -> bool {
    const MAKERS: [&str; 14] = [
        "v_mul_f32", "v_mad", "v_mac", "v_fma", "v_add_f32", "v_sub_f32", "v_subrev_f32", "v_rsq_", "v_sqrt_", "v_log_",
        "v_sin_", "v_cos_", "v_fract_", "v_div_",
    ];
    MAKERS.iter().any(|m| name.starts_with(m))
}

impl Lower<'_> {
    /// (`LARP_NAN_SCRUB`) A multiply-add's result `r` with its addend where `r` is NaN (0 for a
    /// NaN addend); `r` itself elsewhere and in programs not named.
    pub(super) fn scrub_sum(&mut self, r: V, addend: V) -> V {
        if !scrub_here() {
            return r;
        }
        let c = self.cur;
        let (nan_r, nan_c) = (self.is_nan_f32(r), self.is_nan_f32(addend));
        let zero = self.s.m.f32(0);
        let fallback = self.s.m.select(c, nan_c, zero, addend);
        self.s.m.select(c, nan_r, fallback, r)
    }

    /// (`LARP_NAN_SCRUB`) The f32 result `f` of the VALU instruction `name` with a NaN made 0
    /// ([`makes_nan`]); `f` itself elsewhere and in programs not named.
    pub(super) fn scrub_result(&mut self, name: &str, f: V) -> V {
        if !scrub_here() || !makes_nan(name) || self.s.m.float_k(f).is_some_and(|k| !k.is_nan()) {
            return f;
        }
        let c = self.cur;
        let nan = self.is_nan_f32(f);
        let zero = self.s.m.f32(0);
        self.s.m.select(c, nan, zero, f)
    }

    /// (`LARP_NAN_SCRUB`) A value a scrubbed program stores to an image, [`NEUTRAL`] where NaN.
    pub(super) fn scrub_store(&mut self, f: V) -> V {
        if !scrub_here() {
            return f;
        }
        let c = self.cur;
        let nan = self.is_nan_f32(f);
        let k = self.s.m.f32(NEUTRAL.to_bits());
        self.s.m.select(c, nan, k, f)
    }

    /// (`LARP_NAN_COUNT`) Where any of the floats `vals` about to be stored is a NaN, one more in
    /// the program's counter. Ends in a block of its own (`self.cur`).
    pub(super) fn count_nans(&mut self, vals: &[V]) {
        if !nan_count_on() || vals.is_empty() {
            return;
        }
        let c = self.cur;
        let mut any: Option<V> = None;
        for &v in vals {
            let n = self.is_nan_f32(v);
            any = Some(match any {
                None => n,
                Some(a) => self.s.m.bin(c, Bin::Or, a, n),
            });
        }
        let Some(any) = any else { return };
        let (take, join) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(c, Term::CondBr(any, take, join));
        let i32t = self.s.t.i32;
        let h = self.s.root_uav_handle(SLOT_NAN_COUNTS);
        let (iu, zero, one) = (self.s.m.undef(i32t), self.s.m.i32(0), self.s.m.i32(1));
        for slot in slots(crate::emit::by_hash::current_hash()) {
            let byte = self.s.m.i32(slot * 4);
            // dx.op.atomicBinOp (78), add.
            self.s.op(take, "atomicBinOp.i32", Attr::NoUnwind, i32t, 78, &[h, zero, byte, iu, iu, one]);
        }
        self.s.m.terminate(take, Term::Br(join));
        self.cur = join;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scrub_list_names_programs_by_hash_or_name() {
        assert!(parse_list(None).is_empty() && parse_list(Some(" 0 ")).is_empty() && parse_list(Some("")).is_empty());
        let auto = parse_list(Some("auto"));
        assert_eq!(auto, AUTO.map(str::to_owned).to_vec());
        assert!(named(&auto, 1, b"..CS_ScreenSpaceBentConesCheckerboard_d66945e6_Wrapped.."));
        assert!(named(&auto, 1, b"..PS_Trail_Static_Geo_1f38d2c5.."));
        assert!(!named(&auto, 1, b"..VS_Trail_Static_Geo_1f38d2c5.."));
        let list = parse_list(Some(" CS_Foo , 00000000000000FF,"));
        assert_eq!(list, ["CS_Foo", "00000000000000FF"]);
        assert!(named(&list, 0xFF, b""));
        assert!(named(&list, 7, b"grp:CS_Foo_1234"));
        assert!(!named(&list, 7, b"CS_Bar"));
    }

    #[test]
    fn the_makers_are_the_operations_that_make_a_nan() {
        for n in ["v_mul_f32", "v_fmac_f32", "v_mad_legacy_f32", "v_rsq_f32", "v_sqrt_f32", "v_sub_f32"] {
            assert!(makes_nan(n), "{n}");
        }
        for n in ["v_max_f32", "v_med3_f32", "v_mov_b32", "v_cvt_f32_u32", "v_rcp_f32", "v_mul_legacy_f32"] {
            assert!(!makes_nan(n), "{n}");
        }
    }

    #[test]
    fn two_slots_one_in_each_table() {
        let h = 0x7b2c_3c1d_b229_8f44u64;
        let [a, b] = slots(h);
        assert_eq!(a, (h % (1 << 20)) as u32);
        assert_eq!(b, NAN_TABLE + ((h >> 40) % (1 << 20)) as u32);
        for h in [0, u64::MAX, 1 << 40] {
            let [a, b] = slots(h);
            assert!(a < NAN_TABLE && (NAN_TABLE..2 * NAN_TABLE).contains(&b));
        }
        // Low bits alike, top bits not: the first slot is shared, the second is not.
        assert_eq!(slots(0x0000_0000_0000_1234)[0], slots(0xFFFF_F000_0000_1234)[0]);
        assert_ne!(slots(0x0000_0000_0000_1234)[1], slots(0xFFFF_F000_0000_1234)[1]);
    }
}

//! Typed views in the fed graphics heap's first lines (`crate::shadow`'s
//! `Shadow::on_element`). A typed buffer view begins a whole number of
//! elements into its buffer; one not on an element of the fed heap's copy
//! is made on a buffer placed in the same host heap a whole number of 64 KiB
//! lines later, which moves the element grid. A view in the copy's first line
//! (or first two) had no line below it to start from and was left null
//! (shaders read zeros; the log's "buffer view: not on an element of its host
//! copy, left null"). With `LARP_FED_LEAD` (on by default; `0` turns it off)
//! the copy's buffer lies [`LEAD_LINES`] lines into its host heap, so a
//! buffer can begin some lines before it. After NoneNameDev/SomeRandomGame
//! (GPL-3.0-or-later).

/// 64 KiB lines of the host heap before the copy's buffer.
const LEAD_LINES: u64 = 15;
const LINE: u64 = 1 << 16;

/// The lines to place before the fed heap's copy: [`LEAD_LINES`], or none
/// with `LARP_FED_LEAD=0`.
pub(crate) fn lead_lines() -> u64 {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if crate::perf_flags::env_bool(
        &ON,
        "LARP_FED_LEAD",
        "fed heap lead lines for typed views in its first lines",
    ) {
        LEAD_LINES
    } else {
        0
    }
}

/// The line of the host heap, counted from the copy's buffer (0), that a
/// buffer showing a typed view of `element`-byte elements at `offset` of a
/// copy of `bytes` begins at: the first after it, or failing that one of the
/// `lead` before it (negative). `None` if there is none.
pub(crate) fn line_for(offset: u64, element: u64, bytes: u64, lead: u64) -> Option<i64> {
    if element == 0 {
        return None;
    }
    // 65,536 mod `element` repeats within `element` lines.
    let after =
        (1..element).find(|&k| k * LINE <= offset && (offset - k * LINE).is_multiple_of(element));
    if let Some(k) = after {
        return (k * LINE < bytes).then_some(k as i64);
    }
    (1..=lead.min(element - 1))
        .find(|&j| (offset + j * LINE).is_multiple_of(element))
        .map(|j| -(j as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BYTES: u64 = 64 << 20;

    #[test]
    fn views_in_the_first_lines_find_a_line_before() {
        // 12-byte elements, 8 bytes in: no line after reaches back that far.
        assert_eq!(line_for(8, 12, BYTES, 0), None);
        let j = line_for(8, 12, BYTES, LEAD_LINES).expect("a line before");
        assert!(j < 0 && (8 + (-j) as u64 * LINE).is_multiple_of(12));
        // Further in, a line after as before (65,536 mod 12 = 4).
        assert_eq!(line_for(2 * LINE + 8, 12, BYTES, LEAD_LINES), Some(1));
        assert_eq!(line_for(2 * LINE + 8, 12, BYTES, 0), Some(1));
        // A line past the copy's end is none.
        assert_eq!(line_for(2 * LINE + 8, 12, LINE, 0), None);
    }

    #[test]
    fn every_offset_of_the_first_lines_is_reached_with_the_lead() {
        // (65,536 mod 12 = 4 and mod 24 = 16: the grids a line moves to.)
        for (element, step) in [(12u64, 4), (24, 8)] {
            for offset in (0..2 * LINE).step_by(step).filter(|o| o % element != 0) {
                assert!(
                    line_for(offset, element, BYTES, LEAD_LINES).is_some(),
                    "{offset} {element}"
                );
            }
        }
    }
}

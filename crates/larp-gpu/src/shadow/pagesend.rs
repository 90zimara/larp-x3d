//! `LARP_PAGE_SENDS=1` (test switch, off by default): a buffer object's
//! close after the one that sent it whole sends only the 4 KiB pages whose
//! bytes differ from those last sent up, one copy per run of them, into
//! their place in the object's copy (luannzin's port-gellhorn 0.8.4 and its
//! "pages read under the object's own lock"; the same idea in molodayamama's
//! larpcity #3900; GPL-3.0-or-later). In one fork's City1 play some 70
//! closes a frame sent 20 MB of objects of which 0.5 MB had changed.
//!
//! Sound only while the card's copy holds exactly what was last sent:
//! - only buffer objects still of `crate::bufobj`'s class (the CPU writes
//!   them, the GPU only reads them). A shader write or a title copy into
//!   one takes it out of the class when the list is recorded, before the
//!   GPU can run it, and from then on every close sends it whole;
//! - every upload of such a copy goes through `owned_upload` (first use,
//!   closes, the open-lock sends at a submission), under the copy's own
//!   lock ([`Prints`]), which also orders its closes;
//! - a first close, a close of a copy whose pages are mostly changed, and
//!   diagnostics builds (whose check hashes whole objects) send whole, and a
//!   whole close keeps the fingerprints of exactly the bytes it sent;
//! - the fingerprints are of the bytes read into the send, never of title
//!   memory read again, so a page the title changes mid-read is sent as read
//!   and found changed at the next close.
//!
//! A page whose four 64-bit lanes all come out equal after a change goes
//! unseen: a change of one 8-byte word always changes its lane (each step
//! is one-to-one in the lane and in the word); several words changed so
//! that their lane comes out equal, some 2^-64 a page.

/// The page of a fingerprint.
pub(super) const PAGE: usize = 4096;

/// A copy's fingerprints of the bytes last sent up, per [`PAGE`] from its
/// start; `None` until a close sends it whole. Its lock is held through a
/// close's whole upload ([`super::owned_upload`]).
pub(super) type Prints = std::sync::Mutex<Option<Vec<[u64; 4]>>>;

/// A 256-bit fingerprint of a page's bytes: four lanes of a
/// multiply-rotate mix over its 8-byte words (word `i` into lane `i % 4`).
/// A tail short of 32 bytes is mixed padded with zeros (the page's length
/// is the same at every close).
pub(super) fn fingerprint(bytes: &[u8]) -> [u64; 4] {
    const K: [u64; 4] = [0x9e37_79b9_7f4a_7c15, 0xc2b2_ae3d_27d4_eb4f, 0x1656_67b1_9e37_79f9, 0xff51_afd7_ed55_8ccd];
    let mut h = K;
    let mut mix = |c: &[u8]| {
        for (lane, w) in c.chunks_exact(8).enumerate() {
            let mut word = [0u8; 8];
            word.copy_from_slice(w);
            let w = u64::from_le_bytes(word);
            h[lane] = (h[lane] ^ w).wrapping_mul(K[lane]).rotate_left(29);
        }
    };
    let mut words = bytes.chunks_exact(32);
    words.by_ref().for_each(&mut mix);
    if !words.remainder().is_empty() {
        let mut tail = [0u8; 32];
        tail[..words.remainder().len()].copy_from_slice(words.remainder());
        mix(&tail);
    }
    h
}

/// The fingerprints of `bytes`, a whole copy's, per [`PAGE`].
pub(super) fn prints_of(bytes: &[u8]) -> Vec<[u64; 4]> {
    bytes.chunks(PAGE).map(fingerprint).collect()
}

/// How many [`PAGE`]s a copy of `len` bytes has.
pub(super) fn pages(len: u64) -> usize {
    (len as usize).div_ceil(PAGE)
}

/// What changed in a copy since the bytes `prints` are of went up.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Changed {
    /// Runs of changed pages, joined: (offset in the copy, bytes).
    pub(super) runs: Vec<(u64, u64)>,
    /// Their bytes now, in order (the runs' lengths summed).
    pub(super) bytes: Vec<u8>,
    /// Their fingerprints now: (page, fingerprint).
    pub(super) now: Vec<(usize, [u64; 4])>,
}

/// The pages of a copy of `len` bytes whose fingerprint differs from
/// `prints` (one per page). `read(offset, into)` fills `into` with the
/// copy's bytes from `offset` (whole pages, the last one short where `len`
/// ends; zeros where they could not be read). Reads in pieces of up to 16
/// pages. Nothing is changed: the caller stores [`Changed::now`] once the
/// bytes are queued.
pub(super) fn changed(len: u64, prints: &[[u64; 4]], mut read: impl FnMut(u64, &mut [u8])) -> Changed {
    const STEP: usize = 16 * PAGE;
    let len = len as usize;
    let mut out = Changed::default();
    let mut chunk = vec![0u8; STEP.min(len)];
    let mut at = 0;
    while at < len {
        let n = STEP.min(len - at);
        let piece = &mut chunk[..n];
        read(at as u64, piece);
        for (k, page) in piece.chunks(PAGE).enumerate() {
            let offset = at + k * PAGE;
            let i = offset / PAGE;
            let print = fingerprint(page);
            if prints.get(i) == Some(&print) {
                continue;
            }
            match out.runs.last_mut() {
                Some(run) if run.0 + run.1 == offset as u64 => run.1 += page.len() as u64,
                _ => out.runs.push((offset as u64, page.len() as u64)),
            }
            out.bytes.extend_from_slice(page);
            out.now.push((i, print));
        }
        at += n;
    }
    out
}

/// Whether a close whose changed pages are `changed` bytes of a `len`-byte
/// copy sends it whole instead: three quarters or more changed (one copy
/// instead of many, the same bytes near enough).
pub(super) fn whole_instead(changed: usize, len: u64) -> bool {
    changed as u64 * 4 >= len * 3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader(memory: &[u8]) -> impl FnMut(u64, &mut [u8]) + '_ {
        move |at, into| into.copy_from_slice(&memory[at as usize..at as usize + into.len()])
    }

    /// A changed page is always sent, an unchanged one never, and pages
    /// changed side by side go as one run, across the 16-page read pieces.
    #[test]
    fn changed_pages_and_only_they_are_sent_in_joined_runs() {
        let len = 40 * PAGE + 100;
        let mut memory: Vec<u8> = (0..len).map(|i| (i * 7 % 251) as u8).collect();
        let prints = prints_of(&memory);
        assert_eq!(prints.len(), pages(len as u64));
        // Nothing changed: nothing sent.
        assert_eq!(changed(len as u64, &prints, reader(&memory)), Changed::default());
        // One byte in page 3; the last byte of page 15 and the first of 16
        // (two read pieces, one run); the last, short page.
        memory[3 * PAGE + 17] ^= 1;
        memory[16 * PAGE - 1] ^= 0x80;
        memory[16 * PAGE] ^= 0x80;
        memory[len - 1] ^= 0xff;
        let c = changed(len as u64, &prints, reader(&memory));
        assert_eq!(c.runs, vec![(3 * PAGE as u64, PAGE as u64), (15 * PAGE as u64, 2 * PAGE as u64), (40 * PAGE as u64, 100)]);
        let mut expect = memory[3 * PAGE..4 * PAGE].to_vec();
        expect.extend_from_slice(&memory[15 * PAGE..17 * PAGE]);
        expect.extend_from_slice(&memory[40 * PAGE..]);
        assert_eq!(c.bytes, expect);
        assert_eq!(c.now.iter().map(|n| n.0).collect::<Vec<_>>(), vec![3, 15, 16, 40]);
        // With the new fingerprints stored, nothing is changed again.
        let mut prints = prints;
        for (i, p) in c.now {
            prints[i] = p;
        }
        assert_eq!(prints, prints_of(&memory));
        assert_eq!(changed(len as u64, &prints, reader(&memory)), Changed::default());
    }

    /// Every single word changed anywhere in a page changes its fingerprint,
    /// by any value.
    #[test]
    fn any_one_word_changed_changes_the_print() {
        let page: Vec<u8> = (0..PAGE).map(|i| (i % 13) as u8).collect();
        let before = fingerprint(&page);
        for word in 0..PAGE / 8 {
            for delta in [1u64, 0x8000_0000_0000_0000, 0xdead_beef] {
                let mut p = page.clone();
                let mut w = [0u8; 8];
                w.copy_from_slice(&p[word * 8..word * 8 + 8]);
                p[word * 8..word * 8 + 8].copy_from_slice(&(u64::from_le_bytes(w) ^ delta).to_le_bytes());
                assert_ne!(fingerprint(&p), before, "word {word}");
            }
        }
        // A short tail: its bytes count too.
        let mut short = page[..100].to_vec();
        let b = fingerprint(&short);
        short[99] ^= 1;
        assert_ne!(fingerprint(&short), b);
    }

    /// Adjacent changed pages join; a gap of one unchanged page splits.
    #[test]
    fn runs_join_at_page_boundaries_only() {
        let len = 8 * PAGE;
        let mut memory = vec![0u8; len];
        let prints = prints_of(&memory);
        for p in [0, 1, 3, 4, 5, 7] {
            memory[p * PAGE + PAGE / 2] = 1;
        }
        let c = changed(len as u64, &prints, reader(&memory));
        let p = PAGE as u64;
        assert_eq!(c.runs, vec![(0, 2 * p), (3 * p, 3 * p), (7 * p, p)]);
        assert_eq!(c.bytes.len(), 6 * PAGE);
    }

    /// Fingerprints missing (fewer than the pages) count as changed.
    #[test]
    fn a_page_without_a_print_is_sent() {
        let memory = vec![5u8; 3 * PAGE];
        let prints = prints_of(&memory[..2 * PAGE]);
        let c = changed(memory.len() as u64, &prints, reader(&memory));
        assert_eq!(c.runs, vec![(2 * PAGE as u64, PAGE as u64)]);
    }

    #[test]
    fn mostly_changed_goes_whole() {
        assert!(!whole_instead(0, 1 << 20));
        assert!(!whole_instead((3 << 20) / 4 - 1, 1 << 20));
        assert!(whole_instead((3 << 20) / 4, 1 << 20));
    }
}

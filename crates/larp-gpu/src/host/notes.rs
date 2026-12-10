//! The programs a host list's draws and dispatches run, noted for the
//! device-removed report of a build without diagnostics
//! (`HostList::note_program`, with `LARP_D3D12_DRED` on).
//!
//! A marker command and its text went with every draw and dispatch (a
//! `format!` of the pipeline's name, a UTF-16 copy, the marker and a pushed
//! `String`: 5 to 15 ms a frame in the start after a removal). Now a marker
//! goes only where the program (or the kind of command) changes from the
//! last one noted in the list, its text is a short number, and the note
//! holds the name shared from a table of the list's own (each pipeline's
//! name copied once per recording). The report reads the commands after
//! such a marker as running its program (`in_flight`).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The kinds of command noted, in the order of their codes (1 up).
const KINDS: [&str; 5] = ["draw", "indexed", "dispatch", "mesh", "indirect"];

/// What a marker command stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NoteText {
    /// A whole text (diagnostics' `note_op`).
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    Text(String),
    /// A draw or dispatch of `kind` running the pipeline named so (none:
    /// its pipeline was not ready).
    Program(&'static str, Option<Arc<str>>),
}

impl std::fmt::Display for NoteText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => f.write_str(text),
            Self::Program(kind, Some(name)) => write!(f, "{kind} {name}"),
            Self::Program(kind, None) => f.write_str(kind),
        }
    }
}

/// The key of a (kind, pipeline): the pipeline's address (8-byte aligned)
/// with the kind's code in its low bits; 0 is none.
fn key(kind: &str, pipeline: usize) -> usize {
    let code = KINDS.iter().position(|k| *k == kind).map_or(KINDS.len() + 1, |i| i + 1);
    (pipeline & !7) | code
}

/// A list's last noted program and the names it copied.
#[derive(Default)]
pub(crate) struct Programs {
    /// [`key`] of the last program noted; 0 after a reset.
    last: AtomicUsize,
    names: std::sync::Mutex<HashMap<usize, Arc<str>>>,
}

impl Programs {
    /// The note for a `kind` command running `pipeline` when it differs
    /// from the last noted (then it is the last); `None` when it is the
    /// same. `name` is asked the first time the list meets the pipeline.
    #[cfg_attr(feature = "diagnostics", allow(dead_code))]
    pub(crate) fn changed<'a>(
        &self,
        kind: &'static str,
        pipeline: usize,
        name: impl FnOnce() -> Option<&'a str>,
    ) -> Option<NoteText> {
        let key = key(kind, pipeline);
        if self.last.swap(key, Ordering::Relaxed) == key {
            return None;
        }
        let mut names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        let named = match names.get(&pipeline) {
            Some(n) => Some(n.clone()),
            None => {
                let n: Option<Arc<str>> = name().map(Arc::from);
                if let Some(n) = &n {
                    names.insert(pipeline, n.clone());
                }
                n
            }
        };
        Some(NoteText::Program(kind, named))
    }

    /// The list is reset: nothing noted, no name kept.
    pub(crate) fn clear(&self) {
        self.last.store(0, Ordering::Relaxed);
        self.names.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// A marker's text: `larp <n>` (the note's place in the list) in UTF-16
/// with its 0, on the stack; the length in units with the 0.
pub(crate) fn marker_text(n: usize) -> ([u16; 32], usize) {
    const PREFIX: &[u8; 5] = b"larp ";
    let mut text = [0u16; 32];
    for (t, c) in text.iter_mut().zip(PREFIX) {
        *t = u16::from(*c);
    }
    // Its digits, last first (at most 20).
    let (mut digits, mut count, mut rest) = ([0u16; 20], 0, n);
    loop {
        digits[count] = u16::from(b'0' + (rest % 10) as u8);
        count += 1;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    for (t, d) in text[PREFIX.len()..].iter_mut().zip(digits[..count].iter().rev()) {
        *t = *d;
    }
    (text, PREFIX.len() + count + 1)
}

/// The text the report gives a command at `i` from the marker at `m`
/// (the nearest before it) whose text is `text`: as it is just before
/// the command; else (a build without diagnostics marks a program where
/// it changes) as the program last noted.
pub(crate) fn marker_for(i: usize, m: usize, text: &str) -> String {
    if m + 1 == i {
        text.to_owned()
    } else {
        format!("{text} (the program last noted, {} commands before)", i - m - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_noted_where_it_changes() {
        let p = Programs::default();
        let mut asked = 0;
        let mut name = |n: &'static str| {
            asked += 1;
            Some(n)
        };
        let a = p.changed("draw", 0x1000, || name("A"));
        assert_eq!(a.as_ref().map(ToString::to_string).as_deref(), Some("draw A"));
        // The same program and kind: no marker.
        assert_eq!(p.changed("draw", 0x1000, || name("A")), None);
        // Another kind with the same program, another program: one each.
        assert_eq!(
            p.changed("indexed", 0x1000, || name("A")).map(|n| n.to_string()).as_deref(),
            Some("indexed A")
        );
        assert_eq!(
            p.changed("dispatch", 0x2000, || name("B")).map(|n| n.to_string()).as_deref(),
            Some("dispatch B")
        );
        // Back to the first: noted again, its name kept from the first time.
        assert_eq!(
            p.changed("draw", 0x1000, || name("not asked")).map(|n| n.to_string()).as_deref(),
            Some("draw A")
        );
        assert_eq!(asked, 2);
        // A pipeline not ready names only the kind.
        assert_eq!(p.changed("mesh", 0x3000, || None).map(|n| n.to_string()).as_deref(), Some("mesh"));
        // Ready later: named then.
        assert!(p.changed("draw", 0x1000, || None).is_some());
        assert_eq!(p.changed("mesh", 0x3000, || Some("C")).map(|n| n.to_string()).as_deref(), Some("mesh C"));
        // After a reset the first command is noted and names asked again.
        p.clear();
        assert!(p.changed("mesh", 0x3000, || Some("C")).is_some());
        assert_eq!(p.changed("mesh", 0x3000, || Some("C")), None);
        assert_eq!(p.changed("draw", 0x1000, || Some("A2")).map(|n| n.to_string()).as_deref(), Some("draw A2"));
    }

    #[test]
    fn kinds_have_keys_of_their_own() {
        let keys: Vec<usize> = KINDS.iter().map(|k| key(k, 0x40)).collect();
        for (i, a) in keys.iter().enumerate() {
            assert!(*a != 0 && keys[i + 1..].iter().all(|b| b != a));
        }
        assert_ne!(key("draw", 0x40), key("draw", 0x48));
    }

    #[test]
    fn the_marker_text_is_short_and_ends_in_0() {
        let (text, len) = marker_text(1234);
        assert_eq!(String::from_utf16(&text[..len - 1]).unwrap(), "larp 1234");
        assert_eq!(text[len - 1], 0);
        let (text, len) = marker_text(0);
        assert_eq!(String::from_utf16(&text[..len - 1]).unwrap(), "larp 0");
        let (text, len) = marker_text(usize::MAX);
        assert_eq!(String::from_utf16(&text[..len - 1]).unwrap(), format!("larp {}", usize::MAX));
        assert_eq!(text[len - 1], 0);
        assert!(len <= 32);
    }

    #[test]
    fn a_command_reads_the_program_last_marked() {
        assert_eq!(marker_for(5, 4, "draw A"), "draw A");
        assert_eq!(marker_for(7, 4, "draw A"), "draw A (the program last noted, 2 commands before)");
    }
}

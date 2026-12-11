//! The names of the pipelines a host list binds, kept for the reports of a
//! slow, unfinished or lost submission (`crate::host`): noted at a bind's
//! change of pipeline, read only by those reports.
//!
//! `LARP_LIST_NAMES_FAST` (on in this build; `0` as before): a pipeline's
//! name is noted by its shared string (`HostPipeline::listed`), once per
//! list by the string's address, with no copy and no comparison of names.
//! Before, each change of pipeline searched the list's names, a set of
//! strings ordered by content (names of a hundred bytes and more, which
//! share their beginning), and the first time in a list made a copy of
//! the name: in the city, some 1 ms of the recording threads' CPU a frame.
//!
//! What a report says is the same either way: the names, each once, in
//! their order ([`Names::sorted`]).

use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use crate::host::FastSet;

/// Whether names are noted by their shared string (asked once; on unless
/// `LARP_LIST_NAMES_FAST=0`).
pub(crate) fn fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on_by_default("LARP_LIST_NAMES_FAST");
        if on {
            tracing::info!(
                "lists: the pipelines a list binds noted by their shared name, once each, with no copy or search \
                 (LARP_LIST_NAMES_FAST, on; 0 as before)"
            );
        } else {
            tracing::info!("lists: the pipelines a list binds noted by copies of their names (LARP_LIST_NAMES_FAST=0)");
        }
        on
    })
}

/// One host list's pipeline names.
#[derive(Default)]
pub(crate) struct Names {
    /// Noted by their shared string: the strings' addresses, and the strings.
    shared_seen: FastSet<usize>,
    shared: Vec<Arc<str>>,
    /// Noted by copies (`LARP_LIST_NAMES_FAST=0`, and the layer's own
    /// passes, which name themselves by a constant).
    copied: BTreeSet<String>,
}

impl Names {
    /// Notes the pipeline named `name`, shared: once per string.
    pub(crate) fn note_shared(&mut self, name: &Arc<str>) {
        if self.shared_seen.insert(Arc::as_ptr(name).cast::<u8>() as usize) {
            self.shared.push(name.clone());
        }
    }

    /// Notes the pipeline named `name`, by a copy if the list has no name
    /// so (as before `LARP_LIST_NAMES_FAST`).
    pub(crate) fn note_copied(&mut self, name: &str) {
        if !self.copied.contains(name) {
            self.copied.insert(name.to_owned());
        }
    }

    /// Forgets every name (the list's reset). The containers keep their room.
    pub(crate) fn clear(&mut self) {
        self.shared_seen.clear();
        self.shared.clear();
        self.copied.clear();
    }

    /// The names, each once, in order: what the reports print.
    pub(crate) fn sorted(&self) -> BTreeSet<String> {
        let mut all = self.copied.clone();
        for name in &self.shared {
            if !all.contains(&**name) {
                all.insert(name.to_string());
            }
        }
        all
    }
}

impl std::fmt::Debug for Names {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.sorted().fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_once_per_string_and_sorted_as_copies() {
        let a: Arc<str> = "[vs 1, ps 2]".into();
        let b: Arc<str> = "[cs 3]".into();
        // Another string with a's content: noted, and said once.
        let a2: Arc<str> = "[vs 1, ps 2]".into();
        let mut fast = Names::default();
        for n in [&a, &b, &a, &a2, &b, &a] {
            fast.note_shared(n);
        }
        assert_eq!(fast.shared.len(), 3);
        let mut slow = Names::default();
        for n in ["[vs 1, ps 2]", "[cs 3]", "[vs 1, ps 2]", "[cs 3]"] {
            slow.note_copied(n);
        }
        assert_eq!(fast.sorted(), slow.sorted());
        assert_eq!(format!("{fast:?}"), format!("{slow:?}"));
        assert_eq!(format!("{fast:?}"), r#"{"[cs 3]", "[vs 1, ps 2]"}"#);
    }

    #[test]
    fn both_kinds_together_and_cleared() {
        let a: Arc<str> = "b-pipeline".into();
        let mut n = Names::default();
        n.note_shared(&a);
        n.note_copied("[layer: position copies]");
        n.note_copied("b-pipeline");
        let sorted: Vec<String> = n.sorted().into_iter().collect();
        assert_eq!(sorted, ["[layer: position copies]", "b-pipeline"]);
        n.clear();
        assert!(n.sorted().is_empty());
        // After the reset the same string is noted again.
        n.note_shared(&a);
        assert_eq!(n.sorted().len(), 1);
    }
}

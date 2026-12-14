//! The ranges declared per copy, gathered by `Host::card_before`: a copy
//! named again is found by a search of those gathered so far.

use std::sync::Arc;

/// Per copy (in the order first named), the ranges declared for it, each once.
pub(super) struct Declared<T> {
    pub(super) list: Vec<(Arc<T>, Vec<(usize, usize)>)>,
}

impl<T> Declared<T> {
    pub(super) fn new() -> Self {
        Declared { list: Vec::new() }
    }

    pub(super) fn add(&mut self, copy: &Arc<T>, range: (usize, usize)) {
        match self.list.iter().position(|(c, _)| Arc::ptr_eq(c, copy)) {
            Some(i) => {
                let ranges = &mut self.list[i].1;
                if !ranges.contains(&range) {
                    ranges.push(range);
                }
            }
            None => self.list.push((copy.clone(), vec![range])),
        }
    }
}

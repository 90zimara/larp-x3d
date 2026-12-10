//! `LARP_SUBMIT_LEAN=1` (off by default): the ranges `Host::card_before`
//! gathers per copy are found by a map of the copies instead of a search of
//! all those gathered so far (a search per declared range). The same list in
//! the same order either way. After NoneNameDev/SomeRandomGame
//! (GPL-3.0-or-later).

use std::sync::Arc;

use super::FastMap;

/// Per copy (in the order first named), the ranges declared for it, each once.
pub(super) struct Declared<T> {
    pub(super) list: Vec<(Arc<T>, Vec<(usize, usize)>)>,
    /// With the switch: each copy's place in `list`, by its address.
    index: Option<FastMap<usize, usize>>,
}

impl<T> Declared<T> {
    pub(super) fn new() -> Self {
        Self::with(crate::perf_flags::submit_lean())
    }

    pub(super) fn with(lean: bool) -> Self {
        Declared {
            list: Vec::new(),
            index: lean.then(FastMap::default),
        }
    }

    pub(super) fn add(&mut self, copy: &Arc<T>, range: (usize, usize)) {
        let key = Arc::as_ptr(copy).cast::<()>() as usize;
        let at = match &self.index {
            Some(index) => index.get(&key).copied(),
            None => self.list.iter().position(|(c, _)| Arc::ptr_eq(c, copy)),
        };
        match at {
            Some(i) => {
                let ranges = &mut self.list[i].1;
                if !ranges.contains(&range) {
                    ranges.push(range);
                }
            }
            None => {
                if let Some(index) = &mut self.index {
                    index.insert(key, self.list.len());
                }
                self.list.push((copy.clone(), vec![range]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_gathers_what_the_search_does() {
        let copies: Vec<Arc<u32>> = (0..5).map(Arc::new).collect();
        let mut seed = 7u64;
        let (mut plain, mut lean) = (Declared::with(false), Declared::with(true));
        for _ in 0..500 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let c = &copies[(seed >> 33) as usize % copies.len()];
            let a = (seed >> 40) as usize % 8;
            plain.add(c, (a, a + 4));
            lean.add(c, (a, a + 4));
        }
        let shape = |d: &Declared<u32>| {
            d.list
                .iter()
                .map(|(c, r)| (**c, r.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(shape(&plain), shape(&lean));
        assert!(plain.list.len() > 1);
    }
}

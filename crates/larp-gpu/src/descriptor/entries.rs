//! The entries of the views' table (`super::Views`): each entry's view and
//! generation, in pages of [`PAGE`] entries.
//!
//! Before 1.3 the entries were one vector that doubled as it grew and never
//! shrank: in 1.2 (N12-memfix-long), when views of placed memory became
//! entries, it reached 16 million entries, one block of 2.2 GB in the
//! layer's own heap, kept for the run. Here no block is bigger than a page
//! (some 0.5 MB), and with `LARP_VIEWS_TABLE_TRIM` (on by default) a page
//! whose entries are all free is given back: its views' storage goes, and
//! only the generation its entries start from when made again stays.
//!
//! A free entry is taken again lowest first, so the views alive gather in
//! the first pages and the last ones empty out.
//!
//! **Generations.** A record names an entry by its index and generation; a
//! record whose generation is not the entry's names no view. Freeing an
//! entry moves its generation on (as before). A page given back keeps one
//! number: the highest generation of its entries, all of them already moved
//! on past every record made of them. Made again, each of its entries starts
//! there, so no record made before can name what the entry holds next.

use std::collections::BTreeSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{GENERATIONS, View};

/// Entries in a page.
pub(super) const PAGE: usize = 1 << 12;

/// Whether `LARP_VIEWS_TABLE_TRIM` is on (on by default, read once):
/// pages of free entries are given back, views without a resource are aged
/// out past `LARP_OWNERLESS_VIEWS` (1,048,576 when unset) unless used since
/// they were last looked at, and a released view's other resource forgets
/// its entry. `=0`: the table keeps every entry it ever had, as in 1.2.
pub(crate) fn trim() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on_by_default("LARP_VIEWS_TABLE_TRIM");
        tracing::info!(on, "views' table: pages of free entries given back, views without a resource aged out (LARP_VIEWS_TABLE_TRIM, on by default (=0 turns it off))");
        on
    })
}

/// The generation after `g` (below the kind bits, never 0).
pub(super) fn next_generation(g: u32) -> u32 {
    ((g + 1) & GENERATIONS).max(1)
}

struct Slot {
    /// None: the entry is free.
    view: Option<View>,
    generation: u32,
    /// Asked for (its view read through a record, or written by the title
    /// again) since its last look ([`Entries::take_used`]).
    used: bool,
}

enum Page {
    Made { slots: Box<[Slot]>, live: u32 },
    /// All its entries free and their storage given back: the generation
    /// they start from when the page is made again.
    Given(u32),
}

/// Since the start: entries freed as the resource their view named was
/// released, views without a resource aged out, of those looked at a second
/// time because they had been used, pages given back, pages made again.
static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
pub(super) const FREED_WITH_RESOURCE: usize = 0;
pub(super) const AGED_OUT: usize = 1;
pub(super) const KEPT_AS_USED: usize = 2;
const PAGES_GIVEN: usize = 3;
const PAGES_REMADE: usize = 4;

pub(super) fn count(what: usize) {
    COUNTS[what].fetch_add(1, Relaxed);
}

/// [`COUNTS`], in their order.
pub(crate) fn counts() -> [u64; 5] {
    std::array::from_fn(|i| COUNTS[i].load(Relaxed))
}

/// The bytes of a page's entries.
pub(crate) fn page_bytes() -> u64 {
    (PAGE * size_of::<Slot>()) as u64
}

pub(super) struct Entries {
    pages: Vec<Page>,
    /// Entries ever made (the next new one's index).
    len: u32,
    free: BTreeSet<u32>,
    /// Whether pages of free entries are given back.
    give_back: Option<bool>,
}

impl Entries {
    pub(super) const fn new() -> Self {
        Entries { pages: Vec::new(), len: 0, free: BTreeSet::new(), give_back: None }
    }

    /// Entries whose pages are given back as `give_back` says, not as
    /// [`trim`] does (tests).
    #[cfg(test)]
    pub(super) fn with_give_back(give_back: bool) -> Self {
        Entries { give_back: Some(give_back), ..Self::new() }
    }

    fn gives_back(&self) -> bool {
        self.give_back.unwrap_or_else(trim)
    }

    /// Entries ever made.
    pub(super) fn len(&self) -> u32 {
        self.len
    }

    /// Entries free for reuse.
    pub(super) fn free_len(&self) -> usize {
        self.free.len()
    }

    /// Pages whose entries are held.
    pub(super) fn pages_held(&self) -> usize {
        self.pages.iter().filter(|p| matches!(p, Page::Made { .. })).count()
    }

    fn slot(&self, i: u32) -> Option<&Slot> {
        match self.pages.get(i as usize / PAGE)? {
            Page::Made { slots, .. } if i < self.len => slots.get(i as usize % PAGE),
            _ => None,
        }
    }

    fn slot_mut(&mut self, i: u32) -> Option<&mut Slot> {
        if i >= self.len {
            return None;
        }
        match self.pages.get_mut(i as usize / PAGE)? {
            Page::Made { slots, .. } => slots.get_mut(i as usize % PAGE),
            Page::Given(_) => None,
        }
    }

    /// The view entry `i` holds and its generation; none for a free entry.
    pub(super) fn get(&self, i: u32) -> Option<(&View, u32)> {
        let slot = self.slot(i)?;
        Some((slot.view.as_ref()?, slot.generation))
    }

    /// The generation of entry `i`, free or not.
    pub(super) fn generation(&self, i: u32) -> Option<u32> {
        if i >= self.len {
            return None;
        }
        match self.pages.get(i as usize / PAGE)? {
            Page::Made { slots, .. } => slots.get(i as usize % PAGE).map(|s| s.generation),
            &Page::Given(start) => Some(start),
        }
    }

    /// Every entry's generation, by index (`super::keptsweep`).
    pub(super) fn generations(&self) -> Vec<u32> {
        (0..self.len).map(|i| self.generation(i).unwrap_or(0)).collect()
    }

    /// Notes entry `i` used if it holds the view of `generation`.
    pub(super) fn touch(&mut self, i: u32, generation: u32) {
        if let Some(slot) = self.slot_mut(i)
            && slot.generation == generation
            && slot.view.is_some()
        {
            slot.used = true;
        }
    }

    /// Whether entry `i` holds the view of `generation` and was used since
    /// the last look; the look clears it.
    pub(super) fn take_used(&mut self, i: u32, generation: u32) -> bool {
        match self.slot_mut(i) {
            Some(slot) if slot.generation == generation && slot.view.is_some() => std::mem::take(&mut slot.used),
            _ => false,
        }
    }

    /// Puts `view` in the lowest free entry, or a new one: its index and
    /// generation.
    pub(super) fn add(&mut self, view: View) -> (u32, u32) {
        let made = |start: u32| Page::Made {
            slots: (0..PAGE).map(|_| Slot { view: None, generation: start, used: false }).collect(),
            live: 0,
        };
        let i = match self.free.pop_first() {
            Some(i) => i,
            None => {
                let i = self.len;
                if i as usize / PAGE == self.pages.len() {
                    self.pages.push(made(1));
                }
                self.len += 1;
                i
            }
        };
        let page = &mut self.pages[i as usize / PAGE];
        if let &mut Page::Given(start) = page {
            count(PAGES_REMADE);
            *page = made(start);
        }
        let Page::Made { slots, live } = page else { unreachable!("made above") };
        let slot = &mut slots[i as usize % PAGE];
        debug_assert!(slot.view.is_none(), "entry {i} taken twice");
        slot.view = Some(view);
        // Made because the title wrote it: in use.
        slot.used = true;
        *live += 1;
        (i, slot.generation)
    }

    /// Frees entry `i` if it holds a view: its generation moves on and its
    /// view goes; its page is given back once none of its entries holds
    /// one (with [`trim`]). The view it held.
    pub(super) fn remove(&mut self, i: u32) -> Option<View> {
        let give_back = self.gives_back();
        if i >= self.len {
            return None;
        }
        let p = i as usize / PAGE;
        let Some(Page::Made { slots, live }) = self.pages.get_mut(p) else {
            return None;
        };
        let slot = &mut slots[i as usize % PAGE];
        let view = slot.view.take()?;
        slot.generation = next_generation(slot.generation);
        slot.used = false;
        *live -= 1;
        self.free.insert(i);
        if give_back && *live == 0 {
            // Every generation has moved past the records made of it.
            let start = slots.iter().map(|s| s.generation).max().unwrap_or(1);
            self.pages[p] = Page::Given(start);
            count(PAGES_GIVEN);
        }
        Some(view)
    }

    /// The bytes held for the entries (pages, the list of pages, the free
    /// set, an estimate).
    pub(super) fn bytes(&self) -> u64 {
        self.pages_held() as u64 * page_bytes()
            + (self.pages.capacity() * size_of::<Page>()) as u64
            + self.free.len() as u64 * 8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(n: u64) -> View {
        View::Constant(n << 50, 256)
    }

    #[test]
    fn a_freed_entry_names_no_view_and_is_taken_again_lowest_first() {
        let mut e = Entries::with_give_back(true);
        let (a, ga) = e.add(view(1));
        let (b, _) = e.add(view(2));
        let (c, _) = e.add(view(3));
        assert_eq!((a, b, c, ga), (0, 1, 2, 1));
        assert_eq!(e.remove(c), Some(view(3)));
        assert_eq!(e.remove(a), Some(view(1)));
        assert_eq!(e.remove(a), None, "freed once");
        assert!(e.get(a).is_none());
        assert_eq!(e.free_len(), 2);
        // The lowest free entry first, at a generation no record of its last view has.
        let (again, g) = e.add(view(4));
        assert_eq!(again, a);
        assert_ne!(g, ga);
        assert_eq!(e.get(a), Some((&view(4), g)));
    }

    #[test]
    fn a_page_of_free_entries_is_given_back_and_made_again_past_its_generations() {
        let mut e = Entries::with_give_back(true);
        let made: Vec<(u32, u32)> = (0..PAGE as u64 + 3).map(|n| e.add(view(n))).collect();
        assert_eq!(e.pages_held(), 2);
        // Free the first page's entries, one of them twice over.
        let (first, g_first) = made[0];
        e.remove(first);
        let (again, _) = e.add(view(9999));
        assert_eq!(again, first);
        for &(i, _) in &made[..PAGE] {
            e.remove(i);
        }
        assert_eq!(e.pages_held(), 1, "the first page went");
        assert!(e.bytes() < 2 * page_bytes());
        assert_eq!(e.len(), PAGE as u32 + 3);
        // No entry of it names a view; every generation moved past the records.
        for &(i, g) in &made[..PAGE] {
            assert!(e.get(i).is_none());
            assert_ne!(e.generation(i), Some(g));
        }
        // Made again on its next use, past every generation it had.
        let (i, g) = e.add(view(7));
        assert_eq!(i, 0);
        assert!(g > g_first + 1, "past the generation of the entry freed twice");
        assert_eq!(e.get(i), Some((&view(7), g)));
        assert_eq!(e.pages_held(), 2);
        // The second page's entries stand.
        assert_eq!(e.get(made[PAGE].0), Some((&view(PAGE as u64), 1)));
    }

    #[test]
    fn without_give_back_pages_stay() {
        let mut e = Entries::with_give_back(false);
        let (i, _) = e.add(view(1));
        e.remove(i);
        assert_eq!(e.pages_held(), 1);
        assert!(e.get(i).is_none());
    }

    #[test]
    fn no_block_grows_past_a_page() {
        let mut e = Entries::with_give_back(true);
        for n in 0..(PAGE as u64 * 5) {
            e.add(view(n));
        }
        assert_eq!(e.pages_held(), 5);
        // Entries live in pages of their own; the table holds pointers to them.
        assert!(page_bytes() < 16 << 20);
        assert!(e.pages.capacity() * size_of::<Page>() < 4096);
    }

    #[test]
    fn used_is_told_once_and_only_for_the_live_generation() {
        let mut e = Entries::with_give_back(true);
        let (i, g) = e.add(view(1));
        // Made counts as used.
        assert!(e.take_used(i, g));
        assert!(!e.take_used(i, g));
        e.touch(i, g);
        e.touch(i, g + 1);
        assert!(e.take_used(i, g));
        assert!(!e.take_used(i, g));
        e.touch(i, g);
        e.remove(i);
        assert!(!e.take_used(i, g));
    }
}

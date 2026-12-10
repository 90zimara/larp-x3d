//! `LARP_CORES=spread` (off; A/B): as `LARP_CORES=title`, the process is not
//! bound and a mask of console processors is translated, but console
//! processor `k` is the `k`-th host processor in an order that takes one
//! hardware thread of every core (fastest class first, then by number)
//! before any core's second: on a host with as many cores as the console has
//! processors or fewer (one CCD with SMT), the title's threads go to
//! different cores first and share a core only when there are no more.
//!
//! From LarpCeption (github.com/larpalpatin/LarpCeption, GPL-3.0; commit
//! dc1fbbe, `crates/larp-hle/src/modules/placement.rs` `placed_spread`).

use std::sync::OnceLock;

use super::{CONSOLE_PROCESSORS, NoCores, Placed, classed_cores};

/// Host processors ordered fastest class first, each core's first hardware
/// thread before any core's second.
fn order_of(cores: &[(u8, u64)]) -> Vec<u8> {
    let mut sorted: Vec<(u8, u64)> = cores
        .iter()
        .copied()
        .filter(|&(_, mask)| mask != 0)
        .collect();
    sorted.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.trailing_zeros().cmp(&b.1.trailing_zeros()))
    });
    let mut left: Vec<u64> = sorted.into_iter().map(|(_, mask)| mask).collect();
    let mut order = Vec::new();
    loop {
        let mut took = false;
        for mask in &mut left {
            if *mask != 0 {
                order.push(mask.trailing_zeros() as u8);
                *mask &= *mask - 1;
                took = true;
            }
        }
        if !took {
            return order;
        }
    }
}

/// `mask` of console processors as host processors by `order`.
fn remap(mask: u64, order: &[u8]) -> u64 {
    (0..u64::BITS as usize)
        .filter(|&k| mask >> k & 1 == 1)
        .map(|k| order.get(k).map_or(k, |&p| usize::from(p)))
        .filter(|&to| to < u64::BITS as usize)
        .fold(0, |out, to| out | 1 << to)
}

fn order() -> Option<&'static [u8]> {
    static ORDER: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    ORDER
        .get_or_init(|| match classed_cores() {
            Ok(cores) => {
                let order = order_of(&cores);
                if order.is_empty() {
                    tracing::info!("thread placement: LARP_CORES=spread found no processors; the title's masks are not passed on");
                    return None;
                }
                tracing::info!(order = ?order, "thread placement: LARP_CORES=spread, console processors on different cores first");
                Some(order)
            }
            Err(why) => {
                let why = match why {
                    NoCores::NotTold => "the host would not describe its cores".to_owned(),
                    NoCores::Groups => "its processors are in more than one group".to_owned(),
                    NoCores::Few(cores) => format!("it has {cores} cores of its fastest kind"),
                };
                tracing::info!("thread placement: LARP_CORES=spread: {why}; the title's masks are not passed on");
                None
            }
        })
        .as_deref()
}

/// The title's mask for a thread in `LARP_CORES=spread`.
pub(super) fn placed(mask: u64) -> Placed {
    if mask == 0 || mask >> CONSOLE_PROCESSORS != 0 {
        return Placed::AsItIs;
    }
    match order() {
        Some(order) => match remap(mask, order) {
            0 => Placed::Dropped,
            host => Placed::Host(host),
        },
        None => Placed::Dropped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cores_first_then_their_second_threads() {
        // Four cores, two hardware threads each, numbered next to each other.
        let cores = [(0, 0b11), (0, 0b1100), (0, 0b11_0000), (0, 0b1100_0000)];
        let order = order_of(&cores);
        assert_eq!(order, [0, 2, 4, 6, 1, 3, 5, 7]);
        assert_eq!(remap(0b1, &order), 0b1);
        assert_eq!(remap(0b10, &order), 0b100);
        assert_eq!(remap(0b1_0000, &order), 0b10);
        // A faster class first.
        let order = order_of(&[(0, 0b1), (1, 0b10), (1, 0b100)]);
        assert_eq!(order, [1, 2, 0]);
    }
}

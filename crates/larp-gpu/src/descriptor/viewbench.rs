//! A timing of the views' table (`super::Views`), not a check: how many ns
//! a lookup of a view already there, a new one, a read of a record (which
//! marks its entry used) and a resource's release take, alone and mixed.
//! `cargo test --release -p larp-gpu --lib viewbench -- --ignored --nocapture`.

use std::hint::black_box;
use std::time::Instant;

use super::{View, Views};

// The table's calls, as this version has them.
fn fresh() -> Views {
    Views {
        list: super::entries::Entries::new(),
        index: std::collections::BTreeMap::new(),
        by_resource: std::collections::BTreeMap::new(),
        shapes: 0,
        ownerless: std::collections::VecDeque::new(),
    }
}

/// As `super::view_at` for a table entry, under the lock already.
fn read(views: &mut Views, [i, generation]: [u32; 2]) -> Option<View> {
    views.list.read(i, generation)
}

/// As `super::forget`, without its logs and the staged views.
fn forget(views: &mut Views, resource: usize) {
    views.forget_resource(resource, |_, _| {});
}

/// Every entry's generation (`super::keptsweep`, once a second).
fn generations(views: &Views) -> Vec<u32> {
    views.list.generations()
}

/// Pages given back and made again since the start.
fn churn() -> String {
    let c = super::entries::counts();
    format!("pages given back {}, made again {}", c[3], c[4])
}

/// Pages made again since the start.
fn remade() -> u64 {
    super::entries::counts()[4]
}

// The same in every version from here.

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const LONG: usize = 50_000;
const TRANSIENT: usize = 20_000;
const PLACED: usize = 10_000;
const N: usize = 1_000_000;

fn desc(n: u32) -> Option<[u32; 10]> {
    Some([n, 1, 2, 3, 4, 5, 6, 7, 8, 9])
}

fn placed(n: u32) -> View {
    let mut resource = [0u32; 14];
    resource[0] = 2;
    resource[1] = n % 97;
    let mut view = [0u32; 16];
    view[0] = n;
    view[10] = n.wrapping_mul(0x9e37);
    View::Placed(false, resource, view)
}

/// A table as a play's: long-lived textures with two views each, some
/// unordered views with a counter of their own, transient resources, and
/// views without a resource. The views alive and their records.
fn filled(views: &mut Views) -> (Vec<(View, [u32; 2])>, Vec<(usize, [u32; 2])>, Vec<View>) {
    let mut long = Vec::new();
    for k in 0..LONG {
        let r = 0x1_0000_0000 + k * 0x100;
        for v in [View::Shader(r, None), View::Shader(r, desc(k as u32))] {
            let w = views.entry(v.clone());
            long.push((v, w));
        }
        if k % 10 == 0 {
            let v = View::Unordered(r, r + 0x80, None);
            let w = views.entry(v.clone());
            long.push((v, w));
        }
    }
    let mut transient = Vec::new();
    for k in 0..TRANSIENT {
        let r = 0x9_0000_0000 + k * 0x100;
        transient.push((r, views.entry(View::Shader(r, None))));
    }
    let placed: Vec<View> = (0..PLACED as u32).map(placed).collect();
    for v in &placed {
        views.entry(v.clone());
    }
    (long, transient, placed)
}

fn ns(start: Instant, ops: usize) -> f64 {
    start.elapsed().as_nanos() as f64 / ops as f64
}

#[test]
#[ignore = "a timing: run with --ignored --nocapture, in release"]
fn views_table_timing() {
    // The least of five rounds, each on a table of its own.
    let mut best: Vec<(&str, f64)> = Vec::new();
    let mut alive = 0;
    for _ in 0..5 {
        let (rows, n) = round();
        alive = n;
        if best.is_empty() {
            best = rows;
        } else {
            for (b, (_, ns)) in best.iter_mut().zip(rows) {
                b.1 = b.1.min(ns);
            }
        }
    }
    println!("views' table timing ({alive} views alive, least of 5 rounds):");
    for (what, ns) in best {
        println!("  {what:<55} {ns:>8.1} ns/op");
    }
    println!("  {}", churn());
}

fn round() -> (Vec<(&'static str, f64)>, usize) {
    let mut views = fresh();
    let remade_before = remade();
    let (long, mut transient, placed) = filled(&mut views);
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let mut next_resource = 0x20_0000_0000usize;
    let mut rows = Vec::new();

    // Lookups of views there already (the title writing a view again).
    let t = Instant::now();
    for _ in 0..N {
        let (v, _) = &long[rng.below(long.len())];
        black_box(views.entry(v.clone()));
    }
    rows.push(("lookup (view of a resource, there)", ns(t, N)));
    let t = Instant::now();
    for _ in 0..N {
        black_box(views.entry(placed[rng.below(placed.len())].clone()));
    }
    rows.push(("lookup (view without a resource, there)", ns(t, N)));

    // Reads of records (marks the entry used).
    let t = Instant::now();
    for _ in 0..N {
        let (_, w) = long[rng.below(long.len())];
        black_box(read(&mut views, w));
    }
    rows.push(("read through a record", ns(t, N)));

    // Releases and new views, in turns of a thousand.
    let (mut t_new, mut t_forget, mut ops) = (0u128, 0u128, 0usize);
    while ops < N / 4 {
        let at = rng.below(transient.len() - 1000);
        let t = Instant::now();
        for &(r, _) in &transient[at..at + 1000] {
            forget(&mut views, r);
        }
        t_forget += t.elapsed().as_nanos();
        let t = Instant::now();
        for slot in &mut transient[at..at + 1000] {
            next_resource += 0x100;
            *slot = (next_resource, views.entry(View::Shader(next_resource, None)));
        }
        t_new += t.elapsed().as_nanos();
        ops += 1000;
    }
    rows.push(("new view (a free entry taken)", t_new as f64 / ops as f64));
    rows.push(("forget (resource released)", t_forget as f64 / ops as f64));

    // Mixed: mostly views written again, some reads, a few new and released.
    let t = Instant::now();
    for _ in 0..N {
        match rng.below(1000) {
            0..850 => {
                let (v, _) = &long[rng.below(long.len())];
                black_box(views.entry(v.clone()));
            }
            850..930 => {
                let (_, w) = long[rng.below(long.len())];
                black_box(read(&mut views, w));
            }
            930..965 => {
                let at = rng.below(transient.len());
                let (r, _) = transient.swap_remove(at);
                forget(&mut views, r);
            }
            _ => {
                next_resource += 0x100;
                transient.push((next_resource, views.entry(View::Shader(next_resource, None))));
            }
        }
    }
    rows.push(("mixed (85% lookup, 8% read, 3.5% new, 3.5% forget)", ns(t, N)));
    rows.push(("(pages made again in the phases above, count)", (remade() - remade_before) as f64));

    // Every entry's generation, under the lock (`super::keptsweep`).
    let t = Instant::now();
    let mut entries = 0;
    for _ in 0..20 {
        entries += black_box(generations(&views)).len();
    }
    rows.push(("generations of every entry (per entry)", ns(t, entries)));

    // A view made and released over and over just past 4,096 and 65,536
    // entries (a page's edge for every size of page tried).
    for (what, full) in [("new + forget at entry 4,096 (pair)", 4096usize), ("new + forget at entry 65,536 (pair)", 65_536)] {
        let mut edge = fresh();
        for k in 0..full {
            edge.entry(View::Shader(0x40_0000_0000 + k * 0x100, None));
        }
        const EDGE: usize = 20_000;
        let t = Instant::now();
        for k in 0..EDGE {
            let r = 0x50_0000_0000 + k * 0x100;
            black_box(edge.entry(View::Shader(r, None)));
            forget(&mut edge, r);
        }
        rows.push((what, ns(t, EDGE)));
    }

    // A table like the owner's (some 8,500 views alive): 8,000 that stay
    // and 600 transient made and released each frame, so the views alive
    // go from 8,000 to 8,600 and back across entry 8,192, 2,000 frames.
    let mut small = fresh();
    for k in 0..8_000usize {
        small.entry(View::Shader(0x60_0000_0000 + k * 0x100, None));
    }
    const FRAMES: usize = 2_000;
    let before = remade();
    let mut r = 0x70_0000_0000usize;
    let t = Instant::now();
    for _ in 0..FRAMES {
        let first = r;
        for _ in 0..600 {
            r += 0x100;
            black_box(small.entry(View::Shader(r, None)));
        }
        for k in 0..600 {
            forget(&mut small, first + (k + 1) * 0x100);
        }
    }
    rows.push(("small table: 600 new + 600 forget a frame (per op)", ns(t, FRAMES * 1200)));
    rows.push(("small table: pages made again a frame (count)", (remade() - before) as f64 / FRAMES as f64));

    (rows, views.index.len())
}

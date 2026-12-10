//! The chunks' arithmetic and rules, with the package's known places as
//! fixtures (gtadb.org coordinates): Jason's house about (-2351.5, -5530.0),
//! Mandy's house about (-2207.4, -5453.9), some 163 m apart.

use super::*;

const JASON: [f32; 3] = [-2351.5, -5530.0, 6.0];
const MANDY: [f32; 3] = [-2207.4, -5453.9, 6.0];

/// The ped's packed words for a world position: x and y within their 32 m
/// sector ([-32, 0]), z, then the sectors (x low, y high, signed 16-bit).
fn packed(p: [f32; 3]) -> [u32; 4] {
    let sector = |v: f32| (v / 32.0).ceil();
    let (sx, sy) = (sector(p[0]), sector(p[1]));
    let word3 = u32::from(sx as i16 as u16) | (u32::from(sy as i16 as u16) << 16);
    [
        (p[0] - sx * 32.0).to_bits(),
        (p[1] - sy * 32.0).to_bits(),
        p[2].to_bits(),
        word3,
    ]
}

#[test]
fn the_packed_position_is_sector_times_32_plus_local() {
    let words = packed(JASON);
    // Jason's house: sector (-73, -172), local (-15.5, -26.0).
    assert_eq!(
        words[3],
        u32::from(-73i16 as u16) | (u32::from(-172i16 as u16) << 16)
    );
    assert_eq!(f32::from_bits(words[0]), -15.5);
    assert_eq!(f32::from_bits(words[1]), -26.0);
    assert_eq!(unpack(words), Some(JASON));
    let m = unpack(packed(MANDY)).expect("Mandy's house");
    assert!((m[0] - MANDY[0]).abs() < 0.01 && (m[1] - MANDY[1]).abs() < 0.01);
    // Positive sectors too (low half x, high half y).
    assert_eq!(
        unpack([
            (-2.0f32).to_bits(),
            (-30.0f32).to_bits(),
            1.0f32.to_bits(),
            3 | (5 << 16)
        ]),
        Some([94.0, 130.0, 1.0])
    );
}

#[test]
fn a_sector_word_of_0_or_junk_is_no_position() {
    let mut words = packed(JASON);
    words[3] = 0;
    assert_eq!(unpack(words), None, "the world loads: no position");
    let mut words = packed(JASON);
    words[0] = f32::NAN.to_bits();
    assert_eq!(unpack(words), None);
    let mut words = packed(JASON);
    words[2] = 1e9f32.to_bits();
    assert_eq!(unpack(words), None);
}

#[test]
fn cells_are_25_m_by_25_m_by_8_m() {
    assert_eq!(cell_of(JASON), (-95, -222, 0));
    assert_eq!(
        cell_of([JASON[0], JASON[1], 9.0]),
        (-95, -222, 1),
        "upstairs"
    );
    assert_eq!(
        cell_of([JASON[0], JASON[1], -0.5]),
        (-95, -222, -1),
        "below"
    );
    assert_eq!(cell_of([0.0, 24.9, 7.9]), (0, 0, 0));
    assert_eq!(cell_of([-0.1, 25.0, 8.0]), (-1, 1, 1));
    // To the middle of a cell, horizontally.
    assert!(horizontal(cell_of(JASON), JASON) < 25.0 * 0.71);
    let apart = horizontal(cell_of(MANDY), JASON);
    assert!((150.0..175.0).contains(&apart), "{apart}");
}

#[test]
fn the_library_file_parses_appends_and_passes_junk_over() {
    let first = vec![
        ((-95, -222, 0), "aa".to_owned()),
        ((-89, -219, 0), "aa".to_owned()),
        ((-95, -222, 1), "bb".to_owned()),
    ];
    let text = library_lines(&first);
    assert_eq!(text, "-95 -222 0 aa\n-89 -219 0 aa\n-95 -222 1 bb\n");
    let lib = Library::parse(&text);
    assert_eq!((lib.cells.len(), lib.keys), (3, 3));
    assert_eq!(lib.key_cells["aa"], vec![(-95, -222, 0), (-89, -219, 0)]);
    // Appended runs: a pair seen again, a cut-short line and junk count once / not at all.
    let more = format!("{text}-95 -222 0 aa\n-95 -222\nx y z cc\n-90 -220 0 cc\n");
    let lib = Library::parse(&more);
    assert_eq!(lib.keys, 4);
    assert!(lib.fresh.is_empty(), "read pairs are on disk already");
    assert_eq!(
        nearest_known(&lib, "aa", JASON).map(|d| d < 18.0),
        Some(true)
    );
    assert_eq!(nearest_known(&lib, "zz", JASON), None);
    let mut lib = lib;
    assert!(!lib.add((-95, -222, 0), "aa"));
    assert!(lib.add((-95, -222, 0), "cc"));
}

#[test]
fn the_general_file_is_its_keys() {
    let keys = parse_general("aa entry\nbb spread\n\ncc share\naa late_after_release\n");
    assert_eq!(keys.len(), 3);
    assert!(keys.contains("aa") && keys.contains("bb") && keys.contains("cc"));
}

#[test]
fn general_set_rules() {
    // entry: first asked within 30 s of world entry (and written down).
    assert_eq!(general_why(true, Some(10.0), false), Some(0));
    assert_eq!(general_why(true, Some(10.0), true), Some(0));
    // after the entry: only by spread.
    assert_eq!(general_why(true, Some(40.0), false), None);
    assert_eq!(general_why(true, Some(40.0), true), Some(1));
    // made otherwise (not written down): not entry.
    assert_eq!(general_why(false, Some(10.0), false), None);
    assert_eq!(general_why(true, None, false), None);
    // spread: cells 100 m or more apart (bounding box).
    assert!(!spread(&[(0, 0, 0)]));
    assert!(!spread(&[(0, 0, 0), (3, 0, 0)]), "75 m");
    assert!(spread(&[(0, 0, 0), (4, 0, 0)]), "100 m");
    assert!(!spread(&[(0, 0, 0), (0, 0, 5)]), "floors are not spread");
    assert!(spread(&[cell_of(JASON), cell_of(MANDY)]));
    // share: half the frames since the first ask, from 600 frames on.
    assert!(shared_often(300, 600));
    assert!(!shared_often(299, 600));
    assert!(!shared_often(599, 599), "too young");
    assert!(shared_often(5_000, 10_000));
}

#[test]
fn released_only_when_every_cell_is_300_m_on_foot_or_400_m_in_a_vehicle_away() {
    let jason = [cell_of(JASON)];
    assert!(
        in_range(&jason, MANDY, false),
        "Mandy's is ~160 m from Jason's: kept"
    );
    let east = |m: f32| [JASON[0] + m, JASON[1], JASON[2]];
    assert!(in_range(&jason, east(280.0), false));
    assert!(!in_range(&jason, east(320.0), false));
    assert!(in_range(&jason, east(320.0), true), "in a vehicle: 400 m");
    assert!(!in_range(&jason, east(420.0), true));
    // Any cell near keeps it.
    assert!(in_range(
        &[cell_of(east(1000.0)), cell_of(JASON)],
        east(20.0),
        false
    ));
    assert!(!in_range(&[], JASON, false));
}

#[test]
fn rings_near_and_far_on_foot_and_in_a_vehicle() {
    let has = |cells: &[(f32, bool, Cell)], c: Cell| cells.iter().find(|x| x.2 == c).map(|x| x.1);
    let here = cell_of(JASON);
    let foot = ring_cells(JASON, false);
    assert_eq!(has(&foot, here), Some(true));
    assert_eq!(
        has(&foot, (here.0, here.1, 2)),
        Some(true),
        "two floors up, near"
    );
    assert_eq!(has(&foot, (here.0, here.1, 3)), None);
    let east = |n: i32, z: i32| (here.0 + n, here.1, z);
    assert_eq!(has(&foot, east(2, 0)), Some(true), "~40 m: near ring");
    assert_eq!(has(&foot, east(4, 0)), Some(false), "~90 m: far ring");
    assert_eq!(has(&foot, east(4, 1)), Some(false));
    assert_eq!(has(&foot, east(4, 2)), None, "far ring: one floor");
    assert_eq!(has(&foot, east(6, 0)), None, "150 m: out on foot");
    let car = ring_cells(JASON, true);
    assert_eq!(
        has(&car, east(4, 0)),
        Some(true),
        "~90 m: near in a vehicle"
    );
    assert_eq!(
        has(&car, east(6, 0)),
        Some(false),
        "150 m: far in a vehicle"
    );
    assert_eq!(has(&car, east(8, 0)), None);
    assert!(foot.windows(2).all(|w| w[0].0 <= w[1].0), "nearest first");
    assert_eq!(foot[0].2, here);
}

#[test]
fn rings_are_scanned_on_a_new_cell_or_every_5_s() {
    let a = ((1, 2, 0), false);
    assert!(rescan_due(None, a, Duration::ZERO));
    assert!(!rescan_due(Some(a), a, Duration::from_secs(4)));
    assert!(rescan_due(Some(a), a, Duration::from_secs(5)));
    assert!(rescan_due(Some(a), ((1, 3, 0), false), Duration::ZERO));
    assert!(
        rescan_due(Some(a), ((1, 2, 0), true), Duration::ZERO),
        "got into a vehicle"
    );
}

/// Synthetic Atlas tables: effect 0 has a plain and a skinned pass, effect 1
/// a plain pass only (sharing `k0p`), effect 3 a plain pass; cell (0, 0)
/// places effect 0 with both variants and effect 1 plain, cell (1, 0) effect 0
/// plain only, cell (20, 0) (500 m east) effect 3.
fn small_atlas() -> atlas::Atlas {
    let effects = "e 0 p k0p\ne 0 s k0s\ne 1 p k0p\ne 1 p k1p\ne 3 p k3p\n\
                   junk line\ne 70000 p too_big\ne 2 x bad_variant\ne 2 p\n";
    let cells = "c 0 0 0 1\nc 1 0 - 0\nc 20 0 3 -\nc x 0 0 -\nc 5 5 0\nc 6 6 9,zz,0 -\n";
    atlas::Atlas::parse(effects, cells)
}

fn names(a: &atlas::Atlas, ids: impl IntoIterator<Item = u32>) -> Vec<&str> {
    let mut v: Vec<&str> = ids.into_iter().map(|k| a.keys[k as usize].as_str()).collect();
    v.sort_unstable();
    v.dedup();
    v
}

#[test]
fn the_atlas_tables_parse_and_pass_junk_over() {
    let a = small_atlas();
    // One index per distinct key; junk, a too large id and a bad variant are not read.
    assert_eq!(a.keys.len(), 4);
    assert_eq!(names(&a, 0..4), ["k0p", "k0s", "k1p", "k3p"]);
    assert!(!a.index.contains_key("too_big") && !a.index.contains_key("bad_variant"));
    // A cell line short of a field, or with a bad coordinate, is no cell.
    let mut out = Vec::new();
    a.cell_keys((5, 5), false, &mut out);
    a.cell_keys((5, 5), true, &mut out);
    assert!(out.is_empty());
    // Ids that name no effect, or do not read, are passed over.
    a.cell_keys((6, 6), false, &mut out);
    a.cell_keys((6, 6), true, &mut out);
    assert_eq!(names(&a, out), ["k0p", "k0s"]);
}

#[test]
fn an_atlas_cell_gives_both_variants_of_all_and_the_plain_of_plain() {
    let a = small_atlas();
    let mut out = Vec::new();
    a.cell_keys((0, 0), false, &mut out);
    assert_eq!(names(&a, out.iter().copied()), ["k0p", "k1p"]);
    out.clear();
    a.cell_keys((0, 0), true, &mut out);
    assert_eq!(names(&a, out.iter().copied()), ["k0s"], "the skinned pass of the both-variants effect");
    out.clear();
    a.cell_keys((1, 0), false, &mut out);
    a.cell_keys((1, 0), true, &mut out);
    assert_eq!(names(&a, out.iter().copied()), ["k0p"], "plain only: no skinned pass");
    out.clear();
    a.cell_keys((2, 0), false, &mut out);
    assert!(out.is_empty(), "a cell not in the table");
}

#[test]
fn the_atlas_wants_what_its_cells_in_range_place() {
    let a = small_atlas();
    let p = [12.5, 12.5, 40.0]; // cell (0, 0)'s middle; the height does not count
    let near = a.within(p, keep_radius(false));
    assert_eq!(names(&a, near.iter().copied()), ["k0p", "k0s", "k1p"]);
    assert_eq!(a.wants("k0s", &near), Some(true));
    assert_eq!(a.wants("k3p", &near), Some(false), "500 m away");
    assert_eq!(a.wants("not_in_atlas", &near), None);
    // Only the plain-only cell near: effect 0's skinned pass is not wanted.
    let near = a.within([37.5, 12.5, 0.0], 1.0);
    assert_eq!(names(&a, near.iter().copied()), ["k0p"]);
    // 350 m short of the far cell: out of range on foot, in range in a vehicle.
    let at = [162.5, 12.5, 0.0];
    assert_eq!(a.wants("k3p", &a.within(at, keep_radius(false))), Some(false));
    assert_eq!(a.wants("k3p", &a.within(at, keep_radius(true))), Some(true));
}

#[test]
fn released_and_dropped_ahead_by_the_atlas_and_the_library() {
    let east = |m: f32| [JASON[0] + m, JASON[1], JASON[2]];
    let lib = [cell_of(JASON)];
    assert_eq!(wanted_here(None, None, JASON, false), None, "known to neither: kept");
    assert_eq!(wanted_here(Some(true), None, east(1000.0), false), Some(true));
    assert_eq!(wanted_here(Some(false), Some(&lib), east(20.0), false), Some(true), "the library's cell");
    assert_eq!(wanted_here(Some(false), Some(&lib), east(320.0), false), Some(false));
    assert_eq!(wanted_here(None, Some(&lib), east(320.0), true), Some(true), "400 m in a vehicle");
    // Handed over at Jason's: dropped only once out of the keep range and wanted by nothing.
    assert!(!drops_ahead(JASON, east(280.0), false, false));
    assert!(drops_ahead(JASON, east(320.0), false, false));
    assert!(!drops_ahead(JASON, east(320.0), false, true));
    assert!(!drops_ahead(JASON, east(320.0), true, false), "in a vehicle: 400 m");
    assert!(drops_ahead(JASON, east(420.0), true, false));
}

#[test]
fn the_atlas_orders_used_before_the_rest_plain_before_skinned_each_key_once() {
    let a = small_atlas();
    let name = |ids: Vec<u32>| ids.into_iter().map(|k| a.keys[k as usize].as_str()).collect::<Vec<_>>();
    let mut seen = HashSet::new();
    // Nearest cell first; nothing used before: plain passes, then skinned.
    let ids = a.order(&[(1, 0), (0, 0), (20, 0)], |_| false, &mut seen);
    assert_eq!(name(ids), ["k0p", "k1p", "k3p", "k0s"]);
    // Seen keys are not planned again (the far ring after the near).
    assert!(a.order(&[(0, 0)], |_| false, &mut seen).is_empty());
    // Used by an earlier run: first, skinned or not.
    let mut seen = HashSet::new();
    let ids = a.order(&[(0, 0), (20, 0)], |k| k == "k0s" || k == "k3p", &mut seen);
    assert_eq!(name(ids), ["k3p", "k0s", "k0p", "k1p"]);
}

#[test]
fn room_is_made_from_the_farthest_hand_over_out_of_the_plan() {
    let east = |m: f32| [JASON[0] + m, JASON[1], JASON[2]];
    let held: Vec<(String, [f32; 3])> = [
        ("here", 0.0),
        ("behind", -200.0),
        ("far_behind", -600.0),
        ("planned", -900.0),
        ("general", -1000.0),
    ]
    .into_iter()
    .map(|(k, m)| (k.to_owned(), east(m)))
    .collect();
    let plan: HashSet<&str> = ["planned"].into_iter().collect();
    let general: HashSet<String> = ["general".to_owned()].into_iter().collect();
    let order = evict_order(held.iter().map(|(k, at)| (k, *at)), &plan, &general, JASON);
    assert_eq!(order, ["far_behind", "behind", "here"], "planned and general keys are kept");
}

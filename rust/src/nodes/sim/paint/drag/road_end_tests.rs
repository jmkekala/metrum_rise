// SPDX-License-Identifier: GPL-3.0-or-later

//! A drag round a road end on large land (`PARCEL-09` round F6, `docs/parcels.md` 20.6; round
//! F4's rough edge 5) on the starter town: its east cross street ends at z = `END_Z` without a
//! cap of any block, and the run goes on from the street's west side round the road end to its east
//! side.

use super::super::hover::Hover;
use super::super::run::JOIN_MM;
use super::tests::{assert_preview_is_commit, gesture};
use super::*;
use crate::nodes::sim::core::GrowthScenario;
use crate::nodes::sim::undo::UndoOutcome;
use crate::simulation::parcels::land_use::LandUse;

fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);
// the starter town's east cross street runs along x = 200 from z = -`END_Z` to `END_Z`; the
// drag's points are placed from the end (250 m until round p12-F1 of `PARCEL-12`)
const END_Z: f64 = GrowthScenario::STREET_END_M as f64;
const END_Z_MM: i64 = (END_Z * 1000.0) as i64;

/// F6-4 (b): a drag from the east street's west side 50 m short of its end to its east side
/// there goes round the north road end: one run of two sides in two blocks, the hover's run the
/// press's at every point of the drag, one line written as one undo step, both sides zoned with
/// shop parcels, and no parcel past the road end.
#[test]
fn a_drag_goes_round_a_road_end_on_large_land() {
    let (mut core, _) = GrowthScenario::starter_town().into_core();
    core.adopt_book_and_seal_take();
    let points = [
        (190.0, END_Z - 50.0),
        (190.0, END_Z - 5.0),
        (200.0, END_Z + 12.0),
        (210.0, END_Z - 5.0),
        (210.0, END_Z - 50.0),
    ];
    for &(x, z) in &points {
        let at = mm(x, z);
        let hover = Hover::at(&core.parcels, DragControl::Street, SHOPS, at);
        let press = ZoningDrag::press_on(&core.parcels, DragControl::Street, SHOPS, at);
        assert_eq!(
            hover.run,
            press.and_then(|p| p.run),
            "the hover is the press at {at:?}"
        );
    }
    let mut drag = ZoningDrag::default();
    let start = mm(190.0, END_Z - 50.0);
    let press = ZoningDrag::press(&mut core, DragControl::Street, SHOPS, start).expect("a run");
    let run = press.run.clone().expect("a Street press");
    eprintln!(
        "F6_ROAD_END run {} m, pieces {:?}",
        run.length / 1000,
        run.pieces
    );
    assert!(
        run.pieces.len() >= 2,
        "the run goes on round the road end: {:?}",
        run.pieces
    );
    drag.begin(press);
    for &(x, z) in &points[1..] {
        drag.move_to(mm(x, z));
    }
    assert_eq!(drag.lines().len(), 1, "one stretch");
    let line = drag.lines()[0].1.clone();
    let length = drag.length();
    eprintln!("F6_ROAD_END stretch {length} mm, line {line:?}");
    assert!((95_000..=125_000).contains(&length), "{length}");
    let before: Vec<_> = core.parcels.lines().iter().cloned().collect();
    let committed = drag.commit(&mut core, mm(210.0, END_Z - 50.0));
    assert_eq!(committed.written, 1, "{committed:?}");
    core.adopt_book_and_seal_take();
    // both sides zoned with shop parcels; nothing past the road end. Since round U2b
    // (`PARCEL-39`, 20.32) the zoned land is the book's block of open land: the blocks holding
    // the land beside each curb, one block when the zoning runs round the end
    let mut blocks_seen: Vec<u64> = [(192.0, END_Z - 25.0), (208.0, END_Z - 25.0)]
        .iter()
        .map(|&(x, z)| core.parcels.block_at(mm(x, z)).expect("a zoned block").0)
        .collect();
    blocks_seen.sort_unstable();
    blocks_seen.dedup();
    let mut sides = [false; 2];
    for &key in &blocks_seen {
        let entry = core.parcels.free_block(key).expect("zoned");
        let origin = entry.origin;
        for (parcel, land_use) in entry.free_parcels().iter().zip(&entry.cut.land_use) {
            if *land_use != Some(LandUse::CommercialLow) {
                continue;
            }
            let mut west = true;
            for q in &parcel.polygon {
                assert!(
                    q[1] + origin[1] <= END_Z_MM + 5,
                    "a shop parcel past the end: {q:?}"
                );
                west &= q[0] + origin[0] <= 200_000;
            }
            sides[usize::from(!west)] = true;
        }
    }
    let sides_with_shops = sides.iter().filter(|&&s| s).count();
    assert_eq!(sides_with_shops, 2, "both sides zoned with shops");
    for p in &line {
        assert!(p[1] <= END_Z_MM + 5, "the line stays on the curb: {p:?}");
    }
    // one undo step
    assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
    core.adopt_book_and_seal_take();
    assert_eq!(
        core.parcels.lines().iter().cloned().collect::<Vec<_>>(),
        before,
        "one undo step takes the stretch out"
    );
}

/// Round PT-B1's guard (`PARCEL-72`): a ring of open land's curb with no road end (the grid
/// town's outer curb) keeps its run bit for bit: the run a press on the middle of each of its
/// edges takes (`round_from`'s start), hashed over every run's edges and places.
#[test]
fn a_ring_with_no_road_end_keeps_its_run_from_every_edge() {
    let core = crate::simulation::parcels::book::tests::grid_city();
    let world = *core.parcels.world();
    let store = core.parcels.store();
    let reach = crate::simulation::parcels::blocks::APRON_DEPTH_MM;
    let (street, _) = store
        .open_street_near(mm(-20.0, -157.0), reach, &mut Vec::new())
        .expect("the outer curb");
    let side = store.open_side(street).expect("its side");
    assert!(side.ring && side.breaks.is_empty(), "a ring with no road end");
    // FNV-1a over the values
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut eat = |v: i64| hash = (hash ^ v as u64).wrapping_mul(0x0100_0000_01b3);
    for edge in &side.edges {
        let at = [(edge[0][0] + edge[1][0]) / 2, (edge[0][1] + edge[1][1]) / 2];
        let run = Run::pick(store, &world, at).expect("a run");
        assert!(run.ring);
        eat(run.length);
        for e in &run.edges {
            [e.a[0], e.a[1], e.b[0], e.b[1], e.from, e.to].into_iter().for_each(&mut eat);
        }
    }
    assert_eq!(hash, 0xaf2e_92a4_8764_6d45, "the ring's runs");
}

// ---- Round PT-B1 (`PARCEL-72`): the zoning tool on a street standing alone ----------------------
//
// One two-lane street on flat ground with no other street: its curb is one ring of two street
// sides (the caps are no edges), each between the street's two road ends.

/// A lone street's centreline: straight, an arc of radius `r` (the middle at the origin), or two
/// legs of 90 m with a 45 degree bend. Places along it are metres from its start.
#[derive(Clone, Copy)]
pub(super) enum Lone {
    /// A straight street of the length.
    Straight(f64),
    /// An arc of the radius and length, curving toward the negative z.
    Arc(f64, f64),
    /// Two legs of 90 m, the second turned 45 degrees.
    Bend,
}

impl Lone {
    /// The streets the tests run: both sides of each, in both drag directions.
    pub(super) const ALL: [Lone; 7] = [
        Lone::Straight(180.0),
        Lone::Straight(400.0),
        Lone::Arc(60.0, 180.0),
        Lone::Arc(80.0, 180.0),
        Lone::Arc(200.0, 180.0),
        Lone::Arc(30.0, 30.0 * std::f64::consts::FRAC_PI_2),
        Lone::Bend,
    ];

    /// The street's length, metres.
    pub(super) fn len(self) -> f64 {
        match self {
            Lone::Straight(len) | Lone::Arc(_, len) => len,
            Lone::Bend => 180.0,
        }
    }

    // The centreline point at place `s` and its left normal.
    fn at(self, s: f64) -> ([f64; 2], [f64; 2]) {
        match self {
            Lone::Straight(len) => ([s - len / 2.0, 0.0], [0.0, 1.0]),
            Lone::Arc(r, len) => {
                let a = (s - len / 2.0) / r;
                ([r * a.sin(), r * (a.cos() - 1.0)], [a.sin(), a.cos()])
            }
            Lone::Bend if s <= 90.0 => ([s - 90.0, 0.0], [0.0, 1.0]),
            Lone::Bend => {
                let d = std::f64::consts::FRAC_1_SQRT_2;
                ([(s - 90.0) * d, (s - 90.0) * d], [-d, d])
            }
        }
    }

    /// The pointer at place `s`, `off` metres off the centreline (positive on the left, the
    /// outer side of an arc), world millimetres.
    pub(super) fn pointer(self, s: f64, off: f64) -> Point {
        let (p, n) = self.at(s);
        mm(p[0] + n[0] * off, p[1] + n[1] * off)
    }

    // The signed offset of `p` from the centreline (positive on the left), by the nearest of
    // the centreline's points a quarter metre apart.
    pub(super) fn offset(self, p: Point) -> f64 {
        let (x, z) = (p[0] as f64 / 1000.0, p[1] as f64 / 1000.0);
        let steps = (self.len() * 4.0) as usize;
        (0..=steps)
            .map(|i| {
                let (c, n) = self.at(self.len() * i as f64 / steps as f64);
                let d = [x - c[0], z - c[1]];
                (d[0].hypot(d[1]), d[0] * n[0] + d[1] * n[1])
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(0.0, |(_, off)| off)
    }

    /// A core with the street alone on a blank world, its curb read.
    pub(super) fn world(self) -> SimCore {
        use crate::nodes::sim::core::street_scene::{add_street, blank_world};
        let mut core = blank_world(|_| {});
        crate::simulation::buildings::allocator::parcel_slot_tests::install_stock(&mut core);
        let n = (self.len() / 15.0).ceil() as usize;
        let points: Vec<godot::prelude::Vector2> = (0..=n)
            .map(|i| {
                let (p, _) = self.at(self.len() * i as f64 / n as f64);
                godot::prelude::Vector2::new(p[0] as f32, p[1] as f32)
            })
            .collect();
        add_street(&mut core, &points).expect("the street");
        core.adopt_book_and_seal_take();
        core.finalize_network_render_products();
        core
    }
}

// The open side of the street's curb read from the edge nearest `at`, and that edge's index.
pub(super) fn side_at(core: &SimCore, at: Point) -> (crate::simulation::parcels::blocks::OpenSide, usize) {
    let reach = crate::simulation::parcels::blocks::APRON_DEPTH_MM;
    let store = core.parcels.store();
    let (street, _) = store
        .open_street_near(at, reach, &mut Vec::new())
        .expect("the curb");
    let side = store.open_side(street).expect("its side");
    let k = side.streets.iter().position(|&s| s == street).expect("edge");
    (side, k)
}

/// PT-B1 test 2 (`PARCEL-72`, defect D1): the run a press takes on any edge of a lone street's
/// curb holds the pressed street side whole, as one unbroken range of places from road end to
/// road end: the run never starts inside it. A press on the middle of each edge, on the arcs, the
/// bend and the straight streets.
#[test]
fn a_lone_streets_run_never_starts_inside_the_pressed_side() {
    for street in Lone::ALL {
        let core = street.world();
        let world = *core.parcels.world();
        let (side, _) = side_at(&core, street.pointer(street.len() / 2.0, 6.0));
        for edge in &side.edges {
            let at = [(edge[0][0] + edge[1][0]) / 2, (edge[0][1] + edge[1][1]) / 2];
            let (whole, k) = side_at(&core, at);
            let run = Run::pick(core.parcels.store(), &world, at).expect("a run");
            let (piece, _) = run.side_at(run.place_of(at)).expect("the pressed side");
            let range: Vec<[Point; 2]> = (run.edges.iter())
                .filter(|e| piece.from <= e.from && e.to <= piece.to)
                .map(|e| [e.a, e.b])
                .collect();
            assert_eq!(
                range,
                whole.piece_of(k).edges,
                "the pressed side is whole in the run ({} edges)",
                range.len()
            );
            assert!(run.pieces.len() <= 3, "{:?}", run.pieces);
            // the places are one unbroken range
            let places: Vec<(i64, i64)> = (run.edges.iter())
                .filter(|e| piece.from <= e.from && e.to <= piece.to)
                .map(|e| (e.from, e.to))
                .collect();
            assert!(places.windows(2).all(|w| w[0].1 == w[1].0), "{places:?}");
        }
    }
}

/// PT-B1 test 3 (`PARCEL-72`, defect D3): a stretch whose low place is the first place of a side's
/// first edge, across a road end from the other side's last edge, starts at that edge's start
/// (the point the place also is on the other side's curb across the cap is not taken).
#[test]
fn a_stretch_from_a_road_end_starts_on_its_own_side() {
    let mut parted = 0;
    for street in Lone::ALL {
        let core = street.world();
        let world = *core.parcels.world();
        for off in [6.0, -6.0] {
            let at = street.pointer(street.len() / 2.0, off);
            let run = Run::pick(core.parcels.store(), &world, at).expect("a run");
            for (k, edge) in run.edges.iter().enumerate().skip(1) {
                let last = run.edges[k - 1];
                if (last.b[0] - edge.a[0]).abs() <= JOIN_MM && (last.b[1] - edge.a[1]).abs() <= JOIN_MM {
                    continue;
                }
                parted += 1;
                let line = run.stretch(edge.from, run.length);
                assert_eq!(line[0], edge.a, "a stretch from the road end begins on its own side");
                // a place inside the edge is on the edge as before
                let inside = run.stretch(edge.from + 1, run.length);
                assert_ne!(inside[0], last.b);
            }
        }
    }
    assert!(parted > 0, "the runs go round road ends");
}

// The distance between two points, metres.
fn length(a: Point, b: Point) -> f64 {
    ((a[0] - b[0]) as f64).hypot((a[1] - b[1]) as f64) / 1000.0
}

// A drag along a whole side as the game drives it: the press at the first point, a move to each
// point after it, the release at the last. The lines before and after the release.
fn drag_side(
    core: &mut SimCore,
    points: &[Point],
) -> (Vec<Vec<Point>>, Vec<Vec<Point>>) {
    let mut drag = ZoningDrag::default();
    let press = ZoningDrag::press(core, DragControl::Street, SHOPS, points[0]).expect("a press");
    drag.begin(press);
    for &p in &points[1..] {
        drag.move_to(p);
    }
    let preview: Vec<Vec<Point>> = drag.lines().iter().map(|(_, l)| l.clone()).collect();
    drag.commit(core, points[points.len() - 1]);
    core.adopt_book_and_seal_take();
    let book = core.parcels.lines().iter().map(|l| l.points.clone()).collect();
    (preview, book)
}

/// PT-B1 test 4 (`PARCEL-72`, defects D1 and D3): a Street drag along a whole side of a lone
/// street, either way, from 3 m or half a metre inside one road end to the other or 2 m past it,
/// writes one line, all on the dragged side's curb with no segment longer than the side's longest
/// edge, and the preview is the line written. Straight streets, arcs of 30 to 200 m radius and the
/// bend.
#[test]
fn a_drag_along_one_side_of_a_lone_street_zones_that_side() {
    for street in Lone::ALL {
        for side in [1.0, -1.0] {
            for end in [3.0, 0.5, -2.0] {
                for forward in [true, false] {
                    let mut core = street.world();
                    let n = (street.len() / 10.0).ceil() as usize;
                    let mut points: Vec<Point> = (0..=n)
                        .map(|i| {
                            let s = end + (street.len() - 2.0 * end) * i as f64 / n as f64;
                            street.pointer(s, side * 8.0)
                        })
                        .collect();
                    if !forward {
                        points.reverse();
                    }
                    let (side_run, k) = side_at(&core, points[0]);
                    let longest = (side_run.piece_of(k).edges.iter())
                        .map(|e| length(e[0], e[1]))
                        .fold(0.0, f64::max);
                    let (preview, book) = drag_side(&mut core, &points);
                    let case = format!("{} side {side} end {end} forward {forward}", street.len());
                    assert_eq!(book.len(), 1, "one line: {case}");
                    assert_eq!(preview, book, "the preview is the line: {case}");
                    for p in &book[0] {
                        let off = street.offset(*p) * side;
                        assert!((4.3..5.7).contains(&off), "{p:?} is {off} m off the centreline: {case}");
                    }
                    for w in book[0].windows(2) {
                        let step = length(w[0], w[1]);
                        assert!(step <= longest + 0.002, "a segment of {step} m: {case}");
                    }
                }
            }
        }
    }
}

// ---- Round PT's follow-up (`PARCEL-72`): a town with no road end is as before round PT-B1 -------

/// Round PT's second guard (`PARCEL-72`): round PT-B1's three changes act only at a road end (a
/// ring of open land's curb with road ends, a stretch that begins at a cap). The grid town has
/// none, so every run a Street press takes there, every stretch dragged from it and every Block
/// click's lines are bit for bit those of the code before round PT-B1, where the hash below was
/// recorded. Three rings: the outer curb (open land), the south-west block and the middle block
/// (closed). On each of a ring's four sides the pointer, 2 m off the curb on the street, presses
/// at 15 places (8, 3 and 1 m before each corner of the land, at it, 1, 4 and 12 m past it, and
/// at mid-side) and drags from each to the 14 others (so both ways along the side) and to the
/// middles of the three other sides (round the corners): 180 presses, 3,060 stretches.
#[test]
fn a_town_with_no_road_end_keeps_its_runs_stretches_and_block_lines() {
    let mut core = crate::simulation::parcels::book::tests::grid_city();
    let world = *core.parcels.world();
    // FNV-1a over the values
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut eat = |v: i64| hash = (hash ^ v as u64).wrapping_mul(0x0100_0000_01b3);
    let (mut presses, mut stretches) = (0, 0);
    // the land's corners on both axes, and whether the land lies inside them (a block) or
    // outside (the open land round the town)
    for (lo, hi, block) in [(-155.0, 155.0, false), (-145.0, -55.0, true), (-45.0, 45.0, true)] {
        let off = if block { 2.0 } else { -2.0 };
        let mid = (lo + hi) / 2.0;
        // south, north, west and east side: the pointer at `t` along it
        let at = |side: usize, t: f64| match side {
            0 => mm(t, lo - off),
            1 => mm(t, hi + off),
            2 => mm(lo - off, t),
            _ => mm(hi + off, t),
        };
        let along = [
            lo - 8.0, lo - 3.0, lo - 1.0, lo, lo + 1.0, lo + 4.0, lo + 12.0, mid,
            hi - 12.0, hi - 4.0, hi - 1.0, hi, hi + 1.0, hi + 3.0, hi + 8.0,
        ];
        for side in 0..4 {
            for (i, &t) in along.iter().enumerate() {
                let press = at(side, t);
                {
                    let book = &core.parcels;
                    match Run::pick(book.store(), &world, press) {
                        Some(run) => {
                            assert!(run.ring || run.pieces.iter().all(|p| p.block.is_some()));
                            eat(i64::from(run.ring));
                            eat(run.length);
                            for p in &run.pieces {
                                [p.block.unwrap_or(0) as i64, p.side as i64, p.from, p.to]
                                    .into_iter()
                                    .for_each(&mut eat);
                            }
                            for e in &run.edges {
                                [e.a[0], e.a[1], e.b[0], e.b[1], e.from, e.to].into_iter().for_each(&mut eat);
                            }
                        }
                        None => eat(-1),
                    }
                    match BlockPick::at(book.store(), &world, press) {
                        Some(pick) => {
                            let fill = pick.fill(book.lines(), SHOPS, press);
                            [fill.length, i64::from(fill.whole), i64::from(fill.zoned), fill.lines.len() as i64]
                                .into_iter()
                                .for_each(&mut eat);
                            for q in fill.lines.iter().flatten() {
                                eat(q[0]);
                                eat(q[1]);
                            }
                        }
                        None => eat(-2),
                    }
                }
                presses += 1;
                let Some(pressed) = ZoningDrag::press(&mut core, DragControl::Street, SHOPS, press) else {
                    eat(-3);
                    continue;
                };
                let mut drag = ZoningDrag::default();
                drag.begin(pressed);
                let same = (along.iter().enumerate()).filter(|&(j, _)| j != i).map(|(_, &u)| at(side, u));
                let others = (0..4).filter(|&s| s != side).map(|s| at(s, mid));
                for to in same.chain(others) {
                    drag.move_to(to);
                    stretches += 1;
                    eat(drag.length());
                    eat(drag.lines().len() as i64);
                    for q in drag.lines().iter().flat_map(|(_, l)| l.iter()) {
                        eat(q[0]);
                        eat(q[1]);
                    }
                }
            }
        }
    }
    assert_eq!((presses, stretches), (180, 3060));
    assert_eq!(hash, 0xff53_8a88_9ed3_175e, "the town's runs, stretches and block lines");
}

/// The drag of the Godot palette test (`parcel_paint_palette_test.gd`) on its town (streets
/// along z = -100, 0 and 100 from x = -120 to 120 and along x = -120, 0 and 120 between them: no
/// road end): pressed on the street 2 m off the south curb of block SW and moved 20 m a step,
/// the stretch measures 20, 40 and 60 m from the press's place on the curb.
#[test]
fn a_drag_pressed_on_the_street_beside_a_closed_block_measures_from_the_press() {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world};
    use godot::prelude::Vector2;
    let mut core = blank_world(|_| {});
    for z in [-100.0, 0.0, 100.0] {
        add_street(&mut core, &[Vector2::new(-120.0, z), Vector2::new(120.0, z)]).expect("a street");
    }
    for x in [-120.0, 0.0, 120.0] {
        add_street(&mut core, &[Vector2::new(x, -100.0), Vector2::new(x, 100.0)]).expect("a street");
    }
    core.adopt_book_and_seal_take();
    let pressed = ZoningDrag::press(&mut core, DragControl::Street, SHOPS, mm(-100.0, -97.0))
        .expect("the press takes the block's south side");
    let mut drag = ZoningDrag::default();
    drag.begin(pressed);
    for (x, length) in [(-80.0, 20_000), (-60.0, 40_000), (-40.0, 60_000)] {
        drag.move_to(mm(x, -97.0));
        assert_eq!(drag.length(), length, "the stretch to x = {x}");
        let line = &drag.lines()[0].1;
        assert_eq!(line.as_slice(), [mm(-100.0, -95.0), mm(x, -95.0)], "the line to x = {x}");
    }
}

/// Round CL1b (`ROAD-149`): one drag from one side of a street over the rim of the turning circle at
/// its end to the street's other side, either way and from the rim itself, in a closed block and
/// on open land, below and from 30 m: one line, on the curb of the side, the rim and the other
/// side and with no vertex on a fillet between them; the preview is the release's; the block
/// then has all three sides zoned; one undo step takes the line out.
#[test]
fn a_drag_goes_over_a_turning_circles_rim() {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world};
    use crate::simulation::network::roundabouts::{RoundaboutRequest, RoundaboutSite};
    use godot::prelude::Vector2;
    for closed in [true, false] {
        for diameter_m in [18.0_f32, 24.0, 32.0] {
            let mut core = blank_world(|_| {});
            // on open land the street leaves another: alone, its curb is one ring, on which a drag
            // reaches half the ring either way (`round_from`) and not all of the other side
            let mut streets = vec![[(-120.0, -60.0), (120.0, -60.0)], [(0.0, -60.0), (0.0, 20.0)]];
            if closed {
                streets.extend([
                    [(120.0, -60.0), (120.0, 120.0)],
                    [(120.0, 120.0), (-120.0, 120.0)],
                    [(-120.0, 120.0), (-120.0, -60.0)],
                ]);
            }
            for ends in streets {
                add_street(&mut core, &ends.map(|(x, z)| Vector2::new(x, z))).expect("a street");
            }
            let node = (0..core.region_graph.node_count() as u32)
                .find(|&n| {
                    let p = core.region_graph.node(n).pos;
                    !core.region_graph.is_retired_node(n) && p.x.abs() < 0.1 && (p.z - 20.0).abs() < 0.1
                })
                .expect("the street's end");
            assert!(core.place_roundabout_internal(RoundaboutRequest {
                site: RoundaboutSite::End(node),
                diameter_m,
            }));
            core.adopt_book_and_seal_take();
            core.finalize_network_render_products();
            let at = core.region_graph.node(node).pos;
            let (cx, cz) = (f64::from(at.x), f64::from(at.z));
            // just outside the lot line, at `turn` degrees from the road's axis past the disc
            let reach = 0.5 * f64::from(diameter_m) + 5.0;
            let round = |turn: f64| {
                let (sin, cos) = turn.to_radians().sin_cos();
                (cx + reach * sin, cz + reach * cos)
            };
            let west = [(-8.0, -30.0), (-8.0, -20.0)];
            let east = [(8.0, -20.0), (8.0, -30.0)];
            let over = [-90.0, -45.0, 0.0, 45.0, 90.0].map(round);
            let along: Vec<(f64, f64)> = [&west[..], &over, &east].concat();
            let back: Vec<(f64, f64)> = along.iter().rev().copied().collect();
            let mut lines = Vec::new();
            for (what, points) in [("over", &along[..]), ("back", &back), ("from the rim", &along[4..])] {
                let name = format!("{diameter_m} m, closed {closed}, {what}");
                let before: Vec<_> = core.parcels.lines().iter().cloned().collect();
                let dragged = gesture(&mut core, DragControl::Street, SHOPS, points);
                assert_eq!(dragged.committed.written, 1, "{name}: {:?}", dragged.committed);
                assert_eq!(dragged.lines.len(), 1, "{name}: one line");
                assert_preview_is_commit(&mut core, &dragged, &name);
                let line = dragged.lines[0].1.clone();
                // how far each vertex lies from the disc's middle and the road's axis
                let place = |p: &Point| {
                    let (x, z) = (p[0] as f64 / 1000.0 - cx, p[1] as f64 / 1000.0 - cz);
                    (x, z, x.hypot(z))
                };
                let rim_m = line.iter().map(|p| place(p)).find(|p| p.2 < reach && p.1 > 0.0);
                let rim_m = rim_m.unwrap_or_else(|| panic!("{name}: no rim about {cx}, {cz}: {line:?}")).2;
                let on_rim = |p: &Point| (place(p).2 - rim_m).abs() < 0.01;
                let on_curb = |p: &Point, side: f64| (place(p).0 - side * 5.0).abs() < 0.8 && !on_rim(p);
                assert!(line.iter().filter(|p| on_rim(p)).count() > 20, "{name}: the rim, {line:?}");
                assert!(line.iter().any(|p| on_curb(p, 1.0)), "{name}: the east side");
                assert_eq!(line.iter().any(|p| on_curb(p, -1.0)), what != "from the rim", "{name}");
                for p in &line {
                    assert!(on_rim(p) || on_curb(p, 1.0) || on_curb(p, -1.0), "{name}: {p:?} on a fillet");
                }
                // the block's zoned sides: the rim and the street's
                let (key, road) = core.parcels.block_at(mm(cx + reach + 5.0, cz)).expect("a block");
                let rim = road.input.sides.iter().position(|s| s.rim.is_some()).expect("a rim side");
                let entry = core.parcels.free_block(key).expect("zoned");
                assert!(!entry.zoning.sides[rim].is_empty(), "{name}: the rim is zoned");
                let zoned = entry.zoning.sides.iter().filter(|s| !s.is_empty()).count();
                assert_eq!(zoned, if what == "from the rim" { 2 } else { 3 }, "{name}: zoned sides");
                lines.push(line);
                assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
                core.adopt_book_and_seal_take();
                assert_eq!(
                    core.parcels.lines().iter().cloned().collect::<Vec<_>>(),
                    before,
                    "{name}: one undo step takes the line out"
                );
            }
            assert_eq!(lines[0].len(), lines[1].len(), "the same curb either way");
        }
    }
}

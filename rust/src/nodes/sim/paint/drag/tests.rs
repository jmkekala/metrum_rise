// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning drag at the core's level (`PARCEL-09` round F3, `docs/parcels.md` sections 20.6
//! and 20.16): every event of the Street control and the Block control on round W2's grid town,
//! the preview of the last move against the cache after the release, the user's case by
//! coordinates, and one undo step a gesture.

use super::super::run::{Run, RunEdge, snap};
use super::*;
use crate::nodes::sim::render::paint_mask::rest::RestCut;
use crate::simulation::parcels::book::block_lines;
use crate::simulation::parcels::book::tests::{block_at, check, commit as road, grid_city};
use crate::simulation::parcels::land_use::LandUse;

fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
const ROWS: LineValue = LineValue::Land(LandUse::ResidentialMedium);
const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);
const CITY: LineValue = LineValue::Land(LandUse::CommercialMedium);
const INDUSTRY: LineValue = LineValue::Land(LandUse::IndustrialLow);

// A gesture driven as the bridge drives it: the press at the first point, a move to each point
// after it, the preview of the last move cut from the press's copies, then the release at the
// last point.
pub(super) struct Dragged {
    pub(super) preview: RestCut,
    pub(super) lines: Vec<(LineValue, Vec<Point>)>,
    length: i64,
    pub(super) committed: Committed,
}

pub(super) fn gesture(
    core: &mut SimCore,
    control: DragControl,
    value: LineValue,
    points: &[(f64, f64)],
) -> Dragged {
    let mut drag = ZoningDrag::default();
    let press = ZoningDrag::press(core, control, value, mm(points[0].0, points[0].1))
        .expect("the press takes a run or a block");
    drag.begin(press);
    for &(x, z) in &points[1..] {
        drag.move_to(mm(x, z));
    }
    let preview = drag.plan().expect("a plan").cut(drag.lines());
    let lines = drag.lines().to_vec();
    let length = drag.length();
    let last = points[points.len() - 1];
    let committed = drag.commit(core, mm(last.0, last.1));
    Dragged {
        preview,
        lines,
        length,
        committed,
    }
}

// F3-1: the previewed entries of the touched blocks are the cache's after the release, polygons,
// land uses, keys and zoning; the cache equals cuts from nothing.
pub(super) fn assert_preview_is_commit(core: &mut SimCore, dragged: &Dragged, name: &str) {
    core.adopt_book_and_seal_take();
    assert!(
        !dragged.preview.entries.is_empty(),
        "{name}: blocks touched"
    );
    for (key, entry) in &dragged.preview.entries {
        assert_eq!(
            entry.as_ref(),
            core.parcels.free_block(*key),
            "{name}: block {key:#x} previewed as committed"
        );
    }
    check(core, name);
}

fn lines_hash(core: &SimCore) -> u64 {
    core.parcels.lines().hash()
}

// The block (-100, -100) of the grid town spans x and z -145 to -55 between its curbs; its south
// curb runs east along z = -145, its east curb north along x = -55. The grid's corner at
// (-150, -150) is a bend, no junction, where the road turns by 90 degrees: since round B2
// (`PARCEL-23`, `docs/parcels.md` 3.9, a tight turn parts the street side) it is a street corner,
// so the west and south curbs are two street sides, parted by the corner's curb return, which
// ends 2 m along the south curb at x = -143. A run dragged along the south curb ends there, as
// at any street corner.
const SOUTH_Z: f64 = -147.0;
const EAST_X: f64 = -53.0;

/// F3-1, preview equals commit, and F3-2, only the marked stretch: a stretch of each cut's land
/// use, a rezoning across cuts, an erase, a keep empty and a block gesture on the grid town.
/// The user's case by coordinates: houses dragged along the south street of block (-100, -100)
/// and shops along its east street give house-sized parcels on the first and shop-sized on the
/// second, and every free parcel of the touched blocks fronts on curb some line zones.
#[test]
fn the_preview_of_the_last_move_is_what_the_release_zones() {
    let mut core = grid_city();
    // the user's case
    let houses = gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[(-140.0, SOUTH_Z), (-120.0, SOUTH_Z), (-75.0, SOUTH_Z)],
    );
    assert_eq!(houses.committed.written, 1, "{:?}", houses.committed);
    assert_preview_is_commit(&mut core, &houses, "houses");
    let shops = gesture(
        &mut core,
        DragControl::Street,
        SHOPS,
        &[(EAST_X, -120.0), (EAST_X, -62.0)],
    );
    assert_eq!(shops.committed.written, 1);
    assert_preview_is_commit(&mut core, &shops, "shops");
    // only the marked stretches: each line's points lie on its curb between its two ends; the
    // houses' press at x = -140 lies within the snap of the south run's end at the corner's
    // curb return, x = -143 (round B2: the run ends at the street corner), and starts there;
    // the shops' release at z = -62 lies 5 m from the east run's end at its curb return,
    // z = -57, within the snap's reach since round CL2 (5 m, was 3 m), and ends there
    for (line, (axis, at, lo, hi)) in [
        (&houses.lines[0].1, (1, -145_000, -143_000, -75_000)),
        (&shops.lines[0].1, (0, -55_000, -120_000, -57_000)),
    ] {
        let other = 1 - axis;
        for p in line {
            // the grid's curbs run within 20 mm of their streets' lines
            assert!((p[axis] - at).abs() <= 25, "{p:?} on the curb");
            assert!(
                p[other] >= lo - 1 && p[other] <= hi + 1,
                "{p:?} within the ends"
            );
        }
    }
    let key = block_at(&core, -100.0, -100.0);
    let entry = core.parcels.free_block(key).expect("zoned").clone();
    let (mut house_widths, mut shop_widths) = (Vec::new(), Vec::new());
    let near_line = |p: Point, line: &[Point]| {
        line.windows(2).any(|w| {
            let (a, b) = (w[0], w[1]);
            let inside = |v: i64, u: i64, w: i64| v >= u.min(w) - 5 && v <= u.max(w) + 5;
            inside(p[0], a[0], b[0]) && inside(p[1], a[1], b[1])
        })
    };
    let o = entry.origin;
    for (i, parcel) in entry.free_parcels().iter().enumerate() {
        let world: Vec<Point> = (parcel.polygon.iter())
            .map(|q| [q[0] + o[0], q[1] + o[1]])
            .collect();
        let on = |line: &[Point]| world.iter().filter(|&&p| near_line(p, line)).count() >= 2;
        let (xs, zs): (Vec<i64>, Vec<i64>) = world.iter().map(|p| (p[0], p[1])).unzip();
        match entry.cut.land_use[i] {
            Some(LandUse::ResidentialLow) => {
                assert!(
                    on(&houses.lines[0].1),
                    "a house parcel fronts the houses' line"
                );
                house_widths.push(xs.iter().max().unwrap() - xs.iter().min().unwrap());
            }
            Some(LandUse::CommercialLow) => {
                assert!(
                    on(&shops.lines[0].1),
                    "a shop parcel fronts the shops' line"
                );
                shop_widths.push(zs.iter().max().unwrap() - zs.iter().min().unwrap());
            }
            other => panic!("a free parcel of {other:?} where no line zones it"),
        }
    }
    eprintln!("F3_USER_CASE house widths {house_widths:?} shop widths {shop_widths:?}");
    assert!(!house_widths.is_empty() && !shop_widths.is_empty());
    assert!(house_widths.iter().all(|&w| w < 30_000), "house-sized");
    assert!(shop_widths.iter().all(|&w| w >= 23_350), "shop-sized");
    // the other cuts, a rezoning across cuts, erase, keep empty, the block gesture
    for (name, control, value, points) in [
        (
            "city",
            DragControl::Street,
            CITY,
            vec![(-45.0 + 2.0, -140.0), (-47.0, -60.0)],
        ),
        (
            "industry",
            DragControl::Street,
            INDUSTRY,
            vec![(50.0 + 3.0, -60.0), (53.0, -140.0)],
        ),
        (
            "across cuts",
            DragControl::Street,
            SHOPS,
            vec![(-130.0, SOUTH_Z), (-100.0, SOUTH_Z)],
        ),
        (
            "erase",
            DragControl::Street,
            LineValue::Erase,
            vec![(-120.0, SOUTH_Z), (-110.0, SOUTH_Z)],
        ),
        (
            "keep empty",
            DragControl::Street,
            LineValue::KeepEmpty,
            vec![(EAST_X, -110.0), (EAST_X, -100.0)],
        ),
        ("block", DragControl::Block, ROWS, vec![(100.0, 100.0)]),
    ] {
        let dragged = gesture(&mut core, control, value, &points);
        assert!(
            dragged.committed.written >= 1,
            "{name}: {:?}",
            dragged.committed
        );
        assert_preview_is_commit(&mut core, &dragged, name);
    }
    // a cancel writes nothing and the standing parcels stay
    let (lines, revision) = (lines_hash(&core), core.parcels.free_revision());
    let mut drag = ZoningDrag::default();
    let press = ZoningDrag::press(
        &mut core,
        DragControl::Street,
        INDUSTRY,
        mm(-100.0, SOUTH_Z),
    );
    drag.begin(press.expect("a run"));
    drag.move_to(mm(-60.0, SOUTH_Z));
    assert!(!drag.lines().is_empty());
    drag.cancel();
    assert!(!drag.is_active() && drag.lines().is_empty());
    core.adopt_book_and_seal_take();
    assert_eq!(
        (lines_hash(&core), core.parcels.free_revision()),
        (lines, revision)
    );
}

/// F3-3, the run: the street edge nearest the press, the first block by key on a tie; a run
/// round a dead end's cap; a run across a world cell's line into the next block; the stretch the
/// same either way from the press.
#[test]
fn the_press_takes_the_run_of_the_nearest_street_edge() {
    let mut core = grid_city();
    let world = *core.parcels.world();
    // between the east curb of block (-100, -100) and the west curb of block (0, -100), on the
    // street's centre line: equally near, the smaller key's taken
    let (a, b) = (
        block_at(&core, -100.0, -100.0),
        block_at(&core, 0.0, -100.0),
    );
    let run = Run::pick(core.parcels.store(), &world, mm(-50.0, -100.0)).expect("a run");
    assert_eq!(run.pieces[0].block, Some(a.min(b)), "the tie to the first block");
    assert_eq!(run.pieces.len(), 1);
    // a metre off the centre line, the nearer curb's
    let run = Run::pick(core.parcels.store(), &world, mm(-49.0, -100.0)).expect("a run");
    assert_eq!(run.pieces[0].block, Some(b));
    // nothing within reach of the middle of a large field
    assert!(Run::pick(core.parcels.store(), &world, mm(-400.0, -400.0)).is_none());

    // across the world cell's lines: the grid's outer curb is one street side of open land round
    // its bends, read off the store's curb across x = 0 and z = 0 (round U3: no block of large
    // land, one piece with no block, where it was the sides of four blocks of large land)
    let run = Run::pick(core.parcels.store(), &world, mm(-20.0, -157.0)).expect("a run");
    assert_eq!(run.pieces.len(), 1, "{:?}", run.pieces);
    assert_eq!(run.pieces[0].block, None);
    let xs = run.edges.iter().flat_map(|e| [e.a[0], e.b[0]]);
    let zs = run.edges.iter().flat_map(|e| [e.a[1], e.b[1]]);
    assert!(xs.clone().min() < Some(0) && xs.max() > Some(0), "across x = 0");
    assert!(zs.clone().min() < Some(0) && zs.max() > Some(0), "across z = 0");
    let dragged = gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[(-20.0, -157.0), (20.0, -157.0)],
    );
    assert_eq!(dragged.committed.written, 1);
    assert_preview_is_commit(&mut core, &dragged, "across the cell line");
    let zoned: Vec<u64> = (dragged.preview.entries.iter())
        .filter(|(_, e)| e.is_some())
        .map(|(&k, _)| k)
        .collect();
    // since round U2b (`PARCEL-39`, 20.32) the zoned land is the book's block of open land, one
    // block across the cell line for a zoning under the bound: the land on both sides of the
    // line is zoned, in the preview as committed (round U3: a ring's run starts half the ring
    // from the press's edge, so the stretch runs the short way from the press to the release
    // and the land between them is zoned; it ran the long way round the grid's outer curb from
    // the ring's start at a cell line, and the test read the land at x = -30 and 30 m)
    let (west, east) = (
        block_at(&core, -10.0, -170.0),
        block_at(&core, 10.0, -170.0),
    );
    assert!(
        zoned.contains(&west) && zoned.contains(&east),
        "the land on both sides of the line zoned"
    );
    assert_eq!(west, east, "one zoned block across the cell line");

    // the same stretch either way from the press
    let there = drag_lines(&mut core, (60.0, -47.0), (90.0, -47.0));
    let back = drag_lines(&mut core, (90.0, -47.0), (60.0, -47.0));
    assert_eq!(there, back);
    assert!(!there.is_empty());

    // a dead end into block (-100, -100) from its south street: the run goes up its west curb,
    // round its cap and down its east curb
    road(&mut core, (-100.0, -150.0), (-100.0, -110.0));
    core.adopt_book_and_seal_take();
    let world = *core.parcels.world();
    let run = Run::pick(core.parcels.store(), &world, mm(-106.0, -130.0)).expect("a run");
    let key = run.pieces[0].block.expect("a closed block");
    let normal = crate::simulation::parcels::types::Block::new(
        &core.parcels.store().block(key).unwrap().input,
    )
    .unwrap();
    let flags: Vec<bool> = (run.pieces.iter())
        .map(|p| normal.sides()[p.side].dead_end)
        .collect();
    assert_eq!(
        flags,
        [false, true, false],
        "side, cap, side: {:?}",
        run.pieces
    );
    let dragged = gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[(-106.0, -140.0), (-94.0, -140.0)],
    );
    assert_eq!(dragged.committed.written, 1);
    assert!(dragged.length > 60_000, "round the cap: {}", dragged.length);
    assert_preview_is_commit(&mut core, &dragged, "round the cap");
}

/// Round CL2 (`PARCEL-37`): a run goes on across a street corner's land at a cell line. A cross
/// whose junction stands 60 m west of the line x = 0 south of the grid, its east arm askew across
/// the line: the corner's land east of the line is the corner block's, so the crossing side of
/// that block ends past the line and the next block's begins there, across the seam the corner
/// leaves. Both curbs of the east arm run on into the next block, and a drag along each zones
/// both blocks, its preview the commit.
#[test]
fn the_run_goes_on_across_a_corners_land_at_a_cell_line() {
    let mut core = grid_city();
    let centre = (-60.0, -400.0);
    for (a, b) in [
        ((-60.0, -250.0), centre),
        (centre, (-60.0, -480.0)),
        ((-250.0, -400.0), centre),
        (centre, (200.0, -370.0)),
    ] {
        road(&mut core, a, b);
    }
    check(&mut core, "the cross");
    let world = *core.parcels.world();
    // the east arm's centre line at x: z = -400 + 30 (x + 60) / 260
    let on_arm = |x: f64, off: f64| (x, -400.0 + 30.0 * (x + 60.0) / 260.0 + off);
    for off in [5.0, -5.0] {
        let (x, z) = on_arm(-30.0, off);
        let run = Run::pick(core.parcels.store(), &world, mm(x, z)).expect("a run");
        let xs: Vec<i64> = run.edges.iter().flat_map(|e| [e.a[0], e.b[0]]).collect();
        assert!(
            xs.iter().min().unwrap() < &-50_000 && xs.iter().max().unwrap() > &150_000,
            "from the corner across the line: {:?}",
            run.pieces
        );
        let (from, to) = (on_arm(-40.0, off), on_arm(60.0, off));
        let dragged = gesture(&mut core, DragControl::Street, HOUSES, &[from, to]);
        assert_eq!(dragged.committed.written, 1);
        assert_preview_is_commit(&mut core, &dragged, "across the corner's seam");
        let (west, east) = (on_arm(-20.0, 2.0 * off), on_arm(20.0, 2.0 * off));
        let zoned: Vec<u64> = (dragged.preview.entries.iter())
            .filter(|(_, e)| e.is_some())
            .map(|(&k, _)| k)
            .collect();
        for (x, z) in [west, east] {
            let key = block_at(&core, x as f32, z as f32);
            assert!(zoned.contains(&key), "the block at ({x}, {z}) zoned");
        }
        // since round U2b (`PARCEL-39`, 20.32) the zoned land across the seam is one block of
        // open land: the corner's seam at the cell line parts no zoning under the bound
        assert_eq!(
            block_at(&core, west.0 as f32, west.1 as f32),
            block_at(&core, east.0 as f32, east.1 as f32)
        );
    }
}

// The lines a drag from `from` to `to` (metres) would write with shops, then cancelled.
fn drag_lines(
    core: &mut SimCore,
    from: (f64, f64),
    to: (f64, f64),
) -> Vec<(LineValue, Vec<Point>)> {
    let mut drag = ZoningDrag::default();
    drag.begin(ZoningDrag::press(core, DragControl::Street, SHOPS, mm(from.0, from.1)).unwrap());
    drag.move_to(mm(to.0, to.1));
    let lines = drag.lines().to_vec();
    drag.cancel();
    lines
}

/// F3-3, the snap: an end within 3 m of the run's end or of a parcel's frontage end there is put
/// on it, the nearest, the smaller place on a tie; and the least stretch.
#[test]
fn ends_snap_within_three_metres_and_a_short_stretch_is_refused() {
    assert_eq!(snap(10_000, &[7_000, 12_000], 3_000), 12_000, "the nearest");
    assert_eq!(
        snap(10_000, &[8_000, 12_000], 3_000),
        8_000,
        "the smaller on a tie"
    );
    assert_eq!(
        snap(10_000, &[6_999, 13_001], 3_000),
        10_000,
        "none within reach"
    );
    assert_eq!(snap(10_000, &[13_000], 3_000), 13_000, "at the reach");

    let mut core = grid_city();
    let world = *core.parcels.world();
    let run = Run::pick(core.parcels.store(), &world, mm(-100.0, SOUTH_Z)).expect("a run");
    // the run's end: the cursor 1.5 m short of the curb return at x = -57
    let mut drag = ZoningDrag::default();
    drag.begin(
        ZoningDrag::press(&mut core, DragControl::Street, HOUSES, mm(-100.0, SOUTH_Z)).unwrap(),
    );
    drag.move_to(mm(-58.5, SOUTH_Z));
    let press = run.place_of(mm(-100.0, SOUTH_Z));
    assert_eq!(
        drag.length(),
        run.length - press,
        "snapped to the run's end"
    );
    drag.cancel();
    // a parcel's frontage end: zone the side whole with houses (from 1.5 m inside each of its
    // ends: both snap), then press 2 m past a parcel's corner on the south curb
    let metres = |p: Point| (p[0] as f64 / 1000.0, p[1] as f64 / 1000.0);
    let (start, end) = (run.point_at(1_500), run.point_at(run.length - 1_500));
    let whole = gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[metres(start), metres(end)],
    );
    assert_eq!(
        whole.length, run.length,
        "both ends snapped to the run's ends"
    );
    core.adopt_book_and_seal_take();
    let key = block_at(&core, -100.0, -100.0);
    let entry = core.parcels.free_block(key).unwrap();
    let o = entry.origin;
    let polygons: Vec<Vec<Point>> = (entry.free_parcels().iter())
        .map(|p| {
            p.polygon
                .iter()
                .map(|q| [q[0] + o[0], q[1] + o[1]])
                .collect()
        })
        .collect();
    let ends = run.frontage_ends(&polygons, SNAP_MM);
    let inner: Vec<i64> = (ends.iter().copied())
        .filter(|&e| e > 5_000 && e < run.length - 5_000)
        .filter(|&e| (run.point_at(e)[1] + 145_000).abs() < 100)
        .collect();
    assert!(!inner.is_empty(), "parcel ends along the curb: {ends:?}");
    let corner = run.point_at(inner[0]);
    let mut drag = ZoningDrag::default();
    let from = [corner[0] + 2_000, corner[1] - 2_000];
    drag.begin(ZoningDrag::press(&mut core, DragControl::Street, SHOPS, from).unwrap());
    drag.move_to(mm(-60.0, SOUTH_Z));
    assert_eq!(
        drag.lines()[0].1[0],
        corner,
        "the press 2 m past a parcel's end starts on it"
    );
    drag.cancel();
    // the least stretch: 20 m of shops is under their W of 23.35 m, refused with its words; 20 m
    // of houses is over their W; erase and keep empty have none
    let (lines, revision) = (lines_hash(&core), core.parcels.free_revision());
    let short = gesture(
        &mut core,
        DragControl::Street,
        SHOPS,
        &[(-120.0, SOUTH_Z), (-100.0, SOUTH_Z)],
    );
    assert_eq!(
        short.committed,
        Committed {
            written: 0,
            click: false,
            reason: Some(TOO_SHORT)
        }
    );
    core.adopt_book_and_seal_take();
    assert_eq!(
        (lines_hash(&core), core.parcels.free_revision()),
        (lines, revision)
    );
    // each 3 m stretch stands in the middle of its own parcel of the south curb, more than 3 m
    // from every parcel end, so that no end snaps it (round P7b: at fixed places the cut decides
    // where the ends fall, and the houses' larger rectangle left no end there after the erase)
    assert!(inner.len() >= 3, "two parcels along the south curb: {inner:?}");
    for (value, pair) in [LineValue::Erase, LineValue::KeepEmpty]
        .into_iter()
        .zip(inner.windows(2))
    {
        let mid = (pair[0] + pair[1]) / 2;
        let x = |e: i64| run.point_at(e)[0] as f64 / 1_000.0;
        let tiny = gesture(
            &mut core,
            DragControl::Street,
            value,
            &[(x(mid - 1_500), SOUTH_Z), (x(mid + 1_500), SOUTH_Z)],
        );
        assert_eq!(tiny.committed.written, 1, "{value:?}: {:?}", tiny.committed);
    }
}

/// F3-3, the click: a release within 1 m of the press recolours a parcel of a land use that
/// shares a cut with the chosen one (one line per part of its frontage; nothing moves), says
/// "drag along the street to rezone" on a parcel of another cut, and does nothing elsewhere: a
/// plain click beside a road writes no line. The Block control zones every side of its block,
/// as one step; the Street control never does.
#[test]
fn a_click_recolours_within_a_cut_and_nothing_else() {
    let mut core = grid_city();
    let lines = lines_hash(&core);
    let beside = gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[(-100.0, SOUTH_Z), (-100.4, SOUTH_Z)],
    );
    assert_eq!(
        beside.committed,
        Committed {
            written: 0,
            click: true,
            reason: None
        }
    );
    let inside = gesture(&mut core, DragControl::Street, HOUSES, &[(-100.0, -100.0)]);
    assert_eq!(
        inside.committed.written, 0,
        "a click in a block's middle zones nothing"
    );
    assert_eq!(lines_hash(&core), lines);
    // the south side with houses (the side runs on round the block's south-west bend), then a
    // click on a middle parcel and on the parcels at both ends of the run
    gesture(
        &mut core,
        DragControl::Street,
        HOUSES,
        &[(-142.0, SOUTH_Z), (-58.0, SOUTH_Z)],
    );
    core.adopt_book_and_seal_take();
    let key = block_at(&core, -100.0, -100.0);
    let before = core.parcels.free_block(key).unwrap().clone();
    let inside_of = |polygon: &[Point]| {
        let n = polygon.len() as i64;
        let s = polygon
            .iter()
            .fold([0, 0], |s, p| [s[0] + p[0], s[1] + p[1]]);
        [s[0] / n + before.origin[0], s[1] / n + before.origin[1]]
    };
    let parcels = before.free_parcels();
    let middle = parcels.len() / 2;
    for i in [middle, 0, parcels.len() - 1] {
        let at = inside_of(&parcels[i].polygon);
        let at = (at[0] as f64 / 1000.0, at[1] as f64 / 1000.0);
        let click = gesture(
            &mut core,
            DragControl::Street,
            ROWS,
            &[at, (at.0 + 0.5, at.1)],
        );
        assert!(click.committed.click);
        assert!(
            click.committed.written >= 1,
            "parcel {i}: {:?}",
            click.committed
        );
        core.adopt_book_and_seal_take();
        let after = core.parcels.free_block(key).unwrap();
        let polygons = |e: &crate::simulation::parcels::book::FreeBlock| -> Vec<Vec<Point>> {
            e.free_parcels().iter().map(|p| p.polygon.clone()).collect()
        };
        assert_eq!(
            polygons(after),
            polygons(&before),
            "a recolouring moves no parcel"
        );
        assert_eq!(after.cut.land_use[i], Some(LandUse::ResidentialMedium));
        check(&mut core, "recoloured");
    }
    // across cuts: nothing, and the words
    let lines = lines_hash(&core);
    let at = inside_of(&parcels[middle].polygon);
    let at = (at[0] as f64 / 1000.0, at[1] as f64 / 1000.0);
    let across = gesture(&mut core, DragControl::Street, SHOPS, &[at]);
    assert_eq!(
        across.committed,
        Committed {
            written: 0,
            click: true,
            reason: Some(DRAG_TO_REZONE)
        }
    );
    assert_eq!(lines_hash(&core), lines);
    // the Block control: every side of block (0, 0), one step
    let block = gesture(&mut core, DragControl::Block, INDUSTRY, &[(0.0, 0.0)]);
    assert_eq!(block.committed.written, 4, "{:?}", block.committed);
    assert_eq!(block.lines.len(), 4);
}

/// F3-3, cancel and the changed city: a cancel writes nothing; a new press drops the drag in
/// progress; a road edit while the pointer is down refuses the release with its words; a press
/// the bridge refuses (no street within reach) drops the drag and keeps its words.
#[test]
fn a_drag_whose_streets_changed_writes_nothing() {
    let mut core = grid_city();
    let mut drag = ZoningDrag::default();
    drag.begin(
        ZoningDrag::press(&mut core, DragControl::Street, HOUSES, mm(-140.0, SOUTH_Z)).unwrap(),
    );
    drag.move_to(mm(-60.0, SOUTH_Z));
    road(&mut core, (-100.0, -150.0), (-100.0, -50.0));
    core.adopt_book_and_seal_take();
    let lines = lines_hash(&core);
    let outcome = drag.commit(&mut core, mm(-60.0, SOUTH_Z));
    assert_eq!(
        outcome,
        Committed {
            written: 0,
            click: false,
            reason: Some(CHANGED)
        }
    );
    assert_eq!(lines_hash(&core), lines);
    assert!(!drag.is_active());
    // a second press drops the first
    drag.begin(
        ZoningDrag::press(&mut core, DragControl::Street, HOUSES, mm(60.0, SOUTH_Z)).unwrap(),
    );
    drag.move_to(mm(90.0, SOUTH_Z));
    drag.begin(ZoningDrag::press(&mut core, DragControl::Street, SHOPS, mm(60.0, -53.0)).unwrap());
    assert!(
        drag.lines().is_empty(),
        "the new press's stretch has no length yet"
    );
    drag.refuse(words::NO_STREET);
    assert!(!drag.is_active());
    assert_eq!(drag.reason(), Some(words::NO_STREET));
}

/// F3-4: one undo step a gesture (a block gesture's lines one step); the lines, the cache and the
/// raster exact after each undo and redo; a road edit between a gesture and its undo is undone
/// first and gives the gesture's parcels back.
#[test]
fn each_gesture_is_one_undo_step() {
    let mut core = grid_city();
    let state = |core: &mut SimCore| {
        core.adopt_book_and_seal_take();
        let raster = core.parcels.raster();
        let mut h = std::hash::DefaultHasher::new();
        for chunk in raster.chunks() {
            std::hash::Hash::hash(&chunk, &mut h);
            std::hash::Hash::hash(raster.chunk_bytes(chunk).unwrap(), &mut h);
        }
        let free: Vec<_> = core
            .parcels
            .painted_blocks()
            .map(|(k, e)| (k, e.clone()))
            .collect();
        (
            core.parcels.lines().iter().cloned().collect::<Vec<_>>(),
            std::hash::Hasher::finish(&h),
            free,
        )
    };
    let mut states = vec![state(&mut core)];
    for (control, value, points) in [
        (
            DragControl::Street,
            HOUSES,
            vec![(-140.0, SOUTH_Z), (-70.0, SOUTH_Z)],
        ),
        (DragControl::Block, SHOPS, vec![(100.0, -100.0)]),
        (
            DragControl::Street,
            INDUSTRY,
            vec![(-120.0, SOUTH_Z), (-90.0, SOUTH_Z)],
        ),
    ] {
        let dragged = gesture(&mut core, control, value, &points);
        assert!(dragged.committed.written >= 1);
        check(&mut core, "after a gesture");
        states.push(state(&mut core));
    }
    for at in (0..3).rev() {
        assert!(core.undo_action_internal(), "the gesture's undo");
        assert!(state(&mut core) == states[at], "undo to state {at}");
        check(&mut core, "undone");
    }
    for (at, expected) in states.iter().enumerate().skip(1) {
        assert!(core.redo_terrain_action_internal(), "the gesture's redo");
        assert!(state(&mut core) == *expected, "redo to state {at}");
    }
    // a road through the zoned block after a gesture: the road's undo first, then the gesture's
    road(&mut core, (-100.0, -150.0), (-100.0, -50.0));
    core.adopt_book_and_seal_take();
    assert!(
        core.parcels.lines().iter().count() == states[3].0.len(),
        "a road writes no line"
    );
    assert!(core.undo_action_internal(), "the road's undo");
    core.finalize_network_render_products();
    assert!(state(&mut core) == states[3], "the gesture's parcels back");
    assert!(core.undo_action_internal(), "the gesture's undo");
    assert!(state(&mut core) == states[2]);
}

/// The south run of block (-100, -100): its area holds its edges; the run is the south curb
/// alone, from the curb return at the grid's corner (-150, -150), a street corner since round B2,
/// to the junction's at x = -57: 86 m (170 to 180 m before round B2, when it ran on round the
/// bend up the west curb).
#[test]
fn the_area_of_a_run_holds_its_edges() {
    let core = grid_city();
    let world = *core.parcels.world();
    let run = Run::pick(core.parcels.store(), &world, mm(-100.0, SOUTH_Z)).unwrap();
    let area = run.area(0).unwrap();
    for e in &run.edges {
        for p in [e.a, e.b] {
            assert!(p[0] >= area[0] && p[0] <= area[2] && p[1] >= area[1] && p[1] <= area[3]);
        }
    }
    assert_eq!(run.length, 86_000);
}

/// Round CL2 (`PARCEL-38`): a parcel corner standing beside the curb without being on it gives
/// its foot as a snap place, within the snap's reach and not beyond. A straight run of 100 m along
/// z = 0 towards +x: a parcel fronting it from x = 10 to 30 m, the corners of a parcel 0.84 m off
/// the curb at x = 45 and 50 m (CL1's corner house stood 0.84 m off), and those of one 5.2 m off
/// at x = 70 and 80 m.
#[test]
fn a_parcel_corner_beside_the_curb_gives_its_foot_as_a_snap_place() {
    let edge = |a: Point, b: Point, from: i64| RunEdge { a, b, from, to: from + (b[0] - a[0]) };
    let run = Run {
        pieces: Vec::new(),
        edges: vec![
            edge([0, 0], [40_000, 0], 0),
            edge([40_000, 0], [100_000, 0], 40_000),
        ],
        length: 100_000,
        ring: false,
    };
    let fronting = vec![[10_000, 0], [30_000, 0], [30_000, 40_000], [10_000, 40_000]];
    let beside = vec![[45_000, 840], [50_000, 840], [50_000, 40_000], [45_000, 40_000]];
    let far = vec![[70_000, 5_200], [80_000, 5_200], [80_000, 40_000], [70_000, 40_000]];
    assert_eq!(
        run.frontage_ends(&[fronting.clone(), beside, far], SNAP_MM),
        [10_000, 30_000, 45_000, 50_000],
        "the frontage's ends, and the feet of the corners 0.84 m off the curb; none 5.2 m off"
    );
    assert_eq!(run.frontage_ends(&[fronting], 0), [10_000, 30_000]);
}

fn median(values: &mut [f64]) -> (f64, f64) {
    values.sort_by(f64::total_cmp);
    (values[values.len() / 2], values[values.len() - 1])
}

/// Bar F3-5's record (release, the benchmark city's roads from `PARCEL_CITY_ROADS`, as round F2's
/// record reads them): per drag, what the core is held for at the press (the run's pick and the
/// copies), each move's own work and its preview's cut off the core, and the release's line step,
/// on the city bare and zoned whole with houses; a stretch on one block (20 moves of 3 m) and the
/// run across the most blocks a sampled press takes, dragged whole. A move takes no core.
#[test]
#[ignore = "release F3 record on the benchmark city: PARCEL_CITY_ROADS names the file of its roads"]
fn drag_record_on_the_benchmark_city() {
    use crate::simulation::network::roadbed::RoadbedSystem;
    use crate::simulation::parcels::blocks::RoadBlock;
    use crate::simulation::parcels::blocks::bench::{CityRoads, lay_out};
    use crate::simulation::parcels::book::tests::inside_point;
    use std::time::Instant;
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let path = std::env::var("PARCEL_CITY_ROADS").expect("PARCEL_CITY_ROADS");
    let city = CityRoads::read(std::path::Path::new(&path)).expect("the city's roads");
    let mut graph = city.graph;
    lay_out(&mut graph);
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(&graph);
    let _ = roadbed.take_rebuilt_owners();
    let base = ParcelBook::from_roads(city.world, &graph, &roadbed);
    let blocks: Vec<RoadBlock> = base.store().road_blocks().blocks;
    let mut zoned = base.clone_for_test();
    let whole: Vec<(LineValue, Vec<Point>)> = (blocks.iter())
        .flat_map(|b| block_lines(b, base.lines(), &mut crate::simulation::parcels::frontage::MatchCounters::default()))
        .map(|points| (HOUSES, points))
        .collect();
    zoned.write_lines(whole).expect("valid lines");
    let presses: Vec<Point> = (blocks.iter().step_by(blocks.len().max(21) / 21))
        .filter_map(inside_point)
        .collect();
    for (name, mut book) in [("bare", base.clone_for_test()), ("zoned", zoned)] {
        let (mut press_ms, mut begin_ms, mut move_ms, mut cut_ms, mut commit_ms) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut chunks, mut touched) = (Vec::new(), Vec::new());
        // round PF1: each move's window on the copy by its counters, and the copy of the lines
        // a press and every move make
        let mut windows: Vec<[u64; 7]> = Vec::new();
        let mut copy_ms = Vec::new();
        let mut longest: Option<(usize, Point)> = None;
        for &at in &presses {
            let started = Instant::now();
            let Some(press) = ZoningDrag::press_on(&book, DragControl::Street, SHOPS, at) else {
                continue;
            };
            press_ms.push(ms(started));
            let mut drag = ZoningDrag::default();
            let started = Instant::now();
            drag.begin(press);
            begin_ms.push(ms(started));
            let (run, from) = {
                let g = drag.gesture.as_ref().unwrap();
                (g.run.clone().unwrap(), g.press_place)
            };
            if longest.is_none_or(|(n, _)| run.pieces.len() > n) {
                longest = Some((run.pieces.len(), at));
            }
            let plan = drag.plan().unwrap();
            for k in 1..=20 {
                let cursor = run.point_at((from + 3_000 * k).min(run.length));
                let started = Instant::now();
                drag.move_to(cursor);
                move_ms.push(ms(started));
                let started = Instant::now();
                let cut = plan.cut(drag.lines());
                cut_ms.push(ms(started));
                chunks.push(cut.chunks.len());
                touched.push(cut.entries.len());
                let w = cut.window.unwrap_or_default();
                windows.push([
                    w.window_cells,
                    w.fall_back_cells,
                    w.cells_read,
                    w.shapes,
                    w.overlay_vertices,
                    w.in_scope,
                    w.made,
                ]);
            }
            let started = Instant::now();
            std::hint::black_box(book.lines().clone());
            copy_ms.push(ms(started));
            let lines = drag.lines().to_vec();
            if lines.is_empty() {
                continue;
            }
            let started = Instant::now();
            let step = book.write_lines(lines).expect("a valid line");
            commit_ms.push(ms(started));
            book.apply_lines(&step, false);
        }
        let report = |values: &mut Vec<f64>| {
            let (m, w) = median(values);
            format!("{m:.3} median, {w:.3} worst")
        };
        eprintln!(
            "F3 record {name}: {} drags; press (core held) {}; begin (off) {}; move (no core) {}; cut a move (off) {}; release's step (core held) {}; chunks a preview {:?}..{:?}, blocks touched {:?}..{:?}",
            press_ms.len(),
            report(&mut press_ms),
            report(&mut begin_ms),
            report(&mut move_ms),
            report(&mut cut_ms),
            report(&mut commit_ms),
            chunks.iter().min(),
            chunks.iter().max(),
            touched.iter().min(),
            touched.iter().max()
        );
        // round PF1 (`docs/parcels.md` 20.32, "Analysis: round PF1"): what the moves' windows
        // read and made (the presses lie in closed blocks), and the lines' copy
        let most = |k: usize| windows.iter().map(|w| w[k]).max().unwrap_or(0);
        let mean = |k: usize| windows.iter().map(|w| w[k]).sum::<u64>() / windows.len().max(1) as u64;
        eprintln!(
            "PF1 drag {name}: {} moves' windows, mean and most: {} and {} cells (fall-back {} and {}), {} and {} cells read, {} and {} shapes, {} and {} overlay vertices, {} and {} entries in scope, {} and {} blocks made; the copy of the book's {} lines {}",
            windows.len(),
            mean(0),
            most(0),
            mean(1),
            most(1),
            mean(2),
            most(2),
            mean(3),
            most(3),
            mean(4),
            most(4),
            mean(5),
            most(5),
            mean(6),
            most(6),
            book.lines().iter().count(),
            report(&mut copy_ms)
        );
        // the run across the most blocks of the sampled presses, dragged whole
        let (pieces, at) = longest.unwrap();
        let mut probe = ZoningDrag::default();
        probe.begin(ZoningDrag::press_on(&book, DragControl::Street, SHOPS, at).unwrap());
        let run = probe.gesture.as_ref().unwrap().run.clone().unwrap();
        // pressed half a metre from the run's start (snapped to it), released at its end
        let start = run.point_at(500);
        let mut times = Vec::new();
        let mut shape = (0, 0, 0);
        for _ in 0..5 {
            let started = Instant::now();
            let press = ZoningDrag::press_on(&book, DragControl::Street, SHOPS, start).unwrap();
            let held = ms(started);
            let mut drag = ZoningDrag::default();
            drag.begin(press);
            drag.move_to(run.point_at(run.length));
            let started = Instant::now();
            let cut = drag.plan().unwrap().cut(drag.lines());
            times.push((held, ms(started)));
            shape = (run.length, cut.entries.len(), cut.chunks.len());
        }
        let (mut held, mut cut): (Vec<f64>, Vec<f64>) = times.into_iter().unzip();
        eprintln!(
            "F3 record {name}: the longest run, {pieces} sides, {} m, {} blocks touched, {} chunks: press {}; cut {}",
            shape.0 / 1000,
            shape.1,
            shape.2,
            report(&mut held),
            report(&mut cut)
        );
    }
}

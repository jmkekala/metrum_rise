// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the site in a parcel (`docs/parcels.md` section 18.1), by coordinates: rectangular
//! parcels on the four world axes and askew, a site that is not symmetric (a `_left` and a
//! `_right` need), a curved frontage, dead-end parcels, joined plots of the strips and of the box
//! split, a parcel much larger than the need, and the pose made again from its saved form.
//!
//! [`check_site`] is what holds afterwards, read independently of the pose function: the
//! rectangle inside the plot (exact), the need inside the rectangle, the saved form, and every
//! lot corner and given point read twice, through the engine's pose and the game's own basis
//! (`building_local_xz_basis`) and through `PlotNeed::place` and the rectangle's frame. The
//! price list's record runs it on every pose it finds.

use super::*;
use crate::simulation::buildings::allocator::building_local_xz_basis;
use crate::simulation::parcels::box_split::box_split_tree;
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::fixtures::test_blocks;
use crate::simulation::parcels::geom::{Place, inside_land, point_in_polygon};
use crate::simulation::parcels::joined::{TreeScratch, joined_nodes, strip_sites};
use crate::simulation::parcels::rect::rect_any;
use crate::simulation::parcels::strips::strips;
use crate::simulation::parcels::types::{BlockInput, Parcel, ParcelKind, Profile, StreetSide};
use godot::prelude::Vector2;

/// What [`check_site`] measured on one placed site.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SiteCheck {
    /// The greatest distance, in millimetres, between a point read through the game's basis and
    /// the same point read through `PlotNeed::place`, each counted from its own reading of the
    /// asset's origin.
    pub(crate) reading_mm: f64,
    /// The greatest distance, in millimetres, from the integer origin to the exact one.
    pub(crate) origin_mm: f64,
    /// The greatest distance, in millimetres, by which a lot corner or point read through the
    /// engine's `f32` pose, rounded to the millimetre, lies outside the plot.
    pub(crate) outside_mm: f64,
}

/// A need of `w` by `d` millimetres centred on its origin, fronting `+Z`: the shape of every
/// need an asset gives.
pub(crate) fn centred(w: i64, d: i64) -> PlotNeed {
    PlotNeed {
        width: w,
        depth: d,
        origin: [w / 2, d / 2],
        front: [0, 1],
    }
}

// The asset-local point (millimetres) of the need-frame point `[along, back]`: the inverse of
// `PlotNeed::place`.
fn local_of(need: &PlotNeed, at: [i64; 2]) -> [i64; 2] {
    let [fx, fz] = need.front.map(i64::from);
    let (a, b) = (at[0] - need.origin[0], at[1] - need.origin[1]);
    // a along the right-hand axis [fz, -fx], b back from the street, against the frontage
    [a * fz - b * fx, -a * fx - b * fz]
}

// A world point (millimetres) read through the engine's pose and the game's basis, as
// `building_local_xz_pos` reads an anchor, in metres.
fn game_reading(pose: &EnginePose, need: &PlotNeed, local: [i64; 2]) -> Vector2 {
    let facing = Vector2::new(pose.facing_dir[0], pose.facing_dir[1]);
    let forward = [f32::from(need.front[0]), 0.0, f32::from(need.front[1])];
    let (bx, bz) = building_local_xz_basis(facing, forward);
    Vector2::new(pose.center_x, pose.center_y)
        + bx * (local[0] as f32 / 1000.0)
        + bz * (local[1] as f32 / 1000.0)
}

// The same point through `PlotNeed::place` and the rectangle's frame, in `f64` millimetres:
// `O + C + (W / 2 - along) û + (back - D / 2) n`.
fn need_reading(saved: &SavedSite, rect: &FoundRect, need: &PlotNeed, local: [i64; 2]) -> [f64; 2] {
    let [along, back] = need.place(local);
    let (num, den) = rect.centre();
    let (ux, uz) = (rect.dir[0] as f64, rect.dir[1] as f64);
    let l = (ux * ux + uz * uz).sqrt();
    let (ux, uz) = (ux / l, uz / l);
    let a = need.width as f64 / 2.0 - along as f64;
    let b = back as f64 - need.depth as f64 / 2.0;
    [
        saved.block_origin[0] as f64 + num[0] as f64 / den as f64 + a * ux - b * uz,
        saved.block_origin[1] as f64 + num[1] as f64 / den as f64 + a * uz + b * ux,
    ]
}

// How far, in millimetres, the point `q` lies outside `polygon`; 0 inside or on it.
fn outside_by(polygon: &[Point], q: Point) -> f64 {
    if point_in_polygon(polygon, q) != Place::Outside {
        return 0.0;
    }
    let m = polygon.len();
    (0..m)
        .map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % m]);
            let (dx, dz) = ((b[0] - a[0]) as f64, (b[1] - a[1]) as f64);
            let (px, pz) = ((q[0] - a[0]) as f64, (q[1] - a[1]) as f64);
            let t = ((px * dx + pz * dz) / (dx * dx + dz * dz)).clamp(0.0, 1.0);
            ((px - t * dx).powi(2) + (pz - t * dz).powi(2)).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// What holds for a site placed in `plot` (`docs/parcels.md` section 18.1), checked without the
/// pose function's own steps:
///
/// - the saved form gives the rectangle and the pose again, equal;
/// - the rectangle lies inside the plot by the exact test (`inside_land`, in the frame's
///   integer coordinates), and the need inside the rectangle (`width^2 >= W^2 |dir|^2`);
/// - the integer origin lies within 1 mm of the exact one on each axis;
/// - every lot corner and every point of `points` (asset-local millimetres), read through the
///   engine's pose and the game's basis, is where `PlotNeed::place` puts it within 1 mm, and
///   lies in the plot within 2 mm.
///
/// Returns the measured distances, or what failed.
pub(crate) fn check_site(
    plot: &Plot<'_>,
    need: &PlotNeed,
    placed: &PlacedSite,
    points: &[[i64; 2]],
) -> Result<SiteCheck, String> {
    let (rect, saved, pose) = (placed.rect, placed.saved, placed.pose);
    if SavedSite::of(plot.origin, &rect) != saved || saved.rect(need) != rect {
        return Err(format!(
            "the saved form does not give the rectangle {rect:?}"
        ));
    }
    if saved.pose(need) != pose {
        return Err(format!("the saved form does not give the pose {pose:?}"));
    }
    // the rectangle and the plot in the frame's integer coordinates: a turn and a scaling
    let frame = |x: Point| {
        let d = sub(x, rect.anchor);
        [dot(rect.dir, d) as i64, cross(rect.dir, d) as i64]
    };
    let land: Vec<Point> = plot.polygon.iter().map(|&x| frame(x)).collect();
    let (t0, h0) = (rect.along as i64, rect.across as i64);
    let (t1, h1) = (t0 + rect.width as i64, h0 + rect.depth as i64);
    if !inside_land(&land, &[[t0, h0], [t1, h0], [t1, h1], [t0, h1]]) {
        return Err(format!("the rectangle {rect:?} leaves the plot"));
    }
    let l2 = len2(rect.dir);
    let (w2, d2) = (i128::from(need.width).pow(2), i128::from(need.depth).pow(2));
    if rect.width * rect.width < w2 * l2 || rect.depth * rect.depth < d2 * l2 {
        return Err(format!("the need is larger than the rectangle {rect:?}"));
    }
    let mut check = SiteCheck::default();
    let exact_origin = need_reading(&saved, &rect, need, [0, 0]);
    let origin_error = [0, 1].map(|c| (pose.origin[c] as f64 - exact_origin[c]).abs());
    // The pose rounds the centre and the offset to the millimetre each, so 1 mm is reached
    // exactly when both stand at a half (an odd need width on an axis-aligned frame); the
    // reading in `f64` at world scale adds about 1e-10 mm to it.
    if origin_error.iter().any(|&e| e > 1.0 + 1e-6) {
        return Err(format!("the origin {pose:?} is off {origin_error:?} mm"));
    }
    check.origin_mm = origin_error[0].hypot(origin_error[1]);
    let engine = pose.to_engine();
    let game_origin = game_reading(&engine, need, [0, 0]);
    let corners = [
        [0, 0],
        [need.width, 0],
        [need.width, need.depth],
        [0, need.depth],
    ];
    let lot = corners.map(|c| local_of(need, c));
    for &local in lot.iter().chain(points) {
        let game = game_reading(&engine, need, local);
        let exact = need_reading(&saved, &rect, need, local);
        let read = [
            f64::from(game.x - game_origin.x) * 1000.0 - (exact[0] - exact_origin[0]),
            f64::from(game.y - game_origin.y) * 1000.0 - (exact[1] - exact_origin[1]),
        ];
        let reading = read[0].hypot(read[1]);
        if reading > 1.0 {
            return Err(format!("the point {local:?} is read {reading} mm apart"));
        }
        check.reading_mm = check.reading_mm.max(reading);
        let world = [
            (f64::from(game.x) * 1000.0).round() as i64 - plot.origin[0],
            (f64::from(game.y) * 1000.0).round() as i64 - plot.origin[1],
        ];
        let outside = outside_by(plot.polygon, world);
        if outside > 2.0 {
            return Err(format!(
                "the point {local:?} lies {outside} mm outside the plot"
            ));
        }
        check.outside_mm = check.outside_mm.max(outside);
    }
    Ok(check)
}

// Places `need` in `plot`, checks it and returns it.
fn placed(plot: &Plot<'_>, need: &PlotNeed, points: &[[i64; 2]]) -> PlacedSite {
    let site = place_site(plot, need, &mut RectScratch::default()).expect("the need fits");
    if let Err(why) = check_site(plot, need, &site, points) {
        panic!("{why}");
    }
    site
}

// The world point (millimetres, rounded) of an asset-local point through the engine's pose.
fn world_of(site: &PlacedSite, need: &PlotNeed, local: [i64; 2]) -> Point {
    let at = game_reading(&site.pose.to_engine(), need, local);
    [
        (f64::from(at.x) * 1000.0).round() as i64,
        (f64::from(at.y) * 1000.0).round() as i64,
    ]
}

fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

fn scale(a: Point, k: i64, by: i64) -> Point {
    [a[0] * k / by, a[1] * k / by]
}

// A block origin in the world: the corner of a world cell.
const O: Point = [1_024_000, -512_000];

// A rectangular parcel from `a`, `w` along the unit direction `d / dl` and `depth` into the
// land on its left, frontage on its first edge.
fn rect_parcel(a: Point, d: Point, dl: i64, w: i64, depth: i64) -> Vec<Point> {
    let n = [-d[1], d[0]];
    let along = scale(d, w, dl);
    let back = scale(n, depth, dl);
    vec![a, add(a, along), add(add(a, along), back), add(a, back)]
}

#[test]
fn a_parcel_on_each_world_axis_and_askew_holds_its_house_unmirrored() {
    let need = centred(20_000, 30_000);
    // a driveway of a `_left` house: 6 m to the asset's left of its centre, on the street line
    let drive = [-6_000, 15_000];
    let a = [5_000, 7_000];
    for (d, dl) in [
        ([1, 0], 1),
        ([0, 1], 1),
        ([-1, 0], 1),
        ([0, -1], 1),
        ([4, 3], 5),
    ] {
        let polygon = rect_parcel(a, d, dl, 20_000, 30_000);
        let front = [true, false, false, false];
        let plot = Plot {
            origin: O,
            polygon: &polygon,
            front: &front,
        };
        let site = placed(&plot, &need, &[drive]);
        let n = [-d[1], d[0]];
        // the asset's origin on the parcel's centre, facing the street
        let centre = add(add(O, a), add(scale(d, 10_000, dl), scale(n, 15_000, dl)));
        assert_eq!(site.pose.origin, centre, "{d:?}");
        let facing = site.pose.to_engine().facing_dir;
        let want = [-n[0] as f64 / dl as f64, -n[1] as f64 / dl as f64].map(|v| v as f32);
        assert_eq!(facing, want, "{d:?}");
        // seen from the street the asset's left is the parcel's far end along the street:
        // its driveway 16 m from the parcel's start, not 4 m (a mirror)
        let at = world_of(&site, &need, drive);
        let want = add(add(O, a), scale(d, 16_000, dl));
        assert!(
            (at[0] - want[0]).abs() <= 1 && (at[1] - want[1]).abs() <= 1,
            "{d:?}: the driveway at {at:?}, not {want:?}"
        );
    }
}

#[test]
fn a_left_and_a_right_site_stand_where_their_needs_say() {
    // hand-made needs whose origin is off the rectangle's centre: the `_left` asset stands
    // 7 m from its lot's left street corner (seen from the street), the `_right` one 13 m;
    // both 12 m back
    let left = PlotNeed {
        width: 20_000,
        depth: 20_000,
        origin: [7_000, 12_000],
        front: [0, 1],
    };
    let right = PlotNeed {
        origin: [13_000, 12_000],
        ..left
    };
    // a street along +x, the land at +z: seen from the street the left is +x
    let polygon = rect_parcel([0, 0], [1, 0], 1, 20_000, 20_000);
    let front = [true, false, false, false];
    let plot = Plot {
        origin: O,
        polygon: &polygon,
        front: &front,
    };
    assert_eq!(
        placed(&plot, &left, &[]).pose.origin,
        add(O, [13_000, 12_000])
    );
    assert_eq!(
        placed(&plot, &right, &[]).pose.origin,
        add(O, [7_000, 12_000])
    );
    // askew by 3-4-5: the offset (3 m along the street, 2 m in) turned exactly
    let polygon = rect_parcel([0, 0], [4, 3], 5, 20_000, 20_000);
    let plot = Plot {
        polygon: &polygon,
        ..plot
    };
    let site = placed(&plot, &left, &[]);
    assert_eq!(site.pose.origin, add(O, [2_000 + 1_200, 14_000 + 3_400]));
    // askew by an irrational turn, (1, 2) / sqrt 5: rounded to the millimetre, checked
    // against the exact point within 1 mm by `check_site`
    let polygon = vec![[0, 0], [9_000, 18_000], [-5_000, 25_000], [-14_000, 7_000]];
    let plot = Plot {
        polygon: &polygon,
        ..plot
    };
    let off = PlotNeed {
        width: 20_000,
        depth: 15_000,
        origin: [6_000, 9_000],
        front: [0, 1],
    };
    let site = placed(&plot, &off, &[]);
    assert_eq!(site.rect.dir, [9_000, 18_000]);
}

#[test]
fn a_need_fronting_another_axis_is_read_through_the_games_basis() {
    // the 2 x 3 lot of an asset whose frontage is asset +X: 30 m along the street
    let need = PlotNeed {
        width: 30_000,
        depth: 20_000,
        origin: [15_000, 10_000],
        front: [1, 0],
    };
    // a driveway on the frontage edge, 5 m towards the asset's -Z
    let drive = [10_000, -5_000];
    for (d, dl) in [([1, 0], 1), ([0, -1], 1), ([-4, 3], 5)] {
        let polygon = rect_parcel([2_000, 3_000], d, dl, 35_000, 25_000);
        let front = [true, false, false, false];
        let plot = Plot {
            origin: O,
            polygon: &polygon,
            front: &front,
        };
        let site = placed(&plot, &need, &[drive]);
        // along = 15 m + 5 m (asset -Z is right of the street seen from it), so 10 m from the
        // rectangle's start along the street, on the street line
        let at = world_of(&site, &need, drive);
        let want = add(add(O, [2_000, 3_000]), scale(d, 10_000, dl));
        assert!(
            (at[0] - want[0]).abs() <= 1 && (at[1] - want[1]).abs() <= 1,
            "{d:?}: the driveway at {at:?}, not {want:?}"
        );
    }
}

#[test]
fn a_curved_frontage_puts_the_site_on_its_chord() {
    // the curb dips 1.5 m into the street between two bends: three frontage edges
    let polygon = vec![
        [0, 0],
        [12_000, -1_500],
        [24_000, -1_500],
        [36_000, 0],
        [36_000, 35_000],
        [0, 35_000],
    ];
    let front = [true, true, true, false, false, false];
    let plot = Plot {
        origin: O,
        polygon: &polygon,
        front: &front,
    };
    let need = centred(20_000, 30_000);
    let site = placed(&plot, &need, &[]);
    // on the run's chord at the lowest height that holds it, from the run's start
    assert_eq!((site.rect.anchor, site.rect.dir), ([0, 0], [36_000, 0]));
    assert_eq!(site.pose.origin, add(O, [10_000, 15_000]));
    assert_eq!(site.pose.to_engine().facing_dir, [0.0, -1.0]);
    // a frontage that bends round a corner: two edges at right angles, the site on one of them
    let polygon = vec![[0, 0], [30_000, 0], [30_000, 30_000], [0, 30_000]];
    let front = [true, true, false, false];
    let plot = Plot {
        polygon: &polygon,
        front: &front,
        ..plot
    };
    placed(&plot, &centred(20_000, 20_000), &[]);
}

#[test]
fn a_dead_end_parcel_is_placed_at_its_cap_or_not_at_all() {
    // a flag of a parcel: 6 m at the cap, the room behind it. The need fits only away from the
    // street, so no site stands on it.
    let polygon = vec![
        [0, 0],
        [6_000, 0],
        [6_000, 20_000],
        [30_000, 20_000],
        [30_000, 50_000],
        [0, 50_000],
    ];
    let front = [true, false, false, false, false, false];
    let plot = Plot {
        origin: O,
        polygon: &polygon,
        front: &front,
    };
    let need = centred(Profile::HOUSES.rect_width, Profile::HOUSES.rect_depth);
    assert!(
        rect_any(
            &polygon,
            need.width,
            need.depth,
            &mut RectScratch::default()
        )
        .is_some()
    );
    assert!(place_site(&plot, &need, &mut RectScratch::default()).is_none());
    // the test blocks' dead-end stubs: a dead-end parcel has about a drive's width of cap
    // (5 to 27 m), so of their 59 a 10 x 10 m need stands at the cap of 16 and a 20 x 20 m house
    // at the cap of none, though it fits further in on 57 (`docs/parcels.md` section 18.8; 97, 12
    // and 50 on the houses' cut before round P7b). Each pose found at a real cap holds.
    let houses = Profile::HOUSES;
    let mut taken = [0; 2];
    let mut away = 0;
    let mut flags = Vec::new();
    let mut scratch = RectScratch::default();
    for tb in test_blocks().iter().filter(|b| b.group == "stub9") {
        let block = tb
            .raw
            .to_block_with_guessed_dead_ends(tb.key, &houses)
            .expect("a valid test block");
        for p in strips(&block, &houses)
            .iter()
            .filter(|p| p.kind == ParcelKind::DeadEnd)
        {
            frontage_flags(&block, &p.polygon, &mut flags);
            let plot = Plot {
                origin: [0, 0],
                polygon: &p.polygon,
                front: &flags,
            };
            for (k, size) in [10_000, 20_000].into_iter().enumerate() {
                let need = centred(size, size);
                match place_site(&plot, &need, &mut scratch) {
                    Some(site) => {
                        check_site(&plot, &need, &site, &[]).unwrap_or_else(|why| panic!("{why}"));
                        taken[k] += 1;
                    }
                    None if size == 20_000
                        && rect_any(&p.polygon, size, size, &mut scratch).is_some() =>
                    {
                        away += 1;
                    }
                    None => {}
                }
            }
        }
    }
    assert_eq!((taken, away), ([16, 0], 57));
}

fn street_side(key: u64) -> StreetSide {
    StreetSide {
        start_key: key,
        end_key: key + 1,
        dead_end: false,
        rim: None,
    }
}

// A 200 x 60 m block with a street along its bottom (side 0) and one along its left edge (side
// 1), and a parcel of its bottom row `x0..x1` metres along the street, `depth` deep.
fn row_block() -> Block {
    Block::new(&BlockInput {
        corners: Vec::new(),
        key: 7,
        outline: vec![[0, 0], [200_000, 0], [200_000, 60_000], [0, 60_000]],
        edge_kind: vec![
            EdgeKind::Street,
            EdgeKind::Land,
            EdgeKind::Land,
            EdgeKind::Street,
        ],
        edge_side: vec![0, NO_SIDE, NO_SIDE, 1],
        sides: vec![street_side(10), street_side(20)],
        built: Vec::new(),
    })
    .expect("a valid block")
}

fn row_parcel(x0: i64, x1: i64, depth: i64) -> Parcel {
    let (x0, x1, depth) = (x0 * 1_000, x1 * 1_000, depth * 1_000);
    Parcel {
        polygon: vec![[x0, 0], [x1, 0], [x1, depth], [x0, depth]],
        kind: ParcelKind::Strip,
        anchor: [0, 0],
        front_start: x0,
        front_end: x1,
        pieces: 1,
    }
}

#[test]
fn a_joined_plot_of_two_or_three_strips_parcels_holds_the_site_on_its_side() {
    let block = row_block();
    let cases = [
        (
            vec![row_parcel(60, 80, 30), row_parcel(80, 100, 30)],
            30_000,
            [75_000, 10_000],
        ),
        (
            vec![
                row_parcel(60, 75, 30),
                row_parcel(75, 90, 30),
                row_parcel(90, 105, 30),
            ],
            40_000,
            [80_000, 10_000],
        ),
    ];
    let mut flags = Vec::new();
    for (parcels, w, centre) in cases {
        let need = centred(w, 20_000);
        let sites = strip_sites(&block, &Profile::HOUSES, &parcels, need.width, need.depth);
        assert_eq!(sites.groups.len(), 1);
        let g = &sites.groups[0];
        assert_eq!(g.count as usize, parcels.len());
        side_frontage(&block, &g.polygon, g.side, &mut flags);
        let plot = Plot {
            origin: O,
            polygon: &g.polygon,
            front: &flags,
        };
        let site = placed(&plot, &need, &[]);
        assert_eq!(site.pose.origin, add(O, centre));
        assert_eq!(site.pose.to_engine().facing_dir, [0.0, -1.0]);
    }
    // a corner parcel's union fronts two streets; on its own side it faces that side's street
    let corner = [row_parcel(0, 20, 30), row_parcel(20, 40, 30)];
    let polygon = vec![
        [0, 0],
        [20_000, 0],
        [40_000, 0],
        [40_000, 30_000],
        [20_000, 30_000],
        [0, 30_000],
    ];
    side_frontage(&block, &polygon, 0, &mut flags);
    assert_eq!(flags, [true, true, false, false, false, false]);
    side_frontage(&block, &polygon, 1, &mut flags);
    assert_eq!(flags, [false, false, false, false, false, true]);
    let sites = strip_sites(&block, &Profile::HOUSES, &corner, 30_000, 20_000);
    assert!(sites.groups.iter().all(|g| g.side == 0));
}

#[test]
fn a_joined_node_of_the_box_split_holds_a_factory() {
    // a 120 x 80 m block with a street on every edge, cut with the city's profile
    let block = Block::new(&BlockInput {
        corners: Vec::new(),
        key: 21,
        outline: vec![[0, 0], [120_000, 0], [120_000, 80_000], [0, 80_000]],
        edge_kind: vec![EdgeKind::Street; 4],
        edge_side: vec![0, 1, 2, 3],
        sides: (0..4).map(|i| street_side(100 + 10 * i)).collect(),
        built: Vec::new(),
    })
    .expect("a valid block");
    let split = box_split_tree(&block, &Profile::CITY);
    let need = centred(50_000, 40_000);
    let mut nodes = Vec::new();
    joined_nodes(
        &block,
        &split,
        need.width,
        need.depth,
        &mut TreeScratch::default(),
        &mut nodes,
    );
    assert!(!nodes.is_empty());
    let mut flags = Vec::new();
    for &i in &nodes {
        let node = &split.tree[i as usize];
        frontage_flags(&block, &node.polygon, &mut flags);
        let plot = Plot {
            origin: O,
            polygon: &node.polygon,
            front: &flags,
        };
        placed(&plot, &need, &[]);
    }
}

#[test]
fn a_parcel_much_larger_than_the_need_puts_it_at_the_first_place() {
    let polygon = rect_parcel([3_000, 4_000], [0, 1], 1, 100_000, 80_000);
    let front = [true, false, false, false];
    let plot = Plot {
        origin: O,
        polygon: &polygon,
        front: &front,
    };
    let kiosk = centred(10_000, 10_000);
    let site = placed(&plot, &kiosk, &[]);
    // a street along +z with the land at -x: the first 10 m of it, 5 m in
    assert_eq!(site.pose.origin, add(O, [3_000 - 5_000, 4_000 + 5_000]));
    assert_eq!(site.pose.to_engine().facing_dir, [1.0, 0.0]);
}

#[test]
fn the_saved_form_gives_the_pose_again_bit_for_bit() {
    let polygon = vec![[0, 0], [9_000, 18_000], [-5_000, 25_000], [-14_000, 7_000]];
    let front = [true, false, false, false];
    let plot = Plot {
        origin: [-3_584_000, 7_168_000],
        polygon: &polygon,
        front: &front,
    };
    let need = PlotNeed {
        width: 20_000,
        depth: 15_000,
        origin: [6_000, 9_000],
        front: [0, 1],
    };
    let site = placed(&plot, &need, &[]);
    // what a save keeps, rebuilt from its eight integers, and the pose made from it at a load
    let s = site.saved;
    let saved = SavedSite {
        block_origin: s.block_origin,
        anchor: s.anchor,
        dir: s.dir,
        along: s.along,
        across: s.across,
    };
    let again = saved.pose(&need);
    assert_eq!(again, site.pose);
    let (a, b) = (again.to_engine(), site.pose.to_engine());
    assert_eq!(
        [a.center_x, a.center_y, a.facing_dir[0], a.facing_dir[1]].map(f32::to_bits),
        [b.center_x, b.center_y, b.facing_dir[0], b.facing_dir[1]].map(f32::to_bits)
    );
    // and the same on every call
    for _ in 0..3 {
        assert_eq!(
            place_site(&plot, &need, &mut RectScratch::default()),
            Some(site)
        );
    }
}

#[test]
fn rounding_is_to_the_nearest_millimetre() {
    assert_eq!(nearest_over(5, 2), 3);
    assert_eq!(nearest_over(-5, 2), -2);
    assert_eq!(nearest_over(7, 4), 2);
    assert_eq!(nearest_over(-7, 4), -2);
    // 3 / (2 sqrt 2) = 1.06..., 5 / (2 sqrt 1) = 2.5 (away from zero)
    assert_eq!(nearest_over_root(3, 2), 1);
    assert_eq!(nearest_over_root(5, 1), 3);
    assert_eq!(nearest_over_root(-5, 1), -3);
    assert_eq!(nearest_over_root(0, 7), 0);
    // 1000 / (2 sqrt 5) = 223.6...
    assert_eq!(nearest_over_root(1_000, 5), 224);
    assert_eq!(frame_size(20_000, 5), 44_722);
}

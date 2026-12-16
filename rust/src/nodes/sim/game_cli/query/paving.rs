// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE paving` (`PARCEL-42` round YD1, `docs/parcels.md` section 21): what covers the
//! land each building on a generated plot holds, and how smooth the ground is that paving laid
//! on it would follow. A row per building on a built parcel whose land use has a recipe: the
//! land's area sampled on the `GL0` lattice (0.5 m, the drawn ground's own points) and split
//! into the building (its wall boxes), the paving (a site surface outside the walls) and the
//! rest, the rest by what the ground is there (the level pad, graded ground, natural ground);
//! then, per zone of the land (`front`: nearer the street than the pad's front edge and within
//! the pad's extent across, the strip the pad's ramp holds; `pad`: in the support footprint;
//! `around`: the rest, beside and behind the pad), the ground's height range and
//! the largest height difference between lattice points 0.5 m, 1 m and 5 m apart along the
//! world's axes, the steepest slope (the 0.5 m difference over its run) and the sharpest bend
//! (how far a point stands off the straight line between its neighbours 1 m either side), each
//! for the graded ground as drawn and for the base terrain before any grading; and `street`,
//! the land's street against the pad: the run from the pad's front edge to the street line,
//! the height of the road's top before the land (the sidewalk's back) less the pad's (before
//! the pad and over the land's whole width) and the fall an eased setback ramp of that run holds within placement's
//! cap (`setback_ramp_cap`). `grading` is what the site grades: the recipe rectangle's and the
//! pad's areas, how far from the pad the graded ground reaches and the greatest height it takes
//! up there, and per side of the pad (`front`, `back`, `left`, `right`: the land beyond that
//! edge of the pad's box) how far the drawn ground stands from the pad's height at the most.
//! `edge_rise_m` and `edge_fall_m` there are how far the drawn ground [`EDGE_OUT_M`] outside the
//! pad's outline stands above and below the pad (a 1:2 bank takes 5 cm of it; more is a wall's
//! step at the pad's edge, `TERRAIN-83`), and `neighbours` the other buildings' pads within
//! [`NEIGHBOUR_M`]: the gap between the two outlines, the other pad's height less this one's,
//! and the part of it the gap's 1:2 bank cannot grade (the wall at the lower pad's edge).
//! `level_joined_m2` is the unpaved land whose drawn ground lies within [`LEVEL_M`] of the
//! pad's height and joins the pad through paving, building or such ground (`level_apart_m2`:
//! the same ground cut off from the pad), `rule_share` the paving's share with it paved.
//!
//! `yard` (round YD2, 21.36 step 1) is the yard the site holds (its paved sides' bits:
//! 1 front, 2 back, 4 and 8 the side lines, 16 the whole land) beside what each test would
//! pave: `smooth`, the rule (slope and bend bars), and `level`, the first design's 25 mm test.
//! The summary's `yards` counts per class the plots paved on all four sides, some and none under
//! each test, and the neighbouring pairs (two shop or factory lands sharing a line of at least
//! 1 m): how many differ in whether the shared line is paved, and how many of those sharing a
//! street differ in the front's paving.
//!
//! Read from the site clients, the parcel book and the graded queries; nothing is decided here.
//! `O(A / 0.25 x (v + q))` a building for its land's area `A` in square metres, the `v`
//! vertices of its land, surfaces and walls and one graded point query `q` a lattice point,
//! and for the neighbours every other building's pad box once (a tool's read, not a path of
//! the game).

use super::super::stage::land_use_name;
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::paving::{
    YardInputs, YardScratch, YardTest, resolve_yard, side_facing,
};
use crate::simulation::buildings::allocator::{LandKind, setback_ramp_cap};
use crate::simulation::parcels::plot::Recipe;
use crate::simulation::terrain::graded::{GroundClass, TIE_IN_SLOPE, ramp_ease_m};
use godot::prelude::Vector2;
use serde_json::{Value, json};
use std::collections::BTreeMap;

// The `GL0` lattice's spacing, metres, and the area a lattice point stands for.
const STEP_M: f64 = 0.5;
const POINT_M2: f64 = STEP_M * STEP_M;

// How far from the pad's height the drawn ground may stand and count as level with it, metres.
const LEVEL_M: f64 = 0.025;

// How far outside the pad's outline the ground is read for a wall's step, metres, and the
// spacing of the readings along it.
const EDGE_OUT_M: f64 = 0.1;
// How near another building's pad counts as a neighbour, metres between the outlines.
const NEIGHBOUR_M: f64 = 24.0;

type P2 = [f64; 2];

// The area of `polygon`, square metres (the shoelace sum).
fn area(polygon: &[P2]) -> f64 {
    let n = polygon.len();
    let twice: f64 = (0..n)
        .map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    0.5 * twice.abs()
}

// The distance from `p` to the outline of `polygon`, metres. `O(n)`.
fn outline_distance(polygon: &[P2], p: P2) -> f64 {
    let n = polygon.len();
    (0..n)
        .map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % n]);
            let (d, w) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
            let length = d[0] * d[0] + d[1] * d[1];
            let t = if length > 0.0 {
                ((w[0] * d[0] + w[1] * d[1]) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (w[0] - t * d[0]).hypot(w[1] - t * d[1])
        })
        .fold(f64::MAX, f64::min)
}

// Whether `p` lies inside `polygon` (even-odd). `O(n)`.
fn holds(polygon: &[P2], p: P2) -> bool {
    let n = polygon.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
    }
    inside
}

fn world(points: &[Vector2]) -> Vec<P2> {
    points
        .iter()
        .map(|p| [f64::from(p.x), f64::from(p.y)])
        .collect()
}

// The zones of a land, in the order a pair of points between two zones is counted in: the
// later one.
const ZONES: [&str; 3] = ["pad", "around", "front"];

// One zone's ground: the height range and the largest differences, for the graded ground
// (index 0) and the base terrain (index 1).
#[derive(Clone, Copy)]
struct Rough {
    points: usize,
    low: [f64; 2],
    high: [f64; 2],
    // the largest height difference 0.5 m, 1 m and 5 m apart
    over: [[f64; 2]; 3],
    bend: [f64; 2],
}

impl Default for Rough {
    fn default() -> Self {
        Self {
            points: 0,
            low: [f64::MAX; 2],
            high: [f64::MIN; 2],
            over: [[0.0; 2]; 3],
            bend: [0.0; 2],
        }
    }
}

impl Rough {
    fn merge(&mut self, other: &Rough) {
        self.points += other.points;
        for k in 0..2 {
            self.low[k] = self.low[k].min(other.low[k]);
            self.high[k] = self.high[k].max(other.high[k]);
            self.bend[k] = self.bend[k].max(other.bend[k]);
            for o in 0..3 {
                self.over[o][k] = self.over[o][k].max(other.over[o][k]);
            }
        }
    }

    fn json(&self) -> Value {
        if self.points == 0 {
            return Value::Null;
        }
        let mm = |v: f64| (v * 1000.0).round() / 1000.0;
        let of = |k: usize| {
            json!({"low": mm(self.low[k]), "high": mm(self.high[k]),
                "over_half_m": mm(self.over[0][k]), "over_1m": mm(self.over[1][k]),
                "over_5m": mm(self.over[2][k]), "slope": mm(self.over[0][k] / STEP_M),
                "bend_1m": mm(self.bend[k])})
        };
        json!({"points": self.points, "graded": of(0), "base": of(1)})
    }
}

// The areas of one land, square metres.
#[derive(Clone, Copy, Default)]
struct Areas {
    land: f64,
    building: f64,
    paved: f64,
    // the rest: on the level pad, on graded ground, on natural ground, under a road's top
    rest: [f64; 4],
    // of the rest, the ground level with the pad: joined to the pad, cut off from it
    level: [f64; 2],
}

impl Areas {
    fn add(&mut self, other: &Areas) {
        self.land += other.land;
        self.building += other.building;
        self.paved += other.paved;
        for k in 0..4 {
            self.rest[k] += other.rest[k];
        }
        for k in 0..2 {
            self.level[k] += other.level[k];
        }
    }

    fn json(&self) -> Value {
        let round = |v: f64| (v * 100.0).round() / 100.0;
        let open = self.land - self.building;
        let unpaved: f64 = self.rest.iter().sum();
        let share = |of: f64| {
            if open > 0.0 {
                round(100.0 * of / open)
            } else {
                0.0
            }
        };
        json!({"land_m2": round(self.land), "building_m2": round(self.building),
            "paved_m2": round(self.paved), "unpaved_m2": round(unpaved),
            "unpaved_pad_m2": round(self.rest[0]), "unpaved_graded_m2": round(self.rest[1]),
            "unpaved_natural_m2": round(self.rest[2]), "under_road_m2": round(self.rest[3]),
            "level_joined_m2": round(self.level[0]), "level_apart_m2": round(self.level[1]),
            "paved_share": share(self.paved), "rule_share": share(self.paved + self.level[0])})
    }
}

// The land's street against the pad: the run from the pad's front edge to the land's
// street-most point, and the least and greatest height of the road's top before the land less
// the pad's, on the lines across the pad's extent and across the land's whole width.
#[derive(Clone, Copy)]
struct Street {
    run: f64,
    pad: [f64; 2],
    land: [f64; 2],
}

// How far past the land's street-most point the search for the road's top starts, metres, and
// how many lattice steps back towards the land it takes.
const STREET_AHEAD_M: f64 = 0.75;
const STREET_SEARCH: usize = 24;

impl Street {
    fn json(&self) -> Value {
        let mm = |v: f64| (v * 1000.0).round() / 1000.0;
        let range = |r: [f64; 2]| (r[0] <= r[1]).then(|| json!([mm(r[0]), mm(r[1])]));
        // the greatest fall an eased setback ramp of this run holds within the placement's cap
        let run = self.run.max(0.0);
        let ramp = setback_ramp_cap() * (run - ramp_ease_m(run));
        json!({"run_m": mm(run), "rise_before_pad": range(self.pad),
            "rise_whole_width": range(self.land), "eased_ramp_holds_m": mm(ramp)})
    }
}

// What a site grades: the recipe rectangle's and the pad's areas, the graded ground's reach
// from the pad's outline and the greatest height it takes up, and per side of the pad's box
// (front, back, left, right) the land's greatest distance from the pad's height (below zero:
// no land on that side).
#[derive(Clone, Copy)]
struct Grading {
    lot: f64,
    pad: f64,
    reach: f64,
    fall: f64,
    sides: [f64; 4],
    // the drawn ground just outside the pad's outline: its greatest rise above and fall below
    edge: [f64; 2],
}

const SIDES: [&str; 4] = ["front", "back", "left", "right"];

impl Grading {
    fn json(&self) -> Value {
        let mm = |v: f64| (v * 1000.0).round() / 1000.0;
        let mut sides = serde_json::Map::new();
        for (name, &off) in SIDES.iter().zip(&self.sides) {
            sides.insert(name.to_string(), json!((off >= 0.0).then(|| mm(off))));
        }
        json!({"lot_m2": mm(self.lot), "pad_m2": mm(self.pad), "tie_in_reach_m": mm(self.reach),
            "tie_in_fall_m": mm(self.fall), "off_pad_height_m": sides,
            "edge_rise_m": mm(self.edge[0]), "edge_fall_m": mm(self.edge[1])})
    }
}

// One lattice point of a land: its zone, its graded and base heights, whether paving or the
// building covers it and whether it is unpaved ground level with the pad.
#[derive(Clone, Copy)]
struct Sample {
    zone: usize,
    height: [f64; 2],
    covered: bool,
    level: bool,
}

// The land `outline` of the building at `index`, sampled.
fn sample(core: &SimCore, index: usize, outline: &[P2]) -> (Areas, [Rough; 3], Street, Grading) {
    let building = &core.allocator.buildings[index];
    let site = &core.allocator.building_sites[index];
    let pad = world(&site.footprint_world);
    let surfaces: Vec<Vec<P2>> = site
        .surfaces
        .iter()
        .map(|s| world(&s.vertices_world))
        .collect();
    let mut walls: Vec<Vec<P2>> = Vec::new();
    let lot = site.lot_footprint_world;
    let lot_m = Vector2::new(lot[0].distance_to(lot[3]), lot[0].distance_to(lot[1]));
    core.allocator.any_wall_world(
        &building.asset_id,
        Vector2::new(building.center_x, building.center_y),
        building.facing_dir,
        lot_m,
        |wall| {
            walls.push(wall.to_vec());
            false
        },
    );
    let facing = [
        f64::from(building.facing_dir.x),
        f64::from(building.facing_dir.y),
    ];
    let along = |p: P2| p[0] * facing[0] + p[1] * facing[1];
    let across = |p: P2| p[0] * facing[1] - p[1] * facing[0];
    // the pad's front edge (its reach towards the street) and its extent across
    let pad_front = pad.iter().map(|&p| along(p)).fold(f64::MIN, f64::max);
    let (pad_left, pad_right) = pad.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &p| {
        (lo.min(across(p)), hi.max(across(p)))
    });
    let pad_back = pad.iter().map(|&p| along(p)).fold(f64::MAX, f64::min);
    let street_front = outline.iter().map(|&p| along(p)).fold(f64::MIN, f64::max);
    let pad_height = f64::from(site.support_height_m);
    let mut street = Street {
        run: street_front - pad_front,
        pad: [f64::MAX, f64::MIN],
        land: [f64::MAX, f64::MIN],
    };
    // the road's top before the land on each line across: from `STREET_AHEAD_M` past the land's
    // street-most point back towards the land, the first point a road's top covers
    let (land_left, land_right) = outline.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &p| {
        (lo.min(across(p)), hi.max(across(p)))
    });
    let lines = ((land_right - land_left) / STEP_M).floor().max(0.0) as usize;
    for line in 0..=lines {
        let u = land_left + line as f64 * STEP_M;
        for k in 0..STREET_SEARCH {
            let t = street_front + STREET_AHEAD_M - k as f64 * STEP_M;
            let q = [facing[0] * t + facing[1] * u, facing[1] * t - facing[0] * u];
            if holds(outline, q) {
                break;
            }
            let top = core
                .transit_network
                .roadbed
                .exposed_height_at(q[0] as f32, q[1] as f32);
            if let Some(top) = top {
                let rise = f64::from(top) - pad_height;
                street.land = [street.land[0].min(rise), street.land[1].max(rise)];
                if (pad_left..=pad_right).contains(&u) {
                    street.pad = [street.pad[0].min(rise), street.pad[1].max(rise)];
                }
                break;
            }
        }
    }
    let b = outline
        .iter()
        .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        });
    let (i0, j0) = ((b[0] / STEP_M).ceil() as i64, (b[1] / STEP_M).ceil() as i64);
    let (i1, j1) = (
        (b[2] / STEP_M).floor() as i64,
        (b[3] / STEP_M).floor() as i64,
    );
    let (width, rows) = ((i1 - i0 + 1).max(0) as usize, (j1 - j0 + 1).max(0) as usize);
    let mut grid: Vec<Option<Sample>> = vec![None; width * rows];
    let mut areas = Areas::default();
    let mut rough = [Rough::default(); 3];
    let mut grading = Grading {
        lot: area(&world(&lot)),
        pad: area(&pad),
        reach: 0.0,
        fall: 0.0,
        sides: [-1.0; 4],
        edge: [0.0; 2],
    };
    // the ground just outside the pad's outline, every `STEP_M` along each side
    let centre = pad.iter().fold([0.0, 0.0], |c, p| {
        [
            c[0] + p[0] / pad.len() as f64,
            c[1] + p[1] / pad.len() as f64,
        ]
    });
    for k in 0..pad.len() {
        let (a, b) = (pad[k], pad[(k + 1) % pad.len()]);
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        if length <= 0.0 {
            continue;
        }
        let mut out = [(b[1] - a[1]) / length, -(b[0] - a[0]) / length];
        if out[0] * (a[0] - centre[0]) + out[1] * (a[1] - centre[1]) < 0.0 {
            out = [-out[0], -out[1]];
        }
        let steps = (length / STEP_M).floor() as usize;
        for step in 0..=steps {
            let t = (step as f64 * STEP_M / length).min(1.0);
            let q = [
                a[0] + t * (b[0] - a[0]) + EDGE_OUT_M * out[0],
                a[1] + t * (b[1] - a[1]) + EDGE_OUT_M * out[1],
            ];
            let ground = core.with_graded_surface(|surface, scratch| {
                surface.ground_height_at(q[0], q[1], scratch)
            });
            grading.edge[0] = grading.edge[0].max(ground - pad_height);
            grading.edge[1] = grading.edge[1].max(pad_height - ground);
        }
    }
    for j in 0..rows {
        for i in 0..width {
            let p = [
                (i0 + i as i64) as f64 * STEP_M,
                (j0 + j as i64) as f64 * STEP_M,
            ];
            if !holds(outline, p) {
                continue;
            }
            let (ground, base, mask) = core.with_graded_surface(|surface, scratch| {
                (
                    surface.ground_height_at(p[0], p[1], scratch),
                    surface.base_height_at(p[0], p[1], scratch),
                    surface.mask_at(p[0], p[1], scratch),
                )
            });
            areas.land += POINT_M2;
            let on_pad = holds(&pad, p);
            let off = (ground - pad_height).abs();
            let (mut covered, mut level) = (true, false);
            if walls.iter().any(|wall| holds(wall, p)) {
                areas.building += POINT_M2;
            } else if surfaces.iter().any(|surface| holds(surface, p)) {
                areas.paved += POINT_M2;
            } else {
                let kind = match mask {
                    GroundClass::Road => 3,
                    _ if on_pad => 0,
                    GroundClass::Natural => 2,
                    _ => 1,
                };
                areas.rest[kind] += POINT_M2;
                covered = false;
                level = kind != 3 && off <= LEVEL_M;
                if kind == 1 {
                    grading.reach = grading.reach.max(outline_distance(&pad, p));
                    grading.fall = grading.fall.max(off);
                }
            }
            if !on_pad {
                let (t, u) = (along(p), across(p));
                let beyond = [t > pad_front, t < pad_back, u < pad_left, u > pad_right];
                for (side, _) in beyond.iter().enumerate().filter(|(_, beyond)| **beyond) {
                    grading.sides[side] = grading.sides[side].max(off);
                }
            }
            let zone = if on_pad {
                0
            } else if along(p) > pad_front && (pad_left..=pad_right).contains(&across(p)) {
                2
            } else {
                1
            };
            let height = [ground, base];
            let of = &mut rough[zone];
            of.points += 1;
            for k in 0..2 {
                of.low[k] = of.low[k].min(height[k]);
                of.high[k] = of.high[k].max(height[k]);
            }
            grid[j * width + i] = Some(Sample {
                zone,
                height,
                covered,
                level,
            });
        }
    }
    // the level ground joined to the pad: a flood from the pad's points through paving,
    // building and level ground, by the four neighbours
    let mut joined = vec![false; grid.len()];
    let mut open: Vec<usize> = (0..grid.len())
        .filter(|&k| grid[k].is_some_and(|s| s.zone == 0))
        .collect();
    for &k in &open {
        joined[k] = true;
    }
    while let Some(k) = open.pop() {
        let (i, j) = (k % width, k / width);
        let near = [
            (i > 0).then(|| k - 1),
            (i + 1 < width).then(|| k + 1),
            (j > 0).then(|| k - width),
            (j + 1 < rows).then(|| k + width),
        ];
        for n in near.into_iter().flatten() {
            if !joined[n] && grid[n].is_some_and(|s| s.covered || s.level) {
                joined[n] = true;
                open.push(n);
            }
        }
    }
    for (k, sample) in grid.iter().enumerate() {
        if sample.is_some_and(|s| s.level) {
            areas.level[usize::from(!joined[k])] += POINT_M2;
        }
    }
    // the differences along the world's two axes, each pair in the later zone of its two points
    let at = |i: i64, j: i64| -> Option<Sample> {
        ((0..width as i64).contains(&i) && (0..rows as i64).contains(&j))
            .then(|| grid[j as usize * width + i as usize])
            .flatten()
    };
    for j in 0..rows as i64 {
        for i in 0..width as i64 {
            let Some(here) = at(i, j) else { continue };
            for (di, dj) in [(1, 0), (0, 1)] {
                for (o, steps) in [1i64, 2, 10].into_iter().enumerate() {
                    let Some(there) = at(i + di * steps, j + dj * steps) else {
                        continue;
                    };
                    let of = &mut rough[here.zone.max(there.zone)];
                    for k in 0..2 {
                        let d = (there.height[k] - here.height[k]).abs();
                        of.over[o][k] = of.over[o][k].max(d);
                    }
                }
                let (Some(before), Some(after)) =
                    (at(i - di * 2, j - dj * 2), at(i + di * 2, j + dj * 2))
                else {
                    continue;
                };
                let of = &mut rough[here.zone.max(before.zone).max(after.zone)];
                for k in 0..2 {
                    let off = (here.height[k] - 0.5 * (before.height[k] + after.height[k])).abs();
                    of.bend[k] = of.bend[k].max(off);
                }
            }
        }
    }
    (areas, rough, street, grading)
}

// The other buildings' pads within `NEIGHBOUR_M` of the pad of the building at `index`: the
// gap between the outlines (disjoint convex outlines are nearest at a vertex of one), the
// other pad's height less this one's, and the step the gap's bank leaves.
fn neighbours(core: &SimCore, pads: &[Vec<P2>], index: usize) -> Value {
    let mm = |v: f64| (v * 1000.0).round() / 1000.0;
    let (own, height) = (
        &pads[index],
        core.allocator.buildings[index].support_height_m,
    );
    let mut near = Vec::new();
    for (other, pad) in pads.iter().enumerate() {
        if other == index || pad.is_empty() || own.is_empty() {
            continue;
        }
        let gap = (own.iter().map(|&p| outline_distance(pad, p)))
            .chain(pad.iter().map(|&p| outline_distance(own, p)))
            .fold(f64::MAX, f64::min);
        if gap > NEIGHBOUR_M {
            continue;
        }
        let rise = f64::from(core.allocator.buildings[other].support_height_m - height);
        let wall = (rise.abs() - TIE_IN_SLOPE * gap).max(0.0);
        near.push(
            json!({"building": other, "gap_m": mm(gap), "rise_m": mm(rise),
            "wall_m": mm(wall)}),
        );
    }
    Value::Array(near)
}

/// The rows and the summary (module documentation): a row per building on a generated plot's
/// built parcel, the summary per class the areas summed and each zone's ground at its worst.
pub(super) fn paving(core: &mut SimCore) -> (Vec<Value>, Value) {
    core.adopt_book_and_seal_take();
    let mut rows = Vec::new();
    let mut yards = Vec::new();
    let mut sums: BTreeMap<&'static str, (usize, Areas, [Rough; 3])> = BTreeMap::new();
    let pads: Vec<Vec<P2>> = (core.allocator.building_sites.iter())
        .map(|site| world(&site.footprint_world))
        .collect();
    for (index, building) in core.allocator.buildings.iter().enumerate() {
        let LandKind::Built(id) = building.parcel_id.kind() else {
            continue;
        };
        let Some(record) = core.parcels.built().get(id) else {
            continue;
        };
        let class = match Recipe::of_land_use(record.land_use) {
            Some(Recipe::House) => "house",
            Some(Recipe::Row) => "row_house",
            Some(Recipe::Shop) => "shop",
            Some(Recipe::Industry) => "factory",
            None => continue,
        };
        if index >= core.allocator.building_sites.len() {
            continue;
        }
        let outline: Vec<P2> = (record.polygon.iter())
            .map(|p| [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0])
            .collect();
        let (areas, rough, street, grading) = sample(core, index, &outline);
        let mut row = json!({"building": index, "built": id, "asset": building.asset_id,
            "level": building.level, "land_use": land_use_name(record.land_use),
            "class": class, "pad_m": building.support_height_m});
        row["areas"] = areas.json();
        row["street"] = street.json();
        row["grading"] = grading.json();
        row["neighbours"] = neighbours(core, &pads, index);
        for (zone, of) in ZONES.iter().zip(&rough) {
            row[*zone] = of.json();
        }
        let sum = sums.entry(class).or_default();
        sum.0 += 1;
        sum.1.add(&areas);
        for (all, of) in sum.2.iter_mut().zip(&rough) {
            all.merge(of);
        }
        if let Some(inputs) = core.allocator.yard_inputs(index) {
            let [smooth, level] = [YardTest::Smooth, YardTest::Level].map(|test| {
                core.with_graded_surface(|surface, _| {
                    resolve_yard(surface, &inputs, test, &mut YardScratch::default()).0
                })
            });
            row["yard"] = json!({"site": core.allocator.building_sites[index].yard.sides,
                "smooth": smooth, "level": level});
            yards.push((index, class, record.polygon.clone(), [smooth, level]));
        }
        rows.push(row);
    }
    let mut summary = serde_json::Map::new();
    summary.insert("yards".into(), yard_summary(core, &yards));
    for (class, (buildings, areas, rough)) in sums {
        let mut of = json!({"buildings": buildings, "areas": areas.json()});
        for (zone, rough) in ZONES.iter().zip(&rough) {
            of[*zone] = rough.json();
        }
        summary.insert(class.to_string(), of);
    }
    (rows, Value::Object(summary))
}

// One plot with a yard: its building, class, land and its sides under the smooth and the level
// test.
type YardRow = (usize, &'static str, Vec<[i64; 2]>, [u8; 2]);

// The longest stretch two lands' sides share, millimetres, and its midpoint: collinear sides
// (exact cross products) overlapping along their line. `O(v w)`.
fn shared_line(a: &[[i64; 2]], b: &[[i64; 2]]) -> Option<(f64, [f64; 2])> {
    let mut best: Option<(f64, [f64; 2])> = None;
    let cross = |o: [i64; 2], p: [i64; 2], q: [i64; 2]| {
        i128::from(p[0] - o[0]) * i128::from(q[1] - o[1])
            - i128::from(p[1] - o[1]) * i128::from(q[0] - o[0])
    };
    for i in 0..a.len() {
        let (p, q) = (a[i], a[(i + 1) % a.len()]);
        let d = [(q[0] - p[0]) as f64, (q[1] - p[1]) as f64];
        let length = d[0].hypot(d[1]);
        if length == 0.0 {
            continue;
        }
        for j in 0..b.len() {
            let (r, t) = (b[j], b[(j + 1) % b.len()]);
            // within a millimetre of the line through `p` and `q`
            let off = |x: [i64; 2]| cross(p, q, x).unsigned_abs() as f64 / length;
            if off(r) > 1.0 || off(t) > 1.0 {
                continue;
            }
            let along = |x: [i64; 2]| ((x[0] - p[0]) as f64 * d[0] + (x[1] - p[1]) as f64 * d[1]) / length;
            let (lo, hi) = (along(r).min(along(t)).max(0.0), along(r).max(along(t)).min(length));
            if hi - lo > best.map_or(0.0, |(l, _)| l) {
                let mid = 0.5 * (lo + hi) / length;
                best = Some((hi - lo, [p[0] as f64 + d[0] * mid, p[1] as f64 + d[1] * mid]));
            }
        }
    }
    best
}

// The yards' counts (module documentation).
fn yard_summary(core: &SimCore, yards: &[YardRow]) -> Value {
    const SIDES: u8 = 15;
    let mut by_class: BTreeMap<&str, [[usize; 3]; 2]> = BTreeMap::new();
    for (_, class, _, tests) in yards {
        let counts = by_class.entry(class).or_default();
        for (k, &sides) in tests.iter().enumerate() {
            let at = match sides & SIDES {
                SIDES => 0,
                0 => 2,
                _ => 1,
            };
            counts[k][at] += 1;
        }
    }
    let (mut pairs, mut differ, mut fronts, mut front_differ) = (0, [0; 2], 0, [0; 2]);
    for (x, (ia, _, la, ta)) in yards.iter().enumerate() {
        for (ib, _, lb, tb) in &yards[x + 1..] {
            let Some((length, mid)) = shared_line(la, lb) else {
                continue;
            };
            if length < 1_000.0 {
                continue;
            }
            pairs += 1;
            let point = Vector2::new((mid[0] / 1000.0) as f32, (mid[1] / 1000.0) as f32);
            let (Some(a), Some(b)) = (core.allocator.yard_inputs(*ia), core.allocator.yard_inputs(*ib))
            else {
                continue;
            };
            let paved_at = |inputs: &YardInputs, sides: u8| sides & 16 != 0 || sides & side_facing(inputs, point) != 0;
            let same_street = (core.allocator.buildings[*ia].facing_dir)
                .dot(core.allocator.buildings[*ib].facing_dir)
                > 0.99;
            fronts += usize::from(same_street);
            for k in 0..2 {
                differ[k] += usize::from(paved_at(&a, ta[k]) != paved_at(&b, tb[k]));
                let front = |sides: u8| sides & 1 != 0;
                front_differ[k] += usize::from(same_street && front(ta[k]) != front(tb[k]));
            }
        }
    }
    let classes: serde_json::Map<String, Value> = (by_class.into_iter())
        .map(|(class, [smooth, level])| {
            let of = |c: [usize; 3]| json!({"all_four": c[0], "some": c[1], "none": c[2]});
            (class.to_string(), json!({"smooth": of(smooth), "level": of(level)}))
        })
        .collect();
    json!({"classes": classes, "pairs": pairs, "pairs_differ": {"smooth": differ[0], "level": differ[1]},
        "street_pairs": fronts, "street_front_differ": {"smooth": front_differ[0], "level": front_differ[1]}})
}

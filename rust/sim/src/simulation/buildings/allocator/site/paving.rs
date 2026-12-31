// SPDX-License-Identifier: GPL-3.0-or-later

//! A shop's or factory's yard (`docs/parcels.md` 21.36, round YD2): its generated plot paves its
//! recipe's surfaces as before, its pad whole, and the land beyond each side of the pad's box
//! whose ground is smooth enough to pave; on ground smooth over the whole land, the land whole.
//! The paving lies on the ground as it is drawn (a site surface is a class on the terrain's own
//! triangles): nothing is graded for it.
//!
//! **Smooth enough** (the user, 2026-12-12: "demaning exactly flat could mean that yard is quite
//! irregular"): over the side's readings, the visible surface at the drawn ground's lattice
//! points (`GL0`, 0.5 m), no slope steeper than [`SLOPE_PERMILLE`] between two neighbouring
//! points along the world's two axes and no bend over [`BEND_MM`] (a point off the straight line
//! between its neighbours 1 m either side along an axis). Both numbers are what the pad and the
//! drives' ramps already hold (21.36, "the bar for paving"): the setback ramp's cap of 12 % and
//! the eased ramp's bend at that cap over its shortest run, 4.6 cm, taken to 5 cm. The pad's own
//! points are readings at its height, so the paving's junction with the pad holds the same bar:
//! the first point off the pad stands at most `SLOPE_PERMILLE x 0.5 m` = 60 mm from the pad's
//! height, and no more than the bend allows beside the pad's level run.
//!
//! **The readings of a test.** Every lattice point within one lattice diagonal (0.71 m, `d^2 <=
//! 0.5 m^2`, exact in integer millimetres) of the land and of the part of the plane the test
//! covers: the whole plane (the whole land), beyond the front or back line of the pad's box, or
//! beyond a side line between the front and back lines. A point the pad's footprint holds reads
//! the pad's height (`T11`), one a road covers the road's top, any other the drawn ground.
//!
//! **The pieces** are exact integer cuts of the book's polygon (world millimetres) by the box's
//! lines: the front and back pieces the land's whole width, each side line's piece between the
//! front and back lines, so no two overlap and a corner square is the front's or the back's.
//!
//! **The pavable land** (rounds YD3 and P76) is the land less the strip along each line with an
//! inset. The half-plane cut by an edge's moved line takes the land beyond that line: where the
//! land beyond the edge's own line is no deeper than the strip (a convex land, a seam's step, a
//! jog of millimetres) that is the strip, and such an edge cuts. Where it is deeper (a leg behind
//! a reflex street corner) the half-plane would take the leg, so the strip along the edge itself
//! is taken out by the parcels' overlay, and the land keeps both legs.
//!
//! Cost: `O(A / 0.25)` lattice points for the land's bounding box `A`, each tested against the
//! land's `v` sides (`O(v)`), the ones of a live test read once through
//! [`GradedSurface::ground_at_lattice`] in 8 m blocks; a resolve stops at the first block row
//! after every test has failed. The cuts are `O(v)`, the pavable land `O(h v)` for `h` inset
//! edges. Nothing per tick or frame.

use super::model::{BuildingSiteSurfaceClient, SiteYard};
use super::query::site_footprint_contains;
use crate::assets::SiteSurfaceMaterial;
use crate::simulation::buildings::allocator::{BuildingAllocator, LandKind};
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::parcels::blocks::overlay::difference_of;
use crate::simulation::parcels::plot::Recipe;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::terrain::graded::{
    GradedSurface, LatticeBlock, QueryScratch, TerrainQueryIndex,
};
use godot::prelude::Vector2;
use rayon::prelude::*;

/// The paved side beyond the pad's box front line (towards the street).
pub const FRONT: u8 = 1;
/// The paved side beyond the box's back line.
pub(crate) const BACK: u8 = 2;
/// The paved side beyond the box's side line on the facing's left (`(-f.z, f.x)` negative).
pub(crate) const SIDE_A: u8 = 4;
/// The paved side beyond the box's other side line.
pub(crate) const SIDE_B: u8 = 8;
/// The whole land paved, in place of the pad and the pieces.
pub const WHOLE: u8 = 16;
const EVERY: u8 = FRONT | BACK | SIDE_A | SIDE_B | WHOLE;

/// The steepest slope a paved side may hold between two lattice points 0.5 m apart along an
/// axis, per mille: the setback ramp's cap (`SETBACK_RAMP_CAP`, 12 %), the steepest paving
/// placement lays.
pub(crate) const SLOPE_PERMILLE: i64 = 120;
/// The largest bend a paved side may hold, millimetres: how far a lattice point may stand off
/// the straight line between its neighbours 1 m either side along an axis. An eased setback
/// ramp at the 12 % cap bends 46 mm over its shortest run (3.75 m), by its profile; 50 mm.
pub(crate) const BEND_MM: i64 = 50;
/// How far from the pad's height every reading of a level side may lie in the comparison test
/// of round YD2 ([`YardTest::Level`]), millimetres; not the game's rule.
pub(crate) const LEVEL_MM: i64 = 25;

// The lattice spacing, millimetres, and the readings' reach: one lattice diagonal, squared.
const GL0_MM: i64 = 500;
const REACH2_MM2: i128 = 500_000;
// The reach rounded up to whole millimetres, for the bounding box.
const REACH_MM: i64 = 708;
// The largest height difference of two neighbouring lattice points the slope allows, metres.
const STEP_M: f64 = (SLOPE_PERMILLE * GL0_MM) as f64 / 1_000_000.0;
const BEND_M: f64 = BEND_MM as f64 / 1000.0;
const LEVEL_M: f64 = LEVEL_MM as f64 / 1000.0;
// The reach in metres, for the box tests in the frame.
const REACH_M: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// How far from a land's outline a reading of its yard may lie, metres, with slack: a change
/// whose reach stays this far from a land cannot move its yard.
pub const YARD_READING_REACH_M: f64 = 0.71;

/// Which test a side passes: the game's rule, or round YD2's comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YardTest {
    /// The rule: the slope and bend bars ([`SLOPE_PERMILLE`], [`BEND_MM`]).
    Smooth,
    /// Every reading within [`LEVEL_MM`] of the pad's height: the first design of 21.36,
    /// measured beside the rule by `metrum-game query SAVE paving`.
    Level,
}

/// What a yard is resolved from: the land (the book's polygon, world millimetres,
/// counter-clockwise), the pad's outline and height, the building's facing, and how far short of
/// each of the land's lines the paving stops (round YD3).
#[derive(Clone, Copy)]
pub struct YardInputs<'a> {
    /// The built parcel's polygon, world millimetres.
    pub land: &'a [[i64; 2]],
    /// Per edge of `land` (edge `i` from vertex `i` to the next), how far short of it the paving
    /// stops, millimetres, by what the border rule stands on it (`SimCore::yard_line_insets`):
    /// 0 for no border or a fence on the line, `STREET_INSET_MM` for the land's own fence's
    /// street row, [`GROUND_STRIP_MM`](crate::simulation::parcels::plot::GROUND_STRIP_MM) for a hedge; empty for none. Only the pieces read it
    /// ([`yard_surfaces`]), never the test.
    pub(crate) insets: &'a [i64],
    /// The pad's outline, world metres.
    pub(crate) footprint: &'a [Vector2],
    /// The pad's height, metres.
    pub(crate) support_height_m: f32,
    /// Unit direction towards the street.
    pub facing: Vector2,
}

/// Reused buffers of a yard resolve.
#[derive(Default)]
pub struct YardScratch {
    query: QueryScratch,
    block: Option<Box<LatticeBlock>>,
    masks: Vec<u8>,
    heights: Vec<f64>,
}

#[cfg(any(test, feature = "test-support"))]
impl YardScratch {
    /// How many tiles' moved pad points the resolves found themselves
    /// ([`QueryScratch::pad_wall_finds`]).
    pub fn pad_wall_finds(&self) -> u32 {
        self.query.pad_wall_finds()
    }
}

// The pad's box in the building's frame: `f` the facing, `a = (-f.z, f.x)` across, and the
// pad's extent along each, `[least, greatest]`.
#[derive(Clone, Copy)]
struct PadBox {
    f: [f64; 2],
    a: [f64; 2],
    t: [f64; 2],
    u: [f64; 2],
}

impl PadBox {
    fn of(inputs: &YardInputs) -> Option<Self> {
        let facing = [f64::from(inputs.facing.x), f64::from(inputs.facing.y)];
        let length = facing[0].hypot(facing[1]);
        if length <= 1.0e-9 || inputs.footprint.len() < 3 || inputs.land.len() < 3 {
            return None;
        }
        let f = [facing[0] / length, facing[1] / length];
        let a = [-f[1], f[0]];
        let (mut t, mut u) = ([f64::INFINITY, f64::NEG_INFINITY], [f64::INFINITY, f64::NEG_INFINITY]);
        for p in inputs.footprint {
            let p = [f64::from(p.x), f64::from(p.y)];
            let (pt, pu) = (dot(p, f), dot(p, a));
            t = [t[0].min(pt), t[1].max(pt)];
            u = [u[0].min(pu), u[1].max(pu)];
        }
        Some(Self { f, a, t, u })
    }

    // The tests a point (world metres) belongs to besides the whole land's.
    fn sides_of(&self, p: [f64; 2]) -> u8 {
        let (t, u) = (dot(p, self.f), dot(p, self.a));
        let band = t >= self.t[0] - REACH_M && t <= self.t[1] + REACH_M;
        let mut sides = 0;
        if t >= self.t[1] - REACH_M {
            sides |= FRONT;
        }
        if t <= self.t[0] + REACH_M {
            sides |= BACK;
        }
        if band && u <= self.u[0] + REACH_M {
            sides |= SIDE_A;
        }
        if band && u >= self.u[1] - REACH_M {
            sides |= SIDE_B;
        }
        sides
    }

    // The integer line of one side, beyond it positive: the box's line with outward normal
    // `n` at `level` along it, as a point and a direction in millimetres
    // ([`side_of_line`]).
    fn line(n: [f64; 2], level: f64) -> Line {
        let q = [round_mm(n[0] * level), round_mm(n[1] * level)];
        let d = [(n[1] * 1.0e6).round() as i64, (-n[0] * 1.0e6).round() as i64];
        Line { q, d }
    }

    fn front(&self) -> Line {
        Self::line(self.f, self.t[1])
    }

    fn back(&self) -> Line {
        Self::line([-self.f[0], -self.f[1]], -self.t[0])
    }

    fn side_a(&self) -> Line {
        Self::line([-self.a[0], -self.a[1]], -self.u[0])
    }

    fn side_b(&self) -> Line {
        Self::line(self.a, self.u[1])
    }
}

fn dot(p: [f64; 2], q: [f64; 2]) -> f64 {
    p[0] * q[0] + p[1] * q[1]
}

fn round_mm(metres: f64) -> i64 {
    (metres * 1000.0).round() as i64
}

/// A line in world millimetres: a point on it and its direction; the side beyond it is where
/// `d x (p - q) >= 0`.
#[derive(Clone, Copy)]
pub struct Line {
    q: [i64; 2],
    d: [i64; 2],
}

impl Line {
    fn reversed(self) -> Self {
        Self {
            q: self.q,
            d: [-self.d[0], -self.d[1]],
        }
    }
}

// The signed side of `p` against `line`, exact.
fn side_of_line(line: Line, p: [i64; 2]) -> i128 {
    let (dx, dy) = (i128::from(line.d[0]), i128::from(line.d[1]));
    dx * i128::from(p[1] - line.q[1]) - dy * i128::from(p[0] - line.q[0])
}

// `n / d` rounded to the nearest integer, halves away from zero; `d != 0`.
fn round_div(n: i128, d: i128) -> i64 {
    let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
    let q = if n >= 0 { (2 * n + d) / (2 * d) } else { -((-2 * n + d) / (2 * d)) };
    q as i64
}

// `polygon` cut to the closed side beyond `line` (Sutherland-Hodgman with exact side tests, each
// crossing rounded to the millimetre), into `out`: `false` when the outline crosses the line more
// than twice (a land not convex there), which lays no piece. `O(v)`.
fn cut(polygon: &[[i64; 2]], line: Line, out: &mut Vec<[i64; 2]>) -> bool {
    out.clear();
    let n = polygon.len();
    let mut crossings = 0;
    for k in 0..n {
        let (a, b) = (polygon[k], polygon[(k + 1) % n]);
        let (sa, sb) = (side_of_line(line, a), side_of_line(line, b));
        if sa >= 0 {
            out.push(a);
        }
        if (sa >= 0) != (sb >= 0) {
            crossings += 1;
            let den = sa - sb;
            let at = |k: usize| a[k] + round_div(i128::from(b[k] - a[k]) * sa, den);
            out.push([at(0), at(1)]);
        }
    }
    out.dedup();
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    crossings <= 2
}

// Twice the signed area of `polygon`, square millimetres.
fn twice_area(polygon: &[[i64; 2]]) -> i128 {
    let n = polygon.len();
    (0..n)
        .map(|k| {
            let (a, b) = (polygon[k], polygon[(k + 1) % n]);
            i128::from(a[0]) * i128::from(b[1]) - i128::from(b[0]) * i128::from(a[1])
        })
        .sum()
}

// Whether the lattice point `p` (millimetres) lies within the reach of the closed polygon
// `land`: inside it (even-odd, its outline included) or within one lattice diagonal of a side.
// Exact. `O(v)`.
fn near_land(land: &[[i64; 2]], p: [i64; 2]) -> bool {
    let n = land.len();
    let mut inside = false;
    for k in 0..n {
        let (a, b) = (land[k], land[(k + 1) % n]);
        let (ab, ap) = (
            [i128::from(b[0] - a[0]), i128::from(b[1] - a[1])],
            [i128::from(p[0] - a[0]), i128::from(p[1] - a[1])],
        );
        let length2 = ab[0] * ab[0] + ab[1] * ab[1];
        let along = ab[0] * ap[0] + ab[1] * ap[1];
        let near = if along <= 0 {
            ap[0] * ap[0] + ap[1] * ap[1] <= REACH2_MM2
        } else if along >= length2 {
            let bp = [ap[0] - ab[0], ap[1] - ab[1]];
            bp[0] * bp[0] + bp[1] * bp[1] <= REACH2_MM2
        } else {
            let cross = ab[0] * ap[1] - ab[1] * ap[0];
            cross * cross <= REACH2_MM2 * length2
        };
        if near {
            return true;
        }
        if (a[1] > p[1]) != (b[1] > p[1]) {
            // The crossing's x against p's, exact: `a.x + (p.y - a.y) ab.x / ab.y > p.x`.
            let lhs = ap[1] * ab[0];
            let rhs = ap[0] * ab[1];
            if (ab[1] > 0 && lhs > rhs) || (ab[1] < 0 && lhs < rhs) {
                inside = !inside;
            }
        }
    }
    inside
}

/// The sides of the yard `inputs` whose readings pass `test` ([`FRONT`] and the rest; with
/// [`WHOLE`] every bit when the whole land's readings do), read on `surface`, the number
/// of lattice points read off the pad, and how many of those were read without the query index
/// ([`YardCounts::unindexed`]). 0 for a site without a box (no facing, pad or land).
/// The module's cost; the tiles' moved pad points the scratch has to find itself are found once
/// a tile for the resolve, not once a block ([`QueryScratch::hold_pad_walls`], `PARCEL-52`).
pub fn resolve_yard(
    surface: &GradedSurface<'_>,
    inputs: &YardInputs,
    test: YardTest,
    scratch: &mut YardScratch,
) -> (u8, usize, usize) {
    let Some(pad) = PadBox::of(inputs) else {
        return (0, 0, 0);
    };
    let support = f64::from(inputs.support_height_m);
    let (min, max) = inputs.land.iter().fold(
        ([i64::MAX; 2], [i64::MIN; 2]),
        |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]),
    );
    let first = [0, 1].map(|k| (min[k] - REACH_MM).div_euclid(GL0_MM) + 1);
    let last = [0, 1].map(|k| (max[k] + REACH_MM).div_euclid(GL0_MM));
    let (width, rows) = ((last[0] - first[0] + 1) as usize, (last[1] - first[1] + 1) as usize);
    let YardScratch {
        query,
        block,
        masks,
        heights,
    } = scratch;
    let block = block.get_or_insert_with(Default::default);
    block.forget();
    // The surface is held for the whole resolve: nothing its blocks read changes between them.
    query.hold_pad_walls();
    #[cfg(debug_assertions)]
    query.hold_reference([first[0], first[1], last[0], last[1]].map(|k| (k * GL0_MM) as f64 / 1000.0));
    masks.clear();
    masks.resize(width * rows, 0);
    heights.clear();
    heights.resize(width * rows, f64::NAN);
    for j in 0..rows {
        for i in 0..width {
            let p = [(first[0] + i as i64) * GL0_MM, (first[1] + j as i64) * GL0_MM];
            if near_land(inputs.land, p) {
                let m = [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0];
                masks[j * width + i] = WHOLE | pad.sides_of(m);
            }
        }
    }
    let mut alive = EVERY;
    let (mut read, mut unindexed) = (0, 0);
    // Block rows of the lattice, each read block by block, then tested against the rows
    // before it: a slope reads a point's row and the one before, a bend two rows either side.
    let mut row = first[1];
    while row <= last[1] && alive != 0 {
        let end = (LatticeBlock::origin_of([0, row])[1] + 16).min(last[1] + 1);
        let mut column = first[0];
        while column <= last[0] {
            let stop = (LatticeBlock::origin_of([column, 0])[0] + 16).min(last[0] + 1);
            for jj in row..end {
                for ii in column..stop {
                    let k = (jj - first[1]) as usize * width + (ii - first[0]) as usize;
                    if masks[k] & alive == 0 {
                        continue;
                    }
                    let (x, z) = ((ii * GL0_MM) as f64 / 1000.0, (jj * GL0_MM) as f64 / 1000.0);
                    let point = Vector2::new(x as f32, z as f32);
                    heights[k] = if site_footprint_contains(inputs.footprint, point) {
                        support
                    } else {
                        read += 1;
                        match surface.roadbed.exposed_height_at(point.x, point.y) {
                            Some(top) => f64::from(top),
                            None => {
                                let ground = surface.ground_at_lattice([ii, jj], block, query);
                                unindexed += usize::from(!block.indexed());
                                ground
                            }
                        }
                    };
                }
            }
            column = stop;
        }
        for jj in row..end {
            let j = (jj - first[1]) as usize;
            alive &= test_row(masks, heights, width, j, test, support, alive);
        }
        row = end;
    }
    #[cfg(debug_assertions)]
    query.end_reference();
    let sides = if alive & WHOLE != 0 { EVERY } else { alive };
    (sides, read, unindexed)
}

// The tests of `alive` still passing after row `j`'s readings: for the level test each reading
// against the pad's height; for the smooth test each slope with the point before it along the
// row and the row before, each bend centred two points back along the row and two rows back.
// A pair or triple counts for the tests every point of it belongs to.
fn test_row(
    masks: &[u8],
    heights: &[f64],
    width: usize,
    j: usize,
    test: YardTest,
    support: f64,
    mut alive: u8,
) -> u8 {
    let at = |i: usize, j: usize| (masks[j * width + i], heights[j * width + i]);
    for i in 0..width {
        let (m, h) = at(i, j);
        if m & alive == 0 {
            continue;
        }
        match test {
            YardTest::Level => {
                if (h - support).abs() > LEVEL_M {
                    alive &= !m;
                }
            }
            YardTest::Smooth => {
                let mut fail = |others: &[(u8, f64)], bad: bool| {
                    let common = others.iter().fold(m & alive, |c, &(o, _)| c & o);
                    if common != 0 && bad {
                        alive &= !common;
                    }
                };
                if i >= 1 {
                    let before = at(i - 1, j);
                    fail(&[before], before.0 & m != 0 && (h - before.1).abs() > STEP_M);
                }
                if j >= 1 {
                    let below = at(i, j - 1);
                    fail(&[below], below.0 & m != 0 && (h - below.1).abs() > STEP_M);
                }
                if i >= 4 {
                    let (c, a) = (at(i - 2, j), at(i - 4, j));
                    let bend = (c.1 - 0.5 * (a.1 + h)).abs();
                    fail(&[c, a], c.0 & a.0 & m != 0 && bend > BEND_M);
                }
                if j >= 4 {
                    let (c, a) = (at(i, j - 2), at(i, j - 4));
                    let bend = (c.1 - 0.5 * (a.1 + h)).abs();
                    fail(&[c, a], c.0 & a.0 & m != 0 && bend > BEND_M);
                }
            }
        }
    }
    alive
}

/// The piece of a yard `inputs` that holds the world point `point` (metres): [`FRONT`] beyond the
/// pad box's front line, [`BACK`] beyond its back line, [`SIDE_A`] or [`SIDE_B`] beyond a side
/// line between them, 0 inside the box or without one (the paving query's neighbour count).
pub fn side_facing(inputs: &YardInputs, point: Vector2) -> u8 {
    let Some(pad) = PadBox::of(inputs) else {
        return 0;
    };
    let p = [f64::from(point.x), f64::from(point.y)];
    let (t, u) = (dot(p, pad.f), dot(p, pad.a));
    if t >= pad.t[1] {
        FRONT
    } else if t <= pad.t[0] {
        BACK
    } else if u <= pad.u[0] {
        SIDE_A
    } else if u >= pad.u[1] {
        SIDE_B
    } else {
        0
    }
}

// The land a yard may pave (round YD3): the land less the strip inside each line its inset
// names ([`YardInputs::insets`]: the hedge's `GROUND_STRIP_MM`, a fenced street row's 750 mm),
// into `out`. A line with no border, or a fence on it, is not moved: the paving reaches it.
//
// Two cases (round P76): the half-plane cut by an edge's moved line takes the land beyond it. Where
// the land beyond the edge's own line is no deeper than the inset (a convex land, a seam's step, a
// jog of millimetres) that is the strip the standing rule draws: the edge cuts the land by its
// line moved in (its inner side kept), as round YD3 did, and with no other edge this is round
// YD3's function statement for statement. Where it is deeper ([`strip_edge`]: the fronts and the
// rounding of a land wrapping a reflex street corner, a hedged line ending at a neighbour's
// corner) the half-plane would take a leg whole; the strip along the edge itself is taken out
// instead ([`strips_off`]), first, and the other edges' cuts follow. `false` when the strips leave
// other than one shape, a cut crosses the outline more than twice or nothing is left: the pad's
// outline alone. `O(h v)` for the `h` lines moved, and the overlay's `O((n + k) log n)` once for
// a land with a strip edge.
fn pavable(inputs: &YardInputs, out: &mut Vec<[i64; 2]>, spare: &mut Vec<[i64; 2]>) -> bool {
    let land = inputs.land;
    out.clear();
    out.extend_from_slice(land);
    let n = land.len();
    let moved = || inputs.insets.iter().enumerate().take(n).filter(|&(_, &d)| d > 0);
    if moved().any(|(i, &inset)| strip_edge(land, i, inset)) && !strips_off(inputs, out) {
        return false;
    }
    for (i, &inset) in moved().filter(|&(i, &inset)| !strip_edge(land, i, inset)) {
        let (a, b) = (land[i], land[(i + 1) % n]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let length = (d[0] as f64).hypot(d[1] as f64);
        if length <= 0.0 {
            continue;
        }
        let q = moved_in(a, d, inset);
        if !cut(out, Line { q, d }, spare) {
            return false;
        }
        std::mem::swap(out, spare);
    }
    out.len() >= 3 && twice_area(out) > 0
}

// `a` moved in by `inset` along the left normal of the edge direction `d` (the land's inside,
// counter-clockwise), each coordinate rounded to the millimetre; `d` not zero.
fn moved_in(a: [i64; 2], d: [i64; 2], inset: i64) -> [i64; 2] {
    let strip = inset as f64 / (d[0] as f64).hypot(d[1] as f64);
    [a[0] + (-(d[1] as f64) * strip).round() as i64, a[1] + (d[0] as f64 * strip).round() as i64]
}

// Whether edge `i` with `inset` is a strip edge (round P76): some vertex of `land` lies on the
// outer side of the edge's line farther from it than the inset. Exact. `O(v)`.
fn strip_edge(land: &[[i64; 2]], i: usize, inset: i64) -> bool {
    let (a, b) = (land[i], land[(i + 1) % land.len()]);
    let line = Line {
        q: a,
        d: [b[0] - a[0], b[1] - a[1]],
    };
    // `side` is the distance times the edge's length
    let reach = i128::from(inset).pow(2) * (i128::from(line.d[0]).pow(2) + i128::from(line.d[1]).pow(2));
    land.iter().any(|&p| {
        let side = side_of_line(line, p);
        side < 0 && side * side > reach
    })
}

// The land in `out` less the strip along each strip edge, by the parcels' overlay (non-zero
// winding, so the pieces are a union): per strip edge `a -> b` with inset `d`, the quad `d` to each
// side of the segment (the outer half lies off the land or within the inset of the line), run `d`
// beyond an end (squared) unless the neighbour there is a strip edge of an inset as large or
// larger; at a reflex joint of two strip edges of one inset, the kite `V, V + d n_i, M, V + d n_j`
// (`M` where the two moved lines meet) fills the wedge. So a strip is squared where it ends and
// joined by the mitre inside a run of equal strips. Corners rounded to the millimetre, each piece
// counter-clockwise. `false` unless one shape with no hole is left. `O((n + k) log n)` for the
// overlay's `n` edges and `k` crossings; a publication or a load only.
fn strips_off(inputs: &YardInputs, out: &mut Vec<[i64; 2]>) -> bool {
    let land = inputs.land;
    let n = land.len();
    let inset = |i: usize| {
        let i = i % n;
        let d = inputs.insets.get(i).copied().unwrap_or(0);
        if d > 0 && strip_edge(land, i, d) { d } else { 0 }
    };
    let insets: Vec<i64> = (0..n).map(inset).collect();
    // the unit direction and the inner unit normal of edge `i`
    let frame = |i: usize| {
        let (a, b) = (land[i % n], land[(i + 1) % n]);
        let d = [(b[0] - a[0]) as f64, (b[1] - a[1]) as f64];
        let length = d[0].hypot(d[1]);
        let u = [d[0] / length, d[1] / length];
        (u, [-u[1], u[0]])
    };
    let at = |p: [i64; 2], k: [f64; 2]| [p[0] + k[0].round() as i64, p[1] + k[1].round() as i64];
    let mut pieces: Vec<Vec<[i64; 2]>> = Vec::new();
    for i in (0..n).filter(|&i| insets[i] > 0 && land[i] != land[(i + 1) % n]) {
        let (d, (u, v)) = (insets[i] as f64, frame(i));
        let (a, b) = (land[i], land[(i + 1) % n]);
        let before = if insets[(i + n - 1) % n] >= insets[i] { 0.0 } else { d };
        let after = if insets[(i + 1) % n] >= insets[i] { 0.0 } else { d };
        let (s, e) = ([-u[0] * before, -u[1] * before], [u[0] * after, u[1] * after]);
        pieces.push(vec![
            at(a, [s[0] - v[0] * d, s[1] - v[1] * d]),
            at(b, [e[0] - v[0] * d, e[1] - v[1] * d]),
            at(b, [e[0] + v[0] * d, e[1] + v[1] * d]),
            at(a, [s[0] + v[0] * d, s[1] + v[1] * d]),
        ]);
        // the wedge at a reflex joint with the previous edge's strip of the same inset
        let j = (i + n - 1) % n;
        let (p, w) = (land[j], land[i]);
        let turn = i128::from(w[0] - p[0]) * i128::from(b[1] - w[1]) - i128::from(w[1] - p[1]) * i128::from(b[0] - w[0]);
        if insets[j] == insets[i] && turn < 0 {
            let (_, vj) = frame(j);
            // the point at `d` from both lines: `V + d (n_j + n_i) / (1 + n_j . n_i)`
            let k = d / (1.0 + vj[0] * v[0] + vj[1] * v[1]);
            pieces.push(vec![
                w,
                at(w, [vj[0] * d, vj[1] * d]),
                at(w, [(vj[0] + v[0]) * k, (vj[1] + v[1]) * k]),
                at(w, [v[0] * d, v[1] * d]),
            ]);
        }
    }
    pieces.retain_mut(|piece| {
        let area = twice_area(piece);
        if area < 0 {
            piece.reverse();
        }
        area != 0
    });
    let clip: Vec<&[[i64; 2]]> = pieces.iter().map(Vec::as_slice).collect();
    let Some(shapes) = difference_of(land[0], &[land], &clip) else {
        return false;
    };
    let [shape] = shapes.as_slice() else {
        return false;
    };
    if !shape.holes.is_empty() || shape.outer.len() < 3 {
        return false;
    }
    out.clear();
    out.extend_from_slice(&shape.outer);
    true
}

/// The surfaces a yard with the paved `sides` lays after its recipe's, and the sides they pave,
/// on the land it may pave (the land less the strip inside each line [`YardInputs::insets`]
/// names, rounds YD3 and P76): that land's polygon for [`WHOLE`] (the land's own polygon when no line is
/// moved); else the pad's outline, then the front, back and two side pieces
/// present among `sides`, each cut from it (a piece that is empty, or whose cuts cross the
/// outline more than twice, is not laid and its bit is dropped). When the pavable land cannot be
/// made (a cut crossing the outline more than twice, or the strips leaving other than one shape
/// with no hole), the pad's outline alone. Asphalt, as the
/// recipe's paving. `O(v)` per piece and `O(h v)` for the `h` lines moved.
pub(crate) fn yard_surfaces(inputs: &YardInputs, sides: u8) -> (SiteYard, Vec<BuildingSiteSurfaceClient>) {
    let Some(pad) = PadBox::of(inputs) else {
        return (SiteYard::default(), Vec::new());
    };
    let world = |polygon: &[[i64; 2]]| -> Vec<Vector2> {
        (polygon.iter())
            .map(|p| Vector2::new((p[0] as f64 / 1000.0) as f32, (p[1] as f64 / 1000.0) as f32))
            .collect()
    };
    let surface = |vertices_world: Vec<Vector2>| BuildingSiteSurfaceClient {
        material: SiteSurfaceMaterial::Asphalt,
        setback: false,
        name: String::new(),
        vertices_world,
    };
    let (mut land, mut a, mut b) = (Vec::new(), Vec::new(), Vec::new());
    let open = pavable(inputs, &mut land, &mut a);
    if open && sides & WHOLE != 0 {
        let surfaces = vec![surface(world(&land))];
        return (SiteYard { sides: EVERY, surfaces: 1 }, surfaces);
    }
    let mut surfaces = vec![surface(inputs.footprint.to_vec())];
    let mut laid = 0;
    let (front, back) = (pad.front(), pad.back());
    for (bit, line) in [(FRONT, front), (BACK, back), (SIDE_A, pad.side_a()), (SIDE_B, pad.side_b())] {
        if !open || sides & bit == 0 {
            continue;
        }
        let mut whole = cut(&land, line, &mut a);
        if bit & (SIDE_A | SIDE_B) != 0 {
            whole &= cut(&a, front.reversed(), &mut b);
            whole &= cut(&b, back.reversed(), &mut a);
        }
        if whole && a.len() >= 3 && twice_area(&a) > 0 {
            surfaces.push(surface(world(&a)));
            laid |= bit;
        }
    }
    let count = surfaces.len() as u8;
    (SiteYard { sides: laid, surfaces: count }, surfaces)
}

/// What a yard resolve did: the sites resolved, those whose yard changed and the lattice
/// points read off their pads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct YardCounts {
    /// Sites resolved.
    pub(crate) resolved: usize,
    /// Sites whose yard changed and was installed.
    pub changed: usize,
    /// Lattice points read off the pads.
    pub readings: usize,
    /// Those of them read without the query index, by the gather reference's preparation of
    /// each point alone: every one when no index is given, else those of the blocks the index
    /// is not ready for. A load and a publication read none so (`PARCEL-51`).
    pub unindexed: usize,
}

// One site's fresh yard: its index, what it laid, its surfaces and the points read, all and
// without the index.
type FreshYard = (usize, SiteYard, Vec<BuildingSiteSurfaceClient>, [usize; 2]);

impl BuildingAllocator {
    /// What the yard of the site at `idx` is resolved from, when it has one: a building on a
    /// built parcel whose land the allocator holds, standing on a generated plot of the shop or
    /// industry recipe (21.4). `O(log n)`.
    pub fn yard_inputs(&self, idx: usize) -> Option<YardInputs<'_>> {
        let building = self.buildings.get(idx)?;
        let LandKind::Built(id) = building.parcel_id.kind() else {
            return None;
        };
        let land = self.parcel_lands.get(&id)?;
        let site = self.sites().site_of(building)?;
        let recipe = Recipe::serving(site.asset);
        if !site.is_generated() || !matches!(recipe, Some(Recipe::Shop | Recipe::Industry)) {
            return None;
        }
        let client = self.building_sites.get(idx)?;
        Some(YardInputs {
            land,
            insets: &[],
            footprint: &client.footprint_world,
            support_height_m: client.support_height_m,
            facing: building.facing_dir,
        })
    }

    // The fresh yards of the sites at `indices` on `surface`, with the line insets of each
    // site's land at the same place in `insets`, in parallel; a site without a yard lays none.
    // `O(sites x resolve / workers)`.
    fn fresh_yards(
        &self,
        indices: &[usize],
        insets: &[Vec<i64>],
        surface: &GradedSurface<'_>,
    ) -> Vec<FreshYard> {
        crate::thread_pools::install(|| {
            (indices.par_iter().zip(insets))
                .map_init(YardScratch::default, |scratch, (&idx, insets)| {
                    let Some(mut inputs) = self.yard_inputs(idx) else {
                        return (idx, SiteYard::default(), Vec::new(), [0; 2]);
                    };
                    inputs.insets = insets;
                    let (sides, read, unindexed) =
                        resolve_yard(surface, &inputs, YardTest::Smooth, scratch);
                    let (yard, mut surfaces) = yard_surfaces(&inputs, sides);
                    super::gravel::lay_surfaces(&mut surfaces, self.building_sites[idx].on_gravel(), 0);
                    (idx, yard, surfaces, [read, unindexed])
                })
                .collect()
        })
    }

    // Whether the site at `idx` holds `yard` with `surfaces` at the end of its own.
    fn holds_yard(&self, idx: usize, yard: SiteYard, surfaces: &[BuildingSiteSurfaceClient]) -> bool {
        let site = &self.building_sites[idx];
        let kept = site.surfaces.len() - usize::from(site.yard.surfaces);
        site.yard == yard && site.surfaces[kept..] == *surfaces
    }

    /// Resolves the yards of the sites at `indices` (from [`Self::take_pending_yards`] or every
    /// site), with the line insets of each site's land at the same place in `insets`
    /// ([`YardInputs::insets`]), against the ground of `terrain`, `roadbed` and the sites
    /// themselves, through `query_index` when it is current (`None` reads the gather reference,
    /// bitwise the same), and installs each that changed; with `record` each change's old and
    /// new sides go to the graded and legacy terrain outboxes and parking's site journal
    /// ([`Self::record_site_ground_change`]: a class and kerb change, no height). Nothing while
    /// the site clients are being rebuilt. `O(sites x resolve / workers)` plus
    /// `O(changed x (surfaces + cells each meets))`.
    pub fn resolve_site_yards(
        &mut self,
        indices: &[usize],
        insets: &[Vec<i64>],
        terrain: &TerrainSystem,
        roadbed: &RoadbedSystem,
        query_index: Option<&TerrainQueryIndex>,
        record: bool,
    ) -> YardCounts {
        if indices.is_empty() || self.building_sites.len() != self.buildings.len() {
            return YardCounts::default();
        }
        let surface = GradedSurface {
            terrain,
            roadbed,
            sites: &*self,
            query_index,
        };
        let fresh = self.fresh_yards(indices, insets, &surface);
        let mut counts = YardCounts {
            resolved: fresh.len(),
            ..Default::default()
        };
        for (idx, yard, surfaces, [read, unindexed]) in fresh {
            counts.readings += read;
            counts.unindexed += unindexed;
            if self.holds_yard(idx, yard, &surfaces) {
                continue;
            }
            counts.changed += 1;
            let old = record.then(|| self.site_change(idx)).flatten();
            self.set_site_yard(idx, yard, surfaces);
            if record {
                let new = self.site_change(idx);
                self.record_site_ground_change(idx, old);
                self.record_site_ground_change(idx, new);
            }
        }
        crate::debug_log!(
            "buildings",
            "yards_resolved resolved={} changed={} readings={} unindexed={}",
            counts.resolved,
            counts.changed,
            counts.readings,
            counts.unindexed
        );
        counts
    }

    /// The sites whose yards were noted since the last call ([`Self::yard_pending`]; every
    /// site after [`Self::yards_all_pending`]), by index, ascending, once each, and the notes
    /// cleared. None, keeping them noted, while the site clients are being rebuilt.
    /// `O(p log p)` for the `p` notes.
    pub fn take_pending_yards(&mut self) -> Vec<usize> {
        if self.building_sites.len() != self.buildings.len() {
            return Vec::new();
        }
        let mut indices: Vec<usize> = if std::mem::take(&mut self.yards_all_pending) {
            (0..self.building_sites.len()).collect()
        } else {
            (self.yard_pending.iter())
                .filter_map(|&handle| self.building_handles.resolve(handle))
                .filter(|&idx| idx < self.building_sites.len())
                .collect()
        };
        self.yard_pending.clear();
        indices.sort_unstable();
        indices.dedup();
        indices
    }

    /// Notes for the yards beside it the land of the built parcel `id` while the allocator
    /// holds it (round YD3): a land placed, released or changed in level changes the border on
    /// the lines it shares, which a neighbour's yard reads ([`YardInputs::insets`]). Its box,
    /// world metres, waits in [`Self::yard_land_marks`] for the core's mark at the next site
    /// publication. `O(v)`.
    pub(crate) fn note_land_for_yards(&mut self, id: u64) {
        let Some(land) = self.parcel_lands.get(&id) else {
            return;
        };
        let (lo, hi) = land.iter().fold(([i64::MAX; 2], [i64::MIN; 2]), |(lo, hi), p| {
            ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
        });
        let m = |v: i64| v as f64 / 1000.0;
        self.yard_land_marks.push([m(lo[0]), m(lo[1]), m(hi[0]), m(hi[1])]);
    }

    /// Notes for the yard resolve every site whose ramps are pending (its site was recorded or
    /// re-derived), before the ramps' resolve consumes the list. `O(pending)`.
    pub fn note_ramp_pending_yards(&mut self) {
        self.yard_pending.extend_from_slice(&self.ramp_pending);
        self.yards_all_pending |= self.ramps_all_pending;
    }

    /// Whether a yard resolve is owed.
    pub fn yards_pending(&self) -> bool {
        self.yards_all_pending || !self.yard_pending.is_empty() || !self.yard_land_marks.is_empty()
    }

    // Installs `yard` and its `surfaces` on the site at `idx` in place of its previous yard's,
    // keeping the site cells and the radius maximum.
    fn set_site_yard(&mut self, idx: usize, yard: SiteYard, surfaces: Vec<BuildingSiteSurfaceClient>) {
        let previous = super::geometry::site_radius_m(&self.building_sites[idx]);
        self.site_cells.remove(idx, &self.building_sites[idx]);
        let site = &mut self.building_sites[idx];
        let kept = site.surfaces.len() - usize::from(site.yard.surfaces);
        site.surfaces.truncate(kept);
        site.surfaces.extend(surfaces);
        site.yard = yard;
        self.site_cells.insert(idx, &self.building_sites[idx]);
        let radius = super::geometry::site_radius_m(&self.building_sites[idx]);
        self.update_site_radius(Some(previous), Some(radius));
    }

    /// The sites whose yards differ from a fresh resolve, by index, given every site's line
    /// insets in `insets` (by index): empty whenever every edit has been published (round YD2,
    /// the test build's check beside `stale_site_ramps`). Reads the gather reference.
    /// `O(sites x resolve / workers)`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn stale_yards(
        &self,
        insets: &[Vec<i64>],
        terrain: &TerrainSystem,
        roadbed: &RoadbedSystem,
    ) -> Vec<usize> {
        if self.building_sites.len() != self.buildings.len() {
            return Vec::new();
        }
        let indices: Vec<usize> = (0..self.building_sites.len()).collect();
        let surface = GradedSurface {
            terrain,
            roadbed,
            sites: self,
            query_index: None,
        };
        (self.fresh_yards(&indices, insets, &surface).into_iter())
            .filter(|(idx, yard, surfaces, _)| !self.holds_yard(*idx, *yard, surfaces))
            .map(|(idx, ..)| idx)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::parcels::plot::border::STREET_INSET_MM;

    #[test]
    fn the_cut_is_exact_and_keeps_the_far_side() {
        let square = [[0, 0], [10_000, 0], [10_000, 10_000], [0, 10_000]];
        // beyond x = 4 m: the direction (0, -1) makes `d x (p - q)` = `p.x - 4000`
        let line = Line {
            q: [4_000, 0],
            d: [0, -1],
        };
        let mut out = Vec::new();
        assert!(cut(&square, line, &mut out));
        assert_eq!(out, [[4_000, 0], [10_000, 0], [10_000, 10_000], [4_000, 10_000]]);
        assert!(cut(&square, line.reversed(), &mut out));
        assert_eq!(out, [[0, 0], [4_000, 0], [4_000, 10_000], [0, 10_000]]);
        // a notch the line crosses four times
        let notched = [[0, 0], [10_000, 0], [10_000, 10_000], [6_000, 10_000], [6_000, 2_000], [2_000, 2_000], [2_000, 10_000], [0, 10_000]];
        let across = Line {
            q: [0, 5_000],
            d: [1, 0],
        };
        assert!(!cut(&notched, across, &mut out));
        assert_eq!(round_div(5, 2), 3);
        assert_eq!(round_div(-5, 2), -3);
        assert_eq!(round_div(4, -3), -1);
    }

    #[test]
    fn a_point_near_the_land_is_within_one_diagonal() {
        let land = [[0, 0], [10_000, 0], [10_000, 10_000], [0, 10_000]];
        assert!(near_land(&land, [5_000, 5_000]));
        assert!(near_land(&land, [10_500, 5_000]));
        assert!(near_land(&land, [10_500, 10_500]));
        assert!(!near_land(&land, [11_000, 10_500]));
        assert!(!near_land(&land, [-1_000, 5_000]));
    }

    // Built lands of the user's save of 2026-12-17 (`PARCEL-76`), world millimetres. The two
    // factories on outer corners wrap a reflex street corner: their frontage edges are 11 to 28
    // and 15 to 41. Building 4 (a corner factory) and the kiosk are convex, with a corner
    // rounding of 0.59 m and 0.63 m edges on their frontage chains.
    const MACHINERY_FACTORY_19: [[i64; 2]; 32] = [[-67862, -85733], [-67286, -92232], [-64822, -103127], [-62556, -109214], [-57247, -119142], [-53418, -124437], [-45654, -132591], [-40609, -136633], [-31004, -142410], [-22498, -145879], [40987, -166685], [59844, -109229], [-3632, -88396], [-4093, -88222], [-4537, -88006], [-4959, -87752], [-5358, -87461], [-5728, -87136], [-6068, -86778], [-6375, -86392], [-6645, -85980], [-6878, -85545], [-7071, -85091], [-7222, -84621], [-7330, -84140], [-7396, -83651], [-7417, -83158], [-7393, -82666], [-7326, -82177], [-936, -47390], [-60397, -36466], [-67333, -74453]];
    const FOOD_FACTORY_10: [[i64; 2]; 42] = [[97698, -185270], [157314, -204809], [168239, -206853], [174567, -207186], [185658, -206299], [191815, -204974], [202354, -201191], [207926, -198311], [217018, -191974], [221770, -187621], [228896, -179091], [232210, -173862], [236945, -163597], [238768, -157694], [239503, -153344], [178701, -133417], [180225, -139939], [180315, -140416], [180362, -140899], [180366, -141384], [180328, -141867], [180247, -142346], [180124, -142815], [179961, -143272], [179758, -143712], [179516, -144133], [179239, -144531], [178928, -144903], [178585, -145247], [178213, -145558], [177815, -145836], [177395, -146077], [176954, -146281], [176498, -146445], [176028, -146568], [175550, -146649], [175066, -146688], [174581, -146684], [174098, -146637], [173622, -146548], [173154, -146417], [116547, -127839]];
    const CORNER_FACTORY_4: [[i64; 2]; 9] = [[147241, 1673], [147259, 1080], [161835, -61271], [220724, -47539], [207882, 7533], [148603, 2917], [148406, 2889], [147863, 2653], [147453, 2226]];
    const KIOSK_12: [[i64; 2]; 9] = [[112687, -114994], [164750, -132081], [165377, -132148], [165976, -131950], [166441, -131525], [166690, -130945], [166679, -130315], [151164, -63947], [131553, -57511]];

    fn inputs<'a>(land: &'a [[i64; 2]], insets: &'a [i64]) -> YardInputs<'a> {
        YardInputs {
            land,
            insets,
            footprint: &[],
            support_height_m: 0.0,
            facing: Vector2::ZERO,
        }
    }

    fn pavable_of(land: &[[i64; 2]], insets: &[i64]) -> Option<Vec<[i64; 2]>> {
        let (mut out, mut spare) = (Vec::new(), Vec::new());
        pavable(&inputs(land, insets), &mut out, &mut spare).then_some(out)
    }

    // Round YD3's pavable land, the reference: the land cut by every inset edge's moved line.
    fn half_plane_cuts(land: &[[i64; 2]], insets: &[i64]) -> Option<Vec<[i64; 2]>> {
        let (mut out, mut spare) = (land.to_vec(), Vec::new());
        let n = land.len();
        for (i, &inset) in insets.iter().enumerate().filter(|&(_, &d)| d > 0) {
            let (a, b) = (land[i], land[(i + 1) % n]);
            let d = [b[0] - a[0], b[1] - a[1]];
            if !cut(&out, Line { q: moved_in(a, d, inset), d }, &mut spare) {
                return None;
            }
            std::mem::swap(&mut out, &mut spare);
        }
        (out.len() >= 3 && twice_area(&out) > 0).then_some(out)
    }

    fn insets_on(n: usize, edges: impl IntoIterator<Item = usize>, inset: i64) -> Vec<i64> {
        let mut insets = vec![0; n];
        edges.into_iter().for_each(|i| insets[i] = inset);
        insets
    }

    fn length(land: &[[i64; 2]], i: usize) -> f64 {
        let (a, b) = (land[i], land[(i + 1) % land.len()]);
        ((b[0] - a[0]) as f64).hypot((b[1] - a[1]) as f64)
    }

    fn area_m2(polygon: &[[i64; 2]]) -> f64 {
        twice_area(polygon) as f64 / 2e6
    }

    // Inside the land (even-odd) or within 1 mm of its outline (a vertex rounded onto it).
    fn on_or_inside(land: &[[i64; 2]], p: [i64; 2]) -> bool {
        let n = land.len();
        let mut inside = false;
        for k in 0..n {
            let (a, b) = (land[k], land[(k + 1) % n]);
            let (ab, ap) = ([(b[0] - a[0]) as f64, (b[1] - a[1]) as f64], [(p[0] - a[0]) as f64, (p[1] - a[1]) as f64]);
            let t = ((ab[0] * ap[0] + ab[1] * ap[1]) / (ab[0] * ab[0] + ab[1] * ab[1])).clamp(0.0, 1.0);
            if (ap[0] - t * ab[0]).hypot(ap[1] - t * ab[1]) <= 1.0 {
                return true;
            }
            if (a[1] > p[1]) != (b[1] > p[1]) {
                let x = a[0] as f64 + (p[1] - a[1]) as f64 * ab[0] / ab[1];
                inside ^= (p[0] as f64) < x;
            }
        }
        inside
    }

    fn near_vertex(polygon: &[[i64; 2]], corner: [i64; 2], reach_mm: f64) -> bool {
        polygon.iter().any(|p| ((p[0] - corner[0]) as f64).hypot((p[1] - corner[1]) as f64) <= reach_mm)
    }

    #[test]
    fn a_reflex_street_corner_keeps_both_legs_paved() {
        // the land, its frontage chain, the legs' far corners (each leg's street corner and the
        // one behind it) and the area round YD3's cuts kept (the cone behind the corner)
        type Corner = (&'static [[i64; 2]], std::ops::RangeInclusive<usize>, [usize; 4], f64);
        let cases: [Corner; 2] = [
            (&MACHINERY_FACTORY_19, 11..=28, [10, 11, 29, 30], 2_914.4),
            (&FOOD_FACTORY_10, 15..=41, [14, 15, 41, 0], 1_469.2),
        ];
        let h = STREET_INSET_MM;
        for (land, frontage, corners, cone) in cases {
            let insets = insets_on(land.len(), frontage.clone(), h);
            assert!((area_m2(&half_plane_cuts(land, &insets).unwrap()) - cone).abs() < 0.1);
            let paved = pavable_of(land, &insets).expect("the corner land is pavable");
            // the land less the strips: the corners of the strips (the mitres at the reflex
            // rounding, the squared ends, the convex corner) differ from the strip lengths'
            // rectangles by a few square metres
            let strips = frontage.map(|i| length(land, i)).sum::<f64>() * h as f64 / 1e6;
            let expected = area_m2(land) - strips;
            assert!((area_m2(&paved) - expected).abs() <= 3.0, "{} against {expected}", area_m2(&paved));
            assert!(paved.iter().all(|&p| on_or_inside(land, p)));
            // each far corner keeps a pavable vertex within its strips' corner (h at an unmoved
            // neighbour, h x sqrt(2) between two strips at a right angle)
            for k in corners {
                assert!(near_vertex(&paved, land[k], 1_100.0), "corner {k} lost");
            }
        }
    }

    #[test]
    fn a_convex_lands_pavable_land_is_the_half_plane_cut() {
        let rotated = |angle: f64| {
            let (c, s) = (angle.cos(), angle.sin());
            [[0.0, 0.0], [40_000.0, 0.0], [40_000.0, 60_000.0], [0.0, 60_000.0]]
                .map(|[x, y]: [f64; 2]| [(1_500.0 + x * c - y * s).round() as i64, (-700.0 + x * s + y * c).round() as i64])
                .to_vec()
        };
        // a convex arc land: a half circle of 16 edges and its chord
        let arc: Vec<[i64; 2]> = (0..=16)
            .map(|j| {
                let t = 0.3 + std::f64::consts::PI * j as f64 / 16.0;
                [1_234 + (30_000.0 * t.cos()).round() as i64, -5_678 + (30_000.0 * t.sin()).round() as i64]
            })
            .collect();
        let mut cases: Vec<(Vec<[i64; 2]>, Vec<i64>)> = Vec::new();
        for angle in [0.0, 0.3, 1.1] {
            for insets in [[750, 0, 0, 0], [750, 2_000, 0, 2_000], [2_000; 4], [0, 750, 0, 750]] {
                cases.push((rotated(angle), insets.to_vec()));
            }
        }
        for (on_arc, on_chord) in [(750, 0), (2_000, 750), (0, 2_000)] {
            cases.push((arc.clone(), (0..17).map(|j| if j < 16 { on_arc } else { on_chord }).collect()));
        }
        cases.push((arc.clone(), (0..17).map(|j| [0, 750, 2_000][j % 3]).collect()));
        for h in [STREET_INSET_MM, 2_000] {
            cases.push((CORNER_FACTORY_4.to_vec(), insets_on(9, [4, 5, 6, 7, 8, 0, 1], h)));
            cases.push((KIOSK_12.to_vec(), insets_on(9, 0..=6, h)));
        }
        // the seam's step of 5 mm beside a house's hedge (`a_shop_stops_short_of_a_house_hedge_and_
        // follows_the_house`): crossed 5 mm deep, less than the hedge's strip
        cases.push((
            vec![[0, 45_005], [5, 45_005], [5, 5_005], [5, 5_000], [37_675, 5_000], [37_675, 65_500], [0, 65_500]],
            vec![0, 2_000, 0, 0, 0, 0, 0],
        ));
        for (land, insets) in &cases {
            assert!((0..land.len()).all(|i| insets[i] == 0 || !strip_edge(land, i, insets[i])), "no strip edge");
            let (paved, cuts) = (pavable_of(land, insets), half_plane_cuts(land, insets));
            assert!(paved.is_some());
            assert_eq!(paved, cuts, "{insets:?}");
        }
    }

    #[test]
    fn a_strip_that_parts_the_land_paves_the_pad_alone() {
        // two squares joined by a neck 1 m wide: its sides are lines the land crosses 9.5 m deep
        let land = [
            [0, 0], [10_000, 0], [10_000, 9_500], [20_000, 9_500], [20_000, 0], [30_000, 0],
            [30_000, 20_000], [20_000, 20_000], [20_000, 10_500], [10_000, 10_500], [10_000, 20_000], [0, 20_000],
        ];
        let mut insets = [0; 12];
        insets[2] = STREET_INSET_MM;
        assert!(strip_edge(&land, 2, insets[2]));
        // one side's strip leaves the neck 0.25 m wide, both part the land
        assert!(pavable_of(&land, &insets).is_some());
        insets[8] = STREET_INSET_MM;
        assert!(pavable_of(&land, &insets).is_none());
    }

    #[test]
    fn a_strip_ending_at_a_reflex_corner_keeps_the_corner_clear() {
        // a shop of the shops' town (`generated_shop_cases`) beside a house whose north-east
        // corner (-155, -30) m is a reflex corner of the shop's land; the house's hedge on edges 5
        // and 6, the shop's land running on north of the corner to an arc street
        let land = [
            [-163_860, -5_000], [-160_359, -10_000], [-157_412, -16_319], [-155_608, -23_054], [-155_001, -29_995],
            [-154_995, -29_995], [-154_995, -56_259], [-154_995, -65_500], [-134_500, -65_500], [-69_240, -65_500],
            [-69_240, -5_000],
        ];
        let insets = [0, 0, 0, 0, 0, 2_000, 2_000, 0, 0, 0, 0];
        assert!(strip_edge(&land, 5, 2_000) && strip_edge(&land, 6, 2_000));
        let paved = pavable_of(&land, &insets).unwrap();
        let corner = [-155_000, -30_000];
        assert!(!on_or_inside(&paved, corner));
        let n = paved.len();
        let clear = (0..n)
            .map(|k| {
                let (a, b) = (paved[k], paved[(k + 1) % n]);
                let (ab, ap) = ([(b[0] - a[0]) as f64, (b[1] - a[1]) as f64], [(corner[0] - a[0]) as f64, (corner[1] - a[1]) as f64]);
                let t = ((ab[0] * ap[0] + ab[1] * ap[1]) / (ab[0] * ab[0] + ab[1] * ab[1])).clamp(0.0, 1.0);
                (ap[0] - t * ab[0]).hypot(ap[1] - t * ab[1])
            })
            .fold(f64::INFINITY, f64::min);
        assert!(clear >= 1_998.0, "{clear}");
        // the part by the arc street north of the corner paved, which the half-plane took
        assert!(paved.contains(&[-155_608, -23_054]));
        assert!(!half_plane_cuts(&land, &insets).unwrap().contains(&[-155_608, -23_054]));
    }

    #[test]
    fn a_supporting_rear_strip_and_a_front_strip_meet_on_one_land() {
        let land = &MACHINERY_FACTORY_19;
        let fronts = insets_on(land.len(), 11..=28, STREET_INSET_MM);
        let mut insets = fronts.clone();
        insets[9] = 2_000;
        assert!(!strip_edge(land, 9, 2_000));
        let (front_only, paved) = (pavable_of(land, &fronts).unwrap(), pavable_of(land, &insets).unwrap());
        // the rear strip off: every vertex 2 m inside edge 9's line
        let (a, b) = (land[9], land[10]);
        let rear = Line {
            q: a,
            d: [b[0] - a[0], b[1] - a[1]],
        };
        assert!(paved.iter().all(|&p| side_of_line(rear, p) as f64 / length(land, 9) >= 1_999.0));
        // at least the strip along edge 9 removed, at most the strips along it and its neighbours
        let removed = area_m2(&front_only) - area_m2(&paved);
        let strip = |i: usize| 2.0 * length(land, i) / 1_000.0;
        assert!(removed >= strip(9) - 0.01 && removed <= strip(8) + strip(9) + strip(10), "{removed}");
        // both legs' street corners kept
        assert!(near_vertex(&paved, land[11], 1_100.0) && near_vertex(&paved, land[29], 1_100.0));
    }
}

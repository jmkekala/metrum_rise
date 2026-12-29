// SPDX-License-Identifier: GPL-3.0-or-later

//! The drawn outline of a site's paving (`RENDER-108`, `docs/asset_editor.md` "Paving edges"):
//! the authored surfaces with the corners on bare ground rounded by true arcs, and the stretches
//! of every side that meet bare ground, each with the width its grass fringe takes there. Plain
//! geometry on the placed site, for drawing alone: nothing in the simulation reads it and nothing
//! is saved.
//!
//! **Which corners.** Where two bare runs of the paving's sides (the kerb planner's rules 1 to 3,
//! [`bare_runs`]) end at one point on lines that turn by 20 to 150 degrees. A corner of one
//! polygon is replaced by its arc; an inward corner two surfaces make (a drive against a car
//! park) is filled by a ring of its own, the earlier surface's. A corner at a wall, a road or
//! other paving has no such pair and stays sharp. So does one within 0.8 m of where the entrance
//! walk leaves the paving, and one where a run keeps its raised kerb.
//!
//! **Which radius**: 0.6 m outward, 1.0 m inward, less where the arc's tangent points would lie
//! farther from the corner than what stands there (`allowed_tangent`; paving that only touches the
//! corner or a leg of a fill does not) or where a run is too short (`share_runs`): a corner may
//! take all of a run but what the corner at its far end needs, and half of it always. All an outward arc cuts off and all an inward fill adds lies within the tangent
//! points' distance of the corner, so nothing that stands on the paving loses its ground and no
//! fill touches anything. Under 0.15 m the corner stays sharp.
//!
//! **Which widths** (`Hard`): 0.2 m, on gravel 0.3 m; none along a raised kerb and where the
//! entrance walk leaves the paving, full again 0.5 m on; none within 0.1 m of a wall, full from
//! 0.35 m.
//!
//! For the site's S sides, the N paving sides, W wall sides and R road seam segments within reach
//! and P things standing on it: the sweep of the sides and of their kerbs is the planner's bound
//! ([`super::edging`]); pairing E bare run ends costs O(E^2), bounding C corners O(C x (W + N +
//! P)), the widths O(E x (W + K)) for K kerb stretches and, a run, the square of the few walls
//! and kerbs within half a metre of it.

use super::BuildingSiteSurfaceClient;
use super::edging::{
    CORNER_EPS_M, ENTRANCE_GAP_HALF_M, EdgeSite, MIN_STRETCH_M, TAPER_M, bare_runs, crossing,
    plan_edges,
};
use super::geometry::local_cross;
use crate::assets::{SiteSurfaceEdge, SiteSurfaceMaterial};
use crate::simulation::buildings::allocator::Building;
use crate::simulation::core::handles::Handle;
use glam::DVec2;
use godot::prelude::Vector2;
use std::sync::Arc;

// The radii of an outward and an inward corner with room for them, metres.
const OUTWARD_RADIUS_M: f64 = 0.6;
const INWARD_RADIUS_M: f64 = 1.0;
// The smallest radius drawn, metres, and how far a corner may miss it for float rounding: a run
// of exactly 0.3 m allows it at a right angle and measures a little under or over by where in the
// world it lies.
const LEAST_RADIUS_M: f64 = 0.15;
const TIE_SLACK_M: f64 = 1.0e-3;
// The turns that are rounded, degrees.
const LEAST_TURN_DEG: f64 = 20.0;
const MOST_TURN_DEG: f64 = 150.0;
// Things are authored flush with a side, which at a turned lot lies to either side of it by
// rounding: what touches a corner's wedge within this has its [`Flush`] rule.
const WEDGE_SLACK_M: f64 = 5.0e-3;
// Two arcs whose tangent points on one side lie nearer than this meet: a run they share whole.
const MEET_M: f64 = 1.0e-3;

// The grass fringe's full width on paving and on a gravel yard, metres.
const PAVED_SOFT_M: f64 = 0.20;
const GRAVEL_SOFT_M: f64 = 0.30;
/// How far from a wall the grass fringe has its full width, metres: as far as the outline reads a
/// site's neighbours.
pub const WALL_SOFT_M: f32 = 0.35;
// How far from a wall it starts.
const WALL_HARD_M: f64 = 0.10;
// A kerb stretch lies this near its side's own line at most (the planner rounds a line's offset
// to 1 cm), so the fringe is 0 all along it.
const KERB_LINE_M: f64 = 0.02;
// Two breaks of the fringe's width this close are one, and one this near the line between its
// neighbours is none.
const BREAK_GAP_M: f64 = 0.01;
const BREAK_WIDTH_M: f64 = 0.002;

// Half the width of the strip the entrance walk keeps clear, metres.
const WALK_HALF_M: f32 = 0.3;

/// One ring of a site's drawn paving, counter-clockwise in x-z, the paving on its left. Side `i`
/// runs from point `i` to the next, the last side back to point 0.
#[derive(Clone, Debug)]
pub struct OutlineRing {
    /// The authored surface whose material and edge kind it takes.
    pub surface: usize,
    /// Its corners, world `[x, z]`: an authored corner's own bits, or the two ends of an arc.
    pub points: Vec<Vector2>,
    /// Per side the signed radius of the circle it lies on, metres; 0 for a straight side. Both
    /// ends of a curved side lie on its circle and the side is the shorter arc between them, at
    /// most 150 degrees. Positive: the centre lies on the side's left, in the paving (an outward
    /// corner); negative: on its right, on the bare ground (an inward one).
    pub radii: Vec<f32>,
    // The bare stretches of all sides, in order, and where each side's end.
    runs: Vec<[f64; 4]>,
    run_ends: Vec<u32>,
}

impl OutlineRing {
    /// A ring of `surface` without sides.
    pub fn new(surface: usize) -> Self {
        Self {
            surface,
            points: Vec::new(),
            radii: Vec::new(),
            runs: Vec::new(),
            run_ends: Vec::new(),
        }
    }

    /// Appends the side from `point` on, of signed radius `radius` ([`Self::radii`]), with its
    /// bare stretches ([`Self::runs`]).
    pub fn push_side(&mut self, point: Vector2, radius: f32, runs: &[[f64; 4]]) {
        self.points.push(point);
        self.radii.push(radius);
        self.runs.extend_from_slice(runs);
        self.run_ends.push(self.runs.len() as u32);
    }

    /// The bare stretches of side `i`, each `[from, to, soft_a, soft_b]`, sorted and disjoint:
    /// `from` and `to` in metres along the side from point `i`, measured on the arc of a curved
    /// side; exactly 0 at its start and [`Self::side_length`] at its end. `soft_a` and `soft_b`
    /// are the grass fringe's width in metres at the two, linear between them, 0 for a hard edge
    /// (a raised kerb, a wall beside it). Stretches that touch are one bare edge whose width bends
    /// there. What no stretch covers has other paving, a wall or a road beyond it. A curved side
    /// has one stretch, all of it.
    pub fn runs(&self, i: usize) -> &[[f64; 4]] {
        &self.runs[self.run_range(i)]
    }

    fn run_range(&self, i: usize) -> std::ops::Range<usize> {
        let start = if i == 0 { 0 } else { self.run_ends[i - 1] };
        start as usize..self.run_ends[i] as usize
    }

    /// Every bare stretch in order, each with its side's index: [`Self::runs`] of all sides.
    pub(super) fn side_runs(&self) -> impl Iterator<Item = (u32, [f64; 4])> + '_ {
        (0..self.points.len()).flat_map(|i| self.runs(i).iter().map(move |&run| (i as u32, run)))
    }

    /// The length of side `i` in metres, along its arc when it is curved. O(1).
    pub fn side_length(&self, i: usize) -> f64 {
        let next = self.points[(i + 1) % self.points.len()];
        let chord = to_f64(self.points[i]).distance(to_f64(next));
        match f64::from(self.radii[i]).abs() {
            0.0 => chord,
            radius => 2.0 * radius * (chord / (2.0 * radius)).min(1.0).asin(),
        }
    }

    /// The centre of curved side `i`, world `[x, z]`; none for a straight one. O(1).
    pub fn centre(&self, i: usize) -> Option<[f64; 2]> {
        let radius = f64::from(self.radii[i]);
        if radius == 0.0 {
            return None;
        }
        let a = to_f64(self.points[i]);
        let chord = to_f64(self.points[(i + 1) % self.points.len()]) - a;
        let half = chord.length() * 0.5;
        let rise = (radius * radius - half * half).max(0.0).sqrt() * radius.signum();
        Some((a + chord * 0.5 + chord.normalize_or_zero().perp() * rise).to_array())
    }

    /// The ring as a polygon, each arc cut into chords of at most 90 degrees whose ends lie on
    /// it; without an arc the ring's own points. O(points).
    #[cfg(any(test, feature = "test-support"))]
    pub fn chords(&self) -> impl Iterator<Item = Vector2> + '_ {
        (0..self.points.len()).flat_map(move |i| {
            let start = self.points[i];
            let arc = self.centre(i).map(|centre| {
                let centre = DVec2::from_array(centre);
                let turn = self.side_length(i) / f64::from(self.radii[i]);
                let pieces = (turn.abs() / std::f64::consts::FRAC_PI_2 - 0.01).ceil().max(1.0);
                (centre, to_f64(start) - centre, turn / pieces, pieces as usize)
            });
            std::iter::once(start).chain(arc.into_iter().flat_map(|(centre, spoke, step, n)| {
                (1..n).map(move |k| {
                    to_f32(centre + DVec2::from_angle(step * k as f64).rotate(spoke))
                })
            }))
        })
    }

    // Lets the stretches that reach a side's end end at its length as its rounded points give it.
    fn seal(&mut self) {
        for i in 0..self.points.len() {
            let length = self.side_length(i);
            let range = self.run_range(i);
            for run in &mut self.runs[range] {
                if length - run[1] < WEDGE_SLACK_M {
                    run[1] = length;
                }
            }
        }
    }
}

impl PartialEq for OutlineRing {
    fn eq(&self, other: &Self) -> bool {
        let bits = |p: &Vector2| [p.x.to_bits(), p.y.to_bits()];
        let run_bits = |run: &[f64; 4]| run.map(f64::to_bits);
        self.surface == other.surface
            && self.points.iter().map(bits).eq(other.points.iter().map(bits))
            && self.radii.iter().map(|r| r.to_bits()).eq(other.radii.iter().map(|r| r.to_bits()))
            && self.run_ends == other.run_ends
            && self.runs.iter().map(run_bits).eq(other.runs.iter().map(run_bits))
    }
}

/// One site's drawn paving before a road edit, identified by stable handle.
pub type PreviousOutline = (Handle<Building>, Option<Arc<[OutlineRing]>>);

/// What bounds a site's corners beside what [`EdgeSite`] holds.
#[derive(Clone, Copy, Default)]
pub struct Standing<'a> {
    /// What stands on the paving beside the walls, the Driveways and the entrance walk: the
    /// parking places, the loading bays, the plan boxes of the asset's lower parts.
    pub on_paving: &'a [[Vector2; 4]],
    /// The lot's corners: no fill crosses its line.
    pub lot: Option<[Vector2; 4]>,
}

/// Why a corner between two bare runs stays sharp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Sharp {
    /// A run keeps its raised kerb, which does not bend yet.
    Kerb,
    /// It turns by less than 20 or more than 150 degrees.
    Turn,
    /// The entrance walk leaves the paving within 0.8 m.
    Entrance,
    /// Its share of a bare run is too short for an arc of 0.15 m.
    ShortRun,
    /// Something on the paving, or beside a fill, lies too near for one.
    Standing,
    /// Two surfaces make it and it is no inward corner.
    TwoSurfaces,
}

fn to_f64(p: Vector2) -> DVec2 {
    DVec2::new(f64::from(p.x), f64::from(p.y))
}

fn to_f32(p: DVec2) -> Vector2 {
    Vector2::new(p.x as f32, p.y as f32)
}

// One bare run: a stretch of a polygon's side, in metres along it.
#[derive(Clone, Copy)]
struct Run {
    surface: usize,
    side: usize,
    // the side's start and unit direction
    start: DVec2,
    along: DVec2,
    from: f64,
    to: f64,
}

// One end of a bare run.
#[derive(Clone, Copy)]
struct RunEnd {
    run: usize,
    // whether the outline, the paving on its left, arrives here along the run
    arrives: bool,
    // the polygon's corner the end reaches, if it does
    vertex: Option<usize>,
    point: DVec2,
}

// A corner between two bare runs: the outline arrives along the first and leaves along the second.
struct Corner {
    at: DVec2,
    // the outline's unit direction before and after
    before: DVec2,
    after: DVec2,
    runs: [usize; 2],
    // the surface and the corner of its polygon that both runs reach; none for a corner two
    // surfaces make
    vertex: Option<(usize, usize)>,
    outward: bool,
    // radians
    turn: f64,
    // the arc's tangent points' distance from the corner
    tangent: Result<f64, Sharp>,
}

// The bare runs of a site, its corners and what its fringe keeps off.
struct Plan {
    runs: Vec<Run>,
    corners: Vec<Corner>,
    hard: Vec<Hard>,
}

/// The drawn rings of `site`'s paving, whose kinds are those the game lays
/// ([`super::edging::laid_edge`]): every surface's in authored order, then the fills of the
/// corners two surfaces make. None when no side meets bare ground: the authored polygons are then
/// the outline and every edge is hard. The rings are the same for either winding of a surface
/// and, but for the surface a fill takes, for any order of the surfaces. The module's bound.
pub fn rounded_outline(site: &EdgeSite<'_>, standing: Standing<'_>) -> Option<Vec<OutlineRing>> {
    let wound = wound(site.surfaces);
    let site = EdgeSite {
        surfaces: wound.as_deref().unwrap_or(site.surfaces),
        ..*site
    };
    let Plan { mut runs, mut corners, hard } = plan(&site, standing);
    if runs.is_empty() {
        return None;
    }
    corners.retain(|corner| corner.tangent.is_ok());
    // The corners two surfaces make first, then each polygon's in its own order.
    corners.sort_by_key(|corner| corner.vertex);
    let fills = corners.iter().take_while(|corner| corner.vertex.is_none()).count();
    // The paving under a fill has paving beyond it.
    for corner in &corners[..fills] {
        runs[corner.runs[0]].to -= corner.cut();
        runs[corner.runs[1]].from += corner.cut();
    }
    let mut fringe = Fringe { hard: &hard, near: Vec::new(), breaks: Vec::new() };
    let full = |surface: usize| match site.surfaces[surface].material {
        SiteSurfaceMaterial::Gravel => GRAVEL_SOFT_M,
        _ => PAVED_SOFT_M,
    };
    let mut rings = Vec::with_capacity(site.surfaces.len() + fills);
    let mut widths = Vec::new();
    let mut next_run = 0;
    for (surface, polygon) in site.surfaces.iter().map(|s| &s.vertices_world).enumerate() {
        let n = polygon.len();
        if n < 3 {
            continue;
        }
        let rounded = |vertex: usize| {
            let key = Some((surface, vertex));
            (corners.binary_search_by_key(&key, |c| c.vertex).ok()).map(|found| &corners[found])
        };
        let mut ring = OutlineRing::new(surface);
        for i in 0..n {
            let (here, next) = (rounded(i), rounded((i + 1) % n));
            let (p, q) = (to_f64(polygon[i]), to_f64(polygon[(i + 1) % n]));
            let first = here.map_or(0.0, Corner::cut);
            let last = p.distance(q) - next.map_or(0.0, Corner::cut);
            if let Some(corner) = here {
                corner.push_arc(&mut ring, &fringe, full(surface));
            }
            // Arcs that take the whole side leave nothing straight of it.
            let straight = here.is_none() && next.is_none() || last - first > MEET_M;
            widths.clear();
            while let Some(run) = runs.get(next_run).filter(|r| (r.surface, r.side) == (surface, i))
            {
                next_run += 1;
                let (from, to) = (run.from.max(first), run.to.min(last));
                if straight && to - from > MEET_M {
                    fringe.widths(run, [from, to], full(surface), &mut widths);
                }
            }
            if straight {
                for run in &mut widths {
                    run[0] -= first;
                    run[1] -= first;
                }
                let start = here.map_or(polygon[i], |corner| corner.tangent_points()[1]);
                ring.push_side(start, 0.0, &widths);
            }
        }
        rings.push(ring);
    }
    for corner in &corners[..fills] {
        let surface = corner.runs.map(|run| runs[run].surface);
        let surface = surface[0].min(surface[1]);
        let mut ring = OutlineRing::new(surface);
        corner.push_arc(&mut ring, &fringe, full(surface));
        ring.push_side(corner.tangent_points()[1], 0.0, &[]);
        ring.push_side(to_f32(corner.at), 0.0, &[]);
        rings.push(ring);
    }
    rings.iter_mut().for_each(OutlineRing::seal);
    Some(rings)
}

// The surfaces with every polygon counter-clockwise; none when they are already.
fn wound(surfaces: &[BuildingSiteSurfaceClient]) -> Option<Vec<BuildingSiteSurfaceClient>> {
    let clockwise = |s: &BuildingSiteSurfaceClient| twice_area(&s.vertices_world) < 0.0;
    surfaces.iter().any(clockwise).then(|| {
        let mut turned = surfaces.to_vec();
        for surface in turned.iter_mut().filter(|s| clockwise(s)) {
            surface.vertices_world.reverse();
        }
        turned
    })
}

// Twice the signed area of `polygon`, positive counter-clockwise, summed from its first corner:
// far out in the world the products of whole coordinates would round a small walk's area away.
fn twice_area(polygon: &[Vector2]) -> f32 {
    polygon
        .windows(2)
        .map(|side| local_cross(polygon[0], side[0], side[1]))
        .sum()
}

// The runs and corners of `site`, its polygons counter-clockwise, and what its fringe keeps off.
fn plan(site: &EdgeSite<'_>, standing: Standing<'_>) -> Plan {
    let mut runs = Vec::new();
    let mut ends = Vec::new();
    let mut hard = Vec::new();
    // The run over bare ground the entrance walk leaves the paving by, and where.
    let mut doors: Vec<(usize, DVec2)> = Vec::new();
    // A walk is authored from a door to the front line, often a paving's own sides, and over a
    // corner: it and the sides count as a corner's tolerance longer, so that it crosses them there
    // at every heading.
    let eps = f64::from(CORNER_EPS_M);
    let longer = |[a, b]: [DVec2; 2]| {
        let along = (b - a).normalize_or_zero() * eps;
        [a - along, b + along].map(to_f32)
    };
    let walk = site.entrance_walk.map(|walk| longer(walk.map(to_f64)));
    let (mut cuts, mut bare) = (Vec::new(), Vec::new());
    for (surface, polygon) in site.surfaces.iter().map(|s| &s.vertices_world).enumerate() {
        if polygon.len() < 3 {
            continue;
        }
        for i in 0..polygon.len() {
            let next = (i + 1) % polygon.len();
            let (p, q) = (polygon[i], polygon[next]);
            bare_runs(site, surface, p, q, true, &mut cuts, &mut bare);
            let (start, length) = (to_f64(p), to_f64(p).distance(to_f64(q)));
            let along = (to_f64(q) - start).normalize_or_zero();
            let door = walk.and_then(|[door, front]| {
                let [a, b] = longer([p, q].map(to_f64));
                crossing(a, b, door, front).map(|t| f64::from(t) * (length + 2.0 * eps) - eps)
            });
            for &(t0, t1) in &bare {
                let at = |t: f32| f64::from(t) * length;
                let (mut from, mut to) = (at(t0), at(t1));
                // The few centimetres a probe finds bare where two surfaces meet at a slant make
                // no corner; the planner lays no edge on so short a run either.
                let long = to - from >= f64::from(MIN_STRETCH_M) - TIE_SLACK_M;
                let starts = from <= eps;
                let arrives = length - to <= eps;
                if starts {
                    from = 0.0;
                }
                if arrives {
                    to = length;
                }
                if let Some(s) = door.filter(|s| (from - eps..=to + eps).contains(s)) {
                    let half = f64::from(ENTRANCE_GAP_HALF_M);
                    hard.push(Hard {
                        ends: [(s - half).max(from), (s + half).min(to)].map(|s| start + along * s),
                        reach: [0.0, f64::from(TAPER_M)],
                    });
                    doors.push((runs.len(), start + along * s));
                }
                if long {
                    let end = |arrives: bool, vertex: Option<usize>, s: f64| RunEnd {
                        run: runs.len(),
                        arrives,
                        vertex,
                        point: start + along * s,
                    };
                    ends.extend([
                        end(false, starts.then_some(i), from),
                        end(true, arrives.then_some(next), to),
                    ]);
                }
                runs.push(Run { surface, side: i, start, along, from, to });
            }
        }
    }
    if site.kinds.contains(&SiteSurfaceEdge::Kerb) {
        let kerbs = plan_edges(site).into_iter().filter(|s| s.kind == SiteSurfaceEdge::Kerb);
        hard.extend(kerbs.map(|kerb| Hard {
            ends: [kerb.from, kerb.to].map(|[x, z]| DVec2::new(f64::from(x), f64::from(z))),
            reach: [KERB_LINE_M, f64::from(TAPER_M)],
        }));
    }
    for wall in site.walls {
        hard.extend((0..wall.len()).map(|i| Hard {
            ends: [wall[i], wall[(i + 1) % wall.len()]].map(to_f64),
            reach: [WALL_HARD_M, f64::from(WALL_SOFT_M)],
        }));
    }
    let mut corners = pair_ends(&mut runs, &ends);
    for corner in &mut corners {
        corner.tangent = wanted_tangent(corner, &runs, &doors, site, standing);
    }
    share_runs(&mut corners, &runs);
    Plan { runs, corners, hard }
}

// The one other end within `CORNER_EPS_M` of end `i`; none with none or with several. O(ends).
fn partner(ends: &[RunEnd], i: usize) -> Option<usize> {
    let mut near = (0..ends.len()).filter(|&j| {
        j != i && ends[j].point.distance(ends[i].point) <= f64::from(CORNER_EPS_M)
    });
    near.next().filter(|_| near.next().is_none())
}

// The corners where exactly two bare runs end, without their radius yet; the runs of a corner two
// surfaces make then end where their lines cross. Quadratic in the ends.
fn pair_ends(runs: &mut [Run], ends: &[RunEnd]) -> Vec<Corner> {
    let mut corners = Vec::new();
    for i in (0..ends.len()).filter(|&i| ends[i].arrives) {
        // The outline arrives along one of the two and leaves along the other, or the two runs
        // lie on different sides of one line and make no corner.
        let Some(j) = partner(ends, i).filter(|&j| partner(ends, j) == Some(i)) else {
            continue;
        };
        let (a, b) = (&ends[i], &ends[j]);
        if b.arrives {
            continue;
        }
        let (before, after) = (runs[a.run].along, runs[b.run].along);
        let turn = before.perp_dot(after).atan2(before.dot(after));
        let surfaces = [a, b].map(|end| runs[end.run].surface);
        let vertex = (a.vertex).filter(|_| surfaces[0] == surfaces[1] && a.vertex == b.vertex);
        let mut at = a.point;
        if vertex.is_some() {
            at = b.point;
        } else if (LEAST_TURN_DEG..=MOST_TURN_DEG).contains(&turn.abs().to_degrees()) {
            // Where the two runs' lines cross, so the fill's legs lie on both.
            at += before * ((b.point - a.point).perp_dot(after) / before.perp_dot(after));
            runs[a.run].to = (at - runs[a.run].start).dot(before);
            runs[b.run].from = (at - runs[b.run].start).dot(after);
        }
        corners.push(Corner {
            at,
            before,
            after,
            runs: [a.run, b.run],
            vertex: vertex.map(|v| (surfaces[0], v)),
            outward: turn > 0.0,
            turn: turn.abs(),
            tangent: Err(Sharp::Turn),
        });
    }
    corners
}

// The tangent points' distance `corner` wants, whatever its runs leave it, or why it stays sharp.
// O(walls, paving and things standing within reach).
fn wanted_tangent(
    corner: &Corner,
    runs: &[Run],
    doors: &[(usize, DVec2)],
    site: &EdgeSite<'_>,
    standing: Standing<'_>,
) -> Result<f64, Sharp> {
    let kerbed = |run: usize| site.kinds.get(runs[run].surface) == Some(&SiteSurfaceEdge::Kerb);
    let at_door = |&(run, door): &(usize, DVec2)| {
        let half = f64::from(ENTRANCE_GAP_HALF_M) - WEDGE_SLACK_M;
        corner.runs.contains(&run) && corner.at.distance(door) < half
    };
    if !(LEAST_TURN_DEG..=MOST_TURN_DEG).contains(&corner.turn.to_degrees()) {
        Err(Sharp::Turn)
    } else if corner.runs.into_iter().any(kerbed) {
        Err(Sharp::Kerb)
    } else if corner.vertex.is_none() && corner.outward {
        Err(Sharp::TwoSurfaces)
    } else if doors.iter().any(at_door) {
        Err(Sharp::Entrance)
    } else {
        allowed_tangent(corner, runs, site, standing)
    }
}

// The aim's tangent, at most the distance to what stands in the corner's wedge, which is on the
// paving for an outward corner and on the ground beyond, with the lot's line, for an inward one.
// O(their sides).
fn allowed_tangent(
    corner: &Corner,
    runs: &[Run],
    site: &EdgeSite<'_>,
    standing: Standing<'_>,
) -> Result<f64, Sharp> {
    let aim = if corner.outward { OUTWARD_RADIUS_M } else { INWARD_RADIUS_M };
    let mut tangent = aim * (corner.turn * 0.5).tan();
    let mut keep_off = |polygon: &[Vector2], flush: Flush| {
        tangent = corner.distance_in_wedge(polygon, tangent, flush);
    };
    for wall in site.walls {
        keep_off(wall, Flush::Stands);
    }
    if corner.outward {
        for quad in standing.on_paving.iter().chain(site.driveways) {
            keep_off(quad, Flush::Stands);
        }
        if let Some(strip) = site.entrance_walk.and_then(walk_strip) {
            keep_off(&strip, Flush::Stands);
        }
    } else {
        let own = corner.runs.map(|run| runs[run].surface);
        for (surface, other) in site.surfaces.iter().enumerate() {
            if !own.contains(&surface) {
                keep_off(&other.vertices_world, Flush::Touches);
            }
        }
        for paving in site.other_paving {
            keep_off(paving, Flush::Touches);
        }
        if let Some(lot) = standing.lot {
            let line = (0..4)
                .map(|i| segment_distance(corner.at, [lot[i], lot[(i + 1) % 4]].map(to_f64)));
            tangent = line.fold(tangent, f64::min);
        }
    }
    if tangent < corner.least_tangent() { Err(Sharp::Standing) } else { Ok(tangent) }
}

// Cuts what the corners want to what their runs hold (the module's "Which radius"). A corner takes
// all of a run whose far end has no arc; of one it shares it leaves the other what that needs, but
// never takes less than half for it. Every share reads what the corners want, never what another
// got, so nothing depends on an order. O(corners + runs).
fn share_runs(corners: &mut [Corner], runs: &[Run]) {
    let length = |run: usize| runs[run].to - runs[run].from;
    // What the corner at the start and at the end of a run needs of it at most.
    let mut needs = vec![[0.0; 2]; runs.len()];
    for corner in corners.iter() {
        let [first, second] = corner.runs;
        let need = corner.cut().min(length(first)).min(length(second));
        needs[first][1] = need;
        needs[second][0] = need;
    }
    for corner in corners {
        let Ok(want) = corner.tangent else { continue };
        // Its first run's far end is the run's start, its second's the run's end.
        let share = |k: usize| {
            let run = corner.runs[k];
            (length(run) * 0.5).max(length(run) - needs[run][k])
        };
        let tangent = want.min(share(0)).min(share(1));
        corner.tangent =
            if tangent < corner.least_tangent() { Err(Sharp::ShortRun) } else { Ok(tangent) };
    }
}

// What a polygon that lies along a corner's wedge, or touches its tip, does to the arc there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flush {
    // It counts as standing in the wedge: a wall, or a thing that needs the paving under it.
    Stands,
    // It bounds nothing until it reaches into the wedge: a fill's legs lie on paving anyway.
    Touches,
}

// The strip the entrance walk keeps clear, 0.6 m wide; none for one without a length.
fn walk_strip([door, front]: [Vector2; 2]) -> Option<[Vector2; 4]> {
    let along = front - door;
    if along.length() <= f32::EPSILON {
        return None;
    }
    let side = Vector2::new(-along.y, along.x).normalized() * WALK_HALF_M;
    Some([door - side, front - side, front + side, door + side])
}

impl Corner {
    // How much of its two sides the arc takes, metres; 0 for a sharp corner.
    fn cut(&self) -> f64 {
        self.tangent.unwrap_or(0.0)
    }

    fn radius(&self) -> f64 {
        self.cut() / (self.turn * 0.5).tan()
    }

    // The tangent of the smallest arc drawn.
    fn least_tangent(&self) -> f64 {
        (LEAST_RADIUS_M - TIE_SLACK_M) * (self.turn * 0.5).tan()
    }

    // Where the outline leaves its first run and joins the second.
    fn tangent_points(&self) -> [Vector2; 2] {
        [-self.before, self.after].map(|away| to_f32(self.at + away * self.cut()))
    }

    // Appends the arc as one side, bare along its whole length. O(the fringe's hard lines).
    fn push_arc(&self, ring: &mut OutlineRing, fringe: &Fringe<'_>, full: f64) {
        let points = self.tangent_points();
        let [a, b] = points.map(|p| fringe.share(to_f64(p)) * full);
        let radius = self.radius();
        let signed = if self.outward { radius } else { -radius };
        ring.push_side(points[0], signed as f32, &[[0.0, radius * self.turn, a, b]]);
    }

    // The distance from the corner to the part of `polygon` in its wedge: between the two runs,
    // on the paving of an outward corner, on the bare ground of an inward one; `most` when that
    // is nearer. The way from that part straight to the corner stays in the wedge, so its nearest
    // point is on a side, or is the corner itself. O(its sides).
    fn distance_in_wedge(&self, polygon: &[Vector2], most: f64, flush: Flush) -> f64 {
        let side = if self.outward { 1.0 } else { -1.0 };
        let slack = match flush {
            Flush::Stands => WEDGE_SLACK_M,
            Flush::Touches => -WEDGE_SLACK_M,
        };
        let mut least = most;
        for i in 0..polygon.len() {
            let ends = [polygon[i], polygon[(i + 1) % polygon.len()]].map(to_f64);
            if segment_distance(self.at, ends) < least {
                let within = [self.before, self.after].into_iter().try_fold(ends, |part, along| {
                    clip(part, |p| side * along.perp_dot(p - self.at) + slack)
                });
                least = within.map_or(least, |part| least.min(segment_distance(self.at, part)));
            }
        }
        // Paving over the wedge's tip would leave no bare run there: what holds the corner itself
        // only touches it, to one side of it or the other by rounding.
        if flush == Flush::Stands && holds(polygon, self.at) { 0.0 } else { least }
    }
}

// The part of the segment where the linear `inside` is not negative. O(1).
fn clip([a, b]: [DVec2; 2], inside: impl Fn(DVec2) -> f64) -> Option<[DVec2; 2]> {
    let (u, v) = (inside(a), inside(b));
    let cross = || a + (b - a) * (u / (u - v));
    match (u >= 0.0, v >= 0.0) {
        (true, true) => Some([a, b]),
        (true, false) => Some([a, cross()]),
        (false, true) => Some([cross(), b]),
        (false, false) => None,
    }
}

// Whether the closed `polygon` holds `point`, by the parity of the sides it lies left of. O(its
// sides).
fn holds(polygon: &[Vector2], point: DVec2) -> bool {
    let sides = (0..polygon.len())
        .map(|i| [polygon[i], polygon[(i + 1) % polygon.len()]].map(to_f64))
        .filter(|[a, b]| {
            (a.y > point.y) != (b.y > point.y)
                && point.x < a.x + (b.x - a.x) * (point.y - a.y) / (b.y - a.y)
        });
    sides.count() % 2 == 1
}

fn segment_distance(point: DVec2, [a, b]: [DVec2; 2]) -> f64 {
    let along = b - a;
    let t = (point - a).dot(along) / along.length_squared().max(f64::MIN_POSITIVE);
    point.distance(a + along * t.clamp(0.0, 1.0))
}

// A line the fringe keeps off: a wall's side, a kerb's stretch, the entrance walk's gap. The
// fringe has no width up to `reach[0]` metres from it and its full width from `reach[1]`.
#[derive(Clone, Copy)]
struct Hard {
    ends: [DVec2; 2],
    reach: [f64; 2],
}

impl Hard {
    // The share of its full width the fringe has at `point`.
    fn share(&self, point: DVec2) -> f64 {
        let [none, full] = self.reach;
        ((segment_distance(point, self.ends) - none) / (full - none)).clamp(0.0, 1.0)
    }

    // The stretch of `run`'s line within `radius` of it, metres along the side: the line's part
    // in a rectangle with round ends, one interval. O(1).
    fn stretch(&self, run: &Run, radius: f64) -> Option<[f64; 2]> {
        let [a, b] = self.ends;
        let axis = (b - a).normalize_or_zero();
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for end in [a, b] {
            let (station, beside) = run.station(end);
            if beside.abs() <= radius {
                let half = (radius * radius - beside * beside).sqrt();
                low = low.min(station - half);
                high = high.max(station + half);
            }
        }
        // Beside it: within `radius` of its line, between its ends.
        let from_a = run.start - a;
        let (mut s0, mut s1) = (f64::NEG_INFINITY, f64::INFINITY);
        for (at_0, rate, least, most) in [
            (axis.perp_dot(from_a), axis.perp_dot(run.along), -radius, radius),
            (axis.dot(from_a), axis.dot(run.along), 0.0, a.distance(b)),
        ] {
            if rate.abs() > 1.0e-9 {
                let [u, v] = [(least - at_0) / rate, (most - at_0) / rate];
                s0 = s0.max(u.min(v));
                s1 = s1.min(u.max(v));
            } else if !(least..=most).contains(&at_0) {
                s1 = f64::NEG_INFINITY;
            }
        }
        if s0 <= s1 && s0.is_finite() {
            low = low.min(s0);
            high = high.max(s1);
        }
        (low <= high).then_some([low, high])
    }
}

impl Run {
    // Where `point` lies along the run's side, and how far beside its line.
    fn station(&self, point: DVec2) -> (f64, f64) {
        let from_start = point - self.start;
        (from_start.dot(self.along), self.along.perp_dot(from_start))
    }
}

// The fringe's width along the outline.
struct Fringe<'a> {
    hard: &'a [Hard],
    // buffers
    near: Vec<Hard>,
    breaks: Vec<f64>,
}

impl Fringe<'_> {
    // The share of its full width the fringe has at `point`. O(hard lines).
    fn share(&self, point: DVec2) -> f64 {
        self.hard.iter().map(|hard| hard.share(point)).fold(1.0, f64::min)
    }

    // Appends the stretch `from` to `to` of `run`'s side, cut where the fringe's width bends:
    // where a hard line starts and stops to bear on it and where it lies nearest. O(hard lines)
    // plus the square of those within reach.
    fn widths(&mut self, run: &Run, [from, to]: [f64; 2], full: f64, out: &mut Vec<[f64; 4]>) {
        self.near.clear();
        self.breaks.clear();
        for hard in self.hard {
            let Some([low, high]) = hard.stretch(run, hard.reach[1]) else {
                continue;
            };
            if low >= to || high <= from {
                continue;
            }
            self.near.push(*hard);
            self.breaks.extend([low, high]);
            match hard.stretch(run, hard.reach[0]) {
                Some(bare) => self.breaks.extend(bare),
                None => self.breaks.extend(hard.ends.map(|end| run.station(end).0)),
            }
        }
        self.breaks.retain(|&s| s - from > BREAK_GAP_M && to - s > BREAK_GAP_M);
        self.breaks.sort_unstable_by(f64::total_cmp);
        self.breaks.dedup_by(|later, kept| *later - *kept < BREAK_GAP_M);
        self.breaks.push(to);
        let near = &self.near;
        let width = |s: f64| {
            let point = run.start + run.along * s;
            near.iter().map(|hard| hard.share(point)).fold(1.0, f64::min) * full
        };
        let mut last = [from, width(from)];
        // A break waits until the one after it shows whether the width bends there.
        let mut waiting: Option<[f64; 2]> = None;
        for &s in &self.breaks {
            let here = [s, width(s)];
            if let Some(bend) = waiting {
                let line = last[1]
                    + (here[1] - last[1]) * (bend[0] - last[0]) / (here[0] - last[0]);
                if (bend[1] - line).abs() > BREAK_WIDTH_M {
                    out.push([last[0], bend[0], last[1], bend[1]]);
                    last = bend;
                }
            }
            waiting = Some(here);
        }
        if let Some(end) = waiting {
            out.push([last[0], end[0], last[1], end[1]]);
        }
    }
}

#[cfg(test)]
mod tests;

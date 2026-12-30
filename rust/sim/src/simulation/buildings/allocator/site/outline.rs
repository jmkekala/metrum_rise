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
//! park) is filled with the earlier surface's paving, by the ring that has the corner itself where
//! one of the two does, and else by a ring of its own. Where a bare run ends at a road, a drive's or
//! a walk's mouth, it makes an inward corner with the road's outer seam ([`add_mouths`]), whose free
//! part is its other run: the fill is the flare the drive meets the street with. A corner at a wall
//! or other paving has no such pair and stays sharp. So does one within 0.8 m of where the entrance
//! walk leaves the paving. A raised kerb changes no corner: it goes round the arc
//! ([`super::edging`]).
//!
//! **Which radius**: 0.6 m outward, 1.0 m inward, less where the arc's tangent points would lie
//! farther from the corner than what stands there (`allowed_tangent`; paving that only touches the
//! corner or a leg of a fill does not) or where a run is too short (`share_runs`): a corner may
//! take all of a run but what the corner at its far end needs, and half of it always. Where an
//! outward and an inward corner share a short run, a jog, the outward one goes first and the inward
//! arc leans on its arc (`lean`): tangent to that instead of to the jog, the two an S. All an
//! outward arc cuts off and all an inward fill adds lies within the tangent points' distance of the
//! corner, so nothing that stands on the paving loses its ground and no fill touches anything.
//! Under 0.15 m the corner stays sharp.
//!
//! **Which widths** (`Hard`): 0.2 m, on gravel 0.3 m; none along a raised kerb and where the
//! entrance walk leaves the paving, full again 0.5 m on; none within 0.1 m of a wall, full from
//! 0.35 m.
//!
//! For the site's S sides, the N paving sides, W wall sides and R road seam segments within reach
//! and P things standing on it: the sweep of the sides costs O(S x (N + W + R)); pairing E bare run
//! ends O(E^2), the mouths O(E x (R + N)) for each seam segment within a flare's reach, bounding C
//! corners O(C x (W + N + P)), the widths O(E x (W + K)) for K kerb stretches and, a run, the square
//! of the few walls and kerbs within half a metre of it. A kerbed site's rings are made twice, for
//! the kerbs to stand on and then with the fringe they leave.

use super::BuildingSiteSurfaceClient;
use super::edging::{
    CORNER_EPS_M, ENTRANCE_GAP_HALF_M, EdgeSite, EdgeStretch, MIN_STRETCH_M, PROBE_M, TAPER_M,
    bare_runs, crossing, plan,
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
// The entrance walk crosses no side it makes a smaller angle with, as its sine: where it runs along
// one, float rounding would choose the place.
pub(super) const ALONG_SINE: f64 = 0.035;
// Things are authored flush with a side, which at a turned lot lies to either side of it by
// rounding: what touches a corner's wedge within this has its [`Flush`] rule.
const WEDGE_SLACK_M: f64 = 5.0e-3;
// Two arcs whose tangent points on one side lie nearer than this meet: a run they share whole.
const MEET_M: f64 = 1.0e-3;

// The grass fringe's full width on paving and on a gravel yard, metres.
const PAVED_SOFT_M: f64 = 0.20;
const GRAVEL_SOFT_M: f64 = 0.30;
// How far from a wall the grass fringe has its full width, metres.
const WALL_SOFT_M: f32 = 0.35;
/// How far a mouth's flare reaches along the road's outer seam at most, metres: a full one where
/// the paving meets the road at 67 degrees or more. As far as the outline reads the roads and the
/// neighbours beyond a site's bounds.
pub const FLARE_REACH_M: f32 = 1.5;
// How far a flare's foot goes under the road, metres.
const FOOT_M: f64 = 0.02;
// The [`Run::side`] of a road's seam.
const SEAM: usize = usize::MAX;
// Two seam segments whose ends lie this near are one chain.
const JOIN_M: f64 = 0.01;
// How far the probed end of a bare run may lie from where its side crosses the seam, metres, at
// the flattest corner that is rounded, and with it the paving a probe finds along the seam.
const SKEW_M: f64 = PROBE_M as f64 * 2.75;
// How far from a wall it starts.
const WALL_HARD_M: f64 = 0.10;
// A kerb stretch lies this near its side's own line at most (two sides within 1 cm of one line are
// one kerb, and round an arc it is up to 2 mm off), so the fringe is 0 all along it.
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

    /// The ring as a polygon, each arc cut into chords of at most `most` radians whose ends lie on
    /// it; without an arc the ring's own points. O(points + chords).
    pub fn chords(&self, most: f64) -> impl Iterator<Item = Vector2> + '_ {
        (0..self.points.len()).flat_map(move |i| {
            let start = self.points[i];
            let arc = self.centre(i).map(|centre| {
                let centre = DVec2::from_array(centre);
                let turn = self.side_length(i) / f64::from(self.radii[i]);
                let pieces = (turn.abs() / most - 0.01).ceil().max(1.0);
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

// One bare run: a stretch of a polygon's side, in metres along it, or the free part of a road's
// seam beside a mouth of the polygon.
#[derive(Clone, Copy)]
struct Run {
    surface: usize,
    // [`SEAM`] for a road's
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

// The arc drawn at a corner.
#[derive(Clone, Copy, Debug)]
struct Bend {
    // how much of the corner's two runs it takes, from the corner on
    cuts: [f64; 2],
    // where the outline leaves the first run and joins the second; on the arc it leans on instead
    ends: [DVec2; 2],
    radius: f64,
    // the angle between its ends, radians
    sweep: f64,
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
    // of a corner two surfaces make at a corner of the polygon whose ring can draw its fill: which
    // of its runs is that surface's, and the surface and corner
    drawn_at: Option<(usize, (usize, usize))>,
    outward: bool,
    // radians
    turn: f64,
    bend: Result<Bend, Sharp>,
    // of a mouth, which of its runs is the road's seam
    seam: Option<usize>,
    // of an inward corner whose arc leans on the outward one at the far end of one of its runs:
    // which run, and that corner's `vertex`
    leans: Option<(usize, (usize, usize))>,
}

// The bare runs of a site, its corners and what its fringe keeps off beside its kerbs.
struct Plan {
    runs: Vec<Run>,
    corners: Vec<Corner>,
    hard: Vec<Hard>,
}

/// The drawn rings of `site`'s paving, whose kinds are those the game lays
/// ([`super::edging::laid_edge`]): every surface's in authored order, then the fills of the
/// corners two surfaces make. None when no side meets bare ground: the authored polygons are then
/// the outline and every edge is hard. A fill at a corner of its surface's own polygon, or of the
/// other's of the same material and edge kind, is part of that ring: an arc and, unless its next
/// side runs on in that line, a leg. What the rings draw is the same for either winding of a surface
/// and, but for the surface a fill takes, for any order of the surfaces. The module's bound.
pub fn rounded_outline(site: &EdgeSite<'_>, standing: Standing<'_>) -> Option<Vec<OutlineRing>> {
    let wound = wound(site.surfaces);
    let site = EdgeSite { surfaces: wound.as_deref().unwrap_or(site.surfaces), ..*site };
    let mut arcs = arcs(&site, standing)?;
    if site.kinds.contains(&SiteSurfaceEdge::Kerb) {
        let kerbs = plan::lay(&site, &drawn_rings(&site, &arcs, &[]));
        arcs.hard.extend(kerbs.iter().filter(|s| s.kind == SiteSurfaceEdge::Kerb).map(|kerb| Hard {
            ends: [kerb.from, kerb.to].map(|[x, z]| DVec2::new(f64::from(x), f64::from(z))),
            reach: [KERB_LINE_M, f64::from(TAPER_M)],
        }));
    }
    Some(drawn_rings(&site, &arcs, &arcs.hard))
}

/// The edges along `site`'s drawn paving ([`super::edging::plan_edges`]).
pub(super) fn laid_edges(site: &EdgeSite<'_>, standing: Standing<'_>) -> Vec<EdgeStretch> {
    let wound = wound(site.surfaces);
    let site = EdgeSite { surfaces: wound.as_deref().unwrap_or(site.surfaces), ..*site };
    arcs(&site, standing)
        .map_or_else(Vec::new, |arcs| plan::lay(&site, &drawn_rings(&site, &arcs, &[])))
}

// The corners of a site that have an arc and its bare runs without what the fills take of them:
// all its rings are drawn from but the fringe's widths.
struct Arcs {
    runs: Vec<Run>,
    // the corners two surfaces make first, then each polygon's in its own order
    corners: Vec<Corner>,
    // how many those first ones are
    fills: usize,
    hard: Vec<Hard>,
}

// The arcs of `site`, its polygons counter-clockwise; none where no side meets bare ground.
fn arcs(site: &EdgeSite<'_>, standing: Standing<'_>) -> Option<Arcs> {
    let Plan { mut runs, mut corners, hard } = runs_and_corners(site, standing);
    if runs.is_empty() {
        return None;
    }
    corners.retain(|corner| corner.bend.is_ok());
    // The corners two surfaces make first, then each polygon's in its own order.
    corners.sort_by_key(|corner| corner.vertex);
    let fills = corners.iter().take_while(|corner| corner.vertex.is_none()).count();
    // The paving under a fill has paving beyond it.
    for corner in &corners[..fills] {
        runs[corner.runs[0]].to -= corner.cut(0);
        runs[corner.runs[1]].from += corner.cut(1);
    }
    // A fill whose arc takes the whole of its surface's side ends at that side's other corner, where
    // the next side starts square to it. The surface's own ring keeps that corner, and the fill is a
    // ring of its own.
    for corner in &mut corners[..fills] {
        let whole = corner.drawn_at.is_some_and(|(own, (surface, vertex))| {
            let polygon = &site.surfaces[surface].vertices_world;
            let beside = (vertex + [polygon.len() - 1, 1][own]) % polygon.len();
            to_f64(polygon[vertex]).distance(to_f64(polygon[beside])) - corner.cut(own) < MEET_M
        });
        if whole {
            corner.drawn_at = None;
        }
    }
    Some(Arcs { runs, corners, fills, hard })
}

// The rings `arcs` make, whose fringe keeps off the lines `hard`. O(sides x corners), and the
// widths' bound.
fn drawn_rings(site: &EdgeSite<'_>, arcs: &Arcs, hard: &[Hard]) -> Vec<OutlineRing> {
    let &Arcs { ref runs, ref corners, fills, .. } = arcs;
    let mut fringe = Fringe { hard, near: Vec::new(), breaks: Vec::new() };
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
        // The fill two surfaces make that leans, along its run `jog`, on the arc at `vertex`.
        let leaning = |jog: usize, vertex: usize| {
            let key = Some((jog, (surface, vertex)));
            corners[..fills].iter().find(|c| c.leans == key)
        };
        // The fill two surfaces make at this one's corner `vertex` and beside its run `own`.
        let filled = |own: usize, vertex: usize| {
            let key = Some((own, (surface, vertex)));
            corners[..fills].iter().find(|c| c.leans.is_none() && c.drawn_at == key)
        };
        let mut ring = OutlineRing::new(surface);
        for i in 0..n {
            let next = (i + 1) % n;
            let ends = [rounded(i), rounded(next)];
            let (p, q) = (to_f64(polygon[i]), to_f64(polygon[next]));
            // Such a fill is part of this ring: from the arc on, then along the other paving to
            // its corner, a point of this side.
            let leans = [ends[0].and_then(|_| leaning(0, i)), ends[1].and_then(|_| leaning(1, next))];
            let own_fills = [filled(1, i), filled(0, next)];
            // Where the fill's leg at either end runs on straight into this side, the two are one.
            let along = (q - p).normalize_or_zero();
            let longer = [filled(0, i), filled(1, next)]
                .map(|fill| fill.filter(|c| c.leg_runs_on(along)));
            let taken = |k: usize, end: DVec2| match (leans[k], ends[k].or(own_fills[k]), longer[k]) {
                (Some(fill), ..) => end.distance(fill.at),
                (None, Some(corner), _) => corner.cut(1 - k),
                (None, None, Some(fill)) => -fill.cut(1 - k),
                (None, None, None) => 0.0,
            };
            let (first, last) = (taken(0, p), p.distance(q) - taken(1, q));
            if let Some(fill) = own_fills[0]
                && !fill.leg_runs_on(side_along(polygon, (i + n - 1) % n))
            {
                fill.push_leg(&mut ring, 0, polygon[i], &fringe, full(surface));
            }
            if let Some(corner) = ends[0].or(own_fills[0]) {
                corner.push_arc(&mut ring, &fringe, full(surface));
            }
            if let Some(fill) = leans[0] {
                fill.push_arc(&mut ring, &fringe, full(surface));
                fill.push_leg(&mut ring, 1, to_f32(fill.at), &fringe, full(surface));
            }
            // Arcs that take the whole side leave nothing straight of it.
            let whole = (0..2).all(|k| ends[k].or(own_fills[k]).is_none());
            let straight = whole || last - first > MEET_M;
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
                let start = match (leans[0], ends[0].or(own_fills[0]).or(longer[0])) {
                    (Some(fill), _) => to_f32(fill.at),
                    (None, Some(corner)) => corner.end(1),
                    (None, None) => polygon[i],
                };
                ring.push_side(start, 0.0, &widths);
            }
            if let Some(fill) = leans[1] {
                fill.push_leg(&mut ring, 0, to_f32(fill.at), &fringe, full(surface));
                fill.push_arc(&mut ring, &fringe, full(surface));
            }
            if let Some(fill) = own_fills[1] {
                fill.push_arc(&mut ring, &fringe, full(surface));
                if !fill.leg_runs_on(side_along(polygon, next)) {
                    fill.push_leg(&mut ring, 1, polygon[next], &fringe, full(surface));
                }
            }
        }
        rings.push(ring);
    }
    for corner in corners[..fills].iter().filter(|c| c.leans.is_none() && c.drawn_at.is_none()) {
        let surface = corner.runs.map(|run| runs[run].surface);
        let surface = surface[0].min(surface[1]);
        let mut ring = OutlineRing::new(surface);
        corner.push_arc(&mut ring, &fringe, full(surface));
        corner.push_leg(&mut ring, 1, to_f32(corner.at), &fringe, full(surface));
        corner.push_leg(&mut ring, 0, to_f32(corner.at), &fringe, full(surface));
        rings.push(ring);
    }
    rings.iter_mut().for_each(OutlineRing::seal);
    rings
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

// The unit direction of side `i` of `polygon`.
fn side_along(polygon: &[Vector2], i: usize) -> DVec2 {
    (to_f64(polygon[(i + 1) % polygon.len()]) - to_f64(polygon[i])).normalize_or_zero()
}

// Twice the signed area of `polygon`, positive counter-clockwise, summed from its first corner:
// far out in the world the products of whole coordinates would round a small walk's area away.
fn twice_area(polygon: &[Vector2]) -> f32 {
    polygon
        .windows(2)
        .map(|side| local_cross(polygon[0], side[0], side[1]))
        .sum()
}

// The runs and corners of `site`, its polygons counter-clockwise, and what its fringe keeps off
// beside its kerbs, which stand on the rings these make.
fn runs_and_corners(site: &EdgeSite<'_>, standing: Standing<'_>) -> Plan {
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
            // A walk along a side leaves the paving at that side's end, not somewhere on it.
            let across = |[door, front]: &[Vector2; 2]| {
                let way = (to_f64(*front) - to_f64(*door)).normalize_or_zero();
                along.perp_dot(way).abs() > ALONG_SINE
            };
            let door = walk.filter(across).and_then(|[door, front]| {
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
    for wall in site.walls {
        hard.extend((0..wall.len()).map(|i| Hard {
            ends: [wall[i], wall[(i + 1) % wall.len()]].map(to_f64),
            reach: [WALL_HARD_M, f64::from(WALL_SOFT_M)],
        }));
    }
    let mut corners = pair_ends(site, &mut runs, &ends);
    add_mouths(site, standing.lot, &mut runs, &ends, &mut corners);
    for corner in &mut corners {
        corner.bend = wanted_tangent(corner, &runs, &doors, site, standing)
            .map(|tangent| corner.plain_bend(tangent));
    }
    share_runs(&mut corners, &runs);
    Plan { runs, corners, hard }
}

// The one other end within `CORNER_EPS_M` of end `i`, or a tie's width more: packs overlap two
// pavings by just that. None with none or with several. O(ends).
fn partner(ends: &[RunEnd], i: usize) -> Option<usize> {
    let most = f64::from(CORNER_EPS_M) + TIE_SLACK_M;
    let mut near =
        (0..ends.len()).filter(|&j| j != i && ends[j].point.distance(ends[i].point) <= most);
    near.next().filter(|_| near.next().is_none())
}

// The corners where exactly two bare runs end, without their radius yet; the runs of a corner two
// surfaces make then end where their lines cross. Quadratic in the ends.
fn pair_ends(site: &EdgeSite<'_>, runs: &mut [Run], ends: &[RunEnd]) -> Vec<Corner> {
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
        // The fill is the earlier surface's paving, or the other's where the two look the same. Not
        // where the lines cross off the polygon's corner: the fill's leg ends in it.
        let look = |k: usize| (site.surfaces[surfaces[k]].material, site.kinds.get(surfaces[k]));
        let first = usize::from(surfaces[1] < surfaces[0]);
        let drawn_at = [first, 1 - first]
            .into_iter()
            .filter(|&k| vertex.is_none() && (k == first || look(0) == look(1)))
            .filter(|&k| at.distance([a, b][k].point) < MEET_M)
            .find_map(|k| Some((k, (surfaces[k], [a, b][k].vertex?))));
        corners.push(Corner {
            at,
            before,
            after,
            runs: [a.run, b.run],
            vertex: vertex.map(|v| (surfaces[0], v)),
            drawn_at,
            seam: None,
            outward: turn > 0.0,
            turn: turn.abs(),
            bend: Err(Sharp::Turn),
            leans: None,
        });
    }
    corners
}

// Where a bare run ends at a road's outer seam.
struct Mouth {
    // its place among the ends
    end: usize,
    // where the run's line crosses the seam's
    at: DVec2,
    // the seam's unit direction away from the paving
    along: DVec2,
    // how much of the seam is free that way, metres
    free: f64,
}

// Appends the corners between a bare run and the road's outer seam it ends at, and the seam's free
// part as their other run: up to the next paving on it, to where the seam leaves the crossed
// segment's line by `CORNER_EPS_M`, to a side line of the lot, or [`FLARE_REACH_M`]. Two mouths that
// face each other over one straight stretch share it as a run ([`Shares`]); over a bent one each has
// half. O(ends x (seam segments + paving sides)) for each segment within the reach.
fn add_mouths(
    site: &EdgeSite<'_>,
    lot: Option<[Vector2; 4]>,
    runs: &mut Vec<Run>,
    ends: &[RunEnd],
    corners: &mut Vec<Corner>,
) {
    let alone = |i: usize| {
        let near = |j: usize| ends[j].point.distance(ends[i].point) <= f64::from(CORNER_EPS_M);
        (0..ends.len()).all(|j| j == i || !near(j))
    };
    let mut mouths: Vec<Mouth> = (0..ends.len())
        .filter(|&i| alone(i))
        .filter_map(|i| mouth(site, lot, &runs[ends[i].run], ends[i], i))
        .collect();
    let arrives = |mouth: &Mouth| ends[mouth.end].arrives;
    // The mouth each faces over one straight stretch, and how long that is.
    let facing: Vec<Option<(usize, f64)>> = (mouths.iter())
        .map(|a| {
            let over = |b: &Mouth| {
                let way = b.at - a.at;
                let length = way.dot(a.along);
                (arrives(a) != arrives(b)
                    && a.along.dot(b.along) < -0.99
                    && a.along.perp_dot(way).abs() <= f64::from(CORNER_EPS_M)
                    && length > 0.0
                    && length < a.free.min(b.free) + SKEW_M)
                    .then_some(length)
            };
            let faced = mouths.iter().enumerate().filter_map(|(j, b)| Some((j, over(b)?)));
            faced.min_by(|x, y| x.1.total_cmp(&y.1))
        })
        .collect();
    let shared = |i: usize| facing[i].filter(|&(j, _)| facing[j].is_some_and(|(k, _)| k == i));
    for i in 0..mouths.len() {
        for j in i + 1..mouths.len() {
            let apart = mouths[i].at.distance(mouths[j].at);
            if arrives(&mouths[i]) != arrives(&mouths[j])
                && mouths[i].along.dot(mouths[j].at - mouths[i].at) > 0.0
                && shared(i).is_none_or(|(k, _)| k != j)
                && mouths[i].free + mouths[j].free > apart
            {
                mouths[i].free = mouths[i].free.min(apart * 0.5);
                mouths[j].free = mouths[j].free.min(apart * 0.5);
            }
        }
    }
    let mut seam_runs: Vec<Option<usize>> = vec![None; mouths.len()];
    for (i, mouth) in mouths.iter().enumerate() {
        let &RunEnd { run, arrives, vertex, point } = &ends[mouth.end];
        let Run { surface, start, along, .. } = runs[run];
        let station = (mouth.at - start).dot(along);
        if arrives {
            runs[run].to = station;
        } else {
            runs[run].from = station;
        }
        let other = shared(i);
        let seam = other.and_then(|(j, _)| seam_runs[j]).unwrap_or_else(|| {
            // It runs as the outline does: on from an arriving side, up to a leaving one.
            let length = other.map_or(mouth.free, |(_, length)| length);
            let along = if arrives { mouth.along } else { -mouth.along };
            let start = if arrives { mouth.at } else { mouth.at - along * length };
            runs.push(Run { surface, side: SEAM, start, along, from: 0.0, to: length });
            runs.len() - 1
        });
        seam_runs[i] = Some(seam);
        let (before, after) = if arrives { (along, mouth.along) } else { (-mouth.along, along) };
        corners.push(Corner {
            at: mouth.at,
            before,
            after,
            runs: if arrives { [run, seam] } else { [seam, run] },
            vertex: None,
            drawn_at: vertex
                .filter(|_| mouth.at.distance(point) < MEET_M)
                .map(|v| (usize::from(!arrives), (surface, v))),
            seam: Some(usize::from(arrives)),
            outward: false,
            turn: before.angle_to(after).abs(),
            bend: Err(Sharp::Turn),
            leans: None,
        });
    }
}

// The mouth at `end`, number `index`, of `run`; none where no seam passes there or one runs nearly
// along the side. O(seam segments + paving sides) for each segment within the reach.
fn mouth(
    site: &EdgeSite<'_>,
    lot: Option<[Vector2; 4]>,
    run: &Run,
    end: RunEnd,
    index: usize,
) -> Option<Mouth> {
    let eps = f64::from(CORNER_EPS_M);
    // The bare ground lies right of the run.
    let bare = -run.along.perp();
    let station = (end.point - run.start).dot(run.along);
    // The crossed segment, its direction away from the paving: the one it lies on or starts.
    let mut crossed: Option<(f64, [DVec2; 2], DVec2, DVec2)> = None;
    for seam in site.road_seams {
        let [mut a, mut b] = seam.map(to_f64);
        if (b - a).dot(bare) < 0.0 {
            std::mem::swap(&mut a, &mut b);
        }
        let along = (b - a).normalize_or_zero();
        let sine = run.along.perp_dot(along);
        if sine.abs() < LEAST_TURN_DEG.to_radians().sin() {
            continue;
        }
        let at = run.start + run.along * ((a - run.start).perp_dot(along) / sine);
        // The probe that found the end runs beside the side: a slanted seam cuts it elsewhere.
        let off = ((at - run.start).dot(run.along) - station).abs();
        let slant = f64::from(PROBE_M) * (run.along.dot(along) / sine).abs();
        let on = (at - a).dot(along);
        if off <= eps + slant
            && (-eps..a.distance(b) - eps).contains(&on)
            && crossed.is_none_or(|(least, ..)| off < least)
        {
            crossed = Some((off, [a, b], along, at));
        }
    }
    let (_, [_, last], along, at) = crossed?;
    let mut free = f64::from(FLARE_REACH_M);
    if let Some(lot) = lot {
        free = free.min(lot_room(&lot, at, along));
    }
    free = free.min(seam_room(site.road_seams, at, along, last, free));
    let back = if end.arrives { -run.along } else { run.along };
    Some(Mouth { end: index, at, along, free: paving_room(site, at, along, back, free) })
}

// How far from `at` along the unit `along` the chain of `seams` through `last`, a point of it on
// that way, stays within `CORNER_EPS_M` of the line, or `most`. O(seams) a segment on the way.
fn seam_room(seams: &[[Vector2; 2]], at: DVec2, along: DVec2, last: DVec2, most: f64) -> f64 {
    let eps = f64::from(CORNER_EPS_M);
    let ahead = |p: DVec2| ((p - at).dot(along), along.perp_dot(p - at));
    let mut here = last;
    loop {
        let (far, off) = ahead(here);
        if far >= most {
            return most;
        }
        // On along the chain; a segment two pieces share comes twice.
        let next = (seams.iter())
            .flat_map(|&[a, b]| [[a, b], [b, a]])
            .map(|ends| ends.map(to_f64))
            .find(|[a, b]| a.distance(here) <= JOIN_M && ahead(*b).0 > far + JOIN_M);
        let Some([_, next]) = next else { return far };
        let (next_far, next_off) = ahead(next);
        if next_off.abs() > eps {
            let bound = eps.copysign(next_off);
            return most.min(far + (next_far - far) * ((bound - off) / (next_off - off)).max(0.0));
        }
        here = next;
    }
}

// How far from `at` along the unit `along` of a road's seam the lot goes: to the side lines, the
// two more across the seam than along it, carried on to the road. The front line, which a mouth
// lies on or beyond, is no bound. O(1).
fn lot_room(lot: &[Vector2; 4], at: DVec2, along: DVec2) -> f64 {
    let corners = lot.map(to_f64);
    let centre = corners.iter().sum::<DVec2>() * 0.25;
    let mut room = f64::INFINITY;
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        let side = (b - a).normalize_or_zero();
        if side.dot(along).abs() > std::f64::consts::FRAC_1_SQRT_2 {
            continue;
        }
        let inward = side.perp() * side.perp_dot(centre - a).signum();
        let (inside, rate) = (inward.dot(at - a), inward.dot(along));
        if rate < 0.0 {
            room = room.min(inside.max(0.0) / -rate);
        } else if inside < -f64::from(CORNER_EPS_M) {
            room = 0.0;
        }
    }
    room
}

// How far from `at` along the unit `along` of a road's seam no paving reaches the road beside it,
// probed as [`bare_runs`] does, or `most`; the mouth's own side runs from `at` along the unit
// `back`. O(paving sides).
fn paving_room(site: &EdgeSite<'_>, at: DVec2, along: DVec2, back: DVec2, most: f64) -> f64 {
    let off = along.perp() * along.perp_dot(back).signum();
    let probe = f64::from(PROBE_M);
    // Its own side crosses the probe's line here, and the ground beyond is bare.
    let own = back.dot(along) / back.dot(off) * probe;
    let first = own.max(0.0) + f64::from(CORNER_EPS_M);
    let line = at + off * probe;
    let mut room = most;
    let own_site = site.surfaces.iter().map(|s| &s.vertices_world[..]);
    for polygon in own_site.chain(site.other_paving.iter().copied()) {
        if holds(polygon, line + along * first) {
            return 0.0;
        }
        for i in 0..polygon.len() {
            let ends = [polygon[i], polygon[(i + 1) % polygon.len()]].map(|p| to_f64(p) - line);
            let [u, v] = ends.map(|p| along.perp_dot(p));
            if (u > 0.0) != (v > 0.0) {
                let t = (ends[0] + (ends[1] - ends[0]) * (u / (u - v))).dot(along);
                if t > first {
                    room = room.min(t);
                }
            }
        }
    }
    room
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
    let at_door = |&(run, door): &(usize, DVec2)| {
        let half = f64::from(ENTRANCE_GAP_HALF_M) - WEDGE_SLACK_M;
        corner.runs.contains(&run) && corner.at.distance(door) < half
    };
    if !(LEAST_TURN_DEG..=MOST_TURN_DEG).contains(&corner.turn.to_degrees()) {
        Err(Sharp::Turn)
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
        // A mouth's seam run ends at the lot's line already.
        if let Some(lot) = standing.lot.filter(|_| corner.seam.is_none()) {
            let line = (0..4)
                .map(|i| segment_distance(corner.at, [lot[i], lot[(i + 1) % 4]].map(to_f64)));
            tangent = line.fold(tangent, f64::min);
        }
    }
    if tangent < corner.least_tangent() { Err(Sharp::Standing) } else { Ok(tangent) }
}

// The corners whose arcs share runs, each named by its index, its runs by 0 and 1 as in
// [`Corner::runs`].
struct Shares {
    // a run's length
    lengths: Vec<f64>,
    // the corner at a run's start and at its end that wants an arc
    at_ends: Vec<[Option<usize>; 2]>,
    // what each corner wants of its runs, 0 for a sharp one, and that cut to their lengths
    wants: Vec<f64>,
    needs: Vec<f64>,
    // what each gets
    takes: Vec<f64>,
}

impl Shares {
    fn new(corners: &[Corner], runs: &[Run]) -> Self {
        let lengths: Vec<f64> = runs.iter().map(|run| run.to - run.from).collect();
        let wants: Vec<f64> = corners.iter().map(|c| c.bend.map_or(0.0, |b| b.cuts[0])).collect();
        let mut at_ends = vec![[None; 2]; runs.len()];
        for (i, corner) in corners.iter().enumerate().filter(|(i, _)| wants[*i] > 0.0) {
            at_ends[corner.runs[0]][1] = Some(i);
            at_ends[corner.runs[1]][0] = Some(i);
        }
        let need = |(corner, want): (&Corner, &f64)| {
            corner.runs.iter().map(|&run| lengths[run]).fold(*want, f64::min)
        };
        let needs = corners.iter().zip(&wants).map(need).collect();
        Self { lengths, at_ends, takes: vec![0.0; wants.len()], wants, needs }
    }

    fn length(&self, corner: &Corner, k: usize) -> f64 {
        self.lengths[corner.runs[k]]
    }

    // The corner at the far end of run `k` of `corner`: the run's start for its first run, the
    // run's end for its second.
    fn beside(&self, corner: &Corner, k: usize) -> Option<usize> {
        self.at_ends[corner.runs[k]][k]
    }

    // What `corner` may take of its run `k`: all but what the corner at the far end needs, and
    // half of it always.
    fn share(&self, corner: &Corner, k: usize) -> f64 {
        let (length, other) = (self.length(corner, k), self.beside(corner, k));
        (length * 0.5).max(length - other.map_or(0.0, |j| self.needs[j]))
    }

    // What the inward corner `i` that leans may take of its other run `k`. Its arc reaches farther
    // there than the corner needs, which is all that another inward one at the run's far end leaves
    // it; two that lean, so `tight`, have half each at most.
    fn beside_a_lean(&self, corners: &[Corner], i: usize, k: usize, tight: &[[bool; 2]]) -> f64 {
        let Some(j) = self.beside(&corners[i], k).filter(|&j| !corners[j].outward) else {
            return f64::INFINITY;
        };
        let length = self.length(&corners[i], k);
        let sure = self.needs[i].max(length - self.needs[j]);
        if tight[j] == [false; 2] { sure } else { sure.min(length * 0.5) }
    }
}

// Cuts what the corners want to what their runs hold (the module's "Which radius"). Two outward or
// two inward corners share a run by [`Shares::share`]. An outward one takes what it wants of a run
// it has with an inward one; that one takes the rest, and where it wants more, it leans on the
// outward arc ([`lean`]). A corner has at most one leaning pair: two at one corner, and a pair for
// which there is no such arc, share their runs as two of a kind do. Every step reads what the
// corners want or what a whole step before it settled, so nothing depends on an order.
// O(corners + runs).
fn share_runs(corners: &mut [Corner], runs: &[Run]) {
    let mut shares = Shares::new(corners, runs);
    let wants = |i: &usize| corners[*i].bend.is_ok();
    let outward: Vec<usize> = (0..corners.len()).filter(wants).filter(|&i| corners[i].outward).collect();
    let inward: Vec<usize> = (0..corners.len()).filter(wants).filter(|&i| !corners[i].outward).collect();
    for &i in &outward {
        let corner = &corners[i];
        let limit = |k: usize| match shares.beside(corner, k) {
            Some(j) if corners[j].outward => shares.share(corner, k),
            _ => shares.length(corner, k),
        };
        let take = shares.wants[i].min(limit(0)).min(limit(1));
        shares.takes[i] = if take < corner.least_tangent() { 0.0 } else { take };
    }
    // The runs, by both their corners, that an outward arc leaves an inward one too little of. One
    // too small to be drawn leaves it all.
    let mut tight = vec![[false; 2]; corners.len()];
    for &i in &inward {
        for k in 0..2 {
            let outer = shares.beside(&corners[i], k).filter(|&j| corners[j].outward);
            if let Some(j) = outer.filter(|&j| shares.takes[j] > 0.0)
                && shares.wants[i] - (shares.length(&corners[i], k) - shares.takes[j]) > MEET_M
            {
                tight[i][k] = true;
                tight[j][1 - k] = true;
            }
        }
    }
    let twice = |i: usize| tight[i] == [true; 2];
    for &j in &outward {
        for k in (0..2).filter(|&k| tight[j][k]) {
            let i = shares.beside(&corners[j], k).expect("a tight run has two corners");
            if twice(i) || twice(j) {
                shares.takes[j] = shares.takes[j].min(shares.share(&corners[j], k));
            }
        }
    }
    let mut leaning = Vec::new();
    for &i in &inward {
        let corner = &corners[i];
        let room = |k: usize| match shares.beside(corner, k) {
            Some(j) if corners[j].outward && !(tight[i][k] && (twice(i) || twice(j))) => {
                shares.length(corner, k) - shares.takes[j]
            }
            _ => shares.share(corner, k),
        };
        let rooms = [room(0), room(1)];
        shares.takes[i] = shares.wants[i].min(rooms[0]).min(rooms[1]);
        let Some(jog) = (0..2).find(|&k| tight[i][k] && !twice(i)) else { continue };
        let j = shares.beside(corner, jog).expect("a tight run has two corners");
        // How far it may reach along its other run.
        let most = shares.wants[i].min(rooms[1 - jog]).min(shares.beside_a_lean(corners, i, 1 - jog, &tight));
        if twice(j) || most - rooms[jog] <= MEET_M {
            continue;
        }
        let bend = corners[j].plain_bend(shares.takes[j]);
        if let Some(bends) = lean(corner, jog, rooms[jog], &corners[j], &bend, most) {
            leaning.push(([i, j], jog, bends));
        } else {
            shares.takes[i] = most.min(shares.share(corner, jog));
            let left = shares.share(&corners[j], 1 - jog);
            shares.takes[j] = shares.takes[j].min(left);
        }
    }
    for (corner, &take) in corners.iter_mut().zip(&shares.takes) {
        if corner.bend.is_ok() {
            let long = take >= corner.least_tangent();
            corner.bend = if long { Ok(corner.plain_bend(take)) } else { Err(Sharp::ShortRun) };
        }
    }
    for ([i, j], jog, [inner, outer]) in leaning {
        corners[i].leans = corners[j].vertex.map(|vertex| (jog, vertex));
        corners[i].bend = Ok(inner);
        corners[j].bend = Ok(outer);
    }
}

// The arc of the inward corner `inner`, tangent to its other run and, from outside, to the arc
// `bend` of the outward corner `outer` at the far end of its run `jog`, whose arc leaves `room` of
// that run; and what it leaves of `bend`. Its radius is the aim's, or the one that reaches `most`
// along the other run where the aim's reaches farther. None where no circle does, or where nothing
// would be left of the outward arc.
//
// Inside the outward corner's wedge the ground beyond the new circle lies outside the other, so it
// is some of what `bend` cut off already. Beyond the jog's line the paving added lies within the
// reach along the other run, no farther than the plain arc's. And `most` is more than `room`: a
// plain arc of that reach would touch the jog's line short of the outward arc, so the circle that
// touches this arc is no smaller. O(1).
fn lean(
    inner: &Corner,
    jog: usize,
    room: f64,
    outer: &Corner,
    bend: &Bend,
    most: f64,
) -> Option<[Bend; 2]> {
    // Away from the corner along its other run, and from that run to the bare ground on its right.
    let far = [-inner.before, inner.after][1 - jog];
    let bare = -[inner.before, inner.after][1 - jog].perp();
    let outer_centre = bend.ends[0] + outer.before.perp() * bend.radius;
    let from_outer = inner.at - outer_centre;
    // The centre lies `reach` along the other run and the radius off it, and the two radii's sum
    // from the outward arc's: a quadratic in `reach`, whose far root is the circle beside the jog.
    let mut radius = INWARD_RADIUS_M;
    let at_corner = from_outer + bare * radius;
    let half = far.dot(at_corner);
    let sum = bend.radius + radius;
    let root = half * half - (at_corner.length_squared() - sum * sum);
    if root < 0.0 {
        return None;
    }
    let mut reach = root.sqrt() - half;
    if reach > most {
        // The other way round: linear in the radius.
        reach = most;
        let touch = from_outer + far * reach;
        radius = (touch.length_squared() - bend.radius * bend.radius)
            / (2.0 * (bend.radius - bare.dot(touch)));
    }
    // A denominator of the wrong sign, or 0, gives no radius in range.
    if !(LEAST_RADIUS_M - TIE_SLACK_M..=INWARD_RADIUS_M).contains(&radius) || reach <= 0.0 {
        return None;
    }
    let touch = inner.at + far * reach;
    let centre = touch + bare * radius;
    let spoke = (centre - outer_centre).normalize_or_zero();
    let joint = outer_centre + spoke * bend.radius;
    // The outline runs round the outward arc's centre by a left turn, and leaves it at the joint
    // or joins it there.
    let kept = bend.ends[jog] - outer_centre;
    let left = if jog == 0 { kept.angle_to(spoke) } else { spoke.angle_to(kept) };
    if !(MEET_M / bend.radius..=bend.sweep).contains(&left) {
        return None;
    }
    let mut ends = [touch; 2];
    ends[jog] = joint;
    let mut cuts = [reach; 2];
    cuts[jog] = room;
    let mut outer_ends = bend.ends;
    outer_ends[1 - jog] = joint;
    Some([
        Bend { cuts, ends, radius, sweep: spoke.angle_to(bare).abs() },
        Bend { ends: outer_ends, sweep: left, ..*bend },
    ])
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
    // How much of its runs `k` the arc takes, metres; 0 for a sharp corner.
    fn cut(&self, k: usize) -> f64 {
        self.bend.map_or(0.0, |bend| bend.cuts[k])
    }

    // Where its arc starts and ends, as the rings store it; the corner of a sharp one.
    fn end(&self, k: usize) -> Vector2 {
        to_f32(self.bend.map_or(self.at, |bend| bend.ends[k]))
    }

    // The arc tangent to both its runs `tangent` from the corner.
    fn plain_bend(&self, tangent: f64) -> Bend {
        Bend {
            cuts: [tangent; 2],
            ends: [-self.before, self.after].map(|away| self.at + away * tangent),
            radius: tangent / (self.turn * 0.5).tan(),
            sweep: self.turn,
        }
    }

    // Whether the leg of a fill drawn by the ring of one of its surfaces ([`Self::drawn_at`]), which
    // lies on the other's side, runs on in the line of that ring's next side `along`, or the one
    // before it: it leaves the line by under a millimetre. O(1).
    fn leg_runs_on(&self, along: DVec2) -> bool {
        let Some((own, _)) = self.drawn_at.filter(|_| self.seam.is_none()) else { return false };
        // From the arc to the corner, or from the corner to the arc.
        let leg = [-self.after, -self.before][own] * self.cut(1 - own);
        leg.dot(along) > 0.0 && leg.perp_dot(along).abs() < MEET_M
    }

    // The tangent of the smallest arc drawn.
    fn least_tangent(&self) -> f64 {
        (LEAST_RADIUS_M - TIE_SLACK_M) * (self.turn * 0.5).tan()
    }

    // Appends the arc as one side, bare along its whole length; nothing for a sharp corner. O(the
    // fringe's hard lines).
    fn push_arc(&self, ring: &mut OutlineRing, fringe: &Fringe<'_>, full: f64) {
        let Ok(bend) = &self.bend else { return };
        let [a, b] = [0, 1].map(|k| fringe.share(to_f64(self.end(k))) * full);
        let signed = if self.outward { bend.radius } else { -bend.radius };
        ring.push_side(self.end(0), signed as f32, &[[0.0, bend.radius * bend.sweep, a, b]]);
    }

    // Appends the sides between the arc's end `k` and the corner, `corner` as the ring has it, in
    // the outline's order: from the corner on before the arc, from the arc on after it. Along a
    // road's seam the flare's foot goes `FOOT_M` under the road before it: past the foot, where the
    // seam bends away or the ground is read on, the paving then ends at an edge across the seam. The
    // arc alone, tangent to the seam, would leave that ground on its paving's side. The edge leans
    // back by a twentieth: square to the seam it would tie with the arc along the seam's own line,
    // where rounding picks one of the two.
    fn push_leg(
        &self,
        ring: &mut OutlineRing,
        k: usize,
        corner: Vector2,
        fringe: &Fringe<'_>,
        full: f64,
    ) {
        let foot = self.end(k);
        if k == 0 {
            ring.push_side(corner, 0.0, &[]);
        }
        if self.seam == Some(k) {
            // The road lies left of the outline's way along the seam.
            let along = [self.before, self.after][k];
            let on = [-along, along][k];
            let down = (along.perp() - on * 0.05) * FOOT_M;
            let under = to_f32(to_f64(foot) + down);
            let width = fringe.share(to_f64(foot)) * full;
            ring.push_side([under, foot][k], 0.0, &[[0.0, down.length(), width, width]]);
            if k == 1 {
                ring.push_side(under, 0.0, &[]);
            }
        } else if k == 1 {
            ring.push_side(foot, 0.0, &[]);
        }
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

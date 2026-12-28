// SPDX-License-Identifier: GPL-3.0-or-later

//! The rounded outline of a site's paving (`RENDER-108`, `docs/asset_editor.md` "Paving edges"):
//! the authored surfaces with the corners on bare ground rounded, as rings the ground's shader
//! can draw. The same geometry inputs serve the kerb planner.
//!
//! **Which corners.** Where two bare runs of the paving's sides (the kerb planner's rules 1 to 3,
//! [`bare_runs`]; of 0.3 m or more, as it lays them) end at one point on lines that turn by 20 to 150 degrees: the corners the
//! planner mitres today. A corner of one polygon is replaced by its arc's points; an inward
//! corner two surfaces make (a drive against a car park) is filled by a ring of its own, the
//! earlier surface's. A corner at a wall, a road or other paving has no such pair and stays
//! sharp, as does one of a surface without a kerb or stone row, whose coarse arc nothing hides.
//!
//! **Which radius** ([`allowed_radius`]): 1 m where the runs, walls and outward corners' parking places leave room,
//! else at most 0.5 m, under 0.3 m none: the ground cannot draw a radius between the two classes
//! in cuts of 0.7 m.
//!
//! **The ground's cuts** ([`arc_points`]) are the fewest whose line stays under the kerb, which
//! stands on the paving's side of the true arc: corners on an outward arc, tangents to an inward
//! one, so the paving never shows beyond the kerb's outer face. At a right angle one cut, two on
//! an outward arc of 1 m.
//!
//! Each of the site's S sides collects cuts from N paving sides, W wall sides and R road seam
//! segments. For I split intervals in total and Q work per road probe, the sweep costs
//! O(S x (N + W + R) + I x (log I + N + W + Q)). Pairing E bare run ends costs O(E^2);
//! bounding C joined corners by the walls and P parking places costs O(C x (W + P)).

use super::BuildingSiteSurfaceClient;
use super::edging::{CORNER_EPS_M, EdgeSite, KERB_WIDTH_M, MIN_STRETCH_M, bare_runs};
use super::geometry::{local_cross, point_in_polygon_slice};
use crate::assets::SiteSurfaceEdge;
use crate::simulation::buildings::allocator::Building;
use crate::simulation::core::handles::Handle;
use godot::prelude::Vector2;
use std::sync::Arc;

/// The radius of a corner with room for it, metres.
const WIDE_RADIUS_M: f32 = 1.0;
/// The largest radius of any other corner, metres.
const SMALL_RADIUS_M: f32 = 0.5;
/// The smallest radius worth drawing, metres.
const LEAST_RADIUS_M: f32 = 0.3;
// How far a radius may miss a class's bound and still take it, metres: a run of exactly 3 m
// measures a little under or over by where in the world it lies.
const RADIUS_SLACK_M: f32 = 0.01;
// The lower bound can itself be a tie (a 0.88 m run at a right angle). Allow for world-space
// roundoff in the transformed run and its turn independently of the radius class allowance.
const LEAST_RADIUS_TIE_SLACK_M: f32 = 0.001;
// The turns that are rounded, degrees.
const LEAST_TURN_DEG: f32 = 20.0;
const MOST_TURN_DEG: f32 = 150.0;
// The straight kerb pieces of an arc: an inward arc's pieces cut inside it, so the kerb's paving
// side stands that much nearer the arc's centre than its width says.
const KERB_PIECES: f32 = 4.0;

/// One ring of a site's drawn paving, counter-clockwise in x-z.
#[derive(Clone, Debug)]
pub(crate) struct OutlineRing {
    /// The authored surface whose material and edge kind it takes.
    pub(crate) surface: usize,
    /// Its corners.
    pub(crate) points: Vec<Vector2>,
    /// Per side (side `i` from point `i` to the next) the radius of the arc it stands for,
    /// metres: 0 on a straight side; positive for a chord of an outward arc, both ends on the
    /// arc and its centre in the paving; negative for an inward arc, which the side touches at
    /// its middle, the centre on the bare ground.
    pub(crate) radii: Vec<f32>,
}

impl PartialEq for OutlineRing {
    fn eq(&self, other: &Self) -> bool {
        let bits = |p: &Vector2| [p.x.to_bits(), p.y.to_bits()];
        self.surface == other.surface
            && self.points.iter().map(bits).eq(other.points.iter().map(bits))
            && self.radii.iter().map(|r| r.to_bits()).eq(other.radii.iter().map(|r| r.to_bits()))
    }
}

/// One site's drawn paving before a road edit, identified by stable handle.
pub(crate) type PreviousOutline = (Handle<Building>, Option<Arc<[OutlineRing]>>);

/// Why a corner between two bare runs stays sharp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Sharp {
    /// A surface there has no kerb or stone row.
    NoEdge,
    /// It turns by less than 20 or more than 150 degrees.
    Turn,
    /// A bare run is too short for an arc of 0.3 m.
    ShortRun,
    /// A parking place lies nearer than an arc of 0.3 m.
    Place,
    /// A wall lies nearer than an arc of 0.3 m.
    Wall,
    /// Two surfaces make it and it is no inward corner.
    TwoSurfaces,
}

// One end of a bare run.
#[derive(Clone, Copy)]
struct RunEnd {
    surface: usize,
    // the polygon's corner the end reaches, if it does
    vertex: Option<usize>,
    point: Vector2,
    // the unit direction along the run, away from the end
    along: Vector2,
    length: f32,
    // whether the outline, the paving on its left, arrives here along the run
    arrives: bool,
}

// A corner between two bare runs: the outline arrives along the first and leaves along the second.
struct Corner {
    at: Vector2,
    runs: [RunEnd; 2],
    outward: bool,
    // radians
    turn: f32,
    radius: Result<f32, Sharp>,
}

impl Corner {
    // The surface and the corner of its polygon that both runs reach; none for a corner two
    // surfaces make.
    fn vertex(&self) -> Option<(usize, usize)> {
        let [a, b] = &self.runs;
        let shared = a.vertex.filter(|_| a.surface == b.surface && a.vertex == b.vertex)?;
        Some((a.surface, shared))
    }
}

/// The drawn rings of `site`'s paving with the parking places and loading bays `places`: every
/// surface's in authored order, then the fills of the corners two surfaces make. None when no
/// corner is rounded: the authored polygons are then the outline, bit for bit. The rings are the
/// same for either winding of a surface and, but for the surface a fill takes, for any order of
/// the surfaces. The module's bound.
pub(crate) fn rounded_outline(
    site: &EdgeSite<'_>,
    places: &[[Vector2; 4]],
) -> Option<Vec<OutlineRing>> {
    if site.kinds.iter().all(|&kind| kind == SiteSurfaceEdge::None) {
        return None;
    }
    let wound = wound(site.surfaces);
    let site = EdgeSite {
        surfaces: wound.as_deref().unwrap_or(site.surfaces),
        ..*site
    };
    let corners = bare_corners(&site, places);
    let mut rounded: Vec<(&Corner, f32)> = corners
        .iter()
        .filter_map(|corner| Some((corner, corner.radius.ok()?)))
        .collect();
    if rounded.is_empty() {
        return None;
    }
    // The corners two surfaces make first, then each polygon's in its own order.
    rounded.sort_by_key(|(corner, _)| corner.vertex());
    let mut rings = Vec::with_capacity(site.surfaces.len());
    for (surface, polygon) in site.surfaces.iter().map(|s| &s.vertices_world).enumerate() {
        if polygon.len() < 3 {
            continue;
        }
        let mut ring = OutlineRing {
            surface,
            points: Vec::new(),
            radii: Vec::new(),
        };
        for (vertex, &point) in polygon.iter().enumerate() {
            match rounded.binary_search_by_key(&Some((surface, vertex)), |(c, _)| c.vertex()) {
                Ok(found) => arc_points(rounded[found].0, rounded[found].1, &mut ring),
                Err(_) => ring.points.push(point),
            }
            ring.radii.resize(ring.points.len(), 0.0);
        }
        rings.push(ring);
    }
    for &(corner, radius) in rounded.iter().take_while(|(c, _)| c.vertex().is_none()) {
        let surface = corner.runs[0].surface.min(corner.runs[1].surface);
        let mut ring = OutlineRing {
            surface,
            points: Vec::new(),
            radii: Vec::new(),
        };
        arc_points(corner, radius, &mut ring);
        ring.points.push(corner.at);
        ring.radii.resize(ring.points.len(), 0.0);
        rings.push(ring);
    }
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

// The two ends of every bare run of `site`, its polygons counter-clockwise.
// One `bare_runs` sweep per side.
fn run_ends(site: &EdgeSite<'_>) -> Vec<RunEnd> {
    let (mut ends, mut cuts, mut runs) = (Vec::new(), Vec::new(), Vec::new());
    for (surface, polygon) in site.surfaces.iter().map(|s| &s.vertices_world).enumerate() {
        if polygon.len() < 3 {
            continue;
        }
        for i in 0..polygon.len() {
            let next = (i + 1) % polygon.len();
            let (p, q) = (polygon[i], polygon[next]);
            bare_runs(site, surface, p, q, true, &mut cuts, &mut runs);
            for &(t0, t1) in &runs {
                let along = (q - p).normalized();
                let end = |t: f32, corner: usize, arrives: bool| {
                    let point = p + (q - p) * t;
                    let reached = point.distance_to(polygon[corner]) <= CORNER_EPS_M;
                    RunEnd {
                        surface,
                        vertex: reached.then_some(corner),
                        point,
                        along: if arrives { -along } else { along },
                        length: p.distance_to(q) * (t1 - t0),
                        arrives,
                    }
                };
                ends.extend([end(t0, i, false), end(t1, next, true)]);
            }
        }
    }
    ends
}

// The one other end within `CORNER_EPS_M` of end `i`; none with none or with several. O(ends).
fn partner(ends: &[RunEnd], i: usize) -> Option<usize> {
    let mut near = (0..ends.len())
        .filter(|&j| j != i && ends[j].point.distance_to(ends[i].point) <= CORNER_EPS_M);
    near.next().filter(|_| near.next().is_none())
}

// The corners of `site`, its polygons counter-clockwise, where exactly two bare runs end, each
// with its radius or why it has none. Quadratic pairing in the eligible ends of the runs.
fn bare_corners(site: &EdgeSite<'_>, places: &[[Vector2; 4]]) -> Vec<Corner> {
    let mut ends = run_ends(site);
    // The planner lays no edge on so short a run and mitres past it: the few centimetres a
    // probe finds bare where two surfaces meet at a slant.
    ends.retain(|end| end.length >= MIN_STRETCH_M);
    let mut corners = Vec::new();
    for i in (0..ends.len()).filter(|&i| ends[i].arrives) {
        // The outline arrives along one of the two and leaves along the other, or the two runs
        // lie on different sides of one line and make no corner.
        let Some(j) = partner(&ends, i).filter(|&j| partner(&ends, j) == Some(i)) else {
            continue;
        };
        let runs = [ends[i], ends[j]];
        let [a, b] = &runs;
        if b.arrives {
            continue;
        }
        // The outline's direction before and after.
        let (before, after) = (-a.along, b.along);
        let turn = before.cross(after).atan2(before.dot(after));
        let outward = turn > 0.0;
        let mut corner = Corner {
            at: a.point,
            runs,
            outward,
            turn: turn.abs(),
            radius: Ok(0.0),
        };
        let kind = |end: &RunEnd| site.kinds.get(end.surface).copied();
        corner.radius = if runs
            .iter()
            .any(|r| kind(r).is_none_or(|k| k == SiteSurfaceEdge::None))
        {
            Err(Sharp::NoEdge)
        } else if !(LEAST_TURN_DEG..=MOST_TURN_DEG).contains(&corner.turn.to_degrees()) {
            Err(Sharp::Turn)
        } else {
            if let Some((surface, vertex)) = corner.vertex() {
                corner.at = site.surfaces[surface].vertices_world[vertex];
                allowed_radius(&corner, site.walls, places)
            } else if outward {
                Err(Sharp::TwoSurfaces)
            } else {
                // Where the two runs' lines cross, so the fill's legs lie on both.
                let t = (b.point - a.point).cross(after) / before.cross(after);
                corner.at = a.point + before * t;
                allowed_radius(&corner, site.walls, places)
            }
        };
        corners.push(corner);
    }
    corners
}

// The radius of `corner`: 1 m, or up to 0.5 m, where the arc's tangent points take at most a
// third of either run and leave `MIN_STRETCH_M` straight between two arcs of one (a third does so
// itself at a right angle), and keep the changed area nearer the corner than the nearest wall,
// or the nearest parking place for an outward cut. O(wall sides + places).
fn allowed_radius(
    corner: &Corner,
    walls: &[&[Vector2]],
    places: &[[Vector2; 4]],
) -> Result<f32, Sharp> {
    // The tangent points' distance from the corner, over the radius.
    let tangent = (corner.turn * 0.5).tan();
    let run = corner.runs[0].length.min(corner.runs[1].length);
    let by_run = (run / 3.0).min((run - MIN_STRETCH_M) * 0.5) / tangent;
    let by_wall = walls
        .iter()
        .map(|wall| distance_to(corner.at, wall))
        .fold(f32::INFINITY, f32::min)
        / tangent.max(1.0);
    let by_place = if corner.outward {
        places
            .iter()
            .map(|place| distance_to(corner.at, place))
            .fold(f32::INFINITY, f32::min)
            / tangent.max(1.0)
    } else {
        f32::INFINITY
    };
    let allowed = by_run.min(by_wall).min(by_place);
    if by_run.min(by_place) >= WIDE_RADIUS_M - RADIUS_SLACK_M && by_wall >= WIDE_RADIUS_M {
        Ok(WIDE_RADIUS_M)
    } else if allowed >= LEAST_RADIUS_M - RADIUS_SLACK_M - LEAST_RADIUS_TIE_SLACK_M {
        Ok(allowed.min(SMALL_RADIUS_M))
    } else if by_run < by_wall.min(by_place) {
        Err(Sharp::ShortRun)
    } else if by_wall < by_place {
        Err(Sharp::Wall)
    } else {
        Err(Sharp::Place)
    }
}

// The distance from `point` to `polygon`, 0 inside it. O(its sides).
fn distance_to(point: Vector2, polygon: &[Vector2]) -> f32 {
    if point_in_polygon_slice(point, polygon) {
        return 0.0;
    }
    (0..polygon.len())
        .map(|i| {
            let (a, along) = (polygon[i], polygon[(i + 1) % polygon.len()] - polygon[i]);
            let t = (point - a).dot(along) / along.length_squared().max(f32::EPSILON);
            point.distance_to(a + along * t.clamp(0.0, 1.0))
        })
        .fold(f32::INFINITY, f32::min)
}

// Appends the points that stand for `corner`'s arc of `radius` and the radius of each cut
// between them. The fewest cuts whose line stays under the kerb: chords of an outward arc, whose
// middles lie inside it; tangents to an inward arc, whose ends lie outside it (the first and last
// on the two runs). O(cuts), at most two at the turns and radii used.
fn arc_points(corner: &Corner, radius: f32, ring: &mut OutlineRing) {
    let turn = corner.turn;
    let steps = |cuts: f32| if corner.outward { cuts } else { cuts + 1.0 };
    let hidden = |cuts: f32| {
        let half = (turn / steps(cuts) * 0.5).cos();
        if corner.outward {
            radius * (1.0 - half) <= KERB_WIDTH_M
        } else {
            radius / half <= radius * (turn / KERB_PIECES * 0.5).cos() + KERB_WIDTH_M
        }
    };
    let mut cuts = 1.0;
    while !hidden(cuts) {
        cuts += 1.0;
    }
    let step = turn / steps(cuts);
    let [along_a, along_b] = corner.runs.map(|run| run.along);
    let tangent = radius * (turn * 0.5).tan();
    // Where the outline leaves the first run and joins the second, from the corner.
    let leg = if corner.outward {
        tangent
    } else {
        tangent - radius * (step * 0.5).tan()
    };
    let (first, last) = (along_a * leg, along_b * leg);
    let centre = (along_a + along_b).normalized() * (radius / (turn * 0.5).cos());
    let (sweep, signed) = if corner.outward {
        (step, radius)
    } else {
        (-step, -radius)
    };
    ring.points.push(corner.at + first);
    for k in 1..cuts as usize {
        ring.points
            .push(corner.at + centre + (first - centre).rotated(sweep * k as f32));
    }
    ring.points.push(corner.at + last);
    let straight = ring.points.len() - 1 - cuts as usize;
    ring.radii.resize(straight, 0.0);
    ring.radii.resize(ring.points.len() - 1, signed);
}

#[cfg(test)]
mod tests;

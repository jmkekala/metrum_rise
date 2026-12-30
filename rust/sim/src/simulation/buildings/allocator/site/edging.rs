// SPDX-License-Identifier: GPL-3.0-or-later

//! Paving edges (`RENDER-83`): where a building's site surface meets bare ground, a kerb (raised,
//! the road kerb's 0.15 x 0.12 m) or a flush stone row (0.14 m, 2 cm proud) stands inside the
//! polygon along its outline, so asphalt and concrete do not stop at grass with nothing between
//! them. The planner is pure geometry on the placed site: the surfaces with their edge kinds, the
//! paving and walls around them, the Driveways, the entrance walk and the road's outer seam in;
//! sorted stretches out, each with its kind and what its two ends do. The rows lay them on the
//! visible ground as instances of a unit profile one metre long. Render data only: nothing in the
//! simulation reads it and nothing is saved.
//!
//! The rule, side by side of every surface whose kind is not `None` (`docs/asset_editor.md`
//! "Paving edges"): a side keeps no edge where what lies just beyond it (`PROBE_M` outside) is
//! other paving (another surface of the site or a neighbour's, rule 1), a road, sidewalk or
//! walkway road (the roadbed's grounded top, cut exactly at its outer seam, at any sidewalk width,
//! rule 2) or a wall (a mesh part's footprint, rule 3); a kerb also leaves out what lies in a
//! Driveway's rectangle (rule 4) and `ENTRANCE_GAP_HALF_M` either side of where the line from
//! the main entrance to the lot's front crosses the side (rule 5).
//!
//! What is laid follows the drawn outline (`RENDER-108`, [`outline`](super::outline)): the outline
//! finds its runs, ends and corners first, the edges stand on the bare sides of its rings
//! ([`plan`]), and only then does the outline read where they stand, for its grass fringe. So an
//! edge goes round every arc with the ground, in straight stretches whose ends lie on the arc,
//! each turning by at most 12 degrees and at most 2 mm off it, and round a mouth's flare to the
//! road's seam. Collinear sides of one kind that touch merge, and a line under `MIN_STRETCH_M` with
//! its arcs goes. Two lines ending at one point meet in a mitre; any other end is free, where a
//! kerb tapers to the ground over `TAPER_M` or half the line, over the joints of an arc too.
//!
//! Planning one site is the outline's bound, plus O(E^2 + E x D) for its E bare sides and D
//! Driveways; laying it is O(pieces) height reads after one graded gather.
//!
//! Where the paving meets a gravel road instead, [`mouths`] lays the road's gravel over the grass
//! its outer edge thins into (`ROAD-148`), in rows of the same store and draw.

pub mod mouths;
pub(super) mod plan;

use super::model::BuildingSiteSurfaceClient;
use super::outline::Standing;
use crate::assets::SiteSurfaceEdge;
use crate::simulation::buildings::lot_rows::ground_pieces;
use godot::prelude::Vector2;

/// Width of a raised kerb, metres: the road kerb's (`CURB_BAND_WIDTH_M`).
pub const KERB_WIDTH_M: f32 = crate::simulation::network::roadbed::CURB_BAND_WIDTH_M;
/// Width of a flush stone row, metres (a row of 140 mm setts).
pub const FLUSH_WIDTH_M: f32 = 0.14;
/// How far a free kerb end tapers to the ground, metres, or half the stretch when shorter.
pub(crate) const TAPER_M: f32 = 0.5;
/// Floats per instance: a row-major 3 x 4 transform, then the custom data (the `EdgeEnd`
/// mitres, the flags below and the kind's `KIND_*` code), as a `MultiMesh` with custom data
/// takes it.
pub const STRIDE: usize = 16;
/// Custom-data flag: the piece's start stands at the ground (a taper rising from it).
pub const FLAG_START_LOW: u32 = 1;
/// Custom-data flag: the piece's end stands at the ground (a taper falling to it).
pub const FLAG_END_LOW: u32 = 2;
/// Custom-data flag: the piece's midpoint lies on the building's pad, which a held terrain
/// stroke does not move (`TERRAIN-74`).
pub(crate) const FLAG_ON_PAD: u32 = 4;
/// Custom-data flag: the piece is one of a curve's. Its faces turn along it, from the direction its
/// start's mitre is cut in to its end's.
pub const FLAG_ARC: u32 = 8;
/// Custom-data kind code of a raised kerb's piece.
pub const KIND_KERB: f32 = 0.0;
/// Custom-data kind code of a flush row's piece.
pub const KIND_FLUSH: f32 = 1.0;
/// Custom-data kind code of a gravel mouth's piece ([`mouths`]).
pub const KIND_GRAVEL: f32 = 2.0;

// How far beyond a side the planner looks for what lies there. Paving, a road or a wall within
// it counts as touching: authored paving stops a centimetre or two short of a line by hand, and
// the lot line meets the sidewalk's back edge to float rounding.
pub(super) const PROBE_M: f32 = 0.05;
// A probe can run along a wall edge. Keep its crossings with the adjoining sides even if
// world-space roundoff puts them just past the endpoints that bound the covered run.
const WALL_PROBE_END_SLACK_M: f32 = super::geometry::SITE_POINT_EPS_M;
// The walkway gap a kerb leaves at the entrance walk: the yard hedge's own.
pub(super) const ENTRANCE_GAP_HALF_M: f32 = 0.8;
// Shortest line kept, metres; the stretches it is made of round an arc are shorter.
pub(super) const MIN_STRETCH_M: f32 = 0.3;
// Collinear sides this close merge; ends this close meet in a corner.
const MERGE_GAP_M: f32 = 0.01;
pub(super) const CORNER_EPS_M: f32 = 0.02;
// A Driveway's rectangle, grown by this, holds a side lying on its edge.
const DRIVEWAY_EPS_M: f32 = 0.01;
// A mitre longer than this many widths (a corner sharper than about 28 degrees) ends square.
const MAX_MITRE_WIDTHS: f32 = 4.0;
// The ground bend that halves a piece and the shortest piece, the bay markings' (`PARK-30`):
// the profile reaches 5 cm under its base, so a 2 cm bend opens no gap.
const HEIGHT_TOLERANCE_M: f32 = 0.02;
const MIN_PIECE_M: f32 = 0.5;
// Two pieces of a halved stretch whose shared end lies this close to the line joining their far
// ends become one: the ground is planar across them (within the halving's own tolerance and
// this, together under the profile's 5 cm reach below its base).
const PLANAR_MERGE_M: f32 = 0.005;
// A ground piece's private mark: it is two merged halves.
const MERGED: u32 = 1 << 8;
/// How far inside the pad's outline a stretch's centre line must stay to stand at the pad's
/// height without reading the surface: one diagonal of the `GL0` lattice (0.5 m), so every
/// drawn ground triangle under it has its corners on the pad.
pub(crate) const PAD_DEPTH_M: f32 = 0.75;

/// What one end of a stretch does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgeEnd {
    /// It ends where nothing continues it: a kerb tapers to the ground there.
    Free,
    /// It meets another stretch of its kind in a mitre: the inner edge runs `mitre_m` past the
    /// outer line's end (negative at a convex corner, positive at a reflex one).
    Corner {
        /// Signed run of the inner edge past the end, metres.
        mitre_m: f32,
    },
    /// The edge goes on, round a curve or out of a taper that runs over the joint: the next stretch
    /// starts here, cut along the same line. Or it ends so far down, where such a taper ends.
    Joint {
        /// Signed run of the inner edge past the end, metres.
        mitre_m: f32,
        /// World `[x, z]` where the two stretches read their one height, on their centre line.
        height_at: [f32; 2],
        /// How far under its full height the stone stands here, metres.
        sunk_m: f32,
    },
}

/// One planned edge: its kind, its outer line on the polygon side (`from` to `to`), the
/// horizontal unit direction into the paving, and its two ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeStretch {
    /// What the edge is made of.
    pub kind: SiteSurfaceEdge,
    /// Start of the outer line, world `[x, z]`.
    pub from: [f32; 2],
    /// End of the outer line, world `[x, z]`.
    pub to: [f32; 2],
    /// Unit direction from the line into the paving.
    pub inward: [f32; 2],
    /// How it ends at `from` and at `to`.
    pub ends: [EdgeEnd; 2],
    /// Whether it is a piece of a curve: its two ends lie on an arc.
    pub curve: bool,
}

/// The edge the game lays along a surface of edge kind `kind` (`RENDER-108`): a raised kerb,
/// except on a home's lot ([`crate::assets::AssetManifest::is_home`]); every other edge is soft,
/// grass grown over the paving's rim ([`super::outline`]), and no stone row is laid. O(1).
pub fn laid_edge(kind: SiteSurfaceEdge, home: bool) -> SiteSurfaceEdge {
    match kind {
        SiteSurfaceEdge::Kerb if !home => SiteSurfaceEdge::Kerb,
        _ => SiteSurfaceEdge::None,
    }
}

/// The width of an edge kind, metres; nothing for `None`.
pub(crate) fn edge_width(kind: SiteSurfaceEdge) -> f32 {
    match kind {
        SiteSurfaceEdge::Kerb => KERB_WIDTH_M,
        SiteSurfaceEdge::Flush => FLUSH_WIDTH_M,
        SiteSurfaceEdge::None => 0.0,
    }
}

/// Everything one site's edges depend on, in world metres.
pub struct EdgeSite<'a> {
    /// The site's surfaces, in authored order.
    pub surfaces: &'a [BuildingSiteSurfaceClient],
    /// Each surface's edge kind as the game lays it ([`laid_edge`]).
    pub kinds: &'a [SiteSurfaceEdge],
    /// The neighbours' surface polygons within reach, in any order.
    pub other_paving: &'a [&'a [Vector2]],
    /// Mesh part footprints within reach (the site's and its neighbours'), in any order.
    pub walls: &'a [&'a [Vector2]],
    /// The site's Driveway rectangles.
    pub driveways: &'a [[Vector2; 4]],
    /// The entrance walk: from the main entrance to the lot's front line.
    pub entrance_walk: Option<[Vector2; 2]>,
    /// The grounded roadbed's outer seam segments within reach.
    pub road_seams: &'a [[Vector2; 2]],
    /// Whether a point lies on the grounded roadbed's top.
    pub on_road: &'a (dyn Fn(Vector2) -> bool + Sync),
}

fn vec2(p: [f32; 2]) -> Vector2 {
    Vector2::new(p[0], p[1])
}

/// Plans the edges of `site`, along the outline its paving is drawn with ([`super::outline`]),
/// sorted by kind and place, the same for any order of its surfaces, its neighbours' paving and
/// walls. Nothing for a site without an edge kind. The module's bound.
pub fn plan_edges(site: &EdgeSite<'_>, standing: Standing<'_>) -> Vec<EdgeStretch> {
    if site.kinds.iter().all(|kind| *kind == SiteSurfaceEdge::None) {
        return Vec::new();
    }
    super::outline::laid_edges(site, standing)
}

/// Fills `runs` with the bare runs of the side `p`-`q` of surface `index` (fractions of it, sorted
/// and disjoint): the parts left by rules 1 to 3, with no other paving, wall or road just
/// beyond. The paving lies left of the side when `left`. What the kerb planner cuts its rows from
/// and the rounded outline ([`super::outline`]) finds its corners by. `cuts` is a buffer.
/// O(N + W + R) for the N paving sides, W wall sides and R road seam segments within reach, and
/// again for each stretch they cut the side into.
pub(super) fn bare_runs(
    site: &EdgeSite<'_>,
    index: usize,
    p: Vector2,
    q: Vector2,
    left: bool,
    cuts: &mut Vec<f32>,
    runs: &mut Vec<(f32, f32)>,
) {
    runs.clear();
    let d = q - p;
    let length = d.length();
    if length <= f32::EPSILON {
        return;
    }
    let inward = if left {
        Vector2::new(-d.y, d.x)
    } else {
        Vector2::new(d.y, -d.x)
    } / length;
    // The probe line just beyond the side, where rules 1 to 3 look.
    let (pa, pb) = (p - inward * PROBE_M, q - inward * PROBE_M);
    cuts.clear();
    cuts.extend([0.0, 1.0]);
    let others = site
        .surfaces
        .iter()
        .enumerate()
        .filter(|&(j, _)| j != index)
        .map(|(_, s)| &s.vertices_world[..])
        .chain(site.other_paving.iter().copied());
    for polygon in others.clone() {
        polygon_crossings(pa, pb, polygon, cuts);
    }
    for wall in site.walls {
        polygon_crossings_with_slack(pa, pb, wall, WALL_PROBE_END_SLACK_M, cuts);
    }
    for &[c, e] in site.road_seams {
        if let Some(t) = crossing(pa, pb, c, e) {
            cuts.push(t);
        }
    }
    cuts.sort_unstable_by(f32::total_cmp);
    cuts.dedup_by(|later, kept| (*later - *kept) * length <= 1.0e-4);
    let beyond = |t: f32| {
        let point = pa + (pb - pa) * t;
        others
            .clone()
            .any(|polygon| super::geometry::point_in_polygon_slice(point, polygon))
            || site
                .walls
                .iter()
                .any(|wall| super::geometry::point_in_polygon_slice(point, wall))
            || (site.on_road)(point)
    };
    for pair in cuts.windows(2) {
        if !beyond((pair[0] + pair[1]) * 0.5) {
            match runs.last_mut() {
                Some(run) if run.1 >= pair[0] => run.1 = pair[1],
                _ => runs.push((pair[0], pair[1])),
            }
        }
    }
}

// Pushes the parameters along `a`-`b` where it crosses the closed polygon's sides.
fn polygon_crossings(a: Vector2, b: Vector2, polygon: &[Vector2], cuts: &mut Vec<f32>) {
    polygon_crossings_with_slack(a, b, polygon, 0.0, cuts);
}

fn polygon_crossings_with_slack(
    a: Vector2,
    b: Vector2,
    polygon: &[Vector2],
    end_slack_m: f32,
    cuts: &mut Vec<f32>,
) {
    for i in 0..polygon.len() {
        if let Some(t) =
            crossing_with_slack(a, b, polygon[i], polygon[(i + 1) % polygon.len()], end_slack_m)
        {
            cuts.push(t);
        }
    }
}

// The parameter along `a`-`b` where it crosses the segment `c`-`e`, both closed; none for
// parallel segments, whose overlap the interval classification handles.
pub(super) fn crossing(a: Vector2, b: Vector2, c: Vector2, e: Vector2) -> Option<f32> {
    crossing_with_slack(a, b, c, e, 0.0)
}

fn crossing_with_slack(
    a: Vector2,
    b: Vector2,
    c: Vector2,
    e: Vector2,
    end_slack_m: f32,
) -> Option<f32> {
    let (r, s) = (b - a, e - c);
    let denominator = r.cross(s);
    if denominator.abs() <= 1.0e-9 {
        return None;
    }
    let t = (c - a).cross(s) / denominator;
    let u = (c - a).cross(r) / denominator;
    if !(0.0..=1.0).contains(&t) {
        return None;
    }
    let on_segment = (0.0..=1.0).contains(&u);
    let at_end = || {
        let past = (u - u.clamp(0.0, 1.0)) * s;
        past.length_squared() <= end_slack_m * end_slack_m
    };
    (on_segment || end_slack_m > 0.0 && at_end()).then_some(t)
}

// A stretch's centre line, where its heights are read: the outer line moved half its width in.
fn centre_line(stretch: &EdgeStretch) -> [[f32; 2]; 2] {
    let half = edge_width(stretch.kind) * 0.5;
    let inset = [stretch.inward[0] * half, stretch.inward[1] * half];
    [stretch.from, stretch.to].map(|p| [p[0] + inset[0], p[1] + inset[1]])
}

// The distance between the segments `a`-`b` and `c`-`d`, 0 where they cross. O(1).
fn segment_distance(a: Vector2, b: Vector2, c: Vector2, d: Vector2) -> f32 {
    let point = |p: Vector2, s: Vector2, e: Vector2| {
        let along = e - s;
        let t = if along.length_squared() <= f32::EPSILON {
            0.0
        } else {
            ((p - s).dot(along) / along.length_squared()).clamp(0.0, 1.0)
        };
        p.distance_to(s + along * t)
    };
    if crossing(a, b, c, d).is_some() {
        return 0.0;
    }
    point(a, c, d)
        .min(point(b, c, d))
        .min(point(c, a, b))
        .min(point(d, a, b))
}

/// Whether `stretch`'s centre line lies inside the pad `footprint` and at least
/// [`PAD_DEPTH_M`] from its outline: the ground there is the pad, level at its support height,
/// and a held terrain stroke does not move it. O(footprint corners).
pub fn deep_on_pad(stretch: &EdgeStretch, footprint: &[Vector2]) -> bool {
    let [a, b] = centre_line(stretch).map(vec2);
    if footprint.len() < 3 || !super::geometry::point_in_polygon_slice(a, footprint) {
        return false;
    }
    (0..footprint.len()).all(|i| {
        let (c, d) = (footprint[i], footprint[(i + 1) % footprint.len()]);
        segment_distance(a, b, c, d) >= PAD_DEPTH_M
    })
}

/// The square a graded gather covers for every height [`edge_rows`] reads on `stretches`: the
/// centre lines' ends and the joints. O(stretches).
pub fn edge_gather_square<'a>(
    stretches: impl IntoIterator<Item = &'a EdgeStretch>,
) -> Option<([f64; 2], f64)> {
    let points: Vec<[f32; 2]> = stretches
        .into_iter()
        .flat_map(|stretch| {
            let line = centre_line(stretch);
            let joint = |end: usize| match stretch.ends[end] {
                EdgeEnd::Joint { height_at, .. } => height_at,
                _ => line[end],
            };
            [line[0], line[1], joint(0), joint(1)]
        })
        .collect();
    crate::simulation::buildings::lot_rows::gather_square(&points)
}

/// Appends the instance rows of `stretches` to `rows` and returns the bounds `[min_x, min_z,
/// max_x, max_z]` of the pieces not wholly on the pad (whose ground a change can move; none
/// without one). Each stretch stands on the surface `height` gives (the stretch's index, world
/// `x`, `z` to `y`) along its centre line: a free kerb end is a taper piece of `TAPER_M` or half
/// the stretch, and the rest is one piece where the ground is straight under it, else halved
/// where it bends by more than 2 cm, down to 0.5 m pieces (the bay markings' rule), and two
/// halves meeting where the ground is planar across them (`PLANAR_MERGE_M`) one piece again. A
/// joint's height is read once for both its stretches, less what a taper over it has taken; a
/// curve's stretch and a sunk one are one piece.
/// `on_pad` tells a point on a pad. Each piece is one row: the unit profile's x along the
/// piece's outer line (its length, tilted with the ground), y up, z into the paving (one metre;
/// the profile is authored in metres), the origin at the outer line's middle on the ground; then
/// the custom data: the
/// inner edge's mitre run at the start and at the end (metres, on the stretch's first and last
/// piece), the `FLAG_*` bits and the `KIND_*` code. O(pieces) height reads; a level stretch with
/// no free end is one row and five reads.
pub fn edge_rows(
    stretches: &[EdgeStretch],
    mut height: impl FnMut(usize, f32, f32) -> f32,
    on_pad: impl Fn([f32; 2]) -> bool,
    rows: &mut Vec<f32>,
) -> Option<[f32; 4]> {
    let mut bounds: Option<[f32; 4]> = None;
    // Each piece's ends, their heights and its taper flags.
    type GroundPiece = ([f32; 2], [f32; 2], f32, f32, u32);
    let mut pieces: Vec<GroundPiece> = Vec::new();
    for (index, stretch) in stretches.iter().enumerate() {
        let mut height = |x: f32, z: f32| height(index, x, z);
        let half = edge_width(stretch.kind) * 0.5;
        let inset = [stretch.inward[0] * half, stretch.inward[1] * half];
        let (a, b) = (
            [stretch.from[0] + inset[0], stretch.from[1] + inset[1]],
            [stretch.to[0] + inset[0], stretch.to[1] + inset[1]],
        );
        let length = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        if length <= f32::EPSILON {
            continue;
        }
        let at = |s: f32| {
            let t = s / length;
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        };
        let taper = |end: usize| {
            if stretch.kind == SiteSurfaceEdge::Kerb && stretch.ends[end] == EdgeEnd::Free {
                TAPER_M.min(length * 0.5)
            } else {
                0.0
            }
        };
        let (t0, t1) = (taper(0), taper(1));
        pieces.clear();
        let (m0, m1) = (at(t0), at(length - t1));
        let mut end_height = |end: usize, m: [f32; 2]| match stretch.ends[end] {
            EdgeEnd::Joint { height_at: [x, z], sunk_m, .. } => height(x, z) - sunk_m,
            _ => height(m[0], m[1]),
        };
        let (h0, h1) = (end_height(0, m0), end_height(1, m1));
        let sunk = |end: EdgeEnd| matches!(end, EdgeEnd::Joint { sunk_m, .. } if sunk_m > 0.0);
        if t0 > 0.0 {
            pieces.push((a, m0, height(a[0], a[1]), h0, FLAG_START_LOW));
        }
        if stretch.curve || stretch.ends.into_iter().any(sunk) {
            pieces.push((m0, m1, h0, h1, if stretch.curve { FLAG_ARC } else { 0 }));
        } else if length - t1 - t0 > 1.0e-4 {
            ground_pieces(
                m0,
                m1,
                h0,
                h1,
                HEIGHT_TOLERANCE_M,
                MIN_PIECE_M,
                &mut height,
                &mut |p, q, hp, hq| {
                    // The previous piece and this one, if planar across their shared end, are
                    // one: the shared end lies on the line joining their far ends. A merged
                    // piece merges no further, so no earlier joint drifts off its line.
                    if let Some(last) = pieces.last_mut()
                        && last.4 == 0
                        && planar_across(*last, (p, q, hp, hq))
                    {
                        (last.1, last.3, last.4) = (q, hq, MERGED);
                        return;
                    }
                    pieces.push((p, q, hp, hq, 0));
                },
            );
        }
        if t1 > 0.0 {
            pieces.push((m1, b, h1, height(b[0], b[1]), FLAG_END_LOW));
        }
        let mitre = |end: usize| match stretch.ends[end] {
            EdgeEnd::Corner { mitre_m } | EdgeEnd::Joint { mitre_m, .. } => mitre_m,
            EdgeEnd::Free => 0.0,
        };
        let count = pieces.len();
        for (k, &(p, q, hp, hq, low)) in pieces.iter().enumerate() {
            let mid = [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5];
            let mut flags = low & !MERGED;
            if on_pad(mid) {
                flags |= FLAG_ON_PAD;
            }
            if !(on_pad(p) && on_pad(q)) {
                let [min_x, min_z, max_x, max_z] = bounds.get_or_insert([p[0], p[1], p[0], p[1]]);
                for corner in [p, q].into_iter().flat_map(|c| {
                    [-1.0, 1.0].map(|side| [c[0] + inset[0] * side, c[1] + inset[1] * side])
                }) {
                    *min_x = min_x.min(corner[0]);
                    *min_z = min_z.min(corner[1]);
                    *max_x = max_x.max(corner[0]);
                    *max_z = max_z.max(corner[1]);
                }
            }
            let ends = [
                if k == 0 { mitre(0) } else { 0.0 },
                if k + 1 == count { mitre(1) } else { 0.0 },
            ];
            let kind = if stretch.kind == SiteSurfaceEdge::Flush {
                KIND_FLUSH
            } else {
                KIND_KERB
            };
            push_instance(
                p,
                q,
                hp,
                hq,
                stretch.inward,
                half,
                ends,
                flags,
                kind,
                rows,
            );
        }
    }
    bounds
}

// Whether two consecutive pieces of one straight centre line, `a` ending where `b` starts, are
// planar across their shared end: its height lies within `PLANAR_MERGE_M` of the line joining
// `a`'s start and `b`'s end. O(1).
fn planar_across(
    (p, m, hp, hm, _): ([f32; 2], [f32; 2], f32, f32, u32),
    (_, q, _, hq): ([f32; 2], [f32; 2], f32, f32),
) -> bool {
    let length = |a: [f32; 2], b: [f32; 2]| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let (first, whole) = (length(p, m), length(p, q));
    if whole <= f32::EPSILON {
        return false;
    }
    let t = first / whole;
    (hm - (hp + (hq - hp) * t)).abs() <= PLANAR_MERGE_M
}

// One piece on the centre line from `p` to `q` (ground heights `hp`, `hq`) as a row: x along
// the outer line (the centre line moved `half` outward), tilted with the ground, y up, z the
// horizontal inward unit, the origin at the outer line's middle. The basis is right-handed: a
// piece whose paving lies right of `p`-`q` runs from `q` to `p`, its mitres and taper flags
// swapped with its ends. A mirrored row would turn the unit piece inside out: a MultiMesh does
// not flip a mirrored instance's winding, so the rasteriser takes its outer faces for back
// faces and the two-sided material turns their normals inward, and a lit face draws dark.
#[allow(clippy::too_many_arguments)]
fn push_instance(
    p: [f32; 2],
    q: [f32; 2],
    hp: f32,
    hq: f32,
    inward: [f32; 2],
    half: f32,
    mitres: [f32; 2],
    flags: u32,
    kind: f32,
    rows: &mut Vec<f32>,
) {
    // x . (y x z) for y up and z the inward unit: the determinant's sign.
    let mirrored = (q[0] - p[0]) * inward[1] - (q[1] - p[1]) * inward[0] < 0.0;
    let (p, q, hp, hq, mitres, flags) = if mirrored {
        let ends = FLAG_START_LOW | FLAG_END_LOW;
        let swapped = (flags & !ends)
            | if flags & FLAG_START_LOW != 0 { FLAG_END_LOW } else { 0 }
            | if flags & FLAG_END_LOW != 0 { FLAG_START_LOW } else { 0 };
        (q, p, hq, hp, [mitres[1], mitres[0]], swapped)
    } else {
        (p, q, hp, hq, mitres, flags)
    };
    let flags = flags as f32;
    let x_axis = [q[0] - p[0], hq - hp, q[1] - p[1]];
    let origin = [
        (p[0] + q[0]) * 0.5 - inward[0] * half,
        (hp + hq) * 0.5,
        (p[1] + q[1]) * 0.5 - inward[1] * half,
    ];
    let (y_axis, z_axis) = ([0.0, 1.0, 0.0], [inward[0], 0.0, inward[1]]);
    rows.extend_from_slice(&[
        x_axis[0], y_axis[0], z_axis[0], origin[0], x_axis[1], y_axis[1], z_axis[1], origin[1],
        x_axis[2], y_axis[2], z_axis[2], origin[2], mitres[0], mitres[1], flags, kind,
    ]);
}

#[cfg(test)]
pub(super) mod line_fixtures;
#[cfg(test)]
mod tests;

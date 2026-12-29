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
//! the main entrance to the lot's front crosses the side (rule 5). Collinear pieces of one kind
//! that touch merge, a kerb wins where a flush row lies on the same line, and stretches under
//! `MIN_STRETCH_M` go. Two stretches of one kind ending at one point meet in a mitre; any other
//! end is free, where a kerb tapers to the ground over `TAPER_M` or half the stretch.
//!
//! Planning one site is O(S x (N + W + D + R)) for its S polygon sides and the N paving sides,
//! W walls, D Driveways and R road seam segments within reach, plus O(S^2) for the corner
//! matching; laying it is O(pieces) height reads after one graded gather.
//!
//! Where the paving meets a gravel road instead, [`mouths`] lays the road's gravel over the grass
//! its outer edge thins into (`ROAD-148`), in rows of the same store and draw.

pub mod mouths;

use super::model::BuildingSiteSurfaceClient;
use crate::assets::SiteSurfaceEdge;
use crate::simulation::buildings::lot_rows::{OnLine, ground_pieces};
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
// Shortest stretch kept, metres.
pub(super) const MIN_STRETCH_M: f32 = 0.3;
// Collinear intervals this close merge; stretch ends this close meet in a corner.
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

/// One kept piece of a side before merging: its kind, its line (whose key and interval merge it),
/// whether the paving lies left of the line's direction, and the side's own geometry: the piece's
/// end where the line's interval starts and its unit direction along the line, from which a
/// merged stretch takes its points (the line's direction is rounded to 1e-4 rad).
#[derive(Clone, Copy)]
pub struct Piece {
    kind: SiteSurfaceEdge,
    line: OnLine,
    left: bool,
    anchor: [f32; 2],
    along: [f32; 2],
}

impl Piece {
    // The stretch's ends on the side's own line, at the interval's start and end.
    fn segment(&self) -> [[f32; 2]; 2] {
        let direction = self.line.direction;
        let base = self.anchor[0] * direction[0] + self.anchor[1] * direction[1];
        let rate = self.along[0] * direction[0] + self.along[1] * direction[1];
        let at = |u: f32| {
            let s = (u - base) / rate;
            [
                self.anchor[0] + self.along[0] * s,
                self.anchor[1] + self.along[1] * s,
            ]
        };
        [at(self.line.start), at(self.line.end)]
    }
}

/// Plans the edges of `site`, sorted by kind, line and position, the same for any order of its
/// neighbours' paving and walls. O(S x (N + W + D + R) + S^2) as the module says.
pub fn plan_edges(site: &EdgeSite<'_>) -> Vec<EdgeStretch> {
    let mut pieces = Vec::new();
    let mut cuts = Vec::new();
    let mut kept = Vec::new();
    for (index, surface) in site.surfaces.iter().enumerate() {
        let kind = site
            .kinds
            .get(index)
            .copied()
            .unwrap_or(SiteSurfaceEdge::None);
        let polygon = &surface.vertices_world;
        if kind == SiteSurfaceEdge::None || polygon.len() < 3 {
            continue;
        }
        // The paving lies left of each side when the polygon winds counter-clockwise in x-z.
        let left = super::geometry::signed_polygon_area(polygon) > 0.0;
        for i in 0..polygon.len() {
            let (p, q) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            side_intervals(site, index, kind, p, q, left, &mut cuts, &mut kept);
            for &(t0, t1) in &kept {
                // The side's own corners where the piece reaches them, so either winding of a
                // polygon gives the same points.
                let a = if t0 <= 0.0 { p } else { p + (q - p) * t0 };
                let b = if t1 >= 1.0 { q } else { p + (q - p) * t1 };
                let Some(line) = OnLine::of([[a.x, a.y], [b.x, b.y]]) else {
                    continue;
                };
                // Whether the side runs the line's own way, and so the paving lies left of it.
                let d = (q - p).normalized();
                let same = d.x * line.direction[0] + d.y * line.direction[1] > 0.0;
                let (anchor, along) = if same { (a, d) } else { (b, -d) };
                pieces.push(Piece {
                    kind,
                    line,
                    left: left == same,
                    anchor: [anchor.x, anchor.y],
                    along: [along.x, along.y],
                });
            }
        }
    }
    let lines = merge_pieces(pieces);
    corners(lines)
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

// The kept intervals (fractions of the side `p`-`q` of surface `index`) after rules 1 to 5.
#[allow(clippy::too_many_arguments)]
fn side_intervals(
    site: &EdgeSite<'_>,
    index: usize,
    kind: SiteSurfaceEdge,
    p: Vector2,
    q: Vector2,
    left: bool,
    cuts: &mut Vec<f32>,
    kept: &mut Vec<(f32, f32)>,
) {
    bare_runs(site, index, p, q, left, cuts, kept);
    if kind != SiteSurfaceEdge::Kerb || kept.is_empty() {
        return;
    }
    let length = (q - p).length();
    // A car never drives through a kerb at a Driveway, nor a walker at the entrance walk.
    for driveway in site.driveways {
        if let Some(gap) = clip_convex(p, q, driveway, DRIVEWAY_EPS_M / length) {
            subtract(kept, gap);
        }
    }
    if let Some([door, front]) = site.entrance_walk
        && let Some(t) = crossing(p, q, door, front)
    {
        let half = ENTRANCE_GAP_HALF_M / length;
        subtract(kept, (t - half, t + half));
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

// The interval of `p`-`q` inside the convex quad `quad` grown by `grow` (a fraction of the
// segment's length), Cyrus-Beck; none when they share no part.
fn clip_convex(p: Vector2, q: Vector2, quad: &[Vector2; 4], grow: f32) -> Option<(f32, f32)> {
    let area = super::geometry::signed_polygon_area(quad);
    if area.abs() <= f32::EPSILON {
        return None;
    }
    let d = q - p;
    let length = d.length();
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for i in 0..4 {
        let (c, e) = (quad[i], quad[(i + 1) % 4]);
        let edge = e - c;
        let edge_length = edge.length();
        if edge_length <= f32::EPSILON {
            continue;
        }
        // Signed distance inside this edge's line, positive inside, grown outward.
        let normal = if area > 0.0 {
            Vector2::new(-edge.y, edge.x)
        } else {
            Vector2::new(edge.y, -edge.x)
        } / edge_length;
        let start = (p - c).dot(normal) + grow * length;
        let rate = d.dot(normal);
        if rate.abs() <= 1.0e-9 {
            if start < 0.0 {
                return None;
            }
            continue;
        }
        let t = -start / rate;
        if rate > 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
        if t0 > t1 {
            return None;
        }
    }
    Some((t0, t1))
}

// Takes `gap` out of the sorted, disjoint intervals `kept`.
fn subtract(kept: &mut Vec<(f32, f32)>, (g0, g1): (f32, f32)) {
    let mut out = Vec::with_capacity(kept.len() + 1);
    for &(a, b) in kept.iter() {
        if b <= g0 || a >= g1 {
            out.push((a, b));
            continue;
        }
        if a < g0 {
            out.push((a, g0));
        }
        if b > g1 {
            out.push((g1, b));
        }
    }
    *kept = out;
}

/// A merged stretch before its ends are known: kind, line (interval and offset), paving side.
pub type Line = Piece;

// Merges pieces of one kind on one line with the paving on one side where they overlap or
// touch, takes the kerbs' intervals out of flush rows on the same line and side, and drops
// stretches under `MIN_STRETCH_M`. Sorted by kind, line, side and start, so the result does not
// depend on the order of surfaces or sides; a stretch keeps the offset of its line's first
// piece in that order. O(P log P) for P pieces.
fn merge_pieces(mut pieces: Vec<Piece>) -> Vec<Line> {
    let rank = |kind: SiteSurfaceEdge| kind as u8;
    pieces.sort_unstable_by(|x, y| {
        x.line
            .key
            .cmp(&y.line.key)
            .then(x.left.cmp(&y.left))
            .then(rank(x.kind).cmp(&rank(y.kind)))
            .then(x.line.start.total_cmp(&y.line.start))
            .then(x.line.end.total_cmp(&y.line.end))
            .then(x.line.offset.total_cmp(&y.line.offset))
    });
    let mut merged: Vec<Line> = Vec::new();
    let mut first = 0;
    while first < pieces.len() {
        let head = pieces[first];
        let last = pieces[first..]
            .iter()
            .position(|p| p.line.key != head.line.key || p.left != head.left)
            .map_or(pieces.len(), |n| first + n);
        // One line and side: kerbs first (the kind order), then flush rows less the kerbs.
        let mut kerbs: Vec<(f32, f32)> = Vec::new();
        for kind in [SiteSurfaceEdge::Kerb, SiteSurfaceEdge::Flush] {
            let mut runs: Vec<(f32, f32)> = Vec::new();
            for piece in pieces[first..last].iter().filter(|p| p.kind == kind) {
                match runs.last_mut() {
                    Some(run) if piece.line.start <= run.1 + MERGE_GAP_M => {
                        run.1 = run.1.max(piece.line.end)
                    }
                    _ => runs.push((piece.line.start, piece.line.end)),
                }
            }
            if kind == SiteSurfaceEdge::Flush {
                for &gap in &kerbs {
                    subtract(&mut runs, gap);
                }
            }
            for &(start, end) in &runs {
                if end - start >= MIN_STRETCH_M {
                    merged.push(Piece {
                        kind,
                        line: OnLine {
                            start,
                            end,
                            ..head.line
                        },
                        ..head
                    });
                }
            }
            if kind == SiteSurfaceEdge::Kerb {
                kerbs = runs;
            }
        }
        first = last;
    }
    merged
}

// The stretches of the merged lines with their ends: two ends of one kind on different lines
// within `CORNER_EPS_M` meet in a mitre (each end once, the first in the lines' order); every
// other end is free. O(L^2) for L lines.
fn corners(lines: Vec<Line>) -> Vec<EdgeStretch> {
    let mut stretches: Vec<EdgeStretch> = lines
        .iter()
        .map(|line| {
            let [from, to] = line.segment();
            let normal = OnLine::normal(line.line.direction);
            let inward = if line.left {
                normal
            } else {
                [-normal[0], -normal[1]]
            };
            EdgeStretch {
                kind: line.kind,
                from,
                to,
                inward,
                ends: [EdgeEnd::Free; 2],
            }
        })
        .collect();
    let point = |s: &EdgeStretch, end: usize| vec2(if end == 0 { s.from } else { s.to });
    let mut taken = vec![[false; 2]; stretches.len()];
    for a in 0..stretches.len() {
        for end_a in 0..2 {
            if taken[a][end_a] {
                continue;
            }
            let at = point(&stretches[a], end_a);
            let partner = (a + 1..stretches.len())
                .flat_map(|b| [(b, 0), (b, 1)])
                .find(|&(b, end_b)| {
                    !taken[b][end_b]
                        && stretches[b].kind == stretches[a].kind
                        && lines[b].line.key != lines[a].line.key
                        && point(&stretches[b], end_b).distance_to(at) <= CORNER_EPS_M
                });
            let Some((b, end_b)) = partner else {
                continue;
            };
            taken[a][end_a] = true;
            taken[b][end_b] = true;
            let width = edge_width(stretches[a].kind);
            let (mitre_a, mitre_b) = mitre(&stretches[a], end_a, &stretches[b], end_b, width);
            stretches[a].ends[end_a] = EdgeEnd::Corner { mitre_m: mitre_a };
            stretches[b].ends[end_b] = EdgeEnd::Corner { mitre_m: mitre_b };
        }
    }
    stretches
}

// The mitre of two stretches meeting at their ends `end_a` and `end_b`: how far each one's
// inner edge (its outer line moved `width` inward) runs past its end to where the two inner
// edges cross. Square (0, 0) for parallel lines and for a corner sharper than the cap.
fn mitre(a: &EdgeStretch, end_a: usize, b: &EdgeStretch, end_b: usize, width: f32) -> (f32, f32) {
    // Each one's direction out of its body at the shared end.
    let out = |s: &EdgeStretch, end: usize| {
        let d = vec2(s.to) - vec2(s.from);
        let d = d / d.length();
        if end == 0 { -d } else { d }
    };
    let (da, db) = (out(a, end_a), out(b, end_b));
    let (na, nb) = (vec2(a.inward), vec2(b.inward));
    // E + na w + t da = E + nb w + u db, so t da - u db = (nb - na) w.
    let rhs = (nb - na) * width;
    let det = da.cross(-db);
    if det.abs() <= 1.0e-3 {
        return (0.0, 0.0);
    }
    let t = rhs.cross(-db) / det;
    let u = da.cross(rhs) / det;
    let cap = MAX_MITRE_WIDTHS * width;
    if t.abs() > cap || u.abs() > cap {
        return (0.0, 0.0);
    }
    (t, u)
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
/// centre lines' ends. O(stretches).
pub fn edge_gather_square<'a>(
    stretches: impl IntoIterator<Item = &'a EdgeStretch>,
) -> Option<([f64; 2], f64)> {
    let points: Vec<[f32; 2]> = stretches
        .into_iter()
        .flat_map(centre_line)
        .collect();
    crate::simulation::buildings::lot_rows::gather_square(&points)
}

/// Appends the instance rows of `stretches` to `rows` and returns the bounds `[min_x, min_z,
/// max_x, max_z]` of the pieces not wholly on the pad (whose ground a change can move; none
/// without one). Each stretch stands on the surface `height` gives (the stretch's index, world
/// `x`, `z` to `y`) along its centre line: a free kerb end is a taper piece of `TAPER_M` or half
/// the stretch, and the rest is one piece where the ground is straight under it, else halved
/// where it bends by more than 2 cm, down to 0.5 m pieces (the bay markings' rule), and two
/// halves meeting where the ground is planar across them (`PLANAR_MERGE_M`) one piece again.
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
        let (h0, h1) = (height(m0[0], m0[1]), height(m1[0], m1[1]));
        if t0 > 0.0 {
            pieces.push((a, m0, height(a[0], a[1]), h0, FLAG_START_LOW));
        }
        if length - t1 - t0 > 1.0e-4 {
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
            EdgeEnd::Corner { mitre_m } => mitre_m,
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
mod tests;

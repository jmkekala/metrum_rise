// SPDX-License-Identifier: GPL-3.0-or-later

//! What holds of every site's planned edges beside its drawn paving (`RENDER-108`, T4): they
//! follow each arc, close at every joint, stand on the line where the ground changes and end at
//! the ground at a road. Test support only.

use super::super::geometry::point_in_polygon_slice;
use super::super::outline::{OutlineRing, Standing, rounded_outline};
use super::*;
use crate::simulation::network::roadbed::CURB_STEP_HEIGHT_M;
use crate::simulation::terrain::graded::bare_sides;
use glam::DVec2;

// The outline's arcs as polygons, radians a chord: under half a millimetre off at 1 m.
const FINE_RAD: f64 = std::f64::consts::PI / 64.0;
const SAMPLE_M: f64 = 0.05;
// The 2 mm a curve's piece may lie off its arc, the chords' and the 1 mm within which a point
// counts as on a polygon's side, metres.
const CHANGE_M: f64 = 0.0035;

/// What [`check_edges`] found.
#[derive(Debug, Default)]
pub(in super::super) struct Checked {
    /// What does not hold, in words.
    pub(in super::super) wrong: Vec<String>,
    /// The planned stretches.
    pub(in super::super) stretches: usize,
    /// Those that are pieces of a curve.
    pub(in super::super) curved: usize,
    /// How far the middle of one lies from its arc at most, metres.
    pub(in super::super) sag_m: f64,
    /// The largest turn between two stretches at a joint, degrees.
    pub(in super::super) turn_deg: f64,
    /// The widest gap at a joint, metres.
    pub(in super::super) gap_m: f64,
    /// The ends at a road's seam.
    pub(in super::super) at_road: usize,
    /// The metres of kerbed bare edge that keep no kerb without a Driveway or the entrance walk.
    pub(in super::super) left_out_m: f64,
}

fn point(p: [f32; 2]) -> DVec2 {
    DVec2::new(f64::from(p[0]), f64::from(p[1]))
}

fn point2(p: Vector2) -> DVec2 {
    point([p.x, p.y])
}

fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let along = b - a;
    let t = (p - a).dot(along) / along.length_squared().max(f64::MIN_POSITIVE);
    p.distance(a + along * t.clamp(0.0, 1.0))
}

// A stretch's end: the place, the direction out of its body, how the inner edge runs past it.
fn end_of(stretch: &EdgeStretch, end: usize) -> (DVec2, DVec2, f64) {
    let ends = [point(stretch.from), point(stretch.to)];
    let out = (ends[end] - ends[1 - end]).normalize();
    let mitre = match stretch.ends[end] {
        EdgeEnd::Corner { mitre_m } | EdgeEnd::Joint { mitre_m, .. } => f64::from(mitre_m),
        EdgeEnd::Free => 0.0,
    };
    (ends[end], out, mitre)
}

/// Checks the edges of `site`.
pub(in super::super) fn check_edges(site: &EdgeSite<'_>, standing: Standing<'_>) -> Checked {
    let mut checked = Checked::default();
    let stretches = plan_edges(site, standing);
    let rings = rounded_outline(site, standing).unwrap_or_default();
    checked.stretches = stretches.len();
    let drawn: Vec<Vec<Vector2>> = rings.iter().map(|ring| ring.chords(FINE_RAD).collect()).collect();
    let paved = |p: DVec2| {
        let p = Vector2::new(p.x as f32, p.y as f32);
        drawn.iter().any(|polygon| point_in_polygon_slice(p, polygon))
    };
    let arcs: Vec<(DVec2, f64)> = (rings.iter())
        .flat_map(|ring: &OutlineRing| {
            (0..ring.points.len()).filter_map(|i| {
                Some((DVec2::from_array(ring.centre(i)?), f64::from(ring.radii[i]).abs()))
            })
        })
        .collect();
    let mut wrong = Vec::new();
    for (i, stretch) in stretches.iter().enumerate() {
        let (a, b) = (point(stretch.from), point(stretch.to));
        let (length, along) = (a.distance(b), (b - a).normalize());
        let inward = point(stretch.inward);
        if stretch.curve {
            checked.curved += 1;
            let off = |(centre, radius): &(DVec2, f64), p: DVec2| (p.distance(*centre) - radius).abs();
            let arc = arcs.iter().find(|arc| off(arc, a).max(off(arc, b)) < 1.0e-3);
            let Some(arc) = arc else {
                wrong.push(format!("a curve's piece on no arc: {stretch:?}"));
                continue;
            };
            checked.sag_m = checked.sag_m.max(off(arc, (a + b) * 0.5));
        }
        for end in 0..2 {
            let (at, out, mitre) = end_of(stretch, end);
            let low = match stretch.ends[end] {
                EdgeEnd::Free => true,
                EdgeEnd::Joint { sunk_m, .. } => sunk_m == CURB_STEP_HEIGHT_M,
                EdgeEnd::Corner { .. } => false,
            };
            let seam = site.road_seams.iter().any(|[p, q]| segment_distance(at, point2(*p), point2(*q)) < 0.005);
            if seam {
                checked.at_road += 1;
                if !low && stretch.kind == SiteSurfaceEdge::Kerb {
                    wrong.push(format!("a kerb stands at the road: {stretch:?}"));
                }
            }
            let beside = |other: &(usize, &EdgeStretch)| {
                other.0 != i
                    && other.1.kind == stretch.kind
                    && end_of(other.1, 1 - end).0.distance(at) <= f64::from(CORNER_EPS_M)
            };
            let apart = |other: &(usize, &EdgeStretch)| end_of(other.1, 1 - end).0.distance(at);
            let others = stretches.iter().enumerate().filter(beside);
            let other = others.min_by(|p, q| apart(p).total_cmp(&apart(q)));
            let Some((_, other)) = other.filter(|_| !low) else {
                if !low || other.is_some() {
                    wrong.push(format!("end {end} meets {other:?}: {stretch:?}"));
                }
                continue;
            };
            let (there, back, other_mitre) = end_of(other, 1 - end);
            let width = f64::from(edge_width(stretch.kind));
            let inner = at + inward * width + out * mitre;
            let other_inner = there + point(other.inward) * width + back * other_mitre;
            let gap = at.distance(there).max(inner.distance(other_inner));
            match (stretch.ends[end], other.ends[1 - end]) {
                (
                    EdgeEnd::Joint { height_at, sunk_m, .. },
                    EdgeEnd::Joint { height_at: there, sunk_m: theirs, .. },
                ) => {
                    checked.gap_m = checked.gap_m.max(gap);
                    checked.turn_deg = checked.turn_deg.max(out.angle_to(-back).abs().to_degrees());
                    if gap > 0.001 {
                        wrong.push(format!("a joint open by {gap} m: {stretch:?} {other:?}"));
                    }
                    if height_at != there || sunk_m != theirs {
                        wrong.push(format!("a joint of two heights: {stretch:?} {other:?}"));
                    }
                }
                // A corner is as open as the two sides' ends lie apart.
                (EdgeEnd::Corner { .. }, EdgeEnd::Corner { .. }) if gap <= f64::from(CORNER_EPS_M) => {}
                _ => wrong.push(format!("a joint open by {gap} m: {stretch:?} {other:?}")),
            }
        }
        // The ground changes under the stone's outer face, [`CHANGE_M`] to either side at most.
        let steps = (length / SAMPLE_M).ceil().max(2.0) as usize;
        for k in 1..steps {
            let p = a + along * (length * k as f64 / steps as f64);
            if paved(p - inward * CHANGE_M) || !paved(p + inward * CHANGE_M) {
                wrong.push(format!("the ground does not change under the edge at {p}: {stretch:?}"));
                break;
            }
        }
    }
    // Every bare side of a kerbed surface has its kerb, or a reason not to.
    let material = |surface: usize| site.surfaces[surface].material;
    for side in bare_sides(&rings, material) {
        if site.kinds[side.surface] != SiteSurfaceEdge::Kerb {
            continue;
        }
        let ring = {
            let mut ring = OutlineRing::new(side.surface);
            let ends = [side.a, side.b].map(|[x, z]| Vector2::new(x as f32, z as f32));
            ring.push_side(ends[0], side.radius as f32, &[]);
            ring.push_side(ends[1], 0.0, &[]);
            ring
        };
        let line: Vec<DVec2> = ring.chords(FINE_RAD).map(point2).collect();
        let in_drive = |p: DVec2| {
            site.driveways.iter().any(|quad| {
                let quad = quad.map(point2);
                let centre = quad.iter().sum::<DVec2>() * 0.25;
                (0..4).all(|k| {
                    let along = (quad[(k + 1) % 4] - quad[k]).normalize();
                    let inside = along.perp_dot(p - quad[k]) * along.perp_dot(centre - quad[k]).signum();
                    inside > -0.015
                })
            })
        };
        // An arc that starts or ends in a Driveway goes whole.
        if side.radius != 0.0 && [side.a, side.b].into_iter().any(|p| in_drive(p.into())) {
            continue;
        }
        let mut left_out = 0.0;
        for pair in line.windows(2) {
            let steps = (pair[0].distance(pair[1]) / SAMPLE_M).ceil().max(1.0);
            for k in 0..steps as usize {
                let p = pair[0].lerp(pair[1], (k as f64 + 0.5) / steps);
                let near = |s: &EdgeStretch| segment_distance(p, point(s.from), point(s.to)) < 0.012;
                let walk = site.entrance_walk.is_some_and(|[door, front]| {
                    segment_distance(p, point2(door), point2(front)) < f64::from(ENTRANCE_GAP_HALF_M) + 0.03
                });
                if !in_drive(p) && !walk && !stretches.iter().any(near) {
                    left_out += pair[0].distance(pair[1]) / steps;
                }
            }
        }
        checked.left_out_m += left_out;
        if left_out >= f64::from(MIN_STRETCH_M) + SAMPLE_M {
            wrong.push(format!("{left_out:.2} m without a kerb: {side:?}"));
        }
    }
    if checked.sag_m > 0.002 + 1.0e-4 || checked.turn_deg > 12.1 || checked.gap_m > 0.001 {
        wrong.push(format!(
            "{} m off an arc, a turn of {} degrees, a joint open by {} m",
            checked.sag_m, checked.turn_deg, checked.gap_m
        ));
    }
    checked.wrong = wrong;
    checked
}

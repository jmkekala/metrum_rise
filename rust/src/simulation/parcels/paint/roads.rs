// SPDX-License-Identifier: GPL-3.0-or-later

//! What the brush reads of the roads (`docs/parcels.md` section 2, "roads hold the brush"):
//! the edge of road land as lattice segments with the road on their left, and the exact answer
//! to "is this point road land, and how far is it from the road".
//!
//! Road land is bounded by the roadbed's outer chains and wall runs of every grounded piece,
//! the same lines the block maker reads (`docs/parcels.md` section 3.2), put on the world's
//! millimetre lattice by the same rounding (`round(1000 x)`). That rounding of the
//! roadbed's `f64` points is the only floating point; everything after it is integers.

use super::super::blocks::lattice;
use super::super::geom::{cmp_products, cross, dot, len2, orient, sub};
use super::super::types::Point;
use crate::simulation::network::roadbed::{PieceId, RoadbedSystem};
use std::cmp::Ordering;

/// One segment of road land's edge on the world lattice (millimetres), from `[0]` to `[1]`,
/// with the road on its left.
pub type RoadEdge = [Point; 2];

/// How far round a point the edge of road land is looked for when telling whether the point is
/// road land: 64 m, more than half the widest road's land, so no point of road land is farther
/// than this from its edge.
pub const ROAD_REACH_MM: i64 = 64_000;

/// Where the paint reads road land from.
pub trait RoadLand {
    /// Puts into `out` (cleared first) every segment of road land's edge whose bounding box
    /// touches `bounds` (`[least x, least y, greatest x, greatest y]`, world millimetres,
    /// closed). It may give more; the order must depend on the roads alone.
    fn edges_in(&mut self, bounds: [i64; 4], out: &mut Vec<RoadEdge>);
}

// Whether the closed boxes of a segment and `bounds` meet.
fn touches(e: &RoadEdge, bounds: [i64; 4]) -> bool {
    e[0][0].min(e[1][0]) <= bounds[2]
        && e[0][0].max(e[1][0]) >= bounds[0]
        && e[0][1].min(e[1][1]) <= bounds[3]
        && e[0][1].max(e[1][1]) >= bounds[1]
}

/// Road land given as a plain list of segments: a test's roads, or a bridge's copy. `O(E)`
/// for `E` segments.
impl RoadLand for Vec<RoadEdge> {
    fn edges_in(&mut self, bounds: [i64; 4], out: &mut Vec<RoadEdge>) {
        out.clear();
        out.extend(self.iter().filter(|e| touches(e, bounds)));
    }
}

/// Road land read from the roadbed: the outer chains (a span's first two, every chain of a node
/// piece) and wall runs of the grounded pieces the roadbed's own index finds in the bounds.
pub struct RoadbedLand<'a> {
    roadbed: &'a RoadbedSystem,
    pieces: Vec<PieceId>,
}

impl<'a> RoadbedLand<'a> {
    /// Reads `roadbed` as it is now.
    pub fn new(roadbed: &'a RoadbedSystem) -> RoadbedLand<'a> {
        RoadbedLand {
            roadbed,
            pieces: Vec::new(),
        }
    }
}

impl RoadLand for RoadbedLand<'_> {
    /// `O(P log P + v)` for the `P` pieces of the query cells met and their `v` chain vertices.
    fn edges_in(&mut self, bounds: [i64; 4], out: &mut Vec<RoadEdge>) {
        out.clear();
        // a metre of margin: the pieces' own bounds are in f64 metres
        let metres = |v: i64, pad: f64| v as f64 / 1000.0 + pad;
        let query = [
            metres(bounds[0], -1.0),
            metres(bounds[1], -1.0),
            metres(bounds[2], 1.0),
            metres(bounds[3], 1.0),
        ];
        self.roadbed
            .grounded_pieces_in_bounds(query, &mut self.pieces);
        for &id in &self.pieces {
            let Some(mesh) = self.roadbed.piece_mesh(id) else {
                continue;
            };
            let positions = mesh.positions();
            // a span's chains past the first two bound no road land the block maker reads
            let outer = match id {
                PieceId::Span(_) => &mesh.outer_chains()[..mesh.outer_chains().len().min(2)],
                PieceId::Node(_) => mesh.outer_chains(),
            };
            for chain in outer.iter().chain(mesh.wall_runs()) {
                let at = |v: u32| {
                    let p = positions[v as usize];
                    [lattice(p.x), lattice(p.z)]
                };
                for pair in chain.vertices().windows(2) {
                    let e = [at(pair[0]), at(pair[1])];
                    if e[0] != e[1] && touches(&e, bounds) {
                        out.push(e);
                    }
                }
            }
        }
    }
}

/// A squared distance as the exact fraction `num / den`, `den` positive.
pub type Dist2 = (i128, i128);

/// What the edge of road land says about a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Near {
    /// Road land, or a point on its edge, or a point whose nearest edge is no clear boundary
    /// (two or more segments begin or end where it is nearest): the brush paints nothing there.
    Road,
    /// Land: the squared distance to the nearest edge of road land, or `None` when none lies
    /// within [`ROAD_REACH_MM`].
    Land(Option<Dist2>),
}

impl Near {
    /// Whether this is land closer to road land than `band` millimetres (strictly).
    pub fn within(self, band: i64) -> bool {
        match self {
            Near::Road => false,
            Near::Land(None) => false,
            Near::Land(Some((num, den))) => {
                let band2 = i128::from(band) * i128::from(band);
                cmp_products(num, 1, band2, den) == Ordering::Less
            }
        }
    }
}

// The nearest feature of an edge to a point.
#[derive(Clone, Copy)]
enum Feature {
    Vertex(Point),
    Interior(usize),
}

/// Where `p` lies against road land, from the segments `edges` (all those within
/// [`ROAD_REACH_MM`] of `p` must be among them).
///
/// The nearest point `q` of the edge of road land is found exactly (squared distances compared
/// as fractions). The segment from `p` to `q` meets no other edge, so `p` lies where the road
/// land lies just off `q` in the direction of `p`: left of the segment when `q` is inside one,
/// and in the corner's wedge when `q` is a vertex (left of both segments at a left turn, of
/// either at a right turn). Ties keep the first nearest in the order of `edges`; a nearest
/// vertex where not exactly one segment ends and one begins answers [`Near::Road`].
/// `O(E)` for `E` segments, no allocation.
pub fn near_road(edges: &[RoadEdge], p: Point) -> Near {
    let mut best: Option<(Dist2, Feature)> = None;
    for (k, e) in edges.iter().enumerate() {
        let (a, b) = (e[0], e[1]);
        let d = sub(b, a);
        let l2 = len2(d);
        if l2 == 0 {
            continue;
        }
        let t = dot(sub(p, a), d);
        let (dist, feature) = if t <= 0 {
            ((len2(sub(p, a)), 1), Feature::Vertex(a))
        } else if t >= l2 {
            ((len2(sub(p, b)), 1), Feature::Vertex(b))
        } else {
            let c = cross(d, sub(p, a));
            ((c * c, l2), Feature::Interior(k))
        };
        let nearer = match best {
            None => true,
            Some(((n, m), _)) => cmp_products(dist.0, m, n, dist.1) == Ordering::Less,
        };
        if nearer {
            best = Some((dist, feature));
        }
    }
    let Some((dist, feature)) = best else {
        return Near::Land(None);
    };
    if dist.0 == 0 {
        return Near::Road;
    }
    let reach2 = i128::from(ROAD_REACH_MM) * i128::from(ROAD_REACH_MM);
    if cmp_products(dist.0, 1, reach2, dist.1) == Ordering::Greater {
        return Near::Land(None);
    }
    let road = match feature {
        Feature::Interior(k) => orient(edges[k][0], edges[k][1], p) > 0,
        Feature::Vertex(v) => {
            let mut into = edges.iter().filter(|e| e[1] == v && e[0] != v);
            let mut out = edges.iter().filter(|e| e[0] == v && e[1] != v);
            match (into.next(), into.next(), out.next(), out.next()) {
                (Some(a), None, Some(b), None) => {
                    let (d1, d2, w) = (sub(v, a[0]), sub(b[1], v), sub(p, v));
                    let (c1, c2) = (cross(d1, w) > 0, cross(d2, w) > 0);
                    match cross(d1, d2).cmp(&0) {
                        Ordering::Greater => c1 && c2,
                        Ordering::Less => c1 || c2,
                        Ordering::Equal => c1,
                    }
                }
                _ => true,
            }
        }
    };
    if road {
        Near::Road
    } else {
        Near::Land(Some(dist))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A road 10 m wide along y = 0, from x = -100 m to 100 m, closed round its ends: its land's
    // edge runs counter-clockwise round it (the road on the left).
    fn straight_road() -> Vec<RoadEdge> {
        let ring = [
            [-100_000, -5_000],
            [100_000, -5_000],
            [100_000, 5_000],
            [-100_000, 5_000],
        ];
        (0..4).map(|k| [ring[k], ring[(k + 1) % 4]]).collect()
    }

    #[test]
    fn a_point_is_road_or_land_with_its_distance() {
        let edges = straight_road();
        assert_eq!(near_road(&edges, [0, 0]), Near::Road);
        assert_eq!(near_road(&edges, [3_000, 5_000]), Near::Road, "on the edge");
        assert_eq!(
            near_road(&edges, [3_000, 9_000]),
            Near::Land(Some((4_000 * 4_000 * 200_000 * 200_000, 200_000 * 200_000)))
        );
        // past a corner the nearest is the vertex
        assert_eq!(
            near_road(&edges, [103_000, 9_000]),
            Near::Land(Some((3_000 * 3_000 + 4_000 * 4_000, 1)))
        );
        assert!(near_road(&edges, [0, 9_999]).within(5_000));
        assert!(!near_road(&edges, [0, 10_000]).within(5_000));
        assert_eq!(near_road(&edges, [0, 70_000]), Near::Land(None));
        assert_eq!(near_road(&[], [0, 0]), Near::Land(None));
    }

    #[test]
    fn a_wedge_at_a_vertex_tells_road_from_land() {
        // an L of road land: its edge turns right at the inner corner (2, 2) and left at the
        // outer corners
        let ring = [
            [0, 0],
            [10_000, 0],
            [10_000, 2_000],
            [2_000, 2_000],
            [2_000, 10_000],
            [0, 10_000],
        ];
        let edges: Vec<RoadEdge> = (0..6).map(|k| [ring[k], ring[(k + 1) % 6]]).collect();
        // inside the L: nearest to a segment, and nearest to the inner corner
        assert_eq!(near_road(&edges, [1_000, 1_000]), Near::Road);
        assert_eq!(near_road(&edges, [1_500, 1_500]), Near::Road);
        // in the land beyond the inner corner a segment is always nearer than the corner
        assert_eq!(
            near_road(&edges, [5_000, 6_000]),
            Near::Land(Some((3_000 * 3_000 * 64_000_000, 64_000_000)))
        );
        assert_eq!(
            near_road(&edges, [3_000, 3_000]),
            Near::Land(Some((8_000_000 * 8_000_000, 64_000_000)))
        );
        // beyond an outer corner the corner is nearest
        assert_eq!(
            near_road(&edges, [11_000, 3_000]),
            Near::Land(Some((2_000_000, 1)))
        );
        assert_eq!(
            near_road(&edges, [11_000, -1_000]),
            Near::Land(Some((2_000_000, 1)))
        );
        // a vertex where two segments begin is no clear boundary
        let mut doubled = edges.clone();
        doubled.push([[10_000, 0], [9_000, 1_000]]);
        assert_eq!(near_road(&doubled, [11_000, -1_000]), Near::Road);
    }
}

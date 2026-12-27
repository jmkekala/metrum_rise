// SPDX-License-Identifier: GPL-3.0-or-later

//! The gravel shoulder of a road side without a sidewalk, as it is drawn.
//!
//! The roadbed holds a shoulder as a raised band 0.75 m wide, a kerb's height above the asphalt
//! (D6 in `docs/roads.md`), level with the ground outside. Drawn so, it reads as a wide pale kerb.
//! Here its edge on the asphalt goes down to the asphalt, so the strip rises to the ground over its
//! width and the kerb face below it closes. Only the drawn mesh changes: the pieces, their outer
//! chains, the terrain cut and every height query keep the raised band.
//!
//! How far a vertex goes down is read from the band's width there, so a span and the node piece
//! beyond its mouth agree bitwise, and a shoulder running into a kerb rises along the way.

use crate::simulation::network::roadbed::{BandKind, PieceMesh, RoadVec3, StripKind};
use godot::prelude::Vector2;
use std::collections::HashMap;

// A kerb is 0.15 m wide and a shoulder 0.75 m: between these widths the edge goes down.
const KERB_WIDTH_M: f64 = 0.25;
const SHOULDER_WIDTH_M: f64 = 0.65;

type PlanKey = [u64; 2];

fn plan_key(point: RoadVec3) -> PlanKey {
    [point.x.to_bits(), point.z.to_bits()]
}

struct AsphaltEdge {
    // The band's height at the asphalt and the asphalt's own.
    raised_y: f64,
    asphalt_y: f64,
    // The band's width here.
    width_m: f64,
}

impl AsphaltEdge {
    // 0 for a kerb, 1 for a shoulder.
    fn share(&self) -> f64 {
        ((self.width_m - KERB_WIDTH_M) / (SHOULDER_WIDTH_M - KERB_WIDTH_M)).clamp(0.0, 1.0)
    }

    fn drawn_y(&self) -> f64 {
        match self.share() {
            1.0 => self.asphalt_y,
            share => self.raised_y + (self.asphalt_y - self.raised_y) * share,
        }
    }
}

/// The lowered edge and the gravel of one piece's shoulders.
pub(super) struct ShoulderSlope {
    edges: HashMap<PlanKey, AsphaltEdge>,
    // The gravel share of the band's vertices away from the asphalt.
    outer: HashMap<PlanKey, f64>,
}

impl ShoulderSlope {
    /// The slope of `piece`'s shoulders, `None` where every band beside the asphalt is a kerb.
    /// `O(kerb triangles)`.
    pub(super) fn of(piece: &PieceMesh) -> Option<Self> {
        let point = |vertex: u32| piece.positions()[vertex as usize];
        let mut edges: HashMap<PlanKey, AsphaltEdge> = HashMap::new();
        for &vertex in piece.curb_face_triangles().iter().flatten() {
            let at = point(vertex);
            let edge = edges.entry(plan_key(at)).or_insert(AsphaltEdge {
                raised_y: at.y,
                asphalt_y: at.y,
                width_m: f64::INFINITY,
            });
            edge.raised_y = edge.raised_y.max(at.y);
            edge.asphalt_y = edge.asphalt_y.min(at.y);
        }
        // Each band edge that leaves the asphalt: the shortest at a vertex is the band's width.
        let across = |visit: &mut dyn FnMut(PlanKey, PlanKey, f64)| {
            for triangle in piece.band_triangles(BandKind::CurbOrShoulder) {
                for corner in 0..3 {
                    let (a, b) = (point(triangle[corner]), point(triangle[(corner + 1) % 3]));
                    let length = (b.x - a.x).hypot(b.z - a.z);
                    visit(plan_key(a), plan_key(b), length);
                    visit(plan_key(b), plan_key(a), length);
                }
            }
        };
        across(&mut |inner, outer, length| {
            if !edges.contains_key(&outer)
                && let Some(edge) = edges.get_mut(&inner)
            {
                edge.width_m = edge.width_m.min(length);
            }
        });
        // A face no band stands behind keeps its height.
        edges.retain(|_, edge| edge.width_m.is_finite() && edge.share() > 0.0);
        if edges.is_empty() {
            return None;
        }
        let mut outer_share: HashMap<PlanKey, f64> = HashMap::new();
        across(&mut |inner, outer, _| {
            if !edges.contains_key(&outer)
                && let Some(edge) = edges.get(&inner)
            {
                let share = outer_share.entry(outer).or_insert(0.0);
                *share = share.max(edge.share());
            }
        });
        Some(Self {
            edges,
            outer: outer_share,
        })
    }

    /// Where a top vertex of the piece is drawn.
    pub(super) fn top(&self, point: RoadVec3) -> RoadVec3 {
        match self.edges.get(&plan_key(point)) {
            Some(edge) if point.y == edge.raised_y => {
                RoadVec3::new(point.x, edge.drawn_y(), point.z)
            }
            _ => point,
        }
    }

    /// Where the bottom of a `kind` strip is drawn: as far below its top as before.
    pub(super) fn bottom(&self, point: RoadVec3, kind: StripKind) -> RoadVec3 {
        match self.edges.get(&plan_key(point)) {
            Some(edge) => {
                let raised = RoadVec3::new(point.x, edge.raised_y, point.z);
                if kind.bottom(raised) == point {
                    kind.bottom(self.top(raised))
                } else {
                    point
                }
            }
            None => point,
        }
    }

    /// The gravel share of a band vertex and its place across the strip, 0 at the asphalt and 1 at
    /// the ground: the shoulder's UVs.
    pub(super) fn gravel_uv(&self, point: RoadVec3) -> Vector2 {
        let key = plan_key(point);
        match self.edges.get(&key) {
            Some(edge) => Vector2::new(edge.share() as f32, 0.0),
            None => Vector2::new(self.outer.get(&key).map_or(0.0, |&share| share as f32), 1.0),
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Roadside drainage as a local upper bound on the base, before the cone passes.

use super::graded_sites::SiteBuffer;
use super::prune::box_distance;
use super::seams::{Seam, road_seam};
use super::tile::{grown, meets};
use crate::simulation::network::roadbed::{PieceId, RoadbedSystem};

// The outer arm ends at 5.4 m, with less than 1 m of longitudinal overlap.
pub(super) const REACH: f64 = 6.0;
// A changed endpoint can move the taper four metres down the next segment.
pub(super) const EDIT_REACH: f64 = 8.0;

#[derive(Default)]
pub(super) struct Ditches {
    runs: Vec<Run>,
    barriers: Vec<Seam>,
    lots: Vec<[[f64; 2]; 4]>,
    boxes: Vec<[f64; 4]>,
}

struct Run {
    seam: Seam,
    stops: [Option<[f64; 2]>; 2],
}

pub(super) fn possible(roads: &RoadbedSystem, pieces: &[PieceId]) -> bool {
    pieces.iter().any(|id| matches!(*id, PieceId::Span(i)
        if roads.span_piece(i).is_some_and(|span| span.ditches.contains(&true))))
}

impl Ditches {
    pub(super) fn gather(&mut self, roads: &RoadbedSystem, pieces: &[PieceId], rect: [f64; 4]) {
        self.runs.clear();
        self.barriers.clear();
        self.lots.clear();
        self.boxes.clear();
        if !possible(roads, pieces) {
            return;
        }
        roads.visit_chain_segments(grown(rect, REACH), pieces, |id, side, [a, b], _| {
            let seam = road_seam(a, b);
            let span = match id {
                PieceId::Span(i) => roads.span_piece(i).filter(|s| s.ditches[side]),
                PieceId::Node(_) => None,
            };
            let Some(span) = span else {
                self.barriers.push(seam);
                return;
            };
            let mesh = span.mesh();
            let chain = mesh.outer_chains()[side].vertices();
            let stops = [0, 1].map(|end| {
                let v = mesh.positions()[chain[end * (chain.len() - 1)] as usize];
                (span.ditch_stops[end ^ side] && box_distance([v.x, v.z, v.x, v.z], rect) <= 10.1)
                    .then_some([v.x, v.z])
            });
            self.runs.push(Run { seam, stops });
        });
    }

    pub(super) fn sites(&mut self, sites: &SiteBuffer, rect: [f64; 4]) {
        if self.is_empty() {
            return;
        }
        self.boxes.extend(sites.obstacles().filter(|b| meets(*b, grown(rect, REACH))));
        let near = grown(rect, REACH);
        for lot in &sites.lots {
            let points = lot.map(|v| [f64::from(v.x), f64::from(v.y)]);
            if !(points.iter().all(|p| p[0] < near[0]) || points.iter().all(|p| p[1] < near[1])
                || points.iter().all(|p| p[0] > near[2]) || points.iter().all(|p| p[1] > near[3]))
            {
                self.lots.push(points);
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    pub(super) fn inputs(&mut self, out: &mut Vec<[u64; 6]>) {
        out.clear();
        if self.is_empty() {
            return;
        }
        self.runs.sort_unstable_by_key(|r| (r.seam.key(), r.stops.map(|p| p.map(|v| v.map(f64::to_bits)))));
        out.push([self.runs.len() as u64, self.barriers.len() as u64, self.boxes.len() as u64,
            self.lots.len() as u64, 0, 0]);
        self.barriers.sort_unstable_by_key(Seam::key);
        self.boxes.sort_unstable_by_key(|b| b.map(f64::to_bits));
        self.lots.sort_unstable_by_key(|lot| lot.map(|p| p.map(f64::to_bits)));
        for run in &self.runs {
            out.push(run.seam.key());
            let [[a, b], [c, d]] = run.stops.map(|p| p.unwrap_or([f64::INFINITY; 2]));
            out.push([a, b, c, d, 0., 0.].map(f64::to_bits));
        }
        out.extend(self.barriers.iter().map(Seam::key));
        for &[a, b, c, d] in &self.boxes {
            out.push([a, b, c, d, 1., 1.].map(f64::to_bits));
        }
        for &lot in &self.lots {
            for i in [0, 2] {
                let [[a, b], [c, d]] = [lot[i], lot[i + 1]];
                out.push([a, b, c, d, 2., 2.].map(f64::to_bits));
            }
        }
    }

    // A half metre of undisturbed ground before the four metre taper.
    fn clearance(&self, x: f64, z: f64, axis: [f64; 2]) -> f64 {
        let mut d: f64 = 4.5;
        let point = [x, z, x, z];
        for &area in &self.boxes {
            d = d.min(box_distance(area, point));
        }
        for lot in &self.lots {
            let mut positive = false;
            let mut negative = false;
            for i in 0..4 {
                let [a, b] = lot[i];
                let [c, e] = lot[(i + 1) % 4];
                let (u, v) = (c - a, e - b);
                let cross = u * (z - b) - v * (x - a);
                positive |= cross > 0.0;
                negative |= cross < 0.0;
                let len2 = u * u + v * v;
                if len2 > 0.0 {
                    let t = (((x - a) * u + (z - b) * v) / len2).clamp(0.0, 1.0);
                    d = d.min(((x - a - t * u).powi(2) + (z - b - t * v).powi(2)).sqrt());
                }
            }
            if positive != negative {
                return 0.0;
            }
        }
        // Opposing banks of another drained road also interrupt a ditch.
        let opposing = self.runs.iter().map(|r| &r.seam).filter(|s| {
            (s.b[0] - s.a[0]) * axis[0] + (s.b[2] - s.a[2]) * axis[1] < 0.0
        });
        for seam in self.barriers.iter().chain(opposing) {
            if box_distance(seam.box_xz(), point) < d {
                d = d.min(seam.at(x, z).distance);
            }
        }
        d - 0.5
    }

    pub(super) fn bound_at(&self, x: f64, z: f64) -> f64 {
        self.runs.iter().fold(f64::INFINITY, |h, run| h.min(self.bound(run, x, z).0))
    }

    // Height cap and depth below the edge, for the wet bottom.
    fn bound(&self, run: &Run, x: f64, z: f64) -> (f64, f32) {
        let [a, h, b] = run.seam.a;
        let [c, k, e] = run.seam.b;
        let (u, v) = (c - a, e - b);
        let len = (u * u + v * v).sqrt();
        let d = ((x - a) * v - (z - b) * u) / len;
        if !(0.0..5.4).contains(&d) {
            return (f64::INFINITY, 0.0);
        }
        let along = ((x - a) * u + (z - b) * v) / len;
        let s = along.clamp(0.0, len);
        // Beyond an endpoint, close the section instead of sweeping a circular trench.
        let over = (along - s).abs();
        if over >= 1.0 {
            return (f64::INFINITY, 0.0);
        }
        let t = s / len;
        let mut ease = self.clearance(x, z, [u, v]) / 4.0;
        for &[px, pz] in run.stops.iter().flatten() {
            // Shorter than the taper beside lots: the bank a culvert pipe comes out of.
            let stop = ((a + t * u - px).powi(2) + (b + t * v - pz).powi(2)).sqrt();
            ease = ease.min(stop / 2.5);
        }
        let w = smooth(ease) * smooth(1.0 - over);
        if w == 0.0 {
            return (f64::INFINITY, 0.0);
        }
        let upper = 0.5 * d;
        let offset = upper - w * (upper - profile(d));
        (h + t * (k - h) + offset, (-offset).max(0.0) as f32)
    }

    // Reuse the deck height buffer after its caps have been folded into the raster.
    pub(super) fn raster(&self, xs: &[f64], zs: &[f64], out: &mut [f64], depth: &mut Vec<f32>) {
        if self.is_empty() {
            return;
        }
        depth.clear();
        depth.resize(out.len(), 0.0);
        for run in &self.runs {
            let [a, b, c, d] = grown(run.seam.box_xz(), REACH);
            let cols = xs.partition_point(|&x| x < a)..xs.partition_point(|&x| x <= c);
            let start = zs.partition_point(|&z| z < b);
            let stop = zs.partition_point(|&z| z <= d);
            for (row, &z) in zs[start..stop].iter().enumerate() {
                for i in cols.clone() {
                    let at = (start + row) * xs.len() + i;
                    let (cap, drop) = self.bound(run, xs[i], z);
                    if cap < out[at] {
                        out[at] = cap;
                        depth[at] = drop;
                    } else if cap == out[at] {
                        depth[at] = depth[at].max(drop);
                    }
                }
            }
        }
    }
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// Quadratic joins at the bank and invert. The outer arm overtakes the cut cone at 5.4 m.
fn profile(d: f64) -> f64 {
    if d < 0.15 {
        0.0
    } else if d < 0.45 {
        -(d - 0.15).powi(2) / 1.2
    } else if d < 1.3 {
        -0.5 * (d - 0.3)
    } else if d < 2.5 {
        -0.6 + 0.625 * (d - 1.7).powi(2)
    } else {
        d - 2.7
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{bake_with, compiled, terrain};
    use super::super::tile::Evaluation;
    use super::super::*;
    use crate::simulation::network::graph::{RegionGraph, SidewalkSides, SidewalkWidths};
    use crate::simulation::network::roadbed::fixtures::{point, road_edge};
    use crate::simulation::network::types::NodeType;
    use godot::prelude::Vector2;

    fn country() -> RegionGraph {
        let mut graph = RegionGraph::new();
        let [a, b] = [-60., 60.].map(|x| graph.add_node(point(x, 0., false), NodeType::Junction));
        let mut edge = road_edge(a, b, vec![point(-60., 0., false), point(60., 0., false)], 7.);
        edge.gravel = true;
        edge.sidewalk_widths = SidewalkWidths::new(2., 2.).unwrap();
        graph.add_edge(edge);
        graph.rebuild_intersection_clips();
        graph
    }

    struct Farm;

    impl SiteSource for Farm {
        fn ready(&self) -> bool {
            true
        }

        fn sites_in_bounds(&self, _: [f64; 4], out: &mut SiteBuffer) {
            out.push_built_lot([[10., 5.5], [30., 5.5], [30., 25.], [10., 25.]].map(Vector2::from_array));
        }
    }

    #[test]
    fn ditch_profile_both_sides_and_frontage() {
        let roads = compiled(&country());
        for base in [0., -3., 3.] {
            let terrain = terrain(|_, _| base);
            let surface = GradedSurface {
                terrain: &terrain, roadbed: &roads, sites: &Farm, query_index: None,
            };
            let mut scratch = QueryScratch::default();
            let mut h = |x, z| surface.ground_height_at(x, z, &mut scratch);
            for side in [-1., 1.] {
                let bottom = h(0., 7. * side);
                assert!(bottom < -0.5, "{base} {side} {bottom}");
                if base == -3. {
                    assert!((bottom + 0.75).abs() < 0.01);
                } else {
                    assert!(bottom > -0.65);
                    assert!(h(0., 8. * side) > bottom);
                }
            }
            if base == 0. {
                assert_eq!(h(20., 7.), 0.);
                assert!(h(20., -7.) < -0.5);
                assert!(h(60., 7.) > -0.05);
            }
            let tile = TileKey { x: 0, z: 0 };
            let bake = |mode| bake_with(&terrain, &roads, &Farm, &[tile], Level::Gl0, mode);
            let lanes = bake(Evaluation::Lanes);
            let full = bake(Evaluation::Unpruned);
            let p = &lanes[0];
            let bottom = p.texels[15 * p.samples[0] + 1];
            assert_eq!(bottom[3] > 0.5, base >= 0.0);
            for level in [Level::Gl1, Level::Gl2, Level::Gl3 { step: 2 }] {
                let at = |mode| bake_with(&terrain, &roads, &Farm, &[tile], level, mode);
                let pruned = at(Evaluation::Lanes);
                let reference = at(Evaluation::Unpruned);
                for (a, b) in pruned[0].texels.iter().zip(&reference[0].texels) {
                    assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits));
                }
            }
            for (a, b) in p.texels.iter().zip(&full[0].texels) {
                assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits));
            }
            for i in 0..120 {
                for j in 10..22 {
                    let delta = p.texels[(j + 1) * p.samples[0] + i + 1][0];
                    assert_eq!(h(i as f64 * 0.5, j as f64 * 0.5), base as f64 + delta as f64);
                }
            }
        }
    }

    #[test]
    fn ditch_fades_at_a_junction_and_bridge_but_crosses_a_plain_joint() {
        use crate::simulation::network::roadbed::fixtures::{hub_graph, t_junction};
        use crate::simulation::network::types::EdgeClass;

        let terrain = terrain(|_, _| 0.);
        for (junction, bridge) in [(true, false), (false, true), (false, false)] {
            let mut graph = if junction {
                t_junction(false)
            } else {
                hub_graph(&[0., 180.], (1, 1), false).0
            };
            for edge in graph.edges_iter_mut() {
                edge.gravel = true;
                edge.sidewalk_widths = SidewalkWidths::new(2., 2.).unwrap();
            }
            if bridge {
                graph.edge_mut(1).class = EdgeClass::Bridge;
            }
            graph.rebuild_intersection_clips();
            let roads = compiled(&graph);
            let surface = GradedSurface {
                terrain: &terrain,
                roadbed: &roads,
                sites: &NoSites,
                query_index: None,
            };
            let mut scratch = QueryScratch::default();
            let mut height = |x| surface.ground_height_at(x, -7., &mut scratch);
            assert!(height(30.) < -0.5);
            assert_eq!(height(0.) < -0.5, !junction && !bridge);
            if bridge {
                assert!(!roads.span_piece(1).unwrap().ditches.contains(&true));
            }
        }
    }

    #[test]
    fn ditch_edit_and_rebuild() {
        let mut graph = country();
        let terrain = terrain(|_, _| 0.);
        let mut roads = compiled(&graph);
        roads.take_terrain_changes();
        let tile = TileKey { x: 0, z: 0 };
        let bake = |r: &super::RoadbedSystem| bake_with(&terrain, r, &NoSites, &[tile], Level::Gl0, Evaluation::Lanes);
        let original = bake(&roads);
        for (gravel, sides, count) in [
            (false, SidewalkSides::BOTH, 0), (false, SidewalkSides::LEFT, 1),
            (false, SidewalkSides::NONE, 2), (true, SidewalkSides::BOTH, 2),
        ] {
            let old = roads.clone();
            graph.edge_mut(0).gravel = gravel;
            graph.edge_mut(0).set_sidewalks(sides);
            roads.mark_edge_dirty(0);
            roads.compile_dirty(&graph);
            let changes = roads.take_terrain_changes();
            let mut dirty = Vec::new();
            dirty_tiles_for_road_changes(
                &terrain, &old, &roads, &NoSites, &changes, Level::Gl0,
                &mut SelectScratch::default(), &mut dirty,
            );
            assert!(dirty.contains(&tile));
            assert!(!dirty.contains(&TileKey { x: 3, z: 3 }));
            let span = roads.span_piece(0).unwrap();
            assert_eq!(span.ditches.iter().filter(|v| **v).count(), count);
            let fresh = compiled(&graph);
            assert_eq!(bake(&roads)[0].texels, bake(&fresh)[0].texels);
        }
        assert_eq!(bake(&roads)[0].texels, original[0].texels);
    }
}

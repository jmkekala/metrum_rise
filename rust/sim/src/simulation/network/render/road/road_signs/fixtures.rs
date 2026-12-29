// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_signs::tests` that other test modules use too.

use crate::simulation::network::graph::{Edge, Node, RegionGraph};
use crate::simulation::network::lanes::LaneSystem;
use crate::simulation::network::render::road::RoadRenderer;
use crate::simulation::network::render::road::road_signs::{RoadSign, order_signs};
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::types::{EdgeClass, NodeType, TransitFlags, TransitType};
use crate::simulation::terrain::{TerrainSystem, render_frame_centre};
use godot::prelude::Vector3;
use std::collections::{BTreeSet, HashMap};

pub(super) type Fixture = (RegionGraph, LaneSystem, RoadbedSystem, TerrainSystem);

pub(super) fn fixture(
    points: &[Vector3],
    links: &[(usize, usize, u8, u8)],
) -> (RegionGraph, LaneSystem, RoadbedSystem, TerrainSystem) {
    let nodes = points
        .iter()
        .map(|&pos| Node {
            pos,
            node_type: NodeType::default(),
            lane_connections: HashMap::new(),
            crosswalk_overrides: HashMap::new(),
            retired: false,
            turning_circle: None,
        })
        .collect();
    let edges = links
        .iter()
        .map(|&(start, end, fwd, bkw)| {
            let geometry = vec![points[start], points[end]];
            Edge {
                start_node: start as u32,
                end_node: end as u32,
                primary_type: TransitType::Road,
                allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
                sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
                class: EdgeClass::Standard,
                width: f32::from(fwd + bkw) * crate::config::LANE_WIDTH,
                fwd_lanes: fwd,
                bkw_lanes: bkw,
                speed_limit: 50.0 / 3.6,
                physical_length: points[start].distance_to(points[end]),
                physical_geometry: geometry.clone(),
                geometry,
                ..Edge::default()
            }
        })
        .collect();
    let mut graph = RegionGraph::new();
    graph.set_nodes_edges_for_test(nodes, edges);
    graph.rebuild_all_indices();
    // Disable procedural zebras in the baseline fixture; crossing tests enable one explicitly.
    for (edge, &(start, end, _, _)) in links.iter().enumerate() {
        graph.set_crosswalk_override(start as u32, edge, false);
        graph.set_crosswalk_override(end as u32, edge, false);
    }
    let terrain = TerrainSystem::with_chunking(256, 256, 1.0, 8, 0.0);
    let mut surface = RoadbedSystem::new(64.0);
    surface.compile_dirty(&graph);
    let mut lanes = LaneSystem::new();
    lanes.rebuild(&mut graph);
    (graph, lanes, surface, terrain)
}

pub(super) fn junction() -> (RegionGraph, LaneSystem, RoadbedSystem, TerrainSystem) {
    junction_with_lanes(1, 1)
}

pub(super) fn junction_with_lanes(
    fwd: u8,
    bkw: u8,
) -> (RegionGraph, LaneSystem, RoadbedSystem, TerrainSystem) {
    let points = [
        Vector3::ZERO,
        Vector3::new(120.0, 0.0, 0.0),
        Vector3::new(-120.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 120.0),
    ];
    let (mut graph, mut lanes, mut surface, terrain) =
        fixture(&points, &[(0, 1, fwd, bkw), (2, 0, 1, 1), (0, 3, 1, 1)]);
    // Keep one authoritative zebra, on edge 0. No crossing geometry is constructed by the test:
    // the crossing moves the junction's mouth on edge 0, so the roadbed is laid out again.
    graph.set_crosswalk_override(0, 0, true);
    graph.set_crosswalk_override(0, 1, false);
    graph.set_crosswalk_override(0, 2, false);
    surface.clear();
    surface.compile_dirty(&graph);
    lanes.rebuild(&mut graph);
    (graph, lanes, surface, terrain)
}

pub(super) fn generate(
    f: &(RegionGraph, LaneSystem, RoadbedSystem, TerrainSystem),
) -> super::super::NetworkMeshData {
    RoadRenderer.generate_mesh_data_with_surface(&f.0, &f.3, &f.2)
}

pub(super) fn bytes(signs: &[RoadSign]) -> Vec<u32> {
    signs
        .iter()
        .flat_map(|s| {
            [
                s.position.x.to_bits(),
                s.position.y.to_bits(),
                s.position.z.to_bits(),
                s.yaw.to_bits(),
                s.kind as u32,
            ]
        })
        .collect()
}

pub(super) fn assert_chunk_output(f: &mut (RegionGraph, LaneSystem, RoadbedSystem, TerrainSystem)) {
    let first = generate(f);
    assert_eq!(bytes(&first.road_signs), bytes(&generate(f).road_signs));
    let chunks: BTreeSet<_> = (-3..=3)
        .flat_map(|x| (-3..=3).map(move |z| (x, z)))
        .collect();
    let partitioned = RoadRenderer.generate_mesh_chunks_with_surface(
        &f.0,
        &mut f.1,
        &f.3,
        &crate::simulation::terrain::graded::NoSites,
        &f.2,
        &chunks,
        None,
        &Default::default(),
    );
    let (ox, oz) = f.2.chunk_origin_m();
    let mut restored = Vec::new();
    for (&(x, z), mesh) in &partitioned {
        assert!(mesh.render_payload_is_valid());
        for sign in &mesh.road_signs {
            let mut sign = *sign;
            let span = f.2.chunk_span_m();
            sign.position.x += render_frame_centre(ox + x as f32 * span, span);
            sign.position.z += render_frame_centre(oz + z as f32 * span, span);
            restored.push(sign);
        }
    }
    order_signs(&mut restored);
    assert_eq!(restored.len(), first.road_signs.len());
    for (a, b) in restored.iter().zip(&first.road_signs) {
        assert_eq!(a.kind, b.kind);
        assert!((a.position - b.position).length() < 1e-4);
        assert_eq!(a.yaw.to_bits(), b.yaw.to_bits());
    }
    for (&chunk, expected) in &partitioned {
        let rebuilt = RoadRenderer.generate_mesh_chunks_with_surface(
            &f.0,
            &mut f.1,
            &f.3,
            &crate::simulation::terrain::graded::NoSites,
            &f.2,
            &BTreeSet::from([chunk]),
            None,
            &Default::default(),
        );
        let actual = rebuilt
            .get(&chunk)
            .map(|mesh| bytes(&mesh.road_signs))
            .unwrap_or_default();
        assert_eq!(
            actual,
            bytes(&expected.road_signs),
            "individual chunk {chunk:?}"
        );
    }
}

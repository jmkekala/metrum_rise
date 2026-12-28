// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_preview` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::core::road_preview::{
    RoadPreview, RoadPreviewRequest, road_tool_snapshot_from_core,
};
use crate::nodes::sim::core::road_tool_context::RoadPreviewContext;
use crate::simulation::network::graph::RoadMedian;
use crate::simulation::network::roadbed::{PieceId, PieceMesh};
use godot::prelude::Vector3;
use std::collections::BTreeMap;
use std::sync::Arc;

// A piece's vertex position bits and triangles, in mesh order.
pub(super) type MeshBits = (Vec<[u64; 3]>, Vec<[u32; 3]>);

fn mesh_bits(mesh: &PieceMesh) -> MeshBits {
    let positions = mesh
        .positions()
        .iter()
        .map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
        .collect();
    (positions, mesh.triangles().to_vec())
}

pub(super) fn piece_mesh(core: &SimCore, id: PieceId) -> Option<&PieceMesh> {
    let roadbed = &core.transit_network.roadbed;
    match id {
        PieceId::Span(edge) => roadbed.span_piece(edge).map(|span| span.mesh()),
        PieceId::Node(node) => roadbed.node_piece(node).map(|piece| piece.mesh()),
    }
}

// Every published piece, with its mesh address and bits.
pub(super) fn pieces(core: &SimCore) -> BTreeMap<PieceId, (*const PieceMesh, MeshBits)> {
    let everywhere = [f64::MIN, f64::MIN, f64::MAX, f64::MAX];
    core.transit_network
        .roadbed
        .pieces_in_bounds(everywhere)
        .map(|(id, _)| {
            let mesh = piece_mesh(core, id).expect("listed pieces are published");
            (id, (std::ptr::from_ref(mesh), mesh_bits(mesh)))
        })
        .collect()
}

// The road tool's context as a publication leaves it: terrain inputs rebuilt first.
pub(super) fn context(core: &mut SimCore) -> RoadPreviewContext {
    core.refresh_road_terrain_inputs();
    RoadPreviewContext::capture(road_tool_snapshot_from_core(core).expect("current roadbed"))
}

pub(super) fn preview(context: &mut RoadPreviewContext, points: &[Vector3]) -> RoadPreview {
    preview_with(context, points, None)
}

// A 1 + 1 stroke's preview with `median` (`ROAD-80`).
pub(super) fn preview_with(
    context: &mut RoadPreviewContext,
    points: &[Vector3],
    median: Option<RoadMedian>,
) -> RoadPreview {
    let surface_generation = context.view.surface_generation;
    context.preview_road(RoadPreviewRequest {
        parking: Default::default(),
        surface_generation,
        points: points.to_vec(),
        fwd_lanes: 1,
        bkw_lanes: 1,
        snap_to_existing_roads: true,
        profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
        median,
        attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
    })
}

pub(super) fn commit(
    core: &mut SimCore,
    points: &[Vector3],
    preview: Option<Arc<RoadPreview>>,
) -> crate::nodes::sim::core::road_commit::RoadCommitOutcome {
    commit_with(core, points, None, preview)
}

// A 1 + 1 stroke's commit with `median` (`ROAD-80`).
pub(super) fn commit_with(
    core: &mut SimCore,
    points: &[Vector3],
    median: Option<RoadMedian>,
    preview: Option<Arc<RoadPreview>>,
) -> crate::nodes::sim::core::road_commit::RoadCommitOutcome {
    let outcome = core.commit_road(
        RoadCommitRequest {
            parking: Default::default(),
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
    outcome
}

// The preview's chunks as Godot composes them over the view's published chunks (each one's hidden
// runs dropped, its overlay merged) against the chunks the commit then published: layers,
// crossing frames and owner runs bitwise (`ROAD-68-H` round 3). The overlays carry no lights or
// signs. Returns whether an overlay paints a crossing.
pub(super) fn assert_preview_composes_committed(
    core: &SimCore,
    view_chunks: &crate::simulation::network::render::RoadChunkMap,
    pieces: &crate::nodes::sim::core::road_preview::RoadPreviewPieces,
    label: &str,
) -> bool {
    use crate::simulation::network::NetworkMeshData;
    let chunks = pieces.chunks.as_ref().expect("the view's chunks compose");
    assert!(!pieces.changed_chunks.is_empty());
    let mut painted = false;
    for chunk in &pieces.changed_chunks {
        let published = view_chunks.get(chunk).map(|mesh| &**mesh);
        let composed = match chunks.get(chunk) {
            Some(preview) => {
                assert!(
                    preview.overlay.street_lights.is_empty() && preview.overlay.road_signs.is_empty(),
                    "{label}: an overlay places no lights or signs"
                );
                let positions: usize = preview
                    .hidden
                    .iter()
                    .map(|&[_, start, end]| (end - start) as usize)
                    .sum();
                assert_eq!(positions, preview.hidden_positions.len());
                painted |= preview.overlay.road_crossings.iter().any(|paint| paint.z > 0.0);
                Some(NetworkMeshData::compose_preview(
                    published,
                    &preview.overlay,
                    &preview.hidden,
                ))
            }
            None => None,
        };
        let shown = composed.as_ref().or(published);
        match (shown, core.cached_road_mesh_chunks.get(chunk)) {
            (Some(shown), Some(committed)) => assert!(
                shown.same_surfaces(committed),
                "{label}: chunk {chunk:?} composes the committed chunk"
            ),
            (Some(shown), None) => {
                assert!(shown.is_empty(), "{label}: chunk {chunk:?} composes to nothing")
            }
            (None, committed) => assert!(
                committed.is_none_or(|mesh| mesh.is_empty()),
                "{label}: chunk {chunk:?} stays empty"
            ),
        }
    }
    painted
}

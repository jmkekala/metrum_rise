// SPDX-License-Identifier: GPL-3.0-or-later

//! Span pieces: the existing section model between an edge's two mouth stations.
//!
//! The product rules are the legacy section model, unchanged: stations at the physical knots,
//! class steps of 8 / 12 / 10 m, a 2 m cadence through profile transitions, protected samples,
//! a section frame from centered secants with exact mouth directions, the junction profile-plane
//! blend, and the bisected shared axis at pass-through nodes. A span runs between the mouth sections its two
//! node pieces evaluated; an end without a node piece (a pass-through node) evaluates its own at
//! the graph clip.
//!
//! A pass-through node's crossing (D8) is span-owned: it lies on its arm's span from the node's
//! mouth out to the crosswalk depth, square to the road at its middle, where the span keeps a
//! section row. Lanes read its kerb points and sidewalk ends from that section through
//! [`pass_through_crossing`], the span model the compile builds the row with; the span piece
//! keeps the row's kerb vertices ([`SpanPiece::crosswalk_kerbs`]) for zebra paint and signs, in
//! the order and precision lanes publish them ([`crossing_kerbs_right_first`]).

mod model;

use model::SpanModel;
pub(crate) use model::SpanScratch;
pub(crate) use model::incident_direction;
pub(crate) use model::NOSE_CLEARANCE_M;
pub(super) use model::RowKind;
pub(super) use model::{
    PASS_THROUGH_DOT_THRESHOLD, WIDTH_CHANGE_TAPER_MAX_M, WIDTH_CHANGE_TAPER_MIN_M,
    WIDTH_CHANGE_TAPER_WIDTH_FACTOR, edge_points, is_surface_edge,
};

use super::arms::{span_end, tunnels_continue};
use super::lining::LiningEnd;
use super::index::{PieceFootprint, RenderGrid};
use super::layout::{ArmKey, CROSSWALK_DEPTH_M, EdgeEnd};
use super::mesh::{PieceMesh, SpanEnd, SpanRows, StripKind, build_span_mesh};
use super::node::plan_node;
use super::profile::RoadProfile;
use super::{RoadSection, RoadVec3};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::{EdgeClass, TransitFlags, TransitType};
use godot::prelude::Vector3;
use std::sync::Arc;

/// Cross-section at one end of a span: evaluated once, by the node piece at that end (or by the
/// span model at a pass-through node), and copied into every piece that meets there, so their
/// shared vertices are bit-identical.
#[derive(Clone, Debug, PartialEq)]
pub struct MouthSection {
    /// The evaluated section at the mouth station.
    pub section: RoadSection,
    /// Profile the section was evaluated with; its levels place the curb-face vertex pairs.
    pub profile: RoadProfile,
    /// Section vertices left to right: one per band boundary per level, so a ground / raised
    /// boundary has two vertices with equal XZ, the left band's first.
    pub vertices: Box<[RoadVec3]>,
}

/// Immutable span piece of one edge: its sections between the two mouths and their mesh.
#[derive(Debug, PartialEq)]
pub struct SpanPiece {
    edge_idx: usize,
    // The edge's start and end nodes when built, so a reconnected edge's old nodes rebuild.
    nodes: [u32; 2],
    sections: Box<[RoadSection]>,
    start_mouth: Arc<MouthSection>,
    end_mouth: Arc<MouthSection>,
    // Crossing line of a pass-through crossing at the start and end (D8), with its row's two
    // carriageway-edge vertices, right side first.
    crossings: [Option<(f32, [Vector3; 2])>; 2],
    // A standard edge's span stands on the terrain; a bridge's or tunnel's does not, so its
    // chains are no terrain loops (`ROAD-68-E` terrain changes).
    grounded: bool,
    pub(crate) ditches: [bool; 2],
    pub(crate) ditch_stops: [bool; 2],
    // A tunnel's span lies under the ground (`ROAD-61`).
    buried: bool,
    mesh: Arc<PieceMesh>,
    footprint: PieceFootprint,
}

impl SpanPiece {
    /// Owning edge id.
    pub fn edge_idx(&self) -> usize {
        self.edge_idx
    }

    /// Sections from the start mouth to the end mouth, in increasing station order.
    pub fn sections(&self) -> &[RoadSection] {
        &self.sections
    }

    /// Mouth section at the edge's start node.
    pub fn start_mouth(&self) -> &MouthSection {
        &self.start_mouth
    }

    /// Mouth section at the edge's end node.
    pub fn end_mouth(&self) -> &MouthSection {
        &self.end_mouth
    }

    /// The piece's mesh.
    pub fn mesh(&self) -> &PieceMesh {
        &self.mesh
    }

    /// Span stations `(low, high)` of the crossing strip a pass-through node at `end` puts on
    /// this span (D8): from its mouth out to the crosswalk depth. A section row lies on the
    /// strip's middle, the crossing line. `None` when that node does not cross this span.
    pub fn crossing_strip_m(&self, end: EdgeEnd) -> Option<(f32, f32)> {
        let half_depth_m = (0.5 * CROSSWALK_DEPTH_M) as f32;
        self.crossing(end)
            .map(|(s_m, _)| (s_m - half_depth_m, s_m + half_depth_m))
    }

    /// Kerb points of the crossing a pass-through node at `end` puts on this span, right side
    /// first: the carriageway-edge vertices of the span's row on the crossing line, bitwise the
    /// points the pedestrian lanes walk. `None` when that node does not cross this span.
    pub fn crosswalk_kerbs(&self, end: EdgeEnd) -> Option<[Vector3; 2]> {
        self.crossing(end).map(|(_, kerbs)| kerbs)
    }

    fn crossing(&self, end: EdgeEnd) -> Option<(f32, [Vector3; 2])> {
        match end {
            EdgeEnd::Start => self.crossings[0],
            EdgeEnd::End => self.crossings[1],
        }
    }

    /// The strip bottoms below each section row's two outer vertices, negative lateral side
    /// first, in row order (`TERRAIN-07-B`): on a bridge, the edges of the concrete slab under its
    /// deck, which its fascias share. `None` without strips (a tunnel).
    pub fn strip_bottom_rows(&self) -> Option<impl Iterator<Item = [RoadVec3; 2]> + '_> {
        let kind = self.mesh.strip_kind()?;
        let positions = self.mesh.positions();
        // `build_span_mesh`'s chains: the first runs forward along slot 0, the second back along
        // the last slot.
        let [left, right] = [0, 1].map(|chain| self.mesh.outer_chains()[chain].vertices());
        Some(
            left.iter()
                .zip(right.iter().rev())
                .map(move |(&left, &right)| {
                    [left, right].map(|vertex| kind.bottom(positions[vertex as usize]))
                }),
        )
    }

    pub(super) fn shared_mesh(&self) -> &Arc<PieceMesh> {
        &self.mesh
    }

    pub(super) fn footprint(&self) -> &PieceFootprint {
        &self.footprint
    }

    // Whether the edge was a standard (grounded) edge when the span was built.
    pub(super) fn grounded(&self) -> bool {
        self.grounded
    }

    // Whether the edge was a tunnel when the span was built.
    pub(super) fn buried(&self) -> bool {
        self.buried
    }

    pub(super) fn nodes(&self) -> [u32; 2] {
        self.nodes
    }
}

/// Builds the span piece of `edge_idx` between the node pieces' mouth sections at its start and
/// end, or `None` when the edge has no span: it is missing, deleted, not a road or footpath, or
/// its two mouths leave no length between them.
///
/// `O(sections * bands)` plus the piece grid; allocates only the piece.
pub(crate) fn build_span_piece(
    graph: &RegionGraph,
    edge_idx: usize,
    mouths: [Option<&Arc<MouthSection>>; 2],
    grid: RenderGrid,
    scratch: &mut SpanScratch,
) -> Option<SpanPiece> {
    let SpanScratch {
        points,
        cumulative,
        stations,
        protected,
        footprint,
        kinds,
        row_starts,
    } = scratch;
    let model = SpanModel::new(
        graph,
        edge_idx,
        points,
        cumulative,
        mouths.map(|mouth| mouth.map(Arc::as_ref)),
    )?;
    let own_mouth = |end: EdgeEnd| Arc::new(model.mouth_section(end));
    let start_mouth = mouths[0].map_or_else(|| own_mouth(EdgeEnd::Start), Arc::clone);
    let end_mouth = mouths[1].map_or_else(|| own_mouth(EdgeEnd::End), Arc::clone);
    model.interior_stations(stations, protected);
    let mut sections = Vec::with_capacity(stations.len() + 2);
    sections.push(start_mouth.section.clone());
    sections.extend(stations.iter().map(|&s_m| model.section_at(s_m)));
    sections.push(end_mouth.section.clone());
    let edge = graph.edge(edge_idx);
    // A standard edge's span stands on the terrain and hangs skirts; a bridge closes its deck's
    // sides down to its slab; a tunnel's sides are its bore's (`TERRAIN-07-C`).
    let strips = match edge.class {
        EdgeClass::Standard => Some(StripKind::Skirt),
        EdgeClass::Bridge => Some(StripKind::Fascia),
        EdgeClass::Tunnel => None,
    };
    // Each end row closed as its node's arms say (`TERRAIN-07-C`, T22): a structure's free end
    // capped, a grounded span's mouth into a structure walled, a bridge's mouth onto the ground
    // closed below its slab by the abutment face, a tunnel's marked a portal row.
    let ends = [edge.start_node, edge.end_node]
        .map(|node| span_end(graph, graph.get_valid_node(node), edge_idx));
    // A tunnel's span is lined (`ROAD-61`): open where another tunnel continues it, an end wall
    // where it ends underground, a collar at a portal row or where it opens onto a bridge.
    let nodes = [edge.start_node, edge.end_node].map(|node| graph.get_valid_node(node));
    let lining = (edge.class == EdgeClass::Tunnel).then(|| {
        [0, 1].map(|end| match ends[end] {
            SpanEnd::Cap(_) => LiningEnd::Closed,
            SpanEnd::Shared if tunnels_continue(graph, nodes[end]) => LiningEnd::Open,
            _ => LiningEnd::Portal,
        })
    });
    // A divided span's rows by kind: mouth rows up to each nose's tip, body rows between
    // (`ROAD-80`).
    kinds.clear();
    if model.body_layout().is_some() {
        kinds.extend(sections.iter().map(|section| model.row_kind(section.s_m)));
    }
    let rows = SpanRows {
        mouth: model.layout(),
        body: model.body_layout().map(|body| (body, kinds.as_slice())),
    };
    let mesh = build_span_mesh(
        &sections,
        (&start_mouth, &end_mouth),
        rows,
        strips,
        ends,
        lining,
        row_starts,
    );
    let rows = sections.len();
    let footprint = match model.body_layout() {
        None => {
            let stride = model.layout().stride();
            PieceFootprint::of_span(
                &mesh,
                rows,
                |row| (row - 1) * stride..(row + 1) * stride,
                grid,
                footprint,
            )
        }
        Some(_) => {
            let starts = row_starts.as_slice();
            PieceFootprint::of_span(
                &mesh,
                rows,
                |row| starts[row - 1] as usize..starts[row + 1] as usize,
                grid,
                footprint,
            )
        }
    };
    // A crossing's kerbs are its section row's carriageway-edge vertices in the mesh, the
    // vertices `pass_through_crossing` evaluates for the lanes.
    let crossings = [EdgeEnd::Start, EdgeEnd::End].map(|end| {
        let s_m = model.crossing_m(end)?;
        let row = sections.iter().position(|section| section.s_m == s_m);
        debug_assert!(row.is_some(), "a span keeps a row on its crossing line");
        let (first, last) = model.layout().carriageway_edge_slots()?;
        let row = &mesh.positions()[row_starts[row?] as usize..];
        Some((
            s_m,
            crossing_kerbs_right_first([row[first], row[last]], end),
        ))
    });
    let road = edge.class == EdgeClass::Standard && !mesh.retained()
        && edge.primary_type == TransitType::Road && edge.allowed_types & TransitFlags::CAR != 0
        && edge.roundabout.is_none();
    let ditches = [false, true].map(|positive| {
        road && (edge.gravel || !edge.sidewalk_sides().on_lateral(positive))
    });
    let ditch_stops = [0, 1].map(|i| {
        if !ditches.contains(&true) || mouths[i].is_some() {
            return true;
        }
        let adjacent = graph.node_adjacency(nodes[i]);
        adjacent.len() != 2 || adjacent.iter().any(|&id| {
            if id == edge_idx {
                return false;
            }
            let other = graph.edge(id);
            let reversed = (graph.get_valid_node(other.start_node) == nodes[i]) == (i == 0);
            other.class != EdgeClass::Standard || other.roundabout.is_some()
                || other.primary_type != TransitType::Road || other.gravel != edge.gravel
                || [false, true].into_iter().any(|side| {
                    other.sidewalk_sides().on_lateral(side ^ reversed)
                        != edge.sidewalk_sides().on_lateral(side)
                })
        })
    });
    Some(SpanPiece {
        ditches,
        ditch_stops,
        edge_idx,
        nodes,
        sections: sections.into_boxed_slice(),
        start_mouth,
        end_mouth,
        crossings,
        grounded: edge.class == EdgeClass::Standard,
        buried: edge.class == EdgeClass::Tunnel,
        mesh: Arc::new(mesh),
        footprint,
    })
}

/// A pass-through crossing's kerb points in `f32`, right side first as a layout's are, from its
/// section row's carriageway-edge vertices, negative lateral side first: walking away from the
/// node at `end`, the right side is the negative lateral one at an edge's start and the positive
/// one at its end. The one function span pieces and pedestrian lanes publish them with.
pub(super) fn crossing_kerbs_right_first(
    [negative, positive]: [RoadVec3; 2],
    end: EdgeEnd,
) -> [Vector3; 2] {
    let kerb = |p: RoadVec3| Vector3::new(p.x as f32, p.y as f32, p.z as f32);
    match end {
        EdgeEnd::Start => [kerb(negative), kerb(positive)],
        EdgeEnd::End => [kerb(positive), kerb(negative)],
    }
}

/// A pass-through node's crossing on one arm's span, from the span's own section function.
pub(super) struct SpanCrossing {
    /// Horizontal centreline metres from the node to the crossing line, the station measure of
    /// `NodeArms` and the lanes.
    pub(super) station_m: f64,
    /// The span's section on the crossing line.
    pub(super) section: RoadSection,
    /// The section row's two carriageway-edge vertices, negative lateral side first.
    pub(super) kerbs: [RoadVec3; 2],
}

/// The crossing that arm `arm`'s pass-through node puts on its span, or `None` when it puts none
/// there. The span model is built as [`RoadbedSystem::compile_dirty`] builds it: with the far
/// node's planned mouth, or the graph clip where that node has no piece. So the crossing section
/// is bitwise the span's row on the crossing line, whichever runs first.
///
/// `O(far node plan + edge points)`; allocates the span model's buffers.
///
/// [`RoadbedSystem::compile_dirty`]: super::RoadbedSystem::compile_dirty
pub(super) fn pass_through_crossing(graph: &RegionGraph, arm: ArmKey) -> Option<SpanCrossing> {
    let edge = graph.get_edge(arm.edge)?;
    let (far_end, far_node) = match arm.end {
        EdgeEnd::Start => (EdgeEnd::End, edge.end_node),
        EdgeEnd::End => (EdgeEnd::Start, edge.start_node),
    };
    let far_plan = plan_node(graph, graph.get_valid_node(far_node))
        .ok()
        .flatten();
    let far_mouth = far_plan.as_ref().and_then(|plan| {
        plan.mouth(ArmKey {
            edge: arm.edge,
            end: far_end,
        })
    });
    let mouths = match arm.end {
        EdgeEnd::Start => [None, far_mouth],
        EdgeEnd::End => [far_mouth, None],
    };
    let (mut points, mut cumulative) = (Vec::new(), Vec::new());
    let model = SpanModel::new(
        graph,
        arm.edge,
        &mut points,
        &mut cumulative,
        mouths.map(|mouth| mouth.map(Arc::as_ref)),
    )?;
    let s_m = model.crossing_m(arm.end)?;
    let section = model.section_at(s_m);
    let kerbs = model.carriageway_edge_vertices(&section)?;
    Some(SpanCrossing {
        station_m: model.horizontal_station_m(s_m, arm.end),
        section,
        kerbs,
    })
}

#[cfg(test)]
mod median_tests;
#[cfg(test)]
mod tests;

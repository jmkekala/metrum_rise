// SPDX-License-Identifier: GPL-3.0-or-later

//! Constructive roadbed (`ROAD-68`): road cross-section profiles, immutable road pieces, the
//! road chunk index and visible-surface queries, all derived from the road graph.
//!
//! Junction, bend and terminal nodes get node pieces from their layouts (`ROAD-68-C`), and span
//! pieces run between the mouth sections those node pieces evaluate. `docs/roads.md` owns the
//! contract and the gate plan.

mod arms;
#[cfg(test)]
pub(crate) mod fixtures;
mod geometry;
mod index;
mod layout;
mod lining;
mod mesh;
mod node;
mod profile;
mod query;
mod section;
mod span;
mod system;
mod terrain;
mod walkways;

pub use arms::NodeRole;
pub(crate) use arms::{
    FarEnd, NodeArms, arm_edge_needed_m, arm_max_station_m, crossing_arm_eligible,
    directions_pass_through, edges_pass_through, empty_joint, far_end_kind, far_end_reserve_m,
    has_vehicle_turn_rules, is_tunnel_approach, joint_reserve_m, medians_line_up, node_role,
    nodes_beyond_joints, painted_median_continues, plain_road_joint, ring_level,
    road_end_neighbours, road_ends_among, sole_edge,
};
pub(crate) use layout::{CROSSWALK_DEPTH_M, MIN_MOUTH_STATION_M, SIDEWALK_CORNER_RADIUS_M};
pub(crate) use span::NOSE_CLEARANCE_M;
pub(crate) use geometry::CoverageTriangle;
// The demolition highlight of a built parcel triangulates its polygon (`PARCEL-10`).
pub(crate) use geometry::triangulate_constrained_rings_xz;
#[cfg(test)]
pub(crate) use geometry::RoadSurfaceTriangleQueryIndex;
pub use layout::{
    ArmBand, ArmInput, ArmKey, ArmKnot, ArmLayout, ArmSide, BoundaryBand, BoundaryTaper,
    CircleRim, CoreVertex, CoreVertexSource, Corner, CornerTangent, Crosswalk, EdgeEnd, JunctionLayout, LayoutError,
    NodeKind, SectionLine, SectorBoundary, SectorKind, SectorLayout, Side,
};
// The types of `JunctionLayout::attachments`, for readers outside the roadbed (`PARCEL-06`).
pub use layout::{AttachedEdge, Attachment, BoundaryPoint};
pub use lining::{
    COLLAR_HEIGHT_M, LiningPart, TUNNEL_COVER_M, TUNNEL_EARTH_COVER_M, TUNNEL_LINING_HEIGHT_M,
    TUNNEL_LINING_THICKNESS_M, VEHICLE_CLEARANCE_M,
};
pub use mesh::{BRIDGE_DECK_DEPTH_M, OuterChain, PieceMesh, SKIRT_DEPTH_M, StripKind};
pub(crate) use node::{check_node, terminal_plane};
pub use node::{NodeError, NodePiece};
pub use profile::{BandKind, CURB_STEP_HEIGHT_M, Level, MedianEdges, ProfileBand, RoadProfile};
pub(crate) use profile::ground_seat_m;
pub(crate) use profile::CURB_BAND_WIDTH_M;
pub(crate) use profile::{
    LEFT_POCKET_TAPER_M, MAX_ROADBED_HALF_WIDTH_M, PocketNarrowing, SHOULDER_BAND_WIDTH_M,
    preview_candidate_roadbed_half_width_m, shoulder_share, side_band_width_m, visual_roadbed_half_width_m,
    widest_side_band_width_m,
};
pub(crate) use query::{GroundedPieceScratch, LocalSurfaceQuery};
pub use query::{LaneSurfaceQuery, PieceId, WallSegment};
pub use section::{RoadBand, RoadSection};
pub(crate) use span::incident_direction;
pub use span::{MouthSection, SpanPiece};
pub(crate) use system::RoadbedScratch;
pub use system::{RebuiltOwners, RoadbedDelta, RoadbedRestore, RoadbedSystem};
pub use terrain::TerrainChanges;
pub(crate) use walkways::{FootpathJoin, MouthFrame, NodeWalkways, SidewalkEnd};

/// Road chunk key `(x, z)` in the terrain-aligned render grid of a [`RoadbedSystem`].
pub type SurfaceChunkKey = (i32, i32);
/// Roadbed 2-D geometry in world XZ metres.
pub type RoadVec2 = glam::DVec2;
/// Roadbed 3-D geometry in world XYZ metres.
pub type RoadVec3 = glam::DVec3;

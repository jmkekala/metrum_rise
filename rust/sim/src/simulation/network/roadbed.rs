// SPDX-License-Identifier: GPL-3.0-or-later

//! Constructive roadbed (`ROAD-68`): road cross-section profiles, immutable road pieces, the
//! road chunk index and visible-surface queries, all derived from the road graph.
//!
//! Junction, bend and terminal nodes get node pieces from their layouts (`ROAD-68-C`), and span
//! pieces run between the mouth sections those node pieces evaluate. `docs/roads.md` owns the
//! contract and the gate plan.

mod arms;
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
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
pub use arms::{
    FarEnd, NodeArms, crossing_arm_eligible, far_end_kind, joint_reserve_m, nodes_beyond_joints,
    plain_road_joint, sole_edge,
};
pub(crate) use arms::{
    arm_edge_needed_m, arm_max_station_m, directions_pass_through, edges_pass_through, empty_joint,
    far_end_reserve_m, has_vehicle_turn_rules, is_tunnel_approach, medians_line_up, node_role,
    painted_median_continues, ring_level, road_end_neighbours, road_ends_among,
};
pub use layout::CROSSWALK_DEPTH_M;
pub(crate) use layout::{MIN_MOUTH_STATION_M, SIDEWALK_CORNER_RADIUS_M};
pub(crate) use span::NOSE_CLEARANCE_M;
pub use geometry::CoverageTriangle;
// The demolition highlight of a built parcel triangulates its polygon (`PARCEL-10`).
pub use geometry::triangulate_constrained_rings_xz;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use geometry::RoadSurfaceTriangleQueryIndex;
pub use layout::{
    ArmBand, ArmInput, ArmKey, ArmKnot, ArmSide, EdgeEnd, JunctionLayout, LayoutError, NodeKind,
};
pub use layout::{
    ArmLayout, BoundaryBand, BoundaryTaper, CircleRim, CoreVertex, CoreVertexSource, Corner,
    CornerTangent, Crosswalk, SectionLine, SectorBoundary, SectorKind, SectorLayout, Side,
};
// The types of `JunctionLayout::attachments`, for readers outside the roadbed (`PARCEL-06`).
pub use layout::{AttachedEdge, Attachment, BoundaryPoint};
pub use lining::{COLLAR_HEIGHT_M, TUNNEL_LINING_HEIGHT_M, TUNNEL_LINING_THICKNESS_M};
pub use lining::{LiningPart, TUNNEL_COVER_M, TUNNEL_EARTH_COVER_M, VEHICLE_CLEARANCE_M};
pub use mesh::PieceMesh;
pub use mesh::{BRIDGE_DECK_DEPTH_M, OuterChain, SKIRT_DEPTH_M, StripKind};
pub use node::check_node;
pub(crate) use node::terminal_plane;
pub use node::NodeError;
pub use node::NodePiece;
pub use profile::{BandKind, CURB_STEP_HEIGHT_M, Level, RoadProfile};
pub use profile::{MedianEdges, ProfileBand};
pub use profile::ground_seat_m;
pub(crate) use profile::CURB_BAND_WIDTH_M;
pub use profile::{
    MAX_ROADBED_HALF_WIDTH_M, preview_candidate_roadbed_half_width_m, visual_roadbed_half_width_m,
    widest_side_band_width_m,
};
pub(crate) use profile::{
    LEFT_POCKET_TAPER_M, PocketNarrowing, SHOULDER_BAND_WIDTH_M, shoulder_share, side_band_width_m,
};
pub(crate) use query::{GroundedPieceScratch, LocalSurfaceQuery};
pub use query::PieceId;
pub use query::{LaneSurfaceQuery, WallSegment};
pub use section::{RoadBand, RoadSection};
pub(crate) use span::incident_direction;
pub use span::{MouthSection, SpanPiece};
pub use system::RoadbedScratch;
pub use system::{RebuiltOwners, RoadbedDelta, RoadbedRestore, RoadbedSystem};
pub use terrain::TerrainChanges;
pub(crate) use walkways::{FootpathJoin, MouthFrame, NodeWalkways, SidewalkEnd};

/// Road chunk key `(x, z)` in the terrain-aligned render grid of a [`RoadbedSystem`].
pub type SurfaceChunkKey = (i32, i32);
/// Roadbed 2-D geometry in world XZ metres.
pub type RoadVec2 = glam::DVec2;
/// Roadbed 3-D geometry in world XYZ metres.
pub type RoadVec3 = glam::DVec3;

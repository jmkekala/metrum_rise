// SPDX-License-Identifier: GPL-3.0-or-later

//! A building placed on a parcel of the parcel book (`docs/parcels.md` sections 18.1 and 18.2,
//! `PARCEL-08` round G1b): the slot, the pose, the street attachment and the built parcel.
//!
//! **The slot** ([`BuildingAllocator::resolve_parcel_slot`]). An asset and a free plot of the
//! book (`ParcelBook::plot_to_build`: a free parcel or a joined plot with the frontage it was
//! picked with). The asset's need (`AssetEntry::plot_need`, its cell lot in millimetres) is
//! placed in the plot by `parcels::place::place_site`: the first rectangle `rect_fit` finds
//! is where the site stands, its pose in integers and once in floats. The whole plot is the
//! building's; no trim. Then the street attachment, derived from the pose (section 18.2): the
//! rectangle's front centre projected onto the ground roads near it (the road-edge R-tree), the
//! nearest by its road-side connection point, gives the road edge, side and place along it
//! (`frontage_t`). The checks, in order, each a refusal with its
//! reason ([`ParcelSlotRejection`]): the asset is legal on the plot's land use; the need fits
//! at the frontage; a road of the block whose side the projection confirms; that side takes
//! buildings (a sidewalk); no standing flat support or field overlaps the site;
//! every Driveway's point on the front line stands within `MAX_FRONT_GAP_M` of its connection
//! point on its road (`DrivewayOffStreet`, new); then today's site support solve on the
//! rectangle as on a lot (walls on a road, a Driveway at a junction, the Driveways' road
//! heights, the pad, its ramps and the neighbours).
//!
//! **The placement** ([`BuildingAllocator::place_on_parcel`]). The built parcel is recorded
//! in the book with its land use, generation and the rectangle that placed it
//! (`ParcelBook::add_built_site`); the building's land is `LandId::built(id)`; its applicant
//! stream is seeded with the free key it was placed from (never the built id, whose bit
//! `CITY_APPLICANT_SEEDS` shares); then the allocator's own placement
//! (`place_building_instance`): the indices, the entrance cache, the site and its terrain
//! outbox, the yard, all as for a lot.
//!
//! Nothing in the running game calls this module yet: growth reads parcels from round G2.

use super::super::geometry::{MAX_FRONT_GAP_M, frontage_side_offset_m};
use super::{AssetPlacementParams, ResolvedPlacement};
use crate::simulation::buildings::allocator::{
    BuildingAllocator, DemandSpawnPlacementRejection, LandId,
};
use crate::simulation::economy::definitions::{RuntimeEconomyCatalog, RuntimeEconomyTuning};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::book::{BuiltRecord, ParcelBook, PlotToBuild};
use crate::assets::asset::PlotNeed;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::place::{PlacedSite, Plot, SavedSite, place_site};
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::zoning::ZoningSystem;
use godot::prelude::Vector2;

mod growth;
#[cfg(test)]
mod growth_tests;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use growth::{free_land_available, free_land_plot};

/// Why an asset is not placed on a free plot (section 18.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParcelSlotRejection {
    /// The asset is no zoned building with a need, or its economy profile does not resolve.
    AssetUnavailable,
    /// The asset is not legal on the plot's land use (its zoning profile).
    NotLegal,
    /// The need does not fit the plot at the frontage it was picked with.
    NoFit,
    /// The rectangle stands at no street edge of the block, or its front centre lies on the
    /// other side of that edge's road.
    NoStreet,
    /// The road side the building would front takes no buildings (no sidewalk).
    NoSidewalk,
    /// A standing building's flat support or a field overlaps the site.
    Overlaps,
    /// A Driveway's point on the front line stands more than `MAX_FRONT_GAP_M` from its
    /// connection point on its road: a wide rectangle on the chord of a sharp curve, or a
    /// station past the road's end (section 18.1, new).
    DrivewayOffStreet,
    /// Today's site support solve refused the rectangle, as it refuses a lot.
    Site(DemandSpawnPlacementRejection),
}

/// A resolved placement on a free plot: what [`BuildingAllocator::place_on_parcel`] writes.
pub(crate) struct ParcelSlot {
    placement: ResolvedPlacement,
    // the plot's free key: the applicant seed
    key: u64,
    record: BuiltRecord,
    saved: SavedSite,
}

impl ParcelSlot {
    /// The support height the site solve chose for the slot, metres.
    pub(crate) fn support_height_m(&self) -> f32 {
        self.placement.support_height_m
    }
}

impl BuildingAllocator {
    /// Resolves `asset_id` on the free plot `plot` of the block `block` (the book's
    /// `plot_to_build` and `store().block(plot.block)`), with every check of sections 18.1 and
    /// 18.2, writing nothing. The refusal names the first check that failed.
    ///
    /// Bound: one `rect_fit` (`O(n log n)` for the plot's `n` vertices, section 6),
    /// `O(log E + r x knots)` for the attachment (the `r` roads near the front),
    /// `O(Driveways x knots)` for the verge check, and today's site support solve.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve_parcel_slot(
        &self,
        asset_id: &str,
        plot: &PlotToBuild,
        block: &RoadBlock,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
    ) -> Result<ParcelSlot, ParcelSlotRejection> {
        let params = self
            .asset_placement_params(asset_id, catalog)
            .ok_or(ParcelSlotRejection::AssetUnavailable)?;
        let need = (self.registry.get(asset_id))
            .and_then(|entry| entry.plot_need())
            .ok_or(ParcelSlotRejection::AssetUnavailable)?;
        let profile_id = self.parcel_profile_id(&params, plot.land_use, zoning)?;
        let pose = parcel_pose(
            &need,
            &plot_of(plot),
            block,
            graph,
            &mut RectScratch::default(),
        )?;
        let mut placement = ResolvedPlacement {
            replaced_building: None,
            asset_id: asset_id.to_owned(),
            build_generation: plot.generation,
            zone_profile_runtime_id: profile_id,
            zone_type: params.zone_type,
            initial_level: params.initial_level,
            // the land until the built parcel is recorded (`place_on_parcel`)
            parcel_id: LandId::free(plot.key),
            edge_idx: pose.edge_idx,
            side: pose.side,
            cell_x: 0,
            width_cells: params.width_cells,
            depth_cells: params.depth_cells,
            zone_cell_m: zoning.config.zone_cell_m,
            center_2d: pose.center,
            support_height_m: 0.0,
            facing_dir: pose.facing,
            frontage_t: pose.frontage_t,
            side_offset_m: frontage_side_offset_m(graph.edge(pose.edge_idx), pose.side),
            front_gap_m: [0.0; 3],
            side_road: None,
            plot: None,
        };
        self.check_parcel_placement(&placement, graph)?;
        self.prepare_site_support(&mut placement, &[], graph, road_surface, terrain, &mut None)
            .map_err(ParcelSlotRejection::Site)?;
        let polygon = (plot.polygon.iter())
            .map(|p| [p[0] + plot.origin[0], p[1] + plot.origin[1]])
            .collect();
        Ok(ParcelSlot {
            placement,
            key: plot.key,
            record: BuiltRecord {
                polygon,
                land_use: plot.land_use,
                build_generation: plot.generation,
            },
            saved: pose.placed.saved,
        })
    }

    // The checks of a resolved placement on a plot after its pose and attachment (section
    // 18.1): no standing flat support or field overlaps it, and every Driveway stands at its
    // street.
    fn check_parcel_placement(
        &self,
        placement: &ResolvedPlacement,
        graph: &RegionGraph,
    ) -> Result<(), ParcelSlotRejection> {
        if self.placement_overlaps_existing_flat_support(placement) {
            return Err(ParcelSlotRejection::Overlaps);
        }
        if self.driveway_off_street(placement, graph) {
            return Err(ParcelSlotRejection::DrivewayOffStreet);
        }
        Ok(())
    }

    /// Places a resolved slot (section 19.3, "a queued spawn at its minute", the placement):
    /// records its built parcel in `book` with the rectangle that placed it, and places the
    /// building on it through the allocator's own placement, its land `LandId::built(id)` and
    /// its applicant stream seeded with the plot's free key. Returns the building's index.
    /// Never refuses. Adopt the book first. The book's `add_built` and today's placement.
    pub(crate) fn place_on_parcel(
        &mut self,
        book: &mut ParcelBook,
        slot: ParcelSlot,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> usize {
        let ParcelSlot {
            mut placement,
            key,
            record,
            saved,
        } = slot;
        let id = book.add_built_site(record, saved);
        placement.parcel_id = LandId::built(id);
        let building_idx = self.place_building_instance(placement, Some(key), catalog, tuning);
        self.parcel_buildings
            .insert(id, self.building_handles.handle(building_idx));
        building_idx
    }

    // The zoning profile of the plot's land use that the asset is legal on: the one profile the
    // land use's zone type and density give. `O(1)`.
    fn parcel_profile_id(
        &self,
        params: &AssetPlacementParams,
        land_use: LandUse,
        zoning: &ZoningSystem,
    ) -> Result<u16, ParcelSlotRejection> {
        let (zone_type, density) = land_use.zoning();
        let id = (zoning.profiles)
            .runtime_id_for_zone_density(zone_type, density)
            .ok_or(ParcelSlotRejection::NotLegal)?;
        let legal =
            zoning
                .profiles
                .asset_is_legal(id, params.zone_type, &params.density, &params.tags)
                && params.corner_side.is_none();
        legal.then_some(id).ok_or(ParcelSlotRejection::NotLegal)
    }

    // Whether a Driveway's point on the front line stands more than `MAX_FRONT_GAP_M` from its
    // connection point on its road (section 18.1, the drive on the street within the parcel's
    // frontage). `O(Driveways x knots of the road)`.
    fn driveway_off_street(&self, placement: &ResolvedPlacement, graph: &RegionGraph) -> bool {
        let half_depth = placement.depth_cells as f32 * placement.zone_cell_m * 0.5;
        let front_centre = placement.center_2d + placement.facing_dir * half_depth;
        let along = Vector2::new(placement.facing_dir.y, -placement.facing_dir.x);
        self.placement_driveways(placement, graph).any(|driveway| {
            let on_front = front_centre + along * (driveway.pos - front_centre).dot(along);
            Self::claimed_road_side_connection_pos(
                graph,
                driveway.edge_idx,
                driveway.side,
                driveway.edge_t,
            )
            .is_none_or(|connection| connection.distance_to(on_front) > MAX_FRONT_GAP_M)
        })
    }
}

// Where an asset's need stands on a plot and the street it is attached to (sections 18.1 and
// 18.2): the pose in floats, the road edge, side and place along it.
#[derive(Clone, Copy)]
pub(super) struct ParcelPose {
    pub(super) placed: PlacedSite,
    pub(super) center: Vector2,
    pub(super) facing: Vector2,
    pub(super) edge_idx: usize,
    pub(super) side: i8,
    pub(super) frontage_t: f32,
}

// A plot to build as `place_site` reads it.
fn plot_of(plot: &PlotToBuild) -> Plot<'_> {
    Plot {
        origin: plot.origin,
        polygon: &plot.polygon,
        front: &plot.front,
    }
}

// The pose of `need` on `plot` of `block` and its street attachment, with the first refusal of
// these steps: the need fits at the frontage (`NoFit`), a ground road near its front
// (`NoStreet`), whose side takes buildings (`NoSidewalk`). One `rect_fit` and the attachment;
// no allocation beyond `scratch`'s.
pub(super) fn parcel_pose(
    need: &PlotNeed,
    plot: &Plot<'_>,
    block: &RoadBlock,
    graph: &RegionGraph,
    scratch: &mut RectScratch,
) -> Result<ParcelPose, ParcelSlotRejection> {
    let placed = place_site(plot, need, scratch).ok_or(ParcelSlotRejection::NoFit)?;
    let engine = placed.pose.to_engine();
    let (edge_idx, side, frontage_t) =
        street_attachment(block, &placed.rect, graph).ok_or(ParcelSlotRejection::NoStreet)?;
    if !graph.takes_buildings(edge_idx, side) {
        return Err(ParcelSlotRejection::NoSidewalk);
    }
    Ok(ParcelPose {
        placed,
        center: Vector2::new(engine.center_x, engine.center_y),
        facing: Vector2::new(engine.facing_dir[0], engine.facing_dir[1]),
        edge_idx,
        side,
        frontage_t,
    })
}

// The street attachment of a rectangle placed in `block` (section 18.2): the rectangle's front
// centre projected onto the centreline of each ground road whose box lies within
// `ATTACHMENT_SEARCH_M` of it (the road-edge R-tree); of those, the one whose road-side
// connection point at the projection lies nearest the front centre, ties by edge id, as the
// attachment repair's search (`closest_repair_frontage`) picks, gives the edge, the side the
// point lies on and the place along the edge. The side's sidewalk is the caller's check.
// `None` when no road is near. `O(log E + r x knots)` for the `r` roads found; no allocation
// (the tree is visited, round G2).
//
// A block names no road per street edge (round W2's labels were removed in round G1c,
// `docs/parcels.md` section 19.20): a label of graph ids made the store remake the blocks
// along a split road, and a straight outline edge thinned through a corner named the cross
// street's road. The projection needs no label.
fn street_attachment(
    block: &RoadBlock,
    rect: &crate::simulation::parcels::rect::FoundRect,
    graph: &RegionGraph,
) -> Option<(usize, i8, f32)> {
    // the front centre in the block's frame: `anchor + (t dir + h left(dir)) / |dir|^2` at
    // `t = along + width / 2`, `h = across`, in f64, then world metres (the projection is a
    // float search, as every attachment's is)
    let (ax, ay) = (rect.anchor[0] as f64, rect.anchor[1] as f64);
    let (ux, uy) = (rect.dir[0] as f64, rect.dir[1] as f64);
    let l2 = ux * ux + uy * uy;
    let t = rect.along as f64 + rect.width as f64 * 0.5;
    let h = rect.across as f64;
    let metres = |mm: f64| (mm / 1000.0) as f32;
    let front = Vector2::new(
        metres(ax + (t * ux - h * uy) / l2 + block.origin[0] as f64),
        metres(ay + (t * uy + h * ux) / l2 + block.origin[1] as f64),
    );
    let r = ATTACHMENT_SEARCH_M;
    let mut best: Option<(f32, usize, i8, f32)> = None;
    // the R-tree's visiting order is unspecified: the least distance wins, ties by edge id
    graph.visit_edges_near_aabb(
        godot::prelude::Vector3::new(front.x - r, 0.0, front.y - r),
        godot::prelude::Vector3::new(front.x + r, 0.0, front.y + r),
        |edge_idx| {
            let Some(road) = graph.get_edge(edge_idx) else {
                return;
            };
            if !graph.fronts_ground(edge_idx) {
                return;
            }
            let Some(projection) =
                BuildingAllocator::project_point_to_edge_centerline(edge_idx, road, front)
            else {
                return;
            };
            let side = projection.side;
            let Some(connection) = BuildingAllocator::claimed_road_side_connection_pos(
                graph,
                edge_idx,
                side,
                projection.t,
            ) else {
                return;
            };
            let d2 = connection.distance_squared_to(front);
            if best.is_none_or(|(least, edge, ..)| d2 < least || (d2 == least && edge_idx < edge))
            {
                best = Some((d2, edge_idx, side, projection.t));
            }
        },
    );
    best.map(|(_, edge_idx, side, t)| (edge_idx, side, t))
}

// How far from a rectangle's front centre a road's box is looked for: a block's curb stands
// within half the widest road and its sidewalks of the road's centreline.
const ATTACHMENT_SEARCH_M: f32 = 40.0;

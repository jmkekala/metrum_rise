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

use crate::simulation::zoning::ZoningProfileRegistry;
use super::super::geometry::{MAX_FRONT_GAP_M, frontage_side_offset_m};
use super::{AssetPlacementParams, ResolvedPlacement};
use crate::simulation::buildings::allocator::{
    BuildingAllocator, DemandSpawnPlacementRejection, LandId, RimEnd,
};
use crate::simulation::economy::definitions::{RuntimeEconomyCatalog, RuntimeEconomyTuning};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::book::{BuiltRecord, ParcelBook, PlotToBuild};
use crate::assets::AssetEntry;
use crate::assets::asset::PlotNeed;
use crate::simulation::parcels::plot::{
    AssetPlots, DriveSide, PlotChoice, PlotForm, PlotOn, PlotsKey, Recipe, Walk, rect_stands_in,
};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::lot::REST_REACH_MM;
use crate::simulation::parcels::place::{
    PlacedSite, Plot, SavedSite, place_site, place_site_on_rim,
};
use crate::simulation::parcels::rect::{RectRule, RectScratch, rect_fit_rim};
use crate::simulation::parcels::types::ParcelKind;
use crate::simulation::terrain::TerrainSystem;
use godot::prelude::Vector2;

pub mod growth;
pub(crate) use growth::KeptBlockScans;
#[cfg(any(test, feature = "test-support"))]
pub mod plot_fixtures;
#[cfg(any(test, feature = "test-support"))]
pub mod row_fixtures;
#[cfg(any(test, feature = "test-support"))]
pub mod shop_fixtures;
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
pub use growth::{free_land_available, free_land_plot};
pub(crate) use growth::{cut_to_lot, joined_request, lot_on_node};
#[cfg(any(test, feature = "test-support"))]
pub use growth::ScanCounts;

/// Why an asset is not placed on a free plot (section 18.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParcelSlotRejection {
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
pub struct ParcelSlot {
    /// The building to write.
    pub placement: ResolvedPlacement,
    /// the plot's free key: the applicant seed
    pub key: u64,
    /// What the parcel book records of the plot it takes.
    pub record: BuiltRecord,
    /// The building's site as a save keeps it.
    pub saved: SavedSite,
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
    pub fn resolve_parcel_slot(
        &self,
        asset_id: &str,
        plot: &PlotToBuild,
        block: &RoadBlock,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
    ) -> Result<ParcelSlot, ParcelSlotRejection> {
        self.resolve_parcel_slot_on(
            asset_id,
            plot,
            block,
            (zone_cell_m, profiles, graph, road_surface, terrain),
            catalog,
            Forced::default(),
        )
    }

    /// `resolve_parcel_slot` with a shop's or a factory's form `only` (its gates' walk and its
    /// run's step) tried alone in place of its ladder (round P13t's scenario cases): `NoFit`
    /// where the asset does not take the form or the parcel's depth's room does not hold it.
    #[cfg(any(test, feature = "test-support"))]
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_parcel_slot_in_form(
        &self,
        asset_id: &str,
        plot: &PlotToBuild,
        block: &RoadBlock,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
        only: (Walk, u8),
    ) -> Result<ParcelSlot, ParcelSlotRejection> {
        let force = Forced {
            only: Some(only),
            ..Forced::default()
        };
        self.resolve_parcel_slot_on(
            asset_id,
            plot,
            block,
            (zone_cell_m, profiles, graph, road_surface, terrain),
            catalog,
            force,
        )
    }

    /// `resolve_parcel_slot`, with what `force` forces of a house's plot (the tests that prove
    /// every side and form of a house, `plot_tests.rs`): its forms' poses on the same rectangle,
    /// the attachment unchanged.
    pub fn resolve_parcel_slot_on(
        &self,
        asset_id: &str,
        plot: &PlotToBuild,
        block: &RoadBlock,
        (zone_cell_m, profiles, graph, road_surface, terrain): (
            f32,
            &ZoningProfileRegistry,
            &RegionGraph,
            &RoadbedSystem,
            &TerrainSystem,
        ),
        catalog: &RuntimeEconomyCatalog,
        force: Forced,
    ) -> Result<ParcelSlot, ParcelSlotRejection> {
        let params = self
            .asset_placement_params(asset_id, catalog)
            .ok_or(ParcelSlotRejection::AssetUnavailable)?;
        let entry = self
            .registry
            .get(asset_id)
            .ok_or(ParcelSlotRejection::AssetUnavailable)?;
        let profile_id = self.parcel_profile_id(&params, plot.land_use, profiles)?;
        let need = parcel_need(entry, plot.land_use).ok_or(ParcelSlotRejection::AssetUnavailable)?;
        let mut pose = parcel_pose(
            &need,
            &plot_of(plot),
            (plot.key, plot.generation),
            block,
            graph,
            &mut RectScratch::default(),
        )?;
        let only = force.apply(&need, &mut pose)?;
        // the ladder's rungs in order (21.18), the first the site's tests pass taken: the same
        // answer growth's scan found, from the same pose and ground
        let placement = climb(&need, &mut pose, only, |pose| {
            let mut placement = self.parcel_placement_at(
                asset_id,
                plot,
                (&params, profile_id),
                pose,
                graph,
                zone_cell_m,
            );
            self.check_parcel_placement(&placement, graph)?;
            self.prepare_site_support(&mut placement, &[], graph, road_surface, terrain, &mut None)
                .map_err(ParcelSlotRejection::Site)?;
            Ok(placement)
        })?;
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

    // A resolved placement of `asset_id` on `plot` at `pose`, before its checks and site solve.
    fn parcel_placement_at(
        &self,
        asset_id: &str,
        plot: &PlotToBuild,
        (params, profile_id): (&AssetPlacementParams, u16),
        pose: &ParcelPose,
        graph: &RegionGraph,
        zone_cell_m: f32,
    ) -> ResolvedPlacement {
        ResolvedPlacement {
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
            zone_cell_m,
            center_2d: pose.center,
            support_height_m: 0.0,
            facing_dir: pose.facing,
            frontage_t: pose.frontage_t,
            side_offset_m: frontage_side_offset_m(graph.edge(pose.edge_idx), pose.side),
            front_gap_m: [0.0; 3],
            plot_choice: pose.choice,
        }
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
    pub fn place_on_parcel(
        &mut self,
        book: &mut ParcelBook,
        slot: ParcelSlot,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> usize {
        let ParcelSlot {
            placement,
            key,
            record,
            saved,
        } = slot;
        let id = book.add_built_site(record, saved);
        let land = book.built().get(id).map(|r| r.polygon.clone());
        self.place_on_built(id, land.as_deref(), placement, key, catalog, tuning)
    }

    /// Places a slot resolved on the lot `plot` (`docs/parcels.md` section 20.28) as
    /// [`Self::place_on_parcel`] does, its built parcel the lot, when the book's trial of the
    /// lot stands (`ParcelBook::add_built_lot`, rule 6). On a joined plot's kept land
    /// (`PARCEL-77`, option T) the built parcel is the book's leaf round the lot: the building's
    /// land (its border and paved yard) is the book's record, its pose the lot's. `None` when it
    /// refuses: nothing is written, and the caller resolves the whole plot again. The book's
    /// trial (one cut, two with kept land) and today's placement.
    pub(crate) fn place_on_lot(
        &mut self,
        book: &mut ParcelBook,
        slot: ParcelSlot,
        plot: &PlotToBuild,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> Option<usize> {
        let ParcelSlot {
            placement,
            key,
            record,
            saved,
        } = slot;
        let id = book.add_built_lot(record, saved, plot)?;
        let land = book.built().get(id).map(|r| r.polygon.clone());
        Some(self.place_on_built(id, land.as_deref(), placement, key, catalog, tuning))
    }

    // The building of `placement` on the built parcel `id` just recorded, whose land is `land`
    // (the book's polygon), its applicant stream seeded with `key`: the allocator's own
    // placement.
    fn place_on_built(
        &mut self,
        id: u64,
        land: Option<&[crate::simulation::parcels::types::Point]>,
        mut placement: ResolvedPlacement,
        key: u64,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> usize {
        placement.parcel_id = LandId::built(id);
        let building_idx = self.place_building_instance(placement, Some(key), catalog, tuning);
        let handle = self.building_handles.handle(building_idx);
        self.index_built_land(id, handle, land.unwrap_or_default());
        building_idx
    }

    // The zoning profile of the plot's land use that the asset is legal on: the one profile the
    // land use's zone type and density give. `O(1)`.
    fn parcel_profile_id(
        &self,
        params: &AssetPlacementParams,
        land_use: LandUse,
        profiles: &ZoningProfileRegistry,
    ) -> Result<u16, ParcelSlotRejection> {
        let (zone_type, density) = land_use.zoning();
        let id = (profiles)
            .runtime_id_for_zone_density(zone_type, density)
            .ok_or(ParcelSlotRejection::NotLegal)?;
        let legal =
            profiles
                .asset_is_legal(id, params.zone_type, &params.density, &params.tags)
                && !params.retired_corner_side;
        legal.then_some(id).ok_or(ParcelSlotRejection::NotLegal)
    }

    // Whether a Driveway's point on the front line stands more than `MAX_FRONT_GAP_M` from its
    // connection point on its road (section 18.1, the drive on the street within the parcel's
    // frontage). `O(Driveways x knots of the road)`.
    fn driveway_off_street(&self, placement: &ResolvedPlacement, graph: &RegionGraph) -> bool {
        let Some(site) = self.placement_site(placement) else {
            return false;
        };
        // The lot's front centre (`docs/parcels.md` section 21.12): an authored site's centred
        // lot fronting +Z by its z half, as before; a generated site's recipe rectangle.
        let front_centre = (site.world_front(
            placement.zone_cell_m,
            placement.center_2d,
            placement.facing_dir,
        ))
        .front;
        let along = Vector2::new(placement.facing_dir.y, -placement.facing_dir.x);
        self.placement_driveways(&site, placement, graph).any(|driveway| {
            let on_front = front_centre + along * (driveway.pos - front_centre).dot(along);
            Self::claimed_connection_ahead(
                graph,
                driveway.edge_idx,
                driveway.side,
                driveway.edge_t,
                (on_front, placement.facing_dir),
            )
            .is_none_or(|connection| connection.distance_to(on_front) > MAX_FRONT_GAP_M)
        })
    }
}

/// What an asset needs of a parcel of a land use (`docs/parcels.md` sections 18.1, 21.12 and
/// 21.16): its authored site's need, or, on a land use with a recipe, its generated plot.
#[derive(Clone, Copy)]
pub enum ParcelNeed<'a> {
    /// The asset's own need (`AssetEntry::plot_need`), its authored site placed rigidly.
    Authored(PlotNeed),
    /// A house or a shop on its recipe's land use: its recipe rectangle, placed by
    /// `AssetPlots::plot_on`.
    Generated(&'a AssetPlots),
}

impl ParcelNeed<'_> {
    /// The rectangle the need asks of a plot: what the fit test, the joined plots' request and
    /// a queued spawn's land read. A generated plot's is its recipe rectangle `W x D`. O(1).
    pub fn rect(&self) -> PlotNeed {
        match self {
            ParcelNeed::Authored(need) => *need,
            ParcelNeed::Generated(plots) => plots.need(),
        }
    }

    /// The fit its placement stands the rectangle by, which a plot picked for it is tested
    /// with (round NP2): `rect_fit_room` for a generated plot (`AssetPlots::plot_on`), `rect_fit`
    /// for an authored site (`place_site`). O(1).
    pub(crate) fn rule(&self) -> RectRule {
        match self {
            ParcelNeed::Authored(_) => RectRule::Street,
            ParcelNeed::Generated(_) => RectRule::OneStreet,
        }
    }

    /// Whether the need stands on a turning circle's rim (`ROAD-149`): a house's generated plot
    /// and an authored site (an apartment block) do; a row house, which stands among its
    /// neighbours, a shop and a factory do not. O(1).
    pub(crate) fn stands_on_rim(&self) -> bool {
        matches!(self, ParcelNeed::Authored(_) | ParcelNeed::Generated(AssetPlots::House(_)))
    }

    /// Whether the need's rectangle fits the free parcel `plot` of kind `kind` as its placement
    /// stands it: by [`Self::rule`], or on a turning circle's rim by `rect_fit_rim`. One fit.
    pub(crate) fn fits(
        &self,
        kind: ParcelKind,
        plot: &PlotToBuild,
        scratch: &mut RectScratch,
    ) -> bool {
        let (rect, polygon, front) = (self.rect(), &plot.polygon[..], &plot.front[..]);
        if kind == ParcelKind::Rim {
            return self.stands_on_rim()
                && rect_fit_rim(polygon, front, rect.width, rect.depth, scratch).is_some();
        }
        self.rule().fits(polygon, front, rect.width, rect.depth, scratch)
    }

    /// What makes two needs place alike on one plot (the scan's distinct needs): an authored
    /// need, or a generated plot's key (`PlotsKey`: the rectangle, the choice and the pose follow
    /// from it alone).
    pub fn key(&self) -> NeedKey {
        match self {
            ParcelNeed::Authored(need) => NeedKey::Authored(*need),
            ParcelNeed::Generated(plots) => NeedKey::Generated(plots.key()),
        }
    }
}

/// See `ParcelNeed::key`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NeedKey {
    /// A plot of the asset's authored size.
    Authored(PlotNeed),
    /// A plot the ladder generates for the asset.
    Generated(PlotsKey),
}

/// Whether `land_use` has a recipe (`docs/parcels.md` section 21.16, the table `RECIPES`):
/// residential low, the houses; commercial low, the shops; the industrial land use, the
/// factories (round P13g2). O(1).
pub fn has_recipe(land_use: LandUse) -> bool {
    Recipe::of_land_use(land_use).is_some()
}

/// What `entry` needs of a parcel of `land_use` ([`ParcelNeed`]): its generated plot on a land
/// use with a recipe, which must be the recipe its kind takes; `None` when the recipe refuses it
/// (it then grows on no such parcel, its reason in `AssetEntry::plots`), when it is of another
/// recipe's kind, or when the asset has no need. O(1).
pub fn parcel_need(entry: &AssetEntry, land_use: LandUse) -> Option<ParcelNeed<'_>> {
    if let Some(recipe) = Recipe::of_land_use(land_use) {
        let plots = entry.plots.as_ref()?.as_ref().ok()?;
        return (plots.recipe() == recipe).then_some(ParcelNeed::Generated(plots));
    }
    entry.plot_need().map(ParcelNeed::Authored)
}

/// Where an asset's need stands on a plot and the street it is attached to (sections 18.1 and
/// 18.2): the pose in floats, the road edge, side and place along it, and a generated plot's
/// choice with what its ladder climbs from: a house's street's line and its depth's top step
/// (21.18), a shop's or a factory's depth's room (round P13t).
#[derive(Clone, Copy)]
pub struct ParcelPose {
    pub(super) placed: PlacedSite,
    /// The generated plot's choice; `None` for an authored need.
    pub choice: Option<PlotChoice>,
    /// Centre of the building on the ground plan.
    pub center: Vector2,
    /// Direction its front faces.
    pub facing: Vector2,
    /// The road edge it is attached to.
    pub edge_idx: usize,
    /// Its side of that edge.
    pub side: i8,
    pub(super) frontage_t: f32,
    line: u8,
    top: u8,
    room: i64,
    /// whether the other drive side's first rung (`AssetPlots::other_side` of the first rung) fails
    /// the street-end guard on this plot (`street_end_off`, as the first rung's is tested in
    /// `parcel_pose`): `climb`'s step 2 reads it, having no plot (`PARCEL-47`)
    pub other_off: bool,
}

impl ParcelPose {
    // The pose of `plots` on the same rectangle's start for the layout `choice` names: its
    // need on the saved rectangle (deeper for a house's longer front gap, its street side where
    // it was); the attachment, which reads the rectangle's front alone, unchanged. O(1); nothing
    // for a choice the recipe does not keep.
    fn on_choice(&mut self, plots: &AssetPlots, choice: PlotChoice) {
        let Some(need) = plots.layout_need(choice) else {
            return;
        };
        let pose = self.placed.saved.pose(&need);
        let engine = pose.to_engine();
        self.placed.rect = self.placed.saved.rect(&need);
        self.placed.pose = pose;
        self.center = Vector2::new(engine.center_x, engine.center_y);
        self.facing = Vector2::new(engine.facing_dir[0], engine.facing_dir[1]);
        self.choice = Some(choice);
    }
}

/// What a test forces of a generated plot (`plot_tests.rs`, `shop_tests.rs`,
/// `industry_tests.rs`, `row_tests.rs`): a house's drive side or a row's court end, a house's
/// street's line (still limited by the depth's room), or one form tried alone in place of the
/// ladder (a shop's or a factory's: its walk the gate, round P13t; a row's: its run's step at its
/// end, round P13r2).
#[derive(Clone, Copy, Default)]
pub struct Forced {
    /// The drive side, or a row's court end.
    pub side: Option<DriveSide>,
    /// The line of the street a house stands on.
    pub line: Option<u8>,
    /// The one rung tried: its walk and step.
    pub only: Option<(Walk, u8)>,
}

impl Forced {
    // Applies the forced side and line to a house's pose; the form tried alone, when one is
    // forced (`NoFit` when its gap is past the depth's room, or a court plot's form is not taken
    // or deeper than the room). Nothing for an authored need.
    fn apply(
        self,
        need: &ParcelNeed<'_>,
        pose: &mut ParcelPose,
    ) -> Result<Option<PlotChoice>, ParcelSlotRejection> {
        if let (ParcelNeed::Generated(plots @ AssetPlots::Row(_)), Some(first)) =
            (need, pose.choice.and_then(PlotChoice::form))
            && (self.side.is_some() || self.only.is_some())
        {
            let side = self.side.unwrap_or(first.side());
            let (walk, step) = self.only.unwrap_or((Walk::Own, 0));
            let choice = PlotChoice::row(PlotForm::new(side, walk, step));
            if self.only.is_none() {
                pose.on_choice(plots, choice);
                return Ok(None);
            }
            let held = plots.layout_need(choice).is_some_and(|need| need.depth <= pose.room);
            return held.then_some(Some(choice)).ok_or(ParcelSlotRejection::NoFit);
        }
        if let (ParcelNeed::Generated(plots), Some((walk, step))) = (need, self.only)
            && matches!(plots, AssetPlots::Shop(_) | AssetPlots::Industry(_))
        {
            let choice = PlotChoice::court(PlotForm::new(DriveSide::Right, walk, step));
            let held = plots.layout_need(choice).is_some_and(|need| need.depth <= pose.room);
            return held.then_some(Some(choice)).ok_or(ParcelSlotRejection::NoFit);
        }
        let (ParcelNeed::Generated(plots @ AssetPlots::House(_)), Some(form)) =
            (need, pose.choice.and_then(PlotChoice::form))
        else {
            return Ok(None);
        };
        if self.side.is_none() && self.line.is_none() && self.only.is_none() {
            return Ok(None);
        }
        let side = self.side.unwrap_or(form.side());
        pose.line = self.line.unwrap_or(pose.line).min(pose.top);
        pose.on_choice(plots, PlotChoice::house(PlotForm::new(side, Walk::Own, pose.line)));
        let Some((walk, step)) = self.only else {
            return Ok(None);
        };
        if step > pose.top {
            return Err(ParcelSlotRejection::NoFit);
        }
        Ok(Some(PlotChoice::house(PlotForm::new(side, walk, step))))
    }
}

// The ladder of a generated plot (`docs/parcels.md` sections 21.18, 21.4 and 21.4a): `rung` on
// `pose` at each rung of `AssetPlots::ladder` in order (a house's `plot::ladder`, round P13s; a
// shop's, a factory's or a row house's `plot::court_ladder` within its depth's room, rounds P13t
// and P13r2), the first answer
// that is not a refusal of the slope taken (the support solve's `SetbackRampTooSteep` and
// `SiteSupportTieInInvalid`, the two the ground's grade gives; any other refusal, a neighbour
// or, but for a shop or a factory, a junction, is the side's answer). Then, for a house, the
// least form: where the ladder stood above 6 m and its answer is a refusal that a shallower plot
// can escape (the slope's, across the street, or a standing pad's, an overlap or a neighbour's
// height), the own walk at 6 m once, so no parcel that holds a house at the least gap loses it to
// its street's line (a court plot's first rung is its least, so it needs none). `pose` is left
// at the rung answered. The first rung is `pose` as given, so a plot the first passes, or refuses
// for anything else, costs nothing more; at most `LADDER_RUNGS + 1` calls a side. An authored
// need, or `only` (a choice tried alone), one call.
//
// The junction rule's ladder (`PARCEL-47`, sections 21.3 step 2, 21.4 and 21.4a): a refusal
// `Site(DrivewayAtJunction)` (a Driveway's kerb cut in a junction mouth) is a shop's or a
// factory's cue to climb on, as a slope's is, to its one gate (step 3); for a house with a front
// door or a row house, whose side's answer it is, the other drive side's whole ladder on the
// same rectangle, once (step 2, `AssetPlots::other_side`), when its first rung passes the
// street-end guard the first rung passed (`street_end_off`, read in `parcel_pose`: the pose's
// `other_off`; else refused `DrivewayOffStreet`, the guard's refusal); anything else takes the
// refusal: the asset is refused on this land (step 4). So a plot refused at a junction costs at
// most one more ladder, `2 (LADDER_RUNGS + 1)` calls in all; no allocation.
pub(super) fn climb<T>(
    need: &ParcelNeed<'_>,
    pose: &mut ParcelPose,
    only: Option<PlotChoice>,
    mut rung: impl FnMut(&ParcelPose) -> Result<T, ParcelSlotRejection>,
) -> Result<T, ParcelSlotRejection> {
    let (ParcelNeed::Generated(plots), Some(choice)) = (need, pose.choice) else {
        return rung(pose);
    };
    if let Some(only) = only {
        pose.on_choice(plots, only);
        return rung(pose);
    }
    let answer = climb_side(plots, pose, choice, &mut rung);
    let at_junction = matches!(
        answer,
        Err(ParcelSlotRejection::Site(DemandSpawnPlacementRejection::DrivewayAtJunction))
    );
    match plots.other_side(choice).filter(|_| at_junction) {
        // the other side's first rung leaves the street-end guard, as the first rung would have
        // been refused in `parcel_pose`: its refusal
        Some(_) if pose.other_off => Err(ParcelSlotRejection::DrivewayOffStreet),
        Some(other) => {
            pose.on_choice(plots, other);
            climb_side(plots, pose, other, &mut rung)
        }
        None => answer,
    }
}

// `climb` on one drive side: the ladder from `first` (the rung `pose` stands at), then a
// house's least form.
fn climb_side<T>(
    plots: &AssetPlots,
    pose: &mut ParcelPose,
    first: PlotChoice,
    rung: &mut impl FnMut(&ParcelPose) -> Result<T, ParcelSlotRejection>,
) -> Result<T, ParcelSlotRejection> {
    use DemandSpawnPlacementRejection::{
        DrivewayAtJunction, NeighborSiteHeightConflict, SetbackRampTooSteep,
        SiteSupportTieInInvalid,
    };
    use ParcelSlotRejection::{Overlaps, Site};
    // a shop's or a factory's ladder holds its one gate (step 3)
    let court = matches!(plots, AssetPlots::Shop(_) | AssetPlots::Industry(_));
    let mut answer = Err(Site(SetbackRampTooSteep));
    for (k, next) in plots.ladder(first, (pose.line, pose.top, pose.room)).enumerate() {
        if k > 0 {
            pose.on_choice(plots, next);
        }
        answer = rung(pose);
        let climbs = match answer {
            Err(Site(SetbackRampTooSteep | SiteSupportTieInInvalid)) => true,
            Err(Site(DrivewayAtJunction)) => court,
            _ => false,
        };
        if !climbs {
            break;
        }
    }
    let (AssetPlots::House(_), Some(form)) = (plots, first.form()) else {
        return answer;
    };
    let shallower = matches!(
        answer,
        Err(Overlaps
            | Site(SetbackRampTooSteep | SiteSupportTieInInvalid | NeighborSiteHeightConflict))
    );
    if pose.line > 0 && shallower {
        pose.on_choice(plots, PlotChoice::side(form.side()));
        answer = rung(pose);
    }
    answer
}

/// A plot to build as `place_site` reads it.
pub fn plot_of(plot: &PlotToBuild) -> Plot<'_> {
    Plot {
        origin: plot.origin,
        polygon: &plot.polygon,
        front: &plot.front,
    }
}

/// The pose of `need` on `plot` of `block` and its street attachment, with the first refusal of
/// these steps: the need fits at the frontage (`NoFit`), a ground road near its front
/// (`NoStreet`), whose side takes buildings (`NoSidewalk`). An authored need stands where
/// `place_site` puts it; a generated plot by `AssetPlots::plot_on_where` (its recipe rectangle
/// centred in its room; a house's drive side by step 2 from the plot's free key and generation
/// `land`) at the first place of the fit the street-end guard passes (`DrivewayOffStreet` when it
/// passes none, round P77-L1). One `rect_fit` (or `rect_fit_room`) and the attachment, and for a
/// generated plot the street-end guard on its first rung at each place offered (after a refusal
/// only) and, for a house with a front door or a row house, on the other side's (`O(v n)` each for
/// the site's setback vertices and the plot's edges); no allocation beyond `scratch`'s.
pub fn parcel_pose(
    need: &ParcelNeed<'_>,
    plot: &Plot<'_>,
    (key, generation): (u64, u32),
    block: &RoadBlock,
    graph: &RegionGraph,
    scratch: &mut RectScratch,
) -> Result<ParcelPose, ParcelSlotRejection> {
    let mut other_off = false;
    let rim = plot.on_rim(&block.input);
    if rim && !need.stands_on_rim() {
        return Err(ParcelSlotRejection::NoFit);
    }
    let (placed, choice, (line, top, room)) = match need {
        ParcelNeed::Authored(need) if rim => {
            (place_site_on_rim(plot, need, scratch), None, (0, 0, 0))
        }
        ParcelNeed::Authored(need) => (place_site(plot, need, scratch), None, (0, 0, 0)),
        ParcelNeed::Generated(plots) => {
            match generated_on(plots, plot, &block.input, (key, generation), scratch)? {
                Some((on, other)) => {
                    other_off = other;
                    (Some(on.placed), Some(on.choice), (on.line, on.top, on.room))
                }
                None => (None, None, (0, 0, 0)),
            }
        }
    };
    let placed = placed.ok_or(ParcelSlotRejection::NoFit)?;
    let engine = placed.pose.to_engine();
    let (edge_idx, side, frontage_t) = street_attachment(block.origin, &placed.rect, graph)
        .ok_or(ParcelSlotRejection::NoStreet)?;
    if !graph.takes_buildings(edge_idx, side) {
        return Err(ParcelSlotRejection::NoSidewalk);
    }
    Ok(ParcelPose {
        placed,
        choice,
        center: Vector2::new(engine.center_x, engine.center_y),
        facing: Vector2::new(engine.facing_dir[0], engine.facing_dir[1]),
        edge_idx,
        side,
        frontage_t,
        line,
        top,
        room,
        other_off,
    })
}

/// A generated plot's first rung on `plot` (`docs/parcels.md` section 21.3 step 1) and whether
/// the guard refuses its other drive side's first rung: `AssetPlots::plot_on_where` at the first
/// place of the fit the street-end guard passes (round P77-L1); `DrivewayOffStreet` when it passes
/// none, `None` when `R` fits nowhere. The fit's searches at most once, `plot_on`'s making and one
/// guard (`O(v n)`) per place offered, a second place only after a refusal, and one more guard for
/// the other side; no allocation beyond `scratch`'s.
pub fn generated_on(
    plots: &AssetPlots,
    plot: &Plot<'_>,
    streets: &crate::simulation::parcels::types::BlockInput,
    (key, generation): (u64, u32),
    scratch: &mut RectScratch,
) -> Result<Option<(PlotOn, bool)>, ParcelSlotRejection> {
    // the guard (round P13u): every setback surface's street end at its street edge, so its
    // paving runs on to the road and the border opens across it; the first rung's surfaces,
    // whose street ends the ladder's other rungs keep or drop. A place it refuses passes the fit
    // on to its next place; `off` is its verdict on the last place offered, which is the place
    // returned: the one it took, else (none taken) the first, refused as every one was. On a
    // turning circle's rim (`ROAD-149`) the street end is the rim's point ahead of it, where the
    // paving is carried on to and the border opened (`RimEnd::verge_m`, `border_cuts`), so only
    // `driveway_off_street` holds there
    let rim = plot.on_rim(streets);
    let mut off = false;
    let guard = |placed: &PlacedSite, choice| {
        off = !rim && street_end_off(plots, plot, &placed.rect, choice);
        !off
    };
    let Some(on) = plots.plot_on_where(plot, streets, key, generation, guard, scratch) else {
        return Ok(None);
    };
    if off {
        return Err(ParcelSlotRejection::DrivewayOffStreet);
    }
    // the same guard on the other drive side's first rung, the rung `climb`'s step 2 starts
    // from (`PARCEL-47`)
    let other_off = (plots.other_side(on.choice))
        .is_some_and(|other| !rim && street_end_off(plots, plot, &on.placed.rect, other));
    Ok(Some((on, other_off)))
}

// Whether a setback surface of `choice`'s layout ends further than `STREET_END_REACH_MM` from
// the street edge of `plot` when `R` stands at `rect` (`docs/parcels.md` section 21.3 step 1,
// round P13u). `O(v n)` for the site's setback vertices and the plot's edges; no allocation.
fn street_end_off(
    plots: &AssetPlots,
    plot: &Plot<'_>,
    rect: &crate::simulation::parcels::rect::FoundRect,
    choice: PlotChoice,
) -> bool {
    use crate::simulation::parcels::plot::{STREET_END_REACH_MM, street_end_gap};
    let (Some(site), Some(need)) = (plots.site(choice), plots.layout_need(choice)) else {
        return false;
    };
    street_end_gap(plot, rect, &need, site) > STREET_END_REACH_MM
}

// The street attachment of a rectangle placed in a block whose origin is `origin` (section
// 18.2): the rectangle's front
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
    origin: crate::simulation::parcels::types::Point,
    rect: &crate::simulation::parcels::rect::FoundRect,
    graph: &RegionGraph,
) -> Option<(usize, i8, f32)> {
    let front = front_centre(origin, rect);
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
            let (mut d2, mut t) = (connection.distance_squared_to(front), projection.t);
            // a lot round a turning circle is attached at the road's end the circle lies at
            // (`ROAD-149`): its front is nearer to the rim than to the road's side
            for rim in RimEnd::ends(graph, road) {
                let gap2 = rim.gap_m(front).powi(2);
                if gap2 < d2 {
                    (d2, t) = (gap2, rim.t());
                }
            }
            if best.is_none_or(|(least, edge, ..)| d2 < least || (d2 == least && edge_idx < edge))
            {
                best = Some((d2, edge_idx, side, t));
            }
        },
    );
    best.map(|(_, edge_idx, side, t)| (edge_idx, side, t))
}

// The front centre of a rectangle placed in a block whose origin is `origin`, in world metres
// `(x, z)`: the point [`street_attachment`] searches about. O(1).
fn front_centre(
    origin: crate::simulation::parcels::types::Point,
    rect: &crate::simulation::parcels::rect::FoundRect,
) -> Vector2 {
    // the front centre in the block's frame: `anchor + (t dir + h left(dir)) / |dir|^2` at
    // `t = along + width / 2`, `h = across`, in f64, then world metres (the projection is a
    // float search, as every attachment's is)
    let (ax, ay) = (rect.anchor[0] as f64, rect.anchor[1] as f64);
    let (ux, uy) = (rect.dir[0] as f64, rect.dir[1] as f64);
    let l2 = ux * ux + uy * uy;
    let t = rect.along as f64 + rect.width as f64 * 0.5;
    let h = rect.across as f64;
    let metres = |mm: f64| (mm / 1000.0) as f32;
    Vector2::new(
        metres(ax + (t * ux - h * uy) / l2 + origin[0] as f64),
        metres(ay + (t * uy + h * ux) / l2 + origin[1] as f64),
    )
}

// How far past `ATTACHMENT_SEARCH_M` the candidates' box reaches (`PARCEL-65`): the world's
// f32 metres against the book's millimetres, and the premises' tolerance below, with room.
const CANDIDATE_MARGIN_M: f32 = 0.1;
// The premises' tolerance in test builds: f32 rounding of world metres, far below the margin.
#[cfg(any(test, feature = "test-support"))]
const PREMISE_TOLERANCE_M: f32 = 0.01;

// Test builds, the premises of the attachment candidates (`PARCEL-65`, `docs/parcels.md`
// section 18.2): P1, the front centre `front` lies in the bounding box of its built parcel
// `polygon`; P2, the three points of the lot front its verges are measured at lie within
// `ATTACHMENT_SEARCH_M` less the verges' search (`FRONT_GAP_SEARCH_M`) of that box on each
// axis. Together they make every road the derivation or the verges read lie within
// `ATTACHMENT_SEARCH_M` of the parcel's box. O(v) for the polygon's vertices.
#[cfg(any(test, feature = "test-support"))]
fn assert_attachment_premises(
    index: usize,
    front: Vector2,
    polygon: &[crate::simulation::parcels::types::Point],
    lot_front: [Vector2; 3],
) {
    let tolerance = PREMISE_TOLERANCE_M;
    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for p in polygon {
        let p = [p[0] as f32 / 1000.0, p[1] as f32 / 1000.0];
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    assert!(
        front.x >= lo[0] - tolerance
            && front.x <= hi[0] + tolerance
            && front.y >= lo[1] - tolerance
            && front.y <= hi[1] + tolerance,
        "P1: building {index}'s front centre {front:?} lies in its parcel's box {lo:?}..{hi:?}"
    );
    // A verge reads the edges whose box meets the `FRONT_GAP_SEARCH_M` square about a front
    // point, so a changed edge that can move a verge lies within `FRONT_GAP_SEARCH_M + d` of
    // the parcel's box, `d` the point's distance from that box; the candidates' `in_box` finds
    // the parcel within `ATTACHMENT_SEARCH_M`, so the proof needs `d` at most the difference.
    // (A wide generated plot's front ends lie farther than that from its front centre, yet
    // inside its parcel's box.)
    let reach =
        ATTACHMENT_SEARCH_M - super::super::geometry::FRONT_GAP_SEARCH_M + tolerance;
    for point in lot_front {
        let off = [
            (lo[0] - point.x).max(point.x - hi[0]),
            (lo[1] - point.y).max(point.y - hi[1]),
        ];
        assert!(
            off[0] <= reach && off[1] <= reach,
            "P2: building {index}'s lot front point {point:?} lies within {reach} m of its \
             parcel's box {lo:?}..{hi:?}"
        );
    }
}

impl BuildingAllocator {
    /// Derives again the street attachment of each building on a built parcel among
    /// `candidates` (ascending, distinct; every building on a built parcel with `None`) from
    /// the rectangle that placed it and the graph as it stands (`docs/parcels.md` section 18.2,
    /// rebuild path 2, `PARCEL-10`): placement's own projection ([`street_attachment`] of the
    /// rectangle `SavedSite::rect` makes for the building's need, `placed_need`), so a building
    /// whose road a road edit split, merged, reversed or replaced is attached as one placed on
    /// the edited roads from nothing would be. Where the edge, side, place, side offset or
    /// front verges differ they are written, a changed verge rebuilding the site client and
    /// recording the site change, and the building is returned (ascending). A projection that
    /// finds no road, or a side that takes no buildings, leaves the building as it stands: one
    /// whose road the edit removed then goes as a lot's does (`SAVE-07`). Marks the entrances
    /// dirty and the building revision when any changed. Adopt the book first. `O(candidates)`
    /// land tests, and `O(log n + log E + r x knots)` for each building on a built parcel.
    pub fn rederive_parcel_attachments(
        &mut self,
        book: &ParcelBook,
        graph: &RegionGraph,
        candidates: Option<&[usize]>,
        zone_cell_m: f32,
    ) -> Vec<usize> {
        let all: Vec<usize>;
        let candidates = match candidates {
            Some(candidates) => candidates,
            None => {
                let mut on_parcels: Vec<usize> = (self.parcel_buildings.values())
                    .filter_map(|&handle| self.building_handles.resolve(handle))
                    .collect();
                on_parcels.sort_unstable();
                all = on_parcels;
                &all
            }
        };
        let mut changed = Vec::new();
        for &index in candidates {
            let Some(building) = self.buildings.get(index) else {
                continue;
            };
            let crate::simulation::buildings::allocator::LandKind::Built(id) =
                building.parcel_id.kind()
            else {
                continue;
            };
            let Some(site) = book.built().site(id) else {
                continue;
            };
            let need = super::super::placed_need(building, &self.registry);
            let rect = site.rect(&need);
            #[cfg(any(test, feature = "test-support"))]
            if crate::debug::work::city_checks()
                && let Some(record) = book.built().get(id)
            {
                assert_attachment_premises(
                    index,
                    front_centre(site.block_origin, &rect),
                    &record.polygon,
                    self.sites().front_points_of(building, zone_cell_m),
                );
            }
            let Some((edge_idx, side, frontage_t)) = street_attachment(site.block_origin, &rect, graph)
                    .filter(|&(edge, side, _)| graph.takes_buildings(edge, side))
            else {
                continue;
            };
            let side_offset = frontage_side_offset_m(graph.edge(edge_idx), side);
            // of the new attachment: a rim house's verge is to the circle its road ends in
            let attached = (edge_idx, frontage_t);
            let front_gap_m =
                self.sites().front_gaps_attached(building, attached, graph, zone_cell_m);
            let same = building.edge_idx == edge_idx
                && building.side == side
                && building.frontage_t.to_bits() == frontage_t.to_bits()
                && building.side_offset.to_bits() == side_offset.to_bits();
            let verges = building.front_gap_m == front_gap_m;
            if same && verges {
                continue;
            }
            let building = &mut self.buildings[index];
            building.edge_idx = edge_idx;
            building.side = side;
            building.frontage_t = frontage_t;
            building.side_offset = side_offset;
            if !verges {
                building.front_gap_m = front_gap_m;
                let old_site = self.site_change(index);
                self.rebuild_building_site_client(index, zone_cell_m);
                self.record_building_site_change(index, old_site);
                self.record_building_site_change(index, self.site_change(index));
            }
            // A building on a generated plot whose road changed lays its border again (round
            // P13d): its frontage is read from the roads as they stand, so a street edge that
            // came or went moves its row in or onto the line.
            if self.buildings[index].plot_choice.is_some() {
                self.queue_yard_removal(index);
                self.queue_yard(index, zone_cell_m);
            }
            changed.push(index);
        }
        if !changed.is_empty() {
            self.dirty = true;
            self.entrances_dirty = true;
            self.bump_building_ref_revision();
        }
        changed
    }

    /// The buildings on built parcels whose street attachment or front verges an edit can
    /// change, when `edges` holds every edge record it changed and the live edges at their
    /// nodes (the lane rebuild closure, `PARCEL-65`, `docs/parcels.md` section 18.2): those on
    /// the built parcels the book finds ([`BuiltParcels::in_box`]) for each edge's centreline box
    /// (the road-edge R-tree's envelope) grown by `ATTACHMENT_SEARCH_M`. A building whose old
    /// and new road both lie outside `edges` keeps its attachment; one whose new road is in
    /// `edges` has its front centre within the search of that road's box, and its front centre
    /// lies in its parcel's box (premise P1, asserted in test builds); a verge reads roads
    /// within `FRONT_GAP_SEARCH_M` of three points no farther than `ATTACHMENT_SEARCH_M -
    /// FRONT_GAP_SEARCH_M` from the parcel's box (P2). The
    /// buildings whose old road is in `edges` are the caller's (the repair's `fronts_any`).
    /// Ascending and distinct. No building chunk index is read, so a stale one does not widen
    /// the set. `O(|edges| x box cells x log n + k)` for the `k` parcels found.
    ///
    /// [`BuiltParcels::in_box`]: crate::simulation::parcels::book::BuiltParcels::in_box
    pub fn parcel_attachment_candidates(
        &self,
        book: &ParcelBook,
        graph: &RegionGraph,
        edges: &std::collections::HashSet<usize>,
    ) -> Vec<usize> {
        let reach = ATTACHMENT_SEARCH_M + CANDIDATE_MARGIN_M;
        let millimetres = |m: f32| (m as f64 * 1000.0).floor() as i64;
        let (mut ids, mut out) = (Vec::new(), Vec::new());
        for &edge_idx in edges {
            let Some(edge) = graph.get_edge(edge_idx) else {
                continue;
            };
            // the R-tree's envelope: the physical geometry's box; an edge without one, its ends'
            let ends;
            let points: &[godot::prelude::Vector3] = if edge.physical_geometry.is_empty() {
                ends = [graph.node(edge.start_node).pos, graph.node(edge.end_node).pos];
                &ends
            } else {
                &edge.physical_geometry
            };
            let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
            for p in points {
                lo = [lo[0].min(p.x), lo[1].min(p.z)];
                hi = [hi[0].max(p.x), hi[1].max(p.z)];
            }
            let b = [
                millimetres(lo[0] - reach),
                millimetres(lo[1] - reach),
                millimetres(hi[0] + reach) + 1,
                millimetres(hi[1] + reach) + 1,
            ];
            book.built().in_box(book.world(), b, &mut ids);
            out.extend(
                (ids.iter())
                    .filter_map(|id| self.parcel_buildings.get(id))
                    .filter_map(|&handle| self.building_handles.resolve(handle)),
            );
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Whether `building` on the built parcel `id` stands on its generated plot (rebuild paths 2
/// and 3 of `docs/parcels.md` section 21.2, rounds P13c and P13e2): it has a plot choice, its
/// asset's recipe serves it and keeps that choice, the recipe is the built parcel's land use's,
/// and the recipe rectangle its layout gives on the saved rectangle lies inside the built parcel
/// (`rect_stands_in`; 21.3, "A recipe's change and standing plots") to the 9 mm within which a
/// kept leaf holds the lot the rectangle was found on (`PARCEL-99`: the built parcel is then
/// wider than the lot, whose corners need not be its). `O(v)` for the parcel's `v` vertices.
pub(crate) fn generated_plot_stands(
    building: &crate::simulation::buildings::allocator::Building,
    book: &ParcelBook,
    id: u64,
    registry: &crate::assets::AssetRegistry,
) -> bool {
    let (Some(choice), Some(site), Some(record)) =
        (building.plot_choice, book.built().site(id), book.built().get(id))
    else {
        return false;
    };
    let Some(need) = (registry.get(&building.asset_id))
        .and_then(|entry| entry.plots.as_ref()?.as_ref().ok())
        .filter(|plots| Recipe::of_land_use(record.land_use) == Some(plots.recipe()))
        .and_then(|plots| plots.layout_need(choice))
    else {
        return false;
    };
    rect_stands_in(&record.polygon, site, &need, REST_REACH_MM as i64)
}

impl BuildingAllocator {
    /// Rebuild path 4 of `docs/parcels.md` section 21.2 (rounds P13c and P13e2, `BUILD-09`): the
    /// rectangle and the pose `target` would take in place of `building_idx` on its generated
    /// plot, its layout for the building's plot choice (a house's drive side) round the middle of
    /// the standing rectangle, or as near to it as its built parcel holds it
    /// ([`level_change_site`](crate::simulation::parcels::plot::level_change_site)); `None` where
    /// the building stands on no generated plot, the target is not of the standing asset's
    /// recipe or the recipe refuses it, the book is not at hand, or the built parcel holds the
    /// target nowhere over the standing rectangle's width. `O(1)`, or `O(v log v)` for the
    /// parcel's `v` vertices and two allocations for a larger target.
    pub fn level_change_pose(
        &self,
        building_idx: usize,
        target: &AssetEntry,
        book: Option<&ParcelBook>,
    ) -> Option<(SavedSite, (Vector2, Vector2))> {
        let building = self.buildings.get(building_idx)?;
        let choice = building.plot_choice?;
        let crate::simulation::buildings::allocator::LandKind::Built(id) = building.parcel_id.kind()
        else {
            return None;
        };
        let plots = target.plots.as_ref()?.as_ref().ok()?;
        let recipe = (self.registry.get(&building.asset_id))
            .and_then(|entry| Some(entry.plots.as_ref()?.as_ref().ok()?.recipe()))?;
        if plots.recipe() != recipe {
            return None;
        }
        let need = plots.layout_need(choice)?;
        let book = book?;
        let (saved, record) = (book.built().site(id)?, book.built().get(id)?);
        let standing = super::super::placed_need(building, &self.registry);
        let site = crate::simulation::parcels::plot::level_change_site(
            &record.polygon,
            saved,
            &standing,
            &need,
            &mut RectScratch::default(),
        )?;
        let engine = site.pose(&need).to_engine();
        Some((
            site,
            (
                Vector2::new(engine.center_x, engine.center_y),
                Vector2::new(engine.facing_dir[0], engine.facing_dir[1]),
            ),
        ))
    }

    /// Rebuild path 3 of `docs/parcels.md` section 21.2 (rounds P13c and P13e2): after an asset
    /// reload, which made every asset's plots again at its registration, each building on a
    /// generated plot takes the pose its layout gives on its saved rectangle, and its front
    /// verges with it;
    /// one whose plot no longer stands ([`generated_plot_stands`]) is broken, so the day's
    /// cleanup clears it as a building whose asset is gone (`BUILD-08`). Each standing house's
    /// border hedge is queued to be laid again (its removal, then its border: round P13d). Call
    /// before the site clients are made again. `O(P (log n + v))` for the `P` built parcels.
    pub fn repose_generated_plots(
        &mut self,
        book: &ParcelBook,
        graph: &RegionGraph,
        zone_cell_m: f32,
    ) {
        let built: Vec<(u64, usize)> = (self.parcel_buildings.iter())
            .filter_map(|(&id, &handle)| Some((id, self.building_handles.resolve(handle)?)))
            .collect();
        for (id, index) in built {
            let building = &self.buildings[index];
            let Some(choice) = building.plot_choice else {
                continue;
            };
            if !generated_plot_stands(building, book, id, &self.registry) {
                self.buildings[index].broken = true;
                continue;
            }
            let (Some(site), Some(need)) = (
                book.built().site(id),
                (self.registry.get(&building.asset_id))
                    .and_then(|entry| entry.plots.as_ref()?.as_ref().ok()?.layout_need(choice)),
            ) else {
                continue;
            };
            let pose = site.pose(&need).to_engine();
            let building = &mut self.buildings[index];
            building.center_x = pose.center_x;
            building.center_y = pose.center_y;
            building.facing_dir = Vector2::new(pose.facing_dir[0], pose.facing_dir[1]);
            let gaps = self.sites().front_gaps_of(&self.buildings[index], graph, zone_cell_m);
            self.buildings[index].front_gap_m = gaps;
            // its border is laid again on its plot as made now (round P13d), by ascending id
            self.queue_yard_removal(index);
            self.queue_yard(index, zone_cell_m);
        }
    }
}

// How far from a rectangle's front centre a road's box is looked for: a block's curb stands
// within half the widest road and its sidewalks of the road's centreline.
const ATTACHMENT_SEARCH_M: f32 = 40.0;

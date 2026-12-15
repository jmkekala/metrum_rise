// SPDX-License-Identifier: GPL-3.0-or-later

//! Headless growth scenario for economy balancing (`ECON-12`).
//!
//! Builds a small zoned town through the player's own tools (road commits, border connection,
//! the parcel system's Street strokes) with the frozen test pack's assets (`TOOLS-57`), then runs it with
//! [`SimCore::step_frame`] at maximum speed. Agents move exactly as in the game, because a
//! household is admitted only once its carrier reaches home.
//!
//! Meshes are not imported here (that needs Godot): the frozen assets' parts carry their LOD0
//! bounds from the bounds file instead. Results are deterministic for one build and asset pack,
//! not across changes to either; see `docs/economy.md#econ-12-growth-scenario`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

#[cfg(test)]
mod balance_cases;
#[cfg(test)]
pub(super) mod border_cases;
#[cfg(test)]
mod census_cases;
#[cfg(test)]
mod congestion_cases;
#[cfg(test)]
mod construction_cases;
#[cfg(test)]
mod freight_yard_cases;
#[cfg(test)]
mod garden_cases;
#[cfg(test)]
mod garden_tier_cases;
#[cfg(test)]
mod generated_plot_cases;
#[cfg(test)]
mod fence_cases;
#[cfg(test)]
mod generated_industry_cases;
#[cfg(test)]
mod generated_row_cases;
#[cfg(test)]
mod generated_shop_cases;
#[cfg(test)]
mod graded_cases;
#[cfg(test)]
mod parcel_cases;
#[cfg(test)]
mod parcel_save_cases;
#[cfg(test)]
mod parcel_life_cases;
#[cfg(test)]
mod parcel_road_cases;
#[cfg(test)]
mod query_cases;
#[cfg(test)]
pub(super) mod save_cases;
#[cfg(test)]
mod site_source_cases;
#[cfg(test)]
mod trip_cases;
#[cfg(test)]
mod yard_paving_cases;
#[cfg(test)]
mod yard_prop_cases;
mod diagnostics;
pub use diagnostics::{GrowthBusinessCashFlow, GrowthBusinessOutcome, GrowthReport};

#[cfg(test)]
use glam::DVec2;
use godot::prelude::{Vector2, Vector3};

use super::frame::FRAME_DT_S;
use super::road_commit::RoadCommitRequest;
use super::state::SimCore;
use crate::assets::ZoneClass;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::core::time::SIMULATION_SPEED_STEPS;
#[cfg(test)]
use crate::simulation::zoning::ZoneType;
#[cfg(test)]
use crate::simulation::zoning::cells::CellSelectionShape;
#[cfg(test)]
use crate::simulation::zoning::profiles::ZoneDensity;

const WORLD_SIZE_M: f32 = 2048.0;
// The trunk starts this far inside the terrain edge, within `BORDER_DETECTION_THRESHOLD`.
const BORDER_INSET_M: f32 = 1.0;
const MAIN_STREET_END_X_M: f32 = 300.0;
const CROSS_STREET_X_M: [f32; 3] = [-200.0, 0.0, 200.0];
#[cfg(test)]
const CROSS_STREET_HALF_LENGTH_M: f32 = 250.0;
// The cross streets' half length in the town on parcels (`PARCEL-12` round p12-F1, decided by
// the coordinator under the user's delegation, for review). A building takes more land on
// parcels than on cells (the plot rule, `docs/parcels.md` 20.33) and a Street stroke zones 60 m
// deep where the 70 m brush zoned both sides deep, so with the cells' 250 m the town settled at
// about half the cells' town. The length is the rung of the fixed ladder 325, 400, 475, 550 m
// (strokes 1.5, 2, 2.5 and 3 times the cells' 150 m) at which the town first settles at the
// cells' town's size; nothing else of the town changes. The two tests whose premise is the
// cells' town's scarce labour stay on cells (`docs/parcels.md` 22, round p12-F1). The cells'
// town keeps 250 m.
const PARCEL_CROSS_STREET_HALF_LENGTH_M: f32 = 400.0;
// Covers every cell row (`CELL_DEPTH`, 60 m) on both sides of a two-lane street, so the frozen
// pack's deep lots fit (the grocery's five rows, the pharmacy's and factories' four, `TOOLS-57`
// TP2), without reaching the next street 200 m away.
const ZONE_BRUSH_RADIUS_M: f64 = 70.0;
#[cfg(test)]
const ZONE_BRUSH: CellSelectionShape = CellSelectionShape::Brush {
    radius_m: ZONE_BRUSH_RADIUS_M,
};
// Keeps paint clear of junction corners, where frontage cells do not form.
const JUNCTION_CLEARANCE_M: f64 = 30.0;
const COAL_POWER_PLANT: &str = "kuopio-test:building.power.power_plant_1";
// The authored plant's full staffing; funding is a fraction of it.
const COAL_POWER_PLANT_WORKERS: f32 = 20.0;
const PRODUCER_TOWN_POWER_WORKERS: f32 = 2.0;

/// City state at one daily settlement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrowthDayRecord {
    /// Operational day that the settlement opened.
    pub day: u32,
    /// Households with at least one member.
    pub households: u32,
    /// Resident agents, children included.
    pub residents: u32,
    /// Residents holding a job.
    pub employed: u32,
    /// Commercial and industrial job capacity of standing buildings.
    pub jobs: u32,
    /// Placed buildings, including those under construction.
    pub buildings: u32,
    /// City treasury balance after settlement.
    pub treasury: f64,
    /// Vacant household places in standing homes (`DEM-02-C`).
    pub vacant_homes: u32,
    /// Vacant places housing construction retains for these households.
    pub vacancy_reserve: u32,
    /// Households without an operational home.
    pub unhoused_households: u32,
    /// Open jobs left after local unemployed adults, which arrivals must staff.
    pub net_open_jobs: u32,
    /// Households demand has removed since the scenario started.
    pub departures: u32,
}

/// A small zoned town that grows only through simulated demand.
pub struct GrowthScenario {
    core: SimCore,
    departures: u32,
}

impl GrowthScenario {
    /// Builds a flat 2 km world with an `OWA` border road and a main street with three cross
    /// streets, zoned by the parcel system's Street strokes (`PARCEL-12` round p12-F1: round G2's
    /// painted town, `docs/parcels.md` sections 19.21 and 22.3; round F2 of section 20: each
    /// stroke a line step through the game's path from a point 12 m off the street's
    /// centreline, inside the land): residential low on the west and centre cross streets'
    /// south halves, residential medium on their north halves (the row houses' land),
    /// industrial low on the east cross street, commercial low on the main street and
    /// commercial medium (the city's cut) on the main street east of the east cross street. The
    /// large land north of the main street between the west and centre streets holds two cuts
    /// (houses and shops). No cell is painted, so growth reads parcels alone. The clock starts
    /// at day 1, 07:30, at maximum speed.
    ///
    /// Round F3 of section 20: the west cross street's north half was residential low until
    /// round F1b's 5 mm take-out seam (`docs/parcels.md` 20.3) moved the shops' and industry's
    /// parcels beside the houses' claims by 3 mm. Their keys, which seed growth's choice of
    /// asset, changed with them (a machinery factory at (225, -90.5) where a food factory stood
    /// at (225, -95.5)), and the town settled at 19 households by day 9 with no row house
    /// demanded, though the centre street's medium parcels and their joined plots for a row
    /// house are the same polygons and keys as before (20.16). Medium land on the west street
    /// gives the row houses their demand again.
    ///
    /// Panics if a scripted edit is rejected: the fixture no longer matches the tools it drives.
    pub fn starter_town() -> Self {
        Self::starter_town_in_world(WORLD_SIZE_M)
    }

    fn starter_town_in_world(world_size_m: f32) -> Self {
        Self::starter_town_with_residential_streets(world_size_m, 2)
    }

    // The starter town with residential land on its first `residential_streets` cross streets
    // (west, then centre; at most 2): one street houses half the families in the same streets.
    // The strokes go in one order (a side's, then the other's), which the town's hashes follow.
    fn starter_town_with_residential_streets(
        world_size_m: f32,
        residential_streets: usize,
    ) -> Self {
        use crate::simulation::parcels::frontage::LineValue;
        use crate::simulation::parcels::land_use::LandUse;
        let mut core = town_streets(
            world_size_m,
            PARCEL_CROSS_STREET_HALF_LENGTH_M,
            install_town_assets,
        );
        let reach = PARCEL_CROSS_STREET_HALF_LENGTH_M - ZONE_BRUSH_RADIUS_M as f32;
        let clear = JUNCTION_CLEARANCE_M as f32;
        let [west, centre, east] = CROSS_STREET_X_M;
        let mut strokes = Vec::new();
        for off in [-12.0, 12.0] {
            for x in [west, centre].into_iter().take(residential_streets) {
                strokes.extend([
                    (LandUse::ResidentialLow, (x + off, -reach), (x + off, -clear)),
                    (LandUse::ResidentialMedium, (x + off, clear), (x + off, reach)),
                ]);
            }
            strokes.extend([
                (LandUse::IndustrialLow, (east + off, -reach), (east + off, -clear)),
                (LandUse::IndustrialLow, (east + off, clear), (east + off, reach)),
                (LandUse::CommercialLow, (-170.0, off), (-30.0, off)),
                (LandUse::CommercialLow, (30.0, off), (170.0, off)),
                (LandUse::CommercialMedium, (230.0, off), (290.0, off)),
            ]);
        }
        for (land_use, from, to) in strokes {
            let mm = |(x, z): (f32, f32)| [(x * 1000.0) as i64, (z * 1000.0) as i64];
            let done = core.zone_stretch(mm(from), mm(to), LineValue::Land(land_use));
            assert!(matches!(done, Some(Ok(1))), "{land_use:?} {from:?}: {done:?}");
        }
        core.adopt_pending_cell_lots();
        core.time.speed_multiplier = SIMULATION_SPEED_STEPS[SIMULATION_SPEED_STEPS.len() - 1];
        Self {
            core,
            departures: 0,
        }
    }

    /// The north end of the starter town's cross streets on parcels, z in metres: the tests that
    /// work at a road end place their points from it.
    #[cfg(test)]
    pub(crate) const STREET_END_M: f32 = PARCEL_CROSS_STREET_HALF_LENGTH_M;

    /// [`Self::starter_town_with_residential_streets`] with one residential street, the west
    /// one, whose residential land is the Street strokes `west` alone: each the side's offset
    /// from the street's centreline (-12 or 12 m), its land use and the z it runs from and to.
    /// Every other stroke, and the order of the strokes (a side's, then the other's), is the
    /// starter town's. For the tests whose premise is a town of scarce labour, which choose the
    /// residential strokes' length and side only (`PARCEL-12` round p12-P1-LO).
    #[cfg(test)]
    pub(crate) fn starter_town_with_west_strokes(
        world_size_m: f32,
        west: &[(f32, crate::simulation::parcels::land_use::LandUse, f32, f32)],
    ) -> Self {
        use crate::simulation::parcels::frontage::LineValue;
        use crate::simulation::parcels::land_use::LandUse;
        let mut core = town_streets(
            world_size_m,
            PARCEL_CROSS_STREET_HALF_LENGTH_M,
            install_town_assets,
        );
        let reach = PARCEL_CROSS_STREET_HALF_LENGTH_M - ZONE_BRUSH_RADIUS_M as f32;
        let clear = JUNCTION_CLEARANCE_M as f32;
        let [west_x, _, east] = CROSS_STREET_X_M;
        let mut strokes = Vec::new();
        for off in [-12.0, 12.0] {
            strokes.extend(
                (west.iter().filter(|stroke| stroke.0 == off))
                    .map(|&(_, land_use, from, to)| (land_use, (west_x + off, from), (west_x + off, to))),
            );
            strokes.extend([
                (LandUse::IndustrialLow, (east + off, -reach), (east + off, -clear)),
                (LandUse::IndustrialLow, (east + off, clear), (east + off, reach)),
                (LandUse::CommercialLow, (-170.0, off), (-30.0, off)),
                (LandUse::CommercialLow, (30.0, off), (170.0, off)),
                (LandUse::CommercialMedium, (230.0, off), (290.0, off)),
            ]);
        }
        for (land_use, from, to) in strokes {
            let mm = |(x, z): (f32, f32)| [(x * 1000.0) as i64, (z * 1000.0) as i64];
            let done = core.zone_stretch(mm(from), mm(to), LineValue::Land(land_use));
            assert!(matches!(done, Some(Ok(1))), "{land_use:?} {from:?}: {done:?}");
        }
        core.adopt_pending_cell_lots();
        core.time.speed_multiplier = SIMULATION_SPEED_STEPS[SIMULATION_SPEED_STEPS.len() - 1];
        Self {
            core,
            departures: 0,
        }
    }

    /// The starter town's residential strokes along one side (`-12` or `12` m) of a cross street,
    /// as [`Self::starter_town_with_west_strokes`] takes them: residential low on its south half,
    /// medium on its north half, each from the junction's clearance to the street's reach.
    #[cfg(test)]
    pub(crate) fn starter_town_residential_side(
        off: f32,
    ) -> [(f32, crate::simulation::parcels::land_use::LandUse, f32, f32); 2] {
        use crate::simulation::parcels::land_use::LandUse;
        let reach = PARCEL_CROSS_STREET_HALF_LENGTH_M - ZONE_BRUSH_RADIUS_M as f32;
        let clear = JUNCTION_CLEARANCE_M as f32;
        [
            (off, LandUse::ResidentialLow, -reach, -clear),
            (off, LandUse::ResidentialMedium, clear, reach),
        ]
    }

    /// The starter town as built before round p12-F1: the same streets and stock zoned by cell
    /// paint six rows deep. Only for the tests that name the old zoning itself (classes
    /// "Delete", "Port" and "Coexistence" of `docs/parcels.md` 22.5); round Z1 deletes it with
    /// them.
    #[cfg(test)]
    pub(crate) fn starter_town_on_cells() -> Self {
        Self::starter_town_on_cells_with_stock(WORLD_SIZE_M, 2, install_town_assets)
    }

    /// The starter town on cells with the frozen stock's kiosk too, as `TOOLS-57` TP2's first
    /// town registered it: 1 x 1 lots beside the 2 x 3 and larger ones (`ZONE-28`).
    #[cfg(test)]
    pub(crate) fn starter_town_with_kiosk() -> Self {
        Self::starter_town_on_cells_with_stock(WORLD_SIZE_M, 2, install_town_assets_with_kiosk)
    }

    // The starter town on cells with residential paint on its first `residential_streets`
    // cross streets and its stock registered by `stock`.
    #[cfg(test)]
    fn starter_town_on_cells_with_stock(
        world_size_m: f32,
        residential_streets: usize,
        stock: fn(&mut SimCore),
    ) -> Self {
        let mut core = town_streets(world_size_m, CROSS_STREET_HALF_LENGTH_M, stock);
        let [residential_west, residential_center, industrial_east] =
            CROSS_STREET_X_M.map(f64::from);
        for x in [residential_west, residential_center]
            .into_iter()
            .take(residential_streets)
        {
            paint_cross_street(&mut core, x, ZoneType::Residential);
        }
        // The centre street's north half at medium density, for the frozen pack's rowhouses
        // (`TOOLS-57` TP2).
        if residential_streets > 1 {
            let reach = f64::from(CROSS_STREET_HALF_LENGTH_M) - ZONE_BRUSH_RADIUS_M;
            paint_at_density(
                &mut core,
                ZoneType::Residential,
                ZoneDensity::Medium,
                ZONE_BRUSH,
                &[
                    DVec2::new(residential_center, JUNCTION_CLEARANCE_M),
                    DVec2::new(residential_center, reach),
                ],
            );
        }
        paint_cross_street(&mut core, industrial_east, ZoneType::Industrial);
        for (start, end) in [(-170.0, -30.0), (30.0, 170.0)] {
            paint(
                &mut core,
                ZoneType::Commercial,
                ZONE_BRUSH,
                &[DVec2::new(start, 0.0), DVec2::new(end, 0.0)],
            );
        }

        core.time.speed_multiplier = SIMULATION_SPEED_STEPS[SIMULATION_SPEED_STEPS.len() - 1];
        Self {
            core,
            departures: 0,
        }
    }

    /// The starter town's streets and zoning plus player-placed producers (`DEM-02-A`): a
    /// 4 ha grain farm, a 1 ha coal mine on a painted deposit and a coal power plant funded
    /// for two workers, west of the town on the main street. The city treasury pays every
    /// placement, as in a player's city; no households live there at the start.
    ///
    /// Sizes stay inside what the `ECON-14` producer matrices found supplied for a year: the
    /// 4 ha farm minimum, a 1 ha mine and the two-worker plant the small town supports with a
    /// working mine. Panics on a rejected placement, like [`Self::starter_town`].
    pub fn producer_town() -> Self {
        let mut scenario = Self::starter_town();
        let core = &mut scenario.core;
        place_producer_site(core, false, 4.0, -980.0);
        place_producer_site(core, true, 1.0, -740.0);
        let plant = core
            .place_service_building_internal(COAL_POWER_PLANT, -560.0, 8.0)
            .expect("power plant placement");
        let building = &core.allocator.buildings[plant];
        let (x, z) = (building.center_x, building.center_y);
        assert!(core.set_building_service_funding_override_at(
            x,
            z,
            "electricity",
            PRODUCER_TOWN_POWER_WORKERS / COAL_POWER_PLANT_WORKERS,
        ));
        scenario
    }

    /// Current operational day.
    pub fn day(&self) -> u32 {
        self.core.time.day_index
    }

    /// The town's simulation, for read-only test censuses.
    #[cfg(test)]
    pub(crate) fn core(&self) -> &SimCore {
        &self.core
    }

    /// The town's core and the departures its record has counted, for the agent tool's staging
    /// (`TOOLS-54`), which runs the core on its own.
    pub(crate) fn into_core(self) -> (SimCore, u32) {
        (self.core, self.departures)
    }

    /// Runs `days` game days frame by frame and records the city after each calendar close.
    pub fn run_days(&mut self, days: u32) -> Vec<GrowthDayRecord> {
        let mut records = Vec::with_capacity(days as usize);
        while records.len() < days as usize {
            if self.core.step_frame(FRAME_DT_S).daily_ticks > 0 {
                records.push(self.record());
            }
        }
        records
    }

    /// Runs the same frame path with read-only accounting observations before removal/reset.
    /// Reporting is confined to this headless runner; the live game stores no extra history.
    pub fn run_diagnosed_days(&mut self, days: u32) -> GrowthReport {
        let mut report = GrowthReport::new(&self.core);
        while report.days.len() < days as usize {
            if self
                .core
                .step_frame_observed(FRAME_DT_S, &mut report)
                .daily_ticks
                > 0
            {
                report.days.push(self.record());
            }
        }
        report
    }

    /// Largest household capacity among the installed residential assets: the most one
    /// whole home can add to vacancy beyond the reserve.
    pub fn largest_home_capacity(&self) -> u32 {
        let registry = &self.core.allocator.registry;
        registry
            .buildings_for_zone(ZoneClass::Residential)
            .iter()
            .map(|asset| registry.household_capacity(asset))
            .max()
            .unwrap_or(0)
    }

    fn record(&mut self) -> GrowthDayRecord {
        let city = self.core.daily_city_flow_diagnostics();
        let (net_open_jobs, vacancy_reserve, removed) = self.core.demand.housing_balance();
        self.departures += removed;
        GrowthDayRecord {
            day: self.core.time.day_index,
            households: city.active_households,
            residents: city.resident_agents,
            employed: city.employed_agents,
            jobs: city
                .commercial_job_capacity
                .saturating_add(city.industrial_job_capacity),
            buildings: self.core.allocator.buildings.len() as u32,
            treasury: self.core.treasury.balance,
            vacant_homes: city.vacant_household_slots,
            vacancy_reserve,
            unhoused_households: city.unhoused_households,
            net_open_jobs,
            departures: self.departures,
        }
    }
}

/// Places an explicit farm or mine at `(x, 8)` with a square-ish field or extraction area of
/// `hectares` behind it, painting a coal deposit under a mine. The treasury pays as usual.
fn place_producer_site(core: &mut SimCore, mine: bool, hectares: f32, x: f32) -> usize {
    let asset = if mine {
        "kuopio-test:building.industrial.coal_mine_1"
    } else {
        "kuopio-test:building.agricultural.grain_farm_1"
    };
    let owner = core
        .place_industry_building_internal(asset, x, 8.0)
        .expect("explicit producer placement");
    let back = core.allocator.building_sites[owner]
        .lot_footprint_world
        .iter()
        .map(|point| point.y)
        .fold(f32::NEG_INFINITY, f32::max);
    let width = (hectares * 10_000.0).sqrt();
    let depth = hectares * 10_000.0 / width;
    let origin = Vector2::new(x - 10.0, back + 1.0);
    let polygon = vec![
        origin,
        origin + Vector2::new(width, 0.0),
        origin + Vector2::new(width, depth),
        origin + Vector2::new(0.0, depth),
    ];
    if mine {
        assert!(core.paint_world_coal_deposit_internal(
            origin + Vector2::new(width, depth) * 0.5,
            Vector2::new(width, depth).length() * 0.5 + 20.0,
            100.0,
        ));
        core.commit_extractor_polygon_internal(owner, polygon)
            .expect("coal extraction area");
    } else {
        core.commit_field_polygon_internal(owner, polygon)
            .expect("grain field");
    }
    owner
}

/// Replaces the registry with the starter town's stock (`TOOLS-57` TP2): the frozen test pack
/// `kuopio-test` but its kiosk, the bundled parking lots and vehicles, embedded, each building
/// part given its LOD0 bounds (`street_scene::town_entries`). The test-only frozen pack; a
/// release ships none of it.
pub(crate) fn install_town_assets(core: &mut SimCore) {
    let entries = super::street_scene::town_entries().unwrap_or_else(|error| panic!("{error}"));
    core.replace_asset_registry(entries);
}

/// [`install_town_assets`] with the frozen kiosk too (`ZONE-28`).
#[cfg(test)]
pub(crate) fn install_town_assets_with_kiosk(core: &mut SimCore) {
    let entries = super::street_scene::town_entries_with_kiosk()
        .unwrap_or_else(|error| panic!("{error}"));
    core.replace_asset_registry(entries);
}

/// The pack folders test and benchmark cities register, relative to the repository root, named
/// one by one (`godot/tests/city_packs.txt`, `TOOLS-57`): never every pack under a folder, so a
/// pack added beside them for a test (the frozen test pack) leaves the cities as they are. The
/// registry takes them in pack id order, the order one shared folder gave, so registry indices
/// are unchanged.
pub(crate) fn city_pack_folders() -> impl Iterator<Item = String> {
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../godot/tests/city_packs.txt"))
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|folder| format!("godot/{folder}"))
}

/// Replaces the registry with the city packs ([`city_pack_folders`]). The building stock is
/// the test-only pack; a release ships none of it.
#[cfg(test)]
pub(crate) fn install_bootstrap_assets(core: &mut SimCore) {
    let entries =
        fixture_entries(&fixture_repository()).unwrap_or_else(|error| panic!("{error}"));
    core.replace_asset_registry(entries);
}

// The checkout a relocated `metrum-game` reads the fixture packs from
// (`use_fixture_repository`); unset, the build's own.
static FIXTURE_REPOSITORY: OnceLock<PathBuf> = OnceLock::new();

/// Reads the fixture packs from the checkout `repository` for the rest of the process: the
/// agent tool's city scenes (`TOOLS-54`), whose copied binary has no source tree of its own.
/// Refused when its pack folders are missing or another checkout was named first.
pub(crate) fn use_fixture_repository(repository: &Path) -> Result<(), String> {
    let repository = std::path::absolute(repository).map_err(|e| format!("{}: {e}", repository.display()))?;
    if let Some(folder) = city_pack_folders().find(|folder| !repository.join(folder).is_dir()) {
        return Err(format!("{} has no {folder}: name a checkout of the repository", repository.display()));
    }
    let set = FIXTURE_REPOSITORY.get_or_init(|| repository.clone());
    if *set == repository {
        Ok(())
    } else {
        Err(format!("the fixture packs are already read from {}", set.display()))
    }
}

/// The registry entries of the city packs ([`city_pack_folders`]) of the checkout
/// `repository`, in the registry's order: pack id, manifest (no imported bounds: these cities
/// read no meshes), asset folder.
pub(crate) fn fixture_entries(
    repository: &Path,
) -> Result<Vec<(String, crate::assets::AssetManifest, String)>, String> {
    let mut packs = Vec::new();
    for folder in city_pack_folders() {
        let folder = repository.join(folder);
        let mut warnings = Vec::new();
        let pack = crate::assets::scanner::scan_pack(&folder, &mut warnings);
        match pack {
            Some(pack) if warnings.is_empty() => packs.push(pack),
            _ => return Err(format!("fixture pack {}: {warnings:?}", folder.display())),
        }
    }
    packs.sort_by(|a, b| a.pack.pack_id.cmp(&b.pack.pack_id));
    Ok(packs
        .into_iter()
        .flat_map(|pack| {
            let pack_id = pack.pack.pack_id;
            pack.assets
                .into_iter()
                .map(move |(manifest, dir)| (pack_id.clone(), manifest, dir))
        })
        .collect())
}

/// The checkout the fixture packs are read from: the one [`use_fixture_repository`] named, else
/// the build's own.
pub(crate) fn fixture_repository() -> PathBuf {
    FIXTURE_REPOSITORY
        .get()
        .cloned()
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join(".."))
}

// The starter town's flat world of `world_size_m` metres with `stock` registered, its main
// street joined to the border and its three cross streets of `half_length_m` each side of the
// main street: the town before any zoning.
fn town_streets(world_size_m: f32, half_length_m: f32, stock: fn(&mut SimCore)) -> SimCore {
    let mut core = SimCore::new(WorldConfig::new(world_size_m, world_size_m, 40.0, 10.0));
    core.precompute_road_mesh_data();
    stock(&mut core);
    let border_x = BORDER_INSET_M - core.heightmap.half_world_extents().0;
    commit_road(&mut core, (border_x, 0.0), (MAIN_STREET_END_X_M, 0.0));
    for x in CROSS_STREET_X_M {
        commit_road(
            &mut core,
            (x, -half_length_m),
            (x, half_length_m),
        );
    }
    let border_y = core.heightmap.sample_height_world(border_x, 0.0);
    let border = core.check_border_candidate_internal(Vector3::new(border_x, border_y, 0.0));
    assert!(border >= 0, "the trunk must end at the world edge");
    core.set_border_connection_internal(border as i32);
    core
}

pub(super) fn commit_road(core: &mut SimCore, (x0, z0): (f32, f32), (x1, z1): (f32, f32)) {
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: vec![Vector3::new(x0, 0.0, z0), Vector3::new(x1, 0.0, z1)],
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    );
    assert!(
        outcome.committed,
        "road ({x0}, {z0}) -> ({x1}, {z1}) rejected: {}",
        outcome.rejection
    );
}

#[cfg(test)]
fn paint_cross_street(core: &mut SimCore, x: f64, zone_type: ZoneType) {
    let reach = f64::from(CROSS_STREET_HALF_LENGTH_M) - ZONE_BRUSH_RADIUS_M;
    for (start, end) in [
        (-reach, -JUNCTION_CLEARANCE_M),
        (JUNCTION_CLEARANCE_M, reach),
    ] {
        paint(
            core,
            zone_type,
            ZONE_BRUSH,
            &[DVec2::new(x, start), DVec2::new(x, end)],
        );
    }
}

#[cfg(test)]
pub(super) fn paint(
    core: &mut SimCore,
    zone_type: ZoneType,
    shape: CellSelectionShape,
    path: &[DVec2],
) {
    paint_at_density(core, zone_type, ZoneDensity::Low, shape, path);
}

// [`paint`] at `density`.
#[cfg(test)]
fn paint_at_density(
    core: &mut SimCore,
    zone_type: ZoneType,
    density: ZoneDensity,
    shape: CellSelectionShape,
    path: &[DVec2],
) {
    let profile = core
        .zoning
        .profiles
        .runtime_id_for_zone_density(zone_type, density)
        .expect("baseline zoning profile");
    let preview = core.preview_cell_selection_internal(shape, path);
    assert!(
        core.apply_cell_selection_internal(&preview, profile),
        "{zone_type:?} paint along {path:?} selected no paintable cells"
    );
}

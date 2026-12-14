// SPDX-License-Identifier: GPL-3.0-or-later

//! Pre-populated city for timing the economy ticks (`ECON-13`).
//!
//! East-west row streets, crossed by a street every 400 m, bound bands of land zoned in a
//! repeating district pattern. Since round F2 of `PARCEL-12` (`docs/parcels.md` section 22.3) a
//! band is zoned with the parcel system's Street control on both sides of its row streets, the
//! rows spaced so the two sides' land meets back to back at its land use's depth; the old city,
//! each band painted with the cell brush as deep as its stock's deepest lot (`TOOLS-57` TP3),
//! stays buildable through [`CityLand::Cells`] until the cells are removed. Every parcel or lot
//! is filled through the demand spawn path with the city stock
//! (`godot/tests/city_stock.txt`, frozen Kuopio assets), and households are admitted through the
//! demand admission path; their carriers are placed at home instead of driving in, which is the
//! only step that bypasses the game. The city then runs frame by frame at maximum speed, so agents
//! move and the trips the economy starts finish as in the game. See
//! `docs/economy.md#econ-13-economy-tick-baseline`.
//!
//! Residents' cars need somewhere to stand (`PARK-02`, F8): the cross streets carry a parking
//! lane on both kerbs, the trunks none, and small lots stand along the rows between them. Each
//! car starts parked near its home, like its household placed at home.

#[cfg(test)]
pub(super) mod census_churn;
#[cfg(test)]
mod batch_commit;
#[cfg(test)]
mod commit_locality;
#[cfg(test)]
mod contract;
pub(crate) mod day_record;
#[cfg(test)]
mod envelope;
#[cfg(test)]
mod facing_streets;
#[cfg(test)]
mod frame_budget;
#[cfg(test)]
mod kiosk_mix;
#[cfg(test)]
mod land_record;
#[cfg(test)]
mod load_check;
#[cfg(test)]
mod parking_supply;
#[cfg(test)]
mod routing_benchmark;
#[cfg(test)]
mod snapshot;
#[cfg(test)]
mod save_ids;
pub(crate) mod stock;
#[cfg(test)]
mod walking_proof;
#[cfg(test)]
mod watchdog_probe;

use std::time::{Duration, Instant};

use glam::DVec2;
use godot::prelude::Vector3;

use super::budget::CityTreasury;
use super::frame::FRAME_DT_S;
use super::scenario::GrowthDayRecord;
use super::state::SimCore;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::core::config::WorldConfig;
use crate::simulation::core::time::SIMULATION_SPEED_STEPS;
use crate::simulation::economy::demand::{DemandBuildingActionPlan, retain_setup_store_spawns};
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::parcels::blocks::{REACH_MM, WorldFrame};
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::SplitMethod;

use crate::simulation::zoning::ZoneType;
use crate::simulation::zoning::cells::CellSelectionShape;
use crate::simulation::zoning::profiles::ZoneDensity;
pub(crate) use stock::install_city_stock;

// A row street's curb offset: half its 1 + 1 carriageway and its sidewalk. Neighbouring rows'
// lots meet back to back when their centre lines are whole cells plus both offsets apart (the
// zoning snap's rule, `docs/zoning.md`); on parcels, when they are both land uses' depths plus
// both offsets apart.
const ROW_CURB_OFFSET_M: f32 = 5.0;
const CELL_M: f32 = 10.0;
const CROSS_SPACING_M: f32 = 400.0;
const WORLD_MARGIN_M: f32 = 512.0;
// How far off a row street's centre line its Street strokes are drawn: inside the land, past
// the curb, as the painted town's strokes (`GrowthScenario::painted_town`).
const STROKE_OFFSET_M: f32 = 12.0;

/// The land a benchmark city's bands are zoned with (`PARCEL-12` round F2, `docs/parcels.md`
/// section 22.3): a parameter of the test fixture, not of the game. The cells' city stays
/// buildable for the timing records of both cities until the cells are removed (round Z1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CityLand {
    /// Each band zoned with the parcel system's Street control on both sides of its row
    /// streets, and every free parcel filled through the parcel book: the city of every caller
    /// that names no land.
    #[default]
    Parcels,
    /// Each band painted with the old cell brush and every cell lot filled: the city before
    /// round F2.
    Cells,
}

impl CityLand {
    /// The land's name in the snapshots' names and keys and in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::Parcels => "parcels",
            Self::Cells => "cells",
        }
    }

    /// The land of [`PopulatedCity::build`] in this process: in test builds
    /// `METRUM_PERF_LAND` (`parcels` or `cells`) chooses it, so one test binary times both
    /// cities (the timing runner's `--control-land` and `--branch-land`); else parcels.
    pub fn of_run() -> Self {
        #[cfg(test)]
        if let Ok(value) = std::env::var("METRUM_PERF_LAND") {
            return match value.as_str() {
                "parcels" => Self::Parcels,
                "cells" => Self::Cells,
                _ => panic!("METRUM_PERF_LAND is parcels or cells"),
            };
        }
        Self::default()
    }

    // The layout's fill with the city stock, sizing a tier's grid: residents per m² of the side,
    // which the headroom widens, so the map's side follows the tier. Measured: on cells (TP3)
    // 1,500 per km², the 10k grid keeping 5.6% of its homes spare and the 30k grid 4.0%; on
    // parcels (round F2) a full grid houses about 1,000 residents per km² of its area against
    // the cells' 1,360 (the 10k cells' size, 2.8 x 2.8 km, housed 7,847), so 1,100.
    fn residents_per_m2(self) -> f32 {
        match self {
            Self::Parcels => 1.1e-3,
            Self::Cells => 1.5e-3,
        }
    }
}
// Admission stops at the requested residents, so the grid keeps some homes empty.
const SIDE_HEADROOM: f32 = 1.08;
// The stock's homes hold one household of 1.75 people on average (a filled 10k grid, `TOOLS-57`
// TP3): admission asks for the households the residents still missing make at that size.
const RESIDENTS_PER_HOUSEHOLD: f32 = 1.75;

// One district: its zone and density and how many cells its band paints on each side. A
// district is a band of the grid, the land between two neighbouring row streets, so both of a
// band's sides front a street. A street generates at most six rows of cells (`CELL_DEPTH`), and
// each street of a band keeps its rows to the middle whatever the paint order (`ZONE-27`; before
// its fix the southern street, painted first, held the rows it reached and an eight-cell band
// gave its northern side no four-cell lot, measured by TP3).
#[derive(Clone, Copy)]
struct District {
    zone: ZoneType,
    density: ZoneDensity,
    depth_cells: u8,
}

const fn district(zone: ZoneType, density: ZoneDensity, depth_cells: u8) -> District {
    District {
        zone,
        density,
        depth_cells,
    }
}

// Bands repeat this pattern from south to north. Homes take six cells (three a side, the houses'
// and rowhouses' depth), factories ten (five a side for the four-cell factory lots) and shops
// twelve (six a side for the grocery's five). TP3 sized the factory and shop bands while
// `ZONE-27` stood; the widths are kept (eight and ten cells would now do), a resize being a new
// city design. Measured (TP3): a factory band beside each home band
// employs about half the residents (the stock's factories hire four to ten on 20-24 cells), and
// two shop bands in eleven stand a grocery for every 60-80 residents.
const DISTRICTS: [District; 11] = [
    district(ZoneType::Residential, ZoneDensity::Medium, 3),
    district(ZoneType::Industrial, ZoneDensity::Low, 5),
    district(ZoneType::Residential, ZoneDensity::Medium, 3),
    district(ZoneType::Industrial, ZoneDensity::Low, 5),
    district(ZoneType::Commercial, ZoneDensity::Low, 6),
    district(ZoneType::Industrial, ZoneDensity::Low, 5),
    district(ZoneType::Residential, ZoneDensity::Medium, 3),
    district(ZoneType::Industrial, ZoneDensity::Low, 5),
    district(ZoneType::Residential, ZoneDensity::Low, 3),
    district(ZoneType::Industrial, ZoneDensity::Low, 5),
    district(ZoneType::Commercial, ZoneDensity::Low, 6),
];

impl District {
    // The district's land use on parcels.
    fn land_use(self) -> LandUse {
        LandUse::of_zoning(self.zone, self.density).expect("a land use for every district")
    }

    // How deep the district's land reaches from its curb on `land`: on cells its cells; on
    // parcels the depth its land use's cut gives a band zoned from both sides (`docs/parcels.md`
    // 20.3, step 2.2): a strips profile's depth, and the box split's reach (3.10), within which
    // it takes all the land.
    fn depth_m(self, land: CityLand) -> f32 {
        match land {
            CityLand::Cells => CELL_M * f32::from(self.depth_cells),
            CityLand::Parcels => {
                let profile = self.land_use().profile_in_force();
                let depth_mm = match profile.method {
                    SplitMethod::Strips => profile.depth,
                    SplitMethod::BoxSplit => REACH_MM,
                };
                depth_mm as f32 / 1000.0
            }
        }
    }
}

// The district of band `band`, between rows `band` and `band + 1`.
fn band_district(band: usize) -> District {
    DISTRICTS[band % DISTRICTS.len()]
}

// The distance between the centre lines of rows `band` and `band + 1`: the band's lots or
// parcels on both sides, back to back between the two curbs.
fn band_width_m(band: usize, land: CityLand) -> f32 {
    2.0 * (ROW_CURB_OFFSET_M + band_district(band).depth_m(land))
}

// Construction is free and the treasury never runs out, so city services stay funded in every
// tier; solvency is the growth scenario's measure, not this one. A 100k city spends about 1e6 a
// day, and at 1e10 an f64 still resolves 2e-6: at 1e15 every posting rounded to 0.125, which
// broke money conservation once settlement posted per entity (`SIM-02-G`).
const FUNDED_TREASURY: f64 = 1.0e10;
const WARM_UP_DAYS: u32 = 2;
// One border trunk per this many residents. Imports cross the border on the roads alone, so a
// single trunk could not supply a 100k city's industry. One per 10,000 held 250-1,100 freight
// carriers queued at its border nodes at each day's end, up to a game day each, once vehicles
// took their real lengths (`TRAFFIC-38`); widening the trunks to 2 + 2 instead cost the 30k grid
// the homes of its trunk rows (29,614 housed).
const RESIDENTS_PER_BORDER: f32 = 5_000.0;
// One small lot stands along every this many row blocks, a checkerboard of the grid: lots take
// homes, and the floored grid must still house its tier (30k has about 2% to spare).
const ROW_BLOCKS_PER_LOT: usize = 2;
// How far off the row's centre line a lot is asked for: nearer its own row than the next.
const LOT_REQUEST_OFFSET_M: f32 = 15.0;
// The homes a grid must keep empty after admission, or it is built one block wider: a full city
// takes no more households and reads smaller than its tier (10k kept 1.1% and 100k keeps 4.3%).
const MIN_SPARE_HOMES: f32 = 0.02;

/// Wall-clock cost of the fixed-slot systems at the start of one hour, as
/// [`PopulatedCity::advance_hour`] and [`PopulatedCity::advance_hour_through_actions`] step it.
/// Entity phases, queues and rolling chunks run in every slot and are not included.
#[derive(Clone, Copy, Debug)]
pub struct EconomyHourTimes {
    /// The census publication, what is left of the operational hour and the planning slots that
    /// ran in the stepped frames (`SIM-02-K`).
    pub hourly: Duration,
    /// The calendar close; present only when the hour started a day. Daily settlement runs at
    /// each entity's own daily phase in every slot (`SIM-02-G`).
    pub daily: Option<Duration>,
    /// Whether the hour does not start a day. Every hour runs its four planning slots; the
    /// economy benchmark and `PERF-01` time the 23 hours without the calendar close, as they
    /// did before `SIM-02-K`, so their means stay comparable.
    pub demand_pass: bool,
}

/// Wall-clock cost of each [`PopulatedCity::build`] phase, for projecting larger tiers.
#[derive(Clone, Copy, Debug, Default)]
pub struct PopulatedCityBuildTimes {
    /// Street grid, border connection and the bulk road finalization.
    pub street_grid: Duration,
    /// Painting the row districts with the player's brush.
    pub zoning: Duration,
    /// Spawning and completing a building on every legal lot.
    pub lots: Duration,
    /// Household admission until the requested residents live in the city.
    pub admission: Duration,
    /// The warm-up days' operational hours and daily settlements.
    pub warm_up: Duration,
}

/// A fully built, fully housed city whose economy ticks can be timed hour by hour.
pub struct PopulatedCity {
    core: SimCore,
    departures: u32,
}

impl PopulatedCity {
    /// Builds a street grid large enough for `residents`, fills every zoned parcel or lot,
    /// admits households until at least `residents` people live in the city, then runs two
    /// simulated days so employment and inventories settle. The clock starts at day 1, 07:30, at
    /// maximum speed. The land is [`CityLand::of_run`]'s: parcels unless a test run asks for
    /// cells.
    ///
    /// The grid floors its width to whole cross-street blocks. Where that loses more area than
    /// the side's headroom keeps, so the floored grid cannot house `residents` (1,300 and 13,000
    /// residents, `ROAD-68-K24`) or keeps too few homes spare to grow (10,000), the city is built
    /// once more one block wider, covering its side; a tier the floored grid houses with room is
    /// built exactly as before. Panics if the wider grid holds too few homes as well, which means
    /// the sizing constants no longer match the bootstrap pack.
    pub fn build(residents: u32) -> Self {
        Self::build_on(residents, CityLand::of_run())
    }

    /// [`Self::build`] on the land `land`.
    pub fn build_on(residents: u32, land: CityLand) -> Self {
        Self::build_timed_on(residents, land).0
    }

    /// [`Self::build`], also returning the wall-clock cost of each phase, summed over both
    /// grids when the floored one was not wide enough.
    pub fn build_timed(residents: u32) -> (Self, PopulatedCityBuildTimes) {
        Self::build_timed_on(residents, CityLand::of_run())
    }

    /// [`Self::build_timed`] on the land `land`.
    pub fn build_timed_on(residents: u32, land: CityLand) -> (Self, PopulatedCityBuildTimes) {
        let side_m = side_m_for(residents, land);
        let floored = crosses_for(side_m);
        let mut times = PopulatedCityBuildTimes::default();
        let mut housed = 0;
        for crosses in [floored, floored + 1] {
            let started = Instant::now();
            let (mut core, row_z, half_x) = street_grid_with_crosses(side_m, crosses, land);
            times.street_grid += started.elapsed();
            let started = Instant::now();
            add_parking_lots(&mut core, &row_z, half_x);
            zone_districts(&mut core, &row_z, half_x, land);
            times.zoning += started.elapsed();
            let started = Instant::now();
            fill_lots(&mut core, residents, land);
            times.lots += started.elapsed();
            core.time.speed_multiplier = SIMULATION_SPEED_STEPS[SIMULATION_SPEED_STEPS.len() - 1];
            let mut city = Self {
                core,
                departures: 0,
            };
            let started = Instant::now();
            housed = city.admit_households(residents);
            times.admission += started.elapsed();
            if housed < residents || (crosses == floored && city.spare_homes() < MIN_SPARE_HOMES) {
                continue;
            }
            let started = Instant::now();
            for _ in 0..WARM_UP_DAYS * 24 {
                city.advance_hour();
            }
            times.warm_up = started.elapsed();
            return (city, times);
        }
        panic!("{housed} residents housed, {residents} requested on {}", land.name());
    }

    /// City totals at the current clock, in the growth scenario's record form.
    pub fn record(&self) -> GrowthDayRecord {
        Self::record_of(&self.core, self.departures)
    }

    /// [`Self::record`] of any core, with the `departures` counted so far (the agent tool's day
    /// record of a scene or save, `TOOLS-54`).
    pub(crate) fn record_of(core: &SimCore, departures: u32) -> GrowthDayRecord {
        let city = core.daily_city_flow_diagnostics();
        let (net_open_jobs, vacancy_reserve, _) = core.demand.housing_balance();
        GrowthDayRecord {
            day: core.time.day_index,
            households: city.active_households,
            residents: city.resident_agents,
            employed: city.employed_agents,
            jobs: city
                .commercial_job_capacity
                .saturating_add(city.industrial_job_capacity),
            buildings: core.allocator.buildings.len() as u32,
            treasury: core.treasury.balance,
            vacant_homes: city.vacant_household_slots,
            vacancy_reserve,
            unhoused_households: city.unhoused_households,
            net_open_jobs,
            departures,
        }
    }

    /// The built city's core and the departures its record has counted, for the agent tool's
    /// staging (`TOOLS-54`), which runs the core on its own.
    pub(crate) fn into_core(self) -> (SimCore, u32) {
        (self.core, self.departures)
    }

    /// Steps frames until the clock crosses the next whole hour and returns the cost of the
    /// fixed-slot systems that frame ran: the census publication, what is left of the
    /// operational hour, the planning slots it reached and, when a day starts, the calendar
    /// close. Agent movement and the other frame phases run but are not timed.
    pub fn advance_hour(&mut self) -> EconomyHourTimes {
        loop {
            // One maximum-speed frame spans about half an authored minute, so it never crosses
            // two hours.
            let frame = self.core.step_frame(FRAME_DT_S);
            if frame.hourly_ticks > 0 {
                let midnight = frame.daily_ticks > 0;
                if midnight {
                    self.departures += self.core.demand.housing_balance().2;
                }
                return EconomyHourTimes {
                    hourly: Duration::from_secs_f64(frame.hourly_ms / 1000.0),
                    daily: midnight.then(|| Duration::from_secs_f64(frame.daily_ms / 1000.0)),
                    demand_pass: !midnight,
                };
            }
        }
    }

    /// [`Self::advance_hour`], then the frames up to and including the hour's actions slot,
    /// following the hour's slot layout. The hour's demand planning runs at the first slots of
    /// its minutes 0–3 and its building actions (permits) at minute 3's (`SIM-02-I`,
    /// `PlanningSlot`), each in a frame of its own at maximum speed (about 8.5 slots a frame).
    /// A window ending here holds the whole hour's planning and actions; the planning slots of
    /// the frames after the first are added to `hourly`.
    pub fn advance_hour_through_actions(&mut self) -> EconomyHourTimes {
        use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
        use crate::simulation::economy::demand::PlanningSlot;
        let mut times = self.advance_hour();
        // The clock's slot in progress has run (`TimeSystem::absolute_slot`).
        while self.core.time.absolute_slot() % SLOTS_PER_HOUR < PlanningSlot::Actions as u64 {
            let frame = self.core.step_frame(FRAME_DT_S);
            times.hourly += Duration::from_secs_f64(frame.hourly_ms / 1000.0);
        }
        times
    }

    // Admits households until `residents` live in the city or no home is left; returns the
    // residents housed.
    fn admit_households(&mut self, residents: u32) -> u32 {
        let core = &mut self.core;
        core.transit_network
            .rebuild_pathing_if_dirty(&mut core.region_graph);
        loop {
            let core = &mut self.core;
            let housed = core.daily_city_flow_diagnostics().resident_agents;
            let wanted = (residents.saturating_sub(housed) as f32 / RESIDENTS_PER_HOUSEHOLD).ceil() as u32;
            let launched = core
                .allocator
                .execute_demand_household_admission_with_income(
                    wanted,
                    core.households.households.len(),
                    &mut core.agents,
                    &core.transit_network,
                    &core.region_graph,
                    // This fixture explicitly prepopulates a city outside demand admission.
                    |_, _, _| true,
                );
            // Carriers arrive at once instead of driving in from the border, and move in. One
            // that a swap-remove moved into the lane snapshot leaves it first (`ROAD-68-K24`).
            core.agents.held_arrivals.clear();
            let first_new = core.households.households.len();
            for i in 0..core.agents.len() {
                if core.agents.pending_household_size[i] > 0 {
                    core.agents.place_arrival_carrier_at_home(i);
                    core.households.materialize_arrival_carrier(
                        i,
                        &mut core.agents,
                        &core.allocator,
                    );
                }
            }
            self.core.publish_parking_households();
            self.park_new_cars(first_new);
            self.advance_hour();
            let housed = self.core.daily_city_flow_diagnostics().resident_agents;
            if housed >= residents || launched == 0 {
                return housed;
            }
        }
    }

    // The share of the city's homes still empty. O(1) over the day's diagnostics.
    fn spare_homes(&self) -> f32 {
        let city = self.core.daily_city_flow_diagnostics();
        let vacant = city.vacant_household_slots as f32;
        vacant / (vacant + city.active_households as f32)
    }

    // Cars arrive with their households, already parked near home: as the carriers skip the drive
    // in, their cars skip the queue at the border, which would take days at a road's capacity for
    // a whole city admitted at once. A car with no free bay near home stays stored and arrives
    // as in the game. O(new households × local candidates).
    fn park_new_cars(&mut self, first_new: usize) {
        let core = &mut self.core;
        let new = core.households.households.iter().enumerate().skip(first_new);
        for (id, household) in new {
            let owner = core.households.handles.handle(id).to_bits();
            let car = core.parking.household_car(owner);
            if !car.is_none() && core.parking.vehicle_place(car).is_none() {
                let home = core.allocator.building_handles.handle(household.home_building_id);
                core.parking.seed_fixture_car(car, home.to_bits());
            }
        }
    }
}

pub(super) fn side_m_for(residents: u32, land: CityLand) -> f32 {
    (residents as f32 / land.residents_per_m2()).sqrt() * SIDE_HEADROOM
}

// The cross streets of a `side_m` grid: whole blocks, floored.
pub(super) fn crosses_for(side_m: f32) -> usize {
    (side_m / CROSS_SPACING_M) as usize + 1
}

/// Builds the street grid of a `side_m` square city on parcels with every parcel built and
/// complete.
#[cfg(test)]
pub(super) fn zoned_city(side_m: f32) -> SimCore {
    zoned_city_on(side_m, CityLand::Parcels)
}

/// [`zoned_city`] on the land `land`.
#[cfg(test)]
pub(super) fn zoned_city_on(side_m: f32, land: CityLand) -> SimCore {
    zoned_city_with_crosses(side_m, crosses_for(side_m), land)
}

/// [`zoned_city_on`] with `crosses` cross streets, as [`PopulatedCity::build`] widens a grid.
#[cfg(test)]
pub(super) fn zoned_city_with_crosses(side_m: f32, crosses: usize, land: CityLand) -> SimCore {
    let (mut core, row_z, half_x) = street_grid_with_crosses(side_m, crosses, land);
    add_parking_lots(&mut core, &row_z, half_x);
    zone_districts(&mut core, &row_z, half_x, land);
    // No household is admitted, so no smaller store is filled (`ECON-32`).
    fill_lots(&mut core, 0, land);
    core
}

// The cells' [`zoned_city`] in a square world `world_m` wide instead of the grid's own margin,
// its trunk continuing to that world's west edge (`ROAD-68-G` part 8, the commit locality
// fixture, whose commits measure the cells' lot plan).
#[cfg(test)]
fn zoned_city_in_world(side_m: f32, world_m: f32) -> SimCore {
    let land = CityLand::Cells;
    let (mut core, row_z, half_x) =
        street_grid_in_world(side_m, crosses_for(side_m), Some(world_m), land);
    add_parking_lots(&mut core, &row_z, half_x);
    zone_districts(&mut core, &row_z, half_x, land);
    // No household is admitted, so no smaller store is filled (`ECON-32`).
    fill_lots(&mut core, 0, land);
    core
}

// The bundled small lot's id: the city stock registers it with its parts' LOD0 bounds, as the
// game imports it (a lot's surface comes from its meshes' bounds).
const SMALL_LOT: &str = "parking:building.parking.small_lot";

// A parking lane on both kerbs of every cross street, as a player's road type would have drawn
// them; the rows run east-west, so a trunk gets none, and a row's back-to-back lots have no depth
// to give. Runs on the bulk load's edges, before its one finalization lays them out; returns them.
fn add_kerbside_lanes(core: &mut SimCore) -> Vec<usize> {
    let graph = &mut core.region_graph;
    let mut parked = Vec::new();
    for edge in 0..graph.edge_count() {
        let road = graph.edge(edge);
        let (start, end) = (graph.node(road.start_node).pos, graph.node(road.end_node).pos);
        if road.deleted || (start.x - end.x).abs() > 1.0 {
            continue;
        }
        let (fwd, bkw, attributes) = (road.fwd_lanes, road.bkw_lanes, RoadAttributes::of_edge(road));
        let both = RoadParking {
            left: true,
            right: true,
        };
        graph.set_edge_cross_section(edge, fwd, bkw, None, both, attributes);
        parked.push(edge);
    }
    parked
}

// Publishes the kerbside bays of the laid-out grid: a bulk load runs no road commit, which would.
fn publish_kerbside_bays(core: &mut SimCore, parked: Vec<usize>) {
    core.transit_network.roadbed.compile_dirty(&core.region_graph);
    core.reconcile_parking_frontages(&parked.into_iter().collect());
}

// A small lot at the middle of every `ROW_BLOCKS_PER_LOT`th row block, on alternating sides,
// before the rows are zoned, as a player places a lot and zones around it. O(lots) placements.
fn add_parking_lots(core: &mut SimCore, row_z: &[f32], half_x: f32) {
    let lot = SMALL_LOT;
    let blocks = (2.0 * half_x / CROSS_SPACING_M) as usize;
    for (row, &z) in row_z.iter().enumerate() {
        for block in 0..blocks {
            if !(row + block).is_multiple_of(ROW_BLOCKS_PER_LOT) {
                continue;
            }
            let x = -half_x + (block as f32 + 0.5) * CROSS_SPACING_M;
            let side = if (row / 2).is_multiple_of(2) { 1.0 } else { -1.0 };
            core.place_service_building_internal(lot, x, z + side * LOT_REQUEST_OFFSET_M)
                .unwrap_or_else(|error| panic!("lot at ({x}, {z}): {error:?}"));
        }
    }
}

// Zones every band in the repeating district pattern on `land`.
fn zone_districts(core: &mut SimCore, row_z: &[f32], half_x: f32, land: CityLand) {
    match land {
        CityLand::Parcels => stroke_districts(core, row_z, half_x),
        CityLand::Cells => paint_districts(core, row_z, half_x),
    }
}

// The strips of the district pattern: each band's two row streets, the side facing the band
// (`1.0` north of the row, `-1.0` south), and the outer sides of the first and last rows, which
// take their band's district too.
fn district_strips(row_z: &[f32]) -> impl Iterator<Item = (usize, usize, f32)> {
    let bands = row_z.len() - 1;
    let strips = (0..bands).flat_map(|band| [(band, band, 1.0), (band, band + 1, -1.0)]);
    strips.chain([(0, 0, -1.0), (bands - 1, bands, 1.0)])
}

// Zones every band with the parcel system's Street control, as a player strokes a street side
// (`SimCore::zone_stretch`, the tool's rule the agent tools and fixtures share): on each strip,
// row block by row block, two strokes from the block's middle out past its ends, which take the
// whole street side between the cross streets (a stroke ends at its side's end). One line step
// each: `O(S)` strokes for `S = 2 x strips x row blocks`, each the step's cost, which cuts the
// one block it zones (`O(1)` blocks a stroke; the block's neighbours are matched and kept).
fn stroke_districts(core: &mut SimCore, row_z: &[f32], half_x: f32) {
    let blocks = (2.0 * half_x / CROSS_SPACING_M) as usize;
    let mm = |x: f32, z: f32| [(f64::from(x) * 1000.0) as i64, (f64::from(z) * 1000.0) as i64];
    for (band, row, side) in district_strips(row_z) {
        let value = LineValue::Land(band_district(band).land_use());
        let z = row_z[row] + side * STROKE_OFFSET_M;
        for block in 0..blocks {
            let middle = -half_x + (block as f32 + 0.5) * CROSS_SPACING_M;
            for end in [middle - CROSS_SPACING_M, middle + CROSS_SPACING_M] {
                let done = core.zone_stretch(mm(middle, z), mm(end, z), value);
                assert!(
                    matches!(done, Some(Ok(lines)) if lines > 0),
                    "band {band}, row {row}, block {block}: {done:?}"
                );
            }
        }
    }
    core.adopt_pending_cell_lots();
}

// Zones every band in the repeating district pattern with the player's brush: the strip along
// each of its two streets, from the curb to its depth, the brush on the strip's middle line
// selecting its cell centres and no other. The outer sides of the first and last rows take their
// band's district too.
fn paint_districts(core: &mut SimCore, row_z: &[f32], half_x: f32) {
    for (band, row, side) in district_strips(row_z) {
        let district = band_district(band);
        let depth_m = district.depth_m(CityLand::Cells);
        let z = f64::from(row_z[row] + side * (ROW_CURB_OFFSET_M + 0.5 * depth_m));
        let shape = CellSelectionShape::Brush {
            radius_m: f64::from(0.5 * depth_m - 1.0),
        };
        let path = [
            DVec2::new(f64::from(-half_x), z),
            DVec2::new(f64::from(half_x), z),
        ];
        let profile = core
            .zoning
            .profiles
            .runtime_id_for_zone_density(district.zone, district.density)
            .expect("a zoning profile for every district");
        let preview = core.preview_cell_selection_internal(shape, &path);
        assert!(
            core.apply_cell_selection_internal(&preview, profile),
            "band {band} selected no paintable cells along row {row}"
        );
    }
}

/// Builds the street grid of a `side_m` square city and its border connections, unzoned: one row
/// street per [`RESIDENTS_PER_BORDER`] of the city's fill continues to the world edge, evenly
/// spaced and alternating west and east. Returns the city, the z of every row street and the
/// half width of the grid along x.
#[cfg(test)]
pub(super) fn street_grid(side_m: f32, land: CityLand) -> (SimCore, Vec<f32>, f32) {
    street_grid_with_crosses(side_m, crosses_for(side_m), land)
}

// `street_grid` with `crosses` cross streets instead of the side's floored count.
fn street_grid_with_crosses(
    side_m: f32,
    crosses: usize,
    land: CityLand,
) -> (SimCore, Vec<f32>, f32) {
    street_grid_in_world(side_m, crosses, None, land)
}

// The z of every row street of a `side_m` grid on `land`, centred on 0: rows go in band by band
// while they stay within the side, as whole cross blocks floor x.
pub(super) fn row_z_for(side_m: f32, land: CityLand) -> Vec<f32> {
    let mut row_z = vec![0.0];
    loop {
        let next = row_z[row_z.len() - 1] + band_width_m(row_z.len() - 1, land);
        if next > side_m {
            break;
        }
        row_z.push(next);
    }
    let half_z = row_z[row_z.len() - 1] * 0.5;
    row_z.iter().map(|z| z - half_z).collect()
}

// `street_grid_with_crosses` in a world `world_m` wide, or the grid's own margin around it.
fn street_grid_in_world(
    side_m: f32,
    crosses: usize,
    world_m: Option<f32>,
    land: CityLand,
) -> (SimCore, Vec<f32>, f32) {
    let row_z = row_z_for(side_m, land);
    let rows = row_z.len();
    let half_x = (crosses - 1) as f32 * CROSS_SPACING_M * 0.5;
    let half_z = row_z[rows - 1];
    // The margin's world rounded up to the world rules' 128 m side step.
    let world = world_m.unwrap_or_else(|| {
        let side_m = 2.0 * half_x.max(half_z) + 2.0 * WORLD_MARGIN_M;
        (side_m / WorldConfig::WORLD_SIDE_MULTIPLE_M).ceil() * WorldConfig::WORLD_SIDE_MULTIPLE_M
    });
    let mut core = SimCore {
        treasury: CityTreasury::new(FUNDED_TREASURY),
        benchmark_mode: true,
        ..SimCore::new(WorldConfig::new(world, world, 40.0, 10.0))
    };
    core.precompute_road_mesh_data();
    install_city_stock(&mut core);

    let residents = (side_m / SIDE_HEADROOM).powi(2) * land.residents_per_m2();
    let trunks = ((residents / RESIDENTS_PER_BORDER).round() as usize).clamp(1, rows);
    // Trunk k runs from the west edge when k is even and to the east edge when it is odd; a
    // single trunk is the middle row from the west.
    let trunk_rows: Vec<usize> = (0..trunks)
        .map(|k| (2 * k + 1) * rows / (2 * trunks))
        .collect();
    let edge_x = core.heightmap.half_world_extents().0 - 1.0;
    // The bulk road path of the in-game benchmark city: lanes are rebuilt once at the end.
    core.transit_network.bulk_load = true;
    // Cross streets go in one block at a time, so a row meets existing junctions instead of
    // splitting a street that runs the whole city: every split recompiles the longer remainder's
    // span, which made the grid grow with rows × crosses × city side (`ROAD-52`).
    let arterial = arterial_lanes();
    for i in 0..crosses {
        let x = i as f32 * CROSS_SPACING_M - half_x;
        for block in row_z.windows(2) {
            add_road(&mut core, (x, block[0]), (x, block[1]), arterial);
        }
    }
    for (row, &z) in row_z.iter().enumerate() {
        let (start, end, lanes) = match trunk_rows.iter().position(|&trunk| trunk == row) {
            Some(k) if k % 2 == 0 => (-edge_x, half_x, arterial),
            Some(_) => (-half_x, edge_x, arterial),
            None => (-half_x, half_x, 1),
        };
        add_road(&mut core, (start, z), (end, z), lanes);
    }
    let parked = add_kerbside_lanes(&mut core);
    {
        let core = &mut core;
        core.transit_network
            .finalize_bulk_load(&mut core.region_graph, &mut core.allocator);
        // Their width is in the curb frames' source, as an in-place edit refreshes it.
        core.zoning
            .mark_cell_lots_for_roads(&core.region_graph, parked.iter().copied());
    }
    for (k, &row) in trunk_rows.iter().enumerate() {
        let (x, z) = (if k % 2 == 0 { -edge_x } else { edge_x }, row_z[row]);
        let y = core.heightmap.sample_height_world(x, z);
        let border = core.check_border_candidate_internal(Vector3::new(x, y, z));
        assert!(border >= 0, "trunk {k} must end at the world edge");
        core.set_border_connection_internal(border as i32);
    }
    // The grid's lanes, routing and roadbed settle below, with the pockets' pieces.
    #[cfg(test)]
    add_perf_pockets(&mut core);
    #[cfg(test)]
    add_perf_roundabouts(&mut core);
    // The fixture admits households outside frames, so it installs the border connections'
    // routing rebuild (D7) now instead of holding its first frames.
    core.transit_network.settle_cch();
    core.fit_lanes_to_road_surface();
    // A bulk road build is a world-scale change: the graded terrain resets once here, as a load
    // does, not left to the player's first commit (`ROAD-68-D` part 6).
    core.subsume_world_scale_road_changes();
    core.bump_global_terrain_payload_generation();
    publish_kerbside_bays(&mut core, parked);
    if land == CityLand::Parcels {
        // The bulk load lays the roads without a publication, so the parcel book has no blocks:
        // it is made from the roads as a load makes it, before anything stands on the land.
        core.adopt_pending_cell_lots();
        let world = WorldFrame::of_world(&core.config);
        core.parcels = ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
    }
    (core, row_z, half_x)
}

// Lanes per direction of the grid's arterials: every cross street and the border trunks. One
// (the 2-Lane Road) unless a test sets `METRUM_PERF_ARTERIALS=4lane`, which gives them the
// 4-Lane Road (2 + 2): the `ROAD-94` diagnosis variant, the one populated city whose approaches
// have lanes to choose. Not a contract tier.
fn arterial_lanes() -> i32 {
    #[cfg(test)]
    if let Ok(value) = std::env::var("METRUM_PERF_ARTERIALS") {
        assert_eq!(value, "4lane", "METRUM_PERF_ARTERIALS is 4lane");
        return 2;
    }
    1
}

// `METRUM_PERF_POCKETS=right`, `left` or `both` (test builds, `ROAD-95` rounds R5a3 and R5c1): once
// the street grid is built and before it is zoned, as a player would add them before zoning, a
// 40 m turn pocket of those roles on every arterial road's end at a junction (a left pocket on
// these undivided roads moves the oncoming side out by a lane): the border trunks' approaches,
// and the cross streets' 50 m blocks, which are too short for one (`pocket_road_too_short`).
// Zoned parcels refuse the widening (`parcel_overlap`), so a built city takes none; and the 1+1
// row streets get none: their pockets would cost the back-to-back lots behind them (with them the
// wider grid housed 9,302 residents for 10,000). The requests are listed before the first edit, by edge id and then its
// end node first, its start second: a pocket at the end keeps the road's id on the part that
// still reaches its start junction. Prints the placed pockets and the refusals by reason on a
// `PERF_POCKETS` line. Not a contract tier.
#[cfg(test)]
fn add_perf_pockets(core: &mut SimCore) {
    use crate::simulation::network::pockets::PocketRequest;
    use crate::simulation::network::roadbed::EdgeEnd;
    use std::collections::BTreeMap;

    let Ok(value) = std::env::var("METRUM_PERF_POCKETS") else {
        return;
    };
    let (left, right) = match value.as_str() {
        "right" => (false, true),
        "left" => (true, false),
        "both" => (true, true),
        _ => panic!("METRUM_PERF_POCKETS is right, left or both"),
    };
    let graph = &core.region_graph;
    let junction = |node: u32| graph.node_adjacency(graph.get_valid_node(node)).len() >= 3;
    let requests: Vec<PocketRequest> = (0..graph.edge_count())
        .filter(|&edge| {
            let road = graph.edge(edge);
            !road.deleted && road.fwd_lanes >= 2 && road.bkw_lanes >= 2
        })
        .flat_map(|edge| {
            let road = graph.edge(edge);
            [
                (EdgeEnd::End, road.end_node),
                (EdgeEnd::Start, road.start_node),
            ]
            .into_iter()
            .filter(|&(_, node)| junction(node))
            .map(move |(end, _)| PocketRequest {
                edge,
                end,
                left,
                right,
                body_m: 40.0,
            })
        })
        .collect();
    let mut placed = 0;
    let mut refused: BTreeMap<String, u32> = BTreeMap::new();
    for request in requests {
        if core.set_road_pocket_internal(request) {
            placed += 1;
        } else {
            let reason = core
                .last_road_rejection
                .take()
                .map_or_else(|| "unknown".to_owned(), |rejection| rejection.reason);
            *refused.entry(reason).or_default() += 1;
        }
    }
    // Each edit rebuilt its lanes locally, appending lane ids; the grid's lanes are rebuilt whole,
    // numbered as the bulk build and a load number them, so the prepared snapshot's continuation
    // check compares like with like (it compares raw lane ids).
    core.transit_network
        .lane_system
        .rebuild(&mut core.region_graph);
    eprintln!(
        "PERF_POCKETS {}",
        serde_json::json!({"placed": placed, "refused": refused})
    );
}

// `METRUM_PERF_ROUNDABOUTS=n` (test builds, `ROAD-62` round R7c, D17): once the street grid is
// built and before it is zoned, as `METRUM_PERF_POCKETS` does, up to n junctions become rings at
// the default diameter through the tool's own transaction, the highest degree first and in id
// order. Every junction of the 1+1 city is 1+1; on `METRUM_PERF_ARTERIALS=4lane` each has a 2+2
// arm, so its rings have two lanes. A junction the transaction refuses is passed over, a block's
// neighbour of a ring most often. Prints the rings placed, the junctions they replace and the
// refusals by reason on a `PERF_ROUNDABOUTS` line. Not a contract tier.
#[cfg(test)]
fn add_perf_roundabouts(core: &mut SimCore) {
    use crate::simulation::network::roundabouts::{
        RoundaboutRequest, RoundaboutSite, default_diameter_m,
    };
    use std::collections::BTreeMap;

    let Ok(value) = std::env::var("METRUM_PERF_ROUNDABOUTS") else {
        return;
    };
    let wanted: usize = value
        .parse()
        .expect("METRUM_PERF_ROUNDABOUTS must be an integer");
    let graph = &core.region_graph;
    let mut junctions: Vec<(usize, u32)> = (0..graph.node_count() as u32)
        .map(|node| (graph.node_adjacency(node).len(), node))
        .filter(|&(degree, _)| degree >= 3)
        .collect();
    junctions.sort_unstable_by_key(|&(degree, node)| (std::cmp::Reverse(degree), node));
    // `METRUM_PERF_RINGS_SKIP_TRUNK` (round R7c2, a measurement): the junctions on a border trunk
    // stay plain, so the rings stand where only the grid's own traffic crosses them. Off by
    // default: D17's selection is unchanged.
    let trunk_junctions: Vec<u32> = if std::env::var_os("METRUM_PERF_RINGS_SKIP_TRUNK").is_some() {
        let mut borders = Vec::new();
        crate::simulation::economy::logistics::collect_connected_border_nodes(
            &core.region_graph,
            &mut borders,
        );
        let neighbours = |&node: &u32| -> Vec<u32> {
            let adjacent = core.region_graph.node_adjacency(node).iter();
            adjacent
                .map(|&edge| core.region_graph.edge(edge))
                .map(|edge| {
                    if edge.start_node == node {
                        edge.end_node
                    } else {
                        edge.start_node
                    }
                })
                .collect()
        };
        borders.iter().flat_map(neighbours).collect()
    } else {
        Vec::new()
    };
    let mut placed = Vec::new();
    let mut refused: BTreeMap<String, u32> = BTreeMap::new();
    for (_, node) in junctions {
        if placed.len() == wanted {
            break;
        }
        if trunk_junctions.contains(&node) {
            continue;
        }
        let site = RoundaboutSite::Junction(node);
        let diameter_m = default_diameter_m(site.lanes(&core.region_graph));
        if core.place_roundabout_internal(RoundaboutRequest { site, diameter_m }) {
            placed.push(node);
        } else {
            let reason = core
                .last_road_rejection
                .take()
                .map_or_else(|| "unknown".to_owned(), |rejection| rejection.reason);
            *refused.entry(reason).or_default() += 1;
        }
    }
    // A load drops the junctions the rings replaced and renumbers the nodes, and the prepared
    // snapshot's continuation check compares raw ids: the grid goes through a save here, so the
    // city is built on the ids a load gives it.
    let path = std::env::temp_dir().join(format!("metrum_rings_{}.sqlite", std::process::id()));
    let path_text = path.to_str().expect("a temporary path");
    core.save_game_settled_at(path_text, None, 0)
        .expect("the street grid saves");
    core.load_game_internal(path_text)
        .expect("the street grid loads");
    let _ = std::fs::remove_file(&path);
    eprintln!(
        "PERF_ROUNDABOUTS {}",
        serde_json::json!({"placed": placed.len(), "junctions": placed, "refused": refused})
    );
}

fn add_road(core: &mut SimCore, (x0, z0): (f32, f32), (x1, z1): (f32, f32), lanes: i32) {
    let outcome = core.add_road_internal(
        vec![Vector3::new(x0, 0.0, z0), Vector3::new(x1, 0.0, z1)],
        lanes,
        lanes,
    );
    assert!(
        outcome.committed,
        "road ({x0}, {z0}) -> ({x1}, {z1}) rejected: {}",
        core.last_road_timing
    );
}

// Spawns a building on every legal parcel or lot through the demand executor, then completes
// construction. No economic proof runs, but the store size rule does (`ECON-32`): where a good
// has stores of more than one size, each round keeps its largest stores and places a smaller one
// only for the demand of `residents`, the population the city will admit, that the stores before
// it leave (`retain_setup_store_spawns`). A parcel or lot whose smaller store is refused stays
// empty.
//
// On parcels each pass adopts the parcel book first, collects growth's candidates with it
// (`parcels: Some`, one per free parcel or joined plot, `docs/parcels.md` 19.21) and places each
// spawn through it, as a queued spawn is placed in the game (`execute_single_demand_spawn_action`
// with the book): a placement takes its land from the book at once, so a later spawn of the pass
// on land taken since reads it again and stands or is refused. A pass is `O(F x N)` placements
// for `F` free parcels and `N` distinct needs (growth's scan bound), and the passes end when one
// places nothing; nothing in a pass is quadratic in buildings.
fn fill_lots(core: &mut SimCore, residents: u32, land: CityLand) {
    loop {
        if land == CityLand::Cells {
            core.prepare_cell_lots_internal();
        } else {
            core.adopt_pending_cell_lots();
        }
        core.allocator
            .prepare_building_site_query_index(core.config.zone_cell_m);
        core.transit_network
            .roadbed
            .compile_dirty(&core.region_graph);
        let candidates = core.allocator.collect_demand_spawn_candidates_by_use(
            &core.zoning,
            &core.region_graph,
            core.demand.runtime_catalog(),
            &[],
            BuildingSiteEnvironment {
                road_surface: &core.transit_network.roadbed,
                terrain: &core.heightmap,
                parcels: (land == CityLand::Parcels).then_some(&core.parcels),
            },
        );
        let mut plan = DemandBuildingActionPlan::default();
        for (spawns, candidates) in [
            (&mut plan.residential.spawns, candidates.residential),
            (&mut plan.commercial.spawns, candidates.commercial),
            (&mut plan.industrial.spawns, candidates.industrial),
        ] {
            spawns.extend(candidates.into_iter().map(|candidate| candidate.action));
        }
        retain_setup_store_spawns(
            &core.allocator,
            &core.zoning,
            core.demand.runtime_catalog(),
            residents,
            &mut plan.commercial.spawns,
        );
        let placed = match land {
            CityLand::Cells => {
                let execution = core.allocator.execute_demand_building_actions(
                    &plan,
                    &mut core.zoning,
                    &mut core.agents,
                    &mut core.households,
                    &mut core.logistics,
                    &mut core.treasury.balance,
                    &core.region_graph,
                    &core.transit_network,
                    &core.heightmap,
                    core.demand.runtime_catalog(),
                    core.demand.runtime_tuning(),
                    &mut (),
                );
                execution.residential.spawn_executed
                    + execution.commercial.spawn_executed
                    + execution.industrial.spawn_executed
            }
            CityLand::Parcels => place_on_parcels(core, &plan),
        };
        core.publish_pending_building_site_changes();
        if placed == 0 {
            break;
        }
    }
    core.allocator.complete_all_construction();
    core.publish_parking_sites();
}

// Places a pass's spawns one by one through the parcel book, residential, commercial and
// industrial in plan order; returns how many stood. `O(spawns)` placements.
fn place_on_parcels(core: &mut SimCore, plan: &DemandBuildingActionPlan) -> usize {
    let mut placed = 0;
    for (zone, spawns) in [
        (ZoneType::Residential, &plan.residential.spawns),
        (ZoneType::Commercial, &plan.commercial.spawns),
        (ZoneType::Industrial, &plan.industrial.spawns),
    ] {
        for action in spawns {
            let execution = core.allocator.execute_single_demand_spawn_action(
                zone,
                action,
                None,
                Some(&mut core.parcels),
                &mut core.zoning,
                &core.region_graph,
                &core.transit_network.lane_system,
                &core.transit_network.roadbed,
                &core.heightmap,
                core.demand.runtime_catalog(),
                core.demand.runtime_tuning(),
            );
            placed += execution.residential.spawn_executed
                + execution.commercial.spawn_executed
                + execution.industrial.spawn_executed;
        }
    }
    placed
}

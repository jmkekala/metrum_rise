// SPDX-License-Identifier: GPL-3.0-or-later

//! SQLite save/load bridge methods for the Godot simulation node.

use crate::debug_log;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::SimEvent;
use crate::nodes::sim::core::service_rounds::SavedRounds;
use crate::simulation::core::time::TimeSystem;
use crate::simulation::core::timing_wheel::{TimedEvent, TimingWheel};
use crate::simulation::save::{
    LoadedSimulation, SaveGameView, SavedCameraState, SavedScheduler, load_from_sqlite,
    save_to_sqlite,
};
use crate::simulation::vegetation::VegetationGenerator;
use chrono::Utc;
use std::path::PathBuf;

impl SimCore {
    /// Saves the game: during a routing hold (`docs/roads.md` D7) it first installs the
    /// pending hierarchy, waiting for it, and ends the hold, so the saved caches and their
    /// current flags are those of the adopted network and the saved game continues frame for
    /// frame like the game loaded from it. Held frames advance nothing, so ending them early
    /// changes no outcome, and nothing about the hold is saved.
    pub(crate) fn save_game_settled(
        &mut self,
        path: &str,
        camera: Option<SavedCameraState>,
    ) -> Result<(), String> {
        self.save_game_settled_at(path, camera, Utc::now().timestamp())
    }

    /// [`Self::save_game_settled`] with the header's save time given (Unix seconds), the one
    /// value a save takes from outside the city: the same city then saves the same bytes, as
    /// fixture recorders and the save determinism tests need.
    pub(crate) fn save_game_settled_at(
        &mut self,
        path: &str,
        camera: Option<SavedCameraState>,
        saved_at_unix: i64,
    ) -> Result<(), String> {
        self.adopt_book_and_seal_take();
        self.precompute_road_mesh_data();
        self.publish_road_tool_view();
        self.publish_pending_building_site_changes();
        self.transit_network.settle_cch();
        self.publish_deferred_parking_frontages();
        self.complete_parking_economy_publication();
        self.settle_displaced_cars();
        self.clear_every_left_dock_holder();
        // Arrivals (`PERF-40`) and streets (`CIV-10`) that an edit noted since the last frame, as
        // that frame's start would.
        self.schedule_trip_arrivals();
        self.serve_new_streets();
        self.save_game_at(path, camera, saved_at_unix)
    }

    /// Saves the current simulation state into a single-file SQLite snapshot. No routing
    /// rebuild may wait to be installed; [`Self::save_game_settled`] installs it first.
    pub(crate) fn save_game_internal(
        &self,
        path: &str,
        camera: Option<SavedCameraState>,
    ) -> Result<(), String> {
        self.save_game_at(path, camera, Utc::now().timestamp())
    }

    fn save_game_at(
        &self,
        path: &str,
        camera: Option<SavedCameraState>,
        saved_at_unix: i64,
    ) -> Result<(), String> {
        // The parcel book is saved state (`docs/parcels.md` section 19.6): a road commit's job
        // must have given it back, and the removals the allocator noted must have released their
        // built parcels; `save_game_settled` adopts both first. A gesture in progress is no
        // state: its preview is not in the raster until it commits.
        if self.parcels.in_job() || !self.allocator.released_parcels.is_empty() {
            return Err(
                "the parcel book is not adopted: a save adopts it first (save_game_settled)".into(),
            );
        }
        debug_assert!(
            !self.transit_network.cch_result_pending(),
            "a save during a routing hold installs the rebuild first (save_game_settled)"
        );
        debug_assert!(
            self.agents.trip_arrivals.is_empty(),
            "a save schedules the trip arrivals noted outside a frame first (save_game_settled)"
        );
        debug_assert!(
            !self.parking.frontages_deferred(),
            "a save publishes a commit's parking first (save_game_settled)"
        );
        debug_assert!(
            !self.agents.displaced_cars_wait(&self.parking),
            "a save settles the cars an edit displaced first (save_game_settled)"
        );
        let path = PathBuf::from(path);
        let events = self.aligned_events();
        let garbage = self.saved_garbage();
        let services = self.saved_services()?;
        save_to_sqlite(
            &path,
            SaveGameView {
                camera,
                saved_at_unix,
                config: &self.config,
                vegetation: &self.vegetation.config,
                vegetation_edits: &self.vegetation_edits,
                time: &self.time,
                weather: &self.weather,
                garbage: &garbage,
                services: &services,
                terrain: &self.heightmap,
                water: &self.watermap,
                resource_deposits: &self.resource_deposits,
                biome_map: &self.biome_map,
                graph: &self.region_graph,
                parcels: &self.parcels,
                pollution: &self.pollution,
                noise: &self.noise,
                demand: &self.demand,
                pending_demand_spawns: &self.pending_demand_spawns,
                scheduler: SavedScheduler {
                    next_slot: events.next_slot(),
                    next_event_seq: events.next_seq(),
                    next_spawn_id: self.next_spawn_id,
                    logistics_hour_ticks: self.logistics.hour_ticks,
                    logistics_next_shipment_id: self.logistics.next_shipment_id,
                    freight_departures: self.logistics.departure_minutes.clone(),
                    agent_settlement_days: self.agents.settlement_days,
                    // Edge positions as they are: a save keeps edge ids (`SAVE-11`).
                    road_upkeep: (
                        self.road_upkeep.front_m,
                        self.road_upkeep.back_mm,
                        self.road_upkeep.sweep_edges,
                        self.road_upkeep.next_edge,
                        self.road_upkeep.measured,
                    ),
                    environment: self.environment_sweep,
                    freight_route_validity: self
                        .logistics
                        .route_cache_validity(&self.allocator, &self.transit_network),
                    demand_snapshot: self.demand.saved_snapshot_sweep(),
                    events: events
                        .pending()
                        .into_iter()
                        .map(|timed| {
                            let (kind, a) = timed.event.to_saved();
                            (timed.slot, timed.seq, kind, a)
                        })
                        .collect(),
                },
                allocator: &self.allocator,
                households: &self.households,
                logistics: &self.logistics,
                resource_extraction: &self.resource_extraction,
                agriculture: &self.agriculture,
                agents: &self.agents,
                parking: &self.parking,
                network: &self.transit_network,
                treasury: &self.treasury,
                service_policy: &self.service_policy,
                fiscal_policy: &self.fiscal_policy,
                budget_history: &self.budget_history,
            },
        )
        .map_err(|err| err.to_string())
    }

    /// Loads a full simulation snapshot from a SQLite save file and replaces the live world.
    pub(crate) fn load_game_internal(
        &mut self,
        path: &str,
    ) -> Result<Option<SavedCameraState>, String> {
        // The load's index, routing and economy rebuilds are parallel; Godot's main thread and
        // tests run them in the shared pool (CODE-17).
        crate::thread_pools::install(|| self.load_game_in_pool(path))
    }

    fn load_game_in_pool(&mut self, path: &str) -> Result<Option<SavedCameraState>, String> {
        let mut loaded = load_from_sqlite(&PathBuf::from(path), &self.allocator.registry)
            .map_err(|err| err.to_string())?;
        let events = restore_events(&loaded.scheduler, &loaded.time)?;
        let services = SavedRounds::read(&loaded.services)?;
        // Vacancy capacity and admission eligibility require the live asset registry; the saved
        // vacancy order is restored over that rebuild (`SIM-02`).
        std::mem::swap(&mut loaded.allocator.registry, &mut self.allocator.registry);
        loaded.allocator.rebuild_zone_index();
        loaded
            .allocator
            .restore_vacancy_order(&loaded.vacancy_order);
        let stale_index = loaded.vacancy_order.stale;
        let camera = loaded.camera;
        self.apply_loaded_simulation(loaded, events);
        self.adopt_loaded_services(services);
        // Loading itself reads the index, which rebuilds a stale one; it stays stale for the
        // saved game's next reader.
        if stale_index {
            self.allocator.dirty_index = true;
        }
        Ok(camera)
    }

    fn apply_loaded_simulation(&mut self, loaded: LoadedSimulation, events: TimingWheel<SimEvent>) {
        self.config = loaded.config;
        self.vegetation = VegetationGenerator::resolve(loaded.vegetation, &self.config);
        self.vegetation_edits = loaded.vegetation_edits;
        self.time = loaded.time;
        self.weather = loaded.weather;
        self.world_epoch = self.world_epoch.wrapping_add(1);
        self.heightmap = loaded.terrain;
        self.watermap = loaded.water;
        self.resource_deposits = loaded.resource_deposits;
        // A save holds the resolved map, not the world definition's layer it came from.
        self.authored_biomes =
            crate::simulation::biome::AuthoredBiomes::from_world_config(&self.config);
        self.replace_biome_map(loaded.biome_map);
        self.region_graph = loaded.graph;
        self.parking = loaded.parking;
        self.transit_network = loaded.transit_network;
        self.zone_profiles = loaded.zone_profiles;
        // The parcel book of the loaded world, its block store made from nothing on the loaded
        // roads with the saved paint and built parcels in it (`docs/parcels.md` section 19.3);
        // the replaced book drops a running job with it. Its free parcels are cut below, once
        // the buildings' land is told.
        self.parcels = loaded.parcels;
        self.pollution = loaded.pollution;
        self.noise = loaded.noise;
        self.demand = loaded.demand;
        self.pending_demand_spawns = loaded.pending_demand_spawns;
        self.next_spawn_id = loaded.scheduler.next_spawn_id;
        self.events = events;
        // The loaded allocator holds the live asset registry and its restored indices.
        self.allocator = loaded.allocator;
        self.allocator.now_slot = self.time.absolute_slot();
        // Transforms and entrances were restored before agent lane references.
        self.allocator
            .rebuild_building_site_clients(self.config.zone_cell_m);
        // Every building's land told to the loaded book (taken land; none is cut while no block
        // is), then every painted block cut once, before anything reads the free parcels
        // (`docs/parcels.md` section 19.3, "a load"): an explicit rebuild, not the next
        // adoption's.
        (self.allocator).tell_book(&mut self.parcels, self.config.zone_cell_m);
        self.parcels.cut_loaded();
        self.households = loaded.households;
        // The graves each yard holds are the asset's, not saved (`ECON-74`).
        self.households.graveyards.refresh(&self.allocator);
        self.households.hospitals.refresh(&self.allocator);
        self.logistics = loaded.logistics;
        self.logistics.hour_ticks = loaded.scheduler.logistics_hour_ticks;
        // The freight route cache is as valid as the saved game's (`SAVE-08`), before the job
        // funding and planning refreshes below read it; the graph, lanes and buildings are
        // loaded, so the topology revisions are final.
        self.logistics.restore_route_cache_validity(
            loaded.scheduler.freight_route_validity,
            &self.allocator,
            &self.transit_network,
        );
        self.logistics.departure_minutes = loaded.scheduler.freight_departures.clone();
        // The saved supplier index labels components as the loaded graph does (`SIM-02-I`).
        self.logistics
            .adopt_loaded_topology(&self.transit_network, &self.region_graph);
        // So does the household destination index (`SIM-02-J`).
        self.households
            .adopt_loaded_topology(&self.transit_network, &self.region_graph);
        self.resource_extraction = loaded.resource_extraction;
        self.agriculture = loaded.agriculture;
        self.rebuild_felled_ground();
        self.agents = loaded.agents;
        self.agents.settlement_days = loaded.scheduler.agent_settlement_days;
        let (front_m, back_mm, sweep_edges, next_edge, measured) = loaded.scheduler.road_upkeep;
        self.road_upkeep = super::core::RoadUpkeepRoll {
            front_m,
            back_mm,
            sweep_edges,
            next_edge,
            measured,
        };
        self.environment_sweep = loaded.scheduler.environment;
        self.agents.rebuild_arrival_carriers();
        self.households.recount_pending_schooling(&self.agents);
        // So are the visits that ran their hour on the way: from the loaded agents, households
        // and events (`PERF-40`).
        self.rebuild_overdue_visits();
        self.treasury = loaded.treasury;
        self.service_policy = loaded.service_policy;
        self.fiscal_policy = loaded.fiscal_policy;
        self.apply_service_funding_staffing_policy();
        self.refresh_loaded_job_funding();
        self.refresh_demand_construction_queue(self.time.day_index, self.time.minute_of_day);
        self.refresh_loaded_demand_state_and_log();
        self.budget_history = loaded.budget_history;
        self.debug_household_admissions_since_daily = 0;
        self.time.speed_multiplier = 0.0;
        self.transit_network.flow_fields.mark_all_dirty();
        self.clear_world_transient_state();
        self.adopt_loaded_garbage(loaded.garbage);
        self.heightmap.mark_all_render_patches_dirty();
        // A load is a world-scale road change: the reset below takes every road, not the
        // first road edit after it.
        self.subsume_world_scale_road_changes();
        // Ramps are derived, never saved (`TERRAIN-78`): every site's against the loaded roads,
        // before the reset below rebuilds the graded query index from the sites.
        self.allocator
            .resolve_all_site_ramps(&self.transit_network.roadbed);
        // So are the shops' and factories' yards (round YD2), on the ground of those ramps,
        // the loaded roads and terrain, read through the gather reference (the query index is
        // rebuilt below, from the sites with their yards).
        self.resolve_all_yards();
        // And whether a site lies on a gravel road (`RENDER-107`).
        self.allocator.lay_all_sites(&self.region_graph);
        self.resolve_all_site_outlines();
        self.terrain_dirty = true;
        self.water_dirty = true;
        self.mark_network_render_dirty();
        // The reset's every-yard mark is the load's own, resolved above.
        self.allocator.yards_all_pending = false;
        self.held_yard_marks.clear();
        // Loading advances the render-facing road generation after the persisted
        // surface was rebuilt. Stamp a matching mesh generation before water payload workers
        // consume the refreshed snapshot.
        self.precompute_road_mesh_data();
        // The census input copy's pending row changes replace those the reconstruction above
        // recorded (`SIM-02-I`).
        self.households
            .census_inputs
            .finish_load(&mut self.allocator);
        // A census current at the save is recomputed whole from the loaded copy (`SIM-02-I`).
        self.households.complete_loaded_census(
            &self.allocator,
            &self.transit_network,
            &self.region_graph,
        );
        // The flow fields and the movement scratch the first frame would build.
        self.prepare_loaded_pathing();
        // And what the first planning slot would prepare on the live books (`SIM-02-K`). The
        // saved owner slots of free land are not synced here: the running game syncs them at its
        // next planning preparation, not at the save (`supply/parcel_owners.rs`).
        self.demand.hold_parcel_owners(true);
        self.warm_loaded_planning();
        self.demand.hold_parcel_owners(false);
        // What the player reads of yesterday's schooling is counted, not saved (`ECON-78`).
        self.demand.count_loaded_labour(&self.allocator, &self.households, &self.fiscal_policy);
        self.count_cut_off_jobs();
        self.households.open_loaded_schooling_day(
            self.time.day_index,
            &self.agents,
            &self.allocator,
            self.demand.runtime_catalog(),
            self.demand.labour_by_schooling,
        );
        // And the first agent tick's scrub and lane buckets.
        self.agents.parking_retries.reserve(self.agents.len());
        self.prepare_loaded_parking_routes();
        // The kerb blockers are derived and unsaved like the catchments (`PARK-15`).
        self.rebuild_loaded_kerb_blockers();
        // Docks are saved; their access and gates are derived (`PARK-19`).
        self.restore_loaded_docks();
        let buildings: Vec<_> = (0..self.allocator.buildings.len()).collect();
        self.parking.refresh_retired_access(&self.transit_network, &self.region_graph);
        // Catchments are derived and unsaved: rebuilding them is not new supply, so no
        // waiting car wakes, as none did in the uninterrupted game.
        self.publish_parking_catchments(&buildings);
        self.complete_parking_economy_publication();
        // The job board's route targets, where the published catchments let cars arrive
        // (`PERF-47`): all here, so no slot after the load has to search them.
        self.prepare_job_targets(usize::MAX);
        self.agents
            .prepare_loaded_tick(&self.allocator, &self.transit_network);
        // And the stranded walkers' set and report, from their saved bits (`ROAD-74`).
        self.agents
            .rebuild_stranded_walkers();
        // The fences of industrial plots are render data, not saved: every one planned again
        // from the loaded plots at the next publication (`PARCEL-13` round P13v); a row house's
        // hedge of a save made before goes (round P13w).
        self.lot_fences.clear();
        let edits = &self.vegetation_edits;
        self.allocator
            .queue_loaded_borders(|key| edits.yard_record(key)[0].is_some_and(|laid| !laid.is_empty()));
    }

    fn refresh_loaded_demand_state_and_log(&mut self) {
        self.demand
            .set_admission_candidate_hour(self.time.day_index, self.time.minute_of_day);
        // The household diagnostics are the saved ones, as the saved game showed them; a
        // recount here would differ from the uninterrupted game's (`SIM-02-K`).
        if !crate::debug::Channel::Spawn.enabled() {
            return;
        }
        let admission = self.demand.last_admission_debug_summary();
        debug_log!(
            "spawn",
            "load growth diagnostics: admit={} service_funding=electricity:{:.2} buildings={} households={} vacant_slots={} open_jobs={} move_in_jobs={} incoming_need={:.2}",
            self.demand.households_to_admit_today,
            self.service_policy.electricity_funding,
            self.allocator.buildings.len(),
            self.households
                .households
                .iter()
                .filter(|household| household.member_count > 0)
                .count(),
            admission.vacant_household_slots,
            admission.open_job_slots,
            admission.move_in_job_slots,
            admission.incoming_household_need,
        );
    }
}

// The saved wheel resumes at the slot after the saved clock: a game saves between frames, with
// the slot in progress already processed.
fn restore_events(
    scheduler: &SavedScheduler,
    time: &TimeSystem,
) -> Result<TimingWheel<SimEvent>, String> {
    if scheduler.next_slot != time.absolute_slot() + 1 {
        return Err("saved timing wheel does not match the saved clock".into());
    }
    let events = scheduler
        .events
        .iter()
        .map(|&(slot, seq, kind, a)| {
            SimEvent::from_saved(kind, a)
                .map(|event| TimedEvent { slot, seq, event })
                .ok_or_else(|| format!("unknown timed event kind {kind}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    TimingWheel::restore(scheduler.next_slot, scheduler.next_event_seq, events)
}

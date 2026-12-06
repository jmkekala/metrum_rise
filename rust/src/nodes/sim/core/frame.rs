// SPDX-License-Identifier: GPL-3.0-or-later

//! One fixed simulation frame: pathing refresh, agent movement and the authored-minute cadence.
//!
//! The sim thread calls [`SimCore::step_frame`] once per ~60 Hz tick while holding the core
//! lock; headless scenarios call it in a loop. Command handling, cell-chunk preparation and
//! render snapshots stay with the caller.

use std::sync::atomic::Ordering;
use std::time::Instant;

use super::state::SimCore;
use crate::debug::CrashSimSnapshot;
use crate::simulation::economy::agents::tick::TripQueryScratch;
use godot::prelude::godot_error;

/// Real seconds per sim-thread frame (~60 Hz); agents move this times the speed multiplier.
pub(crate) const FRAME_DT_S: f64 = 1.0 / 60.0;

/// Read-only boundaries used by the headless economy report. The live path uses `()`;
/// monomorphization removes its empty callbacks, without storing telemetry in `SimCore`.
pub(super) trait EconomyObserver {
    fn buildings_changed(&mut self, _core: &SimCore) {}
    fn hourly_economy(&mut self, _core: &SimCore) {}
    fn freight_delivered(
        &mut self,
        _shipment: &crate::simulation::economy::logistics::Shipment,
        _allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    ) {
    }
    /// A worker's wage paid at its daily phase (`SIM-02-G`).
    fn wage_paid(
        &mut self,
        _core: &SimCore,
        _payment: crate::simulation::economy::households::WagePayment,
    ) {
    }
    /// A building is about to settle its 24-hour window at its daily phase.
    fn building_day_opened(&mut self, _core: &SimCore, _building_idx: usize) {}
    /// A building settled its 24-hour window; its accumulators still hold the window.
    fn building_day_closed(&mut self, _core: &SimCore, _building_idx: usize) {}
    /// A household settled its 24-hour window; its ledger still holds the window.
    fn household_day_closed(&mut self, _core: &SimCore, _household_id: usize) {}
    /// The calendar close: the city's day totals are the last day's.
    fn day_closed(&mut self, _core: &SimCore) {}
}

impl EconomyObserver for () {}

/// Runs one named simulation phase, flushing crash diagnostics before re-raising a panic.
pub(super) fn run_sim_phase<T>(phase: &str, run: impl FnOnce() -> T) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(value) => value,
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("(non-string payload)");
            godot_error!("[sim] {} panicked: {}", phase, message);
            crate::debug::flush_crash_diagnostics(phase);
            std::panic::resume_unwind(payload);
        }
    }
}

pub(super) fn crash_summary_from_core(core: &SimCore) -> CrashSimSnapshot {
    CrashSimSnapshot {
        day_index: core.time.day_index,
        minute_of_day: core.time.minute_of_day,
        speed_multiplier: core.time.speed_multiplier,
        agent_count: core.agents.len(),
        pathfind_count: core.agents.pathfind_count.load(Ordering::Relaxed),
        building_count: core.allocator.buildings.len(),
        household_count: core.households.households.len(),
        road_node_count: core.region_graph.node_count(),
        road_edge_count: core.region_graph.edge_count(),
        road_generation: core.road_tool_surface_generation,
        pending_demand_spawns: core.pending_demand_spawns.len(),
        last_agent_tick_us: core.last_agent_tick_us,
        last_tick_duration_ms: core.last_tick_duration,
        terrain_dirty: core.terrain_dirty,
        water_dirty: core.water_dirty,
        network_dirty: core.network_dirty,
    }
}

pub(super) fn record_crash_phase_for_core(core: &SimCore, phase: &'static str) {
    if crate::debug::is_crash_diagnostics_enabled() {
        crate::debug::record_crash_phase(phase, crash_summary_from_core(core));
    }
}

/// Wall-clock cost and cadence counters of one [`SimCore::step_frame`] call.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FrameStepReport {
    /// CCH and flow-field refresh.
    pub(crate) pathing_ms: f64,
    /// Agent movement tick.
    pub(crate) agent_ms: f64,
    /// Clock advance plus every authored-minute step it released.
    pub(crate) minute_ms: f64,
    /// Queued demand spawns, part of `minute_ms`.
    pub(crate) pending_spawn_ms: f64,
    /// Operational-hour economy steps, part of `minute_ms`.
    pub(crate) hourly_ms: f64,
    /// Daily settlement steps, part of `minute_ms`.
    pub(crate) daily_ms: f64,
    /// Gridlock checks (`TRAFFIC-14`), part of `minute_ms`.
    pub(crate) gridlock_ms: f64,
    /// Congestion routing snapshots and adoptions (`TRAFFIC-17`), part of `minute_ms`.
    pub(crate) congestion_ms: f64,
    /// Wall-clock milliseconds the frame waited, outside the pools, for a congestion
    /// customization it adopts (`TRAFFIC-17`); zero when none was late.
    pub(crate) congestion_wait_ms: f64,
    /// Authored minutes the clock crossed.
    pub(crate) elapsed_minutes: u16,
    /// Queued demand spawns placed.
    pub(crate) pending_spawns_executed: usize,
    /// Operational hours simulated.
    pub(crate) hourly_ticks: usize,
    /// Daily settlements simulated.
    pub(crate) daily_ticks: usize,
    /// Whether the frame held for a pending routing rebuild and ran nothing (`ROAD-68-G`).
    pub(crate) routing_held: bool,
    /// Wall-clock milliseconds the adoption frame spent installing the rebuilt hierarchy,
    /// waiting for it when late; zero in every other frame.
    pub(crate) adoption_ms: f64,
    /// Wall-clock milliseconds the frame waited for a commit's deferred cell-lot plan
    /// (`ROAD-68-G` part 7); zero in every frame that adopted none.
    pub(crate) lots_wait_ms: f64,
    /// The frame's adoption of a deferred cell-lot plan, if any, and of the parcel book's job.
    pub(crate) lots: super::lot_adoption::CellLotAdoption,
    /// Wall-clock milliseconds the frame waited, outside the pools, for the parcel book's job
    /// (`PARCEL-06` round W1); zero in every frame that adopted none.
    pub(crate) parcels_wait_ms: f64,
}

impl SimCore {
    /// Marks the flow fields of the zones whose buildings the allocator placed, completed,
    /// changed or removed since the last call, so the next rebuild sees them: a loaded game
    /// rebuilds every field, and the running game must route on the same fields. O(zones).
    pub(crate) fn mark_changed_zone_flow_fields(&mut self) {
        use crate::simulation::buildings::allocator::BASELINE_PRIVATE_ZONES;
        for (zone_idx, zone) in BASELINE_PRIVATE_ZONES.iter().enumerate() {
            if std::mem::take(&mut self.allocator.dirty_zones[zone_idx]) {
                self.transit_network.flow_fields.mark_zone_dirty(*zone);
            }
        }
    }

    // The frame's flow-field drain reads the zone index and the entrance cache, so like every
    // reader of the index it rebuilds a stale one first (`SIM-02-I`). The index is rebuilt at
    // every frame that starts with it stale, whether or not a field is marked: the flow-field
    // marks are not saved (a load marks every field), while the stale flag is, so a game
    // loaded from a save between frames rebuilds the index at the same frame as the game it
    // was saved from, from the same buildings, and its vacancy order and admission order
    // continue identically. A stale entrance cache is rebuilt too; it has no order to keep.
    // O(B) when stale, O(1) otherwise.
    fn repair_flow_field_sources(&mut self) {
        if self.allocator.vacancy_index_stale() {
            self.allocator.rebuild_zone_index();
        }
        let allocator = &mut self.allocator;
        if allocator.entrances_dirty || allocator.entrances.len() != allocator.buildings.len() {
            allocator.rebuild_entrance_cache(&self.region_graph, &self.transit_network.lane_system);
        }
    }

    /// Rebuilds the routing hierarchy off the edit's critical path from an immutable copy of
    /// the live graph and adopts it after [`CCH_ADOPTION_FRAMES`] frames (`docs/roads.md` D7).
    /// For editor paths without a road-tool snapshot to share; O(graph) for the copy, which it
    /// returns so the road tool's view can share it (`ROAD-68-E`).
    ///
    /// [`CCH_ADOPTION_FRAMES`]: crate::simulation::network::cch_adoption::CCH_ADOPTION_FRAMES
    pub(crate) fn schedule_cch_rebuild_of_live_graph(
        &mut self,
    ) -> std::sync::Arc<crate::simulation::network::graph::RegionGraph> {
        let graph = std::sync::Arc::new(self.region_graph.clone());
        self.transit_network
            .schedule_cch_rebuild(std::sync::Arc::clone(&graph));
        graph
    }

    /// Builds at load what the first frame would otherwise build (`SIM-02-K`): the routing
    /// hierarchy if dirty, the flow fields loading marked dirty, and the route scratch of the
    /// movement pass, the slots' trips and the job search with its network-leg storage for
    /// that network, and admission's border arrival costs. Each is a function of the loaded
    /// network, buildings and entrances, so the first frame (and the first admission batch)
    /// finds them current and has nothing left to build. The fields wait for the first frame
    /// when the zone index or entrance cache is stale here.
    pub(crate) fn prepare_loaded_pathing(&mut self) {
        self.transit_network
            .rebuild_pathing_if_dirty(&mut self.region_graph);
        self.allocator
            .prepare_border_arrival_costs(&self.transit_network, &self.region_graph);
        let allocator = &self.allocator;
        if !allocator.vacancy_index_stale()
            && !allocator.entrances_dirty
            && allocator.entrances.len() == allocator.buildings.len()
        {
            self.mark_changed_zone_flow_fields();
            let revision = self.transit_network.flow_graph_revision();
            let alloc = &self.allocator;
            let graph = &self.region_graph;
            self.transit_network.flow_fields.rebuild_dirty(
                graph,
                revision,
                |zone, mode_flags, sources| {
                    alloc.collect_sources_for_zone(zone, graph, mode_flags, sources)
                },
            );
        }
        self.agents
            .prepare_movement_scratch(&self.transit_network, &self.region_graph);
        self.slot_route_scratch
            .prepare_routes(&self.transit_network, &self.region_graph);
        self.households
            .prepare_job_search_scratch(&self.transit_network, &self.region_graph);
        // The slots' parallel plans run on each worker's own scratch: unprepared, the first plan
        // to land on a worker costs its slot about 3 ms at 30k (`PARK-02`).
        let (network, graph) = (&self.transit_network, &self.region_graph);
        crate::thread_pools::install(|| {
            rayon::broadcast(|_| TripQueryScratch::prepare_thread(network, graph));
        });
    }

    /// Advances the simulation by one frame of `frame_dt_s` real seconds at the current speed.
    ///
    /// A paused clock (`speed_multiplier <= 0`) leaves all state untouched. Otherwise agents move
    /// `frame_dt_s × speed` seconds and every slot the clock crosses runs its due systems in
    /// order ([`SimCore::step_slot`]). Results depend only on the core state and `frame_dt_s`.
    pub(crate) fn step_frame(&mut self, frame_dt_s: f64) -> FrameStepReport {
        self.step_frame_observed(frame_dt_s, &mut ())
    }

    pub(super) fn step_frame_observed(
        &mut self,
        frame_dt_s: f64,
        observer: &mut (impl EconomyObserver + Send),
    ) -> FrameStepReport {
        // D7 (`ROAD-68-G`): a late routing rebuild blocks the adoption frame here, before the
        // frame enters the pool, so no pool worker waits for it (`pure_job`).
        // `ROAD-68-G` part 7: the frame after a commit adopts its deferred cell lots first, a
        // late plan waited for here too; the frame is the routing hold's, which advances nothing.
        // The parcel book's job is waited for the same way and adopted with the lots
        // (`PARCEL-06` round W1).
        let parcels_start = Instant::now();
        if let Some(completion) = self.parcel_book_completion() {
            completion.wait();
        }
        let parcels_wait_ms = parcels_start.elapsed().as_secs_f64() * 1000.0;
        let lots_start = Instant::now();
        if let Some(completion) = self.cell_lot_completion() {
            completion.wait();
        }
        let lots_wait_ms = lots_start.elapsed().as_secs_f64() * 1000.0;
        let lots = self.adopt_pending_cell_lots();
        // A road edit's taken buildings are sealed as the edit left the city (`PARCEL-10`).
        self.close_road_take();
        // `TRAFFIC-17`: a congestion customization this frame's slots adopt is finished here,
        // outside the pools, from a copy of the clock advanced as the frame will advance it.
        let congestion_start = Instant::now();
        let mut clock = self.time.clone();
        let frame_end_slot = clock.process_delta(frame_dt_s).end_slot;
        if let Some(completion) = self
            .transit_network
            .congestion_adoption_completion(frame_end_slot)
        {
            completion.wait();
        }
        let congestion_wait_ms = congestion_start.elapsed().as_secs_f64() * 1000.0;
        let adoption_start = Instant::now();
        if let Some(completion) = self.transit_network.cch_adoption_completion() {
            completion.wait();
        }
        // The sim thread, tests and benchmarks all step in the shared pool (CODE-17).
        let mut report = crate::thread_pools::install(|| {
            self.step_frame_in_pool(frame_dt_s, observer, adoption_start)
        });
        report.congestion_wait_ms = congestion_wait_ms;
        if lots.adopted {
            report.lots_wait_ms = lots_wait_ms;
        }
        if lots.parcels.adopted {
            report.parcels_wait_ms = parcels_wait_ms;
        }
        report.lots = lots;
        report
    }

    fn step_frame_in_pool(
        &mut self,
        frame_dt_s: f64,
        observer: &mut impl EconomyObserver,
        adoption_start: Instant,
    ) -> FrameStepReport {
        let mut report = FrameStepReport::default();
        // Trip arrivals noted outside a frame (an edit, an undo) are checked from the next slot
        // (`PERF-40`), before anything else of the frame schedules an event, as a settled save
        // schedules them.
        self.schedule_trip_arrivals();
        // A commit's parking first: it needs the entrances the adoption above updated, and the
        // hold leaves nothing else for this frame to do.
        self.publish_deferred_parking_frontages();
        // Sites placed by tools since the last frame; demand places its own during slots.
        self.schedule_construction_completions();
        // D7 (`ROAD-68-G`): until a routing rebuild is adopted every phase of the frame would
        // read routing (flow fields, agent planning, timed trips and the slots), so none runs
        // and the clock holds. Paused frames count, so a paused game adopts on time; the
        // adoption frame installs the rebuild its caller finished.
        let adopting = self.transit_network.cch_adoption_pending();
        if self.transit_network.hold_frame_for_cch() {
            report.routing_held = true;
            return report;
        }
        if adopting {
            report.adoption_ms = adoption_start.elapsed().as_secs_f64() * 1000.0;
        }
        self.complete_parking_economy_publication();
        let speed = self.time.speed_multiplier;
        if speed <= 0.0 {
            return report;
        }

        // Rebuild CCH if dirty, then rebuild any dirty flow fields, the zones whose buildings
        // changed since the last frame among them.
        let pathing_start = Instant::now();
        record_crash_phase_for_core(self, "lane surface sync");
        self.transit_network
            .sync_new_lane_heights(&self.region_graph);
        record_crash_phase_for_core(self, "pathing rebuild");
        self.transit_network
            .rebuild_pathing_if_dirty(&mut self.region_graph);
        // A hierarchy installed since the last running frame gets its congestion metric from
        // the lanes' current delays (`TRAFFIC-17`); O(1) otherwise.
        self.transit_network.refresh_congestion(&self.region_graph);
        self.repair_flow_field_sources();
        self.mark_changed_zone_flow_fields();
        {
            let revision = self.transit_network.flow_graph_revision();
            let alloc = &self.allocator;
            let graph = &self.region_graph;
            self.transit_network.flow_fields.rebuild_dirty(
                graph,
                revision,
                |zone, mode_flags, sources| {
                    alloc.collect_sources_for_zone(zone, graph, mode_flags, sources)
                },
            );
        }
        report.pathing_ms = pathing_start.elapsed().as_secs_f64() * 1000.0;

        let dt = (frame_dt_s * speed as f64) as f32;
        let t_agent = Instant::now();
        record_crash_phase_for_core(self, "agent tick");
        run_sim_phase("agent tick", || {
            self.publish_parking_households();
            self.publish_parking_custody();
            self.agents.tick_with_parking(
                &self.allocator,
                &mut self.transit_network,
                &mut self.region_graph,
                dt,
                &self.time,
                &mut self.parking,
            );
            self.schedule_parking_retries();
            self.agents.remove_completed_parking_deliveries();
            self.settle_parked_arrivals();
            self.schedule_trip_arrivals();
            self.schedule_stored_parking_arrivals();
        });
        self.last_agent_tick_us = t_agent.elapsed().as_micros() as u64;
        report.agent_ms = self.last_agent_tick_us as f64 / 1000.0;

        let minute_start = Instant::now();
        record_crash_phase_for_core(self, "time advance");
        self.align_events_to_clock();
        let time_advance = self.time.process_delta(frame_dt_s);
        self.weather
            .advance_scheduled(frame_dt_s * speed as f64, self.time.seconds_per_day / 24.0);
        self.weather
            .advance_wind(frame_dt_s * f64::from(speed.min(1.0)));
        report.elapsed_minutes = time_advance.elapsed_minutes;
        // The slots' serial trip pricing and planning use one owned route scratch, whichever
        // pool worker runs this frame: each worker's own scratch cost about 8 ms at 100k to
        // prepare the first time it ran a slot (`SIM-02-K`). Scratch never changes a result.
        let mut route_scratch = std::mem::take(&mut self.slot_route_scratch);
        self.frame_end_slot = time_advance.end_slot;
        TripQueryScratch::with_owned(&mut route_scratch, || {
            for slot in time_advance.crossed_slots() {
                self.step_slot(slot, &mut report, observer);
            }
        });
        // And those the slots noted (a removal's drop-off stopped where it was), so no note waits
        // past the frame for a save to miss.
        self.schedule_trip_arrivals();
        self.frame_end_slot = u64::MAX;
        self.slot_route_scratch = route_scratch;
        report.minute_ms = minute_start.elapsed().as_secs_f64() * 1000.0;
        report
    }
}

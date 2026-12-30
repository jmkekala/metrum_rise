// SPDX-License-Identifier: GPL-3.0-or-later

//! Which agents the ordered parking phase visits, found at events rather than by a scan.
//!
//! The phase in `parking.rs` acts on an agent when, with no retry pending, one of these holds:
//! the agent is `ready` (`replan_needed` is only ever set with it); it is on its way out of a
//! building (`phase` `None`, departure due); it walks to a door and is inside; or it drives with
//! the bay it left still held. Each of these has its source here, and test builds check after
//! every tick that no agent in such a state was missed (`audit_parking_candidates`).
//!
//! - **Movement.** An agent's step ends in [`MovementSlices::note_parking_step`], which reads
//!   the row the step has just used, so a site that sets `ready` needs no push of its own. An
//!   agent frozen by `ready` is noted instead of stepped. Notes go into the running shard's
//!   [`TripQueryScratch`] list, and the shards are merged and sorted before the phase walks them.
//! - **Timing wheel.** A retry that comes due is a wake for the next commit.
//! - **Custody.** `ParkingSystem` reports lost reservations; those agents stay on `watch` until
//!   they recover or leave the car. Cars it reports as changed get `has_car` rewritten for the
//!   agents holding them, at the point the old pass rewrote it: just before the tick.
//! - **Rows written outside these events** (load, undo): `rebuild` runs one O(agents) pass.
//!
//! Per tick O(C log C + W) for C candidates and W watched agents, and no pass over the
//! population; the lists are reused, growing only past their largest tick so far.

use super::super::super::{AGE_CHILD, TRANSIT_IN_BUILDING};
use super::super::slices::MovementSlices;
use super::super::TripQueryScratch;
use super::super::lane_nav::is_connector;
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{AgentHandle, AgentSystem};
use crate::simulation::network::TransitNetwork;
use crate::simulation::parking::{ParkingSystem, ParkingTrip, ParkingTripPhase, Vehicle};
use rayon::prelude::*;

/// The parking phase's reused lists. Derived: a load rebuilds them, nothing saves them.
pub(crate) struct ParkingWork {
    // This tick's merged candidates, in ascending agent order once sorted.
    merged: Vec<usize>,
    // Agents the next commit visits though movement will not note them.
    wakes: Vec<AgentHandle>,
    // Agents driving towards a reservation they may have lost.
    watch: Vec<AgentHandle>,
    // Agent rows changed without events; the next tick rebuilds what they imply.
    rebuild: bool,
    // The trucks waiting at kerb stops for a dock, this tick, as (building handle bits, stamp
    // bits, agent) (`yard.rs` `grant_docks_at_kerbs`, `PARK-36`).
    pub(super) kerb_queue: Vec<(u64, u32, usize)>,
    // The trucks standing in the line before a freight gate at the end of the last commit, as
    // (building handle bits, agent), sorted: the next tick's movement reads how many wait at a
    // building, so an arriving truck leaves the lane at the line's end (`yard.rs`
    // `keep_kerb_lines`, `PARK-36`). Checked against the rows before each movement pass, so a
    // truck removed between ticks no longer counts, and rebuilt from them on a load.
    pub(in super::super) kerb_lines: Vec<(u64, AgentHandle)>,
    // The trucks started at a kerb stop by the dispatches at one moment, as (building, sim time
    // bits), so the next one from the same building starts a place behind them
    // (`lifecycle.rs` `start_in_line_at_kerb`, `PARK-36`). Only that moment's starts count, so a
    // load, which empties it, decides as the live city does.
    pub(in crate::simulation::economy::agents) kerb_starts: Vec<(usize, u32)>,
    // The vehicles in the leaving lines at access mouths, by handle, unsorted, maybe twice
    // (`exit_line.rs`, `PARK-32`): kept from the commits and dock starts that start pull-outs,
    // checked against the rows before each movement pass, and found by the rows' scan on a load.
    pub(in crate::simulation::economy::agents) exit_members: Vec<AgentHandle>,
    // Scratch of `keep_exit_lines`: each member's mouth key, then the measured members of the
    // mouths shared by two or more.
    pub(super) exit_mouths: Vec<(u64, AgentHandle)>,
    pub(super) exit_entries: Vec<super::exit_line::ExitEntry>,
    // Each waiting vehicle's hold for the movement pass, by agent index, sorted: the least
    // distance to the end of its pull-out it may reach (`exit_line.rs`).
    pub(in super::super) exit_holds: Vec<(usize, f32)>,
    // The route answers of a commit (`prepared.rs`).
    pub(super) answers: super::prepared::ParkingAnswers,
    // Network legs kept from tick to tick for those answers, emptied by a new network revision.
    pub(in super::super) quotes: super::super::SharedNetworkQuotes,
    // Rows the last commit walked, for tests of the bound.
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::simulation::economy::agents) last_candidates: usize,
    // Leaves every question to the walk, the reference of the answers' tests.
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::simulation::economy::agents) answers_off: bool,
}

impl Default for ParkingWork {
    fn default() -> Self {
        Self {
            merged: Vec::new(),
            wakes: Vec::new(),
            watch: Vec::new(),
            rebuild: true,
            kerb_queue: Vec::new(),
            kerb_lines: Vec::new(),
            kerb_starts: Vec::new(),
            exit_members: Vec::new(),
            exit_mouths: Vec::new(),
            exit_entries: Vec::new(),
            exit_holds: Vec::new(),
            answers: Default::default(),
            quotes: Default::default(),
            #[cfg(any(test, feature = "test-support"))]
            last_candidates: 0,
            #[cfg(any(test, feature = "test-support"))]
            answers_off: false,
        }
    }
}

// A resident's car leg, which holds a reservation. A freight carrier's pull-in holds a dock
// instead, which no reservation watch reads (`PARK-20`).
fn on_a_car_leg(trip: &ParkingTrip) -> bool {
    // A drop-off reserves nothing (`PARK-34`), nor does a car bound for the kerb (`TRAFFIC-64`).
    !trip.freight_gate
        && !trip.drop_off
        && !trip.bound_for_kerb()
        && matches!(
            trip.phase,
            ParkingTripPhase::PullOut | ParkingTripPhase::Drive | ParkingTripPhase::PullIn
        )
}

impl MovementSlices<'_> {
    /// Notes an agent the pass does not step: `ready` freezes it until the phase commits it, and
    /// a commit that could not finish is tried again next tick. O(1).
    ///
    /// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
    #[inline(always)]
    pub(in super::super) unsafe fn note_frozen_parking_agent(&self, i: usize) {
        unsafe {
            let trip = self.parking_trip.get(i);
            if self.parking.is_some() && trip.ready && !trip.retry_pending {
                TripQueryScratch::note_parking_candidate(i);
            }
        }
    }

    /// Notes agent `i` when its step left it due in the parking phase. `pulling_out` is whether
    /// it began the step in `PullOut`: the first tick of `Drive` releases the bay. O(1), on the
    /// row the step has just used.
    ///
    /// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
    #[inline(always)]
    pub(in super::super) unsafe fn note_parking_step(&self, i: usize, pulling_out: bool, sim_time: f32) {
        unsafe {
            if self.parking.is_none() {
                return;
            }
            let trip = self.parking_trip.get(i);
            if trip.retry_pending {
                return;
            }
            let due = trip.ready
                || (pulling_out && trip.phase == ParkingTripPhase::Drive)
                || (*self.transit.get(i) == TRANSIT_IN_BUILDING
                    && match trip.phase {
                        ParkingTripPhase::WalkToDoor => true,
                        ParkingTripPhase::None => {
                            *self.planned_tgt_b.get(i) != usize::MAX
                                && sim_time >= *self.next_replan_time.get(i)
                                && *self.freight_shipment_id.get(i) == u64::MAX
                                && *self.pending_household_size.get(i) == 0
                        }
                        _ => false,
                    });
            if due {
                TripQueryScratch::note_parking_candidate(i);
            }
        }
    }
}

impl AgentSystem {
    /// Visits `agent` at the next commit, for a retry the timing wheel just released. O(1).
    pub fn wake_parking_agent(&mut self, agent: AgentHandle) {
        self.parking_work.wakes.push(agent);
    }

    /// Asks the next tick to rebuild the candidate state after agent rows were replaced
    /// directly (load, undo). The tick's pass is O(agents), once.
    pub fn rebuild_parking_work(&mut self) {
        self.parking_work.rebuild = true;
    }

    /// Rewrites `has_car` for the agents holding `car`, a car whose custody changed: the members
    /// of `household`, or with none an arrival carrier bringing the car in. O(members), or
    /// O(arrival carriers) for a car no household owns yet.
    pub fn refresh_car_holders(
        &mut self,
        car: Handle<Vehicle>,
        household: Option<usize>,
        parking: &ParkingSystem,
    ) {
        if let Some(household) = household {
            let mut member = self.first_household_member(household);
            while member != crate::simulation::economy::agents::NO_MEMBER {
                self.refresh_has_car(member, parking);
                member = self.next_household_member(member);
            }
            return;
        }
        for carrier in 0..self.arrival_carriers.len() {
            if let Some(i) = self.resolve_agent(self.arrival_carriers[carrier])
                && self.agents.parking_trip[i].vehicle == car
            {
                self.refresh_has_car(i, parking);
            }
        }
    }

    fn refresh_has_car(&mut self, i: usize, parking: &ParkingSystem) {
        #[cfg(any(test, feature = "test-support"))]
        crate::simulation::economy::agents::tick::contract_fixtures::add(crate::simulation::economy::agents::tick::contract_fixtures::Phase::ParkingEligibilityAgents, 1);
        self.agents.has_car[i] = self.agents.age_group[i] != AGE_CHILD
            && parking.available_to(self.agents.parking_trip[i].vehicle, self.handles.handle(i));
    }

    /// Before movement: flags the drivers whose reservation is gone. O(W), W watched agents.
    pub(in super::super) fn prepare_parking_movement(
        &mut self,
        parking: &mut ParkingSystem,
        network: &TransitNetwork,
    ) {
        if self.parking_work.rebuild {
            self.rebuild_parking_lists(parking);
        }
        let (handles, agents) = (&self.handles, &self.agents);
        self.parking_work.kerb_lines.retain(|&(building, agent)| {
            handles.resolve(agent).is_some_and(|j| {
                let trip = &agents.parking_trip[j];
                super::yard::waits_in_kerb_line(trip) && trip.target == building
            })
        });
        self.keep_exit_lines(parking, network);
        self.parking_work.watch.append(&mut parking.lost_reservations);
        #[cfg(any(test, feature = "test-support"))]
        crate::simulation::economy::agents::tick::contract_fixtures::add(
            crate::simulation::economy::agents::tick::contract_fixtures::Phase::ParkingEligibilityAgents,
            self.parking_work.watch.len(),
        );
        let (handles, agents) = (&self.handles, &mut self.agents);
        self.parking_work.watch.retain(|&agent| {
            let Some(i) = handles.resolve(agent) else {
                return false;
            };
            let trip = &mut agents.parking_trip[i];
            if !on_a_car_leg(trip) || parking.trip_reserved(trip.vehicle, trip.destination) {
                return false;
            }
            // A car on a junction connector whose plan still stands drives on to its road: the
            // flags wait for the connector's end.
            let on_connector = trip.phase == ParkingTripPhase::Drive
                && is_connector(agents.current_lane_id[i], network);
            if !on_connector {
                trip.ready = true;
                trip.replan_needed = true;
            }
            true
        });
        #[cfg(all(any(test, feature = "test-support"), debug_assertions))]
        self.audit_parking_flags(parking, network);
    }

    // Everything the events would have told the next tick, from the rows. O(agents), once per
    // load or undo. The list pass is serial because its output is ordered lists it pushes to.
    fn rebuild_parking_lists(&mut self, parking: &ParkingSystem) {
        self.parking_work.rebuild = false;
        let handles = &self.handles;
        let ages = &self.agents.age_group;
        crate::thread_pools::install(|| {
            self.agents
                .has_car
                .par_iter_mut()
                .zip(self.agents.parking_trip.par_iter())
                .enumerate()
                .for_each(|(i, (flag, trip))| {
                    *flag = ages[i] != AGE_CHILD
                        && parking.available_to(trip.vehicle, handles.handle(i));
                })
        });
        self.parking_work.kerb_lines.clear();
        self.parking_work.exit_members.clear();
        for i in 0..self.agents.len() {
            let trip = self.agents.parking_trip[i];
            if super::yard::waits_in_kerb_line(&trip) {
                self.parking_work.kerb_lines.push((trip.target, self.handles.handle(i)));
            }
            let a = &self.agents;
            if super::exit_line::in_exit_line(&trip, a.transit[i], a.current_lane_id[i], a.access_flags[i]) {
                self.parking_work.exit_members.push(self.handles.handle(i));
            }
            if !on_a_car_leg(&trip) {
                continue;
            }
            let agent = self.handles.handle(i);
            self.parking_work.watch.push(agent);
            if trip.phase == ParkingTripPhase::Drive && !trip.drop_off && parking.vehicle_place(trip.vehicle).is_some() {
                self.parking_work.wakes.push(agent);
            }
        }
        self.parking_work.kerb_lines.sort_unstable_by_key(|&(building, agent)| (building, agent.to_bits()));
    }

    /// This tick's candidates in ascending agent order, whatever the worker count: the shards'
    /// notes and the wakes, merged and sorted. O(C log C).
    pub(super) fn take_parking_candidates(&mut self) -> Vec<usize> {
        let mut merged = std::mem::take(&mut self.parking_work.merged);
        for shard in &mut self.movement_query_shards {
            shard.drain_parking_candidates(&mut merged);
        }
        self.movement_serial_query.drain_parking_candidates(&mut merged);
        let handles = &self.handles;
        merged.extend(
            self.parking_work
                .wakes
                .drain(..)
                .filter_map(|agent| handles.resolve(agent)),
        );
        merged.sort_unstable();
        merged.dedup();
        #[cfg(any(test, feature = "test-support"))]
        {
            self.parking_work.last_candidates = merged.len();
            crate::simulation::economy::agents::tick::contract_fixtures::add(
                crate::simulation::economy::agents::tick::contract_fixtures::Phase::ParkingTransitionAgents,
                merged.len(),
            );
        }
        merged
    }

    /// Hands the walked list back for reuse. A car the commit could not release from its bay,
    /// because a replan went first, tries again next tick. O(C).
    pub(super) fn finish_parking_candidates(
        &mut self,
        mut candidates: Vec<usize>,
        parking: &ParkingSystem,
    ) {
        for &i in &candidates {
            let trip = self.agents.parking_trip[i];
            if trip.phase == ParkingTripPhase::Drive
                && !trip.retry_pending
                && !trip.drop_off
                && parking.vehicle_place(trip.vehicle).is_some()
            {
                self.parking_work.wakes.push(self.handles.handle(i));
            }
        }
        candidates.clear();
        self.parking_work.merged = candidates;
    }

    // The reference the lists replace, full scans: an agent the old passes would have acted on
    // and the events missed is a bug, and so is one indoors on a car's leg. Debug test builds
    // only: `PERF-06` times release test code.
    #[cfg(all(any(test, feature = "test-support"), debug_assertions))]
    pub(super) fn audit_parking_candidates(&self, candidates: &[usize], parking: &ParkingSystem) {
        for i in 0..self.agents.len() {
            let trip = self.agents.parking_trip[i];
            let due = !trip.retry_pending
                && (trip.ready
                    || trip.replan_needed
                    || match trip.phase {
                        ParkingTripPhase::None => {
                            self.agents.freight_shipment_id[i] == u64::MAX
                                && self.agents.pending_household_size[i] == 0
                                && self.agents.transit[i] == TRANSIT_IN_BUILDING
                                && self.agents.planned_target_building[i] != usize::MAX
                                && self.sim_time >= self.agents.next_replan_time[i]
                        }
                        ParkingTripPhase::Drive => {
                            !trip.drop_off && parking.vehicle_place(trip.vehicle).is_some()
                        }
                        ParkingTripPhase::WalkToDoor => {
                            self.agents.transit[i] == TRANSIT_IN_BUILDING
                        }
                        _ => false,
                    });
            assert!(
                !due || candidates.binary_search(&i).is_ok(),
                "parking candidate missed: agent {i} {trip:?}"
            );
            // Indoors no leg is under way: only a walk that has just ended at its door is left
            // for this commit to clear. In any other phase the agent would never be offered a
            // departure again. A truck in a dock or at a kerb stop (`AtDock`, `AtKerb`)
            // stands on its access path, not indoors.
            assert!(
                self.agents.transit[i] != TRANSIT_IN_BUILDING
                    || matches!(trip.phase, ParkingTripPhase::None | ParkingTripPhase::WalkToDoor),
                "indoors on a parking leg: agent {i} in building {} {trip:?}",
                self.agents.current_building[i]
            );
        }
    }

    #[cfg(all(any(test, feature = "test-support"), debug_assertions))]
    fn audit_parking_flags(&self, parking: &ParkingSystem, network: &TransitNetwork) {
        for i in 0..self.agents.len() {
            let trip = self.agents.parking_trip[i];
            let lost = on_a_car_leg(&trip)
                && !parking.trip_reserved(trip.vehicle, trip.destination)
                && !(trip.phase == ParkingTripPhase::Drive
                    && network
                        .lane_system
                        .lanes
                        .get(self.agents.current_lane_id[i])
                        .is_some_and(|lane| lane.edge_id == usize::MAX));
            assert!(
                !lost || (trip.ready && trip.replan_needed),
                "lost reservation missed: agent {i} {trip:?}"
            );
        }
    }

    /// Every agent's `has_car` against its definition, after the custody flush. A pending
    /// rebuild rewrites it in the tick, as the pass this replaced did after a load.
    #[cfg(all(any(test, feature = "test-support"), debug_assertions))]
    pub fn audit_has_car(&self, parking: &ParkingSystem) {
        if self.parking_work.rebuild {
            return;
        }
        for i in 0..self.agents.len() {
            let want = self.agents.age_group[i] != AGE_CHILD
                && parking.available_to(self.agents.parking_trip[i].vehicle, self.handles.handle(i));
            assert_eq!(
                self.agents.has_car[i], want,
                "has_car stale: agent {i} {:?}",
                self.agents.parking_trip[i]
            );
        }
    }
}

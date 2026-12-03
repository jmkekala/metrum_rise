// SPDX-License-Identifier: GPL-3.0-or-later

//! Trip arrivals as events (`PERF-40`): an agent whose step or parking commit ends its leg where
//! its trip's owner checks it is noted, and `SimCore::schedule_trip_arrivals` schedules that
//! owner's check at the next slot instead of polling the trip every few minutes.
//!
//! - **Whose.** An agent a trip check waits on: a freight carrier (its shipment), an arrival
//!   carrier or a drop-off driver (its carrier check), a shopper or a service visitor (activity
//!   shopping). Read before the step: no step makes an agent one.
//! - **Where a leg ends.** Inside a building; standing in a dock or at a kerb stop; at its target
//!   border node with no lane and no path left. These are the places the checks read
//!   (`check_shopping_trip`, `check_shipment`, `end_service_visit`, the carrier checks). A note is
//!   taken when a step or a commit enters one of them, against where the agent stood before it.
//! - **Channel.** Movement notes go to the running shard's [`TripQueryScratch`] list, as the
//!   parking candidates do; the ordered parking commit notes its own visits. At the tick's end
//!   the notes are merged, sorted and deduplicated in agent order and turned into handles, before
//!   anything removes an agent. `SimCore` drains them in the same frame, so nothing is saved.
//!
//! Per tick O(1) for each agent stepped, on bytes its step reads anyway, plus O(A log A) for A
//! notes; the lists are reused.

use super::super::{AgentHandle, AgentSystem, TRANSIT_IN_BUILDING, ACTIVITY_SHOPPING};
use super::TripQueryScratch;
use super::slices::MovementSlices;
use crate::simulation::parking::{ParkingTrip, ParkingTripPhase};

const IN_BUILDING: u8 = 1;
const AT_DOCK: u8 = 2;
const AT_KERB: u8 = 4;
const AT_BORDER: u8 = 8;

// Whether a trip check waits on an agent with these fields. O(1).
#[inline(always)]
fn waited_on(shipment: u64, pending_household: u16, activity: u8, trip: &ParkingTrip) -> bool {
    shipment != u64::MAX || pending_household > 0 || activity == ACTIVITY_SHOPPING || trip.drop_off
}

// The places among the module's where an agent with these fields stands, as bits. O(1).
#[inline(always)]
fn leg_ends(transit: u8, trip: &ParkingTrip, at_border: impl FnOnce() -> bool) -> u8 {
    let mut bits = match trip.phase {
        ParkingTripPhase::AtDock => AT_DOCK,
        ParkingTripPhase::AtKerb => AT_KERB,
        _ => 0,
    };
    if transit == TRANSIT_IN_BUILDING {
        bits |= IN_BUILDING;
    }
    if at_border() {
        bits |= AT_BORDER;
    }
    bits
}

impl MovementSlices<'_> {
    /// Where agent `i`'s leg stands before its step, for [`Self::note_trip_arrival`]; `None` for
    /// an agent no trip check waits on. O(1), on rows the step reads.
    ///
    /// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
    #[inline(always)]
    pub(super) unsafe fn trip_leg_before(&self, i: usize) -> Option<u8> {
        unsafe {
            let trip = self.parking_trip.get(i);
            waited_on(
                *self.freight_shipment_id.get(i),
                *self.pending_household_size.get(i),
                *self.activity.get(i),
                trip,
            )
            .then(|| self.trip_leg_ends(i))
        }
    }

    /// Notes agent `i` when its step entered a place where its leg ends; `before` is
    /// [`Self::trip_leg_before`] from the step's start. O(1).
    ///
    /// Safety: `i` must be unique to the current worker for every raw slice in `slices`.
    #[inline(always)]
    pub(super) unsafe fn note_trip_arrival(&self, i: usize, before: Option<u8>) {
        unsafe {
            if let Some(before) = before
                && self.trip_leg_ends(i) & !before != 0
            {
                TripQueryScratch::note_trip_arrival(i);
            }
        }
    }

    unsafe fn trip_leg_ends(&self, i: usize) -> u8 {
        unsafe {
            leg_ends(*self.transit.get(i), self.parking_trip.get(i), || {
                let border = *self.freight_target_border_node.get(i);
                border != u32::MAX
                    && *self.cur_n.get(i) == border
                    && *self.lane_id.get(i) == usize::MAX
                    && self.path.get(i).is_empty()
            })
        }
    }
}

impl AgentSystem {
    /// [`MovementSlices::trip_leg_before`] on the rows, for the ordered parking commit. O(1).
    pub(super) fn trip_leg_before(&self, i: usize) -> Option<u8> {
        let a = &self.agents;
        waited_on(a.freight_shipment_id[i], a.pending_household_size[i], a.activity[i], &a.parking_trip[i])
            .then(|| self.trip_leg_ends(i))
    }

    /// [`MovementSlices::note_trip_arrival`] on the rows, for the ordered parking commit. O(1).
    pub(super) fn note_trip_arrival(&mut self, i: usize, before: Option<u8>) {
        if let Some(before) = before
            && self.trip_leg_ends(i) & !before != 0
        {
            self.trip_arrival_notes.push(i);
        }
    }

    fn trip_leg_ends(&self, i: usize) -> u8 {
        let a = &self.agents;
        leg_ends(a.transit[i], &a.parking_trip[i], || {
            let border = a.freight_target_border_node[i];
            border != u32::MAX
                && a.current_node[i] == border
                && a.current_lane_id[i] == usize::MAX
                && a.current_path[i].is_empty()
        })
    }

    /// Turns this tick's notes into handles on [`Self::trip_arrivals`], in agent order whatever
    /// the worker count. Runs before anything after the tick removes an agent. O(A log A).
    pub(super) fn collect_trip_arrivals(&mut self) {
        let mut notes = std::mem::take(&mut self.trip_arrival_notes);
        for shard in &mut self.movement_query_shards {
            shard.drain_trip_arrivals(&mut notes);
        }
        self.movement_serial_query.drain_trip_arrivals(&mut notes);
        notes.sort_unstable();
        notes.dedup();
        let handles = &self.handles;
        self.trip_arrivals
            .extend(notes.drain(..).map(|i| handles.handle(i)));
        self.trip_arrival_notes = notes;
    }

    /// Notes agent `i` for its trip's check as an arrival does, for a leg that ended outside the
    /// tick (a drop-off driver stopped where it was, a row an undo restored): `SimCore` checks it
    /// at the next slot when it stands where its leg ends. O(1).
    pub(crate) fn note_trip_arrival_outside_tick(&mut self, i: usize) {
        let agent: AgentHandle = self.handles.handle(i);
        self.trip_arrivals.push(agent);
    }
}

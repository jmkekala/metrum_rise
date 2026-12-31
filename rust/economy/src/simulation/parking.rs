// SPDX-License-Identifier: GPL-3.0-or-later

//! Persistent physical parking supply. Sleeping vehicles have no simulation tick pass.
//! Mutations run in deterministic command/transition order, independent geometry uses Rayon.

pub use metrum_rise_sim::simulation::parking::{geometry, turns, validation};
mod candidates;
mod data;
mod docks;
pub mod doors;
mod edits;
pub mod kerb;
pub mod paint;
pub mod lots;
#[cfg(any(test, feature = "test-support"))]
mod query;
mod render;
mod retired;
mod standing;
pub mod stats;
mod trips;
mod ways;
mod yard_walks;
pub use trips::ParkingTrip;
pub use trips::{KERB_STAND_FLOOR_MINUTES, ParkingTripPhase};
pub(crate) use trips::route_budget;
pub(crate) mod saved;
#[cfg(test)]
mod tests;

use crate::simulation::core::handles::{Handle, HandleTable};
pub use data::{Bay, DockWay, Place, PlaceSource, Vehicle};
pub(crate) use data::{DockRoute, ParkingCost};
#[cfg(any(test, feature = "test-support"))]
pub use validation::KERB_CUT_IN_JUNCTION;
pub use validation::kerb_cut_clear_of_junctions;
use data::{Chunk, chunk_at};
pub use paint::PaintPublication;
pub use render::{ParkedLooks, ParkedPublication};
pub use standing::StandingVehicle;
use std::collections::HashMap;
use std::sync::Arc;

/// How far, in a straight line, a moving-in household's car looks for a free place when its
/// home catchment has none (`PARK-34`).
pub(crate) const WIDER_ARRIVAL_SEARCH_M: f32 = 1_000.0;

/// How many of the nearest free places such a car tries, each with a route to it and a walk
/// from it (`PARK-34`).
pub(crate) const WIDER_ARRIVAL_CANDIDATES: usize = 8;

/// Whether a building has parking: bays on its lot that count as supply, and a list at its door.
/// A site under construction has neither: its lot is no supply before the building is finished
/// (the user's decision of 2026-11-16, `PERF-25`), and nobody's trip ends at it, so completion
/// publishes both. O(1).
pub fn holds_parking(building: &crate::simulation::buildings::allocator::Building) -> bool {
    building.is_operational()
}

/// SoA parking stores and existing 512 m world-chunk convention. No per-tick iteration.
#[derive(Default, Debug)]
pub struct ParkingSystem {
    places: data::PlaceVec,
    vehicles: data::VehicleVec,
    place_handles: HandleTable<Place>,
    vehicle_handles: HandleTable<Vehicle>,
    chunks: HashMap<(i32, i32), Chunk>,
    // The chunk of each vehicle standing on no place, by its identity: derived, never saved.
    standing: std::collections::BTreeMap<u64, (i32, i32)>,
    sources: HashMap<PlaceSource, Vec<Handle<Place>>>,
    // At most one dirty entry per prepared chunk. Capacity grows only with supply edits/load.
    dirty: Vec<(i32, i32)>,
    /// Chunks where a car left a place since the last wake, each listed once: trips that wait for a
    /// place there try again.
    pub release_events: Vec<(i32, i32)>,
    retired_dirty: Vec<Handle<Place>>,
    usable_places: usize,
    // One update per chunk, in chunk order. A list, because a map would allocate each time the
    // renderer's answer empties it.
    pending: Vec<render::ParkedUpdate>,
    published: std::collections::BTreeMap<(i32, i32), Arc<render::ParkedChunk>>,
    // The renderer's half of the publication; a replaced system starts a new one.
    publication: ParkedPublication,
    pending_changed: bool,
    acknowledged: u64,
    // The newest full request served (`ParkedAck::full`'s value then), so a request repeated
    // before its republication reaches the renderer is not served twice (`PARK-13`).
    full_served: u64,
    // The update list before the current one, refilled once no snapshot holds it.
    spare_updates: Arc<Vec<render::ParkedUpdate>>,
    // Rebuild slots, reused every frame; `dirty` says how many are in use.
    jobs: Vec<render::ChunkJob>,
    // Chunk buffers and update lists created because no spare was free.
    #[cfg(any(test, feature = "test-support"))]
    buffer_creations: usize,
    /// Only off-map cars are indexed here. Parking release never scans sleeping vehicles.
    /// Each validated lot's issues, for inspection only: written by the site publication and the
    /// road reconcile, not saved; the load leaves it empty and the inspection queries validate
    /// the lots it lacks (`SimCore::parking_rejections`, `PARK-17`).
    pub diagnostics: std::collections::BTreeMap<u64, Vec<String>>,
    building_sources: HashMap<u64, Vec<PlaceSource>>,
    // Each building's dock sources (`PARK-19`), in anchor order; not supply, so kept apart from
    // `building_sources`.
    building_docks: HashMap<u64, Vec<PlaceSource>>,
    // The authored drive of each dock row that has one (`PARK-21`), by the row's handle: saved
    // with its row, removed with it, kept with a retired row its truck still drives.
    dock_ways: HashMap<Handle<Place>, DockWay>,
    // The bay markings drawn from the building places and docks (`PARK-30`): render data,
    // derived, never saved.
    paint: paint::LotPaint,
    // Every car place's long way (`PARK-25`), by the id in its row's `way` column: saved with
    // its row, freed with it, kept with a retired row its car still drives. Empty in a city
    // without one.
    car_ways: ways::CarWays,
    // Every building place's yard way (`PARK-40` round W3), by the id in its row's `yard`
    // column: derived with the row's access, freed with the row, never saved.
    yard_ways: ways::YardWays,
    // The dock rows a truck backs into (`PARK-23`), by the row's handle: saved with its row,
    // removed with it, kept with a retired row its truck still uses. Empty in a city without one,
    // so a yard truck's pose pays one emptiness test for it.
    dock_tail_in: std::collections::HashSet<Handle<Place>>,
    // The dock rows a truck and trailer may use (`PARK-49`), by the row's handle: read from each
    // dock's anchor at every publication and load, never saved. Empty in a city without one.
    dock_combination: std::collections::HashSet<Handle<Place>>,
    // The access of each dock row with a way out at its exit gate's road connection (`PARK-21`),
    // where its truck joins the road: derived with the row's access, never saved.
    dock_exits: HashMap<Handle<Place>, crate::simulation::buildings::allocator::BuildingEntrance>,
    /// Each validated lot's loading-bay rejections, for inspection only, as `diagnostics`.
    pub dock_diagnostics: std::collections::BTreeMap<u64, Vec<String>>,
    // Derived at every reconcile and site publication; not saved. The load rebuilds those of
    // the buildings on roads with a parking lane (`SimCore::rebuild_loaded_kerb_blockers`).
    kerb_blockers: HashMap<u64, Vec<kerb::KerbBlocker>>,
    edge_blockers: HashMap<u32, Vec<u64>>,
    stored: HashMap<(i32, i32), std::collections::BTreeSet<Handle<Vehicle>>>,
    owners: HashMap<u64, Handle<Vehicle>>,
    mobility_seed: u64,
    pub(crate) pending_households: Vec<u64>,
    candidates: HashMap<u64, candidates::DestinationCandidates>,
    candidate_revision: u64,
    pending_economy: Vec<u64>,
    // Parked cars whose bay went while someone had them out, with where it was (`TRAFFIC-66`), in
    // removal order: settled once their edit is over, before the next tick or save, never saved.
    pub(crate) displaced: Vec<(Handle<Vehicle>, [f32; 2])>,
    // Bays changed since the last publication; derived, never saved.
    place_changes: Vec<candidates::PlaceChange>,
    // Road edges a commit left to the frame after it, which reconciles them before anything
    // reads supply or a list; derived, never saved.
    pending_frontages: std::collections::BTreeSet<usize>,
    /// Inspection-only departure outcomes since load; never saved or read by decisions.
    pub departures: stats::DepartureStats,
    /// Cars whose custody changed since the last agent tick, and the borrowers whose reservation
    /// ended: the events `has_car` and the trip recovery follow instead of scanning agents.
    /// Derived, never saved; reused between ticks.
    pub custody_changes: Vec<Handle<Vehicle>>,
    pub(crate) lost_reservations: Vec<crate::simulation::economy::agents::AgentHandle>,
}

impl ParkingSystem {
    /// Counts active supply belonging to one inspected building in O(its anchors).
    pub fn building_place_count(&self, building: u64) -> usize {
        self.building_sources.get(&building).into_iter().flatten()
            .filter_map(|source| self.sources.get(source)).flatten()
            .filter(|&&h| self.place_handles.resolve(h).is_some_and(|p| self.places.active[p])).count()
    }

    /// Adds supply at an edit/spawn boundary; O(building anchor sources); may allocate,
    /// never a tick operation.
    pub fn add_place(&mut self, source: PlaceSource, bay: Bay) -> Handle<Place> {
        if let PlaceSource::Building { building, .. } = source {
            let sources = self.building_sources.entry(building).or_default();
            if !sources.contains(&source) {
                sources.push(source);
            }
        }
        self.mark_paint(source);
        let key = chunk_at([bay.position[0], bay.position[2]]);
        let chunk = self.chunks.entry(key).or_default();
        let source_list = self.sources.entry(source).or_default();
        self.places.push(Place {
            source,
            active: true,
            retired_for: Handle::NONE,
            road_point: [0.0; 2],
            identity: bay.identity,
            position: bay.position,
            path: bay.path,
            way: ways::NO_WAY,
            yard: ways::NO_WAY,
            access: Default::default(),
            heading: bay.heading,
            width: bay.width,
            length: bay.length,
            occupant: Handle::NONE,
            reservation: Handle::NONE,
            freight_holder: Handle::NONE,
            chunk_slot: chunk.places.len(),
            source_slot: source_list.len(),
            parked_slot: data::NOT_PARKED,
            dock_vehicle: 0,
            ground: [0.0; 12],
            ground_model: data::GROUND_UNSOLVED,
            ground_follows: false,
        });
        self.usable_places += 1;
        self.place_handles.register_appended(self.places.len());
        let handle = self.place_handles.handle(self.places.len() - 1);
        chunk.places.push(handle);
        chunk.parked.reserve(chunk.places.len() - chunk.parked.len());
        source_list.push(handle);
        let capacity = self.chunks.len();
        if self.dirty.capacity() < capacity {
            self.dirty.reserve(capacity - self.dirty.len());
        }
        if self.release_events.capacity() < capacity {
            self.release_events
                .reserve(capacity - self.release_events.len());
        }
        self.mark_dirty(key);
        handle
    }

    /// The free places nearest `point` in a straight line, nearest first (ties by handle), at
    /// most [`WIDER_ARRIVAL_CANDIDATES`] of them within [`WIDER_ARRIVAL_SEARCH_M`], for a moving-in
    /// household whose car finds no free place in its home catchment (`PARK-34`): the caller
    /// proves each by road and on foot. With `home`, a building's handle bits, only the places a
    /// trip to that building may take (`PARK-56`), for a car that is to stay in one. Searches the nine place chunks around `point`, as
    /// [`Self::nearest_with`] does. O(local places), on the stack, no allocation.
    pub fn nearest_free_places(
        &self,
        point: [f32; 2],
        home: Option<u64>,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    ) -> ([Handle<Place>; WIDER_ARRIVAL_CANDIDATES], usize) {
        let mut best = [(f32::INFINITY, Handle::NONE); WIDER_ARRIVAL_CANDIDATES];
        let mut count = 0;
        let (cx, cz) = chunk_at(point);
        for z in cz - 1..=cz + 1 {
            for x in cx - 1..=cx + 1 {
                let Some(chunk) = self.chunks.get(&(x, z)) else {
                    continue;
                };
                for &handle in &chunk.places {
                    let Some(p) = self.place_handles.resolve(handle) else {
                        continue;
                    };
                    if !self.places.active[p]
                        || !self.places.occupant[p].is_none()
                        || !self.places.reservation[p].is_none()
                        || self.places.width[p] < 1.8
                        || self.places.length[p] < 4.5
                    {
                        continue;
                    }
                    let pos = self.places.position[p];
                    let d2 = (pos[0] - point[0]).powi(2) + (pos[2] - point[1]).powi(2);
                    if d2 > WIDER_ARRIVAL_SEARCH_M * WIDER_ARRIVAL_SEARCH_M {
                        continue;
                    }
                    let entry = (d2, handle);
                    let worse = |a: &(f32, Handle<Place>)| {
                        a.0.total_cmp(&entry.0).then(a.1.cmp(&entry.1)).is_gt()
                    };
                    // Insertion into the sorted fixed list; the last entry falls off.
                    let Some(at) = best[..count].iter().position(worse).or(
                        (count < WIDER_ARRIVAL_CANDIDATES).then_some(count),
                    ) else {
                        continue;
                    };
                    let owner = Self::place_owner(self.places.source[p], allocator);
                    if home.is_some() && owner.is_some() && owner != home {
                        continue;
                    }
                    count = (count + 1).min(WIDER_ARRIVAL_CANDIDATES);
                    best[at..count].rotate_right(1);
                    best[at] = entry;
                }
            }
        }
        (best.map(|(_, handle)| handle), count)
    }

    /// O(9 + local candidates × Q), no allocation or candidate cap. Caller quotes connectivity,
    /// walking distance/time and driving time in Q; None rejects an unreachable place.
    /// Euclidean distance is a lower bound: no candidate outside 400 m is quoted.
    pub(crate) fn nearest_with(
        &self,
        point: [f32; 2],
        mut quote: impl FnMut(Handle<Place>, [f32; 3]) -> Option<ParkingCost>,
    ) -> Option<Handle<Place>> {
        let (cx, cz) = chunk_at(point);
        let mut best: Option<(ParkingCost, Handle<Place>)> = None;
        for z in cz - 1..=cz + 1 {
            for x in cx - 1..=cx + 1 {
                let Some(chunk) = self.chunks.get(&(x, z)) else {
                    continue;
                };
                for &handle in &chunk.places {
                    let p = self.place_handles.resolve(handle)?;
                    if !self.places.active[p]
                        || !self.places.occupant[p].is_none()
                        || !self.places.reservation[p].is_none()
                        || self.places.width[p] < 1.8
                        || self.places.length[p] < 4.5
                    {
                        continue;
                    }
                    let pos = self.places.position[p];
                    let d2 = (pos[0] - point[0]).powi(2) + (pos[2] - point[1]).powi(2);
                    if d2 > 400.0 * 400.0 {
                        continue;
                    }
                    let Some(cost) = quote(handle, pos) else {
                        continue;
                    };
                    if !cost.walk_m.is_finite()
                        || !(0.0..=400.0).contains(&cost.walk_m)
                        || !cost.walk_s.is_finite()
                        || cost.walk_s < 0.0
                        || !cost.drive_s.is_finite()
                        || cost.drive_s < 0.0
                    {
                        continue;
                    }
                    let better = best.as_ref().is_none_or(|(old, old_handle)| {
                        cost.walk_s
                            .total_cmp(&old.walk_s)
                            .then(cost.drive_s.total_cmp(&old.drive_s))
                            .then(handle.cmp(old_handle))
                            .is_lt()
                    });
                    if better {
                        best = Some((cost, handle));
                    }
                }
            }
        }
        best.map(|(_, h)| h)
    }

    /// Foundation query: O(9 + local places), allocation-free; straight-line distance and
    /// the existing walking speed. Round 2 supplies connected route quotes through nearest_with.
    pub(crate) fn nearest(&self, point: [f32; 2]) -> Option<Handle<Place>> {
        self.nearest_with(point, |_, pos| {
            let distance = ((pos[0] - point[0]).powi(2) + (pos[2] - point[1]).powi(2)).sqrt();
            Some(ParkingCost {
                walk_m: distance,
                walk_s: distance / crate::config::AGENT_WALK_SPEED_MS,
                drive_s: 0.0,
            })
        })
    }

    /// Atomically reserves a free bay; O(1), no allocation. A vehicle has at most one claim.
    pub(crate) fn reserve(&mut self, car: Handle<Vehicle>, place: Handle<Place>) -> bool {
        let (Some(v), Some(p)) = (
            self.vehicle_handles.resolve(car),
            self.place_handles.resolve(place),
        ) else {
            return false;
        };
        if !self.places.active[p]
            || !self.vehicles.reserved[v].is_none()
            || !self.places.occupant[p].is_none()
            || !self.places.reservation[p].is_none()
        {
            return false;
        }
        self.vehicles.reserved[v] = place;
        self.places.reservation[p] = car;
        self.custody_changes.push(car);
        true
    }

    /// Turns a free or self-reserved bay into occupancy; O(1), allocation-free.
    /// Existing occupancy must first be released by its lifecycle transition.
    pub fn occupy(&mut self, car: Handle<Vehicle>, place: Handle<Place>) -> bool {
        let (Some(v), Some(p)) = (
            self.vehicle_handles.resolve(car),
            self.place_handles.resolve(place),
        ) else {
            return false;
        };
        if !self.places.active[p]
            || !self.vehicles.place[v].is_none()
            || !self.places.occupant[p].is_none()
            || (!self.places.reservation[p].is_none() && self.places.reservation[p] != car)
            || (!self.vehicles.reserved[v].is_none() && self.vehicles.reserved[v] != place)
        {
            return false;
        }
        self.places.reservation[p] = Handle::NONE;
        self.note_reservation_ended(v);
        self.vehicles.reserved[v] = Handle::NONE;
        self.vehicles.place[v] = place;
        self.places.occupant[p] = car;
        self.custody_changes.push(car);
        self.set_parked(p, !self.vehicles.moving[v]);
        self.mark_dirty(chunk_at([
            self.places.position[p][0],
            self.places.position[p][2],
        ]));
        true
    }

    /// Clears reciprocal occupancy, preserving an independent destination reservation; O(1),
    /// allocation-free. The ordered release boundary then wakes only local off-map cars.
    pub fn release(&mut self, car: Handle<Vehicle>) -> Option<[f32; 2]> {
        let v = self.vehicle_handles.resolve(car)?;
        let p = self.place_handles.resolve(self.vehicles.place[v])?;
        let pos = self.places.position[p];
        self.places.occupant[p] = Handle::NONE;
        self.vehicles.place[v] = Handle::NONE;
        self.custody_changes.push(car);
        self.set_parked(p, false);
        let key = chunk_at([pos[0], pos[2]]);
        let chunk = self.chunks.get_mut(&key).expect("occupied parking chunk");
        if !chunk.release_pending {
            chunk.release_pending = true;
            self.release_events.push(key);
        }
        chunk.wake_after = None;
        self.mark_dirty(chunk_at([pos[0], pos[2]]));
        Some([pos[0], pos[2]])
    }

    /// Cancels the vehicle's reciprocal destination claim in O(1), allocation-free.
    pub(crate) fn cancel_reservation(&mut self, car: Handle<Vehicle>) {
        let Some(v) = self.vehicle_handles.resolve(car) else {
            return;
        };
        if let Some(p) = self.place_handles.resolve(self.vehicles.reserved[v]) {
            self.places.reservation[p] = Handle::NONE;
            let pos = self.places.position[p];
            let key = chunk_at([pos[0], pos[2]]);
            let chunk = self.chunks.get_mut(&key).expect("reserved parking chunk");
            chunk.wake_after = None;
            if !chunk.release_pending {
                chunk.release_pending = true;
                self.release_events.push(key);
            }
        }
        self.note_reservation_ended(v);
        self.vehicles.reserved[v] = Handle::NONE;
        self.custody_changes.push(car);
    }

    // The borrower's trip may have depended on the reservation ending now. O(1).
    fn note_reservation_ended(&mut self, v: usize) {
        let borrower = self.vehicles.borrower[v];
        if !self.vehicles.reserved[v].is_none() && !borrower.is_none() {
            self.lost_reservations.push(borrower);
        }
    }

    fn mark_dirty(&mut self, key: (i32, i32)) {
        let chunk = self.chunks.get_mut(&key).expect("place prepares its chunk");
        if !chunk.dirty {
            chunk.dirty = true;
            self.dirty.push(key);
        }
    }

    /// Test/debug boundary only. O(places), creates persistent deterministic models/colours;
    /// never called by normal gameplay or agent ticks.
    pub fn fill_test_fleet(&mut self) -> usize {
        let mut count = 0;
        for p in 0..self.places.len() {
            if !self.places.active[p]
                || !self.places.occupant[p].is_none()
                || !self.places.reservation[p].is_none()
                || matches!(self.places.source[p], PlaceSource::Dock { .. })
            {
                continue;
            }
            let pos = self.places.position[p];
            let v = self.vehicles.len();
            self.vehicles.push(Vehicle {
                home: [pos[0], pos[2]],
                home_building: u64::MAX,
                owner: u64::MAX,
                borrower: Handle::NONE,
                moving: false,
                retired_places: [Handle::NONE; 3],
                place: Handle::NONE,
                reserved: Handle::NONE,
                model: (v % 4) as u8,
                colour: (v % 5) as u8,
            });
            self.vehicle_handles.register_appended(self.vehicles.len());
            let car = self.vehicle_handles.handle(v);
            let place = self.place_handles.handle(p);
            self.reserve(car, place);
            self.occupy(car, place);
            count += 1;
        }
        count
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Resident ownership and exclusive custody, committed in stable transition order.

use super::*;
use crate::simulation::economy::agents::AgentHandle;
use serde::{Deserialize, Serialize};

/// Current private-car itinerary leg. Only the last pedestrian leg enters a building.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParkingTripPhase {
    /// No car-backed trip; the vehicle field still records household access.
    #[default]
    None,
    /// Pedestrian travel from the origin door to the car's actual bay.
    WalkToCar,
    /// The validated bay–aisle–driveway maneuver followed by ordinary lane entry. For a freight
    /// carrier (`freight_gate`), out of dock `source`: its route reversed, from the stop to the
    /// gate's lane point (`PARK-20`), or its way out forward to the exit gate's lane point
    /// (`PARK-21`).
    PullOut,
    /// Ordinary network driving between driveway lane endpoints.
    Drive,
    /// Ordinary detach followed by the validated driveway–aisle–bay maneuver.
    PullIn,
    /// Pedestrian travel from the occupied bay to the destination door.
    WalkToDoor,
    /// A freight carrier standing in the dock `destination` of building `target` (`PARK-20`),
    /// until its shipment's next check delivers.
    AtDock,
    /// A freight carrier the gate commit found every dock of building `target` held
    /// (`PARK-36`): back on the road from the gate's lane point and on to the building's kerb
    /// stop, where it waits for a dock (`AtKerb`). It never takes the door.
    ToKerb,
    /// A freight carrier standing at the kerb stop of building `target` (`PARK-36`), out of the
    /// driving lane, drawn. Without `freight_gate`: delivering or loading at a building without a
    /// dock until its shipment's next check, at the earliest [`KERB_STAND_FLOOR_MINUTES`] after
    /// it stopped (its `journey_start_time`). With `freight_gate`: waiting, `ready`, for one of
    /// the building's docks, which the parking phase grants in arrival order (its
    /// `journey_start_time`, stamped at the gate). With `freight_gate` and a `destination`: not
    /// at the kerb but waiting in the same way on the way in of that drive-through dock
    /// (`PARK-21`), behind the bay, for that dock only; granted, it pulls on (`PullIn`) from
    /// where it stands.
    AtKerb,
}

/// The shortest time, in game minutes, a freight truck stands at a kerb stop before its
/// shipment's check takes it as arrived (`PARK-36`), so that every delivery at a building without
/// a dock is seen. The check that comes earlier is put off to the minute the floor ends; the
/// stand's start is the truck's saved `journey_start_time`, so nothing new is saved.
pub const KERB_STAND_FLOOR_MINUTES: f64 = 2.0;

/// Persistent per-agent itinerary, stored as one column in the agent SoA.
/// O(1) leg state, with no separate route vectors; ordinary movement remains O(1) per agent.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct ParkingTrip {
    /// The car of the trip, or the household's car between trips.
    #[serde(with = "saved_handle")]
    pub vehicle: Handle<Vehicle>,
    /// Saved node budget prepared by an explicit event; independent of allocator spare capacity.
    /// A `u32` so that [`Self::joined_from_left`] fits the row (`PARK-41`); saved as the same
    /// number.
    pub route_capacity: u32,
    /// Whether the next leg failed and waits for its next try.
    pub retry_pending: bool,
    /// Whether the car a newcomer brings has been decided, so that it is drawn once.
    pub arrival_ownership: bool,
    /// Whether the trip only brings a car to its place, with nobody to walk on from there.
    pub delivery_only: bool,
    /// Whether the leg in hand lost its road or place and must be planned again.
    pub replan_needed: bool,
    /// The place a walk began at when the agent left a car there; none when it began at a door.
    #[serde(with = "saved_handle")]
    pub walk_origin: Handle<Place>,
    /// The place the car starts from.
    #[serde(with = "saved_handle")]
    pub source: Handle<Place>,
    /// The place kept for the car.
    #[serde(with = "saved_handle")]
    pub destination: Handle<Place>,
    /// Handle bits of the building the trip leads to.
    pub target: u64,
    /// The leg the agent is on.
    pub phase: ParkingTripPhase,
    /// Whether the leg is finished and the next may start.
    pub ready: bool,
    /// A freight carrier's yard trip (`PARK-20`). With phase `None`, `PullIn`, `AtDock`,
    /// `ToKerb` or `AtKerb`: into the yard of building `target`, its plan ending at that
    /// building's freight gate, or at its kerb stop while it waits for a dock (`PARK-36`). With
    /// phase `None` and a `destination`, the dock the parking phase granted it at the kerb, held
    /// on its way from there to the gate; with `AtKerb` and a `destination`, the drive-through
    /// dock on whose way in it waits, not held. With `PullOut`: out of dock `source`, its plan starting at the lane point of
    /// the gate it leaves by (its exit, `PARK-21`) and ending at the freight gate of building `target`, or at a door or a border when
    /// `target` is `NO_FREIGHT_GATE`. Never set for a resident. Lives in the row's padding
    /// (the access flags byte has no free bit), and is not written when false, so a city without
    /// docks saves the rows it saved before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub freight_gate: bool,
    /// A drop-off (`PARK-34`): the agent drives a car that is no car of the store, bringing a
    /// moving-in household that has no car to park at home. On `Drive` and `PullIn` the carrier
    /// drives it to its stop: place `destination`, or with none the kerb stop at the door of
    /// building `target` ([`super::ParkingSystem::trip_entrance`]); `vehicle` is the household's
    /// own car, stored off the map, or none. On `PullOut` the driver leaves the stop for a
    /// border; once on the road it keeps only this flag. On `WalkToDoor` the household's members
    /// walk from the stop. Holds no custody and no place. Lives in the row's padding and is not
    /// written when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drop_off: bool,
    /// A freight carrier's access lay on the left of its lane's travel where it joined that lane
    /// (`PARK-41`): across the road (`PARK-32`), or at the left kerb of a one-way road. Written
    /// when it reaches its lane point, from the access's road side and the lane's direction, and
    /// kept on its lane, where its trip no longer knows the building or dock it left: the drawn
    /// gate turn (`PARK-31`) reads it to arc from that side. Nothing in the simulation reads it.
    /// Lives in the row's padding and is not written when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joined_from_left: bool,
    /// A freight carrier joined its lane from a building's pull-over (`ECON-82`), by a swing drawn
    /// as it is driven: no gate turn is drawn on the lane after it. Written at every join, kept on
    /// the lane like [`Self::joined_from_left`]. Nothing in the simulation reads it. Lives in the
    /// row's padding and is not written when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joined_from_pull_over: bool,
    /// A freight carrier pulling out of a dock whose way out starts in reverse (`PARK-61`) has
    /// reached the point where reversing ends, and drives forward from it. Its position alone
    /// does not tell: the two stretches meet at that point and may cross. Lives in the row's
    /// padding and is not written when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub backed_out: bool,
}

// Every agent's row is in the movement pass's working set: growth here costs each tick.
const _: () = assert!(std::mem::size_of::<ParkingTrip>() == 56);

/// The `target` of a freight carrier's pull-out whose plan ends at a door or a border rather than
/// at a freight gate (`PARK-20`): `Handle::NONE`'s bits, which no building handle has.
pub(crate) const NO_FREIGHT_GATE: u64 = (u32::MAX as u64) << 32;

/// A route's node count as a trip's saved node budget ([`ParkingTrip::route_capacity`]).
pub(crate) fn route_budget(nodes: usize) -> u32 {
    u32::try_from(nodes).unwrap_or(u32::MAX)
}

impl ParkingTrip {
    /// Whether a driver's own car goes to the kerb stop at its target's door, with no bay booked
    /// (`TRAFFIC-64`): every bay there was taken. The driver gets out at the stop and walks in, and
    /// the car goes off the map. The stop is the drop-off's ([`ParkingSystem::trip_entrance`]);
    /// told by the car leg that names no `destination`, so nothing new is saved. O(1).
    pub(crate) fn bound_for_kerb(&self) -> bool {
        use ParkingTripPhase::*;
        self.destination.is_none()
            && !self.freight_gate
            && !self.drop_off
            && matches!(self.phase, WalkToCar | PullOut | Drive | PullIn)
    }

    /// A freight carrier's pull-out of `dock`, its plan ending at the freight gate of the
    /// building whose handle bits `gate` names, or at a door or border with none (`PARK-20`).
    pub(crate) fn freight_pull_out(dock: Handle<Place>, gate: Option<u64>) -> Self {
        Self {
            source: dock,
            target: gate.unwrap_or(NO_FREIGHT_GATE),
            phase: ParkingTripPhase::PullOut,
            freight_gate: true,
            ..Self::default()
        }
    }

    /// The dock a freight carrier's yard trip holds (`PARK-20`): the one it pulls into or stands
    /// in (`destination`), or was granted at the kerb and drives to (`PARK-36`), or the one it
    /// pulls out of (`source`). None for every other row. O(1).
    pub fn held_dock(&self) -> Handle<Place> {
        match self.phase {
            _ if !self.freight_gate => Handle::NONE,
            // Granted at the kerb and on its way to the gate (`PARK-36`): none otherwise.
            ParkingTripPhase::None
            | ParkingTripPhase::PullIn
            | ParkingTripPhase::AtDock => self.destination,
            ParkingTripPhase::PullOut => self.source,
            _ => Handle::NONE,
        }
    }

    /// A freight carrier's row once its pull-out has reached its departure gate's lane point
    /// (`PARK-20`): on to the freight gate of building `target`, or no yard trip at all, keeping
    /// the side it joined its lane from (`PARK-41`) and the dock named to it there (a hearse's own
    /// bay, `ECON-74`). The dock it held is free from then on. O(1).
    pub(crate) fn after_freight_pull_out(&self) -> Self {
        let next = Self {
            joined_from_left: self.joined_from_left,
            ..Self::default()
        };
        if self.target == NO_FREIGHT_GATE {
            next
        } else {
            Self {
                target: self.target,
                destination: self.destination,
                freight_gate: true,
                ..next
            }
        }
    }

    /// Reconstructs derived route storage after a saved/cloned record is restored.
    /// O(prepared nodes) allocation at load/undo only; no work when capacity is sufficient.
    pub fn prepare_route_buffer(&self, route: &mut Vec<u32>) {
        let budget = self.route_capacity as usize;
        if route.capacity() < budget {
            route.reserve(budget - route.len());
        }
    }

    /// Keeps the saved preparation budget within a replacement route's guaranteed storage.
    /// O(1), independent of allocator spare capacity, so edits and load make identical retries.
    pub(crate) fn route_replaced(&mut self, nodes: usize) {
        self.route_capacity = self.route_capacity.min(route_budget(nodes));
    }
}

impl ParkingSystem {
    /// Assigns ownership once from the saved seed and stable household identity. Density is
    /// the zoning registry's classification of `Building::zone_profile_runtime_id`.
    /// O(1) decision; insertion is a household lifecycle boundary and may allocate.
    pub fn assign_household(
        &mut self,
        owner: u64,
        density: crate::simulation::zoning::profiles::ZoneDensity,
        home: [f32; 2],
    ) -> Handle<Vehicle> {
        if let Some(&car) = self.owners.get(&owner) {
            return car;
        }
        let owns = owns_car(self.mobility_seed, owner, density);
        let car = if owns {
            self.create_car(owner, owner, home)
        } else {
            Handle::NONE
        };
        self.owners.insert(owner, car);
        car
    }

    fn create_car(&mut self, identity: u64, owner: u64, home: [f32; 2]) -> Handle<Vehicle> {
        let v = self.vehicles.len();
        let hash = crate::simulation::core::stable_hash64(self.mobility_seed ^ identity);
        self.vehicles.push(Vehicle {
            home,
            home_building: u64::MAX,
            owner,
            borrower: Handle::NONE,
            moving: false,
            retired_places: [Handle::NONE; 3],
            place: Handle::NONE,
            reserved: Handle::NONE,
            model: (hash % 4) as u8,
            colour: ((hash >> 8) % 5) as u8,
        });
        self.vehicle_handles.register_appended(self.vehicles.len());
        self.vehicle_handles.handle(v)
    }

    /// Decides an arriving household's car once from its stable carrier identity and the saved
    /// seed. O(1), lifecycle allocation only; adoption preserves the decision without rerolling.
    pub(crate) fn arrival_car(
        &mut self,
        identity: u64,
        density: crate::simulation::zoning::profiles::ZoneDensity,
        home: [f32; 2],
    ) -> Handle<Vehicle> {
        if owns_car(self.mobility_seed, identity, density) {
            self.create_car(identity, u64::MAX, home)
        } else {
            Handle::NONE
        }
    }

    /// Transfers an arrival's original car/zero-car decision into its materialized household.
    /// O(1), lifecycle allocation only. The car retains pose, reservation, model and colour.
    pub fn adopt_arrival_car(&mut self, owner: u64, car: Handle<Vehicle>) {
        self.owners.insert(owner, car);
        if let Some(v) = self.vehicle_handles.resolve(car) {
            self.vehicles.owner[v] = owner;
        }
    }

    /// Records off-map custody without claiming supply. O(log W), event boundary.
    pub(crate) fn store_arrival_car(&mut self, car: Handle<Vehicle>, home: u64) {
        let Some(v) = self.vehicle_handles.resolve(car) else {
            return;
        };
        self.vehicles.home_building[v] = home;
        let list = self
            .stored
            .entry(chunk_at(self.vehicles.home[v]))
            .or_default();
        list.insert(car);
    }

    /// Reserves a border-origin vehicle's destination and exclusive carrier in O(log W).
    pub(crate) fn reserve_arrival(
        &mut self,
        car: Handle<Vehicle>,
        borrower: AgentHandle,
        place: Handle<Place>,
    ) -> bool {
        let Some(v) = self.vehicle_handles.resolve(car) else {
            return false;
        };
        if !self.vehicles.place[v].is_none() || self.vehicles.moving[v] || !self.reserve(car, place)
        {
            return false;
        }
        if let Some(waiting) = self.stored.get_mut(&chunk_at(self.vehicles.home[v])) {
            waiting.remove(&car);
        }
        self.vehicles.borrower[v] = borrower;
        self.set_moving(car, true);
        true
    }

    /// Sets a stored car down in a free bay, in O(log W), for one no border can drive in.
    pub(crate) fn tow_stored_car(&mut self, car: Handle<Vehicle>, place: Handle<Place>) -> bool {
        let Some(v) = self.vehicle_handles.resolve(car) else {
            return false;
        };
        if self.vehicles.moving[v] || !self.occupy(car, place) {
            return false;
        }
        if let Some(waiting) = self.stored.get_mut(&chunk_at(self.vehicles.home[v])) {
            waiting.remove(&car);
        }
        true
    }

    /// The household a live car belongs to, as its handle's bits; `u64::MAX` for one still on
    /// its way in. O(1).
    pub fn vehicle_owner(&self, car: Handle<Vehicle>) -> Option<u64> {
        self.vehicle_handles.resolve(car).map(|v| self.vehicles.owner[v])
    }

    /// O(1), allocation-free lookup of the persistent household car.
    pub fn household_car(&self, owner: u64) -> Handle<Vehicle> {
        self.owners.get(&owner).copied().unwrap_or(Handle::NONE)
    }

    /// O(1), allocation-free eligibility; custody belongs to one stable agent throughout an outing.
    pub fn available_to(&self, car: Handle<Vehicle>, borrower: AgentHandle) -> bool {
        self.vehicle_handles.resolve(car).is_some_and(|v| {
            !self.vehicles.place[v].is_none()
                && !self.vehicles.moving[v]
                && self.vehicles.reserved[v].is_none()
                && (self.vehicles.borrower[v].is_none() || self.vehicles.borrower[v] == borrower)
        })
    }

    /// Atomically borrows and reserves at actual departure. O(1), allocation-free.
    pub fn reserve_trip(
        &mut self,
        car: Handle<Vehicle>,
        borrower: AgentHandle,
        destination: Handle<Place>,
    ) -> bool {
        if !self.available_to(car, borrower) || !self.reserve(car, destination) {
            return false;
        }
        let v = self.vehicle_handles.resolve(car).expect("reserved vehicle");
        self.vehicles.borrower[v] = borrower;
        true
    }

    /// O(1), marks the same publication's parked/moving ownership switch. Occupancy remains
    /// until the pull-out clears the bay; dirty chunks and moving snapshots use this state.
    pub fn set_moving(&mut self, car: Handle<Vehicle>, moving: bool) {
        let Some(v) = self.vehicle_handles.resolve(car) else {
            return;
        };
        if self.vehicles.moving[v] == moving {
            return;
        }
        self.vehicles.moving[v] = moving;
        self.custody_changes.push(car);
        if let Some(p) = self.place_handles.resolve(self.vehicles.place[v]) {
            self.set_parked(p, !moving);
            let pos = self.places.position[p];
            self.mark_dirty(chunk_at([pos[0], pos[2]]));
        }
    }

    /// Household lifecycle deletion; O(local off-map waiting cars) plus local wake events.
    pub fn remove_household_car(&mut self, owner: u64) {
        let Some(car) = self.owners.remove(&owner) else {
            return;
        };
        let Some(v) = self.vehicle_handles.resolve(car) else {
            return;
        };
        let home_chunk = chunk_at(self.vehicles.home[v]);
        if let Some(waiting) = self.stored.get_mut(&home_chunk) {
            waiting.remove(&car);
            if waiting.is_empty() {
                self.stored.remove(&home_chunk);
            }
        }
        self.clear_retired_places(car);
        self.cancel_reservation(car);
        let released = self.release(car);
        self.vehicle_handles.swap_remove(v, self.vehicles.len());
        self.vehicles.swap_remove(v);
        if let Some(point) = released {
            self.rehouse_near(point);
        }
    }
}

fn owns_car(
    seed: u64,
    owner: u64,
    density: crate::simulation::zoning::profiles::ZoneDensity,
) -> bool {
    use crate::simulation::zoning::profiles::ZoneDensity;
    let bucket = crate::simulation::core::stable_hash64(seed ^ owner) >> 62;
    match density {
        ZoneDensity::Low => true,
        ZoneDensity::Medium => bucket < 3,
        ZoneDensity::High => bucket < 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::zoning::profiles::ZoneDensity;

    #[test]
    fn ownership_ratios_and_stable_identity() {
        for (density, expected) in [
            (ZoneDensity::Low, 1.0),
            (ZoneDensity::Medium, 0.75),
            (ZoneDensity::High, 0.5),
        ] {
            let count = (0..100_000)
                .filter(|&id| owns_car(317, id, density))
                .count();
            assert!((count as f64 / 100_000.0 - expected).abs() < 0.005);
            assert_eq!(owns_car(317, 52, density), owns_car(317, 52, density));
        }
    }
}

mod saved_handle {
    use super::*;
    pub(super) fn serialize<S: serde::Serializer, K>(
        handle: &Handle<K>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(handle.to_bits())
    }
    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>, K>(
        deserializer: D,
    ) -> Result<Handle<K>, D::Error> {
        u64::deserialize(deserializer).map(Handle::from_bits)
    }
}

impl ParkingSystem {
    /// Registers a new car off-map and queues supply, O(log W), lifecycle boundary only.
    /// Cars enter the city through scheduled driven arrivals, including after save/load.
    pub fn park_new_car(&mut self, car: Handle<Vehicle>, home: u64) {
        let Some(v) = self.vehicle_handles.resolve(car) else {
            return;
        };
        self.vehicles.home_building[v] = home;
        if !self.vehicles.place[v].is_none() || self.vehicles.moving[v] {
            return;
        }
        self.store_arrival_car(car, home);
        self.rehouse_near(self.vehicles.home[v]);
    }

    /// Takes a car its driver left with nowhere to go off the map, where the ordinary stored
    /// arrival brings it back. Does nothing for one in a bay. O(log W), rare event.
    pub(crate) fn store_left_car(&mut self, car: Handle<Vehicle>) {
        if let Some(v) = self.vehicle_handles.resolve(car) {
            self.park_new_car(car, self.vehicles.home_building[v]);
        }
    }

    /// Explicit fixture genesis only: places a car without simulating its historical arrival.
    /// O(k + log W); ordinary household publication never calls this helper.
    pub fn seed_fixture_car(&mut self, car: Handle<Vehicle>, home: u64) {
        if let Some(candidate) = self.first_free_candidate(home) {
            self.tow_stored_car(car, candidate.place);
        }
    }
}

impl ParkingSystem {
    /// O(1) curb lookup, shared by exact pedestrian detach and the validated lot maneuver.
    pub fn place_curb(&self, place: Handle<Place>) -> Option<godot::prelude::Vector2> {
        let p = self.place_handles.resolve(place)?;
        // On a turning circle's rim the way starts at the disc's centre (`ROAD-149`).
        if self.places.access[p].on_rim() {
            return Some(self.places.access[p].curb_pos);
        }
        let [x, z] = self.places.path[p][0];
        Some(godot::prelude::Vector2::new(x, z))
    }

    /// Whether `place` is reached over a turning circle's open disc (`ROAD-149`). O(1).
    pub fn place_on_rim(&self, place: Handle<Place>) -> bool {
        (self.place_handles.resolve(place)).is_some_and(|p| self.places.access[p].on_rim())
    }

    /// O(1) phase endpoint selection plus the host's existing frontage projection; a freight
    /// carrier's pull-out one lookup of its dock's exit more (`PARK-21`).
    pub fn trip_entrance(
        &self,
        trip: ParkingTrip,
        origin: bool,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
        network: &crate::simulation::network::TransitNetwork,
        graph: &crate::simulation::network::graph::RegionGraph,
    ) -> Option<crate::simulation::buildings::allocator::BuildingEntrance> {
        use ParkingTripPhase::*;
        let place = match (origin, trip.phase) {
            // A carrier bound for a yard arrives at its gate, and from there walks no other
            // entrance: the dock's for a pull-in.
            (false, None) if trip.freight_gate => {
                return allocator.freight_gate_entrance(trip.target, graph, &network.lane_system);
            }
            // One every dock refused waits at the building's kerb stop (`PARK-36`).
            (false, ToKerb | AtKerb) if trip.freight_gate => {
                let building = allocator.building_handles.resolve(Handle::from_bits(trip.target))?;
                return crate::simulation::economy::agents::tick::kerb_stop_entrance(
                    allocator.entrances.get(building)?,
                    graph,
                    crate::simulation::economy::agents::tick::FREIGHT_KERB_INSET_M,
                );
            }
            // A truck sent on from its gate to wait at the kerb stop leaves from the gate's lane
            // point, where it stands (`PARK-36`).
            (true, ToKerb) if trip.freight_gate => {
                return allocator.freight_gate_entrance(trip.target, graph, &network.lane_system);
            }
            // A truck leaves its dock by the gate its way out ends at (`PARK-21`).
            (true, PullOut) if trip.freight_gate => {
                return self.dock_departure(trip.source, network, graph);
            }
            // A drop-off without a place stops at the kerb before its target's door (`PARK-34`),
            // and so does a driver's own car with no bay free there (`TRAFFIC-64`).
            (origin, WalkToDoor | PullOut | Drive | PullIn)
                if (trip.drop_off
                    && trip.destination.is_none()
                    && trip.source.is_none()
                    && origin == matches!(trip.phase, WalkToDoor | PullOut))
                    || (!origin && trip.bound_for_kerb()) =>
            {
                let home = allocator.building_handles.resolve(Handle::from_bits(trip.target))?;
                return crate::simulation::economy::agents::tick::kerb_stop_entrance(
                    allocator.entrances.get(home)?,
                    graph,
                    crate::simulation::economy::agents::tick::DROP_OFF_KERB_INSET_M,
                );
            }
            (true, WalkToCar) if !trip.walk_origin.is_none() => trip.walk_origin,
            (true, PullOut) | (false, WalkToCar) => trip.source,
            (true, WalkToDoor) | (false, PullOut | Drive | PullIn | AtDock) => trip.destination,
            _ => return Option::None,
        };
        self.place_entrance(place, allocator, network, graph)
    }

    /// O(1) fixed swept-path pose product, with the exact adjacent lane point at the driveway.
    /// For a freight carrier (`freight`, its trip's flag) in a dock with an authored drive
    /// (`PARK-21`): the lane point and the whole way in, or the way out forward and the exit
    /// gate's lane point, or without a way out the way in reversed; O(its points), at most
    /// [`MANEUVER_POINTS`](crate::simulation::economy::agents::tick::MANEUVER_POINTS), on the
    /// stack. For a place with a long way (`PARK-25`): the lane point and the way, reversed for a
    /// pull-out, likewise O(its points) on the stack. Any other car pays the flag test and one
    /// column read.
    pub fn maneuver_path(
        &self,
        place: Handle<Place>,
        lane: usize,
        distance: f32,
        network: &crate::simulation::network::TransitNetwork,
        ingress: bool,
        freight: bool,
    ) -> Option<crate::simulation::economy::agents::tick::ManeuverPath> {
        let lane = network.lane_system.lanes.get(lane)?;
        let point = crate::simulation::buildings::allocator::BuildingAllocator::sample_pos_on_lane(
            lane, distance,
        );
        self.maneuver_path_to(place, point, ingress, freight)
    }

    /// [`Self::maneuver_path`] with its lane point `point` given: every other point is the
    /// place's own, so a caller that reads only those (the leaving line's mouth, `PARK-32`) may
    /// pass any point and skip sampling the lane. O(its points), on the stack.
    pub(crate) fn maneuver_path_to(
        &self,
        place: Handle<Place>,
        point: godot::prelude::Vector2,
        ingress: bool,
        freight: bool,
    ) -> Option<crate::simulation::economy::agents::tick::ManeuverPath> {
        use crate::simulation::economy::agents::tick::{MANEUVER_POINTS, ManeuverPath};
        use godot::prelude::Vector2;
        let p = self.place_handles.resolve(place)?;
        if freight && let Some(way) = self.dock_ways.get(&place) {
            let mut points = [Vector2::ZERO; MANEUVER_POINTS];
            let mut count = 0;
            let mut push = |[x, z]: [f32; 2]| {
                points[count] = Vector2::new(x, z);
                count += 1;
            };
            match (ingress, way.route_out.as_slice()) {
                (true, _) => {
                    push([point.x, point.y]);
                    way.route_in.as_slice().iter().copied().for_each(&mut push);
                }
                // A dock without an exit: the way in, backed out of.
                (false, []) => {
                    way.route_in.as_slice().iter().rev().copied().for_each(&mut push);
                    push([point.x, point.y]);
                }
                (false, out) => {
                    out.iter().copied().for_each(&mut push);
                    push([point.x, point.y]);
                }
            }
            return Some(ManeuverPath::Way { points, count });
        }
        if self.places.way[p] != ways::NO_WAY {
            // A long way (`PARK-25`): from the lane point in, or out to it reversed.
            let way = self.car_ways.points(self.places.way[p]);
            let count = way.len() + 1;
            let mut points = [Vector2::ZERO; MANEUVER_POINTS];
            for (i, &[x, z]) in way.iter().enumerate() {
                points[if ingress { i + 1 } else { way.len() - 1 - i }] = Vector2::new(x, z);
            }
            points[if ingress { 0 } else { count - 1 }] = point;
            return Some(ManeuverPath::Way { points, count });
        }
        let swept = self.places.path[p].map(|[x, z]| Vector2::new(x, z));
        let mut points = [point, swept[0], swept[1], swept[2], swept[3]];
        if !ingress {
            points.reverse();
        }
        Some(ManeuverPath::Bay(
            crate::simulation::economy::agents::tick::ParkingAccessPath { points, count: 5 },
        ))
    }

    /// The radius the bends of a manoeuvre into or out of `place` are drawn with (`PARK-29`,
    /// [`turns`]): a freight carrier's (`freight`, its trip's flag) or a car's;
    /// `None` for a kerbside place, whose manoeuvre is drawn as walked. The pose only. O(1).
    pub fn maneuver_turn_radius(&self, place: Handle<Place>, freight: bool) -> Option<f32> {
        let p = self.place_handles.resolve(place)?;
        if matches!(self.places.source[p], PlaceSource::Kerb { .. }) {
            return None;
        }
        Some(if freight {
            super::turns::FREIGHT_TURN_RADIUS_M
        } else {
            super::turns::CAR_TURN_RADIUS_M
        })
    }

    /// Whether a freight carrier leaving `dock` drives forward throughout (`PARK-21`): the dock
    /// has an authored way out to its exit gate that does not start in reverse. Otherwise it backs
    /// out: along its way in (`PARK-20`), or to where its way out turns round (`PARK-61`,
    /// [`Self::dock_backs_to`]). O(1).
    pub fn dock_leaves_forward(&self, dock: Handle<Place>) -> bool {
        self.dock_ways
            .get(&dock)
            .is_some_and(|way| !way.route_out.as_slice().is_empty() && way.back_to == 0)
    }

    /// The point of `dock`'s way out to which a freight carrier backs before it drives forward to
    /// the exit gate (`PARK-61`); 0 for every other dock. O(1).
    pub fn dock_backs_to(&self, dock: Handle<Place>) -> usize {
        self.dock_ways.get(&dock).map_or(0, |way| usize::from(way.back_to))
    }

    /// The stretch of its manoeuvre `path` ([`Self::maneuver_path`]) that yard trip `trip` drives
    /// now, and how far the path runs on past it: for a pull-out whose way out starts in reverse
    /// (`PARK-61`) the way to the point where reversing ends, then the way from there; for every
    /// other trip the whole path. O(1), a pull-out in reverse O(points).
    pub fn driven_stretch<'a>(
        &self,
        trip: &ParkingTrip,
        path: &'a [godot::prelude::Vector2],
    ) -> (&'a [godot::prelude::Vector2], f32) {
        if !trip.freight_gate || trip.phase != ParkingTripPhase::PullOut {
            return (path, 0.0);
        }
        match self.dock_backs_to(trip.source) {
            0 => (path, 0.0),
            turn if trip.backed_out => (&path[turn..], 0.0),
            turn => {
                let on = path[turn..].windows(2).map(|w| w[0].distance_to(w[1])).sum();
                (&path[..=turn], on)
            }
        }
    }

    /// Whether a freight carrier on yard trip `trip` faces against the way its access step
    /// leads it: tail first. Pulling into and standing in a dock it backs into (`PARK-23`), and
    /// pulling out of a dock it neither leaves by a way out (`PARK-21`) nor backed into, which it
    /// backs out of nose to the bay (`PARK-20`), all the way or, with a way out that starts in
    /// reverse, until that ends (`PARK-61`). The pose only: positions do not read it. O(1); a
    /// stage A dock's pull-out one lookup more than before, a pull-in or stand one emptiness
    /// test in a city without a backed-into dock.
    pub fn yard_pose_reversed(&self, trip: &ParkingTrip) -> bool {
        match trip.phase {
            _ if !trip.freight_gate => false,
            ParkingTripPhase::PullIn | ParkingTripPhase::AtDock => {
                self.dock_backs_in(trip.destination)
            }
            ParkingTripPhase::PullOut => {
                !trip.backed_out && !self.dock_leaves_forward(trip.source) && !self.dock_backs_in(trip.source)
            }
            _ => false,
        }
    }

    /// O(1) inspection of the independent car's current place.
    pub fn vehicle_place(&self, car: Handle<Vehicle>) -> Option<Handle<Place>> {
        self.vehicle_handles
            .resolve(car)
            .map(|v| self.vehicles.place[v])
            .filter(|p| !p.is_none())
    }

    /// O(1), releases custody after the borrower gets home; the car keeps its actual bay.
    pub fn finish_outing(&mut self, car: Handle<Vehicle>, borrower: AgentHandle) {
        if let Some(v) = self.vehicle_handles.resolve(car)
            && self.vehicles.borrower[v] == borrower
        {
            self.vehicles.borrower[v] = Handle::NONE;
            self.custody_changes.push(car);
        }
    }

    /// O(1) reservation proof; a removed destination invalidates the saved itinerary.
    pub fn trip_reserved(&self, car: Handle<Vehicle>, place: Handle<Place>) -> bool {
        self.vehicle_handles
            .resolve(car)
            .is_some_and(|v| self.vehicles.reserved[v] == place && !place.is_none())
    }
}

#[cfg(test)]
mod custody_tests {
    use super::*;

    // `has_car` is rewritten from these reports alone, so each write to a car's custody reports,
    // whatever other write happens to stand beside it in today's callers.
    #[test]
    fn every_custody_write_reports_its_car() {
        let mut parking = ParkingSystem::default();
        let bay = |x| Bay {
            identity: [0, 0],
            position: [x, 0.0, 0.0],
            path: [[x, 0.0]; 4],
            heading: 0.0,
            width: 2.5,
            length: 5.0,
        };
        let source = |anchor| PlaceSource::Building { building: 0, anchor };
        let (first, second) = (parking.add_place(source(0), bay(0.0)), parking.add_place(source(1), bay(20.0)));
        let car = parking.assign_household(1, crate::simulation::zoning::profiles::ZoneDensity::Low, [0.0; 2]);
        let driver = AgentHandle::from_parts(1, 0);
        let reports = |parking: &mut ParkingSystem, write: &dyn Fn(&mut ParkingSystem)| {
            parking.custody_changes.clear();
            write(parking);
            assert_eq!(parking.custody_changes, [car]);
        };
        reports(&mut parking, &|p| assert!(p.occupy(car, first)));
        reports(&mut parking, &|p| assert!(p.reserve(car, second)));
        reports(&mut parking, &|p| p.cancel_reservation(car));
        reports(&mut parking, &|p| assert!(p.reserve_trip(car, driver, second)));
        reports(&mut parking, &|p| p.set_moving(car, true));
        reports(&mut parking, &|p| assert!(p.release(car).is_some()));
        reports(&mut parking, &|p| p.finish_outing(car, driver));
    }

    #[test]
    fn one_borrower_reservation_conservation_and_handoff() {
        let mut parking = ParkingSystem::default();
        let bay = |x| Bay {
            identity: [0, 0],
            position: [x, 0.0, 0.0],
            path: [[x, 0.0]; 4],
            heading: 0.0,
            width: 2.5,
            length: 5.0,
        };
        let source = parking.add_place(
            PlaceSource::Building {
                building: 0,
                anchor: 0,
            },
            bay(0.0),
        );
        parking.fill_test_fleet();
        let car = parking.vehicle_handles.handle(0);
        let destination = parking.add_place(
            PlaceSource::Building {
                building: 0,
                anchor: 1,
            },
            bay(20.0),
        );
        let a = AgentHandle::from_parts(1, 0);
        let b = AgentHandle::from_parts(2, 0);
        assert!(parking.reserve_trip(car, a, destination));
        assert!(!parking.reserve_trip(car, b, destination));
        assert_eq!(parking.vehicle_place(car), Some(source));
        parking.build_dirty_chunks();
        let parked_count = |p: &ParkingSystem| {
            p.publications(true)
                .iter()
                .map(|(_, c)| c.cars())
                .sum::<usize>()
        };
        assert_eq!(parked_count(&parking), 1);
        parking.set_moving(car, true);
        parking.build_dirty_chunks();
        assert_eq!(
            parked_count(&parking) + usize::from(parking.vehicles.moving[0]),
            1
        );
        parking.release(car);
        assert!(parking.trip_reserved(car, destination));
        assert!(parking.occupy(car, destination));
        parking.set_moving(car, false);
        parking.build_dirty_chunks();
        assert_eq!(
            parked_count(&parking) + usize::from(parking.vehicles.moving[0]),
            1
        );
        assert!(!parking.available_to(car, b));
        let restored = ParkingSystem::load_json(&parking.save_json(|s| s).unwrap()).unwrap();
        assert_eq!(restored.vehicles.borrower[0], a);
        parking.finish_outing(car, a);
        assert!(parking.available_to(car, b));
    }
}

impl ParkingSystem {
    /// O(1) endpoint selection plus frontage projection; a deleted parking endpoint returns
    /// an invalid entrance so ordinary replan failure cannot fall back to a car-to-door leg.
    pub(crate) fn replan_entrance(
        &self,
        trip: ParkingTrip,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
        network: &crate::simulation::network::TransitNetwork,
        graph: &crate::simulation::network::graph::RegionGraph,
    ) -> Option<crate::simulation::buildings::allocator::BuildingEntrance> {
        match trip.phase {
            ParkingTripPhase::WalkToCar
            | ParkingTripPhase::PullOut
            | ParkingTripPhase::Drive
            | ParkingTripPhase::PullIn => Some(
                self.trip_entrance(trip, false, allocator, network, graph)
                    .unwrap_or_default(),
            ),
            // A carrier on its way to a freight gate keeps it; with the gate gone it plans to
            // the door, and the gate commit drops the flag (`PARK-20`). One on its way to the
            // kerb stop to wait for a dock plans to the stop (`PARK-36`).
            ParkingTripPhase::None | ParkingTripPhase::ToKerb if trip.freight_gate => {
                self.trip_entrance(trip, false, allocator, network, graph)
            }
            _ => None,
        }
    }
}

impl ParkingSystem {
    // Resident recovery uses the published walking catchment. The explicit foundation fleet
    // has no home building and retains its existing test-only Euclidean recovery policy.
    pub(super) fn home_place(&self, v: usize) -> Option<Handle<Place>> {
        let home = self.vehicles.home_building[v];
        if home == u64::MAX {
            self.nearest(self.vehicles.home[v])
        } else {
            self.first_free_candidate(home).map(|c| c.place)
        }
    }
}

impl ParkingSystem {
    /// O(1) stable borrower lookup; absent when the household car is free or unavailable.
    pub fn borrowed_by(&self, car: Handle<Vehicle>) -> Option<AgentHandle> {
        self.vehicle_handles
            .resolve(car)
            .map(|v| self.vehicles.borrower[v])
            .filter(|h| !h.is_none())
    }
}

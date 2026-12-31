// SPDX-License-Identifier: GPL-3.0-or-later

//! Who a city building's own vehicles fetch from their homes: a cemetery's hearses its dead
//! (`ECON-74`, `docs/economy.md#cemeteries-econ-74`), a hospital's ambulances its patients (`CIV-04`).
//!
//! The building, their base, has as many vehicles as loading bays, each belonging to one. A vehicle
//! drives from its bay to the home and back into it in traffic, as a delivery van does, and nothing
//! polls it: it is sent and checked by its base's owner, who also says what a fetch that ended
//! means ([`Fetches::check`], [`Fetches::give_up`]).

use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{AgentHandle, AgentSystem, fetch_base, fetch_trip};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parking::ParkingSystem;

/// Somebody to be fetched from a home.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fetch<T> {
    /// The building they are fetched from.
    pub home: Handle<Building>,
    /// Who it is, as the base knows them.
    pub who: T,
    /// The vehicle out for them, or none while they wait.
    pub vehicle: AgentHandle,
    /// The loading bay that vehicle belongs to, by the asset's anchor; 0 while they wait.
    pub bay: u32,
}

/// How a fetch ended at a check of its vehicle.
pub(super) struct Ended<T> {
    pub(super) who: T,
    /// Whether they are at the base; else there was no road back.
    pub(super) brought: bool,
}

/// The bases of one kind whose vehicles at home, or whatever else is drawn from them, may have
/// changed since the last snapshot, each once; the snapshot shows them and no other
/// (`SimCore::show_changed_yards`). Never saved.
#[derive(Clone, Debug, Default)]
pub(super) struct Changed(Vec<Handle<Building>>);

impl Changed {
    /// Notes `base`. O(noted).
    pub(super) fn mark(&mut self, base: Handle<Building>) {
        if !self.0.contains(&base) {
            self.0.push(base);
        }
    }

    /// One noted, no longer so, or none. O(1).
    pub(super) fn take(&mut self) -> Option<Handle<Building>> {
        self.0.pop()
    }
}

// What waits to be drawn is no state of the city.
impl PartialEq for Changed {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Changed {}

/// The open fetches of one base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Fetches<T> {
    vehicle_type: u8,
    /// In their order: those with a vehicle out come first, and the first waiting is sent next.
    pub(super) open: Vec<Fetch<T>>,
}

impl<T: Copy> Fetches<T> {
    pub(super) fn new(vehicle_type: u8, open: Vec<Fetch<T>>) -> Self {
        Self { vehicle_type, open }
    }

    /// `who` waits at `home`, behind all others; the owner sends for them ([`Self::send`]).
    pub(super) fn ask(&mut self, home: Handle<Building>, who: T) {
        self.open.push(Fetch { home, who, vehicle: AgentHandle::NONE, bay: 0 });
    }

    /// The fetches with a vehicle out. O(1) each.
    pub(super) fn out(&self) -> impl Iterator<Item = &Fetch<T>> {
        self.open.iter().take_while(|fetch| !fetch.vehicle.is_none())
    }

    /// Whether the vehicle of the loading bay `bay` is at home. O(vehicles out).
    pub(super) fn at_home(&self, bay: u32) -> bool {
        !self.out().any(|fetch| fetch.bay == bay)
    }

    /// The loading bay `vehicle` belongs to, or none for one that is not out from here. O(vehicles
    /// out).
    pub(super) fn bay_of(&self, vehicle: AgentHandle) -> Option<u32> {
        self.out().find(|fetch| fetch.vehicle == vehicle).map(|fetch| fetch.bay)
    }

    /// Sends a vehicle of the building `base` for the first waiting fetch while one is at home: that
    /// of the first bay, of those the building has published, whose vehicle is not out. One no
    /// vehicle can reach is given up at once and told to `given_up`; the last `left` are not sent
    /// for. Returns whether anything changed. O(bays × vehicles out) and one route plan a fetch sent
    /// or given up.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn send(
        &mut self,
        base: usize,
        left: usize,
        agents: &mut AgentSystem,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        mut given_up: impl FnMut(T, &mut AgentSystem),
    ) -> bool {
        let mut out = self.out().count();
        let mut changed = false;
        let handle = allocator.building_handles.handle(base);
        while out + left < self.open.len() {
            // Held only by a vehicle whose own bay went under it.
            let at_home = parking.building_docks(handle.to_bits()).find_map(|dock| {
                let bay = parking.dock_anchor(dock)?;
                (self.at_home(bay) && !agents.holds_freight_dock(parking.dock_holder(dock), dock))
                    .then_some((dock, bay))
            });
            let Some((dock, bay)) = at_home else {
                break;
            };
            let home = allocator.building_handles.resolve(self.open[out].home);
            let vehicle = home.and_then(|home| {
                agents.spawn_city_carrier_in_dock(
                    fetch_trip(handle),
                    self.vehicle_type,
                    base,
                    Some(dock),
                    home,
                    parking,
                    allocator,
                    network,
                    graph,
                )
            });
            if let Some(vehicle) = vehicle {
                let fetch = &mut self.open[out];
                (fetch.vehicle, fetch.bay) = (agents.agent_handle(vehicle), bay);
                out += 1;
            } else {
                given_up(self.open.remove(out).who, agents);
            }
            changed = true;
        }
        changed
    }

    /// One check of `vehicle` of the building `base` where a leg of its trip ended: at the home it
    /// turns back to its own bay, or the fetch has ended without a road back; standing at its base
    /// it has ended too, and either way the vehicle is off the road and at home again. None for one
    /// still on its way, waiting at the gate for a bay, or without a fetch here. O(open fetches) plus
    /// a route plan.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn check(
        &mut self,
        vehicle: AgentHandle,
        base: usize,
        agents: &mut AgentSystem,
        parking: &ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<Ended<T>> {
        let i = agents.resolve_agent(vehicle)?;
        let at = self.out().position(|fetch| fetch.vehicle == vehicle)?;
        let home = (allocator.building_handles.resolve(self.open[at].home))
            .filter(|&home| agents.freight_carrier_stands_at(i, home, false, allocator));
        if let Some(home) = home {
            if agents.route_freight_carrier_building_to_building(
                i, home, base, allocator, network, graph,
            ) {
                self.name_bays(allocator.building_handles.handle(base), agents, parking);
                return None;
            }
        } else if !agents.freight_carrier_stands_at(i, base, false, allocator) {
            return None;
        }
        remove_vehicle(vehicle, agents);
        Some(Ended { who: self.open.remove(at).who, brought: home.is_none() })
    }

    /// Names each vehicle on its way back to `base` the dock of its own bay, as published now; one
    /// whose bay is no more takes a free dock at the gate as any truck. O(vehicles out × bays).
    pub(super) fn name_bays(
        &self,
        base: Handle<Building>,
        agents: &mut AgentSystem,
        parking: &ParkingSystem,
    ) {
        let base = base.to_bits();
        for fetch in self.out() {
            let mut docks = parking.building_docks(base);
            let dock = docks.find(|&dock| parking.dock_anchor(dock) == Some(fetch.bay));
            if let Some(i) = agents.resolve_agent(fetch.vehicle)
                && agents.parking_trip[i].target == base
            {
                agents.name_dock_ahead(i, dock.unwrap_or(Handle::NONE));
            }
        }
    }

    /// Gives up the fetches for which `ends` holds, their vehicles taken off the road, and tells
    /// each to `given_up`. Returns whether there were any. O(open fetches).
    pub(super) fn give_up(
        &mut self,
        agents: &mut AgentSystem,
        ends: impl Fn(&Fetch<T>) -> bool,
        mut given_up: impl FnMut(T, &mut AgentSystem),
    ) -> bool {
        let before = self.open.len();
        self.open.retain(|fetch| {
            let ends = ends(fetch);
            if ends {
                remove_vehicle(fetch.vehicle, agents);
                given_up(fetch.who, agents);
            }
            !ends
        });
        self.open.len() != before
    }
}

/// The building whose vehicle `vehicle` is, or none for any other agent or one that is gone. O(1).
pub(super) fn base_of(
    vehicle: AgentHandle,
    agents: &AgentSystem,
    allocator: &BuildingAllocator,
) -> Option<usize> {
    let i = agents.resolve_agent(vehicle)?;
    allocator.building_handles.resolve(fetch_base(agents.freight_shipment_id[i])?)
}

/// Whether `building`'s asset is a city service of the class `class`. O(1).
pub(super) fn serves_as(allocator: &BuildingAllocator, building: usize, class: &str) -> bool {
    let asset = &allocator.buildings[building].asset_id;
    allocator.registry.is_city_service_asset(asset)
        && allocator.registry.service_class(asset).map(str::trim) == Some(class)
}

// Takes `vehicle` off the road, if it is there.
fn remove_vehicle(vehicle: AgentHandle, agents: &mut AgentSystem) {
    if let Some(i) = agents.resolve_agent(vehicle) {
        agents.remove_freight_carrier(i, agents.freight_shipment_id[i]);
    }
}

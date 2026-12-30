// SPDX-License-Identifier: GPL-3.0-or-later

//! The graves of the city's cemeteries (`ECON-74`, `docs/economy.md#cemeteries-econ-74`): a death
//! takes a grave of the nearest yard with a free one and holds it for [`GRAVE_REST_DAYS`] days;
//! with no free grave it counts as buried outside the city. Burials move no money: the city pays
//! a cemetery's workers and electricity, as a utility's.
//!
//! A cemetery with loading bays has as many hearses, each belonging to one bay. Each burial there
//! leaves a fetch: a hearse drives from its bay to the home and back into it in traffic, as a
//! delivery van does, and nothing polls it.
//! A body not fetched by the end of the day after the death is buried outside the city and its
//! grave is free again.
//!
//! The graves and the hearses at home are drawn from the yards: each change marks its yard, and
//! the snapshot shows the marked ones ([`Graveyards::take_changed`]).

use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::handles::Handle;
use crate::simulation::economy::agents::{
    AgentHandle, AgentSystem, VEHICLE_HEARSE, hearse_cemetery, hearse_trip,
};
use crate::simulation::network::TransitNetwork;
pub use metrum_rise_sim::simulation::economy::graveyards::CEMETERY_SERVICE_CLASS;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parking::ParkingSystem;
use std::collections::HashMap;

mod player;

pub use player::LeftBecause;

/// Days a grave is taken: one buried on day `d` is free again from the start of day `d` + 25.
pub(crate) const GRAVE_REST_DAYS: usize = 25;

/// A body to be fetched from its home to the cemetery that holds its grave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fetch {
    /// The building the resident lived in.
    pub home: Handle<Building>,
    /// The day of the death.
    pub death_day: u32,
    /// The hearse out for it, or none while it waits.
    pub hearse: AgentHandle,
    /// The loading bay that hearse belongs to, by the asset's anchor; 0 while the fetch waits.
    pub bay: u32,
}

/// One cemetery's graves and fetches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Yard {
    /// The cemetery's building index.
    pub building: usize,
    // Its handle, none until [`Graveyards::refresh`].
    handle: Handle<Building>,
    /// Graves taken, by the day of the burial modulo [`GRAVE_REST_DAYS`]. Saved.
    pub ring: [u16; GRAVE_REST_DAYS],
    // The open fetches in the order of the deaths, so those with a hearse out come first: the
    // oldest waiting is sent next. Each has its grave in the ring, so there are never more than
    // the graves, which they have room for. Saved.
    fetches: Vec<Fetch>,
    // The one the player has (`player`), its grave in the ring as theirs.
    carried: Option<Fetch>,
    // The ring's sum.
    used: u32,
    // What the asset's beds hold (`AssetRegistry::graves`), at most `GRAVES_MAX`, so no ring entry
    // overflows; 0 while the asset is missing.
    graves: u32,
}

impl Yard {
    /// The saved row of `building` and its fetches in order, its graves unknown until
    /// [`Graveyards::refresh`].
    pub(crate) fn restore(
        building: usize,
        ring: [u16; GRAVE_REST_DAYS],
        fetches: Vec<Fetch>,
    ) -> Self {
        let used = ring.iter().map(|&taken| u32::from(taken)).sum();
        Self { building, handle: Handle::NONE, ring, fetches, carried: None, used, graves: 0 }
    }

    /// The open fetches, oldest death first; those with a hearse out come first.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fetches(&self) -> &[Fetch] {
        &self.fetches
    }

    /// Bodies not in their graves yet, of the graves taken. O(1).
    pub fn open_fetches(&self) -> usize {
        self.fetches.len() + usize::from(self.carried.is_some())
    }

    /// Whether the hearse of the loading bay `bay` is at home. O(hearses out).
    pub fn hearse_at_home(&self, bay: u32) -> bool {
        !self.out().any(|fetch| fetch.bay == bay)
    }

    // The fetches with a hearse out. O(1) each.
    fn out(&self) -> impl Iterator<Item = &Fetch> {
        self.fetches.iter().take_while(|fetch| !fetch.hearse.is_none())
    }

    /// Graves taken now. O(1).
    pub fn used(&self) -> u32 {
        self.used
    }

    /// Hearses on the road. O(hearses out).
    pub fn hearses_out(&self) -> usize {
        self.out().count()
    }

    /// Of those who died the day before `day`, today, the ones who have a grave here. O(1).
    pub fn buried_yesterday(&self, day: u32) -> u32 {
        u32::from(self.ring[(day as usize + GRAVE_REST_DAYS - 1) % GRAVE_REST_DAYS])
    }

    /// Graves whose 25 days end as the day after `day`, today, starts. O(1).
    pub fn free_tomorrow(&self, day: u32) -> u32 {
        u32::from(self.ring[(day as usize + 1) % GRAVE_REST_DAYS])
    }

    /// Graves the yard holds. O(1).
    pub fn graves(&self) -> u32 {
        self.graves
    }

    fn read_graves(&mut self, allocator: &BuildingAllocator) {
        self.handle = allocator.building_handles.handle(self.building);
        let asset = &allocator.buildings[self.building].asset_id;
        self.graves = allocator.registry.graves(asset);
        self.fetches.reserve((self.graves as usize).saturating_sub(self.open_fetches()));
    }

    // Sends a hearse for the oldest waiting fetch while one is at home: that of the first bay, of
    // those the cemetery has published, whose hearse is not out. A body no hearse can reach is
    // given up at once; one left for the player (`left_from`) waits. Returns how many were, and whether anything changed. O(bays × hearses out)
    // and one route plan a fetch sent or given up.
    fn send_hearses(
        &mut self,
        agents: &mut AgentSystem,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
        left_from: Option<u32>,
    ) -> (u32, bool) {
        let first = self.out().count();
        let (mut out, mut given_up) = (first, 0);
        let cemetery = allocator.building_handles.handle(self.building);
        while out < self.fetches.len() && !self.leaves_for_player(out, left_from) {
            // Held only by a hearse whose own bay went under it.
            let at_home = parking.building_docks(cemetery.to_bits()).find_map(|dock| {
                let bay = parking.dock_anchor(dock)?;
                (self.hearse_at_home(bay) && !agents.holds_freight_dock(parking.dock_holder(dock), dock))
                    .then_some((dock, bay))
            });
            let Some((dock, bay)) = at_home else {
                break;
            };
            let home = allocator.building_handles.resolve(self.fetches[out].home);
            let hearse = home.and_then(|home| {
                agents.spawn_city_carrier_in_dock(
                    hearse_trip(cemetery),
                    VEHICLE_HEARSE,
                    self.building,
                    Some(dock),
                    home,
                    parking,
                    allocator,
                    network,
                    graph,
                )
            });
            if let Some(hearse) = hearse {
                let fetch = &mut self.fetches[out];
                (fetch.hearse, fetch.bay) = (agents.agent_handle(hearse), bay);
                out += 1;
            } else {
                let fetch = self.fetches.remove(out);
                free_grave(&mut self.ring, &mut self.used, fetch.death_day);
                given_up += 1;
            }
        }
        (given_up, given_up > 0 || out > first)
    }

    // Names each hearse on its way home the dock of its own bay, as published now; one whose bay
    // is no more takes a free dock at the gate as any truck. O(hearses out × bays).
    fn name_bays(&self, agents: &mut AgentSystem, parking: &ParkingSystem) {
        let cemetery = self.handle.to_bits();
        for fetch in self.out() {
            let mut docks = parking.building_docks(cemetery);
            let dock = docks.find(|&dock| parking.dock_anchor(dock) == Some(fetch.bay));
            if let Some(i) = agents.resolve_agent(fetch.hearse)
                && agents.parking_trip[i].target == cemetery
            {
                agents.name_dock_ahead(i, dock.unwrap_or(Handle::NONE));
            }
        }
    }
}

// Notes `cemetery` as changed, once. O(marked).
fn mark(changed: &mut Vec<Handle<Building>>, cemetery: Handle<Building>) {
    if !changed.contains(&cemetery) {
        changed.push(cemetery);
    }
}

// Frees the grave a body that is not fetched took on `death_day`. A fetch lives two days at most,
// or with the player no longer than its grave, so its count still stands in the ring.
fn free_grave(ring: &mut [u16; GRAVE_REST_DAYS], used: &mut u32, death_day: u32) {
    ring[death_day as usize % GRAVE_REST_DAYS] -= 1;
    *used -= 1;
}

// Takes `hearse` off the road, if it is there.
fn remove_hearse(hearse: AgentHandle, agents: &mut AgentSystem) {
    if let Some(i) = agents.resolve_agent(hearse) {
        agents.remove_freight_carrier(i, agents.freight_shipment_id[i]);
    }
}

/// Every cemetery's graves and the deaths that found none.
#[derive(Clone, Debug, Default)]
pub struct Graveyards {
    // One a placed cemetery, in building index order.
    yards: Vec<Yard>,
    /// Deaths buried outside the city because no yard had a free grave, today and yesterday.
    /// Saved.
    pub outside_full: [u32; 2],
    /// Deaths buried outside the city because no hearse brought the body in time or could reach
    /// the home, or because the home or the cemetery was removed first, today and yesterday.
    /// Saved.
    pub outside_not_fetched: [u32; 2],
    /// Yesterday's dead with a grave in the city as the day closed, for the households' happiness
    /// (`CIV-03`): a body given up later counts among today's outside. Saved.
    pub buried_at_close: u32,
    // The cemeteries whose graves shown or hearses at home may have changed since the last
    // snapshot; never saved.
    changed: Vec<Handle<Building>>,
    // Today while a body is left for the player, and why one is (`player`); never saved.
    left_from: Option<u32>,
    left_because: [bool; 2],
}

// What waits to be drawn is no state of the city.
impl PartialEq for Graveyards {
    fn eq(&self, other: &Self) -> bool {
        (&self.yards, self.outside_full, self.outside_not_fetched, self.buried_at_close)
            == (&other.yards, other.outside_full, other.outside_not_fetched, other.buried_at_close)
    }
}

impl Graveyards {
    /// Saved rows, in building index order, and outside counts.
    pub(crate) fn restore(
        yards: Vec<Yard>,
        outside_full: [u32; 2],
        outside_not_fetched: [u32; 2],
    ) -> Self {
        debug_assert!(yards.is_sorted_by(|a, b| a.building < b.building));
        Self { yards, outside_full, outside_not_fetched, ..Self::default() }
    }

    /// Notes the building `cemetery` as changed: its grave rows or its docks were made anew.
    /// O(marked).
    pub fn mark(&mut self, cemetery: Handle<Building>) {
        mark(&mut self.changed, cemetery);
    }

    /// A cemetery that changed since it was last taken, or none. O(1).
    pub fn take_changed(&mut self) -> Option<Handle<Building>> {
        self.changed.pop()
    }

    /// The yard of `building`, or none. O(log yards).
    pub fn yard(&self, building: usize) -> Option<&Yard> {
        let at = self.yards.binary_search_by_key(&building, |yard| yard.building).ok()?;
        Some(&self.yards[at])
    }

    /// The docks of `building` were published anew: if it is a cemetery, its hearses at home stand
    /// in the new ones and those on their way back are named theirs. O(log yards + hearses out ×
    /// bays).
    pub fn docks_published(
        &mut self,
        building: usize,
        agents: &mut AgentSystem,
        parking: &ParkingSystem,
    ) {
        if let Some(yard) = self.yard(building) {
            yard.name_bays(agents, parking);
            let handle = yard.handle;
            self.mark(handle);
        }
    }

    /// The loading bay the hearse `hearse` of the cemetery `building` belongs to, by its anchor.
    /// O(log yards + hearses of the yard).
    pub fn bay_of(&self, building: usize, hearse: AgentHandle) -> Option<u32> {
        self.yard(building)?.out().find(|fetch| fetch.hearse == hearse).map(|fetch| fetch.bay)
    }

    /// Of those who died the day before `day`, today, the ones who have a grave in the city.
    /// O(yards).
    pub fn buried_yesterday(&self, day: u32) -> u32 {
        self.yards.iter().map(|yard| yard.buried_yesterday(day)).sum()
    }

    /// What the city's two daily warnings count on `day`: yesterday's burials outside the city for
    /// want of a free grave, and those of bodies not fetched. Both 0 in a city without a cemetery;
    /// the first is also 0 while no grave was taken before today, as the first cemetery is just
    /// built and those deaths had none to go to. O(1), or O(yards) on such a day.
    pub fn warnings(&self, day: u32) -> [u32; 2] {
        let (full, not_fetched) = (self.outside_full[1], self.outside_not_fetched[1]);
        let today = day as usize % GRAVE_REST_DAYS;
        let in_use = |yard: &Yard| yard.used > u32::from(yard.ring[today]);
        [
            if full > 0 && self.yards.iter().any(in_use) { full } else { 0 },
            if self.yards.is_empty() { 0 } else { not_fetched },
        ]
    }

    /// The yards in building index order.
    pub fn yards(&self) -> &[Yard] {
        &self.yards
    }

    /// Gives `building`, just placed or put back by an undo, an empty yard if it is a cemetery.
    /// O(yards) plus the asset's grave plan.
    pub fn place(&mut self, building: usize, allocator: &BuildingAllocator) {
        if is_cemetery(allocator, building)
            && let Err(at) = self.yards.binary_search_by_key(&building, |yard| yard.building)
        {
            let mut yard = Yard::restore(building, [0; GRAVE_REST_DAYS], Vec::new());
            yard.read_graves(allocator);
            mark(&mut self.changed, yard.handle);
            self.yards.insert(at, yard);
        }
    }

    /// Reads every yard's graves again after a load or a change of the asset registry, and gives
    /// a yard to a building that became a cemetery with it. O(buildings) registry lookups.
    pub fn refresh(&mut self, allocator: &BuildingAllocator) {
        for yard in &mut self.yards {
            yard.read_graves(allocator);
            mark(&mut self.changed, yard.handle);
        }
        for building in 0..allocator.buildings.len() {
            self.place(building, allocator);
        }
    }

    /// Gives up every open fetch of `building` (its handle `handle`), which is about to be
    /// removed, as the cemetery or as the home, with the hearses out for them. The cemetery's next
    /// burial, return or day close sends a hearse freed so. O(yards + open fetches).
    pub fn give_up_building(
        &mut self,
        building: usize,
        handle: Handle<Building>,
        agents: &mut AgentSystem,
    ) {
        let given_up = &mut self.outside_not_fetched[0];
        for Yard { building: cemetery, handle: yard, ring, fetches, carried, used, .. } in &mut self.yards {
            // The player may have it out of its home already.
            if *cemetery == building
                && let Some(fetch) = carried.take()
            {
                free_grave(ring, used, fetch.death_day);
                *given_up += 1;
            }
            let open = fetches.len();
            fetches.retain(|fetch| {
                if *cemetery != building && fetch.home != handle {
                    return true;
                }
                remove_hearse(fetch.hearse, agents);
                free_grave(ring, used, fetch.death_day);
                *given_up += 1;
                false
            });
            if fetches.len() < open {
                mark(&mut self.changed, *yard);
            }
        }
    }

    /// Drops the yard of `building`, which is being removed. O(yards).
    pub fn remove(&mut self, building: usize) {
        self.yards.retain(|yard| yard.building != building);
    }

    /// Follows the building indices of `mapping`, old to new. O(yards), sorted again only when
    /// one moved.
    pub(crate) fn remap(&mut self, mapping: &HashMap<usize, usize>) {
        let mut moved = false;
        for yard in &mut self.yards {
            if let Some(&new) = mapping.get(&yard.building) {
                yard.building = new;
                moved = true;
            }
        }
        if moved {
            self.yards.sort_unstable_by_key(|yard| yard.building);
        }
    }

    /// Buries a resident of the building `home` who died on `day`: in the yard with a free grave
    /// nearest the home in a straight line, ties to the lower building index; one without a home
    /// in the first yard with a free grave. The body is to be fetched, if there is a home and the
    /// cemetery has a bay for a hearse; the caller sends it ([`Self::send_hearses`]). Returns the
    /// yard's building, or none when every grave is taken and the death counts as buried outside.
    /// O(yards), no allocation.
    pub fn bury(
        &mut self,
        home: usize,
        day: u32,
        allocator: &BuildingAllocator,
        parking: &ParkingSystem,
    ) -> Option<usize> {
        let handle = allocator.building_handles.handle(home);
        let position = |building: usize| {
            let building = allocator.buildings.get(building)?;
            Some([building.center_x, building.center_y])
        };
        let home = position(home);
        let mut nearest: Option<(f32, usize)> = None;
        for (index, yard) in self.yards.iter().enumerate() {
            if yard.used >= yard.graves {
                continue;
            }
            let distance = match (home, position(yard.building)) {
                (Some([x, y]), Some([yard_x, yard_y])) => (yard_x - x).powi(2) + (yard_y - y).powi(2),
                _ => 0.0,
            };
            if nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, index));
            }
        }
        let Some((_, index)) = nearest else {
            self.outside_full[0] += 1;
            return None;
        };
        let yard = &mut self.yards[index];
        yard.ring[day as usize % GRAVE_REST_DAYS] += 1;
        yard.used += 1;
        let cemetery = allocator.building_handles.handle(yard.building);
        if !handle.is_none() && parking.building_docks(cemetery.to_bits()).next().is_some() {
            let hearse = AgentHandle::NONE;
            yard.fetches.push(Fetch { home: handle, death_day: day, hearse, bay: 0 });
        }
        mark(&mut self.changed, yard.handle);
        Some(yard.building)
    }

    /// Takes `graves` more graves of the yard of `building`, in equal numbers for each of the 24
    /// days before `day`, today, as if their bodies were fetched long ago: a scene's cemetery in
    /// use. False, and nothing taken, without a yard or that many free graves. O(log yards).
    pub fn fill(&mut self, building: usize, graves: u32, day: u32) -> bool {
        let Ok(at) = self.yards.binary_search_by_key(&building, |yard| yard.building) else {
            return false;
        };
        let yard = &mut self.yards[at];
        if yard.used + graves > yard.graves {
            return false;
        }
        let days = GRAVE_REST_DAYS as u32 - 1;
        for back in 1..=days {
            // The first days take what the equal share leaves over.
            let taken = graves / days + u32::from(back <= graves % days);
            let slot = (day as usize + GRAVE_REST_DAYS - back as usize) % GRAVE_REST_DAYS;
            yard.ring[slot] += taken as u16;
        }
        yard.used += graves;
        mark(&mut self.changed, yard.handle);
        true
    }

    /// Sends the hearses at home, each for its cemetery's oldest waiting fetch. O(yards + bays ×
    /// hearses out of those with one waiting) plus one route plan a fetch sent, or given up for want
    /// of a route.
    pub fn send_hearses(
        &mut self,
        agents: &mut AgentSystem,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        for yard in &mut self.yards {
            let (given_up, changed) = yard.send_hearses(agents, parking, allocator, network, graph, self.left_from);
            self.outside_not_fetched[0] += given_up;
            if changed {
                mark(&mut self.changed, yard.handle);
            }
        }
    }

    /// One check of `hearse` where a leg of its trip ended: at the home it turns back to its own
    /// bay with the body, or gives the fetch up without a road back; standing at its
    /// cemetery it is done, and the next waiting fetch is sent. Nothing for one still on its way,
    /// waiting at the gate for a bay, or gone. O(log yards + hearses of the yard) plus a route
    /// plan.
    pub fn check_hearse(
        &mut self,
        hearse: AgentHandle,
        agents: &mut AgentSystem,
        parking: &mut ParkingSystem,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        let Some(i) = agents.resolve_agent(hearse) else {
            return;
        };
        let yard = hearse_cemetery(agents.freight_shipment_id[i])
            .and_then(|cemetery| allocator.building_handles.resolve(cemetery))
            .and_then(|cemetery| {
                self.yards.binary_search_by_key(&cemetery, |yard| yard.building).ok()
            });
        let Some(yard) = yard.map(|at| &mut self.yards[at]) else {
            return;
        };
        let Some(at) = yard.out().position(|fetch| fetch.hearse == hearse) else {
            return;
        };
        let fetch = yard.fetches[at];
        let home = allocator.building_handles.resolve(fetch.home);
        if let Some(home) = home
            && agents.freight_carrier_stands_at(i, home, false, allocator)
        {
            if agents.route_freight_carrier_building_to_building(
                i,
                home,
                yard.building,
                allocator,
                network,
                graph,
            ) {
                yard.name_bays(agents, parking);
                return;
            }
            free_grave(&mut yard.ring, &mut yard.used, fetch.death_day);
            self.outside_not_fetched[0] += 1;
        } else if !agents.freight_carrier_stands_at(i, yard.building, false, allocator) {
            return;
        }
        yard.fetches.remove(at);
        remove_hearse(hearse, agents);
        let (given_up, _) = yard.send_hearses(agents, parking, allocator, network, graph, self.left_from);
        self.outside_not_fetched[0] += given_up;
        mark(&mut self.changed, yard.handle);
    }

    /// The city's day close as `day` starts, before its first burial: each fetch still open at the
    /// end of the day after its death is given up, its hearse taken off the road; the graves taken
    /// 25 days ago are free and today's outside counts become yesterday's. The caller then sends
    /// the hearses that freed. O(yards + open fetches).
    pub fn close_day(&mut self, day: u32, agents: &mut AgentSystem) {
        for yard in &mut self.yards {
            let open = yard.fetches.len();
            // Not always in the order of the deaths: the player may have given an old one back.
            yard.fetches.retain(|fetch| {
                let late = fetch.death_day + 1 < day;
                if late {
                    remove_hearse(fetch.hearse, agents);
                    free_grave(&mut yard.ring, &mut yard.used, fetch.death_day);
                }
                !late
            });
            let late = open - yard.fetches.len();
            self.outside_not_fetched[0] += late as u32;
            yard.carried = yard.carried.filter(|fetch| fetch.death_day + GRAVE_REST_DAYS as u32 > day);
            let freed = std::mem::take(&mut yard.ring[day as usize % GRAVE_REST_DAYS]);
            yard.used -= u32::from(freed);
            if late > 0 || freed > 0 {
                mark(&mut self.changed, yard.handle);
            }
        }
        self.left_from = self.left_from.map(|_| day);
        self.outside_full = [0, self.outside_full[0]];
        self.outside_not_fetched = [0, self.outside_not_fetched[0]];
        self.buried_at_close = self.buried_yesterday(day);
    }

    /// Yesterday's dead as the day closed (`CIV-03`): those buried outside the city, for whatever
    /// reason and also without any cemetery, and all of them. O(1).
    pub fn dead_of_yesterday(&self) -> [u32; 2] {
        let outside = self.outside_full[1] + self.outside_not_fetched[1];
        [outside, outside + self.buried_at_close]
    }
}

// Whether `building`'s asset is a city service of the cemetery class. O(1).
fn is_cemetery(allocator: &BuildingAllocator, building: usize) -> bool {
    let asset = &allocator.buildings[building].asset_id;
    allocator.registry.is_city_service_asset(asset)
        && allocator.registry.service_class(asset).map(str::trim) == Some(CEMETERY_SERVICE_CLASS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::buildings::allocator::indexed_test_building;
    use crate::simulation::zoning::ZoneType;

    // A building at each `(x, y)` and a yard of `graves` at each of `yards`' buildings.
    fn world(at: &[(f32, f32)], yards: &[(usize, u32)]) -> (BuildingAllocator, Graveyards) {
        let mut allocator = BuildingAllocator::new();
        for &(x, y) in at {
            let mut building = indexed_test_building("test:any".into(), ZoneType::None, 0);
            (building.center_x, building.center_y) = (x, y);
            allocator.buildings.push(building);
        }
        let yards = (yards.iter())
            .map(|&(building, graves)| Yard {
                graves,
                ..Yard::restore(building, [0; GRAVE_REST_DAYS], Vec::new())
            })
            .collect();
        (allocator, Graveyards::restore(yards, [0; 2], [0; 2]))
    }

    fn used(graveyards: &Graveyards) -> Vec<(usize, u32)> {
        (graveyards.yards().iter()).map(|yard| (yard.building, yard.used())).collect()
    }

    // Two yards fill each from its own side, a tie goes to the lower building index, a full yard
    // sends its dead to the other, and only a death that finds both full counts as outside. A
    // resident without a home takes the first yard with room. No burial allocates: the rows stay
    // where they are.
    #[test]
    fn a_death_takes_the_nearest_free_grave() {
        // Homes at 0, 100, 200 and 90 m, yards at 0 and 200 m.
        let at = [(0.0, 0.0), (100.0, 0.0), (200.0, 0.0), (90.0, 0.0), (200.0, 9.0), (0.0, 9.0)];
        let (allocator, mut graveyards) = world(&at, &[(4, 3), (5, 3)]);
        let rows = graveyards.yards.as_ptr();
        let parking = ParkingSystem::default();
        let mut bury = |home: usize| graveyards.bury(home, 7, &allocator, &parking);
        assert_eq!([bury(0), bury(2), bury(3)], [Some(5), Some(4), Some(5)]);
        assert_eq!(bury(1), Some(4), "as near to both");
        assert_eq!(bury(usize::MAX), Some(4), "no home");
        assert_eq!(bury(2), Some(5), "its own is full");
        assert_eq!([bury(0), bury(usize::MAX)], [None, None]);
        assert_eq!((used(&graveyards), graveyards.outside_full), (vec![(4, 3), (5, 3)], [2, 0]));
        assert_eq!(rows, graveyards.yards.as_ptr());
        graveyards.close_day(8, &mut AgentSystem::new());
        assert_eq!(graveyards.outside_full, [0, 2]);
    }

    // One burial a day in a yard of 30: a grave taken on day `d` counts to the end of day `d` + 24
    // and is free as day `d` + 25 starts, so the yard never holds more than 25.
    #[test]
    fn a_grave_is_free_again_on_the_twenty_fifth_day() {
        let (allocator, mut graveyards) = world(&[(0.0, 0.0), (0.0, 9.0)], &[(1, 30)]);
        let (parking, mut agents) = (ParkingSystem::default(), AgentSystem::new());
        for day in 40..70_u32 {
            graveyards.close_day(day, &mut agents);
            graveyards.bury(0, day, &allocator, &parking);
            assert_eq!(used(&graveyards), [(1, (day - 39).min(25))], "day {day}");
        }
        for day in 70..=94 {
            graveyards.close_day(day, &mut agents);
            assert_eq!(used(&graveyards), [(1, 94 - day)], "day {day}");
        }
        assert_eq!(graveyards.outside_full, [0; 2]);
    }

    // What the player reads of a yard: yesterday's burials and the graves the next close frees, a
    // body given up counted in neither, equal what the days bring for sixty days.
    #[test]
    fn the_graves_told_for_tomorrow_are_those_the_close_frees() {
        let (allocator, mut graveyards) = world(&[(0.0, 0.0), (0.0, 9.0)], &[(1, 200)]);
        let (parking, mut agents) = (ParkingSystem::default(), AgentSystem::new());
        let mut told = 0;
        for day in 40..100_u32 {
            let before = graveyards.yards[0].used();
            graveyards.close_day(day, &mut agents);
            let yard = &graveyards.yards[0];
            assert_eq!(before - yard.used(), told, "day {day}");
            let buried = |day: u32| if day < 40 { 0 } else { day % 4 + 1 };
            assert_eq!(yard.buried_yesterday(day), buried(day - 1), "day {day}");
            assert_eq!(graveyards.buried_yesterday(day), buried(day - 1));
            // One more than stay: its fetch is given up.
            for _ in 0..=buried(day) {
                graveyards.bury(0, day, &allocator, &parking);
            }
            let Yard { ring, used, .. } = &mut graveyards.yards[0];
            free_grave(ring, used, day);
            told = graveyards.yards[0].free_tomorrow(day);
            assert_eq!(told, if day < 64 { 0 } else { buried(day - 24) }, "day {day}");
        }
    }

    // A scene's graves lie on the 24 days before today and leave day by day; too many are refused.
    #[test]
    fn a_filled_yard_empties_within_twenty_five_days() {
        let (_, mut graveyards) = world(&[(0.0, 0.0), (0.0, 9.0)], &[(1, 100)]);
        assert!(!graveyards.fill(0, 1, 40) && !graveyards.fill(1, 101, 40));
        assert!(graveyards.fill(1, 60, 40));
        let yard = &graveyards.yards[0];
        assert_eq!((yard.used(), yard.buried_yesterday(40), yard.free_tomorrow(40)), (60, 3, 2));
        assert_eq!(yard.ring[40 % GRAVE_REST_DAYS], 0, "nobody died today");
        assert!(!graveyards.fill(1, 41, 40));
        let mut agents = AgentSystem::new();
        (41..=64).for_each(|day| graveyards.close_day(day, &mut agents));
        assert_eq!(graveyards.yards[0].used(), 0);
    }

    // The warnings carry yesterday's numbers for one day; a city without a cemetery, or whose
    // first one was placed today, is not told to build one for the dead of yesterday.
    #[test]
    fn a_city_is_warned_of_yesterdays_dead_buried_outside() {
        let (allocator, mut graveyards) = world(&[(0.0, 0.0), (0.0, 9.0)], &[]);
        let (parking, mut agents) = (ParkingSystem::default(), AgentSystem::new());
        graveyards.bury(0, 7, &allocator, &parking);
        graveyards.close_day(8, &mut agents);
        assert_eq!((graveyards.outside_full, graveyards.warnings(8)), ([0, 1], [0, 0]));
        // The first cemetery takes the dead of its own day.
        graveyards.yards.push(Yard {
            graves: 2,
            ..Yard::restore(1, [0; GRAVE_REST_DAYS], Vec::new())
        });
        graveyards.bury(0, 8, &allocator, &parking);
        assert_eq!(graveyards.warnings(8), [0, 0]);
        for _ in 0..4 {
            graveyards.bury(0, 8, &allocator, &parking);
        }
        graveyards.outside_not_fetched[0] = 2;
        assert_eq!(graveyards.warnings(8), [0, 0], "told as the day ends");
        graveyards.close_day(9, &mut agents);
        assert_eq!(graveyards.warnings(9), [3, 2]);
        graveyards.close_day(10, &mut agents);
        assert_eq!(graveyards.warnings(10), [0, 0]);
    }

    // Swap-removes and an undo's reverse move: each row goes with its building, in index order.
    #[test]
    fn the_rows_follow_their_buildings() {
        let (allocator, mut graveyards) = world(&[(0.0, 0.0); 9], &[(2, 5), (4, 5), (8, 5)]);
        for (yard, burials) in [(0, 1), (1, 2), (2, 3)] {
            graveyards.yards[yard].ring[3] = burials;
            graveyards.yards[yard].used = u32::from(burials);
        }
        graveyards.remove(2);
        graveyards.remap(&HashMap::from([(8, 2)]));
        assert_eq!(used(&graveyards), [(2, 3), (4, 2)]);
        // Buildings without a yard change nothing.
        graveyards.remove(0);
        graveyards.remap(&HashMap::from([(7, 0)]));
        assert_eq!(used(&graveyards), [(2, 3), (4, 2)]);
        graveyards.remap(&HashMap::from([(2, 8)]));
        graveyards.place(2, &allocator);
        assert_eq!(used(&graveyards), [(4, 2), (8, 3)], "not a cemetery");
    }
}

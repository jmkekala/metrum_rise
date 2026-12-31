// SPDX-License-Identifier: GPL-3.0-or-later

//! Where households shop, visit and send their children (`SIM-02-J`): the stores selling
//! household supplies, the service stores hosting visible visits, one list per visited service
//! (`ECON-67`), the schools (`ECON-78`) and the hospitals (`CIV-04`), as building handles in
//! buckets by foot and car component and 512 m chunk.
//!
//! The index is a rolling snapshot (`docs/simulation.md#snapshots`). The hour's first slot
//! freezes the building handle capacity `H`; chunk `k` folds the buildings in handle slots
//! `[k·H/S, (k+1)·H/S)`, with `S` the hour's slots, against the live state of its slot, and the
//! hour's last slot sorts the folded entries into the front that the next hour's restock and
//! visit requests read. Readers resolve each handle and check the destination again, so only
//! eligibility lags: a store that sold out since its chunk is skipped, and one restocked since
//! waits for the next sweep. A sweep that misses a slot (the clock set directly) or whose
//! components change is abandoned; a reader that finds no front for its hour and components
//! builds one at once.

use std::ops::Range;

use rayon::prelude::*;

use super::metrics::{building_operation_factors, economy_profile_for_building};
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::handles::Handle;
use crate::simulation::core::scheduler::SLOTS_PER_HOUR;
use crate::simulation::economy::accessibility::{
    BuildingModeComponents, ModeComponentIndex, ReachableBucketIndex, chunk_for_point,
    max_speed_for_modes,
};
use crate::simulation::economy::definitions::{
    EconomyProfileRuntime, EconomyProfileRuntimeKind, HospitalProfile, ResourceRuntimeId,
    RuntimeEconomyCatalog, SchoolProfile,
};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::types::TransitFlags;
use crate::simulation::zoning::ZoneType;

/// Destination kind of the stores: the index of each kind in the per-kind lists.
pub(super) const STORES: usize = 0;

/// Destination kind of the service stores of the visited service at `position` of
/// `RuntimeEconomyCatalog::visited_services`.
pub(super) const fn service_kind(position: usize) -> usize {
    position + 1
}

// Building handle slots per parallel task of a whole fold.
const HANDLES_PER_TASK: usize = 1_024;

/// Foot and car components of the road graph, rebuilt only when the CCH is: every topology edit
/// rebuilds it, so its build generation covers edges and their modes. O(1) when unchanged.
#[derive(Clone, Debug, Default)]
pub struct HouseholdTopology {
    generation: Option<u32>,
    foot: ModeComponentIndex,
    car: ModeComponentIndex,
    // Top walking and car commute speeds, and the CCH build and metric revision they read.
    speeds: Option<((u32, u64), [f32; 2])>,
}

impl HouseholdTopology {
    /// Brings the components up to date with `network`: O(nodes + edges) after a rebuild.
    pub fn refresh(&mut self, network: &TransitNetwork, graph: &RegionGraph) {
        let generation = Some(network.cch_graph.build_generation);
        if self.generation != generation {
            self.foot = ModeComponentIndex::build(graph, TransitFlags::FOOT);
            self.car = ModeComponentIndex::build(graph, TransitFlags::CAR);
            self.generation = generation;
        }
    }

    /// CCH build generation of the components; `None` before the first refresh.
    pub(crate) fn generation(&self) -> Option<u32> {
        self.generation
    }

    /// Foot component labels of the last refresh.
    pub(crate) fn foot(&self) -> &ModeComponentIndex {
        &self.foot
    }

    /// Car component labels of the last refresh.
    pub fn car(&self) -> &ModeComponentIndex {
        &self.car
    }

    /// The fastest walking and car commute speeds, for job search's lower bounds: O(edges)
    /// after a CCH rebuild or metric change, O(1) otherwise.
    pub(crate) fn max_commute_speeds(
        &mut self,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> [f32; 2] {
        let key = (
            network.cch_graph.build_generation,
            network.cch_graph.metric_revision,
        );
        if let Some((cached, speeds)) = self.speeds
            && cached == key
        {
            return speeds;
        }
        let speeds = [
            max_speed_for_modes(graph, TransitFlags::FOOT).max(1.0),
            max_speed_for_modes(graph, TransitFlags::FOOT | TransitFlags::CAR).max(1.0),
        ];
        self.speeds = Some((key, speeds));
        speeds
    }
}

/// One destination: its building, 512 m chunk and the components its door reaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DestinationEntry {
    pub(super) building: Handle<Building>,
    pub(super) chunk: (i32, i32),
    pub(super) foot: BuildingModeComponents,
    pub(super) car: BuildingModeComponents,
    // Shared publication-time union; cloning an entry never allocates per destination.
    pub(super) parking_car: Option<std::sync::Arc<[u32]>>,
}

/// One saved destination: building handle bits, chunk x and y, then the foot and car
/// components as `(labels, count)`.
pub(crate) type SavedDestination = (u64, i32, i32, ([u32; 2], usize), ([u32; 2], usize), Vec<u32>);

impl DestinationEntry {
    fn saved(&self) -> SavedDestination {
        (
            self.building.to_bits(),
            self.chunk.0,
            self.chunk.1,
            self.foot.raw_parts(),
            self.car.raw_parts(),
            self.parking_car.as_deref().unwrap_or_default().to_vec(),
        )
    }

    fn loaded((building, x, y, foot, car, parking_car): SavedDestination) -> Result<Self, String> {
        Ok(Self {
            building: Handle::from_bits(building),
            chunk: (x, y),
            foot: BuildingModeComponents::from_raw_parts(foot.0, foot.1)
                .ok_or("destination with too many foot components")?,
            car: BuildingModeComponents::from_raw_parts(car.0, car.1)
                .ok_or("destination with too many car components")?,
            parking_car: (!parking_car.is_empty()).then(|| parking_car.into()),
        })
    }
}

/// Destinations of one kind in `(chunk, handle)` order, with their foot and car buckets, whose
/// items are positions in that order.
#[derive(Clone, Debug, Default)]
pub(super) struct DestinationIndex {
    pub(super) entries: Vec<DestinationEntry>,
    pub(super) foot_buckets: ReachableBucketIndex,
    pub(super) car_buckets: ReachableBucketIndex,
}

impl DestinationIndex {
    // O(E log E) for E entries.
    fn from_entries(mut entries: Vec<DestinationEntry>) -> Self {
        entries.sort_unstable_by_key(|entry| (entry.chunk, entry.building));
        let mut foot_bucket_entries = Vec::with_capacity(entries.len());
        let mut car_bucket_entries = Vec::with_capacity(entries.len());
        for (position, entry) in entries.iter().enumerate() {
            entry
                .foot
                .append_bucket_entries(&mut foot_bucket_entries, entry.chunk, position);
            // Legacy isolated fixtures have door components; resident folds leave those
            // empty and share the full parking component union prepared on edits.
            entry.car.append_bucket_entries(&mut car_bucket_entries, entry.chunk, position);
            for &component in entry.parking_car.as_deref().unwrap_or_default() {
                car_bucket_entries.push(crate::simulation::economy::accessibility::ReachableBucketEntry::new(component, entry.chunk, position));
            }
        }
        Self {
            entries,
            foot_buckets: ReachableBucketIndex::from_entries(foot_bucket_entries),
            car_buckets: ReachableBucketIndex::from_entries(car_bucket_entries),
        }
    }

    /// Whether the index lists any destination.
    pub(super) fn has_any(&self) -> bool {
        !self.entries.is_empty()
    }

    /// The largest centre-to-door distance of a listed destination's live building, which a
    /// ring bound on door-to-door distances takes off (`ECON-22` part S); 0 for none. Entries
    /// are bucketed by their centre's chunk. O(entries), allocation-free.
    pub(super) fn max_door_offset(&self, allocator: &BuildingAllocator) -> f32 {
        self.entries
            .iter()
            .filter_map(|entry| allocator.building_handles.resolve(entry.building))
            .filter_map(|idx| door_offset(allocator, idx))
            .fold(0.0, f32::max)
    }
}

/// Building `idx`'s centre-to-door distance; `None` without an entrance. O(1).
pub(super) fn door_offset(allocator: &BuildingAllocator, idx: usize) -> Option<f32> {
    let building = allocator.buildings.get(idx)?;
    let door = allocator.entrances.get(idx)?.door_pos;
    Some((building.center_x - door.x).hypot(building.center_y - door.y))
}

/// The destinations one hour's requests read.
#[derive(Clone, Debug)]
pub(super) struct DestinationFront {
    // Absolute hour served, and the topology generation of its components.
    hour: u64,
    components: Option<u32>,
    pub(super) stores: DestinationIndex,
    // By position in the catalog's visited services.
    pub(super) services: Vec<DestinationIndex>,
    // The last two kinds: the schools and universities, then the hospitals.
    pub(super) schools: DestinationIndex,
    pub(super) hospitals: DestinationIndex,
}

impl DestinationFront {
    // From the entries of each kind: the stores, each visited service's, the schools, the hospitals.
    fn new(hour: u64, components: Option<u32>, mut entries: Vec<Vec<DestinationEntry>>) -> Self {
        let mut last = || DestinationIndex::from_entries(entries.pop().unwrap_or_default());
        let (hospitals, schools) = (last(), last());
        let mut kinds = entries.into_iter().map(DestinationIndex::from_entries);
        Self {
            hour,
            components,
            stores: kinds.next().unwrap_or_default(),
            services: kinds.collect(),
            schools,
            hospitals,
        }
    }

    fn kind(&self, kind: usize) -> Option<&DestinationIndex> {
        match kind.checked_sub(service_kind(0)) {
            None => Some(&self.stores),
            Some(position) => self.services.get(position),
        }
    }
}

/// Whether `building` sells household supplies (`supplies`) to shoppers now. O(outputs).
pub(super) fn store_sells_supplies(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
    supplies: u16,
) -> bool {
    !building.broken
        && !building.economy_broken
        && !building.is_deserted
        && !building.is_under_construction()
        && building.edge_idx != usize::MAX
        && matches!(building.zone_type, ZoneType::Commercial)
        && building.inventory_units(supplies) > 0.0
        && economy_profile_for_building(catalog, building)
            .is_some_and(|profile| profile.output_port(supplies).is_some())
}

/// Whether `building` is a staffed service store selling `resource` that can host a visible
/// visit now. O(outputs).
pub(super) fn service_hosts_visits(
    catalog: &RuntimeEconomyCatalog,
    building: &Building,
    resource: ResourceRuntimeId,
) -> bool {
    if building.broken
        || building.economy_broken
        || building.is_deserted
        || building.is_under_construction()
        || building.edge_idx == usize::MAX
    {
        return false;
    }
    let Some(profile) = economy_profile_for_building(catalog, building) else {
        return false;
    };
    profile.kind == EconomyProfileRuntimeKind::ServiceStore
        && profile.sells_as_shop(building.zone_type)
        && profile.output_port(resource).is_some()
        && building_operation_factors(catalog, building, profile).throughput_factor > 0.0
}

/// The school or university at `building` when it operates, whether it has a free place or not
/// (`ECON-78`). O(1).
pub(super) fn school_of<'a>(
    catalog: &'a RuntimeEconomyCatalog,
    building: &Building,
) -> Option<&'a SchoolProfile> {
    serving_profile(catalog, building)?.school.as_ref()
}

/// The hospital at `building` when it operates, whether it has a free bed or not (`CIV-04`). O(1).
pub(super) fn hospital_of<'a>(
    catalog: &'a RuntimeEconomyCatalog,
    building: &Building,
) -> Option<&'a HospitalProfile> {
    serving_profile(catalog, building)?.hospital.as_ref()
}

// The profile of a city service at `building` that people can go to. O(1).
fn serving_profile<'a>(
    catalog: &'a RuntimeEconomyCatalog,
    building: &Building,
) -> Option<&'a EconomyProfileRuntime> {
    if building.broken
        || building.is_deserted
        || building.is_under_construction()
        || building.edge_idx == usize::MAX
    {
        return None;
    }
    economy_profile_for_building(catalog, building)
}

/// Live state a fold reads.
pub(super) struct DestinationFold<'a> {
    pub(super) allocator: &'a BuildingAllocator,
    pub(super) graph: &'a RegionGraph,
    pub(super) catalog: &'a RuntimeEconomyCatalog,
    pub(super) topology: &'a HouseholdTopology,
    pub(super) supplies: u16,
    pub(super) parking: Option<&'a crate::simulation::parking::ParkingSystem>,
}

impl DestinationFold<'_> {
    fn kind_count(&self) -> usize {
        self.hospital_kind() + 1
    }

    // The hospitals' kind, the last.
    fn hospital_kind(&self) -> usize {
        self.school_kind() + 1
    }

    // The schools' kind, after every visited service's.
    fn school_kind(&self) -> usize {
        service_kind(self.catalog.visited_services().len())
    }

    // Whether `building` serves `kind` now. O(outputs).
    fn serves(&self, building: &Building, kind: usize) -> bool {
        match kind.checked_sub(service_kind(0)) {
            None => store_sells_supplies(self.catalog, building, self.supplies),
            Some(_) if kind == self.school_kind() => school_of(self.catalog, building).is_some(),
            Some(_) if kind == self.hospital_kind() => {
                hospital_of(self.catalog, building).is_some()
            }
            Some(position) => service_hosts_visits(
                self.catalog,
                building,
                self.catalog.visited_services()[position].resource,
            ),
        }
    }

    // Building `idx`'s entry; `None` when its door reaches no component. O(1).
    fn entry(&self, idx: usize) -> Option<DestinationEntry> {
        let building = &self.allocator.buildings[idx];
        let allocator = self.allocator;
        let foot =
            self.topology
                .foot
                .building_components(allocator, self.graph, idx, TransitFlags::FOOT);
        let parking_car = self.parking.and_then(|parking| parking.economy_ends(allocator.building_handles.handle(idx).to_bits()))
            .map(|ends| std::sync::Arc::clone(&ends.components));
        let car = if self.parking.is_some() { BuildingModeComponents::default() } else {
            self.topology.car.building_components(allocator, self.graph, idx, TransitFlags::CAR)
        };
        if foot.as_slice().is_empty() && car.as_slice().is_empty() && parking_car.as_ref().is_none_or(|components| components.is_empty()) {
            return None;
        }
        Some(DestinationEntry {
            building: allocator.building_handles.handle(idx),
            chunk: chunk_for_point(building.center_x, building.center_y),
            foot,
            car,
            parking_car,
        })
    }

    // Appends the destinations in handle slots `slots` to `back`'s kinds, in slot order; a free
    // slot adds nothing. O(slots × kinds × outputs), allocation-free once `back` has room.
    fn fold(&self, slots: Range<usize>, back: &mut [Vec<DestinationEntry>]) {
        for slot in slots {
            let Some(idx) = self.allocator.building_handles.dense_at(slot) else {
                continue;
            };
            let building = &self.allocator.buildings[idx];
            // Found once, for the first kind the building serves.
            let mut entry = None;
            for (kind, back) in back.iter_mut().enumerate() {
                if self.serves(building, kind)
                    && let Some(entry) = entry.get_or_insert_with(|| self.entry(idx))
                {
                    back.push(entry.clone());
                }
            }
        }
    }

    // Every handle slot's destinations, folded on Rayon in fixed parts and merged in slot
    // order. O(handles × kinds × outputs).
    fn fold_all(&self) -> Vec<Vec<DestinationEntry>> {
        let handles = self.allocator.building_handles.capacity();
        let parts: Vec<Vec<Vec<DestinationEntry>>> = crate::thread_pools::install(|| {
            (0..handles.div_ceil(HANDLES_PER_TASK))
                .into_par_iter()
                .map(|task| {
                    let start = task * HANDLES_PER_TASK;
                    let mut back = vec![Vec::new(); self.kind_count()];
                    self.fold(start..(start + HANDLES_PER_TASK).min(handles), &mut back);
                    back
                })
                .collect()
        });
        let mut all = vec![Vec::new(); self.kind_count()];
        for part in parts {
            for (kind, entries) in part.into_iter().enumerate() {
                all[kind].extend(entries);
            }
        }
        all
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sweep {
    // Building handle slots frozen at the hour's first slot.
    building_handles: u64,
    // Absolute hour whose requests read the finished front.
    hour: u64,
    // Topology generation the entries were folded with.
    components: Option<u32>,
}

/// Saved sweep in progress.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SavedDestinationSweep {
    /// Building handle slots frozen at the hour's first slot.
    pub(crate) building_handles: u64,
    /// Absolute hour whose requests read the finished front.
    pub(crate) hour: u64,
    /// Chunk the sweep expects next.
    pub(crate) next_chunk: u64,
    /// The entries of each kind folded so far, in handle order.
    pub(crate) entries: Vec<Vec<SavedDestination>>,
}

/// Saved state of a [`DestinationRoll`], so a loaded game continues it identically. Its lists by
/// kind hold the stores, then the service stores of each of the catalog's visited services.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedDestinationRoll {
    /// The absolute hour the front serves, and the entries of each kind in index order.
    pub(crate) front: Option<(u64, Vec<Vec<SavedDestination>>)>,
    /// The sweep in progress.
    pub(crate) sweep: Option<SavedDestinationSweep>,
    /// Whether the front and the sweep were folded with the saved game's road topology. A load
    /// labels only those with its own; the others are rebuilt or abandoned at their next use,
    /// as the saved game would have.
    pub(crate) current: [bool; 2],
}

/// Front and back of the household destination index.
#[derive(Clone, Debug, Default)]
pub struct DestinationRoll {
    front: Option<DestinationFront>,
    sweep: Option<Sweep>,
    next_chunk: u64,
    // Destinations folded so far by kind, each in handle order.
    back: Vec<Vec<DestinationEntry>>,
    // Whether a restored front and sweep are current, until a load labels them.
    restored_current: [bool; 2],
}

impl DestinationRoll {
    /// Slot `slot`'s chunk of the hour's sweep. O(H/S × kinds × outputs) and allocation-free once the
    /// back has room; the hour's last slot also builds the front, O(E log E) for E entries.
    pub(super) fn advance(&mut self, slot: u64, fold: &DestinationFold) {
        let chunk = slot % SLOTS_PER_HOUR;
        let components = fold.topology.generation();
        if chunk == 0 {
            self.sweep = Some(Sweep {
                building_handles: fold.allocator.building_handles.capacity() as u64,
                hour: slot / SLOTS_PER_HOUR + 1,
                components,
            });
            self.back.resize_with(fold.kind_count(), Vec::new);
            self.back.iter_mut().for_each(Vec::clear);
        } else if chunk != self.next_chunk
            || self
                .sweep
                .is_some_and(|sweep| sweep.components != components)
        {
            self.sweep = None;
        }
        let Some(sweep) = self.sweep else {
            return;
        };
        self.next_chunk = chunk + 1;
        fold.fold(part(chunk, sweep.building_handles), &mut self.back);
        if chunk == SLOTS_PER_HOUR - 1 {
            let back = self.back.clone();
            self.front = Some(DestinationFront::new(sweep.hour, sweep.components, back));
            self.sweep = None;
        }
    }

    /// Lends the front for the requests of absolute hour `hour`, built at once when none was
    /// finished for that hour and the fold's components; [`Self::restore_front`] takes it back.
    /// A sweep in progress keeps going and replaces it at the hour's end. O(1) with a front.
    pub(super) fn take_front(&mut self, hour: u64, fold: &DestinationFold) -> DestinationFront {
        let components = fold.topology.generation();
        match self.front.take() {
            Some(front) if front.hour == hour && front.components == components => front,
            _ => DestinationFront::new(hour, components, fold.fold_all()),
        }
    }

    /// Whether the front for absolute hour `hour` lists a destination of `kind`; `true` before
    /// the hour has one. O(1).
    pub(super) fn lists(&self, hour: u64, kind: usize) -> bool {
        self.front
            .as_ref()
            .filter(|front| front.hour == hour)
            .is_none_or(|front| front.kind(kind).is_some_and(DestinationIndex::has_any))
    }

    /// Whether the latest front, of whatever hour, lists a school. O(1).
    pub(super) fn knows_a_school(&self) -> bool {
        self.front.as_ref().is_some_and(|front| front.schools.has_any())
    }

    /// Whether the latest front, of whatever hour, lists a hospital. O(1).
    pub(super) fn knows_a_hospital(&self) -> bool {
        self.front.as_ref().is_some_and(|front| front.hospitals.has_any())
    }

    /// The schools and universities the hour's front lists.
    pub(super) fn listed_schools(&self) -> impl Iterator<Item = Handle<Building>> + '_ {
        (self.front.iter()).flat_map(|front| front.schools.entries.iter().map(|entry| entry.building))
    }

    /// Takes back a front lent by [`Self::take_front`].
    pub(super) fn restore_front(&mut self, front: DestinationFront) {
        self.front = Some(front);
    }

    /// Stamps a loaded roll with the loaded topology's generation. Components label as the
    /// saved graph did: labels follow node order, and saving keeps the order of the nodes it
    /// keeps.
    pub(crate) fn adopt_loaded_topology(&mut self, topology: &HouseholdTopology) {
        let [front_current, sweep_current] = std::mem::take(&mut self.restored_current);
        if let Some(front) = &mut self.front
            && front_current
        {
            front.components = topology.generation();
        }
        if let Some(sweep) = &mut self.sweep
            && sweep_current
        {
            sweep.components = topology.generation();
        }
    }

    /// Saved form, for comparisons; see [`Self::saved_for`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn saved(&self) -> SavedDestinationRoll {
        self.saved_for(None)
    }

    /// Saved form for a game whose road components are of CCH build `generation`, `None` while
    /// a road change waits for the next rebuild, marking which buffers were folded with them;
    /// [`Self::restore`] rebuilds a roll that continues identically.
    pub(crate) fn saved_for(&self, generation: Option<u32>) -> SavedDestinationRoll {
        let entries = |entries: &[DestinationEntry]| -> Vec<SavedDestination> {
            entries.iter().map(|entry| entry.saved()).collect()
        };
        let current = |components: Option<Option<u32>>, restored: bool| match components {
            Some(Some(components)) => generation == Some(components),
            _ => restored,
        };
        SavedDestinationRoll {
            current: [
                current(
                    self.front.as_ref().map(|front| front.components),
                    self.restored_current[0],
                ),
                current(
                    self.sweep.map(|sweep| sweep.components),
                    self.restored_current[1],
                ),
            ],
            front: self.front.as_ref().map(|front| {
                (
                    front.hour,
                    std::iter::once(&front.stores)
                        .chain(&front.services)
                        .chain([&front.schools, &front.hospitals])
                        .map(|index| entries(&index.entries))
                        .collect(),
                )
            }),
            sweep: self.sweep.map(|sweep| SavedDestinationSweep {
                building_handles: sweep.building_handles,
                hour: sweep.hour,
                next_chunk: self.next_chunk,
                entries: self.back.iter().map(|back| entries(back)).collect(),
            }),
        }
    }

    /// Rebuilds a saved roll; its components' generation is unknown until
    /// [`Self::adopt_loaded_topology`] labels the buffers saved as current.
    pub(crate) fn restore(saved: SavedDestinationRoll) -> Result<Self, String> {
        let loaded =
            |kinds: Vec<Vec<SavedDestination>>| -> Result<Vec<Vec<DestinationEntry>>, String> {
                kinds
                    .into_iter()
                    .map(|entries| entries.into_iter().map(DestinationEntry::loaded).collect())
                    .collect()
            };
        let mut roll = Self {
            restored_current: saved.current,
            ..Self::default()
        };
        if let Some((hour, entries)) = saved.front {
            roll.front = Some(DestinationFront::new(hour, None, loaded(entries)?));
        }
        if let Some(sweep) = saved.sweep {
            if sweep.next_chunk == 0 || sweep.next_chunk >= SLOTS_PER_HOUR {
                return Err("destination sweep chunk outside the hour".to_string());
            }
            roll.sweep = Some(Sweep {
                building_handles: sweep.building_handles,
                hour: sweep.hour,
                components: None,
            });
            roll.next_chunk = sweep.next_chunk;
            roll.back = loaded(sweep.entries)?;
        }
        Ok(roll)
    }
}

// Handle slots folded by chunk `chunk` of a sweep over `handles` slots.
fn part(chunk: u64, handles: u64) -> Range<usize> {
    (chunk * handles / SLOTS_PER_HOUR) as usize..((chunk + 1) * handles / SLOTS_PER_HOUR) as usize
}

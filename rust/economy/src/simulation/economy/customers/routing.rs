// SPDX-License-Identifier: GPL-3.0-or-later

//! Spatially indexed household claims with exact directed shopping access.

use super::{BudgetWalk, ConsumerBudgets};
use crate::simulation::buildings::allocator::{
    BuildingAllocator, BuildingEntrance, BuildingEntranceKey,
};
use crate::simulation::economy::accessibility::{
    BuildingModeComponents, ModeComponentIndex, ReachableBucketEntry, ReachableBucketIndex,
    ReachableBucketScanEvent, ReachableReservation, chunk_for_point,
};
use crate::simulation::economy::agents::tick::{
    BuildingTripEnds, BuildingWalkingAccess, PedestrianReachability,
};
use crate::simulation::economy::definitions::{RuntimeEconomyCatalog, RuntimeEconomyTuning};
use crate::simulation::economy::fiscal::CityFiscalPolicy;
use crate::simulation::economy::households::Household;
use crate::simulation::network::{TransitNetwork, graph::RegionGraph, types::TransitFlags};
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Access {
    home: usize,
    has_car: bool,
    can_shop: bool,
    chunk: (i32, i32),
    components: [BuildingModeComponents; 2],
    reservations: [[Option<ReachableReservation>; 2]; 2],
    walk_origins: [usize; 2],
    walk_destinations: [usize; 2],
    // Same node-rank order as BuildingTripEnds. Equal-node pairs need the direct connector.
    walk_nodes: [u32; 2],
}

/// Exact geometry and request inputs for a direct household quote.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) struct DirectConsumerQuoteKey {
    resource: u16,
    category: usize,
    requested: u64,
    gross_price: u32,
    origin_chunk: (i32, i32),
    // The claim's first and last chunk ring, `u32::MAX` for no cap (`ECON-22`).
    rings: [u32; 2],
    components: [[u32; 2]; 2],
    origin_groups: [usize; 2],
    destination_groups: [usize; 2],
    nodes: [u32; 2],
}

fn direct_component_key(component: BuildingModeComponents) -> [u32; 2] {
    let mut key = [crate::simulation::economy::accessibility::NO_COMPONENT; 2];
    let values = component.as_slice();
    key[..values.len()].copy_from_slice(values);
    key
}

#[cfg(any(test, feature = "test-support"))]
fn consumer_quote_trace_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        crate::debug::Channel::EconomyPhases.enabled()
            && std::env::var_os("METRUM_TRACE_CONSUMER_QUOTES").is_some()
    })
}

#[cfg(any(test, feature = "test-support"))]
fn trace_consumer_book_changed(marker: &str) {
    if consumer_quote_trace_enabled() {
        crate::debug_log!("economy_phases", "consumer_book_changed marker={}", marker);
    }
}

/// What a consumer-market refresh reads: the census's households and city, its catalog,
/// tuning, policy and treasury, and the network. Fixed while a refresh is in progress.
#[derive(Clone, Copy)]
pub(crate) struct RefreshInputs<'a> {
    pub(crate) households: &'a [Household],
    pub(crate) allocator: &'a BuildingAllocator,
    pub(crate) catalog: &'a RuntimeEconomyCatalog,
    pub(crate) tuning: &'a RuntimeEconomyTuning,
    pub(crate) policy: &'a CityFiscalPolicy,
    pub(crate) treasury: f64,
    pub(crate) network: &'a TransitNetwork,
    pub(crate) graph: &'a RegionGraph,
}

/// A consumer-market refresh between census slices (`SIM-02-K`): what its earlier phases pass
/// on. [`ConsumerMarket::begin_refresh`] starts one; [`Default`] is none.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RefreshState {
    budgets: BudgetWalk,
    budgets_unchanged: bool,
    output_ports: usize,
    revision: (u64, u64, u32, u64),
    changed: bool,
    walking_changed: bool,
    length_changed: bool,
    access_changed: bool,
    membership_changed: bool,
    rebuilds_indices: bool,
    resamples: u64,
    retained: bool,
}

/// Finite family accounts and their reusable component/chunk candidate indices.
/// Component membership only prunes candidates; both directed trips must still succeed.
#[derive(Clone, Debug, Default)]
pub struct ConsumerMarket {
    budgets: ConsumerBudgets,
    access: Vec<Access>,
    access_entrances: Vec<Option<BuildingEntranceKey>>,
    indices: Vec<[ReachableBucketIndex; 2]>,
    components: Option<[ModeComponentIndex; 2]>,
    walking: PedestrianReachability,
    walking_revision: Option<(u32, u64, u64)>,
    query: crate::simulation::pathing::cch::CchQueryScratch,
    revision: Option<(u64, u64, u32, u64)>,
    frontage_revision: u64,
    // True if any attempted claim needed the ordinary price-sensitive trip fallback.
    // Walking component proofs do not read traffic prices. Keep this through prefix resets:
    // the caller can retain rejected quotes whose geometry is not replayed into the book.
    frontage_sensitive: bool,
    visited: Vec<u64>,
    visit: u64,
    pass: PassWalking,
    #[cfg(any(test, feature = "test-support"))]
    refresh_counts: [u64; 7],
    #[cfg(any(test, feature = "test-support"))]
    access_resamples: u64,
    #[cfg(any(test, feature = "test-support"))]
    index_builds: u64,
    #[cfg(any(test, feature = "test-support"))]
    torn_refreshes: u64,
    claim_revision: u64,
    last_claim_direct: bool,
    // Households visited and trip fallbacks tried by claims so far, which the funding census
    // counts as work (`SIM-02-K`); monotonic, never read by any result.
    claim_work: [u64; 2],
    // Claim calls so far, for the tools (`ECON-22`); monotonic, never read by any result.
    claim_calls: u64,
    // Contested households visited and contest proofs quoted (`ECON-36`), monotonic.
    contest_work: [u64; 2],
    // A refresh begun and not finished (`SIM-02-K`): its rows are partly rewritten, so the
    // next refresh begun withdraws the book first.
    refreshing: bool,
    // Each mode's bucket entries for an index rebuild in progress, in household order.
    index_entries: [Vec<ReachableBucketEntry>; 2],
}

impl ConsumerMarket {
    /// Gives this copy of `live` the capacity of the arenas a census refills (`SIM-02-K`).
    pub(crate) fn reserve_like(&mut self, live: &Self) {
        self.budgets.reserve_like(&live.budgets);
    }

    /// Households visited and trip fallbacks tried by claims so far, for the funding census's
    /// work units (`SIM-02-K`). Monotonic counters; O(1).
    pub fn claim_work(&self) -> [u64; 2] {
        self.claim_work
    }

    /// Household claim calls so far, for the tools (`ECON-22`). Monotonic; O(1).
    pub fn claim_calls(&self) -> u64 {
        self.claim_calls
    }

    fn bump_quote_revision(&mut self) {
        self.claim_revision = self.claim_revision.wrapping_add(1);
    }

    /// Lifetime refresh/retention counts followed by overlapping budget, network, home
    /// access, fallback-geometry and fallback-price invalidations; diagnostics only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn refresh_counts_for_test(&self) -> [u64; 7] {
        self.refresh_counts
    }

    /// Household geometry reconstructions across all refreshes; diagnostics only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn access_resamples_for_test(&self) -> u64 {
        self.access_resamples
    }

    /// Full membership rebuilds; changing car availability must only refill eligibility.
    #[cfg(test)]
    pub(crate) fn index_builds_for_test(&self) -> u64 {
        self.index_builds
    }

    /// Refreshes begun on a book an unfinished refresh left torn; diagnostics only.
    #[cfg(test)]
    pub(crate) fn torn_refreshes_for_test(&self) -> u64 {
        self.torn_refreshes
    }

    /// Returns the exact account/access revision for rejected direct-quote reuse.
    pub(crate) fn quote_revision(&self) -> u64 {
        self.claim_revision
    }

    /// Reports whether the last claim used only direct walking-group proofs.
    pub(crate) fn last_claim_was_direct(&self) -> bool {
        self.last_claim_direct
    }

    /// Residents whose whole basket the refreshed budgets pay for. O(1).
    pub fn affordable_residents(&self) -> f64 {
        self.budgets.affordable_residents()
    }

    /// Residents of housed families with an adult whose wage the refreshed budgets do not count
    /// (no job yet, or hired since the family last counted its wages) whose basket they do not
    /// pay for: the shopping that wage will fund, which no store is staffed for yet
    /// (`ECON-28`). O(1).
    pub(crate) fn unfunded_wageless_residents(&self) -> f64 {
        self.budgets.unfunded_wageless_residents()
    }

    /// Builds the direct-only quote key when no staged account mutation is pending.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn direct_quote_key(
        &self,
        entrance: &BuildingEntrance,
        resource: u16,
        requested: f64,
        gross_price: f32,
        rings: (u32, Option<u32>),
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<DirectConsumerQuoteKey> {
        if !self.budgets.staged.is_empty()
            || self.budgets.releasing_owner.is_some()
            || !requested.is_finite()
            || requested <= 0.0
            || !gross_price.is_finite()
            || gross_price <= 0.0
        {
            return None;
        }
        let &category = self.budgets.category_by_resource.get(resource as usize)?;
        if category >= self.indices.len()
            || !self.indices[category]
                .iter()
                .any(ReachableBucketIndex::has_available)
        {
            return None;
        }
        let components = self.components.as_ref()?;
        let mode_components = [
            components[0].entrance_components(entrance, graph, TransitFlags::FOOT),
            components[1].entrance_components(entrance, graph, TransitFlags::CAR),
        ];
        if mode_components
            .iter()
            .all(|component| component.as_slice().is_empty())
        {
            return None;
        }
        let [origin, destination] =
            BuildingTripEnds::walking_pair_at_entrance(entrance, network, graph);
        let nodes = graph
            .get_edge(entrance.edge_idx)
            .map_or([u32::MAX; 2], |edge| [edge.start_node, edge.end_node]);
        Some(DirectConsumerQuoteKey {
            resource,
            category,
            requested: requested.to_bits(),
            gross_price: gross_price.to_bits(),
            origin_chunk: chunk_for_point(entrance.door_pos.x, entrance.door_pos.y),
            rings: [rings.0, rings.1.unwrap_or(u32::MAX)],
            components: [
                direct_component_key(mode_components[0]),
                direct_component_key(mode_components[1]),
            ],
            origin_groups: origin.walking_groups(&self.walking),
            destination_groups: destination.walking_groups(&self.walking),
            nodes,
        })
    }

    /// Walking proofs built for the current network; `None` before the first census or
    /// after a network change it has not seen. Buildings are not inputs to lane connectivity;
    /// callers prepare their current entrance geometry separately. O(1).
    pub(crate) fn walking_proofs(
        &self,
        network: &TransitNetwork,
    ) -> Option<&PedestrianReachability> {
        (self.walking_revision
            == Some((
                network.cch_graph.build_generation,
                network.cch_graph.metric_revision,
                network.lane_system.revision(),
            )))
        .then_some(&self.walking)
    }

    /// Takes `source`'s walking proofs and component indices when this book has none and is not
    /// mid-refresh (`SIM-02-K`: a loaded game's census storage). Both are functions of the
    /// network alone, keyed by its revisions, so a later refresh finds them as its own build
    /// would have made them. O(network) copy.
    pub(crate) fn adopt_walking_proofs(&mut self, source: &Self) {
        if self.refreshing || self.walking_revision.is_some() || source.walking_revision.is_none() {
            return;
        }
        self.walking.clone_from(&source.walking);
        self.walking.prepare_query();
        self.components.clone_from(&source.components);
        self.walking_revision = source.walking_revision;
    }

    /// Reuses the census's exact home proof after checking household, door and network inputs.
    /// O(1), allocation-free; a missing or stale census leaves callers on ordinary preparation.
    pub(crate) fn household_walking_access(
        &self,
        household: usize,
        home: usize,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
    ) -> Option<BuildingWalkingAccess> {
        self.walking_proofs(network)?;
        let access = self.access.get(household)?;
        if access.home != home || !access.can_shop || home >= allocator.buildings.len() {
            return None;
        }
        let key = BuildingEntranceKey::new(allocator.entrances.get(home)?);
        if self.access_entrances.get(household) != Some(&Some(key)) {
            return None;
        }
        Some(BuildingWalkingAccess::from_groups(
            access.walk_origins,
            access.walk_destinations,
            access.walk_nodes,
        ))
    }

    /// Withdraws all customer accounts and access, retaining reusable account allocations.
    pub(crate) fn clear(&mut self) {
        self.bump_quote_revision();
        #[cfg(any(test, feature = "test-support"))]
        trace_consumer_book_changed("clear");
        self.budgets.clear();
        self.frontage_sensitive = false;
        self.revision = None;
        self.walking_revision = None;
        self.access.clear();
        self.access_entrances.clear();
        self.indices.clear();
    }

    /// Refreshes O(H*K) budget/tree entries in parallel across consumer categories.
    /// Access changes rebuild the existing bucket structure in O(H*K log H + roads);
    /// unchanged layouts retain it. Neither phase scans the city once per seller.
    #[cfg(any(test, feature = "test-support"))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reset(
        &mut self,
        households: &[Household],
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        policy: &CityFiscalPolicy,
        treasury: f64,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) {
        if self.refresh(
            households, allocator, catalog, tuning, policy, treasury, network, graph,
        ) {
            self.reset_claims();
        }
    }

    /// Refreshes base budgets and access, retaining claims only when every input is exact.
    /// Returns whether the preceding book survived. Seller entrances, requests and financing
    /// decisions must still match before quantities can be reused. O(H + recipe ports) warm checks.
    /// The census runs the same phases in slices (`SIM-02-K`); this runs them at once.
    #[cfg(any(test, feature = "test-support"))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn refresh(
        &mut self,
        households: &[Household],
        allocator: &BuildingAllocator,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        policy: &CityFiscalPolicy,
        treasury: f64,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> bool {
        let inputs = RefreshInputs {
            households,
            allocator,
            catalog,
            tuning,
            policy,
            treasury,
            network,
            graph,
        };
        let mut state = self.begin_refresh(&inputs);
        self.refresh_budgets(&mut state, &inputs, 0..households.len());
        self.refresh_access(&mut state, &inputs, 0..households.len());
        if self.begin_refresh_indices(&mut state) {
            self.refresh_index_entries(&state, 0..households.len());
            self.build_refreshed_modes(&state, 0..2);
            let copies = self.refreshed_index_copies();
            self.copy_refreshed_categories(&state, 0..copies);
            self.refresh_reservations(&state, 0..households.len());
        }
        self.finish_refresh(&mut state, &inputs)
    }

    /// A refresh's first phase (`SIM-02-K`): the budget walk's start, the network-scale walking
    /// proofs and component indices after a network change, and the access rows' length.
    /// O(profile ports + B / workers), plus O(network) after a network change. The phases, in
    /// order: this, [`Self::refresh_budgets`] and [`Self::refresh_access`] over every household
    /// range in order; when [`Self::begin_refresh_indices`] says so,
    /// [`Self::refresh_index_entries`] over every household range, [`Self::build_refreshed_modes`]
    /// over both modes, [`Self::copy_refreshed_categories`] over every copy and
    /// [`Self::refresh_reservations`] over every household range, each range in order; and
    /// [`Self::finish_refresh`]. Any slicing gives one refresh's result.
    /// A refresh begun and not finished leaves the book torn: beginning another withdraws it
    /// first, so that refresh reports the book not retained, as after a load.
    pub(crate) fn begin_refresh(&mut self, inputs: &RefreshInputs<'_>) -> RefreshState {
        let RefreshInputs {
            households,
            allocator,
            catalog,
            treasury,
            network,
            graph,
            ..
        } = *inputs;
        if std::mem::replace(&mut self.refreshing, true) {
            self.clear();
            #[cfg(any(test, feature = "test-support"))]
            {
                self.torn_refreshes += 1;
            }
        }
        self.bump_quote_revision();
        #[cfg(any(test, feature = "test-support"))]
        trace_consumer_book_changed("refresh");
        let budgets = self
            .budgets
            .begin_budgets(households.len(), catalog, treasury);
        self.query.prepare(&network.cch_graph, graph);
        let output_ports = crate::thread_pools::install(|| {
            allocator
                .buildings
                .par_iter()
                .map(|building| {
                    catalog
                        .profile_by_runtime_id(building.economy_profile_runtime_id)
                        .map_or(0, |profile| profile.outputs.len())
                })
                .sum()
        });
        let revision = (
            allocator.building_ref_revision(),
            allocator.entrance_ref_revision(),
            network.cch_graph.build_generation,
            network.cch_graph.metric_revision,
        );
        let walking_changed = self.walking_proofs(network).is_none();
        let changed = self.revision != Some(revision) || walking_changed;
        if walking_changed {
            self.walking = PedestrianReachability::build(network, graph);
            self.walking_revision = Some((
                network.cch_graph.build_generation,
                network.cch_graph.metric_revision,
                network.lane_system.revision(),
            ));
            self.components = Some([
                ModeComponentIndex::build(graph, TransitFlags::FOOT),
                ModeComponentIndex::build(graph, TransitFlags::CAR),
            ]);
        }
        let length_changed = self.access.len() != households.len();
        self.access.resize(households.len(), Access::default());
        self.access_entrances.resize(households.len(), None);
        RefreshState {
            budgets,
            output_ports,
            revision,
            changed,
            walking_changed,
            length_changed,
            ..RefreshState::default()
        }
    }

    /// Prepares the budgets of households `range`, the walk's next ones, in settlement order;
    /// the last range also clears the rows after the last housed family. O(range), serial.
    pub(crate) fn refresh_budgets(
        &mut self,
        state: &mut RefreshState,
        inputs: &RefreshInputs<'_>,
        range: std::ops::Range<usize>,
    ) {
        let last = range.end == inputs.households.len();
        self.budgets.walk_budgets(
            &mut state.budgets,
            inputs.households,
            range,
            inputs.allocator,
            inputs.catalog,
            inputs.tuning,
            inputs.policy,
        );
        if last {
            state.budgets_unchanged = self.budgets.finish_budgets(&state.budgets);
        }
    }

    /// Updates the access rows of households `range` and records what changed. O(range) in
    /// parallel; a row whose home, door or chunk changed resamples its trip ends.
    pub(crate) fn refresh_access(
        &mut self,
        state: &mut RefreshState,
        inputs: &RefreshInputs<'_>,
        range: std::ops::Range<usize>,
    ) {
        let RefreshInputs {
            households,
            allocator,
            network,
            graph,
            ..
        } = *inputs;
        let RefreshState {
            changed,
            walking_changed,
            ..
        } = *state;
        let components = self.components.as_ref().unwrap();
        let (access_changed, membership_changed, resamples) = crate::thread_pools::install(|| {
            self.access[range.clone()]
                .par_iter_mut()
                .zip(&mut self.access_entrances[range.clone()])
                .zip(&households[range])
                .map(|((access, sampled_entrance), household)| {
                    let can_shop = household.adult_count > 0 || household.elder_count > 0;
                    if !changed
                        && access.home == household.home_building_id
                        && access.has_car == household.shopping_has_car
                        && access.can_shop == can_shop
                    {
                        return (false, false, 0);
                    }
                    let home = household.home_building_id;
                    let building = can_shop.then(|| allocator.buildings.get(home)).flatten();
                    let entrance = building
                        .and_then(|_| allocator.entrances.get(home))
                        .map(BuildingEntranceKey::new);
                    let chunk = building.map_or((0, 0), |building| {
                        chunk_for_point(building.center_x, building.center_y)
                    });
                    // A global building revision usually changes only a few homes. Existing
                    // access is exact while this household, door, chunk and lane graph match.
                    // Keep the dependency key separate from Access: a moved door can still
                    // produce the same walking proof and retain the same household claim book.
                    if !walking_changed
                        && access.home == home
                        && access.can_shop == can_shop
                        && access.chunk == chunk
                        && *sampled_entrance == entrance
                    {
                        if access.has_car == household.shopping_has_car {
                            return (false, false, 0);
                        }
                        // Physical component membership survives a car leaving or returning.
                        // Resetting account eligibility below applies the current car flag.
                        access.has_car = household.shopping_has_car;
                        return (true, false, 0);
                    }
                    *sampled_entrance = entrance;
                    let mut next = Access {
                        home: household.home_building_id,
                        has_car: household.shopping_has_car,
                        can_shop,
                        ..Default::default()
                    };
                    if can_shop && let Some(building) = allocator.buildings.get(next.home) {
                        if let Some(edge) = allocator
                            .entrances
                            .get(next.home)
                            .and_then(|entrance| graph.get_edge(entrance.edge_idx))
                        {
                            next.walk_nodes = [edge.start_node, edge.end_node];
                        }
                        let [origin, destination] =
                            BuildingTripEnds::walking_pair(next.home, allocator, network, graph);
                        next.walk_origins = origin.walking_groups(&self.walking);
                        next.walk_destinations = destination.walking_groups(&self.walking);
                        next.chunk = chunk_for_point(building.center_x, building.center_y);
                        next.components[0] = components[0].building_components(
                            allocator,
                            graph,
                            next.home,
                            TransitFlags::FOOT,
                        );
                        next.components[1] = components[1].building_components(
                            allocator,
                            graph,
                            next.home,
                            TransitFlags::CAR,
                        );
                    }
                    let membership_changed =
                        access.chunk != next.chunk || access.components != next.components;
                    // Reservation positions depend only on indexed household/component/chunk
                    // membership, not on unrelated building additions or entrance revisions.
                    if !membership_changed {
                        next.reservations = access.reservations;
                    }
                    let access_changed = *access != next;
                    *access = next;
                    (access_changed, membership_changed, 1)
                })
                .reduce(
                    || (false, false, 0),
                    |a, b| (a.0 | b.0, a.1 | b.1, a.2 + b.2),
                )
        });
        state.access_changed |= access_changed;
        state.membership_changed |= membership_changed;
        state.resamples += resamples;
    }

    /// Whether the refresh rebuilds the reachable-household indices: after every access row, a
    /// changed household count, bucket membership or category count. Starts the entries of a
    /// rebuild. O(1); the entry buffers keep their storage.
    pub(crate) fn begin_refresh_indices(&mut self, state: &mut RefreshState) -> bool {
        state.rebuilds_indices = state.length_changed
            || state.membership_changed
            || self.indices.len() != self.budgets.categories.len();
        if state.rebuilds_indices {
            let households = self.access.len();
            for entries in &mut self.index_entries {
                entries.clear();
                entries.reserve(households * 2);
            }
        }
        state.rebuilds_indices
    }

    /// Appends both modes' bucket entries of households `range` for a rebuild. O(range), the
    /// two modes in parallel; entry order does not matter, the build sorts them.
    pub(crate) fn refresh_index_entries(
        &mut self,
        state: &RefreshState,
        range: std::ops::Range<usize>,
    ) {
        if !state.rebuilds_indices {
            return;
        }
        let first = range.start;
        let access = &self.access[range];
        let [foot, car] = &mut self.index_entries;
        let append = |entries: &mut Vec<ReachableBucketEntry>, mode: usize| {
            for (offset, access) in access.iter().enumerate() {
                access.components[mode].append_bucket_entries(
                    entries,
                    access.chunk,
                    first + offset,
                );
            }
        };
        crate::thread_pools::install(|| rayon::join(|| append(foot, 0), || append(car, 1)));
    }

    /// Builds modes `modes` (0 foot, 1 car) of the first category's indices from the collected
    /// entries, in parallel, each sorted in parallel first: the index one build over every
    /// household gives (`SIM-02-K`). O(H log H / workers + H) for each mode.
    pub(crate) fn build_refreshed_modes(
        &mut self,
        state: &RefreshState,
        modes: std::ops::Range<usize>,
    ) {
        if !state.rebuilds_indices {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        if modes.start == 0 && !modes.is_empty() {
            self.index_builds += 1;
        }
        let count = self.budgets.categories.len();
        self.indices.resize_with(count, Default::default);
        let Some(first) = self.indices.first_mut() else {
            return;
        };
        let entries = &mut self.index_entries[modes.clone()];
        crate::thread_pools::install(|| {
            first[modes]
                .par_iter_mut()
                .zip(entries)
                .for_each(|(index, entries)| {
                    // Sorting here leaves `from_entries` an already sorted run, which it checks
                    // in O(entries); sorted output is unique, so the index is the same.
                    entries.par_sort_unstable();
                    *index = ReachableBucketIndex::from_entries(std::mem::take(entries));
                    index.enable_reservations();
                })
        });
    }

    /// Copies the refresh makes after its build: one for each category after the first.
    pub(crate) fn refreshed_index_copies(&self) -> usize {
        self.indices.len().saturating_sub(1)
    }

    /// Copies the first category's indices to categories `copies` after it (copy `c` is
    /// category `c + 1`). Every category has the same membership, so a copy is the index its
    /// own build would give (`SIM-02-K`). O(copies × H), the categories in parallel.
    pub(crate) fn copy_refreshed_categories(
        &mut self,
        state: &RefreshState,
        copies: std::ops::Range<usize>,
    ) {
        if !state.rebuilds_indices {
            return;
        }
        if let Some((first, rest)) = self.indices.split_first_mut() {
            let first = &*first;
            let rest = &mut rest[copies];
            crate::thread_pools::install(|| {
                rest.par_iter_mut()
                    .for_each(|indices| indices.clone_from(first))
            });
        }
    }

    /// Writes the reservation positions of households `range` after an index rebuild; nothing
    /// otherwise. Positions are shared by every category's index. O(range) in parallel.
    pub(crate) fn refresh_reservations(
        &mut self,
        state: &RefreshState,
        range: std::ops::Range<usize>,
    ) {
        if !state.rebuilds_indices {
            return;
        }
        // Every category has identical membership and stable sorted bucket positions.
        // Availability differs, so only the immutable positions are shared across them.
        if let Some(indices) = self.indices.first() {
            let first = range.start;
            crate::thread_pools::install(|| {
                self.access[range]
                    .par_iter_mut()
                    .enumerate()
                    .for_each(|(offset, access)| {
                        let household = first + offset;
                        access.reservations = std::array::from_fn(|mode| {
                            std::array::from_fn(|rank| {
                                access.components[mode].as_slice().get(rank).and_then(
                                    |&component| {
                                        indices[mode].reservation(ReachableBucketEntry::new(
                                            component,
                                            access.chunk,
                                            household,
                                        ))
                                    },
                                )
                            })
                        });
                    })
            });
        }
    }

    /// A refresh's last phases at once: [`Self::begin_refresh_finish`], the claims' reset of a
    /// book not retained ([`Self::reset_refresh_claims`] over every household range and
    /// [`Self::reset_refresh_availability`] over every index) and [`Self::end_refresh`].
    /// Returns whether the preceding book survived. O(1) when retained, O(H × K + owners)
    /// otherwise.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn finish_refresh(
        &mut self,
        state: &mut RefreshState,
        inputs: &RefreshInputs<'_>,
    ) -> bool {
        self.begin_refresh_finish(state, inputs);
        self.reset_refresh_claims(state, 0..inputs.households.len());
        self.reset_refresh_availability(state, 0..self.claim_availability_indices());
        self.end_refresh(state, inputs)
    }

    /// The refresh's finish (`SIM-02-K`): whether the preceding book survived and, if not, the
    /// start of the claims' reset. Then [`Self::reset_refresh_claims`] over every household
    /// range, [`Self::reset_refresh_availability`] over every index and [`Self::end_refresh`].
    /// Returns whether the preceding book survived. O(1) when retained, O(owners + H × K)
    /// fills otherwise.
    pub(crate) fn begin_refresh_finish(
        &mut self,
        state: &mut RefreshState,
        inputs: &RefreshInputs<'_>,
    ) -> bool {
        let RefreshState {
            budgets_unchanged,
            changed,
            walking_changed,
            length_changed,
            access_changed,
            ..
        } = *state;
        let network = inputs.network;
        #[cfg(any(test, feature = "test-support"))]
        {
            self.access_resamples += state.resamples;
        }
        // Walking-only claims depend on these exact home access groups and chunk order.
        // The funding quote prefix separately validates each seller's complete entrance;
        // unrelated building edits therefore need not discard an unchanged customer book.
        // Any ordinary trip fallback also depends on local geometry/prices, so it retains
        // the broader revision guard, including rejected quotes from earlier attempts.
        let retained = budgets_unchanged
            && !walking_changed
            && !length_changed
            && !access_changed
            && (!changed || !self.frontage_sensitive)
            && (!self.frontage_sensitive
                || self.frontage_revision == network.frontage_delay_revision);
        #[cfg(any(test, feature = "test-support"))]
        for (count, occurred) in self.refresh_counts.iter_mut().zip([
            true,
            retained,
            !budgets_unchanged,
            walking_changed,
            length_changed || access_changed,
            changed && self.frontage_sensitive,
            self.frontage_sensitive && self.frontage_revision != network.frontage_delay_revision,
        ]) {
            *count += u64::from(occurred);
        }
        state.retained = retained;
        if !retained {
            self.frontage_sensitive = false;
            self.begin_claims_reset();
        }
        retained
    }

    /// Returns the accounts of households `range` to their prepared budgets when the book is
    /// not retained (`SIM-02-K`). O(range × K) in parallel.
    pub(crate) fn reset_refresh_claims(
        &mut self,
        state: &RefreshState,
        range: std::ops::Range<usize>,
    ) {
        if !state.retained {
            self.budgets.reset_claim_funds(range);
        }
    }

    /// Refills the availability of indices `range` (index `i` is category `i / 2`, mode
    /// `i % 2`) from the reset accounts when the book is not retained (`SIM-02-K`). O(H) an
    /// index, the indices in parallel.
    pub(crate) fn reset_refresh_availability(
        &mut self,
        state: &RefreshState,
        range: std::ops::Range<usize>,
    ) {
        if !state.retained {
            self.reset_claim_availability(range);
        }
    }

    /// The refresh's end (`SIM-02-K`): the owners' receipt storage and the refresh's
    /// revisions, and after an index rebuild the class masks (`ECON-36`); the book is whole
    /// again. Returns whether the preceding book survived. O(1) amortized without a rebuild.
    pub(crate) fn end_refresh(&mut self, state: &RefreshState, inputs: &RefreshInputs<'_>) -> bool {
        self.budgets
            .prepare_owners(inputs.allocator.buildings.len(), state.output_ports);
        if state.rebuilds_indices {
            // Rebuilt indices hold no class masks: set them again from the book's tags
            // (`ECON-36`), O(H × K) after a rebuild that cost O(H log H) a mode.
            self.set_class_masks();
        }
        self.visited.resize(inputs.households.len(), 0);
        self.revision = Some(state.revision);
        self.frontage_revision = inputs.network.frontage_delay_revision;
        self.refreshing = false;
        state.retained
    }

    /// Returns all accounts to their prepared recurring budgets in O(H*K + owners).
    /// The caller must keep this census's household, basket and access inputs immutable.
    /// Receipt and bucket storage remain allocated; no budgets or routes are requoted.
    pub(crate) fn reset_claims(&mut self) {
        self.begin_claims_reset();
        self.budgets
            .reset_claim_funds(0..self.budgets.households.len());
        self.reset_claim_availability(0..self.claim_availability_indices());
    }

    // The claims' reset's start: the quote revision and the receipt books. O(owners).
    fn begin_claims_reset(&mut self) {
        self.bump_quote_revision();
        #[cfg(any(test, feature = "test-support"))]
        trace_consumer_book_changed("reset_claims");
        self.budgets.begin_reset_claims();
    }

    /// Indices whose availability a claims' reset refills: two modes for each category.
    pub(crate) fn claim_availability_indices(&self) -> usize {
        self.indices.len() * 2
    }

    // Refills indices `range` (category `i / 2`, mode `i % 2`) from the accounts. O(H) an
    // index, in parallel.
    fn reset_claim_availability(&mut self, range: std::ops::Range<usize>) {
        let count = self.budgets.categories.len();
        let first = range.start;
        let budgets = &self.budgets;
        let access = &self.access;
        let indices = &mut self.indices.as_flattened_mut()[range];
        crate::thread_pools::install(|| {
            indices
                .par_iter_mut()
                .enumerate()
                .for_each(|(offset, index)| {
                    let (category, mode) = ((first + offset) / 2, (first + offset) % 2);
                    index.reset_available(|household| {
                        let funds = budgets.funds[household * count + category];
                        funds.units > 0.0
                            && funds.gross_spending > 0.0
                            && (mode == 0 || access[household].has_car)
                    });
                })
        });
    }

    /// Whether the authored household basket consumes this resource, in O(1).
    pub(crate) fn consumes(&self, resource: u16) -> bool {
        self.budgets
            .category_by_resource
            .get(resource as usize)
            .is_some_and(|&category| category != usize::MAX)
    }

    /// Forks live accounts and owner receipts, for tests: planning lends the book instead.
    /// Matching access retains bucket storage; warm copying is O(household accounts + accepted
    /// claims).
    #[cfg(test)]
    pub(crate) fn copy_reservations_from(&mut self, source: &Self) {
        self.bump_quote_revision();
        #[cfg(any(test, feature = "test-support"))]
        trace_consumer_book_changed("copy_reservations_from");
        if self.revision != source.revision
            || self.walking_revision != source.walking_revision
            || self.access != source.access
            || self.indices.len() != source.indices.len()
        {
            // Car/shop eligibility does not change physical bucket membership. Exact
            // component/chunk equality also preserves source reservation positions.
            let same_membership = self.access.len() == source.access.len()
                && self.indices.len() == source.indices.len()
                && self
                    .access
                    .par_iter()
                    .zip(&source.access)
                    .all(|(a, b)| a.chunk == b.chunk && a.components == b.components);
            if !same_membership {
                self.indices.clone_from(&source.indices);
            }
            if self.walking_revision != source.walking_revision {
                self.walking.clone_from(&source.walking);
                self.walking.prepare_query();
                self.query.clone_from(&source.query);
            }
            self.components.clone_from(&source.components);
            self.access.clone_from(&source.access);
            self.access_entrances.clone_from(&source.access_entrances);
            self.visited.resize(source.visited.len(), 0);
            self.revision = source.revision;
            self.walking_revision = source.walking_revision;
            self.frontage_revision = source.frontage_revision;
            self.frontage_sensitive = source.frontage_sensitive;
            #[cfg(any(test, feature = "test-support"))]
            {
                self.refresh_counts = source.refresh_counts;
                self.access_resamples = source.access_resamples;
                self.index_builds = source.index_builds;
            }
        }
        self.budgets.copy_reservations_from(&source.budgets);
        self.frontage_sensitive |= source.frontage_sensitive;
        let count = self.budgets.categories.len();
        self.indices
            .par_iter_mut()
            .enumerate()
            .for_each(|(category, indices)| {
                for (mode, index) in indices.iter_mut().enumerate() {
                    index.reset_available(|household| {
                        let account = self.budgets.funds[household * count + category];
                        account.units > 0.0
                            && account.gross_spending > 0.0
                            && (mode == 0 || self.access[household].has_car)
                    });
                }
            });
        self.set_class_masks();
    }

    /// Tags the staged claims of a census household quote in claim pass `pass` before its
    /// accept (`ECON-36`): only the census's household quotes call this, never the planner.
    /// O(staged claims).
    pub(crate) fn tag_census_claims(&mut self, pass: u8) {
        self.budgets.tag_staged(pass);
    }

    /// Publishes the census's class products (`ECON-36`): its claim pass count `passes` and
    /// every index's class masks from the tags. Debug builds first check that every account's
    /// held funds equal its receipts. O(H × K), the indices in parallel.
    pub(crate) fn publish_class_masks(&mut self, passes: usize) {
        self.budgets.claim_passes = u8::try_from(passes).unwrap_or(u8::MAX);
        #[cfg(debug_assertions)]
        self.budgets.check_held();
        self.set_class_masks();
    }

    // Sets each category's two mode indices' class masks from the accounts' tags (`ECON-36`).
    // O(H × K), the indices in parallel.
    fn set_class_masks(&mut self) {
        let count = self.budgets.categories.len();
        let budgets = &self.budgets;
        let indices = self.indices.as_flattened_mut();
        crate::thread_pools::install(|| {
            indices
                .par_iter_mut()
                .enumerate()
                .for_each(|(offset, index)| {
                    let category = offset / 2;
                    index.reset_query_masks(|household| {
                        budgets.class_mask(household * count + category)
                    });
                })
        });
    }

    /// The tag of `household`'s account for `resource` while it holds a census claim, for
    /// the tools (`ECON-36`). O(1).
    pub fn claim_tag_for_tool(&self, household: usize, resource: u16) -> Option<u8> {
        let slot = self.budgets.slot(household, resource)?;
        (self.budgets.held.get(slot)?.units > 0.0).then(|| self.budgets.tags[slot])
    }

    /// The claim pass count of the census that wrote the tags, for the tools (`ECON-36`).
    pub fn claim_passes_for_tool(&self) -> u8 {
        self.budgets.claim_passes
    }

    /// The households of `resource`'s indices the class visit finds for `mask` from any of
    /// `entrances`, in either mode, over every ring (`ECON-36`).
    #[cfg(test)]
    pub(crate) fn class_members_for_test(
        &self,
        entrances: &[&BuildingEntrance],
        resource: u16,
        mask: u64,
        graph: &RegionGraph,
    ) -> std::collections::BTreeSet<usize> {
        let mut found = std::collections::BTreeSet::new();
        let category = self.budgets.category_by_resource[resource as usize];
        let components = self.components.as_ref().unwrap();
        for entrance in entrances {
            for (mode, flag) in [TransitFlags::FOOT, TransitFlags::CAR]
                .into_iter()
                .enumerate()
            {
                let reached = components[mode].entrance_components(entrance, graph, flag);
                self.indices[category][mode].scan_class_in_rings(
                    reached,
                    entrance.door_pos.x,
                    entrance.door_pos.y,
                    (0, None),
                    mask,
                    |event| {
                        if let ReachableBucketScanEvent::Item { item_idx } = event {
                            found.insert(item_idx);
                        }
                        true
                    },
                );
            }
        }
        found
    }

    /// Asserts that every index member's class mask is its account's class (`ECON-36`).
    #[cfg(test)]
    pub(crate) fn assert_class_masks_match_tags_for_test(&self) {
        let count = self.budgets.categories.len();
        for (category, indices) in self.indices.iter().enumerate() {
            for (mode, index) in indices.iter().enumerate() {
                index.visit_entries(|entry| {
                    let (_, _, household) = entry.parts();
                    assert_eq!(
                        index.query_mask_for_test(entry),
                        self.budgets.class_mask(household * count + category),
                        "category {category}, mode {mode}, household {household}"
                    );
                });
            }
        }
    }

    /// Temporarily returns only this incumbent's accepted purchases for a replacement quote.
    /// Rejection restores the exact pre-release accounts and spatial eligibility.
    pub(crate) fn release_owner(&mut self, owner: usize) {
        self.bump_quote_revision();
        #[cfg(any(test, feature = "test-support"))]
        trace_consumer_book_changed("release_owner");
        self.reject();
        self.budgets.release_owner(owner);
        self.sync_staged(false);
    }

    /// Prepares temporary project receipts once before ordered construction quotation.
    pub(crate) fn prepare_project_owners(&mut self, owners: usize, output_ports: usize) {
        self.budgets.prepare_owners(owners, output_ports);
        self.budgets.prepare_revalidation();
    }

    /// Starts the household part of an enclosing replacement/revalidation proof.
    pub(crate) fn begin_revalidation(&mut self) {
        self.budgets.begin_revalidation();
    }

    /// Publishes all accepted owner changes in the enclosing proof.
    pub(crate) fn accept_revalidation(&mut self) {
        self.bump_quote_revision();
        #[cfg(any(test, feature = "test-support"))]
        trace_consumer_book_changed("accept_revalidation");
        self.budgets.accept_revalidation();
    }

    /// Restores exact accounts, owner receipts and only affected spatial eligibility.
    pub(crate) fn reject_revalidation(&mut self) {
        self.bump_quote_revision();
        #[cfg(any(test, feature = "test-support"))]
        trace_consumer_book_changed("reject_revalidation");
        self.reject();
        let count = self.budgets.categories.len();
        let access = &self.access;
        let indices = &mut self.indices;
        self.budgets.visit_revalidation_funds(|slot, funds| {
            sync_account(indices, access, count, slot, funds);
        });
        self.budgets.reject_revalidation();
    }

    /// Household production already promised by one owner; O(its current customer receipts).
    pub fn reserved_units(&self, owner: usize, resource: u16) -> f64 {
        self.budgets.reserved_units(owner, resource)
    }

    /// Retains this live owner's receipt so a later replacement can reclaim its own customers.
    pub(crate) fn accept_for(&mut self, owner: usize) {
        self.bump_quote_revision();
        #[cfg(any(test, feature = "test-support"))]
        trace_consumer_book_changed("accept_for");
        self.sync_staged(false);
        self.budgets.accept_for(owner);
    }

    /// Census commit outside any revalidation transaction: preflights reusable cells and grows
    /// the retained arena exactly when the census estimate is short. O(staged claims + reusable
    /// cells); warm censuses keep the grown capacity and do not allocate.
    pub(crate) fn accept_growing_for(&mut self, owner: usize) {
        self.bump_quote_revision();
        #[cfg(any(test, feature = "test-support"))]
        trace_consumer_book_changed("accept_growing_for");
        if let Err(required) = self.budgets.check_accept_capacity(owner) {
            self.budgets.reserve_receipts(required);
        }
        self.sync_staged(false);
        self.budgets.accept_for(owner);
    }

    /// [`Self::accept_growing_for`] for a top-up (`ECON-22`): the staged claims join the
    /// owner's accepted receipts, which stay, instead of replacing them. O(the owner's
    /// receipts + staged claims); grows the arena exactly as a census commit does.
    pub(crate) fn accept_adding_for(&mut self, owner: usize) {
        self.bump_quote_revision();
        #[cfg(any(test, feature = "test-support"))]
        trace_consumer_book_changed("accept_adding_for");
        if let Err(required) = self.budgets.check_add_capacity() {
            self.budgets.reserve_receipts(required);
        }
        self.sync_staged(false);
        self.budgets.accept_adding_for(owner);
    }

    /// The widest chunk extent of any household index (`ECON-22`): the census's ring caps
    /// double up to it. Membership only, so it holds for a whole census. O(indices).
    pub(crate) fn claim_ring_extent(&self) -> u32 {
        self.indices
            .iter()
            .flatten()
            .map(ReachableBucketIndex::chunk_extent)
            .max()
            .unwrap_or(0)
    }

    /// Every committed household purchase as `(owner, household, resource, units)`, owners in
    /// ascending building index: for the households' claimers at a publication and the tools
    /// (`ECON-22`). O(receipts).
    pub fn visit_committed(&self, mut visit: impl FnMut(usize, usize, u16, f64)) {
        let categories = self.budgets.categories.len();
        for (owner, &first) in self.budgets.owners.iter().enumerate() {
            let mut cell = first;
            while cell != usize::MAX {
                let receipt = self.budgets.committed[cell];
                visit(
                    owner,
                    receipt.slot / categories,
                    self.budgets.categories[receipt.slot % categories].resource,
                    receipt.acquired.units,
                );
                cell = receipt.next;
            }
        }
    }

    /// The units of each category `household` still has unclaimed, as `(resource, units)`,
    /// for the tools (`ECON-22`). O(categories).
    pub fn unclaimed_for_tool(&self, household: usize) -> Vec<(u16, f64)> {
        let categories = self.budgets.categories.len();
        (0..categories)
            .filter_map(|category| {
                let funds = self.budgets.funds.get(household * categories + category)?;
                Some((self.budgets.categories[category].resource, funds.units))
            })
            .collect()
    }

    /// Starts every census from an empty receipt arena to exercise exact commit growth.
    #[cfg(test)]
    pub(crate) fn discard_receipt_estimate_for_test(&mut self) {
        self.budgets.discard_receipt_estimate = true;
    }

    /// Preflights exact receipt capacity in O(staged claims + reusable cells), without mutation.
    pub(crate) fn check_accept_capacity(&self, owner: usize) -> Result<(), usize> {
        self.budgets.check_accept_capacity(owner)
    }

    /// Grows receipt/journal storage only after the enclosing proposal has been restored.
    pub(crate) fn reserve_receipts(&mut self, required: usize) {
        self.budgets.reserve_receipts(required);
    }

    /// Exercises exact runtime preflight with no spare cells and all existing claims intact.
    #[cfg(test)]
    pub(crate) fn shrink_receipt_storage_for_test(&mut self) {
        debug_assert!(!self.budgets.revalidation.is_active());
        self.budgets.committed.shrink_to_fit();
        self.budgets.prepare_revalidation();
    }

    /// Observes actual arena growth in forced runtime replay tests.
    #[cfg(test)]
    pub(crate) fn receipt_capacity_for_test(&self) -> usize {
        self.budgets.committed.capacity()
    }

    /// Compares exact family balances and owner purchases independently of receipt cell reuse.
    #[cfg(test)]
    pub(crate) fn assert_same_accounts_for_test(&self, other: &Self) {
        let balances = |market: &Self| {
            market
                .budgets
                .funds
                .iter()
                .map(|funds| (funds.units.to_bits(), funds.gross_spending.to_bits()))
                .collect::<Vec<_>>()
        };
        assert_eq!(balances(self), balances(other));
        let purchases = |market: &Self| {
            let mut result = Vec::new();
            for (owner, &first) in market.budgets.owners.iter().enumerate() {
                let mut cell = first;
                while cell != usize::MAX {
                    let receipt = market.budgets.committed[cell];
                    result.push((
                        owner,
                        receipt.slot,
                        receipt.acquired.units.to_bits(),
                        receipt.acquired.gross_spending.to_bits(),
                    ));
                    cell = receipt.next;
                }
            }
            result.sort_unstable();
            result
        };
        assert_eq!(purchases(self), purchases(other));
    }

    /// Stages at most `requested` recurring units from actual reached families, in stable
    /// foot/car, chunk-ring and household order. A family is checked once per call, including
    /// homes appearing in multiple components. Pending reductions keep an upper-bound index;
    /// authoritative balances exclude exhausted accounts until acceptance publishes eligibility.
    /// Cost is visited bucket candidates plus their directed route queries, not all households.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn claim_reachable(
        &mut self,
        entrance: &BuildingEntrance,
        resource: u16,
        requested: f64,
        gross_price: f32,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> f64 {
        self.claim_reachable_in_rings(
            entrance,
            resource,
            requested,
            gross_price,
            (0, None),
            allocator,
            network,
            graph,
        )
    }

    /// [`Self::claim_reachable`] from the households in chunk rings `rings` around the
    /// entrance's chunk only (`ECON-22`: the census claims in rounds of rising ring), in the
    /// same order. Cost is the visited candidates of those rings plus their route queries.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn claim_reachable_in_rings(
        &mut self,
        entrance: &BuildingEntrance,
        resource: u16,
        requested: f64,
        gross_price: f32,
        rings: (u32, Option<u32>),
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> f64 {
        self.claim_calls += 1;
        self.claim_in_rings(
            entrance,
            resource,
            requested,
            gross_price,
            rings,
            None,
            allocator,
            network,
            graph,
        )
    }

    /// The contested claim of contest round `round` (`ECON-36`): as
    /// [`Self::claim_reachable_in_rings`] (the same reach test and visit stamp, both modes, the
    /// same ring order), over the households the class visit finds with a class above `round`
    /// in `rings`, each giving at most the units its census-held funds afford when the census
    /// first claimed it in a later round than `round`. Those units move from the held funds to
    /// the free ones and are claimed there, so `reject`, the revalidation and the end of the
    /// pass restore the book bit for bit. The class masks stay as published: a stale bit costs
    /// one visit. O(visited contested households plus their route queries), no allocation.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn claim_contested(
        &mut self,
        entrance: &BuildingEntrance,
        resource: u16,
        requested: f64,
        gross_price: f32,
        round: u8,
        rings: (u32, Option<u32>),
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> f64 {
        self.claim_in_rings(
            entrance,
            resource,
            requested,
            gross_price,
            rings,
            Some(round),
            allocator,
            network,
            graph,
        )
    }

    /// Whether any household of either mode's components at `entrance` holds a census claim
    /// of `resource` first made in a later round than `round` (`ECON-36`), by the class
    /// masks. O(log components).
    pub(crate) fn holds_class_above(
        &self,
        entrance: &BuildingEntrance,
        resource: u16,
        round: u8,
        graph: &RegionGraph,
    ) -> bool {
        let Some(&category) = self.budgets.category_by_resource.get(resource as usize) else {
            return false;
        };
        let Some(components) = self.components.as_ref() else {
            return false;
        };
        category < self.indices.len()
            && [TransitFlags::FOOT, TransitFlags::CAR]
                .into_iter()
                .enumerate()
                .any(|(mode, flag)| {
                    self.indices[category][mode].has_class_members(
                        components[mode].entrance_components(entrance, graph, flag),
                        classes_above(round),
                    )
                })
    }

    /// The contest work so far (`ECON-36`): contested households visited and contest proofs
    /// quoted. Monotonic, like [`Self::claim_work`]. O(1).
    pub fn contest_work(&self) -> [u64; 2] {
        self.contest_work
    }

    /// Counts one contest proof's household quote (`ECON-36`). O(1).
    pub(crate) fn count_contest_proof(&mut self) {
        self.contest_work[1] += 1;
    }

    /// The claim pass count of the census that wrote the book's tags (`ECON-36`): the
    /// contest rounds of a store proof. O(1).
    pub(crate) fn claim_passes(&self) -> u8 {
        self.budgets.claim_passes
    }

    // The free claim (`contest` `None`) or the contested claim of a contest round over
    // `rings`; see [`Self::claim_reachable_in_rings`] and [`Self::claim_contested`].
    #[allow(clippy::too_many_arguments)]
    fn claim_in_rings(
        &mut self,
        entrance: &BuildingEntrance,
        resource: u16,
        requested: f64,
        gross_price: f32,
        rings: (u32, Option<u32>),
        contest: Option<u8>,
        allocator: &BuildingAllocator,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> f64 {
        self.last_claim_direct = true;
        let Some(&category) = self.budgets.category_by_resource.get(resource as usize) else {
            return 0.0;
        };
        if category >= self.indices.len()
            || requested <= 0.0
            || !gross_price.is_finite()
            || gross_price <= 0.0
        {
            return 0.0;
        }
        let Some(components) = self.components.as_ref() else {
            return 0.0;
        };
        if contest.is_none()
            && !self.indices[category]
                .iter()
                .any(ReachableBucketIndex::has_available)
        {
            return 0.0;
        }
        self.visit = self.visit.wrapping_add(1);
        if self.visit == 0 {
            let visited = &mut self.visited;
            crate::thread_pools::install(|| visited.par_iter_mut().for_each(|value| *value = 0));
            self.visit = 1;
        }
        let [origin, destination] =
            BuildingTripEnds::walking_pair_at_entrance(entrance, network, graph);
        let origin_groups = origin.walking_groups(&self.walking);
        let destination_groups = destination.walking_groups(&self.walking);
        let nodes = graph
            .get_edge(entrance.edge_idx)
            .map_or([u32::MAX; 2], |edge| [edge.start_node, edge.end_node]);
        #[cfg(any(test, feature = "test-support"))]
        let mut reached_components = [BuildingModeComponents::default(); 2];
        #[cfg(any(test, feature = "test-support"))]
        let trace = consumer_quote_trace_enabled();
        #[cfg(any(test, feature = "test-support"))]
        let initial_staged = trace.then_some(self.budgets.staged.len());
        #[cfg(any(test, feature = "test-support"))]
        let mut candidates = 0usize;
        #[cfg(any(test, feature = "test-support"))]
        let mut direct_claims = 0usize;
        #[cfg(any(test, feature = "test-support"))]
        let mut fallback_needed = 0usize;
        let mut claimed = 0.0;
        let mut fallback_ends = None;
        for (mode, flag) in [TransitFlags::FOOT, TransitFlags::CAR]
            .into_iter()
            .enumerate()
        {
            let reached = components[mode].entrance_components(entrance, graph, flag);
            #[cfg(any(test, feature = "test-support"))]
            {
                reached_components[mode] = reached;
            }
            let visitor = |event| {
                if claimed >= requested {
                    return false;
                }
                let ReachableBucketScanEvent::Item {
                    item_idx: household,
                } = event
                else {
                    return true;
                };
                if self.visited[household] == self.visit {
                    return true;
                }
                self.visited[household] = self.visit;
                match contest {
                    None => self.claim_work[0] += 1,
                    Some(_) => self.contest_work[0] += 1,
                }
                #[cfg(any(test, feature = "test-support"))]
                if trace {
                    candidates += 1;
                }
                let open = match contest {
                    None => self.budgets.available(household, resource, gross_price),
                    Some(round) => {
                        self.budgets
                            .contestable(household, resource, round, gross_price)
                    }
                };
                if open <= 0.0 {
                    return true;
                }
                let access = self.access[household];
                let outward = shares_walk_group(
                    access.walk_origins,
                    access.walk_nodes,
                    destination_groups,
                    nodes,
                );
                let homeward = shares_walk_group(
                    origin_groups,
                    nodes,
                    access.walk_destinations,
                    access.walk_nodes,
                );
                let take = |budgets: &mut super::ConsumerBudgets, units| match contest {
                    None => budgets.claim(household, resource, units, gross_price),
                    Some(round) => {
                        budgets.claim_contested(household, resource, round, units, gross_price)
                    }
                };
                if outward && homeward {
                    let added = take(&mut self.budgets, requested - claimed);
                    claimed += added;
                    #[cfg(any(test, feature = "test-support"))]
                    if trace && added > 0.0 {
                        direct_claims += 1;
                    }
                    return claimed < requested;
                }
                self.last_claim_direct = false;
                self.claim_work[1] += 1;
                #[cfg(any(test, feature = "test-support"))]
                if trace {
                    fallback_needed += 1;
                }
                let [origin, destination] = fallback_ends.get_or_insert_with(|| {
                    [
                        BuildingTripEnds::at_entrance(entrance, true, network, graph),
                        BuildingTripEnds::at_entrance(entrance, false, network, graph),
                    ]
                });
                let home_origin = BuildingTripEnds::origin(access.home, allocator, network, graph);
                let home_destination =
                    BuildingTripEnds::destination(access.home, allocator, network, graph);
                let mut reachable = |from: &BuildingTripEnds, to: &BuildingTripEnds| {
                    if from.has_proven_walk_to(to, &self.walking) {
                        return true;
                    }
                    self.frontage_sensitive = true;
                    from.can_reach(
                        to,
                        access.has_car,
                        network,
                        graph,
                        &mut self.walking,
                        &mut self.query,
                    )
                };
                if (outward || reachable(&home_origin, destination))
                    && (homeward || reachable(origin, &home_destination))
                {
                    claimed += take(&mut self.budgets, requested - claimed);
                }
                claimed < requested
            };
            let index = &self.indices[category][mode];
            let (x, y) = (entrance.door_pos.x, entrance.door_pos.y);
            match contest {
                None => index.scan_nearest_in_rings(reached, x, y, rings, visitor),
                Some(round) => {
                    index.scan_class_in_rings(reached, x, y, rings, classes_above(round), visitor)
                }
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        if trace {
            let key = (
                category,
                resource,
                requested.to_bits(),
                gross_price.to_bits(),
                chunk_for_point(entrance.door_pos.x, entrance.door_pos.y),
                reached_components,
                origin_groups,
                destination_groups,
                nodes,
            );
            crate::debug_log!(
                "economy_phases",
                "consumer_quote key={:?} units={} candidates={} direct={} fallback={} initially_staged={}",
                key,
                claimed.to_bits(),
                candidates,
                direct_claims,
                fallback_needed,
                initial_staged.unwrap_or(0),
            );
        }
        claimed
    }

    fn sync_staged(&mut self, previous: bool) {
        let categories = self.budgets.categories.len();
        for claim in &self.budgets.staged {
            let funds = if previous {
                claim.previous
            } else {
                self.budgets.funds[claim.slot]
            };
            sync_account(
                &mut self.indices,
                &self.access,
                categories,
                claim.slot,
                funds,
            );
        }
    }

    /// Restores exact pre-quote accounts and their spatial eligibility after rejection.
    pub(crate) fn reject(&mut self) {
        let releasing_owner = self.budgets.releasing_owner.is_some();
        if releasing_owner {
            self.bump_quote_revision();
        }
        #[cfg(any(test, feature = "test-support"))]
        {
            if consumer_quote_trace_enabled() {
                crate::debug_log!(
                    "economy_phases",
                    "consumer_quote_reject staged={} releasing_owner={}",
                    self.budgets.staged.len(),
                    releasing_owner
                );
            }
            if releasing_owner {
                trace_consumer_book_changed("reject_releasing_owner");
            }
        }
        // Only releasing an incumbent published provisional eligibility. Ordinary quotes
        // reduce balances without changing the index, so rejection needs no tree writes.
        if self.budgets.releasing_owner.is_some() {
            self.sync_staged(true);
        }
        self.budgets.reject();
    }

    /// Live-book state a later census, household or pass reads, for exact pass-rollback
    /// checks; scan scratch and the planner's lent proofs are excluded.
    #[cfg(any(test, feature = "test-support"))]
    pub fn live_fingerprint_for_test(&self) -> Vec<(&'static str, u64)> {
        let b = &self.budgets;
        crate::exact_fingerprint!("categories" => b.categories, "previous_categories" => b.previous_categories,
            "category_by_resource" => b.category_by_resource, "households" => b.households, "funds" => b.funds,
            "tags" => b.tags, "held" => b.held, "claim_passes" => b.claim_passes,
            "staged_slots" => b.staged_slots, "committed" => b.committed, "owners" => b.owners,
            "free_receipt" => b.free_receipt, "affordable_residents" => b.affordable_residents.to_bits(),
            "unfunded_wageless_residents" => b.unfunded_wageless_residents.to_bits(),
            "access" => self.access, "access_entrances" => self.access_entrances, "indices" => self.indices,
            "components" => self.components, "walking" => self.walking, "walking_revision" => self.walking_revision,
            "revision" => self.revision, "frontage_revision" => self.frontage_revision,
            "frontage_sensitive" => self.frontage_sensitive)
    }

    /// Opens a planning pass directly on this live market. The planner gets its own walking
    /// proofs and route scratch, as a forked book had; [`Self::end_pass`] restores the live
    /// book bit for bit. O(1) unless the walking revision changed, which copies those proofs.
    pub(crate) fn begin_pass(&mut self) {
        self.bump_quote_revision();
        #[cfg(any(test, feature = "test-support"))]
        trace_consumer_book_changed("begin_pass");
        self.budgets.begin_pass();
        let pass = &mut self.pass;
        if pass.revision != self.walking_revision {
            pass.walking.clone_from(&self.walking);
            pass.walking.prepare_query();
            pass.query.clone_from(&self.query);
            pass.revision = self.walking_revision;
        }
        std::mem::swap(&mut self.walking, &mut pass.walking);
        std::mem::swap(&mut self.query, &mut pass.query);
        pass.frontage_sensitive = self.frontage_sensitive;
        pass.open = true;
    }

    /// Rejects any open quote or proof, then restores every account, owner head and receipt
    /// the pass changed, with exactly their bucket eligibility, and the live walking proofs.
    /// Temporary project owners and appended receipts are truncated. O(touched rows).
    pub(crate) fn end_pass(&mut self) {
        self.bump_quote_revision();
        self.reject_revalidation();
        let count = self.budgets.categories.len();
        let access = &self.access;
        let indices = &mut self.indices;
        self.budgets
            .visit_pass_funds(|slot, funds| sync_account(indices, access, count, slot, funds));
        self.budgets.end_pass();
        let pass = &mut self.pass;
        if std::mem::take(&mut pass.open) {
            std::mem::swap(&mut self.walking, &mut pass.walking);
            std::mem::swap(&mut self.query, &mut pass.query);
            self.frontage_sensitive = pass.frontage_sensitive;
        }
    }
}

/// The planner's walking proofs and route scratch, lent to a live market for one pass.
#[derive(Clone, Debug, Default)]
struct PassWalking {
    walking: PedestrianReachability,
    query: crate::simulation::pathing::cch::CchQueryScratch,
    revision: Option<(u32, u64, u64)>,
    frontage_sensitive: bool,
    open: bool,
}

// The class mask of the census claim rounds after `round` (`ECON-36`): bits `round + 1` to
// 63, the last of which also holds the whole claims of the staffing sweeps.
fn classes_above(round: u8) -> u64 {
    u64::MAX.checked_shl(u32::from(round) + 1).unwrap_or(0)
}

fn sync_account(
    indices: &mut [[ReachableBucketIndex; 2]],
    access: &[Access],
    categories: usize,
    slot: usize,
    funds: super::Funds,
) {
    let household = slot / categories;
    let category = slot % categories;
    let available = funds.units > 0.0 && funds.gross_spending > 0.0;
    let access = access[household];
    for (mode, reservations) in access.reservations.iter().enumerate() {
        for &reservation in reservations.iter().flatten() {
            indices[category][mode]
                .set_reserved_available(reservation, available && (mode == 0 || access.has_car));
        }
    }
}

fn shares_walk_group(
    from: [usize; 2],
    from_nodes: [u32; 2],
    to: [usize; 2],
    to_nodes: [u32; 2],
) -> bool {
    from.into_iter().enumerate().any(|(origin, group)| {
        group != usize::MAX
            && to.into_iter().enumerate().any(|(destination, target)| {
                group == target && from_nodes[origin] != to_nodes[destination]
            })
    })
}

#[cfg(any(test, feature = "test-support"))]
crate::exact_hash_fields! {
    Access { home, has_car, can_shop, chunk, components, reservations, walk_origins,
        walk_destinations, walk_nodes }
}

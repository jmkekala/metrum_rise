// SPDX-License-Identifier: GPL-3.0-or-later

//! Test-only work counters for the short performance contracts and scaling attribution.
//!
//! Counters separate algorithmic growth from cache effects: a tier whose counts grow 10× but
//! whose time grows faster is memory-bound. Gameplay and benchmark builds compile every
//! [`add`] call to nothing, so instrumented call sites cost no time outside tests.

/// One counted unit of simulation work. Rows are summed over every call of their pass.
// Some counters are recorded only by test-only search traces.
#[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// Successful building insertions, for hourly fixture churn coverage.
    BuildingsPlaced,
    /// Successful building removals, including deserted-building cleanup.
    BuildingsRemoved,
    /// Hourly demand planning passes.
    PlanningPasses,
    /// Live hourly funding censuses run by employment.
    LiveCensuses,
    /// Residential planning slots skipped because the published census's books were not valid
    /// for the live city (`SIM-02-I`); the zone waits for the next hour.
    ResidentialPlanningSkips,
    /// Commercial planning slots skipped on books not valid for the live city (`SIM-02-I`).
    CommercialPlanningSkips,
    /// Industrial planning slots skipped on books not valid for the live city (`SIM-02-I`).
    IndustrialPlanningSkips,
    /// Action slots whose downgrade and admission planning was skipped on books not valid for
    /// the live city (`SIM-02-I`).
    ActionsPlanningSkips,
    /// Construction epochs opened at planning slots (`SIM-02-I`).
    ConstructionEpochs,
    /// Construction epochs skipped because the published census's books were not valid for
    /// the live city (`SIM-02-I`); the queue's business permits wait for the next slot.
    ConstructionEpochSkips,
    /// Building rows visited across all censuses.
    CensusBuildings,
    /// Project owner rows prepared for planning (live buildings plus parcel slots).
    OwnerSlotsPrepared,
    /// Rebuilds of the projected supplier-source table.
    SupplierSourceRebuilds,
    /// Projected supplier sources produced by those rebuilds.
    SupplierSourcesBuilt,
    /// Rebuilds of the proposed business buyer-site table.
    BuyerSiteRebuilds,
    /// Proposed buyer sites produced by those rebuilds.
    BuyerSitesBuilt,
    /// Nearest-supplier searches.
    SupplierSearches,
    /// Supplier candidates scanned by those searches.
    SupplierCandidates,
    /// Route quotes issued by those searches.
    SupplierRoutes,
    /// Distinct household job-option keys searched.
    JobSearchKeys,
    /// CCH point searches (cost and path).
    CchPointSearches,
    /// CCH bucket many-to-many source searches.
    CchBucketSources,
    /// Operations sized by the funding census's staffing search.
    StaffingOperations,
    /// Worker counts tried by those searches.
    StaffingTrials,
    /// Freight carriers dispatched onto the road (`SIM-02` burst envelope).
    FreightDispatches,
    /// Household arrival carriers launched from the border.
    ArrivalLaunches,
    /// Household shoppers sent to a store with a reserved purchase.
    ShopperDispatches,
    /// Buildings passed through daily settlement.
    BuildingSettlements,
    /// Households passed through daily settlement.
    HouseholdSettlements,
    /// Buildings newly marked deserted.
    Desertions,
    /// Freight loads delivered to a building or the border.
    FreightDeliveries,
    /// Trip failures recorded by the movement pass.
    TripFailures,
    /// Households removed from the dense store.
    HouseholdsRemoved,
    /// Building or household index shifts and reuses: swap-removes, remaps, clears and undo
    /// restores (`SIM-02-I`).
    StructuralChanges,
    /// Funding censuses restarted by a network or structural change during their window.
    CensusRestarts,
    /// Zones whose flow fields a frame's pathing rebuild found marked (`SIM-02-I`).
    FlowFieldZonesDrained,
    /// Flow fields built by a frame's pathing rebuild, car and foot counted apart.
    FlowFieldsBuilt,
    /// Flow fields of a marked zone left as they were: the same sources on the same graph.
    FlowFieldsSkipped,
    /// Business spawns and upgrades an earlier planning slot of the hour planned that a later
    /// slot's proof rejected, dropped from the hour's plan (`SIM-02-I`).
    ReproofDrops,
    /// Building phases whose freight check a freight cooldown turned away (`SIM-02-J`).
    FreightCooldownRejections,
    /// Queued level changes rejected because their building no longer matched their permit
    /// (`SIM-02-J`).
    LevelChangePermitRejections,
    /// Queued admissions dropped because their home left or their border took no arrivals
    /// (`SIM-02-J`).
    AdmissionsDropped,
    /// Cars that missed their turn for a lane-use reason, followed a legal connector and replan
    /// (`[MISSED_TURN]`, `ROAD-94`).
    MissedTurns,
    /// Junction entries that found no connector onto the planned road or detach lane
    /// (`[JUNCTION_MISSING_CONN]`).
    MissingConnections,
    /// Walkers with no destination and a home, their trip taken from them on the way, that
    /// set off home from the end of their lane (`TRAFFIC-24`).
    WalkersHomeAfterCancel,
    /// Drivers with their trip taken from them on the way that turned for home, or for the
    /// building they were going to with no home, from the end of their lane (`TRAFFIC-29`).
    DriversHomeAfterCancel,
    /// Household arrival carriers launched on a drop-off (`PARK-34`).
    ArrivalDropOffs,
    /// Household arrival carriers launched in their own car to a place other than the home
    /// catchment's first free one, found by the wider search (`PARK-34`): before, they walked
    /// in from the border.
    ArrivalWiderPlaces,
    /// Household arrival carriers launched on foot from the border: none since `PARK-34`.
    ArrivalBorderWalks,
    /// Trucks refused a dock at the end of their line on a freight gate's far lane that drove
    /// round to the line on the gate's side (`PARK-32`, `turn_for_near_line`).
    FarSideGateTurns,
    /// The metres of those drives round, from the far lane's end to the gate.
    FarSideGateTurnMetres,
    /// Shoppers the household's hourly phase found standing where their leg ends with no check
    /// taken, checked at the next slot (`PERF-40`): an arrival no step noted.
    ShopperArrivalsAtPhase,
    /// Trip check events run (`PERF-40`): freight, shopper, visit-return and arrival checks,
    /// leftovers included.
    TripChecks,
    /// Borders of generated plots planned and laid (`PARCEL-13` round P13d).
    BorderPlans,
    /// Hedge modules those borders laid.
    BorderModules,
    /// Hedge modules a removed yard handed to a standing neighbour's record.
    BorderHandedOver,
    /// Fences of industrial plots planned (`PARCEL-13` round P13v).
    FencePlans,
    /// Plots whose fence rows were built on the ground (a plan, a ground change or a load).
    FenceRows,
    /// Steps of agents standing off their access path, headed back onto it (`BUILD-09`): their
    /// building's door moved while they were on the lot or off the pavement.
    AccessPathRejoins,
    /// Backward searches of workplace targets for the job searches (`PERF-47`): once per
    /// target and metric.
    CchTargetSearches,
    /// Applicant offers the housing need's walk examined (`DEM-02-C`).
    HousingNeedOffers,
    /// Walks of it that ended at the offer bound with jobs still open.
    HousingNeedBoundHits,
}

/// Number of [`Work`] counters.
#[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
pub const WORK_COUNT: usize = Work::HousingNeedBoundHits as usize + 1;

#[cfg(any(test, feature = "test-support"))]
static COUNTS: [std::sync::atomic::AtomicU64; WORK_COUNT] =
    [const { std::sync::atomic::AtomicU64::new(0) }; WORK_COUNT];
// The same counters, added only while the clock processes an hour's second half: the funding
// census's window (`SIM-02-I`).
#[cfg(any(test, feature = "test-support"))]
static WINDOW_COUNTS: [std::sync::atomic::AtomicU64; WORK_COUNT] =
    [const { std::sync::atomic::AtomicU64::new(0) }; WORK_COUNT];

// Departures of the burst kinds by the absolute minute the clock was processing, so the burst
// envelope counts each in its own minute rather than the frame that ran it (`SIM-02-E`).
#[cfg(any(test, feature = "test-support"))]
static CLOCK_MINUTE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(any(test, feature = "test-support"))]
static LOG_DEPARTURES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(any(test, feature = "test-support"))]
static DEPARTURES: std::sync::Mutex<Vec<(Work, u64)>> = std::sync::Mutex::new(Vec::new());

/// Adds `amount` to one counter. Test builds only; otherwise compiled out.
#[cfg(any(test, feature = "test-support"))]
pub fn add(work: Work, amount: u64) {
    COUNTS[work as usize].fetch_add(amount, std::sync::atomic::Ordering::Relaxed);
    if CLOCK_MINUTE.load(std::sync::atomic::Ordering::Relaxed) % 60 >= 30 {
        WINDOW_COUNTS[work as usize].fetch_add(amount, std::sync::atomic::Ordering::Relaxed);
    }
    if matches!(
        work,
        Work::FreightDispatches | Work::ArrivalLaunches | Work::ShopperDispatches
    ) && LOG_DEPARTURES.load(std::sync::atomic::Ordering::Relaxed)
    {
        let minute = CLOCK_MINUTE.load(std::sync::atomic::Ordering::Relaxed);
        DEPARTURES
            .lock()
            .unwrap()
            .extend(std::iter::repeat_n((work, minute), amount as usize));
    }
}

/// Adds `amount` to one counter. Test builds only; otherwise compiled out.
#[cfg(not(any(test, feature = "test-support")))]
#[inline(always)]
pub fn add(_work: Work, _amount: u64) {}

/// Records the absolute minute the simulation clock is processing. Test builds only.
#[cfg(any(test, feature = "test-support"))]
pub fn set_clock_minute(minute: u64) {
    CLOCK_MINUTE.store(minute, std::sync::atomic::Ordering::Relaxed);
}

/// Records the absolute minute the simulation clock is processing. Test builds only.
#[cfg(not(any(test, feature = "test-support")))]
#[inline(always)]
pub fn set_clock_minute(_minute: u64) {}

// Whether test builds run the operational hour's whole-city consistency checks (`SIM-02-K`).
#[cfg(any(test, feature = "test-support"))]
static CITY_CHECKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Switches the operational hour's test-build consistency checks: the freight reservations
/// against a fresh build, the household member lists against a rebuild and the published
/// census's input supply. Ordinary tests keep them; the serialized timing runners
/// (`PERF-01`, `PERF-07`, the `ROAD-68-G` commit breakdown) switch them off, so test-only work
/// stays out of the timed frames.
#[cfg(any(test, feature = "test-support"))]
pub fn set_city_checks(enabled: bool) {
    CITY_CHECKS.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the operational hour's test-build consistency checks run ([`set_city_checks`]).
#[cfg(any(test, feature = "test-support"))]
pub fn city_checks() -> bool {
    CITY_CHECKS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Starts or stops logging departures with their minute, for one burst-envelope run.
#[cfg(any(test, feature = "test-support"))]
pub fn log_departures(enabled: bool) {
    LOG_DEPARTURES.store(enabled, std::sync::atomic::Ordering::Relaxed);
    DEPARTURES.lock().unwrap().clear();
}

/// Departures logged since the last call, each with the minute it left in.
#[cfg(any(test, feature = "test-support"))]
pub fn take_departures() -> Vec<(Work, u64)> {
    std::mem::take(&mut DEPARTURES.lock().unwrap())
}

/// Cumulative counter values, for subtraction across a measured interval.
#[cfg(any(test, feature = "test-support"))]
pub fn snapshot() -> [u64; WORK_COUNT] {
    std::array::from_fn(|index| COUNTS[index].load(std::sync::atomic::Ordering::Relaxed))
}

/// Cumulative counter values added during hours' second halves.
#[cfg(any(test, feature = "test-support"))]
pub fn window_snapshot() -> [u64; WORK_COUNT] {
    std::array::from_fn(|index| WINDOW_COUNTS[index].load(std::sync::atomic::Ordering::Relaxed))
}

/// Stable report names, in counter order.
#[cfg(any(test, feature = "test-support"))]
pub const WORK_NAMES: [&str; WORK_COUNT] = [
    "buildings_placed",
    "buildings_removed",
    "planning_passes",
    "live_censuses",
    "residential_planning_skips",
    "commercial_planning_skips",
    "industrial_planning_skips",
    "actions_planning_skips",
    "construction_epochs",
    "construction_epoch_skips",
    "census_buildings",
    "owner_slots_prepared",
    "supplier_source_rebuilds",
    "supplier_sources_built",
    "buyer_site_rebuilds",
    "buyer_sites_built",
    "supplier_searches",
    "supplier_candidates",
    "supplier_routes",
    "job_search_keys",
    "cch_point_searches",
    "cch_bucket_sources",
    "staffing_operations",
    "staffing_trials",
    "freight_dispatches",
    "arrival_launches",
    "shopper_dispatches",
    "building_settlements",
    "household_settlements",
    "desertions",
    "freight_deliveries",
    "trip_failures",
    "households_removed",
    "structural_changes",
    "census_restarts",
    "flow_field_zones_drained",
    "flow_fields_built",
    "flow_fields_skipped",
    "reproof_drops",
    "freight_cooldown_rejections",
    "level_change_permit_rejections",
    "admissions_dropped",
    "missed_turns",
    "missing_connections",
    "walkers_home_after_cancel",
    "drivers_home_after_cancel",
    "arrival_drop_offs",
    "arrival_wider_places",
    "arrival_border_walks",
    "far_side_gate_turns",
    "far_side_gate_turn_metres",
    "shopper_arrivals_at_phase",
    "trip_checks",
    "border_plans",
    "border_modules",
    "border_handed_over",
    "fence_plans",
    "fence_rows",
    "access_path_rejoins",
    "cch_target_searches",
    "housing_need_offers",
    "housing_need_bound_hits",
];

/// Hashes a value's `Debug` rendering without building the string. Exact state comparison for
/// the tests and the agent tool (`SIM-02`'s day fingerprint): float rendering round-trips, so
/// equal hashes follow equal bits. Never on a simulation path.
pub fn debug_hash(value: &(impl std::fmt::Debug + ?Sized)) -> u64 {
    use std::hash::Hasher;
    struct Sink(std::collections::hash_map::DefaultHasher);
    impl std::fmt::Write for Sink {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            self.0.write(text.as_bytes());
            Ok(())
        }
    }
    let mut sink = Sink(Default::default());
    std::fmt::write(&mut sink, format_args!("{value:?}")).unwrap();
    sink.0.finish()
}

/// Named per-field [`exact_hash`]es, so a failed comparison names the differing field.
#[cfg(any(test, feature = "test-support"))]
#[macro_export]
macro_rules! exact_fingerprint {
    ($($name:literal => $value:expr),* $(,)?) => {
        vec![$(($name, $crate::debug::work::exact_hash(&$value))),*]
    };
}

/// Inclusive phase attribution. Nested phases deliberately overlap; do not sum their totals.
#[cfg(any(test, feature = "test-support"))]
pub mod phases {
    use super::{WORK_COUNT, WORK_NAMES, snapshot};
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::Instant;

    static ENABLED: AtomicBool = AtomicBool::new(false);
    type PhaseTotal = (&'static str, u64, f64, [u64; WORK_COUNT]);
    static TOTALS: Mutex<Vec<PhaseTotal>> = Mutex::new(Vec::new());

    /// Adds this invocation's inclusive time and work when the scope ends.
    pub struct Guard {
        name: &'static str,
        start: Instant,
        counts: [u64; WORK_COUNT],
    }

    /// Opens a measured scope only while the serialized contract runner is active.
    pub fn enter(name: &'static str) -> Option<Guard> {
        ENABLED.load(Ordering::Relaxed).then(|| Guard {
            name,
            start: Instant::now(),
            counts: snapshot(),
        })
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            let ms = self.start.elapsed().as_secs_f64() * 1000.0;
            let after = snapshot();
            let mut totals = TOTALS.lock().unwrap();
            let index = totals
                .iter()
                .position(|row| row.0 == self.name)
                .unwrap_or_else(|| {
                    totals.push((self.name, 0, 0.0, [0; WORK_COUNT]));
                    totals.len() - 1
                });
            let row = &mut totals[index];
            row.1 += 1;
            row.2 += ms;
            for (i, value) in after.into_iter().enumerate() {
                row.3[i] += value - self.counts[i];
            }
        }
    }

    /// Starts an empty phase report. Only serial ignored contract tests call this.
    pub fn begin() {
        TOTALS.lock().unwrap().clear();
        ENABLED.store(true, Ordering::Relaxed);
    }

    /// Stops attribution and returns named inclusive times and counter deltas.
    pub fn finish() -> serde_json::Value {
        ENABLED.store(false, Ordering::Relaxed);
        let totals = TOTALS.lock().unwrap();
        serde_json::Value::Object(
            totals
                .iter()
                .map(|(name, calls, ms, counts)| {
                    let counts: serde_json::Map<_, _> = WORK_NAMES
                        .iter()
                        .zip(counts)
                        .map(|(name, count)| (name.to_string(), (*count).into()))
                        .collect();
                    (
                        name.to_string(),
                        serde_json::json!({"calls":calls,"inclusive_ms":ms,"counts":counts}),
                    )
                })
                .collect(),
        )
    }
}

/// A value's exact contents for test-only rollback fingerprints ([`exact_fingerprint!`]): the
/// fields its derived `Debug` prints, in the same order, each fed to the hasher directly. Floats
/// go by their bits, so equal hashes follow equal bits as with [`debug_hash`], without its
/// float-to-text conversion per value. Lengths and `Option` tags are hashed, so a moved value
/// changes the hash as its moved `Debug` text did.
#[cfg(any(test, feature = "test-support"))]
pub trait ExactHash {
    /// Feeds this value's contents to `state` in `Debug` order.
    fn exact_hash(&self, state: &mut ExactHasher);

    /// Feeds every value of `values` in order. The numbers feed as many at once as the hasher
    /// takes in one write, 128 bits.
    #[inline]
    fn exact_hash_slice(values: &[Self], state: &mut ExactHasher)
    where
        Self: Sized,
    {
        for value in values {
            value.exact_hash(state);
        }
    }
}

/// Fixed-seed foldhash: deterministic across processes, unlike `RandomState`.
#[cfg(any(test, feature = "test-support"))]
pub type ExactHasher = foldhash::quality::FoldHasher<'static>;

/// One value's [`ExactHash`] under a fixed seed.
#[cfg(any(test, feature = "test-support"))]
pub fn exact_hash(value: &(impl ExactHash + ?Sized)) -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut state = foldhash::quality::FixedState::with_seed(0).build_hasher();
    value.exact_hash(&mut state);
    state.finish()
}

/// Implements [`ExactHash`] for a struct from its fields, in declaration order. The pattern
/// names every field, so a field added to the struct and not listed here fails to compile.
#[cfg(any(test, feature = "test-support"))]
#[macro_export]
macro_rules! exact_hash_fields {
    ($($ty:ident { $($field:ident),* $(,)? })*) => {$(
        impl $crate::debug::work::ExactHash for $ty {
            fn exact_hash(&self, state: &mut $crate::debug::work::ExactHasher) {
                let Self { $($field),* } = self;
                $($crate::debug::work::ExactHash::exact_hash($field, state);)*
            }
        }
    )*};
}

#[cfg(any(test, feature = "test-support"))]
mod exact_hash_impls {
    use super::{ExactHash, ExactHasher};
    use std::hash::Hasher;

    // A number's own write is always inlined, as the hasher's are: a test build leaves it a call
    // for each element of a slice (`CODE-45`).
    macro_rules! integers {
        ($($ty:ty => $write:ident),*) => {$(
            impl ExactHash for $ty {
                #[inline(always)]
                fn exact_hash(&self, state: &mut ExactHasher) {
                    state.$write(*self);
                }
            }
        )*};
    }
    integers!(u8 => write_u8, u16 => write_u16, i8 => write_i8, i32 => write_i32,
        i64 => write_i64);

    // The numbers the books hold in long slices: as many as fill one write of 128 bits together.
    macro_rules! packed {
        ($($ty:ty => $write:ident, $bits:expr, [$($name:ident << $shift:literal),*]);*) => {$(
            impl ExactHash for $ty {
                #[inline(always)]
                fn exact_hash(&self, state: &mut ExactHasher) {
                    state.$write($bits(*self));
                }

                fn exact_hash_slice(values: &[Self], state: &mut ExactHasher) {
                    let (packs, rest) = values.as_chunks::<{ [$($shift),*].len() }>();
                    for &[$($name),*] in packs {
                        state.write_u128($(($bits($name) as u128) << $shift)|*);
                    }
                    for value in rest {
                        value.exact_hash(state);
                    }
                }
            }
        )*};
    }
    packed!(u64 => write_u64, std::convert::identity, [a << 0, b << 64];
        usize => write_usize, std::convert::identity, [a << 0, b << 64];
        f64 => write_u64, f64::to_bits, [a << 0, b << 64];
        u32 => write_u32, std::convert::identity, [a << 0, b << 32, c << 64, d << 96];
        f32 => write_u32, f32::to_bits, [a << 0, b << 32, c << 64, d << 96]);

    impl ExactHash for bool {
        #[inline(always)]
        fn exact_hash(&self, state: &mut ExactHasher) {
            state.write_u8(u8::from(*self));
        }
    }

    impl ExactHash for std::num::NonZeroUsize {
        #[inline(always)]
        fn exact_hash(&self, state: &mut ExactHasher) {
            state.write_usize(self.get());
        }
    }

    impl ExactHash for godot::prelude::Vector2 {
        #[inline(always)]
        fn exact_hash(&self, state: &mut ExactHasher) {
            self.x.exact_hash(state);
            self.y.exact_hash(state);
        }
    }

    impl<T: ExactHash> ExactHash for [T] {
        fn exact_hash(&self, state: &mut ExactHasher) {
            state.write_usize(self.len());
            T::exact_hash_slice(self, state);
        }
    }

    impl<T: ExactHash, const N: usize> ExactHash for [T; N] {
        fn exact_hash(&self, state: &mut ExactHasher) {
            self.as_slice().exact_hash(state);
        }
    }

    impl<T: ExactHash> ExactHash for Vec<T> {
        fn exact_hash(&self, state: &mut ExactHasher) {
            self.as_slice().exact_hash(state);
        }
    }

    impl<T: ExactHash> ExactHash for Option<T> {
        fn exact_hash(&self, state: &mut ExactHasher) {
            match self {
                None => state.write_u8(0),
                Some(value) => {
                    state.write_u8(1);
                    value.exact_hash(state);
                }
            }
        }
    }

    impl<T: ExactHash> ExactHash for std::ops::Range<T> {
        fn exact_hash(&self, state: &mut ExactHasher) {
            self.start.exact_hash(state);
            self.end.exact_hash(state);
        }
    }

    impl<K: ExactHash, V: ExactHash> ExactHash for std::collections::BTreeMap<K, V> {
        fn exact_hash(&self, state: &mut ExactHasher) {
            state.write_usize(self.len());
            for (key, value) in self {
                key.exact_hash(state);
                value.exact_hash(state);
            }
        }
    }

    macro_rules! tuples {
        ($(($($name:ident),+)),*) => {$(
            impl<$($name: ExactHash),+> ExactHash for ($($name,)+) {
                #[allow(non_snake_case)]
                fn exact_hash(&self, state: &mut ExactHasher) {
                    let ($($name,)+) = self;
                    $($name.exact_hash(state);)+
                }
            }
        )*};
    }
    tuples!((A, B), (A, B, C), (A, B, C, D), (A, B, C, D, E));
}

#[cfg(test)]
mod exact_hash_tests {
    use super::{ExactHash, exact_hash};

    // Every bit of every element of a slice reaches the hash, in a full write and past the last
    // one, and so do the slice's length and order.
    fn each_bit_counts<T: ExactHash + Copy>(bits: u32, of: impl Fn(u64) -> T) {
        for len in 0..=9_usize {
            let words: Vec<u64> = (0..len as u64).map(|i| 0x0101_0203 * (i + 1)).collect();
            let hash = |words: &[u64]| {
                let values: Vec<T> = words.iter().map(|&word| of(word)).collect();
                exact_hash(&values)
            };
            let mut seen = std::collections::HashSet::from([hash(&words)]);
            for at in 0..len {
                for bit in 0..bits {
                    let mut changed = words.clone();
                    changed[at] ^= 1 << bit;
                    assert!(seen.insert(hash(&changed)), "length {len}, element {at}, bit {bit}");
                }
            }
            assert!(seen.insert(hash(&[&words[..], &[0]].concat())), "length {len} and one more");
            let mut turned = words.clone();
            turned.reverse();
            assert!(len < 2 || seen.insert(hash(&turned)), "length {len}, reversed");
        }
    }

    #[test]
    fn a_slices_hash_reads_every_bit_of_its_numbers() {
        each_bit_counts(64, |word| word);
        each_bit_counts(64, |word| word as usize);
        each_bit_counts(64, f64::from_bits);
        each_bit_counts(32, |word| word as u32);
        each_bit_counts(32, |word| f32::from_bits(word as u32));
    }
}

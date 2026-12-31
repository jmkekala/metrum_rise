// SPDX-License-Identifier: GPL-3.0-or-later

//! Core data layout for the agent simulation.
//!
//! # Memory layout
//!
//! [`AgentSystem`] uses a Structure-of-Arrays (SoA) layout provided by the `soa_derive` crate.
//! This enables cache-friendly bulk iteration and ensures all fields are kept in sync.

// `soa_derive`'s expansion writes `field: field` for every column of `Agent`.
#![allow(clippy::redundant_field_names)]

use super::household_members::HouseholdMembers;
use super::inspection::{EndedInspection, InspectedAgent, TripTrouble};
use super::tick::{
    GridlockChecker, LaneBucketScratch, StrandedWalkers, TripFailureLog, TripQueryScratch,
};
use crate::simulation::core::handles::{Handle, HandleTable};
use soa_derive::StructOfArray;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU32, AtomicUsize};

/// Stable reference to one agent (`docs/simulation.md#entity-handles`).
pub type AgentHandle = Handle<Agent>;

/// Added to the day in [`Agent::ill`] while the patient waits at home for an ambulance (`CIV-04`);
/// an illness lasts far fewer days than that.
pub(crate) const AMBULANCE_CALLED: u8 = 1 << 7;

/// One entry of a lane bucket ([`AgentSystem::lane_buckets`]): its body's centre (its lane
/// distance, but for a combination, `TRAFFIC-50`), its index, and half the length its body takes
/// in the lane (`TRAFFIC-38`, `lane_body`). The half length fills the tuple's padding: an entry stays 16 bytes, and
/// a gap test reads its neighbour's length from the entry it already loads.
pub type LaneEntry = (f32, usize, f32);
const _: () = assert!(std::mem::size_of::<LaneEntry>() == 16);

/// Single agent data structure used for SoA generation.
#[derive(StructOfArray)]
#[soa_derive(Debug, Clone)]
pub struct Agent {
    /// Index into `BuildingAllocator::buildings` for the agent's home. `usize::MAX` = homeless (immigrating).
    pub home_building: usize,
    /// Index into `HouseholdSystem::households` for the agent's shared household record.
    pub household_id: usize,
    /// Resident lifecycle class. One of the `AGE_*` constants in `agents::mod`.
    pub age_group: u8,
    /// Day the resident was born (negative before day 1); its age is the day less this. Set when
    /// its household is created; [`NO_BIRTH_DAY`](super::NO_BIRTH_DAY) for a vehicle, an arrival
    /// carrier and an agent spawned by hand.
    pub birth_day: i32,
    /// Highest education finished, an `EducationTier`: the highest job level it may hold. Drawn
    /// for an adult when its household is created (`ECON-35`), earned at school by a child
    /// (`ECON-78`).
    pub education: u8,
    /// Staffed school days of a child, or days at a university of a student (`ECON-78`); zero
    /// for an adult.
    pub schooling: u8,
    /// Level of the job held, an `EducationTier`, set at hiring; zero without a job.
    pub job_level: u8,
    /// The day of its illness, 1 for the first, 0 for a well resident (`CIV-04`). Who is ill starts
    /// no trip to work or school. With [`AMBULANCE_CALLED`] added while its patient waits for an
    /// ambulance: whoever wants the day reads `AgentSystem::ill_day`.
    pub ill: u8,
    /// Pending resident count carried by a border-origin household arrival car; `0` for normal
    /// agents.
    pub pending_household_size: u16,
    /// Adults approved for this arrival carrier; ignored when pending size is zero.
    pub pending_household_adults: u16,
    /// Elders approved for this arrival carrier; remaining pending members are children.
    pub pending_household_elders: u16,
    /// Schooling of this arrival carrier's approved adults (`AdultSchooling`'s byte).
    pub pending_household_schooling: u8,
    /// Stable freight shipment id carried by this vehicle; `u64::MAX` means ordinary resident.
    pub freight_shipment_id: u64,
    /// Index into `BuildingAllocator::buildings` for the agent's workplace. `usize::MAX` = unemployed.
    pub work_building: usize,
    /// Index of the school or university a child or student has a place at (`ECON-78`);
    /// `usize::MAX` for none.
    pub school_building: usize,
    /// Whether a child with a place asks for a quicker one, its home having changed; without one,
    /// whether it asks for a university, on the day it turns 18 only.
    pub school_asks: bool,
    /// Index of the hospital whose bed an ill resident holds (`CIV-04`), from the moment it is
    /// given until it ends; `usize::MAX` for none, and always for a well one.
    pub care_building: usize,

    /// World-space X position (metres).
    pub pos_x: f32,
    /// World-space Z position (metres, Godot forward axis).
    pub pos_y: f32,
    /// Runtime-stable identifier used by render interpolation; not persisted in saves.
    pub render_id: u64,

    /// Current activity: `0` = Home, `1` = Work, `2` = shopping task or other visit.
    pub activity: u8,
    /// Current transit phase. One of the `TRANSIT_*` constants defined in this module.
    pub transit: u8,
    /// Internal clock for journey duration calculation.
    pub journey_start_time: f32,
    /// Stable authored schedule seed used for repeatable departure offsets.
    pub schedule_seed: u32,
    /// Cached one-way home-to-work estimate in authored minutes.
    pub cached_commute_minutes: u16,
    /// Earliest operational time when the cached commute estimate may be refreshed.
    pub next_commute_refresh_time: f32,
    /// Operational day for the next cached work/home departure; `u32::MAX` means not cached.
    pub next_departure_day: u32,
    /// Minute-of-day for the next cached work/home departure.
    pub next_departure_minute: u16,
    /// Building the cached departure starts from; `usize::MAX` means not cached.
    pub next_departure_origin_building: usize,
    /// Building the cached departure targets; `usize::MAX` means no cached departure.
    pub next_departure_target_building: usize,
    /// Activity to apply when the cached departure starts.
    pub next_departure_activity: u8,
    /// Work building whose runtime work-profile lookup is cached.
    pub cached_schedule_work_building: usize,
    /// Index into `OperationalClockRuntimeTuning::work_profiles`; `u16::MAX` means no profile.
    pub cached_work_profile_index: u16,

    /// Building the agent is currently inside. `usize::MAX` = on the road.
    pub current_building: usize,
    /// Building the agent is travelling toward. `usize::MAX` = no active destination.
    pub target_building: usize,
    /// Economy-selected destination building for the next idle departure.
    pub planned_target_building: usize,
    /// Border node target for freight exports; `u32::MAX` when not carrying export freight.
    pub freight_target_border_node: u32,
    /// Graph node the agent is currently at or most recently passed through.
    pub current_node: u32,
    /// Planned road-graph endpoint that the origin frontage leg routes toward.
    pub planned_attach_node: u32,
    /// Planned road-graph endpoint from which the destination frontage leg begins.
    pub planned_detach_node: u32,
    /// Exact lane ID to enter after the short egress leg. `u32::MAX` if there is no current plan.
    pub planned_attach_lane_id: u32,
    /// Exact lane ID used for the final frontage approach and network exit. `u32::MAX` if invalid.
    pub planned_detach_lane_id: u32,
    /// Exact lane distance where `ACCESS_EGRESS` transitions into the live network.
    pub planned_attach_lane_d: f32,
    /// Exact lane distance where the live network transitions into `ACCESS_INGRESS`.
    pub planned_detach_lane_d: f32,
    /// Compact authoritative trip-plan metadata. See the `ACCESS_*` constants in `mod.rs`.
    pub access_flags: u8,
    /// Earliest simulation time at which trip planning or replanning may be attempted again.
    pub next_replan_time: f32,
    /// Consecutive failed live network/access replans, preserved so reload cannot reset recovery.
    pub network_replan_failures: u8,

    /// Index into `RegionGraph::edges` for the edge the agent is currently traversing.
    pub current_edge: usize,
    /// Currently traversed lane ID in `LaneSystem`. `usize::MAX` if off-network.
    pub current_lane_id: usize,
    /// Distance (in metres) travelled along the `current_lane_id`.
    pub lane_distance: f32,
    /// Source lane for an active lane-change maneuver. `u32::MAX` means no active lane change.
    pub lane_change_from_lane_id: u32,
    /// Lane distance where the active lane-change S-curve started.
    pub lane_change_start_d: f32,
    /// Longitudinal distance over which the active lane-change S-curve completes.
    pub lane_change_length_m: f32,
    /// The lane a car or truck crosses on its access leg to or from the far side of its road
    /// (`PARK-32`): while set on an `ACCESS_INGRESS` or `ACCESS_EGRESS` agent, the agent holds an
    /// entry in that lane's bucket at its `lane_distance`, the crossing's distance on that lane.
    /// `u32::MAX` when it crosses nothing.
    pub crossing_lane: u32,
    /// Seconds a car or truck has waited for a gap to cross (`PARK-32`) or to join a lane
    /// (`TRAFFIC-45`): in its lane at a far-side detach point, where it gives up at
    /// `CROSSING_GIVE_UP_S`; or leaving, at an access mouth, at its lane point or held off the
    /// lane there, where from `CROSSING_GIVE_UP_S` on it holds its place in its attach lane, a
    /// stop line at its `lane_distance` (at the line itself while it crosses). `CROSSING_GAVE_UP`
    /// (below zero) once it gave up entering, until it leaves the road; zero otherwise.
    pub crossing_wait_s: f32,
    /// Time spent held below free-flow speed by traffic in the current lane.
    pub overtake_blocked_time_s: f32,
    /// Remaining cooldown before another discretionary overtaking/return lane change may start.
    pub overtake_cooldown_s: f32,
    /// Current movement speed in m/s. Updated each tick by the IDM model (cars) or held constant
    /// (pedestrians). Initialised to the edge speed limit on first lane entry.
    pub speed: f32,
    /// Current transit mode. One of the `MODE_*` constants.
    pub transit_mode: u8,
    /// Economy-selected next activity to execute on the next idle departure.
    pub planned_activity: u8,

    /// Sequence of node IDs forming the planned route.
    pub current_path: Vec<u32>,
    /// Index into the active route buffer: `current_path`.
    pub current_path_index: usize,
    /// A walker's sidewalk on each road of `current_path` (`ROAD-74`): entry `k` is the
    /// `Lane::lane_idx` of the foot lane from node `k` to node `k + 1`, its route's lane
    /// witness. Built at the route's first junction, so empty until then and for cars; cleared
    /// with every new route. Derived, not saved: a loaded walker rebuilds the same witness.
    pub walk_lanes: Vec<i8>,

    /// `true` if the agent owns a car and drove to their current location.
    pub has_car: bool,
    /// Persistent private vehicle itinerary; the car remains independent of this agent.
    pub parking_trip: super::ParkingTrip,
    /// Remaining days the agent is locked to their current job after a voluntary switch.
    /// Settlement day from which the agent may look for a new job
    /// ([`AgentSystem::settlement_days`]); a passive deadline, never decremented.
    pub job_lock_until_day: u32,
    /// Consecutive days the agent has gone without receiving wages from their employer.
    /// Resets to zero when wages are paid. Rises above `JOB_UNPAID_ABANDON_DAYS` to
    /// allow breaking the lock early at a failing employer.
    pub consecutive_unpaid_days: u8,
    /// Type of vehicle the agent uses (if driving). One of the `VEHICLE_*` constants.
    pub vehicle_type: u8,

    /// Variant for pedestrian models (0-3: Male A, Male B, Female A, Female B).
    pub pedestrian_type: u8,
    /// `true` on a trip on foot taken by bicycle (`ROAD-153`, `cycling`); written as each trip
    /// sets off, saved with the transit mode.
    pub cycling: bool,
    /// Visual-only current cycle of the walk animation in `[0, 1]`.
    pub walk_phase: f32,
}

/// Prepared movement category, retaining one byte of scratch storage per agent.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MovementClaimMode {
    /// Ordinary parallel movement with no possible lateral decision this step.
    Parallel = 0,
    /// Dynamic handoffs or replans that must run in stable agent order.
    Dynamic = 1,
    /// A fixed lateral candidate whose target already has a deterministic reservation owner.
    Lateral = 2,
    /// Valid node-origin route whose first lane has no physical entry gap.
    HeldEntry = 3,
    /// A car on its way out of a lot, not crossing a lane (`PERF-33`): the parallel part runs its
    /// step when the step stays off every lane, and leaves it untouched for the serial part, in
    /// agent order with the dynamic handoffs, when it may test or claim a lane.
    Egress = 4,
}

/// Simulation-wide agent system.
///
/// Refactored to use `soa_derive` for robust parallel array management.
pub struct AgentSystem {
    /// The backing SoA storage.
    pub agents: AgentVec,
    /// Stable [`AgentHandle`]s of the dense agents; saved with the store.
    pub handles: HandleTable<Agent>,
    /// Daily settlements run so far: the clock of job locks (`job_lock_until_day`). Saved.
    pub settlement_days: u32,
    /// Each household's members in ascending agent index (`SIM-02-I`), kept by the lifecycle
    /// and membership mutators. Derived: rebuilt on load.
    pub(super) household_members: HouseholdMembers,
    /// Household arrival carriers that may still be on their way in (`SIM-02-E`); pending
    /// arrivals are recounted from it. Derived: rebuilt from the carriers on load.
    pub arrival_carriers: Vec<AgentHandle>,
    /// Arrival carriers spawned since SimCore last paced their departures, in spawn order.
    pub held_arrivals: Vec<AgentHandle>,
    /// Global simulation time for this system.
    pub sim_time: f32,
    /// Running count of pathfinding calls this session, used for benchmark logging.
    pub pathfind_count: AtomicU32,
    /// Retained per-lane traffic occupancy snapshot for IDM gap lookup and lane entry checks.
    /// Indexed by lane ID; each entry is `(body centre, agent_idx, half_length)`
    /// ([`LaneEntry`]) sorted ascending by dist.
    ///
    /// Contains physical current-lane occupancy plus source-lane ghost occupancy for active
    /// lane changes. Overlap correction is run before source-lane ghosts are inserted.
    pub lane_buckets: Vec<Vec<LaneEntry>>,
    /// Dedup flag array — `lane_is_dirty[lid] == true` if lane `lid` has been pushed to this
    /// tick. Sized alongside `lane_buckets`. Cleared via `dirty_lanes` rather than a full scan.
    pub lane_is_dirty: Vec<bool>,
    /// Compact list of lane IDs that were touched this tick (no duplicates).
    /// Used to clear only the dirty buckets at the start of the next tick.
    pub dirty_lanes: Vec<usize>,
    /// Live lane-agent count represented by the retained occupancy snapshot.
    pub lane_bucket_live_agent_count: usize,
    /// Lane count represented by the retained occupancy snapshot.
    pub lane_bucket_snapshot_lane_count: usize,
    /// Agents `0..count` the retained occupancy snapshot represents; agents appended after it
    /// join at the next tick, and swap-removes patch it in place.
    pub lane_bucket_snapshot_agent_count: usize,
    /// True once `lane_buckets` matches the current authoritative lane state.
    pub lane_bucket_snapshot_valid: bool,
    /// Scratch list of agents whose active lane change also occupies their source lane.
    pub lane_change_ghost_agents: Vec<usize>,
    /// Retained scratch of the parallel lane-bucket fill; derived state, never saved.
    pub(crate) lane_bucket_scratch: LaneBucketScratch,
    /// Test builds: the snapshot was patched since its last fill, so the next tick compares it
    /// with a rebuild.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) lane_bucket_patched: bool,
    /// Live external vehicles and local passing reservations.
    pub(crate) road_bodies: super::tick::RoadBodies,
    /// Approach decisions shared by braking and movement.
    pub junctions: super::tick::Junctions,
    /// Combinations in the city (`TRAFFIC-50`): the gate of the tail rule (`TailRule`), kept by the
    /// one insert and the one removal of an agent. Derived: counted again on load and after a
    /// demolition undo.
    pub combinations: usize,
    /// Per-tick reservation owner by lane ID; `usize::MAX` means unclaimed.
    /// Fixed lateral moves choose the lowest agent index in parallel before dynamic handoffs.
    pub lane_claim_owner: Vec<AtomicUsize>,
    /// Prepared movement categories used to dispatch claims and skip redundant lateral decisions.
    pub movement_claim_modes: Vec<MovementClaimMode>,
    /// The `Egress` steps the parallel part left for the serial part this tick, in ascending
    /// agent order; scratch kept for its storage (`PERF-33`).
    pub movement_deferred: Vec<usize>,
    /// Test switch: every car egress runs in the serial part, as before `PERF-33`.
    #[cfg(any(test, feature = "test-support"))]
    pub serial_egress: bool,
    /// Test switch: no pupil sets out for its school, as before `ECON-78` round AE-S2.
    #[cfg(any(test, feature = "test-support"))]
    pub pupils_stay_home: bool,
    /// Scratch buffer: per-lane speed sum for the low-frequency frontage delay cache.
    pub lane_speed_sum: Vec<f32>,
    /// Scratch buffer: per-lane vehicle count for the low-frequency frontage delay cache.
    pub lane_vehicle_cnt: Vec<u32>,
    /// Scratch buffer: each agent's lane for the frontage delay sums, `u32::MAX` for agents
    /// that are not cars on a lane (`SIM-02-K`).
    pub(crate) frontage_lanes: Vec<u32>,
    /// Monotonic source for transient render IDs assigned to newly spawned agents.
    pub(crate) next_render_id: u64,
    /// Last allocator building-reference revision that was scrubbed against this agent store.
    pub(crate) last_building_ref_scrub_revision: u64,
    /// Traffic-debug scratch: last observed visible pedestrian X position.
    pub(crate) traffic_debug_last_pos_x: Vec<f32>,
    /// Traffic-debug scratch: last observed visible pedestrian Z position.
    pub(crate) traffic_debug_last_pos_y: Vec<f32>,
    /// Traffic-debug scratch: accumulated no-progress time for visible pedestrians.
    pub(crate) traffic_debug_stationary_s: Vec<f32>,
    /// Traffic-debug scratch: next simulation time at which a stationary line may be emitted.
    pub(crate) traffic_debug_next_log_time: Vec<f32>,
    /// The agent the inspector follows; repaired by swap-remove, never saved.
    pub(super) inspected: Option<InspectedAgent>,
    /// Set when removing the inspected agent ended its inspection.
    pub(super) inspection_ended: Option<EndedInspection>,
    /// The inspected agent's latest trip failure line, if it failed since it was picked.
    pub(super) inspected_failure: Option<String>,
    /// What that failure means to the player, until the agent is on its way again.
    pub(super) inspected_trouble: Option<TripTrouble>,
    /// Trip failure flood control and collection buffer (`DEBUG-06`); never saved.
    pub trip_failures: TripFailureLog,
    /// The stranded walkers and where they wait (`ROAD-74`); derived, rebuilt on load.
    pub(crate) stranded: StrandedWalkers,
    /// One route-query scratch value per deterministic parallel movement slice.
    ///
    /// The slices are retained between ticks so route storage is prepared once per topology
    /// revision instead of allocating from an agent loop. This derived state is never saved.
    pub(crate) movement_query_shards: Vec<TripQueryScratch>,
    /// Route-query scratch for serial movement, including dynamic handoffs and small populations.
    /// This is separate from the parallel shards so the caller thread cannot change its cache.
    pub(crate) movement_serial_query: TripQueryScratch,
    /// Ordered requests for scheduled parking retries, drained by SimCore after movement.
    pub parking_retries: Vec<(AgentHandle, u16)>,
    /// Completed delivery-only carriers, consumed after movement through normal swap removal.
    pub(crate) completed_parking_deliveries: Vec<AgentHandle>,
    /// Arrival carriers whose car the ordered parking phase parked this tick, in commit order;
    /// SimCore drains it after movement in the same frame, so it is empty between frames and
    /// never saved: the household steps out of the car there (`PARK-35`).
    pub parked_arrivals: Vec<AgentHandle>,
    /// Residents a removed building put out, or turned for home on their way to it, whose
    /// household has a car (`TRAFFIC-66`): `settle_displaced_cars` sends the drivers among them
    /// home by it before the next tick or save, so it is never saved.
    pub(super) put_out: Vec<AgentHandle>,
    /// This tick's arrival notes by agent index, merged into [`Self::trip_arrivals`] at the
    /// tick's end (`tick/arrivals.rs`, `PERF-40`); scratch, empty between ticks.
    pub(super) trip_arrival_notes: Vec<usize>,
    /// Agents whose step ended a trip's leg, in agent order: `SimCore::schedule_trip_arrivals`
    /// drains it after movement in the same frame and checks each trip's owner at the next
    /// slot, so it is empty between frames and never saved (`PERF-40`).
    pub trip_arrivals: Vec<AgentHandle>,
    /// Service visitors whose visit ended while they were still on their way: their arrival
    /// ends it (`VisitReturn`, `PERF-40`). Sorted by handle bits. Derived: a load rebuilds it
    /// from the travelling visitors and the pending visit events.
    pub overdue_visits: Vec<AgentHandle>,
    /// The ordered parking phase's candidate lists (`tick/parking/candidates.rs`).
    pub(crate) parking_work: super::tick::ParkingWork,
    /// The wait-for cycle check's state between checks (`TRAFFIC-14`): per-lane stamps sized
    /// to the lane topology and the previous check's cycles.
    pub gridlock: GridlockChecker,
}

impl Deref for AgentSystem {
    type Target = AgentVec;

    fn deref(&self) -> &Self::Target {
        &self.agents
    }
}

impl DerefMut for AgentSystem {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.agents
    }
}

impl Default for AgentSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentSystem {
    /// Creates a new, empty agent system.
    pub fn new() -> Self {
        Self {
            agents: AgentVec::new(),
            handles: HandleTable::default(),
            settlement_days: 0,
            household_members: HouseholdMembers::default(),
            arrival_carriers: Vec::new(),
            held_arrivals: Vec::new(),
            sim_time: 0.0,
            pathfind_count: AtomicU32::new(0),
            lane_buckets: Vec::new(),
            lane_is_dirty: Vec::new(),
            dirty_lanes: Vec::new(),
            lane_bucket_live_agent_count: 0,
            lane_bucket_snapshot_lane_count: 0,
            lane_bucket_snapshot_agent_count: 0,
            lane_bucket_snapshot_valid: false,
            lane_change_ghost_agents: Vec::new(),
            lane_bucket_scratch: LaneBucketScratch::default(),
            #[cfg(any(test, feature = "test-support"))]
            lane_bucket_patched: false,
            junctions: Default::default(),
            road_bodies: Default::default(),
            combinations: 0,
            lane_claim_owner: Vec::new(),
            movement_claim_modes: Vec::new(),
            movement_deferred: Vec::new(),
            #[cfg(any(test, feature = "test-support"))]
            serial_egress: false,
            #[cfg(any(test, feature = "test-support"))]
            pupils_stay_home: false,
            lane_speed_sum: Vec::new(),
            lane_vehicle_cnt: Vec::new(),
            frontage_lanes: Vec::new(),
            next_render_id: 0,
            last_building_ref_scrub_revision: u64::MAX,
            traffic_debug_last_pos_x: Vec::new(),
            traffic_debug_last_pos_y: Vec::new(),
            traffic_debug_stationary_s: Vec::new(),
            traffic_debug_next_log_time: Vec::new(),
            inspected: None,
            inspection_ended: None,
            inspected_failure: None,
            inspected_trouble: None,
            trip_failures: TripFailureLog::default(),
            stranded: StrandedWalkers::default(),
            movement_query_shards: Vec::new(),
            movement_serial_query: TripQueryScratch::default(),
            parking_retries: Vec::new(),
            completed_parking_deliveries: Vec::new(),
            parked_arrivals: Vec::new(),
            put_out: Vec::new(),
            trip_arrival_notes: Vec::new(),
            trip_arrivals: Vec::new(),
            overdue_visits: Vec::new(),
            parking_work: Default::default(),
            gridlock: GridlockChecker::default(),
        }
    }

    /// Stable handle of agent `index`; agents appended to the store directly get theirs first.
    pub fn agent_handle(&mut self, index: usize) -> AgentHandle {
        self.handles.register_appended(self.agents.len());
        self.handles.handle(index)
    }

    /// Current dense index of `handle`'s agent, or `None` once it has left the city.
    pub fn resolve_agent(&self, handle: AgentHandle) -> Option<usize> {
        self.handles
            .resolve(handle)
            .filter(|&index| index < self.agents.len())
    }

    /// Allocates a runtime-stable render ID for one newly inserted agent.
    pub fn allocate_render_id(&mut self) -> u64 {
        let render_id = self.next_render_id;
        self.next_render_id = self.next_render_id.saturating_add(1);
        render_id
    }

    /// Counts the combinations again after agents were placed in the store directly. O(agents).
    pub fn recount_combinations(&mut self) {
        self.combinations = self
            .agents
            .vehicle_type
            .iter()
            .filter(|&&vehicle_type| super::is_combination(vehicle_type))
            .count();
    }

    /// Invalidates the retained lane occupancy snapshot after external lane-state mutation.
    pub fn invalidate_lane_bucket_snapshot(&mut self) {
        self.lane_bucket_snapshot_valid = false;
    }
}

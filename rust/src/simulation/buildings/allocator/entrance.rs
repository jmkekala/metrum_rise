// SPDX-License-Identifier: GPL-3.0-or-later

//! Derived entrance/access cache built from building placement, asset anchors, and live lanes.

use crate::assets::AnchorType;
use crate::assets::asset::validation::ZONE_CELL_M;
use crate::simulation::buildings::allocator::rim::RimEnd;
use crate::simulation::buildings::allocator::site_source::{Site, SiteSource};
use crate::config::AGENT_DRIVEWAY_SPEED_MS;
use crate::simulation::buildings::allocator::walk_ways::{
    WALK_WAY_POINTS, place_way, way_length,
};
use crate::simulation::buildings::allocator::{
    Building, BuildingAllocator, BuildingEntrance, LandId,
};
use crate::simulation::network::TransitNetwork;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::lanes::{LaneSystem, LaneType};
use crate::simulation::network::types::{TransitFlags, TransitType, VehicleFrontageAccess};
use crate::simulation::pathing::cch::CchCostsFrom;
use godot::prelude::Vector2;
use rayon::prelude::*;

const INVALID_LANE_ID: usize = usize::MAX;

/// The most vehicle lanes a car or truck crosses between its own lane and the kerb of the access
/// it enters or leaves on the far side of its road (`PARK-32`): one, the oncoming lane of a 1+1
/// road or the near lane of a two-lane one-way road. A crossing vehicle holds one entry in the
/// crossed lane's bucket; a wider road would need one per lane.
pub(crate) const MAX_CROSSED_LANES: usize = 1;

/// How far a far-side access must lie from both ends of every vehicle lane of its road
/// (`PARK-32`, `PARK-37`): one truck length, so a crossing truck stands clear of the junction
/// mouth. A car coming off a connector behind it stops short or is held on the connector by the
/// entry-slot test; the gap test does not see it there. Gates on the 8 m grid lie exactly this
/// far from a lane end, so the test allows [`CROSSING_CLEARANCE_SLACK_M`].
pub(crate) const CROSSING_JUNCTION_CLEARANCE_M: f32 = crate::config::TRUCK_BODY_LENGTH_M;

/// The float slack of the clearance test: a gate exactly [`CROSSING_JUNCTION_CLEARANCE_M`] from a
/// lane end projects within a few f32 steps of it either way (lane clips and the station's sample).
pub(crate) const CROSSING_CLEARANCE_SLACK_M: f32 = 1e-3;

/// What a far-side access costs in the plan beyond its driven path (`PARK-32`): the expected wait
/// for a gap, a fixed price since the wait is not known when the trip is planned.
pub(crate) const CROSSING_PENALTY_S: f32 = 5.0;

/// What a car or truck on one lane crosses to or from a kerb of that lane's road (`PARK-32`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaneCrossing {
    /// The lane serves the kerb: nothing is crossed.
    Nothing,
    /// The crossing rule holds: one lane (the id) is crossed, at least
    /// [`CROSSING_JUNCTION_CLEARANCE_M`] from every vehicle lane's ends. The vehicle waits for a
    /// gap in it and holds it while it crosses.
    Tested(usize),
    /// More than [`MAX_CROSSED_LANES`] lanes, or too near a lane end: no lot, dock or gate is
    /// reached across them, and a door (which keeps its reach from before `PARK-32`) is crossed
    /// to as before, with no gap test.
    Untested,
}

/// What a vehicle on lane `lane_id` crosses at `point` to or from kerb `side` of its road
/// (`PARK-32`): the one rule both the legality of an access and the runtime crossing read.
/// O(lanes on the edge × their points), allocation-free.
pub(crate) fn lane_crossing(
    lanes: &LaneSystem,
    lane_id: usize,
    side: i8,
    point: Vector2,
) -> LaneCrossing {
    crossing_rule(lanes, lane_id, side, || point).0
}

/// The lane a vehicle on lane `lane_id` crosses under the rule ([`lane_crossing`]) at the point
/// `point()` to or from kerb `side`, and that point projected on it: `None` unless the rule
/// tests a crossing. The point is computed only where a lane is crossed, and the projection is
/// the one the clearance test made. O(lanes on the edge × their points) where a lane is crossed,
/// O(lanes on the edge) otherwise; allocation-free.
pub(crate) fn tested_crossing(
    lanes: &LaneSystem,
    lane_id: usize,
    side: i8,
    point: impl FnOnce() -> Vector2,
) -> Option<(usize, f32)> {
    match crossing_rule(lanes, lane_id, side, point) {
        (LaneCrossing::Tested(crossed), crossed_d) => Some((crossed, crossed_d)),
        _ => None,
    }
}

// The crossing rule at the point `point()`, read only when one lane is crossed, with the point's
// distance along the crossed lane where the rule tests the crossing (else 0).
fn crossing_rule(
    lanes: &LaneSystem,
    lane_id: usize,
    side: i8,
    point: impl FnOnce() -> Vector2,
) -> (LaneCrossing, f32) {
    let (count, Some(nearest)) = lanes_crossed(lanes, lane_id, side) else {
        return (LaneCrossing::Nothing, 0.0);
    };
    if count > MAX_CROSSED_LANES {
        return (LaneCrossing::Untested, 0.0);
    }
    let point = point();
    // A crossing truck stands clear of the junction mouth at either end (`PARK-37`).
    // The crossed lane is one of them: its projection is the crossing's distance on it.
    let mut crossed_d = 0.0;
    let clear = lanes.edge_lanes.get(&lanes.lanes[lane_id].edge_id).is_some_and(|ids| {
        ids.iter()
            .filter(|&&id| lanes.lanes[id].lane_type == LaneType::Vehicle)
            .all(|&id| {
                let lane = &lanes.lanes[id];
                let d = BuildingAllocator::project_point_to_polyline_s(&lane.geometry, point);
                if id == nearest {
                    crossed_d = d;
                }
                let clearance = CROSSING_JUNCTION_CLEARANCE_M - CROSSING_CLEARANCE_SLACK_M;
                d >= clearance && lane.length - d >= clearance
            })
    });
    if clear {
        (LaneCrossing::Tested(nearest), crossed_d)
    } else {
        (LaneCrossing::Untested, 0.0)
    }
}

// The vehicle lanes between lane `lane_id` and kerb `side` of its edge: how many, and the one
// nearest the lane. Lanes are ordered across the road by `lane_idx` (forward lanes `0, 1, ..`
// outward, backward `-1, -2, ..`), the kerb of side `-1` lying beyond the highest, as the
// frontage lanes take it (`derive_car_lanes`). O(lanes on the edge), allocation-free.
fn lanes_crossed(lanes: &LaneSystem, lane_id: usize, side: i8) -> (usize, Option<usize>) {
    let Some(lane) = lanes.lanes.get(lane_id) else {
        return (0, None);
    };
    let Some(edge_lanes) = lanes.edge_lanes.get(&lane.edge_id) else {
        return (0, None);
    };
    let mut count = 0;
    let mut nearest: Option<(i8, usize)> = None;
    for &other in edge_lanes {
        let candidate = &lanes.lanes[other];
        if candidate.lane_type != LaneType::Vehicle || other == lane_id {
            continue;
        }
        // Distance across the road from `lane`, in lanes, toward the kerb of `side`.
        let toward = if side == -1 {
            candidate.lane_idx - lane.lane_idx
        } else {
            lane.lane_idx - candidate.lane_idx
        };
        if toward <= 0 {
            continue;
        }
        count += 1;
        if nearest.is_none_or(|(best, id)| (toward, other) < (best, id)) {
            nearest = Some((toward, other));
        }
    }
    (count, nearest.map(|(_, id)| id))
}

const ENTRANCE_FOOT_VALID: u8 = 0x01;
const ENTRANCE_CAR_VALID: u8 = 0x02;
const ENTRANCE_FOOT_FWD_VALID: u8 = 0x04;
const ENTRANCE_FOOT_BKW_VALID: u8 = 0x08;
const ENTRANCE_CAR_FWD_VALID: u8 = 0x10;
const ENTRANCE_CAR_BKW_VALID: u8 = 0x20;
// The entrance lies on a turning circle's rim (`ROAD-149`): its station is exactly the road's
// start or end. Kept by `derive_flags`, unlike the others.
const ENTRANCE_ON_RIM: u8 = 0x40;

impl BuildingEntrance {
    /// Whether the entrance lies on a turning circle's rim (`ROAD-149`), reached across the
    /// disc's centre from the road's end, by both its lanes. O(1).
    #[inline]
    pub(crate) fn on_rim(&self) -> bool {
        self.flags & ENTRANCE_ON_RIM != 0
    }

    /// Whether a car that comes from, or leaves to, the road's start (`toward_start`) or its end
    /// would drive round the turning circle this entrance lies on: from the circle's own node.
    /// The entrance is left and reached by the road's other end alone. O(1).
    #[inline]
    pub(crate) fn loops_from(&self, toward_start: bool) -> bool {
        self.on_rim() && toward_start == (self.entrance_s_m <= 0.0)
    }

    /// Moves the entrance to the circle end `rim` of its road: its station that end exactly, both
    /// lanes kept and neither crossed. O(lanes on the edge), allocation-free.
    pub(crate) fn move_to_rim(&mut self, rim: &RimEnd, graph: &RegionGraph, lanes: &LaneSystem) {
        let length_m = graph.get_edge(self.edge_idx).map_or(0.0, |edge| edge.physical_length);
        self.entrance_s_m = if rim.at_start { 0.0 } else { length_m };
        self.vehicle_frontage_access = VehicleFrontageAccess::SameSideOnly;
        self.flags |= ENTRANCE_ON_RIM;
        BuildingAllocator::refresh_entrance_lanes(self, graph, lanes);
    }
}

/// Exact proposed-door inputs; network generations cover frontage geometry and lane IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DemandSiteEntranceKey {
    door: Option<[u32; 2]>,
    // Where the door's paved way meets its street (`PARK-40`), the way's last point.
    street_end: Option<[u32; 2]>,
    edge: usize,
    side: i8,
    topology: u32,
    lanes: u64,
}

/// Exact entrance inputs for derived geometry/proofs, including every floating-point bit.
/// Unrelated allocator revisions may retain work only when this key is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize)]
pub(crate) struct BuildingEntranceKey {
    edge: usize,
    side: i8,
    frontage: VehicleFrontageAccess,
    geometry: [u32; 6],
    lanes: [usize; 4],
    flags: u8,
}

impl BuildingEntranceKey {
    /// Captures the complete current door, lane and access configuration without allocation.
    pub(crate) fn new(entrance: &BuildingEntrance) -> Self {
        Self {
            edge: entrance.edge_idx,
            side: entrance.side,
            frontage: entrance.vehicle_frontage_access,
            geometry: [
                entrance.entrance_s_m,
                entrance.door_pos.x,
                entrance.door_pos.y,
                entrance.curb_pos.x,
                entrance.curb_pos.y,
                entrance.walk_m,
            ]
            .map(f32::to_bits),
            lanes: [
                entrance.foot_lane_fwd,
                entrance.foot_lane_bkw,
                entrance.car_lane_fwd,
                entrance.car_lane_bkw,
            ],
            flags: entrance.flags,
        }
    }
}

#[derive(Clone, Copy)]
struct FreightCarCandidate {
    total_time_s: f32,
    origin_rank: u8,
    destination_rank: u8,
    attach_lane_id: usize,
    detach_lane_id: usize,
    attach_lane_d: f32,
    detach_lane_d: f32,
}

/// Fixed freight access geometry for a door, reusable until its entrance or lanes change.
/// Traffic-dependent frontage times remain priced by the query.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FreightEntranceAccess {
    edge_idx: usize,
    // Departure and arrival slots indexed by the existing deterministic node rank.
    departure: [Option<FreightAccessEnd>; 2],
    arrival: [Option<FreightAccessEnd>; 2],
}

#[derive(Clone, Copy, Debug)]
struct FreightAccessEnd {
    node: u32,
    lane_id: usize,
    lane_d: f32,
    local_time_s: f32,
}

impl FreightEntranceAccess {
    /// Projects each usable car lane once; storage is fixed and query-local allocation is absent.
    pub(crate) fn new(
        entrance: &BuildingEntrance,
        network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Self {
        let mut access = Self {
            edge_idx: entrance.edge_idx,
            ..Self::default()
        };
        let Some(edge) = graph
            .get_edge(entrance.edge_idx)
            .filter(|edge| !edge.deleted)
        else {
            return access;
        };
        for (rank, lane_id) in [entrance.car_lane_fwd, entrance.car_lane_bkw]
            .into_iter()
            .enumerate()
        {
            if lane_id == INVALID_LANE_ID {
                continue;
            }
            let Some(lane_d) =
                projected_lane_distance_for_entrance(entrance, lane_id, network, graph)
            else {
                continue;
            };
            let Some(distance) =
                local_access_distance_car(entrance, lane_id, lane_d, network, graph)
            else {
                continue;
            };
            let arrival_node = if rank == 0 {
                edge.start_node
            } else {
                edge.end_node
            };
            let departure_node = if rank == 0 {
                edge.end_node
            } else {
                edge.start_node
            };
            let end = FreightAccessEnd {
                node: arrival_node,
                lane_id,
                lane_d,
                local_time_s: local_access_time_s(distance),
            };
            if lane_origin_node(lane_id, network, graph) == Some(arrival_node)
                && !entrance.loops_from(rank == 0)
            {
                access.arrival[rank] = Some(end);
            }
            if lane_terminal_node(lane_id, network, graph) == Some(departure_node)
                && !entrance.loops_from(rank == 1)
            {
                access.departure[1 - rank] = Some(FreightAccessEnd {
                    node: departure_node,
                    ..end
                });
            }
        }
        access
    }

    /// Prices a directed delivery using prepared access and current frontage penalties.
    pub(crate) fn eta_to(
        &self,
        destination: &Self,
        network: &TransitNetwork,
        graph: &RegionGraph,
        mut network_time_s: impl FnMut(u32, u32) -> Option<f32>,
    ) -> Option<f32> {
        let mut best: Option<FreightCarCandidate> = None;
        for origin_rank in [0_u8, 1_u8] {
            for destination_rank in [0_u8, 1_u8] {
                let Some(candidate) = freight_candidate_between_access(
                    origin_rank,
                    destination_rank,
                    self,
                    destination,
                    network,
                    graph,
                    &mut network_time_s,
                ) else {
                    continue;
                };
                if best
                    .as_ref()
                    .is_none_or(|current| freight_candidate_better(&candidate, current))
                {
                    best = Some(candidate);
                }
            }
        }
        best.map(|candidate| candidate.total_time_s)
    }

    /// Prices arrivals from a prepared network-cost table, preserving border ETA arithmetic.
    /// The table includes zero at each allowed source, and unreachable nodes return `None`.
    pub(crate) fn eta_from_network(
        &self,
        network: &TransitNetwork,
        graph: &RegionGraph,
        mut cost_to: impl FnMut(u32) -> Option<f32>,
    ) -> Option<f32> {
        self.arrival
            .iter()
            .flatten()
            .filter_map(|end| {
                let frontage = frontage_time_s(end.lane_id, end.lane_d, false, network, graph)?;
                let seconds = cost_to(end.node)? + frontage + end.local_time_s;
                seconds.is_finite().then_some(seconds)
            })
            .min_by(f32::total_cmp)
    }
}

#[derive(Clone, Copy)]
struct FreightBorderCandidate {
    total_time_s: f32,
    destination_rank: u8,
    detach_lane_id: usize,
    detach_lane_d: f32,
}

impl BuildingAllocator {
    pub(crate) fn rebuild_entrance_cache(&mut self, graph: &RegionGraph, lanes: &LaneSystem) {
        let traffic_debug = crate::debug::Channel::Traffic.enabled();
        let old_entrances = traffic_debug.then(|| self.entrances.clone());
        #[cfg(test)]
        {
            self.work_for_test[0] += 1;
        }
        reserve_entrance_rows(&mut self.entrances, self.buildings.len());
        let sites = SiteSource::new(&self.registry);
        // Main-thread network and asset edits reach here outside any pool (CODE-17).
        crate::thread_pools::install(|| {
            self.buildings
                .par_iter()
                .map(|building| Self::derive_building_entrance(building, graph, lanes, sites))
                .collect_into_vec(&mut self.entrances)
        });
        self.walk_ways.rebuild(&self.buildings, &self.entrances, sites);
        self.entrances_dirty = false;
        self.bump_entrance_ref_revision();
        // Entrances choose the flow fields' source nodes (`SIM-02-I`): each zone's sources
        // are compared again at the next frame and its fields rebuilt only if they changed.
        self.dirty_zones = [true; 3];
        if let Some(old_entrances) = old_entrances.as_deref() {
            log_entrance_cache_rebuild(old_entrances, &self.entrances, &self.buildings);
        }
        #[cfg(debug_assertions)]
        self.check_doors_are_walked(graph);
    }

    // `ROAD-109`, in test builds: every building on a live road stands on a side walked to. A
    // bulldozed road's buildings are not the rule's case. O(buildings).
    #[cfg(debug_assertions)]
    fn check_doors_are_walked(&self, graph: &RegionGraph) {
        for (index, building) in self.buildings.iter().enumerate() {
            let (edge_idx, side) = (building.edge_idx, building.side);
            if let Some(edge) = graph.get_edge(edge_idx).filter(|edge| !edge.deleted) {
                assert!(
                    edge.walked_on_side(side),
                    "building {index} stands on side {side} of edge {edge_idx}, which has no sidewalk",
                );
            }
        }
    }

    /// [`Self::rebuild_entrance_cache`] for a cache that was current before an edit changed the
    /// entrance inputs of only `changed` (ascending building indices): their attachment, or the
    /// geometry or lanes of the edge they front. Re-derives those in parallel and keeps the
    /// rest, with the full rebuild's revision bump and flow-field source check. A cache that is
    /// not current rebuilds whole. `O(changed / P)`.
    pub(crate) fn rebuild_entrances_of(
        &mut self,
        changed: &[usize],
        graph: &RegionGraph,
        lanes: &LaneSystem,
    ) {
        if self.entrances.len() != self.buildings.len() {
            self.rebuild_entrance_cache(graph, lanes);
            return;
        }
        let traffic_debug = crate::debug::Channel::Traffic.enabled();
        let old_entrances = traffic_debug.then(|| self.entrances.clone());
        #[cfg(test)]
        {
            self.work_for_test[1] += changed.len() as u64;
        }
        let derived: Vec<BuildingEntrance> = crate::thread_pools::install(|| {
            changed
                .par_iter()
                .map(|&building_idx| {
                    Self::derive_building_entrance(
                        &self.buildings[building_idx],
                        graph,
                        lanes,
                        SiteSource::new(&self.registry),
                    )
                })
                .collect()
        });
        for (&building_idx, entrance) in changed.iter().zip(derived) {
            self.entrances[building_idx] = entrance;
        }
        if self.walk_ways.len() == self.buildings.len() {
            self.walk_ways
                .update(changed, &self.buildings, &self.entrances, SiteSource::new(&self.registry));
        } else {
            self.walk_ways
                .rebuild(&self.buildings, &self.entrances, SiteSource::new(&self.registry));
        }
        self.entrances_dirty = false;
        self.bump_entrance_ref_revision();
        self.dirty_zones = [true; 3];
        if let Some(old_entrances) = old_entrances.as_deref() {
            log_entrance_cache_rebuild(old_entrances, &self.entrances, &self.buildings);
        }
        // Test builds prove the local update equals a full derivation.
        #[cfg(debug_assertions)]
        {
            let mut full = Vec::new();
            crate::thread_pools::install(|| {
                let sites = SiteSource::new(&self.registry);
                Self::derive_entrances_of(&self.buildings, graph, lanes, sites, &mut full)
            });
            if let Some(missed) = (0..full.len()).find(|&i| full[i] != self.entrances[i]) {
                panic!(
                    "local entrance update missed building {missed}: {:?} != {:?}",
                    self.entrances[missed], full[missed]
                );
            }
            let mut ways = super::walk_ways::WalkWays::default();
            ways.rebuild(&self.buildings, &full, SiteSource::new(&self.registry));
            if let Some(missed) =
                (0..full.len()).find(|&i| ways.way(i) != self.walk_ways.way(i))
            {
                panic!("local walk way update missed building {missed}");
            }
            self.check_doors_are_walked(graph);
            // A road edit's lanes are real, so its doors have their foot lanes.
            for &building_idx in changed {
                let entrance = &self.entrances[building_idx];
                assert!(
                    entrance.door_pos == Vector2::ZERO
                        || graph.get_edge(entrance.edge_idx).is_none_or(|edge| edge.deleted)
                        || entrance.flags & ENTRANCE_FOOT_VALID != 0,
                    "building {building_idx}'s door has no foot lane: {entrance:?}"
                );
            }
        }
    }

    /// Test builds, after an edit's entrance repair (`PARCEL-65`): the cache is current and
    /// every cached entrance equals its derivation from the graph and lanes as they stand, and
    /// the door audit of a whole rebuild holds. Changes nothing. `O(B / P)`.
    #[cfg(test)]
    pub(crate) fn assert_entrances_derived(&self, graph: &RegionGraph, lanes: &LaneSystem) {
        assert!(
            !self.entrances_dirty && self.entrances.len() == self.buildings.len(),
            "the entrance cache is current after the repair"
        );
        let mut full = Vec::new();
        Self::derive_entrances_of(&self.buildings, graph, lanes, self.sites(), &mut full);
        if let Some(missed) = (0..full.len()).find(|&i| full[i] != self.entrances[i]) {
            panic!(
                "the repair left building {missed}'s entrance stale: {:?} != {:?}",
                self.entrances[missed], full[missed]
            );
        }
        // The door audit exists with debug assertions only (a release test build has none).
        #[cfg(debug_assertions)]
        self.check_doors_are_walked(graph);
    }

    /// Rebuilds saved entrances using the live catalogue before its ownership is transferred.
    pub(crate) fn rebuild_loaded_entrance_cache(
        &mut self,
        graph: &RegionGraph,
        lanes: &LaneSystem,
        sites: SiteSource<'_>,
    ) {
        reserve_entrance_rows(&mut self.entrances, self.buildings.len());
        let (buildings, entrances) = (&self.buildings, &mut self.entrances);
        crate::thread_pools::install(|| {
            buildings
                .par_iter()
                .map(|building| Self::derive_building_entrance(building, graph, lanes, sites))
                .collect_into_vec(entrances)
        });
        self.walk_ways.rebuild(&self.buildings, &self.entrances, sites);
        self.entrances_dirty = false;
        self.bump_entrance_ref_revision();
    }

    /// Derives the entrances of `buildings` into `out` as [`Self::rebuild_entrance_cache`]
    /// does for the live store: for a copy of the store (the census input copy, `SIM-02-I`).
    /// O(buildings), parallel.
    pub(crate) fn derive_entrances_of(
        buildings: &[Building],
        graph: &RegionGraph,
        lanes: &LaneSystem,
        sites: SiteSource<'_>,
        out: &mut Vec<BuildingEntrance>,
    ) {
        crate::thread_pools::install(|| {
            buildings
                .par_iter()
                .map(|building| Self::derive_building_entrance(building, graph, lanes, sites))
                .collect_into_vec(out)
        });
    }

    /// Appends the derived entrance for a newly appended building to a clean cache.
    pub(crate) fn append_entrance_cache_for_building(
        &mut self,
        building_idx: usize,
        graph: &RegionGraph,
        lanes: &LaneSystem,
    ) -> bool {
        if building_idx >= self.buildings.len()
            || building_idx + 1 != self.buildings.len()
            || self.entrances.len() != building_idx
        {
            return false;
        }
        let entrance = Self::derive_building_entrance(
            &self.buildings[building_idx],
            graph,
            lanes,
            SiteSource::new(&self.registry),
        );
        if self.walk_ways.len() == building_idx {
            self.walk_ways
                .push(&self.buildings[building_idx], &entrance, SiteSource::new(&self.registry));
        }
        self.entrances.push(entrance);
        if self.walk_ways.len() != self.entrances.len() {
            self.walk_ways
                .rebuild(&self.buildings, &self.entrances, SiteSource::new(&self.registry));
        }
        self.entrances_dirty = self.entrances.len() != self.buildings.len();
        self.bump_entrance_ref_revision();
        true
    }

    /// The entrance building `building_idx` derives now, as a cache rebuild would derive it,
    /// whether or not the cache is current: for digests that a loaded game, whose cache is
    /// rebuilt at load, must reproduce (`SIM-02-J`). O(door derivation).
    pub(crate) fn derived_entrance(
        &self,
        building_idx: usize,
        graph: &RegionGraph,
        lanes: &LaneSystem,
    ) -> BuildingEntrance {
        Self::derive_building_entrance(&self.buildings[building_idx], graph, lanes, self.sites())
    }

    fn derive_building_entrance(
        building: &Building,
        graph: &RegionGraph,
        lanes: &LaneSystem,
        sites: SiteSource<'_>,
    ) -> BuildingEntrance {
        let site = sites.site_of(building);
        let (edge_idx, side) = (building.edge_idx, building.side);
        Self::derive_site_entrance(
            Vector2::new(building.center_x, building.center_y),
            building.facing_dir,
            edge_idx,
            side,
            site.as_ref(),
            graph,
            lanes,
        )
    }

    /// The entrance an explicit building would have at `preview`'s pose, as the placed one's is
    /// derived; for `near_side` from its near lane alone, as a truck and trailer uses it
    /// (`PARK-49`). `None` for an asset not registered. O(anchors + lanes at the frontage).
    pub(crate) fn explicit_site_entrance(
        &self,
        asset_id: &str,
        preview: &super::placement::ExplicitServicePlacementPreview,
        near_side: bool,
        graph: &RegionGraph,
        lanes: &LaneSystem,
    ) -> Option<BuildingEntrance> {
        let site = Site::of_asset(self.registry.get(asset_id)?);
        let mut entrance = Self::derive_site_entrance(
            preview.center_2d,
            preview.facing_dir,
            preview.edge_idx,
            preview.side,
            Some(&site),
            graph,
            lanes,
        );
        if near_side {
            entrance.vehicle_frontage_access = VehicleFrontageAccess::SameSideOnly;
            Self::refresh_entrance_lanes(&mut entrance, graph, lanes);
        }
        Some(entrance)
    }

    /// Uses the placement transform and actual asset door without allocating a temporary building.
    /// Work is bounded by the candidate asset's anchors and its frontage lane geometry.
    pub(crate) fn demand_site_entrance(
        &self,
        parcel_id: LandId,
        asset_id: &str,
        parcels: Option<&crate::simulation::parcels::book::ParcelBook>,
        graph: &RegionGraph,
        lanes: &LaneSystem,
    ) -> Option<BuildingEntrance> {
        self.demand_site_entrance_reusing(
            parcel_id, asset_id, parcels, graph, lanes, 0, None,
        )
        .map(|(_, entrance)| entrance)
    }

    /// Reuses a prepared entrance only when its complete geometry inputs still match.
    /// Lookup and key construction allocate nothing, but for a larger variant of a building on a
    /// generated plot ([`Self::level_change_pose`]); a miss projects onto frontage geometry.
    /// `_zoning` no longer acts (`PARCEL-12` round Z2a2); callers outside this module still
    /// pass it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn demand_site_entrance_reusing(
        &self,
        parcel_id: LandId,
        asset_id: &str,
        parcels: Option<&crate::simulation::parcels::book::ParcelBook>,
        graph: &RegionGraph,
        lanes: &LaneSystem,
        topology: u32,
        previous: Option<(DemandSiteEntranceKey, &BuildingEntrance)>,
    ) -> Option<(DemandSiteEntranceKey, BuildingEntrance)> {
        let asset = self.registry.get(asset_id)?;
        let authored = asset.manifest.building.as_ref()?;
        // The site the asked asset would have here, not yet placed (a candidate, or a variant of
        // a standing building): the asset's own on its own lot (`PARCEL-13` round P13b).
        let candidate = Site::of_asset(asset);
        // A built parcel's building: its door from its pose and its street from its
        // attachment (`docs/parcels.md` section 18.2); it is found by handle. A free parcel
        // key's proposed site: the pose and street its plot gives the asset now (round G2),
        // none without the book.
        match parcel_id.kind() {
            super::LandKind::Built(id) => {
                let index = (self.building_handles).resolve(*self.parcel_buildings.get(&id)?)?;
                let building = self.buildings.get(index)?;
                let mut center = Vector2::new(building.center_x, building.center_y);
                // A building on a generated plot: the asked asset's generated site for the
                // building's plot choice, its pose the one a level change gives it (`BUILD-09`),
                // on the saved rectangle where a level change is refused.
                let generated = (building.plot_choice)
                    .and_then(|choice| Some((choice, Site::generated(asset, choice)?)));
                let candidate = match generated {
                    Some((choice, site)) => {
                        if building.asset_id != asset_id
                            && let Some(saved) = parcels.and_then(|book| book.built().site(id))
                            && let Some(need) = (asset.plots.as_ref())
                                .and_then(|p| p.as_ref().ok()?.layout_need(choice))
                        {
                            center = match self.level_change_pose(index, asset, parcels) {
                                Some((_, (center, _))) => center,
                                None => {
                                    let pose = saved.pose(&need).to_engine();
                                    Vector2::new(pose.center_x, pose.center_y)
                                }
                            };
                        }
                        site
                    }
                    None => candidate,
                };
                let door = Self::site_door_position(center, building.facing_dir, Some(&candidate));
                Some(self.demand_site_entrance_at(
                    door,
                    center,
                    building.facing_dir,
                    (building.edge_idx, building.side),
                    &candidate,
                    graph,
                    lanes,
                    topology,
                    previous,
                ))
            }
            super::LandKind::Free(key) => {
                let (center, facing, road, drive) =
                    self.free_land_pose(parcels?, key, asset_id, graph)?;
                // a house proposed on residential-low land stands on its generated plot
                let candidate = Site::of_placed(
                    asset,
                    drive,
                    [authored.lot_width_cells, authored.lot_depth_cells],
                );
                let door = Self::site_door_position(center, facing, Some(&candidate));
                Some(self.demand_site_entrance_at(
                    door, center, facing, road, &candidate, graph, lanes, topology, previous,
                ))
            }
            // No land has no proposed site, and no lot can exist in a loaded city (`PARCEL-12`
            // decision D3, round Z2a1's load guard).
            super::LandKind::None => None,
        }
    }

    // The proposed site's entrance at a door, a pose and a street: its walkers' way, the key the
    // kept entrance is compared by, and the entrance kept or derived. `O(way)`, and the
    // derivation on a miss.
    #[allow(clippy::too_many_arguments)]
    fn demand_site_entrance_at(
        &self,
        door: Option<Vector2>,
        center: Vector2,
        facing: Vector2,
        (edge, side): (usize, i8),
        site: &Site<'_>,
        graph: &RegionGraph,
        lanes: &LaneSystem,
        topology: u32,
        previous: Option<(DemandSiteEntranceKey, &BuildingEntrance)>,
    ) -> (DemandSiteEntranceKey, BuildingEntrance) {
        // The way the placed building's walkers will walk, placed as its own is (`PARK-40`).
        let mut way = [Vector2::ZERO; WALK_WAY_POINTS];
        let count = match (door, site.door_way.as_deref()) {
            (Some(_), Some(local)) => place_way(
                local,
                center,
                facing,
                site.asset.manifest.building_frontage_forward(),
                &mut way,
            ),
            _ => 0,
        };
        let way = &way[..count];
        let key = DemandSiteEntranceKey {
            door: door.map(|door| [door.x.to_bits(), door.y.to_bits()]),
            street_end: way.last().map(|end| [end.x.to_bits(), end.y.to_bits()]),
            edge,
            side,
            topology,
            lanes: lanes.revision(),
        };
        let entrance = match previous {
            Some((old, entrance)) if old == key => entrance.clone(),
            _ => {
                let rim = Self::rim_of_lot(site, center, facing, edge, graph);
                Self::derive_walked_entrance(door, way, key.edge, key.side, rim, graph, lanes)
            }
        };
        (key, entrance)
    }

    fn derive_site_entrance(
        center: Vector2,
        facing: Vector2,
        edge_idx: usize,
        side: i8,
        site: Option<&Site<'_>>,
        graph: &RegionGraph,
        lanes: &LaneSystem,
    ) -> BuildingEntrance {
        let door = Self::site_door_position(center, facing, site);
        let mut way = [Vector2::ZERO; WALK_WAY_POINTS];
        let count = site
            .zip(door)
            .and_then(|(site, _)| {
                let frontage = site.asset.manifest.building_frontage_forward();
                site.door_way
                    .as_deref()
                    .map(|local| place_way(local, center, facing, frontage, &mut way))
            })
            .unwrap_or(0);
        let rim = site.and_then(|site| Self::rim_of_lot(site, center, facing, edge_idx, graph));
        Self::derive_walked_entrance(door, &way[..count], edge_idx, side, rim, graph, lanes)
    }

    // The turning circle a site at `center` facing `facing` stands round (`ROAD-149`): the one
    // its lot's front centre faces, as its street attachment finds it. O(1) on a road without a
    // circle.
    fn rim_of_lot(
        site: &Site<'_>,
        center: Vector2,
        facing: Vector2,
        edge_idx: usize,
        graph: &RegionGraph,
    ) -> Option<RimEnd> {
        let edge = graph.get_edge(edge_idx)?;
        RimEnd::ends(graph, edge).next()?;
        let front = site.world_front(ZONE_CELL_M, center, facing).front;
        RimEnd::fronting(graph, edge_idx, front)
    }

    // A door's entrance with the asset's paved way placed in the world (`PARK-40`, D1 option
    // A1): its station, `curb_pos`, lanes and flags come from where the way meets its street,
    // its last point, and `walk_m` is the way's length and the step from there to `curb_pos`.
    // Without a way (fewer than two points) it is the door's entrance as before, bit for bit;
    // without a foot lane the station still moves but no walker walks it (`walk_m` 0).
    // At a turning circle's end `rim` the station is that end (`ROAD-149`), and the walker's kerb
    // point where the walk leaves the mouth. O(way points + door derivation), no allocation.
    fn derive_walked_entrance(
        door: Option<Vector2>,
        way: &[Vector2],
        edge_idx: usize,
        side: i8,
        rim: Option<RimEnd>,
        graph: &RegionGraph,
        lanes: &LaneSystem,
    ) -> BuildingEntrance {
        let street_end = (way.len() >= 2).then(|| way[way.len() - 1]);
        let mut entrance =
            Self::derive_door_entrance(door, street_end, edge_idx, side, graph, lanes);
        if let Some(rim) = rim.filter(|_| door.is_some()) {
            entrance.move_to_rim(&rim, graph, lanes);
            derive_curb_pos(&mut entrance, rim.centre, lanes);
        }
        if let Some(end) = street_end
            && entrance.flags & ENTRANCE_FOOT_VALID != 0
        {
            entrance.walk_m = way_length(way) + end.distance_to(entrance.curb_pos);
        }
        entrance
    }

    fn site_door_position(
        center: Vector2,
        facing: Vector2,
        site: Option<&Site<'_>>,
    ) -> Option<Vector2> {
        let site = site?;
        let anchor = site.main_entrance()?;
        let (basis_x, basis_z) =
            building_local_xz_basis(facing, site.asset.manifest.building_frontage_forward());
        Some(center + basis_x * anchor.position[0] + basis_z * anchor.position[2])
    }

    /// Reuses ordinary lane derivation for a retained parking endpoint at its exact driveway.
    /// O(edge geometry + local lanes), edit/load only; no building owner is required after removal.
    pub(crate) fn parking_access_at(door: Vector2, curb: Vector2, edge_idx: usize, side: i8, graph: &RegionGraph, lanes: &LaneSystem) -> BuildingEntrance {
        let mut entrance = Self::derive_door_entrance(Some(door),None,edge_idx,side,graph,lanes);
        if let Some(edge) = graph.get_edge(edge_idx) {
            entrance.entrance_s_m = Self::project_point_to_polyline_s(&edge.physical_geometry,curb);
            entrance.curb_pos = curb;
            entrance.vehicle_frontage_access =
                Self::vehicle_access_at(graph, edge_idx, side, entrance.entrance_s_m, lanes);
            derive_car_lanes(&mut entrance,edge,side,&frontage_lanes(lanes,edge_idx,edge,side));
            derive_flags(&mut entrance);
            // a kerb point within a turning circle's walk is its rim's (`ROAD-149`)
            let rim = RimEnd::ends(graph, edge).find(|end| end.gap_m(curb) <= 0.0);
            if let Some(rim) = rim {
                entrance.move_to_rim(&rim, graph, lanes);
            }
        }
        entrance
    }

    /// The vehicle access of a lot, driveway, dock, gate or one-way kerb place at station
    /// `station_s` of edge `edge_idx` on side `side` (`PARK-32`): `BothSides` when a car or truck
    /// may cross to or from the far side there, `SameSideOnly` otherwise. Crossing needs a road
    /// without a raised median (the edge's own policy, `ROAD-80`) and the crossing rule
    /// ([`lane_crossing`]) from the far lane; a far lane that crosses nothing (a one-way road's
    /// only lane) is always allowed. A building door keeps the edge's policy alone, as before
    /// `PARK-32`. O(lanes on the edge × their points), edit and load only.
    pub(crate) fn vehicle_access_at(
        graph: &RegionGraph,
        edge_idx: usize,
        side: i8,
        station_s: f32,
        lanes: &LaneSystem,
    ) -> VehicleFrontageAccess {
        let Some(edge) = graph.get_edge(edge_idx).filter(|edge| edge.physical_length > 1e-6)
        else {
            return VehicleFrontageAccess::SameSideOnly;
        };
        if edge.effective_vehicle_frontage_access() == VehicleFrontageAccess::SameSideOnly {
            return VehicleFrontageAccess::SameSideOnly;
        }
        let far = best_vehicle_lane(lanes, edge_idx, side == 1);
        if far == INVALID_LANE_ID {
            return VehicleFrontageAccess::SameSideOnly;
        }
        let point = Self::sample_pos_on_edge(graph, edge_idx, station_s / edge.physical_length);
        match lane_crossing(lanes, far, side, point) {
            LaneCrossing::Untested => VehicleFrontageAccess::SameSideOnly,
            LaneCrossing::Nothing | LaneCrossing::Tested(_) => VehicleFrontageAccess::BothSides,
        }
    }

    /// Re-derives a cached entrance's lane ids from its retained edge and side, so a copy kept
    /// outside the allocator survives lane renumbering. O(lanes on the edge), allocation-free.
    pub(crate) fn refresh_entrance_lanes(entrance: &mut BuildingEntrance, graph: &RegionGraph, lanes: &LaneSystem) {
        entrance.foot_lane_fwd = INVALID_LANE_ID;
        entrance.foot_lane_bkw = INVALID_LANE_ID;
        entrance.car_lane_fwd = INVALID_LANE_ID;
        entrance.car_lane_bkw = INVALID_LANE_ID;
        if let Some(edge) = graph.get_edge(entrance.edge_idx) {
            let side = entrance.side;
            let found = frontage_lanes(lanes, entrance.edge_idx, edge, side);
            derive_foot_lanes(entrance, edge, &found);
            derive_car_lanes(entrance, edge, side, &found);
        }
        derive_flags(entrance);
    }

    // `street_end`: where the door's paved way meets its street (`PARK-40`); the station is
    // taken there instead of at the door. `None` keeps the door's own station.
    fn derive_door_entrance(
        door: Option<Vector2>,
        street_end: Option<Vector2>,
        edge_idx: usize,
        side: i8,
        graph: &RegionGraph,
        lanes: &LaneSystem,
    ) -> BuildingEntrance {
        let mut entrance = BuildingEntrance {
            edge_idx,
            side,
            ..BuildingEntrance::default()
        };
        let Some(door) = door else {
            return entrance;
        };
        entrance.door_pos = door;
        entrance.curb_pos = entrance.door_pos;
        let Some(edge) = graph.get_edge(edge_idx) else {
            return entrance;
        };
        // A raised median keeps cars on their own carriageway (`ROAD-80`).
        entrance.vehicle_frontage_access = edge.effective_vehicle_frontage_access();
        if edge.deleted || edge.physical_geometry.len() < 2 || edge.physical_length <= 1e-6 {
            return entrance;
        }
        entrance.entrance_s_m = Self::project_point_to_polyline_s(
            &edge.physical_geometry,
            street_end.unwrap_or(entrance.door_pos),
        );
        let entrance_t = entrance.entrance_s_m / edge.physical_length;
        let edge_pos = Self::sample_pos_on_edge(graph, edge_idx, entrance_t);
        let found = frontage_lanes(lanes, edge_idx, edge, side);
        derive_foot_lanes(&mut entrance, edge, &found);
        derive_car_lanes(&mut entrance, edge, side, &found);
        derive_flags(&mut entrance);
        derive_curb_pos(&mut entrance, edge_pos, lanes);
        entrance
    }

    /// Uncached geometry oracle for the prepared freight quote regressions.
    #[cfg(test)]
    pub(crate) fn freight_car_eta_between_buildings(
        &self,
        source_idx: usize,
        destination_idx: usize,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        network_time_s: impl FnMut(u32, u32) -> Option<f32>,
    ) -> Option<f32> {
        if source_idx >= self.buildings.len()
            || destination_idx >= self.buildings.len()
            || source_idx >= self.entrances.len()
            || destination_idx >= self.entrances.len()
        {
            return None;
        }

        let origin_entrance = &self.entrances[source_idx];
        let destination_entrance = &self.entrances[destination_idx];
        Self::freight_car_eta_between_entrances(
            origin_entrance,
            destination_entrance,
            transit_network,
            graph,
            network_time_s,
        )
    }

    /// Quotes directed freight between real or proposed doors using the dispatch geometry.
    /// Node costs are caller-cached; no temporary building or index mutation is required.
    #[cfg(test)]
    pub(crate) fn freight_car_eta_between_entrances(
        origin_entrance: &BuildingEntrance,
        destination_entrance: &BuildingEntrance,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
        mut network_time_s: impl FnMut(u32, u32) -> Option<f32>,
    ) -> Option<f32> {
        FreightEntranceAccess::new(origin_entrance, transit_network, graph).eta_to(
            &FreightEntranceAccess::new(destination_entrance, transit_network, graph),
            transit_network,
            graph,
            &mut network_time_s,
        )
    }

    /// Freight car ETA from `border_node` to a building, with the network leg read from `costs`,
    /// the car costs from `border_node`: O(1) per call instead of a route query.
    pub(crate) fn freight_car_eta_from_border_costs(
        &self,
        border_node: u32,
        destination_idx: usize,
        costs: &CchCostsFrom,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<f32> {
        Self::freight_car_eta_to_entrance(
            border_node,
            self.entrances.get(destination_idx)?,
            costs,
            transit_network,
            graph,
        )
    }

    /// Quotes an existing or proposed entrance from a prepared border sweep in O(1).
    pub(crate) fn freight_car_eta_to_entrance(
        border_node: u32,
        destination_entrance: &BuildingEntrance,
        costs: &CchCostsFrom,
        transit_network: &TransitNetwork,
        graph: &RegionGraph,
    ) -> Option<f32> {
        let edge = graph.get_edge(destination_entrance.edge_idx)?;
        if edge.deleted || !entrance_has_car_access(destination_entrance) {
            return None;
        }
        let network_time_s = |node| costs.cost_to(node);
        let mut best: Option<FreightBorderCandidate> = None;
        for destination_rank in [0_u8, 1_u8] {
            let Some(candidate) = freight_candidate_from_border(
                border_node,
                destination_rank,
                destination_entrance,
                transit_network,
                graph,
                &network_time_s,
            ) else {
                continue;
            };
            if best
                .as_ref()
                .is_none_or(|current| freight_border_candidate_better(&candidate, current))
            {
                best = Some(candidate);
            }
        }

        best.map(|candidate| candidate.total_time_s)
    }
}

// Empties the entrance cache with room for `buildings` rows and the spare rows of
// `reserve_rows`, so the next rebuild fills it in place and the first building appended after
// a load, whose rebuild sized it exactly, does not copy it (`SIM-02-K`). Capacity never changes
// a result. O(1) unless it grows.
fn reserve_entrance_rows(entrances: &mut Vec<BuildingEntrance>, buildings: usize) {
    entrances.clear();
    crate::utils::storage::reserve_rows(entrances, buildings);
}

fn log_entrance_cache_rebuild(
    old_entrances: &[BuildingEntrance],
    new_entrances: &[BuildingEntrance],
    buildings: &[Building],
) {
    let mut changed = 0usize;
    let mut edge_changed = 0usize;
    let mut lanes_changed = 0usize;
    let mut lost_foot = 0usize;
    let mut lost_car = 0usize;
    let mut gained_foot = 0usize;
    let mut gained_car = 0usize;

    for (idx, new) in new_entrances.iter().enumerate() {
        let Some(old) = old_entrances.get(idx) else {
            changed += 1;
            continue;
        };
        if !entrance_debug_changed(old, new) {
            continue;
        }

        changed += 1;
        edge_changed += usize::from(old.edge_idx != new.edge_idx);
        lanes_changed += usize::from(entrance_lane_fields_changed(old, new));

        let old_foot = entrance_has_foot_access_debug(old);
        let new_foot = entrance_has_foot_access_debug(new);
        let old_car = entrance_has_car_access(old);
        let new_car = entrance_has_car_access(new);
        lost_foot += usize::from(old_foot && !new_foot);
        gained_foot += usize::from(!old_foot && new_foot);
        lost_car += usize::from(old_car && !new_car);
        gained_car += usize::from(!old_car && new_car);

        let building = buildings.get(idx);
        crate::traffic_log!(
            "[ENTRANCE_CACHE]   bldg={} building_edge={} frontage_t={:.3} edge {}->{} side {}->{} flags 0x{:02x}->0x{:02x} s {:.2}->{:.2} foot_fwd {}->{} foot_bkw {}->{} car_fwd {}->{} car_bkw {}->{} curb ({:.2},{:.2})->({:.2},{:.2})",
            idx,
            building.map(|b| b.edge_idx).unwrap_or(usize::MAX),
            building.map(|b| b.frontage_t).unwrap_or(0.0),
            old.edge_idx,
            new.edge_idx,
            old.side,
            new.side,
            old.flags,
            new.flags,
            old.entrance_s_m,
            new.entrance_s_m,
            old.foot_lane_fwd,
            new.foot_lane_fwd,
            old.foot_lane_bkw,
            new.foot_lane_bkw,
            old.car_lane_fwd,
            new.car_lane_fwd,
            old.car_lane_bkw,
            new.car_lane_bkw,
            old.curb_pos.x,
            old.curb_pos.y,
            new.curb_pos.x,
            new.curb_pos.y,
        );
    }

    crate::traffic_log!(
        "[ENTRANCE_CACHE] rebuild old_entries={} new_entries={} changed={} edge_changed={} lanes_changed={} lost_foot={} gained_foot={} lost_car={} gained_car={}",
        old_entrances.len(),
        new_entrances.len(),
        changed,
        edge_changed,
        lanes_changed,
        lost_foot,
        gained_foot,
        lost_car,
        gained_car,
    );
}

fn entrance_debug_changed(old: &BuildingEntrance, new: &BuildingEntrance) -> bool {
    old.edge_idx != new.edge_idx
        || old.side != new.side
        || old.vehicle_frontage_access != new.vehicle_frontage_access
        || old.flags != new.flags
        || entrance_lane_fields_changed(old, new)
        || (old.entrance_s_m - new.entrance_s_m).abs() > 0.01
        || old.curb_pos.distance_squared_to(new.curb_pos) > 0.0001
}

fn entrance_lane_fields_changed(old: &BuildingEntrance, new: &BuildingEntrance) -> bool {
    old.foot_lane_fwd != new.foot_lane_fwd
        || old.foot_lane_bkw != new.foot_lane_bkw
        || old.car_lane_fwd != new.car_lane_fwd
        || old.car_lane_bkw != new.car_lane_bkw
}

fn entrance_has_foot_access_debug(entrance: &BuildingEntrance) -> bool {
    entrance.foot_lane_fwd != INVALID_LANE_ID || entrance.foot_lane_bkw != INVALID_LANE_ID
}

/// The road `(edge, side)` building's door opens onto: its front road, since no building records
/// a side street (`PARCEL-12` round ZA1a). O(1).
pub(crate) fn door_road(building: &Building) -> (usize, i8) {
    (building.edge_idx, building.side)
}

pub(crate) fn main_entrance_anchor(
    anchors: &[crate::assets::Anchor],
) -> Option<&crate::assets::Anchor> {
    let mut match_idx = None;
    for (idx, anchor) in anchors.iter().enumerate() {
        if anchor.anchor_type == AnchorType::Entrance && anchor.name == "main" {
            if match_idx.is_some() {
                return None;
            }
            match_idx = Some(idx);
        }
    }
    match_idx.map(|idx| &anchors[idx])
}

pub(crate) fn building_local_xz_pos(
    building: &Building,
    anchor_position: [f32; 3],
    anchor_forward: [f32; 3],
) -> Vector2 {
    let (basis_x, basis_z) = building_local_xz_basis(building.facing_dir, anchor_forward);
    let local_x = anchor_position[0];
    let local_z = anchor_position[2];

    Vector2::new(building.center_x, building.center_y) + basis_x * local_x + basis_z * local_z
}

pub(crate) fn building_local_xz_basis(
    facing_dir: Vector2,
    anchor_forward: [f32; 3],
) -> (Vector2, Vector2) {
    let world_front = if facing_dir.length_squared() > 1e-12 {
        facing_dir.normalized()
    } else {
        Vector2::new(0.0, 1.0)
    };
    let local_front = asset_local_front_xz(anchor_forward);
    let world_right = Vector2::new(world_front.y, -world_front.x);
    let basis_x = world_right * local_front.y + world_front * local_front.x;
    let basis_z = world_front * local_front.y - world_right * local_front.x;

    (basis_x, basis_z)
}

fn asset_local_front_xz(anchor_forward: [f32; 3]) -> Vector2 {
    let front = Vector2::new(anchor_forward[0], anchor_forward[2]);
    if front.length_squared() > 1e-12 {
        front.normalized()
    } else {
        Vector2::new(0.0, 1.0)
    }
}

fn derive_foot_lanes(
    entrance: &mut BuildingEntrance,
    edge: &crate::simulation::network::graph::Edge,
    found: &FrontageLanes,
) {
    if (edge.allowed_types & TransitFlags::FOOT) == 0 {
        return;
    }

    if edge.primary_type == TransitType::Foot {
        [entrance.foot_lane_fwd, entrance.foot_lane_bkw] = found.foot;
        return;
    }

    let [foot_fwd, foot_bkw] = found.foot;
    if foot_fwd != INVALID_LANE_ID && foot_bkw != INVALID_LANE_ID {
        entrance.foot_lane_fwd = foot_fwd;
        entrance.foot_lane_bkw = foot_bkw;
    }
}

fn derive_car_lanes(
    entrance: &mut BuildingEntrance,
    edge: &crate::simulation::network::graph::Edge,
    side: i8,
    found: &FrontageLanes,
) {
    if (edge.allowed_types & TransitFlags::CAR) == 0 || edge.primary_type == TransitType::Foot {
        return;
    }

    let [mut car_fwd, mut car_bkw] = found.car;

    match entrance.vehicle_frontage_access {
        // on a turning circle's rim one lane ends and the other starts, neither beyond the other
        VehicleFrontageAccess::SameSideOnly if entrance.on_rim() => {}
        VehicleFrontageAccess::SameSideOnly => {
            if side == -1 {
                car_bkw = INVALID_LANE_ID;
            } else if side == 1 {
                car_fwd = INVALID_LANE_ID;
            }
        }
        VehicleFrontageAccess::BothSides => {}
    }

    entrance.car_lane_fwd = car_fwd;
    entrance.car_lane_bkw = car_bkw;
}

fn derive_flags(entrance: &mut BuildingEntrance) {
    entrance.flags &= ENTRANCE_ON_RIM;

    if entrance.foot_lane_fwd != INVALID_LANE_ID {
        entrance.flags |= ENTRANCE_FOOT_FWD_VALID;
    }
    if entrance.foot_lane_bkw != INVALID_LANE_ID {
        entrance.flags |= ENTRANCE_FOOT_BKW_VALID;
    }
    if entrance.car_lane_fwd != INVALID_LANE_ID {
        entrance.flags |= ENTRANCE_CAR_FWD_VALID;
    }
    if entrance.car_lane_bkw != INVALID_LANE_ID {
        entrance.flags |= ENTRANCE_CAR_BKW_VALID;
    }
    if entrance.flags & (ENTRANCE_FOOT_FWD_VALID | ENTRANCE_FOOT_BKW_VALID) != 0 {
        entrance.flags |= ENTRANCE_FOOT_VALID;
    }
    if entrance.flags & (ENTRANCE_CAR_FWD_VALID | ENTRANCE_CAR_BKW_VALID) != 0 {
        entrance.flags |= ENTRANCE_CAR_VALID;
    }
}

fn derive_curb_pos(entrance: &mut BuildingEntrance, edge_pos: Vector2, lanes: &LaneSystem) {
    let curb_lane = if entrance.foot_lane_fwd != INVALID_LANE_ID {
        entrance.foot_lane_fwd
    } else if entrance.foot_lane_bkw != INVALID_LANE_ID {
        entrance.foot_lane_bkw
    } else {
        INVALID_LANE_ID
    };

    if curb_lane == INVALID_LANE_ID {
        entrance.curb_pos = entrance.door_pos;
        return;
    }

    let lane = &lanes.lanes[curb_lane];
    let lane_d = BuildingAllocator::project_point_to_polyline_s(&lane.geometry, edge_pos);
    entrance.curb_pos = BuildingAllocator::sample_pos_on_lane(lane, lane_d);
}

fn entrance_has_car_access(entrance: &BuildingEntrance) -> bool {
    entrance.car_lane_fwd != INVALID_LANE_ID || entrance.car_lane_bkw != INVALID_LANE_ID
}

fn freight_candidate_lane_id(
    entrance: &BuildingEntrance,
    toward_start: bool,
    origin: bool,
) -> usize {
    if entrance.loops_from(toward_start) {
        return INVALID_LANE_ID;
    }
    match (toward_start, origin) {
        (true, true) => entrance.car_lane_bkw,
        (false, true) => entrance.car_lane_fwd,
        (true, false) => entrance.car_lane_fwd,
        (false, false) => entrance.car_lane_bkw,
    }
}

fn lane_origin_node(
    lane_id: usize,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<u32> {
    let lane = transit_network.lane_system.lanes.get(lane_id)?;
    if lane.edge_id == usize::MAX || lane.edge_id >= graph.edge_count() {
        return None;
    }
    let edge = graph.edge(lane.edge_id);
    Some(if lane.is_fwd {
        edge.start_node
    } else {
        edge.end_node
    })
}

fn lane_terminal_node(
    lane_id: usize,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<u32> {
    let lane = transit_network.lane_system.lanes.get(lane_id)?;
    if lane.edge_id == usize::MAX || lane.edge_id >= graph.edge_count() {
        return None;
    }
    let edge = graph.edge(lane.edge_id);
    Some(if lane.is_fwd {
        edge.end_node
    } else {
        edge.start_node
    })
}

fn entrance_edge_pos(entrance: &BuildingEntrance, graph: &RegionGraph) -> Option<Vector2> {
    let edge = graph.get_edge(entrance.edge_idx)?;
    if edge.deleted || edge.physical_length <= 1e-6 {
        return None;
    }
    Some(BuildingAllocator::sample_pos_on_edge(
        graph,
        entrance.edge_idx,
        entrance.entrance_s_m / edge.physical_length,
    ))
}

fn entrance_edge_normal(entrance: &BuildingEntrance, graph: &RegionGraph) -> Option<Vector2> {
    let edge = graph.get_edge(entrance.edge_idx)?;
    if edge.deleted || edge.physical_length <= 1e-6 {
        return None;
    }
    let tangent = BuildingAllocator::sample_tangent_on_edge(
        graph,
        entrance.edge_idx,
        entrance.entrance_s_m / edge.physical_length,
    );
    Some(Vector2::new(tangent.y, -tangent.x) * entrance.side as f32)
}

fn projected_lane_distance_for_entrance(
    entrance: &BuildingEntrance,
    lane_id: usize,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<f32> {
    let edge_pos = entrance_edge_pos(entrance, graph)?;
    let lane = transit_network.lane_system.lanes.get(lane_id)?;
    Some(BuildingAllocator::project_point_to_polyline_s(
        &lane.geometry,
        edge_pos,
    ))
}

fn local_access_point(
    _entrance: &BuildingEntrance,
    lane_id: usize,
    lane_d: f32,
    transit_network: &TransitNetwork,
) -> Option<Vector2> {
    let lane = transit_network.lane_system.lanes.get(lane_id)?;
    Some(BuildingAllocator::sample_pos_on_lane(lane, lane_d))
}

fn same_side_car_lane(entrance: &BuildingEntrance) -> usize {
    if entrance.side == -1 {
        entrance.car_lane_fwd
    } else {
        entrance.car_lane_bkw
    }
}

fn opposite_side_car_lane(entrance: &BuildingEntrance) -> usize {
    if entrance.side == -1 {
        entrance.car_lane_bkw
    } else {
        entrance.car_lane_fwd
    }
}

fn local_access_distance_car(
    entrance: &BuildingEntrance,
    lane_id: usize,
    lane_d: f32,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<f32> {
    let chosen_lane_point = local_access_point(entrance, lane_id, lane_d, transit_network)?;
    let same_side_lane = same_side_car_lane(entrance);
    let opposite_side_lane = opposite_side_car_lane(entrance);

    if entrance.on_rim() {
        // across the disc's centre, as the vehicle drives it (`local_access_path`)
        let centre = entrance_edge_pos(entrance, graph)?;
        let legs = [entrance.door_pos - centre, centre - chosen_lane_point];
        return Some(legs.map(|leg| leg.length()).iter().sum());
    }
    if entrance.vehicle_frontage_access == VehicleFrontageAccess::SameSideOnly
        || lane_id == same_side_lane
    {
        return Some((entrance.door_pos - chosen_lane_point).length());
    }
    if entrance.vehicle_frontage_access != VehicleFrontageAccess::BothSides
        || lane_id != opposite_side_lane
    {
        return None;
    }

    let edge_pos = entrance_edge_pos(entrance, graph)?;
    let normal = entrance_edge_normal(entrance, graph)?;
    let edge = graph.edge(entrance.edge_idx);
    // The near kerb: a pocket edge's lies off its centreline (`ROAD-95`, D17). From it the
    // crossing runs straight to the far lane (`PARK-32`), and its wait is priced as driven metres.
    // A door point on the road (a kerb stop) is reached straight from the lane point.
    let kerb = edge.frontage_half_width_m(entrance.side);
    let same_side_cross_point = if (entrance.door_pos - edge_pos).dot(normal) < kerb {
        entrance.door_pos
    } else {
        edge_pos + normal * kerb
    };
    Some(
        (entrance.door_pos - same_side_cross_point).length()
            + (same_side_cross_point - chosen_lane_point).length()
            + CROSSING_PENALTY_S * AGENT_DRIVEWAY_SPEED_MS,
    )
}

fn local_access_time_s(distance: f32) -> f32 {
    distance / AGENT_DRIVEWAY_SPEED_MS
}

fn frontage_time_s(
    lane_id: usize,
    lane_d: f32,
    from_attach_point: bool,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<f32> {
    let lane = transit_network.lane_system.lanes.get(lane_id)?;
    if lane.edge_id == usize::MAX || lane.edge_id >= graph.edge_count() {
        return None;
    }
    let edge = graph.edge(lane.edge_id);
    let frontage_distance = if from_attach_point {
        (lane.length - lane_d).max(0.0)
    } else {
        lane_d.max(0.0)
    };
    if frontage_distance <= 1e-6 {
        return Some(0.0);
    }
    if !edge.speed_limit.is_finite() || edge.speed_limit <= 1e-6 {
        return None;
    }

    let free_flow_time = frontage_distance / edge.speed_limit;
    if lane.length <= 1e-6 {
        return Some(free_flow_time);
    }

    let penalty_ratio = if from_attach_point {
        (lane.length - lane_d) / lane.length
    } else {
        lane_d / lane.length
    };
    Some(free_flow_time + penalty_ratio.max(0.0) * lane.frontage_delay_penalty_s)
}

fn direct_frontage_segment_time_s(
    lane_id: usize,
    start_lane_d: f32,
    end_lane_d: f32,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
) -> Option<f32> {
    let lane = transit_network.lane_system.lanes.get(lane_id)?;
    if lane.edge_id == usize::MAX || lane.edge_id >= graph.edge_count() {
        return None;
    }
    if end_lane_d + 1e-6 < start_lane_d {
        return None;
    }
    let segment_distance = (end_lane_d - start_lane_d).max(0.0);
    if segment_distance <= 1e-6 {
        return Some(0.0);
    }

    let edge = graph.edge(lane.edge_id);
    if !edge.speed_limit.is_finite() || edge.speed_limit <= 1e-6 {
        return None;
    }

    let free_flow_time = segment_distance / edge.speed_limit;
    if lane.length <= 1e-6 {
        return Some(free_flow_time);
    }

    let penalty_ratio = segment_distance / lane.length;
    Some(free_flow_time + penalty_ratio.max(0.0) * lane.frontage_delay_penalty_s)
}

fn freight_candidate_better(
    new_candidate: &FreightCarCandidate,
    best: &FreightCarCandidate,
) -> bool {
    new_candidate.total_time_s < best.total_time_s
        || (new_candidate.total_time_s == best.total_time_s
            && (
                new_candidate.origin_rank,
                new_candidate.destination_rank,
                new_candidate.attach_lane_id,
                new_candidate.detach_lane_id,
                new_candidate.attach_lane_d.to_bits(),
                new_candidate.detach_lane_d.to_bits(),
            ) < (
                best.origin_rank,
                best.destination_rank,
                best.attach_lane_id,
                best.detach_lane_id,
                best.attach_lane_d.to_bits(),
                best.detach_lane_d.to_bits(),
            ))
}

fn freight_border_candidate_better(
    new_candidate: &FreightBorderCandidate,
    best: &FreightBorderCandidate,
) -> bool {
    new_candidate.total_time_s < best.total_time_s
        || (new_candidate.total_time_s == best.total_time_s
            && (
                new_candidate.destination_rank,
                new_candidate.detach_lane_id,
                new_candidate.detach_lane_d.to_bits(),
            ) < (
                best.destination_rank,
                best.detach_lane_id,
                best.detach_lane_d.to_bits(),
            ))
}

fn freight_candidate_between_access(
    origin_rank: u8,
    destination_rank: u8,
    origin: &FreightEntranceAccess,
    destination: &FreightEntranceAccess,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    network_time_s: &mut impl FnMut(u32, u32) -> Option<f32>,
) -> Option<FreightCarCandidate> {
    let from = origin.departure[usize::from(origin_rank)]?;
    let to = destination.arrival[usize::from(destination_rank)]?;
    let planned_attach_node = from.node;
    let planned_detach_node = to.node;
    let planned_attach_lane_id = from.lane_id;
    let planned_detach_lane_id = to.lane_id;
    let planned_attach_lane_d = from.lane_d;
    let planned_detach_lane_d = to.lane_d;
    let egress_local_time_s = from.local_time_s;
    let ingress_local_time_s = to.local_time_s;
    let same_lane_direct_frontage = origin.edge_idx == destination.edge_idx
        && planned_attach_lane_id == planned_detach_lane_id
        && planned_attach_lane_d <= planned_detach_lane_d + 1e-6;

    let total_time_s = if same_lane_direct_frontage {
        let direct_frontage_time_s = direct_frontage_segment_time_s(
            planned_attach_lane_id,
            planned_attach_lane_d,
            planned_detach_lane_d,
            transit_network,
            graph,
        )?;
        egress_local_time_s + direct_frontage_time_s + ingress_local_time_s
    } else {
        let origin_frontage_time_s = frontage_time_s(
            planned_attach_lane_id,
            planned_attach_lane_d,
            true,
            transit_network,
            graph,
        )?;
        let destination_frontage_time_s = frontage_time_s(
            planned_detach_lane_id,
            planned_detach_lane_d,
            false,
            transit_network,
            graph,
        )?;
        let network_path_time_s = if planned_attach_node == planned_detach_node {
            0.0
        } else {
            network_time_s(planned_attach_node, planned_detach_node)?
        };
        egress_local_time_s
            + origin_frontage_time_s
            + network_path_time_s
            + destination_frontage_time_s
            + ingress_local_time_s
    };

    if !total_time_s.is_finite() {
        return None;
    }

    Some(FreightCarCandidate {
        total_time_s,
        origin_rank,
        destination_rank,
        attach_lane_id: planned_attach_lane_id,
        detach_lane_id: planned_detach_lane_id,
        attach_lane_d: planned_attach_lane_d,
        detach_lane_d: planned_detach_lane_d,
    })
}

fn freight_candidate_from_border(
    border_node: u32,
    destination_rank: u8,
    destination_entrance: &BuildingEntrance,
    transit_network: &TransitNetwork,
    graph: &RegionGraph,
    network_time_s: &impl Fn(u32) -> Option<f32>,
) -> Option<FreightBorderCandidate> {
    if destination_entrance.edge_idx >= graph.edge_count() {
        crate::debug_log!(
            "spawn",
            "border admission candidate rejected: border_node={} dest_edge={} rank={} reason=dest_edge_out_of_range edge_count={}",
            border_node,
            destination_entrance.edge_idx,
            destination_rank,
            graph.edge_count()
        );
        return None;
    }
    let destination_edge = graph.edge(destination_entrance.edge_idx);
    if destination_edge.deleted {
        crate::debug_log!(
            "spawn",
            "border admission candidate rejected: border_node={} dest_edge={} rank={} reason=dest_edge_deleted",
            border_node,
            destination_entrance.edge_idx,
            destination_rank
        );
        return None;
    }

    let planned_detach_node = if destination_rank == 0 {
        destination_edge.start_node
    } else {
        destination_edge.end_node
    };
    let planned_detach_lane_id =
        freight_candidate_lane_id(destination_entrance, destination_rank == 0, false);
    if planned_detach_lane_id == INVALID_LANE_ID {
        crate::debug_log!(
            "spawn",
            "border admission candidate rejected: border_node={} dest_edge={} rank={} detach_node={} reason=missing_detach_lane car_fwd={} car_bkw={}",
            border_node,
            destination_entrance.edge_idx,
            destination_rank,
            planned_detach_node,
            destination_entrance.car_lane_fwd,
            destination_entrance.car_lane_bkw
        );
        return None;
    }
    let Some(detach_lane_origin) = lane_origin_node(planned_detach_lane_id, transit_network, graph)
    else {
        crate::debug_log!(
            "spawn",
            "border admission candidate rejected: border_node={} dest_edge={} rank={} detach_lane={} reason=detach_lane_origin_missing",
            border_node,
            destination_entrance.edge_idx,
            destination_rank,
            planned_detach_lane_id
        );
        return None;
    };
    if detach_lane_origin != planned_detach_node {
        crate::debug_log!(
            "spawn",
            "border admission candidate rejected: border_node={} dest_edge={} rank={} detach_lane={} reason=detach_lane_origin_mismatch expected={} actual={}",
            border_node,
            destination_entrance.edge_idx,
            destination_rank,
            planned_detach_lane_id,
            planned_detach_node,
            detach_lane_origin
        );
        return None;
    }

    let Some(planned_detach_lane_d) = projected_lane_distance_for_entrance(
        destination_entrance,
        planned_detach_lane_id,
        transit_network,
        graph,
    ) else {
        crate::debug_log!(
            "spawn",
            "border admission candidate rejected: border_node={} dest_edge={} rank={} detach_lane={} reason=project_detach_distance_failed",
            border_node,
            destination_entrance.edge_idx,
            destination_rank,
            planned_detach_lane_id
        );
        return None;
    };
    let Some(ingress_local_distance_m) = local_access_distance_car(
        destination_entrance,
        planned_detach_lane_id,
        planned_detach_lane_d,
        transit_network,
        graph,
    ) else {
        crate::debug_log!(
            "spawn",
            "border admission candidate rejected: border_node={} dest_edge={} rank={} detach_lane={} detach_d={:.2} reason=local_access_failed frontage_access={:?}",
            border_node,
            destination_entrance.edge_idx,
            destination_rank,
            planned_detach_lane_id,
            planned_detach_lane_d,
            destination_entrance.vehicle_frontage_access
        );
        return None;
    };
    let ingress_local_time_s = local_access_time_s(ingress_local_distance_m);
    let Some(destination_frontage_time_s) = frontage_time_s(
        planned_detach_lane_id,
        planned_detach_lane_d,
        false,
        transit_network,
        graph,
    ) else {
        crate::debug_log!(
            "spawn",
            "border admission candidate rejected: border_node={} dest_edge={} rank={} detach_lane={} detach_d={:.2} reason=frontage_time_failed",
            border_node,
            destination_entrance.edge_idx,
            destination_rank,
            planned_detach_lane_id,
            planned_detach_lane_d
        );
        return None;
    };
    let network_path_time_s = if border_node == planned_detach_node {
        0.0
    } else {
        let Some(travel_seconds) = network_time_s(planned_detach_node) else {
            crate::debug_log!(
                "spawn",
                "border admission candidate rejected: border_node={} dest_edge={} rank={} detach_node={} detach_lane={} reason=cch_path_failed",
                border_node,
                destination_entrance.edge_idx,
                destination_rank,
                planned_detach_node,
                planned_detach_lane_id
            );
            return None;
        };
        travel_seconds
    };

    let total_time_s = network_path_time_s + destination_frontage_time_s + ingress_local_time_s;
    if !total_time_s.is_finite() {
        return None;
    }

    Some(FreightBorderCandidate {
        total_time_s,
        destination_rank,
        detach_lane_id: planned_detach_lane_id,
        detach_lane_d: planned_detach_lane_d,
    })
}

// The frontage lane ids of one edge, `[forward, backward]`, from one pass over its lanes
// ([`frontage_lanes`]).
struct FrontageLanes {
    // Each direction's foot lane at the scanned index, where it is the only one there.
    foot: [usize; 2],
    // Each direction's vehicle lane [`best_vehicle_lane`] picks.
    car: [usize; 2],
}

// The lanes `derive_foot_lanes` and `derive_car_lanes` read for a frontage on side `side` of
// `edge`, numbered `edge_idx`, in one lookup and one pass over its lanes (`PERF-33`: every car
// and walker on a parking leg refreshes its entrance's lanes each tick, which took four
// lookups and four passes). Exactly the per-lane rules of the four passes: a foot lane where
// it is the only one of its direction at the sidewalk index (0 on a footpath, `side x 100`
// beside a road), a vehicle lane by [`best_vehicle_lane`]'s order. O(lanes on the edge),
// allocation-free.
fn frontage_lanes(
    lanes: &LaneSystem,
    edge_idx: usize,
    edge: &crate::simulation::network::graph::Edge,
    side: i8,
) -> FrontageLanes {
    let mut found = FrontageLanes {
        foot: [INVALID_LANE_ID; 2],
        car: [INVALID_LANE_ID; 2],
    };
    let Some(edge_lanes) = lanes.edge_lanes.get(&edge_idx) else {
        return found;
    };
    let foot_idx = if edge.primary_type == TransitType::Foot {
        0
    } else {
        side.wrapping_mul(100)
    };
    let mut foot_count = [0u32; 2];
    let mut best_idx = [i8::MIN, i8::MAX];
    for &lane_id in edge_lanes {
        let lane = &lanes.lanes[lane_id];
        let dir = usize::from(!lane.is_fwd);
        if lane.lane_type == LaneType::Foot && lane.lane_idx == foot_idx {
            foot_count[dir] += 1;
            found.foot[dir] = lane_id;
        } else if lane.lane_type == LaneType::Vehicle
            && vehicle_lane_better(
                lane.is_fwd,
                lane.lane_idx,
                lane_id,
                best_idx[dir],
                found.car[dir],
            )
        {
            best_idx[dir] = lane.lane_idx;
            found.car[dir] = lane_id;
        }
    }
    for (foot, count) in found.foot.iter_mut().zip(foot_count) {
        if count != 1 {
            *foot = INVALID_LANE_ID;
        }
    }
    found
}

// Whether vehicle lane `lane_id` at index `lane_idx` beats the best so far (`best_idx`,
// `best_lane`) in its direction: the outermost index, then the lowest id.
fn vehicle_lane_better(
    is_fwd: bool,
    lane_idx: i8,
    lane_id: usize,
    best_idx: i8,
    best_lane: usize,
) -> bool {
    if is_fwd {
        lane_idx > best_idx || (lane_idx == best_idx && lane_id < best_lane)
    } else {
        lane_idx < best_idx || (lane_idx == best_idx && lane_id < best_lane)
    }
}

fn best_vehicle_lane(lanes: &LaneSystem, edge_idx: usize, is_fwd: bool) -> usize {
    let Some(edge_lanes) = lanes.edge_lanes.get(&edge_idx) else {
        return INVALID_LANE_ID;
    };

    let mut best_lane = INVALID_LANE_ID;
    let mut best_idx = if is_fwd { i8::MIN } else { i8::MAX };

    for &lane_id in edge_lanes {
        let lane = &lanes.lanes[lane_id];
        if lane.lane_type != LaneType::Vehicle || lane.is_fwd != is_fwd {
            continue;
        }

        if vehicle_lane_better(is_fwd, lane.lane_idx, lane_id, best_idx, best_lane) {
            best_idx = lane.lane_idx;
            best_lane = lane_id;
        }
    }

    best_lane
}

#[cfg(test)]
crate::exact_hash_fields! {
    BuildingEntranceKey { edge, side, frontage, geometry, lanes, flags }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::network::graph::{Edge, MedianStyle, RoadMedian};
    use crate::simulation::network::types::NodeType;
    use godot::prelude::Vector3;

    // `ROAD-80`: a raised median leaves a building's cars only its own carriageway's lane; a
    // painted one keeps both; the edge's stored policy is untouched.
    #[test]
    fn raised_medians_restrict_real_frontage_lanes_and_paint_preserves_both_sides() {
        let mut graph = RegionGraph::new();
        let start = graph.add_node(Vector3::ZERO, NodeType::Junction);
        let end = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
        let points = vec![Vector3::ZERO, graph.node(end).pos];
        let id = graph.add_edge(Edge {
            start_node: start,
            end_node: end,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            physical_length: 100.0,
            physical_geometry: points.clone(),
            geometry: points,
            vehicle_frontage_access: VehicleFrontageAccess::BothSides,
            ..Default::default()
        });
        for style in [
            MedianStyle::Painted,
            MedianStyle::KerbedGrass,
            MedianStyle::KerbedPaving,
        ] {
            let median = Some(RoadMedian {
                style,
                width_m: 2.0,
            });
            let attributes =
                crate::simulation::network::road_types::RoadAttributes::of_edge(graph.edge(id));
            graph.set_edge_cross_section(id, 1, 1, median, Default::default(), attributes);
            let mut lanes = LaneSystem::new();
            lanes.rebuild(&mut graph);
            for side in [-1, 1] {
                let entrance = BuildingAllocator::derive_door_entrance(
                    Some(Vector2::new(50.0, f32::from(side) * 12.0)),
                    None,
                    id,
                    side,
                    &graph,
                    &lanes,
                );
                if style == MedianStyle::Painted {
                    assert_ne!(entrance.car_lane_fwd, INVALID_LANE_ID);
                    assert_ne!(entrance.car_lane_bkw, INVALID_LANE_ID);
                } else {
                    assert_eq!(entrance.car_lane_fwd == INVALID_LANE_ID, side == 1);
                    assert_eq!(entrance.car_lane_bkw == INVALID_LANE_ID, side == -1);
                }
            }
        }
        assert_eq!(
            graph.edge(id).vehicle_frontage_access,
            VehicleFrontageAccess::BothSides
        );
    }

    // `PARK-32`: the far side where a vehicle crosses at most one lane, a truck length from the
    // lanes' ends (`PARK-37`); a one-way road's only lane serves both kerbs anywhere; the edge's
    // stored policy still forbids it. A door keeps the far side it had before wherever the edge
    // allows it, crossed untested where the rule does not hold.
    #[test]
    fn far_side_access_follows_lanes_crossed_and_junction_clearance() {
        use VehicleFrontageAccess::{BothSides, SameSideOnly};
        let mut graph = RegionGraph::new();
        let start = graph.add_node(Vector3::ZERO, NodeType::Junction);
        let end = graph.add_node(Vector3::new(100.0, 0.0, 0.0), NodeType::Junction);
        let points = vec![Vector3::ZERO, graph.node(end).pos];
        let id = graph.add_edge(Edge {
            start_node: start,
            end_node: end,
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            physical_length: 100.0,
            physical_geometry: points.clone(),
            geometry: points,
            vehicle_frontage_access: BothSides,
            ..Default::default()
        });
        // (forward lanes, backward lanes, side, station, access)
        let cases = [
            (1, 1, -1, 50.0, BothSides),
            (1, 1, 1, 50.0, BothSides),
            (1, 1, 1, 10.0, BothSides),
            (1, 1, -1, 90.0, BothSides),
            (1, 1, 1, 5.0, SameSideOnly),
            (1, 1, -1, 97.0, SameSideOnly),
            (2, 2, 1, 50.0, SameSideOnly),
            (2, 2, -1, 50.0, SameSideOnly),
            (1, 0, 1, 5.0, BothSides),
            (1, 0, -1, 50.0, SameSideOnly),
            (2, 0, 1, 50.0, BothSides),
            (2, 0, 1, 10.0, BothSides),
            (2, 0, 1, 5.0, SameSideOnly),
            (3, 0, 1, 50.0, SameSideOnly),
        ];
        for (fwd, bkw, side, station, want) in cases {
            let attributes =
                crate::simulation::network::road_types::RoadAttributes::of_edge(graph.edge(id));
            graph.set_edge_cross_section(id, fwd, bkw, None, Default::default(), attributes);
            let mut lanes = LaneSystem::new();
            lanes.rebuild(&mut graph);
            assert_eq!(
                BuildingAllocator::vehicle_access_at(&graph, id, side, station, &lanes),
                want,
                "{fwd}+{bkw} side {side} at {station} m"
            );
            let door = BuildingAllocator::derive_door_entrance(
                Some(Vector2::new(station, 10.0 * f32::from(side))),
                None,
                id,
                side,
                &graph,
                &lanes,
            );
            assert_eq!(door.vehicle_frontage_access, BothSides, "a door, {fwd}+{bkw}");
            let far = best_vehicle_lane(&lanes, id, side == 1);
            if far != INVALID_LANE_ID {
                let point = Vector2::new(station, 0.0);
                let tested = matches!(
                    lane_crossing(&lanes, far, side, point),
                    LaneCrossing::Nothing | LaneCrossing::Tested(_)
                );
                assert_eq!(tested, want == BothSides, "{fwd}+{bkw} side {side} at {station} m");
            }
        }
        // `PARK-37`: the dump's gate distances from the nearest lane end of a 1+1 road, at either
        // end and on either side; 8.0 m counts, as gates on the 8 m grid lie exactly there.
        let attributes =
            crate::simulation::network::road_types::RoadAttributes::of_edge(graph.edge(id));
        graph.set_edge_cross_section(id, 1, 1, None, Default::default(), attributes);
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);
        let vehicle_xs = || {
            lanes.edge_lanes[&id]
                .iter()
                .map(|&lane| &lanes.lanes[lane])
                .filter(|lane| lane.lane_type == LaneType::Vehicle)
                .flat_map(|lane| [lane.geometry[0].x, lane.geometry[lane.geometry.len() - 1].x])
        };
        // The lanes' ends nearest the middle of the road, where the clearance counts from.
        let west = vehicle_xs().filter(|&x| x < 50.0).fold(f32::MIN, f32::max);
        let east = vehicle_xs().filter(|&x| x > 50.0).fold(f32::MAX, f32::min);
        for (to_end, want) in [
            (14.25, BothSides),
            (10.0, BothSides),
            (8.6, BothSides),
            (8.0, BothSides),
            (5.0, SameSideOnly),
            (3.0, SameSideOnly),
        ] {
            for station in [west + to_end, east - to_end] {
                for side in [-1, 1] {
                    assert_eq!(
                        BuildingAllocator::vehicle_access_at(&graph, id, side, station, &lanes),
                        want,
                        "side {side} {to_end} m from a lane end at {station} m"
                    );
                }
            }
        }
        graph.edge_mut(id).vehicle_frontage_access = SameSideOnly;
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);
        assert_eq!(BuildingAllocator::vehicle_access_at(&graph, id, 1, 50.0, &lanes), SameSideOnly);
    }

    // `PERF-33`: the one-pass frontage scan picks exactly the lanes of the four passes it
    // replaced (a foot lane only where it is the only one of its direction at the sidewalk
    // index, a vehicle lane by `best_vehicle_lane`), on roads and a footpath, every side, and
    // with a foot lane listed twice.
    #[test]
    fn one_pass_frontage_lanes_match_the_per_lane_passes() {
        fn unique(lanes: &LaneSystem, edge_idx: usize, fwd: bool, idx: i8) -> usize {
            let mut found = INVALID_LANE_ID;
            for &id in lanes.edge_lanes.get(&edge_idx).into_iter().flatten() {
                let lane = &lanes.lanes[id];
                if lane.lane_type == LaneType::Foot && lane.is_fwd == fwd && lane.lane_idx == idx {
                    if found != INVALID_LANE_ID {
                        return INVALID_LANE_ID;
                    }
                    found = id;
                }
            }
            found
        }
        let mut graph = RegionGraph::new();
        let mut ids = Vec::new();
        for (k, (primary, allowed, fwd, bkw)) in [
            (TransitType::Road, TransitFlags::CAR | TransitFlags::FOOT, 1, 1),
            (TransitType::Road, TransitFlags::CAR | TransitFlags::FOOT, 2, 2),
            (TransitType::Road, TransitFlags::CAR | TransitFlags::FOOT, 2, 0),
            (TransitType::Road, TransitFlags::CAR, 1, 1),
            (TransitType::Foot, TransitFlags::FOOT, 0, 0),
        ]
        .into_iter()
        .enumerate()
        {
            let z = k as f32 * 50.0;
            let start = graph.add_node(Vector3::new(0.0, 0.0, z), NodeType::Junction);
            let end = graph.add_node(Vector3::new(100.0, 0.0, z), NodeType::Junction);
            let points = vec![graph.node(start).pos, graph.node(end).pos];
            ids.push(graph.add_edge(Edge {
                start_node: start,
                end_node: end,
                primary_type: primary,
                allowed_types: allowed,
                // A car road is walked exactly when it has a sidewalk side (`ROAD-107`).
                sidewalks: if allowed == TransitFlags::CAR {
                    crate::simulation::network::graph::SidewalkSides::NONE
                } else {
                    crate::simulation::network::graph::SidewalkSides::BOTH
                },
                width: 10.0,
                fwd_lanes: fwd,
                bkw_lanes: bkw,
                physical_length: 100.0,
                physical_geometry: points.clone(),
                geometry: points,
                vehicle_frontage_access: VehicleFrontageAccess::BothSides,
                ..Default::default()
            }));
        }
        let mut lanes = LaneSystem::new();
        lanes.rebuild(&mut graph);
        let check = |lanes: &LaneSystem, graph: &RegionGraph| {
            for &id in &ids {
                let edge = graph.edge(id);
                for side in [-1i8, 0, 1] {
                    let idx = if edge.primary_type == TransitType::Foot { 0 } else { side * 100 };
                    let found = frontage_lanes(lanes, id, edge, side);
                    assert_eq!(found.foot, [unique(lanes, id, true, idx), unique(lanes, id, false, idx)]);
                    assert_eq!(
                        found.car,
                        [best_vehicle_lane(lanes, id, true), best_vehicle_lane(lanes, id, false)]
                    );
                }
            }
        };
        check(&lanes, &graph);
        assert!(ids.iter().any(|id| frontage_lanes(&lanes, *id, graph.edge(*id), 1).foot[0] != INVALID_LANE_ID));
        // A foot lane listed twice is no longer the only one.
        let foot = lanes.edge_lanes[&ids[0]]
            .iter()
            .copied()
            .find(|&id| lanes.lanes[id].lane_type == LaneType::Foot)
            .unwrap();
        lanes.edge_lanes.get_mut(&ids[0]).unwrap().push(foot);
        check(&lanes, &graph);
    }
}

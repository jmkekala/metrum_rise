// SPDX-License-Identifier: GPL-3.0-or-later

//! Residents on bicycles and e-scooters (`ROAD-153`). A cyclist is a walker with one of the two:
//! its trip is planned, routed and saved as a walk, on the same foot lanes, and only how it moves
//! differs. One rule holds for both: a resident who has one rides every trip on foot of
//! [`RIDE_FROM_M`] or more and walks a shorter one ([`takes_bicycle`]), decided once, as it sets
//! off from a building.
//!
//! A cyclist rides at [`PLAIN_RIDE`] times the walking speed on a plain sidewalk, past the
//! walkers, and at [`SPLIT_RIDE`] times on a cycling half, where it minds only other cyclists and
//! is drawn on that half, while the walkers there keep to the other. Over crossings and round
//! junction corners it keeps walking pace ([`foot_speed`], [`split_shift_m`]). Every choice prices
//! the trip as a walk at the mean speed; only the minute a commuter leaves home counts what the way
//! takes itself, crossings and ride included ([`FootTrip`], `ROAD-154`).

use super::determinism::stable_unit_f32;
use super::walker_gait::walker_speed;
use super::{AGE_ADULT, AGE_CHILD, LaneEntry};
use crate::config::AGENT_WALK_SPEED_MS;
use crate::simulation::economy::definitions::EducationTier;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::lanes::rebuild::sidewalk_offset;
use crate::simulation::network::lanes::{Lane, LaneSystem, LaneType};
use crate::simulation::network::types::TransitType;

/// The least planned length of a trip on foot that is ridden, door to door, metres.
const RIDE_FROM_M: f32 = 500.0;
/// The mean speed of a ride on a plain sidewalk, in walking speeds (6 m/s).
const PLAIN_RIDE: f32 = 1.5;
/// The mean speed of a ride on a cycling half, in walking speeds (8 m/s).
const SPLIT_RIDE: f32 = 2.0;
/// The widest riding speed difference from the mean, as a fraction.
const RIDE_SPREAD: f32 = 0.045;
/// The fastest anyone goes on a foot lane, m/s: the fastest cyclist on a cycling half.
pub(crate) const FOOT_SPEED_MAX_MS: f32 = AGENT_WALK_SPEED_MS * SPLIT_RIDE * (1.0 + RIDE_SPREAD);
/// The part of the residents who go by e-scooter once they are of age.
const SCOOTER_SHARE: f32 = 0.22;
/// Extra metres a cyclist counts a road's sidewalk without cycling as, against one with it.
pub(crate) const PLAIN_SIDEWALK_COST_M: f32 = 30.0;
/// Metres ridden for one turn of the cranks.
pub(crate) const METRES_PER_CRANK_TURN: f32 = 5.7;
/// How far right of the cycling half's middle a cyclist is drawn, metres.
pub(crate) const KEEP_RIGHT_M: f32 = 0.42;
/// Neighbours of one's own kind read on a split path (see [`own_kind`]).
pub(crate) const OWN_KIND_MAX: usize = 24;

const CYCLES_SALT: u64 = 0x4359_434C_4553_3F3F;
const SCOOTER_SALT: u64 = 0x534B_5555_5421_3F3F;
const SPEED_SALT: u64 = 0x4359_434C_5350_4544;

/// Whether what this resident rides is an e-scooter, not a bicycle. Pure in the seed.
#[inline(always)]
pub(crate) fn rides_scooter(schedule_seed: u32) -> bool {
    stable_unit_f32(u64::from(schedule_seed) ^ SCOOTER_SALT) < SCOOTER_SHARE
}

/// Whether this resident has something to ride: an e-scooter's seed one as an adult and nothing
/// before or after; of the others two adults in three a bicycle, half of the children and a third
/// of the elders. Pure in the seed, so the same people cycle every day.
fn cycles(schedule_seed: u32, age_group: u8) -> bool {
    if rides_scooter(schedule_seed) {
        return age_group == AGE_ADULT;
    }
    let share = match age_group {
        AGE_ADULT => 0.66,
        AGE_CHILD => 0.5,
        _ => 0.33,
    };
    stable_unit_f32(u64::from(schedule_seed) ^ CYCLES_SALT) < share
}

/// The age group whose bicycles and scooters a resident has: its own, but an adult's for a student,
/// who stays in the child group to 22 (`ECON-78`). A child with finished schooling is of age. O(1).
#[inline(always)]
pub(crate) fn rider_group(age_group: u8, education: u8) -> u8 {
    if age_group == AGE_CHILD && education != EducationTier::None as u8 {
        AGE_ADULT
    } else {
        age_group
    }
}

/// Whether a resident of [`rider_group`] `group` setting off on a trip on foot planned to last
/// `walk_s` seconds at the mean walking speed, door to door, rides it (module docs). O(1), pure.
pub(crate) fn takes_bicycle(schedule_seed: u32, group: u8, walk_s: f32) -> bool {
    walk_s * AGENT_WALK_SPEED_MS >= RIDE_FROM_M && cycles(schedule_seed, group)
}

/// What a trip on foot is made of, metres, by how fast it goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct FootTrip {
    /// Along sidewalks and paths, where a cyclist rides.
    pub(crate) sidewalk_m: f32,
    /// Over crossings, round junction corners and to and from the doors, at walking pace.
    pub(crate) paced_m: f32,
}

impl FootTrip {
    /// The seconds the trip takes this resident at its own speeds, ridden (`cycling`) or walked. A
    /// ride counts every sidewalk as a plain one, so it is there earlier over cycling halves. O(1).
    pub(crate) fn seconds(self, schedule_seed: u32, cycling: bool) -> f32 {
        self.sidewalk_m / foot_speed(schedule_seed, cycling, FootWay::Plain)
            + self.paced_m / walker_speed(schedule_seed)
    }
}

/// What a cyclist rides on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FootWay {
    /// A cycling half.
    Cycling,
    /// A road's sidewalk or a path without one.
    Plain,
    /// A crossing or a junction's corner, where everybody keeps to walking pace.
    Crossing,
}

/// What foot lane `lane` is to a cyclist. `O(1)`.
#[inline]
pub(crate) fn foot_way(lane: &Lane, graph: &RegionGraph) -> FootWay {
    if has_cycle_half(lane, graph) {
        FootWay::Cycling
    } else if lane.lane_type == LaneType::Foot && lane.edge_id != usize::MAX {
        FootWay::Plain
    } else {
        FootWay::Crossing
    }
}

/// Whether foot lane `lane` runs along a cycling half. `O(1)`.
#[inline]
pub(crate) fn has_cycle_half(lane: &Lane, graph: &RegionGraph) -> bool {
    lane.lane_type == LaneType::Foot
        && graph.get_edge(lane.edge_id).is_some_and(|edge| {
            // Few roads have one: only theirs work out the side, which a walkway's own half ignores.
            edge.sidewalk_widths.cycling().any()
                && edge
                    .cycle_half(sidewalk_offset(edge, lane.lane_idx) > 0.0)
                    .is_some()
        })
}

/// The own speed of a person on foot, bicycle or e-scooter, m/s: a cyclist's on a plain sidewalk
/// and on a cycling half (module docs), else the walking pace. At most [`FOOT_SPEED_MAX_MS`]. The
/// movement step and the lane claims both take it from here.
#[inline(always)]
pub(crate) fn foot_speed(schedule_seed: u32, cycling: bool, way: FootWay) -> f32 {
    let ride = match way {
        FootWay::Plain if cycling => PLAIN_RIDE,
        FootWay::Cycling if cycling => SPLIT_RIDE,
        _ => return walker_speed(schedule_seed),
    };
    let unit = stable_unit_f32(u64::from(schedule_seed) ^ SPEED_SALT);
    AGENT_WALK_SPEED_MS * ride * (1.0 + RIDE_SPREAD * (2.0 * unit - 1.0))
}

/// The same as a share of the mean walking speed, as the crowd's rules count a pace.
#[inline(always)]
pub(crate) fn foot_pace(schedule_seed: u32, cycling: bool, way: FootWay) -> f32 {
    foot_speed(schedule_seed, cycling, way) / AGENT_WALK_SPEED_MS
}

/// The entries of a lane `bucket` from distance `from` to `to` for which `is_own_kind` holds, in
/// bucket order: whom a cyclist or a walker minds on a split path. At most [`OWN_KIND_MAX`],
/// written to `out`. O(log bucket + entries between).
pub(crate) fn own_kind<'a>(
    bucket: &[LaneEntry],
    from: f32,
    to: f32,
    is_own_kind: impl Fn(usize) -> bool,
    out: &'a mut [LaneEntry; OWN_KIND_MAX],
) -> &'a [LaneEntry] {
    let start = bucket.partition_point(|&(d, _, _)| d < from);
    let mut count = 0;
    for &entry in bucket[start..].iter().take_while(|&&(d, _, _)| d <= to) {
        if count == OWN_KIND_MAX {
            break;
        }
        if is_own_kind(entry.1) {
            out[count] = entry;
            count += 1;
        }
    }
    &out[..count]
}

/// How far left of foot lane `lane_id`'s centre line its walkers (or its cyclists) keep because
/// of a cycling half, metres, at `d` along it: the middle of their half, and on a junction's
/// connector an even change from the half they leave to the one they join. 0 without a cycling
/// half. `O(1)` on a road lane, `O(foot lanes at the node)` on a connector.
pub(crate) fn split_shift_m(
    lanes: &LaneSystem,
    graph: &RegionGraph,
    lane_id: usize,
    d: f32,
    cycling: bool,
) -> f32 {
    let Some(lane) = lanes.lanes.get(lane_id) else {
        return 0.0;
    };
    if lane.edge_id != usize::MAX {
        return half_shift_m(lane, graph, cycling);
    }
    let shift_of = |id: usize| {
        lanes
            .lanes
            .get(id)
            .map_or(0.0, |lane| half_shift_m(lane, graph, cycling))
    };
    let after = lane.next_lanes.first().map_or(0.0, |&next| shift_of(next));
    let before = if lane.node_id < graph.node_adjacency_count() {
        graph
            .incident_edges(lane.node_id as u32)
            .iter()
            .filter(|&&edge| graph.edge(edge).sidewalk_widths.cycling().any())
            .filter_map(|edge| lanes.edge_lanes.get(edge))
            .flatten()
            .find(|&&id| lanes.lanes[id].next_lanes.contains(&lane_id))
            .map_or(0.0, |&id| shift_of(id))
    } else {
        0.0
    };
    let t = (d / lane.length.max(f32::EPSILON)).clamp(0.0, 1.0);
    before + (after - before) * t
}

// The shift on a road's or a path's own foot lane: the middle of the half, left of travel.
fn half_shift_m(lane: &Lane, graph: &RegionGraph, cycling: bool) -> f32 {
    if lane.lane_type != LaneType::Foot {
        return 0.0;
    }
    let Some(edge) = graph.get_edge(lane.edge_id) else {
        return 0.0;
    };
    if !edge.sidewalk_widths.cycling().any() {
        return 0.0;
    }
    let centre_m = if edge.primary_type == TransitType::Foot {
        0.0
    } else {
        sidewalk_offset(edge, lane.lane_idx)
    };
    let Some(middle_m) = edge.split_middle_m(centre_m > 0.0, cycling) else {
        return 0.0;
    };
    let right_m = middle_m - centre_m;
    if lane.is_fwd { -right_m } else { right_m }
}

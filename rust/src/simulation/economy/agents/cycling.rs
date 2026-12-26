// SPDX-License-Identifier: GPL-3.0-or-later

//! Residents on bicycles (`ROAD-150`). A cyclist is a walker with a bicycle: its trip is planned,
//! routed and saved as a walk, on the same foot lanes, and only how it moves differs. Whether a
//! resident takes the bicycle is decided once, as it sets off on foot from a building
//! ([`takes_bicycle`]): a trip of middling length, enough of it along cycling halves, and a
//! resident who cycles. Without a cycling half on the way nobody cycles.
//!
//! On a cycling half a cyclist rides at its own cycling speed, minds only other cyclists and is
//! drawn on that half, while the walkers there keep to the other; elsewhere it rides at walking
//! pace among the walkers ([`foot_speed`], [`split_shift_m`]).
//!
//! Some adults have an e-scooter instead ([`rides_scooter`]). They are cyclists in everything but
//! where they ride: any trip of that length will do, with or without cycling halves, and on a
//! plain sidewalk they ride past the walkers.

use super::determinism::stable_unit_f32;
use super::walker_gait::walker_speed;
use super::{AGE_ADULT, AGE_CHILD, LaneEntry};
use crate::config::AGENT_WALK_SPEED_MS;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::lanes::rebuild::sidewalk_offset;
use crate::simulation::network::lanes::{Lane, LaneSystem, LaneType};
use crate::simulation::network::types::TransitType;

/// A mean cyclist's speed on a cycling half, m/s (17.3 km/h).
pub(crate) const CYCLIST_SPEED_MS: f32 = 4.8;
/// The widest cycling speed difference from the mean, as a fraction (16.5 to 18 km/h).
const CYCLIST_SPREAD: f32 = 0.045;
/// An e-scooter's mean speed on a cycling half and on a sidewalk, m/s (20.9 km/h).
const SCOOTER_SPEED_MS: f32 = 5.8;
/// The part of the residents who go by e-scooter once they are of age.
const SCOOTER_SHARE: f32 = 0.22;
/// Trips cycled, metres of road: shorter ones are quicker on foot than fetching the bicycle.
const TRIP_M: [f32; 2] = [200.0, 3_500.0];
/// The least part of a cycled trip on roads and paths with a cycling half.
const CYCLE_SHARE_MIN: f32 = 1.0 / 3.0;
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

/// Whether this resident cycles at all: two adults in three, half of the children, a third of
/// the elders. Those with an e-scooter's seed ride it as adults and nothing before or after. Pure
/// in the seed, so the same people cycle every day.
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

/// Whether a resident setting off on foot along node path `path` takes the bicycle (module
/// docs). `O(path)`, once a departure; `O(1)` for a resident who does not cycle.
pub(crate) fn takes_bicycle(
    schedule_seed: u32,
    age_group: u8,
    path: &[u32],
    graph: &RegionGraph,
) -> bool {
    if path.len() < 2 || !cycles(schedule_seed, age_group) {
        return false;
    }
    let (mut total, mut cycled) = (0.0_f32, 0.0_f32);
    for pair in path.windows(2) {
        let Some(edge) = graph
            .get_edge_between_nodes(pair[0], pair[1])
            .and_then(|edge| graph.get_edge(edge))
        else {
            return false;
        };
        total += edge.physical_length;
        if edge.cycle_half(true).is_some() || edge.cycle_half(false).is_some() {
            cycled += edge.physical_length;
        }
        if total > TRIP_M[1] {
            return false;
        }
    }
    total >= TRIP_M[0]
        && (rides_scooter(schedule_seed) || cycled >= total * CYCLE_SHARE_MIN)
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
            // A walkway's own half ignores the side.
            edge.cycle_half(sidewalk_offset(edge, lane.lane_idx) > 0.0)
                .is_some()
        })
}

/// The own speed of a person on foot, bicycle or e-scooter, m/s: a cyclist's on a cycling half, an
/// e-scooter's there and on a plain sidewalk, else the walking pace. The movement step and the
/// lane claims both take it from here.
#[inline(always)]
pub(crate) fn foot_speed(schedule_seed: u32, cycling: bool, way: FootWay) -> f32 {
    let mean = match way {
        FootWay::Cycling | FootWay::Plain if cycling && rides_scooter(schedule_seed) => {
            SCOOTER_SPEED_MS
        }
        FootWay::Cycling if cycling => CYCLIST_SPEED_MS,
        _ => return walker_speed(schedule_seed),
    };
    let unit = stable_unit_f32(u64::from(schedule_seed) ^ SPEED_SALT);
    mean * (1.0 + CYCLIST_SPREAD * (2.0 * unit - 1.0))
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

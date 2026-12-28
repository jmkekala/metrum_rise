// SPDX-License-Identifier: GPL-3.0-or-later

//! `TRAFFIC-07` audit: runs a prepared snapshot's day and counts, every few game hours, the
//! lanes holding more cars than fit and the cars stacked at one point of a lane, plus the cars
//! waiting at a node for their first lane and at an attach point for a gap (`TRAFFIC-11`), and at
//! its end the day's trip times (`TRAFFIC-38`) and crossings of the road (`PARK-32`). A
//! diagnostic of lane entry, not acceptance timing.

mod crossings;
mod ring_day;
mod rings;
mod stuck;
mod trips;
mod waits;

use super::{FRAME_DT_S, MINUTES_PER_DAY, absolute_minute};
use crate::nodes::sim::core::populated_city::contract_fixtures::{cache_dir, residents, timing_mode};
use crate::config::{CAR_BODY_LENGTH_M, IDM_S_MIN};
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::economy::agents::tick::{LaneBody, lane_body};
use crate::simulation::economy::agents::{
    ACCESS_LANE_ATTACH_PENDING, ACCESS_PLAN_VALID, ACCESS_WALK_STRANDED, MODE_WALK,
    TRANSIT_INTERSECTION, TRANSIT_NETWORK,
};

// Cars closer than this to a lane's start count as one stack.
const STACK_RADIUS_M: f32 = 0.5;

// Whether car `i` drives on the road network (a vehicle, not a walker).
fn in_play(agents: &crate::simulation::economy::agents::AgentVec, i: usize) -> bool {
    (agents.transit[i] == TRANSIT_NETWORK || agents.transit[i] == TRANSIT_INTERSECTION)
        && agents.transit_mode[i] != MODE_WALK
}

// A road lane's (origin, terminal) nodes.
fn lane_nodes(core: &SimCore, lane: usize) -> Option<(u32, u32)> {
    let l = core.transit_network.lane_system.lanes.get(lane)?;
    if l.edge_id == usize::MAX {
        return None;
    }
    let edge = core.region_graph.edge(l.edge_id);
    Some(if l.is_fwd {
        (edge.start_node, edge.end_node)
    } else {
        (edge.end_node, edge.start_node)
    })
}

// `TRAFFIC-15`/`TRAFFIC-13`: the detach plans of the vehicles on the road, computed from the
// agent columns alone, so the `dev` control and the fix count the same way.
// - `at_lane_end`: the detach point is the detach lane's end (d >= length - 1e-4). On `dev` a
//   car cannot detach at d >= length: no movement step ends there inside the lane.
// - `beyond_lane_end`: d > length + 1e-4, which the planner's legality rejects.
// - `looping`: the remaining route visits the detach lane before its last visit (the car is on
//   it with route left, or the route still runs the lane's origin to its terminal, or it waits
//   to attach to it behind the detach point). On `dev` such a car detaches on the first visit.
// O(agents + route lengths), serial: a test diagnostic.
fn detach_plans(core: &SimCore) -> serde_json::Value {
    let agents = &core.agents.agents;
    let lanes = &core.transit_network.lane_system.lanes;
    let (mut planned, mut at_end, mut beyond_end, mut looping) = (0_u32, 0_u32, 0_u32, 0_u32);
    let mut at_end_targets = std::collections::BTreeMap::<usize, u32>::new();
    for i in 0..agents.len() {
        if !in_play(agents, i) || (agents.access_flags[i] & ACCESS_PLAN_VALID) == 0 {
            continue;
        }
        let detach = agents.planned_detach_lane_id[i] as usize;
        let Some((origin, terminal)) = lane_nodes(core, detach) else {
            continue;
        };
        planned += 1;
        let d = agents.planned_detach_lane_d[i];
        let length = lanes[detach].length;
        if d >= length - 1e-4 {
            at_end += 1;
            *at_end_targets.entry(agents.target_building[i]).or_default() += 1;
        }
        beyond_end += u32::from(d > length + 1e-4);
        let path = &agents.current_path[i];
        let mut rest = &path[agents.current_path_index[i].min(path.len())..];
        let lane = agents.current_lane_id[i];
        if let Some((_, lane_terminal)) = lane_nodes(core, lane)
            && rest.first() == Some(&lane_terminal)
        {
            rest = &rest[1..];
        }
        let on_detach_early = lane == detach && !rest.is_empty();
        let runs_detach_lane = rest.windows(2).any(|w| w[0] == origin && w[1] == terminal);
        let attaches_behind = lane == usize::MAX
            && (agents.access_flags[i] & ACCESS_LANE_ATTACH_PENDING) != 0
            && agents.planned_attach_lane_id[i] as usize == detach
            && agents.planned_attach_lane_d[i] > d;
        looping += u32::from(on_detach_early || runs_detach_lane || attaches_behind);
    }
    let mut top: Vec<(usize, u32)> = at_end_targets.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    top.truncate(5);
    serde_json::json!({
        "planned": planned, "at_lane_end": at_end, "beyond_lane_end": beyond_end,
        "looping": looping, "at_lane_end_top_targets": top,
    })
}

// `TRAFFIC-24`: walkers waiting at the end of a road lane with no plan and no destination (not
// stranded, which have a plan home), with and without a home, and the other walkers on those
// lanes, which queue behind them. From the agent columns alone, so the `dev` control and the fix
// count the same way. O(agents), serial: a test diagnostic.
fn walkers_at_path_end(core: &SimCore) -> serde_json::Value {
    let agents = &core.agents.agents;
    let lanes = &core.transit_network.lane_system.lanes;
    let buildings = core.allocator.buildings.len();
    let walker_on_road_lane = |i: usize| {
        agents.transit[i] == TRANSIT_NETWORK
            && agents.transit_mode[i] == MODE_WALK
            && lanes
                .get(agents.current_lane_id[i])
                .is_some_and(|lane| lane.edge_id != usize::MAX)
    };
    let (mut with_home, mut without_home) = (0_u32, 0_u32);
    let mut waiting_lanes = std::collections::BTreeMap::<usize, u32>::new();
    for i in 0..agents.len() {
        if !walker_on_road_lane(i)
            || agents.access_flags[i] & (ACCESS_PLAN_VALID | ACCESS_WALK_STRANDED) != 0
            || agents.target_building[i] != usize::MAX
        {
            continue;
        }
        let lane = agents.current_lane_id[i];
        if agents.lane_distance[i] < lanes[lane].length - 1e-3 {
            continue;
        }
        if agents.home_building[i] < buildings {
            with_home += 1;
        } else {
            without_home += 1;
        }
        *waiting_lanes.entry(lane).or_default() += 1;
    }
    let on_waiting_lanes = (0..agents.len())
        .filter(|&i| {
            walker_on_road_lane(i) && waiting_lanes.contains_key(&agents.current_lane_id[i])
        })
        .count() as u32;
    let waiting: u32 = waiting_lanes.values().sum();
    serde_json::json!({
        "with_home": with_home, "without_home": without_home,
        "lanes": waiting_lanes.len(), "queued_behind": on_waiting_lanes - waiting,
    })
}

// Counts vehicles by lane from the agent columns. O(agents + lanes), serial: a test diagnostic
// run a few times per game day.
fn audit(core: &SimCore) -> serde_json::Value {
    let agents = &core.agents.agents;
    let lanes = &core.transit_network.lane_system.lanes;
    let mut count = vec![0_u32; lanes.len()];
    // Metres of lane the cars on it need: each its body length and the standstill gap
    // (`TRAFFIC-38`).
    let mut need = vec![0.0_f32; lanes.len()];
    // Each lane's rearmost and foremost body, with its centre.
    let mut ends = vec![((f32::MAX, LaneBody::CAR), (f32::MIN, LaneBody::CAR)); lanes.len()];
    let mut at_start = vec![0_u32; lanes.len()];
    let (mut held, mut held_freight, mut held_at_attach) = (0_u32, 0_u32, 0_u32);
    let mut attach_lanes = Vec::new();
    for i in 0..agents.len() {
        let on_road =
            agents.transit[i] == TRANSIT_NETWORK || agents.transit[i] == TRANSIT_INTERSECTION;
        if !on_road || agents.transit_mode[i] == MODE_WALK {
            continue;
        }
        let lane = agents.current_lane_id[i];
        if lane >= lanes.len() {
            if lane == usize::MAX && (agents.access_flags[i] & ACCESS_LANE_ATTACH_PENDING) != 0 {
                held_at_attach += 1;
                attach_lanes.push(agents.planned_attach_lane_id[i] as usize);
            } else if lane == usize::MAX
                && agents.transit[i] == TRANSIT_NETWORK
                && !agents.current_path[i].is_empty()
            {
                held += 1;
                held_freight += u32::from(agents.freight_shipment_id[i] != u64::MAX);
            }
            continue;
        }
        count[lane] += 1;
        let body = lane_body(agents.transit_mode[i], agents.vehicle_type[i]);
        let d = body.centre(agents.lane_distance[i]);
        need[lane] += 2.0 * body.half + IDM_S_MIN;
        let (rear, front) = &mut ends[lane];
        if d < rear.0 {
            *rear = (d, body);
        }
        if d > front.0 {
            *front = (d, body);
        }
        at_start[lane] += u32::from(agents.lane_distance[i] < STACK_RADIUS_M);
    }
    // The most the spacings on a lane may sum to (of a lane with bodies on it). Lane distances lie on the lane, so its bodies' spacings sum to at most L plus the rear body's
    // reach behind its own, the front one's ahead of its own, and one gap.
    let most = |lane: usize| {
        let ((_, rear), (_, front)) = ends[lane];
        lanes[lane].length + (rear.half + rear.back) + front.front() + IDM_S_MIN + 1e-3
    };
    // A car's spacing: the fit reported for the worst lane and the room for one more car.
    let spacing = CAR_BODY_LENGTH_M + IDM_S_MIN;
    let (mut over_fit, mut over_slots, mut worst_ratio, mut worst_lane) =
        (0_u32, 0_u32, 0.0_f32, 0);
    let (mut stacked_lanes, mut stacked_cars, mut max_stack) = (0_u32, 0_u32, 0_u32);
    for (lane, &cars) in count.iter().enumerate() {
        // A lane is full past L, overfilled past `most` (as `floor(L / spacing)` cars, and one
        // more, for cars of one class).
        let length = lanes[lane].length;
        over_fit += u32::from(cars > 1 && need[lane] > length);
        over_slots += u32::from(cars > 1 && need[lane] > most(lane));
        let ratio = need[lane] / length.max(spacing);
        if ratio > worst_ratio {
            (worst_ratio, worst_lane) = (ratio, lane);
        }
        if at_start[lane] >= 2 {
            stacked_lanes += 1;
            stacked_cars += at_start[lane];
            max_stack = max_stack.max(at_start[lane]);
        }
    }
    // The lanes cars wait to attach to, and how many of them hold at least as many cars as fit.
    attach_lanes.sort_unstable();
    attach_lanes.dedup();
    let attach_lanes_full = attach_lanes
        .iter()
        .filter(|&&lane| {
            lane < lanes.len() && count[lane] > 0 && need[lane] + spacing > lanes[lane].length
        })
        .count();
    // The lanes the audit flags, with who is on them (diagnostic detail).
    let mut flagged = Vec::new();
    for (lane, &cars) in count.iter().enumerate() {
        let fit = ((lanes[lane].length / spacing).floor() as u32).max(1);
        let overfilled = cars > 1 && need[lane] > most(lane);
        if !overfilled && at_start[lane] < 2 {
            continue;
        }
        let mut kinds = std::collections::BTreeMap::<String, u32>::new();
        let mut sample = Vec::new();
        for i in 0..agents.len() {
            if agents.current_lane_id[i] != lane
                || agents.transit_mode[i] == MODE_WALK
                || !(agents.transit[i] == TRANSIT_NETWORK
                    || agents.transit[i] == TRANSIT_INTERSECTION)
            {
                continue;
            }
            let near_start = agents.lane_distance[i] < STACK_RADIUS_M;
            let key = format!(
                "transit={} mode={} freight={} path_left={} start={} detach_lane_here={}",
                agents.transit[i],
                agents.transit_mode[i],
                agents.freight_shipment_id[i] != u64::MAX,
                agents.current_path[i]
                    .len()
                    .saturating_sub(agents.current_path_index[i]),
                near_start,
                agents.planned_detach_lane_id[i] as usize == lane,
            );
            *kinds.entry(key).or_default() += 1;
            if near_start && sample.len() < 3 {
                sample.push(serde_json::json!({
                    "agent": i, "node": agents.current_node[i], "edge": agents.current_edge[i],
                    "d": agents.lane_distance[i], "speed": agents.speed[i],
                    "lane_change_from": agents.lane_change_from_lane_id[i],
                    "building": agents.current_building[i], "target": agents.target_building[i],
                    "access": agents.access_flags[i],
                }));
            }
        }
        let l = &lanes[lane];
        flagged.push(serde_json::json!({
            "lane": lane, "edge": l.edge_id, "node": l.node_id, "fwd": l.is_fwd,
            "length": l.length, "cars": cars, "fit": fit, "at_start": at_start[lane],
            "kinds": kinds, "sample": sample,
        }));
        if flagged.len() >= 6 {
            break;
        }
    }
    serde_json::json!({
        "flagged": flagged,
        "vehicles_on_lanes": count.iter().sum::<u32>(),
        "lanes_over_fit": over_fit, "lanes_over_fit_plus_one": over_slots,
        "worst_lane_cars": count.get(worst_lane).copied().unwrap_or(0),
        "worst_lane_fit": lanes.get(worst_lane).map_or(0, |lane| (lane.length / spacing).floor() as u32),
        "stacked_lanes": stacked_lanes, "stacked_cars": stacked_cars, "max_stack": max_stack,
        "held_at_node": held, "held_freight": held_freight, "held_at_attach": held_at_attach,
        "attach_lanes": attach_lanes.len(), "attach_lanes_full": attach_lanes_full,
    })
}

// Diagnostic: reports agents that moved onto a long lane that was already full in the previous
// frame, with where they came from. Returns the number reported.
fn trace_entries(
    core: &SimCore,
    previous_lane: &mut Vec<usize>,
    previous_count: &mut Vec<u32>,
    previous_state: &mut Vec<(u8, usize, f32, u32, usize)>,
    previous_removed: &mut u64,
) -> u32 {
    let agents = &core.agents.agents;
    let lanes = &core.transit_network.lane_system.lanes;
    let spacing = CAR_BODY_LENGTH_M + IDM_S_MIN;
    let mut count = vec![0_u32; lanes.len()];
    let mut reported = 0;
    previous_lane.resize(agents.len(), usize::MAX);
    previous_state.resize(agents.len(), (0, usize::MAX, 0.0, u32::MAX, usize::MAX));
    let removed =
        crate::debug::work::snapshot()[crate::debug::work::Work::BuildingsRemoved as usize];
    previous_count.resize(lanes.len(), 0);
    for i in 0..agents.len() {
        let on_road =
            agents.transit[i] == TRANSIT_NETWORK || agents.transit[i] == TRANSIT_INTERSECTION;
        if on_road && agents.transit_mode[i] != MODE_WALK && agents.current_lane_id[i] < lanes.len()
        {
            count[agents.current_lane_id[i]] += 1;
        }
    }
    for i in 0..agents.len() {
        let lane = agents.current_lane_id[i];
        let on_road =
            agents.transit[i] == TRANSIT_NETWORK || agents.transit[i] == TRANSIT_INTERSECTION;
        if on_road
            && agents.transit_mode[i] != MODE_WALK
            && lane < lanes.len()
            && previous_lane[i] != lane
        {
            let fit = (lanes[lane].length / spacing).floor() as u32;
            if previous_count[lane] > fit {
                reported += 1;
                eprintln!(
                    "TRAFFIC07_ENTRY {}",
                    serde_json::json!({
                        "minute": absolute_minute(core), "buildings_removed_total": removed,
                        "buildings_removed_in_frame": removed - *previous_removed, "agent": i, "lane": lane, "fit": fit,
                        "count_before": previous_count[lane], "count_now": count[lane],
                        "from_lane": previous_lane[i], "d": agents.lane_distance[i],
                        "transit": agents.transit[i], "freight": agents.freight_shipment_id[i] != u64::MAX,
                        "access": agents.access_flags[i], "node": agents.current_node[i],
                        "lane_change_from": agents.lane_change_from_lane_id[i],
                        "path_left": agents.current_path[i].len().saturating_sub(agents.current_path_index[i]),
                        "detach_lane": agents.planned_detach_lane_id[i], "detach_d": agents.planned_detach_lane_d[i],
                        "lane_edge": lanes[lane].edge_id, "lane_node": lanes[lane].node_id,
                        "lane_len": lanes[lane].length,
                        "prev_transit": previous_state[i].0, "prev_raw_lane": previous_state[i].1,
                        "prev_d": previous_state[i].2, "prev_node": previous_state[i].3,
                        "prev_building": previous_state[i].4, "home": agents.home_building[i],
                        "target": agents.target_building[i], "speed": agents.speed[i],
                    })
                );
            }
        }
        previous_lane[i] = if on_road { lane } else { usize::MAX };
        previous_state[i] = (
            agents.transit[i],
            lane,
            agents.lane_distance[i],
            agents.current_node[i],
            agents.current_building[i],
        );
    }
    previous_count.copy_from_slice(&count);
    *previous_removed = removed;
    reported
}

// The audit's event counters since `start`.
fn work_since(start: &[u64; crate::debug::work::WORK_COUNT]) -> serde_json::Value {
    use crate::debug::work::{Work, snapshot};
    let now = snapshot();
    let delta = |work: Work| now[work as usize] - start[work as usize];
    serde_json::json!({
        "freight_deliveries": delta(Work::FreightDeliveries),
        "trip_failures": delta(Work::TripFailures),
        "missed_turns": delta(Work::MissedTurns),
        "missing_connections": delta(Work::MissingConnections),
        "walkers_home_after_cancel": delta(Work::WalkersHomeAfterCancel),
        "drivers_home_after_cancel": delta(Work::DriversHomeAfterCancel),
    })
}

#[test]
#[ignore = "TRAFFIC-07 lane-entry audit over one game day of a prepared snapshot; release"]
fn traffic07_lane_entry_audit() {
    timing_mode();
    let every_minutes: u64 = std::env::var("METRUM_AUDIT_EVERY_MINUTES")
        .map(|value| {
            value
                .parse()
                .expect("METRUM_AUDIT_EVERY_MINUTES must be an integer")
        })
        .unwrap_or(240);
    let speed: f32 = std::env::var("METRUM_PERF07_SPEED")
        .map(|value| value.parse().expect("METRUM_PERF07_SPEED must be a number"))
        .unwrap_or(32.0);
    // METRUM_AUDIT_FRESH=1 builds the city as the envelope does (`PopulatedCity::build`, the
    // snapshot's day-12 boundary not reached yet), so a multi-day audit follows the envelope's days.
    let mut city = if std::env::var("METRUM_AUDIT_FRESH").is_ok_and(|value| value == "1") {
        super::super::PopulatedCity::build(residents())
    } else {
        crate::nodes::sim::core::populated_city::snapshot_fixtures::load_snapshot(residents(), &cache_dir())
    };
    let core = &mut city.core;
    core.time.speed_multiplier = speed;
    let start = absolute_minute(core);
    // METRUM_AUDIT_DAYS runs more days; the wait report prints at every day end.
    let days: u64 = std::env::var("METRUM_AUDIT_DAYS")
        .map(|value| value.parse().expect("METRUM_AUDIT_DAYS must be an integer"))
        .unwrap_or(1);
    let end = start + days * MINUTES_PER_DAY;
    let mut next = start;
    let mut next_report = start + MINUTES_PER_DAY;
    let mut waits = waits::WaitBook::default();
    let mut last_wait_minute = u64::MAX;
    let trace = std::env::var("METRUM_AUDIT_TRACE").is_ok();
    let mut previous_lane: Vec<usize> = Vec::new();
    let mut previous_count: Vec<u32> = Vec::new();
    let mut previous_state: Vec<(u8, usize, f32, u32, usize)> = Vec::new();
    let mut previous_removed = 0;
    let mut traced = 0;
    let mut frame = 0_u64;
    // Event counts since the audit's start (`ROAD-94`: missed turns, missing connectors, and the
    // deliveries a control compares).
    let work_start = crate::debug::work::snapshot();
    let mut ring_day = ring_day::RingDay::new(core);
    let mut trips = trips::TripBook::new();
    let mut crossings = crossings::CrossingBook::new();
    // `TRAFFIC-38` flow check: stationary vehicles, lane throughput, trip ages, per day.
    let mut flow = stuck::FlowBook::default();
    flow.start(core);
    stuck::FlowBook::short_lanes(core);
    loop {
        if trace && traced < 400 {
            traced += trace_entries(
                core,
                &mut previous_lane,
                &mut previous_count,
                &mut previous_state,
                &mut previous_removed,
            );
        }
        let now = absolute_minute(core);
        if now != last_wait_minute {
            waits.update(core, now);
            flow.sample(core, now);
            last_wait_minute = now;
        }
        if now >= next {
            eprintln!(
                "TRAFFIC07_AUDIT {}",
                serde_json::json!({
                    "residents": residents(), "minute": now - start, "audit": audit(core),
                    "waits": waits.summary(now), "detach_plans": detach_plans(core),
                    "work": work_since(&work_start),
                    "walkers_at_path_end": walkers_at_path_end(core),
                })
            );
            waits.standing_queues(core, now - start);
            let cycles = waits::wait_cycles(core);
            let mut sizes: Vec<usize> = cycles.iter().map(|c| c.cars.len()).collect();
            sizes.sort_unstable_by(|a, b| b.cmp(a));
            eprintln!(
                "TRAFFIC14_CYCLES {}",
                serde_json::json!({
                    "minute": now - start, "cycles": cycles.len(),
                    "cars": sizes.iter().sum::<usize>(), "largest": &sizes[..sizes.len().min(12)],
                    "with_way_out": cycles.iter().filter(|c| c.heads_with_room > 0).count(),
                    "road_heads": cycles.iter().map(|c| c.road_heads).sum::<u32>(),
                    "heads_with_way_out": cycles.iter().map(|c| c.heads_with_room).sum::<u32>(),
                })
            );
            next += every_minutes;
        }
        if now >= next_report {
            waits.report(core, now, now - start);
            flow.report_day(core, now);
            trips.report(core);
            crossings.report(core);
            next_report += MINUTES_PER_DAY;
        }
        if now >= end {
            break;
        }
        waits.trace_follow(core, frame);
        frame += 1;
        core.step_frame(FRAME_DT_S);
        ring_day.after_frame(core);
        trips.after_frame(core);
        crossings.after_frame(core);
    }
    ring_day.report(core);
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The tail rule (`TRAFFIC-50`): a lane's head keeps clear of a long body ahead whose tail still
//! lies back across the lane end.
//!
//! A body is in one lane bucket, its centre's. Once the truck of a combination has crossed a lane
//! end, up to 20 m of trailer lie over the lanes behind it and are in no bucket there. The head of
//! such a lane therefore looks across its lane end: at the first body of the lane it enters next,
//! or, when that is an empty connector, of the connector's one exit lane. Only a body longer than a
//! truck counts, so the rule changes nothing between the other classes (`TRAFFIC-51` would widen
//! it). Everything here runs behind [`TailRule`], which is off while no combination lives.

use super::occupancy::{LONG_HALF_M, LaneBody};
use crate::config::{IDM_B, IDM_S_MIN};
use crate::simulation::economy::agents::LaneEntry;
use crate::simulation::network::lanes::LaneSystem;

/// The gate of the tail rule: the lanes to look across while a combination lives
/// (`AgentSystem::combinations`), nothing otherwise. One pointer, tested once per lane entry.
#[derive(Clone, Copy)]
pub(in crate::simulation::economy::agents::tick) struct TailRule<'a>(Option<&'a LaneSystem>);

/// A long body ahead across a lane end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::simulation::economy::agents::tick) struct Tail {
    /// The lane whose bucket holds the body.
    pub lane: usize,
    /// How far past the lane end the looking body's own lane point may go before its front is
    /// [`IDM_S_MIN`] short of the tail, in metres: below zero while it must stop short of its lane
    /// end by that much.
    pub room: f32,
}

impl<'a> TailRule<'a> {
    /// The rule in a city without a combination: every look answers "nothing there".
    pub(in crate::simulation::economy::agents::tick) const OFF: TailRule<'static> = TailRule(None);

    /// The rule for a tick with `combinations` of them alive.
    #[inline(always)]
    pub(in crate::simulation::economy::agents::tick) fn new(
        combinations: usize,
        lanes: &'a LaneSystem,
    ) -> Self {
        TailRule((combinations > 0).then_some(lanes))
    }

    /// Whether the rule looks at all.
    #[inline(always)]
    pub(in crate::simulation::economy::agents::tick) fn is_on(self) -> bool {
        self.0.is_some()
    }

    /// Whether `body` may enter `lane` as far as a tail over it goes, the entry slot being clear.
    #[inline(always)]
    pub(super) fn lets_in(
        self,
        lane: usize,
        body: LaneBody,
        lane_buckets: &[Vec<LaneEntry>],
    ) -> bool {
        !self.is_on()
            || self
                .on_way(lane, body, lane_buckets)
                .is_none_or(|tail| tail.room >= 0.0)
    }

    /// The tail on the way of `body` through `next`, the lane it enters at the end of its own
    /// ([`tail_on_way`]). O(1).
    pub(in crate::simulation::economy::agents::tick) fn on_way(
        self,
        next: usize,
        body: LaneBody,
        lane_buckets: &[Vec<LaneEntry>],
    ) -> Option<Tail> {
        tail_on_way(self.0?, next, body, lane_buckets)
    }

    /// The nearest tail across the end of lane `from` for `body`, its head, bound for lane `next`:
    /// on its way over `next` ([`tail_on_way`]), or still over the end of `from` itself while its
    /// truck is on another connector out of `from`. A tail on another connector that has cleared
    /// the lane end is beside the way, not on it. O(connectors out of `from`), no allocation.
    pub(in crate::simulation::economy::agents::tick) fn ahead(
        self,
        from: usize,
        next: Option<usize>,
        body: LaneBody,
        lane_buckets: &[Vec<LaneEntry>],
    ) -> Option<Tail> {
        let lanes = self.0?;
        let mut nearest = next.and_then(|next| tail_on_way(lanes, next, body, lane_buckets));
        let lane = lanes.lanes.get(from)?;
        if lane.edge_id == usize::MAX {
            return nearest;
        }
        for &beside in lane.next_lanes.iter() {
            if Some(beside) == next || lanes.lanes[beside].edge_id != usize::MAX {
                continue;
            }
            if let Some(tail) = first_body(beside, lane_buckets)
                .and_then(|lead| tail_of(lead, beside, 0.0, body))
                .filter(|tail| {
                    tail.room < 0.0 && nearest.is_none_or(|other| tail.room < other.room)
                })
            {
                nearest = Some(tail);
            }
        }
        nearest
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    // The looks for a tail on this thread, for the test that a city without a combination makes none.
    static LOOKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The looks for a tail this thread has made so far; a test runs its ticks on one worker.
#[cfg(test)]
pub(in crate::simulation::economy::agents) fn tail_looks() -> u64 {
    LOOKS.with(std::cell::Cell::get)
}

// The body nearest the start of `lane`: its first entry that is no join hold's stop line. O(1)
// plus the stop lines before it.
#[inline(always)]
fn first_body(lane: usize, lane_buckets: &[Vec<LaneEntry>]) -> Option<LaneEntry> {
    lane_buckets
        .get(lane)?
        .iter()
        .find(|entry| entry.2 > 0.0)
        .copied()
}

// The tail of `lead`, in the bucket of `lane` that starts `start_m` past the looking body's lane
// end; `None` for a body no longer than a truck.
#[inline(always)]
fn tail_of(lead: LaneEntry, lane: usize, start_m: f32, body: LaneBody) -> Option<Tail> {
    let (centre, _, half) = lead;
    (half > LONG_HALF_M).then(|| Tail {
        lane,
        room: start_m + centre - half - body.front() - IDM_S_MIN,
    })
}

// The long body first on the way through `next`: in `next`, or, when that is an empty connector,
// in its one exit lane, the distances running along the way. Two lanes deep and no deeper: a tail
// reaching back over a whole road lane between two junctions is not seen. O(1), no allocation. Out
// of line: no city without a combination comes here.
#[cold]
#[inline(never)]
fn tail_on_way(
    lanes: &LaneSystem,
    next: usize,
    body: LaneBody,
    lane_buckets: &[Vec<LaneEntry>],
) -> Option<Tail> {
    #[cfg(any(test, feature = "test-support"))]
    LOOKS.with(|looks| looks.set(looks.get() + 1));
    if let Some(lead) = first_body(next, lane_buckets) {
        return tail_of(lead, next, 0.0, body);
    }
    let connector = lanes.lanes.get(next)?;
    if connector.edge_id != usize::MAX {
        return None;
    }
    let &exit = connector.next_lanes.first()?;
    tail_of(first_body(exit, lane_buckets)?, exit, connector.length, body)
}

/// The highest speed from which a vehicle comes to rest within `stop_m` at the comfortable braking
/// rate when it first drives one step of `delta` seconds at that speed: `v * delta + v^2 / 2b =
/// stop_m`. A head held to it never needs more than that rate and never oversteps its stop point,
/// whatever the step.
#[inline(always)]
pub(in crate::simulation::economy::agents::tick) fn stopping_speed(stop_m: f32, delta: f32) -> f32 {
    let stop_m = stop_m.max(0.0);
    let v = IDM_B * ((delta * delta + 2.0 * stop_m / IDM_B).sqrt() - delta);
    v.max(0.0)
}

#[cfg(test)]
mod tests {
    use super::super::occupancy::lane_body;
    use super::*;
    use crate::simulation::economy::agents::{MODE_CAR, VEHICLE_FREIGHT_COMBINATION};
    use crate::simulation::network::lanes::{Lane, LaneSuccessors};

    // Road lane 0, connectors 1 (12 m, onto lane 2) and 3 (10 m, onto lane 4) out of it.
    fn lanes() -> LaneSystem {
        let mut lanes = LaneSystem::new();
        for (edge_id, length, next) in [
            (0usize, 100.0, vec![1, 3]),
            (usize::MAX, 12.0, vec![2]),
            (1, 100.0, vec![]),
            (usize::MAX, 10.0, vec![4]),
            (2, 100.0, vec![]),
        ] {
            lanes.lanes.push(Lane {
                edge_id,
                length,
                next_lanes: LaneSuccessors::from(next),
                ..Default::default()
            });
        }
        lanes
    }

    // The entry of a combination whose truck's point is at `d`.
    fn combination(d: f32) -> LaneEntry {
        let body = lane_body(MODE_CAR, VEHICLE_FREIGHT_COMBINATION);
        (body.centre(d), 7, body.half)
    }

    #[test]
    fn a_tail_is_seen_two_lanes_deep_and_over_the_lane_end_beside_the_way() {
        let system = lanes();
        let rule = TailRule::new(1, &system);
        let car = LaneBody::CAR;
        let ahead = |buckets: &[Vec<LaneEntry>]| rule.ahead(0, Some(1), car, buckets);
        let mut buckets = vec![Vec::new(); 5];
        assert_eq!(ahead(&buckets), None);
        // On the connector: 20 m of tail behind the point, the car's front and the gap.
        buckets[1].push(combination(5.0));
        let tail = ahead(&buckets).expect("tail on the connector");
        assert_eq!(tail.lane, 1);
        assert!((tail.room - (5.0 - 20.0 - 2.25 - 0.1)).abs() < 1e-4, "{tail:?}");
        assert!(!rule.lets_in(1, car, &buckets));
        // In the exit lane, the connector's length further on; a stop line before it is no body.
        buckets[1].clear();
        buckets[2].extend([(0.0, 3, 0.0), combination(9.0)]);
        let tail = ahead(&buckets).expect("tail in the exit lane");
        assert_eq!(tail.lane, 2);
        assert!((tail.room - (12.0 + 9.0 - 20.0 - 2.35)).abs() < 1e-4, "{tail:?}");
        assert!(!rule.lets_in(1, car, &buckets));
        assert_eq!(TailRule::OFF.ahead(0, Some(1), car, &buckets), None);
        assert!(TailRule::OFF.lets_in(1, car, &buckets));
        // A truck there is no long body.
        buckets[2] = vec![(4.0, 3, LONG_HALF_M)];
        assert_eq!(ahead(&buckets), None);
        // Beside the way: only while it lies over the lane end.
        buckets[2].clear();
        buckets[3].push(combination(4.0));
        let tail = ahead(&buckets).expect("tail over the lane end");
        assert_eq!(tail.lane, 3);
        assert!(rule.lets_in(1, car, &buckets), "its own connector is free");
        buckets[3] = vec![combination(23.0)];
        assert_eq!(ahead(&buckets), None);
    }

    #[test]
    fn a_stopping_speed_is_kept_by_comfortable_braking_at_every_step() {
        for delta in [0.016, 0.1, 0.25, 1.0] {
            let mut left = 40.0;
            let mut v = stopping_speed(left, delta);
            for _ in 0..10_000 {
                left -= v * delta;
                assert!(left >= -1e-4, "step {delta}: {left} m");
                let next = stopping_speed(left, delta);
                assert!(v - next <= IDM_B * delta + 1e-3, "step {delta}: {v} to {next}");
                v = next;
            }
        }
    }
}

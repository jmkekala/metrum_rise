// SPDX-License-Identifier: GPL-3.0-or-later

//! Which street a depot's sweeper takes next (`TRAFFIC-61`): the one served longest ago of those it
//! can sweep and still be home by morning. A street is one direction of a road between two
//! junctions, known by where its kerb lane is, as ids move when roads are rebuilt.

use std::collections::BTreeMap;

use godot::prelude::Vector2;

use super::{SimCore, TRIES};
use crate::simulation::economy::agents::{SWEEPER_SPEED_MS, VEHICLE_SWEEPER, service_trip};
use crate::simulation::network::lanes::{Lane, LaneType};

/// The sweepers are out between these hours, when nobody works on the construction sites either
/// (`NIGHT_FROM` and `NIGHT_TO` of `building_sites/draw.rs`): cars cannot pass one.
const SWEEP_FROM_H: u32 = 21;
const SWEEP_TO_H: u32 = 6;
/// A sweeper goes to buildings this far from its depot.
const REACH_M: f32 = 700.0;
/// Its way home is planned to end this long before the night does: it waits at junctions, and a
/// kerb and the yard take time.
const SPARE_MIN: u32 = 60;
/// A street not served for this long counts as never served.
const FORGET_MIN: u32 = 7 * 1_440;

// A street's name while its road stays: where the middle of its kerb lane is, to the metre.
fn street_key(lane: &Lane) -> u64 {
    let middle = lane.geometry[lane.geometry.len() / 2];
    let (x, z) = (middle.x.round() as i32, middle.z.round() as i32);
    (u64::from(x as u32) << 32) | u64::from(z as u32)
}

// The minutes left of the night at `minute` of the day, none by day.
fn night_left(minute: u32) -> Option<u32> {
    let left = (SWEEP_TO_H * 60 + 1_440 - minute) % 1_440;
    (left > 0 && left <= (SWEEP_TO_H + 24 - SWEEP_FROM_H) * 60).then_some(left)
}

impl SimCore {
    // The outermost car lane of road `edge` in one direction. O(lanes of the road).
    fn kerb_lane(&self, edge: usize, forward: bool) -> Option<&Lane> {
        let system = &self.transit_network.lane_system;
        (system.edge_lanes.get(&edge)?.iter().map(|&id| &system.lanes[id]))
            .filter(|l| l.lane_type == LaneType::Vehicle && l.is_fwd == forward && l.geometry.len() > 1)
            .max_by_key(|l| if l.lane_idx < 0 { -1 - i32::from(l.lane_idx) } else { i32::from(l.lane_idx) })
    }

    // The lane at building `b`'s own kerb.
    fn own_kerb_lane(&self, b: usize) -> Option<&Lane> {
        let entrance = self.allocator.entrances.get(b)?;
        self.kerb_lane(entrance.edge_idx, entrance.side == -1)
    }

    /// Minutes since a sweeper last served the street at building `b`'s own kerb, `u32::MAX` for
    /// never, as after `FORGET_MIN` (`CIV-10`). 0 on a gravel road, which draws no street dirt
    /// (`road_asphalt.gdshader`), and without a kerb lane, where no sweeper is ever sent. O(lanes of
    /// the road), no allocation.
    pub(in crate::nodes::sim::core) fn street_unswept_min(&self, b: usize) -> u32 {
        match self.own_kerb_lane(b) {
            Some(lane) if !self.region_graph.edge(lane.edge_id).lies_level() => {
                let served = self.rounds.served.get(&street_key(lane));
                served.map_or(u32::MAX, |&since| self.minutes().saturating_sub(since))
            }
            _ => 0,
        }
    }

    /// The building a sweeper of the depot `base` goes to from the kerb of building `from`: of the
    /// streets with a building within `REACH_M` of the depot the one served longest ago, then the
    /// nearest, and there the building farthest along it, if it is home from there before the night
    /// ends. None by day, and with none such among the first [`TRIES`]. O(n log n) in the buildings
    /// within reach, and two route plans a try.
    pub(super) fn pick_street(&self, base: usize, from: usize) -> Option<usize> {
        let left = night_left(u32::from(self.time.minute_of_day))?.checked_sub(SPARE_MIN)?;
        let left_m = (f64::from(left) * self.time.seconds_per_minute()) as f32 * SWEEPER_SPEED_MS;
        let entrances = &self.allocator.entrances;
        let (home, at) = (entrances.get(base)?.curb_pos, entrances.get(from)?.curb_pos);
        let reach = Vector2::splat(REACH_M);
        // The farthest building of each street, as how far along the street it is.
        let mut streets: BTreeMap<u64, (f32, usize)> = BTreeMap::new();
        for b in self.buildings_in(home - reach, home + reach) {
            let (Some(lane), Some(e)) = (self.own_kerb_lane(b), entrances.get(b)) else { continue };
            let back = e.curb_pos.distance_to(home);
            // No way is shorter than the straight one.
            if b == base || b == from || back > REACH_M || e.curb_pos.distance_to(at) + back > left_m {
                continue;
            }
            let along = if lane.is_fwd { e.entrance_s_m } else { -e.entrance_s_m };
            let farthest = streets.entry(street_key(lane)).or_insert((along, b));
            if along > farthest.0 {
                *farthest = (along, b);
            }
        }
        let mut order: Vec<_> = (streets.into_iter())
            .map(|(street, (_, b))| {
                let served = self.rounds.served.get(&street).copied().unwrap_or(0);
                (served, entrances[b].curb_pos.distance_to(at), street, b)
            })
            .collect();
        order.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        let vehicle = (VEHICLE_SWEEPER, service_trip(self.allocator.building_handles.handle(base)));
        let way_m = |from, to| {
            let (allocator, network) = (&self.allocator, &self.transit_network);
            self.agents.freight_way_m(vehicle, from, to, allocator, network, &self.region_graph)
        };
        let in_time = |b| Some(way_m(from, b)? + way_m(b, base)? <= left_m);
        order.into_iter().take(TRIES).map(|(.., b)| b).find(|&b| in_time(b) == Some(true))
    }

    /// Counts the street at building `b`'s kerb as served at minute `now`, whether a road leads
    /// there or not, so that the next try takes another.
    pub(super) fn serve_street_of(&mut self, b: usize, now: u32) {
        if let Some(street) = self.own_kerb_lane(b).map(street_key) {
            self.rounds.served.insert(street, now);
        }
    }

    /// Counts the streets of agent `i`'s route as served at minute `now`. O(route x roads at a
    /// junction).
    pub(super) fn serve_route(&mut self, i: usize, now: u32) {
        let (graph, lanes) = (&self.region_graph, &self.transit_network.lane_system.lanes);
        let ends = [self.agents.planned_attach_lane_id[i], self.agents.planned_detach_lane_id[i]];
        let ends = (ends.iter().filter_map(|&id| lanes.get(id as usize))).map(|l| (l.edge_id, l.is_fwd));
        let between = self.agents.current_path[i].windows(2).filter_map(|pair| {
            let edge = graph.get_edge_between_nodes(pair[0], pair[1])?;
            Some((edge, graph.edge(edge).start_node == pair[0]))
        });
        let streets: Vec<u64> = (ends.chain(between))
            .filter_map(|(edge, forward)| self.kerb_lane(edge, forward).map(street_key))
            .collect();
        self.rounds.served.extend(streets.into_iter().map(|street| (street, now)));
    }

    /// Forgets the streets served longer ago than `FORGET_MIN`, those of roads that are gone among
    /// them. O(streets served).
    pub(in crate::nodes::sim::core) fn forget_streets(&mut self) {
        let now = self.minutes();
        self.rounds.served.retain(|_, since| now.saturating_sub(*since) < FORGET_MIN);
    }
}

#[cfg(test)]
mod tests {
    use super::night_left;

    #[test]
    fn the_night_runs_from_nine_to_six() {
        assert_eq!([1_259, 1_260, 0, 359, 360, 720].map(night_left), [
            None, Some(540), Some(360), Some(1), None, None,
        ]);
    }
}

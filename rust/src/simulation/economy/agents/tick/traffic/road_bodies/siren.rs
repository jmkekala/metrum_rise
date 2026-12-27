// SPDX-License-Identifier: GPL-3.0-or-later

//! Emergency corridors. Look only in the station intervals ahead of a
//! siren. A sparse list retains lateral motion while the siren moves on.

use super::{RoadBodies, Span};
use crate::config::{CAR_BODY_LENGTH_M, LANE_WIDTH};
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::economy::agents::{AgentSystem, MODE_CAR, TRANSIT_NETWORK};
use crate::simulation::network::lanes::{LaneSystem, LaneType};
use godot::prelude::Vector2;

const REACH: f32 = 80.;

#[derive(Clone, Copy)]
struct Response {
    render: u64,
    lane: usize,
    offset: f32,
    target: f32,
    oncoming: bool,
}

#[derive(Default)]
pub(super) struct Sirens {
    rows: Vec<Response>,
    approaches: Vec<usize>,
    corridors: Vec<usize>,
}

impl Sirens {
    pub(super) fn approaching(&self, lane: usize) -> bool {
        self.approaches.binary_search(&lane).is_ok()
    }

    pub(super) fn corridor(&self, lane: usize) -> bool {
        self.corridors.binary_search(&lane).is_ok()
    }

    pub(super) fn idle(&self) -> bool {
        self.rows.is_empty()
    }

    fn response(&self, render: u64, lane: usize) -> Option<&Response> {
        let i = self.rows.binary_search_by_key(&render, |r| r.render).ok()?;
        self.rows.get(i).filter(|r| r.lane == lane)
    }

    pub(super) fn offset(&self, render: u64, lane: usize) -> f32 {
        self.response(render, lane).map_or(0., |r| r.offset)
    }

    pub(super) fn update(&mut self, agents: &AgentSystem, ls: &LaneSystem, spans: &[Span], dt: f32) {
        self.approaches.clear();
        self.corridors.clear();
        for row in &mut self.rows {
            row.target = 0.;
        }
        let old = self.rows.len();
        // In the oncoming lane too: a siren that overtakes there still has the cars it passes ahead.
        for s in spans.iter().filter(|s| {
            s.body.siren && (s.along > 0. || s.along < -0.5) && s.side.abs() <= LANE_WIDTH * 0.5
        }) {
            let from = &ls.lanes[s.lane];
            let Some(ids) = ls.edge_lanes.get(&from.edge_id) else { continue };
            for &id in ids {
                let lane = &ls.lanes[id];
                if lane.lane_type != LaneType::Vehicle {
                    continue;
                }
                let opposing = (lane.is_fwd == from.is_fwd) != (s.along > 0.);
                let origin = if id == s.lane { s.d } else {
                    let p = s.body.pos;
                    BuildingAllocator::project_point_to_polyline_s(&lane.geometry, Vector2::new(p.x, p.z))
                };
                let (lo, hi) = if opposing {
                    (origin - REACH, origin + s.half)
                } else {
                    (origin - s.half, origin + REACH)
                };
                if !opposing && hi >= lane.length {
                    self.approaches.push(id);
                }
                self.corridors.push(id);
                let bucket = &agents.lane_buckets[id];
                let first = bucket.partition_point(|&(d, _, _)| d < lo);
                for &(d, i, half) in &bucket[first..] {
                    if d > hi {
                        break;
                    }
                    if agents.current_lane_id[i] != id || agents.transit[i] != TRANSIT_NETWORK
                        || agents.transit_mode[i] != MODE_CAR || agents.lane_change_from_lane_id[i] != u32::MAX
                    {
                        continue;
                    }
                    // Stay inside this lane even beside a parked vehicle or
                    // a neighbour also pulling over. Allow wider freight bodies.
                    let width = if half > CAR_BODY_LENGTH_M * 0.5 { 1.35 } else { 1.1 };
                    let room = (LANE_WIDTH * 0.5 - width - 0.1).max(0.);
                    let target = if opposing { room * 0.5 } else { room };
                    let render = agents.render_id[i];
                    match self.rows[..old].binary_search_by_key(&render, |r| r.render) {
                        Ok(index) => {
                            let row = &mut self.rows[index];
                            if target > row.target {
                                row.target = target;
                                row.oncoming = opposing;
                                row.lane = id;
                            }
                        }
                        Err(_) => self.rows.push(Response {
                            render, lane: id, offset: 0., target, oncoming: opposing,
                        }),
                    }
                }
            }
        }
        self.approaches.sort_unstable();
        self.corridors.sort_unstable();
        if self.rows.len() > old {
            // Several sirens can cover the same car. The stronger response wins.
            self.rows.sort_unstable_by(|a, b| a.render.cmp(&b.render)
                .then_with(|| b.target.total_cmp(&a.target)));
            self.rows.dedup_by_key(|r| r.render);
        }
        let step = (dt * 0.5).max(0.);
        self.rows.retain_mut(|r| {
            r.offset += (r.target - r.offset).clamp(-step, step);
            r.offset > 0. || r.target > 0.
        });
    }
}

impl RoadBodies {
    /// The limit of a car that passes a body or gives way to a siren.
    pub(crate) fn siren_speed(&self, render: u64, lane: usize, limit: f32) -> f32 {
        let limit = self.passing(lane, render).map_or(limit, |p| limit.min(p.pace));
        self.sirens.response(render, lane).map_or(limit, |r| {
            if r.target == 0. { limit } else if r.oncoming { limit * 0.75 } else { (limit * 0.4).min(4.) }
        })
    }

    pub(crate) fn siren_behind(&self, lane: usize) -> bool {
        self.sirens.approaching(lane)
    }
}

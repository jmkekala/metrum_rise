// SPDX-License-Identifier: GPL-3.0-or-later

//! How a service vehicle gets past the player's standing one (`docs/traffic.md` "Service vehicles"):
//! it waits a moment, backs off when it stands too close, and steers round through the lane beside
//! once that is free. O(vehicles) a frame; the lanes are read only while the player stands before one.

use super::*;
use crate::config::LANE_WIDTH;
use crate::simulation::economy::agents::tick::{OnLane, patience_at};

/// Left behind the player's vehicle, enough to steer out from.
pub(super) const PLAYER_ROOM_M: f32 = 4.5;
/// The driver tries to get past after this long.
const PATIENCE_S: f32 = 3.0;
/// And with less room than that after this long.
const TIGHT_AFTER_S: f32 = 9.0;
const BACK_MS: f32 = 0.9;
/// Metres driven while it moves a lane across, and at the sharpest.
const STEER_M: f32 = 10.0;
const SHARPEST_M: f32 = 6.0;
/// Until its nose is past the other's tail, and beside it.
const NOSE_MS: f32 = 2.0;
const PASS_MS: f32 = 4.5;
const CLEAR_M: f32 = 1.2;
/// The player's vehicle counts as standing up to here, and as driving off from here.
const STANDS_MS: f32 = 0.5;
const DRIVES_MS: f32 = 1.0;
/// Somebody waiting is this near, and has this much free street to miss.
const CLOSE_M: f32 = 8.0;
const FREE_M: f32 = 15.0;

/// On its way round the player's vehicle.
pub(super) struct Pass {
    borrowed: usize,
    // Metres to the right of its lane at the most, and the share of them it is out.
    shift: f32,
    out: f32,
    steer: f32,
    returning: bool,
    // The stretch of the borrowed lane it needs.
    pub(super) needs: (usize, f32, f32),
}

impl Pass {
    pub(super) fn offset(&self) -> f32 {
        self.shift * self.out * self.out * (3.0 - 2.0 * self.out)
    }

    // Metres to the right for each metre ahead.
    pub(super) fn slope(&self) -> f32 {
        let way = if self.returning { -1.0 } else { 1.0 };
        way * self.shift * 6.0 * self.out * (1.0 - self.out) / self.steer
    }

    /// Moves it across by `drove` metres of driving; `false` once it is back in its lane.
    pub(super) fn steer(&mut self, drove: f32) -> bool {
        let part = drove / self.steer;
        self.out = (self.out + if self.returning { -part } else { part }).clamp(0.0, 1.0);
        self.out > 0.0 || !self.returning
    }
}

// The stretch of `target` beside `from..to` of `lane`.
fn stretch(lane: &Lane, target: &Lane, from: f32, to: f32) -> Option<(f32, f32)> {
    let at = |d: f32| Some(super::beside(target, flat(sample_lane_pose(lane, d.clamp(0.0, lane.length))?.0)).0);
    let (a, b) = (at(from)?, at(to)?);
    Some((a.min(b), a.max(b)))
}

impl SimCore {
    /// The player's vehicle on the lane before `v`, near enough to matter.
    pub(super) fn player_before(&self, v: &ServiceVehicle, id: usize, d: f32) -> Option<OnLane> {
        let half = TRADES[v.duty as usize].half_length;
        let near = self.agents.player_body().is_some_and(|body| flat(body.pos).distance_to(flat(v.at)) < 45.0);
        near.then(|| self.agents.player_on_lane(id, &self.transit_network))
            .flatten()
            .filter(|p| p.d + p.half + CLEAR_M > d - half)
    }

    /// One frame of getting past the player's vehicle `player` from `d` in lane `id`: how fast it may
    /// go at most and the free metres before it, `None` for those of its own lane.
    pub(super) fn pass_player(
        &self,
        v: &mut ServiceVehicle,
        id: usize,
        d: &mut f32,
        player: Option<OnLane>,
        dt: f32,
    ) -> (f32, Option<f32>) {
        let trade = &TRADES[v.duty as usize];
        let half = trade.half_length;
        let lanes = &self.transit_network.lane_system.lanes;
        let Some(pass) = &mut v.pass else {
            let waits = player.filter(|p| {
                p.speed.abs() < STANDS_MS && v.speed < 0.3 && p.d - p.half - *d - half < CLOSE_M
            });
            let Some(p) = waits else {
                v.waited_s = 0.0;
                return (f32::MAX, None);
            };
            v.waited_s += dt;
            if v.waited_s > PATIENCE_S {
                let gap = p.d - p.half - *d - half;
                if gap < PLAYER_ROOM_M - 0.3 && v.waited_s < TIGHT_AFTER_S {
                    self.back_off(v, id, d, dt);
                } else {
                    v.pass = self.plan_pass(v, id, *d, p);
                    if v.pass.is_some() {
                        v.stop = None;
                        v.bins.clear();
                        v.bins_load = 0;
                    }
                }
            }
            return (f32::MAX, None);
        };
        let nose = *d + half;
        let mut finish = nose + pass.steer;
        let mut most = f32::MAX;
        let mut free = None;
        pass.returning = true;
        if let Some(p) = player {
            let behind = nose + 0.3 < p.d - p.half;
            if p.speed > DRIVES_MS {
                // It is not let past: back in behind.
                pass.returning = behind;
                if !behind {
                    most = (p.speed - 5.0).max(0.5);
                }
            } else {
                pass.returning = false;
                most = if behind { NOSE_MS } else { PASS_MS };
                finish = p.d + p.half + CLEAR_M + 2.0 * half + pass.steer;
                // Whoever stands in its way there too is waited for.
                let clear = (p.side - pass.shift).abs() > p.width + trade.half_width + 0.1;
                if clear {
                    free = Some(self.agents.road_gap_past_player(id, *d, half, v.id, &self.transit_network));
                }
            }
        }
        if let Some((from, to)) = stretch(&lanes[id], &lanes[pass.borrowed], *d - half, finish) {
            pass.needs = (pass.borrowed, from, to);
        }
        (most, free)
    }

    // Backwards for room to steer out, as far as nobody stands behind.
    fn back_off(&self, v: &ServiceVehicle, id: usize, d: &mut f32, dt: f32) {
        let trade = &TRADES[v.duty as usize];
        let tail = *d - trade.half_length;
        let clear = self.agents.lane_stretch_is_free(
            id, tail - trade.rear_room - 2.0, tail - 0.1, &[v.id, u32::MAX], &self.transit_network,
        );
        if tail > 1.0 && clear {
            *d -= BACK_MS * dt;
        }
    }

    // The way round through a lane beside its own that is free for as long as it takes.
    fn plan_pass(&self, v: &ServiceVehicle, id: usize, d: f32, p: OnLane) -> Option<Pass> {
        let trade = &TRADES[v.duty as usize];
        let half = trade.half_length;
        let system = &self.transit_network.lane_system;
        let lane = &system.lanes[id];
        if lane.edge_id == usize::MAX {
            return None;
        }
        let edge = self.region_graph.edge(lane.edge_id);
        let gap = p.d - p.half - d - half;
        let steer = (gap * 2.2).clamp(SHARPEST_M, STEER_M);
        let finish = p.d + p.half + CLEAR_M + 2.0 * half + steer;
        let gate = v.gate.is_some_and(|(at, leave)| at == id && leave < finish);
        // One that has waited long may use the street up to the junction.
        let end = if v.waited_s < TIGHT_AFTER_S { lane.length - lane.solid_zone_m } else { lane.length - 1.0 };
        if finish > end || gate {
            return None;
        }
        let others = [v.id, u32::MAX];
        // Its own lane ahead of the player's vehicle, where it comes back.
        if !self.agents.lane_stretch_is_free(id, p.d + p.half, finish, &others, &self.transit_network) {
            return None;
        }
        let seconds = (finish - d) / PASS_MS + 3.0;
        (system.edge_lanes.get(&lane.edge_id)?.iter().copied())
            .filter_map(|other| {
                let target = &system.lanes[other];
                let opposed = target.is_fwd != lane.is_fwd;
                let apart = f32::from(target.lane_idx) - f32::from(lane.lane_idx);
                if !is_road_lane(target) || apart.abs() != 1.0 || (opposed && edge.median.is_some()) {
                    return None;
                }
                let shift = apart * if lane.is_fwd { LANE_WIDTH } else { -LANE_WIDTH };
                if (p.side - shift).abs() < p.width + trade.half_width + 0.3 {
                    return None;
                }
                let (from, to) = stretch(lane, target, d - half, finish)?;
                // Whoever comes along it meanwhile.
                let reach = from - edge.speed_limit * seconds;
                (self.agents.lane_stretch_is_free(other, reach, to, &others, &self.transit_network))
                    .then_some((opposed, Pass {
                        borrowed: other, shift, out: 0.0, steer, returning: false, needs: (other, from, to),
                    }))
            })
            .min_by_key(|(opposed, pass)| (*opposed, pass.borrowed))
            .map(|(_, pass)| pass)
    }

    /// The driver whom the player's standing vehicle holds up though the street before it is free:
    /// where, for how many seconds, and whether in one of the city's own vehicles. O(bodies).
    pub(crate) fn driver_held_up(&self) -> Option<(Vector3, f32, bool)> {
        let network = &self.transit_network;
        if let Some((at, waited)) = self.agents.driver_held_by(u32::MAX, network) {
            return Some((at, waited, false));
        }
        self.services.vehicles.iter().find_map(|v| {
            let Place::Lane { lane, .. } = v.place else { return None };
            if v.waited_s <= 0.0 || v.pass.is_some() {
                return None;
            }
            let p = self.agents.player_on_lane(lane, network)?;
            let waited = patience_at(&network.lane_system.lanes[lane], p.d + p.half, v.waited_s);
            (waited > 0.0 && self.agents.road_gap_ahead(lane, p.d, p.half, u32::MAX, network) > FREE_M)
                .then_some((v.at, waited, true))
        })
    }
}

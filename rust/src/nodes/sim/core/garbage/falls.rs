// SPDX-License-Identifier: GPL-3.0-or-later

//! A pushed bin and the ground for it and its spill.

use super::{BinKind, SimCore, StandingBin, Vector2, Vector3, mix};
use crate::nodes::simulation_node::vegetation_api::yard_hedges;
use crate::simulation::buildings::bin_fill::Fall;
use crate::simulation::buildings::bins::{clear_segment, corners, is_apart};
use crate::simulation::network::roadbed::BandKind;

const LIMIT: f32 = 5.0;

fn flat(p: Vector3) -> Vector2 {
    Vector2::new(p.x, p.z)
}

fn front(yaw: f32) -> Vector2 {
    Vector2::new(yaw.sin(), yaw.cos())
}

fn size(kind: BinKind) -> Vector2 {
    if kind.is_big() { Vector2::new(1.38, 1.18) } else { Vector2::new(0.60, 1.08) }
}

impl BinKind {
    pub(crate) fn tips(self, push: Vector2) -> bool {
        let threshold = if self.is_big() { 8.0 } else { 4.0 };
        self != Self::Shed && push.is_finite() && push.length_squared() >= threshold * threshold
    }
}

struct Ground<'a> {
    core: &'a SimCore,
    walls: Vec<&'a [Vector2]>,
    hedges: Vec<(Vector2, Vector2)>,
}

impl<'a> Ground<'a> {
    // One local query per impact or uncached spill, shared by every candidate.
    fn new(core: &'a SimCore, at: Vector2) -> Self {
        let reach = Vector2::splat(super::super::service_fleet::LAND_M + 10.0);
        let walls = core.buildings_in(at - reach, at + reach).into_iter()
            .filter_map(|i| core.allocator.building_sites.get(i))
            .flat_map(|site| site.yard_walls()).collect();
        let hedges = yard_hedges(core, at - Vector2::splat(16.0), 32.0);
        Self { core, walls, hedges }
    }

    fn clear(&self, at: Vector2, quad: &[Vector2; 4]) -> bool {
        self.walls.iter().all(|wall| is_apart(quad, wall))
            && self.hedges.iter().all(|&(a, b)| clear_segment(quad, a, b, 0.4))
            && quad.iter().chain([&at]).all(|p| {
                self.core.watermap.visible_depth_world(p.x, p.y) <= 0.0
                    && !self.core.lot_fences.clearance.covers_point(*p)
            })
    }

    fn off_road(&self, quad: &[Vector2; 4]) -> bool {
        let low = quad.iter().copied().reduce(Vector2::coord_min).unwrap();
        let high = quad.iter().copied().reduce(Vector2::coord_max).unwrap();
        let bounds = [low.x, low.y, high.x, high.y].map(f64::from);
        !self.core.transit_network.roadbed.any_top_triangle_in_bounds(bounds, |tri, kind| {
            if kind != BandKind::Carriageway
                || tri.iter().all(|v| v.x < bounds[0] - 0.12)
                || tri.iter().all(|v| v.z < bounds[1] - 0.12)
                || tri.iter().all(|v| v.x > bounds[2] + 0.12)
                || tri.iter().all(|v| v.z > bounds[3] + 0.12)
            {
                return false;
            }
            !is_apart(quad, &tri.map(|v| Vector2::new(v.x as f32, v.z as f32)))
        })
    }

    fn rest(&self, home: StandingBin, from: Vector2, push: Vector2) -> Option<(Vector2, f32)> {
        let origin = flat(home.at);
        let mut fallback = None;
        let heading = push.x.atan2(push.y);
        // Prefer the push, then either side, with the original place last.
        for distance in [1.7, 1.1, 2.4, 0.6, 3.2, 4.0, 4.95, 0.0] {
            for turn in [0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6, -6, 7, -7, 8] {
                let yaw = heading + turn as f32 * std::f32::consts::FRAC_PI_8;
                let dir = front(yaw);
                let at = if distance == 0.0 { origin } else { from + dir * distance };
                if at.distance_squared_to(origin) > LIMIT * LIMIT {
                    continue;
                }
                let quad = corners(at, dir, size(home.kind));
                if !self.off_road(&quad) {
                    continue;
                }
                if self.clear(at, &quad) {
                    return Some((at, yaw));
                }
                if distance == 0.0 {
                    fallback.get_or_insert((at, yaw));
                }
            }
        }
        fallback
    }

    fn piece(&self, rows: &mut Vec<f32>, at: Vector2, yaw: f32, kind: usize) -> bool {
        // Indices follow the renderer's models, sacks first.
        let width = [0.60, 0.60, 0.45, 0.28, 0.65, 0.12, 0.27, 0.14, 0.32, 0.32,
            0.32, 0.14, 0.14, 0.60, 0.36, 0.65][kind];
        // Keep the large pieces apart and leave space around the sacks.
        if rows.as_chunks::<5>().0.iter().any(|p| {
            let other = if p[4] < 5.0 { 0.6 } else { 0.13 };
            at.distance_to(Vector2::new(p[0], p[2])) < (width + other) * 0.45
        }) || !self.clear(at, &corners(at, front(yaw), Vector2::splat(width))) {
            return false;
        }
        rows.extend([at.x, self.core.get_world_surface_height_internal(at), at.y, yaw, kind as f32]);
        true
    }
}

impl SimCore {
    // Only the two visible helpers carry bins, at most two each.
    pub(crate) fn hold_bin(&mut self, key: i64, place: usize, held: bool) {
        let hands = &mut self.garbage.in_hand;
        if held {
            hands.push((key, place));
        } else {
            hands.retain(|&id| id != (key, place));
        }
    }

    /// The player's velocity component along the inward contact normal.
    pub(crate) fn push_bin(&mut self, key: i64, place: usize, push: Vector2) -> Option<Fall> {
        let kind = self.garbage.plans.get(&key)?.bins.get(place)?.kind;
        if !kind.tips(push) {
            return None;
        }
        self.tip_bin(key, place, push.try_normalized()?)
    }

    /// Knock down a loose bin, or slide it on without restarting its wait.
    pub(crate) fn tip_bin(&mut self, key: i64, place: usize, dir: Vector2) -> Option<Fall> {
        let i = self.building_of(key)?;
        if self.sheds(key) != 0
            || self.garbage.in_hand.contains(&(key, place))
            || !self.garbage_is_planned(i)
        {
            return None;
        }
        let home = *self.garbage.plans.get(&key)?.bins.get(place)?;
        self.keep_standing_bins(key);
        let bin = self.filled_bin(key, place)?;
        let from = bin.fall.map_or(flat(home.at), |f| Vector2::new(f.at[0], f.at[2]));
        let ground = Ground::new(self, flat(home.at));
        let (at, yaw) = ground.rest(home, from, dir)?;
        let fraction = bin.litres / bin.kind.litres();
        let fall = Fall {
            since: bin.fall.map_or(self.minutes(), |f| f.since),
            at: [at.x, self.get_world_surface_height_internal(at), at.y],
            yaw,
            fraction: bin.fall.map_or(fraction, |f| f.fraction),
        };
        let pieces = ground.scatter(key, place, home, Some(fall));
        self.garbage.stores.get_mut(&key)?.bins[place].fall = Some(fall);
        self.garbage.litter.insert((key, place), pieces);
        if bin.fall.is_none() {
            if fall.spilled() {
                self.services.sought.remove(&key);
            } else {
                self.garbage.waiting.push((key, place));
            }
        }
        Some(fall)
    }

    pub(crate) fn right_empty_bins(&mut self, eye: Vector3) -> bool {
        let today = self.time.day_index;
        let mut changed = false;
        let stores = &mut self.garbage.stores;
        self.garbage.waiting.retain(|&(key, k)| {
            let Some(bin) = stores.get_mut(&key).and_then(|store| store.bins.get_mut(k)) else {
                return false;
            };
            let Some(f) = bin.fall.filter(|f| !f.spilled()) else { return false };
            if f.since / 1440 >= today || eye.distance_to(Vector3::from_array(f.at)) <= 245.0 {
                return true;
            }
            bin.fall = None;
            self.garbage.litter.remove(&(key, k));
            changed = true;
            false
        });
        changed
    }

    pub(crate) fn bin_litter(&mut self, key: i64, place: usize) -> &[f32] {
        let Some(bin) = self.filled_bin(key, place) else { return &[] };
        let fall = bin.fall;
        if !bin.spilled() && !(fall.is_none() && bin.sacks() == 3 && mix(key as u64).is_multiple_of(4)) {
            return &[];
        }
        let id = (key, place);
        if !self.garbage.litter.contains_key(&id) {
            let plan = &self.garbage.plans[&key];
            let home = plan.bins[if self.sheds(key) == 1 { 0 } else { place }];
            let ground = Ground::new(self, flat(home.at));
            let pieces = ground.scatter(key, place, home, fall);
            self.garbage.litter.insert(id, pieces);
        }
        &self.garbage.litter[&id]
    }
}

impl Ground<'_> {
    fn scatter(&self, key: i64, place: usize, home: StandingBin, fall: Option<Fall>) -> Vec<f32> {
        let seed = mix(key as u64 ^ mix(place as u64));
        let mut rows = Vec::with_capacity(if fall.is_some() { 27 * 5 } else { 10 });
        let Some(fall) = fall else {
            let dir = front(home.yaw);
            let side = Vector2::new(dir.y, -dir.x);
            let shed = home.kind == BinKind::Shed;
            let at = flat(home.at) + dir * if shed { 3.65 } else { 1.35 };
            let at = at + side * if shed { 1.35 } else { 0.0 };
            if seed & 1 == 0 {
                self.piece(&mut rows, at, home.yaw + 0.5, 14);
            } else {
                self.piece(&mut rows, at, home.yaw, 8);
                self.piece(&mut rows, at + side * 0.27, home.yaw + 1.1, 9);
            }
            return rows;
        };
        if !fall.spilled() {
            return rows;
        }
        let mouth = Vector2::new(fall.at[0], fall.at[2]) + front(fall.yaw) * (size(home.kind).y * 0.5);
        let count = 5 + (20.0 * fall.fraction.min(1.0)) as usize;
        let sacks = usize::from(fall.fraction >= 0.5) + usize::from(fall.fraction >= 1.0);
        let types = if home.kind == BinKind::SmallBrown { 3 } else { 11 };
        for n in 0..count + sacks {
            let hash = mix(seed ^ n as u64);
            let kind = if n < sacks { [4, 0][n] } else { 5 + hash as usize % types };
            for attempt in 0..8 {
                let bits = mix(hash ^ attempt);
                let unit = |shift: u32| ((bits >> shift) & 65535) as f32 / 65535.0;
                let angle = fall.yaw + (unit(0) - 0.5) * 1.9;
                let at = mouth + front(angle) * (1.0 + unit(16) * 2.0);
                if self.piece(&mut rows, at, unit(32) * std::f32::consts::TAU, kind) {
                    break;
                }
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roadward_push_turns_clear_and_food_waste_has_no_glass_or_cans() {
        use crate::nodes::sim::core::street_scene::{add_street, blank_world_of};
        let mut core = blank_world_of(1024.0, |_| {});
        add_street(&mut core, &[Vector2::UP * 60.0, Vector2::DOWN * 60.0]).unwrap();
        core.precompute_road_mesh_data();
        let home = StandingBin {
            kind: BinKind::SmallBrown,
            at: Vector3::new(4.5, 0.0, 0.0),
            yaw: 0.0,
        };
        let ground = Ground::new(&core, flat(home.at));
        let towards = Vector2::LEFT;
        let direct = flat(home.at) + towards * 1.7;
        assert!(!ground.off_road(&corners(direct, towards, size(home.kind))));
        let (at, yaw) = ground.rest(home, flat(home.at), towards).unwrap();
        assert!(ground.off_road(&corners(at, front(yaw), size(home.kind))));
        let mut f = Fall { at: [at.x, 0.0, at.y], yaw, fraction: 0.09, since: 0 };
        assert!(ground.scatter(1, 0, home, Some(f)).is_empty());
        f.fraction = 0.5;
        let pieces = ground.scatter(1, 0, home, Some(f));
        assert_eq!(pieces[4], 4.0);
        assert!(pieces[5..].chunks_exact(5).all(|p| (5.0..=7.0).contains(&p[4])));
    }

    #[test]
    fn only_a_hard_push_tips_a_loose_bin() {
        for kind in [BinKind::SmallGreen, BinKind::SmallBrown, BinKind::BigGreen] {
            assert!(!kind.tips(Vector2::RIGHT));
            assert_eq!(kind.tips(Vector2::RIGHT * 6.0), !kind.is_big());
            assert!(kind.tips(Vector2::RIGHT * 8.0));
        }
        assert!(!BinKind::Shed.tips(Vector2::RIGHT * 50.0));
    }
}

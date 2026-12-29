// SPDX-License-Identifier: GPL-3.0-or-later

//! What stands about on a site: rectangles put into the free part of the plot, the biggest first, each
//! where it would like to be. What finds no room is left out. Runs once per model, on the worker.

use super::slice::{CELL, Raster};
use crate::simulation::buildings::allocator::LotRect;
use glam::{Mat4, Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

/// Half the opening in the fence towards the street.
pub(super) const GATE_M: f32 = 3.2;
/// The fence stands this far inside the plot's edge.
const FENCE_IN_M: f32 = 0.4;
/// The way from the gate to the house stays free: half its width, and how far in.
const LANE_M: Vec2 = Vec2::new(2.6, 7.0);
const PANEL_M: f32 = 3.5;
/// A building over this height gets a crane.
const CRANE_OVER_M: f32 = 14.0;
/// The sides of its footing, the best first; the model's own is the first.
pub(super) const CRANE_BASES_M: [f32; 2] = [5.0, 2.5];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Thing {
    Crane,
    Hut,
    HutOnHut,
    /// Digs beside its heap.
    Digger,
    /// Only stands there: no room to dig.
    IdleDigger,
    Van,
    Car(u8),
    Toilet,
    Skip,
    Bricks,
    Blocks,
    Timber,
    Mixer,
    Rebar,
    Lamp,
}

#[derive(Clone, Copy)]
pub(super) struct Placed {
    pub thing: Thing,
    /// In the plot's frame: the street towards +Z.
    pub pose: Mat4,
    /// The ground it takes: middle and half size.
    pub room: [Vec2; 2],
}

pub(super) struct Plan {
    pub things: Vec<Placed>,
    /// A fence panel each, stretched to fit.
    pub fence: Vec<Mat4>,
    /// The sides of the fence, a middle and a half size each.
    pub fence_lines: [[Vec2; 2]; 5],
    /// The longest free lane, end to end, for whoever walks there.
    pub walk: Option<[Vec2; 2]>,
    /// Who stands inside the gate.
    pub gate: Option<Vec2>,
    /// Who stands by the digger, and the yaw towards it.
    pub helper: Option<(Vec2, f32)>,
}

struct Free<'a> {
    raster: &'a Raster,
    free: Vec<bool>,
    // The plot's middle: wishes are told from there, x to the right and y away from the street.
    middle: Vec2,
}

struct Spot {
    x: i32,
    z: i32,
    cells: [i32; 2],
    at: Vec2,
    cost: f32,
}

impl Free<'_> {
    // How many cells of each rectangle from the origin are free, one row and column larger than the grid.
    fn sums(&self) -> Vec<u32> {
        let (nx, nz) = (self.raster.grid.nx as usize, self.raster.grid.nz as usize);
        let mut sums = vec![0; (nx + 1) * (nz + 1)];
        for z in 0..nz {
            let mut row = 0;
            for x in 0..nx {
                row += u32::from(self.free[z * nx + x]);
                sums[(z + 1) * (nx + 1) + x + 1] = sums[z * (nx + 1) + x + 1] + row;
            }
        }
        sums
    }

    // The free place of `size` metres that `wish` likes best (the least). O(cells).
    fn fit(&self, sums: &[u32], size: Vec2, wish: &dyn Fn(Vec2) -> f32) -> Option<Spot> {
        let (nx, nz) = (self.raster.grid.nx, self.raster.grid.nz);
        let cells = (size / CELL).ceil().as_ivec2();
        let sum = |x: i32, z: i32| sums[(z * (nx + 1) + x) as usize];
        let mut best: Option<Spot> = None;
        for z in 0..=nz - cells.y {
            for x in 0..=nx - cells.x {
                let (r, b) = (x + cells.x, z + cells.y);
                if sum(r, b) + sum(x, z) != sum(x, b) + sum(r, z) + (cells.x * cells.y) as u32 {
                    continue;
                }
                let at = self.raster.point(x, z) + cells.as_vec2() * CELL * 0.5;
                let from = at - self.middle;
                let cost = wish(Vec2::new(from.x, -from.y));
                if best.as_ref().is_none_or(|b| cost < b.cost) {
                    best = Some(Spot { x, z, cells: cells.to_array(), at, cost });
                }
            }
        }
        best
    }

    fn take(&mut self, spot: &Spot) {
        for z in spot.z..spot.z + spot.cells[1] {
            for x in spot.x..spot.x + spot.cells[0] {
                self.free[(z * self.raster.grid.nx + x) as usize] = false;
            }
        }
    }

    // Puts `thing` of `size` where `wish` likes it best, turned by one of `turns` quarter turns and
    // `extra`, its origin `off` from the rectangle's middle.
    #[allow(clippy::too_many_arguments)]
    fn put(
        &mut self,
        things: &mut Vec<Placed>,
        thing: Thing,
        size: [f32; 2],
        turns: &[u8],
        off: Vec2,
        scale: f32,
        extra: f32,
        wish: &dyn Fn(Vec2) -> f32,
    ) -> bool {
        let sums = self.sums();
        let mut best: Option<(Spot, u8)> = None;
        for &turn in turns {
            let [w, d] = size;
            let size = if turn % 2 == 0 { Vec2::new(w, d) } else { Vec2::new(d, w) };
            if let Some(spot) = self.fit(&sums, size, wish)
                && best.as_ref().is_none_or(|(b, _)| spot.cost < b.cost)
            {
                best = Some((spot, turn));
            }
        }
        let Some((spot, turn)) = best else { return false };
        self.take(&spot);
        let quarter = Mat4::from_rotation_y(f32::from(turn) * FRAC_PI_2);
        let origin = Vec3::new(spot.at.x, 0.0, spot.at.y)
            + quarter.transform_vector3(Vec3::new(off.x, 0.0, -off.y) * scale);
        let pose = Mat4::from_translation(origin)
            * quarter
            * Mat4::from_rotation_y(extra)
            * Mat4::from_scale(Vec3::splat(scale));
        let half = Vec2::new(spot.cells[0] as f32, spot.cells[1] as f32) * CELL * 0.5;
        things.push(Placed { thing, pose, room: [spot.at, half] });
        true
    }
}

/// The plan of `lot` round a building that takes the cells `body` and is `top` high.
pub(super) fn plan(raster: &Raster, body: &[bool], lot: LotRect, top: f32) -> Plan {
    let middle = Vec2::from(lot.centre());
    let [w, d] = lot.size();
    let near_house = raster.morph(body.to_vec(), 7, true);
    let mut free: Vec<bool> = near_house.iter().map(|&v| !v).collect();
    for z in 0..raster.grid.nz {
        for x in 0..raster.grid.nx {
            let p = raster.point(x, z) + Vec2::splat(CELL * 0.5) - middle;
            let inside = p.x.abs() < w * 0.5 - 0.9 && p.y.abs() < d * 0.5 - 0.9;
            let lane = p.x.abs() < LANE_M.x && p.y > d * 0.5 - LANE_M.y;
            free[(z * raster.grid.nx + x) as usize] &= inside && !lane;
        }
    }
    let room = free.iter().filter(|&&v| v).count() as f32 * CELL * CELL;
    let mut ground = Free { raster, free, middle };
    let mut things = Vec::new();
    let t = &mut things;
    let none = Vec2::ZERO;
    let tall = top > CRANE_OVER_M;
    if tall {
        // On a tight plot the mast stands in a small footing instead of its cross.
        let _ = CRANE_BASES_M.iter().any(|&base| {
            ground.put(t, Thing::Crane, [base; 2], &[0], none, 1.0, 0.0, &|p| p.x.abs() * 0.4 + p.y)
        });
    }
    let huts = 1 + usize::from(room > 500.0) + usize::from(room > 1500.0);
    for hut in 0..huts {
        let thing = if tall || huts > 1 && hut == 0 { Thing::HutOnHut } else { Thing::Hut };
        ground.put(t, thing, [6.3, 4.2], &[1, 0, 2, 3], Vec2::new(0.0, 0.8), 1.0, 0.0,
            &|p| -p.x * 0.6 + (p.y + d * 0.25).abs());
    }
    let sizes: &[f32] = if room > 260.0 { &[1.0, 0.6] } else { &[0.6] };
    let digs = sizes.iter().any(|&s| {
        ground.put(t, Thing::Digger, [9.0 * s, 9.4 * s], &[0, 1, 2, 3], Vec2::new(-2.6, 1.9), s, 0.0,
            &|p| -p.x * 0.5 - p.y.abs() * 0.1)
    });
    if !digs {
        ground.put(t, Thing::IdleDigger, [2.2, 4.2], &[0, 1], none, 0.6, 0.0, &|p| -p.x - p.y);
    }
    ground.put(t, Thing::Van, [2.4, 6.2], &[0, 1], none, 1.0, PI, &|p| p.y + (p.x - 5.0).abs() * 0.6);
    for car in 0..(room / 220.0).min(5.0) as u8 {
        ground.put(t, Thing::Car(car), [2.3, 4.8], &[0, 1], none, 1.0, PI * f32::from(car % 2),
            &|p| p.y + (p.x - 8.0).abs() * 0.6);
    }
    ground.put(t, Thing::Toilet, [1.5, 1.5], &[1, 0], none, 1.0, 0.0, &|p| -p.x * 0.6 + (p.y + d * 0.1).abs());
    ground.put(t, Thing::Skip, [2.4, 4.6], &[0, 1], none, 1.0, 0.0, &|p| p.x * 0.3 + (p.y + d * 0.2).abs());
    for k in 0..1 + (room / 400.0).min(3.0) as usize {
        let k = k as f32;
        let away = move |p: Vec2| (p.x.abs() - w * 0.12 * (k + 1.0)).abs() + (p.y + d * (0.28 - 0.2 * k)).abs();
        for (thing, size) in [
            (Thing::Bricks, [1.4, 1.6]),
            (Thing::Blocks, [1.4, 1.6]),
            (Thing::Timber, [1.6, 4.6]),
            (Thing::Mixer, [1.6, 1.8]),
            (Thing::Rebar, [1.2, 6.4]),
        ] {
            ground.put(t, thing, size, &[0, 1], none, 1.0, 0.06 * (k + 1.0), &away);
        }
    }
    for k in 0..1 + usize::from(room > 700.0) {
        let k = k as f32;
        ground.put(t, Thing::Lamp, [2.0, 2.4], &[0], none, 1.0, 0.0,
            &|p| (p.x.abs() - w * 0.35).abs() + (p.y + d * (0.15 - 0.3 * k)).abs());
    }
    let digger = things.iter().find(|thing| thing.thing == Thing::Digger).map(|thing| thing.room[0]);
    let helper = digger.and_then(|digger| {
        let sums = ground.sums();
        let from = Vec2::new(digger.x, -digger.y) - Vec2::new(middle.x, -middle.y);
        let spot = ground.fit(&sums, Vec2::ONE, &|p| p.distance(from))?;
        ground.take(&spot);
        let to = digger - spot.at;
        Some((spot.at, to.x.atan2(to.y)))
    });
    let is_clear = |p: Vec2| raster.at(p).is_some_and(|i| !near_house[i]);
    let gate = [4.2, 3.2, 2.2, 1.4].into_iter()
        .map(|depth| middle + Vec2::new(-2.1, d * 0.5 - depth))
        .find(|&p| is_clear(p));
    let sums = ground.sums();
    let walk = [14.0_f32, 10.0, 7.0, 5.5].into_iter().find_map(|length| {
        [Vec2::X, Vec2::Y].into_iter().find_map(|along| {
            let across = Vec2::new(along.y, along.x);
            let spot = ground.fit(&sums, along * length + across * 1.4, &|p| p.y + 0.15 * p.x.abs())?;
            let half = along * (length - 0.2) * 0.5;
            Some([spot.at - half, spot.at + half])
        })
    });
    let sides = sides(middle, Vec2::new(w, d) * 0.5 - Vec2::splat(FENCE_IN_M));
    Plan {
        things,
        fence: fence(&sides),
        fence_lines: sides.map(|[a, b]| [(a + b) * 0.5, (b - a).abs() * 0.5 + Vec2::splat(0.05)]),
        walk,
        gate,
        helper,
    }
}

// The edge `half` from `middle`, with the gate in the middle of the street side.
fn sides(middle: Vec2, half: Vec2) -> [[Vec2; 2]; 5] {
    let corner = |x: f32, z: f32| Vec2::new(half.x * x, half.y * z);
    let gate = GATE_M.min(half.x - 0.5);
    [
        [corner(-1.0, 1.0), Vec2::new(-gate, half.y)],
        [Vec2::new(gate, half.y), corner(1.0, 1.0)],
        [corner(1.0, 1.0), corner(1.0, -1.0)],
        [corner(1.0, -1.0), corner(-1.0, -1.0)],
        [corner(-1.0, -1.0), corner(-1.0, 1.0)],
    ].map(|side| side.map(|p| middle + p))
}

// Panels along `sides`.
fn fence(sides: &[[Vec2; 2]; 5]) -> Vec<Mat4> {
    let mut panels = Vec::new();
    for &[a, b] in sides {
        let length = a.distance(b);
        let count = (length / PANEL_M).round().max(1.0);
        let step = (b - a) / count;
        for i in 0..count as usize {
            let at = a + step * (i as f32 + 0.5);
            panels.push(
                Mat4::from_translation(Vec3::new(at.x, 0.0, at.y))
                    * Mat4::from_rotation_y(-step.y.atan2(step.x))
                    * Mat4::from_scale(Vec3::new(length / count / PANEL_M, 1.0, 1.0)),
            );
        }
    }
    panels
}

/// Nothing planned may overlap the building, another thing, the gate's lane or the fence.
#[cfg(test)]
pub(super) fn check(raster: &Raster, body: &[bool], lot: LotRect, plan: &Plan) {
    let middle = Vec2::from(lot.centre());
    let half = Vec2::from(lot.size()) * 0.5;
    for (i, a) in plan.things.iter().enumerate() {
        let [at, size] = a.room;
        assert!(((at - middle).abs() + size).cmple(half - Vec2::splat(FENCE_IN_M)).all(), "{:?} inside the fence", a.thing);
        let lane = Vec2::new(middle.x, middle.y + half.y - LANE_M.y * 0.5);
        let apart = (at - lane).abs() - size - Vec2::new(LANE_M.x, LANE_M.y * 0.5);
        assert!(apart.max_element() > -CELL, "{:?} off the gate's lane", a.thing);
        for b in &plan.things[i + 1..] {
            let apart = (at - b.room[0]).abs() - size - b.room[1];
            assert!(apart.max_element() > -0.01, "{:?} and {:?} apart", a.thing, b.thing);
        }
        let steps = (size / CELL).as_ivec2();
        for z in -steps.y..=steps.y {
            for x in -steps.x..=steps.x {
                let p = at + Vec2::new(x as f32, z as f32) * CELL * 0.99;
                assert!(raster.at(p).is_none_or(|c| !body[c]), "{:?} off the building", a.thing);
            }
        }
    }
}

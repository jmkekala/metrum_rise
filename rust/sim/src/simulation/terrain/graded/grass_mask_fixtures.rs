// SPDX-License-Identifier: GPL-3.0-or-later

//! A port of the grass blades' surface mask and of the rule their roots stand by, for the tests:
//! `grass_graded_mask.gdshader`, `grass_mask.gdshaderinc` and the taps in `grass.gdshader`, with
//! the rule before the clearance (`RENDER-108`) beside it. Change the shaders and this together.

use super::mask_fixtures::{Frame, PavingMask, Slot, mask_sdf, mix, paving_mask};

/// The mask's texel, metres (`grass.gd`: 1024 over a 512 m patch).
const TEXEL_M: f32 = 0.5;
const CLEAR_M: f32 = 0.75;
const FAR_M: f32 = 0.95;
const SOFT_SCALE: f32 = 0.1;
const SOFT_MOST_M: f32 = 0.30;
const SOFT_LEAST_M: f32 = 0.01;
// How far out a root stands from a hard edge, and from the flecks' reach on a soft one, metres.
const ROOT_HARD_M: f32 = 0.075;
const ROOT_SOFT_M: f32 = 0.03;
const FLECK_SHARE: f32 = 0.55;
// The four root taps' offset on each axis, metres, and the four beside exposed rock.
const GUARD_M: f32 = 0.4;
const ROCK_GUARD_M: f32 = 1.32;

// A texel: how open the ground is, before and now, and the clearance.
#[derive(Clone, Copy, Default)]
struct Texel {
    before: f32,
    open: f32,
    clearance: f32,
}

/// The mask over a rectangle of the world, one texel every half metre.
pub(crate) struct GrassMask {
    // The first texel's number on each axis; its centre lies half a texel further.
    first: [i32; 2],
    columns: usize,
    texels: Vec<Texel>,
}

/// Whether a blade may root at a point: by the four guard taps alone, as before, and now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Root {
    pub(crate) before: bool,
    pub(crate) now: bool,
}

impl GrassMask {
    /// The mask over the world rectangle `[x0, z0, x1, z1]`; `slot_at` gives the packed tile that
    /// holds a point and the point in the tile's frame.
    pub(crate) fn over<'a>(
        [x0, z0, x1, z1]: [f64; 4],
        frame: Frame,
        slot_at: impl Fn([f64; 2]) -> (&'a Slot, [f32; 2]),
    ) -> Self {
        let number = |v: f64| (v / f64::from(TEXEL_M)).floor() as i32;
        let first = [number(x0), number(z0)];
        let [columns, rows] = [number(x1) - first[0] + 1, number(z1) - first[1] + 1];
        let texels = (0..rows)
            .flat_map(|j| (0..columns).map(move |i| [first[0] + i, first[1] + j]))
            .map(|at| {
                let (slot, p) = slot_at(at.map(|n| (f64::from(n) + 0.5) * f64::from(TEXEL_M)));
                texel(frame, slot, p)
            })
            .collect();
        Self { first, columns: columns as usize, texels }
    }

    // The mask at a point, filtered as the GPU filters it.
    fn read(&self, [x, z]: [f64; 2]) -> Texel {
        let place = |v: f64, first: i32| {
            let v = v / f64::from(TEXEL_M) - 0.5 - f64::from(first);
            (v.floor() as usize, (v - v.floor()) as f32)
        };
        let ((i, fx), (j, fz)) = (place(x, self.first[0]), place(z, self.first[1]));
        let at = |i: usize, j: usize| self.texels[j * self.columns + i];
        let t = [at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)];
        let of = |part: fn(&Texel) -> f32| {
            let [a, b, c, d] = t.each_ref().map(part);
            mix(mix(a, b, fx), mix(c, d, fx), fz)
        };
        Texel { before: of(|t| t.before), open: of(|t| t.open), clearance: of(|t| t.clearance) }
    }

    /// Whether a root may stand at the world point `p`, on ground with exposed `rock` or not.
    pub(crate) fn root(&self, p: [f64; 2], rock: bool) -> Root {
        let (mut before, mut open) = (f32::INFINITY, f32::INFINITY);
        for guard in [GUARD_M, ROCK_GUARD_M].into_iter().take(1 + usize::from(rock)) {
            for [x, z] in [[1.0, 1.0], [-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0]] {
                let guard = f64::from(guard);
                let tap = self.read([p[0] + x * guard, p[1] + z * guard]);
                before = before.min(tap.before);
                open = open.min(tap.open);
            }
        }
        let here = self.read(p);
        let mut soft = ((here.open - 1.0) / SOFT_SCALE).clamp(0.0, SOFT_MOST_M);
        if soft <= SOFT_LEAST_M {
            soft = 0.0;
        }
        let least = if soft > 0.0 {
            ROOT_SOFT_M - FLECK_SHARE * soft * ragged(p.map(|v| v as f32))
        } else {
            ROOT_HARD_M
        };
        Root { before: before > 0.99, now: open > 0.99 && here.clearance > least }
    }
}

// `grass_graded_mask.gdshader`'s fragment on flat ground without a wall or a ditch.
fn texel(frame: Frame, slot: &Slot, p: [f32; 2]) -> Texel {
    let mask = |p: [f32; 2]| paving_mask(frame, slot, p, true);
    let named = |mask: &PavingMask| mask.edge_m.abs() < 1e29;
    let clear = |mask: &PavingMask| (-mask.edge_m).clamp(-CLEAR_M, CLEAR_M);
    let sdf = mask_sdf(frame, slot, p);
    let paving = mask(p);
    let on = |open: bool| f32::from(u8::from(sdf >= 0.0 && open));
    let beside_yard = named(&paving);
    let mut clearance = clear(&paving);
    let mut spare = 0.0;
    if beside_yard {
        let (mut over, mut soft) = (0.0_f32, paving.soft_m);
        let even = paving.slope != [0.0; 2];
        let far = !even && paving.edge_m.abs() >= FAR_M;
        for k in (0..9).filter(|&k| k != 4 && !far) {
            let way = [k % 3 - 1, k / 3 - 1].map(|n| n as f32 * TEXEL_M);
            if even {
                let rise = paving.slope[0] * way[0] + paving.slope[1] * way[1];
                let [half_way, next] =
                    [0.5, 1.0].map(|t| (t * rise - paving.edge_m).clamp(-CLEAR_M, CLEAR_M));
                over = over.max(0.5 * (clearance + next) - half_way);
                continue;
            }
            let [half_way, next] = [0.5, 1.0].map(|t| mask([p[0] + t * way[0], p[1] + t * way[1]]));
            over = over.max(0.5 * (clearance + clear(&next)) - clear(&half_way));
            for at in [half_way, next].iter().filter(|at| named(at)) {
                soft = soft.min(at.soft_m);
            }
        }
        clearance -= 2.0 * over;
        spare = SOFT_SCALE * soft;
    }
    Texel {
        before: on(paving.class == 0),
        open: half(on(paving.class == 0 || beside_yard) * (1.0 + spare)),
        clearance: half(clearance.clamp(-CLEAR_M, CLEAR_M)),
    }
}

// The value a half float holds near 1, where the fringe's width is stored, and finer below.
fn half(v: f32) -> f32 {
    (v * 1024.0).round() / 1024.0
}

// `road_surface_finnish.gdshaderinc`'s `fr_hash` and `fr_noise2`.
fn hash(x: f32) -> f32 {
    let fract = |v: f32| v - v.floor();
    let mut p = fract(x * 0.1031);
    p *= p + 33.33;
    fract(p * (p + p))
}

fn noise(p: [f32; 2]) -> f32 {
    let i = p.map(f32::floor);
    let u = [0, 1].map(|axis| {
        let f = p[axis] - i[axis];
        f * f * (3.0 - 2.0 * f)
    });
    let at = i[0] * 57.0 + i[1] * 113.0;
    let (h00, h10) = (hash(at), hash(i[0] * 57.0 + 57.0 + i[1] * 113.0));
    let (h01, h11) = (hash(at + 113.0), hash(i[0] * 57.0 + 57.0 + i[1] * 113.0 + 113.0));
    mix(mix(h00, h10, u[0]), mix(h01, h11, u[0]), u[1])
}

/// `yard_edge.gdshaderinc`'s `yard_ragged` from near: how far in the flecks have come at a world
/// point, fringe widths.
pub(crate) fn ragged(p: [f32; 2]) -> f32 {
    let wrapped = p.map(|v| v.rem_euclid(256.0));
    let on = |p: [f32; 2], scale: f32, add: f32| noise(p.map(|v| v * scale + add));
    on(p, 1.7, 5.0) * 0.35 + on(wrapped, 7.0, 11.0) * 0.35 + on(wrapped, 23.0, 3.0) * 0.30
}

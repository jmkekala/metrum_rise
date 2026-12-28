// SPDX-License-Identifier: GPL-3.0-or-later

//! The seeded block generator (`docs/parcels.md` section 13, item 3). Test support.
//!
//! A port of the research prototype's generator: the same stream of draws gives the same
//! blocks, so a generated case here is the case of the same seed and number there. Shapes:
//! convex, star-shaped, wedge and rectangular blocks up to 300 m with inserted collinear and
//! near-collinear vertices, edges of 1 to 50 mm and cut corners; larger convex, star and
//! rectangular blocks up to 800 m; ring sectors and wavy streets sampled every 0.5 to 4 m. A
//! case goes on with a third of its parcels built and one edit ([`pick_built`],
//! [`edit_block`]).
//!
//! Deterministic on every platform: the stream is splitmix64, and the floating-point steps use
//! only addition, subtraction, multiplication, division, square root and rounding. Sine and
//! cosine are computed here ([`sin_cos`]) and not taken from the platform's library, whose last
//! bit may differ between platforms.

use super::fixtures::RawBlock;
use super::geom::{is_simple, twice_area};
#[cfg(test)]
use super::geom::inside_land;
use super::hash::mix;
use super::types::{EdgeKind, Point};
#[cfg(test)]
use super::types::{BuiltParcel, Parcel};

/// A full turn in radians, the nearest 64-bit value.
// written out as the prototype's generator has it; the stream is pinned by a fingerprint test
#[allow(clippy::approx_constant)]
const TAU: f64 = 6.283_185_307_179_586;

/// The generator's stream of draws: splitmix64.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// The stream of one case of a seeded run: the prototype's `mix(seed) ^ mix(case x c)`.
    pub fn for_case(seed: u64, case: u64) -> Rng {
        Rng(mix(seed) ^ mix(case.wrapping_mul(0x2545_F491_4F6C_DD1D)))
    }

    /// The next 64 bits.
    pub fn next(&mut self) -> u64 {
        // as the prototype has it: the state steps by the golden constant, and `mix` adds the
        // constant once more before it finalises
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix(self.0)
    }

    /// A number below `n` (0 for `n` of 0 or 1).
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    /// A number in `[0, 1)` with 53 random bits.
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A number in `[a, b)`.
    pub fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.unit()
    }
}

/// Sine and cosine of an angle of up to a few hundred radians, to about one unit in the last
/// place, by the four basic operations only.
///
/// The angle is reduced by whole quarter turns with a two-part value of pi / 2, then both
/// series are summed for the rest, which is at most pi / 4.
pub fn sin_cos(angle: f64) -> (f64, f64) {
    // pi / 2 in two parts: the first holds its leading 33 bits, so `k * PIO2_HEAD` is exact.
    // The digits are written out as the research prototype's generator has them; they are kept
    // whole so that the two sources can be compared by eye.
    #[allow(clippy::excessive_precision)]
    const PIO2_HEAD: f64 = 1.570_796_326_734_125_614_17;
    #[allow(clippy::excessive_precision)]
    const PIO2_TAIL: f64 = 6.077_100_506_506_192_249_32e-11;
    #[allow(clippy::approx_constant, clippy::excessive_precision)]
    const TWO_OVER_PI: f64 = 0.636_619_772_367_581_343_08;
    let k = (angle * TWO_OVER_PI).round();
    let r = (angle - k * PIO2_HEAD) - k * PIO2_TAIL;
    let r2 = r * r;
    // sin r = r (1 - r^2/3! + r^4/5! - ...), cos r = 1 - r^2/2! + r^4/4! - ..., from the
    // highest term down; for |r| <= pi / 4 the first term left out is under 1e-19
    let mut s = 0.0;
    let mut c = 0.0;
    let mut n = 19.0;
    while n >= 3.0 {
        s = (1.0 - s) * r2 / (n * (n - 1.0));
        c = (1.0 - c) * r2 / ((n - 1.0) * (n - 2.0));
        n -= 2.0;
    }
    let (sin_r, cos_r) = (r * (1.0 - s), 1.0 - c);
    match (k as i64).rem_euclid(4) {
        0 => (sin_r, cos_r),
        1 => (cos_r, -sin_r),
        2 => (-sin_r, -cos_r),
        _ => (-cos_r, sin_r),
    }
}

fn cos(a: f64) -> f64 {
    sin_cos(a).1
}

fn sin(a: f64) -> f64 {
    sin_cos(a).0
}

fn lattice(x: f64, y: f64) -> Point {
    [x.round() as i64, y.round() as i64]
}

fn gcd(dx: i64, dy: i64) -> i64 {
    let (mut x, mut y) = (dx.abs(), dy.abs());
    while y != 0 {
        let t = x % y;
        x = y;
        y = t;
    }
    x
}

/// One generated block, or `None` when the drawn polygon is not simple (the case is skipped).
///
/// Six cases in ten are the small shapes; one in ten each a large convex or star block, a
/// large rectangle, a ring sector and a wavy street. The two curve shapes are labelled by part
/// (each arc, end or back edge is one street side or no street); the others in random runs of
/// street, no street and curb return.
pub fn generated_block(r: &mut Rng) -> Option<RawBlock> {
    let pick = r.below(10);
    let shape = if pick < 6 { r.below(4) } else { pick - 2 };
    let mut pts: Vec<Point> = vec![];
    // curve shapes: the part each edge belongs to
    let mut parts: Vec<usize> = vec![];
    match shape {
        4 => {
            // large convex or star block
            let n = 4 + r.below(17) as usize;
            let (rx, ry) = (r.range(150_000.0, 400_000.0), r.range(150_000.0, 400_000.0));
            let star = r.below(2) == 0;
            let mut ang: Vec<f64> = (0..n).map(|_| r.range(0.0, TAU)).collect();
            ang.sort_by(f64::total_cmp);
            for a in ang {
                let k = if star { r.range(0.45, 1.0) } else { 1.0 };
                pts.push(lattice(
                    500_000.0 + rx * k * cos(a),
                    500_000.0 + ry * k * sin(a),
                ));
            }
        }
        5 => {
            let (w, h) = (r.range(300_000.0, 800_000.0), r.range(60_000.0, 400_000.0));
            let rot = r.range(0.0, TAU);
            let (rs, rc) = sin_cos(rot);
            for (x, y) in [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)] {
                let (x, y) = (x + r.range(-1500.0, 1500.0), y + r.range(-1500.0, 1500.0));
                pts.push(lattice(
                    900_000.0 + x * rc - y * rs,
                    900_000.0 + x * rs + y * rc,
                ));
            }
        }
        6 => {
            // ring sector: outer arc (counter-clockwise), end, inner arc back, end
            let ro = r.range(40_000.0, 400_000.0);
            let deep = r.range(25_000.0, 150_000.0).min(ro - 6_000.0);
            let ri = ro - deep;
            let arc = r.range(80_000.0, 600_000.0).min(ro * 5.8);
            let step = [500.0, 1000.0, 2000.0, 4000.0][r.below(4) as usize];
            let a0 = r.range(0.0, TAU);
            let span = arc / ro;
            let no = ((arc / step) as usize).max(2);
            let ni = ((span * ri / step) as usize).max(2);
            for i in 0..=no {
                let a = a0 + span * i as f64 / no as f64;
                pts.push(lattice(
                    1_000_000.0 + ro * cos(a),
                    1_000_000.0 + ro * sin(a),
                ));
                parts.push(if i < no { 0 } else { 1 });
            }
            for i in 0..=ni {
                let a = a0 + span * (ni - i) as f64 / ni as f64;
                pts.push(lattice(
                    1_000_000.0 + ri * cos(a),
                    1_000_000.0 + ri * sin(a),
                ));
                parts.push(if i < ni { 2 } else { 3 });
            }
        }
        7 => {
            // wavy street along x, finely sampled, then a straight back edge
            let len = r.range(150_000.0, 600_000.0);
            let step = r.range(1000.0, 3000.0);
            let (amp, wave) = (r.range(0.0, 25_000.0), r.range(80_000.0, 400_000.0));
            let deep = r.range(30_000.0, 120_000.0) + amp;
            let rot = r.range(0.0, TAU);
            let (rs, rc) = sin_cos(rot);
            let n = (len / step) as usize;
            let p = |x: f64, y: f64| {
                lattice(1_000_000.0 + x * rc - y * rs, 1_000_000.0 + x * rs + y * rc)
            };
            for i in 0..=n {
                let x = len * i as f64 / n as f64;
                pts.push(p(x, amp * sin(x / wave * TAU)));
                parts.push(if i < n { 0 } else { 1 });
            }
            pts.push(p(len, deep));
            parts.push(2);
            pts.push(p(0.0, deep));
            parts.push(3);
        }
        0 | 1 => {
            // angles sorted round a centre; radius steady (convex) or jumping (star, spiky)
            let n = 3 + r.below(if shape == 0 { 8 } else { 14 }) as usize;
            let (rx, ry) = (r.range(15_000.0, 150_000.0), r.range(15_000.0, 150_000.0));
            let mut ang: Vec<f64> = (0..n).map(|_| r.range(0.0, TAU)).collect();
            ang.sort_by(f64::total_cmp);
            for a in ang {
                let k = if shape == 0 { 1.0 } else { r.range(0.35, 1.0) };
                pts.push(lattice(
                    200_000.0 + rx * k * cos(a),
                    200_000.0 + ry * k * sin(a),
                ));
            }
        }
        2 => {
            // wedge: apex angle 20 to 60 degrees, two long sides, a short or stepped far end
            let apex = r.range(20.0, 60.0) * (std::f64::consts::PI / 180.0);
            let l = r.range(40_000.0, 220_000.0);
            let rot = r.range(0.0, TAU);
            let p = |d: f64, a: f64| {
                lattice(200_000.0 + d * cos(rot + a), 200_000.0 + d * sin(rot + a))
            };
            pts.push(p(0.0, 0.0));
            pts.push(p(l, 0.0));
            if r.below(2) == 0 {
                pts.push(p(l * r.range(0.8, 1.1), apex * 0.5));
            }
            pts.push(p(l * r.range(0.6, 1.0), apex));
        }
        _ => {
            // rectangle, any proportion from thin to square, rotated, corners nudged
            let (w, h) = (r.range(18_000.0, 200_000.0), r.range(18_000.0, 120_000.0));
            let rot = r.range(0.0, TAU);
            let (rs, rc) = sin_cos(rot);
            for (x, y) in [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)] {
                let (x, y) = (x + r.range(-1500.0, 1500.0), y + r.range(-1500.0, 1500.0));
                pts.push(lattice(
                    200_000.0 + x * rc - y * rs,
                    200_000.0 + x * rs + y * rc,
                ));
            }
        }
    }
    if !parts.is_empty() {
        // curve shapes: no repeated points (a rounded arc may repeat one), no inserted vertices
        let mut keep = vec![true; pts.len()];
        for i in 1..pts.len() {
            if pts[i] == pts[i - 1] {
                keep[i] = false;
            }
        }
        let mut it = keep.iter();
        pts.retain(|_| *it.next().unwrap_or(&true));
        let mut it = keep.iter();
        parts.retain(|_| *it.next().unwrap_or(&true));
        if pts.len() >= 2 && pts[0] == pts[pts.len() - 1] {
            pts.pop();
            parts.pop();
        }
    }
    pts.dedup();
    // inserted vertices
    let extra = if parts.is_empty() { r.below(6) } else { 0 };
    for _ in 0..extra {
        let n = pts.len();
        let i = r.below(n as u64) as usize;
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let q = match r.below(4) {
            0 => {
                // exactly collinear lattice point, if the edge has one
                let g = gcd(dx, dy);
                if g < 2 {
                    continue;
                }
                let k = 1 + r.below(g as u64 - 1) as i64;
                [a[0] + dx / g * k, a[1] + dy / g * k]
            }
            1 => {
                // near-collinear: on the edge, 1 or 2 mm off
                let t = r.range(0.1, 0.9);
                let o = 1 + r.below(2) as i64;
                let s = if r.below(2) == 0 { 1 } else { -1 };
                [
                    a[0] + (dx as f64 * t).round() as i64 + s * o * dy.signum(),
                    a[1] + (dy as f64 * t).round() as i64 - s * o * dx.signum(),
                ]
            }
            2 => {
                // very short edge next to a vertex
                let l = ((dx * dx + dy * dy) as f64).sqrt().max(1.0);
                let d = r.range(1.0, 50.0);
                [
                    a[0] + (dx as f64 * d / l).round() as i64,
                    a[1] + (dy as f64 * d / l).round() as i64,
                ]
            }
            _ => {
                // curb return: cut the corner at b with a short edge
                let l = ((dx * dx + dy * dy) as f64).sqrt().max(1.0);
                let d = r.range(1500.0, 5500.0).min(l * 0.4);
                [
                    b[0] - (dx as f64 * d / l).round() as i64,
                    b[1] - (dy as f64 * d / l).round() as i64,
                ]
            }
        };
        if q != a && q != b {
            pts.insert(i + 1, q);
        }
    }
    pts.dedup();
    if pts.len() >= 2 && pts[0] == pts[pts.len() - 1] {
        pts.pop();
    }
    if pts.len() < 3 || !is_simple(&pts) {
        return None;
    }
    if !parts.is_empty() {
        // one label per part: street three times in four (the first part, the long curve,
        // always)
        let street: Vec<bool> = (0..4).map(|i| i == 0 || r.below(4) != 0).collect();
        let kinds = parts
            .iter()
            .map(|&p| {
                if street[p] {
                    EdgeKind::Street
                } else {
                    EdgeKind::Land
                }
            })
            .collect();
        let labels = parts
            .iter()
            .map(|&p| if street[p] { p as i32 } else { -1 })
            .collect();
        return Some(RawBlock {
            outline: pts,
            kinds,
            labels,
        });
    }
    if twice_area(&pts) < 0 && r.below(2) == 0 {
        pts.reverse();
    }
    // labels: runs of street (a new side per run, sometimes split at random), no street, curb
    // return
    let n = pts.len();
    let mut kinds = vec![EdgeKind::Land; n];
    let mut side = vec![-1i32; n];
    let mode = r.below(10);
    let mut lab = 0i32;
    let long = |i: usize| {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        ((b[0] - a[0]).pow(2) + (b[1] - a[1]).pow(2)) as f64 > 8000.0 * 8000.0
    };
    let mut i = 0;
    while i < n {
        let run = 1 + r.below(4) as usize;
        let k = if mode == 0 {
            EdgeKind::Street
        } else {
            match r.below(10) {
                0..=6 => EdgeKind::Street,
                7 | 8 => EdgeKind::Land,
                _ => EdgeKind::CurbReturn,
            }
        };
        for j in i..(i + run).min(n) {
            // a curb return only on short edges; a long edge marked so becomes street
            let kk = if k == EdgeKind::CurbReturn && long(j) {
                EdgeKind::Street
            } else {
                k
            };
            kinds[j] = kk;
            if kk == EdgeKind::Street {
                side[j] = lab;
            }
        }
        if mode != 0 || r.below(3) == 0 {
            lab += 1;
        }
        i += run;
    }
    // a side must be one unbroken run: every greatest run of equal labels gets its own label
    let mut fresh = 0;
    let mut labels = vec![-1i32; n];
    for j in 0..n {
        if kinds[j] != EdgeKind::Street {
            continue;
        }
        if j > 0 && kinds[j - 1] == EdgeKind::Street && side[j - 1] == side[j] {
            labels[j] = labels[j - 1];
        } else {
            labels[j] = fresh;
            fresh += 1;
        }
    }
    if n > 1
        && kinds[0] == EdgeKind::Street
        && kinds[n - 1] == EdgeKind::Street
        && side[0] == side[n - 1]
        && labels[0] != labels[n - 1]
    {
        let (from, to) = (labels[n - 1], labels[0]);
        for v in labels.iter_mut() {
            if *v == from {
                *v = to;
            }
        }
    }
    // The prototype drew values here that only its dropped rules read (a facing for every pair
    // of sides, a quarter of the sides given up, a road class per side). The draws are made
    // and thrown away, so the stream stays in step and the built parcels and the edit of a
    // case are the prototype's.
    let mut sides: Vec<i32> = labels.iter().copied().filter(|&s| s >= 0).collect();
    sides.sort_unstable();
    sides.dedup();
    let count = sides.len() as u64;
    for _ in 0..count * count.saturating_sub(1) {
        r.below(2);
    }
    for _ in 0..count {
        r.below(4);
    }
    for _ in 0..count {
        r.below(7);
    }
    Some(RawBlock {
        outline: pts,
        kinds,
        labels,
    })
}

#[cfg(test)]
/// The built parcels of a generated case: a random third of a result's parcels, one draw per
/// parcel in output order.
pub fn pick_built(r: &mut Rng, parcels: &[Parcel]) -> Vec<BuiltParcel> {
    parcels
        .iter()
        .filter(|_| r.below(3) == 0)
        .map(|p| BuiltParcel {
            polygon: p.polygon.clone(),
        })
        .collect()
}

#[cfg(test)]
/// The edit of a generated case, one of three by a draw: a vertex moved by up to 2 m each way
/// (taken back if the outline is then not simple or turns the other way round); a street edge
/// turned into no street (the rest of its side beyond it becomes a side of its own); or
/// nothing.
pub fn edit_block(r: &mut Rng, block: &RawBlock) -> RawBlock {
    let mut g = block.clone();
    let n = g.outline.len();
    match r.below(3) {
        0 => {
            let vi = r.below(n as u64) as usize;
            let old = g.outline[vi];
            g.outline[vi] = [
                old[0] + r.below(4001) as i64 - 2000,
                old[1] + r.below(4001) as i64 - 2000,
            ];
            if !is_simple(&g.outline)
                || (twice_area(&g.outline) > 0) != (twice_area(&block.outline) > 0)
            {
                g.outline[vi] = old;
            }
        }
        1 => {
            let street: Vec<usize> = (0..n).filter(|&e| g.kinds[e] == EdgeKind::Street).collect();
            if !street.is_empty() {
                let e = street[r.below(street.len() as u64) as usize];
                let lab = g.labels[e];
                g.kinds[e] = EdgeKind::Land;
                g.labels[e] = -1;
                let fresh = g.labels.iter().copied().max().unwrap_or(-1) + 1;
                let mut j = (e + 1) % n;
                while g.labels[j] == lab && j != e {
                    g.labels[j] = fresh;
                    j = (j + 1) % n;
                }
            }
        }
        _ => {}
    }
    g
}

#[cfg(test)]
/// The built parcels that are still inside the land after an edit; the game would refuse an
/// edit that cuts into a built parcel, so the others are dropped.
pub fn built_still_inside(edited: &RawBlock, built: Vec<BuiltParcel>) -> Vec<BuiltParcel> {
    let mut ring = edited.outline.clone();
    if twice_area(&ring) < 0 {
        ring.reverse();
    }
    built
        .into_iter()
        .filter(|b| inside_land(&ring, &b.polygon))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::parcels::hash::Fnv1a;
    use std::fmt::Write;

    #[test]
    fn sine_and_cosine_are_right_to_the_last_places() {
        assert_eq!(sin_cos(0.0), (0.0, 1.0));
        let (s, c) = sin_cos(std::f64::consts::FRAC_PI_6);
        assert!((s - 0.5).abs() < 2e-16 && (c - 0.866_025_403_784_438_6).abs() < 2e-16);
        // against the platform's library, which is right to about one unit in the last place
        // (a tolerance, so its last bit does not matter), over the generator's range of angles
        let mut a = -1.0;
        while a < 60.0 {
            let (s, c) = sin_cos(a);
            assert!(
                (s - a.sin()).abs() < 3e-16,
                "sin {a}: {s} against {}",
                a.sin()
            );
            assert!(
                (c - a.cos()).abs() < 3e-16,
                "cos {a}: {c} against {}",
                a.cos()
            );
            a += 0.001_37;
        }
    }

    #[test]
    fn the_stream_is_the_prototypes() {
        // splitmix64 from state 0 gives E220..., 6E78..., 06C4...; the prototype's stream steps
        // its state before `mix` steps it again, so it gives every second of those
        let mut r = Rng(0);
        assert_eq!(r.next(), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(mix(0), 0xE220_A839_7B1D_CDAF);
        assert_eq!(Rng(0x9E37_79B9_7F4A_7C15).next(), 0x06C4_5D18_8009_454F);
        let mut r = Rng::for_case(1, 0);
        assert_eq!(r.below(1), 0);
        let u = r.unit();
        assert!((0.0..1.0).contains(&u));
    }

    // A text of every generated block of a run, hashed: the generator's fingerprint.
    fn fingerprint(seed: u64, cases: u64) -> (u64, u64, u64) {
        let mut h = Fnv1a::new();
        let (mut made, mut vertices) = (0, 0);
        for case in 0..cases {
            let mut r = Rng::for_case(seed, case);
            let Some(b) = generated_block(&mut r) else {
                let _ = writeln!(h, "{case} none");
                continue;
            };
            made += 1;
            vertices += b.outline.len() as u64;
            let edited = edit_block(&mut r, &b);
            for g in [&b, &edited] {
                let _ = write!(h, "{case}");
                for i in 0..g.outline.len() {
                    let p = g.outline[i];
                    let _ = write!(h, " {} {} {} {}", p[0], p[1], g.kinds[i] as u8, g.labels[i]);
                }
                let _ = writeln!(h);
            }
        }
        (made, vertices, h.finish())
    }

    #[test]
    fn a_seed_gives_the_same_blocks_every_time() {
        let first = fingerprint(71, 400);
        assert_eq!(first, fingerprint(71, 400));
        assert_ne!(first.2, fingerprint(72, 400).2);
        // recorded once; the same on every platform, because no platform library is called
        assert_eq!(first, GENERATOR_FINGERPRINT, "the generator changed");
    }

    // (blocks made, vertices, hash) of seed 71, cases 0 to 399.
    const GENERATOR_FINGERPRINT: (u64, u64, u64) = (397, 25_256, 929_539_511_639_537_258);

    #[test]
    fn a_case_goes_on_with_built_parcels_and_an_edit() {
        // a square block and four quarter parcels standing in for a result
        let square = RawBlock {
            outline: vec![[0, 0], [100, 0], [100, 100], [0, 100]],
            kinds: vec![EdgeKind::Street; 4],
            labels: vec![0, 1, 2, 3],
        };
        let quarter = |x: i64, y: i64| Parcel {
            polygon: vec![[x, y], [x + 50, y], [x + 50, y + 50], [x, y + 50]],
            kind: crate::simulation::parcels::types::ParcelKind::Box,
            anchor: [x, y],
            front_start: 0,
            front_end: 50,
            pieces: 1,
        };
        let parcels = [
            quarter(0, 0),
            quarter(50, 0),
            quarter(50, 50),
            quarter(0, 50),
        ];
        // one draw per parcel, about a third of them built, the same every time
        let (mut picked, mut draws_equal) = (0, true);
        for case in 0..300 {
            let mut r = Rng::for_case(9, case);
            let mut twin = r.clone();
            let built = pick_built(&mut r, &parcels);
            picked += built.len();
            for _ in 0..parcels.len() {
                twin.next();
            }
            draws_equal &= twin.next() == r.next();
        }
        assert!(draws_equal);
        assert!((300..500).contains(&picked), "{picked} of 1200");
        // an edit that cuts into built parcels drops them; the others stay
        let built: Vec<BuiltParcel> = parcels
            .iter()
            .map(|p| BuiltParcel {
                polygon: p.polygon.clone(),
            })
            .collect();
        // the top edge now falls a millimetre towards the right: the two upper quarters reach
        // over it
        let mut cut = square.clone();
        cut.outline[2] = [100, 99];
        let kept = built_still_inside(&cut, built.clone());
        assert_eq!(kept.len(), 2);
        assert!(kept.iter().all(|b| b.polygon[0][1] == 0));
        assert_eq!(built_still_inside(&square, built).len(), 4);
        // every edit keeps a valid block; all three kinds of edit come up
        let (mut moved, mut unstreeted, mut same) = (0, 0, 0);
        for case in 0..200 {
            let mut r = Rng::for_case(10, case);
            let e = edit_block(&mut r, &square);
            assert!(e.to_block(0).is_ok());
            if e.outline != square.outline {
                moved += 1;
            } else if e.kinds != square.kinds {
                unstreeted += 1;
                assert_eq!(e.kinds.iter().filter(|&&k| k == EdgeKind::Land).count(), 1);
            } else {
                same += 1;
            }
        }
        assert!(
            moved > 30 && unstreeted > 30 && same > 30,
            "{moved} {unstreeted} {same}"
        );
    }

    #[test]
    fn generated_blocks_are_simple_and_become_blocks() {
        let mut shapes = 0;
        for case in 0..300 {
            let mut r = Rng::for_case(5, case);
            let Some(b) = generated_block(&mut r) else {
                continue;
            };
            assert!(is_simple(&b.outline));
            assert_eq!(b.kinds.len(), b.outline.len());
            let block = b.to_block(0).expect("a generated block is a valid input");
            assert!(twice_area(block.outline()) > 0);
            let edited = edit_block(&mut r, &b);
            assert!(is_simple(&edited.outline));
            edited
                .to_block(0)
                .expect("an edited block is a valid input");
            shapes += 1;
        }
        assert!(shapes > 250);
    }
}

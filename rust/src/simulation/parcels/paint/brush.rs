// SPDX-License-Identifier: GPL-3.0-or-later

//! The brush (`docs/parcels.md` section 2): a disc under the cursor, swept along the drag, held
//! by roads.
//!
//! **The path.** The cursor's samples are joined by straight segments. The texels whose closed
//! squares a segment touches are its **stamps**, in the order the segment meets them (by the
//! texel columns it crosses along its longer axis, then by rows). A drag is the union of the
//! discs centred on its stamps' centres. Splitting a segment at a point on it changes no stamp,
//! so a fast drag leaves no gap and a straight drag gives the same texels at any sampling rate.
//!
//! **One stamp** paints the texels whose centres lie within the radius of its centre and are
//! joined to it inside the disc by steps between neighbouring texel centres (four neighbours)
//! that touch no edge of road land: the land on the cursor's side of every road. A stamp whose
//! centre is road land, or lies on its edge, paints nothing.
//!
//! **The dead band.** A stamp that paints is the brush's last painter. A later stamp whose
//! centre is joined to the last painter's by a segment that touches an edge of road land has
//! crossed a road: it paints nothing while it is closer than [`DEAD_BAND_MM`] to road land.
//! The first stamp past the band paints and is the new last painter.

use super::super::geom::segments_touch;
use super::super::types::Point;
use super::change::{TexelChange, TexelSet};
use super::raster::{PaintRaster, TEXEL_MM, Texel};
use super::roads::{Near, ROAD_REACH_MM, RoadEdge, RoadLand, near_road};
use super::value::Paint;

/// Least brush radius, 5 m (today's cell brush).
pub const BRUSH_MIN_RADIUS_MM: i64 = 5_000;
/// Greatest brush radius, 100 m.
pub const BRUSH_MAX_RADIUS_MM: i64 = 100_000;
/// The brush radius a tool starts with, 20 m.
pub const BRUSH_DEFAULT_RADIUS_MM: i64 = 20_000;
/// After the cursor crosses a road, how far past road land it paints nothing: 5 m, the middle
/// of the 4 to 6 m the contract allows. To be tuned in play.
pub const DEAD_BAND_MM: i64 = 5_000;

// `ceil(a / b)` for a positive `b`.
fn ceil_div(a: i128, b: i128) -> i128 {
    -(-a).div_euclid(b)
}

/// The texels whose closed squares the segment from `a` to `b` (world millimetres) touches,
/// into `out` (cleared first), in the order the segment meets them: by the columns it crosses
/// along its longer axis, in its direction, and in each column by rows in its direction. A
/// point on a texel line touches the texels on both sides of it. `a == b` gives the one to four
/// texels that hold the point.
///
/// Exact: the segment's height at a column's sides is a fraction with the run as denominator.
/// `O(texels touched)`.
pub fn trace(origin: Point, a: Point, b: Point, out: &mut Vec<Texel>) {
    out.clear();
    let t = i128::from(TEXEL_MM);
    let rel = |p: Point| [i128::from(p[0] - origin[0]), i128::from(p[1] - origin[1])];
    let (a, b) = (rel(a), rel(b));
    // u is the longer axis, v the other; x when they are equal
    let (u, v) = if (b[0] - a[0]).abs() >= (b[1] - a[1]).abs() {
        (0, 1)
    } else {
        (1, 0)
    };
    let (du, dv) = (b[u] - a[u], b[v] - a[v]);
    let (umin, umax) = (a[u].min(b[u]), a[u].max(b[u]));
    // the closed columns that hold umin and umax: a value on a line is in both columns
    let (first, last) = (ceil_div(umin, t) - 1, umax.div_euclid(t));
    for k in 0..=last - first {
        let c = if du >= 0 { first + k } else { last - k };
        let (s0, s1) = (umin.max(c * t), umax.min((c + 1) * t));
        if s0 > s1 {
            continue;
        }
        // the segment's v at s0 and s1 as fractions over |du|
        let (n0, n1, den) = if du == 0 {
            (a[v], a[v], 1)
        } else {
            let (den, sign) = (du.abs(), du.signum());
            (
                a[v] * den + (s0 - a[u]) * dv * sign,
                a[v] * den + (s1 - a[u]) * dv * sign,
                den,
            )
        };
        let (lo, hi) = (n0.min(n1), n0.max(n1));
        let (r_first, r_last) = (ceil_div(lo, t * den) - 1, hi.div_euclid(t * den));
        for q in 0..=r_last - r_first {
            let r = if dv >= 0 { r_first + q } else { r_last - q };
            let cell = if u == 0 { [c, r] } else { [r, c] };
            out.push([cell[0] as i32, cell[1] as i32]);
        }
    }
}

/// What a brush did, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BrushCounters {
    /// Stamps looked at (after a stamp equal to the one before it is passed over).
    pub stamps: u64,
    /// Stamps whose disc was flooded: each texel centre of the path once at most.
    pub floods: u64,
    /// Texels the floods reached.
    pub texels_reached: u64,
}

// Buffers kept between stamps and gestures.
#[derive(Clone, Debug, Default)]
struct Scratch {
    cells: Vec<Texel>,
    edges: Vec<RoadEdge>,
    // per texel of the disc's square: bit 0 the step to the right is held, bit 1 the step up
    blocked: Vec<u8>,
    visited: Vec<bool>,
    stack: Vec<u32>,
}

/// One brush gesture, fed one cursor sample at a time. The same samples give the same changes
/// however they are fed: [`brush_changes`] feeds them all at once.
#[derive(Clone, Debug)]
pub struct Brush {
    radius: i64,
    value: Paint,
    last_sample: Option<Point>,
    last_stamp: Option<Texel>,
    // the last stamp that painted
    painter: Option<Texel>,
    // texels decided (each is listed in `changes` once, if its value changes)
    touched: TexelSet,
    // stamps whose disc was flooded
    stamped: TexelSet,
    changes: Vec<TexelChange>,
    scratch: Scratch,
    counters: BrushCounters,
}

impl Brush {
    /// A brush of `radius` millimetres (held to 5 to 100 m) painting `value`.
    pub fn new(radius: i64, value: Paint) -> Brush {
        Brush {
            radius: radius.clamp(BRUSH_MIN_RADIUS_MM, BRUSH_MAX_RADIUS_MM),
            value,
            last_sample: None,
            last_stamp: None,
            painter: None,
            touched: TexelSet::default(),
            stamped: TexelSet::default(),
            changes: Vec::new(),
            scratch: Scratch::default(),
            counters: BrushCounters::default(),
        }
    }

    /// Starts again with another radius and value, keeping every buffer.
    pub fn reset(&mut self, radius: i64, value: Paint) {
        self.radius = radius.clamp(BRUSH_MIN_RADIUS_MM, BRUSH_MAX_RADIUS_MM);
        self.value = value;
        self.last_sample = None;
        self.last_stamp = None;
        self.painter = None;
        self.touched.clear();
        self.stamped.clear();
        self.changes.clear();
        self.counters = BrushCounters::default();
    }

    /// The radius in millimetres, as held.
    pub fn radius(&self) -> i64 {
        self.radius
    }

    /// The changes so far, in the order the texels were first reached. Values are read from
    /// the raster the samples were fed against, which must not change during the gesture.
    pub fn changes(&self) -> &[TexelChange] {
        &self.changes
    }

    /// What the brush did so far.
    pub fn counters(&self) -> BrushCounters {
        self.counters
    }

    /// Takes the cursor's next sample (world millimetres): stamps the segment from the last
    /// sample to it (the first sample stamps its own point).
    ///
    /// Per stamp `O(E + L + D)`: `E` road edges near it (the near test and the crossing test),
    /// `L` steps between texel centres inside the boxes of those edges, and `D` texels of the
    /// disc when it is flooded; a disc is flooded once per gesture. No allocation once the
    /// buffers have grown, but for the first texel of a chunk in the two texel sets and the
    /// growth of the change list.
    pub fn extend(&mut self, raster: &PaintRaster, roads: &mut dyn RoadLand, sample: Point) {
        let from = self.last_sample.unwrap_or(sample);
        self.last_sample = Some(sample);
        let mut cells = std::mem::take(&mut self.scratch.cells);
        trace(raster.world().origin, from, sample, &mut cells);
        for &cell in &cells {
            if self.last_stamp == Some(cell) {
                continue;
            }
            self.last_stamp = Some(cell);
            if raster.contains(cell) {
                self.stamp(raster, roads, cell);
            }
        }
        self.scratch.cells = cells;
    }

    // One stamp: the road tests, then the disc's flood once per gesture.
    fn stamp(&mut self, raster: &PaintRaster, roads: &mut dyn RoadLand, cell: Texel) {
        self.counters.stamps += 1;
        let s = raster.centre(cell);
        let reach = (self.radius + TEXEL_MM).max(ROAD_REACH_MM);
        let mut bounds = [s[0] - reach, s[1] - reach, s[0] + reach, s[1] + reach];
        let painter = self.painter.map(|l| raster.centre(l));
        if let Some(l) = painter {
            bounds = [
                bounds[0].min(l[0]),
                bounds[1].min(l[1]),
                bounds[2].max(l[0]),
                bounds[3].max(l[1]),
            ];
        }
        roads.edges_in(bounds, &mut self.scratch.edges);
        let near = near_road(&self.scratch.edges, s);
        if near == Near::Road {
            return;
        }
        if let Some(l) = painter
            && near.within(DEAD_BAND_MM)
            && (self.scratch.edges.iter()).any(|e| segments_touch(l, s, e[0], e[1]))
        {
            return;
        }
        self.painter = Some(cell);
        if self.stamped.insert(cell) {
            self.flood(raster, cell, s);
        }
    }

    // The texels of the disc round `cell` (centre `s`) joined to it by steps that touch no
    // road edge; each texel reached for the first time in the gesture is decided.
    fn flood(&mut self, raster: &PaintRaster, cell: Texel, s: Point) {
        self.counters.floods += 1;
        let t = TEXEL_MM;
        let big = self.radius / t;
        let w = (2 * big + 1) as usize;
        let sc = &mut self.scratch;
        sc.blocked.clear();
        sc.blocked.resize(w * w, 0);
        sc.visited.clear();
        sc.visited.resize(w * w, false);
        // the centre of the square's first texel
        let c0 = [s[0] - big * t, s[1] - big * t];
        let centre = |i: usize, j: usize| [c0[0] + i as i64 * t, c0[1] + j as i64 * t];
        let last = w as i128 - 1;
        for e in &sc.edges {
            // the texels whose step right or up can meet the edge's box
            let range = |c: usize| {
                let (lo, hi) = (e[0][c].min(e[1][c]), e[0][c].max(e[1][c]));
                let first = ceil_div(i128::from(lo - t - c0[c]), i128::from(t)).max(0);
                let end = i128::from(hi - c0[c]).div_euclid(i128::from(t)).min(last);
                (first, end)
            };
            let ((i0, i1), (j0, j1)) = (range(0), range(1));
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let (i, j) = (i as usize, j as usize);
                    let (k, p) = (j * w + i, centre(i, j));
                    if i + 1 < w
                        && sc.blocked[k] & 1 == 0
                        && segments_touch(p, [p[0] + t, p[1]], e[0], e[1])
                    {
                        sc.blocked[k] |= 1;
                    }
                    if j + 1 < w
                        && sc.blocked[k] & 2 == 0
                        && segments_touch(p, [p[0], p[1] + t], e[0], e[1])
                    {
                        sc.blocked[k] |= 2;
                    }
                }
            }
        }
        // the disc: squared texel distance times the texel's area within the radius squared
        let r2 = i128::from(self.radius) * i128::from(self.radius);
        let in_disc = |i: usize, j: usize| {
            let (di, dj) = (i as i128 - i128::from(big), j as i128 - i128::from(big));
            (di * di + dj * dj) * i128::from(t) * i128::from(t) <= r2
        };
        let texel = |i: usize, j: usize| {
            [
                cell[0] - big as i32 + i as i32,
                cell[1] - big as i32 + j as i32,
            ]
        };
        let start = big as usize * w + big as usize;
        sc.stack.clear();
        sc.stack.push(start as u32);
        sc.visited[start] = true;
        while let Some(k) = sc.stack.pop() {
            let k = k as usize;
            let (i, j) = (k % w, k / w);
            let here = texel(i, j);
            self.counters.texels_reached += 1;
            if self.touched.insert(here) {
                let old = raster.get(here);
                if old != self.value {
                    self.changes.push(TexelChange {
                        texel: here,
                        old,
                        new: self.value,
                    });
                }
            }
            // right, left, up, down: a step is open when no edge touches it
            let steps = [
                (i + 1 < w).then(|| (k + 1, sc.blocked[k] & 1 == 0)),
                (i > 0).then(|| (k - 1, sc.blocked[k - 1] & 1 == 0)),
                (j + 1 < w).then(|| (k + w, sc.blocked[k] & 2 == 0)),
                (j > 0).then(|| (k - w, sc.blocked[k - w] & 2 == 0)),
            ];
            for (next, open) in steps.into_iter().flatten() {
                let (ni, nj) = (next % w, next / w);
                if open && !sc.visited[next] && in_disc(ni, nj) && raster.contains(texel(ni, nj)) {
                    sc.visited[next] = true;
                    sc.stack.push(next as u32);
                }
            }
        }
    }

    // (address, capacity) of every reused buffer: for the test that a gesture after the first
    // allocates nothing per texel
    #[cfg(test)]
    pub(super) fn buffer_marks(&self) -> [(usize, usize); 5] {
        let sc = &self.scratch;
        [
            (sc.cells.as_ptr() as usize, sc.cells.capacity()),
            (sc.edges.as_ptr() as usize, sc.edges.capacity()),
            (sc.blocked.as_ptr() as usize, sc.blocked.capacity()),
            (sc.visited.as_ptr() as usize, sc.visited.capacity()),
            (sc.stack.as_ptr() as usize, sc.stack.capacity()),
        ]
    }

    // (held, spare) chunks of the two texel sets
    #[cfg(test)]
    pub(super) fn set_marks(&self) -> [(usize, usize); 2] {
        [self.touched.held(), self.stamped.held()]
    }
}

/// The changes of a brush gesture of `radius` painting `value` along `samples`: the pure
/// function the session's preview and commit are, fed all at once.
pub fn brush_changes(
    raster: &PaintRaster,
    roads: &mut dyn RoadLand,
    radius: i64,
    value: Paint,
    samples: &[Point],
) -> Vec<TexelChange> {
    let mut brush = Brush::new(radius, value);
    for &p in samples {
        brush.extend(raster, roads, p);
    }
    brush.changes
}

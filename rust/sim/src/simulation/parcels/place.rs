// SPDX-License-Identifier: GPL-3.0-or-later

//! A site in a parcel (`PARCEL-11` round 11a, `docs/parcels.md` section 18.1): where an asset's
//! authored site stands in a plot, as a pure function of the plot and the asset's plot need.
//!
//! The steps:
//!
//! 1. **Which rectangle.** The need's `width x depth` is searched in the plot by the kernel's
//!    test at the street, [`rect_fit_longest`], with the frontage the plot was picked with. The
//!    first rectangle found (the first place along the longest frontage run that holds it, lowest
//!    height first; round BG2) is where the site stands. The test anywhere in a dead-end parcel,
//!    `rect_any`, places nothing: an authored site's drive must reach the street, so a dead-end
//!    parcel is placed at its frontage on the cap or not at all.
//! 2. **The pose.** The need's centre goes to the rectangle's centre. The need's `along` axis
//!    runs *against* the frame's direction `u`: the block outline runs with the land on its left,
//!    and the game turns asset `+X` of a `+Z`-fronted asset to the right of its facing
//!    (`building_local_xz_basis`), which on the street is `-u`. Its `back` axis runs into the
//!    land, `n = left(u) / |u|`. The asset's facing is `-n`, from the site to its street.
//! 3. **Integers until one conversion.** The pose is integer: the asset's origin in world
//!    millimetres, rounded once per term to the nearest, and the facing as the integer vector
//!    `-left(u)`. [`SitePose::to_engine`] is the one place that makes floats of it.
//!
//! The saved form ([`SavedSite`]) is the rectangle's frame and place, six integers, with the
//! block's origin; the pose is made from it again, bit for bit, by the same integer steps.
//!
//! Nothing here reads terrain, roads or the allocator, and nothing the running game calls reads
//! this yet (`PARCEL-11` rounds 11b and 11c wire it).

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
pub(crate) mod tests;

use super::geom::{cross, dot, isqrt, len2, sub};
use super::rect::{FoundRect, RectScratch, rect_fit_longest, rect_fit_rim};
use super::types::{Block, BlockInput, EdgeKind, NO_SIDE, Point};
use crate::assets::asset::PlotNeed;

/// A plot as the pose reads it: a parcel, a strips group or a box-split node.
#[derive(Clone, Copy, Debug)]
pub struct Plot<'a> {
    /// The block's origin in world millimetres (`RoadBlock::origin`): the point the polygon's
    /// coordinates are counted from.
    pub origin: Point,
    /// The plot's polygon in the block's frame, counter-clockwise.
    pub polygon: &'a [Point],
    /// The frontage the plot was picked with: `front[i]` says that edge `i` (vertex `i` to
    /// `i + 1`) is street frontage. For a strips group its edges on its side
    /// ([`side_frontage`]); for any other plot its frontage by geometry against the block's
    /// street edges (`check::frontage_flags`), a dead-end parcel's cap included.
    pub front: &'a [bool],
}

// How far a rim's vertex may lie off the circle through the side's others, millimetres: the
// lattice's rounding and the fillets' ends, far below what a straight street edge would give.
const RIM_REACH_MM: i64 = 20;

impl Plot<'_> {
    /// Whether the plot's street edges lie on a turning circle's rim (`ROAD-149`) of its block
    /// `streets`: an edge of the frontage with both ends as far from a rim side's centre as that
    /// side itself. `O(sides)` in a block without a rim, else `O(n + m)`.
    pub fn on_rim(&self, streets: &BlockInput) -> bool {
        let away = |c: Point, p: Point| isqrt(len2(sub(p, c)) as u128) as i64;
        streets.sides.iter().enumerate().any(|(s, side)| {
            let Some(centre) = side.rim else {
                return false;
            };
            let Some(e) = streets.edge_side.iter().position(|&of| of == s as u32) else {
                return false;
            };
            let radius = away(centre, streets.outline[e]);
            (0..self.polygon.len()).any(|i| {
                let ends = [self.polygon[i], self.polygon[(i + 1) % self.polygon.len()]];
                self.front[i]
                    && ends.iter().all(|&p| (away(centre, p) - radius).abs() <= RIM_REACH_MM)
            })
        })
    }
}

/// Where an asset stands, in integers: the pose before the one conversion to floats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SitePose {
    /// The asset's origin `[x, z]` in world millimetres. For every need an asset gives (its
    /// cell lot, centred on its origin) this is also the lot's centre, `Building::center_x`
    /// and `center_y`. Within 1 mm of the exact point on each axis (two terms, each rounded to
    /// the nearest millimetre, halves away from zero); within 0.5 mm for a centred need.
    pub origin: Point,
    /// The direction from the site to its street, `Building::facing_dir`, as an integer vector:
    /// the frame's direction turned a quarter right, `[u.z, -u.x]`. Not a unit vector.
    pub facing: Point,
}

/// The pose in the engine's floats: what `Building::center_x`, `center_y` and `facing_dir`
/// take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnginePose {
    /// World X of the asset's origin, metres.
    pub center_x: f32,
    /// World Z of the asset's origin, metres.
    pub center_y: f32,
    /// Unit vector `[x, z]` from the site to its street.
    pub facing_dir: [f32; 2],
}

impl SitePose {
    /// The one conversion of a pose to floats: millimetres to `f64` metres and then to `f32`;
    /// the facing normalised in `f64` (a square root, which IEEE rounds exactly, so the same on
    /// every machine) and then made `f32`. O(1).
    pub fn to_engine(&self) -> EnginePose {
        let metres = |mm: i64| (mm as f64 / 1000.0) as f32;
        let (fx, fz) = (self.facing[0] as f64, self.facing[1] as f64);
        let length = (fx * fx + fz * fz).sqrt();
        EnginePose {
            center_x: metres(self.origin[0]),
            center_y: metres(self.origin[1]),
            facing_dir: [(fx / length) as f32, (fz / length) as f32],
        }
    }
}

/// The saved form of a site's place (`docs/parcels.md` section 18.1, step 5): the rectangle it
/// stands on (the one that placed it, its start moved by its level changes, `BUILD-09`), six
/// integers in the block's frame, and the block's origin.
///
/// The rectangle's size in frame units is not saved: it is the need's size times `|dir|`,
/// rounded up ([`SavedSite::rect`]). The need is the asset's, read from its manifest; a
/// building whose asset is gone or changed its lot loads broken on the rectangle with its saved
/// lot as the need, and the day's cleanup clears it (`BUILD-08`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SavedSite {
    /// The block's origin in world millimetres.
    pub block_origin: Point,
    /// The frame's anchor, [`FoundRect::anchor`], in the block's frame.
    pub anchor: Point,
    /// The frame's direction, [`FoundRect::dir`]; never zero.
    pub dir: Point,
    /// Where the rectangle starts along `dir`, [`FoundRect::along`], in frame units.
    pub along: i64,
    /// The height of its street side, [`FoundRect::across`], in frame units.
    pub across: i64,
}

impl SavedSite {
    /// The saved form of the rectangle `rect`, found in a plot of the block at `block_origin`.
    ///
    /// Frame coordinates stay under `2^44` (`rect.rs`), so `along` and `across` fit `i64`. O(1).
    pub fn of(block_origin: Point, rect: &FoundRect) -> SavedSite {
        SavedSite {
            block_origin,
            anchor: rect.anchor,
            dir: rect.dir,
            along: rect.along as i64,
            across: rect.across as i64,
        }
    }

    /// The rectangle again, with the size [`rect_fit_longest`] gives a rectangle of the need's
    /// `width x depth` in this frame: `ceil(W |dir|)` by `ceil(D |dir|)`. O(1).
    pub fn rect(&self, need: &PlotNeed) -> FoundRect {
        let l2 = len2(self.dir);
        FoundRect {
            anchor: self.anchor,
            dir: self.dir,
            along: i128::from(self.along),
            across: i128::from(self.across),
            width: frame_size(need.width, l2),
            depth: frame_size(need.depth, l2),
        }
    }

    /// The pose of the asset with `need` on this rectangle (`docs/parcels.md` section 18.1,
    /// step 2): its origin at `O + C + (W / 2 - p) û + (q - D / 2) n`, `O` the block's origin,
    /// `C` the rectangle's centre, `û = dir / |dir|`, `n = left(û)`, `[p, q]` the need's
    /// origin and `W x D` its size; its facing `-n`.
    ///
    /// `C` is an exact fraction, rounded to the nearest millimetre. The second and third terms
    /// are zero for a need centred on its origin, as every need an asset gives is; otherwise
    /// they are one irrational vector, rounded to the nearest millimetre on each axis by an
    /// integer square root. Integers only; the same on every call. O(1).
    pub fn pose(&self, need: &PlotNeed) -> SitePose {
        let rect = self.rect(need);
        let (centre, den) = rect.centre();
        let u = self.dir;
        let (ux, uz) = (i128::from(u[0]), i128::from(u[1]));
        let l2 = len2(u);
        // the need's centre to its origin, doubled: (W - 2p) along û and (2q - D) along n;
        // over 2 |u| it is the offset in millimetres
        let a2 = i128::from(need.width) - 2 * i128::from(need.origin[0]);
        let b2 = 2 * i128::from(need.origin[1]) - i128::from(need.depth);
        let offset = [a2 * ux - b2 * uz, a2 * uz + b2 * ux];
        let axis = |c: usize| {
            let mm = i128::from(self.block_origin[c])
                + nearest_over(centre[c], den)
                + nearest_over_root(offset[c], l2);
            // a world coordinate in millimetres: the block's origin plus a point of its plot
            mm as i64
        };
        SitePose {
            origin: [axis(0), axis(1)],
            facing: [u[1], -u[0]],
        }
    }
}

/// A site placed in a plot: the rectangle found, its saved form and the pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedSite {
    /// The rectangle the site stands on, as [`rect_fit_longest`] found it.
    pub rect: FoundRect,
    /// What is saved with the built parcel.
    pub saved: SavedSite,
    /// The pose, made from `saved` exactly as a load makes it.
    pub pose: SitePose,
}

/// Places the asset with `need` in `plot` (`docs/parcels.md` section 18.1): the first rectangle
/// of the need's size that [`rect_fit_longest`] finds at the plot's frontage, and the asset's pose
/// on it. `None` when the need does not fit at the frontage, a dead-end parcel whose need fits only
/// away from the street included.
///
/// The pose is made from the saved form, so a load that makes it again from what was saved gets
/// the same integers. A pure function of the plot and the need: no terrain, no roads, no hash
/// map. The cost of one [`rect_fit_longest`] (`O(n log n)` a search, `2f + 1` searches and more for
/// a run of `f` frontage edges) and `O(1)` for the pose; no allocation once `scratch` has grown.
pub fn place_site(
    plot: &Plot<'_>,
    need: &PlotNeed,
    scratch: &mut RectScratch,
) -> Option<PlacedSite> {
    let rect = rect_fit_longest(plot.polygon, plot.front, need.width, need.depth, scratch)?;
    let saved = SavedSite::of(plot.origin, &rect);
    Some(PlacedSite {
        rect,
        saved,
        pose: saved.pose(need),
    })
}

/// [`place_site`] of a plot on a turning circle's rim ([`Plot::on_rim`]): [`rect_fit_rim`]'s
/// rectangle, centred in its room, so the site faces the disc's centre. One fit.
pub fn place_site_on_rim(
    plot: &Plot<'_>,
    need: &PlotNeed,
    scratch: &mut RectScratch,
) -> Option<PlacedSite> {
    let rect = centred_on_rim(plot, (need.width, need.depth), scratch)?;
    let saved = SavedSite::of(plot.origin, &rect);
    let pose = saved.pose(need);
    Some(PlacedSite { rect, saved, pose })
}

// The rectangle `w` by `d` on the rim `plot` fronts, centred in its room.
pub(super) fn centred_on_rim(
    plot: &Plot<'_>,
    (w, d): (i64, i64),
    scratch: &mut RectScratch,
) -> Option<FoundRect> {
    let (mut rect, room) = rect_fit_rim(plot.polygon, plot.front, w, d, scratch)?;
    rect.along += (room - rect.along) / 2;
    Some(rect)
}

/// The frontage of a strips group on its own street side (`docs/parcels.md` section 10.2,
/// condition 7): an edge of `polygon` is frontage when it passes the frontage test of section 6
/// against a street edge of `block` and the first such street edge in outline order is on
/// `side`. For a valid group these are its edges on its side and leg: by condition 3 every
/// parcel's edges on that side lie on one leg. `flags` is cleared and refilled.
///
/// `O(m s)` for `m` polygon edges and `s` street edges (`street_side`).
pub fn side_frontage(block: &Block, polygon: &[Point], side: u32, flags: &mut Vec<bool>) {
    let m = polygon.len();
    flags.clear();
    flags.extend((0..m).map(|i| street_side(block, polygon[i], polygon[(i + 1) % m]) == Some(side)));
}

/// The side of the first street edge of `block` in outline order that the edge from `a` to `b`
/// passes the frontage test of section 6 against, or `None`. `O(s)` for `s` street edges, one
/// whose box is more than 2 mm from the edge's passed over after `O(1)`.
pub(super) fn street_side(block: &Block, a: Point, b: Point) -> Option<u32> {
    let lo = [a[0].min(b[0]), a[1].min(b[1])];
    let hi = [a[0].max(b[0]), a[1].max(b[1])];
    let outline = block.outline();
    let n = outline.len();
    let first = (0..n).find(|&e| {
        let (u, w) = (outline[e], outline[(e + 1) % n]);
        if block.edge_kinds()[e] != EdgeKind::Street
            || block.edge_sides()[e] == NO_SIDE
            || u[0].min(w[0]) > hi[0] + 2
            || u[0].max(w[0]) < lo[0] - 2
            || u[1].min(w[1]) > hi[1] + 2
            || u[1].max(w[1]) < lo[1] - 2
        {
            return false;
        }
        // both ends within the street edge's extent, on its line or left of it by at most
        // the lattice rounding, and running the same way
        let d = sub(w, u);
        let l2 = len2(d);
        let on = |p: Point| {
            let c = cross(d, sub(p, u));
            let t = dot(sub(p, u), d);
            c >= 0 && c * c <= 2 * l2 && t >= 0 && t <= l2
        };
        dot(sub(b, a), d) > 0 && on(a) && on(b)
    })?;
    Some(block.edge_sides()[first])
}

// The size in frame units of a side of `mm` millimetres in a frame of `|dir|^2 = l2`: the least
// whole `r` with `r^2 >= mm^2 l2`, as `rect_fit` sizes its rectangle.
pub(super) fn frame_size(mm: i64, l2: i128) -> i128 {
    let v = (i128::from(mm) * i128::from(mm) * l2) as u128;
    let r = isqrt(v);
    (if r * r < v { r + 1 } else { r }) as i128
}

// `num / den` rounded to the nearest whole number, halves up; `den > 0`.
pub(super) fn nearest_over(num: i128, den: i128) -> i128 {
    (2 * num + den).div_euclid(2 * den)
}

// `num / (2 sqrt(l2))` rounded to the nearest whole number, halves away from zero; `l2 > 0`.
//
// With `v = |num| / (2 sqrt(l2))`: `floor(2 v) = floor(sqrt(num^2 / l2)) = isqrt(num^2 div l2)`
// (the floor of a square root does not change when its argument is floored), and the nearest
// whole number to `v` is `floor(2 v) / 2` rounded up. `num^2` stays under `2^122` for needs under
// `2^28` mm and directions under `2^31` mm.
pub(super) fn nearest_over_root(num: i128, l2: i128) -> i128 {
    if num == 0 {
        return 0;
    }
    let a = num.unsigned_abs();
    let twice = isqrt(a * a / l2 as u128);
    let v = twice.div_ceil(2) as i128;
    if num < 0 { -v } else { v }
}

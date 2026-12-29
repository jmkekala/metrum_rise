// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of zoning by frontage (`docs/parcels.md` section 20, round F1): the lines and their
//! matching, the cut per stretch by coordinates, the sweeps of section 20.12 with both checks,
//! road edits, determinism, and the release records.

use super::*;
use crate::simulation::parcels::blocks::{BlockLand, RoadBlock};
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::geom::{inside_land, polygons_overlap};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::slab_check;
use crate::simulation::parcels::types::{Block, Parcel, ParcelKind, Point};
#[cfg(test)]
use crate::simulation::parcels::types::{BlockInput, EdgeKind, NO_SIDE, StreetSide};

#[cfg(test)]
mod corner;
#[cfg(test)]
mod cuts;
pub mod landing_fixtures;
#[cfg(test)]
pub(crate) mod landing;
pub mod landing_flow_fixtures;
#[cfg(test)]
pub(crate) mod landing_flow;
#[cfg(test)]
pub(crate) mod lines;
#[cfg(test)]
mod outer_corner;
pub mod records_fixtures;
#[cfg(test)]
pub(crate) mod records;
pub mod review_fixtures;
#[cfg(test)]
pub(crate) mod review;
pub mod sweeps_fixtures;
#[cfg(test)]
pub(crate) mod sweeps;
#[cfg(test)]
mod taken_corner;
pub mod turns_fixtures;
#[cfg(test)]
pub(crate) mod turns;

/// A block of the split as a closed block of the block maker with its origin at `origin`.
pub(super) fn closed_at(block: &Block, origin: Point) -> RoadBlock {
    RoadBlock {
        land: BlockLand::Closed,
        origin,
        input: super::cut::input_of(block),
    }
}

/// The world points of the curb of side `side` of `block` from `from` to `to` millimetres along
/// it: the two ends (each the inward rounding of its place, as the curb split puts it) and the
/// outline's vertices between them. What a drag along that curb would store.
pub fn curb_points(block: &RoadBlock, side: usize, from: i64, to: i64) -> Vec<Point> {
    let normal = Block::new(&block.input).unwrap();
    let n = normal.outline().len();
    let s = normal.sides()[side];
    let starts = edge_starts(&normal);
    let o = block.origin;
    let world = |p: Point| [p[0] + o[0], p[1] + o[1]];
    let mut out: Vec<Point> = Vec::new();
    for k in 0..s.edge_count as usize {
        let e = (s.first_edge as usize + k) % n;
        let (a, b) = normal.edge(e);
        let l = matching_length(&normal, e);
        let (a0, a1) = (starts[e], starts[e] + l);
        let at = |m: i64| {
            let t = i128::from(m - a0);
            let num = [
                i128::from(a[0]) * i128::from(l) + i128::from(b[0] - a[0]) * t,
                i128::from(a[1]) * i128::from(l) + i128::from(b[1] - a[1]) * t,
            ];
            crate::simulation::parcels::geom::round_inward(num, i128::from(l), a, b)
        };
        if to <= a0 || from >= a1 {
            continue;
        }
        if out.is_empty() {
            out.push(world(at(from.max(a0))));
        }
        let end = world(at(to.min(a1)));
        if out.last() != Some(&end) {
            out.push(end);
        }
    }
    out
}

fn matching_length(block: &Block, e: usize) -> i64 {
    let (a, b) = block.edge(e);
    crate::simulation::parcels::geom::round_len(crate::simulation::parcels::geom::len2(
        crate::simulation::parcels::geom::sub(b, a),
    ))
}

#[cfg(test)]
/// A zoning of `sides` sides from `(side, start, end, value)` pieces, listed in order.
pub(crate) fn zoning(sides: usize, pieces: &[(usize, i64, i64, LineValue)]) -> BlockZoning {
    let mut z = BlockZoning::unzoned(sides);
    for &(side, start, end, value) in pieces {
        z.sides[side].push(Zoned { start, end, value });
    }
    z
}

/// The index of a cut in [`CUT_USES`]: 0 houses, 1 city, 2 shops, 3 industry, 4 apartments.
pub(super) fn cut_index(cut: Cut) -> usize {
    CUT_USES.iter().position(|&u| cut.holds(u)).unwrap()
}

/// What the checks of a cut found and counted, summed over blocks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub(super) blocks: u64,
    pub(super) refused: u64,
    pub(super) parcels: [u64; 5],
    pub(super) zoned_mm: [i64; 5],
    pub(super) front_mm: [i64; 5],
    pub(super) failed: [u64; 5],
    pub(super) slivers: [u64; 5],
    pub(super) kernel: u64,
    pub(super) slab: u64,
    pub(super) outside: u64,
    pub(super) cross_overlap: u64,
    pub(super) built_moved: u64,
    pub(super) unzoned_use: u64,
    /// The take-out seam less the least distance from a later cut's part to an earlier cut's
    /// free parcel, in micrometres, the greatest: how far the overlay moved the part's edge
    /// towards the parcel (bar F1b-4). Parts holding a built parcel are not measured: a kept
    /// built parcel may touch an earlier free parcel.
    pub shift_um: i64,
}

impl Tally {
    pub fn faults(&self) -> u64 {
        self.kernel
            + self.slab
            + self.outside
            + self.cross_overlap
            + self.built_moved
            + self.unzoned_use
    }

    pub fn add(&mut self, o: &Tally) {
        self.blocks += o.blocks;
        self.refused += o.refused;
        for k in 0..5 {
            self.parcels[k] += o.parcels[k];
            self.zoned_mm[k] += o.zoned_mm[k];
            self.front_mm[k] += o.front_mm[k];
            self.failed[k] += o.failed[k];
            self.slivers[k] += o.slivers[k];
        }
        self.kernel += o.kernel;
        self.slab += o.slab;
        self.outside += o.outside;
        self.cross_overlap += o.cross_overlap;
        self.built_moved += o.built_moved;
        self.unzoned_use += o.unzoned_use;
        self.shift_um = self.shift_um.max(o.shift_um);
    }

    /// One line: per cut the parcels, the share of zoned frontage with a parcel, the cuts whose
    /// land could not be made and the parts without a parcel; then the faults.
    pub fn line(&self) -> String {
        let names = ["houses", "city", "shops", "industry", "apartments"];
        let mut s = format!("blocks {} refused {}", self.blocks, self.refused);
        for k in 0..5 {
            if self.zoned_mm[k] == 0 {
                continue;
            }
            s += &format!(
                " | {} parcels {} zoned {:.1} km front {:.1}% failed {} slivers {}",
                names[k],
                self.parcels[k],
                self.zoned_mm[k] as f64 / 1e6,
                100.0 * self.front_mm[k] as f64 / self.zoned_mm[k] as f64,
                self.failed[k],
                self.slivers[k]
            );
        }
        s + &format!(
            " | seam shift {:.3} mm | faults: kernel {} slab {} outside {} cross-overlap {} built moved {} land use {}",
            self.shift_um as f64 / 1e3,
            self.kernel,
            self.slab,
            self.outside,
            self.cross_overlap,
            self.built_moved,
            self.unzoned_use
        )
    }
}

/// Cuts `block` by `zoning` and checks the result (bars F1-2 and section 20.4): both checks on
/// every part of every cut, each against its own part; every free parcel inside the block's
/// own outline by the exact test and by the separate check; no two parcels of different cuts,
/// and no free parcel and built parcel, sharing area by the exact test; the built parcels in
/// the entry as saved; every free parcel's land use one of its cut's.
pub fn cut_and_check(
    block: &RoadBlock,
    zoning: &BlockZoning,
    t: &mut Tally,
) -> Option<FrontageCut> {
    t.blocks += 1;
    let Some(cut) = cut_block(block, zoning) else {
        t.refused += 1;
        return None;
    };
    let whole = Block::new(&block.input).unwrap();
    for record in &cut.cuts {
        let k = cut_index(record.cut);
        t.zoned_mm[k] += record.zoned_mm;
        t.failed[k] += u64::from(record.failed);
    }
    let free = cut.free as usize;
    for (i, part) in cut.parts.iter().enumerate() {
        let end = cut.parts.get(i + 1).map_or(free, |p| p.first as usize);
        let mine = &cut.parcels[part.first as usize..end];
        let k = cut_index(part.cut);
        t.parcels[k] += mine.len() as u64;
        t.slivers[k] += u64::from(mine.is_empty());
        for p in mine {
            t.front_mm[k] += match p.kind {
                ParcelKind::Strip | ParcelKind::DeadEnd => p.front_end - p.front_start,
                _ => p.front_end,
            };
        }
        if part.block.built().is_empty() {
            let earlier = (0..part.first as usize)
                .filter(|&j| cut.cut_of(j) != Some(part.cut))
                .map(|j| &cut.parcels[j].polygon[..]);
            t.shift_um = t.shift_um.max(seam_shift_um(part.block.outline(), earlier));
        }
        let mut list = mine.to_vec();
        list.extend(part.block.built().iter().map(Parcel::built));
        let v = check_parcels(&part.block, &part.cut.profile(), &list);
        t.kernel += u64::from(v.total());
        let s = slab_check::check_block(part.block.outline(), list.iter().map(|p| &p.polygon[..]));
        t.slab += u64::from(s.overlapping_pairs + s.outside + s.invalid);
        if (v.total() > 0 || !s.is_clean()) && std::env::var("F1_VERBOSE").is_ok() {
            eprintln!(
                "F1_FAULT block {:016x} cut {:?}: {v:?} {s:?}; part of {} vertices, {} built; parcels {:?}; part {:?}; built {:?}",
                block.input.key,
                part.cut,
                part.block.outline().len(),
                part.block.built().len(),
                mine.iter().map(|p| &p.polygon).collect::<Vec<_>>(),
                part.block.outline(),
                part.block.built()
            );
        }
    }
    let outline = whole.outline();
    let s = slab_check::check_block(outline, cut.parcels[..free].iter().map(|p| &p.polygon[..]));
    t.slab += u64::from(s.outside + s.invalid);
    for i in 0..free {
        let p = &cut.parcels[i];
        if !inside_land(outline, &p.polygon) {
            t.outside += 1;
            if std::env::var("F1_VERBOSE").is_ok() {
                eprintln!(
                    "F1_OUTSIDE block {:016x} {:?} {:.1} mm2: parcel {:?} land {outline:?}",
                    block.input.key,
                    cut.cut_of(i),
                    slab_check::area_outside(outline, &p.polygon),
                    p.polygon
                );
            }
        }
        for j in i + 1..free {
            if cut.cut_of(i) != cut.cut_of(j)
                && polygons_overlap(&p.polygon, &cut.parcels[j].polygon)
            {
                t.cross_overlap += 1;
                if std::env::var("F1_VERBOSE").is_ok() {
                    eprintln!(
                        "F1_OVERLAP block {:016x} {:?} {:?}: {:?} and {:?}",
                        block.input.key,
                        cut.cut_of(i),
                        cut.cut_of(j),
                        p.polygon,
                        cut.parcels[j].polygon
                    );
                }
            }
        }
        for b in whole.built() {
            if polygons_overlap(&p.polygon, &b.polygon) {
                t.cross_overlap += 1;
                if std::env::var("F1_VERBOSE").is_ok() {
                    eprintln!(
                        "F1_OVERLAP_BUILT block {:016x} {:?}: {:?} and built {:?}",
                        block.input.key,
                        cut.cut_of(i),
                        p.polygon,
                        b.polygon
                    );
                }
            }
        }
        let fits = cut.land_use[i].is_some_and(|u| cut.cut_of(i).is_some_and(|c| c.holds(u)));
        t.unzoned_use += u64::from(!fits);
    }
    let built: Vec<Parcel> = whole.built().iter().map(Parcel::built).collect();
    t.built_moved += u64::from(cut.parcels[free..] != built[..]);
    Some(cut)
}

/// The take-out seam less the least distance from the ring `land` to any of `earlier`, in
/// micrometres (0 when none comes within the seam): how far the overlay moved the land's edge
/// towards a polygon taken out widened by the seam. In floats, from the segments' distances; a
/// polygon that shares area with the land counts the seam whole and more by the depth of its
/// deepest vertex inside the land. `O(r v)` for each polygon whose box comes within the seam.
pub(super) fn seam_shift_um<'a>(land: &[Point], earlier: impl Iterator<Item = &'a [Point]>) -> i64 {
    use crate::simulation::parcels::blocks::TAKE_OUT_SEAM_MM;
    use crate::simulation::parcels::geom::{Place, bounds, point_in_polygon};
    let seam = TAKE_OUT_SEAM_MM as f64;
    let b = bounds(land);
    let mut worst = 0.0f64;
    let segment = |p: Point, a: Point, c: Point| {
        let (dx, dy) = ((c[0] - a[0]) as f64, (c[1] - a[1]) as f64);
        let (px, py) = ((p[0] - a[0]) as f64, (p[1] - a[1]) as f64);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 { ((px * dx + py * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
        ((px - t * dx).powi(2) + (py - t * dy).powi(2)).sqrt()
    };
    let to_ring = |p: Point, ring: &[Point]| {
        let n = ring.len();
        (0..n)
            .map(|i| segment(p, ring[i], ring[(i + 1) % n]))
            .fold(f64::MAX, f64::min)
    };
    for q in earlier {
        let c = bounds(q);
        let reach = TAKE_OUT_SEAM_MM + 1;
        if c[0] > b[2] + reach || b[0] > c[2] + reach || c[1] > b[3] + reach || b[1] > c[3] + reach {
            continue;
        }
        // the least distance between the two boundaries is at a vertex of one of them
        let mut d = (land.iter().map(|&p| to_ring(p, q)))
            .chain(q.iter().map(|&p| to_ring(p, land)))
            .fold(f64::MAX, f64::min);
        if polygons_overlap(land, q) {
            let deepest = (q.iter())
                .filter(|&&p| point_in_polygon(land, p) == Place::Inside)
                .map(|&p| to_ring(p, land))
                .chain(
                    (land.iter())
                        .filter(|&&p| point_in_polygon(q, p) == Place::Inside)
                        .map(|&p| to_ring(p, q)),
                )
                .fold(0.0f64, f64::max);
            d = -deepest;
        }
        worst = worst.max(seam - d);
    }
    (worst * 1e3).round() as i64
}

/// The test blocks as closed blocks at the origin, in file order, those the split accepts.
pub(super) fn test_road_blocks() -> Vec<(String, RoadBlock)> {
    (crate::simulation::parcels::fixtures::test_blocks().iter())
        .filter_map(|tb| Some((tb.name.clone(), closed_at(&tb.block().ok()?, [0, 0]))))
        .collect()
}

#[cfg(test)]
/// The block of the worked examples (section 20.3): four two-lane streets with 1.5 m sidewalks
/// on `x = 0`, `x = w`, `y = 0` and `y = h` metres; curbs 5 m inside; each corner a curb return
/// of 2 m radius in four chords. Sides in normal form: 0 south, 1 east, 2 north, 3 west.
pub(super) fn rounded_block(w: i64, h: i64) -> Block {
    let (x0, x1, y0, y1, r) = (5_000, w - 5_000, 5_000, h - 5_000, 2_000);
    let arc = |cx: i64, cy: i64, from_deg: f64| -> Vec<Point> {
        (1..4)
            .map(|k| {
                let t = (from_deg + 22.5 * k as f64).to_radians();
                [
                    cx + (r as f64 * t.cos()).round() as i64,
                    cy + (r as f64 * t.sin()).round() as i64,
                ]
            })
            .collect()
    };
    let corners = [
        ([x0 + r, y0], [x1 - r, y0], (x1 - r, y0 + r, -90.0)),
        ([x1, y0 + r], [x1, y1 - r], (x1 - r, y1 - r, 0.0)),
        ([x1 - r, y1], [x0 + r, y1], (x0 + r, y1 - r, 90.0)),
        ([x0, y1 - r], [x0, y0 + r], (x0 + r, y0 + r, 180.0)),
    ];
    let (mut outline, mut kinds, mut eside, mut sides) = (vec![], vec![], vec![], vec![]);
    for (i, (start, end, (cx, cy, deg))) in corners.iter().enumerate() {
        outline.extend([*start, *end]);
        kinds.extend([EdgeKind::Street, EdgeKind::CurbReturn]);
        eside.extend([i as u32, NO_SIDE]);
        for q in arc(*cx, *cy, *deg) {
            outline.push(q);
            kinds.push(EdgeKind::CurbReturn);
            eside.push(NO_SIDE);
        }
        sides.push(StreetSide {
            start_key: 0x4E0D + i as u64,
            end_key: 0x4E0D + ((i + 1) % 4) as u64,
            dead_end: false,
            rim: None,
        });
    }
    Block::new(&BlockInput {
        corners: Vec::new(),
        key: 0xB10C,
        outline,
        edge_kind: kinds,
        edge_side: eside,
        sides,
        built: Vec::new(),
    })
    .unwrap()
}

/// A land use of each cut ([`Cut::all`]), the number the sweeps' patterns name it by. The city's
/// and the shops' numbers are older than their order: since `PARCEL-86` the shops are cut first.
pub(super) const CUT_USES: [LandUse; 5] = [
    LandUse::ResidentialLow,
    LandUse::CommercialMedium,
    LandUse::CommercialLow,
    LandUse::IndustrialLow,
    LandUse::ResidentialHigh,
];

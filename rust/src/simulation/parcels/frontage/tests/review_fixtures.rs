// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `review` that other test modules use too.

use crate::simulation::parcels::blocks::{APRON_DEPTH_MM, BlockLand, RoadBlock, claim_shapes};
use crate::simulation::parcels::blocks::overlay::difference;
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::frontage::cut::{CutPart, FrontageCut, cut_block};
use crate::simulation::parcels::frontage::leftover::unparcelled;
use crate::simulation::parcels::frontage::lines::LineValue;
use crate::simulation::parcels::frontage::matching::{BlockZoning, Zoned};
use crate::simulation::parcels::geom::{cross, dot, len2, sub, twice_area};
use crate::simulation::parcels::types::{
    BlockInput, EdgeKind, NO_SIDE, Point, SplitMethod, StreetSide,
};
use serde_json::Value;

/// One zoned block of the fixture: the block, its zoning, and its free parcels' keys and
/// vertex counts as the save's book held them, in the book's order.
pub(crate) struct TownBlock {
    pub(crate) block: RoadBlock,
    pub(crate) zoning: BlockZoning,
    pub(crate) keys: Vec<u64>,
}

/// The town of 2026-12-09: its ten zoned blocks in the book's order (ascending key), so the
/// free parcels numbered from 0 in that order are the numbers of the player's drawing.
pub(crate) fn town() -> Vec<TownBlock> {
    let text = include_str!("review/town_2026_12_09.json");
    let v: Value = serde_json::from_str(text).unwrap();
    let point = |p: &Value| [p[0].as_i64().unwrap(), p[1].as_i64().unwrap()];
    (v["blocks"].as_array().unwrap().iter())
        .map(|b| {
            let land = match &b["land"] {
                Value::String(_) => BlockLand::Closed,
                l => BlockLand::Large {
                    cell: (
                        l["large"][0].as_i64().unwrap() as i32,
                        l["large"][1].as_i64().unwrap() as i32,
                    ),
                },
            };
            let input = BlockInput {
                corners: Vec::new(),
                key: b["block"].as_u64().unwrap(),
                outline: b["outline"].as_array().unwrap().iter().map(point).collect(),
                edge_kind: (b["kinds"].as_array().unwrap().iter())
                    .map(|k| EdgeKind::from_code(k.as_u64().unwrap() as u8).unwrap())
                    .collect(),
                edge_side: (b["edge_sides"].as_array().unwrap().iter())
                    .map(|s| s.as_u64().unwrap() as u32)
                    .collect(),
                sides: (b["sides"].as_array().unwrap().iter())
                    .map(|s| StreetSide {
                        start_key: s[0].as_u64().unwrap(),
                        end_key: s[1].as_u64().unwrap(),
                        dead_end: s[2].as_bool().unwrap(),
                        rim: None,
                    })
                    .collect(),
                built: Vec::new(),
            };
            let zoning = BlockZoning {
                sides: (b["zoning"].as_array().unwrap().iter())
                    .map(|side| {
                        (side.as_array().unwrap().iter())
                            .map(|z| Zoned {
                                start: z[0].as_i64().unwrap(),
                                end: z[1].as_i64().unwrap(),
                                value: LineValue::from_code(z[2].as_u64().unwrap() as u8).unwrap(),
                            })
                            .collect()
                    })
                    .collect(),
            };
            TownBlock {
                block: RoadBlock {
                    land,
                    origin: point(&b["origin"]),
                    input,
                },
                zoning,
                keys: (b["free"].as_array().unwrap().iter())
                    .map(|f| f["parcel"].as_u64().unwrap())
                    .collect(),
            }
        })
        .collect()
}

/// The cut of the town's block `key`, with the fixture's block and zoning.
pub(super) fn town_cut(key: u64) -> (TownBlock, FrontageCut) {
    let t = town()
        .into_iter()
        .find(|t| t.block.input.key == key)
        .unwrap();
    let cut = cut_block(&t.block, &t.zoning).unwrap();
    (t, cut)
}

/// The review's measures of one cut block (section 20.24), every count exact in integers. Per
/// free parcel, against its cut's copy and profile:
///
/// - `spikes`: a vertex whose nearest vertices before and after at least 1 m away lie within
///   10 degrees of each other as seen from it (`dot > 0`, `cross^2 x 10^6 < 31,091 dot^2`): a
///   slit or a spike, out of the parcel or into it;
/// - `behind`: more than 5 % of its area farther than its cut's depth and 5 m from its own
///   frontage (the shapes of section 3.5, step 2, of its frontage edges laid that deep, quarter
///   circles at their ends: the strips' depth 40 m, the box split's reach 60.5 m);
/// - `slanted_rear` (strips): an edge of 3 m or more, not frontage, both ends more than half
///   the depth from the frontage chord's line, more than 5 degrees off that chord
///   (`cross^2 x 10^6 > 7,654 dot^2`);
/// - `slanted_side`: an edge of 3 m or more leaving an end of a frontage run, more than 10
///   degrees off square to the frontage edge it leaves (`dot^2 x 10^6 > 30,154 |a|^2 |b|^2`);
/// - `oversized`: area over twice the profile's greatest area (the box split's grain, the
///   strips' re-cut limit).
///
/// And per piece of the block's land in no parcel ([`unparcelled`]): `rounding` (mean width
/// `2A / P` under 5 mm, the lattice's), `slivers` (5 mm to 2 m), `zoned_unused` (at least 1 m
/// of zoned curb and 50 m2), `enclosed` (on no edge of the outline, 50 m2 or more), each with
/// its summed area in m2.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Measures {
    pub(super) parcels: [u64; 2],
    pub(super) spikes: [u64; 2],
    pub(super) behind: [u64; 2],
    pub(super) slanted_rear: u64,
    pub(super) slanted_side: [u64; 2],
    pub(super) oversized: [u64; 2],
    pub(super) rounding: u64,
    pub(super) slivers: (u64, f64),
    pub(super) zoned_unused: (u64, f64),
    pub(super) enclosed: (u64, f64),
    // round B: every piece wider than the rounding with any zoned curb on its boundary, by
    // count and m2 (land in no parcel beside a zoned street, slivers and small pieces too)
    pub(crate) beside_zoned: (u64, f64),
    pub(super) failed: u64,
}

impl Measures {
    pub(crate) fn add(&mut self, o: &Measures) {
        for k in 0..2 {
            self.parcels[k] += o.parcels[k];
            self.spikes[k] += o.spikes[k];
            self.behind[k] += o.behind[k];
            self.slanted_side[k] += o.slanted_side[k];
            self.oversized[k] += o.oversized[k];
        }
        self.slanted_rear += o.slanted_rear;
        self.rounding += o.rounding;
        self.slivers.0 += o.slivers.0;
        self.slivers.1 += o.slivers.1;
        self.zoned_unused.0 += o.zoned_unused.0;
        self.zoned_unused.1 += o.zoned_unused.1;
        self.enclosed.0 += o.enclosed.0;
        self.enclosed.1 += o.enclosed.1;
        self.beside_zoned.0 += o.beside_zoned.0;
        self.beside_zoned.1 += o.beside_zoned.1;
        self.failed += o.failed;
    }

    pub(crate) fn line(&self) -> String {
        format!(
            "parcels strips {} box {} | spikes {}/{} | behind {}/{} | slanted rear {} | slanted side {}/{} | oversized {}/{} | unparcelled: rounding {}, slivers {} ({:.0} m2), zoned unused {} ({:.0} m2), enclosed {} ({:.0} m2) | unmeasured {} | beside zoned curb {} ({:.0} m2)",
            self.parcels[0],
            self.parcels[1],
            self.spikes[0],
            self.spikes[1],
            self.behind[0],
            self.behind[1],
            self.slanted_rear,
            self.slanted_side[0],
            self.slanted_side[1],
            self.oversized[0],
            self.oversized[1],
            self.rounding,
            self.slivers.0,
            self.slivers.1,
            self.zoned_unused.0,
            self.zoned_unused.1,
            self.enclosed.0,
            self.enclosed.1,
            self.failed,
            self.beside_zoned.0,
            self.beside_zoned.1
        )
    }
}

// The nearest vertex of `p` before (`step` = n - 1) or after (`step` = 1) vertex `i` at least
// 1 m from it.
fn far_neighbour(p: &[Point], i: usize, step: usize) -> Option<Point> {
    let n = p.len();
    (1..n)
        .map(|k| p[(i + k * step) % n])
        .find(|&q| len2(sub(q, p[i])) >= 1_000_000)
}

pub(super) fn has_spike(p: &[Point]) -> bool {
    (0..p.len()).any(|i| {
        let (Some(a), Some(c)) = (far_neighbour(p, i, p.len() - 1), far_neighbour(p, i, 1)) else {
            return false;
        };
        let (u, w) = (sub(a, p[i]), sub(c, p[i]));
        let (x, d) = (cross(u, w), dot(u, w));
        d > 0 && x * x * 1_000_000 < 31_091 * d * d
    })
}

// Twice the area of `polygon` farther than `depth` from its edges flagged in `front` (the
// shapes of section 3.5, step 2, laid by the claim's routine with every other edge land).
pub(super) fn twice_area_behind(polygon: &[Point], front: &[bool], depth: i64) -> Option<i128> {
    let n = polygon.len();
    let input = BlockInput {
        corners: Vec::new(),
        key: 0,
        outline: polygon.to_vec(),
        edge_kind: (0..n)
            .map(|i| {
                if front[i] {
                    EdgeKind::Street
                } else {
                    EdgeKind::Land
                }
            })
            .collect(),
        edge_side: (0..n).map(|i| if front[i] { 0 } else { NO_SIDE }).collect(),
        sides: vec![StreetSide {
            start_key: 0,
            end_key: 0,
            dead_end: false,
            rim: None,
        }],
        built: Vec::new(),
    };
    let mut reach = Vec::new();
    claim_shapes(&input, &[], depth, &mut reach);
    let out = difference(polygon[0], &[polygon.to_vec()], &reach)?;
    Some(
        out.iter()
            .map(|s| twice_area(&s.outer) + s.holes.iter().map(|h| twice_area(h)).sum::<i128>())
            .sum(),
    )
}

// The first edge of `p` that is a slanted side by [`Measures`]: an edge of 3 m or more, not
// frontage (`flags`), leaving an end of a frontage run more than 10 degrees off square to the
// frontage edge it leaves. Returns the edge and the frontage edge.
pub(super) fn slanted_side_edge(p: &[Point], flags: &[bool]) -> Option<(usize, usize)> {
    let n = p.len();
    (0..n).filter(|&i| !flags[i]).find_map(|i| {
        let e = sub(p[(i + 1) % n], p[i]);
        let e2 = len2(e);
        if e2 < 9_000_000 {
            return None;
        }
        // a side line: it leaves an end of a frontage run
        let j = if flags[(i + n - 1) % n] {
            (i + n - 1) % n
        } else if flags[(i + 1) % n] {
            (i + 1) % n
        } else {
            return None;
        };
        let g = sub(p[(j + 1) % n], p[j]);
        let dd = dot(g, e);
        (dd * dd * 1_000_000 > 30_154 * len2(g) * e2).then_some((i, j))
    })
}

/// The measures of one block's cut (see [`Measures`]).
pub(crate) fn measure(block: &RoadBlock, zoning: &BlockZoning, cut: &FrontageCut) -> Measures {
    let mut out = Measures::default();
    let mut flags = Vec::new();
    for (index, parcel) in cut.parcels[..cut.free as usize].iter().enumerate() {
        let c = cut.cut_of(index).unwrap();
        let profile = c.profile();
        let k = usize::from(profile.method == SplitMethod::BoxSplit);
        let copy = &cut.cuts.iter().find(|r| r.cut == c).unwrap().copy;
        let p = &parcel.polygon;
        let n = p.len();
        out.parcels[k] += 1;
        if has_spike(p) {
            out.spikes[k] += 1;
        }
        frontage_flags(copy, p, &mut flags);
        let depth = if k == 0 {
            profile.depth
        } else {
            APRON_DEPTH_MM
        };
        let area = twice_area(p);
        match twice_area_behind(p, &flags, depth + 5_000) {
            Some(behind) if behind * 20 > area => out.behind[k] += 1,
            Some(_) => {}
            None => out.failed += 1,
        }
        if area > 2 * profile.greatest_area as i128 * 2 {
            out.oversized[k] += 1;
        }
        // the frontage chord: from the first frontage vertex to the last of the longest run
        let Some(first) = (0..n).find(|&i| flags[i] && !flags[(i + n - 1) % n]) else {
            continue;
        };
        let mut best = (0, first, first);
        for s in (0..n).filter(|&i| flags[i] && !flags[(i + n - 1) % n]) {
            let mut e = s;
            let mut len = 0;
            while flags[e % n] && len < n {
                e += 1;
                len += 1;
            }
            let chord = len2(sub(p[e % n], p[s]));
            if chord > best.0 {
                best = (chord, s, e % n);
            }
        }
        let (a, b) = (p[best.1], p[best.2]);
        let f = sub(b, a);
        let f2 = len2(f);
        if f2 == 0 {
            continue;
        }
        let mut slanted_rear = false;
        for i in (0..n).filter(|&i| !flags[i]) {
            let (q, r) = (p[i], p[(i + 1) % n]);
            let e = sub(r, q);
            let e2 = len2(e);
            if e2 < 9_000_000 {
                continue;
            }
            let half = i128::from(profile.depth / 2);
            let far = |x: Point| {
                let h = cross(f, sub(x, a));
                h * h > half * half * f2
            };
            let (x, d) = (cross(f, e), dot(f, e));
            if k == 0 && far(q) && far(r) && x * x * 1_000_000 > 7_654 * d * d {
                slanted_rear = true;
            }
        }
        out.slanted_rear += u64::from(slanted_rear);
        out.slanted_side[k] += u64::from(slanted_side_edge(p, &flags).is_some());
    }
    match unparcelled(block, zoning, cut) {
        Some(pieces) => {
            for u in pieces {
                let width_um = u.twice_area * 1000 / i128::from(u.perimeter_mm.max(1));
                let m2 = u.twice_area as f64 / 2.0e6;
                let f = u.fronts;
                if width_um >= 5_000 && f.zoned_mm > 0 {
                    out.beside_zoned.0 += 1;
                    out.beside_zoned.1 += m2;
                }
                if width_um < 5_000 {
                    out.rounding += 1;
                } else if width_um < 2_000_000 {
                    out.slivers.0 += 1;
                    out.slivers.1 += m2;
                } else if f.zoned_mm >= 1_000 && m2 >= 50.0 {
                    out.zoned_unused.0 += 1;
                    out.zoned_unused.1 += m2;
                } else if f.zoned_mm + f.unzoned_mm + f.curb_return_mm + f.land_mm == 0
                    && m2 >= 50.0
                {
                    out.enclosed.0 += 1;
                    out.enclosed.1 += m2;
                }
            }
        }
        None => out.failed += 1,
    }
    out
}

// World metres of a block point, for the probes' lines.
pub(crate) fn m(block: &RoadBlock, p: Point) -> String {
    format!(
        "({:.1}, {:.1})",
        (p[0] + block.origin[0]) as f64 / 1000.0,
        (p[1] + block.origin[1]) as f64 / 1000.0
    )
}

/// The box split's leaf that became free parcel `index` of `cut`: its part, the node's key.
pub(crate) fn leaf_of(cut: &FrontageCut, index: usize) -> (&CutPart, u64) {
    let part = cut
        .parts
        .iter()
        .rev()
        .find(|p| p.first as usize <= index)
        .unwrap();
    let tree = part.tree.as_ref().unwrap();
    let local = (index - part.first as usize) as u32;
    let node = tree.tree.iter().find(|n| n.parcel == Some(local)).unwrap();
    (part, node.key)
}

// Twice the area of `polygon` farther than `depth` from every street edge and curb return of
// the outline `outline` with the kinds `kinds` (the shapes of section 3.5, step 2, as the claim
// lays them): land no street of that outline reaches.
fn twice_area_beyond(polygon: &[Point], outline: &[Point], kinds: &[EdgeKind], depth: i64) -> i128 {
    let n = outline.len();
    let input = BlockInput {
        corners: Vec::new(),
        key: 0,
        outline: outline.to_vec(),
        edge_kind: kinds.to_vec(),
        edge_side: (0..n)
            .map(|i| {
                if kinds[i] == EdgeKind::Land {
                    NO_SIDE
                } else {
                    0
                }
            })
            .collect(),
        sides: vec![StreetSide {
            start_key: 0,
            end_key: 0,
            dead_end: false,
            rim: None,
        }],
        built: Vec::new(),
    };
    let mut reach = Vec::new();
    claim_shapes(&input, &[], depth, &mut reach);
    let out = difference(polygon[0], &[polygon.to_vec()], &reach).unwrap();
    out.iter()
        .map(|s| twice_area(&s.outer) + s.holes.iter().map(|h| twice_area(h)).sum::<i128>())
        .sum()
}

/// Why a box-split parcel lies behind its reach (round S3, the measure by cause), in the order
/// the probe tells them apart: its land beyond its own frontage's reach and 5 m (the sweep's
/// *behind*) is, for more than 5 % of the parcel's area,
/// - `beyond`: beyond every street of its cut's copy (land out of every street's reach that the
///   root holds: fix E's thin holes);
/// - `other_cut`: within the reach of a street of the block that its cut's copy does not hold
///   (an earlier cut's, such as the strips': their leftover given to this parcel);
/// - `corner`: within its copy's streets' reach and the parcel fronts round a corner (two of its
///   frontage edges of 1 m or more more than 45 degrees apart);
/// - `arm`: within the reach of another street of its copy, the parcel fronting one way: a cut
///   whose line left the piece an arm past its neighbour's rear.
///
/// `oversized` counts those over twice the grain (held whole: no cut of theirs passed).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Causes {
    pub(super) beyond: u64,
    pub(super) other_cut: u64,
    pub(super) corner: u64,
    pub(super) arm: u64,
    pub(super) oversized: u64,
}

impl Causes {
    pub(crate) fn add(&mut self, o: &Causes) {
        self.beyond += o.beyond;
        self.other_cut += o.other_cut;
        self.corner += o.corner;
        self.arm += o.arm;
        self.oversized += o.oversized;
    }

    pub(crate) fn line(&self) -> String {
        format!(
            "behind {} | beyond every street {} | another cut's leftover {} | corner {} | arm {} | of them oversized {}",
            self.beyond + self.other_cut + self.corner + self.arm,
            self.beyond,
            self.other_cut,
            self.corner,
            self.arm,
            self.oversized
        )
    }
}

// Whether two frontage edges of `p` (flags `front`) of 1 m or more lie more than 45 degrees
// apart: the parcel fronts round a corner.
fn fronts_round_a_corner(p: &[Point], front: &[bool]) -> bool {
    let n = p.len();
    let edges: Vec<Point> = (0..n)
        .filter(|&i| front[i])
        .map(|i| sub(p[(i + 1) % n], p[i]))
        .filter(|&e| len2(e) >= 1_000_000)
        .collect();
    edges.iter().enumerate().any(|(i, &a)| {
        edges[i + 1..].iter().any(|&b| {
            let (c, d) = (cross(a, b), dot(a, b));
            d <= 0 || c * c > d * d
        })
    })
}

/// The causes of the box-split parcels of `cut` that lie behind their reach (see [`Causes`]),
/// with a line for each through `each` (its index in the cut, the cause, its share behind in
/// percent, its area in m2).
pub(crate) fn causes(
    block: &RoadBlock,
    cut: &FrontageCut,
    mut each: impl FnMut(usize, &str, i128, i128),
) -> Causes {
    let mut out = Causes::default();
    let mut flags = Vec::new();
    let reach = APRON_DEPTH_MM + 5_000;
    for (index, parcel) in cut.parcels[..cut.free as usize].iter().enumerate() {
        let c = cut.cut_of(index).unwrap();
        let profile = c.profile();
        if profile.method != SplitMethod::BoxSplit {
            continue;
        }
        let copy = &cut.cuts.iter().find(|r| r.cut == c).unwrap().copy;
        let p = &parcel.polygon;
        frontage_flags(copy, p, &mut flags);
        let area = twice_area(p);
        let behind = twice_area_behind(p, &flags, reach).unwrap();
        if behind * 20 <= area {
            continue;
        }
        let far_copy = twice_area_beyond(p, copy.outline(), copy.edge_kinds(), reach);
        let far_block = twice_area_beyond(p, &block.input.outline, &block.input.edge_kind, reach);
        let why = if far_block * 20 > area {
            out.beyond += 1;
            "beyond every street"
        } else if far_copy * 20 > area {
            out.other_cut += 1;
            "another cut's leftover"
        } else if fronts_round_a_corner(p, &flags) {
            out.corner += 1;
            "corner"
        } else {
            out.arm += 1;
            "arm"
        };
        if area > 4 * profile.greatest_area as i128 {
            out.oversized += 1;
        }
        each(index, why, behind * 100 / area, area / 2_000_000);
    }
    out
}

// The block point of the world point (`x`, `z`) in metres.
pub(crate) fn at(block: &RoadBlock, x: f64, z: f64) -> Point {
    [
        (x * 1000.0).round() as i64 - block.origin[0],
        (z * 1000.0).round() as i64 - block.origin[1],
    ]
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The review of the split's oddities of 2026-12-09 (`docs/parcels.md` 20.24, round Q1): the
//! player's zoned town as a fixture (its ten zoned blocks' inputs and zoning, written by
//! `metrum-game query SAVE parcels`), cut again and checked against the save's free parcels;
//! each oddity the player marked pinned as it stands today (a later round turns each into the
//! test of its fix); and the sweep's measures, on the town and on the block maker's sets.
//! The probes are ignored, run by hand; the tests of round S1's fixes (`fix_a` to `fix_f`,
//! section 20.24) run with the suite, each failing before its fix.

use super::*;
use crate::simulation::parcels::blocks::overlay::difference;
use crate::simulation::parcels::blocks::{APRON_DEPTH_MM, claim_shapes};
use crate::simulation::parcels::book::free_parcel_key;
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::geom::{cross, dot, len2, round_len, sub, twice_area};
use crate::simulation::parcels::types::SplitMethod;
use serde_json::Value;

/// One zoned block of the fixture: the block, its zoning, and its free parcels' keys and
/// vertex counts as the save's book held them, in the book's order.
pub(super) struct TownBlock {
    pub(super) block: RoadBlock,
    pub(super) zoning: BlockZoning,
    pub(super) keys: Vec<u64>,
}

/// The town of 2026-12-09: its ten zoned blocks in the book's order (ascending key), so the
/// free parcels numbered from 0 in that order are the numbers of the player's drawing.
pub(super) fn town() -> Vec<TownBlock> {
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

/// The fixture cut again gives the save's free parcels, key for key: the reproduction every
/// oddity below stands on.
#[test]
#[ignore = "the review's probe (round Q1)"]
fn the_town_is_cut_again_as_the_save_holds_it() {
    let mut number = 0;
    for t in town() {
        let cut = cut_block(&t.block, &t.zoning).expect("a zoned block");
        let keys: Vec<u64> = (cut.parcels[..cut.free as usize].iter())
            .map(|p| free_parcel_key(t.block.input.key, &p.polygon))
            .collect();
        assert_eq!(keys, t.keys, "block {}", t.block.input.key);
        number += keys.len();
    }
    assert_eq!(number, 103);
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

/// The town's free parcel numbered `n` in the player's drawing: its block and its index in its
/// block's cut.
pub(super) fn numbered(n: usize) -> (TownBlock, FrontageCut, usize) {
    let mut first = 0;
    for t in town() {
        let count = t.keys.len();
        if n < first + count {
            let cut = cut_block(&t.block, &t.zoning).unwrap();
            return (t, cut, n - first);
        }
        first += count;
    }
    panic!("no parcel {n}")
}

// World metres of a block point, for the probes' lines.
fn m(block: &RoadBlock, p: Point) -> String {
    format!(
        "({:.1}, {:.1})",
        (p[0] + block.origin[0]) as f64 / 1000.0,
        (p[1] + block.origin[1]) as f64 / 1000.0
    )
}

fn ms(block: &RoadBlock, ps: &[Point]) -> String {
    ps.iter()
        .map(|&p| m(block, p))
        .collect::<Vec<_>>()
        .join(" ")
}

// Ring tags of `points` against the part `part`: an edge on an outline edge of the part (both
// ends within the lattice rounding of its line, inside its extent) takes its number, any other
// is a cut.
fn tags_of(part: &Block, points: &[Point]) -> Vec<u32> {
    use crate::simulation::parcels::box_split::cut::TAG_CUT;
    let n = points.len();
    (0..n)
        .map(|i| {
            let (p, q) = (points[i], points[(i + 1) % n]);
            (0..part.outline().len())
                .find(|&e| {
                    let (a, b) = part.edge(e);
                    let d = sub(b, a);
                    let l2 = len2(d);
                    let on = |x: Point| {
                        let c = cross(d, sub(x, a));
                        let t = dot(sub(x, a), d);
                        c * c <= 2 * l2 && (0..=l2).contains(&t)
                    };
                    on(p) && on(q) && dot(sub(q, p), d) > 0
                })
                .map_or(TAG_CUT, |e| e as u32)
        })
        .collect()
}

/// Why the box split did not cut the piece `points` (key `key`) of the part `part` further:
/// each candidate of section 8.3, step 2.3 replayed with the split's own routines and the
/// tests of 8.5 in its order, printed. Returns the refusals, one word a candidate.
pub(super) fn explain_box(
    part: &Block,
    block: &RoadBlock,
    points: &[Point],
    key: u64,
    profile: &crate::simulation::parcels::types::Profile,
    how: Replay,
) -> Vec<String> {
    use crate::simulation::parcels::box_split::cut::{CutScratch, Ring, cut_along_line};
    use crate::simulation::parcels::box_split::shape::{
        OrientedBox, ShapeScratch, axis_value, is_thin, oriented_box, sharp_corner_at,
    };
    use crate::simulation::parcels::hash::mix;
    use crate::simulation::parcels::rect::{RectScratch, rect_fit};
    let ring = Ring {
        points: points.to_vec(),
        tags: tags_of(part, points),
    };
    let street: Vec<bool> = part
        .edge_kinds()
        .iter()
        .map(|&k| k == EdgeKind::Street)
        .collect();
    let edges: Vec<(Point, Point)> = (0..part.outline().len()).map(|e| part.edge(e)).collect();
    let is_street = |t: u32| (t as usize) < street.len() && street[t as usize];
    let frontage = |r: &Ring| {
        let n = r.points.len();
        (0..n)
            .filter(|&i| is_street(r.tags[i]))
            .map(|i| round_len(len2(sub(r.points[(i + 1) % n], r.points[i]))))
            .sum::<i64>()
    };
    let (w, d, amax) = (
        profile.rect_width,
        profile.rect_depth,
        profile.greatest_area as i128,
    );
    let mut shape = ShapeScratch::default();
    let mut rect = RectScratch::default();
    let mut scratch = CutScratch::default();
    let (ob, long) = match how {
        Replay::LongestEdge => {
            // the frame of the piece's longest street edge, turned into the first quadrant;
            // attempt 0 cuts square to it
            let n = points.len();
            let e = (0..n)
                .filter(|&i| is_street(ring.tags[i]))
                .max_by_key(|&i| len2(sub(points[(i + 1) % n], points[i])))
                .unwrap();
            let mut u = sub(points[(e + 1) % n], points[e]);
            let mut turns = 0;
            while !(u[0] > 0 && u[1] >= 0) {
                u = [-u[1], u[0]];
                turns += 1;
            }
            let along = if turns % 2 == 0 { 0 } else { 1 };
            let mut lo = [i128::MAX; 2];
            let mut hi = [i128::MIN; 2];
            for &p in points {
                for a in 0..2 {
                    lo[a] = lo[a].min(axis_value(u, a, p));
                    hi[a] = hi[a].max(axis_value(u, a, p));
                }
            }
            (OrientedBox { u, lo, hi }, along)
        }
        _ => {
            let b = oriented_box(points, &mut shape).unwrap();
            (b, b.long_axis())
        }
    };
    let area = twice_area(points);
    eprintln!(
        "Q1_BOX piece {} m2, frontage {:.1} m, box u {:?} extents {:.1} x {:.1} m, long axis {}",
        area / 2_000_000,
        frontage(&ring) as f64 / 1000.0,
        ob.u,
        (ob.hi[0] - ob.lo[0]) as f64 / (len2(ob.u) as f64).sqrt() / 1000.0,
        (ob.hi[1] - ob.lo[1]) as f64 / (len2(ob.u) as f64).sqrt() / 1000.0,
        long
    );
    let mut out = Vec::new();
    for attempt in 0..2u64 {
        let axis = if attempt == 0 { long } else { 1 - long };
        let (lo, hi) = (ob.lo[axis], ob.hi[axis]);
        let hv = ((mix(key ^ mix(0x7B0C + attempt)) >> 16) & 0xFFFF) as i128;
        let hashed =
            lo + ((hi - lo) * (65_536_000 + 1_000 * (hv - 32_768))).div_euclid(131_072_000);
        let limit = 1_000 * 1_000 * len2(ob.u);
        let snap = (points.iter())
            .map(|&p| axis_value(ob.u, axis, p))
            .filter(|&t| (t - hashed) * (t - hashed) <= limit && t > lo && t < hi)
            .min_by_key(|&t| ((t - hashed).abs(), t));
        let mut places: Vec<(i128, &str)> = Vec::new();
        if let Some(t) = snap {
            places.push((t, "snapped"));
        }
        if snap != Some(hashed) {
            places.push((hashed, "hashed"));
        }
        let first = places.len();
        for (e, name) in [(4, "4/8"), (3, "3/8"), (5, "5/8")] {
            let t = lo + ((hi - lo) * e).div_euclid(8);
            if !places.iter().any(|p| p.0 == t) {
                places.push((t, name));
            }
        }
        let mut given_up = false;
        for (ci, &(tc, name)) in places.iter().enumerate() {
            if ci >= first && given_up && how != Replay::EveryPlace {
                eprintln!(
                    "Q1_BOX   attempt {attempt} {name}: not tried (a street refusal gave the axis up)"
                );
                continue;
            }
            let at = (tc - lo) as f64 / (hi - lo) as f64;
            let Some(kids) = cut_along_line(
                std::slice::from_ref(&ring),
                &edges,
                ob.u,
                axis,
                tc,
                &mut scratch,
            ) else {
                eprintln!("Q1_BOX   attempt {attempt} {name} at {at:.3}: the cut cannot be made");
                out.push("not made".to_string());
                continue;
            };
            let mut why = "passes".to_string();
            for (k, kid) in kids.iter().enumerate() {
                let outer = &kid.rings[0];
                let kid_area: i128 = kid.rings.iter().map(|r| twice_area(&r.points)).sum();
                let front: Vec<bool> = outer.tags.iter().map(|&t| is_street(t)).collect();
                let f = frontage(outer);
                let reason = if f < w {
                    Some(format!(
                        "street: kid {k} frontage {:.1} m < W",
                        f as f64 / 1000.0
                    ))
                } else if kid_area < 2 * i128::from(w) * i128::from(d) {
                    Some(format!("street: kid {k} area under W x D"))
                } else if rect_fit(&outer.points, &front, w, d, &mut rect).is_none() {
                    Some(format!(
                        "street: kid {k} ({} m2, frontage {:.1} m) holds no building rectangle",
                        kid_area / 2_000_000,
                        f as f64 / 1000.0
                    ))
                } else if kid_area <= 2 * amax
                    && oriented_box(&outer.points, &mut shape).is_some_and(|b| b.longer_than(4_000))
                {
                    Some(format!("shape: kid {k} longer than 4 x its width"))
                } else if kid_area <= 2 * amax
                    && is_thin(
                        &outer.points,
                        oriented_box(&outer.points, &mut shape).unwrap().u,
                        w.min(d),
                        &mut shape,
                    )
                {
                    Some(format!("shape: kid {k} thin"))
                } else if (0..outer.points.len()).any(|i| {
                    kid.cut_ends.contains(&outer.points[i]) && sharp_corner_at(&outer.points, i)
                }) {
                    Some(format!("shape: kid {k} a sharp corner at a cut end"))
                } else {
                    None
                };
                if let Some(r) = reason {
                    given_up |= r.starts_with("street");
                    why = r;
                    break;
                }
            }
            let ends: Vec<Point> = kids
                .iter()
                .flat_map(|k| k.cut_ends.iter().copied())
                .collect();
            eprintln!(
                "Q1_BOX   attempt {attempt} {name} at {at:.3}: {} kids, ends {}: {why}",
                kids.len(),
                ms(block, &ends)
            );
            out.push(why);
        }
    }
    out
}

/// How [`explain_box`] replays a piece: as the split does; with every place of each axis tried
/// whatever the refusals before it (the effect of trying the further places after a street
/// refusal); or square to the piece's longest street edge instead of across its smallest
/// rectangle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Replay {
    AsBuilt,
    EveryPlace,
    LongestEdge,
}

/// The box split's leaf that became free parcel `index` of `cut`: its part, the node's key.
pub(super) fn leaf_of(cut: &FrontageCut, index: usize) -> (&CutPart, u64) {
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

/// Rows 4, 5, 6, 9 and 10 of the review: why the box split cut the named industrial parcels
/// no further (parcels 1, 7, 15, 20, 52, 55, 58 of the player's drawing), each candidate cut
/// replayed; and the tree's path to each.
#[test]
#[ignore = "the review's probe (round Q1)"]
fn why_the_box_split_stopped() {
    for n in [1usize, 7, 15, 20, 52, 55, 58, 59, 60] {
        let (t, cut, index) = numbered(n);
        let (part, key) = leaf_of(&cut, index);
        let tree = part.tree.as_ref().unwrap();
        let polygon = &cut.parcels[index].polygon;
        eprintln!(
            "Q1_BOX parcel {n} of block {}: {} vertices, {} m2; its part {} of the cut's parts, tree of {} nodes, the leaf at depth {}",
            t.block.input.key,
            polygon.len(),
            twice_area(polygon) / 2_000_000,
            cut.parts
                .iter()
                .position(|p| std::ptr::eq(p, part))
                .unwrap(),
            tree.tree.len(),
            {
                let mut depth = 0;
                let mut at = tree.tree.iter().position(|x| x.key == key).unwrap();
                while let Some(p) = tree.tree[at].parent {
                    depth += 1;
                    at = p as usize;
                }
                depth
            }
        );
        eprintln!("Q1_BOX   outline {}", ms(&t.block, polygon));
        explain_box(
            &part.block,
            &t.block,
            polygon,
            key,
            &part.cut.profile(),
            Replay::AsBuilt,
        );
        if n == 20 {
            eprintln!("Q1_BOX parcel 20 with every place tried:");
            explain_box(
                &part.block,
                &t.block,
                polygon,
                key,
                &part.cut.profile(),
                Replay::EveryPlace,
            );
        }
        // the cuts that made the leaf: each ancestor replayed, then square to its longest
        // street edge
        let mut at = tree.tree.iter().find(|x| x.key == key).unwrap();
        while let Some(parent) = at.parent.map(|p| &tree.tree[p as usize]) {
            eprintln!(
                "Q1_BOX   an ancestor, {} m2: {}",
                twice_area(&parent.polygon) / 2_000_000,
                ms(&t.block, &parent.polygon)
            );
            explain_box(
                &part.block,
                &t.block,
                &parent.polygon,
                parent.key,
                &part.cut.profile(),
                Replay::AsBuilt,
            );
            eprintln!("Q1_BOX   the same, square to its longest street edge:");
            explain_box(
                &part.block,
                &t.block,
                &parent.polygon,
                parent.key,
                &part.cut.profile(),
                Replay::LongestEdge,
            );
            at = parent;
        }
    }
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
pub(super) struct Measures {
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
    pub(super) beside_zoned: (u64, f64),
    pub(super) failed: u64,
}

impl Measures {
    pub(super) fn add(&mut self, o: &Measures) {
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

    pub(super) fn line(&self) -> String {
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

fn has_spike(p: &[Point]) -> bool {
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
fn twice_area_behind(polygon: &[Point], front: &[bool], depth: i64) -> Option<i128> {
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
pub(super) struct Causes {
    pub(super) beyond: u64,
    pub(super) other_cut: u64,
    pub(super) corner: u64,
    pub(super) arm: u64,
    pub(super) oversized: u64,
}

impl Causes {
    fn add(&mut self, o: &Causes) {
        self.beyond += o.beyond;
        self.other_cut += o.other_cut;
        self.corner += o.corner;
        self.arm += o.arm;
        self.oversized += o.oversized;
    }

    fn line(&self) -> String {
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
pub(super) fn causes(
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

/// Round S3's measure by cause: each box-split parcel of the town that lies behind its reach
/// (the sweep's *behind*) with its drawing's number and the rule that put it there, and the
/// counts by cause on the town, the town with bends and the benchmark city (when
/// `PARCEL_CITY_ROADS` names its roads) under city, shops and industry cut whole.
#[test]
#[ignore = "the review's probe (round S3); PARCEL_CITY_ROADS names the benchmark city's roads"]
fn the_causes_of_behind() {
    use super::sweeps::{game_blocks, zoning_by};
    use rayon::prelude::*;
    let mut first = 0;
    let mut all = Causes::default();
    for t in town() {
        let cut = cut_block(&t.block, &t.zoning).unwrap();
        let c = causes(&t.block, &cut, |i, why, share, m2| {
            let key = free_parcel_key(t.block.input.key, &cut.parcels[i].polygon);
            let number = (t.keys.iter().position(|&k| k == key))
                .map_or("new".to_string(), |x| (first + x).to_string());
            // the leaf's depth in its tree: 0 for a root (the block, a region or a piece of a
            // hole cut), which no test of a cut's pieces judged
            let (part, key) = leaf_of(&cut, i);
            let tree = &part.tree.as_ref().unwrap().tree;
            let mut at = tree.iter().position(|x| x.key == key).unwrap();
            let mut depth = 0;
            while let Some(p) = tree[at].parent {
                depth += 1;
                at = p as usize;
            }
            eprintln!(
                "S3_CAUSE town block {} parcel {number} ({m2} m2, at {}, depth {depth}): {why}, {share} % behind",
                t.block.input.key,
                m(&t.block, cut.parcels[i].polygon[0])
            );
        });
        all.add(&c);
        first += t.keys.len();
    }
    eprintln!("S3_CAUSE the town: {}", all.line());
    let whole: [(&str, super::sweeps::Pattern); 3] = [
        ("city whole", |_, l| vec![(0, l, 1)]),
        ("shops whole", |_, l| vec![(0, l, 2)]),
        ("industry whole", |_, l| vec![(0, l, 3)]),
    ];
    for (set, blocks) in game_blocks() {
        for &(label, pattern) in &whole {
            let parts: Vec<(Causes, [u32; 4], [u32; 11])> = crate::thread_pools::install(|| {
                (blocks.blocks.par_iter())
                    .filter_map(|b| {
                        let z = zoning_by(b, pattern);
                        let cut = cut_block(b, &z)?;
                        // the box split's counters: cuts, test 7's overlays, cuts taken
                        // although test 7 refused them, candidates made and tested; and the
                        // pieces by the candidates they tried (round B3)
                        let mut counts = [0; 4];
                        let mut tried = [0; 11];
                        for s in cut.parts.iter().filter_map(|p| p.tree.as_ref()) {
                            counts[0] += s.stats.cuts;
                            counts[1] += s.stats.behind_overlays;
                            counts[2] += s.stats.behind_taken;
                            counts[3] += s.stats.tested;
                            (0..11).for_each(|k| tried[k] += s.stats.tried[k]);
                        }
                        Some((causes(b, &cut, |_, _, _, _| {}), counts, tried))
                    })
                    .collect()
            });
            let mut all = Causes::default();
            let mut counts = [0; 4];
            let mut tried = [0u32; 11];
            for (c, n, t) in &parts {
                all.add(c);
                (0..4).for_each(|k| counts[k] += n[k]);
                (0..11).for_each(|k| tried[k] += t[k]);
            }
            // the median, the 95th percentile and the greatest of the candidates a piece tried
            let pieces: u32 = tried.iter().sum();
            let at = |share: u32| {
                let mut seen = 0;
                (0..11)
                    .find(|&k| {
                        seen += tried[k];
                        seen * 100 >= share * pieces
                    })
                    .unwrap_or(0)
            };
            let most = (0..11).rev().find(|&k| tried[k] > 0).unwrap_or(0);
            eprintln!(
                "S3_CAUSE {set}, {label}: {} | cuts {}, test 7's overlays {}, taken refused {} | tested {}, pieces {pieces}, tried median {} 95th {} most {most}, by count {tried:?}",
                all.line(),
                counts[0],
                counts[1],
                counts[2],
                counts[3],
                at(50),
                at(95)
            );
        }
    }
}

// The first edge of `p` that is a slanted side by [`Measures`]: an edge of 3 m or more, not
// frontage (`flags`), leaving an end of a frontage run more than 10 degrees off square to the
// frontage edge it leaves. Returns the edge and the frontage edge.
fn slanted_side_edge(p: &[Point], flags: &[bool]) -> Option<(usize, usize)> {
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
pub(super) fn measure(block: &RoadBlock, zoning: &BlockZoning, cut: &FrontageCut) -> Measures {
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

/// The sweep of the review on the player's town: the measures of its ten blocks, block by
/// block, and the pieces in no parcel listed.
#[test]
#[ignore = "the review's probe (round Q1)"]
fn the_sweep_on_the_town() {
    let mut all = Measures::default();
    for t in town() {
        let cut = cut_block(&t.block, &t.zoning).unwrap();
        let ms = measure(&t.block, &t.zoning, &cut);
        eprintln!("Q1_SWEEP town block {}: {}", t.block.input.key, ms.line());
        all.add(&ms);
    }
    eprintln!("Q1_SWEEP the town: {}", all.line());
}

/// The sweep of the review on the block maker's sets (the layouts, the town with bends, and the
/// benchmark city when `PARCEL_CITY_ROADS` names its roads): every block zoned whole with each
/// cut's least land use, then alternate sides houses and shops (the patterns of 20.12).
#[test]
#[ignore = "the review's probe (round Q1); PARCEL_CITY_ROADS names the benchmark city's roads"]
fn the_sweep_on_the_game_sets() {
    use super::sweeps::{PATTERNS, game_blocks, zoning_by};
    use rayon::prelude::*;
    let whole: [(&str, super::sweeps::Pattern); 4] = [
        ("houses whole", |_, l| vec![(0, l, 0)]),
        ("city whole", |_, l| vec![(0, l, 1)]),
        ("shops whole", |_, l| vec![(0, l, 2)]),
        ("industry whole", |_, l| vec![(0, l, 3)]),
    ];
    let patterns: Vec<(&str, super::sweeps::Pattern)> =
        whole.into_iter().chain([PATTERNS[3]]).collect();
    for (set, blocks) in game_blocks() {
        for &(label, pattern) in &patterns {
            let parts: Vec<Measures> = crate::thread_pools::install(|| {
                (blocks.blocks.par_iter())
                    .filter_map(|b| {
                        let z = zoning_by(b, pattern);
                        let cut = cut_block(b, &z)?;
                        Some(measure(b, &z, &cut))
                    })
                    .collect()
            });
            let mut all = Measures::default();
            parts.iter().for_each(|x| all.add(x));
            eprintln!(
                "Q1_SWEEP {set} ({} blocks), {label}: {}",
                blocks.blocks.len(),
                all.line()
            );
        }
    }
}

// The frontage, in millimetres, of `polygon` on the street edges of `copy`.
fn frontage_mm(copy: &Block, polygon: &[Point]) -> i64 {
    let mut flags = Vec::new();
    frontage_flags(copy, polygon, &mut flags);
    let n = polygon.len();
    (0..n)
        .filter(|&i| flags[i])
        .map(|i| round_len(len2(sub(polygon[(i + 1) % n], polygon[i]))))
        .sum()
}

/// Rows 1, 2 and 7 of the review (houses): the strips' legs and counts on the houses' copy of
/// each block, the land left in no parcel with its frontage and whether the building rectangle
/// fits it alone and joined to its neighbour parcel, and the strips run again with one value of
/// the profile changed at a time, to name the rule that leaves each piece.
#[test]
#[ignore = "the review's probe (round Q1)"]
fn why_the_strips_left_land() {
    use crate::simulation::parcels::rect::{RectScratch, rect_fit};
    use crate::simulation::parcels::strips::{legs, strips_with_stats};
    use crate::simulation::parcels::types::Profile;
    for (row, key, neighbours) in [
        (1, 9_803_278_104_162_940_139u64, &[38usize, 39][..]),
        (2, 16_195_475_938_219_044_074, &[81, 82, 90][..]),
        (7, 12_307_458_551_051_783_451, &[64, 65, 66][..]),
    ] {
        let (t, cut) = town_cut(key);
        let record = &cut.cuts[0];
        let copy = &record.copy;
        let profile = record.cut.profile();
        let leg = legs(copy, &profile);
        let (parcels, stats) = strips_with_stats(copy, &profile);
        eprintln!(
            "Q1_STRIPS row {row}, block {key}: {} parcels, {stats:?}",
            parcels.len()
        );
        let o = copy.outline();
        for (e, &leg_of) in leg.iter().enumerate() {
            if copy.edge_kinds()[e] == EdgeKind::Street {
                let (a, b) = copy.edge(e);
                eprintln!(
                    "Q1_STRIPS   edge {e} side {} leg {} {} -> {} ({:.1} m)",
                    copy.edge_sides()[e],
                    leg_of,
                    m(&t.block, a),
                    m(&t.block, b),
                    round_len(len2(sub(b, a))) as f64 / 1000.0
                );
            }
        }
        let first = town()
            .iter()
            .take_while(|x| x.block.input.key != key)
            .map(|x| x.keys.len())
            .sum::<usize>();
        let mut rect = RectScratch::default();
        let mut flags = Vec::new();
        for u in unparcelled(&t.block, &t.zoning, &cut).unwrap() {
            if u.twice_area < 20_000_000 {
                continue;
            }
            frontage_flags(copy, &u.outer, &mut flags);
            let fits = rect_fit(
                &u.outer,
                &flags,
                profile.rect_width,
                profile.rect_depth,
                &mut rect,
            )
            .is_some();
            eprintln!(
                "Q1_STRIPS   unparcelled {:?}, {:.1} m2, frontage {:.1} m, the rectangle fits: {fits}; {}",
                u.why,
                u.twice_area as f64 / 2.0e6,
                frontage_mm(copy, &u.outer) as f64 / 1000.0,
                ms(&t.block, &u.outer)
            );
            for &nb in neighbours {
                let other = &cut.parcels[nb - first].polygon;
                let union = difference(o[0], &[u.outer.clone(), other.clone()], &[]).unwrap();
                if union.len() != 1 {
                    continue;
                }
                let joined = &union[0].outer;
                frontage_flags(copy, joined, &mut flags);
                let fits = rect_fit(
                    joined,
                    &flags,
                    profile.rect_width,
                    profile.rect_depth,
                    &mut rect,
                )
                .is_some();
                eprintln!(
                    "Q1_STRIPS     joined to parcel {nb} ({:.1} m of frontage alone): frontage {:.1} m (twice the greatest width {:.1} m), the rectangle fits: {fits}",
                    frontage_mm(copy, other) as f64 / 1000.0,
                    frontage_mm(copy, joined) as f64 / 1000.0,
                    2.0 * profile.greatest_width as f64 / 1000.0
                );
            }
        }
        type Change = fn(&mut Profile);
        let variants: [(&str, Change); 4] = [
            ("greatest width 60 m", |p| p.greatest_width = 60_000),
            ("rectangle depth 18 m", |p| p.rect_depth = 18_000),
            ("depth 45 m", |p| p.depth = 45_000),
            ("depth 35 m", |p| p.depth = 35_000),
        ];
        for (name, change) in variants {
            let mut p = profile;
            change(&mut p);
            let (v, s) = strips_with_stats(copy, &p);
            let area: i128 = v.iter().map(|x| twice_area(&x.polygon)).sum();
            eprintln!(
                "Q1_STRIPS   variant {name}: {} parcels, {:.0} m2, unbuilt {}, joins {}, last resorts {}",
                v.len(),
                area as f64 / 2.0e6,
                s.unbuilt,
                s.joins,
                s.last_resorts
            );
        }
        let area: i128 = parcels.iter().map(|x| twice_area(&x.polygon)).sum();
        eprintln!("Q1_STRIPS   as built: {:.0} m2", area as f64 / 2.0e6);
    }
}

/// Rows 1, 2 and 7 of the review: the skeleton's walls of the houses' copy near each oddity
/// (world metres), with the outline edges whose faces they part.
#[test]
#[ignore = "the review's probe (round Q1)"]
fn the_walls_near_the_house_oddities() {
    use crate::simulation::parcels::strips::tests::skeleton_walls;
    for (row, key, b) in [
        (
            1,
            9_803_278_104_162_940_139u64,
            [2885.0, -8812.0, 2976.0, -8745.0],
        ),
        (
            2,
            16_195_475_938_219_044_074,
            [2895.0, -8575.0, 2966.0, -8515.0],
        ),
        (
            7,
            12_307_458_551_051_783_451,
            [2980.0, -8892.0, 3075.0, -8815.0],
        ),
    ] {
        let (t, cut) = town_cut(key);
        let copy = &cut.cuts[0].copy;
        let o = t.block.origin;
        let w = |p: [f64; 2]| [(p[0] + o[0] as f64) / 1000.0, (p[1] + o[1] as f64) / 1000.0];
        let inside = |p: [f64; 2]| p[0] >= b[0] && p[0] <= b[2] && p[1] >= b[1] && p[1] <= b[3];
        for (p, q, f, g) in skeleton_walls(copy, &cut.cuts[0].cut.profile()) {
            let (p, q) = (w(p), w(q));
            if inside(p) || inside(q) {
                eprintln!(
                    "Q1_WALL row {row}: ({:.1}, {:.1}) -> ({:.1}, {:.1}) faces {} | {}",
                    p[0],
                    p[1],
                    q[0],
                    q[1],
                    if f == usize::MAX { -1 } else { f as i64 },
                    if g == usize::MAX { -1 } else { g as i64 }
                );
            }
        }
    }
}

/// Row 4's proposed fix measured on its block: the industry copy of block
/// `1436720246834396694` cut by the box split whole, as the reach rule would give it if the
/// 11.7 m strip beyond reach were land of the root (a hole thinner than the profile's depth
/// given back): its parcels, their areas, frontage and share behind their own frontage's
/// reach, against the parcels the save holds.
#[test]
#[ignore = "the review's probe (round Q1)"]
fn row_4_with_the_thin_hole_given_back() {
    use crate::simulation::parcels::box_split::box_split;
    let (t, cut) = town_cut(1_436_720_246_834_396_694);
    let record = &cut.cuts[0];
    let profile = record.cut.profile();
    let mut flags = Vec::new();
    for (name, parcels) in [
        (
            "as the save holds them",
            cut.parcels[..cut.free as usize].to_vec(),
        ),
        ("the copy cut whole", box_split(&record.copy, &profile)),
    ] {
        eprintln!("Q1_ROW4 {name}: {} parcels", parcels.len());
        for p in &parcels {
            frontage_flags(&record.copy, &p.polygon, &mut flags);
            let area = twice_area(&p.polygon);
            let behind = twice_area_behind(&p.polygon, &flags, APRON_DEPTH_MM + 5_000).unwrap();
            eprintln!(
                "Q1_ROW4   {} m2, {} vertices, frontage {:.1} m, behind its reach {} %, spike {}: {}",
                area / 2_000_000,
                p.polygon.len(),
                frontage_mm(&record.copy, &p.polygon) as f64 / 1000.0,
                behind * 100 / area,
                has_spike(&p.polygon),
                ms(&t.block, &p.polygon)
            );
        }
    }
}

// The reader of the land in no parcel (`unparcelled`, round Q1) on the worked example 2 of
// section 20.3 (houses along the south street, shops along the east, the west and north
// unzoned): the parcels and the pieces tile the block, and the land before the unzoned curb is
// said to be so. Since round U5 the houses' corner parcel takes the strip along the east curb
// (a run's corner, section 7.3 step 2): no piece of the houses' claim fronts the shops' curb.
#[test]
fn the_land_in_no_parcel_tiles_the_block_with_the_parcels() {
    let block = closed_at(&super::rounded_block(160_000, 120_000), [0, 0]);
    let lengths = side_lengths(&Block::new(&block.input).unwrap());
    let z = super::zoning(
        4,
        &[
            (0, 0, lengths[0], LineValue::Land(LandUse::ResidentialLow)),
            (1, 0, lengths[1], LineValue::Land(LandUse::CommercialLow)),
        ],
    );
    let cut = cut_block(&block, &z).unwrap();
    let pieces = unparcelled(&block, &z, &cut).unwrap();
    let parcels: i128 = cut.parcels.iter().map(|p| twice_area(&p.polygon)).sum();
    let left: i128 = pieces.iter().map(|u| u.twice_area).sum();
    let whole = twice_area(&block.input.outline);
    assert!(
        (parcels + left - whole).abs() <= 2_000,
        "{parcels} + {left} against {whole}"
    );
    let houses = Cut::of(LandUse::ResidentialLow);
    assert!(
        !pieces
            .iter()
            .any(|u| u.why == Leftover::Left(houses) && u.fronts.zoned_mm >= 1_000),
        "the east curb's strip is the corner parcel's: {:?}",
        pieces.iter().map(|u| (u.why, u.fronts)).collect::<Vec<_>>()
    );
    assert!(
        pieces
            .iter()
            .any(|u| u.why == Leftover::Unzoned && u.fronts.unzoned_mm > 0)
    );
}

// `polygon` (a piece of `part`) as a block of its own: each edge on a street edge of the part a
// street edge, every run of them a side, every other edge land.
fn as_block(part: &Block, polygon: &[Point], key: u64) -> Option<Block> {
    use crate::simulation::parcels::box_split::cut::TAG_CUT;
    let tags = tags_of(part, polygon);
    let n = polygon.len();
    let street: Vec<bool> = (0..n)
        .map(|i| tags[i] != TAG_CUT && part.edge_kinds()[tags[i] as usize] == EdgeKind::Street)
        .collect();
    let first = (0..n).find(|&i| !street[i])?;
    let (mut edge_side, mut sides) = (vec![NO_SIDE; n], Vec::new());
    for k in 1..=n {
        let i = (first + k) % n;
        if !street[i] {
            continue;
        }
        if !street[(i + n - 1) % n] {
            sides.push(StreetSide {
                start_key: key ^ i as u64,
                end_key: key ^ (i as u64) << 8,
                dead_end: false,
            rim: None,
            });
        }
        edge_side[i] = (sides.len() - 1) as u32;
    }
    Block::new(&BlockInput {
        corners: Vec::new(),
        key,
        outline: polygon.to_vec(),
        edge_kind: (0..n)
            .map(|i| {
                if street[i] {
                    EdgeKind::Street
                } else {
                    EdgeKind::Land
                }
            })
            .collect(),
        edge_side,
        sides,
        built: Vec::new(),
    })
    .ok()
}

/// Row 5's proposed fix illustrated: parcel 20's root cut at the middle of its long axis (the
/// place the split gave up after its hashed place made three pieces), and each half cut by the
/// box split as a root of its own (its keys are not the tree's, so the places are an example of
/// the sizes, not the fix's exact product).
#[test]
#[ignore = "the review's probe (round Q1)"]
fn row_5_with_the_middle_place_tried() {
    use crate::simulation::parcels::box_split::box_split;
    use crate::simulation::parcels::box_split::cut::{CutScratch, Ring, cut_along_line};
    use crate::simulation::parcels::box_split::shape::{ShapeScratch, oriented_box};
    let (t, cut, index) = numbered(20);
    let (part, key) = leaf_of(&cut, index);
    let points = &cut.parcels[index].polygon;
    let ob = oriented_box(points, &mut ShapeScratch::default()).unwrap();
    let axis = ob.long_axis();
    let tc = ob.lo[axis] + (ob.hi[axis] - ob.lo[axis]) * 4 / 8;
    let edges: Vec<(Point, Point)> = (0..part.block.outline().len())
        .map(|e| part.block.edge(e))
        .collect();
    let ring = Ring {
        points: points.clone(),
        tags: tags_of(&part.block, points),
    };
    let kids = cut_along_line(&[ring], &edges, ob.u, axis, tc, &mut CutScratch::default()).unwrap();
    let profile = part.cut.profile();
    let mut flags = Vec::new();
    for (k, kid) in kids.iter().enumerate() {
        let half = as_block(&part.block, &kid.rings[0].points, key ^ k as u64).unwrap();
        let parcels = box_split(&half, &profile);
        eprintln!(
            "Q1_ROW5 half {k}, {} m2: {} parcels",
            twice_area(half.outline()) / 2_000_000,
            parcels.len()
        );
        for p in &parcels {
            frontage_flags(&half, &p.polygon, &mut flags);
            let area = twice_area(&p.polygon);
            let behind = twice_area_behind(&p.polygon, &flags, APRON_DEPTH_MM + 5_000).unwrap();
            eprintln!(
                "Q1_ROW5   {} m2, {} vertices, frontage {:.1} m, behind {} %: {}",
                area / 2_000_000,
                p.polygon.len(),
                frontage_mm(&half, &p.polygon) as f64 / 1000.0,
                behind * 100 / area,
                ms(&t.block, &p.polygon)
            );
        }
    }
}

// The block point of the world point (`x`, `z`) in metres.
fn at(block: &RoadBlock, x: f64, z: f64) -> Point {
    [
        (x * 1000.0).round() as i64 - block.origin[0],
        (z * 1000.0).round() as i64 - block.origin[1],
    ]
}

// Whether the world point (`x`, `z`) lies strictly inside a free parcel of `cut`.
fn in_a_free_parcel(block: &RoadBlock, cut: &FrontageCut, x: f64, z: f64) -> bool {
    use crate::simulation::parcels::geom::{Place, point_in_polygon};
    let p = at(block, x, z);
    (cut.parcels[..cut.free as usize].iter())
        .any(|q| point_in_polygon(&q.polygon, p) == Place::Inside)
}

/// Fix A (`PARCEL-22`, section 20.24 rows 2, 8 and parcel 65): no land between the rears of two
/// rows. The town's slivers between rows (the 30.4 m2 triangle at 81/82 and the three slits of
/// 0.2 to 0.9 m) are gone, the triangle's land is in a parcel and every parcel is simple.
#[test]
fn fix_a_the_rear_lines_of_two_rows_meet() {
    use crate::simulation::parcels::geom::is_simple;
    let mut slivers = Vec::new();
    for t in town() {
        let cut = cut_block(&t.block, &t.zoning).unwrap();
        for p in &cut.parcels[..cut.free as usize] {
            assert!(is_simple(&p.polygon), "block {}", t.block.input.key);
        }
        let ms = measure(&t.block, &t.zoning, &cut);
        if ms.slivers.0 > 0 {
            slivers.push((t.block.input.key, ms.slivers));
        }
    }
    assert!(slivers.is_empty(), "slivers between rows: {slivers:?}");
    let (t, cut) = town_cut(16_195_475_938_219_044_074);
    assert!(
        in_a_free_parcel(&t.block, &cut, 2926.9, -8556.6),
        "the triangle at 81/82"
    );
}

/// Which of the town's free parcels a rule changed (round S1): the drawing's numbers whose key
/// the cut no longer gives, block by block, with the cut's parcels by count and size (the
/// keys the cut gives now that the save does not hold, with their areas in m2).
#[test]
#[ignore = "the review's probe (round S1)"]
fn which_of_the_towns_parcels_moved() {
    let mut first = 0;
    for t in town() {
        let cut = cut_block(&t.block, &t.zoning).unwrap();
        let free = &cut.parcels[..cut.free as usize];
        let keys: Vec<u64> = (free.iter())
            .map(|p| free_parcel_key(t.block.input.key, &p.polygon))
            .collect();
        let gone: Vec<usize> = (0..t.keys.len())
            .filter(|&i| !keys.contains(&t.keys[i]))
            .map(|i| first + i)
            .collect();
        let new: Vec<i128> = (free.iter().zip(&keys))
            .filter(|(_, k)| !t.keys.contains(k))
            .map(|(p, _)| twice_area(&p.polygon) / 2_000_000)
            .collect();
        eprintln!(
            "S1_MOVED block {}: {} parcels, was {}; changed {gone:?}; new parcels' m2 {new:?}",
            t.block.input.key,
            keys.len(),
            t.keys.len()
        );
        first += t.keys.len();
    }
}

// The free parcels' land of row 5's block in whole square metres (the land outside the hole).
const LAND_OF_ROW_5_M2: i128 = 36_430;

/// Fix D (`PARCEL-25`, section 20.24 row 5): a cut that makes more than two pieces is refused
/// as one that cannot be made, so the box split tries the axis's further places. Parcel 20's
/// land (19,231 m2 round the hole of row 5) is cut to parcels of the block's size. After round
/// S1 one leaf stayed over twice the grain, the L of 5,294 m2 south of the hole; since round S3
/// (fix C) none does: the cut that made the L left it 11 % behind its own frontage's reach, and
/// test 7 of section 8.5 takes another.
#[test]
fn fix_d_parcel_20s_land_is_cut_to_the_grain() {
    use crate::simulation::parcels::geom::{Place, point_in_polygon};
    let (t, cut) = town_cut(1_504_212_986_709_241_524);
    let in_the_l = at(&t.block, 3190.0, -8650.0);
    let mut over = Vec::new();
    for (i, p) in cut.parcels[..cut.free as usize].iter().enumerate() {
        let grain = i128::from(cut.cut_of(i).unwrap().profile().greatest_area);
        let area = twice_area(&p.polygon);
        if area > 4 * grain {
            let place = point_in_polygon(&p.polygon, in_the_l);
            over.push((area / 2_000_000, place == Place::Inside));
        }
    }
    let land: i128 = (cut.parcels[..cut.free as usize].iter())
        .map(|p| twice_area(&p.polygon))
        .sum();
    // round UN2 (`PARCEL-42`): the industry grain sized for the largest factory, 7 (15 before)
    assert_eq!(cut.free, 7, "parcel 20 was one of 8");
    assert_eq!(over, [], "over twice the grain");
    // the block's parcels hold the land they held before the fix, to the square metre
    assert_eq!(land / 2_000_000, LAND_OF_ROW_5_M2);
}

/// Fix E (`PARCEL-24` part E, section 20.24 row 4): a band beyond the reach thinner than the
/// building depth is land of the root. The 11.7 x 95 m strip between parcels 7, 5, 3 and 1 is in
/// parcels, and no parcel goes round it: since round S3 (fix C) the parcels of each street end
/// in it, every one within its own frontage's reach (none of round S1's 86 m deep middle
/// parcels); the hole of row 5 (94 x 101 m, deeper than the building) stays in no parcel, to the
/// square metre.
#[test]
fn fix_e_the_thin_band_of_row_4_is_in_parcels() {
    let (t, cut) = town_cut(1_436_720_246_834_396_694);
    for x in (0..10).map(|k| 3135.0 + 10.0 * k as f64) {
        assert!(in_a_free_parcel(&t.block, &cut, x, -8758.2), "x {x}");
    }
    let mut flags = Vec::new();
    for (i, p) in cut.parcels[..cut.free as usize].iter().enumerate() {
        let c = cut.cut_of(i).unwrap();
        let copy = &cut.cuts.iter().find(|r| r.cut == c).unwrap().copy;
        frontage_flags(copy, &p.polygon, &mut flags);
        let behind = twice_area_behind(&p.polygon, &flags, APRON_DEPTH_MM + 5_000).unwrap();
        assert!(
            behind * 20 <= twice_area(&p.polygon),
            "a parcel reaches behind its reach: {}",
            ms(&t.block, &p.polygon)
        );
    }
    let (t, cut) = town_cut(1_504_212_986_709_241_524);
    let ms5 = measure(&t.block, &t.zoning, &cut);
    assert_eq!(ms5.enclosed.0, 1);
    assert_eq!(ms5.enclosed.1.round(), 7_719.0);
}

/// Fix F (`PARCEL-26`, section 20.24 row 3): needles under a metre leave a large land's
/// outline. The block of parcel 91 as the save holds it, with the block maker's needle drop
/// applied to its outline (its land edges), loses the slit (0.6 x 18 m) and the notch (at the
/// cell's line x = 3072): their land is the parcels', and no parcel of the town has a spike.
#[test]
fn fix_f_parcel_91_has_no_slit_and_no_notch() {
    use crate::simulation::parcels::blocks::needles_dropped;
    let mut spikes = 0;
    for mut t in town() {
        if t.block.input.key == 16_860_431_275_433_979_381 {
            let input = &mut t.block.input;
            let land: Vec<bool> = (input.edge_kind.iter())
                .map(|&k| k == EdgeKind::Land)
                .collect();
            let kept = needles_dropped(&input.outline, &land);
            assert_eq!(
                input.outline.len() - kept.len(),
                6,
                "the slit's four, the notch's two"
            );
            input.outline = kept.iter().map(|&i| input.outline[i]).collect();
            input.edge_kind = kept.iter().map(|&i| input.edge_kind[i]).collect();
            input.edge_side = kept.iter().map(|&i| input.edge_side[i]).collect();
            let cut = cut_block(&t.block, &t.zoning).unwrap();
            assert!(
                in_a_free_parcel(&t.block, &cut, 3067.81, -8438.20),
                "the slit"
            );
            assert!(
                in_a_free_parcel(&t.block, &cut, 3070.56, -8463.60),
                "the notch"
            );
        }
        let cut = cut_block(&t.block, &t.zoning).unwrap();
        let ms = measure(&t.block, &t.zoning, &cut);
        spikes += ms.spikes[0] + ms.spikes[1];
    }
    assert_eq!(spikes, 0);
}

/// The town's parcels with a slanted side (round S2, fix G): each with its drawing's number
/// (`new` where the save holds no such key), area, the slanted edge and the frontage edge it
/// leaves (world metres) and its angle off square in degrees.
#[test]
#[ignore = "the review's probe (round S2)"]
fn the_slanted_sides_of_the_town() {
    let mut first = 0;
    let mut flags = Vec::new();
    for t in town() {
        let cut = cut_block(&t.block, &t.zoning).unwrap();
        for (index, parcel) in cut.parcels[..cut.free as usize].iter().enumerate() {
            let c = cut.cut_of(index).unwrap();
            let copy = &cut.cuts.iter().find(|r| r.cut == c).unwrap().copy;
            let p = &parcel.polygon;
            frontage_flags(copy, p, &mut flags);
            let Some((i, j)) = slanted_side_edge(p, &flags) else {
                continue;
            };
            let n = p.len();
            let key = free_parcel_key(t.block.input.key, p);
            let number = (t.keys.iter().position(|&k| k == key))
                .map_or("new".to_string(), |x| (first + x).to_string());
            let (e, g) = (sub(p[(i + 1) % n], p[i]), sub(p[(j + 1) % n], p[j]));
            let theta = (cross(e, g) as f64)
                .abs()
                .atan2(dot(e, g) as f64)
                .to_degrees();
            eprintln!(
                "S2_SLANT block {} parcel {number} ({} m2, {:?}): side {} off square {:.1} deg, leaving {}",
                t.block.input.key,
                twice_area(p) / 2_000_000,
                c.profile().method,
                ms(&t.block, &[p[i], p[(i + 1) % n]]),
                (90.0 - theta).abs(),
                ms(&t.block, &[p[j], p[(j + 1) % n]]),
            );
        }
        first += t.keys.len();
    }
}

// A point inside each of parcels 52, 58, 59 and 60 of the drawing (world metres), all in
// block `11323658880052432725` (rows 6 and 10 of the review).
const ROW_10_PARCELS: [(usize, f64, f64); 4] = [
    (52, 3125.0, -9010.0),
    (58, 3190.0, -8860.0),
    (59, 3240.0, -8870.0),
    (60, 3280.0, -8870.0),
];

// The slanted sides the town keeps after fix G (section 20.24 row 10, round S2's as-built
// section): the first point of each slanted edge (world metres) and why it is not square. Round
// U2b (`PARCEL-39`, 20.32) keys a copy of open land's run ends by their world points, which
// moves the strips' widths: two of row 10's went, six came (sixteen, twelve before). Round UN2
// (`PARCEL-42`) sizes the industry grain for the largest factory: eight went with the industry
// parcels they were cut in, two came (ten).
const SLANTED_SIDES_LEFT: [(f64, f64, &str); 10] = [
    (
        3165.6,
        -8531.5,
        "row 5: the hole cut's line x = 3165.6 (3.6)",
    ),
    (
        3165.6,
        -8469.4,
        "row 5: the hole cut's line x = 3165.6 (3.6)",
    ),
    (
        3230.7,
        -8684.7,
        "row 5: streets 72.2 degrees apart, square to the east",
    ),
    (
        3216.3,
        -8622.9,
        "since round UN2: the industry grain sized for the largest factory (`PARCEL-42`); cause not read",
    ),
    (
        3147.7,
        -8833.2,
        "row 10: since round U2b: the strips' widths by the world keys of a copy of open land; cause not read",
    ),
    (
        3219.7,
        -8839.0,
        "row 10: since round U2b: the strips' widths by the world keys of a copy of open land; cause not read",
    ),
    (
        3012.9,
        -8667.1,
        "78: streets 79.8 degrees apart, square to the other",
    ),
    (
        3005.7,
        -8593.5,
        "80: streets 79.8 degrees apart, square to the other",
    ),
    (
        3072.0,
        -8464.6,
        "91: the block's own edge at the cell line x = 3072",
    ),
    (
        3153.7,
        -8894.4,
        "since round UN2: the industry grain sized for the largest factory (`PARCEL-42`); cause not read",
    ),
];

// Whether the block point `p` is the first point of a slanted side the town keeps.
fn a_named_slanted_side(block: &RoadBlock, p: Point) -> bool {
    SLANTED_SIDES_LEFT.iter().any(|&(x, z, _)| {
        let d = sub(p, at(block, x, z));
        d[0].abs() <= 100 && d[1].abs() <= 100
    })
}

// Whether edge `e` of free parcel `i`'s polygon `p` lies on a chord of a cut at an outer street
// corner (`PARCEL-80`, rule 5): a land edge along the bisector, not square to a street by rule,
// within a rounding of the chord's line (a cut's end on it is rounded inward).
fn on_a_chord(cut: &FrontageCut, i: usize, p: &[Point], e: usize) -> bool {
    let part = &cut.parts[cut.parts.partition_point(|q| q.first as usize <= i) - 1];
    let (u, v) = (p[e], p[(e + 1) % p.len()]);
    part.chords.iter().any(|&c| {
        let (a, b) = part.block.edge(c as usize);
        let d = sub(b, a);
        [u, v].iter().all(|&q| {
            let x = cross(d, sub(q, a));
            x * x <= 4 * len2(d)
        })
    })
}

/// Fix G (`PARCEL-27`, section 20.24 rows 6 and 10): a piece whose rectangle lies more than 10
/// degrees off every street edge of `W` or more is cut square to its longest street edge.
/// The land of parcels 52, 58, 59 and 60 lies in parcels whose sides are square to a street or
/// named (since round U2b 58, 59 and 60 lie in parcels with a named slanted side; a side 10.2
/// degrees off its own street where the block's two streets meet at 79.8 degrees is named), and
/// the town keeps ten slanted sides (sixteen before round UN2, twelve before round U2b, 18 after
/// round S1, 13 before it), each named. A side along a chord of a cut at an outer street corner
/// runs along the corner's bisector and is exempt (`PARCEL-80`, round P80-L3; the town's
/// fixture carries no corner mark, so none is cut).
#[test]
fn fix_g_cuts_run_square_to_a_street() {
    use crate::simulation::parcels::geom::{Place, point_in_polygon};
    let (t, cut) = town_cut(11_323_658_880_052_432_725);
    let mut flags = Vec::new();
    for (n, x, z) in ROW_10_PARCELS {
        let p = at(&t.block, x, z);
        let i = (0..cut.free as usize)
            .find(|&i| point_in_polygon(&cut.parcels[i].polygon, p) == Place::Inside)
            .unwrap_or_else(|| panic!("parcel {n}'s land in no parcel"));
        let c = cut.cut_of(i).unwrap();
        let copy = &cut.cuts.iter().find(|r| r.cut == c).unwrap().copy;
        let polygon = &cut.parcels[i].polygon;
        frontage_flags(copy, polygon, &mut flags);
        if let Some((e, _)) = slanted_side_edge(polygon, &flags)
            && !on_a_chord(&cut, i, polygon, e)
        {
            assert!(
                a_named_slanted_side(&t.block, polygon[e]),
                "parcel {n}'s land: {}",
                ms(&t.block, polygon)
            );
        }
    }
    let mut left = Vec::new();
    for t in town() {
        let cut = cut_block(&t.block, &t.zoning).unwrap();
        for (i, parcel) in cut.parcels[..cut.free as usize].iter().enumerate() {
            let c = cut.cut_of(i).unwrap();
            let copy = &cut.cuts.iter().find(|r| r.cut == c).unwrap().copy;
            frontage_flags(copy, &parcel.polygon, &mut flags);
            if let Some((e, _)) = slanted_side_edge(&parcel.polygon, &flags)
                && !on_a_chord(&cut, i, &parcel.polygon, e)
            {
                let named = a_named_slanted_side(&t.block, parcel.polygon[e]);
                left.push((m(&t.block, parcel.polygon[e]), named));
            }
        }
    }
    assert_eq!(left.len(), SLANTED_SIDES_LEFT.len(), "{left:?}");
    assert!(
        left.iter().all(|x| x.1),
        "a slanted side not named: {left:?}"
    );
}

// A point in the land of each of parcels 1, 7, 15 and 55 of the drawing that lay behind their
// own frontage's reach before round S3 (world metres; section 20.24, rows 4, 6 and 9): 1's
// land past x = 3135.5, 7's arm round row 4's band, 15's land behind 14, 55's arm behind 49 to
// 51.
const BEHIND_BEFORE_S3: [(usize, f64, f64); 4] = [
    (1, 3160.0, -8740.0),
    (7, 3200.0, -8752.0),
    (15, 3150.0, -8625.0),
    (55, 3140.0, -8960.0),
];

// The box-split parcels of the town that still lie behind their reach after round S3 (fix C):
// the first point of each (its smallest vertex, world metres), its share behind in percent and
// why test 7 of section 8.5 leaves it. Since round U2b (`PARCEL-39`, 20.32: a copy of open
// land keys its runs' ends by their world points) 55's land lies within its reach; since round
// UN2 (`PARCEL-42`: the industry grain sized for the largest factory) the two on row 5's hole
// cut x = 3165.6 are gone with the industry parcels they were: none left.
const BEHIND_LEFT: [(f64, f64, i128, &str); 0] = [];

/// Fix C (`PARCEL-24`, section 20.24 rows 4, 6 and 9): a box-split piece with more than 5 % of
/// its area farther than the reach and 5 m from its own frontage is refused (test 7 of 8.5).
/// The land of parcels 1, 7 and 15 is in parcels that lie within their own frontage's reach;
/// 55's lies within its reach since round U2b; the town's box-split parcels behind their reach
/// are those named, each with its share: none since round UN2 (two before it, three before
/// round U2b, eight before round S3).
#[test]
fn fix_c_no_parcel_reaches_behind_a_neighbour() {
    use crate::simulation::parcels::geom::{Place, point_in_polygon};
    let near = |block: &RoadBlock, p: Point, x: f64, z: f64| {
        let d = sub(p, at(block, x, z));
        d[0].abs() <= 100 && d[1].abs() <= 100
    };
    let mut flags = Vec::new();
    let mut left = Vec::new();
    let mut holders = Vec::new();
    for t in town() {
        let cut = cut_block(&t.block, &t.zoning).unwrap();
        for (i, parcel) in cut.parcels[..cut.free as usize].iter().enumerate() {
            let c = cut.cut_of(i).unwrap();
            if c.profile().method != SplitMethod::BoxSplit {
                continue;
            }
            let copy = &cut.cuts.iter().find(|r| r.cut == c).unwrap().copy;
            let p = &parcel.polygon;
            frontage_flags(copy, p, &mut flags);
            let area = twice_area(p);
            let behind = twice_area_behind(p, &flags, APRON_DEPTH_MM + 5_000).unwrap();
            let named = BEHIND_LEFT
                .iter()
                .find(|&&(x, z, _, _)| near(&t.block, p[0], x, z));
            if behind * 20 > area {
                left.push((m(&t.block, p[0]), behind * 100 / area, named.map(|n| n.2)));
            }
            for (n, x, z) in BEHIND_BEFORE_S3 {
                if point_in_polygon(p, at(&t.block, x, z)) == Place::Inside {
                    holders.push((n, behind * 20 > area, named.is_some()));
                }
            }
        }
    }
    assert_eq!(left.len(), BEHIND_LEFT.len(), "{left:?}");
    assert!(
        left.iter().all(|&(_, share, named)| named == Some(share)),
        "a parcel behind its reach not named, or its share moved: {left:?}"
    );
    assert_eq!(
        holders.len(),
        4,
        "each named land in a box-split parcel: {holders:?}"
    );
    assert!(
        holders
            .iter()
            .all(|&(n, behind, named)| !behind || (n == 55 && named)),
        "{holders:?}"
    );
}

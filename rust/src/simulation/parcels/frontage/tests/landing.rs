// SPDX-License-Identifier: GPL-3.0-or-later

//! The landing cut's record (`PARCEL-28`, `docs/parcels.md` section 20.28): the design's
//! numbers. A town or a set of blocks is grown to full at the kernel's level, one landing at a
//! time in a fixed hashed order, under six rules: the whole parcel taken (today); the parcel
//! trimmed to a part as wide as the building's rectangle whenever the rest still passes the
//! kernel's own test of a parcel, and that only when the part takes under half the parcel; the
//! design's rule, the part a lot of the profile's size that is a parcel itself, and that under
//! half only; and the game's rule (round P28), the design's lot with the kernel's trial (rule 6)
//! after it, a refused lot landing on the whole parcel. Each landing is checked against the
//! block cut again with the part built (every other free parcel as it was, the rest's land in
//! free parcels), and at the end every building is released alone and its land looked for in
//! the free parcels.
//!
//! Since round P28 the design's rule (`Rule::Lot`) calls the game's own lot function
//! (`parcels::lot::landing_lot`); `trim` stays for the other rules.
//!
//! The record places recipe rectangles by `rect_fit_room` alone (no site solve, no street
//! attachment, no guard of the street end): the price lists' level, an upper bound of what the
//! game places. Ignored records, run by hand.

use super::review_fixtures::town;
use super::sweeps_fixtures::{game_blocks, zoning_by};
use super::*;
use crate::simulation::parcels::book::free_parcel_key;
use crate::simulation::parcels::box_split::cut::{CutScratch, Ring, TAG_CUT, cut_along_line};
use crate::simulation::parcels::check::{frontage_flags, frontage_length};
use crate::simulation::parcels::geom::{cross, dot, isqrt, len2, sub, twice_area};
use crate::simulation::parcels::hash::mix;
use crate::simulation::parcels::lot::{LotRefusal, LotScratch, landing_lot, lot_cut_stands};
use crate::simulation::parcels::rect::{FoundRect, RectScratch, rect_fit, rect_fit_room};
use crate::simulation::parcels::types::{BuiltParcel, Profile};
use rayon::prelude::*;
use std::collections::BTreeSet;

// The square of the tangent of 10 degrees in millionths (round S2's measure of "square").
const SQUARE_TAN2_MILLIONTHS: i128 = 31_091;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    Whole,
    // the part as wide as the building's own rectangle
    Always,
    UnderHalf,
    // the part a lot: as wide and deep as the larger of the building's rectangle and the
    // profile's, so that it is a parcel by the kernel's test when it stands free alone
    Lot,
    LotUnderHalf,
    // the game's rule: the lot as `Lot`, then the kernel's trial (rule 6), whose refusal takes
    // the whole parcel
    LotTried,
}

// Why a landing's parcel was not trimmed, by the low end's reason.
const NO_ROOM: usize = 0;
const NOT_TWO: usize = 1;
const NOT_SQUARE: usize = 2;
const REST_FAILS: usize = 3;
const OVER_HALF: usize = 4;
const PLOT_OFF: usize = 5;

#[derive(Default)]
struct Scratch {
    rect: RectScratch,
    cut: CutScratch,
    flags: Vec<bool>,
    rest_flags: Vec<bool>,
    lot: LotScratch,
    fit: LotScratch,
}

// The record's reason for the lot function's refusal: the lot not a parcel and the building off
// its lot are one reason here, as the record counted them before the function.
fn reason_of(why: LotRefusal) -> usize {
    match why {
        LotRefusal::NoRoom => NO_ROOM,
        LotRefusal::NotTwoPieces => NOT_TWO,
        LotRefusal::NotSquare => NOT_SQUARE,
        LotRefusal::RestNoParcel => REST_FAILS,
        LotRefusal::LotNoParcel | LotRefusal::BuildingOff => PLOT_OFF,
    }
}

// The recipe rectangles a land use's buildings ask for: the pack's shops and factories as the
// recipes' tests pin them; for the houses the smallest generated house plot alone.
fn needs(u: LandUse) -> Vec<(&'static str, i64, i64)> {
    
    match u {
        LandUse::CommercialLow => crate::simulation::parcels::plot::shops::fixtures::pack_needs(),
        LandUse::IndustrialLow => crate::simulation::parcels::plot::industry::fixtures::pack_needs(),
        _ => vec![("smallest house", 17_700, 21_440)],
    }
}

fn from_smallest(mut p: Vec<Point>) -> Vec<Point> {
    let m = (0..p.len()).min_by_key(|&i| p[i]).unwrap_or(0);
    p.rotate_left(m);
    p
}

// The parcel `polygon` trimmed to the part that holds the rectangle `found` at one end of its
// room: (the part, the rest, whether at the high end), or the low end's reason.
#[allow(clippy::too_many_arguments)]
fn trim(
    whole: &Block,
    polygon: &[Point],
    front: &[bool],
    found: &FoundRect,
    room: i128,
    profile: &Profile,
    rule: Rule,
    s: &mut Scratch,
) -> Result<(Vec<Point>, Vec<Point>, bool), usize> {
    let u = found.dir;
    let l2 = len2(u);
    let unit = isqrt(l2 as u128) as i128 + 1;
    let base = dot(u, found.anchor);
    let t = |p: Point| dot(u, p) - base;
    let (tmin, tmax) = (polygon.iter()).fold((i128::MAX, i128::MIN), |(lo, hi), &p| {
        (lo.min(t(p)), hi.max(t(p)))
    });
    let w2 = profile.rect_width as i128 * profile.rect_width as i128 * l2;
    let n = polygon.len();
    let ring = Ring {
        points: polygon.to_vec(),
        tags: vec![TAG_CUT; n],
    };
    let mut first = None;
    // the low end: the rectangle at its first start, the line 2 mm beyond its far side; the
    // high end: the rectangle at the room's last start, the line 2 mm before it
    for high in [false, true] {
        let (line, left) = if high {
            (room - 2 * unit, room - tmin)
        } else {
            (
                found.along + found.width + 2 * unit,
                tmax - found.along - found.width,
            )
        };
        let reason = (|| {
            if left <= 0 || left * left < w2 {
                return Err(NO_ROOM);
            }
            let pieces = cut_along_line(
                std::slice::from_ref(&ring),
                &[],
                u,
                0,
                line + base,
                &mut s.cut,
            )
            .filter(|p| p.len() == 2 && p.iter().all(|c| c.rings.len() == 1))
            .ok_or(NOT_TWO)?;
            // the street edges the line meets run with the frame within 10 degrees
            let mut met = false;
            for i in (0..n).filter(|&i| front[i]) {
                let (a, b) = (t(polygon[i]) - line, t(polygon[(i + 1) % n]) - line);
                if a.min(b) <= 0 && a.max(b) >= 0 {
                    let e = sub(polygon[(i + 1) % n], polygon[i]);
                    let (c, d) = (cross(u, e), dot(u, e));
                    if c * c * 1_000_000 > SQUARE_TAN2_MILLIONTHS * d * d {
                        return Err(NOT_SQUARE);
                    }
                    met = true;
                }
            }
            if !met {
                return Err(NOT_SQUARE);
            }
            let side = if high { 1 } else { -1 };
            let part = pieces.iter().find(|p| p.side == side).ok_or(NOT_TWO)?;
            let rest = pieces.iter().find(|p| p.side == -side).ok_or(NOT_TWO)?;
            let part = from_smallest(part.rings[0].points.clone());
            let rest = from_smallest(rest.rings[0].points.clone());
            frontage_flags(whole, &rest, &mut s.rest_flags);
            let (w, d) = (profile.rect_width, profile.rect_depth);
            if frontage_length(&rest, &s.rest_flags) < w
                || rect_fit(&rest, &s.rest_flags, w, d, &mut s.rect).is_none()
            {
                return Err(REST_FAILS);
            }
            // a lot is a parcel by the kernel's test too: it stands when it is freed alone
            if rule == Rule::LotUnderHalf {
                frontage_flags(whole, &part, &mut s.rest_flags);
                if frontage_length(&part, &s.rest_flags) < w
                    || rect_fit(&part, &s.rest_flags, w, d, &mut s.rect).is_none()
                {
                    return Err(PLOT_OFF);
                }
            }
            if matches!(rule, Rule::UnderHalf | Rule::LotUnderHalf)
                && 2 * twice_area(&part) >= twice_area(polygon)
            {
                return Err(OVER_HALF);
            }
            Ok((part, rest))
        })();
        match reason {
            Ok((part, rest)) => return Ok((part, rest, high)),
            Err(r) => first = first.or(Some(r)),
        }
    }
    Err(first.unwrap_or(NO_ROOM))
}

// One run's counts; `add` sums them over blocks.
#[derive(Clone, Debug, Default)]
struct Run {
    blocks: u64,
    frontage_mm: i64,
    parcels: u64,
    landings: u64,
    by_asset: Vec<u64>,
    cuts: [u64; 2],
    cut_again: u64,
    refused: [u64; 6],
    // each built parcel released alone at the end: its land in no free parcel at all, and in
    // free parcels in part
    release_stuck: u64,
    release_part: u64,
    released: u64,
    // against the block cut again: landings after which another free parcel changed, trimmed
    // landings whose rest is in no parcel at all, and those whose rest is in parcels in part
    others_moved: u64,
    rest_lost: u64,
    rest_part: u64,
    // the rest in several parcels, and in one parcel that is not the local rest to the bit
    rest_split: u64,
    rest_other: u64,
    rest_parcels: u64,
    // lots the kernel's trial refused (`Rule::LotTried`)
    trial_refused: u64,
    moved_whole: u64,
    moved_on_rest: u64,
    // free parcels that hold the largest building's rectangle before the first landing and
    // after a quarter, a half and three quarters of the block's landings
    largest: [u64; 4],
    // the local test's work: clips and rectangle fits
    clips: u64,
    widths: Vec<i64>,
    built_m2: f64,
}

impl Run {
    fn add(mut self, o: Run) -> Run {
        self.blocks += o.blocks;
        self.frontage_mm += o.frontage_mm;
        self.parcels += o.parcels;
        self.landings += o.landings;
        if self.by_asset.len() < o.by_asset.len() {
            self.by_asset.resize(o.by_asset.len(), 0);
        }
        for (a, b) in self.by_asset.iter_mut().zip(&o.by_asset) {
            *a += b;
        }
        for k in 0..2 {
            self.cuts[k] += o.cuts[k];
        }
        self.cut_again += o.cut_again;
        for k in 0..6 {
            self.refused[k] += o.refused[k];
        }
        self.release_stuck += o.release_stuck;
        self.release_part += o.release_part;
        self.released += o.released;
        self.others_moved += o.others_moved;
        self.rest_lost += o.rest_lost;
        self.rest_part += o.rest_part;
        self.rest_split += o.rest_split;
        self.rest_other += o.rest_other;
        self.rest_parcels += o.rest_parcels;
        self.trial_refused += o.trial_refused;
        self.moved_whole += o.moved_whole;
        self.moved_on_rest += o.moved_on_rest;
        for k in 0..4 {
            self.largest[k] += o.largest[k];
        }
        self.clips += o.clips;
        self.widths.extend(o.widths);
        self.built_m2 += o.built_m2;
        self
    }
}

// The free parcels of `cut` made by the cut `mine`, as (key, index).
fn mine_of(block: &RoadBlock, cut: &FrontageCut, mine: Cut) -> Vec<(u64, usize)> {
    (0..cut.free as usize)
        .filter(|&i| cut.cut_of(i) == Some(mine))
        .map(|i| (free_parcel_key(block.input.key, &cut.parcels[i].polygon), i))
        .collect()
}

// One block grown to full with the buildings of land use `u` under `rule`.
fn grow(block: &RoadBlock, zoning: &BlockZoning, u: LandUse, rule: Rule) -> Option<Run> {
    let mine = Cut::of(u);
    let profile = mine.profile();
    let needs = needs(u);
    let largest = (0..needs.len()).max_by_key(|&k| needs[k].1 * needs[k].2)?;
    let frontage_mm: i64 = (zoning.sides.iter().flatten())
        .filter(|z| matches!(z.value, LineValue::Land(v) if Cut::of(v) == mine))
        .map(|z| z.end - z.start)
        .sum();
    if frontage_mm == 0 {
        return None;
    }
    let mut block = block.clone();
    let whole = Block::new(&block.input).ok()?;
    let mut cut = cut_block(&block, zoning)?;
    let mut s = Scratch::default();
    let mut run = Run {
        blocks: 1,
        frontage_mm,
        by_asset: vec![0; needs.len()],
        ..Run::default()
    };
    let start = mine_of(&block, &cut, mine);
    run.parcels = start.len() as u64;
    for &(_, i) in &start {
        frontage_flags(&whole, &cut.parcels[i].polygon, &mut s.flags);
        run.widths
            .push(frontage_length(&cut.parcels[i].polygon, &s.flags));
    }
    // parcels no building fits, and the rests of trimmed landings, by key
    let mut dead: BTreeSet<u64> = BTreeSet::new();
    let mut rests: BTreeSet<u64> = BTreeSet::new();
    let mut holds_largest: Vec<u64> = Vec::new();
    loop {
        let free = mine_of(&block, &cut, mine);
        let (_, w, d) = needs[largest];
        let mut count = 0;
        for &(_, i) in &free {
            let p = &cut.parcels[i].polygon;
            frontage_flags(&whole, p, &mut s.flags);
            count += u64::from(rect_fit_room(p, &s.flags, w, d, &mut s.rect).is_some());
        }
        holds_largest.push(count);
        // the next landing: the free parcel of the least hashed key that some building fits
        let mut order: Vec<(u64, u64, usize)> = (free.iter())
            .filter(|(key, _)| !dead.contains(key))
            .map(|&(key, i)| (mix(key), key, i))
            .collect();
        order.sort_unstable();
        let mut landed = None;
        for (_, key, i) in order {
            let p = &cut.parcels[i].polygon;
            frontage_flags(&whole, p, &mut s.flags);
            let fits: Vec<(usize, FoundRect, i128)> = (needs.iter().enumerate())
                .filter_map(|(k, &(_, w, d))| {
                    let (found, room) = rect_fit_room(p, &s.flags, w, d, &mut s.rect)?;
                    Some((k, found, room))
                })
                .collect();
            if fits.is_empty() {
                dead.insert(key);
                continue;
            }
            let pick = (mix(key ^ 0x5bd1_e995_9e37_79b9) % fits.len() as u64) as usize;
            landed = Some((key, i, fits[pick]));
            break;
        }
        let Some((key, i, (asset, found, room))) = landed else {
            break;
        };
        let polygon = cut.parcels[i].polygon.clone();
        frontage_flags(&whole, &polygon, &mut s.flags);
        let front = s.flags.clone();
        let lot = rule == Rule::LotUnderHalf;
        let trimmed = if rule == Rule::Whole {
            None
        } else if matches!(rule, Rule::Lot | Rule::LotTried) {
            // the design's rule: the game's own lot function (rules 2 to 4)
            run.clips += 1;
            let (_, w, d) = needs[asset];
            // the early test is exact (round UN3): the fit alone gives the same
            let by_fit = crate::simulation::parcels::lot::landing_lot_by_fit(
                &whole, &polygon, &front, &profile, (w, d), &mut s.fit,
            );
            match landing_lot(&whole, &polygon, &front, &profile, (w, d), &mut s.lot) {
                Ok(high) => {
                    assert_eq!((Ok(high), &s.lot.lot), (by_fit, &s.fit.lot));
                    Some((s.lot.lot.clone(), s.lot.rest.clone(), high))
                }
                Err(why) if by_fit != Err(why) => panic!("{why:?} against {by_fit:?}"),
                Err(why) => {
                    run.refused[reason_of(why)] += 1;
                    None
                }
            }
        } else {
            run.clips += 1;
            // the rectangle the line is drawn by: the building's, or the lot's
            let (_, w, d) = needs[asset];
            let by = if lot {
                let (cw, cd) = (w.max(profile.rect_width), d.max(profile.rect_depth));
                rect_fit_room(&polygon, &front, cw, cd, &mut s.rect)
            } else {
                Some((found, room))
            };
            let cut = match by {
                Some((found, room)) => trim(
                    &whole, &polygon, &front, &found, room, &profile, rule, &mut s,
                ),
                None => Err(NO_ROOM),
            };
            // the building's plot stands on the part
            let cut = cut.and_then(|t| {
                frontage_flags(&whole, &t.0, &mut s.rest_flags);
                match rect_fit_room(&t.0, &s.rest_flags, w, d, &mut s.rect) {
                    Some(_) => Ok(t),
                    None => Err(PLOT_OFF),
                }
            });
            match cut {
                Ok(t) => Some(t),
                Err(reason) => {
                    run.refused[reason] += 1;
                    None
                }
            }
        };
        // rule 6: the block cut with the lot built must keep every other free parcel and hold
        // the rest in free parcels, else the whole parcel is taken
        let trimmed = match trimmed {
            Some((part, rest, high)) if rule == Rule::LotTried => {
                let mut trial = block.clone();
                trial.input.built.push(BuiltParcel {
                    polygon: part.clone(),
                });
                let stands = cut_block(&trial, zoning).is_some_and(|t| {
                    lot_cut_stands(
                        &cut.parcels[..cut.free as usize],
                        i,
                        &t.parcels[..t.free as usize],
                        &rest,
                    )
                });
                run.trial_refused += u64::from(!stands);
                stands.then_some((part, rest, high))
            }
            trimmed => trimmed,
        };
        run.landings += 1;
        run.by_asset[asset] += 1;
        let built = match &trimmed {
            Some((part, _, high)) => {
                run.cuts[usize::from(*high)] += 1;
                run.cut_again += u64::from(rests.contains(&key));
                part.clone()
            }
            None => from_smallest(polygon.clone()),
        };
        run.built_m2 += twice_area(&built) as f64 / 2e6;
        block.input.built.push(BuiltParcel {
            polygon: built.clone(),
        });
        // the block cut again: every other free parcel as it was, the rest in free parcels
        let before: BTreeSet<Vec<Point>> = (0..cut.free as usize)
            .filter(|&j| j != i)
            .map(|j| cut.parcels[j].polygon.clone())
            .collect();
        let Some(next) = cut_block(&block, zoning) else {
            run.rest_lost += u64::from(trimmed.is_some());
            run.others_moved += u64::from(!before.is_empty());
            break;
        };
        let after: BTreeSet<Vec<Point>> = (next.parcels[..next.free as usize].iter())
            .map(|p| p.polygon.clone())
            .collect();
        let moved = !before.is_subset(&after);
        run.others_moved += u64::from(moved);
        // of those, whole-parcel landings, and landings on a parcel of an earlier rest
        run.moved_whole += u64::from(moved && trimmed.is_none());
        run.moved_on_rest += u64::from(moved && rests.contains(&key));
        if let Some((_, local, _)) = &trimmed {
            let new: Vec<&Vec<Point>> = after.difference(&before).collect();
            let rest2: i128 = new.iter().map(|p| twice_area(p)).sum();
            // the kernel's rest against the local one: equal polygons, or equal areas within
            // the rounding of the points the region step puts on its ring (1 mm along the
            // local rest's perimeter)
            let m = local.len();
            let perimeter: i128 = (0..m)
                .map(|j| isqrt(len2(sub(local[(j + 1) % m], local[j])) as u128) as i128 + 1)
                .sum();
            if rest2 == 0 {
                run.rest_lost += 1;
            } else if (rest2 - twice_area(local)).abs() > 2 * perimeter {
                run.rest_part += 1;
            } else if new.len() > 1 {
                run.rest_split += 1;
            } else if new[0] != local {
                run.rest_other += 1;
            }
            run.rest_parcels += new.len() as u64;
            for p in new {
                rests.insert(free_parcel_key(block.input.key, p));
            }
        }
        cut = next;
    }
    // each built parcel released alone: its land comes back in free parcels
    let standing: BTreeSet<Vec<Point>> = (cut.parcels[..cut.free as usize].iter())
        .map(|p| p.polygon.clone())
        .collect();
    for j in 0..block.input.built.len() {
        let mut freed = block.clone();
        let gone = freed.input.built.remove(j);
        run.released += 1;
        let back: i128 = match cut_block(&freed, zoning) {
            Some(c) => (c.parcels[..c.free as usize].iter())
                .filter(|p| !standing.contains(&p.polygon))
                .map(|p| twice_area(&p.polygon))
                .sum(),
            None => 0,
        };
        let m = gone.polygon.len();
        let perimeter: i128 = (0..m)
            .map(|k| {
                isqrt(len2(sub(gone.polygon[(k + 1) % m], gone.polygon[k])) as u128) as i128 + 1
            })
            .sum();
        if back == 0 {
            run.release_stuck += 1;
        } else if back < twice_area(&gone.polygon) - 2 * perimeter {
            run.release_part += 1;
        }
    }
    let n = holds_largest.len() - 1;
    for (k, at) in [0, n / 4, n / 2, 3 * n / 4].into_iter().enumerate() {
        run.largest[k] = holds_largest[at];
    }
    Some(run)
}

fn quantiles(mut v: Vec<i64>) -> String {
    if v.is_empty() {
        return "none".to_string();
    }
    v.sort_unstable();
    let q = |f: usize| v[(v.len() - 1) * f / 100] as f64 / 1000.0;
    format!(
        "min {:.1} p10 {:.1} p25 {:.1} p50 {:.1} p75 {:.1} p90 {:.1} max {:.1} m",
        q(0),
        q(10),
        q(25),
        q(50),
        q(75),
        q(90),
        q(100)
    )
}

fn print(set: &str, u: LandUse, rule: Rule, r: &Run) {
    let names: Vec<String> = (needs(u).iter().zip(&r.by_asset))
        .map(|((name, w, d), n)| {
            format!("{name} {:.2}x{:.2} {n}", *w as f64 / 1e3, *d as f64 / 1e3)
        })
        .collect();
    eprintln!(
        "P28 {set} | {u:?} | {rule:?}: blocks {} frontage {:.0} m parcels {} landings {} ({:.2} per 100 m) \
         built {:.0} m2 | cuts low {} high {} of them on a rest {} | not cut: no room {} not two \
         pieces {} not square {} rest fails {} over half {} plot off its part {} | cut again: others moved {} rest \
         lost {} rest in part {} rest split {} rest not to the bit {} rest parcels {} trial refused {} others moved at a whole parcel {} on a rest's parcel {} | largest fits at 0/25/50/75 %: {:?} | clips {} \
         | released alone {}: land in no parcel {} in parcels in part {} | {}",
        r.blocks,
        r.frontage_mm as f64 / 1e3,
        r.parcels,
        r.landings,
        r.landings as f64 * 1e5 / r.frontage_mm.max(1) as f64,
        r.built_m2,
        r.cuts[0],
        r.cuts[1],
        r.cut_again,
        r.refused[NO_ROOM],
        r.refused[NOT_TWO],
        r.refused[NOT_SQUARE],
        r.refused[REST_FAILS],
        r.refused[OVER_HALF],
        r.refused[PLOT_OFF],
        r.others_moved,
        r.rest_lost,
        r.rest_part,
        r.rest_split,
        r.rest_other,
        r.rest_parcels,
        r.trial_refused,
        r.moved_whole,
        r.moved_on_rest,
        r.largest,
        r.clips,
        r.released,
        r.release_stuck,
        r.release_part,
        names.join(", "),
    );
    if rule == Rule::Whole {
        eprintln!(
            "P28_WIDTHS {set} | {u:?}: free parcels' street frontage {}",
            quantiles(r.widths.clone())
        );
    }
}

const USES: [LandUse; 3] = [
    LandUse::ResidentialLow,
    LandUse::CommercialLow,
    LandUse::IndustrialLow,
];
const RULES: [Rule; 6] = [
    Rule::Whole,
    Rule::Always,
    Rule::UnderHalf,
    Rule::Lot,
    Rule::LotUnderHalf,
    Rule::LotTried,
];

/// The player's town of 2026-12-09 grown to full under each rule.
#[test]
#[ignore = "the landing cut's record (PARCEL-28)"]
fn the_landing_cut_on_the_town() {
    let blocks = town();
    for u in USES {
        for rule in RULES {
            let all = (blocks.iter())
                .filter_map(|t| grow(&t.block, &t.zoning, u, rule))
                .fold(Run::default(), Run::add);
            print("the town", u, rule, &all);
        }
    }
}

/// The block maker's sets (the town with bends; the benchmark city when `PARCEL_CITY_ROADS`
/// names its roads), every block zoned whole with one land use, grown to full under each rule.
#[test]
#[ignore = "the landing cut's record (PARCEL-28); PARCEL_CITY_ROADS names the benchmark city's roads"]
fn the_landing_cut_on_the_game_sets() {
    let sets = game_blocks();
    let patterns: [(LandUse, crate::simulation::parcels::frontage::tests::sweeps_fixtures::Pattern); 3] = [
        (LandUse::ResidentialLow, |_, l| vec![(0, l, 0)]),
        (LandUse::CommercialLow, |_, l| vec![(0, l, 2)]),
        (LandUse::IndustrialLow, |_, l| vec![(0, l, 3)]),
    ];
    for (set, blocks) in sets
        .iter()
        .filter(|(name, _)| name.contains("bends") || name.contains("city"))
    {
        for (u, pattern) in patterns {
            for rule in RULES {
                let all = crate::thread_pools::install(|| {
                    (blocks.blocks.par_iter())
                        .filter_map(|b| grow(b, &zoning_by(b, pattern), u, rule))
                        .reduce(Run::default, Run::add)
                });
                print(set, u, rule, &all);
            }
        }
    }
}

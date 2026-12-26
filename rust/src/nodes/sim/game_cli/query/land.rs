// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE land` (`PARCEL-42`, `docs/parcels.md` 20.33): the land each standing building
//! holds against the land it needs. A row per building on a built parcel (`kind` `built`): its
//! land use and recipe, its need (the rectangle growth asks for it, `ParcelNeed::rect`), its
//! land's area, its extents along its street and back from it (the building's facing), its
//! street frontage on its own street and on another (the kernel's `frontage_flags` against the
//! block of the free cut from nothing), the excess of each, and what the land is of the free cut
//! from nothing (the same roads and frontage lines with no building): one whole parcel, two or
//! three joined, a lot cut of one, or `other` when the cut from nothing does not tell. A row per
//! zoned free parcel (`kind` `free`): its land use, area and street frontage. A row per owner of
//! taken land (`kind` `taken`: a building the player placed) with its area.
//!
//! Round UN3's level-change count (20.33 point 9): a building on a lot names its level targets
//! (the assets `next_level` gives it, every selection) that today's level change refuses on its
//! lot (`level_change_pose`) and whose layout would have stood on the parcel of the cut from
//! nothing it is cut of (`level_change_site` on that parcel, with the saved rectangle's frame);
//! the summary counts them per land use.
//!
//! The summary: per land use the counts by kind, the sums and the distribution (least, first
//! quartile, median, third quartile, greatest) of the excess along the street in metres and as
//! a share of the land's extent, the excess area split into the part beside the need (the
//! excess along the street times the land's depth) and the part behind it, the excess along the
//! street by what the land is, the buildings whose excess along the street is at least the
//! profile's width (a rest that passes the width test of a lot at a landing, 20.28) and at
//! least the least need's width among the land use's standing buildings, and two bounds on what
//! the same built frontage would hold: the same mix of buildings each on its need's width, and
//! the profile's rectangle repeated on each land alone.
//!
//! Read-only on the save: the free cut from nothing is made on a book of its own. `O(B F v)`
//! for the `B` built parcels, the `F` free parcels from nothing and their `v` vertices (each
//! pair passed over by its box), and one store and cut from nothing.

use super::super::stage::land_use_name;
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{LandKind, parcel_need, placed_need};
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::check::frontage_flags;
use crate::simulation::parcels::frontage::{Cut, LineValue};
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::{Recipe, level_change_site};
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::parcels::types::{Block, Point};
use serde_json::{Value, json};
use std::collections::BTreeMap;

// How far a vertex may lie outside a polygon and still count as on it, metres: the clip rounds
// its crossings to the lattice and a lot's line stands 2 mm off its rectangle.
const NEAR_M: f64 = 0.02;

type P2 = [f64; 2];

fn metres(polygon: &[Point]) -> Vec<P2> {
    (polygon.iter())
        .map(|p| [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0])
        .collect()
}

fn bounds(polygon: &[P2]) -> [f64; 4] {
    polygon.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
        [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
    })
}

// Whether `p` lies in `polygon` or within `NEAR_M` of its outline. `O(n)`.
fn on_land(polygon: &[P2], p: P2) -> bool {
    let n = polygon.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let l2 = ex * ex + ey * ey;
        let t = if l2 > 0.0 {
            (((p[0] - a[0]) * ex + (p[1] - a[1]) * ey) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (dx, dy) = (p[0] - a[0] - t * ex, p[1] - a[1] - t * ey);
        if dx * dx + dy * dy <= NEAR_M * NEAR_M {
            return true;
        }
    }
    inside
}

// Whether every vertex of `inner` lies on the land `outer`.
fn lies_on(inner: &[P2], outer: &[P2]) -> bool {
    inner.iter().all(|&p| on_land(outer, p))
}

// A free parcel of the cut from nothing: its block, its outline in world millimetres and in
// world metres, and its box.
struct Fresh {
    block: u64,
    world: Vec<Point>,
    outline: Vec<P2>,
    bounds: [f64; 4],
}

// Selections tried for a building's level targets: `next_level` picks among an unfamilied
// tier's assets by the selection modulo their count, so every target of a tier of up to this
// many assets is named.
const SELECTIONS: u64 = 64;

// The level targets of building `index` (every selection's `next_level`, each once) that the
// level change refuses on its lot and whose layout stands on `whole`, the parcel its lot is cut
// of. `O(S + t (log n + v log v))` for the `S` selections and the `t` targets.
fn refused_by_lot(core: &SimCore, index: usize, whole: &[Point]) -> (usize, Vec<String>) {
    let allocator = &core.allocator;
    let building = &allocator.buildings[index];
    let mut targets: Vec<&str> = (0..SELECTIONS)
        .filter_map(|k| allocator.registry.next_level(&building.asset_id, k))
        .collect();
    targets.sort_unstable();
    targets.dedup();
    let LandKind::Built(id) = building.parcel_id.kind() else {
        return (targets.len(), Vec::new());
    };
    let saved = core.parcels.built().site(id);
    let standing = placed_need(building, &allocator.registry);
    let mut scratch = RectScratch::default();
    let refused = (targets.iter())
        .filter_map(|&t| {
            let entry = allocator.registry.get(t)?;
            if allocator.level_change_pose(index, entry, Some(&core.parcels)).is_some() {
                return None;
            }
            let need = entry.plots.as_ref()?.as_ref().ok()?.layout_need(building.plot_choice?)?;
            level_change_site(whole, saved?, &standing, &need, &mut scratch).map(|_| t.to_owned())
        })
        .collect();
    (targets.len(), refused)
}

// The book of the same roads and frontage lines with no building: the free cut from nothing.
fn from_nothing(core: &SimCore) -> ParcelBook {
    let book = &core.parcels;
    let mut fresh =
        ParcelBook::from_roads(*book.world(), &core.region_graph, &core.transit_network.roadbed);
    let lines: Vec<(LineValue, Vec<Point>)> =
        book.lines().iter().map(|l| (l.value, l.points.clone())).collect();
    // lines that were valid in the save are valid here; a refusal leaves the book unzoned and
    // every land reads `other`
    let _ = fresh.write_lines(lines);
    fresh
}

// The least, the quartiles and the greatest of `values` (nearest rank), and with `sum` their sum.
fn spread(values: &mut [f64], sum: bool) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    values.sort_by(f64::total_cmp);
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let mut out = json!({"min": round(at(0.0)), "q1": round(at(0.25)),
        "median": round(at(0.5)), "q3": round(at(0.75)), "max": round(at(1.0))});
    if sum {
        out["sum"] = round(values.iter().sum()).into();
    }
    out
}

// One land use's sums.
#[derive(Default)]
struct Sums {
    kinds: BTreeMap<&'static str, usize>,
    corners: usize,
    land_width: f64,
    need_width: f64,
    land_area: f64,
    need_area: f64,
    excess_width: Vec<f64>,
    excess_share: Vec<f64>,
    excess_area: Vec<f64>,
    beside: f64,
    behind: f64,
    by_kind: BTreeMap<&'static str, f64>,
    profile_fits: i64,
    // the buildings whose excess along the street is at least the profile's width (a rest that
    // passes the lot's width test), that excess summed, and times the land's depth
    rests: (usize, f64, f64),
    // the same against the least need's width among the land use's standing buildings
    need_rests: (usize, f64),
    least_need: f64,
    widths: Vec<(f64, f64)>,
    free: usize,
    free_frontage: f64,
    free_narrow: usize,
    // the level targets of the buildings on lots, and those the lot refuses that the parcel it
    // is cut of would have held (round UN3)
    level_targets: usize,
    level_refused: usize,
}

/// The rows and the summary (module documentation).
pub(in super::super) fn land(core: &mut SimCore) -> (Vec<Value>, Value) {
    core.adopt_book_and_seal_take();
    let fresh_book = from_nothing(core);
    let mut fresh = Vec::new();
    for (block, entry) in fresh_book.painted_blocks() {
        for parcel in entry.free_parcels() {
            if let Some(world) = fresh_book.to_world(block, &parcel.polygon) {
                let outline = metres(&world);
                let bounds = bounds(&outline);
                fresh.push(Fresh { block, world, outline, bounds });
            }
        }
    }
    let book = &core.parcels;
    let allocator = &core.allocator;
    let mut rows = Vec::new();
    let mut sums: BTreeMap<LandUse, Sums> = BTreeMap::new();
    let mut blocks: BTreeMap<u64, Option<(Block, Point)>> = BTreeMap::new();
    let mut flags = Vec::new();
    for (index, building) in allocator.buildings.iter().enumerate() {
        let LandKind::Built(id) = building.parcel_id.kind() else {
            continue;
        };
        let Some(record) = book.built().get(id) else {
            continue;
        };
        let land_use = record.land_use;
        let outline = metres(&record.polygon);
        let b = bounds(&outline);
        // the land against the cut from nothing: the parcels wholly on it, or the one it is cut of
        let near = |f: &&Fresh| {
            f.bounds[0] <= b[2] + NEAR_M
                && f.bounds[2] >= b[0] - NEAR_M
                && f.bounds[1] <= b[3] + NEAR_M
                && f.bounds[3] >= b[1] - NEAR_M
        };
        let whole: Vec<&Fresh> =
            fresh.iter().filter(near).filter(|f| lies_on(&f.outline, &outline)).collect();
        let cut_of = fresh.iter().filter(near).find(|f| lies_on(&outline, &f.outline));
        let kind = match (whole.len(), cut_of) {
            (1, _) => "single",
            (2, _) => "joined2",
            (3, _) => "joined3",
            (0, Some(_)) => "lot",
            _ => "other",
        };
        // the extents along the building's street and back from it
        let facing = [f64::from(building.facing_dir.x), f64::from(building.facing_dir.y)];
        let along = [facing[1], -facing[0]];
        let extent = |axis: P2| {
            let (lo, hi) = outline.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                let t = p[0] * axis[0] + p[1] * axis[1];
                (lo.min(t), hi.max(t))
            });
            hi - lo
        };
        let (width, depth) = (extent(along), extent(facing));
        let area = twice_area(&record.polygon) as f64 / 2.0e6;
        // its street frontage by the kernel's flags against its block of the cut from nothing
        let home = whole.first().copied().or(cut_of).map(|f| f.block);
        let (mut front, mut side) = (0.0, 0.0);
        if let Some(key) = home {
            let block = blocks.entry(key).or_insert_with(|| {
                let road = fresh_book.block(key)?;
                Some((Block::new(&road.input).ok()?, road.origin))
            });
            if let Some((block, origin)) = block {
                let local: Vec<Point> = (record.polygon.iter())
                    .map(|p| [p[0] - origin[0], p[1] - origin[1]])
                    .collect();
                frontage_flags(block, &local, &mut flags);
                let n = outline.len();
                for i in (0..n).filter(|&i| flags[i]) {
                    let (p, q) = (outline[i], outline[(i + 1) % n]);
                    let e = [q[0] - p[0], q[1] - p[1]];
                    let length = e[0].hypot(e[1]);
                    // on the building's own street when it runs within 45 degrees of it
                    if (e[0] * along[0] + e[1] * along[1]).abs() >= (e[0] * facing[0] + e[1] * facing[1]).abs() {
                        front += length;
                    } else {
                        side += length;
                    }
                }
            }
        }
        let corner = side > 1.0;
        let recipe = Recipe::of_land_use(land_use);
        let class = match recipe {
            Some(Recipe::House) => "house",
            Some(Recipe::Row) => "row_house",
            Some(Recipe::Shop) => "shop",
            Some(Recipe::Industry) => "factory",
            None => "authored",
        };
        let need = (allocator.registry.get(&building.asset_id))
            .and_then(|entry| parcel_need(entry, land_use))
            .map(|need| need.rect());
        let mut row = json!({"kind": "built", "building": index, "built": id,
            "asset": building.asset_id, "level": building.level,
            "land_use": land_use_name(land_use), "class": class, "is": kind, "corner": corner,
            "pieces": whole.len(), "area": area, "width": width, "depth": depth,
            "front": front, "side": side, "polygon": outline});
        if let (Some(parcel), "lot") = (cut_of, kind) {
            let (targets, refused) = refused_by_lot(core, index, &parcel.world);
            let s = sums.entry(land_use).or_default();
            s.level_targets += targets;
            s.level_refused += refused.len();
            row["level_targets"] = json!(targets);
            row["level_refused_by_lot"] = json!(refused);
        }
        if let Some(need) = need {
            let (w, d) = (need.width as f64 / 1000.0, need.depth as f64 / 1000.0);
            let profile = Cut::of(land_use).profile();
            let (ew, ed) = (width - w, depth - d);
            row["need"] = json!([w, d]);
            row["excess"] = json!({"width": ew, "depth": ed, "area": area - w * d,
                "share": if width > 0.0 { ew / width } else { 0.0 }});
            let s = sums.entry(land_use).or_default();
            *s.kinds.entry(kind).or_default() += 1;
            s.corners += usize::from(corner);
            s.land_width += width;
            s.need_width += w;
            s.land_area += area;
            s.need_area += w * d;
            s.excess_width.push(ew);
            s.excess_share.push(if width > 0.0 { 100.0 * ew / width } else { 0.0 });
            s.excess_area.push(area - w * d);
            s.beside += ew.max(0.0) * depth;
            s.behind += w.min(width) * ed.max(0.0);
            let cause = match (kind, corner) {
                ("single", true) => "corner_parcel",
                ("single", false) => "single_parcel",
                ("joined2" | "joined3", _) => "join",
                ("lot", _) => "lot",
                _ => "other",
            };
            *s.by_kind.entry(cause).or_default() += ew;
            let fits = (width * 1000.0) as i64 / profile.rect_width.max(1);
            s.profile_fits += fits.max(1);
            if ew * 1000.0 >= profile.rect_width as f64 {
                s.rests = (s.rests.0 + 1, s.rests.1 + ew, s.rests.2 + ew * depth);
            }
            s.least_need = if s.widths.is_empty() { w } else { s.least_need.min(w) };
            s.widths.push((ew, depth));
        }
        rows.push(row);
    }
    // the zoned free parcels standing now
    for (block, entry) in book.painted_blocks() {
        for (i, (parcel, &key)) in entry.free_parcels().iter().zip(&entry.keys).enumerate() {
            let Some(land_use) = entry.cut.land_use.get(i).copied().flatten() else {
                continue;
            };
            let frontage = (book.free_parcel_to_build(key)).map_or(0.0, |plot| {
                let n = plot.polygon.len();
                (0..n)
                    .filter(|&i| plot.front[i])
                    .map(|i| {
                        let (p, q) = (plot.polygon[i], plot.polygon[(i + 1) % n]);
                        ((q[0] - p[0]) as f64).hypot((q[1] - p[1]) as f64) / 1000.0
                    })
                    .sum()
            });
            let profile = Cut::of(land_use).profile();
            let s = sums.entry(land_use).or_default();
            s.free += 1;
            s.free_frontage += frontage;
            s.free_narrow += usize::from(frontage * 1000.0 < profile.rect_width as f64);
            let world = book.to_world(block, &parcel.polygon).unwrap_or_default();
            rows.push(json!({"kind": "free", "parcel": key, "block": block,
                "land_use": land_use_name(land_use), "frontage": frontage,
                "area": twice_area(&world) as f64 / 2.0e6, "polygon": metres(&world)}));
        }
    }
    let mut taken = 0usize;
    for (owner, land) in book.built().taken_iter() {
        taken += 1;
        let area: f64 = land.iter().map(|p| twice_area(p) as f64 / 2.0e6).sum();
        let polygons: Vec<Vec<P2>> = land.iter().map(|p| metres(p)).collect();
        rows.push(json!({"kind": "taken", "owner": owner, "area": area, "polygons": polygons}));
    }
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let (mut land_width, mut need_width, mut buildings) = (0.0, 0.0, 0usize);
    let mut by_use = serde_json::Map::new();
    for (land_use, mut s) in sums {
        let n = s.excess_width.len();
        buildings += n;
        land_width += s.land_width;
        need_width += s.need_width;
        let profile = Cut::of(land_use).profile();
        for &(ew, _) in &s.widths {
            if ew >= s.least_need {
                s.need_rests = (s.need_rests.0 + 1, s.need_rests.1 + ew);
            }
        }
        let same_mix = if s.need_width > 0.0 {
            (n as f64 * s.land_width / s.need_width).floor() as i64
        } else {
            0
        };
        by_use.insert(
            land_use_name(land_use),
            json!({"buildings": n, "is": s.kinds, "corners": s.corners,
                "profile_m": [profile.rect_width as f64 / 1000.0, profile.rect_depth as f64 / 1000.0],
                "land_width_m": round(s.land_width), "need_width_m": round(s.need_width),
                "land_area_m2": round(s.land_area), "need_area_m2": round(s.need_area),
                "excess_width_m": spread(&mut s.excess_width, true),
                "excess_width_pct": spread(&mut s.excess_share, false),
                "excess_area_m2": spread(&mut s.excess_area, true),
                "excess_area_beside_m2": round(s.beside), "excess_area_behind_m2": round(s.behind),
                "excess_width_by_m": s.by_kind.iter().map(|(k, v)| (k.to_string(), json!(round(*v)))).collect::<serde_json::Map<_, _>>(),
                "bound_same_mix": same_mix, "bound_profile": s.profile_fits,
                "rests_at_profile": {"buildings": s.rests.0, "width_m": round(s.rests.1),
                    "area_m2": round(s.rests.2)},
                "least_need_width_m": round(s.least_need),
                "rests_at_least_need": {"buildings": s.need_rests.0, "width_m": round(s.need_rests.1)},
                "free": s.free, "free_frontage_m": round(s.free_frontage),
                "free_under_profile": s.free_narrow,
                "level_targets_on_lots": s.level_targets,
                "level_refused_by_lot": s.level_refused}),
        );
    }
    let share = if land_width > 0.0 { round(100.0 * (1.0 - need_width / land_width)) } else { 0.0 };
    let summary = json!({"buildings": buildings, "taken": taken,
        "land_width_m": round(land_width), "need_width_m": round(need_width),
        "excess_width_pct": share, "by_land_use": by_use});
    (rows, summary)
}

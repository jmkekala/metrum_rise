// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE parcels [--box X0,Z0,X1,Z1]` (`PARCEL-08` round G3, `PARCEL-09` round F2,
//! `docs/parcels.md` sections 19.24 and 20): the parcel book as the loaded game holds it. A row
//! per frontage line (its `line` id, `value` and `points` in world metres), per free parcel of
//! every zoned block (its `block`, its `parcel` key, its `cut` (the least land use of the cut that
//! made it), its land use by its zoned frontage or null, its outline in world metres and its area)
//! and per built parcel (its `built` id, land use, generation, outline and the `building` standing
//! on it). The summary counts the lines, the zoned blocks (`painted_blocks`), the free parcels,
//! the zoned ones and the built parcels. `--box` keeps the lines and parcels whose bounds meet
//! the box. `O(L p + P v)` for the `L` lines of `p` points and the `P` parcels of `v` vertices.
//!
//! The review of 2026-12-09 (`docs/parcels.md` 20.24): a row per zoned block (`kind` `block`: its
//! land, its outline in world metres with each edge's kind and street side, its sides, its
//! zoning per side, and per cut the land the kernel was given and why it gave no parcel; and its
//! `input` in the block's integer frame, enough to cut it again in a test) and per piece of its
//! land in no parcel (`kind` `unparcelled`, by [`unparcelled`]: its outline, area, perimeter,
//! boundary on the block's outline and the reason). Their cost: the reader's two overlays a
//! block.
//!
//! `--all-blocks` (round CL2, `docs/parcels.md` 3.5): a `block` row for every block of the store
//! as well, zoned or not, each with `zoned` (false: no zoning, no cuts and no land in no parcel).
//! `O(B log B)` more for the store's `B` blocks.
//!
//! `--zoned-blocks` (`PARCEL-39` round U1, `docs/parcels.md` 20.32): beside today's rows, a
//! `zoned_block` row per block the maker of zoned blocks gives on open land from the book's lines,
//! built parcels and taken land (the `block` row's fields, its zoning by those lines, its cuts by
//! the cut of 20.3, and `parted`: made by rule 7's fall-back), and a `zoned_free` row per free
//! parcel of those cuts. The game cuts the store's blocks as before; nothing of this is kept. The
//! summary gains `zoned_blocks`, `zoned_free` and the maker's counters (`zoned_counters`). Cost:
//! the maker's, then per zoned block its match and its cut.

use super::super::stage::land_use_name;
use crate::nodes::sim::core::SimCore;
use crate::simulation::parcels::blocks::{BlockLand, RoadBlock};
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::book::free::with_built;
use crate::simulation::parcels::frontage::{
    BlockZoning, FrontageCut, Leftover, MatchCounters, NoParcels, cut_block, match_block,
    unparcelled,
};
use crate::simulation::parcels::types::{Block, EdgeKind, NO_SIDE, Point};
use serde_json::{Value, json};

// An outline in world metres, and whether its bounds meet `area`.
fn outline(polygon: &[Point], area: Option<[f32; 4]>) -> (Value, bool) {
    let metres: Vec<[f64; 2]> = (polygon.iter())
        .map(|p| [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0])
        .collect();
    let meets = area.is_none_or(|[x0, z0, x1, z1]| {
        let (lo_x, hi_x) = metres
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[0]), b.max(p[0])));
        let (lo_z, hi_z) = metres
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
        lo_x <= f64::from(x1)
            && hi_x >= f64::from(x0)
            && lo_z <= f64::from(z1)
            && hi_z >= f64::from(z0)
    });
    (json!(metres), meets)
}

fn area_m2(polygon: &[Point]) -> f64 {
    crate::simulation::parcels::geom::twice_area(polygon) as f64 / 2.0e6
}

/// The rows and the summary; with `all_blocks` a `block` row for every block of the store.
pub(in super::super) fn parcels(
    core: &mut SimCore,
    area: Option<[f32; 4]>,
    all_blocks: bool,
) -> (Vec<Value>, Value) {
    parcels_with(core, area, all_blocks, false)
}

/// [`parcels`], with `zoned_blocks` the rows of the maker of zoned blocks besides.
pub(in super::super) fn parcels_with(
    core: &mut SimCore,
    area: Option<[f32; 4]>,
    all_blocks: bool,
    zoned_blocks: bool,
) -> (Vec<Value>, Value) {
    core.adopt_pending_cell_lots();
    let allocator = &core.allocator;
    let building = |id: u64| {
        (allocator.parcel_buildings.get(&id))
            .and_then(|&h| allocator.building_handles.resolve(h))
            .into()
    };
    book_rows(&core.parcels, &building, area, all_blocks, zoned_blocks)
}

/// The rows and the summary of [`parcels_with`] for a parcel book alone: `building` names the
/// building standing on a built parcel.
pub(in super::super) fn book_rows(
    book: &ParcelBook,
    building: &dyn Fn(u64) -> Value,
    area: Option<[f32; 4]>,
    all_blocks: bool,
    zoned_blocks: bool,
) -> (Vec<Value>, Value) {
    let mut rows = Vec::new();
    for line in book.lines().iter() {
        let (points, meets) = outline(&line.points, area);
        if meets {
            let value = match line.value.land_use() {
                Some(u) => land_use_name(u),
                None if line.value.code() == 0 => "erase".to_owned(),
                None => "keep_empty".to_owned(),
            };
            rows.push(json!({"kind": "line", "line": line.id, "value": value, "points": points}));
        }
    }
    let (mut free, mut zoned) = (0usize, 0usize);
    for (block, entry) in book.painted_blocks() {
        for (i, (parcel, &key)) in entry.free_parcels().iter().zip(&entry.keys).enumerate() {
            let land_use = entry.cut.land_use.get(i).copied().flatten();
            let cut = entry.cut.cut_of(i).map(|c| land_use_name(c.least()));
            free += 1;
            zoned += usize::from(land_use.is_some());
            let Some(world) = book.to_world(block, &parcel.polygon) else {
                continue;
            };
            let (polygon, meets) = outline(&world, area);
            if meets {
                rows.push(json!({"kind": "free", "block": block, "parcel": key, "cut": cut,
                    "land_use": land_use.map(land_use_name), "polygon": polygon,
                    "area": area_m2(&world)}));
            }
        }
    }
    let mut blocks = 0usize;
    for (key, entry) in book.painted_blocks() {
        let Some(block) = book.store().block(key) else {
            continue;
        };
        let o = block.origin;
        let world = |p: &[Point]| -> Vec<Point> {
            p.iter().map(|q| [q[0] + o[0], q[1] + o[1]]).collect()
        };
        let (outline, meets) = outline(&world(&block.input.outline), area);
        if !meets {
            continue;
        }
        blocks += 1;
        let mut row = block_row(key, block, &entry.zoning, Some(&entry.cut), outline, &world);
        row["zoned"] = true.into();
        rows.push(row);
        for piece in unparcelled(block, &entry.zoning, &entry.cut).unwrap_or_default() {
            let why = match piece.why {
                Leftover::Left(c) => format!("left by the {} cut", land_use_name(c.least())),
                Leftover::ZonedNotGiven => "zoned frontage, given to no cut".to_owned(),
                Leftover::Unzoned => "unzoned frontage".to_owned(),
                Leftover::Behind => "behind the zoned land".to_owned(),
            };
            let (f, m) = (piece.fronts, |mm: i64| mm as f64 / 1000.0);
            let width = piece.twice_area as f64 / 1000.0 / piece.perimeter_mm.max(1) as f64;
            rows.push(json!({"kind": "unparcelled", "block": key, "why": why,
                "polygon": outline_of(&world(&piece.outer)), "holes": piece.holes.len(),
                "area": piece.twice_area as f64 / 2.0e6, "perimeter": m(piece.perimeter_mm),
                "mean_width": width,
                "fronts": {"zoned": m(f.zoned_mm), "unzoned": m(f.unzoned_mm),
                    "curb_return": m(f.curb_return_mm), "land": m(f.land_mm)}}));
        }
    }
    if all_blocks {
        let none = BlockZoning::default();
        let mut painted: Vec<u64> = book.painted_blocks().map(|(k, _)| k).collect();
        painted.sort_unstable();
        for block in book.store().road_blocks().blocks {
            let key = block.input.key;
            if painted.binary_search(&key).is_ok() {
                continue;
            }
            let o = block.origin;
            let world = |p: &[Point]| -> Vec<Point> {
                p.iter().map(|q| [q[0] + o[0], q[1] + o[1]]).collect()
            };
            let (outline, meets) = outline(&world(&block.input.outline), area);
            if !meets {
                continue;
            }
            blocks += 1;
            let mut row = block_row(key, &block, &none, None, outline, &world);
            row["zoned"] = false.into();
            rows.push(row);
        }
    }
    let built = book.built();
    for (id, record) in built.iter() {
        let (polygon, meets) = outline(&record.polygon, area);
        if meets {
            let building = building(id);
            rows.push(
                json!({"kind": "built", "built": id, "land_use": land_use_name(record.land_use),
                "generation": record.build_generation, "building": building, "polygon": polygon,
                "area": area_m2(&record.polygon)}),
            );
        }
    }
    let mut summary = json!({"lines": book.lines().len(),
        "painted_blocks": book.painted_block_count(), "free_parcels": free,
        "zoned": zoned, "built_parcels": built.len(), "blocks": blocks});
    if zoned_blocks {
        zoned_rows(book, area, &mut rows, &mut summary);
    }
    (rows, summary)
}

// `--zoned-blocks`: the maker's blocks on the book's lines, built parcels and taken land, each
// matched by the lines and cut by the cut of 20.3 as the book cuts a block (`with_built`).
fn zoned_rows(
    book: &ParcelBook,
    area: Option<[f32; 4]>,
    rows: &mut Vec<Value>,
    summary: &mut Value,
) {
    let built = book.built();
    let mut polygons: Vec<Vec<Point>> = built.iter().map(|(_, r)| r.polygon.clone()).collect();
    polygons.extend(built.taken_iter().flat_map(|(_, land)| land.iter().cloned()));
    let made = book.store().zoned_blocks(book.lines(), &polygons);
    let (mut listed, mut free) = (0usize, 0usize);
    for block in &made.blocks {
        let key = block.input.key;
        let o = block.origin;
        let world = |p: &[Point]| -> Vec<Point> {
            p.iter().map(|q| [q[0] + o[0], q[1] + o[1]]).collect()
        };
        let (outline, meets) = outline(&world(&block.input.outline), area);
        if !meets {
            continue;
        }
        listed += 1;
        let zoning = match Block::new(&block.input) {
            Ok(normal) => match_block(block, &normal, book.lines(), &mut MatchCounters::default()),
            Err(_) => BlockZoning::default(),
        };
        let cut = cut_block(&with_built(block, built, book.world()), &zoning);
        let mut row = block_row(key, block, &zoning, cut.as_ref(), outline, &world);
        row["kind"] = "zoned_block".into();
        row["parted"] = made.parted.binary_search(&key).is_ok().into();
        rows.push(row);
        let Some(cut) = cut else {
            continue;
        };
        for (i, parcel) in cut.parcels[..cut.free as usize].iter().enumerate() {
            free += 1;
            let polygon = world(&parcel.polygon);
            rows.push(json!({"kind": "zoned_free", "block": key,
                "cut": cut.cut_of(i).map(|c| land_use_name(c.least())),
                "land_use": cut.land_use.get(i).copied().flatten().map(land_use_name),
                "polygon": outline_of(&polygon), "area": area_m2(&polygon)}));
        }
    }
    let c = made.counters;
    summary["zoned_blocks"] = listed.into();
    summary["zoned_free"] = free.into();
    summary["zoned_counters"] = json!({"cells_read": c.cells_read, "curb_edges": c.curb_edges,
        "zoned_edges": c.zoned_edges, "shapes": c.shapes, "overlays": c.overlays,
        "overlay_vertices": c.overlay_vertices, "parts": c.parts, "dropped": c.dropped,
        "parted": c.parted, "largest_outline": c.largest_outline,
        "defects": made.defects.len()});
}

fn outline_of(polygon: &[Point]) -> Value {
    outline(polygon, None).0
}

// A zoned block's row: its land, its outline with each edge's kind and side, its sides, its
// zoning, its cuts (the land each gave the kernel, in world metres, and why it gave no parcel),
// and its input in the block's integer frame.
fn block_row(
    key: u64,
    block: &RoadBlock,
    zoning: &BlockZoning,
    cut: Option<&FrontageCut>,
    outline: Value,
    world: &dyn Fn(&[Point]) -> Vec<Point>,
) -> Value {
    let input = &block.input;
    let kind = |k: EdgeKind| match k {
        EdgeKind::Land => "land",
        EdgeKind::Street => "street",
        EdgeKind::CurbReturn => "curb_return",
    };
    let edges: Vec<Value> = (input.edge_kind.iter().zip(&input.edge_side))
        .map(|(&k, &s)| {
            let side = (k == EdgeKind::Street && s != NO_SIDE).then_some(s);
            json!({"kind": kind(k), "side": side})
        })
        .collect();
    let sides: Vec<Value> = (input.sides.iter())
        .map(|s| json!({"start_key": s.start_key, "end_key": s.end_key, "dead_end": s.dead_end}))
        .collect();
    let zoned: Vec<Value> = (zoning.sides.iter())
        .map(|pieces| {
            let pieces: Vec<Value> = (pieces.iter())
                .map(|z| json!([z.start, z.end, z.value.code()]))
                .collect();
            json!(pieces)
        })
        .collect();
    let cuts: Vec<Value> = (cut.iter().flat_map(|cut| cut.cuts.iter().map(move |r| (cut, r))))
        .map(|(cut, record)| {
            let parts: Vec<Value> = (cut.parts.iter().filter(|p| p.cut == record.cut))
                .map(|p| outline_of(&world(p.block.outline())))
                .collect();
            let no_parcels = record.no_parcels.map(|n| match n {
                NoParcels::Taken => "taken".to_owned(),
                NoParcels::TooSmall => "too_small".to_owned(),
                NoParcels::Failed(cause) => format!("failed: {cause:?}"),
            });
            json!({"cut": land_use_name(record.cut.least()),
                "zoned_m": record.zoned_mm as f64 / 1000.0, "given": parts,
                "no_parcels": no_parcels})
        })
        .collect();
    let land = match block.land {
        BlockLand::Closed => json!("closed"),
        BlockLand::Large { cell } => json!({"large": [cell.0, cell.1]}),
    };
    json!({"kind": "block", "block": key, "land": land, "outline": outline, "edges": edges,
        "sides": sides, "zoning": zoned, "cuts": cuts,
        "input": {"origin": block.origin, "outline": input.outline,
            "kinds": input.edge_kind.iter().map(|&k| k as u8).collect::<Vec<u8>>(),
            "edge_sides": input.edge_side,
            "built": input.built.iter().map(|b| &b.polygon).collect::<Vec<_>>()}})
}

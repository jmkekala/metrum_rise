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

use super::super::stage::land_use_name;
use crate::nodes::sim::core::SimCore;
use crate::simulation::parcels::types::Point;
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

/// The rows and the summary.
pub(super) fn parcels(core: &mut SimCore, area: Option<[f32; 4]>) -> (Vec<Value>, Value) {
    core.adopt_pending_cell_lots();
    let book = &core.parcels;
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
    let built = book.built();
    for (id, record) in built.iter() {
        let (polygon, meets) = outline(&record.polygon, area);
        if meets {
            let building = (core.allocator.parcel_buildings.get(&id))
                .and_then(|&h| core.allocator.building_handles.resolve(h));
            rows.push(
                json!({"kind": "built", "built": id, "land_use": land_use_name(record.land_use),
                "generation": record.build_generation, "building": building, "polygon": polygon,
                "area": area_m2(&record.polygon)}),
            );
        }
    }
    let summary = json!({"lines": book.lines().len(),
        "painted_blocks": book.painted_block_count(), "free_parcels": free,
        "zoned": zoned, "built_parcels": built.len()});
    (rows, summary)
}

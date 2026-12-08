// SPDX-License-Identifier: GPL-3.0-or-later

//! The hedge on a generated plot's border (`PARCEL-13` round P13d, `docs/parcels.md` section
//! 21.3, step 8): laid on the built parcel's polygon when the yards are published, and, at the
//! removal of a yard on a built parcel, its modules on a line a standing neighbour with a
//! generated plot shares handed to that neighbour's yard record.
//!
//! **One hedge on a shared line, with no state beyond the yard records.** A stretch of a side or
//! rear edge is laid unless a standing built parcel with a generated plot lies across it
//! (`border_stretches`): at a placement every standing neighbour was built first (built ids
//! only rise, the lower-id rule), so whoever stood first holds the line. At a removal the
//! modules on such a line pass to the neighbour's record, which removes them when it goes in
//! turn; so a house that lays its border again, or comes back by an undo, finds its shared
//! lines held. No plant pops in or out on a line whose other house still stands, and a
//! save holds the records as it holds every yard's.
//!
//! **Cost.** Both run at a placement, a removal, a level change, an undo, an asset reload or a
//! road edit that moved a house's attachment, never in a tick or a frame: a placement is
//! `O(n k)` for the parcel's `n` edges and its touching neighbours' `k` edges (`O(c log B)` to
//! find them by the book's cell index), the frontage's `O(b s n)`, the rows' sampled cut and
//! one `plan_row` per row; a removal `O(m k)` for its `m` modules.

use super::*;
use crate::debug::work::{Work, add as count};
use crate::simulation::buildings::allocator::yard::{YardHedgeRowWorld, YardKey};
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::parcels::plot::border::{
    BorderScratch, Neighbour, border_stretches, frontage_of,
};
use crate::simulation::parcels::types::Point;
use brush::HEDGE_LOW_PRESET;
use placement::{YARD_SHARE_M, plan_row_beside};
use std::collections::BTreeMap;

// How near a module's centre must lie to a neighbour's edge line to stand on it: the rows are
// planned on the line from its millimetre ends, so this absorbs only `f32` rounding.
const ON_LINE_M: f64 = 0.05;
// A module runs with an edge when |cos| of their angle is at least this (`HEDGE_COLLINEAR_COS`).
const WITH_EDGE_COS: f64 = 0.97;

// The building index standing on the built parcel `id` with a generated plot, if any.
fn generated_on(core: &SimCore, id: u64) -> Option<usize> {
    let handle = *core.allocator.parcel_buildings.get(&id)?;
    let index = core.allocator.building_handles.resolve(handle)?;
    let site = core.allocator.site_of(index)?;
    site.is_generated().then_some(index)
}

// The box of a polygon, world millimetres: `[least x, least y, greatest x, greatest y]`.
fn polygon_box(polygon: &[Point]) -> [i64; 4] {
    polygon
        .iter()
        .fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        })
}

// Whether two boxes touch, within the lattice rounding of a shared line.
fn boxes_touch(a: [i64; 4], b: [i64; 4]) -> bool {
    a[0] <= b[2] + 2 && b[0] <= a[2] + 2 && a[1] <= b[3] + 2 && b[1] <= a[3] + 2
}

// The world rows of the border of the house on the built parcel of `key` (step 8): the
// stretches of its polygon with the lower-id rule against its touching neighbours with
// generated plots, the street rows first so the side rows join them, cut at the paving and the
// walls. `None` when no house of that build stands there on a generated plot.
fn border_rows(core: &SimCore, key: YardKey) -> Option<Vec<YardHedgeRowWorld>> {
    let LandKind::Built(id) = LandId::from_raw(key.0).kind() else {
        return None;
    };
    let index = generated_on(core, id)?;
    if core.allocator.buildings[index].build_generation != key.1 {
        return None;
    }
    let book = &core.parcels;
    let built = book.built();
    let polygon = &built.get(id)?.polygon;
    let mut front = Vec::new();
    frontage_of(book, polygon, &mut front);
    let own = polygon_box(polygon);
    let mut ids = Vec::new();
    built.in_box(book.world(), own, &mut ids);
    let neighbours: Vec<Neighbour<'_>> = (ids.iter())
        .filter(|&&other| other != id)
        .filter_map(|&other| {
            let record = built.get(other)?;
            (boxes_touch(own, polygon_box(&record.polygon)) && generated_on(core, other).is_some())
                .then_some(Neighbour {
                    id: other,
                    polygon: &record.polygon,
                })
        })
        .collect();
    let mut stretches = Vec::new();
    // The lower-id rule: a neighbour with a generated plot of lower id keeps its stretch, built
    // first (ids only rise). Two plots placed before one publication (a shop set beside a shop
    // in the same frame, round P13e2) each find the other standing, so a plot given as of the
    // highest id (as round P13d had it) left their shared line bare. When a standing house lays
    // its border again (a level change, an asset reload, a road edit) or an undo gives a house
    // back, a higher-id neighbour holds the line, handed to it at the removal, and the rows'
    // `YARD_SHARE_M` test lays no module beside it.
    border_stretches(
        polygon,
        &front,
        id,
        &neighbours,
        &mut BorderScratch::default(),
        &mut stretches,
    );
    stretches.sort_by_key(|stretch| !stretch.street);
    Some(core.allocator.border_rows(index, &stretches))
}

/// Lays the low hedge on the border of the house of `key` on its generated plot and records it
/// as the yard's hedge: each row by `plan_row` as an authored yard's, so a module beside a
/// hedge already standing within `YARD_SHARE_M` across (a neighbour's, or one handed to it) is
/// not laid again; the border's own rows do not count (`plan_row_beside`). Nothing when no such house stands.
pub(super) fn lay_border(core: &mut SimCore, key: YardKey, layout: &PatchLayout) {
    let (Some(rows), Some(preset)) = (border_rows(core, key), preset(HEDGE_LOW_PRESET)) else {
        return;
    };
    count(Work::BorderPlans, 1);
    let mut laid = Vec::new();
    for row in rows {
        let join = [row.join_from, row.join_to];
        let modules = plan_row_beside(
            core,
            preset,
            row.from,
            row.to,
            join,
            Some(YARD_SHARE_M),
            Some(&laid),
        );
        for (cell, plant) in modules {
            // Two rows meeting on a straight line (a vertex between collinear edges, as a joined
            // plot's polygon has where its parcels met) both end on the same module: it is laid
            // and recorded once (round P13e2). O(m) a module for the `m` laid, at a placement.
            if laid.iter().any(|&(c, p)| c == cell && p == plant) {
                continue;
            }
            core.vegetation_edits.add(cell, plant);
            core.vegetation_edits
                .bump_patch(layout.key(plant.x, plant.z));
            laid.push((cell, plant));
        }
    }
    count(Work::BorderModules, laid.len() as u64);
    core.vegetation_edits.record_yard_hedge(key, laid);
}

/// The hand-over at a removal (step 8): of the hedge modules `laid` that the removed yard of
/// `key` recorded, those still standing on a side or rear line of a standing built parcel with
/// a generated plot (the module's centre within 5 cm of the parcel's edge, running with it,
/// within its extent) are added to that neighbour's yard record, the lowest id first; the rest
/// is returned for today's removal. A yard not on a built parcel hands nothing over.
pub(super) fn hand_over(
    core: &mut SimCore,
    key: YardKey,
    laid: Vec<(VegetationCell, Plant)>,
) -> Vec<(VegetationCell, Plant)> {
    if laid.is_empty() || !matches!(LandId::from_raw(key.0).kind(), LandKind::Built(_)) {
        return laid;
    }
    let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
    let around = (laid.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, (_, p)| {
        let (x, z) = (mm(p.x), mm(p.z));
        [b[0].min(x), b[1].min(z), b[2].max(x), b[3].max(z)]
    });
    let book = &core.parcels;
    let built = book.built();
    let mut ids = Vec::new();
    built.in_box(book.world(), around, &mut ids);
    // the standing neighbours with generated plots near the modules: their yard key and edges
    let neighbours: Vec<(YardKey, &[Point])> = (ids.iter())
        .filter_map(|&id| {
            let record = built.get(id)?;
            let index = generated_on(core, id)?;
            let b = &core.allocator.buildings[index];
            Some((
                (b.parcel_id.raw(), b.build_generation),
                record.polygon.as_slice(),
            ))
        })
        // a house laying its border again still stands: it hands nothing to itself
        .filter(|&(to, _)| to != key)
        .collect();
    let mut handed: BTreeMap<YardKey, Vec<(VegetationCell, Plant)>> = BTreeMap::new();
    let mut rest = Vec::with_capacity(laid.len());
    for (cell, plant) in laid {
        let standing = core.vegetation_edits.cell(cell).1.contains(&plant);
        let to = (standing)
            .then(|| {
                (neighbours.iter())
                    .find(|(_, polygon)| on_an_edge(polygon, &plant))
                    .map(|&(key, _)| key)
            })
            .flatten();
        match to {
            Some(to) => handed.entry(to).or_default().push((cell, plant)),
            None => rest.push((cell, plant)),
        }
    }
    for (to, modules) in handed {
        count(Work::BorderHandedOver, modules.len() as u64);
        core.vegetation_edits.record_yard_hedge(to, modules);
    }
    rest
}

// Whether the hedge module `plant` stands on an edge of `polygon` (world millimetres): its centre
// within `ON_LINE_M` of the edge's line and within its extent, the module running with it.
// `O(n)` for the polygon's `n` edges.
fn on_an_edge(polygon: &[Point], plant: &Plant) -> bool {
    let (x, z) = (f64::from(plant.x), f64::from(plant.z));
    let yaw = f64::from(plant.yaw);
    let along = (yaw.cos(), -yaw.sin());
    let n = polygon.len();
    (0..n).any(|i| {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        let (ax, az) = (a[0] as f64 / 1000.0, a[1] as f64 / 1000.0);
        let (dx, dz) = ((b[0] - a[0]) as f64 / 1000.0, (b[1] - a[1]) as f64 / 1000.0);
        let length = (dx * dx + dz * dz).sqrt();
        if length == 0.0 {
            return false;
        }
        let (ux, uz) = (dx / length, dz / length);
        let (px, pz) = (x - ax, z - az);
        let t = px * ux + pz * uz;
        (px * uz - pz * ux).abs() <= ON_LINE_M
            && (-ON_LINE_M..=length + ON_LINE_M).contains(&t)
            && (along.0 * ux + along.1 * uz).abs() >= WITH_EDGE_COS
    })
}

/// Whether the game lays a low hedge module like `plant` at `at` with `yaw` (`authored_clear`:
/// on no road, building site or ground too steep), for the border tests' gap rule (round
/// P13e2). O(1) samples.
#[cfg(test)]
pub(crate) fn hedge_module_clear(core: &SimCore, plant: &Plant, at: [f32; 2], yaw: f32) -> bool {
    let plant = Plant {
        x: at[0],
        z: at[1],
        yaw,
        ..*plant
    };
    placement::authored_clear(core, &plant)
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The hedge on a generated plot's border in the running game (`PARCEL-13` round P13d,
//! `docs/parcels.md` section 21.3, step 8): a row of four house parcels of the painted town
//! built and removed in every order of two neighbours, one hedge on every shared line at every
//! step, no line bare beside a standing house, the openings where the paving crosses the street
//! row and nowhere else, and the yard records the same after a save and a load.

use super::save_cases::save_and_load;
use super::*;
use crate::simulation::buildings::allocator::parcel_slot_tests::{HOUSE, painted_town};
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::parcels::plot::border::frontage_of;
use crate::simulation::parcels::types::Point;
use crate::simulation::vegetation::edits::{AuthoredPlant, VegetationCell};
use std::collections::BTreeMap;

fn temp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "metrum-border-{name}-{}.sqlite",
        std::process::id()
    ))
}

// A plant's identity across the stores: its cell and its fields' bits, a zero's sign aside (a
// save's real column does not keep it, and the game compares plants by value).
pub(super) type ModuleKey = ([i32; 3], [u32; 4], u8, u8);

type Point2 = [f64; 2];

fn module_key(cell: VegetationCell, p: &AuthoredPlant) -> ModuleKey {
    (
        [cell.layer as i32, cell.x, cell.z],
        [p.x, p.z, p.yaw, p.scale].map(|v| (v + 0.0).to_bits()),
        p.species,
        p.variant,
    )
}

// Every recorded yard hedge module with the key of the record that holds it.
fn owners(core: &SimCore) -> BTreeMap<ModuleKey, (u64, u32)> {
    let mut owner = BTreeMap::new();
    for (&key, laid) in core.vegetation_edits.yard_hedges() {
        for (cell, plant) in laid {
            let previous = owner.insert(module_key(*cell, plant), key);
            assert!(previous.is_none(), "a module recorded twice: {plant:?}");
        }
    }
    owner
}

// How far across a line a standing hedge keeps a row from being laid beside it (`YARD_SHARE_M`),
// with the rows' `f32` rounding.
const SHARE_M: f64 = 2.5 + 0.05;

// The distance from `p` to the segment `a`-`b`, metres.
fn to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (d, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let l2 = d[0] * d[0] + d[1] * d[1];
    let t = if l2 > 0.0 {
        ((q[0] * d[0] + q[1] * d[1]) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((q[0] - d[0] * t).powi(2) + (q[1] - d[1] * t).powi(2)).sqrt()
}

// Whether `p` lies in the polygon `ring` (either winding).
fn inside(p: [f64; 2], ring: &[[f64; 2]]) -> bool {
    let mut odd = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
        {
            odd = !odd;
        }
    }
    odd
}

// The distance from `p` to the polygon `ring`: zero inside.
fn to_polygon(p: [f64; 2], ring: &[[f64; 2]]) -> f64 {
    if inside(p, ring) {
        return 0.0;
    }
    (0..ring.len())
        .map(|i| to_segment(p, ring[i], ring[(i + 1) % ring.len()]))
        .fold(f64::INFINITY, f64::min)
}

/// What the border of every house on a generated plot holds (bars P13d-1 and P13d-2), checked
/// on the game's own state; returns the openings of the street rows and the modules on lines
/// two standing houses share:
///
/// - every yard record of a built parcel names a standing building of that build; every
///   recorded module stands, none is recorded twice, and no hedge module stands unrecorded;
/// - on each side or rear edge of a house's parcel, modules stand along the whole edge (centres
///   at most a module apart, the ends within 1.6 m of the corners), its own or, within
///   `YARD_SHARE_M` across, a standing hedge it is not laid beside, a longer gap only where the
///   game refuses a module at its middle (round P13e2), and two modules within a
///   quarter of a module of each other belong to one record: one hedge on the line, whoever
///   laid it;
/// - on each frontage edge the row stands 750 mm inside, and it is open only where the house's
///   paving crosses it: no module within 0.6 m of the paving, and every gap over a module
///   long has paving within 1.6 m of its middle.
pub(crate) fn check_borders(core: &SimCore, name: &str) -> (usize, usize) {
    let owner = owners(core);
    for (&key, _) in core.vegetation_edits.yard_hedges() {
        if let LandKind::Built(id) = LandId::from_raw(key.0).kind() {
            let standing = (core.allocator.parcel_buildings.get(&id))
                .and_then(|&h| core.allocator.building_handles.resolve(h))
                .is_some_and(|i| core.allocator.buildings[i].build_generation == key.1);
            assert!(standing, "{name}: the record {key:?} of a building gone");
        }
    }
    // each hedge module's centre, direction and record, and one module as the low hedge's plant
    let mut modules: Vec<(Point2, Point2, (u64, u32))> = Vec::new();
    let mut template: Option<AuthoredPlant> = None;
    for cell in core.vegetation_edits.sorted_cells() {
        for plant in core.vegetation_edits.cell(cell).1 {
            if crate::nodes::simulation_node::vegetation_api::is_hedge(plant) {
                let key = *owner
                    .get(&module_key(cell, plant))
                    .unwrap_or_else(|| panic!("{name}: a hedge module no yard records: {plant:?}"));
                template.get_or_insert(*plant);
                let yaw = f64::from(plant.yaw);
                modules.push((
                    [f64::from(plant.x), f64::from(plant.z)],
                    [yaw.cos(), -yaw.sin()],
                    key,
                ));
            }
        }
    }
    assert_eq!(
        modules.len(),
        owner.len(),
        "{name}: every recorded module stands"
    );
    let (mut openings, mut shared) = (0, 0);
    let mut front = Vec::new();
    for (&id, &handle) in &core.allocator.parcel_buildings {
        let Some(index) = core.allocator.building_handles.resolve(handle) else {
            continue;
        };
        let site = core.allocator.site_of(index).unwrap();
        if !site.is_generated() {
            continue;
        }
        let b = &core.allocator.buildings[index];
        // a fenced plot's border is the fence's tests' (round P13v, `fence_cases`)
        if core.lot_fences.holds((b.parcel_id.raw(), b.build_generation)) {
            continue;
        }
        // a row house lays no border and holds no hedge (round P13w), nor a shop since round
        // BG2: its neighbours' checks cover the lines it shares with them
        let bare = (site.asset.plots.as_ref())
            .and_then(|plots| plots.as_ref().ok())
            .is_some_and(|plots| {
                plots.recipe().border() == crate::simulation::parcels::plot::BorderKind::Bare
            });
        if bare {
            let key = (b.parcel_id.raw(), b.build_generation);
            assert!(
                core.vegetation_edits.yard_record(key)[0].is_none_or(|laid| laid.is_empty()),
                "{name}: built id {id}: a bare plot holds a hedge"
            );
            continue;
        }
        let polygon = &core.parcels.built().get(id).unwrap().polygon;
        frontage_of(&core.parcels, polygon, &mut front);
        let frontage = site.asset.manifest.building_frontage_forward();
        let paving: Vec<Vec<[f64; 2]>> = (site.surfaces.iter())
            .map(|s| {
                (s.vertices.iter())
                    .map(|v| {
                        let w = crate::simulation::buildings::allocator::building_local_xz_pos(
                            b,
                            [v[0], 0.0, v[1]],
                            frontage,
                        );
                        [f64::from(w.x), f64::from(w.y)]
                    })
                    .collect()
            })
            .collect();
        let m = |p: Point| [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0];
        let n = polygon.len();
        for i in 0..n {
            let (a, c) = (m(polygon[i]), m(polygon[(i + 1) % n]));
            let d = [c[0] - a[0], c[1] - a[1]];
            let length = (d[0] * d[0] + d[1] * d[1]).sqrt();
            let u = [d[0] / length, d[1] / length];
            // the modules running with the edge, by their place along it and across (left of it
            // is inside: the polygon is counter-clockwise)
            let line = |across: f64, reach: f64| -> Vec<(f64, (u64, u32))> {
                let mut on: Vec<(f64, (u64, u32))> = (modules.iter())
                    .filter(|(_, along, _)| (along[0] * u[0] + along[1] * u[1]).abs() >= 0.97)
                    .filter_map(|&(p, _, key)| {
                        let q = [p[0] - a[0], p[1] - a[1]];
                        let t = q[0] * u[0] + q[1] * u[1];
                        let left = u[0] * q[1] - u[1] * q[0];
                        ((left - across).abs() <= 0.05 && t >= -reach && t <= length + reach)
                            .then_some((t, key))
                    })
                    .collect();
                on.sort_by(|x, y| x.0.total_cmp(&y.0));
                on
            };
            if front[i] {
                let row = line(0.75, 0.0);
                for w in row.windows(2) {
                    if w[1].0 - w[0].0 > 1.0 + 1e-3 {
                        openings += 1;
                        let t = (w[0].0 + w[1].0) / 2.0;
                        let mid = [a[0] + u[0] * t - u[1] * 0.75, a[1] + u[1] * t + u[0] * 0.75];
                        let near = paving.iter().any(|ring| to_polygon(mid, ring) <= 1.6);
                        assert!(
                            near,
                            "{name}: built id {id}: an opening with no paving at {mid:?}"
                        );
                    }
                }
                continue;
            }
            // an edge shorter than a module (a seam's 5 mm jog between land uses, 20.3) holds
            // none: its corners' modules close it (round P13e2)
            if length < 1.0 {
                continue;
            }
            let on = line(0.0, 0.6);
            // The line is covered by this record's row or by a hedge standing within
            // `YARD_SHARE_M` across it, which the row is not laid beside (round P13e2: an
            // authored neighbour's yard hedge on a line a shop shares with it).
            let cover: Vec<f64> = {
                let mut cover: Vec<f64> = (modules.iter())
                    .filter(|(_, along, _)| (along[0] * u[0] + along[1] * u[1]).abs() >= 0.97)
                    .filter_map(|&(p, _, _)| {
                        let q = [p[0] - a[0], p[1] - a[1]];
                        let t = q[0] * u[0] + q[1] * u[1];
                        let left = u[0] * q[1] - u[1] * q[0];
                        (left.abs() <= SHARE_M && t >= -0.6 && t <= length + 0.6).then_some(t)
                    })
                    .collect();
                cover.sort_by(f64::total_cmp);
                cover
            };
            // A stretch the row leaves where the game refuses a module (`authored_clear`: an
            // authored neighbour's site or its graded ground reaching the line, round P13e2):
            // the low hedge's module at the gap's middle, running with the edge, is refused.
            // a stretch a standing fenced plot's bay covers is that plot's (round P13v)
            let fenced = |t: f64| {
                let p = [a[0] + u[0] * t, a[1] + u[1] * t];
                (core.lot_fences.plans.values()).any(|plot| {
                    plot.plan.bays.iter().any(|bay| {
                        let (f, g) = (m(bay.from), m(bay.to));
                        let d = [g[0] - f[0], g[1] - f[1]];
                        let l2 = d[0] * d[0] + d[1] * d[1];
                        let s = (((p[0] - f[0]) * d[0] + (p[1] - f[1]) * d[1]) / l2).clamp(0.0, 1.0);
                        (p[0] - f[0] - d[0] * s).hypot(p[1] - f[1] - d[1] * s) <= 0.05
                    })
                })
            };
            let refused = |t0: f64, t1: f64| {
                let t = (t0 + t1) / 2.0;
                if fenced(t) {
                    return true;
                }
                template.is_some_and(|plant| {
                    let at = [(a[0] + u[0] * t) as f32, (a[1] + u[1] * t) as f32];
                    let yaw = (-u[1]).atan2(u[0]) as f32;
                    !crate::nodes::simulation_node::vegetation_api::hedge_module_clear(
                        core, &plant, at, yaw,
                    )
                })
            };
            if cover.is_empty() {
                assert!(
                    refused(0.0, length),
                    "{name}: built id {id} edge {i} of {length} bare"
                );
                continue;
            }
            assert!(
                cover[0] <= 1.6 || refused(0.0, cover[0]),
                "{name}: built id {id} edge {i} starts at {}",
                cover[0]
            );
            let last = cover[cover.len() - 1];
            assert!(
                last >= length - 1.6 || refused(last, length),
                "{name}: built id {id} edge {i} ends at {last} of {length}"
            );
            for w in cover.windows(2) {
                assert!(
                    w[1] - w[0] <= 1.0 + 1e-3 || refused(w[0], w[1]),
                    "{name}: built id {id} edge {i} of {length} gap from {} to {}; polygon {polygon:?}; cover {cover:?}",
                    w[0],
                    w[1]
                );
            }
            for w in on.windows(2) {
                if w[1].0 - w[0].0 < 0.25 {
                    assert_eq!(
                        w[0].1, w[1].1,
                        "{name}: built id {id} edge {i}: two hedges at {}",
                        w[0].0
                    );
                }
            }
            if on.iter().any(|(_, key)| key.0 != b.parcel_id.raw()) {
                shared += on.len();
            }
        }
        check_corners(&modules, polygon, &front, &paving, name, id);
        // every module of the house's record stands on its parcel: inside it or on its line
        // (round P13o: no corner joint on the sidewalk)
        let ring: Vec<Point2> = polygon.iter().map(|&p| m(p)).collect();
        for (p, _, key) in &modules {
            if *key == (b.parcel_id.raw(), b.build_generation) {
                assert!(
                    to_polygon(*p, &ring) <= 0.05,
                    "{name}: built id {id}: a module off its parcel at {p:?}; polygon {polygon:?}; modules near {:?}",
                    (modules.iter())
                        .filter(|(q, ..)| (q[0] - p[0]).hypot(q[1] - p[1]) < 3.0)
                        .collect::<Vec<_>>()
                );
            }
        }
        // no module of any record within 0.6 m of the house's paving
        for (p, _, _) in &modules {
            for ring in &paving {
                assert!(
                    to_polygon(*p, ring) >= 0.6 - 1e-3,
                    "{name}: built id {id}: a module on the paving at {p:?}"
                );
            }
        }
    }
    (openings, shared)
}

// The corners of a house's border (round P13o, the user's pictures of 2026-12-09): at every
// corner between two edges that carry a row (a metre or more; the short edges between them,
// a curb return's chords or a seam piece, carry none), the two rows meet: from the modules of
// the one row near the corner a chain of standing hedge modules, each centre at most a module
// from the next (the gap rule along one row), reaches the other row's, within 3 m of the
// corner's ends. A corner where either row has no module that near (cut at the paving) is not
// asked; a chain broken where paving lies within 1.6 m of the break is an opening.
fn check_corners(
    modules: &[(Point2, Point2, (u64, u32))],
    polygon: &[Point],
    front: &[bool],
    paving: &[Vec<Point2>],
    name: &str,
    id: u64,
) {
    let m = |p: Point| [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0];
    let n = polygon.len();
    let length = |i: usize| {
        let (a, c) = (m(polygon[i]), m(polygon[(i + 1) % n]));
        (c[0] - a[0]).hypot(c[1] - a[1])
    };
    let rowed: Vec<usize> = (0..n).filter(|&i| length(i) >= 1.0).collect();
    let distance = |p: Point2, q: Point2| (p[0] - q[0]).hypot(p[1] - q[1]);
    for (k, &i) in rowed.iter().enumerate() {
        let j = rowed[(k + 1) % rowed.len()];
        let (p, q) = (m(polygon[(i + 1) % n]), m(polygon[j]));
        let middle = [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
        let reach = distance(p, q) / 2.0 + 3.0;
        let near: Vec<(Point2, Point2)> = (modules.iter())
            .filter(|(c, ..)| distance(*c, middle) <= reach)
            .map(|&(c, along, _)| (c, along))
            .collect();
        // the modules of edge `e`'s row near the corner: running with it, on its row's line
        let row = |e: usize| -> Vec<usize> {
            let (a, c) = (m(polygon[e]), m(polygon[(e + 1) % n]));
            let l = length(e);
            let u = [(c[0] - a[0]) / l, (c[1] - a[1]) / l];
            let line = if front[e] { 0.75 } else { 0.0 };
            (0..near.len())
                .filter(|&x| {
                    let (centre, along) = near[x];
                    let q = [centre[0] - a[0], centre[1] - a[1]];
                    (along[0] * u[0] + along[1] * u[1]).abs() >= 0.97
                        && ((u[0] * q[1] - u[1] * q[0]) - line).abs() <= 0.05
                })
                .collect()
        };
        let (from, to) = (row(i), row(j));
        if from.is_empty() || to.is_empty() {
            continue;
        }
        let mut reached = vec![false; near.len()];
        let mut stack = from.clone();
        for &x in &from {
            reached[x] = true;
        }
        while let Some(x) = stack.pop() {
            for y in 0..near.len() {
                if !reached[y] && distance(near[x].0, near[y].0) <= 1.0 + 1e-3 {
                    reached[y] = true;
                    stack.push(y);
                }
            }
        }
        if to.iter().any(|&y| reached[y]) {
            continue;
        }
        // the break: the nearest pair across it
        let (x, y) = (0..near.len())
            .filter(|&x| reached[x])
            .flat_map(|x| {
                (0..near.len())
                    .filter(|&y| !reached[y])
                    .map(move |y| (x, y))
            })
            .min_by(|a, b| {
                distance(near[a.0].0, near[a.1].0).total_cmp(&distance(near[b.0].0, near[b.1].0))
            })
            .unwrap();
        let (x, y) = (near[x].0, near[y].0);
        let mid = [(x[0] + y[0]) / 2.0, (x[1] + y[1]) / 2.0];
        assert!(
            paving.iter().any(|ring| to_polygon(mid, ring) <= 1.6),
            "{name}: built id {id}: the rows of edges {i} and {j} do not meet: {:.3} m from {:?} to {:?}; polygon {polygon:?}",
            distance(x, y),
            x,
            y
        );
    }
}

// The yard records and every hedge module standing (sorted), for comparing two games.
pub(super) type Hedges = (Vec<((u64, u32), Vec<ModuleKey>)>, Vec<ModuleKey>);

pub(super) fn hedges(core: &SimCore) -> Hedges {
    let records = (core.vegetation_edits.yard_hedges())
        .map(|(&key, laid)| (key, laid.iter().map(|(c, p)| module_key(*c, p)).collect()))
        .collect();
    let mut standing = Vec::new();
    for cell in core.vegetation_edits.sorted_cells() {
        for plant in core.vegetation_edits.cell(cell).1 {
            if crate::nodes::simulation_node::vegetation_api::is_hedge(plant) {
                standing.push(module_key(cell, plant));
            }
        }
    }
    standing.sort_unstable();
    (records, standing)
}

// Asserts two games' hedges equal, naming the first difference.
pub(super) fn assert_hedges_equal(a: &SimCore, b: &SimCore, name: &str) {
    let (x, y) = (hedges(a), hedges(b));
    assert!(x == y, "{name}: the hedges after a load");
}

// The free parcel of the painted town's house block holding the world point `at` (metres): its
// key.
fn free_parcel_at(core: &SimCore, at: [f64; 2]) -> Option<u64> {
    let block = crate::simulation::parcels::book::tests::block_at(core, at[0] as f32, at[1] as f32);
    let entry = core.parcels.free_block(block)?;
    let o = entry.origin;
    let local = [
        (at[0] * 1000.0) as i64 - o[0],
        (at[1] * 1000.0) as i64 - o[1],
    ];
    let i = (entry.free_parcels().iter())
        .position(|p| crate::simulation::parcels::paint::holds(&p.polygon, local))?;
    Some(entry.keys[i])
}

// The slot of `asset` on the free parcel `key`, resolved and not placed.
fn slot_on(
    core: &SimCore,
    asset: &str,
    key: u64,
) -> Option<crate::simulation::buildings::allocator::ParcelSlot> {
    let plot = core.parcels.free_parcel_to_build(key)?;
    let road_block = core.parcels.block(plot.block)?;
    core.allocator
        .resolve_parcel_slot(
            asset,
            &plot,
            road_block,
            core.config.zone_cell_m,
            &core.zone_profiles,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
        )
        .ok()
}

// Builds `asset` on the free parcel holding `at` through the slot and the placement, publishes
// it; its handle's bits.
pub(super) fn build(core: &mut SimCore, asset: &str, at: [f64; 2]) -> u64 {
    core.adopt_book_and_seal_take();
    let key = free_parcel_at(core, at).expect("a free parcel there");
    let slot = slot_on(core, asset, key).expect("the asset fits");
    let index = core.allocator.place_on_parcel(
        &mut core.parcels,
        slot,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    let handle = core.allocator.building_handles.handle(index).to_bits();
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    handle
}

// Bulldozes the building of `handle` and publishes the removal.
pub(super) fn remove(core: &mut SimCore, handle: u64) {
    let index = (0..core.allocator.buildings.len())
        .find(|&i| core.allocator.building_handles.handle(i).to_bits() == handle)
        .expect("standing");
    assert!(core.bulldoze_building(index));
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
}

// `N` free parcels of the block holding `at` in a row, each sharing a line with the next and
// taking the asset of its place in `assets`: a point inside each (its vertices' mean, the
// parcels being convex). `None` without such a row.
fn row_of<const N: usize>(
    core: &SimCore,
    at: [f32; 2],
    assets: [&str; N],
) -> Option<[[f64; 2]; N]> {
    let block = crate::simulation::parcels::book::tests::block_at(core, at[0], at[1]);
    let entry = core.parcels.free_block(block).unwrap();
    let o = entry.origin;
    let world: Vec<Vec<Point>> = (entry.free_parcels().iter())
        .map(|p| {
            p.polygon
                .iter()
                .map(|q| [q[0] + o[0], q[1] + o[1]])
                .collect()
        })
        .collect();
    // a neighbour takes a stretch: the stretches differ from those with no neighbour (round
    // P13o: edges in one line are one row, so they need not number the polygon's edges)
    let shares = |a: &[Point], b: &[Point]| {
        let (mut out, mut alone) = (Vec::new(), Vec::new());
        let n = [crate::simulation::parcels::plot::border::Neighbour { id: 0, polygon: b, fenced: false }];
        let mut scratch = Default::default();
        let front = vec![false; a.len()];
        for (nbs, out) in [(&n[..], &mut out), (&[][..], &mut alone)] {
            crate::simulation::parcels::plot::border::border_stretches(
                a,
                &front,
                1,
                nbs,
                &mut scratch,
                out,
            );
        }
        out != alone
    };
    let centre = |p: &[Point]| {
        let s = p
            .iter()
            .fold([0.0, 0.0], |s, q| [s[0] + q[0] as f64, s[1] + q[1] as f64]);
        [
            s[0] / p.len() as f64 / 1000.0,
            s[1] / p.len() as f64 / 1000.0,
        ]
    };
    for start in (0..world.len()).filter(|&i| slot_on(core, assets[0], entry.keys[i]).is_some()) {
        let mut chain = vec![start];
        while chain.len() < N {
            let last = chain[chain.len() - 1];
            let Some(next) = (0..world.len()).find(|j| {
                !chain.contains(j)
                    && shares(&world[last], &world[*j])
                    && slot_on(core, assets[chain.len()], entry.keys[*j]).is_some()
            }) else {
                break;
            };
            chain.push(next);
        }
        if chain.len() == N {
            return Some(std::array::from_fn(|k| centre(&world[chain[k]])));
        }
    }
    None
}

/// Bar P13d-2: a row of four house parcels built in every order of two neighbours and removed in
/// every order (the middle pair in all four combinations, a parcel built again among standing
/// neighbours): after every step one hedge on every shared line, none bare beside a standing
/// house, the openings only at the paving (bar P13d-1); the yard records and the standing hedge
/// the same after a save and a load. Also records what a house lays and what a placement and a
/// removal bump (`P13D border` lines).
#[test]
fn a_row_of_four_house_parcels_keeps_one_hedge_on_each_shared_line_in_every_order() {
    // (build order, removal order), parcels 0 to 3 from one end of the row; `B` builds again
    const SEQUENCES: [(&[usize], &[usize]); 4] = [
        (&[0, 1, 2, 3], &[1, 2, 0, 3]),
        (&[3, 2, 1, 0], &[2, 1, 3, 0]),
        (&[0, 1, 2, 3], &[2, 1, 3, 0]),
        (&[3, 2, 1, 0], &[1, 2, 0, 3]),
    ];
    for (s, (builds, removals)) in SEQUENCES.iter().enumerate() {
        let mut core = painted_town();
        let row = row_of(&core, [-100.0, -100.0], [HOUSE; 4]).expect("a row of four parcels");
        let mut handles = [0u64; 4];
        let records = |core: &SimCore| core.vegetation_edits.yard_hedges().count();
        for &k in *builds {
            let epoch = core.vegetation_edits.epoch();
            handles[k] = build(&mut core, HOUSE, row[k]);
            let (openings, shared) = check_borders(&core, &format!("{s} built {k}"));
            eprintln!(
                "P13D border {s} built {k}: patch bumps {}, records {}, street openings {openings}, modules on shared lines {shared}",
                core.vegetation_edits.epoch() - epoch,
                records(&core)
            );
        }
        // an idle publication plans nothing
        let epoch = core.vegetation_edits.epoch();
        core.publish_pending_building_site_changes();
        assert_eq!(core.vegetation_edits.epoch(), epoch, "{s}: idle");
        let path = temp(&format!("row{s}"));
        let loaded = save_and_load(&mut core, &path);
        std::fs::remove_file(path).unwrap();
        assert_hedges_equal(&core, &loaded, &s.to_string());
        for (step, &k) in removals.iter().enumerate() {
            let epoch = core.vegetation_edits.epoch();
            remove(&mut core, handles[k]);
            check_borders(&core, &format!("{s} removed {k}"));
            eprintln!(
                "P13D border {s} removed {k}: patch bumps {}",
                core.vegetation_edits.epoch() - epoch
            );
            // the first parcel removed is built again among its standing neighbours, then goes
            if step == 0 {
                handles[k] = build(&mut core, HOUSE, row[k]);
                check_borders(&core, &format!("{s} built {k} again"));
                let path = temp(&format!("row{s}b"));
                let loaded = save_and_load(&mut core, &path);
                std::fs::remove_file(path).unwrap();
                assert_hedges_equal(&core, &loaded, &s.to_string());
                remove(&mut core, handles[k]);
                check_borders(&core, &format!("{s} removed {k} again"));
            }
        }
        assert_eq!(
            hedges(&core).1.len(),
            0,
            "{s}: no hedge left on the empty row"
        );
    }
}

// Builds `assets` on the row `row` in `builds`' order and removes them in `removals`' order,
// checking every border after each step and the yard records and the standing hedge after a
// save and a load; no hedge is left at the end.
fn build_and_remove(
    core: &mut SimCore,
    row: &[[f64; 2]],
    assets: &[&str],
    (builds, removals): (&[usize], &[usize]),
    name: &str,
) {
    let mut handles = vec![0u64; row.len()];
    for &k in builds {
        handles[k] = build(core, assets[k], row[k]);
        let (openings, shared) = check_borders(core, &format!("{name} built {k}"));
        eprintln!(
            "P13E2 border {name} built {k}: street openings {openings}, modules on shared lines {shared}"
        );
    }
    let path = temp(&format!("p13e2-{name}"));
    let loaded = save_and_load(core, &path);
    std::fs::remove_file(path).unwrap();
    assert_hedges_equal(core, &loaded, name);
    for &k in removals {
        remove(core, handles[k]);
        check_borders(core, &format!("{name} removed {k}"));
    }
    assert_eq!(hedges(core).1.len(), 0, "{name}: no hedge left");
}

/// Round BG2's border table (the user, 2026-12-12: commercial plots have no hedge or fence): a
/// shop on a generated plot lays no border at all. Two shops side by side (a row of the grid
/// town's shop block: kiosk, barber) have nothing between them and no hedge anywhere; a shop
/// beside a house across the land uses' 5 mm seam has the house's hedge on the line they share,
/// once (`check_borders`); in both orders of building and removal, the records and the hedge the
/// same after a save and a load. (Round P13e2 had the shop lay the low hedge.)
#[test]
fn a_shop_lays_no_border_and_a_house_beside_it_holds_the_line() {
    use crate::simulation::buildings::allocator::parcel_slot_tests::{BARBER, KIOSK};
    let shops = [KIOSK, BARBER];
    for (s, (builds, removals)) in [
        (&[0usize, 1][..], &[0usize, 1][..]),
        (&[1, 0][..], &[1, 0][..]),
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("shops {s}");
        let mut core = painted_town();
        let row = row_of(&core, [100.0, -100.0], shops).expect("a row of shop parcels");
        let mut handles = [0u64; 2];
        for &k in builds {
            handles[k] = build(&mut core, shops[k], row[k]);
            let (_, shared) = check_borders(&core, &format!("{name} built {k}"));
            assert_eq!(shared, 0, "{name} built {k}: nothing on a shared line");
            assert!(hedges(&core).1.is_empty(), "{name} built {k}: no hedge at all");
        }
        let path = temp(&format!("bg2-{name}"));
        let loaded = save_and_load(&mut core, &path);
        std::fs::remove_file(path).unwrap();
        assert_hedges_equal(&core, &loaded, &name);
        for &k in removals {
            remove(&mut core, handles[k]);
            check_borders(&core, &format!("{name} removed {k}"));
        }
        assert!(hedges(&core).1.is_empty(), "{name}: no hedge left");
    }
    // a street whose north side is zoned for houses on its west half and for shops on its east
    // half, so a shop parcel and a house parcel meet across the land uses' 5 mm seam (20.3): the
    // house's hedge on the line, the shop's none
    for (s, (builds, removals)) in [
        (&[0usize, 1][..], &[0usize, 1][..]),
        (&[1, 0][..], &[1, 0][..]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut core = mixed_street();
        let mixed = across_the_seam(&core);
        build_and_remove(
            &mut core,
            &mixed,
            &[KIOSK, HOUSE],
            (builds, removals),
            &format!("mixed {s}"),
        );
    }
}

/// Round BG2's load rule: a shop standing with a hedge of an earlier build (a save made while
/// the shops laid the hedge) loses it whole at the load, and the house beside it across the
/// seam lays its border again where the shop's stood; the borders then equal those of the same
/// two buildings built under today's table. In both orders of building.
#[test]
fn a_shops_hedge_of_an_earlier_build_goes_at_the_load() {
    use crate::nodes::simulation_node::vegetation_api::with_bare_hedged;
    use crate::simulation::buildings::allocator::parcel_slot_tests::KIOSK;
    for shop_first in [true, false] {
        let name = format!("earlier hedge, the shop first {shop_first}");
        let order: [usize; 2] = if shop_first { [0, 1] } else { [1, 0] };
        let assets = [KIOSK, HOUSE];
        let built = |core: &mut SimCore| {
            let at = across_the_seam(core);
            let mut handles = [0u64; 2];
            for k in order {
                handles[k] = build(core, assets[k], at[k]);
            }
            handles
        };
        let mut fresh = mixed_street();
        built(&mut fresh);
        check_borders(&fresh, &format!("{name}: today"));
        let mut before = mixed_street();
        let handles = with_bare_hedged(|| built(&mut before));
        let shop = index_of(&before, handles[0]).expect("the shop");
        let b = &before.allocator.buildings[shop];
        let shop_key = (b.parcel_id.raw(), b.build_generation);
        let laid = |core: &SimCore| {
            (core.vegetation_edits.yard_record(shop_key)[0]).map_or(0, |laid| laid.len())
        };
        let had = laid(&before);
        assert!(had > 0, "{name}: the shop laid a hedge before");
        let path = temp(&format!("bg2-load-{shop_first}"));
        let mut loaded = save_and_load(&mut before, &path);
        std::fs::remove_file(path).unwrap();
        loaded.publish_pending_building_site_changes();
        eprintln!(
            "BG2 shop hedge {name}: modules before {had}, after the load {}; hedge modules standing before {}, loaded {}, today {}",
            laid(&loaded),
            hedges(&before).1.len(),
            hedges(&loaded).1.len(),
            hedges(&fresh).1.len()
        );
        assert_eq!(laid(&loaded), 0, "{name}: the shop's hedge gone at the load");
        check_borders(&loaded, &format!("{name}: loaded"));
        assert_hedges_equal(&loaded, &fresh, &format!("{name}: loaded as today"));
    }
}

// An asset reload (`docs/parcels.md` 21.15 path 5): every standing plot made again and every
// border laid again, by ascending id; published.
pub(super) fn reload(core: &mut SimCore) {
    let registry = &core.allocator.registry;
    let entries: Vec<_> = (registry.qualified_ids())
        .map(|id| {
            let entry = registry.get(id).unwrap();
            (
                entry.pack_id.clone(),
                entry.manifest.clone(),
                entry.asset_dir.clone(),
            )
        })
        .collect();
    core.replace_asset_registry(entries);
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
}

// The index of the building of `handle`, while it stands.
fn index_of(core: &SimCore, handle: u64) -> Option<usize> {
    (0..core.allocator.buildings.len())
        .find(|&i| core.allocator.building_handles.handle(i).to_bits() == handle)
}

// The yard key, the built parcel's polygon and its frontage as the roads give it now, of the
// house at `index` on its generated plot.
fn border_of(core: &SimCore, index: usize) -> ((u64, u32), Vec<Point>, Vec<bool>) {
    let b = &core.allocator.buildings[index];
    let LandKind::Built(id) = b.parcel_id.kind() else {
        panic!("a house on a built parcel");
    };
    let polygon = core.parcels.built().get(id).unwrap().polygon.clone();
    let mut front = Vec::new();
    frontage_of(&core.parcels, &polygon, &mut front);
    ((b.parcel_id.raw(), b.build_generation), polygon, front)
}

// The place of the hedge module `p` against edge `i` of `polygon`: along it from its start and
// left of it (inside), metres, when it runs with the edge.
fn against_edge(polygon: &[Point], i: usize, p: &AuthoredPlant) -> Option<(f64, f64, f64)> {
    let m = |q: Point| [q[0] as f64 / 1000.0, q[1] as f64 / 1000.0];
    let (a, c) = (m(polygon[i]), m(polygon[(i + 1) % polygon.len()]));
    let d = [c[0] - a[0], c[1] - a[1]];
    let length = (d[0] * d[0] + d[1] * d[1]).sqrt();
    let u = [d[0] / length, d[1] / length];
    let yaw = f64::from(p.yaw);
    if (yaw.cos() * u[0] - yaw.sin() * u[1]).abs() < 0.97 {
        return None;
    }
    let q = [f64::from(p.x) - a[0], f64::from(p.z) - a[1]];
    Some((q[0] * u[0] + q[1] * u[1], u[0] * q[1] - u[1] * q[0], length))
}

// Every hedge module standing, as plants with their cells.
fn standing_hedge(core: &SimCore) -> Vec<(VegetationCell, AuthoredPlant)> {
    let mut out = Vec::new();
    for cell in core.vegetation_edits.sorted_cells() {
        for plant in core.vegetation_edits.cell(cell).1 {
            if crate::nodes::simulation_node::vegetation_api::is_hedge(plant) {
                out.push((cell, *plant));
            }
        }
    }
    out
}

// Publishes what a road edit left: the book and the lots adopted, the yards and the entrances.
fn publish_edit(core: &mut SimCore) {
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
}

/// Round P13k, defect 3 (21.15's road that meets a side line): the house block's east street
/// bulldozed beside its north-east corner house, which is attached to the north street: the
/// removal does not move its attachment, and its east edge, no longer a street side, moves its
/// row from 750 mm in onto the line; every border whole; the hedges the same after a save and a
/// load. Round BG2: the corner house faces its longer frontage, the north street (it faced the
/// east street, the first run after its smallest vertex), so the side street bulldozed is the
/// east one (it was the north one).
#[test]
fn a_side_street_removed_moves_the_corner_houses_row_onto_its_line() {
    let mut core = painted_town();
    let handles = [build(&mut core, HOUSE, [-56.0, -56.0])];
    check_borders(&core, "built");
    let before: Vec<_> = (handles.iter())
        .map(|&h| {
            let i = index_of(&core, h).unwrap();
            let b = &core.allocator.buildings[i];
            (
                border_of(&core, i).2,
                (b.edge_idx, b.side, b.frontage_t.to_bits()),
            )
        })
        .collect();
    let east = crate::simulation::parcels::book::tests::edge_between(
        &core,
        (-50.0, -150.0),
        (-50.0, -50.0),
    );
    assert!(
        core.bulldoze_road_edge_for_test(east),
        "the east street bulldozed"
    );
    publish_edit(&mut core);
    let mut moved = 0;
    for (k, &handle) in handles.iter().enumerate() {
        let Some(index) = index_of(&core, handle) else {
            continue;
        };
        let (key, polygon, front) = border_of(&core, index);
        let b = &core.allocator.buildings[index];
        let attachment = (b.edge_idx, b.side, b.frontage_t.to_bits());
        let laid = core.vegetation_edits.yard_record(key)[0]
            .cloned()
            .unwrap_or_default();
        // the edges that were street sides and are side lines now (a curb return's chords
        // under a metre lay nothing)
        let long = |i: usize| {
            let (a, c) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            ((c[0] - a[0]) as f64).hypot((c[1] - a[1]) as f64) >= 3000.0
        };
        for i in (0..polygon.len()).filter(|&i| before[k].0[i] && !front[i] && long(i)) {
            let at = |line: f64| {
                (laid.iter())
                    .filter_map(|(_, p)| against_edge(&polygon, i, p))
                    .filter(|&(t, left, length)| {
                        (left - line).abs() <= 0.05 && t >= 0.0 && t <= length
                    })
                    .count()
            };
            eprintln!(
                "P13K road: house {k} edge {i}: attachment kept {}, modules on the line {}, 750 mm in {}",
                attachment == before[k].1,
                at(0.0),
                at(0.75)
            );
            assert_eq!(at(0.75), 0, "house {k} edge {i}: no row left 750 mm in");
            assert!(at(0.0) > 0, "house {k} edge {i}: its row on the line");
            moved += usize::from(attachment == before[k].1);
        }
    }
    assert!(moved > 0, "the corner house's attachment stayed");
    check_borders(&core, "the side street removed");
    let path = temp("p13k-road");
    let loaded = save_and_load(&mut core, &path);
    std::fs::remove_file(path).unwrap();
    assert_hedges_equal(&core, &loaded, "p13k road");
}

/// Round P13k, defect 4 (21.15's border the player cut): a module the player removed from the
/// middle of a house's side or rear row stays removed when the border is laid again (an asset
/// reload, twice), no row is laid beside what is left of that edge, and every hedge module
/// standing belongs to a yard record; the hedges the same after a save and a load.
#[test]
fn a_border_the_player_cut_stays_cut_when_it_is_laid_again() {
    use crate::nodes::simulation_node::vegetation_api::{plant_at, remove_target};
    let mut core = painted_town();
    let [at] = row_of(&core, [-100.0, -100.0], [HOUSE]).expect("a house parcel");
    let handle = build(&mut core, HOUSE, at);
    let index = index_of(&core, handle).unwrap();
    let (key, polygon, front) = border_of(&core, index);
    let laid = core.vegetation_edits.yard_record(key)[0].cloned().unwrap();
    // a module in the middle of a side or rear row, at least 3 m from its edge's ends
    let (edge, cut) = (0..polygon.len())
        .filter(|&i| !front[i])
        .find_map(|i| {
            (laid.iter()).find_map(|(_, p)| {
                let (t, left, length) = against_edge(&polygon, i, p)?;
                (left.abs() <= 0.05 && t >= 3.0 && t <= length - 3.0).then_some((i, *p))
            })
        })
        .expect("a side or rear row");
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let (target, _) = plant_at(&core, Vector2::new(cut.x, cut.z)).expect("the module");
    assert_eq!(target.plant, cut, "the player picks the module");
    assert!(remove_target(&mut core, target), "the player cuts it");
    // the modules running with the cut edge within `YARD_SHARE_M` of its line
    let beside = |core: &SimCore| -> Vec<(VegetationCell, AuthoredPlant)> {
        let mut out: Vec<_> = (standing_hedge(core).into_iter())
            .filter(|(_, p)| {
                against_edge(&polygon, edge, p).is_some_and(|(t, left, length)| {
                    left.abs() < 2.5 && t >= -0.6 && t <= length + 0.6
                })
            })
            .collect();
        out.sort_by_key(|(c, p)| (c.x, c.z, p.x.to_bits(), p.z.to_bits()));
        out
    };
    let left = beside(&core);
    for step in ["reloaded", "reloaded twice"] {
        reload(&mut core);
        assert_eq!(
            beside(&core),
            left,
            "{step}: the cut edge as the player left it"
        );
        let records = hedges(&core).0;
        let recorded: std::collections::BTreeSet<_> = records
            .iter()
            .flat_map(|(_, m)| m.iter().copied())
            .collect();
        let unrecorded = (hedges(&core).1.iter())
            .filter(|m| !recorded.contains(m))
            .count();
        assert_eq!(
            unrecorded, 0,
            "{step}: every hedge module standing is a yard's"
        );
    }
    let path = temp("p13k-cut");
    let loaded = save_and_load(&mut core, &path);
    std::fs::remove_file(path).unwrap();
    assert_hedges_equal(&core, &loaded, "p13k cut");
}

/// Round P13k, defect 5 (21.15's authored neighbour within 2.5 m): an authored yard's hedge (a
/// built parcel's yard event, laid by `plan_row` as every authored yard's) standing 1 m outside a
/// house parcel's side or rear line when the house is built: the house's row leaves the net's
/// gap beside it, one hedge on the line while both stand; when the authored yard goes, the gap
/// is laid by the same event path; every border whole; the hedges the same after a save and a
/// load.
#[test]
fn an_authored_neighbours_hedge_gone_lets_the_border_close_its_gap() {
    use crate::assets::asset::YardHedgeKind;
    use crate::simulation::buildings::allocator::yard::{YardEvent, YardHedgeRowWorld};
    let mut core = painted_town();
    let [at] = row_of(&core, [-100.0, -100.0], [HOUSE]).expect("a house parcel");
    // the house's parcel and its longest side or rear edge, read from a first build
    let handle = build(&mut core, HOUSE, at);
    let (_, polygon, front) = border_of(&core, index_of(&core, handle).unwrap());
    remove(&mut core, handle);
    let m = |q: Point| Vector2::new(q[0] as f32 / 1000.0, q[1] as f32 / 1000.0);
    let n = polygon.len();
    let edge = (0..n)
        .filter(|&i| !front[i])
        .max_by_key(|&i| {
            let d = [
                polygon[(i + 1) % n][0] - polygon[i][0],
                polygon[(i + 1) % n][1] - polygon[i][1],
            ];
            d[0] * d[0] + d[1] * d[1]
        })
        .unwrap();
    let (a, c) = (m(polygon[edge]), m(polygon[(edge + 1) % n]));
    let u = (c - a).normalized();
    // 1 m outside the line (right of it: the polygon is counter-clockwise), its middle 8 m
    let out = Vector2::new(u.y, -u.x);
    let middle = (a + c) * 0.5 + out * 1.0;
    // An authored yard's key on parcels (`PARCEL-12` round p12-P1-6): a built parcel's land, as
    // an authored asset's site on a built parcel lays its yard; no built parcel of the town
    // holds the id.
    let authored = (LandId::built(0x5EED).raw(), 0);
    assert!(matches!(
        LandId::from_raw(authored.0).kind(),
        LandKind::Built(_)
    ));
    assert!(core.parcels.built().get(0x5EED).is_none());
    core.allocator.pending_yards.push(YardEvent::Placed {
        key: authored,
        hedge: Some(YardHedgeKind::Clipped),
        rows: vec![YardHedgeRowWorld {
            from: middle - u * 4.0,
            to: middle + u * 4.0,
            join_from: true,
            join_to: true,
        }],
        planting: Vec::new(),
    });
    core.publish_pending_building_site_changes();
    let neighbour = core.vegetation_edits.yard_record(authored)[0].map_or(0, Vec::len);
    assert!(neighbour >= 7, "the authored hedge laid: {neighbour}");
    let handle = build(&mut core, HOUSE, at);
    let index = index_of(&core, handle).unwrap();
    let (key, polygon, _) = border_of(&core, index);
    let on_line = |core: &SimCore| {
        let laid = core.vegetation_edits.yard_record(key)[0]
            .cloned()
            .unwrap_or_default();
        (laid.iter())
            .filter_map(|(_, p)| against_edge(&polygon, edge, p))
            .filter(|&(t, left, length)| left.abs() <= 0.05 && t >= 0.0 && t <= length)
            .count()
    };
    let gapped = on_line(&core);
    // one hedge on the line while both stand: no module of the house's row within the authored
    // row's span, less half a module at each end
    let span = |core: &SimCore| {
        let laid = core.vegetation_edits.yard_record(authored)[0]
            .cloned()
            .unwrap_or_default();
        (laid.iter())
            .filter_map(|(_, p)| against_edge(&polygon, edge, p).map(|(t, ..)| t))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), t| {
                (lo.min(t), hi.max(t))
            })
    };
    let (lo, hi) = span(&core);
    let doubled = (core.vegetation_edits.yard_record(key)[0]
        .into_iter()
        .flatten())
    .filter_map(|(_, p)| against_edge(&polygon, edge, p))
    .filter(|&(t, left, _)| left.abs() <= 0.05 && t > lo + 0.5 && t < hi - 0.5)
    .count();
    assert_eq!(
        doubled, 0,
        "no module beside the authored hedge while it stands"
    );
    core.allocator
        .pending_yards
        .push(YardEvent::Removed(authored));
    core.publish_pending_building_site_changes();
    let closed = on_line(&core);
    eprintln!(
        "P13K authored: the house's modules on the line {gapped} beside the hedge, {closed} after it went"
    );
    assert!(closed >= gapped + 7, "the gap laid: {gapped} then {closed}");
    check_borders(&core, "the authored hedge gone");
    let path = temp("p13k-authored");
    let loaded = save_and_load(&mut core, &path);
    std::fs::remove_file(path).unwrap();
    assert_hedges_equal(&core, &loaded, "p13k authored");
}

// A blank world with one street along x from -80 to 80 m, its north side zoned by two frontage
// lines 12 m off the centreline: houses from -75 to 0 m, shops from 0 to 75 m.
pub(super) fn mixed_street() -> SimCore {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
    use crate::simulation::parcels::frontage::LineValue;
    use crate::simulation::parcels::land_use::LandUse;
    let mut core = blank_world(|core| plane(core, Vector2::ZERO));
    crate::simulation::buildings::allocator::parcel_slot_tests::install_stock(&mut core);
    add_street(
        &mut core,
        &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)],
    )
    .expect("the street");
    core.adopt_book_and_seal_take();
    let mm = |(x, z): (f32, f32)| [(x * 1000.0) as i64, (z * 1000.0) as i64];
    for (land_use, from, to) in [
        (LandUse::ResidentialLow, (-75.0, 12.0), (0.0, 12.0)),
        (LandUse::CommercialLow, (0.0, 12.0), (75.0, 12.0)),
    ] {
        let done = core.zone_stretch(mm(from), mm(to), LineValue::Land(land_use));
        assert!(matches!(done, Some(Ok(_))), "{land_use:?}: {done:?}");
    }
    core.adopt_book_and_seal_take();
    core
}

// On `mixed_street`, the shop parcel nearest the houses' land that takes the kiosk and the house
// parcel nearest the shops' land that takes the house: a point inside each.
pub(super) fn across_the_seam(core: &SimCore) -> [[f64; 2]; 2] {
    use crate::simulation::buildings::allocator::parcel_slot_tests::KIOSK;
    use crate::simulation::parcels::land_use::LandUse;
    let block = crate::simulation::parcels::book::tests::block_at(core, 0.0, 30.0);
    let entry = core.parcels.free_block(block).unwrap();
    let o = entry.origin;
    let mut best: [Option<(i64, [f64; 2])>; 2] = [None, None];
    for (i, parcel) in entry.free_parcels().iter().enumerate() {
        let xs = parcel.polygon.iter().map(|q| q[0] + o[0]);
        let (lo, hi) = (xs.clone().min().unwrap(), xs.max().unwrap());
        let n = parcel.polygon.len() as f64;
        let s = (parcel.polygon.iter()).fold([0.0, 0.0], |s, q| {
            [s[0] + (q[0] + o[0]) as f64, s[1] + (q[1] + o[1]) as f64]
        });
        let centre = [s[0] / n / 1000.0, s[1] / n / 1000.0];
        let key = entry.keys[i];
        // the shop parcel with the least x, the house parcel with the greatest
        let (k, rank, asset) = match entry.cut.land_use[i] {
            Some(LandUse::CommercialLow) => (0, lo, KIOSK),
            Some(LandUse::ResidentialLow) => (1, -hi, HOUSE),
            _ => continue,
        };
        if best[k].is_none_or(|(x, _)| rank < x) && slot_on(core, asset, key).is_some() {
            best[k] = Some((rank, centre));
        }
    }
    best.map(|b| b.expect("a shop parcel and a house parcel at the seam").1)
}

// A triangle of streets on the flat grid world, its corner at (-60, -40) of 60 degrees, the
// block painted with houses.
fn triangle_town() -> SimCore {
    use crate::simulation::parcels::book::tests::{commit, fill};
    use crate::simulation::parcels::frontage::LineValue;
    use crate::simulation::parcels::land_use::LandUse;
    let mut core = SimCore {
        treasury: crate::simulation::economy::city_books::CityTreasury::new(1.0e9),
        ..SimCore::new(crate::simulation::core::config::WorldConfig::new(
            1024.0, 1024.0, 40.0, 10.0,
        ))
    };
    core.benchmark_mode = false;
    core.precompute_road_mesh_data();
    let corners = [(-60.0, -40.0), (100.0, -40.0), (0.0, 63.923)];
    for k in 0..3 {
        commit(&mut core, corners[k], corners[(k + 1) % 3]);
    }
    core.adopt_book_and_seal_take();
    crate::simulation::buildings::allocator::parcel_slot_tests::install_stock(&mut core);
    fill(
        &mut core,
        LineValue::Land(LandUse::ResidentialLow),
        13.0,
        -5.0,
    );
    core.adopt_book_and_seal_take();
    core
}

// The modules of the yard record of the house of `handle` running at an angle to both axes (a
// chamfer's, at a corner of two streets on the axes), within 3 m of `at`.
fn chamfer_near(core: &SimCore, handle: u64, at: [f64; 2]) -> Vec<[f32; 2]> {
    let (key, ..) = border_of(core, index_of(core, handle).unwrap());
    let laid = core.vegetation_edits.yard_record(key)[0]
        .cloned()
        .unwrap_or_default();
    (laid.iter())
        .filter(|(_, p)| p.yaw.cos().abs() < 0.97 && p.yaw.sin().abs() < 0.97)
        .map(|(_, p)| [p.x, p.z])
        .filter(|p| (f64::from(p[0]) - at[0]).hypot(f64::from(p[1]) - at[1]) < 3.0)
        .collect()
}

/// Round P13o (the user's pictures of 2026-12-09): the corner houses' hedges close round the
/// curb return. The painted town's house block's north-east corner parcel (a square corner, its
/// sidewalk's back edge rounded with a 2 m return of four chords under a metre) and its west
/// neighbour (a corner parcel too, sharing the line at x = -99.995 m), built in both orders, the
/// first removed and built again, both removed; the triangle town's 60-degree corner parcel (its
/// return between the street and a side line) and its east neighbour, in both orders; an asset
/// reload; after every step every border whole and every corner closed (`check_borders`), the
/// chamfer standing; the hedges equal after a save and a load.
#[test]
fn a_corner_house_closes_its_hedge_round_the_curb_return() {
    for (s, order) in [[0usize, 1], [1, 0]].into_iter().enumerate() {
        let mut core = painted_town();
        let at = [[-56.0, -56.0], [-120.0, -60.0]];
        let mut handles = [0u64; 2];
        for k in order {
            handles[k] = build(&mut core, HOUSE, at[k]);
            check_borders(&core, &format!("square {s} built {k}"));
        }
        let chamfer = chamfer_near(&core, handles[0], [-56.4, -56.4]);
        eprintln!("P13O square corner {s}: chamfer modules {chamfer:?}");
        assert!(chamfer.len() >= 2, "{s}: the chamfer round the return");
        let path = temp(&format!("p13o-square{s}"));
        let loaded = save_and_load(&mut core, &path);
        std::fs::remove_file(path).unwrap();
        assert_hedges_equal(&core, &loaded, "p13o square");
        reload(&mut core);
        check_borders(&core, &format!("square {s} reloaded"));
        assert_eq!(
            chamfer_near(&core, handles[0], [-56.4, -56.4]),
            chamfer,
            "{s}: reloaded"
        );
        let first = order[0];
        remove(&mut core, handles[first]);
        check_borders(&core, &format!("square {s} removed {first}"));
        handles[first] = build(&mut core, HOUSE, at[first]);
        check_borders(&core, &format!("square {s} built {first} again"));
        for k in order {
            remove(&mut core, handles[k]);
            check_borders(&core, &format!("square {s} removed {k} at the end"));
        }
        assert_eq!(hedges(&core).1.len(), 0, "{s}: no hedge left");
    }
    for (s, order) in [[0usize, 1], [1, 0]].into_iter().enumerate() {
        let mut core = triangle_town();
        // the parcel at the 60-degree corner, and the parcel east of it
        let at = [[-20.0, -25.0], [40.0, -25.0]];
        let mut handles = [0u64; 2];
        for k in order {
            handles[k] = build(&mut core, HOUSE, at[k]);
            check_borders(&core, &format!("acute {s} built {k}"));
        }
        let (key, polygon, front) = border_of(&core, index_of(&core, handles[0]).unwrap());
        let laid = core.vegetation_edits.yard_record(key)[0].cloned().unwrap();
        let near: Vec<[f32; 3]> = (laid.iter())
            .filter(|(_, p)| (p.x + 49.0).hypot(p.z + 34.0) < 3.0)
            .map(|(_, p)| [p.x, p.z, p.yaw])
            .collect();
        eprintln!(
            "P13O acute corner {s}: polygon {polygon:?} front {front:?} modules near the return {near:?}"
        );
        let path = temp(&format!("p13o-acute{s}"));
        let loaded = save_and_load(&mut core, &path);
        std::fs::remove_file(path).unwrap();
        assert_hedges_equal(&core, &loaded, "p13o acute");
        reload(&mut core);
        check_borders(&core, &format!("acute {s} reloaded"));
        for k in order {
            remove(&mut core, handles[k]);
            check_borders(&core, &format!("acute {s} removed {k}"));
        }
        assert_eq!(hedges(&core).1.len(), 0, "{s}: no hedge left");
    }
}

/// `PARCEL-31` (the yards' row, step 8): the triangle town with its south street drawn on west
/// past the 60-degree corner, so the corner is a junction (a street corner under 90 degrees
/// without a tight turn). Without round B's rule its parcels have no step: the house's rear is
/// one line. The house west of the east neighbour, built after it, finds the shared side line
/// held by the neighbour, whose row runs on past the house's rear corner where three parcels
/// meet; before `PARCEL-31` the neighbour's removal handed the house the modules on its edge,
/// removed the one past its corner that its rear row had met, and laid no border again (the
/// rows of the side and the rear 1.097 m apart). Both orders, the hedges equal after a save and
/// a load, every border whole and every corner closed at every step (`check_borders`).
#[test]
fn a_house_at_an_acute_junction_closes_its_hedge_when_its_neighbour_goes() {
    use crate::simulation::parcels::book::tests::commit;
    for (s, order) in [[0usize, 1], [1, 0]].into_iter().enumerate() {
        let mut core = triangle_town();
        commit(&mut core, (-60.0, -40.0), (-160.0, -40.0));
        core.adopt_book_and_seal_take();
        let at = [[-20.0, -25.0], [40.0, -25.0]];
        let mut handles = [0u64; 2];
        for k in order {
            handles[k] = build(&mut core, HOUSE, at[k]);
            check_borders(&core, &format!("junction {s} built {k}"));
        }
        let path = temp(&format!("parcel31-junction{s}"));
        let loaded = save_and_load(&mut core, &path);
        std::fs::remove_file(path).unwrap();
        assert_hedges_equal(&core, &loaded, "parcel31 junction");
        for k in order {
            remove(&mut core, handles[k]);
            check_borders(&core, &format!("junction {s} removed {k}"));
        }
        assert_eq!(hedges(&core).1.len(), 0, "{s}: no hedge left");
    }
}

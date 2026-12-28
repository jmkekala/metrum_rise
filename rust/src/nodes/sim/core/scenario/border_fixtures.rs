// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `border_cases` that other test modules use too.

use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::HOUSE;
use crate::simulation::parcels::plot::border::frontage_of;
use crate::simulation::parcels::types::Point;
use crate::simulation::vegetation::edits::{AuthoredPlant, VegetationCell};
use godot::prelude::Vector2;
use std::collections::BTreeMap;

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
    let block = crate::simulation::parcels::book::fixtures::block_at(core, at[0] as f32, at[1] as f32);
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
pub(super) fn slot_on(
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

// A blank world with one street along x from -80 to 80 m, its north side zoned by two frontage
// lines 12 m off the centreline: houses from -75 to 0 m, shops from 0 to 75 m.
pub(super) fn mixed_street() -> SimCore {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
    use crate::simulation::parcels::frontage::LineValue;
    use crate::simulation::parcels::land_use::LandUse;
    let mut core = blank_world(|core| plane(core, Vector2::ZERO));
    crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::install_stock(&mut core);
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
    use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::KIOSK;
    use crate::simulation::parcels::land_use::LandUse;
    let block = crate::simulation::parcels::book::fixtures::block_at(core, 0.0, 30.0);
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

// SPDX-License-Identifier: GPL-3.0-or-later

//! Paving edges at city scale (`RENDER-83`): the census and build time on a prepared city, and
//! the locality of a demolition's replanning as a remote background grows. Diagnostics, not
//! acceptance timing; release, run alone.

use std::time::Instant;

use crate::assets::SiteSurfaceEdge;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::edging::{self, STRIDE};

fn handles(core: &SimCore) -> Vec<u64> {
    (0..core.allocator.buildings.len())
        .map(|b| core.allocator.building_handles.handle(b).to_bits())
        .collect()
}

/// The paving edges of a prepared city (`METRUM_PERF_RESIDENTS`, `METRUM_PERF_CACHE`) as a load
/// plans them (every building at once), then the dearest building planned alone. Prints
/// `LOT_EDGES` with the stretches by kind, the pieces (instances) by kind and their triangles
/// (8 a kerb piece, 6 a flush one, the planned profiles), the chunks and the largest chunk's
/// pieces, and the milliseconds of both builds.
#[test]
#[ignore = "RENDER-83 lot edge census on a prepared city; run alone, release"]
fn lot_edge_cost_on_a_prepared_city() {
    crate::nodes::sim::core::populated_city::contract_fixtures::timing_mode();
    let residents = crate::nodes::sim::core::populated_city::contract_fixtures::residents();
    let mut city =
        crate::nodes::sim::core::populated_city::snapshot_fixtures::load_snapshot(residents, &crate::nodes::sim::core::populated_city::contract_fixtures::cache_dir());
    let core = &mut city.core;
    core.prepare_site_queries();
    let ids = handles(core);
    let started = Instant::now();
    let stretches: Vec<_> = ids.iter().map(|&id| core.lot_edge_stretches(id)).collect();
    let plan_ms = started.elapsed().as_secs_f64() * 1000.0;
    let (mut kerbs, mut flush, mut sides) = (0, 0, 0);
    for list in &stretches {
        kerbs += list
            .iter()
            .filter(|s| s.kind == SiteSurfaceEdge::Kerb)
            .count();
        flush += list
            .iter()
            .filter(|s| s.kind == SiteSurfaceEdge::Flush)
            .count();
    }
    for site in &core.allocator.building_sites {
        sides += site
            .surfaces
            .iter()
            .map(|s| s.vertices_world.len())
            .sum::<usize>();
    }
    let edged = stretches.iter().filter(|list| !list.is_empty()).count();
    let metres: f32 = stretches
        .iter()
        .flatten()
        .map(|s| ((s.to[0] - s.from[0]).powi(2) + (s.to[1] - s.from[1]).powi(2)).sqrt())
        .sum();
    core.mark_all_lot_edges();
    let started = Instant::now();
    core.build_lot_edges();
    let load_ms = started.elapsed().as_secs_f64() * 1000.0;
    let publication = core.lot_edges.publication();
    let chunks = publication
        .chunks
        .values()
        .filter(|c| !c.is_empty())
        .count();
    // Kerb, flush and road mouth (`RENDER-104`, `RENDER-106`).
    let mut pieces = [0usize; 3];
    let mut biggest = 0;
    let mut tapers = 0;
    for chunk in publication.chunks.values() {
        let rows = chunk.rows();
        biggest = biggest.max(rows.len() / STRIDE);
        for row in rows.chunks(STRIDE) {
            let kind = row[15].min(edging::KIND_GRAVEL) as usize;
            pieces[kind] += 1;
            tapers += usize::from(
                kind < 2
                    && row[14] as u32 & (edging::FLAG_START_LOW | edging::FLAG_END_LOW) != 0,
            );
        }
    }
    let triangles = pieces[0] * 8 + (pieces[1] + pieces[2]) * 6;
    // Round K2: the stretches deep on their pad stand at its height without a surface read, and
    // a building with none off its pad gathers nothing; every building's rows equal those read
    // from the surface everywhere (K1's way), bit for bit.
    let (mut deep, mut no_gather, mut differing) = (0, 0, 0);
    for (&id, list) in ids.iter().zip(&stretches) {
        let index = core
            .allocator
            .building_handles
            .resolve(crate::simulation::core::handles::Handle::from_bits(id))
            .expect("live");
        let pad = &core.allocator.building_sites[index].footprint_world;
        let on_pad = list.iter().filter(|s| edging::deep_on_pad(s, pad)).count();
        deep += on_pad;
        no_gather += usize::from(!list.is_empty() && on_pad == list.len());
        let stored = &core.plan_lot_edges(vec![id])[0].0.2;
        let mut read = read_everywhere(core, id, list);
        edging::mouths::mouth_rows(&core.lot_mouths(id), &mut read);
        differing += usize::from(read != *stored);
    }
    // The building with the most surface sides, planned again alone, as an edit of it does.
    let dearest = ids
        .iter()
        .copied()
        .enumerate()
        .max_by_key(|&(b, _)| {
            core.allocator.building_sites[b]
                .surfaces
                .iter()
                .map(|s| s.vertices_world.len())
                .sum::<usize>()
        })
        .map(|(_, id)| id)
        .expect("a building");
    let started = Instant::now();
    let _ = core.plan_lot_edges(vec![dearest]);
    let one_ms = started.elapsed().as_secs_f64() * 1000.0;
    println!(
        "LOT_EDGES residents={residents} buildings={} edged={edged} sides={sides} \
         stretches_kerb={kerbs} stretches_flush={flush} metres={metres:.0} \
         pieces_kerb={} pieces_flush={} pieces_mouth={} tapers={tapers} triangles={triangles} chunks={chunks} \
         biggest_chunk_pieces={biggest} serial_plan_ms={plan_ms:.1} load_ms={load_ms:.2} \
         dearest_ms={one_ms:.3} deep_stretches={deep} no_gather_buildings={no_gather} \
         differing_from_read_everywhere={differing}",
        ids.len(),
        pieces[0],
        pieces[1],
        pieces[2],
    );
}

// A building's rows with every stretch read from the visible surface through one gather over
// all of them (round K1's way), to compare with the store's.
fn read_everywhere(core: &SimCore, id: u64, stretches: &[edging::EdgeStretch]) -> Vec<f32> {
    let mut rows = Vec::new();
    let Some(([x, z], reach)) = edging::edge_gather_square(stretches) else {
        return rows;
    };
    let index = core
        .allocator
        .building_handles
        .resolve(crate::simulation::core::handles::Handle::from_bits(id))
        .expect("live");
    let pad = &core.allocator.building_sites[index].footprint_world;
    let on_pad = |[x, z]: [f32; 2]| {
        let p = godot::prelude::Vector2::new(x, z);
        crate::simulation::buildings::allocator::site_footprint_contains(pad, p)
            || core.allocator.any_site_hold_at(p)
    };
    core.with_graded_surface(|surface, scratch| {
        surface.gather_near(x, z, reach, scratch);
        let height = |_: usize, x: f32, z: f32| {
            surface.surface_height_near(f64::from(x), f64::from(z), scratch) as f32
        };
        edging::edge_rows(stretches, height, on_pad, &mut rows);
    });
    rows
}

/// Locality (`RENDER-83`): the zoned 800 m neighbourhood held fixed while a remote background
/// grows (`METRUM_LOCALITY_TIERS`, default 0, 10,000 and 30,000 sites; `commit_locality`'s
/// background); a demolition in the neighbourhood marks the same buildings and plans the same
/// rows at every tier. Prints `LOT_EDGE_LOCALITY` per tier with the buildings marked and the
/// milliseconds their planning took.
#[test]
#[ignore = "RENDER-83 lot edge locality; builds each tier's neighbourhood and background, release"]
fn lot_edge_locality_as_the_background_grows() {
    crate::nodes::sim::core::populated_city::commit_locality_fixtures::locality_mode();
    let tiers: Vec<usize> = std::env::var("METRUM_LOCALITY_TIERS")
        .map(|value| {
            value
                .split(',')
                .map(|t| t.trim().parse().unwrap())
                .collect()
        })
        .unwrap_or_else(|_| vec![0, 10_000, 30_000]);
    let mut reference = None;
    for &background in &tiers {
        let mut core = super::super::zoned_city_in_world(
            crate::nodes::sim::core::populated_city::commit_locality_fixtures::NEIGHBOURHOOD_SIDE_M,
            crate::nodes::sim::core::populated_city::commit_locality_fixtures::WORLD_M,
        );
        let local = core.allocator.buildings.len();
        crate::nodes::sim::core::populated_city::commit_locality_fixtures::add_background(&mut core, background, &tiers);
        core.prepare_site_queries();
        core.mark_all_lot_edges();
        core.build_lot_edges();
        assert!(!core.lot_edges.has_dirty());
        // The neighbourhood's building with the most paving sides goes.
        let victim = (0..local)
            .max_by_key(|&b| {
                let site = &core.allocator.building_sites[b];
                (
                    site.surfaces
                        .iter()
                        .map(|s| s.vertices_world.len())
                        .sum::<usize>(),
                    std::cmp::Reverse(b),
                )
            })
            .expect("a neighbourhood");
        let centre = |core: &SimCore, b: usize| {
            let building = &core.allocator.buildings[b];
            [building.center_x, building.center_y].map(|v| (v * 100.0).round() as i64)
        };
        let victim_centre = centre(&core, victim);
        // The ground reach of the victim's removal alone (round K2), which its publication
        // computes: its site's bounds at its support height.
        let site = &core.allocator.building_sites[victim];
        let (min_x, min_z, max_x, max_z) = site.bounds();
        let change = crate::simulation::buildings::allocator::SiteChange {
            bounds: [min_x, min_z, max_x, max_z],
            support_height_m: site.support_height_m,
            ramp_heights_m: site.ramp_heights_m(),
        };
        let started = Instant::now();
        let mut reaches = Vec::new();
        crate::simulation::terrain::graded::site_change_reaches(
            &core.heightmap,
            &core.transit_network.roadbed,
            &core.allocator,
            &[change],
            &mut reaches,
        );
        let reach_ms = started.elapsed().as_secs_f64() * 1000.0;
        let started = Instant::now();
        assert!(core.bulldoze_building(victim));
        core.publish_pending_building_site_changes();
        let publish_ms = started.elapsed().as_secs_f64() * 1000.0;
        core.prepare_site_queries();
        let marked = core.lot_edges.marked();
        let by_handle = |core: &SimCore, id: u64| {
            core.allocator
                .building_handles
                .resolve(crate::simulation::core::handles::Handle::from_bits(id))
        };
        let started = Instant::now();
        core.build_lot_edges();
        let build_ms = started.elapsed().as_secs_f64() * 1000.0;
        // The marked buildings by place, with their rows' bits; the victim has none.
        let mut products: Vec<_> = marked
            .iter()
            .filter_map(|&id| by_handle(&core, id).map(|b| (b, id)))
            .map(|(b, id)| {
                let ((_, _, rows), _) = &core.plan_lot_edges(vec![id])[0];
                (
                    centre(&core, b),
                    rows.iter().map(|f| f.to_bits()).collect::<Vec<_>>(),
                )
            })
            .collect();
        products.sort();
        let gone = marked.len() - products.len();
        eprintln!(
            "LOT_EDGE_LOCALITY {}",
            serde_json::json!({"background": background, "buildings": core.allocator.buildings.len(),
                "marked": marked.len(), "removed": gone, "build_ms": build_ms,
                "demolish_ms": publish_ms, "reach_ms": reach_ms, "reaches": reaches,
                "victim": victim_centre,
                "products_digest": format!("{:016x}", crate::debug::work::debug_hash(&products))})
        );
        let products = (victim_centre, gone, products);
        match &reference {
            None => reference = Some(products),
            Some(reference) => assert!(
                &products == reference,
                "a remote background of {background} changed the demolition's local edges"
            ),
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The site source's proof (`PARCEL-13` round P13b, `docs/parcels.md` section 21.11): every
//! product the readers of a building's site feed, as digests, on the cell town, the painted
//! (parcel) town, the parking fixture's zoned city and a small populated city, with 1 and 8
//! worker threads. A refactor of those readers that must not change behaviour records the
//! digests before and asserts them after.

use super::parcel_cases::{hour_hash, run_hours};
use super::save_cases::save;
use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};

fn debug_hash(value: &impl std::fmt::Debug) -> u64 {
    let mut h = DefaultHasher::new();
    format!("{value:?}").hash(&mut h);
    h.finish()
}

// Every product a site reader feeds, by name: the site clients (lot, pad, surfaces, walls,
// planting, ramps), the buildings' poses and front verges, the entrance cache and walked ways,
// the freight gates, the parking places, docks and rejections, the paving edges, the yards,
// and the construction site's transforms. O(buildings x their products).
pub(crate) fn site_products(core: &SimCore) -> Vec<(&'static str, u64)> {
    let allocator = &core.allocator;
    let mut parts = Vec::new();
    parts.push(("sites", debug_hash(&allocator.building_sites)));
    let poses: Vec<_> = (allocator.buildings.iter())
        .map(|b| {
            (
                &b.asset_id,
                b.parcel_id.raw(),
                [b.center_x, b.center_y, b.support_height_m].map(f32::to_bits),
                [b.facing_dir.x, b.facing_dir.y, b.frontage_t, b.side_offset].map(f32::to_bits),
                b.front_gap_m.map(f32::to_bits),
                (b.edge_idx, b.side, b.width_cells, b.depth_cells),
            )
        })
        .collect();
    parts.push(("buildings", debug_hash(&poses)));
    parts.push(("entrances", debug_hash(&allocator.entrances)));
    parts.push(("walk_ways", debug_hash(&allocator.walk_ways)));
    let gates: std::collections::BTreeMap<_, _> = allocator.freight_gates.iter().collect();
    parts.push(("freight_gates", debug_hash(&gates)));
    parts.push(("places", core.parking.place_product_hash()));
    parts.push(("docks", debug_hash(&core.parking.dock_rows())));
    parts.push(("parking_counts", debug_hash(&core.parking.counts())));
    let reasons: Vec<_> = (0..allocator.buildings.len())
        .map(|i| (core.parking_rejections(i).into_owned(), core.dock_lines(i)))
        .collect();
    parts.push((
        "rejections",
        debug_hash(&(reasons, core.parking_rejection_lines())),
    ));
    let edges: Vec<_> = (0..allocator.buildings.len())
        .map(|i| core.lot_edge_stretches(allocator.building_handles.handle(i).to_bits()))
        .collect();
    parts.push(("lot_edges", debug_hash(&edges)));
    let edits = &core.vegetation_edits;
    let yards: Vec<_> = (edits.yard_hedges().chain(edits.yard_planting()))
        .map(|(key, laid)| {
            let plants: Vec<_> = laid
                .iter()
                .map(|(cell, p)| {
                    let bits = [p.x, p.z, p.yaw, p.scale].map(f32::to_bits);
                    (cell.x, cell.z, bits, p.species, p.variant)
                })
                .collect();
            (format!("{key:?}"), plants)
        })
        .collect();
    parts.push(("yards", debug_hash(&yards)));
    let construction: Vec<_> = (0..4u8)
        .map(|zone| {
            (
                core.get_construction_site_transforms_internal(zone),
                core.get_construction_foundation_transforms_internal(zone),
                core.get_construction_scaffold_transforms_internal(zone),
            )
        })
        .collect();
    parts.push(("construction", debug_hash(&construction)));
    parts
}

fn report(name: &str, threads: usize, parts: &[(&'static str, u64)]) {
    for (part, hash) in parts {
        eprintln!("P13B {name} t{threads} {part} {hash:016x}");
    }
}

// Runs `town` `hours` hours, recording each hour's hash, then the site products, then the
// save's bytes after a save, a load and a save again.
fn town_products(name: &str, threads: usize, mut town: GrowthScenario, hours: u32) {
    let mut hourly = DefaultHasher::new();
    run_hours(
        &mut town,
        hours,
        |_| {},
        |core, _| hour_hash(core).hash(&mut hourly),
    );
    let core = &mut town.core;
    core.publish_pending_building_site_changes();
    let mut parts = vec![("hours", hourly.finish())];
    parts.extend(site_products(core));
    let path = |which: &str| {
        std::env::temp_dir().join(format!(
            "metrum-p13b-{name}-{threads}-{which}-{}.sqlite",
            std::process::id()
        ))
    };
    let (first, again) = (path("first"), path("again"));
    save(core, &first);
    let mut loaded = GrowthScenario::starter_town();
    loaded
        .core
        .load_game_internal(first.to_str().unwrap())
        .unwrap();
    loaded.core.time.speed_multiplier = core.time.speed_multiplier;
    save(&mut loaded.core, &again);
    let (a, b) = (
        std::fs::read(&first).unwrap(),
        std::fs::read(&again).unwrap(),
    );
    parts.push(("save", debug_hash(&a)));
    parts.push(("save_again_equal", u64::from(a == b)));
    loaded.core.publish_pending_building_site_changes();
    parts.push(("loaded_sites", debug_hash(&site_products(&loaded.core))));
    for p in [first, again] {
        std::fs::remove_file(p).unwrap();
    }
    report(name, threads, &parts);
}

fn in_pool(threads: usize, op: impl FnOnce() + Send) {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap()
        .install(op);
}

/// The round's record: run before and after the refactor, the printed `P13B` lines compared.
#[test]
#[ignore = "PARCEL-13 P13b product record; prints digests, run before and after a site refactor"]
fn site_source_products() {
    let hours = std::env::var("P13B_HOURS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(48);
    let residents = std::env::var("P13B_RESIDENTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    for threads in [1, 8] {
        in_pool(threads, || {
            town_products("cell_town", threads, GrowthScenario::starter_town_on_cells(), hours);
            town_products(
                "painted_town",
                threads,
                GrowthScenario::starter_town(),
                hours,
            );
            let city = super::super::populated_city::zoned_city(800.0);
            report("zoned_city", threads, &site_products(&city));
            let mut populated = super::super::PopulatedCity::build(residents);
            for _ in 0..24 {
                populated.advance_hour();
            }
            let record = populated.record();
            let (mut core, _) = populated.into_core();
            core.publish_pending_building_site_changes();
            let mut parts = super::super::day_record::semantic_fingerprint(&core, &record);
            parts.extend(site_products(&core));
            report("populated_day", threads, &parts);
        });
    }
}

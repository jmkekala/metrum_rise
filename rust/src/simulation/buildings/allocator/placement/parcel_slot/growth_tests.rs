// SPDX-License-Identifier: GPL-3.0-or-later

//! Growth on painted land (`PARCEL-08` round G2, `docs/parcels.md` section 19.21): a queued
//! spawn reads its land again at its minute (bar G2-4), and the zoning lookups of section 19.16
//! (sites 1, 8, 10 to 14 and 17) give free land's answer (bar G2-7).

use super::tests::{HOUSE, KIOSK, painted_town};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{
    BuildingSiteEnvironment, DemandSpawnPlacementRejection, LandId, LandKind, free_land_available,
};
use crate::simulation::economy::demand::{DemandSpawnAction, DemandSpawnCandidatesByUse};
use crate::simulation::parcels::book::tests::fill;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::zoning::ZoneType;

// The hour's scan of the town, as a zone slot's setup makes it (every zone at once).
pub(super) fn scan(core: &mut SimCore) -> DemandSpawnCandidatesByUse {
    core.adopt_book_and_seal_take();
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    let catalog = core.demand.shared_runtime_catalog();
    core.allocator.collect_demand_spawn_candidates_by_use(
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &catalog,
        &[],
        BuildingSiteEnvironment {
            road_surface: &core.transit_network.roadbed,
            terrain: &core.heightmap,
            parcels: Some(&core.parcels),
        },
    )
}

fn key_of(action: &DemandSpawnAction) -> u64 {
    match action.parcel_id.kind() {
        LandKind::Free(key) => key,
        land => panic!("a candidate on painted land names a free key, not {land:?}"),
    }
}

// The land's plot as a placement would read it now: a shop's or a factory's lot where one is
// cut (`PARCEL-28`).
fn plot_now(core: &SimCore, action: &DemandSpawnAction) -> Option<Vec<[i64; 2]>> {
    // a house on residential-low land reads its recipe rectangle (`PARCEL-13` round P13c)
    let land_use = core.parcels.free_parcel(key_of(action))?.land_use?;
    let need = (core.allocator.registry.get(&action.asset_id))
        .and_then(|entry| super::parcel_need(entry, land_use))
        .unwrap();
    let plot = super::growth::landing_plot(
        &core.parcels,
        key_of(action),
        &need,
        &core.region_graph,
        &mut crate::simulation::parcels::lot::LotScratch::default(),
        &mut RectScratch::default(),
    )?;
    let origin = plot.origin;
    Some(
        plot.polygon
            .iter()
            .map(|p| [p[0] + origin[0], p[1] + origin[1]])
            .collect(),
    )
}

// The land's whole free parcel (or joined plot) as `free_land_plot` reads it now, in world
// millimetres: where a lot whose trial is refused lands.
fn whole_plot_now(core: &SimCore, action: &DemandSpawnAction) -> Option<Vec<[i64; 2]>> {
    let land_use = core.parcels.free_parcel(key_of(action))?.land_use?;
    let need = (core.allocator.registry.get(&action.asset_id))
        .and_then(|entry| super::parcel_need(entry, land_use))?;
    let plot = super::growth::free_land_plot(
        &core.parcels,
        key_of(action),
        &need,
        &mut RectScratch::default(),
    )?;
    let origin = plot.origin;
    Some(plot.polygon.iter().map(|p| [p[0] + origin[0], p[1] + origin[1]]).collect())
}

// A queued spawn at its minute, as the game executes it (`execute_seeded_demand_spawn_action`
// through the book), its applicant stream seeded with its land.
pub(super) fn execute(
    core: &mut SimCore,
    action: &DemandSpawnAction,
) -> Result<usize, DemandSpawnPlacementRejection> {
    core.adopt_book_and_seal_take();
    let result = core.allocator.execute_parcel_spawn(
        &mut core.parcels,
        action,
        Some(action.parcel_id.raw()),
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.heightmap,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.adopt_book_and_seal_take();
    result
}

// What a placement left: its built parcel's polygon.
fn built_polygon(core: &SimCore, index: usize) -> Vec<[i64; 2]> {
    let LandKind::Built(id) = core.allocator.buildings[index].parcel_id.kind() else {
        panic!("a building placed on painted land stands on a built parcel");
    };
    core.parcels.built().get(id).unwrap().polygon.clone()
}

// Executes `candidates` in order, each checked against its land read just before: a land that
// is gone is refused as `ParcelUnavailable`, and a placement stands on the plot read now, never
// on the scan's. Returns (placed, refused as gone).
fn execute_all(core: &mut SimCore, candidates: &[DemandSpawnAction]) -> (usize, usize) {
    let (mut placed, mut gone) = (0, 0);
    for action in candidates {
        core.adopt_book_and_seal_take();
        let mut now = plot_now(core, action);
        let mut whole_now = whole_plot_now(core, action);
        let refused = core.parcels.land_counters().lots_refused;
        let result = execute(core, action);
        // a lot the kernel's trial refused lands on the whole parcel (`PARCEL-28` rule 6): the
        // whole parcel's plot as it was read before the landing
        if core.parcels.land_counters().lots_refused > refused {
            now = whole_now.take();
        }
        match (now, result) {
            (None, Err(reason)) => {
                assert_eq!(reason, DemandSpawnPlacementRejection::ParcelUnavailable);
                gone += 1;
            }
            (None, Ok(_)) => panic!("{}: placed on land that is gone", action.asset_id),
            (Some(plot), Ok(index)) => {
                assert_eq!(built_polygon(core, index), plot, "{}", action.asset_id);
                assert_eq!(
                    core.allocator.buildings[index].applicant_seed,
                    action.parcel_id.raw()
                );
                placed += 1;
            }
            (Some(_), Err(_)) => {}
        }
    }
    (placed, gone)
}

fn all(found: &DemandSpawnCandidatesByUse) -> Vec<DemandSpawnAction> {
    (found.residential.iter())
        .chain(&found.commercial)
        .chain(&found.industrial)
        .map(|c| c.action.clone())
        .collect()
}

/// Bar G2-4, a neighbour built: the scan's candidates executed in turn on the painted grid
/// town, each reading its land again; the same spawn twice finds its land gone.
#[test]
fn a_queued_spawn_reads_its_land_again_after_a_neighbour_builds() {
    let mut core = painted_town();
    let found = scan(&mut core);
    let candidates = all(&found);
    assert!(!found.residential.is_empty() && !found.commercial.is_empty());
    assert!(!found.industrial.is_empty());
    let (placed, _) = execute_all(&mut core, &candidates);
    assert!(placed > 0);
    // every candidate again: each land was built, so each is gone or reads a new plot
    let (_, gone) = execute_all(&mut core, &candidates);
    assert!(gone > 0, "the lands built are gone");
}

/// Bar G2-4, a road edit: a street through the house block remakes its blocks; the scan's
/// candidates there are refused as gone or placed on their land as it is now.
#[test]
fn a_queued_spawn_reads_its_land_again_after_a_road_edit() {
    let mut core = painted_town();
    let found = scan(&mut core);
    let houses: Vec<DemandSpawnAction> = (found.residential.iter())
        .map(|c| c.action.clone())
        .filter(|a| {
            core.parcels.free_parcel(key_of(a)).is_some_and(|f| {
                f.block == crate::simulation::parcels::book::tests::block_at(&core, -100.0, -100.0)
            })
        })
        .collect();
    assert!(!houses.is_empty());
    crate::simulation::parcels::book::tests::commit(&mut core, (-150.0, -100.0), (-50.0, -100.0));
    core.adopt_book_and_seal_take();
    let (_, gone) = execute_all(&mut core, &houses);
    assert!(gone > 0, "the block's keys changed with its outline");
}

/// Bar G2-4, a rezoning: a house parcel's block zoned for shops or kept empty (round F2: the block
/// gesture's lines; since round F7 after a Block erase) before its minute is not built with a
/// house.
#[test]
fn a_queued_spawn_reads_its_land_again_after_a_repaint() {
    for paint in [LineValue::Land(LandUse::CommercialLow), LineValue::KeepEmpty] {
        let mut core = painted_town();
        let found = scan(&mut core);
        let action = (found.residential.iter())
            .map(|c| c.action.clone())
            .find(|a| a.asset_id.starts_with(HOUSE))
            .expect("a house candidate");
        let (centre, ..) = core
            .allocator
            .free_land_pose(
                &core.parcels,
                key_of(&action),
                &action.asset_id,
                &core.region_graph,
            )
            .unwrap();
        // round F7: a Block click no longer rewrites zoned frontage: the block is erased first
        // (the Block control's erase, unchanged), then zoned whole as before
        fill(&mut core, LineValue::Erase, centre.x, centre.y);
        fill(&mut core, paint, centre.x, centre.y);
        let result = execute(&mut core, &action);
        assert!(result.is_err(), "{paint:?}: {result:?}");
        assert!(core.allocator.buildings.is_empty());
    }
}

/// Bar G2-7: the zoning lookups of 19.16 on free land. Site 1 (a proposed door), 8 (another
/// asset on the same land), 10 (the seeded spawn without the book), 11 (the queue's entries),
/// 12 (availability) and 17 (the yards).
#[test]
fn the_zoning_lookups_give_free_lands_answer() {
    let mut core = painted_town();
    let found = scan(&mut core);
    let house = (found.residential.iter())
        .map(|c| c.action.clone())
        .find(|a| a.asset_id.starts_with(HOUSE))
        .unwrap();
    let shop = (found.commercial.iter())
        .map(|c| c.action.clone())
        .find(|a| a.asset_id == KIOSK || a.asset_id.contains("commercial"))
        .unwrap();
    // 12: available while the book holds the key, not without the book
    assert!(free_land_available(house.parcel_id, Some(&core.parcels)));
    assert!(!free_land_available(house.parcel_id, None));
    // 1: a proposed shop's door from its pose and attachment; none without the book
    let lanes = &core.transit_network.lane_system;
    let door = core.allocator.demand_site_entrance(
        shop.parcel_id,
        &shop.asset_id,
        Some(&core.parcels),
        &core.region_graph,
        lanes,
    );
    let (_, _, road, _) = core
        .allocator
        .free_land_pose(
            &core.parcels,
            key_of(&shop),
            &shop.asset_id,
            &core.region_graph,
        )
        .unwrap();
    let door = door.expect("a door on free land");
    assert_eq!((door.edge_idx, door.side), road);
    let none = core.allocator.demand_site_entrance(
        shop.parcel_id,
        &shop.asset_id,
        None,
        &core.region_graph,
        lanes,
    );
    assert!(none.is_none());
    // 8: another legal asset on the same land
    let catalog = core.demand.shared_runtime_catalog();
    let assets = core
        .allocator
        .collect_spawn_asset_candidates_by_profile(&core.zone_profiles, &catalog);
    let environment = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: Some(&core.parcels),
    };
    // the first house candidate whose land holds another asset (round P7b: on the houses' larger
    // cut the first candidate stands on a corner parcel that only its own asset fits)
    let alternative = |action: &DemandSpawnAction| {
        core.allocator.select_demand_spawn_alternative(
            action,
            &assets,
            core.config.zone_cell_m,
            &core.zone_profiles,
            &core.region_graph,
            &catalog,
            &[],
            environment,
            |_| true,
        )
    };
    let (with_other, other) = (found.residential.iter())
        .filter(|c| c.action.asset_id.starts_with(HOUSE))
        .find_map(|c| Some((c.action.clone(), alternative(&c.action)?)))
        .expect("another house on the same land");
    assert_eq!(other.parcel_id, with_other.parcel_id);
    assert_ne!(other.asset_id, with_other.asset_id);
    let without = BuildingSiteEnvironment {
        parcels: None,
        ..environment
    };
    assert!(
        core.allocator
            .select_demand_spawn_alternative(
                &with_other,
                &assets,
                core.config.zone_cell_m,
                &core.zone_profiles,
                &core.region_graph,
                &catalog,
                &[],
                without,
                |_| true
            )
            .is_none()
    );
    // 11: the queue keeps an entry on held land and skips one on land that is gone
    let now = 600;
    let queue = |core: &mut SimCore, book: bool| {
        let parcels = book.then_some(&core.parcels);
        core.demand.set_queued_construction_with_entrances(
            &core.allocator,
            parcels,
            now,
            [(7, now + 5, ZoneType::Residential, &house)],
            |_| None,
        );
        core.demand
            .queued_home_estimate_for_test(7, house.parcel_id)
            .is_some()
    };
    assert!(queue(&mut core, true));
    assert!(!queue(&mut core, false));
    // 10: placed; then 11 and 12 find the land gone
    let index = execute(&mut core, &house).unwrap();
    assert!(!free_land_available(house.parcel_id, Some(&core.parcels)));
    assert!(!queue(&mut core, true));
    // 17: the yards of a building on painted land: laid from its rectangle as a lot's (round
    // T3 replaced G2's "nothing laid"), nothing asserted
    crate::nodes::simulation_node::vegetation_api::publish_yards(&mut core);
    let b = &core.allocator.buildings[index];
    let key = (b.parcel_id.raw(), b.build_generation);
    let authored = (core.allocator.registry.get(&b.asset_id))
        .and_then(|entry| entry.manifest.building.as_ref())
        .is_some_and(|data| data.yard_hedge.is_some() || !data.yard_planting.is_empty());
    // a house on a generated plot lays its border instead (round P13d)
    let generated = core.allocator.site_of(index).unwrap().is_generated();
    assert_eq!(
        core.vegetation_edits.yard_record(key) != [None, None],
        authored || generated
    );
    let _ = LandId::NONE;
}

/// Bar G2-5 by counters: the scan cuts no block (the book's cache is current), reads the free
/// parcels of the painted blocks only (every free parcel of the slot's zone is counted once),
/// and with nothing painted offers nothing and reads nothing of the book.
#[test]
fn the_scan_reads_painted_blocks_only_and_cuts_nothing() {
    let mut core = painted_town();
    let before = core.parcels.free_counters();
    let found = scan(&mut core);
    assert_eq!(
        core.parcels.free_counters(),
        before,
        "the scan cut no block"
    );
    let mut zoned = [0; 3];
    for (_, entry) in core.parcels.painted_blocks() {
        for use_ in entry.cut.land_use[..entry.cut.free as usize].iter().flatten() {
            let index = match use_.zoning().0 {
                ZoneType::Residential => 0,
                ZoneType::Commercial => 1,
                _ => 2,
            };
            zoned[index] += 1;
        }
    }
    let read = found.availability.map(|a| a.free_lots);
    assert_eq!(read, zoned, "each zoned free parcel read once");
    // nothing painted: no candidate, no lot
    let mut bare = crate::simulation::parcels::book::tests::grid_city();
    super::tests::install_stock(&mut bare);
    let found = scan(&mut bare);
    assert!(found.residential.is_empty() && found.commercial.is_empty());
    assert!(found.availability.iter().all(|a| a.free_lots == 0));
    assert_eq!(bare.parcels.painted_block_count(), 0);
}

/// Step 5, diagnostics: the agent tool's `query lots` (`lot_verdicts`) gives every zoned free
/// parcel's assets with the placement's verdict by name, beside the lots'.
#[test]
fn the_lot_query_gives_free_parcels_and_their_refusals() {
    let mut core = painted_town();
    core.adopt_book_and_seal_take();
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    let catalog = core.demand.shared_runtime_catalog();
    let env = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: Some(&core.parcels),
    };
    let rows = core
        .allocator
        .lot_verdicts(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
    let free: Vec<_> = rows
        .iter()
        .filter(|r| matches!(LandId::from_raw(r.parcel).kind(), LandKind::Free(_)))
        .collect();
    assert!(
        free.iter().any(|r| r.refusal.is_none()),
        "some assets stand"
    );
    assert!(
        free.iter().any(|r| r.refusal.is_some()),
        "some are refused by name"
    );
    let without = core.allocator.lot_verdicts(
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &catalog,
        BuildingSiteEnvironment {
            parcels: None,
            ..env
        },
    );
    assert_eq!(without.len() + free.len(), rows.len());
}

/// Bar G2-5's record: the zone slot's scan on the 30k benchmark city, every block painted with
/// houses, against the cell scan alone on the same city and with the book holding no paint;
/// interleaved samples, medians. Release, run by hand:
/// `PARCEL_SCAN_SAMPLES=15 $TEST_BINARY ...parcel_scan_record_on_the_benchmark_city --exact --ignored --nocapture`.
#[test]
#[ignore = "release record of PARCEL-08 round G2 on the 30k benchmark city"]
fn parcel_scan_record_on_the_benchmark_city() {
    use crate::nodes::sim::core::PopulatedCity;
    use crate::simulation::parcels::book::ParcelBook;
    use crate::simulation::parcels::book::tests::{fill, inside_point};
    use std::time::Instant;
    let samples: usize = std::env::var("PARCEL_SCAN_SAMPLES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(15);
    let (mut core, _) = PopulatedCity::build(30_000).into_core();
    core.adopt_book_and_seal_take();
    let world = *core.parcels.world();
    core.parcels = ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
    core.adopt_book_and_seal_take();
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    let catalog = core.demand.shared_runtime_catalog();
    let assets = core
        .allocator
        .collect_spawn_asset_candidates_by_profile(&core.zone_profiles, &catalog);
    let bare = ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
    // every block of the city painted with houses
    // the blocks of the block maker with large land (the store's before round U4)
    let maker_blocks = crate::simulation::parcels::blocks::blocks_with_large_land(
        &core.region_graph,
        &core.transit_network.roadbed,
        &world,
    )
    .blocks;
    let points: Vec<(f32, f32)> = (maker_blocks.iter())
        .filter_map(inside_point)
        .map(|p| (p[0] as f32 / 1000.0, p[1] as f32 / 1000.0))
        .collect();
    // round PF1: whether each click's block is open land (large land) or a closed block
    let on_open: Vec<bool> = (maker_blocks.iter())
        .filter(|b| inside_point(b).is_some())
        .map(|b| matches!(b.land, crate::simulation::parcels::blocks::BlockLand::Large { .. }))
        .collect();
    let mut clicks: [(Vec<f64>, [u64; 6]); 2] = Default::default();
    // round PF4: per click the book's stages (`book::step_split`), the rest of the click, and
    // this record's own two counter reads
    let mut splits: [Vec<[f64; 8]>; 2] = Default::default();
    use crate::simulation::parcels::book::step_split;
    let t = Instant::now();
    for (&(x, z), &open) in points.iter().zip(&on_open) {
        let probe = Instant::now();
        let before = core.parcels.zoned_counters();
        let probe_ms = probe.elapsed().as_secs_f64() * 1000.0;
        step_split::take();
        let click = Instant::now();
        fill(&mut core, LineValue::Land(LandUse::ResidentialLow), x, z);
        let click_ms = click.elapsed().as_secs_f64() * 1000.0;
        let stages = step_split::take();
        let (times, sums) = &mut clicks[usize::from(open)];
        times.push(click_ms);
        let probe = Instant::now();
        let after = core.parcels.zoned_counters();
        let probe_ms = probe_ms + probe.elapsed().as_secs_f64() * 1000.0;
        let mut split = [0.0; 8];
        split[..6].copy_from_slice(&stages);
        split[6] = click_ms - stages.iter().sum::<f64>();
        split[7] = probe_ms;
        splits[usize::from(open)].push(split);
        for (sum, value) in sums.iter_mut().zip([
            after.window_cells - before.window_cells,
            after.cells_read - before.cells_read,
            after.shapes - before.shapes,
            after.in_scope - before.in_scope,
            after.made - before.made,
            after.kept - before.kept,
        ]) {
            *sum += value;
        }
    }
    // round PF1 (`docs/parcels.md` 20.32, "Analysis: round PF1"): the Block clicks by the land
    // clicked, with what each click's window did in the mean
    for (label, (times, sums)) in ["a closed block", "open land"].into_iter().zip(&mut clicks) {
        times.sort_by(f64::total_cmp);
        let n = times.len().max(1) as u64;
        eprintln!(
            "RECORD PF1 Block clicks on {label}: n={} median {:.3} ms worst {:.3} ms; a click's window in the mean: {} cells, {} cells read, {} shapes, {} entries in scope, {} blocks made, {} kept",
            times.len(),
            times.get(times.len() / 2).copied().unwrap_or(0.0),
            times.last().copied().unwrap_or(0.0),
            sums[0] / n,
            sums[1] / n,
            sums[2] / n,
            sums[3] / n,
            sums[4] / n,
            sums[5] / n
        );
    }
    // round PF4 (`docs/parcels.md` 20.32, "As built: round PF4"): each stage's median over the
    // clicks of each kind
    for (label, split) in ["a closed block", "open land"].into_iter().zip(&splits) {
        let medians: Vec<String> = (0..8)
            .map(|stage| {
                let mut v: Vec<f64> = split.iter().map(|s| s[stage]).collect();
                v.sort_by(f64::total_cmp);
                format!("{:.4}", v.get(v.len() / 2).copied().unwrap_or(0.0))
            })
            .collect();
        eprintln!(
            "RECORD PF4 Block click split on {label}: n={}; medians ms: lines written and matched {}, catch-up and keys {}, PF2's open-curb test {}, window or open entries matched {}, matches and cuts {}, check from nothing {}, the click outside the book's step {}, the record's counter reads {}",
            split.len(),
            medians[0],
            medians[1],
            medians[2],
            medians[3],
            medians[4],
            medians[5],
            medians[6],
            medians[7]
        );
    }
    eprintln!(
        "RECORD painted {} blocks of {} in {:.1} ms",
        core.parcels.painted_block_count(),
        points.len(),
        t.elapsed().as_secs_f64() * 1000.0
    );
    let free: usize = (core.parcels.painted_blocks())
        .map(|(_, e)| e.cut.free as usize)
        .sum();
    let scan = |book: Option<&ParcelBook>, zone: ZoneType| {
        // every block scanned, none kept (`PERF-46`)
        core.allocator.kept_scans.clear();
        let t = Instant::now();
        let found = core.allocator.collect_demand_spawn_candidates_from_assets(
            core.config.zone_cell_m,
            &core.zone_profiles,
            &core.region_graph,
            &catalog,
            &[],
            BuildingSiteEnvironment {
                road_surface: &core.transit_network.roadbed,
                terrain: &core.heightmap,
                parcels: book,
            },
            &assets,
            Some(zone),
        );
        (t.elapsed().as_secs_f64() * 1000.0, found)
    };
    let cuts = core.parcels.free_counters().cuts;
    for zone in [
        ZoneType::Residential,
        ZoneType::Commercial,
        ZoneType::Industrial,
    ] {
        // in the order a game meets them: the cell scan alone, the book with no paint (no
        // solve of free land cached yet), then the painted book, its first scan cold and the
        // rest warm, one after another as the hours run (a scan of another book in between
        // prunes the painted book's cached solves, so it comes last)
        let (mut cells, mut empty, mut painted) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..samples {
            cells.push(scan(None, zone).0);
        }
        for _ in 0..samples {
            empty.push(scan(Some(&bare), zone).0);
        }
        let (cold, found) = scan(Some(&core.parcels), zone);
        for _ in 0..samples {
            painted.push(scan(Some(&core.parcels), zone).0);
        }
        let read = (found.availability.iter())
            .map(|a| a.free_lots)
            .sum::<usize>();
        let median = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            (v[v.len() / 2], v[0], v[v.len() - 1])
        };
        eprintln!(
            "RECORD {zone:?}: free parcels {free}, lots and parcels read {read}, candidates r {} c {} i {}; \
             median (min, max) ms: cells {:?}, book without paint {:?}, painted cold {cold:.2}, \
             painted warm {:?}",
            found.residential.len(),
            found.commercial.len(),
            found.industrial.len(),
            median(&mut cells),
            median(&mut empty),
            median(&mut painted)
        );
        // the bare book prunes the painted book's solves, so the next zone starts as this did
        let _ = scan(Some(&bare), zone);
    }
    assert_eq!(
        core.parcels.free_counters().cuts,
        cuts,
        "the scans cut no block"
    );
}

/// The record of `PARCEL-13` round P13c (`docs/parcels.md` section 21.12, risk 2 of 21.8), by
/// counters, no timing: the residential zone slot's scan on the 30k benchmark city, every block
/// painted with houses (bar G2-5's method), with the houses on generated plots: free parcels
/// read, house candidates offered (the houses growth would place, one a parcel), and the scan's
/// work on single parcels: assets tried and poses placed (distinct needs a parcel), against the
/// distinct authored needs the same assets would have asked. Run by hand:
/// `$TEST_BINARY ...generated_plot_scan_record_on_the_benchmark_city --exact --ignored --nocapture`.
#[test]
#[ignore = "record of PARCEL-13 round P13c on the 30k benchmark city"]
fn generated_plot_scan_record_on_the_benchmark_city() {
    scan_record(LandUse::ResidentialLow, ZoneType::Residential, "P13C");
}

/// The record of `PARCEL-13` round P13e2 (`docs/parcels.md` section 21.16), round P13c's
/// method on shop land: the commercial zone slot's scan on the 30k benchmark city, every block
/// painted commercial low, the shops on generated plots: free parcels, shop candidates offered
/// (by asset), assets tried and poses placed on single parcels; then the docked shops tried on
/// every free parcel as growth places them (`junction_tally`): poses, refused by the freight
/// junction rule (`ZONE-23`), placed. Run by hand:
/// `$TEST_BINARY ...generated_shop_scan_record_on_the_benchmark_city --exact --ignored --nocapture`.
#[test]
#[ignore = "record of PARCEL-13 round P13e2 on the 30k benchmark city"]
fn generated_shop_scan_record_on_the_benchmark_city() {
    let core = scan_record(LandUse::CommercialLow, ZoneType::Commercial, "P13E2");
    let tally = super::shop_tests::junction_tally(&core);
    eprintln!("P13E2 junction (asset, poses, refused at the junction, placed): {tally:?}");
}

/// The record of `PARCEL-13` round P13g2 (`docs/parcels.md` section 21.17), round P13e2's
/// method on industrial land: the industrial zone slot's scan on the 30k benchmark city, every
/// block painted industrial low, the factories on generated plots: free parcels, factory
/// candidates offered (by asset), assets tried and poses placed on single parcels; then both
/// factories tried on every free parcel as growth places them (`junction_tally_on`, the single
/// parcel or the joined plot it starts): poses, refused by the freight junction rule
/// (`ZONE-23`), placed. Run by hand:
/// `$TEST_BINARY ...generated_factory_scan_record_on_the_benchmark_city --exact --ignored --nocapture`.
#[test]
#[ignore = "record of PARCEL-13 round P13g2 on the 30k benchmark city"]
fn generated_factory_scan_record_on_the_benchmark_city() {
    use super::tests::{FOOD, MACHINERY};
    let core = scan_record(LandUse::IndustrialLow, ZoneType::Industrial, "P13G2");
    let tally =
        super::shop_tests::junction_tally_on(&core, LandUse::IndustrialLow, &[MACHINERY, FOOD]);
    eprintln!("P13G2 junction (asset, poses, refused at the junction, placed): {tally:?}");
}

/// The record of `PARCEL-13` round P13r2 (`docs/parcels.md` section 21.4a), round P13c's method
/// on row-house land: the residential zone slot's scan on the 30k benchmark city, every block
/// painted residential medium, the row houses on generated plots: free parcels, row-house
/// candidates offered, assets tried and poses placed on single parcels, distinct authored needs
/// and generated keys. Run by hand:
/// `$TEST_BINARY ...generated_row_scan_record_on_the_benchmark_city --exact --ignored --nocapture`.
#[test]
#[ignore = "record of PARCEL-13 round P13r2 on the 30k benchmark city"]
fn generated_row_scan_record_on_the_benchmark_city() {
    scan_record(LandUse::ResidentialMedium, ZoneType::Residential, "P13R2");
}

// The scan record of rounds P13c, P13e2, P13g2 and P13r2 on `land_use` (zone slot `zone`), the city
// returned.
fn scan_record(land_use: LandUse, zone: ZoneType, label: &str) -> SimCore {
    use std::hash::{DefaultHasher, Hash, Hasher};
    use super::ScanCounts;
    use crate::nodes::sim::core::PopulatedCity;
    use crate::simulation::parcels::book::ParcelBook;
    use crate::simulation::parcels::book::tests::{fill, inside_point};
    let (mut core, _) = PopulatedCity::build(30_000).into_core();
    core.adopt_book_and_seal_take();
    let world = *core.parcels.world();
    core.parcels = ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
    core.adopt_book_and_seal_take();
    core.transit_network
        .roadbed
        .compile_dirty(&core.region_graph);
    let catalog = core.demand.shared_runtime_catalog();
    let assets = core
        .allocator
        .collect_spawn_asset_candidates_by_profile(&core.zone_profiles, &catalog);
    // the blocks of the block maker with large land (the store's before round U4)
    let points: Vec<(f32, f32)> = (crate::simulation::parcels::blocks::blocks_with_large_land(
        &core.region_graph,
        &core.transit_network.roadbed,
        &world,
    )
    .blocks
    .iter())
        .filter_map(inside_point)
        .map(|p| (p[0] as f32 / 1000.0, p[1] as f32 / 1000.0))
        .collect();
    for &(x, z) in &points {
        fill(&mut core, LineValue::Land(land_use), x, z);
    }
    let free: usize = (core.parcels.painted_blocks())
        .map(|(_, e)| e.cut.free as usize)
        .sum();
    // the land use's assets: their distinct authored needs and generated keys
    let (zone_type, density) = land_use.zoning();
    let profile = (core.zone_profiles)
        .runtime_id_for_zone_density(zone_type, density)
        .unwrap();
    let mut authored = Vec::new();
    let mut generated = Vec::new();
    let mut refused = Vec::new();
    for candidate in &assets[&profile].candidates {
        let entry = core.allocator.registry.get(&candidate.qualified_id).unwrap();
        if let Some(need) = entry.plot_need().filter(|n| !authored.contains(n)) {
            authored.push(need);
        }
        match super::parcel_need(entry, land_use) {
            Some(need) if !generated.contains(&need.key()) => generated.push(need.key()),
            Some(_) => {}
            None => refused.push(candidate.qualified_id.clone()),
        }
    }
    ScanCounts::start();
    let found = core.allocator.collect_demand_spawn_candidates_from_assets(
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &catalog,
        &[],
        BuildingSiteEnvironment {
            road_surface: &core.transit_network.roadbed,
            terrain: &core.heightmap,
            parcels: Some(&core.parcels),
        },
        &assets,
        Some(zone),
    );
    let counts = ScanCounts::stop();
    let offered = match zone {
        ZoneType::Commercial => &found.commercial,
        ZoneType::Industrial => &found.industrial,
        _ => &found.residential,
    };
    // the parcels' candidates (free land, single or joined) by asset; the rest are cell lots
    let mut by_asset = std::collections::BTreeMap::<&str, usize>::new();
    for candidate in offered {
        if matches!(candidate.action.parcel_id.kind(), LandKind::Free(_)) {
            *by_asset.entry(candidate.action.asset_id.as_str()).or_default() += 1;
        }
    }
    // every candidate offered, land and asset, in the scan's order: what a change must keep
    let mut digest = DefaultHasher::new();
    for candidate in offered {
        (candidate.action.parcel_id.raw(), candidate.action.asset_id.as_str()).hash(&mut digest);
    }
    let digest = digest.finish();
    eprintln!(
        "{label} scan: painted blocks {}, free parcels {free}, candidates offered {} (on \
         parcels {} {by_asset:?}); \
         single parcels scanned {}, assets tried {}, poses placed {} ({:.2} a parcel), \
         ladder rungs beyond the first {}, lots asked {} (posed on the lot {}); \
         assets {}, distinct authored needs {}, distinct generated needs {}, refused {refused:?}; \
         lots refused by the early test {}, fits run {}, lots cut {}, joined plots walked {}; \
         candidates' digest {digest:016x}",
        core.parcels.painted_block_count(),
        offered.len(),
        by_asset.values().sum::<usize>(),
        counts.parcels,
        counts.assets,
        counts.poses,
        counts.poses as f64 / counts.parcels.max(1) as f64,
        counts.rungs,
        counts.lots,
        counts.on_lots,
        assets[&profile].candidates.len(),
        authored.len(),
        generated.len(),
        counts.early,
        counts.lots - counts.early,
        counts.cut,
        counts.joined,
    );
    core
}

/// The timed record of `PARCEL-28` round P28 (`docs/parcels.md` section 20.29, cost, timed): the
/// hourly scan's parcel work on the 30k benchmark city, every block painted for shops, then every
/// block painted for factories (round P13c's method, `scan_record`), the zone slot's scan alone
/// timed warm, `PARCEL_SCAN_SAMPLES` samples (default 7), median, min and max in ms. The same
/// record runs on the branch point and the tip. Release, run by hand, pinned:
/// `RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 $TEST_BINARY
/// ...landing_scan_timed_record_on_the_benchmark_city --exact --ignored --nocapture`.
#[test]
#[ignore = "release timed record of PARCEL-28 round P28 on the 30k benchmark city"]
fn landing_scan_timed_record_on_the_benchmark_city() {
    use std::time::Instant;
    let samples: usize = std::env::var("PARCEL_SCAN_SAMPLES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(7);
    for (land_use, zone, label) in [
        (LandUse::CommercialLow, ZoneType::Commercial, "shops"),
        (LandUse::IndustrialLow, ZoneType::Industrial, "factories"),
    ] {
        let core = scan_record(land_use, zone, "P28T");
        let catalog = core.demand.shared_runtime_catalog();
        let assets = core
            .allocator
            .collect_spawn_asset_candidates_by_profile(&core.zone_profiles, &catalog);
        let scan = || {
            // every block scanned, none kept (`PERF-46`)
            core.allocator.kept_scans.clear();
            let t = Instant::now();
            let found = core.allocator.collect_demand_spawn_candidates_from_assets(
                core.config.zone_cell_m,
                &core.zone_profiles,
                &core.region_graph,
                &catalog,
                &[],
                BuildingSiteEnvironment {
                    road_surface: &core.transit_network.roadbed,
                    terrain: &core.heightmap,
                    parcels: Some(&core.parcels),
                },
                &assets,
                Some(zone),
            );
            std::hint::black_box(found);
            t.elapsed().as_secs_f64() * 1000.0
        };
        // one scan warms the shared site solves, as the hours before it would
        scan();
        let mut times: Vec<f64> = (0..samples).map(|_| scan()).collect();
        times.sort_by(f64::total_cmp);
        eprintln!(
            "P28T {label}: scan median {:.2} ms (min {:.2}, max {:.2}) of {samples}: {times:.2?}",
            times[times.len() / 2],
            times[0],
            times[times.len() - 1]
        );
    }
}

/// The lot function's asks on the benchmark city as the scan makes them (`PARCEL-28`, section
/// 20.29, cost, timed): every free parcel painted for shops, then for factories, asked once per
/// shop's or factory's need, by result: the asks refused with no room (most before any clip; a
/// refusal at the low end's extent may still clip the high end) and the asks past it, each of
/// which clips the parcel once or twice (into the lot's scratch since round P28b). Run by hand:
/// `$TEST_BINARY ...landing_lot_asks_on_the_benchmark_city --exact --ignored --nocapture`.
#[test]
#[ignore = "record of PARCEL-28 round P28 on the 30k benchmark city"]
fn landing_lot_asks_on_the_benchmark_city() {
    use crate::simulation::parcels::check::frontage_flags;
    use crate::simulation::parcels::frontage::Cut;
    use crate::simulation::parcels::lot::{LotRefusal, LotScratch, landing_lot};
    use crate::simulation::parcels::rect::{RectScratch, rect_fit_room};
    use crate::simulation::parcels::types::Block;
    for (land_use, zone) in [
        (LandUse::CommercialLow, ZoneType::Commercial),
        (LandUse::IndustrialLow, ZoneType::Industrial),
    ] {
        let core = scan_record(land_use, zone, "P28A");
        let catalog = core.demand.shared_runtime_catalog();
        let assets = core
            .allocator
            .collect_spawn_asset_candidates_by_profile(&core.zone_profiles, &catalog);
        let (zone_type, density) = land_use.zoning();
        let profile_id = (core.zone_profiles)
            .runtime_id_for_zone_density(zone_type, density)
            .unwrap();
        let rects: Vec<(i64, i64)> = (assets[&profile_id].candidates.iter())
            .filter_map(|c| core.allocator.registry.get(&c.qualified_id))
            .filter_map(|entry| super::parcel_need(entry, land_use))
            .map(|need| need.rect())
            .map(|r| (r.width, r.depth))
            .collect();
        let profile = Cut::of(land_use).profile();
        let (mut s, mut front) = (LotScratch::default(), Vec::new());
        let mut rect = RectScratch::default();
        // [asks, no room with no cut rectangle, no room after it fits, low, high, refused]
        let mut n = [0u64; 6];
        // the asks an exact test before the fit would refuse (round P28b): the parcel's box's
        // diagonal, or its diameter (its greatest vertex distance), under `C`'s width plus the
        // profile's, so that no frame can hold the cut rectangle and the rest's width; of them
        // [by the box before any fit, after it, by the diameter before any fit, after it]
        let mut early = [0u64; 4];
        for (key, entry) in core.parcels.painted_blocks() {
            let Some(road_block) = core.parcels.block(key) else {
                continue;
            };
            let Ok(whole) = Block::new(&road_block.input) else {
                continue;
            };
            for i in 0..entry.cut.free as usize {
                if entry.cut.land_use[i] != Some(land_use) {
                    continue;
                }
                let polygon = &entry.cut.parcels[i].polygon;
                frontage_flags(&whole, polygon, &mut front);
                for &need in &rects {
                    n[0] += 1;
                    let c = (need.0.max(profile.rect_width), need.1.max(profile.rect_depth));
                    let fits = rect_fit_room(polygon, &front, c.0, c.1, &mut rect).is_some();
                    let at = match landing_lot(&whole, polygon, &front, &profile, need, &mut s) {
                        Err(LotRefusal::NoRoom) if !fits => 1,
                        Err(LotRefusal::NoRoom) => 2,
                        Ok(false) => 3,
                        Ok(true) => 4,
                        Err(_) => 5,
                    };
                    n[at] += 1;
                    let reach = (c.0 + profile.rect_width) as i128;
                    let [x0, y0, x1, y1] = crate::simulation::parcels::geom::bounds(polygon);
                    let (dx, dy) = ((x1 - x0) as i128, (y1 - y0) as i128);
                    let diameter = (polygon.iter())
                        .flat_map(|&a| {
                            polygon.iter().map(move |&b| {
                                let (dx, dy) = ((a[0] - b[0]) as i128, (a[1] - b[1]) as i128);
                                dx * dx + dy * dy
                            })
                        })
                        .max()
                        .unwrap_or(0);
                    for (k, refused) in
                        [dx * dx + dy * dy < reach * reach, diameter < reach * reach]
                            .into_iter()
                            .enumerate()
                    {
                        if refused {
                            assert!(at == 1 || at == 2, "an early refusal of an ask that passes");
                            early[2 * k + (at == 2) as usize] += 1;
                        }
                    }
                }
            }
        }
        // clips: a low-end lot 1, a high-end lot 2, a refusal past no room 1 or 2, no room with
        // the cut rectangle fitted 0 or 1 (the high end's), no room without it 0
        eprintln!(
            "P28A {land_use:?}: asks {}, no room before any fit {}, no room after the fit {}, \
             a lot at the low end {}, at the high end {}, refused after a clip {}; clips {} to {}",
            n[0],
            n[1],
            n[2],
            n[3],
            n[4],
            n[5],
            n[3] + 2 * n[4] + n[5],
            n[3] + 2 * n[4] + 2 * n[5] + n[2]
        );
        eprintln!(
            "P28A {land_use:?}: refused before the fit by the box {} (no room before any fit) and \
             {} (after it), by the diameter {} and {}",
            early[0], early[1], early[2], early[3]
        );
    }
}

/// The record of `PARCEL-35` round NP2 (`docs/parcels.md` 19.21, the next joined plot), by
/// counters, no timing: on the grid town (`painted_town`) and on the 30k benchmark city with
/// every block painted industrial low (`scan_record`'s setup), the site solves of the hour's scan
/// and of the next one on the same land, the candidates offered on free land, and the free-land
/// rows of the lot query that stand, each written to `$NP2_ROWS` (`label parcel asset verdict`)
/// when set. Run by hand on the branch point and the branch:
/// `NP2_ROWS=$ARTIFACTS/rows.txt $TEST_BINARY ...next_plot_record --exact --ignored --nocapture`.
#[test]
#[ignore = "record of PARCEL-35 round NP2"]
fn next_plot_record() {
    use std::io::Write;
    let mut out = std::env::var("NP2_ROWS")
        .ok()
        .map(|path| std::fs::File::create(path).expect("the rows' file"));
    let mut report = |label: &str, core: &mut SimCore| {
        let solves = core.allocator.site_feasibility_solve_count();
        let found = scan(core);
        let first = core.allocator.site_feasibility_solve_count() - solves;
        let solves = core.allocator.site_feasibility_solve_count();
        let again = scan(core);
        let next = core.allocator.site_feasibility_solve_count() - solves;
        let on_free = |c: &Vec<crate::simulation::economy::demand::DemandSpawnCandidate>| {
            (c.iter()).filter(|c| matches!(c.action.parcel_id.kind(), LandKind::Free(_))).count()
        };
        let offered = [&found.residential, &found.commercial, &found.industrial].map(on_free);
        let offered_again = [&again.residential, &again.commercial, &again.industrial].map(on_free);
        let catalog = core.demand.shared_runtime_catalog();
        let env = BuildingSiteEnvironment {
            road_surface: &core.transit_network.roadbed,
            terrain: &core.heightmap,
            parcels: Some(&core.parcels),
        };
        let rows = (core.allocator).lot_verdicts(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
        let free: Vec<_> = (rows.iter())
            .filter(|r| matches!(LandId::from_raw(r.parcel).kind(), LandKind::Free(_)))
            .collect();
        let standing = free.iter().filter(|r| r.refusal.is_none()).count();
        if let Some(out) = out.as_mut() {
            for r in &free {
                let verdict = r.refusal.as_deref().unwrap_or("ok");
                writeln!(out, "{label} {} {} {verdict}", r.parcel, r.asset).expect("a row written");
            }
        }
        eprintln!(
            "NP2R {label}: site solves, first scan {first}, next scan {next}; candidates on free \
             land (r, c, i) {offered:?}, next scan {offered_again:?}; free-land rows {}, \
             standing {standing}",
            free.len()
        );
    };
    let mut town = painted_town();
    report("grid_town", &mut town);
    let mut city = scan_record(LandUse::IndustrialLow, ZoneType::Industrial, "NP2");
    report("city_industry", &mut city);
}

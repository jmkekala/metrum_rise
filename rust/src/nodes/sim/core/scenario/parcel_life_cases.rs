// SPDX-License-Identifier: GPL-3.0-or-later

//! The life of a building on a parcel (`PARCEL-08` round G3, `docs/parcels.md` section 19.24):
//! removal by every cause leaves nothing behind, a repaint under a building starts today's
//! grace, a level change keeps the parcel, a parcel cleared and built again draws with the next
//! generation, and a pack changed under a saved city takes its buildings through the
//! missing-asset path. Each path is reached through the game's own entry (the bulldoze tool,
//! the hour's clearances, the day's cleanup, the level-change queue, a load) and run on a cell
//! lot beside it, which must give the same outcome in the same terms.

use super::parcel_cases::{hour_hash, run_hours};
use super::*;
use crate::simulation::buildings::allocator::parcel_slot_tests::{
    HOUSE, HOUSE_LEFT, left_behind, painted_town as grid_town, place_at,
};
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::core::scheduler::{SLOTS_PER_DAY, SLOTS_PER_HOUR};
use crate::simulation::economy::demand::{
    DemandBuildingActionPlan, DemandSpawnAction, demand_building_action_key,
};
use crate::simulation::parcels::geom::polygons_overlap;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::book::tests::{fill, rezone_built, rezone_land, zone};
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::zoning::ZoneDensity;
use std::path::PathBuf;

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "metrum-parcel-life-{name}-{}.sqlite",
        std::process::id()
    ))
}

// The centre of building `index`'s rectangle in world metres: its pose's origin (every need is
// centred on the asset's origin, `PlotNeed`).
fn centre_of(core: &SimCore, index: usize) -> Vector2 {
    let b = &core.allocator.buildings[index];
    Vector2::new(b.center_x, b.center_y)
}

// The built parcel of building `index`.
fn built_id(core: &SimCore, index: usize) -> u64 {
    match core.allocator.buildings[index].parcel_id.kind() {
        LandKind::Built(id) => id,
        other => panic!("building {index} stands on {other:?}"),
    }
}

// The residential low-density profile and the commercial one.
fn profile(core: &SimCore, zone: ZoneType) -> u16 {
    (core.zoning.profiles)
        .runtime_id_for_zone_density(zone, ZoneDensity::Low)
        .unwrap()
}

// A house on a zoning lot made at `(x, z)`, as today's growth places one (round G1b's helper).
fn house_on_lot(core: &mut SimCore, x: f32, z: f32) -> usize {
    let residential = profile(core, ZoneType::Residential);
    let lot = (core.zoning)
        .place_or_rezone_default_parcel_at(x, z, residential, &core.region_graph)
        .expect("a lot");
    let placed = core.allocator.execute_demand_spawn_action(
        &DemandSpawnAction {
            parcel_id: lot.into(),
            asset_id: HOUSE_LEFT.into(),
        },
        &mut core.zoning,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.heightmap,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    placed.expect("a house on a zoning lot")
}

// Whether a free parcel of a painted block lies over the world polygon `land` (millimetres).
fn free_over(core: &SimCore, land: &[crate::simulation::parcels::types::Point]) -> bool {
    let book = &core.parcels;
    book.painted_blocks().any(|(key, entry)| {
        (entry.free_parcels().iter())
            .filter_map(|p| book.to_world(key, &p.polygon))
            .any(|p| polygons_overlap(&p, land))
    })
}

// ---------------------------------------------------------------------------------------------
// Removal by every cause (bars G3-2 and G3-3).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    // the bulldoze tool
    Demolition,
    // growth's clearance of a deserted building: the hour's plan queued, the removal window
    Clearance,
    // a repaint under the building, the grace run out at its daily phase
    Expired,
    // the building's asset gone from the pack at a load, cleared by the day's cleanup
    MissingAsset,
}

// Where the lot of the cell house stands in the house block, as in round G1b's test of the two
// systems: placed first, it is taken land, and the parcel house takes a plot clear of it.
const LOT_AT: (f32, f32) = (-60.0, -120.0);
// Time for construction to end and every building's daily phase to come round.
const SETTLE_DAYS: u64 = 2;
// Five daily phases: the first finds the land incompatible and starts three days of grace,
// the fourth finds the grace run out and queues the removal.
const GRACE_RUN_DAYS: u64 = 5;

fn run_days(core: &mut SimCore, days: u64) {
    core.run_slots_through_for_test(core.time.absolute_slot() + days * SLOTS_PER_DAY);
    core.adopt_pending_cell_lots();
}

// What a removed building could leave behind beyond round G1b's comparison: the yards laid
// (keys), supply's owner slots of free land, and the release counts' blocks.
// Each part as its debug text, so a difference names its part.
fn left_behind_g3(core: &mut SimCore) -> Vec<String> {
    let base = format!("{:?}", left_behind(core));
    let edits = &core.vegetation_edits;
    let yards: Vec<(u64, u32)> = (edits.yard_hedges().chain(edits.yard_planting()))
        .map(|(key, _)| *key)
        .collect();
    // supply's owner slots: the keys held and their land uses; which slot a key holds follows
    // the order keys came and went (round S1), so a town where a parcel was built and released
    // numbers them otherwise
    let owners = core.demand.saved_parcel_owners();
    let mut held: Vec<(u64, u8)> = (owners.held.iter())
        .map(|&(_, key, land_use)| (key, land_use.id()))
        .collect();
    held.sort_unstable();
    vec![
        base,
        format!("yards {yards:?}"),
        format!("owners {} {held:?}", owners.len),
    ]
}

// Compares two lists of parts, naming the first difference within a part.
fn assert_same_parts(a: &[String], b: &[String], what: &str) {
    for (x, y) in a.iter().zip(b) {
        if x != y {
            let at = (x.bytes().zip(y.bytes()))
                .position(|(p, q)| p != q)
                .unwrap_or(0);
            let from = at.saturating_sub(300);
            panic!(
                "{what}: differs at {at}\n left: ...{}\nright: ...{}",
                &x[from..(at + 300).min(x.len())],
                &y[from..(at + 300).min(y.len())]
            );
        }
    }
    assert_eq!(a.len(), b.len());
}

// The grid town of round G1b with its paint, its cell lot (made, empty) and the clock run on;
// with `build`, a house placed on a parcel of the house block and one on the cell lot. Returns
// the town and the two buildings' handles' bits.
fn town(build: bool) -> (SimCore, Option<[u64; 2]>) {
    let mut core = grid_town();
    let mut handles = None;
    if build {
        let cell = house_on_lot(&mut core, LOT_AT.0, LOT_AT.1);
        let cell = core.allocator.building_handles.handle(cell).to_bits();
        let parcel = place_at(&mut core, HOUSE, (-100.0, -100.0), 0).expect("a parcel house");
        let parcel = core.allocator.building_handles.handle(parcel).to_bits();
        handles = Some([parcel, cell]);
    } else {
        let residential = profile(&core, ZoneType::Residential);
        (core.zoning)
            .place_or_rezone_default_parcel_at(LOT_AT.0, LOT_AT.1, residential, &core.region_graph)
            .expect("a lot");
    }
    core.adopt_pending_cell_lots();
    run_days(&mut core, SETTLE_DAYS);
    (core, handles)
}

fn index_of(core: &SimCore, bits: u64) -> Option<usize> {
    (core.allocator.building_handles)
        .resolve(crate::simulation::core::handles::Handle::from_bits(bits))
}

// The registry of `core` less the asset `left_out`, or with its lot one cell deeper.
fn changed_pack(
    core: &SimCore,
    asset: &str,
    deeper: bool,
) -> Vec<(String, crate::assets::AssetManifest, String)> {
    let registry = &core.allocator.registry;
    let mut ids: Vec<&str> = registry.qualified_ids().collect();
    ids.sort_unstable();
    ids.into_iter()
        .filter(|&id| deeper || id != asset)
        .map(|id| {
            let entry = registry.get(id).unwrap();
            let mut manifest = entry.manifest.clone();
            if id == asset {
                manifest.building.as_mut().unwrap().lot_depth_cells += 1;
            }
            (entry.pack_id.clone(), manifest, entry.asset_dir.clone())
        })
        .collect()
}

// Saves `core` and loads it into a fresh world of its size with `pack` registered.
fn reload_with(
    core: &mut SimCore,
    pack: Vec<(String, crate::assets::AssetManifest, String)>,
    name: &str,
) -> Result<SimCore, String> {
    let path = temp(name);
    super::save_cases::save(core, &path);
    let mut loaded = SimCore::new(WorldConfig::new(
        core.config.width_m,
        core.config.height_m,
        40.0,
        10.0,
    ));
    loaded.replace_asset_registry(pack);
    let result = loaded.load_game_internal(path.to_str().unwrap());
    std::fs::remove_file(path).unwrap();
    result.map(|_| {
        // the loaded game runs at the saved game's speed, as round S1's comparisons set it
        loaded.time.speed_multiplier = core.time.speed_multiplier;
        loaded.adopt_pending_cell_lots();
        loaded
    })
}

// Removes the two houses of a built town by `cause`, and does to the town without them what
// the cause does to the land: the same paint erased and the same lot rezoned, the same load.
fn apply(
    mut core: SimCore,
    cause: Cause,
    handles: Option<[u64; 2]>,
    land: &[crate::simulation::parcels::types::Point],
) -> SimCore {
    match cause {
        Cause::Demolition => {
            if let Some(handles) = handles {
                for bits in handles {
                    let index = index_of(&core, bits).unwrap();
                    assert!(core.bulldoze_building(index));
                }
            }
            core.adopt_pending_cell_lots();
        }
        Cause::Clearance => {
            if let Some(handles) = handles {
                // the hour's plan names both as clearances; the removal window serves them
                let mut plan = DemandBuildingActionPlan::default();
                for bits in handles {
                    let index = index_of(&core, bits).unwrap();
                    assert!(!core.allocator.buildings[index].is_under_construction());
                    core.allocator.mark_building_deserted(index);
                    let key = demand_building_action_key(&core.allocator.buildings[index]);
                    plan.residential.despawns.push(key);
                }
                let slot = core.time.absolute_slot();
                core.queue_hour_clearances(&plan, slot);
                core.serve_building_removal_queue(usize::MAX, &mut ());
            }
            core.adopt_pending_cell_lots();
        }
        Cause::Expired => {
            // the parcel house's frontage zoned residential medium by a line step (round F2: one
            // cut, so the parcels stay; the low house is not legal there); the cell house's lot
            // rezoned for shops, as the parcel tool's rezone does
            assert!(rezone_land(&mut core, land, LineValue::Land(LandUse::ResidentialMedium)) > 0);
            let commercial = profile(&core, ZoneType::Commercial);
            (core.zoning)
                .place_or_rezone_default_parcel_at(
                    LOT_AT.0,
                    LOT_AT.1,
                    commercial,
                    &core.region_graph,
                )
                .expect("the lot rezoned");
            if let Some(handles) = handles {
                // its daily phase starts the grace; the building and its parcel stand meanwhile
                run_days(&mut core, 1);
                for bits in handles {
                    let index = index_of(&core, bits).expect("standing in its grace");
                    let b = &core.allocator.buildings[index];
                    assert!(b.pending_redevelopment, "{}: in grace", b.parcel_id);
                    if let LandKind::Built(id) = b.parcel_id.kind() {
                        assert!(core.parcels.built().get(id).is_some(), "its parcel stays");
                    }
                }
                run_days(&mut core, GRACE_RUN_DAYS - 1);
            } else {
                run_days(&mut core, GRACE_RUN_DAYS);
            }
        }
        Cause::MissingAsset => {
            let pack = changed_pack(&core, HOUSE, false);
            let pack_cell = (pack.iter()).filter(|(_, m, _)| !m.asset_id.ends_with("house_1_left"));
            let pack: Vec<_> = pack_cell.cloned().collect();
            let mut loaded = reload_with(&mut core, pack, "missing").expect("the load succeeds");
            if handles.is_some() {
                let broken = (loaded.allocator.buildings.iter())
                    .filter(|b| b.broken)
                    .count();
                assert_eq!(broken, 2, "both houses load broken");
            }
            run_days(&mut loaded, 1);
            return loaded;
        }
    }
    core
}

/// Bars G3-2 and G3-3: a house on a parcel and a house on a zoning lot beside it, removed by
/// each cause through the game's entry (the bulldoze tool; the hour's clearances served in the
/// removal window; a repaint and the day's cleanup after the grace; a load with the asset gone
/// and the day's cleanup), leave the town as the same town where they never stood, with the same
/// edits to its land: round G1b's comparison (the semantic fingerprint but the clock, record and
/// treasury, the 512 m building index, the entrances, the sites, the built parcels, taken land,
/// every painted block's free parcels) and the yards and supply's owner slots of free land; no
/// parking place or dock names either building; the built parcel released and its block's free
/// parcels cut again, its release count one more.
#[test]
fn every_removal_leaves_nothing_behind_on_a_parcel_and_on_a_lot() {
    for cause in [
        Cause::Demolition,
        Cause::Clearance,
        Cause::Expired,
        Cause::MissingAsset,
    ] {
        let (built, handles) = town(true);
        let parcel = index_of(&built, handles.unwrap()[0]).unwrap();
        let id = built_id(&built, parcel);
        let polygon = built.parcels.built().get(id).unwrap().polygon.clone();
        let releases: u32 = built.parcels.built().release_counts().map(|(_, n)| n).sum();
        let (control, _) = town(false);
        // a day on, so supply's owner slots of free land are synced at a planning preparation
        let mut built = apply(built, cause, handles, &polygon);
        let mut control = apply(control, cause, None, &polygon);
        run_days(&mut built, 1);
        run_days(&mut control, 1);
        for bits in handles.unwrap() {
            assert_eq!(
                index_of(&built, bits),
                None,
                "{cause:?}: the building is gone"
            );
            assert_eq!(built.parking.building_place_count(bits), 0, "{cause:?}");
            assert!(!built.parking.dock_buildings().contains(&bits), "{cause:?}");
        }
        assert!(
            built.parcels.built().get(id).is_none(),
            "{cause:?}: released"
        );
        assert!(!built.allocator.parcel_buildings.contains_key(&id));
        let after: u32 = built.parcels.built().release_counts().map(|(_, n)| n).sum();
        assert_eq!(after, releases + 1, "{cause:?}: one release counted");
        // the land is free: a free parcel of the house block covers the parcel's land again
        assert!(free_over(&built, &polygon), "{cause:?}: its land is free");
        // the lot is free
        let lot = built.zoning.parcel_at(Vector2::new(LOT_AT.0, LOT_AT.1));
        assert!(
            lot.is_some_and(|lot| lot.occupied_building().is_none()),
            "{cause:?}: the lot is free"
        );
        assert_same_parts(
            &left_behind_g3(&mut built),
            &left_behind_g3(&mut control),
            &format!("{cause:?}: nothing left behind"),
        );
        eprintln!("PARCEL_LIFE removal {cause:?}: nothing left behind");
    }
}

// ---------------------------------------------------------------------------------------------
// The mixed town: cells and paint (round G2's), grown.

// The starter town's cells with the land along its west street zoned again with the parcel
// system's houses (round G2's mixed town; round F2: the block gesture's lines on the large land
// the paint's brush strips lay in, which the paint's majority cut whole for houses), grown `days`
// days.
fn mixed_town(days: u32) -> GrowthScenario {
    let mut town = GrowthScenario::starter_town_on_cells();
    for x in [-235.0, -165.0] {
        for z in [-100.0, 100.0] {
            fill(&mut town.core, LineValue::Land(LandUse::ResidentialLow), x, z);
        }
    }
    run_hours(&mut town, 24 * days, |_| {}, |_, _| {});
    town.core.adopt_pending_cell_lots();
    town
}

// The standing complete residential buildings on parcels and on zoning lots, by index.
fn homes(core: &SimCore) -> (Vec<usize>, Vec<usize>) {
    let of = |parcel: bool| -> Vec<usize> {
        (0..core.allocator.buildings.len())
            .filter(|&i| {
                let b = &core.allocator.buildings[i];
                b.zone_type == ZoneType::Residential
                    && !b.is_under_construction()
                    && !b.broken
                    && !b.pending_redevelopment
                    && match b.parcel_id.kind() {
                        LandKind::Built(_) => parcel,
                        LandKind::Zoning(_) => !parcel,
                        _ => false,
                    }
            })
            .collect()
    };
    (of(true), of(false))
}

// Paints the cells under `at` with `zone` (`None` erases), with the cell tool's brush.
fn paint_cells(core: &mut SimCore, at: Vector2, zone: Option<ZoneType>) {
    use crate::simulation::zoning::cells::CellSelectionShape;
    let profile = zone.map_or(0, |zone| profile(core, zone));
    // a lot's centre is a cell corner: the four cells round it
    let shape = CellSelectionShape::Brush { radius_m: 7.5 };
    let path = [DVec2::new(f64::from(at.x), f64::from(at.y))];
    let preview = core.preview_cell_selection_internal(shape, &path);
    assert!(
        core.apply_cell_selection_internal(&preview, profile),
        "cells at {at:?} repainted"
    );
}

// The handle bits of building `index`.
fn bits(core: &SimCore, index: usize) -> u64 {
    core.allocator.building_handles.handle(index).to_bits()
}

/// Bar G3-2, a repaint under a building (section 2; the inventory's grace rows): on the mixed
/// town, the paint under five houses on parcels is erased, kept empty, made park, painted for
/// shops, and erased and painted for houses again; the cells under two houses on lots are erased,
/// and erased and painted for houses again. At each building's next daily phase all seven are in
/// today's grace of three days, their built parcels and lots kept; the two repainted for houses
/// leave it at the phase after; the other five are cleared by the day's cleanup when the grace
/// runs out, on the same day for a parcel and a lot, and only then is a parcel released.
#[test]
fn a_repaint_under_a_building_starts_the_grace_of_a_lot() {
    let mut town = mixed_town(3);
    let core = &mut town.core;
    let (parcels, lots) = homes(core);
    assert!(
        parcels.len() >= 5 && lots.len() >= 2,
        "{parcels:?} {lots:?}"
    );
    // round F2: each house's frontage zoned again by a line step (parks are dropped: industry
    // takes the park's place)
    let paints = [
        LineValue::Erase,
        LineValue::KeepEmpty,
        LineValue::Land(LandUse::IndustrialLow),
        LineValue::Land(LandUse::CommercialLow),
        LineValue::Erase,
    ];
    let parcel_handles: Vec<u64> = parcels[..5].iter().map(|&i| bits(core, i)).collect();
    let ids: Vec<u64> = parcels[..5].iter().map(|&i| built_id(core, i)).collect();
    let lot_handles: Vec<u64> = lots[..2].iter().map(|&i| bits(core, i)).collect();
    let centres: Vec<Vector2> = (parcels[..5].iter().chain(&lots[..2]))
        .map(|&i| centre_of(core, i))
        .collect();
    for (k, &value) in paints.iter().enumerate() {
        assert!(rezone_built(core, ids[k], value) > 0, "house {k} fronts on a street");
    }
    for k in 0..2 {
        paint_cells(core, centres[5 + k], None);
    }
    let state = |core: &SimCore, bits: u64| {
        index_of(core, bits).map(|i| {
            let b = &core.allocator.buildings[i];
            (b.pending_redevelopment, b.rezone_grace_days_remaining)
        })
    };
    run_days(core, 1);
    for &h in parcel_handles.iter().chain(&lot_handles) {
        assert_eq!(
            state(core, h),
            Some((true, 3)),
            "in grace after its daily phase"
        );
    }
    for &id in &ids {
        assert!(
            core.parcels.built().get(id).is_some(),
            "its parcel kept in grace"
        );
    }
    // painted for houses again: the grace ends at the next daily phase
    rezone_built(core, ids[4], LineValue::Land(LandUse::ResidentialLow));
    paint_cells(core, centres[6], Some(ZoneType::Residential));
    run_days(core, 1);
    for &h in parcel_handles[..4].iter().chain(&lot_handles[..1]) {
        assert_eq!(state(core, h), Some((true, 2)), "a day of grace gone");
    }
    for h in [parcel_handles[4], lot_handles[1]] {
        assert_eq!(state(core, h), Some((false, 0)), "compatible again");
    }
    // one more phase leaves one day; the next clears them, a parcel and a lot alike
    run_days(core, 1);
    for &h in parcel_handles[..4].iter().chain(&lot_handles[..1]) {
        assert_eq!(state(core, h), Some((true, 1)), "the grace's last day");
    }
    run_days(core, 1);
    for &h in parcel_handles[..4].iter().chain(&lot_handles[..1]) {
        assert_eq!(state(core, h), None, "cleared when the grace ran out");
    }
    for (k, &id) in ids.iter().enumerate() {
        assert_eq!(
            core.parcels.built().get(id).is_some(),
            k == 4,
            "parcel {k}: released only with its building"
        );
    }
    for h in [parcel_handles[4], lot_handles[1]] {
        assert_eq!(state(core, h), Some((false, 0)), "kept");
    }
}

/// Bar G3-1 and step 1 (`BUILD-08`): the mixed town grown and saved, loaded with the pack lacking
/// its most built house, and with that house's lot one cell deeper: the load succeeds; those
/// houses, on parcels and on lots, load broken, every other building as the unchanged pack loads
/// it; the day's cleanup (the day's slots run) clears them, their parcels released and lots
/// freed, their land free again.
#[test]
fn a_pack_changed_under_a_saved_city_takes_its_buildings_through_the_missing_asset_path() {
    pack_change(false);
}

/// Bar G3-1, the rest: as above with the game's frames, two loads of each changed pack run four
/// days side by side, equal hour by hour (round G2's hour hash), and the land of the cleared
/// parcels built again. About ten minutes in the test profile.
#[test]
#[ignore = "four days of the mixed town, twice per pack; run by hand"]
fn a_pack_changed_under_a_saved_city_continues_alike_and_grows_again() {
    pack_change(true);
}

fn pack_change(frames: bool) {
    let mut town = mixed_town(3);
    let core = &mut town.core;
    // the house standing most on both kinds of land
    let mut count: std::collections::BTreeMap<&str, (usize, usize)> = Default::default();
    for b in &core.allocator.buildings {
        let entry = count.entry(b.asset_id.as_str()).or_default();
        match b.parcel_id.kind() {
            LandKind::Built(_) => entry.0 += 1,
            LandKind::Zoning(_) => entry.1 += 1,
            _ => {}
        }
    }
    let asset = (count.iter())
        .filter(|(_, (p, l))| *p > 0 && *l > 0)
        .max_by_key(|(_, (p, l))| p.min(l))
        .map(|(asset, _)| asset.to_string())
        .expect("a house on both kinds of land");
    eprintln!(
        "PARCEL_LIFE pack change: {asset} {:?}",
        count[asset.as_str()]
    );
    let unchanged = reload_with(core, changed_pack(core, "", false), "unchanged").unwrap();
    // what a building is, but its brokenness
    let kept = |core: &SimCore| -> Vec<(u64, String, [u32; 3], u32, u64)> {
        (core.allocator.buildings.iter())
            .map(|b| {
                (
                    b.parcel_id.raw(),
                    b.asset_id.clone(),
                    [b.center_x, b.center_y, b.facing_dir.x].map(f32::to_bits),
                    b.build_generation,
                    b.applicant_seed,
                )
            })
            .collect()
    };
    for deeper in [false, true] {
        let pack = changed_pack(core, &asset, deeper);
        let mut loaded = reload_with(core, pack.clone(), "changed").expect("the load succeeds");
        // a house on a generated plot whose asset is gone has no layout to stand by (round
        // P13c): it loads broken on its saved rectangle with its saved lot as the need, so its
        // pose is not the running game's; the day's cleanup clears it as before
        let unposed = |mut rows: Vec<(u64, String, [u32; 3], u32, u64)>| {
            for row in &mut rows {
                let built = matches!(LandId::from_raw(row.0).kind(), LandKind::Built(_));
                if !deeper && built && row.1 == asset {
                    row.2 = [0; 3];
                }
            }
            rows
        };
        assert_eq!(
            unposed(kept(&loaded)),
            unposed(kept(&unchanged)),
            "deeper {deeper}: as saved"
        );
        let gone: Vec<(u64, LandId)> = (0..loaded.allocator.buildings.len())
            .filter(|&i| loaded.allocator.buildings[i].asset_id == asset)
            .map(|i| (bits(&loaded, i), loaded.allocator.buildings[i].parcel_id))
            .collect();
        for b in &loaded.allocator.buildings {
            assert_eq!(b.broken, b.asset_id == asset, "deeper {deeper}: broken");
        }
        let polygons: Vec<_> = (gone.iter())
            .filter_map(|(_, land)| match land.kind() {
                LandKind::Built(id) => {
                    Some(loaded.parcels.built().get(id).unwrap().polygon.clone())
                }
                _ => None,
            })
            .collect();
        assert!(!polygons.is_empty());
        let cleared = |loaded: &SimCore| {
            for &(h, land) in &gone {
                assert_eq!(index_of(loaded, h), None, "cleared by the day's cleanup");
                match land.kind() {
                    LandKind::Built(id) => {
                        assert!(loaded.parcels.built().get(id).is_none(), "released");
                        assert!(!loaded.allocator.parcel_buildings.contains_key(&id));
                    }
                    LandKind::Zoning(lot) => assert!(
                        (loaded.zoning.parcels.get(lot))
                            .is_none_or(|lot| lot.occupied_building().is_none()),
                        "its lot is free"
                    ),
                    _ => {}
                }
            }
            for polygon in &polygons {
                // built again by a cell lot's house counts too: the mixed town's cells lie
                // under the west street's zoned land (round U3's Block clicks zone its street
                // sides, where they zoned the whole large blocks, so the day grows otherwise)
                assert!(
                    free_over(loaded, polygon)
                        || regrown(loaded, polygon)
                        || lot_regrown(loaded, polygon)
                );
            }
        };
        if !frames {
            // a day, and the hour's removal window after the last daily phase
            let slot = loaded.time.absolute_slot();
            loaded.run_slots_through_for_test(slot + SLOTS_PER_DAY + SLOTS_PER_HOUR);
            loaded.adopt_pending_cell_lots();
            cleared(&loaded);
            eprintln!(
                "PARCEL_LIFE pack change deeper {deeper}: {} broken at the load ({} on parcels), cleared in a day",
                gone.len(),
                polygons.len()
            );
            continue;
        }
        // the day's cleanup, then three more days: hour by hour the two loads alike
        let mut again = reload_with(core, pack, "changed-again").unwrap();
        let mut hours = 0;
        let hour_of = |core: &SimCore| core.time.absolute_slot() / SLOTS_PER_HOUR;
        let end = loaded.time.absolute_slot() + 4 * SLOTS_PER_DAY;
        let mut hour = hour_of(&loaded);
        while loaded.time.absolute_slot() < end {
            loaded.step_frame(FRAME_DT_S);
            again.step_frame(FRAME_DT_S);
            if hour_of(&loaded) != hour {
                hour = hour_of(&loaded);
                hours += 1;
                loaded.adopt_pending_cell_lots();
                again.adopt_pending_cell_lots();
                assert_eq!(
                    hour_hash(&loaded),
                    hour_hash(&again),
                    "deeper {deeper}: hour {hours}"
                );
                if hours == 25 {
                    cleared(&loaded);
                }
            }
        }
        let regrown_count = polygons.iter().filter(|p| regrown(&loaded, p)).count();
        eprintln!(
            "PARCEL_LIFE pack change deeper {deeper}: {} broken at the load ({} on parcels), {hours} hours alike, {regrown_count} parcels' land built again",
            gone.len(),
            polygons.len()
        );
        assert!(regrown_count > 0, "deeper {deeper}: the land grows again");
    }
}

// Whether a building on a built parcel stands on land overlapping the world polygon `land`.
fn regrown(core: &SimCore, land: &[crate::simulation::parcels::types::Point]) -> bool {
    core.parcels.built().iter().any(|(id, record)| {
        core.allocator.parcel_buildings.contains_key(&id) && polygons_overlap(&record.polygon, land)
    })
}

// Whether a standing building on a zoning lot stands on the world polygon `land`
// (millimetres): the lot's corners overlap it.
fn lot_regrown(core: &SimCore, land: &[crate::simulation::parcels::types::Point]) -> bool {
    (core.allocator.buildings.iter()).any(|b| {
        let LandKind::Zoning(lot) = b.parcel_id.kind() else {
            return false;
        };
        (core.zoning.parcels.get(lot)).is_some_and(|lot| {
            let corners: Vec<_> = (lot.corners().iter())
                .map(|c| [(c.x * 1000.0).round() as i64, (c.y * 1000.0).round() as i64])
                .collect();
            !b.broken && polygons_overlap(&corners, land)
        })
    })
}

/// Bar G3-2, a level change (the inventory's level rows; a level means wealth): a house on a
/// parcel and a house on a lot of the mixed town each changed a level through the level-change
/// queue, served at its slot: in place, on the same land with the same generation, pose and
/// seed; the built parcel's record and rectangle and the yard's key unchanged.
#[test]
fn a_level_change_keeps_the_parcel_as_a_lot() {
    use super::balance_cases::{
        queue_fitting_level_change_skipping, register_home_upgrades, step_to_slot,
    };
    let mut town = mixed_town(3);
    let core = &mut town.core;
    register_home_upgrades(core);
    let (parcels, lots) = homes(core);
    let mut changed = Vec::new();
    for pool in [&parcels, &lots] {
        let target = (pool.iter().copied()).find_map(|keep| {
            let skip: Vec<usize> = (0..core.allocator.buildings.len())
                .filter(|&i| i != keep)
                .collect();
            queue_fitting_level_change_skipping(core, Some(ZoneType::Residential), &skip)
        });
        changed.push(bits(core, target.expect("a home whose level change fits")));
    }
    let what = |core: &SimCore, h: u64| {
        let i = index_of(core, h).unwrap();
        let b = &core.allocator.buildings[i];
        let record = match b.parcel_id.kind() {
            LandKind::Built(id) => {
                let r = core.parcels.built().get(id).unwrap();
                format!(
                    "{:?} {:?} {:?}",
                    r,
                    core.parcels.built().site(id),
                    core.allocator.parcel_buildings.get(&id)
                )
            }
            _ => String::new(),
        };
        (
            b.parcel_id,
            b.build_generation,
            b.applicant_seed,
            [b.center_x, b.center_y, b.facing_dir.x, b.facing_dir.y].map(f32::to_bits),
            (b.width_cells, b.depth_cells),
            record,
            // a generated plot's form: drive side, walk and front gap, kept (round P13s)
            b.plot_choice,
        )
    };
    let before: Vec<_> = changed.iter().map(|&h| what(core, h)).collect();
    let levels: Vec<u8> = (changed.iter())
        .map(|&h| core.allocator.buildings[index_of(core, h).unwrap()].level)
        .collect();
    // the queue applies one a level-change slot
    let now = core.time.absolute_slot();
    let mut due = (now + 1..).filter(|&slot| super::super::schedule::level_change_due(slot));
    let second = due.nth(1).unwrap();
    step_to_slot(core, second + 1);
    core.adopt_pending_cell_lots();
    for (k, &h) in changed.iter().enumerate() {
        let i = index_of(core, h).expect("standing");
        assert_ne!(
            core.allocator.buildings[i].level, levels[k],
            "{k}: changed a level"
        );
        // a house on a generated plot keeps its rectangle and plot form and stands at its new
        // layout's pose there, on the new asset's generated site (rebuild path 4, `PARCEL-13`
        // round P13c); every other building keeps its pose
        let mut now = what(core, h);
        let mut was = before[k].clone();
        if let Some(choice) = core.allocator.buildings[i].plot_choice {
            let b = &core.allocator.buildings[i];
            let LandKind::Built(id) = b.parcel_id.kind() else {
                panic!("a generated plot on a built parcel");
            };
            let need = (core.allocator.registry.get(&b.asset_id))
                .and_then(|e| e.plots.as_ref()?.as_ref().ok()?.layout_need(choice))
                .unwrap();
            let pose = (core.parcels.built().site(id).unwrap())
                .pose(&need)
                .to_engine();
            assert_eq!(
                [b.center_x, b.center_y, b.facing_dir.x, b.facing_dir.y].map(f32::to_bits),
                [pose.center_x, pose.center_y, pose.facing_dir[0], pose.facing_dir[1]]
                    .map(f32::to_bits),
                "the new layout's pose"
            );
            core.publish_pending_building_site_changes();
            crate::simulation::buildings::allocator::check_generated_plot(core, i, "level change");
            // its border stands on the plot it keeps (round P13d)
            let b = &core.allocator.buildings[i];
            let key = (b.parcel_id.raw(), b.build_generation);
            assert!(
                core.vegetation_edits.yard_record(key)[0].is_some_and(|r| !r.is_empty()),
                "the level change's hedge"
            );
            super::border_cases::check_borders(core, "level change");
            (now.3, was.3) = ([0; 4], [0; 4]);
        }
        assert_eq!(now, was, "in place, on the same land");
    }
}

/// Bar G3-2, the redevelopment reroll (`RENDER-08`): a house on a parcel and a house on a lot of
/// the mixed town bulldozed; their land built again draws with the next generation: the lot's
/// generation one more, the parcel's block's release count one more, which the next building on
/// that land takes.
#[test]
fn a_parcel_cleared_and_built_again_draws_with_the_next_generation() {
    let mut town = mixed_town(3);
    let core = &mut town.core;
    let (parcels, lots) = homes(core);
    let p = parcels[0];
    let id = built_id(core, p);
    let polygon = core.parcels.built().get(id).unwrap().polygon.clone();
    let generation = core.allocator.buildings[p].build_generation;
    let seed = core.allocator.buildings[p].applicant_seed;
    let lot = lots[0];
    let lot_centre = centre_of(core, lot);
    let lot_generation = core.allocator.buildings[lot].build_generation;
    let lot_land = core.allocator.buildings[lot].parcel_id;
    let lot_handle = bits(core, lot);
    let p_handle = bits(core, p);
    assert!(core.bulldoze_building(index_of(core, p_handle).unwrap()));
    assert!(core.bulldoze_building(index_of(core, lot_handle).unwrap()));
    core.adopt_pending_cell_lots();
    // the lot returns to free paint and is cut again (`ZONE-22`): the land a building grows on
    // there next is a new lot; the parcel's land is the same free key with its block's release
    // count one more
    let old_lot = (lot_land, lot_generation);
    let releases: u32 = core.parcels.built().release_counts().map(|(_, n)| n).sum();
    let mut parcel_after = None;
    let mut lot_after = None;
    let limit = core.time.absolute_slot() + 6 * SLOTS_PER_DAY;
    while (parcel_after.is_none() || lot_after.is_none()) && core.time.absolute_slot() < limit {
        core.step_frame(FRAME_DT_S);
        core.adopt_pending_cell_lots();
        if parcel_after.is_none() {
            parcel_after = (core.allocator.buildings.iter())
                .find(|b| match b.parcel_id.kind() {
                    LandKind::Built(other) => polygons_overlap(
                        &core.parcels.built().get(other).unwrap().polygon,
                        &polygon,
                    ),
                    _ => false,
                })
                .map(|b| (b.applicant_seed, b.build_generation));
        }
        if lot_after.is_none() {
            lot_after = (core.zoning.parcel_at(lot_centre))
                .and_then(|lot| lot.occupied_building())
                .map(|i| {
                    (
                        core.allocator.buildings[i].parcel_id,
                        core.allocator.buildings[i].build_generation,
                    )
                });
        }
    }
    eprintln!(
        "PARCEL_LIFE reroll: parcel (seed, generation) ({seed:#x}, {generation}) -> {parcel_after:?}, \
         lot {old_lot:?} -> {lot_after:?}, releases {releases}"
    );
    let lot_after = lot_after.expect("the lot's land built again");
    assert_ne!(
        lot_after, old_lot,
        "the lot's land drawn again under another land or generation"
    );
    let (_, parcel_after) = parcel_after.expect("the parcel's land built again");
    assert!(
        parcel_after > generation,
        "the next generation on the parcel's land"
    );
}

/// Bar G3-8, the day's cleanup: its parcel part reads the paint once for each building on a
/// parcel whose daily phase or queued removal comes, and nothing for any other building: a day of
/// the mixed town reads it a number of times between its parcel buildings at the day's start and
/// those standing at any time of the day, the cell town of the same streets (no paint) never.
#[test]
fn the_days_cleanup_reads_the_paint_for_parcel_buildings_alone() {
    use crate::simulation::buildings::allocator::PAINT_READS;
    let on_parcels = |core: &SimCore| {
        (core.allocator.buildings.iter())
            .filter(|b| matches!(b.parcel_id.kind(), LandKind::Built(_)))
            .count() as u64
    };
    let mut town = mixed_town(2);
    let core = &mut town.core;
    let at_start = on_parcels(core);
    let next_id = core.parcels.built().next_id();
    PAINT_READS.with(|r| r.set(0));
    run_days(core, 1);
    let reads = PAINT_READS.with(|r| r.get());
    // every built parcel the day added stood at some time of it
    let ever = at_start + (core.parcels.built().next_id() - next_id);
    eprintln!(
        "PARCEL_LIFE cleanup reads: {reads} for {at_start} parcel buildings ({ever} at most)"
    );
    assert!(
        at_start > 0 && reads >= at_start && reads <= 2 * ever,
        "{reads} {at_start} {ever}"
    );
    let mut cells = GrowthScenario::starter_town_on_cells();
    run_hours(&mut cells, 24, |_| {}, |_, _| {});
    PAINT_READS.with(|r| r.set(0));
    run_days(&mut cells.core, 1);
    assert_eq!(
        PAINT_READS.with(|r| r.get()),
        0,
        "no paint read for a cell building"
    );
}

// ---------------------------------------------------------------------------------------------
// The painted town lives (bar G3-4).

const LIVING_DAYS: u32 = 21;

// Round G2's painted town with level-2 homes registered, run `LIVING_DAYS` days while demand
// rises and falls: day 5 the industry street is kept empty (its factories' grace runs out, the
// jobs go), day 7 every third house is bulldozed, day 10 the industry street is painted again.
// After every sixth hour the book's cache is compared with cuts from nothing and both kernel
// checks run; on day 11 the game is saved, loaded and run six hours beside the running game
// (round S1's comparison). Returns the hour hashes and what happened.
fn living_town() -> (Vec<u64>, String) {
    use super::balance_cases::register_home_upgrades;
    use super::parcel_save_cases::{continue_alike, saved_and_loaded};
    use crate::simulation::parcels::book::tests::{check, check_cuts};
    let mut town = GrowthScenario::starter_town();
    register_home_upgrades(&mut town.core);
    let mut hashes = Vec::new();
    let (mut placed, mut removed, mut levels) = (0usize, 0usize, 0usize);
    let mut seen: std::collections::BTreeMap<u64, (String, u8)> = Default::default();
    let industry = |core: &mut SimCore, value: LineValue| {
        for off in [-12.0, 12.0] {
            for (z0, z1) in [(-180.0, -30.0), (30.0, 180.0)] {
                assert!(zone(core, value, (200.0 + off, z0), (200.0 + off, z1)));
            }
        }
    };
    for day in 1..=LIVING_DAYS {
        match day {
            5 => industry(&mut town.core, LineValue::KeepEmpty),
            7 => {
                let core = &mut town.core;
                let houses: Vec<u64> = (0..core.allocator.buildings.len())
                    .filter(|&i| core.allocator.buildings[i].zone_type == ZoneType::Residential)
                    .step_by(3)
                    .map(|i| bits(core, i))
                    .collect();
                for h in houses {
                    let i = index_of(core, h).unwrap();
                    assert!(core.bulldoze_building(i));
                }
            }
            10 => industry(&mut town.core, LineValue::Land(LandUse::IndustrialLow)),
            11 => {
                let mut loaded = saved_and_loaded(&mut town.core, "living");
                continue_alike(&mut town.core, &mut loaded, 6, "living", false);
            }
            _ => {}
        }
        run_hours(
            &mut town,
            24,
            |_| {},
            |core, hour| {
                core.adopt_pending_cell_lots();
                if hour % 6 == 0 {
                    check(core, &format!("day {day} hour {hour}"));
                    check_cuts(&core.parcels);
                }
                // what came, went and changed level since the last hour
                let now: std::collections::BTreeMap<u64, (String, u8)> =
                    (0..core.allocator.buildings.len())
                        .map(|i| {
                            let b = &core.allocator.buildings[i];
                            (bits(core, i), (b.asset_id.clone(), b.level))
                        })
                        .collect();
                placed += now.keys().filter(|k| !seen.contains_key(k)).count();
                removed += seen.keys().filter(|k| !now.contains_key(k)).count();
                levels += (now.iter())
                    .filter(|(k, (_, level))| seen.get(k).is_some_and(|(_, was)| was != level))
                    .count();
                seen = now;
                hashes.push(hour_hash(core));
            },
        );
    }
    let core = &town.core;
    let on_parcels = (core.allocator.buildings.iter())
        .filter(|b| matches!(b.parcel_id.kind(), LandKind::Built(_)))
        .count();
    let summary = format!(
        "{LIVING_DAYS} days: {placed} buildings placed, {removed} removed, {levels} level changes; \
         {} buildings at the end, {on_parcels} on parcels; {:?}",
        core.allocator.buildings.len(),
        GrowthScenario::record_of_core(core)
    );
    (hashes, summary)
}

/// Bar G3-4: the painted town lives for three weeks with demand that rises and falls; with
/// `PARCEL_LIFE_RECORD` set the hour hashes are written there, so runs on one worker and on
/// eight (`RAYON_NUM_THREADS`), and two runs, can be compared. Debug assertions on (test
/// profile); tens of minutes.
#[test]
#[ignore = "three weeks of the painted town; run by hand"]
fn a_painted_town_lives_for_weeks() {
    let (hashes, summary) = living_town();
    eprintln!("PARCEL_LIFE living town: {summary}");
    if let Ok(path) = std::env::var("PARCEL_LIFE_RECORD") {
        let lines: Vec<String> = (hashes.iter().enumerate())
            .map(|(hour, hash)| format!("hour {:03} {hash:016x}", hour + 1))
            .collect();
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }
}

// ---------------------------------------------------------------------------------------------
// Freight gates and walls that meet a road on parcels (the inventory's rows, step 6).

// A 2 x 2 house with a freight gate 6 m wide on its front edge at local x `gate_x` and one
// loading bay in from it (the `ZONE-23` fixture's yard), its walls the part's box `walls`. Of
// high density: a house on residential-low land stands on a generated plot (`PARCEL-13` round
// P13c) and a house on residential-medium land on a row's (round P13r2), so the authored gate is
// proven on residential-high land, which has no recipe.
fn gated_house(name: &str, gate_x: f32) -> String {
    format!(
        r#"
asset_id = "building.residential.{name}"
display_name = "Gated"

[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "high"
lot_width_cells = 2
lot_depth_cells = 2
frontage_forward = [0, 0, -1]
level = 1
household_capacity = 1
flat_size_m2 = 100.0

[[mesh_parts]]
name = "walls"
position = [0, 0, 0]
rotation_degrees = [0, 0, 0]
scale = 1

[[mesh_parts.lods]]
file = "building-type-b.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [-6, 0, -10]
forward = [0, 0, -1]

[[anchors]]
type = "driveway"
name = "truck_gate"
position = [{gate_x}, 0, -10]
forward = [0, 0, 1]
width_m = 6
vehicle_class = "freight"

[[anchors]]
type = "loading_bay"
name = "bay"
position = [{gate_x}, 0, -1.5]
forward = [0, 0, 1]
width_m = 3.5
length_m = 8
vehicle_class = "freight"

[[site_surfaces]]
material = "asphalt"
vertices = [[-10, -10], [10, -10], [10, 10], [-10, 10]]
"#
    )
}

/// The inventory's freight gate and wall rows on parcels (`ZONE-19`, `ZONE-23`, step 6): placed
/// on every free parcel of round G1b's row-house block (round P13c: a house block's houses take
/// generated plots) through the tool's exact placement, a house
/// whose freight gate's kerb cut would reach into a junction is refused for that parcel
/// (`DrivewayAtJunction`), and one whose walls reach over its street is refused
/// (`WallsOnRoad`), by the support solve lots and parcels share; the same house with its gate
/// at the other end, or its walls inside the lot, builds there.
#[test]
fn freight_gates_and_walls_that_meet_a_road_refuse_an_asset_on_a_parcel() {
    use crate::nodes::sim::core::street_scene::{free_parcel_at, place_on_free_parcel};
    let mut core = grid_town();
    // walls in the yard's far corner, clear of the truck's way; and walls over the front edge
    let inside = [[-9.5, 0.0, 6.0], [-7.5, 6.0, 9.5]];
    let over_road = [[-9.5, 0.0, -14.0], [-7.5, 6.0, 9.5]];
    for (name, gate_x, walls) in [
        ("gate_west", -5.0, inside),
        ("gate_east", 5.0, inside),
        ("walls_over", 5.0, over_road),
    ] {
        let mut manifest: crate::assets::AssetManifest =
            toml::from_str(&gated_house(name, gate_x)).unwrap();
        manifest.validate().unwrap();
        manifest.mesh_parts[0].imported_bounds = Some(walls);
        core.allocator
            .registry
            .register("fixture", manifest, String::new());
    }
    // a block north of the grid's middle painted residential high, whose land use keeps
    // authored sites (round P13r2: residential medium, the row houses' block, has the row-house
    // recipe)
    fill(&mut core, LineValue::Land(LandUse::ResidentialHigh), 0.0, 100.0);
    core.adopt_pending_cell_lots();
    let block = crate::simulation::parcels::book::tests::block_at(&core, 0.0, 100.0);
    let keys = core.parcels.free_block(block).unwrap().keys.clone();
    // the tool's point names the parcel it lies in: each parcel's vertex mean (they are convex)
    for (parcel, &key) in (core.parcels.free_parcels(block).to_vec().iter()).zip(&keys) {
        let world = core.parcels.to_world(block, &parcel.polygon).unwrap();
        let n = world.len() as i64;
        let mean = |c: usize| world.iter().map(|p| p[c]).sum::<i64>() / n;
        let at = Vector2::new(mean(0) as f32 / 1000.0, mean(1) as f32 / 1000.0);
        assert_eq!(free_parcel_at(&mut core, at), Some(key));
    }
    let mut outcomes: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
    for &key in &keys {
        for name in ["gate_west", "gate_east", "walls_over"] {
            let asset = format!("fixture:building.residential.{name}");
            let outcome = match place_on_free_parcel(&mut core, &asset, key) {
                Ok(index) => {
                    assert!(core.bulldoze_building(index));
                    core.adopt_pending_cell_lots();
                    "built".to_owned()
                }
                Err(reason) => reason,
            };
            outcomes.entry(name).or_default().push(outcome);
        }
    }
    eprintln!(
        "PARCEL_LIFE gates and walls on {} parcels: {outcomes:?}",
        keys.len()
    );
    let at_junction = |name: &str| {
        (outcomes[name].iter().enumerate())
            .filter(|(_, o)| o.contains("DrivewayAtJunction"))
            .map(|(i, _)| i)
            .collect::<Vec<_>>()
    };
    let (west, east) = (at_junction("gate_west"), at_junction("gate_east"));
    assert!(
        !west.is_empty() || !east.is_empty(),
        "a gate reaches a junction: {outcomes:?}"
    );
    // where one end's gate reaches the junction, the other end's builds
    for &i in &west {
        assert_eq!(outcomes["gate_east"][i], "built", "{outcomes:?}");
    }
    for &i in &east {
        assert_eq!(outcomes["gate_west"][i], "built", "{outcomes:?}");
    }
    assert!(
        outcomes["walls_over"].iter().all(|o| o != "built"),
        "walls over the street never build: {outcomes:?}"
    );
    assert!(
        outcomes["walls_over"]
            .iter()
            .any(|o| o.contains("WallsOnRoad")),
        "{outcomes:?}"
    );
}

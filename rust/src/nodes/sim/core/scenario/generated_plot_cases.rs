// SPDX-License-Identifier: GPL-3.0-or-later

//! Generated plots in the running game (`PARCEL-13` round P13c, `docs/parcels.md` section
//! 21.12): the painted town grows its houses on generated plots, its residents park on the
//! generated places and walk home, and the town runs alike on one worker and on eight, after a
//! save and a load in the middle, and beside a road edit, which moves no standing drive; each
//! street side's houses at its street's line (round P13s, section 21.18).
//!
//! Every bar is proven by properties (each house's checks, runs compared with each other), not
//! by pinned digests of the town's parcels, which the houses' cut in force decides.

use super::parcel_cases::{hour_hash, run_hours};
use super::border_cases::{assert_hedges_equal, check_borders};
use super::parcel_save_cases::{continue_alike, saved_and_loaded};
use super::*;
use crate::simulation::buildings::allocator::{LandKind, check_generated_plot, street_line_of};
use crate::simulation::economy::definitions::{stand_on_test_economy, test_economy};
use crate::simulation::parcels::plot::{Recipe, Walk};
use std::collections::BTreeMap;
use std::collections::BTreeSet;

// The buildings on generated plots, with bars P13c-1 and P13e2-1 checked on every building: a
// building has a generated site exactly when its land is a built parcel of a land use with a
// recipe and its asset is served by that recipe (`docs/parcels.md` 21.16: residential low the
// houses, commercial low the shops, industrial land the factories, residential medium the row
// houses, round P13r2); none on a cell lot, an explicit site or another land use. The houses,
// the shops, the factories, then the row houses.
pub(super) fn generated(core: &SimCore) -> [Vec<usize>; 4] {
    let mut found = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for (index, b) in core.allocator.buildings.iter().enumerate() {
        let land_use = match b.parcel_id.kind() {
            LandKind::Built(id) => core.parcels.built().get(id).map(|r| r.land_use),
            _ => None,
        };
        let recipe = (core.allocator.registry.get(&b.asset_id))
            .and_then(|entry| Some(entry.plots.as_ref()?.as_ref().ok()?.recipe()));
        let want = recipe.is_some() && land_use.and_then(Recipe::of_land_use) == recipe;
        let site = core.allocator.site_of(index).expect("a registered asset");
        assert_eq!(site.is_generated(), want, "{} on {land_use:?}", b.asset_id);
        assert_eq!(
            b.plot_choice.is_some(),
            want,
            "{} on {land_use:?}",
            b.asset_id
        );
        match recipe.filter(|_| want) {
            Some(Recipe::House) => found[0].push(index),
            Some(Recipe::Shop) => found[1].push(index),
            Some(Recipe::Industry) => found[2].push(index),
            Some(Recipe::Row) => found[3].push(index),
            None => {}
        }
    }
    found
}

// The houses on generated plots (`generated`).
fn generated_houses(core: &SimCore) -> Vec<usize> {
    let [houses, ..] = generated(core);
    houses
}

// The cars parked on the places of the buildings `houses`, read from the parking system's own
// rows (its saved form: each place's source and occupant).
pub(super) fn parked_on(core: &SimCore, houses: &[usize]) -> usize {
    let handles: BTreeSet<u64> = (houses.iter())
        .map(|&i| core.allocator.building_handles.handle(i).to_bits())
        .collect();
    let json = core.parking.save_json(|source| source).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&json).unwrap();
    let none =
        crate::simulation::core::handles::Handle::<crate::simulation::parking::Vehicle>::NONE
            .to_bits();
    (saved["places"].as_array().unwrap().iter())
        .filter(|place| {
            place["source"]["Building"]["building"]
                .as_u64()
                .is_some_and(|b| handles.contains(&b))
                && place["occupant"].as_u64() != Some(none)
        })
        .count()
}

// Every house on a generated plot with its built id, plot form's byte (drive side, walk and front
// gap, round P13s) and pose's bits.
fn drives(core: &SimCore) -> Vec<(u64, u8, [u32; 4])> {
    (core.allocator.buildings.iter())
        .filter_map(|b| match (b.parcel_id.kind(), b.plot_choice) {
            (LandKind::Built(id), Some(side)) => Some((
                id,
                side.byte(),
                [b.center_x, b.center_y, b.facing_dir.x, b.facing_dir.y].map(f32::to_bits),
            )),
            _ => None,
        })
        .collect()
}

/// Bar P13s-1 on every house on a generated plot (round P13s): its front gap at least 6 m; on
/// the town's level ground its form the ladder's first rung, its own walk at its street side's
/// line limited by its parcel's depth's room; and one street side, one gap, for every house
/// whose depth holds the line. Houses whose side's key `moved` names (a road edit gave their
/// side a new key) keep their own gap and are left out. Returns the houses at each front gap,
/// 6, 8, 10 and 12 m, and the street sides.
pub(super) fn check_street_lines(core: &SimCore, moved: &BTreeSet<u64>) -> ([usize; 4], usize) {
    let mut gaps = [0; 4];
    let mut sides: BTreeMap<u64, BTreeSet<u8>> = BTreeMap::new();
    for index in generated_houses(core) {
        let b = &core.allocator.buildings[index];
        let form = (b.plot_choice).and_then(|c| c.form()).expect("a plot form");
        assert!(form.gap_mm() >= 6_000, "{}: under 6 m", b.asset_id);
        gaps[usize::from(form.step())] += 1;
        let (key, line, top) = street_line_of(core, index).expect("a street side");
        if moved.contains(&key) {
            continue;
        }
        assert_eq!(
            (form.walk(), form.step()),
            (Walk::Own, line.min(top)),
            "{} at {:?}: the first rung on level ground",
            b.asset_id,
            (b.center_x, b.center_y)
        );
        if top >= line {
            sides.entry(key).or_default().insert(form.step());
        }
    }
    for (key, steps) in &sides {
        assert_eq!(steps.len(), 1, "street side {key:#x}: one line, {steps:?}");
    }
    (gaps, sides.len())
}

// Every house on a generated plot's street side key, by built id.
fn side_keys(core: &SimCore) -> BTreeMap<u64, u64> {
    (generated_houses(core).into_iter())
        .filter_map(|i| match core.allocator.buildings[i].parcel_id.kind() {
            LandKind::Built(id) => Some((id, street_line_of(core, i)?.0)),
            _ => None,
        })
        .collect()
}

// What one run of the painted town gives: its hour hashes, the most cars parked at once on
// generated places at an hour's end, and the generated houses at the end.
struct Run {
    hashes: Vec<u64>,
    // every yard hedge record and hedge module standing at the end (round P13d)
    hedges: String,
    parked: usize,
    houses: usize,
    places: usize,
}

// The painted town grown `hours` hours, a save and a load at `save_at` hours run on beside the
// game that never stopped (`continue_alike`: hour by hour the same city and book, the same save
// bytes at the end), the checks of every generated house at the end.
fn run(hours: u32, save_at: u32) -> Run {
    let mut town = GrowthScenario::starter_town();
    let mut hashes = Vec::new();
    let mut parked = 0;
    let mut houses = Vec::new();
    run_hours(
        &mut town,
        save_at,
        |_| {},
        |core, _| {
            core.adopt_book_and_seal_take();
            hashes.push(hour_hash(core));
            houses = generated_houses(core);
            parked = parked.max(parked_on(core, &houses));
        },
    );
    let mut loaded = saved_and_loaded(&mut town.core, "p13c");
    assert_eq!(
        drives(&town.core),
        drives(&loaded),
        "the drives after a load"
    );
    continue_alike(&mut town.core, &mut loaded, hours - save_at, "p13c", true);
    // the hedges on the borders of the houses on generated plots (round P13d): the same in the
    // loaded game run on as in the running one, and each border whole
    for core in [&mut town.core, &mut loaded] {
        core.adopt_book_and_seal_take();
        core.publish_pending_building_site_changes();
    }
    assert_hedges_equal(&town.core, &loaded, "p13d town");
    let (openings, _) = check_borders(&town.core, "p13d town");
    assert!(openings > 0, "the houses' street rows open at their paving");
    let hedges = format!("{:?}", super::border_cases::hedges(&town.core));
    let core = &mut town.core;
    hashes.push(hour_hash(core));
    let houses = generated_houses(core);
    parked = parked.max(parked_on(core, &houses));
    core.publish_pending_building_site_changes();
    let mut places = 0;
    for &index in &houses {
        places += check_generated_plot(core, index, &core.allocator.buildings[index].asset_id);
    }
    let (gaps, sides) = check_street_lines(core, &BTreeSet::new());
    eprintln!("P13S town: houses at 6, 8, 10 and 12 m {gaps:?} on {sides} street sides");
    Run {
        hashes,
        hedges,
        parked,
        houses: houses.len(),
        places,
    }
}

// `op` on `threads` workers, which stand on the calling thread's economy catalog.
pub(super) fn in_pool<T: Send>(threads: usize, op: impl FnOnce() -> T + Send) -> T {
    let economy = test_economy();
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .start_handler(move |_| stand_on_test_economy(economy))
        .build()
        .unwrap()
        .install(op)
}

/// Bars P13c-1, P13c-3 and P13c-4: the painted town grows its houses on generated plots (only
/// they have one); after a populated day and a half every house's places are proven and
/// published, none rejected, its entrance valid and its ways inside its lot; residents' cars
/// stand on generated places; a save and a load in the middle continue as the running game with
/// the same bytes saved, the drive sides kept; and the whole runs alike on one worker and on
/// eight.
#[test]
fn a_painted_town_grows_its_houses_on_generated_plots_and_lives_in_them() {
    let one = in_pool(1, || run(36, 18));
    let eight = in_pool(8, || run(36, 18));
    eprintln!(
        "P13C town: houses on generated plots {}, places {}, most cars parked on them at an hour {}",
        one.houses, one.places, one.parked
    );
    assert!(one.houses > 0, "houses on generated plots");
    assert!(one.parked > 0, "residents park on generated places");
    assert_eq!(one.hashes, eight.hashes, "1 and 8 workers");
    assert!(one.hedges == eight.hedges, "the hedges on 1 and 8 workers");
    assert_eq!(
        (one.houses, one.places, one.parked),
        (eight.houses, eight.places, eight.parked)
    );
}

/// Bar P13c-4: a road edit beside standing generated plots moves no standing drive (R1: only the
/// attachment follows the road): a street cut west from the west cross street through the
/// houses' land, and every house on a generated plot that still stands keeps its drive side and
/// pose to the bit, its checks held.
#[test]
fn a_road_edit_beside_generated_plots_moves_no_standing_drive() {
    let mut town = GrowthScenario::starter_town();
    run_hours(
        &mut town,
        24,
        |_| {},
        |core, _| {
            core.adopt_book_and_seal_take();
        },
    );
    let before = drives(&town.core);
    assert!(!before.is_empty(), "houses on generated plots");
    let sides_before = side_keys(&town.core);
    town.core.publish_pending_building_site_changes();
    for index in generated_houses(&town.core) {
        check_generated_plot(&town.core, index, "before the road edit");
    }
    commit_road(&mut town.core, (-200.0, -100.0), (-320.0, -100.0));
    let core = &mut town.core;
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.publish_parking_sites();
    let mut after = drives(core);
    let standing: BTreeSet<u64> = after.iter().map(|d| d.0).collect();
    let mut kept: Vec<_> = before
        .iter()
        .filter(|d| standing.contains(&d.0))
        .cloned()
        .collect();
    // by built id: a removal moves the last building (since round P13g2 a factory with a plot
    // choice) into the removed one's index
    kept.sort_unstable();
    after.sort_unstable();
    assert_eq!(kept, after, "standing drives and poses");
    eprintln!(
        "P13C road edit: generated plots {} before, {} standing after",
        before.len(),
        after.len()
    );
    // A house whose Driveway the edit put in the new junction's mouth keeps its drive (R1: a
    // standing plot is not flipped) and its places are refused by the lot proof with the
    // junction's reason (`PARCEL-47`: every Driveway of a generated site obeys the junction
    // rule; `KERB_CUT_IN_JUNCTION`): it parks at the kerb.
    let mut in_mouth = 0;
    for index in generated_houses(core) {
        if drive_in_a_junction_mouth(core, index) {
            in_mouth += 1;
            let issues = core.parking_rejections(index);
            let kerb = crate::simulation::parking::KERB_CUT_IN_JUNCTION;
            assert!(issues.iter().any(|i| i.contains(kerb)), "{issues:?}");
            continue;
        }
        check_generated_plot(core, index, "after the road edit");
    }
    eprintln!("P13C road edit: drives in the new junction's mouth {in_mouth}");
    // the street's lines (round P13s): every standing house keeps its gap and walk (above);
    // where the edit left its side's key, the key still picks its gap; a side whose key the
    // edit changed keeps the gaps its houses stand at, and a house built after takes the new
    // key's line
    let moved: BTreeSet<u64> = (side_keys(core).into_iter())
        .filter(|(id, key)| sides_before.get(id) != Some(key))
        .map(|(_, key)| key)
        .collect();
    let (gaps, sides) = check_street_lines(core, &moved);
    let renamed = moved.len();
    eprintln!("P13S road edit: gaps {gaps:?} on {sides} sides, {renamed} sides with a new key");
    // the taken houses' hedges went, the standing ones' borders whole (round P13d)
    check_borders(core, "after the road edit");
}

// Whether building `index`'s Driveway's kerb cut reaches into a junction mouth of its road.
fn drive_in_a_junction_mouth(core: &SimCore, index: usize) -> bool {
    let b = &core.allocator.buildings[index];
    let site = core.allocator.site_of(index).unwrap();
    let edge = core.region_graph.edge(b.edge_idx);
    let (bx, bz) = crate::simulation::buildings::allocator::building_local_xz_basis(
        b.facing_dir,
        site.asset.manifest.building_frontage_forward(),
    );
    (site.anchors.iter())
        .filter(|a| a.anchor_type == crate::assets::AnchorType::Driveway)
        .any(|a| {
            let pos = Vector2::new(b.center_x, b.center_y) + bx * a.position[0] + bz * a.position[2];
            let station =
                crate::simulation::buildings::allocator::BuildingAllocator::project_point_to_polyline_s(
                    &edge.physical_geometry,
                    pos,
                );
            !crate::simulation::parking::kerb_cut_clear_of_junctions(
                edge,
                station,
                a.width_m.unwrap_or(3.0),
            )
        })
}

// The products a generated site feeds, by building: its plot choice, pose, site client,
// entrance and walked way.
pub(super) fn plot_products(core: &SimCore, houses: &[usize]) -> Vec<String> {
    (houses.iter())
        .map(|&i| {
            let b = &core.allocator.buildings[i];
            format!(
                "{} {:?} {:?} {:?} {:?} {:?}",
                b.asset_id,
                b.plot_choice,
                [b.center_x, b.center_y, b.facing_dir.x, b.facing_dir.y].map(f32::to_bits),
                core.allocator.building_sites[i],
                core.allocator.entrances[i],
                core.allocator.walk_ways.way(i),
            )
        })
        .collect()
}

/// Rebuild paths 3 and 5 of `docs/parcels.md` section 21.2 (round P13c): an asset reload makes
/// every house's plots again at registration and its site, entrance and way again, equal to the
/// bit (a shop's: `generated_shop_cases.rs`); a removal takes the house with its drive side, and its undo gives it back with it, its
/// checks held. (A level change, path 4: `a_level_change_keeps_the_parcel_as_a_lot`; a load,
/// path 2, and placement, path 1: above.)
#[test]
fn an_asset_reload_and_a_removal_rebuild_a_generated_plot() {
    let mut town = GrowthScenario::starter_town();
    run_hours(
        &mut town,
        24,
        |_| {},
        |core, _| {
            core.adopt_book_and_seal_take();
        },
    );
    let core = &mut town.core;
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    let houses = generated_houses(core);
    assert!(!houses.is_empty());
    let before = plot_products(core, &houses);
    let hedges = super::border_cases::hedges(core).1;
    check_borders(core, "before the reload");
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
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    assert_eq!(generated_houses(core), houses, "the reload");
    assert_eq!(plot_products(core, &houses), before, "the reload");
    // every border laid again on its plot as made now (round P13d), whole; the modules that
    // moved are those whose joints met a neighbour's rows laid in another order
    let again = super::border_cases::hedges(core).1;
    let moved = again.iter().filter(|m| hedges.binary_search(m).is_err()).count();
    eprintln!(
        "P13D reload: hedge modules {} before, {} after, {moved} not where they stood",
        hedges.len(),
        again.len()
    );
    check_borders(core, "the reload");
    let index = houses[0];
    let (asset, side) = {
        let b = &core.allocator.buildings[index];
        (b.asset_id.clone(), b.plot_choice)
    };
    let count = core.allocator.buildings.len();
    assert!(core.bulldoze_building(index));
    core.adopt_book_and_seal_take();
    assert_eq!(core.allocator.buildings.len(), count - 1, "the removal");
    assert!(core.undo_action_internal(), "the undo");
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    let back = (core.allocator.buildings.iter())
        .position(|b| {
            b.asset_id == asset
                && b.plot_choice == side
                && matches!(b.parcel_id.kind(), LandKind::Built(_))
        })
        .expect("the house given back");
    assert_eq!(generated_houses(core).len(), houses.len(), "the undo");
    check_generated_plot(core, back, "given back");
    check_borders(core, "given back");
}

/// `PARCEL-47` test 6 (round P47-B1): a junction laid beside a standing generated plot flips
/// nothing (a standing plot keeps its byte, rule R1): a house standing on the hash's side, its
/// drive 7.65 m from the origin, then a T's stem laid there; the same byte, every place refused
/// by the lot proof with the junction's reason (`KERB_CUT_IN_JUNCTION`), through a save and a
/// load; the stem removed, every place proven again.
#[test]
fn a_junction_beside_a_standing_house_refuses_its_places_and_flips_nothing() {
    use crate::nodes::sim::core::street_scene::{add_street, place_on_free_parcel};
    use crate::simulation::buildings::allocator::{T_STEM, driveways_of, junction_scene};
    use crate::simulation::parcels::land_use::LandUse;
    use crate::simulation::parking::KERB_CUT_IN_JUNCTION;
    let (mut core, key) = junction_scene(&[], (3.0, 23.0, 13.0), LandUse::ResidentialLow, &[]);
    let house = crate::simulation::buildings::allocator::parcel_slot_tests::HOUSE;
    let index = place_on_free_parcel(&mut core, house, key).unwrap();
    // the world's one building
    let the_house =
        |core: &SimCore| (core.allocator.buildings.iter()).position(|b| b.asset_id == house);
    let byte = core.allocator.buildings[index].plot_choice;
    assert!((driveways_of(&core, index)[0].0 - 7.65).abs() < 0.01);
    check_generated_plot(&core, index, "before the stem");
    let refused = |core: &mut SimCore, when: &str| {
        let index = the_house(core).expect(when);
        core.publish_deferred_parking_frontages();
        core.publish_pending_building_site_changes();
        core.rebuild_building_entrances_internal();
        core.publish_parking_sites();
        assert_eq!(core.allocator.buildings[index].plot_choice, byte, "{when}: the byte");
        assert!(!driveways_of(core, index)[0].2, "{when}: the cut in the mouth");
        // the junction's reason, and no place proven: each place's own line says it has no
        // way in from its Driveway
        let issues = core.parking_rejections(index);
        assert!(issues.iter().any(|i| i.contains(KERB_CUT_IN_JUNCTION)), "{when}: {issues:?}");
        let handle = core.allocator.building_handles.handle(index).to_bits();
        assert_eq!(core.parking.building_place_count(handle), 0, "{when}: {issues:?}");
        issues.to_vec()
    };
    let v = godot::prelude::Vector2::new;
    add_street(&mut core, &[v(T_STEM.0, 0.0), v(T_STEM.1, T_STEM.2)]).unwrap();
    core.adopt_book_and_seal_take();
    let laid = refused(&mut core, "the stem laid");
    let mut loaded = saved_and_loaded(&mut core, "p47-stem");
    assert_eq!(refused(&mut loaded, "loaded"), laid, "the reasons through the load");
    // the stem's edge: the one whose ends are the origin and (0, 150)
    let graph = &loaded.region_graph;
    let stem = (0..graph.edge_count())
        .filter(|&e| !graph.edge(e).deleted)
        .find(|&e| {
            let edge = graph.edge(e);
            let ends = [edge.start_node, edge.end_node].map(|n| graph.node(n).pos);
            ends.iter().all(|p| p.x.abs() < 0.5) && ends.iter().any(|p| p.z > 100.0)
        })
        .expect("the stem's edge");
    assert!(loaded.bulldoze_road_edge_for_test(stem));
    loaded.adopt_book_and_seal_take();
    loaded.publish_deferred_parking_frontages();
    loaded.publish_pending_building_site_changes();
    loaded.rebuild_building_entrances_internal();
    loaded.publish_parking_sites();
    let index = the_house(&loaded).expect("standing");
    assert_eq!(loaded.allocator.buildings[index].plot_choice, byte);
    assert!(driveways_of(&loaded, index)[0].2);
    check_generated_plot(&loaded, index, "the stem removed");
}

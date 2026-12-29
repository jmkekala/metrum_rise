// SPDX-License-Identifier: GPL-3.0-or-later

//! The lot props of shops, and the yard lamps of factories and row houses (`PARCEL-94`), on
//! generated plots in the running game (`PARCEL-92`, `docs/parcels.md` section 21.37), with the lot props' and the yard props' test packs registered
//! (`godot/tests/mods`) and the grocery in the `grocery` set: the painted town with every shop of
//! the pack, grown a day. The props the same after an asset reload, a save and a load, a removal
//! and its undo, on one worker and on eight; nothing added to the town's growth or its save; no
//! plant on a grown footprint; the houses' props as without the lot props.

use super::border_fixtures::reload;
use super::generated_plot_fixtures::{generated, in_pool};
use super::generated_shop_fixtures::{SHOPS, force_shop};
use super::parcel_fixtures::{hour_hash, run_hours};
use super::save_fixtures::{save, save_and_load};
use super::yard_prop_fixtures::{prop_rows, props, with_yard_props};
use super::*;
use crate::nodes::sim::core::lot_fences::grown_world;
use crate::nodes::sim::render::stream::layers::parked::fences::fence_catalogue;
use crate::nodes::sim::render::street_lights::LampBook;
use crate::nodes::simulation_node::vegetation_api::{lot_plan_of, plants_on_props};
use crate::simulation::parcels::plot::lot_props::LotPlan;
use crate::simulation::parcels::plot::lot_props::fixtures::with_yard_lamps;
use crate::simulation::parcels::plot::yard_props::YardProp;

/// Registers the lot props' test pack and the yard lamps of factories and row houses beside the
/// core's assets and puts its groceries in the `grocery` set.
fn with_lot_props(core: &mut SimCore) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/tests/mods/lot-props/assets");
    let registry = &mut core.allocator.registry;
    for folder in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(folder.unwrap().path().join("asset.toml")).unwrap();
        registry.register("lot-props", text.parse().unwrap(), String::new());
    }
    let grocery = registry.get(SHOPS[3]).unwrap();
    let (mut manifest, dir) = (grocery.manifest.clone(), grocery.asset_dir.clone());
    manifest.building.as_mut().unwrap().yard_set = Some("grocery".into());
    registry.register("kuopio-test", manifest, dir);
    with_yard_lamps(registry);
}

// The painted town with every shop of the frozen pack on its land, run `hours` hours, with the
// houses' props and, when `lot`, the lot props; each hour's city.
fn town(hours: u32, lot: bool) -> (GrowthScenario, Vec<u64>) {
    let mut town = GrowthScenario::starter_town();
    let entries = crate::assets::test_pack::town_entries_with_kiosk()
        .unwrap_or_else(|error| panic!("{error}"));
    town.core.replace_asset_registry(entries);
    with_yard_props(&mut town.core);
    if lot {
        with_lot_props(&mut town.core);
    }
    for asset in SHOPS {
        force_shop(&mut town.core, asset);
    }
    let mut hashes = Vec::new();
    run_hours(
        &mut town,
        hours,
        |_| {},
        |core, _| {
            core.adopt_book_and_seal_take();
            hashes.push(hour_hash(core));
        },
    );
    settle(&mut town.core);
    (town, hashes)
}

fn settle(core: &mut SimCore) {
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
}

// Every plot's lot props that stand, by parcel: (parcel, generation, props).
fn lots(core: &SimCore) -> Vec<(u64, u32, Vec<YardProp>)> {
    let mut out: Vec<_> = (core.lot_fences.yards.iter())
        .filter(|(_, y)| !y.lot.is_empty())
        .map(|(&k, y)| (k, y.generation, y.lot.to_vec()))
        .collect();
    out.sort_by_key(|p| p.0);
    out
}

// A lamp head's position, as bits, and its kind.
type LampHead = ([u32; 3], u8);

// The lamps of the town in a book of their own (`PARCEL-94`): the lots' heads as the renderer reads
// them from the published rows, beside the streets' real lamps, and the fullest lamp cell round
// the first of them with the heads left out.
fn lamps(core: &mut SimCore) -> (Vec<LampHead>, (u8, usize)) {
    prop_rows(core);
    let mesh = core
        .transit_network
        .try_generate_mesh_data(&core.region_graph, &core.heightmap)
        .expect("the current roadbed");
    let street: Vec<[f32; 5]> = (mesh.street_lights.iter())
        .map(|l| [l.position.x, l.position.y, l.position.z, l.yaw, f32::from(l.kind as u8)])
        .collect();
    assert!(!street.is_empty());
    let mut book = LampBook::default();
    book.set_world_lights(&street);
    let kinds: Vec<_> = (fence_catalogue(&core.allocator.registry).iter())
        .filter_map(|p| Some((p.code, p.lamp?)))
        .collect();
    book.set_lot_lamps(&kinds, [1.0; 4], &mut []);
    for (&key, chunk) in core.lot_fences.publication().chunks.iter() {
        book.set_lot_rows(key, &chunk.rows(), &mut []);
    }
    let heads = book.lot_heads();
    let at = heads.first().map_or([0.0; 3], |h| h.0.map(f32::from_bits));
    book.recentre_grid([at[0], at[2]].map(|p| (p / 16.0).floor() as i32), &mut vec![0; 128 * 128 * 16 * 16]);
    (heads, book.fullest_cell())
}

/// Every rebuild path gives the town's shops the props they were placed with (the module's bars),
/// and their rows; each prop's grown corners stand on ground level to 250 mm; no plant on one.
#[test]
fn the_towns_shops_lay_their_lot_props_and_rebuild_them_on_every_path() {
    let (mut town, _) = town(24, true);
    let core = &mut town.core;
    let (before, houses, rows) = (lots(core), props(core), prop_rows(core));
    let mut refused = [0usize; 7];
    let mut by_shop = Vec::new();
    let mut others = 0;
    for index in generated(core)[1].clone() {
        let b = &core.allocator.buildings[index];
        let (key, asset) = ((b.parcel_id.raw(), b.build_generation), b.asset_id.clone());
        let plan: LotPlan = lot_plan_of(core, key).expect("a shop's plan");
        for (sum, n) in refused.iter_mut().zip(plan.refused) {
            *sum += usize::from(n);
        }
        let kept = core.lot_fences.yards.get(&key.0).map_or(Vec::new(), |y| y.lot.to_vec());
        let again: Vec<YardProp> = plan.props.iter().flatten().map(|p| p.1).collect();
        assert_eq!(kept, again, "{asset}: the plan made again");
        by_shop.push((asset.rsplit('.').next().unwrap().to_string(), kept.len()));
    }
    // every factory and row house of the town has a lamp (`PARCEL-94`)
    for index in generated(core)[2..].iter().flatten().copied().collect::<Vec<_>>() {
        let b = &core.allocator.buildings[index];
        let (key, asset) = (b.parcel_id.raw(), b.asset_id.clone());
        let kept = core.lot_fences.yards.get(&key).map_or(0, |y| y.lot.len());
        eprintln!("PARCEL-94 town: {asset} {kept} lamps");
        assert!(kept > 0, "{asset}");
        others += 1;
    }
    assert!(others >= 2, "{others} factories and row houses");
    let mut steepest = 0.0f32;
    for yard in core.lot_fences.yards.values().filter(|y| !y.lot.is_empty()) {
        for prop in yard.props() {
            let h = grown_world(&yard.frame, prop)
                .map(|p| core.get_world_surface_height_internal(p));
            let (lo, hi) = h.iter().fold((f32::MAX, f32::MIN), |(l, g), &v| (l.min(v), g.max(v)));
            steepest = steepest.max(hi - lo);
        }
    }
    eprintln!(
        "PARCEL-92 town: props by shop {by_shop:?}, left out (level, share, room, parcel, paving, \
         slope, full) {refused:?}, steepest ground {steepest:.3} m; {} rows",
        rows.len()
    );
    assert!(by_shop.iter().any(|(asset, n)| asset == "grocery_store_1" && *n >= 2), "{by_shop:?}");
    assert!(steepest <= 0.252, "{steepest}");
    assert_eq!(plants_on_props(core), 0, "no plant on a prop");
    // the lamps (`PARCEL-94`): a head for each the standing props state, and no cell overfull
    let (lit, fullest) = lamps(core);
    let ids: Vec<String> = core.allocator.registry.yard_prop_ids().map(str::to_string).collect();
    let stated: usize = (lots(core).iter().flat_map(|p| &p.2))
        .filter_map(|p| core.allocator.registry.get(&ids[usize::from(p.kind)])?.manifest.prop_yard()?.lamp)
        .map(|lamp| usize::from(lamp.count))
        .sum();
    eprintln!("PARCEL-94 town: {stated} lot heads, the fullest cell and the heads left out {fullest:?}");
    assert!(stated > 0 && lit.len() == stated && fullest.1 == 0, "{stated} {}", lit.len());
    reload(core);
    assert_eq!(lamps(core).0, lit, "the reload's lamps");
    assert_eq!((lots(core), props(core)), (before.clone(), houses.clone()), "the reload");
    assert_eq!(prop_rows(core), rows, "the reload's rows");
    let path = std::env::temp_dir().join(format!("metrum-lot-props-{}.sqlite", std::process::id()));
    let mut loaded = save_and_load(core, &path);
    std::fs::remove_file(&path).unwrap();
    settle(&mut loaded);
    assert_eq!((lots(&loaded), props(&loaded)), (before.clone(), houses.clone()), "the load");
    assert_eq!(prop_rows(&mut loaded), rows, "the load's rows");
    assert_eq!(lamps(&mut loaded).0, lit, "the load's lamps");
    // a shop removed takes its props and changes no other plot's; its undo gives them back
    let key = before[0].0;
    let index = (0..core.allocator.buildings.len())
        .find(|&i| core.allocator.buildings[i].parcel_id.raw() == key)
        .unwrap();
    assert!(core.bulldoze_building(index));
    settle(core);
    assert_eq!(lots(core), before[1..], "the removal");
    let left = lamps(core).0;
    assert!(left.iter().all(|head| lit.contains(head)), "the removal's lamps");
    assert!(core.undo_action_internal(), "the undo");
    settle(core);
    let (back, was) = (lots(core), &before[0]);
    assert_eq!(back.iter().find(|p| p.0 == key).map(|p| &p.2), Some(&was.2), "the undo");
    assert_eq!(back.len(), before.len());
    assert_eq!(lamps(core).0, lit, "the undo's lamps");
}

/// The lot props add nothing to the town's growth, its save or the houses' props (each hour's
/// city, the save's bytes and the houses' plans the same with the pack and without), and their
/// plans and rows are alike on one worker and on eight.
#[test]
fn the_lot_props_change_no_growth_no_save_and_no_house_and_run_alike_on_any_pool() {
    let run = |lot: bool| {
        let (mut town, hashes) = town(24, lot);
        let path = std::env::temp_dir().join(format!(
            "metrum-lot-save-{lot}-{:?}-{}.sqlite",
            std::thread::current().id(),
            std::process::id()
        ));
        save(&mut town.core, &path);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let core = &mut town.core;
        (hashes, bytes, props_of_houses(core), lots(core), prop_rows(core))
    };
    let one = in_pool(1, || run(true));
    let eight = in_pool(8, || run(true));
    let bare = in_pool(8, || run(false));
    assert!(!one.3.is_empty() && !one.2.is_empty() && bare.3.is_empty());
    assert_eq!((&one.3, &one.4), (&eight.3, &eight.4), "1 and 8 workers");
    assert_eq!(one.0, eight.0, "1 and 8 workers' hours");
    assert_eq!(eight.0, bare.0, "each hour's city with the lot props and without");
    assert!(eight.1 == bare.1, "the save with the lot props and without, byte for byte");
    assert_eq!(eight.2, bare.2, "the houses' props with the lot props and without");
}

// The houses' props alone: the plots without a lot prop.
fn props_of_houses(core: &SimCore) -> Vec<(u64, u32, crate::simulation::parcels::plot::yard_props::YardPlan)> {
    let shops: Vec<u64> = lots(core).into_iter().map(|p| p.0).collect();
    props(core).into_iter().filter(|p| !shops.contains(&p.0)).collect()
}

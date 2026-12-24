// SPDX-License-Identifier: GPL-3.0-or-later

//! Shops on generated plots in the running game (`PARCEL-13` round P13e2, `docs/parcels.md`
//! section 21.16): the painted town grows its shops on generated plots, every shop of the frozen
//! pack is set on its shop land where the draw would not pick it, customers and workers park on
//! the generated places and walk the generated ways, trucks deliver at the pharmacy's and the
//! grocery's docks and at the small shops' kerb stops, and the town runs alike on one worker and
//! on eight, after a save and a load in the middle.

use super::generated_plot_cases::{generated, in_pool, parked_on, plot_products};
use super::parcel_cases::{hour_hash, run_hours};
use super::parcel_save_cases::{continue_alike, saved_and_loaded};
use super::*;
use crate::nodes::sim::core::frame::EconomyObserver;
use crate::simulation::buildings::allocator::check_generated_plot;
use crate::simulation::economy::logistics::{Shipment, ShipmentEndpoint};
use crate::simulation::parcels::joined::PlotRequest;
use crate::simulation::parcels::land_use::LandUse;
use std::collections::{BTreeMap, BTreeSet};

/// Every shop of the frozen pack and its kiosk (the pack has no hair salon).
pub(super) const SHOPS: [&str; 4] = [
    "kuopio-test:building.commercial.kiosk_1",
    "kuopio-test:building.commercial.barber_1",
    "kuopio-test:building.commercial.pharmacy_1",
    "kuopio-test:building.commercial.grocery_store_1",
];

// The freight delivered to each shop on a generated plot, by asset, and to every building of
// the town, by asset (the town's whole freight, to set the shops' among).
#[derive(Default)]
struct Deliveries(BTreeMap<String, u32>, BTreeMap<String, u32>);

impl EconomyObserver for Deliveries {
    fn freight_delivered(
        &mut self,
        shipment: &Shipment,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    ) {
        let ShipmentEndpoint::Building(index) = shipment.destination else {
            return;
        };
        let Some(b) = allocator.buildings.get(index) else {
            return;
        };
        *self.1.entry(b.asset_id.clone()).or_default() += 1;
        if SHOPS.contains(&b.asset_id.as_str()) && b.plot_choice.is_some() {
            *self.0.entry(b.asset_id.clone()).or_default() += 1;
        }
    }
}

// Sets `asset` on the first block of commercial-low land (in the book's order) whose free land
// takes it: the plot the book gives its recipe rectangle there, through the allocator's slot and
// placement, as a queued spawn would stand it. The building's index.
pub(super) fn force_shop(core: &mut SimCore, asset: &str) -> usize {
    force_on(core, asset, LandUse::CommercialLow)
}

// `force_shop` on `land_use`'s land (round P13g2: the factories on industrial land).
pub(super) fn force_on(core: &mut SimCore, asset: &str, land_use: LandUse) -> usize {
    force_in(core, asset, land_use, None)
}

// `force_on` with the court plot's form `form` (its gates' walk and its run's step) tried alone
// in place of its ladder, when given (round P13t): the first block whose land holds that form.
fn force_in(
    core: &mut SimCore,
    asset: &str,
    land_use: LandUse,
    form: Option<(crate::simulation::parcels::plot::Walk, u8)>,
) -> usize {
    core.adopt_book_and_seal_take();
    let need = (core.allocator.registry.get(asset))
        .and_then(|entry| Some(entry.plots.as_ref()?.as_ref().ok()?.need()))
        .expect("an asset a recipe serves");
    let blocks: Vec<u64> = core.parcels.painted_blocks().map(|(key, _)| key).collect();
    for block in blocks {
        let book = &core.parcels;
        let Some(plot) = book
            .plot_for(
                block,
                &PlotRequest::for_rect(need.width, need.depth, block),
                land_use,
            )
            .and_then(|plot| book.plot_to_build(block, &plot, land_use))
        else {
            continue;
        };
        let road_block = book.block(block).unwrap().clone();
        let resolved = match form {
            None => core.allocator.resolve_parcel_slot(
                asset,
                &plot,
                &road_block,
                core.config.zone_cell_m,
                &core.zone_profiles,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
                core.demand.runtime_catalog(),
            ),
            Some(form) => core.allocator.resolve_parcel_slot_in_form(
                asset,
                &plot,
                &road_block,
                core.config.zone_cell_m,
                &core.zone_profiles,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
                core.demand.runtime_catalog(),
                form,
            ),
        };
        let Ok(slot) = resolved else {
            continue;
        };
        let index = core.allocator.place_on_parcel(
            &mut core.parcels,
            slot,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        );
        core.adopt_book_and_seal_take();
        return index;
    }
    panic!("{asset}: no land of {land_use:?} takes it");
}

// What one run gives: the hour hashes, the shops on generated plots at the end (asset, places,
// docks, the form's byte), the most cars parked on their places at an hour's end, the trucks
// that held each docked shop's or factory's dock, and the freight delivered to each shop.
#[derive(Debug, PartialEq)]
struct Run {
    hashes: Vec<u64>,
    shops: Vec<(String, usize, usize, u8)>,
    // the factories on generated plots at the end: asset and form's byte
    factories: Vec<(String, u8)>,
    parked: usize,
    dock_trucks: BTreeMap<String, usize>,
    deliveries: BTreeMap<String, u32>,
    town_deliveries: BTreeMap<String, u32>,
}

// The painted town grown 12 hours, every shop of the pack not grown set on its land, then
// `observed` hours observed (deliveries, dock holders, parked cars at each hour's end), a save
// and a load, and `after` hours beside the running game (`continue_alike`); at the end an asset
// reload (rebuild path 3) and every shop on a generated plot checked. With `joined` (round
// P13t) the grocery, the pharmacy and the food factory are set first in their steep land's form,
// one gate (the truck's) at the longer run of `joined`'s step, as the ladder stands them on a
// street that climbs.
fn run(observed: u32, after: u32, joined: Option<u8>) -> Run {
    use crate::simulation::parcels::plot::Walk;
    let mut town = GrowthScenario::starter_town();
    // the frozen pack's stock with its kiosk (`ZONE-28`), as the parcel tests register it
    let entries = crate::nodes::sim::core::street_scene::town_entries_with_kiosk()
        .unwrap_or_else(|error| panic!("{error}"));
    town.core.replace_asset_registry(entries);
    // the food factory first: on generated plots growth's draw gives the town's industry to the
    // machinery factory alone, and the grocery's stock and the town's jobs go with it (round
    // P13g2)
    match joined {
        None => {
            super::generated_industry_cases::with_food_factory(&mut town.core);
        }
        Some(step) => {
            let form = Some((Walk::Joined, step));
            let food = super::generated_industry_cases::FACTORIES[1];
            force_in(&mut town.core, food, LandUse::IndustrialLow, form);
            for asset in [SHOPS[3], SHOPS[2]] {
                force_in(&mut town.core, asset, LandUse::CommercialLow, form);
            }
        }
    }
    run_hours(
        &mut town,
        12,
        |_| {},
        |core, _| {
            core.adopt_book_and_seal_take();
        },
    );
    for asset in SHOPS {
        let grown = (town.core.allocator.buildings.iter())
            .any(|b| b.asset_id == asset && b.plot_choice.is_some());
        if !grown {
            force_shop(&mut town.core, asset);
        }
    }
    let mut hashes = Vec::new();
    let mut parked = 0;
    let mut deliveries = Deliveries::default();
    let mut holders: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    let hour_of =
        |core: &SimCore| core.time.day_index * 24 + u32::from(core.time.minute_of_day) / 60;
    let (mut hour, mut passed) = (hour_of(&town.core), 0);
    while passed < observed {
        let core = &mut town.core;
        core.step_frame_observed(crate::nodes::sim::core::frame::FRAME_DT_S, &mut deliveries);
        for (index, b) in core.allocator.buildings.iter().enumerate() {
            // every building on a generated plot: the shops' and the factories' docks
            if b.plot_choice.is_none() {
                continue;
            }
            let handle = core.allocator.building_handles.handle(index).to_bits();
            for dock in core.parking.building_docks(handle) {
                let holder = core.parking.dock_holder(dock);
                if holder != crate::simulation::economy::agents::AgentHandle::NONE {
                    holders
                        .entry(b.asset_id.clone())
                        .or_default()
                        .insert(holder.to_bits());
                }
            }
        }
        let now = hour_of(core);
        if now != hour {
            (hour, passed) = (now, passed + 1);
            core.adopt_book_and_seal_take();
            hashes.push(hour_hash(core));
            let [_, shops, ..] = generated(core);
            parked = parked.max(parked_on(core, &shops));
        }
    }
    // each run's own save files: the two tests run side by side
    let name = if joined.is_some() { "p13t" } else { "p13e2" };
    let mut loaded = saved_and_loaded(&mut town.core, name);
    continue_alike(&mut town.core, &mut loaded, after, name, true);
    let core = &mut town.core;
    hashes.push(hour_hash(core));
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.publish_parking_sites();
    let [_, indices, ..] = generated(core);
    // rebuild path 3: an asset reload makes every shop's plot again at registration, and its
    // pose, site, entrance and way again, to the bit
    // round P13d's border on every generated plot, the shops' among the houses', before the
    // reload and after it, which lays every border again in another order (round P13k)
    super::border_cases::check_borders(core, "the shops' town");
    let before = plot_products(core, &indices);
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
    core.publish_parking_sites();
    assert_eq!(generated(core)[1], indices, "the reload");
    assert_eq!(plot_products(core, &indices), before, "the reload");
    super::border_cases::check_borders(core, "the shops' town reloaded");
    let mut shops = Vec::new();
    for index in indices {
        let asset = core.allocator.buildings[index].asset_id.clone();
        let places = check_generated_plot(core, index, &asset);
        let handle = core.allocator.building_handles.handle(index).to_bits();
        let docks = core.parking.building_docks(handle).count();
        // the walkers' way from the door down the court's aisle (21.4 step 8)
        assert!(
            core.allocator.walk_ways.way(index).len() >= 4,
            "{asset}: a walked way"
        );
        let byte = core.allocator.buildings[index].plot_choice.map_or(0xFF, |c| c.byte());
        shops.push((asset, places, docks, byte));
    }

    shops.sort();
    let mut factories: Vec<(String, u8)> = (generated(core)[2].iter())
        .map(|&i| {
            let b = &core.allocator.buildings[i];
            (b.asset_id.clone(), b.plot_choice.map_or(0xFF, |c| c.byte()))
        })
        .collect();
    factories.sort();
    Run {
        hashes,
        shops,
        factories,
        parked,
        dock_trucks: holders.into_iter().map(|(k, v)| (k, v.len())).collect(),
        deliveries: deliveries.0,
        town_deliveries: deliveries.1,
    }
}

/// Bar P13e2-2, the freight junction rule (`ZONE-23`) on the painted town's shop land along the
/// main street, whose ends meet the cross streets: the tally of `junction_tally` (every docked
/// shop whose gate would fall in a junction mouth refused that land, every other gate clear).
#[test]
fn the_painted_towns_docked_shops_keep_their_gates_out_of_junction_mouths() {
    let town = GrowthScenario::starter_town();
    let tally = crate::simulation::buildings::allocator::junction_tally(&town.core);
    eprintln!("P13E2 junction (asset, poses, refused at the junction, placed): town {tally:?}");
    assert!(tally.iter().all(|&(_, poses, _, _)| poses > 0));
}

/// Bars P13e2-1 and P13e2-3: the painted town's shops stand on generated plots (only buildings
/// on a land use with a recipe have one), every shop of the pack among them; after three
/// populated days each shop's places and docks are proven, none rejected, its entrance valid and
/// its ways inside its lot; cars park on the shops' places; trucks hold the grocery's dock and
/// stock arrives there and at the kiosk's kerb stop; a save and a load continue as the running
/// game with the same bytes saved; and the whole runs alike on one worker and on eight.
#[test]
fn a_painted_town_keeps_its_shops_on_generated_plots_and_supplies_them() {
    let one = in_pool(1, || run(72, 6, None));
    let eight = in_pool(8, || run(72, 6, None));
    eprintln!(
        "P13E2 town: shops {:?}; most cars parked on them at an hour {}; trucks at docks {:?}; \
         deliveries to the shops {:?}; to the town {:?}",
        one.shops, one.parked, one.dock_trucks, one.deliveries, one.town_deliveries
    );
    for asset in SHOPS {
        assert!(
            one.shops.iter().any(|(a, ..)| a == asset),
            "{asset} on a generated plot"
        );
    }
    for (asset, _, docks, _) in &one.shops {
        let docked = asset.contains("pharmacy") || asset.contains("grocery");
        assert_eq!(*docks, usize::from(docked), "{asset}: its docks published");
    }
    assert!(one.parked > 0, "cars park on the shops' generated places");
    // the grocery's stock comes to its dock and the kiosk's to its kerb stop; the pharmacy's
    // profile takes no freight and the barber's is a service (`docs/parcels.md` 21.16)
    let grocery = SHOPS[3];
    assert!(
        one.dock_trucks.get(grocery).is_some_and(|&n| n > 0),
        "trucks at the grocery's dock"
    );
    assert!(
        one.deliveries.get(grocery).is_some_and(|&n| n > 0),
        "the grocery's stock"
    );
    assert!(
        one.deliveries.get(SHOPS[0]).is_some_and(|&n| n > 0),
        "the kiosk's stock at its kerb"
    );
    assert_eq!(one, eight, "1 and 8 workers");
}

/// Round P13k, defect 1 (21.20's corner joint at a short edge): the grocery, the pharmacy and the
/// food factory set in their one-gate form on the painted town, whose deeper plots stand on
/// parcels with an edge of about 1.2 m at the back, keep every border whole, before and after an
/// asset reload.
#[test]
fn the_border_closes_its_corners_at_a_short_back_edge() {
    use crate::simulation::parcels::plot::Walk;
    let mut town = GrowthScenario::starter_town();
    let entries = crate::nodes::sim::core::street_scene::town_entries_with_kiosk()
        .unwrap_or_else(|error| panic!("{error}"));
    town.core.replace_asset_registry(entries);
    let core = &mut town.core;
    let form = Some((Walk::Joined, 0));
    let food = super::generated_industry_cases::FACTORIES[1];
    force_in(core, food, LandUse::IndustrialLow, form);
    for asset in [SHOPS[3], SHOPS[2]] {
        force_in(core, asset, LandUse::CommercialLow, form);
    }
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    super::border_cases::check_borders(core, "one gate");
    super::border_cases::reload(core);
    super::border_cases::check_borders(core, "one gate, reloaded");
}

/// Round P13t, bars P13t-3 and P13t-4 in the running game: the grocery, the pharmacy and the food
/// factory stand in the form the ladder gives them on a street that climbs, one gate (the
/// truck's) at a 5.75 m run, set on the painted town's land (whose ground is level, so growth's
/// ladder would stand them at its first rung); after three populated days the cars come in by
/// the truck's gate along their own routes and park on their places, trucks hold the grocery's
/// and the food factory's docks through the same gate and their stock arrives, every place and
/// dock proven, the entrance valid and the ways inside the lot; the form comes back from a save
/// and a load (the same save bytes as the running game at the end) and an asset reload (the
/// same plot products), and the whole runs alike on one worker and on eight.
#[test]
fn a_painted_town_supplies_its_shops_and_factory_through_one_gate() {
    use crate::simulation::parcels::plot::{DriveSide, PlotChoice, PlotForm, Walk};
    let one = in_pool(1, || run(72, 6, Some(0)));
    let eight = in_pool(8, || run(72, 6, Some(0)));
    eprintln!(
        "P13T town: shops {:?}; most cars parked on them at an hour {}; trucks at docks {:?}; \
         deliveries to the shops {:?}; to the town {:?}",
        one.shops, one.parked, one.dock_trucks, one.deliveries, one.town_deliveries
    );
    let joined = PlotChoice::court(PlotForm::new(DriveSide::Right, Walk::Joined, 0)).byte();
    for asset in [SHOPS[2], SHOPS[3]] {
        assert!(
            (one.shops.iter())
                .any(|(a, _, docks, byte)| a == asset && *docks == 1 && *byte == joined),
            "{asset} through one gate"
        );
    }
    assert!(one.parked > 0, "cars park on the shops' generated places");
    let (grocery, food) = (SHOPS[3], super::generated_industry_cases::FACTORIES[1]);
    assert!(
        one.factories.iter().any(|(a, byte)| a == food && *byte == joined),
        "the food factory through one gate: {:?}",
        one.factories
    );
    for asset in [grocery, food] {
        assert!(
            one.dock_trucks.get(asset).is_some_and(|&n| n > 0),
            "trucks at the {asset}'s dock"
        );
        assert!(
            one.town_deliveries.get(asset).is_some_and(|&n| n > 0),
            "the {asset}'s stock"
        );
    }
    assert_eq!(one, eight, "1 and 8 workers");
}

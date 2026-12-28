// SPDX-License-Identifier: GPL-3.0-or-later

//! Factories on generated plots in the running game (`PARCEL-13` round P13g2, `docs/parcels.md`
//! section 21.17): the painted town grows its factories on generated plots (joined plots of
//! industrial land), every factory of the frozen pack is set on its land where the draw would not
//! pick it, workers park on the generated places and walk the generated ways, trucks bring the
//! inputs to the dock and take the outputs from it, and the town runs alike on one worker and on
//! eight, after a save and a load in the middle; the border on a factory's joined plot beside
//! another factory and across a land-use seam, in both build orders.

use super::border_fixtures::check_borders;
use super::generated_plot_fixtures::{generated, in_pool, parked_on, plot_products};
use super::generated_shop_fixtures::force_on;
use super::parcel_fixtures::{hour_hash, run_hours};
use super::parcel_save_fixtures::{continue_alike, saved_and_loaded};
use super::*;
use crate::nodes::sim::core::frame::EconomyObserver;
use crate::simulation::buildings::allocator::ParcelSlot;
use crate::simulation::buildings::allocator::placement::parcel_slot::plot_fixtures::check_generated_plot;
use crate::simulation::economy::logistics::{Shipment, ShipmentEndpoint};
use crate::simulation::parcels::land_use::LandUse;
use std::collections::{BTreeMap, BTreeSet};
use super::generated_industry_fixtures::{
    FACTORIES, at_the_seam, build, picked, save_and_remove, shares, street_zoned, with_food_factory,
};

// Every factory growth may stand on the town's industrial land (`TOOLS-57` L4b added two).
const TOWN_FACTORIES: [&str; 4] = [
    FACTORIES[0],
    FACTORIES[1],
    "kuopio-test:building.industrial.steel_mill_1",
    "kuopio-test:building.industrial.electronics_plant_1",
];

// The freight delivered to each factory (its inputs) and taken from it (its outputs, counted at
// their delivery), by asset.
#[derive(Default)]
struct Freight {
    inputs: BTreeMap<String, u32>,
    outputs: BTreeMap<String, u32>,
}

impl EconomyObserver for Freight {
    fn freight_delivered(
        &mut self,
        shipment: &Shipment,
        allocator: &crate::simulation::buildings::allocator::BuildingAllocator,
    ) {
        let factory = |end: ShipmentEndpoint| {
            let ShipmentEndpoint::Building(index) = end else {
                return None;
            };
            let b = allocator.buildings.get(index)?;
            FACTORIES
                .contains(&b.asset_id.as_str())
                .then(|| b.asset_id.clone())
        };
        if let Some(asset) = factory(shipment.destination) {
            *self.inputs.entry(asset).or_default() += 1;
        }
        if let Some(asset) = factory(shipment.source) {
            *self.outputs.entry(asset).or_default() += 1;
        }
    }
}

// What one run gives: the hour hashes, the factories at the end (asset, places, docks), the
// most cars parked on their places at an hour's end, the trucks that held each factory's dock,
// and the freight in and out.
#[derive(Debug, PartialEq)]
struct Run {
    hashes: Vec<u64>,
    factories: Vec<(String, usize, usize)>,
    parked: usize,
    dock_trucks: BTreeMap<String, usize>,
    inputs: BTreeMap<String, u32>,
    outputs: BTreeMap<String, u32>,
}

// The factories of the town: every building of a factory asset.
fn factories(core: &SimCore) -> Vec<usize> {
    (core.allocator.buildings.iter().enumerate())
        .filter(|(_, b)| TOWN_FACTORIES.contains(&b.asset_id.as_str()))
        .map(|(index, _)| index)
        .collect()
}

// The painted town with the food factory set on its industrial land, grown 12 hours, each of
// `FACTORIES` not standing then set on industrial land, then `observed` hours observed (freight, dock holders, parked cars at each
// hour's end), a save and a load, and `after` hours beside the running game (`continue_alike`);
// at the end the borders checked, an asset reload (rebuild path 3) and every factory on a
// generated plot checked.
fn run(observed: u32, after: u32) -> Run {
    let mut town = GrowthScenario::starter_town();
    // the frozen pack's stock with its kiosk (`ZONE-28`), as the parcel tests register it
    let entries = crate::assets::test_pack::town_entries_with_kiosk()
        .unwrap_or_else(|error| panic!("{error}"));
    town.core.replace_asset_registry(entries);
    // the food factory set first (the authored run alike)
    with_food_factory(&mut town.core);
    run_hours(
        &mut town,
        12,
        |_| {},
        |core, _| {
            core.adopt_book_and_seal_take();
        },
    );
    let grown: Vec<String> = (factories(&town.core).into_iter())
        .map(|i| town.core.allocator.buildings[i].asset_id.clone())
        .collect();
    eprintln!("P13G2 town: factories after 12 hours {grown:?}");
    for asset in FACTORIES {
        if !grown.iter().any(|a| a == asset) {
            force_on(&mut town.core, asset, LandUse::IndustrialLow);
        }
    }
    let mut hashes = Vec::new();
    let mut parked = 0;
    let mut freight = Freight::default();
    let mut holders: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    let hour_of =
        |core: &SimCore| core.time.day_index * 24 + u32::from(core.time.minute_of_day) / 60;
    let (mut hour, mut passed) = (hour_of(&town.core), 0);
    while passed < observed {
        let core = &mut town.core;
        core.step_frame_observed(crate::nodes::sim::core::frame::FRAME_DT_S, &mut freight);
        for index in factories(core) {
            let handle = core.allocator.building_handles.handle(index).to_bits();
            for dock in core.parking.building_docks(handle) {
                let holder = core.parking.dock_holder(dock);
                if holder != crate::simulation::economy::agents::AgentHandle::NONE {
                    holders
                        .entry(core.allocator.buildings[index].asset_id.clone())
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
            // bar P13g2-1 at every hour: a generated site exactly where a recipe serves
            let [_, _, on_plots, _] = generated(core);
            assert_eq!(
                on_plots,
                factories(core),
                "every factory on a generated plot"
            );
            parked = parked.max(parked_on(core, &on_plots));
        }
    }
    let mut loaded = saved_and_loaded(&mut town.core, "p13g2");
    continue_alike(&mut town.core, &mut loaded, after, "p13g2", true);
    let core = &mut town.core;
    hashes.push(hour_hash(core));
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.publish_parking_sites();
    let [_, _, indices, _] = generated(core);
    // round P13d's border on every generated plot, the factories' among the houses' and the
    // shops' (before the reload, as the shops' town test)
    check_borders(core, "the factories' town");
    // rebuild path 3: an asset reload makes every factory's plot again at registration, and its
    // pose, site, entrance and way again, to the bit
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
    assert_eq!(generated(core)[2], indices, "the reload");
    assert_eq!(plot_products(core, &indices), before, "the reload");
    let mut out = Vec::new();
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
        out.push((asset, places, docks));
    }
    out.sort();
    Run {
        hashes,
        factories: out,
        parked,
        dock_trucks: holders.into_iter().map(|(k, v)| (k, v.len())).collect(),
        inputs: freight.inputs,
        outputs: freight.outputs,
    }
}

/// Bars P13g2-1 and P13g2-3: the painted town's factories stand on generated plots (only
/// buildings on a land use with a recipe have one), both factories of the pack among them; after
/// three populated days each factory's places and dock are proven, none rejected, its entrance
/// valid and its ways inside its lot; workers park on the factories' places; trucks hold the
/// docks, inputs arrive and outputs leave; a save and a load continue as the running game with
/// the same bytes saved; and the whole runs alike on one worker and on eight.
#[test]
fn a_painted_town_keeps_its_factories_on_generated_plots_and_supplies_them() {
    let one = in_pool(1, || run(72, 6));
    let eight = in_pool(8, || run(72, 6));
    eprintln!(
        "P13G2 town: factories {:?}; most cars parked on them at an hour {}; trucks at docks \
         {:?}; inputs delivered {:?}; outputs taken {:?}",
        one.factories, one.parked, one.dock_trucks, one.inputs, one.outputs
    );
    for asset in FACTORIES {
        assert!(
            one.factories.iter().any(|(a, ..)| a == asset),
            "{asset} on a generated plot"
        );
    }
    for (asset, places, docks) in &one.factories {
        assert!(*places > 0, "{asset}: places");
        assert_eq!(*docks, 1, "{asset}: its dock published");
    }
    assert!(
        one.parked > 0,
        "workers park on the factories' generated places"
    );
    for asset in FACTORIES {
        assert!(
            one.dock_trucks.get(asset).is_some_and(|&n| n > 0),
            "{asset}: trucks at its dock"
        );
        assert!(
            one.inputs.get(asset).is_some_and(|&n| n > 0),
            "{asset}: its inputs"
        );
        assert!(
            one.outputs.get(asset).is_some_and(|&n| n > 0),
            "{asset}: its outputs"
        );
    }
    assert_eq!(one, eight, "1 and 8 workers");
}

// On a street zoned for shops from the seam at `x = 0` eastwards, the free shop parcel nearest
// the seam whose single plot takes `asset` (across the 5 mm seam from the land west of it, so no
// line is shared exactly: the border's `YARD_SHARE_M` rule holds it): its slot and polygon.
fn shop_at_the_seam(core: &SimCore, asset: &str) -> Option<(ParcelSlot, Vec<[i64; 2]>)> {
    at_the_seam(core, asset, LandUse::CommercialLow)
}

/// Round P13g2 with round P13d's border: a factory on a generated (joined) plot lays the low
/// hedge on its plot's border by the house's path, open where its aisle's and its truck lane's
/// paving crosses the street row; one hedge on a line a factory shares with a factory (side by
/// side on a street zoned for industry, each on the plot the book gives it) and with a shop
/// across the land uses' 5 mm seam (a street zoned half industry, half shops), in both orders of
/// building and removal; the records and the hedge the same after a save and a load.
#[test]
fn a_factory_keeps_one_hedge_on_each_line_it_shares_with_a_factory_or_a_shop() {
    use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::KIOSK;
    let [machinery, food] = FACTORIES;
    let at = [0.0, 30.0];
    for (first, second) in [(machinery, food), (food, machinery)] {
        let short = |id: &'static str| id.rsplit('.').next().unwrap_or(id);
        let name = format!("{} then {}", short(first), short(second));
        let mut core = street_zoned(&[(LandUse::IndustrialLow, -75.0, 75.0)]);
        let (slot, a) = picked(&core, first, LandUse::IndustrialLow, at).expect("the first");
        let (one, _) = build(&mut core, slot, &format!("{name}: built the first"));
        let (slot, b) = picked(&core, second, LandUse::IndustrialLow, at).expect("the second");
        assert!(shares(&a, &b), "{name}: the plots share a line");
        let (two, shared) = build(&mut core, slot, &format!("{name}: built the second"));
        assert!(shared > 0, "{name}: a hedge on the shared line");
        save_and_remove(&mut core, &[one, two], &name);
    }
    // industry from -60 to 0 m (as wide as the machinery factory's plot) and shops from 0 to 75
    // m: a factory and a kiosk across the land uses' 5 mm seam (20.3), the factory on the plot
    // the book gives it, the kiosk on the shop
    // parcel nearest the seam beside it; built in both orders on the same land
    let zoned = || {
        street_zoned(&[
            (LandUse::IndustrialLow, -60.0, 0.0),
            (LandUse::CommercialLow, 0.0, 75.0),
        ])
    };
    let industry = [-30.0, 30.0];
    for factory_first in [true, false] {
        let name = format!("seam, the factory first {factory_first}");
        let mut core = zoned();
        let (factory, plot) =
            picked(&core, machinery, LandUse::IndustrialLow, industry).expect("the factory's plot");
        let (shop, at_seam) = shop_at_the_seam(&core, KIOSK).expect("a shop beside it");
        // the two plots 5 mm apart across the seam, along its whole length
        let reach = |p: &[[i64; 2]], f: fn(i64, i64) -> i64| p.iter().map(|q| q[0]).reduce(f);
        assert_eq!(
            reach(&plot, i64::max),
            Some(-5),
            "{name}: the factory at the seam"
        );
        assert_eq!(
            reach(&at_seam, i64::min),
            Some(0),
            "{name}: the shop at the seam"
        );
        let handles = if factory_first {
            let (one, _) = build(&mut core, factory, &format!("{name}: the factory"));
            let (shop, again) = shop_at_the_seam(&core, KIOSK).expect("the shop again");
            assert_eq!(again, at_seam, "{name}: the same parcel");
            let (two, _) = build(&mut core, shop, &format!("{name}: the shop"));
            [one, two]
        } else {
            let (one, _) = build(&mut core, shop, &format!("{name}: the shop"));
            let (factory, again) = picked(&core, machinery, LandUse::IndustrialLow, industry)
                .expect("the factory's plot again");
            assert_eq!(again, plot, "{name}: the same plot");
            let (two, _) = build(&mut core, factory, &format!("{name}: the factory"));
            [one, two]
        };
        save_and_remove(&mut core, &handles, &name);
    }
}

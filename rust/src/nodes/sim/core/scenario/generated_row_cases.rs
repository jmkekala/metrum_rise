// SPDX-License-Identifier: GPL-3.0-or-later

//! Row houses on generated plots in the running game (`PARCEL-13` round P13r2,
//! `docs/parcels.md` section 21.4a): the painted town grows its row houses on generated plots
//! (joined plots of house land), every row house of the packs (the Kuopio pack's two in the old
//! form of the manifest, the doors pack's in the new) set on residential-medium land where the
//! draw would not pick it, residents park in the court and walk in by the main door, and the town
//! runs alike on one worker and on eight, after a save and a load in the middle; the border on a
//! row's joined plot beside another row and beside a house across the land uses' seam, in both
//! build orders.

use super::border_cases::check_borders;
use super::generated_industry_cases::{
    at_the_seam, build, save_and_remove, shares, slot_on, street_zoned, with_food_factory,
};
use super::generated_plot_cases::{generated, in_pool, parked_on, plot_products};
use super::generated_shop_cases::force_on;
use super::parcel_cases::{hour_hash, run_hours};
use super::parcel_save_cases::{continue_alike, saved_and_loaded};
use super::*;
use crate::simulation::buildings::allocator::{DOORS_ROW, ROW_2, ROWS};
use crate::simulation::buildings::allocator::{check_row, row_entries};
use crate::simulation::parcels::land_use::LandUse;

// What one run gives: the hour hashes, the row houses on generated plots at the end (asset,
// places, the form's byte), the most cars parked on their places at an hour's end and the
// households living in them at the end.
#[derive(Debug, PartialEq)]
struct Run {
    hashes: Vec<u64>,
    rows: Vec<(String, usize, u8)>,
    parked: usize,
    households: usize,
}

// The row houses of the town: every building of a row asset.
fn rows(core: &SimCore) -> Vec<usize> {
    (core.allocator.buildings.iter().enumerate())
        .filter(|(_, b)| ROWS.contains(&b.asset_id.as_str()))
        .map(|(index, _)| index)
        .collect()
}

// The painted town with the row houses' registry (the frozen stock with its kiosk, the Kuopio
// pack's row house 2, the doors pack) and the food factory set first (round P13g2's jobs), grown
// 12 hours, every row house of the packs not standing then set on residential-medium land, then
// `observed` hours observed (parked cars at each hour's end), a save and a load, and `after`
// hours beside the running game (`continue_alike`); at the end the borders checked, an asset
// reload (rebuild path 3) and every row house checked (`check_row`).
fn run(observed: u32, after: u32) -> Run {
    let mut town = GrowthScenario::painted_town();
    town.core.replace_asset_registry(row_entries());
    with_food_factory(&mut town.core);
    run_hours(
        &mut town,
        12,
        |_| {},
        |core, _| {
            core.adopt_pending_cell_lots();
        },
    );
    let grown: Vec<String> = (rows(&town.core).into_iter())
        .map(|i| town.core.allocator.buildings[i].asset_id.clone())
        .collect();
    eprintln!("P13R2 town: row houses after 12 hours {grown:?}");
    for asset in ROWS {
        if !grown.iter().any(|a| a == asset) {
            force_on(&mut town.core, asset, LandUse::ResidentialMedium);
        }
    }
    let mut hashes = Vec::new();
    let mut parked = 0;
    let hour_of =
        |core: &SimCore| core.time.day_index * 24 + u32::from(core.time.minute_of_day) / 60;
    let (mut hour, mut passed) = (hour_of(&town.core), 0);
    while passed < observed {
        let core = &mut town.core;
        core.step_frame(crate::nodes::sim::core::frame::FRAME_DT_S);
        let now = hour_of(core);
        if now != hour {
            (hour, passed) = (now, passed + 1);
            core.adopt_pending_cell_lots();
            hashes.push(hour_hash(core));
            // bar P13r2-1 at every hour: a generated site exactly where a recipe serves
            let [.., on_plots] = generated(core);
            assert_eq!(on_plots, rows(core), "every row house on a generated plot");
            parked = parked.max(parked_on(core, &on_plots));
        }
    }
    let mut loaded = saved_and_loaded(&mut town.core, "p13r2");
    continue_alike(&mut town.core, &mut loaded, after, "p13r2", true);
    let core = &mut town.core;
    hashes.push(hour_hash(core));
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.publish_parking_sites();
    let [.., indices] = generated(core);
    check_borders(core, "the row houses' town");
    // rebuild path 3: an asset reload makes every row house's plots again at registration, and
    // its pose, site, entrance and way again, to the bit
    let before = plot_products(core, &indices);
    core.replace_asset_registry(row_entries());
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.publish_parking_sites();
    assert_eq!(generated(core)[3], indices, "the reload");
    assert_eq!(plot_products(core, &indices), before, "the reload");
    let mut out = Vec::new();
    let mut households = 0;
    for index in indices {
        let b = &core.allocator.buildings[index];
        let (asset, byte) = (b.asset_id.clone(), b.plot_choice.unwrap().byte());
        households += b.occupancy as usize;
        let (places, _) = check_row(core, index, &asset);
        // the walkers' way from the main door along the front path and down the court's aisle
        assert!(
            core.allocator.walk_ways.way(index).len() >= 4,
            "{asset}: a walked way"
        );
        out.push((asset, places, byte));
    }
    out.sort();
    Run {
        hashes,
        rows: out,
        parked,
        households,
    }
}

/// Bars P13r2-1 and P13r2-3: the painted town's row houses stand on generated plots (only
/// buildings on a land use with a recipe have one), every row house of the packs among them,
/// the old form and the new; after a populated day each row house's places are proven, none
/// rejected, its entrance valid, its ways inside its lot and every place's way to the main door;
/// residents park in the courts; a save and a load continue as the running game with the same
/// bytes saved; and the whole runs alike on one worker and on eight.
#[test]
fn a_painted_town_keeps_its_row_houses_on_generated_plots() {
    let one = in_pool(1, || run(24, 6));
    let eight = in_pool(8, || run(24, 6));
    eprintln!(
        "P13R2 town: row houses {:?}; most cars parked on them at an hour {}; households in \
         them {}",
        one.rows, one.parked, one.households
    );
    for asset in ROWS {
        assert!(
            one.rows.iter().any(|(a, ..)| a == asset),
            "{asset} on a generated plot"
        );
    }
    for (asset, places, _) in &one.rows {
        let want = if asset == ROW_2 { 4 } else { 6 };
        assert_eq!(*places, want, "{asset}: one place a household");
    }
    assert!(one.households > 0, "households live in the row houses");
    assert!(one.parked > 0, "residents park in the row houses' courts");
    assert_eq!(one, eight, "1 and 8 workers");
}

// The plot growth gives the row house `asset` at a free parcel of the block holding `(0, 30)`
// (that parcel or the joined plot it starts, `free_land_plot`) whose polygon shares a line with
// `plot` (any, for an empty `plot`), the parcels in their keys' order, resolved and not placed:
// the book's own pick for the request may leave a parcel between two joined plots.
fn beside(
    core: &SimCore,
    asset: &str,
    plot: &[[i64; 2]],
) -> Option<(
    crate::simulation::buildings::allocator::ParcelSlot,
    Vec<[i64; 2]>,
)> {
    use crate::simulation::buildings::allocator::{free_land_plot, parcel_need};
    let need = parcel_need(
        core.allocator.registry.get(asset)?,
        LandUse::ResidentialMedium,
    )?;
    let block = crate::simulation::parcels::book::tests::block_at(core, 0.0, 30.0);
    let keys = core.parcels.free_block(block)?.keys.clone();
    let mut scratch = Default::default();
    keys.into_iter().find_map(|key| {
        let land = free_land_plot(&core.parcels, key, &need.rect(), &mut scratch)?;
        slot_on(core, asset, land).filter(|(_, polygon)| plot.is_empty() || shares(plot, polygon))
    })
}

/// Round P13r2 with round P13d's border: a row house on a generated (joined) plot lays the low
/// hedge on its plot's border by the house's path, open where its aisle's paving crosses the
/// street row; one hedge on a line a row shares with a row (side by side on a street zoned for
/// row houses, each on a joined plot) and with a house across the land uses' seam (a street
/// zoned row houses, then houses: one cut, the line shared exactly), in both orders of building
/// and removal;
/// the records and the hedge the same after a save and a load.
#[test]
fn a_row_house_keeps_one_hedge_on_each_line_it_shares_with_a_row_or_a_house() {
    use crate::simulation::buildings::allocator::parcel_slot_tests::{HOUSE, ROW};
    let zoned = |lands: &[(LandUse, f32, f32)]| {
        let mut core = street_zoned(lands);
        core.replace_asset_registry(row_entries());
        core
    };
    for (first, second) in [(ROW, ROW_2), (ROW_2, DOORS_ROW)] {
        for (first, second) in [(first, second), (second, first)] {
            let short = |id: &str| id.rsplit(':').next().unwrap_or(id).to_owned();
            let name = format!("{} then {}", short(first), short(second));
            let mut core = zoned(&[(LandUse::ResidentialMedium, -78.0, 6.0)]);
            let (slot, a) = beside(&core, first, &[]).expect("the first");
            let (one, _) = build(&mut core, slot, &format!("{name}: built the first"));
            let (slot, b) = beside(&core, second, &a).expect("the second beside the first");
            assert!(shares(&a, &b), "{name}: the plots share a line");
            let (two, shared) = build(&mut core, slot, &format!("{name}: built the second"));
            assert!(shared > 0, "{name}: a hedge on the shared line");
            save_and_remove(&mut core, &[one, two], &name);
        }
    }
    // row houses from -42 to 0 m and houses from 0 to 75 m: a row and a house side by side
    // across the land uses' seam, the row on the joined plot, the house on the house parcel
    // nearest the seam beside it; built in both orders on the same land
    let lands = [
        (LandUse::ResidentialMedium, -42.0, 0.0),
        (LandUse::ResidentialLow, 0.0, 75.0),
    ];
    for row_first in [true, false] {
        let name = format!("seam, the row first {row_first}");
        let mut core = zoned(&lands);
        let (row, plot) = beside(&core, ROW, &[]).expect("the row's plot");
        let house_at = |core: &SimCore| at_the_seam(core, HOUSE, LandUse::ResidentialLow);
        let (house, seam) = house_at(&core).expect("a house beside it");
        // residential low and medium share the houses' cut (section 5): one cut, each parcel's
        // land use its frontage's majority (20.3), so the row's joined plot and the house's
        // parcel share a line exactly, where the cut put the seam
        assert!(
            shares(&plot, &seam),
            "{name}: the row and the house share a line"
        );
        let handles = if row_first {
            let (one, _) = build(&mut core, row, &format!("{name}: the row"));
            let (house, again) = house_at(&core).expect("the house again");
            assert_eq!(again, seam, "{name}: the same parcel");
            let (two, _) = build(&mut core, house, &format!("{name}: the house"));
            [one, two]
        } else {
            let (one, _) = build(&mut core, house, &format!("{name}: the house"));
            let (row, again) = beside(&core, ROW, &[]).expect("the row's plot again");
            assert_eq!(again, plot, "{name}: the same plot");
            let (two, _) = build(&mut core, row, &format!("{name}: the row"));
            [one, two]
        };
        save_and_remove(&mut core, &handles, &name);
    }
}

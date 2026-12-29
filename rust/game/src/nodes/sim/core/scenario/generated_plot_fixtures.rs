// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `generated_plot_cases` that other test modules use too.

use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::LandKind;
use crate::simulation::economy::definitions::{stand_on_test_economy, test_economy};
use crate::simulation::parcels::plot::Recipe;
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

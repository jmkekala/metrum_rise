// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `yard_prop_cases` that other test modules use too.

use crate::assets::AssetManifest;
use crate::nodes::sim::core::lot_fences::{FENCE_STRIDE, YARD_PIECE_BASE};
use crate::nodes::sim::core::scenario::GrowthScenario;
use crate::nodes::sim::core::scenario::parcel_fixtures::{hour_hash, run_hours};
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::parcels::plot::AssetPlots;
use crate::simulation::parcels::plot::yard_props::YardPlan;

macro_rules! yard_pack {
    ($($id:literal),* $(,)?) => {
        [$(($id, include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/tests/mods/yard-props/assets/",
            $id,
            "/asset.toml"
        )))),*]
    };
}

// The yard props' test pack's manifests.
pub(super) const YARD_PACK: [(&str, &str); 4] = yard_pack!(
    "prop.yard.grillikatos",
    "prop.yard.leikkimokki",
    "prop.yard.pihakeinu",
    "prop.yard.trampoliini",
);

/// Registers the yard props' test pack beside the core's assets.
pub(super) fn with_yard_props(core: &mut SimCore) {
    for (_, text) in YARD_PACK {
        let manifest: AssetManifest = text.parse().unwrap();
        core.allocator
            .registry
            .register("yard-props", manifest, String::new());
    }
    assert_eq!(core.allocator.registry.yard_prop_ids().count(), 4);
}

// Every house's props by parcel: (parcel, generation, plan), comparable across a save and a
// load, a reload or another pool.
pub(super) fn props(core: &SimCore) -> Vec<(u64, u32, YardPlan)> {
    let mut out: Vec<_> = (core.lot_fences.yards.iter())
        .map(|(&k, y)| (k, y.generation, y.plan))
        .collect();
    out.sort_by_key(|p| p.0);
    out
}

// The yard props' rows of every chunk, as bits, sorted (the rows built first).
pub(super) fn prop_rows(core: &mut SimCore) -> Vec<Vec<u32>> {
    while core.lot_fences.has_dirty() {
        core.build_lot_fences();
    }
    let mut rows: Vec<Vec<u32>> = (core.lot_fences.publication().chunks.values())
        .flat_map(|c| {
            (c.rows().chunks(FENCE_STRIDE))
                .filter(|r| r[12] >= YARD_PIECE_BASE)
                .map(|r| r.iter().map(|v| v.to_bits()).collect())
                .collect::<Vec<_>>()
        })
        .collect();
    rows.sort();
    rows
}

// The houses on generated plots of the house recipe: (index, built id).
pub(super) fn houses(core: &SimCore) -> Vec<(usize, u64)> {
    (0..core.allocator.buildings.len())
        .filter_map(|i| {
            let b = &core.allocator.buildings[i];
            let LandKind::Built(id) = LandId::from_raw(b.parcel_id.raw()).kind() else {
                return None;
            };
            let site = core.allocator.site_of(i)?;
            let plots = site.asset.plots.as_ref()?.as_ref().ok()?;
            (site.is_generated() && matches!(**plots, AssetPlots::House(_))).then_some((i, id))
        })
        .collect()
}

// The painted town grown `hours` hours, with the yard props' pack or not.
pub(super) fn town(hours: u32, yard: bool) -> (GrowthScenario, Vec<u64>) {
    let mut town = GrowthScenario::starter_town();
    if yard {
        with_yard_props(&mut town.core);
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
    town.core.adopt_book_and_seal_take();
    town.core.publish_pending_building_site_changes();
    (town, hashes)
}

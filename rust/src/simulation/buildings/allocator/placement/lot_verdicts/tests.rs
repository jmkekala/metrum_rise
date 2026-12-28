// SPDX-License-Identifier: GPL-3.0-or-later

//! A lot's verdict in the lot query (`PARCEL-11` round T3, `docs/parcels.md` section 18.3): the
//! reason a free lot or free parcel stays empty is its first candidate's refusal.

use super::*;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
use crate::assets::test_pack::town_entries_with_kiosk;
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::parcels::book::fixtures::fill;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::frontage::LineValue;

fn row(parcel: u64, refusal: Option<&str>) -> LotVerdict {
    LotVerdict {
        parcel,
        asset: String::new(),
        refusal: refusal.map(str::to_owned),
        support_m: 0.0,
        lot_refusal: None,
    }
}

#[test]
fn a_lots_verdict_is_its_first_refusal_unless_a_candidate_stands() {
    let mut rows = vec![
        row(1, Some("nofit")),
        row(1, None),
        row(2, Some("WallsOnRoad")),
        row(2, Some("SetbackRampTooSteep")),
        row(3, None),
    ];
    set_lot_refusals(&mut rows);
    let lots: Vec<_> = rows.iter().map(|r| r.lot_refusal.as_deref()).collect();
    assert_eq!(
        lots,
        [None, None, Some("WallsOnRoad"), Some("WallsOnRoad"), None]
    );
}

// The free house parcels north of the `TERRAIN-82` hillside street, on ground rising `across`
// behind it: each with its verdict rows from the query.
fn free_house_parcels(across: f32) -> Vec<LotVerdict> {
    let mut core: SimCore =
        blank_world(|core| plane(core, godot::prelude::Vector2::new(0.0, across)));
    core.replace_asset_registry(town_entries_with_kiosk().unwrap_or_else(|e| panic!("{e}")));
    add_street(
        &mut core,
        &[
            godot::prelude::Vector2::new(-80.0, 0.0),
            godot::prelude::Vector2::new(80.0, 0.0),
        ],
    )
    .unwrap();
    core.adopt_book_and_seal_take();
    fill(&mut core, LineValue::Land(LandUse::ResidentialLow), 40.0, 30.0);
    core.adopt_book_and_seal_take();
    let catalog = core.demand.shared_runtime_catalog();
    let env = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: Some(&core.parcels),
    };
    let rows = core
        .allocator
        .lot_verdicts(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
    (rows.into_iter())
        .filter(|r| matches!(LandId::from_raw(r.parcel).kind(), LandKind::Free(_)))
        .collect()
}

/// A free parcel no house takes, on ground too steep across, shows why: its first house's
/// refusal on every row; on the flat its houses stand and it shows none.
#[test]
fn a_free_parcel_too_steep_shows_its_first_houses_refusal() {
    let flat = free_house_parcels(0.0);
    assert!(!flat.is_empty());
    assert!(
        flat.iter()
            .any(|r| r.refusal.is_none() && r.lot_refusal.is_none())
    );
    let steep = free_house_parcels(0.45);
    assert!(!steep.is_empty());
    for r in &steep {
        let first = steep.iter().find(|f| f.parcel == r.parcel).unwrap();
        if steep
            .iter()
            .filter(|f| f.parcel == r.parcel)
            .all(|f| f.refusal.is_some())
        {
            assert_eq!(r.lot_refusal, first.refusal, "{}", r.parcel);
        } else {
            assert_eq!(r.lot_refusal, None);
        }
    }
    let refused = steep.iter().filter(|r| r.lot_refusal.is_some()).count();
    assert!(refused > 0, "no free parcel refused at 45 % across");
}

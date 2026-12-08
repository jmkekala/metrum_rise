// SPDX-License-Identifier: GPL-3.0-or-later

//! The building's manifest contract on parcels (`PARCEL-13` round P13f, `docs/parcels.md`
//! section 21.5): the test pack `kuopio-doors` (the frozen models drafted from their facts: doors,
//! loading doors, no site) grown on flat parcels of their land use, through the allocator's slot
//! and placement. A land use with a recipe takes the generated plot, proven as rounds P13c and
//! P13e2 and P13g2 prove theirs (`check_generated_plot`); a land use without one (the row
//! house's) stands without a site of its own.

use super::plot_tests::{check_generated_plot, place_generated};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{DOORS_PACK, doors_entries, town_entries_with_kiosk};
use crate::simulation::parcels::book::tests::fill;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use godot::prelude::Vector2;

// The doors pack's assets that grow, with the land use each grows on.
const GROWN: [(&str, LandUse); 8] = [
    ("building.residential.house_1", LandUse::ResidentialLow),
    (
        "building.residential.rowhouse_1",
        LandUse::ResidentialMedium,
    ),
    ("building.commercial.kiosk_1", LandUse::CommercialLow),
    ("building.commercial.barber_1", LandUse::CommercialLow),
    ("building.commercial.pharmacy_1", LandUse::CommercialLow),
    (
        "building.commercial.grocery_store_1",
        LandUse::CommercialLow,
    ),
    (
        "building.industrial.machinery_factory_1",
        LandUse::IndustrialLow,
    ),
    (
        "building.industrial.food_processing_factory_1",
        LandUse::IndustrialLow,
    ),
];

// The hillside fixture's flat street (`tests.rs` `slope_street`) with the frozen stock and the
// doors pack registered, the land north of it painted `land_use`.
fn doors_street(land_use: LandUse) -> SimCore {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
    let mut core = blank_world(|core| plane(core, Vector2::ZERO));
    let mut entries = town_entries_with_kiosk().unwrap();
    entries.extend(doors_entries().unwrap());
    core.replace_asset_registry(entries);
    add_street(
        &mut core,
        &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)],
    )
    .unwrap();
    core.adopt_pending_cell_lots();
    fill(&mut core, LineValue::Land(land_use), 40.0, 30.0);
    core
}

/// Bars P13f-2 and P13f-3: every grown asset of the doors pack stands on a flat parcel of its
/// land use. With a recipe (houses, shops, factories) on its generated plot: every place and dock
/// proven, the entrance valid, the ways in the lot; the pharmacy (no vehicle door in its facts)
/// without a dock, so its deliveries take the kerb stop, the grocery with the dock at its
/// recessed loading door and each factory with the dock at its side loading door. Without one
/// (the row house) on no site of its own, its entrance on the street.
#[test]
fn the_doors_pack_grows_on_parcels() {
    let mut found = Vec::new();
    for (asset, land_use) in GROWN {
        let id = format!("{DOORS_PACK}:{asset}");
        let mut core = doors_street(land_use);
        let index = place_generated(&mut core, &id, land_use, Default::default())
            .unwrap_or_else(|why| panic!("{id}: {why}"));
        let site = core.allocator.site_of(index).unwrap();
        let docks = crate::simulation::parking::lots::dock_anchor_count(&site.anchors);
        if site.is_generated() {
            let places = check_generated_plot(&core, index, &id);
            found.push((asset, places, docks));
            continue;
        }
        assert!(
            !matches!(
                land_use,
                LandUse::ResidentialLow | LandUse::CommercialLow | LandUse::IndustrialLow
            ),
            "{id}: a land use with a recipe takes the generated plot"
        );
        assert!(
            site.anchors
                .iter()
                .all(|a| a.anchor_type == crate::assets::AnchorType::Entrance
                    || a.anchor_type == crate::assets::AnchorType::LoadingDoor),
            "{id}: no site"
        );
        let entrance = &core.allocator.entrances[index];
        let b = &core.allocator.buildings[index];
        assert_eq!(
            (entrance.edge_idx, entrance.side),
            (b.edge_idx, b.side),
            "{id}"
        );
        found.push((asset, 0, docks));
    }
    eprintln!("P13F doors pack on parcels: {found:?}");
    let want = [
        ("building.residential.house_1", 1, 0),
        ("building.residential.rowhouse_1", 0, 0),
        ("building.commercial.kiosk_1", 2, 0),
        ("building.commercial.barber_1", 4, 0),
        ("building.commercial.pharmacy_1", 6, 0),
        ("building.commercial.grocery_store_1", 15, 1),
        ("building.industrial.machinery_factory_1", 4, 1),
        ("building.industrial.food_processing_factory_1", 10, 1),
    ];
    assert_eq!(found, want);
}

/// What a cell lot does with an asset of the new form (bar P13f-3's question): it stands on its
/// zoning lot as an asset without an authored site stands today (the kiosk's places, the row
/// house's), its door on the street, no Driveway, place or dock: its cars at the kerb and its
/// deliveries at the kerb stop. So no asset of the new form is offered on parcels only.
#[test]
fn the_doors_pack_stands_on_cell_lots_without_a_site() {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, place_kind_at, plane};
    for (asset, _) in GROWN {
        let id = format!("{DOORS_PACK}:{asset}");
        let mut core = blank_world(|core| plane(core, Vector2::ZERO));
        let mut entries = town_entries_with_kiosk().unwrap();
        entries.extend(doors_entries().unwrap());
        core.replace_asset_registry(entries);
        add_street(
            &mut core,
            &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)],
        )
        .unwrap();
        core.adopt_pending_cell_lots();
        let tangent = super::super::super::BuildingAllocator::sample_tangent_on_edge(
            &core.region_graph,
            0,
            0.5,
        );
        let side = if tangent.x > 0.0 { -1.0 } else { 1.0 };
        let index = place_kind_at(&mut core, &id, 0, 0.0, side, None)
            .unwrap_or_else(|why| panic!("{id}: {why}"));
        let site = core.allocator.site_of(index).unwrap();
        assert!(
            !site.is_generated(),
            "{id}: a cell lot's site is the authored one"
        );
        assert!(
            site.anchors.iter().all(|a| matches!(
                a.anchor_type,
                crate::assets::AnchorType::Entrance | crate::assets::AnchorType::LoadingDoor
            )),
            "{id}"
        );
        let entrance = &core.allocator.entrances[index];
        let b = &core.allocator.buildings[index];
        assert_eq!(
            (entrance.edge_idx, entrance.side),
            (b.edge_idx, b.side),
            "{id}"
        );
    }
}

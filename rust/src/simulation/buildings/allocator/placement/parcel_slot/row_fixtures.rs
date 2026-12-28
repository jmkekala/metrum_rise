// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `row_tests` that other test modules use too.

use crate::assets::test_pack::{doors_entries, kuopio_rowhouse_2, town_entries_with_kiosk};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::ROW;
use crate::simulation::buildings::allocator::placement::parcel_slot::plot_fixtures::{
    check_generated_plot, in_lot,
};
use crate::simulation::parcels::plot::{PlotChoice, PlotForm, Walk};
use godot::prelude::Vector2;

/// The Kuopio pack's row house 2 (one entrance for four dwellings, the old form).
pub(crate) const ROW_2: &str = "kuopio:building.residential.rowhouse_2";

/// The doors pack's row house 1 (six entrances, one a dwelling, the new form).
pub(crate) const DOORS_ROW: &str = "kuopio-doors:building.residential.rowhouse_1";

/// Every row house the recipe is proven on.
pub(crate) const ROWS: [&str; 3] = [ROW, ROW_2, DOORS_ROW];

/// The frozen stock with its kiosk, the Kuopio pack's row house 2 and the doors pack's row house
/// (its other assets left out, so the stock's houses, shops and factories are the frozen pack's):
/// the registry of the row houses' tests.
pub(crate) fn row_entries() -> Vec<(String, crate::assets::AssetManifest, String)> {
    let mut entries = town_entries_with_kiosk().unwrap();
    entries.push(kuopio_rowhouse_2());
    let doors = doors_entries().unwrap().into_iter();
    entries.extend(doors.filter(|(pack, m, _)| m.qualified_id(pack) == DOORS_ROW));
    entries
}

/// What a row house on a generated plot must hold beyond `check_generated_plot` (round P13r2):
/// every place's stop way ends at the main entrance, bit for bit (one door a building: the door
/// the entrance cache and the walk plan know); every other entrance of the site is the asset's
/// own; the kerb stop at its door (`kerb_stop_entrance`, where a drop-off car or a delivery to a
/// home stops) stands on its road side in front of its own lot. Returns the places proven and the
/// form.
pub(crate) fn check_row(core: &SimCore, index: usize, name: &str) -> (usize, PlotForm) {
    use crate::simulation::economy::agents::tick::{DROP_OFF_KERB_INSET_M, kerb_stop_entrance};
    let places = check_generated_plot(core, index, name);
    let b = &core.allocator.buildings[index];
    let form = (b.plot_choice)
        .and_then(PlotChoice::form)
        .unwrap_or_else(|| panic!("{name}: a row's form"));
    assert_eq!(
        form.walk(),
        Walk::Own,
        "{name}: a row's court has its own gate"
    );
    let site = core.allocator.site_of(index).unwrap();
    let main = crate::simulation::buildings::allocator::main_entrance_anchor(&site.anchors)
        .expect("a main entrance");
    let door = [main.position[0], main.position[2]];
    assert_eq!(
        site.door_way.as_ref().unwrap()[0],
        door,
        "{name}: the door way's door"
    );
    for (anchor, way) in site.stop_ways.iter() {
        assert_eq!(
            *way.last().unwrap(),
            door,
            "{name}: place {anchor} walks to the main door"
        );
    }
    let entrances = (site.anchors.iter())
        .filter(|a| a.anchor_type == crate::assets::AnchorType::Entrance)
        .count();
    assert_eq!(
        entrances,
        site.asset.manifest.entrances().count(),
        "{name}: the entrances"
    );
    // the kerb stop: on the door's road and side, its foot on the road within the lot's front
    let entrance = &core.allocator.entrances[index];
    let stop = kerb_stop_entrance(entrance, &core.region_graph, DROP_OFF_KERB_INSET_M)
        .unwrap_or_else(|| panic!("{name}: a kerb stop"));
    assert_eq!((stop.edge_idx, stop.side), (b.edge_idx, b.side), "{name}");
    let basis = crate::simulation::buildings::allocator::building_local_xz_basis(
        b.facing_dir,
        site.asset.manifest.building_frontage_forward(),
    );
    let local = stop.door_pos - Vector2::new(b.center_x, b.center_y);
    let at = [local.dot(basis.0), local.dot(basis.1)];
    let lot = site.lot(10.0);
    // along the street within the lot (the front's axis is the asset's x here: `frontage_forward`
    // +Z for every row house of the packs)
    assert!(
        in_lot(lot, [at[0], lot.min[1]]),
        "{name}: the kerb stop {at:?} beside the lot {lot:?}"
    );
    (places, form)
}

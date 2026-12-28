// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::buildings::allocator::site_source::tests` in a whole city.

use crate::assets::Anchor;
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::site_source::Site;
use crate::simulation::core::config::WorldConfig;
use std::borrow::Cow;

// Bar P13b-2: an authored site borrows every part from its asset, and its lot is the whole
// cells rectangle every centred read made, bit for bit: the half sides, the sides, the
// centre and the reach along a frontage, for each zoning cell size the tests use.
#[test]
fn an_authored_site_borrows_its_parts_and_states_its_cell_lot() {
    let mut core = SimCore::new(WorldConfig::new(256.0, 256.0, 40.0, 10.0));
    crate::nodes::sim::core::install_town_assets(&mut core);
    let registry = &core.allocator.registry;
    let mut buildings = 0;
    for id in registry.qualified_ids() {
        let entry = registry.get(id).unwrap();
        let Some(b) = entry.manifest.building.as_ref() else {
            continue;
        };
        buildings += 1;
        let site = Site::of_asset(entry);
        let same = |part: &Cow<'_, [Anchor]>| matches!(part, Cow::Borrowed(p) if std::ptr::eq(*p, &entry.manifest.anchors[..]));
        assert!(same(&site.anchors), "{id}");
        assert!(
            matches!(site.surfaces, Cow::Borrowed(p) if std::ptr::eq(p, &entry.manifest.site_surfaces[..]))
        );
        assert!(
            matches!(site.stop_ways, Cow::Borrowed(p) if std::ptr::eq(p, &entry.stop_ways[..]))
        );
        assert!(
            matches!(site.yard_planting, Cow::Borrowed(p) if std::ptr::eq(p, &b.yard_planting[..]))
        );
        assert!(
            site.door_way
                .as_ref()
                .is_none_or(|way| matches!(way, Cow::Borrowed(_)))
        );
        assert!(
            site.yard_hedge
                .as_ref()
                .is_none_or(|yard| matches!(yard, Cow::Borrowed(_)))
        );
        for cell_m in [8.0f32, 10.0, 16.0] {
            let lot = site.lot(cell_m);
            let [w, d] = [b.lot_width_cells, b.lot_depth_cells].map(|c| c as f32 * cell_m);
            let bits = |v: [f32; 2]| v.map(f32::to_bits);
            assert_eq!(bits(lot.half_size()), bits([w * 0.5, d * 0.5]), "{id}");
            assert_eq!(bits(lot.size()), bits([w, d]), "{id}");
            assert_eq!(lot.centre(), [0.0, 0.0]);
            for dir in [[0.0f32, 1.0], [1.0, 0.0], [0.0, -1.0], [-0.6, 0.8]] {
                let reach = dir[0].abs() * (w * 0.5) + dir[1].abs() * (d * 0.5);
                assert_eq!(lot.reach(dir).to_bits(), reach.to_bits(), "{id} {dir:?}");
            }
        }
    }
    assert!(buildings > 0);
}

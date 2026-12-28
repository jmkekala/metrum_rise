// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::buildings::allocator::placement::lot_verdicts::cause::tests` in a whole city.

use crate::nodes::sim::city_tests::parcel_slot::fixtures::painted_town;
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::buildings::allocator::placement::feasibility::BuildingSiteEnvironment;

/// On the painted town (blocks of houses, row houses, shops and industry): the causes are
/// the free-land rows' in order, the verdicts unchanged; a `noplot` is a need that fits its
/// parcel alone nowhere, with what the parcel offers below the want; a candidate that stands
/// names its plot; and the joined plot a row stands on is the one its parcel names in the
/// block's order (round NP2), the picked one first, sound and holding the rectangle.
#[test]
fn a_refused_candidate_carries_its_step_and_its_numbers() {
    let mut core = painted_town();
    core.adopt_book_and_seal_take();
    (core.transit_network.roadbed).compile_dirty(&core.region_graph);
    let catalog = core.demand.shared_runtime_catalog();
    let env = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: Some(&core.parcels),
    };
    let allocator = &core.allocator;
    let plain = allocator.lot_verdicts(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
    let (rows, causes) = allocator.lot_causes(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
    assert_eq!(rows, plain, "the causes change no verdict");
    let free: Vec<_> = (rows.iter())
        .filter(|r| matches!(LandId::from_raw(r.parcel).kind(), LandKind::Free(_)))
        .collect();
    assert_eq!(free.len(), causes.len());
    let (mut alone, mut joined) = (0, 0);
    for (row, cause) in free.iter().zip(&causes) {
        assert_eq!((row.parcel, &row.asset), (cause.parcel, &cause.asset));
        assert_eq!(cause.parcels.first(), Some(&row.parcel), "{cause:?}");
        match row.refusal.as_deref() {
            None => {
                assert_eq!(cause.step, "", "{cause:?}");
                joined += usize::from(cause.parcels.len() > 1);
            }
            Some("noplot") => {
                assert!(cause.step.starts_with("alone_"), "{cause:?}");
                let fit = cause.fit.as_ref().expect("a noplot's numbers");
                let [w, d] = cause.want_mm;
                // the parcel alone fails the placement's fit: a generated plot's along one
                // street (round NP2), an authored site's at the street
                let land_use = core.parcels.free_parcel(row.parcel).and_then(|f| f.land_use);
                let (widest, deepest) = if land_use.is_some_and(crate::simulation::buildings::allocator::placement::parcel_slot::has_recipe) {
                    (fit.street_widest_mm, fit.street_deepest_mm)
                } else {
                    (fit.widest_mm, fit.deepest_mm)
                };
                assert!(widest < w && deepest < d, "{cause:?}");
                assert!(fit.street_widest_mm <= fit.widest_mm, "{cause:?}");
                assert_eq!(cause.pick.is_some(), cause.step == "alone_pick_elsewhere");
                let begins_here =
                    (cause.pick.as_ref()).is_some_and(|pick| pick.first() == Some(&row.parcel));
                assert!(!begins_here, "{cause:?}");
                alone += 1;
            }
            Some(_) => assert!(!cause.step.is_empty(), "{cause:?}"),
        }
    }
    assert!(
        alone > 0 && joined > 0,
        "{alone} noplot rows, {joined} on joined plots"
    );
    let joins = allocator.join_verdicts(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
    assert!(joins.iter().any(|j| j.picked && j.refusal.is_none()));
    for join in &joins {
        assert!(join.parcels.len() > 1, "{join:?}");
        assert!(!join.picked || (join.fits && join.sound), "{join:?}");
        // the placement's fit (round NP2): a generated plot's along one street
        let widest = if crate::simulation::buildings::allocator::placement::parcel_slot::has_recipe(join.land_use) {
            join.fit.street_widest_mm
        } else {
            join.fit.widest_mm
        };
        assert_eq!(join.fits, widest >= join.want_mm[0], "{join:?}");
        assert_eq!(join.picked, join.order == Some(0), "{join:?}");
    }
    // a row on a joined plot stands on the plot its parcel names in the block's order for
    // its asset (round NP2), with that plot's verdict
    for (row, cause) in free.iter().zip(&causes) {
        if cause.parcels.len() > 1 {
            let mut parcels = cause.parcels.clone();
            parcels.sort_unstable();
            let named = (joins.iter()).find(|j| {
                let mut theirs = j.parcels.clone();
                theirs.sort_unstable();
                j.asset == row.asset && j.name == Some(row.parcel) && theirs == parcels
            });
            let named = named.unwrap_or_else(|| panic!("{cause:?}"));
            assert_eq!(named.refusal, row.refusal);
        }
    }
}

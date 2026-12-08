// SPDX-License-Identifier: GPL-3.0-or-later

//! Houses on generated plots (`PARCEL-13` round P13c, `docs/parcels.md` section 21.12): every
//! house of the frozen test pack placed on a residential-low parcel, on both drive sides its
//! door allows, flat and on the hillside fixture's grades up to the limit recorded for it; each
//! place proven by the game's lot proof, the entrance valid, the walk and the stop ways inside
//! the lot.

use super::tests::{HOUSE, HOUSE_LEFT, HOUSE_RIGHT, slope_street};
use super::{ParcelSlotRejection, parcel_need};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{LandKind, LotRect};
use crate::simulation::parcels::book::tests::block_at;
use crate::simulation::parcels::joined::PlotRequest;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::{DoorFace, DriveSide};
use godot::prelude::Vector2;

const HOUSE_2: &str = "kuopio-test:building.residential.house_1_level_2";
const HOUSE_LEFT_2: &str = "kuopio-test:building.residential.house_1_left_level_2";
const HOUSE_RIGHT_2: &str = "kuopio-test:building.residential.house_1_right_level_2";

/// Every house of the frozen test pack.
const HOUSES: [&str; 6] = [
    HOUSE,
    HOUSE_2,
    HOUSE_LEFT,
    HOUSE_LEFT_2,
    HOUSE_RIGHT,
    HOUSE_RIGHT_2,
];

// The drive sides a house's door allows (21.3 step 2, rule (i)): its door's side for a side
// door, both for a front door.
fn sides_of(core: &SimCore, asset: &str) -> Vec<DriveSide> {
    let entry = core.allocator.registry.get(asset).unwrap();
    let Some(Ok(plots)) = entry.plots.as_ref() else {
        panic!("{asset}: plots");
    };
    let crate::simulation::parcels::plot::AssetPlots::House(house) = &**plots else {
        panic!("{asset}: a house");
    };
    match house.inputs.face() {
        DoorFace::Front => vec![DriveSide::Right, DriveSide::Left],
        DoorFace::Right => vec![DriveSide::Right],
        DoorFace::Left => vec![DriveSide::Left],
    }
}

// Places the house `asset` with its drive on `side` on the parcel the book picks for its recipe
// rectangle in the block of the slope street (`slope_street`), through the allocator's slot and
// placement; the building's index, or the refusal by name.
fn place_house(core: &mut SimCore, asset: &str, side: DriveSide) -> Result<usize, String> {
    place_generated(core, asset, LandUse::ResidentialLow, Some(side))
}

// Places `asset` on the parcel (or joined plot) the book picks for its recipe rectangle on
// `land_use` in the block of the slope street (`slope_street`), through the allocator's slot and
// placement, a house's drive side forced to `side` when given; the building's index, or the
// refusal by name. Shared with the shops' tests (`shop_tests.rs`, round P13e2).
pub(super) fn place_generated(
    core: &mut SimCore,
    asset: &str,
    land_use: LandUse,
    side: Option<DriveSide>,
) -> Result<usize, String> {
    core.adopt_pending_cell_lots();
    let block = block_at(core, 40.0, 30.0);
    let need = parcel_need(core.allocator.registry.get(asset).unwrap(), land_use)
        .unwrap()
        .rect();
    let book = &core.parcels;
    let plot = (book.plot_for(
        block,
        &PlotRequest::for_rect(need.width, need.depth, 0),
        land_use,
    ))
    .and_then(|plot| book.plot_to_build(block, &plot, land_use))
    .ok_or("noplot")?;
    let road_block = book.store().block(block).unwrap().clone();
    let slot = core
        .allocator
        .resolve_parcel_slot_on(
            asset,
            &plot,
            &road_block,
            (
                &core.zoning,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
            ),
            core.demand.runtime_catalog(),
            side,
        )
        .map_err(|why| match why {
            ParcelSlotRejection::Site(why) => format!("{why:?}"),
            other => format!("{other:?}"),
        })?;
    let index = core.allocator.place_on_parcel(
        &mut core.parcels,
        slot,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    core.adopt_pending_cell_lots();
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.publish_parking_sites();
    Ok(index)
}

// Whether `p` lies in `lot` within a millimetre.
pub(super) fn in_lot(lot: LotRect, p: [f32; 2]) -> bool {
    (0..2).all(|c| p[c] >= lot.min[c] - 1e-3 && p[c] <= lot.max[c] + 1e-3)
}

/// What a building on a generated plot must hold (bars P13c-1, P13c-2, P13e2-2): its site
/// generated for its plot choice, every place proven by the game's lot proof (the automatic
/// route from its Driveway) and every loading bay by its dock proof (round P13e2: a shop's
/// dock through its freight gate), no rejection, the entrance on its own road and side with
/// walking lanes, and the door way and every stop way inside the lot, which lies in its built
/// parcel. Returns the places proven.
pub(crate) fn check_generated_plot(core: &SimCore, index: usize, name: &str) -> usize {
    let b = &core.allocator.buildings[index];
    let site = core.allocator.site_of(index).expect("a registered asset");
    assert!(site.is_generated(), "{name}: a generated site");
    assert!(b.plot_choice.is_some(), "{name}: a plot choice");
    let places = (site.anchors.iter())
        .filter(|a| a.anchor_type == crate::assets::AnchorType::Parking)
        .count();
    assert!(places > 0, "{name}: places");
    let proof = crate::simulation::parking::lots::lot_proof(
        &core.allocator,
        index,
        &core.region_graph,
        &core.transit_network.roadbed,
    );
    assert!(proof.issues.is_empty(), "{name}: {:?}", proof.issues);
    assert_eq!(proof.bays.len(), places, "{name}: every place proven");
    let docks = crate::simulation::parking::lots::dock_anchor_count(&site.anchors);
    assert!(proof.dock_issues.is_empty(), "{name}: {:?}", proof.dock_issues);
    assert_eq!(proof.docks.len(), docks, "{name}: every dock proven");
    assert!(
        core.parking_rejections(index).is_empty(),
        "{name}: {:?}",
        core.parking_rejections(index)
    );
    let entrance = &core.allocator.entrances[index];
    assert_eq!(
        (entrance.edge_idx, entrance.side),
        (b.edge_idx, b.side),
        "{name}"
    );
    assert!(
        entrance.foot_lane_fwd != usize::MAX || entrance.foot_lane_bkw != usize::MAX,
        "{name}: an entrance with walking lanes"
    );
    let lot = site.lot(10.0);
    for p in site.door_way.iter().flat_map(|way| way.iter()) {
        assert!(
            in_lot(lot, *p),
            "{name}: door way point {p:?} outside {lot:?}"
        );
    }
    for (anchor, way) in site.stop_ways.iter() {
        for p in way.iter() {
            assert!(
                in_lot(lot, *p),
                "{name}: stop way {anchor} point {p:?} outside {lot:?}"
            );
        }
    }
    // the lot, placed, lies in its built parcel (within a millimetre's rounding)
    let LandKind::Built(id) = b.parcel_id.kind() else {
        panic!("{name}: a built parcel");
    };
    let record = core.parcels.built().get(id).unwrap();
    let basis = crate::simulation::buildings::allocator::building_local_xz_basis(
        b.facing_dir,
        site.asset.manifest.building_frontage_forward(),
    );
    for [x, z] in lot.inset(0.002).corners() {
        let w = Vector2::new(b.center_x, b.center_y) + basis.0 * x + basis.1 * z;
        let p = [(w.x * 1000.0).round() as i64, (w.y * 1000.0).round() as i64];
        assert!(
            crate::simulation::parcels::geom::point_in_polygon(&record.polygon, p)
                != crate::simulation::parcels::geom::Place::Outside,
            "{name}: lot corner {p:?} outside its built parcel"
        );
    }
    places
}

// A house's verdict on the slope street climbing `gradient`, its drive on `side`: `Ok` with
// its checks passed, else the refusal's name.
fn on_slope(asset: &str, gradient: Vector2, side: DriveSide) -> Result<(), String> {
    let mut core = slope_street(gradient, HOUSE);
    let index = place_house(&mut core, asset, side)?;
    check_generated_plot(&core, index, &format!("{asset} {side:?} {gradient:?}"));
    Ok(())
}

// The steepest grades (per cent) each house takes on a generated plot on each drive side its
// door allows, along the street and across it (rising and falling alike); the next grade is
// refused by the setback ramp. Found by `generated_plot_slope_record` (2026-12-08); against the
// authored lots' 14 % and 30 % (`house_1`) and 13 % and 35 % (the turned houses), section 18.3.
const LIMITS: [(&str, DriveSide, u32, u32); 8] = [
    (HOUSE, DriveSide::Right, 6, 36),
    (HOUSE, DriveSide::Left, 8, 36),
    (HOUSE_2, DriveSide::Right, 6, 36),
    (HOUSE_2, DriveSide::Left, 8, 36),
    (HOUSE_LEFT, DriveSide::Left, 18, 37),
    (HOUSE_LEFT_2, DriveSide::Left, 18, 37),
    (HOUSE_RIGHT, DriveSide::Right, 18, 37),
    (HOUSE_RIGHT_2, DriveSide::Right, 18, 37),
];

/// Bar P13c-2: every house of the pack, on both drive sides its door allows, stands on a
/// generated plot on flat ground and at its recorded limit along the street and across it
/// (rising and falling), with every place proven, a valid entrance and its ways inside the lot;
/// one grade steeper is refused.
#[test]
fn every_house_stands_on_a_generated_plot_flat_and_on_its_slopes() {
    let flat = slope_street(Vector2::ZERO, HOUSE);
    let sides: usize = HOUSES
        .iter()
        .map(|asset| sides_of(&flat, asset).len())
        .sum();
    assert_eq!(
        sides,
        LIMITS.len(),
        "every house on every side its door allows"
    );
    for (asset, side, along, across) in LIMITS {
        assert!(sides_of(&flat, asset).contains(&side), "{asset} {side:?}");
        assert_eq!(
            on_slope(asset, Vector2::ZERO, side),
            Ok(()),
            "{asset} {side:?} flat"
        );
        for (name, direction, limit) in [
            ("along", Vector2::new(1.0, 0.0), along),
            ("rising across", Vector2::new(0.0, 1.0), across),
            ("falling across", Vector2::new(0.0, -1.0), across),
        ] {
            let grade = |percent: u32| direction * (percent as f32 / 100.0);
            assert_eq!(
                on_slope(asset, grade(limit), side),
                Ok(()),
                "{asset} {side:?} {name} {limit} %"
            );
            assert_eq!(
                on_slope(asset, grade(limit + 1), side),
                Err("SetbackRampTooSteep".to_owned()),
                "{asset} {side:?} {name} {} %",
                limit + 1
            );
        }
    }
}

/// The record behind `LIMITS`: each house's steepest grade on a generated plot, per drive side,
/// along the street and rising and falling across it, by bisection over whole per cents up to
/// 50 %, with the next grade's refusal.
///
/// `$TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::plot_tests::generated_plot_slope_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-13 P13c record of the houses' slope limits on generated plots"]
fn generated_plot_slope_record() {
    let flat = slope_street(Vector2::ZERO, HOUSE);
    for asset in HOUSES {
        for side in sides_of(&flat, asset) {
            let mut line = format!("P13C slope {asset} {side:?}:");
            for (name, direction) in [
                ("along", Vector2::new(1.0, 0.0)),
                ("rising", Vector2::new(0.0, 1.0)),
                ("falling", Vector2::new(0.0, -1.0)),
            ] {
                // a grade the fixture's street itself refuses (its commit panics in
                // `slope_street`) reads as the refusal `street`: the limit then lies at or above
                // the steepest street
                let verdict = |percent: u32| {
                    let gradient = direction * (percent as f32 / 100.0);
                    std::panic::catch_unwind(|| on_slope(asset, gradient, side))
                        .unwrap_or_else(|_| Err("street".to_owned()))
                };
                // the largest whole per cent in 0..=50 that builds, the ground's verdicts being
                // monotone in the grade
                let (mut lo, mut hi) = (0u32, 51u32);
                while hi - lo > 1 {
                    let mid = (lo + hi) / 2;
                    if verdict(mid).is_ok() {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let next = verdict(lo + 1).err().unwrap_or_default();
                line += &format!(" {name} {lo} % (next: {next});");
            }
            eprintln!("{line}");
        }
    }
}

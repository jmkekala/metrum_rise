// SPDX-License-Identifier: GPL-3.0-or-later

//! Factories on generated plots (`PARCEL-13` round P13g2, `docs/parcels.md` section 21.17): both
//! factories of the frozen test pack placed on industrial land (the joined plot the book gives
//! their recipe rectangles), flat and on the hillside fixture's grades up to the limit recorded
//! for each; each place proven by the game's lot proof and the dock by its dock proof, the
//! entrance valid, the ways inside the lot; the freight gate's junction rule at growth's legality
//! test.

use super::plot_tests::{check_generated_plot, place_generated};
use super::shop_tests::junction_tally_on;
use super::tests::{FOOD, MACHINERY, slope_street};
use crate::nodes::sim::core::SimCore;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::{AssetPlots, PlotChoice};
use godot::prelude::Vector2;

/// Both factories of the frozen test pack.
const FACTORIES: [&str; 2] = [MACHINERY, FOOD];

// Places the factory `asset` on the slope street's industrial land and checks it; `Ok` with its
// places and docks, else the refusal's name.
fn on_slope(asset: &str, gradient: Vector2) -> Result<(usize, usize), String> {
    let mut core = slope_street(gradient, asset);
    let index = place_generated(&mut core, asset, LandUse::IndustrialLow, Default::default())?;
    Ok(checked(&core, index, &format!("{asset} {gradient:?}")))
}

// `check_generated_plot` on the factory `index` with the byte 0 kept; its places and docks.
fn checked(core: &SimCore, index: usize, name: &str) -> (usize, usize) {
    let places = check_generated_plot(core, index, name);
    assert_eq!(
        core.allocator.buildings[index].plot_choice,
        Some(PlotChoice::NONE),
        "{name}: a factory keeps the byte 0"
    );
    let site = core.allocator.site_of(index).unwrap();
    let docks = crate::simulation::parking::lots::dock_anchor_count(&site.anchors);
    (places, docks)
}

/// Both factories of the pack are served by the industry recipe (their plots made at
/// registration) and, placed on flat industrial land, stand on their generated plots: every
/// place proven by the lot proof, the side dock by the dock proof through its own freight gate,
/// a valid entrance and the ways inside the lot (bar P13g2-2, flat).
#[test]
fn every_factory_stands_on_a_generated_plot_flat() {
    let flat = slope_street(Vector2::ZERO, MACHINERY);
    for asset in FACTORIES {
        let entry = flat.allocator.registry.get(asset).unwrap();
        assert!(
            matches!(
                entry.plots.as_ref().map(|p| p.as_deref()),
                Some(Ok(AssetPlots::Industry(_)))
            ),
            "{asset}: the industry recipe's plot"
        );
    }
    let found: Vec<_> = (FACTORIES.iter())
        .map(|&asset| (asset, on_slope(asset, Vector2::ZERO)))
        .collect();
    eprintln!("P13G2 factories flat: {found:?}");
    for (asset, verdict) in found {
        let (places, docks) = verdict.unwrap_or_else(|why| panic!("{asset}: {why}"));
        let want = match asset {
            MACHINERY => (4, 1),
            FOOD => (10, 1),
            _ => unreachable!(),
        };
        assert_eq!((places, docks), want, "{asset}");
    }
}

// The steepest grades (per cent) each factory takes on a generated plot, along the street and
// across it (rising and falling alike); the next grade is refused by the setback ramp. Found by
// `generated_factory_slope_record` (2026-12-09); against the authored lots' (18.3, `tests.rs`):
// machinery 15 and 30, food 11 and 30. Along the street both lose most: the court's aisle and the
// truck lane are setback ramps of 3.75 m that meet the climbing road 26.25 m (machinery) and
// 33.65 m (food) apart, and one pad serves both, the docked shops' cause (`docs/parcels.md`
// 21.16 and 21.17).
const LIMITS: [(&str, u32, u32); 2] = [(MACHINERY, 2, 29), (FOOD, 1, 28)];

/// Bar P13g2-2 on slopes: both factories stand on their generated plots at their recorded
/// limits along the street and across it (rising and falling), places and dock proven, a valid
/// entrance and the ways inside the lot; one grade steeper is refused.
#[test]
fn every_factory_stands_on_its_slopes_and_is_refused_steeper() {
    for (asset, along, across) in LIMITS {
        for (name, direction, limit) in [
            ("along", Vector2::new(1.0, 0.0), along),
            ("rising across", Vector2::new(0.0, 1.0), across),
            ("falling across", Vector2::new(0.0, -1.0), across),
        ] {
            let grade = |percent: u32| direction * (percent as f32 / 100.0);
            assert!(
                on_slope(asset, grade(limit)).is_ok(),
                "{asset} {name} {limit} %"
            );
            assert_eq!(
                on_slope(asset, grade(limit + 1)),
                Err("SetbackRampTooSteep".to_owned()),
                "{asset} {name} {} %",
                limit + 1
            );
        }
    }
}

/// The record of each factory's steepest grade on a generated plot, along the street and rising
/// and falling across it, by bisection over whole per cents up to 50 %, with the next grade's
/// refusal (what limits it).
///
/// `$TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::industry_tests::generated_factory_slope_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-13 P13g2 record of the factories' slope limits on generated plots"]
fn generated_factory_slope_record() {
    for asset in FACTORIES {
        let mut line = format!("P13G2 slope {asset}:");
        for (name, direction) in [
            ("along", Vector2::new(1.0, 0.0)),
            ("rising", Vector2::new(0.0, 1.0)),
            ("falling", Vector2::new(0.0, -1.0)),
        ] {
            let verdict = |percent: u32| on_slope(asset, direction * (percent as f32 / 100.0));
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

/// Bar P13g2-2, the freight junction rule (`ZONE-23`) at growth's legality test: on the grid
/// town's industrial land and on industrial corners, a factory whose freight gate's kerb cut
/// would reach into a junction mouth is refused that land (`DrivewayAtJunction`) and every other
/// pose's gate is clear (`junction_tally_on`).
#[test]
fn a_factory_takes_no_land_whose_gate_falls_in_a_junction_mouth() {
    let grid = junction_tally_on(
        &super::tests::painted_town(),
        LandUse::IndustrialLow,
        &FACTORIES,
    );
    eprintln!("P13G2 junction (asset, poses, refused at the junction, placed): grid {grid:?}");
    assert!(grid.iter().all(|&(_, poses, _, _)| poses > 0));
    // a corner: the street of `slope_street` and a cross street through it at `x`, the four
    // blocks around the junction painted for industry
    for x in [0.0f32, 10.0, 25.0] {
        use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
        use crate::simulation::parcels::book::tests::fill;
        use crate::simulation::parcels::frontage::LineValue;
        let mut core = blank_world(|core| plane(core, Vector2::ZERO));
        super::tests::install_stock(&mut core);
        for street in [
            [Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)],
            [Vector2::new(x, -80.0), Vector2::new(x, 80.0)],
        ] {
            add_street(&mut core, &street).expect("the street");
            core.adopt_pending_cell_lots();
        }
        for (dx, dz) in [(30.0, 30.0), (-30.0, 30.0), (30.0, -30.0), (-30.0, -30.0)] {
            fill(
                &mut core,
                LineValue::Land(LandUse::IndustrialLow),
                x + dx,
                dz,
            );
        }
        core.adopt_pending_cell_lots();
        let corner = junction_tally_on(&core, LandUse::IndustrialLow, &FACTORIES);
        eprintln!("P13G2 junction: corner at x {x}: {corner:?}");
    }
}

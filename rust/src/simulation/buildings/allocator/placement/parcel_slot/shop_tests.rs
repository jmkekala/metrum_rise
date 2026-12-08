// SPDX-License-Identifier: GPL-3.0-or-later

//! Shops on generated plots (`PARCEL-13` round P13e2, `docs/parcels.md` section 21.16): every
//! shop of the frozen test pack placed on a commercial-low parcel (or the joined plot the book
//! gives its recipe rectangle), flat and on the hillside fixture's grades up to the limit
//! recorded for it; each place proven by the game's lot proof and each dock by its dock proof,
//! the entrance valid, the ways inside the lot; the freight gate's junction rule at growth's
//! legality test.

use super::ParcelSlotRejection;
use super::plot_tests::{check_generated_plot, place_generated};
use super::tests::{BARBER, GROCERY, KIOSK, PHARMACY, slope_street};
use crate::nodes::sim::core::SimCore;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::{AssetPlots, PlotChoice};
use godot::prelude::Vector2;

/// Every shop of the frozen test pack.
const SHOPS: [&str; 4] = [KIOSK, BARBER, PHARMACY, GROCERY];

// Places the shop `asset` on the slope street's commercial-low land and checks it; `Ok` with
// its places and docks, else the refusal's name.
fn on_slope(asset: &str, gradient: Vector2) -> Result<(usize, usize), String> {
    let mut core = slope_street(gradient, asset);
    let index = place_generated(&mut core, asset, LandUse::CommercialLow, Default::default())?;
    let name = format!("{asset} {gradient:?}");
    let places = check_generated_plot(&core, index, &name);
    assert_eq!(
        core.allocator.buildings[index].plot_choice,
        Some(PlotChoice::NONE),
        "{name}: a shop keeps the byte 0"
    );
    let site = core.allocator.site_of(index).unwrap();
    let docks = crate::simulation::parking::lots::dock_anchor_count(&site.anchors);
    Ok((places, docks))
}

/// Every shop of the pack is served by the shop recipe (its plot made at registration) and,
/// placed on a flat commercial-low parcel, stands on its generated plot: every place proven by
/// the lot proof, the pharmacy's and the grocery's dock by the dock proof, a valid entrance and
/// its ways inside the lot (bar P13e2-2, flat).
#[test]
fn every_shop_stands_on_a_generated_plot_flat() {
    let flat = slope_street(Vector2::ZERO, KIOSK);
    for asset in SHOPS {
        let entry = flat.allocator.registry.get(asset).unwrap();
        assert!(
            matches!(
                entry.plots.as_ref().map(|p| p.as_deref()),
                Some(Ok(AssetPlots::Shop(_)))
            ),
            "{asset}: the shop recipe's plot"
        );
    }
    let mut found = Vec::new();
    for asset in SHOPS {
        found.push((asset, on_slope(asset, Vector2::ZERO)));
    }
    eprintln!("P13E2 shops flat: {found:?}");
    for (asset, verdict) in found {
        let (places, docks) = verdict.unwrap_or_else(|why| panic!("{asset}: {why}"));
        let want = match asset {
            KIOSK => (2, 0),
            BARBER => (4, 0),
            PHARMACY => (6, 1),
            GROCERY => (15, 1),
            _ => unreachable!(),
        };
        assert_eq!((places, docks), want, "{asset}");
    }
}

// The steepest grades (per cent) each shop takes on a generated plot, along the street and
// across it (rising and falling alike); the next grade is refused by the setback ramp. Found by
// `generated_shop_slope_record` (2026-12-08); against the authored lots' (18.3, `tests.rs`):
// kiosk 25 and 40, barber 15 and 35, pharmacy 11 and 30, grocery 18 and 25. Along the street
// every shop loses: its aisles' and lane's setback ramps, 3.75 m long, meet the climbing road at
// heights as far apart as the ramps stand, and one pad serves them all (`docs/parcels.md`
// 21.16).
const LIMITS: [(&str, u32, u32); 4] = [
    (KIOSK, 11, 38),
    (BARBER, 11, 34),
    (PHARMACY, 4, 30),
    (GROCERY, 2, 30),
];

/// Bar P13e2-2 on slopes: every shop of the pack stands on its generated plot at its recorded
/// limit along the street and across it (rising and falling), its places and docks proven, a
/// valid entrance and its ways inside the lot; one grade steeper is refused.
#[test]
fn every_shop_stands_on_its_slopes_and_is_refused_steeper() {
    assert_eq!(LIMITS.len(), SHOPS.len());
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

/// The record of each shop's steepest grade on a generated plot, along the street and rising
/// and falling across it, by bisection over whole per cents up to 50 %, with the next grade's
/// refusal.
///
/// `$TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::shop_tests::generated_shop_slope_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-13 P13e2 record of the shops' slope limits on generated plots"]
fn generated_shop_slope_record() {
    for asset in SHOPS {
        let mut line = format!("P13E2 slope {asset}:");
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

// Tallies the docked shops on every free commercial-low parcel of `core`'s painted blocks as
// growth tries them: the plot the land gives the shop's recipe rectangle (`free_land_pose`,
// `free_land_plot`), then the slot with every check. For each pose, whether the freight gate's
// kerb cut lies clear of the junction mouths on its road (`kerb_cut_clear_of_junctions`,
// `ZONE-23`), read from the generated site alone; a slot refused `DrivewayAtJunction` must have
// its gate in a mouth, and a gate in a mouth must be refused. Gives, by shop: poses, refused at
// the junction, placed.
pub(crate) fn junction_tally(core: &SimCore) -> Vec<(&'static str, usize, usize, usize)> {
    junction_tally_on(core, LandUse::CommercialLow, &[PHARMACY, GROCERY])
}

// `junction_tally` for the docked `assets` on `land_use`'s free land (round P13g2: the
// factories on industrial land).
pub(crate) fn junction_tally_on(
    core: &SimCore,
    land_use: LandUse,
    assets: &[&'static str],
) -> Vec<(&'static str, usize, usize, usize)> {
    use crate::simulation::buildings::allocator::DemandSpawnPlacementRejection as Why;
    use crate::simulation::buildings::allocator::{BuildingAllocator, building_local_xz_basis};
    use crate::simulation::parcels::rect::RectScratch;
    let book = &core.parcels;
    let mut lands = Vec::new();
    for (_, entry) in book.painted_blocks() {
        for i in 0..entry.free_parcels().len() {
            if entry.cut.land_use[i] == Some(land_use) {
                lands.push(entry.keys[i]);
            }
        }
    }
    let mut out = Vec::new();
    for &asset in assets {
        let entry = core.allocator.registry.get(asset).unwrap();
        let need = super::parcel_need(entry, land_use).unwrap();
        let (mut poses, mut refused, mut placed) = (0, 0, 0);
        for &key in &lands {
            let Some((center, facing, (edge_idx, _), choice)) =
                core.allocator
                    .free_land_pose(book, key, asset, &core.region_graph)
            else {
                continue;
            };
            poses += 1;
            let site = super::super::super::Site::of_placed(entry, choice, [0, 0]);
            let (bx, bz) =
                building_local_xz_basis(facing, entry.manifest.building_frontage_forward());
            let gate = (site.anchors.iter())
                .find(|a| a.name == "gate")
                .expect("a docked building's gate");
            let at = center + bx * gate.position[0] + bz * gate.position[2];
            let edge = core.region_graph.edge(edge_idx);
            let station =
                BuildingAllocator::project_point_to_polyline_s(&edge.physical_geometry, at);
            let clear = crate::simulation::parking::kerb_cut_clear_of_junctions(
                edge,
                station,
                gate.width_m.unwrap(),
            );
            let plot = super::free_land_plot(book, key, &need.rect(), &mut RectScratch::default())
                .unwrap();
            let block = book.store().block(plot.block).unwrap();
            let slot = core.allocator.resolve_parcel_slot(
                asset,
                &plot,
                block,
                &core.zoning,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
                core.demand.runtime_catalog(),
            );
            let at_junction = matches!(
                slot,
                Err(ParcelSlotRejection::Site(Why::DrivewayAtJunction))
            );
            assert_eq!(
                at_junction,
                !clear
                    && !matches!(
                        slot,
                        Err(ParcelSlotRejection::Overlaps | ParcelSlotRejection::DrivewayOffStreet)
                    ),
                "{asset} on {key:#x}: {:?}",
                slot.as_ref().err()
            );
            refused += usize::from(at_junction);
            placed += usize::from(slot.is_ok());
        }
        out.push((asset, poses, refused, placed));
    }
    out
}

/// Bar P13e2-2, the freight junction rule (`ZONE-23`) at growth's legality test: on the grid
/// town's shop land, a docked shop whose freight gate's kerb cut would reach into a junction
/// mouth is refused that land (`DrivewayAtJunction`) and every other pose's gate is clear.
#[test]
fn a_docked_shop_takes_no_land_whose_gate_falls_in_a_junction_mouth() {
    let grid = junction_tally(&super::tests::painted_town());
    eprintln!("P13E2 junction (asset, poses, refused at the junction, placed): grid {grid:?}");
    assert!(grid.iter().all(|&(_, poses, _, _)| poses > 0));
    // a corner: the street of `slope_street` and a cross street through it at `x`, the four
    // blocks around the junction painted for shops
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
                LineValue::Land(LandUse::CommercialLow),
                x + dx,
                dz,
            );
        }
        core.adopt_pending_cell_lots();
        let corner = junction_tally(&core);
        eprintln!("P13E2 junction: corner at x {x}: {corner:?}");
    }
}

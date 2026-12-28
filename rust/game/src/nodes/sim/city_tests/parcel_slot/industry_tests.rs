// SPDX-License-Identifier: GPL-3.0-or-later

//! Factories on generated plots (`PARCEL-13` round P13g2, `docs/parcels.md` section 21.17): both
//! factories of the frozen test pack placed on industrial land (the joined plot the book gives
//! their recipe rectangles), flat and on the hillside fixture's grades up to the limit recorded
//! for each; each place proven by the game's lot proof and the dock by its dock proof, the
//! entrance valid, the ways inside the lot; the freight gate's junction rule at growth's legality
//! test.

use crate::nodes::sim::city_tests::parcel_slot::fixtures::slope_street;
use crate::nodes::sim::city_tests::parcel_slot::plot_fixtures::{
    check_generated_plot, place_generated,
};
use crate::nodes::sim::city_tests::parcel_slot::shop_fixtures::junction_tally_on;
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{FOOD, MACHINERY};
use crate::simulation::buildings::allocator::placement::parcel_slot::shop_fixtures::CourtLimits;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::{AssetPlots, PlotChoice, Walk};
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

// `check_generated_plot` on the factory `index` with the byte 0 kept (flat: the first rung);
// its places and docks.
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
            MACHINERY => (6, 1),
            FOOD => (8, 1),
            _ => unreachable!(),
        };
        assert_eq!((places, docks), want, "{asset}");
    }
}

// The steepest grades (per cent) each factory takes on a generated plot with its ladder, along
// the street and across it, found by `factory_form_record` (round P13n, 2026-12-09: the yard
// over the front, the box and the back); round P13t's ladder before it gave machinery 25 and 29,
// food 16 and 28; before the ladder (round P13g2) machinery 2 and 29, food 1 and 28; the
// authored lots' (18.3, `tests.rs`) machinery 15 and 30, food 11 and 30. Along the street both
// take one gate, the truck's, at a run of 9.75 m (the food factory 12 % at 7.75 m until
// `ECON-44`'s places by shift made its plot 2.5 m shallower, so the fixture's parcel holds its
// last rung); the yard's front edge across the whole width behind the cross
// aisle is what the climbing street meets first.
const LIMITS: [CourtLimits; 2] = [
    (MACHINERY, (16, Walk::Joined, 3, RAMP), (28, RAMP)),
    (FOOD, (14, Walk::Joined, 3, RAMP), (27, RAMP)),
];
const RAMP: &str = "SetbackRampTooSteep";

/// Bar P13t-1 (and P13g2-2 on slopes): both factories stand on their generated plots at their
/// recorded limits along the street with the ladder's form there, and across it (rising and
/// falling) on the first rung, places and dock proven, a valid entrance and the ways inside the
/// lot; one grade steeper is refused.
#[test]
fn every_factory_stands_on_its_slopes_and_is_refused_steeper() {
    crate::nodes::sim::city_tests::parcel_slot::shop_fixtures::check_limits(&LIMITS, LandUse::IndustrialLow);
}

/// Bars P13t-2 and P13t-3 for the factories (`shop_tests::check_rungs_flat`): every rung of
/// each ladder stands flat, proven, as wide as the first and deeper or as deep as the one before.
/// The fixture's parcel holds them all since the places are one shift's crew (`ECON-44`): the
/// food factory's last rung is 59.25 m deep, was 61.75 m and refused `NoFit`.
#[test]
fn every_rung_of_every_factory_stands_flat() {
    crate::nodes::sim::city_tests::parcel_slot::shop_fixtures::check_rungs_flat(&FACTORIES, LandUse::IndustrialLow);
}

/// The record of round P13t for the factories (`shop_tests::court_form_record`).
///
/// `$TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::industry_tests::factory_form_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-13 P13t record of the factories' forms on slopes"]
fn factory_form_record() {
    crate::nodes::sim::city_tests::parcel_slot::shop_fixtures::court_form_record(&FACTORIES, LandUse::IndustrialLow);
}

/// Bar P13g2-2, the freight junction rule (`ZONE-23`) at growth's legality test: on the grid
/// town's industrial land and on industrial corners, a factory whose freight gate's kerb cut
/// would reach into a junction mouth is refused that land (`DrivewayAtJunction`) and every other
/// pose's gate is clear (`junction_tally_on`).
#[test]
fn a_factory_takes_no_land_whose_gate_falls_in_a_junction_mouth() {
    let grid = junction_tally_on(
        &crate::nodes::sim::city_tests::parcel_slot::fixtures::painted_town(),
        LandUse::IndustrialLow,
        &FACTORIES,
    );
    eprintln!("P13G2 junction (asset, poses, refused at the junction, placed): grid {grid:?}");
    assert!(grid.iter().all(|&(_, poses, _, _)| poses > 0));
    // a corner: the street of `slope_street` and a cross street through it at `x`, the four
    // blocks around the junction painted for industry
    for x in [0.0f32, 10.0, 25.0] {
        use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
        use crate::nodes::sim::city_tests::parcel_book::fixtures::fill;
        use crate::simulation::parcels::frontage::LineValue;
        let mut core = blank_world(|core| plane(core, Vector2::ZERO));
        crate::nodes::sim::city_tests::parcel_slot::fixtures::install_stock(&mut core);
        for street in [
            [Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)],
            [Vector2::new(x, -80.0), Vector2::new(x, 80.0)],
        ] {
            add_street(&mut core, &street).expect("the street");
            core.adopt_book_and_seal_take();
        }
        for (dx, dz) in [(30.0, 30.0), (-30.0, 30.0), (30.0, -30.0), (-30.0, -30.0)] {
            fill(
                &mut core,
                LineValue::Land(LandUse::IndustrialLow),
                x + dx,
                dz,
            );
        }
        core.adopt_book_and_seal_take();
        let corner = junction_tally_on(&core, LandUse::IndustrialLow, &FACTORIES);
        eprintln!("P13G2 junction: corner at x {x}: {corner:?}");
    }
}

// A factory's first rung's need now (round P13n's yard).
fn first_need(core: &SimCore, asset: &str) -> crate::assets::asset::PlotNeed {
    let entry = core.allocator.registry.get(asset).unwrap();
    match crate::simulation::buildings::allocator::placement::parcel_slot::parcel_need(entry, LandUse::IndustrialLow) {
        Some(crate::simulation::buildings::allocator::placement::parcel_slot::ParcelNeed::Generated(plots)) => plots.layout_need(PlotChoice::NONE).unwrap(),
        _ => panic!("{asset}: a generated plot"),
    }
}

/// Item 5 of round P13n: a factory built before the yard (its recipe rectangle round P13t's, the
/// first rung) is posed at a load from its saved rectangle by the new recipe where the larger
/// rectangle still lies in its built parcel (`rect_stands_in`, the test
/// `generated_plot_stands` makes; 21.3, "A recipe's change and standing plots"), else broken and
/// cleared by the missing-asset path. On the fixture's industrial land the plot the book gave the
/// old rectangle holds the machinery factory's new one (it changes in place) and not the food
/// factory's (the larger rectangle from the saved corner leaves that joined plot: it is cleared);
/// on a parcel exactly the old rectangle both are cleared.
#[test]
fn a_factory_built_before_the_yard_stands_where_its_larger_plot_fits() {
    use crate::nodes::sim::city_tests::parcel_book::fixtures::block_at;
    use crate::simulation::parcels::joined::PlotRequest;
    use crate::simulation::parcels::place::SavedSite;
    use crate::simulation::parcels::lot::REST_REACH_MM;
    use crate::simulation::parcels::plot::rect_stands_in;
    use crate::simulation::parcels::rect::{RectScratch, rect_fit_room};
    let reach = REST_REACH_MM as i64;
    // round P13t's first rungs, `W x D`; since round U2b (`PARCEL-39`, 20.32) the fixture's
    // industrial land is a zoned block of open land, whose plot for the food factory's old
    // rectangle holds its new one too: it changes in place
    for (asset, (w, d), stands) in [
        (MACHINERY, (53_459, 43_594), true),
        (FOOD, (63_175, 48_750), true),
    ] {
        let core = slope_street(Vector2::ZERO, asset);
        let need = first_need(&core, asset);
        assert!(need.width > w && need.depth > d, "{asset}: the yard grows R");
        let block = block_at(&core, 40.0, 30.0);
        let book = &core.parcels;
        let plot = (book.plot_for(block, &PlotRequest::for_rect(w, d, 0), LandUse::IndustrialLow))
            .and_then(|plot| book.plot_to_build(block, &plot, LandUse::IndustrialLow))
            .expect("the plot the old rectangle took");
        // placed as the old recipe placed it: R found at the frontage, centred in its room
        let saved = |polygon: &[[i64; 2]], front: &[bool]| {
            let (mut rect, room) =
                rect_fit_room(polygon, front, w, d, &mut RectScratch::default()).unwrap();
            rect.along += (room - rect.along) / 2;
            SavedSite::of(plot.origin, &rect)
        };
        // the built parcel's polygon is recorded in world millimetres
        let o = plot.origin;
        let world = |polygon: &[[i64; 2]]| -> Vec<[i64; 2]> {
            polygon.iter().map(|p| [p[0] + o[0], p[1] + o[1]]).collect()
        };
        let site = saved(&plot.polygon, &plot.front);
        assert_eq!(
            rect_stands_in(&world(&plot.polygon), &site, &need, reach),
            stands,
            "{asset}: the larger plot in the old one's joined plot"
        );
        // a parcel exactly the old rectangle: the larger one leaves it, the building is cleared
        let exact = world(&[[0, 0], [w, 0], [w, d], [0, d]]);
        let site = saved(&[[0, 0], [w, 0], [w, d], [0, d]], &[true, false, false, false]);
        let old = crate::assets::asset::PlotNeed {
            width: w,
            depth: d,
            ..need
        };
        assert!(rect_stands_in(&exact, &site, &old, reach));
        assert!(!rect_stands_in(&exact, &site, &need, reach), "{asset}: cleared");
    }
}

/// The analysis of round P13n (the user's picture of the food factory's rear on piers over a
/// falling grass slope): each factory on the fixture street with the ground falling behind it
/// (10 %, 20 % and the generated plot's limit), on its generated plot, the pad's height and the graded ground
/// against it, metres: at the box's face away from the dock (the food factory's pillars stand on
/// it) and at the box's back face, at its middle and 1, 2, 4 and 8 m out.
///
/// `$TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::industry_tests::factory_rear_ground_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-13 P13n record of the ground behind the factories"]
fn factory_rear_ground_record() {
    use crate::simulation::buildings::allocator::entrance::building_local_xz_pos;
    use crate::simulation::terrain::graded::{GradedSurface, QueryScratch};
    for asset in FACTORIES {
        let flat = slope_street(Vector2::ZERO, asset);
        let entry = flat.allocator.registry.get(asset).unwrap();
        let Some(Ok(AssetPlots::Industry(plot))) = entry.plots.as_ref().map(|p| p.as_deref()) else {
            panic!("{asset}: the industry recipe");
        };
        let layout = *plot.layout();
        let [a0, b0, a1, b1] = layout.building();
        // the face away from the dock, outward along `a`
        use crate::simulation::parcels::plot::industry::DockFace;
        let dock_right = layout.docks().any(|d| d.face == DockFace::Right);
        let (side_a, out) = if dock_right { (a0, -1) } else { (a1, 1) };
        let rays: [([i64; 2], [i64; 2]); 2] =
            [([side_a, (b0 + b1) / 2], [out, 0]), ([(a0 + a1) / 2, b1], [0, 1])];
        let frontage = entry.manifest.building_frontage_forward();
        for percent in [10u32, 20, 27] {
            let gradient = Vector2::new(0.0, -(percent as f32) / 100.0);
            {
                let kind = "generated";
                let mut core = slope_street(gradient, asset);
                let index = crate::nodes::sim::city_tests::parcel_slot::plot_fixtures::place_generated(
                    &mut core,
                    asset,
                    LandUse::IndustrialLow,
                    Default::default(),
                );
                let Ok(index) = index else {
                    eprintln!("P13N_REAR {asset} {kind} falling {percent} %: {index:?}");
                    continue;
                };
                let building = core.allocator.buildings[index].clone();
                let surface = GradedSurface {
                    terrain: &core.heightmap,
                    roadbed: &core.transit_network.roadbed,
                    sites: &core.allocator,
                    query_index: None,
                };
                let pad = building.support_height_m;
                let mut line =
                    format!("P13N_REAR {asset} {kind} falling {percent} %: pad {pad:.2};");
                for (name, (start, dir)) in ["side", "back"].iter().zip(rays) {
                    line += &format!(" {name}");
                    for metres in [0i64, 1, 2, 4, 8] {
                        let p = [
                            start[0] + dir[0] * 1000 * metres,
                            start[1] + dir[1] * 1000 * metres,
                        ];
                        let [x, z] = layout.local_m(p);
                        let w = building_local_xz_pos(&building, [x, 0.0, z], frontage);
                        let ground = surface.ground_height_at(
                            f64::from(w.x),
                            f64::from(w.y),
                            &mut QueryScratch::default(),
                        );
                        line += &format!(" {:.2}", ground - f64::from(pad));
                    }
                    line += ";";
                }
                eprintln!("{line}");
            }
        }
    }
}

/// `PARCEL-47` test 5 (round P47-B1): the machinery factory on a 59 m plot beside a T whose stem
/// leaves the street at 22 degrees across from the land (its acute mouth long): the first rung's
/// aisle (its car Driveway) cuts into the mouth and its freight gate is clear, so it climbs to the
/// one gate (cars by the truck's gate, byte `Joined` at step 0), its places and dock proven. On
/// the land the other side of a square T its gate falls in the mouth: refused
/// `Site(DrivewayAtJunction)` on every rung, as before.
#[test]
fn a_factory_whose_aisle_falls_in_a_t_mouth_takes_one_gate() {
    use crate::nodes::sim::city_tests::parcel_slot::plot_fixtures::{driveways_of, junction_scene};
    use crate::simulation::buildings::allocator::placement::parcel_slot::plot_fixtures::T_STEM;
    use crate::simulation::buildings::allocator::placement::parcel_slot::ParcelSlotRejection;
    use crate::simulation::buildings::allocator::placement::parcel_slot::growth::free_land_plot;
    use crate::nodes::sim::core::street_scene::place_on_free_land;
    use crate::simulation::buildings::allocator::DemandSpawnPlacementRejection::DrivewayAtJunction;
    use crate::simulation::parcels::plot::{DriveSide, PlotForm};
    let skew = (0.0, 150.0, 60.0);
    let (mut core, key) = junction_scene(&[skew], (1.0, 60.0, 3.0), LandUse::IndustrialLow, &[]);
    // the first rung alone: its aisle in the mouth
    let entry = core.allocator.registry.get(MACHINERY).unwrap();
    let need = crate::simulation::buildings::allocator::placement::parcel_slot::parcel_need(entry, LandUse::IndustrialLow).unwrap();
    let plot = free_land_plot(&core.parcels, key, &need, &mut Default::default()).unwrap();
    let block = core.parcels.block(plot.block).unwrap().clone();
    let alone = core.allocator.resolve_parcel_slot_in_form(
        MACHINERY,
        &plot,
        &block,
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.heightmap,
        core.demand.runtime_catalog(),
        (Walk::Own, 0),
    );
    assert_eq!(alone.err(), Some(ParcelSlotRejection::Site(DrivewayAtJunction)));
    let (index, _) = place_on_free_land(&mut core, MACHINERY, key, true).unwrap();
    assert_eq!(
        core.allocator.buildings[index].plot_choice,
        Some(PlotChoice::court(PlotForm::new(DriveSide::Right, Walk::Joined, 0)))
    );
    let drives = driveways_of(&core, index);
    assert!(drives.len() == 1 && drives[0].2, "{drives:?}");
    check_generated_plot(&core, index, "one gate");
    // the gate in a square T's mouth
    let at = (-60.0, -1.0, -3.0);
    let (mut core, key) = junction_scene(&[T_STEM], at, LandUse::IndustrialLow, &[]);
    assert_eq!(
        place_on_free_land(&mut core, MACHINERY, key, true).err().as_deref(),
        Some("Site(DrivewayAtJunction)")
    );
}

/// `PARCEL-93`: a factory whose loading door stands in a clear recess of its front face, placed
/// on flat industrial land at every rung of its ladder (own gates and one gate): the game's dock
/// proof accepts the bay the recipe moved in to the door, with every place and way as on any
/// generated plot (`check_generated_plot`).
#[test]
fn a_recessed_front_docks_bay_is_proven_at_every_rung() {
    use crate::assets::AnchorType;
    use crate::simulation::parcels::plot::court_ladder;
    use crate::simulation::parcels::plot::industry::fixtures::{RECESSED, recessed_manifest};
    const FACTORY: &str = "test:factory_test";
    for form in court_ladder(true).into_iter().flatten() {
        let mut core = slope_street(Vector2::ZERO, MACHINERY);
        let manifest = recessed_manifest(vec![RECESSED.to_vec()]);
        core.allocator.registry.register("test", manifest, String::new());
        let force = crate::simulation::buildings::allocator::placement::parcel_slot::Forced {
            only: Some((form.walk(), form.step())),
            ..Default::default()
        };
        let index = place_generated(&mut core, FACTORY, LandUse::IndustrialLow, force)
            .unwrap_or_else(|why| panic!("{form:?}: {why}"));
        check_generated_plot(&core, index, &format!("{form:?}"));
        let site = core.allocator.site_of(index).unwrap();
        let bays: Vec<_> = (site.anchors.iter())
            .filter(|a| a.anchor_type == AnchorType::LoadingBay)
            .collect();
        assert_eq!(bays.len(), 1, "{form:?}");
        // its far end 5 cm before the door, which stands 6 m behind the face
        let far = bays[0].position[2] + bays[0].forward[2] * 8.0;
        assert!((far - 4.05).abs() < 1e-4, "{form:?}: {far}");
    }
}

/// `PARCEL-93`: the recessed dock is proven wherever the factory stands, not by the luck of the
/// `f32` rounding that lays the bay over the wall it is flush with: on both sides of a straight
/// and of a turned street, five places along each, at the origin and 8.6 km out along both axes
/// (a world of 18 km, where a coordinate's step is 1 mm): 40 poses, of which 20 lost the dock with
/// no clearance.
#[test]
fn a_recessed_front_dock_is_proven_at_every_pose() {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world_of, place_kind_at};
    use crate::simulation::parcels::plot::industry::fixtures::{RECESSED, recessed_manifest};
    let mut refused = Vec::new();
    for (world_m, far) in [(1_024.0, 0.0), (18_176.0, 8_600.0)] {
        for angle in [0.0f32, 0.3] {
            for side in [1.0f32, -1.0] {
                for k in 0..5 {
                    let mut core = blank_world_of(world_m, |_| {});
                    let manifest = recessed_manifest(vec![RECESSED.to_vec()]);
                    core.allocator.registry.register("test", manifest, String::new());
                    let (centre, dir) = (Vector2::new(far, far), Vector2::from_angle(angle));
                    add_street(&mut core, &[centre - dir * 80.0, centre + dir * 80.0])
                        .expect("the street");
                    let along = 3.37 * k as f32;
                    let name = format!("{far} m, {angle} rad, side {side}, {along} m along");
                    let index = place_kind_at(&mut core, "test:factory_test", 0, along, side, None)
                        .unwrap_or_else(|why| panic!("{name}: {why}"));
                    let proof = crate::simulation::parking::lots::lot_proof(
                        &core.allocator,
                        index,
                        &core.region_graph,
                        &core.transit_network.roadbed,
                    );
                    if proof.docks.len() != 1 || !proof.dock_issues.is_empty() {
                        refused.push((name, proof.dock_issues));
                    }
                }
            }
        }
    }
    assert!(refused.is_empty(), "{} poses: {refused:#?}", refused.len());
}

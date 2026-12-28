// SPDX-License-Identifier: GPL-3.0-or-later

//! Shops on generated plots (`PARCEL-13` round P13e2, `docs/parcels.md` section 21.16): every
//! shop of the frozen test pack placed on a commercial-low parcel (or the joined plot the book
//! gives its recipe rectangle), flat and on the hillside fixture's grades up to the limit
//! recorded for it; each place proven by the game's lot proof and each dock by its dock proof,
//! the entrance valid, the ways inside the lot; the freight gate's junction rule at growth's
//! legality test.

use super::plot_tests::{check_generated_plot, place_generated};
use super::tests::{BARBER, GROCERY, KIOSK, PHARMACY, slope_street};
use super::{Forced, ParcelSlotRejection};
use crate::nodes::sim::core::SimCore;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::shops::forecourt_tests::{LARGE, VILLAGE, station_entries};
use crate::simulation::parcels::plot::{AssetPlots, DriveSide, PlotChoice, PlotForm, Walk};
use godot::prelude::Vector2;

/// Every shop of the frozen test pack.
const SHOPS: [&str; 4] = [KIOSK, BARBER, PHARMACY, GROCERY];

// Places the shop `asset` on the slope street's commercial-low land and checks it; `Ok` with
// its places and docks, else the refusal's name.
fn on_slope(asset: &str, gradient: Vector2) -> Result<(usize, usize), String> {
    court_on_slope(asset, LandUse::CommercialLow, gradient, Forced::default())
        .map(|(places, docks, _)| (places, docks))
}

// Places the shop or factory `asset` on the slope street's land of `land_use` with what `force`
// forces of its form (round P13t), and checks it (`check_generated_plot`: every place by the lot
// proof, every dock by the dock proof, the entrance, the ways inside the lot); `Ok` with its
// places, docks and the form it stands in, else the refusal's name.
pub(super) fn court_on_slope(
    asset: &str,
    land_use: LandUse,
    gradient: Vector2,
    force: Forced,
) -> Result<(usize, usize, PlotForm), String> {
    let mut core = slope_street(gradient, asset);
    let index = place_generated(&mut core, asset, land_use, force)?;
    let name = format!("{asset} {gradient:?}");
    let places = check_generated_plot(&core, index, &name);
    let form = (core.allocator.buildings[index].plot_choice)
        .and_then(PlotChoice::court_form)
        .unwrap_or_else(|| panic!("{name}: a court plot's form"));
    let site = core.allocator.site_of(index).unwrap();
    let docks = crate::simulation::parking::lots::dock_anchor_count(&site.anchors);
    Ok((places, docks, form))
}

// The steepest whole per cent up to `most` that `verdict` passes, by bisection, with the next
// grade's verdict.
fn steepest<T>(most: u32, verdict: impl Fn(u32) -> Result<T, String>) -> (u32, Result<T, String>) {
    let (mut lo, mut hi) = (0u32, most + 1);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if verdict(mid).is_ok() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo, verdict(lo + 1))
}

/// The record of round P13t (`docs/parcels.md` section 21.4): for each of `assets` on
/// `land_use`, each single form it takes (the gates' walk, the setback run's step) and the
/// ladder, the steepest whole per cent along the street and rising and falling across it, the
/// next grade's refusal, the form the ladder takes at its limit, and each form's recipe
/// rectangle's depth. Prints one line a form. It replaced rounds P13e2's and P13g2's slope
/// records (`generated_shop_slope_record`, `generated_factory_slope_record`, removed in round
/// P7d): the first rung's line (`Some((Own, 0))`) is what they measured before the ladder, the
/// ladder's line (`None`) what placement takes since, each stopping at the fixture street's own
/// limit along it.
pub(super) fn court_form_record(assets: &[&str], land_use: LandUse) {
    for &asset in assets {
        let core = slope_street(Vector2::ZERO, asset);
        let plots = parcel_need_plots(&core, asset, land_use);
        let need = |(walk, step)| {
            plots.layout_need(PlotChoice::court(PlotForm::new(DriveSide::Right, walk, step)))
        };
        let forces = (0..4u8)
            .flat_map(|step| [(Walk::Own, step), (Walk::Joined, step)])
            .filter(|&only| need(only).is_some())
            .map(Some)
            .chain([None]);
        for only in forces {
            let force = Forced {
                only,
                ..Forced::default()
            };
            let depth = only.map(|only| need(only).unwrap().depth);
            let mut line = format!("P13T {asset} {only:?} depth {depth:?}:");
            for (name, direction) in [
                ("along", Vector2::new(1.0, 0.0)),
                ("rising", Vector2::new(0.0, 1.0)),
                ("falling", Vector2::new(0.0, -1.0)),
            ] {
                let verdict = |percent: u32| {
                    court_on_slope(asset, land_use, direction * (percent as f32 / 100.0), force)
                };
                // the fixture's street itself is refused steeper than 33 % along it
                let most = if name == "along" { 33 } else { 50 };
                let (lo, next) = steepest(most, verdict);
                let form = verdict(lo).ok().map(|(.., form)| (form.walk(), form.step()));
                let next = next.err().unwrap_or_default();
                line += &format!(" {name} {lo} % {form:?} (next: {next});");
            }
            eprintln!("{line}");
        }
    }
}

// The generated plots of `asset` on `land_use`.
fn parcel_need_plots<'a>(core: &'a SimCore, asset: &str, land_use: LandUse) -> &'a AssetPlots {
    match super::parcel_need(core.allocator.registry.get(asset).unwrap(), land_use) {
        Some(super::ParcelNeed::Generated(plots)) => plots,
        _ => panic!("{asset}: a generated plot"),
    }
}

/// The record of round P13t for the shops: [`court_form_record`].
///
/// `$TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::shop_tests::shop_form_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-13 P13t record of the shops' forms on slopes"]
fn shop_form_record() {
    court_form_record(&SHOPS, LandUse::CommercialLow);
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

// The slope street (`tests.rs` `slope_street`) on the plane of `gradient` with the two gas stations
// of `forecourt_tests.rs` registered beside the frozen stock.
fn station_street(gradient: Vector2) -> SimCore {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
    use crate::assets::test_pack::town_entries_with_kiosk;
    use crate::simulation::parcels::book::tests::fill;
    use crate::simulation::parcels::frontage::LineValue;
    let mut core = blank_world(|core| plane(core, gradient));
    let stock = town_entries_with_kiosk().unwrap();
    core.replace_asset_registry(stock.into_iter().chain(station_entries()));
    let street = [Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)];
    add_street(&mut core, &street).expect("the street");
    core.adopt_book_and_seal_take();
    fill(&mut core, LineValue::Land(LandUse::CommercialLow), 40.0, 30.0);
    core
}

/// `PARCEL-83`: each gas station stands on a flat parcel on each rung of its ladder, every staff
/// place and every place at the pumps proven by the lot proof (7 and 12), without a dock, the
/// entrance valid and the ways inside the lot; saved and loaded, its site is made again from the
/// parcel's rectangle and the form's byte, equal to the bit.
#[test]
fn both_gas_stations_stand_flat_and_come_back_from_a_save() {
    for (asset, want) in [(VILLAGE, 7), (LARGE, 12)] {
        for step in 0..=3u8 {
            let mut core = station_street(Vector2::ZERO);
            let only = Some((Walk::Own, step));
            let force = Forced { only, ..Forced::default() };
            let index = place_generated(&mut core, asset, LandUse::CommercialLow, force)
                .unwrap_or_else(|why| panic!("{asset} step {step}: {why}"));
            assert_eq!(check_generated_plot(&core, index, asset), want, "{asset} step {step}");
            let site = core.allocator.site_of(index).unwrap();
            assert_eq!(crate::simulation::parking::lots::dock_anchor_count(&site.anchors), 0);
            let form = core.allocator.buildings[index].plot_choice.and_then(PlotChoice::court_form);
            assert_eq!(form.map(|f| f.byte()), Some(4 * step), "{asset}");

            let path = std::env::temp_dir()
                .join(format!("metrum_station_{}_{want}_{step}.sav", std::process::id()));
            core.save_game_settled(path.to_str().unwrap(), None).expect("saved");
            let mut loaded = station_street(Vector2::ZERO);
            let result = loaded.load_game_internal(path.to_str().unwrap());
            std::fs::remove_file(&path).unwrap();
            result.expect("loaded");
            let products = |core: &SimCore| {
                let b = &core.allocator.buildings[index];
                let pose = [b.center_x, b.center_y, b.facing_dir.x, b.facing_dir.y];
                let site = core.allocator.site_of(index).unwrap();
                format!(
                    "{} {} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                    b.asset_id,
                    b.broken,
                    b.plot_choice,
                    pose.map(f32::to_bits),
                    site.anchors,
                    site.surfaces,
                    site.stop_ways,
                    core.allocator.entrances[index],
                    core.allocator.walk_ways.way(index),
                )
            };
            assert_eq!(products(&loaded), products(&core), "{asset} step {step}");
            assert_eq!(check_generated_plot(&loaded, index, asset), want, "{asset} loaded");
        }
    }
}

/// The record of `PARCEL-83`: the steepest whole per mille along the street each station takes on
/// each rung alone and by its ladder, and the steepest per cent rising and falling across it, with
/// the next grade's refusal (against `docs/parcels.md` section 21.4's band rule by hand).
///
/// `$TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::shop_tests::station_slope_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-83 record of the stations' slopes"]
fn station_slope_record() {
    let place = |asset: &str, gradient, only| {
        let mut core = station_street(gradient);
        let force = Forced { only, ..Forced::default() };
        let index = place_generated(&mut core, asset, LandUse::CommercialLow, force)?;
        Ok(check_generated_plot(&core, index, asset))
    };
    for asset in [VILLAGE, LARGE] {
        for only in (0..=3).map(|step| Some((Walk::Own, step))).chain([None]) {
            let (lo, next) = steepest(100, |n| place(asset, Vector2::new(n as f32 / 1000.0, 0.0), only));
            eprintln!("PARCEL-83 {asset} {only:?} along {lo} per mille (next: {next:?})");
        }
        for (name, sign) in [("rising", 1.0), ("falling", -1.0)] {
            let (lo, next) = steepest(50, |n| place(asset, Vector2::new(0.0, sign * n as f32 / 100.0), None));
            eprintln!("PARCEL-83 {asset} {name} across {lo} % (next: {next:?})");
        }
    }
}

// A court plot's limits on the slope fixture (round P13t): along the street, the steepest whole
// per cent, the form the ladder takes there (the gates' walk, the run's step) and the next
// grade's refusal; across it (rising and falling alike), the same.
pub(super) type CourtLimits = (&'static str, (u32, Walk, u8, &'static str), (u32, &'static str));

const RAMP: &str = "SetbackRampTooSteep";
const TIE_IN: &str = "SiteSupportTieInInvalid";

// The steepest grades (per cent) each shop takes on a generated plot with its ladder (round
// P13t), along the street and across it, found by `shop_form_record` (2026-12-09); before the
// ladder (round P13e2) kiosk 11 and 38, barber 11 and 34, pharmacy 4 and 30, grocery 2 and 30;
// the authored lots' (18.3, `tests.rs`) kiosk 25 and 40, barber 15 and 35, pharmacy 11 and 30,
// grocery 18 and 25. Along the street the undocked shops take the longest run (9.75 m) with
// their own Driveway, the docked ones one gate at it; across, the first rung, as before.
const LIMITS: [CourtLimits; 4] = [
    (KIOSK, (31, Walk::Own, 3, RAMP), (38, RAMP)),
    (BARBER, (31, Walk::Own, 3, RAMP), (34, RAMP)),
    (PHARMACY, (30, Walk::Joined, 3, RAMP), (30, RAMP)),
    (GROCERY, (19, Walk::Joined, 3, RAMP), (30, TIE_IN)),
];

/// Bar P13t-1 (and P13e2-2 on slopes): every shop of the pack stands on its generated plot at
/// its recorded limit along the street with the ladder's form there, and across it (rising and
/// falling) on its first rung, its places and docks proven by the lot proof and the dock proof,
/// a valid entrance and its ways inside the lot; one grade steeper is refused.
#[test]
fn every_shop_stands_on_its_slopes_and_is_refused_steeper() {
    assert_eq!(LIMITS.len(), SHOPS.len());
    check_limits(&LIMITS, LandUse::CommercialLow);
}

// The limits of `limits` on `land_use`'s land of the slope fixture, with the ladder (see
// `CourtLimits`).
pub(super) fn check_limits(limits: &[CourtLimits], land_use: LandUse) {
    for &(asset, (along, walk, step, along_next), (across, across_next)) in limits {
        let first = (Walk::Own, 0);
        for (name, direction, limit, form, next) in [
            ("along", Vector2::new(1.0, 0.0), along, (walk, step), along_next),
            ("rising across", Vector2::new(0.0, 1.0), across, first, across_next),
            ("falling across", Vector2::new(0.0, -1.0), across, first, across_next),
        ] {
            let at = |percent: u32| {
                let grade = direction * (percent as f32 / 100.0);
                court_on_slope(asset, land_use, grade, Forced::default())
            };
            let taken = at(limit).unwrap_or_else(|why| panic!("{asset} {name} {limit} %: {why}"));
            assert_eq!(
                (taken.2.walk(), taken.2.step()),
                form,
                "{asset} {name} {limit} %: the ladder's form"
            );
            assert_eq!(
                at(limit + 1).map(|_| ()),
                Err(next.to_owned()),
                "{asset} {name} {} %",
                limit + 1
            );
        }
    }
}

/// Bars P13t-2 and P13t-3: every rung of each shop's ladder stands on a flat parcel, each place
/// proven by the lot proof, the dock by the dock proof, the entrance valid and the ways inside
/// the lot, with the first rung's places and docks; every rung is as wide as the first and as
/// deep or deeper than the one before, and the first is round P13e2's layout (byte 0).
#[test]
fn every_rung_of_every_shop_stands_flat() {
    check_rungs_flat(&SHOPS, LandUse::CommercialLow);
}

// `every_rung_of_every_shop_stands_flat` for `assets` on `land_use`'s land.
pub(super) fn check_rungs_flat(assets: &[&str], land_use: LandUse) {
    use crate::simulation::parcels::plot::court_ladder;
    for &asset in assets {
        let core = slope_street(Vector2::ZERO, asset);
        let plots = parcel_need_plots(&core, asset, land_use);
        let docked = match plots {
            AssetPlots::Shop(shop) => shop.docked(),
            AssetPlots::Industry(factory) => factory.docked(),
            AssetPlots::House(_) | AssetPlots::Row(_) => unreachable!(),
        };
        let first = court_on_slope(asset, land_use, Vector2::ZERO, Forced::default())
            .unwrap_or_else(|why| panic!("{asset}: {why}"));
        assert_eq!(first.2, PlotForm::of_side(DriveSide::Right), "{asset}: flat at its first rung");
        let mut depth = 0;
        for form in court_ladder(docked).into_iter().flatten() {
            let need = plots.layout_need(PlotChoice::court(form)).unwrap();
            assert_eq!(need.width, plots.need().width, "{asset} {form:?}: no wider");
            assert!(need.depth >= depth, "{asset} {form:?}: no shallower than the rung before");
            depth = need.depth;
            let force = Forced {
                only: Some((form.walk(), form.step())),
                ..Forced::default()
            };
            let placed = court_on_slope(asset, land_use, Vector2::ZERO, force);
            let (places, docks, taken) =
                placed.unwrap_or_else(|why| panic!("{asset} {form:?}: {why}"));
            assert_eq!(taken, form, "{asset}");
            assert_eq!((places, docks), (first.0, first.1), "{asset} {form:?}");
        }
    }
}

// Tallies the docked shops on every free commercial-low parcel of `core`'s painted blocks as
// growth tries them: the plot the land gives the shop's recipe rectangle (`free_land_pose`,
// `landing_plot`: a lot where one is cut), then the slot with every check. For each pose, over
// every Driveway of the first rung's generated site (`PARCEL-47` test 8: every Driveway of a
// generated site obeys the junction rule), whether its kerb cut lies clear of the junction
// mouths on its road (`kerb_cut_clear_of_junctions`); the one gate's rung keeps the freight gate
// alone, at its place. No step clears where the gate is in a mouth (step 1 and the one gate
// refused alike); one clears where every Driveway is clear (step 1) or the gate is (step 3, an
// aisle in the mouth). A slot is refused `DrivewayAtJunction` exactly when no step clears.
// Gives, by shop: poses, refused at the junction, placed.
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
            let edge = core.region_graph.edge(edge_idx);
            let clear_of = |driveway: &crate::assets::Anchor| {
                let at = center + bx * driveway.position[0] + bz * driveway.position[2];
                let station =
                    BuildingAllocator::project_point_to_polyline_s(&edge.physical_geometry, at);
                crate::simulation::parking::kerb_cut_clear_of_junctions(
                    edge,
                    station,
                    driveway.width_m.unwrap_or(3.0),
                )
            };
            let gate = (site.anchors.iter())
                .find(|a| a.name == "gate")
                .expect("a docked building's gate");
            let every = (site.anchors.iter())
                .filter(|a| a.anchor_type == crate::assets::AnchorType::Driveway)
                .all(clear_of);
            // the gate clear: step 1 (every Driveway clear) or step 3 (an aisle in a mouth)
            let clear = clear_of(gate);
            // the plot the preview stood the shop on: its lot where it cuts one (`PARCEL-28`)
            let plot = super::growth::landing_plot(
                book,
                key,
                &need,
                &core.region_graph,
                &mut crate::simulation::parcels::lot::LotScratch::default(),
                &mut RectScratch::default(),
            )
            .unwrap();
            let block = book.block(plot.block).unwrap();
            let slot = core.allocator.resolve_parcel_slot(
                asset,
                &plot,
                block,
                core.config.zone_cell_m,
                &core.zone_profiles,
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
            // an aisle in a mouth: placed only by the one gate (step 3)
            if let Ok(slot) = &slot
                && !every
            {
                let form = slot.placement.plot_choice.and_then(|c| c.court_form());
                assert_eq!(form.map(|f| f.walk()), Some(Walk::Joined), "{asset} on {key:#x}");
            }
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
            core.adopt_book_and_seal_take();
        }
        for (dx, dz) in [(30.0, 30.0), (-30.0, 30.0), (30.0, -30.0), (-30.0, -30.0)] {
            fill(
                &mut core,
                LineValue::Land(LandUse::CommercialLow),
                x + dx,
                dz,
            );
        }
        core.adopt_book_and_seal_take();
        let corner = junction_tally(&core);
        eprintln!("P13E2 junction: corner at x {x}: {corner:?}");
    }
}


/// `PARCEL-87`: a shop's dock in a recess is proven wherever the shop stands, the poses of
/// `industry_tests.rs`' `a_recessed_front_dock_is_proven_at_every_pose`: a one-box shop's and the
/// doors pack's grocery's, 40 each, half of them 8.6 km out along both axes.
#[test]
fn a_shops_recessed_front_dock_is_proven_at_every_pose() {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world_of, place_kind_at};
    use crate::assets::test_pack::doors_entries;
    use crate::simulation::parcels::plot::industry::tests::{RECESSED, recessed_manifest};
    let mut manifest = recessed_manifest(vec![RECESSED.to_vec()]);
    let building = manifest.building.as_mut().expect("a building");
    building.zone_type = Some(crate::assets::ZoneClass::Commercial);
    building.economy_profile = Some("grocery_basic".into());
    let (pack, grocery, _) = (doors_entries().unwrap().into_iter())
        .find(|(_, m, _)| m.asset_id == "building.commercial.grocery_store_1")
        .expect("the doors pack's grocery");
    let mut refused = Vec::new();
    for (pack, manifest) in [("test".to_owned(), manifest), (pack, grocery)] {
        let id = manifest.qualified_id(&pack);
        for (world_m, far) in [(1_024.0, 0.0), (18_176.0, 8_600.0)] {
            for angle in [0.0f32, 0.3] {
                for (side, k) in [1.0f32, -1.0].into_iter().flat_map(|s| (0..5).map(move |k| (s, k))) {
                    let mut core = blank_world_of(world_m, |_| {});
                    core.allocator.registry.register(&pack, manifest.clone(), String::new());
                    let (centre, dir) = (Vector2::new(far, far), Vector2::from_angle(angle));
                    add_street(&mut core, &[centre - dir * 80.0, centre + dir * 80.0])
                        .expect("the street");
                    let along = 3.37 * k as f32;
                    let name = format!("{id}: {far} m, {angle} rad, side {side}, {along} m along");
                    let index = place_kind_at(&mut core, &id, 0, along, side, None)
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

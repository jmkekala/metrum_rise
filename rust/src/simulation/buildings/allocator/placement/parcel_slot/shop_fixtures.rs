// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `shop_tests` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::placement::parcel_slot::{Forced, ParcelSlotRejection};
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{
    GROCERY, PHARMACY, slope_street,
};
use crate::simulation::buildings::allocator::placement::parcel_slot::plot_fixtures::{
    check_generated_plot, place_generated,
};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::{
    AssetPlots, DriveSide, PlotChoice, PlotForm, Walk,
};
use godot::prelude::Vector2;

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
pub(super) fn steepest<T>(most: u32, verdict: impl Fn(u32) -> Result<T, String>) -> (u32, Result<T, String>) {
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

// A court plot's limits on the slope fixture (round P13t): along the street, the steepest whole
// per cent, the form the ladder takes there (the gates' walk, the run's step) and the next
// grade's refusal; across it (rising and falling alike), the same.
pub(super) type CourtLimits = (&'static str, (u32, Walk, u8, &'static str), (u32, &'static str));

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

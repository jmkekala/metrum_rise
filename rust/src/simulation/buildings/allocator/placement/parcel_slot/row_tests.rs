// SPDX-License-Identifier: GPL-3.0-or-later

//! Row houses on generated plots (`PARCEL-13` round P13r2, `docs/parcels.md` section 21.4a):
//! both row houses of the Kuopio pack in the old form of the manifest (one entrance: the frozen
//! pack's row house 1, the pack's row house 2) and the doors pack's row house 1 in the new (an
//! entrance a dwelling), placed on residential-medium land (the joined plot the book gives their
//! recipe rectangles), flat at either end of the court and on the hillside fixture's grades up to
//! the limit recorded for each; every place proven by the game's lot proof, the entrance valid,
//! the ways inside the lot and every place's way ending at the main entrance (one door a
//! building), the kerb stop in front of the plot.

use super::plot_tests::{check_generated_plot, in_lot, place_generated};
use super::tests::ROW;
use super::{Forced, ParcelNeed};
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{
    add_street, blank_world, doors_entries, kuopio_rowhouse_2, plane, town_entries_with_kiosk,
};
use crate::simulation::parcels::book::tests::fill;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::{
    AssetPlots, DriveSide, PlotChoice, PlotForm, Walk, court_ladder,
};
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

// The hillside fixture's street (`tests.rs` `slope_street`) climbing `gradient`, with the row
// houses' registry, the land north of it painted residential medium.
fn row_street(gradient: Vector2) -> SimCore {
    let mut core = blank_world(|core| plane(core, gradient));
    core.replace_asset_registry(row_entries());
    add_street(
        &mut core,
        &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)],
    )
    .unwrap();
    core.adopt_pending_cell_lots();
    fill(
        &mut core,
        LineValue::Land(LandUse::ResidentialMedium),
        40.0,
        30.0,
    );
    core
}

// The row's plots of `asset` on residential-medium land.
fn row_plots<'a>(core: &'a SimCore, asset: &str) -> &'a AssetPlots {
    let entry = core.allocator.registry.get(asset).unwrap();
    match super::parcel_need(entry, LandUse::ResidentialMedium) {
        Some(ParcelNeed::Generated(plots @ AssetPlots::Row(_))) => plots,
        _ => panic!("{asset}: a row house's generated plot"),
    }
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

// Places the row house `asset` on the slope street's residential-medium land with what `force`
// forces, and checks it (`check_row`); `Ok` with its places and form, else the refusal's name.
fn row_on_slope(
    asset: &str,
    gradient: Vector2,
    force: Forced,
) -> Result<(usize, PlotForm), String> {
    let mut core = row_street(gradient);
    let index = place_generated(&mut core, asset, LandUse::ResidentialMedium, force)?;
    Ok(check_row(&core, index, &format!("{asset} {gradient:?}")))
}

/// Bar P13r2-2, flat: every row house is served by the row-house recipe (its plots made at
/// registration) and, placed on flat residential-medium land, stands on its generated plot with
/// its court at either end: every place proven by the lot proof (one a household), the entrance
/// valid, the ways inside the lot, every place's way to the main door, the kerb stop in front.
#[test]
fn every_row_house_stands_on_a_generated_plot_flat_at_either_end() {
    let mut found = Vec::new();
    for asset in ROWS {
        for side in [DriveSide::Right, DriveSide::Left] {
            let force = Forced {
                side: Some(side),
                ..Forced::default()
            };
            let (places, form) = row_on_slope(asset, Vector2::ZERO, force)
                .unwrap_or_else(|why| panic!("{asset} {side:?}: {why}"));
            assert_eq!(
                form,
                PlotForm::of_side(side),
                "{asset}: the first rung at its end"
            );
            found.push((asset, side, places));
        }
    }
    eprintln!("P13R2 rows flat: {found:?}");
    let want = |asset| match asset {
        ROW | DOORS_ROW => 6,
        ROW_2 => 4,
        _ => unreachable!(),
    };
    assert!(
        found
            .iter()
            .all(|&(asset, _, places)| places == want(asset)),
        "{found:?}"
    );
    // unforced, the court's end is the plot's (the hash of its key and generation)
    for asset in ROWS {
        let (_, form) = row_on_slope(asset, Vector2::ZERO, Forced::default()).unwrap();
        assert_eq!(form.step(), 0, "{asset}");
    }
}

// The steepest grades (per cent) each row house takes on a generated plot with its ladder
// (round P13r2), along the street and across it (rising and falling alike), found by
// `generated_row_slope_record` (2026-12-09): along, the steepest grade, the run's step the ladder
// takes there (the longest, 9.75 m) and the next grade's refusal; across, the steepest and the
// next refusal (the first rung). The first rung alone takes 11 % along for each. The authored
// lots' (the record's): row house 1 8 % along and 35 % across (18.3, `tests.rs`).
type RowLimits = (&'static str, (u32, u8, &'static str), (u32, &'static str));
const RAMP: &str = "SetbackRampTooSteep";
const LIMITS: [RowLimits; 3] = [
    (ROW, (27, 3, RAMP), (33, RAMP)),
    (ROW_2, (28, 3, RAMP), (34, RAMP)),
    // round P13m: the doors pack's row house states its six back doors and its facts' one ring
    // holds no garden fence, so their paths cross the gardens and widen the pad: 27 % before
    (DOORS_ROW, (26, 3, RAMP), (33, RAMP)),
];

/// Bar P13r2-2 on slopes: every row house stands on its generated plot at its recorded limit
/// along the street with the ladder's run there, and across it (rising and falling) on the first
/// rung, its places proven, a valid entrance and its ways inside the lot; one grade steeper is
/// refused with the recorded refusal.
#[test]
fn every_row_house_stands_on_its_slopes_and_is_refused_steeper() {
    for (asset, (along, step, along_next), (across, across_next)) in LIMITS {
        for (name, direction, limit, want, next) in [
            ("along", Vector2::new(1.0, 0.0), along, step, along_next),
            (
                "rising across",
                Vector2::new(0.0, 1.0),
                across,
                0,
                across_next,
            ),
            (
                "falling across",
                Vector2::new(0.0, -1.0),
                across,
                0,
                across_next,
            ),
        ] {
            let at = |percent: u32| {
                row_on_slope(
                    asset,
                    direction * (percent as f32 / 100.0),
                    Forced::default(),
                )
            };
            let (_, form) =
                at(limit).unwrap_or_else(|why| panic!("{asset} {name} {limit} %: {why}"));
            assert_eq!(
                form.step(),
                want,
                "{asset} {name} {limit} %: the ladder's run"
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

/// Every rung of each row house's ladder (the court's run 2 m longer a rung) stands flat, proven
/// as the first, at the first rung's end; every rung is as wide as the first and 2 m deeper than
/// the one before; a rung deeper than the parcel's depth's room is refused `NoFit`.
#[test]
fn every_rung_of_every_row_house_stands_flat() {
    for asset in ROWS {
        let core = row_street(Vector2::ZERO);
        let plots = row_plots(&core, asset);
        let first = plots.need();
        for (k, form) in court_ladder(false).into_iter().flatten().enumerate() {
            let choice = PlotChoice::row(form);
            let need = plots.layout_need(choice).unwrap();
            assert_eq!(need.width, first.width, "{asset} {form:?}: no wider");
            assert_eq!(
                need.depth,
                first.depth + 2_000 * k as i64,
                "{asset} {form:?}"
            );
            let force = Forced {
                side: Some(DriveSide::Right),
                only: Some((form.walk(), form.step())),
                ..Forced::default()
            };
            match row_on_slope(asset, Vector2::ZERO, force) {
                Ok((_, taken)) => assert_eq!(taken, form, "{asset}"),
                Err(why) => assert_eq!(why, "NoFit", "{asset} {form:?}"),
            }
        }
        // the joined walk is no form of a row
        let joined = PlotChoice::row(PlotForm::new(DriveSide::Right, Walk::Joined, 0));
        assert!(plots.layout_need(joined).is_none(), "{asset}");
    }
}

/// The record of each row house's forms on the slope fixture (round P13r2, as round P13t's
/// `court_form_record`): for each single run's step (the court at the right end) and the ladder,
/// the steepest whole per cent along the street and rising and falling across it, the next
/// grade's refusal, the step the ladder takes at its limit and each form's depth.
///
/// `$TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::row_tests::generated_row_slope_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-13 P13r2 record of the row houses' slope limits on generated plots"]
fn generated_row_slope_record() {
    for asset in ROWS {
        let core = row_street(Vector2::ZERO);
        let plots = row_plots(&core, asset);
        let need = |step| {
            plots.layout_need(PlotChoice::row(PlotForm::new(
                DriveSide::Right,
                Walk::Own,
                step,
            )))
        };
        let forces = (0..4u8).map(|step| Some((Walk::Own, step))).chain([None]);
        for only in forces {
            let force = Forced {
                side: Some(DriveSide::Right),
                only,
                ..Forced::default()
            };
            let depth = only.and_then(|(_, step)| need(step)).map(|need| need.depth);
            let mut line = format!("P13R2 {asset} {only:?} depth {depth:?}:");
            for (name, direction) in [
                ("along", Vector2::new(1.0, 0.0)),
                ("rising", Vector2::new(0.0, 1.0)),
                ("falling", Vector2::new(0.0, -1.0)),
            ] {
                let verdict =
                    |percent: u32| row_on_slope(asset, direction * (percent as f32 / 100.0), force);
                // the fixture's street itself is refused steeper than 33 % along it
                let most = if name == "along" { 33 } else { 50 };
                let (mut lo, mut hi) = (0u32, most + 1);
                while hi - lo > 1 {
                    let mid = (lo + hi) / 2;
                    if verdict(mid).is_ok() {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let step = verdict(lo).ok().map(|(_, form)| form.step());
                let next = verdict(lo + 1).err().unwrap_or_default();
                line += &format!(" {name} {lo} % step {step:?} (next: {next});");
            }
            eprintln!("{line}");
        }
        // the authored site on a zoning lot where the hillside matrices place one (the street's
        // middle, `place_kind_on_cell_lot`), as `tests.rs`' `on_ground`; the doors pack's row house
        // states no site
        if asset == DOORS_ROW {
            continue;
        }
        let mut line = format!("P13R2 {asset} authored lot:");
        for (name, direction) in [
            ("along", Vector2::new(1.0, 0.0)),
            ("rising", Vector2::new(0.0, 1.0)),
            ("falling", Vector2::new(0.0, -1.0)),
        ] {
            let verdict = |percent: u32| {
                use crate::nodes::sim::core::street_scene::place_kind_on_cell_lot;
                let mut core = row_street(direction * (percent as f32 / 100.0));
                let tangent = super::super::super::BuildingAllocator::sample_tangent_on_edge(
                    &core.region_graph,
                    0,
                    0.5,
                );
                let side = if tangent.x > 0.0 { -1.0 } else { 1.0 };
                place_kind_on_cell_lot(&mut core, asset, 0, 0.0, side, None).map(|_| ())
            };
            let (mut lo, mut hi) = (0u32, 51);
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

/// The registry's row houses: the recipe serves all three (bar P13r2-1's kinds), the old form
/// with its one entrance and the new with six. A smaller medium-density house (item 1 of round
/// P13r2's brief; the shipped pack has none): the house with a front door is served, one place
/// in a court of one column; the house with its door on a side face is refused `SideDoor` in
/// words, so it grows on no residential-medium parcel.
#[test]
fn the_row_house_recipe_serves_the_packs_row_houses() {
    let core = row_street(Vector2::ZERO);
    for (asset, entrances, households) in [(ROW, 1, 6), (ROW_2, 1, 4), (DOORS_ROW, 6, 6)] {
        let AssetPlots::Row(row) = row_plots(&core, asset) else {
            unreachable!()
        };
        assert_eq!(
            (row.inputs.entrances(), row.inputs.places()),
            (entrances, households),
            "{asset}"
        );
    }
    let medium = |asset: &str| {
        let entry = core.allocator.registry.get(asset).unwrap();
        let mut manifest = entry.manifest.clone();
        manifest.asset_id = format!("{}_medium", manifest.asset_id);
        manifest.asset_set = Some(manifest.asset_id.clone());
        manifest.building.as_mut().unwrap().density = Some("medium".to_owned());
        let mut registry = crate::assets::AssetRegistry::new();
        let id = manifest.qualified_id("kuopio-test");
        registry.register("kuopio-test", manifest, String::new());
        registry
            .get(&id)
            .unwrap()
            .plots
            .clone()
            .expect("the row-house recipe's kind")
    };
    let house = medium(super::tests::HOUSE).expect("a front door served");
    let AssetPlots::Row(row) = &*house else {
        panic!("a row's plots");
    };
    let layout = row.layout_of(PlotForm::of_side(DriveSide::Right)).unwrap();
    assert_eq!((layout.places(), layout.court_size()), (1, (1, 1)));
    let side = medium(super::tests::HOUSE_LEFT).expect_err("a side door refused");
    assert_eq!(
        side,
        crate::simulation::parcels::plot::PlotRefusal::Row(
            crate::simulation::parcels::plot::rows::RowRefusal::SideDoor
        )
    );
    assert_eq!(
        side.words(),
        "the main door does not open on the front face"
    );
}

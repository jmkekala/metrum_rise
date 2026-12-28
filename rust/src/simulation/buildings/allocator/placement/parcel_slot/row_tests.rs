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
use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
use crate::assets::test_pack::{doors_entries, kuopio_rowhouse_2, town_entries_with_kiosk};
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
    core.adopt_book_and_seal_take();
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

/// `PARCEL-47` test 4 (round P47-B1): row house 1 (`R` 40.78 m, its court's aisle 10 m from
/// `R`'s end) on plots of about 42 m beside a T across its street: at the court end nearest the
/// T its aisle's kerb cut lies in the mouth, so the row stands with its court at the far end,
/// the same row mirrored on the same rectangle where the plot's hash chose the near end, its 6
/// places proven. Between two T's 44 m apart both ends are in a mouth: the row is refused
/// `Site(DrivewayAtJunction)` and the land stays free (the scan offers it nothing).
#[test]
fn a_row_house_whose_court_falls_in_a_t_mouth_takes_the_other_end() {
    use super::plot_tests::{T_STEM, driveways_of, first_rung, junction_scene, other};
    use crate::nodes::sim::core::street_scene::place_on_free_land;
    // the plot's frame runs along +x here: the right end is the far end from a T at x = 0 for
    // land at x > 0, the near end for land at x < 0
    // plots of 42 m from 0.6 to 1.4 m off the T's axis (the near aisle's cut 1 to 1.8 m in the
    // mouth), each hashed by its own key
    let mut flipped = 0;
    let plots = [(0.6, 42.6), (0.8, 42.8), (1.0, 43.0), (1.2, 43.2), (1.4, 43.4)];
    let both = plots.iter().flat_map(|&(a, b)| {
        [((a, b, b - 2.0), DriveSide::Right), ((-b, -a, -a - 2.0), DriveSide::Left)]
    });
    for (at, far) in both {
        let (mut core, key) = junction_scene(&[T_STEM], at, LandUse::ResidentialMedium, &[]);
        let first = first_rung(&core, key, ROW).form().unwrap();
        let (index, _) = place_on_free_land(&mut core, ROW, key, true).unwrap();
        let (places, form) = check_row(&core, index, "beside a T");
        let drives = driveways_of(&core, index);
        eprintln!("P47 row {at:?}: first {first:?}, built {form:?}, {drives:?}");
        assert_eq!(places, 6);
        assert_eq!(form, first.on_side(far), "{at:?}");
        assert!(driveways_of(&core, index).iter().all(|d| d.2), "{at:?}");
        flipped += usize::from(first.side() == other(far));
    }
    assert!(flipped > 0, "a hash at the near end");
    // between two T's: both ends refused, the land free
    let stems = [T_STEM, (44.0, 44.0, 150.0)];
    let at = (1.0, 43.0, 41.0);
    let (mut core, key) = junction_scene(&stems, at, LandUse::ResidentialMedium, &[ROW]);
    assert_eq!(
        place_on_free_land(&mut core, ROW, key, true).err().as_deref(),
        Some("Site(DrivewayAtJunction)")
    );
    let found = super::growth_tests::scan(&mut core);
    assert!(found.residential.is_empty(), "{:?}", found.residential.len());
    assert!(core.parcels.free_parcel(key).is_some(), "the land stays free");
}

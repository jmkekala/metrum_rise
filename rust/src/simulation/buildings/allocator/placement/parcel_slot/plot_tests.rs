// SPDX-License-Identifier: GPL-3.0-or-later

//! Houses on generated plots (`PARCEL-13` rounds P13c and P13s, `docs/parcels.md` sections
//! 21.12 and 21.16): every house of the frozen test pack placed on a residential-low parcel, on
//! both drive sides its door allows, flat and on the hillside fixture's grades up to the limit
//! recorded for it, the ladder of forms choosing its walk and front gap; each place proven by
//! the game's lot proof, the entrance valid, the walk and the stop ways inside the lot.

use super::tests::{HOUSE, HOUSE_LEFT, HOUSE_RIGHT, slope_street};
use super::{Forced, ParcelSlotRejection, parcel_need};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{LandId, LandKind, LotRect};
use crate::simulation::parcels::book::tests::block_at;
use crate::simulation::parcels::joined::PlotRequest;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::{DoorFace, DriveSide, PlotForm, Walk};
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

// Places the house `asset` with what `force` forces of its plot (its drive side, its street's
// line, or one form alone) on the parcel the book picks for its recipe rectangle in the block of
// the slope street (`slope_street`), through the allocator's slot and placement; the building's
// index, or the refusal by name.
fn place_house(core: &mut SimCore, asset: &str, force: Forced) -> Result<usize, String> {
    place_generated(core, asset, LandUse::ResidentialLow, force)
}

// Places `asset` on the parcel (or joined plot) the book picks for its recipe rectangle on
// `land_use` in the block of the slope street (`slope_street`), through the allocator's slot and
// placement, with what `force` forces of a house's plot; the building's index, or the refusal by
// name. Shared with the shops' tests (`shop_tests.rs`, round P13e2).
pub(super) fn place_generated(
    core: &mut SimCore,
    asset: &str,
    land_use: LandUse,
    force: Forced,
) -> Result<usize, String> {
    core.adopt_book_and_seal_take();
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
    let road_block = book.block(block).unwrap().clone();
    let slot = core
        .allocator
        .resolve_parcel_slot_on(
            asset,
            &plot,
            &road_block,
            (core.config.zone_cell_m, &core.zone_profiles, &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
            ),
            core.demand.runtime_catalog(),
            force,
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
    core.adopt_book_and_seal_take();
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

/// The street side of the house `index` standing on a generated plot (round P13s): its side's
/// stable key, the street's line that key picks and the top step its parcel's depth's room
/// allows at its rectangle's start, read from the roads as they stand now (the block whose
/// origin is the saved rectangle's and whose street edge holds the plot's frontage). `None`
/// when no side is found. Allocates; tests only.
pub(crate) fn street_line_of(core: &SimCore, index: usize) -> Option<(u64, u8, u8)> {
    use crate::simulation::parcels::check::frontage_flags;
    use crate::simulation::parcels::place::Plot;
    use crate::simulation::parcels::plot::{
        GAP_STEP_MM, MAX_GAP_STEP, line_of_key, street_side_key,
    };
    use crate::simulation::parcels::rect::rect_depth_room;
    use crate::simulation::parcels::types::Block;
    let b = &core.allocator.buildings[index];
    let form = b.plot_choice.and_then(|choice| choice.form());
    let (LandKind::Built(id), Some(form)) = (b.parcel_id.kind(), form) else {
        return None;
    };
    let (record, saved) = (core.parcels.built().get(id)?, core.parcels.built().site(id)?);
    let plots = (core.allocator.registry.get(&b.asset_id))?.plots.as_ref()?.as_ref().ok()?;
    let least = plots.layout_need(crate::simulation::parcels::plot::PlotChoice::side(form.side()))?;
    let rect = saved.rect(&least);
    let o = saved.block_origin;
    let polygon: Vec<_> = record.polygon.iter().map(|p| [p[0] - o[0], p[1] - o[1]]).collect();
    let mut front = Vec::new();
    // the blocks that can hold parcels: the store's closed blocks and the book's zoned blocks of
    // open land (round U2b)
    let closed = core.parcels.store().road_blocks().blocks.into_iter();
    let closed = closed.filter(|b| b.land == crate::simulation::parcels::blocks::BlockLand::Closed);
    let open = core.parcels.open_blocks().iter().map(|(_, e)| e.block.clone());
    for block in closed.chain(open) {
        if block.origin != o {
            continue;
        }
        let Ok(whole) = Block::new(&block.input) else {
            continue;
        };
        frontage_flags(&whole, &polygon, &mut front);
        let plot = Plot { origin: o, polygon: &polygon, front: &front };
        if let Some(key) = street_side_key(&block.input, &plot, &rect) {
            let spare = rect_depth_room(&polygon, &rect) - least.depth;
            let top = (spare / GAP_STEP_MM).clamp(0, i64::from(MAX_GAP_STEP)) as u8;
            return Some((key, line_of_key(key), top));
        }
    }
    None
}

// A house's verdict on the slope street climbing `gradient` with `force` forced: `Ok` with the
// plot form it took and its checks passed, else the refusal's name.
fn on_slope(asset: &str, gradient: Vector2, force: Forced) -> Result<PlotForm, String> {
    let mut core = slope_street(gradient, HOUSE);
    let index = place_house(&mut core, asset, force)?;
    check_generated_plot(&core, index, &format!("{asset} {gradient:?}"));
    let choice = core.allocator.buildings[index].plot_choice;
    Ok(choice.and_then(|c| c.form()).expect("a plot form"))
}

// The ladder on the drive side `side`, at the street's line of `line` steps.
fn ladder_at(side: DriveSide, line: u8) -> Forced {
    Forced {
        side: Some(side),
        line: Some(line),
        only: None,
    }
}

// The steepest grades (per cent) each house takes on a generated plot with its ladder at the
// 6 m street's line (round P13s), on each drive side its door allows, along the street and
// across it (rising and falling alike), the plot form taken at the limit along (its walk and
// front gap); the next grade is refused by the setback ramp, or by the fixture's street itself
// (`street`, which no grade past 33 % builds). Found by `generated_plot_slope_record`
// (2026-12-08); against the authored lots' 14 % and 30 % (`house_1`) and 13 % and 35 % (the
// turned houses), section 18.3.
const LIMITS: [(&str, DriveSide, u32, u32, Walk, i64); 8] = [
    (HOUSE, DriveSide::Right, 30, 36, Walk::Joined, 12_000),
    (HOUSE, DriveSide::Left, 33, 36, Walk::Joined, 12_000),
    (HOUSE_2, DriveSide::Right, 30, 36, Walk::Joined, 12_000),
    (HOUSE_2, DriveSide::Left, 33, 36, Walk::Joined, 12_000),
    (HOUSE_LEFT, DriveSide::Left, 33, 37, Walk::Own, 12_000),
    (HOUSE_LEFT_2, DriveSide::Left, 33, 37, Walk::Own, 12_000),
    (HOUSE_RIGHT, DriveSide::Right, 31, 37, Walk::Own, 12_000),
    (HOUSE_RIGHT_2, DriveSide::Right, 31, 37, Walk::Own, 12_000),
];

// A verdict on the slope street, a grade the fixture's street itself refuses (its commit
// panics in `slope_street`) reading as the refusal `street`.
fn verdict(asset: &str, gradient: Vector2, force: Forced) -> Result<PlotForm, String> {
    std::panic::catch_unwind(|| on_slope(asset, gradient, force))
        .unwrap_or_else(|_| Err("street".to_owned()))
}

/// Bars P13c-2 and P13s-3: every house of the pack, on both drive sides its door allows, stands
/// on a generated plot on flat ground (the first rung: its own walk at the street's line) and at
/// its recorded limit along the street and across it (rising and falling) with the form its
/// ladder takes there, with every place proven, a valid entrance and its ways inside the lot;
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
    for (asset, side, along, across, walk, gap) in LIMITS {
        assert!(sides_of(&flat, asset).contains(&side), "{asset} {side:?}");
        let force = ladder_at(side, 0);
        assert_eq!(
            on_slope(asset, Vector2::ZERO, force),
            Ok(PlotForm::of_side(side)),
            "{asset} {side:?} flat"
        );
        // every rung of its ladder stands on level ground, each checked
        let face = sides_of(&flat, asset).len();
        let walks: &[Walk] = if face == 2 { &[Walk::Own, Walk::Joined] } else { &[Walk::Own] };
        for &walk in walks {
            for step in 0..=3u8 {
                let only = Forced { side: Some(side), line: Some(0), only: Some((walk, step)) };
                let form = on_slope(asset, Vector2::ZERO, only);
                assert_eq!(form, Ok(PlotForm::new(side, walk, step)), "{asset} {walk:?} {step}");
            }
        }
        for (name, direction, limit) in [
            ("along", Vector2::new(1.0, 0.0), along),
            ("rising across", Vector2::new(0.0, 1.0), across),
            ("falling across", Vector2::new(0.0, -1.0), across),
        ] {
            let grade = |percent: u32| direction * (percent as f32 / 100.0);
            let at = on_slope(asset, grade(limit), force);
            assert!(at.is_ok(), "{asset} {side:?} {name} {limit} %: {at:?}");
            if name == "along" {
                let form = at.unwrap();
                assert_eq!((form.walk(), form.gap_mm()), (walk, gap), "{asset} {side:?}");
            }
            let next = verdict(asset, grade(limit + 1), force);
            let refusal = next.as_ref().map_err(String::as_str);
            assert!(
                matches!(refusal, Err("SetbackRampTooSteep" | "street")),
                "{asset} {side:?} {name} {} %: {next:?}",
                limit + 1
            );
        }
    }
}

// The largest whole per cent in 0..=50 at which `asset` builds with `force` along `direction`,
// the ground's verdicts being monotone in the grade (a ladder passes where any rung does), with
// the form taken there and the next grade's refusal.
fn limit_of(asset: &str, direction: Vector2, force: Forced) -> (u32, Option<PlotForm>, String) {
    let at = |percent: u32| verdict(asset, direction * (percent as f32 / 100.0), force);
    let (mut lo, mut hi) = (0u32, 51u32);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if at(mid).is_ok() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo, at(lo).ok(), at(lo + 1).err().unwrap_or_default())
}

/// The record behind `LIMITS` and `docs/parcels.md` section 21.16's table: each house's steepest
/// grade on a generated plot, per drive side, along the street and rising and falling across it,
/// by bisection over whole per cents up to 50 %, with the next grade's refusal: for every single
/// form (its walk and front gap, tried alone), and for the ladder at each street's line.
///
/// `$TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::plot_tests::generated_plot_slope_record --exact --ignored --nocapture`
#[test]
#[ignore = "PARCEL-13 P13s record of the houses' slope limits on generated plots"]
fn generated_plot_slope_record() {
    let flat = slope_street(Vector2::ZERO, HOUSE);
    let directions = [
        ("along", Vector2::new(1.0, 0.0)),
        ("rising", Vector2::new(0.0, 1.0)),
        ("falling", Vector2::new(0.0, -1.0)),
    ];
    for asset in HOUSES {
        let front = sides_of(&flat, asset).len() == 2;
        for side in sides_of(&flat, asset) {
            let walks: &[Walk] = if front { &[Walk::Own, Walk::Joined] } else { &[Walk::Own] };
            let mut forms: Vec<(String, Forced)> = Vec::new();
            for &walk in walks {
                for step in 0..=3u8 {
                    let only = Some((walk, step));
                    let force = Forced { side: Some(side), line: Some(0), only };
                    forms.push((format!("form {walk:?} {} m", 6 + 2 * step), force));
                }
            }
            for line in 0..=2u8 {
                forms.push((format!("ladder at {} m", 6 + 2 * line), ladder_at(side, line)));
            }
            for (label, force) in forms {
                let mut out = format!("P13S slope {asset} {side:?} {label}:");
                for (name, direction) in directions {
                    let (limit, form, next) = limit_of(asset, direction, force);
                    let took = form.map(|f| format!("{:?} {}", f.walk(), f.gap_mm()));
                    out += &format!(" {name} {limit} % ({took:?}, next: {next});");
                }
                eprintln!("{out}");
            }
        }
    }
}

/// Bar P13u-2 on the painted town's land (round P13u, a plot stands along one street): every
/// level-1 asset of the stock with generated plots on every free parcel of a land use with its
/// recipe: no frame off its street (`corner_tests::Sweep`), printed with the corner plots and
/// the Driveways' and street ends' farthest distances from the street edge.
#[test]
fn every_generated_plot_of_the_painted_town_stands_along_its_street() {
    use crate::simulation::parcels::check::frontage_flags;
    use crate::simulation::parcels::place::Plot;
    use crate::simulation::parcels::plot::Recipe;
    use crate::simulation::parcels::plot::corner_tests::{Sweep, sweep_plot};
    use crate::simulation::parcels::rect::RectScratch;
    use crate::simulation::parcels::types::Block;
    let mut core = super::tests::painted_town();
    core.adopt_book_and_seal_take();
    let registry = &core.allocator.registry;
    let assets: Vec<_> = (registry.qualified_ids())
        .filter_map(|id| {
            let entry = registry.get(id)?;
            let level = entry.manifest.building.as_ref()?.level;
            let plots = entry.plots.as_ref()?.as_ref().ok()?;
            (level == 1).then_some(&**plots)
        })
        .collect();
    let (mut scratch, mut front, mut sweep) = (RectScratch::default(), Vec::new(), Sweep::default());
    let book = &core.parcels;
    for (key, free) in book.painted_blocks() {
        let road_block = book.block(key).unwrap();
        let whole = Block::new(&road_block.input).unwrap();
        for i in 0..free.cut.free as usize {
            let Some(recipe) = free.cut.land_use[i].and_then(Recipe::of_land_use) else {
                continue;
            };
            let polygon = &free.cut.parcels[i].polygon;
            frontage_flags(&whole, polygon, &mut front);
            let plot = Plot { origin: road_block.origin, polygon, front: &front };
            for plots in assets.iter().filter(|plots| plots.recipe() == recipe) {
                let streets = &road_block.input;
                sweep_plot(&plot, plots, streets, free.keys[i], &mut scratch, &mut sweep);
            }
        }
    }
    eprintln!("P13U_SWEEP painted town {sweep:?}");
    assert!(sweep.plots > 0);
    assert_eq!((sweep.turning_chord, sweep.not_along), (0, 0), "{sweep:?}");
}

/// Bar P13s-1 on the painted town's land (the grid town of `tests::painted_town`: its block of
/// houses and the large land west of the grid): every free residential-low parcel's plot for
/// `house_1`, its street side found under its rectangle; one street side, one line (each plot at
/// its side's line, or the steps its depth's room holds where that is less); the lines that
/// occur and the parcels the depth holds back, printed for the record.
#[test]
fn every_street_side_of_the_painted_town_has_one_line() {
    use crate::simulation::parcels::check::frontage_flags;
    use crate::simulation::parcels::place::Plot;
    use crate::simulation::parcels::plot::{line_of_key, plot_on, street_side_key};
    use crate::simulation::parcels::rect::RectScratch;
    use crate::simulation::parcels::types::Block;
    use std::collections::{BTreeMap, BTreeSet};
    let mut core = super::tests::painted_town();
    core.adopt_book_and_seal_take();
    let entry = core.allocator.registry.get(HOUSE).unwrap();
    let Some(Ok(plots)) = entry.plots.as_ref() else {
        panic!("{HOUSE}: plots");
    };
    let crate::simulation::parcels::plot::AssetPlots::House(house) = &**plots else {
        panic!("{HOUSE}: a house");
    };
    let (mut scratch, mut front) = (RectScratch::default(), Vec::new());
    let mut sides: BTreeMap<u64, BTreeSet<u8>> = BTreeMap::new();
    let (mut plots, mut held_back) = (0, 0);
    let book = &core.parcels;
    for (key, free) in book.painted_blocks() {
        let road_block = book.block(key).unwrap();
        let whole = Block::new(&road_block.input).unwrap();
        for i in 0..free.cut.free as usize {
            if free.cut.land_use[i] != Some(LandUse::ResidentialLow) {
                continue;
            }
            let polygon = &free.cut.parcels[i].polygon;
            frontage_flags(&whole, polygon, &mut front);
            let plot = Plot { origin: road_block.origin, polygon, front: &front };
            let streets = &road_block.input;
            let Ok(on) = plot_on(&plot, streets, free.keys[i], 0, &house.inputs, &mut scratch)
            else {
                continue;
            };
            plots += 1;
            let side = street_side_key(streets, &plot, &on.placed.rect).expect("a street side");
            let line = line_of_key(side);
            assert_eq!(on.line, line.min(on.top));
            if on.top < line {
                held_back += 1;
            } else {
                sides.entry(side).or_default().insert(on.line);
            }
        }
    }
    for (side, lines) in &sides {
        assert_eq!(lines.len(), 1, "street side {side:#x}: {lines:?}");
    }
    let lines: BTreeSet<u8> = sides.values().flatten().copied().collect();
    eprintln!(
        "P13S painted town: {plots} house plots on {} street sides, lines (steps) {lines:?}, \
         {held_back} held back by their depth",
        sides.len()
    );
    assert!(plots > 0 && !sides.is_empty());
}

/// `PARCEL-47`'s scene (round P47-B1, the design's smallest cases): on the blank world a street
/// along x from -150 to 150 m, with a cross street from `(x, 0)` to `(ex, ez)` for each
/// `(x, ex, ez)` of `stems` (`[T_STEM]` a T whose stem runs to `+z`, across the street from the
/// land; `CROSSING` a crossing), `assets` alone in the registry (the frozen stock for none), and
/// the street's `-z` side zoned `land_use` by one stroke 12 m off its centre line from
/// `x = from` to `x = to` (a stroke ends at its side's end). The world and the key of the free
/// parcel holding `(at, -17)`.
pub(crate) fn junction_scene(
    stems: &[(f32, f32, f32)],
    at: (f32, f32, f32),
    land_use: LandUse,
    assets: &[&str],
) -> (SimCore, u64) {
    junction_scene_on(&[(-150.0, 0.0), (150.0, 0.0)], stems, at, land_use, assets)
}

/// [`junction_scene`] with the street through the points `street` (metres, `(x, z)`) in place
/// of the straight one.
pub(crate) fn junction_scene_on(
    street: &[(f32, f32)],
    stems: &[(f32, f32, f32)],
    (from, to, at): (f32, f32, f32),
    land_use: LandUse,
    assets: &[&str],
) -> (SimCore, u64) {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, free_parcel_at};
    use crate::assets::test_pack::test_pack_entries;
    use crate::simulation::parcels::frontage::LineValue;
    let v = Vector2::new;
    let mut core = blank_world(|_| {});
    if assets.is_empty() {
        super::tests::install_stock(&mut core);
    } else {
        core.replace_asset_registry(test_pack_entries(assets, true).unwrap());
    }
    let points: Vec<Vector2> = street.iter().map(|&(x, z)| v(x, z)).collect();
    add_street(&mut core, &points).unwrap();
    for &(x, ex, ez) in stems {
        add_street(&mut core, &[v(x, 0.0), v(ex, ez)]).unwrap();
    }
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    let mm = |x: f32| [(f64::from(x) * 1000.0).round() as i64, -12_000];
    let written = core.zone_stretch(mm(from), mm(to), LineValue::Land(land_use));
    assert!(matches!(written, Some(Ok(_))), "{written:?}");
    let key = free_parcel_at(&mut core, v(at, -17.0)).expect("a free parcel");
    (core, key)
}

/// [`junction_scene`]'s T: a stem from the origin to `+z`, across the street from the land.
pub(crate) const T_STEM: (f32, f32, f32) = (0.0, 0.0, 150.0);
/// [`junction_scene`]'s crossing at the origin.
pub(crate) const CROSSING: [(f32, f32, f32); 2] = [T_STEM, (0.0, 0.0, -150.0)];

/// Each Driveway of the building `index` on its front road, in anchor order: its world x, its
/// station, and whether its kerb cut lies wholly between the junction mouths (the junction
/// rule's one measure, `kerb_cut_clear_of_junctions`).
pub(crate) fn driveways_of(core: &SimCore, index: usize) -> Vec<(f32, f32, bool)> {
    use crate::simulation::buildings::allocator::{BuildingAllocator, building_local_xz_basis};
    let b = &core.allocator.buildings[index];
    let site = core.allocator.site_of(index).unwrap();
    let (bx, bz) =
        building_local_xz_basis(b.facing_dir, site.asset.manifest.building_frontage_forward());
    let edge = core.region_graph.edge(b.edge_idx);
    (site.anchors.iter())
        .filter(|a| a.anchor_type == crate::assets::AnchorType::Driveway)
        .map(|a| {
            let at = Vector2::new(b.center_x, b.center_y) + bx * a.position[0] + bz * a.position[2];
            let geometry = &edge.physical_geometry;
            let station = BuildingAllocator::project_point_to_polyline_s(geometry, at);
            let width = a.width_m.unwrap_or(3.0);
            let clear =
                crate::simulation::parking::kerb_cut_clear_of_junctions(edge, station, width);
            (at.x, station, clear)
        })
        .collect()
}

/// The first rung `parcel_pose` gives `asset` on the plot growth gives it at the free parcel
/// `key` (`free_land_plot`: the parcel, or the joined plot it starts): a house's drive side or a
/// row's court end by the plot's hash (21.3 step 2), which `PARCEL-47`'s ladder starts from.
pub(crate) fn first_rung(
    core: &SimCore,
    key: u64,
    asset: &str,
) -> crate::simulation::parcels::plot::PlotChoice {
    use crate::simulation::parcels::rect::RectScratch;
    let land_use = core.parcels.free_parcel(key).and_then(|f| f.land_use).unwrap();
    let need = parcel_need(core.allocator.registry.get(asset).unwrap(), land_use).unwrap();
    let plot = super::growth::free_land_plot(&core.parcels, key, &need, &mut RectScratch::default())
        .expect("a plot");
    let block = core.parcels.block(plot.block).unwrap();
    let land = (plot.key, plot.generation);
    let plot = super::plot_of(&plot);
    let graph = &core.region_graph;
    let pose = super::parcel_pose(&need, &plot, land, block, graph, &mut RectScratch::default());
    pose.ok().and_then(|pose| pose.choice).expect("a generated plot's first rung")
}

// The other drive side.
pub(crate) fn other(side: DriveSide) -> DriveSide {
    match side {
        DriveSide::Right => DriveSide::Left,
        DriveSide::Left => DriveSide::Right,
    }
}

// The first rung `free_land_pose` gives the house `asset` on the free parcel `key`: its drive
// on the hash's side (21.3 step 2), which `PARCEL-47`'s ladder starts from.
fn hash_form(core: &SimCore, key: u64, asset: &str) -> PlotForm {
    let (.., choice) = (core.allocator)
        .free_land_pose(&core.parcels, key, asset, &core.region_graph)
        .expect("a pose");
    choice.and_then(|c| c.form()).expect("a house's form")
}

// The drive side of [`hash_form`].
fn hash_side(core: &SimCore, key: u64, asset: &str) -> DriveSide {
    hash_form(core, key, asset).side()
}

/// `PARCEL-47` test 1 (round P47-B1): a front-door house whose hash puts its drive in the
/// mouth of a T across its street (station 7.65 of the edge from the junction, the mouth 10 m)
/// stands on the other drive side, the same house mirrored on the same rectangle (station
/// 18.35), its places proven; the same parcel on a plain street keeps the hash's side.
#[test]
fn a_house_whose_drive_falls_in_a_t_mouth_stands_on_the_other_side() {
    use crate::nodes::sim::core::street_scene::place_on_free_parcel;
    let at = (3.0, 23.0, 13.0);
    let (mut core, key) = junction_scene(&[T_STEM], at, LandUse::ResidentialLow, &[]);
    let hash = hash_side(&core, key, HOUSE);
    let index = place_on_free_parcel(&mut core, HOUSE, key).unwrap();
    let choice = core.allocator.buildings[index].plot_choice.unwrap();
    let drives = driveways_of(&core, index);
    eprintln!("P47 T mouth: hash {hash:?}, built {choice:?}, drives {drives:?}");
    assert_eq!(choice.drive_side(), Some(other(hash)));
    assert_eq!(drives.len(), 1);
    assert!((drives[0].1 - 18.35).abs() < 0.01 && drives[0].2, "{drives:?}");
    assert!(check_generated_plot(&core, index, "T mouth") > 0);
    // the plain street: no mouth, the hash's side
    let (mut core, key) = junction_scene(&[], at, LandUse::ResidentialLow, &[]);
    let hash = hash_side(&core, key, HOUSE);
    let index = place_on_free_parcel(&mut core, HOUSE, key).unwrap();
    let choice = core.allocator.buildings[index].plot_choice.unwrap();
    let drives = driveways_of(&core, index);
    eprintln!("P47 plain: hash {hash:?}, built {choice:?}, drives {drives:?}");
    assert_eq!(choice.drive_side(), Some(hash));
    assert!((drives[0].0 - 7.65).abs() < 0.01 && drives[0].2, "{drives:?}");
    check_generated_plot(&core, index, "plain");
}

/// `PARCEL-47` test 2: the corner parcel of a crossing, its frontage 18.0 m (0.3 m over the
/// house's rectangle) and 18.7 m (the drive 0.35 m further from the mouth: the 1.8 m way in
/// proven before the rule, the 3 m kerb cut still 0.5 m in the mouth), the hash's drive on the
/// corner side: both houses flip, the drive away from the corner, every place proven.
#[test]
fn a_corner_house_whose_drive_falls_in_the_mouth_flips() {
    use crate::nodes::sim::core::street_scene::place_on_free_parcel;
    for (name, at) in [("18.0", (25.0, -30.0, 22.0)), ("18.7", (25.7, -30.0, 22.7))] {
        let (mut core, key) = junction_scene(&CROSSING, at, LandUse::ResidentialLow, &[]);
        let hash = hash_side(&core, key, HOUSE);
        let index = place_on_free_parcel(&mut core, HOUSE, key).unwrap();
        let b = &core.allocator.buildings[index];
        let choice = b.plot_choice.unwrap();
        let drives = driveways_of(&core, index);
        eprintln!("P47 corner {name}: hash {hash:?}, built {choice:?}, drives {drives:?}");
        assert_eq!(choice.drive_side(), Some(other(hash)), "{name}");
        // the drive beyond the house from the corner at x = 0
        assert!(drives[0].0 > b.center_x && drives[0].2, "{name}: {drives:?}");
        check_generated_plot(&core, index, name);
    }
}

/// `PARCEL-47` test 3: a side-door house has no other side (its way runs down its drive on its
/// door's side): on a parcel beside a T's mouth the one whose door faces the junction is refused
/// `Site(DrivewayAtJunction)`, and the hour's scan stands the other house there.
#[test]
fn a_side_door_house_whose_drive_falls_in_the_mouth_is_refused() {
    use crate::nodes::sim::core::street_scene::place_on_free_parcel;
    let at = (1.0, 25.0, 13.0);
    let both = [HOUSE_LEFT, HOUSE_RIGHT];
    let mut refused = Vec::new();
    for asset in both {
        let (mut core, key) = junction_scene(&[T_STEM], at, LandUse::ResidentialLow, &both);
        let placed = place_on_free_parcel(&mut core, asset, key);
        eprintln!("P47 side door {asset}: {:?}", placed.as_ref().map(|&i| driveways_of(&core, i)));
        match placed {
            Ok(index) => {
                let drives = driveways_of(&core, index);
                assert!(drives.iter().all(|d| d.2), "{asset}: {drives:?}");
                check_generated_plot(&core, index, asset);
            }
            Err(why) => {
                assert_eq!(why, "Site(DrivewayAtJunction)", "{asset}");
                refused.push(asset);
            }
        }
    }
    assert_eq!(refused.len(), 1, "{refused:?}");
    // the scan offers the parcel the house that stands, which builds at its minute
    let (mut core, key) = junction_scene(&[T_STEM], at, LandUse::ResidentialLow, &both);
    let found = super::growth_tests::scan(&mut core);
    let offered: Vec<_> = (found.residential.iter())
        .filter(|c| c.action.parcel_id == LandId::free(key))
        .map(|c| c.action.clone())
        .collect();
    assert_eq!(offered.len(), 1, "{offered:?}");
    assert_ne!(offered[0].asset_id, refused[0]);
    let index = super::growth_tests::execute(&mut core, &offered[0]).unwrap();
    assert!(driveways_of(&core, index).iter().all(|d| d.2));
}

/// `PARCEL-47` test 7: the hour's scan and the spawn at its minute take the same step of the
/// ladder (both through `climb`): on the T-mouth parcel of test 1, the house alone in the
/// registry, the hash's side tried alone is refused at the junction, the scan offers the house,
/// and its spawn at its minute builds it with the other side's first rung's byte.
#[test]
fn the_scans_candidate_resolves_at_its_minute_on_the_same_side() {
    let at = (3.0, 23.0, 13.0);
    let (mut core, key) = junction_scene(&[T_STEM], at, LandUse::ResidentialLow, &[HOUSE]);
    let hash = hash_form(&core, key, HOUSE);
    // the hash's side's first rung tried alone (`Forced::only`): in the mouth
    let plot = core.parcels.free_parcel_to_build(key).unwrap();
    let block = core.parcels.block(plot.block).unwrap().clone();
    let force = Forced {
        side: Some(hash.side()),
        line: None,
        only: Some((Walk::Own, hash.step())),
    };
    let alone = core.allocator.resolve_parcel_slot_on(
        HOUSE,
        &plot,
        &block,
        (core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &core.transit_network.roadbed, &core.heightmap),
        core.demand.runtime_catalog(),
        force,
    );
    use crate::simulation::buildings::allocator::DemandSpawnPlacementRejection::DrivewayAtJunction;
    assert_eq!(alone.err(), Some(ParcelSlotRejection::Site(DrivewayAtJunction)));
    let found = super::growth_tests::scan(&mut core);
    let offered: Vec<_> = (found.residential.iter())
        .filter(|c| c.action.parcel_id == LandId::free(key))
        .map(|c| c.action.clone())
        .collect();
    assert_eq!(offered.len(), 1, "the scan stands the house: {offered:?}");
    let index = super::growth_tests::execute(&mut core, &offered[0]).unwrap();
    let choice = core.allocator.buildings[index].plot_choice.unwrap();
    assert_eq!(choice.form(), Some(hash.on_side(other(hash.side()))));
    assert!(driveways_of(&core, index).iter().all(|d| d.2));
}

/// `PARCEL-47` test 9 (21.3 step 2): the other side's first rung passes the street-end guard the
/// first rung passed (`street_end_off`). The main street runs on past the parcel's T mouth and
/// bends away from the land: with the bend at x = 14 m, 24 m down over 100 m, the hash's drive
/// (left) falls in the mouth and the other side's would end more than 1.25 m off the turning
/// street edge, so the house is refused `DrivewayOffStreet` (the paint's "A driveway here would
/// miss the street") and the land stays free; its twin, the bend at x = 16 m, 20 m down, keeps
/// the other side within the guard and flips, its places proven.
#[test]
fn a_flip_whose_other_side_misses_the_street_is_refused_by_the_street_end_guard() {
    use super::growth::free_land_plot;
    use crate::nodes::sim::core::street_scene::place_on_free_parcel;
    use crate::nodes::sim::paint::refusal_line;
    use crate::simulation::buildings::allocator::DemandSpawnPlacementRejection::DrivewayAtJunction;
    use crate::simulation::parcels::rect::RectScratch;
    for (bend, drop, off) in [(14.0, 24.0, true), (16.0, 20.0, false)] {
        let street = [(-150.0, 0.0), (bend, 0.0), (bend + 100.0, -drop)];
        let at = (3.0, 26.0, 10.0);
        let (mut core, key) =
            junction_scene_on(&street, &[T_STEM], at, LandUse::ResidentialLow, &[]);
        let entry = core.allocator.registry.get(HOUSE).unwrap();
        let need = parcel_need(entry, LandUse::ResidentialLow).unwrap();
        let plot = free_land_plot(&core.parcels, key, &need, &mut RectScratch::default()).unwrap();
        let block = core.parcels.block(plot.block).unwrap().clone();
        let land = (plot.key, plot.generation);
        let graph = &core.region_graph;
        let mut scratch = RectScratch::default();
        let pose = super::parcel_pose(&need, &super::plot_of(&plot), land, &block, graph, &mut scratch)
            .unwrap();
        let first = pose.choice.unwrap();
        eprintln!("P47 guard bend {bend}: first {first:?}, other_off {}", pose.other_off);
        assert_eq!(first.drive_side(), Some(DriveSide::Left), "bend {bend}");
        assert_eq!(pose.other_off, off, "bend {bend}");
        // the hash's side, its walk and step, alone: its drive in the mouth
        let alone = core.allocator.resolve_parcel_slot_in_form(
            HOUSE,
            &plot,
            &block,
            core.config.zone_cell_m,
            &core.zone_profiles,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            (first.form().unwrap().walk(), first.form().unwrap().step()),
        );
        assert_eq!(alone.err(), Some(ParcelSlotRejection::Site(DrivewayAtJunction)), "bend {bend}");
        let placed = place_on_free_parcel(&mut core, HOUSE, key);
        if off {
            let refusal = placed.unwrap_err();
            assert_eq!(refusal, "DrivewayOffStreet");
            assert_eq!(refusal_line(&refusal), "A driveway here would miss the street");
            assert!(core.parcels.free_parcel(key).is_some(), "the land stays free");
        } else {
            let index = placed.unwrap();
            let choice = core.allocator.buildings[index].plot_choice.unwrap();
            assert_eq!(choice.drive_side(), Some(DriveSide::Right));
            assert!(driveways_of(&core, index).iter().all(|d| d.2));
            assert!(check_generated_plot(&core, index, "guard twin") > 0);
        }
    }
}

// Every pose of the painted town's free land: for every painted block, every zoned free parcel
// and every distinct need of the registry's assets on its land use (ids sorted), the landing's
// pose (`landing_pose`: the lot, else the whole parcel) folded into one hash of its exact bits
// (on a lot, centre, facing, edge, side; or the refusal), with the count of pairs, of poses
// that stand and of guard refusals.
fn painted_town_poses(core: &SimCore) -> (u64, u32, u32, u32) {
    use crate::simulation::parcels::hash::mix;
    use crate::simulation::parcels::lot::LotScratch;
    use crate::simulation::parcels::rect::RectScratch;
    use crate::simulation::parcels::types::Block;
    let (book, registry) = (&core.parcels, &core.allocator.registry);
    let mut ids: Vec<&str> = registry.qualified_ids().collect();
    ids.sort_unstable();
    let (mut lot, mut scratch) = (LotScratch::default(), RectScratch::default());
    let (mut hash, mut pairs, mut stands, mut guard) = (0u64, 0, 0, 0);
    for (key, entry) in book.painted_blocks() {
        let Some(block) = book.block(key) else {
            continue;
        };
        let Ok(whole) = Block::new(&block.input) else {
            continue;
        };
        for i in 0..entry.cut.free as usize {
            let Some(land_use) = entry.cut.land_use[i] else {
                continue;
            };
            let Some(plot) = book.free_parcel_to_build(entry.keys[i]) else {
                continue;
            };
            let given = entry.cut.given_block(i).unwrap_or(&whole);
            let mut needs: Vec<super::ParcelNeed<'_>> = Vec::new();
            for id in &ids {
                let need = registry.get(id).and_then(|e| parcel_need(e, land_use));
                if let Some(need) = need
                    && !needs.iter().any(|n| n.key() == need.key())
                {
                    needs.push(need);
                }
            }
            for need in &needs {
                let land = (plot.key, plot.generation);
                let (on_lot, pose) = super::growth::landing_pose(
                    need,
                    &super::plot_of(&plot),
                    None,
                    land,
                    block,
                    given,
                    plot.land_use,
                    &core.region_graph,
                    &mut lot,
                    &mut scratch,
                );
                let read = match pose {
                    Ok(p) => {
                        stands += 1;
                        let bits = [p.center.x, p.center.y, p.facing.x, p.facing.y];
                        let side = p.side as u8 as u64;
                        bits.map(|b| u64::from(b.to_bits()))
                            .into_iter()
                            .fold(p.edge_idx as u64 ^ (side << 40), |h, b| mix(h ^ b))
                    }
                    Err(e) => {
                        guard += u32::from(e == ParcelSlotRejection::DrivewayOffStreet);
                        crate::simulation::parcels::hash::fnv1a(format!("{e:?}").as_bytes())
                    }
                };
                hash = mix(hash ^ mix(read ^ u64::from(on_lot)));
                pairs += 1;
            }
        }
    }
    (hash, pairs, stands, guard)
}

/// `PARCEL-77` layer L1 (the pose's next place, `docs/parcels.md` section 21.3 step 1): the
/// pose takes the fit's next place only where the street-end guard refuses the first, so no
/// pose that stands moves. Every (free parcel, need) pair of the painted town against the hash
/// recorded before the change (round P77-L1), and the guard refuses none of them.
///
/// Recorded again in round P80-L4 (`PARCEL-80`): the painted town's house strips are parted at
/// its live outer street corners, so its free parcels change (was `0xd559_1775_f1e6_994c`, 292
/// pairs, 227 standing). And for `ECON-44`'s places by shift: the factories' rectangles are 2.5 m
/// shallower, so their centres move; the same pairs stand (was `0x1477_84fb_dcdd_b8bf`).
/// And for the steel mill and the electronics plant in the frozen pack (`TOOLS-57` round L4b): two
/// more factories ask each industrial parcel (was `0x25ce_4f33_7c4f_968c`, 280 pairs, 233 standing).
#[test]
fn no_standing_pose_moves_on_the_painted_town() {
    let mut core = super::tests::painted_town();
    core.adopt_book_and_seal_take();
    let (hash, pairs, stands, guard) = painted_town_poses(&core);
    eprintln!("P77-L1 town poses: hash={hash:#018x} pairs={pairs} stands={stands} guard={guard}");
    assert_eq!((hash, pairs, stands, guard), (0x3f9b_2440_1f1d_1ef3, 288, 237, 0));
}

// The case of `PARCEL-77` (the user's save of 2026-12-17 21:28, block 7130870248789982073, all
// buildings of it bulldozed), restated by coordinates: the joined plots C+D and B+C+D of the
// food factory's order, block-local millimetres (origin (-256000, -256000)), each wrapping a
// reflex street corner. C+D's frontage is its edges 0 to 13, B+C+D's its edges 1 to 31.
const C_D: [[i64; 2]; 27] = [
    [284511, 390539], [333763, 376037], [334203, 375887], [334629, 375700], [335037, 375478],
    [335426, 375223], [335791, 374935], [336131, 374618], [336442, 374273], [336724, 373903],
    [336973, 373511], [337188, 373099], [337368, 372670], [337511, 372228], [354541, 310695],
    [354045, 312489], [392596, 323158], [393092, 321365], [412849, 326832], [394930, 391293],
    [390609, 401501], [384560, 410946], [377048, 419185], [368205, 426076], [358521, 431285],
    [350851, 434074], [304288, 447740],
];
const B_C_D: [[i64; 2]; 55] = [
    [168583, 381878], [223274, 356077], [243009, 397907], [243236, 398337], [243501, 398746],
    [243800, 399130], [244132, 399486], [244494, 399811], [244883, 400103], [245297, 400359],
    [245732, 400578], [246184, 400758], [246651, 400896], [247128, 400993], [247611, 401048],
    [248098, 401059], [248584, 401027], [249065, 400953], [249537, 400836], [333763, 376037],
    [334203, 375887], [334629, 375700], [335037, 375478], [335426, 375223], [335791, 374935],
    [336131, 374618], [336442, 374273], [336724, 373903], [336973, 373511], [337188, 373099],
    [337368, 372670], [337511, 372228], [354541, 310695], [354045, 312489], [392596, 323158],
    [393092, 321365], [412849, 326832], [394930, 391293], [390609, 401501], [384560, 410946],
    [377048, 419185], [368205, 426076], [358521, 431285], [350851, 434074], [263621, 459676],
    [252559, 461396], [246245, 461533], [235072, 460280], [229039, 458778], [218527, 454616],
    [213064, 451560], [204077, 444830], [199555, 440393], [192727, 431644], [188292, 423720],
];
const CASE_ORIGIN: [i64; 2] = [-256_000, -256_000];

/// `PARCEL-77` layer L1 (the pose's next place, `docs/parcels.md` section 21.3 step 1): on a
/// plot round a reflex street corner the fit's first place stands the factory with its drive's
/// street end off the street, and the guard refuses it; the pose then takes the fit's next place
/// that the guard passes, in the fit's own order, instead of refusing the plot. The case's C+D
/// and B+C+D, by coordinates, with the frozen pack's food factory; the second run of the fit on
/// the same buffers allocates nothing. The centres are those of `ECON-44`'s places by shift, 2.5 m
/// nearer the street (and along it where the shallower rectangle's room is longer); they were
/// (110.869, 108.843) and (51.941, 155.082).
#[test]
fn a_pose_takes_the_next_place_when_the_guard_refuses() {
    use super::tests::FOOD;
    use crate::simulation::parcels::place::Plot;
    use crate::simulation::parcels::plot::{AssetPlots, STREET_END_REACH_MM, street_end_gap};
    use crate::simulation::parcels::rect::RectScratch;
    use crate::simulation::parcels::types::BlockInput;
    let core = super::tests::painted_town();
    let entry = core.allocator.registry.get(FOOD).unwrap();
    let Some(Ok(plots)) = entry.plots.as_ref().map(|p| p.as_deref()) else {
        panic!("{FOOD}: plots");
    };
    assert!(matches!(plots, AssetPlots::Industry(_)));
    let streets = BlockInput::default();
    for (name, polygon, front_edges, centre) in [
        ("C+D", &C_D[..], 0..14, (108.424, 108.307)),
        ("B+C+D", &B_C_D[..], 1..32, (53.212, 152.102)),
    ] {
        let front: Vec<bool> = (0..polygon.len()).map(|i| front_edges.contains(&i)).collect();
        let plot = Plot {
            origin: CASE_ORIGIN,
            polygon,
            front: &front,
        };
        let mut scratch = RectScratch::default();
        // the fit's first place: the guard refuses it (today's `DrivewayOffStreet`)
        let first = plots.plot_on(&plot, &streets, 0, 0, &mut scratch).expect("R fits");
        let gap = |on: &crate::simulation::parcels::plot::PlotOn| {
            let need = plots.layout_need(on.choice).unwrap();
            street_end_gap(&plot, &on.placed.rect, &need, plots.site(on.choice).unwrap())
        };
        assert!(gap(&first) > STREET_END_REACH_MM, "{name}: the first place is refused");
        // the pose's next place: a later place of the fit that the guard passes
        let (on, _) = super::generated_on(plots, &plot, &streets, (0, 0), &mut scratch)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"))
            .expect("a place");
        assert!(gap(&on) <= STREET_END_REACH_MM, "{name}: the next place passes");
        assert_ne!(on.placed.rect, first.placed.rect, "{name}: another place");
        let engine = on.placed.pose.to_engine();
        eprintln!(
            "P77-L1 {name}: first gap {} mm, next gap {} mm, centre ({:.3}, {:.3})",
            gap(&first),
            gap(&on),
            engine.center_x,
            engine.center_y
        );
        assert!(
            (engine.center_x - centre.0).abs() < 0.05 && (engine.center_y - centre.1).abs() < 0.05,
            "{name}: the next place's centre"
        );
        // one pass, no allocation: the buffers grown by the first run are kept by the second
        let mut marks = Vec::new();
        scratch.buffer_marks(&mut marks);
        let again = super::generated_on(plots, &plot, &streets, (0, 0), &mut scratch);
        let mut after = Vec::new();
        scratch.buffer_marks(&mut after);
        assert_eq!(marks, after, "{name}: no allocation");
        assert_eq!(again.unwrap().unwrap().0.placed, on.placed);
    }
}

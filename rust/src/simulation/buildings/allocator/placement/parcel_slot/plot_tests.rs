// SPDX-License-Identifier: GPL-3.0-or-later

//! Houses on generated plots (`PARCEL-13` rounds P13c and P13s, `docs/parcels.md` sections
//! 21.12 and 21.16): every house of the frozen test pack placed on a residential-low parcel, on
//! both drive sides its door allows, flat and on the hillside fixture's grades up to the limit
//! recorded for it, the ladder of forms choosing its walk and front gap; each place proven by
//! the game's lot proof, the entrance valid, the walk and the stop ways inside the lot.

use super::tests::{HOUSE, HOUSE_LEFT, HOUSE_RIGHT, slope_street};
use super::{Forced, ParcelSlotRejection, parcel_need};
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{LandKind, LotRect};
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
    let road_block = book.block(block).unwrap().clone();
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
    core.adopt_pending_cell_lots();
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
    core.adopt_pending_cell_lots();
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

// SPDX-License-Identifier: GPL-3.0-or-later

//! The yards of buildings on parcels (bar T3-3, `docs/parcels.md` section 18.4): every kind of
//! the frozen pack, flat and on the slopes it takes, lays its hedge and plants its areas from its
//! placing rectangle as a lot does, on nothing else's; neighbours share a side; a removal takes
//! its yard and the open planting comes back; a save and a load give the same yards.
//!
//! A house grown on residential-low land stands on a generated plot (`PARCEL-13` round P13c),
//! which lays no yard of its asset (the border is round P13d's), and so does a row house on
//! residential-medium land (round P13r2): the authored yards on parcels are proven on
//! residential-high land, which has no recipe, with high-density copies of the level-2 houses
//! (hedges) and the planted house.

use super::super::placement::YARD_SHARE_M;
use super::*;
use crate::assets::asset::{YardPlantKind, YardPlanting};
use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
use crate::assets::test_pack::town_entries_with_kiosk;
use crate::simulation::buildings::allocator::LandKind;
use crate::simulation::parcels::book::fixtures::{block_at, fill, grid_city};
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::joined::PlotRequest;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::vegetation::edits::VegetationLayer;
use std::collections::{BTreeMap, BTreeSet};

const PACK: &str = "kuopio-test";
// A level-2 house with a planting area over its whole lot, of high density: the frozen pack
// authors hedges (the level-2 houses) but no planting area.
const PLANTED: &str = "kuopio-test:building.residential.house_1_planted";
// The land the yard houses grow on: no recipe, so their sites are authored.
const YARD_LAND: LandUse = LandUse::ResidentialHigh;
// The level-2 houses whose high-density copies (`high`) lay their hedges on parcels.
const HEDGED: [&str; 3] = [
    "residential.house_1_level_2",
    "residential.house_1_left_level_2",
    "residential.house_1_right_level_2",
];

// A hedged house's high-density copy.
fn high(kind: &str) -> String {
    format!("{PACK}:building.{kind}_high")
}

// Every kind of the frozen pack with its land use and the steepest grades it takes along the
// street and across it (section 18.3's table, round G1c; a level-2 house as its level-1 one).
// The houses stand on generated plots (round P13c): their grades are the generated plots' with
// the ladder of round P13s (21.18) at any street's line and on either drive side, the lower of
// each: along, a front door's walk joined at a longer gap (30 %) and a side door's longest gap
// (31 %), so the borders are laid round a joined walk and deep plots; across, the least form's
// (36 % and 37 %), which a line over 6 m reaches by the ladder's last try.
const KINDS: [(&str, LandUse, f32, f32); 13] = [
    ("residential.house_1", LandUse::ResidentialLow, 0.30, 0.36),
    (
        "residential.house_1_left",
        LandUse::ResidentialLow,
        0.31,
        0.37,
    ),
    (
        "residential.house_1_right",
        LandUse::ResidentialLow,
        0.31,
        0.37,
    ),
    (
        "residential.house_1_level_2",
        LandUse::ResidentialLow,
        0.30,
        0.36,
    ),
    (
        "residential.house_1_left_level_2",
        LandUse::ResidentialLow,
        0.31,
        0.37,
    ),
    (
        "residential.house_1_right_level_2",
        LandUse::ResidentialLow,
        0.31,
        0.37,
    ),
    // the row house on a generated plot (round P13r2): `row_tests.rs`' grades, along with the
    // ladder's longest run
    (
        "residential.rowhouse_1",
        LandUse::ResidentialMedium,
        0.27,
        0.33,
    ),
    // the shops on parcels stand on generated plots (round P13e2): their grades are
    // `shop_tests.rs`'s
    ("commercial.kiosk_1", LandUse::CommercialLow, 0.11, 0.38),
    ("commercial.barber_1", LandUse::CommercialLow, 0.11, 0.34),
    ("commercial.pharmacy_1", LandUse::CommercialLow, 0.04, 0.30),
    (
        "commercial.grocery_store_1",
        LandUse::CommercialLow,
        0.02,
        0.30,
    ),
    // and the factories (round P13g2): `industry_tests.rs`'s; across, the yard's back yard
    // (round P13n) took a point from each
    (
        "industrial.machinery_factory_1",
        LandUse::IndustrialLow,
        0.02,
        0.28,
    ),
    (
        "industrial.food_processing_factory_1",
        LandUse::IndustrialLow,
        0.01,
        0.27,
    ),
];

fn qualified(kind: &str) -> String {
    format!("{PACK}:building.{kind}")
}

// The frozen pack's stock with its kiosk, the hedged houses' high-density copies and the planted
// house.
fn install(core: &mut SimCore) {
    core.replace_asset_registry(town_entries_with_kiosk().unwrap_or_else(|e| panic!("{e}")));
    for kind in HEDGED {
        let entry = core.allocator.registry.get(&qualified(kind)).unwrap();
        let mut manifest = entry.manifest.clone();
        manifest.asset_id = format!("building.{kind}_high");
        // a family of its own, so no level of the frozen family is replaced
        manifest.asset_set = Some(format!("t3_{kind}"));
        manifest.building.as_mut().unwrap().density = Some("high".to_owned());
        core.allocator
            .registry
            .register(PACK, manifest, String::new());
    }
    let entry = (core.allocator.registry)
        .get(&qualified("residential.house_1_level_2"))
        .unwrap();
    let mut manifest = entry.manifest.clone();
    manifest.asset_id = "building.residential.house_1_planted".to_owned();
    // a family of its own, so no level of the frozen family is replaced
    manifest.asset_set = Some("t3_planted".to_owned());
    let building = manifest.building.as_mut().unwrap();
    building.density = Some("high".to_owned());
    let (w, d) = (
        f32::from(building.lot_width_cells) * 5.0,
        f32::from(building.lot_depth_cells) * 5.0,
    );
    building.yard_planting = vec![YardPlanting {
        plants: YardPlantKind::Mixed,
        name: String::new(),
        vertices: vec![[-w, -d], [w, -d], [w, d], [-w, d]],
    }];
    core.allocator
        .registry
        .register(PACK, manifest, String::new());
}

// Places `asset` on the plot the book picks for its need in the painted block at `(x, z)`,
// through the allocator's slot and placement as growth does, and publishes the sites and yards.
fn place(
    core: &mut SimCore,
    asset: &str,
    (x, z): (f32, f32),
    land_use: LandUse,
) -> Result<usize, String> {
    core.adopt_book_and_seal_take();
    let block = block_at(core, x, z);
    // a house on residential-low land asks its recipe rectangle (round P13c)
    let need = (core.allocator.registry.get(asset))
        .and_then(|entry| {
            crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::parcel_need_of(
                entry, land_use,
            )
        })
        .expect("a zoned asset with a need");
    let request = PlotRequest::for_rect(need.width, need.depth, 0);
    let book = &core.parcels;
    let plot = (book.plot_for(block, &request, land_use))
        .and_then(|plot| book.plot_to_build(block, &plot, land_use))
        .ok_or("no plot")?;
    let road_block = book.block(block).expect("a block").clone();
    let slot = core
        .allocator
        .resolve_parcel_slot(
            asset,
            &plot,
            &road_block,
            core.config.zone_cell_m,
            &core.zone_profiles,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
        )
        .map_err(|why| format!("{why:?}"))?;
    let index = core.allocator.place_on_parcel(
        &mut core.parcels,
        slot,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    Ok(index)
}

// The `TERRAIN-82` hillside street on a 512 m plane climbing `gradient`, the land north of it
// painted with `land_use`.
fn slope_street(gradient: Vector2, land_use: LandUse) -> SimCore {
    street_to(80.0, gradient, land_use)
}

// The same street from x = -80 m to `east`.
fn street_to(east: f32, gradient: Vector2, land_use: LandUse) -> SimCore {
    let mut core = blank_world(|core| plane(core, gradient));
    install(&mut core);
    add_street(
        &mut core,
        &[Vector2::new(-80.0, 0.0), Vector2::new(east, 0.0)],
    )
    .unwrap();
    core.adopt_book_and_seal_take();
    fill(&mut core, LineValue::Land(land_use), 40.0, 30.0);
    core
}

// Whether `p` lies in the convex quadrilateral `quad` grown by `margin` metres.
fn in_quad(quad: &[Vector2; 4], p: Vector2, margin: f32) -> bool {
    let ccw = (quad[1] - quad[0]).cross(quad[2] - quad[1]) > 0.0;
    (0..4).all(|i| {
        let (a, b) = (quad[i], quad[(i + 1) % 4]);
        let inward = if ccw { 1.0 } else { -1.0 } * (b - a).normalized().cross(p - a);
        inward >= -margin
    })
}

// Distance from `p` to the boundary of `quad`.
fn to_boundary(quad: &[Vector2; 4], p: Vector2) -> f32 {
    (0..4)
        .map(|i| {
            let (a, b) = (quad[i], quad[(i + 1) % 4]);
            let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            p.distance_to(a + (b - a) * t)
        })
        .fold(f32::INFINITY, f32::min)
}

// Even-odd point in polygon.
fn in_polygon(polygon: &[Vector2], p: Vector2) -> bool {
    let mut inside = false;
    for (i, &a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y) {
            inside = !inside;
        }
    }
    inside
}

type Laid = Vec<(VegetationCell, Plant)>;

// How far beyond its lot a hedge module may stand: a row's end joins a hedge standing within
// `HEDGE_SNAP_M` (1.25 m) of it and runs on by half its width (0.45 m) to fill the corner, as
// two lots' hedges join (`plan_row`).
const JOIN_REACH_M: f32 = 1.75;

// What the yard of building `index` laid, hedge and planting, after checking it: a yard exactly
// where its site has one (an authored site's asset's; on a generated plot its border, round
// P13d, and no planting area: a house's garden, round P13y, or none), on a built parcel; every
// plant still standing; inside its lot (a hedge module up to `JOIN_REACH_M` beyond), within 3 m
// of the lot line (the front and street rows are inset off the sidewalk); a planted plant inside
// its area (a garden's inside its built parcel); none on a road, and none inside another
// building's lot beyond a hedge joint's reach.
fn checked_yard(core: &SimCore, index: usize, name: &str) -> (Laid, Laid) {
    let b = &core.allocator.buildings[index];
    assert!(matches!(b.parcel_id.kind(), LandKind::Built(_)), "{name}");
    let site = core.allocator.site_of(index).unwrap();
    let [hedge, planted] = core
        .vegetation_edits
        .yard_record((b.parcel_id.raw(), b.build_generation))
        .map(|laid| laid.cloned().unwrap_or_default());
    // a generated plot lays its border on its parcel's polygon (round P13d), not on its lot:
    // `border_cases::check_borders` proves it; a row house's border is none (round P13w), a
    // shop's since round BG2
    let bare = (site.asset.plots.as_ref())
        .and_then(|plots| plots.as_ref().ok())
        .is_some_and(|plots| {
            plots.recipe().border() == crate::simulation::parcels::plot::BorderKind::Bare
        });
    let border = site.is_generated() && !bare;
    // a house's garden on its generated plot (round P13y): planted where its plan stood
    let garden = site.is_generated()
        && (site.asset.plots.as_ref())
            .and_then(|plots| plots.as_ref().ok())
            .is_some_and(|plots| plots.recipe() == crate::simulation::parcels::plot::Recipe::House);
    assert_eq!(
        !hedge.is_empty(),
        site.yard_hedge.is_some() || border,
        "{name}: its hedge"
    );
    assert!(
        (!planted.is_empty() == !site.yard_planting.is_empty()) || garden,
        "{name}: its planting"
    );
    let parcel: Vec<Vector2> = match b.parcel_id.kind() {
        LandKind::Built(id) => (core.parcels.built().get(id).unwrap().polygon.iter())
            .map(|p| Vector2::new(p[0] as f32 / 1000.0, p[1] as f32 / 1000.0))
            .collect(),
        _ => Vec::new(),
    };
    let lot = core.allocator.building_sites[index].lot_footprint_world;
    let frontage = (core.allocator.registry.get(&b.asset_id))
        .unwrap()
        .manifest
        .building_frontage_forward();
    let areas: Vec<Vec<Vector2>> = (site.yard_planting.iter())
        .map(|area| {
            (area.vertices.iter())
                .map(|p| {
                    crate::simulation::buildings::allocator::building_local_xz_pos(
                        b,
                        [p[0], 0.0, p[1]],
                        frontage,
                    )
                })
                .collect()
        })
        .collect();
    let others: Vec<[Vector2; 4]> = (0..core.allocator.buildings.len())
        .filter(|&other| other != index)
        .map(|other| core.allocator.building_sites[other].lot_footprint_world)
        .collect();
    for (laid, is_hedge) in [(&hedge, true), (&planted, false)] {
        for (cell, plant) in laid {
            let p = Vector2::new(plant.x, plant.z);
            assert!(
                core.vegetation_edits.cell(*cell).1.contains(plant),
                "{name}: standing"
            );
            let margin = if is_hedge { JOIN_REACH_M } else { 0.0 };
            assert!(
                (is_hedge && border) || garden || in_quad(&lot, p, margin),
                "{name}: {p:?} off its lot {lot:?}"
            );
            if is_hedge && border {
            } else if garden {
                assert!(in_polygon(&parcel, p), "{name}: {p:?} off its parcel");
            } else if is_hedge {
                assert!(
                    to_boundary(&lot, p) < 3.0,
                    "{name}: hedge {p:?} off its lot lines"
                );
            } else {
                assert!(
                    areas.iter().any(|a| in_polygon(a, p)),
                    "{name}: {p:?} off its area"
                );
            }
            let roadbed = &core.transit_network.roadbed;
            assert!(
                roadbed.exposed_height_at(p.x, p.y).is_none(),
                "{name}: {p:?} on a road"
            );
            assert!(
                others.iter().all(|other| !in_quad(other, p, -JOIN_REACH_M)),
                "{name}: {p:?} in another building's lot"
            );
        }
    }
    (hedge, planted)
}

/// Bar T3-3: every kind of the frozen pack, and a house with a planting area, on a parcel flat,
/// on the steepest grade it takes along the street and on the steepest across it, rising and
/// falling: its hedge and its planting where its site says, on nothing else, and its pad within
/// the need's rectangle.
#[test]
fn every_kind_lays_its_yard_on_a_parcel_flat_and_on_its_slopes() {
    let mut kinds: Vec<(String, LandUse, f32, f32)> = (KINDS.iter())
        .map(|&(kind, land_use, along, across)| (qualified(kind), land_use, along, across))
        .collect();
    kinds.push((PLANTED.to_owned(), YARD_LAND, 0.14, 0.30));
    let mut laid = 0;
    for (asset, land_use, along, across) in kinds {
        for (ground, gradient) in [
            ("flat", Vector2::ZERO),
            ("along", Vector2::new(along, 0.0)),
            ("rising across", Vector2::new(0.0, across)),
            ("falling across", Vector2::new(0.0, -across)),
        ] {
            let mut core = slope_street(gradient, land_use);
            let name = format!("{asset} {ground}");
            let index = place(&mut core, &asset, (40.0, 30.0), land_use)
                .unwrap_or_else(|why| panic!("{name}: {why}"));
            let (hedge, planted) = checked_yard(&core, index, &name);
            laid += hedge.len() + planted.len();
            // a house this steep along the street stands past its ladder's first rung (round
            // P13s): its walk joined or its gap longer than its line, its border round that
            if let Some(form) = core.allocator.buildings[index].plot_choice.and_then(|c| c.form())
                && ground == "along"
                && land_use == LandUse::ResidentialLow
            {
                let first = crate::simulation::buildings::allocator::placement::parcel_slot::plot_fixtures::street_line_of(&core, index)
                    .map(|(_, line, top)| line.min(top));
                let past = form.walk() == crate::simulation::parcels::plot::Walk::Joined
                    || Some(form.step()) > first;
                assert!(past, "{name}: {form:?} past the first rung");
            }
            // the pad within the need's rectangle (section 18.3): every corner of the level
            // support inside the lot the rectangle gives
            let site = &core.allocator.building_sites[index];
            for &p in &site.footprint_world {
                assert!(
                    in_quad(&site.lot_footprint_world, p, 0.01),
                    "{name}: pad {p:?}"
                );
            }
        }
    }
    assert!(laid > 0);
}

// The W2 grid town with the stock and the planted house: the houses' block and the large land
// west of the grid painted with houses, a block of row houses, of shops and of industry.
fn grid_town() -> SimCore {
    let mut core = grid_city();
    install(&mut core);
    for (use_, x, z) in [
        (YARD_LAND, -100.0, -100.0),
        (LandUse::ResidentialMedium, 0.0, -100.0),
        (LandUse::CommercialLow, 100.0, -100.0),
        (LandUse::IndustrialLow, -100.0, 0.0),
        (YARD_LAND, -180.0, -100.0),
    ] {
        fill(&mut core, LineValue::Land(use_), x, z);
    }
    core.adopt_book_and_seal_take();
    core
}

// What the grid town places, in order: houses with hedges and planting side by side until the
// block is full (the city centre's cut of residential-high land holds four in the grid's block,
// round P13r2), four more on the large land west of the grid, then a kind of each other land
// use and a last planted house on the west land.
fn fill_grid_town(core: &mut SimCore, skip_last: bool) -> Vec<usize> {
    let houses = HEDGED.map(high);
    let mut list: Vec<(String, (f32, f32), LandUse)> = Vec::new();
    for i in 0..8 {
        let asset = if i % 4 == 3 {
            PLANTED.to_owned()
        } else {
            houses[i % 3].clone()
        };
        let at = if i < 4 { (-100.0, -100.0) } else { (-180.0, -100.0) };
        list.push((asset, at, YARD_LAND));
    }
    list.push((
        qualified("residential.rowhouse_1"),
        (0.0, -100.0),
        LandUse::ResidentialMedium,
    ));
    list.push((
        qualified("commercial.pharmacy_1"),
        (100.0, -100.0),
        LandUse::CommercialLow,
    ));
    list.push((
        qualified("industrial.machinery_factory_1"),
        (-100.0, 0.0),
        LandUse::IndustrialLow,
    ));
    list.push((PLANTED.to_owned(), (-180.0, -100.0), YARD_LAND));
    if skip_last {
        list.pop();
    }
    (list.iter())
        .filter_map(|(asset, at, land_use)| place(core, asset, *at, *land_use).ok())
        .collect()
}

// Hedge modules of two yards side by side: parallel, within `YARD_SHARE_M` across and within
// half a module along. A side hedged twice would have such a pair at every metre; two rows
// meeting end to end at a joint stand further apart along (the later one's end module flush
// with the joint).
fn doubled(a: &Plant, b: &Plant) -> bool {
    let dir = Vector2::from_angle(-a.yaw);
    let d = Vector2::new(b.x - a.x, b.z - a.z);
    (a.yaw - b.yaw).sin().abs() < 0.02
        && d.dot(dir).abs() < 0.5
        && d.cross(dir).abs() < YARD_SHARE_M - 0.05
}

/// Bar T3-3: neighbours on parcels keep their yards off each other's lots and off the roads,
/// and never lay a module where another's hedge runs alongside within `YARD_SHARE_M` (on
/// residential-high land since round P13r2, where no two lots meet: see the end).
#[test]
fn neighbours_on_parcels_share_a_side_and_keep_off_each_other() {
    let mut core = grid_town();
    let placed = fill_grid_town(&mut core, false);
    assert!(placed.len() >= 10, "{} placed", placed.len());
    let yards: Vec<(usize, Laid)> = (placed.iter())
        .map(|&index| {
            (
                index,
                checked_yard(&core, index, &format!("building {index}")).0,
            )
        })
        .collect();
    let (mut shared, mut near) = (0, 0);
    for (i, (a, hedge_a)) in yards.iter().enumerate() {
        for (b, hedge_b) in &yards[i + 1..] {
            for (_, pa) in hedge_a {
                for (_, pb) in hedge_b {
                    assert!(
                        !doubled(pa, pb),
                        "buildings {a} and {b}: two hedges at {pa:?}"
                    );
                }
            }
            // neighbours whose lots lie within the share distance
            let lot_b = core.allocator.building_sites[*b].lot_footprint_world;
            let close = hedge_a
                .iter()
                .any(|(_, p)| in_quad(&lot_b, Vector2::new(p.x, p.z), YARD_SHARE_M));
            near += usize::from(close && !hedge_a.is_empty() && !hedge_b.is_empty());
            shared += usize::from(close);
        }
    }
    // Round P13r2: residential medium has the row-house recipe, so the authored yards stand on
    // residential-high land, cut by the city centre's box split, whose lots stand further apart
    // than `YARD_SHARE_M` (none near another here): no two authored yards meet on a parcel of a
    // land use without a recipe. A side shared on parcels is the generated border's (round
    // P13d, `border_cases.rs`); the hedges here are still checked never to double.
    eprintln!("T3 neighbours: {} placed, {shared} lots near another, {near} hedged", placed.len());
}

/// Bar T3-3: a building on a parcel bulldozed takes its yard's saved edits with it, and the
/// generated plants over its lot are those of the town where it never stood.
#[test]
fn a_removal_takes_the_yard_and_the_open_planting_comes_back() {
    let mut core = grid_town();
    let placed = fill_grid_town(&mut core, false);
    let index = *placed.last().unwrap();
    let b = &core.allocator.buildings[index];
    assert_eq!(b.asset_id, PLANTED);
    let key = (b.parcel_id.raw(), b.build_generation);
    let lot = core.allocator.building_sites[index].lot_footprint_world;
    let [hedge, planted] = core
        .vegetation_edits
        .yard_record(key)
        .map(|l| l.cloned().unwrap());
    assert!(core.bulldoze_building(index));
    core.publish_pending_building_site_changes();
    assert_eq!(core.vegetation_edits.yard_record(key), [None, None]);
    for (cell, plant) in hedge.iter().chain(&planted) {
        assert!(!core.vegetation_edits.cell(*cell).1.contains(plant));
    }
    let mut never = grid_town();
    fill_grid_town(&mut never, true);
    prepare_sites(&mut core);
    prepare_sites(&mut never);
    let (min, max) = lot.iter().fold(
        (
            Vector2::splat(f32::INFINITY),
            Vector2::splat(f32::NEG_INFINITY),
        ),
        |(lo, hi), &p| (lo.coord_min(p), hi.coord_max(p)),
    );
    let mut proposed = 0;
    for layer in [VegetationLayer::Canopy, VegetationLayer::Understory] {
        let (cell_m, salt) = grid(&core, layer);
        let (first, last) = (cell_at(min, layer, cell_m), cell_at(max, layer, cell_m));
        for z in first.z..=last.z {
            for x in first.x..=last.x {
                let cell = VegetationCell { layer, x, z };
                let here = evaluate_cell(&core, cell, cell_m, salt);
                assert_eq!(here, evaluate_cell(&never, cell, cell_m, salt), "{cell:?}");
                proposed += usize::from(generated_candidate(&core, cell, cell_m, salt).is_some());
            }
        }
    }
    // The open rate proposes plants over the freed lot; with the bush catalogue (a position's
    // own bush or none) so few are proposed on one lot that clearance may take them all.
    assert!(proposed > 0, "the open planting over the lot");
}

// The yards and their buildings as a game holds them: every building's land, asset, generation
// and pose, every yard record, every edited cell.
fn yard_hash(core: &SimCore) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    for b in &core.allocator.buildings {
        let pose = [b.center_x, b.center_y, b.facing_dir.x, b.facing_dir.y].map(f32::to_bits);
        (b.parcel_id.raw(), &b.asset_id, b.build_generation, pose).hash(&mut h);
    }
    let edits = &core.vegetation_edits;
    // By value: the save keeps a hedge's zero yaw without its sign (-0.0 loads as 0.0, the same
    // turn; a finding of round T3, not of the yards).
    let plant = |p: &Plant| {
        let bits = [p.x, p.z, p.yaw, p.scale].map(|v| (v + 0.0).to_bits());
        (bits, p.species, p.variant)
    };
    for (key, laid) in edits.yard_hedges().chain(edits.yard_planting()) {
        key.hash(&mut h);
        for (cell, p) in laid {
            (cell.x, cell.z, plant(p)).hash(&mut h);
        }
    }
    for cell in edits.sorted_cells() {
        let (removed, added) = edits.cell(cell);
        (cell.x, cell.z, removed).hash(&mut h);
        added.iter().for_each(|p| plant(p).hash(&mut h));
    }
    h.finish()
}

/// Bar T3-3: a save and a load give the same yards (every yard record and edited cell), and the
/// loaded game continues as the running one: frame by frame the same yards, with a house placed
/// and one bulldozed in both on the way.
#[test]
fn a_save_and_a_load_give_the_same_yards_and_continue_alike() {
    let mut core = grid_town();
    let placed = fill_grid_town(&mut core, true);
    let path = std::env::temp_dir().join(format!("metrum-t3-yards-{}.sqlite", std::process::id()));
    let path = path.to_str().unwrap();
    core.save_game_settled_at(path, None, 0).unwrap();
    let mut loaded = grid_town();
    loaded.load_game_internal(path).unwrap();
    std::fs::remove_file(path).unwrap();
    let edits = &core.vegetation_edits;
    assert!(edits.yard_hedges().count() > 0 && edits.yard_planting().count() > 0);
    assert_eq!(yard_hash(&core), yard_hash(&loaded), "at the load");
    for frame in 0..600 {
        for c in [&mut core, &mut loaded] {
            c.step_frame(1.0 / 30.0);
            if frame == 200 {
                place(c, PLANTED, (-180.0, -100.0), YARD_LAND).unwrap();
            }
            if frame == 400 {
                assert!(c.bulldoze_building(placed[0]));
            }
        }
        if frame % 50 == 0 || frame == 599 {
            assert_eq!(yard_hash(&core), yard_hash(&loaded), "frame {frame}");
        }
    }
}

/// Bar T3-6: round G2's painted town grown four days with every residential asset of its stock
/// authoring a hedge round its lot and a planting area over it: each building on a parcel lays
/// its yard as it is built, every yard where its site says (a house on a generated plot none,
/// round P13c; a row house on its generated plot none either since round P13r2, so no building
/// of the town lays its asset's yard: the authored yards on parcels are the tests above, on
/// residential-high land), and a debug build trips nothing.
#[test]
fn a_painted_town_grows_with_yards() {
    use crate::nodes::sim::core::GrowthScenario;
    let (mut core, _) = GrowthScenario::starter_town().into_core();
    let registry = &mut core.allocator.registry;
    let houses: Vec<String> = (registry.qualified_ids())
        .filter(|id| id.contains("building.residential."))
        .map(str::to_owned)
        .collect();
    assert!(!houses.is_empty());
    for id in houses {
        let entry = registry.get(&id).unwrap();
        let (pack, mut manifest, dir) = (
            entry.pack_id.clone(),
            entry.manifest.clone(),
            entry.asset_dir.clone(),
        );
        let building = manifest.building.as_mut().unwrap();
        let (w, d) = (
            f32::from(building.lot_width_cells) * 5.0,
            f32::from(building.lot_depth_cells) * 5.0,
        );
        building.yard_hedge = Some(crate::assets::asset::YardHedge {
            hedge: crate::assets::asset::YardHedgeKind::Clipped,
            edges: crate::assets::asset::LotEdge::ALL.to_vec(),
        });
        building.yard_planting = vec![YardPlanting {
            plants: YardPlantKind::Mixed,
            name: String::new(),
            vertices: vec![[-w, -d], [w, -d], [w, d], [-w, d]],
        }];
        registry.register(&pack, manifest, dir);
    }
    let end = core.time.day_index + 4;
    while core.time.day_index < end {
        core.step_frame(1.0 / 30.0);
    }
    let core = &core;
    let (mut yards, mut generated) = (0, 0);
    for index in 0..core.allocator.buildings.len() {
        if matches!(
            core.allocator.buildings[index].parcel_id.kind(),
            LandKind::Built(_)
        ) {
            let (hedge, planted) = checked_yard(core, index, &format!("building {index}"));
            // the asset's yard laid (its planting areas); a house's garden is not its asset's
            // (round P13y)
            let authored = !core.allocator.site_of(index).unwrap().yard_planting.is_empty();
            yards += usize::from(!hedge.is_empty() && !planted.is_empty() && authored);
            generated += usize::from(core.allocator.buildings[index].plot_choice.is_some());
        }
    }
    // round P13c: the houses stand on generated plots and lay none; round P13r2: the row houses
    // too, so every building of the town is on a generated plot
    assert!(yards == 0 && generated > 0, "{yards} yards laid, {generated} generated plots");
}

/// Bar T3-4: a placement on a parcel bumps the vegetation of the patches its lot touches and no
/// other (its yard's plants), changes the terrain payload of patches near its site only and no
/// world-wide revision; the same counts in a town twice as long.
#[test]
fn a_placement_bumps_the_patches_its_site_touches() {
    let mut counts = Vec::new();
    for east in [80.0, 240.0] {
        // a 1,024 m world, whose patches are smaller than the 512 m test world's one
        let mut core = blank_world(|_| {});
        core.create_blank_world_internal(1024.0, 1024.0, 8.0, 0.0)
            .expect("blank world");
        install(&mut core);
        add_street(
            &mut core,
            &[Vector2::new(-80.0, 0.0), Vector2::new(east, 0.0)],
        )
        .unwrap();
        core.adopt_book_and_seal_take();
        fill(&mut core, LineValue::Land(YARD_LAND), 40.0, 30.0);
        let layout = PatchLayout::new(&core);
        let vegetation: BTreeMap<i64, u64> = core.vegetation_edits.patch_generations().collect();
        let terrain = core.terrain_payload_patch_generations.clone();
        let global = core.terrain_payload_global_generation;
        let index = place(&mut core, PLANTED, (40.0, 30.0), YARD_LAND).unwrap();
        let lot = core.allocator.building_sites[index].lot_footprint_world;
        let after: BTreeMap<i64, u64> = core.vegetation_edits.patch_generations().collect();
        let bumped: Vec<i64> = (after.iter())
            .filter(|(k, g)| vegetation.get(k) != Some(g))
            .map(|(&k, _)| k)
            .collect();
        // the patches the lot grown by a hedge joint's reach touches
        let (lo, hi) = lot.iter().fold(
            (
                Vector2::splat(f32::INFINITY),
                Vector2::splat(f32::NEG_INFINITY),
            ),
            |(lo, hi), &p| (lo.coord_min(p), hi.coord_max(p)),
        );
        let (lo, hi) = (
            lo - Vector2::splat(JOIN_REACH_M),
            hi + Vector2::splat(JOIN_REACH_M),
        );
        let touched: BTreeSet<i64> = [lo.x, hi.x]
            .into_iter()
            .flat_map(|x| [lo.y, hi.y].map(|z| layout.key(x, z)))
            .collect();
        assert!(!bumped.is_empty());
        assert!(
            bumped.iter().all(|k| touched.contains(k)),
            "{bumped:?} beyond {touched:?}"
        );
        assert_eq!(core.terrain_payload_global_generation, global);
        let changed: Vec<(usize, usize)> = (core.terrain_payload_patch_generations.iter())
            .filter(|(k, g)| terrain.get(k) != Some(g))
            .map(|(&k, _)| k)
            .collect();
        assert!(!changed.is_empty());
        // each within the graded site's reach of the lot (its pad's banks and ramps, 64 m)
        for &(x, z) in &changed {
            let o = layout.origin(Vector2i::new(x as i32, z as i32)).unwrap();
            let near = o.x < hi.x + 64.0
                && o.y < hi.y + 64.0
                && o.x + layout.span > lo.x - 64.0
                && o.y + layout.span > lo.y - 64.0;
            assert!(near, "terrain patch {x}, {z} far from the site");
        }
        // the counts: the building stands at its block's first place, which the longer street
        // moves, so the patches are compared by number. Since round U2b (`PARCEL-39`, 20.32) the
        // zoned land is one block across the cell line x = 0, so the first place of the shorter
        // street straddles the terrain patches' line there: its site's terrain touches at most
        // the two by two patches round a lot, each within the reach checked above
        assert!(changed.len() <= 4, "{changed:?}");
        counts.push((bumped.len(), layout.span));
    }
    assert_eq!(
        counts[0], counts[1],
        "the same placement in a street twice as long"
    );
}

// The planted house as a building the player places: its hedge and planting area on no land.
const HAND_PLACED: &str = "kuopio-test:building.service.house_1_planted";

// A level street with the hand-placed kind registered, everywhere inside a stand.
fn placing_street() -> SimCore {
    use crate::simulation::vegetation::{VegetationConfig, VegetationGenerator};
    let mut core = slope_street(Vector2::ZERO, YARD_LAND);
    let mut manifest = core.allocator.registry.get(PLANTED).unwrap().manifest.clone();
    manifest.asset_id = "building.service.house_1_planted".to_owned();
    manifest.asset_set = Some("veg44_placed".to_owned());
    crate::nodes::sim::core::street_scene::make_explicit(&mut manifest);
    (core.allocator.registry).register(PACK, manifest, String::new());
    let config = VegetationConfig {
        coverage: 1.0,
        ..core.vegetation.config
    };
    core.vegetation = VegetationGenerator::resolve(config, &core.config);
    core
}

// The hand-placed house south of the street (the land north of it is zoned), its yard laid.
fn place_by_hand(core: &mut SimCore) -> usize {
    use crate::nodes::sim::core::street_scene::place_explicit;
    let index = place_explicit(core, HAND_PLACED, Vector2::new(0.0, -20.0)).unwrap();
    core.publish_pending_building_site_changes();
    assert!(core.allocator.buildings[index].parcel_id.is_none());
    index
}

fn record_of(core: &SimCore, index: usize) -> [Laid; 2] {
    let key = core.allocator.yard_key(index).unwrap();
    (core.vegetation_edits.yard_record(key)).map(|laid| laid.cloned().unwrap_or_default())
}

/// `VEG-44`: a building the player places lays its asset's hedge and plants its areas, module
/// for module and plant for plant what the same event plants under a parcel's key of the same
/// seed.
#[test]
fn a_placed_building_s_yard_is_planted_as_a_parcel_s() {
    use crate::simulation::buildings::allocator::LandId;
    use crate::simulation::buildings::allocator::yard::YardEvent;
    let mut core = placing_street();
    let index = place_by_hand(&mut core);
    let land = LandId::built(77).raw();
    core.allocator.buildings[index].applicant_seed = land;
    let cell_m = core.config.zone_cell_m;
    core.allocator.queue_border_again(index, cell_m);
    publish_yards(&mut core);
    let placed = record_of(&core, index);
    assert!(placed[0].len() > 20 && placed[1].len() > 3, "{placed:?}");
    for (cell, plant) in placed.iter().flatten() {
        assert!(core.vegetation_edits.cell(*cell).1.contains(plant));
    }
    // the same yard under a parcel's key
    core.allocator.queue_border_again(index, cell_m);
    let Some(YardEvent::Placed { key, .. }) = core.allocator.pending_yards.last_mut() else {
        panic!("a placed building's yard event");
    };
    *key = (land, 0);
    publish_yards(&mut core);
    assert_eq!(record_of(&core, index), [Vec::new(), Vec::new()]);
    let parcel = (core.vegetation_edits.yard_record((land, 0))).map(|laid| laid.unwrap().clone());
    assert_eq!(placed, parcel);
}

/// `VEG-45`: a placed building's small-trees area grows apple trees and shrubs clear of its
/// paving, and the asset editor's preview plans the same plants for the same seed.
#[test]
fn small_trees_grow_clear_of_paving_and_as_the_preview_shows() {
    use crate::nodes::sim::core::street_scene::place_explicit;
    use crate::nodes::simulation_node::vegetation_api::yard_preview;
    use crate::simulation::vegetation::edits::garden_member;
    let mut core = placing_street();
    core.vegetation.config.enabled = false;
    let mut manifest = core.allocator.registry.get(HAND_PLACED).unwrap().manifest.clone();
    manifest.asset_id = "building.service.house_1_small_trees".to_owned();
    manifest.asset_set = Some("veg45_placed".to_owned());
    let building = manifest.building.as_mut().unwrap();
    building.yard_hedge = None;
    building.yard_planting[0].plants = YardPlantKind::SmallTrees;
    // a metre inside the lot: the preview knows no street, whose sidewalk meets the front line
    for v in building.yard_planting[0].vertices.iter_mut().flatten() {
        *v -= v.signum();
    }
    let surfaces: Vec<_> = (manifest.site_surfaces.iter())
        .map(|s| serde_json::json!({"material": "concrete", "vertices": s.vertices}))
        .chain([serde_json::json!({"material": "small_trees",
            "vertices": building.yard_planting[0].vertices})])
        .collect();
    let data = serde_json::json!({"lot_width_cells": building.lot_width_cells,
        "lot_depth_cells": building.lot_depth_cells, "site_surfaces": surfaces});
    let (parts, frontage) = (manifest.mesh_parts.clone(), manifest.building_frontage_forward());
    assert!(!manifest.site_surfaces.is_empty(), "a yard with paving");
    core.allocator.registry.register(PACK, manifest, String::new());
    let asset = "kuopio-test:building.service.house_1_small_trees";
    let index = place_explicit(&mut core, asset, Vector2::new(0.0, -20.0)).unwrap();
    core.publish_pending_building_site_changes();
    let (mut apples, mut shrubs) = (0, 0);
    for seed in 0..24 {
        core.allocator.buildings[index].applicant_seed = seed;
        let cell_m = core.config.zone_cell_m;
        core.allocator.queue_border_again(index, cell_m);
        publish_yards(&mut core);
        let [_, planted] = record_of(&core, index);
        let b = &core.allocator.buildings[index];
        let site = &core.allocator.building_sites[index];
        let shown = yard_preview::plan(&data, &parts, seed);
        assert_eq!(planted.len(), shown.len(), "seed {seed}");
        for ((_, plant), shown) in planted.iter().zip(&shown) {
            let at = Vector2::new(plant.x, plant.z);
            let want = crate::simulation::buildings::allocator::building_local_xz_pos(
                b,
                [shown.x, 0.0, shown.z],
                frontage,
            );
            assert!(at.distance_to(want) < 0.001, "seed {seed}: {at} {want}");
            assert_eq!(
                (plant.species, plant.variant, plant.yaw, plant.scale),
                (shown.species, shown.variant, shown.yaw, shown.scale)
            );
            let stem = garden_member(plant.species, plant.variant);
            let room = stem.map_or(0.0, |member| member.clear_radius_m);
            for offset in [Vector2::ZERO, Vector2::new(room, 0.0), Vector2::new(0.0, -room)] {
                assert!(!site.blocks_yard_plant(at + offset), "seed {seed}: {at}");
            }
            *(if stem.is_some() { &mut apples } else { &mut shrubs }) += 1;
        }
    }
    assert!(apples > 24 && shrubs > 12, "{apples} apple trees, {shrubs} shrubs");
}

/// `VEG-44`: a demolition takes the placed building's yard, its undo plants the same one again,
/// and a save and a load keep it under the same key, so a demolition after the load takes it.
#[test]
fn a_placed_building_s_yard_follows_its_demolition_undo_and_reload() {
    let mut core = placing_street();
    let bare = yard_hash(&core);
    let index = place_by_hand(&mut core);
    let (key, laid) = (core.allocator.yard_key(index).unwrap(), record_of(&core, index));
    assert!(!laid[0].is_empty() && !laid[1].is_empty());
    assert!(core.bulldoze_building(index));
    core.publish_pending_building_site_changes();
    assert_eq!(yard_hash(&core), bare, "nothing of the yard stays");
    assert!(core.undo_action_internal());
    let index = core.allocator.buildings.len() - 1;
    assert_ne!(core.allocator.yard_key(index), Some(key), "a new handle");
    assert_eq!(record_of(&core, index), laid, "the same yard again");

    let path = std::env::temp_dir().join(format!("metrum-veg44-{}.sqlite", std::process::id()));
    let path = path.to_str().unwrap();
    core.save_game_settled_at(path, None, 0).unwrap();
    let mut loaded = placing_street();
    loaded.load_game_internal(path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(yard_hash(&core), yard_hash(&loaded), "at the load");
    assert_eq!(record_of(&loaded, index), laid);
    assert!(loaded.bulldoze_building(index));
    loaded.publish_pending_building_site_changes();
    assert_eq!(yard_hash(&loaded), bare, "nothing of the yard stays after a load");
}

/// `VEG-44`: inside a stand, the lot of a building the player placed keeps only the generator's
/// open planting, as zoned land does; a patch snapshot reads the same.
#[test]
fn a_placed_lot_takes_the_open_planting() {
    let mut core = placing_street();
    let index = place_by_hand(&mut core);
    prepare_sites(&mut core);
    let lot = core.allocator.building_sites[index].lot_footprint_world;
    let generated = |core: &SimCore| {
        let mut found = Vec::new();
        for layer in [VegetationLayer::Canopy, VegetationLayer::Understory] {
            let (cell_m, salt) = grid(core, layer);
            let (first, last) = (
                cell_at(Vector2::new(-60.0, -80.0), layer, cell_m),
                cell_at(Vector2::new(60.0, 0.0), layer, cell_m),
            );
            for z in first.z..=last.z {
                for x in first.x..=last.x {
                    let cell = VegetationCell { layer, x, z };
                    if let Some(p) = generated_candidate(core, cell, cell_m, salt) {
                        let roll = unit(x, z, salt.wrapping_add(6));
                        found.push((in_quad(&lot, Vector2::new(p.x, p.z), 0.0), roll, p));
                    }
                }
            }
        }
        found
    };
    let placed = generated(&core);
    core.allocator.building_sites[index].placed = false;
    let stand = generated(&core);
    let open = |p: &Plant| match p.species {
        3 => core.vegetation.rock_accept(),
        2 => core.vegetation.understory_accept(false),
        _ => core.vegetation.canopy_accept(false),
    };
    let expected: Vec<_> = (stand.iter())
        .filter(|(inside, roll, p)| !inside || *roll <= open(p))
        .copied()
        .collect();
    assert!(expected.len() < stand.len(), "a stand over the lot");
    assert_eq!(placed, expected);
}

/// `VEG-44`: every patch the lot of a hand-placed building meets is generated again when the
/// building comes or goes, those its pad and paving never touch and with no plant of its own
/// too. The route is the terrain payload revision: a site change's bounds hold the whole lot
/// (`site_dirty_bounds`), each patch they meet takes a new payload generation
/// (`mark_building_site_terrain_only_boxes`), and the vegetation's residency drops a patch whose
/// terrain committed another generation than it was built with. So no vegetation revision
/// moves. A building's placement has no undo and its removal's undo no redo: removed again.
#[test]
fn a_placed_lot_revises_every_patch_it_meets() {
    use crate::nodes::sim::core::street_scene::{make_explicit, place_explicit};
    // a 2,048 m world of four by four patches; the lot straddles the patch line x = 0, and the
    // house in its middle stands clear of it
    let mut core = blank_world(|_| {});
    core.create_blank_world_internal(2048.0, 2048.0, 8.0, 0.0)
        .expect("blank world");
    install(&mut core);
    add_street(&mut core, &[Vector2::new(-200.0, 0.0), Vector2::new(200.0, 0.0)]).unwrap();
    // the house on a lot of 160 by 160 m, with no paving, hedge or planting area
    let mut manifest = core.allocator.registry.get(PLANTED).unwrap().manifest.clone();
    manifest.asset_id = "building.service.house_1_wide".to_owned();
    manifest.asset_set = Some("veg44_wide".to_owned());
    make_explicit(&mut manifest);
    manifest.site_surfaces.clear();
    let building = manifest.building.as_mut().unwrap();
    (building.lot_width_cells, building.lot_depth_cells) = (16, 16);
    building.yard_hedge = None;
    building.yard_planting.clear();
    core.allocator.registry.register(PACK, manifest, String::new());

    // every patch's terrain payload generation, which its vegetation follows
    let generations = |core: &SimCore| -> BTreeMap<(usize, usize), u64> {
        (core.heightmap.render_patch_keys_for_world_bounds(-1024.0, -1024.0, 1024.0, 1024.0))
            .into_iter()
            .map(|(x, z)| ((x, z), core.terrain_payload_generation_for_patch(x, z)))
            .collect()
    };
    let meets = |core: &SimCore, (x0, z0, x1, z1): (f32, f32, f32, f32)| {
        core.heightmap.render_patch_keys_for_world_bounds(x0, z0, x1, z1)
    };
    let before = generations(&core);
    let vegetation = core.vegetation_edits.epoch();
    let asset = format!("{PACK}:building.service.house_1_wide");
    let index = place_explicit(&mut core, &asset, Vector2::new(50.0, -90.0)).unwrap();
    let site = &core.allocator.building_sites[index];
    assert!(site.placed && site.surfaces.is_empty());
    let lot = meets(&core, site.lot_bounds());
    let beyond_pad = {
        let pad = meets(&core, site.bounds());
        lot.iter().filter(|key| !pad.contains(key)).count()
    };
    assert!(beyond_pad > 0, "a patch of the lot past the pad: {lot:?}");
    assert!(lot.len() < before.len(), "{lot:?}");
    let moved = |core: &SimCore, old: &BTreeMap<(usize, usize), u64>, what: &str| {
        let new = generations(core);
        for key in &lot {
            assert!(new[key] > old[key], "{what}: patch {key:?} of the lot stays");
        }
        new
    };
    let placed = moved(&core, &before, "place");
    assert!(core.bulldoze_building(index));
    let removed = moved(&core, &placed, "bulldoze");
    assert!(core.undo_action_internal());
    let restored = moved(&core, &removed, "undo");
    assert!(core.allocator.building_sites[core.allocator.buildings.len() - 1].placed);
    assert!(core.bulldoze_building(core.allocator.buildings.len() - 1));
    moved(&core, &restored, "bulldoze again");
    assert_eq!(core.vegetation_edits.epoch(), vegetation, "no vegetation revision moves");
}

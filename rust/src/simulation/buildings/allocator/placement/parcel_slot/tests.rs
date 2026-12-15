// SPDX-License-Identifier: GPL-3.0-or-later

//! Buildings placed on parcels and removed (`PARCEL-08` round G1b, `docs/parcels.md` sections
//! 18.1, 18.2 and 19.5): in any order on a painted town, whole buildings, every kind of the
//! frozen test pack on flat and sloped land, and beside the cells' buildings.

use super::ParcelSlotRejection;
use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::parcels::book::tests::{block_at, check, check_cuts, fill, grid_city_of};
use crate::simulation::parcels::joined::PlotRequest;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::types::Point;
use std::collections::BTreeMap;

pub(crate) const HOUSE: &str = "kuopio-test:building.residential.house_1";
pub(crate) const HOUSE_LEFT: &str = "kuopio-test:building.residential.house_1_left";
pub(crate) const HOUSE_RIGHT: &str = "kuopio-test:building.residential.house_1_right";
pub(crate) const ROW: &str = "kuopio-test:building.residential.rowhouse_1";
pub(crate) const KIOSK: &str = "kuopio-test:building.commercial.kiosk_1";
pub(crate) const BARBER: &str = "kuopio-test:building.commercial.barber_1";
pub(crate) const PHARMACY: &str = "kuopio-test:building.commercial.pharmacy_1";
pub(crate) const GROCERY: &str = "kuopio-test:building.commercial.grocery_store_1";
pub(crate) const MACHINERY: &str = "kuopio-test:building.industrial.machinery_factory_1";
pub(crate) const FOOD: &str = "kuopio-test:building.industrial.food_processing_factory_1";

/// The rectangle `entry` asks of a parcel of `land_use` (`super::parcel_need`): a house's recipe
/// rectangle on residential-low land, else its own need; for the tests of other modules.
pub(crate) fn parcel_need_of(
    entry: &crate::assets::AssetEntry,
    land_use: LandUse,
) -> Option<crate::assets::asset::PlotNeed> {
    super::parcel_need(entry, land_use).map(|need| need.rect())
}

/// The land use each kind of the frozen pack stands on.
pub(crate) fn land_use_of(asset: &str) -> LandUse {
    match asset {
        ROW => LandUse::ResidentialMedium,
        KIOSK | BARBER | PHARMACY | GROCERY => LandUse::CommercialLow,
        MACHINERY | FOOD => LandUse::IndustrialLow,
        _ => LandUse::ResidentialLow,
    }
}

/// Places `asset` on the plot the book picks for its need in the painted block at `(x, z)`,
/// through the allocator's slot and placement, as growth will (round G2): the request keyed by
/// `key`. The building's index, or the refusal (`None` from the book: no plot).
pub(crate) fn place_at(
    core: &mut SimCore,
    asset: &str,
    (x, z): (f32, f32),
    key: u64,
) -> Result<usize, Option<ParcelSlotRejection>> {
    core.adopt_pending_cell_lots();
    let land_use = land_use_of(asset);
    let block = block_at(core, x, z);
    // a house on residential-low land asks its recipe rectangle (`PARCEL-13` round P13c)
    let need = (core.allocator.registry.get(asset))
        .and_then(|entry| super::parcel_need(entry, land_use))
        .expect("a zoned asset with a need")
        .rect();
    let request = PlotRequest::for_rect(need.width, need.depth, key);
    let book = &core.parcels;
    let plot = book.plot_for(block, &request, land_use).ok_or(None)?;
    let plot = book.plot_to_build(block, &plot, land_use).ok_or(None)?;
    let road_block = book.block(block).expect("a block").clone();
    let slot = core.allocator.resolve_parcel_slot(
        asset,
        &plot,
        &road_block,
        &core.zoning,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.heightmap,
        core.demand.runtime_catalog(),
    );
    let slot = slot.map_err(Some)?;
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

/// Replaces the registry with the frozen test pack's stock and its kiosk (`ZONE-28`).
pub(crate) fn install_stock(core: &mut SimCore) {
    let entries = crate::nodes::sim::core::street_scene::town_entries_with_kiosk()
        .unwrap_or_else(|error| panic!("{error}"));
    core.replace_asset_registry(entries);
}

// The painted town: the W2 grid of 3 by 3 blocks of 100 m with the frozen pack's stock, a
// block of houses, one of row houses, two of shops, two of industry, and the street side at
// (-180, -100) on the large land west of the grid painted with houses (since round U3 a Block
// click on large land zones the street side under the point between its nodes, not the cell's
// whole block of large land).
pub(crate) fn painted_town() -> SimCore {
    painted_town_of(1024.0)
}

// The painted town on a flat world of `world_m` metres (round PF3).
pub(crate) fn painted_town_of(world_m: f32) -> SimCore {
    let mut core = grid_city_of(world_m);
    install_stock(&mut core);
    for (use_, x, z) in [
        (LandUse::ResidentialLow, -100.0, -100.0),
        (LandUse::ResidentialMedium, 0.0, -100.0),
        (LandUse::CommercialLow, 100.0, -100.0),
        (LandUse::IndustrialLow, -100.0, 0.0),
        (LandUse::IndustrialLow, 0.0, 0.0),
        (LandUse::CommercialLow, 100.0, 0.0),
        (LandUse::ResidentialLow, -180.0, -100.0),
    ] {
        fill(&mut core, LineValue::Land(use_), x, z);
    }
    core.adopt_pending_cell_lots();
    core
}

// What the list places, in order: an asset and the point of its block.
const LIST: [(&str, (f32, f32)); 14] = [
    (HOUSE, (-100.0, -100.0)),
    (HOUSE_LEFT, (-100.0, -100.0)),
    (HOUSE_RIGHT, (-100.0, -100.0)),
    (ROW, (0.0, -100.0)),
    (ROW, (0.0, -100.0)),
    (KIOSK, (100.0, -100.0)),
    (BARBER, (100.0, -100.0)),
    (PHARMACY, (100.0, -100.0)),
    (GROCERY, (100.0, 0.0)),
    (MACHINERY, (-100.0, 0.0)),
    (FOOD, (0.0, 0.0)),
    (HOUSE, (-180.0, -100.0)),
    (HOUSE_LEFT, (-180.0, -100.0)),
    (HOUSE, (-100.0, -100.0)),
];

// One building on a parcel as the city holds it: its land, its pose and attachment as bits.
type Placed = (u64, String, [u32; 4], usize, i8, u32);

fn placed(core: &SimCore) -> Vec<Placed> {
    (core.allocator.buildings.iter())
        .map(|b| {
            (
                b.parcel_id.raw(),
                b.asset_id.clone(),
                [
                    b.center_x.to_bits(),
                    b.center_y.to_bits(),
                    b.facing_dir.x.to_bits(),
                    b.facing_dir.y.to_bits(),
                ],
                b.edge_idx,
                b.side,
                b.frontage_t.to_bits(),
            )
        })
        .collect()
}

// After every step: the cache equals cuts from nothing (round W2's check), both checks of the
// kernel are clean on every cached cut, and every built parcel is the polygon placed.
fn check_all(core: &mut SimCore, name: &str, polygons: &BTreeMap<u64, Vec<Point>>) {
    check(core, name);
    check_cuts(&core.parcels);
    let built = core.parcels.built();
    assert_eq!(built.len(), polygons.len(), "{name}: built parcels");
    for (id, polygon) in polygons {
        assert_eq!(
            &built.get(*id).expect("a built parcel").polygon,
            polygon,
            "{name}: built parcel {id} byte for byte"
        );
    }
}

// The free parcels of every painted block.
fn free_parcels(core: &SimCore) -> BTreeMap<u64, Vec<Vec<Point>>> {
    let book = &core.parcels;
    let mut keys = Vec::new();
    let mut out = BTreeMap::new();
    for cell in [(-1, -1), (-1, 0), (0, -1), (0, 0)] {
        book.painted_blocks_in_chunk(cell, &mut keys);
        for &key in &keys {
            let parcels = book.free_parcels(key).iter().map(|p| p.polygon.clone());
            out.insert(key, parcels.collect());
        }
    }
    out
}

// Places the list, then removes its buildings in `order` (positions in the list), checking
// after every step. Returns what was placed, and the free parcels before and after.
fn run(order: &[usize]) -> (Vec<Placed>, SimCore) {
    let mut core = painted_town();
    let before = free_parcels(&core);
    let mut polygons = BTreeMap::new();
    let mut handles = Vec::new();
    for (i, &(asset, at)) in LIST.iter().enumerate() {
        let index = place_at(&mut core, asset, at, i as u64)
            .unwrap_or_else(|why| panic!("{asset} at {at:?}: {why:?}"));
        let land = core.allocator.buildings[index].parcel_id;
        let LandKind::Built(id) = land.kind() else {
            panic!("{asset}: land {land:?} is no built parcel");
        };
        core.adopt_pending_cell_lots();
        polygons.insert(id, core.parcels.built().get(id).unwrap().polygon.clone());
        handles.push((core.allocator.building_handles.handle(index), id));
        check_all(&mut core, &format!("{asset} placed"), &polygons);
    }
    let list = placed(&core);
    for &at in order {
        let (handle, id) = handles[at];
        let index = core.allocator.building_handles.resolve(handle).unwrap();
        assert!(core.bulldoze_building(index), "removal {at}");
        polygons.remove(&id);
        core.adopt_pending_cell_lots();
        check_all(&mut core, &format!("{} removed", LIST[at].0), &polygons);
    }
    if order.len() == LIST.len() {
        assert_eq!(
            free_parcels(&core),
            before,
            "every building gone: the town's parcels"
        );
    }
    (list, core)
}

#[test]
fn buildings_are_placed_and_removed_on_parcels_in_any_order() {
    let all: Vec<usize> = (0..LIST.len()).collect();
    let reversed: Vec<usize> = all.iter().rev().copied().collect();
    let mut odd_first: Vec<usize> = all.iter().copied().filter(|i| i % 2 == 1).collect();
    odd_first.extend(all.iter().copied().filter(|i| i % 2 == 0));
    let (a, _) = run(&all);
    let (b, _) = run(&reversed);
    let (c, _) = run(&odd_first);
    // the same list in the same order gives the same city
    assert_eq!(a, b);
    assert_eq!(a, c);
    for (land, asset, ..) in &a {
        assert!(
            matches!(LandId::from_raw(*land).kind(), LandKind::Built(_)),
            "{asset}"
        );
    }
}

#[test]
fn placing_the_same_list_twice_gives_the_same_city() {
    let fingerprint = |core: &SimCore| {
        let record = crate::nodes::sim::core::PopulatedCity::record_of(core, 0);
        crate::nodes::sim::core::day_record::semantic_fingerprint(core, &record)
    };
    let (a, core_a) = run(&[]);
    let (b, core_b) = run(&[]);
    assert_eq!(a, b);
    assert_eq!(fingerprint(&core_a), fingerprint(&core_b));
    let built = |core: &SimCore| {
        (core.parcels.built().iter())
            .map(|(id, record)| (id, record.clone(), core.parcels.built().site(id).copied()))
            .collect::<Vec<_>>()
    };
    assert_eq!(built(&core_a), built(&core_b));
}

// ---------------------------------------------------------------------------------------------
// A whole building (bar G1b-2).

// What a building leaves behind in the indices, caches and book, for the comparison before
// its placement and after its removal: the semantic fingerprint's parts but the treasury (a
// demolition pays), the 512 m building index, the entrances, the sites, the book's built
// parcels, taken land and free parcels.
pub(crate) fn left_behind(core: &mut SimCore) -> impl PartialEq + std::fmt::Debug + use<> {
    core.adopt_pending_cell_lots();
    core.allocator.rebuild_zone_index();
    let record = crate::nodes::sim::core::PopulatedCity::record_of(core, 0);
    let parts: Vec<_> = crate::nodes::sim::core::day_record::semantic_fingerprint(core, &record)
        .into_iter()
        .filter(|(name, _)| !matches!(*name, "record" | "treasury"))
        .collect();
    let mut chunks: Vec<_> = (core.allocator.building_chunks.iter())
        .filter(|(_, held)| !held.is_empty())
        .map(|(cell, held)| (*cell, held.clone()))
        .collect();
    chunks.sort();
    (
        parts,
        chunks,
        format!("{:?}", core.allocator.entrances),
        core.allocator.building_sites.len(),
        core.allocator.parcel_buildings.len(),
        core.parcels.built().len(),
        core.parcels.built().taken_len(),
        free_parcels(core),
    )
}

#[test]
fn a_building_on_a_parcel_is_a_whole_building() {
    use crate::simulation::network::types::TransitFlags;
    let mut core = painted_town();
    let before = left_behind(&mut core);
    let index = place_at(&mut core, HOUSE, (-100.0, -100.0), 0).unwrap();
    let b = core.allocator.buildings[index].clone();
    // its entrance: on its own road and side, a side with a sidewalk, with walking and driving
    // lanes
    let entrance = core.allocator.entrances[index].clone();
    assert_eq!((entrance.edge_idx, entrance.side), (b.edge_idx, b.side));
    assert!(core.region_graph.takes_buildings(b.edge_idx, b.side));
    assert!(entrance.foot_lane_fwd != usize::MAX || entrance.foot_lane_bkw != usize::MAX);
    assert!(entrance.car_lane_fwd != usize::MAX || entrance.car_lane_bkw != usize::MAX);
    // routing reaches the door's road from the town's far corner
    core.transit_network
        .rebuild_cch_and_check(&core.region_graph);
    let graph = &core.region_graph;
    let far = (0..graph.node_count() as u32)
        .filter(|&n| {
            (n as usize) < graph.node_adjacency_count()
                && graph
                    .node_adjacency(n)
                    .iter()
                    .any(|&e| !graph.edge(e).deleted)
        })
        .min_by(|&p, &q| {
            let d = |n: u32| (graph.node(n).pos.x - 150.0).hypot(graph.node(n).pos.z - 150.0);
            d(p).total_cmp(&d(q))
        })
        .unwrap();
    let road = graph.edge(b.edge_idx);
    for node in [road.start_node, road.end_node] {
        let node = graph.get_valid_node(node);
        let path = (core.transit_network.cch_graph).find_path(
            far,
            node,
            usize::MAX,
            usize::MAX,
            graph,
            TransitFlags::CAR,
        );
        assert!(path.is_some(), "a route from the far corner to node {node}");
    }
    // the pad solved on its rectangle, the site published, the building in the 512 m index
    assert!(b.support_height_m.is_finite());
    assert!(
        !core.allocator.building_sites[index]
            .footprint_world
            .is_empty()
    );
    core.allocator.rebuild_zone_index();
    assert!(
        (core.allocator.building_chunks.values()).any(|held| held.contains(&index)),
        "in the 512 m building index"
    );
    // removed: nothing of it is left in any index, cache or book
    assert!(core.bulldoze_building(index));
    assert_eq!(left_behind(&mut core), before);
}

// ---------------------------------------------------------------------------------------------
// Every kind, flat and sloped (bar G1b-3).

// A blank world of 512 m on a plane climbing `gradient` (along x, the street; along z, across
// it), one straight street along x from -80 to 80 m through it (the `TERRAIN-82` hillside
// fixture's street, `hillside_street`), the land north of it painted with the land use of
// `asset`.
pub(super) fn slope_street(gradient: godot::prelude::Vector2, asset: &str) -> SimCore {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, plane};
    use godot::prelude::Vector2;
    let mut core = blank_world(|core| plane(core, gradient));
    install_stock(&mut core);
    add_street(
        &mut core,
        &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)],
    )
    .expect("the street");
    core.adopt_pending_cell_lots();
    fill(&mut core, LineValue::Land(land_use_of(asset)), 40.0, 30.0);
    core
}

const KINDS: [&str; 10] = [
    HOUSE,
    HOUSE_LEFT,
    HOUSE_RIGHT,
    ROW,
    KIOSK,
    BARBER,
    PHARMACY,
    GROCERY,
    MACHINERY,
    FOOD,
];

// The outcome of `asset` on the street's ground climbing `gradient`: on the parcel the book
// picks, and on a zoning lot where the hillside matrices place one (the street's middle, the
// lot's front 10 m from the centreline, `place_kind_on_cell_lot`), each as its refusal's name.
fn on_ground(
    asset: &str,
    gradient: godot::prelude::Vector2,
) -> (Result<(), String>, Result<(), String>) {
    use crate::nodes::sim::core::street_scene::place_kind_on_cell_lot;
    let mut core = slope_street(gradient, asset);
    let parcel = match place_at(&mut core, asset, (40.0, 30.0), 0) {
        Ok(_) => Ok(()),
        Err(Some(ParcelSlotRejection::Site(why))) => Err(format!("{why:?}")),
        Err(other) => Err(format!("{other:?}")),
    };
    let mut core = slope_street(gradient, asset);
    // the side of edge 0 whose outward points north, where the parcel stands
    let tangent =
        super::super::super::BuildingAllocator::sample_tangent_on_edge(&core.region_graph, 0, 0.5);
    let side = if tangent.x > 0.0 { -1.0 } else { 1.0 };
    let lot = place_kind_on_cell_lot(&mut core, asset, 0, 0.0, side, None).map(|_| ());
    (parcel, lot)
}

// Every kind of the frozen pack on a flat parcel, on the steepest ground it builds on and
// refused with its reason on the next grade of the record
// (`lots_and_parcels_on_the_same_ground_record`), with the street climbing along it and with the
// ground rising and falling across it; on each sloped grade the lot where the hillside matrices
// place one gives the same verdict (round G1c, finding 2: no ground rule of a lot is missing on
// a parcel; section 18.3's table).
#[test]
fn every_kind_builds_flat_and_on_its_slope_and_is_refused_steeper() {
    use godot::prelude::Vector2;
    const RAMP: &str = "SetbackRampTooSteep";
    const TIE_IN: &str = "SiteSupportTieInInvalid";
    // along the street: steepest, next, its refusal; across it: the same
    let table = [
        (HOUSE, (0.14, 0.15, RAMP), (0.30, 0.35, RAMP)),
        (HOUSE_LEFT, (0.13, 0.14, RAMP), (0.35, 0.40, RAMP)),
        (HOUSE_RIGHT, (0.13, 0.14, RAMP), (0.35, 0.40, RAMP)),
        (ROW, (0.08, 0.11, TIE_IN), (0.35, 0.40, TIE_IN)),
        (KIOSK, (0.25, 0.30, TIE_IN), (0.40, 0.45, TIE_IN)),
        (BARBER, (0.15, 0.16, RAMP), (0.35, 0.40, TIE_IN)),
        (PHARMACY, (0.11, 0.12, RAMP), (0.30, 0.35, TIE_IN)),
        (GROCERY, (0.18, 0.20, RAMP), (0.25, 0.30, RAMP)),
        (MACHINERY, (0.15, 0.16, RAMP), (0.30, 0.35, TIE_IN)),
        (FOOD, (0.11, 0.12, RAMP), (0.30, 0.35, TIE_IN)),
    ];
    assert_eq!(table.len(), KINDS.len());
    for (asset, along, across) in table {
        assert_eq!(on_ground(asset, Vector2::ZERO), (Ok(()), Ok(())), "{asset} flat");
        let directions = [
            ("along", Vector2::new(1.0, 0.0), along),
            ("rising across", Vector2::new(0.0, 1.0), across),
            ("falling across", Vector2::new(0.0, -1.0), across),
        ];
        for (name, direction, (steepest, next, why)) in directions {
            for (grade, want) in [(steepest, Ok(())), (next, Err(why.to_owned()))] {
                let (parcel, lot) = on_ground(asset, direction * grade);
                // a house or a shop on a parcel stands on a generated plot (rounds P13c and
                // P13e2), whose grades `plot_tests.rs` and `shop_tests.rs` record; its authored
                // site on a lot keeps this table's
                if !super::has_recipe(land_use_of(asset)) {
                    assert_eq!(parcel, want, "{asset} on a parcel, {name} {grade}");
                }
                assert_eq!(lot, want, "{asset} on a lot, {name} {grade}");
            }
        }
    }
}

// The lot's and the parcel's placement of every kind on the same ground (round G1c, finding 2):
// per grade along the street and across it, (a) the lot where the hillside matrices place it
// (the street's middle, its front 10 m from the centreline, `place_kind_on_cell_lot`), (b) the parcel,
// (c) a lot at the parcel's own pose (the parcel's centre on the flat, which no terrain moves:
// the split and the rectangle read none). Each line: the verdict, the centre, the support.
#[test]
#[ignore = "a record: run by hand"]
fn lots_and_parcels_on_the_same_ground_record() {
    use crate::nodes::sim::core::street_scene::place_kind_on_cell_lot;
    use crate::simulation::buildings::allocator::BuildingAllocator;
    use godot::prelude::Vector2;
    let show = |core: &SimCore, placed: Result<usize, String>| match placed {
        Ok(i) => {
            let b = &core.allocator.buildings[i];
            format!(
                "ok ({:.2}, {:.2}) h {:.2}",
                b.center_x, b.center_y, b.support_height_m
            )
        }
        Err(why) => why,
    };
    let along = [
        0.0, 0.04, 0.07, 0.08, 0.11, 0.12, 0.13, 0.14, 0.15, 0.16, 0.18, 0.2, 0.25, 0.3,
    ];
    // rising behind the site (north of the street, up the slope), then falling behind it
    let across = [
        0.0, 0.1, 0.2, 0.25, 0.3, 0.35, 0.4, 0.45, 0.5, 0.6, -0.1, -0.2, -0.25, -0.3, -0.35, -0.4,
        -0.45, -0.5, -0.6,
    ];
    for asset in KINDS {
        let flat = {
            let mut core = slope_street(Vector2::ZERO, asset);
            let i = place_at(&mut core, asset, (40.0, 30.0), 0).expect("flat");
            let b = &core.allocator.buildings[i];
            Vector2::new(b.center_x, b.center_y)
        };
        for (direction, grade) in
            (along.iter().map(|&g| ("along", g))).chain(across.iter().map(|&g| ("across", g)))
        {
            let gradient = match direction {
                "along" => Vector2::new(grade, 0.0),
                _ => Vector2::new(0.0, grade),
            };
            let parcel = {
                let mut core = slope_street(gradient, asset);
                let placed = place_at(&mut core, asset, (40.0, 30.0), 0);
                show(&core, placed.map_err(|e| format!("{e:?}")))
            };
            // the edge's side whose outward points north (+z)
            let lot = |along: f32, out: Option<f32>| {
                let mut core = slope_street(gradient, asset);
                let tangent = core
                    .region_graph
                    .get_edge(0)
                    .map(|_| BuildingAllocator::sample_tangent_on_edge(&core.region_graph, 0, 0.5));
                let side = if tangent.is_some_and(|t| t.x > 0.0) {
                    -1.0
                } else {
                    1.0
                };
                let along = if tangent.is_some_and(|t| t.x > 0.0) {
                    along
                } else {
                    -along
                };
                let placed = place_kind_on_cell_lot(&mut core, asset, 0, along, side, out);
                show(&core, placed)
            };
            let matrix = lot(0.0, None);
            let same_pose = lot(flat.x, Some(flat.y));
            eprintln!(
                "SAME_GROUND {asset} {direction} {grade}: lot {matrix} | parcel {parcel} | lot at the parcel's pose {same_pose}"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The two systems beside each other (bar G1b-4).

// Asserts that no free parcel of the painted block `key` shares area with the land `taken`
// (world millimetres), and that the cache and both checks hold.
fn no_free_parcel_across(core: &mut SimCore, key: u64, taken: &[Vec<Point>], name: &str) {
    use crate::simulation::parcels::geom::polygons_overlap;
    check(core, name);
    check_cuts(&core.parcels);
    let origin = core.parcels.block(key).unwrap().origin;
    let free = core.parcels.free_parcels(key);
    assert!(!free.is_empty(), "{name}: the block keeps free parcels");
    for polygon in taken {
        let local: Vec<Point> = (polygon.iter())
            .map(|p| [p[0] - origin[0], p[1] - origin[1]])
            .collect();
        for parcel in free {
            assert!(
                !polygons_overlap(&parcel.polygon, &local),
                "{name}: a free parcel across taken land"
            );
        }
    }
}

// The taken land the book holds for building `index`.
fn taken_of(core: &mut SimCore, index: usize) -> Vec<Vec<Point>> {
    core.adopt_pending_cell_lots();
    let owner = core.allocator.building_handles.handle(index).to_bits();
    core.parcels.built().taken(owner).to_vec()
}

#[test]
fn a_cell_lot_building_is_taken_land_and_keeps_off_parcel_buildings() {
    use crate::simulation::economy::demand::DemandSpawnAction;
    use crate::simulation::zoning::{ZoneDensity, ZoneType};
    let mut core = painted_town();
    let key = block_at(&core, -100.0, -100.0);
    let painted_only = core.parcels.free_parcels(key).to_vec();
    let profile = (core.zoning.profiles)
        .runtime_id_for_zone_density(ZoneType::Residential, ZoneDensity::Low)
        .unwrap();
    let spawn = |core: &mut SimCore, x: f32, z: f32| {
        let lot = (core.zoning)
            .place_or_rezone_default_parcel_at(x, z, profile, &core.region_graph)
            .map_err(|e| format!("{e:?}"))?;
        let placed = core.allocator.execute_demand_spawn_action(
            &DemandSpawnAction {
                parcel_id: lot.into(),
                asset_id: HOUSE_LEFT.into(),
            },
            &mut core.zoning,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        );
        core.publish_pending_building_site_changes();
        placed.map_err(|e| format!("{e:?}"))
    };
    // a cell-lot building first: its lot is taken land, no free parcel is offered across it
    let index = spawn(&mut core, -60.0, -120.0).expect("a house on a zoning lot");
    assert_eq!(
        core.allocator.buildings[index].parcel_id.kind(),
        LandKind::Zoning(core.allocator.buildings[index].parcel_id.zoning().unwrap())
    );
    let taken = taken_of(&mut core, index);
    assert_eq!(taken.len(), 1, "its lot");
    no_free_parcel_across(&mut core, key, &taken, "a cell building");
    // a parcel building placed beside it stands clear of its lot
    let beside = place_at(&mut core, HOUSE, (-100.0, -100.0), 1).expect("a parcel house");
    core.adopt_pending_cell_lots();
    let LandKind::Built(id) = core.allocator.buildings[beside].parcel_id.kind() else {
        panic!("a built parcel");
    };
    let polygon = core.parcels.built().get(id).unwrap().polygon.clone();
    assert!(!crate::simulation::parcels::geom::polygons_overlap(
        &polygon, &taken[0]
    ));
    // removal either way frees the land
    assert!(core.bulldoze_building(index));
    core.adopt_pending_cell_lots();
    let beside = (0..core.allocator.buildings.len())
        .find(|&i| core.allocator.buildings[i].parcel_id == LandId::built(id))
        .unwrap();
    assert!(core.bulldoze_building(beside));
    core.adopt_pending_cell_lots();
    check(&mut core, "both removed");
    assert_eq!(core.parcels.free_parcels(key), painted_only.as_slice());
    assert_eq!(core.parcels.built().taken_len(), 0);

    // a parcel building first: today's placement of a lot over it is refused by the cells'
    // overlap test of flat supports
    let house = place_at(&mut core, HOUSE, (-100.0, -100.0), 2).expect("a parcel house");
    let at = core.allocator.buildings[house].clone();
    let refused = spawn(&mut core, at.center_x, at.center_y);
    assert!(
        refused.is_err(),
        "a lot over a parcel building: {refused:?}"
    );
    eprintln!("RECORD a lot over a parcel building: {refused:?}");
}

#[test]
fn explicit_sites_fields_and_extraction_areas_are_taken_land() {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world};
    use godot::prelude::Vector2;
    for mine in [false, true] {
        // a flat world, one street, an explicit farm or mine north of it with a field or an
        // extraction area of 4 ha behind, and the large land beside painted with industry
        let mut core = blank_world(|_| {});
        install_stock(&mut core);
        add_street(
            &mut core,
            &[Vector2::new(-120.0, 0.0), Vector2::new(120.0, 0.0)],
        )
        .expect("the street");
        core.adopt_pending_cell_lots();
        let asset = if mine {
            "kuopio-test:building.industrial.coal_mine_1"
        } else {
            "kuopio-test:building.agricultural.grain_farm_1"
        };
        let owner = (core.place_industry_building_internal(asset, 0.0, 8.0))
            .unwrap_or_else(|e| panic!("{asset}: {e:?}"));
        let back = (core.allocator.building_sites[owner]
            .lot_footprint_world
            .iter())
        .map(|point| point.y)
        .fold(f32::NEG_INFINITY, f32::max);
        let origin = Vector2::new(-100.0, back + 1.0);
        let polygon = vec![
            origin,
            origin + Vector2::new(200.0, 0.0),
            origin + Vector2::new(200.0, 200.0),
            origin + Vector2::new(0.0, 200.0),
        ];
        if mine {
            assert!(core.paint_world_coal_deposit_internal(
                origin + Vector2::new(100.0, 100.0),
                160.0,
                100.0,
            ));
            core.commit_extractor_polygon_internal(owner, polygon)
                .expect("an extraction area");
        } else {
            core.commit_field_polygon_internal(owner, polygon)
                .expect("a field");
        }
        let land = taken_of(&mut core, owner);
        assert_eq!(land.len(), 2, "{asset}: the lot and the area");
        for x in [-60.0, 60.0] {
            fill(&mut core, LineValue::Land(LandUse::IndustrialLow), x, 30.0);
            let key = block_at(&core, x, 30.0);
            no_free_parcel_across(&mut core, key, &land, asset);
        }
        let painted: Vec<_> = [-60.0, 60.0]
            .map(|x| block_at(&core, x, 30.0))
            .map(|key| core.parcels.free_parcels(key).len())
            .to_vec();
        assert!(core.bulldoze_building(owner));
        core.adopt_pending_cell_lots();
        check(&mut core, "a producer removed");
        assert_eq!(core.parcels.built().taken_len(), 0);
        let freed: Vec<_> = [-60.0, 60.0]
            .map(|x| block_at(&core, x, 30.0))
            .map(|key| core.parcels.free_parcels(key).len())
            .to_vec();
        eprintln!(
            "RECORD {asset}: free parcels beside it {painted:?}, after its removal {freed:?}"
        );
        assert!(freed.iter().sum::<usize>() > painted.iter().sum::<usize>());
    }
}

/// Round UN3 (20.33 point 4): player placement on zoned land is unchanged by the lot rule. A
/// mine (an explicit site) the player places in the painted town's zoned industry block is
/// taken land, its own site's polygons; no lot is cut, the block keeps free parcels round it,
/// none across it, and the book equals the book from nothing.
#[test]
fn a_building_the_player_places_on_zoned_land_takes_its_site_and_cuts_no_lot() {
    let mut core = painted_town();
    let lots = core.parcels.land_counters().lots;
    let mine = "kuopio-test:building.industrial.coal_mine_1";
    let owner = (core.place_industry_building_internal(mine, -100.0, -20.0))
        .unwrap_or_else(|e| panic!("the mine: {e:?}"));
    let land = taken_of(&mut core, owner);
    assert!(!land.is_empty(), "the mine's site is taken land");
    let key = block_at(&core, -100.0, 0.0);
    no_free_parcel_across(&mut core, key, &land, "a placed mine");
    assert_eq!(core.parcels.land_counters().lots, lots, "no lot cut");
}

// The mirror risk of section 18.8 through the game's own transform: every anchor of a `_left`
// and a `_right` house, placed in the world by the building's pose and
// `building_local_xz_basis`, stands where the need's reading of the saved rectangle puts it
// (section 18.1, step 2: the need's `along` against the frame's `t`), within 1 cm.
#[test]
fn a_left_and_a_right_house_stand_as_their_sites_say() {
    use crate::simulation::buildings::allocator::building_local_xz_basis;
    use godot::prelude::Vector2;
    let mut core = painted_town();
    let mut drives = Vec::new();
    for (k, asset) in [HOUSE_LEFT, HOUSE_RIGHT].into_iter().enumerate() {
        let index = place_at(&mut core, asset, (-100.0, -100.0), k as u64).unwrap();
        core.adopt_pending_cell_lots();
        let b = core.allocator.buildings[index].clone();
        let LandKind::Built(id) = b.parcel_id.kind() else {
            panic!("a built parcel");
        };
        let saved = *core.parcels.built().site(id).unwrap();
        let entry = core.allocator.registry.get(asset).unwrap();
        // the need it stands by and its site's anchors: a generated plot's on house land
        // (`PARCEL-13` round P13c)
        let need = crate::simulation::buildings::allocator::placed_need(&b, &core.allocator.registry);
        let site = core.allocator.site_of(index).unwrap();
        let rect = saved.rect(&need);
        let (basis_x, basis_z) =
            building_local_xz_basis(b.facing_dir, entry.manifest.building_frontage_forward());
        let (ux, uz) = (rect.dir[0] as f64, rect.dir[1] as f64);
        let l = (ux * ux + uz * uz).sqrt();
        let (u, n) = ([ux / l, uz / l], [-uz / l, ux / l]);
        let centre_t = (rect.along as f64 + rect.width as f64 * 0.5) / l;
        let centre_h = (rect.across as f64 + rect.depth as f64 * 0.5) / l;
        for anchor in site.anchors.iter() {
            let [x, _, z] = anchor.position;
            let game = Vector2::new(b.center_x, b.center_y) + basis_x * x + basis_z * z;
            let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
            let [a, back] = need.place([mm(x), mm(z)]);
            let t = centre_t + (need.width as f64 * 0.5 - a as f64);
            let h = centre_h + (back as f64 - need.depth as f64 * 0.5);
            let site = [0, 1]
                .map(|c| (saved.block_origin[c] + rect.anchor[c]) as f64 + u[c] * t + n[c] * h);
            let d =
                (f64::from(game.x) - site[0] / 1000.0).hypot(f64::from(game.y) - site[1] / 1000.0);
            assert!(
                d < 0.01,
                "{asset} anchor {}: {d} m between the two readings",
                anchor.name
            );
            if anchor.anchor_type == crate::assets::AnchorType::Driveway {
                drives.push((asset, a - need.width / 2));
            }
        }
    }
    // the `_left` house's drive and the `_right` house's stand at opposite ends of their sites
    assert_eq!(drives.len(), 2);
    let (left, right) = (drives[0].1, drives[1].1);
    assert!(left.signum() == -right.signum(), "{drives:?}");
}

// ---------------------------------------------------------------------------------------------
// The cost (bar G1b-7).

// Round PF1's split of the book's step for a building placed (`docs/parcels.md` 20.32,
// "Analysis: round PF1"), measured on the book just after `add_built_site`: the window rule's
// call alone as `after_built` made it (the least of three), the same call with the new parcel
// as the only built land (so without the shapes of the city's buildings), the lookup of the
// blocks under the parcel and the cut of those entries alone; and whether the step changed
// anything but the entries under the parcel (the open blocks, and the free parcels of every
// other entry within 300 m).
#[derive(Default)]
struct Pf1Split {
    window: Vec<f64>,
    window_alone: Vec<f64>,
    under: Vec<f64>,
    cut: Vec<f64>,
    counts: Vec<[u64; 9]>,
    alone_shapes: Vec<u64>,
    open_changed: usize,
    others_changed: usize,
}

impl Pf1Split {
    fn split(
        &mut self,
        book: &crate::simulation::parcels::book::ParcelBook,
        polygon: &[crate::simulation::parcels::types::Point],
        pb: [i64; 4],
        open_before: &crate::simulation::parcels::blocks::ZonedBlocks,
        entries_before: &[(u64, Option<crate::simulation::parcels::book::free::FreeBlock>)],
    ) {
        use crate::simulation::parcels::blocks::ZonedEdit;
        use crate::simulation::parcels::book::free::entry_from_nothing;
        use std::time::Instant;
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
        let world = *book.world();
        let (store, lines, open) = (book.store(), book.lines(), book.open_blocks());
        let edit = ZonedEdit {
            built: vec![pb],
            ..ZonedEdit::default()
        };
        let land = |b: [i64; 4]| book.built().land_meeting(&world, b);
        let meets = |b: [i64; 4]| pb[0] <= b[2] && b[0] <= pb[2] && pb[1] <= b[3] && b[1] <= pb[3];
        let alone = |b: [i64; 4]| if meets(b) { vec![polygon.to_vec()] } else { Vec::new() };
        let (mut least, mut least_alone) = (f64::MAX, f64::MAX);
        for _ in 0..3 {
            let t = Instant::now();
            let done = store.zoned_window(lines, &land, open, &edit);
            least = least.min(ms(t));
            let c = done.counters;
            let t = Instant::now();
            let bare = store.zoned_window(lines, &alone, open, &edit);
            least_alone = least_alone.min(ms(t));
            if self.counts.len() < self.window.len() + 1 {
                self.counts.push([
                    c.window_cells,
                    c.fall_back_cells,
                    c.cells_read,
                    c.shapes,
                    c.overlays,
                    c.overlay_vertices,
                    c.made,
                    done.make.len() as u64,
                    done.drop.len() as u64,
                ]);
                self.alone_shapes.push(bare.counters.shapes);
            }
        }
        self.window.push(least);
        self.window_alone.push(least_alone);
        let t = Instant::now();
        let under = book.blocks_of_built(polygon);
        self.under.push(ms(t));
        let t = Instant::now();
        for &key in &under {
            if let Some(block) = book.block(key) {
                std::hint::black_box(entry_from_nothing(lines, block, book.built(), &world));
            }
        }
        self.cut.push(ms(t));
        if open.zoned() != *open_before {
            self.open_changed += 1;
        }
        if (entries_before.iter())
            .any(|(k, e)| !under.contains(k) && book.free_block(*k) != e.as_ref())
        {
            self.others_changed += 1;
        }
    }

    fn report(&mut self) {
        let mid = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            (v.get(v.len() / 2).copied().unwrap_or(0.0), v.last().copied().unwrap_or(0.0))
        };
        let n = self.window.len();
        let (window, alone, under, cut) = (
            mid(&mut self.window),
            mid(&mut self.window_alone),
            mid(&mut self.under),
            mid(&mut self.cut),
        );
        let mut columns = [0u64; 9];
        for (k, column) in columns.iter_mut().enumerate() {
            let mut v: Vec<u64> = self.counts.iter().map(|c| c[k]).collect();
            v.sort_unstable();
            *column = v.get(v.len() / 2).copied().unwrap_or(0);
        }
        self.alone_shapes.sort_unstable();
        eprintln!(
            "RECORD PF1 a building placed, split (n={n}; median, worst ms): the window's call {:.3}, {:.3}; the same with the new parcel as the only built land {:.3}, {:.3}; the blocks under it {:.4}, {:.4}; the cut of those entries alone {:.3}, {:.3}",
            window.0, window.1, alone.0, alone.1, under.0, under.1, cut.0, cut.1
        );
        eprintln!(
            "RECORD PF1 the window's medians: {} cells (fall-back {}), {} cells read, {} shapes ({} with the new parcel as the only built land), {} overlays of {} vertices, {} blocks made, {} new, {} dropped; the open blocks changed in {} of {n} placements; an entry not under the parcel changed in {}",
            columns[0],
            columns[1],
            columns[2],
            columns[3],
            self.alone_shapes.get(n / 2).copied().unwrap_or(0),
            columns[4],
            columns[5],
            columns[6],
            columns[7],
            columns[8],
            self.open_changed,
            self.others_changed
        );
    }
}

// A placement and a removal on the benchmark city, timed: houses placed one at a time on the
// large land round the city painted with houses, each removed again; the book's part (the
// built parcel recorded with its block cut again; released with its block cut again) and the
// allocator's part (the slot resolved, the building placed; the bulldoze), median and worst;
// the first telling of every building's land (as after a load); and the tap on a cell-lot
// removal and placement far from paint: its counters and time.
//
// `$TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::tests::parcel_placement_record_on_the_benchmark_city --exact --ignored --nocapture`,
// release, eight workers on the performance cores.
#[test]
#[ignore = "release record of PARCEL-08 round G1b on the 30k benchmark city"]
fn parcel_placement_record_on_the_benchmark_city() {
    use crate::nodes::sim::core::PopulatedCity;
    use crate::simulation::parcels::blocks::BlockLand;
    use crate::simulation::parcels::book::ParcelBook;
    use crate::simulation::parcels::book::tests::inside_point;
    use std::time::Instant;
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let (mut core, _) = PopulatedCity::build_on(30_000, crate::nodes::sim::core::CityLand::Parcels).into_core();
    core.adopt_pending_cell_lots();
    assert!(
        core.allocator.registry.get(HOUSE).is_some(),
        "the city's stock has the house"
    );
    let world = *core.parcels.world();
    core.parcels = ParcelBook::from_roads(world, &core.region_graph, &core.transit_network.roadbed);
    let t = Instant::now();
    core.adopt_pending_cell_lots();
    eprintln!(
        "RECORD every building's land told: {} buildings, {:.2} ms, {:?}",
        core.allocator.buildings.len(),
        ms(t),
        core.parcels.land_counters()
    );
    // the large land round the city, painted with houses
    // the blocks of the block maker with large land (the store's before round U4)
    let points: Vec<(f32, f32)> = (crate::simulation::parcels::blocks::blocks_with_large_land(
        &core.region_graph,
        &core.transit_network.roadbed,
        &world,
    )
    .blocks
    .iter())
        .filter(|b| matches!(b.land, BlockLand::Large { .. }))
        .filter_map(inside_point)
        .map(|p| (p[0] as f32 / 1000.0, p[1] as f32 / 1000.0))
        .collect();
    for &(x, z) in &points {
        fill(&mut core, LineValue::Land(LandUse::ResidentialLow), x, z);
    }
    let (mut book_add, mut alloc_place, mut alloc_remove, mut book_release) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut pf1 = Pf1Split::default();
    let mut pf5 = Vec::new();
    let catalog = core.demand.runtime_catalog().clone();
    let tuning = core.demand.runtime_tuning().clone();
    for (k, &at) in points.iter().enumerate().take(40) {
        core.adopt_pending_cell_lots();
        let block = block_at(&core, at.0, at.1);
        let need = core
            .allocator
            .registry
            .get(HOUSE)
            .unwrap()
            .plot_need()
            .unwrap();
        let request = PlotRequest::for_rect(need.width, need.depth, k as u64);
        let Some(plot) = core
            .parcels
            .plot_for(block, &request, LandUse::ResidentialLow)
        else {
            continue;
        };
        let plot = (core.parcels)
            .plot_to_build(block, &plot, LandUse::ResidentialLow)
            .unwrap();
        let road_block = core.parcels.block(block).unwrap().clone();
        let t = Instant::now();
        let slot = core.allocator.resolve_parcel_slot(
            HOUSE,
            &plot,
            &road_block,
            &core.zoning,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            &catalog,
        );
        let resolve_ms = ms(t);
        let Ok(super::ParcelSlot {
            mut placement,
            key,
            record,
            saved,
        }) = slot
        else {
            continue;
        };
        // round PF1: what stands round the parcel before the building, for the split below
        let polygon = record.polygon.clone();
        let pb = (polygon.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
            [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
        });
        let open_before = core.parcels.open_blocks().zoned();
        let near = [pb[0] - 300_000, pb[1] - 300_000, pb[2] + 300_000, pb[3] + 300_000];
        let entries_before: Vec<(u64, Option<crate::simulation::parcels::book::free::FreeBlock>)> = (core.parcels.entries_meeting(near))
            .into_iter()
            .map(|k| (k, core.parcels.free_block(k).cloned()))
            .collect();
        // round PF5 (rule PF1-b): whether the parcel is covered, and the book's window counters
        // (cells, shapes, overlays) moved by its placement and its release
        let covered = core.parcels.store().built_covered(core.parcels.lines(), &polygon);
        let window = |c: crate::simulation::parcels::blocks::ZonedCounters| {
            [c.window_cells, c.shapes, c.overlays]
        };
        let before = window(core.parcels.zoned_counters());
        let t = Instant::now();
        let id = core.parcels.add_built_site(record, saved);
        book_add.push(ms(t));
        let placed = window(core.parcels.zoned_counters());
        pf1.split(&core.parcels, &polygon, pb, &open_before, &entries_before);
        let t = Instant::now();
        placement.parcel_id = LandId::built(id);
        let index =
            (core.allocator).place_building_instance(placement, Some(key), &catalog, &tuning);
        let handle = core.allocator.building_handles.handle(index);
        core.allocator.parcel_buildings.insert(id, handle);
        alloc_place.push(resolve_ms + ms(t));
        core.publish_pending_building_site_changes();
        core.adopt_pending_cell_lots();
        // the book's release timed alone, as the adoption after a removal makes it; the
        // removal's own release then finds the parcel gone
        let t = Instant::now();
        assert!(core.parcels.release_built_of_building(id).is_some());
        book_release.push(ms(t));
        let released = window(core.parcels.zoned_counters());
        let moved = |a: [u64; 3], b: [u64; 3]| [0, 1, 2].map(|i| b[i] - a[i]);
        pf5.push((covered, moved(before, placed), moved(placed, released)));
        let t = Instant::now();
        assert!(core.bulldoze_building(index));
        core.adopt_pending_cell_lots();
        alloc_remove.push(ms(t));
    }
    let stats = |name: &str, v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        eprintln!(
            "RECORD {name}: n={} median {:.3} ms worst {:.3} ms",
            v.len(),
            v.get(v.len() / 2).copied().unwrap_or(0.0),
            v.last().copied().unwrap_or(0.0)
        );
    };
    stats("book: built parcel added, block cut", &mut book_add);
    stats(
        "allocator: slot resolved and building placed",
        &mut alloc_place,
    );
    stats(
        "allocator: bulldoze and the adoption after it",
        &mut alloc_remove,
    );
    stats("book: built parcel released, blocks cut", &mut book_release);
    pf1.report();
    // round PF5: the window counters (cells, shapes, overlays) the covered and the uncovered
    // placements and releases moved, summed
    let sum = |covered: bool, k: usize| {
        (pf5.iter().filter(|e| e.0 == covered)).fold([0u64; 3], |s, e| {
            let m = if k == 0 { e.1 } else { e.2 };
            [s[0] + m[0], s[1] + m[1], s[2] + m[2]]
        })
    };
    let covered = pf5.iter().filter(|e| e.0).count();
    eprintln!(
        "RECORD PF5 covered: {covered} of {} placements covered; the window counters (cells, shapes, overlays) moved by the covered placements {:?} and releases {:?}, by the uncovered placements {:?} and releases {:?}",
        pf5.len(),
        sum(true, 0),
        sum(true, 1),
        sum(false, 0),
        sum(false, 1)
    );
    // the tap on a cell-lot building far from paint: removed, then put back by undo (a cell
    // building's placement by its other path), each adoption timed with the land counters; the
    // city on parcels holds no cell lot, so the line goes with the cells (round p12-P1-4)
    let Some(centre) = (0..core.allocator.buildings.len())
        .filter(|&i| core.allocator.buildings[i].parcel_id.zoning().is_some())
        .min_by(|&a, &b| {
            let d = |i: usize| {
                let b = &core.allocator.buildings[i];
                b.center_x.hypot(b.center_y)
            };
            d(a).total_cmp(&d(b))
        })
    else {
        eprintln!("RECORD tap on a cell-lot removal: no cell-lot building in the city");
        return;
    };
    core.adopt_pending_cell_lots();
    let before = core.parcels.land_counters();
    assert!(core.bulldoze_building(centre));
    let removed = core.parcels.land_counters();
    let t = Instant::now();
    core.adopt_pending_cell_lots();
    let removal_ms = ms(t);
    assert!(core.undo_action_internal());
    let t = Instant::now();
    core.adopt_pending_cell_lots();
    let placement_ms = ms(t);
    let after = core.parcels.land_counters();
    eprintln!(
        "RECORD tap on a cell-lot removal (told within it {}) then {:.4} ms, its undo {:.4} ms: told {} changed {} blocks cut {}",
        removed.taken_told - before.taken_told,
        removal_ms,
        placement_ms,
        after.taken_told - before.taken_told,
        after.taken_changed - before.taken_changed,
        after.blocks_cut - before.blocks_cut
    );
}

// ---------------------------------------------------------------------------------------------
// The tap tells what an edit touches (round G1c, finding 3).

// Places `asset` on a zoning lot made at `(x, z)`, as today's growth places it.
fn spawn_on_lot(core: &mut SimCore, asset: &str, x: f32, z: f32) -> Result<usize, String> {
    use crate::simulation::economy::demand::DemandSpawnAction;
    use crate::simulation::zoning::{ZoneDensity, ZoneType};
    let profile = (core.zoning.profiles)
        .runtime_id_for_zone_density(ZoneType::Residential, ZoneDensity::Low)
        .unwrap();
    let lot = (core.zoning)
        .place_or_rezone_default_parcel_at(x, z, profile, &core.region_graph)
        .map_err(|e| format!("{e:?}"))?;
    let placed = core.allocator.execute_demand_spawn_action(
        &DemandSpawnAction {
            parcel_id: lot.into(),
            asset_id: asset.into(),
        },
        &mut core.zoning,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.heightmap,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    core.publish_pending_building_site_changes();
    placed.map_err(|e| format!("{e:?}"))
}

// A square of `side` metres north of `back` (its south-west corner at `x`): a field polygon.
fn square(x: f32, back: f32, side: f32) -> Vec<godot::prelude::Vector2> {
    use godot::prelude::Vector2;
    let origin = Vector2::new(x, back + 1.0);
    vec![
        origin,
        origin + Vector2::new(side, 0.0),
        origin + Vector2::new(side, side),
        origin + Vector2::new(0.0, side),
    ]
}

// The farthest a building's lot reaches north.
fn back_of(core: &SimCore, index: usize) -> f32 {
    (core.allocator.building_sites[index]
        .lot_footprint_world
        .iter())
    .map(|point| point.y)
    .fold(f32::NEG_INFINITY, f32::max)
}

// A flat world, one street along x of `length` metres, an explicit farm north of its middle with
// a field of 4 ha behind it, and houses on zoning lots every 25 m along its south side; nothing
// painted. The core, the farm and the houses, adopted.
fn tap_town(length: f32) -> (SimCore, usize, Vec<usize>) {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world};
    use godot::prelude::Vector2;
    let mut core = blank_world(|_| {});
    install_stock(&mut core);
    let half = length * 0.5;
    add_street(
        &mut core,
        &[Vector2::new(-half, 0.0), Vector2::new(half, 0.0)],
    )
    .expect("the street");
    core.adopt_pending_cell_lots();
    let farm = "kuopio-test:building.agricultural.grain_farm_1";
    let farm = (core.place_industry_building_internal(farm, 0.0, 8.0))
        .unwrap_or_else(|e| panic!("{farm}: {e:?}"));
    let back = back_of(&core, farm);
    (core.commit_field_polygon_internal(farm, square(-100.0, back, 200.0))).expect("a field");
    let mut houses = Vec::new();
    let mut x = -half + 15.0;
    while x <= half - 15.0 {
        houses.push(spawn_on_lot(&mut core, HOUSE_LEFT, x, -15.0).expect("a house on a lot"));
        x += 25.0;
    }
    core.adopt_pending_cell_lots();
    (core, farm, houses)
}

// What the book was told since `before`: owners told, of them changed, blocks cut.
fn told_since(
    core: &SimCore,
    before: crate::simulation::parcels::book::LandCounters,
) -> (u64, u64, u64) {
    let now = core.parcels.land_counters();
    (
        now.taken_told - before.taken_told,
        now.taken_changed - before.taken_changed,
        now.blocks_cut - before.blocks_cut,
    )
}

// Bar G1c-3: a house's demolition, its undo and a field written far from any paint tell the
// book only the buildings they touch, the same counts in a town twice as long (twice the
// houses); after a load every building is told once.
#[test]
fn the_tap_tells_what_an_edit_touches_in_a_town_of_any_size() {
    let mut counts = Vec::new();
    for length in [200.0, 400.0] {
        let (mut core, farm, houses) = tap_town(length);
        let house = houses[houses.len() / 2];
        let mut row = vec![core.allocator.buildings.len() as u64];
        let before = core.parcels.land_counters();
        assert!(core.bulldoze_building(house));
        core.adopt_pending_cell_lots();
        let removal = told_since(&core, before);
        let before = core.parcels.land_counters();
        assert!(core.undo_action_internal());
        core.adopt_pending_cell_lots();
        let undo = told_since(&core, before);
        let before = core.parcels.land_counters();
        let back = back_of(&core, farm);
        (core.commit_field_polygon_internal(farm, square(-110.0, back, 210.0)))
            .expect("the field written again");
        core.adopt_pending_cell_lots();
        let field = told_since(&core, before);
        eprintln!(
            "RECORD tap, street {length} m, {} buildings: removal {removal:?}, undo {undo:?}, field {field:?} (told, changed, blocks cut)",
            row[0]
        );
        for (told, changed, cut) in [removal, undo, field] {
            assert_eq!(
                (told, changed, cut),
                (1, 1, 0),
                "one building told, nothing painted"
            );
        }
        // after a load every building is told once
        let path = std::env::temp_dir().join(format!(
            "metrum_parcel_tap_{}_{length}.sqlite",
            std::process::id()
        ));
        let path_text = path.to_str().expect("a path").to_owned();
        core.save_game_settled_at(&path_text, None, 0)
            .expect("saved");
        core.load_game_internal(&path_text).expect("loaded");
        let _ = std::fs::remove_file(&path);
        core.adopt_pending_cell_lots();
        let loaded = core.parcels.land_counters();
        assert_eq!(loaded.taken_told, core.allocator.buildings.len() as u64);
        row.extend([removal.0, undo.0, field.0, loaded.taken_told]);
        counts.push(row);
    }
    assert!(
        counts[1][0] > 2 * counts[0][0] - 2,
        "{counts:?}: twice the town"
    );
    assert_eq!(
        counts[0][1..4],
        counts[1][1..4],
        "the same counts in either town"
    );
}

// The book's land as it stands: the taken land by owner, the free parcels by painted block.
type BookLand = (Vec<(u64, Vec<Vec<Point>>)>, BTreeMap<u64, Vec<Vec<Point>>>);

// The book's taken land and free parcels as they stand.
fn book_land(core: &SimCore) -> BookLand {
    let taken = (core.parcels.built().taken_iter())
        .map(|(owner, land)| (owner, land.to_vec()))
        .collect();
    (taken, free_parcels(core))
}

// Asserts that telling every building again changes nothing of the book: what the tap told
// since the last telling of everything is what telling everything gives.
fn told_as_everything(core: &mut SimCore, name: &str) {
    core.adopt_pending_cell_lots();
    let told = book_land(core);
    let before = core.parcels.land_counters();
    core.allocator.land_reset = true;
    core.adopt_pending_cell_lots();
    let (all, changed, cut) = told_since(core, before);
    assert_eq!(
        all,
        core.allocator.buildings.len() as u64,
        "{name}: everything told"
    );
    assert_eq!(
        (changed, cut),
        (0, 0),
        "{name}: telling everything changed nothing"
    );
    assert_eq!(book_land(core), told, "{name}: the same book");
    check(core, name);
}

// Bar G1c-3: after every step of a mixed list of placements on parcels and lots, removals,
// undos and writes of a field and an extraction area beside painted land, the book is what
// telling every building gives.
#[test]
fn the_tapped_book_equals_telling_everything() {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world};
    use godot::prelude::Vector2;
    let mut core = blank_world(|_| {});
    install_stock(&mut core);
    for (a, b) in [
        ((-200.0, 0.0), (200.0, 0.0)),
        ((-200.0, -140.0), (200.0, -140.0)),
    ] {
        add_street(&mut core, &[Vector2::new(a.0, a.1), Vector2::new(b.0, b.1)]).expect("a street");
        core.adopt_pending_cell_lots();
    }
    told_as_everything(&mut core, "the streets");
    for x in [-150.0, 150.0] {
        fill(&mut core, LineValue::Land(LandUse::ResidentialLow), x, 30.0);
    }
    let farm = (core.place_industry_building_internal(
        "kuopio-test:building.agricultural.grain_farm_1",
        0.0,
        8.0,
    ))
    .expect("a farm");
    let back = back_of(&core, farm);
    (core.commit_field_polygon_internal(farm, square(-100.0, back, 200.0))).expect("a field");
    told_as_everything(&mut core, "a field");
    let mine = (core.place_industry_building_internal(
        "kuopio-test:building.industrial.coal_mine_1",
        0.0,
        -8.0,
    ))
    .expect("a mine");
    let front = (core.allocator.building_sites[mine]
        .lot_footprint_world
        .iter())
    .map(|point| point.y)
    .fold(f32::INFINITY, f32::min);
    assert!(core.paint_world_coal_deposit_internal(Vector2::new(0.0, -70.0), 60.0, 100.0));
    let area = vec![
        Vector2::new(-60.0, front - 1.0),
        Vector2::new(-60.0, -125.0),
        Vector2::new(60.0, -125.0),
        Vector2::new(60.0, front - 1.0),
    ];
    (core.commit_extractor_polygon_internal(mine, area)).expect("an extraction area");
    told_as_everything(&mut core, "an extraction area");
    let mut parcel_houses = Vec::new();
    for (k, x) in [-150.0, 150.0].into_iter().enumerate() {
        parcel_houses
            .push(place_at(&mut core, HOUSE, (x, 30.0), k as u64).expect("a parcel house"));
        told_as_everything(&mut core, "a parcel house");
    }
    let lot_house = spawn_on_lot(&mut core, HOUSE_LEFT, -150.0, -20.0).expect("a lot house");
    told_as_everything(&mut core, "a lot house");
    // by handle: the field written again may take a parcel house (round P13c: the house stands
    // centred in its parcel's room, the west one inside the field's square), which moves the
    // buildings after it
    let handle = |core: &SimCore, index: usize| core.allocator.building_handles.handle(index);
    let parcel_houses: Vec<_> = parcel_houses.iter().map(|&i| handle(&core, i)).collect();
    let (lot_house, farm, mine) = (
        handle(&core, lot_house),
        handle(&core, farm),
        handle(&core, mine),
    );
    let farm_index = core.allocator.building_handles.resolve(farm).unwrap();
    let back = back_of(&core, farm_index);
    (core.commit_field_polygon_internal(farm_index, square(-130.0, back, 220.0)))
        .expect("the field written again over the painted land");
    told_as_everything(&mut core, "the field written again");
    let parcel_house = (parcel_houses.iter())
        .find(|&&h| core.allocator.building_handles.resolve(h).is_some())
        .copied()
        .expect("a parcel house standing");
    for (name, handle) in [
        ("a parcel house", parcel_house),
        ("a lot house", lot_house),
        ("the farm", farm),
        ("the mine", mine),
    ] {
        let index = core.allocator.building_handles.resolve(handle).unwrap();
        assert!(core.bulldoze_building(index), "{name}");
        told_as_everything(&mut core, &format!("{name} removed"));
        assert!(core.undo_action_internal(), "{name}");
        told_as_everything(&mut core, &format!("{name} removed and undone"));
    }
    // an undo gives a building back under a new handle: the farm by its asset
    let farm = (core.allocator.buildings.iter())
        .position(|b| b.asset_id.ends_with("grain_farm_1"))
        .unwrap();
    assert!(core.bulldoze_building(farm));
    told_as_everything(&mut core, "the farm removed for good");
    let (taken, free) = book_land(&core);
    eprintln!(
        "RECORD the tapped book: {} buildings, {} owners of taken land, {} free parcels in {} painted blocks",
        core.allocator.buildings.len(),
        taken.len(),
        free.values().map(Vec::len).sum::<usize>(),
        free.len()
    );
}

// ---------------------------------------------------------------------------------------------
// Section 19.16's zoning lookups with parcel land (bar G1b-6).

// The building standing on the built parcel `id`.
fn on_built(core: &SimCore, id: u64) -> usize {
    (0..core.allocator.buildings.len())
        .find(|&i| core.allocator.buildings[i].parcel_id == LandId::built(id))
        .expect("the building on the built parcel")
}

#[test]
fn the_zoning_lookups_give_a_parcel_buildings_answer() {
    use crate::simulation::economy::demand::demand_building_action_key;
    let mut core = painted_town();
    let first = place_at(&mut core, HOUSE, (-100.0, -100.0), 0).unwrap();
    let second = place_at(&mut core, HOUSE_RIGHT, (-100.0, -100.0), 1).unwrap();
    core.adopt_pending_cell_lots();
    let id_of = |core: &SimCore, i: usize| match core.allocator.buildings[i].parcel_id.kind() {
        LandKind::Built(id) => id,
        other => panic!("{other:?}"),
    };
    let (a, b) = (id_of(&core, first), id_of(&core, second));
    // the compatibility check keeps a building on a parcel (19.16, item 3)
    for i in [first, second] {
        assert!(!(core.allocator).compatibility_expired(
            i,
            1,
            &core.zoning,
            &core.region_graph,
            Some(&core.parcels)
        ));
    }
    // a planned action finds its building by its land (item 7)
    let key = demand_building_action_key(&core.allocator.buildings[second]);
    assert_eq!(
        core.allocator
            .resolve_demand_building_action(&key, &core.zoning),
        Some(second)
    );
    // a proposed site's door on a built parcel is the building's own (item 1)
    let entrance = (core.allocator)
        .demand_site_entrance(
            LandId::built(b),
            HOUSE_RIGHT,
            &core.zoning,
            None,
            &core.region_graph,
            &core.transit_network.lane_system,
        )
        .expect("a door");
    let own = &core.allocator.entrances[second];
    assert_eq!(
        (entrance.edge_idx, entrance.side, entrance.door_pos),
        (own.edge_idx, own.side, own.door_pos)
    );
    // the derived transforms keep a parcel building's pose (item 5)
    let poses = |core: &SimCore| placed(core);
    let before = poses(&core);
    (core.allocator)
        .recompute_derived_transforms(&core.region_graph, &core.zoning)
        .expect("the transforms");
    assert_eq!(poses(&core), before);
    // removing the first moves the second into its place: no lot is remapped (item 4), and the
    // second is still found by its land
    assert!(core.bulldoze_building(first));
    core.adopt_pending_cell_lots();
    assert_eq!(on_built(&core, b), first);
    let key = demand_building_action_key(&core.allocator.buildings[first]);
    assert_eq!(
        core.allocator
            .resolve_demand_building_action(&key, &core.zoning),
        Some(first)
    );
    assert!(
        core.parcels.built().get(a).is_none(),
        "the first one's parcel released"
    );
    // a street splitting the road the second fronts: the attachment repair and the split's
    // migration leave it standing on its road (item 6)
    let road = core.allocator.buildings[first].edge_idx;
    let (x, z) = {
        let b = &core.allocator.buildings[first];
        (b.center_x, b.center_y)
    };
    crate::simulation::parcels::book::tests::commit(&mut core, (-50.0, -100.0), (50.0, -100.0));
    core.adopt_pending_cell_lots();
    let index = on_built(&core, b);
    let after = &core.allocator.buildings[index];
    assert_eq!((after.center_x, after.center_y), (x, z), "the pose stays");
    assert!(
        core.region_graph
            .get_edge(after.edge_idx)
            .is_some_and(|e| !e.deleted)
    );
    assert!(
        core.region_graph
            .takes_buildings(after.edge_idx, after.side)
    );
    eprintln!("RECORD split: road {road} -> {}", after.edge_idx);
    check(&mut core, "a street split the road");
}

// Undo of a demolition puts the building back on its built parcel, under its id, with its
// record and placing rectangle, and the book as it was before the demolition (19.16, item 16).
#[test]
fn undo_restores_a_parcel_building_and_its_built_parcel() {
    let mut core = painted_town();
    let index = place_at(&mut core, HOUSE_LEFT, (-100.0, -100.0), 0).unwrap();
    let other = place_at(&mut core, HOUSE, (-100.0, -100.0), 1).unwrap();
    core.adopt_pending_cell_lots();
    let book = |core: &SimCore| {
        let built: Vec<_> = (core.parcels.built().iter())
            .map(|(id, r)| (id, r.clone(), core.parcels.built().site(id).copied()))
            .collect();
        (built, free_parcels(core))
    };
    let before = (book(&core), placed(&core));
    assert!(other > index);
    assert!(core.bulldoze_building(index));
    core.adopt_pending_cell_lots();
    assert!(core.undo_action_internal());
    core.adopt_pending_cell_lots();
    check(&mut core, "the demolition undone");
    assert_eq!((book(&core), placed(&core)), before);
    let LandKind::Built(id) = core.allocator.buildings[index].parcel_id.kind() else {
        panic!("a built parcel");
    };
    assert_eq!(on_built(&core, id), index);
    // and it is removed again as any parcel building
    assert!(core.bulldoze_building(index));
    core.adopt_pending_cell_lots();
    check(&mut core, "removed again");
    assert!(core.parcels.built().get(id).is_none());
}

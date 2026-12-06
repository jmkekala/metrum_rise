// SPDX-License-Identifier: GPL-3.0-or-later

//! A building keeps exactly its asset's plot (`ZONE-21`): an asset placed on a larger lot stands
//! on its plot, flush to the end with no free paint beside it, the lot trimmed to the plot; the
//! freed front cells take new lots at the next lot service. Saves, demolition undo, level
//! changes, yards and the growth's determinism on trimmed lots.

use super::corner_lots::with_houses;
use super::*;
use crate::simulation::economy::demand::DemandSpawnAction;
use crate::simulation::zoning::cells::{CellLot, CellSelectionShape};
use crate::simulation::buildings::allocator::LandId;

// A `width` x `depth` residential house of `level`, local -z its front, its door on the front
// lot line; with a hedge round its yard when `hedge`.
pub(super) fn plot_house(width: u8, depth: u8, level: u8, hedge: bool) -> String {
    let hedge = if hedge {
        "\n[building.yard_hedge]\nhedge = \"medium\"\n"
    } else {
        ""
    };
    format!(
        r#"
asset_id = "building.residential.plot_house_{width}x{depth}_{level}"
display_name = "Plot House"

[building]
placement_mode = "zoned_private"
zone_type = "residential"
density = "low"
lot_width_cells = {width}
lot_depth_cells = {depth}
frontage_forward = [0, 0, -1]
level = {level}
household_capacity = 1
flat_size_m2 = 100.0
{hedge}
[[mesh_parts]]
name = "walls"
position = [0, 0, 0]
rotation_degrees = [0, 0, 0]
scale = 1

[[mesh_parts.lods]]
file = "building-type-b.glb"
distance_min_m = 0

[[anchors]]
type = "entrance"
name = "main"
position = [0, 0, {door}]
forward = [0, 0, -1]
"#,
        door = -5.0 * f32::from(depth),
    )
}

pub(super) fn house_id(width: u8, depth: u8, level: u8) -> String {
    format!("fixture:building.residential.plot_house_{width}x{depth}_{level}")
}

// Walls of 6 m by 6 m, inside a one-cell plot.
const SMALL_WALLS: [[f32; 3]; 2] = [[-3.0, 0.0, -3.0], [3.0, 6.0, 3.0]];

// The street along x from -150 to 150 with `houses` registered, its south side painted three rows
// deep from x -60 to 60 and its lots cut: 3x3 lots where the 1x1, 2x2 and 3x3 houses are offered.
pub(super) fn painted_street(houses: &[String]) -> SimCore {
    let mut core = with_houses(houses, SMALL_WALLS);
    commit_ready(
        &mut core,
        vec![
            Vector3::new(-150.0, 0.0, 0.0),
            Vector3::new(150.0, 0.0, 0.0),
        ],
    );
    let corners = [DVec2::new(-60.0, -6.0), DVec2::new(60.0, -34.0)];
    let preview = core.preview_cell_selection_internal(CellSelectionShape::Marquee, &corners);
    assert!(core.apply_cell_selection_internal(&preview, 1));
    core.prepare_cell_lots_internal();
    core
}

pub(super) fn every_size() -> Vec<String> {
    vec![
        plot_house(1, 1, 1, false),
        plot_house(2, 2, 1, false),
        plot_house(3, 3, 1, false),
    ]
}

// The street's cell lots as (west x, east x, parcel id), west to east.
pub(super) fn street_lots(core: &SimCore) -> Vec<(i32, i32, u64)> {
    let mut lots: Vec<_> = core
        .zoning
        .parcels()
        .iter()
        .filter(|p| p.cell_lot().is_some())
        .map(|p| {
            (
                p.aabb_min().x.round() as i32,
                p.aabb_max().x.round() as i32,
                p.id().raw(),
            )
        })
        .collect();
    lots.sort_unstable();
    lots
}

// Two neighbouring 3x3 lots, west to east.
pub(super) fn two_3x3_lots(core: &SimCore) -> [(i32, i32, u64); 2] {
    let lots = street_lots(core);
    lots.windows(2)
        .find(|pair| pair[0].1 == pair[1].0 && pair.iter().all(|lot| lot.1 - lot.0 == 30))
        .map(|pair| [pair[0], pair[1]])
        .expect("two neighbouring 3x3 lots")
}

// Places `asset_id` on `parcel_id` as the demand pass does. No lot service runs (an entrance
// rebuild would run one first).
pub(super) fn place(core: &mut SimCore, parcel_id: u64, asset_id: String) -> usize {
    core.allocator
        .execute_demand_spawn_action(
            &DemandSpawnAction {
                parcel_id: LandId::from_raw(parcel_id),
                asset_id,
            },
            &mut core.zoning,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
            core.demand.runtime_tuning(),
        )
        .unwrap()
}

// Asserts that building `index` stands exactly on its lot, which it returns: the lot is the
// asset's plot and the building is centred on it, so it never stands across a cell line.
pub(super) fn assert_on_its_plot(core: &SimCore, index: usize) -> CellLot {
    let b = &core.allocator.buildings[index];
    let parcel = core.zoning.parcel_by_raw_id(b.parcel_id.raw()).unwrap();
    let lot = parcel.cell_lot().unwrap();
    assert_eq!(
        (usize::from(lot.width()), usize::from(lot.depth())),
        (b.width_cells as usize, b.depth_cells as usize),
        "{}",
        b.asset_id
    );
    assert!(
        (Vector2::new(b.center_x, b.center_y) - parcel.center()).length() < 1e-3,
        "{} centred on its plot",
        b.asset_id
    );
    assert_eq!(parcel.occupied_building(), Some(index));
    lot
}

// The owners of `lot`'s front cells now.
pub(super) fn front_owners(core: &SimCore, lot: CellLot) -> Vec<u64> {
    lot.frontage_cells()
        .map(|key| core.zoning.cells.lot(key).unwrap())
        .collect()
}

// The bar of the row (`3.png`): a 1x1 house on a 3x3 lot between two lots keeps one cell of it;
// the two freed front cells take one new 2x2 lot at the next lot service, flush beside it.
#[test]
fn a_one_cell_house_on_a_3x3_lot_keeps_one_cell_and_the_freed_front_cells_take_a_lot() {
    let mut core = painted_street(&every_size());
    let [(west, east, id), _] = two_3x3_lots(&core);
    let old = core
        .zoning
        .parcel_by_raw_id(id)
        .unwrap()
        .cell_lot()
        .unwrap();
    let lots_before = street_lots(&core).len();
    let house = place(&mut core, id, house_id(1, 1, 1));
    let plot = assert_on_its_plot(&core, house);
    assert_eq!(plot.cells().count(), 1);
    // The plot is one end cell of the old lot; the other two front cells are free paint.
    let owners = front_owners(&core, old);
    assert!(owners == [id, 0, 0] || owners == [0, 0, id], "{owners:?}");
    let x = core.allocator.buildings[house].center_x;
    assert!(
        (x - (west as f32 + 5.0)).abs() < 1e-3 || (x - (east as f32 - 5.0)).abs() < 1e-3,
        "the house stands in an end cell: {x} in {west}..{east}"
    );
    assert!(
        core.zoning.has_dirty_cell_lots(),
        "the freed cells await a lot service"
    );

    core.prepare_cell_lots_internal();
    let owners = front_owners(&core, old);
    let new = owners.iter().copied().find(|&owner| owner != id).unwrap();
    assert!(
        new != 0 && owners.iter().filter(|&&o| o == new).count() == 2,
        "{owners:?}"
    );
    let new_lot = core
        .zoning
        .parcel_by_raw_id(new)
        .unwrap()
        .cell_lot()
        .unwrap();
    assert_eq!((new_lot.width(), new_lot.depth()), (2, 2));
    assert_eq!(street_lots(&core).len(), lots_before + 1);
    // The cells behind the house, reached by no road, stay free paint.
    let behind = old
        .cells()
        .filter(|&key| core.zoning.cells.lot(key) == Some(0))
        .count();
    assert_eq!(
        behind,
        2 + 2,
        "two behind the house, two behind the new lot"
    );
}

// Free paint beside one end of a lot alone puts the plot flush to its other end, so the freed
// cells of two neighbouring trims form one run between the two houses.
#[test]
fn a_plot_stands_flush_away_from_free_paint() {
    let mut core = painted_street(&every_size());
    let pair = two_3x3_lots(&core);
    // A plot stands at its lot's low lattice end when neither neighbour is free paint: the first
    // house goes where that frees cells toward the other lot of the pair.
    let lot = core
        .zoning
        .parcel_by_raw_id(pair[0].2)
        .unwrap()
        .cell_lot()
        .unwrap();
    let centre_x = |key| corners(&core, key).iter().map(|c| c.x).sum::<f64>() / 4.0;
    let low_is_west = centre_x(lot.frontage_cells().next().unwrap())
        < centre_x(lot.frontage_cells().last().unwrap());
    let ((_, _, first_id), (west, east, second_id)) = if low_is_west {
        (pair[0], pair[1])
    } else {
        (pair[1], pair[0])
    };
    place(&mut core, first_id, house_id(1, 1, 1));
    let second = place(&mut core, second_id, house_id(1, 1, 1));
    assert_on_its_plot(&core, second);
    let far_end = if low_is_west { east - 5 } else { west + 5 };
    assert!(
        (core.allocator.buildings[second].center_x - far_end as f32).abs() < 1e-3,
        "flush to its far end from the free paint"
    );
    core.prepare_cell_lots_internal();
    // The four freed front cells between the two houses take new lots.
    let [a, b] =
        [first_id, second_id].map(|id| core.zoning.parcel_by_raw_id(id).unwrap().center().x);
    let (from, to) = (a.min(b), a.max(b));
    for x in [from + 10.0, from + 20.0, to - 20.0, to - 10.0] {
        let key = core
            .zoning
            .cells
            .pick(DVec2::new(f64::from(x), -10.0))
            .unwrap();
        let owner = core.zoning.cells.lot(key).unwrap();
        assert!(
            owner != 0 && owner != first_id && owner != second_id,
            "{x}: {owner}"
        );
    }
}

// The trimmed lot is saved and loaded as it is, the pending lot service with it: the loaded city
// cuts the freed cells as the continuous one does. A bulldozed house's undo puts it back on its
// plot; a level change to an asset of the same plot keeps the plot; one of another size is
// refused.
#[test]
fn a_trimmed_lot_saves_loads_undoes_and_changes_level_on_its_plot() {
    let mut houses = every_size();
    houses.push(plot_house(1, 1, 2, false));
    houses.push(plot_house(2, 2, 2, false));
    let mut core = painted_street(&houses);
    let [(_, _, id), _] = two_3x3_lots(&core);
    let house = place(&mut core, id, house_id(1, 1, 1));
    let plot = assert_on_its_plot(&core, house);
    let products = |core: &SimCore| {
        // By id: an undo restores a released lot at the store's end (`ZONE-22`).
        let mut parcels: Vec<_> = core
            .zoning
            .parcels()
            .iter()
            .map(|p| {
                (
                    p.id(),
                    p.cell_lot(),
                    p.corners().map(|c| [c.x.to_bits(), c.y.to_bits()]),
                )
            })
            .collect();
        parcels.sort_unstable_by_key(|parcel| parcel.0);
        let buildings: Vec<_> = core
            .allocator
            .buildings
            .iter()
            .map(|b| {
                (
                    b.parcel_id,
                    b.asset_id.clone(),
                    b.center_x.to_bits(),
                    b.center_y.to_bits(),
                )
            })
            .collect();
        (parcels, buildings, core.zoning.cells.saved_cells())
    };
    let save = temp_save_path("zone21_plots");
    core.save_game_settled_at(save.to_str().unwrap(), None, 0)
        .unwrap();
    let mut loaded = test_core();
    loaded.allocator.registry = core.allocator.registry.clone();
    let result = loaded.load_game_internal(save.to_str().unwrap());
    let _ = std::fs::remove_file(&save);
    result.unwrap();
    assert_eq!(products(&loaded), products(&core));
    core.prepare_cell_lots_internal();
    loaded.prepare_cell_lots_internal();
    assert_eq!(products(&loaded), products(&core));

    // Demolition releases the plot (`ZONE-22`) and the bulldoze's lot service cuts its cell again
    // (one cell between two lots: a 1x1 lot); the undo takes that lot away and puts the house
    // back on its plot.
    let before = products(&core);
    assert!(core.bulldoze_building(house));
    assert!(core.zoning.parcel_by_raw_id(id).is_none(), "the plot is released");
    let recut = front_owners(&core, plot)[0];
    assert!(recut != 0 && recut != id, "its cell is cut again");
    assert!(core.undo_action_internal());
    assert_eq!(products(&core), before);
    let house = core
        .allocator
        .buildings
        .iter()
        .position(|b| b.parcel_id == LandId::from_raw(id))
        .unwrap();
    assert_on_its_plot(&core, house);

    // A level change needs the same plot.
    let environment = BuildingSiteEnvironment {
        road_surface: &core.transit_network.roadbed,
        terrain: &core.heightmap,
        parcels: None,
    };
    let fits = |target: &str| {
        core.allocator.level_change_fits(
            house,
            target,
            core.demand.runtime_catalog(),
            core.config.zone_cell_m,
            &core.region_graph,
            environment,
        )
    };
    assert!(!fits(&house_id(2, 2, 2)));
    assert!(fits(&house_id(1, 1, 2)));
    let centre = (
        core.allocator.buildings[house].center_x,
        core.allocator.buildings[house].center_y,
    );
    core.allocator
        .apply_level_change_action(
            house,
            &house_id(1, 1, 2),
            core.demand.runtime_catalog(),
            core.config.zone_cell_m,
            &core.region_graph,
            environment,
        )
        .unwrap();
    assert_eq!(core.allocator.buildings[house].level, 2);
    assert_eq!(
        (
            core.allocator.buildings[house].center_x,
            core.allocator.buildings[house].center_y
        ),
        centre
    );
    assert_eq!(assert_on_its_plot(&core, house), plot);
}

// A hedged 2x2 house on a 3x3 lot lays its yard on its plot: every hedge module inside the
// trimmed lot, none on the freed cells.
#[test]
fn a_hedged_house_lays_its_yard_on_its_trimmed_plot() {
    let mut houses = every_size();
    houses.push(plot_house(2, 2, 1, true).replace("plot_house_2x2_1", "hedged_2x2"));
    let mut core = painted_street(&houses);
    let [(_, _, id), _] = two_3x3_lots(&core);
    let house = place(
        &mut core,
        id,
        "fixture:building.residential.hedged_2x2".to_owned(),
    );
    assert_on_its_plot(&core, house);
    crate::nodes::simulation_node::vegetation_api::publish_yards(&mut core);
    let parcel = core.zoning.parcel_by_raw_id(id).unwrap();
    let (min, max) = (parcel.aabb_min(), parcel.aabb_max());
    let modules: Vec<_> = core
        .vegetation_edits
        .yard_hedges()
        .flat_map(|(_, laid)| laid.iter().map(|(_, plant)| (plant.x, plant.z)))
        .collect();
    assert!(!modules.is_empty(), "the hedge is laid");
    for (x, z) in modules {
        assert!(
            (min.x - 0.5..=max.x + 0.5).contains(&x) && (min.y - 0.5..=max.y + 0.5).contains(&z),
            "module ({x}, {z}) outside the plot {min:?}..{max:?}"
        );
    }
}

// The street grown twice, a lot service between, under one and four workers and with the assets
// registered in either order: equal buildings, lots and cells.
#[test]
fn trimmed_growth_is_the_same_for_any_worker_count_and_asset_order() {
    let grow = |core: &mut SimCore| {
        let candidates = core.allocator.collect_demand_spawn_candidates_by_use(
            &core.zoning,
            &core.region_graph,
            core.demand.runtime_catalog(),
            &[],
            BuildingSiteEnvironment {
                road_surface: &core.transit_network.roadbed,
                terrain: &core.heightmap,
                parcels: None,
            },
        );
        for candidate in &candidates.residential {
            let _ = core.allocator.execute_demand_spawn_action(
                &candidate.action,
                &mut core.zoning,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
                core.demand.runtime_catalog(),
                core.demand.runtime_tuning(),
            );
        }
        core.prepare_cell_lots_internal();
    };
    let mut previous = None;
    for workers in [1, 4] {
        let mut houses = every_size();
        if workers == 4 {
            houses.reverse();
        }
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .unwrap();
        let products = pool.install(|| {
            let mut core = painted_street(&houses);
            grow(&mut core);
            grow(&mut core);
            let trimmed = core
                .allocator
                .buildings
                .iter()
                .filter(|b| b.width_cells < 3)
                .count();
            assert!(trimmed > 0, "some house smaller than its first lot");
            for index in 0..core.allocator.buildings.len() {
                assert_on_its_plot(&core, index);
            }
            let buildings: Vec<_> = core
                .allocator
                .buildings
                .iter()
                .map(|b| {
                    (
                        b.parcel_id,
                        b.asset_id.clone(),
                        b.center_x.to_bits(),
                        b.center_y.to_bits(),
                    )
                })
                .collect();
            (
                buildings,
                street_lots(&core),
                core.zoning.cells.saved_cells(),
            )
        });
        if let Some(previous) = &previous {
            assert_eq!(&products, previous, "{workers} workers");
        }
        previous = Some(products);
    }
}

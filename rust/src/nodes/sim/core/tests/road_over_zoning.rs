// SPDX-License-Identifier: GPL-3.0-or-later

//! Roads over zoned land (`ZONE-09`, rounds RZ1 and RZ2; the in-place edits, `ZONE-10`, in
//! `edits`): a road stroke takes the zoned land its
//! pieces newly cover, demolishing the buildings on the lots it crosses, removing those lots and
//! erasing the covered cells' paint; it releases the free paint of the region it regenerates,
//! which re-lays around the new road as unpainted land does, every cell over the old paint
//! inheriting it (`ZONE-14`, round RL1, in `relay`); a plotted
//! reservation (a placed building's lot, a field, an extraction area) refuses it and changes
//! nothing; a bridge's deck takes no land. Undo gives the road and the erased paint back and takes
//! the inherited paint away, not the buildings, and is refused whole while the paint's land is
//! taken.

use super::fields::farm_fixture;
use super::road_pockets::buildings::{
    grow as grow_on_parcels, grow_on_cells as grow, register_frozen_houses, register_houses,
};
use super::road_terrain_plan::commit_ready;
use super::*;
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::simulation::agriculture::PolygonFootprint;
use godot::prelude::Vector2;

// The side street the strokes draw: from the south into the street's middle, a T.
const SIDE: [Vector3; 2] = [Vector3::new(0.0, 0.0, -70.0), Vector3::new(0.0, 0.0, 0.0)];

// Commits one stroke through the player's path (`commit_road`, no preview) and returns its
// rejection reason, empty when the stroke was committed.
fn commit(core: &mut SimCore, points: &[Vector3]) -> String {
    commit_with_sidewalks(core, points, 1.5)
}

// `commit` with a sidewalk of `sidewalk_m` on both sides (`ROAD-135`).
fn commit_with_sidewalks(core: &mut SimCore, points: &[Vector3], sidewalk_m: f32) -> String {
    let widths = crate::simulation::network::graph::SidewalkWidths::new(sidewalk_m, sidewalk_m)
        .expect("a sidewalk width on the half-metre grid");
    core.precompute_road_mesh_data();
    core.commit_road(
        RoadCommitRequest {
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT
                .with_sidewalk_widths(widths),
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    )
    .rejection_reason
}

// [`street_with_houses`] with the frozen test pack's houses (`register_frozen_houses`): the
// Godot tests' fixtures, whose saves the game loads beside that pack (`TOOLS-57` TP2).
fn street_with_frozen_houses() -> (SimCore, Vec<usize>) {
    let (mut core, street) = street_registered(|_| {}, |core| {
        register_frozen_houses(core);
    });
    let houses = houses_along(&mut core, street);
    (core, houses)
}

// The street along +x from x -150 to 150 on the ground `shape` gives a fresh core, houses
// registered and undo records kept. Returns the core and the street.
fn street_on(shape: impl Fn(&mut SimCore)) -> (SimCore, usize) {
    street_registered(shape, register_houses)
}

// [`street_on`] with the houses `register` registers.
fn street_registered(
    shape: impl Fn(&mut SimCore),
    register: impl Fn(&mut SimCore),
) -> (SimCore, usize) {
    let mut core = test_core();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    register(&mut core);
    shape(&mut core);
    commit_ready(
        &mut core,
        vec![
            Vector3::new(-150.0, 0.0, 0.0),
            Vector3::new(150.0, 0.0, 0.0),
        ],
    );
    let street = (0..core.region_graph.edge_count())
        .find(|&edge| !core.region_graph.edge(edge).deleted)
        .expect("the street");
    (core, street)
}

// [`street_with_houses`] on parcels (`PARCEL-12` round p12-P1-7): the south side zoned from
// x -60 to 60 by one Street stroke and filled by growth (`grow_on_parcels`), each house on a
// built parcel, a family of two in each.
fn street_with_parcel_houses() -> (SimCore, Vec<usize>) {
    let (mut core, street) = street_on(|_| {});
    let houses = houses_grown(&mut core, street, grow_on_parcels);
    (core, houses)
}

// What a refused edit must leave as it was on parcels: `land_state`'s parts with the book in
// place of the cells and the old parcel store (round G1b's whole-building comparison: the
// buildings, agents, households, sites, entrances and the book's built parcels, taken land and
// free parcels), the built parcels' records, the graph's edges and the undo history.
fn parcel_land_state(core: &mut SimCore) -> Vec<String> {
    use crate::simulation::buildings::allocator::parcel_slot_tests::left_behind;
    let whole = format!("{:?}", left_behind(core));
    let built: Vec<_> = (core.parcels.built().iter())
        .map(|(id, record)| (id, record.clone()))
        .collect();
    vec![
        whole,
        format!("{built:?}"),
        format!(
            "edges {} undo {}",
            core.region_graph.edge_count(),
            core.undo_stack.len()
        ),
    ]
}

// Houses grown on the south curb of `street` from x -60 to 60, a family of two in each.
fn houses_along(core: &mut SimCore, street: usize) -> Vec<usize> {
    houses_grown(core, street, grow)
}

// [`houses_along`] grown by `grow` (the cells' or the parcels').
fn houses_grown(
    core: &mut SimCore,
    street: usize,
    grow: fn(&mut SimCore, usize, f32, [f32; 2]) -> Vec<usize>,
) -> Vec<usize> {
    let houses = grow(core, street, -1.0, [-60.0, 60.0]);
    assert!(houses.len() >= 4, "houses along the street: {houses:?}");
    for &house in &houses {
        move_in(core, house);
    }
    houses
}

// A family of two moves into `home`.
fn move_in(core: &mut SimCore, home: usize) {
    use crate::simulation::economy::agents::{
        household_age_composition, household_member_age_group,
    };
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = crate::simulation::economy::definitions::load_runtime_economy_tuning().unwrap();
    let composition = household_age_composition(home, core.households.households.len(), 2);
    let household =
        core.households
            .admit_immigrant_household(&catalog, &tuning, home, 2, composition);
    core.allocator.claim_vacancy(home);
    let building = &core.allocator.buildings[home];
    let (x, z) = (building.center_x, building.center_y);
    for member in 0..2 {
        let age = household_member_age_group(home, household, member, 2);
        let agent = core
            .agents
            .spawn_housed_agent_with_age_group(home, x, z, age);
        core.agents.assign_household_id(agent, household);
    }
}

// [`assert_references_consistent`] on parcels (`PARCEL-12` round p12-P1-7): every building on a
// built parcel has its record in the book, the book equals cuts from nothing on the live roads,
// and every household and agent names a standing house or none.
fn assert_references_consistent_on_parcels(core: &mut SimCore, what: &str) {
    use crate::simulation::buildings::allocator::LandKind;
    core.adopt_pending_cell_lots();
    for (index, building) in core.allocator.buildings.iter().enumerate() {
        if let LandKind::Built(id) = building.parcel_id.kind() {
            assert!(
                core.parcels.built().get(id).is_some(),
                "{what}: building {index} on its built parcel {id}"
            );
        }
    }
    crate::simulation::parcels::book::tests::check(core, what);
    assert_homes_consistent(core);
}

// Every household and agent names a standing house or none.
fn assert_homes_consistent(core: &SimCore) {
    let buildings = &core.allocator.buildings;
    let homes = &core.agents.agents.home_building;
    for (agent, &home) in homes.iter().enumerate() {
        assert!(
            home == usize::MAX || home < buildings.len(),
            "agent {agent}"
        );
        let household = core.agents.agents.household_id[agent];
        assert_eq!(
            core.households.households[household].home_building_id, home,
            "agent {agent} lives where its household does"
        );
    }
}

// Decision D5: while a plotted reservation (here a field) holds land an erased cell would take
// back, the road's undo is refused whole and changes nothing; once the land is free, it runs.
// On parcels (`PARCEL-12` round p12-P1-7): the land the undo gives back is a taken house's
// built parcel; the field lies on its lot.
#[test]
fn undo_is_refused_while_a_field_holds_restored_land() {
    use crate::simulation::buildings::allocator::LandKind;
    let (mut core, houses) = street_with_parcel_houses();
    let lots: Vec<(u64, [Vector2; 4])> = (houses.iter())
        .map(|&house| {
            let LandKind::Built(id) = core.allocator.buildings[house].parcel_id.kind() else {
                panic!("house {house} stands on a built parcel");
            };
            (id, core.allocator.building_sites[house].lot_footprint_world)
        })
        .collect();
    let undo_depth = core.undo_stack.len();
    assert_eq!(commit(&mut core, &SIDE), "");
    core.adopt_pending_cell_lots();
    let field = (lots.iter())
        .find(|(id, _)| core.parcels.built().get(*id).is_none())
        .map(|&(_, lot)| lot)
        .expect("the stroke took a house");
    let owner = core.allocator.buildings.len();
    core.allocator.field_clearance_mut().set(owner, &field);
    let state = parcel_land_state(&mut core);
    assert!(!core.undo_action_internal(), "the undo is refused");
    assert_eq!(parcel_land_state(&mut core), state, "a refused undo changes nothing");
    assert_eq!(core.undo_stack.len(), undo_depth + 1, "the record stays");
    core.allocator.field_clearance_mut().set(owner, &[]);
    assert!(core.undo_action_internal());
}

// Rule 2 (decision D4): a stroke over a placed building's lot is refused before anything is
// written: the graph, parcels, buildings, agents, cells and undo history stay as they were.
#[test]
fn a_road_over_a_plotted_building_is_refused_and_changes_nothing() {
    let (mut core, farm, _) = farm_fixture();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    // the fixture's road reaches the book at a publication
    core.adopt_pending_cell_lots();
    core.finalize_network_render_products();
    let state = parcel_land_state(&mut core);
    let lot = core.allocator.building_sites[farm].lot_footprint_world;
    let x = (lot[0].x + lot[2].x) * 0.5;
    let stroke = [Vector3::new(x, 0.0, 80.0), Vector3::new(x, 0.0, 0.0)];
    assert_eq!(commit(&mut core, &stroke), "plotted_building_overlap");
    assert!(!core.transit_network.road_edit_is_staged());
    assert_eq!(parcel_land_state(&mut core), state);
    assert!(core.transit_network.roadbed.failed_nodes().is_empty());
}

// Rule 2: a stroke over a mine's extraction area is refused and changes nothing.
#[test]
fn an_extraction_area_refuses_the_road() {
    let (mut core, farm, _) = farm_fixture();
    core.benchmark_mode = false;
    core.treasury.balance = 1.0e9;
    let area = [
        Vector2::new(140.0, 30.0),
        Vector2::new(180.0, 30.0),
        Vector2::new(180.0, 70.0),
        Vector2::new(140.0, 70.0),
    ];
    core.allocator.extraction_clearance_mut().set(farm, &area);
    // the fixture's road reaches the book at a publication
    core.adopt_pending_cell_lots();
    core.finalize_network_render_products();
    let state = parcel_land_state(&mut core);
    let stroke = [
        Vector3::new(160.0, 0.0, 90.0),
        Vector3::new(160.0, 0.0, 0.0),
    ];
    assert_eq!(commit(&mut core, &stroke), "extraction_area_overlap");
    assert_eq!(parcel_land_state(&mut core), state);
    core.allocator.extraction_clearance_mut().clear();
    assert_eq!(
        commit(&mut core, &stroke),
        "",
        "the same stroke beside no area"
    );
}

// Decision D8: the one-shot stroke checks (`ROAD-102`) find a placed building's lot and an
// extraction area in the stroke's corridor; a stroke beside them finds neither.
#[test]
fn the_one_shot_corridor_check_finds_plotted_land() {
    use crate::nodes::sim::core::RoadCorridorClearance;
    use crate::simulation::network::graph::RoadParking;
    use crate::simulation::network::road_types::RoadAttributes;
    let (mut core, farm, _) = farm_fixture();
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let clearance = |core: &SimCore, x: f32| {
        RoadCorridorClearance::evaluate(
            core,
            &[Vector3::new(x, 0.0, 90.0), Vector3::new(x, 0.0, 0.0)],
            (1, 1),
            (None, RoadParking::NONE, RoadAttributes::DEFAULT),
            None,
        )
    };
    let lot = core.allocator.building_sites[farm].lot_footprint_world;
    let x = (lot[0].x + lot[2].x) * 0.5;
    assert!(clearance(&core, x).plotted_overlap);
    assert!(!clearance(&core, x + 160.0).plotted_overlap);
    assert!(!clearance(&core, x + 160.0).extraction_overlap);
    let area = [
        Vector2::new(x + 140.0, 30.0),
        Vector2::new(x + 180.0, 30.0),
        Vector2::new(x + 180.0, 70.0),
        Vector2::new(x + 140.0, 70.0),
    ];
    core.allocator.extraction_clearance_mut().set(farm, &area);
    assert!(clearance(&core, x + 160.0).extraction_overlap);
}

// A free bridge 6 m over the flat ground, north to south across the houses' lots at `x`.
fn bridge_at(x: f32) -> [Vector3; 2] {
    [Vector3::new(x, 6.0, -70.0), Vector3::new(x, 6.0, -12.0)]
}

// Decision D2: a bridge's deck over a farm field is no field overlap.
#[test]
fn a_bridge_deck_over_a_field_is_no_field_overlap() {
    let (mut core, _) = street_with_parcel_houses();
    let owner = core.allocator.buildings.len();
    let field = [
        Vector2::new(80.0, -60.0),
        Vector2::new(120.0, -60.0),
        Vector2::new(120.0, -20.0),
        Vector2::new(80.0, -20.0),
    ];
    core.allocator.field_clearance_mut().set(owner, &field);
    assert_eq!(commit(&mut core, &bridge_at(100.0)), "");
}

mod batch;
mod corner_lots;
mod corners;
mod edits;
mod placements;
mod preview;

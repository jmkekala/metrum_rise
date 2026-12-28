// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `road_over_zoning` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::tests::test_core;
use crate::nodes::sim::core::tests::road_pockets::buildings_fixtures::{
    grow as grow_on_parcels, register_houses,
};
use crate::nodes::sim::core::tests::road_terrain_plan_fixtures::commit_ready;
use crate::simulation::economy::definitions::load_runtime_economy_catalog;
use godot::prelude::Vector3;

// The street along +x from x -150 to 150 on the ground `shape` gives a fresh core, houses
// registered and undo records kept. Returns the core and the street.
pub(super) fn street_on(shape: impl Fn(&mut SimCore)) -> (SimCore, usize) {
    street_registered(shape, register_houses)
}

// [`street_on`] with the houses `register` registers.
pub(super) fn street_registered(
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
pub(super) fn street_with_parcel_houses() -> (SimCore, Vec<usize>) {
    let (mut core, street) = street_on(|_| {});
    let houses = houses_grown(&mut core, street, grow_on_parcels);
    (core, houses)
}

// What a refused edit must leave as it was on parcels: `land_state`'s parts with the book in
// place of the cells and the old parcel store (round G1b's whole-building comparison: the
// buildings, agents, households, sites, entrances and the book's built parcels, taken land and
// free parcels), the built parcels' records, the graph's edges and the undo history.
pub(super) fn parcel_land_state(core: &mut SimCore) -> Vec<String> {
    use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::left_behind;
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

// Houses grown by `grow` on the south curb of `street` from x -60 to 60, a family of two in each.
pub(super) fn houses_grown(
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
pub(super) fn move_in(core: &mut SimCore, home: usize) {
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
pub(super) fn assert_references_consistent_on_parcels(core: &mut SimCore, what: &str) {
    use crate::simulation::buildings::allocator::LandKind;
    core.adopt_book_and_seal_take();
    for (index, building) in core.allocator.buildings.iter().enumerate() {
        if let LandKind::Built(id) = building.parcel_id.kind() {
            assert!(
                core.parcels.built().get(id).is_some(),
                "{what}: building {index} on its built parcel {id}"
            );
        }
    }
    crate::simulation::parcels::book::fixtures::check(core, what);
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

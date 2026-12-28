// SPDX-License-Identifier: GPL-3.0-or-later

//! Batch commits (`ROAD-112` round F, plan 11 F): a batch of strokes leaves the graph, roadbed,
//! cells and parcels bitwise as the same strokes committed one by one; one undo takes the whole
//! batch back; a refused stroke anywhere changes nothing and demolishes nothing; the undo
//! history's cap counts groups; undo refunds what an edit charged (decision U5).

use super::*;
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::road_types::RoadAttributes;

// Test 4: the cap of 30 counts groups: a batch's records leave the history together.
#[test]
fn the_undo_cap_counts_groups() {
    let mut core = test_core();
    core.benchmark_mode = false;
    let group = core.next_undo_group();
    core.undo_batch_group = Some(group);
    for _ in 0..5 {
        core.push_network_undo_for_polyline(&[], 0.0);
    }
    core.undo_batch_group = None;
    for _ in 0..29 {
        core.push_network_undo_for_polyline(&[], 0.0);
    }
    assert_eq!(
        core.undo_stack.len(),
        34,
        "30 groups, the batch's five records among them"
    );
    core.push_network_undo_for_polyline(&[], 0.0);
    assert_eq!(core.undo_stack.len(), 30, "the batch left whole");
    assert!(core.undo_stack.iter().all(|record| record.group != group));
}

// Test 5 (U5): another edit that charges, a widening, is refunded by its undo.
#[test]
fn undo_refunds_a_widening() {
    let (mut core, street) = street_on(|_| {});
    let balance = core.treasury.balance;
    let lifetime = core.treasury.lifetime_build_cost;
    let attributes = RoadAttributes::of_edge(core.region_graph.edge(street));
    assert!(core.set_edge_cross_section_internal(
        street as i32,
        2,
        2,
        None,
        RoadParking::NONE,
        attributes
    ));
    let charged = core.undo_stack.back().map_or(0.0, |record| record.charged);
    assert!(charged > 0.0, "the widening is charged");
    assert!((balance - core.treasury.balance - charged).abs() <= 1e-6);
    assert!(core.undo_action_internal());
    assert!((core.treasury.balance - balance).abs() <= 1e-6);
    assert!((core.treasury.lifetime_build_cost - lifetime).abs() <= 1e-6);
}

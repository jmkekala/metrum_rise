// SPDX-License-Identifier: GPL-3.0-or-later

//! Watertight published road-surface checks shared by the road-family regressions.

use super::SimCore;
use super::road_edit_order_fixtures::committed;
use super::road_reference_probe_fixtures::reference_fixtures;
use super::road_mesh_seams_fixtures::open_road_edges_where;

fn open_road_edges(core: &mut SimCore) -> Vec<String> {
    open_road_edges_where(core, |_, _, _| false)
}

#[test]
fn reference_junction_road_chunks_are_watertight() {
    let mut failures = Vec::new();
    for sloped in [false, true] {
        for (name, strokes, order) in reference_fixtures() {
            let mut core = committed(&strokes, &order, sloped);
            let problems = open_road_edges(&mut core);
            if !problems.is_empty() {
                failures.push(format!(
                    "{name}/{sloped}: {} problems\n  {}",
                    problems.len(),
                    problems[..problems.len().min(12)].join("\n  ")
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

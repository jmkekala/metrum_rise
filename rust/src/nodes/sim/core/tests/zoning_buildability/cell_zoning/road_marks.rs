// SPDX-License-Identifier: GPL-3.0-or-later

//! A road commit marks the cell lots of the roads whose geometry or curb frames changed
//! (`ROAD-68-G` part 3); edits that leave their regions to the `cell lots` queue mark every road
//! the curb-frame refresh touched (part 4). Every road edit invalidates generated cells over its
//! roads' candidate rows, without the lot regions' parcel frontage reach (part 4). Every kind of
//! edit must leave the zoning products bit for bit as marking that whole ring with the wider
//! invalidation did, and its generated cells as a load generates them (`ZONE-29`).

use super::*;
use crate::nodes::sim::core::populated_city::{CityLand, row_z_for, zoned_city_on};
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::zoning::ZoneType;
use crate::simulation::zoning::profiles::ZoneDensity;
use std::time::Instant;

// The zoned street grid: row streets bounding the district bands between cross streets at
// x = -H, 0 and H, the middle row continuing west to the border as the trunk, every lot built.
const CITY_SIDE_M: f32 = 800.0;
const H: f32 = CITY_SIDE_M * 0.5;

// The z of row street `row` of the grid (`TOOLS-57` TP3: banded rows, not every 50 m).
fn row(row: usize) -> f32 {
    row_z_for(CITY_SIDE_M, CityLand::Cells)[row]
}

// The z of the trunk, the grid's middle row.
fn trunk_z() -> f32 {
    let rows = row_z_for(CITY_SIDE_M, CityLand::Cells);
    rows[rows.len() / 2]
}

// Digests of what the marks decide, with every chunk's cells generated first so that a cached
// chunk a narrower mark left valid is compared with the one a wider mark regenerated: paint and
// lot claims, the generated cells, parcels in store order, the queued lot regions, the curb
// frames and every building's attachment.
fn products(core: &mut SimCore) -> [u64; 6] {
    core.generate_every_cell_chunk();
    let hash = |value: &dyn std::fmt::Debug| crate::debug::work::debug_hash(value);
    let (claims, generated) = core.zoning.cells.digests();
    let attachments: Vec<_> = core
        .allocator
        .buildings
        .iter()
        .map(|b| (b.parcel_id, b.edge_idx, b.frontage_t.to_bits(), b.side_road))
        .collect();
    [
        claims,
        generated,
        hash(&core.zoning.parcels()),
        hash(&core.zoning.saved_cell_lot_queue()),
        hash(&core.zoning.cells.saved_road_alignments()),
        hash(&attachments),
    ]
}

fn live(graph: &RegionGraph, node: u32) -> bool {
    (node as usize) < graph.node_adjacency_count()
        && graph
            .node_adjacency(node)
            .iter()
            .any(|&edge| !graph.edge(edge).deleted)
}

fn node_at(core: &SimCore, x: f32, z: f32) -> u32 {
    let graph = &core.region_graph;
    let node = (0..graph.node_count() as u32)
        .filter(|&node| live(graph, node))
        .min_by(|&a, &b| {
            let distance = |node: u32| {
                let pos = graph.node(node).pos;
                (pos.x - x).hypot(pos.z - z)
            };
            distance(a).total_cmp(&distance(b))
        })
        .unwrap();
    let pos = graph.node(node).pos;
    assert!((pos.x - x).hypot(pos.z - z) < 1.0, "no node at ({x}, {z})");
    node
}

fn edge_between(core: &SimCore, a: (f32, f32), b: (f32, f32)) -> usize {
    let graph = &core.region_graph;
    let (a, b) = (node_at(core, a.0, a.1), node_at(core, b.0, b.1));
    graph
        .node_adjacency(a)
        .iter()
        .copied()
        .find(|&id| {
            let edge = graph.edge(id);
            !edge.deleted && {
                let ends = [edge.start_node, edge.end_node].map(|n| graph.get_valid_node(n));
                ends == [a, b] || ends == [b, a]
            }
        })
        .unwrap()
}

fn point(core: &SimCore, x: f32, z: f32) -> Vector3 {
    Vector3::new(x, core.heightmap.sample_height_world(x, z), z)
}

fn commit(core: &mut SimCore, from: (f32, f32), to: (f32, f32)) -> bool {
    let points = vec![point(core, from.0, from.1), point(core, to.0, to.1)];
    let outcome = core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes: crate::simulation::network::road_types::RoadAttributes::DEFAULT,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "{}", outcome.rejection);
    true
}

#[test]
fn narrow_road_marks_match_marking_the_whole_refreshed_ring() {
    narrow_marks_match_the_whole_ring(36.0);
}

// `ZONE-29` (found by `TOOLS-57` TP3): on the banded grid a T 36 m (the test above) or 80 m west
// of the west cross street differed under narrow marks from the whole ring. Not the marks: a
// road edit's plan generated cells while the edit's released paint stood erased, and the paint
// it handed back pinned other cells than those generated, which both marks kept until a wider
// invalidation (the whole ring's, at the last step) generated them again.
#[test]
fn narrow_road_marks_match_the_whole_ring_for_a_t_80_m_west_of_the_bands() {
    narrow_marks_match_the_whole_ring(80.0);
}

// The edits of the test above; the last T `last_t_west_m` west of the grid's west cross street.
// After each, the narrow-marked city's generated cells must equal a load's.
fn narrow_marks_match_the_whole_ring(last_t_west_m: f32) {
    let mut cores = [false, true].map(|full| {
        let mut core = zoned_city_on(CITY_SIDE_M, CityLand::Cells);
        // The player's edits record undo.
        core.benchmark_mode = false;
        core.zoning.full_road_marks = full;
        core
    });
    assert!(cores[0].zoning.cells.has_reservations());
    let initial = cores.each_mut().map(products);
    assert_eq!(initial[0], initial[1]);

    let mut step = |name: &str, edit: &dyn Fn(&mut SimCore) -> bool| {
        let outcomes = cores.each_mut().map(edit);
        assert_eq!(outcomes[0], outcomes[1], "{name}: outcome");
        assert!(outcomes[0], "{name}: the edit must apply");
        let [narrow, full] = cores.each_mut().map(products);
        assert_eq!(narrow, full, "{name}: narrow marks against the whole ring");
        assert_eq!(
            narrow[1],
            cores[0].freshly_generated_cells(),
            "{name}: generated cells against a load's"
        );
    };

    // A T split of the trunk 100 m west of the grid, its undo, and the split again.
    let (x, t) = (-H - 100.0, trunk_z());
    step("T split", &|core| commit(core, (x, t), (x, t + 120.0)));
    step("undo of the T split", &|core| core.undo_action_internal());
    step("T split again", &|core| commit(core, (x, t), (x, t + 120.0)));
    // The branch extends straight on from its free end.
    step("straight extension", &|core| commit(core, (x, t + 120.0), (x, t + 200.0)));
    // A painted block's cross street becomes a bridge and a street again.
    for (name, class) in [("class change to a bridge", 1), ("class change back", 0)] {
        step(name, &|core| {
            let edge = edge_between(core, (H, row(5)), (H, row(6)));
            core.set_edge_class_internal(edge as i32, class);
            core.region_graph.edge(edge).class
                == if class == 1 {
                    EdgeClass::Bridge
                } else {
                    EdgeClass::Standard
                }
        });
    }
    // A painted row's crossing at its west junction, off and on again.
    for (name, enabled) in [("crosswalk off", false), ("crosswalk on", true)] {
        step(name, &|core| {
            let node = node_at(core, -H, row(3));
            let edge = edge_between(core, (-H, row(3)), (0.0, row(3)));
            core.set_crosswalk_override_internal(node, edge as i32, enabled);
            core.region_graph.node(node).crosswalk_overrides.get(&edge) == Some(&enabled)
        });
    }
    step("bulldoze of a painted block's cross street", &|core| {
        let edge = edge_between(core, (H, row(2)), (H, row(3)));
        core.bulldoze_road_edge_for_test(edge)
    });
    // A road beside the painted east edge of the grid, and a T off the trunk just west of the
    // painted rows.
    step("road beside painted cells", &|core| {
        commit(core, (H + 55.0, -120.0), (H + 55.0, 120.0))
    });
    // A T off its middle: every changed road is short, so each must mark its own corridor.
    step("T off the road beside painted cells", &|core| {
        commit(core, (H + 55.0, 0.0), (H + 135.0, 0.0))
    });
    step("T beside painted cells", &|core| {
        commit(core, (-H - last_t_west_m, t), (-H - last_t_west_m, t - 70.0))
    });
    // `ZONE-27`: a street facing the grid's south row, curbs 80 m apart and its frame out of
    // step, with the row's far side painted six cells deep first and the facing side after.
    let south = row(0);
    step("paint south of the grid", &|core| paint_strip(core, south - 35.0, 29.0));
    step("a street facing painted cells", &|core| {
        commit(core, (-147.5, south - 90.0), (152.5, south - 90.0))
    });
    step("paint the facing street", &|core| paint_strip(core, south - 65.0, 19.0));
}

// Paints an industrial strip along x -150..150 at `z`, with a brush of `radius`.
fn paint_strip(core: &mut SimCore, z: f32, radius: f64) -> bool {
    let profile = core
        .zoning
        .profiles
        .runtime_id_for_zone_density(ZoneType::Industrial, ZoneDensity::Low)
        .unwrap();
    let path = [-150.0, 150.0].map(|x| DVec2::new(x, f64::from(z)));
    let preview =
        core.preview_cell_selection_internal(CellSelectionShape::Brush { radius_m: radius }, &path);
    !preview.selection.cells.is_empty() && core.apply_cell_selection_internal(&preview, profile)
}

// `ROAD-68-G` part 7: what a commit's lots leave beyond `products`, read before them so that
// the generation `products` runs comes after: the cell store's whole state and entries, the
// overlay and building revisions, every entrance and the undo history.
fn lot_state(core: &SimCore) -> (u64, usize, u64, u64, u64, usize) {
    (
        core.zoning.cells.state_digest(),
        core.zoning.cells.memory_estimate().0,
        core.zoning.overlay_revision(),
        core.allocator.building_ref_revision(),
        crate::debug::work::debug_hash(&core.allocator.entrances),
        core.undo_stack.len(),
    )
}

#[test]
fn deferred_cell_lots_equal_lots_planned_in_the_commit() {
    // The first city defers each commit's lots to a job adopted by the next frame or edit
    // (question 33 (c)); the second plans them in the commit, as before.
    let mut cores = [false, true].map(|in_commit| {
        let mut core = zoned_city_on(CITY_SIDE_M, CityLand::Cells);
        core.benchmark_mode = false;
        core.cell_lot_hooks.in_commit = in_commit;
        core
    });
    // Each job sleeps first, so the edit right after a commit finds it running.
    cores[0].cell_lot_hooks.job_delay = Some(std::time::Duration::from_millis(150));
    let compare = |cores: &mut [SimCore; 2], name: &str| {
        assert!(!cores[0].cell_lots_pending(), "{name}: adopted");
        let [deferred, planned] = cores.each_mut().map(|core| (lot_state(core), products(core)));
        assert_eq!(deferred, planned, "{name}: deferred lots against lots planned in the commit");
    };
    let commit_both = |cores: &mut [SimCore; 2], from: (f32, f32), to: (f32, f32)| {
        for core in cores.iter_mut() {
            commit(core, from, to);
        }
        assert!(cores[0].cell_lots_pending(), "the commit queued lot regions");
        assert!(!cores[1].cell_lots_pending());
    };
    // A T split of the trunk beside the painted grid, adopted by the frame after it.
    let (x, t) = (-H - 100.0, trunk_z());
    commit_both(&mut cores, (x, t), (x, t + 120.0));
    for core in &mut cores {
        assert!(core.step_frame(crate::nodes::sim::core::frame::FRAME_DT_S).routing_held);
    }
    compare(&mut cores, "T split, adopted by the frame");
    // A T beside the painted rows, undone while its job runs: the undo adopts it first.
    commit_both(&mut cores, (-H - 36.0, t), (-H - 36.0, t - 70.0));
    for core in &mut cores {
        assert!(core.undo_action_internal());
    }
    compare(&mut cores, "undo while the job runs");
    // The same T again, then a road beside the painted east edge, which adopts it first, and
    // a T off that road, adopted by a save.
    commit_both(&mut cores, (-H - 36.0, t), (-H - 36.0, t - 70.0));
    commit_both(&mut cores, (H + 55.0, -120.0), (H + 55.0, 120.0));
    commit_both(&mut cores, (H + 55.0, 0.0), (H + 135.0, 0.0));
    for (index, core) in cores.iter_mut().enumerate() {
        let path = std::env::temp_dir().join(format!(
            "metrum_road68g7_lots_{}_{index}.sqlite",
            std::process::id()
        ));
        core.save_game_settled_at(path.to_str().unwrap(), None, 0)
            .unwrap();
        let _ = std::fs::remove_file(&path);
    }
    compare(&mut cores, "two commits, adopted by the next commit and a save");
}

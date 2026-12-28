// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `save_cases` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::scenario::GrowthScenario;
use std::path::{Path, PathBuf};

// Any fixed header time: only its equality across the saves matters.
const SAVED_AT_UNIX: i64 = 1_761_436_800;

pub(super) fn save(core: &mut SimCore, path: &Path) {
    core.save_game_settled_at(path.to_str().unwrap(), None, SAVED_AT_UNIX)
        .unwrap();
}

// The tables whose rows, in storage order, differ between two saves: what a byte difference
// comes from.
pub(in crate::nodes::sim::core) fn differing_tables(first: &Path, second: &Path) -> Vec<String> {
    let rows = |path: &Path| {
        let connection = rusqlite::Connection::open(path).unwrap();
        let tables: Vec<String> = connection
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        tables
            .into_iter()
            .map(|table| {
                let mut statement = connection
                    .prepare(&format!("SELECT * FROM \"{table}\""))
                    .unwrap();
                let columns = statement.column_count();
                let rows: Vec<Vec<rusqlite::types::Value>> = statement
                    .query_map([], |row| {
                        (0..columns).map(|column| row.get(column)).collect()
                    })
                    .unwrap()
                    .map(Result::unwrap)
                    .collect();
                (table, rows)
            })
            .collect::<Vec<_>>()
    };
    let (first, second) = (rows(first), rows(second));
    let mut tables: Vec<String> = first
        .iter()
        .filter(|table| !second.contains(table))
        .map(|(table, _)| table.clone())
        .collect();
    if first.len() != second.len() {
        tables.push("(table count)".into());
    }
    tables
}

pub(super) fn assert_same_bytes(first: &Path, second: &Path, what: &str) {
    assert!(
        std::fs::read(first).unwrap() == std::fs::read(second).unwrap(),
        "{what}: tables differing in storage order: {:?}",
        differing_tables(first, second)
    );
}

// The road graph and lanes of a loaded game equal the saved game's in memory (`SAVE-11`): node,
// edge and lane ids are saved state. Every node slot resolves to the same node, is retired in
// both or neither (`ROAD-124`), and every canonical one not retired has its position and type;
// the 16 m node grid holds the same nodes in the same cells; every edge slot is live or a hole
// in both, a live one with its whole record; every lane slot is a lane of the same owner with
// the same geometry, successors, delays and ring entry, or a retired lane in both. Records of
// merged and retired nodes and of deleted edges are no state anyone reads, and not compared.
pub(in crate::nodes::sim::core) fn assert_same_network(live: &SimCore, loaded: &SimCore, what: &str) {
    let (a, b) = (&live.region_graph, &loaded.region_graph);
    assert_eq!(a.node_count(), b.node_count(), "{what}: node count");
    assert_eq!(a.edge_count(), b.edge_count(), "{what}: edge count");
    for node in 0..a.node_count() as u32 {
        let canonical = a.get_valid_node(node);
        assert_eq!(canonical, b.get_valid_node(node), "{what}: node {node}'s canonical node");
        let retired = a.is_retired_node(node);
        assert_eq!(retired, b.is_retired_node(node), "{what}: node {node} retired");
        if canonical == node && !retired {
            let (x, y) = (a.node(node), b.node(node));
            assert_eq!(
                (x.pos, x.node_type, &x.crosswalk_overrides, x.turning_circle),
                (y.pos, y.node_type, &y.crosswalk_overrides, y.turning_circle),
                "{what}: node {node}"
            );
            assert_eq!(
                a.node_adjacency(node),
                b.node_adjacency(node),
                "{what}: node {node}'s roads"
            );
        }
    }
    assert_eq!(a.node_grid_cells(), b.node_grid_cells(), "{what}: the node grid");
    for edge in 0..a.edge_count() {
        let (x, y) = (a.edge(edge), b.edge(edge));
        assert_eq!(x.deleted, y.deleted, "{what}: edge {edge} deleted");
        if x.deleted {
            continue;
        }
        let record = |e: &crate::simulation::network::graph::Edge| {
            format!(
                "{} {} {:?} {} {:?} {} {} {} {} {} {} {} {} {:?} {:?} {} {} {} {:?} {:?} {:?} {:?} {:?} {:?}",
                e.start_node,
                e.end_node,
                e.primary_type,
                e.allowed_types,
                e.class,
                e.width.to_bits(),
                e.fwd_lanes,
                e.bkw_lanes,
                e.speed_limit.to_bits(),
                e.base_cost.to_bits(),
                e.physical_length.to_bits(),
                e.start_clip.to_bits(),
                e.end_clip.to_bits(),
                e.geometry,
                e.physical_geometry,
                e.no_building_spawn,
                e.no_street_lights,
                e.gravel,
                e.vehicle_frontage_access,
                e.median,
                e.parking,
                e.pocket,
                e.sidewalks,
                e.roundabout,
            )
        };
        assert_eq!(record(x), record(y), "{what}: edge {edge}");
    }
    let (a, b) = (
        &live.transit_network.lane_system,
        &loaded.transit_network.lane_system,
    );
    assert_eq!(a.lanes.len(), b.lanes.len(), "{what}: lane count");
    assert_eq!(a.edge_lanes, b.edge_lanes, "{what}: road lanes");
    assert_eq!(a.node_lanes, b.node_lanes, "{what}: connectors");
    for id in 0..a.lanes.len() {
        let lane = |lanes: &crate::simulation::network::lanes::LaneSystem| {
            let l = &lanes.lanes[id];
            format!(
                "{} {} {} {} {:?} {:?} {:?} {:?} {} {} {} {} {} {:?}",
                l.edge_id,
                l.node_id,
                l.is_fwd,
                l.lane_idx,
                l.lane_type,
                &*l.next_lanes,
                l.geometry,
                l.cum_dist,
                l.length.to_bits(),
                l.frontage_delay_penalty_s.to_bits(),
                l.live_frontage_delay_s.to_bits(),
                l.route_delay_s.to_bits(),
                l.solid_zone_m.to_bits(),
                lanes.ring_entry(id),
            )
        };
        assert_eq!(lane(a), lane(b), "{what}: lane {id}");
    }
}

// Every agent's movement state, its lane ids included, as bits.
pub(in crate::nodes::sim::core) fn agent_states(core: &SimCore) -> Vec<[u64; 12]> {
    let a = &core.agents.agents;
    (0..a.len())
        .map(|i| {
            [
                u64::from(a.pos_x[i].to_bits()),
                u64::from(a.pos_y[i].to_bits()),
                u64::from(a.speed[i].to_bits()),
                u64::from(a.lane_distance[i].to_bits()),
                u64::from(a.activity[i]),
                u64::from(a.transit[i]),
                a.current_lane_id[i] as u64,
                a.current_edge[i] as u64,
                u64::from(a.current_node[i]),
                u64::from(a.lane_change_from_lane_id[i]),
                u64::from(a.planned_attach_lane_id[i]),
                u64::from(a.planned_detach_lane_id[i]),
            ]
        })
        .collect()
}

// Saves `core`, loads the save into a fresh starter town holding `core`'s assets (a city's stock
// is not the town's, `TOOLS-57` TP2) and checks the loaded network equals the saved one in
// memory; the loaded game runs at the saved game's speed.
pub(in crate::nodes::sim::core) fn save_and_load(core: &mut SimCore, path: &Path) -> SimCore {
    save(core, path);
    let mut loaded = GrowthScenario::starter_town();
    let registry = &core.allocator.registry;
    loaded.core.replace_asset_registry(registry.qualified_ids().map(|id| {
        let entry = registry.get(id).unwrap();
        (entry.pack_id.clone(), entry.manifest.clone(), entry.asset_dir.clone())
    }));
    loaded
        .core
        .load_game_internal(path.to_str().unwrap())
        .unwrap();
    loaded.core.time.speed_multiplier = core.time.speed_multiplier;
    assert_same_network(core, &loaded.core, "at the load");
    loaded.core
}

// Steps the saved and the loaded game together for `frames` frames: every agent's state, lane
// ids included, equal after every frame, and the two games' raw saves byte-equal every 300
// frames (no canonicalising load between them).
pub(in crate::nodes::sim::core) fn run_alike(
    live: &mut SimCore,
    loaded: &mut SimCore,
    frames: u32,
    name: &str,
) {
    use super::super::frame::FRAME_DT_S;
    let path = |game: &str| -> PathBuf {
        std::env::temp_dir().join(format!(
            "metrum-save11-{name}-{game}-{}.sqlite",
            std::process::id()
        ))
    };
    let (running, resumed) = (path("running"), path("loaded"));
    for frame in 1..=frames {
        live.step_frame(FRAME_DT_S);
        loaded.step_frame(FRAME_DT_S);
        let (a, b) = (agent_states(live), agent_states(loaded));
        assert_eq!(a.len(), b.len(), "frame {frame}: agent count");
        if let Some(agent) = (0..a.len()).find(|&i| a[i] != b[i]) {
            panic!(
                "frame {frame}: agent {agent} {:?} in the running game, {:?} loaded",
                a[agent], b[agent]
            );
        }
        if frame % 300 == 0 {
            save(live, &running);
            save(loaded, &resumed);
            assert_same_bytes(&running, &resumed, &format!("frame {frame}"));
        }
    }
    for path in [running, resumed] {
        std::fs::remove_file(path).unwrap();
    }
}

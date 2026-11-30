// SPDX-License-Identifier: GPL-3.0-or-later

//! `TERRAIN-78` bar 7, the populated locality of a ramp-changing road edit: a fixed street of
//! houses at the origin, its middle raised and lowered again, beside 0 to 100,000 background
//! houses on a street grid from 1,062 m away, outside the 512 m site chunks the edit's queries
//! visit. The edit's ramp resolve and its graded tile selection give the same products at every
//! size at a flat cost. Setup is not timed.

use super::support::*;
use super::*;
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::fixtures::road_edge;
use crate::simulation::network::roadbed::{RoadbedSystem, TerrainChanges};
use crate::simulation::network::types::NodeType;
use crate::simulation::terrain::graded::{
    Level, SelectScratch, TileKey, dirty_tiles_for_road_changes, dirty_tiles_for_site_changes,
    selection_site_reach_m,
};
use std::time::Instant;

const ZONE_CELL_M: f32 = 8.0;
// A lot's front lies this far from its street's centre line, at the sidewalk's back edge.
const FRONT_M: f32 = 5.5;
// Lots 16 m wide and 32 m deep.
const LOT: (u16, u16) = (2, 4);
const LOT_DEPTH_M: f32 = LOT.1 as f32 * ZONE_CELL_M;
// The background grid: 192 m along a street, 96 m between streets, ten houses each side.
const BLOCK: (f32, f32) = (192.0, 96.0);
// Its first street's north lots start at z = 1,062 m, in the third chunk row from the local
// street's (`RegionGraph::CHUNK_SIZE`), which the site snapshots' chunk walk never reaches.
const ORIGIN: (f32, f32) = (-6_800.0, 1_100.0);

// A street from `a` to `b` (x, z) at heights `height(x)`, knotted every 20 m.
fn street(graph: &mut RegionGraph, a: u32, b: u32, height: impl Fn(f32) -> f32) {
    let (pa, pb) = (graph.node(a).pos, graph.node(b).pos);
    let count = ((pb - pa).length() / 20.0).ceil().max(1.0) as usize;
    let points = (0..=count)
        .map(|i| {
            let p = pa.lerp(pb, i as f32 / count as f32);
            Vector3::new(p.x, height(p.x), p.z)
        })
        .collect();
    graph.add_edge(road_edge(a, b, points, 7.0));
}

// The local street from x = -80 to 80 m along z = 0, its middle node `raise_m` up and its
// sides straight down to the ends; then `blocks` x `blocks` background blocks.
fn city(blocks: usize, raise_m: f32) -> RegionGraph {
    let mut graph = RegionGraph::new();
    let tent = move |x: f32| raise_m * (1.0 - x.abs() / 80.0).max(0.0);
    let ids = [-80.0_f32, 0.0, 80.0]
        .map(|x| graph.add_node(Vector3::new(x, tent(x), 0.0), NodeType::Junction));
    street(&mut graph, ids[0], ids[1], tent);
    street(&mut graph, ids[1], ids[2], tent);
    let side = blocks + 1;
    let mut grid = Vec::new();
    for j in 0..side {
        for i in 0..side {
            let (x, z) = (ORIGIN.0 + BLOCK.0 * i as f32, ORIGIN.1 + BLOCK.1 * j as f32);
            grid.push(graph.add_node(Vector3::new(x, 0.0, z), NodeType::Junction));
        }
    }
    for j in 0..side {
        for i in 0..side {
            if i < blocks {
                street(&mut graph, grid[j * side + i], grid[j * side + i + 1], |_| 0.0);
            }
            if j < blocks {
                street(&mut graph, grid[j * side + i], grid[(j + 1) * side + i], |_| 0.0);
            }
        }
    }
    graph.rebuild_intersection_clips();
    graph
}

// A house fronting a street along x at `z_street`, centred at `x`, on the side `side` (-1 north,
// facing +z; 1 south, facing -z).
fn house(asset_id: &str, x: f32, z_street: f32, side: f32) -> Building {
    let mut building = indexed_test_building(asset_id.to_owned(), ZoneType::Residential, 0);
    building.center_x = x;
    building.center_y = z_street + side * (FRONT_M + LOT_DEPTH_M * 0.5);
    building.facing_dir = Vector2::new(0.0, -side);
    (building.width_cells, building.depth_cells) = LOT;
    building.support_height_m = 0.2;
    building
}

// The local houses first (indices 0..16, the same at every size), then `count` background
// houses along the grid's streets, ten on each side of each block.
fn houses(asset_id: &str, blocks: usize, count: usize) -> Vec<Building> {
    let mut out: Vec<Building> = [-1.0, 1.0]
        .iter()
        .flat_map(|&side| (0..8).map(move |k| (side, -56.0 + 16.0 * k as f32)))
        .map(|(side, x)| house(asset_id, x, 0.0, side))
        .collect();
    'grid: for j in 0..=blocks {
        let z = ORIGIN.1 + BLOCK.1 * j as f32;
        for i in 0..blocks {
            for k in 1..=10 {
                for side in [-1.0, 1.0] {
                    if out.len() == 16 + count {
                        break 'grid;
                    }
                    let x = ORIGIN.0 + BLOCK.0 * i as f32 + 16.0 * k as f32;
                    out.push(house(asset_id, x, z, side));
                }
            }
        }
    }
    assert_eq!(out.len(), 16 + count, "the grid holds the background");
    out
}

// A house 10 m by 12 m with a concrete drive 4 m wide from its door to the lot line.
fn register_house(allocator: &mut BuildingAllocator) -> String {
    let asset_id = register_test_asset(allocator, "test", "house", ZoneClass::Residential);
    let mut manifest = allocator.registry.get(&asset_id).unwrap().manifest.clone();
    manifest.mesh_parts[0].imported_bounds = Some([[-5.0, 0.0, -6.0], [5.0, 6.0, 6.0]]);
    manifest.site_surfaces = vec![
        serde_json::from_value(serde_json::json!({
            "material": "concrete",
            "vertices": [[-2.0, 6.0], [2.0, 6.0], [2.0, 16.0], [-2.0, 16.0]],
        }))
        .unwrap(),
    ];
    allocator.registry.register("test", manifest, String::new());
    asset_id
}

fn compile(graph: &RegionGraph) -> RoadbedSystem {
    let mut roadbed = RoadbedSystem::new(64.0);
    roadbed.compile_dirty(graph);
    assert!(roadbed.failed_nodes().is_empty(), "the city's nodes compile");
    roadbed
}

// `from` recompiled for `to` over the local street's pieces: the roadbed and its changes.
fn local_edit(from: &RoadbedSystem, to: &RegionGraph) -> (RoadbedSystem, TerrainChanges) {
    let mut after = from.clone();
    drop(after.take_terrain_changes());
    for edge in 0..2 {
        after.mark_edge_dirty(edge);
    }
    for node in 0..3 {
        after.mark_node_dirty(node);
    }
    after.compile_dirty(to);
    assert!(after.failed_nodes().is_empty());
    let changes = after.take_terrain_changes();
    (after, changes)
}

// One size's city: the allocator with every ramp resolved, as after a load, and the roadbeds
// of the edit's two directions.
struct Sized {
    background: usize,
    edges: usize,
    allocator: BuildingAllocator,
    // Low, raised, low again; the edit alternates between the second and the third.
    roadbeds: [RoadbedSystem; 3],
    changes: [TerrainChanges; 2],
    // Edits run, whose parity is the direction of the next one.
    runs: usize,
}

// The edit's products: the ramps that changed, the local sites' ramps, the site changes and the
// road and site tile selections.
type Products = (usize, Vec<Vec<SiteRamp>>, Vec<SiteChange>, Vec<TileKey>, Vec<TileKey>);

impl Sized {
    fn new(background: usize) -> Self {
        let mut blocks = 0;
        while (blocks + 1) * blocks * 20 < background {
            blocks += 1;
        }
        let (low, raised) = (city(blocks, 0.0), city(blocks, 0.6));
        let start = compile(&low);
        let (up, up_changes) = local_edit(&start, &raised);
        let (down, down_changes) = local_edit(&up, &low);
        let mut allocator = BuildingAllocator::new();
        let asset_id = register_house(&mut allocator);
        allocator.buildings = houses(&asset_id, blocks, background);
        allocator.rebuild_building_site_clients(ZONE_CELL_M);
        allocator.prepare_building_site_query_index(ZONE_CELL_M);
        allocator.resolve_all_site_ramps(&down);
        for (idx, site) in allocator.building_sites[..16].iter().enumerate() {
            assert!(!site.ramps.is_empty(), "house {idx} has a ramp");
        }
        Self {
            background,
            edges: low.edge_count(),
            allocator,
            roadbeds: [start, up, down],
            changes: [up_changes, down_changes],
            runs: 0,
        }
    }

    // One edit: the ramps near its pieces resolved, then the selection's site snapshots and the
    // `GL0` road and site tile selections, as the node layer's road publication runs them.
    // Returns the stages' milliseconds ([`STAGES`]) and the products.
    fn edit(&mut self, terrain: &TerrainSystem, scratch: &mut SelectScratch) -> ([f64; 5], Products) {
        let direction = self.runs % 2;
        self.runs += 1;
        let (from, to) = (&self.roadbeds[1 + (1 - direction)], &self.roadbeds[1 + direction]);
        let changes = &self.changes[direction];
        let allocator = &mut self.allocator;
        let mut marks = [Instant::now(); 6];
        let changed = allocator.resolve_site_ramps_near(changes.pieces.iter().copied(), to);
        marks[1] = Instant::now();
        let site_changes = std::mem::take(&mut allocator.graded_site_changes);
        let reach = selection_site_reach_m(Level::Gl2, f64::from(terrain.cell_size_m()));
        let windows = |bounds: &mut dyn Iterator<Item = [f64; 4]>| {
            bounds
                .map(|[a, b, c, d]| [a - reach, b - reach, c + reach, d + reach])
                .collect()
        };
        let road_sites = allocator
            .graded_site_snapshot(windows(&mut changes.pieces.iter().copied()))
            .expect("the site index is ready");
        marks[2] = Instant::now();
        let (mut road_tiles, mut site_tiles) = (Vec::new(), Vec::new());
        dirty_tiles_for_road_changes(
            terrain,
            from,
            to,
            &road_sites,
            changes,
            Level::Gl0,
            scratch,
            &mut road_tiles,
        );
        marks[3] = Instant::now();
        let site_sites = allocator
            .graded_site_snapshot(windows(
                &mut site_changes.iter().map(|change| change.bounds.map(f64::from)),
            ))
            .expect("the site index is ready");
        marks[4] = Instant::now();
        dirty_tiles_for_site_changes(
            terrain,
            to,
            &site_sites,
            &site_changes,
            Level::Gl0,
            scratch,
            &mut site_tiles,
        );
        marks[5] = Instant::now();
        allocator.parking_site_changes.clear();
        allocator.building_site_dirty_bounds.clear();
        let ramps = (0..16)
            .map(|idx| allocator.building_sites[idx].ramps.clone())
            .collect();
        (
            std::array::from_fn(|i| (marks[i + 1] - marks[i]).as_secs_f64() * 1e3),
            (changed, ramps, site_changes, road_tiles, site_tiles),
        )
    }
}

// The measured stages of an edit, in order; the selection is the last four.
const STAGES: [&str; 5] = ["resolve", "road_snapshot", "road_tiles", "site_snapshot", "site_tiles"];

#[test]
#[ignore = "controlled release timing: cargo test --release --lib benchmark_ramp_edit_locality -- --ignored --nocapture"]
fn benchmark_ramp_edit_locality() {
    let rounds: usize = std::env::var("RAMP_LOCALITY_ROUNDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(12);
    let terrain = TerrainSystem::with_chunking(2_001, 2_001, 8.0, 64, 0.0);
    let mut cities: Vec<Sized> = [0, 1_000, 10_000, 100_000].map(Sized::new).into();
    let mut scratch = SelectScratch::default();
    let mut reference: [Option<Products>; 2] = [None, None];
    // Rounds rotate the sizes' order; each runs ten edits per size (both directions five times)
    // after two warm edits, and reports their medians.
    for round in 0..rounds {
        for offset in 0..cities.len() {
            let city = &mut cities[(round + offset) % 4];
            let mut times: [Vec<f64>; 7] = Default::default();
            for run in 0..12 {
                let direction = city.runs % 2;
                let (stages, products) = city.edit(&terrain, &mut scratch);
                assert!(products.0 == 16, "every local ramp changes: {}", products.0);
                match &reference[direction] {
                    None => reference[direction] = Some(products),
                    Some(expected) => assert!(
                        expected == &products,
                        "the same products at {} background houses",
                        city.background
                    ),
                }
                if run >= 2 {
                    for (time, stage) in times.iter_mut().zip(stages) {
                        time.push(stage);
                    }
                    times[5].push(stages[1..].iter().sum());
                    times[6].push(stages.iter().sum());
                }
            }
            let mut record = serde_json::json!({
                "round": round, "background": city.background, "edges": city.edges,
                "workers": crate::thread_pools::install(rayon::current_num_threads),
            });
            for (name, time) in STAGES.iter().chain(&["select", "total"]).zip(&mut times) {
                time.sort_by(f64::total_cmp);
                record[format!("{name}_ms_p50")] = time[time.len() / 2].into();
            }
            eprintln!("RAMP_LOCALITY {record}");
        }
    }
    let [up, down] = reference.map(|products| products.expect("edits ran"));
    eprintln!(
        "RAMP_LOCALITY_PRODUCTS {}",
        serde_json::json!({
            "road_tiles": [up.3.len(), down.3.len()], "site_tiles": [up.4.len(), down.4.len()],
            "site_changes": [up.2.len(), down.2.len()],
        })
    );
}

// `TERRAIN-78` round R1c bar 4: the site index (cells, radius maximum and owners) stays a fresh
// rebuild through a rebuild of each client with unchanged ramp inputs (whose ramps carry over),
// for houses whose ramps cross a 64 m cell line their pads do not, then their removal.
#[test]
fn carried_ramps_keep_the_site_index() {
    let assert_fresh = |allocator: &BuildingAllocator, stage: &str| {
        if let Some(drift) = allocator.site_index_drift() {
            panic!("{stage}: {drift}");
        }
    };
    let mut sized = Sized::new(0);
    let allocator = &mut sized.allocator;
    assert_fresh(allocator, "street resolved");
    for idx in 0..16 {
        allocator.rebuild_building_site_client(idx, ZONE_CELL_M);
        assert!(!allocator.building_sites[idx].ramps.is_empty(), "house {idx} keeps its ramp");
    }
    assert_fresh(allocator, "street rebuilt");
    // A drive that stops at the strip's inner line: the pads end 1 m inside the cell line at
    // z = 0, which their ramps cross to the road's edge at z = -1.
    let mut allocator = BuildingAllocator::new();
    let asset_id = register_test_asset(&mut allocator, "test", "short", ZoneClass::Residential);
    let mut manifest = allocator.registry.get(&asset_id).unwrap().manifest.clone();
    manifest.mesh_parts[0].imported_bounds = Some([[-5.0, 0.0, -6.0], [5.0, 6.0, 6.0]]);
    manifest.site_surfaces = vec![
        serde_json::from_value(serde_json::json!({
            "material": "concrete",
            "vertices": [[-2.0, 6.0], [2.0, 6.0], [2.0, 14.0], [-2.0, 14.0]],
        }))
        .unwrap(),
    ];
    allocator.registry.register("test", manifest, String::new());
    let mut graph = RegionGraph::new();
    let ids = [-80.0_f32, 80.0]
        .map(|x| graph.add_node(Vector3::new(x, 0.0, -FRONT_M - 1.0), NodeType::Junction));
    street(&mut graph, ids[0], ids[1], |_| 0.0);
    let roadbed = compile(&graph);
    allocator.buildings = (0..8)
        .map(|k| house(&asset_id, -56.0 + 16.0 * k as f32, -FRONT_M - 1.0, 1.0))
        .collect();
    allocator.rebuild_building_site_clients(ZONE_CELL_M);
    allocator.prepare_building_site_query_index(ZONE_CELL_M);
    allocator.resolve_all_site_ramps(&roadbed);
    for site in &allocator.building_sites {
        let (_, min_z, _, _) = site.bounds();
        let pad_min_z = site.footprint_world.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        assert!(min_z < 0.0 && pad_min_z > 0.0, "the ramp alone crosses the cell line");
    }
    assert_fresh(&allocator, "crossing street resolved");
    for idx in 0..8 {
        allocator.rebuild_building_site_client(idx, ZONE_CELL_M);
    }
    assert_fresh(&allocator, "crossing street rebuilt");
    for idx in (0..8).rev() {
        allocator.remove_building_site_client(idx);
        assert_fresh(&allocator, "a removal");
    }
}

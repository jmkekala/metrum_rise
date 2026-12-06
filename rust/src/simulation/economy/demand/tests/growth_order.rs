// SPDX-License-Identifier: GPL-3.0-or-later

//! Growth order on one road side (`ZONE-20` rule G): the free lot beside a building leads the
//! demand pass's candidates, and the cases where growth starts elsewhere on that side.

use super::*;
use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::network::types::NodeType;
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::zoning::cells::{CellBounds, CellKey, CellLotSize, CellSelectionShape};
use glam::DVec2;

const BOUNDS: CellBounds = CellBounds {
    min: DVec2::new(-50.0, -50.0),
    max: DVec2::new(200.0, 100.0),
};

// A straight 120 m road along +X from the origin, its +Z side painted residential, 12 cells
// along and two rows deep.
fn painted_side() -> (RegionGraph, ZoningSystem, u16) {
    let mut graph = RegionGraph::new();
    let a = graph.add_node(Vector3::new(0.0, 0.0, 0.0), NodeType::Junction);
    let b = graph.add_node(Vector3::new(120.0, 0.0, 0.0), NodeType::Junction);
    let points = vec![Vector3::new(0.0, 0.0, 0.0), Vector3::new(120.0, 0.0, 0.0)];
    graph.add_edge(Edge {
        parking: Default::default(),
        sidewalk_widths: Default::default(),
        start_node: a,
        end_node: b,
        primary_type: TransitType::Road,
        allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
        class: EdgeClass::Standard,
        width: 7.0,
        fwd_lanes: 1,
        bkw_lanes: 1,
        speed_limit: 50.0,
        base_cost: 120.0,
        physical_length: 120.0,
        start_clip: 0.0,
        end_clip: 0.0,
        geometry: points.clone(),
        physical_geometry: points,
        deleted: false,
        no_building_spawn: false,
        no_street_lights: false,
        vehicle_frontage_access: VehicleFrontageAccess::BothSides,
        median: None,
        pocket: None,
        sidewalks: crate::simulation::network::graph::SidewalkSides::BOTH,
        roundabout: None,
    });
    let mut zoning = ZoningSystem::new(&WorldConfig::default());
    let profile = zoning
        .profiles
        .default_runtime_id_for_zone_type(ZoneType::Residential)
        .expect("residential profile");
    zoning.generate_cells(&graph, BOUNDS, |_| false);
    let selection = zoning.cells.select(
        CellSelectionShape::Marquee,
        &[DVec2::new(5.0, 10.0), DVec2::new(115.0, 20.0)],
    );
    zoning.paint_cells(&selection, profile, |_| false).unwrap();
    assert_eq!(zoning.cells.saved_cells().len(), 24, "the painted side");
    (graph, zoning, profile)
}

// The side's front cells by column, from the road's start: the cells' lattice need not start at a
// whole 10 m, so columns are read from the cells themselves.
fn front_row(zoning: &ZoningSystem) -> Vec<CellKey> {
    (0..12)
        .map(|column| {
            let key = zoning
                .cells
                .pick(DVec2::new(5.0 + 10.0 * f64::from(column), 12.0));
            key.expect("a front cell")
        })
        .collect()
}

// Cuts the side's free cells into lots of the given widths, only those starting at `columns`
// when given. An empty lot of a width not given retires, as when its size leaves the catalog.
fn cut(
    graph: &RegionGraph,
    zoning: &mut ZoningSystem,
    profile: u16,
    widths: &[u16],
    columns: Option<&[usize]>,
) {
    let starts: Vec<_> = front_row(zoning)
        .into_iter()
        .map(|key| {
            let frame = zoning.cells.frame(key.grid).unwrap();
            CellBounds::from_points(frame.corners(key.x, key.y)).min.x
        })
        .collect();
    let sizes: Vec<_> = widths
        .iter()
        .map(|&width| CellLotSize {
            profile,
            width,
            depth: 2,
            corner: None,
        })
        .collect();
    zoning.derive_cell_lots(graph, BOUNDS, &sizes, |corners, _| {
        let min = CellBounds::from_points(*corners).min.x;
        let column = starts.iter().position(|start| (start - min).abs() < 0.5);
        columns.is_some_and(|columns| !column.is_some_and(|column| columns.contains(&column)))
    });
}

// The first column of a lot.
fn column(zoning: &ZoningSystem, parcel_id: u64) -> usize {
    let lot = zoning
        .parcel_by_raw_id(parcel_id)
        .unwrap()
        .cell_lot()
        .unwrap();
    let row = front_row(zoning);
    lot.frontage_cells()
        .filter_map(|key| row.iter().position(|&cell| cell == key))
        .min()
        .expect("a lot on the front row")
}

fn occupy_at(zoning: &mut ZoningSystem, at: usize) {
    let id = zoning
        .parcels()
        .iter()
        .map(|parcel| parcel.id().raw())
        .find(|&id| column(zoning, id) == at)
        .unwrap();
    assert!(zoning.occupy_parcel(id, 0));
}

// The residential candidates in the pass's order.
fn spawn_candidates(
    allocator: &BuildingAllocator,
    graph: &RegionGraph,
    zoning: &ZoningSystem,
) -> Vec<DemandSpawnCandidate> {
    let catalog = load_runtime_economy_catalog().expect("runtime economy catalog");
    let terrain = TerrainSystem::new(4, 4);
    let mut road_surface = RoadbedSystem::new(512.0);
    road_surface.compile_dirty(graph);
    allocator
        .collect_demand_spawn_candidates_by_use(
            zoning,
            graph,
            catalog.as_ref(),
            &[],
            BuildingSiteEnvironment {
                road_surface: &road_surface,
                terrain: &terrain,
                parcels: None,
            },
        )
        .residential
}

fn columns(zoning: &ZoningSystem, homes: &[DemandSpawnAction]) -> Vec<usize> {
    homes
        .iter()
        .map(|home| column(zoning, home.parcel_id.raw()))
        .collect()
}

// Rule G's second case: every free lot touching the building is refused (here no legal
// level-one asset resolves there: the 3-wide house does not fit their 2-wide lots), so the
// side's growth starts at its lowest key elsewhere, the run's low end.
#[test]
fn growth_starts_elsewhere_when_every_touching_lot_is_refused() {
    let (graph, mut zoning, profile) = painted_side();
    cut(&graph, &mut zoning, profile, &[2], Some(&[5]));
    occupy_at(&mut zoning, 5);
    cut(&graph, &mut zoning, profile, &[2], Some(&[3, 7]));
    cut(&graph, &mut zoning, profile, &[2, 3], None);
    let touching: Vec<_> = zoning
        .parcels()
        .iter()
        .filter(|parcel| zoning.lot_beside_building(parcel))
        .map(|parcel| column(&zoning, parcel.id().raw()))
        .collect();
    assert_eq!(touching, [3, 7], "two free 2-wide lots touch the building");
    let mut allocator = BuildingAllocator::new();
    let asset = register_test_asset(&mut allocator, "home", ZoneType::Residential);
    let mut manifest = allocator.registry.get(&asset).unwrap().manifest.clone();
    manifest.building.as_mut().unwrap().lot_width_cells = 3;
    allocator.registry.register("test", manifest, String::new());
    let candidates = spawn_candidates(&allocator, &graph, &zoning);
    let order: Vec<_> = candidates
        .iter()
        .map(|candidate| column(&zoning, candidate.action.parcel_id.raw()))
        .collect();
    assert_eq!(order, [0, 9], "only the 3-wide lots take the house");
    let mut optional = Vec::new();
    let homes = select_residential_spawns(&allocator, candidates, 1, &mut optional);
    assert_eq!(columns(&zoning, &homes), [0]);
}

// Rule G's third case: the pass builds more than the touching lots. The key is read once at the
// pass's start, so after the two lots beside the building the rest follow the old order (lot id,
// from the run's low end), not the lot beside a home chosen earlier in the same pass.
#[test]
fn a_pass_building_more_than_the_touching_lots_continues_in_lot_order() {
    let (graph, mut zoning, profile) = painted_side();
    cut(&graph, &mut zoning, profile, &[2], None);
    assert_eq!(zoning.parcels().len(), 6);
    occupy_at(&mut zoning, 8);
    let mut allocator = BuildingAllocator::new();
    register_test_asset(&mut allocator, "home", ZoneType::Residential);
    let candidates = spawn_candidates(&allocator, &graph, &zoning);
    let mut optional = Vec::new();
    // Three six-household homes for 13 households.
    let homes = select_residential_spawns(&allocator, candidates, 13, &mut optional);
    assert_eq!(columns(&zoning, &homes), [6, 10, 0]);
    assert_eq!(columns(&zoning, &optional), [2, 4]);
}

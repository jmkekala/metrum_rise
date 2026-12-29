// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `demand::tests` that other test modules use too.

#[cfg(test)]
use crate::simulation::buildings::allocator::{BuildingAllocator, LandId};
#[cfg(test)]
use crate::simulation::core::config::WorldConfig;
#[cfg(test)]
use crate::simulation::economy::demand::system::DemandSystem;
#[cfg(test)]
use crate::simulation::economy::fiscal::CityFiscalPolicy;
#[cfg(test)]
use crate::simulation::economy::households::HouseholdSystem;
#[cfg(test)]
use crate::simulation::network::graph::RegionGraph;
#[cfg(test)]
use crate::simulation::network::roadbed::RoadbedSystem;
#[cfg(test)]
use crate::simulation::parcels::blocks::{APRON_DEPTH_MM, WorldFrame};
#[cfg(test)]
use crate::simulation::parcels::book::ParcelBook;
#[cfg(test)]
use crate::simulation::parcels::frontage::LineValue;
#[cfg(test)]
use crate::simulation::parcels::land_use::LandUse;
#[cfg(test)]
use crate::simulation::parcels::types::Point;
#[cfg(test)]
use crate::simulation::zoning::{ZoneType, ZoningProfileRegistry};

#[cfg(test)]
// The parcel book of `graph`'s roads, unpainted, made as a load makes it: `parcel_run`'s first
// step, for tests that write their own strokes (`zone_stretch_in`; the allocator's, round
// p12-P1-4).
pub(crate) fn parcel_book(graph: &RegionGraph) -> ParcelBook {
    let mut roadbed = RoadbedSystem::new(512.0);
    roadbed.compile_dirty(graph);
    let world = WorldFrame::of_world(&WorldConfig::default());
    ParcelBook::from_roads(world, graph, &roadbed)
}

#[cfg(test)]
// The Street stroke from `from` to `to` (world millimetres) with `zone_type`'s low land use,
// written through the book's `write_lines` as `SimCore::zone_stretch` writes a stroke on open
// land: the curb of the open street side nearest `from` within the apron's reach, between the
// places of the two points along it, in the side's own direction. The test roads are straight,
// so the places are the points' projections on that curb edge's line.
pub(crate) fn zone_stretch_in(book: &mut ParcelBook, from: Point, to: Point, zone_type: ZoneType) {
    let land_use = low_land_use(zone_type);
    let store = book.store();
    let (street, _) = (store.open_street_near(from, APRON_DEPTH_MM, &mut Vec::new()))
        .expect("an open street side near the stroke");
    let side = store.open_side(street).expect("the street side");
    let k = side.streets.iter().position(|&s| s == street).unwrap();
    let [a, b] = side.edges[k];
    let d = [(b[0] - a[0]) as f64, (b[1] - a[1]) as f64];
    let place = |p: Point| {
        ((p[0] - a[0]) as f64 * d[0] + (p[1] - a[1]) as f64 * d[1]) / (d[0] * d[0] + d[1] * d[1])
    };
    let (lo, hi) = (place(from).min(place(to)), place(from).max(place(to)));
    let at = |t: f64| [a[0] + (t * d[0]).round() as i64, a[1] + (t * d[1]).round() as i64];
    let step = book.write_lines(vec![(LineValue::Land(land_use), vec![at(lo), at(hi)])]);
    assert!(!step.expect("a valid line").added.is_empty(), "the stroke zones");
}

#[cfg(test)]
// The land ids of `book`'s free parcels zoned with `zone_type`'s low land use, by block and
// then the cut's order.
pub(crate) fn free_land(book: &ParcelBook, zone_type: ZoneType) -> Vec<LandId> {
    let land_use = low_land_use(zone_type);
    (book.painted_blocks())
        .flat_map(|(_, block)| block.keys.iter().copied())
        .filter(|&key| book.free_parcel(key).is_some_and(|p| p.land_use == Some(land_use)))
        .map(LandId::free)
        .collect()
}

#[cfg(test)]
// The low-density land use of a zone type, as the test assets declare `density: low`.
pub(crate) fn low_land_use(zone_type: ZoneType) -> LandUse {
    match zone_type {
        ZoneType::Residential => LandUse::ResidentialLow,
        ZoneType::Commercial => LandUse::CommercialLow,
        ZoneType::Industrial => LandUse::IndustrialLow,
        _ => panic!("a Street stroke takes a residential, commercial or industrial land use"),
    }
}

#[cfg(test)]
// `DemandSystem::run_hourly_pass` with the parcel book `parcels` where the planner reads parcels.
pub(crate) fn run_hourly_pass_on(
    demand: &mut DemandSystem,
    allocator: &BuildingAllocator,
    households: &mut HouseholdSystem,
    (graph, profiles, parcels): (&RegionGraph, &ZoningProfileRegistry, &ParcelBook),
    treasury_balance: f64,
) {
    let fiscal_policy = CityFiscalPolicy::from_runtime_tuning(demand.runtime_tuning());
    let terrain = crate::simulation::terrain::TerrainSystem::new(4, 4);
    let mut road_surface = RoadbedSystem::new(512.0);
    road_surface.compile_dirty(graph);
    let mut routing_graph = graph.clone();
    let mut network = crate::simulation::network::TransitNetwork::new();
    network.lane_system.rebuild(&mut routing_graph);
    network.rebuild_cch_and_check(&routing_graph);
    demand.discard_snapshot_front();
    demand.run_planning_hour_for_test(
        allocator,
        households,
        &routing_graph,
        WorldConfig::default().zone_cell_m,
        profiles,
        treasury_balance,
        &fiscal_policy,
        &network,
        &mut crate::simulation::economy::logistics::ShipmentSystem::new(),
        crate::simulation::buildings::allocator::BuildingSiteEnvironment {
            road_surface: &road_surface,
            terrain: &terrain,
            parcels: Some(parcels),
        },
        420,
    );
}

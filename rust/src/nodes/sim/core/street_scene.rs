// SPDX-License-Identifier: GPL-3.0-or-later

//! Street scenes (`TOOLS-54`): a blank 512 m world shaped by a plane, followed-ground street
//! strokes, and assets placed at stations beside a street on the real placement path (a zoned
//! asset on the free parcel a Street stroke of its land use gives there, `PARCEL-12` round
//! p12-F3). The builders
//! of the `TERRAIN-82` hillside fixture, shared by its tests and the `metrum-game` tool so the
//! two cannot drift, and the fixture's assets: the frozen test pack, embedded ([`test_pack`],
//! `TOOLS-57`). The walkers set on its buildings live in [`walkers`], the trucks dispatched
//! between them in [`vehicles`]. Nothing in the game calls this module.

mod test_pack;
mod vehicles;
mod walkers;

pub(crate) use test_pack::{hillside_entries, hillside_setback_entries, town_entries};
#[cfg(test)]
pub(crate) use test_pack::{
    DOORS_PACK, TEST_PACK, doors_entries, frozen_entries, kuopio_rowhouse_2, test_pack_entries,
    test_pack_manifest, town_entries_with_kiosk,
};

#[cfg(test)]
pub(crate) use vehicles::dispatch_truck;
pub(crate) use vehicles::dispatch_load;
pub(crate) use walkers::{
    along_line, door_line, door_walker, drop_off_walker, point_along, yard_places,
};
use super::SimCore;
use super::road_commit::RoadCommitRequest;
use crate::assets::AssetManifest;
use crate::simulation::buildings::allocator::{BuildingAllocator, Site};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::parcels::land_use::LandUse;
use godot::prelude::{Vector2, Vector3};
use std::collections::HashMap;

#[derive(serde::Deserialize)]
struct Kinds {
    assets: Vec<Kind>,
}

#[derive(serde::Deserialize)]
struct Kind {
    pack: String,
    manifest: String,
    bounds: HashMap<String, [[f32; 3]; 2]>,
}

/// The entries of a manifest mirror (`kinds`: `{"assets": [{"pack", "manifest", "bounds"}]}`, the
/// setback test versions' form and `metrum-game`'s mirror files) in its order: pack id, manifest
/// with its parts' imported bounds from the mirror, and no folder. `validate` checks each
/// manifest first.
pub(crate) fn mirrored_entries(
    kinds: &str,
    validate: bool,
) -> Result<Vec<(String, AssetManifest, String)>, String> {
    let kinds: Kinds = serde_json::from_str(kinds).map_err(|e| format!("kinds: {e}"))?;
    let mut entries = Vec::with_capacity(kinds.assets.len());
    for kind in kinds.assets {
        let mut manifest: AssetManifest =
            toml::from_str(&kind.manifest).map_err(|e| format!("kinds: {e}"))?;
        if validate {
            manifest
                .validate()
                .map_err(|e| format!("{}: {e:?}", manifest.asset_id))?;
        }
        for part in &mut manifest.mesh_parts {
            let bounds = kind.bounds.get(&part.name).ok_or_else(|| {
                format!("{}: no bounds for part {}", manifest.asset_id, part.name)
            })?;
            part.imported_bounds = Some(*bounds);
        }
        entries.push((kind.pack, manifest, String::new()));
    }
    Ok(entries)
}

/// Registers `entries` ([`hillside_entries`], [`hillside_setback_entries`]) in their order;
/// returns their qualified ids. The hillside tests' registration.
#[cfg(test)]
pub(crate) fn register_entries(
    core: &mut SimCore,
    entries: Result<Vec<(String, AssetManifest, String)>, String>,
) -> Vec<String> {
    entries
        .unwrap()
        .into_iter()
        .map(|(pack, manifest, dir)| {
            let id = manifest.qualified_id(&pack);
            core.allocator.registry.register(&pack, manifest, dir);
            id
        })
        .collect()
}

/// A core for a scene: the default world configuration, an empty treasury, benchmark mode, no
/// terrain or water edit pending.
pub(crate) fn scene_core() -> SimCore {
    let config = WorldConfig::default();
    SimCore {
        treasury: super::CityTreasury::new(0.0),
        terrain_dirty: false,
        water_dirty: false,
        benchmark_mode: true,
        ..SimCore::new(config)
    }
}

/// A blank 512 m world shaped by `shape`, with money for roads.
pub(crate) fn blank_world(shape: impl Fn(&mut SimCore)) -> SimCore {
    blank_world_of(512.0, shape)
}

/// [`blank_world`] `size_m` metres square (a scene's `world.size`, `ECON-36`'s two districts).
pub(crate) fn blank_world_of(size_m: f32, shape: impl Fn(&mut SimCore)) -> SimCore {
    let mut core = scene_core();
    core.create_blank_world_internal(size_m, size_m, 8.0, 0.0)
        .expect("blank world");
    core.treasury.balance = 1.0e9;
    shape(&mut core);
    core
}

/// Commits one street stroke through `points` (plan), two lanes, following the ground; the
/// commit's refusal otherwise.
pub(crate) fn add_street(core: &mut SimCore, points: &[Vector2]) -> Result<(), String> {
    use crate::simulation::network::road_types::RoadAttributes;
    add_road(core, points, RoadAttributes::DEFAULT)
}

/// [`add_street`] of a road type's `attributes`.
pub(crate) fn add_road(
    core: &mut SimCore,
    points: &[Vector2],
    attributes: crate::simulation::network::road_types::RoadAttributes,
) -> Result<(), String> {
    add_typed_road(core, points, 1, attributes)
}

/// [`add_road`] with `lanes` each way: one for a street, none for a walkway.
pub(crate) fn add_typed_road(
    core: &mut SimCore,
    points: &[Vector2],
    lanes: i32,
    attributes: crate::simulation::network::road_types::RoadAttributes,
) -> Result<(), String> {
    let points = points
        .iter()
        .map(|&p| Vector3::new(p.x, core.get_world_surface_height_internal(p), p.y))
        .collect();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points,
            fwd_lanes: lanes,
            bkw_lanes: lanes,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    if outcome.committed {
        Ok(())
    } else {
        Err(outcome.rejection.to_string())
    }
}

/// A plane through the origin at height 0 climbing `gradient` (rise over run along x and z),
/// over the whole 512 m world.
pub(crate) fn plane(core: &mut SimCore, gradient: Vector2) {
    let grade = gradient.length();
    if grade > 0.0 {
        let dir = gradient / grade;
        core.slope_terrain_internal(
            Vector2::ZERO,
            256.0,
            -dir * 128.0,
            -128.0 * grade,
            dir * 128.0,
            128.0 * grade,
            200.0,
        );
    }
}

// How far off the street's centreline a station's stroke runs, metres: the towns' Street
// strokes (`GrowthScenario::starter_town`, `docs/parcels.md` 19.21).
const STROKE_OFF_M: f32 = 12.0;

/// Places `asset` at the station of side `side` of the straight `edge`: `along_m` metres
/// along it in plan from its middle, the station's point `out_m` from the centreline (default
/// `10 m + half the asset's lot depth`). A zoned kind on parcels (`PARCEL-12` round p12-F3): a
/// Street stroke of its land use across the station ([`zone_station`]), then the asset on the
/// free parcel that holds the station's point ([`place_on_free_parcel`]), or on the joined plot
/// growth gives it over that parcel when its need is wider than one parcel of the stroke (a row
/// house on the houses' cut, [`place_on_free_land`]); an explicit kind
/// through its tool. The building, or the refusal. `asset` must be registered. One stroke and
/// one placement a station.
pub(crate) fn place_kind_at(
    core: &mut SimCore,
    asset: &str,
    edge: usize,
    along_m: f32,
    side: f32,
    out_m: Option<f32>,
) -> Result<usize, String> {
    place_station(core, asset, edge, along_m, side, out_m).1
}

/// [`place_kind_at`], with the key of the free parcel that held the station's point (`None`
/// for an explicit kind, or when the stroke left no free parcel there).
pub(crate) fn place_station(
    core: &mut SimCore,
    asset: &str,
    edge: usize,
    along_m: f32,
    side: f32,
    out_m: Option<f32>,
) -> (Option<u64>, Result<usize, String>) {
    let point = kind_point(core, asset, edge, along_m, side, out_m);
    let Some(land_use) = kind_land_use(core, asset) else {
        return (None, place_explicit(core, asset, point));
    };
    if let Err(why) = zone_station(core, asset, land_use, edge, along_m, side) {
        return (None, Err(why));
    }
    let Some(key) = free_parcel_at(core, point) else {
        return (None, Err("no free parcel holds the station".to_owned()));
    };
    // a need wider than twice the strips' least width cuts the stroke in two or more parcels:
    // the asset takes the joined plot growth gives it over the station's parcel
    let placed = match plot_holding(core, asset, land_use, key) {
        Some(named) => place_on_free_land(core, asset, named, true).map(|(idx, _)| idx),
        None => place_on_free_parcel(core, asset, key),
    };
    (Some(key), placed)
}

// The free parcel that names the plot growth gives `asset` over the free parcel `key`
// (`free_land_plot`, `docs/parcels.md` section 10): `key` itself when the need fits it alone or
// a joined plot it names holds the need, else the first parcel of its block, in the block's
// order, whose joined plot takes `key`. `None` when no plot of the block takes `key` (the
// placement on `key` alone then gives the refusal). `O(p)` plot picks for the block's `p` free
// parcels.
fn plot_holding(core: &SimCore, asset: &str, land_use: LandUse, key: u64) -> Option<u64> {
    use crate::simulation::buildings::allocator::{free_land_plot, parcel_need};
    use crate::simulation::parcels::rect::RectScratch;
    let need = parcel_need(core.allocator.registry.get(asset)?, land_use)?;
    let found = core.parcels.free_parcel(key)?;
    let block = core.parcels.free_block(found.block)?;
    let mut scratch = RectScratch::default();
    let mut takes = |k: u64| {
        free_land_plot(&core.parcels, k, &need, &mut scratch)
            .is_some_and(|plot| plot.parcels.contains(&found.index))
    };
    if takes(key) {
        return Some(key);
    }
    block.keys.iter().copied().find(|&k| k != key && takes(k))
}

// A test asset's manifest made an explicit service building: no zone type, no households, the
// `police` class, which the allocator gives no behaviour of its own (no utility profile, no
// parking lot rules) (`PARCEL-12` round EX).
#[cfg(test)]
pub(crate) fn make_explicit(manifest: &mut AssetManifest) {
    use crate::assets::asset::PlacementMode;
    let building = manifest.building.as_mut().unwrap();
    building.placement_mode = PlacementMode::Explicit;
    building.zone_type = None;
    building.household_capacity = None;
    building.service_class = Some("police".to_owned());
}

// An explicit kind at `point` through its tool (a service building, else an industry one),
// built at once.
pub(crate) fn place_explicit(core: &mut SimCore, asset: &str, point: Vector2) -> Result<usize, String> {
    use crate::simulation::buildings::allocator::ExplicitServicePlacementRejection as R;
    let placed = match core.place_service_building_internal(asset, point.x, point.y) {
        Err(R::NotServiceBuilding) => core.place_industry_building_internal(asset, point.x, point.y),
        other => other,
    }
    .map_err(|e| format!("{e:?}"));
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    if let Ok(idx) = placed {
        core.complete_construction_site(idx);
    }
    placed
}

/// The land use a zoned kind grows on (its zone type and density, low when it states none);
/// `None` for an explicit kind. `asset` must be registered.
pub(crate) fn kind_land_use(core: &SimCore, asset: &str) -> Option<LandUse> {
    let entry = core.allocator.registry.get(asset)?;
    let building = entry.manifest.building.as_ref()?;
    LandUse::of(building.zone_type?, building.density_key().unwrap_or("low"))
}

/// The frontage a station of `asset` takes along its street, metres: a zoned kind's stroke
/// ([`zone_station`]), an explicit kind's lot width. A scene's row of stations spaces them by
/// it. `asset` must be registered.
pub(crate) fn station_width(core: &SimCore, asset: &str) -> f32 {
    match kind_land_use(core, asset) {
        Some(land_use) => stroke_width(core, asset, land_use),
        None => {
            let site = Site::of_asset(core.allocator.registry.get(asset).unwrap());
            site.lot(core.config.zone_cell_m).size()[0]
        }
    }
}

// The length of a station's stroke, metres: see `zone_station`.
fn stroke_width(core: &SimCore, asset: &str, land_use: LandUse) -> f32 {
    use crate::simulation::buildings::allocator::parcel_need;
    let need = parcel_need(core.allocator.registry.get(asset).unwrap(), land_use)
        .map_or(0, |need| need.rect().width);
    (need + STROKE_SLACK_MM).max(land_use.profile_in_force().rect_width) as f32 / 1000.0
}

// What a station's stroke runs past its asset's need, millimetres: the stroke's line lies on the
// curb, a millimetre short of the need without it (round p12-F3, a factory's 55.459 m need on a
// 55.458 m frontage).
const STROKE_SLACK_MM: i64 = 1_000;

/// Zones the Street stroke of a station with `land_use` through the game's line step
/// (`SimCore::zone_stretch`, as the towns zone): on side `side` of `edge`, 12 m off its
/// centreline, centred `along_m` metres from the edge's middle, 1 m longer than the asset's need
/// is wide (`parcel_need`, growth's own) and never shorter than the land use's least parcel
/// frontage (the profile's building rectangle): the strips leave a stretch shorter than twice
/// their least hashed width whole, so the stroke gives one parcel wherever the need is narrower
/// than that. The step's refusal, or that it wrote nothing. `asset` must be registered.
pub(crate) fn zone_station(
    core: &mut SimCore,
    asset: &str,
    land_use: LandUse,
    edge: usize,
    along_m: f32,
    side: f32,
) -> Result<(), String> {
    use crate::simulation::parcels::frontage::LineValue;
    let width = stroke_width(core, asset, land_use);
    let (centre, tangent) = station(core, edge, along_m);
    let outward = Vector2::new(tangent.y, -tangent.x) * side;
    let mid = centre + outward * STROKE_OFF_M;
    let mm = |p: Vector2| {
        [
            (f64::from(p.x) * 1000.0).round() as i64,
            (f64::from(p.y) * 1000.0).round() as i64,
        ]
    };
    let (from, to) = (mid - tangent * (0.5 * width), mid + tangent * (0.5 * width));
    match core.zone_stretch(mm(from), mm(to), LineValue::Land(land_use)) {
        Some(Ok(_)) => Ok(()),
        Some(Err(e)) => Err(format!("stroke: {e:?}")),
        None => Err("stroke: no street side at the station".to_owned()),
    }
}

/// The point [`place_kind_at`] places `asset`'s lot by. `asset` must be registered.
pub(crate) fn kind_point(
    core: &SimCore,
    asset: &str,
    edge: usize,
    along_m: f32,
    side: f32,
    out_m: Option<f32>,
) -> Vector2 {
    kind_frame(core, asset, edge, along_m, side, out_m).0
}

/// [`kind_point`] and the unit direction from the street out to it there.
pub(crate) fn kind_frame(
    core: &SimCore,
    asset: &str,
    edge: usize,
    along_m: f32,
    side: f32,
    out_m: Option<f32>,
) -> (Vector2, Vector2) {
    // The lot of the asset's site, not yet placed (`PARCEL-13` round P13b).
    let site = Site::of_asset(core.allocator.registry.get(asset).unwrap());
    let [_, depth] = site.lot(core.config.zone_cell_m).size();
    let (centre, tangent) = station(core, edge, along_m);
    let out = out_m.unwrap_or(10.0 + depth * 0.5);
    let outward = Vector2::new(tangent.y, -tangent.x) * side;
    (centre + outward * out, outward)
}

// The centreline point `along_m` metres in plan from `edge`'s middle and the unit tangent there.
fn station(core: &SimCore, edge: usize, along_m: f32) -> (Vector2, Vector2) {
    let at = |t| BuildingAllocator::sample_pos_on_edge(&core.region_graph, edge, t);
    // The parameter whose point lies `along_m` from the middle in plan: the parameter follows the
    // road's length in 3D, and its grade is not uniform near the ends.
    let (middle, dir) = (at(0.5), (at(1.0) - at(0.0)).normalized());
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    let mut t = 0.5;
    if along_m != 0.0 {
        for _ in 0..40 {
            t = 0.5 * (lo + hi);
            if (at(t) - middle).dot(dir) < along_m {
                lo = t;
            } else {
                hi = t;
            }
        }
    }
    let tangent = BuildingAllocator::sample_tangent_on_edge(&core.region_graph, edge, t);
    (at(t), tangent)
}

/// Zones the street side of `edge` holding `point` with `land_use` by one
/// Street stroke through the game's line step (`SimCore::zone_stretch`): 12 m off the
/// centreline as the towns' strokes, `length` metres long, centred on the point's foot on the
/// centreline (the nearest of 257 samples), after the road tool's publication (which brings the
/// book up to the roads). Panics when the step finds no street side. The road
/// edit tests' setup (`PARCEL-12` round p12-P1-5).
#[cfg(test)]
pub(crate) fn zone_side_at(
    core: &mut SimCore,
    edge: usize,
    point: Vector2,
    length: f32,
    land_use: LandUse,
) {
    use crate::simulation::parcels::frontage::LineValue;
    // the game's per-frame publication brings the book up to the roads the test laid
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    let graph = &core.region_graph;
    let distance = |t| (BuildingAllocator::sample_pos_on_edge(graph, edge, t) - point).length();
    let t = (0..=256)
        .map(|i| i as f32 / 256.0)
        .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
        .unwrap();
    let foot = BuildingAllocator::sample_pos_on_edge(graph, edge, t);
    let tangent = BuildingAllocator::sample_tangent_on_edge(graph, edge, t);
    let mid = foot + (point - foot).normalized() * STROKE_OFF_M;
    let mm = |p: Vector2| {
        [
            (f64::from(p.x) * 1000.0).round() as i64,
            (f64::from(p.y) * 1000.0).round() as i64,
        ]
    };
    let (from, to) = (mid - tangent * (0.5 * length), mid + tangent * (0.5 * length));
    let written = core.zone_stretch(mm(from), mm(to), LineValue::Land(land_use));
    assert!(matches!(written, Some(Ok(_))), "the side's stroke: {written:?}");
}

/// `asset` (zoned, registered) built on a built parcel fronting `edge` at `point`: one station's
/// Street stroke of its land use ([`zone_side_at`], [`station_width`] long) and the
/// asset on the free parcel holding `point` ([`place_on_free_parcel`]). The building's index and
/// its built parcel's id. Panics on a refusal or when the building fronts another road. The road
/// edit tests' setup (`PARCEL-12` round p12-P1-5).
#[cfg(test)]
pub(crate) fn built_house_at(
    core: &mut SimCore,
    asset: &str,
    edge: usize,
    point: Vector2,
) -> (usize, u64) {
    use crate::simulation::buildings::allocator::LandKind;
    let land_use = kind_land_use(core, asset).expect("a zoned asset");
    zone_side_at(core, edge, point, station_width(core, asset), land_use);
    let key = free_parcel_at(core, point).expect("a free parcel holds the point");
    let index = place_on_free_parcel(core, asset, key).expect("the building on its parcel");
    let building = &core.allocator.buildings[index];
    assert_eq!(building.edge_idx, edge, "the parcel fronts the intended road");
    let LandKind::Built(id) = building.parcel_id.kind() else {
        panic!("a building on a built parcel");
    };
    (index, id)
}

/// The free parcel of a painted block that holds the world point `point` (metres), by its key
/// (`PARCEL-08` round G3: the agent tools name an exact plot by a point in it). `O(k (log B +
/// p v))` for the `k` painted blocks of the point's world cell, their `p` free parcels of `v`
/// vertices. Adopts the book first.
pub(crate) fn free_parcel_at(core: &mut SimCore, point: Vector2) -> Option<u64> {
    use crate::simulation::parcels::geom::{Place, point_in_polygon};
    core.adopt_book_and_seal_take();
    let book = &core.parcels;
    let at = [
        (f64::from(point.x) * 1000.0).round() as i64,
        (f64::from(point.y) * 1000.0).round() as i64,
    ];
    let mut keys = Vec::new();
    book.painted_blocks_in_chunk(book.world().cell_of(at), &mut keys);
    keys.into_iter().find_map(|block| {
        let free = book.free_block(block)?;
        (free.free_parcels().iter().zip(&free.keys)).find_map(|(parcel, &key)| {
            let world = book.to_world(block, &parcel.polygon)?;
            (point_in_polygon(&world, at) != Place::Outside).then_some(key)
        })
    })
}

/// Places `asset` on the free parcel `key` exactly (`PARCEL-08` round G3), through the
/// placement growth uses: the plot of that one parcel with the land use painted at it, the slot
/// with every check of `resolve_parcel_slot`, then `place_on_parcel`, the applicant seed the
/// parcel's key; built, so its lot has its bays. The building, or the refusal: no such free
/// parcel, not zoned, or the slot's reason. The book's `free_parcel_to_build` and the slot's
/// bounds. The scenario tests' and the street scenes' call ([`place_kind_at`]); the agent
/// tools' `place_parcel` calls [`place_on_free_land`].
pub(crate) fn place_on_free_parcel(
    core: &mut SimCore,
    asset: &str,
    key: u64,
) -> Result<usize, String> {
    place_on_free_land(core, asset, key, false).map(|(idx, _)| idx)
}

/// A family of two adults moves into every free household place of every home (`ECON-36`'s
/// two-district scene): a street scene has no border, so no household arrives by the game's
/// admission. Each family is admitted as an immigrant one is, its two members housed at the
/// door at once. The families moved in. O(homes + families).
pub(crate) fn move_in(core: &mut SimCore) -> usize {
    use crate::simulation::economy::agents::HouseholdAgeComposition;
    let mut families = 0;
    for home in 0..core.allocator.buildings.len() {
        let Some(door) = core.allocator.entrances.get(home).map(|entrance| entrance.door_pos)
        else {
            continue;
        };
        while core.allocator.buildings[home].occupancy < core.allocator.household_capacity(home) {
            core.allocator.claim_vacancy(home);
            let household = core.households.admit_immigrant_household(
                core.demand.runtime_catalog(),
                core.demand.runtime_tuning(),
                home,
                2,
                HouseholdAgeComposition {
                    adult_count: 2,
                    ..Default::default()
                },
            );
            for _ in 0..2 {
                let agent = core.agents.spawn_housed_agent(home, door.x, door.y);
                core.agents.assign_household_id(agent, household);
            }
            families += 1;
        }
    }
    core.publish_parking_households();
    families
}

/// Leaves the first `families` households without food and money and gives every grocery
/// `shelf` units to sell (`ECON-62`'s scenes of a line for food aid). O(households + buildings).
pub(crate) fn run_out_of_food(core: &mut SimCore, families: usize, shelf: f32) -> usize {
    use crate::simulation::economy::definitions::HOUSEHOLD_SUPPLY_RESOURCE_ID;
    let catalog = core.demand.runtime_catalog();
    if let Some(supplies) = catalog.resource_runtime_id_for_id(HOUSEHOLD_SUPPLY_RESOURCE_ID) {
        for store in &mut core.allocator.buildings {
            let sells = catalog
                .profile_by_runtime_id(store.economy_profile_runtime_id)
                .is_some_and(|profile| profile.output_port(supplies).is_some());
            if sells {
                store.add_inventory_units(supplies, shelf);
            }
        }
    }
    let poor = core.households.households.iter_mut().take(families);
    poor.map(|household| {
        household.budget = 0.0;
        household.stock = 0.0;
        household.stock_days = 0.0;
    })
    .count()
}

/// Fills the zoned free land with buildings through growth's own execution (`PARCEL-42`,
/// `docs/parcels.md` 20.33; the agent tools' `grow_full`): pass after pass, each zoned free
/// parcel takes one of the assets whose placement stands on it now (the lot query's verdicts,
/// `lot_causes`; which one by the parcel's key hashed), placed as a queued spawn is at its minute
/// (`execute_parcel_spawn`: the plot its need takes, a joined plot or a lot at a landing
/// included) and built at once, until a pass places nothing. No demand is asked, so the result
/// is the land's capacity under today's rules, not a played town. The buildings placed and the
/// passes run. A pass costs the lot query's `O(F x A)` placements and one execution a building.
pub(crate) fn grow_full(core: &mut SimCore) -> (usize, usize) {
    use crate::simulation::buildings::allocator::{BuildingSiteEnvironment, LandId};
    use crate::simulation::economy::demand::DemandSpawnAction;
    use crate::simulation::parcels::hash::mix;
    let (mut placed, mut passes) = (0usize, 0usize);
    // a bound for a book that never settles; a town is full after a handful of passes
    while passes < 64 {
        passes += 1;
        core.adopt_book_and_seal_take();
        let picks: Vec<(u64, String)> = {
            let env = BuildingSiteEnvironment {
                road_surface: &core.transit_network.roadbed,
                terrain: &core.heightmap,
                parcels: (!core.parcels.in_job()).then_some(&core.parcels),
            };
            let catalog = core.demand.runtime_catalog();
            let (verdicts, causes) =
                core.allocator.lot_causes(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, catalog, env);
            // the free land's rows follow the cell lots', a parcel's rows side by side
            let free = &verdicts[verdicts.len() - causes.len()..];
            (free.chunk_by(|a, b| a.parcel == b.parcel))
                .filter_map(|rows| {
                    let stands: Vec<&str> = (rows.iter())
                        .filter(|row| row.refusal.is_none())
                        .map(|row| row.asset.as_str())
                        .collect();
                    let key = rows[0].parcel;
                    let pick = stands.get((mix(key) % stands.len().max(1) as u64) as usize)?;
                    Some((key, pick.to_string()))
                })
                .collect()
        };
        let before = placed;
        for (key, asset) in picks {
            core.adopt_book_and_seal_take();
            if core.parcels.free_parcel(key).is_none() {
                continue;
            }
            let action = DemandSpawnAction {
                parcel_id: LandId::free(key),
                asset_id: asset,
            };
            placed += usize::from(spawn_built(core, &action));
        }
        if placed == before {
            break;
        }
    }
    core.adopt_book_and_seal_take();
    (placed, passes)
}

// Places the queued spawn `action` as growth does at its minute (`execute_parcel_spawn`) and
// builds it at once. Whether it was placed.
fn spawn_built(core: &mut SimCore, action: &crate::simulation::economy::demand::DemandSpawnAction) -> bool {
    core.adopt_book_and_seal_take();
    let result = core.allocator.execute_parcel_spawn(
        &mut core.parcels,
        action,
        Some(action.parcel_id.raw()),
        core.config.zone_cell_m,
        &core.zone_profiles,
        &core.region_graph,
        &core.transit_network.roadbed,
        &core.heightmap,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    let Ok(idx) = result else {
        return false;
    };
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    core.complete_construction_site(idx);
    true
}

/// Fills the zoned free land as growth's own hours do (`PARCEL-86`, `docs/parcels.md` 20.34;
/// the agent tools' `grow_scan`): hour after hour the scan of the free land for every zone
/// (`collect_demand_spawn_candidates_from_assets`: each land's one candidate by growth's
/// selection key, joined plots by its own rules), every candidate placed in the scan's order as
/// a queued spawn is at its minute and built at once, until an hour places nothing. No demand is
/// asked, so the buildings are the mix the land gives, where [`grow_full`] picks among the
/// standing assets itself. The buildings placed and the hours run. An hour costs one scan and
/// one execution a candidate.
pub(crate) fn grow_scan(core: &mut SimCore) -> (usize, usize) {
    use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
    let catalog = core.demand.shared_runtime_catalog();
    let assets =
        (core.allocator).collect_spawn_asset_candidates_by_profile(&core.zone_profiles, &catalog);
    let (mut placed, mut hours) = (0usize, 0usize);
    // the bound of `grow_full`, for a book that never settles
    while hours < 64 {
        hours += 1;
        core.adopt_book_and_seal_take();
        let env = BuildingSiteEnvironment {
            road_surface: &core.transit_network.roadbed,
            terrain: &core.heightmap,
            parcels: (!core.parcels.in_job()).then_some(&core.parcels),
        };
        let found = core.allocator.collect_demand_spawn_candidates_from_assets(
            core.config.zone_cell_m,
            &core.zone_profiles,
            &core.region_graph,
            &catalog,
            &[],
            env,
            &assets,
            None,
        );
        let before = placed;
        for candidate in (found.residential.iter()).chain(&found.commercial).chain(&found.industrial) {
            placed += usize::from(spawn_built(core, &candidate.action));
        }
        if placed == before {
            break;
        }
    }
    core.adopt_book_and_seal_take();
    (placed, hours)
}

/// [`place_on_free_parcel`], or with `joined` on the plot growth gives `asset` at the free
/// parcel `key` (`free_land_plot`, `docs/parcels.md` section 19.21): that parcel when the
/// asset's need fits it at its frontage, else the joined plot of section 10 that the picking
/// rule gives the need in its block, when that plot's first parcel is `key` (the agent tools'
/// joined plot, round X2). The building and how many free parcels its plot took; the refusal
/// `no plot` when neither holds the need. The cost of `free_land_plot` beside
/// [`place_on_free_parcel`]'s.
pub(crate) fn place_on_free_land(
    core: &mut SimCore,
    asset: &str,
    key: u64,
    joined: bool,
) -> Result<(usize, usize), String> {
    use crate::simulation::buildings::allocator::free_land_plot;
    use crate::simulation::parcels::rect::RectScratch;
    core.adopt_book_and_seal_take();
    let plot = if joined {
        let land_use = (core.parcels.free_parcel(key))
            .and_then(|found| found.land_use)
            .ok_or_else(|| format!("no zoned free parcel {key:#x}"))?;
        // the land use's need, as growth asks it: a recipe's rectangle on a land use with one
        // (round P13r2: the authored need's joined plot may not hold the recipe rectangle)
        use crate::simulation::buildings::allocator::parcel_need;
        let need = (core.allocator.registry.get(asset))
            .and_then(|entry| parcel_need(entry, land_use))
            .ok_or_else(|| format!("no plot need for {asset}"))?;
        free_land_plot(&core.parcels, key, &need, &mut RectScratch::default()).ok_or("no plot")?
    } else {
        (core.parcels.free_parcel_to_build(key))
            .ok_or_else(|| format!("no zoned free parcel {key:#x}"))?
    };
    let taken = plot.parcels.len();
    let block = (core.parcels.block(plot.block))
        .ok_or("the parcel's block is gone")?
        .clone();
    let slot = core
        .allocator
        .resolve_parcel_slot(
            asset,
            &plot,
            &block,
            core.config.zone_cell_m,
            &core.zone_profiles,
            &core.region_graph,
            &core.transit_network.roadbed,
            &core.heightmap,
            core.demand.runtime_catalog(),
        )
        .map_err(|e| format!("{e:?}"))?;
    let idx = core.allocator.place_on_parcel(
        &mut core.parcels,
        slot,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    core.complete_construction_site(idx);
    core.adopt_book_and_seal_take();
    Ok((idx, taken))
}

#[cfg(test)]
mod tests {
    use super::*;

    // `PARCEL-12` round p12-F3: a row house's need (40.8 m) is wider than one parcel of the
    // houses' cut, so its station's stroke is cut in two; the scene builds it on the joined plot
    // growth gives it over the station's parcel, on the 8 % street of `metrum-game`'s test.
    #[test]
    fn a_need_wider_than_one_parcel_builds_on_the_joined_plot() {
        let mut core = blank_world(|c| plane(c, Vector2::new(0.08, 0.0)));
        add_street(&mut core, &[Vector2::new(-100.0, 0.0), Vector2::new(100.0, 0.0)]).unwrap();
        let ids = register_entries(&mut core, hillside_setback_entries());
        let row_house = ids.iter().find(|id| id.ends_with("residential.rowhouse_1")).unwrap();
        let (key, placed) = place_station(&mut core, row_house, 0, 0.0, -1.0, None);
        assert!(key.is_some(), "a free parcel holds the station");
        let idx = placed.expect("the row house builds");
        assert_eq!(&core.allocator.buildings[idx].asset_id, row_house);
    }
}

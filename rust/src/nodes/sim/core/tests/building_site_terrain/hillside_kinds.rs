// SPDX-License-Identifier: GPL-3.0-or-later

//! The `TERRAIN-82` hillside fixture: one asset of every shipped kind (copies of the Kuopio and
//! parking packs' manifests with their LOD0 bounds, `hillside-kinds.json`) and a corner variant,
//! on the real placement path, on streets flat and climbing 4, 8, 12 and 25 %, each level and
//! 10 % across, on both sides; the corner variant on a T whose side street climbs those grades.
//! Every accepted site meets its road within 1:2: its ramps keep every ruling that meets a road
//! (the 1:2 rule dropped none) and none longer than 10 cm is steeper, no wall face from its own
//! seams stands taller than 5 cm at a road's edge (a touch), and every bay's parked pose
//! stands within 12 degrees. Each kind builds on the streets it fits and on none steeper; the
//! verdict matrix is printed.

use super::ramps::{straight, street_on};
use super::*;
use crate::simulation::buildings::allocator::resolve_ramps_unruled;
use crate::simulation::parking::PlaceSource;
use crate::simulation::terrain::graded::{Level, TileKey, WallFace, bake_tiles};
use crate::simulation::zoning::profiles::ZoneDensity;
use std::collections::HashMap;

// A wall face at least this tall is reported.
const WALL_M: f32 = 0.01;
// The touch distance of the road rule, metres: a road point nearer the pad than this meets it
// within 1:2 of this distance, 5 cm, so a wall face from the pad's own seams there is no
// taller (bar: none taller) and a ruling that short falls at most that.
const TOUCH_M: f32 = 0.1;
const SLACK_M: f32 = 0.5 * TOUCH_M;
// The steepest parked pose allowed, degrees.
const TILT_DEG: f32 = 12.0;
// The grades the streets climb.
pub(super) const CLIMBS: [f32; 5] = [0.0, 0.04, 0.08, 0.12, 0.25];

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

// Registers every kind of the fixture, in its order; returns their qualified ids.
pub(super) fn register_kinds(core: &mut SimCore) -> Vec<String> {
    let kinds: Kinds = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/hillside-kinds.json"
    )))
    .unwrap();
    kinds
        .assets
        .into_iter()
        .map(|kind| {
            let mut manifest: AssetManifest = toml::from_str(&kind.manifest).unwrap();
            for part in &mut manifest.mesh_parts {
                part.imported_bounds = Some(kind.bounds[&part.name]);
            }
            let id = manifest.qualified_id(&kind.pack);
            core.allocator
                .registry
                .register(&kind.pack, manifest, String::new());
            id
        })
        .collect()
}

// The barber's corner variants (`ZONE-15`): its side street on either hand.
fn register_corner_barbers(core: &mut SimCore) -> Vec<String> {
    let kinds: Kinds = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../benchmarks/fixtures/kuopio-terrain/hillside-kinds.json"
    )))
    .unwrap();
    let barber = kinds
        .assets
        .iter()
        .find(|kind| kind.manifest.contains("\"building.commercial.barber_1\""))
        .unwrap();
    [crate::assets::CornerSide::Right, crate::assets::CornerSide::Left]
        .into_iter()
        .map(|hand| {
            let mut manifest: AssetManifest = toml::from_str(&barber.manifest).unwrap();
            for part in &mut manifest.mesh_parts {
                part.imported_bounds = Some(barber.bounds[&part.name]);
            }
            manifest.asset_id = format!("building.commercial.barber_1_corner_{hand:?}");
            manifest.building.as_mut().unwrap().corner_side = Some(hand);
            let id = manifest.qualified_id(&barber.pack);
            core.allocator
                .registry
                .register(&barber.pack, manifest, String::new());
            id
        })
        .collect()
}

// Places `asset` on side `side` of edge 0 at its middle: a zoned kind on a lot of its size and
// profile, an explicit one through its tool. The building, or the refusal.
pub(super) fn place_kind(core: &mut SimCore, asset: &str, side: f32) -> Result<usize, String> {
    place_kind_at(core, asset, 0, 0.0, side, None)
}

// [`place_kind`] on side `side` of the straight `edge`, its lot's centre `along_m` metres along
// it in plan from its middle, the lot's point `out_m` from the centreline (default `10 m + half
// the lot's depth`) (`TERRAIN-83`: rows of lots side by side, lots back to back).
pub(super) fn place_kind_at(
    core: &mut SimCore,
    asset: &str,
    edge: usize,
    along_m: f32,
    side: f32,
    out_m: Option<f32>,
) -> Result<usize, String> {
    let point = kind_point(core, asset, edge, along_m, side, out_m);
    let placed = if let Some(parcel) = kind_lot(core, asset, point)? {
        let catalog = load_runtime_economy_catalog().unwrap();
        core.allocator
            .execute_demand_spawn_action(
                &DemandSpawnAction {
                    parcel_id: parcel,
                    asset_id: asset.to_owned(),
                },
                &mut core.zoning,
                &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
                &catalog,
                core.demand.runtime_tuning(),
            )
            .map_err(|e| format!("{e:?}"))
    } else {
        use crate::simulation::buildings::allocator::ExplicitServicePlacementRejection as R;
        match core.place_service_building_internal(asset, point.x, point.y) {
            Err(R::NotServiceBuilding) => {
                core.place_industry_building_internal(asset, point.x, point.y)
            }
            other => other,
        }
        .map_err(|e| format!("{e:?}"))
    };
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    core.publish_pending_building_site_changes();
    if let Ok(idx) = placed {
        // Built, so its lot has its bays.
        core.complete_construction_site(idx);
    }
    placed
}

// The point [`place_kind_at`] places `asset`'s lot by.
pub(super) fn kind_point(
    core: &SimCore,
    asset: &str,
    edge: usize,
    along_m: f32,
    side: f32,
    out_m: Option<f32>,
) -> Vector2 {
    let building = core.allocator.registry.get(asset).unwrap().manifest.building.clone().unwrap();
    let depth = building.lot_depth_cells as f32 * core.config.zone_cell_m;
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
    let out = out_m.unwrap_or(10.0 + depth * 0.5);
    at(t) + Vector2::new(tangent.y, -tangent.x) * side * out
}

// A zoned kind's lot of its size and profile at `point`, its raw parcel id; `None` for an
// explicit kind, which its tool places.
pub(super) fn kind_lot(
    core: &mut SimCore,
    asset: &str,
    point: Vector2,
) -> Result<Option<u64>, String> {
    let building = core.allocator.registry.get(asset).unwrap().manifest.building.clone().unwrap();
    let Some(zone) = building.zone_type else {
        return Ok(None);
    };
    let width = building.lot_width_cells as f32 * core.config.zone_cell_m;
    let depth = building.lot_depth_cells as f32 * core.config.zone_cell_m;
    let zone = crate::simulation::buildings::allocator::zone_class_to_zone_type(zone);
    let density = match building.density_key() {
        Some("medium") => ZoneDensity::Medium,
        Some("high") => ZoneDensity::High,
        _ => ZoneDensity::Low,
    };
    let profile = core
        .zoning
        .profiles
        .runtime_id_for_zone_density(zone, density)
        .unwrap();
    core.zoning
        .place_or_rezone_parcel_at(point.x, point.y, profile, width, depth, &core.region_graph)
        .map(|parcel| Some(parcel.raw()))
        .map_err(|e| format!("lot: {e:?}"))
}

// The GL0 tiles about the box `[min_x, min_z, max_x, max_z]` grown by 16 m.
pub(super) fn tiles_about(b: [f32; 4]) -> Vec<TileKey> {
    let (a, c) = (
        TileKey::at(f64::from(b[0]) - 16.0, f64::from(b[1]) - 16.0),
        TileKey::at(f64::from(b[2]) + 16.0, f64::from(b[3]) + 16.0),
    );
    (a.x..=c.x)
        .flat_map(|x| (a.z..=c.z).map(move |z| TileKey { x, z }))
        .collect()
}

// Each wall face of `tiles` at their finest level, by tile and ends, with its height.
pub(super) fn walls(core: &mut SimCore, tiles: &[TileKey]) -> HashMap<(i32, i32, [u32; 4]), f32> {
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let mut payload = Vec::new();
    bake_tiles(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        tiles,
        Level::Gl0,
        &mut payload,
    )
    .expect("bake");
    let mut out = HashMap::new();
    for (tile, payload) in tiles.iter().zip(&payload) {
        for &WallFace { a, b, bottom, top } in &payload.walls {
            let height = (top[0] - bottom[0]).max(top[1] - bottom[1]);
            out.insert(
                (tile.x, tile.z, [a[0], a[1], b[0], b[1]].map(f32::to_bits)),
                height,
            );
        }
    }
    out
}

// The walls `site` raised: faces at least `WALL_M` tall that `before` lacked or held lower.
pub(super) fn own_walls(
    before: &HashMap<(i32, i32, [u32; 4]), f32>,
    after: &HashMap<(i32, i32, [u32; 4]), f32>,
) -> (usize, f32) {
    after
        .iter()
        .filter(|&(key, &height)| {
            height >= WALL_M && before.get(key).is_none_or(|&old| height > old + WALL_M)
        })
        .fold((0, 0.0f32), |(n, worst), (_, &h)| (n + 1, worst.max(h)))
}

// One accepted site's measures: its ramps' steepest ruling (fall over run), whether the 1:2
// rule dropped a ruling, and its bays' steepest parked pose in degrees, with how many bays.
pub(super) fn measure_site(core: &mut SimCore, idx: usize) -> (f32, bool, f32, usize) {
    for _ in 0..16 {
        core.build_snapshot();
        if !core.parking.has_paint_dirty() && !core.lot_edges.has_dirty() {
            break;
        }
    }
    let site = &core.allocator.building_sites[idx];
    let roadbed = &core.transit_network.roadbed;
    let dropped = resolve_ramps_unruled(site.ramp_inputs(), roadbed) != site.ramps;
    let mut steepest = 0.0f32;
    for ruling in site.ramps.iter().flat_map(|ramp| ramp.rulings) {
        let run = ruling.pad.distance_to(ruling.road);
        let fall = (ruling.road_height_m - site.support_height_m).abs();
        assert!(fall <= 0.5 * run.max(TOUCH_M) + 0.002, "a ruling falls {fall} m over {run} m");
        if run > TOUCH_M {
            steepest = steepest.max(fall / run);
        }
    }
    let handle = core.allocator.building_handles.handle(idx).to_bits();
    let mut tilt = 0.0f32;
    let mut bays = 0;
    for (source, position, heading) in core.parking.every_place() {
        let owner = match source {
            PlaceSource::Building { building, .. } | PlaceSource::Dock { building, .. } => building,
            PlaceSource::Kerb { .. } => continue,
        };
        if owner != handle {
            continue;
        }
        let pose = core.parked_ground_pose(0, source, position, heading);
        let up = Vector3::new(pose[1], pose[5], pose[9]);
        tilt = tilt.max((up.y / up.length()).clamp(-1.0, 1.0).acos().to_degrees());
        bays += 1;
    }
    (steepest, dropped, tilt, bays)
}

// One placement's verdict and measures, asserted for an accepted site.
fn judge(
    core: &mut SimCore,
    label: &str,
    placed: Result<usize, String>,
    tiles: &[TileKey],
    before: &mut HashMap<(i32, i32, [u32; 4]), f32>,
) -> bool {
    let idx = match placed {
        Ok(idx) => idx,
        Err(reason) => {
            eprintln!("TERRAIN-82 hillside {label}: refused {reason}");
            return false;
        }
    };
    let (steepest, dropped, tilt, bays) = measure_site(core, idx);
    let after = walls(core, tiles);
    let (walls, tallest) = own_walls(before, &after);
    eprintln!(
        "TERRAIN-82 hillside {label}: built, support {:.2}, steepest ruling {:.1} %, {walls} own \
         wall faces over 1 cm (tallest {tallest:.3} m), {bays} bays, steepest pose {tilt:.1} deg",
        core.allocator.buildings[idx].support_height_m,
        steepest * 100.0
    );
    assert!(!dropped, "{label}: the 1:2 rule dropped a ruling the site's ramps meet");
    assert!(tallest <= SLACK_M + 0.001, "{label}: {walls} own wall faces, tallest {tallest:.3} m");
    assert!(tilt <= TILT_DEG, "{label}: a parked pose tilts {tilt:.1} degrees");
    *before = after;
    true
}

// A plane through the origin at height 0 climbing `gradient` (rise over run along x and z),
// over the whole 512 m world.
pub(super) fn plane(core: &mut SimCore, gradient: Vector2) {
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

// A street through the origin along x on a plane climbing `climb` along it and `across` across.
pub(super) fn hillside_street(climb: f32, across: f32) -> SimCore {
    street_on(|c| plane(c, Vector2::new(climb, across)), &straight(0.0))
}

#[test]
fn every_kind_meets_its_street_within_one_in_two() {
    let mut matrix: Vec<(String, f32, f32, f32, bool)> = Vec::new();
    let ids = register_kinds(&mut test_core());
    for across in [0.0, 0.1] {
        for climb in CLIMBS {
            {
                let core = hillside_street(climb, across);
                let h = |x: f32| core.transit_network.roadbed.height_at(x, 0.0).unwrap();
                let grade = (h(30.0) - h(-30.0)) / 60.0;
                eprintln!(
                    "TERRAIN-82 street climb {climb} across {across}: the road climbs {:.1} %",
                    grade * 100.0
                );
                assert!((grade - climb).abs() < 0.01, "the street climbs {grade}");
            }
            for asset in &ids {
                let mut core = hillside_street(climb, across);
                register_kinds(&mut core);
                let tiles = tiles_about([-60.0, -70.0, 60.0, 70.0]);
                let mut before = walls(&mut core, &tiles);
                for side in [1.0, -1.0] {
                    let label = format!(
                        "climb {:.0} % across {:.0} % side {side:+} {asset}",
                        climb * 100.0,
                        across * 100.0
                    );
                    let placed = place_kind(&mut core, asset, side);
                    let built = judge(&mut core, &label, placed, &tiles, &mut before);
                    matrix.push((asset.clone(), climb, across, side, built));
                }
            }
        }
    }
    for (asset, climb, across, side, built) in &matrix {
        eprintln!("TERRAIN-82 matrix {asset} climb {climb} across {across} side {side}: {built}");
    }
    // Each kind builds on both sides of the streets up to the steepest it fits (its whole front
    // falling about 2 m at most, within the strip's 1:2), level and 10 % across, and on none
    // steeper: the house and the kiosk, whose pads meet the strip only along a drive or a narrow
    // front, on every street; the farm, the 60 m food factory and the 90 m power plant only on
    // the flat.
    let steepest = |asset: &str| match asset.rsplit(':').next().unwrap() {
        "building.residential.house_1" | "building.commercial.kiosk_1" => 0.25,
        "building.commercial.barber_1" => 0.12,
        "building.industrial.food_processing_factory_1"
        | "building.power.power_plant_1"
        | "building.agricultural.grain_farm_1" => 0.0,
        _ => 0.04,
    };
    for (asset, climb, across, side, built) in &matrix {
        assert_eq!(
            *built,
            *climb <= steepest(asset),
            "{asset} climb {climb} across {across} side {side}"
        );
    }
}

// The corner variants on a T across a slope: the main street level along x, the side street
// climbing the slope from it, corner lots painted on both corners (`ZONE-15`).
#[test]
fn corner_variants_meet_both_streets_within_one_in_two() {
    use crate::simulation::buildings::allocator::BuildingSiteEnvironment;
    use crate::simulation::zoning::cells::CellSelectionShape;
    for climb in CLIMBS {
        let mut core = test_core();
        core.benchmark_mode = false;
        core.treasury.balance = 1.0e9;
        core.create_blank_world_internal(512.0, 512.0, 8.0, 0.0)
            .expect("blank world");
        plane(&mut core, Vector2::new(0.0, climb));
        register_corner_barbers(&mut core);
        for ends in [
            [Vector2::new(-150.0, 0.0), Vector2::new(150.0, 0.0)],
            [Vector2::new(0.0, -70.0), Vector2::new(0.0, 0.0)],
        ] {
            let points: Vec<_> = ends
                .iter()
                .map(|&p| Vector3::new(p.x, core.get_world_surface_height_internal(p), p.y))
                .collect();
            crate::nodes::sim::core::tests::graded_stage::commit(&mut core, &points, None);
            core.adopt_pending_cell_lots();
        }
        let tiles = tiles_about([-40.0, -50.0, 40.0, 10.0]);
        let mut before = walls(&mut core, &tiles);
        let cell_m = f64::from(core.config.zone_cell_m);
        let path = [
            glam::DVec2::new(-60.0, -(5.0 + cell_m)),
            glam::DVec2::new(60.0, -(5.0 + cell_m)),
        ];
        let brush = CellSelectionShape::Brush {
            radius_m: 0.6 * cell_m,
        };
        let commercial = core
            .zoning
            .profiles
            .runtime_id_for_zone_density(
                crate::simulation::zoning::ZoneType::Commercial,
                ZoneDensity::Low,
            )
            .unwrap();
        let selection = core.preview_cell_selection_internal(brush, &path);
        assert!(core.apply_cell_selection_internal(&selection, commercial));
        core.prepare_cell_lots_internal();
        let candidates = core.allocator.collect_demand_spawn_candidates_by_use(
            &core.zoning,
            &core.region_graph,
            core.demand.runtime_catalog(),
            &[],
            BuildingSiteEnvironment {
                road_surface: &core.transit_network.roadbed,
                terrain: &core.heightmap,
            },
        );
        let mut built = 0;
        for candidate in &candidates.commercial {
            let placed = core
                .allocator
                .execute_demand_spawn_action(
                    &candidate.action,
                    &mut core.zoning,
                    &core.region_graph,
                    &core.transit_network.roadbed,
                    &core.heightmap,
                    core.demand.runtime_catalog(),
                    core.demand.runtime_tuning(),
                )
                .map_err(|e| format!("{e:?}"));
            core.rebuild_building_entrances_internal();
            core.prepare_site_queries();
            core.publish_pending_building_site_changes();
            if let Ok(idx) = placed {
                core.complete_construction_site(idx);
            }
            let label = format!(
                "corner, side street climbing {:.0} %, parcel {} {}",
                climb * 100.0,
                candidate.action.parcel_id,
                candidate.action.asset_id
            );
            built += usize::from(judge(&mut core, &label, placed, &tiles, &mut before));
        }
        eprintln!(
            "TERRAIN-82 corner, side street climbing {:.0} %: {built} built of {} candidates",
            climb * 100.0,
            candidates.commercial.len()
        );
        if climb == 0.0 {
            assert!(built >= 2, "a corner barber on each corner of the flat T");
        }
    }
}

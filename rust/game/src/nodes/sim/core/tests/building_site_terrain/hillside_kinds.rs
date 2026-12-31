// SPDX-License-Identifier: GPL-3.0-or-later

//! The `TERRAIN-82` hillside fixture: one asset of every shipped kind (the frozen test pack's
//! Kuopio assets and the bundled small parking lot, with their LOD0 bounds, `TOOLS-57`) and a
//! corner variant,
//! on the real placement path, on streets flat and climbing 4, 8, 12 and 25 %, each level and
//! 10 % across, on both sides; the corner variant on a T whose side street climbs those grades.
//! Every accepted site meets its road within 1:2: its ramps keep every ruling that meets a road
//! (the 1:2 rule dropped none) and none longer than 10 cm is steeper, no wall face from its own
//! seams stands taller than 5 cm at a road's edge (a touch), and every bay's parked pose
//! stands within 12 degrees. Each kind builds on the streets it fits and on none steeper; the
//! verdict matrix is printed.

use super::ramps_fixtures::{road_on, straight};
use crate::nodes::sim::core::tests::road_gravel_fixtures::{attributes_of, gravel};
use crate::simulation::network::road_types::RoadAttributes;
use super::*;
// The fixture's builders, shared with the `metrum-game` tool (`TOOLS-54`).
pub(super) use crate::nodes::sim::core::street_scene::plane;
use crate::nodes::sim::core::street_scene::register_entries;
use crate::assets::test_pack::{frozen_entries, town_entries};
use crate::assets::{SiteSurfaceEdge, SiteSurfaceMaterial};
use crate::simulation::buildings::allocator::{BuildingSiteSurfaceClient, edging};
use crate::simulation::terrain::graded::site_fixtures::assert_paving_partitions;
use crate::simulation::terrain::graded::{Level, TileKey, bake_tiles};
use std::collections::HashMap;
use super::hillside_kinds_fixtures::{
    CLIMBS, TOUCH_M, hillside_street, measure_site, own_walls, place_kind, register_kinds,
    tiles_about, walls,
};

const SLACK_M: f32 = 0.5 * TOUCH_M;
// The steepest parked pose allowed, degrees.
const TILT_DEG: f32 = 12.0;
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

// [`hillside_street`] of a road type's attributes.
fn hillside_road(climb: f32, across: f32, attributes: RoadAttributes) -> SimCore {
    road_on(|c| plane(c, Vector2::new(climb, across)), &straight(0.0), attributes)
}

// Registers every frozen building kind (houses, the row house, shops, the office, the clinic,
// factories, plants, the farm) and the bundled parking lots; returns the buildings' ids.
fn register_every_building(core: &mut SimCore) -> Vec<String> {
    let mut ids = register_entries(core, frozen_entries());
    ids.extend(register_entries(core, town_entries()));
    ids.sort();
    ids.dedup();
    ids.retain(|id| id.contains(":building."));
    ids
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
    // steeper: the kiosk, whose narrow front meets the strip, on every street; the farm only on
    // the flat. The `BUILD-07` setback kinds reach as far as their drives' 12 % cap allows
    // (`metrum-game place`): the house's 4 m drive 14 %, the barber's 3 m one 15 %, the
    // pharmacy's 4 m one 11 %, the grocery's 10 m one 18 %, the 90 m power plant's one 10 m
    // drive 8 % (A3); the coal mine's two drives 23 m apart 5 %. Since `PARCEL-12` round p12-F3
    // the zoned kinds stand on the free parcel of their station's stroke: the house, the barber
    // and the pharmacy on their recipe's generated plot, which builds on every street swept (on
    // cell lots, with their authored drives: 14, 15 and 11 %).
    let steepest = |asset: &str| match asset.rsplit(':').next().unwrap() {
        "building.commercial.kiosk_1" => 0.25,
        "building.commercial.grocery_store_1" => 0.18,
        "building.commercial.barber_1" => 0.25,
        "building.residential.house_1" => 0.25,
        "building.commercial.pharmacy_1" => 0.25,
        "building.power.power_plant_1" => 0.08,
        "building.agricultural.grain_farm_1" => 0.0,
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

// The hillsides the gravel comparisons stand on: `(climb, across)`.
const GRAVEL_HILLS: [(f32, f32); 4] = [(0.0, 0.0), (0.04, 0.0), (0.0, 0.1), (0.12, 0.1)];

/// `ROAD-148`: every building kind beside a gravel road, flat and on hillsides, meets it by the
/// rules it meets a street by ([`judge`]: its ramps within 1:2 and none dropped, no wall face at
/// the road over 5 cm, parked poses within 12 degrees), and builds where it builds on a street
/// of the same section, on both sides.
///
/// On one of [`GRAVEL_HILLS`], where at least `least` sites build on gravel.
fn assert_every_kind_meets_a_gravel_road(hill: usize, least: usize) {
    let ids = register_every_building(&mut test_core());
    let street = attributes_of("builtin:road_2l");
    let mut built = 0;
    let (climb, across) = GRAVEL_HILLS[hill];
    for asset in &ids {
        let verdicts = [street, gravel()].map(|attributes| {
            let mut core = hillside_road(climb, across, attributes);
            register_every_building(&mut core);
            let tiles = tiles_about([-60.0, -70.0, 60.0, 70.0]);
            let mut before = walls(&mut core, &tiles);
            [1.0, -1.0].map(|side| {
                let label = format!(
                    "gravel {} climb {climb} across {across} side {side:+} {asset}",
                    attributes.gravel
                );
                let placed = place_kind(&mut core, asset, side);
                judge(&mut core, &label, placed, &tiles, &mut before)
            })
        });
        assert_eq!(verdicts[0], verdicts[1], "{asset} climb {climb} across {across}");
        built += verdicts[1].iter().filter(|&&built| built).count();
    }
    eprintln!(
        "ROAD-148 kinds, climb {climb} across {across}: {} kinds, {built} sites built on gravel",
        ids.len()
    );
    assert!(built >= least, "{built} sites of {} kinds", ids.len());
}

#[test]
fn every_building_kind_meets_a_gravel_road_as_its_street_on_the_flat() {
    assert_every_kind_meets_a_gravel_road(0, 58);
}

#[test]
fn every_building_kind_meets_a_gravel_road_as_its_street_climbing() {
    assert_every_kind_meets_a_gravel_road(1, 56);
}

#[test]
fn every_building_kind_meets_a_gravel_road_as_its_street_across_a_slope() {
    assert_every_kind_meets_a_gravel_road(2, 58);
}

#[test]
fn every_building_kind_meets_a_gravel_road_as_its_street_climbing_across_a_slope() {
    assert_every_kind_meets_a_gravel_road(3, 38);
}

// What building `idx` stands on: its place, lot, pad, ramps and doors.
fn standing(core: &SimCore, idx: usize) -> String {
    let (building, site) = (&core.allocator.buildings[idx], &core.allocator.building_sites[idx]);
    format!(
        "{:?}",
        (
            (building.edge_idx, building.side, building.parcel_id),
            (building.center_x, building.center_y, building.support_height_m),
            (&site.lot_footprint_world, site.support_height_m, &site.ramps),
            &core.allocator.entrances[idx],
        )
    )
}

// What the ground shows of building `idx`: its placed surfaces, whether each is laid for the
// street, its kerbs and flush rows as planned and as published, its bay lines as published and as
// they would be on any paving (its places), and the class of each ground sample over its yard
// against the surfaces.
struct YardLook {
    surfaces: Vec<BuildingSiteSurfaceClient>,
    // the surfaces before its resolved yard's: the recipe's or the asset's own
    own: usize,
    stones: Vec<SiteSurfaceEdge>,
    stone_rows: usize,
    line_rows: usize,
    places: Vec<[[f32; 2]; 2]>,
}

fn yard_look(core: &mut SimCore, idx: usize) -> YardLook {
    for _ in 0..64 {
        core.build_snapshot();
        if !core.parking.has_paint_dirty() && !core.lot_edges.has_dirty() {
            break;
        }
    }
    assert!(core.allocator.wrongly_laid_sites(&core.region_graph).is_empty());
    let site = &core.allocator.building_sites[idx];
    let surfaces = site.surfaces.clone();
    let area = (surfaces.iter().flat_map(|s| &s.vertices_world)).fold(
        [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)],
    );
    if !surfaces.is_empty() {
        let mut payload = Vec::new();
        bake_tiles(
            &core.heightmap,
            &core.transit_network.roadbed,
            &core.allocator,
            &tiles_about(area),
            Level::Gl0,
            &mut payload,
        )
        .expect("bake");
        assert_paving_partitions(
            &core.heightmap,
            &payload,
            Level::Gl0,
            &core.allocator,
            [(surfaces.as_slice(), site.outline.as_deref())],
        );
    }
    let id = core.allocator.building_handles.handle(idx).to_bits();
    let rows = |publication: &crate::simulation::buildings::lot_rows::RowsPublication| {
        (publication.chunks.values())
            .flat_map(|chunk| chunk.rows())
            .collect::<Vec<f32>>()
    };
    let stones = rows(&core.lot_edges.publication());
    let own = surfaces.len() - usize::from(core.allocator.building_sites[idx].yard.surfaces);
    YardLook {
        surfaces,
        own,
        stones: (core.lot_edge_stretches(id).iter()).map(|s| s.kind).collect(),
        stone_rows: (stones.chunks(edging::STRIDE))
            .filter(|row| row[15] == edging::KIND_KERB || row[15] == edging::KIND_FLUSH)
            .count(),
        line_rows: rows(&core.parking.paint_publication()).len(),
        places: core.parking.paint_lines(id, |_| true).0,
    }
}

// `on_gravel` is `street` with every asphalt surface, a parking lot's too, as gravel: its own polygons and its places
// the same, no kerb round the gravel and no line on it. Concrete keeps its row and its lines. The
// resolved yard after them is gravel too, but may pave other sides: that is read off the ground,
// which lies lower at a gravel road than at a raised sidewalk.
fn assert_gravel_yard(street: &YardLook, on_gravel: &YardLook, label: &str) {
    use SiteSurfaceMaterial::{Asphalt, Concrete, Gravel, LotAsphalt};
    let mut laid = street.surfaces.clone();
    for surface in &mut laid {
        assert_ne!(surface.material, Gravel, "{label}: gravel on a street");
        if matches!(surface.material, Asphalt | LotAsphalt) {
            surface.material = Gravel;
        }
    }
    assert_eq!(on_gravel.surfaces[..on_gravel.own], laid[..street.own], "{label}");
    assert_eq!(on_gravel.own == on_gravel.surfaces.len(), street.own == laid.len(), "{label}");
    let paved = |s: &BuildingSiteSurfaceClient| matches!(s.material, Asphalt | LotAsphalt);
    assert!(!on_gravel.surfaces.iter().any(paved), "{label}: asphalt left");
    assert_eq!(on_gravel.places, street.places, "{label}: the places");
    assert!(!on_gravel.stones.contains(&SiteSurfaceEdge::Kerb), "{label}: a kerb");
    if laid.iter().all(|s| s.material != Concrete) {
        assert_eq!((on_gravel.stone_rows, on_gravel.line_rows), (0, 0), "{label}: stones, lines");
        assert!(on_gravel.stones.is_empty(), "{label}: {:?}", on_gravel.stones);
    }
}

/// `RENDER-107`: beside gravel a building of every kind has its asphalt laid as gravel, with
/// neither kerb nor painted line there, whether it was placed there or its street turned; the
/// ground's class words say so. The street paved again, each undo and a load give the yard of the
/// street it then has, and a yard on a paved street holds no gravel.
#[test]
fn every_building_kind_has_a_gravel_yard_on_a_gravel_road() {
    let ids = register_every_building(&mut test_core());
    let paved = attributes_of("builtin:road_2l");
    let turn = |core: &mut SimCore, to: RoadAttributes| {
        let none = crate::simulation::network::graph::RoadParking::NONE;
        assert!(core.set_edge_cross_section_internal(0, 1, 1, None, none, to));
        core.finalize_network_render_products();
    };
    let same = |a: &YardLook, b: &YardLook, label: &str| {
        assert_eq!(a.surfaces, b.surfaces, "{label}");
        assert_eq!(a.stones, b.stones, "{label}");
        assert_eq!((a.stone_rows, a.line_rows), (b.stone_rows, b.line_rows), "{label}");
        assert_eq!(a.places, b.places, "{label}");
    };
    // kinds built, and of these with a kerb or row, with lines and with a yard of their own
    let mut seen = [0; 4];
    for asset in &ids {
        let mut core = hillside_road(0.0, 0.0, paved);
        register_every_building(&mut core);
        let Ok(idx) = place_kind(&mut core, asset, 1.0) else {
            continue;
        };
        core.finalize_network_render_products();
        let street = yard_look(&mut core, idx);
        let yard = core.allocator.building_sites[idx].yard.surfaces > 0;
        let counts = [true, street.stone_rows > 0, street.line_rows > 0, yard];
        for (seen, counts) in seen.iter_mut().zip(counts) {
            *seen += usize::from(counts);
        }
        turn(&mut core, gravel());
        let turned = yard_look(&mut core, idx);
        assert_gravel_yard(&street, &turned, asset);

        let path = temp_save_path("gravel-yards");
        (core.save_game_settled_at(path.to_str().unwrap(), None, 0)).unwrap();
        let mut loaded = hillside_road(0.0, 0.0, paved);
        register_every_building(&mut loaded);
        loaded.load_game_internal(path.to_str().unwrap()).unwrap();
        std::fs::remove_file(path).unwrap();
        same(&yard_look(&mut loaded, idx), &turned, &format!("{asset}: loaded"));

        turn(&mut core, paved);
        same(&yard_look(&mut core, idx), &street, &format!("{asset}: paved again"));
        assert!(core.undo_action_internal());
        same(&yard_look(&mut core, idx), &turned, &format!("{asset}: undone to gravel"));
        assert!(core.undo_action_internal());
        same(&yard_look(&mut core, idx), &street, &format!("{asset}: undone to the street"));

        let mut core = hillside_road(0.0, 0.0, gravel());
        register_every_building(&mut core);
        let idx = place_kind(&mut core, asset, 1.0).expect("it stands on gravel too");
        core.finalize_network_render_products();
        assert_gravel_yard(&street, &yard_look(&mut core, idx), &format!("{asset}: placed"));
    }
    eprintln!("RENDER-107: {seen:?} kinds built, with stones, with lines, with a yard");
    assert!(seen.iter().all(|&n| n > 0), "{seen:?} of {} kinds", ids.len());
    for part in ["residential", "commercial", "industrial"] {
        assert!(ids.iter().any(|id| id.contains(part)), "no {part} among {ids:?}");
    }
}

/// `ROAD-148`: a street with a building of every kind turned to gravel and back in place. No lot
/// moves, each site meets the gravel by the same rules, paved again it stands as it stood, and
/// each undo is exact.
#[test]
fn every_building_kind_stays_when_its_street_turns_to_gravel_and_back() {
    let ids = register_every_building(&mut test_core());
    let paved = attributes_of("builtin:road_2l");
    let turn = |core: &mut SimCore, to: RoadAttributes| {
        let none = crate::simulation::network::graph::RoadParking::NONE;
        assert!(
            core.set_edge_cross_section_internal(0, 1, 1, None, none, to),
            "{:?}",
            core.last_road_rejection
        );
        core.finalize_network_render_products();
    };
    let tiles = tiles_about([-60.0, -70.0, 60.0, 70.0]);
    let mut built = 0;
    for (climb, across) in [(0.0, 0.0), (0.04, 0.0), (0.0, 0.1)] {
        let mut bare = hillside_road(climb, across, paved);
        turn(&mut bare, gravel());
        let on_bare_gravel = walls(&mut bare, &tiles);
        for asset in &ids {
            let mut core = hillside_road(climb, across, paved);
            register_every_building(&mut core);
            let Ok(idx) = place_kind(&mut core, asset, 1.0) else {
                continue;
            };
            built += 1;
            core.finalize_network_render_products();
            let label = format!("in place climb {climb} across {across} {asset}");
            let lot = |core: &SimCore| {
                let building = &core.allocator.buildings[idx];
                (
                    building.parcel_id,
                    building.center_x.to_bits(),
                    building.center_y.to_bits(),
                    core.allocator.building_sites[idx].lot_footprint_world,
                )
            };
            let (street, place) = (standing(&core, idx), lot(&core));
            turn(&mut core, gravel());
            assert_eq!(lot(&core), place, "{label}: the lot moved");
            let on_gravel = standing(&core, idx);
            let mut before = on_bare_gravel.clone();
            assert!(judge(&mut core, &label, Ok(idx), &tiles, &mut before));
            turn(&mut core, paved);
            assert_eq!(standing(&core, idx), street, "{label}: paved again");
            assert!(core.undo_action_internal());
            assert_eq!(standing(&core, idx), on_gravel, "{label}: undone to gravel");
            assert!(core.undo_action_internal());
            assert_eq!(standing(&core, idx), street, "{label}: undone to the street");
        }
    }
    assert!(built > ids.len(), "{built} sites of {} kinds", ids.len());
}

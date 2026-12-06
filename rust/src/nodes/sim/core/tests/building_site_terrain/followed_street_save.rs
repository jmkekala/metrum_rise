// SPDX-License-Identifier: GPL-3.0-or-later

//! A street moved by a "Roads follow" stroke keeps its lots through a save (`SAVE-13`): side by
//! side lots on the street and a stroke that moves the street's profile between them; a save
//! then loads every parcel and building where it stood, bit for bit, the stroke's undo and redo
//! restore them, and a save from before the fix loads without losing a lot.

use super::super::road_edit_order::{ARM_M, committed_with};
use super::*;
use crate::nodes::sim::editing::TerrainBrushMode;

// The reference harness's 2.5 % slope along the street.
fn along(core: &mut SimCore) {
    core.slope_terrain_internal(
        Vector2::ZERO,
        256.0,
        Vector2::new(-128.0, 0.0),
        0.0,
        Vector2::new(128.0, 0.0),
        6.4,
        20.0,
    );
}

// The parameter of the street (edge 0, one straight road along x) at plan `x`: on its uniform
// grade the 3D and plan fractions agree.
fn t_at(core: &SimCore, x: f32) -> f32 {
    let edge = core.region_graph.edge(0);
    let (a, b) = (
        edge.physical_geometry[0].x,
        edge.physical_geometry.last().unwrap().x,
    );
    (x - a) / (b - a)
}

// Every parcel's id, attachment and corners, and every building's parcel and site, bit for bit.
type Lots = (Vec<(u64, u32, Vec<u32>)>, Vec<(u64, Vec<u32>, Vec<u32>)>);

fn lots(core: &SimCore) -> Lots {
    let parcels = core
        .zoning
        .parcels()
        .iter()
        .map(|parcel| {
            let corners = parcel
                .corners()
                .into_iter()
                .flat_map(|c| [c.x, c.y])
                .map(f32::to_bits);
            (
                parcel.id().raw(),
                parcel.frontage_center_t().to_bits(),
                corners.collect(),
            )
        })
        .collect();
    let bits = |points: &[Vector2]| -> Vec<u32> {
        points
            .iter()
            .flat_map(|p| [p.x, p.y])
            .map(f32::to_bits)
            .collect()
    };
    let buildings = core
        .allocator
        .buildings
        .iter()
        .zip(&core.allocator.building_sites)
        .map(|(building, site)| {
            (
                building.parcel_id.raw(),
                bits(&site.footprint_world),
                bits(&site.lot_footprint_world),
            )
        })
        .collect();
    (parcels, buildings)
}

// Five lots side by side, 20 m frontages touching, on a street up the 2.5 % slope: houses at
// both ends, the middle three empty. A Raise with "Roads follow" on the street in front of the
// empty lots moves its profile between the third and fourth lots (a house's pad keeps the
// ground in front of it, so the street follows only where no pad stands). Returns the city and
// every parcel's fraction before the stroke, in storage order.
fn followed_street() -> (SimCore, Vec<(u64, f32)>) {
    let street = ([Vector2::new(-ARM_M, 0.0), Vector2::new(ARM_M, 0.0)], 1);
    let mut core = committed_with(512.0, &[street], &[0], along);
    let asset = register_yard(&mut core);
    let t = t_at(&core, -40.0);
    place_yard_at(&mut core, 0, 1.0, t, &asset).expect("a house");
    let first = &core.zoning.parcels()[0];
    let (frontage, depth, z) = (first.frontage_m(), first.depth_m(), first.center().y);
    let profile = first.zone_profile_runtime_id();
    for x in [-20.0, 0.0, 20.0] {
        core.zoning
            .place_or_rezone_parcel_at(x, z, profile, frontage, depth, &core.region_graph)
            .expect("an empty lot");
    }
    let t = t_at(&core, 40.0);
    place_yard_at(&mut core, 0, 1.0, t, &asset).expect("a house");
    assert_eq!(core.zoning.parcels().len(), 5);
    assert_eq!(core.allocator.buildings.len(), 2);
    core.rebuild_building_entrances_internal();
    core.prepare_site_queries();
    let before = core
        .zoning
        .parcels()
        .iter()
        .map(|parcel| (parcel.id().raw(), parcel.frontage_center_t()))
        .collect();

    let street_bits = |core: &SimCore| -> Vec<u32> {
        let edge = core.region_graph.edge(0);
        edge.physical_geometry
            .iter()
            .map(|p| p.y.to_bits())
            .collect()
    };
    let profile_before = street_bits(&core);
    let length_before = core.region_graph.edge(0).physical_length;
    core.game_terrain_roads_follow = true;
    let at = Vector2::new(10.0, 0.0);
    core.begin_game_terrain_stroke(
        TerrainBrushMode::Raise,
        at,
        10.0,
        1.0,
        Vector3::ZERO,
        Vector3::ZERO,
    );
    for _ in 0..30 {
        core.game_terrain_stroke_step(at, 1.0 / 60.0);
    }
    assert!(core.finish_game_terrain_stroke());
    assert_eq!(core.game_terrain_rejection, None, "the stroke stands");
    assert_ne!(street_bits(&core), profile_before, "the street followed");
    assert_ne!(
        core.region_graph.edge(0).physical_length.to_bits(),
        length_before.to_bits(),
        "the street's 3D length changed"
    );
    (core, before)
}

fn round_trip(core: &mut SimCore, path: &std::path::Path) {
    core.save_game_settled(path.to_str().unwrap(), None)
        .unwrap();
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    core.prepare_site_queries();
}

// A save after the stroke loads every parcel and building at its saved place, bit for bit,
// and so does a second one. Before the fix the load rebuilt each parcel from its fraction of
// the street's new 3D length: the lots moved by millimetres to centimetres, the two beside the
// raised stretch overlapped, and the later one was quarantined (with its house, where a house
// stood on it: with `TERRAIN-75`'s free pads the stretch can run in front of houses).
#[test]
fn side_by_side_lots_survive_a_save_after_their_street_followed_the_ground() {
    let (mut core, _) = followed_street();
    let live = lots(&core);
    let path = temp_save_path("followed_street_lots");
    let again = temp_save_path("followed_street_lots_again");
    round_trip(&mut core, &path);
    let loaded = lots(&core);
    assert_eq!(loaded.0.len(), 5, "every parcel loads");
    assert_eq!(loaded.1.len(), 2, "every building loads");
    assert_eq!(loaded, live, "parcels and buildings load where they stood");
    round_trip(&mut core, &again);
    assert_eq!(lots(&core), live, "a second save and load changes nothing");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&again);
}

// The stroke's undo restores the parcels and buildings bit for bit, and its redo re-expresses
// them exactly as the stroke did.
#[test]
fn undo_and_redo_of_a_followed_street_restore_its_lots() {
    let (mut core, before) = followed_street();
    let fractions = |lots: &Lots| -> Vec<(u64, f32)> {
        lots.0
            .iter()
            .map(|(id, t, _)| (*id, f32::from_bits(*t)))
            .collect()
    };
    let released = lots(&core);
    assert_ne!(
        fractions(&released),
        before,
        "the stroke re-expressed the fractions"
    );
    assert!(core.undo_action_internal());
    let undone = lots(&core);
    assert_eq!(fractions(&undone), before, "undo restores the fractions");
    assert!(core.redo_terrain_action_internal());
    assert_eq!(lots(&core), released, "redo repeats the stroke's lots");
    assert!(core.undo_action_internal());
    assert_eq!(lots(&core), undone);
}

// A save made before the fix (format 133 kept each fraction through the stroke; the test writes
// the pre-stroke fractions back into a save, which is all that differed) loads without
// quarantining a lot: the lots beside the raised stretch, which the old fractions overlap, are
// re-spaced along the street; each stands within a few centimetres of its place, none overlaps.
#[test]
fn a_save_from_before_the_fix_loads_its_followed_street_without_quarantine() {
    let (mut core, before) = followed_street();
    let live = core.zoning.parcels().to_vec();
    let path = temp_save_path("followed_street_legacy");
    core.save_game_settled(path.to_str().unwrap(), None)
        .unwrap();
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        for &(id, t) in &before {
            conn.execute(
                "UPDATE zoning_parcels SET frontage_t = ?1 WHERE parcel_id = ?2",
                rusqlite::params![t, id as i64],
            )
            .unwrap();
            conn.execute(
                "UPDATE buildings SET frontage_t = ?1 WHERE parcel_id = ?2",
                rusqlite::params![t, id as i64],
            )
            .unwrap();
        }
    }
    // Read as the old load reads them, two of the lots overlap.
    let graph = &core.region_graph;
    let old_reading: Vec<_> = live
        .iter()
        .zip(&before)
        .map(|(parcel, &(_, t))| {
            crate::simulation::zoning::parcels::geometry_from_attachment(
                graph,
                0,
                parcel.side(),
                t,
                parcel.frontage_m(),
                parcel.depth_m(),
            )
        })
        .collect();
    assert!(
        old_reading
            .windows(2)
            .any(|pair| crate::simulation::zoning::parcels::geometries_overlap(&pair[0], &pair[1])),
        "the old fractions overlap on the followed street"
    );
    core.load_game_internal(path.to_str().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(core.zoning.parcels().len(), 5, "no lot is quarantined");
    assert_eq!(core.allocator.buildings.len(), 2, "no building is lost");
    let loaded = core.zoning.parcels();
    for parcel in &live {
        let now = loaded
            .iter()
            .find(|p| p.id() == parcel.id())
            .expect("the lot loads");
        assert!(
            now.center().distance_to(parcel.center()) < 0.05,
            "lot {:?} stands within 5 cm: {:?} -> {:?}",
            parcel.id(),
            parcel.center(),
            now.center()
        );
    }
    for (i, a) in loaded.iter().enumerate() {
        for b in &loaded[i + 1..] {
            assert!(!crate::simulation::zoning::parcels::geometries_overlap(
                &crate::simulation::zoning::parcels::geometry_for_parcel(a),
                &crate::simulation::zoning::parcels::geometry_for_parcel(b)
            ));
        }
    }
}

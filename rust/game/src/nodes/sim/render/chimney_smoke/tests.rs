// SPDX-License-Identifier: GPL-3.0-or-later

//! The chimneys' smoke on a few buildings without a town; a save and a load of it are in
//! `core/tests/chimney_smoke.rs`.

use super::*;
use crate::assets::asset::{Chimney, ZoneClass};
use crate::simulation::buildings::allocator::tests::support::{
    indexed_test_building, register_test_asset,
};
use crate::simulation::zoning::ZoneType;
use godot::prelude::{Basis, Vector2};

const CHUNK_M: f32 = RegionGraph::CHUNK_SIZE;
const WORKS_PROFILE: &str = "machinery_factory_basic";
const CLEAN_PROFILE: &str = "electronics_plant_basic";

fn chimney(name: &str, kind: ChimneyKind, top: [f32; 3]) -> Chimney {
    Chimney { name: name.into(), kind, top, width_m: 0.5 }
}

// A model with one chimney of each kind.
fn city() -> (BuildingAllocator, String) {
    let mut city = BuildingAllocator::new();
    let id = register_test_asset(&mut city, "test", "flues", ZoneClass::Residential);
    let mut manifest = city.registry.get(&id).unwrap().manifest.clone();
    manifest.mesh_parts[0].chimneys = vec![
        chimney("vent", ChimneyKind::Vent, [0.0, 5.0, 0.0]),
        chimney("stack", ChimneyKind::Factory, [1.0, 20.0, 0.0]),
        chimney("ridge", ChimneyKind::House, [2.0, 9.0, 0.0]),
    ];
    city.registry.register("test", manifest, String::new());
    (city, id)
}

fn put(city: &mut BuildingAllocator, id: &str, chunk: i32) -> usize {
    let index = city.buildings.len();
    let mut building = indexed_test_building(id.into(), ZoneType::Residential, index as i32);
    building.center_x = (chunk as f32 + 0.5) * CHUNK_M;
    building.center_y = 30.0 + index as f32;
    city.buildings.push(building);
    index
}

fn profile(building: &mut Building, id: &str) {
    let catalog = load_runtime_economy_catalog().unwrap();
    building.economy_profile_runtime_id = catalog.profile_for_id(id).unwrap().runtime_id;
}

// Each chunk's rows and how many of them are works.
type Chunks = std::collections::BTreeMap<ChunkKey, (Vec<f32>, usize)>;

// A renderer that takes every change, by chunk.
#[derive(Default)]
struct Drawn {
    smoke: ChimneySmoke,
    chunks: Chunks,
}

impl Drawn {
    // One frame; the chunks it took.
    fn frame(&mut self, city: &BuildingAllocator, day: u32) -> Vec<i32> {
        let any = self.smoke.update(city, 1, day);
        let mut taken = Vec::new();
        for (key, chunk) in self.smoke.changed() {
            taken.push(key.0);
            match chunk {
                Some(chunk) => self.chunks.insert(key, (chunk.rows.clone(), chunk.works)),
                None => self.chunks.remove(&key),
            };
        }
        assert_eq!(any, !taken.is_empty());
        self.smoke.acknowledge();
        taken
    }

    // Strength, tone and kind of every instance.
    fn plumes(&self) -> Vec<[f32; 3]> {
        let rows = self.chunks.values().flat_map(|(rows, _)| rows.as_chunks::<STRIDE>().0);
        rows.map(|row| [row[12], row[13], row[15]]).collect()
    }
}

fn drawn(city: &BuildingAllocator) -> Drawn {
    let mut drawn = Drawn::default();
    drawn.frame(city, 1);
    drawn
}

#[test]
fn a_chimney_smokes_by_its_kind_and_what_its_building_did() {
    let tone = |id: &str| {
        let catalog = load_runtime_economy_catalog().unwrap();
        catalog.profile_for_id(id).unwrap().smoke_tone
    };
    let small = [THIN_STRENGTH, THIN_TONE, SMALL];
    let home = [THIN_STRENGTH, THIN_TONE, HOME];
    let smoke = |set: &dyn Fn(&mut Building)| {
        let (mut city, id) = city();
        put(&mut city, &id, 0);
        set(&mut city.buildings[0]);
        city.rebuild_zone_index();
        drawn(&city).plumes()
    };
    // A works by yesterday's work and in its profile's colour, its boiler house's flue thinly.
    let of = |id: &'static str, worked: f32| {
        move |b: &mut Building| {
            profile(b, id);
            b.recent_activity = worked;
        }
    };
    let works = |worked: f32| of(WORKS_PROFILE, worked);
    assert_eq!(smoke(&works(0.4)), [[0.4, tone(WORKS_PROFILE), WORKS], small]);
    assert_eq!(smoke(&works(1.0))[0][0], 1.0);
    assert!(tone("pulp_mill_basic") < tone(WORKS_PROFILE), "white steam and pale smoke");
    assert!(smoke(&works(0.0)).is_empty(), "it stood still yesterday");
    // A wide stack of a works has the great plume, a wide flue of a home stays thin.
    for (width, size) in [(1.99, WORKS), (GREAT_WIDTH_M, GREAT)] {
        let (mut city, id) = city();
        let mut manifest = city.registry.get(&id).unwrap().manifest.clone();
        manifest.mesh_parts[0].chimneys.iter_mut().for_each(|chimney| chimney.width_m = width);
        city.registry.register("test", manifest, String::new());
        put(&mut city, &id, 0);
        works(0.4)(&mut city.buildings[0]);
        city.rebuild_zone_index();
        assert_eq!(drawn(&city).plumes(), [[0.4, tone(WORKS_PROFILE), size], small]);
    }
    // A workplace whose profile states no smoke: both thin, when it worked.
    let clean = |worked: f32| of(CLEAN_PROFILE, worked);
    assert_eq!(smoke(&clean(0.4)), [small, small]);
    assert!(smoke(&clean(0.0)).is_empty());
    // A home: its own flue while somebody lives there.
    assert_eq!(smoke(&|b| b.occupancy = 1), [home]);
    assert!(smoke(&|b| b.occupancy = 0).is_empty());
    // Nothing from a site, a deserted building or one whose model is missing.
    let stopped: [&dyn Fn(&mut Building); 3] = [
        &|b| b.set_construction_hours_left(4),
        &|b| b.is_deserted = true,
        &|b| b.broken = true,
    ];
    for stop in stopped {
        assert!(smoke(&|b| { works(1.0)(b); b.occupancy = 1; stop(b); }).is_empty());
    }
}

#[test]
fn a_home_smokes_one_day_in_three_in_the_morning_and_the_evening() {
    let mut on_day = [0; HOME_DAYS as usize];
    for key in 0..3_000 {
        let mut home = indexed_test_building(String::new(), ZoneType::Residential, key);
        home.build_generation = 1;
        let seed = seed(&home, 0);
        assert!((0.0..1.0).contains(&seed));
        assert_eq!((seed * 2048.0).fract(), 0.0, "exact in a 16-bit float");
        let days: Vec<u32> = (0..HOME_DAYS).filter(|&day| home_smokes(seed, day, 7.0)).collect();
        assert_eq!(days.len(), 1);
        on_day[days[0] as usize] += 1;
        for hour in 0..24 {
            let burns = (6..9).contains(&hour) || (17..23).contains(&hour);
            assert_eq!(home_smokes(seed, days[0] + 3 * 700, hour as f32), burns, "{hour}");
            assert!(!home_smokes(seed, days[0] + 1, hour as f32));
        }
    }
    assert!(on_day.iter().all(|&homes| (850..1_150).contains(&homes)), "{on_day:?}");
}

#[test]
fn the_smoke_leaves_a_turned_part_of_a_turned_building_at_its_opening() {
    let (mut city, id) = city();
    let mut manifest = city.registry.get(&id).unwrap().manifest.clone();
    let mut part = manifest.mesh_parts[0].clone();
    part.name = "annex".into();
    part.position = [2.0, 3.0, -1.0];
    part.rotation_degrees = [0.0, 47.0, 0.0];
    part.scale = 2.0;
    part.pivot_offset = Some([0.5, 0.25, -0.75]);
    part.chimneys = vec![chimney("flue", ChimneyKind::House, [1.5, 6.0, -2.5])];
    manifest.mesh_parts[0].chimneys.clear();
    manifest.mesh_parts.push(part);
    city.registry.register("test", manifest, String::new());
    put(&mut city, &id, 0);
    let heading = 1.2_f32;
    let home = &mut city.buildings[0];
    home.occupancy = 1;
    home.support_height_m = 17.0;
    home.facing_dir = Vector2::new(heading.sin(), heading.cos());
    city.rebuild_zone_index();
    let smoke = drawn(&city);
    let row = &smoke.chunks[&(0, 0)].0;
    // Independent of the renderer's own matrices: Godot's basis, as the editor turns a part.
    let turned = Basis::from_axis_angle(Vector3::UP, 47.0_f32.to_radians());
    let local = turned * ((Vector3::new(1.5, 6.0, -2.5) + Vector3::new(0.5, 0.25, -0.75)) * 2.0);
    let home = &city.buildings[0];
    let expected = Vector3::new(home.center_x, 17.0, home.center_y)
        + Basis::from_axis_angle(Vector3::UP, heading) * (Vector3::new(2.0, 3.0, -1.0) + local);
    assert!(Vector3::new(row[3], row[7], row[11]).distance_to(expected) < 1e-3);
    // The opening's width in the world, and no turn.
    assert_eq!([row[0], row[5], row[10]], [1.0; 3]);
    assert!([1, 2, 4, 6, 8, 9].iter().all(|&at| row[at] == 0.0));
}

#[test]
fn only_the_chunk_whose_building_changed_is_built_again() {
    let (mut city, id) = city();
    let plain = register_test_asset(&mut city, "test", "plain", ZoneClass::Residential);
    for chunk in [0, 0, 1, 2, 3] {
        let home = put(&mut city, &id, chunk);
        city.buildings[home].occupancy = 1;
    }
    put(&mut city, &plain, 4);
    let handles = city.buildings.len();
    city.building_handles.register_appended(handles);
    city.rebuild_zone_index();
    let mut smoke = drawn(&city);
    assert_eq!(smoke.chunks.len(), 4, "no chimney, no chunk");
    let seeds = |smoke: &Drawn, chunk: i32| -> Vec<f32> {
        let rows = smoke.chunks.get(&(chunk, 0)).map_or(&[][..], |(rows, _)| rows);
        rows.as_chunks::<STRIDE>().0.iter().map(|row| row[14]).collect()
    };
    let before = seeds(&smoke, 0);
    assert_ne!(before[0], before[1]);
    let last = seeds(&smoke, 3);

    let built = |smoke: &Drawn| smoke.smoke.work[0];
    let start = built(&smoke);
    assert!(smoke.frame(&city, 1).is_empty());
    assert_eq!(built(&smoke), start, "a frame without a change");

    // Deserted: its chunk loses its last smoke.
    city.mark_building_deserted(2);
    assert_eq!(smoke.frame(&city, 1), [1]);
    assert_eq!((built(&smoke), seeds(&smoke, 1).len()), (start + 1, 0));

    // Finished: the flue of the site that became a home comes.
    city.buildings[2].is_deserted = false;
    city.buildings[2].set_construction_hours_left(4);
    city.complete_construction(2);
    assert_eq!(smoke.frame(&city, 1), [1]);
    assert_eq!(built(&smoke), start + 2);

    // A building without a chimney changes nothing.
    city.set_service_funding_override(5, 0.5);
    assert!(smoke.frame(&city, 1).is_empty());
    assert_eq!(built(&smoke), start + 2);

    // Moved into another chunk: the old one and the new one.
    city.buildings[3].center_x += 3.0 * CHUNK_M;
    city.set_service_funding_override(3, 0.5);
    city.rebuild_zone_index();
    assert_eq!(smoke.frame(&city, 1), [2, 5]);
    assert_eq!(built(&smoke), start + 4);
    assert!(!smoke.chunks.contains_key(&(2, 0)) && smoke.chunks.contains_key(&(5, 0)));

    // Removed: the last building with a chimney takes its index and keeps its seed.
    let removal = |city: &mut BuildingAllocator, index: usize| {
        let started = city.begin_removal(index).unwrap();
        city.finish_removal(index, started);
        city.rebuild_zone_index();
    };
    removal(&mut city, 5);
    smoke.frame(&city, 1);
    let start = built(&smoke);
    removal(&mut city, 0);
    assert_eq!(smoke.frame(&city, 1), [0], "the building that took its index looks the same");
    assert_eq!(built(&smoke), start + 2);
    assert_eq!(seeds(&smoke, 0), [before[1]]);
    assert_eq!(seeds(&smoke, 3), last);
    assert_eq!(smoke.chunks, drawn(&city).chunks, "as a consumer that starts now");

    // A change that names no building builds every chunk, and hands over none that is the same.
    city.bump_building_ref_revision();
    assert!(smoke.frame(&city, 1).is_empty());
    assert!(built(&smoke) > start + 2);

    // Another world: the old one's smoke goes in the first frame.
    let old: Vec<i32> = smoke.chunks.keys().map(|key| key.0).collect();
    assert!(smoke.smoke.update(&BuildingAllocator::new(), 2, 1));
    let cleared: Vec<_> = smoke.smoke.changed().map(|(key, chunk)| (key.0, chunk.is_none())).collect();
    assert_eq!(cleared, old.iter().map(|&chunk| (chunk, true)).collect::<Vec<_>>());
}

#[test]
fn a_new_day_looks_at_one_chunk_a_frame_and_builds_what_moved() {
    let (mut city, id) = city();
    for chunk in 0..6 {
        put(&mut city, &id, chunk);
    }
    // Two works, one idle, and four homes of which two are lived in.
    for (index, worked) in [(0, 0.5), (1, 0.0)] {
        profile(&mut city.buildings[index], WORKS_PROFILE);
        city.buildings[index].recent_activity = worked;
    }
    city.buildings[2].occupancy = 1;
    city.buildings[3].occupancy = 1;
    city.rebuild_zone_index();
    let mut smoke = drawn(&city);
    assert_eq!(smoke.chunks.keys().map(|key| key.0).collect::<Vec<_>>(), [0, 2, 3]);
    let start = smoke.smoke.work;

    // The first works worked less, the second still stands; one home emptied, one filled.
    city.buildings[0].recent_activity = 0.25;
    city.buildings[2].occupancy = 0;
    city.buildings[4].occupancy = 2;
    assert!(smoke.frame(&city, 1).is_empty(), "not before the day turns");
    assert_eq!(smoke.smoke.work, start);
    let taken: Vec<_> = (0..8).map(|_| smoke.frame(&city, 2)).collect();
    assert_eq!(taken, [vec![0], vec![], vec![2], vec![], vec![4], vec![], vec![], vec![]]);
    let [built, looked] = smoke.smoke.work;
    assert_eq!((built - start[0], looked - start[1]), (3, 6), "one look a frame, three built");
    assert_eq!(smoke.chunks[&(0, 0)].0[12], 0.25);
    assert_eq!(smoke.chunks, drawn(&city).chunks);

    // A day that turns before every chunk was looked at keeps their order: none waits for ever.
    city.buildings[5].occupancy = 1;
    let taken: Vec<_> = (3..9).flat_map(|day| smoke.frame(&city, day)).collect();
    assert_eq!(taken, [5]);
}

#[test]
fn the_rows_are_the_same_on_one_worker_and_on_six() {
    let (mut city, id) = city();
    for chunk in 0..200 {
        let index = put(&mut city, &id, chunk % 40);
        let building = &mut city.buildings[index];
        if index.is_multiple_of(3) {
            profile(building, if index.is_multiple_of(2) { WORKS_PROFILE } else { "power_plant_basic" });
            building.recent_activity = 1.0 / (index + 1) as f32;
        } else {
            building.occupancy = 1;
        }
    }
    city.rebuild_zone_index();
    let run = |workers: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(workers).build().unwrap();
        pool.install(|| drawn(&city).chunks)
    };
    let one = run(1);
    assert_eq!(one.len(), 40);
    for (rows, works) in one.values() {
        let kinds = rows.as_chunks::<STRIDE>().0.iter().map(|row| row[15]);
        let is_works = |kind| kind == WORKS || kind == GREAT;
        assert!(kinds.enumerate().all(|(at, kind)| is_works(kind) == (at < *works)));
    }
    let bits = |chunks: &Chunks| -> Vec<u32> {
        chunks.values().flat_map(|(rows, _)| rows.iter().map(|v| v.to_bits())).collect()
    };
    assert_eq!(bits(&one), bits(&run(6)));
}

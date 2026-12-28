// SPDX-License-Identifier: GPL-3.0-or-later

//! A forest area's cut patches in the scatter (`ECON-82` round F3a): no generated plant in a
//! bare compartment, every other plant bit for bit as without the area, the live query and the
//! background job's snapshot alike, the brush's plants untouched, and what a candidate costs.

use super::fixtures::core;
use super::world::VegetationPatchInputs;
use super::*;
use crate::simulation::agriculture::felling::counts::{HASHES, LOOKUPS};
use crate::simulation::agriculture::{AgricultureSystem, FieldSite};

const OWNER: usize = 0;
const OPENED: u32 = 3;
const DAY: u32 = 60;

// Gives `core` a forest area over `low..high`, square, opened on day 3, on day 60.
fn open_forest(core: &mut SimCore, low: f32, high: f32) {
    let polygon = [(low, low), (high, low), (high, high), (low, high)]
        .map(|(x, z)| Vector2::new(x, z))
        .to_vec();
    core.allocator.drawn_field_mut(true).set(OWNER, &polygon);
    core.agriculture = AgricultureSystem::from_sites(vec![FieldSite {
        building_idx: OWNER,
        resource_id: "logs".to_owned(),
        polygon_world: polygon,
        area_m2: (high - low).powi(2),
        productive_m2: (high - low).powi(2),
        opened_day: OPENED,
    }]);
    core.time.day_index = DAY;
}

// The bits of every plant of both layers on the render patch with corner `origin`.
fn plants(world: &impl VegetationWorld, origin: Vector2) -> Vec<[u32; 6]> {
    let packed = decorative_tree_patch(world, origin, 512.0, true);
    packed.as_chunks::<6>().0.iter().map(|plant| plant.map(f32::to_bits)).collect()
}

fn at(plant: &[u32; 6]) -> Vector2 {
    Vector2::new(f32::from_bits(plant[0]), f32::from_bits(plant[2]))
}

fn corners() -> impl Iterator<Item = Vector2> {
    (0..25).map(|i| Vector2::new((i % 5) as f32, (i / 5) as f32) * 512.0 - Vector2::splat(1280.0))
}

#[test]
fn a_bare_compartment_holds_no_generated_plant_and_the_rest_stand_as_before() {
    let mut core = core();
    let whole: Vec<_> = corners().map(|corner| plants(&core, corner)).collect();
    open_forest(&mut core, -900.0, 500.0);
    let (mut hidden, mut kept) = (0, 0);
    for (corner, whole) in corners().zip(&whole) {
        let standing: Vec<_> =
            whole.iter().filter(|plant| core.felled_days_ago(at(plant)).is_none()).copied().collect();
        let cut = plants(&core, corner);
        assert_eq!(cut, standing, "the patch at {corner}");
        let inputs = VegetationPatchInputs::take(&mut core, corner, 512.0).expect("a snapshot");
        assert_eq!(plants(&inputs, corner), cut, "the snapshot of the patch at {corner}");
        hidden += whole.len() - cut.len();
        kept += cut.len();
    }
    // 196 ha of the world's 655, three compartments in sixteen of it bare.
    let share = hidden as f64 / (hidden + kept) as f64;
    assert!((0.03..0.09).contains(&share), "{hidden} plants of {} hidden", hidden + kept);
    // Before the area's first cut, and once it is gone, the forest is whole.
    core.time.day_index = OPENED - 1;
    assert!(corners().map(|corner| plants(&core, corner)).eq(whole.iter().cloned()));
    core.time.day_index = DAY;
    core.allocator.drawn_field_mut(true).set(OWNER, &[]);
    assert!(corners().map(|corner| plants(&core, corner)).eq(whole));
}

// A plant of the brush is stored, not generated: it stands when its compartment is cut. Where a
// cut tree will grow back the brush plants none, so no two ever stand in one place.
#[test]
fn a_brushed_tree_stands_in_a_bare_compartment() {
    let mut core = core();
    open_forest(&mut core, -900.0, 500.0);
    let calendar = core.felling_calendar();
    let bare = (0..1600)
        .map(|i| calendar.centre([i % 40, i / 40]))
        .filter(|&centre| core.felled_days_ago(centre).is_some());
    let bare: Vec<_> = bare.collect();
    assert!(bare.len() > 60, "{}", bare.len());
    core.time.day_index = OPENED - 1;
    let planted: Vec<_> = (bare.into_iter())
        .filter(|&centre| add_plant_at(&mut core, centre, 0))
        .collect();
    assert!(!planted.is_empty());
    core.time.day_index = DAY;
    for centre in planted {
        assert!(core.felled_days_ago(centre).is_some());
        let corner = ((centre / 512.0 + Vector2::splat(0.5)).floor() - Vector2::splat(0.5)) * 512.0;
        let near: Vec<_> = plants(&core, corner)
            .into_iter()
            .filter(|plant| core.felled_days_ago(at(plant)).is_some())
            .collect();
        assert!(near.iter().any(|plant| at(plant).distance_to(centre) < 0.01), "{centre}");
    }
    core.time.day_index = OPENED - 1;
    let canopy = scatter_layer(&core, Vector2::ZERO, 512.0, 16.0, CANOPY_SALT, true);
    core.time.day_index = DAY;
    let stems = canopy.as_chunks::<6>().0.iter().map(|plant| Vector2::new(plant[0], plant[2]));
    let cut: Vec<_> = stems.filter(|&stem| core.felled_days_ago(stem).is_some()).collect();
    assert!(!cut.is_empty());
    assert!(cut.into_iter().all(|stem| !add_plant_at(&mut core, stem, 0)));
}

// What a candidate asks of the index: nothing in a world without a forest area, one chunk lookup
// and no hash away from its chunks, one hash beside it.
#[test]
fn a_candidate_away_from_a_forest_area_costs_one_lookup_and_no_hash() {
    let mut core = core();
    core.publish_pending_building_site_changes();
    let count = |core: &mut SimCore, corner: Vector2| {
        let inputs = VegetationPatchInputs::take(core, corner, 512.0).expect("a snapshot");
        let before = (LOOKUPS.get(), HASHES.get());
        // A snapshot's query runs on this thread, whose counters these are.
        let standing = plants(&inputs, corner).len() as u64;
        (LOOKUPS.get() - before.0, HASHES.get() - before.1, standing)
    };
    let (inside, far) = (Vector2::new(-256.0, -256.0), Vector2::new(768.0, 768.0));
    let (lookups, hashes, standing) = count(&mut core, inside);
    assert_eq!((lookups, hashes), (0, 0), "no area: nothing for {standing} plants");
    open_forest(&mut core, -200.0, 200.0);
    let (lookups, hashes, _) = count(&mut core, far);
    assert_eq!((lookups, hashes), (0, 0), "a snapshot away from the area holds none");
    let beside = Vector2::new(256.0, -256.0);
    let (lookups, hashes, standing) = count(&mut core, beside);
    eprintln!("CANDIDATES beside the area: {lookups} lookups, {hashes} hashes, {standing} plants");
    assert!(lookups >= standing && lookups > 1_000);
    assert!(hashes < lookups, "only those in the area's chunks are hashed");
    let (lookups, hashes, standing) = count(&mut core, inside);
    eprintln!("CANDIDATES in the area: {lookups} lookups, {hashes} hashes, {standing} plants");
    assert!(lookups >= standing && hashes <= lookups);
}

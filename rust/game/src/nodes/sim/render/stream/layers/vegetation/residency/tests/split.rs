// SPDX-License-Identifier: GPL-3.0-or-later

//! The fine tier's two patch sides at the shipped subdivision of 8 (`RENDER-136`): the wanted set
//! against the stated rule on random walks, every spot near the camera drawn by exactly one patch
//! in every frame through the cuts and merges, no outer patch built with near meshes, an edit's
//! rebuilds, near plants kept as long as the single grid keeps them, no plants from before an edit, and
//! a camera that swings over a boundary building nothing twice.

use super::*;

fn settings_8() -> ResidencySettings {
    ResidencySettings {
        subdivision: 8,
        upload_budget: 64,
        ..settings()
    }
}

// The rule in its own words: a block whose centre is within the 420 m range and its half-diagonal
// is cut into sixteen; each of those whose centre is within the 200 m near range and its
// own half-diagonal is cut into four, and stays cut (`cut`, the ones cut so far) for 64 m more.
// Any other block is whole. Only whole blocks reach the far range here.
fn stated(resident: &BTreeSet<Cell>, camera: [f32; 2], cut: &mut BTreeSet<PatchKey>) -> BTreeSet<PatchKey> {
    let before = std::mem::take(cut);
    let centre_distance = |key: PatchKey| {
        let side = TERRAIN_SPAN / f64::from(key[2]);
        let along = |axis: usize| {
            (f64::from(key[axis]) + 0.5) * side - f64::from(WORLD[axis]) * 0.5 - f64::from(camera[axis])
        };
        (along(0).hypot(along(1)), side * 0.5f64.sqrt())
    };
    let mut out = BTreeSet::new();
    for &[x, z] in resident {
        let (distance, half) = centre_distance([x, z, 1]);
        if distance > 420.0 + half {
            if distance <= 4500.0 + TERRAIN_SPAN {
                out.insert([x, z, 1]);
            }
            continue;
        }
        for at in 0..16 {
            let outer = [x * 4 + at / 4, z * 4 + at % 4, 4];
            let (distance, half) = centre_distance(outer);
            let slack = if before.contains(&outer) { 64.0 } else { 0.0 };
            if distance > 200.0 + half + slack {
                out.insert(outer);
            } else {
                cut.insert(outer);
                out.extend((0..4).map(|at| [outer[0] * 2 + at / 2, outer[1] * 2 + at % 2, 8]));
            }
        }
    }
    out
}

// How many shown patches draw each 64 m cell within `reach` of the camera, which must be one.
fn check_every_spot_once(world: &World, camera: [f32; 2], reach: f64) {
    let drawn = world.drawn();
    let side = TERRAIN_SPAN / 8.0;
    let cell = |axis: usize, by: f64| {
        (((f64::from(camera[axis]) + by + f64::from(WORLD[axis]) * 0.5) / side) as i32).clamp(0, 159)
    };
    for x in cell(0, -reach)..=cell(0, reach) {
        for z in cell(1, -reach)..=cell(1, reach) {
            let over = [1, 4, 8]
                .into_iter()
                .filter(|&divisor| drawn.contains(&patch_over([x, z, 8], divisor)))
                .count();
            assert_eq!(over, 1, "patches over cell {x}, {z} at {camera:?}");
        }
    }
}

#[test]
fn walks_want_the_stated_rule_and_draw_every_spot_once() {
    let (mut cuts, mut between) = (0, 0);
    for seed in 0..3 {
        let mut rng = StdRng::seed_from_u64(seed);
        let resident = all_blocks();
        let mut world = World::with(settings_8(), resident.iter().copied());
        let mut camera = [rng.gen_range(-2000.0..2000.0f32), rng.gen_range(-2000.0..2000.0f32)];
        world.settle(eye(camera[0], camera[1]));
        let mut heading = rng.gen_range(0.0..std::f32::consts::TAU);
        let mut cut = BTreeSet::new();
        let mut rule = stated(&resident, camera, &mut cut);
        let mut near: BTreeSet<PatchKey> = BTreeSet::new();
        let mut before: BTreeSet<PatchKey> = world.residency.wanted().collect();
        let mut last_cell = rules::camera_cell(camera, TERRAIN_SPAN / 8.0);
        for step in 0..600 {
            // A walk, a drive and a fast sweep by turns, with stops.
            let speed = [3.0, 15.0, 35.0, 0.0][step / 25 % 4];
            heading += rng.gen_range(-0.3..0.3);
            camera = [
                (camera[0] + speed * heading.cos()).clamp(-4000.0, 4000.0),
                (camera[1] + speed * heading.sin()).clamp(-4000.0, 4000.0),
            ];
            world.jobs.requests.clear();
            let work = world.frame(eye(camera[0], camera[1]), |_| rng.gen_range(0..4) == 0);
            let cell = rules::camera_cell(camera, TERRAIN_SPAN / 8.0);
            assert!(work.evaluated || cell == last_cell, "a crossing is evaluated");
            if work.evaluated {
                rule = stated(&resident, camera, &mut cut);
                between += usize::from(cell == last_cell);
            }
            last_cell = cell;
            let wanted: BTreeSet<PatchKey> = world.residency.wanted().collect();
            assert_eq!(wanted, rule, "seed {seed} step {step}");
            check_every_spot_once(&world, camera, 900.0);
            // The 64 m patches that hold near trees, bushes and rocks on a grid of their own: all
            // of them are patches here too. Coming nearer, an outer patch may wait for its cut as
            // near plants wait for theirs (still being built, or behind the frame's requests);
            // moving away, none replaces a patch that holds them.
            let held = near.clone();
            near.clear();
            for key in (0..160 * 160).map(|at| [at / 160, at % 160, 8]) {
                let distance = key_distance(key, TERRAIN_SPAN, WORLD, camera);
                if distance < 400.0 && settings_8().near_band(distance, TERRAIN_SPAN / 8.0, held.contains(&key)) {
                    near.insert(key);
                    let outer = patch_over(key, 4);
                    let waits = before.contains(&outer)
                        && (world.residency.requested.contains_key(&outer) || world.residency.is_queued(outer));
                    assert!(waits || wanted.contains(&key), "seed {seed} step {step}: {key:?} without near plants");
                }
            }
            before = wanted;
            // An outer patch is cut before it needs near meshes.
            for (key, record, _) in world.residency.records() {
                assert!(key[2] != 4 || !record.bands.near_band, "{key:?} holds near meshes");
            }
            cuts += world.jobs.requests.iter().filter(|key| key[2] == 8).count();
        }
    }
    assert!(cuts > 1000 && between > 10, "{cuts} finest patches asked for, {between} cut between crossings");
}

#[test]
fn a_still_view_draws_a_third_of_the_finest_grids_patches() {
    let mut world = World::with(settings_8(), all_blocks());
    let mut fine = [0, 0];
    for (x, z) in [(0.0, 0.0), (130.0, 255.0), (-700.0, 411.0), (1000.0, -90.0)] {
        world.settle(eye(x, z));
        for key in world.drawn().into_iter().filter(|key| key[2] > 1) {
            fine[0] += 1;
            fine[1] += if key[2] == 4 { 4 } else { 1 };
        }
    }
    assert!(fine[0] * 5 < fine[1] * 2, "{} patches over {} of 64 m", fine[0], fine[1]);
}

#[test]
fn an_edit_rebuilds_its_blocks_patches_of_both_sides_once() {
    let mut world = World::with(settings_8(), all_blocks());
    // At the block's corner: its near quarter is cut, the rest is not.
    let camera = eye(20.0, 20.0);
    world.settle(camera);
    let block = [10, 10];
    let own: BTreeSet<PatchKey> =
        world.drawn().into_iter().filter(|&key| patch_over(key, 1) == [10, 10, 1]).collect();
    assert!(own.iter().any(|key| key[2] == 4) && own.iter().any(|key| key[2] == 8), "{own:?}");
    world.jobs.requests.clear();
    world.residency.set_surface_generation(block, 9);
    world.settle(camera);
    assert_eq!(world.jobs.requests.len(), own.len());
    assert_eq!(world.jobs.requests.iter().copied().collect::<BTreeSet<_>>(), own);
}

#[test]
fn swinging_over_a_cut_builds_nothing_twice() {
    // The cut of some outer patch lies between two spots 30 m apart, on either side of a cell's
    // edge; both sides of it stay, one drawn and one in the cache.
    let mut world = World::with(settings_8(), all_blocks());
    let spots = [eye(50.0, 20.0), eye(80.0, 20.0)];
    let mut sets = Vec::new();
    for spot in spots {
        world.settle(spot);
        sets.push(world.drawn());
    }
    assert_ne!(sets[0], sets[1]);
    world.jobs.requests.clear();
    for turn in 0..10 {
        world.settle(spots[turn % 2]);
    }
    world.jobs.requests.retain(|key| key[2] > 1);
    let asked: BTreeSet<PatchKey> = world.jobs.requests.iter().copied().collect();
    assert_eq!(asked.len(), world.jobs.requests.len(), "a patch built twice");
}

#[test]
fn a_kept_product_of_either_side_stays_wanted() {
    let mut kept = [0, 0];
    let mut rng = StdRng::seed_from_u64(5);
    let mut world = World::with(settings_8(), all_blocks());
    let mut camera = [0.0f32, 0.0];
    for step in 0..600 {
        camera = camera.map(|at| (at + rng.gen_range(-60.0..75.0f32)).clamp(-4000.0, 4000.0));
        let held: Vec<PatchKey> = world
            .layer
            .pending
            .iter()
            .map(|pending| pending.delivery.key)
            .filter(|&key| world.residency.keeps(key, Some(eye(camera[0], camera[1])), |_| true))
            .collect();
        world.frame(eye(camera[0], camera[1]), |_| false);
        let wanted: BTreeSet<PatchKey> = world.residency.wanted().collect();
        for key in held {
            assert!(wanted.contains(&key), "step {step}: {key:?} kept and dropped");
            kept[usize::from(key[2] == 8)] += usize::from(key[2] > 1);
        }
        world.jobs.complete(&mut world.layer, |_| rng.gen_range(0..3) > 0);
    }
    assert!(kept[0] > 100 && kept[1] > 100, "{kept:?}");
}

#[test]
fn a_turn_prepares_no_outer_patch_with_near_meshes() {
    let mut world = World::with(settings_8(), all_blocks());
    let mut ahead = 0;
    for step in 0..480 {
        // Four still frames a spot; the jobs finish on every other frame.
        world.frame_prepared(orbit((step / 4) as f32 * 0.04), step % 2 == 0);
        for (_, order) in &world.jobs.out {
            assert!(order.key[2] != 4 || !order.bands.near_band, "{order:?}");
            ahead += usize::from(order.ahead && order.key[2] == 8);
        }
    }
    assert!(ahead > 0, "the turn prepared finest patches");
}

#[test]
fn plants_from_before_an_edit_do_not_come_back_over_fresh_ones() {
    // The area is built at one side, left for the other, edited there and entered again: the
    // fresh patches stay until the first side is built anew. Both ways over the cut.
    let near = eye(20.0, 20.0);
    let away = eye(-380.0, 20.0);
    let block = [10, 10];
    for (first, second) in [(near, away), (away, near)] {
        let mut world = World::with(settings_8(), all_blocks());
        world.settle(first);
        world.settle(second);
        world.residency.set_surface_generation(block, 9);
        world.settle(second);
        let mut frames = 0;
        while frames < 4 || world.residency.has_pending_work() {
            world.frame(first, |at| at == 0);
            frames += 1;
            assert!(frames < 400);
            check_every_spot_once(&world, [first[0], first[2]], 300.0);
            let records: BTreeMap<PatchKey, Record> =
                world.residency.records().map(|(key, record, _)| (key, record)).collect();
            for key in world.drawn().into_iter().filter(|&key| patch_over(key, 1) == [10, 10, 1]) {
                assert_eq!(records[&key].surface, 9, "{key:?} from before the edit, frame {frames}");
            }
        }
    }
}

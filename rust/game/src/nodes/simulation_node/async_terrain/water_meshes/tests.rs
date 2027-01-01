// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the water meshes' book: what is asked for, in which order, and what is never uploaded.

use super::*;
use crate::nodes::sim::render::stream::schedule::{FrameBudget, HOLE_RESERVE_US, mesh_us};
use WaterState::{Dry, Empty, Mesh};

const A: PatchKey = [4, 3];

// A mesh as the builder would give it for `key`: `cover + depth + step` triangles without an index.
fn mesh(key: WaterPatchMeshCacheKey) -> CachedWaterPatchMesh {
    let corners = 3 * (key.cover_generation + key.depth_signature) as usize + 3 * key.lod_step;
    CachedWaterPatchMesh {
        key,
        vertices: vec![Vector3::ZERO; corners],
        normals: vec![Vector3::UP; corners],
        uvs: vec![Vector2::ZERO; corners],
        indices: Vec::new(),
        world_size_x: 512.0,
        world_size_z: 512.0,
        stats: Default::default(),
    }
}

fn grid() -> PatchGrid {
    PatchGrid { cols: 20, rows: 20, interval: 64, cell: 8.0, world: [10_240.0; 2] }
}

// The distance of a patch from the world's corner.
fn near_corner(key: PatchKey) -> f64 {
    f64::from(key[0] + key[1])
}

fn start(book: &mut MeshBook) -> Vec<WaterPatchMeshCacheKey> {
    book.start(None, &near_corner)
}

fn ready(book: &mut MeshBook, cause: MeshCause) -> Vec<PatchKey> {
    let mut out = Vec::new();
    book.ready(cause, &near_corner, &mut out);
    out.iter().map(|ready| ready.key).collect()
}

fn news(book: &mut MeshBook) -> Vec<(PatchKey, WaterState)> {
    let mut out = Vec::new();
    book.take_news(&mut out);
    out
}

// Builds what waits and uploads it all.
fn serve(book: &mut MeshBook) {
    for key in start(book) {
        book.finish(book.world, mesh(key));
    }
    for cause in [MeshCause::Hole, MeshCause::Upgrade, MeshCause::Kept] {
        for key in ready(book, cause) {
            book.take(key).expect("a ready mesh");
        }
    }
}

// A book with a shown, wet `A` at step 8 that holds its mesh.
fn shown_with_mesh() -> MeshBook {
    let mut book = MeshBook::default();
    assert!(!book.drawn(A, 1, 1, true));
    assert_eq!(book.show(A, 8), Some(Empty));
    serve(&mut book);
    assert_eq!(book.built(A), Some(Mesh));
    book
}

fn request(book: &MeshBook) -> Option<(MeshCause, usize, Stage)> {
    let patch = &book.patches[&A];
    patch.request.map(|request| (patch.cause(), request.step, request.stage))
}

#[test]
fn the_record_says_why_a_mesh_is_wanted() {
    let mut book = MeshBook::default();
    book.drawn(A, 1, 1, true);
    assert_eq!(request(&book), None, "a hidden patch wants none by itself");
    book.ask_kept(&A, &mut Vec::new());
    assert_eq!(request(&book), Some((MeshCause::Kept, KEPT_WATER_STEP, Stage::Waiting)));
    book.show(A, 2);
    assert_eq!(request(&book), Some((MeshCause::Hole, 2, Stage::Waiting)));
    serve(&mut book);
    assert_eq!(request(&book), None);
    book.set_step(A, 4);
    assert_eq!(request(&book), Some((MeshCause::Upgrade, 4, Stage::Waiting)));
    book.drawn(A, 1, 2, true);
    assert_eq!(request(&book), Some((MeshCause::Hole, 4, Stage::Waiting)), "its mesh is stale");
    book.drawn(A, 1, 3, false);
    assert_eq!(request(&book), None, "a dry patch wants none");
    assert_eq!(book.show([9, 9], 1), None, "nothing is built there");
}

// The cases the two old queues lost time or meshes on: a step that moves on while its mesh is built
// (`TERRAIN-41` L1) asks for the new step alone, and back at the step held it asks for nothing.
#[test]
fn a_patch_has_one_request_through_every_change_of_step() {
    let mut book = shown_with_mesh();
    book.set_step(A, 4);
    let of_4 = start(&mut book);
    assert_eq!(of_4.len(), 1);
    book.set_step(A, 2);
    assert_eq!(request(&book), Some((MeshCause::Upgrade, 2, Stage::Waiting)));
    let of_2 = start(&mut book);
    assert_eq!(of_2.iter().map(|key| key.lod_step).collect::<Vec<_>>(), [2]);
    book.finish(0, mesh(of_4[0]));
    assert_eq!(request(&book), Some((MeshCause::Upgrade, 2, Stage::Building)));
    assert!(ready(&mut book, MeshCause::Upgrade).is_empty(), "the old step's mesh is not hung");
    book.set_step(A, 8);
    assert_eq!(request(&book), None, "its node draws step 8");
    book.finish(0, mesh(of_2[0]));
    assert!(book.take(A).is_none());
    // Both were built, so a return to either needs no job.
    book.set_step(A, 4);
    assert_eq!(request(&book), Some((MeshCause::Upgrade, 4, Stage::Ready)));
    assert!(start(&mut book).is_empty());
    let taken = book.take(A).expect("the mesh of step 4");
    assert_eq!((taken.mesh.key, taken.first), (of_4[0], false));
}

// `RENDER-153`: a change while the mesh is out asks anew, and the old one is dropped when it comes.
#[test]
fn a_mesh_of_another_cover_or_depth_is_never_uploaded() {
    for (cover, signature) in [(2, 1), (1, 2)] {
        let mut book = MeshBook::default();
        book.drawn(A, 1, 1, true);
        book.show(A, 8);
        let old = start(&mut book);
        assert!(!book.drawn(A, cover, signature, true));
        let new = start(&mut book);
        assert_eq!((new[0].cover_generation, new[0].depth_signature), (cover, signature));
        book.finish(0, mesh(old[0]));
        assert!(book.take(A).is_none(), "the old payload's mesh");
        book.finish(0, mesh(new[0]));
        assert_eq!(book.take(A).expect("the new one").mesh.key, new[0]);
        // One built and not hung yet goes with the change too.
        book.set_step(A, 4);
        let of_4 = start(&mut book);
        book.finish(0, mesh(of_4[0]));
        book.drawn(A, 3, 3, true);
        assert!(book.take(A).is_none());
        assert_eq!(request(&book), Some((MeshCause::Hole, 4, Stage::Waiting)));
    }
}

// `TERRAIN-63` risk 2: a patch released, or its world replaced, while its job runs leaves nothing
// behind, and the patch built again in the meantime gets its own.
#[test]
fn a_job_of_a_released_patch_or_an_old_world_changes_nothing() {
    let mut book = MeshBook::default();
    book.drawn(A, 1, 1, true);
    book.show(A, 8);
    let first = start(&mut book);
    book.release(A);
    book.finish(0, mesh(first[0]));
    assert!(book.patches.is_empty() && book.open.is_empty());
    assert_eq!(book.totals, Totals::default());
    book.drawn(A, 1, 1, true);
    book.show(A, 8);
    let second = start(&mut book);
    book.world_gone();
    assert_eq!(request(&book), Some((MeshCause::Hole, 8, Stage::Waiting)), "asked of the new world");
    book.finish(0, mesh(second[0]));
    book.unread(0, &second[0], Unread::Behind);
    assert_eq!(request(&book), Some((MeshCause::Hole, 8, Stage::Waiting)));
    book.reset();
    book.finish(1, mesh(second[0]));
    assert!(book.patches.is_empty() && !book.view_waits());
}

#[test]
fn a_busy_core_is_asked_again_and_a_newer_one_waits_for_the_payload() {
    let mut book = MeshBook::default();
    book.drawn(A, 1, 1, true);
    book.show(A, 8);
    let asked = start(&mut book);
    assert!(start(&mut book).is_empty(), "one job a request");
    book.unread(0, &asked[0], Unread::Busy);
    assert_eq!(start(&mut book), asked);
    book.unread(0, &asked[0], Unread::Behind);
    assert!(start(&mut book).is_empty() && book.view_waits());
    // A payload drawn anew asks again, be it the same.
    book.drawn(A, 1, 1, true);
    assert_eq!(start(&mut book), asked);
    book.unread(0, &asked[0], Unread::Behind);
    book.drawn(A, 2, 1, true);
    assert_eq!(start(&mut book)[0].cover_generation, 2);
    // A late answer to the old request leaves the new one alone.
    book.unread(0, &asked[0], Unread::Busy);
    assert!(start(&mut book).is_empty());
}

#[test]
fn a_kept_request_ends_with_its_patch() {
    let asked = || {
        let mut book = MeshBook::default();
        let mut refused = Vec::new();
        book.drawn(A, 1, 1, true);
        book.ask_kept(&[A[0], A[1], 9, 9], &mut refused);
        assert_eq!(refused, [9, 9, -1], "only what is built takes one");
        book
    };
    // Served, it is a kept mesh until the patch is shown or asked to give it up.
    let mut book = asked();
    serve(&mut book);
    let bytes = book.bytes();
    assert!(bytes[0] == 0 && bytes[1] > 0);
    let mut refused = Vec::new();
    book.ask_kept(&A, &mut refused);
    assert_eq!(refused, [A[0], A[1], Mesh.code()]);
    assert_eq!(book.drop_kept(A), Some(bytes[1]));
    assert_eq!((book.drop_kept(A), book.bytes()), (None, [0; 2]));
    book.ask_kept(&A, &mut Vec::new());
    serve(&mut book);
    assert_eq!(book.show(A, KEPT_WATER_STEP), Some(Mesh));
    assert_eq!((book.bytes(), book.drop_kept(A)), ([bytes[1], 0], None), "the patch's own now");
    // A new payload of a hidden patch ends the request, and says so even of an unchanged state.
    let mut book = asked();
    book.drawn(A, 1, 2, true);
    assert_eq!((request(&book), news(&mut book)), (None, vec![(A, Empty)]));
    let mut book = asked();
    book.release(A);
    assert!(book.open.is_empty() && !book.view_waits());
}

// What the ground hears (`TERRAIN-58`), and which node gives its mesh up at once.
#[test]
fn the_ground_hears_of_water_that_dried_or_came_but_not_of_a_stale_mesh() {
    let mut book = shown_with_mesh();
    assert!(!book.drawn(A, 1, 2, true), "the old mesh stays until the new one comes");
    assert_eq!((book.built(A), news(&mut book)), (Some(Empty), vec![]));
    assert!(book.drawn(A, 1, 3, false));
    assert_eq!(news(&mut book), [(A, Dry)]);
    assert!(!book.drawn(A, 1, 4, true));
    assert_eq!(news(&mut book), [(A, Empty)]);
    serve(&mut book);
    book.hide(A);
    assert_eq!(book.built(A), Some(Mesh), "a hidden patch keeps its mesh");
    assert!(book.drawn(A, 1, 5, true), "until its payload changes");
    assert_eq!(news(&mut book), [(A, Empty)]);
    assert_eq!(book.bytes(), [0; 2]);
}

#[test]
fn holes_start_before_upgrades_before_kept_ones_and_near_before_far() {
    let mut book = MeshBook::default();
    let (far, near) = ([9, 0], [1, 0]);
    for (row, shown) in [(1, true), (2, true), (3, false)] {
        for [x, _] in [far, near] {
            book.drawn([x, row], 1, 1, true);
            if shown {
                book.show([x, row], 8);
            }
        }
    }
    // Row 1 holds its mesh and wants another step, row 2 holds none, row 3 is hidden.
    for key in start(&mut book).into_iter().filter(|key| key.patch_z == 1) {
        book.finish(0, mesh(key));
        book.take(patch_key(&key)).expect("its mesh");
        book.set_step(patch_key(&key), 4);
    }
    book.world_gone();
    book.ask_kept(&[9, 3, 1, 3], &mut Vec::new());
    let order = start(&mut book);
    let places = order.iter().map(|key| (key.patch_z, key.patch_x)).collect::<Vec<_>>();
    assert_eq!(places, [(2, 1), (2, 9), (1, 1), (1, 9), (3, 1), (3, 9)]);
    for key in order.into_iter().rev() {
        book.finish(1, mesh(key));
    }
    assert_eq!(ready(&mut book, MeshCause::Hole), [[1, 2], [9, 2]]);
    assert_eq!(ready(&mut book, MeshCause::Upgrade), [[1, 1], [9, 1]]);
    assert_eq!(ready(&mut book, MeshCause::Kept), [[1, 3], [9, 3]]);
}

#[test]
fn few_meshes_are_out_at_once_and_a_preload_has_its_own_bounds() {
    let wanting = |step| {
        let mut book = MeshBook::default();
        for at in 0..400 {
            book.drawn([at % 20, at / 20], 1, 1, true);
            book.show([at % 20, at / 20], step);
        }
        book
    };
    let mut book = wanting(8);
    let out = start(&mut book);
    assert_eq!(out.len(), BUILDING_MAX);
    book.finish(0, mesh(out[0]));
    assert_eq!(start(&mut book).len(), 1, "a built one makes room");
    // A preload also counts those that wait for their upload, and the bytes their steps can give.
    let grid = grid();
    for (step, most) in [
        (8, PRELOAD_OUT_MAX),
        (1, (PRELOAD_OUT_BYTES / water_mesh_bytes_max(&grid, 1)) as usize),
    ] {
        let mut book = wanting(step);
        let out = book.start(Some(&grid), &near_corner);
        assert_eq!(out.len(), most.min(PRELOAD_OUT_MAX), "step {step}");
        book.finish(0, mesh(out[0]));
        assert!(book.start(Some(&grid), &near_corner).is_empty());
        book.take(patch_key(&out[0])).expect("its mesh");
        assert_eq!(book.start(Some(&grid), &near_corner).len(), 1);
    }
}

// The uploads' account: an upgrade never takes the time kept for holes, except as a frame's only
// unit.
#[test]
fn an_upgrades_upload_leaves_the_holes_reserve() {
    let grid = grid();
    let price = mesh_us(water_mesh_bytes_max(&grid, 1) as usize);
    let mut spent = FrameBudget::new(2000.0);
    assert!(spent.admits_upgrade(price, HOLE_RESERVE_US), "a frame's only unit runs");
    while spent.admits_upgrade(price, HOLE_RESERVE_US) {
        spent.record(price, price);
    }
    assert!(spent.spent_us() <= 2000.0 - HOLE_RESERVE_US);
    assert!(spent.admits(price), "a hole's mesh still goes");
}

// Any order of changes, jobs and uploads: the sums are the records', no mesh is hung that is not its
// patch's, and once it is quiet every shown wet patch draws its step's mesh and nothing is out.
#[test]
fn a_random_walk_ends_with_every_shown_wet_patch_drawn() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut pick = |of: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % of
    };
    let mut book = MeshBook::default();
    let mut jobs: Vec<(u64, WaterPatchMeshCacheKey)> = Vec::new();
    for _ in 0..30_000 {
        let key = [pick(4) as i32, pick(3) as i32];
        let step = 1 << pick(4);
        match pick(16) {
            0..=2 => drop(book.drawn(key, pick(3), pick(3), pick(4) > 0)),
            3..=4 => drop(book.show(key, step)),
            5 => book.hide(key),
            6 if book.patches.get(&key).is_some_and(|patch| !patch.shown) => book.release(key),
            7..=8 => book.set_step(key, step),
            9 => book.ask_kept(&key, &mut Vec::new()),
            10 => drop(book.drop_kept(key)),
            11 => jobs.extend(start(&mut book).into_iter().map(|key| (book.world, key))),
            12..=13 if !jobs.is_empty() => {
                let (world, asked) = jobs.swap_remove(pick(jobs.len() as u64) as usize);
                match pick(6) {
                    0 => book.unread(world, &asked, Unread::Busy),
                    1 => book.unread(world, &asked, Unread::Behind),
                    _ => book.finish(world, mesh(asked)),
                }
            }
            14 => {
                if let Some(taken) = book.take(key) {
                    assert!(book.patches[&key].is(&taken.mesh.key));
                }
            }
            15 if pick(200) == 0 => book.world_gone(),
            _ => {}
        }
        let mut sums = Totals::default();
        book.patches.values().for_each(|patch| sums.count(patch, true));
        assert_eq!(sums, book.totals);
        let open = book.patches.iter().filter(|(_, patch)| patch.request.is_some());
        assert_eq!(open.map(|(key, _)| *key).collect::<HashSet<_>>(), book.open);
    }
    for (world, asked) in std::mem::take(&mut jobs) {
        book.finish(world, mesh(asked));
    }
    // Where the core was ahead, the ground is drawn anew, and the water on it.
    let behind = book.patches.iter().filter(|(_, patch)| {
        patch.request.is_some_and(|request| request.stage == Stage::Behind)
    });
    for (key, cover, signature) in behind
        .map(|(key, patch)| (*key, patch.cover + 1, patch.signature))
        .collect::<Vec<_>>()
    {
        book.drawn(key, cover, signature, true);
    }
    serve(&mut book);
    serve(&mut book);
    assert!(book.open.is_empty() && !book.view_waits());
    let shown = book.patches.values().filter(|patch| patch.shown && patch.wet).collect::<Vec<_>>();
    assert!(!shown.is_empty());
    for patch in shown {
        let held = patch.held.expect("a mesh");
        assert_eq!(
            (held.cover, held.signature, held.step),
            (patch.cover, patch.signature, patch.step)
        );
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The book's decisions one by one, and a long walk with edits, strokes, late and lost chunks, its
//! drawn state read from the recording backend after every frame.

use super::*;
use crate::nodes::sim::render::stream::backend::recorder::{Command, Recorder};
use crate::nodes::sim::render::stream::backend::{Handle, Vector};
use crate::nodes::sim::render::stream::layers::floor::{MASK_SIDE, ModelLook, PARAMETERS};
use crate::nodes::sim::render::stream::schedule::CALL_US;
use crate::nodes::simulation_node::vegetation_api::floor_layout::{Draw, Duff, Group, Roots, hash};
use godot::builtin::{Aabb, Color};
use std::cell::Cell;

/// A square that an edit touched, and how often.
type Edit = (Rect2, i64);

#[derive(Default)]
struct World {
    now: Revisions,
    ground: Vec<Edit>,
    biome: Vec<Edit>,
    // Land west of the origin is a 95 m hill.
    hill: bool,
    reads: Cell<usize>,
}

fn sum(edits: &[Edit], origin: Vector2, span: f32) -> i64 {
    let square = Rect2::new(origin, Vector2::splat(span));
    edits.iter().filter(|(at, _)| meet(*at, square)).map(|(_, times)| times).sum()
}

impl FloorWorld for World {
    fn revisions(&self) -> Revisions {
        self.now
    }
    fn ceiling(&self, origin: Vector2, _span: f32) -> f32 {
        self.reads.set(self.reads.get() + 1);
        if self.hill && origin.x < 0.0 { 95.0 } else { 0.0 }
    }
    fn map_ceiling(&self) -> f32 {
        if self.hill { 95.0 } else { 0.0 }
    }
    fn ground_revision(&self, origin: Vector2, span: f32) -> i64 {
        self.reads.set(self.reads.get() + 1);
        sum(&self.ground, origin, span)
    }
    fn biome_generation(&self, origin: Vector2, span: f32) -> i64 {
        self.reads.set(self.reads.get() + 1);
        sum(&self.biome, origin, span)
    }
}

impl World {
    fn edit_ground(&mut self, at: Rect2) {
        self.now.land_cover += 1;
        self.ground.push((at, 1));
    }
    fn paint(&mut self, at: Rect2) {
        self.now.edit += 1;
        self.now.biome += 1;
        self.biome.push((at, 1));
    }
}

/// The background: each chunk is made `late` takes after it was asked for.
#[derive(Default)]
struct Pool {
    last: i64,
    late: usize,
    made: Vec<(i64, Key, FloorLevel, usize)>,
    wet: bool,
    held: bool,
    dropped: Vec<i64>,
}

impl FloorJobs for Pool {
    fn ask(&mut self, key: Key, level: FloorLevel) -> i64 {
        self.last += 1;
        self.made.push((self.last, key, level, self.late));
        self.last
    }
    fn take(&mut self, serial: i64) -> Taken {
        let Some(at) = self.made.iter().position(|made| made.0 == serial) else {
            return Taken::Gone;
        };
        if self.made[at].3 > 0 {
            self.made[at].3 -= 1;
            return Taken::Waiting;
        }
        let (_, key, level, _) = self.made.remove(at);
        Taken::Made(Box::new(FloorChunk { layout: layout(key, level, serial), wet: self.wet }))
    }
    fn cancel(&mut self, serial: i64) {
        self.dropped.push(serial);
        self.made.retain(|made| made.0 != serial);
    }
    fn settle_strokes(&mut self) -> bool {
        !self.held
    }
}

fn layout(key: Key, level: FloorLevel, salt: i64) -> FloorLayout {
    let rows = |count: usize| vec![1.0; 16 * count];
    let FloorLevel::Near(level) = level else {
        return FloorLayout::Far(FarLayout {
            land: rows(9),
            water: if key.0 % 2 == 0 { rows(3) } else { Vec::new() },
            cover: vec![[7, 9]; 65 * 65],
        });
    };
    let origin = corner(key, CHUNK_M);
    let bounds = Aabb::new(Vector3::new(origin.x, 0.0, origin.y), Vector3::new(12.0, 1.0, 12.0));
    let group = |draw, count, end_m: Option<f32>| Group {
        draw,
        buffer: rows(count),
        count,
        bounds,
        roots: end_m.map(|end_m| Roots { within: bounds, radius: 9.0, end_m }),
    };
    let mut groups = vec![group(Draw::Reduced(1), 2, None), group(Draw::WaterCard, 4, None)];
    if level < 4 {
        groups.push(group(Draw::Card, 40, None));
    }
    if level < 3 {
        groups.push(group(Draw::Reduced(0), 20, Some(36.0)));
    }
    if level == 0 {
        groups.push(group(Draw::Full(0), 20, Some(12.0)));
    }
    let mask = (0..25 * 25).map(|i| 1 + (hash(i, salt) % 250) as u8).collect();
    let solid = HashMap::from([((key.0 * 6, key.1 * 6), vec![Vector4::new(origin.x, 0.0, origin.y, 1.0)])]);
    let duff = Duff {
        places: vec![Vector3::ZERO; 3],
        colours: vec![Color::WHITE; 3],
        far: vec![Vector2::ZERO; 3],
        far_and_set: vec![Vector2::ZERO; 3],
    };
    FloorLayout::Near(NearLayout { groups, duff, mask, solid })
}

struct Still;
impl Clock for Still {
    fn now_us(&self) -> f64 {
        0.0
    }
}

fn book() -> FloorBook {
    let reach = FloorReach {
        bands_m: vec![12.0, 16.0, 36.0, 40.0],
        cards_m: 36.0,
        near_m: 90.0,
        far_m: 270.0,
        has_patches: true,
    };
    let models = vec![
        ModelLook { switch_m: 12.0, casts: false, sway_m: [0.9, 0.8], open_sky: true },
        ModelLook { switch_m: 36.0, casts: true, ..ModelLook::default() },
    ];
    FloorBook::new(reach, FloorLook { models, cards_m: 36.0, ..FloorLook::default() })
}

struct Floor {
    book: FloorBook,
    backend: Recorder,
    world: World,
    pool: Pool,
    eye: Vector3,
    shown: bool,
    budget_us: f64,
}

impl Floor {
    fn new() -> Self {
        let world = World {
            now: Revisions { biome: 1, edit: 1, installed: 1, heights: 1, land_cover: 1 },
            ..World::default()
        };
        Self {
            book: book(),
            backend: Recorder::new(),
            world,
            pool: Pool::default(),
            eye: Vector3::new(8.0, 2.0, 8.0),
            shown: true,
            budget_us: 1e12,
        }
    }

    fn frame(&mut self) -> FloorFrame {
        let view = FloorView { eye: self.eye, delta_s: 0.016, shown: self.shown };
        let mut budget = FrameBudget::new(self.budget_us);
        self.book.frame(&mut self.backend, &self.world, &mut self.pool, &view, &mut budget, &Still)
    }

    fn settle(&mut self) {
        for _ in 0..600 {
            self.frame();
            self.check();
            if self.book.rests() {
                return;
            }
        }
        panic!("the floor never rests: {:?}", self.book.counts());
    }

    // The last value an instance was given of a float parameter.
    fn cut_of(&self, instance: Handle) -> f32 {
        let at = PARAMETERS.iter().position(|&name| name == "floor_cut").unwrap() as u32;
        let told = &self.backend.instances[&instance].parameters;
        told.iter().rev().find(|told| told.0 == at).map_or(1.0, |told| told.1)
    }

    // What holds after every frame.
    fn check(&self) {
        let book = &self.book;
        let sets = (book.near.values()).flat_map(|c| [Some(&c.set), c.outgoing.as_ref()]);
        let sets = sets.chain((book.far.values()).flat_map(|c| [Some(&c.set), c.outgoing.as_ref()]));
        let sets: Vec<_> = sets.flatten().collect();
        let own: usize = sets.iter().map(|set| set.own_objects()).sum();
        let pool = book.pool();
        assert_eq!(self.backend.live(), 2 * (pool.live() + pool.spares()) + own, "nothing leaks");
        let drawn: usize = sets.iter().map(|set| book.draws.instances(set).len()).sum();
        assert_eq!(drawn, pool.live(), "every pooled draw belongs to a chunk");
        let cut = |set: &DrawSet, share: f32, what: &str| {
            for (instance, _) in book.draws.instances(set) {
                assert_eq!(self.cut_of(instance), share, "{what}");
            }
        };
        let seen = |set: &DrawSet, shown: bool, what: &str| {
            for (instance, in_reach) in book.draws.in_reach(set, self.eye) {
                let visible = self.backend.instances[&instance].visible;
                assert_eq!(visible, shown && in_reach, "{what} is seen where it should be");
            }
        };
        for chunk in book.near.values() {
            let fades = chunk.progress < FADE_STEPS && chunk.detail_from == 0.0;
            cut(&chunk.set, if fades { share(chunk.progress) } else { 1.0 }, "a near chunk's share");
            if let Some(old) = &chunk.outgoing {
                assert!(fades, "two draws of one place stand only through a fade");
                cut(old, -share(chunk.progress), "and share it");
            }
            let shown = book.near_shown && self.shown;
            for set in [Some(&chunk.set), chunk.outgoing.as_ref()].into_iter().flatten() {
                seen(set, shown, "a near chunk");
            }
        }
        for (&key, chunk) in &book.far {
            // A staged draw waits unseen.
            let shown = book.far_shown && self.shown;
            seen(&chunk.set, shown && chunk.progress > 0, "a far chunk");
            if let Some(old) = &chunk.outgoing {
                seen(old, shown, "the far chunk it replaces");
            }
            if chunk.progress > 0 {
                cut(&chunk.set, share(chunk.progress), "a far chunk's share");
            }
            if let Some(old) = &chunk.outgoing {
                assert!(chunk.progress < FADE_STEPS);
                cut(old, if chunk.progress == 0 { 1.0 } else { -share(chunk.progress) }, "and share");
            }
            let at = PARAMETERS.iter().position(|&name| name == "floor_rows").unwrap() as u32;
            for (instance, water) in book.draws.instances(&chunk.set) {
                let told = self.backend.instances[&instance].vectors.get(&at).copied();
                let rows = rows_over(&book.near, key, water);
                assert_eq!(told.unwrap_or(Vector::Float4([0.0; 4])), Vector::Float4(rows));
            }
        }
    }

    // What holds once it rests: every chunk in reach is drawn once, at its level, of this world.
    fn check_whole(&self) {
        let book = &self.book;
        let near: Vec<_> = book.near_wanted.iter().collect();
        for (key, want) in &near {
            let chunk = &book.near[key];
            assert_eq!((chunk.level, chunk.progress), (Some(want.level), FADE_STEPS), "{key:?}");
            assert!(chunk.outgoing.is_none() && !chunk.stale_cover && chunk.soil.is_none());
            let now = biome_about(&self.world, corner(*key, CHUNK_M), CHUNK_M);
            assert_eq!(chunk.stamps.biome, now);
        }
        assert!(!book.near_shown || near.len() == book.near.len());
        for (key, _) in book.far_wanted.iter() {
            let chunk = &book.far[&key];
            assert_eq!((chunk.revision, chunk.progress), (Some(self.world.now.edit), FADE_STEPS));
            assert!(chunk.outgoing.is_none());
        }
    }

    // The mask as a plain walk over its texels composes it.
    fn plain_mask(&self) -> Vec<u8> {
        let at = cell_of(self.eye, CHUNK_M);
        let mut texels = vec![0; MASK_SIDE * MASK_SIDE];
        for (i, texel) in texels.iter_mut().enumerate() {
            let (x, z) = ((i % MASK_SIDE) as i32, (i / MASK_SIDE) as i32);
            let key = (at.0 - 5 + x / 24, at.1 - 5 + z / 24);
            let Some(chunk) = self.book.near.get(&key).filter(|chunk| !chunk.stale_cover) else {
                continue;
            };
            let (x, z) = (x % 24, z % 24);
            let of = |cover: &Vec<u8>| cover[(z * 25 + x) as usize];
            let late = hash(x.into(), z.into()) % 4 >= chunk.progress.into();
            *texel = if chunk.detail_from == 0.0 && late {
                chunk.previous_cover.as_ref().map_or(0, of)
            } else {
                of(&chunk.cover)
            };
        }
        texels
    }
}

fn square(x: f32, z: f32, side: f32) -> Rect2 {
    Rect2::new(Vector2::new(x, z), Vector2::splat(side))
}

fn near_chunk(level: Option<u8>, individuals: bool, before: [bool; 2], progress: u8) -> NearChunk {
    NearChunk {
        level,
        individuals,
        progress,
        detail_from: 0.0,
        set: DrawSet::default(),
        outgoing: None,
        before,
        soil: None,
        cover: Vec::new(),
        previous_cover: None,
        stale_cover: false,
        solid: HashMap::new(),
        stamps: Stamps { ground: 0, wet: false, biome: 0, soil: 0 },
    }
}

fn far_chunk(revision: Option<i64>, progress: u8) -> FarChunk {
    FarChunk {
        revision,
        progress,
        set: DrawSet::default(),
        outgoing: None,
        paint: None,
        rows_stale: false,
        stamps: Stamps { ground: 0, wet: false, biome: 0, soil: 0 },
    }
}

#[test]
fn a_far_chunk_yields_to_what_the_near_ones_over_it_draw() {
    let of = |chunk: NearChunk| {
        let near = BTreeMap::from([((-1, -1), chunk)]);
        [false, true].map(|water| {
            let rows = rows_over(&near, (-1, -1), water);
            assert_eq!(rows[..3], [0.0; 3], "its last row, its last column");
            rows[3] as u32 >> 12
        })
    };
    assert_eq!(rows_over(&BTreeMap::new(), (-1, -1), true), [0.0; 4]);
    assert_eq!(of(near_chunk(None, false, [false; 2], 4)), [0, 4], "the water's plants stand anyway");
    assert_eq!(of(near_chunk(None, true, [false, true], 1)), [1, 4]);
    assert_eq!(of(near_chunk(None, true, [true; 2], 2)), [4, 4], "a replaced draw stays whole");
    assert_eq!(of(near_chunk(None, false, [true; 2], 2)), [8 | 2, 4], "the land's go");
    assert_eq!(of(near_chunk(None, false, [true; 2], 4)), [0, 4]);
}

#[test]
fn an_edited_chunk_comes_first_and_one_that_only_trims_last() {
    let mut floor = Floor::new();
    let (missing, held) = ((0, 0), (-1, -1));
    let book = &mut floor.book;
    let want = |book: &mut FloorBook, wants: &[(Key, NearWant)]| {
        book.near_wanted.centre((0, 0));
        for &(key, want) in wants {
            let at = (key.1 + 4) * 9 + key.0 + 4;
            book.near_wanted.set(at as usize, want);
        }
    };
    let wants = |a, b| [(missing, NearWant { d: 0.0, level: a }), (held, NearWant { d: 12.0, level: b })];
    let next = |book: &mut FloorBook| book.next_near(&World::default()).map(|next| (next.key, next.edit));
    book.near.insert(held, near_chunk(None, true, [true; 2], FADE_STEPS));
    want(book, &wants(0, 1));
    assert_eq!(next(book), Some((held, true)), "a stale draw precedes a nearer missing one");
    book.near.get_mut(&held).unwrap().level = Some(0);
    assert_eq!(next(book), Some((missing, false)), "finer than it needs: it can wait");
    want(book, &wants(0, 1)[1..]);
    assert_eq!(book.next_near(&World::default()).map(|next| next.d), Some(TRIM_LAST_M));
    want(book, &wants(0, 0)[1..]);
    assert_eq!(next(book), None, "at its level");
    book.near.get_mut(&held).unwrap().level = Some(1);
    assert_eq!(next(book), Some((held, false)), "too coarse");
    book.near.get_mut(&held).unwrap().progress = 2;
    assert_eq!(next(book), None, "a fade ends first");
}

#[test]
fn a_far_chunk_drawn_before_an_edit_comes_before_a_missing_one() {
    let mut book = book();
    book.revisions = Some(Revisions { edit: 2, ..Revisions::default() });
    book.far.insert((-1, -1), far_chunk(Some(1), FADE_STEPS));
    book.far_wanted.centre((0, 0));
    book.far_wanted.set(3 * 7 + 3, 0.0);
    book.far_wanted.set(2 * 7 + 2, 50.0);
    let next = book.next_far(&World::default()).unwrap();
    assert_eq!((next.key, next.edit), ((-1, -1), true));
}

// The corner of a 24 m square beyond a 95 m edge is high, and its near side is not.
#[test]
fn full_models_need_near_ground_and_heights_are_read_once() {
    let world = World { hill: true, ..World::default() };
    let (mut book, eye) = (book(), Vector3::new(8.0, 101.0, 8.0));
    assert!(book.near_heights.distance((-1, -1), eye, &world) < 13.0);
    assert!(book.near_heights.distance((0, 0), eye, &world) > 90.0);
    assert_eq!(world.reads.get(), 2);
    assert!(!book.needs_full(&world, (-1, -1), eye));
    let above = Vector3::new(0.0, 101.0, 0.0);
    assert!(book.needs_full(&world, (-1, -1), above));
    let reads = world.reads.get();
    assert!(book.needs_full(&world, (-1, -1), above));
    assert_eq!(world.reads.get(), reads);
}

#[test]
fn a_draw_hides_past_its_plants_and_returns() {
    let mut floor = Floor::new();
    floor.settle();
    let full = |floor: &Floor| {
        let mut shown = floor.backend.instances.values();
        // The full model's mesh is the catalogue's first.
        let of = |base| floor.backend.multimeshes[&base].mesh == Some(0);
        shown.any(|it| it.visible && it.range[1] == 21.0 && of(it.base))
    };
    assert!(full(&floor));
    // Still a chunk of the nearest level's reach, and over every plant's end.
    floor.eye.y = 13.5;
    floor.frame();
    assert!(!full(&floor));
    floor.eye.y = 2.0;
    floor.settle();
    assert!(full(&floor));
}

#[test]
fn painted_soil_comes_out_on_its_own_clock() {
    let mut floor = Floor::new();
    floor.settle();
    let duff = floor.book.near[&(0, 0)].set.duff_instance().unwrap();
    // The new plants are late.
    floor.pool.late = 1000;
    floor.world.paint(square(4.0, 4.0, 4.0));
    for _ in 1..FADE_STEPS {
        floor.frame();
        assert!(floor.backend.instances[&duff].visible);
    }
    floor.frame();
    assert!(!floor.backend.instances[&duff].visible);
    assert_eq!(floor.book.near[&(0, 0)].level, None, "the old plants wait");
    assert!(floor.book.mask().0 == floor.plain_mask(), "and thin no grass");
    floor.pool.late = 0;
    floor.pool.made.iter_mut().for_each(|made| made.3 = 0);
    floor.settle();
    floor.check_whole();
}

// The close ring's painted far chunks change together, unless a newer edit supersedes them.
#[test]
fn painted_far_chunks_wait_for_each_other() {
    let mut book = book();
    let mut backend = Recorder::new();
    book.revisions = Some(Revisions { edit: 2, ..Revisions::default() });
    book.far.insert((-1, -1), far_chunk(Some(2), 0));
    let progress = |book: &FloorBook| book.far[&(-1, -1)].progress;
    book.paint_pending = true;
    book.advance_fades(&mut backend);
    assert_eq!(progress(&book), 0);
    book.paint_pending = false;
    book.advance_fades(&mut backend);
    assert_eq!(progress(&book), 1);
    book.far.insert((-1, -1), far_chunk(Some(2), 0));
    book.paint_pending = true;
    book.revisions = Some(Revisions { edit: 3, ..Revisions::default() });
    book.advance_fades(&mut backend);
    assert_eq!(progress(&book), 1);
}

#[test]
fn a_brush_stroke_rebuilds_only_what_it_touched() {
    let mut floor = Floor::new();
    floor.settle();
    let (asked, all) = (floor.pool.last, floor.book.counts().1);
    floor.world.paint(square(100.0, 4.0, 4.0));
    floor.settle();
    floor.check_whole();
    let renewed = (floor.pool.last - asked) as usize;
    assert!((1..30).contains(&renewed) && renewed < all[0], "{renewed} of {all:?}");
    // So does a pad or a road on dry ground.
    let asked = floor.pool.last;
    floor.world.edit_ground(square(100.0, 4.0, 4.0));
    floor.settle();
    let renewed = (floor.pool.last - asked) as usize;
    assert!((1..30).contains(&renewed) && renewed < all[0], "{renewed} of {all:?}");
    // An edit of the ground far off renews nothing, and beside a wet floor everything in its reach.
    let asked = floor.pool.last;
    floor.world.edit_ground(square(600.0, 0.0, 4.0));
    floor.settle();
    assert_eq!(floor.pool.last, asked);
    floor.pool.wet = true;
    floor.world.now.installed += 1;
    floor.world.now.biome += 1;
    floor.settle();
    let asked = floor.pool.last;
    floor.world.edit_ground(square(400.0, 0.0, 4.0));
    floor.settle();
    assert!(floor.pool.last > asked + 40);
    floor.check_whole();
}

// Published in the order asked for, edited ones first; the first that is late holds the rest, and one
// whose world changed goes.
#[test]
fn chunks_are_published_in_order_and_only_while_they_stand() {
    let mut floor = Floor::new();
    let edit = Some(Revisions { edit: 1, ..Revisions::default() });
    floor.book.revisions = edit;
    let ask = |floor: &mut Floor, x: i32, edit: bool| {
        let next = Next { key: (x, 0), d: 200.0, edit };
        floor.book.ask_for(&floor.world, &mut floor.pool, next, FloorLevel::Far);
    };
    let publish = |floor: &mut Floor, budget_us: f64, units: u32| {
        let mut budget = FrameBudget::within(&FrameBudget::new(budget_us), units);
        let Floor { book, backend, world, pool, .. } = floor;
        let mut out = FloorFrame::default();
        let taken =
            book.publish(backend, world, pool, Vector3::ZERO, &mut budget, &Still, &mut out);
        let keys: Vec<_> = book.jobs.iter().map(|job| job.key.0).collect();
        (taken, out.published, keys)
    };
    floor.pool.late = 1;
    (0..5).for_each(|x| ask(&mut floor, x, false));
    assert!(floor.book.under_way((4, 0), true) && !floor.book.under_way((4, 0), false));
    floor.pool.made.iter_mut().skip(1).for_each(|made| made.3 = 0);
    floor.book.jobs[3].stale = true;
    assert_eq!(publish(&mut floor, 1e9, 0), (false, 0, vec![0, 1, 2, 4]), "the first is late");
    assert_eq!(floor.pool.dropped, [4]);
    // The second went with its world. The others prove wet, and the water within reach of the third
    // alone changed since.
    floor.pool.made.retain(|made| made.0 != 2);
    floor.pool.wet = true;
    floor.book.jobs[2].wet_ground = -1;
    assert_eq!(publish(&mut floor, 1e9, 0), (true, 2, vec![]));
    assert_eq!(floor.book.far.keys().map(|key| key.0).collect::<Vec<_>>(), [0, 4]);
    // Edited ones go ahead in their own order; a frame always publishes one, and more by its budget.
    floor.pool.late = 0;
    for (x, edit) in [(6, false), (7, true), (8, true)] {
        ask(&mut floor, x, edit);
    }
    assert_eq!(publish(&mut floor, 0.0, 1), (false, 0, vec![7, 8, 6]));
    assert_eq!(publish(&mut floor, 0.0, 0), (true, 1, vec![8, 6]));
    // A stroke held over one, or released since it was asked for, sends it away.
    floor.book.strokes = Strokes { number: 1, released: 0, held: Some(square(800.0, 50.0, 1.0)) };
    floor.book.strokes_pending = true;
    assert_eq!(publish(&mut floor, 0.0, 0), (true, 1, vec![]), "8 is under the brush, 6 is not");
    ask(&mut floor, 9, false);
    floor.book.strokes = Strokes { number: 1, released: 1, held: None };
    assert_eq!(publish(&mut floor, 1e9, 0), (true, 0, vec![]));
}

#[test]
fn no_publish_costs_more_calls_than_its_price() {
    let mut backend = Recorder::new();
    let mut draws = FloorDraws::new(book().draws.look().clone());
    for level in 0..5 {
        let FloorLayout::Near(laid) = layout((0, 0), FloorLevel::Near(level), 1) else { panic!() };
        let start = NearStart {
            nearest_m: 40.0,
            strokes: 3,
            cut: 0.25,
            detail: [12.0, 0.25],
            eye: Vector3::ZERO,
            shown: true,
        };
        let before = backend.commands.len();
        let set = draws.near(&mut backend, &laid, &start);
        let calls = backend.commands.len() - before;
        assert!(calls as f64 * CALL_US <= FloorDraws::price_near(&laid, None), "{calls} calls");
        let before = backend.commands.len();
        let price = FloorDraws::price_near(&laid, Some(&set)) - FloorDraws::price_near(&laid, None);
        draws.release(&mut backend, set);
        assert!((backend.commands.len() - before - 2) as f64 * CALL_US <= price);
    }
    let FloorLayout::Far(laid) = layout((0, 0), FloorLevel::Far, 1) else { panic!() };
    let start = FarStart { key: (0, 0), strokes: 3, cut: 0.25, rows: [[1.0; 4]; 2], shown: true };
    let before = backend.commands.len();
    let set = draws.far(&mut backend, &laid, &start);
    assert!((backend.commands.len() - before) as f64 * CALL_US <= FloorDraws::price_far(&laid));
    draws.release(&mut backend, set);
    draws.clear(&mut backend);
    assert_eq!(backend.live(), 0);
}

#[test]
fn a_still_camera_over_a_finished_floor_costs_nothing() {
    let mut floor = Floor::new();
    floor.settle();
    let (commands, reads) = (floor.backend.commands.len(), floor.world.reads.get());
    for _ in 0..10 {
        assert_eq!(floor.frame(), FloorFrame::default());
    }
    assert_eq!((floor.backend.commands.len(), floor.world.reads.get()), (commands, reads));
    // Above the rings everything hides and is kept, and a return asks for nothing.
    let asked = floor.pool.last;
    floor.eye.y = 400.0;
    floor.settle();
    assert_eq!(floor.backend.instances.values().filter(|it| it.visible).count(), 0);
    assert!(floor.book.mask().0.iter().all(|&texel| texel == 0), "hidden chunks thin no grass");
    floor.eye.y = 2.0;
    floor.settle();
    floor.check_whole();
    assert_eq!(floor.pool.last, asked);
    // A map overlay hides it too, and its chunks go on following the camera.
    floor.shown = false;
    floor.eye.x += 96.0;
    floor.settle();
    assert!(floor.pool.last > asked);
    assert_eq!(floor.backend.instances.values().filter(|it| it.visible).count(), 0);
    floor.shown = true;
    floor.settle();
    floor.check_whole();
    assert!(floor.book.solid_stones_at(Vector2::new(97.0, 1.0)).count() == 1);
}

#[test]
fn a_fast_camera_starts_nothing_it_leaves_behind() {
    let mut floor = Floor::new();
    floor.pool.late = 2;
    for _ in 0..40 {
        floor.eye.x += 40.0;
        floor.frame();
    }
    // 2500 m/s: a near chunk's whole reach passes in less than STAY_S.
    assert!(floor.book.counts().1[0] == 0 && floor.pool.last < 20, "{}", floor.pool.last);
    floor.settle();
    floor.check_whole();
}

#[test]
fn a_long_walk_leaves_every_chunk_drawn_once_and_nothing_behind() {
    let mut floor = Floor::new();
    let mut at = 0i64;
    let mut dice = |sides: i64| {
        at += 1;
        hash(at, 77) % sides
    };
    for round in 0..60 {
        for _ in 0..1 + dice(30) {
            floor.pool.late = dice(4) as usize;
            floor.pool.wet = dice(3) == 0;
            floor.budget_us = [0.0, 300.0, 1e9][dice(3) as usize];
            let here = square(floor.eye.x + dice(200) as f32 - 100.0, floor.eye.z + dice(60) as f32, 20.0);
            match dice(14) {
                0..=4 => floor.eye += Vector3::new(dice(9) as f32 - 3.0, 0.0, dice(9) as f32 - 5.0),
                5 => floor.eye.y = [1.7, 30.0, 85.0, 150.0, 400.0][dice(5) as usize],
                6 => floor.world.paint(here),
                7 => floor.world.edit_ground(here),
                8 if !floor.pool.held => {
                    floor.pool.held = true;
                    let Strokes { number, released, .. } = floor.book.strokes;
                    let strokes = Strokes { number: number + 1, released, held: Some(here) };
                    floor.book.set_strokes(strokes);
                }
                9 if floor.pool.held => release_stroke(&mut floor),
                10 => floor.pool.made.truncate(dice(4) as usize),
                11 => floor.shown = dice(3) != 0,
                12 => floor.world.now.heights += 1,
                _ => {}
            }
            if floor.frame().mask {
                let plain = if floor.book.near_shown { floor.plain_mask() } else { vec![0; MASK_SIDE * MASK_SIDE] };
                assert!(floor.book.mask().0 == plain, "the mask is its chunks'");
            }
            floor.check();
        }
        if dice(8) == 0 {
            floor.book.reset(&mut floor.backend, &mut floor.pool);
            floor.world.now.installed += 1;
            floor.world.now.biome += 1;
            floor.check();
        }
        if round % 4 == 3 {
            if floor.pool.held {
                release_stroke(&mut floor);
            }
            (floor.budget_us, floor.pool.late) = (1000.0, 1);
            floor.settle();
            floor.check_whole();
        }
    }
    floor.book.clear(&mut floor.backend, &mut floor.pool);
    assert_eq!(floor.backend.live(), 0, "nothing outlives the floor");
    let freed = |command: &&Command| matches!(command, Command::Free(_));
    assert!(floor.backend.commands.iter().filter(freed).count() > 100);
}

fn release_stroke(floor: &mut Floor) {
    floor.pool.held = false;
    let Strokes { number, released, held } = floor.book.strokes;
    floor.world.edit_ground(held.expect("a held stroke's square"));
    floor.book.set_strokes(Strokes { number, released: released + 1, held: None });
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The floor's book: the chunks the camera wants, those asked for, those drawn, and the fades
//! between them.
//!
//! A frame, in order: what changed marks chunks for building anew; the camera's wanted chunks are
//! found and the others dropped; every fade takes its step; the chunks laid out are published in the
//! order they were asked for, as far as the budget goes, the first always; then the next chunks are
//! asked for, edited ones first, then nearest first. `O(chunks in reach)`: 81 near, 49 far. A frame
//! that sees what the last one saw, with nothing left to do, costs one comparison and allocates
//! nothing.

use super::mask::{Cover, MaskBounds};
use super::{
    FADE_STEPS, FloorDraws, FloorFrame, FloorJobs, FloorLook, FloorReach, FloorWorld, GrassMask, Key,
    Revisions, Strokes, corner,
};
use super::draws::{DrawSet, FarStart, NearStart};
use crate::nodes::sim::render::stream::backend::{Handle, RenderBackend, SlotPool};
use crate::nodes::sim::render::stream::schedule::{Clock, FrameBudget};
use crate::nodes::simulation_node::vegetation_api::floor_layout::{
    CHUNK_M, FAR_CHUNK_M, FarLayout, FloorLayout, FloorLevel, NearLayout, SOLID_CELL_M,
};
use crate::nodes::simulation_node::vegetation_api::floor_readings::{FloorChunk, Taken};
use godot::builtin::{Rect2, Vector2, Vector3, Vector4};
use std::collections::{BTreeMap, HashMap};

/// Chunks asked for and not published yet: enough that the background never waits for a frame.
pub(super) const JOBS: usize = 5;
/// A chunk the camera will have left in this time is not started: it takes six frames or more to lay
/// out and fade in (`RENDER-135`).
const STAY_S: f32 = 0.25;
/// Puts a chunk that only drops hidden detail after every other.
const TRIM_LAST_M: f32 = 1.0e6;
/// How far past a chunk an edit changes its ground: the sets' borders wander 3.5 m, and a crown next
/// door changes the stand inside.
const GROUND_PAD_M: f32 = 3.5 + 24.0;
/// How far a water edit moves the water's plants (`water/plants.rs`): a wet chunk's ground reaches so
/// far.
const FIELD_REACH_M: f32 = 512.0;
/// The biome under what a chunk reads: the field's open share reaches furthest, from a texel's centre
/// up to 8 m outside the chunk by a 12 m tap and the 3.5 m wander to the 8 m texel the tap lands in,
/// whose class is the biome map's between 8 m samples.
const BIOME_PAD_M: f32 = 8.0 + 12.0 + 3.5 + 8.0 + 8.0;
/// The squares a near chunk's ground is looked at by before it takes the full models: one high corner
/// of 24 m alone does not justify them.
const DETAIL_CELL_M: f32 = CHUNK_M / 4.0;
/// Near chunks along a far one.
const CHILDREN: i32 = 4;

/// The camera of a frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FloorView {
    pub(crate) eye: Vector3,
    /// The frame's length, seconds.
    pub(crate) delta_s: f32,
    /// Whether the floor is shown at all: it streams on while a map overlay hides it.
    pub(crate) shown: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Seen {
    eye: Vector3,
    shown: bool,
    revisions: Revisions,
    strokes: Strokes,
}

// A painted-over duff on its way out.
#[derive(Clone, Copy)]
struct Soil {
    step: u8,
    // Whether the draw that holds it has been replaced and is on its own way out.
    outgoing: bool,
}

struct NearChunk {
    // What it was built for; none once its world changed.
    level: Option<u8>,
    // Whether it draws the land's plants one by one; a farther one leaves them to the patches.
    individuals: bool,
    progress: u8,
    // While it takes over detail from a coarser draw: the distance that one served from, else 0.
    detail_from: f32,
    set: DrawSet,
    outgoing: Option<DrawSet>,
    // Whether its place drew the land's plants, and the water's, before.
    before: [bool; 2],
    soil: Option<Soil>,
    cover: Vec<u8>,
    previous_cover: Option<Vec<u8>>,
    // Its soil was painted over, so that its cover no longer holds.
    stale_cover: bool,
    solid: HashMap<(i32, i32), Vec<Vector4>>,
    stamps: Stamps,
}

struct FarChunk {
    // The biome edit it stands for; none once its ground changed.
    revision: Option<i64>,
    // 0 while it waits, hidden, for the other painted chunks of the close ring.
    progress: u8,
    set: DrawSet,
    outgoing: Option<DrawSet>,
    // The edit that painted it over.
    paint: Option<i64>,
    // A near chunk over it moved.
    rows_stale: bool,
    stamps: Stamps,
}

// The world a chunk was read from, at the latest.
#[derive(Clone, Copy, Debug)]
struct Stamps {
    // The ground's revision, over the wider square if `wet`.
    ground: i64,
    wet: bool,
    biome: i64,
    // The biome's over the chunk alone.
    soil: i64,
}

// A chunk asked for.
struct Job {
    key: Key,
    level: FloorLevel,
    // It renews a drawn chunk whose world was edited.
    edit: bool,
    serial: i64,
    // What it was asked for is gone.
    stale: bool,
    wet: bool,
    ground: i64,
    wet_ground: i64,
    biome: i64,
    // The terrain strokes released, and the biome edit, when it was asked for.
    strokes: i64,
    revision: i64,
    laid: Option<FloorLayout>,
}

impl Job {
    fn far(&self) -> bool {
        self.level == FloorLevel::Far
    }

    fn size(&self) -> f32 {
        if self.far() { FAR_CHUNK_M } else { CHUNK_M }
    }

    fn origin(&self) -> Vector2 {
        corner(self.key, self.size())
    }
}

// The chunks about the camera, by key, each with what is wanted of it.
struct Window<T> {
    reach: i32,
    low: Key,
    any: bool,
    cells: Vec<Option<T>>,
}

impl<T: Copy> Window<T> {
    fn new(reach_m: f32, size: f32) -> Self {
        let reach = (reach_m / size).ceil() as i32;
        let side = (2 * reach + 1) as usize;
        Self { reach, low: (0, 0), any: false, cells: vec![None; side * side] }
    }

    // Empties it about chunk `at`.
    fn centre(&mut self, at: Key) {
        self.low = (at.0 - self.reach, at.1 - self.reach);
        self.any = false;
        self.cells.fill(None);
    }

    fn side(&self) -> i32 {
        2 * self.reach + 1
    }

    fn key(&self, at: usize) -> Key {
        let (at, side) = (at as i32, self.side());
        (self.low.0 + at % side, self.low.1 + at / side)
    }

    fn set(&mut self, at: usize, want: T) {
        self.cells[at] = Some(want);
        self.any = true;
    }

    fn get(&self, key: Key) -> Option<T> {
        let (x, z) = (key.0 - self.low.0, key.1 - self.low.1);
        let inside = 0..self.side();
        (inside.contains(&x) && inside.contains(&z))
            .then(|| self.cells[(z * self.side() + x) as usize])
            .flatten()
    }

    fn iter(&self) -> impl Iterator<Item = (Key, T)> + '_ {
        self.cells.iter().enumerate().filter_map(|(at, want)| Some((self.key(at), (*want)?)))
    }
}

// The ground's ceiling by square, kept for one camera window: a move reads the strip it uncovers.
struct Heights {
    size: f32,
    side: i32,
    tops: Vec<Option<(Key, f32)>>,
}

impl Heights {
    fn new(reach_m: f32, size: f32) -> Self {
        let side = 2 * (reach_m / size).ceil() as i32 + 1;
        Self { size, side, tops: vec![None; (side * side) as usize] }
    }

    fn top(&mut self, key: Key, world: &impl FloorWorld) -> f32 {
        let at = key.1.rem_euclid(self.side) * self.side + key.0.rem_euclid(self.side);
        let held = &mut self.tops[at as usize];
        match held {
            Some((of, top)) if *of == key => *top,
            _ => held.insert((key, world.ceiling(corner(key, self.size), self.size))).1,
        }
    }

    // From `eye` to the nearest place of a square, its ground at its ceiling.
    fn distance(&mut self, key: Key, eye: Vector3, world: &impl FloorWorld) -> f32 {
        let above = (eye.y - self.top(key, world)).max(0.0);
        (planar_squared(key, self.size, eye) + above * above).sqrt()
    }
}

fn planar_squared(key: Key, size: f32, eye: Vector3) -> f32 {
    let past = |at: f32, cell: i32| {
        let low = cell as f32 * size;
        at.clamp(low, low + size) - at
    };
    let (x, z) = (past(eye.x, key.0), past(eye.z, key.1));
    x * x + z * z
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct NearWant {
    // To the chunk's ground, and the level it needs.
    d: f32,
    level: u8,
}

/// The chunk to ask for next on one grid.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Next {
    key: Key,
    // To the chunk; past every distance for one that only trims.
    d: f32,
    edit: bool,
}

/// The floor around the camera. Every change of what is drawn goes through [`Self::frame`].
pub(crate) struct FloorBook {
    reach: FloorReach,
    draws: FloorDraws,
    near: BTreeMap<Key, NearChunk>,
    far: BTreeMap<Key, FarChunk>,
    // In the order they publish in: edited chunks first, then as they were asked for.
    jobs: Vec<Job>,
    near_wanted: Window<NearWant>,
    far_wanted: Window<f32>,
    detail_heights: Heights,
    near_heights: Heights,
    far_heights: Heights,
    map_ceiling: f32,
    // The published state last looked at.
    revisions: Option<Revisions>,
    strokes: Strokes,
    stroke_seen: i64,
    // Strokes stand in the ground that the draws follow.
    strokes_pending: bool,
    last_eye: Option<Vector3>,
    // Where the camera will be STAY_S on, at its present speed.
    eye_ahead: Vector3,
    range_eye: Option<Vector3>,
    // Above its range a grid hides rather than goes: a zoom back in shows it at once.
    near_shown: bool,
    far_shown: bool,
    shown: bool,
    paint_pending: bool,
    mask: GrassMask,
    // What a frame that left nothing to do had seen.
    rest: Option<Seen>,
    built: u64,
}

impl FloorBook {
    /// An empty book of a pack's floor.
    pub(crate) fn new(reach: FloorReach, look: FloorLook) -> Self {
        Self {
            draws: FloorDraws::new(look),
            near: BTreeMap::new(),
            far: BTreeMap::new(),
            jobs: Vec::new(),
            near_wanted: Window::new(reach.near_m, CHUNK_M),
            far_wanted: Window::new(reach.far_m, FAR_CHUNK_M),
            detail_heights: Heights::new(reach.bands_m[0] + CHUNK_M, DETAIL_CELL_M),
            near_heights: Heights::new(reach.near_m, CHUNK_M),
            far_heights: Heights::new(reach.far_m, FAR_CHUNK_M),
            map_ceiling: 0.0,
            revisions: None,
            strokes: Strokes::default(),
            stroke_seen: 0,
            strokes_pending: false,
            last_eye: None,
            eye_ahead: Vector3::ZERO,
            range_eye: None,
            near_shown: true,
            far_shown: true,
            shown: true,
            paint_pending: false,
            mask: GrassMask::default(),
            rest: None,
            built: 0,
            reach,
        }
    }

    /// Takes the terrain brush's state, whenever it moved.
    pub(crate) fn set_strokes(&mut self, strokes: Strokes) {
        self.strokes = strokes;
    }

    /// For a viewport that draws motion.
    pub(crate) fn set_fresh(&mut self, fresh: bool) {
        self.draws.set_fresh(fresh);
    }

    /// The pooled draws, for the benchmark's census.
    pub(crate) fn pool(&self) -> &SlotPool {
        self.draws.pool()
    }

    /// Chunks published since the start, and now: near, far, asked for.
    pub(crate) fn counts(&self) -> (u64, [usize; 3]) {
        (self.built, [self.near.len(), self.far.len(), self.jobs.len()])
    }

    /// Whether the last frame left nothing to do.
    pub(crate) fn rests(&self) -> bool {
        self.rest.is_some()
    }

    /// Hides every chunk until the next frame, for a floor that has stopped. `O(chunks)` once.
    pub(crate) fn hide(&mut self, backend: &mut impl RenderBackend) {
        if !std::mem::take(&mut self.shown) {
            return;
        }
        self.rest = None;
        let near = self.near.values_mut().map(|chunk| (&mut chunk.set, &mut chunk.outgoing));
        let far = self.far.values_mut().map(|chunk| (&mut chunk.set, &mut chunk.outgoing));
        for (set, outgoing) in near.chain(far) {
            self.draws.show(backend, set, false);
            if let Some(outgoing) = outgoing {
                self.draws.show(backend, outgoing, false);
            }
        }
    }

    /// The mesh of near chunk `key`'s duff, for the bridge's test.
    pub(crate) fn duff_mesh(&self, key: Key) -> Option<Handle> {
        self.near.get(&key)?.set.duff_mesh()
    }

    /// The grass's mask, a byte a metre, and where it lies.
    pub(crate) fn mask(&self) -> (&[u8], MaskBounds) {
        (self.mask.texels(), self.mask.bounds())
    }

    /// Another world came: nothing drawn or asked for may stand in it, and its revisions count from
    /// anew. The pooled draws stay.
    pub(crate) fn reset(&mut self, backend: &mut impl RenderBackend, jobs: &mut impl FloorJobs) {
        for (_, chunk) in std::mem::take(&mut self.near) {
            self.free_near(backend, chunk);
        }
        for (_, chunk) in std::mem::take(&mut self.far) {
            self.free_far(backend, chunk);
        }
        for job in self.jobs.drain(..) {
            jobs.cancel(job.serial);
        }
        self.revisions = None;
        self.forget_heights();
        self.mask.touch();
        self.rest = None;
    }

    /// [`Self::reset`], and the pooled draws too: the floor leaves.
    pub(crate) fn clear(&mut self, backend: &mut impl RenderBackend, jobs: &mut impl FloorJobs) {
        self.reset(backend, jobs);
        self.draws.clear(backend);
    }

    /// The loose stones that a car's circle with its middle at `at` can touch, each its place and
    /// radius. `O(1)`: a stone near a chunk's edge is held by its own chunk.
    pub(crate) fn solid_stones_at(&self, at: Vector2) -> impl Iterator<Item = Vector4> + '_ {
        let square = ((at.x / SOLID_CELL_M).floor() as i32, (at.y / SOLID_CELL_M).floor() as i32);
        let cell = |v: f32| (v / CHUNK_M).floor() as i32;
        let (from, to) = (at - Vector2::splat(SOLID_CELL_M), at + Vector2::splat(SOLID_CELL_M));
        (cell(from.x)..=cell(to.x))
            .flat_map(move |x| (cell(from.y)..=cell(to.y)).map(move |z| (x, z)))
            .filter_map(|key| self.near.get(&key))
            .filter_map(move |chunk| chunk.solid.get(&square))
            .flatten()
            .copied()
    }

    /// One frame. `budget` is the frame's account with the floor's own units: a chunk is published
    /// while it admits one, so the first always.
    pub(crate) fn frame(
        &mut self,
        backend: &mut impl RenderBackend,
        world: &impl FloorWorld,
        jobs: &mut impl FloorJobs,
        view: &FloorView,
        budget: &mut FrameBudget,
        clock: &dyn Clock,
    ) -> FloorFrame {
        let revisions = world.revisions();
        let eye = view.eye;
        let seen = Seen { eye, shown: view.shown, revisions, strokes: self.strokes };
        if self.rest == Some(seen) {
            return FloorFrame::default();
        }
        let started = clock.now_us();
        self.hear(world, revisions);
        let step = eye - self.last_eye.replace(eye).unwrap_or(eye);
        self.eye_ahead = eye + step * (STAY_S / view.delta_s.max(0.001));
        self.want_near(backend, world, eye, view.shown);
        self.want_far(backend, world, eye, view.shown);
        self.shown = view.shown;
        let fading = self.advance_fades(backend);
        budget.add_spent(clock.now_us() - started);
        let mut out = FloorFrame { worked: true, ..FloorFrame::default() };
        let taken = self.publish(backend, world, jobs, eye, budget, clock, &mut out);
        let asking = clock.now_us();
        let wants_more = self.ask(world, jobs);
        out.ask_us = clock.now_us() - asking;
        if self.near_shown && self.range_eye != Some(eye) {
            self.range_eye = Some(eye);
            for chunk in self.near.values_mut() {
                self.draws.range(backend, &mut chunk.set, eye);
            }
        }
        let quiet = self.jobs.is_empty() && !wants_more;
        if self.strokes_pending && quiet {
            self.strokes_pending = !jobs.settle_strokes();
        }
        self.tell_far(backend);
        out.mask = self.update_mask(eye);
        // A moving camera asks by where it will be, so the floor rests from its second still frame.
        let rests = quiet && step == Vector3::ZERO && !fading && !taken && !self.strokes_pending;
        self.rest = rests.then_some(seen);
        budget.add_spent(clock.now_us() - asking);
        out
    }

    // Marks what the published world or the terrain brush changed.
    fn hear(&mut self, world: &impl FloorWorld, now: Revisions) {
        let was = self.revisions.replace(now);
        if was.is_none_or(|was| (was.biome, was.edit) != (now.biome, now.edit)) {
            self.check_biome(world, was);
        }
        if was.is_none_or(|was| was.land_cover != now.land_cover) {
            self.check_ground(world);
        }
        if self.strokes.number != self.stroke_seen {
            self.stroke_seen = self.strokes.number;
            self.strokes_pending = true;
        }
        if was.is_none_or(|was| was.heights != now.heights) {
            self.forget_heights();
            self.map_ceiling = world.map_ceiling();
        }
    }

    fn forget_heights(&mut self) {
        for heights in [&mut self.detail_heights, &mut self.near_heights, &mut self.far_heights] {
            heights.tops.fill(None);
        }
    }

    // A new biome map marks every chunk. A brush stroke or its undo marks only the chunks whose biome
    // it changed; the others take its number as their own, a far one only if it was current until now.
    fn check_biome(&mut self, world: &impl FloorWorld, was: Option<Revisions>) {
        let now = self.revisions.unwrap_or_default();
        let Some(was) = was.filter(|was| was.installed == now.installed) else {
            self.near.values_mut().for_each(|chunk| chunk.level = None);
            self.far.values_mut().for_each(|chunk| chunk.revision = None);
            self.jobs.iter_mut().for_each(|job| job.stale = true);
            return;
        };
        for (&key, chunk) in &mut self.near {
            let origin = corner(key, CHUNK_M);
            if chunk.stamps.biome == biome_about(world, origin, CHUNK_M) {
                continue;
            }
            chunk.level = None;
            // The terrain draws the new soil already: its old duff and cover would show over it, one
            // square at a time.
            if !chunk.stale_cover && world.biome_generation(origin, CHUNK_M) != chunk.stamps.soil {
                chunk.stale_cover = true;
                chunk.soil = Some(Soil { step: 0, outgoing: false });
                self.mask.touch();
            }
        }
        for job in &mut self.jobs {
            if job.biome != biome_about(world, job.origin(), job.size()) {
                job.stale = true;
            } else if job.far() {
                job.stale |= job.revision != was.edit;
                job.revision = now.edit;
            }
        }
        for (&key, chunk) in &mut self.far {
            let origin = corner(key, FAR_CHUNK_M);
            if chunk.revision == Some(was.edit)
                && chunk.stamps.biome == biome_about(world, origin, FAR_CHUNK_M)
            {
                chunk.revision = Some(now.edit);
            } else if world.biome_generation(origin, FAR_CHUNK_M) != chunk.stamps.soil {
                chunk.paint = Some(now.edit);
            }
        }
    }

    // An edit of roads, pads, fields, gradings or trees marks the chunks whose ground it touched, and
    // restarts only the jobs it reached.
    fn check_ground(&mut self, world: &impl FloorWorld) {
        for job in &mut self.jobs {
            job.stale |= job.ground != ground_about(world, job.origin(), job.size(), job.wet);
        }
        for (&key, chunk) in &mut self.near {
            let Stamps { ground, wet, .. } = chunk.stamps;
            if ground != ground_about(world, corner(key, CHUNK_M), CHUNK_M, wet) {
                chunk.level = None;
            }
        }
        for (&key, chunk) in &mut self.far {
            let Stamps { ground, wet, .. } = chunk.stamps;
            if ground != ground_about(world, corner(key, FAR_CHUNK_M), FAR_CHUNK_M, wet) {
                chunk.revision = None;
            }
        }
    }

    fn want_near(
        &mut self,
        backend: &mut impl RenderBackend,
        world: &impl FloorWorld,
        eye: Vector3,
        floor_shown: bool,
    ) {
        let small_m = self.reach.bands_m[0];
        self.near_wanted.centre(cell_of(eye, CHUNK_M));
        if eye.y - self.map_ceiling < self.reach.near_m {
            for at in 0..self.near_wanted.cells.len() {
                let key = self.near_wanted.key(at);
                let d = self.near_heights.distance(key, eye, world);
                if d >= self.reach.near_m {
                    continue;
                }
                let refined = if d < small_m && !self.needs_full(world, key, eye) { small_m } else { d };
                self.near_wanted.set(at, NearWant { d, level: self.reach.band(refined) });
            }
        }
        let near_shown = self.near_wanted.any;
        if near_shown != self.near_shown {
            self.near_shown = near_shown;
            self.mask.touch();
        }
        let shown = near_shown && floor_shown;
        for chunk in self.near.values_mut() {
            self.draws.show(backend, &mut chunk.set, shown);
            if let Some(outgoing) = chunk.outgoing.as_mut() {
                self.draws.show(backend, outgoing, shown);
            }
        }
        if near_shown {
            let wanted = &self.near_wanted;
            let left = self.near.extract_if(.., |&key, _| wanted.get(key).is_none());
            let left: Vec<_> = left.collect();
            for (key, chunk) in left {
                self.free_near(backend, chunk);
                self.touch_parent(key);
                self.mask.touch();
            }
        }
        // One that holds at least the detail its chunk now needs still serves it.
        for job in &mut self.jobs {
            if let FloorLevel::Near(level) = job.level {
                job.stale |= self.near_wanted.get(job.key).is_none_or(|want| want.level < level);
            }
        }
    }

    // Whether a place of the chunk lies so near that its low plants draw their full models.
    fn needs_full(&mut self, world: &impl FloorWorld, key: Key, eye: Vector3) -> bool {
        let end_squared = self.reach.bands_m[0] * self.reach.bands_m[0];
        (0..16).any(|i| {
            let cell = (key.0 * 4 + i % 4, key.1 * 4 + i / 4);
            planar_squared(cell, DETAIL_CELL_M, eye) < end_squared
                && self.detail_heights.distance(cell, eye, world) < self.reach.bands_m[0]
        })
    }

    fn want_far(
        &mut self,
        backend: &mut impl RenderBackend,
        world: &impl FloorWorld,
        eye: Vector3,
        floor_shown: bool,
    ) {
        self.paint_pending = false;
        self.far_wanted.centre(cell_of(eye, FAR_CHUNK_M));
        if self.reach.has_patches && eye.y - self.map_ceiling < self.reach.far_m {
            for at in 0..self.far_wanted.cells.len() {
                let key = self.far_wanted.key(at);
                let d = self.far_heights.distance(key, eye, world);
                if d < self.reach.far_m {
                    self.far_wanted.set(at, d);
                    self.paint_pending |= self.painted(key, d);
                }
            }
        }
        self.far_shown = self.far_wanted.any;
        let shown = self.far_shown && floor_shown;
        for chunk in self.far.values_mut() {
            self.draws.show(backend, &mut chunk.set, shown && chunk.progress > 0);
            if let Some(outgoing) = chunk.outgoing.as_mut() {
                self.draws.show(backend, outgoing, shown);
            }
        }
        if !self.far_shown {
            return;
        }
        let wanted = &self.far_wanted;
        let left: Vec<_> = self.far.extract_if(.., |&key, _| wanted.get(key).is_none()).collect();
        for (_, chunk) in left {
            self.free_far(backend, chunk);
        }
        for job in &mut self.jobs {
            job.stale |= job.far() && self.far_wanted.get(job.key).is_none();
        }
    }

    // Whether the last biome edit painted far chunk `key`, `d` metres away, within the close ring.
    fn painted(&self, key: Key, d: f32) -> bool {
        let edit = self.revisions.map(|now| now.edit);
        d < self.reach.near_m
            && self.far.get(&key).is_some_and(|chunk| chunk.paint.is_some() && chunk.paint == edit)
    }

    // Every fade's step; whether any is under way.
    fn advance_fades(&mut self, backend: &mut impl RenderBackend) -> bool {
        let mut fading = false;
        let edit = self.revisions.map(|now| now.edit);
        for (&key, chunk) in &mut self.near {
            if chunk.progress < FADE_STEPS {
                fading = true;
                chunk.progress += 1;
                let share = share(chunk.progress);
                if chunk.detail_from > 0.0 {
                    self.draws.detail(backend, &chunk.set, [chunk.detail_from, share]);
                } else {
                    fade_pair(&mut self.draws, backend, &mut chunk.set, &mut chunk.outgoing, chunk.progress);
                    if chunk.progress == FADE_STEPS {
                        chunk.previous_cover = None;
                    }
                    self.mask.touch();
                    if let Some(parent) = self.far.get_mut(&parent_of(key)) {
                        parent.rows_stale = true;
                    }
                }
            }
            // The painted soil comes out on one clock across the stroke, while the old plants wait.
            if let Some(soil) = chunk.soil.as_mut() {
                fading = true;
                soil.step += 1;
                let done = soil.step >= FADE_STEPS;
                let cut = (!done).then(|| -share(soil.step));
                let held = if soil.outgoing { chunk.outgoing.as_mut() } else { Some(&mut chunk.set) };
                if let Some(set) = held {
                    self.draws.leave(backend, set, cut);
                }
                if done {
                    chunk.soil = None;
                }
            }
        }
        for chunk in self.far.values_mut() {
            if chunk.progress == FADE_STEPS {
                continue;
            }
            fading = true;
            if chunk.progress == 0 {
                // At most nine far chunks meet the close ring: they change together, once the last
                // painted one has its new draw. A newer edit never waits for its superseded draw.
                if self.paint_pending && chunk.revision.is_some() && chunk.revision == edit {
                    continue;
                }
                self.draws.show(backend, &mut chunk.set, self.far_shown && self.shown);
            }
            chunk.progress += 1;
            fade_pair(&mut self.draws, backend, &mut chunk.set, &mut chunk.outgoing, chunk.progress);
        }
        fading
    }

    // Publishes the chunks laid out, in the order of the jobs: the far chunk under a near one lands
    // first, so that the first that is not made yet holds those after it. Whether any went.
    #[allow(clippy::too_many_arguments)]
    fn publish(
        &mut self,
        backend: &mut impl RenderBackend,
        world: &impl FloorWorld,
        jobs: &mut impl FloorJobs,
        eye: Vector3,
        budget: &mut FrameBudget,
        clock: &dyn Clock,
        out: &mut FloorFrame,
    ) -> bool {
        self.jobs.retain(|job| {
            if job.stale {
                jobs.cancel(job.serial);
            }
            !job.stale
        });
        let mut taken = false;
        while let Some(job) = self.jobs.first_mut() {
            let started = clock.now_us();
            if job.laid.is_none() {
                match jobs.take(job.serial) {
                    Taken::Waiting => break,
                    Taken::Gone => {
                        self.jobs.remove(0);
                        taken = true;
                        continue;
                    }
                    Taken::Made(chunk) => {
                        let FloorChunk { layout, wet } = *chunk;
                        (job.laid, job.wet) = (Some(layout), wet);
                        if wet {
                            job.ground = job.wet_ground;
                        }
                    }
                }
            }
            if !self.serves(world, &self.jobs[0]) {
                self.jobs.remove(0);
                taken = true;
                continue;
            }
            let job = &self.jobs[0];
            let price = match job.laid.as_ref() {
                Some(FloorLayout::Near(laid)) => {
                    let old = self.near.get(&job.key).map(|chunk| &chunk.set);
                    FloorDraws::price_near(laid, old)
                }
                Some(FloorLayout::Far(laid)) => FloorDraws::price_far(laid),
                None => 0.0,
            };
            if !budget.admits(price) {
                break;
            }
            let mut job = self.jobs.remove(0);
            taken = true;
            match (job.laid.take(), job.level) {
                (Some(FloorLayout::Near(laid)), FloorLevel::Near(level)) => {
                    self.publish_near(backend, world, &job, level, laid, eye);
                }
                (Some(FloorLayout::Far(laid)), FloorLevel::Far) => {
                    self.publish_far(backend, world, &job, &laid);
                }
                _ => continue,
            }
            let us = clock.now_us() - started;
            budget.record(price, us);
            out.published += 1;
            out.publish_us += us;
            self.built += 1;
        }
        taken
    }

    // Whether a layout still stands, now that it shows whether its chunk is wet: a wet one's ground
    // reaches farther than was looked at, and a stroke begun or released since would be half in it.
    fn serves(&self, world: &impl FloorWorld, job: &Job) -> bool {
        let (origin, size) = (job.origin(), job.size());
        (!job.wet || job.ground == ground_about(world, origin, size, true))
            && !self.held_under(origin, size)
            && job.strokes == self.strokes.released
    }

    // Whether a held terrain stroke is changing a square's ground: a reading would hold half of it.
    fn held_under(&self, origin: Vector2, size: f32) -> bool {
        let square = Rect2::new(origin, Vector2::splat(size));
        self.strokes_pending && self.strokes.held.is_some_and(|held| meet(held, square))
    }

    fn publish_near(
        &mut self,
        backend: &mut impl RenderBackend,
        world: &impl FloorWorld,
        job: &Job,
        level: u8,
        laid: NearLayout,
        eye: Vector3,
    ) {
        let nearest_m = self.reach.nearest_m(level);
        let individuals = nearest_m < self.reach.patches_m();
        let old = self.near.remove(&job.key);
        let before = [old.as_ref().is_some_and(|old| old.individuals), old.is_some()];
        let (mut progress, mut detail_from) = (FADE_STEPS, 0.0);
        let (mut cut, mut detail) = (1.0, [0.0, 1.0]);
        let (mut outgoing, mut previous_cover, mut soil) = (None, None, None);
        match old {
            // The same plants at another level: a closer one holds both, and lets the new detail in
            // step by step; a farther one drops only what its shaders hid.
            Some(NearChunk { level: Some(was), set, outgoing: last, individuals: had, .. })
                if had == individuals =>
            {
                if level < was {
                    (progress, detail_from) = (1, self.reach.nearest_m(was));
                    detail = [detail_from, share(1)];
                }
                self.draws.release(backend, set);
                if let Some(last) = last {
                    self.draws.release(backend, last);
                }
            }
            old => {
                (progress, cut) = (1, share(1));
                if let Some(mut old) = old {
                    if let Some(last) = old.outgoing.take() {
                        self.draws.release(backend, last);
                    }
                    self.draws.retire(backend, &mut old.set);
                    self.draws.cut(backend, &mut old.set, -cut);
                    previous_cover = (!old.stale_cover).then_some(old.cover);
                    soil = old.soil.map(|soil| Soil { outgoing: true, ..soil });
                    outgoing = Some(old.set);
                }
            }
        }
        let start = NearStart {
            nearest_m,
            strokes: job.strokes,
            cut,
            detail,
            eye,
            shown: self.near_shown && self.shown,
        };
        let chunk = NearChunk {
            level: Some(level),
            individuals,
            progress,
            detail_from,
            set: self.draws.near(backend, &laid, &start),
            outgoing,
            before,
            soil,
            cover: laid.mask,
            previous_cover,
            stale_cover: false,
            solid: laid.solid,
            stamps: job_stamps(world, job),
        };
        self.near.insert(job.key, chunk);
        self.touch_parent(job.key);
        self.mask.touch();
    }

    fn publish_far(
        &mut self,
        backend: &mut impl RenderBackend,
        world: &impl FloorWorld,
        job: &Job,
        laid: &FarLayout,
    ) {
        let key = job.key;
        // The old cards of the close ring stay until every painted one has its new draw.
        let staged = self.far_wanted.get(key).is_some_and(|d| self.painted(key, d));
        let mut outgoing = None;
        if let Some(mut old) = self.far.remove(&key) {
            if let Some(last) = old.outgoing.take() {
                self.draws.release(backend, last);
            }
            if !staged {
                self.draws.cut(backend, &mut old.set, -share(1));
            }
            outgoing = Some(old.set);
        }
        let start = FarStart {
            key,
            strokes: job.strokes,
            cut: if staged { 1.0 } else { share(1) },
            rows: [false, true].map(|water| rows_over(&self.near, key, water)),
            shown: self.far_shown && self.shown && !staged,
        };
        let chunk = FarChunk {
            revision: Some(job.revision),
            progress: u8::from(!staged),
            set: self.draws.far(backend, laid, &start),
            outgoing,
            paint: None,
            rows_stale: false,
            stamps: job_stamps(world, job),
        };
        self.far.insert(key, chunk);
    }

    // Asks for the chunks the camera wants next while the jobs have room; whether any is left. Near
    // and far chunks go nearest first together: a near chunk past the patches' switch thins the grass
    // for the far one under it, which therefore lands first.
    fn ask(&mut self, world: &impl FloorWorld, jobs: &mut impl FloorJobs) -> bool {
        loop {
            let (near, far) = (self.next_near(world), self.next_far(world));
            if near.is_none() && far.is_none() {
                return false;
            }
            let edit = |next: Option<Next>| next.is_some_and(|next| next.edit);
            if self.jobs.len() >= JOBS + usize::from(edit(near) || edit(far)) {
                return true;
            }
            let Some((next, level)) = self.choose(near, far) else {
                return false;
            };
            self.ask_for(world, jobs, next, level);
        }
    }

    fn choose(&self, near: Option<Next>, far: Option<Next>) -> Option<(Next, FloorLevel)> {
        let as_near = |next: Next| Some((next, FloorLevel::Near(self.near_wanted.get(next.key)?.level)));
        let (Some(a), Some(b)) = (near, far) else {
            return near.and_then(as_near).or(far.map(|far| (far, FloorLevel::Far)));
        };
        // Beyond the single plants, the painted patches come before the grass's mask over them.
        let painted = b.edit && self.painted(b.key, b.d) && a.d >= self.reach.patches_m();
        let is_near = if a.edit == b.edit { a.d <= b.d && !painted } else { a.edit };
        if is_near { as_near(a) } else { Some((b, FloorLevel::Far)) }
    }

    // An edited chunk goes ahead of the others, which wait for it. The revisions are noted before the
    // asking, so that the reading is never older than they are.
    fn ask_for(
        &mut self,
        world: &impl FloorWorld,
        jobs: &mut impl FloorJobs,
        next: Next,
        level: FloorLevel,
    ) {
        let mut job = Job {
            key: next.key,
            level,
            edit: next.edit,
            serial: 0,
            stale: false,
            wet: false,
            ground: 0,
            wet_ground: 0,
            biome: 0,
            strokes: self.strokes.released,
            revision: self.revisions.unwrap_or_default().edit,
            laid: None,
        };
        let (origin, size) = (job.origin(), job.size());
        job.ground = ground_about(world, origin, size, false);
        job.wet_ground = ground_about(world, origin, size, true);
        job.biome = biome_about(world, origin, size);
        job.serial = jobs.ask(next.key, level);
        let at = if next.edit {
            self.jobs.iter().take_while(|job| job.edit).count()
        } else {
            self.jobs.len()
        };
        self.jobs.insert(at, job);
    }

    // The nearest chunk that lacks something, an edited one before all, else the nearest that holds
    // more than it needs: moving on leaves finer chunks behind.
    fn next_near(&mut self, world: &impl FloorWorld) -> Option<Next> {
        let mut best: Option<(f32, Next)> = None;
        for (key, want) in self.near_wanted.iter() {
            let chunk = self.near.get(&key);
            if chunk.is_some_and(|chunk| chunk.level == Some(want.level) || chunk.progress < FADE_STEPS)
                || self.under_way(key, false)
                || self.held_under(corner(key, CHUNK_M), CHUNK_M)
            {
                continue;
            }
            if chunk.is_none()
                && self.near_heights.distance(key, self.eye_ahead, world) >= self.reach.near_m
            {
                continue;
            }
            let edit = chunk.is_some_and(|chunk| chunk.level.is_none());
            let trims = chunk.and_then(|chunk| chunk.level).is_some_and(|level| level < want.level);
            let order = if edit {
                want.d - self.reach.near_m
            } else {
                want.d + if trims { TRIM_LAST_M } else { 0.0 }
            };
            if best.is_none_or(|(least, _)| order < least) {
                let d = if trims { TRIM_LAST_M } else { want.d };
                best = Some((order, Next { key, d, edit }));
            }
        }
        best.map(|(_, next)| next)
    }

    // The nearest far chunk not drawn for the present biome, edited ones first and of them the
    // painted ones of the close ring.
    fn next_far(&mut self, world: &impl FloorWorld) -> Option<Next> {
        let edit = self.revisions.map(|now| now.edit);
        let mut best: Option<(f32, Next)> = None;
        for (key, d) in self.far_wanted.iter() {
            let chunk = self.far.get(&key);
            if chunk.is_some_and(|chunk| chunk.revision == edit || chunk.progress < FADE_STEPS)
                || self.under_way(key, true)
                || self.held_under(corner(key, FAR_CHUNK_M), FAR_CHUNK_M)
            {
                continue;
            }
            if chunk.is_none()
                && self.far_heights.distance(key, self.eye_ahead, world) >= self.reach.far_m
            {
                continue;
            }
            let mut order = d;
            if chunk.is_some() {
                order -= self.reach.far_m;
                if self.painted(key, d) {
                    order -= self.reach.near_m;
                }
            }
            if best.is_none_or(|(least, _)| order < least) {
                best = Some((order, Next { key, d, edit: chunk.is_some() }));
            }
        }
        best.map(|(_, next)| next)
    }

    fn under_way(&self, key: Key, far: bool) -> bool {
        self.jobs.iter().any(|job| job.key == key && job.far() == far && !job.stale)
    }

    // A near chunk moved: the far one under it is told at the frame's end, once.
    fn touch_parent(&mut self, key: Key) {
        if let Some(parent) = self.far.get_mut(&parent_of(key)) {
            parent.rows_stale = true;
        }
    }

    fn tell_far(&mut self, backend: &mut impl RenderBackend) {
        for (&key, chunk) in &mut self.far {
            if std::mem::take(&mut chunk.rows_stale) {
                let rows = [false, true].map(|water| rows_over(&self.near, key, water));
                self.draws.yield_to(backend, &chunk.set, rows);
            }
        }
    }

    // Hidden chunks and painted-over ones thin no grass.
    fn update_mask(&mut self, eye: Vector3) -> bool {
        let shown = self.near_shown;
        let covers = (self.near.iter()).filter(|_| shown).map(|(&key, chunk)| {
            let fades = chunk.progress < FADE_STEPS && chunk.detail_from == 0.0;
            Cover {
                key,
                now: if chunk.stale_cover { &[] } else { &chunk.cover },
                fading: fades.then_some((chunk.progress, chunk.previous_cover.as_deref())),
            }
        });
        self.mask.update(cell_of(eye, CHUNK_M), covers)
    }

    fn free_near(&mut self, backend: &mut impl RenderBackend, chunk: NearChunk) {
        for set in [Some(chunk.set), chunk.outgoing].into_iter().flatten() {
            self.draws.release(backend, set);
        }
    }

    fn free_far(&mut self, backend: &mut impl RenderBackend, chunk: FarChunk) {
        for set in [Some(chunk.set), chunk.outgoing].into_iter().flatten() {
            self.draws.release(backend, set);
        }
    }
}

// Step `step` of a new draw taking an old one's place: complementary shares of both; the old one goes
// with the last.
fn fade_pair(
    draws: &mut FloorDraws,
    backend: &mut impl RenderBackend,
    set: &mut DrawSet,
    outgoing: &mut Option<DrawSet>,
    step: u8,
) {
    draws.cut(backend, set, share(step));
    if step == FADE_STEPS {
        if let Some(old) = outgoing.take() {
            draws.release(backend, old);
        }
    } else if let Some(old) = outgoing {
        draws.cut(backend, old, -share(step));
    }
}

fn share(step: u8) -> f32 {
    f32::from(step) / f32::from(FADE_STEPS)
}

fn cell_of(eye: Vector3, size: f32) -> Key {
    ((eye.x / size).floor() as i32, (eye.z / size).floor() as i32)
}

fn parent_of(key: Key) -> Key {
    (key.0.div_euclid(CHILDREN), key.1.div_euclid(CHILDREN))
}

// Whether two rectangles meet, edges included.
fn meet(a: Rect2, b: Rect2) -> bool {
    let (a_end, b_end) = (a.end(), b.end());
    a.position.x <= b_end.x
        && b.position.x <= a_end.x
        && a.position.y <= b_end.y
        && b.position.y <= a_end.y
}

fn ground_about(world: &impl FloorWorld, origin: Vector2, size: f32, wet: bool) -> i64 {
    let pad = if wet { FIELD_REACH_M } else { GROUND_PAD_M };
    world.ground_revision(origin - Vector2::splat(pad), size + 2.0 * pad)
}

fn biome_about(world: &impl FloorWorld, origin: Vector2, size: f32) -> i64 {
    world.biome_generation(origin - Vector2::splat(BIOME_PAD_M), size + 2.0 * BIOME_PAD_M)
}

fn job_stamps(world: &impl FloorWorld, job: &Job) -> Stamps {
    Stamps {
        ground: job.ground,
        wet: job.wet,
        biome: job.biome,
        soil: world.biome_generation(job.origin(), job.size()),
    }
}

// What the near chunks over far chunk `key` draw of the land's plants or the water's: a row of them a
// float, four bits each: the step they have faded in to, or 8 and the step they have faded out to.
fn rows_over(near: &BTreeMap<Key, NearChunk>, key: Key, water: bool) -> [f32; 4] {
    let mut rows = [0u32; 4];
    for (z, row) in (0..CHILDREN).zip(&mut rows) {
        for x in 0..CHILDREN {
            let Some(chunk) = near.get(&(key.0 * CHILDREN + x, key.1 * CHILDREN + z)) else {
                continue;
            };
            // The water's plants stand in a chunk even where the land's are the patches'.
            let (before, after) = (chunk.before[usize::from(water)], water || chunk.individuals);
            let value = match (before, after) {
                (true, true) => FADE_STEPS,
                (false, true) => chunk.progress,
                (true, false) if chunk.progress < FADE_STEPS => 8 | chunk.progress,
                _ => 0,
            };
            *row |= u32::from(value) << (4 * x);
        }
    }
    rows.map(|row| row as f32)
}

#[cfg(test)]
mod tests;

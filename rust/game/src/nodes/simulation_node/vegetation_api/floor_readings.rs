// SPDX-License-Identifier: GPL-3.0-or-later

//! Forest floor chunks, read (`RENDER-155`) and laid out (`RENDER-151`) on the background pool.
//!
//! The floor's script asks for a chunk and makes its draws once it has it. One reader at a time
//! takes the core under one `try_lock` for every chunk asked for, copies what they read
//! ([`FloorInputs`]), and reads and lays them out one after another off the lock. As calls these
//! readings held Godot's main thread for 2 to 5 ms in every second frame of a turn over a city.
//!
//! Currency: the script notes the published revisions when it asks, and a reading is never older
//! than they are. An edit published later therefore always shows as a moved revision, and the
//! script throws the chunk away.

use super::floor_layout::{self, Drawn, FloorCatalogue, FloorLayout, FloorLevel};
use super::world::VegetationPatchInputs;
use super::*;
use crate::nodes::sim::core::{CoreTurnstile, FrameQueries};
use crate::nodes::simulation_node::biome_api::floor::FloorBlend;
use crate::simulation::water::plants::WaterPlantCache;
use std::collections::VecDeque;
use std::time::Duration;

/// Most lattice steps a side of one reading.
const MAX_STEPS: f32 = 256.0;

/// Readers in a row that a held core turns away before the next one waits for it.
const PATIENCE: u32 = 8;

/// How long that one waits: longer than a simulation frame that overruns its interval.
const LONGEST_WAIT: Duration = Duration::from_millis(50);

/// One chunk's reading: where, and at what step.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FloorRequest {
    origin: Vector2,
    span: f32,
    step: f32,
    // The rectangle of the floor weights, and of the water plants read where it holds water.
    blend: Rect2,
    plants: Rect2,
}

impl FloorRequest {
    /// The `span` metre square at `origin` on a lattice of `step` metres, its floor weights
    /// `pad` metres farther. `None` for a bad square or more than 256 steps a side.
    pub(crate) fn new(origin: Vector2, span: f32, step: f32, pad: f32) -> Option<Self> {
        let finite = origin.is_finite() && [span, step, pad].iter().all(|v| v.is_finite());
        if !finite || step < 0.25 || span <= 0.0 || span / step > MAX_STEPS || pad < 0.0 {
            return None;
        }
        let padded = |by: f32| {
            Rect2::new(origin - Vector2::splat(by), Vector2::splat(span + 2.0 * by))
        };
        Some(Self {
            origin,
            span,
            step,
            blend: padded(pad),
            plants: padded(land_cover::TEXEL_M),
        })
    }
}

/// A chunk asked for: what to read, and how to lay it out.
#[derive(Clone, Debug)]
pub(crate) struct FloorAsk {
    request: FloorRequest,
    level: FloorLevel,
    drawn: Option<Drawn>,
}

impl FloorAsk {
    fn new(key: Vector2i, level: FloorLevel, drawn: Option<Drawn>) -> Self {
        let (span, step) = match level {
            FloorLevel::Near(_) => (floor_layout::CHUNK_M, floor_layout::GROUND_STEP_M),
            FloorLevel::Far => (floor_layout::FAR_CHUNK_M, floor_layout::FAR_STEP_M),
        };
        let origin = Vector2::new(key.x as f32, key.y as f32) * span;
        let request = FloorRequest::new(origin, span, step, floor_layout::WEIGHTS_PAD_M)
            .expect("a whole chunk is a good square");
        Self { request, level, drawn }
    }
}

/// A chunk made: its layout, and whether its ground holds water.
pub(super) struct FloorChunk {
    layout: FloorLayout,
    wet: bool,
}

impl FloorChunk {
    fn make(
        catalogue: &FloorCatalogue,
        inputs: &FloorInputs,
        queries: &FrameQueries,
        cache: &mut WaterPlantCache,
        ask: &FloorAsk,
    ) -> Self {
        let reading = FloorReading::read(inputs, queries, cache, &ask.request);
        let map = inputs.world.biome_map();
        let slab = |p| {
            let surface = queries.surface.as_ref();
            surface.map_or(0.0, |surface| bedrock::surface_top(surface, Some(map), p))
        };
        let (origin, drawn) = (ask.request.origin, ask.drawn.as_ref());
        Self {
            layout: FloorLayout::of(catalogue, &reading, origin, ask.level, drawn, slab),
            wet: reading.blend.as_ref().is_some_and(FloorBlend::wet),
        }
    }
}

/// What one reading reads of the core, copied under its lock.
pub(super) struct FloorInputs {
    world: VegetationPatchInputs,
    // The carriageway width of each road piece about the square, ascending by piece.
    widths: Vec<(PieceId, f32)>,
}

impl FloorInputs {
    /// Copies what `request` reads; `None` while the roadbed or the site index is being rebuilt.
    /// [`VegetationPatchInputs::take`]'s bound, plus `O(P log P)` for the `P` road pieces near.
    pub(super) fn take(core: &mut SimCore, request: &FloorRequest) -> Option<Self> {
        let world = VegetationPatchInputs::take(core, request.origin, request.span)?;
        let reach = floor_reach_m(request.step);
        let low = request.origin - Vector2::splat(reach);
        let high = request.origin + Vector2::splat(request.span + reach);
        let bounds = [low.x, low.y, high.x, high.y].map(f64::from);
        let widths = (core.roadbed().pieces_in_bounds(bounds))
            .filter_map(|(id, _)| Some((id, piece_width_m(&core.region_graph, id)?)))
            .collect();
        Some(Self { world, widths })
    }

    fn width_m(&self, id: PieceId) -> Option<f32> {
        let at = self.widths.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        Some(self.widths[at].1)
    }
}

/// One chunk's reading, for its layout.
pub(super) struct FloorReading {
    pub(super) lattice: FloorLattice,
    pub(super) base: FloorBase,
    pub(super) blend: Option<FloorBlend>,
    pub(super) field: land_cover::Coverage,
    // The field's floor channels ([`land_cover::Coverage::floor_bytes`]).
    pub(super) field_bytes: Vec<u8>,
    pub(super) plants: Option<WaterPlantGrid>,
}

impl FloorReading {
    /// Answers `request` from `inputs`; `queries` and `cache` are the water plants'. Sequential:
    /// `O((n + 2k)^2)` surface queries for `n` lattice points a side and the verge's `k`, and the
    /// crowns, texels and samples under the square.
    pub(super) fn read(
        inputs: &FloorInputs,
        queries: &FrameQueries,
        cache: &mut WaterPlantCache,
        request: &FloorRequest,
    ) -> Self {
        let FloorRequest {
            origin, span, step, ..
        } = *request;
        let world = &inputs.world;
        let map = world.biome_map();
        let field = land_cover::Coverage::build_bordered(
            world,
            origin,
            span,
            land_cover::FLOOR_BORDER_TEXELS,
        );
        let blend = rect_texel_grid(request.blend).and_then(|(b, ..)| FloorBlend::read(map, b));
        let wet = blend.as_ref().is_some_and(FloorBlend::wet);
        Self {
            lattice: floor_lattice(world, &|id| inputs.width_m(id), origin, span, step),
            base: FloorBase::read(world.terrain(), origin, span),
            field_bytes: field.floor_bytes(map),
            field,
            plants: wet
                .then(|| WaterPlantGrid::read(queries, map, cache, request.plants))
                .flatten(),
            blend,
        }
    }
}

/// The chunks asked for and the ones waiting to be taken.
#[derive(Default)]
pub(crate) struct FloorReadings {
    // What may stand on a chunk; `None` until the script loaded it.
    catalogue: Option<Arc<FloorCatalogue>>,
    last: i64,
    // Every live reading: waiting, being read, or landed.
    asked: HashSet<i64>,
    waiting: VecDeque<(i64, FloorAsk)>,
    landed: Vec<(i64, FloorChunk)>,
    // The reader is out, and with it the water plants' blocks.
    reading: bool,
    plants: WaterPlantCache,
    // Readers turned away by a held core since one got it.
    refused: u32,
}

/// What the script gets for a chunk it asks after.
pub(super) enum Taken {
    /// Not made yet.
    Waiting,
    /// No such chunk: a world load dropped it.
    Gone,
    /// The chunk, handed over once.
    Made(Box<FloorChunk>),
}

impl FloorReadings {
    /// Asks for a chunk and returns its number, above zero. `O(1)`.
    pub(crate) fn request(&mut self, ask: FloorAsk) -> i64 {
        self.last += 1;
        self.asked.insert(self.last);
        self.waiting.push_back((self.last, ask));
        self.last
    }

    /// Hands over chunk `serial` if it has landed. `O(landed)`.
    pub(super) fn take(&mut self, serial: i64) -> Taken {
        if !self.asked.contains(&serial) {
            return Taken::Gone;
        }
        let Some(at) = self.landed.iter().position(|&(landed, _)| landed == serial) else {
            return Taken::Waiting;
        };
        self.asked.remove(&serial);
        Taken::Made(Box::new(self.landed.swap_remove(at).1))
    }

    /// Drops chunk `serial`, wherever it stands. `O(waiting + landed)`.
    pub(crate) fn cancel(&mut self, serial: i64) {
        if self.asked.remove(&serial) {
            self.waiting.retain(|&(waiting, _)| waiting != serial);
            self.landed.retain(|&(landed, _)| landed != serial);
        }
    }

    /// Drops every chunk (a world load); one being made is dropped as it lands.
    pub(crate) fn clear(&mut self) {
        self.asked.clear();
        self.waiting.clear();
        self.landed.clear();
    }

    // The chunks waiting, for the one reader; marks it out.
    fn start(&mut self) -> Option<(Vec<(i64, FloorAsk)>, WaterPlantCache)> {
        if self.reading || self.waiting.is_empty() {
            return None;
        }
        self.reading = true;
        Some((
            self.waiting.drain(..).collect(),
            std::mem::take(&mut self.plants),
        ))
    }

    fn land(&mut self, serial: i64, chunk: FloorChunk) {
        if self.asked.contains(&serial) {
            self.landed.push((serial, chunk));
        }
    }

    // Ends the reader: what the core could not answer waits at the front again, in order, for the
    // script's next poll to try. Whether others were asked for meanwhile and a new one can start.
    fn end(&mut self, busy: Vec<(i64, FloorAsk)>, plants: WaterPlantCache) -> bool {
        self.reading = false;
        self.plants = plants;
        let retry = busy.is_empty();
        self.refused = if retry { 0 } else { self.refused + 1 };
        for waiting in busy.into_iter().rev() {
            if self.asked.contains(&waiting.0) {
                self.waiting.push_front(waiting);
            }
        }
        retry && !self.waiting.is_empty()
    }
}

/// What the reader needs: the core, its turnstile, the readings and the pool's tracker.
#[derive(Clone)]
pub(super) struct FloorSpawner {
    pub(super) core: Arc<Mutex<SimCore>>,
    pub(super) turnstile: Arc<CoreTurnstile>,
    pub(super) readings: Arc<Mutex<FloorReadings>>,
    pub(super) async_jobs: Arc<super::super::async_jobs::AsyncJobs>,
}

/// Starts the reader when readings wait and none is out. A held core puts the readings back, and
/// every [`PATIENCE`] times that it does the next reader waits for it at the turnstile, at most
/// [`LONGEST_WAIT`]: simulation frames that overrun run back to back, and leave the core free for
/// some 40 us between two, which a try a frame hits by luck only. `O(1)` on the calling thread.
pub(super) fn pump(spawner: &FloorSpawner) {
    let (batch, mut plants, wait, catalogue) = {
        let mut readings = spawner.readings.lock().unwrap();
        let Some(catalogue) = readings.catalogue.clone() else {
            return;
        };
        let Some((batch, plants)) = readings.start() else {
            return;
        };
        let refused = readings.refused;
        (batch, plants, refused > 0 && refused.is_multiple_of(PATIENCE), catalogue)
    };
    let next = spawner.clone();
    spawner.async_jobs.spawn(move || {
        let mut queries = FrameQueries::default();
        let mut taken = Vec::with_capacity(batch.len());
        let core = if wait {
            next.turnstile.wait_at_most(&next.core, LONGEST_WAIT)
        } else {
            SimulationNode::try_lock_shared_core(&next.core)
        };
        if let Some(mut core) = core {
            queries = core.frame_queries().clone();
            taken.extend(batch.iter().map(|(_, ask)| FloorInputs::take(&mut core, &ask.request)));
        }
        taken.resize_with(batch.len(), || None);
        let mut busy = Vec::new();
        for ((serial, ask), inputs) in batch.into_iter().zip(taken) {
            let Some(inputs) = inputs else {
                busy.push((serial, ask));
                continue;
            };
            if !next.readings.lock().unwrap().asked.contains(&serial) {
                continue;
            }
            let chunk = FloorChunk::make(&catalogue, &inputs, &queries, &mut plants, &ask);
            // Dropped before the lock: the copies may be the last holders of large chunks.
            drop(inputs);
            next.readings.lock().unwrap().land(serial, chunk);
        }
        let more = next.readings.lock().unwrap().end(busy, plants);
        if more {
            pump(&next);
        }
    });
}

#[godot_api(secondary)]
impl SimulationNode {
    /// Takes what the script loaded of the vegetation pack's floor (`RENDER-151`), once, before
    /// the first layout; false for a dictionary that does not fit together. By model, in the
    /// order that numbers them: `flags` (1 lies along the ground, 2 a loose stone, 4 floats),
    /// `cards` (its layer of the cards' pictures, or -1), `sways` (the height its card sways by),
    /// and for its full and its reduced mesh `bounds` (AABB) and `ends` (the distance past which
    /// it draws none, or 0). `levels`: by distance band, a byte a model of what it draws there (1
    /// full, 2 reduced, 4 its card, 8 its card on the water), and `patched_from`, the first band
    /// past the patches' switch. By set: `tiles` (each `model`, `x`, `z`, `yaw`, `size` and
    /// `kept`, the plants that draw past the patches), `patches` (their layers) and `duff` (three
    /// colours a set). `beds`: the models of reeds, lilies, club-rush and sedge. `groups_from`:
    /// the first group's layer, or -1; `far_water`: whether far chunks draw the water's plants.
    #[func]
    pub fn set_floor_catalogue(&self, catalogue: VarDictionary) -> bool {
        let read = FloorCatalogue::read(&catalogue).map(Arc::new);
        let fits = read.is_some();
        self.floor_readings.lock().unwrap().catalogue = read;
        fits
    }

    /// Asks for a forest floor chunk, read and laid out on the background pool: the near chunk
    /// `key` for distance band `band`, or the far chunk `key` for a `band` below zero. `drawn` is
    /// how the terrain draws the patches it meets: `patches`, by patch key `step`, `cells` and
    /// `graded` (`terrain.gd` `drawn_ground`), `half`, half the world's size, and `span`, a
    /// patch's side; empty to stand on the graded ground alone. Returns the number to take it by,
    /// 0 before the catalogue. `O(patches)`.
    #[func]
    pub fn request_floor_layout(&self, key: Vector2i, band: i32, drawn: VarDictionary) -> i64 {
        let level = u8::try_from(band).map_or(FloorLevel::Far, FloorLevel::Near);
        let read = Drawn::read(&drawn);
        if read.is_none() && !drawn.is_empty() {
            godot_error!("Understory floor: how the terrain draws chunk {key} was not understood");
        }
        let ask = FloorAsk::new(key, level, read);
        let serial = {
            let mut readings = self.floor_readings.lock().unwrap();
            if readings.catalogue.is_none() {
                return 0;
            }
            readings.request(ask)
        };
        pump(&self.floor_spawner());
        serial
    }

    /// Layout `serial` once it is made: empty until then, `gone` if a world load dropped it.
    /// Handed over once. `O(values)` copied, never the core lock.
    ///
    /// `wet`: whether its ground holds water, so its plants depend on the water farther about.
    ///
    /// A near chunk: `groups`, each a draw: `draw` (twice the model's number, one more for its
    /// reduced mesh, -1 for the cards, -2 for the water's cards), `count`, `buffer` (a multimesh's,
    /// with one colour or custom value an instance), `bounds`, and for a mesh that ends `roots`
    /// (the box of its plants' roots) and `radius` (the farthest of them from the bounds' middle).
    /// `duff`: a surface's arrays, empty for none. `mask`: 25 by 25 bytes, 255 by slab, else the
    /// floor's cover from 1, for the grass to thin under. `solid`: by 4 m square, the stones a car
    /// cannot drive over (PackedVector4Array, the place and the radius).
    ///
    /// A far chunk: `land` and `water`, a multimesh's buffer each with one custom value an
    /// instance, and `cover`, 65 by 65 points of two bytes: the floor's cover and the margin to
    /// thin it by.
    #[func]
    pub fn take_floor_layout(&self, serial: i64) -> VarDictionary {
        let taken = self.floor_readings.lock().unwrap().take(serial);
        match taken {
            Taken::Made(made) => {
                let mut out = made.layout.to_dictionary();
                out.set("wet", made.wet);
                out
            }
            Taken::Gone => {
                let mut out = VarDictionary::new();
                out.set("gone", true);
                out
            }
            Taken::Waiting => {
                // A held core puts readings back: the poll tries again.
                pump(&self.floor_spawner());
                VarDictionary::new()
            }
        }
    }

    /// Drops layout `serial`: nothing is handed over for it.
    #[func]
    pub fn cancel_floor_layout(&self, serial: i64) {
        self.floor_readings.lock().unwrap().cancel(serial);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> FloorAsk {
        FloorAsk::new(Vector2i::ZERO, FloorLevel::Near(0), None)
    }

    #[test]
    fn a_held_core_puts_readings_back_in_order_and_a_dropped_one_is_gone() {
        let mut readings = FloorReadings::default();
        let serials = [(); 3].map(|()| readings.request(request()));
        let (batch, plants) = readings.start().unwrap();
        assert_eq!(batch.iter().map(|b| b.0).collect::<Vec<_>>(), serials);
        assert!(readings.start().is_none(), "one reader at a time");
        let later = readings.request(request());
        readings.cancel(serials[1]);
        // Nothing starts by itself on a held core; the script's poll does.
        assert!(!readings.end(batch, plants));
        assert!(matches!(readings.take(serials[0]), Taken::Waiting));
        assert!(matches!(readings.take(serials[1]), Taken::Gone));
        let (batch, plants) = readings.start().unwrap();
        let order: Vec<_> = batch.iter().map(|b| b.0).collect();
        assert_eq!(order, [serials[0], serials[2], later]);
        readings.clear();
        assert!(!readings.end(batch, plants));
        assert!(matches!(readings.take(later), Taken::Gone));
        assert!(readings.start().is_none());
    }

    #[test]
    fn a_bad_square_is_refused() {
        let new = |x: f32, span, step| FloorRequest::new(Vector2::new(x, 0.0), span, step, 11.5);
        assert!(new(0.0, 96.0, 1.5).is_some());
        for (x, span, step) in [
            (f32::NAN, 24.0, 1.0),
            (0.0, 0.0, 1.0),
            (0.0, f32::INFINITY, 1.0),
            (0.0, 24.0, 0.1),
            (0.0, 300.0, 1.0),
        ] {
            assert!(new(x, span, step).is_none(), "{x} {span} {step}");
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! What a forest floor chunk reads of the world, read on the background pool (`RENDER-155`).
//!
//! The floor's script asks for a chunk's reading and lays the chunk out once it has it. One
//! reader at a time takes the core under one `try_lock` for every reading asked for, copies what
//! they read ([`FloorInputs`]) and answers them one after another off the lock. As calls these
//! readings held Godot's main thread for 2 to 5 ms in every second frame of a turn over a city.
//!
//! Currency: the script notes the published revisions when it asks, and a reading is never older
//! than they are. An edit published later therefore always shows as a moved revision, and the
//! script throws the reading away as it does a layout under way.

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

/// One chunk's reading, as the script takes it.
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

    // The script's dictionary (`take_floor_reading`). `O(values)` copied.
    fn to_dictionary(&self) -> VarDictionary {
        let mut ground = self.lattice.to_dictionary();
        self.base.publish(&mut ground);
        let mut out = VarDictionary::new();
        out.set("ground", ground);
        out.set(
            "biome",
            (self.blend.as_ref()).map_or_else(VarDictionary::new, FloorBlend::to_dictionary),
        );
        out.set("field", self.field.floor_grid(&self.field_bytes));
        if let Some(plants) = &self.plants {
            out.set("plants", plants.to_dictionary());
        }
        out
    }
}

/// The readings asked for and the ones waiting to be taken.
#[derive(Default)]
pub(crate) struct FloorReadings {
    last: i64,
    // Every live reading: waiting, being read, or landed.
    asked: HashSet<i64>,
    waiting: VecDeque<(i64, FloorRequest)>,
    landed: Vec<(i64, FloorReading)>,
    // The reader is out, and with it the water plants' blocks.
    reading: bool,
    plants: WaterPlantCache,
    // Readers turned away by a held core since one got it.
    refused: u32,
}

/// What the script gets for a reading it asks after.
pub(super) enum Taken {
    /// Not read yet.
    Waiting,
    /// No such reading: a world load dropped it.
    Gone,
    /// The reading, handed over once.
    Read(Box<FloorReading>),
}

impl FloorReadings {
    /// Asks for a reading and returns its number, above zero. `O(1)`.
    pub(crate) fn request(&mut self, request: FloorRequest) -> i64 {
        self.last += 1;
        self.asked.insert(self.last);
        self.waiting.push_back((self.last, request));
        self.last
    }

    /// Hands over reading `serial` if it has landed. `O(landed)`.
    pub(super) fn take(&mut self, serial: i64) -> Taken {
        if !self.asked.contains(&serial) {
            return Taken::Gone;
        }
        let Some(at) = self.landed.iter().position(|&(landed, _)| landed == serial) else {
            return Taken::Waiting;
        };
        self.asked.remove(&serial);
        Taken::Read(Box::new(self.landed.swap_remove(at).1))
    }

    /// Drops reading `serial`, wherever it stands. `O(waiting + landed)`.
    pub(crate) fn cancel(&mut self, serial: i64) {
        if self.asked.remove(&serial) {
            self.waiting.retain(|&(waiting, _)| waiting != serial);
            self.landed.retain(|&(landed, _)| landed != serial);
        }
    }

    /// Drops every reading (a world load); one being read is dropped as it lands.
    pub(crate) fn clear(&mut self) {
        self.asked.clear();
        self.waiting.clear();
        self.landed.clear();
    }

    // The readings waiting, for the one reader; marks it out.
    fn start(&mut self) -> Option<(Vec<(i64, FloorRequest)>, WaterPlantCache)> {
        if self.reading || self.waiting.is_empty() {
            return None;
        }
        self.reading = true;
        Some((
            self.waiting.drain(..).collect(),
            std::mem::take(&mut self.plants),
        ))
    }

    fn land(&mut self, serial: i64, reading: FloorReading) {
        if self.asked.contains(&serial) {
            self.landed.push((serial, reading));
        }
    }

    // Ends the reader: what the core could not answer waits at the front again, in order, for the
    // script's next poll to try. Whether others were asked for meanwhile and a new one can start.
    fn end(&mut self, busy: Vec<(i64, FloorRequest)>, plants: WaterPlantCache) -> bool {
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
    let (batch, mut plants, wait) = {
        let mut readings = spawner.readings.lock().unwrap();
        let Some((batch, plants)) = readings.start() else {
            return;
        };
        let refused = readings.refused;
        (batch, plants, refused > 0 && refused.is_multiple_of(PATIENCE))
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
            taken.extend(batch.iter().map(|(_, request)| FloorInputs::take(&mut core, request)));
        }
        taken.resize_with(batch.len(), || None);
        let mut busy = Vec::new();
        for ((serial, request), inputs) in batch.into_iter().zip(taken) {
            let Some(inputs) = inputs else {
                busy.push((serial, request));
                continue;
            };
            if !next.readings.lock().unwrap().asked.contains(&serial) {
                continue;
            }
            let reading = FloorReading::read(&inputs, &queries, &mut plants, &request);
            // Dropped before the lock: the copies may be the last holders of large chunks.
            drop(inputs);
            next.readings.lock().unwrap().land(serial, reading);
        }
        let more = next.readings.lock().unwrap().end(busy, plants);
        if more {
            pump(&next);
        }
    });
}

#[godot_api(secondary)]
impl SimulationNode {
    /// Asks for what a forest floor chunk reads, on the background pool (`RENDER-155`): the
    /// `span` metre square at `origin` on a lattice of `step` metres, its floor weights `pad`
    /// metres farther. Returns the number to take it by, 0 for a bad square or more than 256
    /// steps a side. `O(1)`.
    #[func]
    pub fn request_floor_reading(&self, origin: Vector2, span: f32, step: f32, pad: f32) -> i64 {
        let Some(request) = FloorRequest::new(origin, span, step, pad) else {
            return 0;
        };
        let serial = self.floor_readings.lock().unwrap().request(request);
        pump(&self.floor_spawner());
        serial
    }

    /// Reading `serial` once it is read: empty until then, `gone` if a world load dropped it.
    /// Handed over once. `O(values)` copied, never the core lock.
    ///
    /// `ground` is the chunk's ground, `n = round(span / step) + 1` points a side, row-major from
    /// `origin`: `heights` (PackedFloat32Array, the graded ground) and `open` (PackedByteArray, 1
    /// where wild ground cover may grow, 2 for loose stones only. Both require natural ground: not
    /// a road deck, paving, a building pad, a field or water, the predicates `check_site` applies
    /// to wild plants, and not within a road's verge: Finnish roads run between cleared verges, so
    /// the floor keeps off them and the grass shows; a road's verge grows with its carriageway
    /// width, 1.5 to 6 m, else [`FLOOR_VERGE_M`]), with the share `margin` to thin it by toward
    /// one. Over water, `water_depth` and `water_level` (PackedFloat32Array) give the visible
    /// water's depth and its surface height at each point, 0 on land, so the shore's water plants
    /// stand in shallow water; water stays closed in `open`.
    ///
    /// The heights are the graded ground, which on ungraded ground is the bilinear source; the
    /// terrain draws that ground as triangles over the source samples, on a diagonal and at a
    /// step only its renderer knows. So the source samples under the square come too, on the 64 m
    /// tile lattice around it: `base` (PackedFloat32Array, row-major), `base_first` (the first
    /// sample's grid index, Vector2i), `base_size` (Vector2i) and `cell_m`, the sample spacing,
    /// with which the floor puts its ground on the drawn triangles.
    ///
    /// `biome` is [`Self::get_floor_blend`] over the padded square; `field` the forest floor field
    /// without revisions: RGBA8 on the 8 m land cover grid with a one-texel border, as the terrain
    /// patches' land cover (crown cover, the 40 m stand mean's square root, the open-canopy
    /// share), so the floor's plants and the terrain's floor colour end at the same edges
    /// (`VEG-52`); `plants`, where the weights hold water, [`Self::get_water_plant_grid`] over the
    /// square and a texel about it.
    #[func]
    pub fn take_floor_reading(&self, serial: i64) -> VarDictionary {
        let taken = self.floor_readings.lock().unwrap().take(serial);
        match taken {
            Taken::Read(reading) => reading.to_dictionary(),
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

    /// Drops reading `serial`: nothing is handed over for it.
    #[func]
    pub fn cancel_floor_reading(&self, serial: i64) {
        self.floor_readings.lock().unwrap().cancel(serial);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> FloorRequest {
        FloorRequest::new(Vector2::ZERO, 24.0, 1.0, 11.5).unwrap()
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

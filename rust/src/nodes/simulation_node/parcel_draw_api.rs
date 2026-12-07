// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcel system's drawing bridge (`PARCEL-09` part 2, `PARCEL-11`; `docs/parcels.md`
//! sections 19.7 and 19.15): the paint per chunk, a gesture's preview over it and the free and
//! built parcels of a chunk, for `parcel_paint_overlay.gd` and `parcel_outlines.gd`. Rust decides
//! every byte and line (`nodes/sim/render/paint_mask.rs`); the scripts upload.
//!
//! Every `try_` call takes the core without waiting and gives `busy` while another thread holds
//! it or a road commit's job holds the book (its "try", as the cell chunk calls). The scripts
//! read [`SimulationNode::try_get_parcel_draw_epochs`] every frame they show and ask for
//! revisions only when it moved or their ring took new chunks, then for the bytes of chunks
//! whose revision changed: with nothing changed no chunk is read.
//!
//! **Outlines off the core** (round T2b, `docs/parcels.md` 19.17). Under the core a chunk's
//! outlines are only planned: its parcels, their strips and revision, the box of their ground
//! (about 0.05 ms). Their heights are read after the core is released, from the published
//! surface (`FrameQueries`'s `SurfaceView`, which the release of the core brings up to date), on
//! the background pool: [`SimulationNode::try_start_parcel_outlines`] returns at once with a
//! [`ParcelOutlineJob`] the renderer polls. A chunk's ground revision (its regions' latest source
//! height change, read from that surface's heightmap) moves with a terrain edit there, so the
//! renderer lays those chunks again and no other.
//!
//! **The parcels of the land being painted** (round X1): once the paint tool's pointer rests
//! during a gesture, [`SimulationNode::start_parcel_rest_preview`] copies under the core what the
//! cut of the touched blocks reads and returns a [`ParcelRestJob`] that cuts and lays them off it.

use super::paint_api::paint_colour;
use super::*;
use crate::nodes::sim::render::paint_mask::{
    self, ChunkParcels, MASK_BYTES, OutlineMesh, OutlinePlan, published_ground_revision, rest,
};
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::paint::{
    PAINT_VALUES, Paint, PaintSession, PaintTool, RoadbedLand,
};
use std::sync::PoisonError;

/// How far above the graded ground the outlines lie, metres; the line shader pulls them towards
/// the eye as well (5 cm and 0.2 % of the distance).
const OUTLINE_LIFT_M: f64 = 0.15;

#[godot_api(secondary)]
impl SimulationNode {
    /// The book's change gates as six numbers (`paint_mask::draw_epochs`): `[0, 2)` move when
    /// the paint may have changed, `[0]` and `[2, 5)` when the parcels drawn may have, and `[5]`
    /// (the published surface's heightmap generation) when their ground may have. Empty while
    /// busy. `O(1)`.
    #[func]
    pub fn try_get_parcel_draw_epochs(&self) -> PackedInt64Array {
        let epochs = {
            let Some(core) = self.try_lock_core() else {
                return PackedInt64Array::new();
            };
            if core.parcels.in_job() {
                return PackedInt64Array::new();
            }
            paint_mask::draw_epochs(&core.parcels, core.terrain_payload_global_generation)
        };
        // read once the core is released: the release publishes the surface
        let ground = (self.frame_queries().surface)
            .map_or(0, |surface| surface.terrain().source_generation());
        epochs.iter().chain([&ground]).map(|&e| e as i64).collect()
    }

    /// The paint revision of each chunk of `chunks` (`x, z` pairs, render chunks of 512 m from
    /// the world's centre): `busy`, `states` (one `int` a chunk: 0 for no paint, else a hash of
    /// its codes) and `read` (chunks whose texels were read). `O(65,536)` a chunk with paint.
    #[func]
    pub fn try_get_parcel_paint_chunk_states(&self, chunks: PackedInt32Array) -> VarDictionary {
        let mut result = busy();
        let Some(core) = self.try_lock_core() else {
            return result;
        };
        if core.parcels.in_job() {
            return result;
        }
        let raster = core.parcels.raster();
        let mut scratch = Box::new([0u8; MASK_BYTES]);
        let mut read = 0;
        let mut states = PackedInt64Array::new();
        for chunk in chunks.as_slice().as_chunks::<2>().0 {
            let revision = paint_mask::paint_revision(raster, *chunk, &mut scratch);
            read += i64::from(revision != 0);
            states.push(revision as i64);
        }
        result.set("busy", false);
        result.set("states", states);
        result.set("read", read);
        result
    }

    /// Chunk `(x, z)`'s paint: `busy`, `revision` (as the states give it), `painted` (texels not
    /// "none") and `mask` (65,536 bytes, one paint code a 2 m texel, row by row along x, rows
    /// along z; empty for a chunk with no paint). The mask is made under the core, copied after.
    /// `O(65,536)`.
    #[func]
    pub fn try_get_parcel_paint_chunk(&self, chunk_x: i32, chunk_z: i32) -> VarDictionary {
        let mut result = busy();
        let mut mask = Box::new([0u8; MASK_BYTES]);
        let painted = {
            let Some(core) = self.try_lock_core() else {
                return result;
            };
            if core.parcels.in_job() {
                return result;
            }
            paint_mask::paint_mask(core.parcels.raster(), [chunk_x, chunk_z], &mut mask)
        };
        result.set("busy", false);
        result.set("painted", i64::from(painted));
        if painted == 0 {
            result.set("revision", 0i64);
            result.set("mask", PackedByteArray::new());
        } else {
            result.set("revision", paint_mask::mask_revision(&mask) as i64);
            result.set("mask", PackedByteArray::from(&mask[..]));
        }
        result
    }

    /// A gesture's preview over the committed paint, from the arrays `paint_begin` and
    /// `paint_move` return (`chunks` `[x, z, first, count]` per raster chunk, `texels`,
    /// `values`; `docs/parcels.md` 19.7): `busy`, `chunks` (`x, z` pairs, the render chunks the
    /// changes lie in, ascending) and `masks` (one 65,536-byte mask each: the committed codes,
    /// a changed texel's new code with bit 16 set, which the shader draws in its preview look).
    /// `O(65,536)` a chunk touched and `O(k log m)` for the changes.
    #[func]
    pub fn try_get_parcel_paint_preview(
        &self,
        chunks: PackedInt32Array,
        texels: PackedInt32Array,
        values: PackedByteArray,
    ) -> VarDictionary {
        let mut result = busy();
        let mut masks = Vec::new();
        {
            let Some(core) = self.try_lock_core() else {
                return result;
            };
            if core.parcels.in_job() {
                return result;
            }
            paint_mask::preview_masks(
                core.parcels.raster(),
                chunks.as_slice(),
                texels.as_slice(),
                values.as_slice(),
                &mut masks,
            );
        }
        let mut keys = PackedInt32Array::new();
        let mut arrays = VarArray::new();
        for (chunk, mask) in &masks {
            keys.extend(*chunk);
            arrays.push(&PackedByteArray::from(&mask[..]).to_variant());
        }
        result.set("busy", false);
        result.set("chunks", keys);
        result.set("masks", arrays);
        result
    }

    /// The paint's palette for the shader (`paint_mask::palette`): 32 RGBA8 entries, linear
    /// light, alpha the tint's opacity; entry `c` is code `c` committed, `16 + c` in a preview.
    /// The colours are the paint tool's palette's (`paint_api::paint_colour`, their one
    /// definition). Waits for the core. `O(values)`.
    #[func]
    pub fn get_parcel_paint_palette(&self) -> PackedByteArray {
        let core = self.lock_core();
        let mut colours = [[0.0; 3]; PAINT_VALUES];
        for (code, colour) in colours.iter_mut().enumerate() {
            if let Some(paint) = Paint::from_code(code as u8) {
                *colour = paint_colour(&core, paint);
            }
        }
        PackedByteArray::from(&paint_mask::palette(&colours)[..])
    }

    /// The parcels' revision of each chunk of `chunks` (`x, z` pairs): `busy`, `states` (0 for
    /// a chunk that draws no parcel, else a hash of what names its parcels) and `grounds` (the
    /// ground revision of its outlines on the published surface, `paint_mask::ground_revision`;
    /// a laid chunk whose ground revision moved is laid again). Reads no parcel polygon:
    /// `O(k (log B + v) + p)` a chunk for its `k` blocks of `v` outline vertices and `p` parcels.
    #[func]
    pub fn try_get_parcel_chunk_states(&self, chunks: PackedInt32Array) -> VarDictionary {
        let mut result = busy();
        let mut states = PackedInt64Array::new();
        let mut boxes = Vec::new();
        {
            let Some(core) = self.try_lock_core() else {
                return result;
            };
            if core.parcels.in_job() {
                return result;
            }
            let mut scratch = ChunkParcels::default();
            for chunk in chunks.as_slice().as_chunks::<2>().0 {
                let revision = paint_mask::parcels_revision(&core.parcels, *chunk, &mut scratch);
                states.push(revision as i64);
                boxes.push(paint_mask::outline_box(&core.parcels, &scratch));
            }
        }
        let queries = self.frame_queries();
        let grounds: PackedInt64Array = (boxes.iter())
            .map(|&bounds| published_ground_revision(&queries, bounds) as i64)
            .collect();
        result.set("busy", false);
        result.set("states", states);
        result.set("grounds", grounds);
        result
    }

    /// The free and built parcels chunk `(x, z)` draws (`docs/parcels.md` 19.7): `busy`,
    /// `revision` (as the states give it), `ground` (the ground revision it was laid on); the
    /// polygons, `points` (world `x, z` metres, back to back, counter-clockwise), `starts` (each
    /// polygon's first point), `land_uses` (1 to 9, 0 for a free parcel not zoned) and `built`
    /// (1 built, 0 free); and their outlines on the graded ground as
    /// `road_tool_line_depth.gdshader`'s triangle list: `vertices`, `uv`, `uv2`, `custom0` (the
    /// look: 0 free, 1 free and not zoned, 2 built) and `indices`, with `build_ms` (under the
    /// core) and `pack_ms` (after it: the heights and the mesh). Only the plan is made under the
    /// core; the heights are read from the published surface after it, in parallel on the shared
    /// pool, while this call waits (the renderer uses [`Self::try_start_parcel_outlines`], which
    /// does not). `O(k log B + P + L / 8 m)` for the chunk's `k` blocks, `P` points and outline
    /// length `L`, and a graded-ground query a point off the core.
    #[func]
    pub fn try_get_parcels_in_chunk(&self, chunk_x: i32, chunk_z: i32) -> VarDictionary {
        let mut result = busy();
        let start = Instant::now();
        let Some(mut plan) = self.plan_outlines([chunk_x, chunk_z]) else {
            return result;
        };
        let queries = self.frame_queries();
        if queries.surface.is_none() {
            return result;
        }
        let build_ms = start.elapsed().as_secs_f64() * 1000.0;
        let ground = published_ground_revision(&queries, plan.bounds);
        let mesh = plan.lay(&queries, OUTLINE_LIFT_M);
        let parcels = &plan.parcels;
        result.set("busy", false);
        result.set("revision", plan.revision as i64);
        result.set("ground", ground as i64);
        result.set(
            "points",
            (parcels.points.iter())
                .map(|p| Vector2::new(p[0] as f32, p[1] as f32))
                .collect::<PackedVector2Array>(),
        );
        result.set(
            "starts",
            parcels
                .starts
                .iter()
                .map(|&s| s as i32)
                .collect::<PackedInt32Array>(),
        );
        result.set(
            "land_uses",
            PackedByteArray::from(parcels.land_uses.as_slice()),
        );
        result.set(
            "built",
            (parcels.looks.iter())
                .map(|&look| u8::from(look == paint_mask::OutlineLook::Built))
                .collect::<PackedByteArray>(),
        );
        set_mesh(&mut result, &mesh);
        result.set("build_ms", build_ms);
        result.set("pack_ms", start.elapsed().as_secs_f64() * 1000.0 - build_ms);
        result
    }

    /// Starts laying chunk `(x, z)`'s outlines on the ground (round T2b): `busy`; `revision` (as
    /// the states give it), `ground` (the ground revision the heights are read at, as the states
    /// give it) and `plan_ms` (the time the core was held); and `job`, a `ParcelOutlineJob`
    /// whose `try_take` gives the mesh once the background pool laid it. The
    /// core is held only for the plan: the chunk's parcels, their strips and revision and the box
    /// of their ground, `O(k log B + P + L / 8 m)` with no height read; the heights are read from
    /// the published surface, which the core's release brings up to date.
    #[func]
    pub fn try_start_parcel_outlines(&self, chunk_x: i32, chunk_z: i32) -> VarDictionary {
        let mut result = busy();
        let start = Instant::now();
        let Some(mut plan) = self.plan_outlines([chunk_x, chunk_z]) else {
            return result;
        };
        let plan_ms = start.elapsed().as_secs_f64() * 1000.0;
        let queries = self.frame_queries();
        if queries.surface.is_none() {
            return result;
        }
        let (revision, ground) = (
            plan.revision,
            published_ground_revision(&queries, plan.bounds),
        );
        let landed = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&landed);
        crate::thread_pools::spawn(move || {
            let start = Instant::now();
            let mesh = plan.lay(&queries, OUTLINE_LIFT_M);
            let lay_ms = start.elapsed().as_secs_f64() * 1000.0;
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some((mesh, lay_ms));
        });
        result.set("busy", false);
        result.set("revision", revision as i64);
        result.set("ground", ground as i64);
        result.set("plan_ms", plan_ms);
        result.set("job", Gd::from_object(ParcelOutlineJob { landed }));
        result
    }

    /// Starts the parcels of the land being painted, once the pointer rests (round X1,
    /// `docs/parcels.md` section 2): the blocks the gesture in progress's whole preview touches,
    /// cut as its commit will cut them, drawn in place of the standing outlines of the render
    /// chunks that draw them. Returns `active` (false without a gesture or a block near its
    /// changes: nothing to draw), `plan_ms` (the time the core was held) and `job`, a
    /// `ParcelRestJob` whose `try_take` gives the chunks' outlines once the background pool laid
    /// them; `busy` while the published surface is not there yet. Waits for the core, as a paint
    /// move does, and holds it only for copies (`paint_mask::rest::RestPlan::of`): the count, the
    /// cuts and the heights run off it. Dropping the job drops its result.
    #[func]
    pub fn start_parcel_rest_preview(&mut self) -> VarDictionary {
        let mut result = busy();
        result.set("busy", false);
        result.set("active", false);
        let Some(texels) = rest::texel_box(self.paint.preview()) else {
            return result;
        };
        let changes = self.paint.preview().to_vec();
        let start = Instant::now();
        let plan = {
            let mut core = CoreGuard::new(
                Self::wait_for_shared_core(&self.core_turnstile, &self.core),
                &self.snapshot,
            );
            core.adopt_pending_cell_lots();
            rest::RestPlan::of(&core.parcels, changes, texels)
        };
        let plan_ms = start.elapsed().as_secs_f64() * 1000.0;
        let Some(mut plan) = plan else {
            return result;
        };
        let queries = self.frame_queries();
        if queries.surface.is_none() {
            result.set("busy", true);
            return result;
        }
        self.paint.rest_plans += 1;
        let landed = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&landed);
        crate::thread_pools::spawn(move || {
            // a newer rest or a cancel dropped the handle: nothing to draw
            let dropped = |slot: &Arc<_>| Arc::strong_count(slot) == 1;
            if dropped(&slot) {
                return;
            }
            let start = Instant::now();
            let cut = plan.cut();
            let cut_ms = start.elapsed().as_secs_f64() * 1000.0;
            if dropped(&slot) {
                return;
            }
            let start = Instant::now();
            let chunks: Vec<([i32; 2], OutlineMesh)> = (cut.chunks.into_iter())
                .map(|chunk| (chunk.chunk, chunk.lay(&queries, OUTLINE_LIFT_M)))
                .collect();
            let landed = RestLanded {
                chunks,
                touched: cut.touched,
                cut_ms,
                lay_ms: start.elapsed().as_secs_f64() * 1000.0,
            };
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(landed);
        });
        result.set("active", true);
        result.set("plan_ms", plan_ms);
        result.set("job", Gd::from_object(ParcelRestJob { landed }));
        result
    }

    /// How many rest previews were planned since the node was made (round X1): the proof, for
    /// the idle tests, that a pointer that moves on or stays still plans none. `O(1)`.
    #[func]
    pub fn get_parcel_rest_plans(&self) -> i64 {
        self.paint.rest_plans as i64
    }

    // Chunk `chunk`'s outline plan, made under the core and released at once; `None` while
    // busy. Its cost is the plan's (`OutlinePlan::of`).
    fn plan_outlines(&self, chunk: [i32; 2]) -> Option<OutlinePlan> {
        let core = self.try_lock_core()?;
        if core.parcels.in_job() {
            return None;
        }
        Some(OutlinePlan::of(&core.parcels, chunk))
    }

    /// Fills the block that holds the world point `at` (`x`, `z` metres) with the paint code
    /// `value` (0 to 11), as the paint tool's block fill does, through the book (`PaintSession`
    /// on its raster, then `note_paint`); returns the texels written, 0 for none or an unknown
    /// value. For tests and the agent tools until the paint tool's bridge (round T1) is in the
    /// tree: the edit is not on the undo history. Waits for the core and adopts first.
    #[func]
    pub fn debug_parcel_paint_fill(&self, at: Vector2, value: i32) -> i64 {
        let Some(value) = u8::try_from(value).ok().and_then(Paint::from_code) else {
            return 0;
        };
        let press = [
            (f64::from(at.x) * 1000.0).round() as i64,
            (f64::from(at.y) * 1000.0).round() as i64,
        ];
        let mut core = self.lock_core();
        core.adopt_pending_cell_lots();
        let core = &mut *core;
        let book = &mut core.parcels;
        let mut session = PaintSession::new();
        let changes = {
            let store = book.store();
            let mut keys = Vec::new();
            store.blocks_in_chunk(book.world().cell_of(press), &mut keys);
            let near: Vec<&RoadBlock> = keys.iter().filter_map(|&k| store.block(k)).collect();
            let mut land = RoadbedLand::new(&core.transit_network.roadbed);
            session.begin(
                book.raster(),
                &mut land,
                &near,
                PaintTool::Fill,
                value,
                press,
            );
            session.preview().to_vec()
        };
        let written = session.commit(book.raster_mut());
        book.note_paint(&changes);
        super::vegetation_api::bump_painted_patches(core, &changes);
        written as i64
    }
}

/// One chunk's outlines being laid on the ground off the core (round T2b, `docs/parcels.md`
/// 19.17), from [`SimulationNode::try_start_parcel_outlines`]: the renderer keeps it and polls
/// [`Self::try_take`] each frame until the mesh is there. Dropping it drops the mesh when it
/// lands; the work runs to its end on the background pool either way.
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct ParcelOutlineJob {
    // The mesh and the milliseconds its laying took, once the pool laid it.
    landed: Arc<Mutex<Option<(OutlineMesh, f64)>>>,
}

#[godot_api]
impl ParcelOutlineJob {
    /// `ready` false while the pool is still laying; once, the mesh as
    /// `road_tool_line_depth.gdshader`'s triangle list (`vertices`, `uv`, `uv2`, `custom0`,
    /// `indices`, as [`SimulationNode::try_get_parcels_in_chunk`] gives them) and `lay_ms` (the
    /// heights and the mesh, off the core), with `ready` true. A later call gives `ready` false
    /// again. `O(1)` until then, then a copy of the mesh's arrays.
    #[func]
    pub fn try_take(&self) -> VarDictionary {
        let mut result = VarDictionary::new();
        let taken = self
            .landed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        result.set("ready", taken.is_some());
        if let Some((mesh, lay_ms)) = taken {
            set_mesh(&mut result, &mesh);
            result.set("lay_ms", lay_ms);
        }
        result
    }
}

// A rest preview as the background pool laid it.
struct RestLanded {
    chunks: Vec<([i32; 2], OutlineMesh)>,
    touched: usize,
    cut_ms: f64,
    lay_ms: f64,
}

/// The parcels of the land being painted, being cut and laid off the core (round X1,
/// `docs/parcels.md` section 2), from [`SimulationNode::start_parcel_rest_preview`]: the outlines
/// keep it and poll [`Self::try_take`] each frame until it lands. Dropping it (a newer rest, the
/// pointer moving on, a commit or a cancel) drops the result; the work stops at its next step.
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct ParcelRestJob {
    landed: Arc<Mutex<Option<RestLanded>>>,
}

#[godot_api]
impl ParcelRestJob {
    /// `ready` false while the pool is still at work; once, with `ready` true: `chunks` (`x, z`
    /// pairs, the render chunks that draw a block the gesture touches, ascending), `meshes` (one
    /// Dictionary each, the chunk's whole outline mesh as `try_take` of `ParcelOutlineJob` gives
    /// it: the standing parcels of its other blocks, the touched blocks' as the commit will cut
    /// them), `blocks` (the blocks touched), `cut_ms` and `lay_ms` (off the core). A later call
    /// gives `ready` false again. `O(1)` until then, then a copy of the meshes' arrays.
    #[func]
    pub fn try_take(&self) -> VarDictionary {
        let mut result = VarDictionary::new();
        let taken = (self.landed.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        result.set("ready", taken.is_some());
        if let Some(landed) = taken {
            let mut chunks = PackedInt32Array::new();
            let mut meshes = VarArray::new();
            for (chunk, mesh) in &landed.chunks {
                chunks.extend(*chunk);
                let mut arrays = VarDictionary::new();
                set_mesh(&mut arrays, mesh);
                meshes.push(&arrays.to_variant());
            }
            result.set("chunks", chunks);
            result.set("meshes", meshes);
            result.set("blocks", landed.touched as i64);
            result.set("cut_ms", landed.cut_ms);
            result.set("lay_ms", landed.lay_ms);
        }
        result
    }
}

// The outline mesh's arrays into `result`, as `road_tool_line_depth.gdshader` reads them.
fn set_mesh(result: &mut VarDictionary, mesh: &OutlineMesh) {
    let vector3 = |p: &[f32; 3]| Vector3::new(p[0], p[1], p[2]);
    let vector2 = |p: &[f32; 2]| Vector2::new(p[0], p[1]);
    result.set(
        "vertices",
        mesh.vertices
            .iter()
            .map(vector3)
            .collect::<PackedVector3Array>(),
    );
    result.set(
        "uv",
        mesh.uv.iter().map(vector2).collect::<PackedVector2Array>(),
    );
    result.set(
        "uv2",
        mesh.uv2.iter().map(vector2).collect::<PackedVector2Array>(),
    );
    result.set("custom0", PackedFloat32Array::from(mesh.custom0.as_slice()));
    result.set("indices", PackedInt32Array::from(mesh.indices.as_slice()));
}

// A result that says busy until filled.
fn busy() -> VarDictionary {
    let mut result = VarDictionary::new();
    result.set("busy", true);
    result
}

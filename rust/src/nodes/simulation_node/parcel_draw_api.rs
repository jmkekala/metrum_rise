// SPDX-License-Identifier: GPL-3.0-or-later

//! The parcel system's drawing bridge (`PARCEL-09` part 2, `PARCEL-11`; `docs/parcels.md`
//! sections 19.7 and 19.15): the free and built parcels of a chunk, their fills and the zoned
//! frontage's curb lines, for `parcel_outlines.gd`. Rust decides every line and triangle
//! (`nodes/sim/render/paint_mask.rs`); the script uploads. Round V1 (20.19) drew the zoned land
//! with the parcels' exact fills and dropped the 2 m texel tint and its calls.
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
//! **The parcels of the land being zoned** (round F3, `docs/parcels.md` 20.6): while the zoning
//! drag's answer says `pending`, the outlines poll [`SimulationNode::paint_preview`], which gives
//! the touched chunks' outline meshes once the background pool cut and laid them
//! (`paint_api.rs`).

use super::*;
use crate::nodes::sim::render::paint_mask::{
    self, ChunkParcels, OutlineMesh, OutlinePlan, published_ground_revision,
};
use crate::simulation::parcels::frontage::LineValue;
use std::sync::PoisonError;

/// How far above the graded ground the outlines lie, metres; the line shader pulls them towards
/// the eye as well (5 cm and 0.2 % of the distance).
pub(super) const OUTLINE_LIFT_M: f64 = 0.15;

#[godot_api(secondary)]
impl SimulationNode {
    /// The book's change gates as seven numbers (`paint_mask::draw_epochs`): `[0, 2)` move when
    /// the zoned-land raster may have changed, `[0]` and `[2, 6)` when the parcels drawn or their
    /// curb lines may have (`[5]` the line steps, round F4), and `[6]` (the published surface's
    /// heightmap generation) when their ground may have. Empty while busy. `O(1)`.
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

    /// The zoning drag's live preview (round F3, `docs/parcels.md` 20.6), polled while its
    /// answer says `pending`: `ready` false until the background pool cut and laid the parcels
    /// the release would give; once, with `ready` true: `chunks` (`x, z` pairs, the render
    /// chunks that draw a block the drag's lines touch, ascending), `meshes` (one Dictionary
    /// each, the chunk's whole outline mesh as `ParcelOutlineJob.try_take` gives it: the standing
    /// parcels of its other blocks, the touched blocks' as the release will cut them), `blocks`
    /// (the blocks touched), `cut_ms` and `lay_ms` (off the core), `status` (the drag's status
    /// line with this preview's word on a stretch that gives no parcel, round F6: the pointer may
    /// be still when it lands), `hover` (round F8: the hover's parcel preview, no drag in
    /// progress; a press that took it over gets it as the drag's). `pending` says whether a newer
    /// cut is in flight or waits. A result the lines moved on from is not given. Never takes the
    /// core; `O(1)` until a result lands, then a copy of its meshes' arrays.
    #[func]
    pub fn paint_preview(&mut self) -> VarDictionary {
        let queries = self.frame_queries();
        let landed = self.paint.take_preview(&queries);
        let mut result = VarDictionary::new();
        result.set("ready", landed.is_some());
        if let Some(landed) = landed {
            result.set("hover", !self.paint.drag_active());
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
            result.set("status", GString::from(self.paint.drag_status().as_str()));
        }
        result.set("pending", self.paint.pending());
        result
    }

    /// How many drag previews were cut since the node was made (round F3; round X1's count of
    /// rest plans before it): the proof, for the idle tests, that a still pointer cuts none.
    /// `O(1)`.
    #[func]
    pub fn get_zone_previews(&self) -> i64 {
        self.paint.previews as i64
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

    /// The Block click at the world point `at` (`x`, `z` metres) with the line value `value` (0
    /// erase, 1 to 9 the land uses, 10 keep empty), as the block gesture of `docs/parcels.md`
    /// section 20.6 does (`SimCore::zone_block_at`, one line step on the undo history; since
    /// round F7 the unzoned run of curb nearest the point, the whole block when nothing is
    /// zoned, nothing on zoned curb; erase clears every run not kept empty); returns the lines written, 0 for none, an unknown value
    /// or a point in no block. For tests that zone a town before they drive the tool. Waits for
    /// the core and adopts first.
    #[func]
    pub fn debug_parcel_paint_fill(&self, at: Vector2, value: i32) -> i64 {
        let Some(value) = u8::try_from(value).ok().and_then(LineValue::from_code) else {
            return 0;
        };
        let press = [
            (f64::from(at.x) * 1000.0).round() as i64,
            (f64::from(at.y) * 1000.0).round() as i64,
        ];
        let mut core = self.lock_core();
        match core.zone_block_at(press, value) {
            Some(Ok(lines)) => lines as i64,
            _ => 0,
        }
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

// The outline mesh's arrays into `result`, as `road_tool_line_depth.gdshader` reads them.
pub(super) fn set_mesh(result: &mut VarDictionary, mesh: &OutlineMesh) {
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
    // the zoned free parcels' fills (round V1): a second surface, empty for a mesh of lines only
    result.set(
        "fill_vertices",
        mesh.fill_vertices
            .iter()
            .map(vector3)
            .collect::<PackedVector3Array>(),
    );
    result.set("fill_custom0", PackedFloat32Array::from(mesh.fill_custom0.as_slice()));
    result.set("fill_indices", PackedInt32Array::from(mesh.fill_indices.as_slice()));
}

// A result that says busy until filled.
fn busy() -> VarDictionary {
    let mut result = VarDictionary::new();
    result.set("busy", true);
    result
}

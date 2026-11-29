// SPDX-License-Identifier: GPL-3.0-or-later

//! Road-tool preview requests, the immutable road-tool query snapshot and the synchronous
//! preview (`ROAD-68-E`): the commit's own plan, compiled pieces and their dependency
//! fingerprint, built on the road tool's context without the core lock.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use crate::simulation::network::road_types::{RoadAttributes, RoadTypePockets};
use godot::prelude::Vector3;

use super::graded_stage::{GradedPose, GradedPreview};
use super::road_edit_plan::{
    CoreLand, PlottedOverlap, RoadEditPlan, RoadLandTake, first_plotted_overlap,
};
use super::road_tool_land::ViewLand;
use super::road_terrain_inputs::RoadTerrainInputs;
use super::road_tool_context::RoadPreviewContext;
use super::state::SimCore;
use crate::nodes::sim::road_tool::draw::chunks::PreviewOverlay;
use crate::nodes::sim::road_tool::draw::marks::JoinMarks;
use crate::nodes::sim::road_tool::hue::{HueState, OffFrameHue};
use crate::nodes::sim::road_tool::validate_road_candidate_against_water;
use crate::simulation::network::graph::{RegionGraph, RoadMedian, RoadParking};
use crate::simulation::network::render::RoadChunkMap;
use crate::simulation::network::render::road::{PreviewChunk, RoadRenderer};
use crate::simulation::network::road_edit::{
    DraftGround, PreparedRoadInput, RoadPreviewValidation, RoadProfile, prepare_road_input_for_tool,
    validate_road_candidate_fast,
};
use crate::simulation::network::roadbed::{
    PieceMesh, RoadbedDelta, RoadbedRestore, RoadbedSystem, SurfaceChunkKey,
    preview_candidate_roadbed_half_width_m,
};
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::terrain::graded::{GradedSurface, QueryScratch, TerrainQueryIndex};
use crate::simulation::water::WaterSystem;

/// One road-tool stroke submitted for preview or commit planning.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RoadPreviewRequest {
    pub(crate) surface_generation: u64,
    pub(crate) points: Vec<Vector3>,
    pub(crate) fwd_lanes: i32,
    pub(crate) bkw_lanes: i32,
    pub(crate) snap_to_existing_roads: bool,
    /// The stroke's profile (`ROAD-112` round H, [`RoadProfile`]): following the ground, a held
    /// ground road or an explicit bridge of a segmented draft, or the tunnel intent (`ROAD-61`).
    /// Part of the preview's and the plan's identity.
    pub(crate) profile: RoadProfile,
    /// The road tool's median (`ROAD-80`): part of the preview's and the plan's identity; the
    /// stroke's edge carries it and its corridor checks widen by it.
    pub(crate) median: Option<RoadMedian>,
    /// The road tool's kerbside parking (`PARK-05`), part of the identity like `median`.
    pub(crate) parking: RoadParking,
    /// The road tool's road-type attributes (`ROAD-101`): part of the preview's and the plan's
    /// identity; the stroke's edge and its pieces carry them.
    pub(crate) attributes: RoadAttributes,
}

/// Corridor clearance of a stroke against live parcels and plotted reservations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RoadCorridorClearance {
    /// Parcels the corridor overlaps: informational, since a stroke takes zoned land
    /// (`ZONE-09`, decision D8).
    pub(crate) overlapping_parcels: usize,
    /// Lowest overlapping parcel id, present when any parcel overlaps.
    pub(crate) first_overlapping_parcel: Option<u64>,
    /// Whether the corridor overlaps a committed field reservation (`field_overlap`).
    pub(crate) field_overlap: bool,
    /// Whether the corridor overlaps a mine's extraction area (`extraction_area_overlap`).
    pub(crate) extraction_overlap: bool,
    /// Whether the corridor overlaps the lot of an explicitly placed building
    /// (`plotted_building_overlap`).
    pub(crate) plotted_overlap: bool,
    /// Zoning overlay revision the parcel query read.
    pub(crate) zoning_revision: u64,
    /// Agriculture field revision the field query read.
    pub(crate) field_revision: u64,
}

/// The pieces a stroke's plan installs and those it replaces, as its commit would install them
/// on the road tool's view (`installed`, `replaced`).
pub(crate) type StrokePieces<'a> = (&'a [&'a PieceMesh], &'a [&'a PieceMesh]);

impl RoadCorridorClearance {
    /// Queries the parcel chunk index along the corridor that the lanes, the `median` and the
    /// sidewalks (or a road without them its shoulders, `attributes`) cover, and the plotted
    /// land: with the stroke's `pieces` the commit's own test of them against the live fields,
    /// extraction areas and explicit sites, so a bridge's deck refuses nothing its commit
    /// accepts (`ZONE-09` decisions D2, D8); without (no complete plan on the view) the
    /// corridor's. O(corridor segments × parcels in the touched chunks) plus O(pieces ×
    /// reservations in their bounds), or the corridor's O(segments × polygons and sites in the
    /// touched chunks); every site is a candidate while the site query index is stale.
    pub(crate) fn evaluate(
        core: &SimCore,
        points: &[Vector3],
        (fwd_lanes, bkw_lanes): (i32, i32),
        (median, parking, attributes): (Option<RoadMedian>, RoadParking, RoadAttributes),
        pieces: Option<StrokePieces<'_>>,
    ) -> Self {
        let lanes = |count: i32| count.clamp(0, i32::from(u8::MAX)) as u8;
        let (fwd, bkw) = (lanes(fwd_lanes), lanes(bkw_lanes));
        let half_width = attributes.carriageway_width_m(fwd, bkw, median, parking) * 0.5
            + attributes.corridor_side_m(fwd == 0 && bkw == 0);
        let parcels = core
            .zoning
            .parcel_ids_overlapping_road_corridor(points, half_width);
        let (field_overlap, extraction_overlap, plotted_overlap) = match pieces {
            Some((installed, replaced)) => {
                let plotted = first_plotted_overlap(&CoreLand::of(core), installed, replaced);
                (
                    plotted == Some(PlottedOverlap::Field),
                    plotted == Some(PlottedOverlap::ExtractionArea),
                    matches!(plotted, Some(PlottedOverlap::Building(_))),
                )
            }
            None => (
                core.allocator
                    .field_clearance
                    .overlaps_road_corridor(points, half_width),
                core.allocator
                    .extraction_clearance
                    .overlaps_road_corridor(points, half_width),
                corridor_overlaps_explicit_site(core, points, half_width),
            ),
        };
        Self {
            overlapping_parcels: parcels.len(),
            first_overlapping_parcel: parcels.first().copied(),
            field_overlap,
            extraction_overlap,
            plotted_overlap,
            zoning_revision: core.zoning.overlay_revision(),
            field_revision: core.agriculture.visual_revision(),
        }
    }
}

// Whether a segment of the corridor of `half_width` along `points` overlaps an explicit site's
// lot.
fn corridor_overlaps_explicit_site(core: &SimCore, points: &[Vector3], half_width: f32) -> bool {
    use crate::simulation::agriculture::PolygonFootprint;
    use godot::prelude::Vector2;
    let cell_m = core.config.zone_cell_m;
    points.windows(2).any(|pair| {
        let start = Vector2::new(pair[0].x, pair[0].z);
        let end = Vector2::new(pair[1].x, pair[1].z);
        let delta = end - start;
        if delta.length_squared() <= f32::EPSILON {
            return false;
        }
        let normal = Vector2::new(delta.y, -delta.x).normalized() * half_width;
        let quad = [start - normal, end - normal, end + normal, start + normal];
        let corridor = PolygonFootprint::new(&quad);
        core.allocator
            .first_explicit_site_lot(corridor.min, corridor.max, cell_m, None, |lot| {
                corridor.overlaps(&PolygonFootprint::new(lot))
            })
            .is_some()
    })
}

// The canonical graded surface of a terrain and roadbed with their site patches and shared query
// index, with one scratch buffer per thread that reads it.
fn graded_surface_of<T>(
    (terrain, roadbed): (&TerrainSystem, &RoadbedSystem),
    terrain_inputs: &RoadTerrainInputs,
    query_index: &TerrainQueryIndex,
    query: impl FnOnce(&GradedSurface<'_>, &mut QueryScratch) -> T,
) -> T {
    thread_local! {
        static SCRATCH: RefCell<QueryScratch> = RefCell::default();
    }
    let sites = super::graded_stage::PreviewSites::new(terrain, terrain_inputs);
    let surface = GradedSurface {
        terrain,
        roadbed,
        sites: &sites,
        query_index: Some(query_index),
    };
    SCRATCH.with_borrow_mut(|scratch| query(&surface, scratch))
}

/// [`ViewGround::key`]: what a view's graded surface reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GroundKey {
    terrain: usize,
    roadbed: (usize, u64),
    inputs: u64,
    index: (u64, u64),
}

/// What the footprint hue reads of a view, owned (`ROAD-123` round HF2): the terrain, the
/// roadbed, the site patches and the graded query index of one publication, shared in `O(1)`
/// without allocation (two `Arc`s and two persistent maps), so the hue's build reads that
/// snapshot on another thread and never a live borrow.
pub(crate) struct ViewGround {
    terrain: Arc<TerrainSystem>,
    roadbed: Arc<RoadbedSystem>,
    terrain_inputs: RoadTerrainInputs,
    query_index: TerrainQueryIndex,
}

impl ViewGround {
    /// `view`'s parts. `O(1)`.
    pub(crate) fn of(view: &RoadToolQuerySnapshot) -> Self {
        Self {
            terrain: Arc::clone(&view.terrain),
            roadbed: Arc::clone(&view.roadbed),
            terrain_inputs: view.terrain_inputs.clone(),
            query_index: view.terrain_query_index.clone(),
        }
    }

    /// What the graded surface of this view reads, as a key equal for two views only while
    /// their ground is the same (the road tool's footprint hue keeps its reads under it,
    /// `ROAD-123` round HF3): the terrain and roadbed (identity and generation), the site
    /// patches' revision and the query index's version, which every road, site or base edit a
    /// publication brings advances. `O(1)`.
    pub(crate) fn key(&self) -> GroundKey {
        GroundKey {
            terrain: Arc::as_ptr(&self.terrain) as usize,
            roadbed: (Arc::as_ptr(&self.roadbed) as usize, self.roadbed.generation()),
            inputs: self.terrain_inputs.revision,
            index: self.query_index.version(),
        }
    }

    /// The segmentation's ground (`DraftGround`) and the graded surface, to `query`.
    pub(crate) fn with_ground<T>(
        &self,
        query: impl FnOnce(&DraftGround<'_>, &GradedSurface<'_>, &mut QueryScratch) -> T,
    ) -> T {
        let ground = DraftGround::new(&self.terrain, &self.roadbed);
        graded_surface_of(
            (&self.terrain, &self.roadbed),
            &self.terrain_inputs,
            &self.query_index,
            |surface, scratch| query(&ground, surface, scratch),
        )
    }
}

/// Immutable road-tool inputs from one published simulation generation.
#[derive(Clone)]
pub(crate) struct RoadToolQuerySnapshot {
    /// Persistent curb frames from the same publication as the graph.
    pub(crate) zoning_grid: crate::simulation::zoning::cells::RoadGridSnap,
    pub(crate) terrain: Arc<TerrainSystem>,
    pub(crate) region_graph: Arc<RegionGraph>,
    pub(crate) roadbed: Arc<RoadbedSystem>,
    /// Immutable authored-water state used by road placement validation.
    pub(crate) water: Arc<WaterSystem>,
    /// Every published road render chunk of `roadbed`'s generation, as Godot shows them once it
    /// installed `road_mesh_surface_generation`: a preview's overlays replace runs of these
    /// (`ROAD-68-H` round 3); shared in `O(1)`.
    pub(crate) road_mesh_chunks: RoadChunkMap,
    /// The roadbed generation `road_mesh_chunks` were published at; the preview builds its
    /// overlays only on chunks of its own roadbed generation.
    pub(crate) road_mesh_generation: Option<u64>,
    /// The road mesh generation Godot records once it installed `road_mesh_chunks`; a preview's
    /// hidden runs index the chunks of exactly this generation.
    pub(crate) road_mesh_surface_generation: u64,
    /// What the road-touched graded terrain reads besides the heightmap, per render patch;
    /// shared in `O(1)` (`ROAD-68-E`).
    pub(crate) terrain_inputs: RoadTerrainInputs,
    /// A persistent copy of the zoning cell store, shared in `O(1)` and brought up to date at
    /// each publication from the live store's write journal (open question 32): the preview
    /// tests its pieces against its reserved cells as the commit does (open question 25).
    pub(crate) cells:
        crate::simulation::zoning::cells::CellStore<crate::simulation::zoning::cells::SharedMaps>,
    pub(crate) surface_generation: u64,
    /// The simulation's graded query index as of this publication, shared in `O(1)`
    /// (`ROAD-112` round HU3): the view's graded queries read it as the simulation's do, with
    /// bitwise the index-free answers, at a road tool pose's cost rather than a city gather's.
    pub(crate) terrain_query_index: TerrainQueryIndex,
}

impl RoadToolQuerySnapshot {
    /// Runs a query against the preview snapshot's canonical graded surface, reusing one
    /// scratch buffer per road-tool thread: the captured roadbed and site patches through the
    /// publication's shared query index.
    pub(crate) fn with_graded_surface<T>(
        &self,
        query: impl FnOnce(&GradedSurface<'_>, &mut QueryScratch) -> T,
    ) -> T {
        graded_surface_of(
            (&self.terrain, &self.roadbed),
            &self.terrain_inputs,
            &self.terrain_query_index,
            query,
        )
    }

    /// Prepares and validates one stroke against this snapshot: the profile, endpoint and water
    /// checks of the hover path. Returns the prepared input (its points and class: the stroke's
    /// cost) and the validation. O(stroke points + endpoint snap lookups).
    pub(crate) fn validate(
        &self,
        request: &RoadPreviewRequest,
    ) -> (PreparedRoadInput, RoadPreviewValidation) {
        let fwd_lanes = request.fwd_lanes.clamp(0, i32::from(u8::MAX)) as u8;
        let bkw_lanes = request.bkw_lanes.clamp(0, i32::from(u8::MAX)) as u8;
        let mut prepared = prepare_road_input_for_tool(
            &request.points,
            &self.terrain,
            &self.region_graph,
            &self.roadbed,
            request.snap_to_existing_roads,
            request.profile,
            fwd_lanes == 0 && bkw_lanes == 0,
        );
        prepared.median = request.median;
        prepared.parking = request.parking;
        prepared.attributes = request.attributes;
        let validation = validate_road_candidate_fast(
            &prepared,
            (fwd_lanes, bkw_lanes),
            &self.terrain,
            &self.region_graph,
        );
        let mut validation = validate_road_candidate_against_water(
            &prepared,
            fwd_lanes,
            bkw_lanes,
            &self.water,
            validation,
        );
        if request.surface_generation != self.surface_generation {
            validation = validation.with_invalid_reason("stale_surface_generation");
        }
        (prepared, validation)
    }
}

/// Captures the road-tool query snapshot once the roadbed matches the graph.
pub(crate) fn road_tool_snapshot_from_core(core: &SimCore) -> Option<RoadToolQuerySnapshot> {
    let roadbed = &core.transit_network.roadbed;
    if !roadbed.is_current() {
        return None;
    }
    Some(RoadToolQuerySnapshot {
        zoning_grid: core
            .zoning
            .cells
            .road_grid_snap(f64::from(core.config.zone_cell_m)),
        terrain: Arc::new(core.heightmap.clone()),
        region_graph: Arc::new(core.region_graph.clone()),
        roadbed: Arc::new(core.transit_network.roadbed.clone()),
        water: Arc::new(core.watermap.clone()),
        road_mesh_chunks: core.cached_road_mesh_chunks.clone(),
        road_mesh_generation: core.road_mesh_lane_generation,
        road_mesh_surface_generation: core.cached_road_mesh_generation,
        terrain_inputs: core.road_terrain_inputs.current(),
        cells: crate::simulation::zoning::cells::CellStore::copy_of(&core.zoning.cells),
        surface_generation: core.road_tool_surface_generation,
        terrain_query_index: core.terrain_query_index.clone(),
    })
}

/// The generations a preview's plan and pieces depend on (`ROAD-68-E`): the road-tool surface,
/// the published roadbed and the source and visual terrain. A commit installs a preview's pieces
/// only when the live core shows the same fingerprint; otherwise it recompiles locally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RoadPreviewFingerprint {
    pub(crate) surface_generation: u64,
    pub(crate) roadbed_generation: u64,
    pub(crate) terrain_source_generation: u64,
}

impl RoadPreviewFingerprint {
    /// The fingerprint of one generation's inputs; the one definition preview and commit share.
    pub(crate) fn of(
        surface_generation: u64,
        roadbed: &RoadbedSystem,
        terrain: &TerrainSystem,
    ) -> Self {
        Self {
            surface_generation,
            roadbed_generation: roadbed.generation(),
            terrain_source_generation: terrain.source_generation(),
        }
    }

    /// The live core's fingerprint.
    pub(crate) fn live(core: &SimCore) -> Self {
        Self::of(
            core.road_tool_surface_generation,
            &core.transit_network.roadbed,
            &core.heightmap,
        )
    }
}

/// Wall-clock milliseconds of one preview's stages, against `docs/roads.md` "Stage budgets".
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RoadPreviewTimes {
    /// Preparation, validation and the topology and profile solve.
    pub(crate) plan_ms: f64,
    /// Layout and pieces of the dirty closure, with the replica's apply and restore.
    pub(crate) roadbed_ms: f64,
    /// The changed render chunks: the pieces emitted and spliced into the published chunks.
    pub(crate) payload_ms: f64,
    /// The graded tiles of the pose's frame (`TERRAIN-14`): the pose's inputs taken, its set
    /// started or queued on the background pool and a landed set taken.
    pub(crate) graded_ms: f64,
}

/// The pieces a preview compiled for its dirty closure.
pub(crate) struct RoadPreviewPieces {
    /// What the commit installs.
    pub(crate) delta: RoadbedDelta,
    /// The context's roadbed with the delta installed: what the preview shows.
    pub(crate) roadbed: RoadbedSystem,
    /// Render chunks the delta changed, in ascending order.
    pub(crate) changed_chunks: Vec<SurfaceChunkKey>,
    /// The newest landed graded set as of the pose's frame (`TERRAIN-14`): the commit adopts
    /// the tiles whose inputs equal its own.
    pub(crate) graded: GradedPose,
    /// The changed chunks below the chunk (`ROAD-68-H` round 3): each one's overlay of rebuilt
    /// pieces and the published runs it replaces, which compose the chunk the commit publishes
    /// from these pieces (its lights and signs aside); a changed chunk missing here changes
    /// nothing Godot shows. `None` if the view's chunks are not of its roadbed's generation or
    /// a published run has no owner.
    pub(crate) chunks: Option<BTreeMap<SurfaceChunkKey, PreviewChunk>>,
    /// `chunks`' overlays encoded for the server in the payload stage (`ROAD-112` round R2-4a):
    /// what the road tool's draw module shows. `Some` exactly when `chunks` is.
    pub(crate) overlay: Option<Arc<PreviewOverlay>>,
    /// The land the delta's pieces take (`ZONE-09`), by the commit's own rules against the
    /// view's cells and the road tool's land: a plotted reservation refuses the stroke, else the
    /// lots it removes and the buildings (by handle) it demolishes.
    pub(crate) take: RoadLandTake<u64>,
}

/// One synchronous road preview: the plan the click submits, the pieces the commit installs and
/// the fingerprint that decides whether it may (`ROAD-68-E`).
pub(crate) struct RoadPreview {
    /// Pocket configuration used to compile this pose.
    pub(crate) pockets: RoadTypePockets,
    pub(crate) plan: RoadEditPlan,
    /// The plan's validation with the water check.
    pub(crate) validation: RoadPreviewValidation,
    pub(crate) fingerprint: RoadPreviewFingerprint,
    /// `None` when the stroke is invalid or its plan incomplete.
    pub(crate) pieces: Option<RoadPreviewPieces>,
    /// What the preview draws of a join (`ROAD-118` round JS5b): a valid stroke's junction
    /// outline, or a `roads_overlap` refusal's overlapped stretch; empty otherwise.
    pub(crate) marks: JoinMarks,
    pub(crate) times: RoadPreviewTimes,
}

impl RoadPreview {
    /// True when this preview was made for exactly this stroke, its `profile` included.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn is_for(
        &self,
        points: &[Vector3],
        fwd_lanes: i32,
        bkw_lanes: i32,
        snap_to_existing_roads: bool,
        profile: RoadProfile,
        (median, parking, attributes): (Option<RoadMedian>, RoadParking, RoadAttributes),
    ) -> bool {
        let request = self.plan.request();
        request.points == points
            && request.fwd_lanes == fwd_lanes
            && request.bkw_lanes == bkw_lanes
            && request.snap_to_existing_roads == snap_to_existing_roads
            && self.plan.profile() == profile
            && request.median == median
            && request.parking == parking
            && request.attributes == attributes
    }
}

impl RoadPreviewContext {
    /// [`Self::preview_road_with_hue`] without a hue (tests).
    #[cfg(test)]
    pub(crate) fn preview_road(&mut self, request: RoadPreviewRequest) -> RoadPreview {
        self.preview_road_with_hue(request, RoadTypePockets::default(), None)
    }

    /// `preview_road(context, stroke)`: plans the stroke on the context, applies the plan to the
    /// replica, compiles the dirty closure into an `O(1)` copy of the published roadbed, stages
    /// the frame's share of its graded tiles and restores the replica. The plan, marks and
    /// compile are the commit's own functions, so a commit with a current fingerprint installs
    /// these pieces bitwise. No core lock; cost
    /// `O(stroke + local excerpt + closure pieces)`, independent of the city.
    ///
    /// With `pockets` (the drawn road type's), each new approach of the stroke into a junction
    /// also takes those pockets right after the stroke's compile, as the commit applies them
    /// (`compile_pose_pockets`); the default asks for none and leaves the pose untouched.
    ///
    /// With `hue` (the hue and the road's half width), also launches the stroke's footprint hue
    /// of this preview on the context's view off the calling thread (`ROAD-123` round HF2,
    /// [`OffFrameHue`]): a pose that compiles pieces right after its compile, before its land
    /// take, graded stage and payload; any other pose (refused, or no complete topology: the
    /// prepared strip only) after its plan. The hue shows in the preview's final state (valid,
    /// or refused: a single stroke's preview is never pending) once joined. The preview itself
    /// is unchanged.
    pub(crate) fn preview_road_with_hue(
        &mut self,
        request: RoadPreviewRequest,
        pockets: RoadTypePockets,
        mut hue: Option<(&mut OffFrameHue, f32)>,
    ) -> RoadPreview {
        let plan_start = Instant::now();
        let fingerprint = RoadPreviewFingerprint::of(
            self.view.surface_generation,
            &self.view.roadbed,
            &self.view.terrain,
        );
        let plan = RoadEditPlan::compile_from(
            &self.view.terrain,
            &self.replica,
            &self.view.roadbed,
            &*self.land,
            request,
        );
        let validation = {
            let request = plan.request();
            validate_road_candidate_against_water(
                plan.prepared(),
                request.fwd_lanes.clamp(0, i32::from(u8::MAX)) as u8,
                request.bkw_lanes.clamp(0, i32::from(u8::MAX)) as u8,
                &self.view.water,
                plan.validation().clone(),
            )
        };
        let plan_ms = plan_start.elapsed().as_secs_f64() * 1000.0;
        let mut times = RoadPreviewTimes {
            plan_ms,
            ..Default::default()
        };
        let mut launched = false;
        let mut marks = JoinMarks::default();
        let pieces = validation
            .is_valid
            .then(|| {
                let hue = hue.as_mut().map(|(hue, half_width_m)| (&mut **hue, *half_width_m));
                self.compile_plan_pieces(&plan, pockets, &mut times, hue, &mut launched, &mut marks)
            })
            .flatten();
        let plotted = pieces.as_ref().and_then(|pieces| pieces.take.plotted);
        if pieces.is_none() || plotted.is_some() {
            // A pose that draws no road (no pieces, or invalid) supersedes the last pose's
            // unstaged graded tiles and shows no preview terrain (T60 (2)).
            self.graded.supersede();
        }
        // The commit would refuse plotted land; the preview shows it before the click.
        let validation = match plotted {
            Some(plotted) => validation.with_invalid_reason(plotted.reason()),
            None => validation,
        };
        if let Some((hue, half_width_m)) = hue {
            if !launched {
                hue.launch(&plan, None, &self.view, half_width_m);
            }
            hue.set_verdict(HueState::of_preview(validation.is_valid, false));
        }
        if !validation.is_valid {
            marks.clear();
            self.overlap_marks(&plan, &validation, &mut marks);
        }
        RoadPreview {
            pockets,
            plan,
            validation,
            fingerprint,
            pieces,
            marks,
            times,
        }
    }

    /// One frame without a new pose (`TERRAIN-14`): lands the graded set in flight if its job
    /// finished and returns the tiles shown after it; the latest preview then offers them to its
    /// commit, unless a commit already holds it. `None` (no allocation) when no set landed. No
    /// core lock; `O(1)` plus the landed set's hand-over.
    pub(crate) fn catch_up_graded(&mut self) -> Option<GradedPose> {
        let pose = self.graded.catch_up()?;
        if let Some(pieces) = self
            .last_preview
            .as_mut()
            .and_then(Arc::get_mut)
            .and_then(|preview| preview.pieces.as_mut())
        {
            pieces.graded = pose.clone();
        }
        Some(pose)
    }

    /// The pieces `plan` installs and those they replace on the view, compiled on the replica
    /// as a preview compiles them, handed to `check`; `None` without a complete topology. The
    /// one-shot stroke checks judge plotted land on them (`ZONE-09` decision D8). No graded or
    /// render work; `O(stroke + local excerpt + closure pieces)`.
    pub(crate) fn with_plan_pieces<T>(
        &mut self,
        plan: &RoadEditPlan,
        check: impl FnOnce(StrokePieces<'_>) -> T,
    ) -> Option<T> {
        let compiled = self.compile_on_replica(plan, RoadTypePockets::default())?;
        let before: Vec<_> = compiled.restore.replaced_pieces().collect();
        let installed: Vec<_> = compiled
            .roadbed
            .installed_pieces(&compiled.restore)
            .collect();
        let result = check((&installed, &before));
        self.replica.restore_undo_delta_local(&compiled.checkpoint);
        Some(result)
    }

    // A `roads_overlap` refusal's overlapped stretch (`ROAD-118` rounds JS5b, JS5d) into `marks`:
    // the refused end's or side's road on the replica (the graph the plan read), against the
    // drawn stroke at its roadbed half width. Nothing for any other verdict. `O(road points x window points)`.
    fn overlap_marks(
        &self,
        plan: &RoadEditPlan,
        validation: &RoadPreviewValidation,
        marks: &mut JoinMarks,
    ) {
        if validation.overlap_end.is_none() && validation.overlap_side.is_none() {
            return;
        }
        let prepared = plan.prepared();
        let request = plan.request();
        let half_width_m = preview_candidate_roadbed_half_width_m(
            &prepared.points,
            prepared.class,
            request.fwd_lanes.clamp(0, i32::from(u8::MAX)) as u8,
            request.bkw_lanes.clamp(0, i32::from(u8::MAX)) as u8,
            prepared.median,
            prepared.parking,
            prepared.attributes,
        );
        if let Some(side) = validation.overlap_side {
            let [first, last] = side.points;
            let window = &prepared.points[first..=last];
            marks.overlap_beside(&self.replica, side.road, window, half_width_m);
        } else if let Some(end) = validation.overlap_end
            && let Some((road, _)) = validation.endpoint_edges[end]
        {
            marks.overlap(&self.replica, road, &prepared.points, end, half_width_m);
        }
    }

    // Applies the plan's topology to the replica and compiles what it dirtied into an `O(1)`
    // copy of the view's roadbed with the delta installed. The caller restores the replica from
    // the returned checkpoint, the one the commit's undo record captures.
    fn compile_on_replica(
        &mut self,
        plan: &RoadEditPlan,
        pockets: RoadTypePockets,
    ) -> Option<CompiledPose> {
        let topology = plan.topology_for(&self.replica)?;
        let (edges, nodes) = topology.source_topology_ids();
        let checkpoint = self.replica.capture_undo_for_local_topology(edges, nodes);
        let Some(applied) = topology.apply_to_graph(&mut self.replica) else {
            self.replica.restore_undo_delta_local(&checkpoint);
            return None;
        };
        let mut roadbed = self.view.roadbed.snapshot();
        applied.mark_pieces(&mut roadbed);
        let delta = roadbed.compile_delta_with(&self.replica, &mut self.roadbed_scratch);
        let (changed_chunks, restore) = roadbed.install(&delta);
        let pose = CompiledPose {
            stroke_ends: applied.stroke_ends,
            passes: applied.passes,
            checkpoint,
            delta,
            roadbed,
            changed_chunks,
            restore,
        };
        Some(self.compile_pose_pockets(pose, &applied.stroke_edges, pockets))
    }

    // Each accepted pocket is the next one's roadbed, exactly as on commit. Only plotted
    // reservations refuse an edit, and a road never removes those; the immutable land view
    // therefore gives the same refusals without simulating zoning inheritance during hover.
    fn compile_pose_pockets(
        &mut self,
        mut pose: CompiledPose,
        edges: &[usize],
        pockets: RoadTypePockets,
    ) -> CompiledPose {
        use super::road_edit_site::RoadEditSite;
        use crate::simulation::network::graph::RegionGraphUndoDelta;
        use crate::simulation::network::pockets::StrokePocketTargets;
        let mut targets = StrokePocketTargets::new(&self.replica, edges, pockets);
        let mut checkpoints = Vec::new();
        while let Some((original, _, request)) = targets.next(&self.replica) {
            let before = self.replica.edge_count();
            let mut site = RoadEditSite::staged(
                &mut self.replica,
                &pose.roadbed,
                &self.view.terrain,
                &self.view.water,
                ViewLand {
                    land: &self.land,
                    cells: &self.view.cells,
                },
            );
            let Ok(tried) = site.try_pocket_edit(request) else {
                continue;
            };
            let (applied, changed) = site.apply_pocket_plan(&tried.plan, &tried.nodes);
            let affected: std::collections::HashSet<_> = tried
                .edges
                .into_iter()
                .chain(changed)
                .chain(applied.edges())
                .collect();
            let nodes: std::collections::HashSet<_> =
                tried.nodes.into_iter().chain(applied.transition).collect();
            checkpoints.push(tried.checkpoint);
            targets.record(original, before..self.replica.edge_count());
            for edge in affected {
                pose.roadbed.mark_edge_dirty(edge);
            }
            for node in nodes {
                pose.roadbed.mark_node_dirty(node);
            }
            let delta = pose
                .roadbed
                .compile_delta_with(&self.replica, &mut self.roadbed_scratch);
            pose.roadbed.install(&delta);
        }
        if checkpoints.is_empty() {
            return pose;
        }
        let checkpoint = RegionGraphUndoDelta::combine(pose.checkpoint, checkpoints);
        let (edges, nodes) =
            checkpoint.affected_topology_ids(self.replica.node_count(), self.replica.edge_count());
        // Publish one delta relative to the live view, so overlay eviction and graded owners
        // include all accepted pockets, and restoring the replica covers the complete edit.
        let mut roadbed = self.view.roadbed.snapshot();
        for edge in edges {
            roadbed.mark_edge_dirty(edge);
        }
        for node in nodes {
            roadbed.mark_node_dirty(node);
        }
        let delta = roadbed.compile_delta_with(&self.replica, &mut self.roadbed_scratch);
        let (changed_chunks, restore) = roadbed.install(&delta);
        CompiledPose {
            checkpoint,
            delta,
            roadbed,
            changed_chunks,
            restore,
            stroke_ends: pose.stroke_ends,
            passes: pose.passes,
        }
    }

    // Applies the plan's topology to the replica, compiles what it dirtied, emits the changed
    // chunks on the edited replica and restores it from the same local checkpoint the commit's
    // undo record captures. With `hue`, the stroke's hue is launched from the delta right after
    // the compile (`ROAD-123` round HF2), so its build runs beside the land take, the graded
    // stage, the payload and the frame's work after them; `launched` records it.
    fn compile_plan_pieces(
        &mut self,
        plan: &RoadEditPlan,
        pockets: RoadTypePockets,
        times: &mut RoadPreviewTimes,
        hue: Option<(&mut OffFrameHue, f32)>,
        launched: &mut bool,
        marks: &mut JoinMarks,
    ) -> Option<RoadPreviewPieces> {
        let roadbed_start = Instant::now();
        let CompiledPose {
            checkpoint,
            delta,
            mut roadbed,
            changed_chunks,
            restore,
            stroke_ends,
            passes,
        } = self.compile_on_replica(plan, pockets)?;
        if let Some((hue, half_width_m)) = hue {
            hue.launch(plan, Some(&delta), &self.view, half_width_m);
            *launched = true;
        }
        let compile_ms = roadbed_start.elapsed().as_secs_f64() * 1000.0;
        let stages = PoseStages {
            view: &self.view,
            replica: &self.replica,
            land: &self.land,
            delta: &delta,
            changed_chunks: &changed_chunks,
            restore: &restore,
        };
        let ((take, graded, chunks, overlay), stage_times) =
            stages.run(&mut self.graded, &mut roadbed);
        times.roadbed_ms = compile_ms + stage_times.roadbed_ms;
        times.graded_ms = stage_times.graded_ms;
        // The junction outline (`ROAD-118` rounds JS5b, JS5d) on the edited replica and the
        // installed pieces: `O(outline vertices)`.
        let marks_start = Instant::now();
        marks.outline(&self.replica, &roadbed, stroke_ends, &passes);
        times.payload_ms = stage_times.payload_ms + marks_start.elapsed().as_secs_f64() * 1000.0;
        let restore_start = Instant::now();
        self.replica.restore_undo_delta_local(&checkpoint);
        times.roadbed_ms += restore_start.elapsed().as_secs_f64() * 1000.0;
        Some(RoadPreviewPieces {
            delta,
            roadbed,
            changed_chunks,
            graded,
            chunks,
            overlay,
            take,
        })
    }
}

// What a pose's stages after its compile read: the context's view, replica and land, and the
// compiled pose.
struct PoseStages<'a> {
    view: &'a RoadToolQuerySnapshot,
    replica: &'a RegionGraph,
    land: &'a Arc<super::road_tool_land::RoadToolLand>,
    delta: &'a RoadbedDelta,
    changed_chunks: &'a [SurfaceChunkKey],
    restore: &'a RoadbedRestore,
}

// A pose's land take, staged graded tiles and changed chunks' overlays, with the overlays
// encoded for the server.
type StagedPose = (
    RoadLandTake<u64>,
    GradedPose,
    Option<BTreeMap<SurfaceChunkKey, PreviewChunk>>,
    Option<Arc<PreviewOverlay>>,
);

impl PoseStages<'_> {
    // The commit's land take on the installed and replaced pieces, the pose's graded tiles on
    // `graded` and the changed chunks' overlays emitted on the edited replica, with their
    // times (`roadbed_ms` the take's).
    fn run(&self, graded: &mut GradedPreview, roadbed: &mut RoadbedSystem) -> (StagedPose, RoadPreviewTimes) {
        let mut times = RoadPreviewTimes::default();
        let (view, delta) = (self.view, self.delta);
        let take_start = Instant::now();
        // The commit's land take on the same installed and replaced pieces.
        let before: Vec<_> = self.restore.replaced_pieces().collect();
        let installed: Vec<_> = roadbed.installed_pieces(self.restore).collect();
        let take = ViewLand {
            land: self.land,
            cells: &view.cells,
        }
        .take(&installed, &before);
        times.roadbed_ms = take_start.elapsed().as_secs_f64() * 1000.0;
        let terrain_changes = roadbed.take_terrain_changes();
        let graded_start = Instant::now();
        let graded = graded.stage_pose(
            &view.terrain,
            &view.roadbed,
            roadbed,
            &view.terrain_inputs,
            terrain_changes,
        );
        times.graded_ms = graded_start.elapsed().as_secs_f64() * 1000.0;
        let payload_start = Instant::now();
        let target_chunks: BTreeSet<_> = self.changed_chunks.iter().copied().collect();
        let built_after = view.roadbed.generation();
        let chunks = (view.road_mesh_generation == Some(built_after))
            .then(|| {
                let sites = super::graded_stage::PreviewSites::new(
                    &view.terrain,
                    &view.terrain_inputs,
                );
                // Every owner the delta covers, with whether it built a piece: a failed node's
                // published piece goes too.
                let closure: Vec<_> = delta
                    .pieces()
                    .map(|(id, mesh)| (id, mesh.is_some()))
                    .chain(
                        delta
                            .failed_nodes()
                            .map(|(node, _)| (crate::simulation::network::roadbed::PieceId::Node(node), false)),
                    )
                    .collect();
                RoadRenderer.generate_preview_overlay(
                    self.replica,
                    &view.terrain,
                    &sites,
                    roadbed,
                    &target_chunks,
                    &closure,
                    built_after,
                    &view.road_mesh_chunks,
                )
            })
            .flatten();
        // The overlays in the server's layout (round R2-4a), so the frame only hands buffers over.
        let overlay = chunks.as_ref().map(|chunks| {
            Arc::new(PreviewOverlay::encode(
                chunks,
                view.road_mesh_surface_generation,
                view.roadbed.chunk_span_m(),
                view.roadbed.chunk_origin_m(),
            ))
        });
        times.payload_ms = payload_start.elapsed().as_secs_f64() * 1000.0;
        ((take, graded, chunks, overlay), times)
    }
}

// One pose compiled on the replica: the replica's checkpoint, the delta, the view's roadbed
// with it installed, the changed chunks and the install's restore.
struct CompiledPose {
    checkpoint: crate::simulation::network::graph::RegionGraphUndoDelta,
    delta: RoadbedDelta,
    roadbed: RoadbedSystem,
    changed_chunks: Vec<SurfaceChunkKey>,
    restore: RoadbedRestore,
    // The stroke's end nodes in the replica's ids (the junction outline, `ROAD-118` round JS5b),
    // and the nodes where passed road ends grew onto it (round JS5d).
    stroke_ends: [u32; 2],
    passes: Vec<u32>,
}

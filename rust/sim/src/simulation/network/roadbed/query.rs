// SPDX-License-Identifier: GPL-3.0-or-later

//! Visible-surface height, band, ray, overlap and lane queries over published pieces.
//!
//! Every query maps XZ to pieces through the fixed query-cell index and then to the triangles
//! that render through the piece's grid: `O(1)` cell lookup plus the triangles of one grid cell
//! for a point, and the cells a ray or rectangle crosses otherwise. Nothing allocates except
//! [`RoadbedSystem::pieces_in_bounds`], which returns a sorted list.

use super::geometry::{
    ray_xz_interval_for_bounds, road_ray_triangle_intersection_t, triangle_height_at_xz,
    walk_ray_cells,
};
use super::index::{IndexedPiece, QUERY_CELL_M, query_cell_at};
use super::mesh::{PieceMesh, abutment_bottom_height};
use super::{BandKind, RoadVec2, RoadVec3, RoadbedSystem, shoulder_share};
use godot::prelude::Vector3;

// Ray-in-extent tolerance, matching the piece grids' padding.
const BOUNDS_EPSILON_M: f64 = 0.001;

/// Identity of one roadbed piece.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum PieceId {
    /// The span piece of an edge.
    Span(usize),
    /// The junction, bend or terminal piece of a node.
    Node(u32),
}

/// One wall-run segment ([`RoadbedSystem::wall_seams_in_bounds`], `TERRAIN-07-C`), with the
/// abutment face's bottom edge below its ends where its run crosses a bridge's mouth
/// (`TERRAIN-07-D`, the abutment band).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallSegment {
    /// The segment's two points, the grounded road on its left.
    pub points: [RoadVec3; 2],
    /// The height of the abutment face's bottom edge below each point (the skirt depth below
    /// the row's corners, straight between them); `None` where the structure is a tunnel.
    pub abutment_bottom: Option<[f64; 2]>,
}

/// Prepared owner-local surface lookup, reused for every point of one lane.
pub struct LaneSurfaceQuery<'a> {
    // The lane owner's span, or a junction lane's node piece.
    owner: Option<&'a PieceMesh>,
    carriageway_only: bool,
}

/// Reused direct references to grounded pieces meeting one local bounds query.
#[derive(Default)]
pub(crate) struct GroundedPieceScratch {
    indexed: Vec<IndexedPiece>,
    fallback: bool,
}

/// Reused direct references to every road piece meeting one small surface-support window.
#[derive(Default)]
pub struct LocalSurfaceQuery {
    indexed: Vec<IndexedPiece>,
}

impl LocalSurfaceQuery {
    /// Height of the highest visible road triangle at a point inside the prepared window.
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        self.surface_at(x, z).map(|(height, _)| height)
    }

    /// Height and upward face normal of the highest visible road triangle at a prepared point.
    pub fn height_and_normal_at(&self, x: f32, z: f32) -> Option<(f32, Vector3)> {
        self.surface_at(x, z).map(|(height, [a, b, c])| {
            let mut normal = (b - a).cross(c - a).normalize();
            if normal.y < 0.0 {
                normal = -normal;
            }
            (
                height,
                Vector3::new(normal.x as f32, normal.y as f32, normal.z as f32),
            )
        })
    }

    fn surface_at(&self, x: f32, z: f32) -> Option<(f32, [RoadVec3; 3])> {
        let point = RoadVec2::new(f64::from(x), f64::from(z));
        let mut best = None;
        for indexed in &self.indexed {
            if let Some((height, _, triangle)) = surface_at(&indexed.mesh, point, |_| true)
                && best.is_none_or(|(best_height, _)| height > best_height)
            {
                best = Some((height, triangle));
            }
        }
        best
    }
}

impl LaneSurfaceQuery<'_> {
    /// Visible height of the lane owner's surface at a world XZ point; carriageway-only for
    /// vehicle lanes. `None` off the owner's pieces.
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        let point = RoadVec2::new(f64::from(x), f64::from(z));
        let accepts = |kind| !self.carriageway_only || kind == BandKind::Carriageway;
        self.owner
            .and_then(|mesh| top_at(mesh, point, accepts))
            .map(|(height_m, _)| height_m)
    }
}

// Highest accepted top triangle of one piece at `point`, with its band kind.
fn top_at(
    mesh: &PieceMesh,
    point: RoadVec2,
    accept: impl Fn(BandKind) -> bool,
) -> Option<(f32, BandKind)> {
    surface_at(mesh, point, accept).map(|(height, kind, _)| (height, kind))
}

// Highest accepted top triangle of one piece at `point`, with its band kind and points.
fn surface_at(
    mesh: &PieceMesh,
    point: RoadVec2,
    accept: impl Fn(BandKind) -> bool,
) -> Option<(f32, BandKind, [RoadVec3; 3])> {
    let mut best: Option<(f32, BandKind, [RoadVec3; 3])> = None;
    for &item in mesh.grid().cell_items(point) {
        let triangle = item as usize;
        let Some(kind) = mesh.triangle_band(triangle).filter(|&kind| accept(kind)) else {
            continue;
        };
        let points = mesh.triangle_points(triangle);
        if let Some(height_m) = triangle_height_at_xz(&points, point)
            && best.is_none_or(|(best_m, _, _)| height_m > best_m)
        {
            best = Some((height_m, kind, points));
        }
    }
    best
}

// The top triangles of `mesh` with a corner at `corner`'s XZ, with their bands.
fn triangles_at(
    mesh: &PieceMesh,
    corner: RoadVec3,
) -> impl Iterator<Item = (BandKind, [RoadVec3; 3])> + '_ {
    mesh.grid()
        .cell_items(RoadVec2::new(corner.x, corner.z))
        .iter()
        .filter_map(move |&item| {
            let points = mesh.triangle_points(item as usize);
            let meets = points.iter().any(|p| p.x == corner.x && p.z == corner.z);
            Some((mesh.triangle_band(item as usize).filter(|_| meets)?, points))
        })
}

// The asphalt's height at a band corner that lies on its edge.
fn asphalt_at(mesh: &PieceMesh, corner: RoadVec3) -> Option<f64> {
    triangles_at(mesh, corner)
        .filter(|(kind, _)| *kind == BandKind::Carriageway)
        .flat_map(|(_, points)| points)
        .find(|p| p.x == corner.x && p.z == corner.z)
        .map(|p| p.y)
}

// How far under the shoulder triangle its slope is drawn at `point`: each corner on the asphalt's
// edge goes down by the drawn share of the step, the others stay.
fn shoulder_drop_at(mesh: &PieceMesh, triangle: &[RoadVec3; 3], point: RoadVec2) -> f32 {
    let drops = triangle.map(|corner| {
        let Some(asphalt_y) = asphalt_at(mesh, corner) else {
            return RoadVec3::new(corner.x, 0.0, corner.z);
        };
        let width_m = triangles_at(mesh, corner)
            .filter(|(kind, _)| *kind == BandKind::CurbOrShoulder)
            .flat_map(|(_, points)| points)
            .filter(|&p| asphalt_at(mesh, p).is_none())
            .map(|p| (p.x - corner.x).hypot(p.z - corner.z))
            .fold(f64::INFINITY, f64::min);
        let share = if width_m.is_finite() { shoulder_share(width_m) } else { 0.0 };
        RoadVec3::new(corner.x, (corner.y - asphalt_y).max(0.0) * share, corner.z)
    });
    triangle_height_at_xz(&drops, point).unwrap_or(0.0)
}

// A top triangle's face normal, turned upward.
fn upward_normal([a, b, c]: [RoadVec3; 3]) -> Vector3 {
    let mut normal = (b - a).cross(c - a).normalize();
    if normal.y < 0.0 {
        normal = -normal;
    }
    Vector3::new(normal.x as f32, normal.y as f32, normal.z as f32)
}

// Visits the segments of `chains` (a piece's outer chains or wall runs) whose XZ bounds touch
// `bounds_xz`, in chain order.
fn for_each_segment_in_bounds(
    mesh: &PieceMesh,
    chains: &[super::OuterChain],
    bounds_xz: [f64; 4],
    visit: &mut impl FnMut([RoadVec3; 2]),
) {
    for chain in chains {
        for pair in chain.vertices().windows(2) {
            let [a, b] = [pair[0], pair[1]].map(|v| mesh.positions()[v as usize]);
            let segment = [a.x.min(b.x), a.z.min(b.z), a.x.max(b.x), a.z.max(b.z)];
            if bounds_intersect(segment, bounds_xz) {
                visit([a, b]);
            }
        }
    }
}

// Height margin of a ray's walk around the pieces' vertex heights (`ray_height_interval`).
const RAY_HEIGHT_MARGIN_M: f64 = 0.01;

// The part of the ray interval `(entry_t, exit_t)` where the ray's height lies within
// `[low, high]` widened by `RAY_HEIGHT_MARGIN_M`; `None` when it never does. A level ray keeps
// the interval when it runs inside the band. `O(1)`.
fn ray_height_interval(
    origin_y: f64,
    direction_y: f64,
    [low, high]: [f64; 2],
    (entry_t, exit_t): (f64, f64),
) -> Option<(f64, f64)> {
    let (low, high) = (low - RAY_HEIGHT_MARGIN_M, high + RAY_HEIGHT_MARGIN_M);
    if direction_y.abs() <= f64::EPSILON {
        return (low..=high)
            .contains(&origin_y)
            .then_some((entry_t, exit_t));
    }
    let (t_low, t_high) = (
        (low - origin_y) / direction_y,
        (high - origin_y) / direction_y,
    );
    let entry = entry_t.max(t_low.min(t_high));
    let exit = exit_t.min(t_low.max(t_high));
    (exit >= entry && exit >= 0.0).then_some((entry, exit))
}

fn bounds_intersect(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

fn triangle_near_disc(triangle: [RoadVec3; 3], point: RoadVec2, radius: f64) -> bool {
    if triangle_height_at_xz(&triangle, point).is_some() {
        return true;
    }
    let points = triangle.map(|p| RoadVec2::new(p.x, p.z));
    (0..3).any(|i| {
        let a = points[i];
        let ab = points[(i + 1) % 3] - a;
        let t = if ab.length_squared() > 0.0 {
            ((point - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        point.distance_squared(a + ab * t) <= radius * radius
    })
}

impl RoadbedSystem {
    /// Prepares the road pieces on or above the ground meeting a bounded support window in
    /// canonical piece order: a buried piece's top lies under the terrain (`ROAD-61`). Storage is
    /// reused, so a warm query allocates nothing.
    pub fn prepare_local_surface_query(
        &self,
        bounds: [f64; 4],
        query: &mut LocalSurfaceQuery,
    ) {
        query.indexed.clear();
        let first = query_cell_at(bounds[0], bounds[1]);
        let last = query_cell_at(bounds[2], bounds[3]);
        for x in first.0..=last.0 {
            for z in first.1..=last.1 {
                for indexed in self.index.cell((x, z)) {
                    if indexed.buried || !bounds_intersect(indexed.mesh.bounds_xz(), bounds) {
                        continue;
                    }
                    match query
                        .indexed
                        .binary_search_by_key(&indexed.id, |piece| piece.id)
                    {
                        Ok(_) => {}
                        Err(at) => query.indexed.insert(at, indexed.clone()),
                    }
                }
            }
        }
    }

    // Lists grounded indexed pieces in ascending piece order without reading the owner map.
    // Large region queries fall back to the owner map rather than walking more cells than pieces.
    fn gather_grounded_indexed(&self, bounds: [f64; 4], scratch: &mut GroundedPieceScratch) {
        scratch.indexed.clear();
        scratch.fallback = false;
        let Some(extent) = self.index.extent_xz() else {
            return;
        };
        let clipped = [
            bounds[0].max(extent[0]),
            bounds[1].max(extent[1]),
            bounds[2].min(extent[2]),
            bounds[3].min(extent[3]),
        ];
        if clipped[0] > clipped[2] || clipped[1] > clipped[3] {
            return;
        }
        let first = query_cell_at(clipped[0], clipped[1]);
        let last = query_cell_at(clipped[2], clipped[3]);
        let cells = (i64::from(last.0) - i64::from(first.0) + 1)
            * (i64::from(last.1) - i64::from(first.1) + 1);
        if cells as u64 > self.pieces.len() as u64 {
            scratch.fallback = true;
            return;
        }
        for x in first.0..=last.0 {
            for z in first.1..=last.1 {
                for indexed in self.index.cell((x, z)) {
                    if !indexed.grounded || !bounds_intersect(indexed.mesh.bounds_xz(), bounds) {
                        continue;
                    }
                    match scratch
                        .indexed
                        .binary_search_by_key(&indexed.id, |piece| piece.id)
                    {
                        Ok(_) => {}
                        Err(at) => scratch.indexed.insert(at, indexed.clone()),
                    }
                }
            }
        }
    }

    /// Height of the highest visible road triangle at a world XZ point.
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        self.top_at(x, z, |_| true).map(|(height_m, _)| height_m)
    }

    /// Height and upward face normal of the highest visible road triangle at a world XZ point.
    pub fn height_and_normal_at(&self, x: f32, z: f32) -> Option<(f32, Vector3)> {
        let point = RoadVec2::new(f64::from(x), f64::from(z));
        let mut best: Option<(f32, [RoadVec3; 3])> = None;
        for indexed in self.index.cell(query_cell_at(point.x, point.y)) {
            if let Some((height_m, _, triangle)) = surface_at(&indexed.mesh, point, |_| true)
                && best.is_none_or(|(best_m, _)| height_m > best_m)
            {
                best = Some((height_m, triangle));
            }
        }
        best.map(|(height_m, [a, b, c])| {
            let mut normal = (b - a).cross(c - a).normalize();
            if normal.y < 0.0 {
                normal = -normal;
            }
            (
                height_m,
                Vector3::new(normal.x as f32, normal.y as f32, normal.z as f32),
            )
        })
    }

    /// The highest top triangle's height at a world XZ point over the exposed pieces: every
    /// piece but the buried ones (a tunnel span, or a node piece where only tunnels meet), which
    /// lie under the ground (`ROAD-61`). Where no buried piece holds the point it equals
    /// [`Self::height_at`], bitwise. One walk of the point's query cell, as [`Self::height_at`];
    /// allocation-free.
    pub fn exposed_height_at(&self, x: f32, z: f32) -> Option<f32> {
        self.exposed_top_at(x, z).map(|(height_m, _, _)| height_m)
    }

    /// [`Self::exposed_height_at`] with the triangle's upward face normal, as
    /// [`Self::height_and_normal_at`] gives it.
    pub fn exposed_height_and_normal_at(&self, x: f32, z: f32) -> Option<(f32, Vector3)> {
        self.exposed_top_at(x, z)
            .map(|(height_m, triangle, _)| (height_m, upward_normal(triangle)))
    }

    /// The highest top triangle's height at a world XZ point over the grounded pieces (those a
    /// standard edge builds, `ROAD-99`): the road surface on the ground, under any bridge deck
    /// over it. One walk of the point's query cell; allocation-free.
    pub fn grounded_height_at(&self, x: f32, z: f32) -> Option<f32> {
        let point = RoadVec2::new(f64::from(x), f64::from(z));
        let mut best: Option<f32> = None;
        for indexed in self.index.cell(query_cell_at(point.x, point.y)) {
            if indexed.grounded
                && let Some((height_m, _, _)) = surface_at(&indexed.mesh, point, |_| true)
                && best.is_none_or(|best_m| height_m > best_m)
            {
                best = Some(height_m);
            }
        }
        best
    }

    /// The height at a world XZ point of the exposed piece whose top there stands nearest
    /// `near_m` (`ROAD-99`): the level a ray hit, where a bridge passes over a road, rather than
    /// the highest. Ties keep the first in piece order. One walk of the point's query cell;
    /// allocation-free.
    pub fn exposed_height_nearest_at(&self, x: f32, z: f32, near_m: f32) -> Option<f32> {
        self.nearest_height_at(x, z, near_m, false)
    }

    /// [`Self::exposed_height_nearest_at`] over every piece, a tunnel's among them: the level of
    /// something that stands on a structure, whichever one it is (`PARK-05`).
    pub fn height_nearest_at(&self, x: f32, z: f32, near_m: f32) -> Option<f32> {
        self.nearest_height_at(x, z, near_m, true)
    }

    fn nearest_height_at(&self, x: f32, z: f32, near_m: f32, buried: bool) -> Option<f32> {
        let point = RoadVec2::new(f64::from(x), f64::from(z));
        let mut best: Option<f32> = None;
        for indexed in self.index.cell(query_cell_at(point.x, point.y)) {
            if (buried || !indexed.buried)
                && let Some((height_m, _, _)) = surface_at(&indexed.mesh, point, |_| true)
                && best.is_none_or(|best_m| (height_m - near_m).abs() < (best_m - near_m).abs())
            {
                best = Some(height_m);
            }
        }
        best
    }

    /// The exposed piece whose top triangle at a world XZ point is highest: the piece
    /// [`Self::exposed_height_at`] reads its height from, `Some` exactly where that is. One walk
    /// of the point's query cell; allocation-free.
    pub fn exposed_piece_at(&self, x: f32, z: f32) -> Option<PieceId> {
        self.exposed_top_at(x, z).map(|(_, _, id)| id)
    }

    // The highest top triangle at the point over the exposed pieces, with its piece; ties keep
    // the first in piece order, as `top_at`.
    fn exposed_top_at(&self, x: f32, z: f32) -> Option<(f32, [RoadVec3; 3], PieceId)> {
        let point = RoadVec2::new(f64::from(x), f64::from(z));
        let mut best: Option<(f32, [RoadVec3; 3], PieceId)> = None;
        for indexed in self.index.cell(query_cell_at(point.x, point.y)) {
            if !indexed.buried
                && let Some((height_m, _, triangle)) = surface_at(&indexed.mesh, point, |_| true)
                && best.is_none_or(|(best_m, _, _)| height_m > best_m)
            {
                best = Some((height_m, triangle, indexed.id));
            }
        }
        best
    }

    /// Height of the highest visible carriageway triangle at a world XZ point.
    pub fn carriageway_height_at(&self, x: f32, z: f32) -> Option<f32> {
        self.top_at(x, z, |kind| kind == BandKind::Carriageway)
            .map(|(height_m, _)| height_m)
    }

    /// Visits each grounded piece with a carriageway triangle at a world XZ point, in piece
    /// order, with the height of its highest one there, for callers that must leave some pieces
    /// out (`ROAD-68` open question 16): the ground a stroke on the ground meets. A buried
    /// piece's carriageway lies in the hill under the ground (`ROAD-61` round R8h) and a
    /// bridge's stands above it (`ROAD-99`): a stroke over a tunnel or under a bridge meets
    /// neither. A piece is grounded where a standard edge builds it.
    pub fn for_each_grounded_carriageway_top_at(
        &self,
        x: f32,
        z: f32,
        mut visit: impl FnMut(PieceId, f32),
    ) {
        let point = RoadVec2::new(f64::from(x), f64::from(z));
        for indexed in self.index.cell(query_cell_at(point.x, point.y)) {
            if !indexed.grounded {
                continue;
            }
            if let Some((height_m, _)) =
                top_at(&indexed.mesh, point, |kind| kind == BandKind::Carriageway)
            {
                visit(indexed.id, height_m);
            }
        }
    }

    /// Band kind of piece `id`'s own top at a world XZ point, whatever else lies over it. `O(1)`,
    /// one cell of the piece's grid.
    pub fn piece_band_at(&self, id: PieceId, x: f64, z: f64) -> Option<BandKind> {
        top_at(self.pieces[&id].mesh(), RoadVec2::new(x, z), |_| true).map(|(_, kind)| kind)
    }

    /// Band kind of the highest visible road triangle at a world XZ point.
    #[cfg(any(test, feature = "test-support"))]
    pub fn band_at(&self, x: f32, z: f32) -> Option<BandKind> {
        self.top_at(x, z, |_| true).map(|(_, kind)| kind)
    }

    /// How far under `height_m`, the height of the road at a world XZ point, the ground is drawn
    /// there: a shoulder is a raised band here and is drawn as a slope from the asphalt up to the
    /// ground outside (`render/road/standard_surface/shoulder.rs`), so what drives or walks over
    /// its edge meets no kerb. 0 away from a shoulder. The point's query cell, and on a shoulder
    /// the grid cells of its triangle's corners; allocation-free.
    pub fn shoulder_drop_m(&self, x: f32, z: f32, height_m: f32) -> f32 {
        let point = RoadVec2::new(f64::from(x), f64::from(z));
        self.index
            .cell(query_cell_at(point.x, point.y))
            .iter()
            .find_map(|indexed| {
                let (at, _, triangle) = surface_at(&indexed.mesh, point, |kind| {
                    kind == BandKind::CurbOrShoulder
                })?;
                ((at - height_m).abs() < 0.001)
                    .then(|| shoulder_drop_at(&indexed.mesh, &triangle, point))
            })
            .unwrap_or(0.0)
    }

    // Highest accepted triangle over the pieces of the point's query cell; ties keep the first
    // in piece order, so the answer does not depend on publication history. A piece grid holds
    // only points within its padded top-triangle bounds, so pieces away from the point cost one
    // bounds test.
    fn top_at(&self, x: f32, z: f32, accept: impl Fn(BandKind) -> bool) -> Option<(f32, BandKind)> {
        let point = RoadVec2::new(f64::from(x), f64::from(z));
        let mut best: Option<(f32, BandKind)> = None;
        for indexed in self.index.cell(query_cell_at(point.x, point.y)) {
            if let Some(top) = top_at(&indexed.mesh, point, &accept)
                && best.is_none_or(|(best_m, _)| top.0 > best_m)
            {
                best = Some(top);
            }
        }
        best
    }

    /// Offset to the nearest exposed road band within reach, for bedrock cut profiles.
    /// Visits only the road index cells and triangles in the local window.
    pub fn cut_offset(&self, p: RoadVec2, reach: f64) -> Option<RoadVec2> {
        let bounds = [p.x - reach, p.y - reach, p.x + reach, p.y + reach];
        let mut best = reach * reach;
        let mut offset = None;
        self.any_top_triangle_of_pieces_in_bounds(bounds, true, |mesh, index| {
            if mesh.triangle_band(index).is_none() {
                return false;
            }
            let triangle = mesh.triangle_points(index);
            if triangle_height_at_xz(&triangle, p).is_some() {
                offset = Some(RoadVec2::ZERO);
                return true;
            }
            let v = triangle.map(|q| RoadVec2::new(q.x, q.z));
            for i in 0..3 {
                let a = v[i] - p;
                let edge = v[(i + 1) % 3] - v[i];
                let t = -a.dot(edge) / edge.length_squared().max(f64::EPSILON);
                let delta = a + edge * t.clamp(0.0, 1.0);
                if delta.length_squared() < best {
                    best = delta.length_squared();
                    offset = Some(delta);
                }
            }
            false
        });
        offset
    }

    /// True when a visible triangle of an accepted band kind lies within `radius_m` of `center`.
    pub fn any_band_near_disc(
        &self,
        center: RoadVec2,
        radius_m: f64,
        kinds: impl Fn(BandKind) -> bool,
    ) -> bool {
        self.band_near_disc(center, radius_m, false, kinds)
    }

    /// [`Self::any_band_near_disc`] over the pieces on or above the ground: a buried piece
    /// ([`Self::exposed_height_at`]) lies under the terrain (`ROAD-61`).
    pub fn any_exposed_band_near_disc(
        &self,
        center: RoadVec2,
        radius_m: f64,
        kinds: impl Fn(BandKind) -> bool,
    ) -> bool {
        self.band_near_disc(center, radius_m, true, kinds)
    }

    fn band_near_disc(
        &self,
        center: RoadVec2,
        radius_m: f64,
        exposed_only: bool,
        kinds: impl Fn(BandKind) -> bool,
    ) -> bool {
        let bounds = [
            center.x - radius_m,
            center.y - radius_m,
            center.x + radius_m,
            center.y + radius_m,
        ];
        self.any_top_triangle_of_pieces_in_bounds(bounds, exposed_only, |mesh, triangle| {
            mesh.triangle_band(triangle).is_some_and(|kind| {
                kinds(kind) && triangle_near_disc(mesh.triangle_points(triangle), center, radius_m)
            })
        })
    }

    /// First hit of a world-space ray against the visible road surface.
    pub fn raycast(&self, origin: Vector3, direction: Vector3) -> Option<Vector3> {
        self.raycast_piece(origin, direction).map(|(hit, _)| hit)
    }

    /// [`Self::raycast`] with the piece the ray hit (`ROAD-99` follow-up B1: the road tool's
    /// cursor snaps to a structure only where its ray hit it).
    pub fn raycast_piece(&self, origin: Vector3, direction: Vector3) -> Option<(Vector3, PieceId)> {
        if direction.length_squared() <= f32::EPSILON {
            return None;
        }
        let extent = self.index.extent_xz()?;
        let origin = RoadVec3::from_array(origin.to_array().map(f64::from));
        let direction = RoadVec3::from_array(direction.to_array().map(f64::from));
        let (entry_t, exit_t) = ray_xz_interval_for_bounds(
            origin,
            direction,
            extent[0] - BOUNDS_EPSILON_M,
            extent[1] - BOUNDS_EPSILON_M,
            extent[2] + BOUNDS_EPSILON_M,
            extent[3] + BOUNDS_EPSILON_M,
        )?;
        // Every hit lies on a triangle, so between the pieces' lowest and highest vertex: the
        // walk visits only the cells the ray crosses at those heights, `O(cells of that run)`
        // instead of every cell across the city's extent. The margin keeps a hit whose computed
        // height rounds outside the vertices' range inside the interval, so the hit is the same.
        let (entry_t, exit_t) = ray_height_interval(
            origin.y,
            direction.y,
            self.index.extent_y()?,
            (entry_t, exit_t),
        )?;
        let mut best: Option<(f64, RoadVec3, PieceId)> = None;
        // A vertical ray visits its one cell over an unbounded parameter.
        walk_ray_cells(
            RoadVec2::new(origin.x, origin.z),
            RoadVec2::new(direction.x, direction.z),
            (entry_t.max(0.0), exit_t),
            RoadVec2::ZERO,
            QUERY_CELL_M,
            |x, z, t0, t1| {
                self.raycast_cell((x as i32, z as i32), origin, direction, (t0, t1), &mut best);
                // A hit before the next cell cannot be beaten by any later cell.
                best.is_none_or(|(best_t, _, _)| best_t > t1)
            },
        );
        best.map(|(_, hit, piece)| {
            (
                Vector3::new(hit.x as f32, hit.y as f32, hit.z as f32),
                piece,
            )
        })
    }

    // Tests the triangles of the cell's pieces along the ray's `t` interval inside the cell.
    fn raycast_cell(
        &self,
        cell: (i32, i32),
        origin: RoadVec3,
        direction: RoadVec3,
        (t0, t1): (f64, f64),
        best: &mut Option<(f64, RoadVec3, PieceId)>,
    ) {
        for indexed in self.index.cell(cell) {
            indexed
                .mesh
                .grid()
                .items_along_ray(origin, direction, t0, t1, |item| {
                    let triangle = indexed.mesh.triangle_points(item as usize);
                    if let Some(t) = road_ray_triangle_intersection_t(triangle, origin, direction)
                        && best.is_none_or(|(best_t, _, _)| t < best_t)
                    {
                        *best = Some((t, origin + direction * t, indexed.id));
                    }
                });
        }
    }

    /// Prepares the surface lookup for one lane owned by `edge_id` (its span) or, for a junction
    /// lane, `node_id` (its node piece).
    pub fn lane_query(
        &self,
        edge_id: usize,
        node_id: usize,
        carriageway_only: bool,
    ) -> LaneSurfaceQuery<'_> {
        let span = self.span_piece(edge_id).map(|span| span.mesh());
        let node = || {
            u32::try_from(node_id)
                .ok()
                .and_then(|node| self.node_piece(node))
                .map(|piece| piece.mesh())
        };
        LaneSurfaceQuery {
            owner: span.or_else(node),
            carriageway_only,
        }
    }

    /// Visits visible top triangles, with their band kind, whose piece grid cells touch the XZ
    /// bounds `[min_x, min_z, max_x, max_z]`, until `visit` returns true; returns whether it did.
    /// A triangle may be visited more than once.
    pub fn any_top_triangle_in_bounds(
        &self,
        bounds_xz: [f64; 4],
        mut visit: impl FnMut([RoadVec3; 3], BandKind) -> bool,
    ) -> bool {
        self.any_top_triangle_of_pieces_in_bounds(bounds_xz, false, |mesh, triangle| {
            mesh.triangle_band(triangle)
                .is_some_and(|kind| visit(mesh.triangle_points(triangle), kind))
        })
    }

    /// [`Self::any_top_triangle_in_bounds`] without the band kind, which costs a search per
    /// triangle visited.
    pub fn any_top_triangle_points_in_bounds(
        &self,
        bounds_xz: [f64; 4],
        mut visit: impl FnMut([RoadVec3; 3]) -> bool,
    ) -> bool {
        self.any_top_triangle_of_pieces_in_bounds(bounds_xz, false, |mesh, triangle| {
            visit(mesh.triangle_points(triangle))
        })
    }

    /// [`Self::any_top_triangle_points_in_bounds`] over the pieces `keep` accepts by id.
    pub fn any_top_triangle_points_of_pieces_in_bounds(
        &self,
        bounds_xz: [f64; 4],
        mut keep: impl FnMut(PieceId) -> bool,
        mut visit: impl FnMut([RoadVec3; 3]) -> bool,
    ) -> bool {
        self.any_piece_in_bounds(bounds_xz, |id, mesh, _| {
            keep(id)
                && mesh.any_top_triangle_in_bounds(bounds_xz, |triangle| {
                    visit(mesh.triangle_points(triangle))
                })
        })
    }

    /// [`Self::any_top_triangle_points_in_bounds`] over the pieces on or above the ground: a
    /// buried piece ([`Self::exposed_height_at`]) lies under the terrain (`ROAD-61`).
    pub fn any_exposed_top_triangle_points_in_bounds(
        &self,
        bounds_xz: [f64; 4],
        mut visit: impl FnMut([RoadVec3; 3]) -> bool,
    ) -> bool {
        self.any_top_triangle_of_pieces_in_bounds(bounds_xz, true, |mesh, triangle| {
            visit(mesh.triangle_points(triangle))
        })
    }

    /// [`Self::any_top_triangle_in_bounds`] over the pieces on or above the ground (`ROAD-61`).
    /// The triangle-major form of the load check of saved roads against reserved cells, which
    /// now runs per piece (`PERF-26`); tests keep it as that check's reference.
    #[cfg(any(test, feature = "test-support"))]
    pub fn any_exposed_top_triangle_in_bounds(
        &self,
        bounds_xz: [f64; 4],
        mut visit: impl FnMut([RoadVec3; 3], BandKind) -> bool,
    ) -> bool {
        self.any_top_triangle_of_pieces_in_bounds(bounds_xz, true, |mesh, triangle| {
            mesh.triangle_band(triangle)
                .is_some_and(|kind| visit(mesh.triangle_points(triangle), kind))
        })
    }

    /// The meshes of the pieces on or above the ground, in ascending piece order: the pieces
    /// whose top triangles [`Self::any_exposed_top_triangle_points_in_bounds`] visits, without
    /// a spatial query, for a pass over the whole map (`PERF-26`). `O(pieces)`.
    pub fn exposed_pieces(&self) -> impl Iterator<Item = &PieceMesh> + '_ {
        self.pieces
            .values()
            .filter(|published| !published.buried())
            .map(|published| published.mesh())
    }

    // Visits the top triangles of the pieces' grid cells touching `bounds_xz`, as in
    // `any_top_triangle_in_bounds`, leaving out the buried pieces with `exposed_only`.
    fn any_top_triangle_of_pieces_in_bounds(
        &self,
        bounds_xz: [f64; 4],
        exposed_only: bool,
        mut visit: impl FnMut(&PieceMesh, usize) -> bool,
    ) -> bool {
        self.any_piece_in_bounds(bounds_xz, |_, mesh, buried| {
            !(exposed_only && buried)
                && mesh.any_top_triangle_in_bounds(bounds_xz, |triangle| visit(mesh, triangle))
        })
    }

    /// Pieces whose bounds touch the XZ bounds `[min_x, min_z, max_x, max_z]`, each with the
    /// generation that built it, in ascending piece order.
    pub fn pieces_in_bounds(
        &self,
        bounds_xz: [f64; 4],
    ) -> impl Iterator<Item = (PieceId, u64)> + '_ {
        let mut pieces = Vec::new();
        self.any_piece_in_bounds(bounds_xz, |id, _, _| {
            pieces.push(id);
            false
        });
        pieces.sort_unstable();
        pieces.dedup();
        pieces.into_iter().filter_map(|id| {
            self.pieces
                .get(&id)
                .map(|published| (id, published.build_generation))
        })
    }

    /// The grounded outer-chain segments of the pieces whose bounds touch the XZ bounds
    /// `[min_x, min_z, max_x, max_z]`, each segment whose own XZ bounds touch them, sorted and
    /// deduplicated by key, the bits of its start then its end (`TERRAIN-07-A`): the seams the
    /// graded terrain grades against. Bridge and tunnel spans publish none; a one-vertex chain
    /// has no segment. `pieces` is the caller's scratch. `O(P log P + V + S log S)` for the `P`
    /// pieces met, their `V` chain vertices and the `S` segments kept.
    pub fn grounded_seams_in_bounds(
        &self,
        bounds_xz: [f64; 4],
        pieces: &mut Vec<PieceId>,
        out: &mut Vec<[RoadVec3; 2]>,
    ) {
        out.clear();
        self.for_each_grounded_seam_in_bounds(bounds_xz, pieces, |segment, _| out.push(segment));
        let key = |[a, b]: &[RoadVec3; 2]| [a.x, a.y, a.z, b.x, b.y, b.z].map(f64::to_bits);
        out.sort_unstable_by_key(key);
        out.dedup_by_key(|segment| key(segment));
    }

    /// Appends grounded outer-chain segments from an already-local candidate piece list in
    /// canonical segment order, without repeating the spatial piece lookup, each with whether
    /// its piece is a tunnel's approach ([`PieceMesh::retained`]).
    pub fn grounded_seams_from_pieces(
        &self,
        bounds_xz: [f64; 4],
        pieces: &[PieceId],
        out: &mut Vec<([RoadVec3; 2], bool)>,
    ) {
        out.clear();
        self.for_each_grounded_seam_from_pieces(bounds_xz, pieces, |segment, retained| {
            out.push((segment, retained))
        });
        let key = |([a, b], retained): &([RoadVec3; 2], bool)| {
            ([a.x, a.y, a.z, b.x, b.y, b.z].map(f64::to_bits), *retained)
        };
        out.sort_unstable_by_key(key);
        out.dedup_by_key(|segment| key(segment).0);
    }

    /// [`Self::grounded_seams_from_pieces`] unsorted, in piece and chain order: a segment two
    /// pieces share is visited twice (`ROAD-116`: a caller that keeps a few of them sorts only
    /// those). `O(V / 8 + S)` for the pieces' seam blocks and the `S` segments of the blocks
    /// that meet the bounds.
    // Inlined into `GradedSurface::prepare`, which every per-frame ground query runs: left to
    // the compiler's choice it was outlined after `TERRAIN-74`, and the 30k 1x day ran +3 %
    // (round TB4).
    #[inline]
    pub(crate) fn for_each_grounded_seam_from_pieces(
        &self,
        bounds_xz: [f64; 4],
        pieces: &[PieceId],
        mut visit: impl FnMut([RoadVec3; 2], bool),
    ) {
        self.visit_chain_segments(bounds_xz, pieces, |_, _, points, retained| visit(points, retained));
    }

    /// Grounded outer segments with their owning piece and side, in seam block order.
    pub(crate) fn visit_chain_segments(
        &self,
        bounds_xz: [f64; 4],
        pieces: &[PieceId],
        mut visit: impl FnMut(PieceId, usize, [RoadVec3; 2], bool),
    ) {
        for id in pieces {
            let Some(published) = self.pieces.get(id).filter(|piece| piece.grounded()) else {
                continue;
            };
            let mesh = published.mesh();
            for block in mesh.seam_blocks() {
                if !bounds_intersect(block.bounds_xz, bounds_xz) {
                    continue;
                }
                let chain = mesh.outer_chains()[block.chain as usize].vertices();
                let (first, last) = (block.vertices.0 as usize, block.vertices.1 as usize);
                for pair in chain[first..=last].windows(2) {
                    let [a, b] = [pair[0], pair[1]].map(|v| mesh.positions()[v as usize]);
                    let segment = [a.x.min(b.x), a.z.min(b.z), a.x.max(b.x), a.z.max(b.z)];
                    if bounds_intersect(segment, bounds_xz) {
                        visit(*id, block.chain as usize, [a, b], mesh.retained());
                    }
                }
            }
        }
    }

    /// The bridge decks (`TERRAIN-90`): the pieces neither grounded nor buried, a bridge span or
    /// a node piece where only structures meet, whose bounds touch the XZ bounds, sorted and
    /// unique, into `pieces`. `O(P log P)` for the pieces of the query cells met.
    pub fn deck_pieces_in_bounds(&self, bounds: [f64; 4], pieces: &mut Vec<PieceId>) {
        self.pieces_in_bounds_by(bounds, [pieces], |grounded, buried| {
            (!grounded && !buried).then_some(0)
        });
    }

    /// [`Self::grounded_pieces_in_bounds`] into `grounded` and [`Self::deck_pieces_in_bounds`]
    /// into `decks` for the same bounds, in one walk of the query cells: a graded query's window
    /// reads both, so a city without a bridge near pays no second walk (`TERRAIN-90`).
    /// `O(P log P)` for the pieces of the query cells met.
    pub(crate) fn grounded_and_deck_pieces_in_bounds(
        &self,
        bounds: [f64; 4],
        grounded: &mut Vec<PieceId>,
        decks: &mut Vec<PieceId>,
    ) {
        self.pieces_in_bounds_by(bounds, [grounded, decks], |grounded, buried| {
            if grounded {
                Some(0)
            } else {
                (!buried).then_some(1)
            }
        });
    }

    /// The outer-chain segments of the bridge decks among `pieces` ([`Self::deck_pieces_in_bounds`])
    /// whose own XZ bounds touch `bounds_xz`, in piece and chain order (a segment two pieces share
    /// is visited twice): the graded terrain's deck seams, which bound the ground from above only
    /// (`TERRAIN-90`). `O(V / 8 + S)` for the pieces' seam blocks and the `S` segments of the
    /// blocks that meet the bounds.
    pub(crate) fn for_each_deck_seam_from_pieces(
        &self,
        bounds_xz: [f64; 4],
        pieces: &[PieceId],
        mut visit: impl FnMut([RoadVec3; 2]),
    ) {
        for id in pieces {
            let Some(published) = self.pieces.get(id).filter(|piece| piece.deck()) else {
                continue;
            };
            let mesh = published.mesh();
            for block in mesh.seam_blocks() {
                if !bounds_intersect(block.bounds_xz, bounds_xz) {
                    continue;
                }
                let chain = mesh.outer_chains()[block.chain as usize].vertices();
                let (first, last) = (block.vertices.0 as usize, block.vertices.1 as usize);
                for pair in chain[first..=last].windows(2) {
                    let [a, b] = [pair[0], pair[1]].map(|v| mesh.positions()[v as usize]);
                    let segment = [a.x.min(b.x), a.z.min(b.z), a.x.max(b.x), a.z.max(b.z)];
                    if bounds_intersect(segment, bounds_xz) {
                        visit([a, b]);
                    }
                }
            }
        }
    }

    /// Visits the top triangles of the bridge decks among `pieces` in the pieces' grid cells
    /// touching `bounds_xz`, in piece order (a triangle may come more than once): the decks the
    /// graded ground stays under (`TERRAIN-90`). `O(T)` for the triangles of the cells met.
    pub(crate) fn for_each_deck_top_triangle_from_pieces(
        &self,
        bounds_xz: [f64; 4],
        pieces: &[PieceId],
        mut visit: impl FnMut([RoadVec3; 3]),
    ) {
        for id in pieces {
            let Some(published) = self.pieces.get(id).filter(|piece| piece.deck()) else {
                continue;
            };
            let mesh = published.mesh();
            mesh.any_top_triangle_in_bounds(bounds_xz, |triangle| {
                visit(mesh.triangle_points(triangle));
                false
            });
        }
    }

    /// [`Self::grounded_seams_in_bounds`] unsorted, in piece and chain order, each segment with
    /// whether its piece is a tunnel's approach ([`PieceMesh::retained`], `ROAD-61` round R8e):
    /// a segment two pieces share is visited twice. `O(P log P + V / 8 + S)` for the `S`
    /// segments in the runs of eight that meet the bounds.
    pub fn for_each_grounded_seam_in_bounds(
        &self,
        bounds_xz: [f64; 4],
        pieces: &mut Vec<PieceId>,
        visit: impl FnMut([RoadVec3; 2], bool),
    ) {
        self.for_each_grounded_seam_in_bounds_where(bounds_xz, pieces, |_, _| true, visit);
    }

    /// [`Self::for_each_grounded_seam_in_bounds`] over the runs of consecutive chain segments
    /// that `keep` accepts by their XZ bounds `[min_x, min_z, max_x, max_z]` and height range
    /// `(lowest, highest)`, which hold each segment's own (`TERRAIN-07-F`, `docs/terrain.md`
    /// T37 (b)): a test that a segment's bounds can only fail where its run's fail skips no
    /// segment that passes it. `O(P log P + V / 8 + S)` for the `S` segments of the runs kept.
    pub fn for_each_grounded_seam_in_bounds_where(
        &self,
        bounds_xz: [f64; 4],
        pieces: &mut Vec<PieceId>,
        mut keep: impl FnMut([f64; 4], (f64, f64)) -> bool,
        mut visit: impl FnMut([RoadVec3; 2], bool),
    ) {
        self.grounded_pieces_in_bounds(bounds_xz, pieces);
        for id in pieces.iter() {
            let mesh = self.pieces[id].mesh();
            for block in mesh.seam_blocks() {
                if !bounds_intersect(block.bounds_xz, bounds_xz)
                    || !keep(block.bounds_xz, block.heights)
                {
                    continue;
                }
                let chain = mesh.outer_chains()[block.chain as usize].vertices();
                let (first, last) = (block.vertices.0 as usize, block.vertices.1 as usize);
                for pair in chain[first..=last].windows(2) {
                    let [a, b] = [pair[0], pair[1]].map(|v| mesh.positions()[v as usize]);
                    let segment = [a.x.min(b.x), a.z.min(b.z), a.x.max(b.x), a.z.max(b.z)];
                    if bounds_intersect(segment, bounds_xz) {
                        visit([a, b], mesh.retained());
                    }
                }
            }
        }
    }

    /// The outer-chain segments of piece `id` whose XZ bounds touch `bounds_xz`, the road on
    /// their left, each with its ends' metres along the edge (a span's; no meaning on a node
    /// piece). `O(V)` for the piece's chain vertices.
    pub fn for_each_piece_seam(
        &self,
        id: PieceId,
        bounds_xz: [f64; 4],
        mut visit: impl FnMut([RoadVec3; 2], [f32; 2]),
    ) {
        let mesh = self.pieces[&id].mesh();
        for chain in mesh.outer_chains() {
            for pair in chain.vertices().windows(2) {
                let [a, b] = [pair[0], pair[1]].map(|v| mesh.positions()[v as usize]);
                let segment = [a.x.min(b.x), a.z.min(b.z), a.x.max(b.x), a.z.max(b.z)];
                if bounds_intersect(segment, bounds_xz) {
                    visit([a, b], [pair[0], pair[1]].map(|v| mesh.road_space()[v as usize][0]));
                }
            }
        }
    }

    /// The local-query form of [`Self::for_each_grounded_seam_in_bounds_where`], reusing the
    /// indexed meshes directly so it performs no owner-map lookup or allocation once warm.
    pub(crate) fn for_each_grounded_seam_in_bounds_where_indexed(
        &self,
        bounds_xz: [f64; 4],
        scratch: &mut GroundedPieceScratch,
        mut keep: impl FnMut([f64; 4], (f64, f64)) -> bool,
        mut visit: impl FnMut([RoadVec3; 2], bool),
    ) {
        self.gather_grounded_indexed(bounds_xz, scratch);
        let mut walk = |mesh: &PieceMesh| {
            for block in mesh.seam_blocks() {
                if !bounds_intersect(block.bounds_xz, bounds_xz)
                    || !keep(block.bounds_xz, block.heights)
                {
                    continue;
                }
                let chain = mesh.outer_chains()[block.chain as usize].vertices();
                let (first, last) = (block.vertices.0 as usize, block.vertices.1 as usize);
                for pair in chain[first..=last].windows(2) {
                    let [a, b] = [pair[0], pair[1]].map(|v| mesh.positions()[v as usize]);
                    let segment = [a.x.min(b.x), a.z.min(b.z), a.x.max(b.x), a.z.max(b.z)];
                    if bounds_intersect(segment, bounds_xz) {
                        visit([a, b], mesh.retained());
                    }
                }
            }
        };
        if scratch.fallback {
            for published in self.pieces.values() {
                if published.grounded() && bounds_intersect(published.mesh().bounds_xz(), bounds_xz)
                {
                    walk(published.mesh());
                }
            }
        } else {
            for indexed in &scratch.indexed {
                walk(&indexed.mesh);
            }
        }
    }

    /// The wall-run segments ([`PieceMesh::wall_runs`], `TERRAIN-07-C`) of `pieces`, the
    /// grounded pieces [`Self::grounded_pieces_in_bounds`] found for the same bounds, whose own
    /// XZ bounds touch them, sorted and deduplicated by key like
    /// [`Self::grounded_seams_in_bounds`]: the structure mouths' wall seams. `O(V + S log S)`
    /// for the pieces' wall-run vertices `V` and the `S` segments kept. A run across a
    /// bridge's mouth ([`PieceMesh::abutment_runs`]) gives its segments the abutment face's
    /// bottom edge below their ends.
    pub fn wall_seams_in_bounds(
        &self,
        bounds_xz: [f64; 4],
        pieces: &[PieceId],
        out: &mut Vec<WallSegment>,
    ) {
        out.clear();
        for id in pieces {
            let mesh = self.pieces[id].mesh();
            for (run, &abutment) in mesh.wall_runs().iter().zip(mesh.abutment_runs()) {
                // A run spans its mouth row from corner to corner.
                let vertices = run.vertices();
                let corners = abutment.then(|| {
                    [vertices[0], vertices[vertices.len() - 1]]
                        .map(|v| mesh.positions()[v as usize])
                });
                let chains = std::slice::from_ref(run);
                for_each_segment_in_bounds(mesh, chains, bounds_xz, &mut |points| {
                    out.push(WallSegment {
                        points,
                        abutment_bottom: corners
                            .map(|corners| points.map(|p| abutment_bottom_height(corners, p))),
                    })
                });
            }
        }
        let key = |s: &WallSegment| {
            let [a, b] = s.points;
            [a.x, a.y, a.z, b.x, b.y, b.z].map(f64::to_bits)
        };
        out.sort_unstable_by_key(key);
        out.dedup_by_key(|segment| key(segment));
    }

    /// Visits the top triangles of the grounded pieces whose bounds touch the XZ bounds, whose
    /// piece grid cells touch them, in ascending piece order (`TERRAIN-07-A`): the footprint's
    /// coverage, tested with [`Self::top_triangle_height_at`]. A piece inside the bounds has
    /// every grid cell in them, so its top triangles are visited once each, in mesh order;
    /// another piece's triangle may be visited more than once. `pieces` is the caller's scratch.
    pub fn for_each_grounded_top_triangle_in_bounds(
        &self,
        bounds_xz: [f64; 4],
        pieces: &mut Vec<PieceId>,
        mut visit: impl FnMut([RoadVec3; 3]),
    ) {
        self.grounded_pieces_in_bounds(bounds_xz, pieces);
        for id in pieces.iter() {
            let mesh = self.pieces[id].mesh();
            let piece = mesh.bounds_xz();
            if bounds_xz[0] <= piece[0]
                && bounds_xz[1] <= piece[1]
                && piece[2] <= bounds_xz[2]
                && piece[3] <= bounds_xz[3]
            {
                for triangle in 0..mesh.top_triangle_count() {
                    visit(mesh.triangle_points(triangle));
                }
                continue;
            }
            mesh.any_top_triangle_in_bounds(bounds_xz, |triangle| {
                visit(mesh.triangle_points(triangle));
                false
            });
        }
    }

    /// The local-query form of [`Self::for_each_grounded_top_triangle_in_bounds`], reusing the
    /// indexed meshes directly so it performs no owner-map lookup or allocation once warm.
    pub(crate) fn for_each_grounded_top_triangle_in_bounds_indexed(
        &self,
        bounds_xz: [f64; 4],
        scratch: &mut GroundedPieceScratch,
        mut visit: impl FnMut([RoadVec3; 3]),
    ) {
        self.gather_grounded_indexed(bounds_xz, scratch);
        let mut walk = |mesh: &PieceMesh| {
            let piece = mesh.bounds_xz();
            if bounds_xz[0] <= piece[0]
                && bounds_xz[1] <= piece[1]
                && piece[2] <= bounds_xz[2]
                && piece[3] <= bounds_xz[3]
            {
                for triangle in 0..mesh.top_triangle_count() {
                    visit(mesh.triangle_points(triangle));
                }
            } else {
                mesh.any_top_triangle_in_bounds(bounds_xz, |triangle| {
                    visit(mesh.triangle_points(triangle));
                    false
                });
            }
        };
        if scratch.fallback {
            for published in self.pieces.values() {
                if published.grounded() && bounds_intersect(published.mesh().bounds_xz(), bounds_xz)
                {
                    walk(published.mesh());
                }
            }
        } else {
            for indexed in &scratch.indexed {
                walk(&indexed.mesh);
            }
        }
    }

    /// Appends grounded top triangles from an already-local candidate piece list, preserving
    /// each piece's triangle-grid selection and visitation order for exact terrain coverage.
    pub(crate) fn grounded_top_triangles_from_pieces(
        &self,
        bounds_xz: [f64; 4],
        pieces: &[PieceId],
        out: &mut Vec<[RoadVec3; 3]>,
    ) {
        out.clear();
        for id in pieces {
            let Some(published) = self.pieces.get(id).filter(|piece| piece.grounded()) else {
                continue;
            };
            let mesh = published.mesh();
            mesh.any_top_triangle_in_bounds(bounds_xz, |triangle| {
                out.push(mesh.triangle_points(triangle));
                false
            });
        }
    }

    /// Visits the tunnel mouths of `pieces`, grounded pieces (`ROAD-61`): per wall run across a
    /// tunnel's mouth ([`PieceMesh::wall_runs`] that are no abutment runs), the piece's
    /// positions and the run's vertices, corner to corner with the grounded road on their left
    /// and the tunnel on their right; bitwise the tunnel span's portal row
    /// ([`PieceMesh::portal_rows`]), a curb pair once at its lower vertex. No terrain height is
    /// read. `O(runs)`.
    pub fn for_each_tunnel_mouth(
        &self,
        pieces: &[PieceId],
        mut visit: impl FnMut(&[RoadVec3], &[u32]),
    ) {
        for id in pieces {
            let mesh = self.pieces[id].mesh();
            for (run, &abutment) in mesh.wall_runs().iter().zip(mesh.abutment_runs()) {
                if !abutment {
                    visit(mesh.positions(), run.vertices());
                }
            }
        }
    }

    /// The point-in-triangle predicate and height [`Self::height_at`] takes the highest of:
    /// the triangle's height at the XZ point, `None` outside it. Exact, with no tolerance: the
    /// point's side of each edge is an exact orientation test on the `f64` positions, and the
    /// closed triangle holds the point, so every triangle meeting at an edge or vertex holds a
    /// point on it, whatever the junction's orientation. The graded terrain's coverage is this
    /// predicate (`TERRAIN-07`); its raster prepares each triangle once and ends each lattice
    /// row's scan with its held run (`CoverageTriangle`, the same predicate bit for bit).
    pub fn top_triangle_height_at(triangle: &[RoadVec3; 3], x: f64, z: f64) -> Option<f32> {
        triangle_height_at_xz(triangle, RoadVec2::new(x, z))
    }

    /// The grounded pieces (standard spans, and node pieces where a standard edge meets) whose
    /// bounds touch the XZ bounds, sorted and unique, into `pieces` (`TERRAIN-07-A`).
    pub fn grounded_pieces_in_bounds(&self, bounds: [f64; 4], pieces: &mut Vec<PieceId>) {
        self.pieces_in_bounds_by(bounds, [pieces], |grounded, _| grounded.then_some(0));
    }

    /// The pieces of [`Self::grounded_pieces_in_bounds`] (into `pieces`) with their published
    /// meshes, into `out`: what the graded query's debug reference compares to learn that no
    /// road near a tile changed. `O(P log P)` for the pieces of the query cells met.
    #[cfg(debug_assertions)]
    pub(crate) fn grounded_meshes_in_bounds(
        &self,
        bounds: [f64; 4],
        pieces: &mut Vec<PieceId>,
        out: &mut Vec<(PieceId, std::sync::Arc<PieceMesh>)>,
    ) {
        self.grounded_pieces_in_bounds(bounds, pieces);
        out.clear();
        out.extend(pieces.iter().map(|&id| (id, self.pieces[&id].parts().0.clone())));
    }

    // The pieces whose bounds touch the XZ bounds, each into the list of `lists` that its flags
    // `(grounded, buried)` choose (`None`: no list), every list sorted and unique: the query
    // cells' entries carry the flags, so no piece is looked up. `O(P log P)` for the entries of
    // the cells met.
    fn pieces_in_bounds_by<const N: usize>(
        &self,
        bounds: [f64; 4],
        mut lists: [&mut Vec<PieceId>; N],
        list: impl Fn(bool, bool) -> Option<usize>,
    ) {
        for pieces in &mut lists {
            pieces.clear();
        }
        let Some(extent) = self.index.extent_xz() else {
            return;
        };
        let clipped = [
            bounds[0].max(extent[0]),
            bounds[1].max(extent[1]),
            bounds[2].min(extent[2]),
            bounds[3].min(extent[3]),
        ];
        if clipped[0] > clipped[2] || clipped[1] > clipped[3] {
            return;
        }
        let first = query_cell_at(clipped[0], clipped[1]);
        let last = query_cell_at(clipped[2], clipped[3]);
        let cells = (i64::from(last.0) - i64::from(first.0) + 1)
            * (i64::from(last.1) - i64::from(first.1) + 1);
        if cells as u64 > self.pieces.len() as u64 {
            // In id order: sorted and unique already.
            for (&id, published) in &self.pieces {
                if let Some(k) = list(published.grounded(), published.buried())
                    && bounds_intersect(published.mesh().bounds_xz(), bounds)
                {
                    lists[k].push(id);
                }
            }
            return;
        }
        for x in first.0..=last.0 {
            for z in first.1..=last.1 {
                for indexed in self.index.cell((x, z)) {
                    if let Some(k) = list(indexed.grounded, indexed.buried)
                        && bounds_intersect(indexed.mesh.bounds_xz(), bounds)
                        && !lists[k].contains(&indexed.id)
                    {
                        lists[k].push(indexed.id);
                    }
                }
            }
        }
        for pieces in &mut lists {
            pieces.sort_unstable();
        }
    }

    // Visits pieces whose bounds touch `bounds` until `visit` returns true. Walks the query
    // cells of the bounds clipped to the published extent, or every piece in order when that
    // is fewer; a piece may be visited once per cell it shares with the bounds. `visit` also
    // takes whether the piece is buried.
    fn any_piece_in_bounds(
        &self,
        bounds: [f64; 4],
        mut visit: impl FnMut(PieceId, &PieceMesh, bool) -> bool,
    ) -> bool {
        let Some(extent) = self.index.extent_xz() else {
            return false;
        };
        let clipped = [
            bounds[0].max(extent[0]),
            bounds[1].max(extent[1]),
            bounds[2].min(extent[2]),
            bounds[3].min(extent[3]),
        ];
        if clipped[0] > clipped[2] || clipped[1] > clipped[3] {
            return false;
        }
        let first = query_cell_at(clipped[0], clipped[1]);
        let last = query_cell_at(clipped[2], clipped[3]);
        let cells = (i64::from(last.0) - i64::from(first.0) + 1)
            * (i64::from(last.1) - i64::from(first.1) + 1);
        if cells as u64 > self.pieces.len() as u64 {
            return self.pieces.iter().any(|(&id, published)| {
                let mesh = published.mesh();
                bounds_intersect(mesh.bounds_xz(), bounds) && visit(id, mesh, published.buried())
            });
        }
        for x in first.0..=last.0 {
            for z in first.1..=last.1 {
                for indexed in self.index.cell((x, z)) {
                    if bounds_intersect(indexed.mesh.bounds_xz(), bounds)
                        && visit(indexed.id, &indexed.mesh, indexed.buried)
                    {
                        return true;
                    }
                }
            }
        }
        false
    }
}

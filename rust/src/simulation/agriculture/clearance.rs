// SPDX-License-Identifier: GPL-3.0-or-later

//! Exact field reservations for placement, indexed with the existing 512 m world chunk layout.
//!
//! The allocator holds this derived cache so every building placement path sees committed fields.
//! Agriculture owns the saved polygons and updates the cache on commit, load, removal and undo.

use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{PieceMesh, RoadVec3, RoadbedSystem};
use godot::prelude::{Vector2, Vector3};
use i_overlay::core::{fill_rule::FillRule, overlay_rule::OverlayRule};
use i_overlay::float::single::SingleFloatOverlay;
use std::borrow::Cow;
use std::collections::HashMap;

/// Prepared polygon used for exact positive-area overlap, including concave shapes and containment.
#[derive(Clone, Debug)]
pub(crate) struct PolygonFootprint<'a> {
    points: Cow<'a, [[f64; 2]]>,
    /// Minimum world XZ bounds.
    pub(crate) min: Vector2,
    /// Maximum world XZ bounds.
    pub(crate) max: Vector2,
}

impl PolygonFootprint<'static> {
    /// Prepares a validated world polygon once per placement query or committed edit.
    pub(crate) fn new(points: &[Vector2]) -> Self {
        Self::from_points(points.iter().copied())
    }

    fn from_points(points: impl Iterator<Item = Vector2>) -> Self {
        Self::from_precise_points(points.map(|p| [f64::from(p.x), f64::from(p.y)]))
    }

    /// Retains canonical or compiled double-precision boundaries through the overlay operation.
    pub(crate) fn from_precise_points(points: impl Iterator<Item = [f64; 2]>) -> Self {
        let points: Vec<_> = points.collect();
        let (min, max) = precise_bounds(points.iter().copied());
        Self {
            points: Cow::Owned(points),
            min,
            max,
        }
    }

    #[cfg(test)]
    fn from_road(points: &[RoadVec3]) -> Self {
        Self::from_precise_points(points.iter().map(|p| [p.x, p.z]))
    }
}

impl<'a> PolygonFootprint<'a> {
    /// Borrows already precise query geometry without copying or allocating a contour.
    /// Bounds and overlap semantics are identical to the owned persistent representation.
    pub(crate) fn from_precise_slice(points: &'a [[f64; 2]]) -> Self {
        let (min, max) = precise_bounds(points.iter().copied());
        Self {
            points: Cow::Borrowed(points),
            min,
            max,
        }
    }

    /// Tests occupied interiors; shared edges and vertices are permitted.
    pub(crate) fn overlaps(&self, other: &PolygonFootprint<'_>) -> bool {
        self.overlaps_points(&other.points, other.min, other.max)
    }

    /// Tests a borrowed precise contour without allocating another prepared footprint.
    pub(crate) fn overlaps_precise_points(&self, points: &[[f64; 2]]) -> bool {
        let (min, max) = precise_bounds(points.iter().copied());
        self.overlaps_points(points, min, max)
    }

    /// Whether every point of `other` lies in this polygon. O((V + W) log (V + W)); allocates.
    pub(crate) fn covers(&self, other: &PolygonFootprint<'_>) -> bool {
        let (whole, part) = (self.points.as_ref(), other.points.as_ref());
        part.overlay(&whole, OverlayRule::Difference, FillRule::EvenOdd).is_empty()
    }

    fn bounds_overlap(&self, min: Vector2, max: Vector2) -> bool {
        self.min.x < max.x && self.max.x > min.x && self.min.y < max.y && self.max.y > min.y
    }

    fn overlaps_points(&self, points: &[[f64; 2]], min: Vector2, max: Vector2) -> bool {
        self.bounds_overlap(min, max) && self.overlay_overlaps(points)
    }

    fn overlay_overlaps(&self, points: &[[f64; 2]]) -> bool {
        !self
            .points
            .as_ref()
            .overlay(&points, OverlayRule::Intersect, FillRule::EvenOdd)
            .is_empty()
    }

    /// Tests one world position against the polygon interior, under the same even-odd rule the
    /// area overlay above uses. O(V) in this polygon's own vertices, and allocation-free.
    pub(crate) fn contains_point(&self, point: Vector2) -> bool {
        if self.points.len() < 3
            || point.x < self.min.x
            || point.x > self.max.x
            || point.y < self.min.y
            || point.y > self.max.y
        {
            return false;
        }
        let (x, z) = (f64::from(point.x), f64::from(point.y));
        // Crossing count of a ray cast along -x. Each edge is counted from the vertex with the
        // lower z, so a ray through a shared vertex crosses the two edges meeting there once.
        let mut inside = false;
        let mut previous = self.points.len() - 1;
        for current in 0..self.points.len() {
            let a = self.points[current];
            let b = self.points[previous];
            if (a[1] > z) != (b[1] > z) && x < (b[0] - a[0]) * (z - a[1]) / (b[1] - a[1]) + a[0] {
                inside = !inside;
            }
            previous = current;
        }
        inside
    }

    /// Whether the longest side (the first of equals) runs nearer to world z than to world x.
    /// O(vertices).
    pub(crate) fn longest_along_z(&self) -> bool {
        let next = self.points.iter().cycle().skip(1);
        let sides = self.points.iter().zip(next).map(|(a, b)| [b[0] - a[0], b[1] - a[1]]);
        let mut longest = [0.0_f64; 2];
        for side in sides {
            if side[0].hypot(side[1]) > longest[0].hypot(longest[1]) {
                longest = side;
            }
        }
        longest[1].abs() > longest[0].abs()
    }

    // These bounds as f64 `[min_x, min_z, max_x, max_z]`.
    fn bounds_f64(&self) -> [f64; 4] {
        [self.min.x, self.min.y, self.max.x, self.max.y].map(f64::from)
    }

    // The bounds test `overlaps_points` makes on the outward-rounded f32 bounds of `points`,
    // without rounding: no f32 lies strictly between a value and its directed rounding, so
    // `F < round_up(v)` exactly when `F < v`, and `F > round_down(v)` when `F > v`.
    fn road_bounds_overlap(&self, points: &[RoadVec3]) -> bool {
        let [min_x, min_z, max_x, max_z] = self.bounds_f64();
        points.iter().any(|p| p.x > min_x)
            && points.iter().any(|p| p.x < max_x)
            && points.iter().any(|p| p.z > min_z)
            && points.iter().any(|p| p.z < max_z)
    }

    fn overlaps_road_polygon(&self, points: &[RoadVec3]) -> bool {
        if !self.road_bounds_overlap(points) {
            return false;
        }
        // Compiled span triangles/quads need no temporary heap contour.
        if points.len() <= 4 {
            let mut contour = [[0.0; 2]; 4];
            for (target, point) in contour.iter_mut().zip(points) {
                *target = [point.x, point.z];
            }
            return self.overlay_overlaps(&contour[..points.len()]);
        }
        // Most nearby road pieces miss a cell. Copy a contour only when the bounds admit it.
        let points: Vec<_> = points.iter().map(|p| [p.x, p.z]).collect();
        self.overlay_overlaps(&points)
    }

    /// Tests visible carriageway, sidewalk and junction triangles through the roadbed query grid,
    /// over the pieces on or above the ground: a buried piece, a tunnel bore, lies in the hill
    /// under the footprint (`ROAD-61` round R8h). By the bounds test above, only triangles whose XZ
    /// bounds touch these bounds can overlap, so the query needs no margin.
    pub(crate) fn overlaps_exposed_roads(&self, roads: &RoadbedSystem) -> bool {
        roads.any_exposed_top_triangle_points_in_bounds(self.bounds_f64(), |triangle| {
            self.overlaps_road_polygon(&triangle)
        })
    }

}

fn precise_bounds(points: impl Iterator<Item = [f64; 2]>) -> (Vector2, Vector2) {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for point in points {
        min = [min[0].min(point[0]), min[1].min(point[1])];
        max = [max[0].max(point[0]), max[1].max(point[1])];
    }
    // Directed conversion is monotone: converting the exact extrema once gives the
    // same conservative bounds as converting every vertex before reducing them.
    let lower = min.map(|v| {
        let f = v as f32;
        if f64::from(f) > v { f.next_down() } else { f }
    });
    let upper = max.map(|v| {
        let f = v as f32;
        if f64::from(f) < v { f.next_up() } else { f }
    });
    (
        Vector2::new(lower[0], lower[1]),
        Vector2::new(upper[0], upper[1]),
    )
}

/// Derived field footprints covering their full area, without inflating the building-center index.
/// Indexed by 512 m chunk; the yard props' clearance (`PARCEL-13` round P13x) is the same index
/// by smaller cells ([`Self::with_cell`]), so a point meets the few props of its cell only.
#[derive(Clone, Debug, Default)]
pub(crate) struct FieldClearanceIndex {
    footprints: HashMap<usize, PolygonFootprint<'static>>,
    chunks: HashMap<(i32, i32), Vec<usize>>,
    // the cell's side, metres; 0 for the 512 m chunk
    cell_m: f32,
}

fn cells(min: Vector2, max: Vector2, size: f32) -> impl Iterator<Item = (i32, i32)> {
    let lower = (min / size).floor();
    let upper = (max / size).floor();
    (lower.x as i32..=upper.x as i32)
        .flat_map(move |x| (lower.y as i32..=upper.y as i32).map(move |z| (x, z)))
}

impl FieldClearanceIndex {
    /// An empty index by cells of `cell_m` metres a side (the fields' is the 512 m chunk).
    pub(crate) fn with_cell(cell_m: f32) -> Self {
        Self {
            cell_m,
            ..Self::default()
        }
    }

    // The cell's side, metres.
    fn cell(&self) -> f32 {
        if self.cell_m > 0.0 {
            self.cell_m
        } else {
            RegionGraph::CHUNK_SIZE
        }
    }

    // The cells `[min, max]` touches.
    fn cells_of(&self, min: Vector2, max: Vector2) -> impl Iterator<Item = (i32, i32)> + use<> {
        cells(min, max, self.cell())
    }

    /// Returns whether any committed field currently reserves land.
    pub(crate) fn is_empty(&self) -> bool {
        self.footprints.is_empty()
    }

    /// Replaces one owner's reservation, touching only the old and new field's chunks.
    pub(crate) fn set(&mut self, building_idx: usize, points: &[Vector2]) {
        self.remove(building_idx);
        if points.len() < 3 {
            return;
        }
        self.insert(building_idx, PolygonFootprint::new(points));
    }

    fn insert(&mut self, building_idx: usize, footprint: PolygonFootprint<'static>) {
        for key in self.cells_of(footprint.min, footprint.max) {
            let bucket = self.chunks.entry(key).or_default();
            let position = bucket.partition_point(|&id| id < building_idx);
            bucket.insert(position, building_idx);
        }
        self.footprints.insert(building_idx, footprint);
    }

    fn remove(&mut self, building_idx: usize) -> Option<PolygonFootprint<'static>> {
        let footprint = self.footprints.remove(&building_idx)?;
        for key in self.cells_of(footprint.min, footprint.max) {
            if let Some(bucket) = self.chunks.get_mut(&key) {
                bucket.retain(|&id| id != building_idx);
                if bucket.is_empty() {
                    self.chunks.remove(&key);
                }
            }
        }
        Some(footprint)
    }

    /// The fields indexed in the chunks `[min, max]` touches, copied: inside that rectangle
    /// [`Self::covers_point`] answers as here (`RENDER-32-D`, the vegetation snapshot).
    /// `O(chunks + their fields' vertices)`.
    pub(crate) fn window(&self, min: Vector2, max: Vector2) -> Self {
        let mut window = Self::with_cell(self.cell_m);
        if self.footprints.is_empty() {
            return window;
        }
        for key in self.cells_of(min, max) {
            let Some(bucket) = self.chunks.get(&key) else {
                continue;
            };
            for id in bucket {
                window
                    .footprints
                    .entry(*id)
                    .or_insert_with(|| self.footprints[id].clone());
            }
            window.chunks.insert(key, bucket.clone());
        }
        window
    }

    /// The polygon building `building_idx` holds here, world metres: the land the parcel book
    /// keeps as taken (`docs/parcels.md` section 19.5). `O(1)`.
    pub(crate) fn polygon_of(&self, building_idx: usize) -> Option<&[[f64; 2]]> {
        self.footprints.get(&building_idx).map(|f| &*f.points)
    }

    /// The buildings holding a polygon here, in no order (the parcel book's tap notes them when
    /// the index is cleared). `O(1)` to start, `O(n)` to walk.
    pub(crate) fn owners(&self) -> impl Iterator<Item = usize> + '_ {
        self.footprints.keys().copied()
    }

    /// Whether building `building_idx` holds a field here.
    pub(crate) fn has_field(&self, building_idx: usize) -> bool {
        self.footprints.contains_key(&building_idx)
    }

    /// Removes a demolished field and rebinds a swap-moved owner's indexed footprint.
    pub(crate) fn remove_and_remap(&mut self, removed: usize, last: usize) {
        self.remove(removed);
        if removed != last
            && let Some(footprint) = self.remove(last)
        {
            self.insert(removed, footprint);
        }
    }

    /// Drops derived reservations before rebuilding them from saved field sites.
    pub(crate) fn clear(&mut self) {
        self.footprints.clear();
        self.chunks.clear();
    }

    /// Tests a placement polygon against committed fields without work on field-free maps.
    pub(crate) fn overlaps_polygon(&self, points: &[Vector2]) -> bool {
        if self.footprints.is_empty() {
            return false;
        }
        // Building/zoning candidates are rectangles: keep their broad-phase query on the stack.
        if points.len() == 4 {
            let vertices: [[f64; 2]; 4] =
                std::array::from_fn(|i| [f64::from(points[i].x), f64::from(points[i].y)]);
            let min = points
                .iter()
                .fold(points[0], |a, b| Vector2::new(a.x.min(b.x), a.y.min(b.y)));
            let max = points
                .iter()
                .fold(points[0], |a, b| Vector2::new(a.x.max(b.x), a.y.max(b.y)));
            self.overlaps_points(&vertices, min, max, None)
        } else {
            self.overlaps(&PolygonFootprint::new(points), None)
        }
    }

    /// Tests one world position against committed fields, with no work on a field-free map.
    /// One chunk lookup, then O(V) per field indexed in that chunk.
    pub(crate) fn covers_point(&self, point: Vector2) -> bool {
        (self.near_point(point).iter()).any(|&id| self.area_holds(id, point))
    }

    /// The owners of the fields indexed in the chunk that holds `point`, ascending: the only ones
    /// that can hold it. One chunk lookup, none on a field-free map.
    pub(crate) fn near_point(&self, point: Vector2) -> &[usize] {
        if self.footprints.is_empty() {
            return &[];
        }
        #[cfg(test)]
        super::felling::counts::LOOKUPS.with(|count| count.set(count.get() + 1));
        let cell = (point / self.cell()).floor();
        (self.chunks.get(&(cell.x as i32, cell.y as i32))).map_or(&[], Vec::as_slice)
    }

    /// Whether building `building_idx`'s field holds `point`. O(V) in its vertices.
    pub(crate) fn area_holds(&self, building_idx: usize, point: Vector2) -> bool {
        (self.footprint_of(building_idx)).is_some_and(|field| field.contains_point(point))
    }

    /// The prepared polygon building `building_idx` holds here. `O(1)`.
    pub(crate) fn footprint_of(&self, building_idx: usize) -> Option<&PolygonFootprint<'static>> {
        self.footprints.get(&building_idx)
    }

    /// Queries only field references in touched chunks; `ignore` permits replacing one's own field.
    /// Cost follows touched chunks and local polygon geometry, independent of remote field count.
    pub(crate) fn overlaps(&self, footprint: &PolygonFootprint, ignore: Option<usize>) -> bool {
        self.overlaps_points(&footprint.points, footprint.min, footprint.max, ignore)
    }

    fn overlaps_points(
        &self,
        points: &[[f64; 2]],
        min: Vector2,
        max: Vector2,
        ignore: Option<usize>,
    ) -> bool {
        if self.footprints.is_empty() {
            return false;
        }
        self.any_field_in_bounds(min, max, |id, field| {
            Some(id) != ignore && field.overlaps_points(points, min, max)
        })
    }

    // Whether `test` holds for a field in the chunks the bounds touch. A multi-chunk field is
    // tested only in its first chunk shared with the bounds, without a scratch set.
    fn any_field_in_bounds(
        &self,
        min: Vector2,
        max: Vector2,
        mut test: impl FnMut(usize, &PolygonFootprint<'static>) -> bool,
    ) -> bool {
        self.cells_of(min, max).any(|key| {
            self.chunks.get(&key).is_some_and(|bucket| {
                bucket.iter().any(|&id| {
                    self.footprints.get(&id).is_some_and(|field| {
                        let first = self.cells_of(
                            Vector2::new(min.x.max(field.min.x), min.y.max(field.min.y)),
                            Vector2::new(max.x.min(field.max.x), max.y.min(field.max.y)),
                        )
                        .next();
                        first == Some(key) && test(id, field)
                    })
                })
            })
        })
    }

    /// Whether the top surface of one road piece overlaps a committed field (`ROAD-68` open
    /// question 1): the fields in the chunks the piece's bounds touch, then each field against
    /// the piece's top triangles in the field's bounds, through the piece's query grid
    /// ([`PieceMesh::any_top_triangle_in_bounds`]). O(fields in the touched chunks * triangles in
    /// their grid cells); one chunk lookup per touched chunk when no field lies there. Only a
    /// piece on the ground ([`PieceMesh::grounded`]) overlaps: a buried piece, a tunnel's bore,
    /// lies in the hill under the fields (`ROAD-61` round R8h), a bridge's deck above them
    /// (`ZONE-09`, decision D2).
    pub(crate) fn overlaps_road_piece(&self, mesh: &PieceMesh) -> bool {
        if self.footprints.is_empty() || !mesh.grounded() {
            return false;
        }
        let [min_x, min_z, max_x, max_z] = mesh.bounds_xz();
        let (min, max) = precise_bounds([[min_x, min_z], [max_x, max_z]].into_iter());
        self.any_field_in_bounds(min, max, |_, field| {
            field.bounds_overlap(min, max)
                && mesh.any_top_triangle_in_bounds(field.bounds_f64(), |triangle| {
                    let points = mesh
                        .triangle_points(triangle)
                        .map(|point| [point.x, point.z]);
                    field.overlaps_precise_points(&points)
                })
        })
    }

    /// Tests the full width of every candidate road segment against existing fields.
    pub(crate) fn overlaps_road_corridor(&self, points: &[Vector3], half_width_m: f32) -> bool {
        if self.footprints.is_empty() {
            return false;
        }
        points.windows(2).any(|pair| {
            let start = Vector2::new(pair[0].x, pair[0].z);
            let end = Vector2::new(pair[1].x, pair[1].z);
            let delta = end - start;
            if delta.length_squared() <= f32::EPSILON {
                return false;
            }
            let normal = Vector2::new(delta.y, -delta.x).normalized() * half_width_m;
            self.overlaps_polygon(&[start - normal, end - normal, end + normal, start + normal])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle(x: f32, z: f32, width: f32, depth: f32) -> [Vector2; 4] {
        [
            Vector2::new(x, z),
            Vector2::new(x + width, z),
            Vector2::new(x + width, z + depth),
            Vector2::new(x, z + depth),
        ]
    }

    #[test]
    fn borrowed_footprints_preserve_owned_bounds_and_exact_overlap() {
        for offset in [-8192.0, -512.0, 0.0, 512.0, 8192.0] {
            let points = [
                [0.0, 0.0],
                [30.0, 0.0],
                [30.0, 10.0],
                [10.0, 10.0],
                [10.0, 30.0],
                [0.0, 30.0],
            ]
            .map(|[x, z]| [x + offset, z + offset]);
            let borrowed = PolygonFootprint::from_precise_slice(&points);
            let owned = PolygonFootprint::from_precise_points(points.into_iter());
            assert!(matches!(borrowed.points, Cow::Borrowed(_)));
            assert_eq!(borrowed.points.as_ptr(), points.as_ptr());
            assert_eq!((borrowed.min, borrowed.max), (owned.min, owned.max));
            for (x, z, size) in [
                (1.0, 1.0, 2.0),
                (-1.0, -1.0, 40.0),
                (15.0, 15.0, 5.0),
                (30.0, 0.0, 5.0),
                (29.999999, 0.0, 5.0),
                (30.000001, 0.0, 5.0),
            ] {
                let query = [[x, z], [x + size, z], [x + size, z + size], [x, z + size]]
                    .map(|[x, z]| [x + offset, z + offset]);
                let query_borrowed = PolygonFootprint::from_precise_slice(&query);
                let query_owned = PolygonFootprint::from_precise_points(query.into_iter());
                let expected = owned.overlaps(&query_owned);
                assert_eq!(borrowed.overlaps(&query_borrowed), expected);
                assert_eq!(owned.overlaps(&query_borrowed), expected);
                assert_eq!(borrowed.overlaps(&query_owned), expected);
            }
        }
    }

    #[test]
    fn reduced_precise_bounds_match_pointwise_outward_rounding() {
        fn pointwise(points: &[[f64; 2]]) -> (Vector2, Vector2) {
            let mut min = Vector2::new(f32::INFINITY, f32::INFINITY);
            let mut max = Vector2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
            for &point in points {
                let lower = point.map(|v| {
                    let f = v as f32;
                    if f64::from(f) > v { f.next_down() } else { f }
                });
                let upper = point.map(|v| {
                    let f = v as f32;
                    if f64::from(f) < v { f.next_up() } else { f }
                });
                min = Vector2::new(min.x.min(lower[0]), min.y.min(lower[1]));
                max = Vector2::new(max.x.max(upper[0]), max.y.max(upper[1]));
            }
            (min, max)
        }

        assert_eq!(precise_bounds([].into_iter()), pointwise(&[]));
        for origin in [
            -1_000_000.0_f64,
            -8192.0,
            -512.0,
            0.0,
            512.0,
            8192.0,
            1_000_000.0,
        ] {
            let values = [
                origin.next_down(),
                origin,
                origin.next_up(),
                origin - 0.000001,
                origin + 0.000001,
            ];
            let points: Vec<_> = values
                .iter()
                .flat_map(|&x| values.iter().map(move |&y| [x, y]))
                .collect();
            // Prefixes exercise every one-point rounding case as well as mixed extrema.
            for n in 0..=points.len() {
                let expected = pointwise(&points[..n]);
                let footprint = PolygonFootprint::from_precise_points(points[..n].iter().copied());
                assert_eq!(
                    (footprint.min, footprint.max),
                    expected,
                    "origin={origin} n={n}"
                );
                assert_eq!(precise_bounds(points[..n].iter().rev().copied()), expected);
            }
        }
    }

    #[test]
    fn lazy_road_footprints_preserve_concavity_and_precise_contacts() {
        for offset in [0.0, -512.0, 8192.0] {
            let points = [
                [0.0, 0.0],
                [30.0, 0.0],
                [30.0, 10.0],
                [10.0, 10.0],
                [10.0, 30.0],
                [0.0, 30.0],
            ];
            let points_world: Vec<_> = points
                .into_iter()
                .map(|[x, z]| glam::DVec3::new(x + offset, 0.0, z + offset))
                .collect();
            let prepared = PolygonFootprint::from_road(&points_world);
            for (x, z, size, expected) in [
                (1.0, 1.0, 2.0, true),
                (-1.0, -1.0, 40.0, true),
                (15.0, 15.0, 5.0, false),
                (30.0, 0.0, 5.0, false),
                (30.000001, 0.0, 5.0, false),
                (29.999999, 0.0, 5.0, true),
                (1000.0, 1000.0, 10.0, false),
            ] {
                let footprint = PolygonFootprint::from_precise_points(
                    [[x, z], [x + size, z], [x + size, z + size], [x, z + size]]
                        .into_iter()
                        .map(|[x, z]| [x + offset, z + offset]),
                );
                assert_eq!(footprint.overlaps(&prepared), expected);
                assert_eq!(
                    footprint.overlaps_road_polygon(&points_world),
                    expected,
                    "offset={offset} x={x} z={z} size={size}"
                );
            }
        }
    }

    #[test]
    fn overlap_handles_containment_concavity_and_boundary_contact() {
        let field = PolygonFootprint::new(&[
            Vector2::new(0.0, 0.0),
            Vector2::new(30.0, 0.0),
            Vector2::new(30.0, 10.0),
            Vector2::new(10.0, 10.0),
            Vector2::new(10.0, 30.0),
            Vector2::new(0.0, 30.0),
        ]);
        assert!(field.overlaps(&field));
        assert!(field.overlaps(&PolygonFootprint::new(&rectangle(1.0, 1.0, 2.0, 2.0))));
        assert!(field.overlaps(&PolygonFootprint::new(&rectangle(-1.0, -1.0, 40.0, 40.0))));
        assert!(!field.overlaps(&PolygonFootprint::new(&rectangle(15.0, 15.0, 5.0, 5.0))));
        assert!(!field.overlaps(&PolygonFootprint::new(&rectangle(30.0, 0.0, 5.0, 5.0))));
        assert!(field.overlaps(&PolygonFootprint::new(&rectangle(29.0, 0.0, 5.0, 5.0))));
    }

    #[test]
    fn point_coverage_follows_concavity_and_the_chunk_index() {
        let concave = [
            Vector2::new(0.0, 0.0),
            Vector2::new(30.0, 0.0),
            Vector2::new(30.0, 10.0),
            Vector2::new(10.0, 10.0),
            Vector2::new(10.0, 30.0),
            Vector2::new(0.0, 30.0),
        ];
        let mut index = FieldClearanceIndex::default();
        assert!(!index.covers_point(Vector2::new(5.0, 5.0)));
        index.set(3, &concave);
        assert!(index.covers_point(Vector2::new(5.0, 5.0)));
        assert!(index.covers_point(Vector2::new(5.0, 25.0)));
        // The notch the concave polygon cuts out, and a point beyond its bounds entirely.
        assert!(!index.covers_point(Vector2::new(20.0, 20.0)));
        assert!(!index.covers_point(Vector2::new(-5.0, 5.0)));
        // A field wider than one 512 m index chunk still answers in its far chunks.
        index.set(3, &rectangle(-1000.0, -1000.0, 2000.0, 2000.0));
        assert!(index.covers_point(Vector2::new(800.0, 800.0)));
        index.remove_and_remap(3, 3);
        assert!(!index.covers_point(Vector2::new(800.0, 800.0)));
    }

    #[test]
    fn reservations_cover_far_corners_and_follow_replacement_and_swap_remove() {
        let mut index = FieldClearanceIndex::default();
        index.set(5, &rectangle(-1000.0, -1000.0, 2000.0, 2000.0));
        let far = PolygonFootprint::new(&rectangle(800.0, 800.0, 10.0, 10.0));
        assert!(index.overlaps(&far, None));
        assert!(!index.overlaps(&far, Some(5)));
        index.set(5, &rectangle(-50.0, -50.0, 100.0, 100.0));
        assert!(!index.overlaps(&far, None));
        let local = PolygonFootprint::new(&rectangle(0.0, 0.0, 5.0, 5.0));
        index.remove_and_remap(2, 5);
        assert!(index.overlaps(&local, None));
        assert!(!index.overlaps(&local, Some(2)));
        index.remove_and_remap(2, 2);
        assert!(!index.overlaps(&local, None));
    }

}

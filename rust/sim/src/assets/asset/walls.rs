// SPDX-License-Identifier: GPL-3.0-or-later

//! A building's walls (`BUILD-06`, docs/buildings.md "Walls"): each mesh part's footprint
//! (`footprint`, the model's wall rings), or its plan box where it has none, less the passages a
//! class fits through, as polygons in one flat point pool. Derived once per asset: at
//! registration (cached on the registry entry beside `door_way`) and by the editor's and the
//! tool's lot check and walk plan; a placed site only transforms the points. Nothing here runs in
//! a tick.
//!
//! A part with neither bounds nor height has none: no imported bounds (the Rust test cities), or
//! ground dressing no taller than the yard hedge's limit, as [`super::structure_footprint`].

use super::passage::{class_structure_footprints, passage_rectangle};
use super::{MeshPart, structure_footprint};
use i_overlay::core::{fill_rule::FillRule, overlay_rule::OverlayRule};
use i_overlay::float::single::SingleFloatOverlay;
use std::ops::Range;

/// The most points a footprint ring may have.
pub const FOOTPRINT_MAX_POINTS: usize = 64;

/// The most rings a part's footprint may have.
pub const FOOTPRINT_MAX_RINGS: usize = 32;

/// How far a footprint point may lie outside its part's imported bounds, metres: the walls never
/// grow past the box.
pub const FOOTPRINT_BOUNDS_TOLERANCE_M: f32 = 0.01;

// Holes left by a passage cut wholly inside a ring are split away at most this deep.
const MAX_HOLE_SPLITS: u32 = 16;

/// Polygons in one point pool: polygon `k` is `points[ends[k - 1]..ends[k]]`. Grows without an
/// allocation per polygon.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct WallPool<P> {
    points: Vec<P>,
    ends: Vec<u32>,
}

impl<P: Copy> WallPool<P> {
    /// Appends one polygon. O(points).
    pub(crate) fn push(&mut self, polygon: impl IntoIterator<Item = P>) {
        self.points.extend(polygon);
        self.ends.push(self.points.len() as u32);
    }

    /// How many polygons the pool holds.
    pub(crate) fn len(&self) -> usize {
        self.ends.len()
    }

    /// Polygon `k`. O(1).
    pub(crate) fn polygon(&self, k: usize) -> &[P] {
        let start = if k == 0 { 0 } else { self.ends[k - 1] as usize };
        &self.points[start..self.ends[k] as usize]
    }

    /// The polygons with indices in `range`, in order. O(1) each.
    pub(crate) fn polygons(&self, range: Range<usize>) -> impl Iterator<Item = &[P]> + Clone {
        range.map(move |k| self.polygon(k))
    }
}

/// How far plants and hedges keep off a part's outer wall (its footprint's ring 0) inside the
/// part's box, metres (`BUILD-06` F3): what hangs off the outer wall and is not in the ring
/// stands over this strip: on the Kuopio models a canopy (1.2 m, the food factory), an eave
/// (1.5 m, the grocery), a porch and its steps (1.74 m, the houses), the food factory's covered
/// strip on its pillars (3.0 m) and `house_2`'s terrace and steps (3.24 m, with a plant's own
/// 0.3 m). Free solids (further rings) carry nothing and keep no clearance; outside the box
/// nothing is kept.
pub const PLANT_WALL_CLEARANCE_M: f32 = 3.0;

/// A building's walls in one pool: the parts' plan boxes (what the road rule keeps off, and
/// yard plants, hedges and kerbs where no part has a footprint), then, when a part declares a
/// passage or a footprint, the walls each vehicle class meets in `ProofClass` order (`PARK-19`,
/// `BUILD-06`), and, when a part has a footprint, the yard's walls: the parts' outer rings, then
/// their solids (`BUILD-06` F3). Without the class sets every class meets the boxes; without a
/// footprint the yard's walls are the boxes.
#[derive(Debug, Clone, PartialEq)]
pub struct Walls<P> {
    pool: WallPool<P>,
    // Polygons `0..boxes` are the boxes; with `classes`, `boxes..car` the car set,
    // `car..freight` the freight set and `freight..combination` the combination set, empty when it
    // is the freight set (`PARK-49`); with `footprint`, `combination..outer` the parts' outer
    // rings and the rest their solids.
    boxes: u32,
    car: u32,
    freight: u32,
    combination: u32,
    outer: u32,
    classes: bool,
    footprint: bool,
}

/// Asset-local walls, `[x, z]`, each polygon wound positively.
pub(crate) type AssetWalls = Walls<[f32; 2]>;

impl<P: Copy> Walls<P> {
    /// The parts' plan boxes. O(1) each.
    pub(crate) fn boxes(&self) -> impl Iterator<Item = &[P]> + Clone {
        self.pool.polygons(0..self.boxes as usize)
    }

    /// The walls the vehicle class of index `class` (`ProofClass as usize`) meets. O(1) each.
    pub(crate) fn class(&self, class: usize) -> impl Iterator<Item = &[P]> + Clone {
        let range = match (self.classes, class) {
            (false, _) => 0..self.boxes as usize,
            (true, 0) => self.boxes as usize..self.car as usize,
            (true, 2) if self.combination > self.freight => {
                self.freight as usize..self.combination as usize
            }
            (true, _) => self.car as usize..self.freight as usize,
        };
        self.pool.polygons(range)
    }

    /// Whether a part has a footprint, so the yard's walls are not the boxes.
    pub(crate) fn has_footprint(&self) -> bool {
        self.footprint
    }

    /// The parts' outer walls, each footprint's ring 0, uncut by passages: what plants and
    /// hedges keep [`PLANT_WALL_CLEARANCE_M`] off inside the boxes. None without a footprint.
    /// O(1) each.
    pub(crate) fn outer_rings(&self) -> impl Iterator<Item = &[P]> + Clone {
        let range = if self.footprint {
            self.combination as usize..self.outer as usize
        } else {
            0..0
        };
        self.pool.polygons(range)
    }

    /// The parts' solids, uncut by passages: each footprint's further rings and the box of each
    /// part without one; the boxes when no part has a footprint. O(1) each.
    pub(crate) fn solids(&self) -> impl Iterator<Item = &[P]> + Clone {
        let range = if self.footprint {
            self.outer as usize..self.pool.len()
        } else {
            0..self.boxes as usize
        };
        self.pool.polygons(range)
    }

    /// The yard's walls, what the paving's kerbs stop at: the outer rings and the solids, the
    /// boxes when no part has a footprint. O(1) each.
    pub(crate) fn yard(&self) -> impl Iterator<Item = &[P]> + Clone {
        self.outer_rings().chain(self.solids())
    }

    /// The same walls through `f`, each polygon's points from its first point in the opposite
    /// order (`[p0, pn-1, ..., p1]`): a placed site keeps its walls clockwise, the order its
    /// rectangles always had, so their overlap and crossing tests keep their bits. O(points),
    /// two allocations.
    pub fn placed<Q: Copy>(&self, f: impl Fn(P) -> Q) -> Walls<Q> {
        let mut points = Vec::with_capacity(self.pool.points.len());
        for polygon in self.pool.polygons(0..self.pool.len()) {
            if let Some((&first, rest)) = polygon.split_first() {
                points.push(f(first));
                points.extend(rest.iter().rev().map(|&p| f(p)));
            }
        }
        Walls {
            pool: WallPool {
                points,
                ends: self.pool.ends.clone(),
            },
            boxes: self.boxes,
            car: self.car,
            freight: self.freight,
            combination: self.combination,
            outer: self.outer,
            classes: self.classes,
            footprint: self.footprint,
        }
    }

    /// Walls of the given boxes alone (tests that place no asset).
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_boxes<'a>(boxes: impl IntoIterator<Item = &'a [P]>) -> Self
    where
        P: 'a,
    {
        let mut pool = WallPool {
            points: Vec::new(),
            ends: Vec::new(),
        };
        for polygon in boxes {
            pool.push(polygon.iter().copied());
        }
        let boxes = pool.len() as u32;
        Self {
            pool,
            boxes,
            car: boxes,
            freight: boxes,
            combination: boxes,
            outer: boxes,
            classes: false,
            footprint: false,
        }
    }
}

/// The walls of `parts` for the vehicle classes of `clear_heights` (`ProofClass` order) and, when
/// a part has a footprint, the yard's; `None` when no part has a box (no imported bounds, or
/// ground dressing only). O(parts × (P² + overlay)) for P passages of a part, once per asset.
pub(crate) fn asset_walls(parts: &[MeshPart], clear_heights: [f32; 3]) -> Option<AssetWalls> {
    let mut pool = WallPool::default();
    for part in parts {
        if let Some(rect) = structure_footprint(part) {
            pool.push(rect_corners(rect));
        }
    }
    let boxes = pool.len() as u32;
    if boxes == 0 {
        return None;
    }
    let classes = parts
        .iter()
        .any(|part| !part.passages.is_empty() || !part.footprint.is_empty());
    let mut class_walls = |height: f32| {
        for part in parts.iter().filter(|_| classes) {
            part_walls(part, height, &mut pool);
        }
        pool.len() as u32
    };
    let [car_height, freight_height, combination_height] = clear_heights;
    let car = class_walls(car_height);
    let freight = class_walls(freight_height);
    // The two trucks meet the same walls unless a passage opens for one of them alone.
    let differs = (parts.iter().flat_map(|part| &part.passages))
        .any(|p| (p.clear_height_m >= freight_height) != (p.clear_height_m >= combination_height));
    let combination = if differs { class_walls(combination_height) } else { freight };
    let footprint = parts
        .iter()
        .any(|part| !part.footprint.is_empty() && structure_footprint(part).is_some());
    let mut outer = combination;
    if footprint {
        let walled = || parts.iter().filter(|part| structure_footprint(part).is_some());
        for part in walled() {
            if let Some(ring) = footprint_rings(part).into_iter().next() {
                pool.push(ring.into_iter().map(|p| p.map(|v| v as f32)));
            }
        }
        outer = pool.len() as u32;
        for part in walled() {
            match (part.footprint.is_empty(), structure_footprint(part)) {
                (true, Some(rect)) => pool.push(rect_corners(rect)),
                _ => {
                    for ring in footprint_rings(part).into_iter().skip(1) {
                        pool.push(ring.into_iter().map(|p| p.map(|v| v as f32)));
                    }
                }
            }
        }
    }
    Some(Walls {
        pool,
        boxes,
        car,
        freight,
        combination,
        outer,
        classes,
        footprint,
    })
}

/// A part's walls for a class of `clear_height`, asset-local, each wound positively, appended to
/// `out`: its footprint rings, or its plan box, less every passage at least that high (with the
/// passage's eaves margins). A box keeps the rectangle cut of `PARK-19` (at most four pieces per
/// cut); a footprint is cut through the polygon overlay, and a hole a cut leaves inside a ring is
/// split away along a line through it, so every wall is one simple polygon. Nothing for a part
/// without a box. O(P²) for a box with P passages; O(overlay) for a footprint.
pub(crate) fn part_walls(part: &MeshPart, clear_height: f32, out: &mut WallPool<[f32; 2]>) {
    if structure_footprint(part).is_none() {
        return;
    }
    if part.footprint.is_empty() {
        let mut rects = Vec::new();
        class_structure_footprints(part, clear_height, &mut rects);
        for rect in rects {
            out.push(rect_corners(rect));
        }
        return;
    }
    let rings = footprint_rings(part);
    let cuts: Vec<Vec<[f64; 2]>> = part
        .passages
        .iter()
        .filter(|p| p.clear_height_m >= clear_height)
        .filter_map(|p| passage_rectangle(part, p, true))
        .map(|rect| rect_corners(rect).iter().map(|p| p.map(f64::from)).collect())
        .collect();
    if cuts.is_empty() {
        for ring in rings {
            out.push(ring.into_iter().map(|p| p.map(|v| v as f32)));
        }
        return;
    }
    for shape in rings.overlay(&cuts, OverlayRule::Difference, FillRule::NonZero) {
        push_shape(shape, out, 0);
    }
}

/// The part's footprint rings through its transform, asset-local `[x, z]`. O(points).
pub(crate) fn footprint_rings(part: &MeshPart) -> Vec<Vec<[f64; 2]>> {
    let transform = part.local_transform();
    part.footprint
        .iter()
        .map(|ring| {
            ring.iter()
                .map(|&[x, z]| {
                    let p = transform.transform_point3(glam::Vec3::new(x, 0.0, z));
                    [f64::from(p.x), f64::from(p.z)]
                })
                .collect()
        })
        .collect()
}

// A rectangle's corners wound positively: `[min, max]` as (min x, min z), (max x, min z), (max x,
// max z), (min x, max z).
fn rect_corners([a, b]: [[f32; 2]; 2]) -> [[f32; 2]; 4] {
    [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]]
}

fn twice_area(ring: &[[f64; 2]]) -> f64 {
    (0..ring.len())
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

// One overlay shape (its outer contour, then its holes) as simple polygons: the outer contour
// when it has no hole; else the shape split along the line `x = c` through its first hole's
// middle, each half in turn, which opens that hole onto both halves' outlines.
fn push_shape(shape: Vec<Vec<[f64; 2]>>, out: &mut WallPool<[f32; 2]>, depth: u32) {
    let Some(outer) = shape.first() else {
        return;
    };
    if shape.len() == 1 || depth >= MAX_HOLE_SPLITS {
        let mut ring: Vec<[f32; 2]> = outer.iter().map(|p| p.map(|v| v as f32)).collect();
        if twice_area(outer) < 0.0 {
            ring.reverse();
        }
        if ring.len() >= 3 {
            out.push(ring);
        }
        return;
    }
    let x_range = |ring: &[[f64; 2]]| {
        ring.iter()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], p| [lo.min(p[0]), hi.max(p[0])])
    };
    let [hole_lo, hole_hi] = x_range(&shape[1]);
    let cut = (hole_lo + hole_hi) * 0.5;
    let [lo, hi] = x_range(outer);
    let (z_lo, z_hi) = outer.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
        (lo.min(p[1]), hi.max(p[1]))
    });
    for [x0, x1] in [[lo - 1.0, cut], [cut, hi + 1.0]] {
        let half = vec![vec![
            [x0, z_lo - 1.0],
            [x1, z_lo - 1.0],
            [x1, z_hi + 1.0],
            [x0, z_hi + 1.0],
        ]];
        for piece in shape.overlay(&half, OverlayRule::Intersect, FillRule::NonZero) {
            push_shape(piece, out, depth + 1);
        }
    }
}

/// A footprint's own rules, needing no bounds: at most [`FOOTPRINT_MAX_RINGS`] rings, each a
/// simple ring of 3 to [`FOOTPRINT_MAX_POINTS`] finite points wound positively in `[x, z]`.
/// O(rings × points²).
pub(crate) fn check_footprint_shape(part: &MeshPart) -> Result<(), String> {
    if part.footprint.len() > FOOTPRINT_MAX_RINGS {
        return Err(format!(
            "mesh part '{}' footprint has {} rings, more than {FOOTPRINT_MAX_RINGS}",
            part.name,
            part.footprint.len()
        ));
    }
    for (index, ring) in part.footprint.iter().enumerate() {
        let fail = |problem: &str| {
            Err(format!(
                "mesh part '{}' footprint ring {index} {problem}",
                part.name
            ))
        };
        if !(3..=FOOTPRINT_MAX_POINTS).contains(&ring.len()) {
            return fail(&format!("needs 3 to {FOOTPRINT_MAX_POINTS} points"));
        }
        if !super::geometry::is_valid(ring) {
            return fail("must be one simple polygon of finite points");
        }
        if super::geometry::signed_area(ring) <= 0.0 {
            return fail("must wind with positive area in [x, z]");
        }
    }
    Ok(())
}

/// Refuses a footprint point outside its part's imported bounds by more than
/// [`FOOTPRINT_BOUNDS_TOLERANCE_M`] (part-local, the bounds' own frame), so walls only shrink
/// against the box: run once the part's bounds are imported, as a pack load does. O(points).
pub fn check_footprint_in_bounds(part: &MeshPart) -> Result<(), String> {
    let Some([min, max]) = part.imported_bounds else {
        return Ok(());
    };
    let tolerance = FOOTPRINT_BOUNDS_TOLERANCE_M;
    for (index, ring) in part.footprint.iter().enumerate() {
        if let Some([x, z]) = ring.iter().copied().find(|&[x, z]| {
            x < min[0] - tolerance
                || x > max[0] + tolerance
                || z < min[2] - tolerance
                || z > max[2] + tolerance
        }) {
            return Err(format!(
                "mesh part '{}' footprint ring {index} leaves the part's bounds by more than {tolerance} m at ({x}, {z})",
                part.name
            ));
        }
    }
    Ok(())
}

/// Whether passage `index` of `part` cuts none of the part's footprint (`BUILD-06`): its
/// rectangle, without the eaves margins, shares no area with any ring, so a lane through open
/// ground inside the ring (a drive-through) still cuts. `false` for a part without a footprint or
/// bounds. O(overlay).
pub(crate) fn passage_cuts_no_wall(part: &MeshPart, index: usize) -> bool {
    if part.footprint.is_empty() || part.imported_bounds.is_none() {
        return false;
    }
    let Some(rect) = part
        .passages
        .get(index)
        .and_then(|passage| passage_rectangle(part, passage, false))
    else {
        return false;
    };
    let cut: Vec<Vec<[f64; 2]>> = vec![rect_corners(rect).iter().map(|p| p.map(f64::from)).collect()];
    let shared: f64 = footprint_rings(part)
        .overlay(&cut, OverlayRule::Intersect, FillRule::NonZero)
        .iter()
        .flatten()
        .map(|contour| twice_area(contour) * 0.5)
        .sum();
    shared.abs() <= 1e-6
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::asset::Passage;

    // A 10 m by 14 m part at the origin, its box x -5..5, z -2..12.
    fn part(footprint: Vec<Vec<[f32; 2]>>) -> MeshPart {
        let mut part = MeshPart::single_lod0("hall", "hall.glb");
        part.imported_bounds = Some([[-5.0, 0.0, -2.0], [5.0, 6.0, 12.0]]);
        part.footprint = footprint;
        part
    }

    fn lane(position: [f32; 3], width_m: f32, length_m: f32, through: bool) -> Passage {
        Passage {
            name: "lane".into(),
            position,
            forward: [0.0, 0.0, -1.0],
            width_m,
            length_m,
            clear_height_m: 4.5,
            through,
        }
    }

    fn area(polygon: &[[f32; 2]]) -> f64 {
        let ring: Vec<[f64; 2]> = polygon.iter().map(|p| p.map(f64::from)).collect();
        twice_area(&ring) * 0.5
    }

    fn walls_of(part: &MeshPart, clear_height: f32) -> Vec<Vec<[f32; 2]>> {
        let mut pool = WallPool::default();
        part_walls(part, clear_height, &mut pool);
        pool.polygons(0..pool.len()).map(<[_]>::to_vec).collect()
    }

    #[test]
    fn a_part_without_the_key_keeps_its_box_and_its_rectangle_cuts() {
        let mut box_part = part(Vec::new());
        assert_eq!(walls_of(&box_part, 0.0), vec![vec![[-5.0, -2.0], [5.0, -2.0], [5.0, 12.0], [-5.0, 12.0]]]);
        let walls = asset_walls(std::slice::from_ref(&box_part), [2.0, 4.0, 4.5]).unwrap();
        assert!(!walls.classes, "no passage, no footprint: every class meets the box");
        assert_eq!(walls.class(1).collect::<Vec<_>>(), walls.boxes().collect::<Vec<_>>());
        // With a passage the pieces are `PARK-19`'s rectangles, corner for corner.
        box_part.passages.push(lane([0.0, 0.0, 12.0], 4.0, 14.0, true));
        let mut rects = Vec::new();
        class_structure_footprints(&box_part, 2.0, &mut rects);
        let expected: Vec<Vec<[f32; 2]>> = rects.into_iter().map(|r| rect_corners(r).to_vec()).collect();
        assert_eq!(walls_of(&box_part, 2.0), expected);
        assert!(asset_walls(&[MeshPart::single_lod0("no bounds", "x.glb")], [2.0, 4.0, 4.5]).is_none());
    }

    #[test]
    fn a_footprint_is_the_wall_and_a_second_ring_is_a_solid() {
        // An L: the box less its north-east quarter, and a pillar ring there.
        let l = vec![[-5.0, -2.0], [5.0, -2.0], [5.0, 5.0], [0.0, 5.0], [0.0, 12.0], [-5.0, 12.0]];
        let pillar = vec![[3.0, 9.0], [3.5, 9.0], [3.5, 9.5], [3.0, 9.5]];
        let part = part(vec![l.clone(), pillar.clone()]);
        assert_eq!(walls_of(&part, 0.0), vec![l, pillar]);
        let walls = asset_walls(std::slice::from_ref(&part), [2.0, 4.0, 4.5]).unwrap();
        assert!(walls.classes);
        assert_eq!(walls.boxes().count(), 1, "the box stays for plants, kerbs and the road rule");
        assert_eq!(walls.class(0).count(), 2);
        // Placed, each wall keeps its first point and turns clockwise.
        let placed = walls.placed(|p| p);
        assert_eq!(placed.class(0).next().unwrap()[..2], [[-5.0, -2.0], [-5.0, 12.0]]);
    }

    #[test]
    fn a_passage_through_a_polygon_opens_it_and_a_blind_one_inside_splits_the_hole() {
        // A chamfered hall; a 4 m lane straight through it along -z.
        let hall = vec![[-5.0, -2.0], [5.0, -2.0], [5.0, 9.0], [2.0, 12.0], [-5.0, 12.0]];
        let mut through = part(vec![hall.clone()]);
        through.passages.push(lane([0.0, 0.0, 12.0], 4.0, 14.0, true));
        let walls = walls_of(&through, 2.0);
        assert_eq!(walls.len(), 2, "{walls:?}");
        let total: f64 = walls.iter().map(|w| area(w)).sum();
        assert!((area(&hall) - 4.0 * 14.0 - total).abs() < 1e-3, "{total}");
        assert!(walls.iter().all(|w| area(w) > 0.0));
        // Too low for a truck: freight meets the whole hall.
        assert_eq!(walls_of(&through, 5.0), vec![hall.clone()]);
        // A short bay inside the hall that reaches no outline leaves a hole: split away, two
        // simple walls of the same area.
        let mut blind = part(vec![hall.clone()]);
        blind.passages.push(lane([0.0, 0.0, 8.0], 2.0, 3.0, false));
        let walls = walls_of(&blind, 2.0);
        assert!(walls.len() >= 2, "{walls:?}");
        let total: f64 = walls.iter().map(|w| area(w)).sum();
        // The cut runs its eaves margin of 1 m in front of the mouth: 2 m by 4 m.
        assert!((area(&hall) - 8.0 - total).abs() < 1e-3, "{total}");
    }

    #[test]
    fn a_footprint_must_keep_inside_its_box_and_its_own_rules() {
        let inside = part(vec![vec![[-5.005, -2.0], [5.0, -2.0], [5.0, 12.0], [-5.0, 12.0]]]);
        assert!(check_footprint_shape(&inside).is_ok() && check_footprint_in_bounds(&inside).is_ok());
        let outside = part(vec![vec![[-5.02, -2.0], [5.0, -2.0], [5.0, 12.0], [-5.0, 12.0]]]);
        let error = check_footprint_in_bounds(&outside).unwrap_err();
        assert!(error.contains("leaves the part's bounds"), "{error}");
        let clockwise = part(vec![vec![[-5.0, -2.0], [-5.0, 12.0], [5.0, 12.0], [5.0, -2.0]]]);
        assert!(check_footprint_shape(&clockwise).unwrap_err().contains("positive area"));
        let bow_tie = part(vec![vec![[-5.0, -2.0], [5.0, 12.0], [5.0, -2.0], [-5.0, 12.0]]]);
        assert!(check_footprint_shape(&bow_tie).is_err());
        assert!(check_footprint_shape(&part(vec![vec![[0.0, 0.0], [1.0, 0.0]]])).is_err());
    }

    #[test]
    fn a_passage_through_open_ground_cuts_no_wall_unless_the_ring_holds_it() {
        // The hall's footprint stops at z 5; the lane runs in from the north over the lawn.
        let mut hall = part(vec![vec![[-5.0, -2.0], [5.0, -2.0], [5.0, 5.0], [-5.0, 5.0]]]);
        hall.passages.push(lane([0.0, 0.0, 12.0], 4.0, 6.0, false));
        assert!(passage_cuts_no_wall(&hall, 0));
        // A drive-through lane inside the ring is open ground the ring holds: it cuts.
        hall.passages[0].length_m = 14.0;
        assert!(!passage_cuts_no_wall(&hall, 0));
        // A box part never gets the note.
        let mut box_part = part(Vec::new());
        box_part.passages.push(lane([0.0, 0.0, 12.0], 4.0, 6.0, false));
        assert!(!passage_cuts_no_wall(&box_part, 0));
    }

    // `BUILD-06` F3, item 3: the yard's walls of the three multi-part Kuopio shapes. Each part
    // brings its outer ring (kept the plant clearance off) and its solids, transformed by its
    // own place; a part without a footprint (the power plant's boundary walls) is a solid box.
    #[test]
    fn the_yard_walls_of_multi_part_assets_follow_each_part() {
        let at = |mut part: MeshPart, position: [f32; 3], yaw: f32| {
            part.position = position;
            part.rotation_degrees = [0.0, yaw, 0.0];
            part
        };
        let ring = |x0: f32, z0: f32, x1: f32, z1: f32| vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
        let outer = |walls: &AssetWalls| walls.outer_rings().map(<[_]>::to_vec).collect::<Vec<_>>();
        let solids = |walls: &AssetWalls| walls.solids().map(<[_]>::to_vec).collect::<Vec<_>>();

        // The farm: a barn and a dryer with a detached bin (a second ring) beside it.
        let barn = at(part(vec![ring(-5.0, -2.0, 5.0, 12.0)]), [-10.0, 0.0, 0.0], 0.0);
        let dryer = at(part(vec![ring(-5.0, -2.0, 0.0, 3.0), ring(2.0, 8.0, 4.0, 10.0)]), [10.0, 0.0, 0.0], 0.0);
        let farm = asset_walls(&[barn, dryer], [2.0, 4.0, 4.5]).unwrap();
        assert!(farm.has_footprint());
        assert_eq!(outer(&farm), vec![ring(-15.0, -2.0, -5.0, 12.0), ring(5.0, -2.0, 10.0, 3.0)]);
        assert_eq!(solids(&farm), vec![ring(12.0, 8.0, 14.0, 10.0)]);

        // The mine: a shed turned a quarter; its ring turns with it (asset-local).
        let shed = at(part(vec![ring(-5.0, -2.0, 5.0, 2.0)]), [0.0, 0.0, 0.0], 90.0);
        let mine = asset_walls(&[shed], [2.0, 4.0, 4.5]).unwrap();
        let turned = &outer(&mine)[0];
        for corner in [[-2.0, 5.0], [2.0, 5.0], [2.0, -5.0], [-2.0, -5.0]] {
            assert!(turned.iter().any(|p| (p[0] - corner[0]).abs() < 1e-4 && (p[1] - corner[1]).abs() < 1e-4), "{turned:?}");
        }

        // The power plant: a hall with a footprint and a boundary wall run that keeps its box,
        // a solid: kerbs stop at both, plants keep the clearance only off the hall.
        let hall = part(vec![ring(-5.0, -2.0, 5.0, 8.0)]);
        let mut wall_run = MeshPart::single_lod0("tiilimuuri_run_10m", "run.glb");
        wall_run.imported_bounds = Some([[-5.0, 0.0, -0.1], [5.0, 2.0, 0.1]]);
        let wall_run = at(wall_run, [0.0, 0.0, 20.0], 0.0);
        let plant = asset_walls(&[hall, wall_run], [2.0, 4.0, 4.5]).unwrap();
        assert_eq!(outer(&plant), vec![ring(-5.0, -2.0, 5.0, 8.0)]);
        assert_eq!(solids(&plant), vec![ring(-5.0, 19.9, 5.0, 20.1)]);
        assert_eq!(plant.yard().count(), 2);
        // Without a footprint anywhere the yard's walls are the boxes, as before.
        let boxes = asset_walls(&[part(Vec::new())], [2.0, 4.0, 4.5]).unwrap();
        assert!(!boxes.has_footprint() && boxes.outer_rings().count() == 0);
        assert_eq!(boxes.solids().collect::<Vec<_>>(), boxes.boxes().collect::<Vec<_>>());
    }
}

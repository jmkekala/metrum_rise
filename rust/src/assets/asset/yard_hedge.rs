// SPDX-License-Identifier: GPL-3.0-or-later

//! Yard hedge contract for building assets and the hedge rows it plans inside the lot.
//!
//! The plan is pure lot geometry in asset-local metres, so the asset editor previews exactly the
//! rows a spawned building lays; the simulation only transforms them into the world.

use serde::Deserialize;

/// Which clipped hedge a building's yard is lined with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YardHedgeKind {
    /// Cotoneaster, 0.9 m tall.
    Low,
    /// Currant, 1.4 m tall.
    Medium,
    /// Spruce, 1.9 m tall.
    Tall,
}

impl YardHedgeKind {
    /// Parses the manifest and editor spelling; `None` for anything else, including `"none"`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "tall" => Some(Self::Tall),
            _ => None,
        }
    }

    /// Manifest and editor spelling.
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::Tall => "tall",
        }
    }

    /// Index of this hedge among the low, medium and tall modules.
    pub fn index(self) -> usize {
        self as usize
    }
}

/// One side of a building lot, named as seen from the street looking at the building.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LotEdge {
    /// The street side.
    Front,
    /// The side away from the street.
    Back,
    /// The left side as seen from the street.
    Left,
    /// The right side as seen from the street.
    Right,
}

impl LotEdge {
    /// Every edge, in manifest order.
    pub const ALL: [Self; 4] = [Self::Front, Self::Back, Self::Left, Self::Right];

    /// Parses the manifest and editor spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|edge| edge.name() == name)
    }

    /// Manifest and editor spelling.
    pub fn name(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::Back => "back",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// Authored yard hedge of a building asset (`[building.yard_hedge]`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YardHedge {
    /// Hedge the lot is lined with.
    pub hedge: YardHedgeKind,
    /// Lot edges that carry it; all four when omitted.
    #[serde(default = "all_edges")]
    pub edges: Vec<LotEdge>,
}

fn all_edges() -> Vec<LotEdge> {
    LotEdge::ALL.to_vec()
}

/// The lot a yard hedge is planned in, in asset-local metres: the lot is the rectangle
/// `[-half_width_m, half_width_m] x [-half_depth_m, half_depth_m]` in local X and Z.
pub struct YardLot<'a> {
    /// Half the lot along local X.
    pub half_width_m: f32,
    /// Half the lot along local Z.
    pub half_depth_m: f32,
    /// Asset-local frontage direction (X, Z); snapped to the nearest lot axis.
    pub frontage: [f32; 2],
    /// Authored yard surfaces (driveways, walkways), local `[x, z]` polygons.
    pub surfaces: &'a [Vec<[f32; 2]>],
    /// Main entrance position (local X, Z), which keeps a walkway gap in the front row.
    pub entrance: Option<[f32; 2]>,
    /// The building's walls: each mesh part's plan box as a local `[min, max]` rectangle in
    /// X and Z. A row keeps off them as off a surface, which is also where the game refuses a
    /// plant, so a planned row is never cut in the world.
    pub structures: &'a [[[f32; 2]; 2]],
    /// Where a part has a footprint (`BUILD-06` F3), the parts' outer walls (each footprint's
    /// ring 0, local `[x, z]`): inside the boxes a row keeps
    /// [`super::walls::PLANT_WALL_CLEARANCE_M`] more off them, as the game's plants do. Empty
    /// when no part has a footprint: the boxes are the walls.
    pub outer_rings: &'a [&'a [[f32; 2]]],
    /// With `outer_rings`, the parts' solids: the further footprint rings and the box of each
    /// part without a footprint. Rows keep off them as off a surface.
    pub solids: &'a [&'a [[f32; 2]]],
    /// The lot's edges other than the front that border a road too (`ZONE-16`): a corner lot's
    /// street side. Their rows stand `FRONT_INSET_M` inside the lot like the front row, clear of
    /// that road's sidewalk. Empty in the asset editor, which has no roads.
    pub street_edges: &'a [LotEdge],
}

impl YardLot<'_> {
    // The frontage snapped to a lot axis, the right-hand side as seen from the street, and the
    // half extents along each.
    fn frame(&self) -> ([f32; 2], [f32; 2], f32, f32) {
        let front = if self.frontage[0].abs() > self.frontage[1].abs() {
            [self.frontage[0].signum(), 0.0]
        } else {
            [0.0, if self.frontage[1] < 0.0 { -1.0 } else { 1.0 }]
        };
        let right = [front[1], -front[0]];
        let half =
            |axis: [f32; 2]| axis[0].abs() * self.half_width_m + axis[1].abs() * self.half_depth_m;
        (front, right, half(front), half(right))
    }

    // Whether `p` lies on the building's walls or within `clear` of them: the boxes, or, with a
    // footprint, the solids and, inside the boxes' reach, the outer walls' clearance strip.
    fn near_walls(&self, p: [f32; 2], clear: f32) -> bool {
        let near_box = || {
            self.structures
                .iter()
                .any(|&[a, b]| near_polygon(p, &[a, [a[0], b[1]], b, [b[0], a[1]]], clear))
        };
        if self.outer_rings.is_empty() && self.solids.is_empty() {
            return near_box();
        }
        let ring_clear = super::walls::PLANT_WALL_CLEARANCE_M + clear;
        self.solids
            .iter()
            .any(|solid| near_polygon(p, solid, clear))
            || (self
                .outer_rings
                .iter()
                .any(|ring| near_polygon(p, ring, ring_clear))
                && near_box())
    }

    /// Whether the asset-local point `p` lies on a yard surface or the building's walls, or
    /// within 0.6 m of them (`SURFACE_CLEAR_M`): where a hedge row is cut. `O(V)` for the
    /// surfaces' and walls' `V` vertices; reads neither the lot's size nor its frontage.
    pub fn near_paving_or_walls(&self, p: [f32; 2]) -> bool {
        self.surfaces
            .iter()
            .any(|polygon| near_polygon(p, polygon, SURFACE_CLEAR_M))
            || self.near_walls(p, SURFACE_CLEAR_M)
    }

    // Whether `edge` borders a road: the front, or one of `street_edges`.
    fn on_street(&self, edge: LotEdge) -> bool {
        edge == LotEdge::Front || self.street_edges.contains(&edge)
    }

    // How far inside its lot line the row of `edge` stands.
    fn inset(&self, edge: LotEdge) -> f32 {
        if self.on_street(edge) {
            FRONT_INSET_M
        } else {
            0.0
        }
    }

    /// The strip just outside lot edge `edge`, `depth` deep and kept `trim` clear of each of the
    /// edge's corners, as four asset-local `[x, z]` corners: where a road along that lot line
    /// lies. Trimmed past the corners' rounding, a road met only round a corner is not along it.
    pub fn outside_strip(&self, edge: LotEdge, depth: f32, trim: f32) -> [[f32; 2]; 4] {
        let (front, right, along_front, across) = self.frame();
        let at = |f: f32, r: f32| [front[0] * f + right[0] * r, front[1] * f + right[1] * r];
        // (f range, r range) of the strip.
        let ((f0, f1), (r0, r1)) = match edge {
            LotEdge::Front => (
                (along_front, along_front + depth),
                (trim - across, across - trim),
            ),
            LotEdge::Back => (
                (-along_front - depth, -along_front),
                (trim - across, across - trim),
            ),
            LotEdge::Left => (
                (trim - along_front, along_front - trim),
                (-across - depth, -across),
            ),
            LotEdge::Right => (
                (trim - along_front, along_front - trim),
                (across, across + depth),
            ),
        };
        [at(f0, r0), at(f1, r0), at(f1, r1), at(f0, r1)]
    }
}

/// Mesh parts no taller than this are ground dressing (paint, kerbs): cars and hedges may
/// cross them. The asset editor reads it through the same Rust (`BUILD-06` F3).
pub const GROUND_DRESSING_MAX_HEIGHT_M: f32 = 0.15;

/// The local `[min, max]` X/Z rectangle a mesh part's imported `[min, max]` bounds cover once
/// the part's own transform places them; what [`YardLot::structures`] takes. `None` for ground
/// dressing, which blocks nothing.
pub fn structure_footprint(part: &super::MeshPart) -> Option<[[f32; 2]; 2]> {
    let [min, max] = part.imported_bounds?;
    if (max[1] - min[1]) * part.scale <= GROUND_DRESSING_MAX_HEIGHT_M {
        return None;
    }
    plan_rectangle(part)
}

// The local `[min, max]` X/Z rectangle of a part's imported bounds at ground level, dressing
// included; `None` without bounds. O(1).
pub(crate) fn plan_rectangle(part: &super::MeshPart) -> Option<[[f32; 2]; 2]> {
    let [min, max] = part.imported_bounds?;
    let transform = part.local_transform();
    let mut rect = [[f32::INFINITY; 2], [f32::NEG_INFINITY; 2]];
    for (x, z) in [
        (min[0], min[2]),
        (min[0], max[2]),
        (max[0], max[2]),
        (max[0], min[2]),
    ] {
        let p = transform.transform_point3(glam::Vec3::new(x, 0.0, z));
        rect[0] = [rect[0][0].min(p.x), rect[0][1].min(p.z)];
        rect[1] = [rect[1][0].max(p.x), rect[1][1].max(p.z)];
    }
    Some(rect)
}

/// One straight hedge row in asset-local metres. `join_from` and `join_to` say whether that end
/// lies on a lot corner, where it may join the hedge it meets; an end cut by a gap stays square.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct YardHedgeRow {
    /// Start of the row.
    pub from: [f32; 2],
    /// End of the row.
    pub to: [f32; 2],
    /// Whether the start may join a hedge it meets.
    pub join_from: bool,
    /// Whether the end may join a hedge it meets.
    pub join_to: bool,
}

/// How far the front row stands inside the lot, clear of the sidewalk at the lot line.
pub const FRONT_INSET_M: f32 = 0.75;
// Spacing of the clearance samples along a row.
const SAMPLE_M: f32 = 0.25;
// Clearance a hedge keeps from a yard surface it would otherwise grow across: half the widest
// hedge and a little more, so the gap reads as a gap and not as a hedge clipping the paving.
const SURFACE_CLEAR_M: f32 = 0.6;
// Half the walkway gap the front row leaves in front of the main entrance.
const ENTRANCE_GAP_HALF_M: f32 = 0.8;
// Shortest piece of hedge worth laying between two gaps.
const MIN_PIECE_M: f32 = 1.0;

/// Plans the hedge rows of `edges` in `lot`. Front and back rows run across the lot and the
/// side rows from the back row's line to the front row's, all on the lot line except the rows
/// on a street side, the front and `street_edges`, which stand `FRONT_INSET_M` inside it; side
/// and back rows on the lot line are where a neighbour's hedge stands too, so adjoining lots
/// share them. Every row is cut where it would cross a yard surface or the building's walls, and
/// the front row also in front of the entrance. Two street rows meeting at a corner (a corner
/// lot's, `ZONE-16`) end square without joining: a joined corner would reach into the
/// sidewalk's rounding there. O((L / SAMPLE_M) * V) for row length L and V surface and wall
/// vertices.
pub fn plan_yard_hedge(lot: &YardLot<'_>, edges: &[LotEdge]) -> Vec<YardHedgeRow> {
    let (front, right, along_front, across) = lot.frame();
    // The lines the rows stand on: front and back across the frontage axis, left and right
    // across the side axis.
    let front_line = along_front - lot.inset(LotEdge::Front);
    let back_line = lot.inset(LotEdge::Back) - along_front;
    let left_line = lot.inset(LotEdge::Left) - across;
    let right_line = across - lot.inset(LotEdge::Right);
    let at = |f: f32, r: f32| [front[0] * f + right[0] * r, front[1] * f + right[1] * r];
    // Whether the row ends at the corner of `a` and `b` may join: not between two streets.
    let joins = |a: LotEdge, b: LotEdge| !(lot.on_street(a) && lot.on_street(b));
    // A row's point at an offset along it.
    type RowLine<'a> = Box<dyn Fn(f32) -> [f32; 2] + 'a>;
    let mut rows = Vec::new();
    for &edge in LotEdge::ALL.iter().filter(|edge| edges.contains(edge)) {
        // Each row as (length, offset along it -> point, whether its start and end may join).
        let (length, point, corners): (f32, RowLine<'_>, [bool; 2]) = match edge {
            LotEdge::Front => (
                right_line - left_line,
                Box::new(move |s| at(front_line, s + left_line)),
                [joins(edge, LotEdge::Left), joins(edge, LotEdge::Right)],
            ),
            LotEdge::Back => (
                right_line - left_line,
                Box::new(move |s| at(back_line, s + left_line)),
                [joins(edge, LotEdge::Left), joins(edge, LotEdge::Right)],
            ),
            LotEdge::Left => (
                front_line - back_line,
                Box::new(move |s| at(s + back_line, left_line)),
                [joins(edge, LotEdge::Back), joins(edge, LotEdge::Front)],
            ),
            LotEdge::Right => (
                front_line - back_line,
                Box::new(move |s| at(s + back_line, right_line)),
                [joins(edge, LotEdge::Back), joins(edge, LotEdge::Front)],
            ),
        };
        let entrance_s = (edge == LotEdge::Front)
            .then_some(lot.entrance)
            .flatten()
            .map(|e| e[0] * right[0] + e[1] * right[1] - left_line);
        let blocked = |s: f32| {
            entrance_s.is_some_and(|e| (s - e).abs() < ENTRANCE_GAP_HALF_M)
                || lot.near_paving_or_walls(point(s))
        };
        cut_row(length, blocked, corners, |s0, s1, join_from, join_to| {
            rows.push(YardHedgeRow {
                from: point(s0),
                to: point(s1),
                join_from,
                join_to,
            })
        });
    }
    rows
}

/// Cuts a row `length` metres long where `blocked` (asked at offsets along it, every
/// `SAMPLE_M` (0.25 m) or a little less) says it comes too near paving or walls, and gives each open
/// piece at least `MIN_PIECE_M` long to `piece` as `(start, end, join_from, join_to)`: an end
/// may join only where it is the row's own end and `corners` allows it, never at a cut. The
/// test the authored yard's rows take (`plan_yard_hedge`) and a generated plot's border
/// (`docs/parcels.md` section 21.3, step 8). `O(L / SAMPLE_M)` calls of `blocked`.
pub fn cut_row(
    length: f32,
    blocked: impl Fn(f32) -> bool,
    corners: [bool; 2],
    piece: impl FnMut(f32, f32, bool, bool),
) {
    cut_row_least(length, MIN_PIECE_M, blocked, corners, piece);
}

/// [`cut_row`] keeping every open piece of at least `least` metres: the fence's cut (round
/// P13v) keeps its short pieces for its own rule. `O(L / SAMPLE_M)` calls of `blocked`.
pub fn cut_row_least(
    length: f32,
    least: f32,
    blocked: impl Fn(f32) -> bool,
    corners: [bool; 2],
    mut piece: impl FnMut(f32, f32, bool, bool),
) {
    let samples = (length / SAMPLE_M).round().max(1.0) as usize;
    let mut start: Option<usize> = None;
    for i in 0..=samples + 1 {
        let open = i <= samples && !blocked(length * i as f32 / samples as f32);
        match (open, start) {
            (true, None) => start = Some(i),
            (false, Some(first)) => {
                let (s0, s1) = (
                    length * first as f32 / samples as f32,
                    length * (i - 1) as f32 / samples as f32,
                );
                if s1 - s0 >= least {
                    piece(
                        s0,
                        s1,
                        first == 0 && corners[0],
                        i - 1 == samples && corners[1],
                    );
                }
                start = None;
            }
            _ => {}
        }
    }
}

// Whether `p` lies inside `polygon` or within `clear` of its outline.
fn near_polygon(p: [f32; 2], polygon: &[[f32; 2]], clear: f32) -> bool {
    let mut inside = false;
    let mut near = false;
    for (i, &a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
        {
            inside = !inside;
        }
        let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        let length_sq = ab[0] * ab[0] + ab[1] * ab[1];
        let t = if length_sq > 0.0 {
            ((ap[0] * ab[0] + ap[1] * ab[1]) / length_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (dx, dz) = (ap[0] - ab[0] * t, ap[1] - ab[1] * t);
        near |= dx * dx + dz * dz < clear * clear;
    }
    inside || near
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lot(surfaces: &[Vec<[f32; 2]>], entrance: Option<[f32; 2]>) -> YardLot<'_> {
        YardLot {
            half_width_m: 10.0,
            half_depth_m: 10.0,
            frontage: [0.0, 1.0],
            surfaces,
            entrance,
            structures: &[],
            outer_rings: &[],
            solids: &[],
            street_edges: &[],
        }
    }

    #[test]
    fn an_open_lot_is_lined_on_its_lot_line_with_the_front_row_inset() {
        let rows = plan_yard_hedge(&lot(&[], None), &LotEdge::ALL);
        assert_eq!(rows.len(), 4);
        // Front: across the lot, inset from the street, left to right as seen from the street.
        assert_eq!(rows[0].from, [-10.0, 9.25]);
        assert_eq!(rows[0].to, [10.0, 9.25]);
        // Back on the back lot line; sides from it to the front row's line.
        assert_eq!((rows[1].from[1], rows[1].to[1]), (-10.0, -10.0));
        assert_eq!((rows[2].from, rows[2].to), ([-10.0, -10.0], [-10.0, 9.25]));
        assert_eq!((rows[3].from, rows[3].to), ([10.0, -10.0], [10.0, 9.25]));
        assert!(rows.iter().all(|row| row.join_from && row.join_to));
    }

    #[test]
    fn a_corner_lots_street_side_row_stands_inset_and_its_street_corner_stays_open() {
        // The lot's left side borders a side street (`ZONE-16`).
        let lot = YardLot {
            street_edges: &[LotEdge::Left],
            ..lot(&[], None)
        };
        let rows = plan_yard_hedge(&lot, &LotEdge::ALL);
        assert_eq!(rows.len(), 4);
        // Front and back rows end at the left row's inset line; the left row runs from the
        // back lot line to the front row's line, 0.75 m inside the side street.
        assert_eq!((rows[0].from, rows[0].to), ([-9.25, 9.25], [10.0, 9.25]));
        assert_eq!((rows[1].from, rows[1].to), ([-9.25, -10.0], [10.0, -10.0]));
        assert_eq!((rows[2].from, rows[2].to), ([-9.25, -10.0], [-9.25, 9.25]));
        // Only the corner between the two streets stays open.
        assert_eq!(
            rows.iter()
                .map(|row| (row.join_from, row.join_to))
                .collect::<Vec<_>>(),
            vec![(false, true), (true, true), (true, false), (true, true)]
        );
        // The strip a road along the left lot line would cover, clear of its corners.
        let strip = lot.outside_strip(LotEdge::Left, 0.5, 2.0);
        assert_eq!(
            strip,
            [[-10.5, -8.0], [-10.5, 8.0], [-10.0, 8.0], [-10.0, -8.0]]
        );
    }

    #[test]
    fn the_front_row_opens_for_the_driveway_and_the_entrance() {
        // A driveway from x 2..6 reaching the lot line, and the door at x -4.
        let driveway = vec![vec![[2.0, 3.0], [6.0, 3.0], [6.0, 10.0], [2.0, 10.0]]];
        let rows = plan_yard_hedge(&lot(&driveway, Some([-4.0, 2.0])), &[LotEdge::Front]);
        // Left piece, the piece between door and driveway, and right piece; cut ends do not join.
        assert_eq!(rows.len(), 3, "{rows:?}");
        let xs: Vec<_> = rows.iter().map(|row| (row.from[0], row.to[0])).collect();
        assert_eq!(
            xs,
            vec![(-10.0, -5.0), (-3.0, 1.25), (6.75, 10.0)],
            "{rows:?}"
        );
        assert_eq!(
            rows.iter()
                .map(|row| (row.join_from, row.join_to))
                .collect::<Vec<_>>(),
            vec![(true, false), (false, false), (false, true)]
        );
    }

    #[test]
    fn rows_keep_off_the_walls_of_a_house_reaching_the_back_line() {
        // A house whose eaves reach the back lot line (z -10) between x -5 and 5.
        let walls = [[[-5.0, -10.0], [5.0, 2.0]]];
        let lot = YardLot {
            structures: &walls,
            ..lot(&[], None)
        };
        let rows = plan_yard_hedge(&lot, &[LotEdge::Back]);
        let xs: Vec<_> = rows.iter().map(|row| (row.from[0], row.to[0])).collect();
        assert_eq!(xs, vec![(-10.0, -5.75), (5.75, 10.0)], "{rows:?}");
    }

    #[test]
    fn a_footprint_lets_the_rows_run_along_a_chamfered_corner() {
        // A box reaching to 0.2 m of the right lot line and 0.25 m of the front row, its outer
        // wall chamfered from (9.8, 0) to (0.8, 9) across the front right corner (`BUILD-06`).
        let boxes = [[[-6.0, -5.0], [9.8, 9.0]]];
        let ring: &[[f32; 2]] = &[[-6.0, -5.0], [9.8, -5.0], [9.8, 0.0], [0.8, 9.0], [-6.0, 9.0]];
        let boxed = YardLot { structures: &boxes, ..lot(&[], None) };
        let walled = YardLot { outer_rings: &[ring], ..boxed };
        let piece = |lot: &YardLot<'_>, edge| {
            plan_yard_hedge(lot, &[edge])
                .iter()
                .map(|row| (row.from, row.to))
                .collect::<Vec<_>>()
        };
        // On the box the right row stops short of it and the front row's right end is cut.
        assert_eq!(piece(&boxed, LotEdge::Right).len(), 1);
        assert_eq!(piece(&boxed, LotEdge::Front).len(), 1);
        // On the footprint each gains a piece beside the chamfer, 3.6 m clear of it (3 m of
        // clearance and the rows' 0.6 m), and the chamfer's corner joins them.
        let right = piece(&walled, LotEdge::Right);
        assert_eq!(right.len(), 2, "{right:?}");
        let (from, to) = right[1];
        assert!(from[1] > 4.7 && from[1] < 5.1 && to == [10.0, 9.25], "{right:?}");
        let front = piece(&walled, LotEdge::Front);
        assert_eq!(front.len(), 2, "{front:?}");
        assert!(front[1].0[0] > 5.4 && front[1].0[0] < 5.9 && front[1].1 == [10.0, 9.25], "{front:?}");
    }
}

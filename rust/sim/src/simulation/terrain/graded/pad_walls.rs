// SPDX-License-Identifier: GPL-3.0-or-later

//! Walled pad sides and the exact edge (`TERRAIN-83` round W2a, `docs/terrain.md` "Sites, pads
//! and paving"). Two pads may stand up to 2 m apart in height beyond what their gap grades
//! (round W1), and the grading function puts that step at the lower pad's edge: a pad ignores
//! the cones, and outside it the highest lower bound wins. The lattice cannot show a vertical
//! step, so a pad side the ground beside stands above is drawn exactly:
//!
//! - **Walled sides.** A pad seam (a footprint side, or a ramp's outer ruling) is walled in a
//!   tile where, at some vertex of its part in the tile (its crossings with the lattice lines and
//!   cell diagonals, as the conflict walls take them), the surface just outside stands more than
//!   5 cm (`TERRAIN-82`'s touch allowance) above the seam: the hold of another site's pad or ramp
//!   there, else the highest lower bound of the window's seams, `max(h, L)`. The site's own ramp holds the ground in front of its pad at the
//!   pad's height, so no wall stands across a ramp's attachment. The whole side's part in the
//!   tile is then moved, so the change happens at the pad's corners.
//! - **Marks and moved heights.** Every lattice edge (the two axes and the cell diagonal the
//!   mesh splits along) that crosses a walled side with one end strictly inside the side's region
//!   (its footprint, or its ramp) and the other not marks both ends with that side's row: the
//!   shader moves a marked vertex onto the row's segment, to its nearest point, and the vertex's
//!   delta here is the height there (the seam's on the region side, the wall's top on the other).
//!   Every triangle that straddled the seam then has its three vertices on it: no area. Where a
//!   triangle's marks name two sides meeting at a corner, its marked vertices move to the corner
//!   itself (a row of zero length), which lies on both lines.
//! - **End vertices** (round W2a2). The four points of the lattice cell holding each true end of
//!   a walled side in the tile (a pad's corner, the start of a ramp's side line) move onto that
//!   end, so the mesh has a vertex where the wall ends: a point the end's own site holds takes the
//!   seam's height there, any other the wall's top. Ends within 6 cm share one vertex, the
//!   ramp's (the corner of the pad-and-ramp outline). A point already at an end does not name a
//!   side in the corner rule above. Skipped where a cell point lies on the tile's side or under
//!   a road (counted, `BakeStats::pad_ends_skipped`).
//! - **Tile sides.** A triangle straddling one walled side that keeps an unmoved point on the
//!   tile's side sends its marked points to where the side crosses that tile side: it becomes a
//!   line along the tile side or a vertical triangle in its plane, with no slanted cell in plan.
//!   The lattice edge ends left there are counted (`BakeStats::pad_fallback`). Last, the exact
//!   tile sides (`TERRAIN-85`): the tile-side points about such a crossing (between the `GL2`
//!   lattice points half a `GL0` cell beyond it, not past another pad side's crossing, never a
//!   tile's corner) move along the side to it, each in its class, at every level `GL3`
//!   included, so the vertical triangle closes to the wall's line and the shared border stays
//!   shared (`BakeStats::pad_sides`).
//! - **An end near a tile side** (round W2a3). Where a true end of the side stands more than one
//!   and at most 3 cells from that crossing (`TERRAIN-84`: the corner rule reaches two cells
//!   from a corner), its cell can reach the points beside the tile side: the tile-side rule then
//!   runs first and takes such a triangle's points from the end too, each to the crossing
//!   nearest its point on the tile side. A triangle with a point so taken and one still at that
//!   end sends its third marked point to the end (the end's pad twin moves one point on), at
//!   most four steps. An end on a lattice point whose lower left cell the pad holds is its own
//!   pad twin: through that point a third point moves only where it would stand above the pad.
//!   Counted, `BakeStats::pad_ends_at_side`.
//! - **A strip beside a tile side** (`TERRAIN-84`). A walled side running along a tile side
//!   (within 45 degrees of it) within a cell of it leaves no free point between them: a lattice
//!   edge across it from a tile-side point moves the next pair on instead, the edge's free end
//!   in the tile-side point's class and the next point on in the other, both onto the side
//!   (`BakeStats::pad_strips`). Where the side crosses the tile side, the free point beside the
//!   first tile-side point past the crossing joins the last pair, and the tile-side rule takes
//!   both to the crossing. An end within a cell of a tile side takes its cell one step away
//!   from it, the cell's points beside the tile side in their strip class, and the rule above
//!   at any distance from the crossing. Where both sides of an end cross the tile side (a turned
//!   pad's corner standing into the tile), the triangle with a point at each crossing and one at
//!   the end takes the pad's height, and a bank triangle left at the pad's height about it
//!   moves its nearer free point to that corner on the bank's side. Sides meeting past the
//!   tile's side send each point to its own side's crossing. Unreachable with fixed tile-side
//!   points: a wall through a tile's corner cell (one triangle has all three vertices there).
//! - **Leftovers within the design** (`TERRAIN-87`). A cell diagonal from a tile-side point
//!   whose free end lies past the crossing is no strip pair (that end is the strip's end); the
//!   45 degree test takes the rule along both tile sides within a slack; where a turned corner
//!   stands into the tile with two lattice points or more between its crossings, the triangle
//!   on the exact tile sides' two pad points is the pad's wedge (its third point to the corner);
//!   a point placed at a crossing whose drawn triangles all lie on its pad takes the pad's height.
//! - **Faces.** Along each walled side's part in the tile, through its ends and the moved
//!   vertices on its bank side, a face from the seam's height (with a foot below) to the wall's
//!   top wherever either end stands above the seam, 1 cm in front of the seam on the region's
//!   side, its lower side on its left like a conflict wall's; none shorter than 6 cm (the notch
//!   between two ends that share a vertex). Within the exact tile sides' span of a crossing, and
//!   where a bank point near a corner lies under a folded triangle, the face takes the drawn
//!   bank's height (`TERRAIN-87`), so it meets the terrain where the drawing cannot follow a
//!   bending top.
//!
//! `GL3` draws on the base lattice and keeps today's surface. Pruned, a side is evaluated against
//! the seams whose cone can rise above it at all (`h'_hi - k D > h_lo`), which leaves every
//! `max(h, L)` as it is; the unpruned bake takes every seam and gives the same bits.

use super::grade::{CAP_M, TIE_IN_SLOPE};
use super::portal::PortalWindow;
use super::prune::box_distance;
use super::seams::Seam;
use super::graded_sites::{PadSide, SiteBuffer, polygon_holds};
use super::tile::{Level, TILE_M, TileKey};
use super::walls::{WallFace, clip, crossings, point_at};

/// The material word's step of a pad mark (`TilePayload::texels`): a marked lattice point's word
/// is `8192 (row + 1)` plus `16 (edge + 1) + 8 pad + class` (below 8192: a slot names at most
/// 510 edges). The shader reads `word >> 13` for the row plus one.
pub(super) const MARK_STEP: f32 = 8192.0;
/// The pad rows one slot's marks can name: `row + 1` stays below 2048, so the word stays an
/// integer below `2^24`, exact in `f32`.
pub(super) const PAD_ROW_CAPACITY: usize = 2046;
// How far outside a walled side the hold of a pad or ramp is read, metres: past the footprint
// predicate's 1 mm tolerance, within the millimetres by which a ramp's side line may stand off
// its pad's side. The cones are read at the seam itself.
const OUTSIDE_M: f64 = 0.002;
// A face's foot below the seam, metres, and how far in front of the seam it stands on the
// region's side: the moved vertices' vertical triangles lie in the seam's plane behind it.
const FOOT_M: f64 = 0.1;
const FRONT_M: f64 = 0.01;
// The least step a walled side draws, metres: `TERRAIN-82`'s touch allowance, the 5 cm a road's
// cone may stand above a pad where it touches the sidewalk. A side stepping no more keeps the
// lattice's cell over its edge, as before.
const LEAST_WALL_M: f64 = 0.05;
// Slack on the setter tests' bounds, metres: rounding only keeps more setters.
const SETTER_SLACK_M: f64 = 1.0e-6;
// No row.
const NO_ROW: u32 = u32::MAX;
// How near the sides of a triangle's marks must pass one of their ends to meet there, metres:
// `resolve_ramps` starts a ramp's side line within 5 cm of its pad's corner. Also how near two
// ends share one vertex, and the shortest face drawn.
const MEET_M: f64 = 0.06;
// The cells about a point's own within which a drawn triangle may hold it: a point moves at most
// a cell onto its side, and a corner draws the points of the triangles about it to itself.
const REACH: i64 = 4;
// The tile-side rule near an end (round W2a3), in lattice spacings: a triangle's crossing lies
// within a cell's diagonal of its point on the tile's side, and the corner rule reaches the
// points beside the tile side from an end up to three cells from the crossing (a triangle a cell
// from the end names both its sides through a point equally far from each; `TERRAIN-84`, 2.5 in
// round W2a3). Further, the face from the crossing to the end would miss the true wall's top by
// more than `TERRAIN-83` U5 allows (0.41 m at `GL1` at 3.4 cells on the hillside fixture). An
// end within one cell of the tile side takes the strip rule's cell (`end_vertices`).
const SIDE_REACH: f64 = 1.5;
const END_REACH: f64 = 3.0;
// The strip rule's slack on its 45 degree test, as a share of the side's length (`TERRAIN-87`):
// a lot turned 45 degrees has sides whose `f32` corners leave `|dx|` and `|dz|` a few
// millimetres apart either way, so a strict test chose the rule at one tile side or the other
// by rounding; within the slack (about 0.006 degrees) both tile sides take it.
const STRIP_SLACK: f64 = 1.0e-4;
// The steps an end's pad twin moves on from a tile side: one a cell between the end and the side.
const TWIN_STEPS: usize = 4;
// A triangle's index flag (`PadWallScratch::triangles`): the tile-side rule near an end took it.
const TAKEN: u32 = 1 << 31;

/// The pad walls' counts of one bake (`BakeStats`): moved lattice points, lattice edges across a
/// walled side left at a tile side, triangles whose marks name sides that do not meet, marks
/// dropped past the row capacity, walled sides' ends given a vertex and skipped, ends whose
/// points the tile-side rule took, lattice edges the strip rule drew beside a tile side, and
/// tile-side points moved to a crossing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct PadCounts {
    pub(super) marks: u32,
    pub(super) fallback: u32,
    pub(super) unresolved: u32,
    pub(super) overflow: u32,
    pub(super) ends: u32,
    pub(super) ends_skipped: u32,
    pub(super) ends_at_side: u32,
    pub(super) strips: u32,
    pub(super) sides: u32,
}

/// Reused buffers of [`build_pad_walls`].
#[derive(Default)]
pub(super) struct PadWallScratch {
    sides: Vec<PadSide>,
    walled: Vec<Walled>,
    setters: Vec<u32>,
    params: Vec<f64>,
    region: Vec<[f64; 2]>,
    regions: Vec<[f64; 2]>,
    marks: Vec<Mark>,
    // Triangles with a marked vertex, `2 x lower corner + (0 below the diagonal, 1 above)`.
    triangles: Vec<u32>,
    // Per mark its corner retarget, `NO_ROW` none.
    retargets: Vec<u32>,
    // Per mark the end the tile-side rule took it from, `NO_ROW` none; per end whether it took
    // any, and the mark of the end's own lattice point that is its pad twin (`NO_ROW` none).
    taken: Vec<u32>,
    stripped: Vec<bool>,
    twins: Vec<u32>,
    // The corners points move to (world `[x, z, h]`): the walled sides' ends first, then those
    // the corner and tile-side rules add; per end corner whether a ramp's end holds it.
    corners: Vec<[f64; 3]>,
    ramp_ends: Vec<bool>,
    // The tile-side points the exact tile sides move (`side_points`): point, walled side, class,
    // distance along the side to the crossing and the crossing (world `[x, z, h]`).
    sided: Vec<(u32, u32, bool, f64, [f64; 3])>,
    // Per end corner whether the end stands within a cell of a tile side (`TERRAIN-84`).
    near_side: Vec<bool>,
    faces: Vec<FacePoint>,
}

// A walled side: the side, its parameter range in the tile, its setters (a range of
// `PadWallScratch::setters`), its region (a range of `regions`) and its row once named.
#[derive(Clone, Copy, Debug)]
struct Walled {
    side: PadSide,
    range: (f64, f64),
    setters: (u32, u32),
    region: (u32, u32),
    row: u32,
}

// One lattice point's mark: its texel, the walled side (an index into `walled`), whether it
// takes the seam's height (the region side, `held_left`; at an end, `pad_side_of_end`; in a
// strip beside a tile side, the class its tile-side neighbour has, `strip_twins`), its distance
// to the side (to the end), whether the strip rule set it, its corner (an index into `corners`,
// `NO_ROW` none; set before the corner rules for an end's points), and once moved its row, its
// tile-local target and height there.
#[derive(Clone, Copy, Debug)]
struct Mark {
    point: u32,
    side: u32,
    inside: bool,
    distance: f64,
    strip: bool,
    corner: u32,
    row: u32,
    at: [f32; 2],
    height: f64,
}

// A face vertex along a walled side: its parameter, tile-local position, the wall's top and
// whether a point moved onto the side's line there (not to a corner).
#[derive(Clone, Copy, Debug)]
struct FacePoint {
    t: f64,
    at: [f32; 2],
    top: f64,
    on_line: bool,
}

/// What one tile's bake hands the pad walls: the window's seams (road seams first, then the
/// sites' pad seams), its canonical sites, the portal rows past which cones are hidden, the
/// lattice, the base at a lattice point and whether a road covers one (by its texel index).
pub(super) struct PadInputs<'a, B, R> {
    pub(super) seams: &'a [Seam],
    pub(super) sites: &'a SiteBuffer,
    pub(super) portals: Option<&'a PortalWindow>,
    pub(super) tile: TileKey,
    pub(super) level: Level,
    pub(super) lattice: (&'a [f64], &'a [f64]),
    pub(super) covered: R,
    pub(super) base: B,
    pub(super) prune: bool,
}

/// Builds the walled pad sides of one tile (`GL0` to `GL2`; at `GL3` only the tile-side points
/// of the exact tile sides, `TERRAIN-85`): marks the lattice points beside them in `texels`'
/// material words, writes their moved heights as deltas,
/// sets `rows` to the walled sides' segments and the shared corners (tile-local
/// `[ax, az, bx, bz]`, a corner's two points equal) and `walls` to their faces.
/// `O(sides meeting the tile x window seams + walled sides x (their crossings x setters +
/// lattice points within a spacing of them x region corners + walled sides + sites x their
/// corners) + marked triangles x (log marks + corners))`, allocation-free once warm; a tile
/// pays the ceiling's `O(window seams + sites + rulings)`, and only a side below it its setters.
pub(super) fn build_pad_walls<B: Fn(usize, usize) -> f64, R: Fn(usize) -> bool>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
    texels: &mut [[f32; 4]],
    rows: &mut Vec<[f32; 4]>,
    walls: &mut Vec<WallFace>,
) -> PadCounts {
    rows.clear();
    walls.clear();
    let mut counts = PadCounts::default();
    if inputs.sites.is_empty() {
        return counts;
    }
    walled_sides(inputs, scratch);
    if scratch.walled.is_empty() {
        return counts;
    }
    // `GL3` draws no wall, but moves its tile-side points as the finer levels do, so a `GL2`
    // tile beside it shares its border vertices (`TERRAIN-85`).
    let gl3 = matches!(inputs.level, Level::Gl3 { .. });
    if gl3 {
        let PadWallScratch {
            marks,
            corners,
            ramp_ends,
            near_side,
            ..
        } = scratch;
        marks.clear();
        corners.clear();
        ramp_ends.clear();
        near_side.clear();
        side_points(inputs, scratch, &mut counts);
        place_marks(inputs, scratch, rows, &mut counts);
    } else {
        plan_marks(inputs, scratch, rows, &mut counts);
    }
    // Each placed point holds its target's height as its delta and its row in its word.
    let width = inputs.lattice.0.len();
    for m in scratch.marks.iter().filter(|m| m.row != NO_ROW) {
        let (i, j) = (m.point as usize % width, m.point as usize / width);
        let texel = &mut texels[m.point as usize];
        texel[0] = (m.height - (inputs.base)(i, j)) as f32;
        texel[3] += MARK_STEP * (m.row + 1) as f32;
    }
    if !gl3 {
        faces(inputs, scratch, (texels, rows), walls);
    }
    counts
}

/// The points one tile's bake moves onto its walled pad sides at one level, with where they move
/// and their height there: what the queries' near-wall answer reads (`TERRAIN-83`).
#[derive(Clone, Debug, Default)]
pub(super) struct WalledSides {
    // Per moved point, by lattice index (`j * width + i`, apron at 0): its tile-local target and
    // height.
    moved: Vec<(u32, [f32; 2], f64)>,
    width: u32,
    spacing: f64,
    origin: [f64; 2],
    rows: Vec<[f32; 4]>,
}

impl WalledSides {
    /// Whether the bake moves any point of the tile.
    pub(super) fn moves_any(&self) -> bool {
        !self.moved.is_empty()
    }

    // The moved point at lattice index `(a, b)` of the tile, if any.
    fn find(&self, a: i64, b: i64) -> Option<(u32, [f32; 2], f64)> {
        let w = i64::from(self.width);
        ((0..w).contains(&a) && (0..w).contains(&b))
            .then(|| {
                let point = (b * w + a) as u32;
                self.moved.binary_search_by_key(&point, |m| m.0).ok()
            })
            .flatten()
            .map(|k| self.moved[k])
    }

    // The tile-local point of `(x, z)` and the lattice cell under it (index 1 at the origin).
    fn cell(&self, x: f64, z: f64) -> ([f64; 2], [i64; 2]) {
        let local = [x - self.origin[0], z - self.origin[1]];
        (local, local.map(|v| (v / self.spacing).floor() as i64 + 1))
    }

    /// Whether a point within a cell of the lattice cell under `(x, z)` moved: a moved point
    /// bends the triangles about it, and moving to its nearest point of its side it can fold one
    /// over a neighbour's. `O(log moved)`.
    pub(super) fn moves_near(&self, x: f64, z: f64) -> bool {
        let (_, [i, j]) = self.cell(x, z);
        !self.moved.is_empty()
            && (j - 1..=j + 2).any(|b| (i - 1..=i + 2).any(|a| self.find(a, b).is_some()))
    }

    /// The drawn height at the world point `(x, z)`, where [`Self::moves_near`]: the drawn
    /// triangle holding it among the cells within four of its own, each vertex at its target or
    /// at its lattice point with the height `vertex` gives it (by the world lattice index at this
    /// level's spacing); the highest where moved points fold two over each other.
    /// `O(cells x log moved)`.
    pub(super) fn drawn_at(
        &self,
        x: f64,
        z: f64,
        mut vertex: impl FnMut([i64; 2]) -> f64,
    ) -> Option<f64> {
        let w = i64::from(self.width);
        let (local, [i, j]) = self.cell(x, z);
        let find = |a: i64, b: i64| self.find(a, b);
        let lattice = |a: i64| (a - 1) as f64 * self.spacing;
        let index = |a: i64, origin: f64| (origin / self.spacing).round() as i64 + a - 1;
        let mut point = |a: i64, b: i64| match find(a, b) {
            Some((_, at, height)) => ([f64::from(at[0]), f64::from(at[1])], height),
            None => (
                [lattice(a), lattice(b)],
                vertex([index(a, self.origin[0]), index(b, self.origin[1])]),
            ),
        };
        // The tile's cells: lower corners from its origin (1) to one before its far side. Where
        // moved points fold two triangles over each other the upper one is drawn on top.
        let mut drawn = None;
        for cj in (j - REACH).max(1)..(j + REACH).min(w - 2) {
            for ci in (i - REACH).max(1)..(i + REACH).min(w - 2) {
                for corners in [
                    [(ci, cj), (ci + 1, cj), (ci + 1, cj + 1)],
                    [(ci, cj), (ci, cj + 1), (ci + 1, cj + 1)],
                ] {
                    let [p, q, r] = corners.map(|(a, b)| point(a, b));
                    let cross = |u: [f64; 2], v: [f64; 2], t: [f64; 2]| {
                        (v[0] - u[0]) * (t[1] - u[1]) - (v[1] - u[1]) * (t[0] - u[0])
                    };
                    let d = cross(p.0, q.0, r.0);
                    if d.abs() < 1e-12 {
                        continue;
                    }
                    let (w1, w2) = (cross(p.0, local, r.0) / d, cross(p.0, q.0, local) / d);
                    if w1 >= 0.0 && w2 >= 0.0 && w1 + w2 <= 1.0 {
                        let height = p.1 + w1 * (q.1 - p.1) + w2 * (r.1 - p.1);
                        drawn = Some(drawn.map_or(height, |h: f64| h.max(height)));
                    }
                }
            }
        }
        drawn
    }
}

/// [`build_pad_walls`]' moved points of the tile of `inputs`, into `out` (the base of `inputs`
/// is not read). As [`build_pad_walls`], `O(sides meeting the tile x window seams + walled sides
/// x (their crossings x setters + lattice points near them x region corners + walled sides +
/// sites x their corners) + marked triangles x (log marks + corners))`.
pub(super) fn walled_marks_of<B, R: Fn(usize) -> bool>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
    out: &mut WalledSides,
) {
    out.moved.clear();
    let (xs, _) = inputs.lattice;
    out.width = xs.len() as u32;
    (out.spacing, out.origin) = (xs[2] - xs[1], inputs.tile.origin());
    if matches!(inputs.level, Level::Gl3 { .. }) || inputs.sites.is_empty() {
        return;
    }
    walled_sides(inputs, scratch);
    if scratch.walled.is_empty() {
        return;
    }
    plan_marks(inputs, scratch, &mut out.rows, &mut PadCounts::default());
    out.moved.extend(
        (scratch.marks.iter())
            .filter(|m| m.row != NO_ROW)
            .map(|m| (m.point, m.at, m.height)),
    );
}

/// The wall's top of the walled side of the tile of `inputs` passing within 1 cm of the world
/// point `(x, z)` (the nearest), as the faces take it at their vertices. `None` where none
/// passes. For the checks of the drawn bank between face vertices.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn true_top_at<B, R>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
    (x, z): (f64, f64),
) -> Option<f64> {
    walled_sides(inputs, scratch);
    let (seams, setters) = (inputs.seams, &scratch.setters);
    (scratch.walled.iter())
        .map(|side| (side.side.seam.at(x, z), side))
        .filter(|(at, _)| at.distance <= 0.01)
        .min_by(|a, b| a.0.distance.total_cmp(&b.0.distance))
        .map(|(at, side)| {
            let listed = &setters[side.setters.0 as usize..side.setters.1 as usize];
            wall_top(
                &side.side,
                at.height,
                (x, z),
                (seams, listed),
                inputs.sites,
                inputs.portals,
            )
        })
}

// Every moved point of the walled sides `walled_sides` found, with its row, target and height:
// the edge marks, the end vertices, one mark a point, the corner and tile-side rules, then the
// rows. The bake and the queries' near-wall answer share it.
fn plan_marks<B, R: Fn(usize) -> bool>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
    rows: &mut Vec<[f32; 4]>,
    counts: &mut PadCounts,
) {
    mark(inputs, scratch, counts);
    end_vertices(inputs, scratch, counts);
    // One mark a point: an end's first (the nearer end), then the nearer side, then the earlier.
    scratch.marks.sort_unstable_by(|a, b| {
        (a.point.cmp(&b.point))
            .then((a.corner == NO_ROW).cmp(&(b.corner == NO_ROW)))
            .then(a.distance.total_cmp(&b.distance))
            .then(b.strip.cmp(&a.strip))
            .then(a.side.cmp(&b.side))
    });
    scratch.marks.dedup_by_key(|mark| mark.point);
    resolve_corners(inputs, scratch, counts);
    wedge_twins(inputs, scratch);
    side_points(inputs, scratch, counts);
    tile_side_wedges(inputs, scratch);
    place_marks(inputs, scratch, rows, counts);
    pad_corner_points(inputs, scratch);
}

// The side's span of a crossing's moves, metres: one `GL2` lattice spacing (4 hm), the coarsest
// level drawing walled pad sides, so the points between the two `GL2` lattice points about a
// crossing are the same set of world points at every level (`TERRAIN-85`).
const SIDE_SPAN_M: f64 = 2.0;
// The least run of the span past a crossing, metres: a `GL0` cell.
const SIDE_MARGIN_M: f64 = 0.5;

// Exact tile sides (`TERRAIN-85`): where a walled side crosses the tile's side with its wall
// standing there (more than the least wall above the seam), the tile-side points from the
// `GL2` lattice point at or before half a `GL0` cell before the crossing to the one at or after
// half a cell after it (but not past another pad side crossing the tile side) move to the
// crossing
// along the tile side, each in its own class (`held_left`: the seam's height on the region's
// side, the wall's top on the other), so the side's sloped lattice edge there (a vertical
// triangle in the tile side's plane) becomes the wall's vertical line. The set is a set of
// world points and every rule is the point's own, so every tile sharing the side, at every
// level (`GL3` too), moves the same points to the same place at the same height: shared border
// vertices stay shared, and a finer tile stitched to a coarser one reads its own texel of the
// same point. A point two crossings claim takes the nearer (then the lower). A tile's corner
// never moves (four tiles share it, and the diagonal one does not see the crossing), nor does a
// point under a road. Runs after the other rules, whose triangles about the crossing already
// lie flat or along the side: the moved points fan them out from the crossing.
// `O(walled sides x (setters + sides meeting the tile + points per span x region corners))`,
// allocation-free once warm.
fn side_points<B, R: Fn(usize) -> bool>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
    counts: &mut PadCounts,
) {
    let (xs, zs) = inputs.lattice;
    let width = xs.len();
    let (m0, m1) = (1, width - 2);
    let rect = tile_rect(inputs.tile);
    let PadWallScratch {
        sides,
        walled,
        setters,
        regions,
        marks,
        corners,
        sided,
        ..
    } = scratch;
    sided.clear();
    for (w, side) in walled.iter().enumerate() {
        let seam = &side.side.seam;
        let ring = &regions[side.region.0 as usize..side.region.1 as usize];
        for t in [side.range.0, side.range.1] {
            if t == 0.0 || t == 1.0 {
                continue;
            }
            let (x, z, h) = onto_tile_side(inputs.tile, point_at(seam, t));
            let across_x = x == rect[0] || x == rect[2];
            if across_x == (z == rect[1] || z == rect[3]) {
                // A tile's corner, or (rounding) off the side.
                continue;
            }
            let listed = (
                inputs.seams,
                &setters[side.setters.0 as usize..side.setters.1 as usize],
            );
            if wall_top(&side.side, h, (x, z), listed, inputs.sites, inputs.portals)
                <= h + LEAST_WALL_M
            {
                continue;
            }
            // Along the side: its lattice line, the crossing's place on it and the span.
            let (u, line, along) = if across_x {
                (z, if x == rect[0] { m0 } else { m1 }, zs)
            } else {
                (x, if z == rect[1] { m0 } else { m1 }, xs)
            };
            // The span reaches at least a `GL0` cell past the crossing on both sides, so each
            // side of the wall has a point of its own there at every level (a crossing on or
            // beside a `GL2` lattice point spans the cells on both sides of it).
            let from = rect[if across_x { 1 } else { 0 }];
            let (lo, hi) = (
                from + ((u - from - SIDE_MARGIN_M) / SIDE_SPAN_M).floor() * SIDE_SPAN_M,
                from + ((u - from + SIDE_MARGIN_M) / SIDE_SPAN_M).ceil() * SIDE_SPAN_M,
            );
            // Nor past another pad side crossing the same tile side: the ground changes there.
            let (mut lo, mut hi) = (lo - 1.0e-9, hi + 1.0e-9);
            for other in sides.iter() {
                let Some(range) = clip(&other.seam, rect) else {
                    continue;
                };
                for t in [range.0, range.1].into_iter().filter(|&t| t != 0.0 && t != 1.0) {
                    let (ox, oz, _) = onto_tile_side(inputs.tile, point_at(&other.seam, t));
                    let (on_line, w) = if across_x { (ox == x, oz) } else { (oz == z, ox) };
                    if on_line && w < u - 1.0e-9 {
                        lo = lo.max(w);
                    } else if on_line && w > u + 1.0e-9 {
                        hi = hi.min(w);
                    }
                }
            }
            let first = along.partition_point(|&v| v <= lo).max(m0 + 1);
            let last = along.partition_point(|&v| v < hi).min(m1);
            for (k, &v) in along.iter().enumerate().take(last).skip(first) {
                let (i, j) = if across_x { (line, k) } else { (k, line) };
                let point = j * width + i;
                if (inputs.covered)(point) {
                    continue;
                }
                let inside = held_left(ring, seam, [xs[i], zs[j]]);
                sided.push((point as u32, w as u32, inside, (v - u).abs(), [x, z, h]));
            }
        }
    }
    if sided.is_empty() {
        return;
    }
    // The nearer crossing, then the lower place along the side, for a point two claim.
    sided.sort_unstable_by(|a, b| {
        (a.0.cmp(&b.0))
            .then(a.3.total_cmp(&b.3))
            .then(a.4[0].total_cmp(&b.4[0]))
            .then(a.4[1].total_cmp(&b.4[1]))
    });
    sided.dedup_by_key(|entry| entry.0);
    let sorted = marks.len();
    for &(point, w, inside, distance, key) in sided.iter() {
        // Tile-side points carry no other mark.
        if marks[..sorted].binary_search_by_key(&point, |m| m.point).is_ok() {
            continue;
        }
        let corner = match corners.iter().position(|c| c[..2] == key[..2]) {
            Some(index) => index,
            None => {
                corners.push(key);
                corners.len() - 1
            }
        } as u32;
        counts.sides += 1;
        marks.push(Mark {
            point,
            side: w,
            inside,
            distance,
            strip: false,
            corner,
            row: NO_ROW,
            at: [0.0; 2],
            height: 0.0,
        });
    }
    marks.sort_unstable_by_key(|m| m.point);
}

// The tile's rectangle.
fn tile_rect(tile: TileKey) -> [f64; 4] {
    let origin = tile.origin();
    [origin[0], origin[1], origin[0] + TILE_M, origin[1] + TILE_M]
}

// Whether the rectangle `[x0, z0, x1, z1]` holds the XZ point, within a micrometre.
fn in_rect(rect: [f64; 4], p: [f64; 2]) -> bool {
    p[0] >= rect[0] - 1.0e-6
        && p[0] <= rect[2] + 1.0e-6
        && p[1] >= rect[1] - 1.0e-6
        && p[1] <= rect[3] + 1.0e-6
}

// A side's crossing with the tile's side (`point_at` a clipped end, `[x, z, h]`) put exactly on
// that side (`TERRAIN-84`): the clip's parameter leaves it up to a few nanometres off, and the
// triangles the tile-side rules send there must lie in the side's plane, not beside it.
fn onto_tile_side(tile: TileKey, (x, z, h): (f64, f64, f64)) -> (f64, f64, f64) {
    let rect = tile_rect(tile);
    let snap = |v: f64, lo: f64, hi: f64| {
        if (v - lo).abs() <= 1.0e-6 {
            lo
        } else if (v - hi).abs() <= 1.0e-6 {
            hi
        } else {
            v
        }
    };
    (snap(x, rect[0], rect[2]), snap(z, rect[1], rect[3]), h)
}

// Whether a seam's cone can rise above `floor` anywhere in `over` (`h_hi - k D > floor`).
fn rises(seam: &Seam, over: [f64; 4], floor: f64) -> bool {
    seam.height_range().1 - TIE_IN_SLOPE * box_distance(seam.box_xz(), over)
        > floor - SETTER_SLACK_M
}

// A side's unit direction and length in XZ.
fn direction(seam: &Seam) -> ([f64; 2], f64) {
    let (dx, dz) = (seam.b[0] - seam.a[0], seam.b[2] - seam.a[2]);
    let len = (dx * dx + dz * dz).sqrt();
    if len > 0.0 {
        ([dx / len, dz / len], len)
    } else {
        ([0.0, 0.0], 0.0)
    }
}

/// The wall's top at the point `(x, z)` of the pad side `side` whose height there is `h`: the
/// surface just outside it. The hold of a pad or ramp `OUTSIDE_M` outside (the side's own site's
/// ramp: its height there, no wall), else the highest lower bound of `setters` (indices into
/// `seams`), with the bake's rule past a portal row; never below `h`.
pub(super) fn wall_top(
    side: &PadSide,
    h: f64,
    (x, z): (f64, f64),
    (seams, setters): (&[Seam], &[u32]),
    sites: &SiteBuffer,
    portals: Option<&PortalWindow>,
) -> f64 {
    // The region lies on the left of `a -> b`: outward is the right, `(dz, -dx)`.
    let ([dx, dz], _) = direction(&side.seam);
    match sites.hold_owner_at(x + OUTSIDE_M * dz, z - OUTSIDE_M * dx) {
        Some((site, _)) if site == side.site => h,
        Some((_, held)) => h.max(held),
        None => {
            let past = portals.filter(|portals| portals.past(x, z));
            setters
                .iter()
                .map(|&index| &seams[index as usize])
                .filter(|seam| !past.is_some_and(|portals| portals.hides(seam, x, z)))
                .map(|seam| seam.at(x, z))
                .filter(|at| at.distance <= CAP_M)
                .map(|at| at.height - TIE_IN_SLOPE * at.distance)
                .fold(h, f64::max)
        }
    }
}

// The seam's height at the point of it nearest `(x, z)`.
fn seam_height(seam: &Seam, x: f64, z: f64) -> f64 {
    seam.at(x, z).height
}

// The pad sides meeting the tile that are walled somewhere in it, in canonical order, with
// their setters and regions.
fn walled_sides<B, R>(inputs: &PadInputs<'_, B, R>, scratch: &mut PadWallScratch) {
    let PadWallScratch {
        sides,
        walled,
        setters,
        params,
        regions,
        region,
        ..
    } = scratch;
    walled.clear();
    setters.clear();
    regions.clear();
    let rect = tile_rect(inputs.tile);
    let sites = inputs.sites;
    sites.pad_sides_in(rect, region, sides);
    // What any wall's top in the tile stays below (round W2c): the highest a window seam's cone
    // reaches into the tile (its top less the slope times its box's distance from the tile,
    // which bounds `wall_top`'s lower bounds at the side's crossings) and the highest any site
    // holds a point (`SiteBuffer::hold_ceiling`). A side whose floor stands within the least
    // wall of it is not walled: it skips its setters and crossings, the same answer for
    // `O(window seams + sites + rulings)` a tile, so a tile on level ground pays no
    // `O(sides x window seams)` setter tests.
    let ceiling = (inputs.seams.iter())
        .map(|seam| seam.height_range().1 - TIE_IN_SLOPE * box_distance(seam.box_xz(), rect))
        .fold(sites.hold_ceiling(), f64::max);
    let (xs, zs) = inputs.lattice;
    for side in sides.iter() {
        let Some(range) = clip(&side.seam, rect) else {
            continue;
        };
        let (own, floor) = (side.seam.box_xz(), side.seam.height_range().0);
        if ceiling + SETTER_SLACK_M <= floor + LEAST_WALL_M {
            continue;
        }
        let first = setters.len();
        setters.extend(
            (0..inputs.seams.len() as u32)
                .filter(|&k| !inputs.prune || rises(&inputs.seams[k as usize], own, floor)),
        );
        crossings(&side.seam, range, xs, zs, params);
        let listed = (inputs.seams, &setters[first..]);
        let walled_here = params.iter().any(|&t| {
            let (x, z, h) = point_at(&side.seam, t);
            wall_top(side, h, (x, z), listed, sites, inputs.portals) > h + LEAST_WALL_M
        });
        if !walled_here {
            setters.truncate(first);
            continue;
        }
        sites.side_region(side, region);
        let at = regions.len() as u32;
        regions.extend_from_slice(region);
        walled.push(Walled {
            side: *side,
            range,
            setters: (first as u32, setters.len() as u32),
            region: (at, regions.len() as u32),
            row: NO_ROW,
        });
    }
}

// Marks the lattice points at the ends of every lattice edge crossing a walled side with one end
// strictly inside its region, and those on its line ([`on_line_near`]); `plan_marks` keeps one
// mark a point. A tile side's points are never marked: where the side runs along that tile side,
// the next pair on along the edge moves instead ([`strip_pair`]), else the end is counted.
fn mark<B, R: Fn(usize) -> bool>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
    counts: &mut PadCounts,
) {
    let (xs, zs) = inputs.lattice;
    let width = xs.len();
    let (m0, m1) = (1, xs.len() - 2);
    let spacing = xs[2] - xs[1];
    let PadWallScratch {
        walled,
        regions,
        marks,
        ..
    } = scratch;
    marks.clear();
    for (w, side) in walled.iter().enumerate() {
        let ring = &regions[side.region.0 as usize..side.region.1 as usize];
        let seam = &side.side.seam;
        let b = seam.box_xz();
        let span = |lines: &[f64], lo: f64, hi: f64| {
            let first = lines.partition_point(|&v| v < lo - spacing).max(m0);
            let last = lines.partition_point(|&v| v <= hi + spacing).min(m1 + 1);
            first..last
        };
        let (is, js) = (span(xs, b[0], b[2]), span(zs, b[1], b[3]));
        for j in js.clone() {
            for i in is.clone() {
                let v = [xs[i], zs[j]];
                let inside_v = held_left(ring, seam, v);
                // A point on the side itself is the bank's (not left of it), even where no edge
                // from it reaches inside (a corner on the lattice): it takes the top. So is one on
                // its line less than a spacing past an end, which moves to that end: the drawn
                // edge then bends where the wall ends between two points of its line.
                if on_line_near(v, seam, spacing) {
                    let point = j * width + i;
                    let on_tile_side = i == m0 || i == m1 || j == m0 || j == m1;
                    if !on_tile_side && !(inputs.covered)(point) {
                        marks.push(Mark {
                            point: point as u32,
                            side: w as u32,
                            inside: false,
                            distance: 0.0,
                            strip: false,
                            corner: NO_ROW,
                            row: NO_ROW,
                            at: [0.0; 2],
                            height: 0.0,
                        });
                    }
                }
                for (di, dj) in [(1, 0), (0, 1), (1, 1)] {
                    let (a, c) = (i + di, j + dj);
                    if a > m1 || c > m1 {
                        continue;
                    }
                    let u = [xs[a], zs[c]];
                    if held_left(ring, seam, u) == inside_v || !segments_meet(v, u, seam) {
                        continue;
                    }
                    // Beside a tile side the strip rule moves the next pair on instead.
                    if let Some((k, q, twin)) = strip_pair(inputs, seam, [(i, j), (a, c)]) {
                        counts.strips += 1;
                        let inside_p = inside_v == (k == 0);
                        let p = [(i, j), (a, c)][k];
                        let end = strip_end(inputs, (ring, seam), p, q);
                        let pairs = [(q, inside_p), (twin, !inside_p)].into_iter().chain(end);
                        for ((qi, qj), inside) in pairs {
                            marks.push(Mark {
                                point: (qj * width + qi) as u32,
                                side: w as u32,
                                inside,
                                distance: seam.at(xs[qi], zs[qj]).distance,
                                strip: true,
                                corner: NO_ROW,
                                row: NO_ROW,
                                at: [0.0; 2],
                                height: 0.0,
                            });
                        }
                        continue;
                    }
                    for (p, (pi, pj), inside) in [(v, (i, j), inside_v), (u, (a, c), !inside_v)] {
                        if pi == m0 || pi == m1 || pj == m0 || pj == m1 {
                            counts.fallback += 1;
                            continue;
                        }
                        let point = pj * width + pi;
                        if (inputs.covered)(point) {
                            continue;
                        }
                        marks.push(Mark {
                            point: point as u32,
                            side: w as u32,
                            inside,
                            distance: seam.at(p[0], p[1]).distance,
                            strip: false,
                            corner: NO_ROW,
                            row: NO_ROW,
                            at: [0.0; 2],
                            height: 0.0,
                        });
                    }
                }
            }
        }
    }
}

// A mesh vertex at every true end of a walled side in the tile (a pad's corner, the start of a
// ramp's side line; a clipped end on the tile's side is not one): the four points of the lattice
// cell holding the end are marked to move onto it, a corner set before the corner rules. Ends
// within `MEET_M` share one corner, a ramp's end where one of them is: the corner of the
// pad-and-ramp outline, which closes the notch `resolve_ramps` may leave between a pad's corner
// and its ramp's side line. A point takes the seam's height or the wall's top by
// [`pad_side_of_end`]. Skipped (counted) where a cell point lies on the tile's side, which never
// moves, or under a road. `O(walled sides x (walled sides + corners + sites x their corners))`,
// allocation-free once warm.
fn end_vertices<B, R: Fn(usize) -> bool>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
    counts: &mut PadCounts,
) {
    let (xs, zs) = inputs.lattice;
    let width = xs.len();
    let (m0, m1) = (1, width - 2);
    let spacing = xs[2] - xs[1];
    let PadWallScratch {
        walled,
        regions,
        marks,
        corners,
        ramp_ends,
        near_side,
        ..
    } = scratch;
    corners.clear();
    ramp_ends.clear();
    near_side.clear();
    // Within a cell of a tile side, not on it: the step away from it (`1` from the low side).
    let step = |v: f64, lo: f64, hi: f64| {
        if v > lo && v <= lo + spacing {
            1
        } else if v < hi && v >= hi - spacing {
            -1
        } else {
            0
        }
    };
    for (w, side) in walled.iter().enumerate() {
        let seam = &side.side.seam;
        for (end, whole) in [(seam.a, side.range.0 == 0.0), (seam.b, side.range.1 == 1.0)] {
            if !whole {
                continue;
            }
            let e = [end[0], end[2]];
            let (i, j) = (
                xs.partition_point(|&v| v <= e[0]).saturating_sub(1),
                zs.partition_point(|&v| v <= e[1]).saturating_sub(1),
            );
            // An end within a cell of a tile side (`TERRAIN-84`): its cell one step away from
            // the side, beyond the strip's pair ([`strip_pair`]).
            let (si, sj) = (step(e[0], xs[m0], xs[m1]), step(e[1], zs[m0], zs[m1]));
            let away = |k: usize, s: i32| match s {
                1 if k == m0 => k + 1,
                -1 if k + 1 == m1 => k - 1,
                _ => k,
            };
            let (i, j) = (away(i, si), away(j, sj));
            let cell = [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)];
            let free = |(a, c): (usize, usize)| {
                a > m0 && a < m1 && c > m0 && c < m1 && !(inputs.covered)(c * width + a)
            };
            if !cell.into_iter().all(free) {
                counts.ends_skipped += 1;
                continue;
            }
            counts.ends += 1;
            let ramp = side.side.ramp.is_some();
            let near = |c: &[f64; 3]| (c[0] - e[0]).hypot(c[1] - e[1]) <= MEET_M;
            let beside = (si, sj) != (0, 0);
            let corner = match corners.iter().position(near) {
                Some(index) => {
                    if ramp && !ramp_ends[index] {
                        (corners[index], ramp_ends[index]) = ([e[0], e[1], end[1]], true);
                    }
                    near_side[index] |= beside;
                    index
                }
                None => {
                    corners.push([e[0], e[1], end[1]]);
                    ramp_ends.push(ramp);
                    near_side.push(beside);
                    corners.len() - 1
                }
            } as u32;
            for (a, c) in cell {
                let p = [xs[a], zs[c]];
                let own = (inputs.sites.hold_owner_at(p[0], p[1]))
                    .is_some_and(|(site, _)| site == side.side.site);
                let meeting = (walled.iter().map(|other| &other.side.seam))
                    .filter(|other| other.at(e[0], e[1]).distance <= MEET_M);
                // Beside the tile side a strip's point keeps the class its tile-side neighbour
                // gives it.
                let strip = strip_class(inputs, (walled, regions), e, (a, c), (si, sj));
                marks.push(Mark {
                    point: (c * width + a) as u32,
                    side: w as u32,
                    inside: strip.unwrap_or_else(|| pad_side_of_end(p, own, meeting)),
                    distance: (p[0] - e[0]).hypot(p[1] - e[1]),
                    strip: false,
                    corner,
                    row: NO_ROW,
                    at: [0.0; 2],
                    height: 0.0,
                });
            }
        }
    }
}

// The class the strip rule gives the end cell's point `q` (lattice indices) of the end `e` within
// a cell of a tile side (`(si, sj)` the steps away from it, `end_vertices`): where `q` lies in the
// first column (row) beside that tile side and the lattice edge from its tile-side neighbour
// crosses a walled side ending at `e` that runs along the tile side ([`runs_along`]), that
// neighbour's class (`held_left`), as [`strip_pair`] gives it; `None` otherwise, and where `q`
// lies on the line of another walled side ending there, beside its span or less than a spacing
// past it (the bank's, as [`pad_side_of_end`] and [`mark`] take it: the end on a lattice point,
// or the crossing side on a lattice line). `O(walled sides x region corners)`.
fn strip_class<B, R>(
    inputs: &PadInputs<'_, B, R>,
    (walled, regions): (&[Walled], &[[f64; 2]]),
    e: [f64; 2],
    q: (usize, usize),
    (si, sj): (i32, i32),
) -> Option<bool> {
    let (xs, zs) = inputs.lattice;
    let (m0, m1) = (1, xs.len() - 2);
    let neighbour = |k: usize, s: i32| match s {
        1 if k == m0 + 1 => Some(m0),
        -1 if k + 1 == m1 => Some(m1),
        _ => None,
    };
    let n = [
        neighbour(q.0, si).map(|i| (i, q.1)),
        neighbour(q.1, sj).map(|j| (q.0, j)),
    ];
    let (pq, at) = ([xs[q.0], zs[q.1]], |p: (usize, usize)| [xs[p.0], zs[p.1]]);
    let spacing = xs[2] - xs[1];
    let ends_at_e = |seam: &Seam| seam.at(e[0], e[1]).distance <= MEET_M;
    n.into_iter().flatten().find_map(|p| {
        walled.iter().enumerate().find_map(|(w, side)| {
            let seam = &side.side.seam;
            let ring = &regions[side.region.0 as usize..side.region.1 as usize];
            let inside_p = held_left(ring, seam, at(p));
            let on_other = (walled.iter().enumerate())
                .filter(|&(o, other)| o != w && ends_at_e(&other.side.seam))
                .any(|(_, other)| {
                    on_span(pq, &other.side.seam) || on_line_near(pq, &other.side.seam, spacing)
                });
            (ends_at_e(seam)
                && runs_along(seam, p, (m0, m1), at(p))
                && segments_meet(at(p), pq, seam)
                && inside_p != held_left(ring, seam, pq)
                && !on_other)
                .then_some(inside_p)
        })
    })
}

// Whether the XZ point `p` lies within `OUTSIDE_M` of the seam's line beside its span.
fn on_span(p: [f64; 2], seam: &Seam) -> bool {
    let (a, b) = ([seam.a[0], seam.a[2]], [seam.b[0], seam.b[2]]);
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dz * dz;
    let along = ((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / len2;
    let left = (dx * (p[1] - a[1]) - dz * (p[0] - a[0])) / len2.sqrt();
    len2 > 0.0 && (0.0..=1.0).contains(&along) && left.abs() <= OUTSIDE_M
}

// Whether the lattice point `p` of the cell holding a walled side's end is the pad's, taking the
// seam's height at the end, rather than the bank's, taking the wall's top: the end's own site
// holds it (`own`: its pad or ramp, by the hold predicates) and every walled side ending there
// (`meeting`) beside whose span it lies has it more than `OUTSIDE_M` left of its line, on the
// region side. A point on a walled side's line, or outside it, is the bank's (as `mark` takes
// it), so the triangles about the end lie flat on the pad and reach the wall's top beyond it.
fn pad_side_of_end<'a>(
    p: [f64; 2],
    own: bool,
    mut meeting: impl Iterator<Item = &'a Seam>,
) -> bool {
    own && meeting.all(|seam| {
        let (a, b) = ([seam.a[0], seam.a[2]], [seam.b[0], seam.b[2]]);
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dz * dz;
        if len2 == 0.0 {
            return true;
        }
        let along = ((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / len2;
        let left = (dx * (p[1] - a[1]) - dz * (p[0] - a[0])) / len2.sqrt();
        !(0.0..=1.0).contains(&along) || left > OUTSIDE_M
    })
}

// A lattice point's indices `(i, j)` (apron at 0).
type Lattice = (usize, usize);

// The strip rule (`TERRAIN-84`) for a lattice edge across a walled side whose end `p` lies on the
// tile's side (never moved) and whose other end `q` does not: where the side runs along that
// tile side ([`runs_along`]), the edge's free end and the next lattice point on along its line,
// both free of the tile's sides and roads, are its pair: `q` stands in for `p` on the seam (its
// class, at the seam), the next for the other side. The strip between the tile side and a walled
// side within a cell of it then draws `p`'s side flat to the seam and the wall upright. `(index
// of p in ends, q, the next)`, `None` otherwise (the tile-side fallback).
fn strip_pair<B, R: Fn(usize) -> bool>(
    inputs: &PadInputs<'_, B, R>,
    seam: &Seam,
    ends: [(usize, usize); 2],
) -> Option<(usize, Lattice, Lattice)> {
    let (xs, zs) = inputs.lattice;
    let (width, m0, m1) = (xs.len(), 1, xs.len() - 2);
    let on_side = |(i, j): (usize, usize)| i == m0 || i == m1 || j == m0 || j == m1;
    let k = match (on_side(ends[0]), on_side(ends[1])) {
        (true, false) => 0,
        (false, true) => 1,
        _ => return None,
    };
    let (p, q) = (ends[k], ends[1 - k]);
    let at = |(i, j): (usize, usize)| [xs[i], zs[j]];
    if !runs_along(seam, p, (m0, m1), at(p)) {
        return None;
    }
    // A cell diagonal whose free end lies past the side's crossing of the tile side (the tile
    // side between `p` and the point beside `q` crosses the side; `TERRAIN-87`): `q` stands
    // beside the tile side's other class, the strip's end ([`strip_end`]), and keeps its own.
    // Not where that piece of the tile side ends at a tile's corner (`TERRAIN-86`'s crossings,
    // drawn as before).
    if p.0 != q.0 && p.1 != q.1 {
        let foot = if p.0 == m0 || p.0 == m1 { (p.0, q.1) } else { (q.0, p.1) };
        let corner = |(i, j): Lattice| (i == m0 || i == m1) && (j == m0 || j == m1);
        if segments_meet(at(p), at(foot), seam) && !corner(p) && !corner(foot) {
            return None;
        }
    }
    let twin = (2 * q.0 - p.0, 2 * q.1 - p.1);
    let free = |(i, j): (usize, usize)| {
        i > m0 && i < m1 && j > m0 && j < m1 && !(inputs.covered)(j * width + i)
    };
    (free(q) && free(twin)).then_some((k, q, twin))
}

// The strip's end where its side crosses the tile side (`TERRAIN-84`): for the strip edge from the
// tile-side point `p` to `q` across the tile side, where the side crosses the tile side between
// `p` and a neighbour of it along the tile side, and does not cross that neighbour's edge across
// the tile side, the neighbour's free point there with its own class (`held_left`): the
// tile-side rule then takes it to the crossing with `q`, so the last strip pair ends there on
// both of its sides. `None` otherwise. `O(region corners)`.
fn strip_end<B, R: Fn(usize) -> bool>(
    inputs: &PadInputs<'_, B, R>,
    (ring, seam): (&[[f64; 2]], &Seam),
    p: (usize, usize),
    q: (usize, usize),
) -> Option<((usize, usize), bool)> {
    let (xs, zs) = inputs.lattice;
    let (width, m0, m1) = (xs.len(), 1, xs.len() - 2);
    let at = |(i, j): (usize, usize)| [xs[i], zs[j]];
    // Along the tile side: the step between `p` and `q` is across it.
    let along = if p.0 == q.0 { (1, 0) } else if p.1 == q.1 { (0, 1) } else { return None };
    let inside_p = held_left(ring, seam, at(p));
    [(p.0 + along.0, p.1 + along.1), (p.0 - along.0, p.1 - along.1)]
        .into_iter()
        .zip([(q.0 + along.0, q.1 + along.1), (q.0 - along.0, q.1 - along.1)])
        .find_map(|(n, r)| {
            let inside_n = held_left(ring, seam, at(n));
            let free = r.0 > m0 && r.0 < m1 && r.1 > m0 && r.1 < m1;
            (free
                && !(inputs.covered)(r.1 * width + r.0)
                && inside_n != inside_p
                && segments_meet(at(p), at(n), seam)
                && (held_left(ring, seam, at(r)) == inside_n || !segments_meet(at(n), at(r), seam)))
                .then_some((r, inside_n))
        })
}

// Whether the walled side `seam` runs along the tile side through the tile-side lattice point
// `p` (lattice indices, `at` in XZ; `m0`/`m1` the tile's side lines): nearer that side's direction
// than across it (within 45 degrees, at 45 degrees within `STRIP_SLACK` along both), and not
// through `p` itself. A side crossing a tile side more steeply keeps the tile-side rule there.
fn runs_along(seam: &Seam, p: (usize, usize), (m0, m1): (usize, usize), at: [f64; 2]) -> bool {
    let (dx, dz) = (seam.b[0] - seam.a[0], seam.b[2] - seam.a[2]);
    let slack = STRIP_SLACK * dx.hypot(dz);
    let along = ((p.0 == m0 || p.0 == m1) && dz.abs() >= dx.abs() - slack)
        || ((p.1 == m0 || p.1 == m1) && dx.abs() >= dz.abs() - slack);
    along && dx * (at[1] - seam.a[2]) - dz * (at[0] - seam.a[0]) != 0.0
}

// Whether the lattice edge `p q` meets the seam's segment (closed), in XZ.
fn segments_meet(p: [f64; 2], q: [f64; 2], seam: &Seam) -> bool {
    let (a, b) = ([seam.a[0], seam.a[2]], [seam.b[0], seam.b[2]]);
    let orient = |o: [f64; 2], s: [f64; 2], t: [f64; 2]| {
        (s[0] - o[0]) * (t[1] - o[1]) - (s[1] - o[1]) * (t[0] - o[0])
    };
    let straddles = |u: f64, v: f64| (u <= 0.0 && v >= 0.0) || (u >= 0.0 && v <= 0.0);
    straddles(orient(a, b, p), orient(a, b, q)) && straddles(orient(p, q, a), orient(p, q, b))
}

// Whether the region `ring` (closed) holds the XZ point strictly left of the side's line: the
// side's region side. A point on the side's line is the bank's; one on another side of the
// region (a corner cell's) is the region's, so a cell of the region whose corners all lie on its
// sides moves onto the walled side.
fn held_left(ring: &[[f64; 2]], seam: &Seam, p: [f64; 2]) -> bool {
    let (a, b) = ([seam.a[0], seam.a[2]], [seam.b[0], seam.b[2]]);
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) > 0.0
        && polygon_holds(ring, p[0], p[1])
}

// Whether two sides lie on one line, exactly.
fn collinear(s: &Seam, t: &Seam) -> bool {
    let (a, b) = ([s.a[0], s.a[2]], [s.b[0], s.b[2]]);
    let orient = |p: [f64; 3]| (b[0] - a[0]) * (p[2] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    orient(t.a) == 0.0 && orient(t.b) == 0.0
}

// Whether the XZ point lies on the seam's line, exactly, on the segment or less than `spacing`
// past one of its ends.
fn on_line_near(p: [f64; 2], seam: &Seam, spacing: f64) -> bool {
    let (a, b) = ([seam.a[0], seam.a[2]], [seam.b[0], seam.b[2]]);
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    if dx * (p[1] - a[1]) - dz * (p[0] - a[0]) != 0.0 {
        return false;
    }
    let len = (dx * dx + dz * dz).sqrt();
    let along = ((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / len;
    along > -spacing && along < len + spacing
}

// The point where the walled sides `sides` meet: the end of one of them (in their order) that
// lies nearest every one, within `MEET_M` of each: a shared corner, a ramp's side line starting
// on its pad's front side, or a few millimetres from the pad's corner (`resolve_ramps` puts a
// ruling within 5 cm of it). `None` where they do not meet.
fn meeting<'a>(sides: &[u32], seam: impl Fn(u32) -> &'a Seam) -> Option<[f64; 2]> {
    let xz = |p: [f64; 3]| [p[0], p[2]];
    let reach = |p: [f64; 2]| {
        (sides.iter())
            .map(|&w| seam(w).at(p[0], p[1]).distance)
            .fold(0.0, f64::max)
    };
    (sides.iter())
        .flat_map(|&w| [xz(seam(w).a), xz(seam(w).b)])
        .map(|p| (reach(p), p))
        .filter(|&(distance, _)| distance <= MEET_M)
        .reduce(|best, next| if next.0 < best.0 { next } else { best })
        .map(|(_, p)| p)
}

// The triangles about the marked points, each sent to a corner where its points would otherwise
// leave it area. First the tile-side rule near an end ([`tile_side_near_end`]): a triangle
// straddling a walled side with an unmoved point on the tile's side, where a true end of that
// side stands in the second cell from its crossing, sends all its marked points to the
// crossing, an end's too. Then, in the other triangles, an end's points keep their end; a
// triangle straddling one walled side with an unmoved point on the tile's side sends its other
// marked points to where that side crosses the tile side ([`tile_side_corner`]); a triangle
// whose marks name two walled sides meeting at a corner (points at an end name none) sends them,
// but the points the first rule took, to that corner, which lies on both sides' lines. A
// triangle whose marks name sides that do not meet, or a point two such triangles would send to
// two corners, is counted and left. Last, where the first rule took points from an end, its pad
// twin moves on ([`lattice_twins`], [`chain_twins`]). `O(marked triangles x (log marks + corners
// + walled sides x region corners) + ends x walled sides + TWIN_STEPS x marked triangles x (log
// marks + walled sides x setters))`, allocation-free once warm.
fn resolve_corners<B, R>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
    counts: &mut PadCounts,
) {
    let PadWallScratch {
        walled,
        setters,
        regions,
        marks,
        triangles,
        retargets,
        taken,
        stripped,
        twins,
        corners,
        near_side,
        ..
    } = scratch;
    triangles.clear();
    retargets.clear();
    retargets.extend(marks.iter().map(|m| m.corner));
    taken.clear();
    taken.resize(marks.len(), NO_ROW);
    // The ends' corners (`end_vertices`) come first; a point at one keeps it.
    let ends = corners.len() as u32;
    stripped.clear();
    stripped.resize(ends as usize, false);
    let width = inputs.lattice.0.len() as u32;
    // Every triangle with a marked vertex (marks never lie on the lattice's outer lines).
    for m in marks.iter() {
        let (i, j) = (m.point % width, m.point / width);
        for (ci, cj) in [(i - 1, j - 1), (i, j - 1), (i - 1, j), (i, j)] {
            let cell = cj * width + ci;
            for upper in 0..2 {
                let corners_of = triangle_points(cell, upper, width);
                if corners_of.contains(&m.point) {
                    triangles.push(2 * cell + upper);
                }
            }
        }
    }
    triangles.sort_unstable();
    triangles.dedup();
    let find = |marks: &[Mark], point: u32| marks.binary_search_by_key(&point, |m| m.point).ok();
    let corner_of = |corners: &mut Vec<[f64; 3]>, key: [f64; 3]| {
        (match corners.iter().position(|c| c[..2] == key[..2]) {
            Some(index) => index,
            None => {
                corners.push(key);
                corners.len() - 1
            }
        }) as u32
    };
    // The tile-side rule near an end runs first: it wins over the end's claim and the corner rule.
    for triangle in triangles.iter_mut() {
        let points = triangle_points(*triangle / 2, *triangle % 2, width);
        let found = points.map(|point| find(marks, point));
        let near = tile_side_near_end(
            inputs,
            (&walled[..], &regions[..]),
            marks,
            (&corners[..], ends, &near_side[..]),
            points,
            found,
        );
        let Some((key, end)) = near else {
            continue;
        };
        let index = corner_of(corners, key);
        for &k in found.iter().flatten() {
            // A point taken to a crossing keeps it (`TERRAIN-84`: an end whose two sides cross
            // the tile side, a triangle with points at both lies along the tile side).
            if taken[k] == NO_ROW {
                (retargets[k], taken[k]) = (index, end);
            }
        }
        stripped[end as usize] = true;
        *triangle |= TAKEN;
    }
    for &triangle in triangles.iter().filter(|&&triangle| triangle & TAKEN == 0) {
        let points = triangle_points(triangle / 2, triangle % 2, width);
        let found = points.map(|point| find(marks, point));
        let crossing = tile_side_corner(inputs, walled, regions, marks, points, found);
        if let Some(key) = crossing {
            let index = corner_of(corners, key);
            for &k in found.iter().flatten() {
                if retargets[k] == NO_ROW {
                    retargets[k] = index;
                }
            }
            continue;
        }
        // The triangle's sides, in the order of its marks, at most three; a point already at an
        // end lies on every side meeting there and names none.
        let mut sides = [NO_ROW; 3];
        let mut count = 0;
        for &k in found.iter().flatten() {
            if marks[k].corner != NO_ROW {
                continue;
            }
            if !sides[..count].contains(&marks[k].side) {
                sides[count] = marks[k].side;
                count += 1;
            }
        }
        let seam = |k: usize| &walled[sides[k] as usize].side.seam;
        if count < 2 || (count == 2 && collinear(seam(0), seam(1))) {
            // Points moved onto one line: the triangle has no area.
            continue;
        }
        let Some(corner) = meeting(&sides[..count], |w| &walled[w as usize].side.seam) else {
            counts.unresolved += 1;
            continue;
        };
        // Sides meeting past the tile's side (a turned pad's corner standing into the next
        // tile; `TERRAIN-84`): in the tile each ends where it crosses the tile side, and each
        // point goes to its own side's crossing nearest that corner, a line along the tile side.
        if !in_rect(tile_rect(inputs.tile), corner) {
            for &k in found.iter().flatten() {
                if taken[k] != NO_ROW || retargets[k] != NO_ROW {
                    continue;
                }
                let side = &walled[marks[k].side as usize];
                let crossing = [side.range.0, side.range.1]
                    .into_iter()
                    .filter(|&t| t != 0.0 && t != 1.0)
                    .map(|t| onto_tile_side(inputs.tile, point_at(&side.side.seam, t)))
                    .min_by(|a, b| {
                        let to = |q: &(f64, f64, f64)| (q.0 - corner[0]).hypot(q.1 - corner[1]);
                        to(a).total_cmp(&to(b))
                    });
                if let Some((x, z, h)) = crossing {
                    retargets[k] = corner_of(corners, [x, z, h]);
                }
            }
            continue;
        }
        let key = [
            corner[0],
            corner[1],
            seam_height(seam(0), corner[0], corner[1]),
        ];
        let index = corner_of(corners, key);
        for &k in found.iter().flatten().filter(|&&k| taken[k] == NO_ROW) {
            if retargets[k] == NO_ROW || retargets[k] == index {
                retargets[k] = index;
            } else if retargets[k] >= ends {
                counts.unresolved += 1;
            }
        }
    }
    let at_side = stripped.iter().filter(|&&stripped| stripped).count() as u32;
    if at_side > 0 {
        counts.ends_at_side += at_side;
        lattice_twins(
            inputs, walled, marks, retargets, taken, stripped, corners, twins,
        );
        let placed = (&walled[..], &setters[..], &corners[..]);
        chain_twins(inputs, placed, marks, triangles, retargets, taken, twins);
    }
    for (m, &corner) in marks.iter_mut().zip(retargets.iter()) {
        m.corner = corner;
    }
}

// The wedge rule (`TERRAIN-84`): where both sides of an end cross the tile side near it (a turned
// pad's corner standing into the tile), the tile-side rule near an end takes the end's points to
// both crossings, and the triangle with a point at each crossing and one at the end is the pad's
// wedge in plan: its points take the pad's height (each its corner's pad twin). Where a triangle
// about one of them then holds two points off that corner on the bank's side (marked so, or
// unmarked outside the end's site), the nearer one free to move goes to the corner on the bank's
// side, so no bank triangle sinks to the pad's height there. Runs on `resolve_corners`'
// targets; marks stay one a point, sorted. Nothing where no end's points were taken, else
// `O(marked triangles x log marks + twins x (log marks + sites x their corners))`,
// allocation-free once warm.
fn wedge_twins<B, R: Fn(usize) -> bool>(inputs: &PadInputs<'_, B, R>, scratch: &mut PadWallScratch) {
    let PadWallScratch {
        walled,
        marks,
        triangles,
        taken,
        stripped,
        twins,
        corners,
        ..
    } = scratch;
    twins.clear();
    // Only an end whose points the tile-side rule took has crossings to span.
    if !stripped.iter().any(|&stripped| stripped) {
        return;
    }
    let width = inputs.lattice.0.len() as u32;
    let find = |marks: &[Mark], point: u32| marks.binary_search_by_key(&point, |m| m.point).ok();
    for &triangle in triangles.iter() {
        let triangle = triangle & !TAKEN;
        let points = triangle_points(triangle / 2, triangle % 2, width);
        let [Some(a), Some(b), Some(c)] = points.map(|point| find(marks, point)) else {
            continue;
        };
        // The end, the points at its two crossings and the one at the end, in some order.
        let Some(end) = [a, b, c].into_iter().map(|k| taken[k]).find(|&end| end != NO_ROW) else {
            continue;
        };
        let at_end = |k: usize| taken[k] == NO_ROW && marks[k].corner == end;
        let crossing = |k: usize| taken[k] == end;
        let [ca, cb, cc] = [a, b, c].map(|k| marks[k].corner);
        let wedge = [a, b, c].into_iter().filter(|&k| at_end(k)).count() == 1
            && [a, b, c].into_iter().filter(|&k| crossing(k)).count() == 2
            && ca != cb
            && cb != cc
            && ca != cc;
        if wedge {
            for k in [a, b, c] {
                marks[k].inside = true;
                twins.push(k as u32);
            }
        }
    }
    if twins.is_empty() {
        return;
    }
    twins.sort_unstable();
    twins.dedup();
    bank_beside_twins(inputs, walled, corners, marks, twins);
}

// The wedge at a tile side (`TERRAIN-87`): where a turned pad's corner stands into the tile and
// both its sides cross the tile side with two lattice points or more between the crossings, the
// exact tile sides ([`side_points`]) send two neighbouring tile-side points of the pad's class to
// the two crossings. The triangle inside the tile on their lattice edge is then the pad's wedge:
// its third point, free of the tile's sides and roads, moves to the corner in the pad's class,
// so the corner's tip is drawn flat (at 44 to 60 degrees the corner's cell may hold no point of
// the pad, and the bank buried the tip with a fin across it). The bank beside it follows
// ([`bank_beside_twins`]). Nothing where the triangle is already a wedge (the wedge rule of
// [`wedge_twins`]) or the sides meet outside the tile. Runs after [`side_points`]; marks stay one
// a point, sorted. `O(tile-side points moved x (log marks + walled sides + corners) + twins x
// (log marks + sites x their corners))`, allocation-free once warm.
fn tile_side_wedges<B, R: Fn(usize) -> bool>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
) {
    let PadWallScratch {
        walled,
        marks,
        corners,
        sided,
        twins,
        ..
    } = scratch;
    twins.clear();
    let (xs, zs) = inputs.lattice;
    let width = xs.len();
    let (m0, m1) = (1, width - 2);
    let rect = tile_rect(inputs.tile);
    let find = |marks: &[Mark], point: u32| marks.binary_search_by_key(&point, |m| m.point).ok();
    for (k, &(point, w, inside, _, key)) in sided.iter().enumerate() {
        let (i, j) = (point as usize % width, point as usize / width);
        // The next tile-side point along the side (`sided` is sorted by point).
        let along_z = i == m0 || i == m1;
        let next = if along_z { point as usize + width } else { point as usize + 1 };
        let Some(&(_, v, next_inside, _, next_key)) =
            sided[k + 1..].iter().find(|entry| entry.0 as usize == next)
        else {
            continue;
        };
        if !inside || !next_inside || v == w || key[..2] == next_key[..2] {
            continue;
        }
        let pair = [w, v];
        let Some(end) = meeting(&pair, |w| &walled[w as usize].side.seam) else {
            continue;
        };
        if !in_rect(rect, end) {
            continue;
        }
        // The triangle inside the tile on the edge from `(i, j)` to the next point.
        let (a, c) = match (i, j) {
            (i, j) if i == m0 => (i + 1, j + 1),
            (i, j) if i == m1 => (i - 1, j),
            (i, j) if j == m0 => (i + 1, j + 1),
            (i, j) => (i, j - 1),
        };
        let third = (c * width + a) as u32;
        if a <= m0 || a >= m1 || c <= m0 || c >= m1 || (inputs.covered)(third as usize) {
            continue;
        }
        let corner = match corners.iter().position(|q| (q[0] - end[0]).hypot(q[1] - end[1]) <= MEET_M) {
            Some(index) => index,
            None => {
                let h = seam_height(&walled[w as usize].side.seam, end[0], end[1]);
                corners.push([end[0], end[1], h]);
                corners.len() - 1
            }
        } as u32;
        match find(marks, third) {
            Some(index) if marks[index].inside && marks[index].corner == corner => continue,
            Some(index) => {
                (marks[index].corner, marks[index].inside, marks[index].side) = (corner, true, w);
            }
            None => {
                let at = [xs[a], zs[c]];
                marks.push(Mark {
                    point: third,
                    side: w,
                    inside: true,
                    distance: (at[0] - end[0]).hypot(at[1] - end[1]),
                    strip: false,
                    corner,
                    row: NO_ROW,
                    at: [0.0; 2],
                    height: 0.0,
                });
                marks.sort_unstable_by_key(|m| m.point);
            }
        }
        // By point until the marks stop moving.
        twins.push(third);
    }
    if twins.is_empty() {
        return;
    }
    twins.sort_unstable();
    twins.dedup();
    for twin in twins.iter_mut() {
        *twin = find(marks, *twin).map_or(NO_ROW, |index| index as u32);
    }
    bank_beside_twins(inputs, walled, corners, marks, twins);
}

// The bank beside each pad twin `twins` (mark indices; marks one a point, sorted) at its end
// corner: where a triangle about it holds two points off that corner on the bank's side (marked
// so, or unmarked outside the twin's site), the nearer one free to move goes to the corner on the
// bank's side, so no bank triangle sinks to the pad's height there. Marks stay one a point,
// sorted. `O(twins x (log marks + sites x their corners))`, allocation-free once warm.
fn bank_beside_twins<B, R: Fn(usize) -> bool>(
    inputs: &PadInputs<'_, B, R>,
    walled: &[Walled],
    corners: &[[f64; 3]],
    marks: &mut Vec<Mark>,
    twins: &[u32],
) {
    let width = inputs.lattice.0.len() as u32;
    let find = |marks: &[Mark], point: u32| marks.binary_search_by_key(&point, |m| m.point).ok();
    let (xs, zs) = inputs.lattice;
    let (m0, m1) = (1, width - 2);
    let at = |point: u32| [xs[(point % width) as usize], zs[(point / width) as usize]];
    let free = |point: u32| {
        let (i, j) = (point % width, point / width);
        i > m0 && i < m1 && j > m0 && j < m1 && !(inputs.covered)(point as usize)
    };
    // Marks appended here follow the sorted ones until the end.
    let sorted = marks.len();
    let lookup = |marks: &[Mark], point: u32| {
        find(&marks[..sorted], point)
            .or_else(|| (marks[sorted..].iter()).position(|m| m.point == point).map(|k| sorted + k))
    };
    for &t in twins.iter() {
        let (twin, end) = (marks[t as usize], marks[t as usize].corner);
        let site = walled[twin.side as usize].side.site;
        let e = corners[end as usize];
        let (i, j) = (twin.point % width, twin.point / width);
        for (ci, cj) in [(i - 1, j - 1), (i, j - 1), (i - 1, j), (i, j)] {
            for upper in 0..2 {
                let points = triangle_points(cj * width + ci, upper, width);
                if !points.contains(&twin.point) {
                    continue;
                }
                let mut others = points.into_iter().filter(|&p| p != twin.point);
                let (u, v) = (others.next().unwrap_or(twin.point), others.next().unwrap_or(twin.point));
                let state = |marks: &[Mark], p: u32| match lookup(marks, p) {
                    Some(k) => (marks[k].corner == end, !marks[k].inside),
                    None => {
                        let q = at(p);
                        let own = inputs.sites.hold_owner_at(q[0], q[1]);
                        (false, !own.is_some_and(|(owner, _)| owner == site))
                    }
                };
                let (su, sv) = (state(marks, u), state(marks, v));
                if su.0 || sv.0 || !su.1 || !sv.1 {
                    continue;
                }
                let distance = |p: u32| (at(p)[0] - e[0]).hypot(at(p)[1] - e[1]);
                let Some(moved) = [u, v]
                    .into_iter()
                    .filter(|&p| free(p))
                    .min_by(|&p, &q| distance(p).total_cmp(&distance(q)).then(p.cmp(&q)))
                else {
                    continue;
                };
                match lookup(marks, moved) {
                    Some(k) => (marks[k].corner, marks[k].inside) = (end, false),
                    None => marks.push(Mark {
                        point: moved,
                        side: twin.side,
                        inside: false,
                        distance: distance(moved),
                        strip: false,
                        corner: end,
                        row: NO_ROW,
                        at: [0.0; 2],
                        height: 0.0,
                    }),
                }
            }
        }
    }
    if marks.len() > sorted {
        marks.sort_unstable_by_key(|m| m.point);
    }
}

// Each end the tile-side rule took points from that lies on a lattice point whose mark is still
// the end's, where the pad holds the lattice cell below and left of that point: the point becomes
// the end's pad twin (the seam's height at the end), in `twins`. Of the six triangles about the
// point only that cell's two have no other vertex at the end (the end's cell lies above and right
// of it), so elsewhere the point stays the bank's. `O(ends x (log marks + walled sides + sites x
// their corners))`.
#[allow(clippy::too_many_arguments)]
fn lattice_twins<B, R>(
    inputs: &PadInputs<'_, B, R>,
    walled: &[Walled],
    marks: &mut [Mark],
    retargets: &[u32],
    taken: &[u32],
    stripped: &[bool],
    corners: &[[f64; 3]],
    twins: &mut Vec<u32>,
) {
    let (xs, zs) = inputs.lattice;
    let width = xs.len();
    twins.clear();
    twins.resize(stripped.len(), NO_ROW);
    for (end, _) in stripped
        .iter()
        .enumerate()
        .filter(|(_, stripped)| **stripped)
    {
        let c = corners[end];
        let (Ok(i), Ok(j)) = (
            xs.binary_search_by(|v| v.total_cmp(&c[0])),
            zs.binary_search_by(|v| v.total_cmp(&c[1])),
        ) else {
            continue;
        };
        let point = (j * width + i) as u32;
        let Ok(k) = marks.binary_search_by_key(&point, |m| m.point) else {
            continue;
        };
        if retargets[k] != end as u32 || taken[k] != NO_ROW {
            continue;
        }
        let half = 0.5 * (xs[2] - xs[1]);
        let p = [c[0] - half, c[1] - half];
        let site = walled[marks[k].side as usize].side.site;
        let own = (inputs.sites.hold_owner_at(p[0], p[1])).is_some_and(|(at, _)| at == site);
        let meeting = (walled.iter().map(|other| &other.side.seam))
            .filter(|other| other.at(c[0], c[1]).distance <= MEET_M);
        if pad_side_of_end(p, own, meeting) {
            marks[k].inside = true;
            twins[end] = k as u32;
        }
    }
}

// The end's pad twin moves on from a tile side: a triangle with a point the tile-side rule took
// from an end and a point at that end sends its third marked point to the end, keeping its pad
// or bank side, at most `TWIN_STEPS` steps; else the triangle would hold the end's height and a
// point off it over the pad. Through an end's own lattice point (its pad twin, `lattice_twins`)
// only a point standing above the pad moves. `O(TWIN_STEPS x marked triangles x (log marks +
// walled sides x setters))`.
#[allow(clippy::too_many_arguments)]
fn chain_twins<B, R>(
    inputs: &PadInputs<'_, B, R>,
    placed: (&[Walled], &[u32], &[[f64; 3]]),
    marks: &[Mark],
    triangles: &[u32],
    retargets: &mut [u32],
    taken: &[u32],
    twins: &[u32],
) {
    let width = inputs.lattice.0.len() as u32;
    let find = |point: u32| marks.binary_search_by_key(&point, |m| m.point).ok();
    for _ in 0..TWIN_STEPS {
        let mut moved = false;
        for &triangle in triangles {
            let triangle = triangle & !TAKEN;
            let points = triangle_points(triangle / 2, triangle % 2, width);
            let [Some(a), Some(b), Some(c)] = points.map(find) else {
                continue;
            };
            for (x, e, third) in [
                (a, b, c),
                (a, c, b),
                (b, a, c),
                (b, c, a),
                (c, a, b),
                (c, b, a),
            ] {
                let end = taken[x];
                if end == NO_ROW
                    || retargets[e] != end
                    || retargets[third] == end
                    || taken[third] != NO_ROW
                {
                    continue;
                }
                if twins[end as usize] == e as u32
                    && !stands_above(inputs, placed, &marks[third], retargets[third])
                {
                    continue;
                }
                retargets[third] = end;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

// Whether the mark `m` (its corner retarget `corner`) stands above its side's seam where it moves
// to: a bank point whose wall top there rises above the pad. As `place_marks` places it.
fn stands_above<B, R>(
    inputs: &PadInputs<'_, B, R>,
    (walled, setters, corners): (&[Walled], &[u32], &[[f64; 3]]),
    m: &Mark,
    corner: u32,
) -> bool {
    if m.inside {
        return false;
    }
    let origin = inputs.tile.origin();
    let local = |x: f64, z: f64| [(x - origin[0]) as f32, (z - origin[1]) as f32];
    let seam = &walled[m.side as usize].side.seam;
    let row = if corner == NO_ROW {
        let ([ax, az], [bx, bz]) = (local(seam.a[0], seam.a[2]), local(seam.b[0], seam.b[2]));
        [ax, az, bx, bz]
    } else {
        let [x, z] = local(corners[corner as usize][0], corners[corner as usize][1]);
        [x, z, x, z]
    };
    let (xs, zs) = inputs.lattice;
    let width = xs.len();
    let (i, j) = (m.point as usize % width, m.point as usize / width);
    let at = moved_to(row, local(xs[i], zs[j]));
    let (x, z) = (origin[0] + f64::from(at[0]), origin[1] + f64::from(at[1]));
    let height = mark_height(inputs, walled, setters, m, corner != NO_ROW, (x, z));
    height > seam_height(seam, x, z)
}

// A placed mark's height where it moves to, `(x, z)`: the seam's on the region side, else the
// wall's top (`at_corner`: the highest top of the walled sides meeting there, as the one the
// point crossed may be the side whose outside a ramp holds).
fn mark_height<B, R>(
    inputs: &PadInputs<'_, B, R>,
    walled: &[Walled],
    setters: &[u32],
    m: &Mark,
    at_corner: bool,
    (x, z): (f64, f64),
) -> f64 {
    let side = &walled[m.side as usize];
    let top = |side: &Walled| {
        let listed = &setters[side.setters.0 as usize..side.setters.1 as usize];
        let h = seam_height(&side.side.seam, x, z);
        wall_top(
            &side.side,
            h,
            (x, z),
            (inputs.seams, listed),
            inputs.sites,
            inputs.portals,
        )
    };
    if m.inside {
        seam_height(&side.side.seam, x, z)
    } else if !at_corner {
        top(side)
    } else {
        (walled.iter())
            .filter(|other| other.side.seam.at(x, z).distance <= MEET_M)
            .map(top)
            .fold(top(side), f64::max)
    }
}

// The tile-side rule near an end for the triangle of lattice points `points` (texels; `found`
// their marks): where an unmarked point of it lies on the tile's side, a mark names a walled side
// (its own, or for an end's point a side through its end), the triangle's points lie on both
// sides of that side, the side's part crosses the tile side within `SIDE_REACH` cells of that
// point, and a true end of the side stands more than one (or, within a cell of the tile side,
// any; `TERRAIN-84`) and at most `END_REACH` cells from the crossing: the crossing (world
// `[x, z, h]`) and that end's corner. `None` otherwise, the side crossing nearest that point
// deciding (the first of equals; `TERRAIN-84`: where both sides of an end cross the tile side,
// each triangle goes to its own crossing). `O(marks x walled sides x (region corners + ends))`.
fn tile_side_near_end<B, R>(
    inputs: &PadInputs<'_, B, R>,
    (walled, regions): (&[Walled], &[[f64; 2]]),
    marks: &[Mark],
    (corners, ends, near_side): (&[[f64; 3]], u32, &[bool]),
    points: [u32; 3],
    found: [Option<usize>; 3],
) -> Option<([f64; 3], u32)> {
    let (xs, zs) = inputs.lattice;
    let width = xs.len() as u32;
    let (m0, m1) = (1, width - 2);
    let at = |point: u32| [xs[(point % width) as usize], zs[(point / width) as usize]];
    let on_tile_side = |point: u32| {
        let (i, j) = (point % width, point / width);
        i == m0 || i == m1 || j == m0 || j == m1
    };
    let kept = (0..3).find(|&v| found[v].is_none() && on_tile_side(points[v]))?;
    let p = at(points[kept]);
    let spacing = xs[2] - xs[1];
    let distance = |q: (f64, f64, f64)| (q.0 - p[0]).hypot(q.1 - p[1]);
    let mut nearest: Option<((f64, f64, f64), usize)> = None;
    for &k in found.iter().flatten() {
        let m = &marks[k];
        for (w, side) in walled.iter().enumerate() {
            let seam = &side.side.seam;
            let names = if m.corner == NO_ROW {
                m.side == w as u32
            } else {
                let c = corners[m.corner as usize];
                seam.at(c[0], c[1]).distance <= MEET_M
            };
            if !names {
                continue;
            }
            let ring = &regions[side.region.0 as usize..side.region.1 as usize];
            let inside = |v: usize| match found[v] {
                Some(k) => marks[k].inside,
                None => held_left(ring, seam, at(points[v])),
            };
            if (0..3).all(inside) || !(0..3).any(inside) {
                continue;
            }
            // The side's clipped ends on the tile's side (a parameter inside `(0, 1)`).
            let crossing = [side.range.0, side.range.1]
                .into_iter()
                .filter(|&t| t != 0.0 && t != 1.0)
                .map(|t| onto_tile_side(inputs.tile, point_at(seam, t)))
                .filter(|&q| distance(q) <= SIDE_REACH * spacing)
                .min_by(|a, b| distance(*a).total_cmp(&distance(*b)));
            if let Some(q) = crossing
                && nearest.is_none_or(|(best, _)| distance(q) < distance(best))
            {
                nearest = Some((q, w));
            }
        }
    }
    let ((x, z, h), w) = nearest?;
    let (seam, range) = (&walled[w].side.seam, walled[w].range);
    // The side's true end in the tile within reach of the crossing, an end's corner. An end
    // within a cell of the tile side stands in its strip's pair's cell, a cell further on
    // (`TERRAIN-84`).
    let end = [(seam.a, range.0 == 0.0), (seam.b, range.1 == 1.0)]
        .into_iter()
        .filter(|&(_, whole)| whole)
        .find_map(|(e, _)| {
            let reach = (e[0] - x).hypot(e[2] - z) / spacing;
            let index = (corners[..ends as usize].iter())
                .position(|c| (c[0] - e[0]).hypot(c[1] - e[2]) <= MEET_M)?;
            (reach <= END_REACH && (reach > 1.0 || near_side[index])).then_some(index)
        });
    // Elsewhere the plain tile-side rule.
    end.map(|end| ([x, z, h], end as u32))
}

// The tile-side rule for the triangle of lattice points `points` (texels; `found` their marks):
// where its marks other than an end's name one walled side (or several that do not meet in the
// tile), its points lie on both sides of such a side (a mark by its flag, an unmarked point by
// `held_left`) and one unmarked point lies on the tile's side, the point (world `[x, z, h]`)
// where such a side's part in the tile crosses the tile's side nearest that point. `None`
// otherwise, or where the side's part ends inside the tile.
fn tile_side_corner<B, R>(
    inputs: &PadInputs<'_, B, R>,
    walled: &[Walled],
    regions: &[[f64; 2]],
    marks: &[Mark],
    points: [u32; 3],
    found: [Option<usize>; 3],
) -> Option<[f64; 3]> {
    let (xs, zs) = inputs.lattice;
    let width = xs.len() as u32;
    let (m0, m1) = (1, width - 2);
    let at = |point: u32| [xs[(point % width) as usize], zs[(point / width) as usize]];
    let on_tile_side = |point: u32| {
        let (i, j) = (point % width, point / width);
        i == m0 || i == m1 || j == m0 || j == m1
    };
    let kept = (0..3).find(|&v| found[v].is_none() && on_tile_side(points[v]))?;
    // The sides the marks other than an end's name, at most three.
    let mut sides = [NO_ROW; 3];
    let mut count = 0;
    for &k in found.iter().flatten().filter(|&&k| marks[k].corner == NO_ROW) {
        if !sides[..count].contains(&marks[k].side) {
            sides[count] = marks[k].side;
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    // Sides meeting at a corner in the tile are the corner rule's (`TERRAIN-84`: sides meeting
    // past the tile side, a turned pad's corner standing into the next tile, are each this rule's).
    if count > 1 {
        let rect = tile_rect(inputs.tile);
        let corner = meeting(&sides[..count], |w| &walled[w as usize].side.seam);
        if corner.is_none_or(|c| in_rect(rect, c)) {
            return None;
        }
    }
    // Of the sides the triangle's points lie on both sides of, the clipped end on the tile's side
    // (a parameter inside `(0, 1)`) nearest the kept point.
    let p = at(points[kept]);
    let distance = |q: &(f64, f64, f64)| (q.0 - p[0]).hypot(q.1 - p[1]);
    (sides[..count].iter())
        .filter_map(|&w| {
            let side = &walled[w as usize];
            let ring = &regions[side.region.0 as usize..side.region.1 as usize];
            let seam = &side.side.seam;
            let inside = |v: usize| match found[v] {
                Some(k) => marks[k].inside,
                None => held_left(ring, seam, at(points[v])),
            };
            if (0..3).all(inside) || !(0..3).any(inside) {
                return None;
            }
            [
                (side.range.0, side.range.0 != 0.0),
                (side.range.1, side.range.1 != 1.0),
            ]
            .into_iter()
            .filter(|&(_, crosses)| crosses)
            .map(|(t, _)| onto_tile_side(inputs.tile, point_at(seam, t)))
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        })
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .map(|(x, z, h)| [x, z, h])
}

// The texels of triangle `upper` (0 below the cell's diagonal, 1 above) of the cell whose lower
// corner is texel `cell`.
fn triangle_points(cell: u32, upper: u32, width: u32) -> [u32; 3] {
    if upper == 0 {
        [cell, cell + 1, cell + width + 1]
    } else {
        [cell, cell + width, cell + width + 1]
    }
}

/// The shader's move of a marked vertex (`terrain_cells.gdshaderinc`, round W2b): the nearest
/// point of the row's segment `[ax, az, bx, bz]` to the vertex's tile-local position `p`, in
/// `f32` with the clamps of `cell_segment_at`; a corner row's two points are equal.
pub(super) fn moved_to(row: [f32; 4], p: [f32; 2]) -> [f32; 2] {
    let a = [row[0], row[1]];
    let ab = [row[2] - row[0], row[3] - row[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    if len2 <= 0.0 {
        return a;
    }
    let t = ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2;
    if t <= 0.0 {
        a
    } else if t >= 1.0 {
        [row[2], row[3]]
    } else {
        [a[0] + ab[0] * t, a[1] + ab[1] * t]
    }
}

// A point placed at a crossing of the tile's side on the bank's side whose drawn triangles of
// nonzero area all lie on its own site's pad or ramp (their centroids held by it) takes the
// seam's height there (`TERRAIN-87`): the corner rules choose a point's class from where it
// stands, and beside a corner standing into the tile a point just outside one side may draw only
// the pad between the crossing and the corner, which the bank's height buried. A point with any
// triangle off the pad keeps the bank's, so does one whose pad height would add a step to a mark
// at its place in a tile side's plane (a fin; where a wall passes a tile's corner cell), and a
// tile side's points keep theirs. Runs on the placed targets, so the classes move no point.
// `O(points at crossings x (log marks + sites x their corners))`, allocation-free.
fn pad_corner_points<B, R>(inputs: &PadInputs<'_, B, R>, scratch: &mut PadWallScratch) {
    let PadWallScratch { walled, marks, .. } = scratch;
    let (xs, zs) = inputs.lattice;
    let width = xs.len() as u32;
    let origin = inputs.tile.origin();
    let side_line = |v: f32| v == 0.0 || v == TILE_M as f32;
    for k in 0..marks.len() {
        let m = marks[k];
        // Points placed at a crossing of the tile's side only (ends inside the tile keep the
        // corner rules' classes).
        if m.inside || m.corner == NO_ROW || m.row == NO_ROW || !m.at.into_iter().any(side_line) {
            continue;
        }
        let place = |point: u32| match marks.binary_search_by_key(&point, |m| m.point) {
            Ok(index) if marks[index].row != NO_ROW => {
                let at = marks[index].at;
                [origin[0] + f64::from(at[0]), origin[1] + f64::from(at[1])]
            }
            _ => [xs[(point % width) as usize], zs[(point / width) as usize]],
        };
        let site = walled[m.side as usize].side.site;
        let (i, j) = (m.point % width, m.point / width);
        // A tile side's points are the exact tile sides' alone, the same at every level.
        if i == 1 || j == 1 || i == width - 2 || j == width - 2 {
            continue;
        }
        let seam = &walled[m.side as usize].side.seam;
        let pad = seam_height(
            seam,
            origin[0] + f64::from(m.at[0]),
            origin[1] + f64::from(m.at[1]),
        );
        // A step between two marks at one place: a vertical triangle.
        let step = |a: f64, b: f64| (a - b).abs() > LEAST_WALL_M;
        let (mut drawn, mut on_pad, mut fins) = (false, true, 0i32);
        'triangles: for (ci, cj) in [(i - 1, j - 1), (i, j - 1), (i - 1, j), (i, j)] {
            for upper in 0..2 {
                let points = triangle_points(cj * width + ci, upper, width);
                if !points.contains(&m.point) {
                    continue;
                }
                let [a, b, c] = points.map(place);
                let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                if area.abs() >= 1.0e-9 {
                    drawn = true;
                    let centroid = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
                    let held = inputs.sites.hold_owner_at(centroid[0], centroid[1]);
                    on_pad = held.is_some_and(|(owner, _)| owner == site);
                    if !on_pad {
                        break 'triangles;
                    }
                    continue;
                }
                // A triangle in a tile side's plane: the pad's height must not add a fin there,
                // a step to another mark at the point's place.
                let rect = tile_rect(inputs.tile);
                let on_side = |axis: usize| {
                    [a, b, c].iter().all(|p| p[axis] == rect[axis])
                        || [a, b, c].iter().all(|p| p[axis] == rect[axis + 2])
                };
                if !(on_side(0) || on_side(1)) {
                    continue;
                }
                for other in points.into_iter().filter(|&q| q != m.point) {
                    if let Ok(o) = marks.binary_search_by_key(&other, |m| m.point)
                        && marks[o].row != NO_ROW
                        && marks[o].at == m.at
                    {
                        fins += i32::from(step(marks[o].height, pad))
                            - i32::from(step(marks[o].height, m.height));
                    }
                }
            }
        }
        if drawn && on_pad && fins <= 0 {
            (marks[k].inside, marks[k].height) = (true, pad);
        }
    }
}

// Places every marked point: names the rows (the walled sides any point moves onto, in canonical
// order, then the corners) into `rows`, and each mark's row, target and the height there. Marks
// past the row capacity stay unplaced (counted).
fn place_marks<B, R>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
    rows: &mut Vec<[f32; 4]>,
    counts: &mut PadCounts,
) {
    rows.clear();
    let PadWallScratch {
        walled,
        setters,
        marks,
        corners,
        ..
    } = scratch;
    let origin = inputs.tile.origin();
    let local = |x: f64, z: f64| [(x - origin[0]) as f32, (z - origin[1]) as f32];
    for m in marks.iter().filter(|m| m.corner == NO_ROW) {
        walled[m.side as usize].row = 0;
    }
    for side in walled.iter_mut().filter(|side| side.row != NO_ROW) {
        side.row = rows.len() as u32;
        let seam = &side.side.seam;
        let ([ax, az], [bx, bz]) = (local(seam.a[0], seam.a[2]), local(seam.b[0], seam.b[2]));
        rows.push([ax, az, bx, bz]);
    }
    let first_corner = rows.len() as u32;
    rows.extend(corners.iter().map(|c| {
        let [x, z] = local(c[0], c[1]);
        [x, z, x, z]
    }));
    let (xs, zs) = inputs.lattice;
    let width = xs.len();
    for m in marks.iter_mut() {
        let row = if m.corner == NO_ROW {
            walled[m.side as usize].row
        } else {
            first_corner + m.corner
        };
        if row as usize >= PAD_ROW_CAPACITY {
            counts.overflow += 1;
            continue;
        }
        let (i, j) = (m.point as usize % width, m.point as usize / width);
        let at = moved_to(rows[row as usize], local(xs[i], zs[j]));
        let (x, z) = (origin[0] + f64::from(at[0]), origin[1] + f64::from(at[1]));
        let height = mark_height(inputs, walled, setters, m, m.corner != NO_ROW, (x, z));
        (m.row, m.at, m.height) = (row, at, height);
        counts.marks += 1;
    }
}

// The faces of every walled side: through its part's ends in the tile and its moved points on
// the bank side, in order along it, a face where either end stands above the seam.
fn faces<B: Fn(usize, usize) -> f64, R>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
    drawing: (&[[f32; 4]], &[[f32; 4]]),
    walls: &mut Vec<WallFace>,
) {
    let PadWallScratch {
        walled,
        setters,
        marks,
        corners,
        faces,
        ..
    } = scratch;
    let origin = inputs.tile.origin();
    let local = |x: f64, z: f64| [(x - origin[0]) as f32, (z - origin[1]) as f32];
    let world = |at: [f32; 2]| (origin[0] + f64::from(at[0]), origin[1] + f64::from(at[1]));
    let spacing = inputs.lattice.0[2] - inputs.lattice.0[1];
    // Within reach of the corner rules (an end's, a crossing's) of any corner.
    let near_corner = |x: f64, z: f64| {
        (corners.iter()).any(|c| (c[0] - x).hypot(c[1] - z) <= (END_REACH + 1.0) * spacing)
    };
    for (w, side) in walled.iter().enumerate() {
        let seam = &side.side.seam;
        let ([dx, dz], len) = direction(seam);
        if len == 0.0 {
            continue;
        }
        let param =
            |x: f64, z: f64| (((x - seam.a[0]) * dx + (z - seam.a[2]) * dz) / len).clamp(0.0, 1.0);
        let listed = (
            inputs.seams,
            &setters[side.setters.0 as usize..side.setters.1 as usize],
        );
        faces.clear();
        for t in [side.range.0, side.range.1] {
            let (x, z, h) = point_at(seam, t);
            let top = wall_top(&side.side, h, (x, z), listed, inputs.sites, inputs.portals);
            faces.push(FacePoint {
                t,
                at: local(x, z),
                top,
                on_line: false,
            });
        }
        for m in marks.iter().filter(|m| !m.inside && m.row != NO_ROW) {
            let on_side = if m.corner == NO_ROW {
                m.side == w as u32
            } else {
                let c = corners[m.corner as usize];
                seam.at(c[0], c[1]).distance <= MEET_M
            };
            if !on_side {
                continue;
            }
            let (x, z) = world(m.at);
            let t = param(x, z);
            if t >= side.range.0 && t <= side.range.1 {
                // Near a corner (an end, a crossing) the points about a bank point on the side's
                // line may move past it, so a triangle over it draws the bank there, folded over
                // its own (`TERRAIN-87`): the face follows the drawn bank where it stands off.
                let mut top = m.height;
                if m.corner == NO_ROW && near_corner(x, z) {
                    let outside = (x + OUTSIDE_M * dz, z - OUTSIDE_M * dx);
                    match drawn_height(inputs, drawing, outside, (x, z), REACH as usize) {
                        Some(drawn) if (drawn - top).abs() > LEAST_BANK_M => top = drawn,
                        _ => {}
                    }
                }
                faces.push(FacePoint {
                    t,
                    at: m.at,
                    top,
                    on_line: m.corner == NO_ROW,
                });
            }
        }
        // Beside a crossing of the tile side where the wall stands (`TERRAIN-87`): the exact
        // tile sides fan the tile-side points of the span to the crossing, so the drawn bank
        // along the seam there is the edge of one triangle from the crossing and cannot follow a
        // wall's top that bends (where the neighbour's bank tapers off); the bank's points
        // between lie on the seam with no triangle of their own. Within the span the face takes
        // the drawn bank's height at the points moved onto the side's line there (the pad's
        // too), so it meets the terrain with no gap.
        let fans = [side.range.0, side.range.1].map(|t| {
            let (x, z, h) = onto_tile_side(inputs.tile, point_at(seam, t));
            let top = wall_top(&side.side, h, (x, z), listed, inputs.sites, inputs.portals);
            (t != 0.0 && t != 1.0 && top > h + LEAST_WALL_M).then_some([x, z])
        });
        if fans.iter().any(Option::is_some) {
            let fan_reach = (FAN_M / spacing).ceil() as usize + 1;
            let near = |x: f64, z: f64| {
                (fans.iter().flatten()).any(|c| (c[0] - x).hypot(c[1] - z) <= FAN_M)
            };
            for m in marks.iter().filter(|m| {
                m.inside && m.corner == NO_ROW && m.side == w as u32 && m.row != NO_ROW
            }) {
                let (x, z) = world(m.at);
                let t = param(x, z);
                if near(x, z) && t >= side.range.0 && t <= side.range.1 {
                    faces.push(FacePoint {
                        t,
                        at: m.at,
                        top: f64::NAN,
                        on_line: true,
                    });
                }
            }
            // Not at a corner (a crossing, an end), where the pad's and the bank's vertices meet.
            for face in faces.iter_mut().filter(|face| face.on_line) {
                let (x, z) = world(face.at);
                if !near(x, z) {
                    continue;
                }
                let outside = (x + OUTSIDE_M * dz, z - OUTSIDE_M * dx);
                match drawn_height(inputs, drawing, outside, (x, z), fan_reach) {
                    Some(top) => face.top = top,
                    None if face.top.is_nan() => {
                        let h = seam_height(seam, x, z);
                        face.top =
                            wall_top(&side.side, h, (x, z), listed, inputs.sites, inputs.portals);
                    }
                    None => {}
                }
            }
        }
        faces.sort_by(|a, b| a.t.total_cmp(&b.t));
        faces.dedup_by(|b, a| a.t == b.t);
        // The face stands `FRONT_M` in front of the seam, on the region's side (its left).
        let front = |at: [f32; 2]| [at[0] - (FRONT_M * dz) as f32, at[1] + (FRONT_M * dx) as f32];
        for pair in faces.windows(2) {
            let (p, q) = (pair[0], pair[1]);
            let ((px, pz), (qx, qz)) = (world(p.at), world(q.at));
            let (hp, hq) = (seam_height(seam, px, pz), seam_height(seam, qx, qz));
            // None where neither end stands above the seam, nor in the notch between two ends
            // that share a vertex.
            if (p.top <= hp && q.top <= hq) || (px - qx).hypot(pz - qz) <= MEET_M {
                continue;
            }
            walls.push(WallFace {
                a: front(p.at),
                b: front(q.at),
                bottom: [(hp - FOOT_M) as f32, (hq - FOOT_M) as f32],
                top: [p.top as f32, q.top as f32],
            });
        }
    }
}

// How far from a crossing the exact tile sides may move tile-side points along the side, metres
// (the span's `GL2` cell and its margin): the faces' drawn-bank reach (`faces`).
const FAN_M: f64 = SIDE_SPAN_M + SIDE_MARGIN_M;
// How far a bank point's drawn bank may stand off its own height before a face near a corner
// follows the drawing, metres: the bars' millimetre.
const LEAST_BANK_M: f64 = 0.001;

// The drawn terrain of the tile as the shader draws it, beside the world point `at`: the plane at
// `at` of the highest triangle holding the world point `(x, z)` (a probe just off `at`) among the
// cells within `reach` of it, each vertex read from its texel and the pad rows (`drawing`) as the
// shader reads it: a marked one at its row's nearest point, every one at the base plus its
// delta. `None` where none holds the probe. `O(reach^2)`.
fn drawn_height<B: Fn(usize, usize) -> f64, R>(
    inputs: &PadInputs<'_, B, R>,
    (texels, rows): (&[[f32; 4]], &[[f32; 4]]),
    (x, z): (f64, f64),
    at: (f64, f64),
    reach: usize,
) -> Option<f64> {
    let (xs, zs) = inputs.lattice;
    let width = xs.len();
    let origin = inputs.tile.origin();
    let (i, j) = (
        xs.partition_point(|&v| v <= x).saturating_sub(1),
        zs.partition_point(|&v| v <= z).saturating_sub(1),
    );
    let vertex = |point: u32| {
        let (a, c) = (point as usize % width, point as usize / width);
        let texel = texels[point as usize];
        let row = (texel[3] / MARK_STEP) as usize;
        let lattice = [xs[a], zs[c]];
        let place = if row > 0 && row <= rows.len() {
            let local = [(lattice[0] - origin[0]) as f32, (lattice[1] - origin[1]) as f32];
            let moved = moved_to(rows[row - 1], local);
            [origin[0] + f64::from(moved[0]), origin[1] + f64::from(moved[1])]
        } else {
            lattice
        };
        (place, (inputs.base)(a, c) + f64::from(texel[0]))
    };
    let mut drawn: Option<f64> = None;
    for cj in j.saturating_sub(reach)..(j + reach + 1).min(width - 1) {
        for ci in i.saturating_sub(reach)..(i + reach + 1).min(width - 1) {
            for upper in 0..2 {
                let [p, q, r] = triangle_points((cj * width + ci) as u32, upper, width as u32)
                    .map(vertex);
                let d = (q.0[0] - p.0[0]) * (r.0[1] - p.0[1]) - (q.0[1] - p.0[1]) * (r.0[0] - p.0[0]);
                if d.abs() < 1.0e-12 {
                    continue;
                }
                let weights = |(x, z): (f64, f64)| {
                    (
                        ((x - p.0[0]) * (r.0[1] - p.0[1]) - (z - p.0[1]) * (r.0[0] - p.0[0])) / d,
                        ((q.0[0] - p.0[0]) * (z - p.0[1]) - (q.0[1] - p.0[1]) * (x - p.0[0])) / d,
                    )
                };
                let (w1, w2) = weights((x, z));
                if w1 >= 0.0 && w2 >= 0.0 && w1 + w2 <= 1.0 {
                    let (w1, w2) = weights(at);
                    let height = p.1 + w1 * (q.1 - p.1) + w2 * (r.1 - p.1);
                    drawn = Some(drawn.map_or(height, |h| h.max(height)));
                }
            }
        }
    }
    drawn
}

#[cfg(test)]
mod tests {
    use super::super::seams::SeamKind;
    use super::*;

    fn pad_seam(a: [f64; 2], b: [f64; 2]) -> Seam {
        Seam {
            a: [a[0], 1.0, a[1]],
            b: [b[0], 1.0, b[1]],
            kind: SeamKind::Pad,
            retained: false,
        }
    }

    // A pad `x < 10` with its walled side `(10, 0) -> (10, 6)` (the region on its left) ending at
    // the corner `(10, 6)`, and a ramp in front whose walled side line runs on from that corner to
    // `(10, 9)`. A point beside either side's span is the pad's only well inside it; past both
    // spans the hold decides.
    #[test]
    fn an_end_cell_point_is_the_pad_s_only_inside_every_side_ending_there() {
        let (side, ramp) = (
            pad_seam([10.0, 0.0], [10.0, 6.0]),
            pad_seam([10.0, 6.0], [10.0, 9.0]),
        );
        let pad = |p: [f64; 2], own: bool| pad_side_of_end(p, own, [&side, &ramp].into_iter());
        // On the pad, on the ramp: the seam's height.
        assert!(pad([9.7, 5.8], true));
        assert!(pad([9.7, 6.2], true));
        // On a walled side's line, within 2 mm inside it, or outside it: the wall's top.
        assert!(!pad([10.0, 5.8], true));
        assert!(!pad([9.999, 5.8], true));
        assert!(!pad([10.3, 5.8], true));
        assert!(!pad([10.3, 6.2], true));
        // The end itself lies on both lines.
        assert!(!pad([10.0, 6.0], true));
        // Not the end's own site's ground: the wall's top.
        assert!(!pad([9.7, 5.8], false));
        // Past every side's span (beside the ramp's road end): the hold decides.
        assert!(pad([10.3, 9.2], true));
        assert!(!pad([10.3, 9.2], false));
    }
}

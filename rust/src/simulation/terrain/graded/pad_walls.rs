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
//! - **Tile sides.** The tile's side vertices stay (neighbouring tiles at other levels share
//!   them by position). A triangle straddling one walled side that keeps an unmoved point on the
//!   tile's side sends its marked points to where the side crosses that tile side: it becomes a
//!   line along the tile side or a vertical triangle in its plane, with no slanted cell in plan.
//!   The lattice edge ends left there are counted (`BakeStats::pad_fallback`).
//! - **Faces.** Along each walled side's part in the tile, through its ends and the moved
//!   vertices on its bank side, a face from the seam's height (with a foot below) to the wall's
//!   top wherever either end stands above the seam, 1 cm in front of the seam on the region's
//!   side, its lower side on its left like a conflict wall's; none shorter than 6 cm (the notch
//!   between two ends that share a vertex).
//!
//! `GL3` draws on the base lattice and keeps today's surface. Pruned, a side is evaluated against
//! the seams whose cone can rise above it at all (`h'_hi - k D > h_lo`), which leaves every
//! `max(h, L)` as it is; the unpruned bake takes every seam and gives the same bits.

use super::grade::{CAP_M, TIE_IN_SLOPE};
use super::portal::PortalWindow;
use super::prune::box_distance;
use super::seams::Seam;
use super::sites::{PadSide, SiteBuffer, polygon_holds};
use super::tile::{Level, TILE_M, TileKey};
use super::walls::{WallFace, clip, crossings, point_at};

/// The material word's step of a pad mark (`TilePayload::texels`): a marked lattice point's word
/// is `8192 (row + 1)` plus `16 (edge + 1) + 8 pad + class` (below 4112: a slot names at most
/// 256 edges). The shader reads `word >> 13` for the row plus one.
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

/// The pad walls' counts of one bake (`BakeStats`): moved lattice points, lattice edges across a
/// walled side left at a tile side, triangles whose marks name sides that do not meet, marks
/// dropped past the row capacity, and walled sides' ends given a vertex and skipped.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct PadCounts {
    pub(super) marks: u32,
    pub(super) fallback: u32,
    pub(super) unresolved: u32,
    pub(super) overflow: u32,
    pub(super) ends: u32,
    pub(super) ends_skipped: u32,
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
    // The corners points move to (world `[x, z, h]`): the walled sides' ends first, then those
    // the corner and tile-side rules add; per end corner whether a ramp's end holds it.
    corners: Vec<[f64; 3]>,
    ramp_ends: Vec<bool>,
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
// takes the seam's height (the region side, `held_left`; at an end, `pad_side_of_end`), its
// distance to the side (to the end), its corner (an index into `corners`, `NO_ROW` none; set
// before the corner rules for an end's points), and once moved its row, its tile-local target
// and height there.
#[derive(Clone, Copy, Debug)]
struct Mark {
    point: u32,
    side: u32,
    inside: bool,
    distance: f64,
    corner: u32,
    row: u32,
    at: [f32; 2],
    height: f64,
}

// A face vertex along a walled side: its parameter, tile-local position and the wall's top.
#[derive(Clone, Copy, Debug)]
struct FacePoint {
    t: f64,
    at: [f32; 2],
    top: f64,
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

/// Builds the walled pad sides of one tile (`GL0` to `GL2`; nothing at `GL3`): marks the
/// lattice points beside them in `texels`' material words, writes their moved heights as deltas,
/// sets `rows` to the walled sides' segments and the shared corners (tile-local
/// `[ax, az, bx, bz]`, a corner's two points equal) and `walls` to their faces.
/// `O(sides meeting the tile x window seams + walled sides x (their crossings x setters +
/// lattice points within a spacing of them x region corners + walled sides + sites x their
/// corners) + marked triangles x (log marks + corners))`, allocation-free once warm; a tile
/// without a walled side pays the sides' setter tests only.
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
    if matches!(inputs.level, Level::Gl3 { .. }) || inputs.sites.is_empty() {
        return counts;
    }
    walled_sides(inputs, scratch);
    if scratch.walled.is_empty() {
        return counts;
    }
    plan_marks(inputs, scratch, rows, &mut counts);
    // Each placed point holds its target's height as its delta and its row in its word.
    let width = inputs.lattice.0.len();
    for m in scratch.marks.iter().filter(|m| m.row != NO_ROW) {
        let (i, j) = (m.point as usize % width, m.point as usize / width);
        let texel = &mut texels[m.point as usize];
        texel[0] = (m.height - (inputs.base)(i, j)) as f32;
        texel[3] += MARK_STEP * (m.row + 1) as f32;
    }
    faces(inputs, scratch, walls);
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
            .then(a.side.cmp(&b.side))
    });
    scratch.marks.dedup_by_key(|mark| mark.point);
    resolve_corners(inputs, scratch, counts);
    place_marks(inputs, scratch, rows, counts);
}

// The tile's rectangle.
fn tile_rect(tile: TileKey) -> [f64; 4] {
    let origin = tile.origin();
    [origin[0], origin[1], origin[0] + TILE_M, origin[1] + TILE_M]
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
    let (xs, zs) = inputs.lattice;
    for side in sides.iter() {
        let Some(range) = clip(&side.seam, rect) else {
            continue;
        };
        let (own, floor) = (side.seam.box_xz(), side.seam.height_range().0);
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
// mark a point. A tile side's points are never marked (counted).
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
    let PadWallScratch {
        walled,
        marks,
        corners,
        ramp_ends,
        ..
    } = scratch;
    corners.clear();
    ramp_ends.clear();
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
            let corner = match corners.iter().position(near) {
                Some(index) => {
                    if ramp && !ramp_ends[index] {
                        (corners[index], ramp_ends[index]) = ([e[0], e[1], end[1]], true);
                    }
                    index
                }
                None => {
                    corners.push([e[0], e[1], end[1]]);
                    ramp_ends.push(ramp);
                    corners.len() - 1
                }
            } as u32;
            for (a, c) in cell {
                let p = [xs[a], zs[c]];
                let own = (inputs.sites.hold_owner_at(p[0], p[1]))
                    .is_some_and(|(site, _)| site == side.side.site);
                let meeting = (walled.iter().map(|other| &other.side.seam))
                    .filter(|other| other.at(e[0], e[1]).distance <= MEET_M);
                marks.push(Mark {
                    point: (c * width + a) as u32,
                    side: w as u32,
                    inside: pad_side_of_end(p, own, meeting),
                    distance: (p[0] - e[0]).hypot(p[1] - e[1]),
                    corner,
                    row: NO_ROW,
                    at: [0.0; 2],
                    height: 0.0,
                });
            }
        }
    }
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
// leave it area. An end's points keep their end. A triangle straddling one walled side with an
// unmoved point on the tile's side sends its other marked points to where that side crosses the
// tile side ([`tile_side_corner`]). A triangle whose marks name two walled sides meeting at a
// corner (points at an end name none) sends them to that corner, which lies on both sides'
// lines. A triangle whose marks name sides that do not meet, or a point two such triangles would
// send to two corners, is counted and left. `O(marked triangles x (log marks + corners))`.
fn resolve_corners<B, R>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
    counts: &mut PadCounts,
) {
    let PadWallScratch {
        walled,
        regions,
        marks,
        triangles,
        retargets,
        corners,
        ..
    } = scratch;
    triangles.clear();
    retargets.clear();
    retargets.extend(marks.iter().map(|m| m.corner));
    // The ends' corners (`end_vertices`) come first; a point at one keeps it.
    let ends = corners.len() as u32;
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
    for &triangle in triangles.iter() {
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
        let key = [
            corner[0],
            corner[1],
            seam_height(seam(0), corner[0], corner[1]),
        ];
        let index = corner_of(corners, key);
        for &k in found.iter().flatten() {
            if retargets[k] == NO_ROW || retargets[k] == index {
                retargets[k] = index;
            } else if retargets[k] >= ends {
                counts.unresolved += 1;
            }
        }
    }
    for (m, &corner) in marks.iter_mut().zip(retargets.iter()) {
        m.corner = corner;
    }
}

// The tile-side rule for the triangle of lattice points `points` (texels; `found` their marks):
// where its marks other than an end's name one walled side, its points lie on both sides of that
// side (a mark by its flag, an unmarked point by `held_left`) and one unmarked point lies on the
// tile's side, the point (world `[x, z, h]`) where the side's part in the tile crosses the tile's
// side nearest that point. `None` otherwise, or where the side's part ends inside the tile.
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
    let mut named = found
        .iter()
        .flatten()
        .filter(|&&k| marks[k].corner == NO_ROW);
    let w = marks[*named.next()?].side;
    if named.any(|&k| marks[k].side != w) {
        return None;
    }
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
    // The side's clipped ends on the tile's side (a parameter inside `(0, 1)`).
    let p = at(points[kept]);
    [
        (side.range.0, side.range.0 != 0.0),
        (side.range.1, side.range.1 != 1.0),
    ]
    .into_iter()
    .filter(|&(_, crosses)| crosses)
    .map(|(t, _)| point_at(seam, t))
    .min_by(|a, b| {
        (a.0 - p[0])
            .hypot(a.1 - p[1])
            .total_cmp(&(b.0 - p[0]).hypot(b.1 - p[1]))
    })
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
        let side = &walled[m.side as usize];
        let h = seam_height(&side.side.seam, x, z);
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
        let height = if m.inside {
            h
        } else if m.corner == NO_ROW {
            top(side)
        } else {
            // A corner's bank is the highest top of the walled sides meeting there: the one the
            // point crossed may be the side whose outside a ramp holds.
            (walled.iter())
                .filter(|other| other.side.seam.at(x, z).distance <= MEET_M)
                .map(top)
                .fold(top(side), f64::max)
        };
        (m.row, m.at, m.height) = (row, at, height);
        counts.marks += 1;
    }
}

// The faces of every walled side: through its part's ends in the tile and its moved points on
// the bank side, in order along it, a face where either end stands above the seam.
fn faces<B, R>(
    inputs: &PadInputs<'_, B, R>,
    scratch: &mut PadWallScratch,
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
                faces.push(FacePoint {
                    t,
                    at: m.at,
                    top: m.height,
                });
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

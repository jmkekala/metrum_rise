// SPDX-License-Identifier: GPL-3.0-or-later

//! Gravel mouths (`ROAD-148`): where a lot's paving reaches a gravel road, the road's gravel runs
//! full up to it. The road's own surface thins into grass over its outermost metres whatever
//! stands beside it, so each stretch of the outer edge with paving just outside takes a strip of
//! full gravel on top, [`MOUTH_DEPTH_M`] deep, which the road's own shader code paints
//! (`lot_edge.gdshader`): its inner side lies where the road is full gravel already, and at each
//! end of a mouth it thins raggedly to the road's fringe over [`FADE_M`]. Two strips may overlap:
//! the shader lifts the fuller one higher, so it is the one seen.
//!
//! The grass that creeps over the outer edge of a street's sidewalk or a walkway (`RENDER-106`)
//! stays off a mouth the same way, under a shallower strip of the pavement's own paving; there a
//! wall just outside the edge keeps it clean too.
//!
//! The planner is pure geometry on the lot's paving as drawn ([`super::super::outline`]) and the
//! road's outer segments within reach; the rows stand on the segments' own heights, so nothing reads
//! the ground.

use super::{
    FLAG_END_LOW, FLAG_ON_PAD, FLAG_START_LOW, KIND_GRAVEL, PROBE_M, STRIDE, polygon_crossings,
};
use crate::simulation::buildings::allocator::site::geometry::point_in_polygon_slice;
use godot::prelude::Vector2;

/// How far a mouth's gravel thins out along the road past the paving's side, metres.
pub const FADE_M: f32 = 0.6;
/// How deep into the road a mouth's strip reaches from the outer edge, metres: past the last
/// grass of the fringe (`FR_GRAVEL_FILL_M` in `road_surface_finnish.gdshaderinc`, kept equal).
pub(crate) const MOUTH_DEPTH_M: f32 = 0.85;
/// Custom-data flag: the piece runs against its road's direction.
pub(crate) const FLAG_REVERSED: u32 = 8;
/// Custom-data flag: the piece lies on a junction, painted in world axes and not the road's.
pub(crate) const FLAG_JUNCTION: u32 = 16;

// The depth of the unit piece's top face (`WorldMaterials.lot_edge_mesh`), metres: a row's z axis
// stretches it to `MOUTH_DEPTH_M`, so the engine's bounds of the batch hold the strip.
const UNIT_DEPTH_M: f32 = 0.13;
// The shortest run a mouth thins out over, metres: with less left of a segment, the gravel stays
// full to its end and thins on the next one.
const MIN_FADE_M: f32 = 0.25;
// The most segments a mouth's thinning end walks (a tight curve's are short).
const MAX_FADE_STEPS: usize = 8;
// Two chain ends this close are one point; a shorter piece is none.
const JOIN_M: f32 = 0.01;

/// The surface a mouth's strip continues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouthKind {
    /// A gravel road, edge to edge (`ROAD-148`).
    Gravel,
    /// A street's sidewalk (`RENDER-106`).
    Sidewalk,
    /// A walkway (`RENDER-106`).
    Walkway,
}

impl MouthKind {
    /// How deep into the road the strip reaches from the outer edge, metres: past the last grass of
    /// `FR_SIDEWALK_THIN_M` and `FR_PATH_THIN_M` on paving, with room to widen them.
    pub(crate) const fn depth_m(self) -> f32 {
        match self {
            Self::Gravel => MOUTH_DEPTH_M,
            Self::Sidewalk => 0.25,
            Self::Walkway => 0.5,
        }
    }

    /// The custom data's kind code.
    pub const fn code(self) -> f32 {
        match self {
            Self::Gravel => KIND_GRAVEL,
            Self::Sidewalk => KIND_GRAVEL + 1.0,
            Self::Walkway => KIND_GRAVEL + 2.0,
        }
    }
}

/// One outer segment of a road's grounded top, the road on its left.
#[derive(Clone, Copy, Debug)]
pub struct OuterSeam {
    /// The surface along it.
    pub kind: MouthKind,
    /// Its two ends, world metres.
    pub points: [[f32; 3]; 2],
    /// Whether it runs the way its road does; `None` on a junction, which has no direction.
    pub along: Option<bool>,
}

/// One strip of the road's surface over the fringe, along a part of one [`OuterSeam`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MouthPiece {
    /// [`OuterSeam::kind`] of its segment.
    pub kind: MouthKind,
    /// Its outer line, on the road's outer edge: the road on its left, world metres.
    pub line: [[f32; 3]; 2],
    /// Whether the strip's surface thins out to nothing at each end.
    pub fades: [bool; 2],
    /// How far the inner side runs past each end to meet the next segment's, metres, signed.
    pub mitres: [f32; 2],
    /// [`OuterSeam::along`] of its segment.
    pub along: Option<bool>,
}

impl OuterSeam {
    fn flat(&self, end: usize) -> Vector2 {
        Vector2::new(self.points[end][0], self.points[end][2])
    }

    fn length(&self) -> f32 {
        self.flat(0).distance_to(self.flat(1))
    }

    fn direction(&self) -> Vector2 {
        (self.flat(1) - self.flat(0)) / self.length()
    }

    fn at(&self, t: f32) -> [f32; 3] {
        let [a, b] = self.points;
        if t <= 0.0 {
            a
        } else if t >= 1.0 {
            b
        } else {
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
        }
    }
}

/// The strips along `seams` where one of the polygons `paving`, the lot's as it is drawn with its
/// flares, lies just outside the road's edge, beside a pavement one of `walls` too, with their
/// thinning ends. O(R x (N + R)) for the R segments and the N sides of the paving and walls: both
/// are the lot's own frontage, not the road's length.
pub fn plan_mouths<'a>(
    paving: impl Iterator<Item = &'a [Vector2]>,
    walls: impl Iterator<Item = &'a [Vector2]>,
    seams: &[OuterSeam],
) -> Vec<MouthPiece> {
    let seams: Vec<OuterSeam> = (seams.iter().copied())
        .filter(|seam| seam.length() > JOIN_M)
        .collect();
    if seams.is_empty() {
        return Vec::new();
    }
    let mut beside: Vec<&[Vector2]> = paving.collect();
    let paved = beside.len();
    beside.extend(walls);
    let mut cuts = Vec::new();
    let runs: Vec<Vec<(f32, f32)>> = seams
        .iter()
        .map(|seam| {
            let polygons = match seam.kind {
                MouthKind::Gravel => &beside[..paved],
                MouthKind::Sidewalk | MouthKind::Walkway => &beside[..],
            };
            paved_runs(polygons, seam, &mut cuts)
        })
        .collect();
    let mut pieces = Vec::new();
    for (index, runs_here) in runs.iter().enumerate() {
        for &(t0, t1) in runs_here {
            push_piece(&seams, index, [t0, t1], [false; 2], &mut pieces);
            thin_out(&seams, &runs, index, t0, 0, &mut pieces);
            thin_out(&seams, &runs, index, t1, 1, &mut pieces);
        }
    }
    pieces
}

// The parts of `seam` (fractions of it, sorted and disjoint) with one of `polygons` just outside.
fn paved_runs(
    polygons: &[&[Vector2]],
    seam: &OuterSeam,
    cuts: &mut Vec<f32>,
) -> Vec<(f32, f32)> {
    let d = seam.direction();
    let outward = Vector2::new(d.y, -d.x) * PROBE_M;
    let (a, b) = (seam.flat(0) + outward, seam.flat(1) + outward);
    cuts.clear();
    cuts.extend([0.0, 1.0]);
    for polygon in polygons {
        polygon_crossings(a, b, polygon, cuts);
    }
    cuts.sort_unstable_by(f32::total_cmp);
    let mut runs: Vec<(f32, f32)> = Vec::new();
    for pair in cuts.windows(2) {
        let middle = a + (b - a) * ((pair[0] + pair[1]) * 0.5);
        let paved = || (polygons.iter()).any(|polygon| point_in_polygon_slice(middle, polygon));
        if pair[1] <= pair[0] || !paved() {
            continue;
        }
        match runs.last_mut() {
            Some(run) if run.1 >= pair[0] => run.1 = pair[1],
            _ => runs.push((pair[0], pair[1])),
        }
    }
    runs.retain(|run| (run.1 - run.0) * seam.length() > JOIN_M);
    runs
}

// The segment of its kind that continues `seams[index]` past its `end`.
fn next_seam(seams: &[OuterSeam], index: usize, end: usize) -> Option<usize> {
    let at = seams[index].flat(end);
    (0..seams.len()).find(|&other| {
        other != index
            && seams[other].kind == seams[index].kind
            && seams[other].flat(1 - end).distance_to(at) <= JOIN_M
    })
}

// Thins the strip out from `t` on segment `index` towards its `end`, and on along the next
// segments while the one at hand has too little left; none where the next is paved from its start.
fn thin_out(
    seams: &[OuterSeam],
    runs: &[Vec<(f32, f32)>],
    mut index: usize,
    mut t: f32,
    end: usize,
    pieces: &mut Vec<MouthPiece>,
) {
    let last = end as f32;
    let span = |t: f32, far: f32| if end == 0 { [far, t] } else { [t, far] };
    for _ in 0..MAX_FADE_STEPS {
        let length = seams[index].length();
        let left_m = (last - t).abs() * length;
        if left_m >= MIN_FADE_M {
            let far = t + (last - t).signum() * FADE_M.min(left_m) / length;
            push_piece(seams, index, span(t, far), [end == 0, end == 1], pieces);
            return;
        }
        push_piece(seams, index, span(t, last), [false; 2], pieces);
        let Some(next) = next_seam(seams, index, end) else {
            return;
        };
        let paved = |run: &(f32, f32)| if end == 0 { run.1 >= 1.0 } else { run.0 <= 0.0 };
        if runs[next].iter().any(paved) {
            return;
        }
        (index, t) = (next, 1.0 - last);
    }
}

fn push_piece(
    seams: &[OuterSeam],
    index: usize,
    [t0, t1]: [f32; 2],
    fades: [bool; 2],
    pieces: &mut Vec<MouthPiece>,
) {
    let seam = &seams[index];
    if (t1 - t0) * seam.length() <= JOIN_M {
        return;
    }
    let mitre = |end: usize, reached: bool| {
        if !reached {
            return 0.0;
        }
        next_seam(seams, index, end).map_or(0.0, |next| {
            // The inner sides meet on the turn's bisector: short of the end where the edge turns
            // into the road, past it where it turns away. Square at a turn of a right angle or more.
            let (here, there) = (seam.direction(), seams[next].direction());
            let turn = if end == 0 {
                there.cross(here)
            } else {
                here.cross(there)
            };
            let ahead = here.dot(there);
            if ahead <= 0.0 {
                0.0
            } else {
                -seam.kind.depth_m() * turn / (1.0 + ahead)
            }
        })
    };
    pieces.push(MouthPiece {
        kind: seam.kind,
        line: [seam.at(t0), seam.at(t1)],
        fades,
        mitres: [mitre(0, t0 <= 0.0), mitre(1, t1 >= 1.0)],
        along: seam.along,
    });
}

/// Appends one instance row a piece to `rows`, as [`super::edge_rows`] lays them: x along the
/// outer line, y up, z into the road (right-handed, the road on the line's left), then the
/// mitres, the flags and [`MouthKind::code`]. The road does not follow a held terrain stroke, so
/// every piece carries the flag of one that stays. O(pieces).
pub fn mouth_rows(pieces: &[MouthPiece], rows: &mut Vec<f32>) {
    for piece in pieces {
        let [a, b] = piece.line;
        let x: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let middle: [f32; 3] = std::array::from_fn(|i| (a[i] + b[i]) * 0.5);
        let length = x[0].hypot(x[2]);
        let stretch = piece.kind.depth_m() / UNIT_DEPTH_M / length;
        let z = [-x[2] * stretch, 0.0, x[0] * stretch];
        let mut flags = FLAG_ON_PAD;
        for (fades, flag) in piece.fades.into_iter().zip([FLAG_START_LOW, FLAG_END_LOW]) {
            flags |= if fades { flag } else { 0 };
        }
        flags |= match piece.along {
            Some(true) => 0,
            Some(false) => FLAG_REVERSED,
            None => FLAG_JUNCTION,
        };
        for (i, up) in [0.0, 1.0, 0.0].into_iter().enumerate() {
            rows.extend_from_slice(&[x[i], up, z[i], middle[i]]);
        }
        let [start_m, end_m] = piece.mitres;
        rows.extend_from_slice(&[start_m, end_m, flags as f32, piece.kind.code()]);
    }
    debug_assert!(rows.len().is_multiple_of(STRIDE));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::SiteSurfaceMaterial;
    use crate::simulation::buildings::allocator::site::model::BuildingSiteSurfaceClient;

    // A concrete drive from z = 10 to the road edge at z = 0, between two x.
    fn drive(x0: f32, x1: f32) -> BuildingSiteSurfaceClient {
        BuildingSiteSurfaceClient {
            material: SiteSurfaceMaterial::Concrete,
            setback: false,
            name: String::new(),
            vertices_world: [(x0, 0.0), (x1, 0.0), (x1, 10.0), (x0, 10.0)]
                .map(|(x, z)| Vector2::new(x, z))
                .to_vec(),
        }
    }

    // The road's edge through `points`, the road on the left of the way they run (z < 0 for a
    // run towards -x).
    fn edge(points: &[(f32, f32, f32)]) -> Vec<OuterSeam> {
        (points.windows(2))
            .map(|p| OuterSeam {
                kind: MouthKind::Gravel,
                points: [p[0], p[1]].map(|(x, y, z)| [x, y, z]),
                along: Some(false),
            })
            .collect()
    }

    // The mouths of a lot without walls.
    fn plan_mouths(
        surfaces: &[BuildingSiteSurfaceClient],
        seams: &[OuterSeam],
    ) -> Vec<MouthPiece> {
        let paving = surfaces.iter().map(|s| &s.vertices_world[..]);
        super::plan_mouths(paving, std::iter::empty(), seams)
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1.0e-3
    }

    // How full the strips are over the road's edge at `x` on the straight edge z = 0: the fullest
    // of those there, as the shader lifts them.
    fn fullness(pieces: &[MouthPiece], x: f32) -> f32 {
        (pieces.iter())
            .filter_map(|piece| {
                let [a, b] = piece.line.map(|p| p[0]);
                let t = (x - a) / (b - a);
                let ends = piece.fades.map(|fades| if fades { 0.0 } else { 1.0 });
                (0.0..=1.0)
                    .contains(&t)
                    .then(|| ends[0] + (ends[1] - ends[0]) * t)
            })
            .fold(0.0, f32::max)
    }

    // One drive on a long straight edge on a slope: full gravel exactly over the drive's width, a
    // thinning end of 0.6 m past each side, nothing beyond; every strip on the edge's own height.
    #[test]
    fn a_drive_takes_full_gravel_and_two_thinning_ends() {
        let seams = edge(&[(50.0, 5.0, 0.0), (-50.0, 0.0, 0.0)]);
        let pieces = plan_mouths(&[drive(-2.0, 2.0)], &seams);
        assert_eq!(pieces.len(), 3, "{pieces:#?}");
        for (x, full) in [
            (-1.99, 1.0),
            (0.0, 1.0),
            (1.99, 1.0),
            (2.3, 0.5),
            (-2.3, 0.5),
            (2.7, 0.0),
            (-2.7, 0.0),
        ] {
            assert!(
                (fullness(&pieces, x) - full).abs() < 0.01,
                "at {x}: {}",
                fullness(&pieces, x)
            );
        }
        for [x, y, z] in pieces.iter().flat_map(|piece| piece.line) {
            assert!(close(z, 0.0) && close(y, 2.5 + x * 0.05), "{x} {y} {z}");
        }
        assert!(plan_mouths(&[], &seams).is_empty());
        // A drive that stops a metre short of the road has no mouth.
        let short = plan_mouths(
            &[drive(-2.0, 2.0)],
            &edge(&[(50.0, 0.0, -1.0), (-50.0, 0.0, -1.0)]),
        );
        assert!(short.is_empty());
    }

    // Two pieces of paving side by side are one mouth, wherever the edge's segments end; an end
    // that comes just after the drive's side carries the thinning on to the next segment.
    #[test]
    fn a_mouth_runs_over_the_edges_segments_and_the_pavings_joints() {
        let points = [
            (50.0, 0.0, 0.0),
            (0.7, 0.0, 0.0),
            (-2.1, 0.0, 0.0),
            (-50.0, 0.0, 0.0),
        ];
        let paving = [drive(-2.0, 1.0), drive(1.0, 2.0)];
        let pieces = plan_mouths(&paving, &edge(&points));
        for x in [-2.05, -1.9, 0.0, 0.7, 1.0, 1.9] {
            assert!(close(fullness(&pieces, x), 1.0), "at {x}");
        }
        assert!((fullness(&pieces, -2.4) - 0.5).abs() < 0.01);
        assert!((fullness(&pieces, 2.3) - 0.5).abs() < 0.01);
        assert_eq!(fullness(&pieces, -2.75) + fullness(&pieces, 2.65), 0.0);
    }

    // On a bend the strips of two segments meet on one line across the road: the inner corner of
    // each, `MOUTH_DEPTH_M` in with its mitre, is one point.
    #[test]
    fn strips_meet_on_a_bend() {
        for bend in [-3.0, 3.0] {
            let seams = edge(&[(20.0, 0.0, bend), (0.0, 0.0, 0.0), (-20.0, 0.0, bend)]);
            let mut wide = drive(-3.0, 3.0);
            wide.vertices_world[0].y = -4.0;
            wide.vertices_world[1].y = -4.0;
            let pieces = plan_mouths(&[wide], &seams);
            let corner = |piece: &MouthPiece, end: usize| {
                let [a, b] = piece.line.map(|p| Vector2::new(p[0], p[2]));
                let d = (b - a).normalized();
                let way = if end == 0 { -d } else { d };
                [a, b][end] + Vector2::new(-d.y, d.x) * MOUTH_DEPTH_M + way * piece.mitres[end]
            };
            let end = pieces
                .iter()
                .find(|p| close(p.line[1][0], 0.0))
                .expect("before the bend");
            let start = pieces
                .iter()
                .find(|p| close(p.line[0][0], 0.0))
                .expect("after it");
            assert!(end.mitres[1].abs() > 0.05, "{pieces:#?}");
            assert!(
                corner(end, 1).distance_to(corner(start, 0)) < 1.0e-3,
                "{pieces:#?}"
            );
        }
    }

    // `RENDER-106`: beside a pavement a wall keeps the edge clean as paving does, beside gravel it
    // does not; a strip never runs on from one surface to another.
    #[test]
    fn a_wall_keeps_a_pavements_edge_clean() {
        let wall = drive(-2.0, 2.0).vertices_world;
        for kind in [MouthKind::Gravel, MouthKind::Sidewalk, MouthKind::Walkway] {
            let mut seams = edge(&[(50.0, 0.0, 0.0), (1.9, 0.0, 0.0), (-50.0, 0.0, 0.0)]);
            seams[0].kind = MouthKind::Gravel;
            seams[1].kind = kind;
            let pieces = super::plan_mouths(std::iter::empty(), [&wall[..]].into_iter(), &seams);
            let paved = kind != MouthKind::Gravel;
            assert_eq!(pieces.len(), if paved { 2 } else { 0 }, "{pieces:#?}");
            assert!(pieces.iter().all(|piece| piece.kind == kind));
            assert!(close(fullness(&pieces, 0.0), if paved { 1.0 } else { 0.0 }));
        }
    }

    // The strips are at least as deep as the grass they cover: `FR_GRAVEL_FILL_M` for gravel, and
    // on paving 1.21 of the shader's widths, past which no grass is left near the camera.
    #[test]
    fn the_strips_cover_the_shaders_grass() {
        let shader = include_str!(
            "../../../../../../../../godot/scripts/shaders/road_surface_finnish.gdshaderinc"
        );
        let width = |name: &str| -> f32 {
            let at = shader.find(&format!("const float {name} = ")).expect(name);
            let value = shader[at..].split(['=', ';']).nth(1).expect(name);
            value.trim().parse().expect(name)
        };
        assert_eq!(MouthKind::Gravel.depth_m(), width("FR_GRAVEL_FILL_M"));
        assert!(MouthKind::Sidewalk.depth_m() >= 1.21 * width("FR_SIDEWALK_THIN_M"));
        assert!(MouthKind::Walkway.depth_m() >= 1.21 * width("FR_PATH_THIN_M"));
    }

    // A flare of 1 m either side of a drive widens its paved run by where its arc lies 5 cm off the
    // road, 0.69 m, and the thinning end passes its foot.
    #[test]
    fn a_flare_widens_the_mouth() {
        use crate::simulation::buildings::allocator::site::outline::OutlineRing;
        let mut ring = OutlineRing::new(0);
        for (x, z, radius) in [
            (-3.0, 0.0, 0.0),
            (3.0, 0.0, -1.0),
            (2.0, 1.0, 0.0),
            (2.0, 10.0, 0.0),
            (-2.0, 10.0, 0.0),
            (-2.0, 1.0, -1.0),
        ] {
            ring.push_side(Vector2::new(x, z), radius, &[]);
        }
        let paving: Vec<Vector2> = ring.chords(std::f64::consts::FRAC_PI_2 / 16.0).collect();
        let seams = edge(&[(50.0, 0.0, 0.0), (-50.0, 0.0, 0.0)]);
        let pieces = super::plan_mouths([&paving[..]].into_iter(), std::iter::empty(), &seams);
        let full = pieces.iter().find(|piece| piece.fades == [false; 2]).expect("a full strip");
        for (end, side) in [(0, 1.0), (1, -1.0)] {
            let wider = full.line[end][0] * side - 2.0;
            assert!((wider - 0.688).abs() < 0.01, "{wider} m wider");
        }
        assert!(fullness(&pieces, 3.0) > 0.4 && fullness(&pieces, 3.3) == 0.0, "{pieces:#?}");
    }

    // A row's axes: x along the edge, z into the road and as long as its unit depth needs to
    // reach `MOUTH_DEPTH_M`, right-handed, the middle on the edge.
    #[test]
    fn rows_reach_into_the_road() {
        let seams = edge(&[(50.0, 5.0, 0.0), (-50.0, 0.0, 0.0)]);
        let mut rows = Vec::new();
        mouth_rows(&plan_mouths(&[drive(-2.0, 2.0)], &seams), &mut rows);
        assert_eq!(rows.len(), 3 * STRIDE);
        let full = &rows[..STRIDE];
        assert!(close(full[0], -4.0) && close(full[4], -0.2) && close(full[8], 0.0));
        assert!(close(full[2], 0.0) && close(full[10] * UNIT_DEPTH_M, -MOUTH_DEPTH_M));
        assert!(close(full[3], 0.0) && close(full[7], 2.5) && close(full[11], 0.0));
        assert_eq!(full[15], KIND_GRAVEL);
        assert_eq!(full[14] as u32, FLAG_ON_PAD | FLAG_REVERSED);
        let low = |row: &[f32]| row[14] as u32 & (FLAG_START_LOW | FLAG_END_LOW);
        assert_eq!(low(&rows[STRIDE..2 * STRIDE]), FLAG_START_LOW);
        assert_eq!(low(&rows[2 * STRIDE..]), FLAG_END_LOW);
    }
}

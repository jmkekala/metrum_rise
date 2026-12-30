// SPDX-License-Identifier: GPL-3.0-or-later

//! A port of the Godot cell shader's arithmetic
//! (`godot/scripts/shaders/terrain_cells.gdshaderinc`) for the tests: the cells' lattices, a
//! packed tile as a page holds it, the exact seam mask and the material mask. It mirrors the
//! shader line by line (integer half-metres, `f32` for the masks); change both together.

use super::*;
use crate::simulation::terrain::TerrainSystem;

pub(crate) const SIDE_HM: i32 = 128;

// --- The shader's lattice arithmetic, ported. ---

pub(crate) fn code_spacing_hm(code: i32, cell_hm: i32) -> i32 {
    if code < 3 {
        1 << code
    } else {
        cell_hm << (code - 3)
    }
}

// The world rules put every code's lattice in phase with the tile (a line at every multiple of
// its spacing from the tile's origin), so one index rule serves every code (grid alignment A3).
pub(crate) fn vertex_hm(code: i32, k: i32, spacing: i32) -> i32 {
    if code < 3 {
        k * spacing
    } else {
        (spacing * (k - 1)).clamp(0, SIDE_HM)
    }
}

pub(crate) fn snap_hm(p: i32, spacing: i32) -> i32 {
    p / spacing * spacing
}

pub(crate) fn index_at(p: i32, spacing: i32) -> i32 {
    1 + p / spacing
}

pub(crate) fn index_hm(idx: i32, spacing: i32) -> i32 {
    (idx - 1) * spacing
}

// One cell's lattice frame, as the shader's `CellFrame`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    pub(crate) code: i32,
    pub(crate) spacing: i32,
}

pub(crate) fn frame(code: i32, cell_hm: i32) -> Frame {
    Frame {
        code,
        spacing: code_spacing_hm(code, cell_hm),
    }
}

// Side codes west, east, south, north; the shader's `cell_vertex_position_hm`.
pub(crate) fn vertex_position_hm(frame: Frame, k: [i32; 2], sides: [i32; 4], cell_hm: i32) -> [i32; 2] {
    let mut p = [0, 1].map(|axis| vertex_hm(frame.code, k[axis], frame.spacing));
    if p[0] == 0 || p[0] == SIDE_HM {
        let side = if p[0] == 0 { sides[0] } else { sides[1] };
        p[1] = snap_hm(p[1], code_spacing_hm(side, cell_hm));
    }
    if p[1] == 0 || p[1] == SIDE_HM {
        let side = if p[1] == 0 { sides[2] } else { sides[3] };
        p[0] = snap_hm(p[0], code_spacing_hm(side, cell_hm));
    }
    p
}

// Mesh vertices per axis for a code, as terrain_graded_tiles.gd builds the meshes.
pub(crate) fn mesh_vertices(code: i32, cell_hm: i32) -> i32 {
    let spacing = code_spacing_hm(code, cell_hm);
    if code < 3 {
        SIDE_HM / spacing + 1
    } else {
        (SIDE_HM + spacing - 1) / spacing + 2
    }
}

pub(crate) fn level_code(level: Level) -> i32 {
    match level {
        Level::Gl0 => 0,
        Level::Gl1 => 1,
        Level::Gl2 => 2,
        Level::Gl3 { step } => 3 + i32::from(step).trailing_zeros() as i32,
    }
}

pub(crate) fn cell_hm(terrain: &TerrainSystem) -> i32 {
    (f64::from(terrain.cell_size_m()) * 2.0).round() as i32
}

// --- The shader's exact seam mask, ported (`f32`, tile-frame metres). ---

#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    pub(crate) distance: f32,
    pub(crate) line_distance: f32,
    pub(crate) signed_distance: f32,
    pub(crate) index: i32,
    // The nearest point's parameter along the segment or the arc's chord.
    pub(crate) along: f32,
}

pub(crate) const NO_HIT: Hit = Hit {
    distance: 1e30,
    line_distance: 0.0,
    signed_distance: 1e30,
    index: 1 << 30,
    along: 0.0,
};

pub(crate) fn segment_at(seg: [f32; 4], p: [f32; 2], index: i32) -> Hit {
    let a = [seg[0], seg[1]];
    let ab = [seg[2] - seg[0], seg[3] - seg[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let mut q = a;
    let mut cross = 0.0;
    let mut t = 0.0;
    if len2 > 0.0 {
        t = ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2;
        cross = ab[0] * (p[1] - a[1]) - ab[1] * (p[0] - a[0]);
        q = if t <= 0.0 {
            a
        } else if t >= 1.0 {
            [seg[2], seg[3]]
        } else {
            [a[0] + ab[0] * t, a[1] + ab[1] * t]
        };
    }
    let (ex, ez) = (p[0] - q[0], p[1] - q[1]);
    let d = (ex * ex + ez * ez).sqrt();
    let line = if len2 > 0.0 {
        cross.abs() / len2.sqrt()
    } else {
        0.0
    };
    Hit {
        distance: d,
        line_distance: line,
        signed_distance: if cross > 0.0 { -d } else { d },
        index,
        along: t.clamp(0.0, 1.0),
    }
}

pub(crate) fn nearer(a: &Hit, b: &Hit) -> bool {
    if a.distance != b.distance {
        return a.distance < b.distance;
    }
    if a.line_distance != b.line_distance {
        return a.line_distance > b.line_distance;
    }
    a.index < b.index
}

pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

// The fragment's axis stop: the index at or before `x` and the fraction to the next sample.
pub(crate) fn axis_stop(frame: Frame, x: f32) -> (i32, f32) {
    let p = ((x * 2.0).floor() as i32).clamp(0, SIDE_HM - 1);
    let index = index_at(p, frame.spacing);
    let p0 = index_hm(index, frame.spacing) as f32 * 0.5;
    let p1 = index_hm(index + 1, frame.spacing) as f32 * 0.5;
    (index, ((x - p0) / (p1 - p0).max(1e-6)).clamp(0.0, 1.0))
}

// The first atlas layer of a tested tile's row run, as Godot writes it into the header: not 0,
// so the port exercises the run's offset.
pub(crate) const ATLAS_FIRST: usize = 3;

pub(crate) fn decode(bytes: &[u8]) -> Vec<[f32; 4]> {
    bytes
        .as_chunks::<16>()
        .0
        .iter()
        .map(|texel| {
            std::array::from_fn(|c| f32::from_le_bytes(texel[c * 4..c * 4 + 4].try_into().unwrap()))
        })
        .collect()
}

// A baked tile as a page holds it (docs/terrain.md "Pages and the row atlas"), read back from the
// bytes `pack_slot` packs: its slot layer, the header's first atlas layer written as Godot writes
// it, and its row run placed at that layer of an atlas.
pub(crate) struct Slot {
    side: usize,
    texels: Vec<[f32; 4]>,
    atlas: Vec<[f32; 4]>,
}

impl Slot {
    pub(crate) fn packed(payload: &TilePayload, cell_m: f64) -> Self {
        let side = slot_side(payload.level, cell_m);
        let (mut texels, mut rows) = (Vec::new(), Vec::new());
        pack_slot(payload, side, &mut texels, &mut rows);
        let mut texels = decode(&texels);
        texels[side * side][0] = ATLAS_FIRST as f32;
        let mut atlas = vec![[0.0; 4]; ATLAS_FIRST * ATLAS_WIDTH];
        atlas.extend(decode(&rows));
        Self {
            side,
            texels,
            atlas,
        }
    }

    // The shader's `cell_texel`.
    pub(crate) fn texel(&self, i: i32, j: i32) -> [f32; 4] {
        self.texels[j as usize * self.side + i as usize]
    }

    // The header texel: (first atlas layer, edges, heights, lists).
    pub(crate) fn header(&self) -> [f32; 4] {
        self.texels[self.side * self.side]
    }

    // The shader's `cell_row`: row `i` of the tile's run, from the header's first layer.
    pub(crate) fn row(&self, i: i32) -> [f32; 4] {
        let layer = self.header()[0] as i32 + (i >> 8);
        self.atlas[layer as usize * ATLAS_WIDTH + (i & 255) as usize]
    }

    // The shader's `cell_list_value`.
    fn list_value(&self, at: i32, k: i32) -> i32 {
        self.row(at + k / 4)[(k % 4) as usize] as i32
    }

    // The list the seam channel of a square's lower corner points at: its first row and how many
    // seams and pieces it holds.
    fn list(&self, channel: f32) -> (i32, [i32; 2]) {
        let list = seam_list(channel);
        let at = self.header()[3] as i32 + list - 1;
        let counts = if list > 0 { self.list_value(at, 0) } else { 0 };
        (at, [counts & 4095, counts >> 12])
    }
}

// The shader's `cell_seam_list` and `cell_seam_row`.
pub(crate) fn seam_list(channel: f32) -> i32 {
    (channel as i32 + 1) >> 11
}

pub(crate) fn seam_row(channel: f32) -> i32 {
    channel as i32 - (seam_list(channel) << 11)
}

// The signed distance the shader's `cell_mask` tests against zero, from the packed slot.
pub(crate) fn mask_sdf(frame: Frame, slot: &Slot, p: [f32; 2]) -> f32 {
    let (ix, fx) = axis_stop(frame, p[0]);
    let (iz, fz) = axis_stop(frame, p[1]);
    let t: [[f32; 4]; 4] =
        std::array::from_fn(|c| slot.texel(ix + (c & 1) as i32, iz + (c >> 1) as i32));
    let mut sdf = mix(mix(t[0][1], t[1][1], fx), mix(t[2][1], t[3][1], fx), fz);
    let spacing_m = frame.spacing as f32 * 0.5;
    if sdf.abs() < 2.0 * spacing_m {
        let mut best = NO_HIT;
        for texel in &t {
            let index = seam_row(texel[2]);
            if index < 0 {
                continue;
            }
            let hit = segment_at(slot.row(index), p, index);
            if nearer(&hit, &best) {
                best = hit;
            }
        }
        // The square's extra candidates (T48 (a)), by the same order.
        let (at, [seams, _]) = slot.list(t[0][2]);
        for k in 1..=seams {
            let index = slot.list_value(at, k);
            let hit = segment_at(slot.row(index), p, index);
            if nearer(&hit, &best) {
                best = hit;
            }
        }
        if best.index < NO_HIT.index {
            sdf = best.signed_distance;
        }
    }
    sdf
}

// --- The shader's material mask, ported. ---

// The shader's `cell_piece_at`, on a piece's two row texels.
pub(crate) fn piece_at([seg, side]: [[f32; 4]; 2], p: [f32; 2], index: i32) -> Hit {
    let bend = side[0];
    if bend == 0.0 {
        return segment_at(seg, p, index);
    }
    let dot = |u: [f32; 2], v: [f32; 2]| u[0] * v[0] + u[1] * v[1];
    let sub = |u: [f32; 2], v: [f32; 2]| [u[0] - v[0], u[1] - v[1]];
    let (a, b) = ([seg[0], seg[1]], [seg[2], seg[3]]);
    let ab = sub(b, a);
    let turn = bend.signum();
    let rise = (1.0 - bend * bend) / (4.0 * bend);
    let c = [0.5 * (a[0] + b[0]) - ab[1] * rise, 0.5 * (a[1] + b[1]) + ab[0] * rise];
    let radius = dot(ab, ab).sqrt() * (1.0 + bend * bend) / (4.0 * bend.abs());
    let (ca, cb, v) = (sub(a, c), sub(b, c), sub(p, c));
    if turn * (ca[0] * v[1] - ca[1] * v[0]) >= 0.0 && turn * (v[0] * cb[1] - v[1] * cb[0]) >= 0.0 {
        let reach = dot(v, v).sqrt();
        let out = turn * (reach - radius);
        let k = radius / reach.max(1e-6);
        let q = [c[0] + v[0] * k, c[1] + v[1] * k];
        return Hit {
            distance: out.abs(),
            line_distance: out.abs(),
            signed_distance: out,
            index,
            along: (dot(sub(q, a), ab) / dot(ab, ab)).clamp(0.0, 1.0),
        };
    }
    let (wa, wb) = (sub(p, a), sub(p, b));
    let first = dot(wa, wa) <= dot(wb, wb);
    let (spoke, w) = if first { (ca, wa) } else { (cb, wb) };
    let side = -turn * (spoke[1] * w[1] + spoke[0] * w[0]);
    let d = dot(w, w).sqrt();
    Hit {
        distance: d,
        line_distance: side.abs() / radius,
        signed_distance: if side > 0.0 { -d } else { d },
        index,
        along: if first { 0.0 } else { 1.0 },
    }
}

fn inside_edge(hit: &Hit) -> bool {
    hit.signed_distance <= 0.0 || (hit.line_distance == 0.0 && hit.along > 0.0 && hit.along < 1.0)
}

fn segment_crosses(seg: [f32; 4], p: [f32; 2], q: [f32; 2]) -> bool {
    let to = [q[0] - p[0], q[1] - p[1]];
    let a = [seg[0] - p[0], seg[1] - p[1]];
    let b = [seg[2] - p[0], seg[3] - p[1]];
    (to[0] * a[1] - to[1] * a[0]) * (to[0] * b[1] - to[1] * b[0]) <= 0.0
}

// The shader's `CELL_SAME_M`, `CELL_TIE_M`, `CELL_JOINT_M`, `CELL_CUSP_M`, `cell_piece_nearer`,
// `cell_as_near` and `cell_cusp`.
const SAME_M: f32 = 2e-5;
const TIE_M: f32 = 1e-3;
const JOINT_M: f32 = 1e-2;
const CUSP_M: f32 = 1e-4;

fn piece_nearer(a: &Hit, b: &Hit) -> bool {
    if (a.distance - b.distance).abs() > SAME_M {
        a.distance < b.distance
    } else {
        a.line_distance > b.line_distance
    }
}

fn as_near(hit: &Hit, best: &Hit, tie_m: f32) -> bool {
    hit.distance <= best.distance + tie_m && hit.line_distance >= best.line_distance - TIE_M
}

fn cusp(own: &Hit, bare: &Hit) -> bool {
    bare.line_distance > TIE_M && (own.line_distance - bare.line_distance).abs() < CUSP_M
}

// The shader's `cell_corner_m`, after its distance from `p`.
fn corner_distance(
    frame: Frame,
    (ix, iz): (i32, i32),
    c: usize,
    p: [f32; 2],
) -> (f32, [f32; 2]) {
    let corner = [ix + (c & 1) as i32, iz + (c >> 1) as i32]
        .map(|index| index_hm(index, frame.spacing) as f32 * 0.5);
    (((corner[0] - p[0]).powi(2) + (corner[1] - p[1]).powi(2)).sqrt(), corner)
}

// What the shader's `cell_mask` answers of the paving.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PavingMask {
    pub(crate) class: i32,
    pub(crate) edge_m: f32,
    pub(crate) soft_m: f32,
    // The clearance's slope where one straight bare piece alone tells it round the point, else 0.
    pub(crate) slope: [f32; 2],
}

/// The shader's `CELL_EVEN_M` and `CELL_EVEN_REACH_M`.
const EVEN_M: f32 = 0.7072;
const EVEN_REACH_M: f32 = 1.4572;

// The material half of the shader's `cell_mask`, from the packed slot; with `lawn_edge` the
// shader's `CELL_LAWN_EDGE`.
pub(crate) fn paving_mask(frame: Frame, slot: &Slot, p: [f32; 2], lawn_edge: bool) -> PavingMask {
    let (ix, fx) = axis_stop(frame, p[0]);
    let (iz, fz) = axis_stop(frame, p[1]);
    let t: [[f32; 4]; 4] =
        std::array::from_fn(|c| slot.texel(ix + (c & 1) as i32, iz + (c >> 1) as i32));
    let words = t.map(|texel| texel[3] as i32 & 8191);
    let (list_at, [seams, listed]) = slot.list(t[0][2]);
    let classes = words.map(|word| word & 7);
    let nearest = usize::from(fx >= 0.5) + 2 * usize::from(fz >= 0.5);
    let class = classes[nearest];
    let same = classes == [class; 4];
    let mut mask =
        PavingMask { class, edge_m: if class > 0 { 1e30 } else { -1e30 }, soft_m: 0.0, slope: [0.0; 2] };
    let settled = same && listed == 0;
    if (words[0] | words[1] | words[2] | words[3]) < 16 || (!lawn_edge && settled && class == 0) {
        return mask;
    }
    let at = slot.header()[1] as i32;
    let mut pieces = [None; 4];
    mask.edge_m = 1e30;
    let (mut edge, mut bare, mut own) = (NO_HIT, NO_HIT, NO_HIT);
    let (mut own_least, mut beyond_d) = (1e30_f32, 1e30_f32);
    let (mut own_side, mut bare_side) = ([0.0; 4], [0.0; 4]);
    let mut in_reach = 0;
    for n in 0..4 + listed as usize {
        let index = match words.get(n) {
            Some(word) => word / 16 - 1,
            None => slot.list_value(list_at, seams + n as i32 - 3),
        };
        if n < 4 && (index < 0 || words[..n].iter().any(|word| word / 16 - 1 == index)) {
            continue;
        }
        let piece = [slot.row(at + 2 * index), slot.row(at + 2 * index + 1)];
        let hit = piece_at(piece, p, index);
        let holds = inside_edge(&hit);
        in_reach += i32::from(hit.distance < EVEN_REACH_M);
        if n < 4 {
            pieces[n] = Some((piece, index, holds));
        }
        if piece_nearer(&hit, &edge) {
            edge = hit;
        }
        if holds {
            own_least = own_least.min(hit.distance);
            if own.distance > own_least + TIE_M
                || (hit.distance <= own_least + TIE_M && hit.line_distance > own.line_distance)
            {
                own = hit;
                own_side = piece[1];
            }
        }
        if piece[1][3] >= 8.0 {
            if piece_nearer(&hit, &bare) {
                bare = hit;
                bare_side = piece[1];
            }
            if !holds && hit.along > 0.0 && hit.along < 1.0 {
                beyond_d = beyond_d.min(hit.distance);
            }
        }
    }
    let named = |hit: &Hit| hit.index < NO_HIT.index;
    if in_reach == 1 && named(&bare) && bare_side[0] == 0.0 && bare_side[1] == bare_side[2] {
        let seg = slot.row(at + 2 * bare.index);
        let ab = [seg[2] - seg[0], seg[3] - seg[1]];
        let length = (ab[0] * ab[0] + ab[1] * ab[1]).sqrt();
        if bare.along.min(1.0 - bare.along) * length >= EVEN_M {
            mask.slope = [ab[1] / length, -ab[0] / length];
        }
    }
    if settled && class == 0 {
        mask.edge_m = -edge.distance;
        if named(&bare) {
            mask.soft_m = mix(bare_side[1], bare_side[2], bare.along);
        }
        return mask;
    }
    if named(&bare) {
        mask.edge_m = bare.distance;
        mask.soft_m = mix(bare_side[1], bare_side[2], bare.along);
        let paved_d = (0..4)
            .filter(|&c| classes[c] > 0)
            .map(|c| corner_distance(frame, (ix, iz), c, p).0)
            .fold(1e30, f32::min);
        let goes_on = beyond_d > bare.distance + SAME_M
            && as_near(&own, &bare, TIE_M)
            && !cusp(&own, &bare);
        if !settled
            && !inside_edge(&bare)
            && !goes_on
            && bare.distance <= paved_d.min(edge.distance) + TIE_M
        {
            mask.class = 0;
            mask.edge_m = -bare.distance;
            return mask;
        }
    }
    let mut unseen = false;
    if !same && named(&edge) {
        let (mut seen_d, mut side_d, mut side_class) = (1e30, 1e30, mask.class);
        for (c, &class) in classes.iter().enumerate() {
            let (d, corner) = corner_distance(frame, (ix, iz), c, p);
            let (mut seen, mut same_side) = (true, true);
            for (piece, index, inside) in pieces.iter().flatten() {
                if inside_edge(&piece_at(*piece, corner, *index)) == *inside {
                    continue;
                }
                seen = seen && !segment_crosses(piece[0], p, corner);
                same_side = same_side && *index != edge.index;
            }
            if seen && d < seen_d {
                seen_d = d;
                mask.class = class;
            }
            if same_side && d < side_d {
                side_d = d;
                side_class = class;
            }
        }
        unseen = seen_d == 1e30;
        if unseen {
            mask.class = side_class;
        }
    }
    if mask.class == 0 && named(&own) && (unseen || as_near(&own, &edge, JOINT_M)) {
        mask.class = own_side[3] as i32 & 7;
    }
    if mask.class == 0 {
        mask.edge_m = -(if lawn_edge { edge.distance } else { mask.edge_m });
    }
    mask
}

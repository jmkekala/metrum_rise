// SPDX-License-Identifier: GPL-3.0-or-later

//! A far chunk: patches and groups of plants, each one picture on the ground, and the water's
//! plants as their cards.

use super::rules::{TILE_M, hash, tile_index, turned};
use super::*;

/// A patch's side, and the cells one is laid in, moved from the middle by its hash.
pub(super) const PATCH_M: f32 = 3.0;
pub(super) const PATCH_STEP_M: f32 = 2.0;
const PATCH_JITTER: f32 = 0.3;
/// A cell on a slope lays as many patches down the fall line as keep each one's share of it
/// within this, at most so many.
const PATCH_SLOPE_SHARE_M: f64 = 2.5;
const PATCH_SLOPE_MOST: i32 = 3;
/// A group's side: a square of its tile.
pub(super) const GROUP_M: f32 = 3.0;
/// A group's last number: patches have a share there, their ragged edge's seed.
const GROUP_SEED: f32 = 2.0;

/// A far chunk laid out.
#[derive(Default)]
pub(crate) struct FarLayout {
    /// The patches and groups, and the water's plants: a multimesh's buffer each.
    land: Vec<f32>,
    water: Vec<f32>,
    /// By lattice point, row by row: the floor's cover, and the margin to thin it by.
    cover: Vec<[u8; 2]>,
}

impl FarLayout {
    // O(n^2 + cells + bed lattice points).
    pub(super) fn lay(site: &mut FloorSite<'_>, drawn: Option<&Drawn>) -> Self {
        let n = site.n();
        if site.reading.blend.is_none() {
            return Self { cover: vec![[0; 2]; n * n], ..Self::default() };
        }
        site.far_cover();
        let grouped = site.catalogue.groups_from.is_some();
        // Groups do not overlap, so ground over them shows: they stand on the triangles the
        // terrain draws, taken at its finest as the camera meets them at the handover.
        if let Some(drawn) = drawn.filter(|_| grouped) {
            site.drape(drawn, true);
        }
        let mut out = Self::default();
        let cells = (FAR_CHUNK_M / PATCH_STEP_M) as i32;
        for cell in (0..cells * cells).map(|at| Vector2i::new(at % cells, at / cells)) {
            site.place_patch(cell, &mut out.land);
        }
        if site.catalogue.far_water {
            for point in site.bed_points(site.origin, FAR_CHUNK_M) {
                let plant = site.bed_plant(point);
                if let Some((model, at)) = plant
                    && site.catalogue.models[usize::from(model)].card.is_some()
                {
                    push_instance(&mut out.water, &at, site.card(model));
                }
            }
        }
        if let Some(first) = site.catalogue.groups_from {
            let cells = (FAR_CHUNK_M / GROUP_M) as i32;
            for cell in (0..cells * cells).map(|at| Vector2::new((at % cells) as f32, (at / cells) as f32)) {
                site.place_group(first, cell, &mut out.land);
            }
        }
        out.cover = site.cover.as_chunks::<2>().0.to_vec();
        out
    }

    /// The script's dictionary ([`SimulationNode::take_floor_layout`]). `O(values)` copied.
    pub(super) fn to_dictionary(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("land", PackedFloat32Array::from(self.land.as_slice()));
        out.set("water", PackedFloat32Array::from(self.water.as_slice()));
        out.set("cover", PackedByteArray::from(self.cover.as_flattened()));
        out
    }
}

impl FloorSite<'_> {
    fn far_cover(&mut self) {
        let (lattice, n) = (&{ self.reading }.lattice, self.n());
        self.cover = vec![0; 2 * n * n];
        for k in 0..n * n {
            self.cover[2 * k + 1] = lattice.margin[k];
            if lattice.open[k] != 1 {
                continue;
            }
            let p = self.point(k % n, k / n);
            let weights = self.weights_at(p);
            if weights.floor > 0.0 {
                let share = if weights.bank { 1.0 } else { self.floor_share(p, false) };
                self.cover[2 * k] = (f64::from(weights.floor) * share * 255.0) as u8;
            }
        }
    }

    // Whether the cover has any floor within `reach` of a point.
    fn cover_near(&self, p: Vector2, reach: f32) -> bool {
        let n = self.n();
        let low = ((p - self.origin - Vector2::splat(reach)) / FAR_STEP_M).floor();
        let high = ((p - self.origin + Vector2::splat(reach)) / FAR_STEP_M).ceil();
        let clamp = |v: f32| (v.max(0.0) as usize).min(n - 1);
        (clamp(low.y)..=clamp(high.y))
            .any(|j| (clamp(low.x)..=clamp(high.x)).any(|i| self.cover[2 * (j * n + i)] > 0))
    }

    // One cell's patch of the set at its point, wherever the cover within its reach has any; its
    // variant, offset, turn and edge seed from the cell's hash. The shader frays it by the cover
    // and rounds its edge.
    fn place_patch(&mut self, cell: Vector2i, land: &mut Vec<f32>) {
        let place = Vector2::new(cell.x as f32, cell.y as f32);
        let half = Vector2::splat(0.5);
        if self.is_grouped(self.origin + (place + half) * PATCH_STEP_M) {
            return;
        }
        let first = (self.origin / PATCH_STEP_M).floor();
        let (x, z) = (first.x as i64 + i64::from(cell.x), first.y as i64 + i64::from(cell.y));
        let (h, h2) = (hash(x, z), hash(z + 7919, x - 104_729));
        let thousandth = |v: i64| ((v % 1000) as f64 / 1000.0) as f32;
        let shift = Vector2::new(thousandth(h2), thousandth(h2 >> 10)) - half;
        let p = self.origin + (place + half + shift * 2.0 * PATCH_JITTER) * PATCH_STEP_M;
        let Some(set) = self.set_at(p) else {
            return;
        };
        let layers = &self.catalogue.patches[set as usize];
        let reach = PATCH_M * 0.5;
        if layers.is_empty() || !self.cover_near(p, reach) {
            return;
        }
        // The ground's slope across the patch, height per metre along world x and z.
        let rise = |way: Vector2| (self.height_at(p + way) - self.height_at(p - way)) as f32;
        let slope =
            Vector2::new(rise(Vector2::new(reach, 0.0)), rise(Vector2::new(0.0, reach))) / PATCH_M;
        // A patch lies on its ground, but the cells step across the map: down a slope of grade g
        // a cell holds sqrt(1 + g^2) times as much ground, and past a 0.75 grade one patch no
        // longer covers it: the steep ground between showed as dark gaps on a rock face.
        let ground = (1.0 + f64::from(slope.length_squared())).sqrt() * f64::from(PATCH_STEP_M);
        let count = ((ground / PATCH_SLOPE_SHARE_M).ceil() as i32).min(PATCH_SLOPE_MOST);
        let fall = slope.try_normalized().unwrap_or(Vector2::ZERO) * PATCH_STEP_M;
        let tile_centre = ((p / TILE_M).floor() + half) * TILE_M;
        for k in 0..count {
            let at = p + fall * (((f64::from(k) + 0.5) / f64::from(count) - 0.5) as f32);
            let hk = if k == 0 { h } else { hash(h, k.into()) };
            let turn = ((hk >> 4) % 3600) as f64 / 3600.0 * std::f64::consts::TAU;
            let place = Vector3::new(at.x, self.height_at(at) as f32, at.y);
            // The slope turned into the patch's own frame, for the shader's ground plane.
            let (sin, cos) = turn.sin_cos();
            let (x, z) = (f64::from(slope.x), f64::from(slope.y));
            push_instance(land, &Transform3D::new(turned(turn), place), [
                layers[tile_index(set, layers.len(), hk, tile_centre)] as f32,
                (cos * x - sin * z) as f32,
                (sin * x + cos * z) as f32,
                thousandth((h2 >> 20) + 337 * i64::from(k)),
            ]);
        }
    }

    // One cell of a grouped block: the group of the tile that stands there near by, on the same
    // turn and mirror, sheared along the ground's slope so its plants stand upright at their plan
    // points on the hillside, as the near ones do. A mirrored tile turns each plant rather than
    // reflecting it; the group reflects them.
    fn place_group(&mut self, first: i32, cell: Vector2, land: &mut Vec<f32>) {
        let half = Vector2::splat(0.5);
        let p = self.origin + (cell + half) * GROUP_M;
        if !self.is_grouped(p) || !self.cover_near(p, GROUP_M * 0.5) {
            return;
        }
        let tile = (p / TILE_M).floor();
        let h = hash(tile.x as i64, tile.y as i64);
        let (sin, cos) = [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][((h >> 4) % 4) as usize];
        let flip = if (h >> 6) & 1 == 1 { -1.0 } else { 1.0 };
        // The tile's own x and z axes in the world.
        let across = Vector2::new(cos, -sin) * flip;
        let along = Vector2::new(sin, cos);
        let from_centre = p - (tile + half) * TILE_M;
        let side = (TILE_M / GROUP_M) as i32;
        let square = |way: Vector2| {
            (((from_centre.dot(way) + TILE_M * 0.5) / GROUP_M).floor() as i32).clamp(0, side - 1)
        };
        let tiles = self.catalogue.tiles[Set::Mesic as usize].len() as i64;
        let layer = first + (h % tiles) as i32 * side * side + square(along) * side + square(across);
        // The group lies on the plane through its centre at the slope of the lattice about it, and
        // comes nearer the camera by the most the ground rises over that plane, which else hid
        // whole squares wherever the ground dips.
        let y = self.height_at(p);
        let way = |i: usize| Vector2::new((i % 3) as f32 - 1.0, (i / 3) as f32 - 1.0) * FAR_STEP_M;
        let rises: [f32; 9] =
            std::array::from_fn(|i| (self.height_at(p + way(i)) - y) as f32);
        let slope = Vector2::new(rises[5] - rises[3], rises[7] - rises[1]) / GROUP_M;
        let over = (0..9).map(|i| rises[i] - slope.dot(way(i))).fold(0.0, f32::max);
        let basis = Basis::from_cols(
            Vector3::new(across.x, slope.dot(across), across.y),
            Vector3::UP,
            Vector3::new(along.x, slope.dot(along), along.y),
        );
        let at = Transform3D::new(basis, Vector3::new(p.x, y as f32, p.y));
        push_instance(land, &at, [layer as f32, over, 0.0, GROUP_SEED]);
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{catalogue, land, places};
    use super::*;

    impl FarLayout {
        /// The patches and groups.
        pub(in super::super) fn land(&self) -> &[f32] {
            &self.land
        }

        /// The water's plants.
        pub(in super::super) fn water(&self) -> &[f32] {
            &self.water
        }
    }

    // A plane rising along x: one patch a cell on gentle slopes, and on a rock face as many down
    // the fall line as keep each one's share of it covered.
    #[test]
    fn a_steep_cell_lays_more_patches_down_its_slope() {
        let mut catalogue = catalogue(Vec::new(), FULL);
        catalogue.patches[Set::DryHeath as usize] = (0..6).collect();
        for (grade, each) in [(0.0, 1), (0.7, 1), (1.5, 2), (3.0, 3)] {
            let mut reading = land(9, [255, 255, 0, 2]);
            for (k, height) in reading.lattice.heights.iter_mut().enumerate() {
                *height = grade * (k % 9) as f32 * FAR_STEP_M;
            }
            let mut site = FloorSite::new(&catalogue, &reading, Vector2::ZERO, FAR_STEP_M);
            site.far_cover();
            for (x, y) in [(1, 1), (2, 1), (1, 2), (2, 2)] {
                let mut land = Vec::new();
                site.place_patch(Vector2i::new(x, y), &mut land);
                let placed = places(&land);
                assert_eq!(placed.len(), each, "grade {grade}");
                for pair in placed.windows(2) {
                    assert_eq!(pair[0][2], pair[1][2], "along the fall line");
                    let way = Vector2::new(pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
                    let most = PATCH_SLOPE_SHARE_M as f32 + 0.01;
                    assert!(way.length() <= most, "grade {grade}: {way}");
                }
            }
        }
    }
}

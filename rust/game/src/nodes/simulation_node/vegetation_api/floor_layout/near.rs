// SPDX-License-Identifier: GPL-3.0-or-later

//! A near chunk: 12 m tiles of authored plants, the duff under them and the grass's mask.

use super::rules::{TILE_M, hash, onto, random, tile_index, turned};
use super::*;
use godot::classes::mesh::ArrayType;

/// A full model that ends this near draws in squares of `DETAIL_CELL_M`: a 12 m tile can straddle
/// its whole range uphill.
const DETAIL_END_M: f32 = 12.0;
const DETAIL_CELL_M: f32 = CHUNK_M / 4.0;

/// Stones at least this high stop a car, as a circle of this share of their width; they are kept
/// in squares of `SOLID_CELL_M`, each in every square a car's side can touch it from.
const SOLID_HEIGHT_M: f64 = 0.4;
const SOLID_SHARE: f64 = 0.85;
const SOLID_CELL_M: f32 = 4.0;
const SOLID_REACH_M: f32 = 1.6;

/// Plants one draw call holds: one model at one level in one square, or the chunk's cards.
struct Group {
    draw: Draw,
    buffer: Vec<f32>,
    count: usize,
    bounds: Aabb,
    /// The box of the plants' roots, for a level that ends, and their farthest distance from the
    /// bounds' middle.
    roots: Option<(Aabb, f32)>,
}

/// A near chunk laid out.
pub(crate) struct NearLayout {
    groups: Vec<Group>,
    duff: Duff,
    /// By metre, row by row: 255 by slab, else the floor's cover, never 0.
    mask: Vec<u8>,
    /// By square of `SOLID_CELL_M`: the stones a car cannot drive over, each its place and radius.
    solid: HashMap<(i32, i32), Vec<Vector4>>,
}

// The ground under the plants: two triangles a covered cell.
#[derive(Default)]
struct Duff {
    places: Vec<Vector3>,
    colours: Vec<Color>,
    // The set's far colour, and the set.
    far: Vec<Vector2>,
    far_and_set: Vec<Vector2>,
}

struct Stone {
    tile: (i32, i32),
    model: u16,
    levels: u8,
    at: Vector2,
    y: f64,
    basis: Basis,
    size: f32,
}

// The plants so far, by what draws them and the square they share.
#[derive(Default)]
struct Plants {
    groups: Vec<(Draw, Vec<Transform3D>, Vec<[f32; 4]>)>,
    index: HashMap<(Draw, (i32, i32)), usize>,
}

impl NearLayout {
    pub(super) fn lay(
        site: &mut FloorSite<'_>,
        band: usize,
        drawn: Option<&Drawn>,
        slab: impl Fn(Vector2) -> f32,
    ) -> Self {
        let n = site.n();
        site.cover = vec![0; n * n];
        let mut plants = Plants::default();
        let mut stones = Vec::new();
        if site.reading.blend.is_some() {
            if let Some(drawn) = drawn {
                site.drape(drawn, false);
            }
            site.cover_ground();
            let tiles = (CHUNK_M / TILE_M) as i32;
            for tile in (0..tiles * tiles).map(|t| (t % tiles, t / tiles)) {
                site.stamp_tile(band, tile, &mut plants, &mut stones);
            }
        }
        let mut solid = HashMap::new();
        for stone in stones {
            site.settle(stone, &slab, &mut plants, &mut solid);
        }
        let models = &site.catalogue.models;
        Self {
            groups: plants.groups.into_iter().map(|of| Group::pack(models, of)).collect(),
            duff: site.duff(),
            mask: site.grass_mask(),
            solid,
        }
    }

    /// The script's dictionary ([`SimulationNode::take_floor_layout`]). `O(values)` copied.
    pub(super) fn to_dictionary(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("groups", self.groups.iter().map(|group| group.to_dictionary().to_variant()).collect::<VarArray>());
        out.set("duff", self.duff.to_arrays());
        out.set("mask", PackedByteArray::from(self.mask.as_slice()));
        let mut solid = VarDictionary::new();
        for (&(x, z), stones) in &self.solid {
            solid.set(Vector2i::new(x, z), PackedVector4Array::from(stones.as_slice()));
        }
        out.set("solid", solid);
        out
    }
}

impl Group {
    // O(plants).
    fn pack(models: &[Model], of: (Draw, Vec<Transform3D>, Vec<[f32; 4]>)) -> Self {
        let (draw, plants, own) = of;
        let mut buffer = Vec::with_capacity(plants.len() * 16);
        for (i, at) in plants.iter().enumerate() {
            push_instance(&mut buffer, at, own.get(i).copied().unwrap_or([1.0; 4]));
        }
        let (count, mut bounds, mut roots) = (plants.len(), Aabb::default(), None);
        if let Draw::Full(model) | Draw::Reduced(model) = draw {
            let (model, level) =
                (&models[usize::from(model)], usize::from(matches!(draw, Draw::Reduced(_))));
            let around = |at: &Transform3D| *at * model.bounds[level];
            bounds = plants[1..].iter().fold(around(&plants[0]), |all, at| all.merge(around(at)));
            if model.ends_m[level] > 0.0 {
                let first = Aabb::new(plants[0].origin, Vector3::ZERO);
                let all = plants[1..].iter().fold(first, |all, at| all.expand(at.origin));
                let reach = plants.iter().map(|at| at.origin.distance_to(bounds.center()));
                roots = Some((all, reach.fold(0.0, f32::max)));
            }
        }
        Self { draw, buffer, count, bounds, roots }
    }

    fn to_dictionary(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("draw", self.draw.number());
        out.set("count", self.count as i64);
        out.set("buffer", PackedFloat32Array::from(self.buffer.as_slice()));
        out.set("bounds", self.bounds);
        if let Some((roots, radius)) = self.roots {
            out.set("roots", roots);
            out.set("radius", radius);
        }
        out
    }
}

impl Duff {
    // A surface's arrays, empty for no duff.
    fn to_arrays(&self) -> VarArray {
        let mut out = VarArray::new();
        if self.places.is_empty() {
            return out;
        }
        out.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        let up = vec![Vector3::UP; self.places.len()];
        let mut set = |array: ArrayType, values: Variant| out.set(array.ord() as usize, &values);
        set(ArrayType::VERTEX, PackedVector3Array::from(self.places.as_slice()).to_variant());
        set(ArrayType::NORMAL, PackedVector3Array::from(up).to_variant());
        set(ArrayType::COLOR, PackedColorArray::from(self.colours.as_slice()).to_variant());
        set(ArrayType::TEX_UV, PackedVector2Array::from(self.far.as_slice()).to_variant());
        set(ArrayType::TEX_UV2, PackedVector2Array::from(self.far_and_set.as_slice()).to_variant());
        out
    }
}

impl Plants {
    fn add(&mut self, draw: Draw, square: (i32, i32), at: Transform3D, own: Option<[f32; 4]>) {
        let groups = &mut self.groups;
        let group = *self.index.entry((draw, square)).or_insert_with(|| {
            groups.push((draw, Vec::new(), Vec::new()));
            groups.len() - 1
        });
        groups[group].1.push(at);
        groups[group].2.extend(own);
    }
}

impl FloorSite<'_> {
    // The cover: open ground and the floor's share, for the plants, the grass mask and the duff.
    // O(n^2).
    fn cover_ground(&mut self) {
        let (lattice, n) = (&{ self.reading }.lattice, self.n());
        for k in (0..n * n).filter(|&k| lattice.open[k] == 1) {
            let p = self.point(k % n, k / n);
            let weights = self.weights_at(p);
            if weights.floor > 0.0 {
                // The bank stands in the open: no crowns gate it.
                let share = if weights.bank { 1.0 } else { self.floor_share(p, false) };
                let cover = f64::from(weights.floor) * share;
                self.cover[k] = (cover * f64::from(lattice.margin[k])) as u8;
            }
        }
    }

    // The plants of one 12 m tile. O(the tiles' plants).
    fn stamp_tile(
        &mut self,
        band: usize,
        tile: (i32, i32),
        plants: &mut Plants,
        stones: &mut Vec<Stone>,
    ) {
        let catalogue = self.catalogue;
        let low = self.origin + Vector2::new(tile.0 as f32, tile.1 as f32) * TILE_M;
        let centre = low + Vector2::splat(TILE_M) * 0.5;
        // The sets that reach the tile, by its corners and its centre.
        let mut present = Vec::new();
        for (x, z) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
            let p = low + Vector2::new(x, z) * TILE_M;
            let weights = self.weights_at(p);
            let inland = !weights.bank && weights.floor > 0.0;
            for (set, here) in [
                (Set::Lakeshore, weights.bank || self.near_shore(p)),
                (Set::Mesic, inland && weights.dry < 1.0),
                (Set::DryHeath, inland && weights.dry > 0.0),
            ] {
                if here && !present.contains(&set) {
                    present.push(set);
                }
            }
        }
        // Water grows the shore's set on its dry rim, so a tile with no open ground would
        // otherwise walk every shore plant only to refuse it.
        let ground = if present.is_empty() { 0 } else { self.tile_ground(low) };
        for point in self.bed_points(low, TILE_M) {
            if let Some((model, at)) = self.bed_plant(point) {
                let levels = catalogue.levels[band][usize::from(model)];
                self.place(tile, model, levels, at, plants);
            }
        }
        if ground == 0 {
            return;
        }
        let h = hash((low.x / TILE_M).floor() as i64, (low.y / TILE_M).floor() as i64);
        let turn = ((h >> 4) % 4) as f64 * std::f64::consts::PI / 2.0;
        let mirrored = (h >> 6) & 1 == 1;
        let (sin, cos) = turn.sin_cos();
        // Past the patch switch only rocks, bedrock and logs draw.
        let only_kept = ground == 2 || band >= catalogue.patched_from;
        for set in present {
            let tiles = &catalogue.tiles[set as usize];
            if tiles.is_empty() {
                continue;
            }
            let authored = &tiles[tile_index(set, tiles.len(), h, centre)];
            let count = if only_kept { authored.kept.len() } else { authored.plants.len() };
            for i in 0..count {
                let plant = authored.plants[if only_kept { authored.kept[i] as usize } else { i }];
                let levels = catalogue.levels[band][usize::from(plant.model)];
                if levels == 0 {
                    continue;
                }
                let (mut x, z) = (f64::from(plant.x), f64::from(plant.z));
                let mut yaw = f64::from(plant.yaw);
                if mirrored {
                    x = -x;
                    yaw = std::f64::consts::PI - yaw;
                }
                let way = Vector2::new((x * cos + z * sin) as f32, (-x * sin + z * cos) as f32);
                let at = centre + way;
                let model = &catalogue.models[usize::from(plant.model)];
                let y = if set == Set::Lakeshore && !model.loose_stone {
                    if random(at) >= self.bank_share(at) {
                        continue;
                    }
                    self.bank_height(at)
                } else {
                    let cover = self.cover_at(at, model.loose_stone);
                    if cover <= 0.0 || random(at) >= cover || self.set_at(at) != Some(set) {
                        continue;
                    }
                    self.height_at(at)
                };
                let basis = scaled(turned(yaw + turn), plant.size);
                if model.loose_stone {
                    let (model, size) = (plant.model, plant.size);
                    stones.push(Stone { tile, model, levels, at, y, basis, size });
                    continue;
                }
                let basis = if model.lies_flat { self.tilt_at(at) * basis } else { basis };
                let at = Transform3D::new(basis, Vector3::new(at.x, y as f32, at.y));
                self.place(tile, plant.model, levels, at, plants);
            }
        }
    }

    // Adds a plant to the draws of each of its levels.
    fn place(
        &mut self,
        tile: (i32, i32),
        index: u16,
        levels: u8,
        at: Transform3D,
        plants: &mut Plants,
    ) {
        let ends_m = self.catalogue.models[usize::from(index)].ends_m;
        for (level, draw) in [(FULL, Draw::Full(index)), (REDUCED, Draw::Reduced(index))] {
            if levels & level == 0 {
                continue;
            }
            let end_m = ends_m[usize::from(level == REDUCED)];
            let square = if end_m == DETAIL_END_M {
                let cell = |v: f32| (v / DETAIL_CELL_M).floor() as i32;
                (cell(at.origin.x), cell(at.origin.z))
            } else if end_m > 0.0 {
                tile
            } else {
                (0, 0)
            };
            plants.add(draw, square, at, None);
        }
        if levels & (CARD | WATER_CARD) != 0 {
            let mut card = self.card(index);
            let water = levels & WATER_CARD != 0;
            if !water && self.is_grouped(Vector2::new(at.origin.x, at.origin.z)) {
                card[3] = 1.0;
            }
            let draw = if water { Draw::WaterCard } else { Draw::Card };
            plants.add(draw, (0, 0), at, Some(card));
        }
    }

    // Stands a loose stone on its slab, or on the ground where there is none.
    fn settle(
        &mut self,
        stone: Stone,
        slab: &impl Fn(Vector2) -> f32,
        plants: &mut Plants,
        solid: &mut HashMap<(i32, i32), Vec<Vector4>>,
    ) {
        let Stone { tile, model: index, mut levels, at, mut y, mut basis, size } = stone;
        let model = &self.catalogue.models[usize::from(index)];
        let bounds = model.bounds[0];
        let top = f64::from(slab(at));
        if top > y {
            // On slabs only the full stone draws: its fade finishes without a dark reduced dot.
            if levels & FULL == 0 {
                return;
            }
            levels = FULL;
            let reach = (bounds.size.x * size * 0.5).max(0.1);
            let [x, z] = [Vector2::new(reach, 0.0), Vector2::new(0.0, reach)]
                .map(|way| slab(at + way) - slab(at - way));
            basis = onto(Vector3::new(-x, 2.0 * reach, -z).normalized()) * basis;
            y = y.max(top - f64::from(bounds.end().y) * f64::from(size) * 0.32);
        } else if model.lies_flat {
            basis = self.tilt_at(at) * basis;
        }
        if f64::from(bounds.end().y) * f64::from(size) >= SOLID_HEIGHT_M {
            let width = f64::from(bounds.size.x + bounds.size.z);
            let radius = (width * 0.25 * f64::from(size) * SOLID_SHARE) as f32;
            let reach = Vector2::splat(radius + SOLID_REACH_M);
            let low = ((at - reach) / SOLID_CELL_M).floor();
            let high = ((at + reach) / SOLID_CELL_M).floor();
            for x in low.x as i32..=high.x as i32 {
                for z in low.y as i32..=high.y as i32 {
                    let here = solid.entry((x, z)).or_default();
                    here.push(Vector4::new(at.x, y as f32, at.y, radius));
                }
            }
        }
        let at = Transform3D::new(basis, Vector3::new(at.x, y as f32, at.y));
        self.place(tile, index, levels, at, plants);
    }

    // The grass's exclusion from the cover and the slabs. Zero is kept for a chunk not built yet.
    // O(n^2).
    fn grass_mask(&self) -> Vec<u8> {
        let (mut mask, n) = (self.cover.clone(), self.n());
        for j in 0..n - 1 {
            for i in 0..n - 1 {
                let cover = &mut mask[j * n + i];
                *cover = if self.touches_slab(i, j) { 255 } else { (*cover).clamp(1, 254) };
            }
        }
        mask
    }

    // The ground under the plants. A cell needs its whole margin: alpha-hashed litter on the same
    // ramp as the terrain's blend would trace a second, stippled edge. O(n^2).
    fn duff(&self) -> Duff {
        let mut duff = Duff::default();
        if self.reading.blend.is_none() {
            return duff;
        }
        let (n, lattice) = (self.n(), &self.reading.lattice);
        for j in 0..n - 1 {
            for i in 0..n - 1 {
                let k = [(i, j), (i, j + 1), (i + 1, j), (i + 1, j + 1)];
                let at = |of: &[u8], (i, j): (usize, usize)| of[j * n + i];
                if k.iter().all(|&c| at(&self.cover, c) == 0)
                    || k.iter().any(|&c| at(&lattice.margin, c) < 255)
                {
                    continue;
                }
                for corner in [0, 1, 2, 2, 1, 3] {
                    let (i, j) = k[corner];
                    let p = self.point(i, j);
                    let set = self.set_at(p).unwrap_or(Set::Mesic);
                    let colours = self.catalogue.duff[set as usize];
                    let mut colour = duff_colour(p, colours);
                    colour.a = (f64::from(self.cover[j * n + i]) / 255.0) as f32;
                    duff.places.push(Vector3::new(
                        p.x,
                        (f64::from(self.heights[j * n + i]) + 0.01) as f32,
                        p.y,
                    ));
                    duff.colours.push(colour);
                    duff.far.push(Vector2::new(colours[2].r, colours[2].g));
                    duff.far_and_set.push(Vector2::new(colours[2].b, set as usize as f32));
                }
            }
        }
        duff
    }
}

// The duff's near colour at a point: between its set's two by a fine noise, half greyed and dark.
fn duff_colour(p: Vector2, colours: [Color; 3]) -> Color {
    let (x, z) = (f64::from(p.x), f64::from(p.y));
    let noise = 0.5
        + 0.5
            * (x * 7.1 + (z * 5.3).sin() * 2.0).sin()
            * (z * 6.7 + (x * 4.1).sin() * 2.0).cos();
    let noise = ((noise - 0.2) / 0.6).clamp(0.0, 1.0) as f32;
    let [a, b] = [colours[0], colours[1]].map(|c| [c.r, c.g, c.b]);
    let near = [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * noise);
    let grey = (near[0] + near[1] + near[2]) / 3.0;
    let [r, g, b] = near.map(|c| (c + (grey - c) * 0.35) * 0.6);
    Color::from_rgb(r, g, b)
}

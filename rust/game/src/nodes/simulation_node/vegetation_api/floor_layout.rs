// SPDX-License-Identifier: GPL-3.0-or-later

//! The layout of a forest floor chunk (`RENDER-151`): which plants stand where on the ground a
//! reading answered, and the arrays its draws take. A background job lays a chunk out as soon as
//! it has read it ([`super::floor_readings`]); the script makes Godot's objects of the result.
//!
//! - **Near chunks** ([`near`]) stamp 12 m tiles of authored plants, each plant as the models its
//!   distance band needs, with the duff under them and the mask the grass thins under.
//! - **Far chunks** ([`far`]) lay whole patches and groups of plants, each one picture, and the
//!   water's plants.
//!
//! [`rules`] says what grows at a point. The plants, their models' sizes and which model serves
//! which band come from the script once, as the [`FloorCatalogue`]: it loads the pack.

mod far;
#[cfg(test)]
mod fixtures;
mod near;
mod rules;

use far::FarLayout;
use near::NearLayout;
pub(crate) use rules::beds_under;

use super::floor_readings::FloorReading;
use super::water_plant_window::WaterPlantGrid;
use godot::builtin::Aabb;
use godot::prelude::*;
use std::collections::HashMap;

/// A near chunk's side and the step of its ground lattice.
pub(super) const CHUNK_M: f32 = 24.0;
pub(super) const GROUND_STEP_M: f32 = 1.0;
/// A far chunk's side and the step of its ground lattice.
pub(super) const FAR_CHUNK_M: f32 = 96.0;
pub(super) const FAR_STEP_M: f32 = 1.5;
/// How far past a chunk its ground's classes are read: their warp, and a texel's blend.
pub(super) const WEIGHTS_PAD_M: f32 = 11.5;
/// The side of the square blocks that groups draw, or patches, as a whole.
const GROUP_BLOCK_M: f32 = 6.0;

/// A set of plants that grow together, by its place in the script's `SET_NAMES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Set {
    Mesic = 0,
    DryHeath = 1,
    Lakeshore = 6,
}

// The levels a plant may draw in a band, as the script's bits.
const FULL: u8 = 1;
const REDUCED: u8 = 2;
const CARD: u8 = 4;
const WATER_CARD: u8 = 8;

/// What draws a group of plants: a model at a level, or the card that stands for every model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Draw {
    Full(u16),
    Reduced(u16),
    Card,
    WaterCard,
}

impl Draw {
    // The script's number: twice the model, one more for its reduced level; -1 and -2 the cards.
    fn number(self) -> i64 {
        match self {
            Self::Full(model) => i64::from(model) * 2,
            Self::Reduced(model) => i64::from(model) * 2 + 1,
            Self::Card => -1,
            Self::WaterCard => -2,
        }
    }
}

/// A floor model as the layout needs it.
struct Model {
    lies_flat: bool,
    loose_stone: bool,
    floats: bool,
    /// Its layer of the cards' pictures, if it has one, and the height its card sways by.
    card: Option<f32>,
    card_sway: f32,
    /// By level (full, reduced): the mesh's bounds, and the distance past which it keeps none of
    /// its plants, 0 for one that lasts to the ring's end.
    bounds: [Aabb; 2],
    ends_m: [f32; 2],
}

/// A 12 m tile of authored plants, about its centre.
#[derive(Default)]
struct Tile {
    plants: Vec<TilePlant>,
    /// The rocks, bedrock and logs among them: all that draws past the patches.
    kept: Vec<u32>,
}

#[derive(Clone, Copy)]
struct TilePlant {
    model: u16,
    x: f32,
    z: f32,
    yaw: f32,
    size: f32,
}

/// The pack's floor as the script loaded it: what may stand on a chunk, and what draws it.
pub(crate) struct FloorCatalogue {
    models: Vec<Model>,
    /// By band, by model: the levels it draws there.
    levels: Vec<Vec<u8>>,
    /// The first band that lies wholly past the patches' switch.
    patched_from: usize,
    /// By set: its tiles, its patches' layers and its duff's two colours and far colour.
    tiles: Vec<Vec<Tile>>,
    patches: Vec<Vec<i32>>,
    duff: Vec<[Color; 3]>,
    /// By kind of bed plant less one: the models.
    beds: Vec<Vec<u16>>,
    /// The first group's layer.
    groups_from: Option<i32>,
    /// Whether the far chunks draw the water's plants.
    far_water: bool,
}

impl FloorCatalogue {
    /// Reads the script's dictionary ([`SimulationNode::set_floor_catalogue`]).
    pub(super) fn read(from: &VarDictionary) -> Option<Self> {
        let bytes = |key: &str| from.get(key)?.try_to::<PackedByteArray>().ok();
        let floats = |key: &str| from.get(key)?.try_to::<PackedFloat32Array>().ok();
        let list = |key: &str| from.get(key)?.try_to::<VarArray>().ok();
        let (flags, cards, sways) = (bytes("flags")?, floats("cards")?, floats("sways")?);
        let (bounds, ends) = (list("bounds")?, floats("ends")?);
        let count = flags.len();
        if [cards.len(), sways.len(), bounds.len() / 2, ends.len() / 2] != [count; 4] {
            return None;
        }
        let models = (0..count)
            .map(|i| {
                Some(Model {
                    lies_flat: flags[i] & 1 != 0,
                    loose_stone: flags[i] & 2 != 0,
                    floats: flags[i] & 4 != 0,
                    card: (cards[i] >= 0.0).then_some(cards[i]),
                    card_sway: sways[i],
                    bounds: [bounds.at(2 * i).try_to().ok()?, bounds.at(2 * i + 1).try_to().ok()?],
                    ends_m: [ends[2 * i], ends[2 * i + 1]],
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let known = |model: i32| (model >= 0 && (model as usize) < count).then_some(model as u16);
        let levels: Vec<Vec<u8>> = list("levels")?
            .iter_shared()
            .map(|band| Some(band.try_to::<PackedByteArray>().ok()?.to_vec()))
            .collect::<Option<_>>()?;
        let tiles = list("tiles")?
            .iter_shared()
            .map(|set| {
                let set = set.try_to::<VarArray>().ok()?;
                set.iter_shared().map(|tile| Tile::read(&tile.try_to().ok()?, known)).collect()
            })
            .collect::<Option<Vec<Vec<Tile>>>>()?;
        let numbers = |key: &str| -> Option<Vec<Vec<i32>>> {
            list(key)?
                .iter_shared()
                .map(|of| Some(of.try_to::<PackedInt32Array>().ok()?.to_vec()))
                .collect()
        };
        let colours = from.get("duff")?.try_to::<PackedColorArray>().ok()?;
        let beds = (numbers("beds")?.into_iter())
            .map(|kind| kind.into_iter().map(known).collect())
            .collect::<Option<Vec<Vec<u16>>>>()?;
        let catalogue = Self {
            models,
            patched_from: from.get("patched_from")?.try_to::<i64>().ok()? as usize,
            tiles,
            patches: numbers("patches")?,
            duff: colours.as_slice().as_chunks::<3>().0.to_vec(),
            beds,
            groups_from: from.get("groups_from")?.try_to::<i32>().ok().filter(|&first| first >= 0),
            far_water: from.get("far_water")?.try_to::<bool>().ok()?,
            levels,
        };
        let sets = Set::Lakeshore as usize + 1;
        let whole = [catalogue.tiles.len(), catalogue.patches.len(), catalogue.duff.len()]
            .iter()
            .all(|&len| len >= sets)
            && !catalogue.levels.is_empty()
            && catalogue.levels.iter().all(|band| band.len() == count)
            && (catalogue.groups_from.is_none() || !catalogue.tiles[Set::Mesic as usize].is_empty());
        whole.then_some(catalogue)
    }
}

impl Tile {
    fn read(from: &VarDictionary, known: impl Fn(i32) -> Option<u16>) -> Option<Self> {
        let floats = |key: &str| from.get(key)?.try_to::<PackedFloat32Array>().ok();
        let (x, z, yaw, size) = (floats("x")?, floats("z")?, floats("yaw")?, floats("size")?);
        let models = from.get("model")?.try_to::<PackedInt32Array>().ok()?;
        if [x.len(), z.len(), yaw.len(), size.len()] != [models.len(); 4] {
            return None;
        }
        let plants = (0..models.len())
            .map(|i| {
                let model = known(models[i])?;
                Some(TilePlant { model, x: x[i], z: z[i], yaw: yaw[i], size: size[i] })
            })
            .collect::<Option<Vec<_>>>()?;
        let kept = from.get("kept")?.try_to::<PackedInt32Array>().ok()?;
        let kept: Vec<u32> = kept.as_slice().iter().map(|&i| i as u32).collect();
        kept.iter().all(|&i| (i as usize) < plants.len()).then_some(Self { plants, kept })
    }
}

/// How the terrain draws one patch of its ungraded ground.
#[derive(Clone, Debug)]
struct DrawnPatch {
    key: Vector2i,
    /// The drawn cell in source samples.
    step: i32,
    /// Whether graded cells draw it rather than a plane mesh: the two split their cells on
    /// different diagonals.
    cells: bool,
    /// The 64 m tiles that graded levels draw instead, whose ground is the graded query's.
    graded: Vec<Vector2i>,
}

/// How the terrain draws the patches a chunk meets, when its layout was asked for.
#[derive(Clone, Debug)]
pub(crate) struct Drawn {
    /// Half the world's size: patches and tiles count from its edge.
    half: Vector2,
    span: f32,
    patches: Vec<DrawnPatch>,
}

impl Drawn {
    /// Reads the script's dictionary ([`SimulationNode::request_floor_layout`]); `None` for one
    /// that is not whole.
    pub(super) fn read(from: &VarDictionary) -> Option<Self> {
        let patches = (from.get("patches")?.try_to::<VarDictionary>().ok()?.iter_shared())
            .map(|(key, patch)| {
                let patch = patch.try_to::<VarDictionary>().ok()?;
                Some(DrawnPatch {
                    key: key.try_to().ok()?,
                    step: patch.get("step")?.try_to().ok()?,
                    cells: patch.get("cells")?.try_to().ok()?,
                    graded: tiles_of(&patch.get("graded")?)?,
                })
            })
            .collect::<Option<_>>()?;
        let span = from.get("span")?.try_to::<f32>().ok().filter(|&span| span > 0.0)?;
        Some(Self { half: from.get("half")?.try_to().ok()?, span, patches })
    }

    fn patch(&self, key: Vector2i) -> Option<&DrawnPatch> {
        self.patches.iter().find(|patch| patch.key == key)
    }
}

// A list of tiles: the graded renderer hands over a typed array, the script a plain one, and a
// conversion takes only its own kind.
fn tiles_of(from: &Variant) -> Option<Vec<Vector2i>> {
    if let Ok(typed) = from.try_to::<Array<Vector2i>>() {
        return Some(typed.iter_shared().collect());
    }
    let plain = from.try_to::<VarArray>().ok()?;
    plain.iter_shared().map(|tile| tile.try_to().ok()).collect()
}

/// The level of detail a chunk is laid out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FloorLevel {
    /// A near chunk in a distance band of the script's `BANDS_M`.
    Near(u8),
    Far,
}

/// A laid-out chunk.
pub(crate) enum FloorLayout {
    Near(NearLayout),
    Far(FarLayout),
}

impl FloorLayout {
    /// Lays out the chunk at `origin` from its `reading`; `drawn` says how the terrain draws its
    /// ground and `slab` answers the top of the rock or ground at a point. `O(n^2 + plants)`.
    pub(super) fn of(
        catalogue: &FloorCatalogue,
        reading: &FloorReading,
        origin: Vector2,
        level: FloorLevel,
        drawn: Option<&Drawn>,
        slab: impl Fn(Vector2) -> f32,
    ) -> Self {
        let step = if level == FloorLevel::Far { FAR_STEP_M } else { GROUND_STEP_M };
        let mut site = FloorSite::new(catalogue, reading, origin, step);
        match level {
            FloorLevel::Near(band) => {
                let band = usize::from(band).min(catalogue.levels.len() - 1);
                Self::Near(NearLayout::lay(&mut site, band, drawn, slab))
            }
            FloorLevel::Far => Self::Far(FarLayout::lay(&mut site, drawn)),
        }
    }

    pub(super) fn to_dictionary(&self) -> VarDictionary {
        match self {
            Self::Near(layout) => layout.to_dictionary(),
            Self::Far(layout) => layout.to_dictionary(),
        }
    }
}

/// A chunk being laid out: its reading, the ground as it is drawn, and the cover so far.
struct FloorSite<'a> {
    catalogue: &'a FloorCatalogue,
    reading: &'a FloorReading,
    origin: Vector2,
    step: f32,
    heights: Vec<f32>,
    cover: Vec<u8>,
    // By block of GROUP_BLOCK_M, whether groups draw it.
    grouped: HashMap<(i32, i32), bool>,
}

impl<'a> FloorSite<'a> {
    fn new(
        catalogue: &'a FloorCatalogue,
        reading: &'a FloorReading,
        origin: Vector2,
        step: f32,
    ) -> Self {
        Self {
            catalogue,
            reading,
            origin,
            step,
            heights: reading.lattice.heights.clone(),
            cover: Vec::new(),
            grouped: HashMap::new(),
        }
    }

    fn n(&self) -> usize {
        self.reading.lattice.n
    }

    // The place of lattice point `i`, `j`.
    fn point(&self, i: usize, j: usize) -> Vector2 {
        self.origin + Vector2::new(i as f32, j as f32) * self.step
    }

    /// Whether the block around a point draws groups: every lattice point of it lies in the
    /// group's set alone, by the biome map, so near and far chunks agree. `O(1)`, once a block.
    fn is_grouped(&mut self, p: Vector2) -> bool {
        if self.catalogue.groups_from.is_none() {
            return false;
        }
        let block = (p / GROUP_BLOCK_M).floor();
        let key = (block.x as i32, block.y as i32);
        if let Some(&known) = self.grouped.get(&key) {
            return known;
        }
        let pure = (0..9).all(|i| {
            let way = Vector2::new((i % 3) as f32, (i / 3) as f32);
            let weights = self.weights_at(block * GROUP_BLOCK_M + way * GROUP_BLOCK_M * 0.5);
            weights.dry == 0.0 && !weights.bank
        });
        self.grouped.insert(key, pure);
        pure
    }

    /// The plant at a point of the bed lattice, or `None` for open water. The same at every
    /// level: its place, model, turn and size come from the point.
    fn bed_plant(&self, point: Vector2i) -> Option<(u16, Transform3D)> {
        let p = rules::bed_place(point);
        let [reed, lily] = self.reading.plants.as_ref()?.densities_at(p);
        let bed = rules::Bed::at(reed, lily, p, point)?;
        let models = self.catalogue.beds.get(bed as usize - 1).filter(|of| !of.is_empty())?;
        let h = rules::hash(point.x.into(), point.y.into());
        let y = self.water_height(p, bed == rules::Bed::Lily)?;
        let size = (0.86 + 0.28 * rules::unit(h >> 5)) as f32;
        let basis = scaled(rules::turned(rules::unit(h >> 7) * std::f64::consts::TAU), size);
        let model = models[(h >> 3) as usize % models.len()];
        Some((model, Transform3D::new(basis, Vector3::new(p.x, y as f32, p.y))))
    }

    /// The points of the bed lattice over the square at `low`, `size` a side, row by row; none
    /// where its water holds no bed.
    fn bed_points(&self, low: Vector2, size: f32) -> impl Iterator<Item = Vector2i> + use<> {
        let bedded = self.reading.plants.as_ref().is_some_and(|grid| grid.bed_in(low, size));
        let side = if bedded { (size / rules::BED_STEP_M).round() as i32 } else { 0 };
        let first = (low / rules::BED_STEP_M).round();
        let first = Vector2i::new(first.x as i32, first.y as i32);
        (0..side * side).map(move |at| first + Vector2i::new(at % side, at / side))
    }

    /// A plant's own numbers on its card: the picture's layer, how it lies (1 on the ground, 2 on
    /// the water) and the height it sways by; the last is 1 where a group replaces it.
    fn card(&self, model: u16) -> [f32; 4] {
        let model = &self.catalogue.models[usize::from(model)];
        let lies = if model.floats { 2.0 } else { f32::from(u8::from(model.lies_flat)) };
        [model.card.unwrap_or(0.0), lies, model.card_sway, 0.0]
    }
}

fn scaled(basis: Basis, by: f32) -> Basis {
    Basis { rows: basis.rows.map(|row| row * by) }
}

// A multimesh's instance: its transform's three rows, then its own four numbers.
fn push_instance(buffer: &mut Vec<f32>, at: &Transform3D, own: [f32; 4]) {
    let place = [at.origin.x, at.origin.y, at.origin.z];
    for (row, place) in at.basis.rows.iter().zip(place) {
        buffer.extend_from_slice(&[row.x, row.y, row.z, place]);
    }
    buffer.extend_from_slice(&own);
}

impl WaterPlantGrid {
    // The densities of reeds and lilies at a point, 0 to 1, bilinear between texel centres.
    fn densities_at(&self, p: Vector2) -> [f64; 2] {
        let (bounds, width, height) = self.extent();
        let texel_m = bounds.z / width as f32;
        let g = (p - Vector2::new(bounds.x, bounds.y)) / texel_m - Vector2::splat(0.5);
        let i = (g.x.floor().max(0.0) as usize).min(width - 1);
        let j = (g.y.floor().max(0.0) as usize).min(height - 1);
        let (i1, j1) = ((i + 1).min(width - 1), (j + 1).min(height - 1));
        let f = (g - Vector2::new(i as f32, j as f32))
            .coord_max(Vector2::ZERO)
            .coord_min(Vector2::ONE);
        self.beds().map(|of| {
            let at = |i: usize, j: usize| f64::from(of[j * width + i]);
            let top = rules::lerp(at(i, j), at(i1, j), f.x.into());
            rules::lerp(top, rules::lerp(at(i, j1), at(i1, j1), f.x.into()), f.y.into()) / 255.0
        })
    }

    // Whether a texel within reach of the square at `low`, `size` a side, has a bed.
    // O(texels under it).
    fn bed_in(&self, low: Vector2, size: f32) -> bool {
        let (bounds, width, height) = self.extent();
        let texel_m = bounds.z / width as f32;
        let corner = low - Vector2::new(bounds.x, bounds.y);
        let first = (corner / texel_m).floor() - Vector2::ONE;
        let last = ((corner + Vector2::splat(size)) / texel_m).floor() + Vector2::ONE;
        let range = |first: f32, last: f32, side: usize| {
            first.max(0.0) as usize..((last + 1.0).max(0.0) as usize).min(side)
        };
        let [reed, lily] = self.beds();
        range(first.y, last.y, height).any(|j| {
            range(first.x, last.x, width).any(|i| reed[j * width + i] > 0 || lily[j * width + i] > 0)
        })
    }
}

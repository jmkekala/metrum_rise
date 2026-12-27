// SPDX-License-Identifier: GPL-3.0-or-later

//! The biome map: one natural site type per terrain sample (`VEG-53`).
//!
//! Each terrain sample of the world carries the ground's natural site type, after the Finnish
//! forest site types: mesic, herb-rich, dry heath and rocky forest, spruce, pine and open mire,
//! lakeshore, meadow, esker, clearcut and water. It is the authored land, not what stands on it:
//! a road grades the ground and the biome under it stays, so removing the road gives the forest
//! floor back. Ground cover placement and the terrain debug view read it; gameplay may later
//! (building cost on mire or bedrock).
//!
//! Two layers:
//! - [`AuthoredBiomes`]: what a world definition stores, from real open data where the importer
//!   (`tools/import_biome_map.py`) found it and [`BIOME_UNKNOWN`] elsewhere. The biome brush
//!   writes here too, flagged [`BIOME_PAINTED`]: a painted class wins over the shore band and the
//!   open data, and does not make a world surveyed.
//! - [`BiomeMap`]: every sample resolved, by [`derive::resolve_biome_map`] when a world is
//!   created (authored values, then water, shore and terrain rules for the gaps). The save
//!   stores it, so a loaded game reads exactly the map it was saved with, whatever terrain edits
//!   happened since the world was created.

pub(crate) mod beach;
pub(crate) mod bedrock;
pub(crate) mod derive;

use crate::simulation::core::config::WorldConfig;
use crate::simulation::core::sparse_chunk_grid::SparseChunkGrid;
use std::collections::HashMap;

/// Stored value of an authored sample that no source classified.
pub(crate) const BIOME_UNKNOWN: u8 = 0xFF;

/// Flag on a stored authored class that the biome brush painted rather than the open data
/// gave (`VEG-53`): stored as `class | BIOME_PAINTED`.
pub(crate) const BIOME_PAINTED: u8 = 0x40;

// The low nibble remains a class. Bits 4 and 5 are mutually exclusive
// exposure overrides in saved and authored samples, also used as brush ids.
/// Expose the bedrock regardless of natural outcrop density.
pub(crate) const ROCK_ADD: u8 = 0x10;
/// Keep soil even where the derivation would expose rock.
pub(crate) const ROCK_ERASE: u8 = 0x20;
/// Mask to remove before interpreting a sample as a class.
pub(crate) const ROCK_MASK: u8 = ROCK_ADD | ROCK_ERASE;
// An override on an unsurveyed cell leaves its underlying class procedural.
const UNCLASSIFIED: u8 = 0x0f;

/// Exposure instruction on a stored biome byte.
pub(crate) fn rock_bits(byte: u8) -> u8 {
    if byte == BIOME_UNKNOWN {
        0
    } else {
        byte & ROCK_MASK
    }
}

/// Change only the exposure instruction on an authored sample.
pub(crate) fn with_rock(byte: u8, bits: u8) -> u8 {
    let source = if byte == BIOME_UNKNOWN {
        UNCLASSIFIED
    } else {
        byte & !ROCK_MASK
    };
    source | bits
}

/// Whether a stored authored sample is valid, including an override on unknown land.
pub(crate) fn valid_source(byte: u8) -> bool {
    byte == BIOME_UNKNOWN
        || (rock_bits(byte) != ROCK_MASK
            && (decode_authored(byte).is_some()
                || (rock_bits(byte) != 0 && byte & !ROCK_MASK == UNCLASSIFIED)))
}

fn valid_sample(byte: u8) -> bool {
    byte & ROCK_MASK != ROCK_MASK && Biome::from_id(byte & !ROCK_MASK).is_some()
}

/// An authored sample's class and whether the brush painted it; `None` for an unknown sample or
/// a byte no class has.
pub(crate) fn decode_authored(byte: u8) -> Option<(Biome, bool)> {
    let painted = byte != BIOME_UNKNOWN && byte & BIOME_PAINTED != 0;
    Biome::from_id(byte & !(BIOME_PAINTED | ROCK_MASK)).map(|class| (class, painted))
}

// Side of the sample blocks whose edits `BiomeMap::generation_over` counts: 128 m on an 8 m
// world, so a patch's texture is rebuilt for a stroke a block from its edge and not one a
// storage chunk away.
const GENERATION_BLOCK: usize = 16;

/// Number of biome classes; class ids are `0..BIOME_COUNT`.
pub(crate) const BIOME_COUNT: usize = 15;

/// The debug view's colour of each class, in id order: the terrain shader's
/// `BIOME_DEBUG_COLORS` (`terrain_surface.gdshaderinc`) and `metrum-game biomes` draw these.
pub(crate) const BIOME_DEBUG_RGB: [[u8; 3]; BIOME_COUNT] = [
    [46, 122, 46],
    [122, 204, 56],
    [168, 117, 56],
    [143, 143, 153],
    [20, 87, 87],
    [122, 87, 158],
    [224, 140, 204],
    [102, 224, 235],
    [255, 219, 64],
    [250, 117, 31],
    [224, 41, 41],
    [20, 56, 178],
    [95, 188, 118],
    [25, 160, 115],
    [232, 208, 176],
];

/// The natural site type of one terrain sample. Ids are save data: append, never renumber.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Biome {
    /// Tuore kangas (MT) and the richer lehtomainen kangas (OMT): bilberry and feather moss
    /// under spruce or mixed stands. The default.
    MesicForest = 0,
    /// Lehto (grove): ferns, tall herbs, raspberry, broadleaves.
    HerbRichForest = 1,
    /// Kuivahko and kuiva kangas (VT, CT): lingonberry, heather, lichen under pine.
    DryHeathForest = 2,
    /// Kalliomaa: thin soil on bedrock, outcrops and lichen.
    RockyForest = 3,
    /// Korpi: spruce on peat, sphagnum hummocks, horsetail.
    SpruceMire = 4,
    /// Räme: pine on bog, dwarf shrubs.
    PineMire = 5,
    /// Neva and letto: open sedge and sphagnum, no trees.
    OpenMire = 6,
    /// The low band along lakes: sedge, reeds, stones.
    Lakeshore = 7,
    /// Meadow, old field, pasture and park: grass and herbs, no forest floor.
    Meadow = 8,
    /// Harju: sorted gravel and sand ridges, dry pine heath.
    Esker = 9,
    /// Hakkuuaukea and taimikko: a clearcut or young regrowth.
    Clearcut = 10,
    /// Under a lake or river surface when the world was created.
    Water = 11,
    /// Painted grass at ordinary yard care.
    Lawn = 12,
    /// Upper endpoint of the saved grass care scale.
    KeptLawn = 13,
    /// A sandy lake beach, bare sand from the back edge into the shallows (`VEG-58`). Only the
    /// brush makes one.
    Beach = 14,
}

impl Biome {
    /// Every class in id order.
    pub(crate) const ALL: [Biome; BIOME_COUNT] = [
        Biome::MesicForest,
        Biome::HerbRichForest,
        Biome::DryHeathForest,
        Biome::RockyForest,
        Biome::SpruceMire,
        Biome::PineMire,
        Biome::OpenMire,
        Biome::Lakeshore,
        Biome::Meadow,
        Biome::Esker,
        Biome::Clearcut,
        Biome::Water,
        Biome::Lawn,
        Biome::KeptLawn,
        Biome::Beach,
    ];

    /// The class with this id, or `None` for an id no class has.
    pub(crate) fn from_id(id: u8) -> Option<Biome> {
        Self::ALL.get(usize::from(id)).copied()
    }

    /// Stable snake-case name, as debug probes and tools print it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Biome::MesicForest => "mesic_forest",
            Biome::HerbRichForest => "herb_rich_forest",
            Biome::DryHeathForest => "dry_heath_forest",
            Biome::RockyForest => "rocky_forest",
            Biome::SpruceMire => "spruce_mire",
            Biome::PineMire => "pine_mire",
            Biome::OpenMire => "open_mire",
            Biome::Lakeshore => "lakeshore",
            Biome::Meadow => "meadow",
            Biome::Esker => "esker",
            Biome::Clearcut => "clearcut",
            Biome::Water => "water",
            Biome::Lawn => "lawn",
            Biome::KeptLawn => "kept_lawn",
            Biome::Beach => "beach",
        }
    }

    /// Maintenance and standing height (centimetres) at the saved care anchors.
    pub(crate) fn grass_care(self) -> [u8; 2] {
        match self {
            Self::Lawn => [165, 12],
            Self::KeptLawn => [255, 7],
            _ => [0, 60],
        }
    }

    /// Whether the class is peatland, which the shore band does not replace.
    pub(crate) fn is_mire(self) -> bool {
        matches!(self, Biome::SpruceMire | Biome::PineMire | Biome::OpenMire)
    }
}

/// The biome at one point: the dominant class, the runner-up and the runner-up's share.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BiomeSample {
    /// The class with the largest bilinear weight among the four surrounding samples.
    pub primary: Biome,
    /// The class with the next largest weight; equal to `primary` where all four agree.
    pub secondary: Biome,
    /// The secondary's share of the two, `0.0..=0.5`.
    pub blend: f32,
}

impl BiomeSample {
    /// A point wholly inside one class.
    pub(crate) fn pure(biome: Biome) -> Self {
        Self {
            primary: biome,
            secondary: biome,
            blend: 0.0,
        }
    }
}

// The terrain-sample lattice both layers share: sample (i, j) lies at origin + (i, j) * cell.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SampleLattice {
    width: usize,
    height: usize,
    cell_m: f32,
    origin_x: f32,
    origin_z: f32,
}

impl SampleLattice {
    fn from_world_config(config: &WorldConfig) -> Self {
        let (origin_x, origin_z) = config.terrain_world_origin_m();
        Self {
            width: config.terrain_grid_width(),
            height: config.terrain_grid_height(),
            cell_m: config.terrain_cell_m.max(f32::EPSILON),
            origin_x,
            origin_z,
        }
    }

    // Fractional sample coordinates, clamped to the grid so a point outside the world reads the
    // nearest edge sample.
    #[inline]
    fn grid_coords(&self, world_x: f32, world_z: f32) -> (f32, f32) {
        let gx = (world_x - self.origin_x) / self.cell_m;
        let gz = (world_z - self.origin_z) / self.cell_m;
        let max_x = self.width.saturating_sub(1) as f32;
        let max_z = self.height.saturating_sub(1) as f32;
        // `clamp` passes NaN through; `max` then `min` turns it into 0.
        (gx.max(0.0).min(max_x), gz.max(0.0).min(max_z))
    }
}

/// Authored biome classes as a world definition stores them; [`BIOME_UNKNOWN`] where no source
/// classified the sample.
#[derive(Clone, Debug)]
pub(crate) struct AuthoredBiomes {
    lattice: SampleLattice,
    classes: SparseChunkGrid<u8>,
}

impl AuthoredBiomes {
    /// An authored layer with no classified sample, on the world's terrain lattice.
    pub(crate) fn from_world_config(config: &WorldConfig) -> Self {
        let lattice = SampleLattice::from_world_config(config);
        Self {
            lattice,
            classes: SparseChunkGrid::new(
                lattice.width,
                lattice.height,
                config.terrain_storage_chunk_cells(),
                BIOME_UNKNOWN,
            ),
        }
    }

    /// Sample dimensions `(width, height)`.
    pub(crate) fn grid_dimensions(&self) -> (usize, usize) {
        (self.lattice.width, self.lattice.height)
    }

    /// The authored class of one sample, painted or from open data; `None` where no source
    /// classified it.
    #[cfg(test)]
    pub(crate) fn get(&self, x: usize, z: usize) -> Option<Biome> {
        decode_authored(self.classes.get(x, z)).map(|(class, _)| class)
    }

    /// Sets one sample from open data; `None` clears it back to unknown.
    #[cfg(test)]
    pub(crate) fn set(&mut self, x: usize, z: usize, biome: Option<Biome>) {
        self.classes
            .set(x, z, biome.map_or(BIOME_UNKNOWN, |biome| biome as u8));
    }

    /// One sample's stored byte: a class, a class flagged [`BIOME_PAINTED`] or
    /// [`BIOME_UNKNOWN`].
    pub(crate) fn stored(&self, x: usize, z: usize) -> u8 {
        self.classes.get(x, z)
    }

    /// Sets one sample's stored byte, as [`Self::stored`] gives it.
    pub(crate) fn set_stored(&mut self, x: usize, z: usize, byte: u8) {
        debug_assert!(valid_source(byte));
        self.classes.set(x, z, byte);
    }

    /// Side of the storage chunks the layer is saved in, in samples.
    pub(crate) fn chunk_size(&self) -> usize {
        self.classes.chunk_size()
    }

    /// Whether no sample is classified (a world without biome data or painting).
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.classes.materialized_chunk_count() == 0
    }

    /// Row-major stored bytes, [`BIOME_UNKNOWN`] for unknown. O(samples).
    pub(crate) fn clone_dense(&self) -> Vec<u8> {
        self.classes.clone_dense()
    }

    /// Replaces every sample from row-major stored bytes; an id no class has is refused.
    pub(crate) fn replace_from_dense(&mut self, dense: &[u8]) -> Result<(), String> {
        if let Some(bad) = dense.iter().find(|&&id| !valid_source(id)) {
            return Err(format!("unknown authored biome id {bad}"));
        }
        self.classes.replace_from_dense(dense)
    }
}

/// Where a world's forest and open land come from (`VEG-03`): which of the generator's stand
/// field and the map's own classes decides whether a tree candidate stands in a forest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LandCover {
    /// The vegetation generator's stand field, as on a world without biome data: the map's
    /// classes pick species and size inside a stand and outside one, not where stands are.
    StandField = 0,
    /// The map: a world with surveyed biome data, whose fields, open mires and clearcuts are
    /// mapped, so every other class is forest. The stand field is not read.
    Surveyed = 1,
}

impl LandCover {
    /// The stored code's land cover; `None` for a code no build wrote.
    pub(crate) fn from_code(code: i64) -> Option<Self> {
        match code {
            0 => Some(Self::StandField),
            1 => Some(Self::Surveyed),
            _ => None,
        }
    }
}

/// Every terrain sample's resolved biome, the map ground cover, debug views and later gameplay
/// read. Immutable between edits: the core hands it out as an `Arc` and replaces it whole.
#[derive(Clone, Debug)]
pub(crate) struct BiomeMap {
    lattice: SampleLattice,
    classes: SparseChunkGrid<u8>,
    land_cover: LandCover,
    revision: u64,
    // The revision this map was installed at by a rederivation or load (`with_revision`); paint
    // and undo leave it, so it names the map a product's per-block generations count from.
    installed_revision: u64,
    // Advances with every painted stamp and undo (`VEG-53`), inside a stroke as well, while the
    // revision moves once a stroke: what a live view of the painting keys on.
    edit_generation: u64,
    // Edits per block of `GENERATION_BLOCK` x `GENERATION_BLOCK` samples, by block coordinates:
    // a product that reads a few blocks keys on their sum ([`Self::generation_over`]) and is
    // rebuilt only where a stroke reached.
    block_generations: HashMap<(usize, usize), u64>,
    // The same for the classes alone, which a terrain stroke leaves while it moves the exposure:
    // the floor textures read only them ([`Self::class_generation_over`]).
    class_generations: HashMap<(usize, usize), u64>,
    // Exposed bedrock per sample, 0..=255 ([`bedrock`], `VEG-48`): derived from the terrain,
    // water and classes, never saved; a load or an edit rebuilds it.
    exposure: SparseChunkGrid<u8>,
}

impl BiomeMap {
    /// A map of all [`Biome::MesicForest`] on the world's terrain lattice, its land cover from
    /// the stand field, at revision 0.
    pub(crate) fn from_world_config(config: &WorldConfig) -> Self {
        let lattice = SampleLattice::from_world_config(config);
        Self {
            lattice,
            classes: SparseChunkGrid::new(
                lattice.width,
                lattice.height,
                config.terrain_storage_chunk_cells(),
                Biome::MesicForest as u8,
            ),
            land_cover: LandCover::StandField,
            revision: 0,
            installed_revision: 0,
            edit_generation: 0,
            block_generations: HashMap::new(),
            class_generations: HashMap::new(),
            exposure: SparseChunkGrid::new(
                lattice.width,
                lattice.height,
                config.terrain_storage_chunk_cells(),
                0,
            ),
        }
    }

    /// Where the world's forest and open land come from.
    pub(crate) fn land_cover(&self) -> LandCover {
        self.land_cover
    }

    /// Returns this map with its forest and open land from `land_cover`.
    pub(crate) fn with_land_cover(mut self, land_cover: LandCover) -> Self {
        self.land_cover = land_cover;
        self
    }

    /// Changes whenever a stored sample changes; key cached products on it.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns this map stamped with `revision`.
    pub(crate) fn with_revision(mut self, revision: u64) -> Self {
        self.revision = revision;
        self.installed_revision = revision;
        self
    }

    /// The revision the map was installed at: it moves when the map is rederived or loaded, never
    /// with paint, so a product whose [`Self::generation_over`] stands is current only while this
    /// does too.
    pub(crate) fn installed_revision(&self) -> u64 {
        self.installed_revision
    }

    /// Moves the revision on by one: a painted stroke ended or an undo restored samples.
    pub(crate) fn advance_revision(&mut self) {
        self.revision += 1;
    }

    /// Advances with every painted stamp and undo, also inside a stroke; see
    /// [`Self::revision`] for what moves once a stroke.
    pub(crate) fn edit_generation(&self) -> u64 {
        self.edit_generation
    }

    /// The sum of the edit generations of the sample blocks holding the samples that
    /// [`Self::biome_at`] reads inside the world rectangle `min..max`: it changes when a stamp
    /// or undo changed one of those samples, and otherwise only for one in a block the
    /// rectangle shares. O(blocks in the rectangle), no allocation.
    pub(crate) fn generation_over(&self, min: (f32, f32), max: (f32, f32)) -> u64 {
        self.sum_over(&self.block_generations, min, max)
    }

    /// [`Self::generation_over`] for the classes alone: a change of the exposed bedrock, as a
    /// terrain stroke makes, leaves it.
    pub(crate) fn class_generation_over(&self, min: (f32, f32), max: (f32, f32)) -> u64 {
        self.sum_over(&self.class_generations, min, max)
    }

    fn sum_over(
        &self,
        generations: &HashMap<(usize, usize), u64>,
        min: (f32, f32),
        max: (f32, f32),
    ) -> u64 {
        if generations.is_empty() {
            return 0;
        }
        let (x0, z0) = self.lattice.grid_coords(min.0, min.1);
        let (x1, z1) = self.lattice.grid_coords(max.0, max.1);
        let block = |coord: f32| coord as usize / GENERATION_BLOCK;
        let mut sum = 0u64;
        for bz in block(z0.floor())..=block(z1.ceil()) {
            for bx in block(x0.floor())..=block(x1.ceil()) {
                let generation = generations.get(&(bx, bz)).copied().unwrap_or(0);
                sum = sum.wrapping_add(generation);
            }
        }
        sum
    }

    /// Writes painted or restored samples `(x, z, class id)`, advancing the edit generation and
    /// the generation of every sample block written. The revision stays: the caller moves it
    /// once the stroke ends. O(samples), copying each written storage chunk once when it is
    /// shared.
    pub(crate) fn write_samples(&mut self, samples: &[(usize, usize, u8)]) {
        if samples.is_empty() {
            return;
        }
        let mut last = None;
        for &(x, z, id) in samples {
            debug_assert!(valid_sample(id));
            self.classes.set(x, z, id);
            let key = (x / GENERATION_BLOCK, z / GENERATION_BLOCK);
            // Samples come in runs along a row; count each block once a run.
            if last != Some(key) {
                last = Some(key);
                *self.block_generations.entry(key).or_default() += 1;
                *self.class_generations.entry(key).or_default() += 1;
            }
        }
        self.edit_generation += 1;
    }

    /// Replaces every sample's exposed bedrock from row-major bytes ([`bedrock`]).
    pub(crate) fn replace_exposure_from_dense(&mut self, dense: &[u8]) -> Result<(), String> {
        self.exposure.replace_from_dense(dense)
    }

    /// Writes the exposure of a rectangle of samples, `width` wide from `(x0, z0)`, row-major,
    /// advancing the edit generation and the generation of every block where a byte changed.
    /// Returns the world rectangle `[min_x, min_z, max_x, max_z]` of the changed samples, `None`
    /// when none changed. O(samples).
    pub(crate) fn write_exposure_rect(
        &mut self,
        (x0, z0): (usize, usize),
        width: usize,
        bytes: &[u8],
    ) -> Option<[f32; 4]> {
        let mut bounds: Option<[usize; 4]> = None;
        for (i, &byte) in bytes.iter().enumerate() {
            let (x, z) = (x0 + i % width, z0 + i / width);
            if self.exposure.get(x, z) == byte {
                continue;
            }
            self.exposure.set(x, z, byte);
            *self
                .block_generations
                .entry((x / GENERATION_BLOCK, z / GENERATION_BLOCK))
                .or_default() += 1;
            bounds = Some(bounds.map_or([x, z, x, z], |[a, b, c, d]| {
                [a.min(x), b.min(z), c.max(x), d.max(z)]
            }));
        }
        let [a, b, c, d] = bounds?;
        self.edit_generation += 1;
        let (min_x, min_z) = self.sample_position(a, b);
        let (max_x, max_z) = self.sample_position(c, d);
        Some([min_x, min_z, max_x, max_z])
    }

    /// One sample's exposed bedrock byte.
    pub(crate) fn exposure_byte(&self, x: usize, z: usize) -> u8 {
        self.exposure.get(x, z)
    }

    /// Exposed bedrock at a world point, 0..=1: the bilinear blend of the four surrounding
    /// samples' bytes. O(1), no allocation.
    #[inline]
    pub(crate) fn exposure_at(&self, world_x: f32, world_z: f32) -> f32 {
        self.bilinear_byte(&self.exposure, world_x, world_z, f32::from) / 255.0
    }

    /// Bilinear influence of explicit expose strokes, fading to zero on natural backs.
    pub(crate) fn painted_rock_share(&self, x: f32, z: f32) -> f32 {
        self.bilinear_byte(&self.classes, x, z, |byte| {
            f32::from(rock_bits(byte) == ROCK_ADD)
        })
    }

    #[inline]
    fn bilinear_byte(
        &self,
        grid: &SparseChunkGrid<u8>,
        world_x: f32,
        world_z: f32,
        decode: impl Fn(u8) -> f32,
    ) -> f32 {
        let (gx, gz) = self.lattice.grid_coords(world_x, world_z);
        let x0 = gx.floor() as usize;
        let z0 = gz.floor() as usize;
        let x1 = (x0 + 1).min(self.lattice.width.saturating_sub(1));
        let z1 = (z0 + 1).min(self.lattice.height.saturating_sub(1));
        let (fx, fz) = (gx - x0 as f32, gz - z0 as f32);
        let [a, b, c, d] = grid.get_bilinear_cells(x0, x1, z0, z1).map(decode);
        let top = a + (b - a) * fx;
        let bottom = c + (d - c) * fx;
        top + (bottom - top) * fz
    }

    /// World position of sample `(x, z)`.
    pub(crate) fn sample_position(&self, x: usize, z: usize) -> (f32, f32) {
        (
            self.lattice.origin_x + x as f32 * self.lattice.cell_m,
            self.lattice.origin_z + z as f32 * self.lattice.cell_m,
        )
    }

    /// The samples whose positions lie within `radius` of `(x, z)`, as an inclusive index range
    /// on each axis clamped to the grid; `None` when the disc misses the world.
    pub(crate) fn sample_range(
        &self,
        (x, z): (f32, f32),
        radius: f32,
    ) -> Option<(std::ops::RangeInclusive<usize>, std::ops::RangeInclusive<usize>)> {
        let l = &self.lattice;
        let axis = |centre: f32, origin: f32, count: usize| {
            let lo = ((centre - radius - origin) / l.cell_m).ceil().max(0.0);
            let hi = ((centre + radius - origin) / l.cell_m).floor();
            (hi >= lo && hi >= 0.0 && lo < count as f32)
                .then(|| lo as usize..=(hi as usize).min(count - 1))
        };
        Some((axis(x, l.origin_x, l.width)?, axis(z, l.origin_z, l.height)?))
    }

    /// Sample dimensions `(width, height)`.
    pub(crate) fn grid_dimensions(&self) -> (usize, usize) {
        (self.lattice.width, self.lattice.height)
    }

    /// Sample spacing in metres.
    pub(crate) fn cell_m(&self) -> f32 {
        self.lattice.cell_m
    }

    /// World position of sample `(0, 0)`.
    pub(crate) fn origin(&self) -> (f32, f32) {
        (self.lattice.origin_x, self.lattice.origin_z)
    }

    /// The class of one sample; outside the grid, [`Biome::MesicForest`].
    #[inline]
    pub(crate) fn class_at_sample(&self, x: usize, z: usize) -> Biome {
        // Every stored byte passed `replace_from_dense`'s check.
        Biome::from_id(self.packed_at(x, z) & !ROCK_MASK).unwrap_or(Biome::MesicForest)
    }

    /// The class of the sample nearest a world point. O(1), no allocation.
    #[inline]
    pub(crate) fn class_at(&self, world_x: f32, world_z: f32) -> Biome {
        let (gx, gz) = self.lattice.grid_coords(world_x, world_z);
        self.class_at_sample(gx.round() as usize, gz.round() as usize)
    }

    /// The biome at a world point with the blend toward its runner-up: the bilinear weights of
    /// the four surrounding samples summed per class; ties go to the lower id. A boundary is a
    /// one-sample ramp. O(1): one sparse-chunk probe (four at a storage-chunk corner), no
    /// allocation.
    #[inline]
    pub(crate) fn biome_at(&self, world_x: f32, world_z: f32) -> BiomeSample {
        let (gx, gz) = self.lattice.grid_coords(world_x, world_z);
        let x0 = gx.floor() as usize;
        let z0 = gz.floor() as usize;
        let x1 = (x0 + 1).min(self.lattice.width.saturating_sub(1));
        let z1 = (z0 + 1).min(self.lattice.height.saturating_sub(1));
        let fx = gx - x0 as f32;
        let fz = gz - z0 as f32;
        let cells = self.classes.get_bilinear_cells(x0, x1, z0, z1);
        let weights = [
            (1.0 - fx) * (1.0 - fz),
            fx * (1.0 - fz),
            (1.0 - fx) * fz,
            fx * fz,
        ];
        blend_corners(cells.map(|id| id & !ROCK_MASK), weights)
    }

    /// Fills `out[iz * nx + ix]` with [`Self::biome_at`] at `(origin_x + ix * step_m,
    /// origin_z + iz * step_m)`. O(nx * nz), no allocation. Panics if `out.len() != nx * nz`.
    pub(crate) fn sample_grid(
        &self,
        origin_x: f32,
        origin_z: f32,
        step_m: f32,
        nx: usize,
        nz: usize,
        out: &mut [BiomeSample],
    ) {
        assert_eq!(out.len(), nx * nz, "biome sample_grid output length");
        for (iz, row) in out.chunks_exact_mut(nx.max(1)).enumerate().take(nz) {
            let z = origin_z + iz as f32 * step_m;
            for (ix, slot) in row.iter_mut().enumerate() {
                *slot = self.biome_at(origin_x + ix as f32 * step_m, z);
            }
        }
    }

    /// Side of the storage chunks the map is saved in, in samples.
    pub(crate) fn chunk_size(&self) -> usize {
        self.classes.chunk_size()
    }

    /// Class and rock instruction for a save, exposure bake or undo.
    pub(crate) fn packed_at(&self, x: usize, z: usize) -> u8 {
        self.classes.get(x, z)
    }

    /// Row-major class and rock bytes for persistence and derivation.
    pub(crate) fn packed_dense(&self) -> Vec<u8> {
        self.classes.clone_dense()
    }

    /// Row-major class ids without edit flags for visualisation and tools.
    pub(crate) fn clone_dense(&self) -> Vec<u8> {
        let mut classes = self.packed_dense();
        crate::thread_pools::install(|| {
            use rayon::prelude::*;
            classes.par_iter_mut().for_each(|id| *id &= !ROCK_MASK);
        });
        classes
    }

    /// Replaces every sample from row-major class ids; an id no class has is refused.
    pub(crate) fn replace_from_dense(&mut self, dense: &[u8]) -> Result<(), String> {
        if let Some(bad) = dense.iter().find(|&&id| !valid_sample(id)) {
            return Err(format!("unknown biome id {bad}"));
        }
        self.classes.replace_from_dense(dense)
    }
}

/// One stored chunk of a biome layer: a storage chunk's samples, row-major, one byte each.
pub(crate) struct BiomeChunkRow {
    /// Chunk column on the world's storage-chunk grid.
    pub chunk_x: usize,
    /// Chunk row on the world's storage-chunk grid.
    pub chunk_z: usize,
    /// Samples across X (fewer than the chunk side only at the world's east edge).
    pub width_samples: usize,
    /// Samples across Z (fewer than the chunk side only at the world's south edge).
    pub height_samples: usize,
    /// The samples' bytes, row-major.
    pub blob: Vec<u8>,
}

/// Splits a dense row-major layer into storage-chunk rows, leaving out every chunk wholly
/// `skip` (the layer's default). Rows come in chunk_z, chunk_x order. O(samples).
pub(crate) fn biome_chunk_rows(
    dense: &[u8],
    (width, height): (usize, usize),
    chunk: usize,
    skip: u8,
) -> Vec<BiomeChunkRow> {
    let chunk = chunk.max(1);
    let mut rows = Vec::new();
    for chunk_z in 0..height.div_ceil(chunk) {
        for chunk_x in 0..width.div_ceil(chunk) {
            let (origin_x, origin_z) = (chunk_x * chunk, chunk_z * chunk);
            let width_samples = (width - origin_x).min(chunk);
            let height_samples = (height - origin_z).min(chunk);
            let mut blob = Vec::with_capacity(width_samples * height_samples);
            for local_z in 0..height_samples {
                let start = (origin_z + local_z) * width + origin_x;
                blob.extend_from_slice(&dense[start..start + width_samples]);
            }
            if blob.iter().any(|&value| value != skip) {
                rows.push(BiomeChunkRow {
                    chunk_x,
                    chunk_z,
                    width_samples,
                    height_samples,
                    blob,
                });
            }
        }
    }
    rows
}

/// Writes one stored chunk row into a dense row-major layer, refusing a row that does not fit
/// the chunk grid or the world.
pub(crate) fn apply_biome_chunk_row(
    dense: &mut [u8],
    (width, height): (usize, usize),
    chunk: usize,
    row: &BiomeChunkRow,
) -> Result<(), String> {
    let (w, h) = (row.width_samples, row.height_samples);
    if w == 0 || h == 0 || w > chunk || h > chunk {
        return Err(format!(
            "biome chunk has a {w} x {h} payload; the chunk side is {chunk}"
        ));
    }
    if row.blob.len() != w * h {
        return Err(format!(
            "biome chunk payload holds {} bytes, expected {}",
            row.blob.len(),
            w * h
        ));
    }
    let origin_x = row.chunk_x.checked_mul(chunk);
    let origin_z = row.chunk_z.checked_mul(chunk);
    let (Some(origin_x), Some(origin_z)) = (origin_x, origin_z) else {
        return Err("biome chunk index overflow".to_string());
    };
    if origin_x + w > width || origin_z + h > height {
        return Err("biome chunk falls outside the world".to_string());
    }
    for local_z in 0..h {
        let start = (origin_z + local_z) * width + origin_x;
        dense[start..start + w].copy_from_slice(&row.blob[local_z * w..(local_z + 1) * w]);
    }
    Ok(())
}

// Sums the four corner weights per class and picks the two largest. Four corners hold at most
// four classes, so the tally is a fixed array.
#[inline]
fn blend_corners(cells: [u8; 4], weights: [f32; 4]) -> BiomeSample {
    let mut ids = [u8::MAX; 4];
    let mut sums = [0.0_f32; 4];
    let mut used = 0;
    for (id, weight) in cells.into_iter().zip(weights) {
        match ids[..used].iter().position(|&seen| seen == id) {
            Some(slot) => sums[slot] += weight,
            None => {
                ids[used] = id;
                sums[used] = weight;
                used += 1;
            }
        }
    }
    // Larger weight first, then lower id: a strict order, so the result does not depend on
    // corner order.
    let better = |a: usize, b: usize| sums[a] > sums[b] || (sums[a] == sums[b] && ids[a] < ids[b]);
    let mut first = 0;
    for slot in 1..used {
        if better(slot, first) {
            first = slot;
        }
    }
    let mut second = None;
    for slot in 0..used {
        if slot != first && second.is_none_or(|current| better(slot, current)) {
            second = Some(slot);
        }
    }
    let primary = Biome::from_id(ids[first]).unwrap_or(Biome::MesicForest);
    match second {
        Some(second) if sums[second] > 0.0 => BiomeSample {
            primary,
            secondary: Biome::from_id(ids[second]).unwrap_or(Biome::MesicForest),
            blend: sums[second] / (sums[first] + sums[second]),
        },
        _ => BiomeSample::pure(primary),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(size_m: f32, cell_m: f32) -> WorldConfig {
        WorldConfig::new(size_m, size_m, 40.0, 10.0).with_terrain_resolution(cell_m)
    }

    fn map_with(config: &WorldConfig, cells: &[((usize, usize), Biome)]) -> BiomeMap {
        let mut map = BiomeMap::from_world_config(config);
        let (w, h) = map.grid_dimensions();
        let mut dense = vec![Biome::MesicForest as u8; w * h];
        for &((x, z), biome) in cells {
            dense[z * w + x] = biome as u8;
        }
        map.replace_from_dense(&dense).unwrap();
        map
    }

    #[test]
    fn biome_ids_round_trip_and_unknown_ids_are_refused() {
        for (id, biome) in Biome::ALL.iter().enumerate() {
            assert_eq!(*biome as usize, id);
            assert_eq!(Biome::from_id(id as u8), Some(*biome));
        }
        assert_eq!(Biome::from_id(BIOME_COUNT as u8), None);
        let config = world(128.0, 8.0);
        let mut map = BiomeMap::from_world_config(&config);
        let (w, h) = map.grid_dimensions();
        let mut dense = vec![0u8; w * h];
        dense[5] = BIOME_COUNT as u8;
        assert!(map.replace_from_dense(&dense).is_err());
        let mut authored = AuthoredBiomes::from_world_config(&config);
        dense[5] = BIOME_UNKNOWN;
        authored.replace_from_dense(&dense).unwrap();
        assert_eq!(authored.get(5, 0), None);
        assert_eq!(authored.get(4, 0), Some(Biome::MesicForest));
    }

    #[test]
    fn biome_at_is_pure_on_samples_and_blends_between_them() {
        let config = world(128.0, 8.0);
        let map = map_with(&config, &[((8, 8), Biome::OpenMire)]);
        let (ox, oz) = map.origin();
        let at = |gx: f32, gz: f32| map.biome_at(ox + gx * 8.0, oz + gz * 8.0);
        assert_eq!(at(8.0, 8.0), BiomeSample::pure(Biome::OpenMire));
        assert_eq!(at(2.0, 2.0), BiomeSample::pure(Biome::MesicForest));
        // A quarter of the way to the next sample: 0.75 mire, 0.25 forest.
        let quarter = at(8.25, 8.0);
        assert_eq!(quarter.primary, Biome::OpenMire);
        assert_eq!(quarter.secondary, Biome::MesicForest);
        assert!((quarter.blend - 0.25).abs() < 1e-6);
        // Half way the weights tie and the lower id wins.
        let half = at(8.5, 8.0);
        assert_eq!(half.primary, Biome::MesicForest);
        assert_eq!(half.secondary, Biome::OpenMire);
        assert!((half.blend - 0.5).abs() < 1e-6);
        assert_eq!(
            map.class_at(ox + 8.4 * 8.0, oz + 7.6 * 8.0),
            Biome::OpenMire
        );
        // Outside the world the edge answers.
        assert_eq!(
            map.biome_at(-1.0e6, 1.0e6),
            BiomeSample::pure(Biome::MesicForest)
        );
        assert_eq!(map.biome_at(f32::NAN, 0.0).primary, Biome::MesicForest);
    }

    #[test]
    fn biome_sample_grid_matches_point_queries() {
        let config = world(256.0, 8.0);
        let map = map_with(
            &config,
            &[
                ((3, 4), Biome::RockyForest),
                ((4, 4), Biome::Esker),
                ((10, 12), Biome::Water),
            ],
        );
        let (nx, nz) = (23, 17);
        let mut out = vec![BiomeSample::pure(Biome::Water); nx * nz];
        map.sample_grid(-120.0, -110.0, 3.0, nx, nz, &mut out);
        for iz in 0..nz {
            for ix in 0..nx {
                assert_eq!(
                    out[iz * nx + ix],
                    map.biome_at(-120.0 + ix as f32 * 3.0, -110.0 + iz as f32 * 3.0)
                );
            }
        }
    }
}

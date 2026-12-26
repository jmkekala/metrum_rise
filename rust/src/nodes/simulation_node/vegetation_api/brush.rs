// SPDX-License-Identifier: GPL-3.0-or-later

//! Named brush presets: what one stroke plants, how densely, and at what size.

use crate::simulation::vegetation::edits::{
    AuthoredPlant, FIXED_LOOK, GARDEN_FIRST_VARIANT, VARIANT_COUNTS, VARIANT_FROM_SEED, garden_member,
};
use crate::simulation::vegetation::unit;

/// Instance scale band the generator places every plant in.
///
/// A preset that keeps this band returns each plant's scale untouched, so a stroke that does
/// not dwarf its trees produces the same floats it produced before presets existed.
pub(super) const DEFAULT_SCALE: (f32, f32) = (0.75, 1.35);

// The hedge modules in a preset's thumbnail sample, and the stream salt its picks use.
const SAMPLE_HEDGE_MODULES: usize = 4;
const SAMPLE_SALT: u32 = 0x5A3;

// Two of every three conifer variants are pine and two of every three broadleaf variants are
// birch; the remaining third are spruce and aspen. The rule lives in tree_species.gd, which
// owns the meshes, and these sets mirror it for the twelve variants each of those species
// models. The bridge test vegetation_edit_test.gd paints each named tree and checks the
// variants that come back still satisfy that rule, so the two cannot drift apart silently.
const PINE_OR_BIRCH: &[u8] = &[0, 1, 3, 4, 6, 7, 9, 10];
const SPRUCE_OR_ASPEN: &[u8] = &[2, 5, 8, 11];

// The grey alder's models, `edits::ALDER_FIRST_VARIANT` on.
const GREY_ALDER: &[u8] = &[12, 13, 14];
// The rowan's, `edits::ROWAN_FIRST_VARIANT` on.
const ROWAN: &[u8] = &[15, 16, 17];
// The standing dead tree's, `edits::SNAG_FIRST_VARIANT` on.
const DEAD_TREE: &[u8] = &[18, 19, 20];
// Stumps and fallen trunks, `edits::STUMP_FIRST_VARIANT` and `TRUNK_FIRST_VARIANT` on.
const STUMP: &[u8] = &[6, 7, 8];
const FALLEN_TRUNK: &[u8] = &[9, 10, 11];
// The wild juniper and the spruce sapling (`vegetation_product::SCATTER_VARIANTS`).
const SCATTERED: &[u8] = &[4, 5];
// Landscape plants are the bush variants past those; tree_species.gd lists them in
// LANDSCAPE_FORMS in this order. They are only ever planted by name.
const LILAC: &[u8] = &[6];
const SPIREA: &[u8] = &[7];
const ROSE: &[u8] = &[8];
const COTONEASTER: &[u8] = &[9];
const MUGO: &[u8] = &[10];
const JUNIPER: &[u8] = &[11];
const HEDGE: &[u8] = &[12];
const PEONY: &[u8] = &[15];
const LUPINE: &[u8] = &[16];
const PHLOX: &[u8] = &[17];
const HYDRANGEA: &[u8] = &[18];
const RHODODENDRON: &[u8] = &[19];
const SUMMER_FLOWERS: &[u8] = &[20];
/// First bush variant that is a landscape plant rather than generated ground cover.
pub(crate) const LANDSCAPE_FIRST_VARIANT: u8 = 6;
/// Preset of the clipped hedge.
pub(crate) const HEDGE_PRESET: i64 = 17;
/// First bush variant that is a clipped hedge module, planted along a line.
pub(crate) const HEDGE_FIRST_VARIANT: u8 = 12;
/// Variants that plant the hedge, from [`HEDGE_FIRST_VARIANT`] on: new modules pin the first, and
/// saves from before the hedges became one pin a low, a medium or a tall one.
const HEDGE_VARIANTS: u8 = 3;

/// Whether a biased bush variant pin names a hedge module. Flowers follow the hedge in the
/// variant table, so a pin past it is not a hedge.
pub(crate) fn is_hedge(species: u8, variant: u8) -> bool {
    // Stored variants are one past the model's, which keeps zero for "from the seed".
    let first = HEDGE_FIRST_VARIANT + 1;
    species == 2 && (first..first + HEDGE_VARIANTS).contains(&(variant & !FIXED_LOOK))
}
// A yard shrub is planted near its authored size; the generator's band would span a lilac
// from 2.6 m to 4.7 m tall before the renderer's own spread.
const SHRUB_SCALE: (f32, f32) = (0.85, 1.10);
// Garden members (`VEG-41`, round V41c) by their slot from GARDEN_FIRST_VARIANT: the red currants,
// mature and young, in slots 0 and 1, the apple trees, old, leaning and young, in slots 2 to 4;
// each planted at 0.90 to 1.10 of its authored size, as the garden planting plants it.
const RED_CURRANT: &[u8] = &[GARDEN_FIRST_VARIANT];
const YOUNG_RED_CURRANT: &[u8] = &[GARDEN_FIRST_VARIANT + 1];
const OLD_APPLE_TREE: &[u8] = &[GARDEN_FIRST_VARIANT + 2];
const LEANING_APPLE_TREE: &[u8] = &[GARDEN_FIRST_VARIANT + 3];
const YOUNG_APPLE_TREE: &[u8] = &[GARDEN_FIRST_VARIANT + 4];
const GARDEN_SCALE: (f32, f32) = (0.90, 1.10);

/// One weighted choice inside a preset's mix.
struct MixEntry {
    // Relative to the sum over the preset's entries, so the weights need no common total.
    weight: u16,
    species: u8,
    // Meshes this entry may plant. An empty set leaves the renderer its seeded choice, which
    // is what every stroke did before a brush could name one tree.
    variants: &'static [u8],
}

/// What one brush stroke plants, and its candidate acceptance.
pub(super) struct BrushPreset {
    /// Fraction of otherwise clear dart proposals that keep a plant.
    accept: f32,
    /// Instance scale band this preset places its plants in.
    scale: (f32, f32),
    mix: &'static [MixEntry],
}

// Ordinals are the brush's wire contract with GDScript and nothing else: no save stores one,
// so the dropdown is free to list them in whatever order reads best. The first four are the
// species the brush offered before presets existed and keep their old numbers.
pub(super) const PRESETS: &[BrushPreset] = &[
    // 0 Conifer, 1 Broadleaf, 3 Rock: one species, and the mesh inside it still left to the
    // appearance seed. 2 is the juniper and sapling the forest scatters, which the brush does not
    // offer. Nor does it offer the first two, because a conifer whose mesh the seed picks is
    // only an unnamed two-to-one mix of pine and spruce and the mixes below write their ratios
    // down. They stay here because they are what the generator plants and therefore what a
    // repaint of a cleared cell has to match to collapse back to no edit.
    BrushPreset {
        accept: 0.36,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 0,
            variants: &[],
        }],
    },
    BrushPreset {
        accept: 0.36,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 1,
            variants: &[],
        }],
    },
    BrushPreset {
        accept: 0.18,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: SCATTERED,
        }],
    },
    BrushPreset {
        accept: 0.18,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 3,
            variants: &[],
        }],
    },
    // 4 Pine, 5 Spruce, 6 Birch, 7 Aspen: one named tree, pinned over the seed's choice.
    BrushPreset {
        accept: 0.36,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 0,
            variants: PINE_OR_BIRCH,
        }],
    },
    BrushPreset {
        accept: 0.36,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 0,
            variants: SPRUCE_OR_ASPEN,
        }],
    },
    BrushPreset {
        accept: 0.36,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 1,
            variants: PINE_OR_BIRCH,
        }],
    },
    BrushPreset {
        accept: 0.36,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 1,
            variants: SPRUCE_OR_ASPEN,
        }],
    },
    // 8, 9 and 10 are the three mixes, which the menu calls Mixed forest, Scattered trees and
    // Young forest.
    //
    // 8 is a managed stand. The weights are Finnish growing stock: pine leads, spruce follows,
    // birch is most of the rest and aspen is an accent. Its calibrated acceptance targets
    // about 530 stems/ha, which is inside the real 400-700 of a managed stand.
    BrushPreset {
        accept: 0.25,
        scale: DEFAULT_SCALE,
        mix: &[
            MixEntry {
                weight: 50,
                species: 0,
                variants: PINE_OR_BIRCH,
            },
            MixEntry {
                weight: 30,
                species: 0,
                variants: SPRUCE_OR_ASPEN,
            },
            MixEntry {
                weight: 15,
                species: 1,
                variants: PINE_OR_BIRCH,
            },
            MixEntry {
                weight: 5,
                species: 1,
                variants: SPRUCE_OR_ASPEN,
            },
        ],
    },
    // 9 is scattered broadleaf-led trees, about 62 stems/ha, which reads as standing apart
    // rather than as a stand, at a larger scale band because a tree with room around it is
    // larger than one that grew up under a canopy.
    BrushPreset {
        accept: 0.0125,
        scale: (0.95, 1.45),
        mix: &[
            MixEntry {
                weight: 45,
                species: 1,
                variants: PINE_OR_BIRCH,
            },
            MixEntry {
                weight: 25,
                species: 1,
                variants: SPRUCE_OR_ASPEN,
            },
            MixEntry {
                weight: 20,
                species: 0,
                variants: PINE_OR_BIRCH,
            },
            MixEntry {
                weight: 10,
                species: 0,
                variants: SPRUCE_OR_ASPEN,
            },
        ],
    },
    // 10 is small trees at moderate spacing: a narrow birch-and-pine set at about 220
    // stems/ha and a lowered scale band. It is the density dial and the size dial moving
    // together, and it does not yet read as any particular real place.
    BrushPreset {
        accept: 0.06,
        scale: (0.45, 0.75),
        mix: &[
            MixEntry {
                weight: 65,
                species: 1,
                variants: PINE_OR_BIRCH,
            },
            MixEntry {
                weight: 35,
                species: 0,
                variants: PINE_OR_BIRCH,
            },
        ],
    },
    // 11 to 16 are yard shrubs: one named plant each, at about one plant per 6 to 12 m².
    BrushPreset {
        accept: 0.03,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: LILAC,
        }],
    },
    BrushPreset {
        accept: 0.06,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: SPIREA,
        }],
    },
    BrushPreset {
        accept: 0.06,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: ROSE,
        }],
    },
    BrushPreset {
        accept: 0.05,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: COTONEASTER,
        }],
    },
    BrushPreset {
        accept: 0.04,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: MUGO,
        }],
    },
    BrushPreset {
        accept: 0.06,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: JUNIPER,
        }],
    },
    // 17 is the hedge, whose modules plant_vegetation_line lays end to end at full size. 18 and 19
    // were a medium and a tall hedge; they plant the same one, which keeps the numbers after them.
    BrushPreset {
        accept: 0.0,
        scale: (1.0, 1.0),
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: HEDGE,
        }],
    },
    BrushPreset {
        accept: 0.0,
        scale: (1.0, 1.0),
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: HEDGE,
        }],
    },
    BrushPreset {
        accept: 0.0,
        scale: (1.0, 1.0),
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: HEDGE,
        }],
    },
    // 20 to 25 are yard flowers: peony, lupine, phlox, hydrangea, rhododendron and a clump of
    // summer bedding plants, a little denser than the shrubs because each is a smaller clump.
    BrushPreset {
        accept: 0.08,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: PEONY,
        }],
    },
    BrushPreset {
        accept: 0.10,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: LUPINE,
        }],
    },
    BrushPreset {
        accept: 0.10,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: PHLOX,
        }],
    },
    BrushPreset {
        accept: 0.05,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: HYDRANGEA,
        }],
    },
    BrushPreset {
        accept: 0.04,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: RHODODENDRON,
        }],
    },
    BrushPreset {
        accept: 0.15,
        scale: SHRUB_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: SUMMER_FLOWERS,
        }],
    },
    // 26 Red currant, 27 Old apple tree, 28 Young red currant, 29 Leaning apple tree, 30 Young
    // apple tree: the garden members (round V41c), each its own preset after the existing ones in
    // the order they were imported, so no preset's ordinal moves.
    BrushPreset {
        accept: 0.15,
        scale: GARDEN_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: RED_CURRANT,
        }],
    },
    BrushPreset {
        accept: 0.36,
        scale: GARDEN_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: OLD_APPLE_TREE,
        }],
    },
    BrushPreset {
        accept: 0.15,
        scale: GARDEN_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: YOUNG_RED_CURRANT,
        }],
    },
    BrushPreset {
        accept: 0.36,
        scale: GARDEN_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: LEANING_APPLE_TREE,
        }],
    },
    BrushPreset {
        accept: 0.36,
        scale: GARDEN_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 2,
            variants: YOUNG_APPLE_TREE,
        }],
    },
    // 31 Grey alder, a named tree like 4 to 7.
    BrushPreset {
        accept: 0.36,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 1,
            variants: GREY_ALDER,
        }],
    },
    // 32 Rowan.
    BrushPreset {
        accept: 0.36,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 1,
            variants: ROWAN,
        }],
    },
    // 33 Dead tree.
    BrushPreset {
        accept: 0.36,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 1,
            variants: DEAD_TREE,
        }],
    },
    // 34 Stump.
    BrushPreset {
        accept: 0.36,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 3,
            variants: STUMP,
        }],
    },
    // 35 Fallen trunk, one size a model.
    BrushPreset {
        accept: 0.36,
        scale: DEFAULT_SCALE,
        mix: &[MixEntry {
            weight: 1,
            species: 3,
            variants: FALLEN_TRUNK,
        }],
    },
];

/// Borrows one preset, or `None` when the ordinal names none.
pub(super) fn preset(index: i64) -> Option<&'static BrushPreset> {
    usize::try_from(index).ok().and_then(|i| PRESETS.get(i))
}

impl BrushPreset {
    /// Ranks one proposal after clump and brush-edge thinning; the preset keeps it below 1.
    ///
    /// The rank is a pure function of the cell and the stream's salt. Proposals are planted in
    /// rising rank, so a stamp that stops at its limit plants a prefix of the full stand and the
    /// next stamp continues it, however the stamps are split.
    pub(super) fn rank(&self, x: i32, z: i32, salt: u32, influence: f32) -> f32 {
        unit(x, z, salt.wrapping_add(7)) / (self.accept * influence)
    }

    /// Occupancy and proposal budget shared by every species in this preset.
    pub(super) fn class(&self) -> PlantClass {
        let entry = &self.mix[0];
        PlantClass::of(entry.species, entry.variants.first().map_or(0, |v| v + 1))
    }

    /// Whether this preset plants hedge modules, which only a line may lay.
    pub(super) fn is_hedge(&self) -> bool {
        self.mix[0]
            .variants
            .first()
            .is_some_and(|&v| is_hedge(self.mix[0].species, v + 1))
    }

    /// Picks the species and the biased variant pin for one proposal.
    pub(super) fn plant(&self, x: i32, z: i32, salt: u32) -> (u8, u8) {
        // Eight of the eleven presets offer one choice, and a weighted pick over one entry can
        // only return that entry. Skipping it drops a hash from every proposal of every
        // named-tree stroke; the pick it replaces would land in the same place.
        if let [only] = self.mix {
            return self.pick_variant(only, x, z, salt);
        }
        let total: u32 = self.mix.iter().map(|entry| u32::from(entry.weight)).sum();
        let mut pick = (unit(x, z, salt.wrapping_add(8)) * total as f32) as u32;
        // The mix is a handful of entries, so a scan is cheaper than any index over it. The
        // last entry also absorbs a pick that a rounded multiply pushed to the total.
        let entry = self
            .mix
            .iter()
            .find(|entry| {
                let weight = u32::from(entry.weight);
                if pick < weight {
                    return true;
                }
                pick -= weight;
                false
            })
            .unwrap_or(&self.mix[self.mix.len() - 1]);
        self.pick_variant(entry, x, z, salt)
    }

    // One mix entry's species and the biased mesh pin it plants at one proposal.
    fn pick_variant(&self, entry: &MixEntry, x: i32, z: i32, salt: u32) -> (u8, u8) {
        if entry.variants.is_empty() {
            return (entry.species, VARIANT_FROM_SEED);
        }
        // Indexed rather than filtered: a filter would allocate once per proposal, and
        // this runs for every point of every stamp. The clamp absorbs a rounded multiply that
        // reached the length.
        let last = entry.variants.len() - 1;
        let index = (unit(x, z, salt.wrapping_add(9)) * entry.variants.len() as f32) as usize;
        let variant = entry.variants[index.min(last)];
        // A species that models fewer variants than the set names cannot pin one of them, so
        // it falls back to the seed rather than to a mesh that does not exist.
        if variant >= VARIANT_COUNTS[entry.species as usize] {
            return (entry.species, VARIANT_FROM_SEED);
        }
        (entry.species, variant + 1)
    }

    /// A fixed handful of plants that shows what this preset plants, for its menu thumbnail:
    /// a hedge as `SAMPLE_HEDGE_MODULES` modules in a row along +X, a one-entry preset as one
    /// plant, and a mix as a stand of seven (one in the middle, six around it at 1.3 spacings)
    /// whose species and meshes come from [`Self::plant`]. Positions are metres around the
    /// origin, at the middle of the preset's size band. Pure and O(1).
    pub(super) fn sample(&self) -> Vec<AuthoredPlant> {
        let at = |i: usize, x: f32, z: f32, yaw: f32| {
            let (species, variant) = self.plant(i as i32 * 7, 3, SAMPLE_SALT);
            AuthoredPlant {
                x,
                z,
                yaw,
                scale: self.size((DEFAULT_SCALE.0 + DEFAULT_SCALE.1) * 0.5),
                species,
                variant,
            }
        };
        if self.is_hedge() {
            // Modules sit one metre apart facing along the row, as `plan_row` lays them.
            let half = (SAMPLE_HEDGE_MODULES - 1) as f32 * 0.5;
            return (0..SAMPLE_HEDGE_MODULES)
                .map(|i| AuthoredPlant {
                    scale: 1.0,
                    ..at(0, i as f32 - half, 0.0, 0.0)
                })
                .collect();
        }
        if self.mix.len() == 1 {
            return vec![at(0, 0.0, 0.0, 0.6)];
        }
        let ring = self.class().spacing() * 1.3;
        (0..7)
            .map(|i| {
                let angle = i as f32 * std::f32::consts::TAU / 6.0;
                let r = if i == 0 { 0.0 } else { ring };
                at(i, r * angle.cos(), r * angle.sin(), i as f32 * 2.4)
            })
            .collect()
    }

    /// Maps a generator scale into this preset's band, returning it unchanged at the default.
    pub(super) fn size(&self, scale: f32) -> f32 {
        if self.scale == DEFAULT_SCALE {
            return scale;
        }
        let t = (scale - DEFAULT_SCALE.0) / (DEFAULT_SCALE.1 - DEFAULT_SCALE.0);
        self.scale.0 + t * (self.scale.1 - self.scale.0)
    }
}

/// Independent exclusion groups; generator layers remain save and rendering identities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlantClass {
    /// Conifer and broadleaf stems; crowns may overlap.
    Tree,
    /// Bush catalogue, including low plants and saplings.
    Ground,
    /// Named yard shrubs and hedge modules: planted by hand beside roads and houses.
    Landscape,
    /// Decorative rocks.
    Rock,
    /// Garden plants (`VEG-41`): a yard's currant bushes and apple trees, each with the room its
    /// model's stems and crown give it ([`plant_spacing`], `placement::authored_site`). Last: a
    /// class's ordinal salts the generator's proposals (`placement.rs`), so none may move.
    Garden,
}

impl PlantClass {
    /// Derives occupancy from a species and its biased variant pin, without changing stored
    /// species or owner cells.
    pub(super) fn of(species: u8, variant: u8) -> Self {
        match species {
            0 | 1 => Self::Tree,
            2 if garden_member(species, variant).is_some() => Self::Garden,
            2 if variant & !FIXED_LOOK > LANDSCAPE_FIRST_VARIANT => Self::Landscape,
            2 => Self::Ground,
            _ => Self::Rock,
        }
    }

    /// Minimum center distance in metres for new plants of this class (a garden plant's own is
    /// [`plant_spacing`]'s; this is the least of them, for a stamp's proposal budget).
    pub(super) fn spacing(self) -> f32 {
        match self {
            Self::Tree => 2.5,
            Self::Ground => 0.8,
            Self::Landscape | Self::Garden => 0.5,
            Self::Rock => 3.0,
        }
    }

    /// Most plants one stamp of `radius` adds: one per 160 spacing squared, which is 10 stems/ha
    /// for trees, and at least one. Holding or repeating a stamp thickens a stand by that step
    /// until the preset's own density is reached.
    pub(super) fn stamp_limit(self, radius: f32) -> usize {
        let area = std::f32::consts::PI * radius * radius;
        (area / (160.0 * self.spacing() * self.spacing()))
            .ceil()
            .max(1.0) as usize
    }

    /// Radius limit bounds two proposals per cell to at most 169,362 darts.
    pub(super) fn max_radius(self) -> f32 {
        match self {
            Self::Ground | Self::Landscape | Self::Garden => 64.0,
            _ => 256.0,
        }
    }

    /// Footprint appropriate to the species, independent of its saved owner layer.
    pub(super) fn clearance_layer(self) -> crate::simulation::vegetation::edits::VegetationLayer {
        use crate::simulation::vegetation::edits::VegetationLayer;
        match self {
            Self::Tree => VegetationLayer::Canopy,
            _ => VegetationLayer::Understory,
        }
    }
}

/// Minimum center distance in metres between a new plant and the plants of its class: a garden
/// member's half crown width (its sidecar's `crown`), else the class's.
pub(super) fn plant_spacing(species: u8, variant: u8) -> f32 {
    garden_member(species, variant).map_or_else(
        || PlantClass::of(species, variant).spacing(),
        |member| member.spacing_m,
    )
}

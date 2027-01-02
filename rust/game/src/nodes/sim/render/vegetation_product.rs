// SPDX-License-Identifier: GPL-3.0-or-later

//! The vegetation patch product (`RENDER-32-C`, round V1a; `docs/terrain.md` "Streaming core"):
//! every instance buffer a vegetation patch draws, built in Rust from the patch's placements, its
//! stand cover and its hedge runs. Unmarked canopy height is calibrated before the draw levels
//! share the resulting transform.
//!
//! A batch is one `MultiMesh` of the patch: the near level of one species variant (transform,
//! tint and, for canopy trees, saplings and junipers, the stand closure), the distant impostors of
//! one canopy species (transform, then the variant layer with the stand closure and the tint), its
//! shadow caster (the same buffer), the distant hedge runs, or a garden tree member's far tier
//! (its near batch's buffer, `VEG-41` round V41b). Each batch carries its bounds and
//! its visibility range: the shared bounds every level of one canopy species measures its range
//! from, which `_share_patch_bounds` used to compute from the nodes.
//!
//! The appearance seed is Godot's `hash()` of the placement's world position, or a hash of the
//! stored yaw bits for fixed-look point plants. The jitters hash the seed again. [`godot_math`]
//! reproduces both hashes independently of the engine version. Every operation keeps GDScript's types:
//! `float` arithmetic in double precision, `Vector3`, `Basis`, `Color` and `AABB` lanes in single.
//!
//! Cost: O(P + R + B) for P placements, R hedge runs and B batches (at most one near batch a
//! variant, two impostor batches with their casters, the hedge runs and a far tier per garden
//! tree member, round V41b), with one bounded hash and
//! trigonometry per placement, a sort of the H hedge modules by position and a look at the few
//! modules beside each one's ends, and no allocation once the scratch has grown to the largest patch.

pub(crate) mod godot_math;
#[cfg(test)]
mod tests;

use crate::simulation::vegetation::edits::{AuthoredPlant, CanopyKind, FIXED_LOOK, canopy_model};
use crate::simulation::vegetation::edits::{SEED_VARIANT_COUNTS, VARIANT_COUNTS as PIN_COUNTS};
use crate::simulation::vegetation::edits::{STUMP_FIRST_VARIANT, TRUNK_FIRST_VARIANT, is_fallen_trunk};
use godot_math::{Aabb, Basis, add3, basis_axis_angle, basis_columns, basis_mul, hash_int};
use godot_math::{column_length_squared, hash_vector2, length3, lerp_f64, max_f64, max3, min3};
use godot_math::{smoothstep_f64, sub3};
use std::cell::RefCell;
use std::f64::consts::TAU;
use std::ops::Range;

const BUSH: usize = 2;
const ROCK: usize = 3;
const SPECIES_COUNT: usize = 4;
// Canopy species: a near level and a distant impostor.
const CANOPY_SPECIES: usize = 2;
/// Mesh variants per species (`TreeSpecies.VARIANT_COUNTS`), every one of them pinnable.
pub(crate) const VARIANT_COUNTS: [usize; SPECIES_COUNT] = [12, 21, 26, 12];
/// The clipped hedge's variants (`TreeSpecies.HEDGE_FIRST_VARIANT`, `HEDGE_MODELS`): the three
/// models of the one hedge. Every pin in the range plants it (they were a low, a medium and a tall
/// hedge once, and saves still name all three); a module's position picks its model.
pub(crate) const HEDGE_VARIANTS: Range<usize> = 12..15;
/// One past the last garden plant's variant, where the bush variants end.
pub(crate) const GARDEN_END_VARIANT: usize = VARIANT_COUNTS[BUSH];
// Half a hedge module's length, metres.
const HEDGE_HALF_MODULE_M: f32 = 0.5;
// How near a module's end another hedge stands for the end to run on into it: past the end of a
// module along the same line, and within the body of one that crosses it. An end nearer than
// this to nothing is a free end, which the hedge shader rounds off.
const HEDGE_NEXT_M: f32 = 0.35;
const HEDGE_BODY_M: f32 = 0.2;
// How far past the end a module along the same line must reach to take over there.
const HEDGE_PAST_M: f32 = 0.05;
// How deep a distant run stands in the lawn, metres.
const HEDGE_RUN_SINK_M: f32 = 0.05;
// |cos| of the angle under which two modules continue each other (`HEDGE_COLLINEAR_COS`).
const HEDGE_COLLINEAR_COS: f32 = 0.97;
const SPECIES_BITS: i64 = 2;
const SPECIES_MASK: i64 = 3;
// A storm leans an impostor's top downwind by up to 1.52 m (vegetation_wind.gdshaderinc).
const WIND_LEAN_MARGIN_M: f64 = 1.6;
// Half the diagonal of a square per metre of its side; also a rotated impostor quad's reach.
const PATCH_HALF_DIAGONAL: f64 = std::f64::consts::FRAC_1_SQRT_2;
// Coverage over 40 m at which a stand is still open and at which it is closed
// (terrain.gdshader's CANOPY_FLOOR_OPEN_COVER and CANOPY_FLOOR_CLOSED_COVER).
const STAND_OPEN_COVER: f64 = 0.35;
const STAND_CLOSED_COVER: f64 = 0.7;
// How far inside its range one understory variant may stop, as a share of the range.
const UNDERSTORY_STAGGER_MIN: f64 = 0.75;
// Where a stump and a fallen trunk stop being drawn: about two pixels tall at 1080p.
const STUMP_RANGE_M: f64 = 170.0;
const TRUNK_RANGE_M: f64 = 300.0;
/// Floats per placement record: x, height, z, yaw, scale (a hedge's rise), species and variant byte.
pub(crate) const PLACEMENT_STRIDE: usize = 6;
/// Floats per hedge run: centre x, height, centre z, yaw, length and rise.
pub(crate) const RUN_STRIDE: usize = 6;
/// Level codes of a batch: near, distant impostor and distant hedge run.
pub(crate) const LOD_NEAR: u8 = 0;
/// Level code of a canopy species' impostors and its shadow caster.
pub(crate) const LOD_IMPOSTOR: u8 = 2;
/// Level code of the distant hedge runs.
pub(crate) const LOD_HEDGE_RUN: u8 = 3;
/// The bush variants scattered through forests: the juniper and the spruce sapling
/// ([`scattered_bush_pin`]).
pub(crate) const SCATTER_VARIANTS: Range<usize> = 4..6;

/// Level code of a garden tree member's far tier (`VEG-41` round V41b): the plants of one member
/// drawn with its last tier past the fine tier's range, to the member's 2 px distance, from the
/// same records as its near batch (the same buffer).
pub(crate) const LOD_GARDEN_FAR: u8 = 4;
// Floats per instance: transform rows; then the colour; then the custom lane.
const TRANSFORM_FLOATS: usize = 12;

/// The draw distances a product's ranges are measured with, which the renderer's probe
/// overrides can change, in GDScript's double precision.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ProductSettings {
    /// Share of the scatter kept (`density_fraction`).
    pub(crate) density: f64,
    /// Where every canopy tree has handed over to its impostor (`canopy_near_m`).
    pub(crate) near_m: f64,
    /// Where the canopy handover begins (`canopy_crossfade_begin_m`).
    pub(crate) crossfade_begin_m: f64,
    /// The canopy far range (`canopy_far_m`).
    pub(crate) far_m: f64,
    /// Ground cover range (`GraphicsLevels.bush_range_m`).
    pub(crate) bush_range_m: f64,
    /// Rock range (the bushes').
    pub(crate) rock_range_m: f64,
}

impl ProductSettings {
    /// The bridge's packing: density, near, crossfade begin, far, bush range, rock range.
    pub(crate) fn from_lanes(lanes: &[f64]) -> Option<Self> {
        let [
            density,
            near_m,
            crossfade_begin_m,
            far_m,
            bush_range_m,
            rock_range_m,
        ] = *lanes.first_chunk::<6>()?;
        Some(Self {
            density,
            near_m,
            crossfade_begin_m,
            far_m,
            bush_range_m,
            rock_range_m,
        })
    }
}

/// What the product needs from the renderer's mesh catalogue: per canopy species, how far its
/// impostor's baked forms reach from their quad's origin (`bounds_centre` and `bounds_size` of
/// the impostor material) and the bounds of each near variant's full mesh, which the engine
/// transforms by every instance to bound a near `MultiMesh`.
#[derive(Clone, Debug)]
pub(crate) struct ProductCatalogue {
    impostor_reach: [f64; CANOPY_SPECIES],
    near_bounds: [Vec<Aabb>; CANOPY_SPECIES],
    // The garden plants (`VEG-41`): the first bush variant that is one (`usize::MAX`: none), and
    // each one's range end, metres (`TreeSpecies.garden_range_m`).
    garden_first: usize,
    garden_range_m: Vec<f32>,
    // Each one's far tier and bounds (round V41b), when the catalogue carries them.
    garden_far: Vec<GardenFar>,
}

// A garden member's far tier and the bounds its batches measure their ranges from
// (`TreeSpecies.garden_far_m`, round V41b).
#[derive(Clone, Copy, Debug)]
struct GardenFar {
    // Where the far tier takes over from the near batch's last tier (the end of that tier's
    // dissolve begins there) and the member's 2 px distance, where it is last drawn; 0: no far
    // tier (a shrub, a reserved slot).
    begin_m: f32,
    end_m: f32,
    // The member's merged mesh bounds, which hold every tier's: through the plants they bound
    // every level of the member, and give the one centre all its batches' ranges measure from.
    bounds: Aabb,
}

impl ProductCatalogue {
    /// The bridge's packing, per canopy species: the impostor layer count `n`, `n` centres
    /// (three floats each), `n` sizes, then six floats (position, size) for each of the
    /// species' near variants; then, only when there are garden plants, their first bush variant,
    /// their count `g` and `g` range ends, optionally followed by eight lanes a member (round
    /// V41b): where its far tier takes over and its 2 px distance (both 0 without a far tier),
    /// then its merged mesh bounds (position, size). `None` when the lanes do not hold exactly
    /// that.
    pub(crate) fn from_lanes(lanes: &[f32]) -> Option<Self> {
        let mut rest = lanes;
        let mut reach = [0.0; CANOPY_SPECIES];
        let mut near_bounds: [Vec<Aabb>; CANOPY_SPECIES] = Default::default();
        for species in 0..CANOPY_SPECIES {
            let (&layers, tail) = rest.split_first()?;
            let layers = layers as usize;
            let (centres, tail) = tail.split_at_checked(layers * 3)?;
            let (sizes, tail) = tail.split_at_checked(layers)?;
            reach[species] = impostor_reach(centres, sizes);
            let (boxes, tail) = tail.split_at_checked(VARIANT_COUNTS[species] * 6)?;
            near_bounds[species] = boxes
                .as_chunks::<6>()
                .0
                .iter()
                .map(|b| Aabb::new([b[0], b[1], b[2]], [b[3], b[4], b[5]]))
                .collect();
            rest = tail;
        }
        let (garden_first, garden_range_m, far) = match rest {
            [] => (usize::MAX, Vec::new(), &[][..]),
            [first, count, lanes @ ..] => {
                let count = *count as usize;
                if lanes.len() != count && lanes.len() != count * 9 {
                    return None;
                }
                let (ranges, far) = lanes.split_at(count);
                (*first as usize, ranges.to_vec(), far)
            }
            _ => return None,
        };
        let garden_far = far
            .as_chunks::<8>()
            .0
            .iter()
            .map(|lanes| GardenFar {
                begin_m: lanes[0],
                end_m: lanes[1],
                bounds: Aabb::new([lanes[2], lanes[3], lanes[4]], [lanes[5], lanes[6], lanes[7]]),
            })
            .collect();
        Some(Self {
            impostor_reach: reach,
            near_bounds,
            garden_first,
            garden_range_m,
            garden_far,
        })
    }
}

// The impostor shader moves vertices outside the quad's own bounds, so every baked form's box
// is merged (from Godot's empty AABB, which holds the origin) and the farthest corner of the
// merge is how far a unit-scale impostor reaches. A rotated square's corner reaches its size
// over the square root of two from its centre.
fn impostor_reach(centres: &[f32], sizes: &[f32]) -> f64 {
    let mut bounds = Aabb::default();
    for (centre, &size) in centres.as_chunks::<3>().0.iter().zip(sizes) {
        let radius = (f64::from(size) * PATCH_HALF_DIAGONAL) as f32;
        let side = radius * 2.0;
        let low = sub3([centre[0], centre[1], centre[2]], [radius; 3]);
        bounds = bounds.merge(&Aabb::new(low, [side; 3]));
    }
    bounds.corners().into_iter().fold(0.0, |reach, corner| {
        max_f64(reach, f64::from(length3(corner)))
    })
}

/// The patch's crown coverage averaged over 40 m (`get_vegetation_stand_cover`): one byte a
/// texel, row-major, and the world rectangle it covers as (x, z, width, depth).
#[derive(Clone, Copy, Debug)]
pub(crate) struct StandCover<'a> {
    /// Coverage bytes, `width * height` of them.
    pub(crate) bytes: &'a [u8],
    /// Texels across.
    pub(crate) width: i64,
    /// Texels down.
    pub(crate) height: i64,
    /// World rectangle of the grid: x, z, width, depth.
    pub(crate) bounds: [f32; 4],
}

/// Everything one patch's product is built from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ProductInputs<'a> {
    /// Placement records ([`PLACEMENT_STRIDE`] floats each) in world coordinates.
    pub(crate) placements: &'a [f32],
    /// Stand cover around the patch; `None` when empty, which keeps every stand open.
    pub(crate) cover: Option<StandCover<'a>>,
    /// Hedge runs ([`RUN_STRIDE`] floats each), drawn only outside the near band.
    pub(crate) runs: &'a [f32],
    /// The patch origin (its minimum corner); transforms are relative to it.
    pub(crate) origin: [f32; 2],
    /// The patch's side, metres: a hedge module that ends within half a module of its border may
    /// go on in the next patch, so that end is not free. Infinite for plants of no patch.
    pub(crate) span: f32,
    /// Whether the patch carries its near levels (and the understory).
    pub(crate) near_band: bool,
    /// Whether the canopy species get a shadow caster batch.
    pub(crate) caster: bool,
    /// Draw distances.
    pub(crate) settings: ProductSettings,
}

/// One `MultiMesh` of a patch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Batch {
    /// Species ordinal.
    pub(crate) species: u8,
    /// [`LOD_NEAR`], [`LOD_IMPOSTOR`], [`LOD_HEDGE_RUN`] or [`LOD_GARDEN_FAR`].
    pub(crate) lod: u8,
    /// Mesh variant: the near variant, 0 for impostors, the first hedge variant for hedge runs, the
    /// garden variant for a garden far tier.
    pub(crate) variant: u8,
    /// The shadow caster that shares its impostor batch's buffer.
    pub(crate) proxy: bool,
    /// Instances.
    pub(crate) count: u32,
    /// Whether the buffer carries a colour lane.
    pub(crate) colors: bool,
    /// Whether the buffer carries a custom lane.
    pub(crate) custom: bool,
    /// Index of the batch's buffer in [`VegetationProduct::buffers`].
    pub(crate) buffer: usize,
    /// The `MultiMesh`'s own bounds (impostors only; empty for the engine to compute).
    pub(crate) mesh_bounds: Aabb,
    /// The instance's bounds shared by every level of the species, or empty.
    pub(crate) shared_bounds: Aabb,
    /// Visibility range begin and end, metres.
    pub(crate) range: [f32; 2],
}

/// The product of one patch, in the order the renderer adds its instances. Its buffers are
/// kept between products on one thread, so a patch reuses the storage of the last.
#[derive(Clone, Debug, Default)]
pub(crate) struct VegetationProduct {
    /// Batches, in child order.
    pub(crate) batches: Vec<Batch>,
    // Instance buffers in Godot's `MultiMesh` layout; the first `buffer_count` are this
    // product's, the rest spare storage.
    buffers: Vec<Vec<f32>>,
    buffer_count: usize,
    /// Plants and hedge runs drawn (`tree_count`).
    pub(crate) tree_count: i64,
    /// World box of the canopy tree origins, which the near detail choice measures.
    pub(crate) canopy_box: Aabb,
    /// World box of the garden plant origins (`VEG-41`), which their near or far mesh choice
    /// measures; empty without garden plants.
    pub(crate) garden_box: Aabb,
    /// World box of the scattered junipers and spruce saplings ([`SCATTER_VARIANTS`]), for their
    /// own mesh choice; empty without any.
    pub(crate) scatter_box: Aabb,
    /// World box of the hedge modules' origins ([`HEDGE_VARIANTS`]), for their mesh choice; empty
    /// without any or outside the near band.
    pub(crate) hedge_box: Aabb,
    /// The patch's minimum corner and side, metres, as requested (set by the job that prepared
    /// it, for the install; not part of the product's parity).
    pub(crate) origin: [f32; 2],
    /// See `origin`.
    pub(crate) span: f32,
}

// One kept placement, in placement order.
#[derive(Clone, Copy, Default)]
struct Placed {
    species: u8,
    variant: u8,
    // Basis rows and origin, in the MultiMesh row layout.
    rows: [f32; TRANSFORM_FLOATS],
    tint: [f32; 3],
    // Stand closure of a tree or mean crown cover of a sapling or hedge, where [`carries_custom`].
    closure: f64,
    // A hedge module's free ends, 1 each: at its start (local -X) and at its end.
    free_ends: [f32; 2],
}

// Reused between products on one thread, so a patch allocates nothing once the storage has
// grown to the largest patch.
#[derive(Default)]
struct Scratch {
    placed: Vec<Placed>,
    // Placement indices grouped by bucket (species, variant), in placement order.
    order: Vec<u32>,
    starts: Vec<usize>,
    cursor: Vec<usize>,
    // Hedge modules by position, for their free ends.
    hedge: Vec<HedgeSegment>,
}

thread_local! {
    static SCRATCH: RefCell<(Scratch, VegetationProduct)> = RefCell::default();
}

const BUCKETS: usize =
    VARIANT_COUNTS[0] + VARIANT_COUNTS[1] + VARIANT_COUNTS[2] + VARIANT_COUNTS[3];

fn bucket(species: usize, variant: usize) -> usize {
    VARIANT_COUNTS[..species].iter().sum::<usize>() + variant
}

/// Builds one patch's product and hands it to `read`, in this thread's reused storage.
/// Deterministic and pure: the product is a function of the inputs alone.
pub(crate) fn with_product<R>(
    inputs: &ProductInputs,
    catalogue: &ProductCatalogue,
    read: impl FnOnce(&VegetationProduct) -> R,
) -> R {
    SCRATCH.with_borrow_mut(|(scratch, product)| {
        build_into(inputs, catalogue, scratch, product);
        read(product)
    })
}

/// Builds one patch's product into `product`, reusing its storage (`RENDER-32-D`: a
/// background worker builds into a product the vegetation jobs keep and recycle). The same
/// product as [`with_product`]'s.
pub(crate) fn build_product(
    inputs: &ProductInputs,
    catalogue: &ProductCatalogue,
    product: &mut VegetationProduct,
) {
    SCRATCH.with_borrow_mut(|(scratch, _)| build_into(inputs, catalogue, scratch, product));
}

fn build_into(
    inputs: &ProductInputs,
    catalogue: &ProductCatalogue,
    scratch: &mut Scratch,
    product: &mut VegetationProduct,
) {
    place(inputs, catalogue.garden_first, &mut scratch.placed);
    free_hedge_ends(inputs, &mut scratch.placed, &mut scratch.hedge);
    group(scratch);
    product.reset();
    let mut origins: [Option<Aabb>; CANOPY_SPECIES] = [None; CANOPY_SPECIES];
    for species in 0..SPECIES_COUNT {
        let canopy = species < CANOPY_SPECIES;
        // Bush and rock have only a near level, so out of the near band they draw nothing.
        if !inputs.near_band && !canopy {
            continue;
        }
        let first = product.batches.len();
        let mut species_count = 0;
        if inputs.near_band {
            for variant in 0..VARIANT_COUNTS[species] {
                let b = bucket(species, variant);
                let members = &scratch.order[scratch.starts[b]..scratch.starts[b + 1]];
                if members.is_empty() {
                    continue;
                }
                species_count += members.len();
                product.push_near(species, variant, members, &scratch.placed);
            }
        } else {
            species_count = scratch
                .placed
                .iter()
                .filter(|p| usize::from(p.species) == species)
                .count();
        }
        if species_count == 0 {
            continue;
        }
        product.tree_count += species_count as i64;
        if canopy {
            let spread = product.push_impostors(species, species_count, inputs, scratch, catalogue);
            origins[species] = Some(spread);
            product.share_bounds(first, species, spread, catalogue, inputs);
        }
    }
    if !inputs.near_band {
        product.push_hedge_runs(inputs);
        // A garden plant's tiers are its own, not the canopy's near band (round V41b): a patch
        // beyond the band draws its garden plants too, after its hedge runs.
        product.push_garden_near(scratch, catalogue);
    }
    product.set_ranges(inputs, catalogue);
    product.canopy_box = canopy_box(&origins, inputs.origin);
    let garden = catalogue.garden_first.min(GARDEN_END_VARIANT)..GARDEN_END_VARIANT;
    product.garden_box = bush_box(scratch, garden, inputs.origin);
    product.scatter_box = if inputs.near_band {
        bush_box(scratch, SCATTER_VARIANTS, inputs.origin)
    } else {
        Aabb::default()
    };
    product.hedge_box = if inputs.near_band {
        bush_box(scratch, HEDGE_VARIANTS, inputs.origin)
    } else {
        Aabb::default()
    };
    product.push_garden_far(inputs, catalogue);
}

// The box of the origins of every plant of some bush variants in world space, from their buckets:
// O(those plants).
fn bush_box(scratch: &Scratch, variants: Range<usize>, patch_origin: [f32; 2]) -> Aabb {
    let mut low = [f32::INFINITY; 3];
    let mut high = [f32::NEG_INFINITY; 3];
    for variant in variants {
        let b = bucket(BUSH, variant);
        for &index in &scratch.order[scratch.starts[b]..scratch.starts[b + 1]] {
            let rows = &scratch.placed[index as usize].rows;
            let origin = [rows[3] + patch_origin[0], rows[7], rows[11] + patch_origin[1]];
            low = min3(low, origin);
            high = max3(high, origin);
        }
    }
    if low[0] > high[0] {
        return Aabb::default();
    }
    Aabb::new(low, sub3(high, low))
}

// The placements the patch draws, in order, with their appearance. GDScript ran this once per
// species pass; one pass here keeps each species' order.
fn place(inputs: &ProductInputs, garden_first: usize, placed: &mut Vec<Placed>) {
    placed.clear();
    let cover = inputs
        .cover
        .map(|cover| CoverSampler::new(cover, inputs.origin));
    for record in inputs.placements.as_chunks::<PLACEMENT_STRIDE>().0 {
        let packed = record[5] as i64;
        let species = (packed & SPECIES_MASK) as usize;
        let variant_byte = packed >> SPECIES_BITS;
        let pin = variant_byte & !i64::from(FIXED_LOOK);
        // A pin past the species' pinnable meshes names nothing to draw.
        if pin > i64::from(PIN_COUNTS[species]) {
            continue;
        }
        let pinned_variant = (pin - 1) as usize;
        // Out of the near band only the canopy and the garden plants draw (round V41b); a garden
        // plant is always pinned.
        let garden =
            species == BUSH && (garden_first..GARDEN_END_VARIANT).contains(&pinned_variant);
        if !inputs.near_band && species >= BUSH && !garden {
            continue;
        }
        // Stable subset for paired density experiments, independent of residency order.
        let (x, z) = (f64::from(record[0]), f64::from(record[2]));
        if (x * 0.754877 + z * 0.56984).abs() % 1.0 >= inputs.settings.density {
            continue;
        }
        let hedge = is_hedge(species, pinned_variant);
        let fixed = variant_byte & i64::from(FIXED_LOOK) != 0;
        let seed = if fixed && !hedge {
            // The ghost carries this same yaw and scale while its node follows the pointer.
            i64::from(hash_int(i64::from(record[3].to_bits())))
        } else {
            i64::from(hash_vector2(record[0], record[2]))
        };
        let variant = if hedge {
            hedge_model_variant(seed)
        } else {
            appearance_variant(species, pinned_variant, seed)
        };
        let trunk = is_fallen_trunk(species as u8, variant_byte as u8);
        let (rows, tint) = if hedge || trunk {
            (sheared_rows(record, seed, inputs.origin), [1.0; 3])
        } else {
            let scale = f64::from(record[4]);
            let (width, height) = if fixed {
                (scale, scale)
            } else {
                let height = jittered_height_scale(scale, seed);
                let width = scale * (0.80 + jitter_unit(seed, 53) * 0.48);
                let ratio = canopy_height_ratio(species, variant, height);
                (width * ratio, height * ratio)
            };
            (
                instance_rows(record, seed, inputs.origin, width as f32, height as f32),
                instance_tint(seed),
            )
        };
        // A sapling carries the plain mean: its own ramp starts below a stand's gate.
        let closure = match &cover {
            Some(cover) if species < CANOPY_SPECIES => cover.closure(rows[3], rows[11]),
            Some(cover) if carries_custom(species, variant) => cover.mean(rows[3], rows[11]),
            _ => 0.0,
        };
        placed.push(Placed {
            species: species as u8,
            variant: variant as u8,
            rows,
            tint,
            closure,
            free_ends: [0.0; 2],
        });
    }
}

/// Keep the original position-seeded juniper and spruce sapling slots, as
/// one-based pins. The modelled floor owns the other four slots. Rerolling
/// them would triple the density of the remaining middle layer.
pub(crate) fn scattered_bush_pin(x: f32, z: f32) -> Option<u8> {
    let seed = i64::from(hash_vector2(x, z));
    let variant = appearance_variant(BUSH, usize::MAX, seed);
    matches!(variant, 4 | 5).then_some(variant as u8 + 1)
}

// Whether a near instance carries the stand around it: a tree its closure, a sapling, a juniper
// or a hedge module the mean crown cover, which takes its open sky (scatter_plant.gdshaderinc,
// hedge.gdshader). A hedge module carries its free ends beside it.
fn carries_custom(species: usize, variant: usize) -> bool {
    species < CANOPY_SPECIES
        || (species == BUSH
            && (SCATTER_VARIANTS.contains(&variant) || HEDGE_VARIANTS.contains(&variant)))
}

fn appearance_variant(species: usize, pinned_variant: usize, seed: i64) -> usize {
    if pinned_variant == usize::MAX {
        (((seed >> 11) & 0xFFFF) % i64::from(SEED_VARIANT_COUNTS[species])) as usize
    } else {
        pinned_variant
    }
}

fn jittered_height_scale(scale: f64, seed: i64) -> f64 {
    scale * (0.82 + jitter_unit(seed, 17) * 0.42)
}

// Above the knee the reduction is uniform across the basis. The rational curve has unit
// slope at the knee, stays increasing, and approaches the limit with one division.
fn canopy_height_ratio(species: usize, variant: usize, height_scale: f64) -> f64 {
    let Some((kind, model_height)) = canopy_model(species, variant) else {
        return 1.0;
    };
    let (knee, span) = match kind {
        CanopyKind::Birch | CanopyKind::Aspen => (24.0, 4.0),
        CanopyKind::Pine => (28.0, 4.0),
        CanopyKind::Spruce => (28.0, 7.0),
        CanopyKind::Alder => (16.0, 4.0),
        CanopyKind::Rowan => (12.0, 3.0),
        CanopyKind::Snag => (20.0, 4.0),
    };
    let height = f64::from(model_height) * height_scale;
    let excess = height - knee;
    if excess <= 0.0 {
        return 1.0;
    }
    // The curve subtracts excess² / (span + excess) metres from the original height.
    1.0 - (excess * excess) / ((span + excess) * height)
}

/// Scale of the canopy cover's nominal crown disc, including the same proportional
/// reduction as the draw transform. The disc intentionally smooths out mesh and width jitter.
pub(crate) fn canopy_cover_scale(plant: &AuthoredPlant) -> f32 {
    if plant.variant & FIXED_LOOK != 0 {
        return plant.scale;
    }
    let seed = i64::from(hash_vector2(plant.x, plant.z));
    let species = usize::from(plant.species);
    let variant = appearance_variant(species, usize::from(plant.variant).wrapping_sub(1), seed);
    let scale = f64::from(plant.scale);
    (scale * canopy_height_ratio(species, variant, jittered_height_scale(scale, seed))) as f32
}

// Counting sort by (species, variant), stable, so each bucket keeps placement order.
fn group(scratch: &mut Scratch) {
    let Scratch {
        placed,
        order,
        starts,
        cursor,
        ..
    } = scratch;
    starts.clear();
    starts.resize(BUCKETS + 1, 0);
    for p in placed.iter() {
        starts[bucket(p.species.into(), p.variant.into()) + 1] += 1;
    }
    for b in 0..BUCKETS {
        starts[b + 1] += starts[b];
    }
    order.clear();
    order.resize(placed.len(), 0);
    cursor.clear();
    cursor.extend_from_slice(&starts[..BUCKETS]);
    for (index, p) in placed.iter().enumerate() {
        let b = bucket(p.species.into(), p.variant.into());
        order[cursor[b]] = index as u32;
        cursor[b] += 1;
    }
}

// Whether a variant, pinned or drawn, is the clipped hedge.
fn is_hedge(species: usize, variant: usize) -> bool {
    species == BUSH && HEDGE_VARIANTS.contains(&variant)
}

// One of the hedge's models by its module's position hash, so a row stops repeating every metre.
// Every model shares its end profiles, so any one joins any other.
fn hedge_model_variant(seed: i64) -> usize {
    HEDGE_VARIANTS.start + ((seed >> 11) & 0xFFFF) as usize % HEDGE_VARIANTS.len()
}

// One hedge module on the ground, patch-local: its centre, its unit direction and its place in
// the patch's placed plants.
#[derive(Clone, Copy)]
struct HedgeSegment {
    centre: [f32; 2],
    along: [f32; 2],
    index: u32,
}

impl HedgeSegment {
    // Whether this module takes over at `end`, the end that a module reaches along `along`.
    fn takes_over(&self, end: [f32; 2], along: [f32; 2]) -> bool {
        let to = [end[0] - self.centre[0], end[1] - self.centre[1]];
        let t = (to[0] * self.along[0] + to[1] * self.along[1])
            .clamp(-HEDGE_HALF_MODULE_M, HEDGE_HALF_MODULE_M);
        let gap = (to[0] - t * self.along[0]).hypot(to[1] - t * self.along[1]);
        let cos = along[0] * self.along[0] + along[1] * self.along[1];
        if cos.abs() < HEDGE_COLLINEAR_COS {
            return gap < HEDGE_BODY_M;
        }
        // A row's last module is laid back over the one before it to end on the line. That one
        // stops short of this end and takes nothing over.
        let past = HEDGE_HALF_MODULE_M - (to[0] * along[0] + to[1] * along[1]);
        gap < HEDGE_NEXT_M && past > HEDGE_PAST_M
    }
}

// Marks the ends of the patch's hedge modules that no other module takes over. O(H log H) for H
// modules, plus the few modules within 1.5 m of each in x.
fn free_hedge_ends(
    inputs: &ProductInputs,
    placed: &mut [Placed],
    segments: &mut Vec<HedgeSegment>,
) {
    segments.clear();
    for (index, p) in placed.iter().enumerate() {
        if is_hedge(p.species.into(), p.variant.into()) {
            segments.push(HedgeSegment {
                centre: [p.rows[3], p.rows[11]],
                along: [p.rows[0], p.rows[8]],
                index: index as u32,
            });
        }
    }
    segments.sort_unstable_by(|a, b| {
        a.centre[0]
            .total_cmp(&b.centre[0])
            .then(a.index.cmp(&b.index))
    });
    let mut first = 0;
    for at in 0..segments.len() {
        let own = segments[at];
        while own.centre[0] - segments[first].centre[0] > 3.0 * HEDGE_HALF_MODULE_M {
            first += 1;
        }
        let near = || {
            segments[first..]
                .iter()
                .take_while(|s| s.centre[0] - own.centre[0] <= 3.0 * HEDGE_HALF_MODULE_M)
                .filter(|s| s.index != own.index)
        };
        placed[own.index as usize].free_ends = [-1.0f32, 1.0].map(|side| {
            let reach = |m: f32| {
                [
                    own.centre[0] + side * m * own.along[0],
                    own.centre[1] + side * m * own.along[1],
                ]
            };
            let next = reach(2.0 * HEDGE_HALF_MODULE_M);
            let inside = next.iter().all(|&c| (0.0..inputs.span).contains(&c));
            let end = reach(HEDGE_HALF_MODULE_M);
            let along = own.along.map(|v| side * v);
            f32::from(inside && !near().any(|s| s.takes_over(end, along)))
        });
    }
}

// A fallen trunk lies along the ground the same way.
// A hedge row closes only if every module keeps its authored size, stands upright and shares
// one colour. Lane four is the ground's rise along the module, which shears its length to
// follow the slope while its sides stay vertical. Half the modules stand turned about, by a bit
// of the seed the model does not use, which doubles the faces a row shows.
fn sheared_rows(record: &[f32], seed: i64, origin: [f32; 2]) -> [f32; TRANSFORM_FLOATS] {
    let yaw = f64::from(record[3]);
    let turn = if jitter_unit(seed, 29) < 0.5 {
        1.0
    } else {
        -1.0
    };
    let (cos, sin) = ((yaw.cos() * turn) as f32, (yaw.sin() * turn) as f32);
    let basis = basis_columns(
        [cos, record[4] * turn as f32, -sin],
        [0.0, 1.0, 0.0],
        [sin, 0.0, cos],
    );
    let position = [
        (f64::from(record[0]) - f64::from(origin[0])) as f32,
        record[1],
        (f64::from(record[2]) - f64::from(origin[1])) as f32,
    ];
    rows_of(&basis, position)
}

// The jitters take disjoint uses of one hash each.
fn jitter_unit(seed: i64, salt: i64) -> f64 {
    f64::from(hash_int(seed ^ salt) & 0xFF_FFFF) / 16_777_216.0
}

// A small lean off vertical gives near-symmetric forms a visible seeded direction.
fn instance_rows(
    record: &[f32],
    seed: i64,
    origin: [f32; 2],
    width: f32,
    height: f32,
) -> [f32; TRANSFORM_FLOATS] {
    // A boulder's lean is its tilt in the ground, so rocks take it as well as plants.
    let lean = 0.02 + jitter_unit(seed, 91) * 0.07;
    let lean_direction = jitter_unit(seed, 137) * TAU;
    let yawed = basis_axis_angle([0.0, 1.0, 0.0], record[3]);
    let leaned = basis_axis_angle(
        [
            lean_direction.cos() as f32,
            0.0,
            lean_direction.sin() as f32,
        ],
        lean as f32,
    );
    let scaled = [[width, 0.0, 0.0], [0.0, height, 0.0], [0.0, 0.0, width]];
    let basis = basis_mul(&basis_mul(&yawed, &leaned), &scaled);
    let position = [
        (f64::from(record[0]) - f64::from(origin[0])) as f32,
        record[1],
        (f64::from(record[2]) - f64::from(origin[1])) as f32,
    ];
    rows_of(&basis, position)
}

// A small value spread and opposing red and blue shifts keep the foliage on its green axis,
// from disjoint bit ranges of the already mixed seed.
fn instance_tint(seed: i64) -> [f32; 3] {
    let value = lerp_f64(0.82, 1.18, ((seed >> 3) & 0xFFF) as f64 / 4096.0);
    let warmth = lerp_f64(-0.10, 0.10, ((seed >> 27) & 0xFFF) as f64 / 4096.0);
    [
        (value * (1.0 + warmth)) as f32,
        value as f32,
        (value * (1.0 - warmth)) as f32,
    ]
}

fn rows_of(basis: &Basis, origin: [f32; 3]) -> [f32; TRANSFORM_FLOATS] {
    let mut rows = [0.0; TRANSFORM_FLOATS];
    for i in 0..3 {
        rows[i * 4..i * 4 + 3].copy_from_slice(&basis[i]);
        rows[i * 4 + 3] = origin[i];
    }
    rows
}

fn basis_of(rows: &[f32; TRANSFORM_FLOATS]) -> Basis {
    std::array::from_fn(|i| [rows[i * 4], rows[i * 4 + 1], rows[i * 4 + 2]])
}

// Samples the stand cover at a tree's patch-local position: bilinear, gated as the forest floor
// is, so a lone crown or a small clump stays open and the inside of a stand reaches one.
struct CoverSampler<'a> {
    cover: StandCover<'a>,
    // Texel coordinates of the patch origin, and texels per metre.
    origin: [f32; 2],
    scale: [f32; 2],
}

impl<'a> CoverSampler<'a> {
    fn new(cover: StandCover<'a>, patch_origin: [f32; 2]) -> Self {
        let [bx, bz, bw, bh] = cover.bounds;
        let scale = [
            cover.width as f32 / max_f64(f64::from(bw), 1.0) as f32,
            cover.height as f32 / max_f64(f64::from(bh), 1.0) as f32,
        ];
        let origin = [
            (patch_origin[0] - bx) * scale[0] - 0.5,
            (patch_origin[1] - bz) * scale[1] - 0.5,
        ];
        Self {
            cover,
            origin,
            scale,
        }
    }

    // The mean gated as a closed stand. O(1).
    fn closure(&self, x: f32, z: f32) -> f64 {
        let c = self.mean(x, z);
        c * smoothstep_f64(STAND_OPEN_COVER, STAND_CLOSED_COVER, c)
    }

    // Crown cover averaged over 40 m, 0 to 1. O(1).
    fn mean(&self, x: f32, z: f32) -> f64 {
        let StandCover {
            bytes,
            width,
            height,
            ..
        } = self.cover;
        if bytes.is_empty() {
            return 0.0;
        }
        let at = [
            self.origin[0] + x * self.scale[0],
            self.origin[1] + z * self.scale[1],
        ];
        let (ax, az) = (f64::from(at[0]), f64::from(at[1]));
        let x0 = clamp_i64(ax.floor() as i64, 0, width - 1);
        let z0 = clamp_i64(az.floor() as i64, 0, height - 1);
        let x1 = (x0 + 1).min(width - 1);
        let z1 = (z0 + 1).min(height - 1);
        let fx = (ax - ax.floor()).clamp(0.0, 1.0);
        let fz = (az - az.floor()).clamp(0.0, 1.0);
        let byte = |row: i64, column: i64| {
            bytes
                .get((row * width + column) as usize)
                .map_or(0.0, |&b| f64::from(b))
        };
        lerp_f64(
            lerp_f64(byte(z0, x0), byte(z0, x1), fx),
            lerp_f64(byte(z1, x0), byte(z1, x1), fx),
            fz,
        ) / 255.0
    }
}

// Godot's CLAMP.
fn clamp_i64(value: i64, low: i64, high: i64) -> i64 {
    if value < low {
        low
    } else if value > high {
        high
    } else {
        value
    }
}

impl VegetationProduct {
    /// A product from the bridge's parts (a product built by `build_vegetation_product` and
    /// handed back for an install: tests and previews).
    pub(crate) fn from_parts(batches: Vec<Batch>, buffers: Vec<Vec<f32>>, tree_count: i64, canopy_box: Aabb) -> Self {
        Self {
            batches,
            buffer_count: buffers.len(),
            buffers,
            tree_count,
            canopy_box,
            garden_box: Aabb::default(),
            scatter_box: Aabb::default(),
            hedge_box: Aabb::default(),
            origin: [0.0; 2],
            span: 0.0,
        }
    }

    /// The instance buffer of a batch ([`Batch::buffer`]).
    pub(crate) fn buffer(&self, index: usize) -> &[f32] {
        &self.buffers[..self.buffer_count][index]
    }

    /// Instance buffers in use.
    pub(crate) fn buffer_count(&self) -> usize {
        self.buffer_count
    }

    /// Bytes of storage the product holds, for a cache's byte cap: the capacities of its
    /// batches and of every buffer, spare buffers past [`Self::buffer_count`] included, since
    /// recycled storage keeps them (AUDIT-stream-2 finding 2: lengths undercounted what a held
    /// product occupies). `O(buffers)`.
    pub(crate) fn bytes(&self) -> usize {
        self.batches.capacity() * std::mem::size_of::<Batch>()
            + self.buffers.capacity() * std::mem::size_of::<Vec<f32>>()
            + self
                .buffers
                .iter()
                .map(|buffer| buffer.capacity() * std::mem::size_of::<f32>())
                .sum::<usize>()
    }

    fn reset(&mut self) {
        self.batches.clear();
        self.buffer_count = 0;
        self.tree_count = 0;
        self.canopy_box = Aabb::default();
        self.garden_box = Aabb::default();
        self.scatter_box = Aabb::default();
        self.hedge_box = Aabb::default();
    }

    // The next buffer's storage, emptied: a spare one when there is one.
    fn next_buffer(&mut self) -> Vec<f32> {
        if self.buffer_count == self.buffers.len() {
            self.buffers.push(Vec::new());
        }
        let mut buffer = std::mem::take(&mut self.buffers[self.buffer_count]);
        buffer.clear();
        buffer
    }

    fn push_batch(&mut self, batch: Batch, buffer: Vec<f32>) {
        self.buffers[self.buffer_count] = buffer;
        self.buffer_count += 1;
        self.batches.push(batch);
    }

    // One near variant: transform, tint and, where [`carries_custom`], its stand closure and a
    // hedge module's free ends.
    fn push_near(&mut self, species: usize, variant: usize, members: &[u32], placed: &[Placed]) {
        let custom = carries_custom(species, variant);
        let stride = TRANSFORM_FLOATS + 4 + if custom { 4 } else { 0 };
        let mut buffer = self.next_buffer();
        buffer.reserve(members.len() * stride);
        for &index in members {
            let p = &placed[index as usize];
            buffer.extend_from_slice(&p.rows);
            buffer.extend_from_slice(&[p.tint[0], p.tint[1], p.tint[2], 1.0]);
            if custom {
                buffer.extend_from_slice(&[p.closure as f32, p.free_ends[0], p.free_ends[1], 0.0]);
            }
        }
        let batch = Batch {
            species: species as u8,
            lod: LOD_NEAR,
            variant: variant as u8,
            proxy: false,
            count: members.len() as u32,
            colors: true,
            custom,
            buffer: self.buffer_count,
            mesh_bounds: Aabb::default(),
            shared_bounds: Aabb::default(),
            range: [0.0; 2],
        };
        self.push_batch(batch, buffer);
    }

    // Every tree's impostor, in the near buckets' order inside the band and placement order
    // outside it, and the shadow caster sharing the buffer. Returns the box of tree origins.
    fn push_impostors(
        &mut self,
        species: usize,
        count: usize,
        inputs: &ProductInputs,
        scratch: &Scratch,
        catalogue: &ProductCatalogue,
    ) -> Aabb {
        let mut buffer = self.next_buffer();
        buffer.reserve(count * 16);
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        let mut scale_squared = 0.0f64;
        let mut write = |p: &Placed| {
            buffer.extend_from_slice(&p.rows);
            // The layer lane carries the stand closure below one half; see the impostor shaders.
            let layer = f64::from(p.variant) + 0.5 * p.closure;
            buffer.extend_from_slice(&[layer as f32, p.tint[0], p.tint[1], p.tint[2]]);
            let origin = [p.rows[3], p.rows[7], p.rows[11]];
            low = min3(low, origin);
            high = max3(high, origin);
            let basis = basis_of(&p.rows);
            scale_squared = max_f64(
                scale_squared,
                max_f64(
                    column_length_squared(&basis, 0).into(),
                    column_length_squared(&basis, 1).into(),
                ),
            );
        };
        if inputs.near_band {
            for variant in 0..VARIANT_COUNTS[species] {
                let b = bucket(species, variant);
                for &index in &scratch.order[scratch.starts[b]..scratch.starts[b + 1]] {
                    write(&scratch.placed[index as usize]);
                }
            }
        } else {
            for p in scratch
                .placed
                .iter()
                .filter(|p| usize::from(p.species) == species)
            {
                write(p);
            }
        }
        let spread = Aabb::new(low, sub3(high, low));
        // Per tree only the origin span and the largest axis scale; the box then grows by the
        // impostor's reach at that scale, which contains every tree's box.
        let grow = catalogue.impostor_reach[species] * scale_squared.sqrt() + WIND_LEAN_MARGIN_M;
        let bounds = spread.grow(grow as f32);
        let impostor = Batch {
            species: species as u8,
            lod: LOD_IMPOSTOR,
            variant: 0,
            proxy: false,
            count: count as u32,
            colors: false,
            custom: true,
            buffer: self.buffer_count,
            mesh_bounds: bounds,
            shared_bounds: Aabb::default(),
            range: [0.0; 2],
        };
        self.push_batch(impostor, buffer);
        if inputs.caster {
            self.batches.push(Batch {
                proxy: true,
                ..impostor
            });
        }
        spread
    }

    // Every level of one canopy species measures its range from one box: the merge of each
    // level's bounds in child order, the near levels' being the engine's own (each instance's
    // transform of the full mesh's bounds, merged in instance order). Applied to every level of
    // the species, since a canopy species always has its impostor level beside the near one.
    fn share_bounds(
        &mut self,
        first: usize,
        species: usize,
        spread: Aabb,
        catalogue: &ProductCatalogue,
        inputs: &ProductInputs,
    ) {
        let mut shared: Option<Aabb> = None;
        for batch in &self.batches[first..] {
            // A near level's are the engine's own.
            let bounds = if batch.mesh_bounds.is_zero_size() {
                catalogue.near_bounds[species][batch.variant as usize]
                    .through_instances(self.buffer(batch.buffer), batch.count as usize)
            } else {
                batch.mesh_bounds
            };
            shared = Some(shared.map_or(bounds, |box_| box_.merge(&bounds)));
        }
        let shared = shared.unwrap_or_default();
        // How far a tree origin stands from the centre the range is measured from: its farthest
        // corner. The box is padded for crowns and quads, which the handover ignores.
        let centre = shared.center();
        let reach = spread.corners().into_iter().fold(0.0, |reach, corner| {
            max_f64(reach, f64::from(length3(sub3(centre, corner))))
        });
        for batch in &mut self.batches[first..] {
            if !shared.is_zero_size() {
                batch.shared_bounds = shared;
            }
            batch.range = canopy_range(batch, reach, inputs);
        }
    }

    // The distant hedge: one body per straight run Rust merged from the modules, stretched along
    // the run, sheared up its slope with the sides kept vertical, and sunk into the lawn.
    fn push_hedge_runs(&mut self, inputs: &ProductInputs) {
        let runs = inputs.runs.as_chunks::<RUN_STRIDE>().0;
        if runs.is_empty() {
            return;
        }
        let mut buffer = self.next_buffer();
        for run in runs {
            let (yaw, length) = (f64::from(run[3]), f64::from(run[4]));
            let basis = basis_columns(
                [
                    (yaw.cos() * length) as f32,
                    run[5],
                    (-yaw.sin() * length) as f32,
                ],
                [0.0, 1.0, 0.0],
                [yaw.sin() as f32, 0.0, yaw.cos() as f32],
            );
            let position = [
                (f64::from(run[0]) - f64::from(inputs.origin[0])) as f32,
                run[1] - HEDGE_RUN_SINK_M,
                (f64::from(run[2]) - f64::from(inputs.origin[1])) as f32,
            ];
            buffer.extend_from_slice(&rows_of(&basis, position));
        }
        let batch = Batch {
            species: BUSH as u8,
            lod: LOD_HEDGE_RUN,
            variant: HEDGE_VARIANTS.start as u8,
            proxy: false,
            count: runs.len() as u32,
            colors: false,
            custom: false,
            buffer: self.buffer_count,
            mesh_bounds: Aabb::default(),
            shared_bounds: Aabb::default(),
            range: [0.0; 2],
        };
        self.push_batch(batch, buffer);
        self.tree_count += runs.len() as i64;
    }

    // A patch beyond the near band: each garden variant's near batch, in variant order, and its
    // plants counted. O(garden plants).
    fn push_garden_near(&mut self, scratch: &Scratch, catalogue: &ProductCatalogue) {
        for variant in catalogue.garden_first.min(GARDEN_END_VARIANT)..GARDEN_END_VARIANT {
            let b = bucket(BUSH, variant);
            let members = &scratch.order[scratch.starts[b]..scratch.starts[b + 1]];
            if !members.is_empty() {
                self.push_near(BUSH, variant, members, &scratch.placed);
                self.tree_count += members.len() as i64;
            }
        }
    }

    // Every garden near batch's bounds and range, and a tree member's far tier (round V41b),
    // when the catalogue carries the members' far lanes. The member's merged mesh bounds through
    // its plants are the one box every level of the member measures from, as a canopy species'
    // shared bounds are, since the engine measures a range from a box's centre and the layer
    // swaps the near batch's mesh: the near batch's range end grows by the farthest plant's
    // distance from that centre, so no plant inside its range is cut with its batch. The far
    // tier draws the same records (the near batch's buffer) from where the near batch's last
    // tier hands over to the member's 2 px distance, never past the canopy's far range, which
    // ends every draw of the coarse tier. O(garden plants).
    fn push_garden_far(&mut self, inputs: &ProductInputs, catalogue: &ProductCatalogue) {
        for at in 0..self.batches.len() {
            let batch = self.batches[at];
            if batch.lod != LOD_NEAR || usize::from(batch.species) != BUSH {
                continue;
            }
            let Some(far) = usize::from(batch.variant)
                .checked_sub(catalogue.garden_first)
                .and_then(|index| catalogue.garden_far.get(index))
            else {
                continue;
            };
            let buffer = self.buffer(batch.buffer);
            let count = batch.count as usize;
            let bounds = far.bounds.through_instances(buffer, count);
            let centre = bounds.center();
            let reach = buffer
                .chunks_exact(buffer.len() / count.max(1))
                .fold(0.0, |reach, rows| {
                    max_f64(reach, f64::from(length3(sub3(centre, [rows[3], rows[7], rows[11]]))))
                });
            let near = Batch {
                shared_bounds: bounds,
                range: [batch.range[0], (f64::from(batch.range[1]) + reach) as f32],
                ..batch
            };
            self.batches[at] = near;
            if far.end_m <= 0.0 {
                continue;
            }
            let begin = max_f64(f64::from(far.begin_m) - reach, 0.0);
            let end = f64::from(far.end_m).min(inputs.settings.far_m) + reach;
            self.batches.push(Batch {
                lod: LOD_GARDEN_FAR,
                range: [begin as f32, end as f32],
                ..near
            });
        }
    }

    // Ranges of the batches no canopy pass set: ground cover, rocks, hedges and garden plants
    // (each its own: its last tier's dissolve has ended there).
    fn set_ranges(&mut self, inputs: &ProductInputs, catalogue: &ProductCatalogue) {
        let s = &inputs.settings;
        for batch in &mut self.batches {
            let (species, variant) = (usize::from(batch.species), usize::from(batch.variant));
            if species < CANOPY_SPECIES {
                continue;
            }
            let garden = (species == BUSH)
                .then(|| variant.checked_sub(catalogue.garden_first))
                .flatten()
                .and_then(|index| catalogue.garden_range_m.get(index));
            let end = if let Some(&garden_end) = garden {
                f64::from(garden_end)
            } else if is_hedge(species, variant) {
                s.far_m
            } else if species == ROCK && variant >= usize::from(TRUNK_FIRST_VARIANT) {
                TRUNK_RANGE_M
            } else if species == ROCK && variant >= usize::from(STUMP_FIRST_VARIANT) {
                STUMP_RANGE_M
            } else if species == ROCK {
                s.rock_range_m * understory_stagger(variant)
            } else {
                s.bush_range_m * understory_stagger(variant)
            };
            batch.range = [0.0, end as f32];
        }
    }
}

// The share of the handover distances the smallest trees keep, as the shader's constant of the same
// name (vegetation_wind.gdshaderinc, vegetation_small_tree_reach).
const SMALL_TREE_REACH_MIN: f64 = 0.4;

// A canopy batch's range (`lod_range`): the caster lives as long as the patch; the near level
// reaches past the handover by the tree origins' reach from the shared centre, and the
// impostor begins that much before the handover begins when the patch also has a near level.
fn canopy_range(batch: &Batch, reach: f64, inputs: &ProductInputs) -> [f32; 2] {
    let s = &inputs.settings;
    if batch.proxy {
        return [0.0, s.far_m as f32];
    }
    if batch.lod == LOD_NEAR {
        return [0.0, (s.near_m + reach) as f32];
    }
    let begin = if inputs.near_band {
        max_f64(s.crossfade_begin_m * SMALL_TREE_REACH_MIN - reach, 0.0)
    } else {
        0.0
    };
    [begin as f32, (s.far_m + reach) as f32]
}

// Share of its range one understory variant keeps: a low-discrepancy sequence, so the variants
// end evenly over the last quarter of the band instead of on a few lines.
fn understory_stagger(variant: usize) -> f64 {
    lerp_f64(
        UNDERSTORY_STAGGER_MIN,
        1.0,
        (variant as f64 * 0.6180339887498949) % 1.0,
    )
}

// Every canopy tree origin of the patch in world space: the species' origin boxes merged (the
// first with itself too, as the GDScript did), moved by the patch origin.
fn canopy_box(origins: &[Option<Aabb>; CANOPY_SPECIES], patch_origin: [f32; 2]) -> Aabb {
    let spreads = origins.iter().flatten();
    let mut box_ = spreads.clone().next().copied().unwrap_or_default();
    for spread in spreads {
        box_ = box_.merge(spread);
    }
    box_.position = add3(box_.position, [patch_origin[0], 0.0, patch_origin[1]]);
    box_
}

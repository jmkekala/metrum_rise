// SPDX-License-Identifier: GPL-3.0-or-later

//! Sparse player edits over the generator's cell identities, with independent patch revisions.

use std::collections::{BTreeMap, HashMap, HashSet};

/// Grid owning a cell; coordinates are meaningful only together with their layer's spacing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum VegetationLayer {
    /// Long-range tree grid, also used by the player brush.
    Canopy,
    /// Short-range decorative grid.
    Understory,
}

/// Identity of the single generated candidate in one layer's cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VegetationCell {
    /// Grid whose spacing scales these coordinates.
    pub layer: VegetationLayer,
    /// Signed world-grid column.
    pub x: i32,
    /// Signed world-grid row.
    pub z: i32,
}

/// One authoritative player placement, in world metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuthoredPlant {
    /// World east-west position in metres.
    pub x: f32,
    /// World north-south position in metres.
    pub z: f32,
    /// Rotation around the vertical axis in radians.
    pub yaw: f32,
    /// Uniform instance scale.
    pub scale: f32,
    /// Renderer ordinal: conifer, broadleaf, bush or rock (0 through 3).
    pub species: u8,
    /// Renderer mesh variant, biased by one, or [`VARIANT_FROM_SEED`] to leave it unpinned.
    /// The high bit is [`FIXED_LOOK`] and is separate from the pin.
    ///
    /// A species covers several modelled trees that the renderer normally picks between from
    /// the position's appearance seed, which is why a conifer planted today may come up either
    /// pine or spruce. A brush that plants one named tree pins the choice here instead. The
    /// bias keeps the unpinned case at zero, so it costs no extra byte and reads the same as
    /// every plant authored before the pin existed.
    pub variant: u8,
}

/// Leaves the renderer to pick a mesh variant from the placement's appearance seed.
pub const VARIANT_FROM_SEED: u8 = 0;

/// Keeps the held point pick's uniform scale and derives its lean and tint from its yaw.
pub const FIXED_LOOK: u8 = 1 << 7;

/// The first bush variant that is a garden plant (`VEG-41`, `TreeSpecies.GARDEN_FIRST_VARIANT`):
/// the members of `godot/assets/models/vegetation/garden/garden.json`, after the flowers.
pub const GARDEN_FIRST_VARIANT: u8 = 21;

/// One garden plant's room, from its facts sidecar's `stem` and `crown` (`garden.json`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GardenMember {
    /// The member's name in `garden.json`.
    pub name: &'static str,
    /// The clearance disc around its stems: the stem cluster's spread plus one stem's radius,
    /// metres.
    pub clear_radius_m: f32,
    /// The least distance between two plants of the member: half its crown's wider width, metres.
    pub spacing_m: f32,
    /// A slot held for a member not imported yet (`garden.json`'s reserved entry): its room is
    /// zero, nothing plants it and the renderer draws nothing for it.
    pub reserved: bool,
}

/// The garden members in `garden.json`'s order: the converter's fixed slot order (`FAMILIES` in
/// `tools/prepare_garden_models.py`: `punaherukka`, `punaherukka_nuori`, `omenapuu_vanha`,
/// `omenapuu_kalteva`, `omenapuu_nuori`) up to the last member imported, a member not imported
/// yet holding its slot reserved, so a member's bush variant is `GARDEN_FIRST_VARIANT` plus its
/// slot whenever it arrives and no stored pin or saved plant moves. Mirrors
/// `TreeSpecies.GARDEN_MEMBERS` and the converter's list; the `garden_members_mirror_garden_json`
/// test checks them. Importing a member is the converter's run, its row here made real (or
/// appended) and its brush preset.
pub const GARDEN_MEMBERS: &[GardenMember] = &[
    // the mature red currant (round V41c): stems 0.0106 m, spread 0.1061 m; crown 1.4155 x 1.5009 m
    GardenMember {
        name: "punaherukka",
        clear_radius_m: 0.1167,
        spacing_m: 0.750_45,
        reserved: false,
    },
    // the young red currant (round V41c): stems 0.0081 m, spread 0.0835 m; crown 1.2339 x 1.1868 m
    GardenMember {
        name: "punaherukka_nuori",
        clear_radius_m: 0.0916,
        spacing_m: 0.616_95,
        reserved: false,
    },
    // the old apple tree (round V41c): one trunk of 0.2253 m, spread 0.2255 m; crown 5.2336 x
    // 5.3239 m
    GardenMember {
        name: "omenapuu_vanha",
        clear_radius_m: 0.4508,
        spacing_m: 2.661_95,
        reserved: false,
    },
    // the leaning apple tree (round V41c): one trunk of 0.2137 m, spread 0.2169 m; crown 5.0673 x
    // 4.9228 m, its centre 1.75 m off the trunk (the 15 degree lean): room and clearance stand on
    // the trunk, as for every member
    GardenMember {
        name: "omenapuu_kalteva",
        clear_radius_m: 0.4306,
        spacing_m: 2.533_65,
        reserved: false,
    },
    // the young apple tree (round V41c): one trunk of 0.13 m, spread 0.1301 m; crown 3.7544 x
    // 3.7364 m
    GardenMember {
        name: "omenapuu_nuori",
        clear_radius_m: 0.2601,
        spacing_m: 1.877_2,
        reserved: false,
    },
];

/// Mesh variants the renderer models for each species ordinal.
///
/// This mirrors `TreeSpecies.VARIANT_COUNTS` on the Godot side, which owns the meshes
/// themselves. Bush variants past the sixth are named landscape plants that only a brush pin
/// selects, the garden plants last. The simulation uses the counts to bound a pin.
pub const VARIANT_COUNTS: [u8; 4] =
    [12, 21, GARDEN_FIRST_VARIANT + GARDEN_MEMBERS.len() as u8, 12];

/// Variants the appearance seed chooses among (`TreeSpecies.SEED_VARIANT_COUNTS`). The rest are
/// planted only by a pin, so a new model never changes a plant that names none.
pub const SEED_VARIANT_COUNTS: [u8; 4] = [12, 12, 6, 6];

/// The grey alder's first broadleaf variant: one variant per model, up to the rowan's.
pub(crate) const ALDER_FIRST_VARIANT: u8 = SEED_VARIANT_COUNTS[1];

/// The rowan's first broadleaf variant: the many-stemmed yard tree, the single stem of a forest
/// edge and the young tree.
pub(crate) const ROWAN_FIRST_VARIANT: u8 = ALDER_FIRST_VARIANT + 3;

/// The standing dead tree's first broadleaf variant: a dead spruce with its twigs on, a stem
/// snapped low and an old bare pine.
pub(crate) const SNAG_FIRST_VARIANT: u8 = ROWAN_FIRST_VARIANT + 3;

/// The first rock variant that is a stump: a sawn one, a grey one and a rotten, mossed one.
pub(crate) const STUMP_FIRST_VARIANT: u8 = SEED_VARIANT_COUNTS[3];

/// The first rock variant that is a fallen trunk, lying along its yaw: an uprooted spruce, a
/// mossed old trunk and a short piece.
pub(crate) const TRUNK_FIRST_VARIANT: u8 = STUMP_FIRST_VARIANT + 3;

/// Whether a biased pin names a stump or a fallen trunk.
pub(crate) fn is_dead_wood(species: u8, variant: u8) -> bool {
    species == 3 && variant & !FIXED_LOOK > STUMP_FIRST_VARIANT
}

/// Whether a biased pin names a fallen trunk, whose record carries the ground's rise a metre
/// along it instead of a scale.
pub(crate) fn is_fallen_trunk(species: u8, variant: u8) -> bool {
    species == 3 && variant & !FIXED_LOOK > TRUNK_FIRST_VARIANT
}

/// The imported garden member a biased bush pin names, if any (a reserved slot names none).
pub fn garden_member(species: u8, variant: u8) -> Option<&'static GardenMember> {
    let index = (variant & !FIXED_LOOK).checked_sub(GARDEN_FIRST_VARIANT + 1)?;
    (species == 2)
        .then(|| GARDEN_MEMBERS.get(usize::from(index)))
        .flatten()
        .filter(|member| !member.reserved)
}

/// The biased bush pin of the garden member `name` and the member, when it is imported. O(members).
pub fn garden_variant(name: &str) -> Option<(u8, &'static GardenMember)> {
    let index = GARDEN_MEMBERS
        .iter()
        .position(|member| member.name == name && !member.reserved)?;
    Some((GARDEN_FIRST_VARIANT + 1 + index as u8, &GARDEN_MEMBERS[index]))
}

/// The tree kind represented by one canopy mesh variant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CanopyKind {
    /// Scots pine, including the young form.
    Pine,
    /// Norway spruce.
    Spruce,
    /// Birch.
    Birch,
    /// European aspen.
    Aspen,
    /// Grey alder.
    Alder,
    /// Rowan.
    Rowan,
    /// A tree that died standing.
    Snag,
}

// Full-level canopy AABB heights in metres, indexed by species, form, then model.
/// The Godot meshes own these heights. `vegetation_edit_test.gd` checks the mirror.
const CANOPY_MODEL_HEIGHTS_M: [[[f32; 3]; 2]; 2] = [
    [
        [21.26, 19.89, 9.55],  // Pine
        [21.10, 14.10, 12.60], // Spruce
    ],
    [
        [23.30, 21.35, 18.34], // Birch
        [22.27, 18.35, 19.51], // Aspen
    ],
];

// The grey alder's three models, then the rowan's and the dead tree's, mirrored and checked with the table above.
const NAMED_MODEL_HEIGHTS_M: [(CanopyKind, [f32; 3]); 3] = [
    (CanopyKind::Alder, [11.170_15, 9.644_999, 13.766_99]),
    (CanopyKind::Rowan, [7.922_395, 10.616_743, 7.028_541]),
    (CanopyKind::Snag, [16.500_2, 7.623_8, 13.502_2]),
];

/// Resolves a zero-based canopy variant to its full-level mesh height using `TreeSpecies.canopy_model`'s ordering.
pub(crate) fn canopy_model_height_m(species: usize, variant: usize) -> Option<f32> {
    canopy_model(species, variant).map(|(_, height)| height)
}

/// Resolves a zero-based canopy variant to its kind and full-level mesh height.
pub(crate) fn canopy_model(species: usize, variant: usize) -> Option<(CanopyKind, f32)> {
    let forms = CANOPY_MODEL_HEIGHTS_M.get(species)?;
    if variant >= usize::from(VARIANT_COUNTS[species]) {
        return None;
    }
    if let Some(model) = variant.checked_sub(usize::from(SEED_VARIANT_COUNTS[species])) {
        let (kind, heights) = NAMED_MODEL_HEIGHTS_M[model / 3];
        return Some((kind, heights[model % 3]));
    }
    let slot = variant % 3;
    let group = variant / 3;
    let (form, index) = if slot == 2 {
        (1, group)
    } else {
        (0, group * 2 + slot)
    };
    let kind = [
        [CanopyKind::Pine, CanopyKind::Spruce],
        [CanopyKind::Birch, CanopyKind::Aspen],
    ];
    Some((kind[species][form], forms[form][index % forms[form].len()]))
}

/// Whether a plant is one of the four retired ground forms (blueberry, lingonberry, grass, fern) or
/// an unpinned bush, which the removed Bush brush planted. The modelled floor replaced them: their
/// mesh slots stay, so later variants keep their numbers, and draw nothing.
pub fn retired_ground_form(species: u8, variant: u8) -> bool {
    species == 2 && variant & !FIXED_LOOK <= 4
}

/// Whether the variant byte carries a valid mesh pin for that species.
pub fn variant_in_range(species: u8, variant: u8) -> bool {
    VARIANT_COUNTS
        .get(species as usize)
        .is_some_and(|count| variant & !FIXED_LOOK <= *count)
}

/// An inclusive range of one layer's cells: the layer, its columns and its rows.
pub(crate) type CellRange = (VegetationLayer, (i32, i32), (i32, i32));

// One block covers 16x16 cells of a single layer, so a patch query tests a handful of blocks
// instead of one lookup per cell. Every insertion maintains it, a save load included, so the
// index cannot go stale. It is deliberately never pruned: it is a conservative superset, and a
// stale block only costs the per-cell lookups that were unconditional before.
const CELL_BLOCK_SHIFT: i32 = 4;

fn cell_block(cell: VegetationCell) -> (VegetationLayer, i32, i32) {
    (
        cell.layer,
        cell.x >> CELL_BLOCK_SHIFT,
        cell.z >> CELL_BLOCK_SHIFT,
    )
}

/// Prior contents of one edited cell, retained by an undo journal.
///
/// A cell that the generator still owns has no entry at all, so the journal stores an
/// `Option` of this and a `None` costs no heap allocation.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CellEdit {
    generated_removed: bool,
    added: Vec<AuthoredPlant>,
}

/// Player edits keyed by generator cell, using O(edits) storage rather than O(world).
///
/// A patch visits O(K) bounded candidates with one expected O(1) lookup per visited cell,
/// plus O(A) output work for its authored plants. No second spatial index is needed.
#[derive(Clone, Debug, Default)]
pub struct VegetationEdits {
    cells: HashMap<VegetationCell, CellEdit>,
    patch_generations: HashMap<i64, u64>,
    // The part of each patch generation that biome strokes made (`bump_patch_for_biome`): the
    // forest floor tracks those by the biome map's own generations, only where a stroke reached.
    biome_patch_generations: HashMap<i64, u64>,
    blocks: HashSet<(VegetationLayer, i32, i32)>,
    // Advances with every patch generation, so one comparison says whether any moved.
    epoch: u64,
    // The hedge modules each building's yard laid, by the yard's key (`YardKey`: its parcel or
    // its handle, and the build generation), so demolition removes exactly those and nothing a player drew.
    yard_hedges: BTreeMap<(u64, u32), Vec<(VegetationCell, AuthoredPlant)>>,
    // The plants each building's yard planting areas planted, keyed as `yard_hedges`.
    yard_planting: BTreeMap<(u64, u32), Vec<(VegetationCell, AuthoredPlant)>>,
    /// Authored plants the load that made this store left out ([`retired_ground_form`]). Runtime
    /// only: the player is told once.
    pub(crate) retired_on_load: usize,
}

impl VegetationEdits {
    /// Returns the revision of one packed render-patch key, or zero when untouched.
    pub fn patch_generation(&self, key: i64) -> u64 {
        self.patch_generations.get(&key).copied().unwrap_or(0)
    }

    /// Every patch revision that is not zero, as (packed key, generation), in no fixed order.
    /// `O(edited patches)`.
    pub(crate) fn patch_generations(&self) -> impl Iterator<Item = (i64, u64)> + '_ {
        self.patch_generations.iter().map(|(&key, &generation)| (key, generation))
    }

    /// The part of each patch revision that biome strokes made, as (packed key, count), for the
    /// patches a stroke reached. `O(stroked patches)`.
    pub(crate) fn biome_patch_generations(&self) -> impl Iterator<Item = (i64, u64)> + '_ {
        self.biome_patch_generations
            .iter()
            .map(|(&key, &count)| (key, count))
    }

    /// Advances whenever any patch generation does, and never otherwise.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Whether any edited cell of one layer falls in an inclusive cell range, in O(blocks).
    ///
    /// A false answer lets a query skip the per-cell lookups entirely, which is the whole
    /// per-cell cost of the untouched patches that make up nearly every query.
    pub(crate) fn any_in_cell_range(
        &self,
        layer: VegetationLayer,
        x: (i32, i32),
        z: (i32, i32),
    ) -> bool {
        if self.cells.is_empty() {
            return false;
        }
        ((z.0 >> CELL_BLOCK_SHIFT)..=(z.1 >> CELL_BLOCK_SHIFT)).any(|bz| {
            ((x.0 >> CELL_BLOCK_SHIFT)..=(x.1 >> CELL_BLOCK_SHIFT))
                .any(|bx| self.blocks.contains(&(layer, bx, bz)))
        })
    }

    /// The edited cells of the inclusive cell ranges, one per layer, with their blocks: inside
    /// those ranges [`Self::cell`] and [`Self::any_in_cell_range`] answer as here
    /// (`RENDER-32-D`, the vegetation snapshot). No revisions, epoch or yard bookkeeping.
    /// `O(blocks in the ranges + 256 lookups per edited block)`.
    pub(crate) fn window(&self, ranges: [CellRange; 2]) -> Self {
        let mut window = Self::default();
        if self.cells.is_empty() {
            return window;
        }
        for (layer, x, z) in ranges {
            for bz in (z.0 >> CELL_BLOCK_SHIFT)..=(z.1 >> CELL_BLOCK_SHIFT) {
                for bx in (x.0 >> CELL_BLOCK_SHIFT)..=(x.1 >> CELL_BLOCK_SHIFT) {
                    if !self.blocks.contains(&(layer, bx, bz)) {
                        continue;
                    }
                    window.blocks.insert((layer, bx, bz));
                    let side = 1 << CELL_BLOCK_SHIFT;
                    for cz in (bz << CELL_BLOCK_SHIFT)..(bz << CELL_BLOCK_SHIFT) + side {
                        for cx in (bx << CELL_BLOCK_SHIFT)..(bx << CELL_BLOCK_SHIFT) + side {
                            let cell = VegetationCell { layer, x: cx, z: cz };
                            if let Some(edit) = self.cells.get(&cell) {
                                window.cells.insert(cell, edit.clone());
                            }
                        }
                    }
                }
            }
        }
        window
    }

    /// Borrows a cell delta with one expected O(1) lookup, without allocating.
    pub(crate) fn cell(&self, cell: VegetationCell) -> (bool, &[AuthoredPlant]) {
        self.cells.get(&cell).map_or((false, &[]), |edit| {
            (edit.generated_removed, edit.added.as_slice())
        })
    }

    /// Reserves batch capacity before committing edits and touched patch revisions.
    pub(crate) fn reserve(&mut self, cells: usize, patches: usize) {
        self.cells.reserve(cells);
        self.blocks.reserve(cells);
        self.patch_generations.reserve(patches);
    }

    /// Advances one vegetation revision without changing any terrain payload.
    pub(crate) fn bump_patch(&mut self, key: i64) {
        let generation = self.patch_generations.entry(key).or_default();
        *generation = generation.wrapping_add(1);
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// [`Self::bump_patch`] for a biome stroke or its undo, counted apart as well, so a reader
    /// that follows the biome map's generations can leave these out.
    pub(crate) fn bump_patch_for_biome(&mut self, key: i64) {
        self.bump_patch(key);
        let count = self.biome_patch_generations.entry(key).or_default();
        *count = count.wrapping_add(1);
    }

    /// Sets a generated-cell tombstone, pruning a restored cell with no additions.
    pub(crate) fn set_removed(&mut self, cell: VegetationCell, removed: bool) {
        if removed {
            self.cells.entry(cell).or_default().generated_removed = true;
            self.blocks.insert(cell_block(cell));
        } else if let Some(edit) = self.cells.get_mut(&cell) {
            edit.generated_removed = false;
            if edit.added.is_empty() {
                self.cells.remove(&cell);
            }
        }
    }

    // Persistent allocation happens only when committing an actual authored edit, never
    // while evaluating generator cells. The mandatory per-cell Vec retains insertion order.
    /// Commits one validated authored placement in its owning cell, preserving order.
    pub(crate) fn add(&mut self, cell: VegetationCell, plant: AuthoredPlant) {
        self.cells.entry(cell).or_default().added.push(plant);
        self.blocks.insert(cell_block(cell));
    }

    /// Removes matching authored plants and advances the patch keys returned by the predicate.
    pub(crate) fn remove_added(
        &mut self,
        cell: VegetationCell,
        mut remove: impl FnMut(&AuthoredPlant) -> Option<i64>,
    ) -> usize {
        let Some(edit) = self.cells.get_mut(&cell) else {
            return 0;
        };
        let before = edit.added.len();
        edit.added.retain(|plant| {
            if let Some(key) = remove(plant) {
                let generation = self.patch_generations.entry(key).or_default();
                *generation = generation.wrapping_add(1);
                self.epoch = self.epoch.wrapping_add(1);
                false
            } else {
                true
            }
        });
        let removed = before - edit.added.len();
        if !edit.generated_removed && edit.added.is_empty() {
            self.cells.remove(&cell);
        }
        removed
    }

    /// Clones one cell's whole delta so an edit can be reversed, or `None` when untouched.
    pub(crate) fn snapshot_cell(&self, cell: VegetationCell) -> Option<CellEdit> {
        self.cells
            .get(&cell)
            .filter(|edit| edit.generated_removed || !edit.added.is_empty())
            .cloned()
    }

    /// Puts one cell back to a snapshot taken before an edit, in expected O(1).
    ///
    /// The block index is a conservative superset and is never pruned, so a restore that
    /// empties a cell leaves its block entry standing exactly as a removal does.
    pub(crate) fn restore_cell(&mut self, cell: VegetationCell, prior: Option<CellEdit>) {
        match prior {
            Some(edit) => {
                self.cells.insert(cell, edit);
                self.blocks.insert(cell_block(cell));
            }
            None => {
                self.cells.remove(&cell);
            }
        }
    }

    /// Records the hedge modules a building's yard laid, under its yard's key (`YardKey`).
    pub(crate) fn record_yard_hedge(
        &mut self,
        key: (u64, u32),
        modules: Vec<(VegetationCell, AuthoredPlant)>,
    ) {
        if !modules.is_empty() {
            self.yard_hedges.entry(key).or_default().extend(modules);
        }
    }

    /// Forgets a yard's record and returns the modules it laid. O(log Y) in recorded yards.
    pub(crate) fn take_yard_hedge(
        &mut self,
        key: (u64, u32),
    ) -> Option<Vec<(VegetationCell, AuthoredPlant)>> {
        self.yard_hedges.remove(&key)
    }

    /// Every yard record in key order, for saving.
    pub(crate) fn yard_hedges(
        &self,
    ) -> impl Iterator<Item = (&(u64, u32), &Vec<(VegetationCell, AuthoredPlant)>)> {
        self.yard_hedges.iter()
    }

    /// What the yard of `key` laid: its hedge's modules and its planting areas' plants, as
    /// recorded. O(log yards).
    pub(crate) fn yard_record(
        &self,
        key: (u64, u32),
    ) -> [Option<&Vec<(VegetationCell, AuthoredPlant)>>; 2] {
        [self.yard_hedges.get(&key), self.yard_planting.get(&key)]
    }

    /// Records the plants a building's yard planting areas planted, keyed as its hedge.
    pub(crate) fn record_yard_planting(
        &mut self,
        key: (u64, u32),
        plants: Vec<(VegetationCell, AuthoredPlant)>,
    ) {
        if !plants.is_empty() {
            self.yard_planting.entry(key).or_default().extend(plants);
        }
    }

    /// Forgets a yard's planting record and returns what it planted. O(log Y) in recorded yards.
    pub(crate) fn take_yard_planting(
        &mut self,
        key: (u64, u32),
    ) -> Option<Vec<(VegetationCell, AuthoredPlant)>> {
        self.yard_planting.remove(&key)
    }

    /// Every yard planting record in key order, for saving.
    pub(crate) fn yard_planting(
        &self,
    ) -> impl Iterator<Item = (&(u64, u32), &Vec<(VegetationCell, AuthoredPlant)>)> {
        self.yard_planting.iter()
    }

    // Sorting is confined to save time; query and edit paths never scan the whole store.
    /// Returns save-order keys in O(E log E); never used by local queries or editing.
    pub(crate) fn sorted_cells(&self) -> Vec<VegetationCell> {
        let mut cells: Vec<_> = self.cells.keys().copied().collect();
        cells.sort_unstable_by_key(|cell| (cell.layer, cell.z, cell.x));
        cells
    }

    #[cfg(test)]
    /// Returns the number of edited cells for sparse-store regressions.
    pub(crate) fn len(&self) -> usize {
        self.cells.len()
    }
}

/// Packs signed render-patch coordinates without losing either coordinate's bits.
pub(crate) fn pack_patch_key(x: i32, z: i32) -> i64 {
    (i64::from(x) << 32) | i64::from(z as u32)
}

#[cfg(test)]
mod garden_tests {
    use super::*;

    // `VEG-41`: the garden members here are garden.json's, in its order, with the room its
    // sidecar facts give them; and every pin that existed before the garden plants still names
    // the same mesh (the bush variants only grew at their end).
    #[test]
    fn garden_members_mirror_garden_json() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../godot/assets/models/vegetation/garden/garden.json");
        let document: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let members = document["members"].as_array().unwrap();
        assert_eq!(members.len(), GARDEN_MEMBERS.len());
        for (json, member) in members.iter().zip(GARDEN_MEMBERS) {
            assert_eq!(json["name"].as_str(), Some(member.name));
            // a reserved slot holds a member not imported yet: no room, never planted
            assert_eq!(json["reserved"].as_bool() == Some(true), member.reserved, "{}", member.name);
            if member.reserved {
                assert_eq!(garden_variant(member.name), None);
                continue;
            }
            assert_eq!(garden_variant(member.name).map(|(_, m)| m), Some(member));
            let stem = &json["stem"];
            let clear = stem["spread_radius_m"].as_f64().unwrap() + stem["radius_m"].as_f64().unwrap();
            assert!((f64::from(member.clear_radius_m) - clear).abs() < 1e-3, "{}", member.name);
            let crown = &json["crown"];
            let width = crown["width_x_m"].as_f64().unwrap().max(crown["width_z_m"].as_f64().unwrap());
            assert!((f64::from(member.spacing_m) - width * 0.5).abs() < 1e-3, "{}", member.name);
        }
        assert_eq!(VARIANT_COUNTS[2], GARDEN_FIRST_VARIANT + GARDEN_MEMBERS.len() as u8);
        assert_eq!(garden_member(2, GARDEN_FIRST_VARIANT), None, "the last flower is no garden plant");
        // the fixed slots (round V41c): the currants first, mature then young, then the apple
        // trees, old, leaning and young; every slot imported
        let slots: Vec<&str> = GARDEN_MEMBERS.iter().map(|m| m.name).collect();
        assert_eq!(slots, ["punaherukka", "punaherukka_nuori", "omenapuu_vanha", "omenapuu_kalteva", "omenapuu_nuori"]);
        assert_eq!(garden_member(2, GARDEN_FIRST_VARIANT + 2).map(|m| m.name), Some("punaherukka_nuori"));
    }
}

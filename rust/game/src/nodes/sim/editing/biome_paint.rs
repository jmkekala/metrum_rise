// SPDX-License-Identifier: GPL-3.0-or-later

//! The biome brush (`VEG-53`): a player paints the biome map's classes in a disc, over whatever
//! the rules or the open data gave.
//!
//! A stamp writes every sample whose position lies in the disc, except water: the resolved map
//! the save stores, and the authored layer flagged [`BIOME_PAINTED`], which a world-definition
//! save writes back and which wins over the shore band and the open data when the world is
//! resolved again. The trees of the touched vegetation patches regrow with the new class.
//!
//! The map's revision, which cached products key on, moves once a stroke: when the stroke ends
//! ([`SimCore::end_biome_stroke_internal`]), when another stroke's stamp arrives, or before an
//! undo or a save. Inside a stroke every stamp advances the map's edit generation and the
//! generations of the storage chunks it wrote, which the live views key on. One undo entry
//! holds the whole stroke. A stamp rebuilds the exposed bedrock its classes reach
//! ([`SimCore::rebuild_bedrock_over`], `VEG-48`). Cost: O(samples in the disc) a stamp, at most 257 x 257 at the
//! 256 m bound on a 2 m world.

use crate::nodes::sim::core::{SimCore, SimulationRuntimeSnapshot, SimulationSnapshot};
use crate::simulation::biome::{
    BIOME_PAINTED, Biome, ROCK_ADD, ROCK_ERASE, bedrock, rock_bits, valid_source, with_rock,
};
use godot::prelude::Vector2;
use std::collections::HashMap;
use std::sync::Arc;

/// Largest brush radius, in metres.
pub(crate) const MAX_BIOME_BRUSH_RADIUS_M: f32 = 256.0;

/// Why a stamp painted nothing. Codes are the bridge's wire contract with the tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BiomePaintRefusal {
    /// The class cannot be painted (water, or an id no class has).
    Class = 1,
    /// The disc misses the world, or its centre or radius is not a number in range.
    OutsideWorld = 2,
    /// Every sample in the disc is water, which the brush never changes.
    Water = 3,
}

/// What one stamp did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BiomeStamp {
    /// Samples whose resolved class changed.
    pub changed: usize,
    /// The samples written, as world bounds `[min_x, min_z, max_x, max_z]`; `None` when no class
    /// changed.
    pub bounds: Option<[f32; 4]>,
}

/// The inverse of one biome stroke: each sample's resolved class and stored authored byte as
/// they stood before the stroke. O(samples the stroke wrote).
#[derive(Debug, Default)]
pub(crate) struct BiomeEditUndo {
    stroke: u64,
    // Keyed by sample so a dragged stroke merges in expected O(1) a sample and the first state
    // recorded, the one the stroke started from, wins.
    samples: HashMap<(u32, u32), (u8, u8)>,
    // World bounds of the written samples, `[min_x, min_z, max_x, max_z]`.
    bounds: Option<[f32; 4]>,
}

impl BiomeEditUndo {
    fn for_stroke(stroke: u64) -> Self {
        Self {
            stroke,
            ..Self::default()
        }
    }

    // Whether a stamp of `stroke` folds into this entry. Zero is a standalone stamp.
    fn accepts(&self, stroke: u64) -> bool {
        stroke != 0 && self.stroke == stroke
    }

    fn merge(&mut self, other: BiomeEditUndo) {
        for (sample, prior) in other.samples {
            self.samples.entry(sample).or_insert(prior);
        }
        self.bounds = union(self.bounds, other.bounds);
    }

    /// Whether the stroke wrote nothing.
    pub(crate) fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

fn union(a: Option<[f32; 4]>, b: Option<[f32; 4]>) -> Option<[f32; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]),
        (a, None) => a,
        (None, b) => b,
    }
}

impl SimCore {
    /// Paints `class` on every non-water sample within `radius` of `pos`, folding the stamp into
    /// the undo entry of `stroke` (zero: a standalone stamp, whose revision moves at once).
    /// O(samples in the disc).
    pub(crate) fn paint_biome_internal(
        &mut self,
        pos: Vector2,
        radius: f32,
        class: u8,
        stroke: u64,
    ) -> Result<BiomeStamp, BiomePaintRefusal> {
        let rock = matches!(class, ROCK_ADD | ROCK_ERASE);
        if !rock && Biome::from_id(class).is_none_or(|id| id == Biome::Water) {
            return Err(BiomePaintRefusal::Class);
        }
        if !pos.is_finite() || !(radius > 0.0 && radius <= MAX_BIOME_BRUSH_RADIUS_M) {
            return Err(BiomePaintRefusal::OutsideWorld);
        }
        if self.open_biome_stroke.is_some_and(|open| open != stroke) {
            self.end_biome_stroke_internal();
        }
        let map = Arc::clone(&self.biome_map);
        let (xs, zs) = map
            .sample_range((pos.x, pos.y), radius)
            .ok_or(BiomePaintRefusal::OutsideWorld)?;
        let mut undo = BiomeEditUndo::for_stroke(stroke);
        let mut writes = Vec::new();
        let (mut land, mut stamp) = (0usize, BiomeStamp::default());
        for z in zs {
            for x in xs.clone() {
                let (wx, wz) = map.sample_position(x, z);
                if (wx - pos.x).powi(2) + (wz - pos.y).powi(2) > radius * radius {
                    continue;
                }
                let old = map.class_at_sample(x, z);
                if old == Biome::Water {
                    continue;
                }
                land += 1;
                let stored = self.authored_biomes.stored(x, z);
                let previous = map.packed_at(x, z);
                let (id, painted) = if rock {
                    (old as u8 | class, with_rock(stored, class))
                } else {
                    let id = class | rock_bits(previous);
                    (id, id | BIOME_PAINTED)
                };
                if previous == id && stored == painted {
                    continue;
                }
                undo.samples
                    .entry((x as u32, z as u32))
                    .or_insert((previous, stored));
                self.authored_biomes.set_stored(x, z, painted);
                if previous != id {
                    writes.push((x, z, id));
                    stamp.bounds = union(stamp.bounds, Some([wx, wz, wx, wz]));
                }
            }
        }
        if land == 0 {
            return Err(BiomePaintRefusal::Water);
        }
        stamp.changed = writes.len();
        undo.bounds = stamp.bounds;
        // Let go of the read handle first: held, it made every stamp copy the map below.
        drop(map);
        if !writes.is_empty() {
            Arc::make_mut(&mut self.biome_map).write_samples(&writes);
            self.open_biome_stroke = Some(stroke);
            self.invalidate_biome_vegetation(stamp.bounds);
            self.rebuild_bedrock_for(&writes);
        }
        self.push_biome_undo(undo);
        if stroke == 0 {
            self.end_biome_stroke_internal();
        }
        Ok(stamp)
    }

    /// Ends the open biome stroke: moves the map's revision once when the stroke changed a class.
    /// Returns whether it did. O(1) apart from the map's copy-on-write when it is shared.
    pub(crate) fn end_biome_stroke_internal(&mut self) -> bool {
        if self.open_biome_stroke.take().is_none() {
            return false;
        }
        Arc::make_mut(&mut self.biome_map).advance_revision();
        true
    }

    /// Restores a biome stroke's samples (undo): the resolved classes and the authored bytes as
    /// they stood before it, moving the revision once. O(samples the stroke wrote).
    pub(crate) fn restore_biome_edit(&mut self, undo: BiomeEditUndo) {
        self.end_biome_stroke_internal();
        let mut samples: Vec<_> = undo.samples.into_iter().collect();
        // Sorted so the chunk runs and the map's edits do not depend on hash order.
        samples.sort_unstable_by_key(|&((x, z), _)| (z, x));
        let mut writes = Vec::with_capacity(samples.len());
        for &((x, z), (class, stored)) in &samples {
            let (x, z) = (x as usize, z as usize);
            debug_assert!(valid_source(stored));
            self.authored_biomes.set_stored(x, z, stored);
            if self.biome_map.packed_at(x, z) != class {
                writes.push((x, z, class));
            }
        }
        if writes.is_empty() {
            return;
        }
        Arc::make_mut(&mut self.biome_map).write_samples(&writes);
        self.invalidate_biome_vegetation(undo.bounds);
        self.rebuild_bedrock_for(&writes);
        Arc::make_mut(&mut self.biome_map).advance_revision();
    }

    // The exposed bedrock the written samples' classes reach.
    fn rebuild_bedrock_for(&mut self, writes: &[(usize, usize, u8)]) {
        let (mut xs, mut zs) = ((usize::MAX, 0), (usize::MAX, 0));
        for &(x, z, _) in writes {
            xs = (xs.0.min(x), xs.1.max(x));
            zs = (zs.0.min(z), zs.1.max(z));
        }
        if !writes.is_empty() {
            self.rebuild_bedrock_over(xs, zs);
        }
    }

    /// Rebuilds the exposed bedrock (`VEG-48`) that a change of terrain, water or classes over
    /// the samples `x0..=x1` x `z0..=z1` reached, from the current inputs, and regrows the trees
    /// over every sample whose exposure changed. Returns whether one did; the caller moves the
    /// map's revision. O(the rectangle grown by twice the exposure's reach), so the live map
    /// always equals what a load derives from the same terrain, water and classes.
    pub(in crate::nodes::sim) fn rebuild_bedrock_over(
        &mut self,
        xs: (usize, usize),
        zs: (usize, usize),
    ) -> bool {
        let changed = bedrock::rebuild_around(
            Arc::make_mut(&mut self.biome_map),
            &self.heightmap,
            &self.watermap,
            self.vegetation.config.seed,
            xs,
            zs,
        );
        self.invalidate_biome_vegetation(changed);
        changed.is_some()
    }

    // One undo entry a stroke, as the vegetation brush folds its stamps.
    fn push_biome_undo(&mut self, journal: BiomeEditUndo) {
        if journal.is_empty() {
            return;
        }
        if let Some(SimulationSnapshot {
            runtime: Some(SimulationRuntimeSnapshot::BiomeEdit(open)),
            ..
        }) = self.undo_stack.back_mut()
            && open.accepts(journal.stroke)
        {
            open.merge(journal);
            return;
        }
        self.push_undo_snapshot(SimulationSnapshot {
            roadbed: None,
            graded: None,
            terrain: None,
            water: None,
            trans_graph: None,
            runtime: Some(SimulationRuntimeSnapshot::BiomeEdit(journal)),
            group: 0,
            charged: 0.0,
            taken: Default::default(),
        });
    }

    // The trees of the vegetation patches over the written samples regrow: a class reaches one
    // sample past itself through `biome_at`'s blend.
    fn invalidate_biome_vegetation(&mut self, bounds: Option<[f32; 4]>) {
        let Some([min_x, min_z, max_x, max_z]) = bounds else {
            return;
        };
        // A beach's sand carries on past the samples written (`VEG-58`).
        let reach = self.biome_map.cell_m().max(crate::simulation::biome::beach::REACH_M);
        // Counted as the biome's, so the forest floor's ground check leaves them to its biome
        // check, which rebuilds only the chunks the stroke reached (`VEG-53`).
        for key in self.vegetation_patches_over((
            Vector2::new(min_x - reach, min_z - reach),
            Vector2::new(max_x + reach, max_z + reach),
        )) {
            self.vegetation_edits.bump_patch_for_biome(key);
        }
    }
}

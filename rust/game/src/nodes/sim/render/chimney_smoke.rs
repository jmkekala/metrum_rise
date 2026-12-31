// SPDX-License-Identifier: GPL-3.0-or-later

//! Which chimneys smoke (`CIV-07`, `docs/economy.md` "Chimney smoke"): one packed buffer a 512 m
//! building chunk, an instance for each chimney that can smoke. A render consumer, never saved:
//! nothing of the simulation reads it, and it reads the buildings only.
//!
//! **A row** ([`STRIDE`] = 16 floats, a `MultiMesh` instance with custom data): a row-major 3 x 4
//! transform, the opening's width as its scale and the middle of the opening as its origin, then
//! the strength (0 to 1), the tone (0 white steam to 1 black), the seed (0 to under 1) and the
//! kind ([`WORKS`], [`HOME`], [`SMALL`], [`GREAT`]). The works' plumes, [`WORKS`] and [`GREAT`],
//! stand first: they are drawn with a longer mesh and from further away.
//!
//! **Cost**, for a chunk of `b` buildings with `c` chimneys:
//! - a frame in which nothing changed: O(1), no allocation;
//! - a building placed, finished, deserted, changed or removed: its chunk again, O(b + c), found
//!   from the allocator's change logs in O(changes);
//! - a change that names no building (a load, a road edit, an asset refresh): every chunk again
//!   in parallel, O(all buildings), and only the buffers that differ are handed over;
//! - the day's turn: one chunk a frame is looked at, O(its buildings with a chimney), and built
//!   again only if one of them came to be lived in or empty, or worked more or less than drawn.

use crate::assets::asset::{ChimneyKind, MeshPart};
use crate::nodes::sim::render::building_lod::pack_transform;
use crate::nodes::sim::render::building_lod::spatial::placed_part;
use crate::nodes::sim::render::building_lod::window_lighting::mix;
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::economy::definitions::{
    EconomyProfileRuntime, RuntimeEconomyCatalog, load_runtime_economy_catalog,
};
use crate::simulation::network::graph::RegionGraph;
use glam::{Mat4, Vec3};
use godot::prelude::Vector3;
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap, VecDeque};

/// Floats an instance.
pub(crate) const STRIDE: usize = 16;
/// Kind: a works' plume, by yesterday's work, round the clock.
pub(crate) const WORKS: f32 = 0.0;
/// Kind: a lived-in home's thin smoke, at the hours of [`home_smokes`].
pub(crate) const HOME: f32 = 1.0;
/// Kind: the thin smoke of a workplace that gives off none by its profile, round the clock.
pub(crate) const SMALL: f32 = 2.0;
/// Kind: the plume of a works whose profile states a `smoke` of [`GREAT_SMOKE`] or more.
pub(crate) const GREAT: f32 = 3.0;

// The `smoke` of a profile, 0 to 100, from which its works has a power plant's plume.
const GREAT_SMOKE: f32 = 60.0;
// The strength and tone of a home's and a small workplace's smoke; its kind makes it thin.
const THIN_STRENGTH: f32 = 1.0;
const THIN_TONE: f32 = 0.12;

/// A home smokes one day in this many.
pub(crate) const HOME_DAYS: u32 = 3;
/// The hours of such a day in which it does, from and to: the morning's and the evening's.
pub(crate) const HOME_HOURS: [[f32; 2]; 2] = [[6.0, 9.0], [17.0, 23.0]];

// The seed keeps this many bits, so that it is the same number in the 16-bit floats that the
// Compatibility renderer packs custom data into, and a home has the same days there.
const SEED_BITS: u32 = 11;
// Chunks built on the calling thread; more go to the pool.
const SERIAL_CHUNKS: usize = 4;

type ChunkKey = (i32, i32);

/// Whether the home chimney with `seed` smokes on `day` at `hour`. The shader decides this for
/// every puff from the row's seed and the day clock; this is the rule it follows, and
/// [`HOME_DAYS`] and [`HOME_HOURS`] are the numbers it is given.
pub(crate) fn home_smokes(seed: f32, day: u32, hour: f32) -> bool {
    let own_day = (seed * HOME_DAYS as f32) as u32;
    day % HOME_DAYS == own_day
        && HOME_HOURS.iter().any(|&[from, to]| (from..to).contains(&hour))
}

// The seed of the chimney `number` of a building, counted over all its parts: from what the
// building keeps through a save, a neighbour's removal and a change of level.
fn seed(building: &Building, number: u64) -> f32 {
    let bits = mix(building.appearance_key() ^ mix(number ^ 0x6368696d6e657973));
    (bits >> (64 - SEED_BITS)) as f32 / (1_u32 << SEED_BITS) as f32
}

// Strength, tone and kind.
type Plume = [f32; 3];

// The tone and kind of the plumes of a works of `profile`; `None` when it states no smoke.
fn works_plume(profile: &EconomyProfileRuntime) -> Option<[f32; 2]> {
    let kind = if profile.smoke?.strength >= GREAT_SMOKE { GREAT } else { WORKS };
    Some([profile.smoke_tone, kind])
}

// What rises from a chimney of `kind` on `building`, whose profile gives `works` ([`works_plume`]).
// O(1).
fn plume(building: &Building, works: Option<[f32; 2]>, kind: ChimneyKind) -> Option<Plume> {
    if building.broken || building.is_deserted || building.is_under_construction() {
        return None;
    }
    let worked = building.recent_activity;
    match (kind, works) {
        (ChimneyKind::Vent, _) => None,
        (ChimneyKind::House, _) if building.occupancy > 0 => Some([THIN_STRENGTH, THIN_TONE, HOME]),
        (ChimneyKind::Factory, Some([tone, size])) => (worked > 0.0).then_some([worked, tone, size]),
        _ => (worked > 0.0).then_some([THIN_STRENGTH, THIN_TONE, SMALL]),
    }
}

// Whether a chimney of the part can ever smoke.
fn has_flue(part: &MeshPart) -> bool {
    part.chimneys.iter().any(|chimney| chimney.kind != ChimneyKind::Vent)
}

// A building with a chimney that can smoke, and what of it was drawn that the day's turn moves.
struct Member {
    building: usize,
    lived_in: bool,
    worked: f32,
}

impl Member {
    fn is_current(&self, allocator: &BuildingAllocator) -> bool {
        let building = &allocator.buildings[self.building];
        self.lived_in == (building.occupancy > 0) && self.worked == building.recent_activity
    }
}

/// One chunk's smoke.
#[derive(Default)]
pub(crate) struct ChunkSmoke {
    members: Vec<Member>,
    /// [`STRIDE`] floats an instance, the works' plumes first.
    pub(crate) rows: Vec<f32>,
    /// How many of them are works' plumes ([`WORKS`] and [`GREAT`]).
    pub(crate) works: usize,
    // Whether the day's turn still has to look at it.
    queued: bool,
}

// What moves with the buildings: the world, the registry and the allocator's two revisions.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    world: u64,
    assets: u64,
    buildings: u64,
    looks: u64,
}

/// The smoking chimneys of the world by building chunk, and which chunks the renderer has not
/// taken yet.
#[derive(Default)]
pub(crate) struct ChimneySmoke {
    key: Option<Key>,
    day: Option<u32>,
    // The chunks with a chimney that can smoke, and the chunk of each building that has one.
    chunks: HashMap<ChunkKey, ChunkSmoke>,
    filed: HashMap<usize, ChunkKey>,
    // The chunks the day's turn has still to look at, the longest waiting first.
    turn: VecDeque<ChunkKey>,
    changed: BTreeSet<ChunkKey>,
    // Reused storage.
    dirty: Vec<ChunkKey>,
    named: [Vec<usize>; 2],
    /// Chunks built and chunks looked at on a day's turn, for the tests.
    #[cfg(test)]
    pub(crate) work: [usize; 2],
}

impl ChimneySmoke {
    /// Follows the buildings of world `world` on `day`; whether the renderer has chunks to take
    /// ([`Self::changed`]). Called once a frame, with the building chunk index ready
    /// (`SimCore::prepare_site_queries`). See the module for its cost.
    pub(crate) fn update(&mut self, allocator: &BuildingAllocator, world: u64, day: u32) -> bool {
        let key = Key {
            world,
            assets: allocator.registry.revision(),
            buildings: allocator.building_ref_revision(),
            looks: allocator.building_visual_revision,
        };
        if self.day.replace(day) != Some(day) {
            self.queue_turn();
        }
        if self.key != Some(key) {
            self.mark(allocator, key);
            let dirty = std::mem::take(&mut self.dirty);
            self.build(allocator, &dirty);
            self.dirty = dirty;
        }
        self.look_at_next(allocator);
        !self.changed.is_empty()
    }

    /// The chunks that changed since [`Self::acknowledge`], in key order; `None` for one that
    /// holds no smoke any more.
    pub(crate) fn changed(&self) -> impl Iterator<Item = (ChunkKey, Option<&ChunkSmoke>)> {
        self.changed.iter().map(|key| {
            let chunk = self.chunks.get(key).filter(|chunk| !chunk.rows.is_empty());
            (*key, chunk)
        })
    }

    /// The renderer took every changed chunk.
    pub(crate) fn acknowledge(&mut self) {
        self.changed.clear();
    }

    // Every chunk waits for its look, behind those that still wait from the day before.
    // O(chunks log chunks), once a day.
    fn queue_turn(&mut self) {
        let first = self.turn.len();
        for (key, chunk) in &mut self.chunks {
            if !std::mem::replace(&mut chunk.queued, true) {
                self.turn.push_back(*key);
            }
        }
        self.turn.make_contiguous()[first..].sort_unstable();
    }

    // Lists in `dirty` the chunks whose buildings changed since the last key, each once: where
    // each named building stood and where it stands.
    fn mark(&mut self, allocator: &BuildingAllocator, key: Key) {
        let [rows, looks] = &mut self.named;
        let known = self.key.replace(key).is_some_and(|last| {
            (last.world, last.assets) == (key.world, key.assets)
                && allocator.building_changes_since(last.buildings, rows)
                && allocator.visual_changes_since(last.looks, looks)
        });
        self.dirty.clear();
        if known {
            for index in rows.iter().chain(looks.iter()) {
                self.dirty.extend(self.filed.get(index));
                self.dirty.extend(allocator.buildings.get(*index).and_then(|building| {
                    let entry = allocator.registry.get(&building.asset_id)?;
                    let at = Vector3::new(building.center_x, 0.0, building.center_y);
                    (entry.manifest.mesh_parts.iter().any(has_flue))
                        .then(|| RegionGraph::get_chunk_coords(at))
                }));
            }
        } else {
            // All are built from today's buildings now: the day's turn has nothing left.
            self.turn.clear();
            for chunk in self.chunks.values_mut() {
                chunk.queued = false;
            }
            self.dirty.extend(self.chunks.keys());
            self.dirty.extend(allocator.building_chunks.keys());
        }
        self.dirty.sort_unstable();
        self.dirty.dedup();
    }

    // Builds the chunks `keys` again and notes those whose rows differ from the ones held.
    fn build(&mut self, allocator: &BuildingAllocator, keys: &[ChunkKey]) {
        if keys.is_empty() {
            return;
        }
        // The shared catalog; `None` only if it is invalid, which the simulation reports.
        let catalog = load_runtime_economy_catalog().ok();
        let gather = |&key: &ChunkKey| gather(allocator, catalog.as_deref(), key);
        let built: Vec<ChunkSmoke> = if keys.len() > SERIAL_CHUNKS {
            crate::thread_pools::install(|| keys.par_iter().map(gather).collect())
        } else {
            keys.iter().map(gather).collect()
        };
        #[cfg(test)]
        {
            self.work[0] += keys.len();
        }
        // Every old filing goes before a new one comes: a building may have changed chunks.
        for member in keys.iter().filter_map(|key| self.chunks.get(key)).flat_map(|c| &c.members) {
            self.filed.remove(&member.building);
        }
        for (&key, mut chunk) in keys.iter().zip(built) {
            let old = self.chunks.remove(&key).unwrap_or_default();
            if old.rows != chunk.rows {
                self.changed.insert(key);
            }
            if chunk.members.is_empty() {
                continue;
            }
            chunk.queued = old.queued;
            self.filed.extend(chunk.members.iter().map(|member| (member.building, key)));
            self.chunks.insert(key, chunk);
        }
    }

    // The day's turn: one chunk a frame, built again only when what it was drawn from moved.
    fn look_at_next(&mut self, allocator: &BuildingAllocator) {
        // A chunk that lost its last chimney since it was queued is no look.
        while let Some(key) = self.turn.pop_front() {
            let Some(chunk) = self.chunks.get_mut(&key) else {
                continue;
            };
            chunk.queued = false;
            #[cfg(test)]
            {
                self.work[1] += 1;
            }
            if !chunk.members.iter().all(|member| member.is_current(allocator)) {
                self.build(allocator, &[key]);
            }
            return;
        }
    }
}

// The smoke of chunk `key` from its buildings as they are, in index order. O(b + c).
fn gather(
    allocator: &BuildingAllocator,
    catalog: Option<&RuntimeEconomyCatalog>,
    key: ChunkKey,
) -> ChunkSmoke {
    let mut chunk = ChunkSmoke::default();
    let mut thin = Vec::new();
    for &index in allocator.building_chunks.get(&key).into_iter().flatten() {
        let building = &allocator.buildings[index];
        let Some(entry) = allocator.registry.get(&building.asset_id) else {
            continue;
        };
        if !entry.manifest.mesh_parts.iter().any(has_flue) {
            continue;
        }
        chunk.members.push(Member {
            building: index,
            lived_in: building.occupancy > 0,
            worked: building.recent_activity,
        });
        let works = catalog
            .and_then(|catalog| catalog.profile_by_runtime_id(building.economy_profile_runtime_id))
            .and_then(works_plume);
        let mut number = 0;
        for (part_index, part) in entry.manifest.mesh_parts.iter().enumerate() {
            if part.chimneys.is_empty() {
                continue;
            }
            let placed = placed_part(allocator, index, entry, part_index);
            for chimney in &part.chimneys {
                let seed = seed(building, number);
                number += 1;
                let Some([strength, tone, kind]) = plume(building, works, chimney.kind) else {
                    continue;
                };
                let top = placed.transform_point3(Vec3::from_array(chimney.top));
                let width = chimney.width_m * placed.y_axis.y;
                let rows = if [WORKS, GREAT].contains(&kind) { &mut chunk.rows } else { &mut thin };
                rows.extend(pack_transform(
                    Mat4::from_translation(top) * Mat4::from_scale(Vec3::splat(width)),
                ));
                rows.extend([strength, tone, seed, kind]);
            }
        }
    }
    chunk.works = chunk.rows.len() / STRIDE;
    chunk.rows.append(&mut thin);
    chunk
}

#[cfg(test)]
mod tests;

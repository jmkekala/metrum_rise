// SPDX-License-Identifier: GPL-3.0-or-later

//! What a road, terrain or water edit changed and the scripts draw at once (`RENDER-51` step 2,
//! `docs/terrain.md` "Streaming core").
//!
//! A batch is taken, drawn whole in one frame if it is still current then, and acknowledged. While
//! the network is dirty the batch is the roads with the ground under them, for `NetworkRenderer`;
//! else the ground alone, for `terrain.gd`, which gets every batch in a scene without roads (the
//! world editor). An acknowledgement that finds the core busy waits here and is repeated in the
//! payloads' frame ([`PatchPayloads::frame`]); no batch is given meanwhile. The water on the ground
//! of an acknowledged batch is drawn anew: roads and building sites take cells out of it.

use super::*;
use std::collections::BTreeSet;

/// Patches by column and row, each at the payload generation it changed to.
type PatchStates = Arc<Vec<(usize, usize, u64)>>;

/// A road edit's generation with the changed terrain patches, or those alone.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct VisualBatch {
    network: Option<u64>,
    patches: PatchStates,
}

impl VisualBatch {
    // What `snapshot` has to draw, if anything.
    fn published(snapshot: &RenderSnapshot) -> Option<Self> {
        let network = snapshot.network_dirty.then_some(snapshot.network_generation);
        let patches = Arc::clone(&snapshot.terrain_dirty_patch_states);
        (network.is_some() || !patches.is_empty()).then_some(Self { network, patches })
    }
}

/// How far the scripts are with a batch.
#[derive(Debug, Default, PartialEq)]
enum Showing<B> {
    #[default]
    Nothing,
    /// A script builds it.
    Taken(B),
    /// Drawn; its acknowledgement waits for the core.
    Drawn(B),
    /// Drawn, and a newer road edit came first: it is not drawn again while it is still published.
    Refused(B),
    /// A road and terrain pair drawn and acknowledged; what follows it is still to be done.
    Accepted(B),
}

/// The batch the scripts are at, of the roads and the terrain and of the water.
#[derive(Default)]
pub(super) struct VisualBatches {
    ground: Showing<VisualBatch>,
    water: Showing<PatchStates>,
    /// The patches whose ground was drawn anew and acknowledged, until the water asks for them.
    new_ground: BTreeSet<(usize, usize)>,
    /// Someone has asked for a pair: the scene draws roads.
    roads_drawn: bool,
}

impl VisualBatches {
    /// Drops every batch: the world is gone.
    pub(super) fn clear(&mut self) {
        *self = Self { roads_drawn: self.roads_drawn, ..Self::default() };
    }

    fn take(&mut self, published: Option<VisualBatch>, pair: bool) -> Option<VisualBatch> {
        self.roads_drawn |= pair;
        let batch = published
            .filter(|batch| pair == (self.roads_drawn && batch.network.is_some()))?;
        match &self.ground {
            Showing::Drawn(_) | Showing::Accepted(_) => return None,
            Showing::Refused(refused) if *refused == batch => return None,
            _ => self.ground = Showing::Taken(batch.clone()),
        }
        Some(batch)
    }

    /// Whether something drawn is not acknowledged yet. `O(1)`.
    pub(super) fn waits_for_core(&self) -> bool {
        matches!(self.ground, Showing::Drawn(_)) || matches!(self.water, Showing::Drawn(_))
    }

    /// Acknowledges what is drawn, in the caller's hold of the core. A patch that changed again
    /// stays dirty. A pair whose network changed again is refused whole, so that its patches come
    /// again with the newer roads and what follows a pair covers them too. `O(1)` when nothing waits.
    pub(super) fn acknowledge(&mut self, core: &mut SimCore, snapshot: &RwLock<RenderSnapshot>) {
        self.ground = match std::mem::take(&mut self.ground) {
            Showing::Drawn(batch) => {
                let pair = batch.network.is_some();
                if batch.network.is_some_and(|at| !core.acknowledge_network_render_generation(at)) {
                    Showing::Refused(batch)
                } else {
                    core.acknowledge_terrain_render_patches(&batch.patches);
                    // The core stays held: else the simulation could publish between the two.
                    let mut snapshot = snapshot.write().unwrap();
                    // Both: a road edit the simulation has not published yet must not show its
                    // ground alone.
                    core.publish_terrain_render_state(&mut snapshot);
                    core.publish_network_render_state(&mut snapshot);
                    self.new_ground.extend(batch.patches.iter().map(|&(x, z, _)| (x, z)));
                    if pair && self.roads_drawn {
                        Showing::Accepted(batch)
                    } else {
                        Showing::Nothing
                    }
                }
            }
            other => other,
        };
        if let Showing::Drawn(patches) = &self.water {
            for &(x, z, generation) in patches.iter() {
                core.watermap.acknowledge_render_patch(x, z, generation);
            }
            core.water_dirty = !core.watermap.dirty_render_patches().is_empty();
            core.publish_water_render_state(&mut snapshot.write().unwrap());
            self.water = Showing::Nothing;
        }
    }
}

impl PatchPayloads {
    fn published_batch(&self) -> Option<VisualBatch> {
        VisualBatch::published(&self.snapshot.read().unwrap())
    }

    fn take_visual_batch(&self, pair: bool) -> Option<VisualBatch> {
        let published = self.published_batch();
        self.visual().take(published, pair)
    }

    fn is_visual_batch_current(&self) -> bool {
        let published = self.published_batch();
        matches!(&self.visual().ground, Showing::Taken(batch) if published.as_ref() == Some(batch))
    }

    fn has_pending_visual_batch(&self) -> bool {
        self.published_batch().is_some() || matches!(self.visual().ground, Showing::Accepted(_))
    }

    // The taken batch is drawn: it is acknowledged now, or once the core is free.
    fn visual_batch_drawn(&self) -> Option<VisualBatch> {
        let mut batches = self.visual();
        let Showing::Taken(batch) = std::mem::take(&mut batches.ground) else { return None };
        batches.ground = Showing::Drawn(batch.clone());
        drop(batches);
        self.acknowledge_drawn();
        Some(batch)
    }

    fn take_accepted_pair(&self) -> Option<PatchStates> {
        let mut batches = self.visual();
        let Showing::Accepted(batch) = &batches.ground else { return None };
        let patches = Arc::clone(&batch.patches);
        batches.ground = Showing::Nothing;
        Some(patches)
    }

    fn take_new_ground(&self) -> BTreeSet<(usize, usize)> {
        std::mem::take(&mut self.visual().new_ground)
    }

    fn take_water_batch(&self) -> Option<PatchStates> {
        let patches = Arc::clone(&self.snapshot.read().unwrap().water_dirty_patch_states);
        let mut batches = self.visual();
        if patches.is_empty() || matches!(batches.water, Showing::Drawn(_)) {
            return None;
        }
        batches.water = Showing::Taken(Arc::clone(&patches));
        Some(patches)
    }

    fn water_batch_drawn(&self) {
        let mut batches = self.visual();
        let Showing::Taken(patches) = std::mem::take(&mut batches.water) else { return };
        batches.water = Showing::Drawn(patches);
        drop(batches);
        self.acknowledge_drawn();
    }

    fn acknowledge_drawn(&self) {
        if let Some(mut core) = SimulationNode::try_lock_shared_core(&self.core) {
            self.visual().acknowledge(&mut core, &self.snapshot);
        }
    }
}

// Flat `(x, z, generation)` triples.
fn triples(patches: &PatchStates) -> impl Iterator<Item = i64> + '_ {
    patches.iter().flat_map(|&(x, z, generation)| [x as i64, z as i64, generation as i64])
}

#[godot_api(secondary)]
impl SimulationNode {
    /// What an edit changed and is to be drawn in one frame: the road generation (-1 for the
    /// terrain alone), then the changed patches as `(x, z, generation)`. The road and terrain
    /// `pair` is `NetworkRenderer`'s, the terrain alone `terrain.gd`'s, which gets every batch
    /// until someone asks for a pair; empty when there is nothing, when it is the other's turn, or
    /// while an acknowledgement waits.
    #[func]
    pub fn take_visual_batch(&self, pair: bool) -> PackedInt64Array {
        let Some(batch) = self.patch_payloads.take_visual_batch(pair) else {
            return PackedInt64Array::new();
        };
        let network = batch.network.map_or(-1, |generation| generation as i64);
        std::iter::once(network).chain(triples(&batch.patches)).collect()
    }

    /// Whether the batch taken last is still what there is to draw: the one check before its swap.
    #[func]
    pub fn is_visual_batch_current(&self) -> bool {
        self.patch_payloads.is_visual_batch_current()
    }

    /// The batch taken last is drawn. It is acknowledged at once, or in a later frame when the core
    /// is busy; an acknowledged pair is handed out by `take_accepted_pair`.
    #[func]
    pub fn acknowledge_visual_batch(&mut self) {
        let chunks = Arc::clone(&self.snapshot.read().unwrap().pending_road_mesh_chunks);
        let Some(batch) = self.patch_payloads.visual_batch_drawn() else {
            return;
        };
        if let Some(generation) = batch.network {
            self.road_hydration_outdone(generation, &chunks);
        }
    }

    /// The terrain patches (flat x, z pairs) of a road and terrain pair drawn and acknowledged
    /// since the last call, for what follows it; null without one.
    #[func]
    pub fn take_accepted_pair(&self) -> Variant {
        self.patch_payloads.take_accepted_pair().map_or_else(Variant::nil, |patches| {
            let pairs: PackedInt32Array =
                patches.iter().flat_map(|&(x, z, _)| [x as i32, z as i32]).collect();
            pairs.to_variant()
        })
    }

    /// Whether a road or terrain edit is not drawn yet, its acknowledgement waits, or what follows
    /// an accepted pair is still to be done.
    #[func]
    pub fn has_pending_visual_batch(&self) -> bool {
        self.patch_payloads.has_pending_visual_batch()
    }

    /// The built water patches with water (flat x, z pairs) whose ground a road, a site or a brush
    /// changed and a batch drew since the last call: their water is to be drawn anew.
    /// `O(changed patches)`.
    #[func]
    pub fn take_wet_patches_on_new_ground(&self) -> PackedInt32Array {
        let new_ground = self.patch_payloads.take_new_ground();
        if new_ground.is_empty() {
            return PackedInt32Array::new();
        }
        let book = self.water_meshes.lock();
        let keys = new_ground.into_iter().map(|(x, z)| [x as i32, z as i32]);
        keys.filter(|&key| book.is_wet(key)).flatten().collect()
    }

    /// The water patches an edit changed, as `(x, z, generation)`; empty while an acknowledgement
    /// waits.
    #[func]
    pub fn take_water_batch(&self) -> PackedInt64Array {
        let patches = self.patch_payloads.take_water_batch();
        patches.map_or_else(PackedInt64Array::new, |patches| triples(&patches).collect())
    }

    /// The water batch taken last is drawn, as [`Self::acknowledge_visual_batch`].
    #[func]
    pub fn acknowledge_water_batch(&mut self) {
        self.patch_payloads.water_batch_drawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::sim::render::stream::layers::terrain::{Limits, PatchStream, TERRAIN_COSTS};
    use async_terrain::{CorePayload, PatchAt};
    use fixtures::test_core_with_flat_terrain;

    // The scripts' side of a small flat world with one patch's ground changed.
    struct World {
        payloads: PatchPayloads,
        layers: [PatchStream; 2],
    }

    impl World {
        fn new() -> Self {
            let mut core = test_core_with_flat_terrain(0.0);
            core.precompute_road_mesh_data();
            let road_tool = core.publish_road_tool_view().unwrap();
            let snapshot = core.build_snapshot();
            let payloads = PatchPayloads::new(
                Arc::new(Mutex::new(core)),
                Arc::new(RwLock::new(snapshot)),
                Arc::new(RoadToolShared::from_publication(road_tool)),
                Default::default(),
                Default::default(),
            );
            let layer = || PatchStream::new(Limits { requests: 1, halo: 0 }, TERRAIN_COSTS);
            let world = Self { payloads, layers: [layer(), layer()] };
            // What the world starts with is drawn, and the scene draws roads.
            for pair in [true, false] {
                if world.payloads.take_visual_batch(pair).is_some() {
                    world.payloads.visual_batch_drawn();
                }
            }
            assert!(!world.payloads.has_pending_visual_batch());
            world
        }

        // Changes the ground at `at` and, for a road edit, the network, and publishes both. A
        // brush stroke's step changes the ground alone, a whole brush edit the roads on it too.
        fn edit(&self, at: f32, roads: bool) {
            self.edit_unpublished(at, roads);
            self.publish();
        }

        fn edit_unpublished(&self, at: f32, roads: bool) {
            let mut core = self.payloads.core.lock().unwrap();
            if roads {
                core.sculpt_terrain_internal(Vector2::new(at, at), 12.0, 1.0);
                core.precompute_road_mesh_data();
            } else {
                core.sculpt_terrain_stroke_step_internal(Vector2::new(at, at), 12.0, 1.0);
            }
        }

        fn publish(&self) {
            let snapshot = self.payloads.core.lock().unwrap().build_snapshot();
            *self.payloads.snapshot.write().unwrap() = snapshot;
        }

        fn frame(&mut self) {
            let [terrain, water] = &mut self.layers;
            self.payloads.frame(terrain, water, |_| {});
        }

        // Runs `draw` with the core held by another thread's work.
        fn with_the_core_busy(&self, draw: impl FnOnce(&PatchPayloads)) {
            let held = self.payloads.core.lock().unwrap();
            draw(&self.payloads);
            drop(held);
        }
    }

    #[test]
    fn a_road_edit_is_the_pairs_and_ground_alone_the_terrains() {
        let world = World::new();
        let payloads = &world.payloads;
        assert_eq!(payloads.take_visual_batch(false), None, "nothing to draw at rest");
        assert_eq!(payloads.take_visual_batch(true), None);

        world.edit(0.0, false);
        assert_eq!(payloads.take_visual_batch(true), None, "no road changed");
        let batch = payloads.take_visual_batch(false).expect("the changed ground");
        assert!(batch.network.is_none() && !batch.patches.is_empty());
        assert!(payloads.is_visual_batch_current() && payloads.has_pending_visual_batch());

        // A road edit before the swap: the ground waits for its roads, one batch for both.
        world.edit(0.0, true);
        assert!(!payloads.is_visual_batch_current());
        assert_eq!(payloads.take_visual_batch(false), None, "now the pair's turn");
        let pair = payloads.take_visual_batch(true).expect("the pair");
        assert!(pair.network.is_some() && !pair.patches.is_empty());
        assert!(payloads.is_visual_batch_current());
        assert_eq!(payloads.take_accepted_pair(), None);
        payloads.visual_batch_drawn();
        assert_eq!(payloads.take_visual_batch(true), None);
        assert!(payloads.has_pending_visual_batch(), "what follows the pair is still to be done");
        assert_eq!(payloads.take_accepted_pair(), Some(pair.patches));
        assert_eq!(payloads.take_accepted_pair(), None, "once");
        assert!(!payloads.has_pending_visual_batch());
    }

    // The world editor's scene, which has no `NetworkRenderer`: the ground is drawn and the network
    // does not stay dirty, which would hold back the streaming core's patches.
    #[test]
    fn a_scene_without_roads_draws_every_edits_ground() {
        let world = World::new();
        *world.payloads.visual() = VisualBatches::default();
        world.edit(0.0, true);
        let batch = world.payloads.take_visual_batch(false).expect("the ground of a road edit");
        assert!(batch.network.is_some() && world.payloads.is_visual_batch_current());
        world.payloads.visual_batch_drawn();
        assert!(!world.payloads.core.lock().unwrap().network_dirty);
        assert!(!world.payloads.has_pending_visual_batch(), "nothing follows it");
    }

    #[test]
    fn a_newer_edit_after_the_check_stays_dirty() {
        let world = World::new();
        let payloads = &world.payloads;
        // Ground alone: the patches that changed again come again at once.
        world.edit(0.0, false);
        let drawn = payloads.take_visual_batch(false).unwrap();
        world.edit_unpublished(0.0, false);
        payloads.visual_batch_drawn();
        let newer = payloads.take_visual_batch(false).expect("the newer ground");
        assert_ne!(newer, drawn);
        payloads.visual_batch_drawn();
        assert!(!payloads.has_pending_visual_batch());

        // A pair: refused, not drawn twice while it is still what is published, and its patches
        // come again with the newer roads, so that what follows covers them.
        world.edit(0.0, true);
        let drawn = payloads.take_visual_batch(true).unwrap();
        world.edit_unpublished(30.0, true);
        payloads.visual_batch_drawn();
        assert_eq!(payloads.take_accepted_pair(), None);
        assert_eq!(payloads.take_visual_batch(true), None);
        assert!(payloads.has_pending_visual_batch());
        world.publish();
        let newer = payloads.take_visual_batch(true).expect("the newer pair");
        assert!(newer.network > drawn.network);
        for patch in drawn.patches.iter() {
            assert!(newer.patches.iter().any(|newer| (newer.0, newer.1) == (patch.0, patch.1)));
        }
        payloads.visual_batch_drawn();
        assert_eq!(payloads.take_accepted_pair(), Some(newer.patches));
    }

    #[test]
    fn an_acknowledgement_waits_for_the_core() {
        let mut world = World::new();
        world.edit(0.0, true);
        world.with_the_core_busy(|payloads| {
            payloads.take_visual_batch(true).unwrap();
            payloads.visual_batch_drawn();
        });
        for _ in 0..2 {
            world.with_the_core_busy(|payloads| {
                assert_eq!(payloads.take_visual_batch(true), None);
                assert_eq!(payloads.take_visual_batch(false), None);
                assert_eq!(payloads.take_accepted_pair(), None);
                assert!(payloads.has_pending_visual_batch());
            });
        }
        world.frame();
        let payloads = &world.payloads;
        assert!(!payloads.core.lock().unwrap().network_dirty && payloads.published_batch().is_none());
        assert!(payloads.take_accepted_pair().is_some(), "accepted in a later frame");
        assert!(!payloads.has_pending_visual_batch());
    }

    // A site or a brush changes the ground alone, and with it what the water's mesh leaves out
    // (its cover): each patch is named once, when its ground is drawn and acknowledged, and a
    // payload made before is not drawn.
    #[test]
    fn water_is_drawn_anew_on_any_new_ground() {
        let mut world = World::new();
        world.payloads.take_new_ground();
        for roads in [false, true] {
            let held = |world: &World, (x, z): PatchAt| {
                let core = world.payloads.core.lock().unwrap();
                core.terrain_payload_generation_for_patch(x, z)
            };
            world.edit(0.0, roads);
            let batch = world.payloads.take_visual_batch(roads).expect("the changed ground");
            let &(x, z, cover) = batch.patches.first().expect("a changed patch");
            assert_eq!(held(&world, (x, z)), cover);
            let of = |world: &World| {
                WaterPatchPayload::generation(&world.payloads.snapshot.read().unwrap(), (x, z))
            };
            let before = of(&world);
            assert_eq!(before.2, cover, "a payload is of its patch's ground");
            assert!(world.payloads.take_new_ground().is_empty(), "the ground is not drawn yet");
            world.with_the_core_busy(|payloads| {
                payloads.visual_batch_drawn();
                assert!(payloads.take_new_ground().is_empty(), "nor acknowledged");
            });
            world.frame();
            let drawn = batch.patches.iter().map(|&(x, z, _)| (x, z)).collect::<BTreeSet<_>>();
            assert_eq!(world.payloads.take_new_ground(), drawn);
            assert!(world.payloads.take_new_ground().is_empty(), "once");
            world.payloads.take_accepted_pair();
            world.edit(0.0, false);
            assert_ne!(of(&world), before, "a payload made before is none of the new ground's");
            world.payloads.take_visual_batch(false).expect("the ground alone");
            world.payloads.visual_batch_drawn();
            world.payloads.take_new_ground();
        }
    }

    #[test]
    fn a_reset_drops_a_waiting_acknowledgement() {
        let mut world = World::new();
        world.edit(0.0, true);
        world.with_the_core_busy(|payloads| {
            payloads.take_visual_batch(true).unwrap();
            payloads.visual_batch_drawn();
        });
        world.payloads.clear();
        world.frame();
        assert!(world.payloads.core.lock().unwrap().network_dirty, "nobody acknowledged it");
        assert_eq!(world.payloads.take_accepted_pair(), None);
        assert!(world.payloads.take_visual_batch(true).is_some(), "the new world's is given");
    }

    #[test]
    fn the_waters_acknowledgement_waits_too() {
        let mut world = World::new();
        {
            let mut core = world.payloads.core.lock().unwrap();
            core.watermap.write_baseline_depth_samples(&[(0, 1.0)]);
            core.water_dirty = true;
        }
        world.publish();
        assert!(world.payloads.take_water_batch().is_some(), "the changed water");
        world.with_the_core_busy(|payloads| {
            payloads.water_batch_drawn();
            assert_eq!(payloads.take_water_batch(), None);
        });
        assert!(!world.payloads.snapshot.read().unwrap().water_dirty_patch_states.is_empty());
        world.frame();
        assert!(world.payloads.snapshot.read().unwrap().water_dirty_patch_states.is_empty());
        assert!(!world.payloads.core.lock().unwrap().water_dirty);
        assert_eq!(world.payloads.take_water_batch(), None);
    }
}

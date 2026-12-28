// SPDX-License-Identifier: GPL-3.0-or-later

//! Sparse, derived 64 m input lists for graded point queries (`TERRAIN-07-F`, T37 (a)).
//!
//! Entries contain inputs, never sampled heights; the one answer an entry keeps is its tile's
//! moved pad points (`TERRAIN-83`), found from those same inputs on the first query that needs
//! them. They are rebuilt from the live roadbed and site index and are not saved. A local edit
//! replaces only entries within the same cap/apron reach as dirty-tile selection; a world
//! replacement rebuilds the sparse set.

use super::grade::CAP_M;
use super::pad_walls::WalledSides;
use super::prune::box_distance;
use super::seams::{Seam, road_seam};
use super::graded_sites::{SiteBuffer, SiteSource};
use super::tile::{TILE_M, TileKey, grown};
use crate::simulation::buildings::allocator::{BuildingAllocator, SiteChange};
use crate::simulation::network::roadbed::{PieceId, RoadbedSystem, TerrainChanges};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

// Scratch is thread-local and outlives individual simulation cores. Generations are local to an
// index, so a construction identity must also distinguish equal generations from different worlds.
static NEXT_IDENTITY: AtomicU64 = AtomicU64::new(1);

// The rendered `GL0` tile's one-lattice-point apron also covers a point normal's central
// differences. The list then takes the same cap and one-metre window pad as `query::prepare`.
pub(super) const QUERY_APRON_M: f64 = 0.5;
const WINDOW_PAD_M: f64 = 1.0;
// Covers the query grids' independent rounding pads as dirty selection's shared site reach does;
// the tile rebuild itself still filters every input against the exact complete-tile window.
const CHANGE_PAD_M: f64 = QUERY_APRON_M + WINDOW_PAD_M + 2.0;

/// How far from a changed road piece or site a graded query's answer can move: the cap and this
/// index's own pad, the reach of every local rebuild below.
pub const GRADED_CHANGE_REACH_M: f64 = CAP_M + CHANGE_PAD_M;

/// Owner references any graded query point in one 64 m tile can need. Road seams and walls are
/// read from `road_pieces`; coverage keeps its narrower piece list so point preparation retains
/// each piece's exact triangle-grid candidate order. Sites stay in the allocator's `SiteCells`.
#[derive(Clone, Default)]
pub(super) struct QueryTileInputs {
    pub(super) road_pieces: Vec<PieceId>,
    pub(super) coverage_pieces: Vec<PieceId>,
    // The bridge decks whose bounds come within the cap and window pad of the apron
    // (`TERRAIN-90`): their outer chains bound the ground from above.
    pub(super) deck_pieces: Vec<PieceId>,
    // Exact tile-level interpolation choice, `GradedSurface::quiet` over the tile's apron: false
    // only when no road, deck or pad seam's box comes within the cap and window pad of it (Euclidean
    // box distance, as the gather lists them). Point and vehicle queries read this instead of
    // walking the tile's inputs.
    has_seams: bool,
    // The points the tile's `GL0` bake moves onto walled pad sides (`TERRAIN-83`), `None` where
    // it moves none: found the first time a query of the tile asks, then shared by every later
    // query and every copy of the index holding this entry. The bake reads only roads, portals
    // and sites within the cap and apron of the tile, and every road, site or ramp change
    // replaces the entries within that reach (`GRADED_CHANGE_REACH_M`, the dirty selection's),
    // while a base edit moves no pad point; so the moved points are found again only when the
    // tile's own inputs change (round W2c: every edit used to renew them city-wide).
    pad_walls: OnceLock<Option<Box<WalledSides>>>,
}

impl QueryTileInputs {
    fn is_empty(&self) -> bool {
        self.road_pieces.is_empty()
            && self.coverage_pieces.is_empty()
            && self.deck_pieces.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.road_pieces.capacity() * std::mem::size_of::<PieceId>()
            + self.coverage_pieces.capacity() * std::mem::size_of::<PieceId>()
            + self.deck_pieces.capacity() * std::mem::size_of::<PieceId>()
    }
}

/// Sparse per-tile candidate inputs used by every production graded point query.
///
/// A lookup is `O(log active tiles)`. Rebuilding is `O(changed tiles * local road/site inputs)`;
/// full rebuild is `O(active input bounds * tiles in their cap reach + local inputs)`. Entries
/// and their vectors allocate only on rebuild, never on the query path. A clone shares every
/// entry (a persistent map of shared entries, `O(1)`): the road tool's published view keeps the
/// index of its publication so (`ROAD-112` round HU3), and a later local rebuild copies only
/// the map nodes on the paths to the tiles it replaces.
#[derive(Clone)]
pub struct TerrainQueryIndex {
    tiles: imbl::OrdMap<TileKey, Arc<QueryTileInputs>>,
    ready: bool,
    identity: u64,
    generation: u64,
    // A copy of the tiles of an inclusive tile range ([`Self::window`]): it answers only
    // queries whose tiles lie inside, and a query reaching outside takes the index-free path.
    // `None` for the live index, which holds every tile.
    window: Option<(TileKey, TileKey)>,
    // The roadbed generation the entries' pieces were last brought to (`TERRAIN-101`,
    // [`Self::follow_roadbed`]).
    roadbed_generation: u64,
}

impl Default for TerrainQueryIndex {
    fn default() -> Self {
        Self {
            tiles: imbl::OrdMap::new(),
            ready: true,
            identity: NEXT_IDENTITY.fetch_add(1, Ordering::Relaxed),
            generation: 1,
            window: None,
            roadbed_generation: 0,
        }
    }
}

impl TerrainQueryIndex {
    /// Collects the canonical owner ids from every indexed tile `rect` touches, or from the one
    /// present tile whose apron holds `rect`. A point reads one tile; a prepared vehicle-support
    /// window may read up to four. Duplicate owners at a tile boundary collapse back to the
    /// roadbed gather's ascending piece order.
    pub(super) fn gather(
        &self,
        rect: [f64; 4],
        road_pieces: &mut Vec<PieceId>,
        coverage_pieces: &mut Vec<PieceId>,
        deck_pieces: &mut Vec<PieceId>,
    ) -> bool {
        road_pieces.clear();
        coverage_pieces.clear();
        deck_pieces.clear();
        if !self.ready {
            return false;
        }
        // A rectangle inside one present tile's apron reads that tile alone (`ROAD-116`: a
        // ray's tile, grown by its lattice apron, touches nine). Its lists already hold every
        // input of such a query: they were gathered over the apron grown by the cap and the
        // window pad, and its coverage over the apron grown by 0.02 m, against the query's
        // 0.01 m, and the gathers below filter each input against the query's own bounds, so
        // the prepared seams, walls, portals and coverage equal the whole range's bitwise.
        let centre = TileKey::at(0.5 * (rect[0] + rect[2]), 0.5 * (rect[1] + rect[3]));
        let apron = tile_apron(centre);
        let inside = apron[0] <= rect[0]
            && apron[1] <= rect[1]
            && rect[2] <= apron[2]
            && rect[3] <= apron[3];
        let (first, last) = if inside && self.tiles.contains_key(&centre) {
            (centre, centre)
        } else {
            (TileKey::at(rect[0], rect[1]), TileKey::at(rect[2], rect[3]))
        };
        let mut found = false;
        for x in first.x..=last.x {
            for z in first.z..=last.z {
                let Some(inputs) = self.tiles.get(&TileKey { x, z }) else {
                    continue;
                };
                found = true;
                road_pieces.extend_from_slice(&inputs.road_pieces);
                coverage_pieces.extend_from_slice(&inputs.coverage_pieces);
                deck_pieces.extend_from_slice(&inputs.deck_pieces);
            }
        }
        road_pieces.sort_unstable();
        road_pieces.dedup();
        deck_pieces.sort_unstable();
        deck_pieces.dedup();
        coverage_pieces.sort_unstable();
        coverage_pieces.dedup();
        found
    }

    /// Whether the index answers a query of `rect`: ready, and for a window copy every tile the
    /// rectangle touches inside the window. A query it does not answer takes the index-free
    /// gather, whose answers equal the index's bitwise.
    pub(super) fn ready_for(&self, rect: [f64; 4]) -> bool {
        self.ready
            && self.window.is_none_or(|(low, high)| {
                let (first, last) = (TileKey::at(rect[0], rect[1]), TileKey::at(rect[2], rect[3]));
                first.x >= low.x && first.z >= low.z && last.x <= high.x && last.z <= high.z
            })
    }

    /// The entries of the tiles `rect` touches, copied with a fresh identity, for a query run
    /// off the simulation lock (`RENDER-32-D`, the vegetation snapshot): inside the rectangle
    /// its answers are the live index's, outside it reports itself unready
    /// ([`Self::ready_for`]). `O(tiles in rect x log active tiles + their inputs)`.
    pub fn window(&self, rect: [f64; 4]) -> Self {
        let (low, high) = (TileKey::at(rect[0], rect[1]), TileKey::at(rect[2], rect[3]));
        let mut tiles = imbl::OrdMap::new();
        if self.ready {
            for x in low.x..=high.x {
                let row = TileKey { x, z: low.z }..=TileKey { x, z: high.z };
                for (key, inputs) in self.tiles.range(row) {
                    tiles.insert(*key, Arc::clone(inputs));
                }
            }
        }
        Self {
            tiles,
            ready: self.ready,
            window: Some((low, high)),
            roadbed_generation: self.roadbed_generation,
            ..Self::default()
        }
    }

    /// Count of the changes made to this index; a copy with the same count holds the same inputs.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Which index this is and its generation: equal for two copies only while they hold the
    /// same inputs (the road tool's footprint hue keys its kept reads by it, `ROAD-123`).
    pub fn version(&self) -> (u64, u64) {
        (self.identity, self.generation)
    }

    pub(super) fn identity(&self) -> u64 {
        self.identity
    }

    /// The points the `GL0` bake of the tile holding `(x, z)` moves onto walled pad sides
    /// (`TERRAIN-83`): `find` fills them once per tile entry, shared by every query of the entry
    /// (an entry lives until a change within its reach replaces it); `Some(None)` where the bake
    /// moves no point, and a tile without an entry has no site within reach and no wall. `None`
    /// where the index does not answer for the tile. Every reader of an entry reads the inputs it
    /// was built over, as every indexed answer does. `O(log tiles)` once found; finding
    /// allocates only for a tile with a moved point.
    pub(super) fn tile_pad_walls(
        &self,
        x: f64,
        z: f64,
        find: impl FnOnce(&mut WalledSides),
    ) -> Option<Option<&WalledSides>> {
        let tile = TileKey::at(x, z);
        let [ox, oz] = tile.origin();
        self.ready_for([ox, oz, ox + TILE_M, oz + TILE_M]).then(|| {
            self.tiles.get(&tile).and_then(|entry| {
                // Another thread asking meanwhile waits for this answer: one find an entry.
                (entry.pad_walls.get_or_init(|| {
                    let mut found = WalledSides::default();
                    find(&mut found);
                    found.moves_any().then(|| Box::new(found))
                }))
                .as_deref()
            })
        })
    }

    /// What the entry of `tile` found of its moved pad points (a test read of
    /// [`Self::tile_pad_walls`]' cache: `None` not yet asked, else whether it moves any), and
    /// the entry's address, equal for two reads only while no change replaced the entry.
    #[cfg(any(test, feature = "test-support"))]
    pub fn pad_walls_found(&self, tile: TileKey) -> Option<(Option<bool>, usize)> {
        self.tiles.get(&tile).map(|entry| {
            let found = entry.pad_walls.get().map(Option::is_some);
            (found, Arc::as_ptr(entry) as usize)
        })
    }

    pub(super) fn tile_is_quiet(&self, x: f64, z: f64) -> Option<bool> {
        self.ready_for([x, z, x, z]).then(|| {
            !self
                .tiles
                .get(&TileKey::at(x, z))
                .is_some_and(|tile| tile.has_seams)
        })
    }

    /// Rebuilds the complete sparse index after load or a world replacement.
    pub fn rebuild_all(&mut self, roadbed: &RoadbedSystem, sites: &BuildingAllocator) {
        self.roadbed_generation = roadbed.generation();
        if !sites.ready() {
            self.tiles.clear();
            self.ready = false;
            self.generation = self.generation.wrapping_add(1);
            return;
        }
        let mut keys = BTreeSet::new();
        for bounds in roadbed.terrain_query_input_bounds() {
            push_tiles(grown(bounds, GRADED_CHANGE_REACH_M), &mut keys);
        }
        for bounds in sites.graded_query_input_bounds() {
            push_tiles(grown(bounds, GRADED_CHANGE_REACH_M), &mut keys);
        }
        self.tiles.clear();
        for key in keys {
            self.rebuild_tile(key, roadbed, sites);
        }
        self.ready = true;
        self.generation = self.generation.wrapping_add(1);
    }

    /// Brings the entries to `roadbed` when compiles changed its pieces and no publication has
    /// taken the change yet (`TERRAIN-101`): an edit that compiles the roadbed and then removes
    /// buildings publishes their sites first, and an entry built before the compile names pieces
    /// `roadbed` no longer has and misses the new ones. The old and new pieces' bounds hold
    /// every changed seam and portal, so the entries equal a rebuild's. The change is left for
    /// the edit's publication, whose [`Self::update_roads`] rebuilds the same tiles again.
    /// `O(1)` when the entries stand at the roadbed's generation, so once a compile however many
    /// sites the edit publishes, else `O(tiles the changed pieces reach x their candidates)`.
    pub fn follow_roadbed(&mut self, roadbed: &RoadbedSystem, sites: &BuildingAllocator) {
        if self.roadbed_generation == roadbed.generation() || !roadbed.terrain_changes_pending() {
            return;
        }
        if !self.ready || !sites.ready() {
            self.rebuild_all(roadbed, sites);
            return;
        }
        let mut keys = BTreeSet::new();
        for &bounds in roadbed.pending_terrain_piece_bounds() {
            push_tiles(grown(bounds, GRADED_CHANGE_REACH_M), &mut keys);
        }
        self.rebuild_keys(keys, roadbed, sites);
        self.roadbed_generation = roadbed.generation();
        self.generation = self.generation.wrapping_add(1);
    }

    /// Rebuilds only tiles a road install or restore can reach, with those of the site changes
    /// of the ramps it moved (`TERRAIN-78`, analysis F4): one rebuild of the union. A ramp lies
    /// at its road's edge, so nearly every tile its change reaches is one the road change
    /// rebuilds; updated apart, those tiles were rebuilt twice from the same live inputs.
    /// `O(tiles reached x their candidates)`.
    pub fn update_roads(
        &mut self,
        roadbed: &RoadbedSystem,
        sites: &BuildingAllocator,
        changes: &TerrainChanges,
        site_changes: &[SiteChange],
    ) {
        if !self.ready || !sites.ready() {
            self.rebuild_all(roadbed, sites);
            return;
        }
        let mut keys = BTreeSet::new();
        for &bounds in changes.pieces.iter().chain(&changes.portals) {
            push_tiles(grown(bounds, GRADED_CHANGE_REACH_M), &mut keys);
        }
        for &[a, b] in &changes.segments {
            let seam = road_seam(a, b);
            push_tiles(grown(seam.box_xz(), GRADED_CHANGE_REACH_M), &mut keys);
        }
        for change in site_changes {
            push_tiles(
                grown(change.bounds.map(f64::from), GRADED_CHANGE_REACH_M),
                &mut keys,
            );
        }
        self.rebuild_keys(keys, roadbed, sites);
        self.roadbed_generation = roadbed.generation();
        self.generation = self.generation.wrapping_add(1);
    }

    /// Rebuilds only tiles a set of site mutations can reach.
    pub fn update_sites(
        &mut self,
        roadbed: &RoadbedSystem,
        sites: &BuildingAllocator,
        changes: &[SiteChange],
    ) {
        if !self.ready || !sites.ready() {
            self.rebuild_all(roadbed, sites);
            return;
        }
        let mut keys = BTreeSet::new();
        for change in changes {
            push_tiles(
                grown(change.bounds.map(f64::from), GRADED_CHANGE_REACH_M),
                &mut keys,
            );
        }
        self.rebuild_keys(keys, roadbed, sites);
        self.generation = self.generation.wrapping_add(1);
    }

    /// Rebuilds the query-input entries selected by a base edit. Candidate geometry is
    /// unchanged, but doing the local replacement at the publication boundary keeps the
    /// index's atomic edit contract explicit and lets debug checks compare a fresh rebuild.
    pub fn update_base_tiles(
        &mut self,
        _keys: impl IntoIterator<Item = TileKey>,
        roadbed: &RoadbedSystem,
        sites: &BuildingAllocator,
    ) {
        if !self.ready || !sites.ready() {
            self.rebuild_all(roadbed, sites);
        } else {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    fn rebuild_keys(
        &mut self,
        keys: impl IntoIterator<Item = TileKey>,
        roadbed: &RoadbedSystem,
        sites: &BuildingAllocator,
    ) {
        for key in keys {
            self.rebuild_tile(key, roadbed, sites);
        }
    }

    fn rebuild_tile(&mut self, key: TileKey, roadbed: &RoadbedSystem, sites: &BuildingAllocator) {
        let rect = tile_apron(key);
        let window = grown(rect, CAP_M + WINDOW_PAD_M);
        let mut inputs = QueryTileInputs::default();
        roadbed.grounded_pieces_in_bounds(window, &mut inputs.road_pieces);
        roadbed.grounded_pieces_in_bounds(grown(rect, 0.02), &mut inputs.coverage_pieces);
        let has_sites = sites.any_graded_site_in_bounds(window);
        let mut road_segments = Vec::new();
        roadbed.grounded_seams_from_pieces(window, &inputs.road_pieces, &mut road_segments);
        // The axis-aligned window also meets seams diagonally off the apron's corners, farther
        // than the reach; the gather does not count those, so neither does the choice
        // (`TERRAIN-19`: counting them answered the `GL0` triangles where `ground_height_at`
        // answered the bilinear base).
        let reaches = |seam: &Seam| box_distance(seam.box_xz(), rect) <= CAP_M + WINDOW_PAD_M;
        let mut roads = road_segments
            .iter()
            .any(|&([a, b], _)| reaches(&road_seam(a, b)));
        // A bridge deck's seams count as a road's (`TERRAIN-90`).
        roadbed.deck_pieces_in_bounds(window, &mut inputs.deck_pieces);
        roadbed.for_each_deck_seam_from_pieces(window, &inputs.deck_pieces, |[a, b]| {
            roads |= reaches(&road_seam(a, b));
        });
        let pads = has_sites && !roads && {
            let mut buffer = SiteBuffer::default();
            buffer.gather_unordered(sites, window);
            let mut any = false;
            buffer.for_each_pad_seam(|seam| any |= reaches(&seam));
            any
        };
        inputs.has_seams = roads || pads;
        if inputs.is_empty() && !has_sites {
            self.tiles.remove(&key);
        } else {
            self.tiles.insert(key, Arc::new(inputs));
        }
    }

    /// Active tile count and retained bytes, including vector capacities and a conservative
    /// per-entry allowance for the map's keys, links and partially filled nodes.
    #[cfg(any(test, feature = "test-support"))]
    pub fn memory(&self) -> (usize, usize) {
        (
            self.tiles.len(),
            std::mem::size_of::<Self>()
                + self
                    .tiles
                    .values()
                    .map(|inputs| {
                        inputs.bytes()
                            + std::mem::size_of::<TileKey>()
                            + 3 * std::mem::size_of::<usize>()
                    })
                    .sum::<usize>(),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn same_inputs(&self, other: &Self) -> bool {
        if self.ready != other.ready || self.tiles.len() != other.tiles.len() {
            return false;
        }
        self.tiles.iter().all(|(key, a)| {
            let Some(b) = other.tiles.get(key) else {
                return false;
            };
            a.road_pieces == b.road_pieces
                && a.coverage_pieces == b.coverage_pieces
                && a.deck_pieces == b.deck_pieces
                && a.has_seams == b.has_seams
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn difference(&self, other: &Self) -> String {
        if self.ready != other.ready || self.tiles.len() != other.tiles.len() {
            return format!(
                "ready {}/{} tiles {}/{}",
                self.ready,
                other.ready,
                self.tiles.len(),
                other.tiles.len()
            );
        }
        for (key, a) in &self.tiles {
            let Some(b) = other.tiles.get(key) else {
                return format!("missing tile {key:?}");
            };
            let equal = [
                a.road_pieces == b.road_pieces,
                a.coverage_pieces == b.coverage_pieces,
                a.deck_pieces == b.deck_pieces,
                a.has_seams == b.has_seams,
            ];
            if !equal.into_iter().all(|value| value) {
                return format!(
                    "tile {key:?} equal {equal:?} lengths {:?}/{:?}",
                    [a.road_pieces.len(), a.coverage_pieces.len()],
                    [b.road_pieces.len(), b.coverage_pieces.len()],
                );
            }
        }
        "unknown".into()
    }
}

// A tile grown by the query apron: the rectangle its inputs answer, one expression for the
// rebuild and the gather's single-tile test.
fn tile_apron(key: TileKey) -> [f64; 4] {
    let [x, z] = key.origin();
    grown([x, z, x + TILE_M, z + TILE_M], QUERY_APRON_M)
}

fn push_tiles([min_x, min_z, max_x, max_z]: [f64; 4], out: &mut BTreeSet<TileKey>) {
    let first = TileKey::at(min_x, min_z);
    let last = TileKey::at(max_x, max_z);
    for x in first.x..=last.x {
        for z in first.z..=last.z {
            out.insert(TileKey { x, z });
        }
    }
}

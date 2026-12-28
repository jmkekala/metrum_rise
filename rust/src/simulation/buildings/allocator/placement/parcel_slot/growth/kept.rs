// SPDX-License-Identifier: GPL-3.0-or-later

//! Growth's block scans kept between hours (`PERF-46`): per scan (its zone and its assets) and
//! painted block, what `scan_block` found, until something the block's scan read moves. Derived
//! from the city, never saved; a cloned allocator starts with none.
//!
//! **What a block's scan reads**, and what its moving drops:
//! - the asset registry, the terrain source, the roads (every road edit compiles its pieces anew
//!   and moves the road surface's generation; a node's role alone moves the graph's role
//!   revision; an edge's no-build flag alone moves neither, so its setter drops the scans,
//!   [`BuildingAllocator::drop_kept_scans`]) and the farm fields: every kept block of every scan
//!   ([`Inputs`]);
//! - the scan's assets and, for shops, the order of their priorities: the scan's own blocks;
//! - the block's entry in the parcel book, whether each of its keys is held once, and its release
//!   count: the block (`ParcelBook::painted_blocks_stamped`, `BuiltParcels::releases`). Taken
//!   land (a building on no parcel, a field, an extraction area) is in the entry's cut;
//! - the standing pads: those that touch a pad tried, and those within [`NEIGHBOUR_REACH_M`]
//!   whose height narrows a solve's neighbour band. The blocks near a changed building are
//!   dropped by the site it had and the site it has. The change log names building rows, not
//!   sites, and a removal moves another building into its row, so the sites are kept here by row
//!   ([`KeptScans::sites`]); a building that only changed rows drops nothing.
//!
//! In test builds every kept block is compared with its scan made now (`city_checks`).

use super::{DemandSpawnCandidateSortBuckets, UseAssets};
use crate::simulation::agriculture::FieldClearanceIndex;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::buildings::allocator::placement::{
    BuildingSiteEnvironment, SpawnProfileAssetCandidates, polygon_bounds,
};
use crate::simulation::buildings::allocator::site::{
    BuildingSiteClient, NEIGHBOUR_REACH_M, PAD_WALL_LIMIT_M,
};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::geom::bounds;
use crate::simulation::terrain::graded::TIE_IN_SLOPE;
use crate::simulation::zoning::ZoneType;
use godot::prelude::Vector2;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

// How far a lot or pad tried may pass its block's free parcels' boxes, metres: every pose stands
// in its plot, so rounding alone; asserted in test builds.
const BLOCK_SLACK_M: f64 = 0.5;
// The scans kept at once: the three zones', the upper home levels' and the load's every-zone
// scan, with room.
const MAX_SCANS: usize = 8;

/// The allocator's kept block scans, lent to one scan at a time.
#[derive(Default)]
pub struct KeptBlockScans {
    held: Mutex<KeptScans>,
    // blocks scanned since the allocator was made
    #[cfg(any(test, feature = "test-support"))]
    scanned: std::sync::atomic::AtomicU64,
}

impl Clone for KeptBlockScans {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl KeptBlockScans {
    // The scans, taken: no lock is held while the pool works. A second scan meanwhile finds none
    // and scans every block.
    pub(super) fn take(&self) -> KeptScans {
        std::mem::take(&mut *self.held.lock().unwrap())
    }

    pub(super) fn put(&self, scans: KeptScans) {
        *self.held.lock().unwrap() = scans;
    }

    /// Drops every kept scan. `O(kept)`.
    pub fn clear(&self) {
        drop(self.take());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn count(&self, blocks: usize) {
        (self.scanned).fetch_add(blocks as u64, std::sync::atomic::Ordering::Relaxed);
    }

    /// Blocks scanned since the allocator was made, the test builds' comparisons left out.
    #[cfg(any(test, feature = "test-support"))]
    pub fn scanned(&self) -> u64 {
        self.scanned.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl BuildingAllocator {
    /// Drops growth's kept block scans, for an edit that moves none of the marks they go by.
    /// `O(kept)`.
    pub fn drop_kept_scans(&self) {
        self.kept_scans.clear();
    }
}

// What every block's scan reads, by what moves when it changes.
struct Inputs {
    registry: u64,
    terrain: u64,
    roads: u64,
    // the graph's role revision, nodes and edges: a graph the roads were not compiled from (a
    // test's) is told by its size
    graph: (u64, usize, usize),
    zone_cell: u32,
    // The field and the forest-area index themselves: a write while one is watched moves it to a
    // new allocation (`Arc::make_mut`), and its address is not used again while this is held.
    fields: Weak<FieldClearanceIndex>,
    forests: Weak<FieldClearanceIndex>,
}

impl Inputs {
    fn same(&self, other: &Self) -> bool {
        (self.registry, self.terrain, self.roads, self.graph, self.zone_cell)
            == (other.registry, other.terrain, other.roads, other.graph, other.zone_cell)
            && self.fields.ptr_eq(&other.fields)
            && self.forests.ptr_eq(&other.forests)
    }
}

// What a scan reads of a standing site: its pad and its height.
#[derive(Clone, Default)]
struct KeptSite {
    pad: Vec<Vector2>,
    height: f32,
}

impl KeptSite {
    fn of(site: &BuildingSiteClient) -> Self {
        Self {
            pad: site.footprint_world.clone(),
            height: site.support_height_m,
        }
    }

    // A total order by the exact values, to match the sites that came with those that went.
    fn order(&self, other: &Self) -> Ordering {
        let points = |site: &Self| site.pad.len();
        (self.height.total_cmp(&other.height))
            .then_with(|| points(self).cmp(&points(other)))
            .then_with(|| {
                (self.pad.iter().zip(&other.pad))
                    .map(|(a, b)| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)))
                    .find(|order| order.is_ne())
                    .unwrap_or(Ordering::Equal)
            })
    }

    fn is(&self, site: &BuildingSiteClient) -> bool {
        self.height.to_bits() == site.support_height_m.to_bits() && self.pad == site.footprint_world
    }
}

// One asset as a scan read it: its land use, its profile and place in the profile's candidates,
// its id and what it is ranked by.
struct KeptAsset {
    land_use: usize,
    profile: u16,
    at: usize,
    id: String,
    // its priority's dense rank and its store rank
    rank: (usize, u32),
}

// One block's scan and what it read of the block: the entry's stamp, the release count and the
// interval its solves' neighbour bands started from.
struct KeptBlock {
    stamp: u64,
    releases: u32,
    starts: (f32, f32),
    found: DemandSpawnCandidateSortBuckets,
}

impl KeptBlock {
    // Whether a pad at height `height`, `gap` metres from the block's free parcels, may be read by its
    // scan: near enough to touch a pad tried, or able to narrow a band beyond the rounding
    // `neighbour_support_band` allows for.
    fn reads(&self, gap: f64, height: f32) -> bool {
        let gap = gap - BLOCK_SLACK_M;
        if gap <= BLOCK_SLACK_M {
            return true;
        }
        let cone = TIE_IN_SLOPE * gap + PAD_WALL_LIMIT_M - 2.0e-3;
        let (low, high) = (f64::from(self.starts.0), f64::from(self.starts.1));
        gap <= f64::from(NEIGHBOUR_REACH_M)
            && (f64::from(height) - cone > low || f64::from(height) + cone < high)
    }
}

/// One scan's kept blocks: the scan of a zone (or every zone) with one list of assets.
pub(super) struct KeptScan {
    only: Option<ZoneType>,
    assets: Vec<KeptAsset>,
    blocks: BTreeMap<u64, KeptBlock>,
}

impl KeptScan {
    /// Whether the block `key` is kept with this stamp and release count. `O(log B)`.
    pub(super) fn holds(&self, key: u64, stamp: u64, releases: u32) -> bool {
        (self.blocks.get(&key)).is_some_and(|b| b.stamp == stamp && b.releases == releases)
    }

    /// Keeps the scan `found` of the block `key`, its solves' bands started within `starts`.
    pub(super) fn keep(
        &mut self,
        key: u64,
        stamp: u64,
        releases: u32,
        mut found: DemandSpawnCandidateSortBuckets,
        starts: (f32, f32),
    ) {
        found.parcel_lands.shrink_to_fit();
        for candidates in [&mut found.residential, &mut found.commercial, &mut found.industrial] {
            candidates.shrink_to_fit();
        }
        let block = KeptBlock {
            stamp,
            releases,
            starts,
            found,
        };
        self.blocks.insert(key, block);
    }

    /// Drops every block not among `blocks` (ascending), which are all kept; whether any was.
    pub(super) fn keep_only(&mut self, blocks: &[(u64, u64)]) -> bool {
        if self.blocks.len() == blocks.len() {
            return false;
        }
        (self.blocks).retain(|key, _| blocks.binary_search_by_key(key, |b| b.0).is_ok());
        true
    }

    /// Every kept block's candidates, lands and counts together, unsorted. `O(B + C)`; it
    /// allocates the lists and the candidates' ids, nothing a block.
    pub(super) fn merged(&self) -> DemandSpawnCandidateSortBuckets {
        let sum = |len: fn(&DemandSpawnCandidateSortBuckets) -> usize| {
            self.blocks.values().map(|b| len(&b.found)).sum::<usize>()
        };
        let mut out = DemandSpawnCandidateSortBuckets {
            parcel_lands: Vec::with_capacity(sum(|f| f.parcel_lands.len())),
            residential: Vec::with_capacity(sum(|f| f.residential.len())),
            commercial: Vec::with_capacity(sum(|f| f.commercial.len())),
            industrial: Vec::with_capacity(sum(|f| f.industrial.len())),
            ..Default::default()
        };
        for block in self.blocks.values() {
            out.extend_from(&block.found);
        }
        out
    }

    /// Test builds: the kept scan of the block `key` equals `found`, made now.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn assert_equals(
        &self,
        key: u64,
        found: &DemandSpawnCandidateSortBuckets,
        starts: (f32, f32),
    ) {
        let kept = &self.blocks[&key];
        assert_eq!(&kept.found, found, "block {key:#x}: its kept scan is not its scan now");
        let bits = |(low, high): (f32, f32)| (low.to_bits(), high.to_bits());
        assert_eq!(bits(kept.starts), bits(starts), "block {key:#x}: its solves' intervals");
    }
}

// The box of each free parcel of the painted block `key`, world metres: every plot a placement is
// tried on is one of them or several joined, so its lot and pad lie in them. `O(n)` a parcel.
fn parcel_boxes(book: &ParcelBook, key: u64) -> impl Iterator<Item = [f64; 4]> + '_ {
    (book.free_block(key).into_iter()).flat_map(|entry| {
        let metres = |x: i64, origin: i64| (x + origin) as f64 / 1000.0;
        entry.free_parcels().iter().map(move |parcel| {
            let b = bounds(&parcel.polygon);
            let [x, y] = entry.origin;
            [metres(b[0], x), metres(b[1], y), metres(b[2], x), metres(b[3], y)]
        })
    })
}

#[cfg(any(test, feature = "test-support"))]
impl BuildingAllocator {
    /// Test builds: adds the corners of the lot and the pad of the placement `at` to `tried`.
    pub(super) fn note_tried(
        &self,
        at: &crate::simulation::buildings::allocator::placement::ResolvedPlacement,
        tried: &mut Vec<Vector2>,
    ) {
        if crate::debug::work::city_checks() {
            tried.extend(self.placement_site_corners(at));
            tried.extend(self.placement_required_flat_support_footprint(at));
        }
    }
}

/// Test builds, the premise of [`KeptScans::follow`]: the corners `tried` of the lots and pads
/// tried in the block `key` lie in its free parcels' boxes, but for [`BLOCK_SLACK_M`].
#[cfg(any(test, feature = "test-support"))]
pub(super) fn assert_in_parcels(book: &ParcelBook, key: u64, tried: &[Vector2]) {
    let boxes: Vec<[f64; 4]> = parcel_boxes(book, key).collect();
    for p in tried {
        let (x, z) = (f64::from(p.x), f64::from(p.y));
        let past = (boxes.iter())
            .map(|b| (b[0] - x).max(x - b[2]).max(b[1] - z).max(z - b[3]))
            .fold(f64::INFINITY, f64::min);
        assert!(past <= BLOCK_SLACK_M, "block {key:#x}: a placement tried reaches {past} m past");
    }
}

/// The kept scans with the inputs, the building revision and the sites they were made at.
#[derive(Default)]
pub(super) struct KeptScans {
    inputs: Option<Inputs>,
    buildings: u64,
    // by building row
    sites: Vec<KeptSite>,
    scans: Vec<KeptScan>,
    // the rows changed, reused
    changed: Vec<usize>,
}

impl KeptScans {
    /// Drops the kept blocks whose inputs, but for the book's, moved since the last scan (module
    /// documentation). Every building's site must be derived. `O(1)` with nothing moved; `O(k log
    /// k)` and a lookup of the blocks within [`NEIGHBOUR_REACH_M`] of each of the `k` sites that
    /// came or went; one compare of each site when the log names no rows; the kept blocks when
    /// they all go.
    pub(super) fn follow(
        &mut self,
        allocator: &BuildingAllocator,
        book: &ParcelBook,
        graph: &RegionGraph,
        environment: BuildingSiteEnvironment<'_>,
        zone_cell_m: f32,
    ) {
        let now = Inputs {
            registry: allocator.registry.revision(),
            terrain: environment.terrain.source_generation(),
            roads: environment.road_surface.generation(),
            graph: (graph.node_role_revision(), graph.node_count(), graph.edge_count()),
            zone_cell: zone_cell_m.to_bits(),
            fields: Arc::downgrade(&allocator.field_clearance),
            forests: Arc::downgrade(&allocator.forest_clearance),
        };
        if !self.inputs.as_ref().is_some_and(|then| then.same(&now)) {
            self.scans.clear();
        }
        self.inputs = Some(now);
        let sites = &allocator.building_sites;
        let mut changed = std::mem::take(&mut self.changed);
        // A row that came or went and is not named leaves the log short: every row is compared
        // then, as after a change that names none (an attachment derived again, a road repair).
        let (from, to) = (self.sites.len().min(sites.len()), self.sites.len().max(sites.len()));
        let named = allocator.building_changes_since(self.buildings, &mut changed)
            && (from..to).all(|row| changed.binary_search(&row).is_ok());
        if !named {
            changed.clear();
            changed.extend(0..to);
        }
        self.follow_sites(&changed, sites, book);
        self.changed = changed;
        self.buildings = allocator.building_ref_revision();
    }

    // Takes the sites of the rows `changed` and drops the blocks that read one that came or went.
    fn follow_sites(&mut self, changed: &[usize], sites: &[BuildingSiteClient], book: &ParcelBook) {
        let rows = self.sites.len();
        let any_kept = self.scans.iter().any(|scan| !scan.blocks.is_empty());
        let (mut gone, mut came) = (Vec::new(), Vec::new());
        self.sites.resize_with(rows.max(sites.len()), KeptSite::default);
        for &row in changed {
            let now = sites.get(row);
            // a row that came and went since names no site at either time
            let Some(held) = self.sites.get_mut(row) else {
                continue;
            };
            if row < rows && now.is_some_and(|site| held.is(site)) {
                continue;
            }
            let then = std::mem::replace(held, now.map(KeptSite::of).unwrap_or_default());
            if any_kept && row < rows {
                gone.push(then);
            }
            if any_kept && now.is_some() {
                came.push(held.clone());
            }
        }
        self.sites.truncate(sites.len());
        // a site both gone and come is a building that changed rows
        gone.sort_unstable_by(KeptSite::order);
        came.sort_unstable_by(KeptSite::order);
        let (mut gone, mut came) = (gone.into_iter().peekable(), came.into_iter().peekable());
        loop {
            let order = match (gone.peek(), came.peek()) {
                (Some(a), Some(b)) => a.order(b),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => break,
            };
            let site = match order {
                Ordering::Less => gone.next(),
                Ordering::Greater => came.next(),
                Ordering::Equal => {
                    gone.next();
                    came.next();
                    None
                }
            };
            if let Some(site) = site {
                self.drop_near(&site, book);
            }
        }
    }

    // Drops every kept block whose scan may read a pad standing at `site`.
    fn drop_near(&mut self, site: &KeptSite, book: &ParcelBook) {
        if site.pad.is_empty() {
            return;
        }
        let (x0, z0, x1, z1) = polygon_bounds(&site.pad);
        let pad = [x0, z0, x1, z1].map(f64::from);
        let reach = f64::from(NEIGHBOUR_REACH_M) + 2.0 * BLOCK_SLACK_M;
        let mm = |x: f64| (x * 1000.0).round() as i64;
        let near = [
            mm(pad[0] - reach),
            mm(pad[1] - reach),
            mm(pad[2] + reach),
            mm(pad[3] + reach),
        ];
        for key in book.entries_meeting(near) {
            // a block kept at another entry than the one that stands is scanned again anyway
            if !self.scans.iter().any(|scan| scan.blocks.contains_key(&key)) {
                continue;
            }
            let gap = (parcel_boxes(book, key))
                .map(|b| {
                    let dx = (b[0] - pad[2]).max(pad[0] - b[2]).max(0.0);
                    let dz = (b[1] - pad[3]).max(pad[1] - b[3]).max(0.0);
                    dx.hypot(dz)
                })
                .fold(f64::INFINITY, f64::min);
            for scan in &mut self.scans {
                if (scan.blocks.get(&key)).is_some_and(|kept| kept.reads(gap, site.height)) {
                    scan.blocks.remove(&key);
                }
            }
        }
    }

    /// The kept blocks of the scan of the zone `only` with the assets of `table`: none when no
    /// such scan is kept, or when its assets are ranked in another order now. `O(A)` for the `A`
    /// assets, no allocation when it is kept.
    pub(super) fn scan_of(
        &mut self,
        only: Option<ZoneType>,
        table: &[Option<UseAssets<'_>>; 10],
        assets_by_profile: &BTreeMap<u16, SpawnProfileAssetCandidates>,
    ) -> &mut KeptScan {
        // land use, profile, place among the profile's candidates, id, ranks
        let rows = || {
            (table.iter().enumerate())
                .filter_map(|(land_use, assets)| Some((land_use, assets.as_ref()?)))
                .flat_map(|(land_use, assets)| {
                    let profile = assets.profile;
                    let candidates = assets_by_profile.get(&profile);
                    (assets.assets.iter()).filter_map(move |&(at, _, priority)| {
                        let candidate = candidates?.candidates.get(at)?;
                        let rank = (priority, candidate.store_rank);
                        Some((land_use, profile, at, candidate.qualified_id.as_str(), rank))
                    })
                })
        };
        let known = self.scans.iter().position(|scan| {
            scan.only == only
                && (scan.assets.iter().map(|a| (a.land_use, a.profile, a.at, a.id.as_str())))
                    .eq(rows().map(|r| (r.0, r.1, r.2, r.3)))
        });
        let at = known.unwrap_or_else(|| {
            if self.scans.len() == MAX_SCANS {
                self.scans.remove(0);
            }
            let assets = rows().map(|(land_use, profile, at, id, rank)| KeptAsset {
                land_use,
                profile,
                at,
                id: id.to_owned(),
                rank,
            });
            self.scans.push(KeptScan {
                only,
                assets: assets.collect(),
                blocks: BTreeMap::new(),
            });
            self.scans.len() - 1
        });
        let scan = &mut self.scans[at];
        if !(scan.assets.iter().map(|a| a.rank)).eq(rows().map(|r| r.4)) {
            scan.blocks.clear();
            for (asset, row) in scan.assets.iter_mut().zip(rows()) {
                asset.rank = row.4;
            }
        }
        scan
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Growth on painted land (`PARCEL-08` round G2, `docs/parcels.md` section 19.3 "a growth
//! hour"): the hourly scan of the painted blocks' free parcels beside the cell lots, a queued
//! spawn's re-read of its land at its minute, a rejected project's alternative on the same land
//! and the proposed site's pose that its door is derived from.
//!
//! **Land of a candidate.** A candidate on one free parcel names that parcel's free key
//! (`LandId::free`). A candidate on a joined plot (an asset whose need fits no single free
//! parcel of its land use in the block, section 10) names the free key of the plot's name
//! (`OrderedPlot::name`, round NP2): of the block's plots for the need in the picking rule's
//! order (`ParcelBook::plot_order`), its least parcel that names no plot before it; the first
//! plot's is its first parcel. One number that the book indexes (`ParcelBook::free_parcel`), so
//! the plot is found again from the land and the asset alone, in the running game and in a
//! loaded one, whatever was refused before it. Where a single parcel's candidate and a joined
//! plot's would name the same land, the single parcel's stands (one parcel is taken when one
//! will do).
//!
//! **The next joined plot** (round NP2, `docs/parcels.md` 19.21 step 1). An asset walks its
//! need's plots and is offered on the first whose plot, pose and site solve stand for it; one its
//! plot, its pose or the site solve refuses passes it to the next, until the plots end. Each plot
//! of the order is placed once a scan and need; the site solves are the shared cache's.
//!
//! **The land taken** (`PARCEL-77`, `docs/parcels.md` section 10.1). The walk goes by the land
//! each plot offers, least first, equal lands in the order: a joined plot of the box split its
//! lot where the lot stands and the pose stands on it, else the plot whole. The order gives its
//! plots by area, least first, so with no lot among them the walk is the order's, as before.
//! The plot's name is still what the candidate names, so the landing and the preview find the
//! plot the walk took (`free_land_plot`) and cut the same lot of it (`landing_plot`).
//!
//! **Every family gets its turn** (`PARCEL-86`, `docs/parcels.md` section 20.34), on the land
//! uses whose profile takes turns (`ProfileName::takes_turns`: the apartment blocks). There a
//! joined plot is weighed beside the single parcels, not only where no single parcel will do:
//! every asset walks its need's plots, whether or not its need fits a single parcel elsewhere in
//! the block, and at each name on whose plot it stands it is compared with that land's best so
//! far by the one selection key ([`selection_key`]); the least key takes the land. A need has no
//! joined plot where one parcel of it carries the need alone (section 10.2, rule 4), so the land
//! still names one plot for an asset. The other land uses' walk is as described above.
//!
//! **The plot of a land at a later read** ([`free_land_plot`]): the parcel, when the asset's
//! need fits it by its placement's own fit; else the plot of the parcel's block that the land
//! names now for the need. Anything else is gone: the spawn is refused as `ParcelUnavailable`,
//! as a retired lot's is (section 15, row 15: free parcels are previews).
//!
//! **A lot at a landing** (`PARCEL-28`, `docs/parcels.md` section 20.28; every class since round
//! UN3 of `PARCEL-42`, section 20.33). A building growth lands on one free parcel (a house, a row
//! house, a shop, a factory, an authored site) stands on the lot `parcels::lot::landing_lot` cuts
//! of it for its need's rectangle, when there is one and the pose stands on it
//! ([`landing_pose`]); else on the whole parcel. Since `PARCEL-77` (section 10 as amended) a
//! building on a joined plot of the box split takes a lot of it the same way, the lot function's
//! rules on the node's polygon as it stands ([`lot_on_node`]). A strips' group is taken whole,
//! but on a land use that takes turns (`PARCEL-86`, section 20.34) it gives a lot too, and a rest
//! too narrow for a parcel goes to the free parcel beside the group (`lot::group_lot`); with none
//! beside, the group is taken whole.
//! The scan (its walk of joined plots too), the queued spawn's plot ([`landing_plot`]), the
//! alternative and the proposed site's pose all go through it, so they agree. At the spawn's
//! minute the book's trial decides (`ParcelBook::add_built_lot`): a refused lot is resolved
//! again on the whole plot.

mod kept;

use crate::simulation::zoning::ZoningProfileRegistry;
use super::super::super::geometry::frontage_side_offset_m;
use super::{
    NeedKey, ParcelNeed, ParcelPose, ParcelSlot, ParcelSlotRejection, climb, parcel_need,
    parcel_pose, plot_of,
};
use crate::simulation::buildings::allocator::placement::{
    BuildingSiteEnvironment, DemandSpawnCandidateSortBuckets, DemandSpawnCandidateSortKey,
    ResolvedPlacement, SpawnProfileAssetCandidates, spawn_selection_key,
};
use crate::simulation::buildings::allocator::{
    BuildingAllocator, DemandSpawnPlacementRejection, LandId, LandKind,
};
use crate::simulation::economy::definitions::{
    ResourceRuntimeId, RuntimeEconomyCatalog, RuntimeEconomyTuning,
};
use crate::simulation::economy::demand::{
    DemandSpawnAction, DemandSpawnCandidate, private_zone_index,
};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::RoadbedSystem;
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::book::free::OrderedPlot;
use crate::simulation::parcels::book::{ParcelBook, PlotToBuild};
use crate::simulation::parcels::check::lot_flags;
use crate::simulation::parcels::frontage::Cut;
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::joined::PlotRequest;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::lot::{GroupEnds, LotScratch, group_lot};
use crate::simulation::parcels::plot::PlotChoice;
use crate::simulation::parcels::place::Plot;
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::parcels::types::{Block, SplitMethod};
use crate::simulation::terrain::TerrainSystem;
use crate::simulation::zoning::{ZoneType};
use godot::prelude::Vector2;
use kept::KeptScans;
pub(crate) use kept::KeptBlockScans;
use rayon::prelude::*;
use std::collections::BTreeMap;

/// Whether the land `land` is free for a planned or queued spawn: a free parcel key the book
/// holds once (section 19.5). A zoning lot (none exists since `PARCEL-12` round Z2a1), a built
/// parcel, no land, or a free key without a book is not. `O(log P)`.
pub fn free_land_available(land: LandId, parcels: Option<&ParcelBook>) -> bool {
    match land.kind() {
        LandKind::Free(key) => parcels.is_some_and(|book| book.free_parcel(key).is_some()),
        LandKind::Built(_) | LandKind::None => false,
    }
}

/// The plot a building with `need` on the free land `key` stands on now (module documentation):
/// the free parcel `key` when the need fits it at its frontage by its placement's fit
/// ([`ParcelNeed::rule`]), else the plot of its block that `key` names in the order of the
/// need's plots (`ParcelBook::plot_order`, round NP2). `None` when the key names no single free
/// parcel, is not zoned, or names no plot now. Adopt first. One fit; for a joined plot, the
/// order's cost up to the plot named (at most every plot of the order).
pub fn free_land_plot(
    book: &ParcelBook,
    key: u64,
    need: &ParcelNeed<'_>,
    scratch: &mut RectScratch,
) -> Option<PlotToBuild> {
    let found = book.free_parcel(key)?;
    let land_use = found.land_use?;
    let single = book.free_parcel_to_build(key)?;
    if need.fits(found.parcel.kind, &single, scratch) {
        return Some(single);
    }
    let mut order = book.plot_order(found.block, &joined_request(need, found.block), land_use)?;
    let plot = order.find(|o| o.name == Some(found.index))?.plot;
    book.plot_to_build(found.block, &plot, land_use)
}

/// The plot a building with `need` lands on from the free land `key` (module documentation, a
/// lot at a landing): [`free_land_plot`]'s plot, cut to the lot [`landing_pose`] cuts of it, with
/// the rest it leaves (`PlotToBuild::rest`), when the plot is the one free parcel `key` or a
/// joined plot that gives lots ([`lot_on_node`]) and the pose stands on the lot;
/// else [`free_land_plot`]'s plot whole. Adopt first. [`free_land_plot`]'s cost, and on such a
/// plot [`landing_pose`]'s.
pub fn landing_plot(
    book: &ParcelBook,
    key: u64,
    need: &ParcelNeed<'_>,
    graph: &RegionGraph,
    lot: &mut LotScratch,
    scratch: &mut RectScratch,
) -> Option<PlotToBuild> {
    let mut plot = free_land_plot(book, key, need, scratch)?;
    let one = plot.key == key && plot.parcels.len() == 1;
    if one || lot_on_node(&plot) {
        cut_to_lot(book, &mut plot, need, graph, lot, scratch);
    }
    Some(plot)
}

/// `plot` cut to the lot [`landing_pose`] cuts of it for `need`, with the rest it leaves
/// (`PlotToBuild::rest`) and the parcel it goes to (`PlotToBuild::beside`), when the pose stands
/// on the lot; else left whole: what a landing does to a free parcel or a joined plot that gives
/// lots ([`landing_plot`]) and what the lot query's rows of joined plots read (`PARCEL-77`).
/// Adopt first. [`landing_pose`]'s cost and the copies of the block's normal form, the lot and
/// its rest.
pub(crate) fn cut_to_lot(
    book: &ParcelBook,
    plot: &mut PlotToBuild,
    need: &ParcelNeed<'_>,
    graph: &RegionGraph,
    lot: &mut LotScratch,
    scratch: &mut RectScratch,
) {
    let Some(block) = book.block(plot.block) else {
        return;
    };
    let Ok(whole) = Block::new(&block.input) else {
        return;
    };
    // the pose is the placement's to stand again on the plot as cut
    let (on_lot, _) = pose_on_lot(book, plot, need, (block, &whole), graph, lot, scratch);
    if on_lot {
        plot.polygon.clone_from(&lot.lot);
        plot.front.clone_from(&lot.lot_front);
        plot.rest = Some(lot.rest.clone());
        plot.beside = lot.beside;
    }
}

/// Whether a landing on `plot` may take a lot of it beyond one free parcel: a joined plot of the
/// box split (`docs/parcels.md` section 10 as amended by `PARCEL-77`), the lot function's rules
/// on the node's polygon as it stands, or a strips' group of a land use that takes turns
/// (`PARCEL-86`, section 20.34). Any other strips' group (10.2) is taken whole. `O(1)`.
pub(crate) fn lot_on_node(plot: &PlotToBuild) -> bool {
    plot.parcels.len() > 1
        && (Cut::of(plot.land_use).profile().method == SplitMethod::BoxSplit
            || plot.land_use.profile().takes_turns())
}

// The pose of `need` on `plot` of `road_block` (in normal form `whole`) as [`landing_pose`]
// stands it (`true`: on the lot left in `lot` with its rest): what a landing and the scan's walk
// of joined plots share, so they agree. The lot's and the rest's street flags are read against
// the block the plot's parcels' cut was given, as the plot's own (round BG1). [`landing_pose`]'s
// cost.
fn pose_on_lot(
    book: &ParcelBook,
    plot: &PlotToBuild,
    need: &ParcelNeed<'_>,
    (road_block, whole): (&RoadBlock, &Block),
    graph: &RegionGraph,
    lot: &mut LotScratch,
    scratch: &mut RectScratch,
) -> (bool, Result<ParcelPose, ParcelSlotRejection>) {
    let whole = (book.free_block(plot.block))
        .and_then(|entry| entry.cut.given_block(*plot.parcels.first()? as usize))
        .unwrap_or(whole);
    let land = (plot.key, plot.generation);
    let (on, ends) = (plot_of(plot), plot.ends.as_ref());
    landing_pose(need, &on, ends, land, road_block, whole, plot.land_use, graph, lot, scratch)
}

/// The pose of `need` on the free parcel `plot` (its whole polygon and street flags) of
/// `road_block` (in normal form `whole`), zoned `land_use` (`docs/parcels.md` section 20.28,
/// rules 1 to 5, for every class since round UN3, 20.33): on the lot `landing_lot` cuts of the
/// parcel for the need's rectangle ([`ParcelNeed::rect`]), when it finds one and `parcel_pose`
/// stands on it (`true`, the lot and its rest left in `lot`); else on the whole parcel as before
/// (`false`). A strips' group of a land use that takes turns comes with its `ends`, and is cut by
/// `group_lot` (section 20.34); `None` for any other plot. What the scan, a queued spawn's plot,
/// the alternative and the proposed site's pose share, so they agree. Bound: the lot function's
/// (its exact early test `O(f n)`; past it one rectangle fit, and per end one clip and three
/// fits) and one or two poses; no allocation beyond the scratches' growth.
#[allow(clippy::too_many_arguments)]
pub fn landing_pose(
    need: &ParcelNeed<'_>,
    plot: &Plot<'_>,
    ends: Option<&GroupEnds>,
    land: (u64, u32),
    road_block: &crate::simulation::parcels::blocks::RoadBlock,
    whole: &Block,
    land_use: LandUse,
    graph: &RegionGraph,
    lot: &mut LotScratch,
    scratch: &mut RectScratch,
) -> (bool, Result<ParcelPose, ParcelSlotRejection>) {
    // a wedge on a turning circle's rim is one lot, taken whole (`ROAD-149`)
    if plot.on_rim(&road_block.input) {
        return (false, parcel_pose(need, plot, land, road_block, graph, scratch));
    }
    let r = need.rect();
    let profile = Cut::of(land_use).profile();
    #[cfg(any(test, feature = "test-support"))]
    ScanCounts::add_lot(LotCount::Asked);
    #[cfg(any(test, feature = "test-support"))]
    if crate::simulation::parcels::lot::lot_out_of_reach(
        plot.polygon,
        plot.front,
        crate::simulation::parcels::lot::lot_reach(&profile, r.width, ends),
    ) {
        ScanCounts::add_lot(LotCount::Early);
    }
    let rect = (r.width, r.depth);
    let cut = group_lot(whole, plot.polygon, plot.front, &profile, rect, ends, lot);
    if cut.is_ok() {
        #[cfg(any(test, feature = "test-support"))]
        ScanCounts::add_lot(LotCount::Cut);
        let on = Plot {
            origin: plot.origin,
            polygon: &lot.lot,
            front: &lot.lot_front,
        };
        if let Ok(pose) = parcel_pose(need, &on, land, road_block, graph, scratch) {
            #[cfg(any(test, feature = "test-support"))]
            ScanCounts::add_lot(LotCount::Posed);
            return (true, Ok(pose));
        }
    }
    (false, parcel_pose(need, plot, land, road_block, graph, scratch))
}

/// The request growth asks a block's joined plot with: the need's rectangle and its
/// placement's fit ([`ParcelNeed::rule`], round NP2), keyed by the block's key, so the scan, a
/// later read of the same land and the lot query's causes ask the same thing. O(1).
pub fn joined_request(need: &ParcelNeed<'_>, block: u64) -> PlotRequest {
    let rect = need.rect();
    PlotRequest {
        rule: need.rule(),
        ..PlotRequest::for_rect(rect.width, rect.depth, block)
    }
}

// One land use's assets as the scan reads them: its zoning profile, its zone, and the legal
// assets with a need, each with its place in the profile's candidates, its need on the land use
// (a house's generated plot on residential low) and its commercial priority.
struct UseAssets<'a> {
    profile: u16,
    zone_type: ZoneType,
    zone_index: usize,
    assets: Vec<(usize, ParcelNeed<'a>, usize)>,
    // where this land use's assets start in a block's `fits` flags
    offset: usize,
}

// What one worker reuses across the blocks it scans: nothing here is allocated per parcel once
// the buffers have grown.
#[derive(Default)]
struct Scratch {
    rect: RectScratch,
    front: Vec<bool>,
    // the poses of the distinct needs tried on one parcel
    poses: Vec<(NeedKey, Result<ParcelPose, ParcelSlotRejection>)>,
    // per asset of the block's land uses: whether its need fits a single free parcel
    fits: Vec<bool>,
    // per free parcel of the block: 0 not offered, 1 offered and unresolved, 2 resolved (a
    // candidate of its own, a member of a joined plot's, or no asset to try)
    state: Vec<u8>,
    // the asset id of the placement being tried, and what its solves read
    solves: Solves,
    // the lot function's buffers (a lot at a landing)
    lot: LotScratch,
    // per free parcel of the block, on a land use that takes turns: the best asset for its land
    // so far, alone or on the joined plot it names
    turns: Vec<Option<Turn>>,
}

// The asset id of the placement being tried, its buffer reused, and the interval that holds every
// one the neighbour band of a site solve started from (`prepare_site_support_cached`).
struct Solves {
    asset: String,
    starts: (f32, f32),
    // the corners of the lots and pads tried: the kept scans' premise that they lie in the
    // block's free parcels
    #[cfg(any(test, feature = "test-support"))]
    tried: Vec<Vector2>,
}

impl Solves {
    // The interval of no solve.
    const NONE: (f32, f32) = (f32::INFINITY, f32::NEG_INFINITY);
}

impl Default for Solves {
    fn default() -> Self {
        Self {
            asset: String::new(),
            starts: Self::NONE,
            #[cfg(any(test, feature = "test-support"))]
            tried: Vec::new(),
        }
    }
}

// The best asset found for a land so far: its place among the profile's candidates, its
// commercial priority (with the candidate, the land and the generation they give its selection
// key, compared again without a copy) and its sort key.
type Best = (usize, usize, DemandSpawnCandidateSortKey);

// The best asset for a land that takes turns, and the joined plot it stands on: the place of its
// need among the needs walked and of the plot in that need's walk; `None` on the parcel alone.
type Turn = (Best, Option<(u32, u32)>);

// One distinct need's plots as the scan walked them: every plot of its order, each placed once,
// and the places of those with a name that stand, least land first.
type Asked = (NeedKey, Vec<Walked>, Vec<u32>);

// The block a scan's walk of joined plots reads: its key, the land use, the road block and its
// normal form.
type WalkedBlock<'a> = (u64, LandUse, &'a RoadBlock, &'a Block);

impl BuildingAllocator {
    /// The candidates of growth on painted land for one zone slot (section 19.3, "a growth
    /// hour", steps 1 and 2): for every painted block, in parallel, each free parcel zoned with a
    /// land use of the zone (`only`, or every zone) offers its preferred asset among the legal
    /// assets whose need fits it, by today's selection tuple with the parcel's land and the
    /// block's generation; an asset whose need fits no single free parcel of its land use in
    /// the block is offered the joined plot the picking rule gives it (on a land use that takes
    /// turns every asset is weighed on every joined plot it stands on, module documentation).
    /// Each candidate carries the
    /// road edge, side and place along it of its attachment, so it sorts with the cell lots'.
    /// Writes nothing: the site solves go to the shared feasibility cache, as the lots' do.
    ///
    /// A block's candidates are kept between hours and scanned again only when what its scan
    /// reads moved (`PERF-46`, module [`kept`]); the second value is whether any block's
    /// moved, came or went since this scan's last. The result does not depend on what was kept:
    /// each candidate's sort key is a total order over the land.
    ///
    /// Bound with nothing moved: `O(B log B + C)` for the `B` painted blocks and `C` candidates,
    /// allocating the merged list alone. For the blocks scanned: `O(F x N + J)` placements for
    /// the `F` free parcels of those blocks, the `N`
    /// distinct needs of their land uses' assets and the `J` joined plots walked (per block and
    /// distinct need, for the needs that fit no single free parcel, every plot of its order,
    /// each placed once: one lot function and at most two poses, and the walk's sort by land
    /// `O(J log J)`; rounds NP2 and P77-L4), each one fit, the attachment and a cached site solve
    /// per asset tried on it (an asset on a joined plot at most one a plot of its need's order);
    /// on a land use that takes turns the `J` are those of every need no parcel carries where the
    /// plot lies, at most `5 F` a need (a parcel lies in at most two pairs and three threes of
    /// neighbours), and `O(J x A)` key comparisons;
    /// `O(B / p)` over the `B` painted blocks. With nothing painted: `O(1)`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::simulation::buildings::allocator::placement) fn collect_parcel_spawn_candidates(
        &self,
        book: &ParcelBook,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        priorities: &[(ResourceRuntimeId, f32)],
        environment: BuildingSiteEnvironment<'_>,
        assets_by_profile: &BTreeMap<u16, SpawnProfileAssetCandidates>,
        only: Option<ZoneType>,
    ) -> (DemandSpawnCandidateSortBuckets, bool) {
        if book.painted_block_count() == 0 {
            self.kept_scans.clear();
            return (DemandSpawnCandidateSortBuckets::default(), true);
        }
        let table = self.use_assets(profiles, catalog, priorities, assets_by_profile, only);
        let total = table
            .iter()
            .flatten()
            .map(|u| u.assets.len())
            .sum::<usize>();
        let blocks: Vec<(u64, u64)> = (book.painted_blocks_stamped())
            .filter(|(_, entry, _)| {
                let free = &entry.cut.land_use[..entry.cut.free as usize];
                free.iter()
                    .flatten()
                    .any(|u| table[u.id() as usize].is_some())
            })
            .map(|(key, _, stamp)| (key, stamp))
            .collect();
        let scan = |s: &mut Scratch, key: u64| {
            let mut found = DemandSpawnCandidateSortBuckets::default();
            s.solves.starts = Solves::NONE;
            #[cfg(any(test, feature = "test-support"))]
            s.solves.tried.clear();
            self.scan_block(
                key,
                book,
                &table,
                total,
                zone_cell_m,
                graph,
                environment,
                assets_by_profile,
                s,
                &mut found,
            );
            #[cfg(any(test, feature = "test-support"))]
            kept::assert_in_parcels(book, key, &s.solves.tried);
            (found, s.solves.starts)
        };
        // A stale road surface or site list refuses solves that stand a moment later: nothing
        // is kept of such a scan, and what is kept waits for the next.
        let keeps =
            environment.road_surface.is_current() && self.building_sites.len() == self.buildings.len();
        let mut kept = if keeps {
            self.kept_scans.take()
        } else {
            KeptScans::default()
        };
        kept.follow(self, book, graph, environment, zone_cell_m);
        let held = kept.scan_of(only, &table, assets_by_profile);
        let stale: Vec<(u64, u64)> = (blocks.iter().copied())
            .filter(|&(key, stamp)| !held.holds(key, stamp, book.built().releases(key)))
            .collect();
        // Test builds: every kept block equals its scan made now.
        #[cfg(any(test, feature = "test-support"))]
        if crate::debug::work::city_checks() {
            crate::thread_pools::install(|| {
                (blocks.par_iter())
                    .filter(|block| stale.binary_search(block).is_err())
                    .for_each_init(Scratch::default, |s, &(key, _)| {
                        let (found, starts) = scan(s, key);
                        held.assert_equals(key, &found, starts);
                    });
            });
        }
        let mut moved = !stale.is_empty();
        if moved {
            let fresh: Vec<_> = crate::thread_pools::install(|| {
                (stale.par_iter())
                    .map_init(Scratch::default, |s, &(key, _)| scan(s, key))
                    .collect()
            });
            for (&(key, stamp), (found, starts)) in stale.iter().zip(fresh) {
                held.keep(key, stamp, book.built().releases(key), found, starts);
            }
        }
        moved |= held.keep_only(&blocks);
        let out = held.merged();
        #[cfg(any(test, feature = "test-support"))]
        self.kept_scans.count(stale.len());
        crate::debug_log!(
            "spawn",
            "parcel_scan only={:?} blocks={} scanned={}",
            only,
            blocks.len(),
            stale.len(),
        );
        if keeps {
            self.kept_scans.put(kept);
        }
        (out, moved)
    }

    // The scan's table of land uses, by land use id: `None` for a land use of another zone.
    // `O(9 A)` for the `A` assets of a profile.
    fn use_assets(
        &self,
        profiles: &ZoningProfileRegistry,
        catalog: &RuntimeEconomyCatalog,
        priorities: &[(ResourceRuntimeId, f32)],
        assets_by_profile: &BTreeMap<u16, SpawnProfileAssetCandidates>,
        only: Option<ZoneType>,
    ) -> [Option<UseAssets<'_>>; 10] {
        let mut table: [Option<UseAssets<'_>>; 10] = Default::default();
        let mut offset = 0;
        for use_ in LandUse::ALL {
            let (zone_type, density) = use_.zoning();
            if only.is_some_and(|only| only != zone_type) {
                continue;
            }
            let (Some(zone_index), Some(profile)) = (
                private_zone_index(zone_type),
                profiles
                    .runtime_id_for_zone_density(zone_type, density),
            ) else {
                continue;
            };
            let candidates = assets_by_profile.get(&profile);
            let mut assets: Vec<(usize, ParcelNeed<'_>, usize)> = (candidates.into_iter())
                .flat_map(|c| c.candidates.iter().enumerate())
                .filter(|(_, c)| !c.params.retired_corner_side)
                .filter_map(|(i, c)| {
                    let need = parcel_need(self.registry.get(&c.qualified_id)?, use_)?;
                    let priority = if zone_type == ZoneType::Commercial {
                        self.commercial_priority(catalog, priorities, &c.qualified_id)
                    } else {
                        0
                    };
                    Some((i, need, priority))
                })
                .collect();
            // Only the order of the priorities is read: their dense ranks, so a kept block
            // stands while the order does (`PERF-46`).
            if zone_type == ZoneType::Commercial {
                let mut ranks: Vec<usize> = assets.iter().map(|a| a.2).collect();
                ranks.sort_unstable();
                ranks.dedup();
                for asset in &mut assets {
                    asset.2 = ranks.partition_point(|&p| p < asset.2);
                }
            }
            let n = assets.len();
            table[use_.id() as usize] = Some(UseAssets {
                profile,
                zone_type,
                zone_index,
                assets,
                offset,
            });
            offset += n;
        }
        table
    }

    // One painted block's candidates (see `collect_parcel_spawn_candidates`).
    #[allow(clippy::too_many_arguments)]
    fn scan_block(
        &self,
        key: u64,
        book: &ParcelBook,
        table: &[Option<UseAssets<'_>>; 10],
        total: usize,
        zone_cell_m: f32,
        graph: &RegionGraph,
        environment: BuildingSiteEnvironment<'_>,
        assets_by_profile: &BTreeMap<u16, SpawnProfileAssetCandidates>,
        s: &mut Scratch,
        out: &mut DemandSpawnCandidateSortBuckets,
    ) {
        let (Some(entry), Some(road_block)) = (book.free_block(key), book.block(key))
        else {
            return;
        };
        let Ok(whole) = Block::new(&road_block.input) else {
            return;
        };
        let cut = &entry.cut;
        let free = cut.free as usize;
        let generation = book.built().releases(key);
        s.state.clear();
        s.state.resize(free, 0);
        s.fits.clear();
        s.fits.resize(total, false);
        s.turns.clear();
        s.turns.resize(free, None);
        let mut uses = [false; 10];
        // Single parcels, in the cut's order.
        for i in 0..free {
            let Some(use_) = cut.land_use[i] else {
                continue;
            };
            let Some(ua) = table[use_.id() as usize].as_ref() else {
                continue;
            };
            let land = entry.keys[i];
            // a key held twice is not offered (section 19.5)
            if book.free_parcel(land).is_none() {
                continue;
            }
            out.availability[ua.zone_index].free_lots += 1;
            out.parcel_lands.push(land);
            uses[use_.id() as usize] = true;
            s.state[i] = 1;
            let Some(candidates) =
                (assets_by_profile.get(&ua.profile)).filter(|_| !ua.assets.is_empty())
            else {
                out.availability[ua.zone_index].missing_asset_lots += 1;
                s.state[i] = 2;
                continue;
            };
            let polygon = &cut.parcels[i].polygon;
            // the frontage a building is placed with: the curb the parcel's own cut zones, on
            // the block the kernel was given (round BG1)
            let whole = cut.given_block(i).unwrap_or(&whole);
            lot_flags(whole, cut.parcels[i].kind, polygon, &mut s.front);
            let plot = Plot {
                origin: road_block.origin,
                polygon,
                front: &s.front,
            };
            s.poses.clear();
            let mut best: Option<Best> = None;
            for (k, &(ci, need, priority)) in ua.assets.iter().enumerate() {
                let need_key = need.key();
                let pose = match s.poses.iter().find(|(n, _)| *n == need_key) {
                    Some((_, pose)) => *pose,
                    None => {
                        let land = (land, generation);
                        let (_, pose) = landing_pose(
                            &need,
                            &plot,
                            None,
                            land,
                            road_block,
                            whole,
                            use_,
                            graph,
                            &mut s.lot,
                            &mut s.rect,
                        );
                        s.poses.push((need_key, pose));
                        pose
                    }
                };

                if !matches!(pose, Err(ParcelSlotRejection::NoFit)) {
                    s.fits[ua.offset + k] = true;
                }
                let Ok(pose) = pose else {
                    continue;
                };
                let tried = Tried {
                    candidates,
                    profile: ua.profile,
                    land,
                    generation,
                    zone_cell_m,
                };
                self.try_parcel_asset(
                    &tried,
                    ci,
                    priority,
                    (&need, &pose),
                    graph,
                    environment,
                    &mut s.solves,
                    &mut best,
                );
            }
            #[cfg(any(test, feature = "test-support"))]
            ScanCounts::add(ua.assets.len(), s.poses.len());
            if use_.profile().takes_turns() {
                // weighed against the joined plots the land names, below
                s.turns[i] = best.map(|best| (best, None));
                continue;
            }
            if let Some((ci, _, sort_key)) = best {
                let asset_id = candidates.candidates[ci].qualified_id.clone();
                out.push_zone_type(ua.zone_type, sort_key, candidate_of(land, asset_id));
                s.state[i] = 2;
            }
        }
        // Joined plots, for the assets whose need fits no single free parcel of their land use:
        // each walks its need's plots by the land each offers, least first and equal lands in the
        // picking rule's order, and is offered on the first it stands on, at that plot's name
        // (module documentation, the next joined plot and the land taken).
        for use_ in LandUse::ALL {
            if !uses[use_.id() as usize] {
                continue;
            }
            let Some(ua) = table[use_.id() as usize].as_ref() else {
                continue;
            };
            let Some(candidates) = assets_by_profile.get(&ua.profile) else {
                continue;
            };
            if use_.profile().takes_turns() {
                let block = (key, use_, road_block, &whole);
                self.take_turns(
                    block, book, ua, candidates, zone_cell_m, graph, environment, s, out,
                );
                continue;
            }
            // by land: the best asset and its plot's parcels
            let mut joined: Vec<(u64, Best, Vec<u32>)> = Vec::new();
            let mut asked: Vec<Asked> = Vec::new();
            for (k, &(ci, need, priority)) in ua.assets.iter().enumerate() {
                if s.fits[ua.offset + k] {
                    continue;
                }
                let to = (key, use_, road_block, &whole);
                let at = walk_plots(book, &need, to, graph, (&mut s.lot, &mut s.rect), &mut asked);
                let (_, walked, least) = &asked[at];
                // a plot with no name, or refused by its plot or its pose, is not in `least`
                for &j in least {
                    let (Some(name), Some((plot, pose, _))) =
                        (walked[j as usize].name, &walked[j as usize].placed)
                    else {
                        continue;
                    };
                    // one parcel is taken when one will do: a single parcel's candidate stands
                    if s.state.get(name as usize) != Some(&1) {
                        break;
                    }
                    let land = entry.keys[name as usize];
                    let tried = Tried {
                        candidates,
                        profile: ua.profile,
                        land,
                        generation: plot.generation,
                        zone_cell_m,
                    };
                    let placed = (&need, pose);
                    let stands =
                        self.stand_parcel_asset(&tried, ci, placed, graph, environment, &mut s.solves);
                    let Some(sort_key) = stands else {
                        // refused by the site solve: the next plot
                        continue;
                    };
                    let mine = (ci, priority, sort_key);
                    match joined.iter().position(|j| j.0 == land) {
                        Some(at) => {
                            let (b, p, _) = joined[at].1;
                            if selection_key(&tried, ci, priority) < selection_key(&tried, b, p) {
                                joined[at].1 = mine;
                                joined[at].2.clone_from(&plot.parcels);
                            }
                        }
                        None => joined.push((land, mine, plot.parcels.clone())),
                    }
                    break;
                }
            }
            joined.sort_unstable_by_key(|j| j.0);
            for (land, (ci, _, sort_key), members) in joined {
                let asset_id = candidates.candidates[ci].qualified_id.clone();
                out.push_zone_type(ua.zone_type, sort_key, candidate_of(land, asset_id));
                for m in members {
                    if let Some(state) = s.state.get_mut(m as usize) {
                        *state = 2;
                    }
                }
            }
        }
        for (i, &state) in s.state.iter().enumerate() {
            if state == 1
                && let Some(ua) = cut.land_use[i].and_then(|u| table[u.id() as usize].as_ref())
            {
                out.availability[ua.zone_index].unusable_lots += 1;
            }
        }
    }

    // The candidates of one block's free parcels of a land use that takes turns (module
    // documentation, every family gets its turn): the single parcels' bests of `s.turns` weighed
    // against every asset of `ua` on every joined plot it stands on, at the plot's name, by the
    // selection key; then one candidate a land with a best, in the cut's order. A plot of one
    // parcel is not weighed again. A joined plot's members count as resolved, as a joined
    // candidate's do elsewhere; a member with a candidate of its own keeps it, and the spawn's
    // minute refuses the later of the two. `O(J x A)` key comparisons and at most one cached
    // site solve per win; no allocation beyond the walked plots'.
    #[allow(clippy::too_many_arguments)]
    fn take_turns(
        &self,
        block: WalkedBlock<'_>,
        book: &ParcelBook,
        ua: &UseAssets<'_>,
        candidates: &SpawnProfileAssetCandidates,
        zone_cell_m: f32,
        graph: &RegionGraph,
        environment: BuildingSiteEnvironment<'_>,
        s: &mut Scratch,
        out: &mut DemandSpawnCandidateSortBuckets,
    ) {
        let (key, use_, ..) = block;
        let Some(entry) = book.free_block(key) else {
            return;
        };
        let mut asked: Vec<Asked> = Vec::new();
        for &(ci, need, priority) in &ua.assets {
            let at = walk_plots(book, &need, block, graph, (&mut s.lot, &mut s.rect), &mut asked);
            let (_, walked, least) = &asked[at];
            for &j in least {
                let (Some(name), Some((plot, pose, _))) =
                    (walked[j as usize].name, &walked[j as usize].placed)
                else {
                    continue;
                };
                // a single parcel was tried above; a land not offered takes nothing
                if plot.parcels.len() < 2 || s.state[name as usize] != 1 {
                    continue;
                }
                let tried = Tried {
                    candidates,
                    profile: ua.profile,
                    land: entry.keys[name as usize],
                    generation: plot.generation,
                    zone_cell_m,
                };
                let turn = &mut s.turns[name as usize];
                let mut best = turn.map(|(best, _)| best);
                let before = best.map(|b| b.0);
                let placed = (&need, pose);
                self.try_parcel_asset(
                    &tried, ci, priority, placed, graph, environment, &mut s.solves, &mut best,
                );
                if best.map(|b| b.0) != before {
                    *turn = best.map(|best| (best, Some((at as u32, j))));
                }
            }
        }
        for i in 0..s.turns.len() {
            if entry.cut.land_use[i] != Some(use_) {
                continue;
            }
            let Some(((ci, _, sort_key), on)) = s.turns[i].take() else {
                continue;
            };
            let asset_id = candidates.candidates[ci].qualified_id.clone();
            out.push_zone_type(ua.zone_type, sort_key, candidate_of(entry.keys[i], asset_id));
            s.state[i] = 2;
            let plot = on.and_then(|(at, j)| asked[at as usize].1[j as usize].placed.as_ref());
            for &m in plot.map_or(&[][..], |(plot, ..)| &plot.parcels) {
                if let Some(state) = s.state.get_mut(m as usize) {
                    *state = 2;
                }
            }
        }
    }

    // Tries the candidate `ci` of `tried` with `need` at `pose` (`stand_parcel_asset`) and keeps
    // it in `best` when its selection key is the least so far; one whose key is not less than
    // `best`'s is not solved.
    #[allow(clippy::too_many_arguments)]
    fn try_parcel_asset(
        &self,
        tried: &Tried<'_>,
        ci: usize,
        priority: usize,
        placed: (&ParcelNeed<'_>, &ParcelPose),
        graph: &RegionGraph,
        environment: BuildingSiteEnvironment<'_>,
        solves: &mut Solves,
        best: &mut Option<Best>,
    ) {
        if best.is_some_and(|(b, p, _)| {
            selection_key(tried, b, p) <= selection_key(tried, ci, priority)
        }) {
            return;
        }
        if let Some(sort_key) =
            self.stand_parcel_asset(tried, ci, placed, graph, environment, solves)
        {
            *best = Some((ci, priority, sort_key));
        }
    }

    // Whether the candidate `ci` of `tried` stands with `need` at `pose`: the placement's checks
    // and the cached site solve, its sort key when it does. A house climbs its plot's ladder
    // (`climb`, `docs/parcels.md` section 21.18): a rung the slope refuses tries the next, at
    // most `LADDER_RUNGS`; on ground the first rung passes, nothing more than before. The asset
    // id is written into `solves`, which is reused: nothing is allocated here once it has grown.
    fn stand_parcel_asset(
        &self,
        tried: &Tried<'_>,
        ci: usize,
        (need, pose): (&ParcelNeed<'_>, &ParcelPose),
        graph: &RegionGraph,
        environment: BuildingSiteEnvironment<'_>,
        solves: &mut Solves,
    ) -> Option<DemandSpawnCandidateSortKey> {
        let candidate = &tried.candidates.candidates[ci];
        let asset = &mut solves.asset;
        asset.clear();
        asset.push_str(&candidate.qualified_id);
        let mut pose = *pose;
        let mut rungs = 0u64;
        let mut placement = None;
        let fits = climb(need, &mut pose, None, |pose| {
            rungs += 1;
            // the asset id moves from one rung's placement to the next: no allocation
            let id = placement.take().map_or_else(
                || std::mem::take(&mut *asset),
                |p: ResolvedPlacement| p.asset_id,
            );
            let at = placement.insert(parcel_placement(id, tried, candidate, pose, graph));
            #[cfg(any(test, feature = "test-support"))]
            self.note_tried(at, &mut solves.tried);
            self.check_parcel_placement(at, graph)?;
            (self.prepare_site_support_cached(at, graph, environment, &mut solves.starts))
                .map_err(ParcelSlotRejection::Site)
        })
        .is_ok();
        #[cfg(any(test, feature = "test-support"))]
        ScanCounts::add_rungs(rungs.saturating_sub(1));
        let placement = placement?;
        let sort_key = DemandSpawnCandidateSortKey::of_parcel(&placement);
        *asset = placement.asset_id;
        fits.then_some(sort_key)
    }

    // The commercial priority of `asset`: the first resource of `priorities` with unmet demand
    // it outputs, as the lots' selection ranks it. `O(R)`.
    fn commercial_priority(
        &self,
        catalog: &RuntimeEconomyCatalog,
        priorities: &[(ResourceRuntimeId, f32)],
        asset: &str,
    ) -> usize {
        priorities
            .iter()
            .position(|&(resource, unmet)| {
                unmet > 0.0 && self.asset_outputs_resource(catalog, asset, resource)
            })
            .unwrap_or(priorities.len())
    }

    /// Places the queued spawn `action` on its free land at its minute (section 19.3, step 4):
    /// the land's plot read now ([`free_land_plot`]; gone: `ParcelUnavailable`), resolved with
    /// every check of a placement on a parcel, the built parcel recorded in `book` and the
    /// building placed on it, its applicant stream seeded with `applicant_seed` (the queued
    /// spawn's free key) or the plot's key. Adopt first. The cost of `free_land_plot`,
    /// `resolve_parcel_slot` and `place_on_parcel`.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_parcel_spawn(
        &mut self,
        book: &mut ParcelBook,
        action: &DemandSpawnAction,
        applicant_seed: Option<u64>,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        graph: &RegionGraph,
        road_surface: &RoadbedSystem,
        terrain: &TerrainSystem,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
    ) -> Result<usize, DemandSpawnPlacementRejection> {
        let LandKind::Free(key) = action.parcel_id.kind() else {
            return Err(DemandSpawnPlacementRejection::ParcelUnavailable);
        };
        let entry = (self.registry.get(&action.asset_id))
            .ok_or(DemandSpawnPlacementRejection::AssetUnavailable)?;
        let land_use = (book.free_parcel(key).and_then(|found| found.land_use))
            .ok_or(DemandSpawnPlacementRejection::ParcelUnavailable)?;
        let need = parcel_need(entry, land_use)
            .ok_or(DemandSpawnPlacementRejection::AssetUnavailable)?;
        let mut scratch = RectScratch::default();
        let plot = landing_plot(book, key, &need, graph, &mut LotScratch::default(), &mut scratch)
            .ok_or(DemandSpawnPlacementRejection::ParcelUnavailable)?;
        let ground = (zone_cell_m, profiles, graph, road_surface, terrain);
        let slot = self.spawn_slot(book, &plot, action, applicant_seed, ground, catalog);
        if plot.rest.is_none() {
            return Ok(self.place_on_parcel(book, slot?, catalog, tuning));
        }
        // a lot (section 20.28): the book's trial decides; a refusal builds the whole parcel,
        // resolved again as today, and so does a lot the placement refuses (its site's support
        // or its drive on the lot: round UN3)
        if let Ok(slot) = slot
            && let Some(index) = self.place_on_lot(book, slot, &plot, catalog, tuning)
        {
            return Ok(index);
        }
        // the need again: the placement above borrowed the allocator
        let need = (self.registry.get(&action.asset_id))
            .and_then(|entry| parcel_need(entry, land_use))
            .ok_or(DemandSpawnPlacementRejection::AssetUnavailable)?;
        let whole = free_land_plot(book, key, &need, &mut scratch)
            .ok_or(DemandSpawnPlacementRejection::ParcelUnavailable)?;
        let slot = self.spawn_slot(book, &whole, action, applicant_seed, ground, catalog)?;
        Ok(self.place_on_parcel(book, slot, catalog, tuning))
    }

    // The slot of the queued spawn `action` on `plot`, every check of a placement on a parcel,
    // its applicant stream seeded with `applicant_seed` or the plot's key.
    fn spawn_slot(
        &self,
        book: &ParcelBook,
        plot: &PlotToBuild,
        action: &DemandSpawnAction,
        applicant_seed: Option<u64>,
        (zone_cell_m, profiles, graph, road_surface, terrain): (
            f32,
            &ZoningProfileRegistry,
            &RegionGraph,
            &RoadbedSystem,
            &TerrainSystem,
        ),
        catalog: &RuntimeEconomyCatalog,
    ) -> Result<ParcelSlot, DemandSpawnPlacementRejection> {
        let block = (book.block(plot.block))
            .ok_or(DemandSpawnPlacementRejection::ParcelUnavailable)?;
        let mut slot = self
            .resolve_parcel_slot(
                &action.asset_id,
                plot,
                block,
                zone_cell_m,
                profiles,
                graph,
                road_surface,
                terrain,
                catalog,
            )
            .map_err(placement_rejection)?;
        if let Some(seed) = applicant_seed {
            slot.key = seed;
        }
        Ok(slot)
    }

    /// A legal alternative to a rejected project on the same free land (19.16 site 8): the
    /// least selection tuple among the land's other accepted assets, each on the plot its own
    /// need takes from the land now ([`free_land_plot`]). `None` when the land is gone or no
    /// other asset resolves. `O(A)` plots and placements for the `A` assets of its profile.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::simulation::buildings::allocator::placement) fn parcel_spawn_alternative(
        &self,
        preferred: &DemandSpawnAction,
        key: u64,
        book: &ParcelBook,
        assets_by_profile: &BTreeMap<u16, SpawnProfileAssetCandidates>,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        priorities: &[(ResourceRuntimeId, f32)],
        environment: BuildingSiteEnvironment<'_>,
        mut accepts: impl FnMut(&str) -> bool,
    ) -> Option<DemandSpawnAction> {
        let found = book.free_parcel(key)?;
        let land_use = found.land_use?;
        let (zone_type, density) = land_use.zoning();
        let profile = profiles
            .runtime_id_for_zone_density(zone_type, density)?;
        let candidates = assets_by_profile.get(&profile)?;
        let generation = book.built().releases(found.block);
        let block = book.block(found.block)?;
        let mut scratch = RectScratch::default();
        let mut lot = LotScratch::default();
        let mut solves = Solves::default();
        let mut best = None;
        for (ci, candidate) in candidates.candidates.iter().enumerate() {
            let id = candidate.qualified_id.as_str();
            if candidate.params.retired_corner_side || id == preferred.asset_id || !accepts(id) {
                continue;
            }
            let Some(need) = (self.registry.get(id)).and_then(|entry| parcel_need(entry, land_use))
            else {
                continue;
            };
            let Some(plot) = landing_plot(book, key, &need, graph, &mut lot, &mut scratch) else {
                continue;
            };
            let land = (plot.key, plot.generation);
            let Ok(pose) = parcel_pose(&need, &plot_of(&plot), land, block, graph, &mut scratch)
            else {
                continue;
            };
            let priority = if zone_type == ZoneType::Commercial {
                self.commercial_priority(catalog, priorities, id)
            } else {
                0
            };
            let tried = Tried {
                candidates,
                profile,
                land: key,
                generation,
                zone_cell_m,
            };
            self.try_parcel_asset(
                &tried,
                ci,
                priority,
                (&need, &pose),
                graph,
                environment,
                &mut solves,
                &mut best,
            );
        }
        let (ci, ..) = best?;
        Some(DemandSpawnAction {
            parcel_id: preferred.parcel_id,
            asset_id: candidates.candidates[ci].qualified_id.clone(),
        })
    }

    /// The pose and street of `asset_id` proposed on the free land `key` (module
    /// documentation): its centre, the direction to its street, and its road edge and side, as
    /// the placement at its minute would stand it if nothing changes. What a proposed site's
    /// door is derived from (19.16 site 1). `None` when the land is gone or the asset does not
    /// stand on its plot. A house or a shop on its recipe's land stands on its generated plot:
    /// its plot choice comes with the pose (`None` for an authored site), a house's the ladder's
    /// first rung (its street's line with its own walk); on a slope the placement may take a
    /// later rung, further back on the same street side (`docs/parcels.md` section 21.18). The
    /// cost of
    /// [`free_land_plot`] and one pose.
    #[allow(clippy::type_complexity)]
    pub fn free_land_pose(
        &self,
        book: &ParcelBook,
        key: u64,
        asset_id: &str,
        graph: &RegionGraph,
    ) -> Option<(Vector2, Vector2, (usize, i8), Option<PlotChoice>)> {
        let land_use = book.free_parcel(key)?.land_use?;
        let need = parcel_need(self.registry.get(asset_id)?, land_use)?;
        let mut scratch = RectScratch::default();
        let plot = landing_plot(book, key, &need, graph, &mut LotScratch::default(), &mut scratch)?;
        let block = book.block(plot.block)?;
        let land = (plot.key, plot.generation);
        let pose = parcel_pose(&need, &plot_of(&plot), land, block, graph, &mut scratch).ok()?;
        Some((pose.center, pose.facing, (pose.edge_idx, pose.side), pose.choice))
    }
}

// One plot of a need's order as the scan walked it: its name, and the plot to build with the
// need's pose on it and the land it offers (twice its area, mm2) when both stand (`None`:
// refused by its plot or its pose, or no name).
struct Walked {
    name: Option<u32>,
    placed: Option<(PlotToBuild, ParcelPose, i128)>,
}

impl Walked {
    // `ordered` of the block `key` zoned `land_use` (its road block `road_block`) with `need`'s
    // pose: the plot to build with its frontage, and one pose, as the landing reads them.
    // A joined plot that gives lots (`lot_on_node`) is posed as a landing poses it: on its lot
    // when the lot stands, else whole (`pose_on_lot`, `PARCEL-77`); the land it offers is then
    // the lot's, read in the worker's buffers: nothing is copied for it.
    fn of(
        book: &ParcelBook,
        ordered: OrderedPlot,
        (key, land_use, road_block, whole): WalkedBlock<'_>,
        need: &ParcelNeed<'_>,
        graph: &RegionGraph,
        (lot, scratch): (&mut LotScratch, &mut RectScratch),
    ) -> Walked {
        #[cfg(any(test, feature = "test-support"))]
        ScanCounts::add_joined();
        let placed = ordered.name.and_then(|_| {
            let plot = book.plot_to_build(key, &ordered.plot, land_use)?;
            let (on_lot, pose) = if lot_on_node(&plot) {
                pose_on_lot(book, &plot, need, (road_block, whole), graph, lot, scratch)
            } else {
                let land = (plot.key, plot.generation);
                (false, parcel_pose(need, &plot_of(&plot), land, road_block, graph, scratch))
            };
            let land = twice_area(if on_lot { &lot.lot } else { &plot.polygon });
            Some((plot, pose.ok()?, land))
        });
        Walked {
            name: ordered.name,
            placed,
        }
    }
}

// The place in `asked` of `need`'s plots in the block `to`, walked now when no asset of the same
// need asked before: each plot of the need's order placed once (`Walked::of`).
fn walk_plots(
    book: &ParcelBook,
    need: &ParcelNeed<'_>,
    to: WalkedBlock<'_>,
    graph: &RegionGraph,
    (lot, rect): (&mut LotScratch, &mut RectScratch),
    asked: &mut Vec<Asked>,
) -> usize {
    let need_key = need.key();
    if let Some(at) = asked.iter().position(|a| a.0 == need_key) {
        return at;
    }
    let (key, land_use, ..) = to;
    let order = book.plot_order(key, &joined_request(need, key), land_use);
    let walked: Vec<Walked> = (order.into_iter().flatten())
        .map(|next| Walked::of(book, next, to, need, graph, (&mut *lot, &mut *rect)))
        .collect();
    let least = least_land_first(&walked);
    asked.push((need_key, walked, least));
    asked.len() - 1
}

// The places in `walked` (a need's order of plots as the scan walked it) of the plots with a name
// that stand, by the land each offers, least first, equal lands in the order (`docs/parcels.md`
// section 10.1, the land taken, `PARCEL-77`): its lot where the lot stands, else the plot whole.
// The order gives its plots by area, least first, so with no lot among them this is the order
// itself and the walk's first standing plot is the order's, as before the rule (checked in
// debug builds). `O(J log J)` for the `J` plots walked; one list of `J` places.
fn least_land_first(walked: &[Walked]) -> Vec<u32> {
    let land = |j: u32| walked[j as usize].placed.as_ref().map_or(0, |p| p.2);
    let mut least: Vec<u32> = (0..walked.len() as u32)
        .filter(|&j| walked[j as usize].name.is_some() && walked[j as usize].placed.is_some())
        .collect();
    least.sort_by_key(|&j| (land(j), j));
    debug_assert!(
        (walked.iter().filter_map(|w| w.placed.as_ref())).any(|p| p.2 < twice_area(&p.0.polygon))
            || least.is_sorted(),
        "with no lot the least land is the order's first standing plot"
    );
    least
}

// Today's selection tuple of the candidate `ci` of `tried` with commercial priority `priority`
// on `tried`'s land and generation (`spawn_selection_key`): the least is preferred.
fn selection_key<'a>(
    tried: &Tried<'a>,
    ci: usize,
    priority: usize,
) -> (usize, u32, bool, u64, &'a str, u64, &'a str) {
    let candidate = &tried.candidates.candidates[ci];
    spawn_selection_key(priority, candidate, tried.profile, tried.land, tried.generation)
}

// What a scan tries assets on: the profile's candidates, the land and its generation.
struct Tried<'a> {
    candidates: &'a SpawnProfileAssetCandidates,
    profile: u16,
    land: u64,
    generation: u32,
    zone_cell_m: f32,
}

// A placement of `candidate` on `tried`'s land at `pose`, as `resolve_parcel_slot` resolves one.
fn parcel_placement(
    asset_id: String,
    tried: &Tried<'_>,
    candidate: &super::super::SpawnAssetCandidate,
    pose: &ParcelPose,
    graph: &RegionGraph,
) -> ResolvedPlacement {
    let params = &candidate.params;
    ResolvedPlacement {
        replaced_building: None,
        asset_id,
        build_generation: tried.generation,
        zone_profile_runtime_id: tried.profile,
        zone_type: params.zone_type,
        initial_level: params.initial_level,
        parcel_id: LandId::free(tried.land),
        edge_idx: pose.edge_idx,
        side: pose.side,
        cell_x: 0,
        width_cells: params.width_cells,
        depth_cells: params.depth_cells,
        zone_cell_m: tried.zone_cell_m,
        center_2d: pose.center,
        support_height_m: 0.0,
        facing_dir: pose.facing,
        frontage_t: pose.frontage_t,
        side_offset_m: frontage_side_offset_m(graph.edge(pose.edge_idx), pose.side),
        front_gap_m: [0.0; 3],
        plot_choice: pose.choice,
    }
}

// A slot's refusal as a queued spawn's: the site solve's own reason, else the plot no longer
// takes the asset.
fn placement_rejection(rejection: ParcelSlotRejection) -> DemandSpawnPlacementRejection {
    match rejection {
        ParcelSlotRejection::AssetUnavailable => DemandSpawnPlacementRejection::AssetUnavailable,
        ParcelSlotRejection::Site(reason) => reason,
        ParcelSlotRejection::NotLegal
        | ParcelSlotRejection::NoFit
        | ParcelSlotRejection::NoStreet
        | ParcelSlotRejection::NoSidewalk
        | ParcelSlotRejection::Overlaps
        | ParcelSlotRejection::DrivewayOffStreet => DemandSpawnPlacementRejection::SlotUnavailable,
    }
}

fn candidate_of(land: u64, asset_id: String) -> DemandSpawnCandidate {
    DemandSpawnCandidate {
        action: DemandSpawnAction {
            parcel_id: LandId::free(land),
            asset_id,
        },
    }
}

/// What growth's scan tried on single free parcels (`docs/parcels.md` section 21.12, the record
/// of risk 2): parcels, assets tried and poses placed (one `rect_fit` and an attachment each,
/// the distinct needs). Counted only while a record has switched it on ([`ScanCounts::start`]),
/// so the suite's other tests add nothing.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanCounts {
    /// Free parcels offered an asset.
    pub parcels: u64,
    /// Assets tried on them.
    pub assets: u64,
    /// Poses placed: distinct needs a parcel.
    pub poses: u64,
    /// Rungs of a house's ladder tried beyond the first (round P13s): each one more pose and
    /// site solve where the setback ramp refused the one before.
    pub rungs: u64,
    /// Lots asked of the lot function (`PARCEL-28`): a distinct need on one parcel (every class
    /// since round UN3), each the early test and, past it, one rectangle fit and per end one clip
    /// and three fits.
    pub lots: u64,
    /// Of those, poses placed on the lot cut (the rest go to the whole parcel).
    pub on_lots: u64,
    /// Joined plots walked (round NP2): plots of a need's order the scan placed, each one plot
    /// to build and its pose (on its lot where one stands), once a scan and need; since round
    /// P77-L4 every plot of the order of a need that fits no single free parcel; on a land use
    /// that takes turns (`PARCEL-86`) of every need.
    pub joined: u64,
    /// Lots asked that the early test refused before any fit (round UN3); the others each ran
    /// the cut rectangle's fit.
    pub early: u64,
    /// Lots asked that the lot function cut (a lot found, before the pose on it).
    pub cut: u64,
}

// What `ScanCounts::add_lot` counts of one lot asked.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy)]
enum LotCount {
    Asked,
    Posed,
    Early,
    Cut,
}

#[cfg(any(test, feature = "test-support"))]
impl ScanCounts {
    /// Zeroes the counts and starts counting.
    pub fn start() {
        use std::sync::atomic::Ordering::SeqCst;
        for count in &scan_counts::COUNTS {
            count.store(0, SeqCst);
        }
        scan_counts::ON.store(true, SeqCst);
    }

    /// Stops counting and gives the counts since [`Self::start`].
    pub fn stop() -> ScanCounts {
        use std::sync::atomic::Ordering::SeqCst;
        scan_counts::ON.store(false, SeqCst);
        let [parcels, assets, poses, rungs, lots, on_lots, joined, early, cut] =
            scan_counts::COUNTS.each_ref().map(|c| c.load(SeqCst));
        ScanCounts {
            parcels,
            assets,
            poses,
            rungs,
            lots,
            on_lots,
            joined,
            early,
            cut,
        }
    }

    fn add(assets: usize, poses: usize) {
        use std::sync::atomic::Ordering::Relaxed;
        if scan_counts::ON.load(Relaxed) {
            for (count, n) in scan_counts::COUNTS.iter().zip([1, assets as u64, poses as u64]) {
                count.fetch_add(n, Relaxed);
            }
        }
    }

    fn add_rungs(rungs: u64) {
        use std::sync::atomic::Ordering::Relaxed;
        if scan_counts::ON.load(Relaxed) {
            scan_counts::COUNTS[3].fetch_add(rungs, Relaxed);
        }
    }

    fn add_joined() {
        use std::sync::atomic::Ordering::Relaxed;
        if scan_counts::ON.load(Relaxed) {
            scan_counts::COUNTS[6].fetch_add(1, Relaxed);
        }
    }

    // One lot asked, one pose placed on a lot, one ask refused by the early test, or one lot cut.
    fn add_lot(what: LotCount) {
        use std::sync::atomic::Ordering::Relaxed;
        if scan_counts::ON.load(Relaxed) {
            let at = match what {
                LotCount::Asked => 4,
                LotCount::Posed => 5,
                LotCount::Early => 7,
                LotCount::Cut => 8,
            };
            scan_counts::COUNTS[at].fetch_add(1, Relaxed);
        }
    }
}

// The counts of `ScanCounts`, switched on by a record.
#[cfg(any(test, feature = "test-support"))]
mod scan_counts {
    use std::sync::atomic::{AtomicBool, AtomicU64};
    pub(super) static ON: AtomicBool = AtomicBool::new(false);
    pub(super) static COUNTS: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];
}

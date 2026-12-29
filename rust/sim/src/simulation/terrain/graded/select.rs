// SPDX-License-Identifier: GPL-3.0-or-later

//! Dirty tile selection (`TERRAIN-07`): the tiles a road change, a site change or a base edit
//! can alter, from the changed seams' own reaches, so cost follows the edit and never the city.

use super::grade::{CAP_M, TIE_IN_SLOPE, lift_reach};
use super::portal::PortalWindow;
use super::prune::{BinGrid, bin_side, box_distance};
use super::sample::{BaseGrid, BaseWindow};
use super::seams::{Seam, road_seam};
use super::graded_sites::{SiteBuffer, SiteSource, box_seam};
use super::tile::{Level, TILE_M, TileKey, grown, lattice, meets, window};
use crate::simulation::buildings::allocator::SiteChange;
use crate::simulation::network::roadbed::{PieceId, RoadbedSystem, TerrainChanges};
use crate::simulation::terrain::TerrainSystem;
use rayon::prelude::*;
use std::cell::RefCell;

// Padding around a changed piece: coverage reads triangles this far beyond a lattice.
const PIECE_PAD_M: f64 = 0.01;

/// Reused buffers of the selection.
#[derive(Default)]
pub struct SelectScratch {
    changed: Vec<Seam>,
    candidates: Vec<TileKey>,
    dirty: Vec<bool>,
}

#[derive(Default)]
struct CandidateScratch {
    pieces: Vec<PieceId>,
    other_pieces: Vec<PieceId>,
    decks: Vec<PieceId>,
    // A triangle's bits and whether it is a deck's.
    triangles: Vec<([[u64; 3]; 3], bool)>,
    other_triangles: Vec<([[u64; 3]; 3], bool)>,
    base: BaseWindow,
    bins: BinGrid,
    xs: Vec<f64>,
    zs: Vec<f64>,
    sites: SiteBuffer,
    // The portal rows within the cap of the candidate's lattice in the two roadbeds.
    portals: PortalWindow,
    other_portals: PortalWindow,
    // The candidate's lattice rectangle.
    rect: [f64; 4],
}

thread_local! {
    static CANDIDATE: RefCell<CandidateScratch> = RefCell::default();
}

/// The tiles at `level` whose bake a road change from `before` to `after` can alter, sorted
/// and unique, into `out`:
/// - every tile where a changed segment may be listed by either pass of the bake's pruning:
///   pass 1 by the bake's own bin test (its cone may bind a bin's base, or it is a road seam
///   within the band), pass 2 where its lower bound may rise above the tile's floor, the lowest
///   `h + k D` over the window's seams before and after the change, the sites' pad seams
///   among them (`D` the distance from a seam's box to the lattice), which lies under every
///   first-pass ground below the base; so a removed seam counts;
/// - every tile whose lattice meets a changed piece and whose covering top triangles differ
///   between the two roadbeds (coverage and the road surface under the deep inside rule, and
///   the bridge decks the ground stays under, `TERRAIN-90`), so a split trunk's far half,
///   rebuilt bit for bit, marks nothing (a bridge deck's chain segments are changed segments
///   too, and with a deck in a window the floor of the second pass is unbounded);
/// - every tile whose lattice lies within the cap of a changed piece with a portal row
///   ([`TerrainChanges::portals`]) and whose portal rows ([`PortalWindow`]: the rows no cone
///   reaches past, `ROAD-61`) differ between the two roadbeds. An edit that replaces no portal
///   piece reads none.
///
/// A superset is safe: rebaking an unaffected tile reproduces its bits. `O(changed segments x
/// tiles within the cap of each)` plus one window per candidate tile, in parallel.
#[allow(clippy::too_many_arguments)]
pub fn dirty_tiles_for_road_changes(
    terrain: &TerrainSystem,
    before: &RoadbedSystem,
    after: &RoadbedSystem,
    sites: &impl SiteSource,
    changes: &TerrainChanges,
    level: Level,
    scratch: &mut SelectScratch,
    out: &mut Vec<TileKey>,
) {
    dirty_tiles_for_road_changes_where(
        terrain,
        before,
        after,
        sites,
        changes,
        level,
        |_| true,
        scratch,
        out,
    );
}

/// [`dirty_tiles_for_road_changes`] over the candidate tiles `keep` accepts only: the tiles
/// an edit stages at `level` when each tile takes its own level (`TERRAIN-07-E`, T42). The
/// candidates are filtered before their tests, so a level few tiles take costs few tests.
#[allow(clippy::too_many_arguments)]
pub fn dirty_tiles_for_road_changes_where(
    terrain: &TerrainSystem,
    before: &RoadbedSystem,
    after: &RoadbedSystem,
    sites: &impl SiteSource,
    changes: &TerrainChanges,
    level: Level,
    keep: impl Fn(TileKey) -> bool,
    scratch: &mut SelectScratch,
    out: &mut Vec<TileKey>,
) {
    out.clear();
    let grid = BaseGrid::of(terrain);
    let band = level.band_m(grid.cell_m);
    // Lattice points lie at most one spacing (`GL3`: one step) beyond their tile, and a tile
    // reads the ground one `GL0` step beyond them (`TERRAIN-79`).
    let apron = level.spacing_m(grid.cell_m) + level.edge_reach_m();
    scratch.candidates.clear();
    for bounds in &changes.pieces {
        push_tiles(grown(*bounds, apron + PIECE_PAD_M), &mut scratch.candidates);
    }
    let portal_reach = CAP_M.max(band);
    for bounds in &changes.portals {
        push_tiles(
            grown(*bounds, apron + portal_reach + PIECE_PAD_M),
            &mut scratch.candidates,
        );
    }
    scratch.changed.clear();
    scratch
        .changed
        .extend(changes.segments.iter().map(|[a, b]| road_seam(*a, *b)));
    for seam in &scratch.changed {
        push_tiles(
            grown(seam.box_xz(), CAP_M.max(band) + apron),
            &mut scratch.candidates,
        );
    }
    scratch.candidates.retain(|&tile| keep(tile));
    sort_unique(&mut scratch.candidates);
    let changed = &scratch.changed;
    let (pieces, portals) = (&changes.pieces, &changes.portals);
    crate::thread_pools::install(|| {
        scratch
            .candidates
            .par_iter()
            .map(|&tile| {
                CANDIDATE.with_borrow_mut(|candidate| {
                    reached(
                        terrain, &[before, after], sites, changed, tile, level, &grid, candidate,
                    ) || covering_triangles_changed(before, after, pieces, candidate)
                        || portals_changed(before, after, portals, band, candidate)
                })
            })
            .collect_into_vec(&mut scratch.dirty);
    });
    out.extend(
        scratch
            .candidates
            .iter()
            .zip(&scratch.dirty)
            .filter_map(|(&tile, &dirty)| dirty.then_some(tile)),
    );
}

/// The tiles at `level` whose bake the site changes `changes` can alter (`TERRAIN-07-C`), sorted
/// and unique, into `out`; `sites` holds the sites after the changes, `roadbed` the roads:
/// - every tile whose lattice lies within the band of a change's bounds: the `Pad` class, the
///   material class and the nearest material edge change only there;
/// - every tile where a changed site's pad seams may be listed by either pass of the bake's
///   pruning, as for a changed road segment, each change standing for its pad seams as one seam
///   spanning its bounds over its seams' heights ([`box_seam`]): the passes' tests read a seam's
///   box and height range only, and every pad seam's box lies in the bounds, so a tile one of
///   them may change passes too.
///
/// A placement passes the new site, a removal the old one, a rebuild both. A superset is safe.
/// `O(changes x tiles within the cap of each)` plus one window per candidate tile, in
/// parallel.
#[allow(clippy::too_many_arguments)]
pub fn dirty_tiles_for_site_changes(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &impl SiteSource,
    changes: &[SiteChange],
    level: Level,
    scratch: &mut SelectScratch,
    out: &mut Vec<TileKey>,
) {
    dirty_tiles_for_site_changes_where(
        terrain,
        roadbed,
        sites,
        changes,
        level,
        |_| true,
        scratch,
        out,
    );
}

/// [`dirty_tiles_for_site_changes`] over the candidate tiles `keep` accepts only, filtered
/// before their tests (`TERRAIN-78` round R2: a road edit's moved ramps test only the tiles its
/// road selection left out, at the levels they take).
#[allow(clippy::too_many_arguments)]
pub fn dirty_tiles_for_site_changes_where(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &impl SiteSource,
    changes: &[SiteChange],
    level: Level,
    keep: impl Fn(TileKey) -> bool,
    scratch: &mut SelectScratch,
    out: &mut Vec<TileKey>,
) {
    out.clear();
    let grid = BaseGrid::of(terrain);
    let band = level.band_m(grid.cell_m);
    let apron = level.spacing_m(grid.cell_m) + level.edge_reach_m();
    scratch.changed.clear();
    scratch.changed.extend(changes.iter().map(|change| {
        box_seam(change.bounds.map(f64::from), change.seam_heights())
    }));
    scratch.candidates.clear();
    for seam in &scratch.changed {
        push_tiles(
            grown(seam.box_xz(), CAP_M.max(band) + apron),
            &mut scratch.candidates,
        );
    }
    scratch.candidates.retain(|&tile| keep(tile));
    sort_unique(&mut scratch.candidates);
    let changed = &scratch.changed;
    crate::thread_pools::install(|| {
        scratch
            .candidates
            .par_iter()
            .map(|&tile| {
                CANDIDATE.with_borrow_mut(|candidate| {
                    lattice(terrain, tile, level, &mut candidate.xs, &mut candidate.zs);
                    let (xs, zs) = (&candidate.xs, &candidate.zs);
                    let rect = grown(
                        [xs[0], zs[0], xs[xs.len() - 1], zs[zs.len() - 1]],
                        band + level.edge_reach_m() + PIECE_PAD_M,
                    );
                    changed.iter().any(|seam| meets(seam.box_xz(), rect))
                        || reached(terrain, &[roadbed], sites, changed, tile, level, &grid, candidate)
                })
            })
            .collect_into_vec(&mut scratch.dirty);
    });
    out.extend(
        scratch
            .candidates
            .iter()
            .zip(&scratch.dirty)
            .filter_map(|(&tile, &dirty)| dirty.then_some(tile)),
    );
}

// Whether the grounded top triangles that can cover a lattice point of the candidate's lattice
// (left in `candidate` by `reached`) differ between the roadbeds, where a changed piece meets
// it. Pieces published in both with the same mesh are skipped; the others' triangles meeting
// the lattice are compared as sorted bits, whatever their pieces and grids.
fn covering_triangles_changed(
    before: &RoadbedSystem,
    after: &RoadbedSystem,
    pieces: &[[f64; 4]],
    candidate: &mut CandidateScratch,
) -> bool {
    let rect = grown(candidate.rect, PIECE_PAD_M);
    if !pieces.iter().any(|bounds| meets(*bounds, rect)) {
        return false;
    }
    // The grounded pieces' coverage and the bridge decks' top triangles (`TERRAIN-90`, the
    // ground stays under them), each list in piece order.
    let mut grounded = [0; 2];
    for (side, (roadbed, pieces)) in [
        (before, &mut candidate.pieces),
        (after, &mut candidate.other_pieces),
    ]
    .into_iter()
    .enumerate()
    {
        roadbed.grounded_pieces_in_bounds(rect, pieces);
        grounded[side] = pieces.len();
        roadbed.deck_pieces_in_bounds(rect, &mut candidate.decks);
        pieces.extend_from_slice(&candidate.decks);
    }
    let shared = |id: &PieceId, other: &RoadbedSystem| {
        let (a, b) = (before.piece_mesh(*id), other.piece_mesh(*id));
        matches!((a, b), (Some(a), Some(b)) if std::ptr::eq(a, b))
    };
    for (roadbed, ids, grounded, bits) in [
        (before, &candidate.pieces, grounded[0], &mut candidate.triangles),
        (
            after,
            &candidate.other_pieces,
            grounded[1],
            &mut candidate.other_triangles,
        ),
    ] {
        bits.clear();
        for (index, id) in ids.iter().enumerate().filter(|(_, id)| !shared(id, after)) {
            let Some(mesh) = roadbed.piece_mesh(*id) else {
                continue;
            };
            let deck = index >= grounded;
            mesh.any_top_triangle_in_bounds(rect, |triangle| {
                let points = mesh.triangle_points(triangle);
                if meets(triangle_box(&points), rect) {
                    bits.push((points.map(|p| [p.x, p.y, p.z].map(f64::to_bits)), deck));
                }
                false
            });
        }
        bits.sort_unstable();
        bits.dedup();
    }
    candidate.triangles != candidate.other_triangles
}

// Whether the portal rows the bake of the candidate's lattice (left in `candidate` by `reached`)
// reads differ between the roadbeds, where a changed portal piece (`portals`, its bounds) lies
// within the cap of it: past a row, the hiding reads nothing else of the roadbed beyond the
// seams, which the other tests follow.
fn portals_changed(
    before: &RoadbedSystem,
    after: &RoadbedSystem,
    portals: &[[f64; 4]],
    band: f64,
    candidate: &mut CandidateScratch,
) -> bool {
    let rect = candidate.rect;
    let near = grown(rect, CAP_M.max(band) + PIECE_PAD_M);
    if !portals.iter().any(|bounds| meets(*bounds, near)) {
        return false;
    }
    before.grounded_pieces_in_bounds(near, &mut candidate.pieces);
    candidate.portals.gather(before, rect, &candidate.pieces);
    after.grounded_pieces_in_bounds(near, &mut candidate.pieces);
    candidate
        .other_portals
        .gather(after, rect, &candidate.pieces);
    !candidate.portals.same(&candidate.other_portals)
}

fn triangle_box(points: &[crate::simulation::network::roadbed::RoadVec3; 3]) -> [f64; 4] {
    let [a, b, c] = points;
    [
        a.x.min(b.x).min(c.x),
        a.z.min(b.z).min(c.z),
        a.x.max(b.x).max(c.x),
        a.z.max(b.z).max(c.z),
    ]
}

/// The tiles at `level` whose values a base edit of the samples `[x0, x1] x [z0, z1]` (grid
/// indices, inclusive) can alter: the graded value at a point reads the base only there, so
/// these are the tiles whose lattice meets the changed samples' bilinear support. Sorted.
pub fn dirty_tiles_for_base_change(
    terrain: &TerrainSystem,
    samples: [usize; 4],
    level: Level,
    out: &mut Vec<TileKey>,
) {
    out.clear();
    let grid = BaseGrid::of(terrain);
    let [x0, x1, z0, z1] = samples.map(|index| index as f64);
    let world = |axis: usize, index: f64| index * grid.cell_m - grid.half[axis];
    let support = [
        world(0, x0 - 1.0),
        world(1, z0 - 1.0),
        world(0, x1 + 1.0),
        world(1, z1 + 1.0),
    ];
    push_tiles(
        grown(support, level.spacing_m(grid.cell_m) + level.edge_reach_m()),
        out,
    );
    sort_unique(out);
}

/// [`dirty_tiles_for_base_change`] for every base sample inside the world rectangle `rect`
/// (`TERRAIN-07-D`: a terrain brush records the rectangle it wrote). Sorted.
pub fn dirty_tiles_for_base_area(
    terrain: &TerrainSystem,
    rect: [f64; 4],
    level: Level,
    out: &mut Vec<TileKey>,
) {
    let grid = BaseGrid::of(terrain);
    // Rounded outward: a sample more only adds tiles.
    let index = |axis: usize, value: f64, round: fn(f64) -> f64| {
        round((value + grid.half[axis]) / grid.cell_m).max(0.0) as usize
    };
    let samples = [
        index(0, rect[0], f64::floor),
        index(0, rect[2], f64::ceil),
        index(1, rect[1], f64::floor),
        index(1, rect[3], f64::ceil),
    ];
    dirty_tiles_for_base_change(terrain, samples, level, out);
}

/// Where the site changes `changes` can alter the graded ground (`RENDER-83`, the paving edges'
/// ground marks): one rectangle per change, outside which no `GL0` value and no point between
/// lattice points moves. The selection's own tests on a rectangle the change's cap holds: the
/// band of its bounds (the pad and material classes), the bins of `GL0`'s pass 1 where its pad
/// seams, standing for one seam spanning the bounds at the support height ([`box_seam`]), may
/// bind the base, and its lower bound's lift reach over the floor of that rectangle's window
/// (the lowest `h_lo + k D` of the window's road and pad seams and the changed ones, as
/// [`dirty_tiles_for_site_changes`] reads them), each grown by a lattice spacing. `sites` holds
/// the sites after the changes. A superset is safe. `O(changes x (window seams + blocks + bins
/// listed))`.
pub fn site_change_reaches(
    terrain: &TerrainSystem,
    roadbed: &RoadbedSystem,
    sites: &impl SiteSource,
    changes: &[SiteChange],
    out: &mut Vec<[f64; 4]>,
) {
    out.clear();
    let level = Level::Gl0;
    let grid = BaseGrid::of(terrain);
    let band = level.band_m(grid.cell_m);
    let apron = level.spacing_m(grid.cell_m);
    let changed: Vec<Seam> = changes
        .iter()
        .map(|change| box_seam(change.bounds.map(f64::from), change.seam_heights()))
        .collect();
    let union = |a: [f64; 4], b: [f64; 4]| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])];
    CANDIDATE.with_borrow_mut(|candidate| {
        for seam in &changed {
            let area = seam.box_xz();
            // Every lattice point the seam can reach at all, and the window its bake reads.
            let rect = grown(area, CAP_M.max(band) + apron);
            let window = window(rect, band);
            let lowest =
                |s: &Seam| s.height_range().0 + TIE_IN_SLOPE * box_distance(s.box_xz(), rect);
            let mut floor = (changed.iter().filter(|s| meets(s.box_xz(), window)))
                .map(lowest)
                .fold(f64::INFINITY, f64::min);
            roadbed.for_each_grounded_seam_in_bounds(window, &mut candidate.pieces, |[a, b], _| {
                floor = floor.min(lowest(&road_seam(a, b)));
            });
            // A bridge deck's bound may hold a ground below every seam (`TERRAIN-90`).
            let drains = super::ditch::possible(roadbed, &candidate.pieces);
            if drains {
                floor -= 3.0;
            }
            roadbed.deck_pieces_in_bounds(window, &mut candidate.pieces);
            if !candidate.pieces.is_empty() {
                floor = f64::NEG_INFINITY;
            }
            if sites.ready() {
                candidate.sites.gather_unordered(sites, window);
                candidate
                    .sites
                    .for_each_pad_seam(|s| floor = floor.min(lowest(&s)));
            } else {
                floor = f64::NEG_INFINITY;
            }
            let mut reach = grown(area, if drains { band.max(super::ditch::REACH) } else { band });
            let lift = lift_reach(seam.height_range().1, floor);
            if lift > 0.0 {
                reach = union(reach, grown(area, lift));
            }
            candidate.base.fill(terrain, window);
            candidate
                .bins
                .fill(&candidate.base, rect, bin_side(apron));
            let slope = candidate.base.slope();
            let (base, bins) = (&candidate.base, &candidate.bins);
            let (range, _) = bins.first_range(seam, base, slope, band);
            bins.first_bins(seam, range, band, |bin, _| {
                reach = union(reach, bins.bin_rect(bin));
                false
            });
            // A hidden sample reads its neighbours one step on (`TERRAIN-79`).
            out.push(grown(reach, apron + level.edge_reach_m()));
        }
    });
}

/// How far beyond a change's bounds the road and site selections at `level` read building
/// sites (`TERRAIN-07-D`): a candidate tile meets the change's bounds grown by the cap or band
/// and an apron, its lattice lies within the tile and an apron, and the floor reads that
/// lattice's [`window`]. A site snapshot of the bounds grown by this answers every query of the
/// selection.
pub fn selection_site_reach_m(level: Level, cell_m: f64) -> f64 {
    let (reach, apron) = (
        CAP_M.max(level.band_m(cell_m)),
        level.spacing_m(cell_m) + level.edge_reach_m(),
    );
    // The window's pad and the piece pad are below 2 m.
    reach + apron + TILE_M + apron + reach + 2.0
}

/// A rectangle holding every candidate tile of a road change's selection at `level`
/// ([`dirty_tiles_for_road_changes`]): the changed pieces, portals and segments grown by that
/// level's reach. `None` for a change without pieces or segments. `O(changes)`.
pub fn road_change_extent(changes: &TerrainChanges, level: Level, cell_m: f64) -> Option<[f64; 4]> {
    let (band, apron) = (
        level.band_m(cell_m),
        level.spacing_m(cell_m) + level.edge_reach_m(),
    );
    let reach = apron + PIECE_PAD_M + CAP_M.max(band) + TILE_M;
    let boxes = (changes.pieces.iter().copied())
        .chain(changes.portals.iter().copied())
        .chain(
            changes
                .segments
                .iter()
                .map(|[a, b]| road_seam(*a, *b).box_xz()),
        );
    boxes
        .reduce(|[a, b, c, d], [e, f, g, h]| [a.min(e), b.min(f), c.max(g), d.max(h)])
        .map(|rect| grown(rect, reach))
}

/// A rectangle holding every candidate tile of a site change selection at `level`
/// ([`dirty_tiles_for_site_changes`]): the changes' bounds grown by that level's reach. `None`
/// without changes. `O(changes)`.
pub fn site_change_extent(changes: &[SiteChange], level: Level, cell_m: f64) -> Option<[f64; 4]> {
    let (band, apron) = (
        level.band_m(cell_m),
        level.spacing_m(cell_m) + level.edge_reach_m(),
    );
    let reach = apron + CAP_M.max(band) + TILE_M;
    changes
        .iter()
        .map(|change| change.bounds.map(f64::from))
        .reduce(|[a, b, c, d], [e, f, g, h]| [a.min(e), b.min(f), c.max(g), d.max(h)])
        .map(|rect| grown(rect, reach))
}

// Whether a changed seam may change a value of the tile's lattice: the bake's pass 1 lists it
// in a bin of the tile, or its lower bound may rise above the tile's floor, the lowest
// `h_lo + k D` over the window's seams before and after the change (the last roadbed's and the sites'
// pad seams, which hold one side of the change, and the changed ones): at a sample whose
// first-pass ground lies below the base that ground is at least the upper bound `U >= h + k d`
// of some seam there, so pass 2 lists no seam whose lower bound stays below the floor. A site
// source that cannot answer leaves the floor at `-inf`, which reaches every changed seam.
// `O(window seams + changed seams x blocks)`.
#[allow(clippy::too_many_arguments)]
fn reached(
    terrain: &TerrainSystem,
    roadbeds: &[&RoadbedSystem],
    sites: &impl SiteSource,
    changed: &[Seam],
    tile: TileKey,
    level: Level,
    grid: &BaseGrid,
    scratch: &mut CandidateScratch,
) -> bool {
    let band = level.band_m(grid.cell_m);
    lattice(terrain, tile, level, &mut scratch.xs, &mut scratch.zs);
    // The lattice and the points one `GL0` step beyond it a tile reads (`TERRAIN-79`), as the
    // bake's bins and coverage take them.
    let rect = grown(
        [
            scratch.xs[0],
            scratch.zs[0],
            scratch.xs[scratch.xs.len() - 1],
            scratch.zs[scratch.zs.len() - 1],
        ],
        level.edge_reach_m(),
    );
    scratch.rect = rect;
    let window = window(rect, band);
    let in_window = |seam: &&Seam| meets(seam.box_xz(), window);
    if !changed.iter().any(|seam| in_window(&seam)) {
        return false;
    }
    // A ditch near the tile, before or after the change, may start, end or taper elsewhere.
    if changed.iter().any(|s| box_distance(s.box_xz(), rect) <= super::ditch::EDIT_REACH)
        && roadbeds.iter().any(|roadbed| {
            let near = grown(rect, super::ditch::EDIT_REACH);
            roadbed.grounded_pieces_in_bounds(near, &mut scratch.pieces);
            super::ditch::possible(roadbed, &scratch.pieces)
        })
    {
        return true;
    }
    let roadbed = roadbeds[roadbeds.len() - 1];
    let lowest =
        |seam: &Seam| seam.height_range().0 + TIE_IN_SLOPE * box_distance(seam.box_xz(), rect);
    let lifts = |seam: &Seam, floor: f64| {
        box_distance(seam.box_xz(), rect) <= lift_reach(seam.height_range().1, floor)
    };
    // The changed seams' own floor is at least the window's, and the lift reach only grows as
    // the floor falls, so a changed seam that lifts over it lifts over the window's floor too:
    // the tile is reached without the window's walk (`TERRAIN-07-E`, T27 (a)). Exact: the same
    // answer as the test below.
    let changed_floor = (changed.iter().filter(in_window))
        .map(lowest)
        .fold(f64::INFINITY, f64::min);
    if changed
        .iter()
        .filter(in_window)
        .any(|seam| lifts(seam, changed_floor))
    {
        return true;
    }
    let mut floor = changed_floor;
    roadbed.for_each_grounded_seam_in_bounds(window, &mut scratch.pieces, |[a, b], _| {
        floor = floor.min(lowest(&road_seam(a, b)));
    });
    // A bridge deck's bound may hold a first-pass ground below every seam's `h + k D`
    // (`TERRAIN-90`): with a deck in the window any lift within the cap may reach it.
    if super::ditch::possible(roadbed, &scratch.pieces) {
        // At the cut foot a drain can cap the base below the seam's upper cone.
        floor -= 3.0;
    }
    roadbed.deck_pieces_in_bounds(window, &mut scratch.pieces);
    if !scratch.pieces.is_empty() {
        floor = f64::NEG_INFINITY;
    }
    if sites.ready() {
        // The floor is a minimum, so the sites need no canonical order.
        scratch.sites.gather_unordered(sites, window);
        scratch
            .sites
            .for_each_pad_seam(|seam| floor = floor.min(lowest(&seam)));
    } else {
        floor = f64::NEG_INFINITY;
    }
    scratch.base.fill(terrain, window);
    scratch
        .bins
        .fill(&scratch.base, rect, bin_side(level.spacing_m(grid.cell_m)));
    let slope = scratch.base.slope();
    let (base, bins) = (&scratch.base, &scratch.bins);
    changed.iter().filter(in_window).any(|seam| {
        if lifts(seam, floor) {
            return true;
        }
        let (range, _) = bins.first_range(seam, base, slope, band);
        bins.first_bins(seam, range, band, |_, _| true)
    })
}

// Appends every tile meeting `rect`.
fn push_tiles(rect: [f64; 4], out: &mut Vec<TileKey>) {
    let (first, last) = (TileKey::at(rect[0], rect[1]), TileKey::at(rect[2], rect[3]));
    for x in first.x..=last.x {
        for z in first.z..=last.z {
            out.push(TileKey { x, z });
        }
    }
}

fn sort_unique(tiles: &mut Vec<TileKey>) {
    tiles.sort_unstable();
    tiles.dedup();
}

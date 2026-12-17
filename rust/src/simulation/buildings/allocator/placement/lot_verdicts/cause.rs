// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a free parcel's candidate is refused, with numbers (round NP1), for the `metrum-game`
//! tool's `query lots`: the step of the fit that refused it, the plot it was read on, what the
//! plot offers by the same tests, and every joined plot a block holds with its verdict. Read
//! through the game's own fit, pick and placement code; nothing in the game calls it.
//!
//! **The steps** ([`LotCause::step`]), in the order a free parcel's candidate meets them:
//!
//! - `recipe`: its land use's recipe refuses the asset on every parcel.
//! - `need`: the asset has no need on the land use.
//! - `alone_no_pick`, `alone_pick_elsewhere` (the query's `noplot`): the wanted rectangle fits
//!   the parcel alone nowhere at its frontage by its placement's fit (`docs/parcels.md` section
//!   6; a generated plot's along one street, round NP2), and the parcel names no plot of the
//!   block's order for the need (section 10.1): the order is empty, or its first plot
//!   ([`LotCause::pick`]) and every other is named by another parcel.
//! - `one_street`, `fit` (`NoFit`): the rectangle fits the plot by `rect_fit`, but a generated
//!   plot's own fit along one street (`rect_fit_room`, round P13u) finds no place; `fit` is the
//!   same refusal of an authored need. Since round NP2 a plot is picked by the placement's fit,
//!   so this is the strips' group, whose tests are their own (section 10.2).
//! - `street`, `sidewalk`, `overlap`, `driveway`, `site`, `asset`: the placement's later
//!   checks, as its refusal names them.

use crate::simulation::zoning::ZoningProfileRegistry;
use super::*;
use crate::assets::asset::PlotNeed;
use crate::simulation::parcels::book::{ParcelBook, PlotToBuild};
use crate::simulation::parcels::geom::twice_area;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::rect::{RectScratch, rect_any, rect_fit, rect_fit_room};
use crate::simulation::parcels::types::Point;

/// What a plot offers a wanted rectangle `W x D` by the game's fit tests: the numbers beside a
/// refusal. Each greatest size is found by halving on the test itself, to the millimetre; a
/// test passes every size below the greatest (a smaller rectangle stands inside a larger).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FitNumbers {
    /// The plot's area, square millimetres.
    pub(crate) area_mm2: i128,
    /// The greatest width `rect_fit` passes at the wanted depth, millimetres; 0 when none.
    pub(crate) widest_mm: i64,
    /// The greatest depth `rect_fit` passes at the wanted width; 0 when none.
    pub(crate) deepest_mm: i64,
    /// [`Self::widest_mm`] by `rect_fit_room`, a generated plot's fit along one street.
    pub(crate) street_widest_mm: i64,
    /// [`Self::deepest_mm`] by `rect_fit_room`.
    pub(crate) street_deepest_mm: i64,
    /// The greatest width at the wanted depth with the rectangle on the line of any edge of the
    /// plot (`rect_any`, the dead end's test): what the shape holds whatever its frontage.
    pub(crate) any_widest_mm: i64,
    /// Each run of consecutive frontage edges, in polygon order: its edges, its length, its
    /// longest edge and its chord (first vertex to last), millimetres.
    pub(crate) runs: Vec<[i64; 4]>,
}

// The greatest `v` in `1..=top` that `passes`, 0 when none: `passes` holds up to some size and
// fails beyond it. `O(log top)` tests.
fn greatest(top: i64, mut passes: impl FnMut(i64) -> bool) -> i64 {
    if top < 1 {
        return 0;
    }
    if passes(top) {
        return top;
    }
    // `lo` passes (or is 0), `hi` fails
    let (mut lo, mut hi) = (0, top);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if passes(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

// The length of the segment `a` to `b`, rounded to the millimetre.
fn length_mm(a: Point, b: Point) -> i64 {
    ((b[0] - a[0]) as f64).hypot((b[1] - a[1]) as f64).round() as i64
}

impl FitNumbers {
    /// The numbers of `polygon` with the frontage flags `front` for the wanted `width` by
    /// `depth` millimetres. About 100 fits (five halvings over the polygon's box diagonal) of
    /// `O(f n log n)` each; the tool's cost, never the game's.
    pub(crate) fn of(
        polygon: &[Point],
        front: &[bool],
        (width, depth): (i64, i64),
        scratch: &mut RectScratch,
    ) -> FitNumbers {
        let n = polygon.len();
        let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
        for p in polygon {
            for c in 0..2 {
                lo[c] = lo[c].min(p[c]);
                hi[c] = hi[c].max(p[c]);
            }
        }
        // no side of a rectangle in the polygon is longer than its box's diagonal
        let top = if n == 0 { 0 } else { length_mm(lo, hi) + 1 };
        let mut runs = Vec::new();
        let all = n > 0 && front.iter().all(|&f| f);
        for s in 0..n.min(front.len()) {
            // a run starts as `rect_fit` starts one
            if !front[s] || (!all && front[(s + n - 1) % n]) || (all && s > 0) {
                continue;
            }
            let mut len = 1;
            while len < n && front[(s + len) % n] {
                len += 1;
            }
            let edge = |j: usize| length_mm(polygon[(s + j) % n], polygon[(s + j + 1) % n]);
            runs.push([
                len as i64,
                (0..len).map(edge).sum(),
                (0..len).map(edge).max().unwrap_or(0),
                length_mm(polygon[s], polygon[(s + len) % n]),
            ]);
        }
        let mut fit = |w, d| rect_fit(polygon, front, w, d, scratch).is_some();
        let (widest_mm, deepest_mm) = (
            greatest(top, |w| fit(w, depth)),
            greatest(top, |d| fit(width, d)),
        );
        let mut street = |w, d| rect_fit_room(polygon, front, w, d, scratch).is_some();
        let (street_widest_mm, street_deepest_mm) = (
            greatest(top, |w| street(w, depth)),
            greatest(top, |d| street(width, d)),
        );
        let any_widest_mm = greatest(top, |w| rect_any(polygon, w, depth, scratch).is_some());
        FitNumbers {
            area_mm2: twice_area(polygon) / 2,
            widest_mm,
            deepest_mm,
            street_widest_mm,
            street_deepest_mm,
            any_widest_mm,
            runs,
        }
    }
}

/// One free-land row's cause (module documentation): the plot it was read on and, refused, the
/// refusing step with its numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LotCause {
    /// The row's free parcel key.
    pub(crate) parcel: u64,
    /// The row's asset.
    pub(crate) asset: String,
    /// The free parcels of the plot the row was read on, by key: the parcel alone, or a joined
    /// plot's parcels, the row's parcel first among them.
    pub(crate) parcels: Vec<u64>,
    /// The refusing step (module documentation); empty when the candidate stands.
    pub(crate) step: &'static str,
    /// The wanted rectangle `[W, D]`, millimetres; zeros without a need.
    pub(crate) want_mm: [i64; 2],
    /// For the steps `alone_*`: the first plot of the block's order for the need now, by its
    /// parcels' keys; `None` when nothing will do.
    pub(crate) pick: Option<Vec<u64>>,
    /// What the plot offers, for a step that is a fit's.
    pub(crate) fit: Option<FitNumbers>,
}

// The keys of the free parcels `places` of the block `block` (their places in its cut).
fn keys_of(book: &ParcelBook, block: u64, places: &[u32]) -> Vec<u64> {
    let Some(entry) = book.free_block(block) else {
        return Vec::new();
    };
    (places.iter())
        .filter_map(|&i| entry.keys.get(i as usize).copied())
        .collect()
}

// A placement's refusal as a step.
fn step_of(refusal: ParcelSlotRejection, generated: bool) -> &'static str {
    match refusal {
        ParcelSlotRejection::AssetUnavailable | ParcelSlotRejection::NotLegal => "asset",
        ParcelSlotRejection::NoFit if generated => "one_street",
        ParcelSlotRejection::NoFit => "fit",
        ParcelSlotRejection::NoStreet => "street",
        ParcelSlotRejection::NoSidewalk => "sidewalk",
        ParcelSlotRejection::Overlaps => "overlap",
        ParcelSlotRejection::DrivewayOffStreet => "driveway",
        ParcelSlotRejection::Site(_) => "site",
    }
}

impl LotCause {
    /// The cause of a row no plot was asked for: `step` is `recipe` or `need`.
    pub(crate) fn unplaced(parcel: u64, asset: &str, step: &'static str) -> LotCause {
        LotCause {
            parcel,
            asset: asset.to_owned(),
            parcels: vec![parcel],
            step,
            want_mm: [0; 2],
            pick: None,
            fit: None,
        }
    }

    /// The cause of a `noplot`: `need` takes no plot from the free land `key` (zoned
    /// `land_use`). The parcel alone with what it offers, and the first plot of the block's
    /// order for the need. One `plot_for` and the fit numbers.
    pub(crate) fn no_plot(
        book: &ParcelBook,
        key: u64,
        asset: &str,
        land_use: LandUse,
        need: Option<&parcel_slot::ParcelNeed<'_>>,
        scratch: &mut RectScratch,
    ) -> LotCause {
        let Some(placed) = need else {
            return LotCause::unplaced(key, asset, "need");
        };
        let need = placed.rect();
        let mut cause = LotCause::unplaced(key, asset, "alone_no_pick");
        cause.want_mm = [need.width, need.depth];
        let (Some(found), Some(alone)) = (book.free_parcel(key), book.free_parcel_to_build(key))
        else {
            return cause;
        };
        let want = (need.width, need.depth);
        cause.fit = Some(FitNumbers::of(&alone.polygon, &alone.front, want, scratch));
        let request = parcel_slot::joined_request(placed, found.block);
        if let Some(pick) = book.plot_for(found.block, &request, land_use) {
            cause.step = "alone_pick_elsewhere";
            cause.pick = Some(keys_of(book, found.block, &pick.parcels));
        }
        cause
    }

    /// The cause of a row resolved on `plot` (the free land `key`'s, by `free_land_plot`) for
    /// `need` with the placement's `refusal`; `generated` says the land use has a recipe. The
    /// fit numbers only for a `NoFit`.
    pub(crate) fn on_plot(
        book: &ParcelBook,
        key: u64,
        asset: &str,
        (plot, need, generated): (&PlotToBuild, Option<PlotNeed>, bool),
        refusal: Option<ParcelSlotRejection>,
        scratch: &mut RectScratch,
    ) -> LotCause {
        let want = need.map_or((0, 0), |need| (need.width, need.depth));
        let fit = matches!(refusal, Some(ParcelSlotRejection::NoFit))
            .then(|| FitNumbers::of(&plot.polygon, &plot.front, want, scratch));
        // the row's parcel (the plot's name) first, the rest in the cut's order
        let mut parcels = keys_of(book, plot.block, &plot.parcels);
        if let Some(at) = parcels.iter().position(|&p| p == key) {
            parcels[..=at].rotate_right(1);
        }
        LotCause {
            parcel: key,
            asset: asset.to_owned(),
            parcels,
            step: refusal.map_or("", |refusal| step_of(refusal, generated)),
            want_mm: [want.0, want.1],
            pick: None,
            fit,
        }
    }
}

/// One joined plot of a zoned block for one asset of its land use (`docs/parcels.md` section
/// 10), picked or not: what the block could give the asset beyond its single parcels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct JoinVerdict {
    /// The block's key.
    pub(crate) block: u64,
    /// The land use every parcel of the plot is zoned with.
    pub(crate) land_use: LandUse,
    /// The asset asked for.
    pub(crate) asset: String,
    /// The wanted rectangle `[W, D]`, millimetres.
    pub(crate) want_mm: [i64; 2],
    /// The plot's free key.
    pub(crate) key: u64,
    /// Its free parcels by key, in the cut's order.
    pub(crate) parcels: Vec<u64>,
    /// Whether the wanted rectangle fits it by the placement's fit (`JoinedPiece::fits`).
    pub(crate) fits: bool,
    /// Whether it passes the output's exact tests (`JoinedPiece::sound`).
    pub(crate) sound: bool,
    /// Whether the picking rule gives the need this plot now: the first of the block's order
    /// (`ParcelBook::plot_order`), the one growth asks first for an asset whose need fits no
    /// single free parcel of it.
    pub(crate) picked: bool,
    /// Its place in the block's order for the need (round NP2), from 0; `None` when it is not
    /// in the order (too small, no fit, or unsound).
    pub(crate) order: Option<u32>,
    /// The free key of the parcel that names it in the order (`OrderedPlot::name`): the land
    /// growth offers it as; `None` when it is in no order or no parcel names it.
    pub(crate) name: Option<u64>,
    /// Whether growth offers the asset this plot (round NP2): the first plot of the order with a
    /// name on which the asset stands, when the need fits no single free parcel of the block's
    /// land use alone. Its name's parcel may still hold a candidate of its own (one parcel is
    /// taken when one will do), which the query does not read.
    pub(crate) offered: bool,
    /// The placement's verdict on it, were it picked: `None` when the asset stands, else the
    /// refusal by name; `norect` where the rectangle does not fit, `unsound` where the tests
    /// fail, and nothing is placed.
    pub(crate) refusal: Option<String>,
    /// The refusing step, as [`LotCause::step`]; `join_fit` for `norect`, empty when it stands.
    pub(crate) step: &'static str,
    /// What the plot offers the wanted rectangle.
    pub(crate) fit: FitNumbers,
}

impl BuildingAllocator {
    /// Every joined plot of every zoned block for every legal asset with a need of the land
    /// uses its free parcels are zoned with (the scan's assets: no corner variants), by block,
    /// land use, asset in selection order and plot (`ParcelBook::joined_pieces`), each with the
    /// placement's verdict on it. `O(B x A x J)` placements and fit numbers for the `J` joined
    /// plots a block: the tool's cost.
    pub(crate) fn join_verdicts(
        &self,
        zone_cell_m: f32,
        profiles: &ZoningProfileRegistry,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        env: BuildingSiteEnvironment<'_>,
    ) -> Vec<JoinVerdict> {
        let Some(book) = env.parcels else {
            return Vec::new();
        };
        let by_profile = self.spawn_asset_candidates_by_profile(profiles, catalog);
        let mut out = Vec::new();
        let mut scratch = RectScratch::default();
        for (block_key, entry) in book.painted_blocks() {
            let Some(block) = book.block(block_key) else {
                continue;
            };
            let free = &entry.cut.land_use[..entry.cut.free as usize];
            for land_use in LandUse::ALL {
                if !free.contains(&Some(land_use)) {
                    continue;
                }
                let (zone_type, density) = land_use.zoning();
                let Some(candidates) = (profiles)
                    .runtime_id_for_zone_density(zone_type, density)
                    .and_then(|profile| by_profile.get(&profile))
                else {
                    continue;
                };
                let generated = parcel_slot::has_recipe(land_use);
                for candidate in &candidates.candidates {
                    let asset = &candidate.qualified_id;
                    let need = (self.registry.get(asset))
                        .filter(|_| !candidate.params.retired_corner_side)
                        .and_then(|e| parcel_slot::parcel_need(e, land_use));
                    let Some(placed) = need else {
                        continue;
                    };
                    let need = placed.rect();
                    let want = (need.width, need.depth);
                    let request = parcel_slot::joined_request(&placed, block_key);
                    let picked = book.plot_for(block_key, &request, land_use).map(|p| p.key);
                    // the block's order for the need: each plot's key and name
                    let order: Vec<(u64, Option<u32>)> = (book.plot_order(block_key, &request, land_use))
                        .into_iter()
                        .flatten()
                        .map(|o| (o.plot.key, o.name))
                        .collect();
                    let first = out.len();
                    for piece in book.joined_pieces(block_key, &request, land_use) {
                        let Some(plot) = book.plot_to_build(block_key, &piece.plot, land_use)
                        else {
                            continue;
                        };
                        let (refusal, step) = if !piece.fits {
                            (Some("norect".to_owned()), "join_fit")
                        } else if !piece.sound {
                            (Some("unsound".to_owned()), "unsound")
                        } else {
                            let slot = self.resolve_parcel_slot(
                                asset,
                                &plot,
                                block,
                                zone_cell_m,
                                profiles,
                                graph,
                                env.road_surface,
                                env.terrain,
                                catalog,
                            );
                            match slot.err() {
                                Some(e) => (Some(format!("{e:?}")), step_of(e, generated)),
                                None => (None, ""),
                            }
                        };
                        let at = order.iter().position(|o| o.0 == piece.plot.key);
                        let name = at.and_then(|at| order[at].1);
                        let name = name.and_then(|i| keys_of(book, block_key, &[i]).first().copied());
                        out.push(JoinVerdict {
                            block: block_key,
                            land_use,
                            asset: asset.clone(),
                            want_mm: [want.0, want.1],
                            key: piece.plot.key,
                            parcels: keys_of(book, block_key, &piece.plot.parcels),
                            fits: piece.fits,
                            sound: piece.sound,
                            picked: picked == Some(piece.plot.key),
                            order: at.map(|at| at as u32),
                            name,
                            offered: false,
                            refusal,
                            step,
                            fit: FitNumbers::of(&plot.polygon, &plot.front, want, &mut scratch),
                        });
                    }
                    // the first of the order with a name that stands is offered, unless the
                    // need fits a single free parcel of the land use alone: growth then asks no
                    // joined plot for it (19.21, step 1)
                    let alone = (entry.keys.iter().enumerate()).any(|(i, &free_key)| {
                        free[i] == Some(land_use)
                            && book.free_parcel_to_build(free_key).is_some_and(|single| {
                                (placed.rule()).fits(
                                    &single.polygon,
                                    &single.front,
                                    need.width,
                                    need.depth,
                                    &mut scratch,
                                )
                            })
                    });
                    let offered = (out[first..].iter_mut())
                        .filter(|j| j.order.is_some() && j.name.is_some() && j.refusal.is_none())
                        .min_by_key(|j| j.order);
                    if let Some(join) = offered.filter(|_| !alone) {
                        join.offered = true;
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::parcel_slot_tests::painted_town;
    use super::*;
    use crate::simulation::buildings::allocator::{LandId, LandKind};

    /// A rectangle of 30 by 20 m fronting its street along its long lower side offers 30 m of
    /// width at any depth it holds and 20 m of depth, by both fits; nothing as wide as 40 m.
    #[test]
    fn a_rectangles_numbers_are_its_sides() {
        let polygon = [[0, 0], [30_000, 0], [30_000, 20_000], [0, 20_000]];
        let front = [true, false, false, false];
        let mut scratch = RectScratch::default();
        let fit = FitNumbers::of(&polygon, &front, (40_000, 10_000), &mut scratch);
        assert_eq!(fit.area_mm2, 600_000_000);
        assert_eq!((fit.widest_mm, fit.street_widest_mm), (30_000, 30_000));
        assert_eq!((fit.deepest_mm, fit.street_deepest_mm), (0, 0));
        // whatever the frontage, no edge's line carries more than the long sides' 30 m
        assert_eq!(fit.any_widest_mm, 30_000);
        assert_eq!(fit.runs, [[1, 30_000, 30_000, 30_000]]);
        let fit = FitNumbers::of(&polygon, &front, (24_000, 10_000), &mut scratch);
        assert_eq!((fit.deepest_mm, fit.street_deepest_mm), (20_000, 20_000));
        assert_eq!(greatest(0, |_| true), 0);
        assert_eq!(greatest(9, |v| v <= 4), 4);
    }

    /// A parcel round an inside street corner, each leg 30 m: the fit at the street stands a
    /// rectangle 40 m wide across the corner, on the run's chord; a generated plot's fit along
    /// one street holds no more than a leg. The numbers show the two tests apart: a need between
    /// them passed the pick's test (`rect_fit`) and was refused at the placement (`NoFit`) until
    /// round NP2 asked a generated plot's pick the placement's own fit.
    #[test]
    fn the_numbers_part_the_two_fits_at_a_street_corner() {
        let polygon = [
            [0, 0],
            [30_000, 0],
            [30_000, -30_000],
            [90_000, -30_000],
            [90_000, 60_000],
            [0, 60_000],
        ];
        let front = [true, true, false, false, false, false];
        let mut scratch = RectScratch::default();
        let want = (40_000, 30_000);
        assert!(rect_fit(&polygon, &front, want.0, want.1, &mut scratch).is_some());
        assert!(rect_fit_room(&polygon, &front, want.0, want.1, &mut scratch).is_none());
        let fit = FitNumbers::of(&polygon, &front, want, &mut scratch);
        assert_eq!(fit.street_widest_mm, 30_000);
        assert!((42_000..=42_427).contains(&fit.widest_mm), "{fit:?}");
        assert_eq!(fit.runs, [[2, 60_000, 30_000, 42_426]]);
    }

    /// On the painted town (blocks of houses, row houses, shops and industry): the causes are
    /// the free-land rows' in order, the verdicts unchanged; a `noplot` is a need that fits its
    /// parcel alone nowhere, with what the parcel offers below the want; a candidate that stands
    /// names its plot; and the joined plot a row stands on is the one its parcel names in the
    /// block's order (round NP2), the picked one first, sound and holding the rectangle.
    #[test]
    fn a_refused_candidate_carries_its_step_and_its_numbers() {
        let mut core = painted_town();
        core.adopt_book_and_seal_take();
        (core.transit_network.roadbed).compile_dirty(&core.region_graph);
        let catalog = core.demand.shared_runtime_catalog();
        let env = BuildingSiteEnvironment {
            road_surface: &core.transit_network.roadbed,
            terrain: &core.heightmap,
            parcels: Some(&core.parcels),
        };
        let allocator = &core.allocator;
        let plain = allocator.lot_verdicts(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
        let (rows, causes) = allocator.lot_causes(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
        assert_eq!(rows, plain, "the causes change no verdict");
        let free: Vec<_> = (rows.iter())
            .filter(|r| matches!(LandId::from_raw(r.parcel).kind(), LandKind::Free(_)))
            .collect();
        assert_eq!(free.len(), causes.len());
        let (mut alone, mut joined) = (0, 0);
        for (row, cause) in free.iter().zip(&causes) {
            assert_eq!((row.parcel, &row.asset), (cause.parcel, &cause.asset));
            assert_eq!(cause.parcels.first(), Some(&row.parcel), "{cause:?}");
            match row.refusal.as_deref() {
                None => {
                    assert_eq!(cause.step, "", "{cause:?}");
                    joined += usize::from(cause.parcels.len() > 1);
                }
                Some("noplot") => {
                    assert!(cause.step.starts_with("alone_"), "{cause:?}");
                    let fit = cause.fit.as_ref().expect("a noplot's numbers");
                    let [w, d] = cause.want_mm;
                    // the parcel alone fails the placement's fit: a generated plot's along one
                    // street (round NP2), an authored site's at the street
                    let land_use = core.parcels.free_parcel(row.parcel).and_then(|f| f.land_use);
                    let (widest, deepest) = if land_use.is_some_and(parcel_slot::has_recipe) {
                        (fit.street_widest_mm, fit.street_deepest_mm)
                    } else {
                        (fit.widest_mm, fit.deepest_mm)
                    };
                    assert!(widest < w && deepest < d, "{cause:?}");
                    assert!(fit.street_widest_mm <= fit.widest_mm, "{cause:?}");
                    assert_eq!(cause.pick.is_some(), cause.step == "alone_pick_elsewhere");
                    let begins_here =
                        (cause.pick.as_ref()).is_some_and(|pick| pick.first() == Some(&row.parcel));
                    assert!(!begins_here, "{cause:?}");
                    alone += 1;
                }
                Some(_) => assert!(!cause.step.is_empty(), "{cause:?}"),
            }
        }
        assert!(
            alone > 0 && joined > 0,
            "{alone} noplot rows, {joined} on joined plots"
        );
        let joins = allocator.join_verdicts(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
        assert!(joins.iter().any(|j| j.picked && j.refusal.is_none()));
        for join in &joins {
            assert!(join.parcels.len() > 1, "{join:?}");
            assert!(!join.picked || (join.fits && join.sound), "{join:?}");
            // the placement's fit (round NP2): a generated plot's along one street
            let widest = if parcel_slot::has_recipe(join.land_use) {
                join.fit.street_widest_mm
            } else {
                join.fit.widest_mm
            };
            assert_eq!(join.fits, widest >= join.want_mm[0], "{join:?}");
            assert_eq!(join.picked, join.order == Some(0), "{join:?}");
        }
        // a row on a joined plot stands on the plot its parcel names in the block's order for
        // its asset (round NP2), with that plot's verdict
        for (row, cause) in free.iter().zip(&causes) {
            if cause.parcels.len() > 1 {
                let mut parcels = cause.parcels.clone();
                parcels.sort_unstable();
                let named = (joins.iter()).find(|j| {
                    let mut theirs = j.parcels.clone();
                    theirs.sort_unstable();
                    j.asset == row.asset && j.name == Some(row.parcel) && theirs == parcels
                });
                let named = named.unwrap_or_else(|| panic!("{cause:?}"));
                assert_eq!(named.refusal, row.refusal);
            }
        }
    }
}

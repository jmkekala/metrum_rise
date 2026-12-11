// SPDX-License-Identifier: GPL-3.0-or-later

//! Every candidate of every free lot with its site verdict (`TOOLS-54`): what the demand spawn
//! would make of each lot, asked of the same slot resolve and site support solve, for the
//! `metrum-game` tool's `query lots`. With the parcel book, every free parcel of the painted
//! blocks too (`PARCEL-08` round G2): each legal asset on the plot its need takes from the land,
//! with the placement's refusal by name. Nothing in the game calls it.
//!
//! [`cause`] says why with numbers (round NP1): each free-land row's plot and the step of the
//! fit that refused it, read on the same walk, and every joined plot a block holds.

mod cause;

use super::*;
pub(crate) use cause::FitNumbers;
use cause::LotCause;

/// One candidate asset on one free lot: its verdict and its support height.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LotVerdict {
    /// The lot's raw parcel id; for free land of the parcel system, its free key.
    pub(crate) parcel: u64,
    /// The candidate's qualified asset id.
    pub(crate) asset: String,
    /// `None` when the site's support solve accepts it; else `nofit` (no slot on the lot) or
    /// the refusal's name (on free land: `noplot` when its need takes no plot from the land,
    /// else the placement's refusal, `ParcelSlotRejection`).
    pub(crate) refusal: Option<String>,
    /// The support height the solve chose (metres); 0 without a slot.
    pub(crate) support_m: f32,
    /// The lot's own verdict, the same on each of its rows: `None` when some candidate of the
    /// lot is accepted, else the refusal of its first candidate in selection order, the reason a
    /// free lot or free parcel stays empty (`docs/parcels.md` section 18.3).
    pub(crate) lot_refusal: Option<String>,
}

impl BuildingAllocator {
    /// Each free lot's candidates in parcel order, each in the profile's selection order, with
    /// the verdict of its site support alone (no neighbours taken). O(lots x candidates) solves,
    /// lots in parallel. The tests' reading; the tool reads [`Self::lot_causes`], the same rows.
    #[cfg(test)]
    pub(crate) fn lot_verdicts(
        &self,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        env: BuildingSiteEnvironment<'_>,
    ) -> Vec<LotVerdict> {
        self.lot_verdicts_with(zoning, graph, catalog, env, None)
    }

    /// [`Self::lot_verdicts`], with each free-land row's cause (its plot's parcels and, refused,
    /// the refusing step with its numbers, `cause::LotCause`), in the rows' order: the cell
    /// lots' rows have none. The verdicts are the same rows; a cause costs its fit numbers
    /// (`cause::FitNumbers`) where a fit refused.
    pub(crate) fn lot_causes(
        &self,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        env: BuildingSiteEnvironment<'_>,
    ) -> (Vec<LotVerdict>, Vec<LotCause>) {
        let mut causes = Vec::new();
        let verdicts = self.lot_verdicts_with(zoning, graph, catalog, env, Some(&mut causes));
        (verdicts, causes)
    }

    // `lot_verdicts`, the free-land rows' causes written to `causes` when one is given.
    fn lot_verdicts_with(
        &self,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        env: BuildingSiteEnvironment<'_>,
        causes: Option<&mut Vec<LotCause>>,
    ) -> Vec<LotVerdict> {
        let by_profile = self.spawn_asset_candidates_by_profile(&zoning.profiles, catalog);
        let mut verdicts: Vec<LotVerdict> = crate::thread_pools::install(|| {
            zoning
                .parcels()
                .par_iter()
                .filter(|parcel| parcel.is_available())
                .flat_map_iter(|parcel| self.parcel_verdicts(parcel, zoning, graph, env, &by_profile))
                .collect()
        });
        if let Some(book) = env.parcels {
            let rows_of = FreeParcelRows {
                book,
                zoning,
                graph,
                catalog,
                env,
                by_profile: &by_profile,
            };
            verdicts.extend(self.free_land_verdicts(&rows_of, causes));
        }
        set_lot_refusals(&mut verdicts);
        verdicts
    }

    // Every zoned free parcel of the painted blocks, by block and place, with each legal asset
    // of its land use on the plot its need takes. O(F x A) placements for F free parcels.
    fn free_land_verdicts(
        &self,
        rows_of: &FreeParcelRows<'_>,
        mut causes: Option<&mut Vec<LotCause>>,
    ) -> Vec<LotVerdict> {
        let mut rows = Vec::new();
        let mut scratch = crate::simulation::parcels::rect::RectScratch::default();
        for (_, entry) in rows_of.book.painted_blocks() {
            let free = entry.cut.free as usize;
            for (&key, zoned) in entry.keys.iter().zip(&entry.cut.land_use[..free]) {
                let Some(use_) = zoned else {
                    continue;
                };
                let causes = causes.as_deref_mut();
                self.free_parcel_rows(rows_of, key, *use_, &mut scratch, &mut rows, causes);
            }
        }
        rows
    }

    /// Why the zoned free parcel `key` of land use `land_use` stays empty (round X1,
    /// `docs/parcels.md` 19.27): the lot verdict `query lots` gives it, its first candidate's
    /// refusal in selection order (`noplot`, or the placement's refusal by name), `None` when
    /// some candidate of the land use stands on it or it has none. The same rows as
    /// [`Self::lot_verdicts`] for that parcel: `O(A)` placements for its `A` candidates.
    pub(crate) fn free_parcel_refusal(
        &self,
        key: u64,
        land_use: crate::simulation::parcels::land_use::LandUse,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        env: BuildingSiteEnvironment<'_>,
    ) -> Option<String> {
        let book = env.parcels?;
        let by_profile = self.spawn_asset_candidates_by_profile(&zoning.profiles, catalog);
        let rows_of = FreeParcelRows {
            book,
            zoning,
            graph,
            catalog,
            env,
            by_profile: &by_profile,
        };
        let mut rows = Vec::new();
        let mut scratch = crate::simulation::parcels::rect::RectScratch::default();
        self.free_parcel_rows(&rows_of, key, land_use, &mut scratch, &mut rows, None);
        set_lot_refusals(&mut rows);
        rows.into_iter().next().and_then(|row| row.lot_refusal)
    }

    // The free parcel `key`'s rows, one for each legal asset of `land_use` on the plot its need
    // takes, in selection order, appended to `rows`; each row's cause to `causes`, when given.
    fn free_parcel_rows(
        &self,
        of: &FreeParcelRows<'_>,
        key: u64,
        land_use: crate::simulation::parcels::land_use::LandUse,
        scratch: &mut crate::simulation::parcels::rect::RectScratch,
        rows: &mut Vec<LotVerdict>,
        mut causes: Option<&mut Vec<LotCause>>,
    ) {
        let book = of.book;
        let (zone_type, density) = land_use.zoning();
        let Some(candidates) = (of.zoning.profiles)
            .runtime_id_for_zone_density(zone_type, density)
            .and_then(|profile| of.by_profile.get(&profile))
        else {
            return;
        };
        for candidate in &candidates.candidates {
            let asset = candidate.qualified_id.clone();
            let entry = self.registry.get(&asset);
            // An asset its land use's recipe refuses grows on no parcel of it: its reason in
            // plain words (`docs/parcels.md` sections 21.12 and 21.16).
            if parcel_slot::has_recipe(land_use)
                && let Some(Some(Err(refusal))) = entry.map(|e| e.plots.as_ref())
            {
                if let Some(causes) = causes.as_deref_mut() {
                    causes.push(LotCause::unplaced(key, &asset, "recipe"));
                }
                rows.push(LotVerdict {
                    parcel: key,
                    asset,
                    refusal: Some(format!("recipe: {}", refusal.words())),
                    support_m: 0.0,
                    lot_refusal: None,
                });
                continue;
            }
            let need = entry.and_then(|e| parcel_slot::parcel_need(e, land_use));
            let plot = (need.as_ref())
                .and_then(|need| parcel_slot::free_land_plot(book, key, need, scratch));
            let block = plot.as_ref().and_then(|p| book.store().block(p.block));
            let (Some(plot), Some(block)) = (plot, block) else {
                if let Some(causes) = causes.as_deref_mut() {
                    let need = need.as_ref();
                    causes.push(LotCause::no_plot(book, key, &asset, land_use, need, scratch));
                }
                rows.push(LotVerdict {
                    parcel: key,
                    asset,
                    refusal: Some("noplot".into()),
                    support_m: 0.0,
                    lot_refusal: None,
                });
                continue;
            };
            let slot = self.resolve_parcel_slot(
                &asset,
                &plot,
                block,
                of.zoning,
                of.graph,
                of.env.road_surface,
                of.env.terrain,
                of.catalog,
            );
            if let Some(causes) = causes.as_deref_mut() {
                let refusal = slot.as_ref().err().copied();
                let generated = parcel_slot::has_recipe(land_use);
                let plot = (&plot, need.map(|n| n.rect()), generated);
                causes.push(LotCause::on_plot(book, key, &asset, plot, refusal, scratch));
            }
            rows.push(LotVerdict {
                parcel: key,
                asset,
                refusal: slot.as_ref().err().map(|e| format!("{e:?}")),
                support_m: slot.map_or(0.0, |slot| slot.support_height_m()),
                lot_refusal: None,
            });
        }
    }

    // One free lot's candidates with their verdicts.
    fn parcel_verdicts(
        &self,
        parcel: &ZoningParcel,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        env: BuildingSiteEnvironment<'_>,
        by_profile: &BTreeMap<u16, SpawnProfileAssetCandidates>,
    ) -> Vec<LotVerdict> {
        let candidates = by_profile
            .get(&parcel.zone_profile_runtime_id())
            .map(|c| c.candidates.as_slice())
            .unwrap_or_default();
        candidates
            .iter()
            .map(|candidate| {
                let verdict = |refusal: Option<String>, support_m| LotVerdict {
                    parcel: parcel.id().raw(),
                    asset: candidate.qualified_id.clone(),
                    refusal,
                    support_m,
                    lot_refusal: None,
                };
                let Some(mut resolved) = self.resolve_slot(
                    &candidate.qualified_id,
                    &candidate.params,
                    parcel,
                    zoning,
                    graph,
                ) else {
                    return verdict(Some("nofit".into()), 0.0);
                };
                let refusal = self
                    .prepare_site_support(
                        &mut resolved,
                        &[],
                        graph,
                        env.road_surface,
                        env.terrain,
                        &mut None,
                    )
                    .err()
                    .map(|e| format!("{e:?}"));
                verdict(refusal, resolved.support_height_m)
            })
            .collect()
    }
}

// What a free parcel's rows read: the book, the zoning, the graph, the catalog, the site's
// environment and the candidates by profile.
struct FreeParcelRows<'a> {
    book: &'a crate::simulation::parcels::book::ParcelBook,
    zoning: &'a ZoningSystem,
    graph: &'a RegionGraph,
    catalog: &'a RuntimeEconomyCatalog,
    env: BuildingSiteEnvironment<'a>,
    by_profile: &'a BTreeMap<u16, SpawnProfileAssetCandidates>,
}

// Each row's lot verdict (`LotVerdict::lot_refusal`): a lot's rows are consecutive, in its
// profile's selection order. O(rows).
fn set_lot_refusals(rows: &mut [LotVerdict]) {
    let mut start = 0;
    while start < rows.len() {
        let lot = rows[start].parcel;
        let end = start + rows[start..].iter().take_while(|r| r.parcel == lot).count();
        let stands = rows[start..end].iter().any(|r| r.refusal.is_none());
        let reason = (!stands).then(|| rows[start].refusal.clone()).flatten();
        for row in &mut rows[start..end] {
            row.lot_refusal = reason.clone();
        }
        start = end;
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later

//! Every candidate of every free lot with its site verdict (`TOOLS-54`): what the demand spawn
//! would make of each lot, asked of the same slot resolve and site support solve, for the
//! `metrum-game` tool's `query lots`. With the parcel book, every free parcel of the painted
//! blocks too (`PARCEL-08` round G2): each legal asset on the plot its need takes from the land,
//! with the placement's refusal by name. Nothing in the game calls it.

use super::*;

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
}

impl BuildingAllocator {
    /// Each free lot's candidates in parcel order, each in the profile's selection order, with
    /// the verdict of its site support alone (no neighbours taken). O(lots x candidates) solves,
    /// lots in parallel.
    pub(crate) fn lot_verdicts(
        &self,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        env: BuildingSiteEnvironment<'_>,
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
            verdicts.extend(self.free_land_verdicts(book, zoning, graph, catalog, env, &by_profile));
        }
        verdicts
    }

    // Every zoned free parcel of the painted blocks, by block and place, with each legal asset
    // of its land use on the plot its need takes. O(F x A) placements for F free parcels.
    fn free_land_verdicts(
        &self,
        book: &crate::simulation::parcels::book::ParcelBook,
        zoning: &ZoningSystem,
        graph: &RegionGraph,
        catalog: &RuntimeEconomyCatalog,
        env: BuildingSiteEnvironment<'_>,
        by_profile: &BTreeMap<u16, SpawnProfileAssetCandidates>,
    ) -> Vec<LotVerdict> {
        let mut rows = Vec::new();
        let mut scratch = crate::simulation::parcels::rect::RectScratch::default();
        for (_, entry) in book.painted_blocks() {
            let free = entry.cut.free as usize;
            for (&key, zoned) in entry.keys.iter().zip(&entry.cut.zoned[..free]) {
                let Some(use_) = zoned else {
                    continue;
                };
                let (zone_type, density) = use_.zoning();
                let Some(candidates) = (zoning.profiles)
                    .runtime_id_for_zone_density(zone_type, density)
                    .and_then(|profile| by_profile.get(&profile))
                else {
                    continue;
                };
                for candidate in &candidates.candidates {
                    let asset = candidate.qualified_id.clone();
                    let need = self.registry.get(&asset).and_then(|e| e.plot_need());
                    let plot = need.and_then(|need| {
                        parcel_slot::free_land_plot(book, key, &need, &mut scratch)
                    });
                    let block = plot.as_ref().and_then(|p| book.store().block(p.block));
                    let (Some(plot), Some(block)) = (plot, block) else {
                        rows.push(LotVerdict {
                            parcel: key,
                            asset,
                            refusal: Some("noplot".into()),
                            support_m: 0.0,
                        });
                        continue;
                    };
                    let slot = self.resolve_parcel_slot(
                        &asset,
                        &plot,
                        block,
                        zoning,
                        graph,
                        env.road_surface,
                        env.terrain,
                        catalog,
                    );
                    rows.push(LotVerdict {
                        parcel: key,
                        asset,
                        refusal: slot.as_ref().err().map(|e| format!("{e:?}")),
                        support_m: slot.map_or(0.0, |slot| slot.support_height_m()),
                    });
                }
            }
        }
        rows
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

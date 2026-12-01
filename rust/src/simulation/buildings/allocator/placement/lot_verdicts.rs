// SPDX-License-Identifier: GPL-3.0-or-later

//! Every candidate of every free lot with its site verdict (`TOOLS-54`): what the demand spawn
//! would make of each lot, asked of the same slot resolve and site support solve, for the
//! `metrum-game` tool's `query lots`. Nothing in the game calls it.

use super::*;

/// One candidate asset on one free lot: its verdict and its support height.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LotVerdict {
    /// The lot's raw parcel id.
    pub(crate) parcel: u64,
    /// The candidate's qualified asset id.
    pub(crate) asset: String,
    /// `None` when the site's support solve accepts it; else `nofit` (no slot on the lot) or
    /// the refusal's name.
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
        crate::thread_pools::install(|| {
            zoning
                .parcels()
                .par_iter()
                .filter(|parcel| parcel.is_available())
                .flat_map_iter(|parcel| self.parcel_verdicts(parcel, zoning, graph, env, &by_profile))
                .collect()
        })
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

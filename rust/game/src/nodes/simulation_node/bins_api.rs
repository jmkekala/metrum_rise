// SPDX-License-Identifier: GPL-3.0-or-later

//! The garbage bins of the city as the game draws and empties them (`docs/vehicles.md` "Garbage
//! collection"); the rules are in [`crate::nodes::sim::core::garbage`].
//!
//! Queries yield while the simulation is busy. An impact waits for the current tick.

use super::taxi_api::{PAVEMENT_REACH_M, nearest_road, place_by_road};
use super::*;
use crate::nodes::sim::core::service_rounds::LAND_M;
use crate::simulation::buildings::allocator::building_local_xz_pos;
use crate::simulation::buildings::bins::BinKind;

// The way through the waste station in its own frame, for the player's truck: the lane in through
// its gate, the weighbridge, where a truck turns, where it tips with its nose along +X, and its
// gate out.
const STATION_WAY: [[f32; 3]; 5] = [
    [5.1, 0.0, 45.0],
    [5.1, 0.0, 25.5],
    [15.0, 0.0, 7.0],
    [-20.2, 0.0, 7.0],
    [-2.3, 0.0, 45.0],
];

#[godot_api(secondary)]
impl SimulationNode {
    /// Mark a bin in a helper's hands until returned, even after its contents are emptied.
    #[func]
    pub fn hold_garbage_bin(&self, key: i64, place: i64, held: bool) {
        self.lock_core().hold_bin(key, place as usize, held);
    }

    /// Push a loose bin by the inward component of the player's velocity. Returns the new
    /// ground centre and yaw, or nil when the bin stopped the car.
    #[func]
    pub fn push_garbage_bin(&self, key: i64, place: i64, push: Vector2) -> Variant {
        if !BinKind::SmallGreen.tips(push) {
            return Variant::nil();
        }
        let mut core = self.lock_core();
        core.prepare_site_queries();
        let Some(f) = core.push_bin(key, place as usize, push) else {
            return Variant::nil();
        };
        Vector4::new(f.at[0], f.at[1], f.at[2], f.yaw).to_variant()
    }

    /// Right yesterday's empty bins beyond drawing distance. True when the view needs refreshing.
    #[func]
    pub fn right_empty_bins(&self, eye: Vector3) -> bool {
        self.try_lock_core().is_some_and(|mut core| core.right_empty_bins(eye))
    }

    /// The bins of the buildings whose middle lies in the square of `side_m` from `corner`:
    /// `bins`, six floats each: x, y, z, the turn (0 has the front along +Z), the kind
    /// ([`BinKind`]) and the sacks beside it. `whole` says whether all are planned. There are
    /// also key and place pairs, by home position any fallen pose and litter (xyz, yaw, model), and
    /// the square's `stamp` ([`Self::get_garbage_stamps`]).
    /// The simulation plans the others one after the other, for a later call. `O(buildings of the chunks it touches)`.
    #[func]
    pub fn get_garbage_bins(&self, corner: Vector2, side_m: f32) -> Variant {
        let Some(mut core) = self.try_lock_core() else {
            return false.to_variant();
        };
        core.prepare_site_queries();
        let mut rows = Vec::new();
        let mut ids = Vec::new();
        let mut falls = VarDictionary::new();
        let mut litter = VarDictionary::new();
        let high = corner + Vector2::splat(side_m);
        let stamp = core.garbage_ground_stamp(corner, high);
        let whole = each_planned(&mut core, corner, high, |core, i| {
            let (key, _, bins) = core.garbage_of(i);
            let bins = bins.to_vec();
            for (k, bin) in bins.iter().enumerate() {
                let (kind, sacks) = (bin.kind as u8 as f32, core.bin_sacks_and_load(key, k).0);
                rows.extend([bin.at.x, bin.at.y, bin.at.z, bin.yaw, kind, sacks as f32]);
                ids.extend([key, k as i64]);
                if let Some(f) = core.filled_bin(key, k).and_then(|b| b.fall) {
                    falls.set(bin.at, Vector4::new(f.at[0], f.at[1], f.at[2], f.yaw));
                }
                let pieces = core.bin_litter(key, k);
                if !pieces.is_empty() {
                    litter.set(bin.at, PackedFloat32Array::from(pieces));
                }
            }
        });
        vdict! { "bins": PackedFloat32Array::from(rows), "whole": whole,
            "ids": PackedInt64Array::from(ids), "falls": falls, "litter": litter, "stamp": stamp }.to_variant()
    }

    /// A number for each of `across` by `across` squares of `side_m` from `corner`, x first: another
    /// one once a building there came, went or changed, so that only those squares need
    /// [`Self::get_garbage_bins`] again (`RENDER-162`). `false` while the simulation is busy.
    /// `O(buildings of the chunks each touches)`, for when some building changed.
    #[func]
    pub fn get_garbage_stamps(&self, corner: Vector2, side_m: f32, across: i32) -> Variant {
        let Some(core) = self.try_lock_core() else {
            return false.to_variant();
        };
        (0..across * across)
            .map(|k| {
                let low = corner + Vector2::new((k % across) as f32, (k / across) as f32) * side_m;
                core.garbage_ground_stamp(low, low + Vector2::splat(side_m))
            })
            .collect::<PackedInt64Array>()
            .to_variant()
    }

    /// Buildings within `radius_m` with a full bin or spill, nearest first and at most `most`:
    /// `key` (the same for as long as it stands), `kerb` (where its way meets the street), `stop`
    /// (the lane beside it), `shed` (whether the bins stand in one) and `bins`, the full ones, eight
    /// floats each: x, y, z, turn, kind, the place to give to [`Self::empty_garbage_bin`], the sacks
    /// beside it and what it fills of a truck with them, in small bins. `falls` maps place to xyz and yaw.
    /// Buildings no call has planned yet may be missing.
    #[func]
    pub fn get_full_bins(&self, near: Vector3, radius_m: f32, most: i64) -> Variant {
        let Some(mut core) = self.try_lock_core() else {
            return false.to_variant();
        };
        core.prepare_site_queries();
        let near = Vector2::new(near.x, near.z);
        // The kerb is asked for, not the middle: large land reaches far back.
        let reach = Vector2::splat(radius_m + LAND_M);
        let mut found: Vec<(f32, usize)> = Vec::new();
        each_planned(&mut core, near - reach, near + reach, |core, i| {
            let (key, kerb, bins) = core.garbage_of(i);
            let (far, count) = (near.distance_to(Vector2::new(kerb.x, kerb.z)), bins.len());
            if far <= radius_m && (0..count).any(|k| core.bin_is_full(key, k)) {
                found.push((far, i));
            }
        });
        found.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut out = Array::<VarDictionary>::new();
        for (_, i) in found {
            if out.len() >= usize::try_from(most).unwrap_or(0) {
                break;
            }
            let (key, kerb, bins) = core.garbage_of(i);
            let bins = bins.to_vec();
            let Some(road) = nearest_road(&core.region_graph, kerb, PAVEMENT_REACH_M) else {
                continue;
            };
            let mut rows = Vec::new();
            let mut falls = VarDictionary::new();
            for (k, bin) in bins.iter().enumerate() {
                if bin.kind != BinKind::Shed && core.bin_is_full(key, k) {
                    if let Some(f) = core.filled_bin(key, k).and_then(|b| b.fall) {
                        falls.set(k as i64, Vector4::new(f.at[0], f.at[1], f.at[2], f.yaw));
                    }
                    let kind = bin.kind as u8 as f32;
                    let (sacks, load) = core.bin_sacks_and_load(key, k);
                    rows.extend([bin.at.x, bin.at.y, bin.at.z, bin.yaw, kind, k as f32]);
                    rows.extend([sacks as f32, load as f32]);
                }
            }
            if rows.is_empty() {
                continue;
            }
            let aside = Vector3::new(kerb.x - road.at.x, 0.0, kerb.z - road.at.z);
            let aside = aside.try_normalized().unwrap_or(Vector3::ZERO);
            let shed = bins[0].kind == BinKind::Shed;
            out.push(&vdict! {
                "key": key,
                "falls": falls,
                "kerb": kerb,
                "stop": road.at + aside * (road.edge.width * 0.25),
                "shed": shed,
                "shed_at": if shed { Vector4::new(bins[0].at.x, bins[0].at.y, bins[0].at.z, bins[0].yaw) } else { Vector4::ZERO },
                "bins": PackedFloat32Array::from(rows),
            });
        }
        out.to_variant()
    }

    /// Empties the bin at `place` of the building of `key` and takes the sacks beside it along.
    /// `false` when it could not be done now.
    #[func]
    pub fn empty_garbage_bin(&self, key: i64, place: i64) -> bool {
        let Some(mut core) = self.try_lock_core() else {
            return false;
        };
        core.empty_bin(key, usize::try_from(place).unwrap_or(usize::MAX));
        true
    }

    /// How the city's garbage stands: `bins`, how many of them are `full` and `overfull` (with
    /// sacks beside them), and `streets`, at most `most` between two crossings where they are
    /// overfull, the longest waiting first: `at`, the middle of its buildings' kerbs, how many
    /// `buildings` and the most `days` since one of their bins was emptied. `O(buildings)`, for when somebody asks.
    #[func]
    pub fn get_garbage_overview(&self, most: i64) -> Variant {
        let Some(core) = self.try_lock_core() else {
            return false.to_variant();
        };
        let overview = core.garbage_overview();
        let streets: Array<VarDictionary> = (overview.streets.iter())
            .take(usize::try_from(most).unwrap_or(0))
            .map(|street| {
                let y = core.get_world_surface_height_internal(street.at);
                vdict! {
                    "at": Vector3::new(street.at.x, y, street.at.y),
                    "buildings": street.buildings as i64,
                    "days": i64::from(street.days),
                }
            })
            .collect();
        vdict! {
            "bins": overview.bins as i64,
            "full": overview.full as i64,
            "overfull": overview.overfull as i64,
            "streets": streets,
        }
        .to_variant()
    }

    /// The buildings to put a sign over, for garbage that has lain beside their bins for
    /// `min_days`: six floats each: x and z of the building's middle with the height of its roof
    /// between them, the days since the bins were emptied, its street's number while the roads
    /// stay, and the kind of trouble (0, garbage). `O(buildings)`, for a call a second.
    #[func]
    pub fn get_building_signs(&self, min_days: i64) -> Variant {
        let Some(core) = self.try_lock_core() else {
            return false.to_variant();
        };
        let mut rows = Vec::new();
        for (i, street, days) in core.neglected_buildings(min_days.max(0) as u32) {
            let building = &core.allocator.buildings[i];
            let entry = core.allocator.registry.get(&building.asset_id);
            let roof = (entry.iter().flat_map(|entry| &entry.manifest.mesh_parts))
                .filter_map(|part| Some(part.position[1] + part.imported_bounds?[1][1] * part.scale))
                .fold(0.0, f32::max);
            let top = building.support_height_m + roof;
            rows.extend([building.center_x, top, building.center_y]);
            rows.extend([days as f32, street as f32, 0.0]);
        }
        PackedFloat32Array::from(rows).to_variant()
    }

    /// The waste station nearest `near` that can be driven to: `id`, `way`, `place` and `stop` as
    /// [`Self::get_delivery_places`] gives them, and `yard`, the points of `STATION_WAY` on its
    /// ground; empty in a city without one. `O(buildings)`, for when the player asks.
    #[func]
    pub fn get_nearest_waste_station(&self, near: Vector3) -> Variant {
        let Some(mut core) = self.try_lock_core() else {
            return false.to_variant();
        };
        core.prepare_site_queries();
        let near = Vector2::new(near.x, near.z);
        let far = |i: usize| {
            let b = &core.allocator.buildings[i];
            near.distance_to(Vector2::new(b.center_x, b.center_y))
        };
        let mut found: Vec<(f32, usize)> = core.waste_stations().map(|i| (far(i), i)).collect();
        found.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        (found.into_iter())
            .find_map(|(_, i)| {
                let mut place = place_by_road(&core, i, "waste")?;
                let building = &core.allocator.buildings[i];
                let entry = core.allocator.registry.get(&building.asset_id)?;
                let front = entry.manifest.building_frontage_forward();
                let yard = STATION_WAY.map(|local| {
                    let at = building_local_xz_pos(building, local, front);
                    Vector3::new(at.x, core.get_world_surface_height_internal(at), at.y)
                });
                place.set("yard", PackedVector3Array::from(yard));
                Some(place)
            })
            .unwrap_or_default()
            .to_variant()
    }
}

// Calls `visit` for each building in the square whose bins are planned; whether that was all.
fn each_planned(
    core: &mut SimCore,
    low: Vector2,
    high: Vector2,
    mut visit: impl FnMut(&mut SimCore, usize),
) -> bool {
    let mut whole = true;
    for i in core.buildings_in(low, high) {
        if core.garbage_is_planned(i) {
            visit(core, i);
        } else {
            whole = false;
        }
    }
    whole
}

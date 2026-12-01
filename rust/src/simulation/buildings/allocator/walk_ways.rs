// SPDX-License-Identifier: GPL-3.0-or-later

//! Each building's walked way between its door and its kerb point (`PARK-40` round W2): the
//! asset's paved way ([`crate::assets::AssetEntry::door_way`]) placed in the world, then the
//! entrance's `curb_pos`, beside `entrances` and by the same building index. A walker leaving a
//! door walks it as it stands; one arriving walks it reversed. A building whose walkers keep
//! the straight line (no way, a straight way, no foot lane) holds an empty span, and its entrance
//! a `walk_m` of zero.
//!
//! Shaped like the parking system's `CarWays`: a 12-byte span per building and one shared point
//! pool. A full rebuild lays the pool out afresh, in building order; a local update or a removal
//! frees its run on a free list by length, and the next way of that length takes the newest
//! such run, so local edits are O(their points) and nothing is moved. Derived from the
//! buildings, their entrances and the registry; never saved.

use super::{Building, BuildingEntrance, building_local_xz_pos};
use crate::assets::AssetRegistry;
use crate::simulation::buildings::walk_plan::MAX_WAY_POINTS;
use godot::prelude::Vector2;

/// The most points a building's walked way holds: the asset's way and the kerb point.
pub(crate) const WALK_WAY_POINTS: usize = MAX_WAY_POINTS + 1;

// One building's way: 12 bytes. `len` 0 is no way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Span {
    start: u32,
    len: u32,
    metres: f32,
}

/// Every building's walked way, by building index.
#[derive(Clone, Debug, Default)]
pub(crate) struct WalkWays {
    spans: Vec<Span>,
    points: Vec<Vector2>,
    // By length: the start offsets of freed runs of that many points, newest last.
    free_runs: [Vec<u32>; WALK_WAY_POINTS + 1],
}

/// The world points of `asset_way` (asset-local `[x, z]`) for a building at `center` facing
/// `facing` whose asset fronts `frontage_forward`, into `out`; returns how many. The one
/// placement of a way, shared by placed buildings and candidate sites so a quote for an empty
/// lot walks what the building placed there will. O(way points), no allocation.
pub(crate) fn place_way(
    asset_way: &[[f32; 2]],
    center: Vector2,
    facing: Vector2,
    frontage_forward: [f32; 3],
    out: &mut [Vector2; WALK_WAY_POINTS],
) -> usize {
    let (basis_x, basis_z) = super::building_local_xz_basis(facing, frontage_forward);
    let count = asset_way.len().min(MAX_WAY_POINTS);
    for (slot, &[x, z]) in out.iter_mut().zip(&asset_way[..count]) {
        *slot = center + basis_x * x + basis_z * z;
    }
    count
}

/// A polyline's length, leg by leg in travel order. O(points).
pub(crate) fn way_length(points: &[Vector2]) -> f32 {
    points.windows(2).map(|w| w[0].distance_to(w[1])).sum()
}

// Building `building`'s walked way into `out`, door first, its kerb point last; 0 points where
// its entrance walks the straight line. O(way points) and one registry lookup.
fn building_way(
    building: &Building,
    entrance: &BuildingEntrance,
    registry: &AssetRegistry,
    out: &mut [Vector2; WALK_WAY_POINTS],
) -> usize {
    if entrance.walk_m <= 0.0 {
        return 0;
    }
    let Some(asset) = registry.get(&building.asset_id) else {
        return 0;
    };
    let Some(way) = asset.door_way.as_deref() else {
        return 0;
    };
    let frontage = asset.manifest.building_frontage_forward();
    debug_assert_eq!(
        building_local_xz_pos(building, [way[0][0], 0.0, way[0][1]], frontage),
        entrance.door_pos,
        "a way starts at its door"
    );
    let center = Vector2::new(building.center_x, building.center_y);
    let count = place_way(way, center, building.facing_dir, frontage, out);
    out[count] = entrance.curb_pos;
    count + 1
}

impl WalkWays {
    /// Building `building`'s walked way, door first and kerb point last; empty where its
    /// walkers walk the straight line, or beyond the column. O(1).
    pub(crate) fn way(&self, building: usize) -> &[Vector2] {
        self.spans.get(building).map_or(&[], |span| {
            &self.points[span.start as usize..(span.start + span.len) as usize]
        })
    }

    /// The buildings the column holds. O(1).
    pub(crate) fn len(&self) -> usize {
        self.spans.len()
    }

    /// Building `building`'s walked way's length as stored, 0 without one. O(1).
    #[cfg(test)]
    pub(crate) fn metres(&self, building: usize) -> f32 {
        self.spans.get(building).map_or(0.0, |span| span.metres)
    }

    /// The column's memory in bytes: spans and pool, live and freed. O(1).
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.spans.len() * std::mem::size_of::<Span>()
            + self.points.len() * std::mem::size_of::<Vector2>()
    }

    /// Drops every way. O(1) amortised.
    pub(crate) fn clear(&mut self) {
        self.spans.clear();
        self.points.clear();
        self.free_runs.iter_mut().for_each(Vec::clear);
    }

    /// Lays the column out afresh for `buildings` and their current `entrances`, in building
    /// order, with no freed runs. O(buildings) plus O(way points) and one registry lookup per
    /// building with a way; serial, a gather of a few points per such building on an entrance
    /// rebuild (edit and load paths only, never per tick).
    pub(crate) fn rebuild(
        &mut self,
        buildings: &[Building],
        entrances: &[BuildingEntrance],
        registry: &AssetRegistry,
    ) {
        self.clear();
        self.spans.reserve(buildings.len());
        let mut buf = [Vector2::ZERO; WALK_WAY_POINTS];
        for (building, entrance) in buildings.iter().zip(entrances) {
            let count = building_way(building, entrance, registry, &mut buf);
            let start = self.points.len() as u32;
            self.points.extend_from_slice(&buf[..count]);
            self.spans.push(Span {
                start,
                len: count as u32,
                metres: way_length(&buf[..count]),
            });
        }
    }

    /// Re-derives the ways of `changed` buildings in place, from their current entrances; the
    /// column must hold every building. O(changed × way points).
    pub(crate) fn update(
        &mut self,
        changed: &[usize],
        buildings: &[Building],
        entrances: &[BuildingEntrance],
        registry: &AssetRegistry,
    ) {
        debug_assert_eq!(self.spans.len(), buildings.len());
        let mut buf = [Vector2::ZERO; WALK_WAY_POINTS];
        for &index in changed {
            let count = building_way(&buildings[index], &entrances[index], registry, &mut buf);
            self.set(index, &buf[..count]);
        }
    }

    /// Appends the way of the last building, whose entrance was just appended. O(way points).
    pub(crate) fn push(
        &mut self,
        building: &Building,
        entrance: &BuildingEntrance,
        registry: &AssetRegistry,
    ) {
        self.spans.push(Span::default());
        let mut buf = [Vector2::ZERO; WALK_WAY_POINTS];
        let count = building_way(building, entrance, registry, &mut buf);
        self.set(self.spans.len() - 1, &buf[..count]);
    }

    /// Removes building `index`'s way as `Vec::swap_remove` removes its entrance. O(1).
    pub(crate) fn swap_remove(&mut self, index: usize) {
        if index < self.spans.len() {
            self.free(index);
            self.spans.swap_remove(index);
        }
    }

    // Frees building `index`'s run. O(1).
    fn free(&mut self, index: usize) {
        let span = std::mem::take(&mut self.spans[index]);
        if span.len > 0 {
            self.free_runs[span.len as usize].push(span.start);
        }
    }

    // Stores `points` as building `index`'s way, freeing the run it had. O(points).
    fn set(&mut self, index: usize, points: &[Vector2]) {
        self.free(index);
        let len = points.len();
        if len == 0 {
            return;
        }
        let start = match self.free_runs[len].pop() {
            Some(start) => {
                self.points[start as usize..start as usize + len].copy_from_slice(points);
                start
            }
            None => {
                let start = self.points.len() as u32;
                self.points.extend_from_slice(points);
                start
            }
        };
        self.spans[index] = Span {
            start,
            len: len as u32,
            metres: way_length(points),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(n: usize, at: f32) -> Vec<Vector2> {
        (0..n).map(|k| Vector2::new(at, k as f32)).collect()
    }

    #[test]
    fn freed_runs_are_reused_and_removal_follows_swap_remove() {
        let mut ways = WalkWays::default();
        ways.spans.resize(3, Span::default());
        ways.set(0, &way(4, 0.0));
        ways.set(2, &way(3, 2.0));
        assert_eq!(ways.way(0), way(4, 0.0));
        assert!(ways.way(1).is_empty());
        assert_eq!(ways.metres(2), 2.0);
        // A new way of the freed length takes the freed run; the pool does not grow.
        let pool = ways.points.len();
        ways.set(0, &way(4, 5.0));
        assert_eq!(ways.points.len(), pool);
        assert_eq!(ways.way(0), way(4, 5.0));
        ways.set(1, &way(4, 1.0));
        assert_eq!(ways.way(1), way(4, 1.0));
        // Building 0 removed: building 2 takes its index, as the entrances do.
        ways.swap_remove(0);
        assert_eq!(ways.len(), 2);
        assert_eq!(ways.way(0), way(3, 2.0));
        // Its run is free again.
        ways.set(0, &way(4, 6.0));
        assert_eq!(ways.way(0), way(4, 6.0));
        assert_eq!(ways.way(1), way(4, 1.0));
        assert!(ways.way(2).is_empty());
        ways.set(1, &[]);
        assert!(ways.way(1).is_empty());
    }
}

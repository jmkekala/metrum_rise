// SPDX-License-Identifier: GPL-3.0-or-later

//! A building place's yard way (`PARK-40` round W3): the walk across its plot's paving between
//! the place and its building's door, with no street in between. The building site's stop way
//! ([`crate::simulation::buildings::allocator::Site::stop_ways`], an authored asset's solved
//! once per asset) placed in the world with the building, the place first and the door last.
//! Kept in the place's `yard` column and the [`ways::YardWays`] pool, derived with the place's
//! access and never saved. A walker between a place with one and the door of its building walks
//! it (as stored to the door, reversed to the car) and is priced as walked; every other walk from
//! or to a place is the network walk it was.

use super::*;
use crate::assets::asset::validation::MAX_ROUTE_POINTS;
use crate::simulation::buildings::allocator::BuildingAllocator;
use crate::simulation::buildings::allocator::walk_ways::{WALK_WAY_POINTS, place_way};
use crate::simulation::economy::agents::tick::{AccessPath, MANEUVER_POINTS};
use godot::prelude::Vector2;

/// A yard way's points, placed: at most `MAX_ROUTE_POINTS`.
pub(super) type YardPoints = ([[f32; 2]; MAX_ROUTE_POINTS], usize);

impl ParkingSystem {
    /// The yard way of place row `p` from its building and that building's asset, the place
    /// first; no points for a place that is not a building's, or without one. O(way points) and
    /// one registry lookup.
    pub(super) fn derive_yard_way(&self, p: usize, allocator: &BuildingAllocator) -> YardPoints {
        let mut out = ([[0.0; 2]; MAX_ROUTE_POINTS], 0);
        let PlaceSource::Building { building, anchor } = self.places.source[p] else {
            return out;
        };
        let Some(host) = allocator
            .building_handles
            .resolve(Handle::from_bits(building))
        else {
            return out;
        };
        let Some(parts) = allocator.site_of(host) else {
            return out;
        };
        let host = &allocator.buildings[host];
        let Ok(k) = parts.stop_ways.binary_search_by_key(&anchor, |(a, _)| *a) else {
            return out;
        };
        let mut placed = [Vector2::ZERO; WALK_WAY_POINTS];
        let count = place_way(
            &parts.stop_ways[k].1,
            Vector2::new(host.center_x, host.center_y),
            host.facing_dir,
            parts.asset.manifest.building_frontage_forward(),
            &mut placed,
        )
        .min(MAX_ROUTE_POINTS);
        for (slot, p) in out.0.iter_mut().zip(&placed[..count]) {
            *slot = [p.x, p.y];
        }
        out.1 = count;
        out
    }

    /// Stores `points` as place row `p`'s yard way, freeing the one it had. O(points).
    pub(super) fn set_yard_way(&mut self, p: usize, points: &[[f32; 2]]) {
        let old = self.places.yard[p];
        if old != ways::NO_WAY {
            if self.yard_ways.points(old) == points {
                return;
            }
            self.yard_ways.remove(old);
        }
        self.places.yard[p] = if ways::YardWays::storable(points) {
            self.yard_ways.insert(points)
        } else {
            ways::NO_WAY
        };
    }

    // Place row `p`'s yard way, empty without one. O(1).
    fn yard_points(&self, p: usize) -> &[[f32; 2]] {
        match self.places.yard[p] {
            ways::NO_WAY => &[],
            way => self.yard_ways.points(way),
        }
    }

    /// Every building place's yard way, for the tools (`metrum-game query yards`): its
    /// building's handle bits, its anchor index, its points (place first; empty without one)
    /// and its length as priced, in place-row order. O(places).
    pub fn building_yard_ways(
        &self,
    ) -> impl Iterator<Item = (u64, u32, &[[f32; 2]], Option<f32>)> + '_ {
        (0..self.places.len()).filter_map(move |p| match self.places.source[p] {
            PlaceSource::Building { building, anchor } => {
                let way = self.places.yard[p];
                let metres = (way != ways::NO_WAY).then(|| self.yard_ways.metres(way));
                Some((building, anchor, self.yard_points(p), metres))
            }
            _ => None,
        })
    }

    /// The length of `place`'s yard way to the door of the building whose handle bits are
    /// `building`: `None` unless the place is that building's and has one. O(1).
    pub fn yard_metres(&self, place: Handle<Place>, building: u64) -> Option<f32> {
        let p = self.place_handles.resolve(place)?;
        let PlaceSource::Building { building: host, .. } = self.places.source[p] else {
            return None;
        };
        match self.places.yard[p] {
            way if way != ways::NO_WAY && host == building => Some(self.yard_ways.metres(way)),
            _ => None,
        }
    }

    /// `place`'s building's handle bits and its yard walk's seconds at the walking speed quotes
    /// use, for the catchments; `None` without a yard way. O(1).
    pub(super) fn yard_seconds(&self, place: Handle<Place>) -> Option<(u64, f32)> {
        let p = self.place_handles.resolve(place)?;
        let PlaceSource::Building { building, .. } = self.places.source[p] else {
            return None;
        };
        (self.places.yard[p] != ways::NO_WAY).then(|| {
            let metres = self.yard_ways.metres(self.places.yard[p]);
            (building, metres / crate::config::AGENT_WALK_SPEED_MS)
        })
    }

    /// The handle bits of the building whose lot `place` lies on; `None` for a place elsewhere. O(1).
    pub fn place_building(&self, place: Handle<Place>) -> Option<u64> {
        match self.places.source[self.place_handles.resolve(place)?] {
            PlaceSource::Building { building, .. } => Some(building),
            _ => None,
        }
    }

    /// The yard walk of `place`: from the place to its building's door (`to_door`), or back,
    /// copied onto the stack; `None` without a yard way. O(its points), no allocation.
    pub fn yard_path(
        &self,
        place: Handle<Place>,
        to_door: bool,
    ) -> Option<AccessPath<'static>> {
        let p = self.place_handles.resolve(place)?;
        let way = self.yard_points(p);
        if way.len() < 2 {
            return None;
        }
        let mut points = [Vector2::ZERO; MANEUVER_POINTS];
        let count = way.len().min(MANEUVER_POINTS);
        for (k, &[x, z]) in way[..count].iter().enumerate() {
            points[if to_door { k } else { count - 1 - k }] = Vector2::new(x, z);
        }
        Some(AccessPath::Yard { points, count })
    }

    /// Test builds: place row `p`'s stored yard way against a fresh derivation, bit for bit.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn audit_yard_way(&self, p: usize, allocator: &BuildingAllocator) {
        let (points, count) = self.derive_yard_way(p, allocator);
        let expected: &[[f32; 2]] = if count >= 2 { &points[..count] } else { &[] };
        assert_eq!(
            self.yard_points(p),
            expected,
            "place row {p} keeps a stale yard way",
        );
    }

    /// The car places of building `building` (its handle bits), in source order: the walker tests'
    /// and the agent tool's staging. O(the building's places).
    pub fn building_places(&self, building: u64) -> Vec<Handle<Place>> {
        self.building_sources
            .get(&building)
            .into_iter()
            .flatten()
            .filter_map(|source| self.sources.get(source))
            .flatten()
            .copied()
            .collect()
    }

    /// The yard way pool's memory in bytes, live and freed, and the places holding one.
    /// O(places), test builds only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn yard_way_bytes(&self) -> (usize, usize) {
        let held = self
            .places
            .yard
            .iter()
            .filter(|&&w| w != ways::NO_WAY)
            .count();
        (
            self.yard_ways.bytes() + self.places.len() * std::mem::size_of::<u32>(),
            held,
        )
    }
}

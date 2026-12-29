// SPDX-License-Identifier: GPL-3.0-or-later

//! Buildings re-seated on a street that moved with the ground (`TERRAIN-75`): with the terrain
//! brush's "Roads follow" on, each building fronting a moved road takes the height placement
//! would choose on the new road and ground, its level pad (house and paved yard) as one piece,
//! with a steeper drive only where it would hang over or under its street otherwise
//! (`TERRAIN-94`).

use super::site::{HANGING_RAMP_CAP, RampScratch, site_hangs};
use crate::simulation::buildings::allocator::{BuildingAllocator, BuildingSiteEnvironment};
use crate::simulation::network::graph::RegionGraph;
use godot::prelude::Vector2;
use rayon::prelude::*;

// What the re-seat's solves say of one candidate.
enum Seat {
    // Its new height and its support footprint.
    Moves(f32, Vec<Vector2>),
    // The height it has is the one it would choose, or no height is allowed and it joins its
    // street, or hung before the road moved.
    Keeps,
    // No height is allowed, and it would come to hang.
    Hangs,
}

impl BuildingAllocator {
    /// Re-seats `candidates` (ascending, deduplicated) by the placement height rule
    /// ([`Self::reseated_support_height`]) as one group, and returns each re-seated building's
    /// index and old height, ascending. A building with no allowed height keeps its own while it
    /// joins its street; where it would hang at it ([`site_hangs`], `TERRAIN-94`), its drives
    /// may be as steep as 1:2 ([`HANGING_RAMP_CAP`]) instead. `None`, with nothing changed, when
    /// a building still comes to hang: one that hung before the road moved does not count. The
    /// neighbour rule (`TERRAIN-83`: pads within `0.5 d + 2 m`) holds against the buildings that
    /// keep their height; those re-seated together are no fixed neighbours of one another. A
    /// building whose new height breaks it against a kept one keeps its height too, which makes
    /// it a fixed neighbour of the rest: the check repeats until no building is dropped (a fixed
    /// point, at most `candidates` passes; the group only shrinks, so the result does not depend
    /// on order).
    /// O(candidates × one support solve), the solves in parallel, plus O(passes × candidates ×
    /// sites near each); at most one more solve and one ramp resolve for each building that no
    /// height is allowed, and one ramp resolve for each a neighbour holds.
    pub fn reseat_support_heights(
        &mut self,
        candidates: &[usize],
        zone_cell_m: f32,
        graph: &RegionGraph,
        environment: BuildingSiteEnvironment<'_>,
    ) -> Option<Vec<(usize, f32)>> {
        let this = &*self;
        // Whether a building would hang at the height it has, and did before.
        let hangs = |idx: usize, scratch: &mut RampScratch| {
            let site = this.building_sites.get(idx)?;
            let roadbed = environment.road_surface;
            site_hangs(site.ramp_inputs(), &site.ramps, roadbed, scratch)
        };
        let seat = |idx: usize, scratch: &mut RampScratch| {
            let mut found = this.reseated_support_height(idx, zone_cell_m, graph, environment);
            if found.is_none()
                && let Some(hung) = hangs(idx, scratch)
            {
                let cap = HANGING_RAMP_CAP;
                found =
                    this.reseated_support_height_within(idx, zone_cell_m, graph, environment, cap);
                if found.is_none() && !hung {
                    return Seat::Hangs;
                }
            }
            match found {
                Some((height, footprint))
                    if height.to_bits() != this.buildings[idx].support_height_m.to_bits() =>
                {
                    Seat::Moves(height, footprint)
                }
                _ => Seat::Keeps,
            }
        };
        // Main-thread releases reach here outside any pool (CODE-17).
        let seats: Vec<Seat> = crate::thread_pools::install(|| {
            candidates
                .par_iter()
                .map_init(RampScratch::default, |scratch, &idx| seat(idx, scratch))
                .collect()
        });
        let mut moving = Vec::with_capacity(seats.len());
        for (&idx, seat) in candidates.iter().zip(seats) {
            match seat {
                Seat::Moves(height, footprint) => moving.push((idx, height, footprint)),
                Seat::Keeps => {}
                Seat::Hangs => return None,
            }
        }
        let mut held = Vec::new();
        let mut group = Vec::with_capacity(moving.len());
        loop {
            group.clear();
            group.extend(moving.iter().rev().map(|&(idx, ..)| idx));
            let before = moving.len();
            moving.retain(|(idx, height, footprint)| {
                let fits = this.support_height_fits_neighbours(*idx, footprint, *height, &group);
                if !fits {
                    held.push(*idx);
                }
                fits
            });
            if moving.len() == before {
                break;
            }
        }
        // A building a kept neighbour holds may hang as well.
        let mut scratch = RampScratch::default();
        if held.iter().any(|&idx| hangs(idx, &mut scratch) == Some(false)) {
            return None;
        }
        let heights: Vec<(usize, f32)> = moving
            .into_iter()
            .map(|(idx, height, _)| (idx, height))
            .collect();
        Some(self.set_support_heights(&heights, zone_cell_m))
    }

    /// Sets each listed building's support height in place, as an in-place site change: the
    /// site client rebuilt and both sides of the change recorded for the graded terrain, the lot
    /// edges, parking and yards (`publish_pending_building_site_changes`), the support maximum
    /// kept, and one building revision step naming the rows, which redraws their instances and
    /// construction sites. Returns each building's index and old height, in the given order.
    /// O(listed buildings), plus O(B) when one held the highest support.
    pub fn set_support_heights(
        &mut self,
        heights: &[(usize, f32)],
        zone_cell_m: f32,
    ) -> Vec<(usize, f32)> {
        let mut old = Vec::with_capacity(heights.len());
        for &(idx, height) in heights {
            let previous = self.buildings[idx].support_height_m;
            let old_site = self.site_change(idx);
            self.buildings[idx].support_height_m = height;
            self.reindex_support_height(previous, height);
            self.rebuild_building_site_client(idx, zone_cell_m);
            self.record_building_site_change(idx, old_site);
            self.record_building_site_change(idx, self.site_change(idx));
            old.push((idx, previous));
        }
        if !heights.is_empty() {
            self.record_building_changes(heights.iter().map(|&(idx, _)| idx));
        }
        old
    }
}

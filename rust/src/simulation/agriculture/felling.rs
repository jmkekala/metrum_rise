// SPDX-License-Identifier: GPL-3.0-or-later

//! Which 64 m compartments of a forest area are cut bare on a day (`ECON-82` round F3a).
//!
//! A pure function of the world's seed, the day, the area and the day it was opened: nothing is
//! stored, so a load and a second run answer alike. A compartment is cut once in 80 days and
//! stands bare for 15 of them; a cut before the area was opened never happened, so a new area
//! starts whole. The compartments count from the world's corner, as the 512 m render patches do,
//! so each lies in one patch, and a patch's compartments are cut and grow back on every fifth day
//! only: its vegetation is rebuilt on at most one day in five.

pub(crate) mod ground;

use super::{FieldClearanceIndex, PolygonFootprint};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::vegetation::hash;
use godot::prelude::Vector2;
use std::ops::RangeInclusive;

/// The side of a compartment, metres: the piece of a forest area that is cut at once.
pub(crate) const COMPARTMENT_M: f32 = 64.0;
// Days from one cut of a compartment to the next.
const ROTATION_DAYS: u32 = 80;
// Days a compartment stands bare after its cut: whole felling periods, so that a patch's
// compartments also grow back on its own days.
const BARE_DAYS: u32 = 15;
// A patch is felled on one day of so many.
const FELLING_PERIOD_DAYS: u32 = 5;
// Compartments along a render patch's side, and along the side of the block that holds each of
// the rotation's 16 felling periods once.
const PATCH_COMPARTMENTS: i32 = (WorldConfig::TERRAIN_CHUNK_M / COMPARTMENT_M) as i32;
const BLOCK_COMPARTMENTS: i32 = 4;
const BLOCK_TURNS: u32 = (BLOCK_COMPARTMENTS * BLOCK_COMPARTMENTS) as u32;
// How far apart the two vehicles of a standing pair are, and how far beside a compartment's middle
// line the other pairs stand, metres.
const STAND_APART_M: f32 = 15.0;
const STAND_ASIDE_M: f32 = 16.0;
// Keeps the order of the cuts apart from the seed's other uses.
const FELLING_SALT: u32 = 0x4c6f_6773;

const _: () = {
    assert!(BLOCK_TURNS * FELLING_PERIOD_DAYS == ROTATION_DAYS);
    assert!(BARE_DAYS.is_multiple_of(FELLING_PERIOD_DAYS));
    assert!(PATCH_COMPARTMENTS % BLOCK_COMPARTMENTS == 0);
};

/// A compartment's column and row, counted from the world's least corner.
pub(crate) type Compartment = [i32; 2];

/// The cuts of one world on one day.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FellingCalendar {
    // Half the world's sides, metres.
    half: [f64; 2],
    seed: u32,
    day: u32,
}

impl FellingCalendar {
    /// The calendar on `day` of a world of `size` metres whose forest grows from `seed`.
    pub(crate) fn new(size: (f32, f32), seed: u32, day: u32) -> Self {
        Self {
            half: [f64::from(size.0) * 0.5, f64::from(size.1) * 0.5],
            seed,
            day,
        }
    }

    /// The compartment that holds a world position.
    pub(crate) fn compartment_at(&self, at: Vector2) -> Compartment {
        // In f64 the sum is exact, so a tree beside a patch's border counts to its own patch.
        let along = |v: f32, half: f64| ((f64::from(v) + half) / f64::from(COMPARTMENT_M)).floor();
        [along(at.x, self.half[0]) as i32, along(at.y, self.half[1]) as i32]
    }

    /// A compartment's centre, world metres.
    pub(crate) fn centre(&self, compartment: Compartment) -> Vector2 {
        let along = |i: i32, half: f64| {
            ((f64::from(i) + 0.5) * f64::from(COMPARTMENT_M) - half) as f32
        };
        Vector2::new(along(compartment[0], self.half[0]), along(compartment[1], self.half[1]))
    }

    /// The render patch that holds a compartment.
    pub(crate) fn patch_of(compartment: Compartment) -> [i32; 2] {
        compartment.map(|i| i.div_euclid(PATCH_COMPARTMENTS))
    }

    /// The day of the calendar.
    pub(crate) fn day(&self) -> u32 {
        self.day
    }

    /// How many days ago the compartment at a world position was cut, if it stands bare
    /// ([`Self::cut_at`]).
    pub(crate) fn felled_days_ago(
        &self,
        areas: &FieldClearanceIndex,
        opened: impl Fn(usize) -> Option<u32>,
        at: Vector2,
    ) -> Option<u32> {
        self.cut_at(areas, opened, at).map(|(_, ago)| ago)
    }

    /// The building whose forest area the bare compartment at a world position belongs to and how
    /// many days ago it was cut; `None` where it stands. The one question the vegetation and the
    /// ground's picture ask. `areas` holds the forest areas
    /// and `opened` gives the day one was opened. One chunk lookup where no area is near, then a
    /// hash, and the polygons of that chunk only for a compartment inside its bare days; no
    /// allocation.
    pub(crate) fn cut_at(
        &self,
        areas: &FieldClearanceIndex,
        opened: impl Fn(usize) -> Option<u32>,
        at: Vector2,
    ) -> Option<(usize, u32)> {
        if areas.is_empty() {
            return None;
        }
        let compartment = self.compartment_at(at);
        let centre = self.centre(compartment);
        let near = areas.near_point(centre);
        if near.is_empty() {
            return None;
        }
        let ago = self.days_since_turn(compartment);
        if ago >= BARE_DAYS {
            return None;
        }
        let owner = *(near.iter()).find(|&&id| areas.area_holds(id, centre))?;
        (self.day >= opened(owner)? + ago).then_some((owner, ago))
    }

    /// The compartments of an area opened on day `opened` that stand bare. `O(compartments in
    /// its bounds)` hashes, and a polygon test for each inside its bare days.
    pub(crate) fn felled_in<'a>(
        &'a self,
        area: &'a PolygonFootprint<'_>,
        opened: u32,
    ) -> impl Iterator<Item = Compartment> + 'a {
        let [columns, rows] = self.bounds_of(area);
        rows.flat_map(move |z| columns.clone().map(move |x| [x, z]))
            .filter(move |&compartment| {
                let ago = self.days_since_turn(compartment);
                ago < BARE_DAYS
                    && self.day >= opened + ago
                    && area.contains_point(self.centre(compartment))
            })
    }

    /// The bare compartments of [`Self::felled_in`], the newest cut first; of one day's, the lower
    /// row, then column. O(its walk + B log B) for B bare ones; one list.
    pub(crate) fn newest_felled(
        &self,
        area: &PolygonFootprint<'_>,
        opened: u32,
    ) -> Vec<Compartment> {
        let mut bare: Vec<_> = self.felled_in(area, opened).collect();
        bare.sort_by_cached_key(|&[x, z]| (self.days_since_turn([x, z]), z, x));
        bare
    }

    /// Where two vehicles may stand in a compartment, in the order to try them, each pair with the
    /// direction it faces: one 15 m behind the other about the compartment's centre along x, then
    /// along z, then the same two lines moved 16 m to either side. Six pairs.
    pub(crate) fn standing_pairs(
        &self,
        compartment: Compartment,
    ) -> impl Iterator<Item = ([Vector2; 2], Vector2)> {
        let centre = self.centre(compartment);
        [0.0, STAND_ASIDE_M, -STAND_ASIDE_M].into_iter().flat_map(move |aside| {
            [Vector2::new(1.0, 0.0), Vector2::new(0.0, 1.0)].map(|ahead| {
                let middle = centre + Vector2::new(ahead.y, ahead.x) * aside;
                let half = ahead * (STAND_APART_M * 0.5);
                ([middle + half, middle - half], ahead)
            })
        })
    }

    /// Whether a compartment is one of the odd half, by its hash. O(1).
    pub(crate) fn is_odd(&self, [x, z]: Compartment) -> bool {
        hash(x, z, self.seed ^ FELLING_SALT) & 1 == 1
    }

    /// The compartments of an area opened on day `opened` that were cut or grew back today, each
    /// once. Only the render patches whose felling day it is are walked, one in five:
    /// `O(compartments in the bounds / 5)` hashes, no allocation.
    pub(crate) fn changed_in<'a>(
        &'a self,
        area: &'a PolygonFootprint<'_>,
        opened: u32,
    ) -> impl Iterator<Item = Compartment> + 'a {
        let [columns, rows] = self.bounds_of(area);
        let patches = |range: &RangeInclusive<i32>| {
            range.start().div_euclid(PATCH_COMPARTMENTS)..=range.end().div_euclid(PATCH_COMPARTMENTS)
        };
        // The part of a patch's compartments along one axis that lies in the bounds.
        let within = |range: &RangeInclusive<i32>, patch: i32| {
            let first = patch * PATCH_COMPARTMENTS;
            first.max(*range.start())..=(first + PATCH_COMPARTMENTS - 1).min(*range.end())
        };
        let patch_columns = patches(&columns);
        patches(&rows)
            .flat_map(move |z| patch_columns.clone().map(move |x| [x, z]))
            .filter(|&patch| self.day % FELLING_PERIOD_DAYS == felling_day(patch))
            .flat_map(move |patch| {
                let columns = within(&columns, patch[0]);
                within(&rows, patch[1]).flat_map(move |z| columns.clone().map(move |x| [x, z]))
            })
            .filter(move |&compartment| self.changed_today(compartment, area, opened))
    }

    // Whether a compartment was cut today, or grew back today after a cut that did happen.
    fn changed_today(&self, at: Compartment, area: &PolygonFootprint<'_>, opened: u32) -> bool {
        let ago = self.days_since_turn(at);
        (ago == 0 || ago == BARE_DAYS)
            && self.day >= opened + ago
            && area.contains_point(self.centre(at))
    }

    /// The columns and rows of the compartments an area's bounds touch. O(1).
    pub(crate) fn bounds_of(&self, area: &PolygonFootprint<'_>) -> [RangeInclusive<i32>; 2] {
        let (first, last) = (self.compartment_at(area.min), self.compartment_at(area.max));
        [first[0]..=last[0], first[1]..=last[1]]
    }

    // Days since the calendar last had a compartment's turn, whether or not an area was there.
    fn days_since_turn(&self, compartment: Compartment) -> u32 {
        (self.day % ROTATION_DAYS + ROTATION_DAYS - self.turn(compartment)) % ROTATION_DAYS
    }

    // The day of the rotation a compartment is cut on: its patch's felling day in one of the 16
    // periods. The compartments of a 4 x 4 block draw the periods in an order hashed from the
    // seed, one each, so three of a whole block are bare on every day.
    fn turn(&self, compartment: Compartment) -> u32 {
        #[cfg(test)]
        counts::HASHES.with(|count| count.set(count.get() + 1));
        let [x, z] = compartment;
        let block = [x, z].map(|i| i.div_euclid(BLOCK_COMPARTMENTS));
        let order = hash(block[0], block[1], self.seed.wrapping_mul(0x9e37_79b9) ^ FELLING_SALT);
        let within = |i: i32| i.rem_euclid(BLOCK_COMPARTMENTS);
        let mut period = (within(x) + within(z) * BLOCK_COMPARTMENTS) as u32;
        // Three rounds of an odd multiply, an add and a shift, each a permutation of 0..16.
        for round in 0..3 {
            let key = order >> (8 * round);
            period = period.wrapping_mul(key | 1).wrapping_add(key >> 4) % BLOCK_TURNS;
            period ^= period >> 2;
        }
        period * FELLING_PERIOD_DAYS + felling_day(Self::patch_of(compartment))
    }
}

// The day of the felling period on which a patch is cut and grows back. Of the patches beside
// each other no two share a day, and any 5 x 5 of them hold every day five times, so an area's
// rebuilds are spread over the days.
fn felling_day([x, z]: [i32; 2]) -> u32 {
    (x + 2 * z).rem_euclid(FELLING_PERIOD_DAYS as i32) as u32
}

/// What the tests count of the vegetation's felling question, by thread.
#[cfg(test)]
pub(crate) mod counts {
    use std::cell::Cell;

    thread_local! {
        /// Turns hashed.
        pub(crate) static HASHES: Cell<u64> = const { Cell::new(0) };
        /// Chunk lookups of a point ([`super::FieldClearanceIndex::near_point`]).
        pub(crate) static LOOKUPS: Cell<u64> = const { Cell::new(0) };
    }
}

#[cfg(test)]
mod tests;

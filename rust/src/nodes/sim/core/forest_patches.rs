// SPDX-License-Identifier: GPL-3.0-or-later

//! The vegetation patches that follow the drawn work areas: the plants a field or an extraction
//! area hides, and the cut compartments of a forest area (`ECON-82` round F3a), whose calendar
//! ([`FellingCalendar`]) stores nothing.
//!
//! A patch is rebuilt when its vegetation revision moves. At each day's close the patches in
//! which a compartment was cut or grew back advance once; an area that is drawn, edited, removed
//! or restored advances the patches whose compartments changed by it, and no other.

use super::SimCore;
use crate::nodes::sim::editing::polygon_world_bounds;
use crate::simulation::agriculture::felling::{Compartment, FellingCalendar};
use crate::simulation::agriculture::is_forest;
use crate::simulation::vegetation::edits::pack_patch_key;
use godot::prelude::Vector2;

/// The plants one work area keeps off the land, read before and after an edit of it.
pub(crate) enum WorkAreaPlants {
    /// All of a field's or an extraction area's, by its world bounds.
    Worked((Vector2, Vector2)),
    /// Those of a forest area's bare compartments.
    Felled(Vec<Compartment>),
}

impl SimCore {
    /// The cuts of today in this world. O(1).
    pub(crate) fn felling_calendar(&self) -> FellingCalendar {
        self.felling_calendar_on(self.time.day_index)
    }

    fn felling_calendar_on(&self, day: u32) -> FellingCalendar {
        FellingCalendar::new(self.heightmap.world_size(), self.vegetation.config.seed, day)
    }

    /// The day building `owner`'s forest area was opened; `None` for one without. O(log areas).
    pub(crate) fn forest_opened_day(&self, owner: usize) -> Option<u32> {
        let site = self.agriculture.site_for_building(owner)?;
        is_forest(&site.resource_id).then_some(site.opened_day)
    }

    /// How many days ago the forest at a world point was cut, where it stands bare
    /// ([`FellingCalendar::felled_days_ago`]).
    pub(crate) fn felled_days_ago(&self, at: Vector2) -> Option<u32> {
        self.felling_calendar().felled_days_ago(
            &self.allocator.forest_clearance,
            |owner| self.forest_opened_day(owner),
            at,
        )
    }

    /// Advances the vegetation revision of every patch in which a compartment is cut or grows
    /// back on `day`, once each. O(areas + the forest areas' compartments / 5), on this thread:
    /// one hash a compartment once a game day, a millisecond or so if the whole of an 18 km map
    /// were forest areas. One small key list a day with a forest area, nothing else allocated.
    pub(super) fn close_forest_day(&mut self, day: u32) {
        if self.allocator.forest_clearance.is_empty() {
            return;
        }
        let calendar = self.felling_calendar_on(day);
        let mut keys: Vec<i64> = Vec::new();
        for site in self.agriculture.sites() {
            // Only a forest area's owner holds a polygon in this index.
            if let Some(area) = self.allocator.forest_clearance.footprint_of(site.building_idx) {
                keys.extend(
                    (calendar.patches_changed_today(area, site.opened_day))
                        .map(|[x, z]| pack_patch_key(x, z)),
                );
            }
        }
        self.bump_vegetation_patches(keys);
    }

    // Two areas may share a patch: each key advances once.
    fn bump_vegetation_patches(&mut self, mut keys: Vec<i64>) {
        keys.sort_unstable();
        keys.dedup();
        for key in keys {
            self.vegetation_edits.bump_patch(key);
        }
    }

    /// The plants the work area of building `building_idx` keeps off the land now, for
    /// [`Self::restale_work_area`]. `O(log S + V)` for `S` sites and `V` vertices, plus a forest
    /// area's compartments.
    pub(crate) fn work_area_plants(&self, building_idx: usize) -> Option<WorkAreaPlants> {
        if let Some(opened) = self.forest_opened_day(building_idx) {
            let area = self.allocator.forest_clearance.footprint_of(building_idx)?;
            let calendar = self.felling_calendar();
            return Some(WorkAreaPlants::Felled(calendar.felled_in(area, opened).collect()));
        }
        let field = self.agriculture.site_for_building(building_idx);
        let polygon = field.map(|site| &site.polygon_world).or_else(|| {
            let area = self.resource_extraction.site_for_building(building_idx);
            area.map(|site| &site.polygon_world)
        })?;
        polygon_world_bounds(polygon).map(WorkAreaPlants::Worked)
    }

    /// Restales the patches whose plants an edit of a work area changed, from what the area kept
    /// off the land `before` it and `after` it: all of a worked area's patches, and of a forest
    /// area's those with a compartment bare on one side only.
    pub(crate) fn restale_work_area(
        &mut self,
        before: Option<WorkAreaPlants>,
        after: Option<WorkAreaPlants>,
    ) {
        let mut felled = Vec::new();
        for plants in [before, after].into_iter().flatten() {
            match plants {
                WorkAreaPlants::Worked(bounds) => self.invalidate_vegetation_over(bounds),
                WorkAreaPlants::Felled(compartments) => felled.extend(compartments),
            }
        }
        // Each side names a compartment once, so one named twice did not change.
        felled.sort_unstable();
        let changed = (felled.chunk_by(|a, b| a == b))
            .filter(|named| named.len() == 1)
            .map(|named| FellingCalendar::patch_of(named[0]));
        let keys = changed.map(|[x, z]| pack_patch_key(x, z)).collect();
        self.bump_vegetation_patches(keys);
    }
}

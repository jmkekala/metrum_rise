// SPDX-License-Identifier: GPL-3.0-or-later

//! The vegetation patches that follow the drawn work areas: the plants a field or an extraction
//! area hides, and the cut compartments of a forest area (`ECON-82` round F3a), whose calendar
//! ([`FellingCalendar`]) stores nothing; and the ground those compartments show ([`FelledGround`],
//! round F3b), a texture derived from the same calendar.
//!
//! A patch is rebuilt when its vegetation revision moves. At each day's close the patches in
//! which a compartment was cut or grew back advance once; an area that is drawn, edited, removed
//! or restored advances the patches whose compartments changed by it, and no other. The ground's
//! texels of the same compartments are written with them.

use super::SimCore;
use crate::nodes::sim::editing::polygon_world_bounds;
use crate::nodes::simulation_node::vegetation_api::VegetationWorld;
use crate::simulation::agriculture::felling::ground::{
    COMPARTMENT_TEXELS, CompartmentBounds, CompartmentTexels, FELLED_DAY_CYCLE, FelledGround,
};
use crate::simulation::agriculture::felling::{Compartment, FellingCalendar};
use crate::simulation::agriculture::forest::{FOREST_CELL_M, forest_stands_at};
use crate::simulation::agriculture::{PolygonFootprint, is_forest};
use crate::simulation::vegetation::edits::pack_patch_key;
use godot::prelude::Vector2;
use std::sync::Arc;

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
    /// back on `day`, once each, and writes those compartments' ground. O(areas + the forest areas' compartments / 5), on this thread:
    /// one hash a compartment once a game day, a millisecond or so if the whole of an 18 km map
    /// were forest areas. Two small lists a day with a forest area; the ground's texels are copied
    /// once on a day that changes one while a frame still reads them.
    pub(super) fn close_forest_day(&mut self, day: u32) {
        if self.allocator.forest_clearance.is_empty() {
            return;
        }
        let calendar = self.felling_calendar_on(day);
        let changed: Vec<_> = (self.forest_areas())
            .flat_map(|(area, opened)| calendar.changed_in(area, opened))
            .collect();
        self.restale_compartments(&changed);
        self.write_felled_ground(&calendar, changed);
    }

    // Every forest area with the day it was opened.
    fn forest_areas(&self) -> impl Iterator<Item = (&PolygonFootprint<'static>, u32)> {
        // Only a forest area's owner holds a polygon in this index.
        self.agriculture.sites().iter().filter_map(|site| {
            let area = self.allocator.forest_clearance.footprint_of(site.building_idx)?;
            Some((area, site.opened_day))
        })
    }

    // The plants of compartments that were cut or grew back. Two of them may share a patch: each
    // patch advances once.
    fn restale_compartments(&mut self, changed: &[Compartment]) {
        let patch = |&at: &Compartment| FellingCalendar::patch_of(at);
        let mut keys: Vec<i64> =
            (changed.iter().map(patch)).map(|[x, z]| pack_patch_key(x, z)).collect();
        keys.sort_unstable();
        keys.dedup();
        for key in keys {
            self.vegetation_edits.bump_patch(key);
        }
    }

    /// Makes the bare compartments' ground anew, after a load or for another world.
    /// `O(compartments in the areas' bounds)` hashes and texels.
    pub(crate) fn rebuild_felled_ground(&mut self) {
        let calendar = self.felling_calendar();
        let revision = self.felled_ground.revision() + 1;
        self.felled_ground = Arc::new(FelledGround::over(&calendar, None, revision));
        self.write_felled_ground(&calendar, Vec::new());
    }

    // Writes the ground of the `changed` compartments alone, or of every bare one if the areas'
    // bounds moved. O(texels written), and O(areas) for the bounds.
    fn write_felled_ground(&mut self, calendar: &FellingCalendar, mut changed: Vec<Compartment>) {
        let bounds = (self.forest_areas().map(|(area, _)| calendar.bounds_of(area))).reduce(
            |held, area| -> CompartmentBounds {
                std::array::from_fn(|axis| {
                    let (a, b) = (&held[axis], &area[axis]);
                    *a.start().min(b.start())..=*a.end().max(b.end())
                })
            },
        );
        if *self.felled_ground.bounds() != bounds {
            changed = (self.forest_areas())
                .flat_map(|(area, opened)| calendar.felled_in(area, opened))
                .collect();
            let revision = self.felled_ground.revision() + 1;
            self.felled_ground = Arc::new(FelledGround::over(calendar, bounds, revision));
        }
        if changed.is_empty() {
            return;
        }
        let filled: Vec<_> =
            changed.into_iter().map(|at| (at, self.compartment_texels(calendar, at))).collect();
        Arc::make_mut(&mut self.felled_ground).write(&filled);
    }

    // What the ground of one compartment shows: nothing where it stands; where it is bare, the
    // cells the forest stood on. Not a garden, a yard or other painted land on its way beside the
    // area, whose plants are its own.
    fn compartment_texels(&self, calendar: &FellingCalendar, at: Compartment) -> CompartmentTexels {
        let mut texels = [[0; 2]; _];
        let centre = calendar.centre(at);
        let areas = &self.allocator.forest_clearance;
        let Some((owner, ago)) =
            calendar.cut_at(areas, |owner| self.forest_opened_day(owner), centre)
        else {
            return texels;
        };
        let along_z = areas.footprint_of(owner).is_some_and(PolygonFootprint::longest_along_z);
        let day = (calendar.day() - ago) % FELLED_DAY_CYCLE;
        let word = (day + if along_z { FELLED_DAY_CYCLE } else { 0 }) as u8;
        let first = centre - Vector2::splat((COMPARTMENT_TEXELS as f32 - 1.0) * 0.5 * FOREST_CELL_M);
        for (index, texel) in texels.iter_mut().enumerate() {
            let cell = [index % COMPARTMENT_TEXELS, index / COMPARTMENT_TEXELS].map(|i| i as f32);
            let cell = first + Vector2::new(cell[0], cell[1]) * FOREST_CELL_M;
            if forest_stands_at(&self.vegetation, &self.watermap, cell)
                && !self.painted(cell.x, cell.y)
                && !self.on_placed_lot(cell)
            {
                *texel = [u8::MAX, word];
            }
        }
        texels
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
        let mut forest = false;
        for plants in [before, after].into_iter().flatten() {
            match plants {
                WorkAreaPlants::Worked(bounds) => self.invalidate_vegetation_over(bounds),
                WorkAreaPlants::Felled(compartments) => {
                    forest = true;
                    felled.extend(compartments);
                }
            }
        }
        if !forest {
            return;
        }
        // Each side names a compartment once, so one named twice did not change.
        felled.sort_unstable();
        let changed: Vec<_> = (felled.chunk_by(|a, b| a == b))
            .filter(|named| named.len() == 1)
            .map(|named| named[0])
            .collect();
        self.restale_compartments(&changed);
        // The ground of those bare on both sides too: the edit may have turned the strip roads.
        felled.dedup();
        self.write_felled_ground(&self.felling_calendar(), felled);
    }
}

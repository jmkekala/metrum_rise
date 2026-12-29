// SPDX-License-Identifier: GPL-3.0-or-later

//! Keeps street lights and road signs out of the yards' entrances (`ROAD-60`).
//!
//! A pole's place comes from the road alone (`road_signs.rs`, `street_lights.rs`): a road chunk is
//! not emitted again when a building appears. So the renderer asks here, against the published
//! surface, which of a chunk's poles stand where a yard's paving comes out to the street, and
//! draws those a little further along the kerb.

use super::frame_queries::SurfaceView;
use crate::simulation::terrain::graded::{GradedSurface, GroundClass, QueryScratch};
use godot::prelude::{Vector2, Vector3};

// How far behind the pole the yard is looked for, past the sidewalk, and in what steps.
const BEHIND_M: f32 = 6.0;
const STEP_M: f32 = 0.5;
// Paving that begins this many steps behind the road's edge, past a strip of soil, still counts.
const SOIL_STEPS: usize = 3;
// Its steps along the kerb, and how near another pole it may stand.
const SLIDE_STEP_M: f32 = 1.0;
const POLE_GAP_M: f32 = 1.5;
// The kerb is found as a drop of so much, within so far of the pole.
const KERB_M: f32 = 0.05;
const KERB_REACH_M: f32 = 2.5;
const KERB_STEP_M: f32 = 0.1;

// Whether a yard's paving begins right behind the road's edge, the way `out` from `from`; `None`
// where the road does not end, as in the mouth of a side street. From the last gather.
fn entrance(
    surface: &GradedSurface<'_>,
    from: Vector2,
    out: Vector2,
    scratch: &mut QueryScratch,
) -> Option<bool> {
    let mut ground = (0..=(BEHIND_M / STEP_M) as i32).map(|k| {
        let p = from + out * (k as f32 * STEP_M);
        let (x, z) = (f64::from(p.x), f64::from(p.y));
        (surface.mask_near(x, z, scratch) != GroundClass::Road)
            .then(|| surface.paved_near(x, z, scratch))
    });
    let first = ground.find_map(|ground| ground)?;
    Some(first || ground.take(SOIL_STEPS).any(|ground| ground == Some(true)))
}

impl SurfaceView {
    /// The places of `standing` (pole base, yaw and how far it may move), each moved along its
    /// kerb to the nearest place out of a yard's entrance and clear of `poles` and each other. One that stands clear,
    /// or has no such place so near, stays. `O(standing)` surface queries, each pole's
    /// after a gather round it (up to about 800 for one in an entrance), and `O(standing * poles)`
    /// distances over one chunk's.
    pub(crate) fn clear_poles(&self, standing: &[(Vector3, f32, f32)], poles: &[Vector2]) -> Vec<Vector3> {
        let mut places: Vec<Vector3> = standing.iter().map(|pole| pole.0).collect();
        for (i, &(at, yaw, slide_m)) in standing.iter().enumerate() {
            // A sign faces along the road, and a street light's yaw is counted from the same way.
            let along = Vector2::new(yaw.sin(), yaw.cos());
            let here = Vector2::new(at.x, at.z);
            let sides = [1.0, -1.0].map(|side| Vector2::new(along.y, -along.x) * side);
            let (x, z) = (f64::from(at.x), f64::from(at.z));
            let clear = self.with_graded_surface(|surface, scratch| {
                surface.gather_near(x, z, f64::from(BEHIND_M), scratch);
                (sides.iter()).all(|&out| entrance(surface, here, out, scratch) != Some(true))
            });
            if clear {
                continue;
            }
            let Some((out, kerb)) = sides
                .into_iter()
                .filter_map(|out| Some((out, self.kerb_beside(here, -out)?)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
            else {
                continue;
            };
            let moved = self.with_graded_surface(|surface, scratch| {
                surface.gather_near(x, z, f64::from(slide_m + BEHIND_M), scratch);
                if entrance(surface, here, out, scratch) != Some(true) {
                    return Vec::new();
                }
                // Each way, the places whose neighbours a step to both sides are clear too.
                let mut slides: Vec<f32> = Vec::new();
                for way in [1.0, -1.0] {
                    let mut run = 0;
                    for k in 1..=(slide_m / SLIDE_STEP_M) as i32 {
                        let slide = way * k as f32 * SLIDE_STEP_M;
                        let Some(taken) = entrance(surface, here + along * slide, out, scratch) else {
                            break;
                        };
                        run = if taken { 0 } else { run + 1 };
                        if run >= 3 {
                            slides.push(slide - way * SLIDE_STEP_M);
                        }
                    }
                }
                slides.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
                (slides.into_iter())
                    .map(|slide| here + along * slide)
                    .collect()
            });
            let new = moved.into_iter().find_map(|place| {
                // Round a bend the kerb is nearer or farther than where the pole stood.
                let place = place + out * (kerb - self.kerb_beside(place, -out)?);
                let taken = (poles.iter().copied())
                    .chain((places.iter().enumerate()).filter(|(k, _)| *k != i).map(
                        |(_, other)| Vector2::new(other.x, other.z),
                    ))
                    .any(|pole| pole.distance_to(place) < POLE_GAP_M);
                let height = self.surface_height_at(place);
                (!taken && height.is_finite()).then(|| Vector3::new(place.x, height, place.y))
            });
            places[i] = new.unwrap_or(at);
        }
        places
    }

    // How far from `at` the way `toward` it the carriageway begins: at a kerb's drop on a street
    // with a sidewalk, at the road's edge on one without.
    fn kerb_beside(&self, at: Vector2, toward: Vector2) -> Option<f32> {
        let on_road = |p: Vector2| {
            self.with_graded_surface(|surface, scratch| {
                surface.mask_at(f64::from(p.x), f64::from(p.y), scratch) == GroundClass::Road
            })
        };
        let from_verge = !on_road(at);
        let mut before = self.surface_height_at(at);
        (1..=(KERB_REACH_M / KERB_STEP_M) as i32)
            .map(|k| k as f32 * KERB_STEP_M)
            .find(|&far| {
                let p = at + toward * far;
                let height = self.surface_height_at(p);
                let dropped = before - height > KERB_M;
                before = height;
                if from_verge { on_road(p) } else { dropped }
            })
    }
}

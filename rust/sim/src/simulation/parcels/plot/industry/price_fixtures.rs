// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `price` that other test modules use too.

#[cfg(test)]
use crate::assets::asset::PlotNeed;
#[cfg(test)]
use crate::simulation::parcels::plot::industry::{IndustryInputs, IndustryLayout};

#[cfg(test)]
/// A factory of the pack as the record reads it.
pub(super) struct PackFactory {
    pub(super) id: String,
    pub(super) inputs: IndustryInputs,
    pub(super) authored: PlotNeed,
    // the authored pad's extent along and across the frontage, metres
    pub(super) authored_pad: [f32; 2],
}

#[cfg(test)]
/// The generated pad's extent `[along, back]`, millimetres: the hull of the building box and
/// every surface on the pad (not the setback ramps), as 18.3's rule makes the pad (the entrance
/// landing lies within the front path). Test support.
pub(super) fn generated_pad(layout: &IndustryLayout) -> [i64; 2] {
    let mut rects = Vec::new();
    layout.surfaces(&mut rects);
    let mut hull = layout.building();
    for s in rects.iter().filter(|s| !s.setback) {
        hull = [
            hull[0].min(s.rect[0]),
            hull[1].min(s.rect[1]),
            hull[2].max(s.rect[2]),
            hull[3].max(s.rect[3]),
        ];
    }
    [hull[2] - hull[0], hull[3] - hull[1]]
}

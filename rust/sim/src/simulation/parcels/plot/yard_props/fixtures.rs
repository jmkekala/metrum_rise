// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `yard_props::tests` that other test modules use too.

use crate::assets::YardKind;
use crate::simulation::parcels::place::Plot;
use crate::simulation::parcels::plot::{HousePlot, plot_on};
use crate::simulation::parcels::plot::fixtures::house;
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::parcels::types::{BlockInput, Point};

/// The four yard props of the models (their facts' footprints' boxes, two colours each): the
/// grill shelter and the playhouse with a front, the swing and the trampoline without.
pub(crate) const KINDS: [YardKind; 4] = [
    YardKind {
        box_mm: [-1_345, -1_145, 1_345, 945],
        front: true,
        variants: 2,
    },
    YardKind {
        box_mm: [-900, -1_350, 900, 1_500],
        front: true,
        variants: 2,
    },
    YardKind {
        box_mm: [-1_300, -850, 1_300, 850],
        front: false,
        variants: 2,
    },
    YardKind {
        box_mm: [-1_741, -1_741, 1_741, 1_741],
        front: false,
        variants: 2,
    },
];

pub(super) const ORIGIN: Point = [1_000_000, 2_000_000];

// The house `name` on the plain parcel `w` by `d` (street edge first), in `form`, with the
// block's key `key`: its plots, the world polygon and the saved rectangle.
pub(crate) fn land(
    name: &str,
    w: i64,
    d: i64,
    key: u64,
) -> Option<(HousePlot, Vec<Point>, super::super::super::place::SavedSite)> {
    let polygon = vec![[0, 0], [w, 0], [w, d], [0, d]];
    let front = vec![true, false, false, false];
    let plot = Plot {
        origin: ORIGIN,
        polygon: &polygon,
        front: &front,
    };
    let inputs = house(name);
    let on = plot_on(
        &plot,
        &BlockInput::default(),
        key,
        3,
        &inputs,
        &mut RectScratch::default(),
    )
    .ok()?;
    let world = polygon
        .iter()
        .map(|p| [p[0] + ORIGIN[0], p[1] + ORIGIN[1]])
        .collect();
    Some((HousePlot::of_inputs(inputs), world, on.placed.saved))
}

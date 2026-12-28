// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `drag::tests` that other test modules use too.

use crate::nodes::sim::city_tests::parcel_book::fixtures::check;
use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::paint::drag::{Committed, DragControl, ZoningDrag};
use crate::nodes::sim::render::paint_mask::rest::RestCut;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::types::Point;

pub(super) fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

// A gesture driven as the bridge drives it: the press at the first point, a move to each point
// after it, the preview of the last move cut from the press's copies, then the release at the
// last point.
pub(super) struct Dragged {
    pub(super) preview: RestCut,
    pub(super) lines: Vec<(LineValue, Vec<Point>)>,
    pub(super) length: i64,
    pub(super) committed: Committed,
}

pub(super) fn gesture(
    core: &mut SimCore,
    control: DragControl,
    value: LineValue,
    points: &[(f64, f64)],
) -> Dragged {
    let mut drag = ZoningDrag::default();
    let press = ZoningDrag::press(core, control, value, mm(points[0].0, points[0].1))
        .expect("the press takes a run or a block");
    drag.begin(press);
    for &(x, z) in &points[1..] {
        drag.move_to(mm(x, z));
    }
    let preview = drag.plan().expect("a plan").cut(drag.lines());
    let lines = drag.lines().to_vec();
    let length = drag.length();
    let last = points[points.len() - 1];
    let committed = drag.commit(core, mm(last.0, last.1));
    Dragged {
        preview,
        lines,
        length,
        committed,
    }
}

// F3-1: the previewed entries of the touched blocks are the cache's after the release, polygons,
// land uses, keys and zoning; the cache equals cuts from nothing.
pub(super) fn assert_preview_is_commit(core: &mut SimCore, dragged: &Dragged, name: &str) {
    core.adopt_book_and_seal_take();
    assert!(
        !dragged.preview.entries.is_empty(),
        "{name}: blocks touched"
    );
    for (key, entry) in &dragged.preview.entries {
        assert_eq!(
            entry.as_ref(),
            core.parcels.free_block(*key),
            "{name}: block {key:#x} previewed as committed"
        );
    }
    check(core, name);
}

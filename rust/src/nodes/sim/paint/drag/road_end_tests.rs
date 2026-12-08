// SPDX-License-Identifier: GPL-3.0-or-later

//! A drag round a road end on large land (`PARCEL-09` round F6, `docs/parcels.md` 20.6; round
//! F4's rough edge 5) on the starter town: its east cross street ends at z = 250 without a cap
//! of any block, and the run goes on from the street's west side round the road end to its east
//! side.

use super::super::hover::Hover;
use super::*;
use crate::nodes::sim::core::GrowthScenario;
use crate::nodes::sim::undo::UndoOutcome;
use crate::simulation::parcels::land_use::LandUse;

fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);
// the starter town's east cross street runs along x = 200 from z = -250 to 250
const END_Z_MM: i64 = 250_000;

/// F6-4 (b): a drag from the east street's west side at z = 200 to its east side at z = 200
/// goes round the north road end: one run of two sides in two blocks, the hover's run the
/// press's at every point of the drag, one line written as one undo step, both sides zoned with
/// shop parcels, and no parcel past the road end.
#[test]
fn a_drag_goes_round_a_road_end_on_large_land() {
    let (mut core, _) = GrowthScenario::painted_town().into_core();
    core.adopt_pending_cell_lots();
    let points = [
        (190.0, 200.0),
        (190.0, 245.0),
        (200.0, 262.0),
        (210.0, 245.0),
        (210.0, 200.0),
    ];
    for &(x, z) in &points {
        let at = mm(x, z);
        let hover = Hover::at(&core.parcels, DragControl::Street, SHOPS, at);
        let press = ZoningDrag::press_on(&core.parcels, DragControl::Street, SHOPS, at);
        assert_eq!(
            hover.run,
            press.and_then(|p| p.run),
            "the hover is the press at {at:?}"
        );
    }
    let mut drag = ZoningDrag::default();
    let press =
        ZoningDrag::press(&mut core, DragControl::Street, SHOPS, mm(190.0, 200.0)).expect("a run");
    let run = press.run.clone().expect("a Street press");
    let blocks: Vec<u64> = run.pieces.iter().map(|p| p.block).collect();
    eprintln!(
        "F6_ROAD_END run {} m, pieces {:?}",
        run.length / 1000,
        run.pieces
    );
    assert!(
        run.pieces.len() >= 2,
        "the run goes on round the road end: {:?}",
        run.pieces
    );
    drag.begin(press);
    for &(x, z) in &points[1..] {
        drag.move_to(mm(x, z));
    }
    assert_eq!(drag.lines().len(), 1, "one stretch");
    let line = drag.lines()[0].1.clone();
    let length = drag.length();
    eprintln!("F6_ROAD_END stretch {length} mm, line {line:?}");
    assert!((95_000..=125_000).contains(&length), "{length}");
    let before: Vec<_> = core.parcels.lines().iter().cloned().collect();
    let committed = drag.commit(&mut core, mm(210.0, 200.0));
    assert_eq!(committed.written, 1, "{committed:?}");
    core.adopt_pending_cell_lots();
    // both sides zoned with shop parcels; nothing past the road end
    let o = |key: u64| core.parcels.store().block(key).expect("stored").origin;
    let mut sides_with_shops = 0;
    let mut blocks_seen = blocks.clone();
    blocks_seen.sort_unstable();
    blocks_seen.dedup();
    for &key in &blocks_seen {
        let entry = core.parcels.free_block(key).expect("zoned");
        let origin = o(key);
        let mut shops = 0;
        for (parcel, land_use) in entry.free_parcels().iter().zip(&entry.cut.land_use) {
            if *land_use != Some(LandUse::CommercialLow) {
                continue;
            }
            shops += 1;
            for q in &parcel.polygon {
                assert!(
                    q[1] + origin[1] <= END_Z_MM + 5,
                    "a shop parcel past the end: {q:?}"
                );
            }
        }
        sides_with_shops += usize::from(shops > 0);
    }
    assert_eq!(sides_with_shops, 2, "both sides zoned with shops");
    for p in &line {
        assert!(p[1] <= END_Z_MM + 5, "the line stays on the curb: {p:?}");
    }
    // one undo step
    assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
    core.adopt_pending_cell_lots();
    assert_eq!(
        core.parcels.lines().iter().cloned().collect::<Vec<_>>(),
        before,
        "one undo step takes the stretch out"
    );
}

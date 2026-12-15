// SPDX-License-Identifier: GPL-3.0-or-later

//! A drag round a road end on large land (`PARCEL-09` round F6, `docs/parcels.md` 20.6; round
//! F4's rough edge 5) on the starter town: its east cross street ends at z = `END_Z` without a
//! cap of any block, and the run goes on from the street's west side round the road end to its east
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
// the starter town's east cross street runs along x = 200 from z = -`END_Z` to `END_Z`; the
// drag's points are placed from the end (250 m until round p12-F1 of `PARCEL-12`)
const END_Z: f64 = GrowthScenario::STREET_END_M as f64;
const END_Z_MM: i64 = (END_Z * 1000.0) as i64;

/// F6-4 (b): a drag from the east street's west side 50 m short of its end to its east side
/// there goes round the north road end: one run of two sides in two blocks, the hover's run the
/// press's at every point of the drag, one line written as one undo step, both sides zoned with
/// shop parcels, and no parcel past the road end.
#[test]
fn a_drag_goes_round_a_road_end_on_large_land() {
    let (mut core, _) = GrowthScenario::starter_town().into_core();
    core.adopt_pending_cell_lots();
    let points = [
        (190.0, END_Z - 50.0),
        (190.0, END_Z - 5.0),
        (200.0, END_Z + 12.0),
        (210.0, END_Z - 5.0),
        (210.0, END_Z - 50.0),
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
    let start = mm(190.0, END_Z - 50.0);
    let press = ZoningDrag::press(&mut core, DragControl::Street, SHOPS, start).expect("a run");
    let run = press.run.clone().expect("a Street press");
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
    let committed = drag.commit(&mut core, mm(210.0, END_Z - 50.0));
    assert_eq!(committed.written, 1, "{committed:?}");
    core.adopt_pending_cell_lots();
    // both sides zoned with shop parcels; nothing past the road end. Since round U2b
    // (`PARCEL-39`, 20.32) the zoned land is the book's block of open land: the blocks holding
    // the land beside each curb, one block when the zoning runs round the end
    let mut blocks_seen: Vec<u64> = [(192.0, END_Z - 25.0), (208.0, END_Z - 25.0)]
        .iter()
        .map(|&(x, z)| core.parcels.block_at(mm(x, z)).expect("a zoned block").0)
        .collect();
    blocks_seen.sort_unstable();
    blocks_seen.dedup();
    let mut sides = [false; 2];
    for &key in &blocks_seen {
        let entry = core.parcels.free_block(key).expect("zoned");
        let origin = entry.origin;
        for (parcel, land_use) in entry.free_parcels().iter().zip(&entry.cut.land_use) {
            if *land_use != Some(LandUse::CommercialLow) {
                continue;
            }
            let mut west = true;
            for q in &parcel.polygon {
                assert!(
                    q[1] + origin[1] <= END_Z_MM + 5,
                    "a shop parcel past the end: {q:?}"
                );
                west &= q[0] + origin[0] <= 200_000;
            }
            sides[usize::from(!west)] = true;
        }
    }
    let sides_with_shops = sides.iter().filter(|&&s| s).count();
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

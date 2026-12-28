// SPDX-License-Identifier: GPL-3.0-or-later

//! `simulation::parcels::book::lines::fill::tests` in a whole city.

use crate::nodes::sim::city_tests::parcel_book::fixtures::{block_at, grid_city, zone};
use crate::nodes::sim::core::SimCore;
use crate::simulation::parcels::book::lines::fill::fill_with;
use crate::simulation::parcels::book::lines::fill::fixtures::{HOUSES, SHOPS};
use crate::simulation::parcels::frontage::MatchCounters;

/// The other rule ("pointed side only", `ROUND_CORNERS` false) pinned on round F7's case (c):
/// with one zoned stretch on the middle block's south side, a click by its north curb takes
/// the north side alone, where the rule built takes the rest of the block's curb; on a block
/// with nothing zoned both rules take every side whole.
#[test]
fn the_other_rule_takes_the_pointed_side_alone() {
    let mut core = grid_city();
    let key = block_at(&core, 0.0, 0.0);
    let block = core.parcels.store().block(key).unwrap().clone();
    let at = [0, 40_000];
    let fill = |core: &SimCore, round| {
        let lines = core.parcels.lines();
        fill_with(
            &block,
            lines,
            HOUSES,
            at,
            &mut MatchCounters::default(),
            round,
        )
    };
    let (built, other) = (fill(&core, true), fill(&core, false));
    assert!(built.whole && built == other, "{built:?} {other:?}");
    assert!(zone(&mut core, SHOPS, (-30.0, -40.0), (30.0, -40.0)));
    core.adopt_book_and_seal_take();
    let (built, other) = (fill(&core, true), fill(&core, false));
    assert!(!built.whole && !other.whole && !built.zoned && !other.zoned);
    assert_eq!(other.lines.len(), 1, "{other:?}");
    assert!(
        (other.lines[0].iter()).all(|p| (p[1] - 45_000).abs() <= 20),
        "the north curb alone: {other:?}"
    );
    // the rule built: the north, east and west sides whole and the south side's two ends
    assert_eq!(built.lines.len(), 5, "{built:?}");
    assert!(
        built.length > other.length + 2 * 90_000,
        "{built:?} {other:?}"
    );
}

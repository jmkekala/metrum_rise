// SPDX-License-Identifier: GPL-3.0-or-later

//! A lot's verdict in the lot query (`PARCEL-11` round T3, `docs/parcels.md` section 18.3): the
//! reason a free lot or free parcel stays empty is its first candidate's refusal.

use super::*;

fn row(parcel: u64, refusal: Option<&str>) -> LotVerdict {
    LotVerdict {
        parcel,
        asset: String::new(),
        refusal: refusal.map(str::to_owned),
        support_m: 0.0,
        lot_refusal: None,
    }
}

#[test]
fn a_lots_verdict_is_its_first_refusal_unless_a_candidate_stands() {
    let mut rows = vec![
        row(1, Some("nofit")),
        row(1, None),
        row(2, Some("WallsOnRoad")),
        row(2, Some("SetbackRampTooSteep")),
        row(3, None),
    ];
    set_lot_refusals(&mut rows);
    let lots: Vec<_> = rows.iter().map(|r| r.lot_refusal.as_deref()).collect();
    assert_eq!(
        lots,
        [None, None, Some("WallsOnRoad"), Some("WallsOnRoad"), None]
    );
}

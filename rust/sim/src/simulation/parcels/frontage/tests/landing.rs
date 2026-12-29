// SPDX-License-Identifier: GPL-3.0-or-later

//! The landing cut's record (`PARCEL-28`, `docs/parcels.md` section 20.28): the design's
//! numbers. A town or a set of blocks is grown to full at the kernel's level, one landing at a
//! time in a fixed hashed order, under six rules: the whole parcel taken (today); the parcel
//! trimmed to a part as wide as the building's rectangle whenever the rest still passes the
//! kernel's own test of a parcel, and that only when the part takes under half the parcel; the
//! design's rule, the part a lot of the profile's size that is a parcel itself, and that under
//! half only; and the game's rule (round P28), the design's lot with the kernel's trial (rule 6)
//! after it, a refused lot landing on the whole parcel. Each landing is checked against the
//! block cut again with the part built (every other free parcel as it was, the rest's land in
//! free parcels), and at the end every building is released alone and its land looked for in
//! the free parcels.
//!
//! Since round P28 the design's rule (`Rule::Lot`) calls the game's own lot function
//! (`parcels::lot::landing_lot`); `trim` stays for the other rules.
//!
//! The record places recipe rectangles by `rect_fit_room` alone (no site solve, no street
//! attachment, no guard of the street end): the price lists' level, an upper bound of what the
//! game places. Ignored records, run by hand.

use super::review_fixtures::town;
use super::*;
use super::landing_fixtures::{RULES, Run, grow, print};

const USES: [LandUse; 3] = [
    LandUse::ResidentialLow,
    LandUse::CommercialLow,
    LandUse::IndustrialLow,
];
/// The player's town of 2026-12-09 grown to full under each rule.
#[test]
#[ignore = "the landing cut's record (PARCEL-28)"]
fn the_landing_cut_on_the_town() {
    let blocks = town();
    for u in USES {
        for rule in RULES {
            let all = (blocks.iter())
                .filter_map(|t| grow(&t.block, &t.zoning, u, rule))
                .fold(Run::default(), Run::add);
            print("the town", u, rule, &all);
        }
    }
}

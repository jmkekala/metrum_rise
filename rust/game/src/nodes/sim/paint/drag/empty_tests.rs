// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a zoned stretch stays without parcels, as the player reads it (`PARCEL-09` round F6,
//! `docs/parcels.md` 20.6): each reason of the cut's record (`NoParcels`) reaches the release
//! line, the drag's status once its preview landed, and the hover over the zoned curb with
//! nothing behind it, in its own words, on round W2's grid town.

use super::super::hover::Hover;
use super::super::words;
use super::*;
use crate::nodes::sim::render::paint_mask::rest::RestCut;
use crate::simulation::parcels::book::BuiltRecord;
use crate::nodes::sim::city_tests::parcel_book::fixtures::{block_at, commit as road, grid_city};
use crate::simulation::parcels::land_use::LandUse;

fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);
// the south curb of the grid town's block (-100, -100) runs east along z = -145
const SOUTH_Z: f64 = -147.0;

// What a player reads of one Street drag: the drag's status once its preview landed, the
// release's line and the parcels it counted.
struct Read {
    // the value's name and the stretch's length in metres, as the words give them
    name: String,
    metres: i64,
    status: String,
    said: String,
    gave: usize,
    preview: Option<EmptyStretch>,
}

// A Street drag from `from` to `to` as the bridge drives it: the press, the move, the preview cut
// from the press's copies and landed on the drag, then the release.
fn drag_along(core: &mut SimCore, value: LineValue, from: (f64, f64), to: (f64, f64)) -> Read {
    let mut drag = ZoningDrag::default();
    let press =
        ZoningDrag::press(core, DragControl::Street, value, mm(from.0, from.1)).expect("a run");
    drag.begin(press);
    drag.move_to(mm(to.0, to.1));
    let keys = drag.stretch_blocks();
    let preview: RestCut = drag.plan().expect("a plan").cut(drag.lines());
    let empty = preview_empty(drag.lines(), &keys, &preview);
    drag.landed(empty);
    let status = drag.status();
    let (name, metres) = (words::value_name(core, value), (drag.length() + 500) / 1000);
    let committed = drag.commit(core, mm(to.0, to.1));
    assert_eq!(committed.written, 1, "{committed:?}");
    let (said, gave) = drag.said();
    Read {
        name,
        metres,
        status,
        said: said.to_owned(),
        gave,
        preview: empty,
    }
}

// The release's line without the land use's stock note, which the grid town (no packs) adds.
fn said(read: &Read) -> &str {
    let note = format!("; {}", words::NO_STOCK);
    read.said.strip_suffix(note.as_str()).unwrap_or(&read.said)
}

// No code, no internal name, no debug formatting in a player's line.
fn plain(words: &str) {
    for code in [
        "Taken", "TooSmall", "Failed", "NotHere", "Cut(", "Some(", "None", "{", "_",
    ] {
        assert!(!words.contains(code), "{words:?} shows {code:?}");
    }
}

// The hover's status at `at` with the Street control.
fn hover_says(core: &mut SimCore, at: (f64, f64)) -> String {
    core.adopt_book_and_seal_take();
    let hover = Hover::at(&core.parcels, DragControl::Street, HOUSES, mm(at.0, at.1));
    assert!(hover.parcel.is_none(), "no parcel under {at:?}");
    hover.status(core, DragControl::Street)
}

// Every free parcel of the zoned block holding `(x, z)` built, as a placement records it.
fn build_all(core: &mut SimCore, x: f32, z: f32) {
    core.adopt_book_and_seal_take();
    let key = block_at(core, x, z);
    let entry = core.parcels.free_block(key).expect("zoned").clone();
    for (i, parcel) in entry.free_parcels().iter().enumerate() {
        let Some(land_use) = entry.cut.land_use[i] else {
            continue;
        };
        let book = &mut core.parcels;
        let polygon = book.to_world(key, &parcel.polygon).expect("in the store");
        let build_generation = book.built().releases(key);
        book.add_built(BuiltRecord {
            polygon,
            land_use,
            build_generation,
        });
    }
    core.adopt_book_and_seal_take();
}

// The three lines a player reads of a stretch without parcels, each `why` and plain.
fn says(core: &mut SimCore, shops: &Read, why: &str, hover_at: (f64, f64)) {
    let (name, m) = (&shops.name, shops.metres);
    assert_eq!(shops.gave, 0, "{}", shops.said);
    assert_eq!(said(shops), format!("{name}: {m} m zoned, but {why}"));
    assert_eq!(shops.status, format!("{name}: {m} m, but {why}"));
    let hover = hover_says(core, hover_at);
    assert_eq!(hover, format!("{name} zoned here, but {why}"));
    for words in [&shops.said, &shops.status, &hover] {
        plain(words);
    }
}

/// F6-1, taken: a street laid 40 m from the grid's south street leaves a block 30 m deep; houses
/// zoned along its north street claim all of it, so shops along its south street get no land.
/// The release, the drag's status and the hover over the curb say the land is taken. A stretch
/// with parcels says what it said before.
#[test]
fn a_stretch_whose_land_is_taken_says_so() {
    let mut core = grid_city();
    road(&mut core, (-150.0, -110.0), (-50.0, -110.0));
    core.adopt_book_and_seal_take();
    let houses = drag_along(&mut core, HOUSES, (-140.0, -113.0), (-60.0, -113.0));
    assert!(
        houses.gave > 0 && houses.preview.is_none(),
        "{}",
        houses.said
    );
    assert_eq!(
        said(&houses),
        format!(
            "{}: {} parcels on {} m",
            houses.name, houses.gave, houses.metres
        )
    );
    assert!(!houses.status.contains("but"), "{}", houses.status);
    let shops = drag_along(&mut core, SHOPS, (-140.0, SOUTH_Z), (-60.0, SOUTH_Z));
    assert_eq!(shops.preview, Some(EmptyStretch::Cut(NoParcels::Taken)));
    // over the street by the zoned curb: no parcel there
    says(&mut core, &shops, words::NO_PARCEL_TAKEN, (-100.0, -147.0));
}

/// F6-1, too small: a street laid 20 m from the grid's south street leaves a strip too shallow
/// for a shop; and the built houses of a stretch rezoned with shops (round F4's play-through,
/// rough edge 7) leave land between them that no shop fits. The three say so with the least
/// parcel of the shops' cut; the strip zoned for apartments with theirs.
#[test]
fn a_stretch_against_a_shallow_strip_says_it_is_too_small() {
    let why = format!(
        "{} (at least 23 m wide and 33 m deep)",
        words::NO_PARCEL_TOO_SMALL
    );
    let mut core = grid_city();
    road(&mut core, (-150.0, -130.0), (-50.0, -130.0));
    core.adopt_book_and_seal_take();
    let shops = drag_along(&mut core, SHOPS, (-140.0, SOUTH_Z), (-60.0, SOUTH_Z));
    assert_eq!(shops.preview, Some(EmptyStretch::Cut(NoParcels::TooSmall)));
    says(&mut core, &shops, &why, (-100.0, -143.0));
    // and too shallow for an apartment house's row (`PARCEL-86`)
    let homes = LineValue::Land(LandUse::ResidentialHigh);
    let homes = drag_along(&mut core, homes, (-140.0, SOUTH_Z), (-60.0, SOUTH_Z));
    assert_eq!(homes.preview, Some(EmptyStretch::Cut(NoParcels::TooSmall)));
    let why_homes = format!(
        "{} (at least 30 m wide and 30 m deep)",
        words::NO_PARCEL_TOO_SMALL
    );
    says(&mut core, &homes, &why_homes, (-100.0, -143.0));
    // the built houses rezoned: over the street by the zoned curb
    let mut core = grid_city();
    drag_along(&mut core, HOUSES, (-140.0, SOUTH_Z), (-60.0, SOUTH_Z));
    build_all(&mut core, -100.0, -100.0);
    let shops = drag_along(&mut core, SHOPS, (-140.0, SOUTH_Z), (-60.0, SOUTH_Z));
    assert_eq!(shops.preview, Some(EmptyStretch::Cut(NoParcels::TooSmall)));
    says(&mut core, &shops, &why, (-100.0, -147.0));
}

// A Block click at `at` as the bridge drives it: the release's line, without the stock note, and
// the parcels it counted.
fn block_click(core: &mut SimCore, value: LineValue, at: (f64, f64)) -> (String, usize) {
    core.adopt_book_and_seal_take();
    let mut drag = ZoningDrag::default();
    let press = ZoningDrag::press(core, DragControl::Block, value, mm(at.0, at.1));
    drag.begin(press.expect("in a block"));
    let committed = drag.commit(core, mm(at.0, at.1));
    assert!(committed.written > 0, "{committed:?}");
    let (said, gave) = drag.said();
    let note = format!("; {}", words::NO_STOCK);
    (said.strip_suffix(note.as_str()).unwrap_or(said).to_owned(), gave)
}

/// `PARCEL-72`, the Block release: a Block click that gives no parcel says why, in the words of
/// the drag's release. The shallow strip of the too-small case zoned whole with shops says so
/// with the least parcel; the block whose land houses took, its unzoned curb filled with shops,
/// says the land is taken. A click that gives parcels counts them as before.
#[test]
fn a_block_click_that_gives_no_parcel_says_why() {
    let why = format!(
        "{} (at least 23 m wide and 33 m deep)",
        words::NO_PARCEL_TOO_SMALL
    );
    let mut core = grid_city();
    road(&mut core, (-150.0, -130.0), (-50.0, -130.0));
    core.adopt_book_and_seal_take();
    let name = words::value_name(&core, SHOPS);
    let (said, gave) = block_click(&mut core, SHOPS, (-100.0, -138.0));
    assert_eq!(gave, 0, "{said}");
    assert_eq!(said, format!("{name}: the whole block zoned, but {why}"));
    plain(&said);
    // the block north of the strip gives parcels: the count, as before
    let (said, gave) = block_click(&mut core, SHOPS, (-100.0, -100.0));
    assert!(gave > 0, "{said}");
    assert_eq!(said, format!("{name}: the whole block zoned, {gave} parcels"));

    let mut core = grid_city();
    road(&mut core, (-150.0, -110.0), (-50.0, -110.0));
    core.adopt_book_and_seal_take();
    let houses = drag_along(&mut core, HOUSES, (-140.0, -113.0), (-60.0, -113.0));
    assert!(houses.gave > 0, "{}", houses.said);
    let (said, gave) = block_click(&mut core, SHOPS, (-100.0, -143.0));
    assert_eq!(gave, 0, "{said}");
    assert!(
        said.starts_with(&format!("{name}: "))
            && said.ends_with(&format!(" m zoned, but {}", words::NO_PARCEL_TAKEN)),
        "{said}"
    );
    plain(&said);
}

/// F6-1, the words of each reason (a fault has no test hook to inject: its words here), and the
/// lines that keep their words: a short stretch, a stretch with parcels.
#[test]
fn each_reason_has_its_own_words() {
    use crate::simulation::parcels::blocks::DefectCause;
    let shops = LandUse::CommercialLow;
    let said = |why| words::no_parcel_words(why, shops);
    let all = [
        said(EmptyStretch::Cut(NoParcels::Taken)),
        said(EmptyStretch::Cut(NoParcels::TooSmall)),
        said(EmptyStretch::Cut(NoParcels::Failed(
            DefectCause::OutlineNotSimple,
        ))),
        said(EmptyStretch::NotHere),
    ];
    assert_eq!(all[2], words::NO_PARCEL_FAILED);
    assert_eq!(all[3], words::NO_PARCEL_HERE);
    for (i, a) in all.iter().enumerate() {
        plain(a);
        assert!(
            !a.contains("OutlineNotSimple") && !a.contains("Outline"),
            "{a}"
        );
        for b in &all[i + 1..] {
            assert_ne!(a, b);
        }
    }
    let line = |empty: Option<&str>, parcels| {
        words::release_line(
            "Shops",
            SHOPS,
            DragControl::Street,
            false,
            1,
            parcels,
            60_000,
            false,
            false,
            23_350,
            None,
            empty,
            true,
        )
    };
    assert_eq!(
        line(Some(&all[2]), 0),
        format!("Shops: 60 m zoned, but {}", words::NO_PARCEL_FAILED)
    );
    assert_eq!(
        line(None, 0),
        format!("Shops: 60 m zoned, but {}", words::NO_PARCEL_FITS)
    );
    assert_eq!(line(None, 3), "Shops: 3 parcels on 60 m");
    let status =
        |length, empty| words::drag_status("Shops", length, 23_350, empty);
    assert_eq!(
        status(12_000, Some(all[0].as_str())),
        "Shops: 12 m of at least 23 m"
    );
    assert_eq!(status(60_000, None), "Shops: 60 m");
    assert_eq!(
        words::hover_status(None, true, DragControl::Street, None, None),
        String::new()
    );
}

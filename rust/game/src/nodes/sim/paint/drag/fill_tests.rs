// SPDX-License-Identifier: GPL-3.0-or-later

//! The Block click fills only the unzoned run of curb at the pointer (`PARCEL-09` round F7,
//! `docs/parcels.md` 20.6 and 20.22) on round W2's grid town, by the lines before and after each
//! click: bars F7-1 (the rule, one undo step), F7-2 (the hover's lines and words are the
//! click's) and F7-3 (the words of a whole block, a part and a refused click).
//!
//! The middle block of the grid lies between curbs at x and z = -45 and 45, a street side on each
//! with a curb return at each corner; a pointer at (0, -40) is nearest its south curb, (0, 40) its
//! north curb, (40, 0) its east curb.

use super::super::hover::Hover;
use super::super::words;
use super::*;
use crate::nodes::sim::undo::UndoOutcome;
use crate::simulation::parcels::book::block_lines;
use crate::nodes::sim::city_tests::parcel_book::fixtures::{
    block_at as key_at, check, grid_city, zone,
};
use crate::simulation::parcels::frontage::{FrontageLine, MatchCounters, Zoned, match_block};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::Block;

fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);
const INDUSTRY: LineValue = LineValue::Land(LandUse::IndustrialLow);

// A Block click as the bridge drives it, the hover at the same point asked first.
struct Clicked {
    committed: Committed,
    // the lines the press holds and the release writes
    lines: Vec<Vec<Point>>,
    status: String,
    said: String,
    hover_status: String,
    // the book's lines before and after the release
    before: Vec<FrontageLine>,
    after: Vec<FrontageLine>,
}

fn click(core: &mut SimCore, value: LineValue, (x, z): (f64, f64)) -> Clicked {
    core.adopt_book_and_seal_take();
    let at = mm(x, z);
    let hover = Hover::at(&core.parcels, DragControl::Block, value, at);
    let mut drag = ZoningDrag::default();
    drag.begin(ZoningDrag::press(core, DragControl::Block, value, at).expect("in a block"));
    let lines: Vec<Vec<Point>> = drag.lines().iter().map(|(_, l)| l.clone()).collect();
    // F7-2: the hover draws what the click writes, and says why it writes nothing
    assert_eq!(
        hover.block.as_ref(),
        Some(&lines),
        "the hover's lines at ({x}, {z})"
    );
    assert_eq!(
        hover.refusal,
        drag.reason(),
        "the hover's refusal at ({x}, {z})"
    );
    let hover_status = hover.status(core, DragControl::Block);
    let status = drag.status();
    let before: Vec<FrontageLine> = core.parcels.lines().iter().cloned().collect();
    let committed = drag.commit(core, at);
    let said = drag.said().0.to_owned();
    core.adopt_book_and_seal_take();
    let after: Vec<FrontageLine> = core.parcels.lines().iter().cloned().collect();
    Clicked {
        committed,
        lines,
        status,
        said,
        hover_status,
        before,
        after,
    }
}

impl Clicked {
    // The lines the click added, each with its value.
    fn added(&self) -> Vec<&FrontageLine> {
        (self.after.iter())
            .filter(|l| !self.before.contains(l))
            .collect()
    }

    // Every line standing before the click stands after it, unchanged.
    fn kept_all(&self) -> bool {
        self.before.iter().all(|l| self.after.contains(l))
    }
}

// The middle block's zoning by the book's lines, per side.
fn zoning(core: &SimCore) -> Vec<Vec<Zoned>> {
    let key = key_at(core, 0.0, 0.0);
    let block = core.parcels.store().block(key).unwrap();
    let normal = Block::new(&block.input).unwrap();
    match_block(
        block,
        &normal,
        core.parcels.lines(),
        &mut MatchCounters::default(),
    )
    .sides
}

// Whether every point of `line` lies on the curb `axis` = `at` (millimetres, within the grid's
// 20 mm) with its other coordinate within `lo..=hi`.
fn on_curb(line: &[Point], axis: usize, at: i64, lo: i64, hi: i64) -> bool {
    (line.iter()).all(|p| (p[axis] - at).abs() <= 20 && (lo..=hi).contains(&p[1 - axis]))
}

/// F7-1 (a) and F7-3 (the whole block): on a block with nothing zoned a Block click writes
/// round F2's lines (`block_lines`), point for point, from any pointer in the block; the status
/// and the release say the whole block.
#[test]
fn an_empty_block_is_zoned_whole_as_before() {
    let mut core = grid_city();
    let key = key_at(&core, 0.0, 0.0);
    let block = core.parcels.store().block(key).unwrap().clone();
    let today = block_lines(&block, core.parcels.lines(), &mut MatchCounters::default());
    assert_eq!(today.len(), 4, "four sides");
    for at in [(0.0, -40.0), (40.0, 0.0), (-20.0, 30.0)] {
        let hover = Hover::at(&core.parcels, DragControl::Block, SHOPS, mm(at.0, at.1));
        assert_eq!(hover.block, Some(today.clone()), "{at:?}");
    }
    let clicked = click(&mut core, SHOPS, (0.0, -40.0));
    assert_eq!(clicked.lines, today);
    assert_eq!(clicked.committed.written, 4);
    let added: Vec<Vec<Point>> = clicked.added().iter().map(|l| l.points.clone()).collect();
    assert_eq!(added, today, "written point for point");
    let name = words::value_name(&core, SHOPS);
    assert!(
        clicked
            .status
            .starts_with(&format!("{name}: the whole block, ")),
        "{}",
        clicked.status
    );
    assert!(
        clicked
            .said
            .starts_with(&format!("{name}: the whole block zoned, ")),
        "{}",
        clicked.said
    );
    check(&mut core, "a whole block");
}

/// F7-1 (b): a gap between two zoned stretches on one side is filled and nothing else; the far
/// sides stay unzoned, the two stretches' lines stand.
#[test]
fn a_gap_between_two_stretches_is_filled_alone() {
    let mut core = grid_city();
    assert!(zone(&mut core, HOUSES, (-30.0, -40.0), (-10.0, -40.0)));
    assert!(zone(&mut core, SHOPS, (10.0, -40.0), (30.0, -40.0)));
    let clicked = click(&mut core, INDUSTRY, (0.0, -40.0));
    assert_eq!(clicked.committed.written, 1, "{}", clicked.said);
    assert!(clicked.kept_all(), "the stretches' lines stand");
    let added = clicked.added();
    assert_eq!(added.len(), 1);
    assert!(
        on_curb(&added[0].points, 1, -45_000, -10_001, 10_001),
        "the gap alone: {:?}",
        added[0].points
    );
    let sides = zoning(&core);
    assert_eq!(
        sides.iter().filter(|s| !s.is_empty()).count(),
        1,
        "{sides:?}"
    );
    let south: Vec<LineValue> = (sides.iter().flatten()).map(|z| z.value).collect();
    assert_eq!(south, [HOUSES, INDUSTRY, SHOPS]);
    // F7-3: a part is said in metres, never as the block
    assert!(
        clicked.status.ends_with("20 m of this block's curb"),
        "{}",
        clicked.status
    );
    let name = words::value_name(&core, INDUSTRY);
    assert!(
        clicked.said.starts_with(&format!("{name}: 20 m zoned, ")),
        "{}",
        clicked.said
    );
    check(&mut core, "a gap");
}

/// F7-1 (c), (d) and (g), F7-3 (the part and the refused click): with one zoned stretch, a click
/// by another side zones the rest of the block's curb round the corners and leaves the stretch's
/// line as it was; a click nearest the stretch writes nothing and says why; one undo step takes
/// the click back exactly and the redo writes it again.
#[test]
fn one_stretch_leaves_the_rest_of_the_block_and_a_click_on_it_writes_nothing() {
    let mut core = grid_city();
    assert!(zone(&mut core, HOUSES, (-30.0, -40.0), (30.0, -40.0)));
    let clicked = click(&mut core, SHOPS, (0.0, 40.0));
    assert_eq!(
        clicked.committed.written, 5,
        "the south side's two ends and three sides"
    );
    assert!(clicked.kept_all(), "the stretch's line stands");
    let sides = zoning(&core);
    assert!(
        sides.iter().all(|s| !s.is_empty()),
        "every side zoned: {sides:?}"
    );
    let values: Vec<Vec<LineValue>> = (sides.iter())
        .map(|s| s.iter().map(|z| z.value).collect())
        .collect();
    assert_eq!(
        values
            .iter()
            .filter(|v| **v == [SHOPS, HOUSES, SHOPS])
            .count(),
        1,
        "{values:?}"
    );
    assert_eq!(
        values.iter().filter(|v| **v == [SHOPS]).count(),
        3,
        "{values:?}"
    );
    assert!(
        !clicked.status.contains("whole") && clicked.status.ends_with("m of this block's curb"),
        "{}",
        clicked.status
    );
    assert!(
        clicked.said.starts_with(&words::value_name(&core, SHOPS))
            && !clicked.said.contains("whole"),
        "{}",
        clicked.said
    );
    // (g): one undo step, exactly; the redo writes the same lines again
    let after = clicked.after.clone();
    assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
    core.adopt_book_and_seal_take();
    let undone: Vec<FrontageLine> = core.parcels.lines().iter().cloned().collect();
    assert_eq!(undone, clicked.before);
    assert_eq!(core.redo_with_outcome(), UndoOutcome::Done);
    core.adopt_book_and_seal_take();
    let redone: Vec<FrontageLine> = core.parcels.lines().iter().cloned().collect();
    assert_eq!(redone, after);
    check(&mut core, "undo and redo");
    // (d): the pointer nearest zoned frontage, of the click's own value or another: nothing
    for value in [SHOPS, INDUSTRY, LineValue::KeepEmpty] {
        let refused = click(&mut core, value, (0.0, -40.0));
        assert_eq!(refused.committed.written, 0);
        assert!(refused.lines.is_empty());
        assert_eq!(refused.before, refused.after, "nothing written");
        assert_eq!(refused.committed.reason, Some(words::BLOCK_ZONED));
        for said in [&refused.status, &refused.said, &refused.hover_status] {
            assert_eq!(said, words::BLOCK_ZONED);
        }
    }
    // nothing went on the undo stack: the undo takes back the redone click
    assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
    core.adopt_book_and_seal_take();
    let undone: Vec<FrontageLine> = core.parcels.lines().iter().cloned().collect();
    assert_eq!(undone, clicked.before);
}

/// F7-1 (e): keep empty stops a run as a land use does: the same click writes the same lines
/// beside a stretch kept empty as beside a stretch of houses, and the kept stretch stands.
#[test]
fn keep_empty_stops_a_run_as_a_land_use_does() {
    let mut houses = grid_city();
    assert!(zone(&mut houses, HOUSES, (-30.0, -40.0), (30.0, -40.0)));
    let beside_houses = click(&mut houses, SHOPS, (0.0, 40.0));
    let mut kept = grid_city();
    assert!(zone(
        &mut kept,
        LineValue::KeepEmpty,
        (-30.0, -40.0),
        (30.0, -40.0)
    ));
    let beside_kept = click(&mut kept, SHOPS, (0.0, 40.0));
    assert_eq!(beside_kept.lines, beside_houses.lines);
    assert!(beside_kept.kept_all());
    let south: Vec<LineValue> = (zoning(&kept).into_iter())
        .find(|s| s.len() == 3)
        .expect("the south side in three pieces")
        .iter()
        .map(|z| z.value)
        .collect();
    assert_eq!(south, [SHOPS, LineValue::KeepEmpty, SHOPS]);
    // a click with keep empty fills the same run
    let mut again = grid_city();
    assert!(zone(&mut again, HOUSES, (-30.0, -40.0), (30.0, -40.0)));
    let kept_click = click(&mut again, LineValue::KeepEmpty, (0.0, 40.0));
    assert_eq!(kept_click.lines, beside_houses.lines);
    assert!(kept_click.said.starts_with("Kept ") && kept_click.said.ends_with(" m empty"));
}

/// F7-1 (f): two land uses' stretches on facing sides; a click of a third by a side between them
/// zones that side and the two sides' free ends next to it, and rewrites neither stretch.
#[test]
fn two_land_uses_are_not_rewritten_by_a_third() {
    let mut core = grid_city();
    assert!(zone(&mut core, HOUSES, (-30.0, -40.0), (30.0, -40.0)));
    assert!(zone(&mut core, SHOPS, (-30.0, 40.0), (30.0, 40.0)));
    let before = zoning(&core);
    let clicked = click(&mut core, INDUSTRY, (40.0, 0.0));
    assert_eq!(clicked.committed.written, 3, "{}", clicked.said);
    assert!(clicked.kept_all());
    // each added line lies east of the stretches' east ends
    for line in clicked.added() {
        assert!(
            line.points.iter().all(|p| p[0] >= 29_999),
            "{:?}",
            line.points
        );
    }
    let after = zoning(&core);
    for (b, a) in before.iter().zip(&after) {
        for z in b {
            assert!(a.contains(z), "the stretch {z:?} stands: {a:?}");
        }
    }
    check(&mut core, "a third land use");
}

/// PT-B1 test 5 (`PARCEL-72`, defect D2): a Block click on a street standing alone zones the
/// street side under the pointer between its road ends: one open line (its first point is not
/// its last) all on that side's curb, the same line from a click at any place of the side, the
/// hover's lines the press's and the release's.
#[test]
fn a_block_click_on_a_lone_street_zones_the_side_between_its_road_ends() {
    use super::road_end_fixtures::Lone;
    for street in Lone::ALL {
        for side in [1.0, -1.0] {
            let mut first: Option<Vec<Point>> = None;
            for share in [0.17, 0.5, 0.83] {
                let mut core = street.world();
                let at = street.pointer(street.len() * share, side * 8.0);
                let case = format!("{} m, side {side}, click at {share}", street.len());
                let hover = Hover::at(&core.parcels, DragControl::Block, SHOPS, at);
                let mut drag = ZoningDrag::default();
                drag.begin(ZoningDrag::press(&mut core, DragControl::Block, SHOPS, at).expect("a press"));
                let lines: Vec<Vec<Point>> = drag.lines().iter().map(|(_, l)| l.clone()).collect();
                assert_eq!(hover.block.as_ref(), Some(&lines), "hover is press: {case}");
                drag.commit(&mut core, at);
                core.adopt_book_and_seal_take();
                let book: Vec<Vec<Point>> = core.parcels.lines().iter().map(|l| l.points.clone()).collect();
                assert_eq!(book, lines, "press is release: {case}");
                assert_eq!(book.len(), 1, "one line: {case}");
                let line = &book[0];
                assert_ne!(line.first(), line.last(), "an open line: {case}");
                for p in line {
                    let off = street.offset(*p) * side;
                    assert!((4.3..5.7).contains(&off), "{p:?} is {off} m off the centreline: {case}");
                }
                match &first {
                    None => first = Some(line.clone()),
                    Some(f) => assert_eq!(f, line, "the same line from every place: {case}"),
                }
            }
        }
    }
}

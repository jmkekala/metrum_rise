// SPDX-License-Identifier: GPL-3.0-or-later

//! The hover's parcel preview with the Block control (`PARCEL-09` round F8, `docs/parcels.md`
//! 20.6 and 20.23) on round W2's grid town, driven as the bridge drives it
//! (`simulation_node/paint_api.rs`, `paint_hover` and `paint_begin`): bars F8-1 (the preview's
//! entries are what the click commits), F8-2 (one cut per changed lines and value, none for a
//! pointer within one run, a still pointer, a refusal or the Street control), F8-3 (an edit of
//! the block, a zoning step or an undo, cuts it again) and F8-4 (a Block press on the hovered
//! place takes the preview over, no second cut) and F8-5 (the hover's cut marks exactly the zoned
//! free parcels the click adds or changes, the drag's marks none).
//!
//! The middle block of the grid lies between curbs at x and z = -45 and 45; the block east of
//! it between x = 55 and 145.

use super::super::hover::{Hover, PreviewAsk, ask_preview, preview_stamp, takes_over};
use super::*;
use crate::nodes::sim::render::paint_mask::OutlineLook;
use crate::nodes::sim::render::paint_mask::rest::RestPlan;
use crate::nodes::sim::undo::UndoOutcome;
use crate::nodes::sim::city_tests::parcel_book::fixtures::{check, grid_city, zone};
use crate::simulation::parcels::land_use::LandUse;

fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);
const INDUSTRY: LineValue = LineValue::Land(LandUse::IndustrialLow);

// The bridge's hover preview without Godot: the standing preview's key, lines and copies, and the
// cuts asked (each a job the bridge starts, at most one in flight).
type Standing = (u64, Vec<(LineValue, Vec<Point>)>, RestPlan);

#[derive(Default)]
struct Bridge {
    standing: Option<Standing>,
    cuts: usize,
}

impl Bridge {
    // One hover question at `(x, z)`, as `paint_hover` asks it.
    fn hover(
        &mut self,
        core: &SimCore,
        control: DragControl,
        value: LineValue,
        (x, z): (f64, f64),
    ) -> Hover {
        let hover = Hover::at(&core.parcels, control, value, mm(x, z));
        let standing = self.standing.as_ref().map(|s| s.0);
        match ask_preview(&hover, value, &core.parcels, standing) {
            PreviewAsk::Keep => {}
            PreviewAsk::End => self.standing = None,
            PreviewAsk::Cut { key, lines, copy } => {
                self.cuts += 1;
                self.standing = Some((key, lines, (*copy).index()));
            }
        }
        hover
    }

    fn key(&self) -> Option<u64> {
        self.standing.as_ref().map(|s| s.0)
    }
}

/// F8-2: one cut per changed lines and value. A pointer anywhere in one run (here the whole of an
/// empty block, then the run round a zoned stretch) asks the same lines and cuts nothing more; a
/// still pointer cuts nothing; another value cuts once; another block cuts once; the Street
/// control and a refused hover cut nothing and end the preview; a zoning step and an undo move
/// the book's stamp, so the same place cuts again (F8-3).
#[test]
fn the_hover_cuts_once_per_lines_and_value() {
    let mut core = grid_city();
    core.adopt_book_and_seal_take();
    let mut bridge = Bridge::default();
    let block = DragControl::Block;
    let first = bridge.hover(&core, block, SHOPS, (0.0, -40.0));
    assert!(
        !first.click_lines(SHOPS).is_empty(),
        "the empty block's lines"
    );
    assert_eq!(bridge.cuts, 1, "the first hover cuts");
    // anywhere in the empty block: the whole block, the same lines
    for at in [(0.0, -40.0), (10.0, -40.0), (40.0, 0.0), (-20.0, 30.0)] {
        let hover = bridge.hover(&core, block, SHOPS, at);
        assert_eq!(hover.click_lines(SHOPS), first.click_lines(SHOPS), "{at:?}");
    }
    assert_eq!(
        bridge.cuts, 1,
        "a pointer within one run and a still pointer cut nothing"
    );
    bridge.hover(&core, block, HOUSES, (0.0, -40.0));
    assert_eq!(bridge.cuts, 2, "another value cuts once");
    bridge.hover(&core, block, HOUSES, (100.0, 0.0));
    assert_eq!(bridge.cuts, 3, "another block cuts once");
    bridge.hover(&core, DragControl::Street, HOUSES, (100.0, 0.0));
    assert!(
        bridge.key().is_none(),
        "the Street control ends the preview"
    );
    assert_eq!(bridge.cuts, 3, "the Street control cuts nothing");

    // a zoning step on the middle block: the hovered place's run is now the rest of the block
    assert!(zone(&mut core, HOUSES, (-30.0, -40.0), (30.0, -40.0)));
    core.adopt_book_and_seal_take();
    let refused = bridge.hover(&core, block, SHOPS, (0.0, -40.0));
    assert!(
        refused.refusal.is_some() && bridge.key().is_none(),
        "a refused hover has no preview"
    );
    assert_eq!(bridge.cuts, 3, "a refused hover cuts nothing");
    let rest = bridge.hover(&core, block, SHOPS, (0.0, 40.0));
    assert_eq!(bridge.cuts, 4);
    // the run round the stretch, from the north curb or the east one
    for at in [(20.0, 40.0), (40.0, 0.0), (-40.0, 10.0)] {
        let hover = bridge.hover(&core, block, SHOPS, at);
        assert_eq!(hover.click_lines(SHOPS), rest.click_lines(SHOPS), "{at:?}");
    }
    assert_eq!(bridge.cuts, 4, "a pointer within one run cuts nothing");

    // F8-3: a zoning step elsewhere moves the stamp (the lines here stay): the preview is cut again
    let key = bridge.key();
    assert!(zone(&mut core, SHOPS, (70.0, -40.0), (130.0, -40.0)));
    core.adopt_book_and_seal_take();
    bridge.hover(&core, block, SHOPS, (0.0, 40.0));
    assert_eq!(
        bridge.cuts, 5,
        "a zoning step cuts the hovered preview again"
    );
    assert_ne!(bridge.key(), key);
    // an undo moves it too, and gives the lines of before
    assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
    core.adopt_book_and_seal_take();
    let undone = bridge.hover(&core, block, SHOPS, (0.0, 40.0));
    assert_eq!(bridge.cuts, 6, "an undo cuts the hovered preview again");
    assert_eq!(undone.click_lines(SHOPS), rest.click_lines(SHOPS));
    // the undo of the houses' step: the block is empty again, its whole curb
    assert_eq!(core.undo_with_outcome(), UndoOutcome::Done);
    core.adopt_book_and_seal_take();
    let whole = bridge.hover(&core, block, SHOPS, (0.0, 40.0));
    assert_eq!(whole.click_lines(SHOPS), first.click_lines(SHOPS));
    assert_eq!(bridge.cuts, 7);
}

/// F8-1 and F8-4: a Block press on the hovered place, with the hovered value, takes the hover's
/// preview over (the same key: no second cut), and the hover's cut is what the release commits,
/// entry for entry; a press with another value or the Street control does not take it over.
/// F8-5: the hover's cut is the drag's cut of the same lines but for the marks, which fall on
/// zoned free parcels of the clicked value only (beside the houses, not on the houses' parcels).
#[test]
fn a_block_press_takes_the_hover_preview_over_and_commits_it() {
    let mut core = grid_city();
    assert!(zone(&mut core, HOUSES, (-30.0, -40.0), (30.0, -40.0)));
    core.adopt_book_and_seal_take();
    for (value, at, name) in [
        (SHOPS, (0.0, 40.0), "the rest of a block beside houses"),
        (HOUSES, (100.0, 0.0), "an empty block whole"),
        (LineValue::KeepEmpty, (-100.0, 100.0), "keep empty"),
        (LineValue::Erase, (0.0, 0.0), "erase"),
    ] {
        let mut bridge = Bridge::default();
        bridge.hover(&core, DragControl::Block, value, at);
        assert_eq!(bridge.cuts, 1, "{name}: hovered");
        let (key, lines, plan) = bridge.standing.take().expect("a preview");
        let preview = plan.cut_hover(&lines);
        let plain = plan.cut(&lines);
        let mut marked = 0;
        assert_eq!(preview.chunks.len(), plain.chunks.len());
        for (hover, drag) in preview.chunks.iter().zip(&plain.chunks) {
            let (h, d) = (&hover.parcels, &drag.parcels);
            assert_eq!(
                (&h.points, &h.starts, &h.land_uses),
                (&d.points, &d.starts, &d.land_uses)
            );
            assert_eq!(
                (&h.curb_points, &h.curb_looks),
                (&d.curb_points, &d.curb_looks)
            );
            assert!(
                !d.looks.contains(&OutlineLook::FreePreview),
                "{name}: the drag's cut marks none"
            );
            for (i, (a, b)) in h.looks.iter().zip(&d.looks).enumerate() {
                if a != b {
                    assert_eq!(
                        (*a, *b),
                        (OutlineLook::FreePreview, OutlineLook::Free),
                        "{name}"
                    );
                    assert_eq!(
                        Some(h.land_uses[i]),
                        value.land_use().map(|u| u.id()),
                        "{name}: marked {i}"
                    );
                    marked += 1;
                }
            }
        }
        assert_eq!(
            marked > 0,
            value.land_use().is_some(),
            "{name}: {marked} marked"
        );
        // other presses at the same place: no take-over
        for (control, other) in [(DragControl::Block, INDUSTRY), (DragControl::Street, value)] {
            let mut drag = ZoningDrag::default();
            drag.begin(
                ZoningDrag::press(&mut core, control, other, mm(at.0, at.1)).expect("a press"),
            );
            let stamp = preview_stamp(&core.parcels);
            assert!(
                !takes_over(Some(key), drag.lines(), stamp),
                "{name}: {control:?} {other:?}"
            );
            drag.cancel();
        }
        let mut drag = ZoningDrag::default();
        drag.begin(
            ZoningDrag::press(&mut core, DragControl::Block, value, mm(at.0, at.1))
                .expect("a press"),
        );
        let stamp = preview_stamp(&core.parcels);
        assert!(
            takes_over(Some(key), drag.lines(), stamp),
            "{name}: the press takes the preview over"
        );
        assert_eq!(
            drag.lines(),
            lines.as_slice(),
            "{name}: the press's lines are the hover's"
        );
        let committed = drag.commit(&mut core, mm(at.0, at.1));
        assert!(committed.written > 0, "{name}: {committed:?}");
        core.adopt_book_and_seal_take();
        assert!(!preview.entries.is_empty(), "{name}: blocks touched");
        for (block, entry) in &preview.entries {
            assert_eq!(
                entry.as_ref(),
                core.parcels.free_block(*block),
                "{name}: block {block:#x} previewed on the hover as committed"
            );
        }
        check(&mut core, name);
    }
}

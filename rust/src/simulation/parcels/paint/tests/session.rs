// SPDX-License-Identifier: GPL-3.0-or-later

//! The session (bar P9a-3): preview equals commit, and undo and redo restore the raster's hash
//! after each gesture; and a gesture after the first allocates nothing per texel (P9a-6).

use super::super::super::land_use::LandUse;
use super::super::super::types::Point;
use super::super::{
    Brush, Paint, PaintRaster, PaintSession, PaintTool, RoadbedLand, ScanScratch, brush_changes,
    fill_changes, stroke_changes,
};
use super::{grid_town, mm, world};

const fn land(u: LandUse) -> Paint {
    Paint::Land(u)
}

// One gesture: the tool, the value and the cursor's samples (the first is the press).
struct Gesture {
    tool: PaintTool,
    value: Paint,
    samples: Vec<Point>,
}

fn brush(radius: i64, value: Paint, path: &[(f64, f64)]) -> Gesture {
    Gesture {
        tool: PaintTool::Brush { radius },
        value,
        samples: path.iter().map(|&(x, z)| mm(x, z)).collect(),
    }
}

fn fill(value: Paint, at: (f64, f64)) -> Gesture {
    Gesture {
        tool: PaintTool::Fill,
        value,
        samples: vec![mm(at.0, at.1)],
    }
}

fn stroke(value: Paint, path: &[(f64, f64)]) -> Gesture {
    Gesture {
        tool: PaintTool::Stroke,
        value,
        samples: path.iter().map(|&(x, z)| mm(x, z)).collect(),
    }
}

// Twenty gestures over the grid town (blocks between x = 150, 250, 350 and z = 150, 230, 310):
// brushes of several radii across streets and blocks, fills, strokes, erasing and the two
// values that zone nothing; a fill and a stroke pressed on a junction and an erasing brush
// whose cursor stays on it change nothing.
fn twenty() -> Vec<Gesture> {
    use LandUse::*;
    vec![
        fill(land(ResidentialLow), (200.3, 190.3)),
        brush(
            20_000,
            land(CommercialLow),
            &[(180.3, 170.3), (230.7, 200.1), (290.2, 210.9)],
        ),
        stroke(
            land(ResidentialMedium),
            &[(260.3, 160.3), (300.1, 158.0), (340.6, 162.2)],
        ),
        brush(5_000, Paint::KeepEmpty, &[(205.1, 205.1), (215.1, 205.1)]),
        fill(land(IndustrialLow), (300.3, 270.3)),
        brush(
            100_000,
            land(ResidentialHigh),
            &[(200.3, 260.3), (210.3, 280.3)],
        ),
        fill(land(CommercialMedium), (200.3, 190.3)),
        brush(
            12_000,
            Paint::None,
            &[(170.3, 260.3), (230.3, 290.3), (330.3, 250.3)],
        ),
        stroke(Paint::Park, &[(156.0, 200.3), (156.0, 170.3)]),
        fill(Paint::None, (300.3, 190.3)),
        brush(
            30_000,
            land(IndustrialHigh),
            &[(120.3, 120.3), (380.3, 340.3)],
        ),
        fill(land(ResidentialLow), (250.0, 230.0)),
        stroke(
            land(CommercialHigh),
            &[(340.3, 290.3), (300.3, 300.3), (260.3, 304.3)],
        ),
        brush(8_000, land(IndustrialMedium), &[(195.3, 185.3)]),
        fill(land(CommercialLow), (200.3, 270.3)),
        brush(
            40_000,
            Paint::Park,
            &[(160.3, 240.3), (161.0, 241.0), (162.0, 242.0)],
        ),
        stroke(Paint::KeepEmpty, &[(250.0, 230.0), (300.0, 230.0)]),
        brush(64_000, Paint::None, &[(250.3, 230.3)]),
        fill(land(ResidentialMedium), (300.3, 270.3)),
        stroke(
            land(IndustrialLow),
            &[(344.0, 200.0), (344.0, 175.0), (344.0, 210.0)],
        ),
    ]
}

#[test]
fn preview_equals_commit_and_undo_and_redo_restore_the_raster() {
    let built = grid_town().build();
    let blocks = built.refs();
    let mut roads = RoadbedLand::new(&built.roadbed);
    let mut raster = PaintRaster::new(world());
    let mut session = PaintSession::new();
    let empty = raster.hash();
    let mut hashes = vec![empty];
    let mut steps = 0;
    for (index, g) in twenty().iter().enumerate() {
        let before = raster.hash();
        session.begin(&raster, &mut roads, &blocks, g.tool, g.value, g.samples[0]);
        for &at in &g.samples[1..] {
            session.move_to(&raster, &mut roads, at);
        }
        let preview = session.preview().to_vec();
        // the preview is the gesture's pure function of the raster and all its inputs
        let pure = match g.tool {
            PaintTool::Brush { radius } => {
                brush_changes(&raster, &mut roads, radius, g.value, &g.samples)
            }
            PaintTool::Fill => {
                let mut out = Vec::new();
                fill_changes(
                    &raster,
                    &blocks,
                    g.samples[0],
                    g.value,
                    &mut ScanScratch::default(),
                    &mut out,
                );
                out
            }
            PaintTool::Stroke => stroke_changes(
                &raster,
                &blocks,
                g.samples[0],
                *g.samples.last().unwrap(),
                g.value,
            ),
        };
        assert_eq!(preview, pure, "gesture {index}");
        let written = session.commit(&mut raster);
        assert!(!session.is_active());
        assert_eq!(written, preview.len(), "gesture {index}");
        for c in &preview {
            assert_eq!(raster.get(c.texel), c.new);
        }
        let after = raster.hash();
        if written == 0 {
            assert_eq!(after, before, "gesture {index} changed nothing");
            continue;
        }
        steps += 1;
        // commit applied exactly the preview, in its order, with the values it overwrote
        assert_eq!(session.last_step(), Some(&preview[..]), "gesture {index}");
        assert_ne!(after, before);
        assert!(session.undo(&mut raster));
        assert_eq!(raster.hash(), before, "undo of gesture {index}");
        assert!(session.redo(&mut raster));
        assert_eq!(raster.hash(), after, "redo of gesture {index}");
        hashes.push(after);
    }
    // three gestures pressed on the middle junction change nothing; the rest are steps
    assert_eq!(steps, 17);
    assert_eq!(session.history(), (steps, 0));
    // every step back, then every step again, through the same hashes
    for want in hashes.iter().rev().skip(1) {
        assert!(session.undo(&mut raster));
        assert_eq!(raster.hash(), *want);
    }
    assert!(!session.undo(&mut raster));
    assert_eq!(raster.hash(), empty);
    assert_eq!(
        raster.chunks().count(),
        0,
        "an emptied raster holds no chunk"
    );
    for want in &hashes[1..] {
        assert!(session.redo(&mut raster));
        assert_eq!(raster.hash(), *want);
    }
    assert!(!session.redo(&mut raster));
}

#[test]
fn a_cancelled_gesture_changes_nothing_and_a_commit_clears_redo() {
    let built = grid_town().build();
    let blocks = built.refs();
    let mut roads = RoadbedLand::new(&built.roadbed);
    let mut raster = PaintRaster::new(world());
    let mut session = PaintSession::new();
    let value = land(LandUse::ResidentialLow);
    session.begin(
        &raster,
        &mut roads,
        &blocks,
        PaintTool::Fill,
        value,
        mm(200.3, 190.3),
    );
    assert!(!session.preview().is_empty());
    session.cancel();
    assert!(session.preview().is_empty());
    assert_eq!(session.commit(&mut raster), 0);
    assert_eq!(raster.chunks().count(), 0);
    // two steps, one taken back, then a new step: the redo history is gone
    for at in [(200.3, 190.3), (300.3, 190.3)] {
        session.begin(
            &raster,
            &mut roads,
            &blocks,
            PaintTool::Fill,
            value,
            mm(at.0, at.1),
        );
        assert!(session.commit(&mut raster) > 0);
    }
    assert!(session.undo(&mut raster));
    assert_eq!(session.history(), (1, 1));
    let brush = PaintTool::Brush { radius: 10_000 };
    session.begin(
        &raster,
        &mut roads,
        &blocks,
        brush,
        Paint::Park,
        mm(300.3, 270.3),
    );
    session.move_to(&raster, &mut roads, mm(310.3, 280.3));
    assert!(session.commit(&mut raster) > 0);
    assert_eq!(session.history(), (2, 0));
    // a new press cancels the gesture in progress
    session.begin(
        &raster,
        &mut roads,
        &blocks,
        PaintTool::Fill,
        value,
        mm(200.3, 270.3),
    );
    session.begin(
        &raster,
        &mut roads,
        &blocks,
        PaintTool::Stroke,
        value,
        mm(150.0, 190.0),
    );
    assert!(
        session.preview().is_empty(),
        "a stroke pressed on a street paints nothing"
    );
}

#[test]
fn a_brush_gesture_after_the_first_allocates_nothing_per_texel() {
    let built = grid_town().build();
    let mut roads = RoadbedLand::new(&built.roadbed);
    let raster = PaintRaster::new(world());
    let path = [
        mm(160.3, 160.3),
        mm(240.7, 220.1),
        mm(340.2, 300.9),
        mm(170.0, 300.0),
    ];
    let mut brush = Brush::new(40_000, Paint::Park);
    for &p in &path {
        brush.extend(&raster, &mut roads, p);
    }
    let first = brush.changes().to_vec();
    let (marks, sets) = (brush.buffer_marks(), brush.set_marks());
    brush.reset(40_000, Paint::Park);
    for &p in &path {
        brush.extend(&raster, &mut roads, p);
    }
    assert_eq!(brush.changes(), &first[..]);
    // every buffer the stamps and floods use kept its address and size, and the texel sets
    // took their chunks from the spares the first gesture left
    assert_eq!(brush.buffer_marks(), marks);
    assert_eq!(brush.set_marks(), sets);
}

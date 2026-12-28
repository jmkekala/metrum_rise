// SPDX-License-Identifier: GPL-3.0-or-later

//! The inner side of a curve zoned node to node (`PARCEL-74` round P74-B1, `docs/parcels.md`
//! section 3.6): a two-lane street on an arc between two cross streets on flat ground, its inner
//! side zoned with houses by one Block click. The integer overlay can leave a sliver hole where a
//! curb return's cut edge and two aprons' walls run in one line; it is the overlay's rounding,
//! not a hole, so the side is one block with its parcels. Round P74's sweep pinned the counts.

use super::curb_fixtures::{entries, loaded};
use super::*;
use crate::nodes::sim::core::street_scene::{add_street, blank_world};
use crate::nodes::sim::render::paint_mask::{ChunkParcels, parcels_in_chunk};
use crate::simulation::parcels::land_use::LandUse;
use godot::prelude::Vector2;

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);

// A street's centreline: an arc of radius `r` metres, `len` metres long, its middle at the
// origin and its centre at (0, -r).
struct Curve {
    r: f64,
    len: f64,
}

impl Curve {
    fn turning(r: f64, degrees: f64) -> Curve {
        Curve {
            r,
            len: r * degrees.to_radians(),
        }
    }

    // The centreline's point `s` metres along and the normal to its outer side there.
    fn at(&self, s: f64) -> ([f64; 2], [f64; 2]) {
        let a = (s - self.len / 2.0) / self.r;
        (
            [self.r * a.sin(), self.r * (a.cos() - 1.0)],
            [a.sin(), a.cos()],
        )
    }

    // The pointer 8 m off the centreline at its middle on the inner side, millimetres.
    fn inner_middle(&self) -> Point {
        let (p, n) = self.at(self.len / 2.0);
        let mm = |v: f64| (v * 1000.0).round() as i64;
        [mm(p[0] - n[0] * 8.0), mm(p[1] - n[1] * 8.0)]
    }

    // The curve between two cross streets through its ends, on a blank world with the stock.
    fn world(&self) -> SimCore {
        let mut core = blank_world(|_| {});
        crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::install_stock(&mut core);
        for s in [0.0, self.len] {
            let (p, n) = self.at(s);
            let at = |d: f64| Vector2::new((p[0] + n[0] * d) as f32, (p[1] + n[1] * d) as f32);
            add_street(&mut core, &[at(-25.0), at(70.0)]).expect("a cross street");
        }
        let count = (self.len / 15.0).ceil() as usize;
        let points: Vec<Vector2> = (0..=count)
            .map(|i| {
                let (p, _) = self.at(self.len * i as f64 / count as f64);
                Vector2::new(p[0] as f32, p[1] as f32)
            })
            .collect();
        add_street(&mut core, &points).expect("the street");
        core.adopt_book_and_seal_take();
        core.finalize_network_render_products();
        core
    }
}

// A Block click with houses at `at`: the press and the release there.
fn block_click(core: &mut SimCore, at: Point) -> Committed {
    let mut drag = ZoningDrag::default();
    let press = ZoningDrag::press(core, DragControl::Block, HOUSES, at).expect("a press");
    drag.begin(press);
    let committed = drag.commit(core, at);
    core.adopt_book_and_seal_take();
    committed
}

// The zoned blocks from nothing on the book's lines, the defects, the entries and their free
// parcels.
fn counts(core: &SimCore) -> (usize, usize, usize, u32) {
    let made = core.parcels.store().zoned_blocks(core.parcels.lines(), &[]);
    let entries = entries(&core.parcels);
    let free = entries.values().map(|entry| entry.cut.free).sum();
    (made.blocks.len(), made.defects.len(), entries.len(), free)
}

// The polygons the overlay draws over the chunks round the curve.
fn drawn(core: &SimCore) -> usize {
    let mut out = ChunkParcels::default();
    let mut polygons = 0;
    for x in -2..=1 {
        for z in -2..=1 {
            parcels_in_chunk(&core.parcels, [x, z], &mut out);
            polygons += out.starts.len();
        }
    }
    polygons
}

/// P74-B1, test 2: round P74's five hit cases (two with no block, three parted in two). One
/// Block click on the inner side writes one line that makes one block from nothing, no defect,
/// one entry with the pinned parcels, all drawn; a second click is refused as zoned.
#[test]
fn a_curves_inner_side_zoned_node_to_node_is_one_block() {
    for (r, turn, parcels) in [
        (60.0, 90.0, 2),
        (60.0, 172.0, 4),
        (70.0, 172.0, 5),
        (90.0, 172.0, 6),
        (110.0, 90.0, 4),
    ] {
        let curve = Curve::turning(r, turn);
        let mut core = curve.world();
        let at = curve.inner_middle();
        let click = block_click(&mut core, at);
        assert_eq!(
            (click.written, click.reason),
            (1, None),
            "r {r} turn {turn}"
        );
        assert_eq!(counts(&core), (1, 0, 1, parcels), "r {r} turn {turn}");
        assert_eq!(drawn(&core), parcels as usize, "r {r} turn {turn}");
        let again = block_click(&mut core, at);
        assert_eq!(
            (again.written, again.reason),
            (0, Some(words::BLOCK_ZONED)),
            "r {r} turn {turn}"
        );
    }
}

/// P74-B1, test 3: round P74's sweep, the inner side of curves of 40 to 120 m radius turning
/// 90, 135 and 172 degrees between two cross streets, zoned by one Block click: one block, no
/// defect, one entry and the free parcels of the design's table (section 22, "As built: round
/// P74-B1").
#[test]
fn inner_sides_of_curves_give_one_block_each() {
    // free parcels by radius (40 to 120 m), then by turn (90, 135, 172 degrees)
    const PARCELS: [[u32; 3]; 9] = [
        [0, 0, 0],
        [1, 1, 2],
        [2, 2, 4],
        [2, 3, 5],
        [2, 4, 5],
        [3, 5, 6],
        [3, 6, 7],
        [4, 6, 8],
        [6, 8, 9],
    ];
    let mut got = [[0; 3]; 9];
    for (row, r) in (4..=12).map(|k| f64::from(k) * 10.0).enumerate() {
        for (column, turn) in [90.0, 135.0, 172.0].into_iter().enumerate() {
            let curve = Curve::turning(r, turn);
            let mut core = curve.world();
            let click = block_click(&mut core, curve.inner_middle());
            assert_eq!(click.written, 1, "r {r} turn {turn}");
            let (blocks, defects, entries, free) = counts(&core);
            assert_eq!((blocks, defects, entries), (1, 0, 1), "r {r} turn {turn}");
            got[row][column] = free;
        }
    }
    assert_eq!(got, PARCELS);
}

/// P74-B1, test 4: round P74's case (a 60 m radius, 180 m long) zoned by a Block click: the
/// book saved and loaded (the lines restored and cut on load) is the live book.
#[test]
fn a_zoned_inner_side_is_the_same_after_a_load() {
    let curve = Curve {
        r: 60.0,
        len: 180.0,
    };
    let mut core = curve.world();
    assert_eq!(block_click(&mut core, curve.inner_middle()).written, 1);
    assert_eq!(counts(&core), (1, 0, 1, 3));
    let (zoned, again) = loaded(&core);
    assert_eq!(zoned, core.parcels.open_blocks().zoned());
    assert_eq!(again, entries(&core.parcels));
}

/// P74-B2, test 5 (`PARCEL-74` fix (ii)): with round P74-B1's fix (i) off (`read_every_hole`,
/// on the one worker that makes every block of the step), a Block click on a hit case whose
/// side gives a defect writes nothing: no line, no block, no entry, nothing on the undo stack,
/// the release says why, and a second click is refused the same way, not as zoned.
#[test]
fn a_line_step_that_makes_a_defect_is_refused() {
    use crate::simulation::parcels::blocks::read_every_hole;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .expect("a worker pool");
    let refused = pool.install(|| {
        let mut refused = Vec::new();
        for (r, turn) in [
            (60.0, 90.0),
            (60.0, 172.0),
            (70.0, 172.0),
            (90.0, 172.0),
            (110.0, 90.0),
        ] {
            let curve = Curve::turning(r, turn);
            let mut core = curve.world();
            read_every_hole(true);
            let state = |core: &SimCore| {
                let lines: Vec<_> = core.parcels.lines().iter().cloned().collect();
                (lines, core.parcels.open_blocks().zoned(), entries(&core.parcels))
            };
            let (before, depth) = (state(&core), core.undo_stack.len());
            let at = curve.inner_middle();
            let click = block_click(&mut core, at);
            if click.reason != Some(words::NOT_ZONABLE) {
                // a side the overlay parts in two: one line, no defect
                assert_eq!(click.written, 1, "r {r} turn {turn}");
                read_every_hole(false);
                continue;
            }
            refused.push((r, turn));
            assert_eq!(click.written, 0, "r {r} turn {turn}");
            assert_eq!(core.undo_stack.len(), depth, "r {r} turn {turn}");
            assert!(state(&core) == before, "r {r} turn {turn}: the book as before");
            assert_eq!(counts(&core), (0, 0, 0, 0), "r {r} turn {turn}");
            let again = block_click(&mut core, at);
            assert_eq!(
                (again.written, again.reason),
                (0, Some(words::NOT_ZONABLE)),
                "r {r} turn {turn}"
            );
            assert_eq!(core.undo_stack.len(), depth, "r {r} turn {turn}");
            read_every_hole(false);
        }
        refused
    });
    // round P74's two cases with no block; the three parted in two make no defect
    assert_eq!(refused, [(60.0, 172.0), (70.0, 172.0)]);
}

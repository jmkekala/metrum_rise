// SPDX-License-Identifier: GPL-3.0-or-later

//! The window rule of the maker of zoned blocks (`docs/parcels.md` section 20.32, "Amendment:
//! round SU2", round U2a): after every edit the standing open entries, kept by the window rule
//! alone, equal the blocks from nothing bit for bit (blocks, parted keys, defects); the work
//! follows the edit, not the background, the zoning's length or a row of zonings beside it
//! (round U4c); the result does not depend on the order of the lines, the worker count or the
//! order of the edit's boxes.

use super::super::super::frontage::{FrontageLines, LineValue};
use super::super::super::hash::mix;
use super::super::super::land_use::LandUse;
use super::super::curb::cells_of;
use super::super::large::LARGE_REACH_MM;
use super::super::loops::bounds_of;
use super::super::zoned::one_key_for_ties;
use super::super::{
    BlockStore, OpenBlocks, ZONED_EDIT_REACH_MM, ZonedCounters, ZonedEdit, ZonedWindow,
};
use super::*;
use std::collections::BTreeSet;

// A world of 4,096 m from the origin: cell lines at multiples of 512 m.
fn positive_world() -> WorldFrame {
    WorldFrame::new((0.0, 0.0), (4096.0, 4096.0))
}

// Metres to the lattice.
fn mm(points: &[(f64, f64)]) -> Vec<Point> {
    (points.iter())
        .map(|&(x, y)| [(x * 1000.0).round() as i64, (y * 1000.0).round() as i64])
        .collect()
}

fn store_of(graph: &mut RegionGraph, world: WorldFrame) -> BlockStore {
    finalize(graph);
    let mut roadbed = compiled(graph);
    let mut store = BlockStore::new(world);
    let rebuilt = roadbed.take_rebuilt_owners();
    store.note_rebuilt(graph, &rebuilt);
    store.update(graph, &roadbed);
    store
}

fn box_of(points: &[Point]) -> [i64; 4] {
    bounds_of(points)
}

// A town whose open entries are kept by the window rule only, checked after every edit
// against the blocks from nothing.
struct Book {
    l: Layout,
    world: WorldFrame,
    store: BlockStore,
    lines: FrontageLines,
    built: Vec<Vec<Point>>,
    open: OpenBlocks,
    // the graphs road edits replaced, for undo
    undone: Vec<RegionGraph>,
    edits: usize,
    last: ZonedCounters,
}

impl Book {
    fn new(mut l: Layout, world: WorldFrame) -> Book {
        let store = store_of(&mut l.graph, world);
        let mut book = Book {
            l,
            world,
            store,
            lines: FrontageLines::new(world),
            built: Vec::new(),
            open: OpenBlocks::new(world),
            undone: Vec::new(),
            edits: 0,
            last: ZonedCounters::default(),
        };
        book.apply(ZonedEdit::world());
        book
    }

    // The window rule's result for `edit` on the book as it stands.
    fn window(&self, edit: &ZonedEdit) -> ZonedWindow {
        let built = &self.built;
        let built_in = |b: [i64; 4]| -> Vec<Vec<Point>> {
            (built.iter())
                .filter(|p| super::super::large::meets(&box_of(p), b))
                .cloned()
                .collect()
        };
        self.store
            .zoned_window(&self.lines, &built_in, &self.open, edit)
    }

    fn apply(&mut self, edit: ZonedEdit) {
        let done = self.window(&edit);
        self.last = done.counters;
        self.open.apply(done);
        self.edits += 1;
        self.check();
    }

    // The open entries against the blocks from nothing, bit for bit.
    fn check(&self) {
        let want = self.store.zoned_blocks(&self.lines, &self.built);
        let got = self.open.zoned();
        let n = self.edits;
        assert_eq!(got.blocks.len(), want.blocks.len(), "blocks after edit {n}");
        for (index, (g, w)) in got.blocks.iter().zip(&want.blocks).enumerate() {
            assert_eq!(g, w, "block {index} after edit {n}");
        }
        assert_eq!(got.parted, want.parted, "parted keys after edit {n}");
        assert_eq!(got.defects, want.defects, "defects after edit {n}");
    }

    fn draw(&mut self, value: LineValue, points: &[(f64, f64)]) -> u64 {
        let points = mm(points);
        let b = box_of(&points);
        let id = self.lines.draw(value, points, None).expect("a valid line");
        self.apply(ZonedEdit {
            boxes: vec![b],
            ..ZonedEdit::default()
        });
        id
    }

    fn houses(&mut self, points: &[(f64, f64)]) -> u64 {
        self.draw(LineValue::Land(LandUse::ResidentialLow), points)
    }

    fn erase(&mut self, points: &[(f64, f64)]) -> u64 {
        self.draw(LineValue::Erase, points)
    }

    // Takes a line out again, as an undo of its stroke.
    fn undo_line(&mut self, id: u64) {
        let line = self.lines.remove(id).expect("a line");
        self.apply(ZonedEdit {
            boxes: vec![box_of(&line.points)],
            ..ZonedEdit::default()
        });
    }

    fn place(&mut self, polygon: Vec<Point>) {
        let b = box_of(&polygon);
        self.built.push(polygon);
        // the polygon's box as it is (rule PF1-a, round PF2), as the book gives it
        self.apply(ZonedEdit {
            built: vec![b],
            ..ZonedEdit::default()
        });
    }

    fn release(&mut self, index: usize) {
        let polygon = self.built.remove(index);
        self.apply(ZonedEdit {
            built: vec![box_of(&polygon)],
            ..ZonedEdit::default()
        });
    }

    // A road edit: the graph changes, the store holds the new curb, and the edit is every
    // world cell whose curb differs with the cells within the store's reach of it (more than
    // the store marks: never fewer).
    fn road(&mut self, change: impl FnOnce(&mut Layout)) {
        self.undone.push(self.l.graph.clone());
        change(&mut self.l);
        self.roads_changed();
    }

    fn undo_road(&mut self) {
        self.l.graph = self.undone.pop().expect("a road edit");
        self.roads_changed();
    }

    fn roads_changed(&mut self) {
        let store = store_of(&mut self.l.graph, self.world);
        let mut cells = BTreeSet::new();
        for x in 0..8 {
            for z in 0..8 {
                if store.held_curb((x, z)) != self.store.held_curb((x, z)) {
                    let r = super::super::large::cell_rectangle((x, z), &self.world);
                    cells.extend(cells_of(&self.world, r, LARGE_REACH_MM));
                }
            }
        }
        self.store = store;
        self.apply(ZonedEdit {
            cells: cells.into_iter().collect(),
            ..ZonedEdit::default()
        });
    }
}

fn street(from: (f32, f32), to: (f32, f32)) -> Layout {
    let mut l = Layout::new();
    l.node(0, from.0, from.1);
    l.node(1, to.0, to.1);
    l.road(0, 1);
    l
}

// A rectangle of built land, world metres.
fn lot(x: f64, z: f64, w: f64, d: f64) -> Vec<Point> {
    mm(&[(x, z), (x + w, z), (x + w, z + d), (x, z + d)])
}

#[test]
fn a_stroke_lengthens_takes_over_erases_under_and_joins_as_from_nothing() {
    let world = positive_world();
    let mut book = Book::new(street((100.0, 200.0), (2700.0, 200.0)), world);
    // under before and after: 300 m lengthened to 400 m
    book.houses(&[(300.0, 205.0), (600.0, 205.0)]);
    book.houses(&[(600.0, 205.0), (700.0, 205.0)]);
    assert_eq!(
        book.last.fall_back_cells, 0,
        "the common case reads no fall-back"
    );
    // a stroke takes it over the bound: 1,100 m
    book.houses(&[(700.0, 205.0), (1400.0, 205.0)]);
    assert!(book.open.zoned().parted.len() > 1);
    // an erase takes it under: 950 m
    book.erase(&[(1250.0, 205.0), (1400.0, 205.0)]);
    assert!(book.open.zoned().parted.is_empty());
    // a stroke joins two zonings under the bound into one over it
    book.houses(&[(1350.0, 205.0), (1650.0, 205.0)]);
    book.houses(&[(1240.0, 205.0), (1360.0, 205.0)]);
    assert!(!book.open.zoned().parted.is_empty());
    // the whole street: 2,500 m
    book.houses(&[(150.0, 205.0), (2650.0, 205.0)]);
    // an erase that splits it into two zonings over the bound, and its undo
    let e = book.erase(&[(1300.0, 205.0), (1350.0, 205.0)]);
    book.undo_line(e);
    // into one over and one under
    let e = book.erase(&[(2000.0, 205.0), (2050.0, 205.0)]);
    book.undo_line(e);
    // into two under
    book.erase(&[(1100.0, 205.0), (1150.0, 205.0)]);
    book.erase(&[(2100.0, 205.0), (2150.0, 205.0)]);
    book.erase(&[(500.0, 205.0), (550.0, 205.0)]);
    // the south side: a second zoning beside the first, across the road
    book.houses(&[(2600.0, 195.0), (200.0, 195.0)]);
}

#[test]
fn round_u2s_failing_street_is_made_as_from_nothing() {
    // three lines of 500 m on a street of 1.6 km, the third painted again: from nothing four
    // blocks parted at x = 512, 1,024 and 1,536 m
    let world = positive_world();
    let mut book = Book::new(street((100.0, 200.0), (1700.0, 200.0)), world);
    book.houses(&[(100.0, 205.0), (600.0, 205.0)]);
    book.houses(&[(600.0, 205.0), (1100.0, 205.0)]);
    book.houses(&[(1100.0, 205.0), (1600.0, 205.0)]);
    assert_eq!(book.open.zoned().parted.len(), 4);
    book.houses(&[(1100.0, 205.0), (1600.0, 205.0)]);
    assert_eq!(book.open.zoned().parted.len(), 4);
}

#[test]
fn a_road_edit_through_a_zoning_over_the_bound_and_its_undo_are_made_as_from_nothing() {
    let world = positive_world();
    // a side street through the middle parts 2,500 m in two zonings over the bound, and
    // 1,500 m in two under it
    for (far, zoned) in [(2700.0, 2650.0), (1700.0, 1650.0)] {
        let middle = (100.0 + far) / 2.0;
        let mut l = Layout::new();
        l.node(0, 100.0, 200.0);
        l.node(1, middle, 200.0);
        l.node(2, far, 200.0);
        l.road(0, 1);
        l.road(1, 2);
        let mut book = Book::new(l, world);
        book.houses(&[(150.0, 205.0), (zoned, 205.0)]);
        let before = book.open.zoned();
        book.road(|l| {
            l.node(3, middle, 900.0);
            l.road(1, 3);
        });
        assert_ne!(book.open.zoned(), before);
        book.undo_road();
        assert_eq!(
            book.open.zoned(),
            before,
            "the undo gives the book as it was"
        );
    }
}

#[test]
fn built_land_placed_and_released_in_a_window_is_made_as_from_nothing() {
    let world = positive_world();
    let mut book = Book::new(street((100.0, 200.0), (2700.0, 200.0)), world);
    // on a zoning under the bound
    book.houses(&[(300.0, 205.0), (700.0, 205.0)]);
    book.place(lot(400.0, 215.0, 20.0, 30.0));
    // beyond zoned curb: its own land, and a block of its own
    book.place(lot(900.0, 215.0, 20.0, 30.0));
    // a zoning over the bound with built land in the window round an edit
    book.houses(&[(700.0, 205.0), (2000.0, 205.0)]);
    book.place(lot(1500.0, 215.0, 25.0, 30.0));
    book.houses(&[(2000.0, 205.0), (2300.0, 205.0)]);
    book.erase(&[(880.0, 205.0), (950.0, 205.0)]);
    book.release(2);
    book.release(1);
    book.release(0);
}

#[test]
fn two_blocks_with_equal_keys_are_ranked_as_from_nothing() {
    // every whole block's base key made one: the tie ranks run on every edit
    one_key_for_ties(true);
    let world = positive_world();
    let mut book = Book::new(street((100.0, 200.0), (2700.0, 200.0)), world);
    let a = book.houses(&[(300.0, 205.0), (500.0, 205.0)]);
    book.houses(&[(900.0, 205.0), (1100.0, 205.0)]);
    book.houses(&[(1500.0, 205.0), (1700.0, 205.0)]);
    book.houses(&[(2500.0, 195.0), (2300.0, 195.0)]);
    let keys: Vec<u64> = book
        .open
        .zoned()
        .blocks
        .iter()
        .map(|b| b.input.key)
        .collect();
    assert_eq!(keys.len(), 4);
    assert!(
        keys.contains(&0x7E57_B10C),
        "the first by smallest vertex keeps the key"
    );
    assert!(keys.contains(&mix(0x7E57_B10C ^ mix(0x2B10C + 3))));
    // the first taken out: every other rank moves, far from the edit
    book.undo_line(a);
    book.houses(&[(150.0, 205.0), (250.0, 205.0)]);
    book.erase(&[(950.0, 205.0), (1000.0, 205.0)]);
    one_key_for_ties(false);
}

// A seeded generator, the same every run: xorshift64.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn metres(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (self.below(((hi - lo) * 10.0) as u64 + 1) as f64) / 10.0
    }
}

// The sequence's town: a long street with nodes every 300 m and a second street north of it,
// joined by two cross streets; zonings on it come out under and over the bound.
fn sequence_town() -> Layout {
    let mut l = Layout::new();
    for i in 0..9u32 {
        l.node(i, 100.0 + 300.0 * i as f32, 200.0);
    }
    for i in 0..8u32 {
        l.road(i, i + 1);
    }
    l.node(9, 700.0, 900.0);
    l.node(10, 2200.0, 900.0);
    l.road(9, 10);
    l.road(2, 9);
    l.road(7, 10);
    l
}

// The street sides of the sequence's town: a curb's line 5 m off the centre line, from, to.
const SIDES: [((f64, f64), (f64, f64)); 6] = [
    ((100.0, 205.0), (2500.0, 205.0)),
    ((2500.0, 195.0), (100.0, 195.0)),
    ((700.0, 905.0), (2200.0, 905.0)),
    ((2200.0, 895.0), (700.0, 895.0)),
    ((705.0, 300.0), (705.0, 800.0)),
    ((2195.0, 800.0), (2195.0, 300.0)),
];

// One step of the sequence.
fn sequence_step(book: &mut Book, rng: &mut Seeded, drawn: &mut Vec<u64>, crossing: &mut bool) {
    match rng.below(20) {
        0..=8 => {
            // a stroke of houses or shops along one side
            let ((x0, z0), (x1, z1)) = SIDES[rng.below(SIDES.len() as u64) as usize];
            let (a, b) = (rng.metres(0.0, 1.0), rng.metres(0.0, 1.0));
            let (a, b) = (a.min(b), a.max(b).max(a.min(b) + 0.05));
            let at = |t: f64| (x0 + (x1 - x0) * t, z0 + (z1 - z0) * t);
            let value = if rng.below(4) == 0 {
                LineValue::Land(LandUse::CommercialLow)
            } else {
                LineValue::Land(LandUse::ResidentialLow)
            };
            drawn.push(book.draw(value, &[at(a), at(b)]));
        }
        9..=11 => {
            let ((x0, z0), (x1, z1)) = SIDES[rng.below(SIDES.len() as u64) as usize];
            let a = rng.metres(0.0, 0.95);
            let b = a + rng.metres(0.01, 0.05);
            let at = |t: f64| (x0 + (x1 - x0) * t, z0 + (z1 - z0) * t);
            drawn.push(book.erase(&[at(a), at(b)]));
        }
        12..=14 => {
            if let Some(id) = drawn.pop() {
                book.undo_line(id);
            }
        }
        15..=16 => {
            if *crossing {
                book.undo_road();
            } else {
                book.road(|l| {
                    l.node(11, 1600.0, 600.0);
                    l.road(5, 11);
                });
            }
            *crossing = !*crossing;
        }
        17..=18 => {
            let (x, z) = (rng.metres(150.0, 2400.0), rng.metres(215.0, 240.0));
            book.place(lot(x, z, 18.0, 22.0));
        }
        _ => {
            if !book.built.is_empty() {
                let index = rng.below(book.built.len() as u64) as usize;
                book.release(index);
            }
        }
    }
}

fn run_sequence(steps: usize) {
    let mut book = Book::new(sequence_town(), positive_world());
    let mut rng = Seeded(0x5EED_0C1A_2026_1211);
    let (mut drawn, mut crossing) = (Vec::new(), false);
    let (mut over, mut under) = (0, 0);
    for _ in 0..steps {
        sequence_step(&mut book, &mut rng, &mut drawn, &mut crossing);
        if book.open.zoned().parted.is_empty() {
            under += 1;
        } else {
            over += 1;
        }
    }
    // the sequence reads both kinds of zoning
    assert!(
        over > steps / 10 && under > steps / 10,
        "{over} over, {under} under"
    );
}

#[test]
fn a_fixed_sequence_of_200_edits_keeps_the_book_from_nothing() {
    run_sequence(200);
}

// The locality check's town: a street with a zoning over the bound and one under it, and
// `n` zoned streets of background more than five cells away.
fn background_town(n: usize) -> (Book, ZonedCounters, ZonedCounters) {
    let mut l = Layout::new();
    l.node(0, 100.0, 200.0);
    l.node(1, 3700.0, 200.0);
    l.road(0, 1);
    let mut far = Vec::new();
    for k in 0..n {
        let (x, z) = (
            200.0 + 230.0 * (k % 16) as f32,
            3300.0 + 200.0 * (k / 16) as f32,
        );
        let id = 2 + 2 * k as u32;
        l.node(id, x, z);
        l.node(id + 1, x + 180.0, z);
        l.road(id, id + 1);
        far.push(((x + 10.0) as f64, (z + 5.0) as f64));
    }
    let mut book = Book::new(l, positive_world());
    for &(x, z) in &far {
        book.houses(&[(x, z), (x + 160.0, z)]);
    }
    book.houses(&[(150.0, 205.0), (1400.0, 205.0)]);
    book.houses(&[(3650.0, 195.0), (3250.0, 195.0)]);
    // the edits whose work is counted: one on each zoning, the second more than a cell from
    // the first's parted blocks
    book.houses(&[(1300.0, 205.0), (1500.0, 205.0)]);
    let over = book.last;
    book.houses(&[(3450.0, 195.0), (3200.0, 195.0)]);
    let under = book.last;
    (book, over, under)
}

#[test]
fn the_work_of_an_edit_follows_the_edit_not_the_background() {
    let work = |c: ZonedCounters| {
        (
            c.cells_read,
            c.curb_edges,
            c.shapes,
            c.overlay_vertices,
            c.made,
            c.window_cells,
        )
    };
    let mut seen = Vec::new();
    for n in [1, 4, 16] {
        let (book, over, under) = background_town(n);
        assert!(over.fall_back_cells > 0 && under.fall_back_cells == 0);
        assert!(book.open.len() >= n + 2);
        seen.push((work(over), work(under)));
    }
    assert_eq!(seen[0], seen[1], "1x and 4x background");
    assert_eq!(seen[0], seen[2], "1x and 16x background");
}

// Round U4b's town on a world of 8,192 m: a street of `length` metres from x = 100 m along
// z = 200 m, its north side zoned whole when `over` (over the bound, parted in every cell),
// else on its first 300 m only (under the bound), and, when `row`, its south side zoned 100 m
// in every 300 m (each zoning under the bound, in a cell that lists a parted block of the
// north side); `n` zoned streets of background more than ten cells north. The counters of two
// strokes: the north side's first 100 m painted again, and (with the row) the south side's
// first zoning lengthened by 30 m.
fn chain_town(length: f64, over: bool, row: bool, n: usize) -> (ZonedCounters, ZonedCounters) {
    let world = WorldFrame::new((0.0, 0.0), (8192.0, 8192.0));
    let end = 100.0 + length;
    let mut l = street((100.0, 200.0), (end as f32, 200.0));
    let mut far = Vec::new();
    for k in 0..n {
        let (x, z) = (200.0 + 230.0 * k as f32, 6200.0);
        let id = 2 + 2 * k as u32;
        l.node(id, x, z);
        l.node(id + 1, x + 180.0, z);
        l.road(id, id + 1);
        far.push(((x + 10.0) as f64, (z + 5.0) as f64));
    }
    let mut book = Book::new(l, world);
    for &(x, z) in &far {
        book.houses(&[(x, z), (x + 160.0, z)]);
    }
    book.houses(&[(150.0, 205.0), (if over { end - 50.0 } else { 450.0 }, 205.0)]);
    let mut x = 200.0;
    while row && x + 100.0 < end - 50.0 {
        book.houses(&[(x + 100.0, 195.0), (x, 195.0)]);
        x += 300.0;
    }
    book.houses(&[(150.0, 205.0), (250.0, 205.0)]);
    let north = book.last;
    if row {
        book.houses(&[(330.0, 195.0), (290.0, 195.0)]);
    }
    (north, book.last)
}

/// Round U4c's locality (`docs/parcels.md` section 20.32, "As built: round U4c"; round U4b's
/// counter-case (a), mended): the work of a stroke on a zoning under the bound, on one over
/// it, of the same stroke with a row of zonings under the bound beside it, and of a stroke on
/// a zoning of the row, each in counts, is the same on a street of 4 km and of 7 km and beside
/// 1, 4 and 16 zoned streets of background. Before the scope was narrowed the third was a
/// window of 65 cells on 4 km and 95 on 7 km (33 and 51 of them `Q`).
#[test]
fn the_work_of_a_stroke_follows_neither_the_zonings_length_nor_a_row_beside_it() {
    let work = |c: ZonedCounters| {
        (
            (c.window_cells, c.fall_back_cells, c.cells_read, c.in_scope),
            (c.curb_edges, c.shapes, c.overlay_vertices, c.made),
        )
    };
    for (over, row) in [(false, false), (true, false), (true, true)] {
        let seen: Vec<_> = [(4000.0, 1), (7000.0, 1), (7000.0, 4), (7000.0, 16)]
            .map(|(length, n)| chain_town(length, over, row, n))
            .map(|(north, south)| (work(north), work(south)))
            .into();
        for other in &seen[1..] {
            assert_eq!(
                seen[0], *other,
                "over {over}, row {row}: 4 km at 1x against 7 km at 1x, 4x and 16x"
            );
        }
        let (north, under) = seen[0];
        // the fall-back is read on the zoning over the bound and only there
        assert_eq!(north.0.1 > 0, over, "the fall-back's scope: {north:?}");
        let over = north;
        if row {
            // the window holds the stroke's cells and `Q` about them, not the street
            assert_eq!(over.0, (36, 15, 21, 5), "with the row");
            assert!(under.0.0 <= over.0.0, "the row's stroke: {under:?}");
        }
    }
}

// Round U4c's town for the sequence, on the world of 4,096 m: a street along z = 500 m (its
// north apron crosses the cell line z = 512 m) and one along z = 700 m, both from x = 100 to
// 3,700 m with a node every 300 m, so that zonings cross the cell lines at every 512 m of x.
fn rows_town() -> Layout {
    let mut l = Layout::new();
    for (first, z) in [(0u32, 500.0), (13, 700.0)] {
        for i in 0..13u32 {
            l.node(first + i, 100.0 + 300.0 * i as f32, z);
        }
        for i in 0..12u32 {
            l.road(first + i, first + i + 1);
        }
    }
    l
}

// The street sides of the rows' town, each a curb's line 5 m off its centre line from x = 150
// to 3,650 m: the first street's north side (the zoning over the bound) and south side, the
// second street's south and north sides (the rows).
const ROW_SIDES: [f64; 4] = [505.0, 495.0, 695.0, 705.0];

// A stretch of side `side` from x = `from` to `to` metres, in the side's direction.
fn row_stretch(side: usize, from: f64, to: f64) -> [(f64, f64); 2] {
    let z = ROW_SIDES[side];
    if matches!(side, 0 | 3) {
        [(from, z), (to, z)]
    } else {
        [(to, z), (from, z)]
    }
}

// One step of the rows' sequence.
fn rows_step(book: &mut Book, rng: &mut Seeded, drawn: &mut Vec<u64>, crossing: &mut bool) {
    match rng.below(20) {
        0..=5 => {
            // a stroke: long on the first side, a row's length on the others
            let side = rng.below(4) as usize;
            let from = rng.metres(150.0, 3400.0);
            let length = if side == 0 {
                rng.metres(50.0, 1500.0)
            } else {
                rng.metres(30.0, 150.0)
            };
            let value = if rng.below(4) == 0 {
                LineValue::Land(LandUse::CommercialLow)
            } else {
                LineValue::Land(LandUse::ResidentialLow)
            };
            let to = (from + length).min(3650.0);
            drawn.push(book.draw(value, &row_stretch(side, from, to)));
        }
        6..=8 => {
            // a short erase on any side
            let side = rng.below(4) as usize;
            let from = rng.metres(150.0, 3500.0);
            let to = from + rng.metres(20.0, 150.0);
            drawn.push(book.erase(&row_stretch(side, from, to)));
        }
        9 => {
            // an erase that takes the first side's zoning under the bound: two rests under it
            let (from, to) = (rng.metres(900.0, 1100.0), rng.metres(2700.0, 2900.0));
            drawn.push(book.erase(&row_stretch(0, from, to)));
        }
        10 => {
            // and back: the first side zoned whole again
            drawn.push(book.draw(
                LineValue::Land(LandUse::ResidentialLow),
                &row_stretch(0, 150.0, 3650.0),
            ));
        }
        11..=13 => {
            if let Some(id) = drawn.pop() {
                book.undo_line(id);
            }
        }
        14..=15 => {
            // a side street north from the first street through its zoning, and its undo
            if *crossing {
                book.undo_road();
            } else {
                book.road(|l| {
                    l.node(26, 1600.0, 600.0);
                    l.road(5, 26);
                });
            }
            *crossing = !*crossing;
        }
        16..=18 => {
            // built land in the first street's north apron or the second's
            let x = rng.metres(150.0, 3600.0);
            let z = if rng.below(2) == 0 {
                rng.metres(515.0, 540.0)
            } else {
                rng.metres(715.0, 740.0)
            };
            book.place(lot(x, z, 18.0, 22.0));
        }
        _ => {
            if !book.built.is_empty() {
                let index = rng.below(book.built.len() as u64) as usize;
                book.release(index);
            }
        }
    }
}

/// Round U4c's proof by test of the narrowed scope (section 20.32, "As built: round U4c"): a
/// zoning over the bound on a street of 3.6 km with rows of zonings under the bound on the
/// three sides beside it, across the cell lines of both axes; xorshift64 from
/// `0x5EED_0C1A_2026_1212`: 240 strokes, erases (some take the zoning under the bound, a
/// stroke takes it back), undos, a side street through the zoning and its undo, built land
/// placed and released. After every edit the standing entries equal the book from nothing, bit
/// for bit (`Book::apply`).
#[test]
fn a_fixed_sequence_of_240_edits_beside_rows_keeps_the_book_from_nothing() {
    let mut book = Book::new(rows_town(), positive_world());
    book.houses(&row_stretch(0, 150.0, 3650.0));
    for side in 1..4 {
        let mut x = 200.0 + 100.0 * side as f64;
        while x + 100.0 < 3650.0 {
            book.houses(&row_stretch(side, x, x + 100.0));
            x += 300.0;
        }
    }
    assert!(book.open.zoned().parted.len() > 6, "the first side is over the bound");
    let mut rng = Seeded(0x5EED_0C1A_2026_1212);
    let (mut drawn, mut crossing) = (Vec::new(), false);
    let (mut over, mut under, mut flips) = (0, 0, 0);
    let mut was_over = true;
    for _ in 0..240 {
        rows_step(&mut book, &mut rng, &mut drawn, &mut crossing);
        let is_over = !book.open.zoned().parted.is_empty();
        flips += usize::from(is_over != was_over);
        was_over = is_over;
        if is_over {
            over += 1;
        } else {
            under += 1;
        }
    }
    // the sequence reads the zoning over the bound, under it, and the way between
    assert!(over > 24 && under > 0 && flips >= 2, "{over} over, {under} under, {flips} flips");
}

#[test]
fn the_window_does_not_hang_on_line_order_workers_or_the_order_of_the_edit() {
    let world = positive_world();
    let mut book = Book::new(sequence_town(), world);
    book.houses(&[(100.0, 205.0), (1300.0, 205.0)]);
    book.houses(&[(2500.0, 195.0), (1000.0, 195.0)]);
    book.houses(&[(705.0, 300.0), (705.0, 800.0)]);
    // an edit of two strokes at once, on both zonings
    let strokes = [
        mm(&[(1300.0, 205.0), (1500.0, 205.0)]),
        mm(&[(1000.0, 195.0), (800.0, 195.0)]),
    ];
    for s in &strokes {
        book.lines
            .draw(LineValue::Land(LandUse::ResidentialLow), s.clone(), None)
            .expect("a valid line");
    }
    let edit = ZonedEdit {
        boxes: strokes.iter().map(|s| box_of(s)).collect(),
        ..ZonedEdit::default()
    };
    let done = book.window(&edit);
    // the edit's boxes the other way round
    let mut turned = edit.clone();
    turned.boxes.reverse();
    assert_eq!(book.window(&turned), done);
    // the lines put in in the opposite order, under their own ids
    let mut reversed = FrontageLines::with_counter(world, book.lines.next_id());
    for line in book.lines.iter().collect::<Vec<_>>().into_iter().rev() {
        reversed.restore(line.clone()).expect("restored");
    }
    let lines = std::mem::replace(&mut book.lines, reversed);
    assert_eq!(book.window(&edit), done);
    book.lines = lines;
    for workers in [1, 8] {
        let pool =
            (rayon::ThreadPoolBuilder::new().num_threads(workers).build()).expect("a worker pool");
        assert_eq!(pool.install(|| book.window(&edit)), done, "{workers}");
    }
    book.open.apply(done);
    book.check();
}

#[test]
fn no_zoned_shape_reaches_farther_than_the_edits_reach() {
    // every line of the sequence's town taken out in turn: the shapes that differ lie within
    // its box grown by `G`
    let world = positive_world();
    let mut l = sequence_town();
    let store = store_of(&mut l.graph, world);
    let mut lines = FrontageLines::new(world);
    let mut rng = Seeded(0x6EED);
    for _ in 0..24 {
        let ((x0, z0), (x1, z1)) = SIDES[rng.below(SIDES.len() as u64) as usize];
        let (a, b) = (rng.metres(0.0, 1.0), rng.metres(0.0, 1.0));
        let (a, b) = (a.min(b), a.max(b).max(a.min(b) + 0.05));
        let at = |t: f64| (x0 + (x1 - x0) * t, z0 + (z1 - z0) * t);
        lines
            .draw(
                LineValue::Land(LandUse::ResidentialLow),
                mm(&[at(a), at(b)]),
                None,
            )
            .expect("a valid line");
    }
    let (most, past_g) = store.zoned_reach_check(&lines, &[], 1);
    // the case the edges' boxes are for is seen here: a piece's shape runs its whole edge
    assert!(most > ZONED_EDIT_REACH_MM && past_g > 0, "{most} {past_g}");
}

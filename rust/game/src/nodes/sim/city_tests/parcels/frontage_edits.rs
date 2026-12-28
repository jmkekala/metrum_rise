// SPDX-License-Identifier: GPL-3.0-or-later

//! Matching through road edits (bar F1-6, `docs/parcels.md` section 20.2): lines held beside the
//! roads of a small town while the game's own road edit paths change them; after each edit the
//! zoned pieces are what section 20.2 says, every zoned block cuts cleanly, and no edit wrote a
//! line. Also the cost of matching a line by counters (bar F1-8).

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{add_street, blank_world};
use crate::simulation::network::graph::RoadParking;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::parcels::frontage::lines::{FrontageLines, LineValue};
use crate::simulation::parcels::frontage::matching::{MatchCounters, blocks_of_line, match_block};
use crate::simulation::parcels::frontage::tests::{Tally, curb_points, cut_and_check};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::{Block, Point};
use godot::prelude::Vector2;

const HOUSES: LineValue = LineValue::Land(LandUse::ResidentialLow);
const SHOPS: LineValue = LineValue::Land(LandUse::CommercialLow);

// The book adopts the edit, as a frame does: the commit's job first, outside the pools.
fn settle(core: &mut SimCore) {
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    assert!(core.parcels.is_current());
}

fn street(core: &mut SimCore, from: (f32, f32), to: (f32, f32)) {
    add_street(
        core,
        &[Vector2::new(from.0, from.1), Vector2::new(to.0, to.1)],
    )
    .unwrap();
    settle(core);
}

// One closed block in a blank 512 m world: streets at z = -100 and 100 from x = -120 to 120,
// and at x = -120 and 120 between them. The block's curbs are 5 m inside: x from -115 to 115,
// z from -95 to 95.
fn square() -> SimCore {
    let mut core = blank_world(|_| {});
    street(&mut core, (-120.0, -100.0), (120.0, -100.0));
    street(&mut core, (120.0, -100.0), (120.0, 100.0));
    street(&mut core, (120.0, 100.0), (-120.0, 100.0));
    street(&mut core, (-120.0, 100.0), (-120.0, -100.0));
    core.benchmark_mode = false;
    core
}

// The road between the nodes nearest `a` and `b`.
fn road(core: &SimCore, a: (f32, f32), b: (f32, f32)) -> usize {
    let g = &core.region_graph;
    let near = |p: (f32, f32)| {
        (0..g.node_count() as u32)
            .filter(|&n| !g.node_adjacency(n).is_empty())
            .min_by(|&x, &y| {
                let d = |n: u32| (g.node(n).pos.x - p.0).hypot(g.node(n).pos.z - p.1);
                d(x).total_cmp(&d(y))
            })
            .unwrap()
    };
    let (a, b) = (near(a), near(b));
    (0..g.edge_count())
        .find(|&e| {
            let edge = g.edge(e);
            !edge.deleted
                && [
                    g.get_valid_node(edge.start_node),
                    g.get_valid_node(edge.end_node),
                ]
                .iter()
                .all(|n| *n == a || *n == b)
        })
        .expect("a road between the nodes")
}

// Every zoned piece of every block of the book's store, as its ends on the curb in world
// millimetres (where the curb split puts them) and its value, ascending; every zoned block cut
// and checked.
fn zoned_world(core: &SimCore, lines: &FrontageLines) -> Vec<(Point, Point, LineValue)> {
    let blocks = core.parcels.store().road_blocks().blocks;
    let mut out = Vec::new();
    let mut t = Tally::default();
    for block in &blocks {
        let normal = Block::new(&block.input).unwrap();
        let z = match_block(block, &normal, lines, &mut MatchCounters::default());
        for (side, pieces) in z.sides.iter().enumerate() {
            for piece in pieces {
                let points = curb_points(block, side, piece.start, piece.end);
                out.push((points[0], points[points.len() - 1], piece.value));
            }
        }
        if z.has_land_use() {
            cut_and_check(block, &z, &mut t);
        }
    }
    assert_eq!(t.faults(), 0, "{}", t.line());
    out.sort_unstable();
    out
}

fn houses_x(zoned: &[(Point, Point, LineValue)]) -> Vec<(i64, i64)> {
    (zoned.iter())
        .filter(|z| z.2 == HOUSES)
        .map(|z| (z.0[0], z.1[0]))
        .collect()
}

// Bar F1-6. The lines: houses along the south curb from x = -60 to 60 m, shops along the east
// curb from z = -60 to 60 m.
#[test]
fn the_zoning_follows_the_game_s_road_edits() {
    let mut core = square();
    let mut lines = FrontageLines::new(*core.parcels.world());
    lines
        .draw(HOUSES, vec![[-60_000, -95_000], [60_000, -95_000]], None)
        .unwrap();
    lines
        .draw(SHOPS, vec![[115_000, -60_000], [115_000, 60_000]], None)
        .unwrap();
    let hash = lines.hash();
    let first = zoned_world(&core, &lines);
    eprintln!("F1_EDITS the square: {first:?}");
    assert_eq!(houses_x(&first), vec![(-60_000, 60_000)]);
    let step = |name: &str, core: &mut SimCore, edit: &dyn Fn(&mut SimCore)| {
        edit(core);
        let now = zoned_world(core, &lines);
        eprintln!("F1_EDITS {name}: {now:?}");
        assert_eq!(lines.hash(), hash, "{name}: no road edit writes a line");
        now
    };
    // a road split by a street on its other side: unchanged
    let outside = step("a street south of the south road", &mut core, &|core| {
        street(core, (0.0, -100.0), (0.0, -160.0))
    });
    assert_eq!(outside, first);
    let undone = step("its undo", &mut core, &|core| {
        assert!(core.undo_action_internal());
        settle(core);
    });
    assert_eq!(undone, first);
    // a new street into the zoned side: the stretch is cut, each side keeps its part
    let into = step(
        "a street into the block from the south road",
        &mut core,
        &|core| street(core, (0.0, -100.0), (0.0, -40.0)),
    );
    let parts = houses_x(&into);
    assert_eq!(parts.len(), 2, "{parts:?}");
    assert_eq!((parts[0].0, parts[1].1), (-60_000, 60_000));
    assert!(parts[0].1 < -5_000 && parts[1].0 > 5_000, "{parts:?}");
    // its undo dissolves the node it made: the zoning comes back
    let merged = step("its undo", &mut core, &|core| {
        assert!(core.undo_action_internal());
        settle(core);
    });
    assert_eq!(merged, first);
    // the south road removed: its stretch zones nothing; drawn again the other way, and then
    // the same way, the zoning comes back
    let south = road(&core, (-120.0, -100.0), (120.0, -100.0));
    let removed = step("the south road removed", &mut core, &|core| {
        assert!(core.bulldoze_road_edge_for_test(south));
        settle(core);
    });
    assert_eq!(houses_x(&removed), vec![]);
    let reversed = step(
        "the south road drawn again from the east",
        &mut core,
        &|core| street(core, (120.0, -100.0), (-120.0, -100.0)),
    );
    assert_eq!(reversed, first);
    let south = road(&core, (-120.0, -100.0), (120.0, -100.0));
    step("the south road removed again", &mut core, &|core| {
        assert!(core.bulldoze_road_edge_for_test(south));
        settle(core);
    });
    let again = step(
        "the south road drawn again from the west",
        &mut core,
        &|core| street(core, (-120.0, -100.0), (120.0, -100.0)),
    );
    assert_eq!(again, first);
    // an in-place edit: the south road widened to two lanes each way moves its curb 3.5 m
    // into the block, within the tolerance: still zoned, its ends where the line's are
    let south = road(&core, (-120.0, -100.0), (120.0, -100.0));
    let wide = step("the south road widened", &mut core, &|core| {
        let attributes = RoadAttributes::of_edge(core.region_graph.edge(south));
        assert!(core.set_edge_cross_section_internal(
            south as i32,
            2,
            2,
            None,
            RoadParking::NONE,
            attributes,
        ));
        settle(core);
    });
    let parts = houses_x(&wide);
    assert_eq!(parts, vec![(-60_000, 60_000)]);
    let back = step("narrowed again", &mut core, &|core| {
        let attributes = RoadAttributes::of_edge(core.region_graph.edge(south));
        assert!(core.set_edge_cross_section_internal(
            south as i32,
            1,
            1,
            None,
            RoadParking::NONE,
            attributes,
        ));
        settle(core);
    });
    assert_eq!(back, first);
}

// Bar F1-8: the blocks a line can zone are read from the world cells its box (grown by the
// tolerance) touches, and no other; the line is matched against those blocks alone.
#[test]
fn a_line_reads_the_blocks_of_its_cells_only() {
    let core = square();
    let mut lines = FrontageLines::new(*core.parcels.world());
    let id = lines
        .draw(HOUSES, vec![[-60_000, -95_000], [60_000, -95_000]], None)
        .unwrap();
    let line = lines.get(id).unwrap().clone();
    let mut keys = Vec::new();
    let mut counters = MatchCounters::default();
    blocks_of_line(
        &lines,
        &line,
        core.parcels.store(),
        &mut keys,
        &mut counters,
    );
    let world = core.parcels.world();
    let (lo, hi) = (
        world.cell_of([-64_000, -99_000]),
        world.cell_of([64_000, -91_000]),
    );
    let cells = ((hi.0 - lo.0 + 1) * (hi.1 - lo.1 + 1)) as u64;
    assert_eq!(counters.cells, cells);
    assert!(!keys.is_empty() && keys.len() as u64 <= counters.block_keys);
    let store = core.parcels.store();
    let zoned: Vec<u64> = (keys.iter())
        .filter(|&&k| {
            let block = store.block(k).unwrap();
            let normal = Block::new(&block.input).unwrap();
            match_block(block, &normal, &lines, &mut counters).has_land_use()
        })
        .copied()
        .collect();
    assert_eq!(zoned.len(), 1);
    assert_eq!(counters.blocks, keys.len() as u64);
}

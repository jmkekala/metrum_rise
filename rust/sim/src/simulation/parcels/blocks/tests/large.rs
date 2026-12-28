// SPDX-License-Identifier: GPL-3.0-or-later

//! Large land on hand-made layouts: the worked examples of `docs/parcels.md` section 3.5 by
//! coordinates, and the layouts of the build plan's row B2.

use super::super::super::geom::{Place, point_in_polygon};
use super::super::keys::{anchor, fold, large_block_key, line_key};
use super::*;
use crate::simulation::network::roadbed::fixtures::{converted_ring, footpath_fixtures};
use crate::simulation::network::types::{EdgeClass, TransitFlags};

// A world of 4,096 m from the origin: cell `(i, j)` is the square from `(512 i, 512 j)`, and
// world line `k` of an axis lies at `512 k`.
fn positive_world() -> WorldFrame {
    WorldFrame::new((0.0, 0.0), (4096.0, 4096.0))
}

// Metres to the lattice.
fn mm(points: &[(f64, f64)]) -> Vec<Point> {
    points
        .iter()
        .map(|&(x, y)| [(x * 1000.0).round() as i64, (y * 1000.0).round() as i64])
        .collect()
}

// The key a block of large land must have: from its cell and its sides' keys, no tie.
fn large_key(block: &RoadBlock) -> u64 {
    let BlockLand::Large { cell } = block.land else {
        panic!("large land");
    };
    let mut keys: Vec<u64> = block
        .input
        .sides
        .iter()
        .flat_map(|s| [s.start_key, s.end_key])
        .collect();
    large_block_key(cell, fold(&mut keys), 0)
}

fn sides(block: &RoadBlock) -> Vec<(u64, u64)> {
    assert!(block.input.sides.iter().all(|s| !s.dead_end));
    block
        .input
        .sides
        .iter()
        .map(|s| (s.start_key, s.end_key))
        .collect()
}

fn lone_road(from: (f32, f32), to: &[(f32, f32)]) -> Layout {
    let mut l = Layout::new();
    l.node(0, from.0, from.1);
    for (index, &(x, z)) in to.iter().enumerate() {
        l.node(index as u32 + 1, x, z);
        l.road(index as u32, index as u32 + 1);
    }
    l
}

#[test]
fn a_lone_road_has_a_block_on_each_side_and_none_round_its_ends() {
    // section 3.5, example 1
    let blocks = lone_road((100.0, 200.0), &[(400.0, 200.0)]).blocks_in(&positive_world());
    assert_eq!(causes(&blocks), []);
    assert_eq!(blocks.blocks.len(), 2);
    let (south, north) = (&blocks.blocks[0], &blocks.blocks[1]);
    for block in [south, north] {
        assert_eq!(block.land, BlockLand::Large { cell: (0, 0) });
        assert_eq!(block.origin, [0, 0]);
        assert_eq!(block.input.key, large_key(block));
    }
    assert_eq!(
        north.input.outline,
        mm(&[
            (100.0, 205.0),
            (400.0, 205.0),
            (400.0, 265.5),
            (100.0, 265.5)
        ])
    );
    // the curb, an end edge, the rear, an end edge
    assert_eq!(kinds(north), "s1 -3");
    assert_eq!(
        sides(north),
        [(key(0, Role::Start, 0), key(1, Role::End, 0))]
    );
    assert_eq!(
        south.input.outline,
        mm(&[
            (100.0, 134.5),
            (400.0, 134.5),
            (400.0, 195.0),
            (100.0, 195.0)
        ])
    );
    assert_eq!(kinds(south), "-2 s1 -1");
    assert_eq!(
        sides(south),
        [(key(1, Role::Start, 0), key(0, Role::End, 0))]
    );
}

#[test]
fn a_road_across_a_cell_line_is_cut_there_and_both_cells_share_the_vertex() {
    // section 3.5, example 2, and section 3.9, example 5
    let world = positive_world();
    let blocks = lone_road((300.0, 200.0), &[(800.0, 200.0)]).blocks_in(&world);
    assert_eq!(causes(&blocks), []);
    assert_eq!(blocks.blocks.len(), 4);
    let [sw, nw, se, ne] = [0, 1, 2, 3].map(|i| &blocks.blocks[i]);
    assert_eq!(
        world_outline(nw),
        mm(&[
            (300.0, 205.0),
            (512.0, 205.0),
            (512.0, 265.5),
            (300.0, 265.5)
        ])
    );
    assert_eq!(
        world_outline(ne),
        mm(&[
            (512.0, 205.0),
            (800.0, 205.0),
            (800.0, 265.5),
            (512.0, 265.5)
        ])
    );
    assert_eq!(
        world_outline(sw),
        mm(&[
            (300.0, 134.5),
            (512.0, 134.5),
            (512.0, 195.0),
            (300.0, 195.0)
        ])
    );
    assert_eq!(
        world_outline(se),
        mm(&[
            (512.0, 134.5),
            (800.0, 134.5),
            (800.0, 195.0),
            (512.0, 195.0)
        ])
    );
    assert_eq!((nw.origin, ne.origin), ([0, 0], [512_000, 0]));
    assert_eq!(nw.land, BlockLand::Large { cell: (0, 0) });
    assert_eq!(ne.land, BlockLand::Large { cell: (1, 0) });
    // the edges on x = 512 are land edges
    assert_eq!((kinds(nw), kinds(ne)), ("s1 -3".into(), "s1 -3".into()));
    // the north side of cell (0, 0) starts at the road end and ends on world line 1 of the x
    // axis, in cell 0 along it
    let on_line_1 = |role| line_key(0, 1, 0, role, 0);
    assert_eq!(on_line_1(Role::End), anchor(0x11E0, 1 << 32, 1 << 32));
    assert_eq!(sides(nw), [(key(0, Role::Start, 0), on_line_1(Role::End))]);
    assert_eq!(sides(ne), [(on_line_1(Role::Start), key(1, Role::End, 0))]);
    assert_eq!(sides(sw), [(on_line_1(Role::Start), key(0, Role::End, 0))]);
    assert_eq!(sides(se), [(key(1, Role::Start, 0), on_line_1(Role::End))]);
    for block in &blocks.blocks {
        assert_eq!(block.input.key, large_key(block));
    }

    // the road drawn on to (1100, 200): the blocks of cell (0, 0) are the same bytes, those of
    // cell (1, 0) now end at x = 1024
    let longer = lone_road((300.0, 200.0), &[(800.0, 200.0), (1100.0, 200.0)]).blocks_in(&world);
    assert_eq!(causes(&longer), []);
    assert_eq!(longer.blocks.len(), 6);
    assert_eq!((&longer.blocks[0], &longer.blocks[1]), (sw, nw));
    let ne = &longer.blocks[3];
    assert_eq!(
        world_outline(ne),
        mm(&[
            (512.0, 205.0),
            (1024.0, 205.0),
            (1024.0, 265.5),
            (512.0, 265.5)
        ])
    );
    assert_eq!(
        sides(ne),
        [(on_line_1(Role::Start), line_key(0, 2, 0, Role::End, 0))]
    );
}

// Round B4b: a cell's blocks are a function of the chains near it. A road off the world's
// axes across the cell line `x = 512`, then drawn on in its line beyond its far end: the
// blocks of the cell it starts in are the same bytes. (The curb's vertex on the line comes
// from the roadbed's chain edge there; before round B4b it came from a chord thinned from
// one end of the road to the other.)
#[test]
fn a_road_off_the_axes_drawn_on_leaves_the_first_cells_blocks_as_they_were() {
    let world = positive_world();
    let first = |to: &[(f32, f32)]| {
        let blocks = lone_road((300.0, 200.0), to).blocks_in(&world);
        assert_eq!(causes(&blocks), []);
        let land = BlockLand::Large { cell: (0, 0) };
        let mut first = blocks.blocks;
        first.retain(|block| block.land == land);
        first
    };
    let short = first(&[(800.0, 317.0)]);
    assert_eq!(short.len(), 2);
    assert_eq!(first(&[(800.0, 317.0), (1100.0, 387.2)]), short);
}

// Section 3.5, example 3: road A from [0] (100, 100) to [1] (400, 100), road C from [2]
// (100, 180) to [3] (400, 180), and a link from [0] to [2]. With `closed`, the fourth side.
fn three_sides(closed: bool, turned: bool) -> Layout {
    let mut l = Layout::new();
    l.node(0, 100.0, 100.0);
    l.node(1, 400.0, 100.0);
    l.node(2, 100.0, 180.0);
    l.node(3, 400.0, 180.0);
    if turned {
        // the same roads drawn the other way, in the opposite order
        l.road(2, 0);
        l.road(3, 2);
        l.road(1, 0);
    } else {
        l.road(0, 1);
        l.road(2, 3);
        l.road(0, 2);
    }
    if closed {
        l.road(1, 3);
    }
    l
}

// Round C1, the cell lines (section 3.5, step 3, worked example 7): a road running north 29.5 m
// east of the cell line x = 512, so that its west curb lies 24.5 m from the line, as the
// benchmark city's west edge street does. Its west land reaches the full 60.5 m across the line
// and is one block of the cell its curb is in.
#[test]
fn a_streets_land_reaches_its_full_depth_across_a_cell_line() {
    let world = positive_world();
    for (centre, rear) in [(541.5, 476.0), (520.0, 454.5)] {
        let blocks = lone_road((centre, 100.0), &[(centre, 400.0)]).blocks_in(&world);
        assert_eq!(causes(&blocks), []);
        assert_eq!(blocks.blocks.len(), 2);
        let west = &blocks.blocks[0];
        assert_eq!(west.land, BlockLand::Large { cell: (1, 0) });
        let curb = f64::from(centre) - 5.0;
        assert_eq!(
            world_outline(west),
            mm(&[(rear, 100.0), (curb, 100.0), (curb, 400.0), (rear, 400.0)])
        );
        assert_eq!(kinds(west), "-1 s1 -2");
        assert_eq!(sides(west), [(key(0, Role::Start, 0), key(1, Role::End, 0))]);
        assert_eq!(west.input.key, large_key(west));
    }

    // A second road in cell (0, 0), 75 m west of the first, its east curb facing the same
    // land. Where both streets reach, the land is the cell's it lies in; west of the line the
    // first street keeps what the second does not reach.
    let mut l = lone_road((520.0, 100.0), &[(520.0, 400.0)]);
    l.node(2, 440.0, 100.0);
    l.node(3, 440.0, 400.0);
    l.road(2, 3);
    let blocks = l.blocks_in(&world);
    assert_eq!(causes(&blocks), []);
    let holding = |cell, p: Point| {
        (blocks.blocks.iter())
            .find(|b| {
                b.land == BlockLand::Large { cell }
                    && point_in_polygon(&world_outline(b), p) == Place::Inside
            })
            .expect("a block between the roads")
    };
    let (west, east) = (
        holding((0, 0), [480_000, 250_000]),
        holding((1, 0), [510_000, 250_000]),
    );
    let xs = |b: &RoadBlock| world_outline(b).iter().map(|p| p[0]).collect::<Vec<i64>>();
    // the seam runs along an axis: the two blocks meet on it exactly
    assert_eq!(xs(west).iter().max(), Some(&505_500));
    assert_eq!(xs(east).iter().min(), Some(&505_500));
}

#[test]
fn three_sides_of_a_square_make_one_block_inside_and_one_that_wraps_them() {
    let world = positive_world();
    let blocks = three_sides(false, false).blocks_in(&world);
    assert_eq!(causes(&blocks), []);
    assert_eq!(blocks.blocks.len(), 2);
    let (outside, inside) = (&blocks.blocks[0], &blocks.blocks[1]);

    // Inside, the land is 70 m across: the aprons of the three curbs cover all of it. Both
    // inside bends turn 90 degrees, so each is a street corner with a curb return (section
    // 3.9, "A tight turn", round B): three sides, road C's, the link's and road A's (one side
    // round both bends before). The block is closed at x = 400 by one land edge, the two
    // aprons' end edges in one line.
    assert_eq!(inside.input.outline.len(), 12);
    assert_eq!(kinds(inside), "c4 s1 -1 s1 c4 s1");
    assert_eq!(inside.input.outline[5], [400_000, 105_000]);
    assert_eq!(inside.input.outline[6], [400_000, 175_000]);
    assert_eq!(
        sides(inside),
        [
            (key(2, Role::Start, 0), key(0, Role::End, 0)),
            (key(0, Role::Start, 0), key(1, Role::End, 0)),
            (key(3, Role::Start, 0), key(2, Role::End, 0))
        ]
    );

    // Outside, one block wraps the three roads: its one side runs from the end of road A round
    // both outside bends to the end of road C, and its end edges stand at x = 400.
    assert_eq!(
        sides(outside),
        [(key(1, Role::Start, 0), key(3, Role::End, 0))]
    );
    let outline = world_outline(outside);
    for end_edge in [
        [[400_000, 34_500], [400_000, 95_000]],
        [[400_000, 185_000], [400_000, 245_500]],
    ] {
        let at = outline
            .iter()
            .position(|&p| p == end_edge[0])
            .expect("an end edge");
        assert_eq!(outline[(at + 1) % outline.len()], end_edge[1]);
        assert_eq!(outside.input.edge_kind[at], EdgeKind::Land);
    }
    // the rear goes round the bends 60.5 m out, thinned to chords that sag 25 cm at most
    assert_eq!(outline[0], [34_500, 180_000]);
    assert!(outline.len() < 80, "{}", outline.len());

    // the same roads drawn the other way and in another order: the same blocks
    assert_eq!(three_sides(false, true).blocks_in(&world), blocks);

    // The fourth side turns the inside into a closed block with the same three curbs: every
    // vertex of the two inside bends is in its outline.
    let closed = three_sides(true, false).blocks_in(&world);
    assert_eq!(causes(&closed), []);
    let ring = closed_blocks(&closed);
    assert_eq!(ring.len(), 1);
    let bends: Vec<Point> = world_outline(inside)
        .into_iter()
        .filter(|p| p[0] < 110_000)
        .collect();
    assert_eq!(bends.len(), 10);
    let ring = world_outline(ring[0]);
    assert!(bends.iter().all(|p| ring.contains(p)));
}

#[test]
fn a_road_that_takes_no_buildings_bounds_a_block_as_a_land_edge() {
    // section 3.5, example 4: a street along z = 100 and a road without sidewalks along
    // z = 140, whose chains run 4.25 m from its centre line
    let mut l = Layout::new();
    l.node(0, 100.0, 100.0);
    l.node(1, 400.0, 100.0);
    l.node(2, 100.0, 140.0);
    l.node(3, 400.0, 140.0);
    l.road(0, 1);
    l.road_with(2, 3, |edge| {
        edge.sidewalks = SidewalkSides::NONE;
        edge.allowed_types = TransitFlags::CAR;
    });
    let blocks = l.blocks_in(&positive_world());
    assert_eq!(causes(&blocks), []);
    // South of the street, and between the two roads. The street's north apron reaches
    // z = 165.5 and crosses the other road: the strip north of it has no street edge and is
    // no block.
    assert_eq!(blocks.blocks.len(), 2);
    let between = &blocks.blocks[1];
    assert_eq!(
        between.input.outline,
        mm(&[
            (100.0, 105.0),
            (400.0, 105.0),
            (400.0, 135.75),
            (100.0, 135.75)
        ])
    );
    // the street's curb is its side; the other road's chain and the two end edges are land
    assert_eq!(kinds(between), "s1 -3");
    assert_eq!(
        sides(between),
        [(key(0, Role::Start, 0), key(1, Role::End, 0))]
    );
    assert_eq!(kinds(&blocks.blocks[0]), "-2 s1 -1");
}

#[test]
fn the_land_round_a_roundabout_has_the_rings_curb_as_land_edges() {
    // four arms of 120 m on a ring of 40 m, the whole of it inside one world cell
    let (graph, _) = converted_ring(40.0, &[0.0, 90.0, 180.0, 270.0], (1, 1), false).unwrap();
    let roadbed = compiled(&graph);
    let world = WorldFrame::new((-2304.0, -2304.0), (4608.0, 4608.0));
    let blocks = blocks_with_large_land(&graph, &roadbed, &world);
    check(&blocks);
    assert_eq!(causes(&blocks), []);
    // one block in each quarter between two arms: an arm's curb, the curb return onto the ring,
    // the ring's outer curb (a land edge: the ring is closed to buildings), the next curb
    // return and the next arm's curb, then the end edges and the rear. Each arm's frontage
    // stops at its curb return, which leads on to the ring's curb, a land edge: the arm's side
    // lays a quarter circle there, and the rear goes round it (section 3.5, step 2).
    assert_eq!(blocks.blocks.len(), 4);
    for block in &blocks.blocks {
        assert_eq!(block.land, BlockLand::Large { cell: (4, 4) });
        let count = |kind| block.input.edge_kind.iter().filter(|&&k| k == kind).count();
        assert_eq!(
            (
                count(EdgeKind::Street),
                count(EdgeKind::CurbReturn),
                count(EdgeKind::Land)
            ),
            (2, 6, 22),
            "{}",
            kinds(block)
        );
        assert_eq!(block.input.sides.len(), 2);
    }
    let mut keys: Vec<u64> = blocks.blocks.iter().map(|b| b.input.key).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), 4);
}

#[test]
fn the_land_under_a_bridge_is_one_with_the_land_beside_it() {
    // the four streets of the closed-block tests with the north one a bridge
    let mut l = crate::simulation::parcels::blocks::tests::closed_fixtures::four_streets();
    let north = (0..l.graph.edge_count())
        .find(|&e| (l.graph.edge(e).start_node, l.graph.edge(e).end_node) == (13, 14))
        .unwrap();
    l.graph.edge_mut(north).class = EdgeClass::Bridge;
    let blocks = l.blocks();
    assert_eq!(causes(&blocks), []);
    assert_eq!(closed_blocks(&blocks).len(), 0);
    // the layout stands on a corner of four world cells; the roads along the cell lines part
    // the land as they do anyway
    assert_eq!(blocks.blocks.len(), 8);

    // Between the deck's two ends: the land the five streets hold round the bridge, one block.
    // The west and the east street end 2 m short of the deck south of it (z = 73) and begin
    // 2 m past it north of it (z = 87), each at a curb return that leads on to the bridge's
    // land edges. Round B2 found the 14 m band between in no block, since an apron ended
    // square to its street. The frontage of each of those four sides stops there, so each lays
    // a quarter circle of 60.5 m at its end (section 3.5, worked example 5): the band under
    // and beside the deck is land, and the land south and north of the bridge is one block.
    let round = blocks
        .blocks
        .iter()
        .find(|b| point_in_polygon(&world_outline(b), [60_000, 80_000]) == Place::Inside)
        .expect("the land under the deck is in a block");
    let outline = world_outline(round);
    assert!(outline.contains(&[5_000, 7_000]) && outline.contains(&[115_000, 140_000]));
    assert_eq!(round.input.sides.len(), 5);
    for z in [74_000, 80_000, 86_000] {
        for x in [30_000, 60_000, 90_000] {
            assert_eq!(point_in_polygon(&outline, [x, z]), Place::Inside, "{x} {z}");
        }
    }
    // Round B2 also found the first chord of each curb return beside the bridge standing
    // 5.5 m out past the end edge of a street that runs on for only 55 m north of the bridge,
    // as a strip half a metre wide. A curb return's apron is now cut to its streets' aprons:
    // the block ends at z = 140, where those streets' aprons do.
    let highest = outline.iter().map(|p| p[1]).max().unwrap();
    assert_eq!(highest, 140_000);
}

#[test]
fn footpaths_attached_at_road_nodes_part_the_chains_without_a_defect() {
    // The roadbed's footpath fixtures: stars at the origin with a footpath in a T's corner,
    // beside an arm, at a road end (straight on, to the side, on both sides), across a straight
    // road, on both sides of a bend, and footpaths that meet only footpaths. A footpath
    // attached in a sector cuts the sector's chain in two; its own edges are land edges.
    let world = WorldFrame::new((-2304.0, -2304.0), (4608.0, 4608.0));
    let mut counts: Vec<(String, usize, usize)> = Vec::new();
    for (name, graph) in footpath_fixtures(false) {
        let roadbed = compiled(&graph);
        let blocks = blocks_with_large_land(&graph, &roadbed, &world);
        check(&blocks);
        assert_eq!(causes(&blocks), [], "{name}");
        let sides = blocks.blocks.iter().map(|b| b.input.sides.len()).sum();
        counts.push((name, blocks.blocks.len(), sides));
    }
    // Blocks and street sides of each. A footpath shorter than the reach parts no land: the
    // block goes round its end, so a T keeps its three blocks; a path beside an arm cuts that
    // arm's side in two; land with footpaths only has no street edge and no block. Paths on
    // both sides of a road end: each side ends at its path and lays a quarter circle there,
    // which reaches round the path's end, so the land on the two sides of each path is one.
    let want = [
        ("t_corner", 3, 5),
        ("t_beside_arm", 3, 5),
        ("t_beside_arm_shallow", 3, 6),
        ("road_end", 2, 2),
        ("road_end_side", 2, 2),
        ("road_end_both_sides", 2, 4),
        ("through_road", 3, 3),
        ("bend", 3, 4),
        ("path_end", 0, 0),
        ("path_bend", 0, 0),
        ("path_t", 0, 0),
    ]
    .map(|(name, blocks, sides)| (format!("{name}/false"), blocks, sides));
    assert_eq!(counts, want);
}

#[test]
fn the_order_of_the_chains_does_not_matter_for_large_land() {
    let mut l = three_sides(false, false);
    finalize(&mut l.graph);
    let roadbed = compiled(&l.graph);
    let world = positive_world();
    let want = blocks_with_large_land(&l.graph, &roadbed, &world);
    let mut defects = Vec::new();
    let mut gathered = super::super::chains::gather(&l.graph, &roadbed, &mut defects);
    let mut r = super::super::super::generate::Rng::for_case(0xB2_C5, 0);
    for _ in 0..8 {
        for i in (1..gathered.chains.len()).rev() {
            gathered.chains.swap(i, r.below(i as u64 + 1) as usize);
        }
        let got = super::super::blocks_of_chains_with_large_land(&gathered, &world, Vec::new());
        assert_eq!(got, want);
    }
}

// Round CL2 (section 3.5, step 3, "The corner's land", worked example 8): a cross junction whose
// north-south road runs 61 m west of the cell line x = 512. Its east curb x = 456 lays a band to
// x = 516.5; the east-west road crosses the line, and its curbs' aprons in cell (1, 0) reach the
// band's last 4.5 m. That land is the corner's: the corner blocks of cell (0, 0) reach x = 516.5
// beside both curbs, and the blocks of cell (1, 0) start there, the seam on an axis exact. The
// sides that the land moves keep their keys on the line, and their other ends theirs.
fn cross_near_a_line(centre: (f32, f32), far: f32) -> Layout {
    let mut l = Layout::new();
    l.node(0, centre.0, 100.0);
    l.node(1, centre.0, far);
    l.node(2, 200.0, centre.1);
    l.node(3, far, centre.1);
    l.node(4, centre.0, centre.1);
    l.road(0, 4);
    l.road(4, 1);
    l.road(2, 4);
    l.road(4, 3);
    l
}

#[test]
fn a_street_corners_land_stays_with_its_block_across_a_cell_line() {
    let world = positive_world();
    let blocks = cross_near_a_line((451.0, 400.0), 1100.0).blocks_in(&world);
    assert_eq!(causes(&blocks), []);
    let holding = |p: Point| {
        let held: Vec<&RoadBlock> = (blocks.blocks.iter())
            .filter(|b| point_in_polygon(&world_outline(b), p) == Place::Inside)
            .collect();
        assert_eq!(held.len(), 1, "one block holds {p:?}");
        held[0]
    };
    let xs = |b: &RoadBlock| world_outline(b).iter().map(|p| p[0]).collect::<Vec<i64>>();
    let line = |role| line_key(0, 1, 0, role, 0);
    for (z_in, z_out) in [(420_000, 480_000), (380_000, 320_000)] {
        // beside the crossing road, within its aprons: the corner's land
        let corner = holding([514_000, z_in]);
        assert_eq!(corner.land, BlockLand::Large { cell: (0, 0) });
        assert_eq!(xs(corner).iter().max(), Some(&516_500));
        // beyond the crossing road's reach the band was the corner's already
        assert!(std::ptr::eq(holding([514_000, z_out]), corner));
        let east = holding([520_000, z_in]);
        assert_eq!(east.land, BlockLand::Large { cell: (1, 0) });
        assert_eq!(xs(east).iter().min(), Some(&516_500));
        // the crossing side's ends keep the line's keys, and the next block's far end, on the
        // line x = 1024, keeps that line's
        let ends = |b: &RoadBlock| -> Vec<u64> {
            sides(b).iter().flat_map(|&(s, e)| [s, e]).collect()
        };
        let far = |role| line_key(0, 2, 0, role, 0);
        let north = z_in > 400_000;
        assert_eq!(
            sides(east),
            if north {
                [(line(Role::Start), far(Role::End))]
            } else {
                [(far(Role::Start), line(Role::End))]
            }
        );
        let role = if north { Role::End } else { Role::Start };
        assert!(ends(corner).contains(&line(role)), "{:x?}", ends(corner));
        for block in [corner, east] {
            assert_eq!(block.input.key, large_key(block));
        }
    }
}

// Round CL2: the same cross with its junction 61 m from two lines, at the corner of four cells.
// Each crossing road's corner land goes to the corner's cell; the corner of the land at the
// four cells' corner, which only the two crossing sides reach, is decision 39's.
#[test]
fn a_corner_at_the_corner_of_four_cells_takes_its_land_from_both() {
    let world = positive_world();
    let blocks = cross_near_a_line((451.0, 451.0), 900.0).blocks_in(&world);
    assert_eq!(causes(&blocks), []);
    let held = |p: Point| {
        (blocks.blocks.iter())
            .find(|b| point_in_polygon(&world_outline(b), p) == Place::Inside)
            .map(|b| b.land)
    };
    let corner = Some(BlockLand::Large { cell: (0, 0) });
    assert_eq!(held([514_000, 470_000]), corner);
    assert_eq!(held([470_000, 514_000]), corner);
    assert_eq!(held([514_000, 430_000]), corner);
    assert_eq!(held([430_000, 514_000]), corner);
    assert_eq!(held([520_000, 470_000]), Some(BlockLand::Large { cell: (1, 0) }));
    assert_eq!(held([470_000, 520_000]), Some(BlockLand::Large { cell: (0, 1) }));
}

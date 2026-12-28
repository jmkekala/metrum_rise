// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `circles` that other test modules use too.

use crate::simulation::network::roadbed::fixtures::finalize;
use crate::simulation::parcels::blocks::{RoadBlock, lattice};
use crate::simulation::parcels::blocks::store::BlockStore;
use crate::simulation::parcels::blocks::tests::{
    Layout, compiled, world, world_outline,
};
use crate::simulation::parcels::blocks::zoned::ZonedBlocks;
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::frontage::{
    BlockZoning, FrontageCut, FrontageLines, LineValue, cut_block, side_lengths,
};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::{Block, EdgeKind, Parcel, ParcelKind, Point, StreetSide};
use rayon::prelude::*;

/// A circle's diameter in metres, and whether its road is gravel.
pub(super) const CASES: [(f32, bool); 6] = [
    (18.0, false),
    (24.0, false),
    (29.0, false),
    (30.0, false),
    (36.0, false),
    (30.0, true),
];

// The stem's two nodes, the circle's the second.
pub(super) const FOOT: u32 = 40;

pub(super) const END: u32 = 41;

// Makes `END` a circle's node when `case` is given.
pub(super) fn with_circle(l: &mut Layout, stem: usize, case: Option<(f32, bool)>) {
    if let Some((diameter_m, gravel)) = case {
        l.graph.edge_mut(stem).gravel = gravel;
        l.graph.set_turning_circle(END, Some(0.5 * diameter_m));
    }
}

/// A closed block of 240 x 200 m and a side street 110 m into it, with the circle at its end.
pub(super) fn in_a_block(case: Option<(f32, bool)>) -> Layout {
    let mut l = Layout::new();
    for (id, x, z) in [
        (10, 100.0, 100.0),
        (11, 340.0, 100.0),
        (12, 340.0, 300.0),
        (13, 100.0, 300.0),
        (FOOT, 220.0, 100.0),
        (END, 220.0, 210.0),
    ] {
        l.node(id, x, z);
    }
    for (a, b) in [(10, FOOT), (FOOT, 11), (11, 12), (12, 13), (13, 10)] {
        l.road(a, b);
    }
    let stem = l.road(FOOT, END);
    with_circle(&mut l, stem, case);
    l
}

// `on_open_land` with the street heading `degrees` from the x axis towards the z axis.
pub(super) fn on_open_land_at(case: Option<(f32, bool)>, degrees: f32) -> Layout {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let mut l = Layout::new();
    l.node(FOOT, 220.0, 100.0);
    l.node(END, 220.0 + 160.0 * cos, 100.0 + 160.0 * sin);
    let stem = l.road(FOOT, END);
    with_circle(&mut l, stem, case);
    l
}

// The one side of `block` that is a rim, with its index and its centre in the world.
pub(super) fn rim_side(block: &RoadBlock) -> (usize, StreetSide, Point) {
    let mut rims = (block.input.sides.iter().enumerate()).filter(|(_, s)| s.rim.is_some());
    let (index, side) = rims.next().expect("a rim side");
    assert!(rims.next().is_none(), "one rim");
    let c = side.rim.unwrap();
    (index, *side, [c[0] + block.origin[0], c[1] + block.origin[1]])
}

// The world vertices of side `side` of `block`, in the outline's direction.
pub(super) fn side_points(block: &RoadBlock, side: usize) -> Vec<Point> {
    let normal = Block::new(&block.input).unwrap();
    let s = normal.sides()[side];
    let outline = world_outline(block);
    let n = outline.len();
    (0..=s.edge_count as usize)
        .map(|k| outline[(s.first_edge as usize + k) % n])
        .collect()
}

pub(super) fn zoned_whole(block: &RoadBlock, land_use: LandUse) -> FrontageCut {
    let normal = Block::new(&block.input).unwrap();
    let zoning = BlockZoning::whole(&side_lengths(&normal), land_use);
    cut_block(block, &zoning).expect("zoned")
}

// Each part of a cut through the split's checker; the free parcels of kind `Rim` are those of the
// rim side. Returns the free parcels.
pub(super) fn checked(name: &str, block: &RoadBlock, cut: &FrontageCut) -> Vec<Parcel> {
    for (i, part) in cut.parts.iter().enumerate() {
        let end = cut.parts.get(i + 1).map_or(cut.free, |p| p.first) as usize;
        let mine = &cut.parcels[part.first as usize..end];
        let faults = check_parcels(&part.block, &part.cut.profile(), mine);
        assert_eq!(faults.total(), 0, "{name}: {faults:?}");
    }
    let (index, _, _) = rim_side(block);
    let o = block.origin;
    let rim = side_points(block, index);
    let start = [rim[0][0] - o[0], rim[0][1] - o[1]];
    let free = &cut.parcels[..cut.free as usize];
    for p in free {
        // a whole rim's lots are anchored at its start, a part's at their run's
        let on_rim = p.anchor == start;
        assert!(!on_rim || p.kind == ParcelKind::Rim, "{name}: a rim lot of kind {:?}", p.kind);
    }
    free.to_vec()
}

// The points of the two fillets beside side `rim` of `block`: the runs of returns next to it.
pub(super) fn fillets(block: &Block, rim: usize) -> [Vec<Point>; 2] {
    let n = block.outline().len();
    let side = block.sides()[rim];
    let returns = |from: usize, step: usize| -> Vec<Point> {
        (0..n)
            .map(|k| (from + k * step) % n)
            .take_while(|&e| block.edge_kinds()[e] == EdgeKind::CurbReturn)
            .flat_map(|e| [block.edge(e).0, block.edge(e).1])
            .collect()
    };
    let first = side.first_edge as usize;
    [
        returns(first + n - 1, n - 1),
        returns(first + side.edge_count as usize, 1),
    ]
}

// Which parts of the curb of a street with a circle at its end are zoned: the street's own two
// sides (`stem`), the rim (`rim`).
pub(super) struct Parts {
    pub(super) stem: bool,
    pub(super) rim: bool,
}

// The blocks of a street with a circle on open land with `zoned` of its curb zoned for `land_use`,
// and the rim's curb.
pub(super) fn zoned_in_parts(
    l: &mut Layout,
    zoned: &Parts,
    land_use: LandUse,
) -> (ZonedBlocks, Vec<Point>) {
    let node = l.graph.node(END).pos;
    let foot = l.graph.node(FOOT).pos;
    finalize(&mut l.graph);
    let mut roadbed = compiled(&l.graph);
    let mut store = BlockStore::new(world());
    let rebuilt = roadbed.take_rebuilt_owners();
    store.note_rebuilt(&l.graph, &rebuilt);
    store.update(&l.graph, &roadbed);
    let middle = [0.5 * (node.x + foot.x), 0.5 * (node.z + foot.z)].map(|m| lattice(f64::from(m)));
    let (street, _) = (store.open_street_near(middle, 9_000, &mut Vec::new())).expect("a curb");
    let side = store.open_side(street).expect("its side").canonical();
    let mut curb: Vec<Point> = Vec::new();
    let mut lines = FrontageLines::new(world());
    let pieces = side.pieces();
    let longest = pieces.iter().map(|r| r.len()).max();
    for r in pieces {
        let is_rim = Some(r.len()) == longest;
        let mut points: Vec<Point> = side.edges[r.clone()].iter().map(|e| e[0]).collect();
        points.push(side.edges[r.end - 1][1]);
        if is_rim {
            curb = points.clone();
        }
        if if is_rim { zoned.rim } else { zoned.stem } {
            lines.draw(LineValue::Land(land_use), points, None).expect("a valid line");
        }
    }
    (store.zoned_blocks(&lines, &[]), curb)
}

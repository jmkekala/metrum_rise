// SPDX-License-Identifier: GPL-3.0-or-later

//! The blocks of zoned land (`docs/parcels.md` section 20.32, rules 6 and 7, and step 5 of the
//! window rule): a part under the bound made whole, and rule 7's fall-back for one world cell
//! with the land of the zonings over the bound round it.

use super::super::super::geom::{Place, cross, dot, len2, point_in_polygon, sub};
use super::super::super::hash::mix;
use super::super::super::types::{EdgeKind, Point};
use super::super::closed::{Draft, finish_at};
use super::super::corner::{self, Corner};
use super::super::holes::{Land, cut_holes};
use super::super::keys::{closed_block_key, large_block_key};
use super::super::large::{
    Cell, CornerEnd, Ends, Part, Read, cell_rectangle, meets, neighbourhood,
};
use super::super::loops::bounds_of;
use super::super::overlay::{Shape, difference, intersection};
use super::super::{BlockLand, Defect, DefectCause, RoadBlock, WORLD_CELL_MM, WorldFrame};
use super::land::{Ground, Laid, Sides, Zoned, rings, zoned_at};
use std::collections::BTreeMap;

// A rectangle no point lies on the lines of: a zoned block's land edges are all rear.
const NO_LINES: [i64; 4] = [i64::MIN, i64::MIN, i64::MAX, i64::MAX];

/// A part under the bound read as a block's land (rule 6), before its tie rank: the fold of
/// its sides' end keys as a closed block's key (`base`), its smallest vertex, the land, and the
/// box of its zoning.
pub(super) struct Whole {
    pub(super) base: u64,
    pub(super) smallest: Point,
    pub(super) land: Land,
    pub(super) zoning: [i64; 4],
}

/// Rule 6 for one part under the bound: its land with its sides and keys, `None` when it is
/// dropped (no zoned curb and no built parcel on it, or no street edge), or the defect it
/// gives. `O(n E_8)` labels for its `n` outline vertices against the curb edges of each 8 m
/// lookup cell, `O(b)` for the `b` built polygons read, then the sides' walk.
pub(super) fn whole(
    shape: &Shape,
    ground: &Ground,
    world: &WorldFrame,
) -> Result<Option<Whole>, Defect> {
    let b = bounds_of(&shape.outer);
    let at = shape.outer[0];
    let read = Read {
        pieces: &ground.pieces,
        stretches: &ground.sides.near.stretches,
        follower: &ground.sides.near.follower,
        corners: &[],
    };
    let zoned = &ground.zoned;
    let zoned_piece = |piece: &super::super::large::Piece| {
        !zoned[piece.s as usize][piece.edge as usize].is_empty()
    };
    let part = Part::read(shape, &ground.pieces, &ground.lookup, NO_LINES);
    let on_zoned_curb = (part.rings.iter())
        .flat_map(|ring| (0..ring.points.len()).filter_map(|e| ring.chain(e, &ground.pieces)))
        .any(zoned_piece);
    let holds_built = ground.built.iter().any(|polygon| {
        let smallest = polygon.iter().copied().min().unwrap_or([0, 0]);
        meets(&bounds_of(polygon), b) && point_in_polygon(&shape.outer, smallest) != Place::Outside
    });
    if !(on_zoned_curb || holds_built) || !part.has_street(&read) {
        return Ok(None);
    }
    match part.land(Ends::Points, &read) {
        Ok((rings, sides, _)) => {
            let mut keys: Vec<u64> = (sides.iter())
                .flat_map(|s| [s.start_key, s.end_key])
                .collect();
            let base = closed_block_key(&mut keys);
            let smallest = rings[0].points.iter().copied().min().unwrap_or(at);
            Ok(Some(Whole {
                base,
                smallest,
                land: Land {
                    land: BlockLand::Large {
                        cell: world.cell_of(smallest),
                    },
                    key: base,
                    rings,
                    sides,
                    corners: part.corners(&read),
                },
                zoning: b,
            }))
        }
        Err(cause) => Err(Defect {
            cause,
            at,
            owners: part.owners(&read),
        }),
    }
}

/// The frame of a zoned block (section 20.32, "As built: round U2b", the frame): the corner of
/// the world cell of its least side end, the least of the vertices where a street side's run
/// of edges starts or ends; the cell of its smallest vertex when it has no street side. One
/// frame a block, which moves only when that end moves, so a block made again round an edit
/// elsewhere is cut in the same frame (the strips work in the block's frame). `O(n)`.
pub(super) fn frame_of(draft: &Draft, world: &WorldFrame) -> Point {
    let n = draft.outline.len();
    let side = |e: usize| match draft.kinds[e] {
        EdgeKind::Street => draft.edge_side[e],
        _ => u32::MAX,
    };
    let least = (0..n)
        .filter(|&j| {
            let (before, here) = (side((j + n - 1) % n), side(j));
            before != here && (before != u32::MAX || here != u32::MAX)
        })
        .map(|j| draft.outline[j])
        .min();
    let at = least.or_else(|| draft.outline.iter().copied().min()).unwrap_or([0, 0]);
    world.cell_corner(world.cell_of(at))
}

/// Blocks with the base key and zoning box of the part each came from, and defects with the
/// zoning's box.
pub(super) type Finished = (Vec<(RoadBlock, u64, [i64; 4])>, Vec<(Defect, [i64; 4])>);

/// The blocks of parts under the bound, `made` sorted and ranked: two blocks whose sides' ends
/// have the same keys (none has been seen) are told apart by their rank by smallest vertex
/// among the blocks with that key, the first keeping it. Then holes cut, cell lines joined
/// (`join_on_lines`) and finished. `O(m log m)` for the `m` blocks, then each one's finish.
/// Gives each block with the base key and zoning box of the part it came from.
pub(super) fn finish_whole(mut made: Vec<Whole>, world: &WorldFrame) -> Finished {
    made.sort_by_key(|w| (w.base, w.smallest));
    let mut blocks = Vec::with_capacity(made.len());
    let mut defects = Vec::new();
    let (mut rank, mut before) = (0u64, None);
    for Whole {
        base,
        mut land,
        zoning,
        ..
    } in made
    {
        rank = if before == Some(base) { rank + 1 } else { 0 };
        before = Some(base);
        land.key = if rank > 0 {
            mix(base ^ mix(0x2B10C + rank))
        } else {
            base
        };
        let drafts = if land.rings.len() > 1 {
            let cut = cut_holes(land);
            defects.extend(cut.uncut.into_iter().map(|at| {
                let defect = Defect {
                    cause: DefectCause::LargeLandWithHole,
                    at,
                    owners: Vec::new(),
                };
                (defect, zoning)
            }));
            cut.drafts
        } else {
            vec![land.into_draft()]
        };
        for mut draft in drafts {
            let at = draft.outline.iter().copied().min().unwrap_or([0, 0]);
            join_on_lines(&mut draft, world);
            let origin = frame_of(&draft, world);
            match finish_at(draft, origin) {
                Ok(block) => blocks.push((block, base, zoning)),
                Err(cause) => defects.push((
                    Defect {
                        cause,
                        at,
                        owners: Vec::new(),
                    },
                    zoning,
                )),
            }
        }
    }
    (blocks, defects)
}

// A zoned block's curb runs through cell lines (rule 3): where two street edges of one side
// meet on a cell line in one straight line (the vertex within the lattice rounding of the line
// through its neighbours, as the curb's cut at the line leaves it on a straight street), the
// vertex goes, as thinning the run across the line would drop it. A turn on the line stays.
// `O(n)`.
fn join_on_lines(draft: &mut Draft, world: &WorldFrame) {
    let on_line =
        |p: Point| (0..2).any(|axis| (p[axis] - world.origin[axis]).rem_euclid(WORLD_CELL_MM) == 0);
    let mut i = 0;
    while draft.outline.len() > 3 && i < draft.outline.len() {
        let n = draft.outline.len();
        let (h, j) = ((i + n - 1) % n, (i + 1) % n);
        let (u, v, w) = (draft.outline[h], draft.outline[i], draft.outline[j]);
        let street = |e: usize| draft.kinds[e] == EdgeKind::Street;
        let d = sub(w, u);
        let off = cross(d, sub(v, u));
        let joins = street(h)
            && street(i)
            && draft.edge_side[h] == draft.edge_side[i]
            && on_line(v)
            && off * off <= 2 * len2(d)
            && dot(sub(v, u), d) > 0
            && dot(sub(w, v), d) > 0;
        if joins {
            draft.outline.remove(i);
            draft.kinds.remove(i);
            draft.edge_side.remove(i);
            if i >= draft.outline.len() {
                i = 0;
            }
        } else {
            i += 1;
        }
    }
}

/// Round CL2's corners across a line (decision 51) as rule 7's fall-back reads them: found on
/// the maker's curb by `corner::corners`, each curb edge's shapes its zoned shapes, a corner
/// given only where its side `C` is zoned up to the curb return. The void ones dropped. `O(z
/// log z)` to list the `z` shapes by edge, then `corner::corners`'s cost.
pub(super) fn fall_back_corners(ground: &Ground, world: &WorldFrame) -> Vec<Corner> {
    let (sides, zoned, shapes): (&Sides, &Zoned, &[Laid]) =
        (&ground.sides, &ground.zoned, &ground.shapes);
    let mut by_edge: BTreeMap<(u32, usize), Vec<usize>> = BTreeMap::new();
    for (index, (_, at, _)) in shapes.iter().enumerate() {
        if let Some(at) = at {
            by_edge.entry(*at).or_default().push(index);
        }
    }
    let edge_shapes = |s: u32, e: usize, out: &mut Vec<Vec<Point>>| {
        let laid = by_edge.get(&(s, e)).into_iter().flatten();
        out.extend(laid.map(|&index| shapes[index].2.clone()));
    };
    let at_corner = |at: (u32, usize), start: bool| zoned_at(sides, zoned, at, start);
    let mut edge_shapes_made = Vec::new();
    let mut corners = corner::corners(
        &sides.near,
        &sides.cell_of,
        world,
        &edge_shapes,
        &at_corner,
        &mut edge_shapes_made,
    );
    corners.retain(|k| !k.void);
    corners
}

/// Rule 7's fall-back for world cell `q` (step 5 of the window rule): the land of the zonings
/// over the bound round `q`, `over` (their pieces in the cells round `q`, as rule 5 made them),
/// parted at world cell lines by 3.5's rule read with the zoned curb only. A place belongs to
/// the cell it lies in when that cell's own zoned shapes reach it, else to the least cell (by
/// `x`, then `z`) whose zoned shapes reach it; the shapes of other cells are taken out widened
/// by 3.5's seam. A street corner's land across a line goes to the corner's cell (decision 51,
/// `corners`, by `corner::reach_in` and `corner::take_out` as today's maker takes it). Each
/// piece is labelled with the cell's lines, its sides' ends on them keyed by the line (3.5), a
/// corner's crossing side keeping its line's key, any other end by its point; its key is a
/// block of large land's of `q`, the tie rank among all the fall-back's blocks of `q` with one
/// fold (3.9), whatever zoning they lie in.
///
/// A function of the zoned shapes laid by the curb of the cells within two of `q`, the corners
/// there and `over`: nothing farther. `O(v log v)` for the `v` vertices of the shapes and land
/// in the cells round `q`, besides the labels.
pub(super) fn fall_back(
    q: Cell,
    over: &[Vec<Point>],
    ground: &Ground,
    corners: &[Corner],
    world: &WorldFrame,
) -> (Vec<RoadBlock>, Vec<Defect>) {
    let mut blocks = Vec::new();
    let mut defects = Vec::new();
    let Some(own) = ground.by_owner.get(&q) else {
        return (blocks, defects);
    };
    let shapes = &ground.shapes;
    let mut land: Vec<Vec<Point>> = Vec::new();
    let mut near: Vec<usize> = Vec::new();
    for c in neighbourhood(q) {
        let r = cell_rectangle(c, world);
        if r[0] >= r[2] || r[1] >= r[3] {
            continue;
        }
        let origin = [r[0], r[1]];
        let rectangle = vec![[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]];
        let mut subject: Vec<Vec<Point>> = (own.iter())
            .map(|&i| &shapes[i].2)
            .filter(|s| meets(&bounds_of(s), r))
            .cloned()
            .collect();
        subject.extend(corner::reach_in(corners, q, c));
        if subject.is_empty() {
            continue;
        }
        let Some(reach) = intersection(origin, &subject, &[rectangle]) else {
            continue;
        };
        // what this cell's shapes, or a lesser cell's, reach in a cell round it is not ours,
        // with the corners' land either way; every shape that meets `c` is listed in `c` or a
        // cell round it
        near.clear();
        for n in neighbourhood(c) {
            near.extend(ground.by_cell.get(&n).into_iter().flatten());
        }
        near.sort_unstable();
        near.dedup();
        let mut clip: Vec<Vec<Point>> = Vec::new();
        let theirs = (near.iter().map(|&i| &shapes[i]))
            .filter(|(o, _, s)| (*o == c || *o < q) && meets(&bounds_of(s), r))
            .map(|(_, at, s)| (*at, &s[..]));
        if corner::take_out(
            corners,
            &ground.sides.near,
            (q, c),
            origin,
            theirs,
            &mut clip,
        )
        .is_none()
        {
            continue;
        }
        let Some(piece) = difference(origin, &rings(reach), &clip) else {
            continue;
        };
        land.extend(rings(piece));
    }
    let Some(region) = intersection(world.origin, &land, over) else {
        return (blocks, defects);
    };
    let q_rect = cell_rectangle(q, world);
    let ends = CornerEnd::all(corners, &ground.sides.cell_of, q);
    let read = Read {
        pieces: &ground.pieces,
        stretches: &ground.sides.near.stretches,
        follower: &ground.sides.near.follower,
        corners: &ends,
    };
    let mut made: Vec<(u64, Point, Land)> = Vec::new();
    for s in region {
        let at = s.outer[0];
        let p = Part::read(&s, &ground.pieces, &ground.lookup, q_rect);
        if !p.has_street(&read) {
            continue;
        }
        match p.land(Ends::LinesThenPoints(q), &read) {
            Ok((rings, sides, folded)) => {
                let smallest = rings[0].points.iter().copied().min().unwrap_or(at);
                let land = Land {
                    land: BlockLand::Large { cell: q },
                    key: 0,
                    rings,
                    sides,
                    corners: p.corners(&read),
                };
                made.push((folded, smallest, land));
            }
            Err(cause) => defects.push(Defect {
                cause,
                at,
                owners: p.owners(&read),
            }),
        }
    }
    made.sort_by_key(|&(fold, smallest, _)| (fold, smallest));
    let (mut rank, mut before) = (0u64, None);
    for (folded, _, mut land) in made {
        rank = if before == Some(folded) { rank + 1 } else { 0 };
        before = Some(folded);
        land.key = large_block_key(q, folded, rank);
        let drafts = if land.rings.len() > 1 {
            let cut = cut_holes(land);
            defects.extend(cut.uncut.into_iter().map(|at| Defect {
                cause: DefectCause::LargeLandWithHole,
                at,
                owners: Vec::new(),
            }));
            cut.drafts
        } else {
            vec![land.into_draft()]
        };
        for draft in drafts {
            let at = draft.outline.iter().copied().min().unwrap_or([0, 0]);
            let origin = frame_of(&draft, world);
            match finish_at(draft, origin) {
                Ok(block) => blocks.push(block),
                Err(cause) => defects.push(Defect {
                    cause,
                    at,
                    owners: Vec::new(),
                }),
            }
        }
    }
    (blocks, defects)
}

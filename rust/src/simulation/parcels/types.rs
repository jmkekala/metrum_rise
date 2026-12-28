// SPDX-License-Identifier: GPL-3.0-or-later

//! The split's shared types: what it is given per block, the profile it reads and the parcel it
//! returns (`docs/parcels.md` sections 3 and 5).
//!
//! [`BlockInput`] is what a block maker hands over, written however it likes. [`Block`] is the
//! same block after [`Block::new`] has checked it and turned it into the one form every later
//! step reads: counter-clockwise, starting at its smallest vertex, sides ordered by their start
//! vertex. The same land therefore gives the same numbers however its outline was written.

use super::geom::twice_area;
use std::fmt;

/// A point in whole millimetres, `[x, y]`, counted from its block's own origin.
///
/// Points order as arrays do (x first, then y); "the smallest vertex" means this order.
pub type Point = [i64; 2];

/// Greatest extent of a block along either axis, in millimetres (2 km).
///
/// The exact tests state their number sizes for coordinates within this extent
/// (`docs/parcels.md` section 11); a wider block is refused by [`Block::new`].
pub const MAX_BLOCK_EXTENT_MM: i64 = 2_000_000;

/// Side label of an outline edge that belongs to no street side.
pub const NO_SIDE: u32 = u32::MAX;

/// What an outline edge runs along.
///
/// The numbers are the ones the test blocks and the contract use (0, 1, 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum EdgeKind {
    /// Land edge with no street: parcels do not front on it.
    Land = 0,
    /// Street edge, the curb. Parcels front on street edges only.
    Street = 1,
    /// Curb return: one of the short edges round a junction between two streets.
    CurbReturn = 2,
}

impl EdgeKind {
    /// The kind for the contract's number, or `None` for a number above 2.
    pub fn from_code(code: u8) -> Option<EdgeKind> {
        match code {
            0 => Some(EdgeKind::Land),
            1 => Some(EdgeKind::Street),
            2 => Some(EdgeKind::CurbReturn),
            _ => None,
        }
    }
}

/// One street side of a block, as the block maker states it.
///
/// A street side is one unbroken run of street edges of one road along one side of the block.
/// Its edges name it by its index in [`BlockInput::sides`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StreetSide {
    /// Stable key of the side's start, in the direction in which [`BlockInput::outline`] is
    /// written. Made from the junction or road end the side starts at and the road; it must not
    /// change when other vertices of the block move. It also stands for the side as a whole.
    pub start_key: u64,
    /// Stable key of the side's end, made the same way.
    pub end_key: u64,
    /// The side goes round the end of a dead-end road. Its edges are street edges; a parcel on
    /// it needs only the profile's drive width of frontage.
    pub dead_end: bool,
    /// The side is a turning circle's rim (`ROAD-149`, `docs/parcels.md` section 3.9): the
    /// centre of its disc, in the block's own frame. Derived with the block and never saved. A
    /// part of a rim keeps it; a rim is no dead-end side.
    pub rim: Option<Point>,
}

impl StreetSide {
    /// The side with its coordinates counted from another origin: `by` added to them. `O(1)`.
    pub(super) fn moved(self, by: Point) -> StreetSide {
        StreetSide {
            rim: self.rim.map(|c| [c[0] + by[0], c[1] + by[1]]),
            ..self
        }
    }
}

/// What an edge of a cut's copy of a block is of the curb the cut does not zone (`docs/parcels.md`
/// section 20.3, step 2.1). Derived with the copy and never saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnzonedCurb {
    /// None of it: a street edge the cut zones, a curb return or the block's own land edge.
    #[default]
    No,
    /// A land edge that is a street edge of the block not zoned with the cut.
    Street,
    /// The same on the rim of a turning circle with the wide mouth (`ROAD-149`): the corner
    /// beside it is never open, however far the mouth's fillet turns.
    WideRim,
}

/// A parcel that carries a building: saved state that the split keeps exactly.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BuiltParcel {
    /// The saved polygon, in the block's millimetre frame.
    pub polygon: Vec<Point>,
}

/// What the split is given for one block, in the block maker's own writing.
///
/// The outline may run either way round and start anywhere; [`Block::new`] normalises it. The
/// profile is not part of the block: it is passed beside it, so one block can be cut again with
/// another profile when its paint changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockInput {
    /// Stable key of the block. Must not depend on the outline's coordinates.
    pub key: u64,
    /// The land outline: a simple polygon without holes on the millimetre lattice. Edge `i` runs
    /// from vertex `i` to vertex `i + 1` (the last edge back to vertex 0).
    pub outline: Vec<Point>,
    /// Kind of each edge; as long as `outline`.
    pub edge_kind: Vec<EdgeKind>,
    /// For each edge the index of its street side in `sides`, or [`NO_SIDE`]; as long as
    /// `outline`. Read for street edges only: the label of any other edge is ignored.
    pub edge_side: Vec<u32>,
    /// The street sides. Every side must hold at least one street edge, and its edges must be
    /// one unbroken run of the outline (or the whole outline).
    pub sides: Vec<StreetSide>,
    /// Built parcels on this block's land.
    pub built: Vec<BuiltParcel>,
    /// The outer street corners the block maker marked (`docs/parcels.md` section 3.9, round
    /// P80): each the first and the last vertex of a corner's rounding, in the direction in
    /// which `outline` is written, the rounding running from the first to the last. A mark is
    /// derived with the block and never saved. A mark whose two points are not both vertices
    /// of the outline names nothing here and is dropped by [`Block::new`].
    pub corners: Vec<[Point; 2]>,
}

/// Why [`Block::new`] refused an input. A refused block gets no parcels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockError {
    /// The outline has fewer than three vertices.
    TooFewVertices,
    /// `edge_kind` or `edge_side` is not as long as the outline.
    LengthMismatch,
    /// The outline is wider or taller than [`MAX_BLOCK_EXTENT_MM`].
    TooWide,
    /// The street edge with this index (in the input's own numbering) names no side, or a side
    /// that is not in `sides`.
    StreetEdgeWithoutSide(u32),
    /// The side with this index holds no street edge.
    EmptySide(u32),
    /// The edges of the side with this index are not one unbroken run of the outline.
    SideNotContiguous(u32),
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BlockError::TooFewVertices => write!(f, "outline has fewer than three vertices"),
            BlockError::LengthMismatch => write!(f, "edge arrays are not as long as the outline"),
            BlockError::TooWide => write!(f, "block is more than 2 km across"),
            BlockError::StreetEdgeWithoutSide(e) => write!(f, "street edge {e} has no side"),
            BlockError::EmptySide(s) => write!(f, "side {s} holds no street edge"),
            BlockError::SideNotContiguous(s) => write!(f, "side {s} is not one unbroken run"),
        }
    }
}

impl std::error::Error for BlockError {}

/// One street side of a normalised [`Block`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockSide {
    /// First edge of the side's run, in the normalised outline.
    pub first_edge: u32,
    /// Number of edges in the run. The run may pass the end of the outline's edge list and go on
    /// at edge 0.
    pub edge_count: u32,
    /// The side is the whole outline. Its run then starts at edge 0, the smallest vertex.
    pub closed: bool,
    /// Stable key of the side's start in the normalised (counter-clockwise) direction.
    pub start_key: u64,
    /// Stable key of the side's end in the normalised direction.
    pub end_key: u64,
    /// The side goes round the end of a dead-end road.
    pub dead_end: bool,
    /// The side is a turning circle's rim: its disc's centre ([`StreetSide::rim`]).
    pub rim: Option<Point>,
}

/// A block as every step of the split reads it: checked and in normal form.
///
/// Normal form: the outline is counter-clockwise (when its area is not zero) and starts at its
/// smallest vertex; the sides are ordered by their start vertex; an edge that is no street edge
/// has no side; built parcels are counter-clockwise. Fields are read through the getters, so a
/// block cannot be put out of normal form from outside the module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub(super) key: u64,
    pub(super) outline: Vec<Point>,
    pub(super) edge_kind: Vec<EdgeKind>,
    pub(super) edge_side: Vec<u32>,
    pub(super) sides: Vec<BlockSide>,
    pub(super) built: Vec<BuiltParcel>,
    pub(super) corners: Vec<[u32; 2]>,
}

impl Block {
    /// Checks an input and puts it into normal form.
    ///
    /// The steps, in this order:
    /// 1. sizes, and the 2 km extent;
    /// 2. a clockwise outline is reversed: edge `j` of the reversed outline is edge
    ///    `n - 2 - j` (mod `n`) of the input, and each side's start and end keys change places;
    /// 3. the outline is turned to start at its smallest vertex;
    /// 4. each side's run is found (a side on every edge is closed and starts at vertex 0), and
    ///    the sides are ordered by their start vertex;
    /// 5. a clockwise built parcel is reversed; nothing else about a built parcel changes;
    /// 6. each corner mark becomes the indices of its two vertices in the normalised outline
    ///    (their order swapped when the outline was reversed); a mark that names no two
    ///    distinct vertices is dropped, and the marks are ordered by their first vertex.
    ///
    /// The outline is not tested for being simple here: a block maker owes that, and the split's
    /// own tests refuse what a bad outline produces.
    ///
    /// `O(n + s log s + n k)` for `n` vertices, `s` sides and `k` corner marks.
    pub fn new(input: &BlockInput) -> Result<Block, BlockError> {
        let n = input.outline.len();
        if n < 3 {
            return Err(BlockError::TooFewVertices);
        }
        if input.edge_kind.len() != n || input.edge_side.len() != n {
            return Err(BlockError::LengthMismatch);
        }
        let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
        for p in &input.outline {
            for c in 0..2 {
                lo[c] = lo[c].min(p[c]);
                hi[c] = hi[c].max(p[c]);
            }
        }
        // checked: a wild input must be refused, not overflow
        for c in 0..2 {
            match hi[c].checked_sub(lo[c]) {
                Some(extent) if extent <= MAX_BLOCK_EXTENT_MM => {}
                _ => return Err(BlockError::TooWide),
            }
        }
        for e in 0..n {
            if input.edge_kind[e] == EdgeKind::Street
                && input.edge_side[e] as usize >= input.sides.len()
            {
                return Err(BlockError::StreetEdgeWithoutSide(e as u32));
            }
        }

        // Steps 2 and 3 as one index map: normalised vertex `j` is input vertex `vertex_at(j)`,
        // normalised edge `j` is input edge `edge_at(j)`.
        let clockwise = twice_area(&input.outline) < 0;
        let oriented = |j: usize| if clockwise { n - 1 - j } else { j };
        let start = (0..n)
            .min_by_key(|&j| input.outline[oriented(j)])
            .unwrap_or(0);
        let vertex_at = |j: usize| oriented((j + start) % n);
        let edge_at = |j: usize| {
            let o = (j + start) % n;
            if clockwise { (2 * n - 2 - o) % n } else { o }
        };

        let outline: Vec<Point> = (0..n).map(|j| input.outline[vertex_at(j)]).collect();
        let edge_kind: Vec<EdgeKind> = (0..n).map(|j| input.edge_kind[edge_at(j)]).collect();
        // side labels still in the input's numbering; only street edges keep one
        let label: Vec<u32> = (0..n)
            .map(|j| {
                if edge_kind[j] == EdgeKind::Street {
                    input.edge_side[edge_at(j)]
                } else {
                    NO_SIDE
                }
            })
            .collect();

        // Step 4. One pass: per side, how many edges carry it and where its run starts.
        let side_count = input.sides.len();
        let mut edges_of = vec![0u32; side_count];
        let mut run_start = vec![NO_SIDE; side_count];
        for e in 0..n {
            let s = label[e];
            if s == NO_SIDE {
                continue;
            }
            edges_of[s as usize] += 1;
            if label[(e + n - 1) % n] != s {
                if run_start[s as usize] != NO_SIDE {
                    return Err(BlockError::SideNotContiguous(s));
                }
                run_start[s as usize] = e as u32;
            }
        }
        let mut sides = Vec::with_capacity(side_count);
        // (start vertex, input index) decides the order; the input index only parts two sides
        // that start at the same vertex, which a simple outline does not have
        let mut order: Vec<(Point, u32)> = Vec::with_capacity(side_count);
        for s in 0..side_count {
            if edges_of[s] == 0 {
                return Err(BlockError::EmptySide(s as u32));
            }
            // no run start: every edge carries this side, the whole outline is one street
            let closed = run_start[s] == NO_SIDE;
            let first_edge = if closed { 0 } else { run_start[s] };
            let given = input.sides[s];
            let (start_key, end_key) = if clockwise {
                (given.end_key, given.start_key)
            } else {
                (given.start_key, given.end_key)
            };
            order.push((outline[first_edge as usize], s as u32));
            sides.push(BlockSide {
                first_edge,
                edge_count: edges_of[s],
                closed,
                start_key,
                end_key,
                dead_end: given.dead_end,
                rim: given.rim,
            });
        }
        order.sort_unstable();
        let mut new_index = vec![NO_SIDE; side_count];
        for (rank, &(_, s)) in order.iter().enumerate() {
            new_index[s as usize] = rank as u32;
        }
        let sides: Vec<BlockSide> = order.iter().map(|&(_, s)| sides[s as usize]).collect();
        let edge_side: Vec<u32> = label
            .iter()
            .map(|&s| {
                if s == NO_SIDE {
                    NO_SIDE
                } else {
                    new_index[s as usize]
                }
            })
            .collect();

        // Step 5.
        let built = input
            .built
            .iter()
            .map(|b| {
                let mut polygon = b.polygon.clone();
                if twice_area(&polygon) < 0 {
                    polygon.reverse();
                }
                BuiltParcel { polygon }
            })
            .collect();

        // Step 6.
        let corners = normal_corners(&input.corners, &outline, clockwise);

        Ok(Block {
            key: input.key,
            outline,
            edge_kind,
            edge_side,
            sides,
            built,
            corners,
        })
    }

    /// The block's stable key.
    pub fn key(&self) -> u64 {
        self.key
    }

    /// The outline in normal form: counter-clockwise from its smallest vertex.
    pub fn outline(&self) -> &[Point] {
        &self.outline
    }

    /// Kind of each edge of the normalised outline.
    pub fn edge_kinds(&self) -> &[EdgeKind] {
        &self.edge_kind
    }

    /// For each edge of the normalised outline its side's index in [`Block::sides`], or
    /// [`NO_SIDE`] for an edge that is no street edge.
    pub fn edge_sides(&self) -> &[u32] {
        &self.edge_side
    }

    /// The street sides, ordered by their start vertex.
    pub fn sides(&self) -> &[BlockSide] {
        &self.sides
    }

    /// Whether edge `e` lies on a turning circle's rim ([`BlockSide::rim`]). `O(1)`.
    pub fn on_rim(&self, e: usize) -> bool {
        (self.sides.get(self.edge_side[e] as usize)).is_some_and(|s| s.rim.is_some())
    }

    /// The built parcels, counter-clockwise, in the input's order.
    pub fn built(&self) -> &[BuiltParcel] {
        &self.built
    }

    /// The two ends of edge `e`: vertex `e` and the vertex after it.
    pub fn edge(&self, e: usize) -> (Point, Point) {
        (self.outline[e], self.outline[(e + 1) % self.outline.len()])
    }

    /// The outer street corners the block maker marked (`docs/parcels.md` section 3.9, round
    /// P80): per mark the vertex its rounding starts at and the one it ends at, counter-clockwise
    /// round the outline, ordered by the first. Whether a mark is live is the kernel's to decide.
    pub fn corners(&self) -> &[[u32; 2]] {
        &self.corners
    }

    /// The marks as [`BlockInput::corners`] states them: each mark's two vertices, in the
    /// normalised outline's direction. `O(k)` for `k` marks.
    pub fn corner_points(&self) -> Vec<[Point; 2]> {
        (self.corners.iter())
            .map(|c| c.map(|v| self.outline[v as usize]))
            .collect()
    }
}

// Step 6 of `Block::new`: each mark of `given` (in the input's direction, `clockwise` when the
// input ran clockwise) as the indices of its two vertices in the normalised `outline`, ordered
// by the first; a mark whose points are not two distinct vertices is dropped, and a repeat is
// kept once. `O(n k + k log k)` for `n` vertices and `k` marks; no allocation without a mark.
fn normal_corners(given: &[[Point; 2]], outline: &[Point], clockwise: bool) -> Vec<[u32; 2]> {
    if given.is_empty() {
        return Vec::new();
    }
    let at = |p: Point| outline.iter().position(|&q| q == p).map(|i| i as u32);
    let mut corners: Vec<[u32; 2]> = (given.iter())
        .filter_map(|&[first, last]| {
            let (first, last) = if clockwise {
                (last, first)
            } else {
                (first, last)
            };
            let (first, last) = (at(first)?, at(last)?);
            (first != last).then_some([first, last])
        })
        .collect();
    corners.sort_unstable();
    corners.dedup();
    corners
}

/// Which of the two split methods a profile asks for (`docs/parcels.md` section 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SplitMethod {
    /// Rows of parcels along streets: houses, row houses and apartment blocks.
    Strips,
    /// Halving by oriented rectangles: shops, city centre, industry.
    BoxSplit,
}

/// The values the split reads for a land use (`docs/parcels.md` section 5). Lengths are whole
/// millimetres, the area is whole square millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Profile {
    /// Mixed into the hashed widths of the strips, so two profiles cut one street differently.
    pub id: u64,
    /// The split method.
    pub method: SplitMethod,
    /// Width `W` of the building rectangle: the least frontage of a parcel.
    pub rect_width: i64,
    /// Depth `D` of the building rectangle.
    pub rect_depth: i64,
    /// Middle width of a parcel along a street (strips).
    pub middle_width: i64,
    /// Largest move of a hashed width away from the middle width (strips).
    pub width_spread: i64,
    /// Greatest width of a parcel along a street (strips).
    pub greatest_width: i64,
    /// How far a strip reaches from its street (strips).
    pub depth: i64,
    /// Greatest area `Amax`, the grain: a larger piece is cut again. For the strips this is the
    /// re-cut limit, greatest width times depth.
    pub greatest_area: i64,
    /// Least frontage of a parcel at a dead end (strips).
    pub drive_width: i64,
}

/// Least frontage of a parcel at a dead end in every profile so far: 5 m.
pub const DRIVE_WIDTH_MM: i64 = 5_000;

impl Profile {
    /// A strips profile. The greatest area is set to the re-cut limit, greatest width times
    /// depth, and the drive width to [`DRIVE_WIDTH_MM`].
    pub const fn strips(
        id: u64,
        rect_width: i64,
        rect_depth: i64,
        middle_width: i64,
        width_spread: i64,
        greatest_width: i64,
        depth: i64,
    ) -> Profile {
        Profile {
            id,
            method: SplitMethod::Strips,
            rect_width,
            rect_depth,
            middle_width,
            width_spread,
            greatest_width,
            depth,
            greatest_area: greatest_width * depth,
            drive_width: DRIVE_WIDTH_MM,
        }
    }

    /// A box-split profile: the building rectangle and the grain. The strips' values are zero.
    pub const fn box_split(
        id: u64,
        rect_width: i64,
        rect_depth: i64,
        greatest_area: i64,
    ) -> Profile {
        Profile {
            id,
            method: SplitMethod::BoxSplit,
            rect_width,
            rect_depth,
            middle_width: 0,
            width_spread: 0,
            greatest_width: 0,
            depth: 0,
            greatest_area,
            drive_width: DRIVE_WIDTH_MM,
        }
    }

    /// Houses: 18 x 22 m (the user's decision of 2026-12-08: the smallest generated house plot,
    /// 17.70 x 21.44 m, with a margin), widths 18 to 28 m round 23 m, at most 40 m, strips 40 m
    /// deep.
    pub const HOUSES: Profile = Profile::strips(1, 18_000, 22_000, 23_000, 5_000, 40_000, 40_000);
    /// Apartment blocks: 30 x 30 m, widths 30 to 40 m round 35 m, at most 60 m, strips 40 m deep
    /// (`PARCEL-86`, `docs/parcels.md` 20.34, the user's decision of 2026-12-22): rows along the
    /// street as houses have, each parcel for the narrowest apartment house, whose need is the
    /// rectangle; a wider one takes two or three neighbours (section 10.2).
    pub const APARTMENTS: Profile =
        Profile::strips(17, 30_000, 30_000, 35_000, 5_000, 60_000, 40_000);
    /// City centre: 24.71 x 15 m, grain 1,300 m2 (placeholder values).
    pub const CITY: Profile = Profile::box_split(12, 24_710, 15_000, 1_300_000_000);
    /// Industry: 24.2 x 31.0 m, the least generated plot of a factory the user's pack has (the
    /// small bakery's, 24.150 x 30.956 m, rounded up to whole 100 mm; `PARCEL-105`,
    /// `docs/parcels.md` 21.4; a placeholder of 21.1 x 27.5 m before), so no parcel is cut that
    /// no factory fits. Grain 8,000 m2, sized for the largest factory (`PARCEL-42` round UN2,
    /// `docs/parcels.md` 20.33 point 8, the user's decision of 2026-12-12).
    ///
    /// The grain's rule: twice the widest factory need along the street times the depth of
    /// open land zoned for a box-split land use, rounded up to whole 500 m2. The widest need of
    /// the shipped pack and of the user's pack is the food processing factory's, 65.17 m (its
    /// depth 52.25 m), and open land is 60.5 m deep (`APRON_DEPTH_MM`): 2 x 65.17 x 60.5 =
    /// 7,886 m2, so 8,000 m2. Why twice: the box split keeps a piece of at most the grain and
    /// cuts a larger one in two, so a run of open land ends in parcels of about half the grain
    /// to the whole of it, and half the grain at that depth is the widest factory's frontage;
    /// a factory then lands on one parcel and its lot leaves the rest free (20.28). A hashed
    /// cut off the middle can leave a narrower parcel, and a pack with a wider factory gets
    /// joined plots for it, as every factory did before. The rectangle is the least frontage of a
    /// parcel and the least frontage the rest of a lot must keep (20.28 rule 4).
    pub const INDUSTRY: Profile = Profile::box_split(13, 24_200, 31_000, 8_000_000_000);
    /// Shops: 23.35 x 32.5 m, grain 2,200 m2 (placeholder values).
    pub const SHOPS: Profile = Profile::box_split(16, 23_350, 32_500, 2_200_000_000);
}

/// How a parcel of the output came about. The letter is what the geometry hash writes for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParcelKind {
    /// A strips parcel, judged by the building rectangle at its street frontage.
    Strip,
    /// A strips parcel at the end of a dead-end road: drive-width frontage, the building
    /// rectangle anywhere in it.
    DeadEnd,
    /// A strips parcel on a turning circle's rim (`ROAD-149`): a wedge between radial side lines,
    /// judged by the building rectangle at its rim. A house or an apartment block stands on one
    /// alone; it joins no neighbour.
    Rim,
    /// A box-split parcel; also a piece of a large strips parcel that the box split cut again.
    Box,
    /// A built parcel, passed through unchanged.
    Built,
}

impl ParcelKind {
    /// The kind's letter in a geometry hash line.
    pub const fn code(self) -> char {
        match self {
            ParcelKind::Strip => 'R',
            ParcelKind::DeadEnd => 'Y',
            ParcelKind::Rim => 'W',
            ParcelKind::Box => 'Q',
            ParcelKind::Built => 'P',
        }
    }
}

/// One parcel of a split's output.
///
/// `anchor`, `front_start`, `front_end` and `pieces` say where on its street the parcel stands.
/// They are part of the geometry hash (`docs/parcels.md` section 13), so a method must fill
/// them exactly as stated here.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Parcel {
    /// The polygon, counter-clockwise. A strips parcel begins with its whole curb; a box-split
    /// parcel begins at its smallest vertex; a built parcel is its saved polygon.
    pub polygon: Vec<Point>,
    /// How the parcel came about.
    pub kind: ParcelKind,
    /// Strips: the start vertex of the parcel's street side. Box split: the polygon's first
    /// vertex. Built: `[i64::MIN, i64::MIN]`.
    pub anchor: Point,
    /// Strips: where the parcel's frontage starts, as a length along its side from the side's
    /// start. Box split and built: 0.
    pub front_start: i64,
    /// Strips: where the frontage ends, measured the same way. Box split: the parcel's street
    /// frontage as the split counted it, the summed rounded lengths of its edges that are parts
    /// of street edges of the outline, blocked stretches left out. Built: 0.
    pub front_end: i64,
    /// Strips: how many pieces of frontage the parcel was joined from. Box split: 1. Built: 0.
    pub pieces: u32,
}

impl Parcel {
    /// The output record of a built parcel: the saved polygon with the fixed values the hash
    /// expects for one.
    pub fn built(parcel: &BuiltParcel) -> Parcel {
        Parcel {
            polygon: parcel.polygon.clone(),
            kind: ParcelKind::Built,
            anchor: [i64::MIN, i64::MIN],
            front_start: 0,
            front_end: 0,
            pieces: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A 60 x 40 m block: streets on the bottom (side 0) and the right (side 1), a curb return
    // between them, land edges on the top and the left.
    fn input() -> BlockInput {
        BlockInput {
            corners: Vec::new(),
            key: 77,
            outline: vec![
                [0, 0],
                [58_000, 0],
                [60_000, 2_000],
                [60_000, 40_000],
                [0, 40_000],
            ],
            edge_kind: vec![
                EdgeKind::Street,
                EdgeKind::CurbReturn,
                EdgeKind::Street,
                EdgeKind::Land,
                EdgeKind::Land,
            ],
            edge_side: vec![0, NO_SIDE, 1, NO_SIDE, 5],
            sides: vec![
                StreetSide {
                    start_key: 10,
                    end_key: 11,
                    dead_end: false,
                    rim: None,
                },
                StreetSide {
                    start_key: 20,
                    end_key: 21,
                    dead_end: true,
                    rim: None,
                },
            ],
            built: vec![BuiltParcel {
                polygon: vec![[0, 0], [0, 10], [10, 10], [10, 0]],
            }],
        }
    }

    // The same block written from vertex `rot` on, the other way round when `reverse`, with the
    // two side labels changed over when `swap`.
    fn rewritten(base: &BlockInput, rot: usize, reverse: bool, swap: bool) -> BlockInput {
        let n = base.outline.len();
        let mut out = base.clone();
        let label = |s: u32| if swap && s < 2 { 1 - s } else { s };
        if swap {
            out.sides.swap(0, 1);
        }
        for j in 0..n {
            let (v, e) = if reverse {
                // vertex j of the reversed ring is vertex n - 1 - j; its edge j is edge n - 2 - j
                ((2 * n - 1 - j - rot) % n, (3 * n - 2 - j - rot) % n)
            } else {
                ((j + rot) % n, (j + rot) % n)
            };
            out.outline[j] = base.outline[v];
            out.edge_kind[j] = base.edge_kind[e];
            out.edge_side[j] = label(base.edge_side[e]);
        }
        if reverse {
            for s in out.sides.iter_mut() {
                std::mem::swap(&mut s.start_key, &mut s.end_key);
            }
        }
        out
    }

    #[test]
    fn normal_form_of_a_plain_block() {
        let b = Block::new(&input()).unwrap();
        assert_eq!(b.outline()[0], [0, 0]);
        assert_eq!(b.key(), 77);
        assert_eq!(b.edge_sides(), &[0, NO_SIDE, 1, NO_SIDE, NO_SIDE]);
        assert_eq!(
            b.sides()[0],
            BlockSide {
                first_edge: 0,
                edge_count: 1,
                closed: false,
                start_key: 10,
                end_key: 11,
                dead_end: false,
                rim: None
            }
        );
        assert_eq!(b.sides()[1].first_edge, 2);
        assert!(b.sides()[1].dead_end);
        assert_eq!(b.edge(4), ([0, 40_000], [0, 0]));
        // the built parcel was written clockwise and comes out counter-clockwise
        assert_eq!(
            b.built()[0].polygon,
            vec![[10, 0], [10, 10], [0, 10], [0, 0]]
        );
    }

    #[test]
    fn every_writing_of_a_block_gives_one_normal_form() {
        let base = input();
        let want = Block::new(&base).unwrap();
        for rot in 0..base.outline.len() {
            for reverse in [false, true] {
                for swap in [false, true] {
                    let got = Block::new(&rewritten(&base, rot, reverse, swap)).unwrap();
                    assert_eq!(got, want, "rot {rot} reverse {reverse} swap {swap}");
                }
            }
        }
    }

    #[test]
    fn a_side_on_every_edge_is_closed_and_starts_at_the_smallest_vertex() {
        let ring = BlockInput {
            corners: Vec::new(),
            key: 1,
            outline: vec![[5, 5], [0, 9], [-4, 0], [3, -2]],
            edge_kind: vec![EdgeKind::Street; 4],
            edge_side: vec![0; 4],
            sides: vec![StreetSide {
                start_key: 3,
                end_key: 4,
                dead_end: false,
                rim: None,
            }],
            built: vec![],
        };
        let b = Block::new(&ring).unwrap();
        assert_eq!(b.outline()[0], [-4, 0]);
        let s = b.sides()[0];
        assert!(s.closed);
        assert_eq!((s.first_edge, s.edge_count), (0, 4));
        assert_eq!((s.start_key, s.end_key), (3, 4));
        // written the other way round, the keys change places
        let mut cw = ring.clone();
        cw.outline.reverse();
        let s = Block::new(&cw).unwrap().sides()[0];
        assert!(s.closed);
        assert_eq!((s.start_key, s.end_key), (4, 3));
    }

    #[test]
    fn a_run_may_pass_the_end_of_the_edge_list() {
        let mut inp = input();
        // the left edge joins side 0: its run is now edge 4, then edge 0
        inp.edge_kind[4] = EdgeKind::Street;
        inp.edge_side[4] = 0;
        let b = Block::new(&inp).unwrap();
        let s = b.sides().iter().find(|s| s.start_key == 10).unwrap();
        assert_eq!((s.first_edge, s.edge_count, s.closed), (4, 2, false));
    }

    #[test]
    fn bad_inputs_are_refused() {
        let mut few = input();
        few.outline.truncate(2);
        assert_eq!(Block::new(&few), Err(BlockError::TooFewVertices));

        let mut short = input();
        short.edge_kind.pop();
        assert_eq!(Block::new(&short), Err(BlockError::LengthMismatch));

        let mut wide = input();
        wide.outline[3][1] = MAX_BLOCK_EXTENT_MM + 1;
        assert_eq!(Block::new(&wide), Err(BlockError::TooWide));
        wide.outline[3][1] = MAX_BLOCK_EXTENT_MM;
        assert!(Block::new(&wide).is_ok());
        wide.outline[3] = [i64::MAX, i64::MIN];
        wide.outline[0] = [i64::MIN, i64::MAX];
        assert_eq!(Block::new(&wide), Err(BlockError::TooWide));

        let mut unnamed = input();
        unnamed.edge_side[2] = NO_SIDE;
        assert_eq!(
            Block::new(&unnamed),
            Err(BlockError::StreetEdgeWithoutSide(2))
        );

        let mut empty = input();
        empty.edge_side[2] = 0;
        // side 0 now has two runs (edges 0 and 2), and side 1 no edge; the broken run is met first
        assert_eq!(Block::new(&empty), Err(BlockError::SideNotContiguous(0)));
        empty.edge_kind[2] = EdgeKind::Land;
        assert_eq!(Block::new(&empty), Err(BlockError::EmptySide(1)));
    }

    #[test]
    fn the_shipped_profiles_hold_the_values_in_force() {
        let h = Profile::HOUSES;
        assert_eq!(h.method, SplitMethod::Strips);
        assert_eq!((h.rect_width, h.rect_depth), (18_000, 22_000));
        // the re-cut limit: greatest width x depth = 1,600 m2
        assert_eq!(h.greatest_area, 1_600_000_000);
        assert_eq!(h.drive_width, 5_000);
        assert_eq!(Profile::SHOPS.method, SplitMethod::BoxSplit);
        // round UN2 (`PARCEL-42`): the industry grain sized for the largest factory, was
        // 2,000 m2; `PARCEL-105`: the rectangle the least factory plot's, was 21,100 x 27,500
        assert_eq!(Profile::INDUSTRY.greatest_area, 8_000_000_000);
        assert_eq!((Profile::INDUSTRY.rect_width, Profile::INDUSTRY.rect_depth), (24_200, 31_000));
        assert_eq!(EdgeKind::from_code(2), Some(EdgeKind::CurbReturn));
        assert_eq!(EdgeKind::from_code(3), None);
    }
}

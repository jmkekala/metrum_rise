// SPDX-License-Identifier: GPL-3.0-or-later

//! The land of a zoned block that is in no parcel, piece by piece, and why (`docs/parcels.md`
//! section 20, the review of 2026-12-09): what the agent tool reports beside the parcels and
//! what the review's sweep counts. A reader only: it cuts nothing and changes no product.

use super::super::blocks::overlay::{Shape, difference, intersection};
use super::super::blocks::{RoadBlock, claim_shapes};
use super::super::geom::{cross, dot, len2, round_len, sub, twice_area};
use super::super::types::{Block, EdgeKind, Point, SplitMethod};
use super::cut::{Cut, FrontageCut};
use super::matching::{BlockZoning, edge_length, edge_starts};

/// Why a piece of a zoned block's land is in no parcel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leftover {
    /// The land lies in what a cut gave the kernel (the strips' claim at their depth, the box
    /// split's roots) and the kernel made no parcel of it: a group or a piece that failed its
    /// tests, or a remainder of the split.
    Left(Cut),
    /// The land fronts zoned curb (at least a metre of it) but no cut was given it: an earlier
    /// cut's claim without a parcel there, or land a cut's reach did not lay.
    ZonedNotGiven,
    /// The land fronts curb that is not zoned with a land use (unzoned or kept empty) and lies
    /// in no cut's land, or in a strips cut's claim with no zoned curb before it (at least a
    /// metre of unzoned curb, under a metre of zoned: the land past a strip's square end at a
    /// run's closed corner, round U5): decision 8 of section 20.1.
    Unzoned,
    /// The land fronts no curb and lies in no cut's land: behind the strips' depth or beyond
    /// the box split's reach.
    Behind,
}

/// How much of a piece's boundary lies on the block's outline, by what the outline is there,
/// in millimetres (each edge's length rounded).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fronts {
    /// On street edges zoned with a land use.
    pub zoned_mm: i64,
    /// On street edges not zoned with a land use: unzoned or kept empty.
    pub unzoned_mm: i64,
    /// On curb returns.
    pub curb_return_mm: i64,
    /// On land edges.
    pub land_mm: i64,
}

/// One connected piece of a zoned block's land in no parcel, in the block's frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unparcelled {
    /// The outer ring, counter-clockwise from its smallest vertex.
    pub outer: Vec<Point>,
    /// Its holes (parcels or land of another class it surrounds), clockwise.
    pub holes: Vec<Vec<Point>>,
    /// Twice its area, holes taken off, in square millimetres.
    pub twice_area: i128,
    /// Its perimeter, outer ring and holes, each edge rounded to the millimetre.
    pub perimeter_mm: i64,
    /// Its boundary on the block's outline.
    pub fronts: Fronts,
    /// Why it is in no parcel.
    pub why: Leftover,
}

/// The land of `block` that no parcel of `cut` (free or built) covers, by
/// [`Leftover`]: first what each cut gave the kernel less every parcel, then the rest of the
/// block less that land and every parcel. `zoning` is the block's zoning `cut` was made by.
/// `None` when the overlay is out of range.
///
/// `O((n + P + G) log (n + P + G))` for the two overlays of the block's `n` outline vertices,
/// the parcels' `P` vertices and the given land's `G`, then `O(q n)` to read the boundary of
/// the pieces' `q` vertices against the outline.
pub fn unparcelled(
    block: &RoadBlock,
    zoning: &BlockZoning,
    cut: &FrontageCut,
) -> Option<Vec<Unparcelled>> {
    let whole = Block::new(&block.input).ok()?;
    let origin = whole.outline()[0];
    let ccw = |p: &[Point]| {
        let mut p = p.to_vec();
        if twice_area(&p) < 0 {
            p.reverse();
        }
        p
    };
    let parcels: Vec<Vec<Point>> = cut.parcels.iter().map(|p| ccw(&p.polygon)).collect();
    // what each cut gave the kernel: the strips' claim at their depth (they are given the whole
    // copy and stop there), the box split's roots
    let mut given: Vec<(Cut, Vec<Vec<Point>>)> = Vec::new();
    for record in &cut.cuts {
        let mut land = Vec::new();
        if record.cut.profile().method == SplitMethod::Strips {
            let input = super::cut::input_of(&record.copy);
            claim_shapes(
                &input,
                &record.unzoned,
                record.cut.profile().depth,
                &mut land,
            );
        } else {
            for part in cut.parts.iter().filter(|p| p.cut == record.cut) {
                land.push(ccw(part.block.outline()));
            }
        }
        // a later cut's land excludes the earlier cuts' (section 20.3, step 2.3)
        let earlier: Vec<Vec<Point>> = given.iter().flat_map(|g| g.1.iter().cloned()).collect();
        let clipped = difference(origin, &land, &earlier)?;
        given.push((record.cut, rings(&clipped)));
    }
    let starts = edge_starts(&whole);
    let mut out = Vec::new();
    let outline = [whole.outline().to_vec()];
    for (c, land) in &given {
        // the strips' claim reaches past the block's corners: cut to the block
        let left = rings(&difference(origin, land, &parcels)?);
        for shape in intersection(origin, &left, &outline)? {
            out.push(piece(&whole, zoning, &starts, shape, Some(*c)));
        }
    }
    let mut taken: Vec<Vec<Point>> = given.into_iter().flat_map(|g| g.1).collect();
    taken.extend(parcels);
    for shape in difference(origin, &outline, &taken)? {
        out.push(piece(&whole, zoning, &starts, shape, None));
    }
    Some(out)
}

// The contours of shapes, outer rings and holes, read by the non-zero rule as the overlay gave
// them.
fn rings(shapes: &[Shape]) -> Vec<Vec<Point>> {
    (shapes.iter())
        .flat_map(|s| std::iter::once(s.outer.clone()).chain(s.holes.iter().cloned()))
        .collect()
}

// One piece, its measures and its class.
fn piece(
    whole: &Block,
    zoning: &BlockZoning,
    starts: &[i64],
    shape: Shape,
    cut: Option<Cut>,
) -> Unparcelled {
    let mut fronts = Fronts::default();
    let mut perimeter_mm = 0;
    // the holes run clockwise: their negative areas come off the outer ring's
    let mut area = 0;
    for ring in std::iter::once(&shape.outer).chain(&shape.holes) {
        area += twice_area(ring);
        let m = ring.len();
        for i in 0..m {
            let (p, q) = (ring[i], ring[(i + 1) % m]);
            let l = round_len(len2(sub(q, p)));
            perimeter_mm += l;
            add_front(whole, zoning, starts, p, q, l, &mut fronts);
        }
    }
    // land of a strips cut's claim that fronts unzoned curb and no zoned curb is land the
    // strips stop short of by their rule, not a group that failed: at a run's closed corner
    // (7.3 step 2, round U5) they end square at the street's end and the claim's corner reaches
    // past it to the next curb
    let strips_stop = |c: Cut| {
        c.profile().method == SplitMethod::Strips
            && fronts.zoned_mm < 1_000
            && fronts.unzoned_mm >= 1_000
    };
    let why = match cut {
        Some(c) if strips_stop(c) => Leftover::Unzoned,
        Some(c) => Leftover::Left(c),
        None if fronts.zoned_mm >= 1_000 => Leftover::ZonedNotGiven,
        None if fronts.unzoned_mm >= 1_000 => Leftover::Unzoned,
        None => Leftover::Behind,
    };
    Unparcelled {
        outer: shape.outer,
        holes: shape.holes,
        twice_area: area,
        perimeter_mm,
        fronts,
        why,
    }
}

// Adds the edge `p -> q` (`l` long) to `fronts` when it lies on an outline edge of the block
// (both ends within the lattice rounding of its line and inside its extent): by the edge's
// kind, and for a street edge by the zoning at the edge's middle along its side.
fn add_front(
    whole: &Block,
    zoning: &BlockZoning,
    starts: &[i64],
    p: Point,
    q: Point,
    l: i64,
    fronts: &mut Fronts,
) {
    for (e, &start) in starts.iter().enumerate() {
        let (a, b) = whole.edge(e);
        let d = sub(b, a);
        let l2 = len2(d);
        let on = |x: Point| {
            let c = cross(d, sub(x, a));
            let t = dot(sub(x, a), d);
            c * c <= 2 * l2 && (0..=l2).contains(&t)
        };
        if !on(p) || !on(q) {
            continue;
        }
        match whole.edge_kinds()[e] {
            EdgeKind::Land => fronts.land_mm += l,
            EdgeKind::CurbReturn => fronts.curb_return_mm += l,
            EdgeKind::Street => {
                let side = whole.edge_sides()[e] as usize;
                let t = dot(sub([(p[0] + q[0]) / 2, (p[1] + q[1]) / 2], a), d);
                let at = start + (t * i128::from(edge_length(whole, e)) / l2) as i64;
                let zoned = (zoning.sides.get(side).into_iter().flatten())
                    .any(|z| z.start <= at && at < z.end && z.value.land_use().is_some());
                if zoned {
                    fronts.zoned_mm += l;
                } else {
                    fronts.unzoned_mm += l;
                }
            }
        }
        return;
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The box split (`docs/parcels.md` sections 8 and 9.2): the split method for large-lot land
//! (apartment blocks, shops, city centre, industry).
//!
//! A piece of land is fitted with its smallest oriented rectangle and cut across the
//! rectangle's long side at a hashed place, again and again, until the pieces are at most the
//! profile's greatest area. Every cut must leave each piece with street frontage and room for
//! the building rectangle; built parcels are kept exactly; a parcel is output only through the
//! exact tests of [`geom`](super::geom). Integers only. Street side labels are not read.
//!
//! This file owns the order of work (section 8.3), the tests of a piece (8.5) and the split
//! tree; [`cut`] is the cut along a line (8.4), [`shape`] the rectangle of a piece and its
//! shape tests, `regions` the free land round built parcels (9.2).
//!
//! **Cost.** A block of area `A` cut to pieces of at most `Amax` has about `A / Amax` leaves
//! and twice as many pieces in its tree. Each piece of `n` vertices tries at most ten cut
//! places (two axes, five places each), and one candidate costs the cut (`O(n log n)`), the
//! simple-polygon test of its pieces (`O(n^2)`), the building rectangle (`O(f n log n)` for
//! `f` frontage edges) and the thin test (`O(n)`). The output step tests each of `k`
//! candidates against the outline of `N` vertices (`O(n N)`) and against the parcels accepted
//! before it whose boxes meet its own. So a block costs
//! `O((A / Amax) (n^2 + f n log n) + k n N)` with `n` the vertices of one piece; on the test
//! blocks that is some tens of microseconds (`docs/parcels.md` section 13.2). Test 7 of 8.5
//! (round S3, `behind`) adds, for each piece of a candidate that passes tests 1 to 6, `O(n)`
//! where the piece lies in the slab of its longest street edge, `O(r f)` where a bound by the
//! claim's convex regions (`r` of them, `f` fragment vertices) shows it clear, and else one
//! overlay, `O(n log n)` with the shapes its frontage lays; a refusal by test 7 lets the piece's other
//! candidates be tried, so a piece costs at most its ten candidates, as before.

mod behind;
pub mod cut;
pub(super) mod regions;
pub mod shape;
#[cfg(test)]
pub(crate) mod tests;

use super::check::{frontage_flags, frontage_length};
use super::geom::{
    bounds, boxes_apart, inside_land, is_simple, len2, polygons_overlap, round_len, sub, twice_area,
};
use super::hash::mix;
use super::rect::{RectScratch, rect_fit};
use super::types::{Block, EdgeKind, Parcel, ParcelKind, Point, Profile};
use behind::{BEHIND_REACH_MM, BehindScratch, behind};
use cut::{CutPiece, CutScratch, Ring, TAG_BLOCKED, cut_along_line};
use regions::{RegionInput, free_regions};
use shape::{
    OrientedBox, ShapeScratch, axis_value, frontage_box, is_thin, off_every_street_edge,
    oriented_box, sharp_corner_at, square_frontage, street_edge_box,
};

/// Irregularity in thousandths: at 1,000 the hashed cut lies between 1/4 and 3/4 of the side.
const IRREGULARITY: i128 = 1_000;
/// Snap reach: a hashed cut line within this distance of a vertex of the piece is first tried
/// through that vertex.
const SNAP_REACH_MM: i128 = 1_000;
/// Greatest length of a parcel-size piece, in thousandths of the width of its rectangle.
const LENGTH_LIMIT: i64 = 4_000;
/// Deepest split tree; a guard, not a rule.
const MAX_DEPTH: u32 = 48;
/// The further cut places of an axis, in eighths of its extent: the middle, then 3/8 and 5/8.
const FURTHER_PLACES: [i128; 3] = [4, 3, 5];

/// One piece of the split tree (`docs/parcels.md` section 10.1).
///
/// The tree lists every piece the split made, parents before their children. A root is the
/// block itself, a region of free land round built parcels, or a piece of a hole cut; the
/// pieces under a leaf that went to the region step are trees of their own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNode {
    /// Index of the piece this one was cut from, or `None` for a root.
    pub parent: Option<u32>,
    /// The piece's key: the hash its cut places and its children's keys come from.
    pub key: u64,
    /// The piece's outer ring, counter-clockwise from its smallest vertex.
    pub polygon: Vec<Point>,
    /// The piece was not cut further.
    pub leaf: bool,
    /// No built parcel and no hole lies in the piece.
    pub free: bool,
    /// 0 for a leaf; else one more than the greatest height of the piece's children.
    pub height: u32,
    /// For a free leaf that became a parcel: its index in [`BoxSplit::parcels`].
    pub parcel: Option<u32>,
}

/// Counts of one split, for tests and records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoxStats {
    /// Cuts made.
    pub cuts: u32,
    /// Roots (the block, a region, a piece of a hole cut) left unbuilt: too little frontage or
    /// area, or no room for the building rectangle.
    pub unbuilt_roots: u32,
    /// Parcel candidates dropped by the final exact tests.
    pub dropped: u32,
    /// Regions of free land made round built parcels.
    pub regions: u32,
    /// Regions with a hole that went to the hole step.
    pub hole_steps: u32,
    /// Built parcels that were themselves a piece of the split tree.
    pub built_leaves: u32,
    /// Pieces cut in the frame of their longest street edge, their rectangle lying more than
    /// 10 degrees off every street edge (round S2, fix G).
    pub street_frames: u32,
    /// Overlays made by test 7 of section 8.5 (round S3, fix C): pieces that do not lie in the
    /// slab of their longest street edge.
    pub behind_overlays: u32,
    /// Cuts taken although test 7 refused them, no candidate of the piece passing every test.
    pub behind_taken: u32,
    /// Candidate cuts made and put to the tests of their pieces (a candidate that could not be
    /// made is not counted). Kept in test builds only (round B3's cost probe), so the candidate
    /// loop of a game build writes nothing for it.
    #[cfg(test)]
    pub tested: u32,
    /// Pieces that tried candidate cuts, by how many they tried: entry `k` counts the pieces
    /// that tried `k` candidates (at most five an axis, so at most ten). Test builds only.
    #[cfg(test)]
    pub tried: [u32; 11],
}

/// A block's box split with its tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoxSplit {
    /// The free parcels, in output order (sorted by their vertex lists).
    pub parcels: Vec<Parcel>,
    /// Every piece of the split, parents before children.
    pub tree: Vec<TreeNode>,
    /// Counts of the run.
    pub stats: BoxStats,
}

/// Cuts one block by the box split and returns its free parcels in output order. The block's
/// built parcels are kept out of them; the caller passes those through unchanged.
///
/// The profile's `rect_width`, `rect_depth` and `greatest_area` are read, nothing else.
pub fn box_split(block: &Block, profile: &Profile) -> Vec<Parcel> {
    let mut split = Split::new(block, profile, false);
    split.run();
    split.finish().parcels
}

/// As [`box_split`], with the split tree and the run's counts. The parcels are the same; the
/// tree costs one copy of every piece's outer ring.
pub fn box_split_tree(block: &Block, profile: &Profile) -> BoxSplit {
    let mut split = Split::new(block, profile, true);
    split.run();
    split.finish()
}

/// As [`box_split_tree`], for a part of a block cut at its outer street corners
/// ([`corner_parts`](super::corner_cut::corner_parts)) whose outline edges `chords` are chords
/// (rule 5 of `PARCEL-80`): a piece that holds an edge of a chord is cut in the frame of its
/// longest frontage run, the place hashed on the run's own extent (the frame of section 7.3
/// step 14); every other piece as [`box_split_tree`] cuts it. With no chords the split is
/// [`box_split_tree`]'s, byte for byte. The cost is the box split's, plus `O(n)` per piece cut
/// to look for a chord edge among its ring's tags.
pub(super) fn box_split_tree_at_chords(
    block: &Block,
    profile: &Profile,
    chords: &[u32],
) -> BoxSplit {
    let mut split = Split::new(block, profile, true);
    if !chords.is_empty() {
        split.chord = vec![false; block.outline().len()];
        for &e in chords {
            split.chord[e as usize] = true;
        }
    }
    split.run();
    split.finish()
}

/// The strips' re-cut of a large parcel (`docs/parcels.md` section 7.3, step 14): the box
/// split of `block` (the parcel as a block of its own, its frontage edges the street) with
/// another cut frame. Every piece is cut square to the chord of its longest run of street
/// frontage ([`shape::frontage_box`]; a piece without such a run keeps its own rectangle), at
/// the middle of that run's extent, then at 3/8 and 5/8 after any refusal, then on the turned
/// axis. The snap, the tests of a piece and the output are the box split's own.
///
/// The profile's `rect_width`, `rect_depth` and `greatest_area` (for a strips profile the
/// re-cut limit) are read. The cost is the box split's.
pub(super) fn recut(block: &Block, profile: &Profile) -> Vec<Parcel> {
    let mut split = Split::new(block, profile, false);
    split.along_frontage = true;
    split.run();
    split.finish().parcels
}

// A piece of land in the split: ring 0 is the counter-clockwise outer ring, any others are
// clockwise holes (only between the region step and the hole step).
struct Piece {
    rings: Vec<Ring>,
    key: u64,
    // the built parcels inside the piece, as indices into the block's list
    built: Vec<u32>,
}

// Why a candidate cut was refused.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Refusal {
    // a piece with too little street frontage, too little area or no room for the rectangle:
    // the axis is given up
    Street,
    // a piece too long, too thin or with a sharp corner: another place on the axis is tried
    Shape,
    // a piece with land behind its own frontage's reach (test 7): another place is tried, and
    // the first such candidate is taken if none passes
    Behind,
}

const NO_NODE: u32 = u32::MAX;

// A candidate cut kept to be taken later: its pieces, the built parcels dealt to each and each
// piece's rectangle.
type KeptCut = (Vec<CutPiece>, Vec<Vec<u32>>, Vec<OrientedBox>);

struct Split<'a> {
    block: &'a Block,
    w: i64,
    d: i64,
    amax: i128,
    outline_edges: Vec<(Point, Point)>,
    street: Vec<bool>,
    built_box: Vec<[i64; 4]>,
    // the built parcels' polygons, as the region step reads them
    built_rings: Vec<&'a [Point]>,
    // parcel candidates: outer ring, its tags, the tree node
    candidates: Vec<(Vec<Point>, Vec<u32>, u32)>,
    tree: Option<Vec<TreeNode>>,
    // the tree node being cut: the parent of the pieces made now
    parent: Option<u32>,
    stats: BoxStats,
    cut: CutScratch,
    shape: ShapeScratch,
    rect: RectScratch,
    front: Vec<bool>,
    behind: BehindScratch,
    // the strips' re-cut: the cut frame follows the piece's frontage, the cut place is not
    // hashed, and every further place is tried whatever the refusal
    along_frontage: bool,
    // per outline edge, whether it is a chord of a corner cut (`PARCEL-80`); empty when none
    chord: Vec<bool>,
    // PROTOTYPE P80-D (test builds): the outline edge that is a corner part's chord
    #[cfg(test)]
    p80_chord: Option<u32>,
}

// Twice the area of a piece: its outer ring less its holes (which run clockwise).
fn piece_area(rings: &[Ring]) -> i128 {
    rings.iter().map(|r| twice_area(&r.points)).sum()
}

// Whether two vertex lists are the same closed polygon, wherever each starts.
fn same_cycle(a: &[Point], b: &[Point]) -> bool {
    let n = a.len();
    if n != b.len() || n == 0 {
        return false;
    }
    let Some(offset) = b.iter().position(|q| *q == a[0]) else {
        return false;
    };
    (0..n).all(|i| a[i] == b[(offset + i) % n])
}

impl<'a> Split<'a> {
    fn new(block: &'a Block, profile: &Profile, want_tree: bool) -> Split<'a> {
        let n = block.outline().len();
        Split {
            block,
            w: profile.rect_width,
            d: profile.rect_depth,
            amax: profile.greatest_area as i128,
            outline_edges: (0..n).map(|e| block.edge(e)).collect(),
            street: block
                .edge_kinds()
                .iter()
                .map(|&k| k == EdgeKind::Street)
                .collect(),
            built_box: block.built().iter().map(|b| bounds(&b.polygon)).collect(),
            built_rings: block.built().iter().map(|b| &b.polygon[..]).collect(),
            candidates: Vec::new(),
            tree: want_tree.then(Vec::new),
            parent: None,
            stats: BoxStats::default(),
            cut: CutScratch::default(),
            shape: ShapeScratch::default(),
            rect: RectScratch::default(),
            front: Vec::new(),
            behind: BehindScratch::default(),
            along_frontage: false,
            chord: Vec::new(),
            #[cfg(test)]
            p80_chord: super::p80::chord_edge(block),
        }
    }

    // Step 1 of section 8.3: the outline is the first piece, every edge tagged with its own
    // number, with the block's key and all built parcels.
    fn run(&mut self) {
        let n = self.block.outline().len();
        let root = Piece {
            rings: vec![Ring {
                points: self.block.outline().to_vec(),
                tags: (0..n as u32).collect(),
            }],
            key: mix(self.block.key() ^ 0xB0C5),
            built: (0..self.block.built().len() as u32).collect(),
        };
        self.start(root);
    }

    fn is_street(&self, tag: u32) -> bool {
        tag < TAG_BLOCKED && self.street[tag as usize]
    }

    // Whether a ring holds an edge of a corner cut's chord. `O(n)`, nothing when no chord.
    fn holds_chord(&self, tags: &[u32]) -> bool {
        !self.chord.is_empty()
            && (tags.iter()).any(|&t| t < TAG_BLOCKED && self.chord[t as usize])
    }

    // Street frontage of a ring: the summed rounded lengths of its edges tagged with a street
    // edge of the outline. `O(n)`.
    fn frontage(&self, points: &[Point], tags: &[u32]) -> i64 {
        let n = points.len();
        (0..n)
            .filter(|&i| self.is_street(tags[i]))
            .map(|i| round_len(len2(sub(points[(i + 1) % n], points[i]))))
            .sum()
    }

    // Whether the building rectangle fits in a ring at its tagged street frontage.
    fn fits(&mut self, ring: &Ring) -> bool {
        self.front.clear();
        for &t in &ring.tags {
            let street = self.is_street(t);
            self.front.push(street);
        }
        rect_fit(&ring.points, &self.front, self.w, self.d, &mut self.rect).is_some()
    }

    fn least_area(&self) -> i128 {
        self.w as i128 * self.d as i128
    }

    // The tests of the pieces of one candidate cut (section 8.5), in order; the first failure
    // refuses the cut. Test 7 is tried once every piece has passed tests 1 to 6. On success,
    // and on a refusal by test 7, `boxes` holds each piece's rectangle.
    fn judge(&mut self, kids: &[CutPiece], boxes: &mut Vec<OrientedBox>) -> Option<Refusal> {
        boxes.clear();
        for kid in kids {
            let outer = &kid.rings[0];
            if self.frontage(&outer.points, &outer.tags) < self.w {
                #[cfg(test)]
                super::p80::note(|| "    a piece fails test 1, street frontage".to_string());
                return Some(Refusal::Street);
            }
            let area = piece_area(&kid.rings);
            if area < 2 * self.least_area() {
                #[cfg(test)]
                super::p80::note(|| "    a piece fails test 2, area".to_string());
                return Some(Refusal::Street);
            }
            let Some(ob) = oriented_box(&outer.points, &mut self.shape) else {
                #[cfg(test)]
                super::p80::note(|| "    a piece fails test 3, no rectangle of its own".to_string());
                return Some(Refusal::Street);
            };
            if !self.fits(outer) {
                #[cfg(test)]
                super::p80::note(|| "    a piece fails test 3, the building rectangle".to_string());
                return Some(Refusal::Street);
            }
            // a piece small enough to be a parcel must be neither long nor thin; a larger
            // piece will be cut again
            if area <= 2 * self.amax {
                if ob.longer_than(LENGTH_LIMIT) {
                    #[cfg(test)]
                super::p80::note(|| "    a piece fails test 4, longer than 4 x its width".to_string());
                return Some(Refusal::Shape);
                }
                let narrow = self.w.min(self.d);
                if is_thin(&outer.points, ob.u, narrow, &mut self.shape) {
                    #[cfg(test)]
                super::p80::note(|| "    a piece fails test 5, thin".to_string());
                return Some(Refusal::Shape);
                }
            }
            boxes.push(ob);
            let q = &outer.points;
            for i in 0..q.len() {
                if kid.cut_ends.contains(&q[i]) && sharp_corner_at(q, i) {
                    #[cfg(test)]
                super::p80::note(|| "    a piece fails test 6, a sharp corner at a cut end".to_string());
                return Some(Refusal::Shape);
                }
            }
        }
        // test 7, once every piece has passed tests 1 to 6: at most 5 % of a piece's area
        // farther than the reach and 5 m from its own street frontage (round S3, fix C). The
        // strips' re-cut keeps its own tests
        if self.along_frontage {
            return None;
        }
        for kid in kids {
            let outer = &kid.rings[0];
            self.front.clear();
            for &t in &outer.tags {
                let street = self.is_street(t);
                self.front.push(street);
            }
            let area = piece_area(&kid.rings);
            let Some((far, overlay)) = behind(
                &outer.points,
                &self.front,
                BEHIND_REACH_MM,
                area,
                &mut self.behind,
            ) else {
                continue;
            };
            self.stats.behind_overlays += u32::from(overlay);
            if far * 20 > area {
                #[cfg(test)]
                super::p80::note(|| "    a piece fails test 7, land behind the reach".to_string());
                return Some(Refusal::Behind);
            }
        }
        None
    }

    // Hands each built parcel of the parent to the piece it shares area with. `None` when a
    // built parcel shares area with more than one piece (the cut runs through it) or with
    // none. Not "lies inside": a built parcel made by this split may reach under 1.5 mm past
    // its piece's ring along a street edge, where its own corner was rounded against the
    // outline's edge.
    fn deal_built(&self, parent: &Piece, kids: &[CutPiece]) -> Option<Vec<Vec<u32>>> {
        let mut dealt = vec![Vec::new(); kids.len()];
        if parent.built.is_empty() {
            return Some(dealt);
        }
        let boxes: Vec<[i64; 4]> = kids.iter().map(|k| bounds(&k.rings[0].points)).collect();
        for &bi in &parent.built {
            let built = &self.block.built()[bi as usize].polygon;
            let mut home = None;
            for k in 0..kids.len() {
                if boxes_apart(&boxes[k], &self.built_box[bi as usize])
                    || !polygons_overlap(&kids[k].rings[0].points, built)
                {
                    continue;
                }
                if home.is_some() {
                    return None;
                }
                home = Some(k);
            }
            dealt[home?].push(bi);
        }
        Some(dealt)
    }

    // Records a piece in the tree and returns its node.
    fn record(&mut self, piece: &Piece) -> u32 {
        let parent = self.parent;
        let Some(tree) = self.tree.as_mut() else {
            return NO_NODE;
        };
        let r = &piece.rings[0];
        let m = (0..r.points.len())
            .min_by_key(|&i| r.points[i])
            .unwrap_or(0);
        let mut polygon = r.points.clone();
        polygon.rotate_left(m);
        tree.push(TreeNode {
            parent,
            key: piece.key,
            polygon,
            leaf: true,
            free: piece.built.is_empty() && piece.rings.len() == 1,
            height: 0,
            parcel: None,
        });
        (tree.len() - 1) as u32
    }

    // The candidate cut places of one axis (section 8.3, step 2.3): the snapped line if a
    // vertex is within reach, the hashed line, then the further places. Returns the places and
    // how many of them are the hashed place and its snap.
    fn cut_places(
        &self,
        piece: &Piece,
        ob: &OrientedBox,
        axis: usize,
        attempt: u64,
    ) -> ([i128; 5], usize, usize) {
        let (lo, hi) = (ob.lo[axis], ob.hi[axis]);
        let hv = ((mix(piece.key ^ mix(0x7B0C + attempt)) >> 16) & 0xFFFF) as i128;
        let irregularity = if self.along_frontage { 0 } else { IRREGULARITY };
        let num = 65_536_000 + irregularity * (hv - 32_768);
        let hashed = lo + ((hi - lo) * num).div_euclid(131_072_000);
        let mut places = [0i128; 5];
        let mut count = 0;
        // snap: the vertex of the piece nearest to the hashed line, if strictly inside the
        // extent and within reach; ties go to the smaller axis value
        let limit = SNAP_REACH_MM * SNAP_REACH_MM * len2(ob.u);
        let mut best: Option<(i128, i128)> = None;
        for r in &piece.rings {
            for &p in &r.points {
                let t = axis_value(ob.u, axis, p);
                let dist = (t - hashed).abs();
                if dist * dist <= limit && t > lo && t < hi && best.is_none_or(|b| (dist, t) < b) {
                    best = Some((dist, t));
                }
            }
        }
        if let Some((_, t)) = best {
            places[count] = t;
            count += 1;
        }
        if count == 0 || places[0] != hashed {
            places[count] = hashed;
            count += 1;
        }
        let first_tries = count;
        for eighths in FURTHER_PLACES {
            let t = lo + ((hi - lo) * eighths).div_euclid(8);
            if !places[..count].contains(&t) {
                places[count] = t;
                count += 1;
            }
        }
        (places, count, first_tries)
    }

    // Step 2 of section 8.3: one piece, cut again or made a leaf. `ob` is the piece's rectangle,
    // which the test that let the piece in has already found.
    fn split_piece(&mut self, piece: Piece, ob: OrientedBox, depth: u32) {
        let me = self.record(&piece);
        // a built parcel that is this very piece: nothing is free here
        if piece.built.len() == 1
            && piece.rings.len() == 1
            && same_cycle(
                &piece.rings[0].points,
                &self.block.built()[piece.built[0] as usize].polygon,
            )
        {
            self.stats.built_leaves += 1;
            return;
        }
        let area = piece_area(&piece.rings);
        let holes = piece.rings.len() > 1;
        // a piece under the greatest area that is longer than four times its width is cut once
        // more if a cut passes
        let long_piece = ob.longer_than(LENGTH_LIMIT);
        if !holes && ((area <= 2 * self.amax && !long_piece) || depth >= MAX_DEPTH) {
            self.leaf(piece, me);
            return;
        }
        let mut long = ob.long_axis();
        let mut ob = ob;
        let ring = &piece.rings[0];
        self.front.clear();
        for &t in &ring.tags {
            let street = self.is_street(t);
            self.front.push(street);
        }
        // the piece at a corner cut's chord is cut in the frame of its longest frontage run,
        // the place hashed on the run's own extent (`PARCEL-80`, rule 5)
        let at_chord = self.holds_chord(&ring.tags);
        // PROTOTYPE P80-D (test builds): the prototype's own chord edge
        #[cfg(test)]
        let at_chord = at_chord || self.p80_chord.is_some_and(|c| ring.tags.contains(&c));
        if self.along_frontage || at_chord {
            if let Some(frame) = frontage_box(&ring.points, &self.front) {
                (ob, long) = frame;
            }
        } else if off_every_street_edge(ob.u, &ring.points, &self.front, self.w) {
            // a rectangle more than 10 degrees off every street edge of `W` or more of the
            // piece: the cut runs square to its longest street edge instead (round S2, fix G)
            // when that edge's frame has more street frontage square to it than the rectangle
            if let Some(frame) = street_edge_box(&ring.points, &self.front)
                && square_frontage(frame.0.u, &ring.points, &self.front)
                    > square_frontage(ob.u, &ring.points, &self.front)
            {
                (ob, long) = frame;
                self.stats.street_frames += 1;
            }
        }
        let mut boxes = Vec::new();
        // the first candidate refused by test 7 alone (round S3, fix C): the cut the split
        // took before test 7, taken when no candidate passes every test, so test 7 never
        // leaves a piece whole
        let mut first_behind: Option<KeptCut> = None;
        // candidates tried by this piece, for the test builds' counts
        #[cfg(test)]
        let mut tried = 0;
        for attempt in 0..2 {
            // attempt 0 cuts across the long side, attempt 1 is turned by a quarter turn
            let axis = if attempt == 0 { long } else { 1 - long };
            let (places, count, first_tries) = self.cut_places(&piece, &ob, axis, attempt as u64);
            // set by a refusal that another place on this axis cannot mend
            let mut given_up = false;
            for (ci, &tc) in places[..count].iter().enumerate() {
                if ci >= first_tries && given_up && !self.along_frontage {
                    break;
                }
                #[cfg(test)]
                {
                    tried += 1;
                }
                let Some(kids) = cut_along_line(
                    &piece.rings,
                    &self.outline_edges,
                    ob.u,
                    axis,
                    tc,
                    &mut self.cut,
                ) else {
                    #[cfg(test)]
                    super::p80::note(|| {
                        format!("depth={depth} attempt={attempt} axis={axis} place={tc}: the cut cannot be made")
                    });
                    continue;
                };
                #[cfg(test)]
                {
                    self.stats.tested += 1;
                }
                let judged = self.judge(&kids, &mut boxes);
                #[cfg(test)]
                super::p80::note(|| {
                    format!(
                        "depth={depth} attempt={attempt} axis={axis} place={tc} extent=[{},{}] u={:?}: pieces={} areas_m2={:?} -> {}",
                        ob.lo[axis],
                        ob.hi[axis],
                        ob.u,
                        kids.len(),
                        kids.iter().map(|k| piece_area(&k.rings) / 2_000_000).collect::<Vec<_>>(),
                        match judged {
                            None => "passes the tests",
                            Some(Refusal::Street) => "refused, a street test",
                            Some(Refusal::Shape) => "refused, a shape test",
                            Some(Refusal::Behind) => "refused, test 7",
                        }
                    )
                });
                if let Some(why) = judged {
                    if why == Refusal::Behind {
                        // never gives the axis up; the first is kept if its built parcels deal
                        if first_behind.is_none()
                            && let Some(dealt) = self.deal_built(&piece, &kids)
                        {
                            first_behind = Some((kids, dealt, boxes.clone()));
                        }
                        continue;
                    }
                    // a line that meets the piece more than twice makes more than two pieces:
                    // its refusal is as a cut that cannot be made, so the axis's further places
                    // are still tried (round S1, fix D)
                    given_up |= why == Refusal::Street && kids.len() == 2;
                    continue;
                }
                // every built parcel of the parent must share area with exactly one piece
                let Some(dealt) = self.deal_built(&piece, &kids) else {
                    continue;
                };
                #[cfg(test)]
                {
                    self.stats.tried[tried] += 1;
                }
                self.take(&piece, me, kids, dealt, &boxes, depth);
                return;
            }
        }
        #[cfg(test)]
        {
            self.stats.tried[tried] += 1;
        }
        if let Some((kids, dealt, boxes)) = first_behind {
            self.stats.behind_taken += 1;
            self.take(&piece, me, kids, dealt, &boxes, depth);
            return;
        }
        // no candidate of either attempt passed: the piece stays whole
        #[cfg(test)]
        super::p80::note(|| format!("depth={depth}: no candidate passed, the piece stays whole"));
        self.leaf(piece, me);
    }

    // The cut of `piece` (tree node `me`) into `kids` taken: each kid, with the built parcels
    // dealt to it and its rectangle, is cut in the same way one level deeper.
    fn take(
        &mut self,
        piece: &Piece,
        me: u32,
        kids: Vec<CutPiece>,
        dealt: Vec<Vec<u32>>,
        boxes: &[OrientedBox],
        depth: u32,
    ) {
        self.stats.cuts += 1;
        let grandparent = self.parent;
        if let Some(tree) = self.tree.as_mut() {
            tree[me as usize].leaf = false;
            self.parent = Some(me);
        }
        // the keys are fixed before any child is cut, so a change in one branch does
        // not reseed another
        for (k, (kid, built)) in kids.into_iter().zip(dealt).enumerate() {
            let child = Piece {
                rings: kid.rings,
                key: mix(piece.key ^ mix(0x51D + k as u64)),
                built,
            };
            self.split_piece(child, boxes[k], depth + 1);
        }
        self.parent = grandparent;
    }

    // Step 3 of section 8.3: a piece that is not cut further is a parcel candidate, or, with
    // built parcels or a hole in it, the start of the region step or the hole step.
    fn leaf(&mut self, piece: Piece, node: u32) {
        if !piece.built.is_empty() {
            let input = RegionInput {
                outline_edges: &self.outline_edges,
                street: &self.street,
                blocked_reach: self.w.min(self.d),
                built: &self.built_rings,
            };
            let regions = free_regions(&input, &piece.rings[0], &piece.built, piece.key);
            self.stats.regions += regions.len() as u32;
            let parent = self.parent.take();
            for region in regions {
                self.start(Piece {
                    rings: region.rings,
                    key: region.key,
                    built: Vec::new(),
                });
            }
            self.parent = parent;
            return;
        }
        if piece.rings.len() > 1 {
            self.hole_step(piece);
            return;
        }
        let Some(ring) = piece.rings.into_iter().next() else {
            return;
        };
        self.candidates.push((ring.points, ring.tags, node));
    }

    // A root: the block, a region of free land or a piece of a hole cut. It is tested as a
    // piece of a cut is (frontage, area, the building rectangle); a root that fails is left
    // unbuilt.
    fn start(&mut self, piece: Piece) {
        let outer = &piece.rings[0];
        let enough = self.frontage(&outer.points, &outer.tags) >= self.w
            && piece_area(&piece.rings) >= 2 * self.least_area();
        // the root's rectangle is found once, here, and goes with it into its first cut
        let ob = if enough {
            oriented_box(&outer.points, &mut self.shape)
        } else {
            None
        };
        match ob {
            Some(ob) if self.fits(&piece.rings[0]) => self.split_piece(piece, ob, 0),
            _ => self.stats.unbuilt_roots += 1,
        }
    }

    // The hole step (section 9.2): a region with a hole is cut along a line through the hole:
    // for each hole in turn, on the long axis and then the short axis of the region's
    // rectangle, at the middle of the hole's extent on that axis. The first cut that can be
    // made is taken and each piece is a new root, child `k` with the key
    // `mix(K ^ mix(0xD0 + k))`. If none can be made the region is left unbuilt.
    fn hole_step(&mut self, piece: Piece) {
        self.stats.hole_steps += 1;
        let Some(ob) = oriented_box(&piece.rings[0].points, &mut self.shape) else {
            self.stats.unbuilt_roots += 1;
            return;
        };
        let long = ob.long_axis();
        for hole in 1..piece.rings.len() {
            for attempt in 0..2 {
                let axis = if attempt == 0 { long } else { 1 - long };
                let (mut lo, mut hi) = (i128::MAX, i128::MIN);
                for &p in &piece.rings[hole].points {
                    let t = axis_value(ob.u, axis, p);
                    lo = lo.min(t);
                    hi = hi.max(t);
                }
                let tc = lo + (hi - lo).div_euclid(2);
                let Some(kids) = cut_along_line(
                    &piece.rings,
                    &self.outline_edges,
                    ob.u,
                    axis,
                    tc,
                    &mut self.cut,
                ) else {
                    continue;
                };
                let parent = self.parent.take();
                for (k, kid) in kids.into_iter().enumerate() {
                    self.start(Piece {
                        rings: kid.rings,
                        key: mix(piece.key ^ mix(0xD0 + k as u64)),
                        built: Vec::new(),
                    });
                }
                self.parent = parent;
                return;
            }
        }
        self.stats.unbuilt_roots += 1;
    }

    // The final exact tests of one candidate (section 8.3, step 4): a simple polygon of
    // positive area, inside the land, overlapping no built parcel and no parcel accepted
    // before it, with `W` of frontage by geometry and the building rectangle.
    fn passes_final_tests(
        &mut self,
        polygon: &[Point],
        accepted: &[Parcel],
        accepted_box: &[[i64; 4]],
    ) -> bool {
        if polygon.len() < 3 || !is_simple(polygon) || twice_area(polygon) <= 0 {
            return false;
        }
        let bb = bounds(polygon);
        if !inside_land(self.block.outline(), polygon) {
            return false;
        }
        let built = self.block.built();
        if (0..built.len()).any(|j| {
            !boxes_apart(&bb, &self.built_box[j]) && polygons_overlap(polygon, &built[j].polygon)
        }) {
            return false;
        }
        if (0..accepted.len()).any(|j| {
            !boxes_apart(&bb, &accepted_box[j]) && polygons_overlap(polygon, &accepted[j].polygon)
        }) {
            return false;
        }
        frontage_flags(self.block, polygon, &mut self.front);
        frontage_length(polygon, &self.front) >= self.w
            && rect_fit(polygon, &self.front, self.w, self.d, &mut self.rect).is_some()
    }

    // Step 4 of section 8.3, the output: every candidate from its smallest vertex, sorted by
    // vertex list, accepted in turn through the final tests. Heights of the tree are filled in.
    fn finish(mut self) -> BoxSplit {
        let mut candidates = std::mem::take(&mut self.candidates);
        for c in candidates.iter_mut() {
            let m = (0..c.0.len()).min_by_key(|&i| c.0[i]).unwrap_or(0);
            c.0.rotate_left(m);
            c.1.rotate_left(m);
        }
        candidates.sort_unstable();
        let mut parcels: Vec<Parcel> = Vec::with_capacity(candidates.len());
        let mut boxes: Vec<[i64; 4]> = Vec::with_capacity(candidates.len());
        let mut tree = self.tree.take().unwrap_or_default();
        for (polygon, tags, node) in candidates {
            if !self.passes_final_tests(&polygon, &parcels, &boxes) {
                self.stats.dropped += 1;
                continue;
            }
            if let Some(n) = tree.get_mut(node as usize) {
                n.parcel = Some(parcels.len() as u32);
            }
            boxes.push(bounds(&polygon));
            let front_end = self.frontage(&polygon, &tags);
            parcels.push(Parcel {
                anchor: polygon[0],
                polygon,
                kind: ParcelKind::Box,
                front_start: 0,
                front_end,
                pieces: 1,
            });
        }
        // children follow their parents in the list, so one pass from the end gives heights
        for i in (0..tree.len()).rev() {
            if let Some(p) = tree[i].parent {
                let h = tree[i].height + 1;
                let parent = &mut tree[p as usize];
                parent.height = parent.height.max(h);
            }
        }
        BoxSplit {
            parcels,
            tree,
            stats: self.stats,
        }
    }
}

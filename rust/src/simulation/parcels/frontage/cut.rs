// SPDX-License-Identifier: GPL-3.0-or-later

//! The cut of a block zoned by frontage (`docs/parcels.md` section 20.3): the curb split at the
//! zoned pieces' ends, one copy of the block per cut, each cut's land, the earlier cuts' claims
//! and parcels taken out of a later cut's land, the kernel's cut of each, and each parcel's land
//! use by its zoned frontage.
//!
//! The kernel is not changed: a block zoned whole with one land use is given to it byte for
//! byte as today.

use super::super::blocks::overlay::{Shape, difference};
use super::super::blocks::{
    BlockLand, DefectCause, Given, RoadBlock, TAKE_OUT_SEAM_MM, Taken, claim_shapes,
    closed_block_key, frontage_land, nearest_edge,
};
use super::super::box_split::{BoxSplit, box_split_tree_at_chords};
use super::super::corner_cut::{corner_parts, live_marks};
use super::super::check::frontage_flags;
use super::super::geom::{
    Place, cross, dot, inside_land, len2, point_in_polygon, polygons_overlap, round_inward,
    round_len, sub, twice_area,
};
use super::super::hash::point_key;
use super::super::land_use::LandUse;
use super::super::strips::strips_beside_unzoned;
use super::super::types::{
    Block, BlockInput, BlockSide, BuiltParcel, EdgeKind, NO_SIDE, Parcel, Point, Profile,
    SplitMethod, StreetSide, UnzonedCurb,
};
use super::matching::{BlockZoning, edge_length, edge_starts, side_lengths};

/// A cut (section 20.3): the land uses whose profiles in force are equal, cut together, named
/// by the least of them. Cuts are made in the order of that land use's id: today houses
/// (residential low and medium), apartments (residential high), shops (commercial low), city
/// (commercial medium and high), industry (the one industrial land use).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cut(LandUse);

impl Cut {
    /// The cut of land use `u`: the least land use whose profile in force is `u`'s. `O(9)`.
    pub fn of(u: LandUse) -> Cut {
        let profile = u.profile_in_force();
        Cut(LandUse::ALL
            .into_iter()
            .find(|v| v.profile_in_force() == profile)
            .unwrap_or(u))
    }

    /// Every cut, in the order they are made.
    pub fn all() -> impl Iterator<Item = Cut> {
        (LandUse::ALL.into_iter()).filter_map(|u| (Cut::of(u).0 == u).then_some(Cut(u)))
    }

    /// The least land use of the cut: its name and its place in the order.
    pub const fn least(self) -> LandUse {
        self.0
    }

    /// The profile the cut is made with.
    pub const fn profile(self) -> Profile {
        self.0.profile_in_force()
    }

    /// Whether land use `u` is cut with this cut.
    pub fn holds(self, u: LandUse) -> bool {
        Cut::of(u) == self
    }
}

/// One block the kernel was given for a cut: the cut's copy itself, or one of the roots of its
/// land, with the parcels it gave and, under the box split, its tree (section 10.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutPart {
    /// The cut.
    pub cut: Cut,
    /// The block the kernel was given, in the split's normal form, with the built parcels it
    /// holds; in the block's frame.
    pub block: Block,
    /// Its first parcel in [`FrontageCut::parcels`]; its parcels run to the next part's first,
    /// or to [`FrontageCut::free`].
    pub first: u32,
    /// The box split's tree of this block, its parcels taken out into
    /// [`FrontageCut::parcels`]; `None` under the strips.
    pub tree: Option<BoxSplit>,
    /// The block's outline edges that are chords of a cut at an outer street corner
    /// (`PARCEL-80`, rule 5): land edges with no frontage. Empty when the block is no such part.
    pub chords: Vec<u32>,
}

/// What one cut of a block did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutRecord {
    /// The cut.
    pub cut: Cut,
    /// Its copy of the block (step 2.1), in normal form, with the built parcels it keeps.
    pub copy: Block,
    /// For each edge of [`Self::copy`]'s outline: a land edge that is a street edge of the
    /// block not zoned with this cut (unzoned curb), and whether it is a wide rim's.
    pub unzoned: Vec<UnzonedCurb>,
    /// The frontage zoned with the cut's land uses, in millimetres.
    pub zoned_mm: i64,
    /// Its land, once the earlier cuts' were taken out, could not be made: no parcels.
    pub failed: bool,
    /// Why the cut gave no free parcels in this block, or `None` when it gave some (round F1d):
    /// what a player can be told of zoned frontage that stays empty.
    pub no_parcels: Option<NoParcels>,
}

/// Why a cut of a block gave no free parcels (`docs/parcels.md` section 20.3, round F1d).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoParcels {
    /// The earlier cuts' claims and parcels, and the built parcels, left the cut no land
    /// reached from its frontage: the stretch's land is taken.
    Taken,
    /// Land was left, but no parcel of the cut's least width and depth fits it: the stretch is
    /// too short, or its land too narrow or too shallow.
    TooSmall,
    /// The land could not be made (a fault of the cut, counted in the sweeps), with the cause.
    Failed(DefectCause),
}

/// A block's cut by its zoning (`docs/parcels.md` section 20.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontageCut {
    /// The free parcels of the cuts in their order, part by part, then the block's built
    /// parcels as they were saved.
    pub parcels: Vec<Parcel>,
    /// How many of [`Self::parcels`] are free: the built ones follow them.
    pub free: u32,
    /// For each parcel its land use (step 3): the land use with the most zoned frontage along
    /// it, of its own cut for a free parcel and of any cut for a built one, a tie to the lower
    /// id; `None` for a built parcel with no zoned frontage.
    pub land_use: Vec<Option<LandUse>>,
    /// The blocks the kernel was given, cut by cut, in order.
    pub parts: Vec<CutPart>,
    /// What each cut with zoned frontage did, in order.
    pub cuts: Vec<CutRecord>,
}

impl FrontageCut {
    /// The cut that made free parcel `index`, or `None` for a built one.
    pub fn cut_of(&self, index: usize) -> Option<Cut> {
        if index >= self.free as usize {
            return None;
        }
        let part = self.parts.partition_point(|p| p.first as usize <= index);
        self.parts.get(part.checked_sub(1)?).map(|p| p.cut)
    }

    /// The block the kernel was given for free parcel `index` ([`CutPart::block`]): its cut's
    /// copy, or the root of the copy's land that holds it. Its street edges are the curb the
    /// parcel's own cut zones, as the kernel laid them, so the frontage a building is placed
    /// with is read against it (round BG1): the block's own street edges also hold curb the
    /// cut does not zone (a run's corner, round U5), and a root's street edge that an earlier
    /// cut's claim ends lies up to two roundings inside the block's. `None` for a built parcel.
    /// `O(log p)` for the cut's `p` parts.
    pub fn given_block(&self, index: usize) -> Option<&Block> {
        if index >= self.free as usize {
            return None;
        }
        let part = self.parts.partition_point(|p| p.first as usize <= index);
        self.parts.get(part.checked_sub(1)?).map(|p| &p.block)
    }

    /// Which edges of free parcel `index` front curb its own cut zones: the frontage rule of
    /// section 6 (`frontage_flags`) on the block its cut was given ([`Self::given_block`]),
    /// whose street edges are that curb where the kernel laid it. What the recolouring click
    /// writes its lines along (round U5): a corner parcel of a run's corner also runs along the
    /// next street's curb, which its cut does not zone. Read on the given block and not the
    /// cut's copy since round BG2: a later cut's parcels lie up to 1.95 mm inside the copy's
    /// street edge. `None` for a built parcel, whose land use reads any cut's frontage. `O(v e)`
    /// for the parcel's `v` edges and the given block's `e` edges.
    pub fn own_frontage(&self, index: usize) -> Option<Vec<bool>> {
        let mut flags = Vec::new();
        frontage_flags(self.given_block(index)?, &self.parcels[index].polygon, &mut flags);
        Some(flags)
    }
}

// One piece of the block's outline after the curb split: where it starts, its kind, the street
// side it lies on (or `NO_SIDE`) and where it starts and ends along that side.
#[derive(Clone, Copy)]
struct Piece {
    start: Point,
    kind: EdgeKind,
    side: u32,
    from: i64,
    to: i64,
}

// A run of one cut along a side: from, to, the cut.
type Run = (i64, i64, Cut);

/// Cuts `block` (its input holding the built parcels and taken land that lie in it, as the
/// book's `with_built` gives them) by `zoning`, its sides' zoned pieces
/// ([`match_block`](super::match_block)). `None` when nothing is zoned with a land use, or when
/// the split's check refuses the block.
///
/// Steps (section 20.3): (1) the curb is split at the ends of each cut's runs, the new vertex
/// the inward rounding of its place on the edge; (2) for each cut in order, its copy (street
/// pieces of other cuts and keep-empty or unzoned pieces become land edges, each run a side),
/// its land (the strips the copy whole, the box split the reach of its own frontage with square
/// ends), less the earlier cuts' claims and parcels and the built parcels in an earlier claim,
/// the box split's land first cut at its live outer street corners (`PARCEL-80`), cut by the
/// kernel; (3) each parcel's land use by its zoned frontage; (4) the entry.
///
/// `O(n + s)` for the split curb and each copy (`n` vertices, `s` stretch ends); the kernel's
/// cost on each part; per later box-split cut the overlays of `frontage_land`; per parcel
/// `O(v x e)` for its `v` edges against the block's `e` street edges to read its land use, and
/// `O(b x c)` exact overlap tests of the `b` built parcels against the claims' `c` vertices.
pub fn cut_block(block: &RoadBlock, zoning: &BlockZoning) -> Option<FrontageCut> {
    if !zoning.has_land_use() {
        return None;
    }
    let whole = Block::new(&block.input).ok()?;
    let runs = cut_runs(zoning, whole.sides());
    let lengths = side_lengths(&whole);
    let built_polygons = built_ccw(whole.built());
    let mut pieces = split_curb(&whole, &runs, &built_polygons);
    built_on_curb(&mut pieces, &built_polygons);

    let mut parcels: Vec<Parcel> = Vec::new();
    let mut parts: Vec<CutPart> = Vec::new();
    let mut records: Vec<CutRecord> = Vec::new();
    // what later cuts take out: the earlier claims, and the polygons widened by the seam (the
    // earlier free parcels, the built parcels in an earlier claim)
    let mut claims: Vec<Vec<Point>> = Vec::new();
    let mut taken: Vec<Vec<Point>> = Vec::new();
    let mut built_taken = vec![false; whole.built().len()];
    for cut in Cut::all() {
        let zoned_mm: i64 = (runs.iter().flatten())
            .filter(|r| r.2 == cut)
            .map(|r| r.1 - r.0)
            .sum();
        if zoned_mm == 0 {
            continue;
        }
        // the built parcels an earlier claim holds part of are taken out, once
        for (index, b) in whole.built().iter().enumerate() {
            if !built_taken[index] && in_a_claim(&b.polygon, &claims) {
                built_taken[index] = true;
                taken.push(b.polygon.clone());
            }
        }
        let profile = cut.profile();
        // the strips cannot take land out: every built parcel, one in an earlier claim too, and
        // an earlier cut's free parcels are built land to them (section 9.1; the apartments'
        // rows after the houses', `PARCEL-86`)
        let strips = profile.method == SplitMethod::Strips;
        let mut built: Vec<BuiltParcel> = (whole.built().iter().enumerate())
            .filter(|&(index, _)| strips || !built_taken[index])
            .map(|(_, b)| b.clone())
            .collect();
        if strips {
            built.extend((parcels.iter()).map(|p| BuiltParcel {
                polygon: p.polygon.clone(),
            }));
        }
        let (copy, unzoned) = copy_of(block, &whole, &pieces, &runs, &lengths, cut, built)?;
        let copy_block = RoadBlock {
            land: block.land,
            origin: block.origin,
            input: input_of(&copy),
        };
        let mut failed = None;
        let given: Vec<Block> = match profile.method {
            SplitMethod::Strips => {
                claim_shapes(&copy_block.input, &unzoned, profile.depth, &mut claims);
                vec![copy.clone()]
            }
            SplitMethod::BoxSplit => {
                let land = frontage_land(
                    &copy_block,
                    &unzoned,
                    &Taken {
                        claims: &claims,
                        parcels: &taken,
                    },
                    profile.rect_depth,
                );
                if land.reach.is_empty() {
                    claims.push(copy.outline().to_vec());
                } else {
                    claims.extend(land.reach);
                }
                match land.given {
                    Given::Whole => vec![copy.clone()],
                    Given::Roots(roots) => (roots.iter())
                        .filter_map(|r| Block::new(&r.input).ok())
                        .collect(),
                    Given::Failed(cause) => {
                        failed = Some(cause);
                        Vec::new()
                    }
                }
            }
        };
        // the box split's land is cut at each live outer street corner first (`PARCEL-80`, rule
        // 5): each part a root of its own, with its chord edges
        let given: Vec<(Block, Vec<u32>)> = match profile.method {
            SplitMethod::Strips => given.into_iter().map(|g| (g, Vec::new())).collect(),
            SplitMethod::BoxSplit => (given.into_iter())
                .flat_map(|g| at_corners(g, &profile))
                .collect(),
        };
        let from = parcels.len();
        let given_any = !given.is_empty();
        let mut refused = None;
        for (g, chords) in given {
            let first = parcels.len() as u32;
            let tree = match profile.method {
                SplitMethod::Strips => {
                    // the copy with its unzoned curb: a run's corner (section 7.3, step 2)
                    parcels.extend(strips_beside_unzoned(&g, &profile, &unzoned).0);
                    None
                }
                SplitMethod::BoxSplit => {
                    let mut split = box_split_tree_at_chords(&g, &profile, &chords);
                    parcels.append(&mut split.parcels);
                    Some(split)
                }
            };
            if (parcels[first as usize..].iter())
                .any(|p| off_its_land(&p.polygon, whole.outline(), &built_polygons))
            {
                crate::debug_log!(
                    "spawn",
                    "parcel_cut block={:#x} cut={cut:?} refused: a lot off its land",
                    block.input.key
                );
                parcels.truncate(first as usize);
                refused = Some(DefectCause::LotOffItsLand);
                continue;
            }
            parts.push(CutPart {
                cut,
                block: g,
                first,
                tree,
                chords,
            });
        }
        taken.extend(parcels[from..].iter().map(|p| p.polygon.clone()));
        // a part the guard refused is a failure only where no other part gave a parcel
        let failed = failed.or(refused.filter(|_| parcels.len() == from));
        let no_parcels = match failed {
            Some(cause) => Some(NoParcels::Failed(cause)),
            None if parcels.len() > from => None,
            None if given_any => Some(NoParcels::TooSmall),
            None => Some(NoParcels::Taken),
        };
        records.push(CutRecord {
            cut,
            copy,
            unzoned,
            zoned_mm,
            failed: failed.is_some(),
            no_parcels,
        });
    }
    let free = parcels.len() as u32;
    parcels.extend(whole.built().iter().map(Parcel::built));
    let mut cut = FrontageCut {
        parcels,
        free,
        land_use: Vec::new(),
        parts,
        cuts: records,
    };
    cut.land_use = land_uses(&whole, zoning, &cut);
    Some(cut)
}

// The guard of a cut (`PARCEL-102`): whether the free parcel `lot` shares any area with one of the
// block's `built` parcels (taken land among them), or more than a sliver of the rounding with land
// outside its `outline`, all counter-clockwise. Such a lot, built, is land two buildings hold; the
// land it was cut from gives no parcels. The test against built land is the load's own
// (`ParcelBook::restore_saved`), so no lot stands here that a load would have to trim. `O(v n)` for
// the lot's `v` vertices and the outline's `n` and `O(v m)` for each built parcel of `m` vertices
// whose box meets the lot's, `O(1)` for each other: the order of reading the lot's land use
// (`land_uses`). One overlay only for a lot not exactly inside the outline.
pub(super) fn off_its_land(lot: &[Point], outline: &[Point], built: &[Vec<Point>]) -> bool {
    built.iter().any(|b| polygons_overlap(b, lot))
        || (!inside_land(outline, lot)
            && difference(outline[0], &[lot.to_vec()], &[outline.to_vec()])
                .is_none_or(|shapes| shapes.iter().any(wider_than_the_seam)))
}

// Whether `shape` is more than the rounding of a cut: its mean width (twice its area over its
// outline's length) over the take-out seam. `O(n)`.
fn wider_than_the_seam(shape: &Shape) -> bool {
    let ring = &shape.outer;
    let length: i128 = (0..ring.len())
        .map(|i| i128::from(round_len(len2(sub(ring[(i + 1) % ring.len()], ring[i])))))
        .sum();
    twice_area(ring).abs() > i128::from(TAKE_OUT_SEAM_MM) * length
}

// A block the box split is given, cut at its live outer street corners (`PARCEL-80`, rule 5,
// [`corner_parts`]): each part with its chord edges. The block whole with none, byte for byte,
// when no mark is live or no chord is made. `O(n + m log m)` for the `m` marks' liveness, then
// `corner_parts`' cost per live mark; once per block cut.
fn at_corners(g: Block, profile: &Profile) -> Vec<(Block, Vec<u32>)> {
    let marks: Vec<(u32, u32)> = g.corners().iter().map(|&[f, l]| (f, l)).collect();
    let live = live_marks(&g, &marks, profile.rect_width);
    if live.is_empty() {
        return vec![(g, Vec::new())];
    }
    let made = corner_parts(g, &live, profile);
    (made.parts.into_iter())
        .map(|p| (p.block, p.chord_edges))
        .collect()
}

// The runs of each cut along each side: neighbouring land-use pieces of one cut joined; keep
// empty is no cut's. A turning circle's rim is no box-split cut's either (`ROAD-149`): zoned with
// one it is unzoned curb of every copy, and a cut zoned on rims alone is not made. `O(k)`.
fn cut_runs(zoning: &BlockZoning, sides: &[BlockSide]) -> Vec<Vec<Run>> {
    let mut runs: Vec<Vec<Run>> = vec![Vec::new(); sides.len()];
    for (side, pieces) in zoning.sides.iter().enumerate().take(sides.len()) {
        for z in pieces {
            let Some(u) = z.value.land_use() else {
                continue;
            };
            let cut = Cut::of(u);
            if sides[side].rim.is_some() && cut.profile().method == SplitMethod::BoxSplit {
                continue;
            }
            let list = &mut runs[side];
            match list.last_mut() {
                Some(last) if last.1 == z.start && last.2 == cut => last.1 = z.end,
                _ => list.push((z.start, z.end, cut)),
            }
        }
    }
    runs
}

// The block's outline with its street edges split at every run's ends (step 1): each new
// vertex is the point at its length along the side by section 7.2's rule, the inward rounding
// of its fraction of the edge. A piece that the rounding leaves without length is dropped.
// `O(n + s)`.
//
// A split within a built parcel's frontage (round F1b: the parcel's own curb edge runs within
// the rounding of the curb, nearer it than the inward rounding, so the split vertex could lie
// inside the parcel) is moved to the nearer end of that frontage edge (`off_built`): a
// stretch's end inside a built parcel's frontage is taken to the parcel's corner, so the copy
// never cuts a built parcel; two ends taken to one corner leave a piece without length, dropped.
fn split_curb(block: &Block, runs: &[Vec<Run>], built: &[Vec<Point>]) -> Vec<Piece> {
    let outline = block.outline();
    let n = outline.len();
    let kinds = block.edge_kinds();
    let sides = block.edge_sides();
    let starts = edge_starts(block);
    let mut pieces: Vec<Piece> = Vec::with_capacity(n);
    let mut ends: Vec<i64> = Vec::new();
    for e in 0..n {
        let (a, b) = block.edge(e);
        if kinds[e] != EdgeKind::Street {
            pieces.push(Piece {
                start: a,
                kind: kinds[e],
                side: NO_SIDE,
                from: 0,
                to: 0,
            });
            continue;
        }
        let side = sides[e];
        let l = edge_length(block, e);
        let (a0, a1) = (starts[e], starts[e] + l);
        ends.clear();
        ends.push(a0);
        for r in &runs[side as usize] {
            ends.extend([r.0, r.1].into_iter().filter(|&s| s > a0 && s < a1));
        }
        ends.push(a1);
        ends.sort_unstable();
        ends.dedup();
        for w in ends.windows(2) {
            let start = if w[0] == a0 {
                a
            } else {
                let o = i128::from(w[0] - a0);
                let num = [
                    i128::from(a[0]) * i128::from(l) + i128::from(b[0] - a[0]) * o,
                    i128::from(a[1]) * i128::from(l) + i128::from(b[1] - a[1]) * o,
                ];
                let at = round_inward(num, i128::from(l), a, b);
                off_built(at, a, b, w[0] - a0, l, built)
            };
            pieces.push(Piece {
                start,
                kind: EdgeKind::Street,
                side,
                from: w[0],
                to: w[1],
            });
        }
    }
    // a piece whose start is the next one's has no length
    let m = pieces.len();
    let keep: Vec<bool> = (0..m)
        .map(|i| pieces[i].start != pieces[(i + 1) % m].start)
        .collect();
    let mut k = 0;
    pieces.retain(|_| {
        k += 1;
        keep[k - 1]
    });
    pieces
}

// The built parcels counter-clockwise. `O(b v)`.
fn built_ccw(built: &[BuiltParcel]) -> Vec<Vec<Point>> {
    (built.iter())
        .map(|b| {
            let mut polygon = b.polygon.clone();
            if twice_area(&polygon) < 0 {
                polygon.reverse();
            }
            polygon
        })
        .collect()
}

// The split vertex `at` of edge `a -> b` (`o` millimetres along its `l`), or, when its place
// falls within a built parcel's frontage on the edge (between two neighbouring vertices of the
// parcel that both lie on the edge within the lattice rounding, the parcel's edge between them
// along the curb), the nearer of those two vertices, the first on a tie (see `split_curb`).
// Splits are taken so in their order along the edge, so a moved vertex never passes another.
// `O(b v)`.
fn off_built(at: Point, a: Point, b: Point, o: i64, l: i64, built: &[Vec<Point>]) -> Point {
    let d = sub(b, a);
    let l2 = len2(d);
    // places along the edge, scaled by `l2 * l`: a vertex's `t * l`, the split's `o * l2`
    let target = i128::from(o) * l2;
    let on = |q: Point| {
        let x = cross(d, sub(q, a));
        x * x <= 2 * l2
    };
    for parcel in built {
        let v = parcel.len();
        for i in 0..v {
            let (p, q) = (parcel[i], parcel[(i + 1) % v]);
            if !on(p) || !on(q) {
                continue;
            }
            let (tp, tq) = (
                dot(sub(p, a), d) * i128::from(l),
                dot(sub(q, a), d) * i128::from(l),
            );
            let (lo, hi) = (tp.min(tq), tp.max(tq));
            if target < lo || target > hi || lo < 0 || hi > l2 * i128::from(l) {
                continue;
            }
            let (near, far) = if tp <= tq { (p, q) } else { (q, p) };
            return if target - lo <= hi - target { near } else { far };
        }
    }
    at
}

// The vertices of the block's built parcels that the curb split left outside the split outline
// put on it (round F1b, `docs/parcels.md` section 20.3, step 1): a split vertex is the inward
// rounding of its place, so the outline's edge from it runs a fraction of a millimetre inside a
// built parcel's vertex on the curb beyond. Each vertex of a built parcel strictly outside the
// outline and within the lattice rounding of it (its squared distance from the nearest edge at
// most 2 mm2) is put between the two ends of the nearest edge (exact; the first on a tie): the
// piece is split there, both halves of its kind, side and run, so no run, side or key changes.
// A block zoned whole is not split, its built parcels lie in it, and nothing is put.
// `O(b v m)` for `b` built parcels of `v` vertices and the outline's `m` pieces.
fn built_on_curb(pieces: &mut Vec<Piece>, built: &[Vec<Point>]) {
    if built.is_empty() {
        return;
    }
    let mut outline: Vec<Point> = pieces.iter().map(|p| p.start).collect();
    for polygon in built {
        if inside_land(&outline, polygon) {
            continue;
        }
        for &w in polygon {
            if point_in_polygon(&outline, w) != Place::Outside {
                continue;
            }
            let e = nearest_edge(&outline, w);
            let (a, c) = (outline[e], outline[(e + 1) % outline.len()]);
            let d = sub(c, a);
            let (l2, t) = (len2(d), dot(sub(w, a), d));
            let near = if t <= 0 || t >= l2 {
                len2(sub(w, if t <= 0 { a } else { c })) <= 2
            } else {
                let x = cross(d, sub(w, a));
                x * x <= 2 * l2
            };
            if !near {
                continue;
            }
            // the piece's second half: the same kind, side and run, its place along the side
            // the middle of the piece's, so the run's own ends stay where they were
            let mut half = pieces[e];
            let middle = half.from + (half.to - half.from + 1) / 2;
            pieces[e].to = middle;
            half.start = w;
            half.from = middle;
            pieces.insert(e + 1, half);
            outline.insert(e + 1, w);
        }
    }
}

// Cut `cut`'s copy of the block (step 2.1) in normal form, and for each of its edges whether it
// is unzoned curb. A street piece in a run of the cut stays a street edge; any other street
// piece becomes a land edge; curb returns and land edges are the block's. Each run is a side:
// an end at the side's end takes the side's key, any other end the key of its point. On zoned
// open land (a block of `BlockLand::Large`, section 20.32, "Identity") that point is the
// world's, and the copy's key is the fold of its runs' end keys, so a run cut again with the
// same land and ends hashes as before whatever else joined its block; in a closed block the
// point is the block's own and the copy keeps the block's key, as before.
fn copy_of(
    block: &RoadBlock,
    whole: &Block,
    pieces: &[Piece],
    runs: &[Vec<Run>],
    lengths: &[i64],
    cut: Cut,
    built: Vec<BuiltParcel>,
) -> Option<(Block, Vec<UnzonedCurb>)> {
    let m = pieces.len();
    let zoned: Vec<bool> = (pieces.iter())
        .map(|p| {
            p.side != NO_SIDE
                && (runs[p.side as usize].iter())
                    .any(|r| r.2 == cut && 2 * r.0 <= p.from + p.to && p.from + p.to < 2 * r.1)
        })
        .collect();
    let starts_run = |i: usize| {
        let prev = (i + m - 1) % m;
        zoned[i] && (!zoned[prev] || pieces[prev].side != pieces[i].side || pieces[i].from == 0)
    };
    let open = matches!(block.land, BlockLand::Large { .. });
    let key_at = |p: Point| {
        if open {
            point_key([p[0] + block.origin[0], p[1] + block.origin[1]])
        } else {
            point_key(p)
        }
    };
    let mut edge_side = vec![NO_SIDE; m];
    let mut sides: Vec<StreetSide> = Vec::new();
    if let Some(first) = (0..m).find(|&i| starts_run(i)) {
        for step in 0..m {
            let i = (first + step) % m;
            if !zoned[i] {
                continue;
            }
            if starts_run(i) {
                let s = pieces[i].side as usize;
                let side = whole.sides()[s];
                let mut j = i;
                loop {
                    let next = (j + 1) % m;
                    if next == i
                        || !zoned[next]
                        || pieces[next].side != pieces[i].side
                        || starts_run(next)
                    {
                        break;
                    }
                    j = next;
                }
                let start_key = if pieces[i].from == 0 {
                    side.start_key
                } else {
                    key_at(pieces[i].start)
                };
                let end_key = if pieces[j].to == lengths[s] {
                    side.end_key
                } else {
                    key_at(pieces[(j + 1) % m].start)
                };
                sides.push(StreetSide {
                    start_key,
                    end_key,
                    dead_end: side.dead_end,
                    rim: side.rim,
                });
            }
            edge_side[i] = (sides.len() - 1) as u32;
        }
    }
    let key = if open {
        let mut ends: Vec<u64> = sides.iter().flat_map(|s| [s.start_key, s.end_key]).collect();
        closed_block_key(&mut ends)
    } else {
        block.input.key
    };
    let input = BlockInput {
        key,
        outline: pieces.iter().map(|p| p.start).collect(),
        edge_kind: (pieces.iter().zip(&zoned))
            .map(|(p, &z)| match (p.side, z) {
                (NO_SIDE, _) => p.kind,
                (_, true) => EdgeKind::Street,
                (_, false) => EdgeKind::Land,
            })
            .collect(),
        edge_side,
        sides,
        built,
        // the split curb holds every vertex of the block: the marks go with the copy
        corners: whole.corner_points(),
    };
    let copy = Block::new(&input).ok()?;
    // the copy is the split outline turned to start at its smallest vertex: the same turn for
    // the flags
    let first = copy.outline()[0];
    let turn = input.outline.iter().position(|&p| p == first)?;
    let wide: Vec<bool> = whole.sides().iter().map(|s| is_wide_rim(whole, s)).collect();
    let unzoned = (0..m)
        .map(|i| {
            let j = (i + turn) % m;
            match pieces[j].side {
                NO_SIDE => UnzonedCurb::No,
                _ if zoned[j] => UnzonedCurb::No,
                s if wide[s as usize] => UnzonedCurb::WideRim,
                _ => UnzonedCurb::Street,
            }
        })
        .collect();
    Some((copy, unzoned))
}

// Whether `side` is the rim of a turning circle with the wide mouth (`ROAD-149`). Its fillets are
// flatter than the rim, a narrow mouth's rounder (`fillet_radius_m`: 30 m against 3 m less than
// the disc's radius, each at the walk's outer edge). The disc's centre `c`, the rim's end `t` and
// the fillet's centre lie on one line, so a fillet through `q` has the greater radius when
// `|q - t|^2 > 2 (q - t).(t - c)`: exact, and whatever the walk's width. `O(1)` for a side that is
// no rim, else `O(r)` for the `r` curb returns beside it.
fn is_wide_rim(block: &Block, side: &BlockSide) -> bool {
    let Some(c) = side.rim else {
        return false;
    };
    let n = block.outline().len();
    let is_return = |e: usize| block.edge_kinds()[e] == EdgeKind::CurbReturn;
    let first = side.first_edge as usize;
    let last = (first + side.edge_count as usize) % n;
    // the fillets' far ends, before the rim and after it; the rim's own where it has none there
    let (mut before, mut after) = (first, last);
    while is_return((before + n - 1) % n) {
        before = (before + n - 1) % n;
    }
    while is_return(after) {
        after = (after + 1) % n;
    }
    [(first, before), (last, after)].into_iter().any(|(t, q)| {
        let (t, q) = (block.outline()[t], block.outline()[q]);
        let d = sub(q, t);
        dot(d, d) > 2 * dot(d, sub(t, c))
    })
}

/// The input a normalised block was made from, in its normal form.
pub(super) fn input_of(block: &Block) -> BlockInput {
    BlockInput {
        key: block.key(),
        outline: block.outline().to_vec(),
        edge_kind: block.edge_kinds().to_vec(),
        edge_side: block.edge_sides().to_vec(),
        sides: (block.sides().iter())
            .map(|s| StreetSide {
                start_key: s.start_key,
                end_key: s.end_key,
                dead_end: s.dead_end,
                rim: s.rim,
            })
            .collect(),
        built: block.built().to_vec(),
        corners: block.corner_points(),
    }
}

// Whether `polygon` shares area with a claim: with an outer ring (counter-clockwise) of the
// claims. A hole of a box split's land is not looked at. `O(c v)`.
fn in_a_claim(polygon: &[Point], claims: &[Vec<Point>]) -> bool {
    let polygon = if twice_area(polygon) < 0 {
        polygon.iter().rev().copied().collect()
    } else {
        polygon.to_vec()
    };
    (claims.iter()).any(|c| twice_area(c) > 0 && polygons_overlap(c, &polygon))
}

// Each parcel's land use (step 3): along its frontage by geometry (`frontage_flags`), on the
// copy's street edges for a free parcel and on the block's for a built one, the zoned length of
// each land use; the most, a tie to the lower id. A free parcel with no zoned frontage found
// takes its cut's land use with the most zoned length in the block. `O(k v e)`.
fn land_uses(whole: &Block, zoning: &BlockZoning, cut: &FrontageCut) -> Vec<Option<LandUse>> {
    let starts = edge_starts(whole);
    let mut flags = Vec::new();
    let mut out = Vec::with_capacity(cut.parcels.len());
    let copies: Vec<(Cut, &Block)> = cut.cuts.iter().map(|r| (r.cut, &r.copy)).collect();
    for (index, parcel) in cut.parcels.iter().enumerate() {
        let own = cut.cut_of(index);
        let along = match own {
            Some(c) => copies.iter().find(|x| x.0 == c).map_or(whole, |x| x.1),
            None => whole,
        };
        frontage_flags(along, &parcel.polygon, &mut flags);
        let mut by_use = [0i64; 10];
        let v = parcel.polygon.len();
        for i in (0..v).filter(|&i| flags[i]) {
            let (x0, x1) = (parcel.polygon[i], parcel.polygon[(i + 1) % v]);
            let Some((side, s0, s1)) = on_side(whole, &starts, x0, x1) else {
                continue;
            };
            for z in &zoning.sides[side as usize] {
                let Some(u) = z.value.land_use() else {
                    continue;
                };
                if own.is_some_and(|c| !c.holds(u)) {
                    continue;
                }
                by_use[usize::from(u.id())] += (s1.min(z.end) - s0.max(z.start)).max(0);
            }
        }
        let best = |by_use: &[i64; 10]| {
            (LandUse::ALL.into_iter())
                .filter(|u| by_use[usize::from(u.id())] > 0)
                .fold(None, |best: Option<LandUse>, u| match best {
                    Some(b) if by_use[usize::from(b.id())] >= by_use[usize::from(u.id())] => {
                        Some(b)
                    }
                    _ => Some(u),
                })
        };
        let found = best(&by_use).or_else(|| {
            let c = own?;
            let mut zoned = [0i64; 10];
            for z in zoning.sides.iter().flatten() {
                if let Some(u) = z.value.land_use().filter(|&u| c.holds(u)) {
                    zoned[usize::from(u.id())] += z.end - z.start;
                }
            }
            best(&zoned)
        });
        out.push(found);
    }
    out
}

// The street side of the block that the frontage edge `x0 -> x1` lies on (within the lattice
// rounding, running the same way, as `frontage_flags` reads it), and where its ends lie along
// the side, in order. `O(e)`.
fn on_side(whole: &Block, starts: &[i64], x0: Point, x1: Point) -> Option<(u32, i64, i64)> {
    for (e, &start) in starts.iter().enumerate() {
        if whole.edge_kinds()[e] != EdgeKind::Street {
            continue;
        }
        let (a, b) = whole.edge(e);
        let d = sub(b, a);
        let l2 = len2(d);
        let on = |p: Point| {
            let c = cross(d, sub(p, a));
            let t = dot(sub(p, a), d);
            c >= 0 && c * c <= 2 * l2 && t >= 0 && t <= l2
        };
        if dot(sub(x1, x0), d) <= 0 || !on(x0) || !on(x1) {
            continue;
        }
        let l = i128::from(edge_length(whole, e));
        let at = |p: Point| {
            let t = dot(sub(p, a), d);
            start + ((2 * t * l + l2) / (2 * l2)) as i64
        };
        return Some((whole.edge_sides()[e], at(x0), at(x1)));
    }
    None
}

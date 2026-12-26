// SPDX-License-Identifier: GPL-3.0-or-later

//! The roadbed's outer chains on the millimetre lattice, each edge with what it runs along
//! (`docs/parcels.md` sections 3.2, 3.3 and 3.8).
//!
//! A chain is read from one grounded piece. Its edges are grouped into **sections**: stretches
//! along one thing (a span's side, an arm's side run in a node piece, a sector's samples, a
//! footpath's run, a wall run). A section carries the edge kind, the node at each of its ends
//! and the **pass** of the outline through that node, which the keys of section 3.9 are made
//! from. Nothing here looks at a neighbouring piece.

use super::super::geom::{cross, dot};
use super::super::types::{EdgeKind, Point};
use super::{Defect, DefectCause, lattice};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::network::roadbed::{
    BoundaryPoint, EdgeEnd, JunctionLayout, NodeKind, PieceId, PieceMesh, RoadVec2, RoadbedSystem,
    SectorKind, Side,
};
use crate::simulation::network::types::{NodeType, TransitType};
use rayon::prelude::*;

/// One pass of an outline through a node: the node and the rank of the pass about it.
///
/// Passes about one node are ranked counter-clockwise, beginning with the pass through the
/// sector that ends at the arm with the smallest edge id (section 3.9, `visit`): at a node with
/// a piece, by the sector the pass goes through, then by the chain within the sector (a
/// footpath attached in the sector parts it); at a joint, by the arm the pass comes in along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Pass {
    pub(super) node: u32,
    pub(super) rank: u32,
}

/// The pass of a section end whose node belongs to the neighbouring piece's section.
pub(super) const NO_PASS: Pass = Pass {
    node: u32::MAX,
    rank: u32::MAX,
};

/// What a stretch of a chain runs along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Section {
    /// The kind of its edges. A cap's kind is the one it has on a closed block; on large land a
    /// cap is a land edge.
    pub(super) kind: EdgeKind,
    /// A road end's cap.
    pub(super) cap: bool,
    /// A sector's samples on the outside of an outer street corner (section 3.9, round P80):
    /// the block marks the first and the last of its outline's vertices among them.
    pub(super) corner: bool,
    /// Round a turning circle whose rim is a street side (section 3.9, `ROAD-149`): the disc's
    /// centre on the world lattice. A street edge is the rim, a curb return one of the two
    /// fillets beside it. In 32 bits (a world is far under 2,000 km), as every curb edge holds
    /// two sections by value.
    pub(super) rim: Option<[i32; 2]>,
    /// The piece the chain belongs to.
    pub(super) owner: PieceId,
    /// The node at the section's start and at its end, in the chain's direction.
    pub(super) nodes: [u32; 2],
    /// The outline's pass through each of those nodes, or [`NO_PASS`].
    pub(super) passes: [Pass; 2],
}

/// One chain or wall run of a grounded piece.
#[derive(Clone, Debug)]
pub(super) struct Chain {
    /// The piece it belongs to.
    pub(super) owner: PieceId,
    /// Its vertices on the world lattice, in the chain's order: the road on the left.
    pub(super) points: Vec<Point>,
    /// The section of each edge (`points.len() - 1` of them), an index into
    /// [`Gathered::sections`].
    pub(super) sections: Vec<u32>,
    /// The bits of its first and last corner `(x, z)`: what chains are linked by.
    pub(super) corners: [[u64; 2]; 2],
}

/// Every chain of a roadbed with its sections.
#[derive(Clone, Default)]
pub(super) struct Gathered {
    /// The chains, in ascending order of their pieces, a piece's chains in its own order and
    /// its wall runs after them.
    pub(super) chains: Vec<Chain>,
    /// The sections of all chains.
    pub(super) sections: Vec<Section>,
}

/// A piece's chains with section numbers of its own, before they are numbered for the whole.
#[derive(Default)]
pub(super) struct PieceChains {
    /// The chains, in the piece's own order, its wall runs after them. Each edge's section is
    /// an index into `sections`.
    pub(super) chains: Vec<Chain>,
    /// The sections of the piece's chains.
    pub(super) sections: Vec<Section>,
    /// A node piece whose chains its layout does not explain: its edges are land edges.
    pub(super) defect: Option<Defect>,
}

/// Buffers of [`piece_chains`], kept by its caller from piece to piece: a chain's corner bits
/// and a sector's samples are read into them and dropped with the chain.
#[derive(Default)]
pub(super) struct ChainScratch {
    // the bits of the chain being read, vertex by vertex
    raw: Vec<[u64; 2]>,
    // the bits of the samples of the sector being read, sorted
    samples: Vec<[u64; 2]>,
}

/// The chains of the grounded piece `id` as the roadbed has them now: what [`gather`] reads of
/// it. Nothing here looks at another piece's mesh, so a piece is read again only when it was
/// rebuilt or an edge at its node changed what it is (section 3.11). `O(v)` for the piece's
/// `v` chain vertices. What it allocates is what it gives out: the list of chains and of
/// sections, each made once, and each chain's points and sections.
pub(super) fn piece_chains(
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    id: PieceId,
    scratch: &mut ChainScratch,
) -> PieceChains {
    match id {
        PieceId::Span(edge) => span_chains(graph, roadbed, edge, &mut scratch.raw),
        PieceId::Node(node) => node_chains(graph, roadbed, node, scratch),
    }
}

/// Reads every grounded piece of `roadbed`. A node piece whose chains its layout does not
/// explain is reported in `defects` and its edges are land edges.
///
/// `O(P log P + V)` for `P` pieces and their `V` chain vertices; the pieces are read in
/// parallel and kept in ascending order.
pub(super) fn gather(
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    defects: &mut Vec<Defect>,
) -> Gathered {
    let mut pieces = Vec::new();
    let all = [
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::INFINITY,
    ];
    roadbed.grounded_pieces_in_bounds(all, &mut pieces);
    let read: Vec<PieceChains> = crate::thread_pools::install(|| {
        pieces
            .par_iter()
            .map_init(ChainScratch::default, |scratch, &id| {
                piece_chains(graph, roadbed, id, scratch)
            })
            .collect()
    });
    let mut gathered = Gathered::default();
    for piece in read {
        let base = gathered.sections.len() as u32;
        gathered.sections.extend(piece.sections);
        for mut chain in piece.chains {
            for section in &mut chain.sections {
                *section += base;
            }
            gathered.chains.push(chain);
        }
        defects.extend(piece.defect);
    }
    gathered
}

/// Whether `side` (1 left, -1 right, as buildings count it) of edge `edge` is a street
/// (section 3.8): the side is walked and the road not closed to buildings, it is a car road and
/// it fronts the ground. `O(degree)` at each end of the edge, for the tunnel approach.
pub(super) fn is_street(graph: &RegionGraph, edge: usize, side: i8) -> bool {
    let e = graph.edge(edge);
    e.primary_type == TransitType::Road && e.zones_side(side) && graph.fronts_ground(edge)
}

// The building side (1 left, -1 right) of an arm's side. An arm runs away from its node, and
// its left is the side of positive offsets; an edge's building side 1 is its side of negative
// offsets looking along the edge. At the edge's start the two frames are one, at its end they
// are mirrored.
fn building_side(end: EdgeEnd, side: Side) -> i8 {
    if (end == EdgeEnd::Start) == (side == Side::Left) {
        -1
    } else {
        1
    }
}

fn bits(x: f64, z: f64) -> [u64; 2] {
    [x.to_bits(), z.to_bits()]
}

// A chain's vertices as lattice points, and as corner bits in the buffer `raw`.
fn chain_points(mesh: &PieceMesh, vertices: &[u32], raw: &mut Vec<[u64; 2]>) -> Vec<Point> {
    let positions = mesh.positions();
    let at = |v: &u32| positions[*v as usize];
    raw.clear();
    raw.extend(vertices.iter().map(|v| bits(at(v).x, at(v).z)));
    vertices
        .iter()
        .map(|v| [lattice(at(v).x), lattice(at(v).z)])
        .collect()
}

fn chain_of(owner: PieceId, raw: &[[u64; 2]], points: Vec<Point>, sections: Vec<u32>) -> Chain {
    Chain {
        owner,
        points,
        sections,
        corners: [raw[0], raw[raw.len() - 1]],
    }
}

// The live arms of a node without a piece, ascending by edge id.
fn joint_arms(graph: &RegionGraph, node: u32) -> Vec<usize> {
    if node as usize >= graph.node_adjacency_count() {
        return Vec::new();
    }
    let mut arms: Vec<usize> = graph
        .node_adjacency(node)
        .iter()
        .copied()
        .filter(|&edge| !graph.edge(edge).deleted)
        .collect();
    arms.sort_unstable();
    arms.dedup();
    arms
}

// A span: its two chains and the wall runs across its structure mouths.
//
// Chain 0 runs forward along the first slot of the rows, the side of negative offsets, which is
// building side 1; chain 1 runs back along the last slot, building side -1.
fn span_chains(
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    edge: usize,
    raw: &mut Vec<[u64; 2]>,
) -> PieceChains {
    let owner = PieceId::Span(edge);
    let mut out = PieceChains::default();
    let Some(mesh) = roadbed.piece_mesh(owner) else {
        return out;
    };
    // one section a chain: the two lists are made once, at the length they can reach
    let most = mesh.outer_chains().len().min(2) + mesh.wall_runs().len();
    out.chains = Vec::with_capacity(most);
    out.sections = Vec::with_capacity(most);
    let e = graph.edge(edge);
    let ends = [
        graph.get_valid_node(e.start_node),
        graph.get_valid_node(e.end_node),
    ];
    let positions = mesh.positions();
    let corner =
        |v: Option<&u32>| v.map(|&v| bits(positions[v as usize].x, positions[v as usize].z));
    // Where chain `index` stops, and whether a wall run begins there: the run across the mouth
    // at the node the chain runs into.
    let stop = |index: usize| {
        corner(
            mesh.outer_chains()
                .get(index)
                .and_then(|c| c.vertices().last()),
        )
    };
    let walled = |node_end: usize| {
        let into = stop(node_end ^ 1);
        into.is_some()
            && mesh
                .wall_runs()
                .iter()
                .any(|run| corner(run.vertices().first()) == into)
    };
    // The pass through the node at an end of the span, for the chain that comes in along the
    // span (`arriving`) or leaves along it.
    let pass = |node_end: usize, arriving: bool| {
        let node = ends[node_end];
        if roadbed.node_piece(node).is_some() {
            return NO_PASS;
        }
        let arms = joint_arms(graph, node);
        let rank = if walled(node_end) || arms.len() != 2 {
            0
        } else {
            // A pass goes through the sector from the arm it comes in along to the other arm.
            // The first pass is through the sector that ends at the smaller arm: the one that
            // comes in along the larger.
            let comes_in_along = if arriving {
                edge
            } else {
                arms[usize::from(arms[0] == edge)]
            };
            u32::from(comes_in_along == arms[0])
        };
        Pass { node, rank }
    };
    for (index, chain) in mesh.outer_chains().iter().enumerate().take(2) {
        if chain.vertices().len() < 2 {
            continue;
        }
        let side: i8 = if index == 0 { 1 } else { -1 };
        // chain 0 runs from the start node to the end node, chain 1 back
        let (from, to) = (index, index ^ 1);
        let section = out.sections.len() as u32;
        out.sections.push(Section {
            kind: if is_street(graph, edge, side) {
                EdgeKind::Street
            } else {
                EdgeKind::Land
            },
            cap: false,
            corner: false,
            rim: None,
            owner,
            nodes: [ends[from], ends[to]],
            passes: [pass(from, false), pass(to, true)],
        });
        let points = chain_points(mesh, chain.vertices(), raw);
        let count = points.len() - 1;
        out.chains
            .push(chain_of(owner, raw, points, vec![section; count]));
    }
    for run in mesh.wall_runs() {
        if run.vertices().len() < 2 {
            continue;
        }
        // across the mouth at the end node when it begins where chain 0 stops
        let at_end = corner(run.vertices().first()) == stop(0);
        let node = ends[usize::from(at_end)];
        let section = out.sections.len() as u32;
        out.sections.push(Section {
            kind: EdgeKind::Land,
            cap: false,
            corner: false,
            rim: None,
            owner,
            nodes: [node; 2],
            passes: [Pass { node, rank: 0 }; 2],
        });
        let points = chain_points(mesh, run.vertices(), raw);
        let count = points.len() - 1;
        out.chains
            .push(chain_of(owner, raw, points, vec![section; count]));
    }
    out
}

// The four things a node chain's edges can run along, as offsets from the chain's first
// section.
const FROM_RUN: u32 = 0;
const SECTOR: u32 = 1;
const TO_RUN: u32 = 2;
const FOOTPATH: u32 = 3;
// The rim of a turning circle that is a street side, between the sector's samples on its fillets.
const RIM: u32 = 4;

impl Section {
    /// The disc's centre of the turning circle the section runs round, on the world lattice.
    pub(super) fn centre(&self) -> Option<Point> {
        self.rim.map(|c| c.map(i64::from))
    }
}

// The kinds of one sector's parts: its from-arm's left run, its samples, its to-arm's right
// run; whether the samples are a cap (section 3.8, "Kind of each part of a chain"); and whether
// they are an outer street corner's rounding, which the block marks (section 3.9, round P80):
// samples on which the side runs on through a bend or a junction outside a turn
// (`outer_turn`). Nothing else changes for the mark: no kind, side or key.
fn sector_kinds(
    graph: &RegionGraph,
    layout: &JunctionLayout,
    sector: usize,
    node: u32,
    attached: usize,
) -> ([EdgeKind; 3], bool, bool) {
    let s = &layout.sectors[sector];
    let street = |arm: usize, side: Side| {
        let key = layout.arms[arm].key;
        is_street(graph, key.edge, building_side(key.end, side))
    };
    let (from, to) = (
        street(s.from_arm, Side::Left),
        street(s.to_arm, Side::Right),
    );
    let run = |street: bool| {
        if street {
            EdgeKind::Street
        } else {
            EdgeKind::Land
        }
    };
    let (samples, cap) = match layout.kind {
        // A cap is a dead-end side when both sides of its road are streets and the node is no
        // border connection. A footpath attached in the cap parts it; such a cap is land. On the
        // same conditions a turning circle's rim is a street side of its own (`ROAD-149`): the
        // samples on its two fillets are curb returns, as a block's corner at a junction has,
        // and `node_chains` gives those between them the rim's section.
        NodeKind::Terminal => {
            let border = graph.node(node).node_type == NodeType::Border;
            let fronts = from && to && !border && attached == 0;
            match s.circle {
                Some(_) if fronts => (EdgeKind::CurbReturn, false),
                _ => (run(fronts && s.circle.is_none()), true),
            }
        }
        // two road arms: the side runs on through the bend when both are streets, unless the
        // road turns tightly towards this sector, which is then a street corner (round B)
        NodeKind::Bend if from && to && tight_turn(layout, sector) => {
            (EdgeKind::CurbReturn, false)
        }
        NodeKind::Bend => (run(from && to), false),
        NodeKind::Junction => match s.kind {
            SectorKind::Concave if from || to => (EdgeKind::CurbReturn, false),
            SectorKind::Concave => (EdgeKind::Land, false),
            // the far side of a T, a round join: the side runs on when both are streets
            SectorKind::Straight | SectorKind::Convex => (run(from && to), false),
        },
    };
    let corner = matches!(layout.kind, NodeKind::Bend | NodeKind::Junction)
        && from
        && to
        && samples == EdgeKind::Street
        && outer_turn(layout, sector);
    ([run(from), samples, run(to)], cap, corner)
}

// The directions of sector `sector`'s from-arm and to-arm over the first metre of the centre
// line, each as the lattice point 1 km along it (`lattice(1000 d)`), so the turn tests are exact
// in integers. `O(1)`.
fn arm_directions(layout: &JunctionLayout, sector: usize) -> (Point, Point) {
    let s = &layout.sectors[sector];
    let direction = |arm: usize| {
        let d = layout.arms[arm].direction;
        [lattice(1000.0 * d.x), lattice(1000.0 * d.y)]
    };
    (direction(s.from_arm), direction(s.to_arm))
}

// Whether the road turns tightly at a bend towards sector `sector` (`docs/parcels.md` section
// 3.9, "A tight turn"): the sector lies inside the turn (its to-arm is counter-clockwise of its
// from-arm by less than a half turn, `cross(a, b) > 0`), and the road's direction coming in
// along the from-arm (`-a`) and going out along the to-arm (`b`) do not run together by 20.2
// rule 1 (`dot > 0` and `|cross| <= dot`): the road turns by more than 45 degrees. `a` and `b`
// are the arms' directions over the first metre of the centre line, each as the lattice point
// 1 km along it (`lattice(1000 d)`), so the test is exact in integers. A turn spread over a
// curve within a span, or over bends of 45 degrees or less each, is no tight turn. The piece's
// own layout alone is read. `O(1)`.
fn tight_turn(layout: &JunctionLayout, sector: usize) -> bool {
    let (a, b) = arm_directions(layout, sector);
    let (inward, along) = (cross(a, b), -dot(a, b));
    inward > 0 && !(along > 0 && inward <= along)
}

// Whether sector `sector` lies on the outside of a turn of the road (`docs/parcels.md` section
// 3.9, "An outer street corner", round P80): the mirror of `tight_turn`. The sector is wider
// than a half turn (the roadbed's `SectorKind::Convex`), its to-arm clockwise of its from-arm
// (`cross(a, b) < 0`), and the road's direction coming in along the from-arm (`-a`) and going
// out along the to-arm (`b`) do not run together by 20.2 rule 1: the road turns by more than
// 45 degrees, the tight turn's least turn. The piece's own layout alone is read. `O(1)`.
fn outer_turn(layout: &JunctionLayout, sector: usize) -> bool {
    let (a, b) = arm_directions(layout, sector);
    let (outward, along) = (-cross(a, b), -dot(a, b));
    layout.sectors[sector].kind == SectorKind::Convex
        && outward > 0
        && !(along > 0 && outward <= along)
}

/// The outer street corners on one ring of `n` vertices (section 3.9, round P80), as the block
/// carries them: per corner section whose samples are vertices of the ring in one unbroken run
/// of two or more, the run's first and last vertex in the ring's order. `sample(i)` names the
/// corner section vertex `i` is a sample of (a vertex of one of its chain edges), if any: a
/// thinned outline keeps some of a rounding's samples, and its first and last kept ones are
/// the mark. A section whose samples the ring holds in two runs or more (land that leaves the
/// curb inside the rounding) gives no mark. `O(n)` calls of `sample`, and `O(r^2)` for its `r`
/// runs of samples.
pub(super) fn ring_corners<K: PartialEq>(
    n: usize,
    sample: impl Fn(usize) -> Option<K>,
) -> Vec<[usize; 2]> {
    let mut runs: Vec<(K, usize, usize)> = Vec::new();
    for i in 0..n {
        let Some(k) = sample(i) else {
            continue;
        };
        if sample((i + n - 1) % n).as_ref() == Some(&k) {
            continue;
        }
        let (mut j, mut count) = (i, 1);
        while count < n && sample((j + 1) % n).as_ref() == Some(&k) {
            j = (j + 1) % n;
            count += 1;
        }
        runs.push((k, i, j));
    }
    (runs.iter().enumerate())
        .filter(|&(r, (k, i, j))| {
            i != j && !(runs.iter().enumerate()).any(|(o, (other, ..))| o != r && other == k)
        })
        .map(|(_, &(_, i, j))| [i, j])
        .collect()
}

// A node piece: one chain per sector, cut in two by each footpath attached in the sector, and
// the wall runs across its structure mouths.
//
// A chain is read in its parts by the bits of its points: the sector's samples are the layout's
// own, and where a footpath is attached the layout says which points its edges meet.
fn node_chains(
    graph: &RegionGraph,
    roadbed: &RoadbedSystem,
    node: u32,
    scratch: &mut ChainScratch,
) -> PieceChains {
    let owner = PieceId::Node(node);
    let mut out = PieceChains::default();
    let Some(piece) = roadbed.node_piece(node) else {
        return out;
    };
    let (layout, mesh) = (piece.layout(), piece.mesh());
    let ChainScratch { raw, samples } = scratch;
    // four sections a chain of the outer path, one a wall run: the two lists are made once,
    // at the length they can reach
    let (outer, runs) = (mesh.outer_chains().len(), mesh.wall_runs().len());
    out.chains = Vec::with_capacity(outer + runs);
    let circles = layout.sectors.iter().filter(|s| s.circle.is_some()).count();
    out.sections = Vec::with_capacity(4 * outer + runs + circles);
    let arms = layout.arms.len();
    // passes are ranked from the arm with the smallest edge id
    let first_arm = (0..arms)
        .min_by_key(|&arm| layout.arms[arm].key)
        .unwrap_or(0);
    let expected: usize = layout.sectors.len() + layout.attachments.len();
    let explained = expected == mesh.outer_chains().len();
    let mut chain_index = 0;
    let mut bad = !explained;
    for sector in 0..layout.sectors.len() {
        if !explained {
            break;
        }
        let attachments: Vec<usize> = (0..layout.attachments.len())
            .filter(|&a| layout.attachments[a].sector == sector)
            .collect();
        let (kinds, cap, corner) = sector_kinds(graph, layout, sector, node, attachments.len());
        let s = &layout.sectors[sector];
        let outer = &layout.boundaries[s.boundaries.end - 1];
        samples.clear();
        samples.extend(
            layout.samples[outer.samples.clone()]
                .iter()
                .map(|p: &RoadVec2| bits(p.x, p.y)),
        );
        samples.sort_unstable();
        let is_sample = |p: &[u64; 2]| samples.binary_search(p).is_ok();
        // A turning circle whose rim is a street side: its centre, and the samples at which the
        // curb leaves the one fillet for the rim and the rim for the other fillet, both on the
        // rays from the node through the fillets' centres.
        let round = s.circle.filter(|_| kinds[1] == EdgeKind::CurbReturn).map(|circle| {
            let core = &layout.boundaries[s.boundaries.start];
            let touch = circle.touches(layout.node, core, outer).map(|p| bits(p.x, p.y));
            let centre = [layout.node.x, layout.node.y].map(|m| lattice(m) as i32);
            (centre, touch)
        });
        let rim = round.map(|(centre, _)| centre);
        // sector `i` ends at arm `i + 1`: the sector before the first arm ranks 0
        let sector_rank = ((sector + 1 + arms - first_arm) % arms.max(1)) as u32;
        // whether the walk along the sector's outer path has passed its samples
        let mut after = false;
        for part in 0..=attachments.len() {
            let chain = &mesh.outer_chains()[chain_index];
            chain_index += 1;
            if chain.vertices().len() < 2 {
                continue;
            }
            let points = chain_points(mesh, chain.vertices(), raw);
            let last = raw.len() - 1;
            let base = out.sections.len() as u32;
            let pass = Pass {
                node,
                rank: (sector_rank << 8) | part as u32,
            };
            let parts = [kinds[0], kinds[1], kinds[2], EdgeKind::Land];
            for (offset, kind) in (0u32..)
                .zip(parts.into_iter().chain(rim.map(|_| EdgeKind::Street)))
            {
                out.sections.push(Section {
                    kind,
                    cap: cap && offset == SECTOR,
                    corner: corner && offset == SECTOR,
                    rim: rim.filter(|_| offset == SECTOR || offset == RIM),
                    owner,
                    nodes: [node; 2],
                    passes: [pass; 2],
                });
            }
            // The chain begins with the left edge of the footpath before it, from its mouth
            // back to where it meets the outer path, and ends with the right edge of the
            // footpath after it, from that point out to its mouth.
            let mut head = 0;
            if part > 0 {
                let met = layout.attachments[attachments[part - 1]].edges[1];
                let at = bits(met.point.x, met.point.y);
                match raw.iter().position(|p| *p == at) {
                    Some(index) => head = index,
                    None => bad = true,
                }
                after = match met.on {
                    BoundaryPoint::Sample(_) => true,
                    BoundaryPoint::Run { arm, side, .. } => arm == s.to_arm && side == Side::Right,
                };
            }
            let mut tail = last;
            if part < attachments.len() {
                let met = layout.attachments[attachments[part]].edges[0];
                let at = bits(met.point.x, met.point.y);
                match raw.iter().rposition(|p| *p == at) {
                    Some(index) => tail = index,
                    None => bad = true,
                }
            }
            let mut sections = Vec::with_capacity(last);
            // how many of the rim's two ends the walk has passed: one, and it is on the rim
            let mut passed = 0;
            for edge in 0..last {
                let offset = if edge < head || edge >= tail {
                    FOOTPATH
                } else {
                    let (a, b) = (is_sample(&raw[edge]), is_sample(&raw[edge + 1]));
                    after |= a;
                    if let Some((_, touch)) = round
                        && passed < 2
                        && raw[edge] == touch[passed]
                    {
                        passed += 1;
                    }
                    if a && b {
                        if passed == 1 { RIM } else { SECTOR }
                    } else if after {
                        TO_RUN
                    } else {
                        FROM_RUN
                    }
                };
                sections.push(base + offset);
            }
            // a circle whose rim does not begin and end on its own samples is not explained
            bad |= round.is_some() && passed != 2;
            out.chains.push(chain_of(owner, raw, points, sections));
        }
    }
    if bad {
        // nothing is known about these chains: all land, one section each
        out.chains.clear();
        out.sections.clear();
        for chain in mesh.outer_chains() {
            push_land_chain(&mut out, owner, node, mesh, chain.vertices(), raw);
        }
        let at = out
            .chains
            .iter()
            .flat_map(|c| c.points.iter().copied())
            .min()
            .unwrap_or([0, 0]);
        out.defect = Some(Defect {
            cause: DefectCause::ChainsUnlikeLayout,
            at,
            owners: vec![owner],
        });
    }
    for run in mesh.wall_runs() {
        push_land_chain(&mut out, owner, node, mesh, run.vertices(), raw);
    }
    out
}

// A chain of a node piece that is land from end to end: a wall run, or a chain nothing is known
// about.
fn push_land_chain(
    out: &mut PieceChains,
    owner: PieceId,
    node: u32,
    mesh: &PieceMesh,
    vertices: &[u32],
    raw: &mut Vec<[u64; 2]>,
) {
    if vertices.len() < 2 {
        return;
    }
    let section = out.sections.len() as u32;
    out.sections.push(Section {
        kind: EdgeKind::Land,
        cap: false,
        corner: false,
        rim: None,
        owner,
        nodes: [node; 2],
        passes: [NO_PASS; 2],
    });
    let points = chain_points(mesh, vertices, raw);
    let count = points.len() - 1;
    out.chains
        .push(chain_of(owner, raw, points, vec![section; count]));
}

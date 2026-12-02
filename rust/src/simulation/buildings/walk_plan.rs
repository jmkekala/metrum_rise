// SPDX-License-Identifier: GPL-3.0-or-later

//! The walk plan of one plot (`PARK-40`, docs/entrance_and_exit.md "Walk plan"): where a walker
//! may walk inside an asset's lot, and the shortest ways it takes there, from the asset alone in
//! asset-local metres. Round W1 derives, lists and draws it (`metrum-asset`, the asset editor);
//! round W2's walkers follow the main entrance's way ([`door_way`], derived once per asset when
//! the registry registers it).
//!
//! **Inputs**, named so later rounds only add to them: `areas` (the paved surfaces), `walls` (the
//! parts' footprints, or their plan boxes, less their passages: `BUILD-06`), `bounds` (the parts'
//! plan boxes, uncut), `entry_points` (today one: the main entrance, owned by
//! the building, no tenant), `stops` (the parking places), `streets` (the lot lines a way may end
//! on) and `connectors` (between levels; none today). Everything is on level 0 today.
//!
//! **Derivation**, once per asset:
//! 1. The areas' union, less the walls' union shrunk by [`WALL_INSET_M`], so paving drawn up to
//!    a wall stays walkable. Paving within [`PAVING_SLACK_M`] of the free area counts as on it,
//!    so pieces abutting within 2 cm are one piece and a way may run along an outline.
//! 2. The door link: from an entry point along its `forward` until out of the walls; the first
//!    paving on that ray that begins within [`DOOR_LINK_REACH_M`] past the walls or past the
//!    parts' plan boxes, whichever is further (`BUILD-06` rule D2: the porch, steps and canopy
//!    between a model's wall and its box). Where it does is the entry point's foot, and the link
//!    is the first leg of every way from that door. Where the walls are the boxes the two reaches
//!    are one.
//! 3. Each street's portals: where the free area meets the street's lot line, at least
//!    [`MIN_PORTAL_M`] long.
//! 4. Nodes: the free area's reflex corners (shape, contour and vertex order; a shortest way bends
//!    only there), then the feet (entry order), then the stops (stop order); a point within 1 mm
//!    of an earlier node is that node. Two nodes are joined when the segment between them stays
//!    in the free area. A node reaches a street at the nearest point of each portal it sees.
//! 5. One Dijkstra from each street and one from each foot, lengths in whole millimetres. Ties
//!    go to the lower predecessor (the street or foot before every node, then by node index),
//!    then to the lower entry-point index: `PARK-24`'s rule for car routes.
//! 6. Ways: the points, those a way passes straight through dropped. A way of more than
//!    [`MAX_WAY_POINTS`] points is no way. A way equal to the straight line from the door to its
//!    station on the street is marked `straight` (the door and a street end within 1 mm of the
//!    station, every point between passed straight through), so a later round can keep today's
//!    bits there.
//!
//! O(V² · E) for V nodes and E free-area edges, plus O(V log V + V²) per search; no hashing and
//! no threads, so the same asset gives the same bytes on any worker count. The graph is dropped;
//! only the ways are kept.

mod document;
mod geometry;
mod manifest;
#[cfg(test)]
mod tests;

pub(crate) use document::{document_payload, foot_way_warnings};
pub(crate) use manifest::{AssetStopWays, asset_ways};
#[cfg(test)]
pub(crate) use manifest::door_way;

use crate::assets::AnchorStreet;
use geometry::{Free, distance};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Paving within this of the free area counts as on it: pieces abutting within 2 cm are one
/// piece, as the lot check's coverage treats abutting paving, and a way may run on an outline.
pub(crate) const PAVING_SLACK_M: f64 = 0.02;

/// How far the walls' union is shrunk before it is cut from the paving, so paving drawn up to a
/// wall stays walkable.
pub(crate) const WALL_INSET_M: f64 = 0.05;

/// How far along an entry point's `forward`, past the walls or the parts' plan boxes, the paving
/// must begin.
pub(crate) const DOOR_LINK_REACH_M: f64 = 0.5;

/// The shortest stretch of a lot line that counts as a portal.
pub(crate) const MIN_PORTAL_M: f64 = 0.5;

/// A way of more points counts as no way: the car ways' cap (`MAX_ROUTE_POINTS`).
pub(crate) const MAX_WAY_POINTS: usize = crate::assets::asset::validation::MAX_ROUTE_POINTS;

// A street end within this of the door's station counts as the straight line.
const STRAIGHT_END_M: f64 = 0.001;

// Points nearer than this are one node, so no edge rounds to zero millimetres.
const SAME_NODE_M: f64 = 0.001;

/// A walkable polygon, asset-local `[x, z]`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WalkArea {
    /// Its outline, either winding.
    pub(crate) points: Vec<[f64; 2]>,
    /// Its level; only level 0 is walked today.
    pub(crate) level: u8,
}

/// An obstacle polygon, asset-local `[x, z]`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WalkWall {
    /// Its outline, either winding.
    pub(crate) points: Vec<[f64; 2]>,
    /// Its level; only level 0 is walked today.
    pub(crate) level: u8,
}

/// What an entry point is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryKind {
    /// A building's door (today's main entrance).
    Door,
}

/// Where a walker enters or leaves a building.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EntryPoint {
    /// Its access point's index in the asset's anchors.
    pub(crate) anchor: usize,
    /// Its name (`main`).
    pub(crate) name: String,
    /// The building on the plot it belongs to (0 today).
    pub(crate) owner: u16,
    /// The tenant it serves; `None` serves every tenant of its owner.
    pub(crate) tenant: Option<u16>,
    /// Its position, asset-local `[x, z]`.
    pub(crate) pos: [f64; 2],
    /// The unit direction a walker leaves it along.
    pub(crate) forward: [f64; 2],
    /// Its level.
    pub(crate) level: u8,
    /// What it is.
    pub(crate) kind: EntryKind,
    /// The street its way leaves the plot by (a corner asset's main entrance may name the side).
    pub(crate) street: AnchorStreet,
}

/// A parking place a walker starts or ends at.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WalkStop {
    /// Its access point's index in the asset's anchors.
    pub(crate) anchor: usize,
    /// The place's centre, asset-local `[x, z]`.
    pub(crate) pos: [f64; 2],
    /// Its level.
    pub(crate) level: u8,
}

/// A street's lot line: `outward · p = edge`, `half_along` either side of the lot's axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WalkStreet {
    /// Which street.
    pub(crate) street: AnchorStreet,
    /// The lot axis pointing at the street.
    pub(crate) outward: [f64; 2],
    /// The lot line's distance from the lot centre.
    pub(crate) edge: f64,
    /// Half the lot line's length.
    pub(crate) half_along: f64,
}

/// A walk between two levels (stairs, a ramp). None exist today.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Connector {
    /// Its end on one level, asset-local `[x, z]`.
    pub(crate) a: [f64; 2],
    /// Its end on the other level.
    pub(crate) b: [f64; 2],
    /// Its walked length.
    pub(crate) length_m: f64,
    /// Its points from `a` to `b`.
    pub(crate) points: Vec<[f64; 2]>,
}

/// One plot's inputs.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct WalkInputs {
    /// The walkable polygons.
    pub(crate) areas: Vec<WalkArea>,
    /// The obstacle polygons.
    pub(crate) walls: Vec<WalkWall>,
    /// The parts' plan boxes, uncut: how far a door's paving may begin (`BUILD-06`, D2).
    pub(crate) bounds: Vec<WalkWall>,
    /// The entry points, in anchor order.
    pub(crate) entry_points: Vec<EntryPoint>,
    /// The parking places, in anchor order.
    pub(crate) stops: Vec<WalkStop>,
    /// The streets a way may end on: the front street first.
    pub(crate) streets: Vec<WalkStreet>,
    /// The connectors between levels.
    pub(crate) connectors: Vec<Connector>,
}

/// A walked polyline, asset-local `[x, z]`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Way {
    /// Its points, at least two.
    pub(crate) points: Vec<[f32; 2]>,
    /// Its length in metres.
    pub(crate) length_m: f32,
    /// Whether it is the straight line from its door to the door's station (entry ways only).
    pub(crate) straight: bool,
}

/// Why an entry point has no way: a walker keeps the straight line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoWay {
    /// No paving begins within [`DOOR_LINK_REACH_M`] past the walls or the plan boxes along
    /// `forward`.
    NoPavingAtDoor,
    /// The door's paving does not reach its street's lot line.
    ShortOfStreet,
    /// The way has this many points, more than [`MAX_WAY_POINTS`].
    TooManyPoints(usize),
}

/// An entry point's way to its street, or why it has none.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EntryWay {
    /// The way from the door to the street.
    pub(crate) way: Result<Way, NoWay>,
    /// The door's station: the door moved straight onto its street's lot line, where today's
    /// straight line ends.
    pub(crate) station: [f32; 2],
    /// The straight line's length, door to station.
    pub(crate) straight_m: f32,
}

/// A stop's way to the entry point of one owner.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OwnerWay {
    /// The owner.
    pub(crate) owner: u16,
    /// The entry point's index in `entry_points`: the owner's with the shortest way.
    pub(crate) entry: usize,
    /// The way from the stop to the door.
    pub(crate) way: Way,
}

/// A stop's ways.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct StopWays {
    /// The way to the nearest street's lot line, and that street.
    pub(crate) street: Option<(AnchorStreet, Way)>,
    /// The way to each owner's best entry point, by owner.
    pub(crate) owners: Vec<OwnerWay>,
}

/// A stretch of a street's lot line the free area meets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Portal {
    /// Its street.
    pub(crate) street: AnchorStreet,
    /// Its ends along the lot line.
    pub(crate) ends: [[f32; 2]; 2],
}

/// One plot's derived ways.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct WalkPlan {
    /// Every street's portals, streets in input order.
    pub(crate) portals: Vec<Portal>,
    /// One per entry point, in input order.
    pub(crate) entries: Vec<EntryWay>,
    /// One per stop, in input order.
    pub(crate) stops: Vec<StopWays>,
}

// One shortest-way search: per node its distance in whole millimetres and its predecessor's
// rank (0 the source, `k + 1` node `k`), the tie key.
struct Search {
    dist: Vec<u64>,
    prev: Vec<u32>,
}

const NONE: u32 = u32::MAX;

// A node's way onto a street: its length in whole millimetres and the portal point it ends at.
type Link = (u64, [f64; 2]);

impl Search {
    // Dijkstra over `adjacency` from the source joined to each seed node at its cost. Equal
    // distances keep the lowest-ranked predecessor, whatever the order nodes are settled in, as
    // every equal predecessor relaxes the node once. O(V log V + edges).
    fn run(adjacency: &[Vec<(u32, u64)>], seeds: impl Iterator<Item = (usize, u64)>) -> Self {
        let n = adjacency.len();
        let mut search = Self {
            dist: vec![u64::MAX; n],
            prev: vec![NONE; n],
        };
        let mut heap = BinaryHeap::new();
        for (node, cost) in seeds {
            if cost < search.dist[node] {
                search.dist[node] = cost;
                search.prev[node] = 0;
                heap.push(Reverse((cost, node as u32)));
            }
        }
        while let Some(Reverse((d, u))) = heap.pop() {
            if d > search.dist[u as usize] {
                continue;
            }
            for &(v, w) in &adjacency[u as usize] {
                let (v, nd, rank) = (v as usize, d + w, u + 1);
                if nd < search.dist[v] {
                    search.dist[v] = nd;
                    search.prev[v] = rank;
                    heap.push(Reverse((nd, v as u32)));
                } else if nd == search.dist[v] && rank < search.prev[v] {
                    search.prev[v] = rank;
                }
            }
        }
        search
    }

    // The nodes from `node` back to the source's seed, `node` first; `None` when unreached.
    // O(path).
    fn path(&self, node: usize) -> Option<Vec<usize>> {
        if self.dist[node] == u64::MAX {
            return None;
        }
        let mut path = vec![node];
        let mut at = node;
        while self.prev[at] != 0 {
            at = self.prev[at] as usize - 1;
            path.push(at);
            // Distances strictly fall along predecessors (every edge is at least 1 mm), so a
            // path never revisits a node.
            debug_assert!(path.len() <= self.dist.len());
        }
        Some(path)
    }
}

// Whole millimetres of a length in metres.
fn millimetres(metres: f64) -> u64 {
    (metres * 1000.0).round() as u64
}

/// Derives the plot's ways from `inputs`. Level-0 areas, walls, entry points and stops only;
/// connectors are not walked yet. O(V² · E), once per asset.
pub(crate) fn derive(inputs: &WalkInputs) -> WalkPlan {
    let free = Free::new(
        inputs
            .areas
            .iter()
            .filter(|a| a.level == 0)
            .map(|a| a.points.as_slice()),
        inputs
            .walls
            .iter()
            .filter(|w| w.level == 0)
            .map(|w| w.points.as_slice()),
        (inputs.bounds != inputs.walls).then(|| {
            inputs
                .bounds
                .iter()
                .filter(|w| w.level == 0)
                .map(|w| w.points.as_slice())
        }),
    );
    let mut nodes = free.reflex_corners();
    let feet: Vec<Result<[f64; 2], NoWay>> = inputs
        .entry_points
        .iter()
        .map(|e| {
            if e.level != 0 {
                return Err(NoWay::NoPavingAtDoor);
            }
            free.foot(e.pos, e.forward).ok_or(NoWay::NoPavingAtDoor)
        })
        .collect();
    let foot_nodes: Vec<Option<usize>> = feet
        .iter()
        .map(|foot| foot.ok().map(|p| node_of(p, &mut nodes)))
        .collect();
    let stop_nodes: Vec<Option<usize>> = inputs
        .stops
        .iter()
        .map(|s| (s.level == 0 && free.inside(s.pos)).then(|| node_of(s.pos, &mut nodes)))
        .collect();

    let adjacency = visibility_graph(&free, &nodes);
    let portals: Vec<(AnchorStreet, [[f64; 2]; 2])> = inputs
        .streets
        .iter()
        .flat_map(|street| free.portals(street).into_iter().map(|p| (street.street, p)))
        .collect();
    // Per street: each node's nearest visible portal point and the search from that street.
    let street_runs: Vec<(Vec<Option<Link>>, Search)> = inputs
        .streets
        .iter()
        .map(|street| {
            let links: Vec<Option<Link>> = nodes
                .iter()
                .map(|&p| {
                    portal_link(
                        &free,
                        p,
                        portals
                            .iter()
                            .filter(|(s, _)| *s == street.street)
                            .map(|(_, e)| e),
                    )
                })
                .collect();
            let search = Search::run(
                &adjacency,
                links
                    .iter()
                    .enumerate()
                    .filter_map(|(i, l)| l.map(|(mm, _)| (i, mm))),
            );
            (links, search)
        })
        .collect();
    let street_index =
        |street: AnchorStreet| inputs.streets.iter().position(|s| s.street == street);

    let entries: Vec<EntryWay> = inputs
        .entry_points
        .iter()
        .zip(&foot_nodes)
        .zip(&feet)
        .map(|((entry, &foot_node), foot)| {
            let station = street_index(entry.street)
                .map(|i| station(&inputs.streets[i], entry.pos))
                .unwrap_or(entry.pos);
            let straight_m = distance(entry.pos, station);
            let way = foot.and_then(|_| {
                let foot_node = foot_node.expect("a foot has a node");
                let (links, search) =
                    &street_runs[street_index(entry.street).ok_or(NoWay::ShortOfStreet)?];
                let path = search.path(foot_node).ok_or(NoWay::ShortOfStreet)?;
                let last = *path.last().expect("a path has its node");
                let end = links[last].expect("a seed has its link").1;
                let mut points = vec![entry.pos];
                points.extend(path.iter().map(|&k| nodes[k]));
                points.push(end);
                let mut way = finish(points)?;
                // The door and its station alone: a link along the street's axis is dropped as
                // a point the way passes straight through.
                way.straight = way.points.len() == 2
                    && distance(f64_point(way.points[1]), station) <= STRAIGHT_END_M;
                Ok(way)
            });
            EntryWay {
                way,
                station: f32_point(station),
                straight_m: straight_m as f32,
            }
        })
        .collect();

    // Per entry point with a foot: the search from its foot, for the stops' ways to it.
    let entry_runs: Vec<Option<Search>> = foot_nodes
        .iter()
        .map(|foot| foot.map(|node| Search::run(&adjacency, std::iter::once((node, 0)))))
        .collect();
    let mut owners: Vec<u16> = inputs.entry_points.iter().map(|e| e.owner).collect();
    owners.sort_unstable();
    owners.dedup();
    let stops = stop_nodes
        .iter()
        .map(|&node| {
            let Some(node) = node else {
                return StopWays::default();
            };
            // The nearest street; ties to the earlier street.
            let street = street_runs
                .iter()
                .enumerate()
                .filter(|(_, (_, search))| search.dist[node] != u64::MAX)
                .min_by_key(|(i, (_, search))| (search.dist[node], *i))
                .and_then(|(i, (links, search))| {
                    let path = search.path(node)?;
                    let end = links[*path.last()?]?.1;
                    let mut points: Vec<[f64; 2]> = path.iter().map(|&k| nodes[k]).collect();
                    points.push(end);
                    finish(points)
                        .ok()
                        .map(|way| (inputs.streets[i].street, way))
                });
            let owners = owners
                .iter()
                .filter_map(|&owner| {
                    // The owner's entry point with the shortest way; ties to the lower index.
                    let (entry, search) = inputs
                        .entry_points
                        .iter()
                        .enumerate()
                        .filter(|(_, e)| e.owner == owner)
                        .filter_map(|(i, e)| {
                            let search = entry_runs[i].as_ref()?;
                            let foot = nodes[foot_nodes[i]?];
                            let cost = search.dist[node]
                                .checked_add(millimetres(distance(e.pos, foot)))?;
                            (search.dist[node] != u64::MAX).then_some((cost, i, search))
                        })
                        .min_by_key(|&(cost, i, _)| (cost, i))
                        .map(|(_, i, search)| (i, search))?;
                    let mut points: Vec<[f64; 2]> =
                        search.path(node)?.iter().map(|&k| nodes[k]).collect();
                    points.push(inputs.entry_points[entry].pos);
                    let way = finish(points).ok()?;
                    Some(OwnerWay { owner, entry, way })
                })
                .collect();
            StopWays { street, owners }
        })
        .collect();

    WalkPlan {
        portals: portals
            .iter()
            .map(|&(street, [a, b])| Portal {
                street,
                ends: [f32_point(a), f32_point(b)],
            })
            .collect(),
        entries,
        stops,
    }
}

// The node at `p`: an earlier one within 1 mm, else a new one. O(nodes).
fn node_of(p: [f64; 2], nodes: &mut Vec<[f64; 2]>) -> usize {
    nodes
        .iter()
        .position(|&q| distance(p, q) < SAME_NODE_M)
        .unwrap_or_else(|| {
            nodes.push(p);
            nodes.len() - 1
        })
}

// Every pair of nodes whose segment stays in the free area, both ways, with its length in whole
// millimetres. O(V² · E).
fn visibility_graph(free: &Free, nodes: &[[f64; 2]]) -> Vec<Vec<(u32, u64)>> {
    let mut adjacency = vec![Vec::new(); nodes.len()];
    for i in 0..nodes.len() {
        for j in i + 1..nodes.len() {
            if free.visible(nodes[i], nodes[j]) {
                let mm = millimetres(distance(nodes[i], nodes[j]));
                adjacency[i].push((j as u32, mm));
                adjacency[j].push((i as u32, mm));
            }
        }
    }
    adjacency
}

// The nearest point of each portal that `p` sees, the shortest one kept (ties to the earlier
// portal), with its length in whole millimetres. O(portals · E).
fn portal_link<'a>(
    free: &Free,
    p: [f64; 2],
    portals: impl Iterator<Item = &'a [[f64; 2]; 2]>,
) -> Option<Link> {
    let mut best: Option<Link> = None;
    for &[a, b] in portals {
        let q = geometry::closest_on_segment(p, a, b);
        let mm = millimetres(distance(p, q));
        if best.is_none_or(|(old, _)| mm < old) && free.visible(p, q) {
            best = Some((mm, q));
        }
    }
    best
}

// `pos` moved straight onto `street`'s lot line. O(1).
fn station(street: &WalkStreet, pos: [f64; 2]) -> [f64; 2] {
    let n = street.outward;
    let off = street.edge - (n[0] * pos[0] + n[1] * pos[1]);
    [pos[0] + n[0] * off, pos[1] + n[1] * off]
}

// A way from its raw points: repeated points and points it passes straight through dropped, the
// cap applied, its length summed. O(points).
fn finish(raw: Vec<[f64; 2]>) -> Result<Way, NoWay> {
    let mut points: Vec<[f64; 2]> = Vec::with_capacity(raw.len());
    for p in raw {
        if points.last().is_some_and(|&q| distance(p, q) < SAME_NODE_M) {
            continue;
        }
        while points.len() >= 2
            && geometry::passes_straight(points[points.len() - 2], points[points.len() - 1], p)
        {
            points.pop();
        }
        points.push(p);
    }
    if points.len() == 1 {
        // A door on its street's lot line: a way of no length.
        points.push(points[0]);
    }
    if points.len() > MAX_WAY_POINTS {
        return Err(NoWay::TooManyPoints(points.len()));
    }
    let length: f64 = points.windows(2).map(|leg| distance(leg[0], leg[1])).sum();
    Ok(Way {
        points: points.into_iter().map(f32_point).collect(),
        length_m: length as f32,
        straight: false,
    })
}

fn f32_point(p: [f64; 2]) -> [f32; 2] {
    [p[0] as f32, p[1] as f32]
}

fn f64_point(p: [f32; 2]) -> [f64; 2] {
    [f64::from(p[0]), f64::from(p[1])]
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The leaves and stones on the streets and yards round the player (`docs/vehicles.md` "Street
//! sweeper", `RENDER-165`): which stretches of street and squares of yard have theirs, where each
//! piece lies and how many leaves lie on a square metre. `street_litter.gd` asks the simulation for
//! the streets and the paving and draws what is laid out here; no call here takes the simulation's
//! lock. The pieces follow from the street's number alone, so they lie where they lay when the
//! player comes back.

use godot::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::f32::consts::{PI, TAU};

use crate::simulation::network::graph::{Edge, RegionGraph};
use crate::simulation::network::road_types::RoadCrossSection;
use crate::simulation::network::types::{EdgeClass, TransitType};
use crate::simulation::parcels::hash::mix;

/// A stretch of a street is laid out when its middle comes within this (and half a stretch), and
/// let go of past [`FAR_M`].
const NEAR_M: f32 = 85.0;
const FAR_M: f32 = 115.0;
/// A street is laid out in stretches of about this length, so a road of kilometres costs no more.
const STRETCH_M: f32 = 45.0;
/// An end of a street is a junction for so long.
const END_M: f32 = 6.0;
/// How much lies about, 0 to 1, of the numbers below.
const AMOUNT: f32 = 0.6;
const LEAVES_A_METRE: f32 = 22.0;
const STONES_A_METRE: f32 = 12.0;
/// On a sidewalk the leaves lie against its back, on a yard along the paving's edges and in drifts.
const SIDEWALK_LEAVES_A_METRE: f32 = 11.0;
const KERB_M: f32 = 0.15;
const KERB_UP_M: f32 = 0.12;
/// A yard is laid out in squares of ground of this side.
const SQUARE_M: f32 = 6.0;
const LEAVES_A_SQUARE: f32 = 240.0;
const YARD_NEAR_M: f32 = 48.0;
const YARD_FAR_M: f32 = 66.0;
/// A leaf lies this far over the ground.
const LIFT_M: f32 = 0.012;
const LEAF_COLORS: [[f32; 3]; 6] = [
    [0.36, 0.20, 0.035],
    [0.42, 0.27, 0.05],
    [0.20, 0.10, 0.03],
    [0.13, 0.075, 0.035],
    [0.30, 0.09, 0.025],
    [0.23, 0.17, 0.06],
];
const STONE_COLOR: [f32; 3] = [0.30, 0.27, 0.24];

type Cell = (i32, i32);

/// A row of chances that follows from its seed.
struct Dice(u64);

impl Dice {
    fn of(kind: u64, (x, z): Cell) -> Self {
        Self(mix(mix(kind << 32 ^ u64::from(x as u32)) ^ u64::from(z as u32)))
    }

    // 0 to 1, less than 1.
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(1);
        (mix(self.0) >> 40) as f32 / (1 << 24) as f32
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.roll()
    }

    // The bell curve round zero of the width `deviation`.
    fn bell(&mut self, deviation: f32) -> f32 {
        let (far, turn) = (1.0 - self.roll(), self.roll());
        deviation * (-2.0 * far.ln()).sqrt() * (TAU * turn).cos()
    }
}

/// A street near the player: its line, half the width between its kerbs and the width of its left
/// and right sidewalk, kerb included.
struct Street<'a> {
    id: i32,
    line: &'a [Vector3],
    half_m: f32,
    walks_m: [f32; 2],
}

/// The roads near `at` that carry vehicles in the open, by edge id, each with the width of its left and
/// its right sidewalk, 0 for none. `O(log roads + near ones)`.
pub(super) fn streets_near(
    graph: &RegionGraph,
    at: Vector3,
    radius_m: f32,
) -> impl Iterator<Item = (usize, &Edge, [f32; 2])> {
    let mut near = graph.get_edges_near_point(at, radius_m);
    near.sort_unstable();
    near.into_iter().map(|id| (id, graph.edge(id))).filter_map(|(id, edge)| {
        let open = edge.primary_type == TransitType::Road && edge.class != EdgeClass::Tunnel;
        let (sides, widths) = (edge.sidewalk_sides(), RoadCrossSection::of_edge(edge).sidewalk_widths);
        let walk = |right| if sides.on_lateral(right) { widths.on_lateral(right) } else { 0.0 };
        (open && !edge.deleted).then(|| (id, edge, [walk(false), walk(true)]))
    })
}

/// A stretch that waits to be laid out, on its own piece of the street's line.
struct Stretch {
    key: Cell,
    line: Vec<Vector3>,
    span: f32,
    half_m: f32,
    walks_m: [f32; 2],
    middle: Vector3,
}

/// What lies on a stretch or a square: the draw's number, where it is, and its leaves by the metre.
struct Laid {
    id: i64,
    middle: Vector2,
    leaves: Vec<(Cell, u32)>,
}

/// The pieces of one draw, round `from`: twenty numbers each, as a `MultiMesh` with colours and
/// custom data takes them (the shader's: three chances, and 1 for a leaf).
struct Pieces {
    from: Vector3,
    buffer: Vec<f32>,
    leaves: HashMap<Cell, u32>,
}

impl Pieces {
    fn new(from: Vector3) -> Self {
        Self { from, buffer: Vec::new(), leaves: HashMap::new() }
    }

    // A piece at `at` in the world: a leaf nearly flat, a stone any way up.
    fn lay(&mut self, dice: &mut Dice, is_leaf: bool, at: Vector3) {
        let (size, tilt, high, up) = if is_leaf {
            (dice.between(0.055, 0.115), 0.35, 1.0, LIFT_M)
        } else {
            let size = dice.between(0.012, 0.03);
            (size, 3.0, 2.4, size * 0.4)
        };
        let turn = Vector3::new(dice.bell(tilt), dice.between(-PI, PI), dice.bell(tilt));
        let basis = Basis::from_euler(EulerOrder::YXZ, turn)
            * Basis::from_scale(Vector3::new(size, size * high, size));
        let place = at - self.from + Vector3::UP * up;
        for (row, place) in basis.rows.iter().zip([place.x, place.y, place.z]) {
            self.buffer.extend_from_slice(&[row.x, row.y, row.z, place]);
        }
        let (color, light) = if is_leaf {
            *self.leaves.entry(metre_of(Vector2::new(at.x, at.z))).or_default() += 1;
            let of = (dice.roll() * LEAF_COLORS.len() as f32) as usize;
            (LEAF_COLORS[of], dice.between(0.7, 1.25))
        } else {
            (STONE_COLOR, dice.between(0.5, 1.4))
        };
        let [r, g, b] = color.map(|c| c * light);
        let kind = f32::from(u8::from(is_leaf));
        self.buffer.extend_from_slice(&[r, g, b, 1.0, dice.roll(), dice.roll(), dice.roll(), kind]);
    }
}

fn metre_of(at: Vector2) -> Cell {
    (at.x.floor() as i32, at.y.floor() as i32)
}

fn flat(at: Vector3) -> Vector2 {
    Vector2::new(at.x, at.z)
}

fn middle_of_square((x, z): Cell) -> Vector2 {
    Vector2::new(x as f32 + 0.5, z as f32 + 0.5) * SQUARE_M
}

// How many stretches a street of `span` metres between its ends has.
fn stretches(span: f32) -> usize {
    if span > 1.0 { (span / STRETCH_M).ceil().max(1.0) as usize } else { 0 }
}

// The stretches of `street` whose middles lie within reach of `here` and that `wanted` names, each
// on its own piece of the line: one walk down it. `O(points + stretches)`.
fn near_stretches(
    street: &Street,
    here: Vector2,
    wanted: impl Fn(Cell) -> bool,
    mut take: impl FnMut(Stretch),
) {
    let line = street.line;
    let whole = line.windows(2).map(|w| w[0].distance_to(w[1])).sum::<f32>() - 2.0 * END_M;
    let parts = stretches(whole);
    let (mut i, mut gone) = (0, 0.0);
    for part in 0..parts {
        let span = whole / parts as f32;
        let start = END_M + span * part as f32;
        // The segment the stretch starts on.
        while i + 2 < line.len() && gone + line[i].distance_to(line[i + 1]) <= start {
            gone += line[i].distance_to(line[i + 1]);
            i += 1;
        }
        let key = (street.id, part as i32);
        let middle = along_line(&line[i..], start - gone + span * 0.5, 0.0);
        if flat(middle).distance_to(here) >= NEAR_M + STRETCH_M * 0.5 || !wanted(key) {
            continue;
        }
        let mut piece = vec![along_line(&line[i..], start - gone, 0.0)];
        let mut long = 0.0;
        for &point in &line[i + 1..] {
            long += piece[piece.len() - 1].distance_to(point);
            piece.push(point);
            if long >= span {
                break;
            }
        }
        take(Stretch {
            key,
            line: piece,
            span,
            half_m: street.half_m,
            walks_m: street.walks_m,
            middle,
        });
    }
}

// The point `along` metres down `line` and `aside` to its right.
fn along_line(line: &[Vector3], mut along: f32, aside: f32) -> Vector3 {
    for (i, ends) in line.windows(2).enumerate() {
        let step = ends[1] - ends[0];
        let long = step.length();
        if along <= long || i + 2 == line.len() {
            let right = Vector2::new(-step.z, step.x).try_normalized().unwrap_or_default() * aside;
            return ends[0] + step * (along / long.max(0.001)) + Vector3::new(right.x, 0.0, right.y);
        }
        along -= long;
    }
    line[0]
}

// The litter of a stretch: leaves in drifts against the kerbs, fewer towards the middle, grit
// everywhere along them, leaves on the sidewalks.
fn lay_stretch(of: &Stretch) -> Pieces {
    let mut dice = Dice::of(1, of.key);
    let mut pieces = Pieces::new(of.middle);
    for (side, wide) in [(-1.0, of.walks_m[0]), (1.0, of.walks_m[1])] {
        let wide = wide - KERB_M;
        if wide < 0.5 {
            continue;
        }
        let count = of.span * SIDEWALK_LEAVES_A_METRE * AMOUNT * dice.between(0.6, 1.3);
        for _ in 0..count as usize {
            let back = if dice.roll() < 0.6 {
                (dice.bell(0.3).abs() + 0.05).min(wide)
            } else {
                dice.roll() * wide
            };
            let aside = side * (of.half_m + KERB_M + wide - back);
            let spot = along_line(&of.line, dice.roll() * of.span, aside);
            pieces.lay(&mut dice, true, spot + Vector3::UP * KERB_UP_M);
        }
    }
    let leaves = (of.span * LEAVES_A_METRE * AMOUNT * dice.between(0.5, 1.4)) as usize;
    let stones = (of.span * STONES_A_METRE * AMOUNT) as usize;
    let heaps = ((of.span / 9.0) as usize).max(1) as f32;
    for i in 0..leaves + stones {
        let is_leaf = i < leaves;
        let mut along = dice.roll() * of.span;
        if is_leaf && dice.roll() < 0.6 {
            let heap = (dice.roll() * heaps).floor();
            let drift = heap + 0.5 + 0.35 * (heap * 12.9 + of.key.0 as f32).sin();
            along = (drift * of.span / heaps + dice.bell(0.8)).clamp(0.0, of.span);
        }
        let side = if dice.roll() < 0.5 { 1.0 } else { -1.0 };
        let inward = if dice.roll() < 0.86 {
            (dice.bell(0.42).abs() + 0.04).min(of.half_m)
        } else {
            dice.roll() * of.half_m
        };
        let spot = along_line(&of.line, along, side * (of.half_m - inward));
        pieces.lay(&mut dice, is_leaf, spot);
    }
    pieces
}

// Where the leaves of a square of yard may lie, and the chances that follow.
fn square_points(square: Cell) -> (Vec<Vector2>, Dice) {
    let mut dice = Dice::of(2, square);
    let corner = Vector2::new(square.0 as f32, square.1 as f32) * SQUARE_M;
    let points = (0..(LEAVES_A_SQUARE * AMOUNT).round() as usize)
        .map(|_| corner + Vector2::new(dice.roll(), dice.roll()) * SQUARE_M)
        .collect();
    (points, dice)
}

// The leaves of a square whose points lie as `lie` says (`SimulationNode.get_paved_lot`): in
// patches over the open yard, everywhere along its edges. `None` where no leaf lies.
fn lay_square(square: Cell, lie: &[Vector2]) -> Option<Pieces> {
    let (points, mut dice) = square_points(square);
    let mut pieces: Option<Pieces> = None;
    for (at, lie) in points.iter().zip(lie) {
        if !lie.x.is_finite() {
            continue;
        }
        let patch = 0.5
            + 0.5 * (at.x * 0.31 + 2.0 * (at.y * 0.17).sin()).sin() * (at.y * 0.27 + 1.3).sin();
        if dice.roll() > (lie.y * 4.0).max(0.06 + 0.8 * patch.powi(3)) {
            continue;
        }
        let corner = Vector2::new(square.0 as f32, square.1 as f32) * SQUARE_M;
        pieces
            .get_or_insert_with(|| Pieces::new(Vector3::new(corner.x, lie.x, corner.y)))
            .lay(&mut dice, true, Vector3::new(at.x, lie.x, at.y));
    }
    pieces
}

#[derive(Default)]
struct Book {
    streets: BTreeMap<Cell, Laid>,
    // A square without any leaf is kept too, so that it is not asked for again.
    yards: BTreeMap<Cell, Option<Laid>>,
    // What is near and not laid out yet, the nearest last.
    waiting: Vec<Stretch>,
    squares: Vec<Cell>,
    leaves: HashMap<Cell, u32>,
    // The draws so far.
    made: i64,
}

impl Book {
    // Keeps what is near `here`, notes what is to be laid out of `streets` and the ground, and gives
    // the draws that lie too far off now. `O(streets' points + what is held)`.
    fn choose<'a>(&mut self, here: Vector2, streets: impl Iterator<Item = Street<'a>>) -> Vec<i64> {
        let mut gone = Vec::new();
        self.streets.retain(|_, laid| {
            let stays = laid.middle.distance_to(here) <= FAR_M + STRETCH_M * 0.5;
            if !stays {
                gone.push(take_back(laid, &mut self.leaves));
            }
            stays
        });
        self.yards.retain(|&square, laid| {
            let stays = middle_of_square(square).distance_to(here) <= YARD_FAR_M;
            if let Some(laid) = laid.as_ref().filter(|_| !stays) {
                gone.push(take_back(laid, &mut self.leaves));
            }
            stays
        });
        self.waiting.clear();
        for street in streets.filter(|street| street.half_m > 1.0) {
            let (held, waiting) = (&self.streets, &mut self.waiting);
            near_stretches(&street, here, |key| !held.contains_key(&key), |of| waiting.push(of));
        }
        let away = |of: &Stretch| flat(of.middle).distance_squared_to(here);
        (self.waiting).sort_by(|a, b| away(b).total_cmp(&away(a)).then(b.key.cmp(&a.key)));
        let (low, high) = [-YARD_NEAR_M, YARD_NEAR_M].map(|by| (here + Vector2::new(by, by)) / SQUARE_M).into();
        let (low, high) = (metre_of(low), metre_of(high));
        self.squares.clear();
        self.squares.extend(
            (low.1..=high.1)
                .flat_map(|z| (low.0..=high.0).map(move |x| (x, z)))
                .filter(|&square| middle_of_square(square).distance_to(here) < YARD_NEAR_M)
                .filter(|square| !self.yards.contains_key(square)),
        );
        let away = |&of: &Cell| middle_of_square(of).distance_squared_to(here);
        self.squares.sort_by(|a, b| away(b).total_cmp(&away(a)).then(b.cmp(a)));
        gone
    }

    // Lays out the nearest stretch that waits.
    fn next_stretch(&mut self) -> Option<(i64, Pieces)> {
        let stretch = self.waiting.pop()?;
        let pieces = lay_stretch(&stretch);
        let laid = self.laid(flat(stretch.middle), &pieces);
        let id = laid.id;
        self.streets.insert(stretch.key, laid);
        Some((id, pieces))
    }

    // Lays out the nearest square that waits, whose points lie as `lie` says.
    fn next_square(&mut self, lie: &[Vector2]) -> Option<(i64, Pieces)> {
        let square = self.squares.pop()?;
        let pieces = lay_square(square, lie);
        let laid = pieces.as_ref().map(|pieces| self.laid(middle_of_square(square), pieces));
        let id = laid.as_ref().map(|laid| laid.id);
        self.yards.insert(square, laid);
        id.zip(pieces)
    }

    fn laid(&mut self, middle: Vector2, pieces: &Pieces) -> Laid {
        let leaves: Vec<(Cell, u32)> = pieces.leaves.iter().map(|(&at, &n)| (at, n)).collect();
        for &(at, count) in &leaves {
            *self.leaves.entry(at).or_default() += count;
        }
        self.made += 1;
        Laid { id: self.made, middle, leaves }
    }
}

// Takes what was laid out of the count of leaves; its draw.
fn take_back(laid: &Laid, leaves: &mut HashMap<Cell, u32>) -> i64 {
    for (at, count) in &laid.leaves {
        if let Some(there) = leaves.get_mut(at) {
            *there -= count;
            if *there == 0 {
                leaves.remove(at);
            }
        }
    }
    laid.id
}

/// The leaves and stones round the player, for `street_litter.gd`.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct LitterField {
    book: Book,
}

#[godot_api]
impl LitterField {
    /// The streets within this of the player are to be given to [`Self::choose`].
    #[constant]
    pub const REACH_M: i32 = (NEAR_M + STRETCH_M * 0.5) as i32 + 1;

    /// Forgets everything; the caller drops its draws.
    #[func]
    pub fn clear(&mut self) {
        self.book = Book { made: self.book.made, ..Book::default() };
    }

    /// The player is at `at`, near `streets` (`SimulationNode.get_streets_near`): what is near waits
    /// to be laid out, and the numbers of the draws that are too far off now are given back.
    /// `O(the streets' points + what is laid out)`.
    #[func]
    pub fn choose(&mut self, at: Vector3, streets: VarDictionary) -> PackedInt64Array {
        let ids: PackedInt32Array = streets.at("ids").to();
        let counts: PackedInt32Array = streets.at("counts").to();
        let points: PackedVector3Array = streets.at("points").to();
        let widths: PackedVector3Array = streets.at("widths").to();
        let mut rest = points.as_slice();
        let near = (ids.as_slice().iter().zip(counts.as_slice())).zip(widths.as_slice()).map(
            |((&id, &count), width)| {
                let (line, after) = rest.split_at(count as usize);
                rest = after;
                Street { id, line, half_m: width.x * 0.5, walks_m: [width.y, width.z] }
            },
        );
        PackedInt64Array::from(self.book.choose(flat(at), near))
    }

    /// Lays out the nearest stretch of street that waits: `id`, the number of its draw, `from`, where
    /// it stands, and `buffer`, its `MultiMesh`'s with colours and custom data. Empty for none.
    /// `O(its pieces)`, some 1,500.
    #[func]
    pub fn lay_stretch(&mut self) -> VarDictionary {
        draw_of(self.book.next_stretch())
    }

    /// Where the leaves of the nearest square of yard that waits may lie, for
    /// `SimulationNode.get_paved_lot`; empty for none.
    #[func]
    pub fn square_points(&self) -> PackedVector2Array {
        let points = self.book.squares.last().map(|&square| square_points(square).0);
        PackedVector2Array::from(points.unwrap_or_default())
    }

    /// Lays out that square, its points lying as `lie` says; as [`Self::lay_stretch`].
    #[func]
    pub fn lay_square(&mut self, lie: PackedVector2Array) -> VarDictionary {
        draw_of(self.book.next_square(lie.as_slice()))
    }

    /// The leaves lying on the square metre at `at`.
    #[func]
    pub fn leaves_at(&self, at: Vector2) -> i64 {
        self.book.leaves.get(&metre_of(at)).map_or(0, |&leaves| i64::from(leaves))
    }

    /// The square metres with leaves, for the tests.
    #[func]
    pub fn metres_with_leaves(&self) -> i64 {
        self.book.leaves.len() as i64
    }
}

fn draw_of(laid: Option<(i64, Pieces)>) -> VarDictionary {
    laid.map_or_else(VarDictionary::new, |(id, pieces)| {
        vdict! {
            "id": id,
            "from": pieces.from,
            "buffer": PackedFloat32Array::from(pieces.buffer),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::network::graph::SidewalkSides;
    use crate::simulation::network::types::{NodeType, TransitFlags};

    const ROW: usize = 20;

    fn street(line: &[Vector3]) -> Street<'_> {
        Street { id: 7, line, half_m: 3.5, walks_m: [2.5, 0.0] }
    }

    // Lays out all that waits near `here`, every yard bare.
    fn fill(book: &mut Book, here: Vector2, line: &[Vector3]) -> Vec<(i64, Pieces)> {
        book.choose(here, std::iter::once(street(line)));
        let laid = std::iter::from_fn(|| book.next_stretch()).collect();
        while !book.squares.is_empty() {
            assert!(book.next_square(&[]).is_none());
        }
        laid
    }

    #[test]
    fn leaves_lie_by_the_kerbs_and_on_the_sidewalk_and_go_with_their_street() {
        let line = [Vector3::ZERO, Vector3::new(60.0, 1.0, 0.0)];
        let mut book = Book::default();
        let laid = fill(&mut book, Vector2::new(30.0, 0.0), &line);
        assert_eq!(laid.len(), 2, "48 m between its ends");
        let count = |z: f32| -> u32 {
            (10..50).filter_map(|x| book.leaves.get(&metre_of(Vector2::new(x as f32, z)))).sum()
        };
        let (kerbs, middle) = (count(3.4) + count(-3.4), count(0.5) + count(-0.5));
        assert!(kerbs > 100 && middle * 4 < kerbs, "{kerbs} by the kerbs, {middle} in the middle");
        // The left sidewalk runs from the kerb at 3.65 m to 6 m; the right side has none.
        assert!(count(-5.5) > 40 && count(5.5) == 0, "{} on the sidewalk", count(-5.5));
        for (_, pieces) in &laid {
            assert_eq!(pieces.buffer.len() % ROW, 0);
            for row in pieces.buffer.chunks(ROW) {
                let at = pieces.from + Vector3::new(row[3], row[7], row[11]);
                let road = at.x / 60.0 + if at.z < -3.6 { KERB_UP_M } else { 0.0 };
                assert!((at.y - road).abs() < 0.03, "{at:?} over a road at {road}");
                assert!(row[..ROW].iter().all(|v| v.is_finite()));
            }
        }
        // The same pieces when the player comes back.
        let mut gone = book.choose(Vector2::new(3000.0, 0.0), std::iter::empty());
        gone.sort_unstable();
        assert_eq!(gone, laid.iter().map(|(id, _)| *id).collect::<Vec<_>>());
        assert!(book.leaves.is_empty() && book.streets.is_empty());
        let again = fill(&mut book, Vector2::new(30.0, 0.0), &line);
        assert!(again.iter().zip(&laid).all(|(a, b)| a.0 != b.0 && a.1.buffer == b.1.buffer));
    }

    #[test]
    fn streets_are_the_open_roads_nearby_with_the_sidewalks_they_have() {
        let mut graph = RegionGraph::new();
        let mut road = |z: f32, sides: SidewalkSides, change: fn(&mut Edge)| {
            let points = vec![Vector3::new(0.0, 0.0, z), Vector3::new(50.0, 0.0, z)];
            let [start_node, end_node] =
                [0, 1].map(|i| graph.add_node(points[i], NodeType::Junction));
            let mut edge = Edge {
                start_node,
                end_node,
                primary_type: TransitType::Road,
                allowed_types: TransitFlags::CAR,
                geometry: points.clone(),
                physical_geometry: points,
                ..Default::default()
            };
            edge.set_sidewalks(sides);
            change(&mut edge);
            graph.add_edge(edge)
        };
        let both = road(0.0, SidewalkSides::BOTH, |_| ());
        let right = road(10.0, SidewalkSides::RIGHT, |_| ());
        let country = road(20.0, SidewalkSides::NONE, |_| ());
        road(30.0, SidewalkSides::BOTH, |edge| edge.class = EdgeClass::Tunnel);
        road(40.0, SidewalkSides::BOTH, |edge| edge.primary_type = TransitType::Foot);
        road(900.0, SidewalkSides::BOTH, |_| ());
        let near: Vec<(usize, [bool; 2])> = streets_near(&graph, Vector3::ZERO, 100.0)
            .map(|(id, _, walks)| (id, walks.map(|wide| wide > 1.0)))
            .collect();
        let expected = [(both, [true; 2]), (right, [false, true]), (country, [false; 2])];
        assert_eq!(near, expected);
    }

    // A stretch cut from a long winding road lies where the whole road has it, on few points.
    #[test]
    fn a_stretch_of_a_long_road_lies_on_it() {
        let road: Vec<Vector3> = (0..800)
            .map(|i| i as f32)
            .map(|i| Vector3::new(i * 4.0, (i * 0.05).sin(), 30.0 * (i * 0.02).sin()))
            .collect();
        let whole = road.windows(2).map(|w| w[0].distance_to(w[1])).sum::<f32>() - 2.0 * END_M;
        let span = whole / stretches(whole) as f32;
        let mut seen = 0;
        for x in (0..3200).step_by(160) {
            near_stretches(&street(&road), Vector2::new(x as f32, 0.0), |_| true, |of| {
                seen += 1;
                assert!(of.line.len() < 20 && (of.span - span).abs() < 0.001);
                let start = END_M + span * of.key.1 as f32;
                for share in [0.01, 0.37, 0.5, 0.99] {
                    let here = along_line(&of.line, span * share, 3.0);
                    let there = along_line(&road, start + span * share, 3.0);
                    assert!(here.distance_to(there) < 0.05, "{here:?} {there:?}");
                }
            });
        }
        assert!(seen > 60, "{seen}");
    }

    #[test]
    fn a_yards_leaves_lie_where_it_is_paved_most_along_its_edges() {
        let square = (3, -2);
        let (points, _) = square_points(square);
        // Paved over one half, its edge in the other half's first metre.
        let lie = |edge: f32| -> Vec<Vector2> {
            (points.iter())
                .map(|at| Vector2::new(if at.x < 21.0 { 5.0 } else { f32::NAN }, edge))
                .collect()
        };
        let count = |edge| lay_square(square, &lie(edge)).map_or(0, |of| of.buffer.len() / ROW);
        let paved = points.iter().filter(|at| at.x < 21.0).count();
        assert!(count(0.0) > 0 && count(0.0) * 2 < count(0.25), "{} {}", count(0.0), count(0.25));
        assert_eq!(count(0.25), paved, "all of them along an edge");
        assert!(lay_square(square, &[]).is_none());
    }
}

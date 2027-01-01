// SPDX-License-Identifier: GPL-3.0-or-later

//! The garbage bins round the camera as the game draws them (`docs/vehicles.md` "Garbage
//! collection", `RENDER-162`): which squares of ground to ask the simulation for, what stands in
//! them, and the instances each model draws. `garbage_bins.gd` holds the models and hands over
//! the simulation's answers; no call here takes the simulation's lock.

use godot::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::simulation::parcels::hash::mix;

/// The side of a square of ground that is asked for as one.
const SIDE_M: f32 = 64.0;
/// How far the full models are drawn, the simple ones, and the sacks and litter.
const NEAR_M: f32 = 32.0;
const FAR_M: f32 = 240.0;
const SACKS_M: f32 = 130.0;
/// Squares to each side of the camera's own within [`FAR_M`].
const REACH: i32 = 4;
/// A square where sacks are drawn is asked for again after so long, one at a time.
const AGAIN_MS: i64 = 3000;
const AGAIN_APART_MS: i64 = 200;
/// The models are sorted into near and far anew after so far.
const MOVED_M: f32 = 5.0;

/// The kinds, as the simulation numbers them (`BinKind`).
const BIG_GREEN: usize = 2;
const SHED: usize = 3;
/// The draws: each kind near and far, the kinds that fall lying down, near and far, then the pieces
/// of litter, of which the sacks come first and once more at the end in their simple form.
const DOWN: usize = 8;
const PIECES: usize = DOWN + 2 * SHED;
const PIECE_KINDS: usize = 16;
const SACK_KINDS: usize = 5;
const DRAWS: usize = PIECES + PIECE_KINDS + SACK_KINDS;
/// The white bag beside a small bin.
const WHITE_BAG: usize = 3;

/// Where the sacks lie in a bin's own frame, the third on top of the others: a small bin's, a big
/// one's and a shed's, clear of its door.
const SACK_PLACES: [[Vector3; 3]; 3] = [
    [Vector3::new(0.24, 0.0, 0.70), Vector3::new(-0.33, 0.0, 0.74), Vector3::new(-0.03, 0.5, 0.70)],
    [Vector3::new(0.30, 0.0, 0.76), Vector3::new(-0.29, 0.0, 0.72), Vector3::new(0.02, 0.5, 0.72)],
    [Vector3::new(1.05, 0.0, 3.02), Vector3::new(1.64, 0.0, 3.06), Vector3::new(1.34, 0.5, 3.02)],
];
/// A shed's own bins stand this near its middle.
const IN_SHED_M: f32 = 2.6;
/// The sacks beside a bin that lies are this far aside.
const FALLEN_ASIDE_M: f32 = 0.17;

/// The solid ones are kept in squares of this side, each in every square it reaches into.
const SOLID_M: f32 = 4.0;
/// A car's or a walker's own half width, at most.
const SOLID_REACH_M: f32 = 2.0;
/// From a kind's middle to its walls, and the same of one that lies.
const HALVES: [Vector2; 4] = [
    Vector2::new(0.28, 0.34),
    Vector2::new(0.28, 0.34),
    Vector2::new(0.66, 0.37),
    Vector2::new(1.82, 2.62),
];
const LYING_HALVES: [Vector2; 2] = [Vector2::new(0.30, 0.54), Vector2::new(0.69, 0.59)];

type Square = (i32, i32);
/// A bin's place when it stands at home, its name even while it lies elsewhere.
type Home = [u32; 3];

fn name_of(home: Vector3) -> Home {
    // Adding zero makes one of both zeros.
    [home.x, home.y, home.z].map(|v| (v + 0.0).to_bits())
}

fn square_of(at: Vector2, side_m: f32) -> Square {
    let square = (at / side_m).floor();
    (square.x as i32, square.y as i32)
}

fn halves(kind: usize, lies: bool) -> Vector2 {
    if lies { LYING_HALVES[usize::from(kind == BIG_GREEN)] } else { HALVES[kind.min(SHED)] }
}

// The pose of a bin that lies at `fall` (its ground centre and yaw).
fn lying(fall: Vector4, big: bool) -> Transform3D {
    let (sin, cos) = fall.w.sin_cos();
    let basis = Basis::from_cols(
        Vector3::new(cos, 0.0, -sin),
        Vector3::new(sin, 0.0, cos),
        Vector3::new(0.0, -1.0, 0.0),
    );
    let (up, along) = if big { (0.41, 0.59) } else { (0.38, 0.54) };
    let centre = Vector3::new(fall.x, fall.y + up, fall.z);
    Transform3D::new(basis, centre - basis.col_b() * along)
}

// Which sack lies `k`th beside the bin at `place` of the building of `key`.
fn sack_kind(key: i64, place: i64, k: usize) -> usize {
    if k == 2 {
        return WHITE_BAG;
    }
    [0, 1, 0, 1, 2, 0, 1, 2][mix(key as u64 ^ mix(place as u64 * 3 + k as u64)) as usize & 7]
}

fn upright(at: Vector3, yaw: f32) -> Transform3D {
    let (sin, cos) = yaw.sin_cos();
    let basis = Basis::from_cols(
        Vector3::new(cos, 0.0, -sin),
        Vector3::UP,
        Vector3::new(sin, 0.0, cos),
    );
    Transform3D::new(basis, at)
}

fn push_pose(buffer: &mut Vec<f32>, pose: &Transform3D) {
    let place = [pose.origin.x, pose.origin.y, pose.origin.z];
    for (row, place) in pose.basis.rows.iter().zip(place) {
        buffer.extend_from_slice(&[row.x, row.y, row.z, place]);
    }
}

/// A bin or shed as the simulation told of it.
#[derive(Clone, Debug, PartialEq)]
struct Bin {
    home: Vector3,
    yaw: f32,
    kind: usize,
    sacks: usize,
    /// The building and its place there.
    key: i64,
    place: i64,
    fall: Option<Vector4>,
    /// Five numbers a piece: its place, yaw and kind.
    litter: Vec<[f32; 5]>,
}

impl Bin {
    // The squares of SOLID_M it can be touched from.
    fn solid_squares(&self) -> impl Iterator<Item = Square> + use<> {
        let at = self.fall.map_or(self.home, |fall| Vector3::new(fall.x, fall.y, fall.z));
        let at = Vector2::new(at.x, at.z);
        let room = halves(self.kind, self.fall.is_some()).length() + SOLID_REACH_M;
        let low = square_of(at - Vector2::splat(room), SOLID_M);
        let high = square_of(at + Vector2::splat(room), SOLID_M);
        (low.0..=high.0).flat_map(move |x| (low.1..=high.1).map(move |z| (x, z)))
    }
}

/// What a square of ground holds.
#[derive(Default)]
struct Ground {
    /// A shed comes before its own bins.
    bins: Vec<Bin>,
    /// Changes when what stands there may ([`Book::compare`]).
    stamp: i64,
    asked_ms: i64,
    stale: bool,
}

/// The bins round the camera.
#[derive(Default)]
struct Book {
    squares: BTreeMap<Square, Ground>,
    index: HashMap<Home, (Square, usize)>,
    solid: HashMap<Square, Vec<Home>>,
    /// Those a helper or the player has in hand, drawn elsewhere, and those on their way down.
    taken: HashSet<Home>,
    moving: HashSet<Home>,
    /// The square last searched from, and when to search from it again.
    searched: Option<Square>,
    search_ms: i64,
    /// The square of a bin just pushed: its litter is asked for at once.
    pushed: Option<Square>,
    /// Where the camera was when the draws were last laid out; `None` when they are out of date.
    laid_at: Option<Vector3>,
}

impl Book {
    fn bin(&self, home: Vector3) -> Option<&Bin> {
        let &(square, i) = self.index.get(&name_of(home))?;
        Some(&self.squares[&square].bins[i])
    }

    // Changes a bin and where it is solid.
    fn change(&mut self, home: Vector3, change: impl FnOnce(&mut Bin)) {
        let name = name_of(home);
        let Some(&(square, i)) = self.index.get(&name) else { return };
        let bin = &mut self.squares.get_mut(&square).expect("indexed").bins[i];
        let before = bin.solid_squares();
        change(bin);
        let after = bin.solid_squares();
        for square in before {
            self.forget_solid(square, name);
        }
        for square in after {
            self.solid.entry(square).or_default().push(name);
        }
        self.laid_at = None;
    }

    fn forget_solid(&mut self, square: Square, name: Home) {
        if let Some(names) = self.solid.get_mut(&square) {
            names.retain(|&held| held != name);
            if names.is_empty() {
                self.solid.remove(&square);
            }
        }
    }

    fn empty(&mut self, square: Square) {
        let Some(ground) = self.squares.get_mut(&square) else { return };
        for bin in std::mem::take(&mut ground.bins) {
            let name = name_of(bin.home);
            // Another square's by now: its building was replaced by one with its middle there.
            if self.index.get(&name).is_none_or(|held| held.0 != square) {
                continue;
            }
            self.index.remove(&name);
            for square in bin.solid_squares() {
                self.forget_solid(square, name);
            }
        }
    }

    // Takes the answer for a square. O(its bins), and O(squares held) when too many are.
    fn put(&mut self, square: Square, bins: Vec<Bin>, stamp: i64, whole: bool, now_ms: i64) {
        self.pushed = None;
        let held = self.squares.contains_key(&square);
        let ground = self.squares.entry(square).or_default();
        (ground.asked_ms, ground.stamp, ground.stale) = (now_ms, stamp, !whole);
        if !held || ground.bins != bins {
            self.empty(square);
            for (i, bin) in bins.iter().enumerate() {
                let name = name_of(bin.home);
                if let Some((other, k)) = self.index.insert(name, (square, i))
                    && other != square
                {
                    for square in self.squares[&other].bins[k].solid_squares() {
                        self.forget_solid(square, name);
                    }
                }
                for square in bin.solid_squares() {
                    self.solid.entry(square).or_default().push(name);
                }
            }
            self.squares.entry(square).or_default().bins = bins;
            self.laid_at = None;
        }
        let across = 2 * REACH as usize + 1;
        if self.squares.len() > 4 * across * across {
            let home = self.searched.unwrap_or(square);
            let behind: Vec<Square> = (self.squares.keys().copied())
                .filter(|of| (of.0 - home.0).abs().max((of.1 - home.1).abs()) > REACH)
                .collect();
            for square in behind {
                self.empty(square);
                self.squares.remove(&square);
            }
        }
    }

    // The square to ask for now, if any: a pushed bin's, else the nearest in reach that is missing
    // or stale; with all here the one where sacks are drawn that was asked for longest ago, and
    // then none for a while. O(squares in reach).
    fn next(&mut self, at: Vector2, now_ms: i64) -> Option<Square> {
        let home = square_of(at, SIDE_M);
        if self.searched != Some(home) {
            self.searched = Some(home);
            self.search_ms = 0;
        }
        if self.pushed.is_some() {
            return self.pushed;
        }
        if now_ms < self.search_ms {
            return None;
        }
        let (mut best, mut least) = (None, FAR_M + SIDE_M);
        let (mut oldest, mut since) = (None, now_ms - AGAIN_MS);
        for x in home.0 - REACH..=home.0 + REACH {
            for z in home.1 - REACH..=home.1 + REACH {
                let middle = Vector2::new(x as f32 + 0.5, z as f32 + 0.5) * SIDE_M;
                let far = at.distance_to(middle);
                match self.squares.get(&(x, z)) {
                    Some(ground) if !ground.stale => {
                        if far < SACKS_M && ground.asked_ms < since {
                            (oldest, since) = (Some((x, z)), ground.asked_ms);
                        }
                    }
                    _ if far < least => (best, least) = (Some((x, z)), far),
                    _ => {}
                }
            }
        }
        if best.is_none() {
            self.search_ms = now_ms + AGAIN_APART_MS;
        }
        best.or(oldest)
    }

    // Marks the held squares to be asked for again whose stamp differs from `stamps`, `side` by
    // `side` squares from `first`, x first, and those beyond them.
    fn compare(&mut self, first: Square, side: i32, stamps: &[i64]) {
        for (&(x, z), ground) in &mut self.squares {
            let (x, z) = (x - first.0, z - first.1);
            let inside = (0..side).contains(&x) && (0..side).contains(&z);
            let now = inside.then(|| stamps.get((z * side + x) as usize)).flatten();
            ground.stale |= now != Some(&ground.stamp);
        }
        self.search_ms = 0;
    }

    // Each draw's instances, or `None` while the last ones still serve. O(bins and pieces held).
    fn lay(&mut self, eye: Vector3) -> Option<Vec<Vec<f32>>> {
        if self.laid_at.is_some_and(|at| at.distance_to(eye) <= MOVED_M) {
            return None;
        }
        self.laid_at = Some(eye);
        let mut draws = vec![Vec::new(); DRAWS];
        for ground in self.squares.values() {
            // The shed whose bins follow, and the sacks that lie before it so far.
            let mut shed: Option<(Transform3D, usize)> = None;
            for bin in &ground.bins {
                let far = bin.home.distance_to(eye);
                if far > FAR_M {
                    continue;
                }
                let name = name_of(bin.home);
                let (taken, low) = (self.taken.contains(&name), far > NEAR_M);
                let mut pose = upright(bin.home, bin.yaw);
                if bin.kind == SHED {
                    shed = Some((pose, 0));
                } else if shed.is_some_and(|(at, _)| bin.home.distance_to(at.origin) > IN_SHED_M) {
                    shed = None;
                }
                if far < SACKS_M {
                    let litter = if taken { &[] } else { bin.litter.as_slice() };
                    for &[x, y, z, yaw, kind] in litter {
                        let piece = upright(Vector3::new(x, y, z), yaw);
                        push_pose(&mut draws[piece_draw(kind as usize, low)], &piece);
                    }
                    let (of, places, sacks) = match &mut shed {
                        Some((pose, lie)) => {
                            let sacks = *lie..(*lie + bin.sacks).min(3);
                            *lie = sacks.end;
                            (*pose, SACK_PLACES[2], sacks)
                        }
                        None => {
                            if bin.fall.is_some() {
                                pose.origin += pose.basis.col_a() * FALLEN_ASIDE_M;
                            }
                            let sacks = if taken { 0 } else { bin.sacks.min(3) };
                            (pose, SACK_PLACES[usize::from(bin.kind == BIG_GREEN)], 0..sacks)
                        }
                    };
                    for k in sacks {
                        let at = of * places[k];
                        let yaw = at.x * 7.3 + at.z * 5.1 + k as f32 * 2.4;
                        let kind = sack_kind(bin.key, bin.place, k);
                        push_pose(&mut draws[piece_draw(kind, low)], &upright(at, yaw));
                    }
                }
                if taken || self.moving.contains(&name) {
                    continue;
                }
                let slot = bin.kind * 2 + usize::from(low);
                match bin.fall {
                    Some(fall) => {
                        push_pose(&mut draws[DOWN + slot], &lying(fall, bin.kind == BIG_GREEN));
                    }
                    None => push_pose(&mut draws[slot], &upright(bin.home, bin.yaw)),
                }
            }
        }
        Some(draws)
    }
}

// The draw of a piece of litter; only the sacks have a simple form.
fn piece_draw(kind: usize, low: bool) -> usize {
    PIECES + if low && kind < SACK_KINDS { PIECE_KINDS + kind } else { kind.min(PIECE_KINDS - 1) }
}

/// The garbage bins round the camera: what `garbage_bins.gd` draws and asks the simulation for,
/// and what stands in a car's way. A bin goes by `home`, its place when it stands at home.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GarbageView {
    book: Book,
}

#[godot_api]
impl GarbageView {
    /// The side of the squares of ground that the simulation is asked for.
    #[constant]
    pub const SIDE_M: i32 = SIDE_M as i32;
    /// The squares a side about the camera's own that are kept.
    #[constant]
    pub const ACROSS: i32 = 2 * REACH + 1;

    /// Forgets every bin.
    #[func]
    pub fn clear(&mut self) {
        self.book = Book::default();
    }

    /// The square to ask the simulation for now, seen from `at` at `now_ms`, as an array of one;
    /// empty for none. `O(squares in reach)`, 81, and `O(1)` while all are here.
    #[func]
    pub fn next(&mut self, at: Vector2, now_ms: i64) -> Array<Vector2i> {
        (self.book.next(at, now_ms).into_iter()).map(|(x, z)| Vector2i::new(x, z)).collect()
    }

    /// Takes the simulation's `answer` for a square (`SimulationNode.get_garbage_bins`).
    /// `O(its bins)`.
    #[func]
    pub fn put(&mut self, square: Vector2i, answer: VarDictionary, now_ms: i64) {
        let rows: PackedFloat32Array = answer.at("bins").to();
        let ids: PackedInt64Array = answer.at("ids").to();
        let falls: VarDictionary = answer.at("falls").to();
        let litter: VarDictionary = answer.at("litter").to();
        let bins = (rows.as_slice().as_chunks::<6>().0.iter().zip(ids.as_slice().as_chunks::<2>().0))
            .map(|(&[x, y, z, yaw, kind, sacks], &[key, place])| {
                let home = Vector3::new(x, y, z);
                let pieces = litter.get(home).map(|of| of.to::<PackedFloat32Array>());
                Bin {
                    home,
                    yaw,
                    kind: (kind as usize).min(SHED),
                    sacks: sacks as usize,
                    key,
                    place,
                    fall: falls.get(home).map(|fall| fall.to()),
                    litter: pieces.map_or(Vec::new(), |of| of.as_slice().as_chunks().0.to_vec()),
                }
            })
            .collect();
        let stamp = answer.get("stamp").map_or(0, |stamp| stamp.to());
        let whole = answer.get("whole").is_none_or(|whole| whole.to());
        self.book.put((square.x, square.y), bins, stamp, whole, now_ms);
    }

    /// The first of the squares about `at` to give the stamps of ([`Self::compare`]).
    #[func]
    pub fn first_square(&self, at: Vector2) -> Vector2i {
        let (x, z) = square_of(at, SIDE_M);
        Vector2i::new(x - REACH, z - REACH)
    }

    /// Some building changed: asks again only for the squares whose stamp is another now
    /// (`SimulationNode.get_garbage_stamps` of [`Self::ACROSS`] squares a side from `first`).
    /// `O(squares held)`.
    #[func]
    pub fn compare(&mut self, first: Vector2i, stamps: PackedInt64Array) {
        self.book.compare((first.x, first.y), Self::ACROSS, stamps.as_slice());
    }

    /// Asks again for every square.
    #[func]
    pub fn refresh(&mut self) {
        self.book.compare((0, 0), 0, &[]);
    }

    /// Leaves the one of `home` undrawn and out of the way while something else holds it, or puts
    /// it back.
    #[func]
    pub fn take(&mut self, home: Vector3, is_taken: bool) {
        let name = name_of(home);
        if is_taken {
            self.book.taken.insert(name);
        } else {
            self.book.taken.remove(&name);
        }
        self.book.laid_at = None;
    }

    /// Whether something else holds the one of `home`.
    #[func]
    pub fn is_taken(&self, home: Vector3) -> bool {
        self.book.taken.contains(&name_of(home))
    }

    /// How many are held elsewhere.
    #[func]
    pub fn taken_count(&self) -> i64 {
        self.book.taken.len() as i64
    }

    /// The bin of `home` stands upright again without its sacks and litter.
    #[func]
    pub fn clear_sacks(&mut self, home: Vector3) {
        self.book.change(home, |bin| {
            (bin.sacks, bin.fall) = (0, None);
            bin.litter.clear();
        });
    }

    /// The bin of `home` unless it is held or on its way down: `key`, `place`, `yaw` and `kind`;
    /// else empty.
    #[func]
    pub fn loose(&self, home: Vector3) -> VarDictionary {
        let (name, mut out) = (name_of(home), VarDictionary::new());
        if let Some(bin) = self.book.bin(home)
            && !self.book.taken.contains(&name)
            && !self.book.moving.contains(&name)
        {
            out.set("key", bin.key);
            out.set("place", bin.place);
            out.set("yaw", bin.yaw);
            out.set("kind", bin.kind as i64);
        }
        out
    }

    /// The bin of `home` was pushed over to `fall`: it is solid there, drawn by the caller until
    /// [`Self::landed`], and its square is asked for next.
    #[func]
    pub fn pushed(&mut self, home: Vector3, fall: Vector4) {
        self.book.change(home, |bin| bin.fall = Some(fall));
        if let Some(&(square, _)) = self.book.index.get(&name_of(home)) {
            self.book.pushed = Some(square);
            self.book.moving.insert(name_of(home));
        }
    }

    /// The bin of `home` lies still.
    #[func]
    pub fn landed(&mut self, home: Vector3) {
        self.book.moving.remove(&name_of(home));
        self.book.laid_at = None;
    }

    /// The ground centre and yaw of the bin of `home` if it lies, else infinite.
    #[func]
    pub fn fall_of(&self, home: Vector3) -> Vector4 {
        let fall = self.book.bin(home).and_then(|bin| bin.fall);
        fall.unwrap_or(Vector4::splat(f32::INFINITY))
    }

    /// Whether the bin of `home` is here and lies elsewhere than at `fall`, infinite for standing.
    #[func]
    pub fn has_moved(&self, home: Vector3, fall: Vector4) -> bool {
        self.book.bin(home).is_some() && self.fall_of(home) != fall
    }

    /// What may stand in the way at `at`: by home, its yaw there and its kind. `O(1)`.
    #[func]
    pub fn solid_at(&self, at: Vector2) -> VarDictionary {
        let mut out = VarDictionary::new();
        for name in self.book.solid.get(&square_of(at, SOLID_M)).into_iter().flatten() {
            if !self.book.taken.contains(name) {
                let Some(&(square, i)) = self.book.index.get(name) else { continue };
                let bin = &self.book.squares[&square].bins[i];
                out.set(bin.home, Vector2::new(bin.yaw, bin.kind as f32));
            }
        }
        out
    }

    /// The buffer of each draw's `MultiMesh` seen from `eye`, or empty while the last ones serve:
    /// each kind near and far, each kind but the shed lying, near and far, each piece of litter,
    /// and the simple sacks. `O(bins and pieces held)` when the camera moved on or a bin changed.
    #[func]
    pub fn lay(&mut self, eye: Vector3) -> Array<PackedFloat32Array> {
        let draws = self.book.lay(eye).unwrap_or_default();
        draws.iter().map(|draw| PackedFloat32Array::from(draw.as_slice())).collect()
    }

    /// From a kind's middle to its walls, or to those of one that lies.
    #[func]
    pub fn halves(kind: i64, lies: bool) -> Vector2 {
        halves(kind.max(0) as usize, lies)
    }

    /// The pose of a bin that lies at `fall`.
    #[func]
    pub fn lying(fall: Vector4, big: bool) -> Transform3D {
        lying(fall, big)
    }

    /// Which piece of litter is the first sack beside the bin at `place` of the building of `key`.
    #[func]
    pub fn first_sack(key: i64, place: i64, big: bool) -> i64 {
        if big { sack_kind(key, place, 0) as i64 } else { WHITE_BAG as i64 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bin(x: f32, z: f32, kind: usize, sacks: usize) -> Bin {
        let home = Vector3::new(x, 0.0, z);
        Bin { home, yaw: 0.0, kind, sacks, key: 1, place: 0, fall: None, litter: Vec::new() }
    }

    fn count(draws: &[Vec<f32>], draw: std::ops::Range<usize>) -> usize {
        draws[draw].iter().map(|of| of.len() / 12).sum()
    }

    const SACKS: std::ops::Range<usize> = PIECES..PIECES + SACK_KINDS;
    const FAR_SACKS: std::ops::Range<usize> = PIECES + PIECE_KINDS..DRAWS;

    // Sacks lie before an overfull bin and go with it; those of bins in a shed lie outside it,
    // three at most.
    #[test]
    fn sacks_and_litter_lie_by_their_bin_and_go_with_it() {
        let mut book = Book::default();
        let bins = vec![
            bin(5.0, 5.0, 0, 2),
            bin(6.0, 5.0, 1, 0),
            bin(30.0, 30.0, SHED, 0),
            bin(31.2, 31.4, BIG_GREEN, 2),
            bin(31.2, 29.9, BIG_GREEN, 3),
        ];
        book.put((0, 0), bins.clone(), 0, true, 0);
        let draws = book.lay(Vector3::ZERO).unwrap();
        assert_eq!((count(&draws, SACKS), count(&draws, FAR_SACKS)), (2, 3));
        assert_eq!(count(&draws, 0..DOWN), 5);
        assert!(book.lay(Vector3::new(4.0, 0.0, 0.0)).is_none(), "the draws serve a small step");

        let home = bins[0].home;
        book.taken.insert(name_of(home));
        book.laid_at = None;
        let draws = book.lay(Vector3::ZERO).unwrap();
        assert_eq!((count(&draws, SACKS), count(&draws, 0..DOWN)), (0, 4), "held elsewhere");
        book.taken.clear();

        let mut fallen = bins;
        fallen[0].fall = Some(Vector4::new(5.0, 0.0, 7.0, 0.0));
        fallen[0].litter = vec![[5.0, 0.0, 9.0, 0.0, 4.0], [6.0, 0.0, 9.0, 0.0, 5.0]];
        book.put((0, 0), fallen, 0, true, 0);
        let draws = book.lay(Vector3::ZERO).unwrap();
        assert_eq!(count(&draws, DOWN..PIECES), 1);
        assert_eq!([4, 5].map(|kind| draws[PIECES + kind].len()), [12, 12], "torn sack and paper");
        let beyond = book.lay(Vector3::new(0.0, 0.0, 500.0)).unwrap();
        assert!(beyond.iter().all(Vec::is_empty));

        book.change(home, |bin| (bin.sacks, bin.fall, bin.litter) = (0, None, Vec::new()));
        let draws = book.lay(Vector3::ZERO).unwrap();
        assert_eq!((count(&draws, DOWN..PIECES), count(&draws, SACKS)), (0, 0));
        assert_eq!(draws[PIECES + 5].len(), 0, "the spill is cleaned up");
    }

    // It lies with its top along its yaw, on the ground.
    #[test]
    fn a_fallen_bin_lies_along_its_yaw() {
        let pose = lying(Vector4::new(2.0, 1.0, 3.0, std::f32::consts::FRAC_PI_2), false);
        assert!((pose.basis.col_b() - Vector3::RIGHT).length() < 1e-6);
        assert!((pose.origin - Vector3::new(2.0 - 0.54, 1.38, 3.0)).length() < 1e-6);
    }

    #[test]
    fn a_bin_is_solid_where_it_stands_or_lies_until_its_square_goes() {
        let mut book = Book::default();
        book.put((0, 0), vec![bin(2.0, 2.0, 0, 0)], 0, true, 0);
        let home = Vector3::new(2.0, 0.0, 2.0);
        assert!(book.solid.contains_key(&(0, 0)) && !book.solid.contains_key(&(4, 4)));
        book.change(home, |bin| bin.fall = Some(Vector4::new(18.0, 0.0, 18.0, 0.0)));
        assert!(!book.solid.contains_key(&(0, 0)) && book.solid.contains_key(&(4, 4)));
        book.put((0, 0), Vec::new(), 0, true, 0);
        assert!(book.solid.is_empty() && book.index.is_empty());

        // The building is replaced by one whose middle lies in the next square.
        book.put((0, 0), vec![bin(2.0, 2.0, 0, 0)], 0, true, 0);
        book.put((1, 0), vec![bin(2.0, 2.0, BIG_GREEN, 0)], 0, true, 0);
        book.put((0, 0), Vec::new(), 0, true, 0);
        assert_eq!(book.bin(home).unwrap().kind, BIG_GREEN);
        assert_eq!(book.solid[&(0, 0)].len(), 1);
        book.put((1, 0), Vec::new(), 0, true, 0);
        assert!(book.solid.is_empty() && book.index.is_empty());
    }

    // Nearest first until all are here, then one at a time where sacks are drawn; a change asks
    // only for the squares it touched, and a push for the bin's own at once.
    #[test]
    fn squares_are_asked_for_nearest_first_and_again_when_they_change() {
        let (mut book, eye) = (Book::default(), Vector2::new(32.0, 32.0));
        let mut asked = Vec::new();
        while let Some(square) = book.next(eye, 0) {
            assert!(asked.len() < 81 && !asked.contains(&square), "{square:?} twice");
            asked.push(square);
            book.put(square, Vec::new(), 7, true, 0);
        }
        assert_eq!(asked[0], (0, 0));
        let far = |of: &Square| f64::from(of.0).hypot(of.1.into());
        assert!(asked.is_sorted_by(|a, b| far(a) <= far(b)));
        assert!(asked.iter().all(|of| far(of) < 4.75) && asked.len() > 60, "{}", asked.len());

        assert_eq!(book.next(eye, AGAIN_MS), None, "none is old enough");
        let again = book.next(eye, AGAIN_MS + 500).unwrap();
        assert!(far(&again) < 2.1);
        assert_eq!(book.next(eye, AGAIN_MS + 600), None, "one at a time");

        let mut stamps = vec![7; 81];
        stamps[4 * 9 + 6] = 8;
        book.compare((-4, -4), 9, &stamps);
        assert_eq!(book.next(eye, 0), Some((2, 0)));
        book.put((2, 0), vec![bin(130.0, 1.0, 0, 0)], 8, true, 0);
        assert_eq!(book.next(eye, 0), None);
        book.pushed = Some((2, 0));
        assert_eq!(book.next(eye, 0), Some((2, 0)));
        book.put((2, 0), Vec::new(), 8, false, 0);
        let soon = book.next(eye, AGAIN_APART_MS);
        assert_eq!(soon, Some((2, 0)), "until every building there is planned");
    }
}

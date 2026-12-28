// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a building's garbage bins stand (`docs/vehicles.md` "Garbage collection"): which it has,
//! and the first free place on its own land for them. Derived from the building alone and never saved;
//! how full they are is in `bin_fill.rs`.
//!
//! Bins stand in one row, their fronts one way. A house's row stands beside its drive or path,
//! near the street; everybody else's has its back to a wall. Blocks of flats get a shed where one
//! fits. Where nothing fits there are no bins.
//!
//! Bound: `O(P log P + P (n + k))` for the `P` places of a lot's grid (at most [`MOST_PLACES`]
//! a turn), `n` vertices of its land, paving and walls and `k` things to keep off.

use godot::prelude::Vector2;

use crate::simulation::parcels::hash::mix;

/// What stands there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BinKind {
    /// 240 litres, mixed waste.
    SmallGreen = 0,
    /// 240 litres, food waste.
    SmallBrown = 1,
    /// 660 litres, mixed waste.
    BigGreen = 2,
    /// The locked shed the bins of a block of flats stand in.
    Shed = 3,
}

impl BinKind {
    /// Whether a push this strong knocks the bin over.
    pub fn tips(self, push: Vector2) -> bool {
        let threshold = if self.is_big() { 8.0 } else { 4.0 };
        self != Self::Shed && push.is_finite() && push.length_squared() >= threshold * threshold
    }

    /// Whether it is one of the big bins, which hold as much as four small ones.
    pub fn is_big(self) -> bool {
        self == BinKind::BigGreen
    }

    /// What it holds.
    pub fn litres(self) -> f32 {
        match self {
            BinKind::SmallGreen | BinKind::SmallBrown => 240.0,
            BinKind::BigGreen => 660.0,
            BinKind::Shed => 0.0,
        }
    }

    // Width and depth on the ground, metres.
    fn size(self) -> Vector2 {
        match self {
            BinKind::SmallGreen | BinKind::SmallBrown => Vector2::new(0.60, 0.78),
            BinKind::BigGreen => Vector2::new(1.38, 0.85),
            BinKind::Shed => Vector2::new(4.6, 6.1),
        }
    }
}

/// A bin or a shed: the middle of it on the ground, and its front's direction as a turn about
/// the vertical, 0 along +Z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bin {
    /// What it is.
    pub kind: BinKind,
    /// Its middle, world metres.
    pub at: Vector2,
    /// The turn of its front, radians.
    pub yaw: f32,
}

/// Who throws the garbage away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Household {
    /// A home for one or two families.
    House,
    /// Row houses and small blocks.
    Row,
    /// Blocks of flats.
    Flats,
    /// Shops, offices and industry.
    Business,
}

/// The land bins may stand on, world metres.
pub struct Yard<'a> {
    /// The building's own land.
    pub land: &'a [Vector2],
    /// Its paved surfaces.
    pub paving: Vec<&'a [Vector2]>,
    /// Its walls.
    pub walls: Vec<&'a [Vector2]>,
    /// Lines nothing may stand near, with how near: ways to doors, drives, parked cars, plants.
    pub keep_off: Vec<(Vector2, Vector2, f32)>,
    /// Where its way meets the street, and the unit direction to the street.
    pub kerb: Vector2,
    /// Unit direction from the land to the street.
    pub out: Vector2,
}

/// The most places tried for each turn.
pub const MOST_PLACES: usize = 2_400;
const STEP_M: f32 = 0.5;
// How far back from the street a house's bins may stand, and anybody else's.
const HOUSE_DEEP_M: f32 = 16.0;
const DEEP_M: f32 = 70.0;
// Between two bins, and from the land's edge, where the hedge or fence is.
const GAP_M: f32 = 0.12;
const EDGE_M: f32 = 0.95;
// From paving and walls; and how far from paving a house's bins may be, or from a wall.
const BESIDE_M: f32 = 0.12;
const NEAR_PAVING_M: f32 = 0.9;
const NEAR_WALL_M: f32 = 0.7;
// Free ground before a shed's door.
const DOOR_ROOM_M: f32 = 1.6;
// The grass is kept short this far round a shed, and this far before its door.
const MOWN_ROUND_M: f32 = 1.5;
const MOWN_BEFORE_M: f32 = 6.0;

/// The bins the building of `key` has, before a place is looked for.
pub fn bins_of(who: Household, key: u64) -> Vec<BinKind> {
    use BinKind::{BigGreen, SmallBrown, SmallGreen};
    let draw = mix(key ^ 0x4249_4E53);
    let (one, two) = (draw & 1 == 1, draw & 2 == 2);
    match who {
        Household::House if one => vec![SmallGreen, SmallBrown],
        Household::House => vec![SmallGreen],
        Household::Row if one => vec![BigGreen, BigGreen, SmallBrown],
        Household::Row => vec![BigGreen, SmallBrown],
        Household::Flats => {
            let mut bins = vec![BigGreen; 2 + usize::from(one)];
            bins.extend(vec![SmallBrown; 1 + usize::from(two)]);
            bins
        }
        Household::Business => vec![BigGreen; 1 + usize::from(one)],
    }
}

/// The bins that stand on `yard`, the shed first where there is one; `level` tells whether the
/// ground under four corners is flat enough and dry. Empty where nothing fits.
pub fn place_bins(
    yard: &Yard<'_>,
    who: Household,
    key: u64,
    mut level: impl FnMut(&[Vector2; 4]) -> bool,
) -> Vec<Bin> {
    let mut bins = bins_of(who, key);
    if who == Household::Flats {
        let shed = BinKind::Shed.size() + Vector2::new(0.0, DOOR_ROOM_M);
        if let Some((at, front)) = find_place(yard, who, shed, &mut level) {
            let at = at - front * (DOOR_ROOM_M * 0.5);
            return in_shed(at, front, &bins);
        }
    }
    // The last goes first when there is no room for all of them.
    while !bins.is_empty() {
        let width = bins.iter().map(|bin| bin.size().x + GAP_M).sum::<f32>() - GAP_M;
        let depth = bins.iter().map(|bin| bin.size().y).fold(0.0, f32::max);
        if let Some((at, front)) = find_place(yard, who, Vector2::new(width, depth), &mut level) {
            return in_row(at, front, width, &bins, key);
        }
        bins.pop();
    }
    Vec::new()
}

// Side by side about `at`, each a little askew.
fn in_row(at: Vector2, front: Vector2, width: f32, bins: &[BinKind], key: u64) -> Vec<Bin> {
    let along = right_of(front);
    let mut from = -width * 0.5;
    (bins.iter().enumerate())
        .map(|(i, &kind)| {
            let size = kind.size().x;
            let place = at + along * (from + size * 0.5);
            from += size + GAP_M;
            let askew = (mix(key ^ (i as u64 + 1)) % 1000) as f32 / 1000.0 - 0.5;
            Bin {
                kind,
                at: place,
                yaw: yaw_of(front) + askew * 0.12,
            }
        })
        .collect()
}

// The shed about `at` and the bins in it, where its model has room for them: the big ones along
// the right wall, the small along the left, seen from inside towards the door.
fn in_shed(at: Vector2, front: Vector2, bins: &[BinKind]) -> Vec<Bin> {
    let (side, yaw) = (right_of(front), yaw_of(front));
    let mut out = vec![Bin {
        kind: BinKind::Shed,
        at,
        yaw,
    }];
    let (mut big, mut small) = (0, 0);
    for &kind in bins {
        let (x, z, turn) = if kind == BinKind::BigGreen {
            big += 1;
            (1.27, [1.45, -0.10, -1.65][(big - 1) % 3], -1.0)
        } else {
            small += 1;
            (-1.28, [0.9, 0.0, -0.9][(small - 1) % 3], 1.0)
        };
        out.push(Bin {
            kind,
            at: at + side * x + front * z,
            yaw: yaw + turn * std::f32::consts::FRAC_PI_2,
        });
    }
    out
}

/// The model's +X where its front (+Z) looks along `front`.
/// The corners of the ground kept mown about a shed at `at`, most of it before the door.
pub fn shed_mown(at: Vector2, yaw: f32) -> [Vector2; 4] {
    let front = Vector2::new(yaw.sin(), yaw.cos());
    let half = BinKind::Shed.size() * 0.5;
    let side = right_of(front) * (half.x + MOWN_ROUND_M);
    let (back, ahead) = (-front * (half.y + MOWN_ROUND_M), front * (half.y + MOWN_BEFORE_M));
    [back - side, back + side, ahead + side, ahead - side].map(|corner| at + corner)
}

fn right_of(front: Vector2) -> Vector2 {
    Vector2::new(front.y, -front.x)
}

fn yaw_of(front: Vector2) -> f32 {
    front.x.atan2(front.y)
}

// The best free place for something `size` wide and deep: its middle and front.
fn find_place(
    yard: &Yard<'_>,
    who: Household,
    size: Vector2,
    level: &mut impl FnMut(&[Vector2; 4]) -> bool,
) -> Option<(Vector2, Vector2)> {
    let along = right_of(yard.out);
    let by_path = who == Household::House;
    // The grid: how far back from the kerb and how far aside.
    let (mut low, mut high) = (Vector2::splat(f32::MAX), Vector2::splat(f32::MIN));
    for &p in yard.land {
        let at = Vector2::new((p - yard.kerb).dot(along), (yard.kerb - p).dot(yard.out));
        (low, high) = (low.coord_min(at), high.coord_max(at));
    }
    low.y = low.y.max(0.0);
    high.y = high.y.min(if by_path { HOUSE_DEEP_M } else { DEEP_M });
    if !(low.x < high.x && low.y < high.y) {
        return None;
    }
    let spread = (high.x - low.x) * (high.y - low.y) / (STEP_M * STEP_M);
    let step = STEP_M * (spread / MOST_PLACES as f32).max(1.0).sqrt();
    let turns: &[Vector2] = if by_path {
        &[yard.out]
    } else {
        &[yard.out, along, -along, -yard.out]
    };
    let mut places = Vec::new();
    for (turn, &front) in turns.iter().enumerate() {
        for row in 0..=((high.y - low.y) / step) as i32 {
            for column in 0..=((high.x - low.x) / step) as i32 {
                let (aside, back) = (low.x + column as f32 * step, low.y + row as f32 * step);
                let at = yard.kerb + along * aside - yard.out * back;
                let cost = if by_path {
                    let off = distance_to(&yard.paving, at) - size.x * 0.5;
                    if off > NEAR_PAVING_M {
                        continue;
                    }
                    back + 2.0 * off.max(0.0)
                } else {
                    let rear = at - front * (size.y * 0.5);
                    let off = distance_to(&yard.walls, rear);
                    if off > NEAR_WALL_M + step {
                        continue;
                    }
                    0.4 * back + 0.15 * aside.abs() + 3.0 * off + turn as f32
                };
                places.push((cost, at, front));
            }
        }
    }
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    (places.into_iter())
        .find(|&(_, at, front)| {
            let quad = corners(at, front, size);
            is_free(yard, &quad, by_path) && level(&quad)
        })
        .map(|(_, at, front)| (at, front))
}

/// The corners, in order round it, of a box of `size` (width, depth) at `at` whose front faces
/// `front`.
pub fn corners(at: Vector2, front: Vector2, size: Vector2) -> [Vector2; 4] {
    let (x, z) = (right_of(front) * (size.x * 0.5), front * (size.y * 0.5));
    [at - x - z, at + x - z, at + x + z, at - x + z]
}

fn is_free(yard: &Yard<'_>, quad: &[Vector2; 4], off_paving: bool) -> bool {
    quad.iter().all(|&p| contains(yard.land, p))
        && edges(yard.land).all(|(a, b)| edges(quad).all(|(c, d)| gap(a, b, c, d) >= EDGE_M))
        && yard.walls.iter().all(|wall| is_apart(quad, wall))
        && (!off_paving || yard.paving.iter().all(|paving| is_apart(quad, paving)))
        && (yard.keep_off.iter())
            .all(|&(a, b, r)| clear_segment(quad, a, b, r))
}

/// Whether the segment from `a` to `b` keeps `r` metres from the outline `quad` all the way.
pub fn clear_segment(quad: &[Vector2; 4], a: Vector2, b: Vector2, r: f32) -> bool {
    !contains(quad, a) && edges(quad).all(|(c, d)| gap(a, b, c, d) >= r)
}

/// Whether two outlines share no ground and keep `BESIDE_M` between them.
pub fn is_apart(quad: &[Vector2; 4], other: &[Vector2]) -> bool {
    other.len() < 3
        || (!contains(other, quad[0])
            && !contains(quad, other[0])
            && edges(quad).all(|(a, b)| edges(other).all(|(c, d)| gap(a, b, c, d) >= BESIDE_M)))
}

// From `at` to the nearest of the outlines, 0 inside one.
fn distance_to(outlines: &[&[Vector2]], at: Vector2) -> f32 {
    (outlines.iter())
        .map(|outline| {
            if contains(outline, at) {
                return 0.0;
            }
            edges(outline).fold(f32::MAX, |least, (a, b)| least.min(to_segment(at, a, b)))
        })
        .fold(f32::MAX, f32::min)
}

fn edges(outline: &[Vector2]) -> impl Iterator<Item = (Vector2, Vector2)> + '_ {
    (0..outline.len()).map(|i| (outline[i], outline[(i + 1) % outline.len()]))
}

fn contains(outline: &[Vector2], p: Vector2) -> bool {
    edges(outline).fold(false, |inside, (a, b)| {
        let crosses = (a.y > p.y) != (b.y > p.y)
            && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x;
        inside != crosses
    })
}

fn to_segment(p: Vector2, a: Vector2, b: Vector2) -> f32 {
    let way = b - a;
    let length = way.length_squared();
    let share = if length > 0.0 {
        ((p - a).dot(way) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance_to(a + way * share)
}

// The least distance between two segments, 0 where they cross.
fn gap(a: Vector2, b: Vector2, c: Vector2, d: Vector2) -> f32 {
    let side = |p: Vector2, q: Vector2, r: Vector2| (q - p).cross(r - p);
    if side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0 {
        return 0.0;
    }
    to_segment(a, c, d)
        .min(to_segment(b, c, d))
        .min(to_segment(c, a, b))
        .min(to_segment(d, a, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(x0: f32, z0: f32, x1: f32, z1: f32) -> [Vector2; 4] {
        [(x0, z0), (x1, z0), (x1, z1), (x0, z1)].map(|(x, z)| Vector2::new(x, z))
    }

    // A lot with its street at +Z, a drive on the right and the house in the middle.
    fn place(who: Household, land: &[Vector2; 4], off: Vec<(Vector2, Vector2, f32)>) -> Vec<Bin> {
        let (drive, house) = (quad(4.0, -2.0, 7.0, 10.0), quad(-5.0, -6.0, 3.0, 2.0));
        let yard = Yard {
            land,
            paving: vec![&drive],
            walls: vec![&house],
            keep_off: off,
            kerb: Vector2::new(5.5, 10.0),
            out: Vector2::new(0.0, 1.0),
        };
        let bins = place_bins(&yard, who, 7, |_| true);
        for bin in &bins {
            assert!(contains(land, bin.at), "{bin:?}");
            assert!(!contains(&house, bin.at), "{bin:?}");
            assert!(who != Household::House || !contains(&drive, bin.at), "{bin:?}");
        }
        bins
    }

    #[test]
    fn a_house_has_its_bins_beside_the_drive_near_the_street() {
        let land = quad(-10.0, -10.0, 10.0, 10.0);
        let bins = place(Household::House, &land, Vec::new());
        assert_eq!(bins[0].kind, BinKind::SmallGreen);
        for bin in &bins {
            assert!(bin.at.y > 7.0 && bin.yaw.abs() < 0.1, "{bin:?}");
            assert!((2.0..8.7).contains(&bin.at.x), "{bin:?}");
        }
        assert_eq!(bins, place(Household::House, &land, Vec::new()));
    }

    #[test]
    fn bins_keep_off_what_is_there_already() {
        let land = quad(-10.0, -10.0, 10.0, 10.0);
        let first = place(Household::House, &land, Vec::new())[0].at;
        let moved = place(Household::House, &land, vec![(first, first, 1.0)]);
        assert!(moved.iter().all(|bin| bin.at.distance_to(first) > 1.0), "{moved:?}");
        // Nowhere to stand: none, never one on the drive.
        let all = vec![(Vector2::new(-20.0, 0.0), Vector2::new(20.0, 0.0), 30.0)];
        assert!(place(Household::House, &land, all).is_empty());
    }

    #[test]
    fn flats_get_a_shed_only_where_it_fits() {
        let wide = place(Household::Flats, &quad(-30.0, -30.0, 30.0, 10.0), Vec::new());
        assert_eq!(wide[0].kind, BinKind::Shed);
        // Mown before its door for longer than behind it.
        let mown = shed_mown(wide[0].at, wide[0].yaw);
        let middle = mown.iter().fold(Vector2::ZERO, |sum, &corner| sum + corner) * 0.25;
        let front = Vector2::new(wide[0].yaw.sin(), wide[0].yaw.cos());
        assert!((middle - wide[0].at - front * 2.25).length() < 0.01, "{mown:?}");
        assert!(wide.len() >= 4);
        for bin in &wide[1..] {
            assert!(bin.at.distance_to(wide[0].at) < 2.6, "{bin:?}");
        }
        let tight = place(Household::Flats, &quad(-8.0, -8.0, 9.0, 10.0), Vec::new());
        assert!(!tight.is_empty() && tight.iter().all(|bin| bin.kind != BinKind::Shed));
    }

    #[test]
    fn a_business_has_its_bins_against_a_wall() {
        let bins = place(Household::Business, &quad(-20.0, -20.0, 20.0, 10.0), Vec::new());
        let house = quad(-5.0, -6.0, 3.0, 2.0);
        assert!(!bins.is_empty());
        assert!(bins.iter().all(|bin| distance_to(&[&house], bin.at) < 1.8), "{bins:?}");
    }
}

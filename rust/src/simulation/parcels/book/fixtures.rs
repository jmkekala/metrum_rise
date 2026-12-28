// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `book::tests` that other test modules use too.

use crate::simulation::parcels::slab_check;
use crate::simulation::parcels::blocks::RoadBlock;
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::book::built::BuiltRecord;
use crate::simulation::parcels::book::free::FreeBlock;
use crate::simulation::parcels::check::check_parcels;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::types::{Block, Point};

// Metres to world millimetres, as the game's bridge rounds a point.
pub(crate) fn mm((x, z): (f32, f32)) -> Point {
    [(x * 1000.0) as i64, (z * 1000.0) as i64]
}

// Both checks of the kernel on every cached cut: each part's parcels against the part with its
// cut's profile, the whole cut's against the block when it was given more than one part or a
// box split's. Returns the free parcels, the parts, the cuts given more than one part and the
// cuts with parcels outside the whole block. Meant for blocks of one cut; F1's guarantees for two
// cuts and built parcels are round F1b's.
pub(crate) fn check_cuts(book: &ParcelBook) -> [usize; 4] {
    let mut counts = [0; 4];
    for (key, entry) in book.contents().free.blocks() {
        let cut = &entry.cut;
        let free = cut.free as usize;
        counts[0] += free;
        counts[1] += cut.parts.len();
        for (r, part) in cut.parts.iter().enumerate() {
            let end = cut
                .parts
                .get(r + 1)
                .map_or(free, |next| next.first as usize);
            let parcels = &cut.parcels[part.first as usize..end];
            let v = check_parcels(&part.block, &part.cut.profile(), parcels);
            assert_eq!(v, Default::default(), "block {key:#x} part {r}");
            let polygons = parcels.iter().map(|p| &p.polygon[..]);
            let s = slab_check::check_block(part.block.outline(), polygons);
            assert!(s.is_clean(), "block {key:#x} part {r}: {s:?}");
        }
        if cut.parts.len() > 1 || cut.parts.first().is_some_and(|r| r.tree.is_some()) {
            let whole = Block::new(&book.block(*key).unwrap().input).unwrap();
            counts[2] += usize::from(cut.parts.len() > 1);
            let profile = cut.parts[0].cut.profile();
            let v = check_parcels(&whole, &profile, &cut.parcels);
            counts[3] += usize::from(v != Default::default());
        }
    }
    counts
}

// The median and worst of `v`.
pub(crate) fn median(v: &mut [f64]) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    (v[v.len() / 2], v[v.len() - 1])
}

// A point of `block` that its outline holds, in world millimetres: the middle of the first
// texel row's span the row scan finds, or `None` for a block that holds no texel centre.
pub(crate) fn inside_point(block: &RoadBlock) -> Option<Point> {
    let outline = &block.input.outline;
    let (lo, hi) = outline.iter().fold((i64::MAX, i64::MIN), |(lo, hi), p| {
        (lo.min(p[1]), hi.max(p[1]))
    });
    let y = (lo + hi) / 2;
    // the crossings of the row at the middle height, sorted: the land lies between pairs
    let n = outline.len();
    let mut xs: Vec<i128> = Vec::new();
    for i in 0..n {
        let (a, b) = (outline[i], outline[(i + 1) % n]);
        if (a[1] <= y) != (b[1] <= y) {
            let t = i128::from(y - a[1]) * i128::from(b[0] - a[0]) / i128::from(b[1] - a[1]);
            xs.push(i128::from(a[0]) + t);
        }
    }
    xs.sort_unstable();
    let x = ((xs.first()? + xs.get(1)?) / 2) as i64;
    let local = [x, y];
    crate::simulation::parcels::paint::holds(outline, local)
        .then_some([x + block.origin[0], y + block.origin[1]])
}

// The first free parcel of an entry with a land use, as `build_on` takes it.
pub(crate) fn first_zoned(_: u64, e: &FreeBlock) -> Option<(Vec<Point>, LandUse)> {
    let i = (0..e.cut.free as usize).find(|&i| e.cut.land_use[i].is_some())?;
    Some((e.cut.parcels[i].polygon.clone(), e.cut.land_use[i]?))
}

// The centres of the grid city's nine blocks.
pub(crate) const BLOCKS: [(f32, f32); 9] = [
    (-100.0, -100.0),
    (0.0, -100.0),
    (100.0, -100.0),
    (-100.0, 0.0),
    (0.0, 0.0),
    (100.0, 0.0),
    (-100.0, 100.0),
    (0.0, 100.0),
    (100.0, 100.0),
];

// A stretch along side `side` (0 south, 1 east, 2 north, 3 west) of the grid block centred at
// `c`: 40 m from the centre (inside the block, 5 m from that side's curb), from `a` to `b` times
// 35 m along it from the middle.
pub(crate) fn stretch(c: (f32, f32), side: usize, a: f32, b: f32) -> ((f32, f32), (f32, f32)) {
    let at = |t: f32| match side % 4 {
        0 => (c.0 + 35.0 * t, c.1 - 40.0),
        1 => (c.0 + 40.0, c.1 + 35.0 * t),
        2 => (c.0 + 35.0 * t, c.1 + 40.0),
        _ => (c.0 - 40.0, c.1 + 35.0 * t),
    };
    (at(a), at(b))
}

// What the mixed list keeps between steps: built parcels standing, and released ones with
// their records and the blocks they were released from.
#[derive(Default)]
pub(crate) struct Mixed {
    pub(crate) built: Vec<u64>,
    pub(crate) released: Vec<(u64, BuiltRecord)>,
}

// The number of steps of the mixed list (bar F2-2: at least a hundred).
pub(crate) const STEPS: usize = 120;

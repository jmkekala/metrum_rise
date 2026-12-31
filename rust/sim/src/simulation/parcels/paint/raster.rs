// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoned-land raster (`docs/parcels.md` sections 20.8 and 20.15): one land use or none per
//! 2 m texel, fixed to the world, held in sparse 512 m chunks. The parcel book derives it from its
//! parcels; it is never saved.
//!
//! Texel `(i, j)` covers the half-open square from `origin + 2000 (i, j)` to
//! `origin + 2000 (i + 1, j + 1)` in world millimetres, where `origin` is the world's smallest
//! corner ([`WorldFrame`]). Its centre is `origin + 2000 (i, j) + (1000, 1000)`, a whole
//! millimetre. A chunk is 256 by 256 texels and lies exactly on a world cell. A chunk holds a
//! texel's code in four bits (32,768 bytes: 0 none, 1 to 7 the land use of that id; 8 and 9
//! retired, `PARCEL-82`) and the count of its texels that are not "none"; a chunk whose count falls to zero is given up, so the
//! raster's bytes follow the zoned land.

use super::super::blocks::{WORLD_CELL_MM, WorldFrame};
use super::super::hash::Fnv1a;
use super::super::land_use::LandUse;
use super::super::types::Point;
use std::collections::BTreeMap;

/// Side of a texel in millimetres.
pub const TEXEL_MM: i64 = 2_000;
/// Texels along one side of a chunk: a world cell of 512 m in 2 m texels.
pub const CHUNK_TEXELS: i32 = (WORLD_CELL_MM / TEXEL_MM) as i32;
/// Texels in one chunk.
const CHUNK_AREA: usize = (CHUNK_TEXELS as usize) * (CHUNK_TEXELS as usize);
/// Bytes of texel codes in one chunk: four bits a texel.
pub const CHUNK_BYTES: usize = CHUNK_AREA / 2;
/// The codes a texel can hold: 0 none, 1 to 7 the land use of that id, 8 and 9 retired
/// (`PARCEL-82`: never written). The drawing's palette has
/// an entry per code (`render/paint_mask.rs`).
pub const RASTER_CODES: usize = 10;

// A texel's code: 0 for none, else the land use's id.
fn code_of(value: Option<LandUse>) -> u8 {
    value.map_or(0, LandUse::id)
}

/// A texel `[i, j]`, counted in texels from the world's smallest corner.
pub type Texel = [i32; 2];
/// A chunk `(i, j)`: the world cell it lies on.
pub type ChunkKey = (i32, i32);

/// The chunk that holds texel `t`.
pub fn chunk_of(t: Texel) -> ChunkKey {
    (t[0].div_euclid(CHUNK_TEXELS), t[1].div_euclid(CHUNK_TEXELS))
}

// The texel's place in its chunk: row-major, rows by `j`.
fn index_in_chunk(t: Texel) -> usize {
    let (x, y) = (t[0].rem_euclid(CHUNK_TEXELS), t[1].rem_euclid(CHUNK_TEXELS));
    y as usize * CHUNK_TEXELS as usize + x as usize
}

// One chunk: the values in four bits each (an even index in the low half of its byte), and
// how many are not "none".
#[derive(Clone, PartialEq, Eq)]
struct Chunk {
    nibbles: Box<[u8; CHUNK_BYTES]>,
    painted: u32,
}

impl Chunk {
    fn get(&self, index: usize) -> u8 {
        (self.nibbles[index >> 1] >> ((index & 1) * 4)) & 0xF
    }

    fn set(&mut self, index: usize, code: u8) {
        let shift = (index & 1) * 4;
        let byte = &mut self.nibbles[index >> 1];
        *byte = (*byte & !(0xF << shift)) | (code << shift);
    }
}

/// The world's zoned land: a land use or none per 2 m texel in sparse 512 m chunks.
///
/// Two rasters with the same values hold the same chunks and have the same
/// [`hash`](PaintRaster::hash), whatever order the texels were written in. Texels outside the
/// world read as "none" and are never written.
#[derive(Clone, PartialEq, Eq)]
pub struct PaintRaster {
    world: WorldFrame,
    // texels across the world on each axis
    size: [i32; 2],
    chunks: BTreeMap<ChunkKey, Chunk>,
}

impl std::fmt::Debug for PaintRaster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaintRaster")
            .field("world", &self.world)
            .field("chunks", &self.chunks.len())
            .field("hash", &self.hash())
            .finish()
    }
}

impl PaintRaster {
    /// An empty raster over `world`. The world's sides are whole multiples of 128 m in the
    /// game, so whole texels; a part texel at the far side is no texel.
    pub fn new(world: WorldFrame) -> PaintRaster {
        let size = [
            ((world.far[0] - world.origin[0]) / TEXEL_MM) as i32,
            ((world.far[1] - world.origin[1]) / TEXEL_MM) as i32,
        ];
        PaintRaster {
            world,
            size,
            chunks: BTreeMap::new(),
        }
    }

    /// The world the raster lies on.
    pub fn world(&self) -> &WorldFrame {
        &self.world
    }

    /// Texels across the world, `[x, y]`.
    pub fn size(&self) -> [i32; 2] {
        self.size
    }

    /// Whether texel `t` lies in the world.
    pub fn contains(&self, t: Texel) -> bool {
        t[0] >= 0 && t[1] >= 0 && t[0] < self.size[0] && t[1] < self.size[1]
    }

    /// The texel whose half-open square holds the world point `p` (millimetres), or `None`
    /// outside the world.
    pub fn texel_at(&self, p: Point) -> Option<Texel> {
        let t = [
            (p[0] - self.world.origin[0]).div_euclid(TEXEL_MM),
            (p[1] - self.world.origin[1]).div_euclid(TEXEL_MM),
        ];
        let t = [i32::try_from(t[0]).ok()?, i32::try_from(t[1]).ok()?];
        self.contains(t).then_some(t)
    }

    /// The texel that holds the exact point `(num.x / den, num.y / den) + offset`, where
    /// `offset` is a world lattice point and `den` is positive: the centre of a building
    /// rectangle ([`FoundRect::centre`](super::super::rect::FoundRect::centre)) in a block
    /// whose origin is `offset`. Exact: the floor of a fraction in integers.
    pub fn texel_at_fraction(&self, num: [i128; 2], den: i128, offset: Point) -> Option<Texel> {
        let axis = |c: usize| -> Option<i32> {
            let shift = i128::from(offset[c] - self.world.origin[c]);
            let top = num[c] + shift * den;
            i32::try_from(top.div_euclid(i128::from(TEXEL_MM) * den)).ok()
        };
        let t = [axis(0)?, axis(1)?];
        self.contains(t).then_some(t)
    }

    /// The world point at the centre of texel `t`.
    pub fn centre(&self, t: Texel) -> Point {
        [
            self.world.origin[0] + i64::from(t[0]) * TEXEL_MM + TEXEL_MM / 2,
            self.world.origin[1] + i64::from(t[1]) * TEXEL_MM + TEXEL_MM / 2,
        ]
    }

    /// The land use of texel `t`; none outside the world. `O(log C)` for `C` held chunks.
    pub fn get(&self, t: Texel) -> Option<LandUse> {
        if !self.contains(t) {
            return None;
        }
        self.chunks
            .get(&chunk_of(t))
            .and_then(|c| LandUse::from_id(c.get(index_in_chunk(t))))
    }

    /// Writes `value` at texel `t` and returns the value it replaces, or `None` (nothing
    /// written) outside the world. A chunk is made at its first zoned texel and given up when
    /// its last one becomes "none". `O(log C)`; a new chunk allocates its 32,768 bytes.
    pub fn set(&mut self, t: Texel, value: Option<LandUse>) -> Option<Option<LandUse>> {
        if !self.contains(t) {
            return None;
        }
        let key = chunk_of(t);
        let index = index_in_chunk(t);
        let code = code_of(value);
        let Some(chunk) = self.chunks.get_mut(&key) else {
            if code != 0 {
                let mut chunk = Chunk {
                    nibbles: Box::new([0; CHUNK_BYTES]),
                    painted: 1,
                };
                chunk.set(index, code);
                self.chunks.insert(key, chunk);
            }
            return Some(None);
        };
        let old = chunk.get(index);
        if old == code {
            return Some(LandUse::from_id(old));
        }
        chunk.set(index, code);
        match (old == 0, code == 0) {
            (true, false) => chunk.painted += 1,
            (false, true) => chunk.painted -= 1,
            _ => {}
        }
        if chunk.painted == 0 {
            self.chunks.remove(&key);
        }
        Some(LandUse::from_id(old))
    }

    /// Writes `value` at the texels `i0 ..= i1` of row `j` that lie in the world, as [`Self::set`]
    /// does one by one, and calls `changed` with each texel whose value it changed and the value it
    /// replaced, in ascending `i`. One chunk lookup per chunk the run passes: `O(run + chunks log
    /// C)`.
    pub(crate) fn set_row(
        &mut self,
        j: i32,
        i0: i32,
        i1: i32,
        value: Option<LandUse>,
        mut changed: impl FnMut(Texel, Option<LandUse>),
    ) {
        if j < 0 || j >= self.size[1] {
            return;
        }
        let (mut i, last) = (i0.max(0), i1.min(self.size[0] - 1));
        let code = code_of(value);
        while i <= last {
            let key = chunk_of([i, j]);
            // the run of this row inside one chunk
            let end = ((i.div_euclid(CHUNK_TEXELS) + 1) * CHUNK_TEXELS - 1).min(last);
            let first = index_in_chunk([i, j]);
            if code != 0 && !self.chunks.contains_key(&key) {
                let nibbles = Box::new([0; CHUNK_BYTES]);
                self.chunks.insert(key, Chunk { nibbles, painted: 0 });
            }
            if let Some(chunk) = self.chunks.get_mut(&key) {
                for at in i..=end {
                    let index = first + (at - i) as usize;
                    let old = chunk.get(index);
                    if old != code {
                        chunk.set(index, code);
                        chunk.painted += u32::from(old == 0);
                        chunk.painted -= u32::from(code == 0);
                        changed([at, j], LandUse::from_id(old));
                    }
                }
                if chunk.painted == 0 {
                    self.chunks.remove(&key);
                }
            }
            i = end + 1;
        }
    }

    /// Visits the texels `i0 ..= i1` of row `j` that lie in the world, in ascending `i`, with
    /// their land use. One chunk lookup per chunk the run passes: `O(run + chunks log C)`.
    pub fn scan_row(
        &self,
        j: i32,
        i0: i32,
        i1: i32,
        mut visit: impl FnMut(Texel, Option<LandUse>),
    ) {
        if j < 0 || j >= self.size[1] {
            return;
        }
        let (mut i, last) = (i0.max(0), i1.min(self.size[0] - 1));
        while i <= last {
            // the run of this row inside one chunk
            let end = ((i.div_euclid(CHUNK_TEXELS) + 1) * CHUNK_TEXELS - 1).min(last);
            match self.chunks.get(&chunk_of([i, j])) {
                Some(chunk) => {
                    let base = index_in_chunk([i, j]);
                    for (k, x) in (i..=end).enumerate() {
                        let code = chunk.get(base + k);
                        visit([x, j], LandUse::from_id(code));
                    }
                }
                None => {
                    for x in i..=end {
                        visit([x, j], None);
                    }
                }
            }
            i = end + 1;
        }
    }

    /// Visits the texels of the rectangle `lo ..= hi` that lie in the world, row by row in
    /// ascending `j`, each row in ascending `i`. `O(texels + rows x chunks log C)`.
    pub fn scan(&self, lo: Texel, hi: Texel, mut visit: impl FnMut(Texel, Option<LandUse>)) {
        for j in lo[1].max(0)..=hi[1].min(self.size[1] - 1) {
            self.scan_row(j, lo[0], hi[0], &mut visit);
        }
    }

    /// The held chunks in ascending order (by `i`, then `j`): the raster's one order.
    pub fn chunks(&self) -> impl Iterator<Item = ChunkKey> + '_ {
        self.chunks.keys().copied()
    }

    /// The count of zoned texels in chunk `key`; 0 for a chunk not held.
    pub fn painted_in(&self, key: ChunkKey) -> u32 {
        self.chunks.get(&key).map_or(0, |c| c.painted)
    }

    /// The bytes of chunk `key` as the raster keeps them, `None` for a chunk not held: four bits
    /// a texel (its code), the texel of an even place in the low half of its byte, places
    /// row-major from the chunk's smallest corner (rows by `j`). What the recorded products of
    /// the road-edit scenarios and the drag's undo test hash (the raster is no longer saved,
    /// round F2). `O(log C)`.
    pub fn chunk_bytes(&self, key: ChunkKey) -> Option<&[u8; CHUNK_BYTES]> {
        self.chunks.get(&key).map(|c| &*c.nibbles)
    }

    /// A copy of the chunks that hold a texel of the rectangle `lo ..= hi`, on the same world:
    /// every texel of those chunks reads as here, every other texel as "none". What a vegetation
    /// patch's snapshot takes off the core (`docs/parcels.md` section 18.4). One range of the
    /// chunk map a chunk column the rectangle crosses, `O(columns log C)`, and 32 KiB copied a
    /// chunk held; nothing allocated where no chunk is held.
    pub fn window(&self, lo: Texel, hi: Texel) -> PaintRaster {
        let mut window = PaintRaster {
            world: self.world,
            size: self.size,
            chunks: BTreeMap::new(),
        };
        if self.chunks.is_empty() || lo[0] > hi[0] || lo[1] > hi[1] {
            return window;
        }
        let (first, last) = (chunk_of(lo), chunk_of(hi));
        for i in first.0..=last.0 {
            for (&key, chunk) in self.chunks.range((i, first.1)..=(i, last.1)) {
                window.chunks.insert(key, chunk.clone());
            }
        }
        window
    }

    /// Puts the chunks `keys` of `from`, a raster over the same world, in place of this one's: a
    /// chunk `from` does not hold is given up here too. The test builds' check of the zoned land
    /// writes only the chunks a step's blocks touch from nothing. `O(k log C)`, no texel copied.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn replace_chunks(
        &mut self,
        keys: &std::collections::BTreeSet<ChunkKey>,
        mut from: PaintRaster,
    ) {
        debug_assert!(self.world == from.world, "rasters over two worlds");
        for key in keys {
            match from.chunks.remove(key) {
                Some(chunk) => self.chunks.insert(*key, chunk),
                None => self.chunks.remove(key),
            };
        }
    }

    /// A hash of every value: FNV-1a over each held chunk in order, its key's two numbers
    /// (little-endian) and its bytes. Equal values give equal hashes, whatever order they were
    /// written in, since a chunk of "none" is not held. `O(chunks x 32 KiB)`; for tests.
    pub fn hash(&self) -> u64 {
        let mut h = Fnv1a::new();
        for (key, chunk) in &self.chunks {
            h.update(&key.0.to_le_bytes());
            h.update(&key.1.to_le_bytes());
            h.update(&chunk.nibbles[..]);
        }
        h.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::land_use::LandUse;
    use super::*;

    // A world of 1,100 m by 600 m from (-300 m, 100 m): two whole chunks and a part on x, one
    // and a part on y.
    fn world() -> WorldFrame {
        WorldFrame::new((-300.0, 100.0), (1100.0, 600.0))
    }

    const HOUSES: Option<LandUse> = Some(LandUse::ResidentialLow);
    const SHOPS: Option<LandUse> = Some(LandUse::CommercialLow);

    #[test]
    fn texel_centres_never_lie_on_a_world_cell_line() {
        // large land is cut at the cell lines; no texel centre can be counted in two cells' blocks
        assert_eq!((512_000 - TEXEL_MM / 2) % TEXEL_MM, TEXEL_MM / 2);
    }

    #[test]
    fn texels_are_half_open_squares_from_the_worlds_corner() {
        let r = PaintRaster::new(world());
        assert_eq!(r.size(), [550, 300]);
        assert_eq!(r.texel_at([-300_000, 100_000]), Some([0, 0]));
        assert_eq!(r.texel_at([-298_001, 101_999]), Some([0, 0]));
        assert_eq!(r.texel_at([-298_000, 102_000]), Some([1, 1]));
        assert_eq!(r.centre([1, 1]), [-297_000, 103_000]);
        // the world's edges: the last texel, and nothing past it or before the corner
        assert_eq!(r.texel_at([799_999, 699_999]), Some([549, 299]));
        assert_eq!(r.texel_at([800_000, 600_000]), None);
        assert_eq!(r.texel_at([-300_001, 300_000]), None);
        // a fraction: 2,999.5 mm east of the corner is texel 1, 1,999.5 mm north is texel 0
        let o = [-300_000, 100_000];
        assert_eq!(r.texel_at_fraction([5_999, 3_999], 2, o), Some([1, 0]));
        assert_eq!(r.texel_at_fraction([-1, 0], 4, o), None);
    }

    #[test]
    fn values_at_chunk_borders_and_the_worlds_edge() {
        let mut r = PaintRaster::new(world());
        let edge = [
            [0, 0],
            [255, 0],
            [256, 0],
            [255, 255],
            [256, 256],
            [511, 299],
            [512, 299],
            [549, 299],
            [549, 0],
        ];
        for (k, &t) in edge.iter().enumerate() {
            let v = LandUse::from_id(1 + (k % 7) as u8);
            assert_eq!(r.set(t, v), Some(None));
        }
        for (k, &t) in edge.iter().enumerate() {
            assert_eq!(r.get(t), LandUse::from_id(1 + (k % 7) as u8));
        }
        // the neighbours across each border are untouched
        for t in [
            [254, 0],
            [257, 0],
            [255, 256],
            [256, 255],
            [548, 299],
            [510, 299],
        ] {
            assert_eq!(r.get(t), None, "{t:?}");
        }
        // outside the world nothing is written and nothing is read
        for t in [[-1, 0], [0, -1], [550, 0], [0, 300]] {
            assert_eq!(r.set(t, HOUSES), None);
            assert_eq!(r.get(t), None);
        }
        let chunks: Vec<ChunkKey> = r.chunks().collect();
        assert_eq!(chunks, [(0, 0), (1, 0), (1, 1), (2, 0), (2, 1)]);
        // a scan over two chunk borders sees every value in row order
        let mut seen = Vec::new();
        r.scan([254, 254], [257, 257], |t, v| {
            if let Some(u) = v {
                seen.push((t, u.id()));
            }
        });
        assert_eq!(seen, [([255, 255], 4), ([256, 256], 5)]);
        let mut count = 0;
        r.scan([-5, -5], [600, 400], |_, _| count += 1);
        assert_eq!(count, 550 * 300);
    }

    #[test]
    fn an_empty_chunk_is_given_up() {
        let mut r = PaintRaster::new(world());
        let empty = r.hash();
        r.set([300, 10], HOUSES);
        r.set([301, 10], SHOPS);
        assert_eq!(r.painted_in((1, 0)), 2);
        assert_eq!(r.set([300, 10], None), Some(HOUSES));
        assert_eq!(r.chunks().count(), 1);
        // writing a value over itself changes no count
        assert_eq!(r.set([301, 10], SHOPS), Some(SHOPS));
        assert_eq!(r.painted_in((1, 0)), 1);
        assert_eq!(r.set([301, 10], None), Some(SHOPS));
        assert_eq!(r.chunks().count(), 0);
        assert_eq!(r.hash(), empty);
        // erasing where nothing is zoned makes no chunk
        assert_eq!(r.set([5, 5], None), Some(None));
        assert_eq!(r.chunks().count(), 0);
        assert_eq!(r, PaintRaster::new(world()));
    }

    #[test]
    fn the_hash_does_not_depend_on_the_order_of_writing() {
        // 600 texels over four chunks, a value each, some written twice and some erased
        let writes: Vec<(Texel, Option<LandUse>)> = (0..600)
            .map(|k: i32| {
                let t = [(k * 37) % 550, (k * 91) % 300];
                (t, LandUse::from_id((k % 10) as u8))
            })
            .collect();
        let mut forward = PaintRaster::new(world());
        for &(t, v) in &writes {
            forward.set(t, v);
        }
        // the same final values written in reverse order of texel, after a detour
        let mut last = BTreeMap::new();
        for &(t, v) in &writes {
            last.insert(t, v);
        }
        let mut backward = PaintRaster::new(world());
        for (&t, _) in last.iter().rev() {
            backward.set(t, SHOPS);
        }
        for (&t, &v) in last.iter().rev() {
            backward.set(t, v);
        }
        assert_eq!(forward.hash(), backward.hash());
        assert!(forward == backward);
        backward.set([0, 0], Some(LandUse::IndustrialLow));
        assert_ne!(forward.hash(), backward.hash());
    }

    // A row's write is the texels' own writes one by one: the same values, chunks and changes, over
    // a chunk's edge, past the world's sides, over other values and into and out of "none".
    #[test]
    fn a_rows_write_is_its_texels_writes() {
        let (mut rows, mut texels) = (PaintRaster::new(world()), PaintRaster::new(world()));
        let far = rows.size[0];
        let runs = [
            (3, -4, 5, HOUSES),
            (3, 250, 262, SHOPS),
            (3, 255, 256, HOUSES),
            (4, far - 3, far + 9, SHOPS),
            (-1, 0, 9, SHOPS),
            (3, 258, 300, None),
            (5, 9, 8, HOUSES),
            (3, 0, 255, None),
            (3, 256, 400, None),
        ];
        for (j, i0, i1, value) in runs {
            let (mut by_row, mut by_texel) = (Vec::new(), Vec::new());
            rows.set_row(j, i0, i1, value, |t, old| by_row.push((t, old)));
            for i in i0..=i1 {
                if let Some(old) = texels.set([i, j], value).filter(|old| *old != value) {
                    by_texel.push(([i, j], old));
                }
            }
            assert_eq!(by_row, by_texel, "row {j}, {i0}..={i1}");
            assert!(rows == texels, "row {j}, {i0}..={i1}");
        }
        assert_eq!(rows.chunks.len(), 1);
    }

    // A chunk's bytes name each texel's code at its place: the low half of a byte for an even
    // place, rows by `j`; a chunk not held has none.
    #[test]
    fn a_chunks_bytes_hold_each_texel_at_its_place() {
        let mut r = PaintRaster::new(world());
        assert!(r.chunk_bytes((0, 0)).is_none());
        r.set([256 + 2, 3], HOUSES);
        r.set([256 + 3, 3], SHOPS);
        let bytes = r.chunk_bytes((1, 0)).unwrap();
        let place = 3 * CHUNK_TEXELS as usize + 2;
        assert_eq!(bytes[place / 2], 1 | (4 << 4));
        assert_eq!(bytes.iter().filter(|&&b| b != 0).count(), 1);
        assert!(r.chunk_bytes((0, 0)).is_none());
    }

    // A window holds exactly the chunks its rectangle meets, each whole, and reads "none"
    // everywhere else; an unpainted raster's window holds nothing.
    #[test]
    fn a_window_holds_the_chunks_it_meets() {
        let mut r = PaintRaster::new(world());
        assert_eq!(r.window([0, 0], [549, 299]).chunks().count(), 0);
        for t in [[10, 10], [300, 10], [300, 280], [520, 280], [520, 10]] {
            r.set(t, HOUSES);
        }
        // texels 250 to 260 by 0 to 20: chunks (0, 0) and (1, 0)
        let w = r.window([250, 0], [260, 20]);
        assert_eq!(w.chunks().collect::<Vec<_>>(), [(0, 0), (1, 0)]);
        assert_eq!((w.get([10, 10]), w.get([300, 10])), (HOUSES, HOUSES));
        assert_eq!((w.get([300, 280]), w.get([520, 10])), (None, None));
        assert_eq!(w.world(), r.world());
        // the whole world: equal to the raster
        assert!(r.window([-5, -5], [600, 400]) == r);
        // an empty rectangle holds nothing
        assert_eq!(r.window([5, 5], [4, 5]).chunks().count(), 0);
    }
}

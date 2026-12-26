// SPDX-License-Identifier: GPL-3.0-or-later

//! The lots' lamps in the street lamps' book (`PARCEL-94`, `docs/parcels.md` section 21.39): the
//! heads of the yard props that state one (`[prop.yard.lamp]`) and of the buildings' own yard prop
//! parts (`MeshPart::lamp`, `PARCEL-101`, section 21.41), read from the lot layer's rows
//! (`core/lot_fences.rs`) as `lot_fences.gd` hands a changed chunk over, and kept by that layer's
//! 512 m chunk beside the road chunks' lamps. The lamp grid, the far map and the pool read them
//! as any street lamp's; each lamp prop is a kind past the street lights' own, with its height's
//! reach and light. Without a lamp prop the store is empty and no street lamp product moves.
//!
//! A plot's rows lie in the chunk of the plot's middle, so a head may stand outside its chunk:
//! the store keeps how far any does ([`LotLamps::over`] looks that much wider) and each chunk's
//! bounds, and an edit re-packs the cells round the bounds the chunk had and has. Costs: a
//! changed chunk `O(its rows)`, a chunk whose lamps did not change nothing more; a query `O(c log
//! C)` for the `c` chunks met.

use super::*;
use crate::nodes::sim::core::lot_fences::FENCE_STRIDE;
use crate::simulation::network::graph::RegionGraph;

/// Lamp props at most: a head's kind is a byte, the street lights' come first.
pub(crate) const LOT_KINDS_MAX: usize = 200;

// The farthest a head reaches past its height's margin: `YARD_LAMP_MAX_M` plus the margin.
const REACH_MAX_M: f32 = crate::assets::asset::YARD_LAMP_MAX_M + LAMP_RANGE_MARGIN_M as f32;
// Every lamp cell a head of that reach can meet: five a side.
const _: () = assert!(REACH_MAX_M <= 2.0 * CELL_M);

// One lamp prop: its piece code in the rows, its heads about its pivot, range and ground light.
struct LotLamp {
    code: u32,
    heads: Vec<[f32; 3]>,
    reach: f32,
    light: [f32; 3],
}

// One lot chunk's heads (world space), their kinds and their bounds `[min x, min z, max x, max z]`.
#[derive(Debug, PartialEq)]
pub(super) struct LotChunk {
    pub(super) heads: Vec<[f32; 3]>,
    pub(super) kinds: Vec<u8>,
    pub(super) bounds: [f32; 4],
}

/// The lots' lamps: the lamp props' kinds and the heads by lot chunk.
#[derive(Default)]
pub(crate) struct LotLamps {
    lamps: Vec<LotLamp>,
    pub(super) chunks: BTreeMap<(i32, i32), LotChunk>,
    // How far a head stands outside its chunk at most, metres, since the store was last empty.
    stray_m: f32,
    // The bounds of the chunks changed since the lamp grid last packed them.
    pub(super) edits: Vec<[f32; 4]>,
}

fn meets(a: [f32; 4], low: [f32; 2], high: [f32; 2]) -> bool {
    a[0] <= high[0] && a[2] >= low[0] && a[1] <= high[1] && a[3] >= low[1]
}

impl LotLamps {
    /// The range of a lot lamp's `kind` (from [`KINDS`]).
    pub(super) fn reach(&self, kind: u8) -> f32 {
        self.lamps[usize::from(kind) - KINDS].reach
    }

    /// The light of a lot lamp's `kind` on the far map.
    pub(super) fn light(&self, kind: u8) -> [f32; 3] {
        self.lamps[usize::from(kind) - KINDS].light
    }

    /// Every kind's range, in kind order.
    pub(crate) fn ranges(&self) -> impl Iterator<Item = f32> + '_ {
        self.lamps.iter().map(|lamp| lamp.reach)
    }

    /// The chunks with a head in the world rectangle `low`..`high`, by x then z. `O(c log C)` for
    /// the `c` chunks the rectangle meets, grown by the farthest stray.
    pub(super) fn over(&self, low: [f32; 2], high: [f32; 2]) -> impl Iterator<Item = &LotChunk> {
        let key = |p: f32| (p / RegionGraph::CHUNK_SIZE).floor() as i32;
        let (from, to) = (low.map(|p| key(p - self.stray_m)), high.map(|p| key(p + self.stray_m)));
        (from[0]..=to[0])
            .flat_map(move |x| self.chunks.range((x, from[1])..=(x, to[1])))
            .map(|(_, chunk)| chunk)
            .filter(move |chunk| meets(chunk.bounds, low, high))
    }

    // The heads of `rows` (16 floats a piece: the pose, the piece's code), or `None` without a
    // lamp among them. O(rows).
    fn chunk_of(&self, rows: &[f32]) -> Option<LotChunk> {
        let mut chunk = LotChunk {
            heads: Vec::new(),
            kinds: Vec::new(),
            bounds: [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        };
        for row in rows.as_chunks::<FENCE_STRIDE>().0 {
            let code = row[12] as u32;
            let Ok(at) = self.lamps.binary_search_by_key(&code, |lamp| lamp.code) else {
                continue;
            };
            for local in &self.lamps[at].heads {
                let head: [f32; 3] = std::array::from_fn(|i| {
                    let r = &row[i * 4..i * 4 + 4];
                    r[0] * local[0] + r[1] * local[1] + r[2] * local[2] + r[3]
                });
                let b = &mut chunk.bounds;
                *b = [b[0].min(head[0]), b[1].min(head[2]), b[2].max(head[0]), b[3].max(head[2])];
                chunk.heads.push(head);
                chunk.kinds.push((KINDS + at) as u8);
            }
        }
        (!chunk.heads.is_empty()).then_some(chunk)
    }
}

impl LampBook {
    /// Sets the lamp props: each one's piece code in the lot rows and its lamp, sorted by code,
    /// at most [`LOT_KINDS_MAX`] (the rest stay dark), with the linear colour they all shine.
    /// Every lot chunk goes: its heads named the kinds before. `O(lamps + held heads)`.
    pub(crate) fn set_lot_lamps(&mut self, lamps: &[(u32, YardLamp)], linear: [f32; 4], far: &mut [u8]) {
        self.keep_lot_chunks(|_| false, far);
        let cone = cone_cos();
        self.lots.lamps = (lamps.iter().take(LOT_KINDS_MAX))
            .map(|&(code, lamp)| {
                let height = f64::from(lamp.height_m);
                LotLamp {
                    code,
                    heads: lamp.heads().collect(),
                    reach: (height + LAMP_RANGE_MARGIN_M) as f32,
                    light: far_light(height, cone, linear),
                }
            })
            .collect();
        debug_assert!(self.lots.lamps.is_sorted_by_key(|lamp| lamp.code));
    }

    /// Takes lot chunk `key`'s rows, replacing the lamps it held; the same lamps change nothing.
    /// `O(rows)` plus the far map's patch.
    pub(crate) fn set_lot_rows(&mut self, key: (i32, i32), rows: &[f32], far: &mut [u8]) {
        let chunk = self.lots.chunk_of(rows);
        if self.lots.chunks.get(&key) == chunk.as_ref() {
            return;
        }
        self.remove_lot_chunk(key, far);
        if let Some(chunk) = chunk {
            let size = RegionGraph::CHUNK_SIZE;
            let low = [key.0 as f32 * size, key.1 as f32 * size];
            let b = chunk.bounds;
            let out = [low[0] - b[0], low[1] - b[1], b[2] - low[0] - size, b[3] - low[1] - size];
            self.lots.stray_m = out.iter().fold(self.lots.stray_m, |m, &v| m.max(v));
            self.lots.chunks.insert(key, chunk);
            self.lot_chunk_edited(key, 1.0, far);
        }
    }

    /// Takes out every lot chunk whose key `keep` refuses. `O(C + their heads)`.
    pub(crate) fn keep_lot_chunks(&mut self, keep: impl Fn((i32, i32)) -> bool, far: &mut [u8]) {
        let gone: Vec<(i32, i32)> = (self.lots.chunks.keys().copied()).filter(|&key| !keep(key)).collect();
        for key in gone {
            self.remove_lot_chunk(key, far);
        }
        if self.lots.chunks.is_empty() {
            self.lots.stray_m = 0.0;
        }
    }

    fn remove_lot_chunk(&mut self, key: (i32, i32), far: &mut [u8]) {
        if self.lots.chunks.contains_key(&key) {
            self.lot_chunk_edited(key, -1.0, far);
            self.lots.chunks.remove(&key);
        }
    }

    // A held chunk came (`scale` 1) or goes (-1): its light in the far map, its cells to re-pack
    // and the pool due.
    fn lot_chunk_edited(&mut self, key: (i32, i32), scale: f32, far: &mut [u8]) {
        let chunk = &self.lots.chunks[&key];
        if self.far_built {
            for (head, &kind) in chunk.heads.iter().zip(&chunk.kinds) {
                let light = self.lots.light(kind);
                splat_head(far, *head, light, scale, self.far_origin, FAR_CELL_M, FAR_SIDE as i32);
            }
            self.far_upload = true;
        }
        self.pool_age_s = f64::INFINITY;
        if self.grid.is_none() {
            return;
        }
        if self.lots.edits.len() >= MAX_GRID_EDITS {
            self.grid = None;
        } else {
            self.lots.edits.push(chunk.bounds);
        }
    }

    // Re-packs the cells the lamps of each edited chunk reach or reached.
    pub(super) fn pack_lot_edits(&mut self, cells: &mut [u8]) {
        let Some(grid) = self.grid else {
            return;
        };
        let mut edits = std::mem::take(&mut self.lots.edits);
        for b in &edits {
            let cell = |p: f32, o: f32| ((p - o) / CELL_M).floor() as i32;
            // a metre past the reach, for a head on a cell's edge
            let reach = REACH_MAX_M + 1.0;
            let region = CellRect {
                x0: cell(b[0] - reach, grid.origin[0]),
                z0: cell(b[1] - reach, grid.origin[1]),
                x1: cell(b[2] + reach, grid.origin[0]),
                z1: cell(b[3] + reach, grid.origin[1]),
            };
            if let Some(region) = region.intersect(CellRect::WINDOW) {
                self.pack_region(region, cells);
            }
        }
        edits.clear();
        self.lots.edits = edits;
    }
}

// The counts of `metrum-game query SAVE lamps` and of the tests; the renderer calls none.
impl LampBook {
    /// The lots' heads as bits and their kinds, sorted.
    pub(crate) fn lot_heads(&self) -> Vec<([u32; 3], u8)> {
        let mut heads: Vec<_> = (self.lots.chunks.values())
            .flat_map(|chunk| chunk.heads.iter().map(|h| h.map(f32::to_bits)).zip(chunk.kinds.iter().copied()))
            .collect();
        heads.sort_unstable();
        heads
    }

    /// The low corner of the fullest cell in the world; the lamp grid's own without one lit.
    pub(crate) fn fullest_at(&self) -> [f32; 2] {
        let origin = self.grid.map_or([0.0; 2], |grid| grid.origin);
        let most = self.counts.iter().copied().max().unwrap_or(0);
        let cell = self.counts.iter().position(|&n| n == most).unwrap_or(0);
        [origin[0] + (cell % SIDE) as f32 * CELL_M, origin[1] + (cell / SIDE) as f32 * CELL_M]
    }

    /// The heads of the fullest cell and the heads the last pack found no slot for.
    pub(crate) fn fullest_cell(&self) -> (u8, usize) {
        (self.counts.iter().copied().max().unwrap_or(0), self.refused_heads)
    }

    /// Installs world-space `lights`, five floats each as a road chunk's payload, each in the
    /// 512 m chunk its pole stands in.
    pub(crate) fn set_world_lights(&mut self, lights: &[[f32; 5]]) {
        self.set_kinds(&[[1.0; 4]; KINDS], &[[1.0; 4]; KINDS], &[true; KINDS]);
        let mut chunks: BTreeMap<(i32, i32), Vec<f32>> = BTreeMap::new();
        for light in lights {
            let key = [light[0], light[2]].map(|p| (p / RegionGraph::CHUNK_SIZE).floor() as i32);
            chunks.entry((key[0], key[1])).or_default().extend_from_slice(light);
        }
        self.configure_chunks(RegionGraph::CHUNK_SIZE, [0.0, 0.0]);
        for (key, lights) in chunks {
            self.set_chunk(key, [0.0; 3], &lights, &mut []);
        }
    }
}

#[cfg(test)]
mod tests;

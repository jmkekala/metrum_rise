// SPDX-License-Identifier: GPL-3.0-or-later

//! The shore's water plants over a rectangle (`VEG-47`), and the far water tint's window of them
//! read on the background pool: 4 km square, 10 ms when the camera has crossed into it, which as
//! a call was a long frame every half second of a turn (`RENDER-135`).

use super::*;
use crate::nodes::sim::core::FrameQueries;
use crate::simulation::biome::BiomeMap;
use crate::simulation::water::plants::WaterPlantCache;
use std::sync::atomic::{AtomicBool, Ordering};

/// What `get_water_plant_grid` returns, row-major `width` x `height`.
#[derive(Debug, PartialEq)]
pub(crate) struct WaterPlantGrid {
    reed: Vec<u8>,
    lily: Vec<u8>,
    sand: Vec<u8>,
    bounds: Vector4,
    width: usize,
    height: usize,
    revision: u64,
}

impl WaterPlantGrid {
    /// Reads `rect` of the published world `queries` and its land types `map` through `cache`.
    /// `None` for a bad rect or before the first publication. `get_water_plant_grid`'s bound.
    pub(crate) fn read(
        queries: &FrameQueries,
        map: &BiomeMap,
        cache: &mut WaterPlantCache,
        rect: Rect2,
    ) -> Option<Self> {
        let (bounds, width, height) = rect_texel_grid(rect)?;
        let surface = queries.surface.as_ref()?;
        let mut reed = vec![0u8; width * height];
        let mut lily = vec![0u8; width * height];
        let water = cache.fill_texels(
            surface.water(),
            queries.world_epoch,
            (bounds.x, bounds.y),
            bounds.z / width as f32,
            (width, height),
            &mut reed,
            &mut lily,
        );
        let sand = beach_water(map, bounds, width, &mut reed, &mut lily);
        let classes = map.class_generation_over(
            (bounds.x - BEACH_REACH_M, bounds.y - BEACH_REACH_M),
            (
                bounds.x + bounds.z + BEACH_REACH_M,
                bounds.y + bounds.w + BEACH_REACH_M,
            ),
        );
        Some(Self {
            reed,
            lily,
            sand,
            bounds,
            width,
            height,
            revision: water.wrapping_add(classes),
        })
    }

    /// A grid of given densities over `bounds`, 8 m a texel (tests).
    #[cfg(test)]
    pub(super) fn of(bounds: Vector4, reed: Vec<u8>, lily: Vec<u8>) -> Self {
        let (width, height) = ((bounds.z / 8.0) as usize, (bounds.w / 8.0) as usize);
        Self { reed, lily, sand: vec![0; width * height], bounds, width, height, revision: 0 }
    }

    /// One density of each over the whole `bounds` (tests).
    #[cfg(test)]
    pub(super) fn even(bounds: Vector4, reed: u8, lily: u8) -> Self {
        let all = |of: u8| vec![of; (bounds.z * bounds.w / 64.0) as usize];
        Self::of(bounds, all(reed), all(lily))
    }

    /// The densities of the reeds and of the lilies, a byte a texel, row by row.
    pub(super) fn beds(&self) -> [&[u8]; 2] {
        [&self.reed, &self.lily]
    }

    /// The square the texels cover (corner and sides) and the texels a side.
    pub(super) fn extent(&self) -> (Vector4, usize, usize) {
        (self.bounds, self.width, self.height)
    }

    /// The script's dictionary (`get_water_plant_grid`). `O(texels)` copied.
    pub(crate) fn to_dictionary(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("reed", PackedByteArray::from(self.reed.as_slice()));
        out.set("lily", PackedByteArray::from(self.lily.as_slice()));
        out.set("sand", PackedByteArray::from(self.sand.as_slice()));
        out.set("origin", Vector2::new(self.bounds.x, self.bounds.y));
        out.set("texel_m", self.bounds.z / self.width as f32);
        out.set("width", self.width as i64);
        out.set("height", self.height as i64);
        out.set("revision", self.revision as i64);
        out
    }
}

/// The tint's reads: one job at a time, over blocks of its own, so a call of
/// `get_water_plant_grid` in a frame never waits for a job.
#[derive(Default)]
pub(crate) struct WaterPlantWindow {
    cache: Mutex<WaterPlantCache>,
    // Whether a read is out or waits to be taken.
    asked: AtomicBool,
    // What a read left, with the world it was read in.
    landed: Mutex<Option<(u64, Option<WaterPlantGrid>)>>,
}

impl WaterPlantWindow {
    /// Reads `rect` on the background pool; false while a read is out or waits to be taken.
    /// `O(1)`.
    pub(crate) fn request(
        self: &Arc<Self>,
        queries: FrameQueries,
        map: Arc<BiomeMap>,
        rect: Rect2,
    ) -> bool {
        if self.asked.swap(true, Ordering::AcqRel) {
            return false;
        }
        let window = Arc::clone(self);
        crate::thread_pools::spawn(move || {
            let mut cache = window.cache.lock().unwrap();
            let grid = WaterPlantGrid::read(&queries, &map, &mut cache, rect);
            *window.landed.lock().unwrap() = Some((queries.world_epoch, grid));
        });
        true
    }

    /// `None` until the read asked for has ended; then its grid, or none if there was nothing to
    /// read or the world is no longer `world_epoch`. `O(1)`.
    pub(crate) fn take(&self, world_epoch: u64) -> Option<Option<WaterPlantGrid>> {
        let (world, grid) = self.landed.lock().unwrap().take()?;
        self.asked.store(false, Ordering::Release);
        Some(grid.filter(|_| world == world_epoch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::core::config::WorldConfig;

    #[test]
    fn a_read_with_nothing_to_give_still_ends() {
        let window = Arc::new(WaterPlantWindow::default());
        let config = WorldConfig::new(256.0, 256.0, 40.0, 10.0).with_terrain_resolution(8.0);
        let map = Arc::new(BiomeMap::from_world_config(&config));
        let ask = || window.request(FrameQueries::default(), Arc::clone(&map), Rect2::default());
        assert!(window.take(0).is_none());
        assert!(ask());
        // One at a time, until it is taken.
        assert!(!ask());
        let ended = loop {
            if let Some(ended) = window.take(0) {
                break ended;
            }
            std::thread::yield_now();
        };
        assert!(ended.is_none());
        assert!(ask());
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The job that builds the ground as a blocker of views
//! ([`horizon`](crate::nodes::sim::render::stream::horizon), `RENDER-112`): when the published
//! surface moved (heights, roads, building pads or water), one job at a time builds it again on
//! the background pool from that publication, which it shares, so nothing takes the core. The
//! stream node uses the last one built until then; another world's is dropped.

use super::*;
use crate::nodes::sim::core::SurfaceView;
use crate::nodes::sim::render::stream::horizon::{CELL_M, Ground, Occluders};

/// What the job leaves for the stream node.
#[derive(Default)]
struct Built {
    running: bool,
    // The surface it was built from, or is being built from.
    source: Option<Arc<SurfaceView>>,
    occluders: Option<Arc<Occluders>>,
}

/// What the stream node needs to keep the blockers.
#[derive(Clone)]
pub(crate) struct HorizonSpawner {
    snapshot: Arc<RwLock<RenderSnapshot>>,
    async_jobs: Arc<super::async_jobs::AsyncJobs>,
    built: Arc<Mutex<Built>>,
}

impl SimulationNode {
    /// The stream node's spawner of the horizon's blockers.
    pub(crate) fn horizon_spawner(&self) -> HorizonSpawner {
        HorizonSpawner {
            snapshot: Arc::clone(&self.snapshot),
            async_jobs: Arc::clone(&self.async_jobs),
            built: Arc::default(),
        }
    }
}

impl HorizonSpawner {
    /// Once a frame: the blockers of the world shown, none before its first job ended; starts a
    /// job when the published surface moved. `O(1)`.
    pub(crate) fn current(&self) -> Option<Arc<Occluders>> {
        let (world, surface) = {
            let snapshot = self.snapshot.read().unwrap();
            (
                snapshot.queries.world_epoch,
                snapshot.queries.surface.clone()?,
            )
        };
        let mut built = self.built.lock().unwrap();
        let moved = !built
            .source
            .as_ref()
            .is_some_and(|source| Arc::ptr_eq(source, &surface));
        if moved && !built.running {
            built.running = true;
            built.source = Some(Arc::clone(&surface));
            let shared = Arc::clone(&self.built);
            self.async_jobs.spawn(move || {
                let occluders = Arc::new(build(world, &surface));
                let mut built = shared.lock().unwrap();
                built.running = false;
                built.occluders = Some(occluders);
            });
        }
        built
            .occluders
            .clone()
            .filter(|occluders| occluders.world == world)
    }
}

fn build(world: u64, surface: &SurfaceView) -> Occluders {
    let terrain = surface.terrain();
    let water = surface.water().baseline_depth_snapshot();
    let mut graded = Vec::new();
    for mesh in surface.roadbed().published_meshes() {
        let positions = mesh.positions();
        for triangle in mesh.triangles() {
            for side in 0..3 {
                let [a, b] = [triangle[side], triangle[(side + 1) % 3]].map(|index| {
                    let at = &positions[index as usize];
                    [at.x as f32, at.y as f32, at.z as f32]
                });
                // No farther apart than a cell.
                let steps = ((b[0] - a[0]).hypot(b[2] - a[2]) / CELL_M).ceil().max(1.0);
                for step in 0..steps as usize {
                    let t = step as f32 / steps;
                    graded.push([0, 1, 2].map(|axis| a[axis] + (b[axis] - a[axis]) * t));
                }
            }
        }
    }
    surface.for_each_pad(|footprint, height| {
        let bound = |pick: fn(f32, f32) -> f32, start: f32| {
            footprint.iter().fold([start; 2], |at, point| {
                [pick(at[0], point.x), pick(at[1], point.y)]
            })
        };
        let [low, high] = [
            bound(f32::min, f32::INFINITY),
            bound(f32::max, f32::NEG_INFINITY),
        ];
        if footprint.is_empty() {
            return;
        }
        let steps = [0, 1].map(|axis| ((high[axis] - low[axis]) / CELL_M).ceil().max(1.0) as usize);
        for z in 0..=steps[1] {
            for x in 0..=steps[0] {
                let part = [x as f32 / steps[0] as f32, z as f32 / steps[1] as f32];
                graded.push([
                    low[0] + (high[0] - low[0]) * part[0],
                    height,
                    low[1] + (high[1] - low[1]) * part[1],
                ]);
            }
        }
    });
    let (x, z) = terrain.grid_to_world_coords(0, 0);
    Occluders::build(
        world,
        &Ground {
            samples: [terrain.width, terrain.height],
            spacing: terrain.cell_size_m(),
            low_corner: [x, z],
            patches: [terrain.render_patch_cols(), terrain.render_patch_rows()],
            interval: terrain.render_patch_interval_cells(),
            height: |x, z| terrain.get_height(x, z),
            depth: |x, z| water.get(x, z),
            graded: &graded,
        },
    )
}

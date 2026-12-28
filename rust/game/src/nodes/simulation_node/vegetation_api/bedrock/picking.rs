// SPDX-License-Identifier: GPL-3.0-or-later

//! Visible slab intersections for player hover and click rays.

use super::*;
use crate::simulation::terrain::graded::{clip_xz, ray_triangle, walk_cells};

/// Intersects exposed metre triangles before the nearest graded or road hit.
/// Uses the terrain ray walker and fixed tile scratch, independent of city population.
pub(in crate::nodes::simulation_node) fn pick(
    core: &SimCore,
    eye: Vector3,
    dir: Vector3,
    ground: Option<Vector3>,
) -> Option<Vector3> {
    if !eye.is_finite() || !dir.is_finite() || dir.length_squared() == 0.0 {
        return ground;
    }

    let origin = xyz(eye);
    let direction = xyz(dir);
    let (w, h) = core.heightmap.world_size();
    let bounds = [-w, -h, w, h].map(|v| f64::from(v) * 0.5);
    let Some((start, end)) = clip_xz(origin, direction, bounds) else {
        return ground;
    };
    let limit = ground.map_or(end, |hit| {
        end.min(f64::from((hit - eye).dot(dir) / dir.length_squared()))
    });
    let start = start.max(0.0);
    if start >= limit {
        return ground;
    }
    let mut ray = Ray { eye, dir, limit };
    core.with_surface(|surface, scratch| {
        walk_cells(
            origin,
            direction,
            (start, limit),
            [0.0; 2],
            8.0,
            |i, j, lo, hi| {
                let tile = Vector2::new(i as f32, j as f32) * 8.0;
                ray.visit(core, surface, scratch, tile, lo, hi);
                ray.limit == limit
            },
        );
    });
    if ray.limit < limit {
        Some(eye + dir * ray.limit as f32)
    } else {
        ground
    }
}

fn xyz(v: Vector3) -> [f64; 3] {
    [v.x, v.y, v.z].map(f64::from)
}

struct Ray {
    eye: Vector3,
    dir: Vector3,
    limit: f64,
}

impl Ray {
    fn visit(
        &mut self,
        core: &SimCore,
        surface: &GradedSurface<'_>,
        scratch: &mut QueryScratch,
        tile: Vector2,
        lo: f64,
        hi: f64,
    ) {
        let map = core.biome_map();
        let at = |x: usize, z: usize| tile + Vector2::new(x as f32, z as f32);
        if [at(0, 0), at(8, 0), at(0, 8), at(8, 8)]
            .into_iter()
            .all(|p| map.exposure_at(p.x, p.y) < 0.085)
        {
            return;
        }
        // Only quads within the ray segment bounds plus the jitter can hit.
        let local = |t: f64| {
            let v = self.eye + self.dir * t as f32;
            Vector2::new(v.x, v.z) - tile
        };
        let (a, b) = (local(lo), local(hi));
        let range = |x: f32, y: f32| {
            (x.min(y) - 0.25).clamp(0.0, 7.0) as usize..=(x.max(y) + 0.25).clamp(0.0, 7.0) as usize
        };
        let xs = range(a.x, b.x);
        let zs = range(a.y, b.y);
        surface.gather_near((tile.x + 4.0).into(), (tile.y + 4.0).into(), 18.0, scratch);
        let mut points = [Vector3::ZERO; 81];
        let mut raised = [false; 81];
        for z in *zs.start()..=*zs.end() + 1 {
            for x in *xs.start()..=*xs.end() + 1 {
                let p = vertex_xz(at(x, z));
                let y = surface.ground_height_near(p.x.into(), p.y.into(), scratch) as f32;
                let lift = relief(core, p, y, map.exposure_at(p.x, p.y));
                points[9 * z + x] = Vector3::new(p.x, y + lift, p.y);
                raised[9 * z + x] = lift > 0.0;
            }
        }

        for z in zs {
            for x in xs.clone() {
                let n = 9 * z + x;
                let quad = [n, n + 1, n + 9, n + 10];
                if !quad.iter().any(|&k| raised[k]) {
                    continue;
                }
                for face in faces(quad, |k| points[k].y) {
                    let Some(t) =
                        ray_triangle(xyz(self.eye), xyz(self.dir), &face.map(|k| xyz(points[k])))
                    else {
                        continue;
                    };
                    if t < 0.0 || t >= self.limit {
                        continue;
                    }
                    let hit = self.eye + self.dir * t as f32;
                    let p = Vector2::new(hit.x, hit.z);
                    let parcel = core.painted(p.x, p.y);
                    if !parcel && available(core, surface, scratch, p) {
                        self.limit = t;
                    }
                }
            }
        }
    }
}

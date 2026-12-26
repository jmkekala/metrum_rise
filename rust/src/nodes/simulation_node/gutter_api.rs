// SPDX-License-Identifier: GPL-3.0-or-later

//! Player rain queries on the published asphalt triangles, including clipped crossings.

use super::*;
use crate::simulation::terrain::render_frame_centre;

// Keep every intermediate in shader precision (fr_hash).
fn seeds(cell: f32) -> Vector2 {
    let hash = |x: f32| {
        let p = (x * 0.1031).fract();
        let p = p * (p + 33.33);
        (p * (p + p)).fract()
    };
    Vector2::new(hash(cell * 9.1 + 11.0), hash(cell * 9.1 + 83.0))
}

fn weights([a, b, c]: [Vector2; 3], p: Vector2) -> Option<Vector3> {
    let (b, c, p) = (b - a, c - a, p - a);
    let det = b.cross(c);
    if det == 0.0 {
        return None;
    }
    let (u, v) = (p.cross(c) / det, b.cross(p) / det);
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| Vector3::new(1.0 - u - v, u, v))
}

// Same bytes as road_asphalt. Skip gravel, junctions and roads outside town.
fn kerbs(color: Color) -> Option<(f32, u8)> {
    let (r, g) = ((color.r * 255.0).round() as u8, (color.g * 255.0).round() as u8);
    let lanes = (r & 7) + (g & 7);
    let width = f32::from(lanes) * 3.5 + f32::from(g >> 3) * 0.5
        + (r & 24).count_ones() as f32 * 2.5;
    (color.a >= 0.5 && lanes > 0 && width >= 5.0 && (color.b * 255.0).round() < 55.0)
        .then_some((width * 0.5, r >> 6))
}

#[godot_api(secondary)]
impl SimulationNode {
    /// The two grate seeds for a road-space cell, for checking CPU and material agreement.
    #[func]
    pub fn gutter_seeds(cell: i32) -> Vector2 {
        seeds(cell as f32)
    }

    /// At a wheel return metres from the grate along the road, kerb inset and both seeds.
    /// For sound invert the same UVs to the closest grate XYZ within 25 m. Infinite on a miss.
    #[func]
    pub fn get_gutter(&self, at: Vector2, nearest: bool) -> Vector4 {
        let snapshot = self.snapshot.read().unwrap();
        let span = snapshot.road_mesh_chunk_span_m;
        let mut result = Vector4::splat(f32::INFINITY);
        if span <= 0.0 {
            return result;
        }
        let origin = Vector2::new(
            snapshot.road_mesh_chunk_origin_x_m,
            snapshot.road_mesh_chunk_origin_z_m,
        );
        let reach = Vector2::splat(if nearest { 25.0 } else { 0.0 });
        let first = ((at - reach - origin) / span).floor();
        let last = ((at + reach - origin) / span).floor();
        let mut best = 625.0;
        for x in first.x as i32..=last.x as i32 {
            for z in first.y as i32..=last.y as i32 {
                let Some(mesh) = snapshot.road_surface_chunks.get(&(x, z)) else { continue };
                let min = origin + Vector2::new(x as f32, z as f32) * span;
                let centre = Vector2::new(
                    render_frame_centre(min.x, span),
                    render_frame_centre(min.y, span),
                );
                let local = at - centre;
                let (lo, hi) = (local - reach, local + reach);
                for (i, tri) in mesh.road_vertices.as_chunks::<3>().0.iter().enumerate() {
                    if tri.iter().all(|v| v.x < lo.x) || tri.iter().all(|v| v.x > hi.x)
                        || tri.iter().all(|v| v.z < lo.y) || tri.iter().all(|v| v.z > hi.y)
                    {
                        continue;
                    }
                    let k = 3 * i;
                    let Some((half, bare)) = kerbs(mesh.road_colors[k]) else { continue };
                    if mesh.road_crossings[k].z > 0.5 {
                        continue;
                    }
                    let uv = [k, k + 1, k + 2].map(|j| mesh.road_uvs[j]);
                    if !nearest {
                        let xz = tri.map(|v| Vector2::new(v.x, v.z));
                        let Some(w) = weights(xz, local) else { continue };
                        let road = uv[0] + (uv[1] - uv[0]) * w.y + (uv[2] - uv[0]) * w.z;
                        let cell = (road.x / 37.0).floor();
                        let g = seeds(cell);
                        if bare & (if g.y > 0.5 { 2 } else { 1 }) == 0 && (road.y > 0.0) == (g.y > 0.5) {
                            let offset = road.x - (cell * 37.0 + 3.0 + g.x * 31.0);
                            return Vector4::new(offset, half - road.y.abs(), g.x, g.y);
                        }
                        continue;
                    }
                    let low = uv[0].x.min(uv[1].x).min(uv[2].x);
                    let high = uv[0].x.max(uv[1].x).max(uv[2].x);
                    for cell in (low / 37.0).floor() as i32..=(high / 37.0).floor() as i32 {
                        let g = seeds(cell as f32);
                        if g.x > 0.65 || bare & (if g.y > 0.5 { 2 } else { 1 }) != 0 {
                            continue;
                        }
                        let grate = Vector2::new(cell as f32 * 37.0 + 3.0 + g.x * 31.0,
                            if g.y > 0.5 { half - 0.24 } else { 0.24 - half });
                        let Some(w) = weights(uv, grate) else { continue };
                        let p = tri[0] * w.x + tri[1] * w.y + tri[2] * w.z;
                        let d = local.distance_squared_to(Vector2::new(p.x, p.z));
                        if d <= best {
                            best = d;
                            result = Vector4::new(p.x + centre.x, p.y, p.z + centre.y, 0.0);
                        }
                    }
                }
            }
        }
        result
    }
}

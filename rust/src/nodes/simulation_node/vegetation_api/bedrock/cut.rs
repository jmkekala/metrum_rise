// SPDX-License-Identifier: GPL-3.0-or-later

//! Clip the metre lattice to local engineering footprints and close the exposed rim.

use super::*;

pub(in crate::nodes::simulation_node::vegetation_api) fn contains([a, b, _, d]: [Vector2; 4], p: Vector2) -> bool {
    [b - a, d - a]
        .into_iter()
        .all(|axis| (0.0..=axis.length_squared()).contains(&(p - a).dot(axis)))
}

// Include the outside forest margin without changing the polygon used for care.
pub(in crate::nodes::simulation_node::vegetation_api) fn padded_buckets(
    origin: Vector2,
    width: usize,
    lots: &[[Vector2; 4]],
    pad: f32,
) -> Vec<Vec<[Vector2; 4]>> {
    if lots.is_empty() {
        return Vec::new();
    }
    let mut result = vec![Vec::new(); width * width];
    for &lot in lots {
        let local = lot.map(|p| (p - origin) / 8.0);
        let range = |v: [f32; 4]| {
            let lo = v.into_iter().fold(f32::INFINITY, f32::min) - pad / 8.0;
            let hi = v.into_iter().fold(f32::NEG_INFINITY, f32::max) + pad / 8.0;
            (lo.ceil() as usize).saturating_sub(1)..(hi as usize + 1).min(width)
        };
        for z in range(local.map(|p| p.y)) {
            for x in range(local.map(|p| p.x)) {
                result[z * width + x].push(lot);
            }
        }
    }
    result
}

impl Slabs {
    // Keep an unbroken rim at both LODs. A mixed tile reuses its clipped indices.
    pub(super) fn clip(
        &mut self,
        world: &impl VegetationWorld,
        base: i32,
        open: &[bool; 81],
        mut free: impl FnMut(Vector2) -> bool,
    ) {
        let first = self.near.len();
        for z in 0..8 {
            for x in 0..8 {
                let k = base + 9 * z + x;
                let quad = [k, k + 1, k + 9, k + 10];
                if quad.iter().all(|&i| self.heights[i as usize].x <= 0.0) {
                    continue;
                }
                for tri in faces(quad, |i| self.positions[i as usize].y) {
                    let mut rim = [0; 2];
                    let mut poly = [0; 4];
                    let mut n = 0;
                    for j in 0..3 {
                        let a = tri[j];
                        let b = tri[(j + 1) % 3];
                        let inside = open[(a - base) as usize];
                        if inside {
                            poly[n] = a;
                            n += 1;
                        }
                        if inside == open[(b - base) as usize] {
                            continue;
                        }
                        // Always bisect from the retained side so adjoining faces agree.
                        let (u, v) = if inside { (a, b) } else { (b, a) };
                        let i = self.intersect(u as usize, v as usize, &mut free);
                        rim[usize::from(!inside)] = i;
                        poly[n] = i;
                        n += 1;
                    }
                    if n < 3 {
                        continue;
                    }
                    self.near.extend_from_slice(&poly[..3]);
                    if n == 4 {
                        self.near.extend([poly[0], poly[2], poly[3]]);
                    }
                    if rim[0] != rim[1] {
                        self.wall(world, rim);
                    }
                }
            }
        }
        self.far.extend_from_slice(&self.near[first..]);
    }

    fn intersect(&mut self, a: usize, b: usize, free: &mut impl FnMut(Vector2) -> bool) -> i32 {
        let at = |t| self.positions[a].lerp(self.positions[b], t);
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..12 {
            let mid = (lo + hi) * 0.5;
            let p = at(mid);
            if free(Vector2::new(p.x, p.z)) {
                lo = mid
            } else {
                hi = mid
            }
        }
        let i = self.positions.len() as i32;
        self.positions.push(at(lo));
        self.normals
            .push(self.normals[a].lerp(self.normals[b], lo).normalized());
        self.heights.push(self.heights[a].lerp(self.heights[b], lo));
        i
    }

    // Anchor each clump inside its actual triangle, never on a vertical
    // riser or a sliver. Only dry, broad soil pockets can carry heath.
    fn plant_shelf(&mut self, a: Vector3, b: Vector3, c: Vector3, cover: f32) {
        let normal = (c - a).cross(b - a);
        if normal.y < 0.15 || normal.y < 0.70 * normal.length() {
            return;
        }
        let root = (a + b + c) / 3.0;
        let x = (root.x * 16.0).floor() as i32;
        let z = (root.z * 16.0).floor() as i32;
        let roll = unit(x, z, 732);
        if roll >= 0.14 * cover {
            return;
        }
        let scale = 0.70 + 0.32 * unit(x, z, 733);
        let (s, c) = (unit(x, z, 734) * std::f32::consts::TAU).sin_cos();
        // MultiMesh 3D basis and translation, three rows of four.
        self.ledges.extend([
            scale * c,
            0.0,
            scale * s,
            root.x,
            0.0,
            scale,
            0.0,
            root.y - 0.045,
            -scale * s,
            0.0,
            scale * c,
            root.z,
        ]);
    }

    fn wall(&mut self, world: &impl VegetationWorld, rim: [i32; 2]) {
        let [left, right] = rim.map(|i| {
            let p = self.positions[i as usize];
            let h = self.heights[i as usize];
            column(world, p, h)
        });
        let last = left.len() - 1;
        let planar = [left, right]
            .iter()
            .all(|c| c[0].0.x == c[last].0.x && c[0].0.z == c[last].0.z);
        // Sample the back before road grading and crest lift. Only the
        // low, moss-bearing margin can supply soil to a new shelf.
        let cover = if planar {
            0.0
        } else {
            let mid = (left[0].0 + right[0].0) * 0.5;
            let exposure = world.biome_map().exposure_at(mid.x, mid.z);
            let back = rise(world.biome_map(), Vector2::new(mid.x, mid.z), exposure);
            ((0.53 - back) / 0.49).clamp(0.0, 1.0)
        };
        for row in 0..if planar { 1 } else { last } {
            let next = if planar { last } else { row + 1 };
            let [a, b, c, d] = [right[row], left[row], right[next], left[next]];
            // Split normals at each break in slope. The two triangles follow
            // the same winding as the clipped top, even on a sloping verge.
            let normal = (c.0 - a.0).cross(b.0 - a.0) + (c.0 - b.0).cross(d.0 - b.0);
            if normal.length_squared() < 1e-12 {
                continue;
            }
            let ledge = !planar && matches!(row, 1 | 3);
            let shelf = ledge && normal.y > 0.70 * normal.length();
            let pocket = if shelf && a.1.y.min(b.1.y).min(c.1.y) > 0.66 {
                cover * ((c.0 - a.0).length() * 4.0 - 0.9).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if pocket > 0.0 {
                self.plant_shelf(a.0, b.0, c.0, pocket);
            }
            let tag = if shelf { -11.0 + 0.8 * pocket } else { -12.0 };
            let k = self.positions.len() as i32;
            for (p, uv) in [a, b, c, d] {
                self.positions.push(p);
                // Negative tag separates split wall normals from smooth backs.
                self.heights.push(Vector2::new(tag, uv.y));
            }
            self.normals.extend([normal.normalized(); 4]);
            self.near.extend([k, k + 1, k + 2, k + 2, k + 1, k + 3]);
        }
    }
}

// Stagger the skyline independently from the toe. Even the widest
// footing leaves a metre between the stone and the road band.
pub(super) fn setback(p: Vector2) -> f64 {
    2.25 + 0.55 * f64::from(value_noise(p.x * 0.68, p.y * 0.68, 1842))
}

// A column belongs to its world point, never to the triangle that emitted
// it. Both neighbouring segments (and adjacent patches) share every ledge.
fn column(world: &impl VegetationWorld, p: Vector3, h: Vector2) -> [(Vector3, Vector2); 7] {
    let q = Vector2::new(p.x, p.z);
    let mut toward = Vector3::ZERO;
    // Probe the same indexed band as the clip. At a parcel or pad alone
    // there is no space to step out, so the closure stays vertical.
    let radius = setback(q);
    if let Some(offset) = world
        .roadbed()
        .cut_offset(RoadVec2::new(q.x.into(), q.y.into()), radius + 0.01)
        && offset.length() >= radius - 0.01
    {
        toward = Vector3::new(offset.x as f32, 0.0, offset.y as f32).normalized();
    }
    let block = value_noise(p.x * 0.46, p.z * 0.46, 842);
    let joint = value_noise(p.x * 1.35, p.z * 1.35, 299);
    let rise = h.x.max(0.0);
    let width = (radius as f32 - 1.10) * (0.78 + 0.22 * joint);
    // Each course runs out independently into an inclined split plane.
    // Pinch both ends onto that plane without changing the common rim or toe.
    let seam = value_noise(p.x * 0.24, p.z * 0.24, 913);
    let high = ((seam - 0.48) * 4.5).clamp(0.0, 1.0);
    let low = ((0.51 - seam) * 4.5).clamp(0.0, 1.0);
    let upper = rise * (0.09 + 0.42 * block);
    let lower = rise * (0.55 + 0.32 * joint);
    let at = |drop: f32, out: f32| {
        let pos = p + toward * (width * out) + Vector3::DOWN * drop;
        (pos, h - Vector2::splat(drop))
    };
    let toe = 0.77 + 0.18 * joint;
    let split = |drop: f32, step: f32, strength: f32| {
        let slope = toe * drop / rise.max(0.001);
        at(drop, slope + strength * (step - slope))
    };
    [
        at(0.0, 0.0),
        split(upper, 0.10 * joint, high),
        split(upper + 0.035 * rise, 0.28 + 0.17 * block, high),
        split(lower, 0.32 + 0.12 * joint, low),
        split(lower + 0.04 * rise, 0.63 + 0.18 * joint, low),
        at(rise, toe),
        at(rise + 0.55, 1.0),
    ]
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Local, immutable construction geometry. All mesh reads and raster work run on a worker.

use super::plan::{self, Plan};
use crate::assets::MeshPart;
use crate::assets::authoring::glb_bounds::glb_triangles;
use crate::assets::outline::{Grid, simplify};
use crate::simulation::buildings::allocator::LotRect;
use glam::{Mat4, Quat, Vec2, Vec3, Vec3Swizzles, Vec4Swizzles};
use std::collections::BTreeSet;
use std::path::Path;

pub(super) const CELL: f32 = 0.25;
const MIN_CELLS: usize = 192; // 12 square metres

#[derive(Default)]
pub(super) struct Lift {
    pub posts: Vec<Mat4>,
    pub rails: Vec<Mat4>,
    pub decks: Vec<Mat4>,
    pub sheets: Vec<Mat4>,
    /// Where one can walk to and fro on the deck.
    pub lane: Option<[Vec2; 2]>,
}

pub(super) struct Floor {
    pub slab: Vec<Mat4>,
    pub band: Vec<Mat4>,
}

pub(super) struct Model {
    pub top: f32,
    pub timber: bool,
    pub bars: Vec<Mat4>,
    pub floors: Vec<Floor>,
    pub lifts: Vec<Lift>,
    /// What stands about on the plot.
    pub plan: Plan,
    /// The middle of the building on the ground.
    pub middle: Vec2,
}

impl Model {
    /// How many lifts of the scaffold stand at progress `p`, the walls being `cut` high.
    pub fn shown_lifts(&self, p: f32, cut: f32) -> usize {
        if p <= 0.12 {
            return 0;
        }
        let limit = (cut + 1.6).min((self.top + 2.0) * ((0.90 - p) / 0.10).clamp(0.0, 1.0));
        self.lifts.len().min(((limit - 0.3) / 2.0).ceil().max(0.0) as usize)
    }
}

pub(super) fn box_at(center: Vec2, y: f32, size: Vec3) -> Mat4 {
    Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, Vec3::new(center.x, y, center.y))
}

fn beam(a: Vec2, b: Vec2, y: f32, rise: f32, height: f32, width: f32) -> Mat4 {
    let d = b - a;
    let c = (a + b) * 0.5;
    Mat4::from_scale_rotation_translation(
        Vec3::new(d.length().hypot(rise), height, width),
        Quat::from_rotation_y(-d.y.atan2(d.x)) * Quat::from_rotation_z(rise.atan2(d.length())),
        Vec3::new(c.x, y + rise * 0.5, c.y),
    )
}

fn count(mask: &[bool]) -> usize {
    mask.iter().filter(|&&v| v).count()
}

pub(super) struct Raster {
    pub grid: Grid,
    triangles: Vec<[Vec3; 3]>,
}

impl Raster {
    pub fn at(&self, p: Vec2) -> Option<usize> {
        let q = ((p - Vec2::from(self.grid.origin)) / CELL).floor();
        self.grid.at(q.x as i32, q.y as i32)
    }

    pub fn point(&self, x: i32, z: i32) -> Vec2 {
        Vec2::from(self.grid.origin) + Vec2::new(x as f32, z as f32) * CELL
    }

    // Separable square dilation or erosion, with six metres of empty border.
    pub fn morph(&self, mut mask: Vec<bool>, radius: usize, grow: bool) -> Vec<bool> {
        let mut scratch = vec![false; mask.len()];
        for stride in [1, self.grid.nx as usize] {
            for _ in 0..radius {
                for i in stride..mask.len() - stride {
                    scratch[i] = if grow {
                        mask[i - stride] || mask[i] || mask[i + stride]
                    } else {
                        mask[i - stride] && mask[i] && mask[i + stride]
                    };
                }
                std::mem::swap(&mut mask, &mut scratch);
            }
        }
        mask
    }

    fn section(&self, y: f32) -> Vec<bool> {
        let y = y + 0.0001;
        let mut wall = vec![false; self.grid.cells()];
        for &[a, b, c] in &self.triangles {
            let mut first: Option<Vec2> = None;
            for (p, q) in [(a, b), (b, c), (c, a)] {
                if (p.y < y) == (q.y < y) {
                    continue;
                }
                let end = p.lerp(q, (y - p.y) / (q.y - p.y)).xz();
                if let Some(start) = first {
                    let n = (start.distance(end) / 0.1).ceil().clamp(1.0, 10000.0) as usize;
                    for k in 0..=n {
                        if let Some(i) = self.at(start.lerp(end, k as f32 / n as f32)) {
                            wall[i] = true;
                        }
                    }
                    break;
                }
                first = Some(end);
            }
        }
        let open = self.morph(wall, 1, true).into_iter().map(|v| !v).collect::<Vec<_>>();
        let mut filled = self.grid.flood(&open, [(0, 0)]);
        filled.iter_mut().for_each(|v| *v = !*v);
        self.morph(self.morph(filled, 4, false), 3, true)
    }

    fn edges(&self, mask: &[bool], mut emit: impl FnMut(Vec2, Vec2)) {
        for ring in self.grid.loops(mask) {
            let points: Vec<_> = ring.iter().map(|&(x, z)| self.point(x, z).to_array()).collect();
            let thin = simplify(&points, 0.3);
            for i in 0..thin.len() {
                let a = Vec2::from(thin[i]);
                let b = Vec2::from(thin[(i + 1) % thin.len()]);
                if a.distance(b) >= 0.3 {
                    emit(a, b);
                }
            }
        }
    }

    // Merge identical horizontal runs on successive rows. A rectangular slab is one box.
    fn boxes(&self, mask: &[bool], y: f32, height: f32) -> Vec<Mat4> {
        let mut out = Vec::new();
        let mut active: Vec<(i32, i32, i32)> = Vec::new();
        for z in 0..=self.grid.nz {
            let mut x = 0;
            let mut next = Vec::new();
            while x < self.grid.nx {
                let start = x;
                while self.grid.at(x, z).is_some_and(|i| mask[i]) {
                    x += 1;
                }
                if start != x {
                    let from = active.iter().position(|&(l, r, _)| l == start && r == x)
                        .map_or(z, |i| active.swap_remove(i).2);
                    next.push((start, x, from));
                }
                x += 1;
            }
            for (l, r, from) in active.drain(..) {
                let a = self.point(l, from);
                let b = self.point(r, z);
                out.push(box_at((a + b) * 0.5, y, Vec3::new(b.x - a.x, height, b.y - a.y)));
            }
            active = next;
        }
        out
    }

    fn lift(&self, body: &[bool], level: usize, timber: bool) -> Lift {
        let outer = self.morph(body.to_vec(), 5, true);
        let inner = self.morph(body.to_vec(), 1, true);
        let ring: Vec<_> = outer.iter().zip(&inner).map(|(&a, &b)| a && !b).collect();
        let y = level as f32 * 2.0;
        let mut lift = Lift {
            decks: self.boxes(&ring, y + 1.97, 0.06),
            ..Lift::default()
        };
        let mut seen = BTreeSet::new();
        let thick = if timber { 0.09 } else { 0.06 };
        let mut longest = 0.0;
        self.edges(&outer, |a, b| {
            let length = a.distance(b);
            let inward = (b - a).normalize().perp();
            let bays = (length / 2.5).round().max(1.0) as usize;
            let d = (b - a) / bays as f32;
            for i in 0..=bays {
                for offset in [0.0, 1.0] {
                    let p = a + d * i as f32 + inward * offset;
                    let key = (p * 10.0).round().as_ivec2().to_array();
                    if self.at(p).is_some_and(|j| !body[j]) && seen.insert(key) {
                        lift.posts.push(box_at(p, y + 1.0, Vec3::new(thick, 2.0, thick)));
                    }
                }
            }
            let w = thick * 0.7;
            for h in [0.0, 0.5, 1.0] {
                lift.rails.push(beam(a, b, y + h, 0.0, w, w));
            }
            if length > 4.0 && level.is_multiple_of(2) {
                lift.rails.push(beam(a, a + d, y, 2.0, w, w));
            }
            // The street sees the front best.
            let worth = length * if inward.y < -0.5 { 2.0 } else { 1.0 };
            if length > 5.0 && worth > longest {
                longest = worth;
                let end = d.normalize() * 1.3;
                lift.lane = Some([a + end + inward * 0.5, b - end + inward * 0.5]);
            }
            let shift = inward * 0.08;
            lift.sheets.push(beam(a + shift, b + shift, y + 1.0, 0.0, 2.0, 0.012));
        });
        lift
    }
}

/// Slices the building of `parts`, whose front is `front`, on `lot`. All of it is in the lot's frame,
/// the street towards +Z.
pub(super) fn build(dir: &Path, parts: &[MeshPart], front: [f32; 3], lot: LotRect) -> Model {
    let turned = Mat4::from_rotation_y(-front[0].atan2(front[2]));
    let mut triangles = Vec::new();
    let mut rings = Vec::new();
    let mut top = 0.0_f32;
    let mut min = Vec2::from(lot.min);
    let mut max = Vec2::from(lot.max);
    for part in parts {
        if part.imported_bounds.is_some() && crate::assets::asset::structure_footprint(part).is_none() {
            continue;
        }
        let transform = turned * part.local_transform();
        if let Some([_, high]) = part.imported_bounds {
            top = top.max(transform.transform_point3(high.into()).y);
        }
        for ring in &part.footprint {
            rings.push(ring.iter().map(|&[x, z]| {
                let p = transform.transform_point3(Vec3::new(x, 0.0, z));
                godot::prelude::Vector2::new(p.x, p.z)
            }).collect::<Vec<_>>());
        }
        let Some(lod) = part.lods.first() else { continue };
        if let Ok(mesh) = glb_triangles(&dir.join(&lod.file)) {
            for triangle in mesh {
                triangles.push(triangle.map(|v| {
                    let p = transform.transform_point3(v.into());
                    min = min.min(p.xz());
                    max = max.max(p.xz());
                    top = top.max(p.y);
                    p
                }));
            }
        }
    }
    if top <= 0.0 {
        top = 3.0;
    }
    // Bound scratch and lift count even for malformed mod geometry.
    let size = ((max - min) / CELL).ceil().min(Vec2::splat(2000.0));
    let raster = Raster {
        grid: Grid {
            nx: size.x as i32 + 48,
            nz: size.y as i32 + 48,
            origin: (min - Vec2::splat(6.0)).to_array(),
        },
        triangles,
    };
    let mut base = raster.section(1.0);
    let fallback = count(&base) < MIN_CELLS;
    if fallback {
        crate::debug_log!("init", "construction {}: using {}", dir.display(),
            if rings.is_empty() { "80% lot" } else { "footprint" });
        let center = Vec2::from(lot.centre());
        let half = Vec2::from(lot.size()) * 0.4;
        for z in 0..raster.grid.nz {
            for x in 0..raster.grid.nx {
                let p = raster.point(x, z) + Vec2::splat(CELL * 0.5);
                base[(z * raster.grid.nx + x) as usize] = if rings.is_empty() {
                    (p - center).abs().cmple(half).all()
                } else {
                    rings.iter().any(|ring| crate::utils::point_in_polygon(
                        godot::prelude::Vector2::new(p.x, p.y), ring))
                };
            }
        }
    }
    let section = |y| if fallback { base.clone() } else { raster.section(y) };
    let timber = top < 11.0 && count(&base) < 3200;
    let mut bars = Vec::new();
    raster.edges(&raster.morph(base.clone(), 1, false), |a, b| {
        let n = (a.distance(b) / 1.2).ceil() as usize;
        for i in 0..n {
            bars.push(box_at(a.lerp(b, i as f32 / n as f32), 0.7, Vec3::new(0.04, 0.8, 0.04)));
        }
    });
    let height = top.min(512.0);
    let mut floors = Vec::new();
    for i in 0..(height / 3.0).ceil() as usize {
        let y = i as f32 * 3.0;
        let mask = if i == 0 { base.clone() } else { section(y + 0.15) };
        let inset = raster.morph(mask, 1, false);
        let core = raster.morph(inset.clone(), 1, false);
        let edge: Vec<_> = inset.iter().zip(core).map(|(&a, b)| a && !b).collect();
        floors.push(Floor {
            slab: raster.boxes(&inset, y + 0.1, 0.2),
            band: raster.boxes(&edge, y, 1.0),
        });
    }
    let mut lifts = Vec::new();
    let mut union = vec![false; base.len()];
    for level in (0..(height / 2.0).ceil() as usize).rev() {
        let y = level as f32 * 2.0;
        let low = section(y + 0.4);
        let high = section(y + 1.6);
        if count(&high) * 10 >= count(&low) * 9 && count(&section(y + 1.0)) >= MIN_CELLS {
            for h in [0.2, 0.7, 1.2, 1.7] {
                for (u, v) in union.iter_mut().zip(section(y + h)) {
                    *u |= v;
                }
            }
        }
        if union.contains(&true) {
            let body = raster.morph(raster.morph(union.clone(), 5, true), 5, false);
            let lift = raster.lift(&body, level, timber);
            #[cfg(test)]
            for post in &lift.posts {
                assert!(!union[raster.at(post.w_axis.truncate().xz()).unwrap()]);
            }
            lifts.push(lift);
        }
    }
    lifts.reverse();
    // Nobody walks through the posts that stand on their deck.
    for level in 0..lifts.len() {
        let posts = lifts.get(level + 1).map_or(&[][..], |above: &Lift| &above.posts);
        let is_free = lifts[level].lane.is_some_and(|[a, b]| posts.iter().all(|post| {
            let p = post.w_axis.xz();
            let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            p.distance(a.lerp(b, t)) > 0.36
        }));
        if !is_free {
            lifts[level].lane = None;
        }
    }
    for (v, &on_ground) in union.iter_mut().zip(&base) {
        *v |= on_ground;
    }
    let (mut sum, mut cells) = (Vec2::ZERO, 0.0_f32);
    for z in 0..raster.grid.nz {
        for x in 0..raster.grid.nx {
            if union[(z * raster.grid.nx + x) as usize] {
                sum += raster.point(x, z);
                cells += 1.0;
            }
        }
    }
    let plan = plan::plan(&raster, &union, lot, top);
    #[cfg(test)]
    plan::check(&raster, &union, lot, &plan);
    Model { top, timber, bars, floors, lifts, plan, middle: sum / cells.max(1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::AssetManifest;
    use crate::assets::authoring::glb_bounds::glb_bounds;
    use rayon::prelude::*;

    #[test]
    fn bundled_buildings_have_finite_sections_and_clear_posts() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot");
        let mut dirs = Vec::new();
        for folder in ["bootstrap/mods", "tests/mods"] {
            for pack in std::fs::read_dir(root.join(folder)).unwrap().flatten() {
                let Ok(assets) = std::fs::read_dir(pack.path().join("assets")) else { continue };
                for dir in assets.flatten() {
                    if dir.file_name().to_string_lossy().starts_with("building.") {
                        dirs.push(dir.path());
                    }
                }
            }
        }
        assert!(dirs.len() >= 16);
        dirs.par_iter().for_each(|dir| {
            let text = std::fs::read_to_string(dir.join("asset.toml")).unwrap();
            let mut manifest = AssetManifest::from_str(&text).unwrap();
            let front = manifest.building_frontage_forward();
            let data = manifest.building.unwrap();
            let lot = LotRect::centred([data.lot_width_cells, data.lot_depth_cells], 10.0);
            for part in &mut manifest.mesh_parts {
                part.imported_bounds = Some(glb_bounds(&dir.join(&part.lods[0].file)).unwrap());
            }
            let model = build(dir, &manifest.mesh_parts, front, lot);
            assert!(model.top.is_finite() && !model.floors[0].slab.is_empty(), "{dir:?}");
            if text.contains("lahikauppa_corner") {
                assert!(model.lifts.iter().flat_map(|l| &l.rails)
                    .any(|m| m.x_axis.x.abs() > 2.0 && m.x_axis.z.abs() > 2.0));
            }
        });
    }
}

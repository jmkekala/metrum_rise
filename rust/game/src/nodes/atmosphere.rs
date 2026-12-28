// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixed sea-level Hillaire atmosphere for the renderer. Distances in km.
//! Adapted from Epic's RenderSkyRayMarching.hlsl (MIT notice in CREDITS.md).

use glam::Vec3;
use godot::prelude::*;
use rayon::prelude::*;
use std::f32::consts::PI;
use std::sync::LazyLock;

const R: f32 = 6360.;
const TOP: f32 = 100.;
const W: usize = 32;
const H: usize = 24;
const N: usize = 128;
const M: usize = 48;

struct Table(Vec<Vec3>);

// Both tables concentrate samples near the ground and grazing incidence.
impl Table {
    fn bake(f: impl Fn(f32, f32) -> Vec3 + Sync) -> Self {
        Self(crate::thread_pools::install(|| {
            (0..M * N)
                .into_par_iter()
                .map(|i| {
                    let u = (i % N) as f32 / (N - 1) as f32;
                    let v = (i / N) as f32 / (M - 1) as f32;
                    f(TOP * v * v, 1.25 * u * u - 0.25)
                })
                .collect()
        }))
    }

    fn get(&self, h: f32, mu: f32) -> Vec3 {
        let x = ((mu + 0.25) * 0.8).clamp(0., 1.).sqrt() * (N - 1) as f32;
        let y = (h / TOP).clamp(0., 1.).sqrt() * (M - 1) as f32;
        let a = (x as usize).min(N - 2);
        let b = (y as usize).min(M - 2);
        let row = |j| {
            let i: usize = j * N + a;
            self.0[i].lerp(self.0[i + 1], x - a as f32)
        };
        row(b).lerp(row(b + 1), y - b as f32)
    }
}

fn medium(h: f32) -> (Vec3, Vec3, Vec3) {
    let ray = Vec3::new(0.005802, 0.013558, 0.0331) * (-h / 8.).exp();
    let mie = Vec3::splat(0.003996 * (-h / 1.2).exp());
    let ozone = Vec3::new(0.00065, 0.001881, 0.000085) * (1. - (h - 25.).abs() / 15.).max(0.);
    (ray, mie, ray + mie * 1.11 + ozone)
}

fn boundary(h: f32, mu: f32) -> (f32, bool) {
    let p = (R + h) * mu;
    let d = p * p - h * (2. * R + h);
    if p < 0. && d >= 0. {
        (-p - d.sqrt(), true)
    } else {
        ((d + TOP * (2. * R + TOP)).max(0.).sqrt() - p, false)
    }
}

fn height(h: f32, mu: f32, t: f32) -> f32 {
    ((R + h) * (R + h) + t * (t + 2. * (R + h) * mu))
        .sqrt()
        .max(R)
        - R
}

static TRANSMISSION: LazyLock<Table> = LazyLock::new(|| {
    Table::bake(|h, mu| {
        let (end, blocked) = boundary(h, mu);
        if blocked {
            return Vec3::ZERO;
        }
        let mut depth = Vec3::ZERO;
        for i in 0..48 {
            let t = (i as f32 + 0.5) / 48.;
            depth += medium(height(h, mu, end * t * t)).2 * (2. * end * t / 48.);
        }
        (-depth).exp()
    })
});

// Integrate a constant source over each segment with Beer attenuation.
// In the isotropic pass also integrate the response to unit incident radiance.
fn trace(h: f32, mu: f32, sun: f32, cosine: f32, multiple: Option<&Table>) -> (Vec3, Vec3) {
    let (end, ground) = boundary(h, mu);
    let mut through = Vec3::ONE;
    let mut light = Vec3::ZERO;
    let mut response = Vec3::ZERO;
    let iso = 0.25 / PI;
    let (pr, pm) = if multiple.is_some() {
        let g = 0.8;
        (
            iso * 0.75 * (1. + cosine * cosine),
            iso * (1. - g * g) / (1. + g * g - 2. * g * cosine).max(0.04).powf(1.5),
        )
    } else {
        (iso, iso)
    };
    let mut start = 0.;
    let local_sun = |t, z| ((R + h) * sun + t * cosine) / (R + z);
    for i in 1..=24 {
        let next = end * (i as f32 / 24.).powi(2);
        let t = (start + next) * 0.5;
        let z = height(h, mu, t);
        let s = local_sun(t, z);
        let (ray, mie, ext) = medium(z);
        let tr = (-ext * (next - start)).exp();
        let weight = through * (Vec3::ONE - tr) / ext.max(Vec3::splat(1e-12));
        let direct = TRANSMISSION.get(z, s) * (ray * pr + mie * pm);
        let diffuse = multiple.map_or(Vec3::ZERO, |m| m.get(z, s));
        light += weight * (direct + diffuse * (ray + mie));
        response += weight * (ray + mie);
        through *= tr;
        start = next;
    }
    if ground {
        let s = local_sun(end, 0.);
        light += through * TRANSMISSION.get(0., s) * (0.15 * s.max(0.) / PI);
    }
    (light, response)
}

static MULTIPLE: LazyLock<Table> = LazyLock::new(|| {
    LazyLock::force(&TRANSMISSION);
    Table::bake(|h, sun| {
        let mut light = Vec3::ZERO;
        let mut response = Vec3::ZERO;
        for i in 0..32 {
            let mu = (i as f32 + 0.5) / 16. - 1.;
            let c =
                mu * sun + ((1. - sun * sun) * (1. - mu * mu)).sqrt() * (i as f32 * 2.399963).cos();
            let (l, r) = trace(h, mu, sun, c, None);
            light += l;
            response += r;
        }
        light / (Vec3::splat(32.) - response)
    })
});

struct Slice {
    view: [Vec3; W * H],
    ambient: Vec3,
    horizon: Vec3,
}

// Tabulate a denser solar arc around twilight. Each slice spans half the
// dome by symmetry. Horizontal irradiance uses cos(theta) dOmega.
fn bake(deg: f32) -> Slice {
    let sun = deg.to_radians().sin();
    let mut view = [Vec3::ZERO; W * H];
    let mut ambient = Vec3::ZERO;
    let mut horizon = Vec3::ZERO;
    let mut total = 0.;
    for y in 0..H {
        let mu = (y as f32 / (H - 1) as f32).powi(2);
        for x in 0..W {
            let az = PI * x as f32 / (W - 1) as f32;
            let c = mu * sun + ((1. - mu * mu) * (1. - sun * sun)).sqrt() * az.cos();
            let l = trace(0., mu, sun, c, Some(&MULTIPLE)).0;
            view[y * W + x] = l;
            let w = if x == 0 || x == W - 1 { 0.5 } else { 1. };
            if y == 0 {
                horizon += l * w;
            }
            let weight = w * mu * mu.sqrt() * if y == H - 1 { 0.5 } else { 1. };
            ambient += l * weight;
            total += weight;
        }
    }
    Slice {
        view,
        ambient: ambient / total,
        horizon: horizon / (W - 1) as f32,
    }
}

static SKY: LazyLock<Vec<Slice>> = LazyLock::new(|| {
    LazyLock::force(&MULTIPLE);
    crate::thread_pools::install(|| {
        (0..=172)
            .into_par_iter()
            .map(|i| {
                bake(if i <= 112 {
                    i as f32 * 0.25 - 16.
                } else {
                    i as f32 - 100.
                })
            })
            .collect()
    })
});

fn coordinate(deg: f32) -> f32 {
    if deg < 12. {
        (deg + 16.) * 4.
    } else {
        deg + 100.
    }
    .clamp(0., 172.)
}

fn sample(deg: f32, field: impl Fn(&Slice) -> Vec3) -> Vec3 {
    let t = coordinate(deg);
    let i = (t as usize).min(171);
    field(&SKY[i]).lerp(field(&SKY[i + 1]), t - i as f32)
}

fn color(v: Vec3) -> Color {
    Color::from_rgb(v.x, v.y, v.z)
}

/// Shared linear-light lookups for the day cycle and the gated sky texture.
#[derive(GodotClass)]
#[class(init,base=RefCounted)]
pub struct SkyAtmosphere;

#[godot_api]
impl SkyAtmosphere {
    #[func]
    fn direct(&self, deg: f32) -> Color {
        color(TRANSMISSION.get(0., deg.max(0.).to_radians().sin()))
    }
    #[func]
    fn ambient(&self, deg: f32) -> Color {
        color(sample(deg, |s| s.ambient))
    }
    #[func]
    fn horizon(&self, deg: f32) -> Color {
        color(sample(deg, |s| s.horizon))
    }
    #[func]
    fn zenith(&self, deg: f32) -> Color {
        color(sample(deg, |s| s.view[W * (H - 1)]))
    }
    #[func]
    fn slice_coordinate(&self, deg: f32) -> f32 {
        coordinate(deg)
    }

    // One immutable RGB32F atlas shared by all skies. Interpolation stays
    // on the GPU so even a fast clock never allocates a new image.
    #[func]
    fn atlas(&self) -> PackedByteArray {
        let mut bytes = PackedByteArray::new();
        bytes.resize(SKY.len() * W * H * 12);
        let pixels = bytes.as_mut_slice();
        crate::thread_pools::install(|| {
            pixels
                .par_chunks_mut(W * H * 12)
                .zip(SKY.par_iter())
                .for_each(|(row, slice)| {
                    for (pixel, v) in row.as_chunks_mut::<12>().0.iter_mut().zip(&slice.view) {
                        for (dst, c) in pixel.as_chunks_mut::<4>().0.iter_mut().zip(v.to_array()) {
                            *dst = c.to_ne_bytes();
                        }
                    }
                })
        });
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optical_depth_and_sky_are_bounded() {
        let grazing = TRANSMISSION.get(0., 0.);
        let overhead = TRANSMISSION.get(0., 1.);
        assert!(overhead.cmple(Vec3::ONE).all() && overhead.cmpgt(grazing).all());
        assert!(grazing.x > grazing.z);
        for slice in SKY.iter() {
            assert!(
                slice
                    .view
                    .iter()
                    .all(|v| v.is_finite() && v.min_element() >= 0.)
            );
        }
        let noon = sample(50., |s| s.ambient);
        assert!(noon.z > noon.x && noon.cmpgt(sample(-5., |s| s.ambient)).all());
    }
}

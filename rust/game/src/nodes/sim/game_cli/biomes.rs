// SPDX-License-Identifier: GPL-3.0-or-later

//! `biomes WORLD`: a world definition's biome map as a new game resolves it (`VEG-53`): a row
//! per class with its samples, share and authored samples (from the world definition's open
//! data), and with `--png FILE` the map drawn in the terrain debug view's colours, shaded by the
//! terrain, one pixel per `--step` samples, north up. For checking the map against the real one
//! without launching the game.
//!
//! `--layer plants` draws the shore's water plants instead (`VEG-47`): water shaded by depth
//! (pale under 2 m), reed beds dark olive and lily pads bright green by density, land in its
//! biome colour dimmed; its summary counts the samples with each. `--layer exposure` draws the
//! water's exposure that the plants read, black a closed pond to white open water, and its
//! summary counts the water samples within 150 m of a shore by exposure tenth. `--layer bedrock`
//! draws the exposed bedrock (`VEG-48`) as granite grey over the biome colours by its share, and
//! its summary gives the exposed area per class (the bytes' sum, in square metres) and its share
//! of the class's ground, the largest
//! byte and the bytes' hash, over the crop if one is given, else the whole map. `--crop MINX,MINZ,MAXX,MAXZ` (world metres) draws only that rectangle.

use super::output::{answer, sha256};
use super::packs::guard_path;
use super::{Args, Outcome};
use crate::assets::cli::raster::rgb_png;
use crate::nodes::sim::core::SimCore;
use crate::simulation::biome::{BIOME_COUNT, BIOME_DEBUG_RGB, Biome};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::vegetation::VegetationConfig;
use crate::simulation::water::WaterSystem;
use crate::simulation::water::plants::{block_side, build_block};
use rayon::prelude::*;
use serde_json::json;
use std::path::Path;

/// Runs `biomes WORLD [--png FILE] [--step N] [--layer biomes|plants|exposure|bedrock]
/// [--crop MINX,MINZ,MAXX,MAXZ]`.
pub(super) fn command(args: &Args) -> Outcome<(String, i32)> {
    args.known(&["--png", "--step", "--rows", "--where", "--layer", "--crop"])?;
    let plants = match args.value("--layer") {
        None | Some("biomes" | "bedrock") => false,
        Some("plants" | "exposure") => true,
        Some(other) => {
            return Err(format!(
                "--layer expects biomes, plants, exposure or bedrock, not '{other}'"
            )
            .into());
        }
    };
    let bedrock_layer = args.value("--layer") == Some("bedrock");
    let exposure_layer = args.value("--layer") == Some("exposure");
    let crop = args.value("--crop").map(parse_crop).transpose()?;
    let world = Path::new(args.positional(1, "world definition (.sqlite)")?);
    guard_path(world)?;
    let step = match args.value("--step") {
        Some(n) => n
            .parse::<usize>()
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| format!("--step expects a whole number of samples, not '{n}'"))?,
        None => 1,
    };
    let text = world.to_str().ok_or("a world path must be UTF-8")?;
    let mut core = SimCore::new(WorldConfig::default());
    core.load_world_definition_internal(text, VegetationConfig::default())
        .map_err(|e| format!("{}: {e}", world.display()))?;
    let map = &core.biome_map;
    let (width, height) = map.grid_dimensions();
    let classes = map.clone_dense();
    let authored = core.authored_biomes.clone_dense();
    let mut resolved = [0usize; BIOME_COUNT];
    let mut from_data = [0usize; BIOME_COUNT];
    for (&class, &source) in classes.iter().zip(&authored) {
        resolved[usize::from(class)] += 1;
        if source == class {
            from_data[usize::from(class)] += 1;
        }
    }
    let total = classes.len().max(1);
    let rows: Vec<_> = Biome::ALL
        .iter()
        .map(|&biome| {
            let id = biome as usize;
            json!({"id": id, "biome": biome.name(), "samples": resolved[id],
                "share": resolved[id] as f64 / total as f64, "from_data": from_data[id]})
        })
        .collect();
    let mut summary = json!({"world": world.display().to_string(), "width": width, "height": height,
        "cell_m": map.cell_m(), "samples": classes.len(),
        "from_data": from_data.iter().sum::<usize>(), "classes_sha256": sha256(&classes)});
    let field = plants.then(|| water_plant_field(&core.watermap));
    if let Some((reed, lily, exposure)) = &field {
        if exposure_layer {
            summary["shore_exposure_tenths"] = json!(exposure_tenths(&core.watermap, exposure));
        }
        summary["reed_samples"] = json!(reed.iter().filter(|&&r| r > 0).count());
        summary["lily_samples"] = json!(lily.iter().filter(|&&l| l > 0).count());
        summary["plants_sha256"] = json!(sha256(&[reed.as_slice(), lily.as_slice()].concat()));
    }
    let bedrock: Option<Vec<u8>> = bedrock_layer.then(|| {
        (0..height)
            .flat_map(|z| (0..width).map(move |x| (x, z)))
            .map(|(x, z)| map.exposure_byte(x, z))
            .collect()
    });
    if let Some(bytes) = &bedrock {
        let (x0, x1, z0, z1) = sample_window(&core, crop);
        let area = f64::from(map.cell_m()).powi(2) / 255.0;
        let mut by_class = [0u64; BIOME_COUNT];
        let mut samples = [0u64; BIOME_COUNT];
        let (mut exposed, mut largest) = (0usize, 0u8);
        for z in z0..z1 {
            for x in x0..x1 {
                let (class, byte) = (classes[z * width + x], bytes[z * width + x]);
                by_class[usize::from(class)] += u64::from(byte);
                samples[usize::from(class)] += 1;
                exposed += usize::from(byte > 0);
                largest = largest.max(byte);
            }
        }
        summary["bedrock_m2"] = json!(by_class.iter().sum::<u64>() as f64 * area);
        summary["bedrock_samples"] = json!(exposed);
        summary["bedrock_max"] = json!(largest);
        summary["bedrock_m2_by_class"] = json!(
            Biome::ALL
                .iter()
                .map(|&b| (
                    b.name().to_owned(),
                    json!(by_class[b as usize] as f64 * area)
                ))
                .collect::<serde_json::Map<_, _>>()
        );
        summary["bedrock_share_by_class"] = json!(
            Biome::ALL
                .iter()
                .filter(|&&b| samples[b as usize] > 0)
                .map(|&b| {
                    let share = by_class[b as usize] as f64 / (255 * samples[b as usize]) as f64;
                    (b.name().to_owned(), json!(share))
                })
                .collect::<serde_json::Map<_, _>>()
        );
        summary["bedrock_sha256"] = json!(sha256(bytes));
    }
    if let Some(png) = args.value("--png") {
        guard_path(Path::new(png))?;
        let window = sample_window(&core, crop);
        let layer = field
            .as_ref()
            .map(|(reed, lily, exposure)| {
                if exposure_layer {
                    Layer::Exposure(exposure)
                } else {
                    Layer::Plants(reed, lily)
                }
            })
            .or(bedrock.as_deref().map(Layer::Bedrock));
        let (image_w, image_h, pixels) = draw(&core, step, window, layer);
        let bytes = rgb_png(image_w, image_h, &pixels)?;
        std::fs::write(png, bytes).map_err(|e| format!("{png}: {e}"))?;
        summary["png"] = json!({"path": png, "width": image_w, "height": image_h, "step": step});
    }
    Ok((
        answer(args, &rows, &summary, &["biome", "samples", "share"])?,
        0,
    ))
}

// `MINX,MINZ,MAXX,MAXZ` in world metres, min below max.
fn parse_crop(text: &str) -> Outcome<[f32; 4]> {
    let values: Vec<f32> = text
        .split(',')
        .map(|v| v.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(|_| format!("--crop expects MINX,MINZ,MAXX,MAXZ in metres, not '{text}'"))?;
    match values[..] {
        [x0, z0, x1, z1] if x0 < x1 && z0 < z1 => Ok([x0, z0, x1, z1]),
        _ => Err(
            format!("--crop expects MINX,MINZ,MAXX,MAXZ with min below max, not '{text}'").into(),
        ),
    }
}

// The samples to draw, `x0..x1, z0..z1`: the crop's, clamped to the map, else all of them.
fn sample_window(core: &SimCore, crop: Option<[f32; 4]>) -> (usize, usize, usize, usize) {
    let map = &core.biome_map;
    let (width, height) = map.grid_dimensions();
    let Some([min_x, min_z, max_x, max_z]) = crop else {
        return (0, width, 0, height);
    };
    let (origin_x, origin_z) = map.origin();
    let cell = map.cell_m();
    let index = |v: f32, origin: f32, count: usize| {
        (((v - origin) / cell).round().max(0.0) as usize).min(count)
    };
    let (x0, x1) = (index(min_x, origin_x, width), index(max_x, origin_x, width));
    let (z0, z1) = (
        index(min_z, origin_z, height),
        index(max_z, origin_z, height),
    );
    (
        x0,
        x1.max(x0 + 1).min(width),
        z0,
        z1.max(z0 + 1).min(height),
    )
}

// The whole world's water plant field, row-major per sample (`reed`, `lily`, `exposure`), its
// blocks built in parallel. O(blocks x block cost); blocks with no water cost their copy only.
fn water_plant_field(water: &WaterSystem) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let (width, height) = (water.width, water.height);
    let block = block_side(water);
    let (cols, rows) = (width.div_ceil(block), height.div_ceil(block));
    let blocks: Vec<_> = crate::thread_pools::install(|| {
        (0..cols * rows)
            .into_par_iter()
            .map(|at| build_block(water, at % cols, at / cols))
            .collect()
    });
    let mut reed = vec![0u8; width * height];
    let mut lily = vec![0u8; width * height];
    let mut exposure = vec![0u8; width * height];
    for (at, built) in blocks.iter().enumerate() {
        let (x0, z0) = (at % cols * block, at / cols * block);
        for j in 0..built.height {
            let row = (z0 + j) * width + x0;
            reed[row..row + built.width]
                .copy_from_slice(&built.reed[j * built.width..][..built.width]);
            lily[row..row + built.width]
                .copy_from_slice(&built.lily[j * built.width..][..built.width]);
            exposure[row..row + built.width]
                .copy_from_slice(&built.exposure[j * built.width..][..built.width]);
        }
    }
    (reed, lily, exposure)
}

// Water samples within 150 m (19 samples on 8 m) of a land sample along a row or column, by
// exposure tenth: what share of the shore water is how sheltered. O(samples x 38).
fn exposure_tenths(water: &WaterSystem, exposure: &[u8]) -> [usize; 10] {
    let (width, height) = (water.width, water.height);
    let reach = 19usize;
    let land = |x: usize, z: usize| exposure[z * width + x] == 0;
    let mut tenths = [0usize; 10];
    for z in 0..height {
        for x in 0..width {
            let e = exposure[z * width + x];
            if e == 0 {
                continue;
            }
            let near = (x.saturating_sub(reach)..=(x + reach).min(width - 1)).any(|x| land(x, z))
                || (z.saturating_sub(reach)..=(z + reach).min(height - 1)).any(|z| land(x, z));
            if near {
                tenths[(usize::from(e - 1) * 10 / 255).min(9)] += 1;
            }
        }
    }
    tenths
}

// What the image draws over the biome colours.
enum Layer<'a> {
    Plants(&'a [u8], &'a [u8]),
    Exposure(&'a [u8]),
    Bedrock(&'a [u8]),
}

// The plants layer's colour of one sample over its biome colour `rgb`: land dimmed; water blue,
// paler under 2 m; then reeds dark olive and lilies bright green by density.
fn plant_rgb(rgb: [u8; 3], depth: f32, reed: u8, lily: u8) -> [f32; 3] {
    const DEEP: [f32; 3] = [20.0, 40.0, 110.0];
    const SHALLOW: [f32; 3] = [120.0, 170.0, 200.0];
    const REED: [f32; 3] = [70.0, 78.0, 28.0];
    const LILY: [f32; 3] = [140.0, 215.0, 60.0];
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
    if depth <= 0.001 {
        return rgb.map(|c| f32::from(c) * 0.6);
    }
    let water = mix(SHALLOW, DEEP, (depth / 2.0).clamp(0.0, 1.0));
    let with_reed = mix(water, REED, f32::from(reed) / 255.0);
    mix(with_reed, LILY, f32::from(lily) / 255.0)
}

// Every `step`-th sample of the window's class colour (or, with `field`, its water plants),
// lit by the terrain from the north-west. Row 0 is the window's north edge (-Z), as the map is
// read.
fn draw(
    core: &SimCore,
    step: usize,
    (x0, x1, z0, z1): (usize, usize, usize, usize),
    layer: Option<Layer<'_>>,
) -> (usize, usize, Vec<u8>) {
    let map = &core.biome_map;
    let (width, height) = map.grid_dimensions();
    let cell = map.cell_m();
    let terrain = &core.heightmap;
    let depth = core.watermap.baseline_depth_grid();
    let (image_w, image_h) = ((x1 - x0).div_ceil(step), (z1 - z0).div_ceil(step));
    let mut pixels = Vec::with_capacity(image_w * image_h * 3);
    let light = {
        let (x, y, z) = (-0.5f32, 0.8f32, -0.3f32);
        let length = (x * x + y * y + z * z).sqrt();
        (x / length, y / length, z / length)
    };
    for row in 0..image_h {
        let z = z0 + row * step;
        for column in 0..image_w {
            let x = x0 + column * step;
            let class = BIOME_DEBUG_RGB[map.class_at_sample(x, z) as usize];
            let at = z * width + x;
            let rgb = match &layer {
                Some(Layer::Plants(reed, lily)) => {
                    plant_rgb(class, depth.get(x, z), reed[at], lily[at])
                }
                Some(Layer::Exposure(exposure)) => match exposure[at] {
                    0 => class.map(|c| f32::from(c) * 0.6),
                    e => [f32::from(e); 3],
                },
                Some(Layer::Bedrock(bytes)) => {
                    const GRANITE: [f32; 3] = [235.0, 222.0, 214.0];
                    let t = f32::from(bytes[at]) / 255.0;
                    std::array::from_fn(|i| {
                        let soil = f32::from(class[i]) * 0.7;
                        soil + (GRANITE[i] - soil) * t
                    })
                }
                None => class.map(f32::from),
            };
            let at = |x: usize, z: usize| terrain.get_height(x.min(width - 1), z.min(height - 1));
            let dx = (at(x + 1, z) - at(x.saturating_sub(1), z)) / (2.0 * cell);
            let dz = (at(x, z + 1) - at(x, z.saturating_sub(1))) / (2.0 * cell);
            let length = (dx * dx + 1.0 + dz * dz).sqrt();
            let shade = ((-dx * light.0 + light.1 - dz * light.2) / length).clamp(0.0, 1.0);
            let factor = 0.55 + 0.5 * shade;
            pixels.extend(rgb.iter().map(|&c| (c * factor).round().min(255.0) as u8));
        }
    }
    (image_w, image_h, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_parses_four_metres_with_min_below_max() {
        assert_eq!(
            parse_crop("-10,5.5,20,30").unwrap(),
            [-10.0, 5.5, 20.0, 30.0]
        );
        assert!(parse_crop("1,2,3").is_err());
        assert!(parse_crop("5,0,1,10").is_err());
        assert!(parse_crop("a,b,c,d").is_err());
    }

    #[test]
    fn plants_layer_colours_reeds_lilies_and_land_apart() {
        let land = plant_rgb([100, 100, 100], 0.0, 255, 255);
        assert_eq!(land.map(f32::round), [60.0, 60.0, 60.0]);
        let open = plant_rgb([0, 0, 0], 0.6, 0, 0);
        let reed = plant_rgb([0, 0, 0], 0.6, 255, 0);
        let lily = plant_rgb([0, 0, 0], 0.6, 0, 255);
        assert_eq!(reed, [70.0, 78.0, 28.0]);
        assert_eq!(lily, [140.0, 215.0, 60.0]);
        assert!(open[2] > reed[2] && open != lily);
    }
}

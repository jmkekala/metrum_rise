// SPDX-License-Identifier: GPL-3.0-or-later

//! `query SAVE ground --box X0,Z0,X1,Z1` (`TERRAIN-90`): every `GL0` lattice point of the box as
//! the finest tiles bake it, beside the queries' answer and the road over it, so a check of the
//! ground against a road or a bridge deck reads numbers, not stills. Read from the bake, the
//! graded queries and the roadbed, never decided here.

use crate::nodes::sim::core::SimCore;
use crate::simulation::terrain::graded::{GroundClass, Level, TILE_M};
use serde_json::{Value, json};

// `GL0` lattice spacing, metres.
const GL0_M: f64 = 0.5;

/// One row per `GL0` lattice point inside `area`: its tile, the drawn ground (the base plus the
/// bake's `f32` delta), the queries' ground, the base, the class (`mask`) and the highest exposed
/// road top over it (`road`, a deck or a grounded road; `null` without one). The summary counts
/// the points, those whose drawn ground stands above the road over them outside a grounded
/// road's footprint (`above_road`, a deck the ground reaches), the highest such rise, and the
/// points where the bake and the queries differ.
pub(super) fn ground(core: &mut SimCore, area: [f32; 4]) -> super::Outcome<(Vec<Value>, Value)> {
    let (keys, payloads) = super::bake(core, area, Level::Gl0)?;
    let inside = |x: f64, z: f64| {
        (f64::from(area[0])..=f64::from(area[2])).contains(&x)
            && (f64::from(area[1])..=f64::from(area[3])).contains(&z)
    };
    let (mut rows, mut above, mut highest, mut differ) = (Vec::new(), 0, f64::NEG_INFINITY, 0);
    for (key, payload) in keys.iter().zip(&payloads) {
        let [ox, oz] = key.origin();
        let [width, height] = payload.samples;
        // The lattice's own points, the apron's ring left out, each in the tile whose half-open
        // square holds it (a tile's last row and column are its neighbour's first).
        for j in 1..height - 1 {
            for i in 1..width - 1 {
                let (x, z) = (ox + (i - 1) as f64 * GL0_M, oz + (j - 1) as f64 * GL0_M);
                if !inside(x, z) || x >= ox + TILE_M || z >= oz + TILE_M {
                    continue;
                }
                let delta = payload.texels[j * width + i][0];
                let (base, query, mask) = core.with_graded_surface(|surface, scratch| {
                    (
                        surface.base_height_at(x, z, scratch),
                        surface.ground_height_at(x, z, scratch),
                        surface.mask_at(x, z, scratch),
                    )
                });
                let drawn = base + f64::from(delta);
                let road = core
                    .transit_network
                    .roadbed
                    .exposed_height_at(x as f32, z as f32);
                if let Some(road) = road.filter(|_| mask != GroundClass::Road) {
                    let rise = drawn - f64::from(road);
                    above += usize::from(rise > 0.0);
                    highest = highest.max(rise);
                }
                differ += usize::from(drawn.to_bits() != query.to_bits());
                rows.push(json!({"x": x, "z": z, "tile": [key.x, key.z], "ground": drawn,
                    "query": query, "base": base, "mask": format!("{mask:?}"), "road": road}));
            }
        }
    }
    let summary = json!({"points": rows.len(), "above_road": above,
        "highest_rise": (highest > f64::NEG_INFINITY).then_some(highest), "differ": differ,
        "box": area});
    Ok((rows, summary))
}

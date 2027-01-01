// SPDX-License-Identifier: GPL-3.0-or-later

//! Small grounds and catalogues for the layout's tests.

use super::super::{FloorBase, FloorLattice, land_cover};
use super::*;
use crate::nodes::simulation_node::biome_api::floor::FloorBlend;

/// A square wider than any test's ground.
pub(super) const WIDE: Vector4 = Vector4::new(-96.0, -96.0, 192.0, 192.0);

/// Open level ground at height 0 of one floor class `texel` (forest, dry, shore, class), `n`
/// lattice points a side, under a closed stand.
pub(super) fn land(n: usize, texel: [u8; 4]) -> FloorReading {
    let all = n * n;
    FloorReading {
        lattice: FloorLattice {
            n,
            heights: vec![0.0; all],
            open: vec![1; all],
            margin: vec![255; all],
            water_depth: vec![0.0; all],
            water_level: vec![0.0; all],
        },
        base: FloorBase {
            heights: Vec::new(),
            first: Vector2i::ZERO,
            size: Vector2i::ZERO,
            cell_m: 1.0,
        },
        blend: Some(FloorBlend::of(WIDE, 2, vec![texel; 4])),
        field: land_cover::Coverage::empty(Vector2::ZERO, 1, 1),
        field_bytes: vec![0, 255, 0, 0],
        plants: None,
    }
}

/// Water 0.5 m deep that stands at 5 m, `n` lattice points a side, with these beds.
pub(super) fn water(n: usize, reed: u8, lily: u8) -> FloorReading {
    let (mut reading, all) = (land(n, [0, 0, 255, 11]), n * n);
    reading.lattice.heights = vec![4.5; all];
    reading.lattice.open = vec![0; all];
    reading.lattice.water_depth = vec![0.5; all];
    reading.lattice.water_level = vec![5.0; all];
    reading.plants = Some(WaterPlantGrid::even(WIDE, reed, lily));
    reading
}

/// A model a metre wide and high, with a card of its number.
pub(super) fn model(number: u16) -> Model {
    let bounds = Aabb::new(Vector3::new(-0.5, 0.0, -0.5), Vector3::ONE);
    Model {
        lies_flat: false,
        loose_stone: false,
        floats: false,
        card: Some(number.into()),
        card_sway: 1.5,
        bounds: [bounds; 2],
        ends_m: [0.0; 2],
    }
}

/// `models` that draw `levels` in the only band, with no tiles, patches or beds.
pub(super) fn catalogue(models: Vec<Model>, levels: u8) -> FloorCatalogue {
    let sets = Set::Lakeshore as usize + 1;
    FloorCatalogue {
        levels: vec![vec![levels; models.len()]],
        models,
        patched_from: 1,
        tiles: (0..sets).map(|_| Vec::new()).collect(),
        patches: vec![Vec::new(); sets],
        duff: vec![[Color::WHITE; 3]; sets],
        beds: Vec::new(),
        groups_from: None,
        far_water: true,
    }
}

/// [`catalogue`] with one model for each kind of bed plant, the second of which floats.
pub(super) fn beds() -> FloorCatalogue {
    let mut out = catalogue((0..4).map(model).collect(), FULL | REDUCED | WATER_CARD);
    out.models[1].floats = true;
    out.models[1].card_sway = 0.0;
    out.beds = (0..4).map(|model| vec![model]).collect();
    out
}

/// The places of a multimesh buffer's instances.
pub(super) fn places(buffer: &[f32]) -> Vec<[f32; 3]> {
    buffer.as_chunks::<16>().0.iter().map(|of| [of[3], of[7], of[11]]).collect()
}

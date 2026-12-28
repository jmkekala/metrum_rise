// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `forecourt_tests` that other test modules use too.

use crate::assets::{Anchor, AnchorType, AssetManifest};
use crate::assets::asset::Passage;
use crate::assets::test_pack::test_pack_manifest;

/// The pack the two stations are registered under.
pub(crate) const STATION_PACK: &str = "stations";

/// The village station's qualified id.
pub(crate) const VILLAGE: &str = "stations:building.commercial.station_village";

/// The large station's qualified id.
pub(crate) const LARGE: &str = "stations:building.commercial.station_large";

type Ring = Vec<[f32; 2]>;

pub(super) fn rect_ring(x: [f32; 2], z: [f32; 2]) -> Ring {
    vec![[x[0], z[0]], [x[1], z[0]], [x[1], z[1]], [x[0], z[1]]]
}

// A passage of the facts: its mouth `[x, z]`, forward `[x, z]`, width, length, through.
fn passage(name: &str, at: [f32; 2], forward: [f32; 2], size: [f32; 2], through: bool) -> Passage {
    Passage {
        name: name.into(),
        position: [at[0], 0.0, at[1]],
        forward: [forward[0], 0.0, forward[1]],
        width_m: size[0],
        length_m: size[1],
        clear_height_m: 4.0,
        through,
    }
}

// The kiosk's manifest made a station: its part's half size (`x`, height, `z`), rings and
// passages, the doors `(type, name, [x, z], forward)` and the workers.
pub(super) fn station(
    id: &str,
    half: [f32; 3],
    footprint: Vec<Ring>,
    passages: Vec<Passage>,
    doors: &[(AnchorType, &str, [f32; 2], [f32; 2])],
    workers: u32,
) -> AssetManifest {
    let mut manifest = test_pack_manifest("building.commercial.kiosk_1");
    manifest.asset_id = id.into();
    let building = manifest.building.as_mut().unwrap();
    building.economy_profile = None;
    building.worker_capacity = Some(workers);
    building.lot_width_cells = 5;
    building.lot_depth_cells = 5;
    let part = &mut manifest.mesh_parts[0];
    part.position = [0.0; 3];
    part.imported_bounds = Some([[-half[0], 0.0, -half[2]], half]);
    part.footprint = footprint;
    part.passages = passages;
    let main = manifest.anchors[0].clone();
    manifest.anchors = (doors.iter())
        .map(|&(anchor_type, name, at, forward)| Anchor {
            anchor_type,
            name: name.into(),
            position: [at[0], 0.0, at[1]],
            forward: [forward[0], 0.0, forward[1]],
            ..main.clone()
        })
        .collect();
    manifest
}

pub(super) fn village() -> AssetManifest {
    let lane = |name, z, width| passage(name, [9.0, z], [-1.0, 0.0], [width, 18.0], true);
    let island = |z| rect_ring([-2.0, 6.0], z);
    let shop = [
        [-9.0, -13.25],
        [-3.0, -13.25],
        [-3.0, -11.25],
        [7.0, -11.25],
        [7.0, -3.25],
        [-9.0, -3.25],
    ];
    use AnchorType::{Entrance, ServiceDoor};
    station(
        "building.commercial.station_village",
        [9.0, 5.6, 13.25],
        vec![shop.to_vec(), island([2.75, 3.75]), island([9.75, 10.75])],
        vec![
            lane("lane_shop", 0.5, 4.5),
            lane("lane_middle", 6.75, 6.0),
            lane("lane_street", 12.0, 2.5),
            passage("wash_bay", [-6.0, 13.25], [0.0, -1.0], [3.0, 16.5], false),
        ],
        &[
            (Entrance, "main", [0.5, -3.25], [0.0, 1.0]),
            (ServiceDoor, "wc", [7.0, -8.0], [1.0, 0.0]),
            (ServiceDoor, "service", [5.0, -11.25], [0.0, -1.0]),
        ],
        3,
    )
}

pub(super) fn large() -> AssetManifest {
    let lane = |name, z, width| passage(name, [13.5, z], [-1.0, 0.0], [width, 27.0], true);
    let mut rings = vec![rect_ring([-4.5, 13.5], [-15.0, -4.0])];
    for x in [[-3.0, 2.0], [6.0, 11.0]] {
        for z in [[3.55, 4.75], [11.25, 12.45]] {
            rings.push(rect_ring(x, z));
        }
    }
    use AnchorType::{Entrance, ServiceDoor};
    station(
        "building.commercial.station_large",
        [13.5, 5.8, 15.0],
        rings,
        vec![
            lane("lane_a", 0.8, 5.5),
            lane("lane_b", 8.0, 6.5),
            lane("lane_c", 13.725, 2.55),
            passage("charging", [-9.5, 15.0], [0.0, -1.0], [8.0, 24.6], false),
        ],
        &[
            (Entrance, "main", [4.5, -4.0], [0.0, 1.0]),
            (ServiceDoor, "service", [10.5, -15.0], [0.0, -1.0]),
        ],
        4,
    )
}

/// The village and the large station as registry entries. A shop is built only with an economy
/// profile, whose workers its places then count: no commercial one has the village station's three
/// before `ECON-48`, so a profile stands in here for its count alone.
pub(crate) fn station_entries() -> Vec<(String, AssetManifest, String)> {
    [
        (village(), "water_plant_basic"),
        (large(), "personal_service_small"),
    ]
    .map(|(mut manifest, profile)| {
        manifest.building.as_mut().unwrap().economy_profile = Some(profile.into());
        manifest.validate().expect("a valid manifest");
        (STATION_PACK.to_owned(), manifest, String::new())
    })
    .into()
}

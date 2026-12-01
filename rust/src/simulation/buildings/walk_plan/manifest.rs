// SPDX-License-Identifier: GPL-3.0-or-later

//! The walk plan of a registered asset (`PARK-40` round W2): its inputs read from the manifest
//! as the game loaded it (the parts' imported bounds included), and the main entrance's way the
//! game's walkers follow. The editor's document adapter (`document.rs`) reads the same keys from
//! the lot check's params, so the two give the same plan for the same asset. O(the derivation),
//! once per asset at registration.

use super::document::{
    DEFAULT_PLACE_LENGTH_M, WALKER_CLEAR_HEIGHT_M, lot_streets, rect_walls, unit,
};
use super::{EntryKind, EntryPoint, WalkArea, WalkInputs, WalkStop, derive};
use crate::assets::asset::validation::ZONE_CELL_M;
use crate::assets::{AnchorStreet, AnchorType, AssetManifest, SiteSurfaceMaterial};

fn xz(v: [f32; 3]) -> [f64; 2] {
    [f64::from(v[0]), f64::from(v[2])]
}

/// The walk plan's inputs of `manifest`: its paving, its parts' rectangles less their passages
/// (none for a part without imported bounds), its main entrance (one anchor of type entrance
/// named `main`, as the game's door), its parking places and its lot lines. Empty but for its
/// anchors for an asset that is not a building. O(manifest).
pub(crate) fn manifest_inputs(manifest: &AssetManifest) -> WalkInputs {
    let mut inputs = WalkInputs::default();
    let Some(building) = manifest.building.as_ref() else {
        return inputs;
    };
    // Paving only: a planting bed is not walked.
    inputs.areas = manifest
        .site_surfaces
        .iter()
        .filter(|s| {
            matches!(
                s.material,
                SiteSurfaceMaterial::Asphalt | SiteSurfaceMaterial::Concrete
            )
        })
        .map(|s| WalkArea {
            points: s.vertices.iter().map(|p| p.map(f64::from)).collect(),
            level: 0,
        })
        .collect();
    let mut rects = Vec::new();
    for part in &manifest.mesh_parts {
        crate::assets::asset::passage::class_structure_footprints(
            part,
            WALKER_CLEAR_HEIGHT_M,
            &mut rects,
        );
    }
    inputs.walls = rect_walls(rects);
    let half = [
        f64::from(building.lot_width_cells),
        f64::from(building.lot_depth_cells),
    ]
    .map(|cells| cells * f64::from(ZONE_CELL_M) * 0.5);
    if let Some(front) = unit(xz(manifest.building_frontage_forward())) {
        inputs.streets = lot_streets(half, front, building.corner_side);
    }
    let anchors = &manifest.anchors;
    let mains: Vec<usize> = (0..anchors.len())
        .filter(|&i| anchors[i].anchor_type == AnchorType::Entrance && anchors[i].name == "main")
        .collect();
    if let [index] = mains[..] {
        let anchor = &anchors[index];
        let front = inputs.streets.first().map_or([0.0, 1.0], |s| s.outward);
        let street = if anchor.on_side_street() && inputs.streets.len() > 1 {
            AnchorStreet::Side
        } else {
            AnchorStreet::Front
        };
        inputs.entry_points.push(EntryPoint {
            anchor: index,
            name: "main".into(),
            owner: 0,
            tenant: None,
            pos: xz(anchor.position),
            forward: unit(xz(anchor.forward)).unwrap_or(front),
            level: 0,
            kind: EntryKind::Door,
            street,
        });
    }
    for (index, anchor) in anchors.iter().enumerate() {
        if anchor.anchor_type != AnchorType::Parking {
            continue;
        }
        let forward = unit(xz(anchor.forward)).unwrap_or([0.0, 1.0]);
        let half = f64::from(anchor.length_m.unwrap_or(DEFAULT_PLACE_LENGTH_M as f32)) * 0.5;
        let [x, z] = xz(anchor.position);
        inputs.stops.push(WalkStop {
            anchor: index,
            pos: [x + forward[0] * half, z + forward[1] * half],
            level: 0,
        });
    }
    inputs
}

/// The way the game's walkers follow between `manifest`'s main entrance and its street,
/// asset-local `[x, z]`, the door first and the street end, on the street's lot line, last.
/// `None` where walkers keep today's straight line: no main entrance, no way (the check warns,
/// `D6`), or a way that is the straight line (`straight`), so those buildings keep today's
/// entrance bit for bit. O(the derivation), once per asset.
pub(crate) fn door_way(manifest: &AssetManifest) -> Option<Box<[[f32; 2]]>> {
    let inputs = manifest_inputs(manifest);
    if inputs.entry_points.is_empty() {
        return None;
    }
    let plan = derive(&inputs);
    let way = plan.entries.first()?.way.as_ref().ok()?;
    (!way.straight).then(|| way.points.clone().into_boxed_slice())
}

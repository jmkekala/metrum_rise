// SPDX-License-Identifier: GPL-3.0-or-later

//! The yard prop parts of a placed lot (`MeshPart::yard`, `PARCEL-92`): outside the level pad, the
//! recipe's building box and the terrain, and drawn at the ground's height under them.

use super::*;
use godot::prelude::Vector2;
use crate::assets::MeshPart;
use crate::nodes::sim::render::building_lod::spatial::yard_part_rise;
use crate::simulation::buildings::allocator::required_flat_support_footprint_local;

// A bin at the back corner of the small lot, off the pad its posts and paving make.
fn bin(yard: bool) -> MeshPart {
    let mut part = MeshPart::single_lod0("bin", "bin.glb");
    part.position = [-9.4, 0.0, -9.4];
    part.imported_bounds = Some([[-0.4, 0.0, -0.4], [0.4, 1.2, 0.4]]);
    part.yard = yard;
    part
}

// The lot with `part` beside its own, on ground that falls from its street: the core and the lot.
fn lot_with(part: Option<MeshPart>) -> (SimCore, usize) {
    let mut c =
        SimCore::new(WorldConfig::new(512.0, 512.0, 16.0, 10.0).with_terrain_resolution(2.0));
    c.treasury.balance = 1_000_000.0;
    let (width, height) = (c.heightmap.width, c.heightmap.height);
    for z in 0..height {
        for x in 0..width {
            let at = (z as f32 - (height / 2) as f32) * 2.0;
            c.heightmap.set_height(x, z, 0.08 * at + 0.02 * x as f32);
        }
    }
    commit(&mut c, (-120.0, 0.0), (120.0, 0.0));
    let id = register_lot(&mut c);
    if let Some(part) = part {
        let mut manifest = c.allocator.registry.get(&id).unwrap().manifest.clone();
        manifest.mesh_parts.push(part);
        c.allocator.registry.register("parking", manifest, String::new());
    }
    let index = c.place_service_building_internal(&id, 0.0, -30.0).unwrap();
    c.publish_pending_building_site_changes();
    c.prepare_site_queries();
    c.build_lot_edges();
    (c, index)
}

// The lot's pad and the graded ground over it and 30 m around it, bit for bit.
fn ground(c: &SimCore, index: usize) -> (Vec<[u32; 2]>, u32, Vec<u64>) {
    let site = &c.allocator.building_sites[index];
    let pad = site.footprint_world.iter().map(|p| [p.x.to_bits(), p.y.to_bits()]).collect();
    let b = &c.allocator.buildings[index];
    let centre = Vector2::new(b.center_x, b.center_y);
    let heights = c.with_graded_surface(|surface, scratch| {
        let at = |i: i32, centre: f32| f64::from(centre) + f64::from(i) * 0.75;
        let mut out = Vec::new();
        for z in -50..=50 {
            for x in -50..=50 {
                let h = surface.surface_height_at(at(x, centre.x), at(z, centre.y), scratch);
                out.push(h.to_bits());
            }
        }
        out
    });
    (pad, c.allocator.buildings[index].support_height_m.to_bits(), heights)
}

/// The bar of the mark: a lot with a marked part outside its pad has the pad, the height and the
/// terrain of the same lot without the part, bit for bit; without the mark it does not. The part
/// is drawn on the ground under it, and a change of that ground reads it again.
#[test]
fn a_marked_part_leaves_the_pad_and_the_ground_and_stands_on_it() {
    let (bare, at) = lot_with(None);
    let (mut marked, index) = lot_with(Some(bin(true)));
    let (plain, other) = lot_with(Some(bin(false)));
    assert_eq!(ground(&marked, index), ground(&bare, at), "the marked part changes no ground");
    assert_ne!(ground(&plain, other), ground(&bare, at), "the part without the mark does");
    let manifest = |c: &SimCore, i: usize| {
        let id = &c.allocator.buildings[i].asset_id;
        required_flat_support_footprint_local(&c.allocator.registry.get(id).unwrap().manifest, 20.0, 20.0)
    };
    assert_eq!(manifest(&marked, index), manifest(&bare, at), "the local pad");

    // the rise of the bin over the pad, and the ground's height under it over the pad
    let rise = |c: &SimCore, i: usize| {
        let building = &c.allocator.buildings[i];
        let entry = c.allocator.registry.get(&building.asset_id).unwrap();
        let last = entry.manifest.mesh_parts.len() - 1;
        let forward = entry.manifest.building_frontage_forward();
        let p = entry.manifest.mesh_parts[last].position;
        let at = crate::simulation::buildings::allocator::building_local_xz_pos(building, p, forward);
        for part in 0..last {
            assert_eq!(yard_part_rise(&c.allocator, i, entry, part), 0.0);
        }
        let under = c.with_graded_surface(|surface, scratch| {
            surface.surface_height_at(f64::from(at.x), f64::from(at.y), scratch) as f32
        });
        (yard_part_rise(&c.allocator, i, entry, last), under - building.support_height_m, at)
    };
    let (drawn, under, spot) = rise(&marked, index);
    assert_eq!(drawn, under);
    assert!(under.abs() > 0.05, "the bin stands off the pad's level: {under}");
    assert_eq!(rise(&plain, other).0, 0.0, "a part of the building stands on the pad");

    // a change of the ground under it, off the pad, reads its height again and tells the building
    // layer; a change elsewhere does not
    let held = marked.allocator.yard_part_ground.clone();
    for heights in marked.allocator.yard_part_ground.values_mut() {
        heights[0] += 1.0;
    }
    let revision = marked.allocator.building_visual_revision;
    marked.mark_lot_edge_ground([spot.x + 100.0, spot.y, spot.x + 101.0, spot.y + 1.0]);
    marked.build_lot_edges();
    assert_ne!(marked.allocator.yard_part_ground, held);
    marked.mark_lot_edge_ground([spot.x - 0.1, spot.y - 0.1, spot.x + 0.1, spot.y + 0.1]);
    marked.build_lot_edges();
    assert_eq!(marked.allocator.yard_part_ground, held, "read again");
    assert_ne!(marked.allocator.building_visual_revision, revision);

    // the lot removed takes its heights
    assert!(marked.bulldoze_building(index));
    marked.publish_pending_building_site_changes();
    marked.build_lot_edges();
    assert!(marked.allocator.yard_part_ground.is_empty());
}

/// The plot recipes leave a marked part out of the building's box: every asset of the frozen pack
/// with a plot has the same plot with a marked part beside it, and not with an unmarked one.
#[test]
fn a_marked_part_leaves_the_plot() {
    let mut core = core();
    let entries = crate::nodes::sim::core::street_scene::town_entries_with_kiosk().unwrap();
    let mut seen = 0;
    for (pack, manifest, dir) in entries {
        if manifest.building.is_none() || manifest.mesh_parts.is_empty() {
            continue;
        }
        let id = manifest.qualified_id(&pack);
        let mut plots = |part: Option<MeshPart>| {
            let mut manifest = manifest.clone();
            manifest.mesh_parts.extend(part);
            core.allocator.registry.register(&pack, manifest, dir.clone());
            format!("{:?}", core.allocator.registry.get(&id).unwrap().plots)
        };
        let bare = plots(None);
        if !bare.starts_with("Some(Ok(") {
            continue;
        }
        seen += 1;
        let beside = |yard| Some(MeshPart { position: [-30.0, 0.0, 0.0], ..bin(yard) });
        assert_eq!(plots(beside(true)), bare, "{id}: marked");
        assert_ne!(plots(beside(false)), bare, "{id}: unmarked");
    }
    assert!(seen >= 10, "{seen} assets with a plot");
}

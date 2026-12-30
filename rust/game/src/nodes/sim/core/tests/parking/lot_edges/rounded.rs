// SPDX-License-Identifier: GPL-3.0-or-later

//! The lifecycle and terrain export of rounded paving (`RENDER-108`).

use super::*;
use crate::simulation::buildings::allocator::outline::OutlineRing;
use crate::simulation::buildings::allocator::site_footprint_contains;
use crate::simulation::terrain::graded::{GroundClass, Level, TileKey, TilePayload, bake_tiles};
use std::sync::Arc;

// The lot paved to its side lines, without a kerb.
fn soft_lot(core: &mut SimCore) -> String {
    let id = wide_lot(core);
    let mut manifest = core.allocator.registry.get(&id).unwrap().manifest.clone();
    manifest.site_surfaces[0].edge = Some(SiteSurfaceEdge::None);
    (core.allocator.registry).register("parking", manifest, String::new());
    id
}

fn place(core: &mut SimCore, id: &str, x: f32) -> usize {
    core.place_service_building_internal(id, x, -30.0).unwrap()
}

fn rings(core: &SimCore, index: usize) -> Arc<[OutlineRing]> {
    core.allocator.building_sites[index]
        .outline
        .clone()
        .expect("rounded paving")
}

fn bake(core: &SimCore, tile: TileKey) -> TilePayload {
    let mut out = Vec::new();
    bake_tiles(
        &core.heightmap,
        &core.transit_network.roadbed,
        &core.allocator,
        &[tile],
        Level::Gl0,
        &mut out,
    )
    .unwrap();
    out.pop().unwrap()
}

fn road_width(core: &mut SimCore, width: f32) {
    assert!(core.set_edge_cross_section_internal(
        0,
        1,
        1,
        None,
        Default::default(),
        RoadAttributes::DEFAULT.with_sidewalk_widths(SidewalkWidths::new(width, width).unwrap()),
    ));
    core.finalize_network_render_products();
}

#[test]
fn rounding_survives_load_and_building_removal_undo() {
    let mut core = street(2.0);
    let id = soft_lot(&mut core);
    let i = place(&mut core, &id, -10.0);
    let k = place(&mut core, &id, 10.0);
    core.prepare_site_queries();
    let before = [rings(&core, i), rings(&core, k)];
    let tile = TileKey::at(0.0, -30.0);
    let words = bake(&core, tile).inputs.sites;
    let save = crate::nodes::sim::core::tests::temp_save_path("rounded_paving");
    core.save_game_settled_at(save.to_str().unwrap(), None, 0)
        .unwrap();
    let mut loaded = street(2.0);
    assert_eq!(soft_lot(&mut loaded), id);
    loaded.load_game_internal(save.to_str().unwrap()).unwrap();
    std::fs::remove_file(save).unwrap();
    loaded.prepare_site_queries();
    assert_eq!([rings(&loaded, i), rings(&loaded, k)], before);
    assert_eq!(bake(&loaded, tile).inputs.sites, words);

    assert!(core.bulldoze_building(i));
    assert_ne!(
        rings(&core, i),
        before[1],
        "the surviving lot regains a corner"
    );
    assert!(core.undo_action_internal());
    core.prepare_site_queries();
    assert_eq!([rings(&core, i), rings(&core, k)], before);
    assert_eq!(bake(&core, tile).inputs.sites, words);
}

#[test]
fn either_neighbour_makes_the_shared_corner_sharp_until_removed() {
    for [first, second] in [[-10.0, 10.0], [10.0, -10.0]] {
        let mut core = street(2.0);
        let id = soft_lot(&mut core);
        let i = place(&mut core, &id, first);
        let original = rings(&core, i);
        let k = place(&mut core, &id, second);
        let joined = rings(&core, i);
        assert!(joined[0].points.len() < original[0].points.len());
        core.allocator.republish_site(i);
        core.publish_pending_building_site_changes();
        assert!(
            Arc::ptr_eq(&joined, &rings(&core, i)),
            "an unchanged outline is reused"
        );
        assert!(core.bulldoze_building(k));
        assert_eq!(rings(&core, i), original);
    }
}

#[test]
fn a_road_edge_moves_onto_the_corners_and_undo_moves_it_back() {
    let mut core = street(4.0);
    let id = soft_lot(&mut core);
    let site = place(&mut core, &id, 0.0);
    let wide = rings(&core, site);
    road_width(&mut core, 1.5);
    let narrow = rings(&core, site);
    assert!(narrow[0].points.len() > wide[0].points.len());
    core.prepare_site_queries();
    let tile = TileKey::at(0.0, -30.0);
    let narrow_words = bake(&core, tile).inputs.sites;
    let before = core.transit_network.roadbed.clone();
    assert!(core.take_graded_edits().is_empty());

    road_width(&mut core, 4.0);
    assert_eq!(rings(&core, site), wide);
    assert_ne!(bake(&core, tile).inputs.sites, narrow_words);
    let edits = core.take_graded_edits();
    assert_eq!(edits.len(), 1, "the outline rides on the road publication");
    let undo = core.stage_committed_graded_tiles(before, None).unwrap();
    let stage = undo.wait().unwrap();
    assert_eq!(
        stage.get(Level::Gl0, tile).unwrap().inputs.sites,
        narrow_words
    );

    assert!(core.undo_action_internal());
    assert_eq!(rings(&core, site), narrow);
    assert_eq!(bake(&core, tile).inputs.sites, narrow_words);
}

// [`soft_lot`] paved from 6 m left of its middle to 5 m right: clear of its side lines.
fn open_lot(core: &mut SimCore) -> String {
    let id = soft_lot(core);
    let mut manifest = core.allocator.registry.get(&id).unwrap().manifest.clone();
    for vertex in &mut manifest.site_surfaces[0].vertices {
        vertex[0] = vertex[0].clamp(-6.0, 9.5);
    }
    (core.allocator.registry).register("parking", manifest, String::new());
    id
}

#[test]
fn a_mouths_flares_follow_the_road_and_the_lot_beside_it() {
    use crate::nodes::sim::core::tests::flares_fixtures::flares_of;
    let mut core = street(4.0);
    let id = open_lot(&mut core);
    let lot = place(&mut core, &id, -10.0);
    let reach = |core: &SimCore| {
        let mut reach: Vec<f32> =
            flares_of(core, lot).iter().map(|f| f.on_seam.distance_to(f.corner)).collect();
        reach.sort_by(f32::total_cmp);
        reach
    };
    // One goes up to the lot's side line.
    let expected = |found: Vec<f32>| {
        assert!(found.len() == 2 && (found[0] - 0.5).abs() < 0.01 && (found[1] - 1.0).abs() < 0.01, "{found:?}");
    };
    // What a change resolved is what a load resolves.
    let settled = |core: &mut SimCore, what: &str| {
        let resolved: Vec<_> = core.allocator.building_sites.iter().map(|s| s.outline.clone()).collect();
        core.resolve_all_site_outlines();
        let loaded: Vec<_> = core.allocator.building_sites.iter().map(|s| s.outline.clone()).collect();
        assert!(resolved == loaded, "{what}");
    };
    expected(reach(&core));
    settled(&mut core, "placed");
    let wide = rings(&core, lot);
    let beside = place(&mut core, &id, 10.0);
    expected(reach(&core));
    settled(&mut core, "a neighbour");
    assert!(core.bulldoze_building(beside));
    settled(&mut core, "the neighbour gone");
    assert_eq!(rings(&core, lot), wide);
    // The road's edge moves off the paving, and back.
    road_width(&mut core, 1.5);
    assert!(reach(&core).is_empty(), "no flare without a road");
    settled(&mut core, "a narrower road");
    let narrow = rings(&core, lot);
    road_width(&mut core, 4.0);
    assert_eq!(rings(&core, lot), wide);
    settled(&mut core, "the road as before");
    assert!(core.undo_action_internal());
    assert_eq!(rings(&core, lot), narrow);
}

// The kerb's stretches and rows are those of a plan of every building, as a load makes, through every
// edit that moves the outline they stand on: a neighbour's paving beside a flare, a road's edge, an
// undo. A load itself: `a_placed_lots_edges_survive_a_load_and_go_with_the_lot`.
#[test]
fn a_bent_kerb_follows_every_change_of_its_outline() {
    let mut core = street(4.0);
    let id = open_lot(&mut core);
    let mut manifest = core.allocator.registry.get(&id).unwrap().manifest.clone();
    manifest.site_surfaces[0].edge = Some(SiteSurfaceEdge::Kerb);
    (core.allocator.registry).register("parking", manifest, String::new());
    let lot = place(&mut core, &id, -10.0);
    let kerb = |core: &SimCore| core.lot_edge_stretches(handle(core, lot));
    // The rows the edits left standing are those of a plan of every building.
    let settled = |core: &mut SimCore, what: &str| {
        built(core);
        let live = publication_bits(core);
        core.resolve_all_site_outlines();
        core.mark_all_lot_edges();
        core.build_lot_edges();
        assert!(live == publication_bits(core), "{what}");
        kerb(core)
    };
    let alone = settled(&mut core, "placed");
    // On the paving's front line, not farther back: a post on the paving's side ends the kerb there too.
    let at_seam = |s: &EdgeStretch| {
        let down = |end: &EdgeEnd| matches!(end, EdgeEnd::Joint { sunk_m, .. } if *sunk_m > 0.119);
        s.curve && s.from[1].max(s.to[1]) > -7.6 && s.ends.iter().any(down)
    };
    let feet = |stretches: &[EdgeStretch]| stretches.iter().filter(|s| at_seam(s)).count();
    assert_eq!(feet(&alone), 2, "a foot at either flare");
    let beside = place(&mut core, &id, 10.0);
    settled(&mut core, "a neighbour");
    assert!(core.bulldoze_building(beside));
    assert_eq!(settled(&mut core, "the neighbour gone"), alone);
    road_width(&mut core, 1.5);
    let narrow = settled(&mut core, "a narrower road");
    assert_ne!(narrow, alone);
    assert_eq!(feet(&narrow), 0, "no flare without a road");
    road_width(&mut core, 4.0);
    assert_eq!(settled(&mut core, "the road as before"), alone);
    assert!(core.undo_action_internal());
    assert_eq!(settled(&mut core, "the road undone"), narrow);
}

#[test]
fn kerbed_paving_exports_its_round_ring() {
    let mut core = street(2.0);
    let id = register_lot(&mut core);
    let index = place(&mut core, &id, 0.0);
    core.prepare_site_queries();
    let site = &core.allocator.building_sites[index];
    let rings = site.outline.as_ref().expect("bare sides");
    assert!(rings[0].radii.iter().any(|&r| r > 0.0) && rings.iter().any(|r| r.radii.iter().any(|&r| r < 0.0)));
    let widths = rings[0].points.iter().enumerate().flat_map(|(i, _)| rings[0].runs(i));
    assert!(widths.clone().count() > 0 && widths.clone().all(|run| run[2..] == [0.0; 2]));
    let tile = TileKey::at(0.0, -30.0);
    let mut expected = Vec::new();
    let corners = |out: &mut Vec<u32>, points: &[Vector2]| {
        out.push(points.len() as u32);
        out.extend(points.iter().flat_map(|p| [p.x.to_bits(), p.y.to_bits()]));
    };
    corners(&mut expected, &site.footprint_world);
    expected.push(site.support_height_m.to_bits());
    let ramps = site.ramps.iter().count() as u32;
    assert!(ramps > 0, "the fixture also exercises ramp words");
    expected.push(rings.len() as u32 | (1 << 31)); // The rings plus the marker for ramp words.
    for ring in rings.iter() {
        expected.push(4 | (1 << 31)); // LotAsphalt plus the marker of a drawn ring.
        corners(&mut expected, &ring.points);
        // The ring's radii, then its bare stretches, each by its side.
        expected.extend(ring.radii.iter().map(|r| r.to_bits()));
        let runs: Vec<_> =
            (0..ring.points.len()).flat_map(|i| ring.runs(i).iter().map(move |run| (i, run))).collect();
        expected.push(runs.len() as u32);
        for (side, run) in runs {
            expected.push(side as u32);
            expected.extend(run.iter().flat_map(|v| [v.to_bits() as u32, (v.to_bits() >> 32) as u32]));
        }
    }
    expected.push(ramps);
    for ramp in site.ramps.iter() {
        expected.extend([
            ramp.facing.x.to_bits(),
            ramp.facing.y.to_bits(),
            ramp.rulings.len() as u32 | if ramp.eased { 1 << 31 } else { 0 },
        ]);
        for ruling in ramp.rulings {
            expected.extend(
                [
                    ruling.pad.x,
                    ruling.pad.y,
                    ruling.road.x,
                    ruling.road.y,
                    ruling.road_height_m,
                ]
                .map(f32::to_bits),
            );
        }
    }
    assert_eq!(bake(&core, tile).inputs.sites, expected);
}

#[test]
fn the_drawn_cut_keeps_authored_paving_for_point_readers() {
    let mut core = street(2.0);
    let id = soft_lot(&mut core);
    let index = place(&mut core, &id, 0.0);
    core.prepare_site_queries();
    let site = &core.allocator.building_sites[index];
    let original = &site.surfaces[0].vertices_world;
    let centre = original.iter().copied().sum::<Vector2>() / original.len() as f32;
    let rounded = rings(&core, index);
    let chords: Vec<Vector2> = rounded[0].chords(std::f64::consts::FRAC_PI_2).collect();
    let cut = original
        .iter()
        .find_map(|&corner| {
            let p = corner + (centre - corner).normalized() * 0.04;
            (!site_footprint_contains(&site.footprint_world, p)
                && !site_footprint_contains(&chords, p))
            .then_some(p)
        })
        .expect("a clipped corner off the pad");
    let tile = TileKey::at(f64::from(cut.x), f64::from(cut.y));
    let drawn = bake(&core, tile);
    core.allocator.building_sites[index].outline = None;
    let authored = bake(&core, tile);
    core.allocator.building_sites[index].outline = Some(rounded);
    assert_ne!(drawn.inputs.sites, authored.inputs.sites);
    assert_ne!(drawn.edges, authored.edges);
    assert_eq!(
        drawn
            .texels
            .iter()
            .map(|t| t[0].to_bits())
            .collect::<Vec<_>>(),
        authored
            .texels
            .iter()
            .map(|t| t[0].to_bits())
            .collect::<Vec<_>>()
    );
    let (x, z) = (f64::from(cut.x), f64::from(cut.y));
    let class = core.with_graded_surface(|surface, scratch| {
        let class = surface.mask_at(x, z, scratch);
        surface.gather_near(x, z, 2.0, scratch);
        assert_eq!(surface.mask_near(x, z, scratch), class);
        assert!(surface.paved_near(x, z, scratch));
        class
    });
    assert!(matches!(class, GroundClass::Paved(_)));
    core.refresh_frame_queries();
    let published = core.frame_queries().surface.clone().unwrap();
    assert_eq!(
        published.ground_class_at(cut, published.surface_height_at(cut)),
        class
    );
    assert!(published.paved_lot_at(&[cut], 0.2)[0].x.is_finite());
}

#[test]
fn outline_resolves_follow_the_neighbourhood() {
    fn run(remote_buildings: usize) -> ([usize; 3], [Arc<[OutlineRing]>; 3]) {
        use crate::nodes::sim::core::tests::register_test_asset;
        use crate::nodes::sim::core::tests::road_plan_scaling_fixtures::insert_populated_site;
        let mut core = street_in_world(2.0, WorldConfig::new(4096.0, 4096.0, 16.0, 10.0));
        let id = soft_lot(&mut core);
        let local = place(&mut core, &id, -10.0);
        if remote_buildings != 0 {
            let asset = register_test_asset(
                &mut core.allocator,
                "outline_background",
                ZoneType::Residential,
            );
            let template = core.allocator.buildings[0].clone();
            let mut background_roads = Vec::new();
            for row in 0..remote_buildings.div_ceil(128) {
                let z = 720.0 + row as f32 * 60.0;
                commit(&mut core, (-1520.0, z), (1520.0, z));
                let edge = core.get_hovered_edge_internal(0.0, z);
                assert!(edge >= 0);
                background_roads.push(edge as usize);
            }
            for i in 0..remote_buildings {
                let mut building = template.clone();
                building.asset_id = asset.clone();
                building.center_x = -1512.0 + (i % 128) as f32 * 24.0;
                building.center_y = 735.0 + (i / 128) as f32 * 60.0;
                building.edge_idx = background_roads[i / 128];
                building.frontage_t = (8.0 + (i % 128) as f32 * 24.0) / 3040.0;
                building.width_cells = 1;
                building.depth_cells = 1;
                building.zone_type = ZoneType::Residential;
                building.occupancy = 1;
                insert_populated_site(&mut core, building);
            }
            core.allocator
                .rebuild_building_site_clients(core.config.zone_cell_m);
            core.allocator.dirty_index = true;
            core.prepare_site_queries();
            core.publish_pending_building_site_changes();
        }
        core.outline_resolves = 0;
        let added = place(&mut core, &id, 10.0);
        let placement = std::mem::take(&mut core.outline_resolves);
        let joined = rings(&core, local);
        assert!(core.bulldoze_building(added));
        let removal = std::mem::take(&mut core.outline_resolves);
        let separate = rings(&core, local);
        road_width(&mut core, 1.5);
        (
            [placement, removal, core.outline_resolves],
            [joined, separate, rings(&core, local)],
        )
    }
    let small = run(0);
    let large = run(1024);
    eprintln!(
        "outline resolves, placement/removal/road: small {:?}, large {:?}",
        small.0, large.0
    );
    assert_eq!(small.0, [2, 1, 1]);
    assert_eq!(large, small, "same work and local outlines");
}

// The same lot as a shop's and as the home of one household: the home has no kerb and no bay
// line, and its places are the shop's.
#[test]
fn a_homes_yard_has_neither_kerb_nor_bay_lines_and_keeps_its_places() {
    let look = |households: u32| {
        let mut core = street(2.0);
        let id = register_lot(&mut core);
        let mut manifest = core.allocator.registry.get(&id).unwrap().manifest.clone();
        let building = manifest.building.as_mut().unwrap();
        building.zone_type = Some(crate::assets::ZoneClass::Residential);
        building.household_capacity = Some(households);
        (core.allocator.registry).register("parking", manifest, String::new());
        let index = place(&mut core, &id, 0.0);
        built(&mut core);
        core.build_snapshot();
        let handle = handle(&core, index);
        let lines = core.parking.paint_publication();
        let lines: usize = lines.chunks.values().map(|chunk| chunk.rows().len()).sum();
        let places = core.parking.paint_lines(handle, |_| true).0;
        (core.lot_edge_stretches(handle).len(), lines, places, rings(&core, index))
    };
    let (home, flats) = (look(1), look(2));
    assert_eq!((home.0, home.1), (0, 0));
    assert!(flats.0 > 0 && flats.1 > 0);
    assert!(!home.2.is_empty());
    assert_eq!(home.2, flats.2);
    assert!(home.3[0].radii.iter().any(|&r| r > 0.0), "{:?}", home.3);
    let radii = |rings: &[OutlineRing]| rings.iter().flat_map(|r| r.radii.clone()).collect::<Vec<_>>();
    assert_eq!(radii(&home.3), radii(&flats.3), "the kerb is as round as the home's yard");
}

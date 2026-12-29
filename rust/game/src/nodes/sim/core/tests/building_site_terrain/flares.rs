// SPDX-License-Identifier: GPL-3.0-or-later

//! The flares of drives and walks at the street (`RENDER-108`) on the hillside fixture: they lie on
//! the ground as it is graded without them, near the ramp beside them, and off the road.

use super::hillside_kinds_fixtures::{
    CLIMBS, hillside_street, place_kind, register_kinds, tiles_about,
};
use super::*;
use crate::nodes::sim::core::tests::flares_fixtures::flares_of;
use crate::simulation::terrain::graded::{Level, bake_tiles};

// How far a flare's ground may lie off the ramp beside it, metres.
const OFF_RAMP_M: f64 = 0.15;

// The heights the site's tiles are baked to, as bits.
fn heights(core: &SimCore) -> Vec<u32> {
    let mut out = Vec::new();
    let tiles = tiles_about([-60.0, -70.0, 60.0, 70.0]);
    let (terrain, roadbed) = (&core.heightmap, &core.transit_network.roadbed);
    bake_tiles(
        terrain,
        roadbed,
        &core.allocator,
        &tiles,
        Level::Gl0,
        &mut out,
    )
    .unwrap();
    out.iter()
        .flat_map(|tile| tile.texels.iter().map(|texel| texel[0].to_bits()))
        .collect()
}

#[test]
fn flares_lie_on_the_ramp_beside_them_and_grade_nothing() {
    let ids = register_kinds(&mut test_core());
    let (mut flares, mut most) = (0, (0.0_f64, String::new()));
    for (climb, across) in CLIMBS
        .iter()
        .flat_map(|&climb| [(climb, 0.0), (climb, 0.1)])
    {
        for asset in &ids {
            let mut core = hillside_street(climb, across);
            register_kinds(&mut core);
            for side in [1.0, -1.0] {
                let _ = place_kind(&mut core, asset, side);
            }
            core.publish_pending_building_site_changes();
            core.prepare_site_queries();
            let found: Vec<_> = (0..core.allocator.buildings.len())
                .flat_map(|b| flares_of(&core, b))
                .collect();
            flares += found.len();
            for flare in &found {
                let to_road = flare.to_road();
                let seam = (flare.on_seam - flare.corner).normalized();
                let road = |p: Vector2| {
                    let at = p + to_road * ((flare.corner - p).dot(to_road) + 0.05);
                    f64::from(core.transit_network.roadbed.height_at(at.x, at.y).unwrap())
                };
                for p in flare.points(8) {
                    let inside = Vector2::new(p.x, p.y) - to_road * 0.03;
                    let along = (inside - flare.corner).dot(seam);
                    let ramp = inside - seam * (along + 0.03);
                    let [here, there] = [inside, ramp].map(|p| {
                        core.with_graded_surface(|surface, scratch| {
                            surface.surface_height_at(f64::from(p.x), f64::from(p.y), scratch)
                        })
                    });
                    // The street climbs beside the ramp, and the ramp with it, nearer the road more.
                    let rise = road(inside) - road(ramp);
                    let (low, high) = (there + rise.min(0.0), there + rise.max(0.0));
                    let off = (low - here).max(here - high).max(0.0);
                    if off > most.0 {
                        most = (
                            off,
                            format!("{asset} climb {climb} across {across} at {p:?}"),
                        );
                    }
                }
            }
            if climb == 0.12 || climb == 0.0 {
                let drawn = heights(&core);
                for site in &mut core.allocator.building_sites {
                    site.outline = None;
                }
                assert!(heights(&core) == drawn, "{asset}: a flare moved the ground");
            }
        }
    }
    println!(
        "{flares} flares, at most {:.3} m off the ramp: {}",
        most.0, most.1
    );
    assert!(flares > 50, "{flares} flares");
    assert!(
        most.0 <= OFF_RAMP_M,
        "{} m off the ramp: {}",
        most.0,
        most.1
    );
}

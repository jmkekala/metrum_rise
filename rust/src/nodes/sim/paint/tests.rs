// SPDX-License-Identifier: GPL-3.0-or-later

//! The zoning tool in the running game (`PARCEL-09`, `docs/parcels.md` sections 19.27 and 20):
//! why a resting pointer's free parcel stays empty (round X1). The drag's own tests are
//! `paint/drag/tests.rs` (round F3).

use crate::nodes::sim::core::SimCore;
use crate::nodes::sim::core::street_scene::{add_street, blank_world};
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::paint::holds;
use crate::simulation::parcels::types::Point;
use godot::prelude::Vector2;
use std::collections::BTreeMap;

fn mm(x: f64, z: f64) -> Point {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

// A town of four closed blocks in a blank 512 m world: streets at x = -120, 0, 120 and
// z = -100, 0, 100, drawn through the game's commit; the player's edits record undo.
fn town() -> SimCore {
    let mut core = blank_world(|_| {});
    for z in [-100.0, 0.0, 100.0] {
        add_street(
            &mut core,
            &[Vector2::new(-120.0, z), Vector2::new(120.0, z)],
        )
        .unwrap();
    }
    for x in [-120.0, 0.0, 120.0] {
        add_street(
            &mut core,
            &[Vector2::new(x, -100.0), Vector2::new(x, 100.0)],
        )
        .unwrap();
    }
    core.benchmark_mode = false;
    // the last commit's job: adopted outside the pools, as the frame adopts it
    core.adopt_book_and_seal_take();
    core
}

// A point the parcel `polygon` holds, in its frame: the average of its vertices, when it holds
// it (the parcels are near convex).
fn inside(polygon: &[Point]) -> Option<Point> {
    let n = polygon.len() as i64;
    let sum = polygon.iter().fold([0, 0], |s, p| [s[0] + p[0], s[1] + p[1]]);
    let c = [sum[0] / n, sum[1] / n];
    holds(polygon, c).then_some(c)
}

// Round T3's free house parcels north of a street (`lot_verdicts/tests.rs`): a blank world on
// ground rising `across` behind the street, the frozen pack with its kiosk, the large land north
// of the street filled with houses, the land south of it with industry.
fn verdict_town(across: f32) -> SimCore {
    use crate::nodes::sim::core::street_scene::plane;
    use crate::assets::test_pack::town_entries_with_kiosk;
    let mut core: SimCore = blank_world(|core| plane(core, Vector2::new(0.0, across)));
    core.replace_asset_registry(town_entries_with_kiosk().unwrap_or_else(|e| panic!("{e}")));
    add_street(&mut core, &[Vector2::new(-80.0, 0.0), Vector2::new(80.0, 0.0)]).unwrap();
    core.adopt_book_and_seal_take();
    crate::nodes::sim::city_tests::parcel_book::fixtures::fill(
        &mut core,
        LineValue::Land(LandUse::ResidentialLow),
        40.0,
        30.0,
    );
    // and row houses south of it: every house parcel takes a house on its generated plot
    // (`PARCEL-13` round P13c), while a row house leaves parcels too small for it alone. Round
    // UN2 (`PARCEL-42`): this was industry, whose parcels hold a factory alone since the grain
    // is sized for the largest factory
    crate::nodes::sim::city_tests::parcel_book::fixtures::fill(
        &mut core,
        LineValue::Land(LandUse::ResidentialMedium),
        40.0,
        -30.0,
    );
    core.adopt_book_and_seal_take();
    core
}

// The town of four closed blocks with the frozen pack, the south-west block filled with houses,
// then its south street's sidewalks set to `sides`: one side loses its sidewalk.
fn sidewalk_town(sides: crate::simulation::network::graph::SidewalkSides) -> SimCore {
    use crate::assets::test_pack::town_entries_with_kiosk;
    use crate::simulation::network::road_types::RoadAttributes;
    let mut core = town();
    core.replace_asset_registry(town_entries_with_kiosk().unwrap_or_else(|e| panic!("{e}")));
    crate::nodes::sim::city_tests::parcel_book::fixtures::fill(
        &mut core,
        LineValue::Land(LandUse::ResidentialLow),
        -60.0,
        -50.0,
    );
    let edge = crate::nodes::sim::city_tests::parcel_book::fixtures::edge_between(
        &core,
        (-120.0, -100.0),
        (0.0, -100.0),
    );
    let attributes = RoadAttributes::new(50, sides, true);
    let parking = Default::default();
    assert!(core.set_edge_cross_section_internal(edge as i32, 1, 1, None, parking, attributes));
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    core
}

// X1-5, Rust side: a pointer resting on each zoned free parcel reads the lot verdict `query lots`
// gives the same parcel, found by the parcel under the point: buildable parcels (none), parcels
// too small for any house (`noplot`) and, on ground rising 45 % behind the street, too steep
// (`Site(SiteSupportTieInInvalid)`); a point on a road finds no parcel. A street side whose
// sidewalk is removed after the paint keeps no free parcel (the store makes its block again and
// the cut offers none there), so no parcel of these towns refuses `NoSidewalk`: the reason's words
// are tested alone (`refusal_line`).
#[test]
fn a_resting_pointer_reads_why_a_free_parcel_stays_empty() {
    use crate::simulation::buildings::allocator::{BuildingSiteEnvironment, LandId, LandKind};
    use crate::simulation::network::graph::SidewalkSides;
    use std::collections::BTreeSet;
    let mut seen = BTreeSet::new();
    for (across, sidewalks) in [
        (0.0, None),
        (0.45, None),
        (0.0, Some(SidewalkSides::LEFT)),
        (0.0, Some(SidewalkSides::RIGHT)),
    ] {
        let mut core = match sidewalks {
            None => verdict_town(across),
            Some(sides) => sidewalk_town(sides),
        };
        let catalog = core.demand.shared_runtime_catalog();
        let env = BuildingSiteEnvironment {
            road_surface: &core.transit_network.roadbed,
            terrain: &core.heightmap,
            parcels: Some(&core.parcels),
        };
        let rows = (core.allocator)
            .lot_verdicts(core.config.zone_cell_m, &core.zone_profiles, &core.region_graph, &catalog, env);
        let queried: BTreeMap<u64, Option<String>> = (rows.into_iter())
            .filter(|r| matches!(LandId::from_raw(r.parcel).kind(), LandKind::Free(_)))
            .map(|r| (r.parcel, r.lot_refusal))
            .collect();
        let points: Vec<(u64, Point)> = (core.parcels.painted_blocks())
            .flat_map(|(_, entry)| {
                let free = entry.cut.free as usize;
                (0..free)
                    .filter(|&i| entry.cut.land_use[i].is_some())
                    .filter_map(|i| {
                        let p = inside(&entry.cut.parcels[i].polygon)?;
                        Some((entry.keys[i], [p[0] + entry.origin[0], p[1] + entry.origin[1]]))
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        assert!(!points.is_empty(), "zoned free parcels: {across} {sidewalks:?}");
        for (key, at) in points {
            let found = core.empty_parcel_at(at).expect("the parcel under a point of it");
            assert_eq!(found.key, key);
            assert_eq!(Some(&found.refusal), queried.get(&key), "parcel {key:#x}: as query lots");
            seen.insert(((across * 100.0) as i32, sidewalks.is_some(), found.refusal));
        }
        assert_eq!(core.empty_parcel_at(mm(-60.0, -100.0)), None, "a road holds no parcel");
    }
    eprintln!("X1 reasons seen: {seen:?}");
    let reasons: BTreeSet<Option<&str>> = seen.iter().map(|s| s.2.as_deref()).collect();
    assert!(reasons.contains(&None), "a buildable parcel: {seen:?}");
    assert!(reasons.contains(&Some("noplot")), "too small: {seen:?}");
    assert!(
        reasons.iter().flatten().any(|r| r.contains("Steep") || r.contains("TieIn")),
        "too steep: {seen:?}"
    );
}

// The player's words for each refusal a free parcel can give, decided in one place.
#[test]
fn each_refusal_has_the_players_words() {
    use super::refusal_line;
    for (refusal, words) in [
        ("noplot", "Too small for any building of this land use"),
        ("Site(SiteSupportTieInInvalid)", "Too steep for any building of this land use"),
        ("Site(SetbackRampTooSteep)", "Too steep for any building of this land use"),
        ("NoSidewalk", "No sidewalk on this side of the street"),
        ("DrivewayOffStreet", "A driveway here would miss the street"),
    ] {
        assert_eq!(refusal_line(refusal), words);
    }
    assert!(refusal_line("Site(Unknown)").contains("(Site(Unknown))"));
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The end of a turning circle with houses round it (`ROAD-149`, round CL3b): every edit after
//! which the circle no longer stands takes exactly the houses on its rim, counted by its preview;
//! its undo gives them back with their lots, families, cars and the money; the undo of the circle's
//! placing takes those built since; and people who are out, on the way home or at home meanwhile
//! are left in a sound city.

use super::*;
use crate::nodes::sim::core::RoadPreviewRequest;
use crate::nodes::sim::core::scenario::save_fixtures::{agent_states, differing_tables};
use crate::nodes::sim::core::road_commit::RoadCommitRequest;
use crate::nodes::sim::core::street_scene::move_in;
use crate::nodes::sim::core::tests::road_crosswalks_fixtures::products;
use crate::nodes::sim::core::tests::road_over_zoning_fixtures::parcel_land_state;
use crate::nodes::sim::core::tests::road_over_zoning::preview_fixtures::tool_context;
use crate::nodes::sim::core::tests::road_roundabouts_fixtures::graph_state;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::network::roundabouts::RoundaboutRequest;

const CASES: [(&str, f32); 3] = [(STREET_2L, 18.0), (STREET_2L, 30.0), (GRAVEL, 30.0)];

// The buildings, by handle.
fn handles_of(core: &SimCore, buildings: &[usize]) -> Vec<u64> {
    let handles = &core.allocator.building_handles;
    let mut bits: Vec<u64> = buildings.iter().map(|&b| handles.handle(b).to_bits()).collect();
    bits.sort_unstable();
    bits
}

fn standing(core: &SimCore) -> Vec<u64> {
    handles_of(core, &(0..core.allocator.buildings.len()).collect::<Vec<_>>())
}

// The buildings with their places, lots and bays, the land, every person's and family's home, and
// the money, bit for bit. A building is named by its place in the store: every removal's undo gives
// it a new handle there. The land's one hash of all agents is left out: `people` compares them.
fn homes(core: &mut SimCore) -> Vec<String> {
    let mut lines = parcel_land_state(core);
    let (head, agents) = lines[0].split_once("(\"agents\", ").expect("the agents' hash");
    lines[0] = without_lane_numbers(&format!("{head}{}", agents.split_once(')').unwrap().1));
    for (b, building) in core.allocator.buildings.iter().enumerate() {
        let handle = core.allocator.building_handles.handle(b).to_bits();
        lines.push(format!(
            "{b} {} {} {} {:x} {:?} {} {:?} {:?}",
            building.asset_id,
            building.edge_idx,
            building.side,
            building.frontage_t.to_bits(),
            (building.center_x.to_bits(), building.center_y.to_bits()),
            building.occupancy,
            building.parcel_id,
            core.parking.source_points(handle),
        ));
    }
    lines.extend((0..core.agents.len()).map(|i| format!("person {i} {}", core.agents.home_building[i])));
    let families = core.households.households.iter();
    lines.extend(families.map(|family| format!("family {}", family.home_building_id)));
    lines.push(format!("money {:x}", core.treasury.balance.to_bits()));
    lines
}

// The entrances' lanes are named by number, which a rebuilt road's lanes take anew: whether there is
// one is all that is compared.
fn without_lane_numbers(text: &str) -> String {
    let mut parts = text.split("_lane_");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (which, lane) = part.split_once(": ").expect("a lane's field");
        let end = lane.find(|c: char| !c.is_ascii_digit()).unwrap_or(lane.len());
        let some = lane[..end] != usize::MAX.to_string();
        out += &format!("_lane_{which}: {some}{}", &lane[end..]);
    }
    out
}

// The whole record of every person who is in a building: where they are, their car and its place.
fn people(core: &SimCore, inside: &[usize]) -> Vec<String> {
    (inside.iter()).map(|&i| format!("person {i}: {:?}", core.agents.agents.get(i))).collect()
}

fn inside(core: &SimCore) -> Vec<usize> {
    (0..core.agents.len()).filter(|&i| core.agents.transit[i] == TRANSIT_IN_BUILDING).collect()
}

// [`homes`], [`people`] and the roads with their pieces and lanes.
fn whole(core: &mut SimCore) -> Vec<String> {
    let mut lines = vec![graph_state(core), products(core)];
    lines.extend(homes(core));
    assert_eq!(inside(core).len(), core.agents.len(), "everybody is in a building");
    lines.extend(people(core, &inside(core)));
    lines
}

fn assert_same(now: &[String], was: &[String], what: &str) {
    assert_eq!(now.len(), was.len(), "{what}");
    for (k, (now, was)) in now.iter().zip(was).enumerate() {
        let at = now.bytes().zip(was.bytes()).take_while(|(a, b)| a == b).count();
        let cut = |text: &str| {
            let near = text.bytes().skip(at.saturating_sub(200)).take(400);
            String::from_utf8_lossy(&near.collect::<Vec<_>>()).into_owned()
        };
        assert!(now == was, "{what}: line {k} at {at}\n{}\n{}", cut(now), cut(was));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Bulldozed,
    DrawnOn,
}

// Ends the circle at `node`; the buildings its preview counts, by handle.
fn end_circle(core: &mut SimCore, node: u32, end: End) -> Vec<u64> {
    let centre = core.region_graph.node(node).pos;
    let mut shown = match end {
        End::Bulldozed => {
            let take = core.circle_take(node);
            assert_eq!(take.built.len(), take.buildings.len());
            let shown = handles_of(core, &take.buildings);
            assert_eq!(core.bulldoze_at_for_test((centre.x + 3.0, centre.z)).as_deref(), Some("Turning circle"));
            shown
        }
        End::DrawnOn => {
            let points = vec![centre, centre + Vector3::new(0.0, 0.0, 40.0)];
            let mut context = tool_context(core);
            let preview = context.preview_road(RoadPreviewRequest {
                surface_generation: context.view.surface_generation,
                points: points.clone(),
                fwd_lanes: 1,
                bkw_lanes: 1,
                snap_to_existing_roads: true,
                profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
                median: None,
                parking: RoadParking::NONE,
                attributes: RoadAttributes::DEFAULT,
            });
            let outcome = core.commit_road(
                RoadCommitRequest {
                    points,
                    fwd_lanes: 1,
                    bkw_lanes: 1,
                    snap_to_existing_roads: true,
                    profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
                    median: None,
                    parking: RoadParking::NONE,
                    attributes: RoadAttributes::DEFAULT,
                    preview: None,
                },
                std::time::Instant::now(),
                Default::default(),
            );
            assert!(outcome.committed, "{}", outcome.rejection_reason);
            preview.pieces.as_ref().expect("a complete preview").take.buildings.clone()
        }
    };
    assert_eq!(core.region_graph.node(node).turning_circle, None);
    shown.sort_unstable();
    shown
}

// The circle's houses are gone, and nothing else; no bay of theirs is left and nobody is in them.
// The land is read once the edit is published, as the game publishes it before anything else runs:
// until then the lots are those of the pieces before it, after every road's removal.
fn assert_only_the_rim_went(core: &mut SimCore, before: &[u64], rim: &[u64], what: &str) {
    let left: Vec<u64> = before.iter().copied().filter(|bits| !rim.contains(bits)).collect();
    assert_eq!(standing(core), left, "{what}");
    for &gone in rim {
        assert!(core.parking.source_points(gone).is_empty(), "{what}: a place that is gone");
    }
    let count = core.allocator.buildings.len();
    for i in 0..core.agents.len() {
        let at = core.agents.current_building[i];
        assert!(core.agents.transit[i] != TRANSIT_IN_BUILDING || at < count, "{what}: {i} in {at}");
    }
    publish(core);
    assert_references_consistent_on_parcels(core, what);
}

fn play_ten_minutes(core: &mut SimCore, what: &str) {
    core.time.speed_multiplier = 1.0;
    let end = core.time.absolute_slot() + 10 * SLOTS_PER_MINUTE;
    while core.time.absolute_slot() < end {
        core.step_frame(FRAME_DT_S);
    }
    settle(core);
    assert_references_consistent_on_parcels(core, what);
}

#[test]
fn a_circle_ended_takes_its_houses_and_undo_gives_them_back() {
    for (road, diameter_m) in CASES {
        for end in [End::Bulldozed, End::DrawnOn] {
            let what = format!("{road} {diameter_m} m {end:?}");
            let (mut core, node) = grown_circle(road, diameter_m, Vector2::ZERO);
            move_in(&mut core);
            settle(&mut core);
            let rim = handles_of(&core, &round_the_rim(&core));
            let (all, before) = (standing(&core), whole(&mut core));
            assert!(rim.len() >= 3 && rim.len() < all.len(), "{what}");

            // the same after a save and its load
            let path = temp_save_path("rim_houses_ending");
            let mut loaded = save_and_load(&mut core, &path);
            let _ = std::fs::remove_file(&path);
            settle(&mut loaded);
            let mut outcomes = Vec::new();
            for core in [&mut loaded, &mut core] {
                let rim = handles_of(core, &round_the_rim(core));
                let all = standing(core);
                let undo_records = core.undo_stack.len();
                assert_eq!(end_circle(core, node, end), rim, "{what}: the preview's houses");
                assert_eq!(core.undo_stack.len(), undo_records + 1, "{what}");
                assert_only_the_rim_went(core, &all, &rim, &what);
                publish(core);
                let left = core.allocator.buildings.iter();
                let mut left: Vec<_> = left
                    .map(|b| (b.center_x.to_bits(), b.center_y.to_bits(), b.occupancy, b.asset_id.clone()))
                    .collect();
                left.sort_unstable();
                outcomes.push((left, core.treasury.balance.to_bits()));
            }
            assert_eq!(outcomes[0], outcomes[1], "{what}: after a load");

            assert!(core.undo_action_internal(), "{what}: {:?}", core.undo_stack.len());
            settle(&mut core);
            assert_same(&whole(&mut core), &before, &format!("{what}, undone"));
            assert_houses_stand(&core, node, &format!("{what}, undone"));
            assert_references_consistent_on_parcels(&mut core, &format!("{what}, undone"));
        }
    }
}

// A city with a circle: one resident of its rim at home, one driving off, one driving home and a
// neighbour walking to a rim house. And the rim's houses.
fn people_about(diameter_m: f32, what: &str) -> (SimCore, u32, Vec<usize>) {
    let (mut core, node) = grown_circle(STREET_2L, diameter_m, Vector2::ZERO);
    let target = parking_lot(&mut core);
    let houses = round_the_rim(&core);
    let [_, out, back] =
        [0, 1, 2].map(|k| core.debug_add_parking_commuter(houses[k], target).expect("a home"));
    move_in(&mut core);
    let walker = neighbours(&core, node)[0];
    assert!(core.agents.request_parking_fixture_trip(back, target));
    core.agents.release_departure(back);
    follow(&mut core, back, 20_000, |core| arrived(core, back, target));
    for (agent, to) in [(out, target), (back, houses[2]), (walker, houses[0])] {
        assert!(core.agents.request_parking_fixture_trip(agent, to), "{what}");
        core.agents.release_departure(agent);
    }
    for _ in 0..150 {
        tick(&mut core);
    }
    for agent in [out, back, walker] {
        assert_ne!(core.agents.transit[agent], TRANSIT_IN_BUILDING, "{what}: {agent}");
    }
    (core, node, houses)
}

// The circle goes with [`people_about`]; ten minutes after it, and after its undo.
#[test]
fn people_out_and_at_home_when_a_circle_ends() {
    for diameter_m in [18.0, 30.0] {
        for end in [End::Bulldozed, End::DrawnOn] {
            for undone in [false, true] {
                let what = format!("{diameter_m} m {end:?}, undone {undone}");
                let (mut core, node, houses) = people_about(diameter_m, &what);
                let rim = handles_of(&core, &houses);
                let (all, before, at_home) = (standing(&core), homes(&mut core), inside(&core));
                let people_before = people(&core, &at_home);
                assert_eq!(end_circle(&mut core, node, end), rim, "{what}");
                assert_only_the_rim_went(&mut core, &all, &rim, &what);
                if undone {
                    publish(&mut core);
                    assert!(core.undo_action_internal(), "{what}");
                    publish(&mut core);
                    // those who are out have been sent on their way anew
                    assert_same(&homes(&mut core), &before, &what);
                    assert_same(&people(&core, &at_home), &people_before, &what);
                }
                publish(&mut core);
                play_ten_minutes(&mut core, &what);
            }
        }
    }
}

// The circle ended and given back, then a street joined to its road: after each, the residents of
// the rim's houses drive out and home as before.
#[test]
fn residents_drive_as_before_once_a_circle_is_given_back() {
    for (road, diameter_m) in CASES {
        for end in [End::Bulldozed, End::DrawnOn] {
            let what = format!("{road} {diameter_m} m {end:?}");
            let (mut core, node) = grown_circle(road, diameter_m, Vector2::ZERO);
            let people = residents(&mut core);
            for round in ["undone", "undone again"] {
                assert_eq!(end_circle(&mut core, node, end).len(), people.0.len(), "{what}");
                play_a_minute(&mut core);
                assert!(core.undo_action_internal(), "{what}");
                play_a_minute(&mut core);
                assert_houses_stand(&core, node, &format!("{what}, {round}"));
                all_drive(&mut core, node, &people, &format!("{what}, {round}"));
            }
            plain(&mut core, &[(0.0, 30.0), (60.0, 30.0)], attributes_of(road));
            play_a_minute(&mut core);
            all_drive(&mut core, node, &people, &format!("{what}, then joined"));
        }
    }
}

// A save made after the edit, at once or some frames later, plays ten minutes frame by frame as the
// city that was not saved: with the circle and its houses gone, and with a street joined to the road
// of a circle that stands. People are out and on their way home.
#[test]
fn a_save_after_the_edit_plays_on_as_the_city_itself() {
    for (diameter_m, frames) in [(18.0, 0), (30.0, 4)] {
        for end in [Some(End::Bulldozed), Some(End::DrawnOn), None] {
            let what = format!("{diameter_m} m {end:?} after {frames} frames");
            let (mut core, node, houses) = people_about(diameter_m, &what);
            match end {
                Some(end) => {
                    assert_eq!(end_circle(&mut core, node, end).len(), houses.len(), "{what}");
                }
                None => plain(&mut core, &[(0.0, 30.0), (60.0, 30.0)], attributes_of(STREET_2L)),
            }
            for _ in 0..frames {
                core.step_frame(FRAME_DT_S);
            }
            // The walker's trip was begun by hand, where the game would have noted a visitor's: a load
            // finds it by looking.
            core.rebuild_overdue_visits();
            let path = temp_save_path("rim_houses_after_the_edit");
            let mut loaded = save_and_load(&mut core, &path);
            let _ = std::fs::remove_file(&path);
            let left = if end.is_none() { houses.len() } else { 0 };
            assert_eq!([&core, &loaded].map(|core| round_the_rim(core).len()), [left; 2], "{what}");
            core.time.speed_multiplier = 1.0;
            loaded.time.speed_multiplier = 1.0;
            let (end, mut frame) = (core.time.absolute_slot() + 10 * SLOTS_PER_MINUTE, 0);
            while core.time.absolute_slot() < end {
                core.step_frame(FRAME_DT_S);
                loaded.step_frame(FRAME_DT_S);
                frame += 1;
                assert_eq!(agent_states(&loaded), agent_states(&core), "{what}, frame {frame}");
            }
            // One column of this table differs after every road edit until the next freight refresh
            // (`PARCEL-18`).
            let saves = [(&mut core, "live"), (&mut loaded, "resumed")].map(|(core, name)| {
                let path = temp_save_path(&format!("rim_houses_{name}"));
                core.save_game_settled_at(path.to_str().unwrap(), None, 0).unwrap();
                path
            });
            let differ = differing_tables(&saves[0], &saves[1]);
            assert!(differ.iter().all(|table| table == "scheduler_state"), "{what}: {differ:?}");
            let columns = saves.each_ref().map(|path| {
                let save = rusqlite::Connection::open(path).unwrap();
                let mut row = save.prepare("SELECT * FROM scheduler_state").unwrap();
                let names: Vec<String> = row.column_names().iter().map(|name| name.to_string()).collect();
                let values = |row: &rusqlite::Row| {
                    let of = |k| row.get::<_, rusqlite::types::Value>(k).unwrap();
                    Ok(names.iter().enumerate().map(|(k, name)| (name.clone(), of(k))).collect::<Vec<_>>())
                };
                row.query_row([], values).unwrap()
            });
            for (live, resumed) in columns[0].iter().zip(&columns[1]) {
                assert!(live == resumed || live.0 == "freight_route_validity", "{what}: {live:?} {resumed:?}");
            }
            println!("{what}: {frame} frames alike, tables that differ {differ:?}");
            for path in saves {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

type Edit = fn(&mut SimCore, u32, usize) -> bool;

// The other edits after which the circle may not stand, and the undo of its placing.
#[test]
fn every_end_of_a_circle_takes_its_houses() {
    let edits: [(&str, Edit); 3] = [
        ("one way", |core, _, side| {
            let attributes = RoadAttributes::of_edge(core.region_graph.edge(side));
            core.set_edge_cross_section_internal(side as i32, 1, 0, None, RoadParking::NONE, attributes)
        }),
        ("a border connection", |core, node, _| {
            core.set_border_connection_internal(node as i32);
            true
        }),
        ("the road bulldozed", |core, _, side| core.bulldoze_road_edge_for_test(side)),
    ];
    for (what, edit) in edits {
        let (mut core, node) = grown_circle(STREET_2L, 18.0, Vector2::ZERO);
        move_in(&mut core);
        settle(&mut core);
        let rim = handles_of(&core, &round_the_rim(&core));
        let before = whole(&mut core);
        let side = sole_edge_of(&core, node);
        assert!(edit(&mut core, node, side), "{what}");
        assert_eq!(core.region_graph.node(node).turning_circle, None, "{what}");
        let left = standing(&core);
        assert!(rim.iter().all(|bits| !left.contains(bits)), "{what}");
        publish(&mut core);
        assert_references_consistent_on_parcels(&mut core, what);
        assert!(core.undo_action_internal(), "{what}");
        settle(&mut core);
        assert_same(&whole(&mut core), &before, what);
    }

    // The zoning, then the placing: the houses built since go with the disc.
    let (mut core, node) = grown_circle(STREET_2L, 18.0, Vector2::ZERO);
    move_in(&mut core);
    settle(&mut core);
    let rim = handles_of(&core, &round_the_rim(&core));
    let all = standing(&core);
    assert!(core.undo_action_internal());
    assert_eq!(standing(&core), all);
    assert!(core.undo_action_internal());
    assert_eq!(core.region_graph.node(node).turning_circle, None);
    assert_only_the_rim_went(&mut core, &all, &rim, "the placing undone");
    play_ten_minutes(&mut core, "the placing undone");
}

// The Roundabout tool along the stem and at its far end: the preview counts what the click takes. No
// ring ends a circle: it replaces a junction of three roads or more, a circle's node has one, whose
// end there a ring leaves as it is, and a ring that would take the circle's room is refused, as
// is a second circle on its node.
#[test]
fn a_ring_beside_a_circle_takes_what_its_preview_counts() {
    let (mut core, node) = grown_circle(STREET_2L, 18.0, Vector2::ZERO);
    let (mut accepted, mut taken) = (0, 0);
    for z in [0.0, 30.0, 50.0, 60.0, 70.0, 76.0] {
        let view = core.roundabout_site_at(Vector3::new(0.0, 0.0, z), 1);
        let request = RoundaboutRequest { site: view.site, diameter_m: view.min_diameter_m };
        let Ok(verdict) = core.preview_roundabout_internal(request) else {
            continue;
        };
        let shown = handles_of(&core, &verdict.take.buildings);
        let (all, before) = (standing(&core), homes(&mut core));
        assert!(core.place_roundabout_internal(request), "{z}");
        let left = standing(&core);
        let gone: Vec<u64> = all.iter().copied().filter(|bits| !left.contains(bits)).collect();
        assert_eq!(gone, shown, "{z}");
        assert!(core.region_graph.node(node).turning_circle.is_some(), "{z}: the circle stands");
        accepted += 1;
        taken += gone.len();
        publish(&mut core);
        assert!(core.undo_action_internal());
        settle(&mut core);
        assert_same(&homes(&mut core), &before, &format!("{z}"));
    }
    println!("{accepted} rings accepted, which take {taken} houses");
    assert!(accepted > 0 && taken > 0);
}

// What the rim's corner figures compare with: how far a car's body corner runs over the walk
// beside the kerb cut at ordinary houses of a straight street, by the measure of
// `assert_over_the_disc`.
#[test]
fn a_car_corner_over_the_walk_at_an_ordinary_house() {
    let (mut core, _) = grown_circle(STREET_2L, 18.0, Vector2::ZERO);
    let target = parking_lot(&mut core);
    let on_the_axis = |core: &SimCore, b: usize| {
        let points = &core.region_graph.edge(core.allocator.buildings[b].edge_idx).physical_geometry;
        points.iter().all(|p| p.z.abs() < 0.01)
    };
    let houses: Vec<usize> = (0..core.allocator.buildings.len())
        .filter(|&b| b != target && on_the_axis(&core, b))
        .collect();
    assert!(houses.len() >= 3, "{houses:?}");
    let mut worst_m = 0.0f32;
    for &b in houses.iter().take(6) {
        let agent = core.debug_add_parking_commuter(b, target).expect("a home");
        let half_road_m = 0.5 * core.region_graph.edge(core.allocator.buildings[b].edge_idx).width;
        let paving = setback_paving(&core, b);
        let yard = core.allocator.building_sites[b].lot_footprint_world;
        let facing = core.allocator.buildings[b].facing_dir;
        let clear = |p: Vector2, slack_m: f32| {
            let off = |p: Vector2| paving.iter().map(|q| polygon_distance(p, q)).fold(f32::MAX, f32::min);
            p.y.abs() <= half_road_m
                || polygon_distance(p, &yard) <= slack_m
                || off(p) <= slack_m
                || (0..=25).any(|k| off(p - facing * (0.1 * k as f32)) <= slack_m)
        };
        let mut worst = [0.0f32; 2];
        for (leg, to) in [target, b].into_iter().enumerate() {
            assert!(core.agents.request_parking_fixture_trip(agent, to));
            core.agents.release_departure(agent);
            let trip = follow(&mut core, agent, 20_000, |core| arrived(core, agent, to));
            for &(point, nose, on_lane) in &trip.drawn {
                let centre = Vector2::new(core.allocator.buildings[b].center_x, 0.0);
                if on_lane || point.distance_to(centre) > 40.0 {
                    continue;
                }
                for (along, side) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                    let corner = point + nose * (along * 2.0) + nose.orthogonal() * (side * 0.85);
                    let over = (0..40).map(|k| 0.05 * k as f32).find(|&slack| clear(corner, slack));
                    worst[leg] = worst[leg].max(over.unwrap_or(2.0));
                }
            }
        }
        println!("ordinary house {b}: a corner {} m off the road and the drive out, {} m home", worst[0], worst[1]);
        worst_m = worst_m.max(worst[0]).max(worst[1]);
    }
    println!("at most {worst_m} m");
    assert!(worst_m < 2.0);
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The line before a church where it goes on along the street: its places, where they end, and what
//! an edit does to them.

use super::drawing_fixtures::{Drawn, assert_stands, ground, paved_yard, shoppers, town_at, walkers};
use super::*;
use crate::simulation::core::wait_line::PLACE_SPACING_M;
use crate::simulation::economy::agents::walker_gait::walker_look;
use crate::simulation::network::graph::{SidewalkSides, SidewalkWidths};
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::network::roadbed::BandKind;
use godot::prelude::{Vector2, Vector3};
use std::time::Instant;

type Point = (f32, f32);

fn road(core: &mut SimCore, from: Point, to: Point, attributes: RoadAttributes) {
    let outcome = core.commit_road(
        crate::nodes::sim::core::road_commit::RoadCommitRequest {
            points: vec![Vector3::new(from.0, 0.0, from.1), Vector3::new(to.0, 0.0, to.1)],
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: crate::simulation::network::road_edit::RoadProfile::FollowGround,
            median: None,
            parking: crate::simulation::network::graph::RoadParking::NONE,
            attributes,
            preview: None,
        },
        Instant::now(),
        Default::default(),
    );
    assert!(outcome.committed, "road {from:?} to {to:?}: {}", outcome.rejection);
}

// A road away from the town with sidewalks `width` metres wide.
fn sidewalks(width: f32) -> RoadAttributes {
    let sidewalk_widths = SidewalkWidths::new(width, width).unwrap();
    RoadAttributes { sidewalk_widths, ..RoadAttributes::DEFAULT }
}

// Open land with the street of the church, from z 420 to 640 at x 500, and that church, whose gate
// lies at z `gate` on the street's side of the greater x.
fn street_land(width: f32, gate: f32) -> (SimCore, usize) {
    let mut core = GrowthScenario::starter_town().core;
    register_church(&mut core);
    road(&mut core, (500.0, 420.0), (500.0, 640.0), sidewalks(width));
    core.place_service_building_internal(CHURCHYARD, 508.0, gate).unwrap();
    let church = core.allocator.buildings.iter().position(|b| b.asset_id == CHURCHYARD).unwrap();
    (core, church)
}

fn door_way(core: &SimCore, church: usize) -> [Vector2; 2] {
    let gate = &core.allocator.entrances[church];
    [gate.door_pos, gate.curb_pos]
}

fn length(line: &[Vector2]) -> f32 {
    line.windows(2).map(|w| w[0].distance_to(w[1])).sum()
}

// Checks what holds for every way: each place on a sidewalk, none nearer the one before it than a
// spacing but round a bend, the first a spacing behind the yard's last, each facing the next.
// Returns the places on the street.
fn assert_places(core: &SimCore, church: usize) -> Vec<Vector2> {
    let (yard, spots, _) = core.traced_street(church);
    let [door, kerb] = door_way(core, church);
    let last = door + (kerb - door).normalized() * ((yard - 1) as f32 * PLACE_SPACING_M);
    let mut before = last;
    for (k, &(at, faces)) in spots.iter().enumerate() {
        let band = core.transit_network.roadbed.band_at(at.x, at.y);
        assert_eq!(band, Some(BandKind::Sidewalk), "place {k} at {at}");
        let gap = at.distance_to(before);
        // Round the corner at the gate or of a block the way between two is no straight line.
        assert!(gap > 0.55, "place {k} stands {gap} m behind the next");
        let looks = faces.dot((before - at).normalized());
        assert!((faces.length() - 1.0).abs() < 1e-3 && (k == 0 || looks > 0.65), "place {k}: {looks}");
        before = at;
    }
    spots.iter().map(|&(at, _)| at).collect()
}

// How far places at `spots` lie from the middle of the street at x 500.
fn from_middle(spots: &[Vector2]) -> (f32, f32) {
    let off = spots.iter().map(|p| p.x - 500.0);
    off.fold((f32::INFINITY, 0.0), |(low, high): (f32, f32), x| (low.min(x), high.max(x)))
}

// On a street that ends the line stands in one row to the end, 0.35 m inside the lots' edge, a
// place each 0.8 m, towards the lower end; near that end it takes the other way.
#[test]
fn the_line_goes_along_the_street_to_its_dead_end() {
    for width in [1.5, 2.0, 4.0] {
        let (core, church) = street_land(width, 540.0);
        let spots = assert_places(&core, church);
        let [_, kerb] = door_way(&core, church);
        let carriageway = kerb.x - 500.0 - 0.5 * width;
        let (low, high) = from_middle(&spots);
        let stands = carriageway + width - 0.35;
        assert!((low - stands).abs() < 0.02 && (high - stands).abs() < 0.02, "{low} to {high}, not {stands}");
        assert!(spots.windows(2).all(|w| (w[0].y - w[1].y - PLACE_SPACING_M).abs() < 1e-3));
        // From the gate to the street's end, which its lanes fall short of by little.
        let metres = kerb.y - spots.last().unwrap().y;
        eprintln!("AID_STREET width={width} places={} metres={metres} end_z={}", spots.len(), spots.last().unwrap().y);
        assert!((spots.len() as f32 - metres / PLACE_SPACING_M).abs() <= 1.0);
        assert!(spots.last().unwrap().y < 430.0 && spots.last().unwrap().y > 419.0);
    }
}

// With fewer than ten places towards the lower end the line takes the other way, however long it is.
#[test]
fn a_line_near_the_lower_end_goes_the_other_way() {
    // A churchyard whose gate lies near the corner of its lot, as near that road as it may stand.
    let mut core = GrowthScenario::starter_town().core;
    let mut yard = churchyard(true);
    for anchor in yard.anchors.iter_mut().filter(|anchor| anchor.name == "main") {
        anchor.position[0] = -7.0;
    }
    register_yard(&mut core, yard);
    road(&mut core, (500.0, 420.0), (500.0, 640.0), sidewalks(4.0));
    let bare = RoadAttributes { sidewalks: SidewalkSides::NONE, ..RoadAttributes::DEFAULT };
    road(&mut core, (500.0, 480.0), (580.0, 480.0), bare);
    let lot = (484..520).find(|&z| core.place_service_building_internal(CHURCHYARD, 508.0, z as f32).is_ok());
    let spots = assert_places(&core, 0);
    let [_, kerb] = door_way(&core, 0);
    eprintln!("AID_OTHER_WAY lot={lot:?} kerb={kerb} places={}", spots.len());
    assert!(spots.len() > 100 && spots.windows(2).all(|w| w[1].y > w[0].y), "it goes to the upper end");
}

// Round a block of streets: the line takes every corner on its own side, crosses no carriageway
// and ends before its own gate.
#[test]
fn the_line_goes_round_the_block_and_ends_at_its_gate() {
    for width in [1.5, 4.0] {
        let (mut core, church) = street_land(width, 530.0);
        for (from, to) in [((500.0, 480.0), (580.0, 480.0)), ((580.0, 480.0), (580.0, 580.0)), ((580.0, 580.0), (500.0, 580.0))] {
            road(&mut core, from, to, sidewalks(width));
        }
        // Arms out of the block at two corners: they have crossings, and the line has none.
        road(&mut core, (580.0, 480.0), (660.0, 480.0), sidewalks(width));
        let spots = assert_places(&core, church);
        let inside = |p: &Vector2| p.x > 500.0 && p.x < 580.0 && p.y > 480.0 && p.y < 580.0;
        assert!(spots.iter().all(inside), "it leaves its block");
        let far = |x: f32, y: f32| spots.iter().map(|p| p.distance_to(Vector2::new(x, y))).fold(f32::INFINITY, f32::min);
        for (x, y) in [(500.0, 480.0), (580.0, 480.0), (580.0, 580.0), (500.0, 580.0)] {
            assert!(far(x, y) < 14.0, "it misses the corner ({x}, {y})");
        }
        let [_, kerb] = door_way(&core, church);
        let end = spots.last().unwrap().distance_to(kerb);
        eprintln!("AID_BLOCK width={width} places={} metres={} end={end}", spots.len(), length(&spots));
        assert!(end > 1.0 && end < 3.5, "it ends {end} m from its gate");
        assert!((spots.len() as f32 - length(&spots) / PLACE_SPACING_M).abs() < 4.0);
        for (i, a) in spots.iter().enumerate() {
            assert!(spots[..i].iter().all(|b| a.distance_to(*b) > 0.55), "two at place {i}");
        }
    }
}

// Where the road round the corner has no sidewalk on the line's side, and where the street's own
// goes on beyond a crossing only, the line ends at the corner.
#[test]
fn the_line_ends_where_no_sidewalk_goes_on() {
    let (mut core, church) = street_land(2.0, 530.0);
    let bare = RoadAttributes { sidewalks: SidewalkSides::NONE, ..RoadAttributes::DEFAULT };
    road(&mut core, (500.0, 480.0), (580.0, 480.0), bare);
    let spots = assert_places(&core, church);
    let end = spots.last().unwrap().y;
    assert!(spots.len() >= 40 && end > 480.0 && end < 500.0, "{} places to {end}", spots.len());
    // A sidewalk on the far side only is reached over the carriageway alone.
    let (mut core, church) = street_land(2.0, 530.0);
    let far_side = RoadAttributes { sidewalks: SidewalkSides::LEFT, ..RoadAttributes::DEFAULT };
    road(&mut core, (500.0, 480.0), (580.0, 480.0), far_side);
    let spots = assert_places(&core, church);
    let end = spots.last().unwrap().y;
    assert!(end > 480.0 && end < 500.0, "to {end}");
}

// On a gravel road the line stands on its walkway as on any sidewalk.
#[test]
fn a_gravel_road_is_a_street_like_any_other() {
    let mut core = GrowthScenario::starter_town().core;
    register_church(&mut core);
    road(&mut core, (500.0, 420.0), (500.0, 640.0), RoadAttributes { gravel: true, ..sidewalks(2.0) });
    core.place_service_building_internal(CHURCHYARD, 508.0, 540.0).unwrap();
    let (_, spots, _) = core.traced_street(0);
    assert!(spots.len() > 100);
    for (at, _) in spots {
        let band = core.transit_network.roadbed.band_at(at.x, at.y);
        assert!(band.is_some_and(|band| band != BandKind::Carriageway), "{band:?} at {at}");
    }
}

// The line of a morning longer than the yard, and what stands and walks by it: everybody in line
// has one place, and the inspector marks it there; the way is kept, not traced a snapshot. After a
// save and a load the same people stand at the same places.
#[test]
fn a_long_line_stands_on_the_street_and_is_kept() {
    let mut town = town_at(9 * 60 + 45);
    let core = &mut town.core;
    let church = lines(core).into_iter().max_by_key(|(_, line)| line.len()).unwrap().0;
    let waiting = shoppers(core, church).len();
    let drawn = walkers(&core.build_snapshot());
    let standing = assert_stands(core, &drawn, church);
    let traced = core.traced_street(church);
    let on_street = standing - traced.0;
    eprintln!("AID_LONG waiting={waiting} yard={} street={on_street}", traced.0);
    assert!(standing == waiting && on_street >= 5);
    assert_eq!(core.kept_street(church).as_ref(), Some(&traced));
    let work = core.street_lines().ways.work;
    for _ in 0..50 {
        core.build_snapshot();
    }
    assert_eq!(core.street_lines().ways.work, work, "nothing is traced or compared a snapshot");

    let path = std::env::temp_dir().join(format!("metrum-aid-street-{}.sqlite", std::process::id()));
    core.save_game_internal(path.to_str().unwrap(), None).unwrap();
    let mut loaded = GrowthScenario::starter_town();
    register_yard(&mut loaded.core, paved_yard());
    loaded.core.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    let after = walkers(&loaded.core.build_snapshot());
    assert_eq!(assert_stands(&loaded.core, &after, church), standing);
    let again = loaded.core.traced_street(church);
    assert_eq!((again.0, again.1), (traced.0, traced.1), "the same places after a load");
}

// A road edit elsewhere leaves the way as it is and traces nothing; one on the street gives the
// way that a fresh trace gives, and so does its undo.
#[test]
fn only_an_edit_of_the_street_traces_the_way_again() {
    let mut town = town_at(9 * 60 + 45);
    let core = &mut town.core;
    let church = lines(core).into_iter().max_by_key(|(_, line)| line.len()).unwrap().0;
    core.build_snapshot();
    let first = core.kept_street(church).expect("a line on the street");
    let traces = core.street_lines().ways.work[0];
    road(core, (500.0, 420.0), (500.0, 640.0), RoadAttributes::DEFAULT);
    core.build_snapshot();
    assert_eq!(core.kept_street(church).as_ref(), Some(&first));
    assert_eq!(core.street_lines().ways.work[0], traces, "an edit elsewhere traces nothing");
    // A new road that leaves the street on the line's side among its places.
    let [at, lots] = {
        let gate = &core.allocator.entrances[church];
        [first.1[first.1.len().min(120) - 1].0, gate.door_pos - gate.curb_pos]
    };
    let up = if lots.y > 0.0 { 1.0 } else { -1.0 };
    road(core, (at.x, 0.0), (at.x, 90.0 * up), RoadAttributes::DEFAULT);
    core.build_snapshot();
    let edited = core.kept_street(church).unwrap();
    assert_eq!(edited, core.traced_street(church));
    assert_ne!(edited.1, first.1, "the line follows the new corner");
    assert!(core.street_lines().ways.work[0] > traces);
    assert!(core.undo_action_internal());
    core.build_snapshot();
    let undone = core.kept_street(church).unwrap();
    assert_eq!(undone, core.traced_street(church));
    assert_eq!(undone.1, first.1);
}

// Every frame of the morning into the hand-out along a street with a line: nobody jumps, nobody
// on foot walks through somebody who stands, and those who come to the gate from the other side
// walk along the line to its end.
#[test]
fn walkers_pass_the_line_on_the_street_at_the_roads_side() {
    let mut town = town_at(9 * 60 + 20);
    let core = &mut town.core;
    core.time.speed_multiplier = 1.0;
    // A drawn walker is told by its look, and two residents may have the same: each gets its own.
    let mut looks = std::collections::HashSet::new();
    for seed in &mut core.agents.schedule_seed {
        while !looks.insert(walker_look(*seed).to_bits()) {
            *seed = seed.wrapping_add(1);
        }
    }
    let church = lines(core).into_iter().max_by_key(|(_, line)| line.len()).unwrap().0;
    let places: Vec<Vector2> = core.traced_street(church).1.iter().map(|spot| spot.0).collect();
    // Where each is drawn, how much it stands, and where it would be drawn without the line.
    let mut last = HashMap::<u32, (Vector2, f32, Option<Vector2>)>::new();
    let (mut followed, mut beside, mut walked_out) = (0, 0, 0);
    let (mut furthest, mut nearest) = ((0.0_f32, String::new()), (f32::INFINITY, String::new()));
    let (mut most, mut jumped_alone) = (0, 0);
    while core.time.minute_of_day < 10 * 60 + 20 {
        core.step_frame(FRAME_DT_S);
        let drawn = walkers(&core.build_snapshot());
        let (minute, waiting) = (core.time.minute_of_day, shoppers(core, church).len());
        most = most.max(waiting);
        let reach = &places[..waiting.min(places.len())];
        let near: Vec<_> = (drawn.iter())
            .filter(|d| reach.iter().any(|p| p.distance_to(ground(d.at)) < 2.5))
            .collect();
        let agent_of: HashMap<u32, usize> = (0..core.agents.len())
            .map(|i| (walker_look(core.agents.schedule_seed[i]).to_bits(), i))
            .collect();
        let alone = |d: &Drawn| {
            let row = core.walker_row(*agent_of.get(&d.look.to_bits())?)?.1;
            Some(Vector2::new(row[3], row[11]))
        };
        let mut now = HashMap::new();
        let mut twice = Vec::new();
        for d in &near {
            if now.insert(d.look.to_bits(), (ground(d.at), d.stands, alone(d))).is_some() {
                twice.push(d.look.to_bits());
            }
        }
        twice.iter().for_each(|look| {
            now.remove(look);
        });
        let on_street = |at: Vector2| reach.iter().any(|p| p.distance_to(at) < 0.05);
        let standing: Vec<_> = near.iter().filter(|d| d.stands == 1.0 && on_street(ground(d.at))).collect();
        for d in near.iter().filter(|d| d.stands == 0.0) {
            for stands in &standing {
                let gap = ground(stands.at).distance_to(ground(d.at));
                beside += usize::from(gap < 1.5);
                if gap < nearest.0 {
                    nearest = (gap, format!("{} by {} at {minute}", ground(d.at), ground(stands.at)));
                }
            }
        }
        for (look, &(at, stands, own)) in &now {
            if let Some(&(before, stood, owned)) = last.get(look) {
                followed += 1;
                // A walker's own side may jump as those around it change; that is not the line's.
                let own = own.zip(owned).map_or(0.0, |(a, b)| a.distance_to(b));
                if own > 0.2 {
                    jumped_alone += 1;
                    continue;
                }
                walked_out += usize::from(stands == 0.0 && stood == 0.0 && at != before);
                if at.distance_to(before) > furthest.0 {
                    let what = format!("{before} to {at} at {minute}, stood {stood} now {stands}");
                    furthest = (at.distance_to(before), what);
                }
            }
        }
        last = now;
    }
    eprintln!("AID_PASS most={most} jumped_alone={jumped_alone} followed={followed} walked={walked_out} beside={beside} furthest={furthest:?} nearest={nearest:?}");
    assert!(followed > 1_000 && beside > 0);
    assert!(furthest.0 < 0.2, "{furthest:?} in a frame");
    assert!(nearest.0 > 0.5, "{nearest:?}");
}

// A neighbour's gate and drive stay free, and the line goes on behind them; without the
// neighbour the way is the old one again.
#[test]
fn a_neighbours_gate_stays_free() {
    let (mut core, church) = street_land(2.0, 580.0);
    let before = core.traced_street(church);
    core.place_service_building_internal(CHURCHYARD, 508.0, 500.0).unwrap();
    let church = core.allocator.buildings.iter().enumerate().filter(|(_, b)| b.asset_id == CHURCHYARD);
    let church = church.max_by(|a, b| a.1.center_y.total_cmp(&b.1.center_y)).unwrap().0;
    let neighbour = 1 - church;
    let gate = core.allocator.entrances[neighbour].curb_pos;
    let spots = assert_places(&core, church);
    let nearest = spots.iter().map(|p| (p.y - gate.y).abs()).fold(f32::INFINITY, f32::min);
    assert!((1.0..2.0).contains(&nearest), "{nearest} m from the gate");
    assert!(spots.first().unwrap().y > gate.y && spots.last().unwrap().y < gate.y);
    assert!(spots.len() < before.1.len());
    assert!(core.bulldoze_building(neighbour));
    let after = core.traced_street(0);
    assert_eq!((after.0, after.1), (before.0, before.1));
}

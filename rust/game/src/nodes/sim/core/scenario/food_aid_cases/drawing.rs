// SPDX-License-Identifier: GPL-3.0-or-later

//! The line before a church as the render snapshot draws it: who stands where, who walks there
//! and past it, and what it costs.

use super::*;
use crate::nodes::sim::render::agent_inspection::agent_position;
use crate::simulation::economy::agents::walker_gait::walker_look;
use godot::prelude::Vector2;
use super::drawing_fixtures::{
    Drawn, along, assert_stands, ground, paved_yard, shoppers, town_at, town_with, walkers, way_of,
};

// Before the hand-out both churches' lines stand on their paved ways, the same after a save and a
// load; with a church gone its line is gone, and an undo brings it back.
#[test]
fn the_line_stands_on_the_churchs_paved_way() {
    let mut town = town_at(9 * 60 + 45);
    let core = &mut town.core;
    let churches: Vec<_> = (0..core.allocator.buildings.len())
        .filter(|&i| core.allocator.buildings[i].asset_id == CHURCHYARD)
        .collect();
    let snapshot = core.build_snapshot();
    let drawn = walkers(&snapshot);
    let stand: Vec<_> = churches.iter().map(|&church| assert_stands(core, &drawn, church)).collect();
    let in_line: Vec<_> = churches.iter().map(|&church| shoppers(core, church).len()).collect();
    let (in_view, seen) = core.snapshot_line_work();
    eprintln!("AID_DRAWN in_line={in_line:?} stand={stand:?} lines={in_view} seen={seen}");
    assert!(stand.iter().filter(|&&n| n > 0).count() >= 2, "two churches have a line");
    assert!(stand.iter().any(|&n| n >= 3));
    assert_eq!(in_view, 2);

    let path = std::env::temp_dir().join(format!("metrum-aid-drawn-{}.sqlite", std::process::id()));
    core.save_game_internal(path.to_str().unwrap(), None).unwrap();
    let mut loaded = GrowthScenario::starter_town();
    register_yard(&mut loaded.core, paved_yard());
    loaded.core.load_game_internal(path.to_str().unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    let after = walkers(&loaded.core.build_snapshot());
    let standing = |drawn: &[Drawn]| {
        let mut standing: Vec<_> = drawn.iter().copied().filter(|d| d.stands == 1.0).collect();
        // Two people may look alike: then by their place.
        standing.sort_unstable_by(|a, b| a.look.total_cmp(&b.look).then(a.at.x.total_cmp(&b.at.x)));
        standing
    };
    assert_eq!(standing(&after), standing(&drawn), "the same line after a load");

    let core = &mut town.core;
    let church = churches[stand.iter().position(|&n| n >= 3).unwrap()];
    let way = way_of(core, church);
    let there = |core: &mut SimCore| {
        let drawn = walkers(&core.build_snapshot());
        drawn.iter().filter(|d| d.stands == 1.0 && way.iter().any(|p| p.distance_to(ground(d.at)) < 3.0)).count()
    };
    let before = there(core);
    assert!(before >= 3);
    assert!(core.bulldoze_building(church));
    assert_eq!(there(core), 0, "nobody stands where the church was");
    assert!(core.undo_action_internal());
    let back = core.build_snapshot();
    let church = lines(core).into_iter().max_by_key(|(_, line)| line.len()).unwrap().0;
    assert!(assert_stands(core, &walkers(&back), church) >= 3);
}

// The road before a church taken away: nobody stands there any more.
#[test]
fn the_line_is_gone_with_the_road_before_the_church() {
    let mut town = town_at(9 * 60 + 45);
    let core = &mut town.core;
    let church = lines(core).into_iter().max_by_key(|(_, line)| line.len()).unwrap().0;
    let drawn = walkers(&core.build_snapshot());
    assert!(assert_stands(core, &drawn, church) >= 3);
    let way = way_of(core, church);
    let edge = core.allocator.buildings[church].edge_idx;
    assert!(core.bulldoze_road_edge_for_test(edge));
    let drawn = walkers(&core.build_snapshot());
    let left = drawn.iter().filter(|d| {
        d.stands == 1.0 && (0..40).filter_map(|k| along(&way, k as f32 * 0.4)).any(|p| p.distance_to(ground(d.at)) < 0.5)
    });
    assert_eq!(left.count(), 0);
}

// Without anybody bound for a church, and with the camera elsewhere, the snapshot holds nothing
// more and looks at nobody.
#[test]
fn a_line_costs_nothing_where_nobody_waits_or_looks() {
    let mut town = town_at(3 * 60);
    let core = &mut town.core;
    assert!((0..2).all(|church| core.households.aid_lines.bound(church) == 0));
    let drawn = walkers(&core.build_snapshot());
    assert!(drawn.iter().all(|d| d.stands == 0.0));
    assert_eq!(core.snapshot_line_work(), (0, 0));
    while core.time.minute_of_day < 9 * 60 + 45 {
        core.step_frame(FRAME_DT_S);
    }
    core.build_snapshot();
    let (in_view, seen) = core.snapshot_line_work();
    assert!(in_view == 2 && seen > 0);
    let church = &core.allocator.buildings[0];
    let far = (church.center_x + 5_000.0, church.center_y + 5_000.0);
    core.camera_aabb = (far.0, far.0 + 50.0, far.1, far.1 + 50.0);
    core.build_snapshot();
    assert_eq!(core.snapshot_line_work(), (0, 0));
}

// Every frame of a morning into the hand-out, each walker near a church is followed by its
// clothes: nobody jumps on the way to the line, in it as it moves up, or away from it, nobody on
// foot comes nearer another than half a body, and nobody in line vanishes before its turn.
#[test]
fn nobody_jumps_on_the_way_to_the_line_in_it_or_from_it() {
    let mut town = town_at(9 * 60 + 40);
    let core = &mut town.core;
    // As the player sees it at 1x: a frame moves a walker some 7 cm.
    core.time.speed_multiplier = 1.0;
    let churches: Vec<_> = lines(core).into_iter().map(|(church, _)| church).collect();
    let ways: Vec<_> = churches.iter().map(|&church| way_of(core, church)).collect();
    let near = |at: Vector2| {
        ways.iter().any(|way| {
            (0..80).filter_map(|k| along(way, k as f32 * 0.25)).any(|p| p.distance_to(at) < 2.0)
        })
    };
    // Where each is drawn, how much it stands, and where it would be drawn without the line.
    let mut last = HashMap::<u32, (Vector2, f32, Option<Vector2>)>::new();
    let mut jumped_alone = 0;
    let (mut followed, mut stepping, mut closest) = (0, 0, f32::INFINITY);
    let mut furthest = (0.0_f32, String::new());
    while core.time.minute_of_day < 10 * 60 + 15 {
        core.step_frame(FRAME_DT_S);
        let drawn = walkers(&core.build_snapshot());
        let agent_of: HashMap<u32, usize> = (0..core.agents.len())
            .map(|i| (walker_look(core.agents.schedule_seed[i]).to_bits(), i))
            .collect();
        let alone = |d: &Drawn| {
            let row = core.walker_row(*agent_of.get(&d.look.to_bits())?)?.1;
            Some(Vector2::new(row[3], row[11]))
        };
        let mut now = HashMap::new();
        let mut twice = Vec::new();
        for d in drawn.iter().filter(|d| near(ground(d.at))) {
            if now.insert(d.look.to_bits(), (ground(d.at), d.stands, alone(d))).is_some() {
                twice.push(d.look.to_bits());
            }
        }
        twice.iter().for_each(|look| {
            now.remove(look);
        });
        for (look, &(at, stands, own)) in &now {
            if let Some(&(before, stood, owned)) = last.get(look) {
                followed += 1;
                // A walker's own side may jump as those around it change (`ROAD-156`); that is not
                // the line's.
                if own.zip(owned).is_some_and(|(a, b)| a.distance_to(b) > 0.2) {
                    jumped_alone += 1;
                    continue;
                }
                stepping += usize::from(stands > 0.0 && stands < 1.0);
                let moved = at.distance_to(before);
                if moved > furthest.0 {
                    let agent = agent_of.get(look).copied();
                    let minute = core.time.minute_of_day;
                    let transit = agent.map(|i| core.agents.transit[i]);
                    let church = agent.map(|i| core.agents.target_building[i]);
                    let what = format!(
                        "{before} to {at} at {minute}, stood {stood} now {stands}, {transit:?} for {church:?}"
                    );
                    furthest = (moved, what);
                }
            }
        }
        let standing: Vec<_> = now.values().filter(|(_, stands, _)| *stands == 1.0).collect();
        for (i, a) in standing.iter().enumerate() {
            for b in &standing[..i] {
                closest = closest.min(a.0.distance_to(b.0));
            }
        }
        last = now;
    }
    eprintln!("AID_FOLLOWED frames_of_walkers={followed} stepping={stepping} jumped_alone={jumped_alone} furthest={furthest:?} closest={closest:.3}");
    assert!(followed > 1_000 && stepping > 0);
    // Twice a walker's fastest pace over a frame: some have a longer way to draw.
    assert!(jumped_alone <= 5, "{jumped_alone} jumps that are not the line's");
    assert!(furthest.0 < 0.2, "{furthest:?} in a frame");
    assert!(closest > 0.5, "{closest} m between two who stand");
}

// The churchyard with steps before its door (`RENDER-149`): 0.6 m high for a metre, then a flight
// to the ground 2.4 m out.
const STEPS: [[f32; 2]; 3] = [[0.0, 0.6], [1.0, 0.6], [2.4, 0.0]];

// How high somebody drawn `far` metres from the door stands above the ground.
fn step_m(far: f32) -> f32 {
    if far < 1.0 { 0.6 } else { (0.6 * (2.4 - far) / 1.4).max(0.0) }
}

// Two towns, one's churches with steps before the door. The people in line and those walking to
// and from the church stand on the steps by their distance from the door, on the ground past them;
// everybody else stands as in the town without, and the city and its save are the same.
#[test]
fn people_at_a_door_with_steps_stand_on_them_and_the_city_is_the_same() {
    let mut stepped = paved_yard();
    let main = stepped.anchors.iter_mut().find(|a| a.name == "main").unwrap();
    main.steps = STEPS.to_vec();
    let mut plain = town_at(9 * 60 + 40);
    let mut town = town_with(stepped, 9 * 60 + 40);
    let doors: Vec<_> = lines(&town.core)
        .into_iter()
        .map(|(church, _)| town.core.allocator.entrances[church].door_pos)
        .collect();
    let (mut on_landing, mut on_flight, mut walking, mut past) = (0, 0, 0, 0);
    while town.core.time.minute_of_day < 10 * 60 + 10 {
        town.core.step_frame(FRAME_DT_S);
        plain.core.step_frame(FRAME_DT_S);
        let drawn = walkers(&town.core.build_snapshot());
        let flat = walkers(&plain.core.build_snapshot());
        assert_eq!(drawn.len(), flat.len());
        for (d, f) in drawn.iter().zip(&flat) {
            assert_eq!((ground(d.at), d.faces, d.look), (ground(f.at), f.faces, f.look));
            let far = doors.iter().map(|door| door.distance_to(ground(d.at))).fold(f32::INFINITY, f32::min);
            let up = d.at.y - f.at.y;
            assert!((up - step_m(far)).abs() < 1e-3, "{up} m up, {far} m from the door");
            on_landing += usize::from(far < 1.0);
            on_flight += usize::from((1.0..2.4).contains(&far));
            walking += usize::from(far < 2.4 && d.stands == 0.0);
            past += usize::from((2.4..6.0).contains(&far));
        }
    }
    eprintln!("STEPS_DRAWN landing={on_landing} flight={on_flight} walking={walking} past={past}");
    assert!(on_landing > 0 && on_flight > 0 && walking > 0 && past > 0);
    // The inspector's marker of the first in line stands where it is drawn.
    let (church, line) = lines(&town.core).into_iter().max_by_key(|(_, line)| line.len()).unwrap();
    assert!(!line.is_empty());
    let first = shoppers(&town.core, church)[0];
    let marker = [&town.core, &plain.core].map(|core| agent_position(core, first).y);
    assert!((marker[0] - marker[1] - 0.6).abs() < 1e-3, "{marker:?}");

    let saved = |town: &mut GrowthScenario, tag: &str| {
        let path = std::env::temp_dir().join(format!("metrum-steps-{tag}-{}.sqlite", std::process::id()));
        // Both at one second: a save carries its clock time.
        town.core.save_game_settled_at(path.to_str().unwrap(), None, 0).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        bytes
    };
    assert!(saved(&mut town, "with") == saved(&mut plain, "without"), "the saves differ");
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `drawing` that other test modules use too.

use crate::assets::asset::AssetManifest;
use crate::nodes::sim::core::RenderSnapshot;
use crate::nodes::sim::core::frame::FRAME_DT_S;
use crate::nodes::sim::core::scenario::GrowthScenario;
use crate::nodes::sim::core::scenario::cemetery_fixtures::{CHURCHYARD, churchyard, with_yards};
use crate::nodes::sim::core::scenario::cemetery_fixtures::register_yard;
use crate::nodes::sim::core::state::SimCore;
use crate::nodes::sim::render::agent_inspection::agent_position;
use crate::simulation::core::wait_line::PLACE_SPACING_M;
use crate::simulation::economy::agents::walker_gait::walker_look;
use godot::prelude::{Vector2, Vector3};

// The churchyard with its door joined to the street by a paved walk with two bends.
pub(super) fn paved_yard() -> AssetManifest {
    let mut yard = churchyard(true);
    for vertices in [
        [[-1.0, 7.1], [1.0, 7.1], [1.0, 11.0], [-1.0, 11.0]],
        [[-7.0, 9.0], [-1.0, 9.0], [-1.0, 11.0], [-7.0, 11.0]],
        [[-7.0, 11.0], [-5.0, 11.0], [-5.0, 15.0], [-7.0, 15.0]],
    ] {
        let surface = serde_json::json!({
            "material": "concrete", "name": format!("walk {}", yard.site_surfaces.len()),
            "vertices": vertices,
        });
        yard.site_surfaces.push(serde_json::from_value(surface).unwrap());
    }
    yard
}

// A town of two such churches, every family without food or money, run to `minute`.
pub(super) fn town_at(minute: u16) -> GrowthScenario {
    town_with(paved_yard(), minute)
}

pub(super) fn town_with(yard: AssetManifest, minute: u16) -> GrowthScenario {
    let mut land = GrowthScenario::starter_town();
    register_yard(&mut land.core, yard);
    let mut town = with_yards(land, CHURCHYARD);
    town.run_days(10);
    for household in &mut town.core.households.households {
        household.budget = 0.0;
        household.stock = 0.0;
        household.stock_days = 0.0;
    }
    while town.core.time.minute_of_day < minute {
        town.core.step_frame(FRAME_DT_S);
    }
    town
}

// A drawn walker: where, which way it faces, its walk phase and how much it stands, its clothes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Drawn {
    pub(super) at: Vector3,
    pub(super) faces: Vector2,
    pub(super) stands: f32,
    pub(super) look: f32,
}

pub(super) fn walkers(snapshot: &RenderSnapshot) -> Vec<Drawn> {
    let mut keys: Vec<_> = snapshot.pedestrian_transforms.keys().copied().collect();
    keys.sort_unstable();
    let rows = keys.iter().flat_map(|key| snapshot.pedestrian_transforms[key].as_chunks::<16>().0);
    rows.map(|row| Drawn {
        at: Vector3::new(row[3], row[7], row[11]),
        faces: Vector2::new(row[2], row[10]).normalized(),
        stands: row[12].floor() / 16.0,
        look: row[13],
    })
    .collect()
}

pub(super) fn ground(at: Vector3) -> Vector2 {
    Vector2::new(at.x, at.z)
}

pub(super) fn way_of(core: &SimCore, church: usize) -> Vec<Vector2> {
    let way = core.allocator.walk_ways.way(church).to_vec();
    assert!(way.len() > 3, "the way has bends: {way:?}");
    way
}

// The point `d` metres along `way`, `None` past its end.
pub(super) fn along(way: &[Vector2], mut d: f32) -> Option<Vector2> {
    for w in way.windows(2) {
        let leg = w[0].distance_to(w[1]);
        if d <= leg + 1e-3 {
            return Some(w[0] + (w[1] - w[0]) * (d / leg));
        }
        d -= leg;
    }
    None
}

pub(super) fn shoppers(core: &SimCore, church: usize) -> Vec<usize> {
    let line = core.households.aid_lines.get(church).map_or(Vec::new(), |line| line.line.iter().collect());
    line.iter()
        .map(|&(family, _)| {
            let hid = core.households.handles.resolve(family).unwrap();
            core.agents.resolve_agent(core.households.households[hid].shopping_agent).unwrap()
        })
        .collect()
}

// The places of the line at `church` and the way each faces: along its way in the yard and, for a
// line longer than that, from the gate on along the street.
pub(super) fn places_of(core: &SimCore, church: usize) -> Vec<(Vector2, Option<Vector2>)> {
    let way = way_of(core, church);
    let in_yard = |k: usize| {
        let place = along(&way, k as f32 * PLACE_SPACING_M)?;
        let next = along(&way, k as f32 * PLACE_SPACING_M - 0.05).filter(|_| k > 0);
        Some((place, next.map(|next| (next - place).normalized())))
    };
    let waiting = core.households.aid_lines.bound(church) as usize;
    let whole: Vec<_> = (0..).map_while(in_yard).collect();
    if waiting < whole.len() - 1 {
        return whole;
    }
    let (yard, street, _) = core.traced_street(church);
    assert!(yard + 2 >= whole.len() && yard <= whole.len(), "the yard keeps its places to the gate");
    let on_street = street.into_iter().map(|(at, faces)| (at, Some(faces)));
    whole[..yard].iter().copied().chain(on_street).collect()
}

// Checks that everybody in line at `church` with a place on its way stands there once, in order,
// facing the door, in its own clothes. Returns how many.
pub(super) fn assert_stands(core: &SimCore, drawn: &[Drawn], church: usize) -> usize {
    let places = places_of(core, church);
    let mut standing = 0;
    for (k, agent) in shoppers(core, church).into_iter().enumerate() {
        let look = walker_look(core.agents.schedule_seed[agent]);
        let place = places.get(k).map(|place| place.0);
        let mine: Vec<_> = drawn
            .iter()
            .filter(|d| d.look == look && place.is_some_and(|p| p.distance_to(ground(d.at)) < 0.01))
            .collect();
        assert_eq!(mine.len(), usize::from(place.is_some()), "place {k} of {church}");
        let Some(place) = place else { continue };
        standing += 1;
        assert_eq!(mine[0].stands, 1.0);
        if let Some(faces) = places[k].1 {
            assert!(mine[0].faces.dot(faces) > 0.7, "place {k} faces the door");
        }
        let marked = ground(agent_position(core, agent));
        assert!(marked.distance_to(place) < 0.01, "the inspector's marker is at its place");
    }
    standing
}

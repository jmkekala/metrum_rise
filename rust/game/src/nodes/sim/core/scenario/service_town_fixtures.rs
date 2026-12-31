// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `service_town_cases` that other test modules use too.

use crate::nodes::sim::core::scenario::GrowthScenario;
use crate::nodes::sim::core::state::SimCore;
use crate::nodes::sim::game_cli::scene_core;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use serde_json::json;

const ROW_HOUSE: &str = "kuopio-test:building.residential.rowhouse_1";

// Each service's profile, the stock shop whose lot and doors its test building takes, and the
// density its land has.
pub(super) const SERVICES: [(&str, &str, &str); 4] = [
    ("restaurant_small", "pharmacy_1", "medium"),
    ("clinic_small", "pharmacy_1", "medium"),
    ("service_station", "grocery_store_1", "low"),
    ("home_goods_store", "grocery_store_1", "low"),
];

// Registers a building of each service, and with `better_homes` a level 2 row house of no
// family, which waiting families fill (`ECON-52`).
fn register(core: &mut SimCore, services: bool, better_homes: bool) {
    let registry = &mut core.allocator.registry;
    if services {
        for (profile, shop, density) in SERVICES {
            let stock = format!("kuopio-test:building.commercial.{shop}");
            let mut manifest = registry.get(&stock).unwrap().manifest.clone();
            manifest.asset_id = profile.to_owned();
            let building = manifest.building.as_mut().unwrap();
            building.economy_profile = Some(profile.to_owned());
            building.density = Some(density.to_owned());
            registry.register("test", manifest, String::new());
        }
    }
    if better_homes {
        let mut manifest = registry.get(ROW_HOUSE).unwrap().manifest.clone();
        manifest.asset_id = "better_row_house".to_owned();
        manifest.asset_set = None;
        manifest.building.as_mut().unwrap().level = 2;
        registry.register("test", manifest, String::new());
    }
}

// Keep the original road through four home streets. Leave 200 m beyond the last junction.
pub(super) fn main_street_end(streets: usize) -> i32 {
    (300 * streets as i32 - 1100).max(100)
}

// `rows` sides of 16 full row houses, six homes each, on the south halves of `streets` streets
// along a main street from the border, `works` sides of factory land on two streets west of them,
// and `warm` days (none at 0) to fill the jobs; then the buildings `register` adds, shop land on the main
// street and free land for row houses on the streets' north halves.
pub(super) fn town(
    services: bool,
    better_homes: bool,
    size: [usize; 3],
    warm: u32,
) -> GrowthScenario {
    build_town(services, better_homes, size, warm, None)
}

// The repair town reserves the station's stretches to zone after industry starts building.
pub(super) fn build_town(
    services: bool,
    better_homes: bool,
    [rows, streets, works]: [usize; 3],
    warm: u32,
    mut later: Option<&mut Vec<[[i64; 2]; 2]>>,
) -> GrowthScenario {
    let zone = |from: [i32; 2], to: [i32; 2]| {
        json!({"op": "zone", "value": "industrial_low", "from": from, "to": to})
    };
    let homes_x: Vec<i32> = (0..streets as i32).map(|street| -1000 + 300 * street).collect();
    let mut ops = vec![json!({"op": "border", "at": [-2047, 0]}), json!("move_in")];
    let sides = [-1612, -1588, -1862, -1838]
        .into_iter()
        .flat_map(|x| [(x, 1), (x, -1)]);
    ops.extend(
        sides
            .take(works)
            .map(|(x, half)| zone([x, 60 * half], [x, 850 * half])),
    );
    if warm > 0 {
        ops.push(json!({"op": "run", "days": warm}));
    }
    let end = main_street_end(streets);
    let mut roads = vec![json!({"points": [[-2047, 0], [end, 0]]})];
    for x in homes_x.iter().copied().chain([-1600, -1850]) {
        roads.push(json!({"points": [[x, 0], [x, 900]]}));
        roads.push(json!({"points": [[x, 0], [x, -900]]}));
    }
    // The repair town's thousand families are too many for one main street: two more join the ends
    // of the cross streets (`CIV-03`).
    if later.is_some() {
        for z in [-900, 900] {
            roads.push(json!({"points": [[-1850, z], [homes_x[streets - 1], z]]}));
        }
    }
    let lots: Vec<_> = (0..rows)
        .map(|row| {
            json!({"row": vec!["building.residential.rowhouse_1"; 16], "along": -340, "gap": 8,
                "side": if row % 2 == 0 { 1 } else { -1 }, "edge": 1 + row / 2 * 2})
        })
        .collect();
    let spec = json!({
        "v": 1,
        "world": {"size": 4096},
        "streets": roads,
        "packs": ["../godot/tests/mods/kuopio-test"],
        "lots": lots,
        "ops": ops,
    });
    let mut core = scene_core(&spec.to_string());
    register(&mut core, services, better_homes);
    let mut zone = |land_use, from: [i32; 2], to: [i32; 2]| {
        let mm = |at: [i32; 2]| at.map(|m| i64::from(m) * 1000);
        if land_use == LandUse::CommercialLow && let Some(sites) = &mut later {
            sites.push([mm(from), mm(to)]);
            return;
        }
        let done = core.zone_stretch(mm(from), mm(to), LineValue::Land(land_use));
        assert!(matches!(done, Some(Ok(lines)) if lines > 0), "{land_use:?} {from:?}: {done:?}");
    };
    for z in [-12, 12] {
        zone(LandUse::CommercialLow, [-1540, z], [-1300, z]);
    }
    for &x in &homes_x {
        for z in [-12, 12] {
            zone(LandUse::CommercialLow, [x - 260, z], [x - 160, z]);
            zone(LandUse::CommercialMedium, [x - 140, z], [x - 40, z]);
        }
        for side in [-12, 12] {
            zone(LandUse::ResidentialMedium, [x + side, -850], [x + side, -90]);
        }
    }
    GrowthScenario {
        core,
        departures: 0,
    }
}

// The town's school between its shops and its homes, its churchyard between the works' streets and its
// waste station beyond them (`CIV-03`), and its hospital beside the school (`CIV-04`).
pub(super) fn serve(core: &mut SimCore) {
    super::town_services::place(core, [-1280.0, -1725.0, -1970.0].map(|x| (x, 8.0)));
    super::town_services::place_hospital(core, (-1320.0, 8.0));
}

pub(super) fn residents_by_level(core: &SimCore) -> [u32; 3] {
    let mut residents = [0; 3];
    for family in &core.households.households {
        if let Some(home) = core.allocator.buildings.get(family.home_building_id) {
            residents[usize::from(home.level) - 1] += u32::from(family.member_count);
        }
    }
    residents
}

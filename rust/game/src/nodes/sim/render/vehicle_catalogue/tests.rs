// SPDX-License-Identifier: GPL-3.0-or-later

//! The catalogue of the bundled `vehicles` pack: order, picks, tiers, lamps and ground support.

use super::*;
use crate::assets::scan_pack_dir;
use crate::config::{CAR_BODY_LENGTH_M, VAN_BODY_LENGTH_M};
use crate::simulation::parking::validation::ProofClass;

fn bundled() -> VehicleCatalogue {
    VehicleCatalogue::from_registry(&bundled_registry())
}

// The bundled pack as it is for a player without the timber and peat units' models.
fn registry_without_trains() -> AssetRegistry {
    registry_of(|id| !["timber_", "peat_"].iter().any(|unit| id.contains(unit)))
}

fn bundled_registry() -> AssetRegistry {
    registry_of(|_| true)
}

fn registry_of(keep: impl Fn(&str) -> bool) -> AssetRegistry {
    let mods = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot/bootstrap/mods");
    let mut registry = AssetRegistry::new();
    for pack in scan_pack_dir(&mods).packs {
        for (manifest, directory) in pack.assets {
            if keep(&manifest.asset_id) {
                registry.register(&pack.pack.pack_id, manifest, directory);
            }
        }
    }
    registry
}

// The bundled models by catalogue index (ids sorted): the seven cars with their spawn weights,
// then the two forest machines, the hearse, the panel van, the two peat units, the truck and the
// three timber units.
const CARS: [(&str, f64); 7] = [
    ("estate_compact", 1.0),
    ("hatchback_compact", 1.0),
    ("hatchback_small", 0.8),
    ("sedan_compact", 0.8),
    ("suv_compact", 0.8),
    ("suv_mid", 0.7),
    ("van_small_glazed", 0.3),
];
const MACHINES: [&str; 2] = ["forwarder", "harvester"];
const HEARSE: u8 = 9;
const VAN: u8 = 10;
const PEAT: [&str; 2] = ["peat_trailer", "peat_truck"];
const PEAT_TRUCK: u8 = VAN + 2;
const TRUCK: u8 = 13;
// The truck's index, and its first look, where the pack has no train.
const TRUCK_ALONE: u8 = 11;
const TIMBER: [&str; 3] = ["timber_dolly", "timber_trailer", "timber_truck"];
const TIMBER_TRUCK: u8 = TRUCK + 3;
// The ambulance, the garbage truck and the street sweeper: never in ordinary traffic, so last.
const ON_DUTY: [&str; 3] = [
    "healthcare:vehicle.ambulance.ambulanssi_ela",
    "upkeep:vehicle.utility.garbage_truck_18t",
    "upkeep:vehicle.utility.katuharja",
];

#[test]
fn the_bundled_packs_give_the_ordinary_vehicles_then_those_with_a_duty() {
    let catalogue = bundled();
    let ids: Vec<_> = catalogue.models.iter().map(|m| m.id.clone()).collect();
    let mut expected: Vec<_> = CARS.map(|(name, _)| format!("vehicles:vehicle.civil.{name}")).into();
    expected.extend(MACHINES.map(|name| format!("vehicles:vehicle.utility.{name}")));
    expected.push("vehicles:vehicle.utility.hearse".to_owned());
    expected.push("vehicles:vehicle.utility.panel_van_large".to_owned());
    expected.extend(PEAT.map(|name| format!("vehicles:vehicle.utility.{name}")));
    expected.push("vehicles:vehicle.utility.rigid_box_18t".to_owned());
    expected.extend(TIMBER.map(|name| format!("vehicles:vehicle.utility.{name}")));
    expected.extend(ON_DUTY.map(str::to_owned));
    assert_eq!(ids, expected);
    let looks: Vec<_> = catalogue.looks.iter().map(|l| (l.model, l.variant)).collect();
    // One look a model, two for the peat units (plain, green) and the truck.
    let two = [PEAT_TRUCK - 1, PEAT_TRUCK, TRUCK];
    let one_each: Vec<_> = (0..=TIMBER_TRUCK + ON_DUTY.len() as u8)
        .flat_map(|model| (0..=u8::from(two.contains(&model))).map(move |variant| (model, variant)))
        .collect();
    assert_eq!(looks, one_each);
    let truck = &catalogue.models[usize::from(TRUCK)].data;
    assert_eq!(truck.variants[1].name, "haulier");
    assert!(!truck.variants[1].paint);
    assert_eq!(catalogue.models[0].tier_starts_m, [0.0, 30.0, 100.0, 398.0]);
    // No ordinary trip is drawn as a vehicle with a duty.
    let on_duty = usize::from(TIMBER_TRUCK) + 1;
    assert!(catalogue.models[on_duty..].iter().all(|model| model.data.spawn_weight == 0.0));
    let ordinary = |class: &ClassModels| class.models.iter().all(|&model| usize::from(model) < on_duty);
    assert!(catalogue.classes.iter().all(ordinary) && ordinary(&catalogue.hearses));
    // The car menu offers the garbage truck and the street sweeper by their close-ups.
    assert!(catalogue.models[on_duty + 1..].iter().all(|model| model.data.closeup.is_some()));
}

#[test]
fn every_car_fits_the_car_class_box() {
    let catalogue = bundled();
    let car = ProofClass::Car.proof();
    for model in &catalogue.models[..CARS.len()] {
        let [length, width, height] = model.size;
        assert_eq!(model.data.body_class, BodyClass::Car, "{}", model.id);
        assert!(length <= CAR_BODY_LENGTH_M, "{}: {length}", model.id);
        assert!(width <= car.body_width && height <= car.clear_height, "{}: {width} {height}", model.id);
    }
}

#[test]
fn cars_draw_every_car_model_by_its_weight_and_keep_it_parked() {
    let catalogue = bundled();
    let car = drawn_class(0);
    let mut picks = [0u32; CARS.len()];
    const IDENTITIES: u64 = 20_000;
    for identity in 0..IDENTITIES {
        let moving = catalogue.pick(car, identity).unwrap();
        // A parked car asks for the model alone, by the same identity.
        assert_eq!(catalogue.model(car, identity), Some(moving.model));
        picks[usize::from(moving.model)] += 1;
    }
    let total: f64 = CARS.iter().map(|&(_, weight)| weight).sum();
    for ((name, weight), count) in CARS.into_iter().zip(picks) {
        let (share, expected) = (f64::from(count) / IDENTITIES as f64, weight / total);
        assert!(count > 0 && (share - expected).abs() <= 0.02, "{name}: {share} for {expected}");
    }
}

#[test]
fn picks_are_stable_and_spread_over_variants_and_paints() {
    let catalogue = bundled();
    let mut truck_looks = [0; 17];
    let mut paints = [0; MAX_LOOKS];
    for identity in 0..4000u64 {
        let car = catalogue.pick(BodyClass::Car, identity).unwrap();
        assert_eq!(car, catalogue.pick(BodyClass::Car, identity).unwrap());
        assert!(car.look == car.model && usize::from(car.model) < CARS.len());
        assert!(car.blink < 16);
        paints[usize::from(car.paint)] += 1;
        let truck = catalogue.pick(BodyClass::Truck, identity).unwrap();
        assert_eq!(truck.model, TRUCK);
        truck_looks[usize::from(truck.look)] += 1;
    }
    assert_eq!(truck_looks[..15], [0; 15]);
    assert!(truck_looks[15] > 1500 && truck_looks[16] > 1500, "{truck_looks:?}");
    let palette = catalogue.models[0].palette.len();
    assert!(paints[..palette].iter().all(|&n| n > 0), "{paints:?}");
    // White, the heaviest paint, is the most common.
    assert_eq!(paints.iter().enumerate().max_by_key(|(_, n)| **n).unwrap().0, 0);
    assert!(VehicleCatalogue::default().pick(BodyClass::Car, 1).is_none());
}

#[test]
fn only_a_van_trip_draws_the_bundled_panel_van() {
    let catalogue = bundled();
    let rigid = VehicleCatalogue::from_registry(&registry_without_trains());
    // Vehicle type 5 is the delivery van, 4 the freight truck.
    let van = drawn_class(5);
    for identity in 0..4000u64 {
        // A van and a truck never draw a car model; only a van draws the panel van.
        assert_eq!(catalogue.pick(van, identity).unwrap().model, VAN);
        assert_eq!(catalogue.pick(drawn_class(4), identity).unwrap().model, TRUCK);
        // A truck and trailer (type 6) draws the timber truck; without its model the rigid truck.
        assert_eq!(catalogue.pick(drawn_class(6), identity).unwrap().model, TIMBER_TRUCK);
        assert_eq!(rigid.pick(drawn_class(6), identity), rigid.pick(drawn_class(4), identity));
        assert!(usize::from(catalogue.pick(drawn_class(0), identity).unwrap().model) < CARS.len());
    }
    // The model fits the van's lane length, and the freight row of the lot proof that proves
    // its docks and gates.
    let [length, width, height] = catalogue.models[usize::from(VAN)].size;
    let freight = ProofClass::Freight.proof();
    assert!(length <= VAN_BODY_LENGTH_M);
    assert!(width <= freight.body_width && height <= freight.clear_height);
}

// A hearse (type 8) draws the bundled hearse, black or dark grey, moving and parked alike, and no
// other vehicle does; without the model it is drawn as a delivery van is.
#[test]
fn only_a_hearse_draws_the_bundled_hearse() {
    let with = bundled();
    let without = VehicleCatalogue::from_registry(&registry_of(|id| !id.contains("hearse")));
    let model = &with.models[usize::from(HEARSE)];
    assert_eq!((model.data.body_class, model.palette.len()), (BodyClass::Van, 2));
    assert!(model.size[0] <= VAN_BODY_LENGTH_M && model.palette.iter().flatten().all(|&c| c < 0.05));
    let mut paints = [0; 2];
    for identity in 0..2000u64 {
        let hearse = with.pick_type(VEHICLE_HEARSE, identity).unwrap();
        assert_eq!((hearse.model, with.model_type(VEHICLE_HEARSE, identity)), (HEARSE, Some(HEARSE)));
        paints[usize::from(hearse.paint)] += 1;
        assert_eq!(without.pick_type(VEHICLE_HEARSE, identity), without.pick_type(5, identity));
        for vehicle_type in [0, 4, 5, 6, 7] {
            let (old, new) =
                (without.pick_type(vehicle_type, identity).unwrap(), with.pick_type(vehicle_type, identity).unwrap());
            assert_ne!(new.model, HEARSE);
            assert_eq!(without.models[usize::from(old.model)].id, with.models[usize::from(new.model)].id);
            assert_eq!((old.paint, old.blink), (new.paint, new.blink));
        }
    }
    assert!(paints[0] > 1300 && paints[1] > 350, "{paints:?}");
}

// An ambulance (type 13) draws the shipped ambulance, in its one livery whatever its identity, and no
// other vehicle does; without the model it is drawn as a delivery van is.
#[test]
fn only_an_ambulance_draws_the_shipped_ambulance() {
    let with = bundled();
    let without = VehicleCatalogue::from_registry(&registry_of(|id| !id.contains("ambulance")));
    for identity in 0..500u64 {
        let drawn = with.pick_type(VEHICLE_AMBULANCE, identity).unwrap();
        assert_eq!(with.models[usize::from(drawn.model)].id, ON_DUTY[0]);
        assert_eq!(with.model_type(VEHICLE_AMBULANCE, identity), Some(drawn.model));
        assert_eq!(without.pick_type(VEHICLE_AMBULANCE, identity), without.pick_type(5, identity));
        for vehicle_type in 0..VEHICLE_AMBULANCE {
            assert_ne!(with.model_type(vehicle_type, identity), Some(drawn.model));
        }
    }
    let model = &with.models[usize::from(with.model_type(VEHICLE_AMBULANCE, 0).unwrap())];
    assert_eq!((model.data.body_class, model.data.variants.len()), (BodyClass::Van, 1));
    assert!(model.size[0] <= VAN_BODY_LENGTH_M);
    let beacons = model.data.lamps.iter().filter(|lamp| lamp.group == LampGroup::Beacon);
    assert!(beacons.count() >= 2, "a left and a right one flash in turn");
}

// Without a van model a van is drawn as a car, never as the longer truck; a van model takes every
// van and leaves cars and trucks as they were.
#[test]
fn a_van_draws_from_van_models_then_cars_then_trucks() {
    let mut catalogue = bundled();
    let (van, car, truck) = (BodyClass::Van, BodyClass::Car, BodyClass::Truck);
    catalogue.classes[van as usize] = ClassModels::default();
    for identity in 0..200u64 {
        assert_eq!(catalogue.pick(van, identity), catalogue.pick(car, identity));
    }
    let car_model = catalogue.model(car, 7);
    // The car models stands in for a van model, and for no car model at all.
    catalogue.classes.swap(van as usize, car as usize);
    assert_eq!((catalogue.model(van, 7), catalogue.model(truck, 7)), (car_model, Some(TRUCK)));
    catalogue.classes[van as usize] = ClassModels::default();
    assert_eq!((catalogue.model(van, 7), catalogue.model(car, 7)), (Some(TRUCK), Some(TRUCK)));
    assert_eq!([0, 3, 4, 5, 6].map(drawn_class), [car, car, truck, van, BodyClass::TimberTruck]);
}

// The bulk truck and trailer (type 7) draws the peat pair on the timber train's dolly, both variants,
// the trailer in its truck's; a pack without the pair draws the timber train. No other vehicle's
// pick changes with it.
#[test]
fn a_bulk_combination_draws_the_peat_pair_and_without_it_the_timber_train() {
    let with = bundled();
    let without = VehicleCatalogue::from_registry(&registry_of(|id| !id.contains("peat_")));
    let id = |catalogue: &VehicleCatalogue, drawn: DrawnVehicle| {
        catalogue.models[usize::from(drawn.model)].id.clone()
    };
    let mut variants = [0; 2];
    for identity in 0..1000u64 {
        let bulk = with.pick(drawn_class(7), identity).unwrap();
        assert_eq!(bulk.model, PEAT_TRUCK);
        assert_eq!(with.model(drawn_class(7), identity), Some(PEAT_TRUCK));
        variants[usize::from(with.looks[usize::from(bulk.look)].variant)] += 1;
        assert_eq!(without.pick(drawn_class(7), identity), without.pick(drawn_class(6), identity));
        for vehicle_type in [0, 4, 5, 6] {
            let class = drawn_class(vehicle_type);
            let (old, new) = (without.pick(class, identity).unwrap(), with.pick(class, identity).unwrap());
            assert_eq!(id(&without, old), id(&with, new));
            assert_eq!((old.paint, old.blink), (new.paint, new.blink));
        }
    }
    assert!(variants.iter().all(|&n| n > 400), "{variants:?}");
    // A train a look: the peat truck's two, then the timber truck's.
    let units: Vec<Vec<_>> = (with.trains.iter())
        .map(|train| {
            let followers = train.followers.iter().map(|follower| follower.look);
            std::iter::once(train.look).chain(followers)
                .map(|look| (with.looks[usize::from(look)].model, with.looks[usize::from(look)].variant))
                .collect()
        })
        .collect();
    let (dolly, trailer) = (TRUCK + 1, PEAT_TRUCK - 1);
    let peat = |variant| vec![(PEAT_TRUCK, variant), (dolly, 0), (trailer, variant)];
    assert_eq!(units, [peat(0), peat(1), vec![(TIMBER_TRUCK, 0), (dolly, 0), (TRUCK + 2, 0)]]);
    // The coupled length: nose to tow, eye to eye, and the trailer's tail behind its axle.
    let part = |model: u8| &with.models[usize::from(model)];
    let turned_z = |point: Option<[f32; 3]>| point.unwrap()[2];
    let (truck, dolly, trailer) = (part(PEAT_TRUCK), part(dolly), part(trailer));
    let axle = turned_z(truck.tow) - turned_z(dolly.eye) + turned_z(dolly.tow) - turned_z(trailer.eye);
    let coupled = truck.size[0] * 0.5 + axle + 2.93;
    assert!((coupled - 24.805).abs() < 0.03, "{coupled}");
}

// The timber units beside the bundled models: the simulated vehicles draw what they drew, a timber
// truck its own model, and the train's units are drawn by no pick.
#[test]
fn the_timber_units_change_no_pick_of_a_car_van_or_truck() {
    use BodyClass::*;
    let without = VehicleCatalogue::from_registry(&registry_without_trains());
    let mut registry = registry_without_trains();
    for asset in crate::assets::authoring::model_draft::vehicle::fixtures::timber_assets() {
        registry.register("vehicles", asset, String::new());
    }
    let with = VehicleCatalogue::from_registry(&registry);
    // They sort after every bundled model: dolly, trailer, truck.
    assert_eq!(with.models.len(), without.models.len() + 3);
    let (dolly, trailer, timber) = (TRUCK_ALONE + 1, TRUCK_ALONE + 2, TRUCK_ALONE + 3);
    for identity in 0..1000u64 {
        for class in [Car, Van, Truck] {
            let (old, new) = (without.pick(class, identity).unwrap(), with.pick(class, identity).unwrap());
            assert_eq!(old, new);
            assert_eq!(without.models[usize::from(old.model)].id, with.models[usize::from(new.model)].id);
        }
        assert_eq!(with.model(TimberTruck, identity), Some(timber));
        assert_eq!(with.model(PeatTruck, identity), Some(timber));
        // Without its own models a timber or peat truck is drawn as a truck.
        assert_eq!(without.pick(TimberTruck, identity), without.pick(Truck, identity));
        assert_eq!(without.pick(PeatTruck, identity), without.pick(Truck, identity));
        for class in [TimberDolly, TimberTrailer, PeatTrailer, Tractor, HarvesterWagon, WheelLoader] {
            assert_eq!(with.pick(class, identity), None);
        }
    }
    let leader = &with.models[usize::from(timber)];
    assert_eq!((leader.tow, leader.eye), (Some([0.0, 0.9, 4.6]), None));
    assert_eq!(leader.towed, [dolly, trailer]);
    assert_eq!(with.models[usize::from(trailer)].eye, Some([0.0, 1.25, -8.7]));
    assert!(with.models[..usize::from(timber)].iter().all(|model| model.towed.is_empty()));
    assert_eq!(leader.palette, with.models[usize::from(TRUCK_ALONE)].palette);
    // One look tows; its train is handed out only while a bucket of that look holds a truck.
    assert!(without.trains.is_empty());
    let [train] = &with.trains[..] else { panic!("one train") };
    let looks = train.followers.iter().map(|follower| with.looks[usize::from(follower.look)].model);
    assert_eq!(looks.collect::<Vec<_>>(), [dolly, trailer]);
    let ids = |key: u8, ids: &[i64]| HashMap::from([(0, vec![3]), (key, ids.to_vec())]);
    let key = bucket_key(train.look, 2);
    assert!(with.trains_drawn(&ids(key, &[])).is_none());
    assert!(with.trains_drawn(&ids(key - 4, &[1])).is_none());
    assert!(with.trains_drawn(&ids(key, &[1])).is_some());
}

// The harvester and the forwarder in the bundled pack: every simulated vehicle draws what it drew
// without them, and each machine draws its own model or, without it, nothing.
#[test]
fn the_forest_machines_change_no_pick() {
    let with = bundled();
    let machines = ["vehicle.utility.harvester", "vehicle.utility.forwarder"];
    let without = VehicleCatalogue::from_registry(&registry_of(|id| !machines.contains(&id)));
    assert_eq!(with.models.len(), without.models.len() + 2);
    for identity in 0..1000u64 {
        for vehicle_type in 0..=VEHICLE_HEARSE {
            let (old, new) =
                (without.pick_type(vehicle_type, identity).unwrap(), with.pick_type(vehicle_type, identity).unwrap());
            assert_eq!(without.models[usize::from(old.model)].id, with.models[usize::from(new.model)].id);
            assert_eq!((old.paint, old.blink), (new.paint, new.blink));
        }
        for (vehicle_type, asset) in [VEHICLE_HARVESTER, VEHICLE_FORWARDER].into_iter().zip(machines) {
            assert_eq!(without.pick_type(vehicle_type, identity), None);
            let drawn = with.pick_type(vehicle_type, identity).unwrap();
            assert_eq!(with.models[usize::from(drawn.model)].id, format!("vehicles:{asset}"));
        }
    }
}

#[test]
fn the_custom_data_packs_lamps_paint_and_blink_exactly_in_half_floats() {
    let drawn = DrawnVehicle { look: 0, model: 0, paint: 63, blink: 15 };
    let custom = drawn.custom(0.0, 0x1ff);
    let (lamps, word) = (custom[2] as u32, custom[3] as u32);
    assert_eq!((lamps, word & 63, word >> 6), (0xff, 63, 15));
    assert_eq!(drawn.custom(0.0, LAMP_LIGHTS_ON)[2] as u32, 1);
    // Every value whole and below 2048: exact in the half floats the Compatibility renderer
    // stores custom data as (`RENDER-70`).
    assert!(custom[2..].iter().all(|&value| value.fract() == 0.0 && value < 2048.0));
}

#[test]
fn tiers_switch_at_the_asset_starts_and_lamps_sit_in_the_turned_frame() {
    let catalogue = bundled();
    let tier = |model, d: f32| catalogue.tier(model, d * d);
    assert_eq!([tier(0, 0.0), tier(0, 29.9), tier(0, 30.0), tier(0, 99.0), tier(0, 397.0), tier(0, 400.0)], [0, 0, 1, 1, 2, 3]);
    assert_eq!([tier(TRUCK, 50.0), tier(TRUCK, 60.0), tier(TRUCK, 700.0), tier(TRUCK, 710.0)], [0, 1, 2, 3]);
    let estate = &catalogue.models[0];
    // The right (-X) low-beam lens, nose at -Z after the half turn; the right tail lamp at +Z.
    let lens = |group| {
        estate.data.lamps.iter().find(|l| l.group == group && l.centre[0] < 0.0).unwrap().centre
    };
    let head = estate.lamp(&[LampGroup::LowBeam], 1.0).unwrap();
    assert_eq!(head, Vector3::from_array(turned(lens(LampGroup::LowBeam))));
    assert!(head.x > 0.0 && head.z < -1.5, "{head:?}");
    let tail = estate.lamp(&[LampGroup::TailBrake, LampGroup::Tail], -1.0).unwrap();
    assert_eq!(tail, Vector3::from_array(turned(lens(LampGroup::TailBrake))));
    assert!(tail.x > 0.0 && tail.z > 1.5, "{tail:?}");
    let supports = catalogue.ground_supports();
    assert_eq!(supports.len(), usize::from(TIMBER_TRUCK) + 1 + ON_DUTY.len());
    // The nine plan-box samples and nine contact-patch points a wheel.
    // A refused set would fall back to the default car's footprint: the forest machines' eight
    // wheels give the most.
    for (support, model) in supports.iter().zip(&catalogue.models) {
        assert_eq!(support.contacts().len(), 9 + 9 * model.data.wheels.len());
    }
    assert_eq!(supports[0].contacts().len(), 9 + 36);
    assert!(supports[usize::from(TRUCK)].contacts().iter().any(|c| (c.z - (1.95 + 0.13)).abs() < 1e-5));
}

#[test]
fn the_divisor_remainder_equals_the_hardware_one() {
    let divisors = [1, 3, 7, 4_000_001, 77_000_000, u64::MAX / 3, u64::MAX];
    let mut x = 0x0123_4567_89ab_cdef_u64;
    for d in divisors {
        let divisor = Divisor::new(d);
        for value in [0, 1, d - 1, d, d.wrapping_add(1), u64::MAX, u64::MAX - 1] {
            assert_eq!(divisor.rem(value), value % d, "{value} % {d}");
        }
        for _ in 0..10_000 {
            x = mix(x);
            assert_eq!(divisor.rem(x), x % d, "{x} % {d}");
        }
    }
}

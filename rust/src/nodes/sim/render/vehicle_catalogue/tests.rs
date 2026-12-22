// SPDX-License-Identifier: GPL-3.0-or-later

//! The catalogue of the bundled `vehicles` pack: order, picks, tiers, lamps and ground support.

use super::*;
use crate::assets::scan_pack_dir;
use crate::config::VAN_BODY_LENGTH_M;
use crate::simulation::parking::validation::ProofClass;

fn bundled() -> VehicleCatalogue {
    let mods = Path::new(env!("CARGO_MANIFEST_DIR")).join("../godot/bootstrap/mods");
    let mut registry = AssetRegistry::new();
    for pack in scan_pack_dir(&mods).packs {
        for (manifest, directory) in pack.assets {
            registry.register(&pack.pack.pack_id, manifest, directory);
        }
    }
    VehicleCatalogue::from_registry(&registry)
}

#[test]
fn the_bundled_pack_gives_the_estate_the_van_and_the_truck_in_four_looks() {
    let catalogue = bundled();
    let ids: Vec<_> = catalogue.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "vehicles:vehicle.civil.estate_compact",
            "vehicles:vehicle.utility.panel_van_large",
            "vehicles:vehicle.utility.rigid_box_18t",
        ]
    );
    let looks: Vec<_> = catalogue.looks.iter().map(|l| (l.model, l.variant)).collect();
    assert_eq!(looks, [(0, 0), (1, 0), (2, 0), (2, 1)]);
    assert_eq!(catalogue.models[2].data.variants[1].name, "haulier");
    assert!(!catalogue.models[2].data.variants[1].paint);
    assert_eq!(catalogue.models[0].tier_starts_m, [0.0, 30.0, 100.0, 398.0]);
}

#[test]
fn picks_are_stable_and_spread_over_variants_and_paints() {
    let catalogue = bundled();
    let mut truck_looks = [0; 4];
    let mut paints = [0; MAX_LOOKS];
    for identity in 0..4000u64 {
        let car = catalogue.pick(BodyClass::Car, identity).unwrap();
        assert_eq!(car, catalogue.pick(BodyClass::Car, identity).unwrap());
        assert_eq!((car.look, car.model), (0, 0));
        assert!(car.blink < 16);
        paints[usize::from(car.paint)] += 1;
        let truck = catalogue.pick(BodyClass::Truck, identity).unwrap();
        assert_eq!(truck.model, 2);
        truck_looks[usize::from(truck.look)] += 1;
    }
    assert_eq!(truck_looks[..2], [0, 0]);
    assert!(truck_looks[2] > 1500 && truck_looks[3] > 1500, "{truck_looks:?}");
    let palette = catalogue.models[0].palette.len();
    assert!(paints[..palette].iter().all(|&n| n > 0), "{paints:?}");
    // White, the heaviest paint, is the most common.
    assert_eq!(paints.iter().enumerate().max_by_key(|(_, n)| **n).unwrap().0, 0);
    assert!(VehicleCatalogue::default().pick(BodyClass::Car, 1).is_none());
}

#[test]
fn only_a_van_trip_draws_the_bundled_panel_van() {
    let catalogue = bundled();
    // Vehicle type 5 is the delivery van, 4 the freight truck.
    let van = drawn_class(5);
    for identity in 0..4000u64 {
        assert_eq!(catalogue.pick(van, identity).unwrap().model, 1);
        assert_ne!(catalogue.pick(drawn_class(0), identity).unwrap().model, 1);
        assert_ne!(catalogue.pick(drawn_class(4), identity).unwrap().model, 1);
    }
    // The model fits the van's lane length, and the freight row of the lot proof that proves
    // its docks and gates.
    let [length, width, height] = catalogue.models[1].size;
    let freight = ProofClass::Freight.proof();
    assert!(length <= VAN_BODY_LENGTH_M);
    assert!(width <= freight.body_width && height <= freight.clear_height);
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
        assert_eq!(catalogue.model(van, identity), Some(0));
    }
    // The estate's model stands in for a van model, and for no car model at all.
    catalogue.classes.swap(van as usize, car as usize);
    assert_eq!((catalogue.model(van, 7), catalogue.model(truck, 7)), (Some(0), Some(2)));
    catalogue.classes[van as usize] = ClassModels::default();
    assert_eq!((catalogue.model(van, 7), catalogue.model(car, 7)), (Some(2), Some(2)));
    assert_eq!([0, 3, 4, 5].map(drawn_class), [car, car, truck, van]);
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
    assert_eq!([tier(2, 50.0), tier(2, 60.0), tier(2, 700.0), tier(2, 710.0)], [0, 1, 2, 3]);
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
    assert_eq!(supports.len(), 3);
    // The nine plan-box samples and nine contact-patch points a wheel.
    assert_eq!(supports[0].contacts().len(), 9 + 36);
    assert!(supports[2].contacts().iter().any(|c| (c.z - (1.95 + 0.13)).abs() < 1e-5));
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

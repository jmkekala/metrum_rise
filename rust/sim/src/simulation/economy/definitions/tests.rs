// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for shipped economy runtime tuning validation.

#[test]
fn physical_recipes_use_kg_and_authored_sales_values() {
    use super::QuantityUnit;
    let catalog = super::load_runtime_economy_catalog().unwrap();
    assert_eq!(
        super::load_runtime_economy_tuning()
            .unwrap()
            .logistics
            .truck_payload_kg,
        20_000.0
    );
    for resource in [
        "household_supplies",
        "packaged_food",
        "grain",
        "coal",
        "machinery",
        "steel",
        "metals",
    ] {
        let id = catalog.resource_runtime_id_for_id(resource).unwrap();
        assert_eq!(
            catalog.resource_measure(id).unwrap().unit,
            QuantityUnit::Kilogram
        );
    }
    for resource in ["health_essentials", "personal_services"] {
        let id = catalog.resource_runtime_id_for_id(resource).unwrap();
        let measure = catalog.resource_measure(id).unwrap();
        assert_eq!(measure.unit, QuantityUnit::Service);
        assert_eq!(measure.shipment_batch_kg, 0.0);
    }
    for (id, sales) in [
        ("grain_farm_basic", 96.0),
        ("food_processor_basic", 7200.0),
        ("grocery_basic", 5400.0),
        ("machinery_factory_basic", 3360.0),
    ] {
        let profile = catalog.profile_for_id(id).unwrap();
        assert!(
            (profile.outputs[0].units_per_day * profile.unit_price_currency - sales).abs() < 0.001
        );
    }
    for id in [
        "food_processor_basic",
        "grocery_basic",
        "machinery_factory_basic",
    ] {
        let profile = catalog.profile_for_id(id).unwrap();
        let input_kg: f32 = profile.inputs.iter().map(|p| p.units_per_day).sum();
        let output_kg: f32 = profile.outputs.iter().map(|p| p.units_per_day).sum();
        assert!(output_kg <= input_kg);
    }
}

#[test]
fn catalog_rejects_invalid_units_batches_and_created_mass() {
    let original: super::schema::ProfilesFile =
        toml::from_str(include_str!("../../../../../../economy/profiles.toml")).unwrap();
    let compile = |data: &super::schema::ProfilesFile| {
        super::runtime_compile::compile_runtime_catalog(
            &data.profiles,
            &data.resources,
            &data.runtime_tuning,
        )
    };
    for invalid in [
        0.0,
        -1.0,
        f32::NAN,
        f32::INFINITY,
        original.runtime_tuning.logistics.truck_payload_kg + 1.0,
    ] {
        let mut data: super::schema::ProfilesFile =
            toml::from_str(include_str!("../../../../../../economy/profiles.toml")).unwrap();
        data.resources[0].shipment_batch_kg = invalid;
        assert!(compile(&data).is_err());
    }
    let mut data = original;
    let grocery = data
        .profiles
        .iter_mut()
        .find(|p| p.id == "grocery_basic")
        .unwrap();
    grocery.outputs[0].units_per_day = 201.0;
    assert!(compile(&data).is_err(), "retail cannot create mass");
    data.profiles
        .iter_mut()
        .find(|p| p.id == "grocery_basic")
        .unwrap()
        .outputs[0]
        .units_per_day = 200.0;
    data.profiles
        .iter_mut()
        .find(|p| p.id == "power_plant_basic")
        .unwrap()
        .utility_quantity_unit = Some(super::QuantityUnit::CubicMetre);
    assert!(
        compile(&data).is_err(),
        "electrical energy cannot use a volume unit"
    );
}

/// `ECON-62`: the hand-out of food aid keeps the hours its profile states, and one without them,
/// or that ends before it begins, fails the load.
#[test]
fn food_aid_is_handed_out_in_the_hours_its_profile_states() {
    let shipped = include_str!("../../../../../../economy/profiles.toml");
    let hours = "food_aid_hours = { start_minute = 600, end_minute = 960 }\n";
    assert_eq!(shipped.matches(hours).count(), 1);
    let compile = |stated: &str| {
        let data: super::schema::ProfilesFile =
            toml::from_str(&shipped.replacen(hours, stated, 1)).unwrap();
        super::runtime_compile::compile_runtime_catalog(
            &data.profiles,
            &data.resources,
            &data.runtime_tuning,
        )
    };
    let open = |stated: &str| {
        let aid = compile(stated).unwrap().profile_for_id("churchyard_basic").unwrap().food_aid;
        aid.map(|aid| (aid.open_minute, aid.close_minute))
    };
    assert_eq!(open(hours), Some((600, 960)));
    assert_eq!(open("food_aid_hours = { start_minute = 660, end_minute = 900 }\n"), Some((660, 900)));
    assert!(compile("").is_err());
    assert!(compile("food_aid_hours = { start_minute = 960, end_minute = 600 }\n").is_err());
}

/// A resource may name the truck and trailer as its carrier (`TRAFFIC-50`), which gives it that
/// payload, or the same one with bulk bodies (`ECON-51`); any other word fails the load. Of the
/// shipped resources `logs` names the first and `peat` the second.
#[test]
fn a_resource_may_only_name_the_combination_as_its_carrier() {
    let shipped = include_str!("../../../../../../economy/profiles.toml");
    let with_carrier = |word: &str| {
        let named = format!("[[resources]]\ncarrier = \"{word}\"\n");
        toml::from_str::<super::schema::ProfilesFile>(&shipped.replacen("[[resources]]\n", &named, 1))
    };
    let compile = |data: &super::schema::ProfilesFile| {
        super::runtime_compile::compile_runtime_catalog(
            &data.profiles,
            &data.resources,
            &data.runtime_tuning,
        )
        .unwrap()
    };
    let named = with_carrier("combination").unwrap();
    let catalog = compile(&named);
    let flagged = |catalog: &super::RuntimeEconomyCatalog| -> Vec<bool> {
        (named.resources.iter())
            .map(|r| catalog.ships_by_combination(catalog.resource_runtime_id_for_id(&r.id).unwrap()))
            .collect()
    };
    let flags = flagged(&catalog);
    let logs = named.resources.iter().position(|r| r.id == "logs").unwrap();
    let only = |rows: &[usize]| (0..flags.len()).map(|at| rows.contains(&at)).collect::<Vec<_>>();
    let peat = named.resources.iter().position(|r| r.id == "peat").unwrap();
    assert_eq!(flags, only(&[0, logs, peat]));
    let bulk = |catalog: &super::RuntimeEconomyCatalog| -> Vec<bool> {
        (1..=flags.len() as u16).map(|resource| catalog.drawn_as_bulk(resource)).collect()
    };
    assert_eq!(bulk(&catalog), only(&[peat]));
    let catalog = compile(&with_carrier("bulk_combination").unwrap());
    assert_eq!((flagged(&catalog), bulk(&catalog)), (only(&[0, logs, peat]), only(&[0, peat])));
    for word in ["truck", "van", "barge", "bulk", ""] {
        assert!(with_carrier(word).is_err(), "carrier {word:?}");
    }
    let catalog = super::load_runtime_economy_catalog().unwrap();
    assert_eq!(flagged(&catalog), only(&[logs, peat]));
    // Every other resource, and each port that carries it, keeps the truck's payload.
    let payload = |resource| {
        if [logs + 1, peat + 1].contains(&usize::from(resource)) { 40_000.0_f32 } else { 20_000.0 }
    };
    for resource in 1..=catalog.resource_count() as u16 {
        let measure = catalog.resource_measure(resource).unwrap();
        assert_eq!(measure.payload_kg.to_bits(), payload(resource).to_bits(), "{resource}");
    }
    for profile in (1..).map_while(|id| catalog.profile_by_runtime_id(id)) {
        for port in profile.inputs.iter().chain(&profile.outputs) {
            let expected = payload(port.resource_runtime_id);
            assert_eq!(port.payload_kg.to_bits(), expected.to_bits(), "{}", profile.id);
        }
    }
}

/// A batch above the resource's own carrier's payload fails the load by the resource's name.
#[test]
fn a_batch_above_the_carriers_payload_names_its_resource() {
    let shipped = include_str!("../../../../../../economy/profiles.toml");
    for (id, payload) in [("grain", 20_000.0_f32), ("logs", 40_000.0)] {
        for (batch, valid) in [(payload, true), (payload.next_up(), false)] {
            let mut data: super::schema::ProfilesFile = toml::from_str(shipped).unwrap();
            let resource = data.resources.iter_mut().find(|r| r.id == id).unwrap();
            resource.shipment_batch_kg = batch;
            let compiled = super::runtime_compile::compile_runtime_catalog(
                &data.profiles,
                &data.resources,
                &data.runtime_tuning,
            );
            match compiled {
                Ok(_) => assert!(valid, "{id} at {batch}"),
                Err(error) => {
                    assert!(!valid && error.contains(&format!("resource '{id}'")), "{error}");
                }
            }
        }
    }
}

/// A power plant burns the one fuel its profile names (`ECON-51`): two fuels, none, or an amount
/// of zero fail the load by the profile's name.
#[test]
fn a_power_profile_has_exactly_one_fuel_input() {
    let catalog = super::load_runtime_economy_catalog().unwrap();
    let fuel = |id: &str| {
        let fuel = catalog.profile_for_id(id).unwrap().power_fuel?;
        catalog.resource_id_for_runtime_id(fuel)
    };
    assert_eq!(fuel("power_plant_basic"), Some("coal"));
    assert_eq!(fuel("peat_power_plant_basic"), Some("peat"));
    // The steel mill takes coal as a material.
    for id in ["steel_mill_basic", "water_plant_basic"] {
        assert_eq!(fuel(id), None, "{id}");
    }
    for (id, inputs, valid) in [
        ("power_plant_basic", &[("coal", 10_800.0), ("machinery", 4.0)][..], true),
        ("power_plant_basic", &[("peat", 24_000.0)], true),
        ("power_plant_basic", &[("coal", 10_800.0), ("peat", 24_000.0)], false),
        ("peat_power_plant_basic", &[("peat", 24_000.0), ("coal", 0.0)], false),
        ("peat_power_plant_basic", &[("machinery", 4.0)], false),
        ("peat_power_plant_basic", &[("peat", 0.0)], false),
    ] {
        let mut data: super::schema::ProfilesFile =
            toml::from_str(include_str!("../../../../../../economy/profiles.toml")).unwrap();
        let profile = data.profiles.iter_mut().find(|p| p.id == id).unwrap();
        let mut port = profile.inputs[0].clone();
        profile.inputs = inputs
            .iter()
            .map(|&(resource, units)| {
                port.resource = resource.to_owned();
                port.units_per_day = units;
                port.clone()
            })
            .collect();
        let compiled = super::runtime_compile::compile_runtime_catalog(
            &data.profiles,
            &data.resources,
            &data.runtime_tuning,
        );
        match compiled {
            Ok(_) => assert!(valid, "{id}: {inputs:?}"),
            Err(error) => {
                let named = error.contains(&format!("profile '{id}'")) && error.contains("power_fuel");
                assert!(!valid && named, "{id}: {error}");
            }
        }
    }
}

/// Bought fuel a kWh: a resource without an import price costs its seller's price at the outside
/// multiplier, so peat costs 0.050 and coal 0.05625 (`ECON-51`).
#[test]
fn bought_peat_costs_a_twentieth_a_kilowatt_hour() {
    let catalog = super::load_runtime_economy_catalog().unwrap();
    let tuning = super::load_runtime_economy_tuning().unwrap();
    for (id, expected) in [("power_plant_basic", 0.05625), ("peat_power_plant_basic", 0.05)] {
        let plant = catalog.profile_for_id(id).unwrap();
        let fuel = plant.power_fuel.unwrap();
        let kg_per_kwh =
            plant.input_port(fuel).unwrap().units_per_day / plant.base_rate_units_per_day;
        let price = catalog.unit_price_for_resource(fuel).unwrap();
        let bought = kg_per_kwh * price * tuning.owa_import_price_multiplier;
        assert!((bought - expected).abs() < 1e-6, "{id}: {bought}");
    }
}

#[test]
fn only_a_water_or_sewage_plant_is_staffed_by_load() {
    let catalog = super::load_runtime_economy_catalog().unwrap();
    for (id, residents) in [
        ("water_plant_basic", Some(1_200)),
        ("wastewater_treatment_basic", Some(1_400)),
        ("power_plant_basic", None),
        ("grocery_basic", None),
    ] {
        assert_eq!(catalog.profile_for_id(id).unwrap().full_crew_residents, residents);
    }
    for (id, residents, valid) in [
        ("water_plant_basic", 800, true),
        ("water_plant_basic", 0, false),
        ("wastewater_treatment_basic", 0, false),
        ("power_plant_basic", 1_200, false),
        ("grocery_basic", 1_200, false),
    ] {
        let mut data: super::schema::ProfilesFile =
            toml::from_str(include_str!("../../../../../../economy/profiles.toml")).unwrap();
        data.profiles
            .iter_mut()
            .find(|profile| profile.id == id)
            .unwrap()
            .full_crew_residents = Some(residents);
        let compiled = super::runtime_compile::compile_runtime_catalog(
            &data.profiles,
            &data.resources,
            &data.runtime_tuning,
        );
        assert_eq!(compiled.is_ok(), valid, "{id} at {residents}");
    }
}

#[test]
fn carrier_prices_must_be_finite_and_nonnegative() {
    let tuning = super::load_runtime_economy_tuning().unwrap();
    for invalid in [-1.0, f32::NAN, f32::INFINITY] {
        let mut tuning = (*tuning).clone();
        tuning.logistics.dispatch_fee_currency = invalid;
        assert!(super::validation::validate_runtime_tuning(&tuning).is_err());
        tuning.logistics.dispatch_fee_currency = 4.0;
        tuning.logistics.vehicle_hour_cost_currency = invalid;
        assert!(super::validation::validate_runtime_tuning(&tuning).is_err());
    }
}

#[test]
fn runtime_tuning_enforces_day_duration_without_narrowing() {
    use super::validation::validate_runtime_tuning;
    let mut tuning = (*super::load_runtime_economy_tuning().unwrap()).clone();
    for (duration, valid) in [
        (60.0, true),
        (1_440.0, true),
        (2_880.0, true),
        (60.0 - 1.0e-9, false),
        (0.0, false),
        (-1.0, false),
        (f64::NAN, false),
        (f64::INFINITY, false),
    ] {
        tuning.operational_clock.seconds_per_day = duration;
        assert_eq!(
            validate_runtime_tuning(&tuning).is_ok(),
            valid,
            "day duration {duration}"
        );
    }
}

#[test]
fn runtime_tuning_rejects_bad_treasury_export_and_van_settings() {
    use super::validation::validate_runtime_tuning;
    let original = super::load_runtime_economy_tuning().unwrap();
    for value in [-1.0, f32::NAN, f32::INFINITY, 1.01] {
        let mut tuning = (*original).clone();
        tuning.owa_export_price_multiplier = value;
        assert!(
            validate_runtime_tuning(&tuning).is_err(),
            "export bid accepted {value}"
        );
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut tuning = (*original).clone();
        tuning.startup_treasury_balance = value;
        assert!(
            validate_runtime_tuning(&tuning).is_err(),
            "treasury accepted {value}"
        );
    }
    for value in [-1.0, f32::NAN, original.logistics.truck_payload_kg + 1.0] {
        let mut tuning = (*original).clone();
        tuning.logistics.van_payload_kg = value;
        assert!(
            validate_runtime_tuning(&tuning).is_err(),
            "van payload accepted {value}"
        );
    }
    for value in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let mut tuning = (*original).clone();
        tuning.logistics.combination_payload_kg = value;
        assert!(
            validate_runtime_tuning(&tuning).is_err(),
            "combination payload accepted {value}"
        );
    }
}

// `ECON-40`: one finite, non-negative income ratio per move-in level.
#[test]
fn runtime_tuning_rejects_invalid_home_income_ratios() {
    use super::validation::validate_runtime_tuning;
    let original = super::load_runtime_economy_tuning().unwrap();
    assert_eq!(
        original.households.residential_income_ratio_min_by_level,
        [0.0, 1.9, 3.5]
    );
    for ratios in [
        vec![0.0, -0.1, 3.5],
        vec![0.0, 2.0, f32::NAN],
        vec![0.0, f32::INFINITY, 3.5],
        vec![],
        vec![0.0, 2.0],
        vec![0.0, 2.0, 3.5, 5.0],
    ] {
        let mut tuning = (*original).clone();
        tuning.households.residential_income_ratio_min_by_level = ratios.clone();
        assert!(
            validate_runtime_tuning(&tuning)
                .is_err_and(|error| error.contains("residential_income_ratio_min_by_level")),
            "accepted {ratios:?}"
        );
    }
}

// `ECON-35`: the shipped shares of higher and secondary jobs and the wage bands, the table of
// `docs/economy.md#job-levels-econ-35`. A profile outside it has jobs without schooling only.
#[test]
fn shipped_job_shares_and_wage_bands_match_the_table() {
    let table = [
        ("food_processor_basic", (0, 20), (80.0, 100.0)),
        ("grocery_basic", (0, 20), (80.0, 100.0)),
        ("machinery_factory_basic", (0, 20), (80.0, 100.0)),
        ("sawmill_basic", (0, 20), (80.0, 100.0)),
        ("furniture_factory_basic", (0, 20), (80.0, 100.0)),
        ("home_goods_store", (0, 20), (80.0, 100.0)),
        ("print_shop_small", (10, 40), (80.0, 100.0)),
        ("element_factory_basic", (0, 20), (80.0, 100.0)),
        ("machine_shop_small", (0, 20), (80.0, 100.0)),
        ("joinery_small", (0, 20), (80.0, 100.0)),
        ("bakery_small", (0, 20), (80.0, 100.0)),
        ("car_repair_small", (0, 25), (80.0, 100.0)),
        ("restaurant_small", (0, 20), (70.0, 95.0)),
        ("steel_mill_basic", (10, 40), (80.0, 100.0)),
        ("components_factory_basic", (10, 40), (80.0, 100.0)),
        ("pulp_mill_basic", (10, 40), (80.0, 100.0)),
        ("electronics_plant_basic", (30, 40), (80.0, 100.0)),
        ("paper_mill_small", (30, 40), (80.0, 100.0)),
        ("power_plant_basic", (0, 20), (80.0, 100.0)),
        ("peat_power_plant_basic", (0, 20), (80.0, 100.0)),
        ("water_plant_basic", (0, 20), (80.0, 100.0)),
        ("wastewater_treatment_basic", (0, 20), (80.0, 100.0)),
        ("health_essentials_small", (40, 40), (70.0, 95.0)),
        ("clinic_small", (40, 50), (80.0, 100.0)),
        ("office_small", (50, 50), (80.0, 100.0)),
        ("school_town", (50, 40), (80.0, 100.0)),
        ("university", (60, 30), (80.0, 100.0)),
        ("hospital_city", (30, 50), (80.0, 100.0)),
    ];
    let catalog = super::load_runtime_economy_catalog().unwrap();
    for (id, (higher, secondary), band) in table {
        let profile = catalog.profile_for_id(id).unwrap();
        assert_eq!(profile.job_shares, super::SchoolingShares { higher, secondary }, "{id}");
        let stated = (profile.wage_min_currency_per_day, profile.wage_max_currency_per_day);
        assert_eq!(stated, band, "{id}");
    }
    let plain = catalog
        .all_profiles()
        .iter()
        .filter(|profile| table.iter().all(|row| row.0 != profile.id));
    for profile in plain {
        assert_eq!(profile.job_shares, super::SchoolingShares::default(), "{}", profile.id);
        for workers in [1, 7, profile.worker_capacity] {
            assert_eq!(profile.jobs_by_level(workers), [workers, 0, 0]);
            assert_eq!(
                profile.daily_payroll(workers) as f32,
                workers as f32 * profile.average_daily_wage()
            );
            assert_eq!(profile.mean_daily_wage(workers), profile.average_daily_wage());
        }
    }
}

// The jobs of a crew by level, highest first as the design's table has them: every fraction
// falls to the lower level.
#[test]
fn a_crews_jobs_split_by_level_and_every_fraction_falls_to_the_lower_one() {
    let split = |higher, secondary, jobs| {
        let [none, school, degree] = super::SchoolingShares { higher, secondary }.split(jobs);
        (degree, school, none)
    };
    for (name, shares, crew, full, one, two) in [
        ("electronics plant", (30, 40), 20, (6, 8, 6), (0, 0, 1), (0, 1, 1)),
        ("steel mill", (10, 40), 12, (1, 5, 6), (0, 0, 1), (0, 1, 1)),
        ("power plant", (0, 20), 20, (0, 4, 16), (0, 0, 1), (0, 0, 2)),
        ("water plant", (0, 20), 3, (0, 0, 3), (0, 0, 1), (0, 0, 2)),
        ("pharmacy", (40, 40), 6, (2, 2, 2), (0, 0, 1), (0, 1, 1)),
        ("school", (50, 40), 15, (7, 6, 2), (0, 0, 1), (1, 0, 1)),
        ("university", (60, 30), 52, (31, 15, 6), (0, 0, 1), (1, 0, 1)),
        ("office", (50, 50), 20, (10, 10, 0), (0, 1, 0), (1, 1, 0)),
        ("office, an odd crew", (50, 50), 21, (10, 11, 0), (0, 1, 0), (1, 1, 0)),
    ] {
        let of = |jobs| split(shares.0, shares.1, jobs);
        assert_eq!((of(crew), of(1), of(2)), (full, one, two), "{name}");
    }
    assert_eq!((split(30, 40, 3), split(30, 40, 4)), ((0, 2, 1), (1, 1, 2)));
    // More jobs never take one of a level or above away, so a crew that fits keeps fitting.
    for higher in 0..=100_u8 {
        for secondary in 0..=100 - higher {
            let mut before = [0; 3];
            for jobs in 0..60 {
                let now = super::SchoolingShares { higher, secondary }.split(jobs);
                assert_eq!(now.iter().sum::<u32>(), jobs);
                assert!(now[2] >= before[2] && now[2] + now[1] >= before[2] + before[1]);
                assert!(now[0] >= before[0], "{higher}/{secondary} of {jobs}");
                before = now;
            }
        }
    }
}

#[test]
fn a_job_levels_wage_is_its_factor_of_the_average_and_bad_shares_fail_the_load() {
    let authored = include_str!("../../../../../../economy/profiles.toml");
    let with = |shares: &str| {
        let source = super::runtime_loader::with_job_shares(authored, "grocery_basic", shares);
        super::compile_test_catalog(&source)
    };
    let mixed = with("{ higher = 40, secondary = 40 }").unwrap();
    let store = mixed.profile_for_id("grocery_basic").unwrap();
    let base = store.average_daily_wage();
    assert_eq!(
        super::EducationTier::ALL.map(|level| store.daily_wage(level)),
        [base, base * 1.3, base * 2.0]
    );
    let payroll = 2.0 * f64::from(base) * (1.0 + 1.3 + 2.0);
    assert!((store.daily_payroll(6) - payroll).abs() < 0.001);
    for (shares, problem) in [
        ("{ higher = 60, secondary = 41 }", "at most 100"),
        ("{ phd = 10 }", "phd"),
    ] {
        let error = with(shares).expect_err("bad shares must fail the load");
        assert!(error.contains(problem), "{error}");
    }
    let factor = "secondary_wage_factor = 1.3";
    assert_eq!(authored.matches(factor).count(), 1);
    let error = super::compile_test_catalog(&authored.replace(factor, "secondary_wage_factor = 2.1"));
    assert!(error.err().unwrap().contains("wage factor"));
}

// `ECON-41`: a service input on a business compiles out of `inputs` into `service_inputs`,
// priced at the catalog price locally and at the import multiplier outside.
#[test]
fn offices_schools_and_cemeteries_close_and_no_other_workplace_does() {
    let catalog = super::load_runtime_economy_catalog().unwrap();
    let closing: Vec<_> = (catalog.all_profiles().iter())
        .filter_map(|profile| Some((profile.id.as_str(), catalog.closing_minute(profile.runtime_id)?)))
        .collect();
    assert_eq!(
        closing,
        [
            ("office_small", 1080),
            ("churchyard_basic", 1080),
            ("cemetery_large", 1080),
            ("school_town", 1080),
            ("university", 1080),
        ]
    );
    // No profile, as of a home.
    assert_eq!(catalog.closing_minute(0), None);
    // The night shift departs in the morning.
    let mill = catalog.profile_for_id("steel_mill_basic").unwrap();
    assert_eq!((mill.shifts, mill.closing_minute), (3, None));
}

#[test]
fn a_business_service_input_compiles_out_of_the_physical_inputs() {
    let catalog = super::compile_test_catalog(&super::business_service_town_source()).unwrap();
    let svc = catalog.resource_runtime_id_for_id("svc").unwrap();
    let buyer = catalog.profile_for_id("svc_buyer").unwrap();
    assert!(buyer.input_port(svc).is_none());
    assert_eq!(buyer.inputs.len(), 3);
    let [need] = buyer.service_inputs.as_slice() else {
        panic!("one service need");
    };
    assert_eq!(
        (need.resource_runtime_id, need.units_per_day),
        (svc, 6.0)
    );
    assert_eq!(
        (need.unit_price_currency, need.outside_unit_price_currency),
        (40.0, 50.0)
    );
    assert!(catalog.business_service(svc));
    // The one before is the shipped `business_services`; the one before that a physical good.
    assert!(!catalog.business_service(svc - 2));
    // Every shipped processor and store but the office buys 0.25 a worker a day.
    let shipped = super::load_runtime_economy_catalog().unwrap();
    let needy: Vec<(&str, f32)> = shipped
        .all_profiles()
        .iter()
        .flat_map(|p| p.service_inputs.iter().map(|need| (p.id.as_str(), need.units_per_day)))
        .collect();
    assert_eq!(
        needy,
        [
            ("food_processor_basic", 6.0),
            ("grocery_basic", 3.75),
            ("personal_service_small", 1.0),
            ("health_essentials_small", 1.5),
            ("machinery_factory_basic", 4.0),
            ("grocery_kiosk", 0.5),
            ("steel_mill_basic", 4.5),
            ("electronics_plant_basic", 5.0),
            ("fuel_station_small", 0.75),
            ("sawmill_basic", 6.0),
            ("pulp_mill_basic", 9.0),
            ("paper_mill_small", 4.0),
            ("furniture_factory_basic", 3.5),
            ("components_factory_basic", 4.0),
            ("restaurant_small", 1.5),
            ("clinic_small", 3.0),
            ("service_station", 1.0),
            ("home_goods_store", 2.0),
            ("print_shop_small", 3.0),
            ("element_factory_basic", 4.0),
            ("machine_shop_small", 1.5),
            ("joinery_small", 1.5),
            ("bakery_small", 2.0),
            ("car_repair_small", 1.0),
        ]
    );
}

// Saves retain the profile id of an hourly service draw. Keep the catalogue order from
// 78bfddeea through the bakery, then append the repair (ECON-85).
#[test]
fn saved_profile_ids_survive_the_addition_of_car_repair() {
    let catalog = super::load_runtime_economy_catalog().unwrap();
    let names = [
        "grain_farm_basic",
        "food_processor_basic",
        "grocery_basic",
        "personal_service_small",
        "health_essentials_small",
        "basic_household_demand",
        "personal_service_demand",
        "health_essentials_demand",
        "coal_mine_basic",
        "power_plant_basic",
        "water_plant_basic",
        "wastewater_treatment_basic",
        "machinery_factory_basic",
        "building_electricity_default",
        "grocery_kiosk",
        "steel_mill_basic",
        "electronics_plant_basic",
        "fuel_station_small",
        "sawmill_basic",
        "pulp_mill_basic",
        "paper_mill_small",
        "furniture_factory_basic",
        "office_small",
        "components_factory_basic",
        "peat_field_basic",
        "peat_power_plant_basic",
        "restaurant_small",
        "clinic_small",
        "dining_demand",
        "health_care_demand",
        "service_station",
        "home_goods_store",
        "car_services_demand",
        "home_goods_demand",
        "churchyard_basic",
        "cemetery_large",
        "school_town",
        "university",
        "forestry_basic",
        "print_shop_small",
        "element_factory_basic",
        "machine_shop_small",
        "joinery_small",
        "bakery_small",
        "car_repair_small",
    ];
    for (id, name) in (1..).zip(names) {
        assert_eq!(catalog.profile_for_id(name).unwrap().runtime_id, id, "{name}");
    }
}

// `ECON-85`: on commercial land every profile sells as a shop, as before; on industrial land a
// service store alone does, and nowhere else does any.
#[test]
fn only_a_service_store_sells_as_a_shop_on_industrial_land() {
    use crate::simulation::zoning::ZoneType;
    let catalog = super::load_runtime_economy_catalog().unwrap();
    for profile in catalog.all_profiles() {
        let service = profile.kind == super::EconomyProfileRuntimeKind::ServiceStore;
        for (zone, shop) in [
            (ZoneType::Commercial, true),
            (ZoneType::Industrial, service),
            (ZoneType::Residential, false),
            (ZoneType::Office, false),
            (ZoneType::Mixed, false),
            (ZoneType::None, false),
        ] {
            assert_eq!(profile.sells_as_shop(zone), shop, "{} on {zone:?}", profile.id);
        }
    }
}

// `ECON-41`, the five load failures: each message names the profile and the rule.
#[test]
fn business_service_inputs_fail_the_load_where_the_rules_refuse_them() {
    let town = super::business_service_town_source();
    // Replaces `from` once in the part of the town after `marker` (the appended profiles).
    let after = |marker: &str, from: &str, to: &str| {
        let at = town.rfind(marker).unwrap();
        let (head, tail) = town.split_at(at);
        assert_eq!(tail.matches(from).count().min(1), 1, "{from}");
        format!("{head}{}", tail.replacen(from, to, 1))
    };
    let office = town.rfind("[[profiles]]\nid = \"svc_office\"").unwrap();
    let buyer = town.rfind("[[profiles]]\nid = \"svc_buyer\"").unwrap();
    let cases = [
        // 1. Not a processor, store or service store.
        (
            after("id = \"svc_buyer\"", "kind = \"processor\"", "kind = \"producer\""),
            "profile 'svc_buyer' needs service 'svc': only a processor, store or service store",
        ),
        // 2. No worker capacity.
        (
            after("id = \"svc_buyer\"", "worker_capacity = 24", "worker_capacity = 0"),
            "profile 'svc_buyer' needs service 'svc': its need follows staffed workers",
        ),
        // 3. The office outputs the service it needs.
        (
            after(
                "id = \"svc_office\"",
                "inputs = []\n",
                "\n[[profiles.inputs]]\nresource = \"svc\"\nunits_per_day = 1.0\n",
            ),
            "profile 'svc_office' needs service 'svc': it outputs the service it needs",
        ),
        // 4. No price: the office, the only seller, is gone and `svc` has no import price.
        (
            format!("{}{}", &town[..office], &town[buyer..]),
            "profile 'svc_buyer' needs service 'svc', which has no price",
        ),
        // 5. Households buy it too.
        (
            town.replacen(
                "[[profiles.inputs]]\nresource = \"personal_services\"",
                "[[profiles.inputs]]\nresource = \"svc\"\nunits_per_day = 0.1\n\n[[profiles.inputs]]\nresource = \"personal_services\"",
                1,
            ),
            "consumes 'svc', a service businesses buy",
        ),
    ];
    for (index, (source, expected)) in cases.iter().enumerate() {
        assert_ne!(source, &town, "case {} edits the town", index + 1);
        let Err(error) = super::compile_test_catalog(source) else {
            panic!("case {} must fail the load", index + 1);
        };
        assert!(error.contains(expected), "case {}: {error}", index + 1);
    }
}

// The staff's car places (`docs/parcels.md` 21.4): a workplace of one shift keeps a place a
// worker, one of three shifts has a third of its crew, rounded up. A factory opens with as many
// at least (`ECON-44`), a store or a service store with any worker.
#[test]
fn one_shifts_crew_is_the_crew_over_the_schedules_shifts() {
    let catalog = super::load_runtime_economy_catalog().unwrap();
    let crew = |id: &str| {
        let profile = catalog.profile_for_id(id).unwrap();
        (profile.shifts, profile.shift_crew())
    };
    let least = |id: &str| catalog.profile_for_id(id).unwrap().least_opening_crew();
    assert_eq!(crew("machinery_factory_basic"), (3, 6), "16 workers");
    assert_eq!(crew("food_processor_basic"), (3, 8), "24 workers");
    assert_eq!(
        ["machinery_factory_basic", "food_processor_basic", "steel_mill_basic"].map(least),
        [6, 8, 6]
    );
    for id in ["grocery_basic", "grocery_kiosk", "personal_service_small", "health_essentials_small"] {
        assert_eq!(crew(id), (1, catalog.profile_for_id(id).unwrap().worker_capacity), "{id}");
        assert_eq!(least(id), 1, "{id}");
    }
}

// `ECON-67`: the level compiles onto the profile and its resource; of the shipped sinks dining,
// health care, car services and home goods ask for a better home.
#[test]
fn a_demand_sinks_home_level_compiles_onto_its_resource() {
    let catalog = super::compile_test_catalog(&super::gated_service_town_source()).unwrap();
    let leisure = catalog.resource_runtime_id_for_id("leisure").unwrap();
    assert_eq!(catalog.profile_for_id("leisure_demand").unwrap().home_level_min, 2);
    assert_eq!(catalog.home_class_min(leisure), 1);
    let shipped = super::load_runtime_economy_catalog().unwrap();
    let gated: Vec<(&str, u8)> = shipped
        .all_profiles()
        .iter()
        .filter(|profile| profile.home_level_min > 1)
        .map(|profile| (profile.id.as_str(), profile.home_level_min))
        .collect();
    assert_eq!(
        gated,
        [
            ("dining_demand", 2),
            ("health_care_demand", 2),
            ("car_services_demand", 2),
            ("home_goods_demand", 2),
        ]
    );
    let classed: Vec<&str> = (1..=shipped.resource_count() as u16)
        .filter(|&id| shipped.home_class_min(id) != 0)
        .map(|id| shipped.resource_id_for_runtime_id(id).unwrap())
        .collect();
    assert_eq!(classed, ["dining", "health_care", "car_services", "home_goods"]);
}

// `ECON-67`, the load failures: each message names the profile and the rule.
#[test]
fn a_home_level_fails_the_load_where_the_rules_refuse_it() {
    let town = super::gated_service_town_source();
    let edit = |from: &str, to: &str| {
        assert_eq!(town.matches(from).count(), 1, "{from}");
        town.replace(from, to)
    };
    let supplies = "id = \"basic_household_demand\"\n";
    let shop = "id = \"leisure_shop\"\n";
    // The leisure sink's level: the shipped sinks state levels too.
    let gate = "consumption_rate_per_resident = 0.2\nhome_level_min = 2\n";
    let level = |level: i8| format!("consumption_rate_per_resident = 0.2\nhome_level_min = {level}\n");
    let sink = |resource: &str, level: u8| {
        format!(
            "{town}
[[profiles]]
id = \"second_demand\"
display_name = \"Second\"
kind = \"demand_sink\"
consumption_rate_per_resident = 0.1
home_level_min = {level}

[[profiles.inputs]]
resource = \"{resource}\"
units_per_day = 1.0
"
        )
    };
    for (source, expected) in [
        (edit(gate, &level(0)), "profile 'leisure_demand'.home_level_min must be 1 to 3"),
        (edit(gate, &level(4)), "profile 'leisure_demand'.home_level_min must be 1 to 3"),
        (edit(gate, &level(-1)), "profile 'leisure_demand'.home_level_min must be 1 to 3"),
        (
            edit(supplies, &format!("{supplies}home_level_min = 2\n")),
            "profile 'basic_household_demand'.home_level_min above 1 requires",
        ),
        (
            edit(shop, &format!("{shop}home_level_min = 2\n")),
            "profile 'leisure_shop'.home_level_min above 1 requires a demand sink",
        ),
        (
            sink("household_supplies", 2),
            "profile 'second_demand'.home_level_min above 1 requires a service, and 'household_supplies'",
        ),
        (
            sink("leisure", 3),
            "profiles 'leisure_demand' and 'second_demand' consume 'leisure' with different",
        ),
    ] {
        let Err(error) = super::compile_test_catalog(&source) else {
            panic!("must fail the load: {expected}");
        };
        assert!(error.contains(expected), "{error}");
    }
    assert!(super::compile_test_catalog(&sink("leisure", 2)).is_ok(), "equal levels agree");
}

// `CIV-02`: a profile states its smoke and its noise each with a reach, inside their ranges, and
// no shop is a source.
#[test]
fn a_smoke_or_noise_source_fails_the_load_where_the_rules_refuse_it() {
    let shipped = include_str!("../../../../../../economy/profiles.toml");
    let catalog = super::compile_test_catalog(shipped).unwrap();
    let mill = catalog.profile_for_id("pulp_mill_basic").unwrap().smoke.unwrap();
    assert_eq!((mill.strength, mill.reach_m), (90.0, 1_200.0));
    let mill = catalog.profile_for_id("pulp_mill_basic").unwrap().noise.unwrap();
    assert_eq!((mill.strength, mill.reach_m), (80.0, 300.0));
    let clean = catalog.profile_for_id("electronics_plant_basic").unwrap();
    assert_eq!((clean.smoke, clean.noise), (None, None));

    let stated = |profile: &str, lines: &str| {
        let id = format!("id = \"{profile}\"\n");
        assert_eq!(shipped.matches(&id).count(), 1, "{profile}");
        super::compile_test_catalog(&shipped.replace(&id, &format!("{id}{lines}")))
    };
    let both = "smoke = 5\nsmoke_reach_m = 100\n";
    let plant = "electronics_plant_basic";
    assert!(stated(plant, both).is_ok());
    // The colour of the drawn smoke (`CIV-07`): pale grey unless named, and never without smoke.
    let tone = |lines: &str| {
        stated(plant, lines).map(|catalog| catalog.profile_for_id(plant).unwrap().smoke_tone)
    };
    assert_eq!(tone(both), Ok(0.12));
    assert_eq!(tone(&format!("{both}smoke_tone = 0.1\n")), Ok(0.1));
    assert!(tone("smoke_tone = 0.5\n").unwrap_err().contains("smoke_tone without smoke"));
    let dark = tone(&format!("{both}smoke_tone = 1.1\n")).unwrap_err();
    assert!(dark.contains("'.smoke_tone must be"), "{dark}");
    for (profile, lines, expected) in [
        ("grocery_basic", both, "gives off none"),
        ("car_repair_small", both, "gives off none"),
        ("dining_demand", both, "gives off none"),
        (plant, "smoke = 5\n", "must be stated together"),
        (plant, "smoke_reach_m = 100\n", "must be stated together"),
        (plant, "smoke = 101\nsmoke_reach_m = 100\n", "'.smoke must be"),
        (plant, "smoke = -1\nsmoke_reach_m = 100\n", "'.smoke must be"),
        (plant, "smoke = nan\nsmoke_reach_m = 100\n", "'.smoke must be"),
        (plant, "smoke = 5\nsmoke_reach_m = 39\n", "'.smoke_reach_m must be"),
        (plant, "smoke = 5\nsmoke_reach_m = 1201\n", "'.smoke_reach_m must be"),
    ] {
        for what in ["smoke", "noise"] {
            let (lines, expected) = (lines.replace("smoke", what), expected.replace("smoke", what));
            let Err(error) = stated(profile, &lines) else {
                panic!("must fail the load: {profile} {lines}");
            };
            assert!(error.contains(&expected) && error.contains(profile), "{error}");
        }
    }
}

// `CIV-03`: the six services homes buy have a bit each and nothing else has one; a home of level 1
// buys two of them. Points of the wrong sign and falling limits fail the load.
#[test]
fn the_services_homes_buy_have_a_bit_each_and_happiness_tuning_is_checked() {
    let shipped = super::load_runtime_economy_catalog().unwrap();
    let mut seen = 0_u16;
    let mut services = Vec::new();
    for resource in 1..=shipped.resource_count() as u16 {
        let bit = shipped.home_service_bit(resource);
        if bit != 0 {
            assert!(bit.is_power_of_two() && seen & bit == 0);
            seen |= bit;
            services.push(shipped.resource_id_for_runtime_id(resource).unwrap());
        }
    }
    services.sort_unstable();
    assert_eq!(
        services,
        ["car_services", "dining", "health_care", "health_essentials", "home_goods", "personal_services"]
    );
    assert_eq!([0, 1, 2].map(|class| shipped.home_services(class).count_ones()), [2, 6, 6]);
    assert_eq!(shipped.home_service_bit(0), 0);

    let source = include_str!("../../../../../../economy/profiles.toml");
    for (from, to, says) in [
        ("no_food = -15", "no_food = 15", "a lack must have points of 0 or less"),
        ("trip_minutes = [60, 180, 300]", "trip_minutes = [60, 300, 180]", "rising"),
        ("step_per_day = 3", "step_per_day = 0", "step_per_day > 0"),
        ("dirty_streets = -1", "dirty_streets = 1", "a lack must have points of 0 or less"),
        ("dirty_streets_days = 3", "dirty_streets_days = 0", "above 0"),
        ("home_rises_from = [40, 50]", "home_rises_from = [40, 101]", "at most 100 and not fall"),
        ("home_rises_from = [40, 50]", "home_rises_from = [50, 40]", "at most 100 and not fall"),
        ("ill_without_care = -8", "ill_without_care = 8", "a lack must have points of 0 or less"),
        ("elder_chance = 300", "elder_chance = 5001", "at most 5000 in 10000"),
        ("elder_chance = 300\ndays = 5", "elder_chance = 300\ndays = 0", "days above 0"),
        ("ambulance_one_in = 3", "ambulance_one_in = 0", "ambulance_one_in above 0"),
    ] {
        assert_eq!(source.matches(from).count(), 1, "{from}");
        let error = super::compile_test_catalog(&source.replace(from, to)).unwrap_err();
        assert!(error.contains(says), "{error}");
    }
}

// `ECON-67`: the flag names the services residents are seen visiting; a home class's rate sums
// those it buys. The shipped catalog has personal services for every home, and dining, health
// care, car services and home goods from level 2 on.
#[test]
fn the_visits_flag_compiles_onto_the_services_and_the_home_classes_rates() {
    let visited = |catalog: &super::RuntimeEconomyCatalog| -> Vec<(String, usize, f32)> {
        catalog
            .visited_services()
            .iter()
            .map(|service| {
                let id = catalog.resource_id_for_runtime_id(service.resource).unwrap();
                (id.to_owned(), service.home_class_min, service.rate_per_resident)
            })
            .collect()
    };
    let shipped = super::load_runtime_economy_catalog().unwrap();
    let personal = ("personal_services".to_owned(), 0, 0.1);
    let dining = ("dining".to_owned(), 1, 0.15);
    let health = ("health_care".to_owned(), 1, 0.05);
    let car = ("car_services".to_owned(), 1, 0.1);
    let goods = ("home_goods".to_owned(), 1, 0.05);
    assert_eq!(
        visited(&shipped),
        [personal.clone(), dining, health, car, goods]
    );
    let better = 0.1_f32 + 0.15 + 0.05 + 0.1 + 0.05;
    assert_eq!([0, 1, 2].map(|class| shipped.visit_rate(class)), [0.1, better, better]);

    let source = super::gated_service_town_source();
    let town = super::compile_test_catalog(&source).unwrap();
    let leisure = ("leisure".to_owned(), 1, 0.2);
    assert_eq!(visited(&town), [personal, leisure]);
    let both = 0.1_f32 + 0.2;
    assert_eq!([0, 1, 2].map(|class| town.visit_rate(class)), [0.1, both, both]);

    let supplies = "id = \"household_supplies\"\nquantity_unit = \"kg\"\n";
    assert_eq!(source.matches(supplies).count(), 1);
    let flagged = source.replace(supplies, &format!("{supplies}visits = true\n"));
    let Err(error) = super::compile_test_catalog(&flagged) else {
        panic!("a visited good must fail the load");
    };
    assert!(error.contains("resource 'household_supplies'.visits requires a service"), "{error}");
}

#[test]
fn visits_by_car_requires_visits_and_an_unambiguous_store() {
    let source = include_str!("../../../../../../economy/profiles.toml");
    let catalog = super::compile_test_catalog(source).unwrap();
    for service in catalog.visited_services() {
        let id = catalog.resource_id_for_runtime_id(service.resource).unwrap();
        assert_eq!(service.by_car, id == "car_services", "{id}");
    }
    for id in ["service_station", "car_repair_small", "personal_service_small"] {
        assert_eq!(catalog.profile_for_id(id).unwrap().visits_by_car, id != "personal_service_small");
    }
    let invalid = source.replace("visits = true\nvisits_by_car", "visits_by_car");
    let error = super::compile_test_catalog(&invalid).unwrap_err();
    assert!(error.contains("'car_services'.visits_by_car requires visits = true"), "{error}");

    let mixed = source.replacen(
        "resource = \"car_services\"",
        "resource = \"dining\"\nunits_per_day = 1.0\n[[profiles.outputs]]\nresource = \"car_services\"",
        1,
    );
    let error = super::compile_test_catalog(&mixed).unwrap_err();
    assert!(error.contains("'service_station' mixes visited services"), "{error}");
}

// `ECON-74`: a cemetery hires and uses electricity, no more; one that buys, sells, serves a
// utility or has no job fails the load. Two are shipped.
#[test]
fn a_cemetery_has_jobs_and_no_goods() {
    use super::EconomyProfileRuntimeKind::Cemetery;
    let source = super::churchyard_town_source();
    let town = super::compile_test_catalog(&source).unwrap();
    let churchyard = town.profile_for_id("churchyard_test").unwrap();
    assert_eq!((churchyard.kind, churchyard.worker_capacity), (Cemetery, 5));
    assert!(churchyard.runtime_supported);
    assert_eq!(churchyard.average_daily_wage(), 90.0);
    assert_eq!(churchyard.electricity_demand_kwh_per_day(1.0, 1.0, 0), 10.0);
    let shipped = super::load_runtime_economy_catalog().unwrap();
    let cemeteries: Vec<_> = (shipped.all_profiles().iter())
        .filter(|profile| profile.kind == Cemetery)
        .map(|profile| {
            assert!(profile.runtime_supported);
            assert_eq!(profile.average_daily_wage(), 90.0);
            let kwh = profile.electricity_demand_kwh_per_day(1.0, 1.0, 0);
            (profile.id.as_str(), profile.worker_capacity, kwh)
        })
        .collect();
    assert_eq!(cemeteries, [("churchyard_basic", 5, 10.0), ("cemetery_large", 18, 20.0)]);
    for bad in [
        source.replace("kind = \"cemetery\"\nworker_capacity = 5", "kind = \"cemetery\""),
        format!("{source}\n[[profiles.inputs]]\nresource = \"machinery\"\nunits_per_day = 1.0\n"),
        format!("{source}\n[[profiles.outputs]]\nresource = \"machinery\"\nunits_per_day = 1.0\n"),
        format!("{source}utility_service = \"water\"\nutility_quantity_unit = \"m3\"\n"),
    ] {
        let Err(error) = super::compile_test_catalog(&bad) else {
            panic!("a cemetery with goods or without jobs must fail the load");
        };
        assert!(error.contains("cemetery requires worker capacity"), "{error}");
    }
}

// `ECON-78`: a school has places, jobs and what it gives, no more; one without any of them or with
// goods fails the load, and so do places on another kind. Two are shipped.
#[test]
fn a_school_has_places_and_jobs_and_no_goods() {
    use super::EconomyProfileRuntimeKind::School;
    use super::{EducationTier, SchoolProfile};
    let source = super::school_town_source();
    let shipped = super::load_runtime_economy_catalog().unwrap();
    let schools: Vec<_> = (shipped.all_profiles().iter())
        .filter(|profile| profile.kind == School)
        .map(|profile| {
            assert!(profile.runtime_supported);
            assert_eq!(profile.average_daily_wage(), 90.0);
            let jobs = profile.jobs_by_level(profile.worker_capacity);
            (profile.id.as_str(), profile.school.unwrap(), jobs)
        })
        .collect();
    let gives = |places, gives| SchoolProfile { places, gives };
    assert_eq!(
        schools,
        [
            ("school_town", gives(150, EducationTier::Secondary), [2, 6, 7]),
            ("university", gives(520, EducationTier::Higher), [6, 15, 31]),
        ]
    );
    for profile in shipped.all_profiles() {
        assert_eq!(profile.school.is_some(), profile.kind == School, "{}", profile.id);
    }
    assert!(super::compile_test_catalog(&source).is_ok());
    for (bad, says) in [
        (source.replace("places = 30\n", ""), "school requires"),
        (source.replace("places = 30\n", "places = 0\n"), "school requires"),
        (source.replace("places = 30\ngives = \"secondary\"\n", "places = 30\n"), "school requires"),
        (source.replace("worker_capacity = 3\njob_shares = { higher = 50", "job_shares = { higher = 50"), "school requires"),
        (source.replace("places = 30\ngives = \"secondary\"\n", "places = 30\ngives = \"none\"\n"), "unknown variant"),
        (format!("{source}\n[[profiles.inputs]]\nresource = \"machinery\"\nunits_per_day = 1.0\n"), "school requires"),
        (format!("{source}\n[[profiles.outputs]]\nresource = \"machinery\"\nunits_per_day = 1.0\n"), "school requires"),
        (format!("{source}utility_service = \"water\"\nutility_quantity_unit = \"m3\"\n"), "school requires"),
        (source.replace("kind = \"cemetery\"\n", "kind = \"cemetery\"\nplaces = 5\n"), "require the kind 'school'"),
    ] {
        assert_ne!(bad, source);
        let Err(error) = super::compile_test_catalog(&bad) else {
            panic!("the load must fail: {says}");
        };
        assert!(error.contains(says), "{error}");
    }
}

// `CIV-04`: a hospital has beds and jobs, one for each bed in use, no more; one without either or
// with goods fails the load, and so do beds on another kind. One is shipped.
#[test]
fn a_hospital_has_beds_and_jobs_and_no_goods() {
    use super::EconomyProfileRuntimeKind::Hospital;
    let shipped = super::load_runtime_economy_catalog().unwrap();
    for profile in shipped.all_profiles() {
        assert_eq!(profile.hospital.is_some(), profile.kind == Hospital, "{}", profile.id);
        assert_eq!(profile.kind == Hospital, profile.id == "hospital_city", "{}", profile.id);
    }
    let profile = shipped.profile_for_id("hospital_city").unwrap();
    assert!(profile.runtime_supported);
    assert_eq!((profile.average_daily_wage(), profile.jobs_by_level(60)), (90.0, [12, 30, 18]));
    let hospital = profile.hospital.unwrap();
    assert_eq!([0, 1, 59, 60, 61].map(|patients| hospital.positions(patients)), [0, 1, 59, 60, 60]);

    let source = include_str!("../../../../../../economy/profiles.toml");
    let with = |more: &str| source.replace("beds = 60\n", &format!("beds = 60\n{more}\n"));
    for (bad, says) in [
        (source.replace("beds = 60\n", ""), "hospital requires"),
        (source.replace("beds = 60\n", "beds = 0\n"), "hospital requires"),
        (source.replace("beds = 60\nworker_capacity = 60\n", "beds = 60\n"), "hospital requires"),
        (with("inputs = [{ resource = \"machinery\", units_per_day = 1.0 }]"), "hospital requires"),
        (with("outputs = [{ resource = \"machinery\", units_per_day = 1.0 }]"), "hospital requires"),
        (with("utility_service = \"water\"\nutility_quantity_unit = \"m3\""), "hospital requires"),
        (with("places = 5"), "require the kind 'school'"),
        (source.replace("places = 150\n", "places = 150\nbeds = 5\n"), "require the kind 'hospital'"),
    ] {
        assert_ne!(bad, source);
        let Err(error) = super::compile_test_catalog(&bad) else {
            panic!("the load must fail: {says}");
        };
        assert!(error.contains(says), "{error}");
    }
}

// `ECON-82`: one shipped profile takes its resource from standing forest. Only a field producer
// may, and no field grows the same resource: an area's resource tells which of the two it is.
#[test]
fn only_a_field_producer_harvests_a_stand_and_no_field_grows_its_resource() {
    let shipped = super::load_runtime_economy_catalog().unwrap();
    let forestry: Vec<_> = (shipped.all_profiles().iter())
        .filter(|profile| profile.harvests_forest)
        .map(|profile| profile.id.as_str())
        .collect();
    assert_eq!(forestry, ["forestry_basic"]);
    assert!(shipped.harvested_from_forest("logs") && !shipped.harvested_from_forest("grain"));
    let source = include_str!("../../../../../../economy/profiles.toml");
    let stand = "stand = \"forest\"\n";
    let at = source.find("id = \"grain_farm_basic\"\n").unwrap();
    let ports = source[at..].find("[[profiles.outputs]]\n").unwrap() + at;
    let logs = "[[profiles.outputs]]\nresource = \"logs\"\nunits_per_day = 1.0\n\n";
    for (bad, says) in [
        (source.replacen(stand, "stand = \"meadow\"\n", 1), "unknown variant"),
        (
            source.replacen("id = \"sawmill_basic\"\n", &format!("id = \"sawmill_basic\"\n{stand}"), 1),
            "'sawmill_basic'.stand requires a field producer",
        ),
        (
            format!("{}{logs}{}", &source[..ports], &source[ports..]),
            "profile 'grain_farm_basic' grows 'logs', which another profile harvests",
        ),
    ] {
        assert_ne!(bad, source);
        let Err(error) = super::compile_test_catalog(&bad) else {
            panic!("the load must fail: {says}");
        };
        assert!(error.contains(says), "{error}");
    }
}

// `ECON-81`: a service store may need goods, but opens without them, as a factory does; a service
// itself cannot be stored. A positive opening stock fails the load.
#[test]
fn a_service_store_may_need_goods_but_opens_without_stock() {
    let source = super::goods_barber_source();
    let catalog = super::compile_test_catalog(&source).unwrap();
    let barber = catalog.profile_for_id("personal_service_small").unwrap();
    assert!(barber.runtime_supported);
    assert_eq!(barber.inputs.len(), 1);
    assert_eq!(barber.input_inventory_targets(&barber.inputs[0], 1.0), (160.0, 80.0, 20.0));
    let (before, own) = source.split_once("id = \"personal_service_small\"\n").unwrap();
    let own = own.replacen("starting_inventory_days = 0.0", "starting_inventory_days = 4.0", 1);
    let bad = format!("{before}id = \"personal_service_small\"\n{own}");
    let Err(error) = super::compile_test_catalog(&bad) else {
        panic!("a service store with opening stock must fail the load");
    };
    assert!(error.contains("'personal_service_small' is a service store and opens without stock"), "{error}");
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Paper balance checks for the shipped `economy/profiles.toml` (`ECON-11`).
//!
//! These evaluate authored recipes, wages and prices at full staffing without running the
//! simulation. Outputs sell, and locally produced inputs are bought, at the catalog unit price;
//! import-only inputs pay the `OWA` import multiplier. Utility bills, property and profit tax,
//! freight and finite customer volumes are left out, so passing is necessary for a solvent business but
//! not sufficient. See `docs/economy.md#growth-redesign-econ-11econ-14-dem-02`.
//! The `starter_ledger` child module adds the ECON-14 imported-input, overhead and household
//! worksheet; its assumptions are documented separately from these original balance checks.

use crate::simulation::economy::definitions::{
    EconomyProfileRuntime, EconomyProfileRuntimeKind, ResourceRuntimeId, RuntimeEconomyCatalog,
    RuntimeEconomyTuning, load_runtime_economy_catalog,
    load_runtime_economy_tuning,
};
use crate::simulation::economy::households::HouseholdEssentials;
use crate::simulation::work_area::{
    minimum_work_area_workers, profile_kind_uses_explicit_work_area,
};

mod power_ledger;
mod producer_ledger;
mod starter_ledger;

/// Closed-chain jobs per 1,000 residents for the shipped profiles. Update it deliberately when
/// a tuning change moves the figure; `ECON-14` is expected to. It was 144.65: `ECON-44`'s food
/// factory makes 25 kg a worker instead of 20 (50 jobs become 40), and the offices that sell the
/// chain's businesses their services (`ECON-41`) add 5.19. The paper those offices buy
/// (`ECON-81`) adds 0.03.
const CLOSED_CHAIN_JOBS_PER_1000_RESIDENTS: f64 = 139.86;

/// Privately run profiles whose payroll must be covered by sales.
fn is_business(kind: EconomyProfileRuntimeKind) -> bool {
    use EconomyProfileRuntimeKind::*;
    matches!(
        kind,
        Producer | FieldProducer | Processor | Store | ServiceStore | Extractor
    )
}

/// Industrial profiles that may export to the `OWA`. Producers and processors export only from
/// industrial zones, which is where the shipped assets place them.
fn is_basic_industry(kind: EconomyProfileRuntimeKind) -> bool {
    use EconomyProfileRuntimeKind::*;
    matches!(kind, Producer | FieldProducer | Processor | Extractor)
}

/// Workers per building, or per hectare for area-staffed profiles.
fn workers_per_unit_scale(profile: &EconomyProfileRuntime) -> f64 {
    if profile_kind_uses_explicit_work_area(profile.kind) {
        f64::from(profile.workers_per_hectare)
    } else {
        f64::from(profile.worker_capacity)
    }
}

/// One building, or for area-staffed profiles the smallest area (in hectares, at least one) at
/// which the field staffing floor no longer binds.
fn reference_scale(profile: &EconomyProfileRuntime) -> f64 {
    let floor_workers = f64::from(minimum_work_area_workers(profile.kind));
    let workers = workers_per_unit_scale(profile);
    if profile_kind_uses_explicit_work_area(profile.kind) && workers > 0.0 {
        (floor_workers / workers).max(1.0)
    } else {
        1.0
    }
}

/// Inputs bought from other businesses; same-resource upkeep is netted out of the output.
fn purchased_inputs(
    profile: &EconomyProfileRuntime,
) -> impl Iterator<Item = (ResourceRuntimeId, f64)> {
    profile
        .inputs
        .iter()
        .filter(|port| profile.output_port(port.resource_runtime_id).is_none())
        .map(|port| (port.resource_runtime_id, f64::from(port.units_per_day)))
}

fn resource_name(catalog: &RuntimeEconomyCatalog, resource: ResourceRuntimeId) -> &str {
    catalog
        .resource_id_for_runtime_id(resource)
        .unwrap_or("<unknown>")
}

/// The business profile producing `resource`, or `None` when it is import-only. Several sizes
/// of producer for one good (`ECON-32`, `ECON-84`) sell it at one price: the chain counts the
/// largest.
fn local_producer(
    catalog: &RuntimeEconomyCatalog,
    resource: ResourceRuntimeId,
) -> Option<&EconomyProfileRuntime> {
    let producers = || {
        catalog
            .all_profiles()
            .iter()
            .filter(|profile| is_business(profile.kind) && profile.output_port(resource).is_some())
    };
    let mut producers = producers();
    let mut producer = producers.next()?;
    for other in producers {
        assert_eq!(
            other.unit_price_currency,
            producer.unit_price_currency,
            "resource '{}' has producers at several prices; the chain model needs one",
            resource_name(catalog, resource)
        );
        let units = |profile: &EconomyProfileRuntime| profile.outputs[0].units_per_day;
        if units(other) > units(producer) {
            producer = other;
        }
    }
    assert_eq!(
        producer.outputs.len(),
        1,
        "profile '{}' has several outputs; the chain model needs one",
        producer.id
    );
    Some(producer)
}

fn unit_price(catalog: &RuntimeEconomyCatalog, resource: ResourceRuntimeId) -> f64 {
    f64::from(
        catalog
            .unit_price_for_resource(resource)
            .expect("compiled resources have a price"),
    )
}

fn purchase_price(
    catalog: &RuntimeEconomyCatalog,
    tuning: &RuntimeEconomyTuning,
    resource: ResourceRuntimeId,
) -> f64 {
    let price = unit_price(catalog, resource);
    if local_producer(catalog, resource).is_some() {
        price
    } else {
        price * f64::from(tuning.owa_import_price_multiplier)
    }
}

/// Daily wages of a crew of `workers` at the top of the band, each job at its level's factor
/// (`ECON-35`).
fn top_payroll(profile: &EconomyProfileRuntime, workers: u32) -> f64 {
    let average = f64::from(profile.average_daily_wage());
    if average <= 0.0 {
        return 0.0;
    }
    profile.daily_payroll(workers) * f64::from(profile.wage_max_currency_per_day) / average
}

/// Daily money flows of one profile at its reference scale and full staffing.
struct DailyBalance {
    revenue: f64,
    wages: f64,
    input_cost: f64,
    /// Business services (`ECON-41`), all of them bought at the outside price.
    service_cost: f64,
}

impl DailyBalance {
    /// `sale_multiplier` scales the catalog price of every output (`1.0` for local sales).
    fn at_full_staffing(
        profile: &EconomyProfileRuntime,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        sale_multiplier: f64,
    ) -> Self {
        let scale = reference_scale(profile);
        let revenue: f64 = profile
            .outputs
            .iter()
            .map(|port| {
                f64::from(profile.net_output_units_per_day(port))
                    * unit_price(catalog, port.resource_runtime_id)
                    * sale_multiplier
            })
            .sum();
        let input_cost: f64 = purchased_inputs(profile)
            .map(|(resource, units)| units * purchase_price(catalog, tuning, resource))
            .sum();
        Self {
            revenue: revenue * scale,
            // A hectare's workers may be a fraction; their jobs ask for no schooling.
            wages: if profile_kind_uses_explicit_work_area(profile.kind) {
                workers_per_unit_scale(profile)
                    * scale
                    * f64::from(profile.wage_max_currency_per_day)
            } else {
                top_payroll(profile, profile.worker_capacity)
            },
            input_cost: input_cost * scale,
            service_cost: profile
                .service_inputs
                .iter()
                .map(|need| {
                    f64::from(need.units_per_day) * f64::from(need.outside_unit_price_currency)
                })
                .sum::<f64>()
                * scale,
        }
    }

    fn profit(&self) -> f64 {
        self.revenue - self.wages - self.input_cost - self.service_cost
    }
}

/// Lists every profile selected by `include` that loses money at `sale_multiplier`.
fn loss_making_profiles(
    catalog: &RuntimeEconomyCatalog,
    tuning: &RuntimeEconomyTuning,
    include: fn(EconomyProfileRuntimeKind) -> bool,
    sale_multiplier: f64,
) -> Vec<String> {
    catalog
        .all_profiles()
        .iter()
        .filter(|profile| include(profile.kind))
        .filter_map(|profile| {
            let balance = DailyBalance::at_full_staffing(profile, catalog, tuning, sale_multiplier);
            (balance.profit() < 0.0).then(|| {
                format!(
                    "{}: revenue {:.1} - wages {:.1} - inputs {:.1} - services {:.1} = {:.1}/day",
                    profile.id,
                    balance.revenue,
                    balance.wages,
                    balance.input_cost,
                    balance.service_cost,
                    balance.profit()
                )
            })
        })
        .collect()
}

const MAX_CHAIN_DEPTH: usize = 64;

/// Jobs needed to supply `units_per_day` of `resource` through local producers, upstream
/// included. Area-staffed producers use their reference-scale density (20 ha grain farms).
/// Farm subdivision matters: this excludes both the small-field floor and large-field ceiling,
/// so it is a repeatable comparison ledger, not a prediction for every city layout.
fn jobs_to_supply(
    catalog: &RuntimeEconomyCatalog,
    resource: ResourceRuntimeId,
    units_per_day: f64,
    depth: usize,
) -> f64 {
    // A chain may loop back through upkeep (steel mill -> machinery -> steel); each lap shrinks
    // the demand geometrically, so the sum stops once a lap is below a millionth of a kg. A
    // loop that does not shrink runs into the depth cap instead.
    if units_per_day < 1e-9 {
        return 0.0;
    }
    assert!(
        depth <= MAX_CHAIN_DEPTH,
        "supply chain for '{}' does not converge",
        resource_name(catalog, resource)
    );
    let Some(producer) = local_producer(catalog, resource) else {
        return 0.0;
    };
    let port = producer
        .output_port(resource)
        .expect("producer outputs resource");
    let net_output = f64::from(producer.net_output_units_per_day(port));
    assert!(
        net_output > 0.0,
        "profile '{}' produces no net '{}'",
        producer.id,
        resource_name(catalog, resource)
    );
    let scale = units_per_day / net_output;
    let upstream: f64 = purchased_inputs(producer)
        .chain(
            (producer.service_inputs.iter())
                .map(|need| (need.resource_runtime_id, f64::from(need.units_per_day))),
        )
        .map(|(input, units)| jobs_to_supply(catalog, input, units * scale, depth + 1))
        .sum();
    workers_per_unit_scale(producer) * scale + upstream
}

/// Jobs per resident in the closed supply chain: everything a resident of a level-one home
/// consumes, made locally, with no exports. City-owned utilities are excluded, as are the services
/// only better homes buy (`ECON-67`).
fn closed_chain_jobs_per_resident(catalog: &RuntimeEconomyCatalog) -> f64 {
    catalog
        .all_profiles()
        .iter()
        .filter(|profile| {
            profile.kind == EconomyProfileRuntimeKind::DemandSink && profile.home_level_min == 1
        })
        .flat_map(|sink| {
            sink.inputs
                .iter()
                .map(|port| (port.resource_runtime_id, sink.consumption_rate_per_resident))
        })
        .map(|(resource, rate)| jobs_to_supply(catalog, resource, f64::from(rate), 0))
        .sum()
}

#[test]
fn shipped_businesses_are_solvent_at_full_staffing() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let losses = loss_making_profiles(&catalog, &tuning, is_business, 1.0);
    assert!(
        losses.is_empty(),
        "insolvent profiles:\n{}",
        losses.join("\n")
    );
}

#[test]
fn solvency_check_reports_a_profile_whose_wages_exceed_revenue() {
    let mut catalog = (*load_runtime_economy_catalog().unwrap()).clone();
    let tuning = load_runtime_economy_tuning().unwrap();
    let grocery = catalog
        .profiles
        .iter_mut()
        .find(|profile| profile.id == "grocery_basic")
        .unwrap();
    grocery.wage_max_currency_per_day = 1_000.0;
    let losses = loss_making_profiles(&catalog, &tuning, is_business, 1.0);
    assert_eq!(losses.len(), 1, "{losses:?}");
    assert!(losses[0].starts_with("grocery_basic:"), "{}", losses[0]);
}

#[test]
fn basic_industries_profit_from_exporting_all_output() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let losses = loss_making_profiles(
        &catalog,
        &tuning,
        is_basic_industry,
        f64::from(tuning.owa_export_price_multiplier),
    );
    assert!(
        losses.is_empty(),
        "basic industries losing money on exports:\n{}",
        losses.join("\n")
    );
}

/// `ECON-51` round PT-2: a 60 ha field pays its six workers at the top wage and its machinery.
#[test]
fn a_sixty_hectare_peat_field_pays_its_top_wage() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let profile = catalog.profile_for_id("peat_field_basic").unwrap();
    assert_eq!(reference_scale(profile), 1.0, "the balance is one hectare's");
    let hectare = DailyBalance::at_full_staffing(profile, &catalog, &tuning, 1.0);
    let [sales, wages, machinery, left] =
        [hectare.revenue, hectare.wages, hectare.input_cost, hectare.profit()].map(|v| v * 60.0);
    eprintln!(
        "peat_field_basic, 60 ha, top wage: sales {sales:.1} - wages {wages:.1} - machinery \
         {machinery:.1} = {left:.1}/day"
    );
    for (value, paper) in [(sales, 960.0), (wages, 600.0), (machinery, 60.0), (left, 300.0)] {
        assert!((value - paper).abs() < 0.01, "{value} against {paper}");
    }
}

/// `ECON-82` round F1: 100 ha of forest pays its ten workers at the top wage and its machinery.
#[test]
fn a_hundred_hectares_of_forest_pay_their_top_wage() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let profile = catalog.profile_for_id("forestry_basic").unwrap();
    assert!(profile.harvests_forest);
    // The balance is of the area two workers, a field's fewest, harvest.
    let hundred = 100.0 / reference_scale(profile);
    let day = DailyBalance::at_full_staffing(profile, &catalog, &tuning, 1.0);
    let [sales, wages, machinery, left] =
        [day.revenue, day.wages, day.input_cost, day.profit()].map(|v| v * hundred);
    eprintln!(
        "forestry_basic, 100 ha, top wage: sales {sales:.1} - wages {wages:.1} - machinery \
         {machinery:.1} = {left:.1}/day"
    );
    for (value, paper) in [(sales, 4_000.0), (wages, 1_000.0), (machinery, 100.0), (left, 2_900.0)] {
        assert!((value - paper).abs() < 0.05, "{value} against {paper}");
    }
}

#[test]
fn closed_chain_jobs_per_thousand_residents_matches_recorded_baseline() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let jobs = closed_chain_jobs_per_resident(&catalog) * 1_000.0;
    assert!(
        (jobs - CLOSED_CHAIN_JOBS_PER_1000_RESIDENTS).abs() < 0.01,
        "closed chain gives {jobs:.2} jobs per 1,000 residents; recorded baseline is \
         {CLOSED_CHAIN_JOBS_PER_1000_RESIDENTS}"
    );
}

/// Tax and power the paper balance leaves out, per plant and day (design table of `ECON-35`).
const PLANT_OVERHEAD_CURRENCY_PER_DAY: f64 = 100.0;

#[test]
fn electronics_plant_is_solvent_at_top_wage() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let plant = catalog.profile_for_id("electronics_plant_basic").unwrap();
    let balance = DailyBalance::at_full_staffing(plant, &catalog, &tuning, 1.0);
    let margin = balance.profit() - PLANT_OVERHEAD_CURRENCY_PER_DAY;
    println!(
        "electronics_plant_basic: revenue {:.1} - wages {:.1} - inputs {:.1} - services {:.1} - overhead {:.1} = {margin:.1}/day",
        balance.revenue,
        balance.wages,
        balance.input_cost,
        balance.service_cost,
        PLANT_OVERHEAD_CURRENCY_PER_DAY
    );
    assert!(margin >= 250.0, "paper margin {margin:.1}/day is below 250");
}

#[test]
fn components_factory_earns_350_a_day_at_top_wage() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let factory = catalog.profile_for_id("components_factory_basic").unwrap();
    let balance = DailyBalance::at_full_staffing(factory, &catalog, &tuning, 1.0);
    let margin = balance.profit() - PLANT_OVERHEAD_CURRENCY_PER_DAY;
    println!(
        "components_factory_basic: revenue {:.1} - wages {:.1} - inputs {:.1} - services {:.1} - overhead {:.1} = {margin:.1}/day",
        balance.revenue,
        balance.wages,
        balance.input_cost,
        balance.service_cost,
        PLANT_OVERHEAD_CURRENCY_PER_DAY
    );
    assert!(margin >= 350.0, "paper margin {margin:.1}/day is below 350");
}

#[test]
fn gas_station_store_earns_337_a_day_at_top_wage() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let station = catalog.profile_for_id("fuel_station_small").unwrap();
    let balance = DailyBalance::at_full_staffing(station, &catalog, &tuning, 1.0);
    println!(
        "fuel_station_small: revenue {:.1} - wages {:.1} - inputs {:.1} - services {:.1} = {:.1}/day",
        balance.revenue,
        balance.wages,
        balance.input_cost,
        balance.service_cost,
        balance.profit()
    );
    assert!((balance.profit() - 337.5).abs() < 1.0, "{:.1}", balance.profit());
}

// The accepted wood design: at least 450 a day before the service, at least 280 with it bought.
#[test]
fn wood_industry_profiles_earn_280_a_day_buying_services_at_top_wage() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    for id in [
        "sawmill_basic",
        "pulp_mill_basic",
        "paper_mill_small",
        "furniture_factory_basic",
        "print_shop_small",
        "element_factory_basic",
    ] {
        let mill = catalog.profile_for_id(id).unwrap();
        let balance = DailyBalance::at_full_staffing(mill, &catalog, &tuning, 1.0);
        let margin = balance.profit() - PLANT_OVERHEAD_CURRENCY_PER_DAY;
        println!(
            "{id}: revenue {:.1} - wages {:.1} - inputs {:.1} - services {:.1} - overhead {:.1} = {margin:.1}/day",
            balance.revenue,
            balance.wages,
            balance.input_cost,
            balance.service_cost,
            PLANT_OVERHEAD_CURRENCY_PER_DAY
        );
        assert!(margin >= 280.0, "{id}: paper margin {margin:.1}/day is below 280");
    }
}

// `ECON-84`: the accepted design's figure of each new workplace, sales less top wages, inputs
// and business services. The small ones are thinner than the wood round's bar of 280.
#[test]
fn small_industries_rows_match_at_top_wage() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    for (id, paper) in [
        ("print_shop_small", 618.0),
        ("element_factory_basic", 778.0),
        ("machine_shop_small", 231.0),
        ("joinery_small", 161.0),
        ("bakery_small", 470.0),
    ] {
        let profile = catalog.profile_for_id(id).unwrap();
        let balance = DailyBalance::at_full_staffing(profile, &catalog, &tuning, 1.0);
        println!(
            "{id}: revenue {:.1} - wages {:.1} - inputs {:.1} - services {:.1} = {:.1}/day",
            balance.revenue,
            balance.wages,
            balance.input_cost,
            balance.service_cost,
            balance.profit()
        );
        assert!((balance.profit() - paper).abs() < 1.0, "{id}: {:.1} against {paper}", balance.profit());
    }
}

/// Daily margin of every business before and after it buys its whole service need outside.
#[test]
fn businesses_stay_solvent_buying_every_service_outside() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    for profile in catalog.all_profiles().iter().filter(|p| is_business(p.kind)) {
        let balance = DailyBalance::at_full_staffing(profile, &catalog, &tuning, 1.0);
        let after = balance.profit();
        println!(
            "{}: margin {:.1} without services, {after:.1} with them",
            profile.id,
            after + balance.service_cost
        );
        assert!(after >= 0.0, "{} loses {after:.1}/day", profile.id);
    }
}

// The office at the city's full need sells all it can make, at the top wage.
#[test]
fn an_office_selling_all_its_capacity_clears_five_hundred_a_day() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let office = catalog.profile_for_id("office_small").unwrap();
    let balance = DailyBalance::at_full_staffing(office, &catalog, &tuning, 1.0);
    println!(
        "office_small: revenue {:.1} - wages {:.1} = {:.1}/day",
        balance.revenue,
        balance.wages,
        balance.profit()
    );
    assert!(balance.profit() >= 500.0, "{:.1}/day", balance.profit());
}

// `ECON-67`: the four services of better homes at the top wage with every cost, before the profit
// tax: full sale, half sale with half the crew, and one worker at full work.
#[test]
fn services_of_better_homes_rows_match_at_top_wage() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let power = f64::from(
        catalog
            .profile_for_id("power_plant_basic")
            .unwrap()
            .unit_price_currency,
    );
    for (id, paper) in [
        // Before the shares of `ECON-35` (round AE-M1): 2,023 for the restaurant's whole crew,
        // 1,020, 497 and 61 for the clinic, 2,670 for the home goods store's whole crew.
        // Before its goods (`ECON-81`): 1,994.5, 998 and 315 for the restaurant, 1,122, 548 and
        // 261 for the service station, 2,640, 1,322 and 311 for the home goods store. The office
        // had no row before its goods.
        ("restaurant_small", [1394.5, 698.0, 215.0]),
        ("clinic_small", [1640.0, 807.0, 161.0]),
        ("service_station", [962.0, 468.0, 221.0]),
        // The station's twin on industrial land (`ECON-85`): its tax and one trained mechanic.
        ("car_repair_small", [921.0, 457.6, 210.9]),
        ("home_goods_store", [1745.0, 874.5, 199.0]),
        ("office_small", [1632.0, 802.5, 91.0]),
    ] {
        let tax = f64::from(if id == "car_repair_small" {
            tuning.fiscal.industrial_property_tax_per_building_per_day
        } else {
            tuning.fiscal.commercial_property_tax_per_building_per_day
        });
        let profile = catalog.profile_for_id(id).unwrap();
        let full = DailyBalance::at_full_staffing(profile, &catalog, &tuning, 1.0);
        let crew = f64::from(profile.worker_capacity);
        for (workers, paper) in [crew, crew / 2.0, 1.0].into_iter().zip(paper) {
            // Sales and the service need follow the funded crew, wages its jobs by level.
            let share = workers / crew;
            let kwh = f64::from(profile.electricity_demand_kwh_per_day(0.0, share as f32, 0));
            let wages = top_payroll(profile, workers as u32);
            let margin = (full.profit() + full.wages) * share - wages - kwh * power - tax;
            println!(
                "{id}, {workers} workers: sales {:.1} - wages {:.1} - services {:.1} - power {:.1} - property tax {tax:.1} = {margin:.1}/day",
                full.revenue * share,
                wages,
                full.service_cost * share,
                kwh * power,
            );
            assert!((margin - paper).abs() < 1.0, "{id}: {margin:.1} against {paper}");
        }
    }
}

// `ECON-67`: a gated service is no essential: a level-one member pays what it paid without them.
#[test]
fn services_of_better_homes_leave_the_essentials_of_a_level_one_member() {
    let catalog = load_runtime_economy_catalog().unwrap();
    let tuning = load_runtime_economy_tuning().unwrap();
    let mut without = (*catalog).clone();
    without
        .profiles
        .retain(|profile| {
            ![
                "dining_demand",
                "health_care_demand",
                "car_services_demand",
                "home_goods_demand",
            ]
            .contains(&profile.id.as_str())
        });
    assert_eq!(without.profiles.len() + 4, catalog.profiles.len());
    let essentials = |catalog: &RuntimeEconomyCatalog| {
        HouseholdEssentials::new(catalog, &tuning, tuning.fiscal.household_vat_rate).per_member
    };
    let (before, after) = (essentials(&without), essentials(&catalog));
    println!("essentials of a level-one member: {before:.4} before, {after:.4} after");
    assert_eq!(before.to_bits(), after.to_bits());

    // What a level-two member pays for the four services, against what the poorest level-two
    // household keeps after its essentials: its income is the level's ratio times them.
    let services: f64 = catalog
        .all_profiles()
        .iter()
        .filter(|sink| sink.kind == EconomyProfileRuntimeKind::DemandSink && sink.home_level_min == 2)
        .flat_map(|sink| {
            sink.inputs.iter().map(|port| {
                f64::from(sink.consumption_rate_per_resident)
                    * f64::from(port.units_per_day)
                    * unit_price(&catalog, port.resource_runtime_id)
            })
        })
        .sum();
    let essentials = HouseholdEssentials::new(&catalog, &tuning, tuning.fiscal.household_vat_rate);
    let ratio = f64::from(tuning.households.residential_income_ratio_min_by_level[1]);
    for members in [1.0, 2.0, 4.0, 8.0, 1000.0] {
        let cost = f64::from(essentials.per_member) * members + f64::from(essentials.per_home);
        let share = services * members / ((ratio - 1.0) * cost);
        println!(
            "{members} members: essentials {cost:.2}, services {:.2}, {:.1} % of the rest",
            services * members,
            share * 100.0
        );
        assert!(share <= 0.5);
    }
    assert!((services - 11.0).abs() < 1e-5, "{services}");
}

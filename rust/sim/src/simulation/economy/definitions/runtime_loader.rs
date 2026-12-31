// SPDX-License-Identifier: GPL-3.0-or-later

//! Cached loading of shipped runtime economy tuning and catalog data.

use super::io::parse_shipped_profiles;
use super::runtime::{RuntimeEconomyCatalog, RuntimeEconomyTuning};
use super::runtime_compile::compile_runtime_catalog;
#[cfg(any(test, feature = "test-support"))]
use super::schema::ProfilesFile;
use super::validation::validate_runtime_tuning;
use std::sync::{Arc, OnceLock};

struct RuntimeDefinitions {
    tuning: Arc<RuntimeEconomyTuning>,
    catalog: Arc<RuntimeEconomyCatalog>,
}

static BUILTIN_RUNTIME: OnceLock<Result<RuntimeDefinitions, String>> = OnceLock::new();

// Production code under test loads the catalog itself (freight planning, a new game core), so
// a fixture's test thread stands on the fixture catalog there too. Per thread: a test runner
// gives each test its own. Its work in the extension's pools runs in pools of their own whose
// workers all stand on the fixture (`thread_pools`).
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_ECONOMY: std::cell::Cell<TestEconomy> =
        const { std::cell::Cell::new(TestEconomy::Shipped) };
}

/// The catalog `load_runtime_economy_catalog` returns on a test thread.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestEconomy {
    /// The shipped catalog.
    Shipped,
    /// `fixture_economy_catalog`.
    Fixture,
    /// The shipped catalog with personal services bought from home level 2 on.
    GatedPersonalServices,
    /// `gated_service_town_source`: `leisure`, a second visited service, from home level 2 on.
    LeisureTown,
    /// The shipped catalog with a churchyard's profile (`churchyard_town_source`).
    Churchyard,
    /// `mixed_jobs_source`: workplaces with jobs of several levels.
    MixedJobs,
    /// `goods_barber_source`: the shipped catalog with a barber that needs goods.
    GoodsBarber,
    /// `school_town_source`: the shipped catalog with a school of 30 places.
    SchoolTown,
    /// `whole_town_source`: `MixedJobs` with the profiles of `SchoolTown`.
    WholeTown,
    /// `plain_jobs_source`: the shipped catalog before its workplaces asked for schooling, for the
    /// towns whose recorded growth is their own and not the job levels'.
    PlainJobs,
}

/// The catalog the calling thread stands on.
#[cfg(any(test, feature = "test-support"))]
pub fn test_economy() -> TestEconomy {
    TEST_ECONOMY.get()
}

/// Puts the calling thread on `economy` for good.
#[cfg(any(test, feature = "test-support"))]
pub fn stand_on_test_economy(economy: TestEconomy) {
    TEST_ECONOMY.set(economy);
}

/// Compiles an isolated authored catalog for market tests without changing cached definitions.
#[cfg(any(test, feature = "test-support"))]
pub fn compile_test_catalog(source: &str) -> Result<RuntimeEconomyCatalog, String> {
    let profiles: ProfilesFile = toml::from_str(source).map_err(|error| error.to_string())?;
    validate_runtime_tuning(&profiles.runtime_tuning)?;
    compile_runtime_catalog(
        &profiles.profiles,
        &profiles.resources,
        &profiles.runtime_tuning,
    )
}

/// One profile's values as the unit fixtures stand on them: the crew, the rate, the operating
/// power and the units a day of each port that `ECON-44` changed.
#[cfg(any(test, feature = "test-support"))]
struct FixtureProfile {
    id: &'static str,
    worker_capacity: &'static str,
    base_rate: &'static str,
    operating_kwh: &'static str,
    inputs: &'static [(&'static str, &'static str)],
    outputs: &'static [(&'static str, &'static str)],
}

// The values before `ECON-44` gave five profiles crews that match their buildings.
#[cfg(any(test, feature = "test-support"))]
const FIXTURE_PROFILES: [FixtureProfile; 5] = [
    FixtureProfile {
        id: "food_processor_basic",
        worker_capacity: "10",
        base_rate: "200.0",
        operating_kwh: "28.0",
        inputs: &[("grain", "200.0"), ("machinery", "2.0")],
        outputs: &[("packaged_food", "200.0")],
    },
    FixtureProfile {
        id: "water_plant_basic",
        worker_capacity: "3",
        base_rate: "0.0",
        operating_kwh: "8.0",
        inputs: &[],
        outputs: &[],
    },
    FixtureProfile {
        id: "wastewater_treatment_basic",
        worker_capacity: "3",
        base_rate: "0.0",
        operating_kwh: "10.0",
        inputs: &[],
        outputs: &[],
    },
    FixtureProfile {
        id: "machinery_factory_basic",
        worker_capacity: "4",
        base_rate: "42.0",
        operating_kwh: "26.0",
        inputs: &[("steel", "30.0"), ("metals", "10.0"), ("machinery", "2.0")],
        outputs: &[("machinery", "42.0")],
    },
    FixtureProfile {
        id: "steel_mill_basic",
        worker_capacity: "12",
        base_rate: "1000.0",
        operating_kwh: "160.0",
        inputs: &[
            ("iron_ore", "1600.0"),
            ("coal", "800.0"),
            ("machinery", "4.0"),
        ],
        outputs: &[("steel", "1000.0")],
    },
];

/// The wage bands before the shipped workplaces stated their job shares (`ECON-35`, round AE-M1).
#[cfg(any(test, feature = "test-support"))]
const FIXTURE_WAGES: [(&str, &str, &str); 11] = [
    ("power_plant_basic", "100.0", "130.0"),
    ("peat_power_plant_basic", "100.0", "130.0"),
    ("water_plant_basic", "90.0", "110.0"),
    ("wastewater_treatment_basic", "90.0", "110.0"),
    ("steel_mill_basic", "110.0", "140.0"),
    ("components_factory_basic", "110.0", "140.0"),
    ("pulp_mill_basic", "110.0", "140.0"),
    ("electronics_plant_basic", "160.0", "200.0"),
    ("paper_mill_small", "160.0", "200.0"),
    ("office_small", "160.0", "200.0"),
    ("clinic_small", "160.0", "200.0"),
];

/// The shipped `profiles.toml` whose workplaces but the schools have jobs without schooling only,
/// on the wages of `FIXTURE_WAGES`: `mixed_jobs_source` has the others.
#[cfg(any(test, feature = "test-support"))]
fn plain_jobs_source() -> String {
    let shipped = include_str!("../../../../../../economy/profiles.toml");
    let mut source = String::with_capacity(shipped.len());
    let (mut wages, mut school) = (None, false);
    let mut pinned = 0;
    for line in shipped.split_inclusive('\n') {
        let text = line.trim_end();
        if text == "[[profiles]]" || text == "[[resources]]" {
            (wages, school) = (None, false);
        } else if let Some(id) = text.strip_prefix("id = ") {
            wages = FIXTURE_WAGES.iter().find(|row| row.0 == id.trim_matches('"'));
        }
        school |= text == "kind = \"school\"";
        if text.starts_with("job_shares = ") && !school {
            continue;
        }
        if let Some((_, low, high)) = wages {
            let bound = [("wage_min", low), ("wage_max", high)]
                .into_iter()
                .find(|(key, _)| text.starts_with(key));
            if let Some((key, value)) = bound {
                pinned += 1;
                source.push_str(&format!("{key}_currency_per_day = {value}\n"));
                continue;
            }
        }
        source.push_str(line);
    }
    assert_eq!(pinned, 2 * FIXTURE_WAGES.len(), "every wage replaces a shipped line");
    source
}

/// The compiled `plain_jobs_source`.
#[cfg(any(test, feature = "test-support"))]
fn plain_jobs_catalog() -> Result<Arc<RuntimeEconomyCatalog>, String> {
    static PLAIN: OnceLock<Result<Arc<RuntimeEconomyCatalog>, String>> = OnceLock::new();
    PLAIN
        .get_or_init(|| compile_test_catalog(&plain_jobs_source()).map(Arc::new))
        .clone()
}

/// `plain_jobs_source` with the five profiles of `FIXTURE_PROFILES` at their fixture values, for
/// tests that author recipes on top of it.
#[cfg(any(test, feature = "test-support"))]
pub fn fixture_profiles_source() -> String {
    let plain = plain_jobs_source();
    let mut source = String::with_capacity(plain.len());
    let (mut fixture, mut ports, mut resource) = (None, None, "");
    let mut pinned = 0;
    for line in plain.split_inclusive('\n') {
        let text = line.trim_end();
        if text == "[[profiles]]" || text == "[[resources]]" {
            (fixture, ports) = (None, None);
        } else if let Some(id) = text.strip_prefix("id = ") {
            let id = id.trim_matches('"');
            fixture = fixture.or_else(|| FIXTURE_PROFILES.iter().find(|p| p.id == id));
        }
        let Some(profile) = fixture else {
            source.push_str(line);
            continue;
        };
        if text.starts_with("full_crew_residents = ") {
            // Before `ECON-44` every plant opened its whole crew.
            continue;
        }
        if text == "[[profiles.inputs]]" {
            ports = Some(profile.inputs);
        } else if text == "[[profiles.outputs]]" {
            ports = Some(profile.outputs);
        } else if let Some(id) = text.strip_prefix("resource = ") {
            resource = id.trim_matches('"');
        }
        let value = if text.starts_with("worker_capacity = ") {
            Some(format!("worker_capacity = {}", profile.worker_capacity))
        } else if text.starts_with("base_rate_units_per_day = ") {
            Some(format!("base_rate_units_per_day = {}", profile.base_rate))
        } else if text.starts_with("electricity = ") {
            let (head, tail) = text.split_once("operating_kwh_per_day = ").unwrap();
            let tail = &tail[tail.find(',').unwrap()..];
            Some(format!(
                "{head}operating_kwh_per_day = {}{tail}",
                profile.operating_kwh
            ))
        } else if text.starts_with("units_per_day = ") {
            // A port `ECON-44` left alone is not listed and keeps its shipped line.
            ports
                .and_then(|ports| ports.iter().find(|(id, _)| *id == resource))
                .map(|(_, units)| format!("units_per_day = {units}"))
        } else {
            None
        };
        match value {
            Some(value) => {
                pinned += 1;
                source.push_str(&value);
                source.push('\n');
            }
            None => source.push_str(line),
        }
    }
    let expected: usize = FIXTURE_PROFILES
        .iter()
        .map(|p| 3 + p.inputs.len() + p.outputs.len())
        .sum();
    assert_eq!(
        pinned, expected,
        "every fixture value replaces a shipped line"
    );
    // No fixture buys business services, and the office goes with the need (`ECON-41`): the need
    // has its own tests on `business_service_town_source` and the shipped catalog.
    source
        .split("\n\n")
        .filter(|block| {
            !block.contains("resource = \"business_services\"")
                && !block.contains("id = \"office_small\"")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The catalog the unit fixtures stand on: the shipped one with `fixture_profiles_source`'s
/// small factories, so a re-tuned shipped crew does not move a fixture. From the first call on,
/// `load_runtime_economy_catalog` returns it on the calling thread too.
#[cfg(any(test, feature = "test-support"))]
pub fn fixture_economy_catalog() -> Result<Arc<RuntimeEconomyCatalog>, String> {
    stand_on_test_economy(TestEconomy::Fixture);
    static FIXTURE: OnceLock<Result<Arc<RuntimeEconomyCatalog>, String>> = OnceLock::new();
    FIXTURE
        .get_or_init(|| compile_test_catalog(&fixture_profiles_source()).map(Arc::new))
        .clone()
}

/// The shipped catalog plus a business-service town (`ECON-41`), over
/// `fixture_profiles_source`: service `svc` (id 26), office
/// `svc_office` (service store, 20 workers, 120 a day at 40) and buyer `svc_buyer` (processor,
/// 24 workers, the steel mill's recipe plus 6 `svc` a day).
#[cfg(any(test, feature = "test-support"))]
pub fn business_service_town_source() -> String {
    let shipped = fixture_profiles_source();
    let mill = shipped
        .split("[[profiles]]\n")
        .find(|block| block.starts_with("id = \"steel_mill_basic\""))
        .expect("steel mill profile");
    let buyer = mill
        .replace("id = \"steel_mill_basic\"", "id = \"svc_buyer\"")
        .replace("worker_capacity = 12", "worker_capacity = 24");
    format!(
        "{shipped}
[[resources]]
id = \"svc\"
quantity_unit = \"service\"
shipment_batch_kg = 0.0
runtime_id = 26

[[profiles]]
id = \"svc_office\"
electricity = {{ idle_kwh_per_day = 2.0, operating_kwh_per_day = 4.0, per_resident_kwh_per_day = 0.0 }}
display_name = \"Office\"
kind = \"service_store\"
description = \"Business-service office.\"
worker_capacity = 20
base_rate_units_per_day = 120.0
wage_min_currency_per_day = 50.0
wage_max_currency_per_day = 70.0
unit_price_currency = 40.0
stock_target_days = 0.0
reorder_threshold_days = 0.0
critical_threshold_days = 0.0
consumption_rate_per_resident = 0.0
starting_inventory_days = 0.0
work_schedule_profile = \"daytime_work\"
inputs = []

[[profiles.outputs]]
resource = \"svc\"
units_per_day = 120.0

[[profiles]]
{buyer}
[[profiles.inputs]]
resource = \"svc\"
units_per_day = 6.0
"
    )
}

/// `fixture_profiles_source` plus a service only homes of level 2 or higher buy (`ECON-67`):
/// service `leisure` (id 26, visited), `leisure_shop` (service store, 10 workers, 120 a day at 12) and
/// `leisure_demand` (0.2 a resident a day = 2.4 of money). The shipped services of better homes
/// are not visited here, so `leisure` is the town's only second visited service.
#[cfg(any(test, feature = "test-support"))]
pub fn gated_service_town_source() -> String {
    let mut fixture = fixture_profiles_source().replace("visits_by_car = true\n", "");
    for id in ["dining", "health_care", "car_services", "home_goods"] {
        let service = format!("id = \"{id}\"\nquantity_unit = \"service\"\n");
        let visited = format!("{service}visits = true\n");
        assert_eq!(fixture.matches(&visited).count(), 1);
        fixture = fixture.replace(&visited, &service);
    }
    format!(
        "{fixture}
[[resources]]
id = \"leisure\"
quantity_unit = \"service\"
shipment_batch_kg = 0.0
visits = true
runtime_id = 26

[[profiles]]
id = \"leisure_shop\"
electricity = {{ idle_kwh_per_day = 2.0, operating_kwh_per_day = 4.0, per_resident_kwh_per_day = 0.0 }}
display_name = \"Leisure\"
kind = \"service_store\"
worker_capacity = 10
base_rate_units_per_day = 120.0
wage_min_currency_per_day = 50.0
wage_max_currency_per_day = 70.0
unit_price_currency = 12.0
work_schedule_profile = \"daytime_work\"

[[profiles.outputs]]
resource = \"leisure\"
units_per_day = 120.0

[[profiles]]
id = \"leisure_demand\"
display_name = \"Leisure Demand\"
kind = \"demand_sink\"
consumption_rate_per_resident = 0.2
home_level_min = 2

[[profiles.inputs]]
resource = \"leisure\"
units_per_day = 1.0
"
    )
}

/// The shipped catalog with personal services bought from home level 2 on, for city tests: the
/// frozen test pack has their stores.
#[cfg(any(test, feature = "test-support"))]
fn gated_personal_services_catalog() -> Result<Arc<RuntimeEconomyCatalog>, String> {
    static GATED: OnceLock<Result<Arc<RuntimeEconomyCatalog>, String>> = OnceLock::new();
    GATED
        .get_or_init(|| {
            let shipped = include_str!("../../../../../../economy/profiles.toml");
            let id = "id = \"personal_service_demand\"\n";
            assert_eq!(shipped.matches(id).count(), 1);
            compile_test_catalog(&shipped.replace(id, &format!("{id}home_level_min = 2\n")))
                .map(Arc::new)
        })
        .clone()
}

/// The compiled `gated_service_town_source`.
#[cfg(any(test, feature = "test-support"))]
fn leisure_town_catalog() -> Result<Arc<RuntimeEconomyCatalog>, String> {
    static LEISURE: OnceLock<Result<Arc<RuntimeEconomyCatalog>, String>> = OnceLock::new();
    LEISURE
        .get_or_init(|| compile_test_catalog(&gated_service_town_source()).map(Arc::new))
        .clone()
}

/// The shipped `profiles.toml` with a service store that needs goods (`ECON-81`): the barber
/// (80 sales a day at 20) uses 40 kg of packaged food a day at full sale, half a kilogram a sale,
/// on the kiosk's stock days: it holds at most 160 kg and orders below 80.
#[cfg(any(test, feature = "test-support"))]
pub fn goods_barber_source() -> String {
    let shipped = include_str!("../../../../../../economy/profiles.toml");
    let (before, rest) = shipped.split_once("id = \"personal_service_small\"\n").unwrap();
    let (own, after) = rest.split_once("[[profiles.outputs]]\n").unwrap();
    let days = "stock_target_days = 0.0\nreorder_threshold_days = 0.0\ncritical_threshold_days = 0.0\n";
    assert_eq!(own.matches(days).count(), 1);
    let own = own.replace(
        days,
        "stock_target_days = 4.0\nreorder_threshold_days = 2.0\ncritical_threshold_days = 0.5\n\
         freight_timing_profile = \"daytime_receive\"\n",
    );
    format!(
        "{before}id = \"personal_service_small\"\n{own}[[profiles.inputs]]\n\
         resource = \"packaged_food\"\nunits_per_day = 40.0\n\n[[profiles.outputs]]\n{after}"
    )
}

/// The compiled `goods_barber_source`.
#[cfg(any(test, feature = "test-support"))]
fn goods_barber_catalog() -> Result<Arc<RuntimeEconomyCatalog>, String> {
    static GOODS: OnceLock<Result<Arc<RuntimeEconomyCatalog>, String>> = OnceLock::new();
    GOODS
        .get_or_init(|| compile_test_catalog(&goods_barber_source()).map(Arc::new))
        .clone()
}

/// The shipped `profiles.toml` plus `churchyard_test`, a churchyard's five jobs at 80 to 100 a day
/// (`ECON-74`), for the towns whose recorded days are its own and not the shipped profiles'.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn churchyard_town_source() -> String {
    include_str!("../../../../../../economy/profiles.toml").to_owned() + CHURCHYARD_TEST_PROFILE
}

#[cfg(any(test, feature = "test-support"))]
const CHURCHYARD_TEST_PROFILE: &str = "
[[profiles]]
id = \"churchyard_test\"
electricity = { idle_kwh_per_day = 2.0, operating_kwh_per_day = 8.0, per_resident_kwh_per_day = 0.0 }
display_name = \"Churchyard\"
kind = \"cemetery\"
worker_capacity = 5
wage_min_currency_per_day = 80.0
wage_max_currency_per_day = 100.0
work_schedule_profile = \"daytime_work\"
";

/// The compiled `churchyard_town_source`.
#[cfg(any(test, feature = "test-support"))]
fn churchyard_town_catalog() -> Result<Arc<RuntimeEconomyCatalog>, String> {
    static CHURCHYARD: OnceLock<Result<Arc<RuntimeEconomyCatalog>, String>> = OnceLock::new();
    CHURCHYARD
        .get_or_init(|| compile_test_catalog(&churchyard_town_source()).map(Arc::new))
        .clone()
}

/// The shipped `profiles.toml` plus (`ECON-78`) `school_test`, a school of 30 places and three
/// workers, too small for the starter town; `school_professors`, whose every job asks for higher
/// education; and `university_test` of two places.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn school_town_source() -> String {
    include_str!("../../../../../../economy/profiles.toml").to_owned() + SCHOOL_TEST_PROFILE
}

#[cfg(any(test, feature = "test-support"))]
const SCHOOL_TEST_PROFILE: &str = "
[[profiles]]
id = \"school_test\"
electricity = { idle_kwh_per_day = 2.0, operating_kwh_per_day = 8.0, per_resident_kwh_per_day = 0.0 }
display_name = \"Small School\"
kind = \"school\"
places = 30
gives = \"secondary\"
worker_capacity = 3
job_shares = { higher = 50, secondary = 40 }
wage_min_currency_per_day = 80.0
wage_max_currency_per_day = 100.0
work_schedule_profile = \"daytime_work\"

[[profiles]]
id = \"school_professors\"
electricity = { idle_kwh_per_day = 2.0, operating_kwh_per_day = 8.0, per_resident_kwh_per_day = 0.0 }
display_name = \"School of Professors\"
kind = \"school\"
places = 150
gives = \"secondary\"
worker_capacity = 15
job_shares = { higher = 100, secondary = 0 }
wage_min_currency_per_day = 80.0
wage_max_currency_per_day = 100.0
work_schedule_profile = \"daytime_work\"

[[profiles]]
id = \"university_test\"
electricity = { idle_kwh_per_day = 2.0, operating_kwh_per_day = 8.0, per_resident_kwh_per_day = 0.0 }
display_name = \"Small University\"
kind = \"school\"
places = 2
gives = \"higher\"
worker_capacity = 1
wage_min_currency_per_day = 80.0
wage_max_currency_per_day = 100.0
work_schedule_profile = \"daytime_work\"
";

/// The compiled `school_town_source`.
#[cfg(any(test, feature = "test-support"))]
fn school_town_catalog() -> Result<Arc<RuntimeEconomyCatalog>, String> {
    static SCHOOLS: OnceLock<Result<Arc<RuntimeEconomyCatalog>, String>> = OnceLock::new();
    SCHOOLS
        .get_or_init(|| compile_test_catalog(&school_town_source()).map(Arc::new))
        .clone()
}

/// `mixed_jobs_source` plus the profiles of `school_town_source`: the one town of the
/// save-and-continue tests, with schools, a cemetery and jobs of every level together.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn whole_town_source() -> String {
    mixed_jobs_source() + SCHOOL_TEST_PROFILE
}

/// The compiled `whole_town_source`.
#[cfg(any(test, feature = "test-support"))]
fn whole_town_catalog() -> Result<Arc<RuntimeEconomyCatalog>, String> {
    static WHOLE: OnceLock<Result<Arc<RuntimeEconomyCatalog>, String>> = OnceLock::new();
    WHOLE
        .get_or_init(|| compile_test_catalog(&whole_town_source()).map(Arc::new))
        .clone()
}

/// `source` with `shares` as `profile`'s `job_shares`, instead of those it states, if any.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn with_job_shares(source: &str, profile: &str, shares: &str) -> String {
    let id = format!("id = \"{profile}\"\n");
    assert_eq!(source.matches(&id).count(), 1, "{profile}");
    let (before, rest) = source.split_once(&id).unwrap();
    let (own, after) = rest.split_at(rest.find("\n[").unwrap_or(rest.len()));
    let own: String = own
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("job_shares"))
        .collect();
    format!("{before}{id}job_shares = {shares}\n{own}{after}")
}

/// The shipped profiles, whose workplaces have jobs of several levels (`ECON-35`), with three more
/// mixes the tests stand on: three funded jobs of a restaurant are one of each level, half of a
/// barber's jobs are secondary ones, and the five jobs of `churchyard_test` (`ECON-74`) are two of
/// none, two of secondary and one of higher schooling.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn mixed_jobs_source() -> String {
    [
        ("restaurant_small", "{ higher = 34, secondary = 33 }"),
        ("personal_service_small", "{ higher = 0, secondary = 50 }"),
        ("churchyard_test", "{ higher = 20, secondary = 40 }"),
    ]
    .into_iter()
    .fold(churchyard_town_source(), |source, (profile, shares)| {
        with_job_shares(&source, profile, shares)
    })
}

/// The compiled `mixed_jobs_source`.
#[cfg(any(test, feature = "test-support"))]
fn mixed_jobs_catalog() -> Result<Arc<RuntimeEconomyCatalog>, String> {
    static MIXED: OnceLock<Result<Arc<RuntimeEconomyCatalog>, String>> = OnceLock::new();
    MIXED
        .get_or_init(|| compile_test_catalog(&mixed_jobs_source()).map(Arc::new))
        .clone()
}

/// Loads the shipped economy-side runtime tuning from `economy/profiles.toml`.
pub fn load_runtime_economy_tuning() -> Result<Arc<RuntimeEconomyTuning>, String> {
    Ok(Arc::clone(&runtime_definitions()?.tuning))
}

/// Loads the shipped compiled runtime economy catalog from `economy/profiles.toml`.
pub fn load_runtime_economy_catalog() -> Result<Arc<RuntimeEconomyCatalog>, String> {
    #[cfg(any(test, feature = "test-support"))]
    match test_economy() {
        TestEconomy::Shipped => {}
        TestEconomy::Fixture => return fixture_economy_catalog(),
        TestEconomy::GatedPersonalServices => return gated_personal_services_catalog(),
        TestEconomy::LeisureTown => return leisure_town_catalog(),
        TestEconomy::Churchyard => return churchyard_town_catalog(),
        TestEconomy::MixedJobs => return mixed_jobs_catalog(),
        TestEconomy::GoodsBarber => return goods_barber_catalog(),
        TestEconomy::SchoolTown => return school_town_catalog(),
        TestEconomy::WholeTown => return whole_town_catalog(),
        TestEconomy::PlainJobs => return plain_jobs_catalog(),
    }
    Ok(Arc::clone(&runtime_definitions()?.catalog))
}

fn runtime_definitions() -> Result<&'static RuntimeDefinitions, String> {
    match BUILTIN_RUNTIME.get_or_init(load_runtime_definitions) {
        Ok(definitions) => Ok(definitions),
        Err(err) => Err(err.clone()),
    }
}

fn load_runtime_definitions() -> Result<RuntimeDefinitions, String> {
    let profiles = parse_shipped_profiles()?;
    validate_runtime_tuning(&profiles.runtime_tuning)?;
    let catalog = compile_runtime_catalog(
        &profiles.profiles,
        &profiles.resources,
        &profiles.runtime_tuning,
    )?;
    Ok(RuntimeDefinitions {
        tuning: Arc::new(profiles.runtime_tuning),
        catalog: Arc::new(catalog),
    })
}

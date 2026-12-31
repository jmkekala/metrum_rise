// SPDX-License-Identifier: GPL-3.0-or-later

//! Compilation from authored economy profiles into compact runtime catalog data.

use super::runtime::{
    EDUCATION_TIERS, EconomyProfileRuntime, EconomyProfileRuntimeKind, EducationTier, EmissionSource,
    FoodAidProfile, HOME_LEVELS, HospitalProfile, QuantityUnit, ResourceMeasure,
    ResourceRuntimeId, RuntimeEconomyCatalog, RuntimeEconomyTuning, RuntimeResourcePort,
    RuntimeServiceNeed, SchoolProfile, VisitedService, WorkTimingProfile,
};
use super::schema::{
    AuthoredProfileKind, EconomyProfile, EconomyResource, FieldStand, PROFILE_KIND_DEMAND_SINK,
    ResourceCarrier, ResourcePort, SchoolGives,
};
use super::validation::validate_range;
use std::collections::{BTreeMap, BTreeSet};

use super::{HOUSEHOLD_DEMAND_PROFILE_ID, HOUSEHOLD_SUPPLY_RESOURCE_ID, SCHOOL_DAY_WORK_PROFILE};

pub(super) fn compile_runtime_catalog(
    authored_profiles: &[EconomyProfile],
    authored_resources: &[EconomyResource],
    runtime_tuning: &RuntimeEconomyTuning,
) -> Result<RuntimeEconomyCatalog, String> {
    let work_profiles: BTreeMap<&str, &WorkTimingProfile> = runtime_tuning
        .operational_clock
        .work_profiles
        .iter()
        .map(|profile| (profile.id.as_str(), profile))
        .collect();
    let freight_profile_ids: BTreeSet<&str> = runtime_tuning
        .operational_clock
        .freight_profiles
        .iter()
        .map(|profile| profile.id.as_str())
        .collect();

    let mut catalog = RuntimeEconomyCatalog::default();
    let power_fuels: BTreeSet<ResourceRuntimeId> = authored_resources
        .iter()
        .filter(|resource| resource.power_fuel)
        .map(|resource| resource.runtime_id)
        .collect();
    let mut resources: Vec<_> = authored_resources.iter().collect();
    resources.sort_unstable_by_key(|resource| resource.runtime_id);
    for (idx, resource) in resources.into_iter().enumerate() {
        if usize::from(resource.runtime_id) != idx + 1 {
            return Err(
                "resource runtime IDs must be unique and contiguous starting at 1".to_owned(),
            );
        }
        if resource.id.trim().is_empty()
            || catalog
                .resource_by_id
                .insert(resource.id.clone(), resource.runtime_id)
                .is_some()
        {
            return Err(format!(
                "resource name '{}' must be nonempty and unique",
                resource.id
            ));
        }
        catalog.resource_id_by_runtime_id.push(resource.id.clone());
        let batch = resource.shipment_batch_kg;
        let by_combination = resource.carrier.is_some();
        let payload_kg = if by_combination {
            runtime_tuning.logistics.combination_payload_kg
        } else {
            runtime_tuning.logistics.truck_payload_kg
        };
        let valid_batch = match resource.quantity_unit {
            QuantityUnit::Kilogram => batch > 0.0 && batch <= payload_kg,
            QuantityUnit::Service => batch == 0.0,
            QuantityUnit::KilowattHour | QuantityUnit::CubicMetre => false,
        };
        if !batch.is_finite() || !valid_batch {
            return Err(format!(
                "resource '{}' needs a positive kg batch within its carrier's {payload_kg} kg, or a non-freight service measure",
                resource.id
            ));
        }
        if resource.visits && resource.quantity_unit != QuantityUnit::Service {
            return Err(format!(
                "resource '{}'.visits requires a service",
                resource.id
            ));
        }
        if resource.visits_by_car && !resource.visits {
            return Err(format!(
                "resource '{}'.visits_by_car requires visits = true",
                resource.id
            ));
        }
        catalog.resource_measures.push(ResourceMeasure {
            unit: resource.quantity_unit,
            shipment_batch_kg: batch,
            by_combination,
            drawn_as_bulk: resource.carrier == Some(ResourceCarrier::BulkCombination),
            payload_kg,
        });
        if let Some(price) = resource.import_unit_price_currency {
            if !price.is_finite() || price <= 0.0 {
                return Err(format!(
                    "resource '{}' import price must be finite and positive",
                    resource.id
                ));
            }
            catalog.price_by_resource.insert(resource.runtime_id, price);
        }
    }

    for (idx, profile) in authored_profiles.iter().enumerate() {
        if catalog.by_id.contains_key(&profile.id) {
            return Err(format!(
                "runtime economy catalog contains duplicate profile id '{}'",
                profile.id
            ));
        }
        if let Some(work_profile) = profile.work_schedule_profile.as_deref()
            && !work_profiles.contains_key(work_profile)
        {
            return Err(format!(
                "profile '{}' references missing work_schedule_profile '{}'",
                profile.id, work_profile
            ));
        }
        if profile.authored_kind() == AuthoredProfileKind::School
            && !work_profiles.contains_key(SCHOOL_DAY_WORK_PROFILE)
        {
            return Err(format!(
                "profile '{}' is a school and there is no work profile '{SCHOOL_DAY_WORK_PROFILE}'",
                profile.id
            ));
        }
        if let Some(freight_profile) = profile.freight_timing_profile.as_deref()
            && !freight_profile_ids.contains(freight_profile)
        {
            return Err(format!(
                "profile '{}' references missing freight_timing_profile '{}'",
                profile.id, freight_profile
            ));
        }

        let runtime_id = u16::try_from(idx + 1)
            .map_err(|_| "runtime economy catalog exceeds u16 profile id range".to_owned())?;
        let mut compiled = compile_runtime_profile(runtime_id, profile, &catalog.resource_by_id)?;
        compiled.level_wage_factors = [
            1.0,
            runtime_tuning.education.secondary_wage_factor,
            runtime_tuning.education.higher_wage_factor,
        ];
        if let Some(work_profile) = profile.work_schedule_profile.as_deref() {
            let work_profile = work_profiles[work_profile];
            compiled.shifts = (work_profile.arrival_windows.len() as u32).max(1);
            compiled.closing_minute = work_profile.closing_minute();
        }
        compiled.food_aid = compile_food_aid(profile, compiled.kind)?;
        for port in compiled.inputs.iter_mut().chain(&mut compiled.outputs) {
            let measure = &catalog.resource_measures[port.resource_runtime_id as usize - 1];
            port.shipment_batch_kg = measure.shipment_batch_kg;
            port.payload_kg = measure.payload_kg;
        }
        if compiled.utility_service.as_deref() == Some("power") {
            compiled.power_fuel = Some(power_fuel_input(&compiled, &power_fuels)?);
        }
        split_service_inputs(&mut compiled, &catalog);
        validate_profile_units(&compiled, &catalog)?;
        if compiled.unit_price_currency > 0.0 {
            for output in &compiled.outputs {
                catalog
                    .price_by_resource
                    .entry(output.resource_runtime_id)
                    .or_insert(compiled.unit_price_currency);
            }
        }
        catalog.by_id.insert(compiled.id.clone(), runtime_id);
        catalog.profiles.push(compiled);
    }

    validate_required_runtime_catalog(&catalog)?;
    for (idx, field) in catalog.profiles.iter().enumerate() {
        // An area's resource tells whether it is forest (`harvested_from_forest`).
        if field.kind == EconomyProfileRuntimeKind::FieldProducer
            && !field.harvests_forest
            && let Some(resource) = authored_profiles[idx]
                .outputs
                .iter()
                .find(|port| catalog.harvested_from_forest(&port.resource))
        {
            return Err(format!(
                "profile '{}' grows '{}', which another profile harvests from standing forest",
                field.id, resource.resource
            ));
        }
    }
    (catalog.funding_phases, catalog.funding_phase_count) =
        super::supply_order::compile_phases(&catalog);
    for profile in &catalog.profiles {
        for output in &profile.outputs {
            let slot = usize::from(output.resource_runtime_id);
            if catalog.cheapest_seller_prices.len() <= slot {
                catalog
                    .cheapest_seller_prices
                    .resize(slot + 1, f32::INFINITY);
            }
            let price = &mut catalog.cheapest_seller_prices[slot];
            *price = price.min(profile.unit_price_currency);
        }
    }
    bind_service_needs(&mut catalog, runtime_tuning.owa_import_price_multiplier)?;
    bind_home_levels(&mut catalog)?;
    bind_visited_services(&mut catalog, authored_resources)?;
    bind_home_services(&mut catalog)?;
    Ok(catalog)
}

// Gives each service a demand sink consumes its bit, in runtime id order, and every home class
// the bits of those it buys (`CIV-03`), after their home levels.
fn bind_home_services(catalog: &mut RuntimeEconomyCatalog) -> Result<(), String> {
    let mut bits = vec![0; catalog.resource_count()];
    for profile in &catalog.profiles {
        if profile.kind == EconomyProfileRuntimeKind::DemandSink {
            for input in &profile.inputs {
                let slot = usize::from(input.resource_runtime_id) - 1;
                if catalog.resource_measures[slot].unit == QuantityUnit::Service {
                    bits[slot] = 1;
                }
            }
        }
    }
    let services = bits.iter().filter(|&&bit| bit != 0).count();
    if services > u16::BITS as usize {
        return Err(format!("homes buy {services} services, at most {} can be told apart", u16::BITS));
    }
    let bought = bits.iter_mut().enumerate().filter(|(_, bit)| **bit != 0);
    for (next, (slot, bit)) in bought.enumerate() {
        *bit = 1 << next;
        let least = usize::from(catalog.home_level_min_by_resource[slot]) - 1;
        for services in &mut catalog.home_services_by_class[least..] {
            *services |= *bit;
        }
    }
    catalog.home_service_bits = bits;
    Ok(())
}

// Records the lowest home level that buys each resource. Only a service may ask for a level
// above 1, and the sinks of one resource agree, so a resource has one class of buyers.
fn bind_home_levels(catalog: &mut RuntimeEconomyCatalog) -> Result<(), String> {
    let mut sink_by_resource: Vec<Option<&EconomyProfileRuntime>> =
        vec![None; catalog.resource_count()];
    let mut levels = vec![1; catalog.resource_count()];
    for profile in &catalog.profiles {
        if profile.kind != EconomyProfileRuntimeKind::DemandSink {
            continue;
        }
        for port in &profile.inputs {
            let slot = port.resource_runtime_id as usize - 1;
            let resource = &catalog.resource_id_by_runtime_id[slot];
            if profile.home_level_min > 1
                && catalog.resource_measures[slot].unit != QuantityUnit::Service
            {
                return Err(format!(
                    "profile '{}'.home_level_min above 1 requires a service, and '{resource}' is not one",
                    profile.id
                ));
            }
            if let Some(other) = sink_by_resource[slot]
                && other.home_level_min != profile.home_level_min
            {
                return Err(format!(
                    "profiles '{}' and '{}' consume '{resource}' with different home_level_min",
                    other.id, profile.id
                ));
            }
            sink_by_resource[slot] = Some(profile);
            levels[slot] = profile.home_level_min;
        }
    }
    catalog.home_level_min_by_resource = levels;
    Ok(())
}

// Records the services residents are seen visiting (`ECON-67`), after their home levels, with
// the rate its demand sinks consume each at and the summed rate of every home class.
fn bind_visited_services(
    catalog: &mut RuntimeEconomyCatalog,
    authored_resources: &[EconomyResource],
) -> Result<(), String> {
    let mut resources: Vec<_> = authored_resources
        .iter()
        .filter(|resource| resource.visits)
        .map(|resource| (resource.runtime_id, resource.visits_by_car))
        .collect();
    resources.sort_unstable();
    for (resource, by_car) in resources {
        let rate_per_resident: f32 = catalog
            .profiles
            .iter()
            .filter(|profile| profile.kind == EconomyProfileRuntimeKind::DemandSink)
            .flat_map(|profile| {
                profile
                    .inputs
                    .iter()
                    .filter(move |input| input.resource_runtime_id == resource)
                    .map(move |_| profile.consumption_rate_per_resident.max(0.0))
            })
            .sum();
        let home_class_min = catalog.home_class_min(resource);
        for rate in &mut catalog.visit_rate_by_class[home_class_min..] {
            *rate += rate_per_resident;
        }
        catalog.visited_services.push(VisitedService {
            resource,
            by_car,
            home_class_min,
            rate_per_resident,
        });
    }
    // At departure the plan names the store, not the drawn service.
    for profile in &mut catalog.profiles {
        if profile.kind != EconomyProfileRuntimeKind::ServiceStore {
            continue;
        }
        let mut modes = catalog.visited_services.iter()
            .filter(|service| profile.output_port(service.resource).is_some())
            .map(|service| service.by_car);
        let Some(by_car) = modes.next() else { continue };
        if modes.any(|other| other != by_car) {
            return Err(format!(
                "profile '{}' mixes visited services with different visits_by_car rules",
                profile.id
            ));
        }
        profile.visits_by_car = by_car;
    }
    Ok(())
}

// The one fuel among a power profile's inputs (`ECON-51`).
fn power_fuel_input(
    profile: &EconomyProfileRuntime,
    power_fuels: &BTreeSet<ResourceRuntimeId>,
) -> Result<ResourceRuntimeId, String> {
    let mut fuels = profile
        .inputs
        .iter()
        .filter(|port| power_fuels.contains(&port.resource_runtime_id));
    match (fuels.next(), fuels.next()) {
        (Some(port), None) if port.units_per_day > 0.0 => Ok(port.resource_runtime_id),
        _ => Err(format!(
            "profile '{}' power requires exactly one input of a power_fuel resource, with a positive amount",
            profile.id
        )),
    }
}

// Moves a business's service-unit inputs out of `inputs` (`ECON-41`), so that every physical
// reader of `inputs` (inventory slots, freight, suppliers, the business book) never sees one.
// A demand sink keeps its ports: they are the households' demand.
fn split_service_inputs(profile: &mut EconomyProfileRuntime, catalog: &RuntimeEconomyCatalog) {
    if profile.kind == EconomyProfileRuntimeKind::DemandSink {
        return;
    }
    let is_service = |port: &RuntimeResourcePort| {
        catalog.resource_measures[port.resource_runtime_id as usize - 1].unit
            == QuantityUnit::Service
    };
    profile.service_inputs = profile
        .inputs
        .iter()
        .filter(|port| is_service(port))
        .map(|port| RuntimeServiceNeed {
            resource_runtime_id: port.resource_runtime_id,
            units_per_day: port.units_per_day,
            unit_price_currency: 0.0,
            outside_unit_price_currency: 0.0,
        })
        .collect();
    profile.inputs.retain(|port| !is_service(port));
}

// Prices every service need once all sellers are compiled (`price_by_resource` keeps the first
// seller's price in file order), marks the business services, and refuses a service that
// households also buy: the pool's capacity and the planner's unmet need would count it twice.
fn bind_service_needs(
    catalog: &mut RuntimeEconomyCatalog,
    import_multiplier: f32,
) -> Result<(), String> {
    catalog.business_services = vec![false; catalog.resource_count()];
    for profile in &mut catalog.profiles {
        for need in &mut profile.service_inputs {
            let slot = need.resource_runtime_id as usize - 1;
            let Some(&price) = catalog.price_by_resource.get(&need.resource_runtime_id) else {
                return Err(format!(
                    "profile '{}' needs service '{}', which has no price",
                    profile.id, catalog.resource_id_by_runtime_id[slot]
                ));
            };
            need.unit_price_currency = price;
            need.outside_unit_price_currency = price * import_multiplier;
            catalog.business_services[slot] = true;
        }
    }
    for profile in &catalog.profiles {
        if profile.kind != EconomyProfileRuntimeKind::DemandSink {
            continue;
        }
        if let Some(port) = profile
            .inputs
            .iter()
            .find(|port| catalog.business_services[port.resource_runtime_id as usize - 1])
        {
            return Err(format!(
                "demand sink '{}' consumes '{}', a service businesses buy: a service is bought by households or by businesses, never both",
                profile.id,
                catalog.resource_id_by_runtime_id[port.resource_runtime_id as usize - 1]
            ));
        }
    }
    Ok(())
}

fn validate_required_runtime_catalog(catalog: &RuntimeEconomyCatalog) -> Result<(), String> {
    for profile in catalog.all_profiles() {
        for port in profile.inputs.iter().chain(profile.outputs.iter()) {
            if !catalog
                .unit_price_for_resource(port.resource_runtime_id)
                .is_some_and(|price| price.is_finite() && price > 0.0)
            {
                let resource_id = catalog
                    .resource_id_for_runtime_id(port.resource_runtime_id)
                    .unwrap_or("<unknown>");
                return Err(format!(
                    "resource '{resource_id}' used by profile '{}' must have a finite positive unit price",
                    profile.id
                ));
            }
        }
    }

    if catalog
        .profile_for_id("building_electricity_default")
        .is_none()
    {
        return Err(
            "runtime economy catalog requires profile 'building_electricity_default'".to_owned(),
        );
    }
    let household_profile = catalog
        .profile_for_id(HOUSEHOLD_DEMAND_PROFILE_ID)
        .ok_or_else(|| {
            format!("runtime economy catalog requires profile '{HOUSEHOLD_DEMAND_PROFILE_ID}'")
        })?;
    if household_profile.kind != EconomyProfileRuntimeKind::DemandSink {
        return Err(format!(
            "profile '{HOUSEHOLD_DEMAND_PROFILE_ID}' must have kind = \"{PROFILE_KIND_DEMAND_SINK}\""
        ));
    }
    if household_profile.consumption_rate_per_resident <= 0.0 {
        return Err(format!(
            "profile '{HOUSEHOLD_DEMAND_PROFILE_ID}'.consumption_rate_per_resident must be > 0"
        ));
    }
    if household_profile.stock_target_days <= 0.0 {
        return Err(format!(
            "profile '{HOUSEHOLD_DEMAND_PROFILE_ID}'.stock_target_days must be > 0"
        ));
    }
    if household_profile.reorder_threshold_days <= 0.0 {
        return Err(format!(
            "profile '{HOUSEHOLD_DEMAND_PROFILE_ID}'.reorder_threshold_days must be > 0"
        ));
    }
    let household_supplies = catalog
        .resource_runtime_id_for_id(HOUSEHOLD_SUPPLY_RESOURCE_ID)
        .ok_or_else(|| {
            format!("runtime economy catalog requires resource '{HOUSEHOLD_SUPPLY_RESOURCE_ID}'")
        })?;
    if !household_profile
        .inputs
        .iter()
        .any(|port| port.resource_runtime_id == household_supplies)
    {
        return Err(format!(
            "profile '{HOUSEHOLD_DEMAND_PROFILE_ID}' must consume resource '{HOUSEHOLD_SUPPLY_RESOURCE_ID}'"
        ));
    }
    Ok(())
}

fn compile_runtime_profile(
    runtime_id: u16,
    profile: &EconomyProfile,
    resource_by_id: &BTreeMap<String, ResourceRuntimeId>,
) -> Result<EconomyProfileRuntime, String> {
    for (field, value) in [
        ("base_rate_units_per_day", profile.base_rate_units_per_day),
        (
            "wage_min_currency_per_day",
            profile.wage_min_currency_per_day,
        ),
        (
            "wage_max_currency_per_day",
            profile.wage_max_currency_per_day,
        ),
        ("unit_price_currency", profile.unit_price_currency),
        (
            "electricity.idle_kwh_per_day",
            profile.electricity.idle_kwh_per_day,
        ),
        (
            "electricity.operating_kwh_per_day",
            profile.electricity.operating_kwh_per_day,
        ),
        (
            "electricity.per_resident_kwh_per_day",
            profile.electricity.per_resident_kwh_per_day,
        ),
        ("power_capacity_kw", profile.power_capacity_kw),
        ("minimum_field_area_m2", profile.minimum_field_area_m2),
        (
            "area_build_cost_per_hectare",
            profile.area_build_cost_per_hectare,
        ),
        ("stock_target_days", profile.stock_target_days),
        ("starting_inventory_days", profile.starting_inventory_days),
        ("reorder_threshold_days", profile.reorder_threshold_days),
        ("critical_threshold_days", profile.critical_threshold_days),
        (
            "consumption_rate_per_resident",
            profile.consumption_rate_per_resident,
        ),
    ] {
        validate_range(
            value,
            0.0,
            f32::MAX,
            &format!("profile '{}'.{field}", profile.id),
        )?;
    }
    for value in profile.area_utility_units_per_hectare {
        validate_range(
            value,
            0.0,
            f32::MAX,
            &format!("profile '{}'.area_utility_units_per_hectare", profile.id),
        )?;
    }
    if !profile.job_shares.is_valid() {
        return Err(format!(
            "profile '{}'.job_shares must sum to at most 100",
            profile.id
        ));
    }
    if !profile.worker_capacity_area_m2.is_finite() || profile.worker_capacity_area_m2 <= 0.0 {
        return Err(format!(
            "profile '{}'.worker_capacity_area_m2 must be finite and > 0",
            profile.id
        ));
    }
    let workers_per_hectare = profile.workers_per_hectare();
    if !workers_per_hectare.is_finite() {
        return Err(format!(
            "profile '{}'.worker_capacity_area_m2 produces a non-finite worker density",
            profile.id
        ));
    }
    let kind = match profile.authored_kind() {
        AuthoredProfileKind::Producer => EconomyProfileRuntimeKind::Producer,
        AuthoredProfileKind::FieldProducer => EconomyProfileRuntimeKind::FieldProducer,
        AuthoredProfileKind::Processor => EconomyProfileRuntimeKind::Processor,
        AuthoredProfileKind::Store => EconomyProfileRuntimeKind::Store,
        AuthoredProfileKind::ServiceStore => EconomyProfileRuntimeKind::ServiceStore,
        AuthoredProfileKind::DemandSink => EconomyProfileRuntimeKind::DemandSink,
        AuthoredProfileKind::Extractor => EconomyProfileRuntimeKind::Extractor,
        AuthoredProfileKind::UtilityProducer => EconomyProfileRuntimeKind::UtilityProducer,
        AuthoredProfileKind::UtilityProcessor => EconomyProfileRuntimeKind::UtilityProcessor,
        AuthoredProfileKind::Cemetery => EconomyProfileRuntimeKind::Cemetery,
        AuthoredProfileKind::School => EconomyProfileRuntimeKind::School,
        AuthoredProfileKind::Hospital => EconomyProfileRuntimeKind::Hospital,
        AuthoredProfileKind::Unsupported => EconomyProfileRuntimeKind::Unsupported,
    };

    if profile.minimum_field_area_m2 > 0.0 && kind != EconomyProfileRuntimeKind::FieldProducer {
        return Err(format!(
            "profile '{}'.minimum_field_area_m2 requires a field producer",
            profile.id
        ));
    }
    if profile.stand.is_some() && kind != EconomyProfileRuntimeKind::FieldProducer {
        return Err(format!(
            "profile '{}'.stand requires a field producer",
            profile.id
        ));
    }
    let home_level_min = u8::try_from(profile.home_level_min)
        .ok()
        .filter(|level| (1..=HOME_LEVELS).contains(&usize::from(*level)))
        .ok_or_else(|| {
            format!(
                "profile '{}'.home_level_min must be 1 to {HOME_LEVELS}",
                profile.id
            )
        })?;
    if home_level_min > 1
        && (kind != EconomyProfileRuntimeKind::DemandSink
            || profile.id == HOUSEHOLD_DEMAND_PROFILE_ID)
    {
        return Err(format!(
            "profile '{}'.home_level_min above 1 requires a demand sink other than '{HOUSEHOLD_DEMAND_PROFILE_ID}'",
            profile.id
        ));
    }
    if let Some(maximum) = profile.area_worker_capacity_max
        && (!crate::simulation::work_area::profile_kind_uses_explicit_work_area(kind)
            || maximum < crate::simulation::work_area::minimum_work_area_workers(kind).max(1))
    {
        return Err(format!(
            "profile '{}'.area_worker_capacity_max requires an area-backed profile and must meet its staffing minimum",
            profile.id
        ));
    }

    let base_rate_units_per_day = if profile.utility_service.as_deref() == Some("power") {
        if profile.power_capacity_kw <= 0.0
            || profile.base_rate_units_per_day != 0.0
            || !(profile.power_capacity_kw * 24.0).is_finite()
        {
            return Err(format!(
                "profile '{}' power needs positive finite power_capacity_kw and no duplicate base_rate_units_per_day",
                profile.id
            ));
        }
        profile.power_capacity_kw * 24.0
    } else {
        if profile.power_capacity_kw != 0.0 {
            return Err(format!(
                "profile '{}' power_capacity_kw requires a power utility",
                profile.id
            ));
        }
        profile.base_rate_units_per_day
    };
    let compiled_inputs =
        compile_resource_ports(profile, &profile.inputs, "input", resource_by_id)?;
    let compiled_outputs =
        compile_resource_ports(profile, &profile.outputs, "output", resource_by_id)?;
    if profile.utility_service.as_deref() == Some("power")
        && (profile.worker_capacity == 0 || kind != EconomyProfileRuntimeKind::UtilityProducer)
    {
        return Err(format!(
            "profile '{}' power requires worker capacity and a utility producer",
            profile.id
        ));
    }

    // A cemetery, a school and a hospital give jobs and use electricity, no more.
    let gives_jobs_only = profile.worker_capacity > 0
        && compiled_inputs.is_empty()
        && compiled_outputs.is_empty()
        && profile.utility_service.is_none();
    if kind == EconomyProfileRuntimeKind::Cemetery && !gives_jobs_only {
        return Err(format!(
            "profile '{}' cemetery requires worker capacity and has no inputs, outputs or utility",
            profile.id
        ));
    }

    let school = match (kind == EconomyProfileRuntimeKind::School, profile.places, profile.gives) {
        (true, Some(places @ 1..), Some(gives)) if gives_jobs_only => Some(SchoolProfile {
            places,
            gives: match gives {
                SchoolGives::Secondary => EducationTier::Secondary,
                SchoolGives::Higher => EducationTier::Higher,
            },
        }),
        (true, ..) => {
            return Err(format!(
                "profile '{}' school requires worker capacity, places and what it gives, and has \
                 no inputs, outputs or utility",
                profile.id
            ));
        }
        (false, None, None) => None,
        (false, ..) => {
            return Err(format!(
                "profile '{}' places and gives require the kind 'school'",
                profile.id
            ));
        }
    };
    let hospital = match (kind == EconomyProfileRuntimeKind::Hospital, profile.beds) {
        (true, Some(beds @ 1..)) if gives_jobs_only => Some(HospitalProfile { beds }),
        (true, _) => {
            return Err(format!(
                "profile '{}' hospital requires worker capacity and beds, and has no inputs, \
                 outputs or utility",
                profile.id
            ));
        }
        (false, None) => None,
        (false, Some(_)) => {
            return Err(format!("profile '{}' beds require the kind 'hospital'", profile.id));
        }
    };

    if kind == EconomyProfileRuntimeKind::ServiceStore && profile.starting_inventory_days > 0.0 {
        return Err(format!(
            "profile '{}' is a service store and opens without stock (a service cannot be stored, \
             its goods are bought): starting_inventory_days must be 0",
            profile.id
        ));
    }

    let runtime_supported = match kind {
        EconomyProfileRuntimeKind::Producer
        | EconomyProfileRuntimeKind::FieldProducer
        | EconomyProfileRuntimeKind::Extractor => !compiled_outputs.is_empty(),
        EconomyProfileRuntimeKind::Processor | EconomyProfileRuntimeKind::Store => {
            !compiled_inputs.is_empty() && !compiled_outputs.is_empty()
        }
        EconomyProfileRuntimeKind::ServiceStore => !compiled_outputs.is_empty(),
        EconomyProfileRuntimeKind::UtilityProducer
        | EconomyProfileRuntimeKind::UtilityProcessor
        | EconomyProfileRuntimeKind::Cemetery
        | EconomyProfileRuntimeKind::School
        | EconomyProfileRuntimeKind::Hospital => true,
        EconomyProfileRuntimeKind::DemandSink | EconomyProfileRuntimeKind::Unsupported => false,
    };

    Ok(EconomyProfileRuntime {
        runtime_id,
        id: profile.id.clone(),
        kind,
        visits_by_car: false,
        work_schedule_profile: profile.work_schedule_profile.clone(),
        // Both the work schedule's, set by catalog compilation.
        shifts: 1,
        closing_minute: None,
        freight_timing_profile: profile.freight_timing_profile.clone(),
        unit_price_currency: profile.unit_price_currency,
        base_rate_units_per_day,
        wage_min_currency_per_day: profile.wage_min_currency_per_day,
        wage_max_currency_per_day: profile.wage_max_currency_per_day,
        job_shares: profile.job_shares,
        // The tuning's, set by catalog compilation.
        level_wage_factors: [1.0; EDUCATION_TIERS],
        worker_capacity: profile.worker_capacity,
        workers_per_hectare,
        area_worker_capacity_max: profile.area_worker_capacity_max,
        minimum_field_area_m2: profile.minimum_field_area_m2,
        harvests_forest: profile.stand == Some(FieldStand::Forest),
        area_build_cost_per_hectare: profile.area_build_cost_per_hectare,
        area_utility_units_per_hectare: profile.area_utility_units_per_hectare,
        electricity: profile.electricity,
        power_capacity_kw: profile.power_capacity_kw,
        stock_target_days: profile.stock_target_days,
        starting_inventory_days: profile.starting_inventory_days,
        reorder_threshold_days: profile.reorder_threshold_days,
        critical_threshold_days: profile.critical_threshold_days,
        consumption_rate_per_resident: profile.consumption_rate_per_resident,
        home_level_min,
        utility_service: profile.utility_service.clone(),
        utility_quantity_unit: profile.utility_quantity_unit,
        // Bound to the marked resources by catalog compilation.
        power_fuel: None,
        full_crew_residents: profile.full_crew_residents,
        school,
        hospital,
        // Needs the work schedules: set by catalog compilation.
        food_aid: None,
        smoke: compile_emission(profile, kind, "smoke", (profile.smoke, profile.smoke_reach_m))?,
        smoke_tone: compile_smoke_tone(profile)?,
        noise: compile_emission(profile, kind, "noise", (profile.noise, profile.noise_reach_m))?,
        inputs: compiled_inputs,
        outputs: compiled_outputs,
        service_inputs: Vec::new(),
        runtime_supported,
    })
}

// The smoke or noise (`what`) `profile` states (`CIV-02`): a workplace's, never a shop's or a
// household demand's. The shortest reach is one environment cell, so that a source always finds
// one; the longest keeps one source's circle at some 2,800 cells.
fn compile_emission(
    profile: &EconomyProfile,
    kind: EconomyProfileRuntimeKind,
    what: &str,
    stated: (Option<f32>, Option<f32>),
) -> Result<Option<EmissionSource>, String> {
    let (strength, reach_m) = match stated {
        (None, None) => return Ok(None),
        (Some(strength), Some(reach_m)) => (strength, reach_m),
        _ => {
            return Err(format!(
                "profile '{}' {what} and {what}_reach_m must be stated together",
                profile.id
            ));
        }
    };
    if matches!(
        kind,
        EconomyProfileRuntimeKind::Store
            | EconomyProfileRuntimeKind::ServiceStore
            | EconomyProfileRuntimeKind::DemandSink
    ) {
        return Err(format!(
            "profile '{}' states {what}, and a shop or a demand sink gives off none",
            profile.id
        ));
    }
    validate_range(strength, 0.0, 100.0, &format!("profile '{}'.{what}", profile.id))?;
    validate_range(
        reach_m,
        40.0,
        1_200.0,
        &format!("profile '{}'.{what}_reach_m", profile.id),
    )?;
    Ok(Some(EmissionSource { strength, reach_m }))
}

// The colour of the smoke `profile` states, a works' pale grey unless it names one (`CIV-07`).
fn compile_smoke_tone(profile: &EconomyProfile) -> Result<f32, String> {
    let Some(tone) = profile.smoke_tone else {
        return Ok(0.12);
    };
    if profile.smoke.is_none() {
        return Err(format!("profile '{}' states smoke_tone without smoke", profile.id));
    }
    validate_range(tone, 0.0, 1.0, &format!("profile '{}'.smoke_tone", profile.id))?;
    Ok(tone)
}

// The food aid `profile` hands out (`ECON-62`) in the hours it states. Only a cemetery's building
// may state it, as the city finds the service among those.
fn compile_food_aid(
    profile: &EconomyProfile,
    kind: EconomyProfileRuntimeKind,
) -> Result<Option<FoodAidProfile>, String> {
    match (profile.food_aid_serves_per_worker_hour, profile.food_aid_hours) {
        (None, None) => Ok(None),
        (Some(serves_per_worker_hour), Some(hours))
            if serves_per_worker_hour > 0
                && kind == EconomyProfileRuntimeKind::Cemetery
                && hours.start_minute < hours.end_minute
                && hours.end_minute <= crate::simulation::core::time::MINUTES_PER_DAY =>
        {
            Ok(Some(FoodAidProfile {
                serves_per_worker_hour,
                open_minute: hours.start_minute,
                close_minute: hours.end_minute,
            }))
        }
        _ => Err(format!(
            "profile '{}' food_aid_serves_per_worker_hour must be positive and needs the kind \
             'cemetery' and food_aid_hours that end within the day after they start",
            profile.id
        )),
    }
}

// A business service (`ECON-41`) is bought by a staffed zoned private business (processor, store
// or service store), never from itself.
fn validate_service_inputs(
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
) -> Result<(), String> {
    for need in &profile.service_inputs {
        let problem = if !matches!(
            profile.kind,
            EconomyProfileRuntimeKind::Processor
                | EconomyProfileRuntimeKind::Store
                | EconomyProfileRuntimeKind::ServiceStore
        ) {
            "only a processor, store or service store may buy a service"
        } else if profile.worker_capacity == 0 {
            "its need follows staffed workers, and it has no worker capacity"
        } else if profile.output_port(need.resource_runtime_id).is_some() {
            "it outputs the service it needs"
        } else {
            continue;
        };
        return Err(format!(
            "profile '{}' needs service '{}': {problem}",
            profile.id,
            catalog.resource_id_by_runtime_id[need.resource_runtime_id as usize - 1]
        ));
    }
    Ok(())
}

fn validate_profile_units(
    profile: &EconomyProfileRuntime,
    catalog: &RuntimeEconomyCatalog,
) -> Result<(), String> {
    let expected_utility_unit = match profile.utility_service.as_deref() {
        Some("power") => Some(QuantityUnit::KilowattHour),
        Some("water" | "sewage") => Some(QuantityUnit::CubicMetre),
        None => None,
        Some(service) => {
            return Err(format!(
                "profile '{}' has unknown utility '{service}'",
                profile.id
            ));
        }
    };
    if profile.utility_quantity_unit != expected_utility_unit {
        return Err(format!(
            "profile '{}' has an inconsistent utility quantity unit",
            profile.id
        ));
    }
    let is_service = profile.kind == EconomyProfileRuntimeKind::ServiceStore;
    if profile.kind != EconomyProfileRuntimeKind::DemandSink
        && profile.outputs.iter().any(|port| {
            (catalog
                .resource_measure(port.resource_runtime_id)
                .unwrap()
                .unit
                == QuantityUnit::Service)
                != is_service
        })
    {
        return Err(format!(
            "profile '{}' mixes physical output and service capacity",
            profile.id
        ));
    }
    if let Some(residents) = profile.full_crew_residents {
        let staffed_by_load = matches!(
            profile.kind,
            EconomyProfileRuntimeKind::UtilityProducer
                | EconomyProfileRuntimeKind::UtilityProcessor
        ) && matches!(
            profile.utility_service.as_deref(),
            Some("water" | "sewage")
        );
        if residents == 0 || !staffed_by_load {
            return Err(format!(
                "profile '{}' full_crew_residents must be positive and needs a water or sewage \
                 utility",
                profile.id
            ));
        }
    }
    validate_service_inputs(profile, catalog)?;
    if profile.kind != EconomyProfileRuntimeKind::DemandSink
        && profile.inputs.iter().any(|port| {
            catalog
                .resource_measure(port.resource_runtime_id)
                .unwrap()
                .unit
                != QuantityUnit::Kilogram
        })
    {
        return Err(format!(
            "profile '{}' has a non-physical material input",
            profile.id
        ));
    }
    if matches!(
        profile.kind,
        EconomyProfileRuntimeKind::Processor | EconomyProfileRuntimeKind::Store
    ) {
        let input_kg: f64 = profile
            .inputs
            .iter()
            .map(|p| f64::from(p.units_per_day))
            .sum();
        let output_kg: f64 = profile
            .outputs
            .iter()
            .map(|p| f64::from(p.units_per_day))
            .sum();
        if output_kg > input_kg + input_kg.max(1.0) * 1e-6 {
            return Err(format!(
                "profile '{}' creates material mass: {input_kg} kg in, {output_kg} kg out",
                profile.id
            ));
        }
    }
    Ok(())
}

fn compile_resource_ports(
    profile: &EconomyProfile,
    ports: &[ResourcePort],
    direction: &str,
    resource_by_id: &BTreeMap<String, ResourceRuntimeId>,
) -> Result<Vec<RuntimeResourcePort>, String> {
    let mut seen = BTreeSet::new();
    ports
        .iter()
        .map(|port| {
            let Some(&resource_runtime_id) = resource_by_id.get(&port.resource) else {
                return Err(format!(
                    "profile '{}' references unresolved {direction} resource '{}'",
                    profile.id, port.resource
                ));
            };
            if !seen.insert(resource_runtime_id) {
                return Err(format!(
                    "profile '{}' repeats {direction} resource '{}'",
                    profile.id, port.resource
                ));
            }
            if !port.units_per_day.is_finite() || port.units_per_day < 0.0 {
                return Err(format!(
                    "profile '{}' {direction} resource '{}' rate must be finite and nonnegative",
                    profile.id, port.resource
                ));
            }
            Ok(RuntimeResourcePort {
                resource_runtime_id,
                units_per_day: port.units_per_day,
                // Both bound to the resource measure by catalog compilation.
                shipment_batch_kg: 0.0,
                payload_kg: 0.0,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped_profiles() -> super::super::schema::ProfilesFile {
        super::super::io::parse_shipped_profiles().unwrap()
    }

    #[test]
    fn authored_profile_scalars_reject_nonfinite_and_negative_values() {
        let project = shipped_profiles();
        let resources: BTreeMap<_, _> = project
            .resources
            .iter()
            .map(|resource| (resource.id.clone(), resource.runtime_id))
            .collect();
        let profile = project
            .profiles
            .iter()
            .find(|profile| profile.id == "machinery_factory_basic")
            .unwrap();
        let scalar_fields: [fn(&mut EconomyProfile) -> &mut f32; 9] = [
            |p| &mut p.base_rate_units_per_day,
            |p| &mut p.wage_min_currency_per_day,
            |p| &mut p.wage_max_currency_per_day,
            |p| &mut p.unit_price_currency,
            |p| &mut p.stock_target_days,
            |p| &mut p.starting_inventory_days,
            |p| &mut p.reorder_threshold_days,
            |p| &mut p.critical_threshold_days,
            |p| &mut p.consumption_rate_per_resident,
        ];
        for (field, select) in scalar_fields.into_iter().enumerate() {
            for invalid in [-1.0, f32::NAN, f32::INFINITY] {
                let mut bad = profile.clone();
                *select(&mut bad) = invalid;
                assert!(
                    compile_runtime_profile(1, &bad, &resources).is_err(),
                    "accepted field {field} = {invalid}"
                );
            }
        }
    }

    #[test]
    fn recipe_ports_reject_duplicates_and_invalid_rates() {
        let project = shipped_profiles();
        let profile = project
            .profiles
            .iter()
            .find(|profile| profile.id == "machinery_factory_basic")
            .unwrap();
        let resources: BTreeMap<_, _> = project
            .resources
            .iter()
            .map(|resource| (resource.id.clone(), resource.runtime_id))
            .collect();
        for direction in ["input", "output"] {
            let mut bad = profile.clone();
            let ports = if direction == "input" {
                &mut bad.inputs
            } else {
                &mut bad.outputs
            };
            ports.push(ports[0].clone());
            assert!(
                compile_runtime_profile(1, &bad, &resources)
                    .unwrap_err()
                    .contains("repeats")
            );
            for invalid in [-1.0, f32::NAN, f32::INFINITY] {
                let mut bad = profile.clone();
                let ports = if direction == "input" {
                    &mut bad.inputs
                } else {
                    &mut bad.outputs
                };
                ports[0].units_per_day = invalid;
                assert!(
                    compile_runtime_profile(1, &bad, &resources)
                        .unwrap_err()
                        .contains("finite and nonnegative")
                );
            }
        }
    }

    #[test]
    fn staffing_reference_area_compiles_fractional_density_without_changing_output() {
        let mut profile: EconomyProfile = toml::from_str(
            "id = 'test_farm'\ndisplay_name = 'Farm'\nkind = 'field_producer'\nworker_capacity = 5\nbase_rate_units_per_day = 290.0",
        ).unwrap();
        let resources = BTreeMap::new();
        let default_area = compile_runtime_profile(1, &profile, &resources).unwrap();
        assert_eq!(default_area.workers_per_hectare, 5.0);
        assert_eq!(default_area.area_worker_capacity_max, None);
        profile.worker_capacity = 1;
        profile.worker_capacity_area_m2 = 100_000.0;
        profile.area_worker_capacity_max = Some(6);
        profile.minimum_field_area_m2 = 40_000.0;
        let farm = compile_runtime_profile(1, &profile, &resources).unwrap();
        assert_eq!(farm.worker_capacity, 1);
        assert_eq!(farm.workers_per_hectare, 0.1);
        assert_eq!(farm.area_worker_capacity_max, Some(6));
        assert_eq!(farm.minimum_field_area_m2, 40_000.0);
        assert_eq!(farm.base_rate_units_per_day, 290.0);

        for invalid_area in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::MIN_POSITIVE] {
            profile.worker_capacity_area_m2 = invalid_area;
            assert!(compile_runtime_profile(1, &profile, &resources).is_err());
        }
        profile.worker_capacity_area_m2 = 100_000.0;
        for invalid_maximum in [0, 1] {
            profile.area_worker_capacity_max = Some(invalid_maximum);
            assert!(compile_runtime_profile(1, &profile, &resources).is_err());
        }
        profile.area_worker_capacity_max = Some(6);
        profile.kind = "processor".into();
        assert!(compile_runtime_profile(1, &profile, &resources).is_err());
    }
    #[test]
    fn area_costs_reject_negative_and_nonfinite_values() {
        let mut profile: EconomyProfile =
            toml::from_str("id = 'test_farm'\ndisplay_name = 'Farm'\nkind = 'field_producer'")
                .unwrap();
        let resources = BTreeMap::new();
        for invalid in [-1.0, f32::NAN, f32::INFINITY] {
            profile.minimum_field_area_m2 = invalid;
            assert!(compile_runtime_profile(1, &profile, &resources).is_err());
            profile.minimum_field_area_m2 = 0.0;
            profile.area_build_cost_per_hectare = invalid;
            assert!(compile_runtime_profile(1, &profile, &resources).is_err());
            profile.area_build_cost_per_hectare = 0.0;
            for service in 0..3 {
                profile.area_utility_units_per_hectare[service] = invalid;
                assert!(compile_runtime_profile(1, &profile, &resources).is_err());
                profile.area_utility_units_per_hectare[service] = 0.0;
            }
        }
    }

    #[test]
    fn shipped_resource_ids_survive_reordering_and_import_only_prices_roundtrip() {
        let mut project = shipped_profiles();
        project.resources.reverse();
        let catalog = compile_runtime_catalog(
            &project.profiles,
            &project.resources,
            &project.runtime_tuning,
        )
        .unwrap();
        for (id, name) in [
            (1, "household_supplies"),
            (2, "packaged_food"),
            (3, "grain"),
            (4, "coal"),
            (5, "health_essentials"),
            (6, "personal_services"),
            (7, "machinery"),
            (8, "steel"),
            (9, "metals"),
        ] {
            assert_eq!(catalog.resource_runtime_id_for_id(name), Some(id));
        }
        assert_eq!(catalog.unit_price_for_resource(8), Some(3.2));
        assert_eq!(catalog.unit_price_for_resource(9), Some(6.4));
        let mut duplicate = project.resources.clone();
        duplicate[0].runtime_id = duplicate[1].runtime_id;
        assert!(
            compile_runtime_catalog(&project.profiles, &duplicate, &project.runtime_tuning)
                .is_err()
        );
        let mut invalid_price = project.resources.clone();
        invalid_price[0].import_unit_price_currency = Some(f32::NAN);
        assert!(
            compile_runtime_catalog(&project.profiles, &invalid_price, &project.runtime_tuning)
                .is_err()
        );
    }
}

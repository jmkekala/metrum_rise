// SPDX-License-Identifier: GPL-3.0-or-later

//! Economy and demand Godot API methods.

use super::*;
use crate::assets::asset::ZoneClass;
use crate::nodes::sim::render::agent_inspection::building_details;
use crate::simulation::economy::households::{ClosingCause, closing_cause};

#[godot_api(secondary)]
impl SimulationNode {
    /// Returns cached hourly R/C/I construction opportunities and their concrete constraints,
    /// from the published per-frame values (`CODE-26`): never the core lock. Per zone
    /// `projects`, the `bar` to draw (0 to 1), the full `detail` text, `figures` (name -> count, e.g. `queued`,
    /// `free_lots`, residential `vacant_homes`; empty before the first assessment) and `notes`
    /// (the constraint sentences the figures do not show).
    #[func]
    pub fn get_growth_overview(&self) -> VarDictionary {
        let queries = self.frame_queries();
        let mut result = VarDictionary::new();
        for (key, growth) in ["residential", "commercial", "industrial"]
            .into_iter()
            .zip(queries.growth.iter())
        {
            let mut figures = VarDictionary::new();
            for (name, value) in &growth.figures {
                figures.set(*name, *value as i64);
            }
            let notes: PackedStringArray = growth.notes.iter().map(GString::from).collect();
            let mut entry = VarDictionary::new();
            entry.set("projects", growth.projects as i64);
            entry.set("bar", growth.bar);
            entry.set("detail", GString::from(&growth.text));
            entry.set("figures", figures);
            entry.set("notes", notes);
            result.set(key, entry);
        }
        result
    }

    /// Grants cheat money and bypasses economic entry checks for private construction.
    #[func]
    pub fn apply_money_and_max_demand_cheat(&mut self) -> f64 {
        let balance = {
            let mut core = self.lock_core();
            core.apply_money_and_max_demand_cheat(CHEAT_MONEY_GRANT_AMOUNT)
        };
        self.refresh_snapshot_from_core();
        balance
    }

    /// Returns city budget history, service policy, and compact service status for UI windows.
    #[func]
    pub fn get_economy_overview(&self) -> VarDictionary {
        let core = self.lock_core();
        let mut history = VarArray::new();
        for entry in &core.budget_history {
            let dict = budget_ledger_entry_dict(entry);
            history.push(&dict.to_variant());
        }

        let latest =
            core.budget_history
                .back()
                .copied()
                .unwrap_or_else(|| DailyBudgetLedgerEntry {
                    day_index: core.time.day_index,
                    treasury: core.treasury.balance,
                    ..Default::default()
                });

        let mut services = VarArray::new();
        let mut electricity = VarDictionary::new();
        electricity.set("id", GString::from(SERVICE_POLICY_ELECTRICITY));
        electricity.set("name", GString::from("Electricity"));
        electricity.set("funding", core.service_policy.electricity_funding as f64);
        electricity.set("coverage", latest.power_coverage);
        electricity.set("produced", latest.power_produced);
        electricity.set("consumed", latest.power_consumed);
        electricity.set("unmet", latest.power_unmet);
        electricity.set(
            "active",
            latest.power_produced > 0.0 && latest.power_consumed > 0.0,
        );
        let status = if latest.power_unmet > 0.01 {
            "shortage"
        } else if latest.power_produced > 0.01 {
            "stable"
        } else {
            "inactive"
        };
        electricity.set("status", GString::from(status));
        services.push(&electricity.to_variant());

        let mut policy = VarDictionary::new();
        policy.set(
            SERVICE_POLICY_ELECTRICITY,
            core.service_policy.electricity_funding as f64,
        );

        let mut dict = VarDictionary::new();
        dict.set("current_day", core.time.day_index as i32);
        dict.set("treasury", core.treasury.balance);
        dict.set("history", history);
        dict.set("latest", budget_ledger_entry_dict(&latest));
        dict.set("policy", policy);
        dict.set("fiscal_policy", fiscal_policy_dict(core.fiscal_policy));
        dict.set(
            "fiscal_policy_controls",
            fiscal_policy_controls_array(core.fiscal_policy),
        );
        dict.set("services", services);
        dict
    }

    /// Returns the population page's figures: the housed residents by group (`children`,
    /// `adults`, `elders`), their `mean_age` in years, and the last closed day's `born`, `died`,
    /// `arrived`, `departed`, `came_of_age` and `retired`; of the `died`, those with a grave in the
    /// city (`buried_in_city`) and the others (`buried_outside`), and those an illness took
    /// (`died_without_care`, `CIV-04`); who `fell_ill` and who `recovered`; and the housed `households`, with
    /// those `on_food_aid` (`ECON-62`). Then how happy the city is (`CIV-03`), by the last finished
    /// hour: `happiness`, the mean that paces the newcomers, `unhappy_percent` of the families, and
    /// `left_in_ten_days`, the families that left unhappy or homeless; all three null in a city
    /// without families. O(residents + cemeteries), for a visible page only.
    #[func]
    pub fn get_population_overview(&self) -> VarDictionary {
        let core = self.lock_core();
        let population = core.households.population_overview(
            &core.agents,
            &core.allocator,
            core.time.day_index,
            core.fiscal_policy.food_aid_days,
        );
        let yesterday = &core.households.last_day_totals;
        let in_city = core.households.graveyards.buried_yesterday(core.time.day_index);
        let city = core.demand.city_happiness(&core.households);
        let shown = city.shown().map(|[mean, unhappy]| [mean, unhappy, city.left]);
        let figure = |at: usize| shown.map_or_else(Variant::nil, |all| i64::from(all[at]).to_variant());
        vdict! {
            "children": population.children as i64,
            "adults": population.adults as i64,
            "elders": population.elders as i64,
            "mean_age": population.mean_age(),
            "born": yesterday.born as i64,
            "died": yesterday.died as i64,
            "fell_ill": i64::from(yesterday.fell_ill),
            "recovered": i64::from(yesterday.recovered),
            "died_without_care": i64::from(yesterday.died_without_care),
            "buried_in_city": i64::from(in_city),
            "buried_outside": i64::from(yesterday.died.saturating_sub(in_city)),
            "arrived": yesterday.arrived as i64,
            "departed": yesterday.departed as i64,
            "came_of_age": yesterday.came_of_age as i64,
            "retired": yesterday.retired as i64,
            "households": i64::from(population.households),
            "on_food_aid": i64::from(population.on_food_aid),
            "happiness": figure(0),
            "unhappy_percent": figure(1),
            "left_in_ten_days": figure(2),
        }
    }

    /// Returns the education page's figures (`ECON-78`): `school_places` and `pupils` of the
    /// operating schools and the `school_age` children (7 to 17); `university_places`, `students`
    /// and `university_refused`, yesterday's requests without a place; and by schooling, lowest
    /// first (none, secondary, higher), the `adults` of working age, the `open_jobs` and the
    /// `jobless` adults, the last two as the hour's demand pass counted them, and of the open jobs
    /// the `unfillable_jobs`, whose schooling no jobless adult has. O(residents +
    /// schools), for a visible page only.
    #[func]
    pub fn get_education_overview(&self) -> VarDictionary {
        let core = self.lock_core();
        let page = core.households.education_overview(
            &core.agents,
            &core.allocator,
            core.demand.runtime_catalog(),
            core.time.day_index,
        );
        let labour = core.demand.labour_by_schooling;
        let tiers = |counts: [u32; 3]| PackedInt64Array::from(counts.map(i64::from));
        vdict! {
            "school_places": i64::from(page.schools.places),
            "pupils": i64::from(page.schools.enrolled),
            "school_age": i64::from(page.population.school_age),
            "university_places": i64::from(page.universities.places),
            "students": i64::from(page.universities.enrolled),
            "university_refused": i64::from(core.households.schooling.yesterday.university),
            "adults": tiers(page.population.adults_by_schooling),
            "open_jobs": tiers(labour.jobs),
            "jobless": tiers(labour.jobless),
            "unfillable_jobs": tiers(labour.jobs_nobody_may_hold()),
        }
    }

    /// Yesterday's schooling the city warns of, as of the latest render snapshot (`ECON-78`):
    /// `children` without a school place, 0 while a city without a school has fewer than a
    /// hundred, and `jobs` whose schooling no adult without a job has. Never waits for the core.
    #[func]
    pub fn get_schooling_warnings(&self) -> VarDictionary {
        let [children, jobs] = self.snapshot.read().unwrap().schooling_warnings;
        vdict! { "children": i64::from(children), "jobs": i64::from(jobs) }
    }

    /// Yesterday's dead the city warns of, as of the latest render snapshot: `no_grave`, buried
    /// outside the city because every grave was taken, and `not_fetched`, because no hearse brought
    /// them (`ECON-74`). Both 0 in a city without a cemetery. Never waits for the core.
    #[func]
    pub fn get_burial_warnings(&self) -> VarDictionary {
        let [no_grave, not_fetched] = self.snapshot.read().unwrap().burial_warnings;
        vdict! { "no_grave": i64::from(no_grave), "not_fetched": i64::from(not_fetched) }
    }

    /// Yesterday's ill the city warns of, as of the latest render snapshot (`CIV-04`): `no_bed`, who
    /// passed their daily phase ill and without a hospital bed, 0 while a city without a hospital
    /// has fewer than a hundred, and `no_ambulance`, who had waited for one for a day. Never waits
    /// for the core.
    #[func]
    pub fn get_care_warnings(&self) -> VarDictionary {
        let [no_bed, no_ambulance] = self.snapshot.read().unwrap().care_warnings;
        vdict! { "no_bed": i64::from(no_bed), "no_ambulance": i64::from(no_ambulance) }
    }

    /// What somebody in the city would call the mayor about (`UI-25`), or `false` while the
    /// simulation holds the core. `closing`: `count` of the businesses that close for good unless this
    /// day ends better, and of the first its `name`, `at` and `cause`, "workers" (with `workers` and
    /// `jobs`), "inputs", "customers" or "costs". `loss`: what running the city loses a `day` and its
    /// largest `cost`, when the money lasts less than a month. `shop`: the `good` residents miss a shop
    /// for and the `density` of one, while no free lot can take it. `cut_off`: the `count` of adults
    /// without a job who have no way on foot to open jobs, as counted in the last hour, and `at` the
    /// workplace with the most of those (`UI-26`). Each is empty when there is none.
    /// O(buildings), in parallel.
    #[func]
    pub fn get_city_calls(&self) -> Variant {
        let Some(core) = self.try_lock_core() else {
            return false.to_variant();
        };
        let catalog = core.demand.runtime_catalog();
        let buildings = &core.allocator.buildings;
        let causes: Vec<(usize, ClosingCause)> = crate::thread_pools::install(|| {
            buildings
                .par_iter()
                .enumerate()
                .filter_map(|(index, building)| Some((index, closing_cause(catalog, building)?)))
                .collect()
        });
        let mut closing = VarDictionary::new();
        if let Some(&(index, cause)) = causes.first() {
            let details = building_details(&core, index);
            closing.set("count", causes.len() as i64);
            for (key, detail) in [("name", "name"), ("at", "position")] {
                closing.set(key, details.get(detail).unwrap_or_default());
            }
            let word = match cause {
                ClosingCause::Workers { workers, jobs } => {
                    closing.set("workers", i64::from(workers));
                    closing.set("jobs", i64::from(jobs));
                    "workers"
                }
                ClosingCause::Inputs => "inputs",
                ClosingCause::Customers => "customers",
                ClosingCause::Costs => "costs",
            };
            closing.set("cause", word);
        }
        let mut loss = VarDictionary::new();
        if let Some((day, cost)) = core.worrying_loss() {
            loss.set("day", day);
            loss.set("cost", cost);
        }
        let mut shop = VarDictionary::new();
        if let Some(wanted) = core.demand.wanted_shop()
            && let Some(good) = catalog.resource_id_for_runtime_id(wanted.good)
        {
            let registry = &core.allocator.registry;
            // The density of the first building that sells as much of it.
            let density = ["low", "medium", "high"].into_iter().find(|density| {
                (registry.buildings_for_zone_density(ZoneClass::Commercial, density).iter())
                    .filter_map(|id| catalog.profile_for_id(registry.economy_profile(id)?))
                    .any(|profile| {
                        profile.outputs.iter().any(|port| {
                            port.resource_runtime_id == wanted.good
                                && profile.net_output_units_per_day(port) == wanted.units
                        })
                    })
            });
            shop.set("good", good);
            shop.set("density", density.unwrap_or("low"));
        }
        let mut cut_off = VarDictionary::new();
        let jobs = core.households.cut_off_jobs;
        if jobs.people() > 0
            && let Some(index) = core.allocator.building_handles.resolve(jobs.workplace)
        {
            cut_off.set("count", i64::from(jobs.people()));
            cut_off.set("at", building_details(&core, index).get("position").unwrap_or_default());
        }
        vdict! { "closing": closing, "loss": loss, "shop": shop, "cut_off": cut_off }.to_variant()
    }

    /// Applies a live city service funding value. Returns `false` for unknown service ids.
    #[func]
    pub fn set_economy_service_funding(&mut self, service_id: GString, funding: f32) -> bool {
        let mut core = self.lock_core();
        core.set_service_funding(&service_id.to_string(), funding)
    }

    /// Applies a live fiscal policy value. Returns `false` for unknown policy ids.
    #[func]
    pub fn set_economy_policy_value(&mut self, policy_id: GString, value: f32) -> bool {
        let mut core = self.lock_core();
        core.set_fiscal_policy_value(&policy_id.to_string(), value)
    }

    /// Applies a live service funding override to the service building nearest the world point.
    #[func]
    pub fn set_building_service_funding_override_at(
        &mut self,
        world_x: f32,
        world_z: f32,
        service_id: GString,
        funding: f32,
    ) -> bool {
        let mut core = self.lock_core();
        core.set_building_service_funding_override_at(
            world_x,
            world_z,
            &service_id.to_string(),
            funding,
        )
    }
}

fn fiscal_policy_dict(
    policy: crate::simulation::economy::fiscal::CityFiscalPolicy,
) -> VarDictionary {
    let mut dict = VarDictionary::new();
    for control in policy.controls() {
        dict.set(control.id, control.value as f64);
    }
    dict
}

fn fiscal_policy_controls_array(
    policy: crate::simulation::economy::fiscal::CityFiscalPolicy,
) -> VarArray {
    let mut controls = VarArray::new();
    for control in policy.controls() {
        let mut dict = VarDictionary::new();
        dict.set("id", GString::from(control.id));
        dict.set("label", GString::from(control.label));
        dict.set("group", GString::from(control.group));
        dict.set("unit", GString::from(control.unit.as_str()));
        dict.set("value", control.value as f64);
        dict.set("min", control.min as f64);
        dict.set("max", control.max as f64);
        dict.set("step", control.step as f64);
        let impact = fiscal_policy_control_impact(control.id);
        dict.set("impact_field", GString::from(impact.0));
        dict.set("impact_label", GString::from(impact.1));
        dict.set("impact_kind", GString::from(impact.2));
        controls.push(&dict.to_variant());
    }
    controls
}

fn fiscal_policy_control_impact(policy_id: &str) -> (&'static str, &'static str, &'static str) {
    use crate::simulation::economy::fiscal::{
        POLICY_BUSINESS_PROFIT_TAX, POLICY_CHILD_SUPPORT, POLICY_COMMERCIAL_PROPERTY_TAX,
        POLICY_FOOD_AID_DAYS, POLICY_HOSPITAL_FEE, POLICY_HOUSEHOLD_VAT, POLICY_INCOME_TAX,
        POLICY_INDUSTRIAL_PROPERTY_TAX, POLICY_PENSION, POLICY_PROPERTY_TAX_LEVEL_MULTIPLIER,
        POLICY_RESIDENTIAL_PROPERTY_TAX, POLICY_UNEMPLOYMENT_BENEFIT,
        POLICY_UNEMPLOYMENT_MAX_DAYS,
    };

    match policy_id {
        POLICY_UNEMPLOYMENT_BENEFIT | POLICY_UNEMPLOYMENT_MAX_DAYS => {
            ("unemployment_benefits", "Unemployment", "expense")
        }
        POLICY_PENSION => ("pensions", "Pensions", "expense"),
        POLICY_CHILD_SUPPORT => ("child_support", "Child Support", "expense"),
        POLICY_FOOD_AID_DAYS => ("food_aid", "Food Aid", "expense"),
        POLICY_HOSPITAL_FEE => ("hospital_fees", "Hospital Fees", "revenue"),
        POLICY_INCOME_TAX => ("income_tax", "Income Tax", "revenue"),
        POLICY_HOUSEHOLD_VAT => ("household_vat", "Household VAT", "revenue"),
        POLICY_BUSINESS_PROFIT_TAX => ("business_profit_tax", "Business Profit Tax", "revenue"),
        POLICY_RESIDENTIAL_PROPERTY_TAX => (
            "residential_property_tax",
            "Residential Property Tax",
            "revenue",
        ),
        POLICY_COMMERCIAL_PROPERTY_TAX => (
            "commercial_property_tax",
            "Commercial Property Tax",
            "revenue",
        ),
        POLICY_INDUSTRIAL_PROPERTY_TAX => (
            "industrial_property_tax",
            "Industrial Property Tax",
            "revenue",
        ),
        POLICY_PROPERTY_TAX_LEVEL_MULTIPLIER => ("property_tax", "Property Tax", "revenue"),
        _ => ("net", "Policy Impact", "revenue"),
    }
}

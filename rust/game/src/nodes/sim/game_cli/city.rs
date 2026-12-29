// SPDX-License-Identifier: GPL-3.0-or-later

//! A scene's `city` source: the populated cities of the `SIM-02` envelope and the timing tiers
//! (`PopulatedCity::build`, `residents` and a `workload`), or the growth scenario's starter town
//! (`GrowthScenario::starter_town`), built as the tests build them. Their assets are the
//! repository's fixture packs, read from the checkout the spec names (`"packs":
//! ["fixture:REPO"]`), so a copied binary needs no source tree of its own: a populated city's
//! the city stock (`godot/tests/city_stock.txt`, `TOOLS-57` TP3), which its save's side file
//! names as `stock:REPO`, the starter town's the city packs (`godot/tests/city_packs.txt`).

use super::Outcome;
use super::packs::resolve;
use super::stage::Clock;
use crate::nodes::sim::core::day_record::apply_workload;
use crate::nodes::sim::core::use_fixture_repository;
use crate::nodes::sim::core::{GrowthScenario, PopulatedCity, SimCore};
use serde::Deserialize;
use std::path::Path;

/// A `city` source.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CitySpec {
    #[serde(default = "populated")]
    kind: String,
    #[serde(default)]
    residents: u32,
    #[serde(default = "baseline")]
    workload: String,
}

fn populated() -> String {
    "populated".into()
}

fn baseline() -> String {
    "baseline".into()
}

impl CitySpec {
    /// Whether this is a populated city, built from the city stock (`godot/tests/city_stock.txt`)
    /// rather than the city packs.
    pub(super) fn is_populated(&self) -> bool {
        self.kind == "populated"
    }

    /// Checks the city's fields before anything is built.
    pub(super) fn check(&self) -> Outcome<()> {
        match self.kind.as_str() {
            "populated" if self.residents == 0 => Err("a populated city names its `residents` (10000 and 30000 are the envelope's tiers)".into()),
            "populated" => match self.workload.as_str() {
                "baseline" | "fiscal_stress" | "arrivals" => Ok(()),
                other => Err(format!("unknown workload '{other}' (baseline, fiscal_stress, arrivals)").into()),
            },
            "starter_town" => Ok(()),
            other => Err(format!("unknown city kind '{other}' (populated, starter_town)").into()),
        }
    }
}

/// The repository of the spec's one `fixture:REPO` pack, against `base`.
pub(super) fn fixture_repository(packs: &[String], base: &Path) -> Outcome<std::path::PathBuf> {
    match packs {
        [one] if one.starts_with("fixture:") => Ok(resolve(base, &one["fixture:".len()..])),
        _ => Err("a city's packs are one \"fixture:REPO\" entry: the checkout whose city packs (godot/tests/city_packs.txt) it is built from".into()),
    }
}

/// Builds `city` from the fixture packs of `repository`: the core and its clock (the departures
/// its build sampled, as the city's record counts them).
pub(super) fn build(city: &CitySpec, repository: &Path) -> Outcome<(SimCore, Clock)> {
    city.check()?;
    use_fixture_repository(repository)?;
    let (mut core, departures) = match city.kind.as_str() {
        "starter_town" => GrowthScenario::starter_town().into_core(),
        _ => PopulatedCity::build(city.residents).into_core(),
    };
    if city.kind == "populated" {
        apply_workload(&mut core, &city.workload)?;
    }
    Ok((core, Clock { departures, days: Vec::new() }))
}

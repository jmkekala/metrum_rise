// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded HUD summaries of recorded decisions; never reruns economic or placement checks.

use std::fmt::Write;

use super::diagnostics::{
    BuildingActionDiagnostics, BuildingActionDiagnosticsByUse, HouseholdAdmissionDiagnostics,
};
use super::snapshot::UpperLevelCounts;
use super::system::DemandSystem;
use super::types::DemandUse;

/// One zone's growth for the HUD: the figures as numbers for icons, the conditions they cannot
/// show as sentences, and the whole account as text.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct GrowthDisplay {
    pub(crate) projects: usize,
    /// The growth bar's filled share, 0 to 1; the interface only draws it (`UI-21`).
    pub(crate) bar: f32,
    /// (key, value) in display order; empty before the first assessment.
    pub(crate) figures: Vec<(&'static str, u64)>,
    /// Constraints and rejections the figures do not show, one sentence each.
    pub(crate) notes: Vec<String>,
    /// Figures as sentences, then the notes.
    pub(crate) text: String,
}

/// Everything [`DemandSystem::growth_display`] reads: equal keys give equal summaries, so a
/// publisher rebuilds the strings only when the key moves (`CODE-26`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GrowthDisplayKey {
    actions: BuildingActionDiagnosticsByUse,
    admission: HouseholdAdmissionDiagnostics,
    cheat: bool,
}

impl DemandSystem {
    /// The inputs of [`Self::growth_display`]. O(1), no allocation.
    pub(crate) fn growth_display_key(&self) -> GrowthDisplayKey {
        GrowthDisplayKey {
            actions: self.last_building_action_diagnostics,
            admission: self.last_admission_diagnostics,
            cheat: self.cheat_max_demands_enabled,
        }
    }

    /// Three R/C/I bars, project counts and explanations from the last hourly assessment.
    /// O(1) in city size. Strings allocate only when the UI requests presentation data.
    pub(crate) fn growth_display(&self) -> [GrowthDisplay; 3] {
        self.last_building_action_diagnostics.iter().map(|(use_kind, record)| {
            describe_growth(
                record,
                &self.last_admission_diagnostics,
                use_kind,
                self.cheat_max_demands_enabled,
            )
        })
    }
}

// The bar of a use: what the city lacks over a tenth of what it has, that tenth at least 10
// homes, 1 shop or 10 jobs.
fn lack_bar(use_kind: DemandUse, lack: f32, stock: u32) -> f32 {
    let least = match use_kind {
        DemandUse::Commercial => 1.0,
        DemandUse::Residential | DemandUse::Industrial => 10.0,
    };
    (lack / (stock as f32 / 10.0).max(least)).min(1.0)
}

fn describe_growth(
    record: BuildingActionDiagnostics,
    admission: &HouseholdAdmissionDiagnostics,
    use_kind: DemandUse,
    cheat: bool,
) -> GrowthDisplay {
    if !record.assessed {
        let waiting = "Waiting for the next hourly growth assessment.".to_owned();
        return GrowthDisplay {
            projects: 0,
            bar: 0.0,
            figures: Vec::new(),
            notes: vec![waiting.clone()],
            text: waiting,
        };
    }
    let projects = record.spawn_selected + record.queued as usize + record.constructing as usize;
    let mut figures = vec![
        ("selected", record.spawn_selected as u64),
        ("queued", u64::from(record.queued)),
        ("constructing", u64::from(record.constructing)),
    ];
    let mut notes = Vec::new();
    let mut text = format!(
        "Latest hourly assessment\n{} newly selected · {} queued · {} under construction",
        record.spawn_selected, record.queued, record.constructing,
    );
    // What the bar shows, in whole homes, shops or jobs.
    let lack = record.lack.ceil() as u64;
    let (figure, meaning) = match use_kind {
        DemandUse::Residential => ("housing_needed", "homes needed"),
        DemandUse::Commercial => ("shops_needed", "shops needed for what residents want to buy"),
        DemandUse::Industrial => ("jobs_needed", "jobs needed for adults without work"),
    };
    figures.push((figure, lack));
    let _ = write!(text, "\n{lack} {meaning}, besides those being built.");
    if use_kind == DemandUse::Residential {
        figures.extend([
            ("vacant_homes", u64::from(admission.vacant_household_slots)),
            ("job_slots", u64::from(admission.move_in_job_slots)),
        ]);
        let _ = write!(
            text,
            "\n{} ready vacant homes · {} live funded jobs available to arrivals.",
            admission.vacant_household_slots, admission.move_in_job_slots
        );
        if admission.connected_border_count == 0 {
            notes.push("Arrivals need an outside road connection.".to_owned());
        }
        if admission.income_rejections > 0 {
            notes.push(format!(
                "{} applicants could not cover household costs from recurring income.",
                admission.income_rejections
            ));
        }
        if admission.worker_housing_rejections > 0 {
            notes.push(format!(
                "{} applicants deferred to preserve homes reserved for workers.",
                admission.worker_housing_rejections
            ));
        }
        if record.spawn_not_needed > 0 {
            notes.push(format!(
                "{} home sites unused: current needs and workplace reservations are covered.",
                record.spawn_not_needed
            ));
        }
        notes.extend(waiting_note(record.home_levels.waiting));
    }
    if !record.sites.has_assets {
        notes.push("No eligible building assets for this use.".to_owned());
    }
    figures.extend([
        ("free_lots", record.sites.free_lots as u64),
        ("candidates", record.spawn_candidates as u64),
    ]);
    // The free-lot figure shows an empty zone; the sentence stays in the full text.
    if record.sites.free_lots == 0 {
        text.push_str("\nNo free zoned lots for this use.");
    } else {
        let _ = write!(
            text,
            "\n{} free zoned lots · {} unqueued buildable candidates.",
            record.sites.free_lots, record.spawn_candidates
        );
    }
    for (count, reason) in [
        (
            record.sites.missing_asset_lots,
            "lots have no eligible asset for their zoning profile",
        ),
        (
            record.sites.unusable_lots,
            "lots cannot fit a legal building with usable road access and terrain",
        ),
        (
            record.spawn_rejected_absorption,
            "preferred proposals lack unreserved customers",
        ),
        (
            record.spawn_rejected_viability,
            "preferred proposals lack enough operating income",
        ),
        (
            record.spawn_rejected_workforce,
            "preferred proposals cannot supply their workforce by completion",
        ),
    ] {
        if count > 0 {
            notes.push(format!("{count} {reason}."));
        }
    }
    if record.spawn_rejected_absorption
        + record.spawn_rejected_viability
        + record.spawn_rejected_workforce
        > 0
    {
        notes.push("No viable alternative was found on the rejected sites.".to_owned());
    }
    if cheat {
        notes.push("Growth cheat enabled: economic entry checks are bypassed.".to_owned());
    }
    for note in &notes {
        text.push('\n');
        text.push_str(note);
    }
    GrowthDisplay {
        projects,
        bar: lack_bar(use_kind, record.lack, record.stock),
        figures,
        notes,
        text,
    }
}

// The families waiting for a better home (`ECON-52`), level 2 first; none while nobody waits.
fn waiting_note(waiting: UpperLevelCounts) -> Option<String> {
    let total: u64 = waiting.iter().map(|&count| u64::from(count)).sum();
    if total == 0 {
        return None;
    }
    let levels: Vec<String> = (2..)
        .zip(waiting)
        .filter(|&(_, count)| count > 0)
        .map(|(level, count): (u8, u32)| format!("{count} (level {level})"))
        .collect();
    let (who, stay) = if total == 1 {
        ("Family", "It stays in its home")
    } else {
        ("Families", "They stay in their home")
    };
    Some(format!(
        "{who} waiting for a better home: {}\n{stay} until a better one is built.",
        levels.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::demand::SpawnSiteAvailability;

    #[test]
    fn display_reports_missing_land_assets_and_economic_constraints_without_pressure() {
        let admission = HouseholdAdmissionDiagnostics::default();
        let mut record = BuildingActionDiagnostics {
            assessed: true,
            ..Default::default()
        };
        let GrowthDisplay { projects, text, .. } =
            describe_growth(record, &admission, DemandUse::Industrial, false);
        assert_eq!(projects, 0);
        assert!(text.contains("No free zoned lots"));
        assert!(text.contains("No eligible building assets"));
        record.sites = SpawnSiteAvailability {
            has_assets: true,
            free_lots: 9,
            missing_asset_lots: 2,
            unusable_lots: 1,
        };
        record.spawn_candidates = 6;
        record.spawn_selected = 1;
        record.queued = 2;
        record.constructing = 3;
        record.spawn_rejected_absorption = 2;
        record.spawn_rejected_viability = 1;
        record.spawn_rejected_workforce = 2;
        let GrowthDisplay { projects, text, .. } =
            describe_growth(record, &admission, DemandUse::Industrial, false);
        assert_eq!(projects, 6);
        for reason in [
            "1 newly selected",
            "2 queued",
            "3 under construction",
            "2 lots have no eligible asset",
            "1 lots cannot fit",
            "2 preferred proposals lack unreserved customers",
            "1 preferred proposals lack enough operating income",
            "2 preferred proposals cannot supply",
        ] {
            assert!(text.contains(reason), "{text}");
        }
        assert!(!text.contains('%'));
    }

    #[test]
    fn waiting_and_housing_constraints_are_explicit() {
        let record = BuildingActionDiagnostics::default();
        let admission = HouseholdAdmissionDiagnostics {
            income_rejections: 2,
            worker_housing_rejections: 1,
            ..Default::default()
        };
        assert!(
            describe_growth(record, &admission, DemandUse::Residential, false)
                .text
                .contains("Waiting")
        );
        let record = BuildingActionDiagnostics {
            assessed: true,
            lack: 7.0,
            ..record
        };
        let text = describe_growth(record, &admission, DemandUse::Residential, true).text;
        for reason in [
            "7 homes needed",
            "outside road connection",
            "2 applicants could not cover",
            "1 applicants deferred",
            "Growth cheat enabled",
        ] {
            assert!(text.contains(reason), "{text}");
        }
    }

    #[test]
    fn a_bar_is_what_the_city_lacks_over_a_tenth_of_what_it_has() {
        use DemandUse::{Commercial, Industrial, Residential};
        for (use_kind, lack, stock, bar) in [
            (Residential, 0.0, 0, 0.0),
            (Residential, 1.0, 0, 0.1),
            (Residential, 5.0, 60, 0.5),
            (Residential, 30.0, 1_000, 0.3),
            (Residential, 400.0, 1_000, 1.0),
            (Commercial, 0.5, 0, 0.5),
            (Commercial, 0.5, 10, 0.5),
            (Commercial, 1.5, 30, 0.5),
            (Commercial, 9.0, 30, 1.0),
            (Industrial, 4.0, 20, 0.4),
            (Industrial, 50.0, 1_000, 0.5),
            (Industrial, 101.0, 1_000, 1.0),
        ] {
            assert_eq!(lack_bar(use_kind, lack, stock), bar, "{use_kind:?}: {lack} of {stock}");
        }
        // Each entry shows its own lack beside its projects, which no longer fill a bar.
        let mut demand = DemandSystem::new();
        let waiting = demand.growth_display_key();
        let records = &mut demand.last_building_action_diagnostics;
        for record in [&mut records.residential, &mut records.commercial, &mut records.industrial] {
            record.assessed = true;
            record.queued = 3;
        }
        (records.residential.lack, records.residential.stock) = (8.0, 160);
        (records.commercial.lack, records.commercial.stock) = (0.25, 4);
        // The planner's need, with its vacancy reserve, is not the bar's.
        records.residential.housing_needed_slots = 24;
        let growth = demand.growth_display();
        assert_eq!(growth.each_ref().map(|entry| entry.bar), [0.5, 0.25, 0.0]);
        assert_eq!(growth.each_ref().map(|entry| entry.projects), [3; 3]);
        assert_eq!(
            growth.each_ref().map(|entry| entry.figures[3]),
            [("housing_needed", 8), ("shops_needed", 1), ("jobs_needed", 0)]
        );
        // The publisher's key moves with each input and stands without a change.
        let key = demand.growth_display_key();
        assert!(key != waiting && key == demand.growth_display_key());
        demand.last_building_action_diagnostics.commercial.lack = 0.5;
        assert!(key != demand.growth_display_key());
        demand.last_building_action_diagnostics.commercial.lack = 0.25;
        demand.last_building_action_diagnostics.industrial.stock = 1;
        assert!(key != demand.growth_display_key());
    }

    #[test]
    fn waiting_families_are_counted_by_level() {
        let admission = HouseholdAdmissionDiagnostics {
            connected_border_count: 1,
            ..Default::default()
        };
        let text = |waiting, use_kind| {
            let mut record = BuildingActionDiagnostics {
                assessed: true,
                ..Default::default()
            };
            record.home_levels.waiting = waiting;
            describe_growth(record, &admission, use_kind, false)
                .notes
                .into_iter()
                .find(|note| note.contains("waiting for a better home"))
        };
        let many = "They stay in their home until a better one is built.";
        assert_eq!(text([0, 0], DemandUse::Residential), None);
        assert_eq!(text([12, 3], DemandUse::Commercial), None);
        for (waiting, levels) in [
            ([12, 0], "12 (level 2)"),
            ([0, 3], "3 (level 3)"),
            ([12, 3], "12 (level 2), 3 (level 3)"),
            ([1, 1], "1 (level 2), 1 (level 3)"),
        ] {
            assert_eq!(
                text(waiting, DemandUse::Residential).unwrap(),
                format!("Families waiting for a better home: {levels}\n{many}")
            );
        }
        assert_eq!(
            text([0, 1], DemandUse::Residential).unwrap(),
            "Family waiting for a better home: 1 (level 3)\nIt stays in its home until a better one is built."
        );
    }
}

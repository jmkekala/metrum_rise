// SPDX-License-Identifier: GPL-3.0-or-later

//! Headless growth, recurring business income and municipal funding checks (`ECON-12`, `ECON-14`,
//! `DEM-02`).
//!
//! Set `METRUM_GROWTH_REPORT`, `METRUM_GROWTH_LONG_REPORT` and `METRUM_PRODUCER_TOWN_REPORT` to
//! text-file paths for the starter town's one- and four-year and the producer town's two-year
//! daily accounting. See `docs/economy.md#econ-12-growth-scenario` and
//! `docs/demand.md#exit-criteria`.

use metrum_rise::nodes::sim::core::{GrowthBusinessCashFlow, GrowthDayRecord, GrowthReport, GrowthScenario};

const DAYS_PER_YEAR: u32 = 365;

fn run_year() -> GrowthReport {
    GrowthScenario::starter_town().run_diagnosed_days(DAYS_PER_YEAR)
}

fn assert_individual_firms_reconcile(report: &GrowthReport) {
    let mut profiles = std::collections::BTreeSet::new();
    let mut capital = 0.0;
    let mut operating = 0.0;
    let mut bankruptcies = 0;
    for firm in report.business_outcomes() {
        profiles.insert(firm.profile_id.as_str());
        assert!(
            (firm.opening_cash + firm.startup_cash + firm.operating_cash_change - firm.ending_cash)
                .abs()
                < 0.01,
            "individual firm's cash must exclude its owner grant: {firm:?}"
        );
        capital += firm.startup_cash;
        operating += firm.operating_cash_change;
        bankruptcies += u32::from(firm.bankrupt);
    }
    let flows: Vec<_> = profiles
        .into_iter()
        .map(|profile| report.business_cash_flow(profile, usize::MAX))
        .collect();
    assert!((capital - flows.iter().map(|flow| flow.startup_cash).sum::<f64>()).abs() < 0.01);
    assert!(
        (operating
            - flows
                .iter()
                .map(|flow| flow.operating_cash_change)
                .sum::<f64>())
        .abs()
            < 0.01
    );
    assert_eq!(
        bankruptcies,
        flows.iter().map(|flow| flow.bankruptcies).sum::<u32>()
    );
}

fn monthly_trajectory(year: &[GrowthDayRecord]) -> String {
    year.iter()
        .step_by(30)
        .chain(year.last())
        .map(|r| {
            format!(
                "day {:>3}: households {:>3}  residents {:>3}  employed {:>3}/{:>3} jobs  \
                 buildings {:>3}  treasury {:>9.0}  vacant {:>3}/{:>3} reserve",
                r.day,
                r.households,
                r.residents,
                r.employed,
                r.jobs,
                r.buildings,
                r.treasury,
                r.vacant_homes,
                r.vacancy_reserve
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The town keeps its residents and its workers: over the second half of the measured days the
/// mean of each is at most 2 % below the first half's.
///
/// The measured days start one working life after the town is full, the day its households first
/// reach their greatest count. The settlers all arrive at working age, so the first retirements
/// come in one wave: the elders keep their homes, no worker can move in, and employment steps down
/// once (`ECON-69`). That step, from the first 30 full days to the first half, is printed, not held
/// to a bar. An odd day out, in the middle, is in neither half.
fn assert_town_does_not_shrink(town: &str, days: &[GrowthDayRecord]) {
    let mean = |days: &[GrowthDayRecord]| {
        [|day: &GrowthDayRecord| day.residents, |day: &GrowthDayRecord| day.employed]
            .map(|count| days.iter().map(|day| f64::from(count(day))).sum::<f64>() / days.len() as f64)
    };
    let change = |from: [f64; 2], to: [f64; 2]| [0, 1].map(|i| 100.0 * (to[i] / from[i] - 1.0));
    let most = days.iter().map(|day| day.households).max().unwrap();
    let full = days.iter().position(|day| day.households == most).unwrap();
    let start = full + GrowthScenario::WORKING_LIFE_DAYS as usize;
    assert!(start + 60 <= days.len(), "the town filled on day {} only", days[full].day);
    let half = (days.len() - start) / 2;
    let filling = mean(&days[full..full + 30]);
    let first = mean(&days[start..start + half]);
    let second = mean(&days[days.len() - half..]);
    let line = format!(
        "{town}: full on day {}, measured from day {}, halves of {half} days; mean [residents, \
         employed]: first 30 full days {filling:.1?}, first half {first:.1?} ({:+.1?} %), second \
         half {second:.1?} ({:+.1?} %)",
        days[full].day,
        days[start].day,
        change(filling, first),
        change(first, second)
    );
    eprintln!("{line}");
    assert!(
        second[0] >= 0.98 * first[0] && second[1] >= 0.98 * first[1],
        "the town shrank by over 2 %: {line}\n{}",
        monthly_trajectory(days)
    );
}

/// `DEM-02-C`: while nothing has left and arrivals have no open job or homeless household to
/// house, vacancy may exceed the reserve by at most one whole home of the largest kind.
fn assert_no_housing_overbuild(days: &[GrowthDayRecord], largest_home: u32) {
    assert!(largest_home > 0);
    for day in days {
        if day.departures > 0 {
            break;
        }
        if day.net_open_jobs > 0 || day.unhoused_households > 0 {
            continue;
        }
        assert!(
            day.vacant_homes <= day.vacancy_reserve + largest_home,
            "housing overbuilt on day {}: {} vacant homes, reserve {}, largest home {}: {day:?}\n{}",
            day.day,
            day.vacant_homes,
            day.vacancy_reserve,
            largest_home,
            monthly_trajectory(days)
        );
    }
}

fn assert_same_days(first: &[GrowthDayRecord], second: &[GrowthDayRecord], label: &str) {
    if let Some(day) = first.iter().zip(second).position(|(a, b)| a != b) {
        panic!("{label} on day {}: {:?} vs {:?}", first[day].day, first[day], second[day]);
    }
    assert_eq!(first.len(), second.len(), "{label}");
}

// The town's year three times: two runs with the full record, at once, and one whose observer comes
// at mid-year for sixty days. Runs at once share the Rayon pool, so any dependence on scheduling
// diverges here; the third is without an observer before and after, so an observer that changes the
// town in the first half of the year or in its last months does too.
#[test]
fn concurrent_and_unobserved_runs_record_identical_years() {
    const MID_YEAR: u32 = DAYS_PER_YEAR / 2;
    const OBSERVED_DAYS: u32 = 60;
    let late_observer = || {
        let mut scenario = GrowthScenario::starter_town();
        let mut days = scenario.run_days(MID_YEAR);
        let report = scenario.run_diagnosed_days(OBSERVED_DAYS);
        days.extend_from_slice(&report.days);
        days.extend(scenario.run_days(DAYS_PER_YEAR - MID_YEAR - OBSERVED_DAYS));
        (days, report)
    };
    let (first, (second, (late, report))) =
        rayon::join(run_year, || rayon::join(run_year, late_observer));
    assert_individual_firms_reconcile(&first);
    assert_eq!(first.days.len(), DAYS_PER_YEAR as usize);
    assert!(
        first.days.iter().any(|day| day.households > 0),
        "the town never admitted a household:\n{}",
        monthly_trajectory(&first.days)
    );
    assert_same_days(&first.days, &second.days, "runs diverge");
    assert!(first.has_same_accounting(&second), "accounting diverged");
    assert!(
        first.max_city_cash_residual() < 0.1,
        "city flows do not reconcile:\n{first}"
    );
    assert!(
        first.max_business_cash_residual() < 0.1,
        "business flows do not reconcile:\n{first}"
    );
    assert!(
        first.max_household_cash_residual() < 0.1,
        "household flows do not reconcile:\n{first}"
    );
    if let Ok(path) = std::env::var("METRUM_GROWTH_REPORT") {
        std::fs::write(path, first.daily_report()).expect("write requested village report");
    }
    // Attaching mid-run must not count old infrastructure or business capital again.
    assert!(report.max_city_cash_residual() < 0.1, "{report}");
    assert!(report.max_business_cash_residual() < 0.1, "{report}");
    assert_individual_firms_reconcile(&report);
    assert_same_days(&first.days, &late, "the observer changes the town");
}

/// The most that receipts read from the firms' lifetime `Building::revenue`, an `f32`, can differ
/// from the sum of the same deliveries in `f64`. Each delivery is one addition, rounded to the
/// nearest `f32`: at most half the step between two values at the sum. Steps grow with the
/// value, so none is larger than at the firms' largest revenue. The daily differences are exact.
fn receipts_rounding(flow: &GrowthBusinessCashFlow) -> f64 {
    let largest = flow.largest_revenue as f32;
    let half_step = f64::from(largest.next_up() - largest) / 2.0;
    f64::from(flow.export_deliveries + flow.local_deliveries) * half_step
}

#[test]
fn starter_town_funds_industry_services_households_and_city_for_four_years() {
    // With its works away from the homes, a school, a churchyard and a waste station: a town whose
    // families lead decent lives (`CIV-03`), so what the test holds is the economy's doing. Four
    // years: births, deaths and arrivals move a full town of 340 by a few percent for months, more
    // than the last bar allows between the halves of two years (`CIV-04`).
    let report = GrowthScenario::starter_town_with_services().run_diagnosed_days(4 * DAYS_PER_YEAR);
    assert_individual_firms_reconcile(&report);
    let year_days = DAYS_PER_YEAR as usize;
    if let Ok(path) = std::env::var("METRUM_GROWTH_LONG_REPORT") {
        std::fs::write(path, report.daily_report()).expect("write requested four-year report");
    }
    assert_no_housing_overbuild(
        &report.days,
        GrowthScenario::starter_town_with_services().largest_home_capacity(),
    );
    for profile in [
        "grocery_basic",
        "food_processor_basic",
        "machinery_factory_basic",
        "personal_service_small",
        "health_essentials_small",
    ] {
        let all = report.business_cash_flow(profile, usize::MAX);
        let last_year = report.business_cash_flow(profile, year_days);
        let last_quarter = report.business_cash_flow(profile, 90);
        assert_eq!(all.bankruptcies, 0, "{profile}: {report}");
        assert_eq!(all.replacement_startup_cash, 0.0, "{profile}: {report}");
        // New sites may receive declared owner equity while the city grows. Operating
        // cash excludes that equity; replacement capital and bankruptcies remain failures.
        assert!(
            last_year.payroll > 0.0 && last_year.sales > last_year.payroll,
            "{profile}: {report}"
        );
        assert!(last_year.operating_cash_change > 0.0, "{profile}: {report}");
        assert!(
            last_quarter.operating_cash_change > 0.0,
            "{profile}: {report}"
        );
        if matches!(profile, "food_processor_basic" | "machinery_factory_basic") {
            assert!(
                last_year.export_sales > 0.0 && last_year.input_purchases > 0.0,
                "{profile}: {report}"
            );
            let gap = last_year.sales - last_year.local_sales - last_year.export_sales;
            let limit = receipts_rounding(&last_year);
            assert!(
                gap.abs() <= limit,
                "industrial receipts must come from delivered sales: {profile}: \
                 {gap} beyond the rounding {limit}: {report}"
            );
        }
    }
    assert_eq!(report.empty_household_days(year_days), 0, "{report}");
    assert_eq!(
        report.unpaid_household_transfers(usize::MAX),
        0.0,
        "{report}"
    );
    let last_year_balance = report.recurring_city_balance(year_days);
    assert!(last_year_balance > 0.0, "{report}");
    assert!(
        report.recurring_city_balance(usize::MAX) - last_year_balance > 0.0,
        "{report}"
    );
    assert!(report.recurring_city_balance(90) > 0.0, "{report}");
    assert!(report.days.iter().all(|day| day.treasury > 0.0), "{report}");
    let established = &report.days[year_days - 1];
    // Paid employment must sustain the established population while export-led growth continues.
    assert!(
        established.residents > report.days[0].residents && established.employed > 0,
        "{report}"
    );
    assert_town_does_not_shrink("starter town", &report.days);
}

fn run_producer_years() -> (GrowthReport, u32) {
    let mut scenario = GrowthScenario::producer_town_with_school();
    let largest_home = scenario.largest_home_capacity();
    (scenario.run_diagnosed_days(2 * DAYS_PER_YEAR), largest_home)
}

#[test]
fn producer_town_grows_and_funds_its_firms_households_and_city_for_two_years() {
    // DEM-02-A: a pre-zoned town led by a placed farm, coal mine and power plant, with a school:
    // the shipped workplaces ask for schooled workers (ECON-35). Two years, because the full
    // town's population moves in waves of births and deaths that one year does not average out.
    let ((report, largest_home), (second, _)) = rayon::join(run_producer_years, run_producer_years);
    if let Ok(path) = std::env::var("METRUM_PRODUCER_TOWN_REPORT") {
        std::fs::write(path, report.daily_report()).expect("write requested producer report");
    }
    assert_eq!(report.days.len(), 2 * DAYS_PER_YEAR as usize);
    assert_same_days(&report.days, &second.days, "runs diverge");
    assert!(report.has_same_accounting(&second), "accounting diverged");
    assert!(report.max_city_cash_residual() < 0.1, "{report}");
    assert!(report.max_business_cash_residual() < 0.1, "{report}");
    assert!(report.max_household_cash_residual() < 0.1, "{report}");
    assert_individual_firms_reconcile(&report);

    let first = &report.days[0];
    let end = report.days.last().unwrap();
    assert!(
        end.residents > first.residents && end.employed > first.employed,
        "{}\n{report}",
        monthly_trajectory(&report.days)
    );

    let profiles: std::collections::BTreeSet<_> = report
        .business_outcomes()
        .map(|firm| firm.profile_id.as_str())
        .collect();
    assert!(!profiles.is_empty(), "{report}");
    // The last 90 days of each year; `later` is the number of days after that year.
    for later in [DAYS_PER_YEAR as usize, 0] {
        let quarter = later + 90;
        for &profile in &profiles {
            let all = report.business_cash_flow(profile, usize::MAX);
            assert_eq!(all.bankruptcies, 0, "{profile}: {report}");
            assert_eq!(all.replacement_startup_cash, 0.0, "{profile}: {report}");
            // A mine whose deposit is worked out by the run's end has nothing left to sell.
            let [left, taken] = report.deposit_units(profile);
            if later == 0 && taken > 0.0 && left == 0.0 {
                continue;
            }
            let earned = report.business_cash_flow(profile, quarter).operating_cash_change
                - report.business_cash_flow(profile, later).operating_cash_change;
            assert!(
                earned > 0.0,
                "{profile}: {earned} in the 90 days up to {later} days before the end: {report}"
            );
        }
        assert_eq!(
            report.empty_household_days(quarter),
            report.empty_household_days(later),
            "{report}"
        );
        assert_eq!(
            report.unpaid_household_transfers(quarter),
            report.unpaid_household_transfers(later),
            "{report}"
        );
        assert!(
            report.recurring_city_balance(quarter) > report.recurring_city_balance(later),
            "{report}"
        );
    }
    assert_no_housing_overbuild(&report.days, largest_home);
    assert_town_does_not_shrink("producer town", &report.days);
}

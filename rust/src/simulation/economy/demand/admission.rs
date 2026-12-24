// SPDX-License-Identifier: GPL-3.0-or-later

//! Finite recurring-income claims for one demand-owned arrival batch.

use super::config::DemandConfig;
use super::snapshot::DailyDemandSnapshot;
use super::types::EPSILON;
use crate::debug::work::{self, Work};
use crate::simulation::economy::agents::HouseholdAgeComposition;
use crate::simulation::economy::definitions::{
    EDUCATION_TIERS, SchoolingShares, TierCounts, by_tier, fill_jobs,
};
use crate::simulation::economy::fiscal::{CityFiscalPolicy, daily_property_tax};
use crate::simulation::economy::households::{applicant_offer, applicant_offer_limit};
use crate::simulation::zoning::ZoneType;

/// Scalar budget reused for every candidate in a bounded admission batch.
#[derive(Clone, Copy, Default)]
pub(super) struct HouseholdAdmissionBudget {
    unreserved_homes: u32,
    worker_homes: u32,
    // Jobs of each level no earlier adult has claimed, and their mean net daily wage (`ECON-35`).
    jobs: TierCounts,
    wages: [f32; EDUCATION_TIERS],
    // Schooling of the adults who arrive.
    arrivals: SchoolingShares,
    essentials_per_member: f32,
    home_electricity_cost: f32,
    transfer_claim_per_day: f32,
    treasury: f32,
    transfer_coverage_days: f32,
}

impl HouseholdAdmissionBudget {
    /// Reserves existing residents and pending arrivals before considering this batch.
    pub(super) fn from_snapshot(snapshot: &DailyDemandSnapshot, config: &DemandConfig) -> Self {
        Self {
            unreserved_homes: snapshot.arrival_household_slots(),
            worker_homes: 0,
            jobs: by_tier(snapshot.move_in_job_slots, snapshot.move_in_jobs_schooled),
            wages: snapshot.move_in_wages_per_day,
            arrivals: snapshot.arrivals,
            essentials_per_member: snapshot.daily_essential_cost_per_resident,
            home_electricity_cost: snapshot.daily_home_electricity_cost,
            transfer_claim_per_day: snapshot.existing_unemployed_member_count as f32
                * snapshot.unemployment_daily_benefit_per_adult
                + snapshot.existing_child_count as f32
                    * snapshot.child_support_daily_benefit_per_child
                + snapshot.existing_elder_count as f32 * snapshot.pension_daily_benefit_per_elder,
            treasury: snapshot.city_treasury_balance.max(0.0),
            transfer_coverage_days: config
                .household_action
                .move_in_benefit_treasury_coverage_days
                .max(EPSILON),
        }
    }

    /// Keeps ready homes already claimed by workplace planning available to incoming workers.
    pub(super) fn reserve_worker_homes(&mut self, unreserved_ready_homes: u32) {
        self.worker_homes = self.unreserved_homes.saturating_sub(unreserved_ready_homes);
        self.unreserved_homes -= self.worker_homes;
    }

    /// Whether this composition preserves the planner's promised labour supply.
    pub(super) fn can_house(&self, composition: HouseholdAgeComposition) -> bool {
        self.unreserved_homes > 0 || (composition.adult_count > 0 && self.worker_homes > 0)
    }

    /// Claims wages and transfer headroom only for an affordable, physically launchable household.
    /// Each adult, the highest schooling first, claims the highest job left that it may hold; the
    /// family's income is the sum of those wages (`ECON-35`).
    /// The arithmetic is O(1); no building or routing lookup occurs here.
    pub(super) fn claim(
        &mut self,
        composition: HouseholdAgeComposition,
        members: u16,
        home_level: u8,
        policy: &CityFiscalPolicy,
    ) -> bool {
        if !self.can_house(composition) {
            return false;
        }
        let mut jobs = self.jobs;
        let employed = fill_jobs(&mut jobs, composition.adults_by_tier());
        let wages: f32 = (employed.iter().zip(self.wages))
            .map(|(&workers, wage)| workers as f32 * wage)
            .sum();
        let unemployed = u32::from(composition.adult_count) - employed.iter().sum::<u32>();
        let permanent_transfers = f32::from(composition.elder_count)
            * policy.pension_per_elder_per_day
            + f32::from(composition.child_count) * policy.child_support_per_child_per_day;
        let candidate_claim = permanent_transfers
            + unemployed as f32 * policy.unemployment_benefit_per_adult_per_day;
        let total_claim = self.transfer_claim_per_day + candidate_claim;
        let reliability = if total_claim <= EPSILON {
            1.0
        } else {
            (self.treasury / (total_claim * self.transfer_coverage_days)).clamp(0.0, 1.0)
        };
        let recurring_income = wages + permanent_transfers * reliability;
        let cost = f32::from(members) * self.essentials_per_member
            + self.home_electricity_cost
            + daily_property_tax(ZoneType::Residential, home_level.max(1), policy);
        if recurring_income + EPSILON < cost {
            return false;
        }
        // All incoming adults have labor-market priority over a later household, including
        // an adult initially supported by another member's wage or pension.
        self.jobs = jobs;
        self.transfer_claim_per_day = total_claim;
        if composition.adult_count > 0 && self.worker_homes > 0 {
            self.worker_homes -= 1;
        } else {
            self.unreserved_homes -= 1;
        }
        true
    }

    /// Arriving households needed to staff this budget's open jobs (`DEM-02-C`).
    ///
    /// Walks the applicant stream admission examines this hour: offer `k` goes to the next
    /// vacancy admission's cursor reaches with household seed `seed + k`. Offers the income check
    /// refuses are skipped; each accepted offer is one home.
    /// The walk stops once accepted adults cover the open jobs, or after admission's offer
    /// bound for the arrivals those jobs ask for: a level's jobs over the share of arriving
    /// adults who may hold one, so 1 a job without schooling and 20 a higher one at a share of
    /// 5 % (`ECON-35`). Jobs nobody arrives for are left out. Homes are not a limit here: the
    /// result is a need, not a batch. `home(cursor)` yields the position it offers from the
    /// cursor on and the home there, `(home seed, flat size, level)`; `None` when there is none.
    /// O(offers walked) calls, no allocation, and no routing: admission's border-route check is not repeated.
    pub(super) fn households_to_staff(
        &self,
        policy: &CityFiscalPolicy,
        seed: usize,
        home: impl Fn(usize) -> Option<(usize, (usize, f32, u8))>,
    ) -> u32 {
        let mut walk = Self {
            unreserved_homes: u32::MAX,
            worker_homes: 0,
            ..*self
        };
        let mut arrivals = 0;
        for (jobs, share) in walk.jobs.iter_mut().zip(self.arrivals.may_hold()) {
            match share {
                0 => *jobs = 0,
                share => arrivals += (*jobs as usize * 100).div_ceil(share as usize),
            }
        }
        if arrivals == 0 {
            return 0;
        }
        let mut cursor = seed;
        let mut households = 0;
        for attempt in 0..applicant_offer_limit(arrivals) {
            work::add(Work::HousingNeedOffers, 1);
            let Some((position, (home_seed, flat_size_m2, level))) = home(cursor) else {
                return households;
            };
            // An accepted offer claims its place, so the next offer moves on as well.
            cursor = position + 1;
            let Some((size, composition)) = applicant_offer(
                flat_size_m2,
                home_seed,
                seed.saturating_add(attempt),
                self.arrivals,
            ) else {
                continue;
            };
            if walk.claim(composition, size, level, policy) {
                households += 1;
                if walk.jobs == TierCounts::default() {
                    return households;
                }
            }
        }
        work::add(Work::HousingNeedBoundHits, 1);
        households
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::economy::agents::AdultSchooling;

    fn policy() -> CityFiscalPolicy {
        CityFiscalPolicy::from_runtime_tuning(
            &crate::simulation::economy::definitions::load_runtime_economy_tuning().unwrap(),
        )
    }

    #[test]
    fn batch_cannot_spend_the_same_wage_twice_or_fund_a_different_family() {
        let mut policy = policy();
        policy.child_support_per_child_per_day = 0.0;
        let mut budget = HouseholdAdmissionBudget {
            unreserved_homes: 2,
            jobs: [1, 0, 0],
            wages: [80.0, 0.0, 0.0],
            essentials_per_member: 30.0,
            treasury: 100_000.0,
            transfer_coverage_days: 30.0,
            ..Default::default()
        };
        let family = HouseholdAgeComposition {
            adult_count: 1,
            child_count: 3,
            elder_count: 0,
            ..Default::default()
        };
        assert!(!budget.claim(family, 4, 1, &policy));
        let worker = HouseholdAgeComposition {
            adult_count: 1,
            ..Default::default()
        };
        assert!(
            budget.claim(worker, 1, 1, &policy),
            "a rejected family must not reserve wages"
        );
        assert!(
            !budget.claim(worker, 1, 1, &policy),
            "temporary unemployment support is not recurring pay"
        );
    }

    #[test]
    fn each_pension_household_consumes_transfer_coverage() {
        let mut policy = policy();
        policy.pension_per_elder_per_day = 50.0;
        let mut budget = HouseholdAdmissionBudget {
            unreserved_homes: 3,
            essentials_per_member: 40.0,
            treasury: 100.0,
            transfer_coverage_days: 1.0,
            ..Default::default()
        };
        let elder = HouseholdAgeComposition {
            elder_count: 1,
            ..Default::default()
        };
        assert!(budget.claim(elder, 1, 1, &policy));
        assert!(budget.claim(elder, 1, 1, &policy));
        assert!(!budget.claim(elder, 1, 1, &policy));
    }

    #[test]
    fn worker_housing_reservations_survive_rejected_and_nonworker_applicants() {
        let mut policy = policy();
        policy.child_support_per_child_per_day = 0.0;
        policy.pension_per_elder_per_day = 100.0;
        let mut budget = HouseholdAdmissionBudget {
            unreserved_homes: 3,
            jobs: [2, 0, 0],
            wages: [80.0, 0.0, 0.0],
            essentials_per_member: 30.0,
            treasury: 100_000.0,
            transfer_coverage_days: 30.0,
            ..Default::default()
        };
        budget.reserve_worker_homes(1);
        let worker = HouseholdAgeComposition {
            adult_count: 1,
            ..Default::default()
        };
        let elder = HouseholdAgeComposition {
            elder_count: 1,
            ..Default::default()
        };
        assert!(!budget.claim(
            HouseholdAgeComposition {
                child_count: 3,
                ..worker
            },
            4,
            1,
            &policy,
        ));
        assert_eq!(budget.worker_homes, 2);
        assert!(budget.claim(worker, 1, 1, &policy));
        assert_eq!(
            budget.unreserved_homes, 1,
            "workers use reserved homes first"
        );
        assert!(budget.claim(elder, 1, 1, &policy));
        assert!(!budget.claim(elder, 1, 1, &policy));
        assert!(budget.claim(worker, 1, 1, &policy));
        assert!(!budget.can_house(worker));
    }

    // Homes whose applicant at offer `k` (household seed `k`) has exactly `adults` adults.
    fn homes_offering(adults: u16, flat_size_m2: f32, offers: usize) -> Vec<usize> {
        let mut seed = 0;
        (0..offers)
            .map(|offer| {
                while applicant_offer(flat_size_m2, seed, offer, SchoolingShares::default())
                    .is_none_or(|(_, composition)| composition.adult_count != adults)
                {
                    seed += 1;
                }
                seed
            })
            .collect()
    }

    #[test]
    fn housing_need_counts_households_not_open_jobs() {
        // DEM-02-C: admission charges every adult against the jobs, so couples staffing 40
        // open jobs need 20 homes. One home per job left 79 homes vacant in a player save.
        const FLAT_M2: f32 = 200.0;
        let mut policy = policy();
        policy.child_support_per_child_per_day = 0.0;
        policy.pension_per_elder_per_day = 0.0;
        let budget = HouseholdAdmissionBudget {
            jobs: [40, 0, 0],
            wages: [10_000.0, 0.0, 0.0],
            essentials_per_member: 30.0,
            treasury: 100_000.0,
            transfer_coverage_days: 30.0,
            ..Default::default()
        };
        let couples = homes_offering(2, FLAT_M2, 64);
        let need = |homes: &[usize]| {
            budget.households_to_staff(&policy, 0, |cursor| {
                let position = cursor % homes.len();
                Some((position, (homes[position], FLAT_M2, 1)))
            })
        };
        assert_eq!(need(&couples), 20);
        assert_eq!(need(&homes_offering(1, FLAT_M2, 64)), 40);
        // Applicants the income check refuses take no homes.
        let unpaid = HouseholdAdmissionBudget {
            wages: [0.0; 3],
            ..budget
        };
        assert_eq!(
            unpaid.households_to_staff(&policy, 0, |cursor| {
                let position = cursor % couples.len();
                Some((position, (couples[position], FLAT_M2, 1)))
            }),
            0
        );
    }

    #[test]
    fn arrival_budget_charges_home_electricity_once_per_household() {
        let policy = policy();
        let property = daily_property_tax(ZoneType::Residential, 1, &policy);
        let mut budget = HouseholdAdmissionBudget {
            unreserved_homes: 1,
            jobs: [2, 0, 0],
            wages: [(60.0 + 0.25 + property) / 2.0, 0.0, 0.0],
            essentials_per_member: 30.0,
            home_electricity_cost: 0.25,
            treasury: 100_000.0,
            transfer_coverage_days: 30.0,
            ..Default::default()
        };
        assert!(budget.claim(
            HouseholdAgeComposition {
                adult_count: 2,
                ..Default::default()
            },
            2,
            1,
            &policy,
        ));
    }

    // A budget that pays essentials from wages alone.
    fn wage_budget(
        jobs: TierCounts,
        wages: [f32; 3],
    ) -> (CityFiscalPolicy, HouseholdAdmissionBudget) {
        let mut policy = policy();
        policy.child_support_per_child_per_day = 0.0;
        policy.pension_per_elder_per_day = 0.0;
        let budget = HouseholdAdmissionBudget {
            unreserved_homes: u32::MAX,
            jobs,
            wages,
            essentials_per_member: 1.0,
            treasury: 100_000.0,
            transfer_coverage_days: 30.0,
            arrivals: crate::simulation::economy::definitions::load_runtime_economy_tuning()
                .unwrap()
                .education
                .arrivals,
            ..Default::default()
        };
        (policy, budget)
    }

    // ECON-35: with only higher jobs open, the families with a higher-schooled adult come and
    // no other: one household of the shipped arrivals in fifteen or so.
    #[test]
    fn higher_jobs_admit_the_families_with_a_higher_adult_only() {
        let (policy, budget) = wage_budget([0, 0, 2], [0.0, 0.0, 1_000.0]);
        let (mut admitted, mut refused) = (0, 0);
        for offer in 0..2_000 {
            let (size, composition) = applicant_offer(200.0, 7, offer, budget.arrivals).unwrap();
            let higher = composition.adults_by_tier()[2];
            let mut hour = budget;
            assert_eq!(hour.claim(composition, size, 1, &policy), higher > 0, "{composition:?}");
            assert_eq!(hour.jobs, [0, 0, 2 - higher], "a refused family leaves the jobs");
            *(if higher > 0 { &mut admitted } else { &mut refused }) += 1;
        }
        assert!((80..=250).contains(&admitted) && refused > 1_700, "{admitted} {refused}");
    }

    #[test]
    fn each_adult_claims_the_highest_job_it_may_hold() {
        use crate::simulation::economy::definitions::EducationTier::{Higher, None, Secondary};
        let family = |tiers: &[_]| HouseholdAgeComposition {
            adult_count: tiers.len() as u16,
            schooling: AdultSchooling::new(tiers.iter().copied()),
            ..Default::default()
        };
        let (policy, budget) = wage_budget([1, 1, 1], [10.0, 20.0, 40.0]);
        let property = daily_property_tax(ZoneType::Residential, 1, &policy);
        for (adults, jobs, wages) in [
            (family(&[None, Higher]), [0, 1, 0], 50.0),
            (family(&[Higher, Higher]), [1, 0, 0], 60.0),
            (family(&[Secondary, Secondary]), [0, 0, 1], 30.0),
            (family(&[None, None]), [0, 1, 1], 10.0),
        ] {
            // Its income is the sum of those wages: a day's essentials just under and over it.
            for (margin, admitted) in [(-0.01, true), (0.01, false)] {
                let mut hour = HouseholdAdmissionBudget {
                    essentials_per_member: (wages - property) / 2.0 + margin,
                    ..budget
                };
                assert_eq!(hour.claim(adults, 2, 1, &policy), admitted, "{adults:?} {margin}");
                assert_eq!(hour.jobs, if admitted { jobs } else { [1; 3] }, "{adults:?}");
            }
        }
    }

    // ECON-35: 1,392 open jobs at 70/25/5, a city of 30,000's: the walk staffs them all within
    // the bound its levels ask for, which the bound by jobs alone would not reach. Without
    // schooled arrivals the schooled jobs ask for no home.
    #[test]
    fn the_housing_need_walks_as_far_as_its_rarest_level_asks() {
        let homes = std::cell::Cell::new(0);
        let need = |budget: &HouseholdAdmissionBudget, policy: &CityFiscalPolicy| {
            homes.set(0);
            budget.households_to_staff(policy, 0, |cursor| {
                homes.set(homes.get() + 1);
                Some((cursor, (cursor, 200.0, 1)))
            })
        };
        let (policy, mut budget) = wage_budget([975, 348, 69], [1_000.0; 3]);
        let households = need(&budget, &policy);
        eprintln!("HOUSING_NEED 1392 jobs: {households} homes after {} offers", homes.get());
        assert!(homes.get() < 14_060, "{} offers", homes.get());
        assert!((696..=1_392).contains(&households), "{households}");
        budget.jobs = [0, 0, 6];
        let households = need(&budget, &policy);
        eprintln!("HOUSING_NEED 6 higher jobs: {households} homes after {} offers", homes.get());
        assert!(homes.get() < 480 && (3..=6).contains(&households), "{households}");
        budget.arrivals = SchoolingShares::default();
        assert_eq!((need(&budget, &policy), homes.get()), (0, 0), "nobody can come for them");
        budget.jobs = [4, 1, 6];
        assert!((2..=4).contains(&need(&budget, &policy)));
        assert!(homes.get() <= 16);
    }
}

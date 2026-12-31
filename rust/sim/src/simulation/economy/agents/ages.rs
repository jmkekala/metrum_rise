// SPDX-License-Identifier: GPL-3.0-or-later

//! A resident's age (`ECON-69`): the birth day it is given when its household is created, and
//! the day of its life's end, both drawn from its saved `schedule_seed`. One game day is one
//! year of age; `HouseholdSystem::age_resident` applies it. An arriving adult's schooling
//! (`ECON-35`) is drawn from the offer that brings its family.

use super::determinism::{stable_hash64, stable_index};
use super::{AGE_ADULT, AGE_ELDER};
use crate::simulation::economy::definitions::{EducationTier, SchoolingShares};

/// Birth day of an agent that has none: a vehicle, an arrival carrier, one spawned by hand.
pub const NO_BIRTH_DAY: i32 = i32::MIN;

/// First age of a pupil, who asks for a school until it is an adult (`ECON-78`).
pub const SCHOOL_AGE: i32 = 7;
/// Age at which a university student is an adult.
pub const STUDENT_END_AGE: i32 = 22;
/// Staffed school days that give a child of 18 secondary schooling.
pub const SECONDARY_DAYS: u8 = 9;
/// Staffed days at a university that give a student higher education.
pub const HIGHER_DAYS: u8 = 3;
/// First age of an adult.
pub const ADULT_AGE: i32 = 18;
/// First age of an elder.
pub const ELDER_AGE: i32 = 65;
// First and last age of an adult who may have a child.
const PARENT_AGES: std::ops::RangeInclusive<i32> = 20..=39;
// Days between an adult's children on average: one expected child in its twenty such days.
const BIRTH_DAYS: u64 = 20;
// Ages at death, `DEATH_AGE_MIN` and the `DEATH_AGE_SPAN` ages from it on.
const DEATH_AGE_MIN: i32 = 70;
const DEATH_AGE_SPAN: u64 = 21;
// Oldest an adult may be at a child's birth to be alive when it is grown, whatever its death age.
const PARENT_AGE_MAX: i32 = DEATH_AGE_MIN - ADULT_AGE;

// Salts keep the two ages independent of each other and of the seed's other draws.
const AGE_SALT: u64 = 0x4147_4544_5241_5721;
const DEATH_SALT: u64 = 0x4147_4544_4541_5448;
const BIRTH_SALT: u64 = 0x4147_4542_4952_5448;
const SCHOOL_SALT: u64 = 0x4147_4553_4348_4f4c;
const ILLNESS_SALT: u64 = 0x4147_4549_4c4c_4e53;
const UNTREATED_SALT: u64 = 0x4147_4555_4e54_5244;
const AMBULANCE_SALT: u64 = 0x4147_4541_4d42_554c;

/// The age on `day` of the resident born on `birth_day`, one game day being one year; `None`
/// without a birth day. O(1).
pub fn age_on(birth_day: i32, day: u32) -> Option<i32> {
    (birth_day != NO_BIRTH_DAY).then(|| day as i32 - birth_day)
}

/// The age in days at which the resident with this seed dies, 70 to 90. O(1).
pub fn death_age(schedule_seed: u32) -> i32 {
    DEATH_AGE_MIN
        + (stable_hash64(u64::from(schedule_seed) ^ DEATH_SALT) % DEATH_AGE_SPAN) as i32
}

/// Whether an adult born on `birth_day` is due a child on `day`: aged 20 to 39, one day in
/// twenty by its seed and the day. O(1).
pub fn birth_due(schedule_seed: u32, birth_day: i32, day: u32) -> bool {
    let roll = (u64::from(day) << 32) | u64::from(schedule_seed);
    PARENT_AGES.contains(&(day as i32 - birth_day))
        && stable_hash64(roll ^ BIRTH_SALT).is_multiple_of(BIRTH_DAYS)
}

/// The number of 0 to 9,999 the resident with this seed draws on `day`: well, it falls ill
/// (`CIV-04`) when that is under its chance in 10,000. O(1).
pub fn illness_draw(schedule_seed: u32, day: u32) -> u32 {
    let roll = (u64::from(day) << 32) | u64::from(schedule_seed);
    (stable_hash64(roll ^ ILLNESS_SALT) % 10_000) as u32
}

/// The number of 0 to 99 the resident with this seed draws on `day` as an illness ends without care:
/// it dies of it (`CIV-04`) when that is under its chance in 100. O(1).
pub fn untreated_draw(schedule_seed: u32, day: u32) -> u32 {
    let roll = (u64::from(day) << 32) | u64::from(schedule_seed);
    (stable_hash64(roll ^ UNTREATED_SALT) % 100) as u32
}

/// Whether the illness that began on `day` for the resident with this seed is one of the one in
/// `one_in` that an ambulance is called for (`CIV-04`). O(1).
pub fn needs_ambulance(schedule_seed: u32, day: u32, one_in: u32) -> bool {
    let roll = (u64::from(day) << 32) | u64::from(schedule_seed);
    stable_hash64(roll ^ AMBULANCE_SALT).is_multiple_of(u64::from(one_in))
}

/// The age of a new household's member, drawn evenly from its group's ages by its seed: an adult
/// 18 to 64, an elder 65 to the day before its [`death_age`], a child an age that makes the
/// household's youngest adult (`youngest_adult`) at least 18 at its birth and leaves that adult
/// alive until it is grown. `youngest_adult` is read for a child only. O(1).
pub fn arrival_age(age_group: u8, schedule_seed: u32, youngest_adult: i32) -> i32 {
    let (first, last) = match age_group {
        AGE_ADULT => (ADULT_AGE, ELDER_AGE - 1),
        AGE_ELDER => (ELDER_AGE, death_age(schedule_seed) - 1),
        _ => (
            (youngest_adult - PARENT_AGE_MAX).max(0),
            (youngest_adult - ADULT_AGE).min(ADULT_AGE - 1),
        ),
    };
    let ages = (last - first + 1) as usize;
    first + stable_index(u64::from(schedule_seed) ^ AGE_SALT, ages) as i32
}

/// The school days a child who moves in at `age` brings from its earlier years, at most those of
/// the years from [`SCHOOL_AGE`] to [`ADULT_AGE`] (`ECON-78`). O(1).
pub fn arrival_school_days(age: i32) -> u8 {
    (age - SCHOOL_AGE).clamp(0, ADULT_AGE - SCHOOL_AGE) as u8
}

/// The schooling adult `adult` of an applicant household arrives with, in `shares`, drawn from
/// its offer (the home's applicant seed and the household seed): admission, the workforce
/// calendar and the housing need know it before the family exists. O(1).
pub fn arrival_schooling(
    home_seed: usize,
    household_seed: usize,
    adult: u16,
    shares: SchoolingShares,
) -> EducationTier {
    let offer = stable_hash64(home_seed as u64 ^ SCHOOL_SALT).wrapping_add(household_seed as u64);
    let percent = stable_hash64(stable_hash64(offer).wrapping_add(u64::from(adult))) % 100;
    let higher = u64::from(shares.higher);
    if percent < higher {
        EducationTier::Higher
    } else if percent < higher + u64::from(shares.secondary) {
        EducationTier::Secondary
    } else {
        EducationTier::None
    }
}

#[cfg(test)]
mod tests {
    use super::super::AGE_CHILD;
    use super::*;

    const SEEDS: u32 = 100_000;

    // Every age's share of the draws within one point of `share(age)`.
    fn assert_shares(what: &str, ages: impl Iterator<Item = i32>, share: impl Fn(i32) -> f64) {
        let mut counts = [0_u32; 100];
        ages.for_each(|age| counts[age as usize] += 1);
        let total = f64::from(counts.iter().sum::<u32>());
        for (age, &count) in counts.iter().enumerate() {
            let (found, even) = (f64::from(count) / total, share(age as i32));
            assert!(
                (found - even).abs() < 0.01,
                "{what} aged {age}: {found:.4} against {even:.4}"
            );
            assert!(even > 0.0 || count == 0, "{what} aged {age}: outside its ages");
        }
    }

    #[test]
    fn arriving_adults_schooling_is_drawn_in_its_shares() {
        let shares = SchoolingShares { higher: 5, secondary: 25 };
        let even = [0.70, 0.25, 0.05];
        // Over the homes of one applicant, the applicants of one home, and both adults: a second
        // adult's schooling does not follow the first's.
        let mut counts = [[0_u32; 3]; 3];
        let mut pairs = [[0_u32; 3]; 3];
        for seed in 0..SEEDS as usize {
            counts[0][arrival_schooling(seed, 3, 0, shares) as usize] += 1;
            counts[1][arrival_schooling(5, seed, 0, shares) as usize] += 1;
            counts[2][arrival_schooling(seed / 300, seed % 300, 1, shares) as usize] += 1;
            let [first, second] = [0, 1].map(|adult| arrival_schooling(9, seed, adult, shares));
            pairs[first as usize][second as usize] += 1;
        }
        let close = |count: u32, share: f64| {
            let found = f64::from(count) / f64::from(SEEDS);
            assert!((found - share).abs() < 0.005, "{found:.4} against {share}");
        };
        for tier in 0..3 {
            counts.iter().for_each(|counts| close(counts[tier], even[tier]));
            (0..3).for_each(|second| close(pairs[tier][second], even[tier] * even[second]));
        }
        assert_eq!(arrival_schooling(7, 7, 0, SchoolingShares::default()), EducationTier::None);
    }

    // One day in twenty, in every one of an adult's twenty days, and none outside them. Days are
    // drawn apart: as many adults stay without a child as twenty draws of 1 in 20 leave.
    #[test]
    fn a_birth_is_due_one_day_in_twenty_between_20_and_39() {
        let mut by_age = [0_u32; 100];
        let mut childless = 0;
        for seed in 0..SEEDS {
            // Adults of every birth day, so no calendar day is special.
            let birth_day = (seed % 500) as i32 - 100;
            let mut due = 0;
            for age in (0..100).filter(|age| birth_day + age >= 0) {
                if birth_due(seed, birth_day, (birth_day + age) as u32) {
                    by_age[age as usize] += 1;
                    due += 1;
                }
            }
            childless += u32::from(due == 0 && birth_day + 20 >= 0);
        }
        // Adults born 100 to 21 days before the first day miss some of their days.
        let mut days = 0.0;
        for (age, &due) in by_age.iter().enumerate() {
            if !(20..=39).contains(&age) {
                assert_eq!(due, 0, "a birth at {age}");
                continue;
            }
            let adults = (0..SEEDS).filter(|seed| (seed % 500) as usize + age >= 100).count();
            days += adults as f64;
            let rate = f64::from(due) / adults as f64;
            assert!((rate * 20.0 - 1.0).abs() < 0.06, "{rate:.5} a day at {age}");
        }
        let rate = f64::from(by_age.iter().sum::<u32>()) / days;
        assert!((rate * 20.0 - 1.0).abs() < 0.01, "{rate:.5} a day");
        let whole = (0..SEEDS).filter(|seed| seed % 500 >= 80).count() as f64;
        let share = f64::from(childless) / whole;
        assert!((share - 0.95_f64.powi(20)).abs() < 0.01, "{share:.4} childless");
    }

    #[test]
    fn ages_are_even_inside_each_group_and_its_bounds() {
        let within = |low: i32, high: i32| {
            move |age: i32| {
                if (low..=high).contains(&age) { 1.0 / f64::from(high - low + 1) } else { 0.0 }
            }
        };
        assert_shares("deaths", (0..SEEDS).map(death_age), within(70, 90));
        let adults = (0..SEEDS).map(|seed| arrival_age(AGE_ADULT, seed, 0));
        assert_shares("adults", adults, within(18, 64));
        // Even up to the day before each elder's own death age, so the older ages are rarer.
        for seed in 0..SEEDS {
            let age = arrival_age(AGE_ELDER, seed, 0);
            assert!((65..death_age(seed)).contains(&age), "elder of seed {seed} aged {age}");
        }
        let elders = (0..SEEDS).map(|seed| arrival_age(AGE_ELDER, seed, 0));
        assert_shares("elders", elders, |age| {
            (70..=90)
                .filter(|death| (65..*death).contains(&age))
                .map(|death| 1.0 / f64::from(death - 65) / 21.0)
                .sum()
        });
        for parent in 18..=64 {
            let children = (0..SEEDS).map(|seed| arrival_age(AGE_CHILD, seed, parent));
            let bounds = within((parent - 52).max(0), (parent - 18).min(17));
            assert_shares("children", children, bounds);
        }
    }
}

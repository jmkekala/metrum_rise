// SPDX-License-Identifier: GPL-3.0-or-later

//! A resident's age (`ECON-69`): the birth day it is given when its household is created, and
//! the day of its life's end, both drawn from its saved `schedule_seed`. One game day is one
//! year of age; `HouseholdSystem::age_resident` applies it.

use super::determinism::{stable_hash64, stable_index};
use super::{AGE_ADULT, AGE_ELDER};

/// Birth day of an agent that has none: a vehicle, an arrival carrier, one spawned by hand.
pub const NO_BIRTH_DAY: i32 = i32::MIN;

/// First age of an adult.
pub(crate) const ADULT_AGE: i32 = 18;
/// First age of an elder.
pub(crate) const ELDER_AGE: i32 = 65;
// Ages at death, `DEATH_AGE_MIN` and the `DEATH_AGE_SPAN` ages from it on.
const DEATH_AGE_MIN: i32 = 70;
const DEATH_AGE_SPAN: u64 = 21;
// Oldest an adult may be at a child's birth to be alive when it is grown, whatever its death age.
const PARENT_AGE_MAX: i32 = DEATH_AGE_MIN - ADULT_AGE;

// Salts keep the two ages independent of each other and of the seed's other draws.
const AGE_SALT: u64 = 0x4147_4544_5241_5721;
const DEATH_SALT: u64 = 0x4147_4544_4541_5448;

/// The age in days at which the resident with this seed dies, 70 to 90. O(1).
pub(crate) fn death_age(schedule_seed: u32) -> i32 {
    DEATH_AGE_MIN
        + (stable_hash64(u64::from(schedule_seed) ^ DEATH_SALT) % DEATH_AGE_SPAN) as i32
}

/// The age of a new household's member, drawn evenly from its group's ages by its seed: an adult
/// 18 to 64, an elder 65 to the day before its [`death_age`], a child an age that makes the
/// household's youngest adult (`youngest_adult`) at least 18 at its birth and leaves that adult
/// alive until it is grown. `youngest_adult` is read for a child only. O(1).
pub(crate) fn arrival_age(age_group: u8, schedule_seed: u32, youngest_adult: i32) -> i32 {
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

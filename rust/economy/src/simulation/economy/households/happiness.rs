// SPDX-License-Identifier: GPL-3.0-or-later

//! A household's happiness (`CIV-03`, `docs/happiness.md`): a score of 0 to 100 that walks a few
//! points a day toward its start plus the points of its causes. Each cause is a pure function in
//! [`CAUSES`] over [`CauseInputs`], values that exist elsewhere; the points stand in
//! `runtime_tuning.happiness`. Only the score is saved: the inspector and the `metrum-game` query
//! run the same table. What an unhappy household does is `relocation.rs`'s and `removal.rs`'s.

use super::home_level::home_level_index;
use super::metrics::{household_is_housed, household_reserve_days, level_tuning_value};
use super::{Household, HouseholdSystem};
use crate::simulation::buildings::allocator::{Building, BuildingAllocator};
use crate::simulation::core::config::WorldConfig;
use crate::simulation::economy::agents::ages::{ADULT_AGE, SCHOOL_AGE, age_on};
use crate::simulation::economy::agents::{AGE_CHILD, AgentSystem};
use crate::simulation::economy::definitions::{
    HappinessRuntimeTuning, RuntimeEconomyCatalog, RuntimeEconomyTuning,
    load_runtime_economy_tuning,
};
use crate::simulation::grid::{noise::NoiseSystem, pollution::PollutionSystem};

const HIGHEST: i32 = 100;
/// Calendar days the city remembers a household that left, the day it left the first.
pub const LEFT_DAYS: usize = 10;
/// The most causes the inspector lists.
const LISTED: usize = 6;

/// What a household keeps of its happiness. Saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HouseholdHappiness {
    /// 0 to 100, moved once a day at the household's daily phase.
    pub score: u8,
    /// The services it held a receipt for in the census last published, by
    /// [`RuntimeEconomyCatalog::home_service_bit`].
    pub services_served: u16,
}

impl HouseholdHappiness {
    // A new household's.
    pub(crate) fn at_start() -> Self {
        let tuning = load_runtime_economy_tuning()
            .unwrap_or_else(|err| panic!("could not load built-in economy runtime tuning: {err}"));
        Self { score: tuning.happiness.start, services_served: 0 }
    }
}

/// What the grids, the bins and the sweepers say of a home, read by the caller that has them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Surroundings {
    /// Smoke at the home, 0 to 100.
    pub smoke: f32,
    /// Noise at the home, 0 to 100.
    pub noise: f32,
    /// Garbage lies beside a bin that has been full for `garbage_left_days`.
    pub garbage_left: bool,
    /// Minutes since the home's own street was last swept or built, `u32::MAX` for never; 0 where no
    /// street dirt is drawn or no sweeper's lane passes the home.
    pub unswept_min: u32,
}

/// The smoke and noise of the city, for the rules that read them at a building.
#[derive(Clone, Copy)]
pub struct CityAir<'a> {
    /// Maps places to the cells of both grids.
    pub config: &'a WorldConfig,
    /// The smoke.
    pub smoke: &'a PollutionSystem,
    /// The noise.
    pub noise: &'a NoiseSystem,
}

impl CityAir<'_> {
    /// Smoke and noise at `building`; its garbage and its street are not looked at. O(1).
    pub fn at(&self, building: &Building) -> Surroundings {
        let (x, z) = self.config.world_to_env_grid(building.center_x, building.center_y);
        // A cast takes what is left of or above the grid to its edge.
        let (x, z) = (x.round() as usize, z.round() as usize);
        Surroundings {
            smoke: self.smoke.grid.get(x, z).copied().unwrap_or(0.0),
            noise: self.noise.grid.get(x, z).copied().unwrap_or(0.0),
            ..Surroundings::default()
        }
    }
}

/// What the causes read of a household's home.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HomeInputs {
    /// Days of savings its level asks to stay.
    pub stay_days: f32,
    /// Money owed for power.
    pub power_owed: f32,
    /// The longest trip to work of its workers; none without a worker or before the first
    /// estimate. Who works at home has a trip of 0 minutes.
    pub trip_minutes: Option<u16>,
    /// Metres in a straight line to the door of its grocery store, if one serves it.
    pub store_m: Option<f32>,
    /// A child of school age has no place at a school.
    pub lacks_school: bool,
    /// The services it buys that it is served, and those it buys.
    pub services: [u32; 2],
    /// Smoke, noise, garbage and the street at the home.
    pub around: Surroundings,
}

/// What the causes read of a household.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CauseInputs {
    /// The pantry is empty.
    pub no_food: bool,
    /// It lives on the city's food aid.
    pub on_food_aid: bool,
    /// Days of its essentials its savings pay.
    pub reserve_days: f32,
    /// Its adults; a student at a university counts as a child.
    pub adults: u16,
    /// Its adults without a job.
    pub jobless: u16,
    /// What the city paid it at its latest daily phase, and what it would have paid at the starting
    /// rates of its transfers.
    pub support: [f32; 2],
    /// Of yesterday's dead of the city, those buried outside it, and all.
    pub dead: [u32; 2],
    /// A member has been ill for more than a day.
    pub ill_untreated: bool,
    /// Its home; none for a homeless household, which no cause of a home then touches.
    pub home: Option<HomeInputs>,
}

/// A cause as it stands for a household.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Felt {
    /// The key of the words the player reads; empty with no points.
    pub word: &'static str,
    /// Points added to the target.
    pub points: i8,
}

/// A cause: its name and its points for a household. It is 0 when a need is met in the ordinary
/// way, so more causes do not sink a well-run city. O(1).
pub type Cause = (&'static str, fn(&CauseInputs, &HappinessRuntimeTuning) -> Felt);

/// Every cause of happiness, in the order of `docs/happiness.md`.
pub const CAUSES: [Cause; 17] = [
    ("food", |c, t| when(c.no_food, "no_food", t.no_food)),
    ("food_aid", |c, t| when(c.on_food_aid, "food_aid", t.food_aid)),
    ("savings", savings),
    ("power_bill", |c, t| {
        when(c.home.is_some_and(|h| h.power_owed >= t.power_unpaid_from), "power_unpaid", t.power_unpaid)
    }),
    ("work", |c, t| match c.jobless {
        0 => Felt::default(),
        all if all >= c.adults => felt("no_work", t.no_work),
        _ => felt("some_without_work", t.some_without_work),
    }),
    ("support", |c, t| {
        let [paid, normal] = c.support;
        let missing = if normal > 0.0 { 1.0 - paid / normal } else { 0.0 };
        share("little_support", t.support_missing, missing)
    }),
    ("trip", trip),
    ("grocery", grocery),
    ("school", |c, t| {
        when(c.home.is_some_and(|h| h.lacks_school), "no_school_place", t.no_school_place)
    }),
    ("services", |c, t| {
        let served = c.home.map_or(0, |h| h.services[0]);
        when(served > 0, "services_near", (served as i32 * i32::from(t.service_near)).min(100) as i8)
    }),
    ("smoke", |c, t| c.home.map_or(Felt::default(), |h| smoke(h.around, t))),
    ("noise", |c, t| c.home.map_or(Felt::default(), |h| noise(h.around, t))),
    ("no_home", |c, t| when(c.home.is_none(), "no_home", t.no_home)),
    ("garbage", |c, t| {
        when(c.home.is_some_and(|h| h.around.garbage_left), "garbage_left", t.garbage_left)
    }),
    ("streets", |c, t| {
        let unswept_days = c.home.map_or(0, |h| h.around.unswept_min / 1_440);
        when(unswept_days >= t.dirty_streets_days, "dirty_streets", t.dirty_streets)
    }),
    // Rounded up: one of the dead outside is felt in any city.
    ("the_dead", |c, t| {
        let [outside, all] = c.dead;
        let points = (u32::from(t.dead_outside.unsigned_abs()) * outside).div_ceil(all.max(1));
        when(outside > 0, "dead_outside", -(points as i8))
    }),
    ("illness", |c, t| when(c.ill_untreated, "ill_without_care", t.ill_without_care)),
];

fn felt(word: &'static str, points: i8) -> Felt {
    if points == 0 { Felt::default() } else { Felt { word, points } }
}

fn when(is: bool, word: &'static str, points: i8) -> Felt {
    if is { felt(word, points) } else { Felt::default() }
}

// `part` of `points`, at least none and at most all, to the nearest whole.
fn share(word: &'static str, points: i8, part: f32) -> Felt {
    felt(word, (f32::from(points) * part.clamp(0.0, 1.0)).round() as i8)
}

fn savings(c: &CauseInputs, t: &HappinessRuntimeTuning) -> Felt {
    if c.home.is_some_and(|h| c.reserve_days < h.stay_days) {
        felt("savings_low", t.savings_low)
    } else {
        when(c.reserve_days >= t.savings_good_days, "savings_good", t.savings_good)
    }
}

fn smoke(around: Surroundings, t: &HappinessRuntimeTuning) -> Felt {
    share("smoke", t.smoke, around.smoke / t.smoke_full)
}

fn noise(around: Surroundings, t: &HappinessRuntimeTuning) -> Felt {
    share("noise", t.noise, (around.noise - t.noise_from) / (t.noise_full - t.noise_from))
}

// Points the smoke and noise of a home cost, 0 or more.
pub(super) fn smoke_and_noise_cost(around: Surroundings, t: &HappinessRuntimeTuning) -> i32 {
    -(i32::from(smoke(around, t).points) + i32::from(noise(around, t).points))
}

fn trip(c: &CauseInputs, t: &HappinessRuntimeTuning) -> Felt {
    trip_of(c.home.and_then(|h| h.trip_minutes), t)
}

// The points of a household's longest trip to work of `minutes`.
pub(super) fn trip_of(minutes: Option<u16>, t: &HappinessRuntimeTuning) -> Felt {
    let [short, long, very_long] = t.trip_minutes;
    match minutes {
        Some(minutes) if minutes <= short => felt("trip_short", t.trip_short),
        Some(minutes) if minutes > very_long => felt("trip_very_long", t.trip_very_long),
        Some(minutes) if minutes > long => felt("trip_long", t.trip_long),
        _ => Felt::default(),
    }
}

fn grocery(c: &CauseInputs, t: &HappinessRuntimeTuning) -> Felt {
    match c.home.map(|h| h.store_m) {
        Some(None) => felt("no_store", t.no_store),
        Some(Some(metres)) if metres <= t.store_near_m => felt("store_near", t.store_near),
        Some(Some(metres)) if metres > t.store_far_m => felt("store_far", t.store_far),
        _ => Felt::default(),
    }
}

/// The score `inputs` lead to, 0 to 100. O(causes), no allocation.
pub fn target(inputs: &CauseInputs, tuning: &HappinessRuntimeTuning) -> u8 {
    let points: i32 = CAUSES.iter().map(|(_, cause)| i32::from(cause(inputs, tuning).points)).sum();
    (i32::from(tuning.start) + points).clamp(0, HIGHEST) as u8
}

/// The score a day after `score` on its way to `target`.
pub fn step(score: u8, target: u8, tuning: &HappinessRuntimeTuning) -> u8 {
    let most = tuning.step_per_day;
    target.clamp(score.saturating_sub(most), score.saturating_add(most))
}

/// Open jobs one household is let in for in an hour (`docs/demand.md`, Household admission).
const JOBS_PER_NEWCOMER: u32 = 24;

/// How happy the city's households are together, and how fast newcomers come by it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CityHappiness {
    /// Households whose members have arrived.
    pub households: u32,
    /// The sum of their scores.
    pub scores: u32,
    /// Those with a score under `seeks_home_under`.
    pub unhappy: u32,
    /// Households that left the city in the last [`LEFT_DAYS`] days because they were unhappy or
    /// homeless. Each counts in the mean with score 0, so the mean never rises by their leaving.
    pub left: u32,
}

impl CityHappiness {
    // Households the mean is taken over.
    fn counted(&self) -> u64 {
        u64::from(self.households) + u64::from(self.left)
    }

    /// The mean score of those who live here and those who left; none without either.
    pub fn mean(&self) -> Option<f32> {
        (self.counted() > 0).then(|| (f64::from(self.scores) / self.counted() as f64) as f32)
    }

    /// The mean score and the share of the families living here that are unhappy, in percent, both
    /// to the nearest whole, for the population page; none in a city without families. O(1).
    pub fn shown(&self) -> Option<[u32; 2]> {
        let nearest = |part: u64, of: u64| ((2 * part + of) / (2 * of)) as u32;
        let households = u64::from(self.households);
        (households > 0).then(|| {
            [
                nearest(u64::from(self.scores), self.counted()),
                nearest(100 * u64::from(self.unhappy), households),
            ]
        })
    }

    /// The newcomers' pace in thirds of the usual one: 2 in an unhappy city, 3, or 4 in a happy
    /// one. O(1), in whole numbers.
    pub fn newcomer_thirds(&self, tuning: &HappinessRuntimeTuning) -> u32 {
        let [low, high] = tuning.newcomer_means;
        let reaches = |mean: u8| u64::from(self.scores) >= u64::from(mean) * self.counted();
        if self.households < tuning.newcomers_judge_from {
            3
        } else if !reaches(low) {
            2
        } else if reaches(high) {
            4
        } else {
            3
        }
    }

    /// Households `open_jobs` let in during `hour` of the day, before the free homes limit them.
    /// Every third hour an unhappy city lets nobody in and a happy one twice as many, so the pace
    /// holds in a town whose open jobs let in one household an hour. O(1).
    pub fn newcomers(&self, open_jobs: u32, hour: u16, tuning: &HappinessRuntimeTuning) -> u32 {
        let usual = open_jobs.div_ceil(JOBS_PER_NEWCOMER).max(1);
        if hour % 3 == 2 { usual * (self.newcomer_thirds(tuning) - 2) } else { usual }
    }
}

/// The happiness of the households of one building, for the inspector.
#[derive(Clone, Debug, Default)]
pub struct HomeHappiness {
    households: u32,
    scores: u32,
    targets: u32,
    // Points by word, in the order of `CAUSES`.
    points: Vec<Felt>,
    sums: Vec<i32>,
    services: [u32; 2],
}

impl HomeHappiness {
    /// Adds a household of `score`. O(causes × words so far).
    pub fn add(&mut self, score: u8, inputs: &CauseInputs, tuning: &HappinessRuntimeTuning) {
        self.households += 1;
        self.scores += u32::from(score);
        self.targets += u32::from(target(inputs, tuning));
        self.services = inputs.home.map_or([0; 2], |home| home.services);
        for felt in CAUSES.iter().map(|(_, cause)| cause(inputs, tuning)).filter(|f| f.points != 0) {
            match self.points.iter().position(|known| known.word == felt.word) {
                Some(at) => self.sums[at] += i32::from(felt.points),
                None => {
                    self.points.push(felt);
                    self.sums.push(i32::from(felt.points));
                }
            }
        }
    }

    /// The mean score, to the nearest whole, or none without a household.
    pub fn score(&self) -> Option<u32> {
        (self.households > 0).then(|| (self.scores + self.households / 2) / self.households)
    }

    /// Whether the mean is at least `limit`, unrounded as the rule of a home's rise asks it
    /// (`CIV-09`); true without a household.
    pub fn mean_at_least(&self, limit: u8) -> bool {
        self.scores >= u32::from(limit) * self.households
    }

    /// Where the mean goes: 1 up, -1 down, 0 when it stays.
    pub fn direction(&self) -> i32 {
        self.targets.cmp(&self.scores) as i32
    }

    /// The services an only household is served and those it buys, none for several households.
    pub fn services(&self) -> Option<[u32; 2]> {
        (self.households == 1).then_some(self.services)
    }

    /// The means of the causes that are not 0, the largest first and at most six.
    pub fn causes(&self) -> Vec<Felt> {
        let mut causes: Vec<Felt> = (self.points.iter().zip(&self.sums))
            .map(|(felt, &sum)| {
                let mean = (sum as f32 / self.households as f32).round() as i8;
                Felt { points: mean, ..*felt }
            })
            .filter(|felt| felt.points != 0)
            .collect();
        causes.sort_by_key(|felt| std::cmp::Reverse(felt.points.unsigned_abs()));
        causes.truncate(LISTED);
        causes
    }
}

impl HouseholdSystem {
    /// What the causes of household `household_id`'s happiness read on `day`; `around` is its
    /// home's. O(members), no allocation and no search.
    #[allow(clippy::too_many_arguments)]
    pub fn cause_inputs(
        &self,
        household_id: usize,
        day: u32,
        food_aid_days: u32,
        around: Surroundings,
        catalog: &RuntimeEconomyCatalog,
        tuning: &RuntimeEconomyTuning,
        allocator: &BuildingAllocator,
        agents: &AgentSystem,
    ) -> CauseInputs {
        let household = &self.households[household_id];
        let housed = household_is_housed(household, allocator);
        CauseInputs {
            no_food: household.stock_days == 0.0,
            on_food_aid: household.is_on_food_aid(day, food_aid_days),
            reserve_days: household_reserve_days(catalog, tuning, household),
            adults: household.adult_count,
            jobless: household.adult_count.saturating_sub(household.employed_adults),
            // A restored household has no ledger before its next day.
            support: self.daily_ledgers.get(household_id).map_or([0.0; 2], |day| day.support),
            dead: self.graveyards.dead_of_yesterday(),
            // From the second day: a household's phase always falls between a member's falling ill and
            // its healing a day later (`CIV-04`).
            ill_untreated: agents.household_members(household_id).any(|i| agents.ill_day(i) > 1),
            home: housed.then(|| {
                let home = home_inputs(household, catalog, tuning, allocator);
                let trip_minutes = longest_trip(household_id, agents).map(|(minutes, _)| minutes);
                let lacks_school = lacks_school(household_id, day, agents);
                HomeInputs { trip_minutes, lacks_school, around, ..home }
            }),
        }
    }

    /// Household `household_id`'s day of happiness: its score goes toward the target of
    /// `inputs`. A household whose members have not arrived keeps its score. O(causes).
    pub fn settle_happiness_day(
        &mut self,
        household_id: usize,
        inputs: &CauseInputs,
        tuning: &HappinessRuntimeTuning,
    ) {
        let household = &mut self.households[household_id];
        if household.member_count > 0 {
            let score = &mut household.happiness.score;
            *score = step(*score, target(inputs, tuning), tuning);
        }
    }
}

// What the household's record and its home give. O(1).
fn home_inputs(
    household: &Household,
    catalog: &RuntimeEconomyCatalog,
    tuning: &RuntimeEconomyTuning,
    allocator: &BuildingAllocator,
) -> HomeInputs {
    let home = &allocator.buildings[household.home_building_id];
    let bought = catalog.home_services(home_level_index(home.level));
    let served = household.happiness.services_served & bought;
    HomeInputs {
        stay_days: level_tuning_value(
            &tuning.households.residential_stay_min_reserve_days_by_level,
            home.level,
        ),
        power_owed: household.power_arrears.total(),
        store_m: allocator.entrances.get(household.supply_store).map(|store| {
            (home.center_x - store.door_pos.x).hypot(home.center_y - store.door_pos.y)
        }),
        services: [served.count_ones(), bought.count_ones()],
        ..HomeInputs::default()
    }
}

// Whether a child of 7 to 17 has no school. O(members).
fn lacks_school(household_id: usize, day: u32, agents: &AgentSystem) -> bool {
    agents.household_members(household_id).any(|i| {
        agents.age_group[i] == AGE_CHILD
            && agents.school_building[i] == usize::MAX
            && age_on(agents.birth_day[i], day)
                .is_some_and(|age| (SCHOOL_AGE..ADULT_AGE).contains(&age))
    })
}

// The longest trip to work of the household's workers in minutes, with its workplace (of equal
// trips the higher building). O(members).
pub(super) fn longest_trip(household_id: usize, agents: &AgentSystem) -> Option<(u16, usize)> {
    (agents.household_members(household_id))
        .filter(|&i| agents.age_group[i] != AGE_CHILD && agents.work_building[i] != usize::MAX)
        .filter_map(|i| {
            let (work, minutes) = (agents.work_building[i], agents.cached_commute_minutes[i]);
            // No trip is estimated for who works at home, as on a farm.
            (minutes > 0 || work == agents.home_building[i]).then_some((minutes, work))
        })
        .max()
}

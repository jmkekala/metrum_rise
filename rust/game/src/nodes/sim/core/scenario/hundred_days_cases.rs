// SPDX-License-Identifier: GPL-3.0-or-later

//! A hundred days of one town (`CODE-45`), longer than any arriving adult lives: its residents are
//! born, come of age, move out, retire and die (`ECON-69`), its workplaces have jobs of several
//! schooling levels (`ECON-35`) and the hearses of two cemeteries fetch the dead (`ECON-74`). A daily
//! check of a new system joins this run.

use super::aging_fixtures::{assert_population_page_matches_recount, joined, residents_by_group};
use super::cemetery_fixtures::{hearses, town_on, with_yards};
use super::*;
use crate::debug::money::MoneyFlow;
use crate::debug::work::Work;
use crate::nodes::sim::core::populated_city::envelope_fixtures::MoneyCheck;
use crate::simulation::economy::agents::ages::death_age;
use crate::simulation::economy::agents::{
    ACTIVITY_SCHOOL, ACTIVITY_SHOPPING, ACTIVITY_WORK, AGE_ADULT, AGE_CHILD, NO_BIRTH_DAY,
    TRANSIT_IN_BUILDING,
};
use crate::simulation::economy::definitions::{
    EducationTier, RuntimeEconomyCatalog, TestEconomy, load_runtime_economy_catalog,
};
use crate::simulation::economy::graveyards::BodyFetch;
use crate::simulation::economy::households::{
    BirthTotals, MoveOutTotals, assert_worker_counts_match_assignments, job_search_work,
};
use std::collections::HashMap;
use std::sync::Arc;

// The days the town grows before its lives and jobs are counted, and the days they are.
const RUN_IN_DAYS: u32 = 8;
const DAYS: u32 = 100;

// The residents from day to day: they changed by the day's born, arrived, died and departed, and the
// population page shows a recount, which counts no hearse.
struct Residents {
    count: u32,
    // The change of the residents in the open day, as of the last reading.
    after_close: i64,
    unhoused_days: u32,
}

impl Residents {
    fn new(core: &SimCore) -> Self {
        Self {
            count: residents_by_group(core).iter().sum(),
            after_close: joined(&core.households.day_totals),
            unhoused_days: 0,
        }
    }

    fn day_closed(&mut self, core: &SimCore) {
        let (day, totals) = (core.time.day_index, &core.households.last_day_totals);
        // Everybody who joined or left the city since the last reading is in one of the four counts.
        // The books close inside the midnight tick and the residents are counted after its whole
        // frame, so those of the frame's rest are in the new day's open counts already.
        let now = residents_by_group(core).iter().sum::<u32>();
        let open = joined(&core.households.day_totals);
        assert_eq!(
            i64::from(now) - i64::from(self.count),
            joined(totals) + open - self.after_close,
            "day {day}: {} residents became {now}, {open} of them after the close: {totals:?}",
            self.count
        );
        (self.count, self.after_close) = (now, open);
        self.unhoused_days += assert_population_page_matches_recount(core);
    }
}

// Residents who stand in a workplace without a job: only on the day their job ended.
fn left_at_work(core: &SimCore) -> Vec<u64> {
    let a = &core.agents;
    (0..a.len())
        .filter(|&i| {
            a.household_id[i] != usize::MAX
                && a.transit[i] == TRANSIT_IN_BUILDING
                && a.activity[i] == ACTIVITY_WORK
                && a.work_building[i] == usize::MAX
                && a.home_building[i] != usize::MAX
        })
        .map(|i| a.handles.handle(i).to_bits())
        .collect()
}

// Everyone who lived there at the start dies, children are born in the homes and move out of them
// grown, and the border refills the free ones. Each day no money appeared or vanished, every newborn
// has an adult in a home of at most six, the member lists are a rebuild's, every resident stands in the
// group of its age, no household is children only and nobody who retired is left at work.
struct Lives {
    money: MoneyCheck,
    left: Vec<u64>,
    came_of_age: u32,
    retired: u32,
    died: u32,
    born: u32,
    arrived: u32,
    departed: u32,
    // A death waits for its resident to be home, a day at most.
    most_waiting: usize,
    departed_cash: f64,
    refused: BirthTotals,
    moves: MoveOutTotals,
    // Homes, vacant homes, households and those of three adults or more, summed over the days.
    homes: [usize; 4],
}

impl Lives {
    fn new(core: &SimCore) -> Self {
        Self {
            money: MoneyCheck::new(core),
            left: left_at_work(core),
            came_of_age: 0,
            retired: 0,
            died: 0,
            born: 0,
            arrived: 0,
            departed: 0,
            most_waiting: 0,
            departed_cash: 0.0,
            refused: BirthTotals::default(),
            moves: MoveOutTotals::default(),
            homes: [0; 4],
        }
    }

    fn day_closed(&mut self, core: &SimCore, record: &GrowthDayRecord) {
        let day = core.time.day_index;
        let (residual, flows) = self.money.advance(core);
        assert!(residual.abs() < 0.5, "day {day}: {residual} appeared");
        self.departed_cash -= flows[MoneyFlow::DepartedHouseholdCash as usize];
        core.agents.assert_household_members_match_rebuild();
        let a = &core.agents;
        for i in 0..a.len() {
            if a.birth_day[i] == NO_BIRTH_DAY {
                continue;
            }
            // Its daily phase of the day that just began is still to come. A town without a university
            // has no child over 18.
            let age = day as i32 - a.birth_day[i];
            let group = match a.age_group[i] {
                AGE_CHILD => 0..=18,
                AGE_ADULT => 18..=65,
                _ => 65..=death_age(a.schedule_seed[i]) + 1,
            };
            assert!(group.contains(&age), "day {day}: {i} aged {age}: {group:?}");
        }
        // Yesterday's newborns, those who arrived at age 0 among them. Their homes' adults are not
        // counted here: a third may have come of age since the birth.
        let newborn = |i: &usize| a.birth_day[*i] == day as i32 - 1 && a.age_group[*i] == AGE_CHILD;
        for i in (0..a.len()).filter(newborn) {
            let household = &core.households.households[a.household_id[i]];
            assert!(household.member_count <= 6, "day {day}: {} members", household.member_count);
            assert!(household.adult_count > 0, "day {day}: a newborn without a parent");
        }
        for h in 0..core.households.households.len() {
            let mut members = a.household_members(h).peekable();
            assert!(members.peek().is_some(), "day {day}: household {h} is empty");
            assert!(members.any(|i| a.age_group[i] != AGE_CHILD), "day {day}: household {h}");
        }
        let now = left_at_work(core);
        assert!(!now.iter().any(|agent| self.left.contains(agent)), "day {day}: left at work");
        self.left = now;
        self.add_counts(core, record);
    }

    fn add_counts(&mut self, core: &SimCore, record: &GrowthDayRecord) {
        let (births, refused) = (&core.households.last_births, &mut self.refused);
        refused.unhoused += births.unhoused;
        refused.third_adult += births.third_adult;
        refused.full += births.full;
        let (asked, moves) = (&core.households.last_move_outs, &mut self.moves);
        moves.asked += asked.asked;
        moves.moved += asked.moved;
        moves.no_job += asked.no_job;
        moves.busy += asked.busy;
        moves.no_home += asked.no_home;
        moves.unaffordable += asked.unaffordable;
        moves.lapsed += asked.lapsed;
        let crowded = (core.households.households.iter()).filter(|h| h.adult_count > 2).count();
        for (sum, now) in self.homes.iter_mut().zip([
            record.vacant_homes as usize + record.households as usize,
            record.vacant_homes as usize,
            record.households as usize,
            crowded,
        ]) {
            *sum += now;
        }
        let totals = &core.households.last_day_totals;
        self.came_of_age += totals.came_of_age;
        self.retired += totals.retired;
        self.died += totals.died;
        self.born += totals.born;
        self.arrived += totals.arrived;
        self.departed += totals.departed;
        self.most_waiting = self.most_waiting.max(core.households.deaths.len());
    }

    fn end(&self, core: &SimCore) {
        let Self { born, refused, arrived, departed, moves, homes, came_of_age, retired, died, .. } = self;
        eprintln!(
            "AGING_TOWN births={born} refused={refused:?} arrived={arrived} departed={departed} moves={moves:?} homes/vacant/households/crowded sums={homes:?} came_of_age={came_of_age} retired={retired} died={died} most_waiting={} departed_cash={:.0} groups={:?}",
            self.most_waiting,
            self.departed_cash,
            residents_by_group(core),
        );
        assert!(*born > 50 && *arrived > 0 && *came_of_age > 0 && *retired > 0 && *died > 50);
        assert!(moves.moved > 20, "{moves:?}");
        assert_eq!(
            moves.asked,
            moves.moved
                + moves.no_job
                + moves.busy
                + moves.no_home
                + moves.unaffordable
                + moves.lapsed
                + core.households.move_outs.len() as u32,
            "every request is answered: {moves:?}"
        );
        assert!(self.departed_cash > 0.0, "a dead last member's money leaves the city");
    }
}

// Every workplace's workers by level are a recount's on every day, nobody works above its schooling,
// and people of every schooling live and work there. Prints what the job searches of each level cost.
struct Jobs {
    catalog: Arc<RuntimeEconomyCatalog>,
    days: u32,
    // The searches' counts and the housing need's walks as the count began.
    searched: [[u64; 3]; 3],
    walked: [u64; 3],
    // Days on which a worker below its schooling stood beside an open job of a higher level it
    // may hold, in a row, and the longest such row.
    below: HashMap<u64, u32>,
    longest: u32,
    // Worker days by schooling and job level.
    tiers: [[u32; 3]; 3],
    // Open jobs of each level, summed over the days' ends, and over the last 30 of them.
    open_days: [u32; 3],
    last_open: [u32; 3],
}

fn need_walks() -> [u64; 3] {
    let work = crate::debug::work::snapshot();
    [Work::PlanningPasses, Work::HousingNeedOffers, Work::HousingNeedBoundHits]
        .map(|counter| work[counter as usize])
}

impl Jobs {
    fn new() -> Self {
        Self {
            catalog: load_runtime_economy_catalog().unwrap(),
            days: 0,
            searched: job_search_work(),
            walked: need_walks(),
            below: HashMap::new(),
            longest: 0,
            tiers: [[0; 3]; 3],
            open_days: [0; 3],
            last_open: [0; 3],
        }
    }

    fn day_closed(&mut self, core: &SimCore) {
        assert_worker_counts_match_assignments(&core.agents, &core.allocator, &core.households);
        let mut open = [0_u32; 3];
        for building in &core.allocator.buildings {
            if let Some(profile) = self.catalog.profile_by_runtime_id(building.economy_profile_runtime_id)
                && building.funded_job_capacity > 0
            {
                let free = building.free_jobs_by_level(profile, building.funded_job_capacity);
                open.iter_mut().zip(free).for_each(|(open, free)| *open += free);
            }
        }
        self.open_days.iter_mut().zip(open).for_each(|(sum, open)| *sum += open);
        if self.days >= DAYS - 30 {
            self.last_open.iter_mut().zip(open).for_each(|(sum, open)| *sum += open);
        }
        self.days += 1;
        let a = &core.agents;
        let mut waiting = HashMap::new();
        for i in (0..a.len()).filter(|&i| a.work_building[i] != usize::MAX) {
            let (job, tier) = (usize::from(a.job_level[i]), usize::from(a.education[i]));
            self.tiers[tier][job] += 1;
            if open[job + 1..=tier].iter().any(|&jobs| jobs > 0) {
                let handle = a.handles.handle(i).to_bits();
                let days = self.below.get(&handle).copied().unwrap_or(0) + 1;
                self.longest = self.longest.max(days);
                waiting.insert(handle, days);
            }
        }
        self.below = waiting;
    }

    fn end(&self) {
        let hours = f64::from(self.days) * 24.0;
        for level in EducationTier::ALL {
            let [keys, visits, commutes] = std::array::from_fn(|kind| {
                (job_search_work()[level as usize][kind] - self.searched[level as usize][kind]) as f64
            });
            eprintln!(
                "MIXED_JOBS {level:?}: {:.2} keys an hour, {:.1} board members and {:.1} commutes a key",
                keys / hours,
                visits / keys.max(1.0),
                commutes / keys.max(1.0)
            );
        }
        let Self { tiers, open_days, longest, last_open, .. } = self;
        eprintln!(
            "MIXED_JOBS worker days by schooling and job level {tiers:?}, open job days by level {open_days:?}, longest row of days below an open job {longest}"
        );
        let walks = need_walks();
        let [passes, offers, bound_hits] = std::array::from_fn(|i| walks[i] - self.walked[i]);
        eprintln!(
            "MIXED_JOBS housing need: {offers} offers in {passes} planning passes, {bound_hits} walks \
             ended at their bound; open jobs by level over the last 30 days {last_open:?}"
        );
        assert!(tiers[1][1] > 0 && tiers[2][2] > 0, "{tiers:?}");
    }
}

// No fetch outlives the day after its death, the graves taken are the burials of the last 25 days less
// those given up, every hearse on the road has its fetch, and no trip lasts two days. Each death is
// one of the day's counts, buried, given up or outside.
#[derive(Default)]
struct Fetches {
    // Burials by day less the given up, and the start of each trip under way.
    graves_of: HashMap<u32, i64>,
    started: HashMap<u64, f64>,
    open: Vec<BodyFetch>,
    trips: u32,
    trip_hours: f64,
    longest: f64,
    buried: i64,
    given_up: i64,
    clock_s: f64,
}

impl Fetches {
    // Runs a frame and follows the fetches over it. Returns whether a day closed in it.
    fn step(&mut self, core: &mut SimCore) -> bool {
        let hour_s = 60.0 * core.time.seconds_per_minute();
        let day = core.time.day_index;
        let lost = core.households.graveyards.outside_not_fetched;
        core.step_frame(FRAME_DT_S);
        self.clock_s += FRAME_DT_S * f64::from(core.time.speed_multiplier);
        let graveyards = &core.households.graveyards;
        let now: Vec<_> = graveyards.yards().iter().flat_map(|yard| yard.fetches()).copied().collect();
        let closed = core.time.day_index != day;
        let lost = if closed {
            graveyards.outside_not_fetched[1] - lost[0] + graveyards.outside_not_fetched[0]
        } else {
            graveyards.outside_not_fetched[0] - lost[0]
        };
        let gone: Vec<_> = (self.open.iter())
            .filter(|old| {
                !now.iter().any(|new| {
                    (new.home, new.who) == (old.home, old.who)
                        && (old.vehicle.is_none() || new.vehicle == old.vehicle)
                })
            })
            .copied()
            .collect();
        assert!(lost == 0 || lost as usize == gone.len(), "a frame gives up or ends, not both");
        for fetch in &gone {
            let start = self.started.remove(&fetch.vehicle.to_bits());
            if lost > 0 {
                self.given_up += 1;
                *self.graves_of.entry(fetch.who.death_day).or_default() -= 1;
            } else {
                let hours = (self.clock_s - start.expect("it was out")) / hour_s;
                self.trips += 1;
                self.trip_hours += hours;
                self.longest = self.longest.max(hours);
            }
        }
        for fetch in now.iter().filter(|fetch| !fetch.vehicle.is_none()) {
            self.started.entry(fetch.vehicle.to_bits()).or_insert(self.clock_s);
        }
        assert_eq!(hearses(core).len(), self.started.len(), "each hearse has its fetch");
        self.open = now;
        closed
    }

    fn day_closed(&mut self, core: &SimCore) {
        let graveyards = &core.households.graveyards;
        let today = core.time.day_index;
        let here = i64::from(core.households.last_day_totals.died - graveyards.outside_full[1]);
        self.buried += here;
        *self.graves_of.entry(today - 1).or_default() += here;
        let open = &self.open;
        assert!(open.iter().all(|fetch| fetch.who.death_day + 1 >= today), "day {today}: {open:?}");
        let used: u32 = graveyards.yards().iter().map(|yard| yard.used()).sum();
        let resting: i64 =
            self.graves_of.iter().filter(|row| row.0 + 25 > today).map(|row| row.1).sum();
        assert_eq!(i64::from(used), resting, "day {today}");
    }

    fn end(&self, core: &SimCore) {
        let Self { trips, longest, buried, given_up, .. } = self;
        eprintln!(
            "HEARSES trips={trips} mean_hours={:.2} longest={longest:.2} buried={buried} given_up={given_up} open={} outside_full={:?}",
            self.trip_hours / f64::from(*trips),
            self.open.len(),
            core.households.graveyards.outside_full,
        );
        assert_eq!(*buried, i64::from(*trips) + given_up + self.open.len() as i64);
        assert!(*trips > 33 && *longest < 48.0);
    }
}

// The ill from day to day (`CIV-04`): nobody is ill for more than five days, the day's counts are the
// changes of those who live there, and who has been ill for a day or more is not at work or school
// nor on the way there. Who died without care is one of the day's dead, within a day of the draw.
#[derive(Default)]
struct Ill {
    days: HashMap<u64, u8>,
    // Who fell ill, who recovered or was drawn to die and who had no bed in the open day, as of the last
    // reading.
    after_close: [u32; 3],
    counts: [u32; 3],
    died_without_care: u32,
    // Elders an illness queued to die who still waited at a frame's end, by when, and those of the open
    // day; the hours they waited.
    drawn: HashMap<u64, f64>,
    drawn_today: u32,
    wait_hours: f64,
    longest_wait: f64,
    // The ill and the residents, summed over the days' ends.
    ill_days: [usize; 2],
}

impl Ill {
    // Follows the queue of deaths over the frame that ended at `hours`.
    fn step(&mut self, core: &SimCore, hours: f64) {
        let (a, queue) = (&core.agents, &core.households.deaths);
        for &handle in queue {
            if let Some(i) = a.resolve_agent(handle)
                && (core.time.day_index as i32 - a.birth_day[i]) < death_age(a.schedule_seed[i])
                && !self.drawn.contains_key(&handle.to_bits())
            {
                self.drawn.insert(handle.to_bits(), hours);
                self.drawn_today += 1;
            }
        }
        let (waits, longest) = (&mut self.wait_hours, &mut self.longest_wait);
        self.drawn.retain(|person, since| {
            let waiting = queue.iter().any(|handle| handle.to_bits() == *person);
            if !waiting {
                *waits += hours - *since;
                *longest = longest.max(hours - *since);
            }
            waiting
        });
    }

    fn day_closed(&mut self, core: &SimCore) {
        let (a, day) = (&core.agents, core.time.day_index);
        let mut now = HashMap::new();
        for i in (0..a.len()).filter(|&i| a.birth_day[i] != NO_BIRTH_DAY) {
            let ill = a.ill_day(i);
            assert!(ill <= 5, "day {day}: {i} is ill for {ill} days");
            now.insert(a.handles.handle(i).to_bits(), ill);
            let home = a.home_building[i];
            if ill < 2 || home == usize::MAX {
                continue;
            }
            let place = if a.transit[i] == TRANSIT_IN_BUILDING {
                a.current_building[i]
            } else {
                a.target_building[i]
            };
            let day_place = [ACTIVITY_WORK, ACTIVITY_SCHOOL].contains(&a.activity[i]);
            assert!(
                !day_place && (place == home || a.activity[i] == ACTIVITY_SHOPPING || place == usize::MAX),
                "day {day}: {i}, ill for {ill} days, is at or on its way to {place}, activity {}, home {home}",
                a.activity[i]
            );
        }
        let [totals, open] = [&core.households.last_day_totals, &core.households.day_totals]
            .map(|totals| [totals.fell_ill, totals.recovered, totals.ill_without_bed]);
        // Without a hospital the city hears of its ill from a hundred on.
        let heard = if totals[2] < 100 { 0 } else { totals[2] };
        assert_eq!(core.households.care_warnings(), [heard, 0], "day {day}");
        let died = core.households.last_day_totals.died_without_care;
        assert!(died <= core.households.last_day_totals.died, "day {day}: {died} without care");
        self.died_without_care += died;
        let mut seen = [0_u32; 3];
        for (person, &ill) in &now {
            let before = self.days.get(person).copied().unwrap_or(0);
            seen[0] += u32::from(ill > 0 && (before == 0 || ill < before));
            seen[1] += u32::from(ill < before);
            // The town has no hospital: every day of an illness after the first is without a bed.
            seen[2] += u32::from(before > 0);
        }
        // Who left or died may have fallen ill or recovered on its last day.
        let gone = self.days.keys().filter(|person| !now.contains_key(person)).count() as u32;
        for kind in 0..3 {
            // An illness ends in the count of who recovered or in the queue of deaths.
            let drawn = if kind == 1 { std::mem::take(&mut self.drawn_today) } else { 0 };
            let counted = totals[kind] + open[kind] - self.after_close[kind] + drawn;
            assert!(
                (seen[kind]..=seen[kind] + gone).contains(&counted),
                "day {day}: {counted} of kind {kind} counted, {} seen, {gone} gone",
                seen[kind]
            );
            self.counts[kind] += counted;
        }
        self.ill_days[0] += now.values().filter(|&&ill| ill > 0).count();
        self.ill_days[1] += now.len();
        (self.days, self.after_close) = (now, open);
    }

    fn end(&self) {
        let [fell_ill, recovered, _] = self.counts;
        let percent = 100.0 * self.ill_days[0] as f64 / self.ill_days[1] as f64;
        let Self { died_without_care: died, longest_wait: longest, .. } = self;
        eprintln!(
            "ILL fell_ill={fell_ill} ended={recovered} at once {percent:.1} %, died without care {died} in {} resident days, waited {:.2} h in the mean and {longest:.2} h at most",
            self.ill_days[1],
            self.wait_hours / f64::from(*died)
        );
        assert!(recovered > 50 && fell_ill >= recovered);
        assert!(*died > 0 && *longest < 24.0);
    }
}

// The hearses are followed frame by frame from the founding, the lives and the jobs day by day once
// the town is busy with homes and businesses.
#[test]
fn a_town_lives_a_hundred_days_and_its_books_stay_whole() {
    let mut town = with_yards(town_on(TestEconomy::WholeTown), "graves:cemetery");
    let mut residents = Residents::new(&town.core);
    let mut fetches = Fetches::default();
    let mut ill = Ill::default();
    let mut counted: Option<(Lives, Jobs)> = None;
    let mut freight = false;
    for day in 1..=RUN_IN_DAYS + DAYS {
        loop {
            let closed = fetches.step(&mut town.core);
            let hour_s = 60.0 * town.core.time.seconds_per_minute();
            ill.step(&town.core, fetches.clock_s / hour_s);
            if closed {
                break;
            }
        }
        let record = town.record();
        let core = &town.core;
        fetches.day_closed(core);
        residents.day_closed(core);
        ill.day_closed(core);
        freight |= core.logistics.shipments.iter().any(|shipment| shipment.status.reserves_cargo());
        if let Some((lives, jobs)) = &mut counted {
            lives.day_closed(core, &record);
            jobs.day_closed(core);
        } else if day == RUN_IN_DAYS {
            assert!(core.allocator.buildings.len() > 10 && core.households.households.len() > 10);
            counted = Some((Lives::new(core), Jobs::new()));
        }
    }
    eprintln!("HUNDRED_DAYS unhoused_days={} last={:?}", residents.unhoused_days, town.record());
    let (lives, jobs) = counted.expect("the town ran in");
    lives.end(&town.core);
    jobs.end();
    fetches.end(&town.core);
    ill.end();
    assert!(freight, "no freight was on the road at any day's end");
}

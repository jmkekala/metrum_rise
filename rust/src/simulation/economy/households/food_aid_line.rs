// SPDX-License-Identifier: GPL-3.0-or-later

//! The lines in front of the churches that hand out food aid (`ECON-62`,
//! `docs/economy.md#food-aid-econ-62`): who waits, who is on the way, and when the next family is
//! served. A family is served every hour's share of its church's workers, so with 5 workers one a
//! game minute. One trip event a church (`AidServe`) serves its line and exists only while
//! somebody waits; the people in line cost nothing until their turn.

use super::data::Household;
use super::food_aid::{FIRST_DEPARTURE_MINUTE, HouseholdFoodAid};
use super::replenishment::slot_minute;
use crate::simulation::core::handles::{Handle, HandleTable};
use crate::simulation::core::scheduler::{SLOTS_PER_DAY, SLOTS_PER_HOUR, SLOTS_PER_MINUTE};
use crate::simulation::core::wait_line::WaitLine;
use crate::simulation::economy::definitions::FoodAidProfile;
use std::collections::HashMap;

/// One church's line and its clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AidLine {
    /// The church's building index.
    pub(crate) church: usize,
    // The families it still has to serve: those in line and those whose shopper is on its way,
    // from the reservation of the basket on. Counted again at a load.
    bound: u32,
    /// The families in line. Saved.
    pub(crate) line: WaitLine<Handle<Household>>,
    /// The slot from which it can serve again. Saved.
    pub(crate) free_from: u64,
    /// What the whole slots up to `free_from` leave of the serving interval, in slots over the
    /// families an hour, so that an hour serves its full number. Saved.
    pub(crate) carry: u32,
    /// Whether its event is pending: always while somebody waits, and after the last one left
    /// without being served until it fires. Saved.
    pub(crate) armed: bool,
}

// The slot from which a shopper who joined at `joined` may be served: the opening for one who
// came before it, else at once. Whoever arrives between midnight and the day's first departure
// was sent the day before and is served as it comes: it left in time to arrive before closing by
// the estimate, and its leg times out at most ten hours after that. Never falls as `joined` grows.
fn served_from(joined: u64, aid: &FoodAidProfile) -> u64 {
    if (FIRST_DEPARTURE_MINUTE..aid.open_minute).contains(&slot_minute(joined)) {
        joined - joined % SLOTS_PER_DAY + u64::from(aid.open_minute) * SLOTS_PER_MINUTE
    } else {
        joined
    }
}

impl AidLine {
    /// The slot at which the head is served at a church with the hours of `aid`; `None` with
    /// nobody in line. O(1).
    pub(super) fn next_turn(&self, aid: &FoodAidProfile) -> Option<u64> {
        let (_, joined) = self.line.head()?;
        Some(self.free_from.max(served_from(joined, aid)))
    }

    /// Books the turn taken at `turn` ([`Self::next_turn`]) at a church that serves `an_hour`
    /// families an hour: the next one comes an hour's share later. O(1).
    pub(super) fn take_turn(&mut self, turn: u64, an_hour: u32) {
        // After a pause the clock starts anew.
        let carry = if turn == self.free_from { self.carry } else { 0 };
        let parts = SLOTS_PER_HOUR as u32 + carry;
        self.free_from = turn + u64::from(parts / an_hour);
        self.carry = parts % an_hour;
    }

    /// The slot of the last turn taken and the slots until the next may come, at a church that
    /// served `an_hour` families an hour then: [`Self::take_turn`] read backwards. O(1).
    pub(super) fn last_turn(&self, an_hour: u32) -> (u64, u64) {
        let parts = (SLOTS_PER_HOUR as u32).saturating_sub(self.carry);
        let interval = u64::from(parts.div_ceil(an_hour));
        (self.free_from.saturating_sub(interval), interval)
    }
}

/// Every church's line. A church has one from the first family sent to it until it is removed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AidLines {
    // In building index order.
    lines: Vec<AidLine>,
}

impl AidLines {
    fn at(&self, church: usize) -> Result<usize, usize> {
        self.lines.binary_search_by_key(&church, |line| line.church)
    }

    /// The line of `church`; `None` while nobody was sent there. O(log churches).
    pub(crate) fn get(&self, church: usize) -> Option<&AidLine> {
        self.at(church).ok().map(|at| &self.lines[at])
    }

    /// The line of `church`, an empty one while nobody was sent there. O(log churches), and
    /// O(churches) for a new one.
    pub(super) fn entry(&mut self, church: usize) -> &mut AidLine {
        let at = self.at(church).unwrap_or_else(|at| {
            self.lines.insert(at, AidLine { church, ..Default::default() });
            at
        });
        &mut self.lines[at]
    }

    /// The churches with somebody in line or on the way there, in building index order.
    /// O(churches).
    pub(crate) fn sought(&self) -> impl Iterator<Item = &AidLine> {
        self.lines.iter().filter(|line| line.bound > 0)
    }

    /// Families in line at `church` and on their way there. O(log churches).
    pub(crate) fn bound(&self, church: usize) -> u32 {
        self.get(church).map_or(0, |line| line.bound)
    }

    /// Puts the saved line of `church` in, before [`Self::settle`]. O(churches).
    pub(crate) fn restore(
        &mut self,
        church: usize,
        line: WaitLine<Handle<Household>>,
        free_from: u64,
        carry: u32,
        armed: bool,
    ) {
        *self.entry(church) = AidLine { church, bound: 0, line, free_from, carry, armed };
    }

    /// The lines in building index order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &AidLine> {
        self.lines.iter()
    }

    /// Another family's shopper is sent to `church`. O(log churches).
    pub(super) fn send(&mut self, church: usize) {
        self.entry(church).bound += 1;
    }

    /// Ends the way of `family`, whose record is `aid`, to its church, if it has one: served,
    /// called back or gone. Out of the line, those behind it move up. O(log churches), and
    /// O(line) for one still in line.
    pub(super) fn leave(&mut self, family: Handle<Household>, aid: &mut HouseholdFoodAid) {
        let church = std::mem::replace(&mut aid.church, usize::MAX);
        let in_line = std::mem::take(&mut aid.in_line);
        if church != usize::MAX
            && let Ok(at) = self.at(church)
        {
            let line = &mut self.lines[at];
            line.bound -= 1;
            if in_line {
                line.line.leave(family);
            }
        }
    }

    /// Drops the line of `church`, which is being removed; its families' records are the
    /// caller's to clear. O(churches).
    pub(super) fn remove(&mut self, church: usize) {
        self.lines.retain(|line| line.church != church);
    }

    /// Follows the building indices of `mapping`, old to new. O(churches), sorted again only when
    /// one moved.
    pub(super) fn remap(&mut self, mapping: &HashMap<usize, usize>) {
        let mut moved = false;
        for line in &mut self.lines {
            if let Some(&new) = mapping.get(&line.church) {
                line.church = new;
                moved = true;
            }
        }
        if moved {
            self.lines.sort_unstable_by_key(|line| line.church);
        }
    }

    /// Puts back the line of a church an undo brings back. Its event went with the old handle:
    /// the next check of a family in line arms it again. O(churches).
    pub(super) fn put_back(&mut self, line: AidLine) {
        let church = line.church;
        *self.entry(church) = AidLine { armed: false, ..line };
    }

    /// Makes the lines and `households` agree after either was put back, by a load or an undo:
    /// each line keeps the families that say they stand in it, one that is in no line is on its
    /// way and joins again where it stands, and those bound for each church are counted.
    /// O(households + lines).
    pub(crate) fn settle(&mut self, households: &mut [Household], handles: &HandleTable<Household>) {
        for line in &mut self.lines {
            line.bound = 0;
            let church = line.church;
            line.line.retain(|family| {
                handles.resolve(family).is_some_and(|hid| {
                    let aid = &households[hid].food_aid;
                    aid.in_line && aid.church == church
                })
            });
        }
        for household in households.iter_mut() {
            household.food_aid.in_line = false;
            if household.food_aid.church != usize::MAX {
                self.send(household.food_aid.church);
            }
        }
        for (family, _) in self.lines.iter().flat_map(|line| line.line.iter()) {
            if let Some(hid) = handles.resolve(family) {
                households[hid].food_aid.in_line = true;
            }
        }
    }

    /// Asserts what [`Self::settle`] would make true, and that a line has its event.
    #[cfg(test)]
    pub(crate) fn assert_settled(&self, households: &[Household], handles: &HandleTable<Household>) {
        let mut households = households.to_vec();
        let in_line: Vec<_> = households.iter().map(|h| h.food_aid.in_line).collect();
        let mut settled = self.clone();
        settled.settle(&mut households, handles);
        assert_eq!(self, &settled);
        assert_eq!(in_line, households.iter().map(|h| h.food_aid.in_line).collect::<Vec<_>>());
        assert!(self.lines.iter().all(|line| line.armed || line.line.len() == 0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AID: FoodAidProfile =
        FoodAidProfile { serves_per_worker_hour: 12, open_minute: 540, close_minute: 960 };

    fn slot(day: u64, minute: u64) -> u64 {
        day * SLOTS_PER_DAY + minute * SLOTS_PER_MINUTE
    }

    // Serves a full line from `start`; the turns.
    fn turns(line: &mut AidLine, workers: impl Fn(u64) -> u32, count: usize) -> Vec<u64> {
        (0..count)
            .map(|_| {
                let turn = line.next_turn(&AID).expect("somebody waits");
                line.line.serve();
                let an_hour = AID.serves_per_hour(workers(turn));
                line.take_turn(turn, an_hour);
                assert_eq!(line.last_turn(an_hour), (turn, line.free_from - turn));
                turn
            })
            .collect()
    }

    fn waiting(joined: u64, count: usize) -> AidLine {
        let mut line = AidLine::default();
        (0..count).for_each(|i| line.line.join(Handle::from_parts(i as u32, 0), joined));
        line
    }

    #[test]
    fn an_hour_serves_twelve_families_a_worker() {
        for workers in 1..=7 {
            // They wait since seven and are served from the opening on.
            let served = turns(&mut waiting(slot(3, 420), 400), |_| workers, 400);
            assert_eq!(served[0], slot(3, 540));
            for hour in 0..4 {
                let of_hour = served.iter()
                    .filter(|&&turn| (turn - served[0]) / SLOTS_PER_HOUR == hour);
                assert_eq!(of_hour.count(), 12 * workers as usize, "{workers} workers, hour {hour}");
            }
            let interval = SLOTS_PER_HOUR / u64::from(12 * workers);
            assert!(served.windows(2).all(|two| (0..=1).contains(&(two[1] - two[0] - interval))));
        }
        // A worker less in the second hour changes the speed from the next turn on.
        let start = slot(3, 540);
        let served = turns(
            &mut waiting(start, 200),
            |turn| if turn < start + SLOTS_PER_HOUR { 5 } else { 1 },
            100,
        );
        assert_eq!(served[61] - served[60], 5 * SLOTS_PER_MINUTE);
        assert_eq!(served[60] - served[59], SLOTS_PER_MINUTE);
    }

    #[test]
    fn who_comes_before_the_doors_open_waits_and_who_comes_after_midnight_does_not() {
        for (joined, served) in [(359, 359), (360, 540), (539, 540), (540, 540), (1_000, 1_000)] {
            let line = waiting(slot(2, joined), 1);
            assert_eq!(line.next_turn(&AID), Some(slot(2, served)), "joined at {joined}");
        }
        // A pause leaves nothing owed: the next one to come is served at once.
        let mut line = waiting(slot(2, 600), 1);
        turns(&mut line, |_| 7, 1);
        line.line.join(Handle::from_parts(9, 0), slot(2, 600) + 1);
        assert_eq!(line.next_turn(&AID), Some(line.free_from));
        turns(&mut line, |_| 7, 1);
        line.line.join(Handle::from_parts(9, 0), slot(2, 700));
        assert_eq!(turns(&mut line, |_| 7, 1), [slot(2, 700)]);
    }
}

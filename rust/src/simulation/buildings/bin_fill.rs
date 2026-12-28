// SPDX-License-Identifier: GPL-3.0-or-later

//! How full each building's garbage bins are (`docs/vehicles.md` "Garbage collection"): what the
//! people of a building throw away goes into its bins and stays until a truck empties them.
//!
//! A [`BinStore`] belongs to one building as it was built; a building without one has empty bins.

use super::bins::{BinKind, Household, bins_of};
use crate::simulation::parcels::hash::mix;

/// Litres somebody throws away in a day: a resident's mixed and food waste, and a worker's mixed.
pub const RESIDENT_MIXED_L: f32 = 20.0;
/// A resident's food waste, only where there is a brown bin.
pub const RESIDENT_FOOD_L: f32 = 5.0;
/// A worker's, at work.
pub const WORKER_MIXED_L: f32 = 30.0;
/// The most beside and in a bin, in bins of its size.
const MOST_FULL: f32 = 3.0;
/// Sacks stand beside a bin from the first third over its size, one for each, three at most.
const SACKS_PER_BIN: f32 = 3.0;
const MOST_SACKS: f32 = 3.0;

/// The centre on the ground, direction of the mouth and fraction spilled at impact.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Fall {
    /// The minute it fell.
    pub since: u32,
    /// Centre on the ground, world metres.
    pub at: [f32; 3],
    /// Direction its mouth points, radians.
    pub yaw: f32,
    /// Share of the bin's volume that came out, 0 to 1.
    pub fraction: f32,
}

impl Fall {
    /// Whether enough came out to lie on the ground as litter.
    pub fn spilled(self) -> bool {
        self.fraction >= 0.1
    }
}

/// One bin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilledBin {
    /// The bin's size and lid.
    pub kind: BinKind,
    /// What is in and beside it.
    pub litres: f32,
    /// The minute it was last emptied, or came there, and since when it is full.
    pub(crate) emptied: u32,
    /// The minute it became full; before that, when it was last emptied.
    pub full_since: u32,
    /// How it lies, while it is knocked over.
    pub fall: Option<Fall>,
}

impl FilledBin {
    fn new(kind: BinKind, now: u32) -> Self {
        Self { kind, litres: 0.0, emptied: now, full_since: now, fall: None }
    }

    /// Whether it holds all it can.
    pub fn is_full(&self) -> bool {
        self.litres >= self.kind.litres()
    }

    /// Whether it lies with garbage beside it.
    pub fn spilled(&self) -> bool {
        self.fall.is_some_and(Fall::spilled)
    }

    /// Whether a helper or a truck can empty it: it is full, or its garbage lies beside it.
    pub fn is_ready(&self) -> bool {
        self.is_full() || self.spilled()
    }

    /// Spills precede ordinary pickups, then oldest first within either group.
    pub fn pickup(&self, now: u32, wait: u32) -> Option<(bool, u32)> {
        if let Some(fall) = self.fall.filter(|f| f.spilled()) {
            return (now.saturating_sub(fall.since) >= 60).then_some((false, fall.since));
        }
        (self.is_full() && now.saturating_sub(self.full_since) >= wait)
            .then_some((true, self.full_since))
    }

    /// The sacks beside it, 0 to 3.
    pub fn sacks(&self) -> u32 {
        let over = self.litres / self.kind.litres() - 1.0;
        (over * SACKS_PER_BIN).clamp(0.0, MOST_SACKS) as u32
    }

    /// Whether sacks have to lie beside it, and it has been full for `days`.
    pub fn is_left(&self, days: u32, now: u32) -> bool {
        self.sacks() > 0 && now.saturating_sub(self.full_since) >= days * 1_440
    }

    /// What it fills of a truck, in small bins, its sacks counted.
    pub fn load(&self) -> u32 {
        let size = if self.kind.is_big() { 4.0 } else { 1.0 };
        (self.litres / self.kind.litres() * size).round().max(size) as u32
    }

    fn add(&mut self, litres: f32, now: u32) {
        let was_full = self.is_full();
        self.litres = (self.litres + litres).min(self.kind.litres() * MOST_FULL);
        if !was_full && self.is_full() {
            self.full_since = now;
        }
    }

    fn empty(&mut self, now: u32) {
        *self = Self::new(self.kind, now);
    }
}

/// The bins of one building, in the order of [`bins_of`], without the shed.
#[derive(Clone, Debug, PartialEq)]
pub struct BinStore {
    /// One entry a bin, full or not.
    pub bins: Vec<FilledBin>,
    /// Who they were chosen for.
    pub(crate) who: Household,
}

impl BinStore {
    /// Empty bins for `who` in the building of `key`.
    pub fn new(who: Household, key: u64, now: u32) -> Self {
        let bins = bins_of(who, key).into_iter().map(|kind| FilledBin::new(kind, now)).collect();
        Self { bins, who }
    }

    /// The building became one for `who`: other bins when it was another's before.
    pub fn belong_to(&mut self, who: Household, key: u64, now: u32) {
        if std::mem::replace(&mut self.who, who) != who {
            self.fit(&bins_of(who, key), now);
        }
    }

    /// Only the bins of `kinds` stand there. The garbage of one that goes is shared among those
    /// of its kind of waste that stay. O(bins²), without allocating when nothing changes.
    pub fn fit(&mut self, kinds: &[BinKind], now: u32) {
        if self.bins.iter().map(|bin| bin.kind).eq(kinds.iter().copied()) {
            return;
        }
        let before = std::mem::take(&mut self.bins);
        self.bins = (kinds.iter().enumerate())
            .map(|(k, &kind)| match before.get(k) {
                Some(bin) if bin.kind == kind => *bin,
                _ => FilledBin::new(kind, now),
            })
            .collect();
        for (k, bin) in before.iter().enumerate() {
            if kinds.get(k) != Some(&bin.kind) {
                self.share(bin.litres, bin.kind == BinKind::SmallBrown, now);
            }
        }
    }

    /// A day's garbage of so many people.
    pub fn throw_away(&mut self, residents: u32, workers: u32, now: u32) {
        let (residents, workers) = (residents as f32, workers as f32);
        self.share(residents * RESIDENT_MIXED_L + workers * WORKER_MIXED_L, false, now);
        self.share(residents * RESIDENT_FOOD_L, true, now);
    }

    // Into the bins for food or for mixed waste, by their size; gone where there is none.
    fn share(&mut self, litres: f32, food: bool, now: u32) {
        if litres <= 0.0 {
            return;
        }
        let is_it = |bin: &FilledBin| (bin.kind == BinKind::SmallBrown) == food;
        let room: f32 = self.bins.iter().filter(|bin| is_it(bin)).map(|bin| bin.kind.litres()).sum();
        for bin in self.bins.iter_mut().filter(|bin| is_it(bin)) {
            bin.add(litres * bin.kind.litres() / room, now);
        }
    }

    /// As full as bins of a city that ran without this: each by chance from empty to nearly full,
    /// and emptied as long ago as `residents` and `workers` need for it. Empty where nobody is.
    pub fn fill_by_chance(&mut self, key: u64, residents: u32, workers: u32, now: u32) {
        let mut day = self.clone();
        day.bins.iter_mut().for_each(|bin| bin.empty(now));
        day.throw_away(residents, workers, now);
        for (k, (bin, day)) in self.bins.iter_mut().zip(&day.bins).enumerate() {
            if day.litres > 0.0 {
                let share = (mix(key ^ (0x100 + k as u64)) % 1000) as f32 / 1000.0;
                bin.litres = share * bin.kind.litres();
                bin.emptied = now.saturating_sub((bin.litres / day.litres * 1_440.0) as u32);
            }
        }
    }

    /// Empties bin `k`.
    pub fn empty(&mut self, k: usize, now: u32) {
        if let Some(bin) = self.bins.get_mut(k) {
            bin.empty(now);
        }
    }

    /// Whole days since the bin with sacks beside it that waits longest was emptied, or `None`
    /// without one.
    pub fn days_overfull(&self, now: u32) -> Option<u32> {
        (self.bins.iter())
            .filter(|bin| bin.sacks() > 0)
            .map(|bin| now.saturating_sub(bin.emptied) / 1_440)
            .max()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u32 = 1_440;

    // The key of a building for `who` with these bins.
    fn store(who: Household, kinds: &[BinKind]) -> BinStore {
        let key = (0..99).find(|&key| bins_of(who, key) == kinds).unwrap();
        BinStore::new(who, key, 0)
    }

    #[test]
    fn people_fill_the_bins_and_nobody_none() {
        use BinKind::{SmallBrown, SmallGreen};
        let mut three = store(Household::House, &[SmallGreen, SmallBrown]);
        let (mut one, mut nobody) = (three.clone(), three.clone());
        for day in 1..=4 {
            assert!(!three.bins[0].is_full(), "day {day}");
            three.throw_away(3, 0, day * DAY);
            one.throw_away(1, 0, day * DAY);
            nobody.throw_away(0, 0, day * DAY);
        }
        // Three people fill 240 litres in four days, and their food waste a quarter of that.
        assert!(three.bins[0].is_full() && three.bins[0].full_since == 4 * DAY);
        assert_eq!((three.bins[1].litres, one.bins[0].litres), (60.0, 80.0));
        assert!(nobody.bins.iter().all(|bin| bin.litres == 0.0));
    }

    #[test]
    fn what_nobody_takes_stays_and_piles_up_to_three_bins() {
        let mut house = store(Household::House, &[BinKind::SmallGreen]);
        let mut sacks = Vec::new();
        for day in 1..=30 {
            house.throw_away(3, 0, day * DAY);
            sacks.push(house.bins[0].sacks());
        }
        assert!(sacks.is_sorted() && sacks[3] == 0 && sacks[6] == 2 && sacks[29] == 3, "{sacks:?}");
        assert_eq!((house.bins[0].litres, house.bins[0].load()), (720.0, 3));
        assert_eq!(house.bins[0].full_since, 4 * DAY);
        assert_eq!(house.days_overfull(30 * DAY), Some(30));
    }

    #[test]
    fn emptying_one_bin_leaves_its_neighbour() {
        let mut shop = store(Household::Business, &[BinKind::BigGreen; 2]);
        shop.throw_away(0, 50, DAY);
        assert_eq!(shop.bins[0].litres, 750.0);
        shop.empty(0, DAY + 5);
        assert_eq!((shop.bins[0].litres, shop.bins[0].emptied), (0.0, DAY + 5));
        assert!(shop.bins[1].is_full() && shop.bins[1].load() == 5 && shop.bins[1].emptied == 0);
    }

    #[test]
    fn bins_without_room_leave_their_garbage_to_the_others() {
        use BinKind::{BigGreen, SmallBrown};
        let mut row = store(Household::Row, &[BigGreen, BigGreen, SmallBrown]);
        row.throw_away(20, 0, DAY);
        row.fit(&[BigGreen], DAY);
        assert_eq!((row.bins.len(), row.bins[0].litres), (1, 400.0));
        row.fit(&[], DAY);
        row.throw_away(20, 0, 2 * DAY);
        assert!(row.bins.is_empty() && row.days_overfull(9 * DAY).is_none());
    }

    #[test]
    fn a_city_that_ran_without_starts_with_no_street_alike() {
        let shares: Vec<f32> = (0..50)
            .map(|key| {
                let mut house = BinStore::new(Household::House, key, 0);
                house.fill_by_chance(key, 2, 0, 20 * DAY);
                let bin = house.bins[0];
                assert!(!bin.is_full() && bin.emptied >= 14 * DAY);
                bin.litres / bin.kind.litres()
            })
            .collect();
        assert!(shares.iter().any(|&s| s < 0.2) && shares.iter().any(|&s| s > 0.8));
        let mut empty = BinStore::new(Household::House, 3, 0);
        empty.fill_by_chance(3, 0, 0, 20 * DAY);
        assert_eq!(empty.bins[0].litres, 0.0);
    }
}

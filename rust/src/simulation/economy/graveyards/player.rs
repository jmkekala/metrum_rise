// SPDX-License-Identifier: GPL-3.0-or-later

//! The player's hearse (`docs/vehicles.md` "The hearse"): the player fetches a body the
//! cemeteries' own hearses would, and it is buried in the grave it took at the death.
//!
//! While the player drives a hearse, or is told of the dead on the city's phone, each cemetery's own
//! hearses leave its latest waiting body of the day for them until the day ends, as they set out at the death and there would hardly ever be one.
//! The body the player has is off its yard's list, so no hearse sets out for it and it does not run out of
//! time; it goes back among those waiting when the job is given up. A save has it waiting.

use super::{Fetch, Graveyards, Yard, mark};
use crate::simulation::buildings::allocator::Building;
use crate::simulation::core::handles::Handle;

/// Why the cemeteries leave a body for the player.
#[derive(Clone, Copy, Debug)]
pub(crate) enum LeftBecause {
    /// They drive a hearse.
    Drives,
    /// The city's phone tells them of the dead.
    IsTold,
}

impl Yard {
    // Whether the waiting fetch at `at` is the player's to take, one left on the day `left_from`.
    pub(super) fn leaves_for_player(&self, at: usize, left_from: Option<u32>) -> bool {
        at + 1 == self.fetches.len() && Some(self.fetches[at].death_day) == left_from
    }

    // Where a body that died on `death_day` waits: behind those with a hearse out and those who
    // died before. O(open fetches).
    fn place_in_line(&self, death_day: u32) -> usize {
        let ahead = |fetch: &&Fetch| !fetch.hearse.is_none() || fetch.death_day <= death_day;
        self.fetches.iter().take_while(ahead).count()
    }

    /// The open fetches as a save holds them: the player's waits again. O(open fetches).
    pub(crate) fn fetches_to_save(&self) -> Vec<Fetch> {
        let mut fetches = self.fetches.clone();
        if let Some(carried) = self.carried {
            fetches.insert(self.place_in_line(carried.death_day), carried);
        }
        fetches
    }
}

impl Graveyards {
    /// Whether a body is left for the player for this reason from now on, `day` being today; one is
    /// as long as either holds. Who drives no hearse any longer gives theirs back. The caller then
    /// sends the hearses at home ([`Self::send_hearses`]). O(yards).
    pub(crate) fn leave_for_player(&mut self, why: LeftBecause, on: bool, day: u32) {
        self.left_because[why as usize] = on;
        self.left_from = self.left_because.contains(&true).then_some(day);
        if matches!(why, LeftBecause::Drives) && !on {
            self.give_back();
        }
    }

    /// The bodies no hearse is out for, each with its cemetery. O(open fetches).
    pub(crate) fn waiting(&self) -> impl Iterator<Item = (usize, &Fetch)> {
        self.yards.iter().flat_map(|yard| {
            let waits = yard.fetches.iter().skip_while(|fetch| !fetch.hearse.is_none());
            waits.map(|fetch| (yard.building, fetch))
        })
    }

    /// Gives the player the oldest body that waits at `home` for `cemetery`; whether there is
    /// one and they have no other. O(yards + open fetches).
    pub(crate) fn take(&mut self, cemetery: Handle<Building>, home: Handle<Building>) -> bool {
        if self.yards.iter().any(|yard| yard.carried.is_some()) {
            return false;
        }
        let Some(yard) = self.yards.iter_mut().find(|yard| yard.handle == cemetery) else {
            return false;
        };
        let waits = |fetch: &Fetch| fetch.hearse.is_none() && fetch.home == home;
        let Some(at) = yard.fetches.iter().position(waits) else {
            return false;
        };
        yard.carried = Some(yard.fetches.remove(at));
        true
    }

    /// The player gives the job up: their body waits again, if they have one. O(yards + open
    /// fetches).
    pub(crate) fn give_back(&mut self) {
        for yard in &mut self.yards {
            if let Some(carried) = yard.carried.take() {
                yard.fetches.insert(yard.place_in_line(carried.death_day), carried);
            }
        }
    }

    /// The player's body is in its grave; whether they had one. O(yards).
    pub(crate) fn bury_carried(&mut self) -> bool {
        let Some(yard) = self.yards.iter_mut().find(|yard| yard.carried.is_some()) else {
            return false;
        };
        yard.carried = None;
        mark(&mut self.changed, yard.handle);
        true
    }
}

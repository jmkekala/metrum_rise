// SPDX-License-Identifier: GPL-3.0-or-later

//! The player's hearse (`docs/vehicles.md` "The hearse"): the player fetches a body the
//! cemeteries' own hearses would, and it is buried in the grave it took at the death.
//!
//! While the player drives a hearse, or is told of the dead on the city's phone, each cemetery's own
//! hearses leave its latest waiting body of the day for them until the day ends, as they set out at the death and there would hardly ever be one.
//! The body the player has is off its yard's list, so no hearse sets out for it and it does not run out of
//! time; it goes back among those waiting when the job is given up. A save has it waiting.

use super::{BodyFetch, Graveyards, Yard, mark};
use crate::simulation::buildings::allocator::Building;
use crate::simulation::core::handles::Handle;

/// Why the cemeteries leave a body for the player.
#[derive(Clone, Copy, Debug)]
pub enum LeftBecause {
    /// They drive a hearse.
    Drives,
    /// The city's phone tells them of the dead.
    IsTold,
}

impl Yard {
    // How many of the last fetches are the player's to take while they wait: the latest, if its
    // death was on the day `left_from`. O(1).
    pub(super) fn left_for_player(&self, left_from: Option<u32>) -> usize {
        let latest = self.fetches.open.last().map(|fetch| fetch.who.death_day);
        usize::from(latest.is_some() && latest == left_from)
    }

    // Where the body of `carried` waits: behind those with a hearse out and those who died before.
    // O(open fetches).
    fn place_in_line(&self, carried: &BodyFetch) -> usize {
        let death_day = carried.who.death_day;
        let ahead = |fetch: &&BodyFetch| !fetch.vehicle.is_none() || fetch.who.death_day <= death_day;
        self.fetches.open.iter().take_while(ahead).count()
    }

    /// The open fetches as a save holds them: the player's waits again. O(open fetches).
    pub fn fetches_to_save(&self) -> Vec<BodyFetch> {
        let mut fetches = self.fetches.open.clone();
        if let Some(carried) = self.carried {
            fetches.insert(self.place_in_line(&carried), carried);
        }
        fetches
    }
}

impl Graveyards {
    /// Whether a body is left for the player for this reason from now on, `day` being today; one is
    /// as long as either holds. Who drives no hearse any longer gives theirs back. The caller then
    /// sends the hearses at home ([`Self::send_hearses`]). O(yards).
    pub fn leave_for_player(&mut self, why: LeftBecause, on: bool, day: u32) {
        self.left_because[why as usize] = on;
        self.left_from = self.left_because.contains(&true).then_some(day);
        if matches!(why, LeftBecause::Drives) && !on {
            self.give_back();
        }
    }

    /// The bodies no hearse is out for, each with its cemetery. O(open fetches).
    pub fn waiting(&self) -> impl Iterator<Item = (usize, &BodyFetch)> {
        self.yards.iter().flat_map(|yard| {
            let waits = yard.fetches.open.iter().skip_while(|fetch| !fetch.vehicle.is_none());
            waits.map(|fetch| (yard.building, fetch))
        })
    }

    /// Gives the player the oldest body that waits at `home` for `cemetery`; whether there is
    /// one and they have no other. O(yards + open fetches).
    pub fn take(&mut self, cemetery: Handle<Building>, home: Handle<Building>) -> bool {
        if self.yards.iter().any(|yard| yard.carried.is_some()) {
            return false;
        }
        let Some(yard) = self.yards.iter_mut().find(|yard| yard.handle == cemetery) else {
            return false;
        };
        let waits = |fetch: &BodyFetch| fetch.vehicle.is_none() && fetch.home == home;
        let Some(at) = yard.fetches.open.iter().position(waits) else {
            return false;
        };
        yard.carried = Some(yard.fetches.open.remove(at));
        true
    }

    /// The player gives the job up: their body waits again, if they have one. O(yards + open
    /// fetches).
    pub fn give_back(&mut self) {
        for yard in &mut self.yards {
            if let Some(carried) = yard.carried.take() {
                let at = yard.place_in_line(&carried);
                yard.fetches.open.insert(at, carried);
            }
        }
    }

    /// The player's body is in its grave; whether they had one. O(yards).
    pub fn bury_carried(&mut self) -> bool {
        let Some(yard) = self.yards.iter_mut().find(|yard| yard.carried.is_some()) else {
            return false;
        };
        yard.carried = None;
        mark(&mut self.changed, yard.handle);
        true
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Demand's action types, below the planning that fills them.

pub mod actions;
pub mod types;

pub use actions::*;
pub use types::*;

use crate::simulation::economy::definitions::{
    EconomyProfileRuntime, EconomyProfileRuntimeKind, ResourceRuntimeId,
};

/// The one good a store sells from its shelf and its full daily output of it: a store converts
/// one input into it. `None` for any other profile.
pub fn store_volume(profile: &EconomyProfileRuntime) -> Option<(ResourceRuntimeId, f32)> {
    if profile.kind != EconomyProfileRuntimeKind::Store {
        return None;
    }
    (profile.outputs.iter())
        .map(|port| (port.resource_runtime_id, profile.net_output_units_per_day(port)))
        .find(|&(_, units)| units > types::EPSILON)
}

/// How many of the stores `profiles` that sell the same good are larger than each of them, by
/// profile (`StoreSizes::rank` of the upper package). O(profiles squared).
pub fn store_ranks<'a>(profiles: impl Iterator<Item = &'a EconomyProfileRuntime>) -> Vec<(u16, u32)> {
    let mut sizes = Vec::new();
    for profile in profiles {
        if let Some((good, units)) = store_volume(profile)
            && !sizes.iter().any(|&(id, _, _)| id == profile.runtime_id)
        {
            sizes.push((profile.runtime_id, good, units));
        }
    }
    let larger = |good, units| sizes.iter().filter(|size| size.1 == good && size.2 > units).count() as u32;
    sizes.iter().map(|&(id, good, units)| (id, larger(good, units))).collect()
}

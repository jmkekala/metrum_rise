// SPDX-License-Identifier: GPL-3.0-or-later

//! Stateless cosmetic window schedules derived from saved placement identity.

use crate::simulation::buildings::allocator::Building;
use crate::simulation::economy::definitions::RuntimeEconomyCatalog;
use crate::simulation::zoning::ZoneType;

// No simulation RNG or allocator ordinal: removal, reload and LOD selection cannot change
// a neighbour's lights. SplitMix's finalizer separates this domain from colour selection.
fn mix(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

/// Whose hours a building's windows keep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::nodes::sim::render) enum WindowUse {
    /// An abandoned building: never lit.
    Dark,
    /// Lit until bedtime.
    Home,
    /// A workplace lit while it is dark.
    Business,
    /// A workplace that closes (`RENDER-137`), with the hour of the day its workers have left.
    Closing(f32),
}

impl WindowUse {
    /// The use of an occupied building, its closing hour from its economy profile. O(1).
    pub(in crate::nodes::sim::render) fn of(
        building: &Building,
        economy: Option<&RuntimeEconomyCatalog>,
    ) -> Self {
        economy
            .and_then(|catalog| catalog.closing_minute(building.economy_profile_runtime_id))
            .map_or(Self::without_hours(building.zone_type), |minute| {
                Self::Closing(f32::from(minute) / 60.0)
            })
    }

    /// A home or a business by the zone alone.
    pub(in crate::nodes::sim::render) fn without_hours(zone: ZoneType) -> Self {
        if zone == ZoneType::Residential { Self::Home } else { Self::Business }
    }
}

/// O(1) schedule for GPU custom data; independent of clock, LOD and simulation RNG.
pub(in crate::nodes::sim::render) fn parameters(key: u64, use_: WindowUse) -> [f32; 4] {
    let bits = mix(key ^ 0x77696e646f777321);
    let unit = |shift| ((bits >> shift) & 0xffff_u64) as f32 / 65535.0;
    let threshold = 1.0 + 7.0 * unit(0);
    // Profile 0 is dark, 1 a home that sleeps, 2 a home awake all night (eight percent), 3 a
    // business, lit while it is dark, 4 a workplace dark between its closing and opening hours.
    let profile = match use_ {
        WindowUse::Closing(hour) => return [threshold, hour + unit(16), 6.0 + unit(32), 4.0],
        WindowUse::Dark => 0.0,
        WindowUse::Business => 3.0,
        WindowUse::Home if unit(48) < 0.08 => 2.0,
        WindowUse::Home => 1.0,
    };
    [
        threshold,
        22.0 + 4.5 * unit(16),
        5.0 + 2.5 * unit(32),
        profile,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_are_bounded_varied_and_independent_of_activity() {
        let mut overnight = 0;
        for key in 0..10_000 {
            let home = parameters(key, WindowUse::Home);
            assert_eq!(home, parameters(key, WindowUse::Home));
            assert!((1.0..=8.0).contains(&home[0]));
            assert!((22.0..=26.5).contains(&home[1]));
            assert!((5.0..=7.5).contains(&home[2]));
            overnight += usize::from(home[3] == 2.0);
            let dark = parameters(key, WindowUse::Dark);
            assert_eq!(&dark[..3], &home[..3]);
            assert_eq!(dark[3], 0.0);
            assert_eq!(parameters(key, WindowUse::Business)[3], 3.0);
            let closing = parameters(key, WindowUse::Closing(18.0));
            assert_eq!(closing[0], home[0]);
            assert!((18.0..=19.0).contains(&closing[1]));
            assert!((6.0..=7.0).contains(&closing[2]));
            assert_eq!(closing[3], 4.0);
        }
        assert!((650..950).contains(&overnight));
        assert_ne!(
            parameters(1, WindowUse::Home),
            parameters(2, WindowUse::Home)
        );
    }

    // Recorded from the build before `RENDER-137`: a home, a business and an abandoned building
    // keep their numbers bit for bit when a new use is added.
    #[test]
    fn the_uses_without_closing_hours_keep_their_recorded_numbers() {
        for (use_, recorded) in [
            (WindowUse::Home, 0xc515923098cbef53),
            (WindowUse::Business, 0x0ea7c503df7942c0),
            (WindowUse::Dark, 0x0b38cff5699700c9),
        ] {
            let hash = (0..10_000)
                .flat_map(|key| parameters(key, use_))
                .fold(0, |hash, value| mix(hash ^ u64::from(value.to_bits())));
            assert_eq!(hash, recorded, "{use_:?}");
        }
        let bits = parameters(1, WindowUse::Home).map(f32::to_bits);
        assert_eq!(bits, [0x40f945f9, 0x41cc0b4c, 0x40e11d01, 0x3f800000]);
    }
}

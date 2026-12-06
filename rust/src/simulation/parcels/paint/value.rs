// SPDX-License-Identifier: GPL-3.0-or-later

//! The paint values (`docs/parcels.md` sections 2 and 5): none, the nine land uses, "keep empty"
//! and "park", and the profile each land use is cut with.
//!
//! The nine land uses are today's zoning profiles (three zone types by three densities), in the
//! order residential, commercial, industrial, each low, medium, high. Their ids 1 to 9 are that
//! order; a tie in a block's count goes to the lower id.

use super::super::types::{Profile, SplitMethod};
use crate::simulation::zoning::{ZoneDensity, ZoneType};

/// What the player paints a parcel's land with: one of today's nine zoning profiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum LandUse {
    /// Residential, low density: houses (strips).
    ResidentialLow = 1,
    /// Residential, medium density: row houses, cut as houses are (strips).
    ResidentialMedium = 2,
    /// Residential, high density: apartment blocks (box split).
    ResidentialHigh = 3,
    /// Commercial, low density: shops (box split).
    CommercialLow = 4,
    /// Commercial, medium density: city centre (box split).
    CommercialMedium = 5,
    /// Commercial, high density: city centre (box split).
    CommercialHigh = 6,
    /// Industrial, low density (box split).
    IndustrialLow = 7,
    /// Industrial, medium density (box split).
    IndustrialMedium = 8,
    /// Industrial, high density (box split).
    IndustrialHigh = 9,
}

impl LandUse {
    /// The nine land uses in the order of their ids.
    pub const ALL: [LandUse; 9] = [
        LandUse::ResidentialLow,
        LandUse::ResidentialMedium,
        LandUse::ResidentialHigh,
        LandUse::CommercialLow,
        LandUse::CommercialMedium,
        LandUse::CommercialHigh,
        LandUse::IndustrialLow,
        LandUse::IndustrialMedium,
        LandUse::IndustrialHigh,
    ];

    /// The land use's id, 1 to 9: its paint code and the order a tie is broken in.
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// The land use with id `id`, or `None` outside 1 to 9.
    pub fn from_id(id: u8) -> Option<LandUse> {
        LandUse::ALL.get(usize::from(id).wrapping_sub(1)).copied()
    }

    /// The land use of today's zoning profile, or `None` for a zone type that is no land use
    /// (none, office, mixed).
    pub fn of_zoning(zone: ZoneType, density: ZoneDensity) -> Option<LandUse> {
        let family = match zone {
            ZoneType::Residential => 0,
            ZoneType::Commercial => 1,
            ZoneType::Industrial => 2,
            ZoneType::None | ZoneType::Office | ZoneType::Mixed => return None,
        };
        let level = match density {
            ZoneDensity::Low => 0,
            ZoneDensity::Medium => 1,
            ZoneDensity::High => 2,
        };
        Some(LandUse::ALL[family * 3 + level])
    }

    /// Today's zone type and density of the land use: what other systems read.
    pub fn zoning(self) -> (ZoneType, ZoneDensity) {
        let index = usize::from(self.id() - 1);
        let zone = [
            ZoneType::Residential,
            ZoneType::Commercial,
            ZoneType::Industrial,
        ][index / 3];
        let density = [ZoneDensity::Low, ZoneDensity::Medium, ZoneDensity::High][index % 3];
        (zone, density)
    }

    /// The profile the land use is cut with (`docs/parcels.md` section 5): houses for
    /// residential low and medium, apartment blocks (the city centre's values) for residential
    /// high, shops for commercial low, city centre for commercial medium and high, industry for
    /// the three industrial land uses.
    pub fn profile(self) -> Profile {
        match self {
            LandUse::ResidentialLow | LandUse::ResidentialMedium => Profile::HOUSES,
            LandUse::ResidentialHigh | LandUse::CommercialMedium | LandUse::CommercialHigh => {
                Profile::CITY
            }
            LandUse::CommercialLow => Profile::SHOPS,
            LandUse::IndustrialLow | LandUse::IndustrialMedium | LandUse::IndustrialHigh => {
                Profile::INDUSTRY
            }
        }
    }

    /// The split method of the land use's profile.
    pub fn method(self) -> SplitMethod {
        self.profile().method
    }
}

/// One texel's paint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Paint {
    /// Unpainted land. Erasing is painting this.
    #[default]
    None,
    /// A land use: parcels whose building rectangle's centre lies here are zoned with it.
    Land(LandUse),
    /// Land the player reserves: zones nothing, and block fill does not overwrite it.
    KeepEmpty,
    /// Green land: zones nothing, and block fill does not overwrite it.
    Park,
}

/// The number of paint values, and of codes: 0 none, 1 to 9 the land uses, 10 keep empty,
/// 11 park.
pub const PAINT_VALUES: usize = 12;

impl Paint {
    /// The value's code, 0 to 11: what the raster stores in four bits.
    pub const fn code(self) -> u8 {
        match self {
            Paint::None => 0,
            Paint::Land(u) => u.id(),
            Paint::KeepEmpty => 10,
            Paint::Park => 11,
        }
    }

    /// The value of code `code`, or `None` above 11.
    pub fn from_code(code: u8) -> Option<Paint> {
        match code {
            0 => Some(Paint::None),
            10 => Some(Paint::KeepEmpty),
            11 => Some(Paint::Park),
            id => LandUse::from_id(id).map(Paint::Land),
        }
    }

    /// The land use painted, or `None` for the three values that zone nothing.
    pub const fn land_use(self) -> Option<LandUse> {
        match self {
            Paint::Land(u) => Some(u),
            _ => None,
        }
    }

    /// Whether block fill leaves this value as it is: "keep empty" and "park".
    pub const fn kept_by_fill(self) -> bool {
        matches!(self, Paint::KeepEmpty | Paint::Park)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nine_land_uses_are_todays_profiles_in_order() {
        let mut id = 0;
        for zone in [
            ZoneType::Residential,
            ZoneType::Commercial,
            ZoneType::Industrial,
        ] {
            for density in [ZoneDensity::Low, ZoneDensity::Medium, ZoneDensity::High] {
                id += 1;
                let u = LandUse::of_zoning(zone, density).unwrap();
                assert_eq!(u.id(), id);
                assert_eq!(u.zoning(), (zone, density));
                assert_eq!(LandUse::from_id(id), Some(u));
            }
        }
        assert_eq!(LandUse::from_id(0), None);
        assert_eq!(LandUse::from_id(10), None);
        assert_eq!(LandUse::of_zoning(ZoneType::Office, ZoneDensity::Low), None);
        // residential low and medium share the houses' cut (the user, 2026-12-06)
        assert_eq!(LandUse::ResidentialMedium.profile(), Profile::HOUSES);
        assert_eq!(LandUse::ResidentialHigh.profile(), Profile::CITY);
        assert_eq!(LandUse::CommercialLow.profile(), Profile::SHOPS);
        assert_eq!(LandUse::IndustrialHigh.method(), SplitMethod::BoxSplit);
    }

    #[test]
    fn every_code_names_one_value() {
        for code in 0..PAINT_VALUES as u8 {
            assert_eq!(Paint::from_code(code).unwrap().code(), code);
        }
        assert_eq!(Paint::from_code(PAINT_VALUES as u8), None);
        assert!(Paint::Park.kept_by_fill() && Paint::KeepEmpty.kept_by_fill());
        assert!(!Paint::None.kept_by_fill());
        assert_eq!(Paint::Park.land_use(), None);
    }
}

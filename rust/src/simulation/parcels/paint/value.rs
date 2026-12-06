// SPDX-License-Identifier: GPL-3.0-or-later

//! The paint values (`docs/parcels.md` section 2): none, the nine land uses, "keep empty" and
//! "park", and their codes. The land uses are [`LandUse`], whose ids 1 to 9 are their codes.

use super::super::land_use::LandUse;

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

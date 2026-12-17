// SPDX-License-Identifier: GPL-3.0-or-later

//! Every word the zoning tool shows (`docs/parcels.md` section 20.6, round F4): the values' names
//! and tooltips, the two controls' tiles, the status line of a hover and of a drag, and the line a
//! release leaves. The scripts show these strings as they come; no word is chosen in GDScript.
//! The one place to change a word.

use super::DragControl;
use crate::nodes::sim::core::SimCore;
use crate::simulation::parcels::book::EmptyStretch;
use crate::simulation::parcels::frontage::{Cut, LineValue, NoParcels};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::zoning::profiles::ZoneProfileRuntime;

/// A press of the Street control with no street edge within reach.
pub(crate) const NO_STREET: &str = "No street within 50 m: press beside a street";
/// A press of the Block control outside every block.
pub(crate) const NOT_IN_BLOCK: &str = "No block here: click inside a block, near its streets";
/// A Block click whose nearest curb is zoned already (a land use or kept empty): it writes
/// nothing (round F7), and the drag rezones.
pub(crate) const BLOCK_ZONED: &str =
    "The nearest curb is zoned already: drag along the street to rezone it";
/// A gesture whose line step made a defect of open land (`PARCEL-74` fix (ii)): nothing was
/// written, and the defect went to the `events` debug channel (the user's wording).
pub(crate) const NOT_ZONABLE: &str = "This street side cannot be zoned here (reported)";
/// A click on no parcel.
pub(crate) const CLICK_NOTHING: &str =
    "Drag along a street to zone it; click a parcel to recolour it";
/// An erase or keep empty whose line changed nothing.
pub(crate) const NOTHING_CHANGED: &str = "Nothing changed here";
/// A land use's stretch that zoned land but gave no parcel. The one place its words are read:
/// when the cut's record says why (a reason on `CutRecord`, round F1d), the release line names
/// it here.
pub(crate) const NO_PARCEL_FITS: &str = "no parcel fits there";
/// Why a stretch has no parcel (round F6, [`no_parcel_words`]): the cut found no land behind it
/// that buildings or earlier land uses' parcels had not taken.
pub(crate) const NO_PARCEL_TAKEN: &str = "the land behind it is taken by buildings or other zoning";
/// Why a stretch has no parcel: land was left, but no parcel of its land use fits it.
pub(crate) const NO_PARCEL_TOO_SMALL: &str =
    "the land behind it is too narrow or too shallow for a parcel";
/// Why a stretch has no parcel: the cut could not be made (a fault, whose cause goes to the
/// `events` debug channel, never to the player).
pub(crate) const NO_PARCEL_FAILED: &str = "no parcel could be cut here";
/// Why a stretch has no parcel: its land use gave parcels elsewhere in the block, none on this
/// stretch, or the blocks it zones disagree; no reason is named that may be wrong.
pub(crate) const NO_PARCEL_HERE: &str = "no parcel fits on this stretch";
/// A land use whose zoning profile no enabled pack has a building for: the tile's tooltip and
/// the release line say it alike.
pub(crate) const NO_STOCK: &str = "no buildings for this land use in the enabled packs";

/// The tool's values in the order of its tiles (round F4): the nine land uses by id, then keep
/// empty, then erase. No park (decision 9).
pub(crate) const TOOL_VALUES: [LineValue; 11] = [
    LineValue::Land(LandUse::ResidentialLow),
    LineValue::Land(LandUse::ResidentialMedium),
    LineValue::Land(LandUse::ResidentialHigh),
    LineValue::Land(LandUse::CommercialLow),
    LineValue::Land(LandUse::CommercialMedium),
    LineValue::Land(LandUse::CommercialHigh),
    LineValue::Land(LandUse::IndustrialLow),
    LineValue::Land(LandUse::IndustrialMedium),
    LineValue::Land(LandUse::IndustrialHigh),
    LineValue::KeepEmpty,
    LineValue::Erase,
];

/// The zoning tool's own tile in the Zoning palette: its name and tooltip.
pub(crate) const TOOL_TILE: (&str, &str) = (
    "Zone by street",
    "Choose a land use, then drag along a street to zone that stretch of its curb: parcels of that land use are cut behind it.",
);

/// The two controls' tiles in the bridge's codes (0 Street, 1 Block): icon, name and tooltip.
pub(crate) const CONTROL_TILES: [(&str, &str, &str); 2] = [
    (
        "road",
        "Street",
        "Drag along a street to zone that stretch of its curb; click a parcel to recolour it with a land use of the same parcel size. Hold Ctrl to click as Block.",
    ),
    (
        "fill",
        "Block",
        "Click inside a block to zone its unzoned curb nearest the pointer, round the corners up to zoned frontage; a block with nothing zoned is zoned whole.",
    ),
];

/// Whether an enabled pack has a building for `land_use`'s zoning profile (the palette greys a
/// land use without). `O(log P)` for `P` stocked profiles.
pub(crate) fn land_use_stocked(core: &SimCore, land_use: LandUse) -> bool {
    land_use_profile(core, land_use).is_some_and(|profile| {
        (core.stocked_zone_profiles)
            .binary_search(&profile.runtime_id)
            .is_ok()
    })
}

/// The zoning profile of a land use's zone type and density, when one is loaded.
pub(crate) fn land_use_profile(core: &SimCore, land_use: LandUse) -> Option<&ZoneProfileRuntime> {
    let (zone, density) = land_use.zoning();
    (core.zone_profiles)
        .runtime_id_for_zone_density(zone, density)
        .and_then(|id| core.zone_profiles.profile_by_runtime_id(id))
}

/// A value's name: a land use's is its zoning profile's (its Rust name when none is loaded).
/// `O(1)` lookups.
pub(crate) fn value_name(core: &SimCore, value: LineValue) -> String {
    match value {
        LineValue::Erase => "Erase".to_owned(),
        LineValue::KeepEmpty => "Keep empty".to_owned(),
        LineValue::Land(land_use) => land_use_profile(core, land_use)
            .map_or_else(|| format!("{land_use:?}"), |p| p.display_name.clone()),
    }
}

/// A value tile's tooltip: one line.
pub(crate) fn value_tooltip(value: LineValue, stocked: bool) -> String {
    match value {
        LineValue::Erase => "Drag along a street to unzone that stretch; buildings stay.".into(),
        LineValue::KeepEmpty => "Drag along a street to keep that stretch free of parcels.".into(),
        LineValue::Land(_) if !stocked => {
            capitalised(&format!("{NO_STOCK}; it can still be zoned."))
        }
        LineValue::Land(_) => "Drag along a street to zone that stretch with this land use.".into(),
    }
}

// `words` with its first letter upper case.
fn capitalised(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

// Metres, rounded, from millimetres.
fn metres(mm: i64) -> i64 {
    (mm + 500).div_euclid(1000)
}

/// The words for why a stretch of `land_use` has no parcel (round F6), as the release, the
/// drag's status and the hover say them: [`NO_PARCEL_TAKEN`], [`NO_PARCEL_TOO_SMALL`] with the
/// least parcel of the land use's cut ("at least 23 m wide and 33 m deep"), [`NO_PARCEL_FAILED`]
/// or [`NO_PARCEL_HERE`]. `O(1)`.
pub(crate) fn no_parcel_words(why: EmptyStretch, land_use: LandUse) -> String {
    match why {
        EmptyStretch::Cut(NoParcels::Taken) => NO_PARCEL_TAKEN.to_owned(),
        EmptyStretch::Cut(NoParcels::TooSmall) => {
            let profile = Cut::of(land_use).profile();
            format!(
                "{NO_PARCEL_TOO_SMALL} (at least {} m wide and {} m deep)",
                metres(profile.rect_width),
                metres(profile.rect_depth)
            )
        }
        EmptyStretch::Cut(NoParcels::Failed(_)) => NO_PARCEL_FAILED.to_owned(),
        EmptyStretch::NotHere => NO_PARCEL_HERE.to_owned(),
    }
}

/// The status line during a Street drag: the value, the stretch's length and, for a land use's
/// stretch too short for a parcel, the least length ("12 m of at least 16 m"); once the drag's
/// preview landed with no parcel on a long enough stretch, why (`empty`, [`no_parcel_words`]).
pub(crate) fn drag_status(name: &str, length: i64, least: i64, empty: Option<&str>) -> String {
    if length > 0 && length < least {
        return format!(
            "{name}: {} m of at least {} m",
            metres(length),
            metres(least)
        );
    }
    match empty {
        Some(why) if length > 0 => format!("{name}: {} m, but {why}", metres(length)),
        _ => format!("{name}: {} m", metres(length)),
    }
}

/// The status line of a Block press (round F7): what its click zones, the whole block or the
/// metres of curb ("Shops: 120 m of this block's curb"), never the whole block for a part; on
/// open land (`open`, round U4) the street side under the pointer, from node to node, in its own
/// words ("Shops: the whole street side, 240 m", "Shops: 60 m of this street side"); the
/// refusal's words (`refusal`, [`BLOCK_ZONED`]) when it zones nothing.
pub(crate) fn block_status(
    name: &str,
    length: i64,
    whole: bool,
    open: bool,
    refusal: Option<&str>,
) -> String {
    match refusal {
        Some(refusal) => refusal.to_owned(),
        None if whole && open => format!("{name}: the whole street side, {} m", metres(length)),
        None if whole => format!("{name}: the whole block, {} m", metres(length)),
        None if open => format!("{name}: {} m of this street side", metres(length)),
        None => format!("{name}: {} m of this block's curb", metres(length)),
    }
}

/// The line a release leaves (round F4): what happened, in one short line. `written` lines were
/// written and the touched blocks give `parcels` parcels of the value fronting them; `length` is
/// the stretch's or the Block click's curb and `whole` whether a Block click took every side of
/// its block whole (round F7: a part is said in metres, never as the block), or on open land
/// (`open`, round U4) its street side whole, said as the street side; `reason` is
/// the drag's reason when nothing was written; `click` a recolouring click; `empty` why a land
/// use's stretch or Block click gave no parcel ([`no_parcel_words`], [`NO_PARCEL_FITS`] without
/// one; `PARCEL-72`: the Block release says it as the drag does); `stocked`
/// false for a land use no enabled pack builds, which the line then says, as the tile's tooltip
/// does.
#[allow(clippy::too_many_arguments)]
pub(crate) fn release_line(
    name: &str,
    value: LineValue,
    control: DragControl,
    click: bool,
    written: usize,
    parcels: usize,
    length: i64,
    whole: bool,
    open: bool,
    least: i64,
    reason: Option<&'static str>,
    empty: Option<&str>,
    stocked: bool,
) -> String {
    let line = release_words(
        name, value, control, click, written, parcels, length, whole, open, least, reason, empty,
    );
    if written > 0 && value.land_use().is_some() && !stocked {
        format!("{line}; {NO_STOCK}")
    } else {
        line
    }
}

#[allow(clippy::too_many_arguments)]
fn release_words(
    name: &str,
    value: LineValue,
    control: DragControl,
    click: bool,
    written: usize,
    parcels: usize,
    length: i64,
    whole: bool,
    open: bool,
    least: i64,
    reason: Option<&'static str>,
    empty: Option<&str>,
) -> String {
    if let Some(reason) = reason {
        if reason == super::drag::TOO_SHORT {
            return format!(
                "{} m is too short: {name} needs at least {} m",
                metres(length),
                metres(least)
            );
        }
        return reason.to_owned();
    }
    if written == 0 {
        return if click {
            CLICK_NOTHING.to_owned()
        } else {
            NOTHING_CHANGED.to_owned()
        };
    }
    let plural = |n: usize, one: &str, many: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {many}")
        }
    };
    if click {
        return format!("Recoloured to {name}");
    }
    // what a whole Block click took: the block, or on open land the street side (round U4)
    let what = if open { "street side" } else { "block" };
    match (value, control) {
        (LineValue::Erase, DragControl::Block) if whole => format!("Unzoned the whole {what}"),
        (LineValue::Erase, _) => format!("Unzoned {} m", metres(length)),
        (LineValue::KeepEmpty, DragControl::Block) if whole => {
            format!("Kept the whole {what} empty")
        }
        (LineValue::KeepEmpty, _) => format!("Kept {} m empty", metres(length)),
        // a Block release that gave no parcel says why, as the drag does (`PARCEL-72`)
        (_, DragControl::Block) if whole && parcels == 0 => {
            format!("{name}: the whole {what} zoned, but {}", empty.unwrap_or(NO_PARCEL_FITS))
        }
        (_, DragControl::Block) if whole => format!(
            "{name}: the whole {what} zoned, {}",
            plural(parcels, "parcel", "parcels")
        ),
        (_, DragControl::Block | DragControl::Street) if parcels == 0 => {
            format!(
                "{name}: {} m zoned, but {}",
                metres(length),
                empty.unwrap_or(NO_PARCEL_FITS)
            )
        }
        (_, DragControl::Block) => format!(
            "{name}: {} m zoned, {}",
            metres(length),
            plural(parcels, "parcel", "parcels")
        ),
        (_, DragControl::Street) => format!(
            "{name}: {} on {} m",
            plural(parcels, "parcel", "parcels"),
            metres(length)
        ),
    }
}

/// The hover's status line: why a Block click here writes nothing (`refusal`, round F7:
/// [`BLOCK_ZONED`]); else the parcel under the pointer, its land use (or "Not zoned") and
/// whether it is built; with no parcel, over zoned frontage with no parcel of its land use, that
/// land use's name and why (`empty`, round F6: "Shops zoned here, but ..."); else what a press
/// there takes.
pub(crate) fn hover_status(
    parcel: Option<(Option<String>, bool)>,
    found: bool,
    control: DragControl,
    empty: Option<(&str, &str)>,
    refusal: Option<&str>,
) -> String {
    if let Some(refusal) = refusal {
        return refusal.to_owned();
    }
    match parcel {
        Some((name, built)) => format!(
            "{} · {}",
            name.as_deref().unwrap_or("Not zoned"),
            if built { "built" } else { "free" }
        ),
        None if found => {
            empty.map_or_else(String::new, |(name, why)| format!("{name} zoned here, but {why}"))
        }
        None => match control {
            DragControl::Street => NO_STREET.to_owned(),
            DragControl::Block => NOT_IN_BLOCK.to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Round F5: a land use without stock says so alike on its tile and at the release; a
    /// stretch that gives no parcel names it with the one reason's words.
    #[test]
    fn a_land_use_without_stock_says_so_on_its_tile_and_at_the_release() {
        let shops = LineValue::Land(LandUse::CommercialLow);
        let tooltip = value_tooltip(shops, false);
        assert!(tooltip.to_lowercase().contains(NO_STOCK), "{tooltip}");
        assert!(tooltip.starts_with('N'), "{tooltip}");
        assert!(!value_tooltip(shops, true).contains(NO_STOCK));
        let release = |stocked, parcels| {
            release_line(
                "Shops",
                shops,
                DragControl::Street,
                false,
                1,
                parcels,
                60_000,
                false,
                false,
                23_000,
                None,
                None,
                stocked,
            )
        };
        assert_eq!(release(true, 3), "Shops: 3 parcels on 60 m");
        assert_eq!(
            release(false, 3),
            format!("Shops: 3 parcels on 60 m; {NO_STOCK}")
        );
        assert_eq!(
            release(true, 0),
            format!("Shops: 60 m zoned, but {NO_PARCEL_FITS}")
        );
        // erase and keep empty, and a release that wrote nothing, never speak of stock
        let erase = release_line(
            "Erase",
            LineValue::Erase,
            DragControl::Street,
            false,
            1,
            0,
            10_000,
            false,
            false,
            0,
            None,
            None,
            false,
        );
        assert_eq!(erase, "Unzoned 10 m");
        let refused = release_line(
            "Shops",
            shops,
            DragControl::Street,
            false,
            0,
            0,
            10_000,
            false,
            false,
            23_000,
            Some(super::super::drag::TOO_SHORT),
            None,
            false,
        );
        assert!(!refused.contains(NO_STOCK), "{refused}");
    }

    /// Round U4: a Block click on open land says the street side, never the block, whole or in
    /// part; a closed block's words are as before.
    #[test]
    fn a_block_click_on_open_land_says_the_street_side() {
        let shops = LineValue::Land(LandUse::CommercialLow);
        assert_eq!(
            block_status("Shops", 240_000, true, true, None),
            "Shops: the whole street side, 240 m"
        );
        assert_eq!(
            block_status("Shops", 60_000, false, true, None),
            "Shops: 60 m of this street side"
        );
        assert_eq!(
            block_status("Shops", 240_000, true, false, None),
            "Shops: the whole block, 240 m"
        );
        let release = |value, parcels, whole, open| {
            release_line(
                "Shops",
                value,
                DragControl::Block,
                false,
                1,
                parcels,
                240_000,
                whole,
                open,
                23_000,
                None,
                None,
                true,
            )
        };
        assert_eq!(
            release(shops, 4, true, true),
            "Shops: the whole street side zoned, 4 parcels"
        );
        assert_eq!(
            release(LineValue::Erase, 0, true, true),
            "Unzoned the whole street side"
        );
        assert_eq!(
            release(LineValue::KeepEmpty, 0, true, true),
            "Kept the whole street side empty"
        );
        assert_eq!(
            release(shops, 4, true, false),
            "Shops: the whole block zoned, 4 parcels"
        );
        assert_eq!(release(shops, 1, false, true), "Shops: 240 m zoned, 1 parcel");
    }
}

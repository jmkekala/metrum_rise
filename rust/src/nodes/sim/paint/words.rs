// SPDX-License-Identifier: GPL-3.0-or-later

//! Every word the zoning tool shows (`docs/parcels.md` section 20.6, round F4): the values' names
//! and tooltips, the two controls' tiles, the status line of a hover and of a drag, and the line a
//! release leaves. The scripts show these strings as they come; no word is chosen in GDScript.
//! The one place to change a word.

use super::DragControl;
use crate::nodes::sim::core::SimCore;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::zoning::profiles::ZoneProfileRuntime;

/// A press of the Street control with no street edge within reach.
pub(crate) const NO_STREET: &str = "No street within 50 m: press beside a street";
/// A press of the Block control outside every block.
pub(crate) const NOT_IN_BLOCK: &str = "No block here: click inside a block, near its streets";
/// A click on no parcel.
pub(crate) const CLICK_NOTHING: &str =
    "Drag along a street to zone it; click a parcel to recolour it";
/// An erase or keep empty whose line changed nothing.
pub(crate) const NOTHING_CHANGED: &str = "Nothing changed here";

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
        "Drag along a street to zone that stretch of its curb; click a parcel to recolour it within its kind.",
    ),
    (
        "fill",
        "Block",
        "Click inside a block to zone every side of it, but the frontage kept empty.",
    ),
];

/// The zoning profile of a land use's zone type and density, when one is loaded.
pub(crate) fn land_use_profile(core: &SimCore, land_use: LandUse) -> Option<&ZoneProfileRuntime> {
    let (zone, density) = land_use.zoning();
    (core.zoning.profiles)
        .runtime_id_for_zone_density(zone, density)
        .and_then(|id| core.zoning.profiles.profile_by_runtime_id(id))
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
pub(crate) fn value_tooltip(value: LineValue, stocked: bool) -> &'static str {
    match value {
        LineValue::Erase => "Drag along a street to unzone that stretch; buildings stay.",
        LineValue::KeepEmpty => "Drag along a street to keep that stretch free of parcels.",
        LineValue::Land(_) if !stocked => {
            "No buildings for this land use in the enabled packs; it can still be zoned."
        }
        LineValue::Land(_) => "Drag along a street to zone that stretch with this land use.",
    }
}

// Metres, rounded, from millimetres.
fn metres(mm: i64) -> i64 {
    (mm + 500).div_euclid(1000)
}

/// The status line during a drag: the value, the stretch's length and, for a land use's stretch
/// too short for a parcel, the least length ("12 m of at least 16 m"). The Block control names
/// the sides it zones.
pub(crate) fn drag_status(
    name: &str,
    control: DragControl,
    length: i64,
    least: i64,
    lines: usize,
) -> String {
    match control {
        DragControl::Block => format!("{name}: {lines} sides of this block"),
        DragControl::Street if length > 0 && length < least => {
            format!(
                "{name}: {} m of at least {} m",
                metres(length),
                metres(least)
            )
        }
        DragControl::Street => format!("{name}: {} m", metres(length)),
    }
}

/// The line a release leaves (round F4): what happened, in one short line. `written` lines were
/// written and the touched blocks give `parcels` parcels of the value fronting them; `reason` is
/// the drag's reason when nothing was written; `click` a recolouring click.
#[allow(clippy::too_many_arguments)]
pub(crate) fn release_line(
    name: &str,
    value: LineValue,
    control: DragControl,
    click: bool,
    written: usize,
    parcels: usize,
    length: i64,
    least: i64,
    reason: Option<&'static str>,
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
    match (value, control) {
        (LineValue::Erase, _) => format!("Unzoned {} m", metres(length)),
        (LineValue::KeepEmpty, DragControl::Street) => format!("Kept {} m empty", metres(length)),
        (_, DragControl::Block) => format!(
            "{name}: {} zoned, {}",
            plural(written, "side", "sides"),
            plural(parcels, "parcel", "parcels")
        ),
        (_, DragControl::Street) if parcels == 0 => format!(
            "{name}: {} m zoned, but no parcel fits there",
            metres(length)
        ),
        (_, DragControl::Street) => format!(
            "{name}: {} on {} m",
            plural(parcels, "parcel", "parcels"),
            metres(length)
        ),
    }
}

/// The hover's status line: the parcel under the pointer, its land use (or "Not zoned") and
/// whether it is built; with no parcel, what a press there takes.
pub(crate) fn hover_status(
    parcel: Option<(Option<String>, bool)>,
    found: bool,
    control: DragControl,
) -> String {
    match parcel {
        Some((name, built)) => format!(
            "{} · {}",
            name.as_deref().unwrap_or("Not zoned"),
            if built { "built" } else { "free" }
        ),
        None if found => String::new(),
        None => match control {
            DragControl::Street => NO_STREET.to_owned(),
            DragControl::Block => NOT_IN_BLOCK.to_owned(),
        },
    }
}

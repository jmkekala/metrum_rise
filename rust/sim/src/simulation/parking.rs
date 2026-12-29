// SPDX-License-Identifier: GPL-3.0-or-later

//! Parking's proofs of one lot, which placement and the asset tools use. The live places and
//! vehicles are in the package `metrum_rise_economy`.

pub mod doors;
pub mod geometry;
pub mod paint;
pub mod turns;
pub mod validation;

pub use validation::{KERB_CUT_IN_JUNCTION, kerb_cut_clear_of_junctions};

use crate::assets::{Anchor, AnchorType};
use crate::simulation::buildings::allocator::Site;
use validation::is_freight_class;

/// Whether `driveway` of `site` obeys the junction rule, its kerb cut wholly between the
/// junction mouths: every Driveway of a generated plot's site, whose drive its recipe lays
/// (`PARCEL-47`, `ZONE-19`), and every freight Driveway, whose dock a truck cannot reach from the
/// junction (`ZONE-23`). An authored asset's car Driveway keeps its lot as before (`ZONE-19`).
/// The one test placement (`placement_driveway_at_junction`) and the lot proof both read. O(1).
pub fn obeys_junction_rule(site: &Site<'_>, driveway: &Anchor) -> bool {
    site.is_generated() || is_freight_driveway(driveway)
}

/// A Driveway that admits freight: a gate once it is wide enough (owner decision 11: freight
/// never uses a `car` Driveway). O(1).
pub fn is_freight_driveway(anchor: &Anchor) -> bool {
    anchor.anchor_type == AnchorType::Driveway && is_freight_class(anchor.vehicle_class.as_deref())
}

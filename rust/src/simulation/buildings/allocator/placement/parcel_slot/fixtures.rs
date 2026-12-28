// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `parcel_slot::tests` that other test modules use too.

use crate::simulation::parcels::land_use::LandUse;

pub(crate) const HOUSE: &str = "kuopio-test:building.residential.house_1";

pub(crate) const HOUSE_LEFT: &str = "kuopio-test:building.residential.house_1_left";

pub(crate) const HOUSE_RIGHT: &str = "kuopio-test:building.residential.house_1_right";

pub(crate) const ROW: &str = "kuopio-test:building.residential.rowhouse_1";

pub(crate) const KIOSK: &str = "kuopio-test:building.commercial.kiosk_1";

pub(crate) const BARBER: &str = "kuopio-test:building.commercial.barber_1";

pub(crate) const PHARMACY: &str = "kuopio-test:building.commercial.pharmacy_1";

pub(crate) const GROCERY: &str = "kuopio-test:building.commercial.grocery_store_1";

pub(crate) const MACHINERY: &str = "kuopio-test:building.industrial.machinery_factory_1";

pub(crate) const FOOD: &str = "kuopio-test:building.industrial.food_processing_factory_1";

/// The rectangle `entry` asks of a parcel of `land_use` (`super::parcel_need`): a house's recipe
/// rectangle on residential-low land, else its own need; for the tests of other modules.
pub(crate) fn parcel_need_of(
    entry: &crate::assets::AssetEntry,
    land_use: LandUse,
) -> Option<crate::assets::asset::PlotNeed> {
    super::parcel_need(entry, land_use).map(|need| need.rect())
}

/// The land use each kind of the frozen pack stands on.
pub(crate) fn land_use_of(asset: &str) -> LandUse {
    match asset {
        ROW => LandUse::ResidentialMedium,
        KIOSK | BARBER | PHARMACY | GROCERY => LandUse::CommercialLow,
        MACHINERY | FOOD => LandUse::IndustrialLow,
        _ => LandUse::ResidentialLow,
    }
}

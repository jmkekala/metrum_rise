// SPDX-License-Identifier: GPL-3.0-or-later

//! A house asset's generated plots, made once per asset (`docs/parcels.md` sections 21.2 and
//! 21.12): the recipe's inputs, the layout for each drive side and its site in the manifest's
//! types. A layout depends only on the asset and the drive side, so the two sites are made at
//! the asset's registration (`AssetRegistry::register`, which an asset reload runs again) and
//! every building on a generated plot borrows its side's: no reader expands a layout.

use super::{DriveSide, HouseInputs, PlotLayout, PlotSite, Refusal};
use crate::assets::AssetEntry;
use crate::assets::asset::{PlacementMode, PlotNeed, ZoneClass};

/// A house asset's generated plots: its inputs and, for each drive side, the layout and its
/// expanded site, indexed by [`DriveSide`].
#[derive(Clone, Debug)]
pub struct HousePlot {
    /// The recipe's inputs of the asset.
    pub inputs: HouseInputs,
    layouts: [PlotLayout; 2],
    sites: [PlotSite; 2],
}

impl HousePlot {
    /// Whether the house recipe serves `entry`'s kind: a zoned building of residential low
    /// density, the assets legal on the residential-low land use, the one land use with a recipe
    /// (stage 1). O(1).
    pub fn serves(entry: &AssetEntry) -> bool {
        entry.manifest.building.as_ref().is_some_and(|b| {
            b.placement_mode == PlacementMode::ZonedPrivate
                && b.zone_type == Some(ZoneClass::Residential)
                && b.density_key().unwrap_or("low") == "low"
        })
    }

    /// The asset's plots: [`HouseInputs::read`], then the layout and its site for both drive
    /// sides. `O(parts + wall points + places)`, once per asset; allocates the two sites.
    pub fn read(entry: &AssetEntry) -> Result<HousePlot, Refusal> {
        let inputs = HouseInputs::read(entry)?;
        let layouts =
            [DriveSide::Right, DriveSide::Left].map(|side| PlotLayout::make(&inputs, side));
        let sites = layouts.each_ref().map(|layout| layout.to_site(&inputs));
        Ok(HousePlot {
            inputs,
            layouts,
            sites,
        })
    }

    /// The layout with the drive on `side`. O(1).
    pub fn layout(&self, side: DriveSide) -> &PlotLayout {
        &self.layouts[side as usize]
    }

    /// The expanded site with the drive on `side`, made once. O(1).
    pub fn site(&self, side: DriveSide) -> &PlotSite {
        &self.sites[side as usize]
    }

    /// Growth's need: `R`'s size `W x D` (the right drive's need; both sides' rectangles are the
    /// same size, only the asset's origin in it moves). What the fit test, the joined plots'
    /// request and a queued spawn's land read; the pose is the chosen side's
    /// ([`PlotLayout::need`]). O(1).
    pub fn need(&self) -> PlotNeed {
        self.layouts[0].need()
    }
}

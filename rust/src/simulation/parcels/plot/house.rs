// SPDX-License-Identifier: GPL-3.0-or-later

//! A house asset's generated plots, made once per asset (`docs/parcels.md` sections 21.2, 21.12
//! and 21.16): the recipe's inputs, the layout for each plot form (drive side, walk's form and
//! front gap) and its site in the manifest's types. A layout depends only on the asset and the
//! form, so the sixteen sites are made at the asset's registration (`AssetRegistry::register`,
//! which an asset reload runs again) and every building on a generated plot borrows its form's:
//! no reader expands a layout.

use super::{DriveSide, HouseInputs, PlotForm, PlotLayout, PlotSite, Refusal};
use crate::assets::AssetEntry;
use crate::assets::asset::{PlacementMode, PlotNeed, ZoneClass};

/// A house asset's generated plots: its inputs and, for each plot form, the layout and its
/// expanded site, indexed by [`PlotForm::index`].
#[derive(Clone, Debug)]
pub struct HousePlot {
    /// The recipe's inputs of the asset.
    pub inputs: HouseInputs,
    layouts: [PlotLayout; PlotForm::COUNT],
    sites: [PlotSite; PlotForm::COUNT],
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

    /// The asset's plots: [`HouseInputs::read`], then the layout and its site for every plot
    /// form. `O(parts + wall points + places)`, once per asset; allocates the sixteen sites.
    pub fn read(entry: &AssetEntry) -> Result<HousePlot, Refusal> {
        let inputs = HouseInputs::read(entry)?;
        let layouts: [PlotLayout; PlotForm::COUNT] =
            std::array::from_fn(|i| PlotLayout::make(&inputs, PlotForm::of_index(i)));
        let sites = layouts.each_ref().map(|layout| layout.to_site(&inputs));
        Ok(HousePlot {
            inputs,
            layouts,
            sites,
        })
    }

    /// The layout of `form`. O(1).
    pub fn layout(&self, form: PlotForm) -> &PlotLayout {
        &self.layouts[form.index()]
    }

    /// The expanded site of `form`, made once. O(1).
    pub fn site(&self, form: PlotForm) -> &PlotSite {
        &self.sites[form.index()]
    }

    /// Growth's need: `R`'s size `W x D` at the least front gap (the right drive's need at 6 m;
    /// both sides' rectangles are the same size, only the asset's origin in it moves, and a
    /// longer gap only deepens `R` at its place, 21.16). What the fit test, the joined plots'
    /// request and a queued spawn's land read; the pose is the chosen form's
    /// ([`PlotLayout::need`]). O(1).
    pub fn need(&self) -> PlotNeed {
        self.layouts[PlotForm::of_side(DriveSide::Right).index()].need()
    }
}

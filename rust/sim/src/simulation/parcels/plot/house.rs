// SPDX-License-Identifier: GPL-3.0-or-later

//! A house asset's generated plots, made once per asset (`docs/parcels.md` sections 21.2, 21.12
//! and 21.18): the recipe's inputs, the layout for each plot form (drive side, walk's form and
//! front gap, round P13s) and its site in the manifest's types. A layout depends only on the
//! asset and the form, so the sixteen sites are made at the asset's registration
//! (`AssetPlots::read` in `AssetRegistry::register`, which an asset reload runs again) and every
//! building on a generated plot borrows its form's: no reader expands a layout. Which assets
//! the recipe serves is `Recipe::serving`'s table.

use super::{DriveSide, HouseInputs, PlotForm, PlotLayout, PlotSite, Refusal};
use crate::assets::AssetEntry;
use crate::assets::asset::PlotNeed;

/// A house asset's generated plots: its inputs and, for each plot form, the layout and its
/// expanded site, indexed by [`PlotForm::index`] (on the heap: sixteen of each).
#[derive(Clone, Debug)]
pub struct HousePlot {
    /// The recipe's inputs of the asset.
    pub inputs: HouseInputs,
    layouts: Box<[PlotLayout; PlotForm::COUNT]>,
    sites: Box<[PlotSite; PlotForm::COUNT]>,
}

impl HousePlot {
    /// The asset's plots: [`HouseInputs::read`], then the layout and its site for every plot
    /// form. `O(parts + wall points + places)`, once per asset; allocates the sixteen sites.
    pub fn read(entry: &AssetEntry) -> Result<HousePlot, Refusal> {
        let inputs = HouseInputs::read(entry)?;
        let layouts: [PlotLayout; PlotForm::COUNT] =
            std::array::from_fn(|i| PlotLayout::make(&inputs, PlotForm::of_index(i)));
        let sites = layouts.each_ref().map(|layout| layout.to_site(&inputs));
        Ok(HousePlot {
            inputs,
            layouts: Box::new(layouts),
            sites: Box::new(sites),
        })
    }

    /// The plots of `inputs` as [`Self::read`] makes them from an asset (tests by
    /// coordinates).
    #[cfg(test)]
    pub(crate) fn of_inputs(inputs: HouseInputs) -> HousePlot {
        let layouts: [PlotLayout; PlotForm::COUNT] =
            std::array::from_fn(|i| PlotLayout::make(&inputs, PlotForm::of_index(i)));
        let sites = layouts.each_ref().map(|layout| layout.to_site(&inputs));
        HousePlot {
            inputs,
            layouts: Box::new(layouts),
            sites: Box::new(sites),
        }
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

// SPDX-License-Identifier: GPL-3.0-or-later

//! A shop asset's generated plot, made once per asset (`docs/parcels.md` sections 21.4 and
//! 21.16): the recipe's inputs, the one layout and its site in the manifest's types. A shop's
//! layout chooses nothing, so it depends on the asset alone; it is made at the asset's
//! registration (`AssetPlots::read`, which an asset reload runs again) and every shop on a
//! generated plot borrows it.

use super::{ShopInputs, ShopLayout, ShopRefusal, ShopSite};
use crate::assets::AssetEntry;
use crate::assets::asset::PlotNeed;

/// A shop asset's generated plot: its inputs, its layout and the expanded site.
#[derive(Clone, Debug)]
pub struct ShopPlot {
    /// The recipe's inputs of the asset.
    pub inputs: ShopInputs,
    layout: ShopLayout,
    site: ShopSite,
}

impl ShopPlot {
    /// The asset's plot: [`ShopInputs::read`] with `workers` places, then the layout and its
    /// site. `O(parts + anchors + wall points + places)`, once per asset; allocates the site.
    pub fn read(entry: &AssetEntry, workers: u32) -> Result<ShopPlot, ShopRefusal> {
        let inputs = ShopInputs::read(entry, workers)?;
        let layout = ShopLayout::make(&inputs);
        let site = layout.to_site(&inputs);
        Ok(ShopPlot {
            inputs,
            layout,
            site,
        })
    }

    /// The layout. O(1).
    pub fn layout(&self) -> &ShopLayout {
        &self.layout
    }

    /// The expanded site, made once. O(1).
    pub fn site(&self) -> &ShopSite {
        &self.site
    }

    /// The layout's need: growth's rectangle `W x D` and the pose's origin in it. O(1).
    pub fn need(&self) -> PlotNeed {
        self.layout.need()
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! A factory asset's generated plot, made once per asset (`docs/parcels.md` sections 21.4 and
//! 21.17): the recipe's inputs, the one layout and its site in the manifest's types. A factory's
//! layout chooses nothing, so it depends on the asset alone; it is made at the asset's
//! registration (`AssetPlots::read`, which an asset reload runs again) and every factory on a
//! generated plot borrows it.

use super::{IndustryInputs, IndustryLayout, IndustryRefusal};
use crate::assets::AssetEntry;
use crate::assets::asset::PlotNeed;
use crate::simulation::parcels::plot::PlotSite;

/// A factory asset's generated plot: its inputs, its layout and the expanded site.
#[derive(Clone, Debug)]
pub struct IndustryPlot {
    /// The recipe's inputs of the asset.
    pub inputs: IndustryInputs,
    layout: IndustryLayout,
    site: PlotSite,
}

impl IndustryPlot {
    /// The asset's plot: [`IndustryInputs::read`] with `workers` places, then the layout and its
    /// site. An asset with a loading door on each side face is refused
    /// ([`IndustryRefusal::TwoSideDocks`]): the recipe lays a yard and a gate for each, but the
    /// game's dock proof (`dock_ways`) proves one arrival gate a building, so the second dock
    /// would be rejected after placement (21.14 rule 8). `O(parts + anchors + wall points +
    /// places)`, once per asset; allocates the site.
    pub fn read(entry: &AssetEntry, workers: u32) -> Result<IndustryPlot, IndustryRefusal> {
        let inputs = IndustryInputs::read(entry, workers)?;
        if inputs.sides.iter().all(Option::is_some) {
            return Err(IndustryRefusal::TwoSideDocks);
        }
        let layout = IndustryLayout::make(&inputs);
        let site = layout.to_site(&inputs);
        Ok(IndustryPlot {
            inputs,
            layout,
            site,
        })
    }

    /// The layout. O(1).
    pub fn layout(&self) -> &IndustryLayout {
        &self.layout
    }

    /// The expanded site, made once. O(1).
    pub fn site(&self) -> &PlotSite {
        &self.site
    }

    /// The layout's need: growth's rectangle `W x D` and the pose's origin in it. O(1).
    pub fn need(&self) -> PlotNeed {
        self.layout.need()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::parcels::plot::{AssetPlots, PlotRefusal};

    /// The wiring's one refusal (round P13g2): a factory with a loading door on each side face,
    /// which the pure recipe lays out with two yards, is refused at registration with its reason
    /// in words; one side door is served, and its plot is the registered asset's.
    #[test]
    fn a_factory_with_a_loading_door_on_each_side_face_is_refused_in_words() {
        let entry = |bays: &[([f32; 2], [f32; 2])]| super::super::tests::factory_entry(bays);
        let both = entry(&[([23.0, 0.0], [-1.0, 0.0]), ([-23.0, 0.0], [1.0, 0.0])]);
        assert_eq!(
            IndustryInputs::read(&both, 4).expect("the recipe").docks(),
            2
        );
        assert_eq!(
            IndustryPlot::read(&both, 4).err(),
            Some(IndustryRefusal::TwoSideDocks)
        );
        let refusal = match both.plots.as_ref().map(|p| p.as_deref()) {
            Some(Err(refusal)) => *refusal,
            other => panic!("refused at registration, not {other:?}"),
        };
        assert_eq!(
            refusal,
            PlotRefusal::Industry(IndustryRefusal::TwoSideDocks)
        );
        assert!(refusal.words().contains("each side face"));
        let right = entry(&[([23.0, 0.0], [-1.0, 0.0])]);
        let plot = IndustryPlot::read(&right, 4).expect("one side door served");
        assert_eq!(plot.layout().dock_count(), 1);
        let Some(Ok(registered)) = right.plots.as_ref().map(|p| p.as_deref()) else {
            panic!("registered with its plot");
        };
        let AssetPlots::Industry(registered) = registered else {
            panic!("the industry recipe's plot");
        };
        assert_eq!(registered.need(), plot.need());
    }
}

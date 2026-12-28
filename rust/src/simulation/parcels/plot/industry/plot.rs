// SPDX-License-Identifier: GPL-3.0-or-later

//! A factory asset's generated plots, made once per asset (`docs/parcels.md` sections 21.4 and
//! 21.17): the recipe's inputs, the layout of each form it takes (round P13t: the setback run's
//! step, and one gate for a factory with one dock) and its site in the manifest's types. A
//! layout depends on the asset and the form alone; they are made at the asset's registration
//! (`AssetPlots::read`, which an asset reload runs again) and every factory on a generated plot
//! borrows its form's.

use super::{IndustryInputs, IndustryLayout, IndustryRefusal};
use crate::assets::AssetEntry;
use crate::assets::asset::PlotNeed;
use crate::simulation::parcels::plot::{COURT_FORMS, DriveSide, PlotForm, PlotSite};

/// A factory asset's generated plots: its inputs and, for each form it takes, the layout and its
/// expanded site, indexed by [`PlotForm::index`]` / 2` (the right side's forms; on the heap).
#[derive(Clone, Debug)]
pub struct IndustryPlot {
    /// The recipe's inputs of the asset.
    pub inputs: IndustryInputs,
    forms: Box<[Option<(IndustryLayout, PlotSite)>; COURT_FORMS]>,
}

impl IndustryPlot {
    /// The asset's plot: [`IndustryInputs::read`] with `workers` places, then the layout and its
    /// site. An asset with a loading door on each side face is refused
    /// ([`IndustryRefusal::TwoSideDocks`]): the recipe lays a yard and a gate for each, but the
    /// game's dock proof (`dock_ways`) proves one arrival gate a building, so the second dock
    /// would be rejected after placement (21.14 rule 8). Then the layout and its site of each
    /// form the factory takes ([`IndustryLayout::of_form`]). `O(parts + anchors + wall points +
    /// places)`, once per asset; allocates the sites.
    pub fn read(entry: &AssetEntry, workers: u32) -> Result<IndustryPlot, IndustryRefusal> {
        let inputs = IndustryInputs::read(entry, workers)?;
        if inputs.sides.iter().all(Option::is_some) {
            return Err(IndustryRefusal::TwoSideDocks);
        }
        let forms = std::array::from_fn(|i| {
            let layout = IndustryLayout::of_form(&inputs, PlotForm::of_index(2 * i))?;
            Some((layout, layout.to_site(&inputs)))
        });
        Ok(IndustryPlot {
            inputs,
            forms: Box::new(forms),
        })
    }

    // The layout and site of `form`, when the factory takes it.
    fn of(&self, form: PlotForm) -> Option<&(IndustryLayout, PlotSite)> {
        (form.side() == DriveSide::Right)
            .then(|| self.forms[form.index() / 2].as_ref())
            .flatten()
    }

    // The first rung's layout and site, which every factory takes.
    fn first(&self) -> &(IndustryLayout, PlotSite) {
        self.forms[0].as_ref().expect("every factory takes the first rung")
    }

    /// The layout of the first rung, round P13g2's. O(1).
    pub fn layout(&self) -> &IndustryLayout {
        &self.first().0
    }

    /// The layout of `form`; `None` for a form the factory does not take. O(1).
    pub fn layout_of(&self, form: PlotForm) -> Option<&IndustryLayout> {
        self.of(form).map(|(layout, _)| layout)
    }

    /// The expanded site of the first rung, made once. O(1).
    pub fn site(&self) -> &PlotSite {
        &self.first().1
    }

    /// The expanded site of `form`, made once; `None` as [`Self::layout_of`]. O(1).
    pub fn site_of(&self, form: PlotForm) -> Option<&PlotSite> {
        self.of(form).map(|(_, site)| site)
    }

    /// Whether the factory has one dock, so its ladder joins its cars to the dock's gate. O(1).
    pub fn docked(&self) -> bool {
        self.layout().dock_count() == 1
    }

    /// The first rung's need: growth's rectangle `W x D` and the pose's origin in it. O(1).
    pub fn need(&self) -> PlotNeed {
        self.layout().need()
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
        let entry = |bays: &[([f32; 2], [f32; 2])]| crate::simulation::parcels::plot::industry::fixtures::factory_entry(bays);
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
        let plot = IndustryPlot::read(&right, 6).expect("one side door served");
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

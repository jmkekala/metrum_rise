// SPDX-License-Identifier: GPL-3.0-or-later

//! A row house asset's generated plots, made once per asset (`docs/parcels.md` section 21.4a,
//! round P13r2): the recipe's inputs and, for each form it takes (the court's end and the setback
//! run's step), the layout and its site in the manifest's types. A layout depends on the asset
//! and the form alone; they are made at the asset's registration (`AssetPlots::read`, which an
//! asset reload runs again) and every row house on a generated plot borrows its form's.

use super::{RowInputs, RowLayout, RowRefusal, RowSite};
use crate::assets::AssetEntry;
use crate::assets::asset::PlotNeed;
use crate::simulation::parcels::plot::{DriveSide, PlotForm, PlotSite};

/// A row house asset's generated plots: its inputs and, for each form it takes, the layout and
/// its expanded site, indexed by [`PlotForm::index`] (the forms with the own walk: both ends,
/// every step; on the heap).
#[derive(Clone, Debug)]
pub struct RowPlot {
    /// The recipe's inputs of the asset.
    pub inputs: RowInputs,
    forms: Box<[Option<(RowLayout, RowSite)>; PlotForm::COUNT]>,
}

impl RowPlot {
    /// The asset's plots: [`RowInputs::read`], then the layout and its site of each form a row
    /// takes ([`RowLayout::of_form`]: both ends of the court at every setback run's step, eight
    /// forms). `O(parts + anchors + entrances x wall points + places)`, once per asset;
    /// allocates the sites.
    pub fn read(entry: &AssetEntry) -> Result<RowPlot, RowRefusal> {
        let inputs = RowInputs::read(entry)?;
        let forms = std::array::from_fn(|i| {
            let layout = RowLayout::of_form(&inputs, PlotForm::of_index(i))?;
            Some((layout, layout.to_site(&inputs)))
        });
        Ok(RowPlot {
            inputs,
            forms: Box::new(forms),
        })
    }

    // The layout and site of `form`, when the row takes it.
    fn of(&self, form: PlotForm) -> Option<&(RowLayout, RowSite)> {
        self.forms[form.index()].as_ref()
    }

    /// The layout of `form`; `None` for a form the row does not take (the joined walk). O(1).
    pub fn layout_of(&self, form: PlotForm) -> Option<&RowLayout> {
        self.of(form).map(|(layout, _)| layout)
    }

    /// The expanded site of `form`, made once; `None` as [`Self::layout_of`]. Its stop ways end
    /// at the main entrance (one door a building); its dwellings' ways to the street
    /// (`RowSite::entrance_ways`) have no reader yet. O(1).
    pub fn site_of(&self, form: PlotForm) -> Option<&PlotSite> {
        self.of(form).map(|(_, site)| &site.site)
    }

    /// The first rung's need: growth's rectangle `W x D` and the pose's origin in it, the same
    /// at either end of the court (only the court moves, 21.4a step 3). O(1).
    pub fn need(&self) -> PlotNeed {
        let first = self.layout_of(PlotForm::of_side(DriveSide::Right));
        first.expect("every row takes the first rung").need()
    }
}

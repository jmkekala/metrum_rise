// SPDX-License-Identifier: GPL-3.0-or-later

//! A shop asset's generated plots, made once per asset (`docs/parcels.md` sections 21.4 and
//! 21.16): the recipe's inputs, the layout of each form it takes (round P13t: the setback run's
//! step, and one gate for a docked shop) and its site in the manifest's types. A layout depends
//! on the asset and the form alone; they are made at the asset's registration
//! (`AssetPlots::read`, which an asset reload runs again) and every shop on a generated plot
//! borrows its form's.

use super::{ShopInputs, ShopLayout, ShopRefusal, ShopSite};
use crate::assets::AssetEntry;
use crate::simulation::buildings::allocator::main_entrance_anchor;
use crate::simulation::parcels::plot::door_paths::DoorPaths;
use crate::assets::asset::PlotNeed;
use crate::simulation::parcels::plot::{COURT_FORMS, DriveSide, PlotForm};

/// A shop asset's generated plots: its inputs and, for each form it takes, the layout and its
/// expanded site, indexed by [`PlotForm::index`]` / 2` (the right side's forms; on the heap).
#[derive(Clone, Debug)]
pub struct ShopPlot {
    /// The recipe's inputs of the asset.
    pub inputs: ShopInputs,
    /// The walked doors other than the main entrance and the walls their paths are tested
    /// against (round P13m).
    pub paths: DoorPaths,
    forms: Box<[Option<(ShopLayout, ShopSite)>; COURT_FORMS]>,
}

impl ShopPlot {
    /// The asset's plots: [`ShopInputs::read`] with `workers` places, then the layout and its
    /// site of each form the shop takes ([`ShopLayout::of_form`]), with its lane joint (round
    /// P13p), the paths to its other walked doors (round P13m) and the paving of a recess its bay
    /// stands in (`PARCEL-87`). `O(parts + anchors + wall
    /// points + places)`, once per asset; allocates the sites.
    pub fn read(entry: &AssetEntry, workers: u32) -> Result<ShopPlot, ShopRefusal> {
        let inputs = ShopInputs::read(entry, workers)?;
        let main = main_entrance_anchor(&entry.manifest.anchors);
        let paths = DoorPaths::read(entry, inputs.front, |a| !main.is_some_and(|m| std::ptr::eq(a, m)));
        Ok(Self::laid(inputs, paths))
    }

    /// The plots of `inputs` without another walked door, as [`Self::read`] makes them from an
    /// asset (tests by coordinates).
    #[cfg(test)]
    pub(crate) fn of_inputs(inputs: ShopInputs) -> ShopPlot {
        Self::laid(inputs, DoorPaths::default())
    }

    fn laid(inputs: ShopInputs, paths: DoorPaths) -> ShopPlot {
        let forms = std::array::from_fn(|i| {
            let layout = ShopLayout::of_form(&inputs, PlotForm::of_index(2 * i))?;
            let mut site = layout.to_site(&inputs);
            layout.lane_joint_into(&mut site);
            let laid = layout.door_paths(&paths, &mut site);
            layout.recess_into(&laid, &mut site);
            Some((layout, site))
        });
        ShopPlot {
            inputs,
            paths,
            forms: Box::new(forms),
        }
    }

    // The layout and site of `form`, when the shop takes it.
    fn of(&self, form: PlotForm) -> Option<&(ShopLayout, ShopSite)> {
        (form.side() == DriveSide::Right)
            .then(|| self.forms[form.index() / 2].as_ref())
            .flatten()
    }

    /// The layout of the first rung, round P13e2's. O(1).
    pub fn layout(&self) -> &ShopLayout {
        &self.first().0
    }

    /// The layout of `form`; `None` for a form the shop does not take. O(1).
    pub fn layout_of(&self, form: PlotForm) -> Option<&ShopLayout> {
        self.of(form).map(|(layout, _)| layout)
    }

    /// The expanded site of the first rung, made once. O(1).
    pub fn site(&self) -> &ShopSite {
        &self.first().1
    }

    /// The expanded site of `form`, made once; `None` as [`Self::layout_of`]. O(1).
    pub fn site_of(&self, form: PlotForm) -> Option<&ShopSite> {
        self.of(form).map(|(_, site)| site)
    }

    // The first rung's layout and site, which every shop takes.
    fn first(&self) -> &(ShopLayout, ShopSite) {
        self.forms[0].as_ref().expect("every shop takes the first rung")
    }

    /// Whether the shop has a dock, so its ladder joins its cars to the dock's gate. O(1).
    pub fn docked(&self) -> bool {
        self.inputs.dock.is_some()
    }

    /// The first rung's need: growth's rectangle `W x D` and the pose's origin in it. O(1).
    pub fn need(&self) -> PlotNeed {
        self.layout().need()
    }
}

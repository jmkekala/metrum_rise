// SPDX-License-Identifier: GPL-3.0-or-later

//! Generated plots for industry (`PARCEL-13` round P13g1, `docs/parcels.md` section 21.4): the
//! industry recipe. A factory grown on a parcel takes no authored site: the shop recipe's court
//! of parking places stands in front of it (`plot/court.rs`), and each loading door gets its
//! truck yard, generated: on a side face an apron (a lane straight in from the curb, the bay
//! square to the wall and the truck's turn envelope beside it), on the front face the shop
//! recipe's dock lane. Everything is laid out by fixed integer steps in one recipe rectangle
//! `R`, found by the kernel's building-rectangle test as the house and shop recipes' are.
//!
//! The steps, in the frame of the asset's plot need (`a` along the street from `R`'s left street
//! corner seen from the street, `b` back from `R`'s street line, millimetres):
//!
//! 1. **The court's size** ([`IndustryLayout::make`]): the shop recipe's step 1.
//! 2. **The front gap** `Fs`: the court's depth; the front dock lane's least length; each side
//!    door far enough back that its yard starts at the setback run.
//! 3. **Across**: the court centred on the building (or beside a front lane), kept off the face
//!    a side apron stands on; `R` the hull of the building with an apron on each side face, the
//!    court, the lanes and the side yards, with 2 m at each side, and the back yard behind.
//! 4. **The rectangle** ([`plot_industry_on`]): `R` by [`rect_fit_room_longest`], centred in
//!    its room.
//! 5. to 8. **The court, the docks, the paving and the ways** ([`IndustryLayout`]), made from
//!    the asset alone. The paving is one connected area (round P13n, the user's rule): the court,
//!    the lanes and the turning yard joined by the yard, one rectangle of asphalt from the court's
//!    rows to the back yard over the box and its aprons.
//! 9. **The border**: the house recipe's step 8 unchanged ([`super::border::border_stretches`]).
//! 10. **The land left over** takes the open planting: nothing here.
//!
//! The truck's way to a side dock is the lot proof's stage A (`parking/validation.rs`
//! `validate_bay`), unchanged: the gate's road connection, the approach one truck lead inside the
//! gate, the aisle point one truck lead before the bay (level with the loading door, where the
//! truck's square turn envelope stands), the stop. No authored route, no exit (the truck backs in,
//! `tail_in`, and leaves forward the way it came). Nothing is chosen and nothing is saved beyond
//! the built parcel's rectangle. Integers throughout; the float reads are in
//! [`IndustryInputs::read`] and the one conversion out in [`IndustryLayout::to_site`]. The running
//! game reads a factory's plot through [`IndustryPlot`], made once per asset (round P13g2, 21.17).

mod inputs;
mod layout;
mod plot;
#[cfg(test)]
mod price;
mod site;
#[cfg(test)]
pub(crate) mod tests;

pub use inputs::IndustryInputs;
pub use layout::{DockFace, IndustryDock, IndustryLayout};
pub use plot::IndustryPlot;

use super::super::place::{PlacedSite, Plot, SavedSite};
use super::super::rect::RectScratch;
#[cfg(doc)]
use super::super::rect::rect_fit_room_longest;
use super::first_taken;

/// The truck's lead (`CLASS_TABLE`'s freight row, `lead`): how far inside a gate its approach
/// lies, and how far before a bay's entry edge the aisle point the lot proof derives, millimetres.
pub const TRUCK_LEAD_MM: i64 = 4_250;
/// The truck's turn envelope (`CLASS_TABLE`'s freight row, `turn_envelope`): the side of the
/// square, squared to the bay, the lot proof proves where the truck's way bends by more than
/// 15 degrees, millimetres.
pub const TURN_ENVELOPE_MM: i64 = 8_450;
/// How far a side apron reaches from its loading door along `a`: the bay (8,000), the lead to the
/// aisle point (4,250) and half the envelope centred there (4,225), millimetres.
pub const APRON_REACH_MM: i64 = super::shops::BAY_LENGTH_MM + TRUCK_LEAD_MM + TURN_ENVELOPE_MM / 2;
/// From a side door's gate to the door along `a`: the bay and the lead, so the gate stands on the
/// aisle point's line and the truck's way in is straight to it, millimetres.
pub const GATE_OFFSET_MM: i64 = super::shops::BAY_LENGTH_MM + TRUCK_LEAD_MM;
/// What a bay in a recess keeps clear of the door it stands against (`PARCEL-93`), millimetres. A
/// stated door lies on its wall's edge, and the lot proof takes any overlap of the bay with a wall
/// as a hit: a bay flush with the wall is refused wherever `f32` rounding of the two in the world
/// lays them over each other. 5 cm is what the proof already forgives for paving and other bays,
/// and holds the rounding (2 mm a coordinate) at 30 km from the origin.
pub const DOCK_WALL_CLEARANCE_MM: i64 = 50;
/// The asphalt apron along a side face no side yard stands beside (round P13n, the user's "each
/// door should have asphalt"): its width from the building box's face, millimetres. The yard
/// also covers the box itself, so a door recessed behind a face opens on paving too.
pub const APRON_MM: i64 = 2_000;
/// The back yard's depth behind the building box at the setback run's first step (round P13n, the
/// user's "the asphalt should be on the front and the backyard. even if there are no door at the
/// back"): the truck lane's width, millimetres. Each step of the run takes [`super::GAP_STEP_MM`]
/// of it, down to [`APRON_MM`] (`back_yard`).
pub const BACK_YARD_MM: i64 = super::shops::LANE_MM;

/// The back yard's depth in `form`: [`BACK_YARD_MM`] less [`super::GAP_STEP_MM`] a step of the
/// setback run, at least [`APRON_MM`], so a rung of the slope ladder deepens `R` by its longer
/// run less what the back yard gives up (round P13n). O(1).
pub(crate) fn back_yard(form: super::PlotForm) -> i64 {
    (BACK_YARD_MM - super::GAP_STEP_MM * i64::from(form.step())).max(APRON_MM)
}

/// Why a factory's plot is not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IndustryRefusal {
    /// The asset is not a building, or its frontage is not one of the four axes.
    NotAFactory,
    /// No mesh part has a box over 0.15 m tall, or an input is over a kilometre from the origin.
    NoBox,
    /// No single main entrance.
    NoDoor,
    /// The main entrance does not open on the front face.
    SideDoor,
    /// A loading door that is not served: two on one face, one on the front face with another,
    /// one behind the face it opens on, one wider than a bay, a front one whose lane would meet
    /// the main door's walk, or a side one whose apron would meet it.
    LoadingDoor,
    /// A loading door on the back face: a truck would need a lane round the building and a second
    /// turn behind it, which the recipe does not make.
    BackDoor,
    /// The court of places is wider than the building with an apron on both side faces.
    Court,
    /// No workers, or more than 255.
    Workers,
    /// The recipe rectangle fits no place at the plot's frontage.
    NoFit,
    /// The walk from the door to the box's face crosses a wall.
    NoWalk,
    /// A loading door on each side face: the recipe lays both yards, but the game's dock proof
    /// proves one arrival gate a building (`dock_ways`), so the game refuses the asset
    /// ([`IndustryPlot::read`]; 21.14 rule 8).
    TwoSideDocks,
}

impl IndustryRefusal {
    /// The refusal in plain words, as `metrum-game query lots` gives it.
    pub fn words(self) -> &'static str {
        match self {
            IndustryRefusal::NotAFactory => "not a building with a frontage on an axis",
            IndustryRefusal::NoBox => "no model box to place",
            IndustryRefusal::NoDoor => "no single main entrance",
            IndustryRefusal::SideDoor => "the main door does not open on the front face",
            IndustryRefusal::LoadingDoor => {
                "a loading door the industry recipe does not serve (two on one face, one on the \
                 front face with another, behind its face, wider than a bay, or too near the main \
                 door)"
            }
            IndustryRefusal::BackDoor => "a loading door on the back face",
            IndustryRefusal::Court => {
                "the court of places is wider than the building between two side yards"
            }
            IndustryRefusal::Workers => "no workers, or more than 255",
            IndustryRefusal::NoFit => "the recipe rectangle fits no place at the frontage",
            IndustryRefusal::NoWalk => "the walk from the door crosses a wall",
            IndustryRefusal::TwoSideDocks => {
                "a loading door on each side face: the game proves one truck gate a building"
            }
        }
    }
}

/// A factory's plot on a plot of land: the layout, and where it stands (`R`, its saved form and
/// the asset's pose, as section 18.1 places an authored site).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndustryOnLand {
    /// The layout in `R`'s frame.
    pub layout: IndustryLayout,
    /// `R` centred, its saved form and the pose of the asset with the layout's need.
    pub placed: PlacedSite,
}

/// The industry recipe on a plot of land without neighbours (`docs/parcels.md` section 21.4,
/// steps 1 to 8 and 10; step 9 needs the neighbours): the layout from the asset's inputs, the
/// recipe rectangle `W x D` found at the plot's frontage by [`rect_fit_room_longest`] and centred
/// in its room (its start halfway along the room, rounded down to the whole frame unit), and the
/// pose. A dead-end parcel is tried at its frontage, the cap, as any parcel. Refused with
/// [`IndustryRefusal::NoFit`] when `R` fits nowhere at the frontage.
///
/// The cost of one [`rect_fit_room_longest`] and `O(1)` for the rest; no allocation once `scratch`
/// has grown.
pub fn plot_industry_on(
    plot: &Plot<'_>,
    factory: &IndustryInputs,
    scratch: &mut RectScratch,
) -> Result<IndustryOnLand, IndustryRefusal> {
    plot_industry_on_where(plot, factory, |_| true, scratch)
}

/// [`plot_industry_on`] with the pose's next place (section 21.3 step 1, round P77-L1): each
/// place the fit finds, in its order, offered to `accept`; the first it takes, else the first
/// found (`super::plot_on_where`'s rule). Its cost for each place offered; no allocation once
/// `scratch` has grown.
pub fn plot_industry_on_where(
    plot: &Plot<'_>,
    factory: &IndustryInputs,
    accept: impl FnMut(&IndustryOnLand) -> bool,
    scratch: &mut RectScratch,
) -> Result<IndustryOnLand, IndustryRefusal> {
    let layout = IndustryLayout::make(factory);
    let need = layout.need();
    let make = |rect| {
        let saved = SavedSite::of(plot.origin, &rect);
        let pose = saved.pose(&need);
        IndustryOnLand {
            layout,
            placed: PlacedSite { rect, saved, pose },
        }
    };
    first_taken(plot, (need.width, need.depth), make, accept, scratch)
        .ok_or(IndustryRefusal::NoFit)
}

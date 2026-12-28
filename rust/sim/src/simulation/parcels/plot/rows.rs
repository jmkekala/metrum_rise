// SPDX-License-Identifier: GPL-3.0-or-later

//! Generated plots for row houses (`PARCEL-13` round P13r1, `docs/parcels.md` section 21.4a):
//! the row-house recipe. A row house grown on a parcel (residential medium, a joined plot of house
//! land) takes no authored site: the shop recipe's court of places stands in front of one end of
//! the row, entered by one car Driveway, and a front path runs along the row's face from the court
//! to every dwelling's door; everything is laid out by fixed integer steps in one recipe rectangle
//! `R`, found by the kernel's building-rectangle test as the house recipe's is.
//!
//! The steps, in the frame of the asset's plot need (`a` along the street from `R`'s left street
//! corner seen from the street, `b` back from `R`'s street line, millimetres):
//!
//! 1. **The court's size** ([`RowLayout::make`]): one column of places for one household, else
//!    two beside one aisle, `r = ceil(m / c)` rows, for `m` = the households (at most ten).
//! 2. **The front gap** `Fs`: the court's depth.
//! 3. **Across**: the court flush with one end of the row, the front path over the court and every
//!    door; `R` their hull with 2 m at each side, the same for both ends.
//! 4. **The rectangle** ([`plot_row_on`]): `R` by [`rect_fit_room_longest`], centred in its
//!    room, as the house recipe's step 1; the court's end by the house recipe's drive side
//!    ([`drive_side`]).
//! 5. to 8. **The court, the paving, the porches and the ways** ([`RowLayout`]), made from the
//!    asset and the court's end alone.
//! 9. **The border**: the house recipe's step 8 unchanged ([`super::border::border_stretches`]).
//! 10. **The land left over** takes the open planting: nothing here.
//!
//! The choice is the court's end, kept as the house recipe's drive side bit (0 right, 1 left),
//! and on a slope the setback run's step in bits 2 and 3 (round P13r2, [`RowLayout::of_form`]).
//! Integers throughout; the float reads are in [`RowInputs::read`] and the one conversion out in
//! [`RowLayout::to_site`]. Wired in round P13r2: a row house asset's plots are made once, at its
//! registration ([`RowPlot`]), and growth places a residential-medium building on a parcel or a
//! joined plot by [`plot_row_on`].

mod inputs;
mod layout;
mod plot;
#[cfg(test)]
mod price;
mod site;
#[cfg(test)]
pub(super) mod fixtures;
#[cfg(test)]
pub(super) mod tests;

pub use inputs::RowInputs;
pub use layout::RowLayout;
pub use plot::RowPlot;
pub use site::RowSite;

use super::super::place::{PlacedSite, Plot, SavedSite};
use super::super::rect::RectScratch;
#[cfg(doc)]
use super::super::rect::rect_fit_room_longest;
use super::first_taken;
use super::{DoorFace, drive_side};

/// The land behind the row's box, millimetres: the pad's tie-in inset (`site/derive.rs`
/// `lot_support_inset_m`), less than the house recipe's 3 m rear gap since a row house's model
/// holds its back gardens inside its box (*for review*).
pub const ROW_REAR_GAP_MM: i64 = 2_000;
/// The most households a row house's court serves, one place each: two columns of five rows
/// beside one aisle, so one gate from the street (*for review*).
pub const ROW_PLACES_MAX: u8 = 10;

/// Why a row house's plot is not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowRefusal {
    /// The asset is not a building, or its frontage is not one of the four axes.
    NotARow,
    /// No mesh part has a box over 0.15 m tall, or an input is over a kilometre from the origin.
    NoBox,
    /// No single main entrance.
    NoDoor,
    /// The main entrance does not open on the front face.
    SideDoor,
    /// An entrance the recipe does not serve: more entrances than households, one not opening on
    /// the front face, one standing more than half a walk in front of the box's face, or two whose
    /// porches would meet (under a walk's width apart along the face).
    Entrance,
    /// No households, or more than [`ROW_PLACES_MAX`].
    Households,
    /// The recipe rectangle fits no place at the plot's frontage.
    NoFit,
    /// The walk from a door to the box's face crosses a wall.
    NoWalk,
    /// A saved byte that names neither end.
    BadSaved,
}

impl RowRefusal {
    /// The refusal in plain words, as `metrum-game query lots` gives it.
    pub fn words(self) -> &'static str {
        match self {
            RowRefusal::NotARow => "not a building with a frontage on an axis",
            RowRefusal::NoBox => "no model box to place",
            RowRefusal::NoDoor => "no single main entrance",
            RowRefusal::SideDoor => "the main door does not open on the front face",
            RowRefusal::Entrance => {
                "an entrance the row-house recipe does not serve (more than the households, not \
                 on the front face, in front of it, or too near another)"
            }
            RowRefusal::Households => "no households, or more than ten",
            RowRefusal::NoFit => "the recipe rectangle fits no place at the frontage",
            RowRefusal::NoWalk => "the walk from a door crosses a wall",
            RowRefusal::BadSaved => "a saved court end that is neither end",
        }
    }
}

/// A row house's plot on a plot of land: the layout, and where it stands (`R`, its saved form
/// and the asset's pose, as section 18.1 places an authored site).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowOnLand {
    /// The layout in `R`'s frame, its court at the end step 4 chose.
    pub layout: RowLayout,
    /// `R` centred, its saved form and the pose of the asset with the layout's need.
    pub placed: PlacedSite,
}

/// The row-house recipe on a plot of land without neighbours (`docs/parcels.md` section 21.4a,
/// steps 1 to 8 and 10; step 9 needs the neighbours): the recipe rectangle `W x D` found at the
/// plot's frontage by [`rect_fit_room_longest`] and centred in its room (its start halfway along
/// the room, rounded down to the whole frame unit), the court's end by the house recipe's drive
/// side for a front door ([`drive_side`]: away from a corner, else the hash of `key` and
/// `generation`), and the layout and pose. `R`'s size is the same for both ends, so the end is
/// chosen after the fit. A dead-end parcel is tried at its frontage, the cap, as any parcel.
/// Refused with [`RowRefusal::NoFit`] when `R` fits nowhere at the frontage.
///
/// The cost of one [`rect_fit_room_longest`], `O(n)` for the court's end on the plot's `n` edges
/// and `O(1)` for the rest; no allocation once `scratch` has grown.
pub fn plot_row_on(
    plot: &Plot<'_>,
    key: u64,
    generation: u32,
    row: &RowInputs,
    scratch: &mut RectScratch,
) -> Result<RowOnLand, RowRefusal> {
    plot_row_on_where(plot, key, generation, row, |_| true, scratch)
}

/// [`plot_row_on`] with the pose's next place (section 21.3 step 1, round P77-L1): each place
/// the fit finds, in its order, with its court's end, offered to `accept`; the first it takes,
/// else the first found (`super::plot_on_where`'s rule). Its cost for each place offered; no
/// allocation once `scratch` has grown.
pub fn plot_row_on_where(
    plot: &Plot<'_>,
    key: u64,
    generation: u32,
    row: &RowInputs,
    accept: impl FnMut(&RowOnLand) -> bool,
    scratch: &mut RectScratch,
) -> Result<RowOnLand, RowRefusal> {
    let make = |rect| {
        let end = drive_side(DoorFace::Front, plot, &rect, key, generation);
        let layout = RowLayout::make(row, end);
        let saved = SavedSite::of(plot.origin, &rect);
        let pose = saved.pose(&layout.need());
        RowOnLand {
            layout,
            placed: PlacedSite { rect, saved, pose },
        }
    };
    first_taken(plot, row.recipe_size(), make, accept, scratch).ok_or(RowRefusal::NoFit)
}

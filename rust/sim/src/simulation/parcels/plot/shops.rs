// SPDX-License-Identifier: GPL-3.0-or-later

//! Generated plots for shops (`PARCEL-13` round P13e1, `docs/parcels.md` section 21.4): the
//! shop recipe. A shop grown on a parcel takes no authored site: a court of parking places
//! stands in front of it, a dock lane runs straight from the curb to its loading door when it
//! has one, and everything is laid out by fixed integer steps in one recipe rectangle `R`, found
//! by the kernel's building-rectangle test as the house recipe's is.
//!
//! The steps, in the frame of the asset's plot need (`a` along the street from `R`'s left street
//! corner seen from the street, `b` back from `R`'s street line, millimetres):
//!
//! 1. **The court's size** ([`ShopLayout::make`]): `c = ceil(m / 5)` columns of places, `r =
//!    ceil(m / c)` rows, `ceil(c / 2)` aisles.
//! 2. **The front gap** `Fs`: the court's depth, or the dock lane's least length, the larger.
//! 3. **Across**: the court centred on the building, or beside the dock lane on the main door's
//!    side; `R` the hull of the building, the court and the lane with 2 m at each side.
//! 4. **The rectangle** ([`plot_shop_on`]): `R` by [`rect_fit_room_longest`], centred in its
//!    room, as the house recipe's step 1.
//! 5. to 8. **The court, the dock, the paving and the ways** ([`ShopLayout`]), made from the
//!    asset alone.
//! 9. **The border**: the house recipe's step 8 unchanged ([`super::border::border_stretches`]).
//! 10. **The land left over** takes the open planting: nothing here.
//!
//! A gas station, a shop whose box holds lanes along the street, takes the **forecourt variant**
//! (`PARCEL-83`, `forecourt`): the box's street edge stands on the setback run, a gate at each of
//! its ends, the court's one column beside the left one, and places at the pumps.
//!
//! No drive side: the court and the lane are fixed by the doors, so nothing is chosen and nothing
//! is saved beyond the built parcel's rectangle. Integers throughout; the float reads are in
//! [`ShopInputs::read`] and the one conversion out in [`ShopLayout::to_site`]. Wired in round
//! P13e2: a shop asset's plot is made once, at its registration ([`ShopPlot`]), and growth
//! places a commercial-low building on a parcel by [`plot_shop_on`].

mod forecourt;
#[cfg(any(test, feature = "test-support"))]
pub mod forecourt_fixtures;
#[cfg(test)]
pub(crate) mod forecourt_tests;
mod inputs;
mod layout;
mod plot;
#[cfg(any(test, feature = "test-support"))]
pub(super) mod price_fixtures;
#[cfg(test)]
pub(super) mod price;
mod site;
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
#[cfg(test)]
pub(crate) mod tests;

pub use forecourt::{LANES_MAX, PUMPS_MAX};
pub(super) use forecourt::Forecourt;
pub use inputs::ShopInputs;
pub use layout::{ShopLayout, ShopSurface};
pub use plot::ShopPlot;
pub(super) use layout::SETBACK_RUN_MM;
pub(super) use inputs::{
    DEFAULT_BAY_LENGTH_M, LIMIT_MM, building_box, dock_recess, faces_front, meets_walls, mm,
};
pub use site::ShopSite;

use super::super::place::{PlacedSite, Plot, SavedSite};
use super::super::rect::RectScratch;
#[cfg(doc)]
use super::super::rect::rect_fit_room_longest;
use super::first_taken;

/// The most rows of places a column takes: a court of five rows (17,500 deep) is about the front
/// gap the dock lane needs anyway ([`DOCK_REACH_MM`]), so a court never makes a docked shop
/// stand further back than its dock does. *For review.*
pub const ROWS_MAX: i64 = 5;
/// A court's aisle: 6 m, straight in from the curb, one car Driveway as wide on the street line.
pub const AISLE_MM: i64 = 6_000;
/// A column of places beside an aisle: one place's length, millimetres.
pub const COLUMN_MM: i64 = 5_000;
/// The land between the last row of places and the building's front face, millimetres: room
/// for the car's turning envelope into the last row (its square reaches 2,425 past the row's
/// middle) and the front path.
pub const FRONT_ROOM_MM: i64 = 1_250;
/// The dock lane's width: a freight Driveway over the truck's 4.0 m gate (`CLASS_TABLE`).
pub const LANE_MM: i64 = 4_500;
/// The width between the dock lane and the court, millimetres: the design outline's `5,100 -
/// 4,500` (a 5.1 m lane allotment holding the 4.5 m lane), held by no proof (the truck's
/// corridors and the bay lie inside the lane, the places' inside the court, the Driveways on the
/// street line apart). Paved since round P13p ([`ShopLayout::lane_joint`]), so the court stays
/// where it stood and `R` does not change.
pub const LANE_GAP_MM: i64 = 600;
/// A loading bay's width, and the widest loading door a dock serves, millimetres.
pub const BAY_WIDTH_MM: i64 = 3_500;
/// A loading bay's length: the truck's body (`CLASS_TABLE`'s least bay), millimetres.
pub const BAY_LENGTH_MM: i64 = 8_000;
/// What a bay in a recess keeps clear of the door it stands against (`PARCEL-93`), millimetres. A
/// stated door lies on its wall's edge, and the lot proof takes any overlap of the bay with a wall
/// as a hit: a bay flush with the wall is refused wherever `f32` rounding of the two in the world
/// lays them over each other. 5 cm is what the proof already forgives for paving and other bays,
/// and holds the rounding (2 mm a coordinate) at 30 km from the origin.
pub const DOCK_WALL_CLEARANCE_MM: i64 = 50;
/// The dock lane's least length from the gate to the loading door, millimetres: the truck's lead
/// to its approach (4,250), its lead before the bay (4,250), the bay (8,000) and 500 between
/// the approach and the aisle point, so the truck's way in is one straight line with no bend.
pub const DOCK_REACH_MM: i64 = 17_000;

/// Why a shop's plot is not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShopRefusal {
    /// The asset is not a building, or its frontage is not one of the four axes.
    NotAShop,
    /// No mesh part has a box over 0.15 m tall, or an input is over a kilometre from the origin.
    NoBox,
    /// No single main entrance.
    NoDoor,
    /// The main entrance does not open on the front face.
    SideDoor,
    /// More than one loading door; one not on the front face, behind the box's face or wider
    /// than a bay; or one whose lane would meet the main door's walk.
    LoadingDoor,
    /// No workers, or more than 255.
    Workers,
    /// The recipe rectangle fits no place at the plot's frontage.
    NoFit,
    /// The walk from the door to the box's face crosses a wall.
    NoWalk,
    /// Lanes along the street through the box ([`ShopInputs::read`]'s forecourt) the recipe does
    /// not serve: they disagree in direction, do not span the box, overlap or run into the front
    /// path; no place at a pump island, or too many; or more places than its one column holds.
    Forecourt,
}

impl ShopRefusal {
    /// The refusal in plain words, as `metrum-game query lots` gives it.
    pub fn words(self) -> &'static str {
        match self {
            ShopRefusal::NotAShop => "not a building with a frontage on an axis",
            ShopRefusal::NoBox => "no model box to place",
            ShopRefusal::NoDoor => "no single main entrance",
            ShopRefusal::SideDoor => "the main door does not open on the front face",
            ShopRefusal::LoadingDoor => {
                "a loading door the shop recipe does not serve (more than one, not on the front \
                 face, behind it, wider than a bay, or too near the main door)"
            }
            ShopRefusal::Workers => "no workers, or more than 255",
            ShopRefusal::NoFit => "the recipe rectangle fits no place at the frontage",
            ShopRefusal::NoWalk => "the walk from the door crosses a wall",
            ShopRefusal::Forecourt => {
                "a forecourt the shop recipe does not serve (lanes that disagree or do not span \
                 the building, no pump island beside a lane, or more than five workers)"
            }
        }
    }
}

/// A shop's plot on a plot of land: the layout, and where it stands (`R`, its saved form and
/// the asset's pose, as section 18.1 places an authored site).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShopOnLand {
    /// The layout in `R`'s frame.
    pub layout: ShopLayout,
    /// `R` centred, its saved form and the pose of the asset with the layout's need.
    pub placed: PlacedSite,
}

/// The shop recipe on a plot of land without neighbours (`docs/parcels.md` section 21.4,
/// steps 1 to 8 and 10; step 9 needs the neighbours): the layout from the asset's inputs, the
/// recipe rectangle `W x D` found at the plot's frontage by [`rect_fit_room_longest`] and centred
/// in its room (its start halfway along the room, rounded down to the whole frame unit), and the
/// pose. A dead-end parcel is tried at its frontage, the cap, as any parcel. Refused with
/// [`ShopRefusal::NoFit`] when `R` fits nowhere at the frontage.
///
/// The cost of one [`rect_fit_room_longest`] and `O(1)` for the rest; no allocation once `scratch`
/// has grown.
pub fn plot_shop_on(
    plot: &Plot<'_>,
    shop: &ShopInputs,
    scratch: &mut RectScratch,
) -> Result<ShopOnLand, ShopRefusal> {
    plot_shop_on_where(plot, shop, |_| true, scratch)
}

/// [`plot_shop_on`] with the pose's next place (section 21.3 step 1, round P77-L1): each place
/// the fit finds, in its order, offered to `accept`; the first it takes, else the first found
/// (`super::plot_on_where`'s rule). Its cost for each place offered; no allocation once
/// `scratch` has grown.
pub fn plot_shop_on_where(
    plot: &Plot<'_>,
    shop: &ShopInputs,
    accept: impl FnMut(&ShopOnLand) -> bool,
    scratch: &mut RectScratch,
) -> Result<ShopOnLand, ShopRefusal> {
    let layout = ShopLayout::make(shop);
    let need = layout.need();
    let make = |rect| {
        let saved = SavedSite::of(plot.origin, &rect);
        let pose = saved.pose(&need);
        ShopOnLand {
            layout,
            placed: PlacedSite { rect, saved, pose },
        }
    };
    first_taken(plot, (need.width, need.depth), make, accept, scratch).ok_or(ShopRefusal::NoFit)
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Generated plots (`PARCEL-13` round P13a, `docs/parcels.md` section 21.3): the house recipe.
//! A house grown on a parcel takes no authored site: its plot is laid out by fixed integer
//! steps in one recipe rectangle `R`, found by the kernel's building-rectangle test.
//!
//! The steps, in the frame of the asset's plot need (`a` along the street from `R`'s left street
//! corner seen from the street, `b` back from `R`'s street line, millimetres):
//!
//! 1. **The rectangle** ([`plot_on`]): `W = S + w + Bd + C` by `D = F + d + K` for the building
//!    box `w x d`, found by [`rect_fit_room_longest`] and centred in the room the search found.
//! 2. **The drive side** ([`DriveSide`]): a side door's side; else away from a corner; else a hash
//!    of the plot's free key and generation. The one choice saved.
//! 3. to 7. **The layout** ([`PlotLayout`]): the building, the drive's band, its paving, the
//!    places, the walk and the ways, made from the asset and the drive side alone.
//! 8. **The border** ([`border::border_stretches`]): rows on the plot's edges, a stretch shared
//!    with a lower built id left to it.
//! 9. **The land left over** takes the yard props ([`yard_props`]) and the garden planting
//!    ([`garden`]) of the back yard, then the open planting. A shop's plot takes the lot props
//!    ([`lot_props`]) in the slots its layout knows.
//!
//! Integers throughout. Three reads of floats ([`HouseInputs::read`]: the building box, the door,
//! the walls the walk is tested against) and one conversion out ([`PlotLayout::to_site`]).
//! Wired in round P13c: a house asset's plots are made once, at its registration
//! ([`HousePlot`]), and growth places a residential-low building on a parcel by [`plot_on`].
//! Made general in round P13e2: the land uses with a recipe and an asset's plots for its recipe
//! ([`Recipe`], [`AssetPlots`], [`PlotChoice`]), the shop recipe the second row.

pub mod border;
#[cfg(test)]
pub(crate) mod corner_tests;
mod court;
pub mod fence;
pub mod garden;
pub mod lot_props;
pub mod yard_props;
pub mod door_paths;
mod form;
mod house;
pub mod industry;
mod inputs;
mod layout;
#[cfg(test)]
mod paved;
#[cfg(test)]
mod price;
#[cfg(test)]
mod realism;
mod recipe;
pub mod rows;
mod site;
pub mod shops;
#[cfg(test)]
mod tests;

pub use form::{
    COURT_FORMS, COURT_LADDER_RUNGS, GAP_STEP_MM, LADDER_RUNGS, MAX_GAP_STEP, PlotForm,
    STREET_LINE_SALT, STREET_LINES, Walk, court_ladder, ladder, line_of_key, street_line,
    street_side_key,
};
pub use house::HousePlot;
pub use inputs::HouseInputs;
pub use layout::PlotLayout;
pub use recipe::{AssetPlots, BorderKind, PlotChoice, PlotOn, PlotRefusal, PlotsKey, RECIPES, Recipe};
pub use site::PlotSite;

use super::geom::{cross, dot, inside_land, sub};
use super::types::Point;
use crate::assets::asset::PlotNeed;
use super::hash::mix;
use super::place::{PlacedSite, Plot, SavedSite};
use super::rect::{
    FoundRect, RectScratch, rect_depth_room, rect_fit_room_longest_where, rect_start_nearest,
};
#[cfg(doc)]
use super::rect::rect_fit_room_longest;
use super::types::BlockInput;

/// Side gap: the least land between the building's walls and the side line away from the
/// drive, millimetres.
pub const SIDE_GAP_MM: i64 = 2_000;
/// Band clearance: the least land between the drive's band and the side line beside it, the
/// pad's tie-in inset (`site/derive.rs` `lot_support_inset_m`), millimetres.
pub const BAND_CLEARANCE_MM: i64 = 2_000;
/// The least front gap: the land between `R`'s street line and the building's front face,
/// millimetres. Growth's legality test asks for the recipe rectangle at this gap; a plot stands
/// at its street's line or further back where its slope needs it and its depth allows (21.3,
/// step 1, round P13s), in steps of [`GAP_STEP_MM`].
pub const FRONT_GAP_MM: i64 = 6_000;
/// The landing: the entrance support length and margin (`site/derive.rs`), millimetres. The
/// paving within it of the building's front is on the pad; in front of it, a setback ramp.
pub const LANDING_MM: i64 = 2_250;
/// Rear gap behind the building, millimetres.
pub const REAR_GAP_MM: i64 = 3_000;
/// A parking place's width across the band, millimetres.
pub const PLACE_WIDTH_MM: i64 = 2_500;
/// A parking place's length, millimetres.
pub const PLACE_LENGTH_MM: i64 = 5_000;
/// The band's width beyond its places: 250 mm at each side, millimetres.
pub const BAND_MARGIN_MM: i64 = 500;
/// A walk's width, millimetres.
pub const WALK_WIDTH_MM: i64 = 1_200;
/// How far the front court reaches past a front door's middle, away from the drive (*for
/// review*), millimetres; never past the building box's face.
pub const COURT_PAST_DOOR_MM: i64 = 1_200;
/// How far a side door's court reaches across the building's front from its face beside the
/// drive (*for review*), millimetres; never past the box's other face.
pub const COURT_SIDE_REACH_MM: i64 = 3_000;
/// How far a door may stand inside the wall ring it opens in (a porch's recess, an authored
/// position a little inside the wall) before the walk test of step 6 starts, millimetres.
pub const DOOR_RECESS_MM: i64 = 600;
/// The least strip of ground between two paved pieces of a generated plot (round P13p, the
/// user's rule of 2026-12-09, `docs/parcels.md` section 21.2): every paved surface of a plot is
/// part of one connected paved area that reaches the street, joined by shared edges of real
/// length, and no strip of ground narrower than this lies between two paved pieces; ground
/// between paving and the building's own walls is not the rule's. The land beyond every yard
/// (the pad's tie-in inset, [`BAND_CLEARANCE_MM`]), in which the border's hedge stands: the
/// factory yard's round took the same width. Millimetres.
pub const GROUND_STRIP_MM: i64 = 2_000;
/// The fixed constant of the drive side's hash, rule (iii) of step 2.
pub const DRIVE_SALT: u64 = 0x4452_4956_455F_5349;

/// Why a house's plot is not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refusal {
    /// The asset is not a building, or its frontage is not one of the four axes.
    NotAHouse,
    /// No mesh part has a box over 0.15 m tall, or the box is over a kilometre from the origin.
    NoBox,
    /// No single main entrance.
    NoDoor,
    /// The main entrance faces away from the street (21.3, input 2).
    BackDoor,
    /// No households, or more than 255.
    Households,
    /// The recipe rectangle fits no place at the plot's frontage.
    NoFit,
    /// The walk from the door to the box's face crosses a wall (21.3, step 6).
    NoWalk,
    /// A saved drive side byte that is neither side.
    BadSaved,
}

impl Refusal {
    /// The refusal in plain words, as `metrum-game query lots` gives it.
    pub fn words(self) -> &'static str {
        match self {
            Refusal::NotAHouse => "not a building with a frontage on an axis",
            Refusal::NoBox => "no model box to place",
            Refusal::NoDoor => "no single main entrance",
            Refusal::BackDoor => "the main door faces away from the street",
            Refusal::Households => "no households, or more than 255",
            Refusal::NoFit => "the recipe rectangle fits no place at the frontage",
            Refusal::NoWalk => "the walk from the door crosses a wall",
            Refusal::BadSaved => "a saved drive side that is neither side",
        }
    }
}

/// The side of `R`, seen from the street, the drive's band stands on. Saved as one byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DriveSide {
    /// The band on `R`'s right, at high `a`; the building at the left.
    Right = 0,
    /// The band on `R`'s left, at low `a`: every rectangle of the right's mirrored, `a -> W - a`,
    /// the building box placed, never mirrored.
    Left = 1,
}

impl DriveSide {
    /// The saved byte: 0 right, 1 left.
    pub fn byte(self) -> u8 {
        self as u8
    }

    /// The side of a saved byte; `None` for any other byte.
    pub fn from_byte(byte: u8) -> Option<DriveSide> {
        match byte {
            0 => Some(DriveSide::Right),
            1 => Some(DriveSide::Left),
            _ => None,
        }
    }
}

/// The face of the building box the main door opens on, seen from the street.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DoorFace {
    /// The front face: the door's forward `(fa, fb)` has `-fb >= |fa|`.
    Front = 0,
    /// The right face, `fa > 0`.
    Right = 1,
    /// The left face, `fa < 0`.
    Left = 2,
}

/// A house's plot on a plot of land: the layout, and where it stands (the recipe rectangle,
/// its saved form and the asset's pose, as section 18.1 places an authored site).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlotOnLand {
    /// The layout in `R`'s frame, at the ladder's first rung: the street's line with the own
    /// walk.
    pub layout: PlotLayout,
    /// `R` centred, its saved form and the pose of the asset with the layout's need.
    pub placed: PlacedSite,
    /// The street's line in steps over [`FRONT_GAP_MM`], limited by `top`.
    pub line: u8,
    /// The most steps the parcel's depth's room allows at `R`'s place, at most
    /// [`MAX_GAP_STEP`].
    pub top: u8,
}

/// The house recipe on a plot of land without neighbours (`docs/parcels.md` section 21.3,
/// steps 1 to 7 and 9; step 8 needs the neighbours, [`border::border_stretches`]): the recipe
/// rectangle `W x D` (at the least front gap) found at the plot's frontage by
/// [`rect_fit_room_longest`] and centred in its room, the drive side by step 2, the street's line
/// of the side it stands on ([`street_line`], from the block `streets` as its maker wrote it)
/// limited by the depth's room at that place ([`rect_depth_room`]), and the layout and pose of the
/// ladder's first rung (the line with the own walk). The other rungs stand on the same rectangle's
/// start ([`ladder`]); which one stands is the site's tests' answer, at placement.
///
/// `key` and `generation` are the plot's free key and its block's generation (`PlotToBuild`),
/// read by the drive side's hash only. A dead-end parcel is tried at its frontage, the cap, as
/// any parcel. Refused with [`Refusal::NoFit`] when `R` fits nowhere at the frontage.
///
/// The cost of one [`rect_fit_room_longest`] (`O(n log n)` a search, `2f + 1` searches and more for
/// a run of `f` frontage edges), `O(n)` for the drive side and the depth's room, `O(n + m)` for the
/// street's line on a block of `m` vertices and `O(1)` for the rest; no allocation once `scratch`
/// has grown.
pub fn plot_on(
    plot: &Plot<'_>,
    streets: &BlockInput,
    key: u64,
    generation: u32,
    house: &HouseInputs,
    scratch: &mut RectScratch,
) -> Result<PlotOnLand, Refusal> {
    plot_on_where(plot, streets, key, generation, house, |_| true, scratch)
}

/// [`plot_on`] with the pose's next place (`docs/parcels.md` section 21.3 step 1, round
/// P77-L1): each place the fit finds, in its own order, made into the plot as [`plot_on`]
/// makes it and offered to `accept`; the first it takes stands. When it takes none, the first
/// place found, which the caller's own test then refuses as before; [`plot_on`] is `accept`
/// taking every place.
///
/// [`plot_on`]'s cost for each place offered, the fit's searches at most once; no allocation
/// once `scratch` has grown.
pub fn plot_on_where(
    plot: &Plot<'_>,
    streets: &BlockInput,
    key: u64,
    generation: u32,
    house: &HouseInputs,
    accept: impl FnMut(&PlotOnLand) -> bool,
    scratch: &mut RectScratch,
) -> Result<PlotOnLand, Refusal> {
    let (w, d) = house.recipe_size();
    let make = |rect: FoundRect| {
        let side = drive_side(house.face(), plot, &rect, key, generation);
        // how many whole steps of gap the depth's room at R's place holds beyond R's own depth
        let spare = rect_depth_room(plot.polygon, &rect) - d;
        let top = (spare / GAP_STEP_MM).clamp(0, i64::from(MAX_GAP_STEP)) as u8;
        let line = street_line(streets, plot, &rect).min(top);
        let layout = PlotLayout::make(house, PlotForm::new(side, Walk::Own, line));
        let saved = SavedSite::of(plot.origin, &rect);
        let need = layout.need();
        let pose = saved.pose(&need);
        // the rectangle the plot stands on: R deepened to the line's gap at the same start, as
        // a load makes it again from the saved form
        let rect = saved.rect(&need);
        PlotOnLand {
            layout,
            placed: PlacedSite { rect, saved, pose },
            line,
            top,
        }
    };
    first_taken(plot, (w, d), make, accept, scratch).ok_or(Refusal::NoFit)
}

// The places of a generated plot (round P77-L1): `R` (`w x d`) found at the plot's frontage by
// the fit's searches in their order ([`rect_fit_room_longest_where`]), centred in each one's
// room, made into the recipe's plot by `make` and offered to `accept`. The first it takes, else
// the first made (whose refusal is the caller's), else `None` when `R` fits nowhere. The fit's
// searches at most once and `make` and `accept` per place found; no allocation once `scratch`
// has grown.
pub(super) fn first_taken<T: Copy>(
    plot: &Plot<'_>,
    (w, d): (i64, i64),
    mut make: impl FnMut(FoundRect) -> T,
    mut accept: impl FnMut(&T) -> bool,
    scratch: &mut RectScratch,
) -> Option<T> {
    let mut kept = None;
    let offer = |found: &FoundRect, room: i128| {
        // centred in the room: the start halfway along it, rounded down to the whole frame unit
        let mut rect = *found;
        rect.along += (room - rect.along) / 2;
        let on = make(rect);
        let taken = accept(&on);
        if taken || kept.is_none() {
            kept = Some(on);
        }
        taken
    };
    rect_fit_room_longest_where(plot.polygon, plot.front, (w, d), offer, scratch);
    kept
}

/// The drive side (`docs/parcels.md` section 21.3, step 2), the first rule that decides:
///
/// 1. a door on a side face: that side;
/// 2. a corner: a frontage edge of the plot *turns* when it and `R`'s frame direction do not run
///    together (`dot > 0` and `|cross| <= dot`, section 20.2's rule 1). If a turning edge lies
///    wholly at `t <= along` and none wholly at `t >= along + width` (`R`'s frame), the junction
///    is at `R`'s low-`t` end, its right seen from the street, and the drive goes left; the
///    mirror case right;
/// 3. otherwise the lowest bit of `mix(key ^ mix(generation ^ mix(DRIVE_SALT)))`: 0 right,
///    1 left.
///
/// `O(n)` for the plot's `n` edges.
pub fn drive_side(
    face: DoorFace,
    plot: &Plot<'_>,
    rect: &FoundRect,
    key: u64,
    generation: u32,
) -> DriveSide {
    match face {
        DoorFace::Right => return DriveSide::Right,
        DoorFace::Left => return DriveSide::Left,
        DoorFace::Front => {}
    }
    let (u, m) = (rect.dir, plot.polygon.len());
    let (mut low, mut high) = (false, false);
    for i in (0..m).filter(|&i| plot.front[i]) {
        let (a, b) = (plot.polygon[i], plot.polygon[(i + 1) % m]);
        let e = sub(b, a);
        let (c, k) = (cross(e, u), dot(e, u));
        if k > 0 && c.abs() <= k {
            continue;
        }
        let (ta, tb) = (dot(u, sub(a, rect.anchor)), dot(u, sub(b, rect.anchor)));
        low |= ta.max(tb) <= rect.along;
        high |= ta.min(tb) >= rect.along + rect.width;
    }
    match (low, high) {
        (true, false) => DriveSide::Left,
        (false, true) => DriveSide::Right,
        _ => {
            let bit = mix(key ^ mix(u64::from(generation) ^ mix(DRIVE_SALT))) & 1;
            if bit == 0 {
                DriveSide::Right
            } else {
                DriveSide::Left
            }
        }
    }
}

/// How far a setback surface's street end may lie from the plot's street edge on a generated
/// plot, millimetres (round P13u, `docs/parcels.md` section 21.3 step 1, the guard): the street
/// row of the border stands [`border::STREET_INSET_MM`] (750) inside the street edge and is cut
/// where it comes within 600 mm of the plot's paving (`yard_hedge::SURFACE_CLEAR_M`), so a street
/// end at most 1,350 mm off the edge has the row open across its whole width; 100 mm are kept
/// for the f32 metres of the site and the curb as the block samples it. Within it the verge
/// tuck (`site/derive.rs`) paves the rest to the road. `DrivewayOffStreet`'s 4 m, tightened for
/// a generated plot.
pub const STREET_END_REACH_MM: i64 = 1_250;

/// The farthest a street end of a setback surface (a drive, an aisle, a lane, a walk) of the
/// generated `site` lies from the street edge of `plot`, rounded up to the millimetre: each
/// vertex of a setback surface on `R`'s street line (`b = 0` in the layout's frame of `need`,
/// `R` being `rect`), placed in the block's frame (rounded to the millimetre), measured to the
/// nearest frontage edge of the plot. 0 for a site with no setback surface. What the guard
/// compares with [`STREET_END_REACH_MM`] (round P13u).
///
/// `O(v n)` for the surfaces' `v` vertices and the plot's `n` edges; no allocation.
pub fn street_end_gap(
    plot: &Plot<'_>,
    rect: &FoundRect,
    need: &PlotNeed,
    site: &PlotSite,
) -> i64 {
    let [fx, fz] = need.front.map(i64::from);
    let (u, l2) = (rect.dir, crate::simulation::parcels::geom::len2(rect.dir));
    let m = plot.polygon.len();
    let mut worst = 0;
    let vertices = (site.surfaces.iter())
        .filter(|surface| surface.setback)
        .flat_map(|surface| surface.vertices.iter());
    for v in vertices {
        // the asset-local point back in the layout's frame, PlotLayout::local_mm inverted
        let [x, z] = v.map(|c| (f64::from(c) * 1000.0).round() as i64);
        let (a, b) = (x * fz - z * fx + need.origin[0], -x * fx - z * fz + need.origin[1]);
        if b.abs() > 1 {
            continue;
        }
        // `a` runs against the frame's direction from R's high end; `b = 0` is R's street line
        let t = rect.along + rect.width - frame_units(a, l2);
        let h = rect.across;
        let num = [
            t * u[0] as i128 - h * u[1] as i128,
            t * u[1] as i128 + h * u[0] as i128,
        ];
        let p = [
            rect.anchor[0] + super::place::nearest_over(num[0], l2) as i64,
            rect.anchor[1] + super::place::nearest_over(num[1], l2) as i64,
        ];
        let gap = (0..m)
            .filter(|&i| plot.front[i])
            .map(|i| segment_distance(p, plot.polygon[i], plot.polygon[(i + 1) % m]))
            .min()
            .unwrap_or(i64::MAX);
        worst = worst.max(gap);
    }
    worst
}

// The least whole `r >= 0` with `r^2 >= a^2 l2`, the frame's size of `a` millimetres (as
// `rect_fit` sizes its rectangle); a negative `a` mirrored.
fn frame_units(a: i64, l2: i128) -> i128 {
    let v = (i128::from(a) * i128::from(a) * l2) as u128;
    let r = crate::simulation::parcels::geom::isqrt(v);
    let r = (if r * r < v { r + 1 } else { r }) as i128;
    if a < 0 { -r } else { r }
}

// The distance from `p` to the segment `a b`, rounded up to the millimetre. Exact in `i128`.
fn segment_distance(p: Point, a: Point, b: Point) -> i64 {
    use crate::simulation::parcels::geom::{isqrt, len2};
    let (e, q) = (sub(b, a), sub(p, a));
    let (l2, t) = (len2(e), dot(e, q));
    let d2 = if t <= 0 || l2 == 0 {
        len2(q)
    } else if t >= l2 {
        len2(sub(p, b))
    } else {
        // the square of the distance to the line, rounded up
        let c = cross(e, q);
        (c * c + l2 - 1) / l2
    };
    let r = isqrt(d2 as u128);
    (if r * r < d2 as u128 { r + 1 } else { r }) as i64
}

/// Whether the saved rectangle `saved` of a generated plot stands on a frame the round P13u
/// rule gives on its land `polygon` (world millimetres, counter-clockwise; the built parcel's):
/// the frame's anchor is a vertex of the polygon, and its direction is either the edge from it
/// or the chord from it to a later vertex over edges none of which turns against the chord
/// (`rect_fit_room`'s test). A chord over a run that turns (a rectangle stood on the chord round
/// a street corner before round P13u) does not stand: the building takes the missing-asset path
/// at a load or an asset reload (21.2's rebuild paths 2 and 3). An edge frame is not told apart
/// from a curb return's chord without the roads, so it stands. `O(n)` for the polygon's `n`
/// vertices; no allocation.
pub fn saved_frame_stands(polygon: &[Point], saved: &SavedSite) -> bool {
    let n = polygon.len();
    let anchor = [
        saved.anchor[0] + saved.block_origin[0],
        saved.anchor[1] + saved.block_origin[1],
    ];
    let Some(k) = polygon.iter().position(|&p| p == anchor) else {
        return false;
    };
    let Some(len) = (1..n).find(|&len| sub(polygon[(k + len) % n], anchor) == saved.dir) else {
        return false;
    };
    len == 1 || !super::rect::run_turns(polygon, k, len, saved.dir)
}

/// The rectangle a level change stands on (`docs/parcels.md` section 21.2, path 4, `BUILD-09`):
/// `saved`, the rectangle a building with the need `standing` stands on in the land `polygon`
/// (world millimetres, counter-clockwise; its built parcel's), moved along its street line for
/// the target's `need`. The middle is kept to half a frame unit, the start rounded down as a
/// first placement's is. A target no wider and no deeper than the standing need stands there
/// without a test; else it takes the start nearest to it at which its rectangle lies in the land
/// while it still covers the standing width (or lies in it); `None` when there is no such start.
/// The standing start is in that range, so whatever stands from the same corner stands.
///
/// `O(1)`, or [`rect_start_nearest`]'s cost for a larger target; no allocation once `scratch`
/// has grown.
pub fn level_change_site(
    polygon: &[Point],
    saved: &SavedSite,
    standing: &PlotNeed,
    need: &PlotNeed,
    scratch: &mut RectScratch,
) -> Option<SavedSite> {
    let mut rect = saved.rect(need);
    let low = rect.along;
    // the start from the far end of the standing rectangle
    let high = low + saved.rect(standing).width - rect.width;
    rect.along = (low + high).div_euclid(2);
    if need.width > standing.width || need.depth > standing.depth {
        // the land stays in the world's frame: the anchor goes there instead
        let anchor = [
            rect.anchor[0] + saved.block_origin[0],
            rect.anchor[1] + saved.block_origin[1],
        ];
        let range = (low.min(high), low.max(high));
        rect.along =
            rect_start_nearest(polygon, &FoundRect { anchor, ..rect }, range, scratch)?;
    }
    Some(SavedSite::of(saved.block_origin, &rect))
}

/// Whether the rectangle `saved` makes for `need` lies inside the land `polygon` (world
/// millimetres, counter-clockwise), by the exact test (`inside_land`) in the frame's integer
/// coordinates, a turn and a scaling of the block's: what a load and an asset reload ask of a
/// house's recipe rectangle resized in place (`docs/parcels.md` sections 21.3 and 21.12). `O(n)`
/// for the polygon's `n` vertices, plus `inside_land`'s cost; allocates the turned polygon.
pub fn rect_stands_in(polygon: &[Point], saved: &SavedSite, need: &PlotNeed) -> bool {
    let rect = saved.rect(need);
    let frame = |x: Point| {
        let d = sub([x[0] - saved.block_origin[0], x[1] - saved.block_origin[1]], rect.anchor);
        [dot(rect.dir, d), cross(rect.dir, d)]
    };
    let land: Option<Vec<Point>> = polygon
        .iter()
        .map(|&x| {
            let [t, h] = frame(x);
            Some([i64::try_from(t).ok()?, i64::try_from(h).ok()?])
        })
        .collect();
    let corners = (|| {
        let (t0, h0) = (i64::try_from(rect.along).ok()?, i64::try_from(rect.across).ok()?);
        let (t1, h1) = (
            t0.checked_add(i64::try_from(rect.width).ok()?)?,
            h0.checked_add(i64::try_from(rect.depth).ok()?)?,
        );
        Some([[t0, h0], [t1, h0], [t1, h1], [t0, h1]])
    })();
    land.zip(corners)
        .is_some_and(|(land, corners)| inside_land(&land, &corners))
}

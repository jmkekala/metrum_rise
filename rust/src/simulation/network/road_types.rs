// SPDX-License-Identifier: GPL-3.0-or-later

//! Road types (`ROAD-101`): a road's layout as the player composes it, an ordered list of parts
//! left to right looking along the road's forward direction, and the one check that turns it
//! into the cross-section an edge stores (forward lanes, backward lanes, median, kerbside
//! parking) or refuses it
//! with a stable key. The built-in types the Roads menu offers are one table here; the player's
//! own types live in the per-user library file ([`library`]).
//!
//! A type also sets a road's attributes beyond its parts ([`RoadAttributes`]): its speed, which
//! sides have sidewalks (none, one or both: the layout says, `ROAD-107`), whether buildings zone
//! along it and whether it has street lights.
//!
//! A type is tool configuration, not simulation state: a built road keeps its own lanes, median
//! and attributes in its edge, so no save, undo record or simulation system names a type, and
//! editing a type changes only the roads drawn after it. Engine-free: the Godot API resolves the
//! file path and converts the parts (`nodes::simulation_node::network_api::road_types`).

pub mod cost;
pub mod library;
#[cfg(test)]
mod tests;

use super::graph::{
    Edge, MAX_LANES_PER_DIRECTION, MedianStyle, PARKING_LANE_WIDTH_M, RoadMedian, RoadParking,
    SidewalkSides, SidewalkWidths,
};
use super::roadbed::SHOULDER_BAND_WIDTH_M;
use super::types::TransitFlags;
use crate::config;

/// Pockets requested on each new approach into a junction (`ROAD-128`).
/// Roles are relative to the approaching driver; length uses the Junction window's body grid.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RoadTypePockets {
    /// Add a left-turn lane at the approach.
    pub left: bool,
    /// Add a right-turn lane at the approach.
    pub right: bool,
    /// Body length measured from the junction, in metres.
    pub body_m: f32,
}

impl Default for RoadTypePockets {
    fn default() -> Self {
        Self {
            left: false,
            right: false,
            body_m: super::pockets::POCKET_BODY_DEFAULT_M,
        }
    }
}

impl RoadTypePockets {
    /// The words a suggested name gains for these pockets: " Pocket L", " Pocket R",
    /// " Pockets" for both, or nothing. Sides are the approaching driver's, as in the builder.
    pub fn name_suffix(self) -> &'static str {
        match (self.left, self.right) {
            (false, false) => "",
            (true, false) => " Pocket L",
            (false, true) => " Pocket R",
            (true, true) => " Pockets",
        }
    }

    /// Whether every approach of a road built as `section` can take these pockets, as
    /// [`Edge::validate_pocket`](super::graph::Edge::validate_pocket) decides per approach: at
    /// most [`MAX_LANES_PER_DIRECTION`](super::graph::MAX_LANES_PER_DIRECTION) lanes each way
    /// with the pockets (`pocket_lane_limit`), and a left pocket on a two-way road with a median
    /// only inside a raised one a lane plus a kerb stub wide (`pocket_requires_wide_median`).
    /// O(1).
    pub fn fits(self, section: &RoadCrossSection) -> Result<(), &'static str> {
        use super::graph::{MAX_LANES_PER_DIRECTION, POCKET_MEDIAN_STUB_M};
        let pocket_lanes = u8::from(self.left) + u8::from(self.right);
        if pocket_lanes > 0
            && section.fwd_lanes.max(section.bkw_lanes) + pocket_lanes > MAX_LANES_PER_DIRECTION
        {
            return Err("pocket_lane_limit");
        }
        if self.left
            && section.fwd_lanes > 0
            && section.bkw_lanes > 0
            && section.median.is_some_and(|median| {
                !median.is_raised()
                    || median.width_m < crate::config::LANE_WIDTH + POCKET_MEDIAN_STUB_M
            })
        {
            return Err("pocket_requires_wide_median");
        }
        Ok(())
    }

    /// Checks the shared pocket length grid, including when both roles are off. O(1).
    pub fn validate(self) -> Result<(), &'static str> {
        use super::pockets::{POCKET_BODY_MAX_M, POCKET_BODY_MIN_M, POCKET_BODY_STEP_M};
        if !self.body_m.is_finite()
            || !(POCKET_BODY_MIN_M..=POCKET_BODY_MAX_M).contains(&self.body_m)
            || self.body_m % POCKET_BODY_STEP_M != 0.0
        {
            return Err("invalid_pocket_dimensions");
        }
        Ok(())
    }
}

/// One part of a road layout, as the road builder shows it from the side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RoadPart {
    /// A sidewalk with its kerb; a car road has one at either end, both or neither.
    Sidewalk {
        /// Width including the kerb, on the shared half-metre grid.
        width_m: f32,
        /// Whether its half by the kerb is for cycling (`ROAD-153`).
        cycling: bool,
    },
    /// A car lane, `config::LANE_WIDTH` wide.
    CarLane {
        /// Whether the lane carries traffic along the road's forward direction (else against it).
        forward: bool,
    },
    /// The centre median, between the two directions' lanes.
    Median(RoadMedian),
    /// A walkway's single footpath band: valid only as the whole layout.
    Footpath {
        /// The whole path width, on the half-metre grid.
        width_m: f32,
        /// Whether its right half is for cycling (`ROAD-153`).
        cycling: bool,
    },
    /// A kerbside parking lane (`PARK-05`), [`PARKING_LANE_WIDTH_M`] wide: valid only at a kerb
    /// (next to a sidewalk, or outermost on a road without them), so at most one per side.
    Parking,
}

impl RoadPart {
    /// The part's width across the road in metres: a sidewalk or median its authored width, a lane 3.5, a footpath its authored width, a parking lane 2.5. `O(1)`.
    pub fn width_m(self) -> f32 {
        match self {
            Self::Sidewalk { width_m, .. } => width_m,
            Self::CarLane { .. } => config::LANE_WIDTH,
            Self::Median(median) => median.width_m,
            Self::Footpath { width_m, .. } => width_m,
            Self::Parking => PARKING_LANE_WIDTH_M,
        }
    }
}

/// What the game calls a walkway split between walking and cycling (`ROAD-153`).
pub const CYCLE_PATH_NAME: &str = "Walking and cycling path";

/// The default width of a new walkway or a library part without an authored width.
pub const FOOTPATH_DEFAULT_WIDTH_M: f32 = 2.0;
/// The smallest authored walkway width.
pub const FOOTPATH_MIN_WIDTH_M: f32 = 1.5;
/// The largest authored walkway width.
pub const FOOTPATH_MAX_WIDTH_M: f32 = 5.0;
/// Spacing of the walkway width grid in metres.
pub const FOOTPATH_WIDTH_STEP_M: f32 = 0.5;

/// Validates an authored walkway width in metres. Existing edge records store their own width.
pub fn validate_footpath_width(width_m: f32) -> Result<(), &'static str> {
    if (FOOTPATH_MIN_WIDTH_M..=FOOTPATH_MAX_WIDTH_M).contains(&width_m)
        && width_m % FOOTPATH_WIDTH_STEP_M == 0.0
    {
        Ok(())
    } else {
        Err("footpath_width_out_of_range")
    }
}

/// What a valid layout builds: the lane counts, median, kerbside parking and sidewalks an edge
/// stores. A car road carries a sidewalk on either side, on both or on none, a 0.75 m shoulder on
/// each side without one (`ROAD-107`); a walkway (0 + 0 lanes) is one footpath band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoadCrossSection {
    /// Lanes along the road's forward direction.
    pub fwd_lanes: u8,
    /// Lanes against it.
    pub bkw_lanes: u8,
    /// The median between the two directions, if any.
    pub median: Option<RoadMedian>,
    /// The kerbside parking lanes.
    pub parking: RoadParking,
    /// The sides of a car road with a sidewalk (the edge's mask, `FOOT` when any); none for a
    /// walkway, whose footpath is not a sidewalk.
    pub sidewalks: SidewalkSides,
    /// Width including the kerb of each sidewalk in the edge's forward frame.
    pub sidewalk_widths: SidewalkWidths,
    /// The width of a walkway's only band. Car roads carry the default here.
    pub footpath_width_m: f32,
}

impl RoadCrossSection {
    /// A walkway: no car lane, no median, no sidewalk.
    pub const WALKWAY: Self = Self {
        fwd_lanes: 0,
        bkw_lanes: 0,
        median: None,
        parking: RoadParking::NONE,
        sidewalks: SidewalkSides::NONE,
        sidewalk_widths: SidewalkWidths::DEFAULT,
        footpath_width_m: FOOTPATH_DEFAULT_WIDTH_M,
    };

    // A car road with sidewalks on both sides and no median.
    const fn undivided(fwd_lanes: u8, bkw_lanes: u8) -> Self {
        Self {
            fwd_lanes,
            bkw_lanes,
            median: None,
            parking: RoadParking::NONE,
            sidewalks: SidewalkSides::BOTH,
            sidewalk_widths: SidewalkWidths::DEFAULT,
            footpath_width_m: FOOTPATH_DEFAULT_WIDTH_M,
        }
    }

    /// The cross-section `edge` carries: its lanes, median and parking, and on a car road its
    /// sidewalk sides. `O(1)`.
    pub fn of_edge(edge: &Edge) -> Self {
        let walkway = edge.fwd_lanes == 0 && edge.bkw_lanes == 0;
        Self {
            fwd_lanes: edge.fwd_lanes,
            bkw_lanes: edge.bkw_lanes,
            median: edge.median,
            parking: edge.parking,
            sidewalk_widths: edge.sidewalk_widths,
            footpath_width_m: if walkway {
                edge.width
            } else {
                FOOTPATH_DEFAULT_WIDTH_M
            },
            sidewalks: if walkway {
                SidewalkSides::NONE
            } else {
                edge.sidewalk_sides()
            },
        }
    }

    /// Whether this is a walkway (no car lane).
    pub fn is_walkway(self) -> bool {
        self.fwd_lanes == 0 && self.bkw_lanes == 0
    }

    /// The layout this cross-section is drawn from, left to right along the forward direction:
    /// a walkway's footpath, else the left sidewalk (when it has one), a parking lane, the
    /// backward lanes, the median, the forward lanes, a parking lane and the right sidewalk
    /// (right-hand traffic; the lanes mirrored when driving on the left), each parking lane only
    /// on a side that has one. `O(lanes)`.
    pub fn parts(self) -> Vec<RoadPart> {
        if self.is_walkway() {
            return vec![RoadPart::Footpath {
                width_m: self.footpath_width_m,
                cycling: self.sidewalk_widths.cycling().any(),
            }];
        }
        let (left, right) = directions_left_to_right(self.fwd_lanes, self.bkw_lanes);
        let left_lane = RoadPart::CarLane {
            forward: config::DRIVE_ON_LEFT,
        };
        let right_lane = RoadPart::CarLane {
            forward: !config::DRIVE_ON_LEFT,
        };
        let sidewalk = |on: bool, positive: bool| {
            on.then_some(RoadPart::Sidewalk {
                width_m: self.sidewalk_widths.on_lateral(positive),
                cycling: self.sidewalk_widths.cycling().on_lateral(positive),
            })
        };
        let mut parts = Vec::with_capacity(usize::from(left + right) + 5);
        parts.extend(sidewalk(self.sidewalks.left(), false));
        parts.extend(self.parking.left.then_some(RoadPart::Parking));
        parts.extend((0..left).map(|_| left_lane));
        parts.extend(self.median.map(RoadPart::Median));
        parts.extend((0..right).map(|_| right_lane));
        parts.extend(self.parking.right.then_some(RoadPart::Parking));
        parts.extend(sidewalk(self.sidewalks.right(), true));
        parts
    }

    /// The name a new type of this cross-section is offered: "2+2", "2+2 Grass 3 m", "1+0" for a
    /// one-way road, "1+1 L" for a road with its only sidewalk on the left (" R" on the right,
    /// `ROAD-107`), "Walkway" for a walkway; kerbside parking adds " Parking", or " Parking L" /
    /// " Parking R" on one side only.
    pub fn base_name(self) -> String {
        if self.is_walkway() {
            return if self.sidewalk_widths.cycling().any() {
                CYCLE_PATH_NAME.to_string()
            } else {
                "Walkway".to_string()
            };
        }
        let side = match self.sidewalks {
            SidewalkSides::LEFT => " L",
            SidewalkSides::RIGHT => " R",
            _ => "",
        };
        let lanes = format!("{}+{}{side}", self.fwd_lanes, self.bkw_lanes);
        let name = match self.median {
            None => lanes,
            Some(median) => {
                let style = match median.style {
                    MedianStyle::Painted => "Painted",
                    MedianStyle::KerbedGrass => "Grass",
                    MedianStyle::KerbedPaving => "Paving",
                };
                // f32's shortest display: "3" for 3.0, "2.5" for 2.5.
                format!("{lanes} {style} {} m", median.width_m)
            }
        };
        let parking = match (self.parking.left, self.parking.right) {
            (false, false) => "",
            (true, true) => " Parking",
            (true, false) => " Parking L",
            (false, true) => " Parking R",
        };
        name + parking
    }
}

// The lane counts left and right of the road's centre line along its forward direction:
// backward lanes sit left in right-hand traffic.
fn directions_left_to_right(fwd_lanes: u8, bkw_lanes: u8) -> (u8, u8) {
    if config::DRIVE_ON_LEFT {
        (fwd_lanes, bkw_lanes)
    } else {
        (bkw_lanes, fwd_lanes)
    }
}

/// Why a layout cannot be built: a stable refusal key (worded by Godot's `road_reason_text.gd`)
/// and the index of the part it is about, when one part is to blame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutRefusal {
    /// The stable refusal key.
    pub reason: &'static str,
    /// The offending part's index in the layout.
    pub part: Option<usize>,
}

impl LayoutRefusal {
    const fn new(reason: &'static str, part: Option<usize>) -> Self {
        Self { reason, part }
    }
}

// Whether a layout's left and right ends are sidewalks. One part cannot be both: alone it is the
// left one.
fn sidewalk_ends(parts: &[RoadPart]) -> (bool, bool) {
    (
        matches!(parts.first(), Some(RoadPart::Sidewalk { .. })),
        parts.len() > 1 && matches!(parts.last(), Some(RoadPart::Sidewalk { .. })),
    )
}

// Whether an end part is a sidewalk with a cycling half.
fn cycles(part: Option<&RoadPart>) -> bool {
    matches!(part, Some(RoadPart::Sidewalk { cycling: true, .. }))
}

/// Checks a layout and returns the cross-section it builds, or the first rule it breaks, in this
/// order:
/// - a footpath anywhere but as the whole layout: `layout_footpath_alone`;
/// - a footpath off the width grid: `footpath_width_out_of_range`;
/// - a sidewalk off the width grid: `sidewalk_width_out_of_range`;
/// - cycling on a footpath or sidewalk under 3.5 m (`ROAD-153`): `cycling_needs_width`;
/// - a sidewalk inside the road: `layout_sidewalks` (a car road has a sidewalk at either end, at
///   both or at none, `ROAD-107`);
/// - a parking lane not at a kerb (next to a sidewalk or the road's shoulder end):
///   `layout_parking_at_kerb`;
/// - a parking lane on a side without a sidewalk, side by side (D4: a bay's walking access is on
///   its own side): `layout_parking_needs_sidewalk`;
/// - two medians: `layout_two_medians`;
/// - a backward lane right of a forward one (right-hand traffic): `layout_lane_order`;
/// - no car lane: `layout_no_car_lane`;
/// - more than [`MAX_LANES_PER_DIRECTION`] in a direction: `too_many_lanes`;
/// - the median rules every road shares (`Edge::validate_median`): `median_width_out_of_range`,
///   `median_requires_both_directions` (one-way);
/// - a median inside one direction's lanes: `layout_lanes_split`; outside both:
///   `layout_median_at_edge`.
///
/// `O(parts)`, allocation-free. Never reorders: a layout outside the order is refused.
pub fn check_layout(parts: &[RoadPart]) -> Result<RoadCrossSection, LayoutRefusal> {
    if let Some((at, RoadPart::Footpath { width_m, cycling })) = parts
        .iter()
        .enumerate()
        .find(|(_, part)| matches!(part, RoadPart::Footpath { .. }))
    {
        if parts.len() != 1 {
            return Err(LayoutRefusal::new("layout_footpath_alone", Some(at)));
        }
        validate_footpath_width(*width_m).map_err(|reason| LayoutRefusal::new(reason, Some(at)))?;
        let cycle_side = if *cycling {
            SidewalkSides::RIGHT
        } else {
            SidewalkSides::NONE
        };
        let sidewalk_widths = SidewalkWidths::DEFAULT.with_cycling(cycle_side);
        sidewalk_widths
            .validate_cycling(Some(*width_m), SidewalkSides::NONE)
            .map_err(|reason| LayoutRefusal::new(reason, Some(at)))?;
        return Ok(RoadCrossSection {
            footpath_width_m: *width_m,
            sidewalk_widths,
            ..RoadCrossSection::WALKWAY
        });
    }
    for (at, part) in parts.iter().enumerate() {
        if let RoadPart::Sidewalk { width_m, cycling } = *part {
            SidewalkWidths::new(width_m, width_m)
                .map(|widths| widths.with_cycling(SidewalkSides::both_or_none(cycling)))
                .and_then(|widths| widths.validate_cycling(None, SidewalkSides::BOTH))
                .map_err(|reason| LayoutRefusal::new(reason, Some(at)))?;
        }
    }
    let (left_end, right_end) = sidewalk_ends(parts);
    let sidewalk_widths = SidewalkWidths::new(
        parts
            .first()
            .filter(|_| left_end)
            .map_or(config::SIDEWALK_WIDTH, |part| part.width_m()),
        parts
            .last()
            .filter(|_| right_end)
            .map_or(config::SIDEWALK_WIDTH, |part| part.width_m()),
    )
    .map_err(|reason| LayoutRefusal::new(reason, None))?
    .with_cycling(SidewalkSides::of_ends(
        left_end && cycles(parts.first()),
        right_end && cycles(parts.last()),
    ));
    let sidewalks = SidewalkSides::of_ends(left_end, right_end);
    let skip = usize::from(left_end);
    let inside = &parts[skip..parts.len() - usize::from(right_end)];
    // Lanes counted left and right of the centre line, and how many of each the median follows.
    let (mut left, mut right) = (0usize, 0usize);
    let mut median: Option<(usize, RoadMedian, usize, usize)> = None;
    let mut parking = RoadParking::NONE;
    for (offset, part) in inside.iter().enumerate() {
        let at = Some(offset + skip);
        match *part {
            RoadPart::Sidewalk { .. } => return Err(LayoutRefusal::new("layout_sidewalks", at)),
            // Parts run left to right along the forward direction, as the edge's kerbs do.
            RoadPart::Parking if offset == 0 && !left_end => {
                return Err(LayoutRefusal::new("layout_parking_needs_sidewalk", at));
            }
            RoadPart::Parking if offset == 0 => parking.left = true,
            RoadPart::Parking if offset + 1 == inside.len() && !right_end => {
                return Err(LayoutRefusal::new("layout_parking_needs_sidewalk", at));
            }
            RoadPart::Parking if offset + 1 == inside.len() => parking.right = true,
            RoadPart::Parking => return Err(LayoutRefusal::new("layout_parking_at_kerb", at)),
            RoadPart::Median(found) => {
                if median.is_some() {
                    return Err(LayoutRefusal::new("layout_two_medians", at));
                }
                median = Some((offset + skip, found, left, right));
            }
            RoadPart::CarLane { forward } => {
                if forward == config::DRIVE_ON_LEFT {
                    if right > 0 {
                        return Err(LayoutRefusal::new("layout_lane_order", at));
                    }
                    left += 1;
                } else {
                    right += 1;
                }
            }
            // Refused above.
            RoadPart::Footpath { .. } => {}
        }
    }
    if left + right == 0 {
        return Err(LayoutRefusal::new("layout_no_car_lane", None));
    }
    let max = usize::from(MAX_LANES_PER_DIRECTION);
    if left > max || right > max {
        return Err(LayoutRefusal::new("too_many_lanes", None));
    }
    // Both counts are at most MAX_LANES_PER_DIRECTION.
    let (left, right) = (left as u8, right as u8);
    let (fwd_lanes, bkw_lanes) = directions_left_to_right(left, right);
    let section = RoadCrossSection {
        fwd_lanes,
        bkw_lanes,
        median: median.map(|(_, median, _, _)| median),
        parking,
        sidewalks,
        sidewalk_widths,
        footpath_width_m: FOOTPATH_DEFAULT_WIDTH_M,
    };
    if let Some((at, found, left_before, right_before)) = median {
        let at = Some(at);
        Edge::validate_median(
            TransitFlags::CAR | TransitFlags::FOOT,
            fwd_lanes,
            bkw_lanes,
            Some(found),
        )
        .map_err(|reason| LayoutRefusal::new(reason, at))?;
        // The lanes already run left then right, so the median sits between the directions
        // exactly when every left lane precedes it and no right lane does.
        let (left_before, right_before) = (left_before as u8, right_before as u8);
        if (0 < left_before && left_before < left) || (0 < right_before && right_before < right) {
            return Err(LayoutRefusal::new("layout_lanes_split", at));
        }
        if left_before != left || right_before != 0 {
            return Err(LayoutRefusal::new("layout_median_at_edge", at));
        }
    }
    Ok(section)
}

/// A layout's widths in metres: each part's, the carriageway (the parts between the sidewalks:
/// the edge's stored width for a valid layout) and the total footprint the roadbed builds,
/// sidewalks included, and a 0.75 m shoulder at each end of a car road without a sidewalk there
/// (`ROAD-107`). Defined for refused layouts too, so the builder can draw them. `O(parts)`.
pub fn layout_widths(parts: &[RoadPart]) -> (Vec<f32>, f32, f32) {
    let widths: Vec<f32> = parts.iter().map(|part| part.width_m()).collect();
    let total: f32 = widths.iter().sum();
    let sidewalks: f32 = parts
        .iter()
        .filter(|part| matches!(part, RoadPart::Sidewalk { .. }))
        .map(|part| part.width_m())
        .sum();
    let car_road = !parts.is_empty()
        && !parts
            .iter()
            .any(|part| matches!(part, RoadPart::Footpath { .. }));
    let (left_end, right_end) = sidewalk_ends(parts);
    let shoulders = if car_road {
        2 - u8::from(left_end) - u8::from(right_end)
    } else {
        0
    };
    let shoulders_m = f32::from(shoulders) * SHOULDER_BAND_WIDTH_M;
    (widths, total - sidewalks, total + shoulders_m)
}

/// The speed limits a road type may set, in km/h, slowest first: the Finnish posted limits, each
/// with its C32 sign in the world (Finland posts no 90 or 110).
pub const SPEEDS_KMH: [u16; 9] = [20, 30, 40, 50, 60, 70, 80, 100, 120];
/// The speed of every paved built-in car road, in km/h (`config::DEFAULT_URBAN_ROAD_SPEED_MS`).
pub const DEFAULT_SPEED_KMH: u16 = 50;

/// A road type's speed for `section` in km/h, or `speed_out_of_range` for one not in
/// [`SPEEDS_KMH`]. A walkway has no speed: always 0, whatever is asked. `O(1)`.
pub fn check_speed_kmh(section: RoadCrossSection, speed_kmh: i64) -> Result<u16, &'static str> {
    if section.is_walkway() {
        return Ok(0);
    }
    u16::try_from(speed_kmh)
        .ok()
        .filter(|speed| SPEEDS_KMH.contains(speed))
        .ok_or("speed_out_of_range")
}

/// What a road type sets on a stroke's edge beyond its lanes and median (`ROAD-101`): the speed
/// limit, its sidewalk sides (`ROAD-107`; the edge's `FOOT` flag on a car road), whether buildings
/// zone along it (the edge's `no_building_spawn` cleared), whether it has street lights (the
/// edge's `no_street_lights` cleared) and whether it is gravel (`ROAD-148`). The road tool carries
/// one beside its median through every hover check, preview, commit and refusal report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoadAttributes {
    /// The edge's speed limit in m/s.
    pub speed_ms: f32,
    /// The sides of a car road with a sidewalk; a walkway is walked whatever this says.
    pub sidewalks: SidewalkSides,
    /// Width including the kerb of each sidewalk in the edge's forward frame.
    pub sidewalk_widths: SidewalkWidths,
    /// The width of a walkway's only band. Car roads carry the default here.
    pub footpath_width_m: f32,
    /// Whether lots and buildings zone along the road.
    pub zoning: bool,
    /// Whether the road has street lights (visual only).
    pub street_lights: bool,
    /// Whether the road is gravel instead of paved (`ROAD-148`, [`Edge::gravel`]).
    pub gravel: bool,
}

impl RoadAttributes {
    /// Legacy stroke defaults: 50 km/h, 1.5 m sidewalks on both sides, zoning on, street lights
    /// (bitwise the edge every stroke built before `ROAD-101`).
    pub const DEFAULT: Self = Self {
        speed_ms: config::DEFAULT_URBAN_ROAD_SPEED_MS,
        sidewalks: SidewalkSides::BOTH,
        sidewalk_widths: SidewalkWidths::DEFAULT,
        footpath_width_m: FOOTPATH_DEFAULT_WIDTH_M,
        zoning: true,
        street_lights: true,
        gravel: false,
    };

    /// The attributes of a lit, paved type at `speed_kmh` (a walkway's 0 keeps the default limit,
    /// which walking ignores), with sidewalks on `sidewalks` and with or without zoning
    /// ([`Self::lit`] sets the lights, [`Self::on_gravel`] the surface). `f32::from(50) *
    /// KMH_TO_MPS` is bitwise [`config::DEFAULT_URBAN_ROAD_SPEED_MS`].
    pub fn new(speed_kmh: u16, sidewalks: SidewalkSides, zoning: bool) -> Self {
        let speed_ms = if speed_kmh == 0 {
            config::DEFAULT_URBAN_ROAD_SPEED_MS
        } else {
            f32::from(speed_kmh) * config::KMH_TO_MPS
        };
        Self {
            speed_ms,
            sidewalks,
            sidewalk_widths: SidewalkWidths::DEFAULT,
            footpath_width_m: FOOTPATH_DEFAULT_WIDTH_M,
            zoning,
            street_lights: true,
            gravel: false,
        }
    }

    /// These attributes with their authored sidewalk widths in the forward frame. O(1).
    pub fn with_sidewalk_widths(self, widths: SidewalkWidths) -> Self {
        Self {
            sidewalk_widths: widths.for_sides(self.sidewalks),
            ..self
        }
    }

    /// These attributes with cycling on `sides` (`ROAD-153`): a car road's sidewalks, or the
    /// side of a walkway its cycling half lies on. Set after the widths; not checked here
    /// ([`SidewalkWidths::validate_cycling`]). O(1).
    pub fn with_cycling(self, sides: SidewalkSides) -> Self {
        Self {
            sidewalk_widths: self.sidewalk_widths.with_cycling(sides),
            ..self
        }
    }

    /// The width this section stores on an edge: the footpath or the full carriageway.
    pub fn carriageway_width_m(
        self,
        fwd: u8,
        bkw: u8,
        median: Option<RoadMedian>,
        parking: RoadParking,
    ) -> f32 {
        if fwd == 0 && bkw == 0 {
            self.footpath_width_m
        } else {
            Edge::cross_section_width_m(fwd, bkw, median, parking)
        }
    }

    /// These attributes with street lights on or off. `O(1)`.
    pub fn lit(self, street_lights: bool) -> Self {
        Self {
            street_lights,
            ..self
        }
    }

    /// These attributes on gravel or paved (`ROAD-148`). `O(1)`.
    pub fn on_gravel(self, gravel: bool) -> Self {
        Self { gravel, ..self }
    }

    /// The road tool's attributes from Godot's values (`sidewalks` is the
    /// [`SidewalkSides::from_bits`] code), or `speed_out_of_range` (see [`check_speed_kmh`]; the
    /// car-road range applies, as the tool cannot know a walkway) or `sidewalks_out_of_range`.
    pub fn from_tool(
        speed_kmh: i64,
        sidewalks: i64,
        zoning: bool,
        street_lights: bool,
    ) -> Result<Self, &'static str> {
        let car_road = RoadCrossSection::undivided(1, 0);
        let speed = check_speed_kmh(car_road, speed_kmh)?;
        let sidewalks = SidewalkSides::from_tool(sidewalks)?;
        Ok(Self::new(speed, sidewalks, zoning).lit(street_lights))
    }

    /// How far a stroke's parcel corridor reaches beyond each side of its carriageway: a
    /// sidewalk's width, or the 0.75 m shoulder of a car road without sidewalks (a walkway keeps
    /// the sidewalk's margin, as before road types). The corridor is symmetric, so a road with
    /// one sidewalk reaches the sidewalk's width on both sides (`ROAD-107`, D4: the larger side,
    /// 0.75 m conservative on the shoulder side). `O(1)`.
    pub fn corridor_side_m(self, walkway: bool) -> f32 {
        if walkway {
            return SidewalkWidths::DEFAULT.widest_m();
        }
        [false, true]
            .into_iter()
            .map(|positive| {
                if self.sidewalks.on_lateral(positive) {
                    self.sidewalk_widths.on_lateral(positive)
                } else {
                    SHOULDER_BAND_WIDTH_M
                }
            })
            .fold(0.0, f32::max)
    }

    /// The attributes `edge` carries: its speed limit, its sidewalk sides (none on a walkway),
    /// `no_building_spawn` cleared (zoning), `no_street_lights` cleared and `gravel`. `O(1)`.
    pub fn of_edge(edge: &Edge) -> Self {
        Self {
            speed_ms: edge.speed_limit,
            sidewalks: edge.sidewalk_sides(),
            sidewalk_widths: edge.sidewalk_widths,
            footpath_width_m: if edge.primary_type == super::types::TransitType::Foot {
                edge.width
            } else {
                FOOTPATH_DEFAULT_WIDTH_M
            },
            zoning: !edge.no_building_spawn,
            street_lights: !edge.no_street_lights,
            gravel: edge.gravel,
        }
    }

    /// Whether `self` and `other` set the same edge, the speed compared bitwise. `O(1)`.
    pub fn same_as(self, other: Self) -> bool {
        self.speed_ms.to_bits() == other.speed_ms.to_bits()
            && self.sidewalks == other.sidewalks
            && self.sidewalk_widths == other.sidewalk_widths
            && self.footpath_width_m.to_bits() == other.footpath_width_m.to_bits()
            && self.zoning == other.zoning
            && self.street_lights == other.street_lights
            && self.gravel == other.gravel
    }

    /// The speed limit in whole km/h (an edge's `speed_limit` read back). `O(1)`.
    pub fn speed_kmh_of(speed_ms: f32) -> u16 {
        (speed_ms / config::KMH_TO_MPS).round().clamp(0.0, f32::from(u16::MAX)) as u16
    }
}

/// A type the Roads menu offers in every game, in its button order.
#[derive(Clone, Copy, Debug)]
pub struct BuiltinRoadType {
    /// Stable id (`builtin:...`), never stored in a save.
    pub id: &'static str,
    /// The menu's label.
    pub name: &'static str,
    /// What it builds (every built-in car road but the country road has sidewalks on both sides).
    pub cross_section: RoadCrossSection,
    /// Its roads' speed limit: [`DEFAULT_SPEED_KMH`], but for the gravel and country roads.
    pub speed_kmh: u16,
    /// Whether lots and buildings zone along its roads.
    pub zoning: bool,
    /// Whether its roads have street lights; gravel and country roads have none.
    pub street_lights: bool,
    /// Whether its roads are gravel (`ROAD-148`). The one type that sets it: the player's types
    /// cannot.
    pub gravel: bool,
}

impl BuiltinRoadType {
    /// What a stroke of this type sets on its edge.
    pub fn attributes(&self) -> RoadAttributes {
        RoadAttributes::new(self.speed_kmh, self.cross_section.sidewalks, self.zoning)
            .with_sidewalk_widths(self.cross_section.sidewalk_widths)
            .lit(self.street_lights)
            .on_gravel(self.gravel)
    }
}

/// The built-in road types, in the Roads menu's order: Walkway, 2-Lane Road (1 + 1), 4-Lane
/// Road (2 + 2), One-Way 1L (1 + 0), One-Way 2L (2 + 0), Gravel Road (1 + 1, as wide as the 2-Lane
/// Road, so paving it moves no lot line; `ROAD-148`), Country Road (1 + 1 at 80 km/h with no
/// sidewalks, lights or zoning, so marker posts stand along it; `ROAD-152`). None has a median; the player's types
/// add those.
pub const BUILTIN_ROAD_TYPES: [BuiltinRoadType; 7] = [
    BuiltinRoadType {
        id: "builtin:walkway",
        name: "Walkway",
        cross_section: RoadCrossSection::WALKWAY,
        speed_kmh: DEFAULT_SPEED_KMH,
        zoning: true,
        street_lights: true,
        gravel: false,
    },
    builtin("builtin:road_2l", "2-Lane Road", 1, 1, 1),
    builtin("builtin:road_4l", "4-Lane Road", 2, 2, 3),
    builtin("builtin:one_way_1l", "One-Way 1L", 1, 0, 1),
    builtin("builtin:one_way_2l", "One-Way 2L", 2, 0, 2),
    BuiltinRoadType {
        speed_kmh: 40,
        street_lights: false,
        gravel: true,
        ..builtin("builtin:gravel", "Gravel Road", 1, 1, 1)
    },
    BuiltinRoadType {
        cross_section: RoadCrossSection {
            sidewalks: SidewalkSides::NONE,
            sidewalk_widths: SidewalkWidths::symmetric_steps(0),
            ..RoadCrossSection::undivided(1, 1)
        },
        speed_kmh: 80,
        zoning: false,
        street_lights: false,
        ..builtin("builtin:country", "Country Road", 1, 1, 0)
    },
];

const fn builtin(
    id: &'static str,
    name: &'static str,
    fwd: u8,
    bkw: u8,
    sidewalk_steps: u8,
) -> BuiltinRoadType {
    BuiltinRoadType {
        id,
        name,
        cross_section: RoadCrossSection {
            sidewalk_widths: SidewalkWidths::symmetric_steps(sidewalk_steps),
            ..RoadCrossSection::undivided(fwd, bkw)
        },
        speed_kmh: DEFAULT_SPEED_KMH,
        zoning: true,
        street_lights: true,
        gravel: false,
    }
}

/// Longest type name, in Unicode scalar values (it labels a menu button).
pub const MAX_NAME_CHARS: usize = 40;

/// A type name as the player typed it, trimmed, or why it cannot be one: `name_empty`,
/// `name_too_long` (over [`MAX_NAME_CHARS`]), `name_invalid_characters` (a control character
/// or line break). Uniqueness is the library's ([`same_name`]). `O(name)`, allocation-free.
pub fn clean_name(name: &str) -> Result<&str, &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err("name_empty");
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err("name_too_long");
    }
    if name.chars().any(char::is_control) {
        return Err("name_invalid_characters");
    }
    Ok(name)
}

/// Whether two names are the same type name: trimmed, equal in Unicode lowercase.
/// Allocation-free.
pub fn same_name(a: &str, b: &str) -> bool {
    fn lower(name: &str) -> impl Iterator<Item = char> + '_ {
        name.trim().chars().flat_map(char::to_lowercase)
    }
    lower(a).eq(lower(b))
}

/// The cross-section's [`RoadCrossSection::base_name`], or the first of "<base> (2)",
/// "<base> (3)", ... that `taken` does not hold. `O(taken names x attempts)` on a UI action.
/// The type's turn pockets follow the layout (`ROAD-128`): "1+1 Pocket L", "1+1 Pocket R",
/// "1+1 Pockets" for both.
pub fn suggested_name(
    section: RoadCrossSection,
    pockets: RoadTypePockets,
    taken: impl Fn(&str) -> bool,
) -> String {
    let base = section.base_name() + pockets.name_suffix();
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base} ({n})"))
        .find(|name| !taken(name))
        .expect("finitely many names are taken")
}

/// Why a road type is unusable or a library request was refused: a stable key and, for the
/// log, a detail (the offending part's index, a parse error, a file error).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadTypeRefusal {
    /// The stable refusal key.
    pub reason: &'static str,
    /// What it is about, for logs and debugging; not shown as the player's text.
    pub detail: String,
}

impl RoadTypeRefusal {
    /// A refusal with its stable key and a detail for the log.
    pub fn new(reason: &'static str, detail: impl Into<String>) -> Self {
        Self {
            reason,
            detail: detail.into(),
        }
    }
}

impl From<LayoutRefusal> for RoadTypeRefusal {
    fn from(refusal: LayoutRefusal) -> Self {
        Self::new(
            refusal.reason,
            refusal
                .part
                .map_or_else(String::new, |part| format!("part {part}")),
        )
    }
}

/// A road type as the Roads menu and the builder list it: a built-in or one of the player's.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadType {
    /// Stable id: `builtin:...` or `custom:<n>`.
    pub id: String,
    /// The player's name for it.
    pub name: String,
    /// Whether it is one of [`BUILTIN_ROAD_TYPES`] (not editable).
    pub builtin: bool,
    /// Its layout; empty for a library entry that could not be read.
    pub parts: Vec<RoadPart>,
    /// Its roads' speed limit in km/h; 0 for a walkway, which has none.
    pub speed_kmh: u16,
    /// Whether lots and buildings zone along its roads.
    pub zoning: bool,
    /// Whether its roads have street lights.
    pub street_lights: bool,
    /// Whether its roads are gravel (`ROAD-148`): the built-in Gravel Road only.
    pub gravel: bool,
    /// What it builds, or why it is unusable (kept in the library file, listed, never drawn).
    pub verdict: Result<RoadCrossSection, RoadTypeRefusal>,
    /// Optional turn lanes applied when a stroke creates junction approaches.
    pub pockets: RoadTypePockets,
}

impl RoadType {
    /// The road type a shipped definition stands for.
    pub fn from_builtin(builtin: &BuiltinRoadType) -> Self {
        Self {
            id: builtin.id.to_string(),
            name: builtin.name.to_string(),
            builtin: true,
            parts: builtin.cross_section.parts(),
            speed_kmh: check_speed_kmh(builtin.cross_section, builtin.speed_kmh.into())
                .expect("a built-in's speed is in range"),
            zoning: builtin.zoning,
            street_lights: builtin.street_lights,
            gravel: builtin.gravel,
            verdict: Ok(builtin.cross_section),
            pockets: RoadTypePockets::default(),
        }
    }

    /// The cross-section, when the type is usable.
    pub fn usable(&self) -> Option<RoadCrossSection> {
        self.verdict.as_ref().ok().copied()
    }
}

/// The first usable type in `types`' order whose cross-section (sidewalks included) is
/// `section`, whose speed is `speed_kmh` (a walkway's is not compared), whose street lights are
/// `street_lights` and whose surface is `gravel`: what Road Properties shows as a road's type
/// (duplicate layouts resolve to the first). Zoning is not compared, so a road's "No buildings"
/// override keeps its type. `O(types)`.
pub fn type_of(
    types: &[RoadType],
    section: RoadCrossSection,
    speed_kmh: u16,
    street_lights: bool,
    gravel: bool,
) -> Option<&RoadType> {
    // A walkway's type always has its cycling half on the right; which side a drawn one has it on
    // is the road's own.
    let section = if section.is_walkway() && section.sidewalk_widths.cycling().any() {
        RoadCrossSection {
            sidewalk_widths: SidewalkWidths::DEFAULT.with_cycling(SidewalkSides::RIGHT),
            ..section
        }
    } else {
        section
    };
    types.iter().find(|ty| {
        ty.usable() == Some(section)
            && (section.is_walkway() || ty.speed_kmh == speed_kmh)
            && ty.street_lights == street_lights
            && ty.gravel == gravel
    })
}

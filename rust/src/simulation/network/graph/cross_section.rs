// SPDX-License-Identifier: GPL-3.0-or-later

//! An edge's cross-section: where its two directional lane groups sit inside the centred
//! carriageway (`ROAD-100`), the median between them (`ROAD-80`), a turn pocket's extra lane and
//! the kerb it moves (`ROAD-95`), and the lane counts, median and road-type attributes edited in
//! place (`ROAD-80`, `ROAD-101`). The median's geometry is the roadbed's (`roadbed::profile`).

use super::{Edge, RegionGraph};
use crate::config;
use crate::simulation::network::road_types::RoadAttributes;
use crate::simulation::network::roadbed::{CURB_BAND_WIDTH_M, EdgeEnd, Level};
use crate::simulation::network::types::{
    EdgeClass, NodeType, TransitFlags, TransitType, VehicleFrontageAccess,
};
use crate::simulation::pathing::cost::CostCalculator;
use godot::prelude::{Vector2, Vector3};

/// Most vehicle lanes one direction of a road carries, as the road tool offers them.
pub(crate) const MAX_LANES_PER_DIRECTION: u8 = 4;

/// What a left turn pocket leaves of a raised median it narrows (`ROAD-95`, D3): a kerb stub
/// this wide at least, which may lie below the style's minimum width on the pocket edge only.
pub(crate) const POCKET_MEDIAN_STUB_M: f32 = 0.3;

/// Surface treatment of a road's median.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MedianStyle {
    /// Flush asphalt between the lane groups, marked with hatching; frontage turns may cross
    /// it. It adds no band to the roadbed.
    Painted = 1,
    /// A raised grass strip between kerbs.
    KerbedGrass = 2,
    /// A raised paved strip between kerbs.
    KerbedPaving = 3,
}

impl MedianStyle {
    /// Every style in tool-code order (1, 2, 3).
    pub const ALL: [Self; 3] = [Self::Painted, Self::KerbedGrass, Self::KerbedPaving];

    /// The style a tool or save code names (1 painted, 2 kerbed grass, 3 kerbed paving); `None`
    /// for any other code, 0 (no median) included.
    pub fn from_code(code: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|style| *style as i32 == code)
    }
}

/// A road's median: its style and its total width in metres, kerbs included. The lane groups sit
/// that far apart and `Edge::width` includes it. Noses, clearances and the lanes' offsets are
/// derived from it, never stored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoadMedian {
    /// Surface and access treatment.
    pub style: MedianStyle,
    /// Total separator width, its two kerbs included when raised.
    pub width_m: f32,
}

impl RoadMedian {
    /// The median a tool or save code names: style 0 is none, 1 painted, 2 kerbed grass, 3
    /// kerbed paving, at `width_m`, which must lie in the style's range (no clamping).
    pub fn from_tool(style: i32, width_m: f32) -> Result<Option<Self>, &'static str> {
        if style == 0 {
            return Ok(None);
        }
        let style = MedianStyle::from_code(style).ok_or("unknown_median_style")?;
        let median = Self { style, width_m };
        median.validate()?;
        Ok(Some(median))
    }

    /// The style's save and tool code: [`Self::from_tool`]'s inverse; 0 for no median.
    pub fn style_code(median: Option<Self>) -> i32 {
        median.map_or(0, |median| median.style as i32)
    }

    /// The width range of each style, in metres: painted 0.5-2, kerbed grass 2-12, kerbed paving
    /// 1-3.
    pub fn width_range_m(style: MedianStyle) -> (f32, f32) {
        match style {
            MedianStyle::Painted => (0.5, 2.0),
            MedianStyle::KerbedGrass => (2.0, 12.0),
            MedianStyle::KerbedPaving => (1.0, 3.0),
        }
    }

    /// The width the road tool and the cross-section controls give a style when the player picks
    /// it, in metres: painted 1, kerbed grass 3, kerbed paving 2, each inside
    /// [`Self::width_range_m`].
    pub fn default_width_m(style: MedianStyle) -> f32 {
        match style {
            MedianStyle::Painted => 1.0,
            MedianStyle::KerbedGrass => 3.0,
            MedianStyle::KerbedPaving => 2.0,
        }
    }

    /// Checks a finite width inside the style's range.
    pub fn validate(self) -> Result<(), &'static str> {
        let (min, max) = Self::width_range_m(self.style);
        if !self.width_m.is_finite() || !(min..=max).contains(&self.width_m) {
            return Err("median_width_out_of_range");
        }
        Ok(())
    }

    /// Whether the median is a kerbed strip: a roadbed band that no vehicle crosses.
    pub fn is_raised(self) -> bool {
        self.style != MedianStyle::Painted
    }
}

/// The circle a roundabout ring edge follows (`ROAD-62`), held by every edge of the ring: a split
/// re-samples both halves from it ([`RoundaboutRing::arc`]) and the ring's edits and joins read
/// it. Saved in the sparse `roundabout_edges` table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundaboutRing {
    /// The circle's centre on the XZ plane.
    pub centre: Vector2,
    /// The radius of the ring's centreline in metres: half of the diameter between the outside
    /// asphalt kerbs less the ring's lanes.
    pub radius_m: f32,
}

/// Smallest sidewalk width, including its kerb, in metres.
pub const SIDEWALK_WIDTH_MIN_M: f32 = config::SIDEWALK_WIDTH;
/// Largest sidewalk width, including its kerb, in metres.
pub const SIDEWALK_WIDTH_MAX_M: f32 = 4.0;
/// Spacing of legal sidewalk widths in metres.
pub const SIDEWALK_WIDTH_STEP_M: f32 = 0.5;

/// Smallest width of a walkway or sidewalk (kerb included) that can be split between walking and
/// cycling, in metres (`ROAD-153`): 1.5 m for walking and 2 m for cycling both ways.
pub const CYCLING_MIN_WIDTH_M: f32 = 3.5;
/// The refusal key of cycling on a narrower path.
pub const CYCLING_NEEDS_WIDTH: &str = "cycling_needs_width";
// The narrowest and widest cycling half of a split path.
const CYCLE_HALF_MIN_M: f32 = 2.0;
const CYCLE_HALF_MAX_M: f32 = 2.5;

/// Width of the cycling half of a split walkway or sidewalk `width_m` wide, a sidewalk's kerb
/// included (`ROAD-153`): half of it, held to 2-2.5 m, so at least 1.5 m is left for walking.
/// `O(1)`.
pub fn cycle_half_width_m(width_m: f32) -> f32 {
    (width_m * 0.5).clamp(CYCLE_HALF_MIN_M, CYCLE_HALF_MAX_M)
}

/// The cycling half of a split walkway or sidewalk (`ROAD-153`), in the edge's forward frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CycleHalf {
    /// Signed lateral offset of the line between walking and cycling, in metres.
    pub(crate) line_m: f32,
    /// Which way from the line cycling lies: 1 towards the right (positive lateral), -1 left.
    pub(crate) towards: f32,
    /// Width of the ridden surface, a sidewalk's kerb not counted, in metres.
    pub(crate) width_m: f32,
}

/// Per-side sidewalk widths in the edge's forward frame, stored as two exact half-metre
/// steps above the minimum. Absent sides retain the default; presence is `SidewalkSides`'s.
///
/// The two top bits say what is split between walking and cycling (`ROAD-153`,
/// [`Self::cycling`]): on a car road the left and right sidewalk, on a walkway the side its
/// cycling half lies on (at most one).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SidewalkWidths(u8);

// Where the two cycling bits start, above two three-bit widths.
const CYCLING_SHIFT: u8 = 6;

impl SidewalkWidths {
    /// Legacy and new-part widths: 1.5 m on each side.
    pub const DEFAULT: Self = Self(0);

    // Built-in designs specify widths on the same grid as player-authored types.
    pub(crate) const fn symmetric_steps(steps: u8) -> Self {
        assert!(steps <= 5);
        Self(steps | (steps << 3))
    }

    /// Checks the finite 1.5–4 m half-metre grid, returning `sidewalk_width_out_of_range`
    /// for any other dimension. O(1), allocation-free.
    pub fn new(left_m: f32, right_m: f32) -> Result<Self, &'static str> {
        let code = |width: f32| {
            if !width.is_finite()
                || !(SIDEWALK_WIDTH_MIN_M..=SIDEWALK_WIDTH_MAX_M).contains(&width)
                || width % SIDEWALK_WIDTH_STEP_M != 0.0
            {
                return Err("sidewalk_width_out_of_range");
            }
            Ok(((width - SIDEWALK_WIDTH_MIN_M) / SIDEWALK_WIDTH_STEP_M) as u8)
        };
        Ok(Self(code(left_m)? | (code(right_m)? << 3)))
    }

    /// Removes dimensions on absent sides, which always carry the default width. O(1).
    pub(crate) fn for_sides(self, sides: SidewalkSides) -> Self {
        let left = if sides.left() {
            7 | 1 << CYCLING_SHIFT
        } else {
            0
        };
        let right = if sides.right() {
            7 << 3 | 2 << CYCLING_SHIFT
        } else {
            0
        };
        Self(self.0 & (left | right))
    }

    /// What a walkway stores: the side its cycling half lies on, without sidewalk widths. O(1).
    pub(crate) fn for_walkway(self) -> Self {
        Self(self.0 & 3 << CYCLING_SHIFT)
    }

    /// The sides split between walking and cycling (`ROAD-153`): a car road's sidewalks, or the
    /// side of a walkway its cycling half lies on; none on a walking-only path. O(1).
    pub fn cycling(self) -> SidewalkSides {
        SidewalkSides(self.0 >> CYCLING_SHIFT)
    }

    /// These widths with cycling on `sides` alone. O(1).
    pub fn with_cycling(self, sides: SidewalkSides) -> Self {
        Self(self.0 & !(3 << CYCLING_SHIFT) | sides.0 << CYCLING_SHIFT)
    }

    /// Whether the cycling sides may be built: on a walkway (`walkway_m` its width) at most one,
    /// on a car road only sidewalks it has, and nowhere narrower than [`CYCLING_MIN_WIDTH_M`]
    /// ([`CYCLING_NEEDS_WIDTH`]). Strokes, in-place edits and loads share it. O(1).
    pub(crate) fn validate_cycling(
        self,
        walkway_m: Option<f32>,
        sidewalks: SidewalkSides,
    ) -> Result<(), &'static str> {
        let cycling = self.cycling();
        if !cycling.any() {
            return Ok(());
        }
        if let Some(width_m) = walkway_m {
            return if cycling.both() {
                Err("cycling_side_invalid")
            } else if width_m < CYCLING_MIN_WIDTH_M {
                Err(CYCLING_NEEDS_WIDTH)
            } else {
                Ok(())
            };
        }
        for positive in [false, true] {
            if !cycling.on_lateral(positive) {
                continue;
            }
            if !sidewalks.on_lateral(positive) {
                return Err("cycling_needs_sidewalk");
            }
            if self.on_lateral(positive) < CYCLING_MIN_WIDTH_M {
                return Err(CYCLING_NEEDS_WIDTH);
            }
        }
        Ok(())
    }

    /// The larger stored width, for symmetric envelopes that use a default margin
    /// on edges without a sidewalk. O(1).
    pub(crate) fn widest_m(self) -> f32 {
        self.on_lateral(false).max(self.on_lateral(true))
    }

    /// Width including the kerb on the right (`positive_lateral`) or left side. O(1).
    pub fn on_lateral(self, positive_lateral: bool) -> f32 {
        SIDEWALK_WIDTH_MIN_M
            + f32::from((self.0 >> (3 * u8::from(positive_lateral))) & 7) * SIDEWALK_WIDTH_STEP_M
    }

    /// Width including the kerb on a building's side (1 left, -1 right). O(1).
    pub fn on_building_side(self, side: i8) -> f32 {
        self.on_lateral(side < 0)
    }

    /// The widths in the opposite forward frame. O(1).
    pub fn reversed(self) -> Self {
        let cycling = self.cycling();
        Self((self.0 >> 3 & 7) | ((self.0 & 7) << 3))
            .with_cycling(SidewalkSides::of_ends(cycling.right(), cycling.left()))
    }
}

/// Which sides of a car road carry a sidewalk (`ROAD-107`), in the edge's forward frame: the
/// left is the negative lateral side (sidewalk lane 100, building and lot side 1), the right the
/// positive one (lane -100, side -1). A car road is walked (`TransitFlags::FOOT`) exactly when it
/// has a side ([`Edge::set_sidewalks`] keeps the two together); the side without a sidewalk has
/// the 0.75 m shoulder of a road without sidewalks. A walkway has none: its footpath is not a
/// sidewalk. Saved as [`Self::bits`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SidewalkSides(u8);

impl SidewalkSides {
    /// No sidewalk: a car road with a shoulder on each side, or a walkway.
    pub const NONE: Self = Self(0);
    /// A sidewalk on the left (negative lateral) side only.
    pub const LEFT: Self = Self(1);
    /// A sidewalk on the right (positive lateral) side only.
    pub const RIGHT: Self = Self(2);
    /// A sidewalk on each side.
    pub const BOTH: Self = Self(3);

    /// The sides a save or tool code names (0 none, 1 left, 2 right, 3 both); `None` for any
    /// other code.
    pub fn from_bits(bits: i64) -> Option<Self> {
        u8::try_from(bits).ok().filter(|bits| *bits <= 3).map(Self)
    }

    /// [`Self::from_bits`]'s inverse.
    pub fn bits(self) -> u8 {
        self.0
    }

    /// The sides Godot names by the same code, or `sidewalks_out_of_range`.
    pub fn from_tool(bits: i64) -> Result<Self, &'static str> {
        Self::from_bits(bits).ok_or("sidewalks_out_of_range")
    }

    /// Both sides when `both`, else none: the two choices a road type had before `ROAD-107`.
    pub fn both_or_none(both: bool) -> Self {
        if both { Self::BOTH } else { Self::NONE }
    }

    /// The sides of a road whose left and right ends carry a sidewalk as given.
    pub fn of_ends(left: bool, right: bool) -> Self {
        Self(u8::from(left) | u8::from(right) << 1)
    }

    /// Whether any side has a sidewalk.
    pub fn any(self) -> bool {
        self.0 != 0
    }

    /// Whether both sides have one: what a crossing needs (`ROAD-107`, D5).
    pub fn both(self) -> bool {
        self == Self::BOTH
    }

    /// Whether the left (negative lateral) side has one.
    pub fn left(self) -> bool {
        self.0 & 1 != 0
    }

    /// Whether the right (positive lateral) side has one.
    pub fn right(self) -> bool {
        self.0 & 2 != 0
    }

    /// Whether the side at `positive_lateral` (the right) or the other has one.
    pub fn on_lateral(self, positive_lateral: bool) -> bool {
        if positive_lateral {
            self.right()
        } else {
            self.left()
        }
    }

    /// How many sides have one (0, 1 or 2).
    pub fn count(self) -> u8 {
        u8::from(self.left()) + u8::from(self.right())
    }

    /// The sides this has that `after` does not: the sidewalks a change to `after` removes.
    pub fn lost_in(self, after: Self) -> Self {
        Self(self.0 & !after.0)
    }

    /// Whether the side a building calls `side` (1 left, -1 right) has one.
    pub fn on_building_side(self, side: i8) -> bool {
        self.on_lateral(side < 0)
    }

    /// Whether this has a sidewalk on a side `before` does not: that side's band widens from a
    /// shoulder to a sidewalk, even when the road's larger side stays as it was.
    pub fn adds_to(self, before: Self) -> bool {
        self.0 & !before.0 != 0
    }
}

/// Width of one kerbside parking lane in metres: room for a parallel-parked car and its opened
/// door's clearance from the traffic lane (`PARK-05`).
pub const PARKING_LANE_WIDTH_M: f32 = 2.5;

/// Which kerbs of a road carry a parking lane (`PARK-05`), left and right looking along the
/// edge's forward direction. A parking lane widens the carriageway on its side; the traffic
/// lanes keep their widths and shift away from it. Cars park along it, never drive in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoadParking {
    /// A parking lane along the left kerb.
    pub left: bool,
    /// A parking lane along the right kerb.
    pub right: bool,
}

impl RoadParking {
    /// No parking lane.
    pub const NONE: Self = Self {
        left: false,
        right: false,
    };

    /// The save and tool code: bit 0 left, bit 1 right.
    pub fn code(self) -> i32 {
        i32::from(self.left) | i32::from(self.right) << 1
    }

    /// [`Self::code`]'s inverse; `None` for a code outside 0-3.
    pub fn from_code(code: i32) -> Option<Self> {
        (0..=3).contains(&code).then_some(Self {
            left: code & 1 != 0,
            right: code & 2 != 0,
        })
    }

    /// Total width the parking lanes add to the carriageway.
    pub fn width_m(self) -> f32 {
        f32::from(self.count()) * PARKING_LANE_WIDTH_M
    }

    /// How many kerbs carry a parking lane.
    pub fn count(self) -> u8 {
        u8::from(self.left) + u8::from(self.right)
    }

    /// How far the traffic lanes' centre sits from the carriageway's: half a parking lane
    /// towards the side without one when only one kerb parks, else zero.
    pub fn lane_shift_m(self) -> f32 {
        (f32::from(u8::from(self.left)) - f32::from(u8::from(self.right)))
            * PARKING_LANE_WIDTH_M
            * 0.5
    }
}

/// A turn pocket at one end of an edge (`ROAD-95`): extra lanes of the direction that approaches
/// `end` (the forward lanes when `end` is [`EdgeEnd::End`]), each serving one turn at the node
/// there. The lane counts and `Edge::width` include the pocket lanes. `left` is the lane left of
/// the through lanes as its drivers see it (rank 0, `lanes::lane_rank`), `right` the lane on
/// their right. Under right-hand traffic a right pocket moves the kerb out by one lane and only
/// that kerb ([`Edge::kerb_shift_m`]); a left pocket does the same on the other kerb of a road
/// without a median, where on a two-way road the oncoming lanes move out by a lane with it (round
/// R5c1), and on a divided road takes a lane of the raised median, keeping both kerbs
/// (`Edge::median_pocket_lanes`). The edge is the short pocket edge, split off its base road at a
/// degree-two [`NodeType::LaneTransition`] node; the taper between them is the roadbed's (D4). Lengths are
/// never stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadPocket {
    /// The edge end whose node the pocket lanes turn at.
    pub end: EdgeEnd,
    /// The lanes there, never none.
    pub lanes: PocketLanes,
}

/// The lanes of a turn pocket, by the side of the through lanes its drivers see them on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PocketLanes {
    /// One lane on the drivers' left.
    Left,
    /// One lane on the drivers' right.
    Right,
    /// One lane on each side.
    Both,
}

impl RoadPocket {
    /// The pocket at `end` with a lane on the drivers' `left`, `right` or both; `None` for
    /// neither, which is no pocket.
    pub fn of(end: EdgeEnd, left: bool, right: bool) -> Option<Self> {
        let lanes = match (left, right) {
            (true, false) => PocketLanes::Left,
            (false, true) => PocketLanes::Right,
            (true, true) => PocketLanes::Both,
            (false, false) => return None,
        };
        Some(Self { end, lanes })
    }

    /// Whether it has a lane on the drivers' left.
    pub fn left(self) -> bool {
        self.lanes != PocketLanes::Right
    }

    /// Whether it has a lane on the drivers' right.
    pub fn right(self) -> bool {
        self.lanes != PocketLanes::Left
    }

    /// The pocket a save names: `end` 0 none, 1 start, 2 end; `roles` bit 1 left, bit 2 right.
    /// `None` for no pocket; an error for an unknown code or a pocket with neither lane.
    pub fn from_codes(end: i64, roles: i64) -> Result<Option<Self>, &'static str> {
        let end = match end {
            0 if roles == 0 => return Ok(None),
            1 => EdgeEnd::Start,
            2 => EdgeEnd::End,
            _ => return Err("invalid_pocket_dimensions"),
        };
        if !(1..=3).contains(&roles) {
            return Err("invalid_pocket_dimensions");
        }
        Ok(Self::of(end, roles & 1 != 0, roles & 2 != 0))
    }

    /// [`Self::from_codes`]'s inverse: `(end, roles)`, `(0, 0)` for no pocket.
    pub fn codes(pocket: Option<Self>) -> (i64, i64) {
        pocket.map_or((0, 0), |pocket| {
            let end = match pocket.end {
                EdgeEnd::Start => 1,
                EdgeEnd::End => 2,
            };
            (end, i64::from(pocket.left()) | i64::from(pocket.right()) << 1)
        })
    }

    /// Whether the lanes of one direction (`is_fwd`) approach this pocket's end: forward lanes
    /// reach an edge's end, backward lanes its start.
    pub fn serves(self, is_fwd: bool) -> bool {
        is_fwd == (self.end == EdgeEnd::End)
    }

    // The pocket lanes `(inner, outer)` in lane-index order: the lane next to the line between
    // the lane groups (index 0 or -1) and the one at the kerb. Under right-hand traffic the
    // drivers' left is the inner side.
    pub(crate) fn inner_outer(self) -> (bool, bool) {
        if config::DRIVE_ON_LEFT {
            (self.right(), self.left())
        } else {
            (self.left(), self.right())
        }
    }
}

impl Edge {
    /// Lateral offset, in the edge's forward frame, of the line between its backward and forward
    /// lane groups: zero when both directions carry equally many lanes, else half a lane per
    /// extra lane towards the direction with fewer, so the lanes fill the carriageway the
    /// profile centres on the centreline (`ROAD-100`), where the markings already divide it.
    /// A 2+1 road's lanes sit at -3.5, 0 and 3.5 m, a one-way lane on the centreline. A median
    /// is centred on this line. On a pocket edge (`ROAD-95`) the carriageway is centred on
    /// [`Self::kerb_shift_m`] instead, so a kerb pocket's lane lies outside the base road's
    /// lanes, which keep their offsets: a 1+1 road with a forward right pocket has its lanes at
    /// -1.75, 1.75 and 5.25 m. `O(1)`, allocation-free.
    /// Kerbside parking (`PARK-05`) shifts the lanes away from the parking side.
    pub fn lane_group_offset(&self) -> f32 {
        let side = if config::DRIVE_ON_LEFT { -1.0 } else { 1.0 };
        let centred = (f32::from(self.bkw_lanes) - f32::from(self.fwd_lanes))
            * config::LANE_WIDTH
            * 0.5
            * side;
        if self.pocket.is_none() {
            return centred + self.parking.lane_shift_m();
        }
        self.kerb_shift_m() + centred + self.parking.lane_shift_m()
    }

    /// Lateral offset, in the edge's forward frame, of the carriageway's centre from the
    /// centreline (`ROAD-95`): half a lane towards the kerb a pocket lane moves out, so the
    /// roadbed profile moves that kerb by a lane and keeps the other. Zero without a pocket.
    /// `O(1)`.
    pub fn kerb_shift_m(&self) -> f32 {
        let Some(pocket) = self.pocket else {
            return 0.0;
        };
        // Lanes run outwards from the line between the groups on the driving side: forward
        // lanes towards +x under right-hand traffic, backward lanes towards -x.
        let side = if config::DRIVE_ON_LEFT { -1.0 } else { 1.0 };
        let direction = if pocket.end == EdgeEnd::End {
            1.0
        } else {
            -1.0
        };
        let (inner, outer) = pocket.inner_outer();
        // An inner pocket moves its kerb on a road without a median (on a two-way road the
        // oncoming lanes move out with it, round R5c1); on a divided road it takes the median's
        // room (`ROAD-95` round R5b1), so the footprint keeps both kerbs.
        let inner_kerb = inner && self.median_pocket_lanes() == 0;
        let lanes = f32::from(u8::from(outer)) - f32::from(u8::from(inner_kerb));
        lanes * config::LANE_WIDTH * 0.5 * side * direction
    }

    /// Whether a pocket lane moves this edge's right (else left) kerb out: its parking lane then
    /// holds no bays and no line, the pocket's turning lane taking the kerb (`PARK-05`, D5). A
    /// divided road's left pocket takes the median instead and moves neither. `O(1)`.
    pub(crate) fn pocket_moves_kerb(&self, right: bool) -> bool {
        let Some(pocket) = self.pocket else {
            return false;
        };
        let (inner, outer) = pocket.inner_outer();
        // The approaching lanes' outer kerb: forward lanes are on the right under right-hand
        // traffic, backward lanes on the left.
        let outer_on_right = (pocket.end == EdgeEnd::End) != config::DRIVE_ON_LEFT;
        if right == outer_on_right {
            outer
        } else {
            inner && self.median_pocket_lanes() == 0
        }
    }

    /// Distance from the centreline to the carriageway's edge on the side a building or lot
    /// fronts: `side` 1 left of the forward direction, -1 right (`Building::side`). Half the
    /// width, moved by [`Self::kerb_shift_m`] on a pocket edge, so
    /// each side reaches its own kerb (`ROAD-95`, D17): a 1+1 road's right pocket gives 7.0 m on
    /// the right and 3.5 m on the left. Bit for bit `width / 2` without a pocket. `O(1)`.
    pub(crate) fn frontage_half_width_m(&self, side: i8) -> f32 {
        let shift = self.kerb_shift_m();
        if shift == 0.0 {
            return self.width * 0.5;
        }
        // The shift points along the lanes' normal, right of the forward direction.
        self.width * 0.5 - f32::from(side) * shift
    }

    /// The centreline segment `a`-`b` (plan x, z) shifted sideways by [`Self::kerb_shift_m`], as
    /// [`Self::carriageway_axis`] moves it: a segment of the carriageway's axis, about which the
    /// road spans `width / 2` plus its side band on both sides (`ROAD-95`, D17). The building and
    /// parcel corridor tests read it segment by segment, with no allocation. `a` and `b` unchanged
    /// without a pocket or for a degenerate segment. `O(1)`.
    pub(crate) fn carriageway_segment(&self, a: Vector2, b: Vector2) -> (Vector2, Vector2) {
        let shift = self.kerb_shift_m();
        let ab = b - a;
        let length = ab.length();
        if shift == 0.0 || length <= 1e-6 {
            return (a, b);
        }
        // The lanes' normal, right of the forward direction.
        let lateral = Vector2::new(-ab.y, ab.x) * (shift / length);
        (a + lateral, b + lateral)
    }

    /// `points` (this edge's polyline) shifted sideways by [`Self::kerb_shift_m`], mitred at
    /// interior points as lane polylines are: the carriageway's axis, about which the roadbed
    /// spans `width / 2` plus its side band on both sides exactly. A pocket edge's corridor checks
    /// and zoning cells read it (`ROAD-95`, D17); without a pocket it is `points`. `O(points)`,
    /// one allocation.
    pub(crate) fn carriageway_axis(&self, points: &[Vector3]) -> Vec<Vector3> {
        let shift = self.kerb_shift_m();
        if shift == 0.0 || points.len() < 2 {
            return points.to_vec();
        }
        // The lanes' normal (`lanes::geometry::build_one_lane`): positive offsets lie right of
        // the forward direction under right-hand traffic.
        let normal = |a: Vector3, b: Vector3| {
            let (dx, dz) = (b.x - a.x, b.z - a.z);
            let length = dx.hypot(dz);
            if length > 1e-6 {
                Vector3::new(-dz / length, 0.0, dx / length)
            } else {
                Vector3::ZERO
            }
        };
        let last = points.len() - 1;
        (0..=last)
            .map(|index| {
                let offset = if index == 0 {
                    normal(points[0], points[1])
                } else if index == last {
                    normal(points[last - 1], points[last])
                } else {
                    let (n1, n2) = (
                        normal(points[index - 1], points[index]),
                        normal(points[index], points[index + 1]),
                    );
                    let bisector = n1 + n2;
                    let length = bisector.length();
                    if length > 1e-6 {
                        let bisector = bisector / length;
                        bisector / bisector.dot(n1).max(0.1)
                    } else {
                        n1
                    }
                };
                points[index] + offset * shift
            })
            .collect()
    }

    /// The pocket lanes among the lanes of one direction (`is_fwd`): one per pocket role when
    /// those lanes approach the pocket's end, else zero. `O(1)`.
    pub fn pocket_lanes(&self, is_fwd: bool) -> u8 {
        self.pocket
            .filter(|pocket| pocket.serves(is_fwd))
            .map_or(0, |pocket| u8::from(pocket.left()) + u8::from(pocket.right()))
    }

    /// Gives this edge the turn pocket `pocket`, or removes its pocket: the lanes of the
    /// direction a pocket serves change by the difference in pocket lanes and the width with
    /// them ([`RegionGraph::set_edge_pocket`] on a record outside the graph, such as the pocket
    /// edit's planned piece). Unvalidated; see [`Self::validate_pocket`]. `O(1)`.
    pub(crate) fn set_pocket(&mut self, pocket: Option<RoadPocket>) {
        let (fwd, bkw) = (self.pocket_lanes(true), self.pocket_lanes(false));
        let narrowed = self.median_pocket_lanes();
        self.fwd_lanes -= fwd;
        self.bkw_lanes -= bkw;
        if let Some(median) = self.median.as_mut() {
            median.width_m += f32::from(narrowed) * config::LANE_WIDTH;
        }
        self.pocket = pocket;
        self.fwd_lanes += self.pocket_lanes(true);
        self.bkw_lanes += self.pocket_lanes(false);
        let narrowed = self.median_pocket_lanes();
        if let Some(median) = self.median.as_mut() {
            median.width_m -= f32::from(narrowed) * config::LANE_WIDTH;
        }
        self.width =
            Edge::cross_section_width_m(self.fwd_lanes, self.bkw_lanes, self.median, self.parking);
    }

    /// The pocket lanes that take the raised median's room (`ROAD-95` round R5b1): the inner
    /// pocket lane (the drivers' left under right-hand traffic) of a road with a raised median
    /// and lanes both ways, whose median is a lane narrower than the base road's, so the
    /// footprint and both kerbs stay. Zero otherwise. `O(1)`.
    pub(crate) fn median_pocket_lanes(&self) -> u8 {
        let Some(pocket) = self.pocket else {
            return 0;
        };
        let two_way = self.fwd_lanes > 0 && self.bkw_lanes > 0;
        let raised = self.median.is_some_and(RoadMedian::is_raised);
        u8::from(pocket.inner_outer().0 && two_way && raised)
    }

    /// The median as the base road carries it (`ROAD-95`): this edge's, a lane wider for each
    /// lane of a left pocket that narrows it ([`Self::median_pocket_lanes`]). `O(1)`.
    pub(crate) fn base_median(&self) -> Option<RoadMedian> {
        let narrowed = f32::from(self.median_pocket_lanes()) * config::LANE_WIDTH;
        self.median.map(|median| RoadMedian {
            width_m: median.width_m + narrowed,
            ..median
        })
    }

    /// Whether this edge's pocket is one a pocket edit could have built (`ROAD-95`): a car road
    /// at ground level (a bridge's or tunnel's taper would lie on a structure piece), at least one
    /// through lane besides the pocket lanes in the approaching direction, at most
    /// [`MAX_LANES_PER_DIRECTION`] lanes there, and an inner pocket (the drivers' left under
    /// right-hand traffic) as a kerb pocket on a road without a median, where it moves the kerb
    /// on its side (on a two-way road the oncoming lanes move with it, `ROAD-95` round R5c1), or
    /// inside a raised median at least [`config::LANE_WIDTH`] + [`POCKET_MEDIAN_STUB_M`] wide on
    /// the base road, which it narrows by a lane (round R5b1, D3): `pocket_requires_wide_median`
    /// beside a painted or narrower median. A ring edge takes none (`roundabout_fixed`,
    /// `ROAD-62`), nor does a gravel road (`gravel_plain_only`, `ROAD-148`). Edits and loads
    /// share it; the error is the stable refusal key. `O(1)`.
    pub(crate) fn validate_pocket(&self) -> Result<(), &'static str> {
        let Some(pocket) = self.pocket else {
            return Ok(());
        };
        if self.deleted
            || self.primary_type != TransitType::Road
            || self.allowed_types & TransitFlags::CAR == 0
        {
            return Err("invalid_road");
        }
        if self.roundabout.is_some() {
            return Err("roundabout_fixed");
        }
        if self.gravel {
            return Err("gravel_plain_only");
        }
        if self.class != EdgeClass::Standard {
            return Err("pocket_requires_surface_road");
        }
        let is_fwd = pocket.end == EdgeEnd::End;
        let (lanes, opposite) = if is_fwd {
            (self.fwd_lanes, self.bkw_lanes)
        } else {
            (self.bkw_lanes, self.fwd_lanes)
        };
        if lanes > MAX_LANES_PER_DIRECTION {
            return Err("pocket_lane_limit");
        }
        if lanes <= self.pocket_lanes(is_fwd) {
            return Err("invalid_pocket_dimensions");
        }
        if pocket.inner_outer().0
            && opposite > 0
            && let Some(median) = self.base_median()
        {
            // Inside a divided road the pocket takes a lane of a raised median and leaves at
            // least a kerb stub (D3). On an undivided road it moves the kerb on the oncoming
            // side by a lane (round R5c1), as on a one-way road.
            if !median.is_raised() || median.width_m < config::LANE_WIDTH + POCKET_MEDIAN_STUB_M {
                return Err("pocket_requires_wide_median");
            }
        }
        Ok(())
    }

    /// How far each lane group sits out from [`Self::lane_group_offset`]: half the median's
    /// width, painted or raised, zero without one. `O(1)`, allocation-free.
    pub fn median_half_width(&self) -> f32 {
        self.median.map_or(0.0, |median| median.width_m * 0.5)
    }

    /// The frontage access buildings along the edge get: a raised median keeps cars on their
    /// own carriageway, whatever the stored policy (which survives the median's removal).
    pub fn effective_vehicle_frontage_access(&self) -> VehicleFrontageAccess {
        if self.median.is_some_and(RoadMedian::is_raised) {
            VehicleFrontageAccess::SameSideOnly
        } else {
            self.vehicle_frontage_access
        }
    }

    /// The carriageway width a road of `fwd` + `bkw` lanes, `median` and `parking` has, as a
    /// stroke builds it (`network::build_surface_edge`): a lane width each plus the median, at
    /// least 2 m, plus its parking lanes.
    pub(crate) fn cross_section_width_m(
        fwd: u8,
        bkw: u8,
        median: Option<RoadMedian>,
        parking: RoadParking,
    ) -> f32 {
        (f32::from(fwd + bkw) * config::LANE_WIDTH + median.map_or(0.0, |median| median.width_m))
            .max(2.0)
            + parking.width_m()
    }

    /// Whether this edge may carry `fwd` forward and `bkw` backward lanes, `median` and
    /// `parking` after an in-place edit. A walkway stays a walkway. A car road keeps at least
    /// one lane and stays within
    /// [`MAX_LANES_PER_DIRECTION`] per direction; a median must be valid, on a car road, between
    /// two directions; parking needs a car lane and a sidewalk on its side; a ring edge keeps
    /// its section
    /// (`roundabout_fixed`, `ROAD-62`). The error is the stable refusal key.
    pub(crate) fn validate_cross_section(
        &self,
        fwd: u8,
        bkw: u8,
        median: Option<RoadMedian>,
        parking: RoadParking,
        sidewalks: SidewalkSides,
    ) -> Result<(), &'static str> {
        if self.deleted {
            return Err("cross_section_not_road");
        }
        if self.primary_type == TransitType::Foot {
            if fwd != 0 || bkw != 0 {
                return Err("cross_section_not_road");
            }
            Self::validate_median(self.allowed_types, fwd, bkw, median)?;
            return Self::validate_parking(self.allowed_types, fwd, bkw, parking, sidewalks);
        }
        if self.primary_type != TransitType::Road {
            return Err("cross_section_not_road");
        }
        if self.roundabout.is_some() {
            return Err("roundabout_fixed");
        }
        if fwd > MAX_LANES_PER_DIRECTION || bkw > MAX_LANES_PER_DIRECTION {
            return Err("too_many_lanes");
        }
        if fwd == 0 && bkw == 0 {
            return Err("cross_section_cannot_change_transit_mode");
        }
        Self::validate_median(self.allowed_types, fwd, bkw, median)?;
        Self::validate_parking(self.allowed_types, fwd, bkw, parking, sidewalks)
    }

    /// Gives a car road the sidewalks `sides` (`ROAD-107`) and with them its `FOOT` flag
    /// (`ROAD-101`): walked exactly when a side has one. `O(1)`.
    pub(crate) fn set_sidewalks(&mut self, sides: SidewalkSides) {
        debug_assert!(
            self.allowed_types & TransitFlags::CAR != 0,
            "sidewalks on a car road"
        );
        self.sidewalks = sides;
        if sides.any() {
            self.allowed_types |= TransitFlags::FOOT;
        } else {
            self.allowed_types &= !TransitFlags::FOOT;
        }
    }

    /// Whether the edge's sidewalk sides agree with its modes (`ROAD-107`): a car road is walked
    /// (`FOOT`) exactly when it has a side, and a walkway or other edge without cars has none
    /// (`sidewalks_without_car_road`, `sidewalk_flag_mismatch`). Loads refuse an edge that breaks
    /// it. `O(1)`.
    pub(crate) fn validate_sidewalks(&self) -> Result<(), &'static str> {
        let car_road =
            self.primary_type != TransitType::Foot && self.allowed_types & TransitFlags::CAR != 0;
        if !car_road {
            return if self.sidewalks.any() {
                Err("sidewalks_without_car_road")
            } else {
                self.sidewalk_widths
                    .validate_cycling(Some(self.width), SidewalkSides::NONE)
            };
        }
        if (self.allowed_types & TransitFlags::FOOT != 0) != self.sidewalks.any() {
            return Err("sidewalk_flag_mismatch");
        }
        self.sidewalk_widths.validate_cycling(None, self.sidewalks)
    }

    /// The cycling half (`ROAD-153`) of this walkway, or of a car road's sidewalk on the
    /// `positive_lateral` side; `None` without cycling there. A walkway ignores
    /// `positive_lateral`. On a sidewalk it is the half by the carriageway. `O(1)`,
    /// allocation-free.
    pub(crate) fn cycle_half(&self, positive_lateral: bool) -> Option<CycleHalf> {
        let cycling = self.sidewalk_widths.cycling();
        if !cycling.any() {
            return None;
        }
        if self.primary_type == TransitType::Foot {
            let towards = if cycling.right() { 1.0 } else { -1.0 };
            let width_m = cycle_half_width_m(self.width);
            return Some(CycleHalf {
                line_m: towards * (self.width * 0.5 - width_m),
                towards,
                width_m,
            });
        }
        if !cycling.on_lateral(positive_lateral) {
            return None;
        }
        let (side, outwards) = if positive_lateral {
            (-1, 1.0)
        } else {
            (1, -1.0)
        };
        let width_m = cycle_half_width_m(self.sidewalk_widths.on_lateral(positive_lateral));
        // The line is measured outwards from the carriageway, on whichever side it runs.
        let kerb_m = self.frontage_half_width_m(side);
        Some(CycleHalf {
            line_m: outwards * (kerb_m + width_m),
            towards: -outwards,
            width_m: width_m - CURB_BAND_WIDTH_M,
        })
    }

    /// The signed lateral offset of the middle of the cycling part (`cycling`) or the walking part
    /// beside [`Self::cycle_half`], in metres of the edge's forward frame; `None` without cycling
    /// there. `O(1)`.
    pub(crate) fn split_middle_m(&self, positive_lateral: bool, cycling: bool) -> Option<f32> {
        let half = self.cycle_half(positive_lateral)?;
        if cycling {
            return Some(half.line_m + half.towards * half.width_m * 0.5);
        }
        let whole_m = if self.primary_type == TransitType::Foot {
            self.width
        } else {
            self.sidewalk_widths.on_lateral(positive_lateral)
        };
        let walking_m = whole_m - cycle_half_width_m(whole_m);
        Some(half.line_m - half.towards * walking_m * 0.5)
    }

    /// The sides of this edge with a sidewalk (`ROAD-107`): the stored mask on a walked road,
    /// [`SidewalkSides::NONE`] on a walkway (its footpath is not a sidewalk) and on an edge
    /// nobody walks. Debug builds assert the invariant that a car road is walked (`FOOT`)
    /// exactly when it has a side, so an edge built without its mask fails here instead of
    /// losing its sidewalks quietly. `O(1)`.
    pub(crate) fn sidewalk_sides(&self) -> SidewalkSides {
        if self.allowed_types & TransitFlags::CAR != 0 {
            debug_assert_eq!(
                self.allowed_types & TransitFlags::FOOT != 0,
                self.sidewalks.any(),
                "a car road is walked exactly when it has a sidewalk side (ROAD-107)"
            );
        }
        if self.primary_type == TransitType::Foot || self.allowed_types & TransitFlags::FOOT == 0 {
            return SidewalkSides::NONE;
        }
        self.sidewalks
    }

    /// The median rules alone, for an edge of `allowed_types` with `fwd` + `bkw` lanes: valid
    /// dimensions, a car road, both directions (`ROAD-92`: a walkway has no median). Strokes,
    /// in-place edits and loads share them.
    pub(crate) fn validate_median(
        allowed_types: u8,
        fwd: u8,
        bkw: u8,
        median: Option<RoadMedian>,
    ) -> Result<(), &'static str> {
        let Some(median) = median else {
            return Ok(());
        };
        median.validate()?;
        if allowed_types & TransitFlags::CAR == 0 {
            return Err("median_requires_vehicle_road");
        }
        if fwd == 0 || bkw == 0 {
            return Err("median_requires_both_directions");
        }
        Ok(())
    }

    /// Whether a road of `allowed_types` with `fwd` + `bkw` lanes and `sidewalks` may carry
    /// `parking` (`PARK-05`): kerbside parking needs a car lane to park from and, side by side,
    /// a sidewalk to walk away on (a bay's access is on its own side, D4). The error is the
    /// stable refusal key. `O(1)`.
    pub(crate) fn validate_parking(
        allowed_types: u8,
        fwd: u8,
        bkw: u8,
        parking: RoadParking,
        sidewalks: SidewalkSides,
    ) -> Result<(), &'static str> {
        if parking == RoadParking::NONE {
            return Ok(());
        }
        if allowed_types & TransitFlags::CAR == 0 || fwd + bkw == 0 {
            return Err("parking_requires_vehicle_road");
        }
        if (parking.left && !sidewalks.left()) || (parking.right && !sidewalks.right()) {
            return Err("layout_parking_needs_sidewalk");
        }
        Ok(())
    }

    /// Whether the road's whole section lies at the carriageway's level, without a kerb step
    /// (`ROAD-148`): a gravel road on the ground. A gravel road's bridge deck or tunnel floor
    /// keeps the paved section. `O(1)`.
    pub(crate) fn lies_level(&self) -> bool {
        self.gravel && self.class == EdgeClass::Standard
    }

    /// The level of the bands beside this car road's carriageway: kerb, sidewalk and shoulder
    /// ([`Self::lies_level`]). `O(1)`.
    pub(crate) fn roadside_level(&self) -> Level {
        if self.lies_level() {
            Level::Ground
        } else {
            Level::Raised
        }
    }

    /// Whether a road of `median`, `parking` and `sidewalks` may be `gravel` (`ROAD-148`): a
    /// gravel road is plain, with a sidewalk on both sides and neither a median nor a parking
    /// lane, else `gravel_plain_only` (a turn pocket is refused by [`Self::validate_pocket`]).
    /// Strokes and in-place edits ask this of a road, loads through [`Self::validate_gravel`].
    /// `O(1)`.
    pub(crate) fn validate_gravel_section(
        gravel: bool,
        median: Option<RoadMedian>,
        parking: RoadParking,
        sidewalks: SidewalkSides,
    ) -> Result<(), &'static str> {
        if gravel
            && (median.is_some()
                || parking != RoadParking::NONE
                || sidewalks != SidewalkSides::BOTH)
        {
            return Err("gravel_plain_only");
        }
        Ok(())
    }

    /// [`Self::validate_gravel_section`] of this edge. A roundabout's ring edge is left to its own
    /// section rule (`roundabouts::validate_ring_edge`), which has one sidewalk: a ring may
    /// carry the flag later, with the cul-de-sac tool (`ROAD-149`). `O(1)`.
    pub(crate) fn validate_gravel(&self) -> Result<(), &'static str> {
        if self.roundabout.is_some() {
            return Ok(());
        }
        Self::validate_gravel_section(self.gravel, self.median, self.parking, self.sidewalks)
    }
}

impl RegionGraph {
    /// The narrowest walking room of the roads at `node`, metres, when all of them lie level
    /// ([`Edge::lies_level`]), so the junction is gravel throughout (`ROAD-148`); `None` at any
    /// other node, one of walkways alone included. `O(degree)`.
    pub(crate) fn level_side_m(&self, node: u32) -> Option<f32> {
        let mut side_m: Option<f32> = None;
        for &edge in self.node_adjacency(node) {
            let Some(edge) = self.get_edge(edge).filter(|edge| !edge.deleted) else {
                continue;
            };
            if edge.primary_type != TransitType::Road {
                continue;
            }
            if !edge.lies_level() {
                return None;
            }
            let narrower = [false, true]
                .map(|positive| edge.sidewalk_widths.on_lateral(positive))
                .into_iter()
                .fold(side_m.unwrap_or(f32::MAX), f32::min);
            side_m = Some(narrower);
        }
        side_m
    }

    /// Whether `node` is a lane transition (`ROAD-95`): typed [`NodeType::LaneTransition`] and
    /// joining exactly two live edges. Every rule that treats the node specially reads this, so
    /// the type is inert once a third arm or a removal changes the degree. `O(degree)`.
    pub(crate) fn is_lane_transition(&self, node: u32) -> bool {
        let node = self.get_valid_node(node);
        self.node(node).node_type == NodeType::LaneTransition
            && self.live_node_connection_count(node) == 2
    }

    /// Resets each of `nodes` that is typed [`NodeType::LaneTransition`] but no longer joins two
    /// live edges to [`NodeType::Junction`] (`ROAD-95`): a bulldozed pocket pair leaves a road
    /// end, not a hidden node. Not a border role, so the role revision is kept. `O(sum of
    /// degrees)`.
    pub(crate) fn reset_stale_lane_transitions(&mut self, nodes: impl IntoIterator<Item = u32>) {
        for node in nodes {
            let node = self.get_valid_node(node);
            if self.node(node).node_type == NodeType::LaneTransition
                && !self.is_lane_transition(node)
            {
                self.nodes[node as usize].node_type = NodeType::Junction;
            }
        }
    }

    /// Gives edge `id` the turn pocket `pocket` (`ROAD-95`), or removes its pocket: the lanes of
    /// the direction a pocket serves change by the difference in pocket lanes and the width with
    /// them; the centreline, id and everything else are kept. The result must pass
    /// [`Edge::validate_pocket`]. The pocket's transition node and the split are the pocket edit's;
    /// callers re-lay out both end nodes and rebuild their lanes. `O(1)`.
    pub fn set_edge_pocket(&mut self, id: usize, pocket: Option<RoadPocket>) {
        let edge = self.edge_mut(id);
        edge.set_pocket(pocket);
        debug_assert_eq!(edge.validate_pocket(), Ok(()));
    }

    /// Gives edge `id` `fwd` forward and `bkw` backward lanes, `median`, `parking`, and their width,
    /// and its road type's `attributes` (`ROAD-101`): the sidewalk sides and `FOOT` from
    /// `sidewalks` (`ROAD-107`), the speed limit (the routing `base_cost` recomputed from it when
    /// it changes),
    /// `no_building_spawn` from `zoning`, `no_street_lights` from `street_lights` and `gravel`
    /// (`ROAD-148`). Keeps its centreline, id, class and everything else
    /// (`ROAD-80`). The cross-section must pass [`Edge::validate_cross_section`] and
    /// [`Edge::validate_gravel_section`]. The spatial
    /// index reads the centreline only, so it is kept. Callers re-lay out
    /// both end nodes and rebuild their lanes, as `SimCore`'s in-place edit does. `O(1)`, or
    /// `O(points)` for a speed change.
    pub(crate) fn set_edge_cross_section(
        &mut self,
        id: usize,
        fwd: u8,
        bkw: u8,
        median: Option<RoadMedian>,
        parking: RoadParking,
        attributes: RoadAttributes,
    ) {
        let edge = self.edge_mut(id);
        debug_assert_eq!(
            edge.validate_cross_section(fwd, bkw, median, parking, attributes.sidewalks),
            Ok(())
        );
        debug_assert_eq!(
            Edge::validate_gravel_section(attributes.gravel, median, parking, attributes.sidewalks),
            Ok(())
        );
        edge.fwd_lanes = fwd;
        edge.bkw_lanes = bkw;
        edge.median = median;
        edge.parking = parking;
        edge.width = attributes.carriageway_width_m(fwd, bkw, median, parking);
        if edge.primary_type == TransitType::Road {
            edge.set_sidewalks(attributes.sidewalks);
            edge.sidewalk_widths = attributes.sidewalk_widths.for_sides(attributes.sidewalks);
        } else {
            edge.sidewalk_widths = attributes.sidewalk_widths.for_walkway();
        }
        edge.no_building_spawn = !attributes.zoning;
        edge.no_street_lights = !attributes.street_lights;
        edge.gravel = attributes.gravel;
        if edge.speed_limit.to_bits() != attributes.speed_ms.to_bits() {
            edge.speed_limit = attributes.speed_ms;
            edge.base_cost = CostCalculator::calculate_costs(edge).0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `ROAD-153`: the cycling sides travel with the widths, mirrored with them and dropped with
    // their sidewalk; the halves lie inside the path, by the carriageway on a road.
    #[test]
    fn cycling_follows_its_side() {
        let widths = SidewalkWidths::new(4.0, 3.5).unwrap();
        let split = widths.with_cycling(SidewalkSides::LEFT);
        assert_eq!(
            (split.on_lateral(false), split.on_lateral(true)),
            (4.0, 3.5)
        );
        assert_eq!(split.cycling(), SidewalkSides::LEFT);
        assert_eq!(
            split.reversed(),
            SidewalkWidths::new(3.5, 4.0)
                .unwrap()
                .with_cycling(SidewalkSides::RIGHT)
        );
        assert_eq!(
            split.for_sides(SidewalkSides::RIGHT).cycling(),
            SidewalkSides::NONE
        );
        assert_eq!(split.for_walkway().cycling(), SidewalkSides::LEFT);
        assert_eq!(split.for_walkway().widest_m(), SIDEWALK_WIDTH_MIN_M);
        assert_eq!(
            split.validate_cycling(None, SidewalkSides::RIGHT),
            Err("cycling_needs_sidewalk")
        );
        assert_eq!(
            split.validate_cycling(Some(3.0), SidewalkSides::NONE),
            Err(CYCLING_NEEDS_WIDTH)
        );

        let road = Edge {
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            width: 7.0,
            fwd_lanes: 1,
            bkw_lanes: 1,
            sidewalks: SidewalkSides::BOTH,
            sidewalk_widths: split,
            ..Default::default()
        };
        assert_eq!(road.cycle_half(true), None);
        let half = road.cycle_half(false).unwrap();
        assert_eq!((half.line_m, half.towards), (-5.5, 1.0));
        assert!((half.width_m - 1.85).abs() < 1e-6);
        let path = Edge {
            primary_type: TransitType::Foot,
            allowed_types: TransitFlags::FOOT,
            width: 3.5,
            sidewalk_widths: SidewalkWidths::DEFAULT.with_cycling(SidewalkSides::RIGHT),
            ..Default::default()
        };
        let half = path.cycle_half(false).unwrap();
        assert_eq!((half.line_m, half.towards, half.width_m), (-0.25, 1.0, 2.0));
    }

    #[test]
    fn median_validation_refuses_one_way_footpaths_and_invalid_dimensions() {
        let edge = Edge {
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            sidewalks: SidewalkSides::BOTH,
            ..Default::default()
        };
        let median = RoadMedian::from_tool(2, 5.0).unwrap();
        assert_eq!(
            edge.validate_cross_section(1, 0, median, RoadParking::NONE, SidewalkSides::BOTH),
            Err("median_requires_both_directions")
        );
        assert_eq!(
            edge.validate_cross_section(0, 1, median, RoadParking::NONE, SidewalkSides::BOTH),
            Err("median_requires_both_directions")
        );
        assert!(
            edge.validate_cross_section(1, 1, median, RoadParking::NONE, SidewalkSides::BOTH)
                .is_ok()
        );
        assert_eq!(
            Edge::validate_median(TransitFlags::FOOT, 1, 1, median),
            Err("median_requires_vehicle_road")
        );
        let foot = Edge {
            primary_type: TransitType::Foot,
            allowed_types: TransitFlags::FOOT,
            ..Default::default()
        };
        assert_eq!(
            foot.validate_cross_section(0, 0, median, RoadParking::NONE, SidewalkSides::NONE),
            Err("median_requires_vehicle_road")
        );
        assert!(RoadMedian::from_tool(1, f32::NAN).is_err());
        assert!(RoadMedian::from_tool(3, 0.5).is_err());
        assert_eq!(RoadMedian::from_tool(4, 1.0), Err("unknown_median_style"));
        assert_eq!(RoadMedian::from_tool(0, 99.0), Ok(None));
        for style in 1..=3 {
            let median = RoadMedian::from_tool(style, 2.0).unwrap();
            assert_eq!(RoadMedian::style_code(median), style);
        }
    }

    #[test]
    fn each_style_defaults_to_a_width_it_accepts() {
        for style in MedianStyle::ALL {
            let width_m = RoadMedian::default_width_m(style);
            let median = RoadMedian::from_tool(style as i32, width_m)
                .unwrap()
                .unwrap();
            assert_eq!(median.style, style);
        }
    }

    #[test]
    fn a_median_widens_the_road_and_parts_the_lane_groups() {
        let mut edge = Edge {
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            sidewalks: SidewalkSides::BOTH,
            fwd_lanes: 2,
            bkw_lanes: 2,
            ..Default::default()
        };
        assert_eq!(edge.median_half_width(), 0.0);
        assert_eq!(
            Edge::cross_section_width_m(2, 2, None, RoadParking::NONE),
            14.0
        );
        let grass = RoadMedian::from_tool(2, 4.0).unwrap();
        assert_eq!(
            Edge::cross_section_width_m(2, 2, grass, RoadParking::NONE),
            18.0
        );
        edge.median = grass;
        assert_eq!(edge.median_half_width(), 2.0);
        assert_eq!(
            edge.effective_vehicle_frontage_access(),
            VehicleFrontageAccess::SameSideOnly
        );
        edge.median = RoadMedian::from_tool(1, 1.0).unwrap();
        assert_eq!(edge.median_half_width(), 0.5);
        assert_eq!(
            edge.effective_vehicle_frontage_access(),
            edge.vehicle_frontage_access
        );
    }

    #[test]
    fn kerbside_parking_widens_the_road_and_shifts_the_lanes_off_its_side() {
        let mut edge = Edge {
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            fwd_lanes: 1,
            bkw_lanes: 1,
            ..Default::default()
        };
        let right = RoadParking {
            left: false,
            right: true,
        };
        let both = RoadParking {
            left: true,
            right: true,
        };
        assert_eq!(Edge::cross_section_width_m(1, 1, None, right), 9.5);
        assert_eq!(Edge::cross_section_width_m(1, 1, None, both), 12.0);
        // A 2 m footpath-width floor applies to the lanes, not to the parking added after it.
        assert_eq!(Edge::cross_section_width_m(0, 0, None, right), 4.5);
        edge.parking = right;
        assert_eq!(edge.lane_group_offset(), -1.25);
        edge.parking = both;
        assert_eq!(edge.lane_group_offset(), 0.0);
        for code in 0..4 {
            assert_eq!(
                RoadParking::from_code(code).map(RoadParking::code),
                Some(code)
            );
        }
        assert_eq!(RoadParking::from_code(4), None);
    }

    // D4: a parking lane needs its own side's sidewalk, side by side, after the car-road rule.
    #[test]
    fn parking_needs_a_sidewalk_on_its_own_side() {
        let car = TransitFlags::CAR | TransitFlags::FOOT;
        let check = |parking, sides| {
            Edge::validate_parking(car, 1, 1, RoadParking::from_code(parking).unwrap(), sides)
        };
        let refused = Err("layout_parking_needs_sidewalk");
        for (code, sides, verdict) in [
            (0, SidewalkSides::NONE, Ok(())),
            (1, SidewalkSides::LEFT, Ok(())),
            (2, SidewalkSides::RIGHT, Ok(())),
            (3, SidewalkSides::BOTH, Ok(())),
            (1, SidewalkSides::RIGHT, refused),
            (2, SidewalkSides::LEFT, refused),
            (3, SidewalkSides::LEFT, refused),
            (3, SidewalkSides::RIGHT, refused),
            (1, SidewalkSides::NONE, refused),
        ] {
            assert_eq!(
                check(code, sides),
                verdict,
                "parking {code}, sides {sides:?}"
            );
        }
        assert_eq!(
            Edge::validate_parking(
                TransitFlags::FOOT,
                0,
                0,
                RoadParking::from_code(1).unwrap(),
                SidewalkSides::NONE
            ),
            Err("parking_requires_vehicle_road"),
        );
    }

    // D5: which kerb a pocket moves, in the edge's forward frame, at either end.
    #[test]
    fn a_pocket_moves_the_kerb_its_lane_lies_towards() {
        let pocket = |end, left, right, median| Edge {
            primary_type: TransitType::Road,
            allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
            fwd_lanes: 2,
            bkw_lanes: 1,
            median,
            pocket: RoadPocket::of(end, left, right),
            ..Default::default()
        };
        let sides = |edge: Edge| (edge.pocket_moves_kerb(false), edge.pocket_moves_kerb(true));
        assert_eq!(sides(Edge::default()), (false, false));
        assert_eq!(
            sides(pocket(EdgeEnd::End, false, true, None)),
            (false, true)
        );
        assert_eq!(
            sides(pocket(EdgeEnd::Start, false, true, None)),
            (true, false)
        );
        assert_eq!(
            sides(pocket(EdgeEnd::End, true, false, None)),
            (true, false)
        );
        assert_eq!(sides(pocket(EdgeEnd::End, true, true, None)), (true, true));
    }

    #[test]
    fn pocket_add_remove_keeps_parking_width_and_base_lane_offsets() {
        for code in 0..4 {
            let parking = RoadParking::from_code(code).unwrap();
            let mut edge = Edge {
                primary_type: TransitType::Road,
                allowed_types: TransitFlags::CAR | TransitFlags::FOOT,
                fwd_lanes: 1,
                bkw_lanes: 1,
                width: Edge::cross_section_width_m(1, 1, None, parking),
                parking,
                ..Default::default()
            };
            let width = edge.width;
            let offset = edge.lane_group_offset();
            edge.set_pocket(RoadPocket::of(EdgeEnd::End, false, true));
            assert_eq!(edge.width, width + config::LANE_WIDTH);
            assert_eq!(edge.lane_group_offset(), offset);
            assert_eq!(edge.parking, parking);
            edge.set_pocket(None);
            assert_eq!(edge.width, width);
            assert_eq!(edge.lane_group_offset(), offset);
        }
    }
}

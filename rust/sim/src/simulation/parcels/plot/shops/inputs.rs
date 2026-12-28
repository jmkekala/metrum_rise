// SPDX-License-Identifier: GPL-3.0-or-later

//! The shop recipe's inputs (`docs/parcels.md` section 21.4, "Inputs"), read once per asset:
//! the building box, the main door, the loading door and the places. The recipe's float reads
//! are here; everything after them is integer.

use super::super::DOOR_RECESS_MM;
use super::super::inputs::{crosses_open, turn};
use super::{
    BAY_LENGTH_MM, BAY_WIDTH_MM, DOCK_WALL_CLEARANCE_MM, FRONT_ROOM_MM, Forecourt, LANE_MM,
    ROWS_MAX, ShopRefusal,
};
use crate::assets::asset::structure_footprint;
use crate::assets::asset::walls::AssetWalls;
use crate::assets::{Anchor, AssetEntry};
use crate::simulation::buildings::allocator::main_entrance_anchor;

// No input of a shop lies over a kilometre from its origin; the layout keeps `i32`.
pub(in crate::simulation::parcels::plot) const LIMIT_MM: i64 = 1_000_000;
// A loading bay's length when its anchor states none: the lot proof's default (`lots.rs`).
pub(in crate::simulation::parcels::plot) const DEFAULT_BAY_LENGTH_M: f32 = 5.0;

/// What the shop recipe reads of an asset, in the need's frame `(along, back)` from the asset's
/// origin, millimetres. Read once per asset ([`ShopInputs::read`]); a plot reads it for every
/// parcel it is tried on.
#[derive(Clone, Debug)]
pub struct ShopInputs {
    // the asset-local frontage axis (`PlotNeed::front`)
    pub(in crate::simulation::parcels::plot) front: [i8; 2],
    // the building box [A0, A1] x [B0, B1]; B0 the front face
    pub(in crate::simulation::parcels::plot) box_lo: [i64; 2],
    pub(in crate::simulation::parcels::plot) box_hi: [i64; 2],
    // the main door's position; it opens on the front face
    pub(in crate::simulation::parcels::plot) door: [i64; 2],
    // the places, `m` = the economy profile's worker capacity
    pub(in crate::simulation::parcels::plot) places: u8,
    // the loading door on the front face, when the asset has one: its position, a door in a recess
    // at its point on the face
    pub(in crate::simulation::parcels::plot) dock: Option<[i64; 2]>,
    // how far behind `dock` the bay stands, the wall clearance short of a stated door in a clear
    // recess (`dock_recess`); 0 at the face
    pub(in crate::simulation::parcels::plot) recess: i64,
    // the forecourt of a shop with lanes along the street through its box; no dock then
    pub(in crate::simulation::parcels::plot) forecourt: Option<Forecourt>,
    // the main entrance anchor as authored, the building's own (21.2)
    pub(in crate::simulation::parcels::plot) entrance: Anchor,
}

// The box `[lo, hi]` of an asset's structure parts in `(along, back)` for the frontage `front`,
// lower ends `floor(1000 x)`, upper ends `ceil(1000 x)`: input 1 of 21.3, read the same way.
// A yard prop of an authored lot (`MeshPart::yard`, `PARCEL-92`) is no part of the building.
// `None` without a part over the dressing height. O(parts).
pub(in crate::simulation::parcels::plot) fn building_box(
    entry: &AssetEntry,
    front: [i8; 2],
) -> Option<([i64; 2], [i64; 2])> {
    let ff = front.map(f64::from);
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for [[x0, z0], [x1, z1]] in entry
        .manifest
        .mesh_parts
        .iter()
        .filter(|part| !part.yard)
        .filter_map(structure_footprint)
    {
        for p in [[x0, z0], [x0, z1], [x1, z1], [x1, z0]] {
            let q = turn(ff, p.map(f64::from));
            for c in 0..2 {
                lo[c] = lo[c].min(q[c]);
                hi[c] = hi[c].max(q[c]);
            }
        }
    }
    // an f32 times 1000 is exact in f64
    (lo[0] <= hi[0]).then(|| {
        (
            lo.map(|v| (v * 1000.0).floor() as i64),
            hi.map(|v| (v * 1000.0).ceil() as i64),
        )
    })
}

// An asset-local float point to whole millimetres, halves away from zero.
pub(in crate::simulation::parcels::plot) fn mm(v: f32) -> i64 {
    (f64::from(v) * 1000.0).round() as i64
}

// Whether a forward `[x, z]` seen from the street opens on the front face: `-fb >= |fa|`.
pub(in crate::simulation::parcels::plot) fn faces_front(front: [i8; 2], forward: [f32; 2]) -> bool {
    let [fa, fb] = turn(front.map(f64::from), forward.map(f64::from));
    -fb >= fa.abs()
}

// Whether an edge of the yard's walls has a point strictly inside `strip`, `[a0, b0, a1, b1]` in
// the need's frame of the frontage axis `front`. O(wall points), no allocation.
pub(in crate::simulation::parcels::plot) fn meets_walls(walls: &AssetWalls, front: [i64; 2], strip: [i64; 4]) -> bool {
    walls.yard().any(|ring| {
        (0..ring.len()).any(|i| {
            let ends = [ring[i], ring[(i + 1) % ring.len()]];
            let [p, q] = ends.map(|v| turn(front, [mm(v[0]), mm(v[1])]));
            crosses_open(p, q, strip)
        })
    })
}

// The recess rule of a stated front loading door (`PARCEL-93`, both recipes): how far behind the
// box's face `b0` the bay of the door `[la, lb]` stands. A door behind the face has its bay moved
// in to `DOCK_WALL_CLEARANCE_MM` before it (one no deeper than that stays at the face) when the
// truck's bay goes in: no edge of the yard's walls has a point strictly inside the bay's width
// straight out from the door, from `DOOR_RECESS_MM` before it (the door's own wall is not met) to
// a bay's length before the face (so a wall round the whole recess is met at its street side).
// Else, and for an asset without a footprint (its wall is its plan box), 0: at the face.
// O(wall points), no allocation.
pub(in crate::simulation::parcels::plot) fn dock_recess(
    walls: &AssetWalls,
    front: [i64; 2],
    b0: i64,
    [la, lb]: [i64; 2],
) -> i64 {
    let (half, end) = (BAY_WIDTH_MM / 2, (lb - DOOR_RECESS_MM).max(b0));
    let strip = [la - half, b0 - BAY_LENGTH_MM, la + half, end];
    if lb <= b0 || !walls.has_footprint() || meets_walls(walls, front, strip) {
        return 0;
    }
    (lb - b0 - DOCK_WALL_CLEARANCE_MM).max(0)
}

impl ShopInputs {
    /// The recipe's inputs of a registered asset (21.4): the frontage axis of its plot need; the
    /// building box as 21.3's input 1; the main door rounded to the millimetre (halves away from
    /// zero), which must open on the front face (`-fb >= |fa|`, else [`ShopRefusal::SideDoor`]);
    /// the places `m = workers`, `1 ..= 255` (the caller reads
    /// `BuildingAllocator::staff_places_of`); the loading door.
    ///
    /// **The loading door** (21.5, [`crate::assets::AssetManifest::loading_doors`]): the
    /// asset's `loading_door` anchors when it states any (round P13f); else each `loading_bay`
    /// anchor a truck may stop at (class `freight` or none) read as a door at its far end,
    /// position plus forward times length, facing back along it, at most [`BAY_WIDTH_MM`] wide.
    /// None: no dock. One on the front face, on or in front of the box's face (`b <= B0`; a stated
    /// door in a recess behind it is laid from the face, `b = B0`, its bay at the door itself when
    /// the recess is clear, `dock_recess`) and at least half the lane and
    /// half the walk (2,850) from the main door along `a`: the dock lane. Any other:
    /// [`ShopRefusal::LoadingDoor`] (no shipped shop).
    ///
    /// The walk test of 21.3 step 6 is made here, against the porch strip from the door to the
    /// box's face less its first [`super::super::DOOR_RECESS_MM`]: no edge of the yard's walls
    /// may have a point strictly inside it, else [`ShopRefusal::NoWalk`].
    ///
    /// **The forecourt** ([`Forecourt::read`]): a shop with a lane along the street through its
    /// box. It has no dock (any loading door is [`ShopRefusal::LoadingDoor`]), its places are one
    /// column before the door's line (at most [`ROWS_MAX`], and no more than stand between the
    /// box's street edge and that line, else [`ShopRefusal::Forecourt`]), and the walk test reads
    /// the front path's strip in place of the porch's.
    ///
    /// O(parts + anchors + wall points, and lanes × islands with a forecourt), once per asset;
    /// allocates the entrance's clone and a forecourt's lists.
    pub fn read(entry: &AssetEntry, workers: u32) -> Result<ShopInputs, ShopRefusal> {
        let manifest = &entry.manifest;
        manifest.building.as_ref().ok_or(ShopRefusal::NotAShop)?;
        let front = entry.plot_need().ok_or(ShopRefusal::NotAShop)?.front;
        let (box_lo, box_hi) = building_box(entry, front).ok_or(ShopRefusal::NoBox)?;
        let fi = front.map(i64::from);
        let anchor = main_entrance_anchor(&manifest.anchors).ok_or(ShopRefusal::NoDoor)?;
        if !faces_front(front, [anchor.forward[0], anchor.forward[2]]) {
            return Err(ShopRefusal::SideDoor);
        }
        let door = turn(fi, [mm(anchor.position[0]), mm(anchor.position[2])]);
        let forecourt = Forecourt::read(entry, front, [box_lo, box_hi], door)?;
        if forecourt.is_some() && manifest.loading_doors(DEFAULT_BAY_LENGTH_M).next().is_some() {
            return Err(ShopRefusal::LoadingDoor);
        }
        let (mut dock, mut front_door) = (None, None);
        for door in manifest.loading_doors(DEFAULT_BAY_LENGTH_M) {
            // a bay is the dock: no wider than the recipe's; a stated door's width is the door's
            let wide = !door.stated && mm(door.width_m) > BAY_WIDTH_MM;
            if dock.is_some() || !faces_front(front, door.outward) || wide {
                return Err(ShopRefusal::LoadingDoor);
            }
            let [la, lb] = turn(fi, door.point.map(mm));
            if door.stated {
                front_door = Some([la, lb]);
            }
            // a stated door in a recess behind the box's face: its lane from the face, straight out
            dock = Some([la, if door.stated { lb.min(box_lo[1]) } else { lb }]);
        }
        // the lane must stand in front of the box and clear of the main door's porch and path
        if let Some([la, lb]) = dock
            && (lb > box_lo[1]
                || (la - door[0]).abs() < (LANE_MM + super::super::WALK_WIDTH_MM) / 2)
        {
            return Err(ShopRefusal::LoadingDoor);
        }
        if (box_lo.iter())
            .chain(&box_hi)
            .chain(&door)
            .chain(dock.iter().flatten())
            .chain(front_door.iter().flatten())
            .any(|v| v.abs() > LIMIT_MM)
        {
            return Err(ShopRefusal::NoBox);
        }
        let places = u8::try_from(workers)
            .ok()
            .filter(|&n| n > 0)
            .ok_or(ShopRefusal::Workers)?;
        let rows = (door[1] - box_lo[1] - FRONT_ROOM_MM) / super::super::PLACE_WIDTH_MM;
        if forecourt.is_some() && i64::from(places) > rows.min(ROWS_MAX) {
            return Err(ShopRefusal::Forecourt);
        }
        let mut shop = ShopInputs {
            front,
            box_lo,
            box_hi,
            door,
            places,
            dock,
            recess: 0,
            forecourt,
            entrance: anchor.clone(),
        };
        let walls = entry.walls.as_ref().ok_or(ShopRefusal::NoBox)?;
        if meets_walls(walls, fi, shop.walk_test_strip()) {
            return Err(ShopRefusal::NoWalk);
        }
        shop.recess = front_door.map_or(0, |door| dock_recess(walls, fi, box_lo[1], door));
        Ok(shop)
    }

    /// The places `m`.
    pub fn places(&self) -> u8 {
        self.places
    }

    /// Whether the asset has a loading door, and so a dock lane.
    pub fn has_dock(&self) -> bool {
        self.dock.is_some()
    }

    // The box's width `w` and depth `d`.
    pub(in crate::simulation::parcels::plot) fn size(&self) -> (i64, i64) {
        (
            self.box_hi[0] - self.box_lo[0],
            self.box_hi[1] - self.box_lo[1],
        )
    }

    // The walk test's strip (21.3 step 6 for a front door): from the box's face to the door, less
    // `DOOR_RECESS_MM` at the door's end, `WALK_WIDTH_MM` wide; empty when the door stands on or
    // outside the face. With a forecourt the front path's strip, from the box's left end past the
    // door.
    pub(in crate::simulation::parcels::plot) fn walk_test_strip(&self) -> [i64; 4] {
        let ([a, b], h) = (self.door, super::super::WALK_WIDTH_MM / 2);
        if self.forecourt.is_some() {
            return [self.box_lo[0], b - super::super::WALK_WIDTH_MM, a + h, b];
        }
        let b0 = self.box_lo[1].min(b);
        [a - h, b0, a + h, (b - super::super::DOOR_RECESS_MM).max(b0)]
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ShopInputs {
    // A shop of the given inputs, for tests by coordinates; front `+Z`.
    pub(in crate::simulation::parcels::plot) fn of(
        box_lo: [i64; 2],
        box_hi: [i64; 2],
        door: [i64; 2],
        places: u8,
        dock: Option<[i64; 2]>,
    ) -> ShopInputs {
        let mut entrance = super::super::HouseInputs::of(
            [0, 1],
            box_lo,
            box_hi,
            door,
            super::super::DoorFace::Front,
            1,
        )
        .entrance;
        entrance.position = [door[0] as f32 / 1000.0, 0.0, -door[1] as f32 / 1000.0];
        ShopInputs {
            front: [0, 1],
            box_lo,
            box_hi,
            door,
            places,
            dock,
            recess: 0,
            forecourt: None,
            entrance,
        }
    }
}

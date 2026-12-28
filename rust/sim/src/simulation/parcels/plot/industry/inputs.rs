// SPDX-License-Identifier: GPL-3.0-or-later

//! The industry recipe's inputs (`docs/parcels.md` section 21.4, "Industry", inputs), read once
//! per asset: the shop recipe's inputs (the building box, the main door, the places and a
//! loading door on the front face) and the loading doors on the side faces. The recipe's float
//! reads are here; everything after them is integer.

use super::super::court::{court_extent, court_size};
use super::super::inputs::turn;
use super::super::shops::{
    BAY_WIDTH_MM, DEFAULT_BAY_LENGTH_M, LANE_MM, LIMIT_MM, ShopInputs, building_box, dock_recess,
    faces_front, meets_walls, mm,
};
use super::super::{DoorFace, WALK_WIDTH_MM};
use super::IndustryRefusal;
use crate::assets::AssetEntry;
use crate::simulation::buildings::allocator::main_entrance_anchor;

/// What the industry recipe reads of an asset, in the need's frame `(along, back)` from the
/// asset's origin, millimetres. Read once per asset ([`IndustryInputs::read`]); a plot reads it
/// for every parcel it is tried on.
#[derive(Clone, Debug)]
pub struct IndustryInputs {
    // the shop recipe's inputs: the box, the main door, the places, the entrance anchor, and the
    // loading door on the front face as its `dock`
    pub(super) main: ShopInputs,
    // the loading doors on the left and the right face, `[left, right]`
    pub(super) sides: [Option<[i64; 2]>; 2],
}

// The face a loading door opens on, from its outward direction `(fa, fb)` seen from the street:
// the front when `-fb >= |fa|`, the back when `fb >= |fa|` (both take the 45 degree ties), else
// the right when `fa > 0` and the left when `fa < 0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Face {
    Front,
    Side(DoorFace),
    Back,
}

fn face_of(front: [i8; 2], outward: [f32; 2]) -> Face {
    if faces_front(front, outward) {
        return Face::Front;
    }
    let [fa, fb] = turn(front.map(f64::from), outward.map(f64::from));
    if fb >= fa.abs() {
        Face::Back
    } else if fa > 0.0 {
        Face::Side(DoorFace::Right)
    } else {
        Face::Side(DoorFace::Left)
    }
}

impl IndustryInputs {
    /// The recipe's inputs of a registered asset (21.4, "Industry"): the frontage axis of its
    /// plot need; the building box as 21.3's input 1; the main door rounded to the millimetre
    /// (halves away from zero), which must open on the front face (`-fb >= |fa|`, else
    /// [`IndustryRefusal::SideDoor`]); the places `m = workers`, `1 ..= 255` (the caller reads
    /// `BuildingAllocator::staff_places_of`); the loading doors.
    ///
    /// **The loading doors** (21.5, [`crate::assets::AssetManifest::loading_doors`]): the
    /// asset's `loading_door` anchors when it states any (round P13f), each served at the face it
    /// opens on when it stands in a recess behind it (straight out from the door), a front door
    /// besides at the door itself when the recess is clear (below); else each
    /// `loading_bay` anchor a truck may stop at (class `freight` or none) read as a door at its
    /// far end, position plus forward times length (the lot proof's 5 m when none is stated),
    /// facing back along it, at most [`BAY_WIDTH_MM`] wide. Its face by its outward direction
    /// `(fa, fb)`: front when
    /// `-fb >= |fa|`, back when `fb >= |fa|`, else right (`fa > 0`) or left. Served: none (no
    /// dock: the kerb stop); one on the front face, as the shop recipe's (on or in front of the
    /// box's face, at least 2,850 from the main door along `a`); one on the right face, on or
    /// outside it (`a >= A1`), one on the left (`a <= A0`), or one on each; a side door's main
    /// door at least 600 (half the walk) inside the box's end on the door's side, so the front
    /// path never reaches the apron. A door on the back face: [`IndustryRefusal::BackDoor`]; any
    /// other: [`IndustryRefusal::LoadingDoor`]. With a door on each side face the court must be no
    /// wider than the box ([`IndustryRefusal::Court`]).
    ///
    /// **The recess** (`PARCEL-93`): a stated front door behind the box's face has its bay moved
    /// in to the door, the wall clearance short of it, when the walls leave the bay's width clear
    /// (the shop recipe's `dock_recess`, one rule for both); else the bay stays at the face.
    ///
    /// The walk test of 21.3 step 6 is made here, against the porch strip from the door to the
    /// box's face less its first [`super::super::DOOR_RECESS_MM`]: no edge of the yard's walls
    /// may have a point strictly inside it, else [`IndustryRefusal::NoWalk`].
    ///
    /// O(parts + anchors + wall points), once per asset; allocates only the entrance's clone.
    pub fn read(entry: &AssetEntry, workers: u32) -> Result<IndustryInputs, IndustryRefusal> {
        let manifest = &entry.manifest;
        manifest
            .building
            .as_ref()
            .ok_or(IndustryRefusal::NotAFactory)?;
        let front = entry.plot_need().ok_or(IndustryRefusal::NotAFactory)?.front;
        let (box_lo, box_hi) = building_box(entry, front).ok_or(IndustryRefusal::NoBox)?;
        let fi = front.map(i64::from);
        let anchor = main_entrance_anchor(&manifest.anchors).ok_or(IndustryRefusal::NoDoor)?;
        if !faces_front(front, [anchor.forward[0], anchor.forward[2]]) {
            return Err(IndustryRefusal::SideDoor);
        }
        let door = turn(fi, [mm(anchor.position[0]), mm(anchor.position[2])]);
        let (mut dock, mut sides, mut front_door) = (None, [None; 2], None);
        for door in manifest.loading_doors(DEFAULT_BAY_LENGTH_M) {
            // a bay is the dock: no wider than the recipe's; a stated door's width is the door's
            if !door.stated && mm(door.width_m) > BAY_WIDTH_MM {
                return Err(IndustryRefusal::LoadingDoor);
            }
            let face = face_of(front, door.outward);
            let slot = match face {
                Face::Front => &mut dock,
                Face::Side(DoorFace::Left) => &mut sides[0],
                Face::Side(_) => &mut sides[1],
                Face::Back => return Err(IndustryRefusal::BackDoor),
            };
            if slot.is_some() {
                return Err(IndustryRefusal::LoadingDoor);
            }
            let [la, lb] = turn(fi, door.point.map(mm));
            if door.stated && face == Face::Front {
                front_door = Some([la, lb]);
            }
            // a stated door in a recess behind the face it opens on is served at that face,
            // straight out from the door
            *slot = Some(match (door.stated, face) {
                (false, _) => [la, lb],
                (true, Face::Side(DoorFace::Left)) => [la.min(box_lo[0]), lb],
                (true, Face::Side(_)) => [la.max(box_hi[0]), lb],
                (true, _) => [la, lb.min(box_lo[1])],
            });
        }
        let places = u8::try_from(workers)
            .ok()
            .filter(|&n| n > 0)
            .ok_or(IndustryRefusal::Workers)?;
        let mut factory = IndustryInputs {
            main: ShopInputs {
                front,
                box_lo,
                box_hi,
                door,
                places,
                dock,
                recess: 0,
                forecourt: None,
                entrance: anchor.clone(),
            },
            sides,
        };
        factory.check_doors()?;
        if (box_lo.iter())
            .chain(&box_hi)
            .chain(&door)
            .chain(dock.iter().flatten())
            .chain(sides.iter().flatten().flatten())
            .chain(front_door.iter().flatten())
            .any(|v| v.abs() > LIMIT_MM)
        {
            return Err(IndustryRefusal::NoBox);
        }
        let walls = entry.walls.as_ref().ok_or(IndustryRefusal::NoBox)?;
        if meets_walls(walls, fi, factory.main.walk_test_strip()) {
            return Err(IndustryRefusal::NoWalk);
        }
        factory.main.recess = front_door.map_or(0, |door| dock_recess(walls, fi, box_lo[1], door));
        Ok(factory)
    }

    // The served combinations and places of the loading doors, and the court between two
    // aprons (see `read`). O(1).
    fn check_doors(&self) -> Result<(), IndustryRefusal> {
        let (shop, [left, right]) = (&self.main, self.sides);
        let ([a0, b0], [a1, _], [ad, _]) = (shop.box_lo, shop.box_hi, shop.door);
        let half_walk = WALK_WIDTH_MM / 2;
        let refused = match shop.dock {
            // the shop recipe's front lane: in front of the face, clear of the main door's walk
            Some([la, lb]) => {
                left.is_some()
                    || right.is_some()
                    || lb > b0
                    || (la - ad).abs() < (LANE_MM + WALK_WIDTH_MM) / 2
            }
            None => {
                left.is_some_and(|[la, _]| la > a0 || ad - half_walk < a0)
                    || right.is_some_and(|[la, _]| la < a1 || ad + half_walk > a1)
            }
        };
        if refused {
            return Err(IndustryRefusal::LoadingDoor);
        }
        let (columns, rows) = court_size(shop.places);
        if left.is_some() && right.is_some() && court_extent(columns, rows).0 > a1 - a0 {
            return Err(IndustryRefusal::Court);
        }
        Ok(())
    }

    /// The places `m`.
    pub fn places(&self) -> u8 {
        self.main.places
    }

    /// The number of loading doors, each with its dock: 0 to 2.
    pub fn docks(&self) -> usize {
        usize::from(self.main.dock.is_some()) + self.sides.iter().flatten().count()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl IndustryInputs {
    // A factory of the given inputs, for tests by coordinates; front `+Z`. `doors` are the
    // loading doors on the front, left and right faces.
    pub(super) fn of(
        box_lo: [i64; 2],
        box_hi: [i64; 2],
        door: [i64; 2],
        places: u8,
        doors: [Option<[i64; 2]>; 3],
    ) -> IndustryInputs {
        let factory = IndustryInputs {
            main: ShopInputs::of(box_lo, box_hi, door, places, doors[0]),
            sides: [doors[1], doors[2]],
        };
        assert_eq!(factory.check_doors(), Ok(()));
        factory
    }

    // The same factory with its loading doors' check left to the caller.
    #[cfg(test)]
    pub(super) fn unchecked(
        box_lo: [i64; 2],
        box_hi: [i64; 2],
        door: [i64; 2],
        places: u8,
        doors: [Option<[i64; 2]>; 3],
    ) -> (IndustryInputs, Result<(), IndustryRefusal>) {
        let factory = IndustryInputs {
            main: ShopInputs::of(box_lo, box_hi, door, places, doors[0]),
            sides: [doors[1], doors[2]],
        };
        let checked = factory.check_doors();
        (factory, checked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loading_doors_face_follows_its_outward_direction() {
        let front = [0, 1];
        // +Z frontage: `a = x`, `b = -z`
        assert_eq!(face_of(front, [0.0, 1.0]), Face::Front);
        assert_eq!(face_of(front, [1.0, 0.0]), Face::Side(DoorFace::Right));
        assert_eq!(face_of(front, [-1.0, 0.0]), Face::Side(DoorFace::Left));
        assert_eq!(face_of(front, [0.0, -1.0]), Face::Back);
        // the 45 degree ties go to the front and the back
        assert_eq!(face_of(front, [0.6, 0.6]), Face::Front);
        assert_eq!(face_of(front, [0.6, -0.6]), Face::Back);
        assert_eq!(face_of(front, [0.8, -0.6]), Face::Side(DoorFace::Right));
    }
}

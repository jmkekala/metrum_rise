// SPDX-License-Identifier: GPL-3.0-or-later

//! The row-house recipe's inputs (`docs/parcels.md` section 21.4a, "Inputs"), read once per
//! asset: the building box, the entrances (the main one and one a dwelling where the manifest
//! states them, round P13f), the households and the walk test of every door. The recipe's float
//! reads are here; everything after them is integer.

use super::super::court::{ceil_div, court_extent};
use super::super::inputs::{crosses_open, turn};
use super::super::shops::{LIMIT_MM, building_box, faces_front, mm};
use super::super::{BAND_CLEARANCE_MM, DOOR_RECESS_MM, SIDE_GAP_MM, WALK_WIDTH_MM};
use super::{ROW_PLACES_MAX, ROW_REAR_GAP_MM, RowRefusal};
use super::super::door_paths::DoorPaths;
use crate::assets::{Anchor, AnchorType, AssetEntry};
use crate::simulation::buildings::allocator::main_entrance_anchor;

/// What the row-house recipe reads of an asset, in the need's frame `(along, back)` from the
/// asset's origin, millimetres. Read once per asset ([`RowInputs::read`]); a plot reads it for
/// every parcel it is tried on.
#[derive(Clone, Debug)]
pub struct RowInputs {
    // the asset-local frontage axis (`PlotNeed::front`)
    pub(super) front: [i8; 2],
    // the building box [A0, A1] x [B0, B1]; B0 the front face
    pub(super) box_lo: [i64; 2],
    pub(super) box_hi: [i64; 2],
    // the doors, the main one first, then the dwellings' in the manifest's order
    pub(super) doors: Box<[[i64; 2]]>,
    // the doors' indices by `a`, then by index: the order the places are dealt in
    pub(super) by_a: Box<[u8]>,
    // the households, which are the places `m`
    pub(super) places: u8,
    // the service doors (round P13m) and the walls their paths are tested against
    pub(super) paths: DoorPaths,
    // the entrance anchors as authored, the building's own (21.2), in `doors`' order
    pub(super) entrances: Box<[Anchor]>,
}

impl RowInputs {
    /// The service doors the recipe paves to (round P13m) and the walls their paths are tested
    /// against.
    pub fn paths(&self) -> &DoorPaths {
        &self.paths
    }

    /// The recipe's inputs of a registered asset (21.4a): the frontage axis of its plot need; the
    /// building box as 21.3's input 1; the entrances (`AssetManifest::entrances`), the main one
    /// first and then the others in the manifest's order, each rounded to the millimetre (halves
    /// away from zero); the households `n` (`effective_household_capacity`), `1 ..=`
    /// [`ROW_PLACES_MAX`], as the places (else [`RowRefusal::Households`]).
    ///
    /// Served: a main entrance opening on the front face (`-fb >= |fa|`, else
    /// [`RowRefusal::SideDoor`]); at most `n` entrances, each opening on the front face, standing
    /// no more than [`DOOR_RECESS_MM`] in front of the box's face (`b >= B0 - 600`) and at least
    /// [`WALK_WIDTH_MM`] from every other along `a`, else [`RowRefusal::Entrance`]. One entrance
    /// for several dwellings (every row house not yet drafted from its model's facts) is served:
    /// its one walk, the same court.
    ///
    /// The walk test of 21.3 step 6 is made here for every door, against the porch strip from
    /// the box's face to the door, 1,200 wide, less its first [`DOOR_RECESS_MM`] at the door: no
    /// edge of the yard's walls may have a point strictly inside it, else [`RowRefusal::NoWalk`].
    ///
    /// O(parts + anchors + entrances x wall points + e log e), once per asset; allocates the
    /// doors, their order and the entrances' clones.
    pub fn read(entry: &AssetEntry) -> Result<RowInputs, RowRefusal> {
        let manifest = &entry.manifest;
        let building = manifest.building.as_ref().ok_or(RowRefusal::NotARow)?;
        let front = entry.plot_need().ok_or(RowRefusal::NotARow)?.front;
        let (box_lo, box_hi) = building_box(entry, front).ok_or(RowRefusal::NoBox)?;
        let fi = front.map(i64::from);
        let main = main_entrance_anchor(&manifest.anchors).ok_or(RowRefusal::NoDoor)?;
        if !faces_front(front, [main.forward[0], main.forward[2]]) {
            return Err(RowRefusal::SideDoor);
        }
        // the main entrance first, then the dwellings' in the manifest's order
        let entrances: Box<[Anchor]> = std::iter::once(main)
            .chain(manifest.entrances().filter(|a| !std::ptr::eq(*a, main)))
            .cloned()
            .collect();
        let places = u8::try_from(building.effective_household_capacity())
            .ok()
            .filter(|&n| (1..=ROW_PLACES_MAX).contains(&n))
            .ok_or(RowRefusal::Households)?;
        let doors: Box<[[i64; 2]]> = (entrances.iter())
            .map(|a| turn(fi, [mm(a.position[0]), mm(a.position[2])]))
            .collect();
        if (box_lo.iter())
            .chain(&box_hi)
            .chain(doors.iter().flatten())
            .any(|v| v.abs() > LIMIT_MM)
        {
            return Err(RowRefusal::NoBox);
        }
        let served = entrances.len() <= usize::from(places)
            && (entrances.iter()).all(|a| faces_front(front, [a.forward[0], a.forward[2]]))
            && doors.iter().all(|d| d[1] >= box_lo[1] - DOOR_RECESS_MM);
        if !served {
            return Err(RowRefusal::Entrance);
        }
        // at most 255 doors, one a household
        let mut by_a: Vec<u8> = (0..doors.len() as u8).collect();
        by_a.sort_by_key(|&j| (doors[usize::from(j)][0], j));
        let apart = (by_a.windows(2))
            .all(|p| doors[usize::from(p[1])][0] - doors[usize::from(p[0])][0] >= WALK_WIDTH_MM);
        if !apart {
            return Err(RowRefusal::Entrance);
        }
        let row = RowInputs {
            front,
            box_lo,
            box_hi,
            doors,
            by_a: by_a.into_boxed_slice(),
            places,
            paths: DoorPaths::read(entry, front, |a| a.anchor_type == AnchorType::ServiceDoor),
            entrances,
        };
        let walls = entry.walls.as_ref().ok_or(RowRefusal::NoBox)?;
        for j in 0..row.doors.len() {
            let strip = row.walk_test_strip(j);
            for ring in walls.yard() {
                let n = ring.len();
                for i in 0..n {
                    let [p, q] =
                        [ring[i], ring[(i + 1) % n]].map(|v| turn(fi, [mm(v[0]), mm(v[1])]));
                    if crosses_open(p, q, strip) {
                        return Err(RowRefusal::NoWalk);
                    }
                }
            }
        }
        Ok(row)
    }

    /// The households, which are the parking places `m`.
    pub fn places(&self) -> u8 {
        self.places
    }

    /// The entrances `e`: the main one and the dwellings' the manifest states, `1 ..= m`.
    pub fn entrances(&self) -> usize {
        self.doors.len()
    }

    /// The recipe rectangle `W x D` (21.4a steps 1 to 3): the hull of the box, the court at
    /// either end and the front path over every door, with 2 m at each side; `D = Fs + d +`
    /// [`ROW_REAR_GAP_MM`]. The same for both ends of the court. O(1).
    pub fn recipe_size(&self) -> (i64, i64) {
        let ([lo, hi], fs) = (self.across(), self.front_gap());
        let edge = SIDE_GAP_MM.max(BAND_CLEARANCE_MM);
        let d = self.box_hi[1] - self.box_lo[1];
        (edge + hi - lo + edge, fs + d + ROW_REAR_GAP_MM)
    }

    // The court's columns `c`, rows `r`, width and depth (21.4a step 1): one column for one
    // place, else two beside one aisle, `r = ceil(m / c)` rows of at most five; the shop
    // recipe's court of that size.
    pub(super) fn court(&self) -> (i64, i64, i64, i64) {
        let m = i64::from(self.places);
        let c = m.min(2);
        let r = ceil_div(m, c);
        let (w, d) = court_extent(c, r);
        (c, r, w, d)
    }

    // The front gap `Fs` (step 2): the court's depth.
    pub(super) fn front_gap(&self) -> i64 {
        self.court().3
    }

    // The hull across (step 3) from the box's left end, `x = a - A0`: the least and greatest of
    // the box's ends, the court's ends at either end of the row (`[w - Wc, w]` and `[0, Wc]`) and
    // each door's walk, `a_d - 600` and `a_d + 600`.
    pub(super) fn across(&self) -> [i64; 2] {
        let w = self.box_hi[0] - self.box_lo[0];
        let (.., court_w, _) = self.court();
        let (lo, hi) = self.path_ends();
        [0.min(w - court_w).min(lo), w.max(court_w).max(hi)]
    }

    // The least and greatest `a - A0` of the doors' walks: each door's `a` -+ half a walk.
    pub(super) fn path_ends(&self) -> (i64, i64) {
        let h = WALK_WIDTH_MM / 2;
        let x = |j: u8| self.doors[usize::from(j)][0] - self.box_lo[0];
        let (first, last) = (self.by_a[0], self.by_a[self.by_a.len() - 1]);
        (x(first) - h, x(last) + h)
    }

    // The walk test's strip for door `j` (21.3 step 6 for a front door): from the box's face to
    // the door, less `DOOR_RECESS_MM` at the door's end, `WALK_WIDTH_MM` wide; empty when the
    // door stands on or outside the face.
    fn walk_test_strip(&self, j: usize) -> [i64; 4] {
        let ([a, b], h) = (self.doors[j], WALK_WIDTH_MM / 2);
        let b0 = self.box_lo[1].min(b);
        [a - h, b0, a + h, (b - DOOR_RECESS_MM).max(b0)]
    }
}

#[cfg(any(test, feature = "test-support"))]
impl RowInputs {
    // A row house of the given inputs, for tests by coordinates; front `+Z`; `doors` the main
    // one first.
    #[cfg(test)]
    pub(super) fn of(
        box_lo: [i64; 2],
        box_hi: [i64; 2],
        doors: &[[i64; 2]],
        places: u8,
    ) -> RowInputs {
        let entrances: Box<[Anchor]> = (doors.iter().enumerate())
            .map(|(j, &door)| {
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
                if j > 0 {
                    entrance.name = format!("unit_{j}");
                }
                entrance
            })
            .collect();
        let mut by_a: Vec<u8> = (0..doors.len() as u8).collect();
        by_a.sort_by_key(|&j| (doors[usize::from(j)][0], j));
        RowInputs {
            front: [0, 1],
            box_lo,
            box_hi,
            doors: doors.into(),
            by_a: by_a.into_boxed_slice(),
            places,
            paths: DoorPaths::default(),
            entrances,
        }
    }
}

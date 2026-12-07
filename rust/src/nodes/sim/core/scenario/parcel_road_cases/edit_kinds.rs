// SPDX-License-Identifier: GPL-3.0-or-later

//! Round R1b's road edits over built parcels (`PARCEL-10`, `docs/parcels.md` section 19.25): a
//! batch's undo, and the kinds of road edit round R1 left untested, each over the painted,
//! grown grid town through the game's own entry, with round R1's assertions.

use super::*;
use crate::nodes::sim::core::RoadBatchRequest;

// The street through the house block in two halves, consecutive strokes of one draft.
const SOUTH_HALF: [(f32, f32); 2] = [(-100.0, -150.0), (-100.0, -100.0)];
const NORTH_HALF: [(f32, f32); 2] = [(-100.0, -100.0), (-100.0, -50.0)];
// A side street from the south joining the house block's south street: it takes nothing.
const SIDE: [(f32, f32); 2] = [(-100.0, -200.0), (-100.0, -150.0)];

// Commits `strokes` as one batch through the road tool's batch commit; the refusing stroke's
// reason, empty when committed; the book and lots adopted and the edit published as a frame does.
fn commit_batch(core: &mut SimCore, strokes: &[[(f32, f32); 2]]) -> String {
    core.precompute_road_mesh_data();
    let strokes = (strokes.iter())
        .map(|points| RoadCommitRequest {
            points: stroke(core, points),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: RoadProfile::FollowGround,
            median: None,
            parking: RoadParking::NONE,
            attributes: RoadAttributes::DEFAULT,
            preview: None,
        })
        .collect();
    let batch = core.commit_road_batch(
        RoadBatchRequest {
            strokes,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    core.adopt_pending_cell_lots();
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    batch.outcome.rejection_reason
}

// The newest undo group's records, oldest first: how many buildings on built parcels each took.
fn group_takes(core: &SimCore) -> Vec<usize> {
    let group = core.undo_stack.back().expect("a record").group;
    let mut takes: Vec<usize> = (core.undo_stack.iter().rev())
        .take_while(|record| record.group == group)
        .map(|record| record.taken.journals.len())
        .collect();
    takes.reverse();
    takes
}

// The built ids of `built` no longer standing.
fn gone(core: &SimCore, built: &[u64]) -> BTreeSet<u64> {
    let standing = parcel_buildings(core);
    (built.iter().copied())
        .filter(|id| !standing.contains(id))
        .collect()
}

/// Bar R1b-2: a batch of three strokes (the street through the house block in two halves, then
/// a side street from the south), the first two each taking buildings on built parcels and the
/// third none. Nothing is left under a road, the book's cache equals cuts from nothing, no paint
/// is written, the buildings left are attached by projection. One Ctrl+Z gives back the city of
/// before (round R1's comparison: round G3's, the yards, the book's hash and the raster's): the
/// group's journals are one chain in removal order, the third stroke's record carrying none;
/// the same batch committed again takes the same.
#[test]
fn a_batchs_undo_gives_back_what_its_strokes_took() {
    let (mut core, lot, built) = town(10);
    let before = city(&mut core);
    let paint = raster_hash(&core);
    let strokes = [SOUTH_HALF, NORTH_HALF, SIDE];
    assert_eq!(commit_batch(&mut core, &strokes), "");
    let takes = group_takes(&core);
    assert_eq!(takes.len(), 3, "one record a stroke: {takes:?}");
    assert!(
        takes[0] > 0 && takes[1] > 0 && takes[2] == 0,
        "two strokes take: {takes:?}"
    );
    let taken = gone(&core, &built);
    assert_eq!(taken.len(), takes.iter().sum::<usize>());
    assert!(built_under_roads(&core).is_empty(), "nothing under a road");
    assert!(index_of(&core, lot).is_some(), "the lot's house stands");
    crate::simulation::parcels::book::tests::check(&mut core, "after the batch");
    check_cuts(&core.parcels);
    assert_eq!(raster_hash(&core), paint, "the batch wrote no paint");
    assert_attached(&mut core, "after the batch");
    assert!(undo(&mut core), "one undo takes the batch back");
    assert_same(&city(&mut core), &before, "the batch's undo");
    assert_eq!(parcel_buildings(&core), built.iter().copied().collect());
    assert_eq!(commit_batch(&mut core, &strokes), "");
    assert_eq!(gone(&core, &built), taken, "committed again, the same");
    assert!(undo(&mut core));
    assert_same(&city(&mut core), &before, "the second undo");
    eprintln!(
        "PARCEL_ROAD batch: takes by stroke {takes:?}, {} taken of {}",
        taken.len(),
        built.len()
    );
}

// A short street from the house block's east street west over the cell lot's house.
const LOT_BRANCH: [(f32, f32); 2] = [(-50.0, -120.0), (-75.0, -120.0)];

/// Bar R1b-2, the refusal: a batch whose first stroke takes buildings on built parcels and whose
/// second then takes the cell lot's house. A lot's building never comes back with a road's undo
/// (`ZONE-09`), and its removal renumbered the stores after the first stroke's journals were
/// taken, so they no longer name the stores' indices: the undo is refused whole (logged as
/// `road_take_undo_refused`), as a bulldoze's undo once the city moved on. The refused undo
/// changes nothing (round R1's comparison before and after it), loses nothing an accepted undo
/// would restore, and the batch's record stays.
#[test]
fn a_batch_that_takes_a_lots_house_after_built_parcels_refuses_its_undo_whole() {
    let (mut core, lot, _) = town(10);
    assert_eq!(commit_batch(&mut core, &[SOUTH_HALF, LOT_BRANCH]), "");
    let takes = group_takes(&core);
    assert!(takes[0] > 0, "the first stroke takes on parcels: {takes:?}");
    assert!(
        index_of(&core, lot).is_none(),
        "the second takes the lot's house"
    );
    let committed = city(&mut core);
    let depth = core.undo_stack.len();
    assert!(!undo(&mut core), "the batch's undo is refused");
    assert_same(
        &city(&mut core),
        &committed,
        "a refused undo changes nothing",
    );
    assert_eq!(core.undo_stack.len(), depth, "the record stays");
    eprintln!("PARCEL_ROAD batch refusal: takes by stroke {takes:?}");
}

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
/// would restore, and the batch's record stays. The same strokes in the other order undo whole.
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

    // The same strokes the other way round: the lot's house first, then the houses on parcels,
    // whose journals then chain to the city. One undo gives the houses on parcels back; the lot's
    // house stays gone (`ZONE-09`), its lot's paint back.
    let (mut core, lot, built) = town(10);
    assert_eq!(commit_batch(&mut core, &[LOT_BRANCH, SOUTH_HALF]), "");
    assert!(
        index_of(&core, lot).is_none(),
        "the first takes the lot's house"
    );
    let takes = group_takes(&core);
    assert!(takes[1] > 0, "the second takes on parcels: {takes:?}");
    assert!(undo(&mut core), "this batch's undo");
    assert_eq!(parcel_buildings(&core), built.iter().copied().collect());
    crate::simulation::parcels::book::tests::check(&mut core, "the other order undone");
    check_cuts(&core.parcels);
    core.audit_every_parking_catchment();
}

/// Round X1, bar X1-4 (Rust side): a refused undo says why, in the outcome the simulation
/// thread answers the bridge with, and the player's line for it; an accepted one says nothing.
/// Round R1b's refused batch is `RoadTakeChanged`; the same stroke's undo after midnight is
/// `NextDay` (the bulldoze's rule), both refusing whole with the record kept.
#[test]
fn a_refused_undo_says_why_and_an_accepted_one_nothing() {
    use crate::nodes::sim::undo::{UndoOutcome, UndoRefusal};
    let (mut core, _, _) = town(10);
    assert_eq!(commit_batch(&mut core, &[SOUTH_HALF, LOT_BRANCH]), "");
    let depth = core.undo_stack.len();
    let refused = core.undo_with_outcome();
    assert_eq!(refused, UndoOutcome::Refused(UndoRefusal::RoadTakeChanged));
    assert_eq!(core.undo_stack.len(), depth, "the record stays");
    let line = refused.refusal_text(false).expect("a refusal's line");
    assert!(line.starts_with("Cannot undo: "), "{line}");

    let (mut core, _, _) = town(10);
    assert_eq!(commit_batch(&mut core, &[SOUTH_HALF]), "");
    assert!(group_takes(&core)[0] > 0, "the stroke takes houses on parcels");
    core.time.day_index += 1;
    let depth = core.undo_stack.len();
    let late = core.undo_with_outcome();
    assert_eq!(late, UndoOutcome::Refused(UndoRefusal::NextDay));
    assert_eq!(core.undo_stack.len(), depth, "the record stays");
    assert_ne!(late.refusal_text(false), refused.refusal_text(false));
    core.time.day_index -= 1;
    let done = core.undo_with_outcome();
    assert_eq!(done, UndoOutcome::Done, "the same day, the undo is done");
    assert_eq!(done.refusal_text(false), None);
}

// Publishes an in-place edit as the bridge does: the render products, then the book and lots.
fn publish(core: &mut SimCore) {
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
}

// Round R1's assertions for one kind of road edit over the grid town (bars R1-1, R1-2, R1-4 and
// R1-5), the edit made through the game's entry by `apply` (true when applied): the buildings on
// built parcels it takes are `shown`, its own verdict's or hover's take (`None` for an edit whose
// tool shows none); after it no built parcel lies under a ground piece of road (a scan of every
// built parcel, not the plan's search), the book's cache equals cuts from nothing with both
// kernel checks clean, the paint is unchanged and every building on a built parcel is attached by
// projection; its undo gives back the city of before (round R1's comparison); applied again it
// takes the same. Returns the built ids it took.
fn check_kind(
    name: &str,
    core: &mut SimCore,
    built: &[u64],
    shown: Option<BTreeSet<u64>>,
    mut apply: impl FnMut(&mut SimCore) -> bool,
) -> BTreeSet<u64> {
    let before = city(core);
    let paint = raster_hash(core);
    assert!(
        apply(core),
        "{name}: applied: {:?}",
        core.last_road_rejection
    );
    publish(core);
    let taken = gone(core, built);
    if let Some(shown) = &shown {
        assert_eq!(
            &taken, shown,
            "{name}: the commit takes what its preview showed"
        );
    }
    assert!(
        built_under_roads(core).is_empty(),
        "{name}: no built parcel under a road"
    );
    crate::simulation::parcels::book::tests::check(core, name);
    check_cuts(&core.parcels);
    assert_eq!(raster_hash(core), paint, "{name}: no paint written");
    assert_attached(core, name);
    // every door's parking against a rebuild, once the edit has finished
    core.audit_every_parking_catchment();
    assert!(undo(core), "{name}: its undo");
    assert_eq!(raster_hash(core), paint, "{name}: the undo writes no paint");
    assert_same(&city(core), &before, &format!("{name}'s undo"));
    core.audit_every_parking_catchment();
    assert!(apply(core), "{name}: applied again");
    publish(core);
    assert_eq!(gone(core, built), taken, "{name}: applied again, the same");
    eprintln!("PARCEL_ROAD kind {name}: {} taken {taken:?}", taken.len());
    taken
}

fn south_street(core: &SimCore) -> usize {
    crate::simulation::parcels::book::tests::edge_between(core, (-150.0, -150.0), (-50.0, -150.0))
}

fn node_near(core: &SimCore, (x, z): (f32, f32)) -> u32 {
    let y = core.heightmap.sample_height_world(x, z);
    core.region_graph
        .find_node_within(Vector3::new(x, y, z), 2.0)
        .expect("a junction there")
}

/// Step 3, a turn pocket: a 40 m pocket on the house block's south street at its east junction,
/// on the side that widens over the house block, as the Junction window applies it: its verdict
/// counts the buildings on built parcels its commit takes.
#[test]
fn a_turn_pocket_takes_the_built_parcels_it_covers() {
    use crate::simulation::network::pockets::PocketRequest;
    use crate::simulation::network::roadbed::EdgeEnd;
    let (mut core, _, built) = town(10);
    let request = |core: &SimCore, left: bool| {
        let edge = south_street(core);
        let node = node_near(core, (-50.0, -150.0));
        let end = if core
            .region_graph
            .get_valid_node(core.region_graph.edge(edge).end_node)
            == node
        {
            EdgeEnd::End
        } else {
            EdgeEnd::Start
        };
        PocketRequest {
            edge,
            end,
            left,
            right: !left,
            body_m: 40.0,
        }
    };
    let (left, shown) = [true, false]
        .into_iter()
        .find_map(|left| {
            let verdict = core
                .preview_road_pocket_internal(request(&core, left))
                .ok()?;
            (!verdict.take.built.is_empty()).then(|| {
                (
                    left,
                    verdict
                        .take
                        .built
                        .iter()
                        .copied()
                        .collect::<BTreeSet<u64>>(),
                )
            })
        })
        .expect("a pocket over the house block takes houses on parcels");
    check_kind("pocket", &mut core, &built, Some(shown), |core| {
        let request = request(core, left);
        core.set_road_pocket_internal(request)
    });
}

/// Step 3, a roundabout and its island: a 60 m ring at a junction of the house block that takes
/// houses on parcels and not the lot's house (which no undo gives back), as the roundabout tool
/// places it: its verdict counts the buildings on built parcels its pieces and its island take.
#[test]
fn a_roundabout_and_its_island_take_the_built_parcels_they_cover() {
    use crate::simulation::network::roundabouts::{RoundaboutRequest, RoundaboutSite};
    let (mut core, _, built) = town(10);
    let ring = |core: &SimCore, at: (f32, f32)| RoundaboutRequest {
        site: RoundaboutSite::Junction(node_near(core, at)),
        diameter_m: 60.0,
    };
    let (at, shown) = [
        (-150.0, -150.0),
        (-50.0, -150.0),
        (-150.0, -50.0),
        (-50.0, -50.0),
    ]
    .into_iter()
    .find_map(|at| {
        let verdict = core.preview_roundabout_internal(ring(&core, at)).ok()?;
        // houses on parcels only: a lot's house would not come back with the undo
        (!verdict.take.built.is_empty() && verdict.take.buildings.len() == verdict.take.built.len())
            .then(|| {
                (
                    at,
                    verdict
                        .take
                        .built
                        .iter()
                        .copied()
                        .collect::<BTreeSet<u64>>(),
                )
            })
    })
    .expect("a ring at a corner of the house block takes houses on parcels");
    check_kind("roundabout", &mut core, &built, Some(shown), |core| {
        let request = ring(core, at);
        core.place_roundabout_internal(request)
    });
}

// [`commit`] with the road tool's profile `profile` (a bridge's or a tunnel's intent).
fn commit_with_profile(core: &mut SimCore, points: &[Vector3], profile: RoadProfile) -> String {
    core.precompute_road_mesh_data();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile,
            median: None,
            parking: RoadParking::NONE,
            attributes: RoadAttributes::DEFAULT,
            preview: None,
        },
        std::time::Instant::now(),
        Default::default(),
    );
    core.adopt_pending_cell_lots();
    core.finalize_network_render_products();
    core.adopt_pending_cell_lots();
    outcome.rejection_reason
}

// A stroke through the house block from south of it to north of it whose middle is `rise`
// metres above (a bridge) or below (a tunnel) the ground, its ends on the ground.
fn graded_stroke(core: &SimCore, rise: f32) -> Vec<Vector3> {
    let ground = |x: f32, z: f32| Vector3::new(x, core.heightmap.sample_height_world(x, z), z);
    let mut middle = ground(-100.0, -100.0);
    middle.y += rise;
    vec![ground(-100.0, -230.0), middle, ground(-100.0, 30.0)]
}

/// Step 3, a bridge and a tunnel with their approaches and mouths: the stroke through the house
/// block raised over it, and sunk under it, through the road tool. The hover's take is the
/// commit's; a deck and a bore take nothing, so houses on parcels the same stroke on the ground
/// takes stand under the bridge and over the tunnel; the approaches and mouths take as a stroke.
#[test]
fn a_bridge_and_a_tunnel_take_only_what_their_ground_pieces_cover() {
    use crate::simulation::network::types::EdgeClass;
    for (name, rise, class, profile) in [
        ("bridge", 10.0, EdgeClass::Bridge, RoadProfile::Bridge),
        ("tunnel", -14.0, EdgeClass::Tunnel, RoadProfile::Tunnel),
    ] {
        let (mut core, _, built) = town(10);
        let through = stroke(&core, &THROUGH);
        let ground_take: BTreeSet<u64> = preview_take(&mut core, &through)
            .built
            .into_iter()
            .collect();
        let points = graded_stroke(&core, rise);
        let shown: BTreeSet<u64> = {
            let mut context = tool_context(&mut core);
            let mut request = request(context.view.surface_generation, &points);
            request.profile = profile;
            let preview = context.preview_road(request);
            assert!(
                preview.validation.is_valid,
                "{name}: {}",
                preview.validation.invalid_reason
            );
            preview
                .pieces
                .expect("it compiles")
                .take
                .built
                .into_iter()
                .collect()
        };
        let taken = check_kind(name, &mut core, &built, Some(shown), |core| {
            commit_with_profile(core, &points, profile).is_empty()
        });
        assert!(
            (core.region_graph.edges().iter()).any(|edge| !edge.deleted && edge.class == class),
            "{name}: the stroke is a {class:?}"
        );
        assert!(
            !ground_take.is_subset(&taken),
            "{name}: houses the ground stroke takes stand by its deck or bore: {ground_take:?} {taken:?}"
        );
    }
}

/// Step 3, a crossing: the crosswalk at the house block's south-east junction toggled on its
/// west arm, as the select tool toggles it (its preview shows no count, so the commit's take is
/// checked by geometry alone).
#[test]
fn a_crossing_toggle_takes_only_what_its_moved_mouths_cover() {
    let (mut core, _, built) = town(10);
    let node = node_near(&core, (-50.0, -150.0));
    let edge = south_street(&core) as i32;
    let enabled = [false, true]
        .into_iter()
        .find(|&enabled| {
            core.preview_crosswalk_override_internal(node, edge, enabled)
                .is_none()
        })
        .expect("a toggle the junction takes");
    check_kind("crossing", &mut core, &built, None, |core| {
        let node = node_near(core, (-50.0, -150.0));
        let edge = south_street(core) as i32;
        core.set_crosswalk_override_internal(node, edge, enabled)
    });
}

/// Step 3, a type change that widens the road: the house block's south street given kerbside
/// parking on both kerbs through Road Properties, whose verdict counts the buildings on built
/// parcels its commit takes and calls them undoable.
#[test]
fn a_type_change_that_widens_takes_the_built_parcels_it_covers() {
    let (mut core, _, built) = town(10);
    let parking = RoadParking {
        left: true,
        right: true,
    };
    let south = south_street(&core);
    let attributes = RoadAttributes::of_edge(core.region_graph.edge(south));
    let verdict = core
        .preview_edge_cross_section_internal(south as i32, 1, 1, None, parking, attributes)
        .expect("the parking is allowed");
    assert!(!verdict.demolition_permanent || verdict.take.built.is_empty());
    let shown = verdict.take.built.iter().copied().collect();
    check_kind("parking", &mut core, &built, Some(shown), |core| {
        let south = south_street(core);
        let attributes = RoadAttributes::of_edge(core.region_graph.edge(south));
        core.set_edge_cross_section_internal(south as i32, 1, 1, None, parking, attributes)
    });
}

/// Step 3, a bulldoze whose re-laid ends cover land: the side street from the south bulldozed
/// after it joined the house block's south street, as the bulldoze tool removes it (the tool
/// shows no take, so it is checked by geometry): the junction dissolves and the street is re-laid
/// whole.
#[test]
fn a_bulldoze_takes_only_what_its_re_laid_ends_cover() {
    let (mut core, _, built) = town(10);
    let side = stroke(&core, &SIDE);
    assert_eq!(commit(&mut core, &side), "");
    let before = parcel_buildings(&core);
    let built: Vec<u64> = built.into_iter().filter(|id| before.contains(id)).collect();
    check_kind("bulldoze", &mut core, &built, None, |core| {
        let side = crate::simulation::parcels::book::tests::edge_between(
            core,
            (-100.0, -200.0),
            (-100.0, -150.0),
        );
        core.bulldoze_road_edge_for_test(side)
    });
}

// A parking lot (`parking:building.parking.small_lot`, of the town's stock) placed at `(x, z)`.
fn place_lot(core: &mut SimCore, (x, z): (f32, f32)) -> Result<usize, String> {
    (core.place_service_building_internal("parking:building.parking.small_lot", x, z))
        .map_err(|rejection| format!("{rejection:?}"))
}

/// Step 3's refusals on painted land: an explicit site (a parking lot), a field and an
/// extraction area on the painted large land west of the grid, in the way of a stroke from the
/// grid into it: the hover refuses with today's reason, the commit with the same, and nothing
/// changes.
#[test]
fn plotted_land_on_painted_land_refuses_a_stroke_preview_and_commit_alike() {
    let points = |core: &SimCore| stroke(core, &[(-150.0, -100.0), (-260.0, -100.0)]);
    for (kind, reason) in [
        ("site", "plotted_building_overlap"),
        ("field", "field_overlap"),
        ("extraction", "extraction_area_overlap"),
    ] {
        let mut core = painted_town();
        let owner = core.allocator.buildings.len();
        let square = [
            Vector2::new(-205.0, -105.0),
            Vector2::new(-195.0, -105.0),
            Vector2::new(-195.0, -95.0),
            Vector2::new(-205.0, -95.0),
        ];
        match kind {
            "site" => {
                place_lot(&mut core, (-175.0, -100.0)).expect("the lot beside the west street");
            }
            "field" => core.allocator.field_clearance_mut().set(owner, &square),
            _ => core
                .allocator
                .extraction_clearance_mut()
                .set(owner, &square),
        }
        core.adopt_pending_cell_lots();
        let before = city(&mut core);
        let paint = raster_hash(&core);
        let points = points(&core);
        let mut context = tool_context(&mut core);
        let preview = context.preview_road(request(context.view.surface_generation, &points));
        assert!(!preview.validation.is_valid, "{kind}: the hover refuses");
        assert_eq!(
            preview.validation.invalid_reason, reason,
            "{kind}: the hover's reason"
        );
        assert_eq!(
            commit(&mut core, &points),
            reason,
            "{kind}: the commit's reason"
        );
        assert_same(
            &city(&mut core),
            &before,
            &format!("{kind}: nothing changed"),
        );
        assert_eq!(raster_hash(&core), paint);
    }
}

/// The placement's take (round R1b's fix): a parking lot placed over houses on built parcels
/// takes them with its batch, their parcels released before the lot is placed (a debug check
/// asserts the land under the lot is free), and the book's cache equals cuts from nothing.
#[test]
fn a_placement_over_houses_on_parcels_takes_them_and_releases_their_parcels() {
    let (mut core, _, built) = town(10);
    let at = (-100.0, -130.0);
    let hover = core
        .get_service_building_placement_preview_internal(
            "parking:building.parking.small_lot",
            at.0,
            at.1,
        )
        .expect("a hover");
    assert!(
        hover.preview.valid && !hover.take.built.is_empty(),
        "the lot covers houses on parcels"
    );
    let shown: BTreeSet<u64> = hover.take.built.iter().copied().collect();
    place_lot(&mut core, at).expect("the lot is placed");
    core.adopt_pending_cell_lots();
    assert_eq!(
        gone(&core, &built),
        shown,
        "the placement takes what its hover showed"
    );
    for id in &shown {
        assert!(core.parcels.built().get(*id).is_none(), "{id} released");
    }
    crate::simulation::parcels::book::tests::check(&mut core, "the placement");
    check_cuts(&core.parcels);
}

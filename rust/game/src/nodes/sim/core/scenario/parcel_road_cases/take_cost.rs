// SPDX-License-Identifier: GPL-3.0-or-later

//! The cost of a road edit's take of buildings on built parcels (`PARCEL-10` round R1b,
//! `docs/parcels.md` section 19.25): the work the take does by the allocator's test counters,
//! against the stroke's neighbourhood; the city it leaves, bit for bit, against what round R1's
//! code left; and the release record of the plan's and the commit's added time on the
//! benchmark city.

use super::*;
use crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::{
    BARBER, GROCERY, KIOSK, PHARMACY,
};
use std::time::Instant;

// The allocator's test counters: whole entrance rebuilds, entrances derived by a list, zone
// index rebuilds.
fn work(core: &SimCore) -> [u64; 3] {
    let [whole, listed, index, _] = core.allocator.work_for_test;
    [whole, listed, index]
}

fn since(after: [u64; 3], before: [u64; 3]) -> [u64; 3] {
    [0, 1, 2].map(|i| after[i] - before[i])
}

// The products bar R1b-1 holds against round R1's code: the city as bar R1-2 compares it, and
// the treasury's bits.
fn products(core: &mut SimCore) -> u64 {
    let mut h = DefaultHasher::new();
    city(core).hash(&mut h);
    core.treasury.balance.to_bits().hash(&mut h);
    h.finish()
}

// Buildings on parcels in blocks away from the house block's streets: the town's background,
// which the stroke's neighbourhood does not reach. The block at (100, 100), the grid's far
// corner, zoned for shops and its two tries are round B2's (`PARCEL-23`): with the grid's outer
// bends street corners the house block holds seven parcel houses (six before), the town eight
// buildings, and the two shop blocks beside it take seven, so the grown town keeps its premise
// (twice the buildings) with them. (A factory on the industry block at (0, 0) would not do: its
// entrance is within the reach of the stroke's split edges, so the commit derives it again.)
fn background(core: &mut SimCore) -> usize {
    use crate::nodes::sim::city_tests::parcel_book::fixtures::fill;
    use crate::simulation::parcels::frontage::LineValue;
    use crate::simulation::parcels::land_use::LandUse;
    fill(core, LineValue::Land(LandUse::CommercialLow), 100.0, 100.0);
    core.adopt_book_and_seal_take();
    let mut placed = 0;
    for (key, (asset, at)) in [
        (KIOSK, (100.0, -100.0)),
        (BARBER, (100.0, -100.0)),
        (PHARMACY, (100.0, -100.0)),
        (GROCERY, (100.0, 0.0)),
        (KIOSK, (100.0, 0.0)),
        (BARBER, (100.0, 0.0)),
        (KIOSK, (100.0, -100.0)),
        (PHARMACY, (100.0, 0.0)),
        (KIOSK, (100.0, 0.0)),
        (KIOSK, (100.0, 100.0)),
        (BARBER, (100.0, 100.0)),
    ]
    .into_iter()
    .enumerate()
    {
        if place_at(core, asset, at, 200 + key as u64).is_ok() {
            placed += 1;
        }
    }
    core.adopt_book_and_seal_take();
    placed
}

// A side street from the south joining the house block's south street: it takes nothing.
const SIDE: [(f32, f32); 2] = [(-100.0, -200.0), (-100.0, -150.0)];

/// Bar R1b-1 by counters: the stroke through the house block, which takes several buildings on
/// built parcels, rebuilds the entrance cache whole no more often than a stroke that takes
/// nothing (the side street from the south): the commit derives again only the entrances its
/// own repair names, as the lot batch's commit does, and the counts are the same with the
/// town's other blocks built up (its buildings twice as many or more).
#[test]
fn a_takes_entrance_work_follows_its_neighbourhood() {
    let mut rows = Vec::new();
    for (grown, path) in [
        (false, SIDE),
        (false, THROUGH),
        (true, SIDE),
        (true, THROUGH),
    ] {
        let (mut core, built) = parcel_town(10);
        let added = if grown { background(&mut core) } else { 0 };
        let points = stroke(&core, &path);
        let buildings = core.allocator.buildings.len();
        let before = work(&core);
        assert_eq!(commit(&mut core, &points), "");
        let spent = since(work(&core), before);
        let taken = built.len()
            - (built.iter())
                .filter(|id| core.allocator.parcel_buildings.contains_key(id))
                .count();
        rows.push((grown, added, buildings, taken, spent));
    }
    eprintln!(
        "PARCEL_ROAD take work (grown, added, buildings, taken, [whole entrance rebuilds, entrances derived by a list, zone index rebuilds]): {rows:?}"
    );
    let [side, through, grown_side, grown_through] = &rows[..] else {
        unreachable!()
    };
    assert!(
        grown_through.2 >= 2 * through.2,
        "the town twice as large: {} and {} buildings",
        through.2,
        grown_through.2
    );
    assert_eq!(
        (side.3, grown_side.3),
        (0, 0),
        "the side street takes nothing"
    );
    assert_eq!(through.3, grown_through.3, "the same take");
    assert!(through.3 >= 2, "the stroke takes several");
    assert_eq!(
        (through.4[0], grown_through.4[0]),
        (side.4[0], grown_side.4[0]),
        "no whole entrance rebuild beyond a stroke's that takes nothing"
    );
    assert_eq!(
        through.4[1], grown_through.4[1],
        "the entrances the take adds follow the stroke, not the town"
    );
    // `PARCEL-67`: the take's removals repair the kept index inside their removal span.
    assert_eq!(
        (through.4[2], grown_through.4[2]),
        (side.4[2], grown_side.4[2]),
        "no zone index rebuild beyond a stroke's that takes nothing"
    );
}

// The products of the stroke and the widening after the edit and after its undo. Round R1's
// code (`ecb7f1430`) left the same but for the stroke's edit (its product `01ecf13db864bc38`),
// in the evicted family of one house alone: that code rebuilt every entrance after each taken
// building, so the door of the next one, a house on the south street the stroke had just split,
// was derived again mid-edit on the edited graph and the old lanes, and its two residents were
// set on the road there; now they are set at its door as it stood before the edit, as the lot
// batch sets every occupant it evicts (two agents' place along the lane; the buildings, the
// households, the book and every other part are the same bytes).
// Round F2 recorded them again: the town zoned by the block gesture's lines (`fill`), its zoned
// land a raster derived from the parcels, the lines in place of the paint.
// Round F3 recorded the widening's edit again (round F1b's rule, `docs/parcels.md` 20.3 step 1
// and 20.16): after the widening the house block's west curb runs from (-145.000, -57.000) to
// (-144.980, -139.785), and the built house parcel west of the block's middle keeps its curb
// vertex (-144.988, -106.908) 0.06 mm outside it. Before F1b that block's houses' cut gave no
// free parcel at all; F1b puts the vertex on the curb, and the cut gives four free house
// parcels along the new south curb on the land of the taken houses (x -145 to -55, z -141.5
// to -106.9). The stroke's products and both undos are the same bytes.
// Round P7b recorded all three again: the houses' building rectangle in force grew from 14 x 18 m
// to 18 x 22 m, so the town's house land is cut into other parcels and grows other houses
// before, after and without the edits (F3's products were `1c2d3370a47caa56`,
// `3f247c8fe72baea6` and `48a19360164eb621`); the two undos still give the same bytes. Round
// P13c recorded them again on that cut: the block's houses stand on generated plots (five,
// centred in their parcels' rooms, each with one place; P7b's were `f981aa6f5218d0a4`,
// `f9cf5d7835417538` and `3c8b49d1e825f982`), so the city's products changed; the same
// comparisons hold. Round P13d recorded them again: the houses on generated plots lay their
// border hedges, which the products' vegetation edits hold (P13c's were `122e56fccdf9a2e6`,
// `3763844a4dc721d7` and `d895c63c46a97a4e`); the two undos still give the same bytes. Round
// P13s recorded them again: the houses stand at their street sides' lines with a court each
// (P13d's were `cc78992eef3b7211`, `746a87835c91f3f2` and `d0adebb690ec281e`); the two undos
// still give the same bytes. Round P13u recorded them again: the house block's corner parcels
// at the grid's outer bends (built parcels 3 and 5: a frontage run round the bend, which turns)
// stand along one street, on its edge of 24.8 m and 25.5 m, where the run's chord stood them
// tilted (P13s's were `2820c67e528daf57`, `a47708abdc1fcfe7` and `d784c7431018b7f6`).
// Round P13y recorded them again: the houses' gardens are the yards' planting records, which the
// city's yards list (P13u's were `d9784dd136d20711` after either undo and `0e4029f7c8d6b7b5`
// after the widening, whose border events plant the gardens again by the widened street); the
// stroke's city and the two undos' bytes still equal. Round B2 (`PARCEL-23`, a tight turn parts
// the street side) recorded them again: the grid's outer bends are street corners, so the house
// block is cut otherwise and holds seven parcel houses (six before; before P13y's gardens they
// were `bbcceefb561c6f85`, `3ad6fd8d0b81f260` and `5c7e8b7a7aa0ed5c`). Round B4 recorded them on
// both: the seven houses plant their gardens, which the stroke's city and the undos' list
// (P13y's were `0148ff2ad8b685b1`, `be81cde4dd94163d` and `5e9d3a32270cce69`); the widening's
// city is B2's; the two undos still give the same bytes. Round V41c (`VEG-41`) recorded them
// again: the gardens' currant rows and apple trees are now planted as the imported members (B4's
// were `e4f26c8cff3d5cd9` and `3ad6fd8d0b81f260` after the edits, `e62fc722e8e1cf12` after either
// undo); the two undos still give the same bytes. Round U2b (`PARCEL-39`, 20.32) recorded them
// again: the town's zoned land is the book's blocks of open land, so its houses stand on parcels
// cut otherwise (V41c's were `1fc1ff9a3ee9e685` and `9d42385c54908463` after the edits,
// `7baf0253fa090537` after either undo); the two undos still give the same bytes. Round U3
// (`PARCEL-39`, 20.32) recorded them again: the painted town's Block click on the large land
// west of the grid zones the street side under the point from node to node, where it zoned the
// cell's whole block of large land (U2b's were `4ee70169e79e8eee` and `5ea78fcca9fc2857` after
// the edits, `4281fbd48cd11e70` after either undo); the two undos still give the same bytes.
// Round U5 (`PARCEL-39`, 20.32) recorded the stroke's again: its new street meets the house
// block's zoned curb at corners its curb does not zone, where the corner parcels now take the
// strip beside that curb and follow the curb return (U3's was `9f94bd6344b5ba4a`); the widening
// and the two undos are unchanged. Round BG2 (`PARCEL-39`, 20.32) recorded all four again: a
// corner parcel zoned on both streets faces its longer frontage, so the town's corner buildings
// stand otherwise before the edits (U5's were `cd132b1abb84720a` and `602ce9fcaeed6e40` after
// the edits, `1d2e3c32c64f53c2` after either undo); the two undos still give the same bytes.
// Round UN2 (`PARCEL-42`) recorded all four again: the industry grain is sized for the largest
// factory, so the town's factories stand on lots of larger parcels (BG2's were
// `ae1863dd75068d69` and `2abc51f3ec603a6a` after the edits, `1ac224361cda43c4` after either
// undo); the two undos still give the same bytes.
// Round TH (`PARCEL-12`) recorded all four again: the town no longer holds the zoning lot's
// house (the earlier pair: `be2978a2113b83aa` and `4778478529e075a9` after the edits,
// `afee019c4d6ce483` after either undo); the two undos still give the same bytes.
// Round P80-L4 (`PARCEL-80`) recorded all four again: the town's house strips are parted at its
// live outer street corners (the corner's two pieces share the fan), so the town grows one
// building fewer (the earlier pair: `d91fb4974d92aada` and `12ee96aa6a1e05a8` after the edits,
// `60598d7248801fdd` after either undo); the two undos still give the same bytes.
// Recorded again at the landing of round L2 (`ECON-35`): the catalog's new resource
// `iron_ore` gives every building's resource inventory a tenth slot (zero here), which the
// semantic fingerprint's buildings part hashes; with that slot left out the products equal the
// record before (were `0x425d23ab895cafbb`, `0xae214cf5ef448be3` and `0x61739e65c88694df`).
// Recorded again in round L3 (`ECON-35`, chain 2: `components` and `electronics` add two more slots,
// twelve in all; with the slots after the ninth left out of the hash the products equal the
// record before round L2; were `0x4ed189372f13c209`, `0xc279f7faecfe488b`, `0x301293fab29c5f04`).
// Recorded again in round W1 (`ECON-47`: `logs`, `sawn_timber`, `pulp`, `paper` and `furniture`
// add five more slots, seventeen in all; with the slots after the twelfth left out of the hash
// the products equal the record before; were `0xe911687d9453f22d`, `0x827f80d1028332e1`,
// `0xbe951aa9b539bb08`).
// Recorded again in round L6 (`ECON-35`: `business_services` adds one more slot, eighteen in all;
// with the slots after the seventeenth left out of the hash the products equal the record before;
// were `0x5760e6373abde5a3`, `0xc9e09cb64d0d3a16` and `0xaf15c184c4f3cdd4`).
// Recorded again in round PT-2 (`ECON-51`: `peat` adds one more slot, nineteen in all; with the
// slot after the eighteenth left out of the hash the products equal the record before; were
// `0xe12ead10f59c28c5`, `0x59688a7c4a188243` and `0xc76294bdd6b2713c`).
// Recorded again in round L8 (`ECON-67`: `dining` and `health_care` add two more slots, twenty-one
// in all; with the two slots after the nineteenth left out of the hash the products equal the
// record before; were `0x6a7706b7bdb19e21`, `0x1130b57947fc3e45` and `0xf241ae13585ef319`).
// Recorded again in round G2H1 (`ECON-67`: `car_services` and `home_goods` add two more slots,
// twenty-three in all; with the two slots after the twenty-first left out of the hash the products
// equal the record before; were `0x9573214d4193d662`, `0x0dd77db161dad201` and
// `0x86678260b6a96e85`).
// Recorded again in round NI1 (`ECON-84`: `printed_goods` and `wall_elements` add two more slots,
// twenty-five in all; with the two slots after the twenty-third left out of the hash the products
// equal the record before; were `0x03e0c4cf4d29227f`, `0xc4066a43f901af5b` and
// `0xbae1f3dbe3e2a45c`).
// Recorded again in round POL-0 (`CIV-02`: the semantic fingerprint's agents part no longer hashes
// their happiness, which nothing read; that one term is the round's only change to the record;
// were `0x714d4bc15702d146`, `0xc1f983f86ace2d79` and `0xb0ab558d48911647`).
const PRODUCTS: [(&str, u64, u64); 2] = [
    ("stroke", 0xe8c340fb785c58dd, 0xcbbcad9a4ab66bda),
    ("widening", 0x0a3d78418f452506, 0xcbbcad9a4ab66bda),
];

/// Bar R1b-1, the city left: the stroke through the house block and the south street widened,
/// each with its undo, leave the city and the treasury as recorded (`PRODUCTS`; round R1's code
/// left the same but for one evicted family's place on the road after the stroke).
#[test]
fn the_take_leaves_the_city_as_recorded() {
    let mut rows = Vec::new();
    {
        let (mut core, _) = parcel_town(10);
        let points = stroke(&core, &THROUGH);
        assert_eq!(commit(&mut core, &points), "");
        let edit = products(&mut core);
        assert!(undo(&mut core));
        rows.push(("stroke", edit, products(&mut core)));
    }
    {
        let (mut core, _) = parcel_town(10);
        let south = crate::nodes::sim::city_tests::parcel_book::fixtures::edge_between(
            &core,
            (-150.0, -150.0),
            (-50.0, -150.0),
        );
        assert!(widen(&mut core, south, 2));
        let edit = products(&mut core);
        assert!(undo(&mut core));
        rows.push(("widening", edit, products(&mut core)));
    }
    eprintln!("PARCEL_ROAD products: {rows:x?}");
    assert_eq!(rows, PRODUCTS, "the city as recorded");
}

// The street side on the large land west of the grid, zoned for houses (`painted_town`).
const WEST: (f32, f32) = (-180.0, -100.0);

// The house block's town with empty homes the take's families can move to (`PARCEL-67`):
// houses on the large land's street side placed before the house block's and after it, so the
// residential vacancy list holds homes with indices below and above the taken ones, settled two
// days; a family of two in every house of the house block. The town and the handle bits of the
// empty homes.
fn rehousing_town() -> (SimCore, Vec<u64>) {
    let mut core = painted_town();
    let mut empty = Vec::new();
    for key in 0..2 {
        if let Ok(index) = place_at(&mut core, HOUSE, WEST, 300 + key) {
            empty.push(handle_bits(&core, index));
        }
    }
    let mut lived = Vec::new();
    for key in 0..10 {
        let Ok(index) = place_at(&mut core, HOUSE, (-100.0, -100.0), key) else {
            break;
        };
        lived.push(handle_bits(&core, index));
    }
    for key in 2..10 {
        if let Ok(index) = place_at(&mut core, HOUSE, WEST, 300 + key) {
            empty.push(handle_bits(&core, index));
        }
    }
    core.adopt_book_and_seal_take();
    run_days(&mut core, 2);
    for bits in lived {
        let home = index_of(&core, bits).expect("standing");
        move_in(&mut core, home);
    }
    (core, empty)
}

// Each household's home by index.
fn home_indices(core: &SimCore) -> Vec<usize> {
    (core.households.households.iter())
        .map(|household| household.home_building_id)
        .collect()
}

// Each household's home by handle bits, `u64::MAX` without a standing one (an undo gives the
// buildings it puts back new handles).
fn homes(core: &SimCore) -> Vec<u64> {
    (core.households.households.iter())
        .map(|household| {
            let home = household.home_building_id;
            if home < core.allocator.buildings.len() {
                handle_bits(core, home)
            } else {
                u64::MAX
            }
        })
        .collect()
}

/// `PARCEL-67`'s record of the rehousing: the stroke through the house block takes houses
/// whose families move to the town's empty homes (the evacuation claims the residential
/// vacancy list's first home in building order). Each household's home after the edit and
/// after its undo, each journal's buildings and expected revision, and the products after the
/// edit and the undo, as recorded on the code before the removal span.
#[test]
fn a_take_rehouses_its_families_as_recorded() {
    let (mut core, empty) = rehousing_town();
    let before = homes(&core);
    let before_indices = home_indices(&core);
    let vacant: Vec<usize> = (empty.iter())
        .filter_map(|&bits| index_of(&core, bits))
        .filter(|&index| !before.contains(&handle_bits(&core, index)))
        .collect();
    let points = stroke(&core, &THROUGH);
    assert_eq!(commit(&mut core, &points), "");
    let after = homes(&core);
    let journals: Vec<(Vec<usize>, u64)> = (core.undo_stack.back().expect("the edit's record"))
        .taken
        .journals
        .iter()
        .map(|journal| {
            let keys = journal.buildings.iter().map(|(index, _)| *index).collect();
            (keys, journal.expected_post_building_ref_revision)
        })
        .collect();
    let edit = products(&mut core);
    assert!(undo(&mut core));
    let undone = home_indices(&core);
    let undo_products = products(&mut core);
    let rehoused = (before.iter().zip(&after))
        .filter(|(from, to)| from != to && **to != u64::MAX && empty.contains(to))
        .count();
    let filled = (empty.iter())
        .filter(|bits| !before.contains(bits) && after.contains(bits))
        .count();
    eprintln!(
        "PARCEL_ROAD rehousing: vacant {} {vacant:?}, rehoused {rehoused}, filled {filled}\n before {before:x?}\n after {after:x?}\n undone {undone:?}\n journals {journals:?}\n products {edit:x} {undo_products:x}",
        vacant.len()
    );
    assert!(vacant.len() >= 4, "at least four empty homes");
    assert!(rehoused >= 2, "at least two families rehoused");
    assert!(filled >= 1, "at least one empty home filled");
    assert_eq!(after, REHOUSED_HOMES, "the homes after the edit as recorded");
    assert_eq!(
        undone, before_indices,
        "the undo gives every family its home back"
    );
    assert_eq!(
        journals,
        REHOUSING_JOURNALS.map(|(keys, revision)| (keys.to_vec(), revision)),
        "the journals as recorded"
    );
    assert_eq!(
        (edit, undo_products),
        REHOUSING_PRODUCTS,
        "the products as recorded"
    );
}

// Recorded on `7a36ac2ef`, before the removal span: the six families of the taken houses
// moved to the empty homes of handle slots 13 to 16, 1 and 0, and each journal names the
// taken building, the last building and the home its preview claims.
// Recorded again in round P80-L4 (`PARCEL-80`): the town's house strips are parted at its live
// outer street corners and the town grows one building fewer, so the empty homes are those of
// handle slots 12 to 15, 1 and 0, each journal's last building and home one lower and its
// revision one earlier (were: slots 13 to 16; journals `[0, 9, 17]` at 21 to `[3, 5, 12]` at 26).
const REHOUSED_HOMES: [u64; 8] = [
    0x200000000,
    0xc00000000,
    0x400000000,
    0xd00000000,
    0xe00000000,
    0xf00000000,
    0x100000000,
    0x0,
];
const REHOUSING_JOURNALS: [(&[usize], u64); 6] = [
    (&[0, 9, 16], 20),
    (&[1, 8, 15], 21),
    (&[7, 8, 14], 22),
    (&[6, 7, 13], 23),
    (&[5, 6, 12], 24),
    (&[3, 5, 11], 25),
];
// Recorded again in round P47-B1 (`PARCEL-47`): the town's building 15, a house on the west
// strip at (-168, 57), had its hash's drive in a junction mouth (one place refused); it stands on
// the other drive side now (byte 4 to 5, its centre 3 m along), every place proven. The homes and
// the journals did not move. Recorded again in round P80-L4 (`PARCEL-80`, the town's strips
// parted at its outer street corners; were `1b2a55db93314b95` and `e02895289d791459`).
// Recorded again at the landing of round L2 (`ECON-35`, the resource inventory's tenth slot as
// for `PRODUCTS`; were `b19d7cf71c287ea4` and `82ec9be4896b75de`).
// Recorded again in round L3 (`ECON-35`, twelve inventory slots as for `PRODUCTS`; were
// `1a3facbf3fb432fd` and `d9494b43b4ecdadc`).
// Recorded again in round W1 (`ECON-47`, seventeen inventory slots as for `PRODUCTS`; were
// `38d2b8c6e18fa9be` and `d784e65827d48ff2`).
// Recorded again in round L6 (`ECON-35`: one more resource slot, eighteen in all; with the slots
// after the seventeenth left out of the hash the products equal the record before; were
// `0x7ac44adca76aa76f` and `0x015bd641052c9208`).
// Recorded again in round PT-2 (`ECON-51`, nineteen inventory slots as for `PRODUCTS`; were
// `0xb6a43bede0298682` and `0x58b13cfce6e71be4`).
// Recorded again in round L8 (`ECON-67`, twenty-one inventory slots as for `PRODUCTS`, proven the
// same way; were `0x07aacf4dae91b911` and `0xde2ec84cd8db942d`).
// Recorded again in round G2H1 (`ECON-67`, twenty-three inventory slots as for `PRODUCTS`, proven
// the same way; were `0xd87f37b1d6e1a5b8` and `0xcab9c55c62353c72`).
// Recorded again in round NI1 (`ECON-84`, twenty-five inventory slots as for `PRODUCTS`, proven
// the same way; were `0x829e0959a07d1c30` and `0x3247915089f0324d`).
// Recorded again in round POL-0 (`CIV-02`, the record without the agents' happiness as for
// `PRODUCTS`; were `0x84fb176b38804a2a` and `0x335a7760984caba8`).
const REHOUSING_PRODUCTS: (u64, u64) = (0x0268adffad6cc5dc, 0x7119af361dabf27d);

// The trunk west of the benchmark city's grid: its z and the x of the grid's westmost node
// (as `routing_benchmark::trunk_branch_starts_at` finds them).
fn west_trunk(core: &SimCore) -> (f32, f32) {
    let graph = &core.region_graph;
    let (half_world, _) = core.heightmap.half_world_extents();
    let nodes: Vec<Vector3> = (0..graph.node_count() as u32)
        .filter(|&node| {
            (node as usize) < graph.node_adjacency_count()
                && graph
                    .node_adjacency(node)
                    .iter()
                    .any(|&edge| !graph.edge(edge).deleted)
        })
        .map(|node| graph.node(node).pos)
        .collect();
    let west_x = (nodes.iter())
        .filter(|pos| pos.x > 50.0 - half_world)
        .map(|pos| pos.x)
        .fold(f32::MAX, f32::min);
    let mut trunk_z: Vec<f32> = (nodes.iter())
        .filter(|pos| pos.x <= 50.0 - half_world)
        .map(|pos| pos.z)
        .collect();
    trunk_z.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
    (west_x, trunk_z[0])
}

// A built parcel's centre and its z extent, world metres.
fn parcel_place(core: &SimCore, id: u64) -> (f32, f32, f32, f32) {
    let polygon = &core.parcels.built().get(id).expect("built").polygon;
    let n = polygon.len() as f64;
    let (sx, sz) =
        (polygon.iter()).fold((0.0, 0.0), |(x, z), p| (x + p[0] as f64, z + p[1] as f64));
    let z0 = polygon.iter().map(|p| p[1]).min().unwrap() as f32 / 1000.0;
    let z1 = polygon.iter().map(|p| p[1]).max().unwrap() as f32 / 1000.0;
    ((sx / n / 1000.0) as f32, (sz / n / 1000.0) as f32, z0, z1)
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

// Round PF1: the book's window counters summed so far and its built parcels released and
// restored, for the phases of a sample (`docs/parcels.md` 20.32, "Analysis: round PF1").
fn pf1_counts(core: &SimCore) -> [u64; 11] {
    assert!(!core.parcels.in_job(), "the counters are read on an adopted book");
    let z = core.parcels.zoned_counters();
    let l = core.parcels.land_counters();
    [
        z.window_cells,
        z.cells_read,
        z.shapes,
        z.overlays,
        z.overlay_vertices,
        z.in_scope,
        z.made,
        z.kept,
        l.built_released,
        l.built_restored,
        l.taken_changed,
    ]
}

// Round PF1: the window rule's call as `restore_built` makes it for each of the first `n`
// houses of the row (its box as the edit, on the standing book), timed alone and summed; the
// same calls with the house as the only built land read; and the window of the whole world.
fn pf1_windows(core: &SimCore, ids: &[u64], n: usize) {
    use crate::simulation::parcels::blocks::ZonedEdit;
    let book = &core.parcels;
    let world = *book.world();
    let (store, lines, open) = (book.store(), book.lines(), book.open_blocks());
    let land = |b: [i64; 4]| book.built().land_meeting(&world, b);
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let (mut sum, mut alone_sum, mut shapes, mut alone_shapes, mut cells) = (0.0, 0.0, 0, 0, 0);
    for &id in ids.iter().take(n) {
        let Some(record) = book.built().get(id) else {
            continue;
        };
        let polygon = &record.polygon;
        let pb = (polygon.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
            [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
        });
        let edit = ZonedEdit {
            built: vec![pb],
            ..ZonedEdit::default()
        };
        let meets = |b: [i64; 4]| pb[0] <= b[2] && b[0] <= pb[2] && pb[1] <= b[3] && b[1] <= pb[3];
        let alone = |b: [i64; 4]| if meets(b) { vec![polygon.clone()] } else { Vec::new() };
        let (mut least, mut least_alone) = (f64::MAX, f64::MAX);
        for _ in 0..3 {
            let t = Instant::now();
            let done = store.zoned_window(lines, &land, open, &edit);
            least = least.min(ms(t));
            let t = Instant::now();
            let bare = store.zoned_window(lines, &alone, open, &edit);
            least_alone = least_alone.min(ms(t));
            (shapes, alone_shapes, cells) =
                (done.counters.shapes, bare.counters.shapes, done.counters.window_cells);
        }
        sum += least;
        alone_sum += least_alone;
    }
    let t = Instant::now();
    let all = store.zoned_window(lines, &land, open, &ZonedEdit::world());
    let world_ms = ms(t);
    eprintln!(
        "PF1_TAKE_WINDOWS {}",
        serde_json::json!({"houses": n, "windows_ms": sum, "windows_alone_ms": alone_sum,
            "last_shapes": shapes, "last_alone_shapes": alone_shapes, "last_window_cells": cells,
            "world_window_ms": world_ms, "world_shapes": all.counters.shapes,
            "world_cells": all.counters.window_cells, "open_entries": open.len(),
            "world_closed": all.counters.closed, "world_closed_overlays": all.counters.closed_overlays})
    );
}

// One timed sample of `points`: the hover's plan off the core (the context's capture is
// setup, not timed), then the commit as the player's click makes it, the first adoption, and
// the undo. Returns the milliseconds of each and the take's building count.
fn timed_sample(core: &mut SimCore, points: &[Vector3]) -> ([f64; 4], usize, [u64; 3]) {
    let mut context = tool_context(core);
    let request = request(context.view.surface_generation, points);
    let planned = Instant::now();
    let preview = context.preview_road(request);
    let plan_ms = planned.elapsed().as_secs_f64() * 1000.0;
    let take = preview
        .pieces
        .as_ref()
        .map_or(0, |pieces| pieces.take.buildings.len());
    let before = work(core);
    let zoned_before = pf1_counts(core);
    let clicked = Instant::now();
    let outcome = core.commit_road(
        RoadCommitRequest {
            points: points.to_vec(),
            fwd_lanes: 1,
            bkw_lanes: 1,
            snap_to_existing_roads: true,
            profile: RoadProfile::FollowGround,
            median: None,
            parking: RoadParking::NONE,
            attributes: RoadAttributes::DEFAULT,
            preview: None,
        },
        clicked,
        Default::default(),
    );
    let commit_ms = clicked.elapsed().as_secs_f64() * 1000.0;
    assert!(outcome.committed, "{}", outcome.rejection);
    let adopted = Instant::now();
    core.adopt_book_and_seal_take();
    let adopt_ms = adopted.elapsed().as_secs_f64() * 1000.0;
    let zoned_adopt = pf1_counts(core);
    let spent = since(work(core), before);
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    let zoned_final = pf1_counts(core);
    let undone = Instant::now();
    assert!(core.undo_action_internal(), "the stroke's undo");
    let undo_ms = undone.elapsed().as_secs_f64() * 1000.0;
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    // round PF1: what the window rule and the book's built land did in each phase, read where
    // the book is adopted (the commit with its adoption, the undo with the adoption after it)
    let zoned_undo = pf1_counts(core);
    let delta = |a: [u64; 11], b: [u64; 11]| -> [u64; 11] { std::array::from_fn(|i| b[i] - a[i]) };
    eprintln!(
        "PF1_TAKE {}",
        serde_json::json!({"taken": take,
            "fields": "window cells, cells read, shapes, overlays, overlay vertices, in scope, made, kept, built released, built restored, taken land changed",
            "commit_and_adoption": delta(zoned_before, zoned_adopt),
            "finalize": delta(zoned_adopt, zoned_final),
            "undo_and_adoption": delta(zoned_final, zoned_undo),
            "commit_ms": commit_ms, "adopt_ms": adopt_ms, "undo_ms": undo_ms})
    );
    ([plan_ms, commit_ms, adopt_ms, undo_ms], take, spent)
}

/// Step 5's record (bar R1b-5): the benchmark city (`PopulatedCity::build(30_000)`, built in
/// the run; `METRUM_R1B_RESIDENTS` names another tier, for a debug check of the record itself)
/// with a closed block laid south of the border trunk west of the grid (two side streets and a
/// back street: the open land on either side of the trunk shares one key, which the paint is not
/// offered, round W1's decision 1), painted with houses along the trunk and grown with houses on
/// parcels, a family in each; strokes along the row that take 1, 5 and 10 of them. Per stroke,
/// the hover's plan, the commit, its first adoption and its undo, the median of the samples
/// (`METRUM_R1B_SAMPLES`, default 5), with the houses standing and then with them bulldozed (the
/// same strokes taking nothing): the difference is the take's added time. The city's build, the
/// block, the paint, the placements and each sample's context capture are setup, not timed.
#[test]
#[ignore = "release PARCEL-10 R1b record on the benchmark city; builds the city in the run"]
fn parcel_take_record_on_the_benchmark_city() {
    use crate::nodes::sim::core::PopulatedCity;
    use crate::simulation::parcels::land_use::LandUse;
    use crate::simulation::parcels::frontage::LineValue;
    let residents: u32 = std::env::var("METRUM_R1B_RESIDENTS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(30_000);
    assert!(
        residents != 30_000 || !cfg!(debug_assertions),
        "a release record"
    );
    crate::debug::work::set_city_checks(false);
    let samples: usize = std::env::var("METRUM_R1B_SAMPLES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(5);
    let started = Instant::now();
    let (mut core, _) = PopulatedCity::build(residents).into_core();
    core.adopt_book_and_seal_take();
    core.benchmark_mode = false;
    let build_s = started.elapsed().as_secs_f64();
    let (west_x, trunk_z) = west_trunk(&core);
    let setup = Instant::now();
    // The block: side streets 120 m and 520 m west of the grid's westmost node, 150 m long, and
    // a back street joining their ends.
    let (east, west, back) = (west_x - 120.0, west_x - 520.0, trunk_z - 150.0);
    for line in [
        [(east, trunk_z), (east, back)],
        [(west, trunk_z), (west, back)],
        [(west, back), (east, back)],
    ] {
        let points = stroke(&core, &line);
        assert_eq!(
            commit(&mut core, &points),
            "",
            "the block's street {line:?}"
        );
    }
    // Houses along the trunk: a line step along its south side (round F2).
    assert!(crate::nodes::sim::city_tests::parcel_book::fixtures::zone(
        &mut core,
        LineValue::Land(LandUse::ResidentialLow),
        (east - 30.0, trunk_z - 12.0),
        (west + 30.0, trunk_z - 12.0),
    ));
    core.adopt_book_and_seal_take();
    let mut houses = Vec::new();
    for key in 0..80 {
        if houses.len() == 18 {
            break;
        }
        if let Ok(index) = place_at(&mut core, HOUSE, ((east + west) / 2.0, trunk_z - 25.0), key) {
            let LandKind::Built(id) = core.allocator.buildings[index].parcel_id.kind() else {
                panic!("a house on a built parcel");
            };
            houses.push((id, handle_bits(&core, index)));
        }
    }
    core.adopt_book_and_seal_take();
    for &(_, bits) in &houses {
        let index = index_of(&core, bits).unwrap();
        move_in(&mut core, index);
    }
    // the houses whose parcels reach the trunk's side of the strip, from east to west
    let mut places: Vec<_> = (houses.iter())
        .map(|&(id, bits)| (parcel_place(&core, id), id, bits))
        .filter(|((x, _, _, z1), _, _)| *z1 > trunk_z - 15.0 && *x < east - 8.0 && *x > west + 8.0)
        .collect();
    places.sort_by(|a, b| b.0.0.total_cmp(&a.0.0));
    let z = {
        let mut mids: Vec<f64> = (places.iter())
            .map(|((_, _, z0, z1), _, _)| f64::from((z0 + z1) / 2.0))
            .collect();
        median(&mut mids) as f32
    };
    eprintln!(
        "R1B_CITY {}",
        serde_json::json!({"residents": residents, "build_s": build_s,
            "setup_s": setup.elapsed().as_secs_f64(),
            "buildings": core.allocator.buildings.len(), "agents": core.agents.len(),
            "houses": houses.len(), "row": places.len(), "trunk_z": trunk_z, "west_x": west_x,
            "stroke_z": z, "workers": crate::thread_pools::install(rayon::current_num_threads)})
    );
    assert!(places.len() > 10, "eleven houses or more along the trunk");
    // For each wanted count, the stroke from east of the first house to a point between the
    // n-th and the next, the first end whose hover takes exactly n.
    let mut strokes = Vec::new();
    for wanted in [1usize, 5, 10] {
        let east = (places[0].0.0 + 12.0).min(east - 6.0);
        let (a, b) = (places[wanted - 1].0.0, places[wanted].0.0);
        let mut chosen = None;
        for step in 0..=8 {
            let end = a - (a - b) * step as f32 / 8.0;
            let points = stroke(&core, &[(east, z), (end, z)]);
            let mut context = tool_context(&mut core);
            let preview = context.preview_road(request(context.view.surface_generation, &points));
            let take = preview
                .pieces
                .map_or(usize::MAX, |p| p.take.buildings.len());
            if take == wanted {
                chosen = Some(points);
                break;
            }
        }
        let points = chosen.unwrap_or_else(|| panic!("no stroke takes {wanted}"));
        strokes.push((wanted, points));
    }
    // round PF1: the windows the undo's restores make, alone
    let row: Vec<u64> = places.iter().map(|&(_, id, _)| id).collect();
    for wanted in [1usize, 5, 10] {
        pf1_windows(&core, &row, wanted);
    }
    let mut rows = Vec::new();
    for standing in [true, false] {
        if !standing {
            // by built id: an undo gives a restored building a new handle
            for &(id, _) in &houses {
                let handle = core.allocator.parcel_buildings[&id];
                let index = core
                    .allocator
                    .building_handles
                    .resolve(handle)
                    .expect("standing");
                assert!(core.bulldoze_building(index));
                core.adopt_book_and_seal_take();
            }
        }
        for (wanted, points) in &strokes {
            let mut times = [const { Vec::new() }; 4];
            let mut take = 0;
            let mut spent = [0; 3];
            for _ in 0..samples {
                let (ms, taken, work) = timed_sample(&mut core, points);
                for (list, value) in times.iter_mut().zip(ms) {
                    list.push(value);
                }
                (take, spent) = (taken, work);
            }
            let [plan, commit, adopt, undo] = times.map(|mut list| median(&mut list));
            eprintln!(
                "R1B_RECORD {}",
                serde_json::json!({"stroke": wanted, "houses_standing": standing, "taken": take,
                    "plan_ms": plan, "commit_ms": commit, "adopt_ms": adopt, "undo_ms": undo,
                    "work": spent, "samples": samples})
            );
            rows.push((standing, *wanted, take, [plan, commit, adopt, undo]));
        }
    }
    for (wanted, _) in &strokes {
        let with = rows.iter().find(|r| r.0 && r.1 == *wanted).unwrap();
        let without = rows.iter().find(|r| !r.0 && r.1 == *wanted).unwrap();
        eprintln!(
            "R1B_ADDED {}",
            serde_json::json!({"stroke": wanted, "taken": with.2,
                "plan_ms": with.3[0] - without.3[0], "commit_ms": with.3[1] - without.3[1],
                "adopt_ms": with.3[2] - without.3[2], "undo_ms": with.3[3] - without.3[3]})
        );
    }
    crate::debug::work::set_city_checks(true);
}


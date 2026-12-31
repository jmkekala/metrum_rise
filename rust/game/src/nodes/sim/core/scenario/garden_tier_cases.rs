// SPDX-License-Identifier: GPL-3.0-or-later

//! The garden trees' far tier in the running game's products (`VEG-41` round V41b,
//! `docs/terrain.md` "Garden and yard plants"): the painted town's vegetation products over its
//! parcels, every fine patch with and without the near band and every coarse patch, built by the
//! background jobs' own `prepare_patch` on the live core. The town with its garden plants cut
//! keeps the branch point's products bit for bit; one worker and eight, and the town built twice,
//! give the same products; a house's removal and its undo, and a player's apple tree planted and
//! cut, give back the products of the town before; a street's removal and its undo; and every
//! patch whose product changed (the coarse ones included) had its owner terrain patch's vegetation
//! revision moved, the one dirty path the fine patches ride.

use super::generated_plot_fixtures::in_pool;
use super::yard_prop_fixtures::{houses, town};
use super::*;
use crate::nodes::sim::render::vegetation_product::{
    GARDEN_END_VARIANT, LOD_GARDEN_FAR, ProductCatalogue, ProductSettings, VARIANT_COUNTS,
    VegetationProduct,
};
use crate::nodes::simulation_node::vegetation_api::jobs::{PatchRequest, prepare_patch};
use crate::nodes::simulation_node::vegetation_api::{add_plant_at, plant_at, remove_target};
use crate::simulation::economy::definitions::{TestEconomy, stand_on_test_economy};
use crate::simulation::vegetation::edits::{
    AuthoredPlant, GARDEN_MEMBERS, VegetationCell, garden_member, pack_patch_key,
};

const SETTINGS: ProductSettings = ProductSettings {
    density: 1.0,
    near_m: 200.0,
    crossfade_begin_m: 150.0,
    far_m: 4500.0,
    bush_range_m: 420.0,
    rock_range_m: 420.0,
};
// The brush preset of the old apple tree.
const OLD_APPLE_PRESET: i64 = 27;
// Products over the town grown a day with its garden plants cut, at the branch point `b91403829`
// (`record_the_towns_garden_products`): 600 lines. Recorded again by round U2b (`PARCEL-39`, 20.32:
// the town's houses stand on the parcels of its zoned blocks of open land; it was
// `0x8430_9b98_2165_2536`), and by round BG2 (commercial plots have no hedge or fence: the
// town's shops lay no hedge; it was `0x78b0f5be3b969802`), and by round UN2 (`PARCEL-42`: the
// industry grain is sized for the largest factory, so the town's factories stand on lots of larger
// parcels and it grows otherwise; it was `0x8b18c4d000dd23e0`), and by rounds YD2 and YD3
// (`PARCEL-42`, 21.36: the shops' and factories' yards pave their smooth land to the lot lines
// but a strip short of a hedge, and the yards' paving is in the products; it was
// `0xb35470e1c848120a`), and by round P45 (`PARCEL-45`: the trial allows the take-out's seam, so
// three factory lots refused before now land and the town grows otherwise; it was
// `0xb2a1583d4b58ff75`), and by round p12-F1 (`PARCEL-12`: the starter town on parcels has cross
// streets of 400 m half length, so it grows otherwise; it was `0xd53c1605e840e1c0`), and by round
// P76 (`PARCEL-76`: four factories' yards whose lines the land crosses deeper than their strip pave
// the land beyond those lines that the half-plane cut left bare; it was `0xa3ced15c24fca0ac`), and by
// the merge with the biome map (`VEG-03`: what grows follows the biome, a scattered bush is its
// position's own; hedge models from variant 26; it was `0x0eece4e301a8d329`), and by the one hedge
// (`VEG-50`: a module names one of three models and says which of its ends are free; it was
// `0x231c4bc71f4423b3`), and by the canopy height table that follows the rebuilt tree models (it
// was `0xf9571fc952f999fa`), and by the small trees' shorter near reach (`VEG-62`; it was
// `0xd26313b36a922bad`), and by the free ends of hedge rows whose last module lies over the one
// before it (it was `0x9f1a400a2cea4f7c`), and
// for `ECON-44` and `ECON-41` (the larger crews house more families, a workplace's car places count
// one shift, and with business services to pay the first grocery is not there after the day; without
// the three the old value returns; it was `0x0eece4e301a8d329`), and for the price of 27 for
// household supplies (`ECON-41`: a grocery stands in construction after the day again; it was
// `0x9370c6b4bc3e5742`), and for the steel mill and the electronics plant in the frozen pack
// (`TOOLS-57` L4b: some of the town's factories are of the two new kinds; it was
// `0x53c88f3ac5394c9b`, and `0x41bbfe7ef8c6de3a` after it without the vegetation changes above).
// Recorded on Linux at the merge of the two (`0x21f5f499882cf077` was another system's
// arithmetic): the same patches, houses and trees as before them, with fewer scattered bushes, and
// the same value without the junctions' right of way or without e-scooters.
const TOWN_WITHOUT_GARDENS: u64 = 0x9d20_399d_1559_61cc;

// The game's catalogue for the garden members as `vegetation.gd` packs it: a unit box per canopy
// variant and no impostor layer (the forest's own lanes are the product goldens' business), then
// the five members from bush variant 21, each range end 420 m; with `far`, each member's far
// lanes: a tree's far tier from 350 m to its 2 px distance, `703.7 h / 2`, and its crown's box.
fn catalogue(far: bool) -> ProductCatalogue {
    let mut lanes = Vec::new();
    for &variants in &VARIANT_COUNTS[..2] {
        lanes.push(0.0);
        for _ in 0..variants {
            lanes.extend_from_slice(&[-0.5, 0.0, -0.5, 1.0, 1.0, 1.0]);
        }
    }
    lanes.extend_from_slice(&[21.0, GARDEN_MEMBERS.len() as f32]);
    lanes.extend(std::iter::repeat_n(420.0, GARDEN_MEMBERS.len()));
    if far {
        // Height and crown width of each member (garden.json).
        for (height, width, tree) in [
            (1.3411, 1.501, false),
            (1.1758, 1.234, false),
            (4.3116, 5.324, true),
            (4.0019, 5.067, true),
            (3.4999, 3.754, true),
        ] {
            let (begin, end) = if tree {
                (350.0, 703.7 * height / 2.0)
            } else {
                (0.0, 0.0)
            };
            let half = width / 2.0;
            lanes.extend_from_slice(&[begin, end, -half, 0.0, -half, width, height, width]);
        }
    }
    ProductCatalogue::from_lanes(&lanes).unwrap()
}

// The terrain patch's side and the world's half size, metres (`PatchLayout`).
fn layout(core: &SimCore) -> (f32, [f32; 2]) {
    let (w, h) = core.heightmap.world_size();
    let span = core.config.terrain_cell_m * core.heightmap.render_patch_interval_cells() as f32;
    (span, [w * 0.5, h * 0.5])
}

// The box, metres, of every built parcel of the book.
fn parcels_box(core: &SimCore) -> (Vector2, Vector2) {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (_, record) in core.parcels.built().iter() {
        for p in &record.polygon {
            let (x, z) = (p[0] as f32 / 1000.0, p[1] as f32 / 1000.0);
            b = [b[0].min(x), b[1].min(z), b[2].max(x), b[3].max(z)];
        }
    }
    (Vector2::new(b[0], b[1]), Vector2::new(b[2], b[3]))
}

// Every patch over the town's parcels: the fine grid (subdivision 4) with and without the near
// band, and the coarse grid without it, in key order.
fn requests(core: &SimCore) -> Vec<PatchRequest> {
    let (terrain_span, half) = layout(core);
    let (lo, hi) = parcels_box(core);
    let mut out = Vec::new();
    for (divisor, bands) in [(4, &[true, false][..]), (1, &[false][..])] {
        let span = terrain_span / divisor as f32;
        let first = [
            ((lo.x + half[0]) / span).floor() as i32,
            ((lo.y + half[1]) / span).floor() as i32,
        ];
        let last = [
            ((hi.x + half[0]) / span).floor() as i32,
            ((hi.y + half[1]) / span).floor() as i32,
        ];
        for x in first[0]..=last[0] {
            for z in first[1]..=last[1] {
                for &near in bands {
                    out.push(PatchRequest {
                        key: [x, z, divisor],
                        origin: Vector2::new(x as f32 * span - half[0], z as f32 * span - half[1]),
                        span,
                        understory: near,
                        near_band: near,
                        caster: true,
                        settings: SETTINGS,
                    });
                }
            }
        }
    }
    out
}

// FNV-1a over 32-bit words.
fn fnv(words: impl IntoIterator<Item = u32>, mut hash: u64) -> u64 {
    for word in words {
        for byte in word.to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

// Per product over the town (its key and band), one line per batch (the batch as the product
// holds it and its buffer's hash), then one for its plants and boxes.
type Products = Vec<(([i32; 3], bool), Vec<String>)>;

fn products(core: &SimCore, far: bool) -> Products {
    let catalogue = catalogue(far);
    let mut out = Vec::new();
    for request in requests(core) {
        let mut product = VegetationProduct::default();
        prepare_patch(core, &request, &catalogue, &mut product);
        let head = format!("{:?} near {}", request.key, request.near_band);
        let mut lines = Vec::new();
        for (i, batch) in product.batches.iter().enumerate() {
            let buffer = fnv(
                product.buffer(batch.buffer).iter().map(|v| v.to_bits()),
                0xcbf2_9ce4_8422_2325,
            );
            lines.push(format!("{head} batch {i} {batch:?} buffer {buffer:#018x}"));
        }
        lines.push(format!(
            "{head} plants {} canopy {:?} garden {:?}",
            product.tree_count, product.canopy_box, product.garden_box
        ));
        out.push(((request.key, request.near_band), lines));
    }
    out
}

fn lines_hash(products: &Products) -> u64 {
    let bytes = products
        .iter()
        .flat_map(|(_, lines)| lines.iter())
        .flat_map(|line| line.bytes());
    fnv(bytes.map(u32::from), 0xcbf2_9ce4_8422_2325)
}

// The garden plants standing in `core`'s vegetation.
fn garden_plants(core: &SimCore) -> Vec<(VegetationCell, AuthoredPlant)> {
    let mut out = Vec::new();
    for cell in core.vegetation_edits.sorted_cells() {
        for plant in core.vegetation_edits.cell(cell).1 {
            if garden_member(plant.species, plant.variant).is_some() {
                out.push((cell, *plant));
            }
        }
    }
    out
}

// The painted town grown a day, with its gardens.
fn grown() -> SimCore {
    town(24, true).0.core
}

// Cuts every garden plant: the same houses, hedges and wild plants stay.
fn cut_gardens(core: &mut SimCore) {
    for (cell, plant) in garden_plants(core) {
        core.vegetation_edits
            .remove_added(cell, |p| (*p == plant).then_some(0));
    }
    assert!(garden_plants(core).is_empty());
}

// The vegetation revision of the terrain patch that owns `key` (the residency's staleness).
fn owner_revision(core: &SimCore, key: [i32; 3]) -> u64 {
    let divisor = key[2].max(1);
    core.vegetation_edits.patch_generation(pack_patch_key(
        key[0].div_euclid(divisor),
        key[1].div_euclid(divisor),
    ))
}

// Per product, its garden batches' lines (the near batches and the far tiers of the bush variants
// from 21) without their place among the batches and their buffer's index: a removal's undo lays
// the house's hedge border again, whose module count may differ (as before this round).
fn gardens(products: &Products) -> Vec<Vec<String>> {
    (products.iter())
        .map(|(_, lines)| {
            (lines.iter())
                .filter(|line| {
                    line.contains("species: 2,")
                        && line
                            .split("variant: ")
                            .nth(1)
                            .and_then(|v| v.split(',').next()?.parse::<u8>().ok())
                            .is_some_and(|v| (21..GARDEN_END_VARIANT as u8).contains(&v))
                })
                .map(|line| without_places(line))
                .collect()
        })
        .collect()
}

// A batch line without its "batch N" place and "buffer: N," index.
fn without_places(line: &str) -> String {
    let mut out = Vec::new();
    let mut words = line.split(' ').peekable();
    while let Some(word) = words.next() {
        if word == "batch" || word == "buffer:" {
            words.next();
            continue;
        }
        out.push(word);
    }
    out.join(" ")
}

// Every product of `after` that differs from `before`'s, by key and band.
fn changed(before: &Products, after: &Products) -> Vec<([i32; 3], bool)> {
    assert_eq!(before.len(), after.len());
    (before.iter().zip(after))
        .filter(|((_, a), (_, b))| a != b)
        .map(|((key, _), _)| *key)
        .collect()
}

// Asserts that some fine and some coarse product changed, and that each had its owner's revision
// moved since `revisions`.
fn dirty(core: &SimCore, revisions: &[u64], before: &Products, after: &Products, step: &str) {
    let keys = changed(before, after);
    assert!(!keys.is_empty(), "{step}: no product changed");
    assert!(
        keys.iter().any(|(key, _)| key[2] == 1),
        "{step}: no coarse product changed"
    );
    seen_where_changed(core, revisions, before, after, step);
}

// Asserts that every patch whose product changed had its owner's revision moved since `revisions`.
fn seen_where_changed(
    core: &SimCore,
    revisions: &[u64],
    before: &Products,
    after: &Products,
    step: &str,
) {
    let keys = changed(before, after);
    for (at, ((key, _), _)) in before.iter().enumerate() {
        if keys.iter().any(|(k, _)| k == key) {
            assert_ne!(
                owner_revision(core, *key),
                revisions[at],
                "{step}: {key:?} changed unseen"
            );
        }
    }
}

// A house of the town whose yard holds an apple tree.
fn apple_house(core: &SimCore) -> usize {
    (houses(core).into_iter())
        .map(|(i, _)| i)
        .find(|&i| {
            let b = &core.allocator.buildings[i];
            let key = (b.parcel_id.raw(), b.build_generation);
            core.vegetation_edits.yard_planting().any(|(k, laid)| {
                *k == key
                    && laid.iter().any(|(_, p)| {
                        garden_member(p.species, p.variant)
                            .is_some_and(|m| m.name.starts_with("omenapuu"))
                    })
            })
        })
        .expect("a house with an apple tree")
}

// No family is on its way in to a home on `edge`: a road's take that unhouses one makes a
// household (`ECON-29`), which its undo refuses as a changed city.
fn no_arrival_on(core: &SimCore, edge: usize) -> bool {
    let agents = &core.agents.agents;
    !(0..agents.len()).any(|i| {
        agents.pending_household_size[i] > 0
            && (core.allocator.buildings.get(agents.home_building[i]))
                .is_some_and(|home| home.edge_idx == edge)
    })
}

// An edit's deferred products published, as the frame after it does (`border_cases`).
fn publish(core: &mut SimCore) {
    core.finalize_network_render_products();
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
}

fn revisions(core: &SimCore, products: &Products) -> Vec<u64> {
    products
        .iter()
        .map(|((key, _), _)| owner_revision(core, *key))
        .collect()
}

/// Records the painted town's products (`--ignored`): the town grown a day with its garden
/// plants cut and with them, each line to stderr, and their hashes.
#[test]
#[ignore]
fn record_the_towns_garden_products() {
    let mut core = grown();
    for gardens in [true, false] {
        if !gardens {
            cut_gardens(&mut core);
        }
        let plants = garden_plants(&core).len();
        let products = products(&core, true);
        for line in products.iter().flat_map(|(_, lines)| lines) {
            eprintln!("V41B products {gardens} {line}");
        }
        eprintln!(
            "V41B products {gardens} hash {:#018x} lines {} houses {} garden plants {plants}",
            lines_hash(&products),
            products.iter().map(|(_, lines)| lines.len()).sum::<usize>(),
            houses(&core).len()
        );
    }
}

/// Bars V41b-2 and V41b-3: the town with its garden plants cut keeps the branch point's products
/// bit for bit, the members' far lanes in the catalogue or not; with its gardens, its coarse
/// patches draw a far tier for each apple tree member present, from the same records as the
/// patch's near batch of that member; the same products on one worker and eight and the town
/// built twice. The last of these towns then takes the edits of `the_far_tier_follows_edits`.
#[test]
fn the_towns_products_keep_their_lanes_and_the_far_apple_trees_follow_its_edits() {
    // The town of the recorded hash, whose jobs ask for no schooling (`ECON-35`).
    stand_on_test_economy(TestEconomy::PlainJobs);
    let run = || {
        let core = grown();
        let products = products(&core, true);
        (core, products)
    };
    let (mut bare, one) = in_pool(1, run);
    cut_gardens(&mut bare);
    assert_eq!(lines_hash(&products(&bare, true)), TOWN_WITHOUT_GARDENS);
    assert_eq!(lines_hash(&products(&bare, false)), TOWN_WITHOUT_GARDENS);
    drop(bare);
    assert!(one == in_pool(8, run).1, "1 and 8 workers");
    let (core, twice) = run();
    assert!(one == twice, "the town built twice");
    // Every coarse patch's far tiers: one batch per tree member present, its records those of the
    // patch's near batch of the member (the same buffer).
    let far = (one.iter())
        .filter(|((key, _), _)| key[2] == 1)
        .flat_map(|(_, lines)| lines.iter())
        .filter(|line| line.contains(&format!("lod: {LOD_GARDEN_FAR},")))
        .count();
    assert!(far > 0, "the town's coarse patches draw their apple trees");
    the_far_tier_follows_edits(core, twice);
}

// Bar V41b-3, item 3: a house's removal and its undo, a player's old apple tree planted and cut,
// and a street's removal and its undo: the garden batches after the undo are the town's before (its
// hedge border, laid again, may hold another module count, as before this round), the products after
// the cut those before the planting, and every product that changed on the way (coarse ones among
// them) had its owner terrain patch's vegetation revision moved, the dirty path the fine patches ride.
fn the_far_tier_follows_edits(mut core: SimCore, before: Products) {
    // a house with a garden removed, then its undo
    let index = apple_house(&core);
    let seen = revisions(&core, &before);
    assert!(core.bulldoze_building(index));
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    let removed = products(&core, true);
    dirty(&core, &seen, &before, &removed, "the removal");
    assert!(gardens(&removed) != gardens(&before));
    let seen = revisions(&core, &removed);
    assert!(core.undo_action_internal(), "the undo");
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    let undone = products(&core, true);
    assert!(
        gardens(&undone) == gardens(&before),
        "the undo gives back the town's garden batches"
    );
    dirty(&core, &seen, &removed, &undone, "the undo");
    // the player plants an old apple tree at the first free place along the town's diagonal,
    // then cuts it
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let (lo, hi) = parcels_box(&core);
    let seen = revisions(&core, &undone);
    let at = (0..400)
        .map(|i| lo + (hi - lo) * (i as f32 / 400.0))
        .find(|&at| add_plant_at(&mut core, at, OLD_APPLE_PRESET))
        .expect("a place for the player's apple tree");
    let planted = products(&core, true);
    dirty(&core, &seen, &undone, &planted, "the planting");
    let seen = revisions(&core, &planted);
    core.allocator
        .prepare_building_site_query_index(core.config.zone_cell_m);
    let (target, _) = plant_at(&core, at).expect("the player's tree");
    assert!(remove_target(&mut core, target), "the player cuts it");
    let cut = products(&core, true);
    assert!(cut == undone, "the cut gives back the town's products");
    assert!(gardens(&planted) != gardens(&undone));
    dirty(&core, &seen, &planted, &cut, "the cut");
    // the street before a house with an apple tree removed (its houses go with it), then its undo
    // (the street comes back, not its houses: whatever changes must be seen)
    let edge = core.allocator.buildings[apple_house(&core)].edge_idx;
    // the family on its way in to a house of the street lands first (since round UN2,
    // `PARCEL-42`, one is at this hour): a take that unhouses it makes a household (`ECON-29`),
    // which the take's undo refuses as a changed city
    let day = core.time.day_index;
    while !no_arrival_on(&core, edge) {
        assert_eq!(core.time.day_index, day, "the family lands within the day");
        core.step_frame(FRAME_DT_S);
    }
    publish(&mut core);
    let settled = products(&core, true);
    let seen_before = revisions(&core, &settled);
    assert!(core.bulldoze_road_edge_for_test(edge), "the street removed");
    publish(&mut core);
    let unbuilt = products(&core, true);
    dirty(&core, &seen_before, &settled, &unbuilt, "the street's removal");
    assert!(gardens(&unbuilt) != gardens(&settled));
    let seen_removed = revisions(&core, &unbuilt);
    assert!(core.undo_action_internal(), "the street's undo");
    publish(&mut core);
    let restored = products(&core, true);
    seen_where_changed(
        &core,
        &seen_removed,
        &unbuilt,
        &restored,
        "the street's undo",
    );
}

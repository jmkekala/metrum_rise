// SPDX-License-Identifier: GPL-3.0-or-later

//! The rule of painted land by coordinates (bar T3-2, on a raster written by hand: the rule reads
//! any raster) and what a line step invalidates, by counters (bar T3-4 fed by lines, round F2:
//! the raster is the zoned land the parcels hold, `docs/parcels.md` section 20.8).

use super::super::land_cover::Coverage;
use super::super::world::VegetationPatchInputs;
use super::*;
use crate::nodes::sim::core::street_scene::{add_street, blank_world};
use crate::simulation::parcels::blocks::WorldFrame;
use crate::simulation::parcels::book::ParcelBook;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::frontage::LineValue;
use crate::simulation::vegetation::edits::VegetationLayer;
use crate::simulation::vegetation::{VegetationConfig, VegetationGenerator};
use std::collections::{BTreeMap, BTreeSet};

const HOUSES: Option<LandUse> = Some(LandUse::ResidentialLow);
const SHOPS: Option<LandUse> = Some(LandUse::CommercialLow);

// The 2,560 m vegetation world with the shipped generator, an empty book on its frame and the
// site index ready.
fn world() -> SimCore {
    let mut core = crate::nodes::simulation_node::fixtures::vegetation_test_core(VegetationConfig::default());
    core.parcels = ParcelBook::new(WorldFrame::of_world(&core.config));
    prepare_sites(&mut core);
    core
}

// Both layers' scatter of a square, by bits.
fn scatter(world: &impl VegetationWorld, origin: Vector2, span: f32) -> Vec<u32> {
    (decorative_tree_patch(world, origin, span, true).iter())
        .map(|v| v.to_bits())
        .collect()
}

// Writes `value` on every texel whose square lies in `[lo, hi)` (whole even metres) and returns
// the texels it changed, as a commit would tell them.
fn paint(
    core: &mut SimCore,
    lo: Vector2,
    hi: Vector2,
    value: Option<LandUse>,
) -> Vec<TexelChange> {
    let raster = core.parcels.raster_mut_for_test();
    let (a, b) = (
        texel_of(raster, lo.x, lo.y),
        texel_of(raster, hi.x - 1.0, hi.y - 1.0),
    );
    let mut changes = Vec::new();
    for j in a[1]..=b[1] {
        for i in a[0]..=b[0] {
            let old = raster.set([i, j], value).unwrap();
            if old != value {
                changes.push(TexelChange {
                    texel: [i, j],
                    old,
                    new: value,
                });
            }
        }
    }
    changes
}

// A square of 512 m in the world's middle, its west half painted.
const ORIGIN: Vector2 = Vector2::new(-256.0, -256.0);
const SPAN: f32 = 512.0;
const PAINTED_LO: Vector2 = Vector2::new(-256.0, -256.0);
const PAINTED_HI: Vector2 = Vector2::new(0.0, 256.0);

fn in_painted_half(x: f32, z: f32) -> bool {
    (PAINTED_LO.x..PAINTED_HI.x).contains(&x) && (PAINTED_LO.y..PAINTED_HI.y).contains(&z)
}

/// Bar T3-2: every candidate of both layers in the square is decided by its own cell's hashes
/// at the stand rate where the field is a stand and the paint is none, at the open rate where a
/// stand is painted over (rocks at their own rate everywhere); the counts of the painted stand
/// are the open rate's.
#[test]
fn a_painted_stand_takes_the_open_rate_cell_by_cell() {
    let mut core = world();
    paint(&mut core, PAINTED_LO, PAINTED_HI, HOUSES);
    let generator = core.vegetation;
    let mut counts = BTreeMap::new();
    for layer in [VegetationLayer::Canopy, VegetationLayer::Understory] {
        let (cell_m, salt) = grid(&core, layer);
        let first = cell_at(ORIGIN, layer, cell_m);
        let last = cell_at(ORIGIN + Vector2::splat(SPAN - 0.01), layer, cell_m);
        for cz in first.z..=last.z {
            for cx in first.x..=last.x {
                let cell = VegetationCell {
                    layer,
                    x: cx,
                    z: cz,
                };
                let [x, z, ..] = candidate(cx, cz, cell_m, salt);
                let stand = generator.in_stand(x, z);
                let painted = in_painted_half(x, z);
                assert_eq!(core.painted(x, z), painted, "({x}, {z})");
                let rock = layer == VegetationLayer::Understory
                    && hash(cx, cz, salt.wrapping_add(5)).is_multiple_of(8);
                let rate = match (layer, rock) {
                    (_, true) => generator.rock_accept(),
                    (VegetationLayer::Canopy, _) => generator.canopy_accept(stand && !painted),
                    _ => generator.understory_accept(stand && !painted),
                };
                let accepted = unit(cx, cz, salt.wrapping_add(6)) <= rate;
                let generated = generated_candidate(&core, cell, cell_m, salt).is_some();
                // A canopy cell is the roll alone. An understory cell that passes may still have
                // no plant: the bush catalogue gives a position none, and bedrock reserves rock.
                if layer == VegetationLayer::Canopy {
                    assert_eq!(generated, accepted, "{layer:?} cell ({cx}, {cz})");
                } else {
                    assert!(!generated || accepted, "{layer:?} cell ({cx}, {cz})");
                }
                if stand && !rock {
                    let count = counts.entry((layer, painted)).or_insert((0usize, 0usize));
                    count.0 += 1;
                    count.1 += usize::from(accepted);
                }
            }
        }
    }
    for ((layer, painted), (cells, accepted)) in counts {
        let share = accepted as f64 / cells as f64;
        let (lo, hi) = if painted { (0.02, 0.10) } else { (0.55, 0.85) };
        assert!(
            cells > 100 && (lo..hi).contains(&share),
            "{layer:?} painted {painted}: {accepted} of {cells} stand cells"
        );
    }
}

/// Bar T3-2: erasing the paint brings the stand back bit for bit; every land use gives what
/// another gives; a snapshot's patches equal the live ones whatever order they are
/// taken and built in; two worlds built alike give the same products.
#[test]
fn erasing_brings_the_stand_back_and_every_paint_opens_it_alike() {
    let mut core = world();
    let unpainted = scatter(&core, ORIGIN, SPAN);
    paint(&mut core, PAINTED_LO, PAINTED_HI, HOUSES);
    let houses = scatter(&core, ORIGIN, SPAN);
    assert_ne!(houses, unpainted);
    for value in [SHOPS, Some(LandUse::IndustrialLow)] {
        paint(&mut core, PAINTED_LO, PAINTED_HI, value);
        assert_eq!(scatter(&core, ORIGIN, SPAN), houses, "{value:?}");
    }
    // the east half, unpainted, is the unpainted world's
    let east = Vector2::new(0.0, -256.0);
    let mut fresh = world();
    assert_eq!(scatter(&core, east, 256.0), scatter(&fresh, east, 256.0));
    // four quarters from snapshots, taken in two orders and built in two orders
    let quarters: Vec<Vector2> = (0..4)
        .map(|i| ORIGIN + Vector2::new((i % 2) as f32, (i / 2) as f32) * 256.0)
        .collect();
    let live: Vec<_> = quarters.iter().map(|&o| scatter(&core, o, 256.0)).collect();
    let parts = |c: &Coverage| c.stand_parts(STAND_RADIUS_TEXELS).0;
    let live_cover: Vec<_> = (quarters.iter())
        .map(|&o| parts(&Coverage::build(&core, o, 256.0)))
        .collect();
    for order in [[0, 1, 2, 3], [3, 1, 2, 0]] {
        let taken: Vec<_> = (order.iter())
            .map(|&i| {
                (
                    i,
                    VegetationPatchInputs::take(&mut core, quarters[i], 256.0).unwrap(),
                )
            })
            .collect();
        for (i, inputs) in taken.iter().rev() {
            assert_eq!(scatter(inputs, quarters[*i], 256.0), live[*i]);
            let built = Coverage::build(inputs, quarters[*i], 256.0);
            assert_eq!(parts(&built), live_cover[*i]);
        }
    }
    // erased: the stand is back exactly
    paint(&mut core, PAINTED_LO, PAINTED_HI, None);
    assert_eq!(core.parcels.raster().chunks().count(), 0);
    assert_eq!(scatter(&core, ORIGIN, SPAN), unpainted);
    // a second world painted alike gives the same products
    paint(&mut fresh, PAINTED_LO, PAINTED_HI, HOUSES);
    assert_eq!(scatter(&fresh, ORIGIN, SPAN), houses);
}

// A town of closed blocks in a blank 1,024 m world with the shipped generator: streets at
// z = -100, 0, 100 from x = -120 to `east`, and every 120 m along x; the last commit adopted.
fn town(east: f32) -> SimCore {
    let mut core = blank_world(|_| {});
    core.create_blank_world_internal(1024.0, 1024.0, 8.0, 0.0)
        .expect("blank world");
    core.vegetation = VegetationGenerator::resolve(VegetationConfig::default(), &core.config);
    for z in [-100.0, 0.0, 100.0] {
        add_street(&mut core, &[Vector2::new(-120.0, z), Vector2::new(east, z)]).unwrap();
    }
    let mut x = -120.0;
    while x <= east {
        add_street(
            &mut core,
            &[Vector2::new(x, -100.0), Vector2::new(x, 100.0)],
        )
        .unwrap();
        x += 120.0;
    }
    core.adopt_book_and_seal_take();
    prepare_sites(&mut core);
    core
}

fn generations(core: &SimCore) -> BTreeMap<i64, u64> {
    core.vegetation_edits.patch_generations().collect()
}

// The patches whose revision moved between two readings.
fn bumped(before: &BTreeMap<i64, u64>, after: &BTreeMap<i64, u64>) -> BTreeSet<i64> {
    (after.iter())
        .filter(|(key, g)| before.get(key) != Some(g))
        .map(|(&key, _)| key)
        .collect()
}

// The patches whose square shares area with a texel whose paint came or went between two
// rasters, by the squares' corners (independent of `bump_painted_patches`).
fn touched(core: &SimCore, before: &PaintRaster, after: &PaintRaster) -> BTreeSet<i64> {
    let layout = PatchLayout::new(core);
    let origin = after.world().origin;
    let size = after.size();
    let mut out = BTreeSet::new();
    after.scan([0, 0], [size[0] - 1, size[1] - 1], |t, new| {
        if before.get(t).is_none() == new.is_none() {
            return;
        }
        let lo = [0, 1].map(|a| (origin[a] + i64::from(t[a]) * TEXEL_MM) as f32 / 1000.0);
        for key in layout_keys_over(&layout, lo) {
            out.insert(key);
        }
    });
    out
}

// The patch keys whose squares share area with the texel square from `lo` (metres, 2 m).
fn layout_keys_over(layout: &PatchLayout, lo: [f32; 2]) -> Vec<i64> {
    let mut keys = Vec::new();
    let index = |v: f32, half: f32| ((v + half) / layout.span).floor() as i32;
    for kz in index(lo[1], layout.half_h)..=index(lo[1] + 1.999, layout.half_h) {
        for kx in index(lo[0], layout.half_w)..=index(lo[0] + 1.999, layout.half_w) {
            keys.push(crate::simulation::vegetation::edits::pack_patch_key(kx, kz));
        }
    }
    keys
}

// The scatter of each 64 m square over the town, by its corner, with the key of the patch that
// holds it.
fn town_scatter(core: &SimCore) -> BTreeMap<[i32; 2], (i64, Vec<u32>)> {
    let layout = PatchLayout::new(core);
    let mut out = BTreeMap::new();
    for j in -2..2 {
        for i in -3..7 {
            let corner = Vector2::new(i as f32, j as f32) * 64.0;
            let plants = scatter(core, corner, 64.0);
            out.insert([i, j], (layout.key(corner.x, corner.y), plants));
        }
    }
    out
}

fn mm(x: f64, z: f64) -> [i64; 2] {
    [(x * 1000.0).round() as i64, (z * 1000.0).round() as i64]
}

// One line step through the game's path: the street side nearest `from`, to `to`'s place on it,
// zoned `value`; the lines the step kept.
fn zone(core: &mut SimCore, value: LineValue, from: (f64, f64), to: (f64, f64)) -> usize {
    let done = core.zone_stretch(mm(from.0, from.1), mm(to.0, to.1), value);
    done.expect("a block holds the point").expect("a valid line")
}

/// Bar T3-4 fed by lines: a line step, its undo and its redo bump exactly the patches whose
/// squares hold a texel whose zoned land came or went, and the scatter of every other patch is
/// unchanged; a land use zoned over another of the same cut moves no parcel and bumps nothing;
/// idle frames bump nothing; the same counts in a town twice as long.
#[test]
fn a_paint_edit_bumps_the_patches_its_texels_touch_and_no_other() {
    let mut counts = Vec::new();
    for east in [120.0, 360.0] {
        let mut core = town(east);
        let (raster, gens, plants) = (
            core.parcels.raster().clone(),
            generations(&core),
            town_scatter(&core),
        );
        let houses = LineValue::Land(LandUse::ResidentialLow);
        let written = zone(&mut core, houses, (-110.3, -92.3), (-10.3, -92.3));
        assert!(written > 0);
        let expected = touched(&core, &raster, core.parcels.raster());
        let after = generations(&core);
        assert_eq!(bumped(&gens, &after), expected);
        assert!(!expected.is_empty());
        // only those patches' plants changed
        let now = town_scatter(&core);
        for (square, (key, scatter)) in &now {
            if !expected.contains(key) {
                assert_eq!(scatter, &plants[square].1, "square {square:?}");
            }
        }
        assert_ne!(now, plants, "the stand on the parcels opened");
        // undo and redo: the same patches again
        assert!(core.undo_action_internal());
        let undone = generations(&core);
        assert_eq!(bumped(&after, &undone), expected);
        assert_eq!(town_scatter(&core), plants);
        assert!(core.redo_terrain_action_internal());
        let redone = generations(&core);
        assert_eq!(bumped(&undone, &redone), expected);
        // residential medium over the same houses (one cut): no parcel moves, nothing bumped
        let medium = LineValue::Land(LandUse::ResidentialMedium);
        assert!(zone(&mut core, medium, (-110.3, -92.3), (-10.3, -92.3)) > 0);
        assert_eq!(generations(&core), redone);
        // idle frames: no revision moves
        let (epoch, terrain) = (
            core.vegetation_edits.epoch(),
            core.terrain_payload_generation_counter,
        );
        for _ in 0..30 {
            core.step_frame(1.0 / 30.0);
        }
        assert_eq!(
            (
                core.vegetation_edits.epoch(),
                core.terrain_payload_generation_counter
            ),
            (epoch, terrain)
        );
        counts.push((written, expected.len(), expected));
    }
    assert_eq!(
        counts[0], counts[1],
        "the same edit in a town twice as long"
    );
}

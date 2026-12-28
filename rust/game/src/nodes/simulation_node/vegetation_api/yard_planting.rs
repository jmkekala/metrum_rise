// SPDX-License-Identifier: GPL-3.0-or-later

//! Planting a spawned building's yard areas: a jittered grid in the lot's frame, seeded by the
//! yard's own key, so two copies of one asset grow different yards and a reload grows none.
//!
//! And the garden of a house on a generated plot (`PARCEL-13` round P13y, `docs/parcels.md`
//! section 21.34): its plan (`plot/garden.rs`) planted through the same record, the yard's
//! planting record (`yard_planting_plants` in the save), so it goes with its building and an undo
//! plants it again, as an authored yard's areas.

use super::*;
use crate::assets::asset::YardPlantKind;
use crate::simulation::buildings::allocator::yard::{YardKey, YardOwner, YardPlantingArea};
use crate::simulation::parcels::plot::border::frontage_of;
use crate::simulation::parcels::plot::garden::{
    GardenInputs, GardenKind, GardenPlan, plan_garden, row_pick,
};
use crate::simulation::parcels::plot::yard_props::{TURNS, YardPlan, yard_frame};
use crate::simulation::vegetation::edits::{garden_member, garden_variant};

// One planting pass over an area: a candidate per `spacing_m` grid cell, kept with chance
// `accept` and planted from one of `presets`. The pick is shared by each `drift` by `drift`
// block of cells, so a flower bed grows in drifts of one kind rather than as confetti. A plant
// keeps `radius_m` to the plants this area planted before it, beyond the brush's spacing.
struct Pass {
    spacing_m: f32,
    accept: f32,
    presets: &'static [i64],
    drift: i32,
    radius_m: f32,
}

// The brush's scattered broadleaf-led trees, its six yard shrubs, its two flowering shrubs
// (hydrangea and rhododendron) and its three perennial flowers (peony, lupine and a clump
// of summer bedding plants).
const TREE_PRESETS: &[i64] = &[9];
const SHRUB_PRESETS: &[i64] = &[11, 12, 13, 14, 15, 16];
const FLOWERING_SHRUB_PRESETS: &[i64] = &[23, 24];
const PERENNIAL_PRESETS: &[i64] = &[20, 21, 25];
// The garden's apple trees by its shares (`APPLE_MEMBERS`): the old tree twice, the leaning and
// the young tree once each.
const APPLE_PRESETS: &[i64] = &[27, 27, 29, 30];

const TREE_RADIUS_M: f32 = 1.5;
// With a shrub's own room, a shrub stands outside the old apple tree's crown (2.66 m).
const APPLE_RADIUS_M: f32 = 2.0;
const SHRUB_RADIUS_M: f32 = 0.7;
const PERENNIAL_RADIUS_M: f32 = 0.35;

// About one tree per 50 m² and one shrub per 14 m²; mixed is a few trees among fewer shrubs
// and a few drifts of flowers. A flower bed is a perennial per 1.6 m² in two-metre drifts, with
// a flowering shrub about every 35 m².
const TREES: &[Pass] = &[Pass {
    spacing_m: 5.0,
    accept: 0.5,
    presets: TREE_PRESETS,
    drift: 1,
    radius_m: TREE_RADIUS_M,
}];
const BUSHES: &[Pass] = &[Pass {
    spacing_m: 2.5,
    accept: 0.45,
    presets: SHRUB_PRESETS,
    drift: 1,
    radius_m: SHRUB_RADIUS_M,
}];
const MIXED: &[Pass] = &[
    Pass {
        spacing_m: 8.0,
        accept: 0.5,
        presets: TREE_PRESETS,
        drift: 1,
        radius_m: TREE_RADIUS_M,
    },
    Pass {
        spacing_m: 3.0,
        accept: 0.3,
        presets: SHRUB_PRESETS,
        drift: 1,
        radius_m: SHRUB_RADIUS_M,
    },
    Pass {
        spacing_m: 1.0,
        accept: 0.25,
        presets: PERENNIAL_PRESETS,
        drift: 3,
        radius_m: PERENNIAL_RADIUS_M,
    },
];
const FLOWERS: &[Pass] = &[
    Pass {
        spacing_m: 4.0,
        accept: 0.45,
        presets: FLOWERING_SHRUB_PRESETS,
        drift: 1,
        radius_m: SHRUB_RADIUS_M,
    },
    Pass {
        spacing_m: 1.0,
        accept: 0.65,
        presets: PERENNIAL_PRESETS,
        drift: 2,
        radius_m: PERENNIAL_RADIUS_M,
    },
];
// Apple trees about one per 60 m² (`VEG-45`), a shrub about every 45 m² between them.
const SMALL_TREES: &[Pass] = &[
    Pass {
        spacing_m: 6.0,
        accept: 0.6,
        presets: APPLE_PRESETS,
        drift: 1,
        radius_m: APPLE_RADIUS_M,
    },
    Pass {
        spacing_m: 4.0,
        accept: 0.35,
        presets: SHRUB_PRESETS,
        drift: 1,
        radius_m: SHRUB_RADIUS_M,
    },
];

// How far a candidate may stray from its grid cell's centre, as a share of the spacing.
const JITTER: f32 = 0.35;

// The seed of the plants of the yard of `key`: the key itself, or for a building the player
// placed its own saved seed with its generation (`VEG-44`). An undo of its removal gives the
// building back under a new handle and with its seed, so the same plants stand again, as a
// parcel's key gives them. O(1).
fn yard_seed(core: &SimCore, key: YardKey) -> YardKey {
    match YardOwner::of(key) {
        YardOwner::Land(_) => key,
        YardOwner::Placed(_) => (core.allocator.yard_building(key))
            .map_or(key, |index| (core.allocator.buildings[index].applicant_seed, key.1)),
    }
}

/// Plants area `index` of yard `key` and returns what it planted, in planting order. Every
/// candidate passes the same clearance and spacing tests as a brush plant, against what stands
/// and what this area planted before it. Deterministic in the yard's seed, the area and what already
/// stands. O(A / s²) candidates for area A and grid spacing s, each one bounded clearance test
/// and a scan of what the area planted so far: a yard's few dozen plants, never the world's.
pub(super) fn plant_area(
    core: &mut SimCore,
    key: YardKey,
    index: usize,
    area: &YardPlantingArea,
    layout: &PatchLayout,
) -> Vec<(VegetationCell, Plant)> {
    let (cell_m, _) = grid(core, VegetationLayer::Canopy);
    plan_area(yard_seed(core, key), index, area, |plant| {
        // an apple tree takes the garden's tests: no wild plant stands under its crown
        let clear = if garden_member(plant.species, plant.variant).is_some() {
            check_garden(core, &plant, garden_room(&plant)).is_ok()
        } else {
            placement::authored_clear(core, &plant) && !placement::occupied(core, &plant)
        };
        if !clear {
            return None;
        }
        let cell = cell_at(
            Vector2::new(plant.x, plant.z),
            VegetationLayer::Canopy,
            cell_m,
        );
        core.vegetation_edits.add(cell, plant);
        core.vegetation_edits
            .bump_patch(layout.key(plant.x, plant.z));
        Some((cell, plant))
    })
}

/// Deterministic lot-frame planting kernel, seeded by `key` (`yard_seed`). Acceptance sees candidates in their original order;
/// only accepted plants reserve room for later passes. The callback supplies site/occupancy
/// checks and output storage, avoiding an extra candidate buffer on the spawn path.
pub(super) fn plan_area<T>(
    key: YardKey,
    index: usize,
    area: &YardPlantingArea,
    mut accept: impl FnMut(Plant) -> Option<T>,
) -> Vec<T> {
    let passes = match area.plants {
        YardPlantKind::Trees => TREES,
        YardPlantKind::Bushes => BUSHES,
        YardPlantKind::Mixed => MIXED,
        YardPlantKind::Flowers => FLOWERS,
        YardPlantKind::SmallTrees => SMALL_TREES,
    };
    let Some((min, max)) = bounds(&area.polygon) else {
        return Vec::new();
    };
    // Parcel and build generation folded into one salt per area; a rebuilt parcel replants.
    let seed = hash(
        key.0 as i32,
        (key.0 >> 32) as i32,
        key.1.wrapping_mul(0x9e37_79b9),
    ) ^ hash(index as i32, 0, 0x5eed_7a4d);
    let mut planted = Vec::new();
    // Each planted position and the room it keeps, for the passes after it.
    let mut kept: Vec<(Vector2, f32)> = Vec::new();
    for (pass_index, pass) in passes.iter().enumerate() {
        let salt = seed.wrapping_add(pass_index as u32 * 0x1000);
        let first = [
            (min[0] / pass.spacing_m).floor() as i32,
            (min[1] / pass.spacing_m).floor() as i32,
        ];
        let last = [
            (max[0] / pass.spacing_m).ceil() as i32,
            (max[1] / pass.spacing_m).ceil() as i32,
        ];
        for j in first[1]..=last[1] {
            for i in first[0]..=last[0] {
                if unit(i, j, salt) >= pass.accept {
                    continue;
                }
                let jitter = |n: u32| (unit(i, j, salt.wrapping_add(n)) * 2.0 - 1.0) * JITTER;
                let local = [
                    (i as f32 + 0.5 + jitter(1)) * pass.spacing_m,
                    (j as f32 + 0.5 + jitter(2)) * pass.spacing_m,
                ];
                if !inside(local, &area.polygon) {
                    continue;
                }
                let pos = area.origin + area.basis_x * local[0] + area.basis_z * local[1];
                if kept
                    .iter()
                    .any(|&(at, room)| at.distance_to(pos) < room + pass.radius_m)
                {
                    continue;
                }
                let (di, dj) = (i.div_euclid(pass.drift), j.div_euclid(pass.drift));
                let pick =
                    (unit(di, dj, salt.wrapping_add(3)) * pass.presets.len() as f32) as usize;
                let Some(preset) = brush::preset(pass.presets[pick.min(pass.presets.len() - 1)])
                else {
                    continue;
                };
                let (species, variant) = preset.plant(i, j, salt.wrapping_add(4));
                // A generator scale, mapped into the preset's own band as the brush does.
                let (lo, hi) = brush::DEFAULT_SCALE;
                let scale = lo + unit(i, j, salt.wrapping_add(5)) * (hi - lo);
                let plant = Plant {
                    x: pos.x,
                    z: pos.y,
                    yaw: unit(i, j, salt.wrapping_add(6)) * std::f32::consts::TAU,
                    scale: preset.size(scale),
                    species,
                    variant,
                };
                let Some(accepted) = accept(plant) else {
                    continue;
                };
                planted.push(accepted);
                kept.push((pos, pass.radius_m));
            }
        }
    }
    planted
}

// The garden members a kind plants, with their shares (round V41c, `docs/parcels.md` 21.35): an
// apple tree by a draw of 100 (the old tree 50, the leaning 25, the young 25), a currant row by
// a draw of 4 (the mature bush 3, the young 1). The first of each is the family's default: a
// member not imported falls to it, and with the default not imported the kind plants nothing.
const APPLE_MEMBERS: &[(&str, u32)] = &[
    ("omenapuu_vanha", 50),
    ("omenapuu_kalteva", 25),
    ("omenapuu_nuori", 25),
];
const CURRANT_MEMBERS: &[(&str, u32)] = &[("punaherukka", 3), ("punaherukka_nuori", 1)];

// The biased pin of the member of `members` a draw `d` (below the shares' sum) names, else of the
// default, by `imported` (a member's pin when it is imported: `garden_variant`); `None` when
// neither is imported. O(members).
fn garden_pick(
    members: &[(&'static str, u32)],
    mut d: u32,
    imported: impl Fn(&str) -> Option<u8>,
) -> Option<u8> {
    let named = members.iter().find(|&&(_, share)| {
        let hit = d < share;
        d = d.saturating_sub(share);
        hit
    });
    named
        .and_then(|&(name, _)| imported(name))
        .or_else(|| imported(members[0].0))
}

// The imported garden member's biased pin (`garden_variant`).
fn imported_pin(name: &str) -> Option<u8> {
    garden_variant(name).map(|(variant, _)| variant)
}

// A garden plant's room, the disc around its stem no wild plant's stem may stand in: a garden
// member's crown radius at its scale (half its crown's wider width), else the large tree's.
fn garden_room(plant: &Plant) -> f32 {
    garden_member(plant.species, plant.variant)
        .map_or(TREE_RADIUS_M, |member| member.spacing_m * plant.scale)
}

/// The one place a garden kind becomes what is planted: the vegetation's plant at the world
/// point `(x, z)` and its own room (no wild plant's stem within it), from the plan's `pick` and
/// its row's `row` (`garden::row_pick`); or `None`, planned and not planted. The large tree is
/// one of the canopy's yard forms the scattered trees' mix (brush preset 9) plants, by its
/// weights: the yard birch (`birch_2`, broadleaf variants 3 and 7) 45 in 55, the yard spruce
/// (`spruce_2`, conifer variant 8) 10 in 55 (aspen has no yard form; the third pine model is a
/// young edge pine); at mature size, scale 1.10 to 1.30 in steps of 0.01 (the yard birch's
/// 17.5 m model 19.3 to 22.8 m tall); turned by a whole degree. An apple tree is a member of
/// `APPLE_MEMBERS` by `pick % 100`, a currant row's every bush the member of `CURRANT_MEMBERS` by
/// `row % 4` (round V41c, `VEG-41`): turned by one of the props' 24 turns of 15 degrees
/// (`(pick >> 8) % 24`), at scale 0.90 to 1.10 in steps of 0.01 (`(pick >> 16) % 21`). O(1).
fn garden_form(kind: GardenKind, pick: u32, row: u32, x: f32, z: f32) -> Option<(Plant, f32)> {
    match kind {
        GardenKind::Tree => {
            let (species, variant) = if pick % 55 < 45 {
                (1, [3, 7][(pick >> 8) as usize % 2])
            } else {
                (0, 8)
            };
            let plant = Plant {
                x,
                z,
                yaw: ((pick >> 12) % 360) as f32 * std::f32::consts::TAU / 360.0,
                scale: 1.10 + ((pick >> 21) % 21) as f32 / 100.0,
                species,
                // a stored pin is one past the model's variant
                variant: variant + 1,
            };
            Some((plant, TREE_RADIUS_M))
        }
        GardenKind::Apple | GardenKind::Currant => {
            let variant = match kind {
                GardenKind::Apple => garden_pick(APPLE_MEMBERS, pick % 100, imported_pin),
                _ => garden_pick(CURRANT_MEMBERS, row % 4, imported_pin),
            }?;
            let plant = Plant {
                x,
                z,
                yaw: ((pick >> 8) % TURNS.len() as u32) as f32 * std::f32::consts::TAU
                    / TURNS.len() as f32,
                scale: 0.90 + ((pick >> 16) % 21) as f32 / 100.0,
                species: 2,
                variant,
            };
            Some((plant, garden_room(&plant)))
        }
    }
}

// Whether a wild plant of either layer, as a patch's fetch draws it, has its stem within `room`
// of `at`. O(cells within the room) generator evaluations.
fn wild_within(core: &SimCore, at: Vector2, room: f32) -> bool {
    [VegetationLayer::Canopy, VegetationLayer::Understory]
        .into_iter()
        .any(|layer| {
            let (step, salt) = grid(core, layer);
            let first = cell_at(at - Vector2::splat(room), layer, step);
            let last = cell_at(at + Vector2::splat(room), layer, step);
            (first.z..=last.z).any(|z| {
                (first.x..=last.x).any(|x| {
                    let cell = VegetationCell { layer, x, z };
                    !core.vegetation_edits.cell(cell).0
                        && evaluate_cell(core, cell, step, salt)
                            .is_some_and(|p| Vector2::new(p.x, p.z).distance_to(at) < room)
                })
            })
        })
}

// The planting's own tests of a garden plant, as a brushed plant's where they are stricter: the
// authored site test (`AddRefusal` as its code), the class's spacing (`Occupied`), and no wild
// plant within its room (code 0).
fn check_garden(core: &SimCore, plant: &Plant, room: f32) -> Result<(), u8> {
    placement::check_authored_site(core, plant, 1.0).map_err(|r| r as u8)?;
    if placement::occupied(core, plant) {
        return Err(placement::AddRefusal::Occupied as u8);
    }
    if wild_within(core, Vector2::new(plant.x, plant.z), room) {
        return Err(0);
    }
    Ok(())
}

/// Plants the garden of the house of `key` on its generated plot (`YardEvent::Border`: its
/// placement, the undo of its removal, a level change, an asset reload, a road edit that moved
/// its attachment): what its record held goes first (a plant the player removed is simply not
/// found), then the plan with its props (planned before it) as they stand, each place planted
/// where the planting's tests pass and recorded under the yard's key. A plot that takes no
/// garden plants nothing. A load plants nothing: the plants and the record are saved. Returns
/// the plan. `O(n + s)` for the frame, the plan's tries and each try's site, spacing and room
/// tests; at most seven plants.
pub(super) fn plant_garden(core: &mut SimCore, key: YardKey, layout: &PatchLayout) -> GardenPlan {
    #[cfg(test)]
    if GARDENS_OFF.get() {
        return GardenPlan::default();
    }
    if let Some(was) = core.vegetation_edits.take_yard_planting(key) {
        for (cell, plant) in was {
            core.vegetation_edits.remove_added(cell, |other| {
                (*other == plant).then(|| layout.key(plant.x, plant.z))
            });
        }
    }
    let mut scratch = std::mem::take(&mut core.lot_fences.scratch);
    let (mut plan, mut planted, mut count) = (GardenPlan::default(), [None; 7], 0);
    if let Some(house) = super::yard_props::house_of(core, key) {
        let frame = yard_frame(house.polygon, house.saved, house.plots, house.form, &mut scratch);
        // the edges that front a street, as the border reads them (a row stands further in)
        let mut front = Vec::new();
        frontage_of(&core.parcels, house.polygon, &mut front);
        scratch.set_front(&front);
        let props = (core.lot_fences.yards.get(&key.0))
            .filter(|y| y.generation == key.1)
            .map_or(YardPlan::default(), |y| y.plan);
        let inputs = GardenInputs::of(
            &scratch,
            house.plots.layout(house.form).building(),
            &props,
            house.saved,
            house.form.byte(),
        );
        let (cell_m, _) = grid(core, VegetationLayer::Canopy);
        let row = row_pick(inputs.value);
        plan_garden(
            &inputs,
            |kind, at, pick| {
                let [x, z] = frame.to_world(at).map(|v| v as f32);
                let Some((plant, room)) = garden_form(kind, pick, row, x, z) else {
                    return Ok(());
                };
                check_garden(core, &plant, room)?;
                let cell = cell_at(Vector2::new(x, z), VegetationLayer::Canopy, cell_m);
                planted[count] = Some((cell, plant));
                count += 1;
                Ok(())
            },
            &mut plan,
        );
    }
    core.lot_fences.scratch = scratch;
    let planted: Vec<_> = planted.into_iter().flatten().collect();
    for &(cell, plant) in &planted {
        core.vegetation_edits.add(cell, plant);
        core.vegetation_edits
            .bump_patch(layout.key(plant.x, plant.z));
    }
    core.vegetation_edits.record_yard_planting(key, planted);
    #[cfg(test)]
    core.lot_fences.gardens.insert(key, plan);
    plan
}

/// Whether the yard of `key` is a garden whose house of that build stands: a refresh of its
/// border (a neighbour's removal lays it again) keeps the plants; its own border event plants
/// them again whole. O(1).
pub(super) fn garden_stands(core: &SimCore, key: YardKey) -> bool {
    super::yard_props::house_of(core, key).is_some()
}

#[cfg(test)]
thread_local! {
    // Whether `plant_garden` plants nothing on this thread (tests: what the props alone add).
    static GARDENS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with no garden planted on this thread (tests: the props' own bars of round P13x,
/// whose save is compared with and without the props, while the garden keeps clear of them).
#[cfg(test)]
pub(crate) fn with_gardens_off<T>(f: impl FnOnce() -> T) -> T {
    GARDENS_OFF.set(true);
    let out = f();
    GARDENS_OFF.set(false);
    out
}

/// The garden plants standing (each record of a standing house's garden, its plants still in the
/// vegetation) and of them those with a wild plant's stem within their room, each plant's own
/// (tests: bars P13y-4 and V41c-4 ask none). O(garden plants x cells within a room).
#[cfg(test)]
pub(crate) fn wild_in_gardens(core: &SimCore) -> [usize; 2] {
    let mut out = [0, 0];
    for (&key, plants) in core.vegetation_edits.yard_planting() {
        if !garden_stands(core, key) {
            continue;
        }
        for &(cell, plant) in plants {
            if !core.vegetation_edits.cell(cell).1.contains(&plant) {
                continue;
            }
            out[0] += 1;
            out[1] += usize::from(wild_within(
                core,
                Vector2::new(plant.x, plant.z),
                garden_room(&plant),
            ));
        }
    }
    out
}

/// The wild trees the generator draws with their stems in the box `[min, max]` (metres; tests:
/// the instances the gardens add against a town's trees). O(canopy cells of the box).
#[cfg(test)]
pub(crate) fn wild_trees_in(core: &SimCore, min: Vector2, max: Vector2) -> usize {
    let (step, salt) = grid(core, VegetationLayer::Canopy);
    let (first, last) = (
        cell_at(min, VegetationLayer::Canopy, step),
        cell_at(max, VegetationLayer::Canopy, step),
    );
    let mut trees = 0;
    for z in first.z..=last.z {
        for x in first.x..=last.x {
            let cell = VegetationCell {
                layer: VegetationLayer::Canopy,
                x,
                z,
            };
            trees += usize::from(
                !core.vegetation_edits.cell(cell).0
                    && evaluate_cell(core, cell, step, salt).is_some_and(|p| {
                        (min.x..=max.x).contains(&p.x) && (min.y..=max.y).contains(&p.z)
                    }),
            );
        }
    }
    trees
}

/// The last garden plan made for `key` (tests). O(1).
#[cfg(test)]
pub(crate) fn garden_plan(core: &SimCore, key: YardKey) -> Option<GardenPlan> {
    core.lot_fences.gardens.get(&key).copied()
}

fn bounds(polygon: &[[f32; 2]]) -> Option<([f32; 2], [f32; 2])> {
    if polygon.len() < 3 {
        return None;
    }
    Some(polygon.iter().fold(
        ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]),
        |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        },
    ))
}

// Even-odd point in polygon.
fn inside(p: [f32; 2], polygon: &[[f32; 2]]) -> bool {
    let mut inside = false;
    for (i, &a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
        {
            inside = !inside;
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::buildings::allocator::yard::{YardEvent, YardHedgeRowWorld};

    /// Round V41c, item 3: the members a garden kind plants by its draw. With every member
    /// imported, a currant row is the mature bush 3 draws in 4 and the young 1, an apple tree the
    /// old 50 in 100, the leaning 25, the young 25; a member not imported falls to its family's
    /// default; the default not imported, the kind plants nothing. Every member is imported today,
    /// each at its slot's pin.
    #[test]
    fn a_garden_kind_plants_its_members_by_their_shares() {
        let share = |members: &[(&'static str, u32)], draws: u32, imported: &dyn Fn(&str) -> Option<u8>| {
            let mut got = std::collections::BTreeMap::new();
            for d in 0..draws {
                *got.entry(garden_pick(members, d, imported)).or_insert(0) += 1;
            }
            got.into_iter().collect::<Vec<_>>()
        };
        let all = |name: &str| (CURRANT_MEMBERS.iter().chain(APPLE_MEMBERS))
            .position(|&(m, _)| m == name)
            .map(|i| i as u8 + 1);
        assert_eq!(share(CURRANT_MEMBERS, 4, &all), [(Some(1), 3), (Some(2), 1)]);
        assert_eq!(share(APPLE_MEMBERS, 100, &all), [(Some(3), 50), (Some(4), 25), (Some(5), 25)]);
        let no_young = |name: &str| all(name).filter(|_| name != "punaherukka_nuori");
        assert_eq!(share(CURRANT_MEMBERS, 4, &no_young), [(Some(1), 4)]);
        let no_default = |name: &str| all(name).filter(|_| name != "omenapuu_vanha");
        assert_eq!(share(APPLE_MEMBERS, 100, &no_default), [(None, 50), (Some(4), 25), (Some(5), 25)]);
        assert_eq!(share(CURRANT_MEMBERS, 4, &|_: &str| None), [(None, 4)]);
        // today's members: the currants in slots 0 and 1, the apple trees in slots 2 to 4
        let first = crate::simulation::vegetation::edits::GARDEN_FIRST_VARIANT + 1;
        assert_eq!(share(CURRANT_MEMBERS, 4, &imported_pin), [(Some(first), 3), (Some(first + 1), 1)]);
        assert_eq!(
            share(APPLE_MEMBERS, 100, &imported_pin),
            [(Some(first + 2), 50), (Some(first + 3), 25), (Some(first + 4), 25)]
        );
        // the form: a whole turn of the props' 24, a scale of 0.90 to 1.10, the room its crown;
        // row 0 is a mature currant, and the picks' draws of 100 (0, 60, 95) name each apple tree
        for (pick, tree) in [(0u32, first + 2), (0x00FF_FF00, first + 3), (u32::MAX, first + 4)] {
            let (plant, room) = garden_form(GardenKind::Currant, pick, 0, 1.0, 2.0).unwrap();
            assert_eq!(plant.variant, first);
            assert!((0.899..=1.101).contains(&plant.scale), "{}", plant.scale);
            assert_eq!(room, garden_member(2, first).unwrap().spacing_m * plant.scale);
            let (apple, _) = garden_form(GardenKind::Apple, pick, 0, 1.0, 2.0).unwrap();
            assert_eq!(apple.variant, tree);
        }
    }

    #[test]
    fn spawned_yard_placements_keep_their_original_bits() {
        let mut core = crate::nodes::simulation_node::fixtures::vegetation_test_core(Default::default());
        core.vegetation.config.enabled = false;
        let key = (0x1234_5678_9abc_def0, 7);
        core.allocator.pending_yards.push(YardEvent::Placed {
            key,
            hedge: Some(crate::assets::asset::YardHedgeKind::Clipped),
            rows: vec![
                YardHedgeRowWorld {
                    from: Vector2::new(-20.0, -20.0),
                    to: Vector2::new(20.0, -20.0),
                    join_from: true,
                    join_to: true,
                },
                YardHedgeRowWorld {
                    from: Vector2::new(20.0, -20.0),
                    to: Vector2::new(20.0, 20.0),
                    join_from: true,
                    join_to: true,
                },
            ],
            planting: [YardPlantKind::Mixed, YardPlantKind::Flowers]
                .into_iter()
                .map(|plants| YardPlantingArea {
                    plants,
                    polygon: vec![[-18.0, -18.0], [18.0, -18.0], [18.0, 18.0], [-18.0, 18.0]],
                    origin: Vector2::ZERO,
                    basis_x: Vector2::RIGHT,
                    basis_z: Vector2::DOWN,
                })
                .collect(),
        });
        placement::publish_yards(&mut core);
        let hedges = core.vegetation_edits.take_yard_hedge(key).unwrap();
        let plants = core.vegetation_edits.take_yard_planting(key).unwrap();
        let mut fingerprint = 0xcbf29ce484222325u64;
        for (cell, plant) in hedges.iter().chain(&plants) {
            for word in [
                cell.x as u32,
                cell.z as u32,
                plant.x.to_bits(),
                plant.z.to_bits(),
                plant.yaw.to_bits(),
                plant.scale.to_bits(),
                plant.species as u32,
                plant.variant as u32,
            ] {
                for byte in word.to_le_bytes() {
                    fingerprint = (fingerprint ^ u64::from(byte)).wrapping_mul(0x100000001b3);
                }
            }
        }
        assert_eq!(
            (hedges.len(), plants.len(), fingerprint),
            (81, 904, 800_833_905_571_419_450)
        );
    }

    // FNV-1a over what `kind` plants on a 36 m square under each key of `keys`.
    fn kind_hash(kind: YardPlantKind, keys: std::ops::Range<u64>) -> (usize, u64) {
        let area = YardPlantingArea {
            plants: kind,
            polygon: vec![[-18.0, -18.0], [18.0, -18.0], [18.0, 18.0], [-18.0, 18.0]],
            origin: Vector2::new(300.0, -200.0),
            basis_x: Vector2::RIGHT,
            basis_z: Vector2::DOWN,
        };
        let (mut count, mut hash) = (0, 0xcbf29ce484222325u64);
        for key in keys {
            for plant in plan_area((key, 3), key as usize % 5, &area, Some) {
                count += 1;
                for word in [
                    plant.x.to_bits(),
                    plant.z.to_bits(),
                    plant.yaw.to_bits(),
                    plant.scale.to_bits(),
                    plant.species.into(),
                    plant.variant.into(),
                ] {
                    hash = (hash ^ u64::from(word)).wrapping_mul(0x100000001b3);
                }
            }
        }
        (count, hash)
    }

    /// `VEG-45`: a small-trees area grows the garden's three apple trees and yard shrubs only,
    /// none over 6 m, no shrub under a crown, the same ones each time.
    #[test]
    fn small_trees_are_apple_trees_and_shrubs() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/assets/models/vegetation/garden/garden.json"
        );
        let garden: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let height = |name: &str| {
            let members = garden["members"].as_array().unwrap();
            let member = members.iter().find(|m| m["name"] == name).unwrap();
            member["height_m"].as_f64().unwrap() as f32
        };
        // lilac to juniper, as stored pins; the lilac, the tallest, is 4.7 m at scale 1.35
        let shrubs = 7..=12;
        let area = YardPlantingArea {
            plants: YardPlantKind::SmallTrees,
            polygon: vec![[-18.0, -18.0], [18.0, -18.0], [18.0, 18.0], [-18.0, 18.0]],
            origin: Vector2::ZERO,
            basis_x: Vector2::RIGHT,
            basis_z: Vector2::DOWN,
        };
        let mut apples = std::collections::BTreeMap::new();
        let mut shrub_count = 0;
        for key in 0..64 {
            let plants = plan_area((key, 0), 0, &area, Some);
            assert_eq!(plants, plan_area((key, 0), 0, &area, Some));
            for plant in &plants {
                assert_eq!(plant.species, 2);
                assert!(plant.scale <= 1.101, "{}", plant.scale);
                if let Some(member) = garden_member(plant.species, plant.variant) {
                    assert!(member.name.starts_with("omenapuu"), "{}", member.name);
                    assert!(height(member.name) * plant.scale < 6.0);
                    *apples.entry(member.name).or_insert(0) += 1;
                    let at = Vector2::new(plant.x, plant.z);
                    assert!(plants.iter().all(|other| {
                        !shrubs.contains(&other.variant)
                            || at.distance_to(Vector2::new(other.x, other.z)) >= 2.7
                    }));
                } else {
                    assert!(shrubs.contains(&plant.variant), "{}", plant.variant);
                    shrub_count += 1;
                }
            }
        }
        let trees: i32 = apples.values().sum();
        assert_eq!(apples.len(), 3, "{apples:?}");
        // 1296 m² a yard: 36 grid cells at 0.6, less what keeps 4 m apart
        assert!((64 * 14..=64 * 23).contains(&trees), "{apples:?}");
        assert!((64 * 8..trees).contains(&shrub_count), "{shrub_count} {apples:?}");
    }

    /// `VEG-45`: the kinds before the small trees plant what they planted before it, bit for bit
    /// (recorded on `int-7` before the change; the two kinds with perennials again without the
    /// phlox, the same number of plants).
    #[test]
    fn the_first_four_kinds_keep_their_plants() {
        let got = YardPlantKind::ALL[..4].iter().map(|&kind| kind_hash(kind, 0..64));
        let recorded = [
            (1626, 3_794_291_532_617_936_295),
            (5467, 16_383_968_387_403_624_158),
            (19268, 1_579_887_098_147_429_547),
            (44333, 9_213_817_825_698_033_243),
        ];
        assert_eq!(got.collect::<Vec<_>>(), recorded);
    }
}

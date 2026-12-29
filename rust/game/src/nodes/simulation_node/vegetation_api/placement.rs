// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded brush proposals and class-local occupancy over the existing edit cells.

use super::*;
use crate::simulation::buildings::allocator::yard::{self, YardEvent};
use crate::simulation::vegetation::edits::{CanopyKind, SEED_VARIANT_COUNTS, canopy_model, garden_member};
use brush::{BrushPreset, DEFAULT_SCALE, HEDGE_PRESET, PlantClass};

/// Read-only inputs to hedge planning, supplied by the live world or an isolated flat lot.
/// Cell lookup retains the vegetation store's existing expected O(1) index.
pub(super) trait HedgeSite {
    /// Canopy owner-cell size and generator salt.
    fn hedge_grid(&self) -> (f32, u32);
    /// Authored plants in stable storage order for one canopy cell.
    fn hedge_cell(&self, cell: VegetationCell) -> &[Plant];
    /// Whether the plant's sampled footprint is clear of walls, paving, roads and water.
    fn hedge_clear(&self, plant: &Plant) -> bool;
}

impl HedgeSite for SimCore {
    fn hedge_grid(&self) -> (f32, u32) {
        grid(self, VegetationLayer::Canopy)
    }

    fn hedge_cell(&self, cell: VegetationCell) -> &[Plant] {
        self.vegetation_edits.cell(cell).1
    }

    fn hedge_clear(&self, plant: &Plant) -> bool {
        authored_clear(self, plant)
    }
}

/// Shared exclusion predicate, caching the proposal's class and spacing outside neighbor loops.
pub(super) fn plant_conflicts(plant: &Plant) -> impl Fn(&Plant) -> bool + Copy + '_ {
    let class = PlantClass::of(plant.species, plant.variant);
    conflicts_within(plant, class, brush::plant_spacing(plant.species, plant.variant))
}

fn conflicts_within(
    plant: &Plant,
    class: PlantClass,
    radius: f32,
) -> impl Fn(&Plant) -> bool + Copy + '_ {
    move |other| {
        PlantClass::of(other.species, other.variant) == class
            && (other.x - plant.x).powi(2) + (other.z - plant.z).powi(2) < radius * radius
    }
}

/// Clearance radius for an authored plant, including the reduced tree radius in yard areas.
fn authored_radius(class: PlantClass, in_planting: bool) -> f32 {
    match class {
        PlantClass::Tree if in_planting => YARD_TREE_CLEAR_RADIUS_M,
        PlantClass::Landscape => LANDSCAPE_CLEAR_RADIUS_M,
        PlantClass::Tree => CANOPY_CLEAR_RADIUS_M,
        _ => 2.5,
    }
}

/// Clearance radius of `plant`, in the game and in the editor's preview: the disc of a garden
/// plant's own stems (its sidecar's `stem`), else its class's ([`authored_radius`]). O(1).
pub(super) fn plant_clear_radius(plant: &Plant, in_planting: bool) -> f32 {
    garden_member(plant.species, plant.variant).map_or_else(
        || authored_radius(PlantClass::of(plant.species, plant.variant), in_planting),
        |member| member.clear_radius_m,
    )
}

const ATTEMPTS: usize = 2;

// Candidate identity is (class, signed cell x/z, attempt). All properties have distinct salts.
fn dart(x: i32, z: i32, attempt: usize, class: PlantClass, seed: u32) -> (Plant, u32) {
    let salt = layer_base(128 + class as u32 * 64 + attempt as u32 * 16, seed);
    let step = class.spacing() * std::f32::consts::FRAC_1_SQRT_2;
    (
        Plant {
            x: (x as f32 + unit(x, z, salt.wrapping_add(1))) * step,
            z: (z as f32 + unit(x, z, salt.wrapping_add(2))) * step,
            yaw: unit(x, z, salt.wrapping_add(3)) * std::f32::consts::TAU,
            scale: 0.75 + unit(x, z, salt.wrapping_add(4)) * 0.6,
            species: 0,
            variant: VARIANT_FROM_SEED,
        },
        salt,
    )
}

// The outer fifth fades with smoothstep. The threshold is fixed per dart, so stamps do not
// reroll density. A later stamp can expose a previous edge to its full interior influence.
fn influence(plant: &Plant, pos: Vector2, radius: f32) -> f32 {
    if radius == 0.0 {
        return if in_disc(plant, pos, radius) {
            1.0
        } else {
            0.0
        };
    }
    let distance = ((plant.x - pos.x).powi(2) + (plant.z - pos.y).powi(2)).sqrt();
    let t = ((radius - distance) / (radius * 0.2)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Uses species clearance while keeping the authored canopy owner cell.
pub(super) fn authored_clear(core: &impl VegetationWorld, plant: &Plant) -> bool {
    check_authored_site(core, plant, 1.0).is_ok()
}

pub(super) fn check_authored_site(
    core: &impl VegetationWorld,
    plant: &Plant,
    footprint_scale: f32,
) -> Result<(), AddRefusal> {
    let class = PlantClass::of(plant.species, plant.variant);
    if plant.species != SPECIES_ROCK as u8
        && bedrock::reserved(core, Vector2::new(plant.x, plant.z))
    {
        return Err(AddRefusal::Occupied);
    }
    let in_planting =
        class == PlantClass::Tree && core.in_yard_planting(Vector2::new(plant.x, plant.z));
    let relief = match class {
        PlantClass::Tree => 3.0,
        PlantClass::Landscape | PlantClass::Garden => 1.0,
        _ => 1.6,
    };
    let radius = plant_clear_radius(plant, in_planting);
    check_site(
        core,
        plant.x,
        plant.z,
        radius * footprint_scale,
        relief,
        true,
    )?;
    if class == PlantClass::Tree && !in_planting && !tree_clearance::clear(core, plant.x, plant.z) {
        return Err(AddRefusal::TreeSetback);
    }
    Ok(())
}

// Both layers can own authored plants. Generated neighbors are evaluated locally and honor
// tombstones; hidden authored entries reserve their space because they can become visible again.
pub(super) fn occupied(core: &SimCore, plant: &Plant) -> bool {
    occupied_at_scale(core, plant, 1.0)
}

fn occupied_at_scale(core: &SimCore, plant: &Plant, footprint_scale: f32) -> bool {
    let class = PlantClass::of(plant.species, plant.variant);
    let radius = brush::plant_spacing(plant.species, plant.variant) * footprint_scale;
    let pos = Vector2::new(plant.x, plant.z);
    let conflicts = conflicts_within(plant, class, radius);
    for layer in [VegetationLayer::Canopy, VegetationLayer::Understory] {
        let (step, salt) = grid(core, layer);
        let first = cell_at(pos - Vector2::splat(radius), layer, step);
        let last = cell_at(pos + Vector2::splat(radius), layer, step);
        for z in first.z..=last.z {
            for x in first.x..=last.x {
                let cell = VegetationCell { layer, x, z };
                let (removed, added) = core.vegetation_edits.cell(cell);
                if added.iter().any(conflicts) {
                    return true;
                }
                if !removed
                    && layer == class.clearance_layer()
                    && generated_candidate(core, cell, step, salt)
                        .filter(conflicts)
                        .is_some_and(|p| placement_clear(core, p.x, p.z, layer))
                {
                    return true;
                }
            }
        }
    }
    false
}

/// The generator's plants that stand in this plant's way, for a caller that removes them.
pub(super) fn generated_in_the_way(core: &SimCore, plant: &Plant) -> Vec<(VegetationCell, Plant)> {
    let class = PlantClass::of(plant.species, plant.variant);
    let radius = brush::plant_spacing(plant.species, plant.variant);
    let pos = Vector2::new(plant.x, plant.z);
    let conflicts = conflicts_within(plant, class, radius);
    let layer = class.clearance_layer();
    let (step, salt) = grid(core, layer);
    let first = cell_at(pos - Vector2::splat(radius), layer, step);
    let last = cell_at(pos + Vector2::splat(radius), layer, step);
    (first.z..=last.z)
        .flat_map(|z| (first.x..=last.x).map(move |x| VegetationCell { layer, x, z }))
        .filter(|&cell| !core.vegetation_edits.cell(cell).0)
        .filter_map(|cell| Some((cell, generated_candidate(core, cell, step, salt)?)))
        .filter(|(_, other)| conflicts(other))
        .collect()
}

/// Point placement refusal codes shared with the vegetation tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum AddRefusal {
    /// The preset index is unknown.
    InvalidPreset = 1,
    /// The position is outside the usable map, including its margin.
    OutsideMap,
    /// A footprint sample is under visible water.
    Water,
    /// A footprint sample differs too much in height from the centre.
    UnevenGround,
    /// A footprint sample hits a road, paving, building or worked field.
    BuiltSurface,
    /// The tree would be too close to an exposed walkway or street light.
    TreeSetback,
    /// A same-class plant already reserves the space.
    Occupied,
}

/// A point request validated before either caller prepares or reads site queries.
pub(super) struct PointAdd {
    pos: Vector2,
    preset: &'static BrushPreset,
}

impl PointAdd {
    /// Rejects bridge inputs that cannot produce a candidate.
    pub(super) fn new(core: &SimCore, pos: Vector2, option: i64) -> Result<Self, AddRefusal> {
        let preset = preset(option).ok_or(AddRefusal::InvalidPreset)?;
        if !valid_disc(core, pos, 0.0) {
            return Err(AddRefusal::OutsideMap);
        }
        Ok(Self { pos, preset })
    }

    /// Validates a held point request, reserving hedge presets for the line tool.
    pub(super) fn for_pick(core: &SimCore, pos: Vector2, option: i64) -> Result<Self, AddRefusal> {
        let request = Self::new(core, pos, option)?;
        if request.preset.is_hedge() {
            return Err(AddRefusal::InvalidPreset);
        }
        Ok(request)
    }
}

/// Plans a point add against ready site queries without changing the world. A refused plan
/// retains its candidate for drawing the ghost.
pub(super) fn plan_add(
    core: &SimCore,
    PointAdd { pos, preset }: PointAdd,
) -> Result<(VegetationCell, Plant), (AddRefusal, Plant)> {
    let (cell_m, salt) = grid(core, VegetationLayer::Canopy);
    let cell = cell_at(pos, VegetationLayer::Canopy, cell_m);
    let [_, _, yaw, scale] = candidate(cell.x, cell.z, cell_m, salt);
    let (species, variant) = preset.plant(cell.x, cell.z, salt);
    let plant = Plant {
        x: pos.x,
        z: pos.y,
        yaw,
        scale: preset.size(scale),
        species,
        variant,
    };
    check_point(core, cell, plant, 1.0)
}

// Five evenly spaced steps, including the endpoints.
const LAST_SIZE_STEP: i64 = 4;
const PICK_SALT: u32 = 0xB43F_9A2D;
const MAX_CONIFER_SCALE: f64 = 1.3;
// Biased pins for the young (9.6 m) and mature (21.3 m) pine, across palette variants.
// The other mature form is 19.9 m and would exceed 1.3× at the 28 m step.
const YOUNG_PINE_PINS: [u8; 2] = [4, 8];
const MATURE_PINE_PINS: [u8; 3] = [1, 5, 10];
// The two smaller spruces stop at 16 m and 18 m, so the 22 m and 28 m steps take the tall one.
const TALL_SPRUCE_PIN: u8 = 3;

/// Plans a held plant with a position-independent appearance. Checks the selected class and
/// scale against ready site queries in O(A + S) for local authored entries and site candidates.
pub(super) fn plan_add_pick(
    core: &SimCore,
    PointAdd { pos, preset }: PointAdd,
    pick: u32,
    size_step: i64,
) -> Result<(VegetationCell, Plant), (AddRefusal, Plant)> {
    let (cell_m, _) = grid(core, VegetationLayer::Canopy);
    let cell = cell_at(pos, VegetationLayer::Canopy, cell_m);
    let seed = pick as i32;
    let (species, mut variant) = preset.plant(seed, 0, PICK_SALT);
    if variant == VARIANT_FROM_SEED {
        // Pin even generator-style presets; every bush preset names its own forms.
        let count = SEED_VARIANT_COUNTS[species as usize];
        variant = (hash(seed, 0, PICK_SALT.wrapping_add(9)) % u32::from(count)) as u8 + 1;
    }
    let step = size_step.clamp(0, LAST_SIZE_STEP);
    let scale = if let Some((kind, mut model_height)) =
        canopy_model(usize::from(species), usize::from(variant - 1))
    {
        // Pine and spruce share a band, as do birch and aspen; the low grey alder and the rowan have their own.
        let conifer = species == SPECIES_CONIFER as u8;
        let increment = match kind {
            CanopyKind::Pine | CanopyKind::Spruce => 6,
            CanopyKind::Birch | CanopyKind::Aspen => 5,
            CanopyKind::Alder => 3,
            CanopyKind::Rowan => 2,
            CanopyKind::Snag => 3,
        };
        let height = (4 + step * increment) as f32;
        if kind == CanopyKind::Pine {
            let young_height = canopy_model_height_m(0, usize::from(YOUNG_PINE_PINS[0] - 1))
                .expect("young pine pin");
            let pins: &[u8] = if f64::from(height) <= MAX_CONIFER_SCALE * f64::from(young_height) {
                &YOUNG_PINE_PINS
            } else {
                &MATURE_PINE_PINS
            };
            let choice = hash(seed, 0, PICK_SALT.wrapping_add(11)) as usize;
            variant = pins[choice % pins.len()];
            model_height = canopy_model_height_m(0, usize::from(variant - 1)).expect("pine pin");
        } else if kind == CanopyKind::Spruce
            && f64::from(height) > MAX_CONIFER_SCALE * f64::from(model_height)
        {
            variant = TALL_SPRUCE_PIN;
            model_height = canopy_model_height_m(0, usize::from(variant - 1)).expect("spruce pin");
        }
        let mut scale = height / model_height;
        if conifer {
            scale = scale.min(MAX_CONIFER_SCALE as f32);
        }
        // Keep the largest step within the draw band and the conifer scale ceiling after rounding.
        if (conifer && f64::from(scale) > MAX_CONIFER_SCALE)
            || (step == LAST_SIZE_STEP
                && f64::from(scale) * f64::from(model_height) > f64::from(height))
        {
            scale.next_down()
        } else {
            scale
        }
    } else {
        let fraction = step as f32 / LAST_SIZE_STEP as f32;
        preset.size(DEFAULT_SCALE.0 + fraction * (DEFAULT_SCALE.1 - DEFAULT_SCALE.0))
    };
    let plant = Plant {
        x: pos.x,
        z: pos.y,
        yaw: unit(seed, 0, PICK_SALT.wrapping_add(3)) * std::f32::consts::TAU,
        scale,
        species,
        variant: variant | FIXED_LOOK,
    };
    check_point(core, cell, plant, scale)
}

fn check_point(
    core: &SimCore,
    cell: VegetationCell,
    plant: Plant,
    footprint_scale: f32,
) -> Result<(VegetationCell, Plant), (AddRefusal, Plant)> {
    // The world keeps at least the ordinary authored clearance when it gathers this plant.
    check_authored_site(core, &plant, footprint_scale.max(1.0))
        .map_err(|reason| (reason, plant))?;
    if occupied_at_scale(core, &plant, footprint_scale) {
        return Err((AddRefusal::Occupied, plant));
    }
    Ok((cell, plant))
}

fn add_with_plan(
    core: &mut SimCore,
    pos: Vector2,
    request: Result<PointAdd, AddRefusal>,
    plan: impl FnOnce(&SimCore, PointAdd) -> Result<(VegetationCell, Plant), (AddRefusal, Plant)>,
) -> bool {
    let Ok(request) = request else {
        return false;
    };
    prepare_edit(core);
    let Ok((cell, plant)) = plan(core, request) else {
        return false;
    };
    let key = PatchLayout::new(core).key(pos.x, pos.y);
    let mut undo = VegetationEditUndo::for_stroke(0);
    undo.record_cell(cell, core.vegetation_edits.snapshot_cell(cell));
    undo.record_patch(key);
    core.vegetation_edits.add(cell, plant);
    core.vegetation_edits.bump_patch(key);
    core.push_vegetation_undo(undo);
    true
}

/// Places one explicit cell-seeded plant subject to the same occupancy as a brush.
pub(super) fn add_at(core: &mut SimCore, pos: Vector2, option: i64) -> bool {
    add_with_plan(core, pos, PointAdd::new(core, pos, option), plan_add)
}

/// Places the held plant after rechecking the footprint and occupancy used for its preview.
pub(super) fn add_pick_at(
    core: &mut SimCore,
    pos: Vector2,
    option: i64,
    pick: u32,
    step: i64,
) -> bool {
    add_with_plan(
        core,
        pos,
        PointAdd::for_pick(core, pos, option),
        |core, request| plan_add_pick(core, request, pick, step),
    )
}

/// Length of one hedge module along its row, in metres; tools/model_hedge.py builds each
/// module from -0.5 m to +0.5 m along its own X axis.
pub(super) const HEDGE_MODULE_M: f32 = 1.0;
/// Longest hedge one gesture lays, which bounds a call to 256 modules.
pub(super) const MAX_LINE_M: f32 = 256.0;
// Radius around a landscape plant's stem that must be open ground.
const LANDSCAPE_CLEAR_RADIUS_M: f32 = 0.3;
// Room a tree in a yard planting area keeps off walls, paving and roads.
const YARD_TREE_CLEAR_RADIUS_M: f32 = 1.5;

/// How far a drawn hedge end reaches for a hedge already standing, in metres.
pub(super) const HEDGE_SNAP_M: f32 = 1.25;
// Width of ground a module is planned to take: its stems and the denser half of its leaves. The
// outermost leaves of tools/model_hedge.py's body stand about 0.35 m past it on each side.
const HEDGE_WIDTH_M: f32 = 0.6;
// A face on another module's centreline is a joint, not an end. Inner faces of a row all are,
// because its modules are never more than one module length apart.
const HEDGE_FACE_TOLERANCE_M: f32 = 0.05;
// Rows closer to parallel than this, as |cos| of the angle between them, continue each other
// rather than meet, and need no fill at the joint.
const HEDGE_COLLINEAR_COS: f32 = 0.97;

/// How far across its row a yard hedge module counts a parallel hedge as its own: a neighbour's
/// hedge on or just beyond the shared lot line, so adjoining yards share one hedge between them.
pub(super) const YARD_SHARE_M: f32 = 2.5;

/// Lays hedge modules end to end from `from` to `to`, each facing along the row, and returns
/// how many it planted. An end drawn within `HEDGE_SNAP_M` of a hedge already standing moves
/// onto it, and where the rows meet at an angle the new one runs on to close the corner (see
/// `plan_row`). One undo step. O(L) in the row length.
pub(super) fn line_at(
    core: &mut SimCore,
    from: Vector2,
    to: Vector2,
    option: i64,
    stroke: i64,
) -> usize {
    let Some(preset) = preset(option) else {
        return 0;
    };
    if !preset.is_hedge() || !valid_disc(core, from, 0.0) || !valid_disc(core, to, 0.0) {
        return 0;
    }
    prepare_edit(core);
    let modules = plan_row(core, preset, from, to, [true, true], None);
    let layout = PatchLayout::new(core);
    let mut undo = VegetationEditUndo::for_stroke(stroke);
    for &(cell, plant) in &modules {
        undo.record_cell_with(cell, || core.vegetation_edits.snapshot_cell(cell));
        core.vegetation_edits.add(cell, plant);
        let key = layout.key(plant.x, plant.z);
        core.vegetation_edits.bump_patch(key);
        undo.record_patch(key);
    }
    core.push_vegetation_undo(undo);
    modules.len()
}

/// Lays the yard hedges and plants the yard planting areas of the buildings placed since the
/// last call, the border hedges of houses on generated plots (`yard_border`), and clears the
/// yards of the buildings removed, in the order the events came. A yard records what
/// it laid and planted under its key (`YardKey`); nothing a player placed is ever
/// recorded. Removal takes the hedge away only while every module still stands as laid, so a
/// yard whose hedge the player cut or rebuilt keeps what is left and nothing joined to it goes;
/// each planted plant still standing goes with its building. O(row length) per row, O(area /
/// spacing²) per planting area and O(n) per removed yard of n plants; nothing when no building
/// changed.
pub(crate) fn publish_yards(core: &mut SimCore) {
    if core.allocator.pending_yards.is_empty() || !super::painted_land::paint_readable(core) {
        return;
    }
    let events = std::mem::take(&mut core.allocator.pending_yards);
    prepare_sites(core);
    let layout = PatchLayout::new(core);
    for event in events {
        match event {
            YardEvent::Placed {
                key,
                hedge,
                mut rows,
                planting,
            } => {
                // A building on a built parcel lays its hedge and plants its areas from its
                // placing rectangle and pose as a lot does (`docs/parcels.md` section 18.4); the
                // rest of its parcel takes the open planting of painted land.
                if let Some(preset) = hedge.and_then(|_| preset(HEDGE_PRESET)) {
                    replan_street_sides(core, key, &mut rows);
                    // A built parcel's neighbour stands on a rectangle of its own, placed later or
                    // earlier, so no line is shared in advance: a yard laid beside a standing
                    // one lays nothing where that one's hedge runs within `YARD_SHARE_M` across
                    // its row, as two lots on a straight street share theirs (`plan_row`), on a
                    // curve too.
                    let mut laid = Vec::new();
                    // Row by row, so each row sees the ones before it and the corners join.
                    for row in rows {
                        let join = [row.join_from, row.join_to];
                        for (cell, plant) in
                            plan_row(core, preset, row.from, row.to, join, Some(YARD_SHARE_M))
                        {
                            core.vegetation_edits.add(cell, plant);
                            core.vegetation_edits
                                .bump_patch(layout.key(plant.x, plant.z));
                            laid.push((cell, plant));
                        }
                    }
                    core.vegetation_edits.record_yard_hedge(key, laid);
                }
                // After the hedge, so plants keep their room off it.
                let mut planted = Vec::new();
                for (index, area) in planting.iter().enumerate() {
                    planted.extend(super::yard_planting::plant_area(
                        core, key, index, area, &layout,
                    ));
                }
                core.vegetation_edits.record_yard_planting(key, planted);
            }
            // A house on a generated plot: its hedge on its parcel's border (round P13d).
            YardEvent::Border(key) => {
                super::yard_border::lay_border(core, key, &layout);
                // a house's yard props or another plot's lot props (round P13x, `PARCEL-92`)
                super::yard_props::plan_props(core, key);
                // then its garden, clear of the props (round P13y)
                super::yard_planting::plant_garden(core, key, &layout);
            }
            // A loaded plot's yard or lot props (round P13x, `PARCEL-92`): props are not saved.
            YardEvent::Props(key) => super::yard_props::plan_props(core, key),
            // A loaded industrial plot's fence (round P13v): fences are not saved.
            YardEvent::Fence(key) => {
                super::yard_border::plan_fence(core, key, false, &layout);
            }
            // a placed cemetery's rows (`PARCEL-98`): not saved either
            YardEvent::Graves(key) => super::yard_props::plan_graves(core, key),
            YardEvent::Removed(key) => remove_yard(core, key, &layout),
        }
    }
}

/// The removal of the yard of `key` (`YardEvent::Removed`): its hedge goes only while every
/// module still stands as laid, and each planted plant still standing goes. On a built parcel
/// the modules on a line a standing neighbour with a generated plot shares pass to its record
/// first (21.3 step 8); a border laid again keeps the edges the player cut, and a yard whose
/// building went lets the borders its hedge stood beside be laid again (round P13k,
/// `yard_border`). O(n) for its n plants, and the border work of those two cases.
pub(super) fn remove_yard(core: &mut SimCore, key: yard::YardKey, layout: &PatchLayout) {
    let remove = |core: &mut SimCore, laid: &[(VegetationCell, Plant)]| {
        for &(cell, plant) in laid {
            core.vegetation_edits.remove_added(cell, |other| {
                (*other == plant).then(|| layout.key(plant.x, plant.z))
            });
        }
    };
    // a fenced plot gone takes its fence with it, and the borders beside it close the line
    super::yard_border::drop_fence(core, key, layout);
    // a house or a shop gone takes its yard props (round P13x)
    super::yard_props::drop_props(core, key);
    super::yard_props::drop_graves(core, key);
    if let Some(laid) = core.vegetation_edits.take_yard_hedge(key) {
        let laid = super::yard_border::hand_over(core, key, laid);
        let laid = super::yard_border::clear_fenced_lines(core, key, laid, layout);
        let laid = super::yard_border::keep_cut(core, key, laid);
        // a standing plot fenced now, or bare (round P13w), takes its old hedge away whatever
        // the player cut (round P13v): a missing module is simply not found
        let unhedged = super::yard_border::unhedged_and_standing(core, key);
        if unhedged
            || (laid.iter()).all(|(cell, plant)| core.vegetation_edits.cell(*cell).1.contains(plant))
        {
            remove(core, &laid);
            super::yard_border::lay_gaps_beside(core, key, &laid, layout);
            // a row house's hedge of an earlier build gone: its neighbours take its lines
            super::yard_border::relay_bare(core, key, layout);
        }
    }
    // a standing house's garden stays through a refresh of its border (a neighbour's removal
    // lays it again); its own border event plants it again whole (round P13y)
    if super::yard_planting::garden_stands(core, key) {
        return;
    }
    if let Some(planted) = core.vegetation_edits.take_yard_planting(key) {
        // A plant the player already removed is simply not found.
        remove(core, &planted);
    }
}

// A corner lot's street side (`ZONE-16`): when a hedged lot line other than the front borders a
// road, the building's rows are planned again with that side's row inset as the front row is,
// clear of the road's sidewalk, instead of on the lot line where every module would stand on it.
// O(hedged sides) strip tests against the roads, and one more plan on a corner lot.
fn replan_street_sides(
    core: &SimCore,
    key: yard::YardKey,
    rows: &mut Vec<yard::YardHedgeRowWorld>,
) {
    // The yard's building; its street sides are found from its pose and rectangle.
    let Some(index) = core.allocator.yard_building(key) else {
        return;
    };
    let cell_m = core.config.zone_cell_m;
    let roads = &core.transit_network.roadbed;
    let street = core.allocator.yard_street_edges(index, cell_m, |strip| {
        crate::simulation::agriculture::PolygonFootprint::from_precise_slice(strip)
            .overlaps_exposed_roads(roads)
    });
    if !street.is_empty() {
        *rows = core.allocator.yard_hedge_rows(index, cell_m, &street);
    }
}

// The modules a hedge row from `from` to `to` adds, each checked against what already stands but
// none added yet. An end whose `join` flag is set and that lies within `HEDGE_SNAP_M` of a hedge
// already standing moves onto that hedge's free end, or else onto its side; where the rows meet
// at an angle the new one runs on by half the old one's width, which fills the corner a square
// end would leave open. A yard row (`share_across_m`) is planned on its lot line and keeps to it:
// its end joins only where that line crosses a hedge or at a hedge end on it, never at an end off
// it, which would turn the whole row onto a neighbour's corner. The end modules sit flush with
// the row's ends. A module that would stand on a road, building or water is skipped, as is one
// standing on the same hedge facing the same way (a redraw), or, with `share_across_m`, on any
// hedge facing the same way within that distance across the row (a yard line a neighbour
// already hedged). O(L) in the row length: one
// clearance test and one bounded lookup per module, plus two bounded joint searches.
/// Plan one row with shared joining, clearance and module spacing; O(row length) bounded queries.
pub(super) fn plan_row(
    core: &impl HedgeSite,
    preset: &BrushPreset,
    from: Vector2,
    to: Vector2,
    join: [bool; 2],
    share_across_m: Option<f32>,
) -> Vec<(VegetationCell, Plant)> {
    plan_row_beside(core, preset, from, to, join, share_across_m, None)
}

/// [`plan_row`] for a generated plot's border (round P13d) with `border`, the modules that
/// border laid so far: those are not counted as a hedge alongside, so a border's own parallel
/// rows closer than `share_across_m` (a notched parcel's) do not take each other's place; and
/// a hedge on the row's own line takes a module's place only within a quarter of a module
/// along (the same plan's module), so a row meeting a neighbour's end to end at a corner,
/// where that row's corner fill reaches past the line, overlaps it instead of leaving a gap;
/// and a hedge off the row's line counts only where its module's centre lies across the row's
/// own span, between `from` and `to` as given (round P13o): a parallel row 1.2 m off that runs
/// away from this one at a corner, its first module reaching past the corner by the joint's
/// fill, leaves this row's first module standing. `O(row length x border)` more.
pub(super) fn plan_row_beside(
    core: &impl HedgeSite,
    preset: &BrushPreset,
    from: Vector2,
    to: Vector2,
    join: [bool; 2],
    share_across_m: Option<f32>,
    border: Option<&[(VegetationCell, Plant)]>,
) -> Vec<(VegetationCell, Plant)> {
    let line = share_across_m.and((to - from).try_normalized());
    // the row's span as given, before its joints move its ends
    let given = border.map(|own| (own, from, to));
    // A border's row end joins only a hedge on its own half of the row (round P13k): a row
    // shorter than two snaps (a 1.2 m edge between collinear edges) otherwise finds the other
    // end's joint within reach and both ends close on one point, a row of one module where
    // two stood. Nor beyond its own end (round P13o). Authored yards' and the tool's rows keep
    // the joint as it was.
    let own_half = |end: Vector2, other: Vector2| {
        let out = (end - other).try_normalized().unwrap_or_default();
        border.map(|_| ((end + other) * 0.5, end, out))
    };
    let join_at = |pos: Vector2, enabled: bool, other: Vector2| {
        enabled
            .then(|| hedge_join(core, pos, line, own_half(pos, other)))
            .flatten()
    };
    let (from_join, to_join) = (join_at(from, join[0], to), join_at(to, join[1], from));
    let (mut from, mut to) = (
        from_join.as_ref().map_or(from, |join| join.at),
        to_join.as_ref().map_or(to, |join| join.at),
    );
    let along = (to - from).try_normalized();
    if let Some(along) = along {
        let fill = |join: &Option<HedgeJoin>| {
            join.as_ref().map_or(0.0, |join| {
                if along.dot(join.along).abs() < HEDGE_COLLINEAR_COS {
                    join.half_width
                } else {
                    0.0
                }
            })
        };
        from -= along * fill(&from_join);
        to += along * fill(&to_join);
    }
    let span = to - from;
    let length = span.length();
    if length.is_nan() || length > MAX_LINE_M {
        return Vec::new();
    }
    // Never more than one module length apart, so the row closes; the overlap is hidden inside.
    let modules = (length / HEDGE_MODULE_M).ceil().max(1.0) as usize;
    // The two end modules sit flush with the row's ends and the rest share the length evenly,
    // so a row stops exactly where it was drawn and a joint has a known face to meet.
    let pitch = if modules > 1 {
        (length - HEDGE_MODULE_M) / (modules - 1) as f32
    } else {
        0.0
    };
    let (first, step) = match along {
        Some(along) if modules > 1 => (from + along * (HEDGE_MODULE_M * 0.5), along * pitch),
        _ => (from + span * 0.5, Vector2::ZERO),
    };
    // The renderer turns +X by this yaw about +Y, which carries it to (cos, -sin) on the ground.
    let yaw = (-span.y).atan2(span.x);
    let (cell_m, salt) = core.hedge_grid();
    (0..modules)
        .filter_map(|i| {
            let at = first + step * i as f32;
            let cell = cell_at(at, VegetationLayer::Canopy, cell_m);
            let (species, variant) = preset.plant(cell.x, cell.z, salt);
            let plant = Plant {
                x: at.x,
                z: at.y,
                yaw,
                scale: 1.0,
                species,
                variant,
            };
            let taken = match share_across_m {
                Some(across) => hedge_alongside(core, &plant, across, given),
                None => module_taken(core, &plant, cell_m),
            };
            (core.hedge_clear(&plant) && !taken).then_some((cell, plant))
        })
        .collect()
}

/// Where a hedge end drawn at `pos` would join a hedge already standing, or `pos` itself.
/// The tool previews a row with this, so the preview ends where `line_at` will.
pub(super) fn hedge_end_at(core: &SimCore, pos: Vector2) -> Vector2 {
    if !pos.is_finite() {
        return pos;
    }
    hedge_join(core, pos, None, None).map_or(pos, |join| join.at)
}

// The point a new row's end moves to, with the direction and half width of the row it meets.
struct HedgeJoin {
    at: Vector2,
    along: Vector2,
    half_width: f32,
}

// One hedge module as a segment of its row's centreline.
struct HedgeModule {
    centre: Vector2,
    along: Vector2,
    half_width: f32,
}

impl HedgeModule {
    fn of(plant: &Plant) -> Option<Self> {
        brush::is_hedge(plant.species, plant.variant).then(|| Self {
            centre: Vector2::new(plant.x, plant.z),
            along: Vector2::new(plant.yaw.cos(), -plant.yaw.sin()),
            half_width: HEDGE_WIDTH_M * 0.5,
        })
    }

    fn faces(&self) -> [Vector2; 2] {
        let half = self.along * (HEDGE_MODULE_M * 0.5);
        [self.centre - half, self.centre + half]
    }

    fn nearest(&self, pos: Vector2) -> Vector2 {
        let reach = HEDGE_MODULE_M * 0.5;
        self.centre + self.along * (pos - self.centre).dot(self.along).clamp(-reach, reach)
    }

    // Where the line through `pos` along `dir` crosses this module's centreline, if it does; a
    // line running with the module never crosses it.
    fn crossing(&self, pos: Vector2, dir: Vector2) -> Option<Vector2> {
        if self.along.dot(dir).abs() >= HEDGE_COLLINEAR_COS {
            return None;
        }
        let s = (pos - self.centre).cross(dir) / self.along.cross(dir);
        (s.abs() <= HEDGE_MODULE_M * 0.5).then(|| self.centre + self.along * s)
    }
}

// Visits every hedge module whose centre lies within `reach` of `pos` on each axis, in canopy
// cell order. Authored plants live in canopy cells, so this is a few cells.
fn for_each_hedge(
    core: &impl HedgeSite,
    pos: Vector2,
    reach: f32,
    mut visit: impl FnMut(&Plant, HedgeModule),
) {
    let (cell_m, _) = core.hedge_grid();
    let first = cell_at(pos - Vector2::splat(reach), VegetationLayer::Canopy, cell_m);
    let last = cell_at(pos + Vector2::splat(reach), VegetationLayer::Canopy, cell_m);
    for z in first.z..=last.z {
        for x in first.x..=last.x {
            let cell = VegetationCell {
                layer: VegetationLayer::Canopy,
                x,
                z,
            };
            for plant in core.hedge_cell(cell) {
                if let Some(module) = HedgeModule::of(plant) {
                    visit(plant, module);
                }
            }
        }
    }
}

// The nearest free hedge end within HEDGE_SNAP_M of `pos`, or else the nearest point on a hedge's
// centreline. With `line`, the direction of a row that must stay on its line through `pos`, only
// ends on that line count and the point on a centreline is where the line crosses it. An end is
// free when it stands outside every other module's body, which excludes the inner faces of a row
// and the ends already buried in a joint. O(k^2) in the k modules
// within a few metres of `pos`; the earliest of equally near candidates wins, so the result
// follows cell and storage order deterministically. With `half`, the row's middle, the end and
// the outward direction, only a joint strictly ahead of the middle counts (a border row's own
// half), and none further out than the end by more than `HEDGE_FACE_TOLERANCE_M` (round P13o: a
// border row's end stands where its line ends, at a polygon vertex, a corner of two rows or a
// seam; a hedge crossing its line further on, such as a parallel row's first module 1.2 m off
// past a parcel's corner, is another plot's).
fn hedge_join(
    core: &impl HedgeSite,
    pos: Vector2,
    line: Option<Vector2>,
    half: Option<(Vector2, Vector2, Vector2)>,
) -> Option<HedgeJoin> {
    let reach = HEDGE_SNAP_M + HEDGE_MODULE_M * 0.5;
    let mut end: Option<(f32, HedgeJoin)> = None;
    let mut side: Option<(f32, HedgeJoin)> = None;
    let keep = |best: &mut Option<(f32, HedgeJoin)>, at: Vector2, module: &HedgeModule| {
        let distance = at.distance_squared_to(pos);
        if distance <= HEDGE_SNAP_M * HEDGE_SNAP_M
            && half.is_none_or(|(middle, end, out)| {
                (at - middle).dot(out) > 0.0 && (at - end).dot(out) <= HEDGE_FACE_TOLERANCE_M
            })
            && best.as_ref().is_none_or(|(d, _)| distance < *d)
        {
            *best = Some((
                distance,
                HedgeJoin {
                    at,
                    along: module.along,
                    half_width: module.half_width,
                },
            ));
        }
    };
    for_each_hedge(core, pos, reach, |plant, module| {
        let crossing = match line {
            Some(dir) => module.crossing(pos, dir),
            None => Some(module.nearest(pos)),
        };
        if let Some(at) = crossing {
            keep(&mut side, at, &module);
        }
        for face in module.faces() {
            if face.distance_squared_to(pos) > HEDGE_SNAP_M * HEDGE_SNAP_M
                || line.is_some_and(|dir| (face - pos).cross(dir).abs() > HEDGE_FACE_TOLERANCE_M)
            {
                continue;
            }
            let mut buried = false;
            for_each_hedge(core, face, HEDGE_MODULE_M, |other_plant, other| {
                buried |= !std::ptr::eq(plant, other_plant)
                    && other.nearest(face).distance_to(face)
                        < other.half_width.max(HEDGE_FACE_TOLERANCE_M);
            });
            if !buried {
                keep(&mut end, face, &module);
            }
        }
    });
    end.or(side).map(|(_, join)| join)
}

// Whether a hedge module, facing the same way, already stands within half a module
// of this one. A row that meets another at an angle crosses its modules and is not a redraw.
// Authored plants live in canopy cells, so this visits the few cells around it.
fn module_taken(core: &impl HedgeSite, plant: &Plant, cell_m: f32) -> bool {
    let reach = HEDGE_MODULE_M * 0.5;
    let pos = Vector2::new(plant.x, plant.z);
    let first = cell_at(pos - Vector2::splat(reach), VegetationLayer::Canopy, cell_m);
    let last = cell_at(pos + Vector2::splat(reach), VegetationLayer::Canopy, cell_m);
    (first.z..=last.z).any(|z| {
        (first.x..=last.x).any(|x| {
            let cell = VegetationCell {
                layer: VegetationLayer::Canopy,
                x,
                z,
            };
            core.hedge_cell(cell).iter().any(|other| {
                brush::is_hedge(other.species, other.variant)
                    && (other.yaw - plant.yaw).cos().abs() >= HEDGE_COLLINEAR_COS
                    && (other.x - plant.x).powi(2) + (other.z - plant.z).powi(2) < reach * reach
            })
        })
    })
}

// Whether any hedge module facing the same way as `plant` stands within half a module of it
// along the row and within `across_m` across it. With `border` (`plan_row_beside`: that
// border's modules and the row's span as given) the border's own modules aside, one on the
// row's own line counted only within a quarter of a module along, and one off the line only
// while its centre lies across the span, not beyond either end. Visits the canopy cells around
// it.
#[allow(clippy::type_complexity)]
fn hedge_alongside(
    core: &impl HedgeSite,
    plant: &Plant,
    across_m: f32,
    border: Option<(&[(VegetationCell, Plant)], Vector2, Vector2)>,
) -> bool {
    let reach = (HEDGE_MODULE_M * 0.5).max(across_m);
    let pos = Vector2::new(plant.x, plant.z);
    let along = Vector2::new(plant.yaw.cos(), -plant.yaw.sin());
    let mut found = false;
    for_each_hedge(core, pos, reach, |other_plant, other| {
        let offset = other.centre - pos;
        let across = offset.dot(along.orthogonal()).abs();
        let beyond = |(_, from, to): (&[(VegetationCell, Plant)], Vector2, Vector2)| {
            let span = to - from;
            let t = (other.centre - from).dot(span);
            t < 0.0 || t > span.length_squared()
        };
        let within = match border {
            Some((own, ..)) if own.iter().any(|(_, mine)| mine == other_plant) => 0.0,
            Some(_) if across < HEDGE_FACE_TOLERANCE_M => HEDGE_MODULE_M * 0.25,
            Some(b) if beyond(b) => 0.0,
            _ => HEDGE_MODULE_M * 0.5,
        };
        found |= other.along.dot(along).abs() >= HEDGE_COLLINEAR_COS
            && offset.dot(along).abs() < within
            && across < across_m;
    });
    found
}

struct Proposal {
    plant: Plant,
    owner: VegetationCell,
    restore: Option<VegetationCell>,
    // Restoration/replacement sites precede new darts in hash order, and new darts follow in
    // rising rank. Integer tie-breakers follow.
    order: (u8, u32, u8, i32, i32, usize),
}

/// Most plants one interactive stamp of `option` at `radius` adds.
pub(super) fn stamp_limit(option: i64, radius: f32) -> usize {
    preset(option).map_or(0, |p| p.class().stamp_limit(radius))
}

/// Evaluates bounded proposals in parallel, then accepts in canonical priority order until
/// `limit` plants are placed.
pub(super) fn paint_at(
    core: &mut SimCore,
    pos: Vector2,
    radius: f32,
    option: i64,
    stroke: i64,
    limit: usize,
) -> usize {
    let Some(preset) = preset(option) else {
        return 0;
    };
    let class = preset.class();
    if preset.is_hedge() || !valid_disc(core, pos, radius) || radius > class.max_radius() {
        return 0;
    }
    prepare_edit(core);
    let seed = core.vegetation.config.seed;
    let owner_step = core.vegetation.canopy_cell_m;
    let step = class.spacing() * std::f32::consts::FRAC_1_SQRT_2;
    let cells = disc_cells(pos, radius, step, VegetationLayer::Canopy);
    let first = cell_at(pos - Vector2::splat(radius), VegetationLayer::Canopy, step);
    let last = cell_at(pos + Vector2::splat(radius), VegetationLayer::Canopy, step);
    let nx = last.x - first.x + 1;
    // Godot's main thread paints with the brush: shared pool (CODE-17).
    let mut plans: Vec<_> = crate::thread_pools::install(|| {
        (0..cells.len() * ATTEMPTS)
            .into_par_iter()
            .filter_map(|i| {
                let x = first.x + (i / ATTEMPTS) as i32 % nx;
                let z = first.z + (i / ATTEMPTS) as i32 / nx;
                let attempt = i % ATTEMPTS;
                let (mut plant, salt) = dart(x, z, attempt, class, seed);
                let clump = 0.25
                    + 1.5
                        * crate::simulation::vegetation::value_noise(
                            plant.x / 40.0,
                            plant.z / 40.0,
                            layer_base(0x51a7_32b9, seed),
                        );
                let rank = preset.rank(x, z, salt, clump * influence(&plant, pos, radius));
                if rank.is_nan() || rank >= 1.0 {
                    return None;
                }
                (plant.species, plant.variant) = preset.plant(x, z, salt);
                plant.scale = preset.size(plant.scale);
                if !authored_clear(core, &plant) {
                    return None;
                }
                Some(Proposal {
                    owner: cell_at(
                        Vector2::new(plant.x, plant.z),
                        VegetationLayer::Canopy,
                        owner_step,
                    ),
                    plant,
                    restore: None,
                    // A non-negative float orders like its bit pattern.
                    order: (1, rank.to_bits(), class as u8, z, x, attempt),
                })
            })
            .collect()
    });
    // Only tombstones propose generator positions. Empty generator slots no longer add a
    // second lattice to the brush, and restore/replacement retains the original exact site.
    for layer in [VegetationLayer::Canopy, VegetationLayer::Understory] {
        if layer == VegetationLayer::Understory && class == PlantClass::Tree {
            continue;
        }
        let (cell_m, salt) = grid(core, layer);
        let restores: Vec<_> = crate::thread_pools::install(|| {
            disc_cells(pos, radius, cell_m, layer)
                .filter_map(|cell| {
                    if !core.vegetation_edits.cell(cell).0 {
                        return None;
                    }
                    let [x, z, yaw, scale] = candidate(cell.x, cell.z, cell_m, salt);
                    let (species, variant) = preset.plant(cell.x, cell.z, salt);
                    let authored = Plant {
                        x,
                        z,
                        yaw,
                        scale: preset.size(scale),
                        species,
                        variant,
                    };
                    if !in_disc(&authored, pos, radius) {
                        return None;
                    }
                    let generated = evaluate_cell(core, cell, cell_m, salt);
                    if layer == VegetationLayer::Understory
                        && generated.is_none_or(|p| PlantClass::of(p.species, p.variant) != class)
                    {
                        return None;
                    }
                    let restore =
                        generated.filter(|p| p.species == species && variant == VARIANT_FROM_SEED);
                    let plant = restore.unwrap_or(authored);
                    if !authored_clear(core, &plant) {
                        return None;
                    }
                    Some(Proposal {
                        plant,
                        owner: cell_at(Vector2::new(x, z), VegetationLayer::Canopy, owner_step),
                        restore: restore.map(|_| cell),
                        order: (
                            0,
                            hash(cell.x, cell.z, salt.wrapping_add(10)),
                            layer as u8,
                            cell.z,
                            cell.x,
                            0,
                        ),
                    })
                })
                .collect()
        });
        plans.extend(restores);
    }
    if plans.is_empty() {
        return 0;
    }
    let layout = PatchLayout::new(core);
    core.vegetation_edits
        .reserve(plans.len().min(limit), layout.reserve_count(radius));
    plans.sort_unstable_by_key(|p| p.order);
    let mut undo = VegetationEditUndo::for_stroke(stroke);
    let mut count = 0;
    // Acceptance is deliberately serial: each accepted plant constrains later proposals.
    for plan in &plans {
        if count == limit {
            break;
        }
        if occupied(core, &plan.plant) {
            continue;
        }
        let cell = plan.restore.unwrap_or(plan.owner);
        undo.record_cell_with(cell, || core.vegetation_edits.snapshot_cell(cell));
        if plan.restore.is_some() {
            core.vegetation_edits.set_removed(cell, false);
        } else {
            core.vegetation_edits.add(cell, plan.plant);
        }
        let key = layout.key(plan.plant.x, plan.plant.z);
        core.vegetation_edits.bump_patch(key);
        undo.record_patch(key);
        count += 1;
    }
    core.push_vegetation_undo(undo);
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn darts_fill_their_cells_with_stable_independent_properties() {
        for class in [PlantClass::Tree, PlantClass::Ground, PlantClass::Rock] {
            let step = class.spacing() * std::f32::consts::FRAC_1_SQRT_2;
            let mut range = (1.0_f32, 0.0_f32);
            for x in -100..100 {
                for attempt in 0..ATTEMPTS {
                    let (p, _) = dart(x, -7, attempt, class, 123);
                    assert_eq!(dart(x, -7, attempt, class, 123).0, p);
                    assert_ne!(dart(x, -7, attempt, class, 124).0, p);
                    assert!(p.x >= x as f32 * step && p.x < (x + 1) as f32 * step);
                    assert!(p.z >= -7.0 * step && p.z < -6.0 * step);
                    let fraction = p.x / step - x as f32;
                    range = (range.0.min(fraction), range.1.max(fraction));
                    assert!((0.75..1.35).contains(&p.scale));
                    assert!((0.0..std::f32::consts::TAU).contains(&p.yaw));
                }
            }
            assert!(range.0 < 0.05 && range.1 > 0.95);
        }
    }

    // The border's corner rule keeps the hedge's outer face on the plot by its half width
    // (round P13o): the module this file lays.
    #[test]
    fn the_borders_hedge_half_width_is_the_modules() {
        use crate::simulation::parcels::plot::border::HEDGE_HALF_WIDTH_MM;
        let plant = preset(brush::HEDGE_PRESET).unwrap().sample()[0];
        let module = HedgeModule::of(&plant).unwrap();
        assert_eq!(
            (module.half_width * 1000.0).round() as i64,
            HEDGE_HALF_WIDTH_MM
        );
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! What draws the forest floor's chunks: pooled multimeshes for the plants and their pictures, a
//! mesh of its own for a near chunk's duff, and a material of its own for a far chunk's patches.

use super::{Key, corner};
use crate::nodes::sim::render::stream::backend::{
    CatalogueRange, Drawn, Ground, Handle, RenderBackend, Role, Scenario, Shadow, SlotId, SlotKind,
    SlotPool, TextureFormat, Vector, capacity_class,
};
use crate::nodes::sim::render::stream::schedule::predicted_us;
use crate::nodes::sim::render::vegetation_product::godot_math::Aabb;
use crate::nodes::simulation_node::vegetation_api::floor_layout::{
    CHUNK_M, Draw, Duff, FAR_CHUNK_M, FAR_STEP_M, FarLayout, NearLayout,
};
use godot::builtin::Vector3;

/// The names of the instance and material parameters, in the order of the numbers below.
pub(crate) const PARAMETERS: [&str; 10] = [
    "floor_strokes",
    "floor_hold",
    "floor_cut",
    "floor_detail",
    "floor_sway_height_m",
    "floor_open_sky",
    "floor_children",
    "floor_rows",
    "patch_cover",
    "patch_cover_bounds",
];
const STROKES: u32 = 0;
const HOLD: u32 = 1;
const CUT: u32 = 2;
const DETAIL: u32 = 3;
const SWAY: u32 = 4;
const OPEN_SKY: u32 = 5;
const CHILDREN: u32 = 6;
const ROWS: u32 = 7;
/// The far patches' material's own: the chunk's cover, and the square it lies over.
pub(crate) const PATCH_COVER: u32 = 8;
pub(crate) const PATCH_COVER_BOUNDS: u32 = 9;

// The materials, in the order the node registers them.
const CARDS: u32 = 0;
const WATER_CARDS: u32 = 1;
const FAR_WATER: u32 = 2;
const DUFF: u32 = 3;

/// Most backend calls a pooled draw takes: a new slot's four, its rows' three, the instance's six,
/// and its parameters.
const DRAW_CALLS: usize = 4 + 3 + 6 + 8;
/// A duff's: its mesh (a mesh, a surface and five arrays), its instance, and its freeing.
const DUFF_CALLS: usize = 7 + 6 + 2;
/// A far chunk's material: its making, its cover's picture, and its freeing.
const COVER_CALLS: usize = 40;
/// Most a draw takes to go: hidden, then its instance and its multimesh freed.
const DROP_CALLS: usize = 3;

/// Most free multimeshes kept: about what a turn of the camera drops and wants again.
const SPARES: usize = 512;

/// What a floor model's draws take beside its meshes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ModelLook {
    /// Where its reduced mesh takes over from the full one, metres.
    pub(crate) switch_m: f32,
    /// Whether its full mesh casts a shadow.
    pub(crate) casts: bool,
    /// By level (full, reduced): the height its mesh sways by, 0 for one that stands still.
    pub(crate) sway_m: [f32; 2],
    /// Whether it draws as open-air blades.
    pub(crate) open_sky: bool,
}

/// The floor's place in the backend's catalogue and its models' looks.
#[derive(Clone, Debug, Default)]
pub(crate) struct FloorLook {
    /// The meshes: two a model (full, reduced), then the plants' card and the patches'.
    pub(crate) range: CatalogueRange,
    /// By model.
    pub(crate) models: Vec<ModelLook>,
    /// Where the cards take over, metres.
    pub(crate) cards_m: f32,
}

// What an instance was last told of its parameters, so that an unchanged one is not sent again. A
// reused slot's instance keeps the last draw's.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Told {
    strokes: i32,
    hold: bool,
    cut: f32,
    detail: [f32; 2],
    sway_m: f32,
    open_sky: bool,
    children: [f32; 3],
    rows: [f32; 4],
}

impl Default for Told {
    // The shaders' own defaults.
    fn default() -> Self {
        Self {
            strokes: -1,
            hold: false,
            cut: 1.0,
            detail: [0.0, 1.0],
            sway_m: 0.0,
            open_sky: false,
            children: [0.0; 3],
            rows: [0.0; 4],
        }
    }
}

// A level that ends: where its plants stand, and whether any of them is in reach.
#[derive(Clone, Copy, Debug)]
struct Ranged {
    low: Vector3,
    high: Vector3,
    end_squared: f32,
    in_range: bool,
}

impl Ranged {
    // The engine's range measures to a sphere's middle and can keep a tile on a slope whose every
    // plant lies past the shader's cut: this is the distance to the roots themselves.
    fn holds(&self, eye: Vector3) -> bool {
        eye.clamp(self.low, self.high).distance_squared_to(eye) <= self.end_squared
    }
}

#[derive(Debug)]
struct Plants {
    slot: SlotId,
    ranged: Option<Ranged>,
    // Of a far chunk: the water's plants, which yield to another row of the near chunks.
    water: bool,
}

#[derive(Debug)]
struct DuffDraw {
    mesh: Handle,
    instance: Handle,
    cut: f32,
    // Its soil has been painted over: it leaves on that clock, not on the plants'.
    leaves: bool,
    gone: bool,
}

/// What draws one chunk.
#[derive(Debug, Default)]
pub(super) struct DrawSet {
    plants: Vec<Plants>,
    duff: Option<DuffDraw>,
    // A far chunk's material and its cover.
    cover: Option<[Handle; 2]>,
    shown: bool,
}

/// How a new near chunk's draws begin.
pub(super) struct NearStart {
    /// The distance from which its level serves, metres.
    pub(super) nearest_m: f32,
    pub(super) strokes: i64,
    pub(super) cut: f32,
    pub(super) detail: [f32; 2],
    pub(super) eye: Vector3,
    pub(super) shown: bool,
}

/// How a new far chunk's do.
pub(super) struct FarStart {
    pub(super) key: Key,
    pub(super) strokes: i64,
    pub(super) cut: f32,
    /// What the near chunks over it draw, of the land's plants and of the water's.
    pub(super) rows: [[f32; 4]; 2],
    pub(super) shown: bool,
}

/// The chunks' draws, made and changed through the backend.
pub(super) struct FloorDraws {
    look: FloorLook,
    pool: SlotPool,
    // By slot: the instance that was told, and what.
    told: Vec<(Handle, Told)>,
}

impl FloorDraws {
    pub(super) fn new(look: FloorLook) -> Self {
        Self { look, pool: SlotPool::new(usize::MAX, SPARES), told: Vec::new() }
    }

    pub(super) fn pool(&self) -> &SlotPool {
        &self.pool
    }

    /// For a viewport that draws motion, reused draws get fresh storage.
    pub(super) fn set_fresh(&mut self, fresh: bool) {
        self.pool.set_fresh(fresh);
    }

    /// What publishing a near chunk may cost at most, `old` going, in the ledger's measure.
    pub(super) fn price_near(laid: &NearLayout, old: Option<&DrawSet>) -> f64 {
        let rows: usize = (laid.groups.iter())
            .map(|group| padded_bytes(group.count, group.buffer.len()))
            .sum();
        let calls = laid.groups.len() * DRAW_CALLS + DUFF_CALLS + old.map_or(0, DrawSet::drop_calls);
        predicted_us(calls, rows + laid.duff.places.len() * size_of::<[f32; 14]>())
    }

    /// The same of a far chunk.
    pub(super) fn price_far(laid: &FarLayout) -> f64 {
        let rows: usize = [&laid.land, &laid.water]
            .iter()
            .map(|rows| padded_bytes(rows.len() / 16, rows.len()))
            .sum();
        predicted_us(2 * DRAW_CALLS + COVER_CALLS, rows + laid.cover.len() * 2)
    }

    /// Draws a near chunk. `O(rows)`.
    pub(super) fn near(
        &mut self,
        backend: &mut impl RenderBackend,
        laid: &NearLayout,
        start: &NearStart,
    ) -> DrawSet {
        let (models, cards_m) = (self.look.models.len() as u32, self.look.cards_m);
        let told = Told {
            strokes: start.strokes as i32,
            cut: start.cut,
            detail: start.detail,
            ..Told::default()
        };
        let mut plants = Vec::with_capacity(laid.groups.len());
        for group in &laid.groups {
            let ranged = group.roots.map(|roots| {
                let ranged = Ranged {
                    low: roots.within.position,
                    high: roots.within.end(),
                    end_squared: roots.end_m * roots.end_m,
                    in_range: true,
                };
                Ranged { in_range: ranged.holds(start.eye), ..ranged }
            });
            let (mesh, material, told, casts) = match group.draw {
                Draw::Card | Draw::WaterCard => {
                    let material = if group.draw == Draw::Card { CARDS } else { WATER_CARDS };
                    let hold = start.nearest_m >= cards_m;
                    (2 * models, Some(material), Told { hold, ..told }, false)
                }
                Draw::Full(model) | Draw::Reduced(model) => {
                    let look = self.look.models[usize::from(model)];
                    let reduced = matches!(group.draw, Draw::Reduced(_));
                    let told = Told {
                        // The full model of such a level lies nearer than any plant of the chunk.
                        hold: reduced && start.nearest_m >= look.switch_m,
                        sway_m: look.sway_m[usize::from(reduced)],
                        open_sky: look.open_sky,
                        ..told
                    };
                    (2 * u32::from(model) + u32::from(reduced), None, told, look.casts && !reduced)
                }
            };
            let bounds = group.bounds;
            let drawn = Drawn {
                origin: [0.0; 3],
                aabb: Aabb::default(),
                range: [0.0, group.roots.map_or(0.0, |roots| roots.end_m + roots.radius)],
                material: material.map(|material| self.look.range.material + material),
                shadow: if casts { Shadow::On } else { Shadow::Off },
                visible: start.shown && ranged.is_none_or(|ranged| ranged.in_range),
            };
            let bounds = Aabb { position: bounds.position.to_array(), size: bounds.size.to_array() };
            let slot = self.fill(backend, mesh, material.is_some(), &group.buffer, bounds);
            self.tell(backend, slot, told);
            self.pool.draw(backend, slot, Role::Main, drawn);
            plants.push(Plants { slot, ranged, water: false });
        }
        let duff = self.duff(backend, &laid.duff, start);
        DrawSet { plants, duff, cover: None, shown: start.shown }
    }

    // A slot of its own with `rows` in it, not shown yet.
    fn fill(
        &mut self,
        backend: &mut impl RenderBackend,
        mesh: u32,
        custom: bool,
        rows: &[f32],
        bounds: Aabb,
    ) -> SlotId {
        let count = (rows.len() / 16) as u32;
        let kind = SlotKind {
            mesh: self.look.range.mesh + mesh,
            class: capacity_class(count).0,
            colors: !custom,
            custom,
            parameter: None,
        };
        let slot = self.pool.acquire(backend, kind).expect("the floor's pool has no limit");
        self.pool.fill(backend, slot, rows, count, bounds);
        slot
    }

    fn duff(
        &self,
        backend: &mut impl RenderBackend,
        duff: &Duff,
        start: &NearStart,
    ) -> Option<DuffDraw> {
        if duff.places.is_empty() {
            return None;
        }
        let mesh = backend.mesh_create(&Ground {
            places: &duff.places,
            colours: &duff.colours,
            uv: [&duff.far, &duff.far_and_set],
        });
        let instance = backend
            .instance_create(mesh, Scenario::Main)
            .expect("the main scenario is registered before any install");
        backend.instance_set_material(instance, Some(self.look.range.material + DUFF));
        backend.instance_set_shadow(instance, Shadow::Off);
        let parameter = |at: u32| self.look.range.parameter + at;
        backend.instance_set_vector(instance, parameter(STROKES), Vector::Int(start.strokes as i32));
        if start.cut != 1.0 {
            backend.instance_set_parameter(instance, parameter(CUT), start.cut);
        }
        if !start.shown {
            backend.instance_set_visible(instance, false);
        }
        Some(DuffDraw { mesh, instance, cut: start.cut, leaves: false, gone: false })
    }

    /// Draws a far chunk. `O(rows + cover)`.
    pub(super) fn far(
        &mut self,
        backend: &mut impl RenderBackend,
        laid: &FarLayout,
        start: &FarStart,
    ) -> DrawSet {
        let models = self.look.models.len() as u32;
        let mut set = DrawSet { shown: start.shown, ..DrawSet::default() };
        let origin = corner(start.key, FAR_CHUNK_M);
        for (water, rows) in [(false, &laid.land), (true, &laid.water)] {
            if rows.is_empty() {
                continue;
            }
            let mesh = 2 * models + u32::from(!water);
            let slot = self.fill(backend, mesh, true, rows, Aabb::default());
            let told = Told {
                strokes: start.strokes as i32,
                cut: start.cut,
                children: [origin.x, origin.y, CHUNK_M],
                rows: start.rows[usize::from(water)],
                ..Told::default()
            };
            self.tell(backend, slot, told);
            let drawn = Drawn {
                origin: [0.0; 3],
                aabb: Aabb::default(),
                range: [0.0; 2],
                material: water.then_some(self.look.range.material + FAR_WATER),
                shadow: Shadow::Off,
                visible: start.shown,
            };
            if !water {
                // The patches' material over this chunk's cover. The slot's mesh is the patches'
                // alone, so no other draw's override stands in its place.
                let material = backend.material_copy();
                let side = laid.cover.len().isqrt() as u32;
                let cover = backend.texture_2d_create([side; 2], TextureFormat::Rg8, &mut |bytes| {
                    bytes.copy_from_slice(laid.cover.as_flattened());
                });
                let parameter = |at: u32| self.look.range.parameter + at;
                backend.material_set_texture(material, parameter(PATCH_COVER), Some(cover));
                let half = 0.5 * FAR_STEP_M;
                let reach = side as f32 * FAR_STEP_M;
                let over = Vector::Float4([origin.x - half, origin.y - half, reach, reach]);
                backend.material_set_vector(material, parameter(PATCH_COVER_BOUNDS), over);
                set.cover = Some([material, cover]);
            }
            self.pool.draw(backend, slot, Role::Main, drawn);
            if let (false, Some([material, _])) = (water, set.cover) {
                let instance = self.instance(slot);
                backend.instance_set_material_handle(instance, Some(material));
            }
            set.plants.push(Plants { slot, ranged: None, water });
        }
        set
    }

    fn instance(&self, slot: SlotId) -> Handle {
        self.pool.slot(slot).instance(Role::Main).expect("the main instance always exists")
    }

    // What a slot's instance was told last.
    fn told(&mut self, slot: SlotId) -> Told {
        let (at, instance) = (slot as usize, self.instance(slot));
        if self.told.len() <= at {
            self.told.resize(at + 1, (0, Told::default()));
        }
        if self.told[at].0 != instance {
            self.told[at] = (instance, Told::default());
        }
        self.told[at].1
    }

    // Tells a slot's instance what changed of its parameters.
    fn tell(&mut self, backend: &mut impl RenderBackend, slot: SlotId, told: Told) {
        let last = self.told(slot);
        if last == told {
            return;
        }
        self.told[slot as usize].1 = told;
        let instance = self.instance(slot);
        let parameter = |at: u32| self.look.range.parameter + at;
        let mut float = |at, last: f32, value: f32| {
            if last != value {
                backend.instance_set_parameter(instance, parameter(at), value);
            }
        };
        float(CUT, last.cut, told.cut);
        float(SWAY, last.sway_m, told.sway_m);
        let mut flag = |at, last: bool, value: bool| {
            if last != value {
                backend.instance_set_flag_parameter(instance, parameter(at), value);
            }
        };
        flag(HOLD, last.hold, told.hold);
        flag(OPEN_SKY, last.open_sky, told.open_sky);
        let mut vector = |at, last: Vector, value: Vector| {
            if last != value {
                backend.instance_set_vector(instance, parameter(at), value);
            }
        };
        vector(STROKES, Vector::Int(last.strokes), Vector::Int(told.strokes));
        vector(DETAIL, Vector::Float2(last.detail), Vector::Float2(told.detail));
        vector(CHILDREN, Vector::Float3(last.children), Vector::Float3(told.children));
        vector(ROWS, Vector::Float4(last.rows), Vector::Float4(told.rows));
    }

    /// Draws the share `cut` of a chunk's plants, or those a share of `-cut` leaves out.
    pub(super) fn cut(&mut self, backend: &mut impl RenderBackend, set: &mut DrawSet, cut: f32) {
        for plants in &set.plants {
            let told = Told { cut, ..self.told(plants.slot) };
            self.tell(backend, plants.slot, told);
        }
        if let Some(duff) = set.duff.as_mut().filter(|duff| !duff.leaves) {
            self.cut_duff(backend, duff, cut);
        }
    }

    fn cut_duff(&self, backend: &mut impl RenderBackend, duff: &mut DuffDraw, cut: f32) {
        if duff.cut != cut {
            duff.cut = cut;
            backend.instance_set_parameter(duff.instance, self.look.range.parameter + CUT, cut);
        }
    }

    /// Lets the share `limit.1` of a chunk's plants take the detail inside `limit.0` metres.
    pub(super) fn detail(&mut self, backend: &mut impl RenderBackend, set: &DrawSet, limit: [f32; 2]) {
        for plants in &set.plants {
            let told = Told { detail: limit, ..self.told(plants.slot) };
            self.tell(backend, plants.slot, told);
        }
    }

    /// Takes a chunk's duff off the plants' clock, from now on at `cut`; gone for good without one.
    pub(super) fn leave(&self, backend: &mut impl RenderBackend, set: &mut DrawSet, cut: Option<f32>) {
        let shown = set.shown;
        let Some(duff) = set.duff.as_mut().filter(|duff| !duff.gone) else {
            return;
        };
        duff.leaves = true;
        if let Some(cut) = cut {
            self.cut_duff(backend, duff, cut);
            return;
        }
        duff.gone = true;
        if shown {
            backend.instance_set_visible(duff.instance, false);
        }
    }

    /// Tells a far chunk what the near chunks over it draw.
    pub(super) fn yield_to(
        &mut self,
        backend: &mut impl RenderBackend,
        set: &DrawSet,
        rows: [[f32; 4]; 2],
    ) {
        for plants in &set.plants {
            let rows = rows[usize::from(plants.water)];
            let told = Told { rows, ..self.told(plants.slot) };
            self.tell(backend, plants.slot, told);
        }
    }

    /// Hides or shows a chunk.
    pub(super) fn show(&mut self, backend: &mut impl RenderBackend, set: &mut DrawSet, shown: bool) {
        if set.shown == shown {
            return;
        }
        set.shown = shown;
        for plants in &set.plants {
            let visible = shown && plants.ranged.is_none_or(|ranged| ranged.in_range);
            self.pool.set_visible(backend, plants.slot, Role::Main, visible);
        }
        if let Some(duff) = set.duff.as_ref().filter(|duff| !duff.gone) {
            backend.instance_set_visible(duff.instance, shown);
        }
    }

    /// Hides the draws whose every plant lies past their level's end from `eye`. `O(draws)`.
    pub(super) fn range(&mut self, backend: &mut impl RenderBackend, set: &mut DrawSet, eye: Vector3) {
        for plants in &mut set.plants {
            let Some(ranged) = plants.ranged.as_mut() else {
                continue;
            };
            let in_range = ranged.holds(eye);
            if ranged.in_range != in_range {
                ranged.in_range = in_range;
                self.pool.set_visible(backend, plants.slot, Role::Main, set.shown && in_range);
            }
        }
    }

    /// Takes a chunk off the camera's range list, all its draws shown: the shader keeps its exact cut
    /// while a new one takes its place, even if the camera moves meanwhile.
    pub(super) fn retire(&mut self, backend: &mut impl RenderBackend, set: &mut DrawSet) {
        for plants in &mut set.plants {
            plants.ranged = None;
            self.pool.set_visible(backend, plants.slot, Role::Main, set.shown);
        }
    }

    /// Ends a chunk's draws: what is pooled goes back, what was its own is freed.
    pub(super) fn release(&mut self, backend: &mut impl RenderBackend, set: DrawSet) {
        for plants in &set.plants {
            if !plants.water && set.cover.is_some() {
                backend.instance_set_material_handle(self.instance(plants.slot), None);
            }
            self.pool.release(backend, plants.slot);
        }
        for handle in set.cover.into_iter().flatten() {
            backend.free(handle);
        }
        if let Some(duff) = set.duff {
            backend.free(duff.instance);
            backend.free(duff.mesh);
        }
    }

    /// Frees every pooled draw, once every chunk was released.
    pub(super) fn clear(&mut self, backend: &mut impl RenderBackend) {
        self.pool.clear(backend);
        self.told.clear();
    }
}

impl DrawSet {
    fn drop_calls(&self) -> usize {
        self.plants.len() * DROP_CALLS
    }

    /// The mesh of its duff.
    pub(super) fn duff_mesh(&self) -> Option<Handle> {
        self.duff.as_ref().map(|duff| duff.mesh)
    }

    /// The objects of its own beside the pool's.
    #[cfg(test)]
    pub(super) fn own_objects(&self) -> usize {
        2 * usize::from(self.duff.is_some()) + 2 * usize::from(self.cover.is_some())
    }

    /// The instance of its duff.
    #[cfg(test)]
    pub(super) fn duff_instance(&self) -> Option<Handle> {
        self.duff.as_ref().map(|duff| duff.instance)
    }
}

#[cfg(test)]
impl FloorDraws {
    pub(super) fn look(&self) -> &FloorLook {
        &self.look
    }

    /// The instances of a chunk's plants, each with whether it draws the water's.
    pub(super) fn instances(&self, set: &DrawSet) -> Vec<(Handle, bool)> {
        set.plants.iter().map(|plants| (self.instance(plants.slot), plants.water)).collect()
    }

    /// The instances of a chunk, its duff's too, each with whether it is to be seen from `eye`
    /// while the chunk is shown: a duff until its own clock has taken it away.
    pub(super) fn in_reach(&self, set: &DrawSet, eye: Vector3) -> Vec<(Handle, bool)> {
        let plants = set.plants.iter().map(|plants| {
            let in_reach = plants.ranged.is_none_or(|ranged| ranged.holds(eye));
            (self.instance(plants.slot), in_reach)
        });
        plants.chain(set.duff.as_ref().map(|duff| (duff.instance, !duff.gone))).collect()
    }
}

// The bytes a pooled buffer of `count` instances in `floats` floats takes, padded to its capacity.
fn padded_bytes(count: usize, floats: usize) -> usize {
    let stride = floats.checked_div(count).unwrap_or(0);
    capacity_class(count as u32).1 as usize * stride * size_of::<f32>()
}

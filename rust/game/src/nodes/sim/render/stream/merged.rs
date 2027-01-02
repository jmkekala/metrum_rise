// SPDX-License-Identifier: GPL-3.0-or-later

//! The batches of one look drawn together (`RENDER-158`, `RENDER-159`, `docs/terrain.md` "Streaming
//! core"): a layer's batches with the same mesh, lanes and material go into one `MultiMesh`, so a
//! view costs a draw a look and surface, not one a batch. The batches' own slots stay the record of
//! what is installed and keep casting its shadows ([`own_shadow`]); only their colour pass is drawn
//! here. Instances stand in world space: the shader adds a batch's origin in the same single
//! precision.
//!
//! Batches are picked for the view as the engine would: the frustum against the batch's bounds with
//! its layer's extra margin, and its visibility range from their centre. A look's buffer holds the
//! batches of a view somewhat wider than the camera's ([`wide_m`]), and is written again only when a
//! batch enters the view that it lacks, leaves its range or its layer, so a turning camera rewrites
//! a few looks every few frames.
//!
//! Batches drawn by square (the far trees' cards, two triangles each) are not picked: every
//! [`CELL_M`] square of the map holds a look a kind, the engine culls it whole, and it is written
//! again only when one of its batches changes. It draws in the lakes' mirrors as well. Their shader
//! fades each tree by its own distance, so the batches' visibility ranges, which only save
//! submission, fall away.
//!
//! Costs a frame: nothing while neither the camera nor a batch changed; else `O(B)` box tests, B
//! picked batches, and `O(rows)` for the looks written. An owner that changed gives up its batches
//! and brings its new ones, `O(B)` for all that changed in a frame and `O(looks)` a batch.

use super::backend::{
    Drawn, RenderBackend, Role, Shadow, SlotId, SlotKind, SlotPool, capacity_class,
};
use crate::nodes::sim::render::vegetation_product::godot_math::Aabb;

/// The camera's frustum planes, normals out.
pub(crate) type Planes = [[f32; 4]; 6];
/// What a camera sees by: its planes and its eye.
pub(crate) type Seen = (Planes, [f32; 3]);

/// Looks of a layer at once at most: those of the batches installed now, one a mesh, level and
/// material, and two a square of the drawn map. The installed packs have some 7,000 in all, of which
/// a view holds tens.
const LOOK_LIMIT: usize = 8192;
/// Buffers kept for reuse. A turning camera grows and shrinks looks all the time, and a buffer freed
/// and made again costs the engine its draw's pipelines and a pass over what depends on it. A view's
/// looks times the few sizes each goes through.
const SPARE_LOOKS: usize = 512;
/// How far outside the view a batch counts as in it, metres: single precision's slack.
const SEEN_M: f32 = 0.5;
/// How far outside the view a written look still takes batches: so many metres, and this share of
/// their distance (about 9 degrees of turn).
const WIDE_M: f32 = 8.0;
const WIDE_SHARE: f32 = 0.15;
/// A look's buffer is given back for a smaller one when it is this many classes too large (four
/// times).
const SHRINK_CLASSES: u8 = 4;

/// The side of the squares that draw whole, metres.
const CELL_M: f32 = 1024.0;

// What draws together: the pooled kind without its capacity, the material override, and of batches
// drawn by square their square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LookKey {
    kind: SlotKind,
    material: Option<u32>,
    cell: Option<[i32; 2]>,
}

/// A batch that may draw, as its layer names it. `K` is what owns batches in the layer and changes
/// whole: a patch, or a batch itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shown<K> {
    /// Its owner.
    pub(crate) key: K,
    /// Its slot in the layer's pool, filled by [`SlotPool::fill_kept`].
    pub(crate) slot: SlotId,
    /// Drawn by map square and in the mirrors, not picked.
    pub(crate) by_square: bool,
    /// Hidden from the camera but not from the mirrors (by square only; a hidden picked batch is
    /// not named at all).
    pub(crate) hidden: bool,
}

// One batch that may draw: where its rows are and what the engine would cull it by.
#[derive(Clone, Copy, Debug)]
struct Part<K> {
    key: K,
    slot: SlotId,
    filling: u64,
    origin: [f32; 3],
    low: [f32; 3],
    high: [f32; 3],
    range: [f32; 2],
    hidden: bool,
    takes: bool,
}

// A look's batches by owner and slot, its own slot with its class and what its buffer holds. It has
// no slot before its first writing: most looks of a city are never in view.
#[derive(Debug)]
struct Look<K> {
    key: LookKey,
    parts: Vec<Part<K>>,
    slot: Option<(SlotId, u8)>,
    writing: u64,
    batches: usize,
}

/// A layer's merged draws.
pub(crate) struct Merged<K> {
    on: bool,
    // How far outside its bounds a batch draws (`extra_cull_margin`).
    margin_m: f32,
    // Owners whose batches changed since the last draw, or all of them.
    changed: Vec<K>,
    all_changed: bool,
    pool: SlotPool,
    looks: Vec<Look<K>>,
    // By slot of the layer's pool: the filling last written and the writing it was in
    // (a look's latest writing is what its buffer holds).
    held: Vec<(u64, u64)>,
    writings: u64,
    rows: Vec<f32>,
    // The view last picked for (`None`: to be picked again).
    seen_from: Option<Option<Seen>>,
    written: [u64; 2],
    // The list changed since the last draw: the cells' visibility is settled again.
    relisted: bool,
}

// How far outside the frustum a box lies, metres: of its farthest plane, zero or less inside.
fn outside_m(planes: &Planes, low: [f32; 3], high: [f32; 3]) -> f32 {
    planes.iter().fold(f32::NEG_INFINITY, |far, &[nx, ny, nz, d]| {
        let x = if nx > 0.0 { low[0] } else { high[0] };
        let y = if ny > 0.0 { low[1] } else { high[1] };
        let z = if nz > 0.0 { low[2] } else { high[2] };
        far.max(nx * x + ny * y + nz * z - d)
    })
}

// The distance from the eye to a box's centre, which the engine measures a visibility range by.
fn centre_distance(eye: [f32; 3], low: [f32; 3], high: [f32; 3]) -> f32 {
    (0..3)
        .map(|axis| ((low[axis] + high[axis]) * 0.5 - eye[axis]).powi(2))
        .sum::<f32>()
        .sqrt()
}

fn in_range(range: [f32; 2], distance: f32) -> bool {
    !(range[0] > 0.0 && distance < range[0]) && !(range[1] > 0.0 && distance > range[1])
}

fn wide_m(distance: f32) -> f32 {
    WIDE_M + WIDE_SHARE * distance
}

/// What a batch's own instance does when its look draws its colour: the shadow alone.
pub(crate) fn own_shadow(shadow: Shadow, merges: bool) -> Shadow {
    match shadow {
        Shadow::On if merges => Shadow::ShadowsOnly,
        other => other,
    }
}

impl<K: Copy + Ord> Default for Merged<K> {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl<K: Copy + Ord> Merged<K> {
    /// No draws yet, and merging off; a batch draws while it is within `margin_m` of the view.
    pub(crate) fn new(margin_m: f32) -> Self {
        Self {
            on: false,
            margin_m,
            changed: Vec::new(),
            all_changed: false,
            pool: SlotPool::new(LOOK_LIMIT, SPARE_LOOKS),
            looks: Vec::new(),
            held: Vec::new(),
            writings: 0,
            rows: Vec::new(),
            seen_from: None,
            written: [0; 2],
            relisted: false,
        }
    }

    /// Whether batches draw here rather than each by itself.
    pub(crate) fn is_on(&self) -> bool {
        self.on
    }

    /// Turns the merging on or off; the layer applies its batches' own shadows and
    /// visibility again.
    pub(crate) fn set_on(&mut self, on: bool) {
        self.on = on;
        self.all_changed = true;
    }

    /// A batch of `key` appeared, went, was written, shown, hidden or given another mesh. `O(1)`.
    pub(crate) fn mark_changed(&mut self, key: K) {
        if self.on && !self.all_changed {
            self.changed.push(key);
        }
    }

    /// Gives rewritten looks fresh storage (motion vectors drawn).
    pub(crate) fn set_fresh(&mut self, fresh: bool) {
        self.pool.set_fresh(fresh);
    }

    /// The looks' own slots, for inspection.
    pub(crate) fn pool(&self) -> &SlotPool {
        &self.pool
    }

    /// Looks and instances written since setup.
    pub(crate) fn written(&self) -> [u64; 2] {
        self.written
    }

    /// Frees every look (a renderer reset).
    pub(crate) fn clear(&mut self, backend: &mut impl RenderBackend) {
        self.pool.clear(backend);
        self.looks.clear();
        self.held.clear();
        self.changed.clear();
        self.seen_from = None;
        self.all_changed = true;
    }

    /// Draws for `view` (everything without one), after the frame's last change: takes what `shown`
    /// names for each owner that changed in place of its last batches, of all owners (`every`) after
    /// the merging was turned on or off, and draws what the view sees. `source` is the layer's pool.
    pub(crate) fn update<I: Iterator<Item = Shown<K>>>(
        &mut self,
        backend: &mut impl RenderBackend,
        source: &SlotPool,
        view: Option<Seen>,
        every: impl Iterator<Item = K>,
        shown: impl Fn(K) -> I,
    ) {
        if !self.on && self.looks.is_empty() {
            return;
        }
        let mut changed = std::mem::take(&mut self.changed);
        let all = std::mem::take(&mut self.all_changed);
        if all {
            changed.clear();
            changed.extend(every);
        }
        changed.sort_unstable();
        changed.dedup();
        if all || !changed.is_empty() {
            let on = self.on;
            let shown = changed.iter().filter(|_| on).flat_map(|&key| shown(key));
            self.list(source, all, &changed, shown);
        }
        changed.clear();
        self.changed = changed;
        self.draw(backend, source, view);
    }

    // Takes the batches `shown` names in place of those of the `changed` owners, of every owner
    // with `all`. `source` holds their rows, bounds and ranges.
    fn list(
        &mut self,
        source: &SlotPool,
        all: bool,
        changed: &[K],
        shown: impl Iterator<Item = Shown<K>>,
    ) {
        for look in &mut self.looks {
            look.parts.retain(|part| !all && changed.binary_search(&part.key).is_err());
        }
        self.seen_from = None;
        self.relisted = true;
        for Shown { key, slot, by_square, hidden } in shown {
            let held = source.slot(slot);
            let Some(drawn) = held.drawn(Role::Main) else {
                continue;
            };
            // The instance's own bounds, or those of its `MultiMesh`.
            let bounds = if drawn.aabb.is_zero_size() { held.multimesh_aabb() } else { drawn.aabb };
            debug_assert!(!bounds.is_zero_size(), "a merged batch states its bounds");
            let low: [f32; 3] = std::array::from_fn(|axis| {
                drawn.origin[axis] + bounds.position[axis] - self.margin_m
            });
            let part = Part {
                key,
                slot,
                filling: held.filling(),
                origin: drawn.origin,
                low,
                high: std::array::from_fn(|axis| low[axis] + bounds.size[axis] + 2.0 * self.margin_m),
                range: drawn.range,
                hidden,
                takes: false,
            };
            let kind = SlotKind { class: 0, ..held.kind() };
            let cell = [0, 2].map(|axis| (drawn.origin[axis] / CELL_M).floor() as i32);
            let look = LookKey { kind, material: drawn.material, cell: by_square.then_some(cell) };
            let at = self.looks.iter().position(|other| other.key == look).unwrap_or_else(|| {
                self.looks.push(Look { key: look, parts: Vec::new(), slot: None, writing: 0, batches: 0 });
                self.looks.len() - 1
            });
            // By owner and slot, so a buffer's order never depends on the order of arrival.
            let parts = &mut self.looks[at].parts;
            let place = parts.partition_point(|other| (other.key, other.slot) < (key, slot));
            parts.insert(place, part);
        }
    }

    // Draws the listed batches that `view` sees, all of them without one.
    fn draw(
        &mut self,
        backend: &mut impl RenderBackend,
        source: &SlotPool,
        view: Option<Seen>,
    ) {
        if self.seen_from == Some(view) {
            return;
        }
        self.seen_from = Some(view);
        let relisted = std::mem::take(&mut self.relisted);
        for at in 0..self.looks.len() {
            let cell = self.looks[at].key.cell.is_some();
            if cell && !relisted {
                continue;
            }
            if self.pick(at, view.as_ref()) {
                self.write(backend, source, at);
            }
            if cell {
                self.show_cell(backend, at);
            }
        }
        // A look whose last batch went gives its slot back, so what was seen once costs nothing.
        if relisted {
            let pool = &mut self.pool;
            self.looks.retain(|look| {
                let leaves = look.parts.is_empty();
                if let Some((slot, _)) = look.slot.filter(|_| leaves) {
                    pool.release(backend, slot);
                }
                !leaves
            });
        }
    }

    // A square draws in the main view while one of its batches is not hidden from the camera, and in
    // the mirrors while it holds any. `O(its batches)`.
    fn show_cell(&mut self, backend: &mut impl RenderBackend, look: usize) {
        let look = &self.looks[look];
        let Some((slot, _)) = look.slot else {
            return;
        };
        let drawn = Drawn {
            origin: [0.0; 3],
            aabb: Aabb::default(),
            range: [0.0; 2],
            material: look.key.material,
            shadow: Shadow::Off,
            visible: look.parts.iter().any(|part| !part.hidden),
        };
        self.pool.draw(backend, slot, Role::Main, drawn);
        let mirrored = Drawn { visible: !look.parts.is_empty(), ..drawn };
        self.pool.draw(backend, slot, Role::Reflection, mirrored);
    }

    /// Drops the instances in the reflection's world, which went or changed; the next draw makes
    /// them in the world registered then.
    pub(crate) fn drop_reflections(&mut self, backend: &mut impl RenderBackend) {
        self.pool.drop_reflections(backend);
        self.all_changed = true;
    }

    // Marks the batches a look would take, and returns whether its buffer must be written: it
    // lacks a batch in the view, or holds one out of its range or gone.
    fn pick(&mut self, look: usize, view: Option<&Seen>) -> bool {
        let Look { key, parts, writing, batches, .. } = &mut self.looks[look];
        let view = view.filter(|_| key.cell.is_none());
        let (mut due, mut present) = (false, 0);
        for part in parts {
            let (ranges, outside, wide) = match view {
                Some((planes, eye)) => {
                    let distance = centre_distance(*eye, part.low, part.high);
                    let outside = outside_m(planes, part.low, part.high);
                    (in_range(part.range, distance), outside, wide_m(distance))
                }
                None => (true, f32::NEG_INFINITY, 0.0),
            };
            part.takes = ranges && outside <= wide;
            let held = self.held.get(part.slot as usize) == Some(&(part.filling, *writing));
            present += usize::from(held);
            due |= if held { !ranges } else { ranges && outside <= SEEN_M };
        }
        due || present != *batches
    }

    // Writes the marked batches' rows as a look's buffer.
    fn write(
        &mut self,
        backend: &mut impl RenderBackend,
        source: &SlotPool,
        look: usize,
    ) {
        let look = &mut self.looks[look];
        let kind = look.key.kind;
        let stride = kind.stride();
        self.rows.clear();
        // Counted from one: a slot never written is in no look's writing.
        self.writings += 1;
        let (mut batches, mut low, mut high) = (0, [f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for part in &look.parts {
            if !part.takes {
                continue;
            }
            let at = part.slot as usize;
            if self.held.len() <= at {
                self.held.resize(at + 1, (0, 0));
            }
            self.held[at] = (part.filling, self.writings);
            batches += 1;
            let from = self.rows.len();
            self.rows.extend_from_slice(source.slot(part.slot).kept_rows());
            for row in self.rows[from..].chunks_exact_mut(stride) {
                for axis in 0..3 {
                    row[axis * 4 + 3] += part.origin[axis];
                }
            }
            for axis in 0..3 {
                low[axis] = low[axis].min(part.low[axis]);
                high[axis] = high[axis].max(part.high[axis]);
            }
        }
        look.batches = batches;
        look.writing = self.writings;
        let count = (self.rows.len() / stride) as u32;
        if count > 0 {
            let (wanted, _) = capacity_class(count);
            let fits = |class: u8| wanted <= class && class < wanted + SHRINK_CLASSES;
            if !look.slot.is_some_and(|(_, class)| fits(class)) {
                if let Some((slot, _)) = look.slot {
                    self.pool.release(backend, slot);
                }
                let slot = self.pool.acquire(backend, SlotKind { class: wanted, ..kind });
                look.slot = Some((slot.expect("fewer looks than the limit"), wanted));
            }
            let bounds = Aabb {
                position: low,
                size: std::array::from_fn(|axis| high[axis] - low[axis]),
            };
            if let Some((slot, _)) = look.slot {
                self.pool.refill(backend, slot, &self.rows, count, bounds);
            }
            self.written[0] += 1;
            self.written[1] += u64::from(count);
        }
        let Some((slot, _)) = look.slot.filter(|_| look.key.cell.is_none()) else {
            return;
        };
        let drawn = Drawn {
            origin: [0.0; 3],
            aabb: Aabb::default(),
            range: [0.0; 2],
            material: look.key.material,
            shadow: Shadow::Off,
            visible: count > 0,
        };
        self.pool.draw(backend, slot, Role::Main, drawn);
    }
}

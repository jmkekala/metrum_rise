// SPDX-License-Identifier: GPL-3.0-or-later

//! The fences of industrial plots on the simulation core (`PARCEL-13` round P13v,
//! `docs/parcels.md` section 21.3, step 8): each fenced plot's plan, kept from its border's
//! events (`vegetation_api/yard_border.rs`), and its instance rows on the visible ground by 512 m
//! chunk, published as the paving edges are (`simulation::buildings::lot_rows`).
//!
//! A plot is marked when its plan is made or dropped and when the ground changes under its
//! fence (a terrain stroke, an undo, a road's or a site's graded reach, a reset); a snapshot
//! builds up to `FENCE_POSTS_PER_SNAPSHOT` posts' worth of marked plots and republishes the
//! chunks whose rows changed. Render data only: nothing in the simulation reads it and
//! nothing is saved; a load plans every fence again from the loaded plots.
//!
//! **The row** (`FENCE_STRIDE` = 16 floats an instance, the paving edges' shape): a row-major
//! 3 x 4 transform (`x.x, y.x, z.x, origin.x, x.y, y.y, z.y, origin.y, x.z, y.z, z.z,
//! origin.z`), then the piece's `PIECE_*` code, the variant's index in the family's
//! `variants` (0, the default), and two zeros. A bay's X column runs from its first joint to
//! its second over the model's pitch (its scale along the fence and its vertical shear), Y is
//! up, Z the horizontal normal; its origin the joints' midpoint. A post stands plumb and
//! unscaled on the ground at its place. A gate stands unscaled at its edge plane's point, X
//! toward its opening's far side reversed (the pieces' +X), -Z into the plot.
//!
//! **The yard props** (round P13x, `plot/yard_props.rs`) share the store: each house's plan by
//! built parcel (`vegetation_api/yard_props.rs` makes it), its rows in the same chunks and the
//! same 16-float shape, a prop upright and unscaled with its pivot on the visible ground, its
//! code [`YARD_PIECE_BASE`] plus its kind's index in the registry's yard props, its variant
//! beside it; their grown footprints in a clearance index the vegetation reads. Marked, built
//! and cleared with the fences (a ground change under them, a load, a reset). A shop's lot props
//! (`PARCEL-92`, `plot/lot_props.rs`) are kept and drawn the same way, up to twelve a plot.
//!
//! **The grave rows** of a cemetery (`PARCEL-98`, `assets/asset/grave_row.rs`) share it too: a
//! placed building's planned rows by its yard key ([`GravePlot`]), of which the first `shown`
//! are drawn, their code [`GRAVE_PIECE_BASE`] plus the prop's index in the registry's grave
//! rows. A row is sheared along itself to the ground at its cell's two ends, as a bay is. The
//! beds are kept clear of plants whether or not a row stands. A log landing's stacks (`ECON-82`,
//! `assets/asset/pile_bed.rs`) are the same: a row a cell, the last one its low model while the
//! last load is under half.
//!
//! **The lamps** of a building's own yard prop parts (`PARCEL-101`, `MeshPart::lamp`) are rows
//! too, by the building's handle: the part's drawn pose, upright and unscaled, its code
//! [`YARD_LAMP_BASE`] plus the lamp's place in [`AssetRegistry::yard_lamps`]. The building layer
//! draws the model; no piece has the code, so the fence layer draws nothing for the row and only
//! the street lamps' book reads it. The paving edges' pass reads the ground under the parts and
//! sets the rows (`lot_edges.rs`).
//!
//! [`AssetRegistry::yard_lamps`]: crate::assets::AssetRegistry::yard_lamps

use std::collections::HashMap;

use godot::prelude::Vector2;
use rayon::prelude::*;

use crate::nodes::sim::core::state::SimCore;
use crate::assets::YardKind;
use crate::assets::asset::GraveRow;
use crate::assets::registry::GravePlan;
use crate::simulation::agriculture::FieldClearanceIndex;
use crate::simulation::buildings::allocator::LandId;
use crate::simulation::buildings::allocator::yard::YardKey;
use crate::simulation::buildings::lot_rows::{BuiltRows, LotRows, RowsPublication};
use crate::simulation::network::graph::RegionGraph;
use crate::simulation::parcels::plot::fence::FencePlan;
use crate::simulation::parcels::plot::yard_props::{PlotFrame, YardPlan, YardProp, YardScratch};
use crate::simulation::parcels::types::Point;

/// Floats an instance.
pub(crate) const FENCE_STRIDE: usize = 16;
/// Piece code: a post.
pub(crate) const PIECE_POST: f32 = 0.0;
/// Piece code: a full bay.
pub(crate) const PIECE_BAY: f32 = 1.0;
/// Piece code: the half bay.
pub(crate) const PIECE_HALF: f32 = 2.0;
/// Piece code: a gate's leaf; the gate's index in the family's gates (by opening, the right
/// hand first) is added: 3 and 4 the 4.5 m right and left, 5 and 6 the 6 m.
pub(crate) const PIECE_GATE: f32 = 3.0;
/// The ground under a parked leaf may differ by this much along its reach, metres, and the
/// leaf stands; else no leaf (it is never sheared). The leaf's bottom beam rides 90 mm above
/// the ground on its carriages, so the limit stays under that with a margin: ground rising
/// into the beam or a carriage in the air is never drawn.
pub(crate) const LEAF_LEVEL_M: f32 = 0.06;
// The posts of marked plots one snapshot builds at most (one plot at least).
const FENCE_POSTS_PER_SNAPSHOT: usize = 2_048;

/// One fenced plot's plan and what its rows need beside it.
#[derive(Clone, Debug)]
pub(crate) struct FencedPlot {
    /// The yard key's build generation: a plan of another build is not this one's.
    pub(crate) generation: u32,
    /// The frontage its border was planned with, by polygon edge (a road edit compares it).
    pub(crate) front: Vec<bool>,
    /// The plan, world millimetres.
    pub(crate) plan: FencePlan,
    /// The 512 m chunk its rows publish in.
    pub(crate) chunk: (i32, i32),
    /// The family's bay pitch, millimetres, and its greatest shear, thousandths.
    pub(crate) pitch_mm: i64,
    pub(crate) shear_permille: i64,
    /// The gate openings in the family's gate order, with their hand (right first).
    pub(crate) gate_codes: Vec<(i64, bool)>,
    /// The plan's bounds, world metres `[min x, min z, max x, max z]`.
    pub(crate) bounds: [f32; 4],
    /// The parcel polygon's box, world millimetres: where the borders beside it are found when
    /// the fence goes (the parcel has left the book by then).
    pub(crate) box_mm: [i64; 4],
}

/// Piece code of the first yard prop (round P13x): the kind's index in the registry's yard
/// props is added, the fences' codes lying below it.
pub(crate) const YARD_PIECE_BASE: f32 = 16.0;
/// The yard props' clearance cells, metres a side: a plant's test meets the few props of its
/// cell (a house's yard spans two or three).
pub(crate) const YARD_CLEAR_CELL_M: f32 = 16.0;

/// Piece code of the first grave row (`PARCEL-98`): the prop's index in the registry's grave
/// rows is added, the yard props' codes (at most 256) lying below it.
pub(crate) const GRAVE_PIECE_BASE: f32 = 512.0;

/// Piece code of the first lamp of the buildings' yard prop parts (`PARCEL-101`): its place in the
/// registry's yard lamps is added, the grave rows' codes (at most 512) lying below it.
pub(crate) const YARD_LAMP_BASE: f32 = 1024.0;

/// One placed building's grave rows (`PARCEL-98`) and what drawing them needs.
#[derive(Clone, Debug)]
pub(crate) struct GravePlot {
    /// The yard key's build generation.
    pub(crate) generation: u32,
    /// The planned rows and their props, asset-local, in the order they are shown.
    pub(crate) plan: GravePlan,
    /// The building's pose: the world point of its origin and its local X and Z axes.
    pub(crate) pose: [[f32; 2]; 3],
    /// How many rows stand, from the first; at most the plan's.
    pub(crate) shown: usize,
    /// Whether the last row shown is its cell's low one ([`GravePlan::low`]).
    pub(crate) last_low: bool,
    /// The beds' corners on the world, metres.
    pub(crate) beds: Vec<[Vector2; 4]>,
    /// The beds' bounds, world metres `[min x, min z, max x, max z]`.
    pub(crate) bounds: [f32; 4],
    /// The 512 m chunk its rows publish in.
    pub(crate) chunk: (i32, i32),
}

impl GravePlot {
    // The rows that stand, in order. O(1) to start.
    fn drawn(&self) -> impl Iterator<Item = &GraveRow> {
        let full = self.shown - usize::from(self.last_low && self.shown > 0);
        let last = self.plan.low.get(full..self.shown).unwrap_or_default();
        self.plan.rows.iter().take(full).chain(last)
    }
}

/// One plot's yard props (round P13x, `plot/yard_props.rs`; a shop's, `plot/lot_props.rs`) and
/// what their rows need.
#[derive(Clone, Debug)]
pub(crate) struct YardPlot {
    /// The yard key's build generation: props of another build are not this one's.
    pub(crate) generation: u32,
    /// A house's plan in the plot's frame; the empty one on a shop's plot.
    pub(crate) plan: YardPlan,
    /// A shop's lot props that stand, in the plot's frame; empty on a house's plot.
    pub(crate) lot: Box<[YardProp]>,
    /// The plot's frame, to draw the props on the world.
    pub(crate) frame: PlotFrame,
    /// The 512 m chunk its rows publish in.
    pub(crate) chunk: (i32, i32),
    /// The grown footprints' bounds, world metres `[min x, min z, max x, max z]`.
    pub(crate) bounds: [f32; 4],
}

impl YardPlot {
    /// The plot's props, a house's or a shop's, by their slot in the clearance index.
    pub(crate) fn props(&self) -> impl Iterator<Item = &YardProp> {
        self.plan.props.iter().flatten().chain(&self.lot)
    }
}

/// The fences' store: the plans by built parcel and their rows by chunk. The houses' yard props
/// (round P13x) share it: their plans by built parcel beside the fences', their rows in the same
/// chunks (a parcel holds a fence or props, the rows of both built when it is marked), and their
/// grown footprints in a clearance index the vegetation reads.
#[derive(Debug)]
pub(crate) struct LotFences {
    pub(crate) plans: HashMap<u64, FencedPlot>,
    rows: LotRows,
    /// The yard props by built parcel.
    pub(crate) yards: HashMap<u64, YardPlot>,
    /// The props' grown footprints, by `built id << 4 | prop`, by [`YARD_CLEAR_CELL_M`] cells.
    pub(crate) clearance: FieldClearanceIndex,
    /// The placed buildings' grave rows (`PARCEL-98`), by yard key. One a cemetery, so a city
    /// holds tens; their beds are in `clearance` ([`grave_clear_id`]).
    pub(crate) graves: HashMap<u64, GravePlot>,
    // The lamps' rows of the buildings with lit yard prop parts (`PARCEL-101`), by handle bits (a
    // placed building's yard key too, and no built parcel's), and the chunk they publish in.
    lamps: HashMap<u64, ((i32, i32), Vec<f32>)>,
    /// The yard plans' buffers, kept between plots.
    pub(crate) scratch: YardScratch,
    /// The registry's yard props, read again a plan (kept for its capacity).
    pub(crate) kinds: Vec<YardKind>,
    /// The last garden plan made for each yard (tests: round P13y's counts; the garden itself is
    /// the yard's planting record, `vegetation_api/yard_planting.rs`).
    #[cfg(test)]
    pub(crate) gardens: HashMap<YardKey, crate::simulation::parcels::plot::garden::GardenPlan>,
}

impl Default for LotFences {
    fn default() -> Self {
        Self {
            plans: HashMap::new(),
            rows: LotRows::default(),
            yards: HashMap::new(),
            clearance: FieldClearanceIndex::with_cell(YARD_CLEAR_CELL_M),
            graves: HashMap::new(),
            lamps: HashMap::new(),
            scratch: YardScratch::default(),
            kinds: Vec::new(),
            #[cfg(test)]
            gardens: HashMap::new(),
        }
    }
}

impl LotFences {
    /// The fences' half of a render snapshot. O(1).
    pub(crate) fn publication(&self) -> RowsPublication {
        self.rows.publication()
    }

    /// Whether the plot of `key` holds a fence plan of its build. O(1).
    pub(crate) fn holds(&self, key: YardKey) -> bool {
        self.plans
            .get(&key.0)
            .is_some_and(|p| p.generation == key.1)
    }

    /// Keeps `plot` as the plan of the parcel of `key` and marks its rows; whether the parcel
    /// held no plan before. O(1).
    pub(crate) fn insert(&mut self, key: YardKey, plot: FencedPlot) -> bool {
        self.rows.mark(key.0);
        self.plans.insert(key.0, plot).is_none()
    }

    /// Drops the plan of the parcel of `key` (of its build) and marks its rows; whether one was
    /// held. O(1).
    pub(crate) fn remove(&mut self, key: YardKey) -> bool {
        if !self.holds(key) {
            return false;
        }
        self.plans.remove(&key.0);
        self.rows.mark(key.0);
        true
    }

    /// Keeps `rows`, in chunk `chunk`, as the lamps of the building with handle bits `key`
    /// (`PARCEL-101`); none takes them out. The same rows mark nothing. O(rows).
    pub(crate) fn set_lamps(&mut self, key: u64, chunk: (i32, i32), rows: Vec<f32>) {
        let changed = if rows.is_empty() {
            self.lamps.remove(&key).is_some()
        } else {
            let now = (chunk, rows);
            let same = self.lamps.get(&key) == Some(&now);
            self.lamps.insert(key, now);
            !same
        };
        if changed {
            self.rows.mark(key);
        }
    }

    /// Drops every plan, every yard's props, every cemetery's rows and every building's lamps (a
    /// load: they are planned again from the loaded plots), their rows cleared at the next
    /// snapshot. O(plans + yards + cemeteries + lit buildings).
    pub(crate) fn clear(&mut self) {
        let keys: Vec<u64> = (self.plans.drain().map(|(k, _)| k))
            .chain(self.yards.drain().map(|(k, _)| k))
            .chain(self.graves.drain().map(|(k, _)| k))
            .chain(self.lamps.drain().map(|(k, _)| k))
            .collect();
        self.rows.mark_all(keys);
        self.clearance = FieldClearanceIndex::with_cell(YARD_CLEAR_CELL_M);
    }

    /// Marks every plan's and yard's rows (a ground reset). O(k log k).
    pub(crate) fn mark_all(&mut self) {
        let keys: Vec<u64> = (self.plans.keys().copied())
            .chain(self.yards.keys().copied())
            .chain(self.graves.keys().copied())
            .collect();
        self.rows.mark_all(keys);
    }

    /// Marks the rows of the plot on built parcel `parcel` when its fence's or its props'
    /// bounds meet `rect`. O(1).
    pub(crate) fn mark_ground(&mut self, parcel: u64, rect: [f32; 4]) {
        if self.plans.get(&parcel).is_some_and(|p| meets(p.bounds, rect))
            || self.yards.get(&parcel).is_some_and(|y| meets(y.bounds, rect))
        {
            self.rows.mark(parcel);
        }
    }

    /// Whether the parcel of `key` holds yard props of its build. O(1).
    pub(crate) fn holds_yard(&self, key: YardKey) -> bool {
        self.yards.get(&key.0).is_some_and(|y| y.generation == key.1)
    }

    /// Keeps `plot` as the yard props of the parcel of `key`, or none: the grown footprints
    /// (world metres) replace the parcel's in the clearance index, and its rows are marked. Returns
    /// the bounds of the props it held before, if any.
    /// `O(cells the footprints touch)`.
    pub(crate) fn set_yard(
        &mut self,
        key: YardKey,
        plot: Option<YardPlot>,
    ) -> Option<[f32; 4]> {
        let was = self.forget_yard(key.0);
        if let Some(plot) = plot {
            for (slot, prop) in plot.props().enumerate() {
                self.clearance.set(clear_id(key.0, slot), &grown_world(&plot.frame, prop));
            }
            self.yards.insert(key.0, plot);
        }
        if was.is_some() || self.yards.contains_key(&key.0) {
            self.rows.mark(key.0);
        }
        was
    }

    /// Drops the yard props of the parcel of `key` (of its build) and marks its rows; their
    /// bounds when any were held. `O(cells the footprints touch)`.
    pub(crate) fn remove_yard(&mut self, key: YardKey) -> Option<[f32; 4]> {
        if !self.holds_yard(key) {
            return None;
        }
        let was = self.forget_yard(key.0);
        self.rows.mark(key.0);
        was
    }

    // Forgets the parcel's props and their clearance, returning their bounds.
    fn forget_yard(&mut self, parcel: u64) -> Option<[f32; 4]> {
        let was = self.yards.remove(&parcel)?;
        for slot in 0..was.props().count() {
            self.clearance.set(clear_id(parcel, slot), &[]);
        }
        Some(was.bounds)
    }

    /// Marks the shown grave rows whose beds meet `rect`. O(cemeteries): one box test for each of
    /// the few a city holds, which no index would make cheaper.
    fn mark_grave_ground(&mut self, rect: [f32; 4]) {
        for (&key, plot) in &self.graves {
            if plot.shown > 0 && meets(plot.bounds, rect) {
                self.rows.mark(key);
            }
        }
    }

    /// Whether the building of `key` holds grave rows of its build. O(1).
    pub(crate) fn holds_graves(&self, key: YardKey) -> bool {
        (self.graves.get(&key.0)).is_some_and(|g| g.generation == key.1)
    }

    /// Keeps `plot` as the grave rows of the building of `key`, or none: its beds replace the
    /// building's in the clearance index. A plan made again for the same build keeps its count
    /// of shown rows. The rows are marked only when some were or are shown. Returns the bounds
    /// of the beds it held before. `O(cells the beds touch)`.
    pub(crate) fn set_graves(&mut self, key: YardKey, plot: Option<GravePlot>) -> Option<[f32; 4]> {
        let was = self.graves.remove(&key.0);
        for bed in 0..was.as_ref().map_or(0, |w| w.beds.len()) {
            self.clearance.set(grave_clear_id(key.0, bed), &[]);
        }
        let mut shown = was.as_ref().map_or(0, |w| w.shown);
        if let Some(mut plot) = plot {
            if let Some(was) = was.as_ref().filter(|w| w.generation == key.1) {
                (plot.shown, plot.last_low) = (was.shown, was.last_low);
            }
            plot.last_low &= plot.shown <= plot.plan.low.len();
            plot.shown = plot.shown.min(plot.plan.rows.len());
            shown = shown.max(plot.shown);
            for (bed, corners) in plot.beds.iter().enumerate() {
                self.clearance.set(grave_clear_id(key.0, bed), corners);
            }
            self.graves.insert(key.0, plot);
        }
        if shown > 0 {
            self.rows.mark(key.0);
        }
        was.map(|w| w.bounds)
    }

    /// Shows the first `shown` grave rows of the building of `key`
    /// ([`shown_rows`](crate::assets::asset::shown_rows)), clipped to its plan; whether that
    /// changed anything: the building's rows are marked only then. O(1).
    pub(crate) fn set_graves_shown(&mut self, key: YardKey, shown: usize) -> bool {
        self.set_stacks_shown(key, shown, false)
    }

    /// [`Self::set_graves_shown`] for a log landing's stacks (`ECON-82`), the last one shown low
    /// when `last_low`. O(1).
    pub(crate) fn set_stacks_shown(&mut self, key: YardKey, shown: usize, last_low: bool) -> bool {
        let Some(plot) = (self.graves.get_mut(&key.0)).filter(|g| g.generation == key.1) else {
            return false;
        };
        let shown = shown.min(plot.plan.rows.len());
        if (shown, last_low) == (plot.shown, plot.last_low) {
            return false;
        }
        (plot.shown, plot.last_low) = (shown, last_low);
        self.rows.mark(key.0);
        true
    }

    /// Whether any plot waits for its rows. O(1).
    pub(crate) fn has_dirty(&self) -> bool {
        self.rows.has_dirty()
    }
}

// The clearance index's id of a parcel's prop: its built id (below `LandId::BUILT_BIT`) and the
// prop's place in the plot's list, below 16.
const _: () = assert!(crate::simulation::parcels::plot::lot_props::LOT_PROPS_MAX <= 16);
fn clear_id(parcel: u64, slot: usize) -> usize {
    (((parcel & (LandId::BUILT_BIT - 1)) << 4) | slot as u64) as usize
}

// The clearance index's id of a bed of the building of yard key `key` (a placed building's, its
// handle's bits, `slot << 32 | generation`): apart from every prop's by the top bit, which no
// built id of a city reaches. Under it the whole 32-bit slot, the generation's low 25 bits and
// the bed in 5: two buildings share an id only after 2^25 reuses of one slot.
const _: () = assert!(crate::assets::asset::GRAVE_BEDS_MAX <= 32);
fn grave_clear_id(key: u64, bed: usize) -> usize {
    (1 << 63 | (key >> 32) << 30 | (key & 0x01ff_ffff) << 5 | bed as u64) as usize
}

// Whether two boxes `[min x, min z, max x, max z]` meet.
fn meets(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// A prop's grown footprint's corners on the world, metres. O(1).
pub(crate) fn grown_world(frame: &PlotFrame, prop: &YardProp) -> [Vector2; 4] {
    prop.grown.map(|c| {
        let [x, z] = frame.to_world(c);
        Vector2::new(x as f32, z as f32)
    })
}

/// The 512 m chunk of a world point in millimetres.
pub(crate) fn chunk_of(p: Point) -> (i32, i32) {
    let size = f64::from(RegionGraph::CHUNK_SIZE);
    (
        (p[0] as f64 / 1000.0 / size).floor() as i32,
        (p[1] as f64 / 1000.0 / size).floor() as i32,
    )
}

fn metres(p: Point) -> [f32; 2] {
    [(p[0] as f64 / 1000.0) as f32, (p[1] as f64 / 1000.0) as f32]
}

/// The rows of `plot` with `height` the visible ground at a world point, appended to `rows`:
/// its posts, its bays, its leaves (each where the ground under it is level to
/// [`LEAF_LEVEL_M`]). A bay steeper than the family's greatest shear is sheared that far, its
/// low end on the ground (the step shows at its high post). O(posts + bays + gates) height
/// reads.
pub(crate) fn fence_rows(
    plot: &FencedPlot,
    mut height: impl FnMut([f32; 2]) -> f32,
    rows: &mut Vec<f32>,
) {
    let mut push = |x: [f32; 3], z: [f32; 3], origin: [f32; 3], piece: f32| {
        rows.extend_from_slice(&[
            x[0], 0.0, z[0], origin[0], x[1], 1.0, z[1], origin[1], x[2], 0.0, z[2], origin[2],
            piece, 0.0, 0.0, 0.0,
        ]);
    };
    // each post's ground, by its index in the sorted posts
    let mut ground = Vec::with_capacity(plot.plan.posts.len());
    for &p in &plot.plan.posts {
        let at = metres(p);
        let h = height(at);
        ground.push(h);
        push(
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [at[0], h, at[1]],
            PIECE_POST,
        );
    }
    let post = |p: &Point| plot.plan.posts.binary_search(p).map(|i| ground[i]);
    let shear = plot.shear_permille as f32 / 1000.0;
    for bay in &plot.plan.bays {
        let (a, b) = (metres(bay.from), metres(bay.to));
        let (Ok(mut ha), Ok(mut hb)) = (post(&bay.from), post(&bay.to)) else {
            continue;
        };
        let run = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let rise = shear * run;
        // beyond the greatest shear: the low end on the ground, the high end below its post's
        if hb - ha > rise {
            hb = ha + rise;
        } else if ha - hb > rise {
            ha = hb + rise;
        }
        let pitch = if bay.half {
            plot.pitch_mm / 2
        } else {
            plot.pitch_mm
        } as f32
            / 1000.0;
        let x = [
            (b[0] - a[0]) / pitch,
            (hb - ha) / pitch,
            (b[1] - a[1]) / pitch,
        ];
        // Z = X x Y over the horizontal: (-x.z, 0, x.x), made unit
        let z = [-(b[1] - a[1]) / run, 0.0, (b[0] - a[0]) / run];
        let origin = [(a[0] + b[0]) * 0.5, (ha + hb) * 0.5, (a[1] + b[1]) * 0.5];
        push(x, z, origin, if bay.half { PIECE_HALF } else { PIECE_BAY });
    }
    for gate in &plot.plan.gates {
        let (edge, far) = (metres(gate.edge), metres(gate.toward));
        let reach = ((far[0] - edge[0]).powi(2) + (far[1] - edge[1]).powi(2)).sqrt();
        let dir = [(far[0] - edge[0]) / reach, (far[1] - edge[1]) / reach];
        let mid = [(edge[0] + far[0]) * 0.5, (edge[1] + far[1]) * 0.5];
        let hs = [height(edge), height(mid), height(far)];
        let (lo, hi) = (
            hs.iter().fold(f32::MAX, |m, &h| m.min(h)),
            hs.iter().fold(f32::MIN, |m, &h| m.max(h)),
        );
        if hi - lo > LEAF_LEVEL_M {
            continue;
        }
        let Some(code) = (plot.gate_codes.iter()).position(|&g| g == (gate.opening, gate.right))
        else {
            continue;
        };
        // a right gate parks toward +X, a left one toward -X: X is the parking direction for a
        // right gate and its reverse for a left one; Z = X x Y, so -Z lies into the plot
        let x = if gate.right { dir } else { [-dir[0], -dir[1]] };
        push(
            [x[0], 0.0, x[1]],
            [-x[1], 0.0, x[0]],
            [edge[0], hs[0], edge[1]],
            PIECE_GATE + code as f32,
        );
    }
}

/// The rows of a plot's yard props (round P13x) with `height` the visible ground at a world
/// point, appended to `rows`: each prop upright, unscaled, its pivot on the ground under it, its
/// +X and +Z the plan's turn on the world (`PlotFrame::turn_axes`), its code
/// [`YARD_PIECE_BASE`] plus its kind's index, then its variant. One height read a prop.
pub(crate) fn yard_rows(
    yard: &YardPlot,
    mut height: impl FnMut([f32; 2]) -> f32,
    rows: &mut Vec<f32>,
) {
    for prop in yard.props() {
        let at = yard.frame.to_world(prop.at).map(|v| v as f32);
        let (x, z) = yard.frame.turn_axes(prop.turn);
        let (x, z) = (x.map(|v| v as f32), z.map(|v| v as f32));
        rows.extend_from_slice(&[
            x[0],
            0.0,
            z[0],
            at[0],
            0.0,
            1.0,
            0.0,
            height(at),
            x[1],
            0.0,
            z[1],
            at[1],
            YARD_PIECE_BASE + f32::from(prop.kind),
            f32::from(prop.variant),
            0.0,
            0.0,
        ]);
    }
}

/// The first `shown` grave rows of `plan` (`PARCEL-98`) of a building at `pose` (its origin and
/// its local X and Z axes on the world) with `height` the visible ground at a world point,
/// appended to `rows`: each at its pivot, +Z the way its graves face, its X column sheared to
/// the ground at its cell's two ends and its pivot at their mean height. The asset editor writes
/// its preview with the same function (the identity pose on level ground). Two height reads a
/// row.
pub(crate) fn grave_rows(
    plan: &GravePlan,
    pose: [[f32; 2]; 3],
    shown: usize,
    height: impl FnMut([f32; 2]) -> f32,
    rows: &mut Vec<f32>,
) {
    place_rows(plan, plan.rows.iter().take(shown), pose, height, rows);
}

// `placed`, rows of `plan`, as [`grave_rows`] writes them.
fn place_rows<'a>(
    plan: &GravePlan,
    placed: impl Iterator<Item = &'a GraveRow>,
    [origin, basis_x, basis_z]: [[f32; 2]; 3],
    mut height: impl FnMut([f32; 2]) -> f32,
    rows: &mut Vec<f32>,
) {
    let turn = |[x, z]: [f32; 2]| {
        [
            basis_x[0] * x + basis_z[0] * z + 0.0,
            basis_x[1] * x + basis_z[1] * z + 0.0,
        ]
    };
    for row in placed {
        let Some((code, width)) = plan.props[usize::from(row.prop)] else {
            continue;
        };
        let at = turn(row.at);
        let at = [origin[0] + at[0], origin[1] + at[1]];
        let (x, z) = (turn([row.front[1], -row.front[0]]), turn(row.front));
        let end = |side: f32| [at[0] + x[0] * side * width, at[1] + x[1] * side * width];
        let (h0, h1) = (height(end(-0.5)), height(end(0.5)));
        rows.extend_from_slice(&[
            x[0],
            0.0,
            z[0],
            at[0],
            (h1 - h0) / width,
            1.0,
            0.0,
            (h0 + h1) * 0.5,
            x[1],
            0.0,
            z[1],
            at[1],
            GRAVE_PIECE_BASE + code as f32,
            f32::from(row.variant),
            0.0,
            0.0,
        ]);
    }
}

/// The level R benchmark's row build (`PARCEL-98`): the rows of `beds` planned and written, all
/// shown, on ground sloping along X, whose heights cost nothing. The city's share beside it is
/// two graded height reads a row. `O(R log R)`.
pub fn grave_row_build(
    beds: &[crate::assets::asset::GraveBed],
    kinds: &[Option<crate::assets::asset::GraveKind>],
) -> Vec<f32> {
    let props = (kinds.iter().enumerate())
        .map(|(index, kind)| Some((index as u32, (*kind)?.cell_mm[0] as f32 / 1000.0)))
        .collect();
    let rows = crate::assets::asset::plan_grave_rows(beds, kinds, [0.0; 2]);
    let count = rows.len();
    let mut out = Vec::with_capacity(count * FENCE_STRIDE);
    let pose = [[100.0, 50.0], [0.6, 0.8], [-0.8, 0.6]];
    grave_rows(&GravePlan { rows, props, ..Default::default() }, pose, count, |[x, _]| x * 0.05, &mut out);
    out
}

impl SimCore {
    /// Builds the rows of the next marked fenced plots (a snapshot's share; every one after a
    /// load or a ground reset) in parallel on the visible ground and republishes their chunks.
    /// Waits while the site index is being rebuilt. O(the taken plots' pieces) height reads;
    /// nothing when none is marked.
    pub(crate) fn build_lot_fences(&mut self) {
        if !self.lot_fences.has_dirty()
            || self.allocator.building_sites.len() != self.allocator.buildings.len()
        {
            return;
        }
        let (plans, yards) = (&self.lot_fences.plans, &self.lot_fences.yards);
        let (graves, lamps) = (&self.lot_fences.graves, &self.lot_fences.lamps);
        let weight = |key: u64| {
            plans.get(&key).map_or(1, |p| p.plan.posts.len())
                + graves.get(&key).map_or(0, |g| g.shown)
        };
        let taken = self.lot_fences.rows.take(FENCE_POSTS_PER_SNAPSHOT, weight);
        crate::debug::work::add(crate::debug::work::Work::FenceRows, taken.len() as u64);
        let built: Vec<BuiltRows> = crate::thread_pools::install(|| {
            taken
                .into_par_iter()
                .map(|key| {
                    let (plot, yard) = (plans.get(&key), yards.get(&key));
                    let (grave, lamp) = (graves.get(&key), lamps.get(&key));
                    let Some(chunk) = (plot.map(|p| p.chunk))
                        .or(yard.map(|y| y.chunk))
                        .or(grave.map(|g| g.chunk))
                        .or(lamp.map(|l| l.0))
                    else {
                        return (key, None, Vec::new());
                    };
                    let pieces = plot.map_or(0, |p| {
                        p.plan.posts.len() + p.plan.bays.len() + p.plan.gates.len()
                    }) + yard.map_or(0, |y| y.props().count())
                        + grave.map_or(0, |g| g.shown);
                    let lamp = lamp.map_or(&[][..], |l| &l.1);
                    let mut rows = Vec::with_capacity(pieces * FENCE_STRIDE + lamp.len());
                    self.with_graded_surface(|surface, scratch| {
                        let mut height = |[x, z]: [f32; 2]| {
                            surface.surface_height_at(f64::from(x), f64::from(z), scratch) as f32
                        };
                        if let Some(plot) = plot {
                            fence_rows(plot, &mut height, &mut rows);
                        }
                        if let Some(yard) = yard {
                            yard_rows(yard, &mut height, &mut rows);
                        }
                        if let Some(g) = grave {
                            place_rows(&g.plan, g.drawn(), g.pose, &mut height, &mut rows);
                        }
                    });
                    rows.extend_from_slice(lamp);
                    (key, Some(chunk), rows)
                })
                .collect()
        });
        self.lot_fences.rows.install(built);
    }

    /// Marks the fences, yard props and grave rows whose bounds meet `rect` (world `[min_x,
    /// min_z, max_x, max_z]`), the ground under them changed: the built parcels there, by the
    /// book's cell index, and the cemeteries. O(c log B) for the index's `c` cells, and one box
    /// test a cemetery.
    pub(crate) fn mark_lot_fence_ground(&mut self, rect: [f32; 4]) {
        self.lot_fences.mark_grave_ground(rect);
        if self.lot_fences.plans.is_empty() && self.lot_fences.yards.is_empty() {
            return;
        }
        let mm = rect.map(|v| (f64::from(v) * 1000.0).round() as i64);
        let mut ids = Vec::new();
        let book = &self.parcels;
        book.built().in_box(book.world(), mm, &mut ids);
        for id in ids {
            let parcel = crate::simulation::buildings::allocator::LandId::built(id).raw();
            self.lot_fences.mark_ground(parcel, rect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::parcels::plot::fence::{FenceBay, FenceGate};

    // One full bay from x = 0 to 2.5 m on ground rising `slope`.
    fn bay_on(slope: f32) -> Vec<f32> {
        let plot = FencedPlot {
            generation: 0,
            front: Vec::new(),
            plan: FencePlan {
                posts: vec![[0, 0], [2_500, 0]],
                bays: vec![FenceBay {
                    from: [0, 0],
                    to: [2_500, 0],
                    half: false,
                }],
                ..Default::default()
            },
            chunk: (0, 0),
            pitch_mm: 2_500,
            shear_permille: 150,
            gate_codes: Vec::new(),
            bounds: [0.0; 4],
            box_mm: [0; 4],
        };
        let mut rows = Vec::new();
        fence_rows(&plot, |[x, _]| x * slope, &mut rows);
        rows
    }

    /// The hillside's rule (round P13v): a bay follows its posts' ground up to the family's
    /// greatest shear (0.15); on steeper ground it is sheared that far, its low end on the
    /// ground, so its high end stands below its post's ground (a step at the post).
    #[test]
    fn a_bay_is_sheared_up_to_its_greatest_and_steps_beyond() {
        let rows = bay_on(0.1);
        assert_eq!(rows.len(), 3 * FENCE_STRIDE);
        let bay = &rows[2 * FENCE_STRIDE..];
        // X column (x.x, x.y, x.z) = (1, 0.1, 0): scale 1, rise 0.25 m over the bay
        assert_eq!([bay[0], bay[4], bay[8]], [1.0, 0.1, 0.0]);
        assert_eq!((bay[7], bay[12]), (0.125, PIECE_BAY));
        let rows = bay_on(0.3);
        let bay = &rows[2 * FENCE_STRIDE..];
        // 0.75 m of rise: sheared 0.15 (0.375 m), its low end on the ground at 0, its middle at
        // 0.1875, 0.375 m below the high post's ground
        assert!(
            (bay[4] - 0.15).abs() < 1e-6 && (bay[7] - 0.1875).abs() < 1e-6,
            "{bay:?}"
        );
        // the posts plumb on their ground
        assert_eq!((rows[7], rows[FENCE_STRIDE + 7]), (0.0, 0.75));
    }

    // One line of two rows, 6 m cells, at `x` 0 and 6 m.
    fn grave_plan() -> GravePlan {
        let row = |x: f32, prop: u8| crate::assets::asset::GraveRow {
            at: [x, 2.0],
            front: [0.0, 1.0],
            prop,
            variant: prop,
        };
        let props = vec![Some((4, 6.0)), Some((7, 6.0))];
        GravePlan { rows: vec![row(0.0, 0), row(6.0, 1)], props, ..Default::default() }
    }

    /// `PARCEL-98`: a grave row stands at its pivot turned with its building, upright on level
    /// ground, sheared along itself on a slope to the ground at its cell's ends; the rows not
    /// shown are not written.
    #[test]
    fn a_grave_row_follows_the_ground_along_itself() {
        let level = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let mut rows = Vec::new();
        grave_rows(&grave_plan(), level, 2, |_| 0.0, &mut rows);
        assert_eq!(rows.len(), 2 * FENCE_STRIDE);
        assert_eq!(rows[..16], [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 516.0, 0.0, 0.0, 0.0]);
        assert_eq!((rows[19], rows[28], rows[29]), (6.0, 519.0, 1.0));
        // a quarter turn at (100, 50): local +Z along the world's +X, local +X along its -Z
        let turned = [[100.0, 50.0], [0.0, -1.0], [1.0, 0.0]];
        let mut one = Vec::new();
        grave_rows(&grave_plan(), turned, 1, |[_, z]| z * 0.1, &mut one);
        assert_eq!(one.len(), FENCE_STRIDE);
        assert_eq!((one[3], one[11]), (102.0, 50.0));
        // its ends at z 53 and 47: 0.6 m down over 6 m, the pivot at the mean
        assert!((one[4] + 0.1).abs() < 1e-6 && (one[7] - 5.0).abs() < 1e-6, "{one:?}");
        assert_eq!(([one[0], one[8]], [one[2], one[10]]), ([0.0, -1.0], [1.0, 0.0]));
    }

    // The rows of one 6 m right gate parking from x = 0 over 8.42 m of ground rising `rise_m`
    // over the leaf's reach.
    fn leaf_on(rise_m: f32) -> Vec<f32> {
        let plot = FencedPlot {
            generation: 0,
            front: Vec::new(),
            plan: FencePlan {
                gates: vec![FenceGate {
                    edge: [0, 0],
                    toward: [8_420, 0],
                    opening: 6_000,
                    right: true,
                }],
                ..Default::default()
            },
            chunk: (0, 0),
            pitch_mm: 2_500,
            shear_permille: 150,
            gate_codes: vec![(6_000, true)],
            bounds: [0.0; 4],
            box_mm: [0; 4],
        };
        let mut rows = Vec::new();
        fence_rows(&plot, |[x, _]| x * rise_m / 8.42, &mut rows);
        rows
    }

    /// The parked leaf's rule: its bottom beam rides 90 mm above the ground, so the leaf is
    /// laid only where the ground under it varies by at most [`LEAF_LEVEL_M`] (60 mm); on
    /// ground that varies more (also the 61 to 100 mm the first rule let through) the opening
    /// stands open.
    #[test]
    fn a_leaf_parks_only_on_ground_level_under_its_bottom_beam() {
        assert!(LEAF_LEVEL_M < 0.09);
        for level in [0.0, 0.03, 0.055] {
            let rows = leaf_on(level);
            assert_eq!(rows.len(), FENCE_STRIDE, "a leaf on {level} m");
            assert_eq!(rows[12], PIECE_GATE);
        }
        for uneven in [0.065, 0.08, 0.095, 0.2] {
            assert!(leaf_on(uneven).is_empty(), "no leaf on {uneven} m");
        }
    }
}

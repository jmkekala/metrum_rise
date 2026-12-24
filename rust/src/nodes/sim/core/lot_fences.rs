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

use std::collections::HashMap;

use godot::prelude::Vector2;
use rayon::prelude::*;

use crate::nodes::sim::core::state::SimCore;
use crate::assets::YardKind;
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

    /// Drops every plan and every yard's props (a load: they are planned again from the loaded
    /// plots), their rows cleared at the next snapshot. O(plans + yards).
    pub(crate) fn clear(&mut self) {
        let keys: Vec<u64> = (self.plans.drain().map(|(k, _)| k))
            .chain(self.yards.drain().map(|(k, _)| k))
            .collect();
        self.rows.mark_all(keys);
        self.clearance = FieldClearanceIndex::with_cell(YARD_CLEAR_CELL_M);
    }

    /// Marks every plan's and yard's rows (a ground reset). O(k log k).
    pub(crate) fn mark_all(&mut self) {
        let keys: Vec<u64> = (self.plans.keys().copied())
            .chain(self.yards.keys().copied())
            .collect();
        self.rows.mark_all(keys);
    }

    /// Marks the rows of the plot on built parcel `parcel` when its fence's or its props'
    /// bounds meet `rect`. O(1).
    pub(crate) fn mark_ground(&mut self, parcel: u64, rect: [f32; 4]) {
        let meets = |b: [f32; 4]| b[0] <= rect[2] && rect[0] <= b[2] && b[1] <= rect[3] && rect[1] <= b[3];
        if self.plans.get(&parcel).is_some_and(|p| meets(p.bounds))
            || self.yards.get(&parcel).is_some_and(|y| meets(y.bounds))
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
        let weight = |key: u64| plans.get(&key).map_or(1, |p| p.plan.posts.len());
        let taken = self.lot_fences.rows.take(FENCE_POSTS_PER_SNAPSHOT, weight);
        crate::debug::work::add(crate::debug::work::Work::FenceRows, taken.len() as u64);
        let built: Vec<BuiltRows> = crate::thread_pools::install(|| {
            taken
                .into_par_iter()
                .map(|key| {
                    let (plot, yard) = (plans.get(&key), yards.get(&key));
                    let Some(chunk) = plot.map(|p| p.chunk).or(yard.map(|y| y.chunk)) else {
                        return (key, None, Vec::new());
                    };
                    let pieces = plot.map_or(0, |p| {
                        p.plan.posts.len() + p.plan.bays.len() + p.plan.gates.len()
                    }) + yard.map_or(0, |y| y.props().count());
                    let mut rows = Vec::with_capacity(pieces * FENCE_STRIDE);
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
                    });
                    (key, Some(chunk), rows)
                })
                .collect()
        });
        self.lot_fences.rows.install(built);
    }

    /// Marks the fences whose bounds meet `rect` (world `[min_x, min_z, max_x, max_z]`), the
    /// ground under them changed: the built parcels there, by the book's cell index.
    /// O(c log B) for the index's `c` cells.
    pub(crate) fn mark_lot_fence_ground(&mut self, rect: [f32; 4]) {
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

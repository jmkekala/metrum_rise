// SPDX-License-Identifier: GPL-3.0-or-later

//! Zoned blocks on open land (`PARCEL-39`, `docs/parcels.md` section 20.32, rules 3 to 7, and
//! "Amendment: round SU2", the window rule): the land of hand-painted stretches made from the
//! painted curb alone, beside the blocks of large land of `large`. Called by its tests and the
//! query's `--zoned-blocks` only: the game cuts the store's blocks as before.
//!
//! One function makes them: [`BlockStore::zoned_window`], the window rule, which makes the
//! zoned land again from the lines, cell by cell, in a window round an edit, and gives the
//! standing entries to drop, to keep and to make. From nothing
//! ([`BlockStore::zoned_blocks`]) is the same call with the whole world as the edit. The steps
//! and their files:
//!
//! - `land`: the zoned curb (rule 3, 20.2's matching), the shapes it lays (rule 4) and each
//!   cell's land less its road land (rule 5), from the lines listed in the cells round the
//!   window; the cells' pieces joined into parts (step 2).
//! - `window`: the walk that classes a part as over or under the bound (step 3), the scope
//!   (step 4), the tie ranks, and the entries kept, dropped and made (step 6); the standing
//!   entries ([`OpenBlocks`]).
//! - `make`: a part under the bound made whole (rule 6), and rule 7's fall-back per world cell
//!   with round CL2's corner rule (decision 51) through `corner` (step 5).
//!
//! **No new spatial structure.** The curb is read per world cell from the store
//! (`BlockStore::held_curb`), the rings of closed blocks per cell from its chunk index
//! (`BlockStore::rings_in`), the lines by the cells of their boxes (`FrontageLines::in_box`),
//! the built land by the caller's box query; the outline's labels use large land's 8 m lookup
//! of curb edges (`large::Lookup`); the standing entries are listed per world cell by their
//! boxes in an ordered set, the form of the lines' cell list.

mod land;
#[cfg(test)]
mod land_tests;
mod make;
mod window;

use super::super::frontage::{FrontageLine, FrontageLines, LINE_TOLERANCE_MM};
use super::super::types::Point;
use super::curb::cells_of;
use super::large::{Cell, LARGE_REACH_MM};
use super::loops::bounds_of;
use super::{BlockStore, Defect, RoadBlock};
pub(super) use land::COVER_TOLERANCE_MM;
use land::Reads;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
pub(super) use window::one_key_for_ties;

/// Rule 7's bound in millimetres: a zoned block whose box is at most this on both axes is made
/// whole; a larger one is parted at world cell lines. The user's value for now (2026-12-11),
/// to be set finally by timed rows.
pub const ZONED_BLOCK_BOUND_MM: i64 = 1_024_000;

/// The edit's reach `G` of the window rule, in millimetres: the store's reach after a changed
/// curb (two aprons, the seam and its margin, section 3.11) and the lines' tolerance `T`. No
/// zoned shape an edit changes lies farther from the edit's boxes.
pub const ZONED_EDIT_REACH_MM: i64 = LARGE_REACH_MM + LINE_TOLERANCE_MM;

// Round PF4 (section 20.32): the maker's per-cell and per-part work goes to the worker pool
// only from these counts; under them it runs on the calling thread, by the same function in
// the same order (`thread_pools::map_short_on_caller`), so the products are the same bits.
// Cells: those of a call of rule 5 that hold a shape (a cell with none costs a lookup); a cell
// of rule 7's fall-back counts as the nine cells whose land it reads. Measured on the release
// test build, eight workers against one (round PF1 and round PF4's tables): the windows of the
// towns and of Kuopio (9 to 28 cells, at most 20 read) read 1.2 to 4 times slower on the pool,
// while the benchmark city's windows of a building (about 25 cells holding the taken land of
// its buildings, fall-back 9) and of the world (201) read 1.5 to 2 times faster there.
const POOL_CELLS: usize = 16;
// Parts under the bound made whole (rule 6, step 5): a few on a town's window, each one
// outline's labels and corners; hundreds from nothing.
const POOL_PARTS: usize = 16;

/// What the maker did, counted: the proof that its work follows the edit and rule 7's box, and
/// the counts of round U1's cost probe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZonedCounters {
    /// World cells whose curb was read (summed over the window's growths).
    pub cells_read: u64,
    /// Curb edges read (the edges of those cells' stretches).
    pub curb_edges: u64,
    /// Curb edges zoned with a land use, in whole or in part.
    pub zoned_edges: u64,
    /// Shapes laid (rule 4), the built parcels and taken land among them.
    pub shapes: u64,
    /// Built parcels and taken land read that the zoned curb's shapes cover (rule PF1-b): they
    /// lay no shape of their own.
    pub covered: u64,
    /// Built parcels and taken land read, not covered, that lie inside closed blocks' land (rule
    /// 4 as amended by the user on 2026-12-14): they lay no shape of their own either.
    pub closed: u64,
    /// Overlays the closed-land test ran (round PA44c): built polygons read, not covered, that
    /// its plain case did not answer (one that meets or holds a loop of closed land, or that lies
    /// outside it). The other overlays are counted in `overlays`.
    pub closed_overlays: u64,
    /// Overlays run.
    pub overlays: u64,
    /// Vertices given to those overlays.
    pub overlay_vertices: u64,
    /// Connected parts of the zoned land in the window (rule 6) before any is dropped.
    pub parts: u64,
    /// Parts dropped: no zoned curb and no built parcel on them, or no street edge.
    pub dropped: u64,
    /// Parts seen over the bound, whose land rule 7's fall-back parts at cell lines.
    pub parted: u64,
    /// The most outline vertices of a block made.
    pub largest_outline: u64,
    /// World cells in the window at its end.
    pub window_cells: u64,
    /// Cells of the fall-back's scope `Q`.
    pub fall_back_cells: u64,
    /// Standing entries in scope (blocks and defects).
    pub in_scope: u64,
    /// Blocks made by the window, kept or new.
    pub made: u64,
    /// Standing blocks made again the same and kept.
    pub kept: u64,
}

/// The zoned blocks of open land, and the land that gave none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZonedBlocks {
    /// The blocks, in the order of [`super::RoadBlocks`]: by the world place of their smallest
    /// vertex, then their outlines. Each is `BlockLand::Large` of the cell that holds its
    /// smallest vertex (a whole block) or of the cell that parted it (rule 7's fall-back), its
    /// origin the corner of the cell of its least side end (round U2b's frame, `make::frame_of`).
    pub blocks: Vec<RoadBlock>,
    /// The keys of the blocks that rule 7's fall-back made, ascending: parts of zonings larger
    /// than the bound, parted at world cell lines.
    pub parted: Vec<u64>,
    /// The land that gave no block, ordered as [`super::RoadBlocks`] orders it.
    pub defects: Vec<Defect>,
    /// What the maker did.
    pub counters: ZonedCounters,
}

/// An edit as the window rule reads it (`E`): boxes that are grown by
/// [`ZONED_EDIT_REACH_MM`], world cells that are not, or the whole world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZonedEdit {
    /// The box of every line a step adds or drops: world millimetres, `[least x, least z,
    /// greatest x, greatest z]`.
    pub boxes: Vec<[i64; 4]>,
    /// The world cells a road edit made again (every cell whose curb of open land or whose
    /// closed rings can differ: the store's cells within `LARGE_REACH_MM` of the changed curb),
    /// taken as they are.
    pub cells: Vec<(i32, i32)>,
    /// The box of every built parcel or taken land placed or released, world millimetres, taken
    /// as it is: built land changes no shape but its own polygon (rule PF1-a, section 20.32,
    /// "As built: round PF2"), so its box is its region, with no reach and no curb edge.
    pub built: Vec<[i64; 4]>,
    /// The whole world: a load, or the book from nothing.
    pub world: bool,
}

impl ZonedEdit {
    /// The whole world as the edit: the blocks from nothing.
    pub fn world() -> ZonedEdit {
        ZonedEdit {
            world: true,
            ..ZonedEdit::default()
        }
    }
}

/// What a standing open entry is to the window rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ZonedClass {
    /// A zoning under the bound, made whole (rule 6); its entry's box is its zoning's.
    Whole,
    /// A block of rule 7's fall-back, of the world cell that parted it; its entry's box is its
    /// own.
    Parted {
        /// The cell (`BlockLand::Large`'s).
        cell: (i32, i32),
    },
}

/// A standing open entry: a zoned block with what the window rule reads of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenBlock {
    /// The block.
    pub block: RoadBlock,
    /// Whole or parted.
    pub class: ZonedClass,
    /// For a whole block, the fold of its sides' end keys before its tie rank (its key, but
    /// where two blocks share it); 0 for a parted block.
    pub base: u64,
    /// The box the entry is listed by, world millimetres: its zoning's land for a whole block,
    /// its own outline for a parted one.
    pub zoning: [i64; 4],
}

/// Land in the window that gave no block, with what the window rule reads of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenDefect {
    /// The defect.
    pub defect: Defect,
    /// Of a zoning under the bound (or a cell's land), or of a fall-back cell.
    pub class: ZonedClass,
    /// The box it is listed by: its zoning's, its cell's.
    pub zoning: [i64; 4],
}

/// What one edit does to the standing open entries: the result of
/// [`BlockStore::zoned_window`], put in place by [`OpenBlocks::apply`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZonedWindow {
    /// The keys of the standing blocks in scope that are not made again the same, ascending.
    pub drop: Vec<u64>,
    /// The keys of the standing blocks in scope made again the same (key, block, class and
    /// box), ascending: their cut stands.
    pub keep: Vec<u64>,
    /// The blocks made that do not stand, in ascending key order: each is cut by 20.3.
    pub make: Vec<OpenBlock>,
    /// The standing defects in scope, by their numbers in [`OpenBlocks`].
    pub drop_defects: Vec<u64>,
    /// The defects found in scope.
    pub make_defects: Vec<OpenDefect>,
    /// What the window did.
    pub counters: ZonedCounters,
}

// What an entry of the cell list names: a block by its key, a defect by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Held {
    Block(u64),
    Defect(u64),
}

/// The standing open entries, as the window rule reads and updates them: the blocks by key,
/// the defects by number, both listed per 512 m world cell by their boxes, and the whole
/// blocks by their base keys. Kept between edits by its caller; nothing of it is saved.
#[derive(Clone, Debug)]
pub struct OpenBlocks {
    blocks: BTreeMap<u64, OpenBlock>,
    defects: BTreeMap<u64, OpenDefect>,
    next_defect: u64,
    by_cell: BTreeSet<(Cell, Held)>,
    by_base: BTreeSet<(u64, u64)>,
    world: super::WorldFrame,
}

impl BlockStore {
    /// The zoned blocks of open land that `lines` and `built` give on the store's curb
    /// (`docs/parcels.md` section 20.32, rules 3 to 7), made from nothing: the window rule
    /// with the whole world as the edit and no standing entry. The store does not change.
    /// `built` are the built parcels and taken land, in world millimetres, either way round:
    /// each is zoned land of its own, and those in a closed block are taken out with it.
    ///
    /// Cost as [`Self::zoned_window`] states for the whole world: it reads the curb of the
    /// cells the lines and the built polygons touch and of the cells round them.
    pub fn zoned_blocks(&self, lines: &FrontageLines, built: &[Vec<Point>]) -> ZonedBlocks {
        let world = *self.frame();
        let by_cell = built_by_cell(&world, built);
        let built_in = |b: [i64; 4]| built_meeting(&world, built, &by_cell, b);
        let mut open = OpenBlocks::new(world);
        let made = self.zoned_window(lines, &built_in, &open, &ZonedEdit::world());
        let counters = made.counters;
        open.apply(made);
        ZonedBlocks {
            counters,
            ..open.zoned()
        }
    }

    /// Test only: every zoned shape (rule 4) that `lines` and `built` lay on the store's curb,
    /// world millimetres, ascending.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn zoned_shapes(
        &self,
        lines: &FrontageLines,
        built: &[Vec<Point>],
    ) -> Vec<Vec<Point>> {
        let world = *self.frame();
        let by_cell = built_by_cell(&world, built);
        let built_in = |b: [i64; 4]| built_meeting(&world, built, &by_cell, b);
        let reads = Reads {
            curb_of: &|c| self.held_curb(c),
            rings_of: &|c| self.rings_in(c),
            lines,
            built: &built_in,
            world: &world,
        };
        let mut cells: BTreeSet<Cell> = BTreeSet::new();
        for line in lines.iter() {
            cells.extend(lines.cells_of_line(line));
        }
        for polygon in built {
            cells.extend(cells_of(&world, bounds_of(polygon), 0));
        }
        let window = land::grown_cells(&cells, 1);
        let ground = land::Ground::new(
            &reads,
            &land::Inputs::of(&reads, &window),
            &mut ZonedCounters::default(),
        );
        let mut shapes: Vec<Vec<Point>> = ground.shapes.into_iter().map(|(_, _, s)| s).collect();
        shapes.sort_unstable();
        shapes
    }

    /// The boxes of the edit's region `E'` for `edit` (step 1 of the window rule), world
    /// millimetres: its boxes grown by [`ZONED_EDIT_REACH_MM`] and every curb edge of the cells
    /// they touch that meets them, whole, grown by as much. Monotone: an edit whose boxes lie in
    /// `edit`'s boxes has its region in these (the zoning tool's press bounds its copy by it,
    /// round U2c). With them the boxes of the built land `built` gives that meets them (rule
    /// PF1-b, round PF5: its cover can change). `O(c E + b)` for the `c` cells, their `E` curb
    /// edges and the `b` built polygons meeting the boxes.
    pub fn zoned_region(
        &self,
        lines: &FrontageLines,
        built: &dyn Fn([i64; 4]) -> Vec<Vec<Point>>,
        edit: &ZonedEdit,
    ) -> Vec<[i64; 4]> {
        let reads = Reads {
            curb_of: &|c| self.held_curb(c),
            rings_of: &|c| self.rings_in(c),
            lines,
            built,
            world: self.frame(),
        };
        window::region_boxes(&reads, edit)
    }

    /// Test only, `G`'s sufficiency (section 20.32, "Amendment: round SU2", "not settled"):
    /// every `step`-th line of `lines` taken out in turn, each zoned shape laid with it and not
    /// without it, or the other way, must have every vertex in the edit's region `E'` (the
    /// line's box grown by [`ZONED_EDIT_REACH_MM`], and the curb edges that meets, whole,
    /// grown by as much); panics where one does not. Returns the greatest distance of a
    /// changed shape past its line's box, in millimetres, and how many changed shapes reached
    /// past the line's box grown by `G` (those the edges' boxes hold).
    #[cfg(any(test, feature = "test-support"))]
    pub fn zoned_reach_check(
        &self,
        lines: &FrontageLines,
        built: &[Vec<Point>],
        step: usize,
    ) -> (i64, usize) {
        let all = self.zoned_shapes(lines, built);
        let (mut most, mut past_g) = (0, 0);
        for line in lines.iter().step_by(step.max(1)) {
            let mut without = lines.clone();
            without.remove(line.id);
            let less = self.zoned_shapes(&without, built);
            let lb = bounds_of(&line.points);
            let edit = ZonedEdit {
                boxes: vec![lb],
                ..ZonedEdit::default()
            };
            let region = self.zoned_region(lines, &|_| Vec::new(), &edit);
            let differ = (all.iter().filter(|s| less.binary_search(s).is_err()))
                .chain(less.iter().filter(|s| all.binary_search(s).is_err()));
            for shape in differ {
                let b = bounds_of(shape);
                let past = [lb[0] - b[0], lb[1] - b[1], b[2] - lb[2], b[3] - lb[3]];
                let reach = past.into_iter().max().unwrap_or(0);
                most = most.max(reach);
                past_g += usize::from(reach > ZONED_EDIT_REACH_MM);
                let held = |p: &Point| {
                    (region.iter())
                        .any(|r| r[0] <= p[0] && p[0] <= r[2] && r[1] <= p[1] && p[1] <= r[3])
                };
                assert!(
                    shape.iter().all(held),
                    "a shape of line {} reaches out of the edit's region ({reach} mm past its box)",
                    line.id
                );
            }
        }
        (most, past_g)
    }

    /// The window rule (section 20.32, "Amendment: round SU2", item 1) for `edit` on the state
    /// after it: the zoned land made again from `lines` and the built land `built` gives (the
    /// built parcels and taken land whose boxes meet a box, world millimetres), cell by cell in
    /// a window round the edit, grown only until rule 7's question is answered; the standing
    /// entries `standing` in scope to drop or keep and the blocks to make. A pure function of
    /// what it reads: the store's curb and rings by cell, the lines' and the built land's cell
    /// lists, the standing entries' cell list.
    ///
    /// **Bound**, never the zoning or the city ([`ZonedReach`]; proved in section 20.32, "As
    /// built: round U4c"): with `C0` the cells of the edit's region `E'` (its boxes grown by
    /// [`ZONED_EDIT_REACH_MM`] and the curb edges that meet them), the fall-back's cells `Q` lie
    /// within three cells of `C0`; the window is the cells round `C0` and `Q`, grown across a
    /// cell line only while a part that meets `E'` or touches a cell round `Q` is within the
    /// bound and open there, so it lies within seven cells of `C0`; the curb read lies within
    /// ten, and round the built land that meets the window. Debug builds assert the first two
    /// on every edit. Per window: `Ground::new`'s bound on the
    /// cells within three of it, rule 5 once per cell (`O(v log v)`), the join `O(V log V)`,
    /// the labels and keys of the blocks made (`O(n E_8 + n^2)` each), the fall-back `O(v log
    /// v)` per cell of `Q`, and `O(d log B)` for the `d` standing entries in scope. Cells,
    /// parts and fall-back cells are worked in parallel (Rayon); the result does not depend on
    /// the worker count, the order of the lines or the order of the edit's boxes.
    pub fn zoned_window(
        &self,
        lines: &FrontageLines,
        built: &dyn Fn([i64; 4]) -> Vec<Vec<Point>>,
        standing: &OpenBlocks,
        edit: &ZonedEdit,
    ) -> ZonedWindow {
        let reads = Reads {
            curb_of: &|c| self.held_curb(c),
            rings_of: &|c| self.rings_in(c),
            lines,
            built,
            world: self.frame(),
        };
        window::window(&reads, standing, edit)
    }
}

/// How far the window rule can reach for an edit, and for every edit whose boxes lie in its
/// boxes (section 20.32, "As built: round U4c"): boxes of whole world cells about `C0`, the
/// cells of the edit's region. The zoning tool's press sizes its copies by it
/// ([`BlockStore::zoned_reach`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZonedReach {
    world: super::WorldFrame,
    // the least and greatest cell of `C0`
    cells: [Cell; 2],
}

impl ZonedReach {
    // The cells within `k` of `C0`'s box as a box in world millimetres; its far sides one
    // millimetre short of the next cells when `inner`, so that it touches those cells alone.
    fn within(&self, k: i32, inner: bool) -> [i64; 4] {
        let [lo, hi] = self.cells;
        let near = self.world.cell_corner((lo.0 - k, lo.1 - k));
        let far = self.world.cell_corner((hi.0 + k + 1, hi.1 + k + 1));
        let less = i64::from(inner);
        [near[0], near[1], far[0] - less, far[1] - less]
    }

    /// The box that touches the cells where the entries the rule asks for are listed, and
    /// those alone: within four cells of `C0`. Every block the rule makes, keeps or drops lies
    /// in it.
    pub fn entries(&self) -> [i64; 4] {
        self.within(window::ENTRY_REACH_CELLS, true)
    }

    /// The rectangles of the cells the window can hold, their far lines included: within seven
    /// cells of `C0`. The rule reads the built land that meets it.
    pub fn window(&self) -> [i64; 4] {
        self.within(window::WINDOW_REACH_CELLS, false)
    }

    /// The box that touches the cells whose curb and rings the rule can read, and those alone:
    /// within ten cells of `C0`. Built land that meets [`Self::window`] has the curb round its
    /// own cells read besides.
    pub fn reads(&self) -> [i64; 4] {
        self.within(window::READ_REACH_CELLS, true)
    }
}

impl BlockStore {
    /// The reach of the window rule for `edit` ([`ZonedReach`]); `None` for an edit of no box
    /// and no cell. Monotone as [`Self::zoned_region`] is: an edit whose boxes lie in `edit`'s
    /// has its `C0` in this one's, so its window, its reads and the entries it asks for lie in
    /// this reach, whatever it draws (but for two whole blocks with one base key, whose tie
    /// brings the second's box into `E'`: none on real land). `built` as for
    /// [`Self::zoned_region`]. `O(c E + b)` as the region.
    pub fn zoned_reach(
        &self,
        lines: &FrontageLines,
        built: &dyn Fn([i64; 4]) -> Vec<Vec<Point>>,
        edit: &ZonedEdit,
    ) -> Option<ZonedReach> {
        let reads = Reads {
            curb_of: &|c| self.held_curb(c),
            rings_of: &|c| self.rings_in(c),
            lines,
            built,
            world: self.frame(),
        };
        window::region_cell_box(&reads, edit).map(|cells| ZonedReach {
            world: *self.frame(),
            cells,
        })
    }
}

impl BlockStore {
    /// Rule PF1-b (section 20.32, "As built: round PF5"): whether the shapes the zoned curb lays
    /// by `lines` cover the built parcel or taken land `polygon` (world millimetres, either way
    /// round), so that it lays no shape of its own and is no input of rules 5 to 7: adding or
    /// releasing it changes no zoned block. The same test the window rule and the blocks from
    /// nothing make. Rules 3 and 4 on the curb of the cells within three of the polygon's and
    /// one overlay: it follows the polygon and the zoning round it, never the city.
    pub fn built_covered(&self, lines: &FrontageLines, polygon: &[Point]) -> bool {
        let reads = Reads {
            curb_of: &|c| self.held_curb(c),
            rings_of: &|c| self.rings_in(c),
            lines,
            built: &|_| Vec::new(),
            world: self.frame(),
        };
        land::built_covered(&reads, polygon)
    }

    /// Rule 4 as amended by the user on 2026-12-14 (section 20.32, "As built: round PA44b"):
    /// whether the built parcel or taken land `polygon` (world millimetres, either way round)
    /// lies inside closed blocks' land, so that it is no input of rules 5 to 7 and adding or
    /// releasing it changes no zoned block. The same test the window rule and the blocks from
    /// nothing make. It reads the rings of the polygon's cells and runs one overlay: it follows
    /// the polygon and the blocks under it, never the city.
    pub fn built_in_closed_land(&self, polygon: &[Point]) -> bool {
        land::in_closed_land(&|c| self.rings_in(c), self.frame(), polygon, &mut ZonedCounters::default())
    }

    /// Test only (round PA44c): [`Self::built_in_closed_land`] with its plain case and by the
    /// overlay alone, each with the overlays it ran.
    #[cfg(any(test, feature = "test-support"))]
    pub fn closed_land_both(&self, polygon: &[Point]) -> [(bool, u64); 2] {
        let rings_of = |c| self.rings_in(c);
        let (mut fast, mut slow) = (ZonedCounters::default(), ZonedCounters::default());
        let plain = land::in_closed_land(&rings_of, self.frame(), polygon, &mut fast);
        let overlay = land::in_closed_land_by_overlay(&rings_of, self.frame(), polygon, &mut slow);
        [(plain, fast.closed_overlays), (overlay, slow.closed_overlays)]
    }

    /// Round PF2's fix 1 (section 20.32, "As built: round PF2"): whether the lines `step` (a
    /// line step's added and dropped lines, those still in `lines` told apart by id) can change
    /// the zoned land of open land on the store's curb. `false` proves that the zoned blocks
    /// from nothing are the same with and without them, so the window rule need not run: no
    /// line of `step` matches a street edge of open curb by rule 3, and none changes the sides
    /// rule 3 walks for a standing line. Follows the step's lines and the curb of their cells
    /// and of the cells round those, never the city (the bound is stated at the match).
    pub fn step_moves_open_land(&self, lines: &FrontageLines, step: &[&FrontageLine]) -> bool {
        land::step_moves_open_land(&|c| self.held_curb(c), lines, step)
    }

    /// Round PF2's press: whether any line inside `area` (world millimetres: the box of every
    /// line a gesture can write, grown by `T`) can change the zoned land of open land, with the
    /// lines of `lines` standing. `false` proves [`Self::step_moves_open_land`] false for every
    /// gesture in the area. `O(c E)` for the area's `c` cells and their `E` curb edges, and the
    /// cell lookups of the lines round the cells with a street edge.
    pub fn area_moves_open_land(&self, lines: &FrontageLines, area: [i64; 4]) -> bool {
        land::area_moves_open_land(&|c| self.held_curb(c), lines, area)
    }
}

/// What the window rule reads of the store, copied for the zoning tool's live preview (section
/// 20.32, "Amendment: round SU2", item 2; round U2b): the curb of open land and the rings of
/// closed blocks of the world cells in a box, both by shared pointer (no stretch and no ring is
/// copied; round U4c). Made under the core once a press ([`BlockStore::curb_copy`]); the window
/// runs on it off the core ([`CurbCopy::zoned_window`]) and gives what the store's own call
/// gives for an edit whose window stays in the box.
#[derive(Clone)]
pub struct CurbCopy {
    world: super::WorldFrame,
    cells: [Cell; 2],
    curbs: BTreeMap<Cell, std::sync::Arc<super::curb::Curb>>,
    rings: BTreeMap<Cell, Vec<std::sync::Arc<super::loops::Loop>>>,
}

impl BlockStore {
    /// The copy of the curb and rings of every world cell the box `b` (world millimetres)
    /// touches ([`CurbCopy`]). `O(c log C + r)` for its `c` cells: one pointer a cell with curb
    /// and one for each of the `r` rings listed in them.
    pub fn curb_copy(&self, b: [i64; 4]) -> CurbCopy {
        let world = *self.frame();
        let (lo, hi) = (world.cell_of([b[0], b[1]]), world.cell_of([b[2], b[3]]));
        let (mut curbs, mut rings) = (BTreeMap::new(), BTreeMap::new());
        for i in lo.0..=hi.0 {
            for j in lo.1..=hi.1 {
                if let Some(curb) = self.shared_curb((i, j)) {
                    curbs.insert((i, j), curb);
                }
                let r = self.shared_rings((i, j));
                if !r.is_empty() {
                    rings.insert((i, j), r);
                }
            }
        }
        CurbCopy {
            world,
            cells: [lo, hi],
            curbs,
            rings,
        }
    }
}

impl CurbCopy {
    /// [`BlockStore::zoned_window`] on the copy. A cell outside the copied box reads as no curb
    /// and no ring, so the result equals the store's call when the window and the cells its
    /// ground reads lie in the box (the caller copies a box it has bounded the window by:
    /// section 20.32, "As built: round U2c"); debug builds panic when the window reads a cell
    /// outside it. The window's cost.
    pub fn zoned_window(
        &self,
        lines: &FrontageLines,
        built: &dyn Fn([i64; 4]) -> Vec<Vec<Point>>,
        standing: &OpenBlocks,
        edit: &ZonedEdit,
    ) -> ZonedWindow {
        use std::sync::atomic::{AtomicBool, Ordering};
        // a cell asked for outside the copy: the caller's bound did not hold
        let outside = AtomicBool::new(false);
        let asked = |c: Cell| {
            if !self.holds_cell(c) {
                outside.store(true, Ordering::Relaxed);
            }
        };
        let reads = Reads {
            curb_of: &|c| {
                asked(c);
                self.curbs.get(&c).map(|c| &**c)
            },
            rings_of: &|c| {
                asked(c);
                (self.rings.get(&c)).map_or_else(Vec::new, |r| r.iter().map(|l| &**l).collect())
            },
            lines,
            built,
            world: &self.world,
        };
        let done = window::window(&reads, standing, edit);
        debug_assert!(
            !outside.load(Ordering::Relaxed),
            "the window read a world cell outside the copy"
        );
        done
    }

    /// [`BlockStore::step_moves_open_land`] on the copy, for a gesture's drawn lines. The copy
    /// must hold the cells of the lines and the cells round them (the press's area grown by a
    /// cell, which every bound of the press holds); debug builds panic where it does not.
    pub fn step_moves_open_land(&self, lines: &FrontageLines, step: &[&FrontageLine]) -> bool {
        debug_assert!(
            (step.iter()).all(|line| {
                (lines.cells_of_line(line)).all(|c| super::large::neighbourhood(c).all(|n| self.holds_cell(n)))
            }),
            "the step's lines read a world cell outside the copy"
        );
        land::step_moves_open_land(&|c| self.curbs.get(&c).map(|c| &**c), lines, step)
    }

    /// Test only: the distinct world cells [`Self::zoned_window`] asks the copy for with `edit`,
    /// those of them that hold curb and those that hold rings: what one move reads, in the
    /// unit of [`Self::counts`] (round U4c's record).
    #[cfg(any(test, feature = "test-support"))]
    pub fn asked_by(
        &self,
        lines: &FrontageLines,
        built: &dyn Fn([i64; 4]) -> Vec<Vec<Point>>,
        standing: &OpenBlocks,
        edit: &ZonedEdit,
    ) -> [u64; 3] {
        let asked = std::sync::Mutex::new(BTreeSet::new());
        let note = |c: Cell| {
            asked.lock().expect("no reader panicked").insert(c);
        };
        let reads = Reads {
            curb_of: &|c| {
                note(c);
                self.curbs.get(&c).map(|c| &**c)
            },
            rings_of: &|c| {
                note(c);
                (self.rings.get(&c)).map_or_else(Vec::new, |r| r.iter().map(|l| &**l).collect())
            },
            lines,
            built,
            world: &self.world,
        };
        let _ = window::window(&reads, standing, edit);
        let asked = asked.into_inner().expect("no reader panicked");
        let with = |held: &dyn Fn(&Cell) -> bool| asked.iter().filter(|c| held(c)).count() as u64;
        [
            asked.len() as u64,
            with(&|c| self.curbs.contains_key(c)),
            with(&|c| self.rings.contains_key(c)),
        ]
    }

    /// What the copy holds: the world cells of its box, those of them with curb, and those with
    /// rings of closed blocks.
    pub fn counts(&self) -> [u64; 3] {
        let [lo, hi] = self.cells;
        let cells = (i64::from(hi.0 - lo.0) + 1) * (i64::from(hi.1 - lo.1) + 1);
        [cells as u64, self.curbs.len() as u64, self.rings.len() as u64]
    }

    /// Whether the cell `cell` lies in the copied box.
    pub fn holds_cell(&self, cell: (i32, i32)) -> bool {
        let [lo, hi] = self.cells;
        lo.0 <= cell.0 && cell.0 <= hi.0 && lo.1 <= cell.1 && cell.1 <= hi.1
    }
}

// The built polygons by the cells their boxes touch.
fn built_by_cell(world: &super::WorldFrame, built: &[Vec<Point>]) -> BTreeMap<Cell, Vec<usize>> {
    let mut by_cell: BTreeMap<Cell, Vec<usize>> = BTreeMap::new();
    for (index, polygon) in built.iter().enumerate() {
        for c in cells_of(world, bounds_of(polygon), 0) {
            by_cell.entry(c).or_default().push(index);
        }
    }
    by_cell
}

// The built polygons whose boxes meet `b`, through their cell list. `O(c log B + k)`.
fn built_meeting(
    world: &super::WorldFrame,
    built: &[Vec<Point>],
    by_cell: &BTreeMap<Cell, Vec<usize>>,
    b: [i64; 4],
) -> Vec<Vec<Point>> {
    let mut found: Vec<usize> = (cells_of(world, b, 0))
        .flat_map(|c| by_cell.get(&c).into_iter().flatten().copied())
        .collect();
    found.sort_unstable();
    found.dedup();
    (found.into_iter())
        .filter(|&i| super::large::meets(&bounds_of(&built[i]), b))
        .map(|i| built[i].clone())
        .collect()
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The hedge on a generated plot's border (`PARCEL-13` round P13d, `docs/parcels.md` section
//! 21.3, step 8): laid on the built parcel's polygon when the yards are published, and, at the
//! removal of a yard on a built parcel, its modules on a line a standing neighbour with a
//! generated plot shares handed to that neighbour's yard record.
//!
//! **One hedge on a shared line, with no state beyond the yard records.** A stretch of a side or
//! rear edge is laid unless a standing built parcel with a generated plot lies across it
//! (`border_stretches`): at a placement every standing neighbour was built first (built ids
//! only rise, the lower-id rule), so whoever stood first holds the line. At a removal the
//! modules on such a line pass to the neighbour's record, which removes them when it goes in
//! turn; so a house that lays its border again, or comes back by an undo, finds its shared
//! lines held. No plant pops in or out on a line whose other house still stands, and a
//! save holds the records as it holds every yard's.
//!
//! **Cost.** Both run at a placement, a removal, a level change, an undo, an asset reload or a
//! road edit that moved a house's attachment, never in a tick or a frame: a placement is
//! `O(n k)` for the parcel's `n` edges and its touching neighbours' `k` edges (`O(c log B)` to
//! find them by the book's cell index), the frontage's `O(b s n)`, the rows' sampled cut and
//! one `plan_row` per row; a removal `O(m k)` for its `m` modules.

use super::*;
use crate::debug::work::{Work, add as count};
use crate::simulation::buildings::allocator::yard::{YardHedgeRowWorld, YardKey};
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::nodes::sim::core::lot_fences::{FencedPlot, chunk_of};
use crate::simulation::parcels::plot::BorderKind;
use crate::simulation::parcels::plot::border::{
    BorderLine, BorderScratch, BorderStretch, Neighbour, STREET_INSET_MM, border_lines,
    border_stretches, fence_stretches, frontage_of,
};
use crate::simulation::parcels::plot::fence::{FenceNumbers, FencePlan, plan_fence as plan_fence_mm};
use crate::simulation::parcels::types::Point;
use brush::HEDGE_LOW_PRESET;
use placement::{YARD_SHARE_M, plan_row_beside};
use std::collections::BTreeMap;

// How near a module's centre must lie to a neighbour's edge line to stand on it: the rows are
// planned on the line from its millimetre ends, so this absorbs only `f32` rounding.
const ON_LINE_M: f64 = 0.05;
// A module runs with an edge when |cos| of their angle is at least this (`HEDGE_COLLINEAR_COS`).
const WITH_EDGE_COS: f64 = 0.97;

// The building index standing on the built parcel `id` with a generated plot, if any.
fn generated_on(core: &SimCore, id: u64) -> Option<usize> {
    let handle = *core.allocator.parcel_buildings.get(&id)?;
    let index = core.allocator.building_handles.resolve(handle)?;
    let site = core.allocator.site_of(index)?;
    site.is_generated().then_some(index)
}

// The fence family when the plot of the building at `index` is fenced (round P13v): a generated
// plot whose recipe's border is the fence, while the registry offers a family; else `None` and
// the plot keeps the hedge. O(line props).
fn fence_family_of(core: &SimCore, index: usize) -> Option<crate::assets::LineFamily> {
    let site = core.allocator.site_of(index)?;
    let plots = site.asset.plots.as_ref()?.as_ref().ok()?;
    if !site.is_generated() || plots.recipe().border() != BorderKind::Fence {
        return None;
    }
    core.allocator.registry.fence_family()
}

// Whether the plot of the building at `index` lays no border at all (round P13w): a generated
// plot whose recipe's border is `Bare` (the row houses; the shops since round BG2). It holds no
// line, so a neighbour's hedge or fence lays every line it shares with it: the fence over the
// hedge over none. O(1).
fn bare(core: &SimCore, index: usize) -> bool {
    #[cfg(test)]
    if BARE_HEDGED.get() {
        return false;
    }
    core.allocator.site_of(index).is_some_and(|site| {
        site.is_generated()
            && (site.asset.plots.as_ref())
                .and_then(|plots| plots.as_ref().ok())
                .is_some_and(|plots| plots.recipe().border() == BorderKind::Bare)
    })
}

#[cfg(test)]
thread_local! {
    // Whether the bare plots lay the hedge, as the row houses did before round P13w and the
    // shops before round BG2: the tests' way to make a save of then (`with_bare_hedged`).
    static BARE_HEDGED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with the bare plots (the row houses, and the shops since round BG2) laying the low
/// hedge as before (their border's kind the hedge): the load rule's tests make a save of then
/// with it. Tests only; this thread.
#[cfg(test)]
pub(crate) fn with_bare_hedged<T>(f: impl FnOnce() -> T) -> T {
    BARE_HEDGED.set(true);
    let out = f();
    BARE_HEDGED.set(false);
    out
}

// The building standing with a generated plot on the built parcel `id` whose plot lays a border
// (a hedge or a fence): the neighbours a border reads. O(1).
fn bordered_on(core: &SimCore, id: u64) -> Option<usize> {
    generated_on(core, id).filter(|&index| !bare(core, index))
}

/// Plans the fence of the plot of `key` when it is fenced (round P13v, `docs/parcels.md`
/// section 21.3, step 8) and keeps it in the fences' store; whether it is. Its lines are the
/// border's (`fence_stretches`: a line left only to a fenced neighbour of lower id), cut at the
/// paving as the hedge's (every piece kept), and the plan's rules (`plot/fence.rs`) with the
/// site's Driveways. A plot no longer fenced (its family gone at an asset reload) drops a plan
/// it held. With `relay`, a fence that came or went has the borders beside it laid again, so a
/// hedge leaves the line the fence holds or takes it back; a load plans with no relay.
/// `O(n k + s log s)` for the stretches, the cut's `O(L / 0.25 x V)`, the plan's `O(p + d p)`,
/// and the borders laid again beside a fence that came or went.
pub(super) fn plan_fence(core: &mut SimCore, key: YardKey, relay: bool, layout: &PatchLayout) -> bool {
    let LandKind::Built(id) = LandId::from_raw(key.0).kind() else {
        return false;
    };
    let Some(index) = generated_on(core, id)
        .filter(|&index| core.allocator.buildings[index].build_generation == key.1)
    else {
        return false;
    };
    let Some(family) = fence_family_of(core, index) else {
        let was = core.lot_fences.plans.get(&key.0).map(|p| p.box_mm);
        if core.lot_fences.remove(key)
            && relay
            && let Some(around) = was
        {
            relay_beside(core, key, around, layout);
        }
        return false;
    };
    count(Work::FencePlans, 1);
    let book = &core.parcels;
    let built = book.built();
    let Some(record) = built.get(id) else {
        return false;
    };
    let polygon = &record.polygon;
    let mut front = Vec::new();
    frontage_of(book, polygon, &mut front);
    let own = polygon_box(polygon);
    let neighbours = neighbours_of(core, id, polygon);
    let mut stretches = Vec::new();
    fence_stretches(
        polygon,
        &front,
        id,
        &neighbours,
        &mut BorderScratch::default(),
        &mut stretches,
    );
    let pieces = core.allocator.fence_pieces(index, &stretches);
    let lines: Vec<(Point, Point)> = stretches.iter().map(|s| (s.from, s.to)).collect();
    let driveways = core.allocator.fence_driveways(index);
    let numbers = FenceNumbers {
        pitch: family.pitch_mm,
        scale: family.scale_permille,
        radius: family.post_radius_mm,
        gates: (family.gates.iter()).map(|g| (g.0, g.2)).collect(),
    };
    let mut plan = FencePlan::default();
    plan_fence_mm(&pieces, &lines, &driveways, &numbers, &mut plan);
    let metres = |v: i64| (v as f64 / 1000.0) as f32;
    let reach = 1_000; // a parked leaf stands up to 0.3 m off the line, a bay's ends on it
    let plot = FencedPlot {
        generation: key.1,
        front,
        chunk: chunk_of([(own[0] + own[2]) / 2, (own[1] + own[3]) / 2]),
        pitch_mm: family.pitch_mm,
        shear_permille: family.shear_permille,
        gate_codes: (family.gates.iter())
            .map(|g| (g.0, g.1 == crate::assets::GateHand::Right))
            .collect(),
        bounds: [own[0] - reach, own[1] - reach, own[2] + reach, own[3] + reach].map(metres),
        box_mm: own,
        plan,
    };
    if core.lot_fences.insert(key, plot) && relay {
        relay_beside(core, key, own, layout);
    }
    true
}

// The borders of the standing plots on generated plots whose boxes touch `around` (world
// millimetres), but the plot of `key`, laid again by ascending id (round P13v): a fence came or
// went beside them. Their own fences come with no relay, so it ends there.
fn relay_beside(core: &mut SimCore, key: YardKey, around: [i64; 4], layout: &PatchLayout) {
    let book = &core.parcels;
    let mut ids = Vec::new();
    book.built().in_box(book.world(), around, &mut ids);
    ids.sort_unstable();
    let beside: Vec<YardKey> = (ids.iter())
        .filter_map(|&id| {
            let record = book.built().get(id)?;
            let index = bordered_on(core, id)?;
            let b = &core.allocator.buildings[index];
            boxes_touch(around, polygon_box(&record.polygon))
                .then_some((b.parcel_id.raw(), b.build_generation))
        })
        .filter(|&to| to != key)
        .collect();
    for to in beside {
        placement::remove_yard(core, to, layout);
        if !plan_fence(core, to, false, layout) {
            lay_hedge(core, to, layout);
        }
    }
}

/// Whether the plot of `key` stands, of that build, on a generated plot whose border is not the
/// hedge now: the fence (round P13v) or none (round P13w). A hedge its record holds (a save made
/// before) goes whole. O(line props).
pub(super) fn unhedged_and_standing(core: &SimCore, key: YardKey) -> bool {
    let LandKind::Built(id) = LandId::from_raw(key.0).kind() else {
        return false;
    };
    generated_on(core, id).is_some_and(|index| {
        core.allocator.buildings[index].build_generation == key.1
            && (fence_family_of(core, index).is_some() || bare(core, index))
    })
}

/// After a standing plot that lays no border lost a hedge of an earlier build (round P13w: a row
/// house of a save made before, at the load or an asset reload): the borders of the plots with
/// generated plots touching it are laid again, by ascending id, so they take the lines it held
/// and close the corners its hedge stood at (as a fence coming does, `relay_beside`). Nothing for
/// any other plot. `O(c log B)` to find them, and their borders laid again.
pub(super) fn relay_bare(core: &mut SimCore, key: YardKey, layout: &PatchLayout) {
    if !bare_and_standing(core, key) {
        return;
    }
    let Some(around) = parcel_polygon(core, key).map(polygon_box) else {
        return;
    };
    relay_beside(core, key, around, layout);
}

// Whether the plot of `key` stands, of that build, on a generated plot that lays no border
// (round P13w). O(1).
fn bare_and_standing(core: &SimCore, key: YardKey) -> bool {
    let LandKind::Built(id) = LandId::from_raw(key.0).kind() else {
        return false;
    };
    generated_on(core, id).is_some_and(|index| {
        core.allocator.buildings[index].build_generation == key.1 && bare(core, index)
    })
}

/// At a removal (`YardEvent::Removed`): the fence of the plot of `key` goes when its building
/// went, and the borders beside it are laid again, so a hedge takes back the line the fence
/// held or a fenced neighbour of higher id lays it (round P13v). Nothing while the building
/// stands: the border laid again replaces the plan. O(1), and the borders laid again.
pub(super) fn drop_fence(core: &mut SimCore, key: YardKey, layout: &PatchLayout) {
    if !core.lot_fences.holds(key) || yard_stands(core, key) {
        return;
    }
    let around = core.lot_fences.plans[&key.0].box_mm;
    core.lot_fences.remove(key);
    relay_beside(core, key, around, layout);
}

/// Of the hedge modules `laid` of the yard of `key`, those on an edge of a standing fenced plot
/// (round P13v: the fence holds every line it shares) are taken away where they stand; the rest
/// is returned. `O(c log B)` to find the plots near the modules, `O(m n)` tests.
pub(super) fn clear_fenced_lines(
    core: &mut SimCore,
    key: YardKey,
    laid: Vec<(VegetationCell, Plant)>,
    layout: &PatchLayout,
) -> Vec<(VegetationCell, Plant)> {
    if laid.is_empty() || core.lot_fences.plans.is_empty() {
        return laid;
    }
    let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
    let around = (laid.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, (_, p)| {
        let (x, z) = (mm(p.x), mm(p.z));
        [b[0].min(x), b[1].min(z), b[2].max(x), b[3].max(z)]
    });
    let book = &core.parcels;
    let mut ids = Vec::new();
    book.built().in_box(book.world(), around, &mut ids);
    let fenced: Vec<Vec<Point>> = (ids.iter())
        .filter_map(|&id| {
            let index = generated_on(core, id)?;
            let b = &core.allocator.buildings[index];
            let to = (b.parcel_id.raw(), b.build_generation);
            (to != key && core.lot_fences.holds(to))
                .then(|| book.built().get(id).map(|r| r.polygon.clone()))
                .flatten()
        })
        .collect();
    if fenced.is_empty() {
        return laid;
    }
    let (gone, rest): (Vec<_>, Vec<_>) = laid
        .into_iter()
        .partition(|(_, plant)| fenced.iter().any(|polygon| on_an_edge(polygon, plant)));
    for &(cell, plant) in &gone {
        core.vegetation_edits.remove_added(cell, |other| {
            (*other == plant).then(|| layout.key(plant.x, plant.z))
        });
    }
    rest
}

// The box of a polygon, world millimetres: `[least x, least y, greatest x, greatest y]`.
fn polygon_box(polygon: &[Point]) -> [i64; 4] {
    polygon
        .iter()
        .fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        })
}

// Whether two boxes touch, within the lattice rounding of a shared line.
fn boxes_touch(a: [i64; 4], b: [i64; 4]) -> bool {
    a[0] <= b[2] + 2 && b[0] <= a[2] + 2 && a[1] <= b[3] + 2 && b[1] <= a[3] + 2
}

// The neighbours the border of the plot of the built parcel `id`, of `polygon`, reads: the
// standing built parcels whose plots lay a border, found by the book's cell index, whose boxes
// touch its own. `O(c log B + k)`.
fn neighbours_of<'a>(core: &'a SimCore, id: u64, polygon: &[Point]) -> Vec<Neighbour<'a>> {
    let book = &core.parcels;
    let built = book.built();
    let own = polygon_box(polygon);
    let mut ids = Vec::new();
    built.in_box(book.world(), own, &mut ids);
    (ids.iter())
        .filter(|&&other| other != id)
        .filter_map(|&other| {
            let record = built.get(other)?;
            let index = bordered_on(core, other)?;
            boxes_touch(own, polygon_box(&record.polygon)).then_some(Neighbour {
                id: other,
                polygon: &record.polygon,
                fenced: fence_family_of(core, index).is_some(),
            })
        })
        .collect()
}

/// The border the rule lays on the plot of the built parcel `id` as it stands (step 8), read
/// for a shop's or factory's yard (round YD3, `docs/parcels.md` 21.36): its stretches into
/// `out` (cleared), the fence's (`fence_stretches`) when the plot is fenced, else the hedge's
/// (`border_stretches`), against the same neighbours as [`lay_border`]; and whether they are
/// the fence. `None` (and `out` empty) when no plot that lays a border stands there. The
/// stretches are the rule's, before the cut at the paving and the walls. `O(n k + s log s)`
/// for its `n` edges and its neighbours' `k`, and the frontage's `O(b s n)`.
pub(crate) fn border_of_plot(core: &SimCore, id: u64, out: &mut Vec<BorderStretch>) -> Option<bool> {
    out.clear();
    let index = bordered_on(core, id)?;
    let book = &core.parcels;
    let polygon = &book.built().get(id)?.polygon;
    let mut front = Vec::new();
    frontage_of(book, polygon, &mut front);
    let neighbours = neighbours_of(core, id, polygon);
    let fenced = fence_family_of(core, index).is_some();
    let lay = if fenced { fence_stretches } else { border_stretches };
    lay(polygon, &front, id, &neighbours, &mut BorderScratch::default(), out);
    Some(fenced)
}

// The world rows of the border of the house on the built parcel of `key` (step 8): the
// stretches of its polygon with the lower-id rule against its touching neighbours with
// generated plots, the street rows first so the side rows join them, cut at the paving and the
// walls. `None` when no house of that build stands there on a generated plot.
fn border_rows(core: &SimCore, key: YardKey) -> Option<Vec<YardHedgeRowWorld>> {
    let LandKind::Built(id) = LandId::from_raw(key.0).kind() else {
        return None;
    };
    // a plot that lays no border (round P13w) has no rows
    let index = bordered_on(core, id)?;
    if core.allocator.buildings[index].build_generation != key.1 {
        return None;
    }
    let book = &core.parcels;
    let built = book.built();
    let polygon = &built.get(id)?.polygon;
    let mut front = Vec::new();
    frontage_of(book, polygon, &mut front);
    let neighbours = neighbours_of(core, id, polygon);
    let mut stretches = Vec::new();
    // The lower-id rule: a neighbour with a generated plot of lower id keeps its stretch, built
    // first (ids only rise). Two plots placed before one publication (a shop set beside a shop
    // in the same frame, round P13e2) each find the other standing, so a plot given as of the
    // highest id (as round P13d had it) left their shared line bare. When a standing house lays
    // its border again (a level change, an asset reload, a road edit) or an undo gives a house
    // back, a higher-id neighbour holds the line, handed to it at the removal, and the rows'
    // `YARD_SHARE_M` test lays no module beside it.
    border_stretches(
        polygon,
        &front,
        id,
        &neighbours,
        &mut BorderScratch::default(),
        &mut stretches,
    );
    stretches.sort_by_key(|stretch| !stretch.street);
    Some(core.allocator.border_rows(index, &stretches))
}

/// Lays the low hedge on the border of the house of `key` on its generated plot and records it
/// as the yard's hedge: each row by `plan_row` as an authored yard's, so a module beside a
/// hedge already standing within `YARD_SHARE_M` across (a neighbour's, or one handed to it) is
/// not laid again; the border's own rows do not count (`plan_row_beside`). Nothing when no such house stands.
pub(super) fn lay_border(core: &mut SimCore, key: YardKey, layout: &PatchLayout) {
    // an industrial plot's border is the fence while a fence family is registered (round P13v)
    if plan_fence(core, key, true, layout) {
        return;
    }
    lay_hedge(core, key, layout);
}

// The hedge of `lay_border`.
fn lay_hedge(core: &mut SimCore, key: YardKey, layout: &PatchLayout) {
    let (Some(rows), Some(preset)) = (border_rows(core, key), preset(HEDGE_LOW_PRESET)) else {
        return;
    };
    count(Work::BorderPlans, 1);
    // What a refresh kept of the record (`keep_cut`): the edges the player cut, laid again
    // only when the building is rebuilt (round P13k). Their standing modules count as a hedge
    // alongside, so no row is laid beside them.
    let kept = core
        .vegetation_edits
        .take_yard_hedge(key)
        .unwrap_or_default();
    let cut = cut_edges(core, key, &kept);
    let lines = (!cut.is_empty()).then(|| lines_of(core, key)).flatten();
    let mut laid = Vec::new();
    for row in rows {
        if let Some(lines) = &lines
            && let Some(unit) = unit_of(core, key, lines, mid_of(&row), along_of(&row), 0.0)
            && cut.contains(&unit)
        {
            continue;
        }
        let join = [row.join_from, row.join_to];
        let modules = plan_row_beside(
            core,
            preset,
            row.from,
            row.to,
            join,
            Some(YARD_SHARE_M),
            Some(&laid),
        );
        for (cell, plant) in modules {
            // Two rows meeting on a straight line (a vertex between collinear edges, as a joined
            // plot's polygon has where its parcels met) both end on the same module: it is laid
            // and recorded once (round P13e2). O(m) a module for the `m` laid, at a placement.
            if laid.iter().any(|&(c, p)| c == cell && p == plant) {
                continue;
            }
            core.vegetation_edits.add(cell, plant);
            core.vegetation_edits
                .bump_patch(layout.key(plant.x, plant.z));
            laid.push((cell, plant));
        }
    }
    count(Work::BorderModules, laid.len() as u64);
    core.vegetation_edits.record_yard_hedge(key, kept);
    core.vegetation_edits.record_yard_hedge(key, laid);
}

// The polygon of the built parcel of `key` while the book holds it.
fn parcel_polygon(core: &SimCore, key: YardKey) -> Option<&[Point]> {
    let LandKind::Built(id) = LandId::from_raw(key.0).kind() else {
        return None;
    };
    Some(core.parcels.built().get(id)?.polygon.as_slice())
}

// The row lines of the border of the built parcel of `key` with its frontage as the roads give
// it now (`border_lines`). `O(b s n)` for the frontage.
fn lines_of(core: &SimCore, key: YardKey) -> Option<Vec<BorderLine>> {
    let polygon = parcel_polygon(core, key)?;
    let mut front = Vec::new();
    frontage_of(&core.parcels, polygon, &mut front);
    let mut lines = Vec::new();
    border_lines(polygon, &front, &mut BorderScratch::default(), &mut lines);
    Some(lines)
}

// The row a border module or row at `p` running along `along` (metres) stands on, as the first
// polygon edge of its line (`BorderLine::edges`, the unit a player's cut keeps): the first of
// `lines` it runs with whose line holds `p` within `ON_LINE_M`, within the line's extent widened
// by `reach` at each end; else, for a module laid with another frontage, the line holding the
// edge `edge_of` finds. `O(n)`.
fn unit_of(
    core: &SimCore,
    key: YardKey,
    lines: &[BorderLine],
    p: [f64; 2],
    along: [f64; 2],
    reach: f64,
) -> Option<usize> {
    let on = lines.iter().find(|line| {
        against_line(line.from, line.to, p, along).is_some_and(|(t, left, length)| {
            left.abs() <= ON_LINE_M && (-reach..=length + reach).contains(&t)
        })
    });
    if let Some(line) = on {
        return Some(line.edges.0);
    }
    let polygon = parcel_polygon(core, key)?;
    let (edge, _) = edge_of(polygon, p, along, reach)?;
    (lines.iter())
        .find(|line| line.holds(edge, polygon.len()))
        .map(|line| line.edges.0)
}

// A row's middle and direction, metres.
fn mid_of(row: &YardHedgeRowWorld) -> [f64; 2] {
    let m = (row.from + row.to) * 0.5;
    [f64::from(m.x), f64::from(m.y)]
}

fn along_of(row: &YardHedgeRowWorld) -> [f64; 2] {
    let d = (row.to - row.from).normalized();
    [f64::from(d.x), f64::from(d.y)]
}

// A module's centre and direction, metres.
fn place_of(plant: &Plant) -> ([f64; 2], [f64; 2]) {
    let yaw = f64::from(plant.yaw);
    (
        [f64::from(plant.x), f64::from(plant.z)],
        [yaw.cos(), -yaw.sin()],
    )
}

// The edge of `polygon` (world millimetres, counter-clockwise) a border row or module at `p`
// running along `along` (metres) stands on, and whether on its street line (`STREET_INSET_MM`
// inside) rather than on the edge: the first edge it runs with whose line or street line holds
// `p` within `ON_LINE_M`, `p` within the edge's extent widened by `reach` at each end. Rows are
// laid on those two lines from millimetre ends, so the answer is exact up to `f32` rounding. An
// edge under a metre holds no row of its own (a curb return's chord, a seam piece of a line,
// round P13o), so none is found on it. `O(n)` for the polygon's `n` edges.
fn edge_of(polygon: &[Point], p: [f64; 2], along: [f64; 2], reach: f64) -> Option<(usize, bool)> {
    let inset = STREET_INSET_MM as f64 / 1000.0;
    (0..polygon.len()).find_map(|i| {
        let (t, left, length) = against_edge(polygon, i, p, along)?;
        if length < 1.0 || !(-reach..=length + reach).contains(&t) {
            None
        } else if left.abs() <= ON_LINE_M {
            Some((i, false))
        } else if (left - inset).abs() <= ON_LINE_M {
            Some((i, true))
        } else {
            None
        }
    })
}

// The place of `p` against edge `i` of `polygon` when a row or module there running along
// `along` runs with the edge: along the edge from its start, left of it (inside: the polygon is
// counter-clockwise), and the edge's length, metres. `O(1)`.
fn against_edge(
    polygon: &[Point],
    i: usize,
    p: [f64; 2],
    along: [f64; 2],
) -> Option<(f64, f64, f64)> {
    against_line(polygon[i], polygon[(i + 1) % polygon.len()], p, along)
}

// `against_edge` for the line from `a` to `b` (world millimetres).
fn against_line(a: Point, b: Point, p: [f64; 2], along: [f64; 2]) -> Option<(f64, f64, f64)> {
    let (ax, az) = (a[0] as f64 / 1000.0, a[1] as f64 / 1000.0);
    let (dx, dz) = ((b[0] - a[0]) as f64 / 1000.0, (b[1] - a[1]) as f64 / 1000.0);
    let length = (dx * dx + dz * dz).sqrt();
    if length == 0.0 || (along[0] * dx + along[1] * dz).abs() < WITH_EDGE_COS * length {
        return None;
    }
    let (ux, uz) = (dx / length, dz / length);
    let (px, pz) = (p[0] - ax, p[1] - az);
    Some((px * ux + pz * uz, ux * pz - uz * px, length))
}

// The rows of the parcel of `key` the player cut in `kept` (a record `keep_cut` kept): those
// with a recorded module that no longer stands, each as its line's first edge (`unit_of`).
// `O(m n)` for its `m` modules.
fn cut_edges(core: &SimCore, key: YardKey, kept: &[(VegetationCell, Plant)]) -> Vec<usize> {
    let mut missing = (kept.iter())
        .filter(|(cell, plant)| !core.vegetation_edits.cell(*cell).1.contains(plant))
        .peekable();
    if missing.peek().is_none() {
        return Vec::new();
    }
    let Some(lines) = lines_of(core, key) else {
        return Vec::new();
    };
    let mut cut: Vec<usize> = missing
        .filter_map(|(_, plant)| {
            let (p, along) = place_of(plant);
            unit_of(core, key, &lines, p, along, CUT_REACH_M)
        })
        .collect();
    cut.sort_unstable();
    cut.dedup();
    cut
}

// How far past an edge's ends a module of its row may stand: a joint moves a row's end by at
// most the snap and the corner fill (1.25 m and 0.3 m), its end module's centre half a module
// back from it.
const CUT_REACH_M: f64 = 1.25;

/// A border laid again (a level change, an asset reload, a road edit, a neighbour's hedge gone:
/// the yard's building still stands on its generated plot) keeps what the player cut (round
/// P13k): of the modules `laid` its record held (less those handed over), every module of an
/// edge with one the player removed stays recorded under `key`, standing or not, and nothing
/// is laid on that edge until the building is rebuilt (`lay_border`); the rest is returned
/// for the removal, all standing. A yard whose building went, or not a generated plot's,
/// gets `laid` back whole: today's all-or-nothing removal. `O(m n)` for the `m` modules and
/// the polygon's `n` edges.
pub(super) fn keep_cut(
    core: &mut SimCore,
    key: YardKey,
    laid: Vec<(VegetationCell, Plant)>,
) -> Vec<(VegetationCell, Plant)> {
    let LandKind::Built(id) = LandId::from_raw(key.0).kind() else {
        return laid;
    };
    let standing = (generated_on(core, id))
        .is_some_and(|index| core.allocator.buildings[index].build_generation == key.1);
    if !standing {
        return laid;
    }
    // a hedge of a plot fenced now goes whole, cut or not: its fence takes the border (round
    // P13v, a save made without the fence family); so does one of a plot that lays none now
    // (round P13w, a row house of a save made before)
    if unhedged_and_standing(core, key) {
        return laid;
    }
    let cut = cut_edges(core, key, &laid);
    if cut.is_empty() {
        return laid;
    }
    let lines = lines_of(core, key).expect("a standing built parcel");
    let (kept, rest): (Vec<_>, Vec<_>) = laid.into_iter().partition(|(_, plant)| {
        let (p, along) = place_of(plant);
        unit_of(core, key, &lines, p, along, CUT_REACH_M).is_some_and(|unit| cut.contains(&unit))
    });
    core.vegetation_edits.record_yard_hedge(key, kept);
    rest
}

/// After the hedge `removed` of the yard of `key` went with its building (an authored
/// neighbour's yard, or a border's own rows): the borders of the standing houses on generated
/// plots whose rows a removed module stood beside (running with an edge's row line within
/// `YARD_SHARE_M` across it and within the edge's extent: where `plan_row`'s net took a module
/// of that row) are laid again, so the net's gap closes (round P13k). Nothing while the yard's
/// building stands (a refresh lays its own yard again; a plot that lays no border now has its
/// neighbours' borders laid again instead, `relay_bare`). `O(c log B)` to find the parcels near
/// the modules, then for each the frontage and `O(m n)` tests, and a border laid again where one
/// was beside.
pub(super) fn lay_gaps_beside(
    core: &mut SimCore,
    key: YardKey,
    removed: &[(VegetationCell, Plant)],
    layout: &PatchLayout,
) {
    if removed.is_empty() || yard_stands(core, key) {
        return;
    }
    let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
    let reach = (f64::from(YARD_SHARE_M) * 1000.0).ceil() as i64;
    let around = (removed.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, (_, p)| {
        let (x, z) = (mm(p.x), mm(p.z));
        [
            b[0].min(x - reach),
            b[1].min(z - reach),
            b[2].max(x + reach),
            b[3].max(z + reach),
        ]
    });
    let book = &core.parcels;
    let mut ids = Vec::new();
    book.built().in_box(book.world(), around, &mut ids);
    let (mut front, mut lines, mut scratch) = (Vec::new(), Vec::new(), BorderScratch::default());
    let beside: Vec<YardKey> = (ids.iter())
        .filter_map(|&id| {
            let index = bordered_on(core, id)?;
            let polygon = &book.built().get(id)?.polygon;
            frontage_of(book, polygon, &mut front);
            border_lines(polygon, &front, &mut scratch, &mut lines);
            (removed.iter())
                .any(|(_, plant)| beside_a_row(&lines, plant))
                .then(|| {
                    let b = &core.allocator.buildings[index];
                    (b.parcel_id.raw(), b.build_generation)
                })
        })
        .filter(|&to| to != key)
        .collect();
    for to in beside {
        placement::remove_yard(core, to, layout);
        lay_border(core, to, layout);
    }
}

// Whether the hedge module `plant` stands beside one of the border's row `lines`
// (`border_lines`): running with it, its centre within `YARD_SHARE_M` across the line and
// within its extent widened at each end by `JOIN_REACH_M`. A row's end joins a hedge face
// within `HEDGE_SNAP_M` of it, so a removed module past a line's end (a neighbour's row running
// on past the house's corner, where three parcels meet, `PARCEL-31`) may have been the joint
// the corner's other row met. `O(n)`.
fn beside_a_row(lines: &[BorderLine], plant: &Plant) -> bool {
    let (p, along) = place_of(plant);
    lines.iter().any(|line| {
        against_line(line.from, line.to, p, along).is_some_and(|(t, left, length)| {
            (-JOIN_REACH_M..=length + JOIN_REACH_M).contains(&t)
                && left.abs() < f64::from(YARD_SHARE_M)
        })
    })
}

// How far past a row line's end a module's centre stands whose face a row end there could join:
// the snap and half a module.
const JOIN_REACH_M: f64 = (placement::HEDGE_SNAP_M + placement::HEDGE_MODULE_M * 0.5) as f64;

// Whether the building whose yard is `key` still stands: a zoning lot's occupant or a built
// parcel's building of that build.
pub(super) fn yard_stands(core: &SimCore, key: YardKey) -> bool {
    let index = match LandId::from_raw(key.0).kind() {
        LandKind::Zoning(lot) => (core.zoning.parcels.get(lot)).and_then(|p| p.occupied_building()),
        LandKind::Built(id) => (core.allocator.parcel_buildings.get(&id))
            .and_then(|&handle| core.allocator.building_handles.resolve(handle)),
        LandKind::None | LandKind::Free(_) => None,
    };
    index.is_some_and(|i| {
        (core.allocator.buildings.get(i)).is_some_and(|b| b.build_generation == key.1)
    })
}

/// The road edits' frontage (round P13k, `docs/parcels.md` section 21.3, step 8): of the houses
/// on generated plots on the blocks the road edits changed since the last call
/// (`ParcelBook::take_road_changed_blocks`), each whose border was laid with another frontage
/// than the roads give now (a module of its record on an edge's line where the edge is
/// frontage now, or on its street line where it is not) is queued to be laid again, by
/// ascending built id. So a road that meets a side line, or goes from one, moves that row
/// whether or not the house's attachment moved. Adopt the book first. `O(1)` with no block
/// changed; else `O(k (c log B))` for the `k` blocks, and for each house on them its frontage
/// and `O(m n)` tests of its `m` recorded modules.
pub(crate) fn follow_frontage(core: &mut SimCore) {
    let keys = core.parcels.take_road_changed_blocks();
    if keys.is_empty() {
        return;
    }
    let book = &core.parcels;
    let world = book.world();
    let (mut ids, mut found) = (Vec::new(), Vec::new());
    for key in keys {
        let Some(block) = book.block(key) else {
            continue;
        };
        let o = block.origin;
        let outline = (block.input.outline.iter()).map(|p| [p[0] + o[0], p[1] + o[1]]);
        let around = outline.fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        });
        book.built().in_box(world, around, &mut found);
        ids.extend_from_slice(&found);
    }
    ids.sort_unstable();
    ids.dedup();
    let mut front = Vec::new();
    let again: Vec<usize> = (ids.into_iter())
        .filter_map(|id| {
            let index = generated_on(core, id)?;
            let b = &core.allocator.buildings[index];
            let polygon = &book.built().get(id)?.polygon;
            // a fence planned with another frontage than the roads give now (round P13v)
            if let Some(plot) = (core.lot_fences.plans.get(&b.parcel_id.raw()))
                .filter(|p| p.generation == b.build_generation)
            {
                frontage_of(book, polygon, &mut front);
                return (plot.front != front).then_some(index);
            }
            let laid = core
                .vegetation_edits
                .yard_record((b.parcel_id.raw(), b.build_generation))[0]?;
            let polygon = &book.built().get(id)?.polygon;
            frontage_of(book, polygon, &mut front);
            (laid.iter())
                .any(|(_, plant)| {
                    let (p, along) = place_of(plant);
                    edge_of(polygon, p, along, 0.0)
                        .is_some_and(|(edge, street)| street != front[edge])
                })
                .then_some(index)
        })
        .collect();
    let cell_m = core.config.zone_cell_m;
    for index in again {
        core.allocator.queue_border_again(index, cell_m);
    }
}

/// The hand-over at a removal (step 8): of the hedge modules `laid` that the removed yard of
/// `key` recorded, those still standing on a side or rear line of a standing built parcel with
/// a generated plot (the module's centre within 5 cm of the parcel's edge, running with it,
/// within its extent) are added to that neighbour's yard record, the lowest id first; the rest
/// is returned for today's removal. A yard not on a built parcel hands nothing over.
pub(super) fn hand_over(
    core: &mut SimCore,
    key: YardKey,
    laid: Vec<(VegetationCell, Plant)>,
) -> Vec<(VegetationCell, Plant)> {
    if laid.is_empty() || !matches!(LandId::from_raw(key.0).kind(), LandKind::Built(_)) {
        return laid;
    }
    // a fenced plot laying its border again hands its old hedge to no one: its fence holds
    // every line it shares (round P13v); nor does a plot that lays none now (round P13w): its
    // neighbours lay their own lines again (`lay_gaps_beside`)
    if unhedged_and_standing(core, key) {
        return laid;
    }
    let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
    let around = (laid.iter()).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, (_, p)| {
        let (x, z) = (mm(p.x), mm(p.z));
        [b[0].min(x), b[1].min(z), b[2].max(x), b[3].max(z)]
    });
    let book = &core.parcels;
    let built = book.built();
    let mut ids = Vec::new();
    built.in_box(book.world(), around, &mut ids);
    // the standing neighbours with generated plots near the modules: their yard key and edges
    let neighbours: Vec<(YardKey, &[Point])> = (ids.iter())
        .filter_map(|&id| {
            let record = built.get(id)?;
            // a neighbour that lays no border holds no hedge (round P13w)
            let index = bordered_on(core, id)?;
            // a fenced neighbour lays its own lines: no hedge is handed to it
            if fence_family_of(core, index).is_some() {
                return None;
            }
            let b = &core.allocator.buildings[index];
            Some((
                (b.parcel_id.raw(), b.build_generation),
                record.polygon.as_slice(),
            ))
        })
        // a house laying its border again still stands: it hands nothing to itself
        .filter(|&(to, _)| to != key)
        .collect();
    let mut handed: BTreeMap<YardKey, Vec<(VegetationCell, Plant)>> = BTreeMap::new();
    let mut rest = Vec::with_capacity(laid.len());
    for (cell, plant) in laid {
        let standing = core.vegetation_edits.cell(cell).1.contains(&plant);
        let to = (standing)
            .then(|| {
                (neighbours.iter())
                    .find(|(_, polygon)| on_an_edge(polygon, &plant))
                    .map(|&(key, _)| key)
            })
            .flatten();
        match to {
            Some(to) => handed.entry(to).or_default().push((cell, plant)),
            None => rest.push((cell, plant)),
        }
    }
    for (to, modules) in handed {
        count(Work::BorderHandedOver, modules.len() as u64);
        core.vegetation_edits.record_yard_hedge(to, modules);
    }
    rest
}

// Whether the hedge module `plant` stands on an edge of `polygon` (world millimetres): its centre
// within `ON_LINE_M` of the edge's line and within its extent, the module running with it.
// `O(n)` for the polygon's `n` edges.
fn on_an_edge(polygon: &[Point], plant: &Plant) -> bool {
    let (x, z) = (f64::from(plant.x), f64::from(plant.z));
    let yaw = f64::from(plant.yaw);
    let along = (yaw.cos(), -yaw.sin());
    let n = polygon.len();
    (0..n).any(|i| {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        let (ax, az) = (a[0] as f64 / 1000.0, a[1] as f64 / 1000.0);
        let (dx, dz) = ((b[0] - a[0]) as f64 / 1000.0, (b[1] - a[1]) as f64 / 1000.0);
        let length = (dx * dx + dz * dz).sqrt();
        if length == 0.0 {
            return false;
        }
        let (ux, uz) = (dx / length, dz / length);
        let (px, pz) = (x - ax, z - az);
        let t = px * ux + pz * uz;
        (px * uz - pz * ux).abs() <= ON_LINE_M
            && (-ON_LINE_M..=length + ON_LINE_M).contains(&t)
            && (along.0 * ux + along.1 * uz).abs() >= WITH_EDGE_COS
    })
}

/// Whether the game lays a low hedge module like `plant` at `at` with `yaw` (`authored_clear`:
/// on no road, building site or ground too steep), for the border tests' gap rule (round
/// P13e2). O(1) samples.
#[cfg(test)]
pub(crate) fn hedge_module_clear(core: &SimCore, plant: &Plant, at: [f32; 2], yaw: f32) -> bool {
    let plant = Plant {
        x: at[0],
        z: at[1],
        yaw,
        ..*plant
    };
    placement::authored_clear(core, &plant)
}

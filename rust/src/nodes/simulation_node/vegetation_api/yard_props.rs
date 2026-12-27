// SPDX-License-Identifier: GPL-3.0-or-later

//! The yard props of houses and the lot props of shops, factories and row houses on generated
//! plots on the simulation core (`PARCEL-13` round P13x, `PARCEL-92`; `docs/parcels.md` sections 21.3 step 9, 21.33 and 21.37): planned when the
//! yards are published, with the house's border, and kept in the fences' store (`lot_fences.rs`),
//! whose rows draw them.
//!
//! **Rebuilt on explicit paths, never saved.** A house's props are planned at each
//! `YardEvent::Border` of its plot (its placement, a level change, the undo of its removal, an
//! asset reload, a road edit that moved its attachment) and at `YardEvent::Props` (a load: the
//! loaded houses' props, after the store was cleared); they go at `YardEvent::Removed` when the
//! house of that build no longer stands. Every plan replaces the parcel's props whole, so a plan
//! made twice from the same inputs is the same plan.
//!
//! The lot props of shops, factories and row houses (`PARCEL-92`, `PARCEL-94`,
//! `plot/lot_props.rs`) are planned at the same events and kept in the same store. So are a placed cemetery's grave rows (`PARCEL-98`) and a log landing's
//! stacks (`ECON-82`), at `YardEvent::Graves`
//! ([`plan_graves`]): `O(R log R)` for its `R` rows, no height read.
//!
//! **Planting keeps clear.** The props' grown footprints are kept in the store's clearance index;
//! the vegetation's site test refuses a plant there as it refuses one on a committed field
//! (`check_site`), and the patches under a footprint that came or went are bumped, so the
//! generator's trees there go at the next fetch and come back when the props go. A plant the
//! player placed stays where it stands: the props do not read the plants.
//!
//! **Cost.** A plan reads the house's parcel, its saved rectangle and its asset's expanded site:
//! `O(n + s)` to turn them into the plot's frame and `O(POSES (n + s))` a prop, at most four
//! height reads a pose (`plan_yard_props`); no allocation once the store's scratch has grown.
//! Never in a tick or a frame. A shop's plan is one pose a prop, its bound `plot/lot_props.rs`';
//! keeping it allocates the plot's exact list of props once a plan.

use super::*;
use crate::nodes::sim::core::lot_fences::{GravePlot, YardPlot, chunk_of, grown_world};
use crate::simulation::buildings::allocator::yard::{YardKey, YardOwner};
use crate::simulation::buildings::allocator::{LandId, LandKind, building_local_xz_basis};
use crate::simulation::parcels::plot::lot_props::{LotPlan, LotWants, lot_yard};
use crate::simulation::parcels::plot::yard_props::{PlotFrame, YardPlan, YardProp, house_yard};
use crate::simulation::parcels::plot::AssetPlots;

/// Plans the yard props of the house (round P13x) or the lot props of the shop, the factory or the
/// row house (`PARCEL-92`, `PARCEL-94`) of `key` and keeps them
/// in the fences' store, replacing what its parcel held; a plot that takes none (not a
/// generated plot of that build, no prop registered for it, or none stands)
/// drops what it held. The patches under the footprints that came or went are bumped. See the
/// module header for the cost.
pub(super) fn plan_props(core: &mut SimCore, key: YardKey) {
    let (mut plan, mut lot) = (YardPlan::default(), LotPlan::default());
    let frame = plan_of(core, key, &mut plan).or_else(|| lot_plan(core, key, &mut lot));
    let lot: Box<[YardProp]> = lot.props.iter().flatten().map(|&(_, prop)| prop).collect();
    let plot = frame.and_then(|frame| yard_plot(key, plan, lot, frame));
    if let Some(plot) = &plot {
        core.invalidate_vegetation_over(span(plot.bounds));
    }
    let was = core.lot_fences.set_yard(key, plot);
    if let Some(was) = was {
        core.invalidate_vegetation_over(span(was));
    }
}

// The plot of `key` as the store keeps it, or `None` when no prop stands. O(props).
fn yard_plot(key: YardKey, plan: YardPlan, lot: Box<[YardProp]>, frame: PlotFrame) -> Option<YardPlot> {
    let mut plot = YardPlot {
        generation: key.1,
        plan,
        lot,
        frame,
        chunk: (0, 0),
        bounds: [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
    };
    plot.props().next()?;
    plot.bounds = (plot.props().flat_map(|prop| grown_world(&frame, prop)))
        .fold(plot.bounds, |b, p| {
            [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
        });
    let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
    let b = plot.bounds;
    plot.chunk = chunk_of([mm((b[0] + b[2]) * 0.5), mm((b[1] + b[3]) * 0.5)]);
    Some(plot)
}

/// At a removal (`YardEvent::Removed`): the props of the plot of `key` go when its house of that
/// build no longer stands; nothing while it stands (a neighbour's border laid again removes and
/// lays its yard, the props stay). O(cells the footprints touch).
pub(super) fn drop_props(core: &mut SimCore, key: YardKey) {
    if !core.lot_fences.holds_yard(key) || super::yard_border::yard_stands(core, key) {
        return;
    }
    if let Some(was) = core.lot_fences.remove_yard(key) {
        core.invalidate_vegetation_over(span(was));
    }
}

/// Plans the grave rows of the placed building of `key` (`PARCEL-98`) and keeps them in the
/// fences' store, replacing what it held; a building that stands no more or whose asset lays no
/// row drops what it held. The patches under the beds that came or went are bumped.
/// The next snapshot shows as many rows as a cemetery's burials or a log landing's stock ask
/// (`SimCore::show_changed_yards`).
/// `O(R log R)` for the `R` rows.
pub(super) fn plan_graves(core: &mut SimCore, key: YardKey) {
    let plot = grave_plot(core, key);
    if let (Some(_), YardOwner::Placed(building)) = (&plot, YardOwner::of(key)) {
        core.households.graveyards.mark(building);
        core.allocator.mark_pile(building);
    }
    if let Some(plot) = &plot {
        core.invalidate_vegetation_over(span(plot.bounds));
    }
    if let Some(was) = core.lot_fences.set_graves(key, plot) {
        core.invalidate_vegetation_over(span(was));
    }
}

// The grave rows of the building of `key` on its pose, none shown; `None` when it has none.
fn grave_plot(core: &SimCore, key: YardKey) -> Option<GravePlot> {
    // only a building the player placed holds beds, by its handle
    let YardOwner::Placed(_) = YardOwner::of(key) else {
        return None;
    };
    let index = core.allocator.yard_building(key)?;
    let building = core.allocator.buildings.get(index)?;
    let asset = core.allocator.site_of(index)?.asset;
    let plan = core.allocator.registry.bed_plan(asset)?;
    let frontage = asset.manifest.building_frontage_forward();
    let (basis_x, basis_z) = building_local_xz_basis(building.facing_dir, frontage);
    let origin = Vector2::new(building.center_x, building.center_y);
    let beds: Vec<[Vector2; 4]> = (asset.manifest.building.as_ref()?.beds())
        .map(|corners| corners.map(|[x, z]| origin + basis_x * x + basis_z * z))
        .collect();
    let bounds = (beds.iter().flatten())
        .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| {
            [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
        });
    let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
    Some(GravePlot {
        generation: key.1,
        plan,
        pose: [origin, basis_x, basis_z].map(|v| [v.x, v.y]),
        shown: 0,
        last_low: false,
        beds,
        bounds,
        chunk: chunk_of([mm((bounds[0] + bounds[2]) * 0.5), mm((bounds[1] + bounds[3]) * 0.5)]),
    })
}

/// At a removal: the grave rows of the building of `key` go when it no longer stands.
/// O(cells the beds touch).
pub(super) fn drop_graves(core: &mut SimCore, key: YardKey) {
    if core.lot_fences.holds_graves(key)
        && !super::yard_border::yard_stands(core, key)
        && let Some(was) = core.lot_fences.set_graves(key, None)
    {
        core.invalidate_vegetation_over(span(was));
    }
}

// A box `[min x, min z, max x, max z]` as the vegetation's bounds.
fn span(b: [f32; 4]) -> (Vector2, Vector2) {
    (Vector2::new(b[0], b[1]), Vector2::new(b[2], b[3]))
}

/// The house of a yard key on a generated plot of the house recipe (the residential low houses,
/// whose border is the hedge): what its yard props' and garden's plans read.
pub(super) struct House<'a> {
    /// Its plot form.
    pub(super) form: crate::simulation::parcels::plot::PlotForm,
    /// Its asset's house plots.
    pub(super) plots: &'a crate::simulation::parcels::plot::HousePlot,
    /// Its built parcel's polygon, world millimetres.
    pub(super) polygon: &'a [crate::simulation::parcels::types::Point],
    /// Its saved rectangle.
    pub(super) saved: &'a crate::simulation::parcels::place::SavedSite,
}

/// The house of `key`, or `None`: not a standing house of that build on a generated plot of the
/// house recipe, or no saved rectangle. O(1).
pub(super) fn house_of(core: &SimCore, key: YardKey) -> Option<House<'_>> {
    let plot = plot_of(core, key)?;
    let AssetPlots::House(plots) = plot.plots else {
        return None;
    };
    Some(House {
        form: plot.choice.form()?,
        plots,
        polygon: plot.polygon,
        saved: plot.saved,
    })
}

// A standing building on its generated plot.
struct GeneratedPlot<'a> {
    asset: &'a crate::assets::AssetEntry,
    choice: crate::simulation::parcels::plot::PlotChoice,
    plots: &'a AssetPlots,
    polygon: &'a [crate::simulation::parcels::types::Point],
    saved: &'a crate::simulation::parcels::place::SavedSite,
}

// The building of `key` on its generated plot, or `None`: none of that build stands, or on an
// authored site. O(1).
fn plot_of(core: &SimCore, key: YardKey) -> Option<GeneratedPlot<'_>> {
    let LandKind::Built(id) = LandId::from_raw(key.0).kind() else {
        return None;
    };
    let handle = *core.allocator.parcel_buildings.get(&id)?;
    let index = core.allocator.building_handles.resolve(handle)?;
    let building = core.allocator.buildings.get(index)?;
    if building.build_generation != key.1 {
        return None;
    }
    let site = core.allocator.site_of(index)?;
    if !site.is_generated() {
        return None;
    }
    let Some(Ok(plots)) = site.asset.plots.as_ref() else {
        return None;
    };
    let book = &core.parcels;
    Some(GeneratedPlot {
        asset: site.asset,
        choice: building.plot_choice?,
        plots,
        polygon: &book.built().get(id)?.polygon,
        saved: book.built().site(id)?,
    })
}

// The lot props' plan of the building of `key` into `plan` and the plot's frame, or `None` when its
// plot takes none: a house's or no generated plot, or no lot prop registered for its sets.
fn lot_plan(core: &mut SimCore, key: YardKey, plan: &mut LotPlan) -> Option<PlotFrame> {
    if !core.allocator.registry.holds_yard_props().1 {
        return None;
    }
    let mut scratch = std::mem::take(&mut core.lot_fences.scratch);
    let frame = plot_of(core, key).and_then(|plot| {
        let building = plot.asset.manifest.building.as_ref()?;
        let recipe = plot.plots.recipe().lot_set();
        let own = building.yard_set.as_deref().filter(|set| *set != recipe);
        let registry = &core.allocator.registry;
        let wants = LotWants {
            rows: [registry.lot_uses(recipe), own.map_or(&[], |set| registry.lot_uses(set))],
            level: building.level,
        };
        if wants.rows.iter().all(|rows| rows.is_empty()) {
            return None;
        }
        core.with_graded_surface(|surface, query| {
            lot_yard(
                plot.polygon,
                plot.saved,
                plot.plots,
                plot.choice,
                wants,
                |[x, z]| Some((surface.surface_height_at(x, z, query) * 1000.0).round() as i64),
                &mut scratch,
                plan,
            )
        })
    });
    core.lot_fences.scratch = scratch;
    frame
}

// The plan of the house of `key` into `plan` and the plot's frame, or `None` when its plot takes
// no props (`house_of`).
fn plan_of(
    core: &mut SimCore,
    key: YardKey,
    plan: &mut YardPlan,
) -> Option<PlotFrame> {
    let store = &mut core.lot_fences;
    let (mut kinds, mut scratch) = (
        std::mem::take(&mut store.kinds),
        std::mem::take(&mut store.scratch),
    );
    core.allocator.registry.yard_kinds(&mut kinds);
    let frame = house_of(core, key).map(|house| {
        core.with_graded_surface(|surface, query| {
            house_yard(
                house.polygon,
                house.saved,
                house.plots,
                house.form,
                &kinds,
                |[x, z]| Some((surface.surface_height_at(x, z, query) * 1000.0).round() as i64),
                &mut scratch,
                plan,
            )
        })
    });
    (core.lot_fences.kinds, core.lot_fences.scratch) = (kinds, scratch);
    frame
}

/// The lot plan of the building of `key` made again as `plan_props` makes it, kept or not (tests).
/// `None` for a plot that takes none.
#[cfg(test)]
pub(crate) fn lot_plan_of(core: &mut SimCore, key: YardKey) -> Option<LotPlan> {
    let mut plan = LotPlan::default();
    lot_plan(core, key, &mut plan).map(|_| plan)
}

/// The plan of the house of `key` made again as `plan_props` makes it, kept or not (tests: the
/// counts of a house whose props all were refused). `None` for a plot that takes none.
#[cfg(test)]
pub(crate) fn yard_plan_of(core: &mut SimCore, key: YardKey) -> Option<YardPlan> {
    let mut plan = YardPlan::default();
    plan_of(core, key, &mut plan).map(|_| plan)
}

/// The plants the vegetation draws on the houses' yard props' grown footprints (tests: bar
/// P13x-4 asks none): each house's patch over its props' bounds, every plant whose stem lies
/// inside a grown footprint (world `f64`, the footprint's own corners). O(houses x their patch).
#[cfg(test)]
pub(crate) fn plants_on_props(core: &SimCore) -> usize {
    let mut on = 0;
    for plot in core.lot_fences.yards.values() {
        let quads: Vec<[[f64; 2]; 4]> = (plot.props())
            .map(|p| p.grown.map(|c| plot.frame.to_world(c)))
            .collect();
        let b = plot.bounds;
        let origin = Vector2::new(b[0] - 1.0, b[1] - 1.0);
        let span = (b[2] - b[0]).max(b[3] - b[1]) + 2.0;
        for plant in super::decorative_tree_patch(core, origin, span, true).chunks(6) {
            let p = [f64::from(plant[0]), f64::from(plant[2])];
            on += usize::from(quads.iter().any(|q| inside_quad(q, p)));
        }
    }
    on
}

/// Whether `p` lies inside the convex quad `q` (either winding), its edges included.
#[cfg(test)]
pub(crate) fn inside_quad(q: &[[f64; 2]; 4], p: [f64; 2]) -> bool {
    let sides = (0..4).map(|i| {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    });
    let (mut pos, mut neg) = (false, false);
    for s in sides {
        pos |= s > 0.0;
        neg |= s < 0.0;
    }
    !(pos && neg)
}

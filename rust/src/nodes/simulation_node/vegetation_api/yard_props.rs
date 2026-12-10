// SPDX-License-Identifier: GPL-3.0-or-later

//! The yard props of houses on generated plots on the simulation core (`PARCEL-13` round P13x,
//! `docs/parcels.md` sections 21.3 step 9 and 21.33): planned when the yards are published, with
//! the house's border, and kept in the fences' store (`lot_fences.rs`), whose rows draw them.
//!
//! **Rebuilt on explicit paths, never saved.** A house's props are planned at each
//! `YardEvent::Border` of its plot (its placement, a level change, the undo of its removal, an
//! asset reload, a road edit that moved its attachment) and at `YardEvent::Props` (a load: the
//! loaded houses' props, after the store was cleared); they go at `YardEvent::Removed` when the
//! house of that build no longer stands. Every plan replaces the parcel's props whole, so a plan
//! made twice from the same inputs is the same plan.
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
//! Never in a tick or a frame.

use super::*;
use crate::nodes::sim::core::lot_fences::{YardPlot, chunk_of};
use crate::simulation::buildings::allocator::yard::YardKey;
use crate::simulation::buildings::allocator::{LandId, LandKind};
use crate::simulation::parcels::plot::yard_props::{YardPlan, house_yard};
use crate::simulation::parcels::plot::{AssetPlots, Recipe};

/// Plans the yard props of the house of `key` (round P13x) and keeps them in the fences' store,
/// replacing what its parcel held; a plot that takes none (not a hedged house's generated plot of
/// that build, no yard prop registered, or none stands) drops what it held. The patches under
/// the footprints that came or went are bumped. See the module header for the cost.
pub(super) fn plan_props(core: &mut SimCore, key: YardKey) {
    let mut plan = YardPlan::default();
    let frame = plan_of(core, key, &mut plan);
    let plot = frame
        .filter(|_| plan.props.iter().any(Option::is_some))
        .map(|frame| {
            let corners = plan
                .props
                .map(|p| p.map(|p| p.grown.map(|c| frame.to_world(c))));
            let grown =
                corners.map(|c| c.map(|c| c.map(|[x, z]| Vector2::new(x as f32, z as f32))));
            let bounds = (grown.iter().flatten().flatten())
                .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| {
                    [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
                });
            let mm = |v: f32| (f64::from(v) * 1000.0).round() as i64;
            let centre = [
                mm((bounds[0] + bounds[2]) * 0.5),
                mm((bounds[1] + bounds[3]) * 0.5),
            ];
            let plot = YardPlot {
                generation: key.1,
                plan,
                frame,
                chunk: chunk_of(centre),
                bounds,
            };
            (plot, grown)
        });
    if let Some((plot, _)) = &plot {
        core.invalidate_vegetation_over(span(plot.bounds));
    }
    let was = core.lot_fences.set_yard(key, plot);
    if let Some(was) = was {
        core.invalidate_vegetation_over(span(was));
    }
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
    let LandKind::Built(id) = LandId::from_raw(key.0).kind() else {
        return None;
    };
    let handle = *core.allocator.parcel_buildings.get(&id)?;
    let index = core.allocator.building_handles.resolve(handle)?;
    let building = core.allocator.buildings.get(index)?;
    if building.build_generation != key.1 {
        return None;
    }
    let form = building.plot_choice?.form()?;
    let site = core.allocator.site_of(index)?;
    if !site.is_generated() {
        return None;
    }
    let Some(Ok(plots)) = site.asset.plots.as_ref() else {
        return None;
    };
    if plots.recipe() != Recipe::House {
        return None;
    }
    let AssetPlots::House(plots) = &**plots else {
        return None;
    };
    let book = &core.parcels;
    Some(House {
        form,
        plots,
        polygon: &book.built().get(id)?.polygon,
        saved: book.built().site(id)?,
    })
}

// The plan of the house of `key` into `plan` and the plot's frame, or `None` when its plot takes
// no props (`house_of`).
fn plan_of(
    core: &mut SimCore,
    key: YardKey,
    plan: &mut YardPlan,
) -> Option<crate::simulation::parcels::plot::yard_props::PlotFrame> {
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
        let quads: Vec<[[f64; 2]; 4]> = (plot.plan.props.iter().flatten())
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

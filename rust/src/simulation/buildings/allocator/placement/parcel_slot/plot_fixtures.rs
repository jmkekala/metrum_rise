// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `plot_tests` that other test modules use too.

use crate::nodes::sim::core::SimCore;
use crate::simulation::buildings::allocator::{
    LandKind, LotRect,
};
use crate::simulation::buildings::allocator::placement::parcel_slot::{
    Forced, ParcelSlotRejection, parcel_need,
};
use crate::simulation::parcels::book::fixtures::block_at;
use crate::simulation::parcels::joined::PlotRequest;
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::plot::DriveSide;
use godot::prelude::Vector2;

// Places `asset` on the parcel (or joined plot) the book picks for its recipe rectangle on
// `land_use` in the block of the slope street (`slope_street`), through the allocator's slot and
// placement, with what `force` forces of a house's plot; the building's index, or the refusal by
// name. Shared with the shops' tests (`shop_tests.rs`, round P13e2).
pub(super) fn place_generated(
    core: &mut SimCore,
    asset: &str,
    land_use: LandUse,
    force: Forced,
) -> Result<usize, String> {
    core.adopt_book_and_seal_take();
    let block = block_at(core, 40.0, 30.0);
    let need = parcel_need(core.allocator.registry.get(asset).unwrap(), land_use)
        .unwrap()
        .rect();
    let book = &core.parcels;
    let plot = (book.plot_for(
        block,
        &PlotRequest::for_rect(need.width, need.depth, 0),
        land_use,
    ))
    .and_then(|plot| book.plot_to_build(block, &plot, land_use))
    .ok_or("noplot")?;
    let road_block = book.block(block).unwrap().clone();
    let slot = core
        .allocator
        .resolve_parcel_slot_on(
            asset,
            &plot,
            &road_block,
            (core.config.zone_cell_m, &core.zone_profiles, &core.region_graph,
                &core.transit_network.roadbed,
                &core.heightmap,
            ),
            core.demand.runtime_catalog(),
            force,
        )
        .map_err(|why| match why {
            ParcelSlotRejection::Site(why) => format!("{why:?}"),
            other => format!("{other:?}"),
        })?;
    let index = core.allocator.place_on_parcel(
        &mut core.parcels,
        slot,
        core.demand.runtime_catalog(),
        core.demand.runtime_tuning(),
    );
    core.adopt_book_and_seal_take();
    core.publish_pending_building_site_changes();
    core.rebuild_building_entrances_internal();
    core.publish_parking_sites();
    Ok(index)
}

// Whether `p` lies in `lot` within a millimetre.
pub(super) fn in_lot(lot: LotRect, p: [f32; 2]) -> bool {
    (0..2).all(|c| p[c] >= lot.min[c] - 1e-3 && p[c] <= lot.max[c] + 1e-3)
}

/// What a building on a generated plot must hold (bars P13c-1, P13c-2, P13e2-2): its site
/// generated for its plot choice, every place proven by the game's lot proof (the automatic
/// route from its Driveway) and every loading bay by its dock proof (round P13e2: a shop's
/// dock through its freight gate), no rejection, the entrance on its own road and side with
/// walking lanes, and the door way and every stop way inside the lot, which lies in its built
/// parcel. Returns the places proven.
pub(crate) fn check_generated_plot(core: &SimCore, index: usize, name: &str) -> usize {
    let b = &core.allocator.buildings[index];
    let site = core.allocator.site_of(index).expect("a registered asset");
    assert!(site.is_generated(), "{name}: a generated site");
    assert!(b.plot_choice.is_some(), "{name}: a plot choice");
    let places = (site.anchors.iter())
        .filter(|a| a.anchor_type == crate::assets::AnchorType::Parking)
        .count();
    assert!(places > 0, "{name}: places");
    let proof = crate::simulation::parking::lots::lot_proof(
        &core.allocator,
        index,
        &core.region_graph,
        &core.transit_network.roadbed,
    );
    assert!(proof.issues.is_empty(), "{name}: {:?}", proof.issues);
    assert_eq!(proof.bays.len(), places, "{name}: every place proven");
    let docks = crate::simulation::parking::lots::dock_anchor_count(&site.anchors);
    assert!(proof.dock_issues.is_empty(), "{name}: {:?}", proof.dock_issues);
    assert_eq!(proof.docks.len(), docks, "{name}: every dock proven");
    assert!(
        core.parking_rejections(index).is_empty(),
        "{name}: {:?}",
        core.parking_rejections(index)
    );
    let entrance = &core.allocator.entrances[index];
    assert_eq!(
        (entrance.edge_idx, entrance.side),
        (b.edge_idx, b.side),
        "{name}"
    );
    assert!(
        entrance.foot_lane_fwd != usize::MAX || entrance.foot_lane_bkw != usize::MAX,
        "{name}: an entrance with walking lanes"
    );
    let lot = site.lot(10.0);
    for p in site.door_way.iter().flat_map(|way| way.iter()) {
        assert!(
            in_lot(lot, *p),
            "{name}: door way point {p:?} outside {lot:?}"
        );
    }
    for (anchor, way) in site.stop_ways.iter() {
        for p in way.iter() {
            assert!(
                in_lot(lot, *p),
                "{name}: stop way {anchor} point {p:?} outside {lot:?}"
            );
        }
    }
    // the lot, placed, lies in its built parcel (within a millimetre's rounding)
    let LandKind::Built(id) = b.parcel_id.kind() else {
        panic!("{name}: a built parcel");
    };
    let record = core.parcels.built().get(id).unwrap();
    let basis = crate::simulation::buildings::allocator::building_local_xz_basis(
        b.facing_dir,
        site.asset.manifest.building_frontage_forward(),
    );
    for [x, z] in lot.inset(0.002).corners() {
        let w = Vector2::new(b.center_x, b.center_y) + basis.0 * x + basis.1 * z;
        let p = [(w.x * 1000.0).round() as i64, (w.y * 1000.0).round() as i64];
        assert!(
            crate::simulation::parcels::geom::point_in_polygon(&record.polygon, p)
                != crate::simulation::parcels::geom::Place::Outside,
            "{name}: lot corner {p:?} outside its built parcel"
        );
    }
    places
}

/// The street side of the house `index` standing on a generated plot (round P13s): its side's
/// stable key, the street's line that key picks and the top step its parcel's depth's room
/// allows at its rectangle's start, read from the roads as they stand now (the block whose
/// origin is the saved rectangle's and whose street edge holds the plot's frontage). `None`
/// when no side is found. Allocates; tests only.
pub(crate) fn street_line_of(core: &SimCore, index: usize) -> Option<(u64, u8, u8)> {
    use crate::simulation::parcels::check::frontage_flags;
    use crate::simulation::parcels::place::Plot;
    use crate::simulation::parcels::plot::{
        GAP_STEP_MM, MAX_GAP_STEP, line_of_key, street_side_key,
    };
    use crate::simulation::parcels::rect::rect_depth_room;
    use crate::simulation::parcels::types::Block;
    let b = &core.allocator.buildings[index];
    let form = b.plot_choice.and_then(|choice| choice.form());
    let (LandKind::Built(id), Some(form)) = (b.parcel_id.kind(), form) else {
        return None;
    };
    let (record, saved) = (core.parcels.built().get(id)?, core.parcels.built().site(id)?);
    let plots = (core.allocator.registry.get(&b.asset_id))?.plots.as_ref()?.as_ref().ok()?;
    let least = plots.layout_need(crate::simulation::parcels::plot::PlotChoice::side(form.side()))?;
    let rect = saved.rect(&least);
    let o = saved.block_origin;
    let polygon: Vec<_> = record.polygon.iter().map(|p| [p[0] - o[0], p[1] - o[1]]).collect();
    let mut front = Vec::new();
    // the blocks that can hold parcels: the store's closed blocks and the book's zoned blocks of
    // open land (round U2b)
    let closed = core.parcels.store().road_blocks().blocks.into_iter();
    let closed = closed.filter(|b| b.land == crate::simulation::parcels::blocks::BlockLand::Closed);
    let open = core.parcels.open_blocks().iter().map(|(_, e)| e.block.clone());
    for block in closed.chain(open) {
        if block.origin != o {
            continue;
        }
        let Ok(whole) = Block::new(&block.input) else {
            continue;
        };
        frontage_flags(&whole, &polygon, &mut front);
        let plot = Plot { origin: o, polygon: &polygon, front: &front };
        if let Some(key) = street_side_key(&block.input, &plot, &rect) {
            let spare = rect_depth_room(&polygon, &rect) - least.depth;
            let top = (spare / GAP_STEP_MM).clamp(0, i64::from(MAX_GAP_STEP)) as u8;
            return Some((key, line_of_key(key), top));
        }
    }
    None
}

/// `PARCEL-47`'s scene (round P47-B1, the design's smallest cases): on the blank world a street
/// along x from -150 to 150 m, with a cross street from `(x, 0)` to `(ex, ez)` for each
/// `(x, ex, ez)` of `stems` (`[T_STEM]` a T whose stem runs to `+z`, across the street from the
/// land; `CROSSING` a crossing), `assets` alone in the registry (the frozen stock for none), and
/// the street's `-z` side zoned `land_use` by one stroke 12 m off its centre line from
/// `x = from` to `x = to` (a stroke ends at its side's end). The world and the key of the free
/// parcel holding `(at, -17)`.
pub(crate) fn junction_scene(
    stems: &[(f32, f32, f32)],
    at: (f32, f32, f32),
    land_use: LandUse,
    assets: &[&str],
) -> (SimCore, u64) {
    junction_scene_on(&[(-150.0, 0.0), (150.0, 0.0)], stems, at, land_use, assets)
}

/// [`junction_scene`] with the street through the points `street` (metres, `(x, z)`) in place
/// of the straight one.
pub(crate) fn junction_scene_on(
    street: &[(f32, f32)],
    stems: &[(f32, f32, f32)],
    (from, to, at): (f32, f32, f32),
    land_use: LandUse,
    assets: &[&str],
) -> (SimCore, u64) {
    use crate::nodes::sim::core::street_scene::{add_street, blank_world, free_parcel_at};
    use crate::assets::test_pack::test_pack_entries;
    use crate::simulation::parcels::frontage::LineValue;
    let v = Vector2::new;
    let mut core = blank_world(|_| {});
    if assets.is_empty() {
        crate::simulation::buildings::allocator::placement::parcel_slot::fixtures::install_stock(&mut core);
    } else {
        core.replace_asset_registry(test_pack_entries(assets, true).unwrap());
    }
    let points: Vec<Vector2> = street.iter().map(|&(x, z)| v(x, z)).collect();
    add_street(&mut core, &points).unwrap();
    for &(x, ex, ez) in stems {
        add_street(&mut core, &[v(x, 0.0), v(ex, ez)]).unwrap();
    }
    core.adopt_book_and_seal_take();
    core.finalize_network_render_products();
    let mm = |x: f32| [(f64::from(x) * 1000.0).round() as i64, -12_000];
    let written = core.zone_stretch(mm(from), mm(to), LineValue::Land(land_use));
    assert!(matches!(written, Some(Ok(_))), "{written:?}");
    let key = free_parcel_at(&mut core, v(at, -17.0)).expect("a free parcel");
    (core, key)
}

/// [`junction_scene`]'s T: a stem from the origin to `+z`, across the street from the land.
pub(crate) const T_STEM: (f32, f32, f32) = (0.0, 0.0, 150.0);

/// Each Driveway of the building `index` on its front road, in anchor order: its world x, its
/// station, and whether its kerb cut lies wholly between the junction mouths (the junction
/// rule's one measure, `kerb_cut_clear_of_junctions`).
pub(crate) fn driveways_of(core: &SimCore, index: usize) -> Vec<(f32, f32, bool)> {
    use crate::simulation::buildings::allocator::{BuildingAllocator, building_local_xz_basis};
    let b = &core.allocator.buildings[index];
    let site = core.allocator.site_of(index).unwrap();
    let (bx, bz) =
        building_local_xz_basis(b.facing_dir, site.asset.manifest.building_frontage_forward());
    let edge = core.region_graph.edge(b.edge_idx);
    (site.anchors.iter())
        .filter(|a| a.anchor_type == crate::assets::AnchorType::Driveway)
        .map(|a| {
            let at = Vector2::new(b.center_x, b.center_y) + bx * a.position[0] + bz * a.position[2];
            let geometry = &edge.physical_geometry;
            let station = BuildingAllocator::project_point_to_polyline_s(geometry, at);
            let width = a.width_m.unwrap_or(3.0);
            let clear =
                crate::simulation::parking::kerb_cut_clear_of_junctions(edge, station, width);
            (at.x, station, clear)
        })
        .collect()
}

/// The first rung `parcel_pose` gives `asset` on the plot growth gives it at the free parcel
/// `key` (`free_land_plot`: the parcel, or the joined plot it starts): a house's drive side or a
/// row's court end by the plot's hash (21.3 step 2), which `PARCEL-47`'s ladder starts from.
pub(crate) fn first_rung(
    core: &SimCore,
    key: u64,
    asset: &str,
) -> crate::simulation::parcels::plot::PlotChoice {
    use crate::simulation::parcels::rect::RectScratch;
    let land_use = core.parcels.free_parcel(key).and_then(|f| f.land_use).unwrap();
    let need = parcel_need(core.allocator.registry.get(asset).unwrap(), land_use).unwrap();
    let plot = super::growth::free_land_plot(&core.parcels, key, &need, &mut RectScratch::default())
        .expect("a plot");
    let block = core.parcels.block(plot.block).unwrap();
    let land = (plot.key, plot.generation);
    let plot = super::plot_of(&plot);
    let graph = &core.region_graph;
    let pose = super::parcel_pose(&need, &plot, land, block, graph, &mut RectScratch::default());
    pose.ok().and_then(|pose| pose.choice).expect("a generated plot's first rung")
}

// The other drive side.
pub(crate) fn other(side: DriveSide) -> DriveSide {
    match side {
        DriveSide::Right => DriveSide::Left,
        DriveSide::Left => DriveSide::Right,
    }
}

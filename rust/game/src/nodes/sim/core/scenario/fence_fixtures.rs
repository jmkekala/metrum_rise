// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `fence_cases` that other test modules use too.

use crate::assets::AssetManifest;
use crate::nodes::sim::core::lot_fences::FencedPlot;
use crate::nodes::sim::core::state::SimCore;
use crate::simulation::parcels::types::Point;

macro_rules! fence_pack {
    ($($id:literal),* $(,)?) => {
        [$(($id, include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/tests/mods/verkkoaita-fence/assets/",
            $id,
            "/asset.toml"
        )))),*]
    };
}

// The fence test pack's manifests.
pub(super) const FENCE_PACK: [(&str, &str); 7] = fence_pack!(
    "prop.boundary.verkkoaita_gate_4_5m_left",
    "prop.boundary.verkkoaita_gate_4_5m_right",
    "prop.boundary.verkkoaita_gate_6m_left",
    "prop.boundary.verkkoaita_gate_6m_right",
    "prop.boundary.verkkoaita_panel",
    "prop.boundary.verkkoaita_panel_half",
    "prop.boundary.verkkoaita_post",
);

/// Registers the fence test pack's pieces beside the core's assets.
pub(super) fn with_fence(core: &mut SimCore) {
    for (_, text) in FENCE_PACK {
        let manifest: AssetManifest = text.parse().unwrap();
        core.allocator
            .registry
            .register("verkkoaita-fence", manifest, String::new());
    }
    assert!(core.allocator.registry.fence_family().is_some());
}

/// What the fences of a city hold: bays, half bays, posts, leaves, gate openings, pieces
/// standing open, free ends (posts one bay ends at).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct FenceCounts {
    pub bays: usize,
    pub halves: usize,
    pub posts: usize,
    pub leaves: usize,
    pub openings: usize,
    pub open: usize,
    pub free_ends: usize,
    /// The greatest opening not at the paving or a gate: a piece standing open, or a corner's
    /// gap between two free ends, millimetres.
    pub greatest_open_mm: i64,
}

pub(super) fn m(p: Point) -> [f64; 2] {
    [p[0] as f64 / 1000.0, p[1] as f64 / 1000.0]
}

pub(super) fn to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - d[0] * t).hypot(p[1] - a[1] - d[1] * t)
}

fn to_ring(p: [f64; 2], ring: &[[f64; 2]]) -> f64 {
    (0..ring.len())
        .map(|i| to_segment(p, ring[i], ring[(i + 1) % ring.len()]))
        .fold(f64::MAX, f64::min)
}

pub(super) fn inside(p: [f64; 2], ring: &[[f64; 2]]) -> bool {
    let mut c = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
        {
            c = !c;
        }
    }
    c
}

// The standing fenced plots: built id, building index, plan.
pub(super) fn fenced(core: &SimCore) -> Vec<(u64, usize, &FencedPlot)> {
    let mut out: Vec<(u64, usize, &FencedPlot)> = (core.allocator.parcel_buildings.iter())
        .filter_map(|(&id, &handle)| {
            let index = core.allocator.building_handles.resolve(handle)?;
            let b = &core.allocator.buildings[index];
            let plot = core.lot_fences.plans.get(&b.parcel_id.raw())?;
            (plot.generation == b.build_generation).then_some((id, index, plot))
        })
        .collect();
    out.sort_by_key(|f| f.0);
    out
}

/// Bars P13v-1 and P13v-2 on every fenced plot of `core`, by coordinates; the counts.
/// - every bay's scale within 0.8 to 1.2 (its length over its pitch, a millimetre's rounding
///   allowed) and both its joints posts of the plan; the posts once;
/// - every free end (a post one bay ends at) a gate opening's post, an open piece's end, a
///   post within 1.0 m of the plot's paving or walls (the cut's opening), a post on a line a
///   fenced neighbour of lower id holds, or within 1.0 m of another free end (a corner's gap
///   under a metre);
/// - no bay point (five along it) strictly inside a paving (more than 2 mm inside it: the yard
///   paves to a fenced line and the fence stands on the paving's edge, the user's rule of
///   2026-12-12, round YD3), on a road, or off its parcel by more than 2 mm; no hedge module
///   standing on a bay's line (one border on a shared line).
pub(super) fn check_fences(core: &SimCore, name: &str) -> FenceCounts {
    let mut n = FenceCounts::default();
    let all = fenced(core);
    // each hedge module's centre and direction
    let hedge: Vec<([f64; 2], [f64; 2])> = (core.vegetation_edits.sorted_cells().into_iter())
        .flat_map(|cell| core.vegetation_edits.cell(cell).1.to_vec())
        .filter(crate::nodes::simulation_node::vegetation_api::is_hedge)
        .map(|p| {
            let yaw = f64::from(p.yaw);
            ([f64::from(p.x), f64::from(p.z)], [yaw.cos(), -yaw.sin()])
        })
        .collect();
    for &(id, index, plot) in &all {
        let plan = &plot.plan;
        let polygon: Vec<[f64; 2]> = core
            .parcels
            .built()
            .get(id)
            .unwrap()
            .polygon
            .iter()
            .map(|&p| m(p))
            .collect();
        let site = &core.allocator.building_sites[index];
        let paving: Vec<Vec<[f64; 2]>> = (site.surfaces.iter())
            .map(|s| {
                s.vertices_world
                    .iter()
                    .map(|v| [f64::from(v.x), f64::from(v.y)])
                    .collect()
            })
            .collect();
        let walls: Vec<Vec<[f64; 2]>> = (site.yard_walls())
            .map(|w| w.iter().map(|v| [f64::from(v.x), f64::from(v.y)]).collect())
            .collect();
        let mut sorted = plan.posts.clone();
        sorted.dedup();
        assert_eq!(sorted.len(), plan.posts.len(), "{name}: {id}: a post twice");
        n.posts += plan.posts.len();
        n.leaves += plan.gates.len();
        n.openings += plan.openings.len();
        n.open += plan.open.len();
        let mut degree = vec![0usize; plan.posts.len()];
        for bay in &plan.bays {
            let unit = if bay.half { 1.25 } else { 2.5 };
            let (a, b) = (m(bay.from), m(bay.to));
            let s = (b[0] - a[0]).hypot(b[1] - a[1]) / unit;
            assert!(
                (0.8 - 0.0015..=1.2 + 0.0015).contains(&s),
                "{name}: {id}: a bay at scale {s}: {bay:?}"
            );
            for end in [bay.from, bay.to] {
                let k = plan.posts.binary_search(&end);
                assert!(k.is_ok(), "{name}: {id}: a joint with no post {end:?}");
                degree[k.unwrap()] += 1;
            }
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                assert!(
                    inside(p, &polygon) || to_ring(p, &polygon) <= 0.002,
                    "{name}: {id}: a bay off its plot at {p:?}"
                );
                // On the edge of a yard's paving is not on it (round YD3: the user, 2026-12-12,
                // "if factories there should be fance between": the yard paves to a fenced line,
                // also between two factories, and the fence stands on the paving's edge).
                assert!(
                    !paving.iter().any(|ring| inside(p, ring) && to_ring(p, ring) > 0.002),
                    "{name}: {id}: a bay strictly inside a paving at {p:?}"
                );
                assert!(
                    core.transit_network
                        .roadbed
                        .grounded_height_at(p[0] as f32, p[1] as f32)
                        .is_none(),
                    "{name}: {id}: a bay on a road at {p:?}"
                );
            }
            // no hedge module running with the bay within 0.3 m of it
            let run = (b[0] - a[0]).hypot(b[1] - a[1]);
            let dir = [(b[0] - a[0]) / run, (b[1] - a[1]) / run];
            let beside: Vec<_> = (hedge.iter())
                .filter(|(h, along)| {
                    (along[0] * dir[0] + along[1] * dir[1]).abs() >= 0.97
                        && to_segment(*h, a, b) < 0.3
                })
                .collect();
            assert!(
                beside.is_empty(),
                "{name}: {id}: a hedge beside the fence: {beside:?}"
            );
            n.bays += usize::from(!bay.half);
            n.halves += usize::from(bay.half);
        }
        let opening_posts: Vec<Point> = (plan.openings.iter()).flat_map(|o| [o.0, o.1]).collect();
        let open_ends: Vec<Point> = (plan.open.iter()).flat_map(|o| [o.0, o.1]).collect();
        let free: Vec<[f64; 2]> = (plan.posts.iter().zip(&degree))
            .filter(|(p, d)| **d == 1 && !opening_posts.contains(p) && !open_ends.contains(p))
            .map(|(p, _)| m(*p))
            .collect();
        for (k, p) in free.iter().enumerate() {
            let near_paving = paving
                .iter()
                .chain(&walls)
                .any(|ring| to_ring(*p, ring) <= 1.0);
            let held = all.iter().any(|&(other, _, _)| {
                other < id && {
                    let ring: Vec<[f64; 2]> = core
                        .parcels
                        .built()
                        .get(other)
                        .unwrap()
                        .polygon
                        .iter()
                        .map(|&q| m(q))
                        .collect();
                    to_ring(*p, &ring) <= 0.005
                }
            });
            let corner = (free.iter().enumerate())
                .any(|(j, q)| j != k && (q[0] - p[0]).hypot(q[1] - p[1]) <= 1.0);
            assert!(
                near_paving || held || corner,
                "{name}: {id}: a free end at {p:?} with no paving, neighbour or corner by it"
            );
        }
        n.free_ends += free.len();
        for (a, b) in &plan.open {
            let l = ((b[0] - a[0]) as f64).hypot((b[1] - a[1]) as f64).round() as i64;
            n.greatest_open_mm = n.greatest_open_mm.max(l);
        }
        for (k, p) in free.iter().enumerate() {
            for q in &free[k + 1..] {
                let d = (q[0] - p[0]).hypot(q[1] - p[1]);
                if d <= 1.0 {
                    n.greatest_open_mm = n.greatest_open_mm.max((d * 1000.0).round() as i64);
                }
            }
        }
        // the rows: three per post, bay and leaf at most, each of FENCE_STRIDE floats
        assert!(plot.chunk.0.abs() < 1_000, "{name}: {id}: chunk");
    }
    n
}

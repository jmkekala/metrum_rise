// SPDX-License-Identifier: GPL-3.0-or-later

//! Building sites as grading and material clients (`TERRAIN-07-C`): the sites a window reads,
//! in a canonical order, their `Pad` seams, the `Pad` class and support height of the lattice
//! points their footprints hold, the material class of the first surface holding a point, and
//! the nearest material edge within the band.
//!
//! The terrain is the pad (`T11`): inside a support footprint, by the allocator's own
//! predicate, the graded height is the support height exactly. Sites are ordered by their
//! content (footprint, height, surfaces), never by building index, which a swap-remove far away
//! renumbers: the first surface holding a point, in that order and then in authored order, sets
//! its class.
//!
//! A site's ramps (`TERRAIN-78`) are sloped pads in front of its pad: the straight surface from
//! the pad's edge to the road's edge along parallel rulings. A point no footprint holds takes the
//! first ramp holding it, in the same order; each ramp's two outer rulings are `Pad` seams whose
//! height runs from the pad's to the road's. A setback ramp (`BUILD-05`) is eased: along each
//! ruling its grade rises from level over [`RAMP_EASE_M`] at either end ([`eased_fraction`]),
//! and its outer rulings are polylines through that profile.

use super::grade::{may_bind, may_lift};
use super::paving_edges::{
    Arc, Cover, EdgePiece, NamingReach, cut_under, may_lie_under, push_side_pieces,
    push_without_joints, ring_holds,
};
use super::prune::box_distance;
use super::seams::{Seam, SeamKind};
use crate::assets::SiteSurfaceMaterial;
use crate::simulation::buildings::allocator::site_footprint_contains;
use godot::prelude::Vector2;
use std::cmp::Ordering;

/// No site or edge index.
pub(super) const NO_SITE: u32 = u32::MAX;
// The bit of a rasterized pad entry that names a ramp sample: the rest indexes the buffer's ramp
// heights ([`SiteBuffer::height`]). Also the input words' mark of a site with ramps.
const RAMP_BIT: u32 = 1 << 31;
// Bounds padding around a ramp: its predicate is a closed test on coordinates computed in `f64`
// from the rulings' corners, which the box holds; rounding only lists more points.
const RAMP_PAD_M: f64 = 1.0e-6;
// Bounds padding around a footprint: the allocator's predicate accepts points up to 1 mm
// outside an edge (`SITE_POINT_EPS_M`), and f32 rounding of the corners.
const FOOTPRINT_PAD_M: f64 = 0.01;
// Bounds padding around a surface or an edge's band: rounding only lists more points, each
// then tested exactly.
const SURFACE_PAD_M: f64 = 1.0e-6;
// Distance from a polygon's sides beyond which a lattice point's side is the even-odd rule's
// along its row, so the point needs no predicate test: far above the allocator predicate's 1 mm
// tolerance and the f32 rounding of its crossings.
const SPAN_MARGIN_M: f64 = 0.01;
// The marker of an eased ramp in its words (`ramp_words`): the ruling count's high bit, so a
// straight ramp's words are as before `BUILD-05`.
const EASED_BIT: u32 = 1 << 31;
// The marker of a drawn ring in its words (`surface_words`): the material word's high bit, so an
// authored surface's words are as before the soft yards.
const RING_BIT: u32 = 1 << 31;
// The segments of an eased ramp's outer ruling over each end's ease: 0.5 m long over the 2 m
// ease, within 3 mm of the profile at a 15 % grade; shorter over a shorter one.
const EASE_SEGMENTS: usize = 4;

/// How far an eased ramp's grade takes to rise from level at each end of a ruling (`BUILD-05`),
/// metres, on a ruling of at least four times this ([`ramp_ease_m`]).
pub const RAMP_EASE_M: f64 = 2.0;

/// The ease at each end of an eased ruling `length` metres long (`BUILD-05`): [`RAMP_EASE_M`],
/// or a quarter of the ruling on a shorter one, so half of any ruling holds its steepest grade
/// and the grade changes by at most two thirds of it over 0.5 m on a 3 m drive. `O(1)`.
pub fn ramp_ease_m(length: f64) -> f64 {
    RAMP_EASE_M.min(0.25 * length.max(0.0))
}

/// The share of an eased ruling's fall (`BUILD-05`) reached `x` metres from one of its ends, on
/// a ruling `length` metres long: the grade rises linearly from level over `e` =
/// [`ramp_ease_m`], holds, and falls back to level over the last `e`, symmetric, so
/// `1 - f(length - x) = f(x)`. `1` on a ruling of no length. `O(1)`.
pub fn eased_fraction(x: f64, length: f64) -> f64 {
    if length <= 0.0 {
        return 1.0;
    }
    let ease = ramp_ease_m(length);
    let grade = 1.0 / (length - ease);
    let x = x.clamp(0.0, length);
    if x <= ease {
        0.5 * grade * x * x / ease
    } else if x <= length - ease {
        grade * (x - 0.5 * ease)
    } else {
        let rest = length - x;
        1.0 - 0.5 * grade * rest * rest / ease
    }
}

/// The steepest grade of an eased ruling (`BUILD-05`, [`eased_fraction`]) falling `fall` metres
/// over `length` metres: its held middle grade, `|fall| / (length - e)`. Infinite on a ruling of
/// no length that falls. `O(1)`.
pub fn eased_steepest_grade(fall: f64, length: f64) -> f64 {
    if length <= 0.0 {
        return if fall == 0.0 { 0.0 } else { f64::INFINITY };
    }
    fall.abs() / (length - ramp_ease_m(length))
}

/// What the graded terrain reads of building sites: the sites whose bounds meet a rectangle,
/// through a spatial index (the allocator's 64 m site cells), never a scan of every site.
pub trait SiteSource: Sync {
    /// Whether rectangle queries can be answered without scanning every site: false while
    /// the source's index is being rebuilt. Fixed while the source is borrowed.
    fn ready(&self) -> bool;

    /// Appends to `out` ([`SiteBuffer::push_site`], [`SiteBuffer::push_surface`]) every site
    /// whose bounds (lot, footprint and surfaces) meet `rect` (`[min_x, min_z, max_x, max_z]`),
    /// possibly more. Only called while [`Self::ready`].
    fn sites_in_bounds(&self, rect: [f64; 4], out: &mut SiteBuffer);

    /// [`Self::sites_in_bounds`], where the source may leave out the sites `first` does not
    /// keep (a query's first pass, [`FirstPass`]), tested before a site is copied. The default
    /// keeps every site and marks the buffer complete, so a later pass of the same window sorts
    /// the other sites' seams without gathering again.
    fn sites_in_bounds_first(&self, rect: [f64; 4], first: &FirstPass, out: &mut SiteBuffer) {
        let _ = first;
        self.sites_in_bounds(rect, out);
        out.complete = true;
    }

    /// Whether the source holds site changes the graded query index has not followed yet (the
    /// allocator's unpublished ones): an indexed query then reads no answer the index keeps per
    /// entry (`TERRAIN-83` round W2c). None by default.
    fn changes_pending(&self) -> bool {
        false
    }
}

/// What a point query's first pass reads of the sites in its window (`TERRAIN-78` round R4):
/// the sites whose bounds meet the query's rectangle (they may hold one of its points), and
/// those whose pad seams may bind its base ([`may_bind`] on the bounds and height range of all
/// the site's seams, which hold each seam's). The other sites of the window hold no listed seam
/// and no point; only the second pass (a cut's lift, [`FirstPass::with_lift`]), the quiet test
/// and the raycast read them.
#[derive(Clone, Copy, Debug)]
pub struct FirstPass {
    rect: [f64; 4],
    base: (f64, f64),
    all: bool,
    // With the second pass's sites: those a seam of which may lift a first-pass value of at
    // least this floor (`may_lift` on the site's highest height and its bounds' distance).
    lift: Option<f64>,
}

impl FirstPass {
    pub(super) fn new(rect: [f64; 4], base: (f64, f64), all: bool) -> Self {
        Self {
            rect,
            base,
            all,
            lift: None,
        }
    }

    /// The first pass's sites and those whose seams may lift a value of at least `floor`, a
    /// lower bound of every first-pass value below its base in the rectangle.
    pub(super) fn with_lift(rect: [f64; 4], base: (f64, f64), all: bool, floor: f64) -> Self {
        Self {
            rect,
            base,
            all,
            lift: Some(floor),
        }
    }

    /// Whether the first pass reads a site whose footprint, surfaces and ramps lie in `bounds`
    /// (`[min_x, min_z, max_x, max_z]`) and whose support height and ramp road heights lie in
    /// `heights` (`(lowest, highest)`). Wider bounds or heights only keep more. `O(1)`.
    #[inline]
    pub fn keeps(&self, bounds: [f64; 4], heights: (f64, f64)) -> bool {
        // A site holds a point only within its bounds grown by the predicates' padding, the
        // widest of which is the footprint's.
        let [min_x, min_z, max_x, max_z] = self.rect;
        let may_hold = bounds[0] - FOOTPRINT_PAD_M <= max_x
            && bounds[2] + FOOTPRINT_PAD_M >= min_x
            && bounds[1] - FOOTPRINT_PAD_M <= max_z
            && bounds[3] + FOOTPRINT_PAD_M >= min_z;
        if self.all || may_hold {
            return true;
        }
        let distance = box_distance(bounds, self.rect);
        may_bind(heights, self.base, distance, 0.0)
            || self
                .lift
                .is_some_and(|floor| may_lift(heights.1, floor, distance))
    }
}

/// A world without building sites, for road-only fixtures.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoSites;

impl SiteSource for NoSites {
    fn ready(&self) -> bool {
        true
    }

    fn sites_in_bounds(&self, _: [f64; 4], _: &mut SiteBuffer) {}
}

// One site of a buffer: its footprint corners, surfaces and ramps (ranges into the buffer's
// points, surfaces and ramps), the footprint's XZ bounds, its support height, and the bounds and
// height range of all its pad seams (the footprint's sides and its ramps' outer rulings).
#[derive(Clone, Copy, Debug, PartialEq)]
struct SiteRecord {
    footprint: (u32, u32),
    bounds: [f64; 4],
    height: f32,
    surfaces: (u32, u32),
    ramps: (u32, u32),
    seam_bounds: [f64; 4],
    seam_heights: (f64, f64),
}

/// One pad seam with its owner (`TERRAIN-83`, [`SiteBuffer::pad_sides_in`]): the seam, the
/// held region on its left, the buffer index of its site, and the ramp whose outer ruling it is
/// (`None` for a footprint side).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PadSide {
    pub(super) seam: Seam,
    pub(super) site: u32,
    pub(super) ramp: Option<u32>,
}

/// One ruling of a site's ramp (`TERRAIN-78`): the point on the pad's edge, the point where the
/// line from it along the lot's facing direction meets the road's outer edge, and the edge's
/// height there. World XZ, `f32` like the footprint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RampRuling {
    /// Start on the pad's edge, at the support height.
    pub pad: Vector2,
    /// End on the road's outer edge.
    pub road: Vector2,
    /// The road edge's height at [`Self::road`], metres.
    pub road_height_m: f32,
}

// One ramp: its unit facing direction and the tangent across it (`[fx, fz, tx, tz]`, the tangent
// `(-fz, fx)`), the frame's origin (its first ruling's pad point), its XZ bounds, its rulings (a
// range into the buffer's, by ascending `s`), its facing as given and whether it is eased
// (`BUILD-05`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct RampRecord {
    frame: [f64; 4],
    origin: [f64; 2],
    bounds: [f64; 4],
    rulings: (u32, u32),
    facing: Vector2,
    eased: bool,
}

// One ruling in its ramp's frame: its position `s` across, the pad's and the road's depths `t`
// along the facing direction, the road edge's height, and the ruling as given.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RulingRecord {
    s: f64,
    pad_t: f64,
    road_t: f64,
    height: f64,
    source: RampRuling,
}

// One surface polygon: its material, corners and XZ bounds, its arcs' included. A drawn ring
// (`RENDER-108`) also has a signed radius per side, from `radii`, and its bare stretches; a
// surface pushed as a plain polygon has straight sides and no bare one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SurfaceRecord {
    material: SiteSurfaceMaterial,
    points: (u32, u32),
    bounds: [f64; 4],
    radii: Option<u32>,
    runs: (u32, u32),
}

/// The building sites of one window, filled by a [`SiteSource`] and put in canonical order by
/// the bake or query that reads them. Reused between windows, so gathering allocates nothing
/// once warm.
#[derive(Clone, Debug, Default)]
pub struct SiteBuffer {
    sites: Vec<SiteRecord>,
    pub(super) lots: Vec<[Vector2; 4]>,
    points: Vec<Vector2>,
    surfaces: Vec<SurfaceRecord>,
    // The drawn rings' radii, one a side, and bare stretches, each with its side's index.
    radii: Vec<f32>,
    runs: Vec<(u32, [f64; 4])>,
    // The boxes of the authored surfaces, which roadside ditches keep off.
    authored: Vec<[f64; 4]>,
    ramps: Vec<RampRecord>,
    rulings: Vec<RulingRecord>,
    // The heights of the ramp samples [`Self::rasterize_pads`] named (`RAMP_BIT`).
    ramp_heights: Vec<f64>,
    // Site positions in canonical order.
    order: Vec<u32>,
    // The pieces of the material edges, the surface's interior on the left, sorted by key and
    // unique.
    edges: Vec<EdgePiece>,
    // One site's pieces, each with its surface, before those that draw nothing are left out, and
    // where one of them crosses a ring.
    site_pieces: Vec<(EdgePiece, u32)>,
    cuts: Vec<f64>,
    ring: Vec<[f64; 2]>,
    arcs: Vec<Arc>,
    // Whether the last gather holds every site of its rectangle: a full gather, or a first-pass
    // gather from a source that keeps every site.
    complete: bool,
    // The two render gathers read the derived outline. Point queries keep authored paving.
    draw_outline: bool,
}

impl SiteBuffer {
    /// Occupied lot reservation, including the frontage beyond the support pad.
    pub(crate) fn push_built_lot(&mut self, corners: [Vector2; 4]) {
        self.lots.push(corners);
    }

    pub(super) fn obstacles(&self) -> impl Iterator<Item = [f64; 4]> + '_ {
        self.sites.iter().map(|s| s.seam_bounds).chain(self.authored.iter().copied())
    }

    /// Adds one site: its support footprint corners (world XZ) and flat support height. Its
    /// surfaces follow with [`Self::push_surface`].
    pub fn push_site(&mut self, footprint: &[Vector2], support_height_m: f32) {
        let start = self.points.len() as u32;
        self.points.extend_from_slice(footprint);
        let (surfaces, ramps) = (self.surfaces.len() as u32, self.ramps.len() as u32);
        let bounds = bounds_of(footprint);
        let height = f64::from(support_height_m);
        self.sites.push(SiteRecord {
            footprint: (start, self.points.len() as u32),
            bounds,
            height: support_height_m,
            surfaces: (surfaces, surfaces),
            ramps: (ramps, ramps),
            seam_bounds: bounds,
            seam_heights: (height, height),
        });
    }

    /// Adds a ramp (`TERRAIN-78`) to the last site: its unit facing direction (world XZ), its
    /// rulings, by ascending position across the facing direction, and whether it is eased (a
    /// setback ramp, `BUILD-05`, [`eased_fraction`]); fewer than two rulings hold no point and
    /// add nothing. `O(rulings)`.
    pub fn push_ramp(&mut self, facing: Vector2, rulings: &[RampRuling], eased: bool) {
        let Some(site) = self.sites.last_mut() else {
            return;
        };
        if rulings.len() < 2 {
            return;
        }
        let (fx, fz) = (f64::from(facing.x), f64::from(facing.y));
        let frame = [fx, fz, -fz, fx];
        let origin = [f64::from(rulings[0].pad.x), f64::from(rulings[0].pad.y)];
        let start = self.rulings.len() as u32;
        let (mut bounds, mut heights) = (EMPTY_BOUNDS, site.seam_heights);
        for &ruling in rulings {
            let [pad, road] = [ruling.pad, ruling.road].map(|p| [f64::from(p.x), f64::from(p.y)]);
            bounds = grow_bounds(grow_bounds(bounds, pad), road);
            let height = f64::from(ruling.road_height_m);
            heights = (heights.0.min(height), heights.1.max(height));
            self.rulings.push(RulingRecord {
                s: frame_s(frame, origin, pad),
                pad_t: frame_t(frame, origin, pad),
                road_t: frame_t(frame, origin, road),
                height,
                source: ruling,
            });
        }
        self.ramps.push(RampRecord {
            frame,
            origin,
            bounds,
            rulings: (start, self.rulings.len() as u32),
            facing,
            eased,
        });
        site.ramps.1 = self.ramps.len() as u32;
        site.seam_bounds = union_bounds(site.seam_bounds, bounds);
        site.seam_heights = heights;
    }

    /// Adds a surface polygon (world XZ) to the last site, after its earlier surfaces: straight
    /// hard sides.
    pub fn push_surface(&mut self, material: SiteSurfaceMaterial, polygon: &[Vector2]) {
        self.push_authored_box(polygon);
        self.push_polygon(material, polygon, None);
    }

    /// Adds a ring of a site's drawn paving (`RENDER-108`), counter-clockwise, to the last site:
    /// its corners, per side the signed radius of its arc (0 straight) and its bare stretches,
    /// each with its side's index, in order. The authored surfaces it stands for go to
    /// [`Self::push_authored_box`].
    pub(crate) fn push_ring(
        &mut self,
        material: SiteSurfaceMaterial,
        points: &[Vector2],
        radii: &[f32],
        runs: impl Iterator<Item = (u32, [f64; 4])>,
    ) {
        debug_assert_eq!(points.len(), radii.len(), "a radius a side");
        let (radius_at, first) = (self.radii.len() as u32, self.runs.len() as u32);
        self.radii.extend_from_slice(radii);
        self.runs.extend(runs);
        self.push_polygon(material, points, Some((radius_at, (first, self.runs.len() as u32))));
    }

    /// The box of an authored surface: the ground a roadside ditch keeps off, whatever its drawn
    /// edge, so the drawing moves no height.
    pub(crate) fn push_authored_box(&mut self, polygon: &[Vector2]) {
        self.authored.push(bounds_of(polygon));
    }

    fn push_polygon(
        &mut self,
        material: SiteSurfaceMaterial,
        polygon: &[Vector2],
        drawn: Option<(u32, (u32, u32))>,
    ) {
        let start = self.points.len() as u32;
        self.points.extend_from_slice(polygon);
        let mut record = SurfaceRecord {
            material,
            points: (start, self.points.len() as u32),
            bounds: bounds_of(polygon),
            radii: drawn.map(|(radii, _)| radii),
            runs: drawn.map_or((0, 0), |(_, runs)| runs),
        };
        for arc in self.arcs_of(&record) {
            record.bounds = union_bounds(record.bounds, arc.bounds());
        }
        self.surfaces.push(record);
        if let Some(site) = self.sites.last_mut() {
            site.surfaces.1 = self.surfaces.len() as u32;
        }
    }

    // The curved sides of a drawn ring.
    fn arcs_of(&self, surface: &SurfaceRecord) -> impl Iterator<Item = Arc> + '_ {
        let points = &self.points[surface.points.0 as usize..surface.points.1 as usize];
        let radii = surface.radii.map_or(&[][..], |at| &self.radii[at as usize..][..points.len()]);
        radii.iter().enumerate().filter(|(_, r)| **r != 0.0).filter_map(|(i, &radius)| {
            let ends = [points[i], points[(i + 1) % points.len()]];
            let [a, b] = ends.map(|p| [f64::from(p.x), f64::from(p.y)]);
            Arc::new(a, b, f64::from(radius))
        })
    }

    pub(super) fn clear(&mut self) {
        self.sites.clear();
        self.lots.clear();
        self.points.clear();
        self.surfaces.clear();
        self.radii.clear();
        self.runs.clear();
        self.authored.clear();
        self.ramps.clear();
        self.rulings.clear();
        self.ramp_heights.clear();
        self.order.clear();
        self.edges.clear();
        self.complete = false;
        self.draw_outline = false;
    }

    /// Whether this gather reads drawn paving, for the bake and tile residency.
    pub(crate) fn draws_outline(&self) -> bool {
        self.draw_outline
    }

    /// Whether the last gather holds every site of its rectangle, not only a first pass's.
    pub(super) fn is_complete(&self) -> bool {
        self.complete
    }

    /// How many sites were gathered (test counters).
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn len(&self) -> usize {
        self.sites.len()
    }

    /// Whether no site was gathered.
    pub(super) fn is_empty(&self) -> bool {
        self.sites.is_empty()
    }

    /// Whether a gathered site's pad or ramps (its seams' bounds) come within `reach` metres of
    /// the world point `(x, z)` on either axis (`TERRAIN-83`: the queries' near-wall answer).
    /// `O(sites)`.
    pub(super) fn seams_near(&self, x: f64, z: f64, reach: f64) -> bool {
        self.sites
            .iter()
            .any(|site| inside_box(site.seam_bounds, x, z, reach))
    }

    /// Gathers the sites meeting `rect` from a ready `source` in canonical order, with their
    /// drawn edges. `O(sites log sites + edges log edges)`.
    pub(super) fn gather(&mut self, source: &(impl SiteSource + ?Sized), rect: [f64; 4]) {
        debug_assert!(
            source.ready(),
            "graded terrain sites read from an unready source"
        );
        self.clear();
        self.draw_outline = true;
        source.sites_in_bounds(rect, self);
        self.complete = true;
        self.order_sites();
        self.list_edges();
    }

    /// [`Self::gather`] for a reader of pads and heights alone: the canonical order with the
    /// authored paving, no drawn ring and no material edge, which costs most of a drawn gather
    /// (`RENDER-108`). `O(sites log sites)`.
    pub(super) fn gather_ordered(&mut self, source: &(impl SiteSource + ?Sized), rect: [f64; 4]) {
        self.gather_unordered(source, rect);
        self.order_sites();
    }

    /// Gathers the sites meeting `rect` from a ready `source` in the source's order, without the
    /// canonical order and the material edges, for the readers that do not depend on the order:
    /// [`Self::for_each_pad_seam`] (the selection's floor), and [`Self::pad_at`],
    /// [`Self::height`] and [`Self::material_at`], which compare only the sites holding their
    /// point (the point queries, `docs/terrain.md` T19 (a)). `O(sites)`.
    pub(super) fn gather_unordered(&mut self, source: &(impl SiteSource + ?Sized), rect: [f64; 4]) {
        debug_assert!(
            source.ready(),
            "graded terrain sites read from an unready source"
        );
        self.clear();
        source.sites_in_bounds(rect, self);
        self.complete = true;
    }

    /// [`Self::gather_unordered`] of the sites a query's first pass reads ([`FirstPass`]),
    /// possibly more ([`Self::is_complete`] when the source kept every site). `O(sites kept)`
    /// plus the source's candidates, each tested in `O(1)`.
    pub(super) fn gather_first(
        &mut self,
        source: &(impl SiteSource + ?Sized),
        rect: [f64; 4],
        first: &FirstPass,
    ) {
        debug_assert!(
            source.ready(),
            "graded terrain sites read from an unready source"
        );
        self.clear();
        source.sites_in_bounds_first(rect, first, self);
    }

    // Orders the sites by content.
    fn order_sites(&mut self) {
        self.order.clear();
        self.order.extend(0..self.sites.len() as u32);
        let mut order = std::mem::take(&mut self.order);
        let content = self.content();
        order.sort_unstable_by(|&a, &b| {
            content.compare(&self.sites[a as usize], &self.sites[b as usize])
        });
        self.order = order;
    }

    // Builds the material edge list. O(edges log edges), and each site's pieces against its rings.
    fn list_edges(&mut self) {
        let mut edges = std::mem::take(&mut self.edges);
        edges.clear();
        let mut pieces = std::mem::take(&mut self.site_pieces);
        for site in 0..self.sites.len() {
            let (from, to) = self.sites[site].surfaces;
            pieces.clear();
            for surface in from..to {
                let record = self.surfaces[surface as usize];
                self.oriented_ring(record.points);
                let n = self.ring.len();
                if n < 2 {
                    continue;
                }
                let class = material_class(record.material);
                let mut runs = &self.runs[record.runs.0 as usize..record.runs.1 as usize];
                for i in 0..n {
                    let radius = record.radii.map_or(0.0, |at| f64::from(self.radii[at as usize + i]));
                    let own = runs.iter().take_while(|(side, _)| *side as usize == i).count();
                    let (here, rest) = runs.split_at(own);
                    runs = rest;
                    push_side_pieces(
                        (self.ring[i], self.ring[(i + 1) % n], radius),
                        class,
                        here.iter().map(|(_, run)| *run),
                        |piece| pieces.push((piece, surface)),
                    );
                }
            }
            for surface in from..to {
                let record = self.surfaces[surface as usize];
                let class = material_class(record.material);
                if !pieces.iter().any(|(piece, owner)| {
                    *owner != surface && may_lie_under(piece, class, record.bounds)
                }) {
                    continue;
                }
                self.surface_ring(&record);
                let cover = Cover {
                    surface,
                    class,
                    ring: &self.ring,
                    arcs: &self.arcs,
                    bounds: record.bounds,
                };
                cut_under(&mut pieces, &cover, &mut self.cuts);
            }
            push_without_joints(&pieces, |piece, _| edges.push(piece));
        }
        self.site_pieces = pieces;
        edges.sort_unstable_by_key(EdgePiece::key);
        edges.dedup_by_key(|piece| piece.key());
        self.edges = edges;
    }

    // The corners of a surface into `self.ring` and its arcs into `self.arcs`.
    fn surface_ring(&mut self, surface: &SurfaceRecord) {
        self.oriented_ring(surface.points);
        let mut arcs = std::mem::take(&mut self.arcs);
        arcs.clear();
        arcs.extend(self.arcs_of(surface));
        self.arcs = arcs;
    }

    // The f64 corners of `points`, oriented with positive signed area (the material partition's
    // convention), into `self.ring`.
    fn oriented_ring(&mut self, (start, end): (u32, u32)) {
        self.ring.clear();
        self.ring.extend(
            self.points[start as usize..end as usize]
                .iter()
                .map(|p| [f64::from(p.x), f64::from(p.y)]),
        );
        if signed_area(&self.ring) < 0.0 {
            self.ring.reverse();
        }
    }

    // The site at canonical position `rank`.
    fn ranked(&self, rank: usize) -> &SiteRecord {
        &self.sites[self.order[rank] as usize]
    }

    fn footprint(&self, site: &SiteRecord) -> &[Vector2] {
        &self.points[site.footprint.0 as usize..site.footprint.1 as usize]
    }

    /// The support height of the site at buffer index `index` ([`Self::pad_at`]), or the ramp
    /// height of a sample [`Self::rasterize_pads`] named, metres.
    pub(super) fn height(&self, index: u32) -> f64 {
        if index & RAMP_BIT != 0 {
            return self.ramp_heights[(index & !RAMP_BIT) as usize];
        }
        f64::from(self.sites[index as usize].height)
    }

    // What the canonical order compares.
    fn content(&self) -> Content<'_> {
        Content {
            points: &self.points,
            surfaces: &self.surfaces,
            radii: &self.radii,
            runs: &self.runs,
            ramps: &self.ramps,
            rulings: &self.rulings,
        }
    }

    // Whether the site at buffer index `a` comes before the one at `b` in canonical order. Sites
    // equal in that order are equal in content, so either answers for both.
    fn precedes(&self, a: usize, b: usize) -> bool {
        self.content()
            .compare(&self.sites[a], &self.sites[b])
            .is_lt()
    }

    // The rulings of `ramp`.
    fn rulings_of(&self, ramp: &RampRecord) -> &[RulingRecord] {
        &self.rulings[ramp.rulings.0 as usize..ramp.rulings.1 as usize]
    }

    /// The pieces of the material edges, sorted by key, interior on the left.
    pub(super) fn edges(&self) -> &[EdgePiece] {
        &self.edges
    }

    /// Appends the `Pad` seams of every site, sorted by key. `O(corners log corners)`.
    pub(super) fn push_pad_seams(&mut self, out: &mut Vec<Seam>) {
        let start = out.len();
        self.for_each_pad_seam(|seam| out.push(seam));
        // Sorted by key, the gathered order is gone: seams with equal keys are equal.
        out[start..].sort_unstable_by_key(Seam::key);
    }

    /// Visits the `Pad` seams of every site in the buffer's order: each footprint side at the
    /// support height, oriented counter-clockwise (positive signed area in XZ), each site's
    /// sides from its first corner, then each ramp's first and last rulings from the pad's
    /// height to the road's, the ramp on their left. A footprint of fewer than three corners
    /// holds no point and gives none. `O(corners + ramps)`.
    pub(super) fn for_each_pad_seam(&mut self, visit: impl FnMut(Seam)) {
        self.for_each_pad_seam_where(|_, _| true, visit);
    }

    /// [`Self::for_each_pad_seam`] over the sites `keep` accepts by the XZ bounds
    /// (`[min_x, min_z, max_x, max_z]`) and height range (`(lowest, highest)`) of all their pad
    /// seams, which hold each one's, skipping the others' footprints (`TERRAIN-07-F`, T37 (b)).
    /// `O(sites + corners and ramps of the sites kept)`.
    pub(super) fn for_each_pad_seam_where(
        &mut self,
        mut keep: impl FnMut([f64; 4], (f64, f64)) -> bool,
        mut visit: impl FnMut(Seam),
    ) {
        for index in 0..self.sites.len() {
            let site = self.sites[index];
            let height = f64::from(site.height);
            if site.footprint.1 - site.footprint.0 < 3 || !keep(site.seam_bounds, site.seam_heights)
            {
                continue;
            }
            self.oriented_ring(site.footprint);
            let n = self.ring.len();
            for i in 0..n {
                let ([ax, az], [bx, bz]) = (self.ring[i], self.ring[(i + 1) % n]);
                visit(Seam {
                    a: [ax, height, az],
                    b: [bx, height, bz],
                    kind: SeamKind::Pad,
                    retained: false,
                });
            }
            for ramp in &self.ramps[site.ramps.0 as usize..site.ramps.1 as usize] {
                let rulings = &self.rulings[ramp.rulings.0 as usize..ramp.rulings.1 as usize];
                visit_ramp_sides(ramp, rulings, height, &mut visit);
            }
        }
    }

    /// The buffer index of the first site in canonical order whose support footprint holds the
    /// world point `(x, z)` by the allocator's predicate, else [`NO_SITE`]. In any gather order:
    /// only the holders are compared. `O(sites x corners)`.
    pub(super) fn pad_at(&self, x: f64, z: f64) -> u32 {
        let point = Vector2::new(x as f32, z as f32);
        let mut first = None;
        for (index, site) in self.sites.iter().enumerate() {
            if inside_box(site.bounds, x, z, FOOTPRINT_PAD_M)
                && site_footprint_contains(self.footprint(site), point)
                && first.is_none_or(|first| self.precedes(index, first))
            {
                first = Some(index);
            }
        }
        first.map_or(NO_SITE, |index| index as u32)
    }

    /// The height the graded terrain holds the world point `(x, z)` at: the support height of
    /// [`Self::pad_at`]'s site, else the height of the first ramp holding it, sites in canonical
    /// order (`TERRAIN-78`); `None` where neither holds it. In any gather order, as
    /// [`Self::pad_at`]. `O(sites x corners + ramps x log rulings)`.
    pub(super) fn hold_at(&self, x: f64, z: f64) -> Option<f64> {
        self.hold_owner_at(x, z).map(|(_, height)| height)
    }

    /// [`Self::hold_at`] with the buffer index of the site whose pad or ramp holds the point
    /// (`TERRAIN-83`: a pad wall's top reads whose ground lies beside it). In any gather order.
    /// `O(sites x corners + ramps x log rulings)`.
    pub(super) fn hold_owner_at(&self, x: f64, z: f64) -> Option<(u32, f64)> {
        let site = self.pad_at(x, z);
        if site != NO_SITE {
            return Some((site, self.height(site)));
        }
        let mut first: Option<(usize, f64)> = None;
        for (index, site) in self.sites.iter().enumerate() {
            if site.ramps.0 == site.ramps.1
                || !inside_box(site.seam_bounds, x, z, RAMP_PAD_M)
                || first.is_some_and(|(first, _)| !self.precedes(index, first))
            {
                continue;
            }
            let pad = f64::from(site.height);
            let held = self.ramps[site.ramps.0 as usize..site.ramps.1 as usize]
                .iter()
                .find_map(|ramp| ramp_height(ramp, self.rulings_of(ramp), pad, x, z));
            if let Some(height) = held {
                first = Some((index, height));
            }
        }
        first.map(|(index, height)| (index as u32, height))
    }

    /// The highest any site of the buffer holds a point at (`TERRAIN-83` round W2c, the bound
    /// of a pad wall's top): a pad at its support height, a ramp at most at the higher of its
    /// pad's and its rulings' road edges (`ramp_height` runs between them). Negative infinity
    /// without sites. `O(sites + rulings)`.
    pub(super) fn hold_ceiling(&self) -> f64 {
        let pads = self.sites.iter().map(|site| f64::from(site.height));
        let ramps = self.rulings.iter().map(|ruling| ruling.height);
        pads.chain(ramps).fold(f64::NEG_INFINITY, f64::max)
    }

    /// The pad seams of the sites in canonical order whose boxes meet the closed rectangle
    /// `rect`, with their owners, into `out` (`TERRAIN-83`): each footprint side as
    /// [`Self::for_each_pad_seam`] gives it, then its ramps' first and last rulings, the held
    /// side on the seam's left. Needs a canonical gather. `O(corners + ramps)`.
    pub(super) fn pad_sides_in(
        &self,
        rect: [f64; 4],
        ring: &mut Vec<[f64; 2]>,
        out: &mut Vec<PadSide>,
    ) {
        out.clear();
        let meets = |seam: &Seam| {
            let b = seam.box_xz();
            b[0] <= rect[2] && rect[0] <= b[2] && b[1] <= rect[3] && rect[1] <= b[3]
        };
        for rank in 0..self.sites.len() {
            let (index, site) = (self.order[rank], *self.ranked(rank));
            let height = f64::from(site.height);
            if site.footprint.1 - site.footprint.0 < 3
                || !meets(&box_seam(site.seam_bounds, site.seam_heights))
            {
                continue;
            }
            self.side_region(&PadSide { seam: box_seam(site.bounds, (height, height)), site: index, ramp: None }, ring);
            let n = ring.len();
            for i in 0..n {
                let ([ax, az], [bx, bz]) = (ring[i], ring[(i + 1) % n]);
                let seam = Seam {
                    a: [ax, height, az],
                    b: [bx, height, bz],
                    kind: SeamKind::Pad,
                    retained: false,
                };
                if meets(&seam) {
                    out.push(PadSide { seam, site: index, ramp: None });
                }
            }
            for ramp in site.ramps.0..site.ramps.1 {
                let record = self.ramps[ramp as usize];
                visit_ramp_sides(&record, self.rulings_of(&record), height, |seam| {
                    if meets(&seam) {
                        out.push(PadSide { seam, site: index, ramp: Some(ramp) });
                    }
                });
            }
        }
    }

    /// The region a pad side bounds, counter-clockwise, into `out`: its site's footprint, or the
    /// ramp's outline (its pad points across, then its road points back) for a ramp's ruling.
    pub(super) fn side_region(&self, side: &PadSide, out: &mut Vec<[f64; 2]>) {
        out.clear();
        let corner = |p: &Vector2| [f64::from(p.x), f64::from(p.y)];
        match side.ramp {
            None => {
                let site = &self.sites[side.site as usize];
                out.extend(self.footprint(site).iter().map(corner));
            }
            Some(ramp) => {
                let rulings = self.rulings_of(&self.ramps[ramp as usize]);
                out.extend(rulings.iter().map(|ruling| corner(&ruling.source.pad)));
                out.extend(rulings.iter().rev().map(|ruling| corner(&ruling.source.road)));
            }
        }
        if signed_area(out) < 0.0 {
            out.reverse();
        }
    }

    /// The material of the first surface holding the world point `(x, z)` (closed), sites in
    /// canonical order and each site's surfaces in authored order; `None` for none. In any
    /// gather order: only the sites with a surface holding the point are compared.
    /// `O(surfaces x corners)`.
    pub(super) fn material_at(&mut self, x: f64, z: f64) -> Option<SiteSurfaceMaterial> {
        let mut first: Option<(usize, SiteSurfaceMaterial)> = None;
        for index in 0..self.sites.len() {
            let site = self.sites[index];
            for surface in site.surfaces.0..site.surfaces.1 {
                let record = self.surfaces[surface as usize];
                if inside_box(record.bounds, x, z, SURFACE_PAD_M) {
                    self.surface_ring(&record);
                    if ring_holds(&self.ring, &self.arcs, x, z) {
                        if first.is_none_or(|(first, _)| self.precedes(index, first)) {
                            first = Some((index, record.material));
                        }
                        break;
                    }
                }
            }
        }
        first.map(|(_, material)| material)
    }

    /// Rasterizes the `Pad` class over the lattice `xs` x `zs` (row-major by `z`) of a canonical
    /// gather: `pads[k]` is the buffer index ([`Self::height`]) of the first site in canonical
    /// order whose footprint holds point `k`, else [`NO_SITE`]. Pruned, each footprint's rows take the even-odd rule away from its sides
    /// ([`for_each_span_point`]) and the allocator's predicate within `SPAN_MARGIN_M` of them;
    /// unpruned, the predicate at every point. `O(points in the footprints + points near their
    /// sides x corners)`.
    pub(super) fn rasterize_pads(
        &mut self,
        xs: &[f64],
        zs: &[f64],
        prune: bool,
        pads: &mut Vec<u32>,
    ) {
        pads.clear();
        pads.resize(xs.len() * zs.len(), NO_SITE);
        for rank in 0..self.sites.len() {
            let (index, site) = (self.order[rank], *self.ranked(rank));
            if site.footprint.1 - site.footprint.0 < 3 {
                continue;
            }
            self.oriented_ring(site.footprint);
            let (ring, footprint) = (&self.ring, self.footprint(&site));
            for_each_span_point(xs, zs, (ring, &[]), FOOTPRINT_PAD_M, prune, |k, x, z, sure| {
                if pads[k] == NO_SITE
                    && (sure
                        || site_footprint_contains(footprint, Vector2::new(x as f32, z as f32)))
                {
                    pads[k] = index;
                }
            });
        }
        self.rasterize_ramps(xs, zs, pads);
    }

    // The ramp samples (`TERRAIN-78`) after the pads: each point no pad holds takes the first
    // ramp holding it in canonical order, its height kept in `ramp_heights` and its entry
    // `RAMP_BIT` with that index. Pruned and unpruned alike over each ramp's box, where the
    // predicate is exact. `O(points in the ramps' boxes x log rulings)`.
    fn rasterize_ramps(&mut self, xs: &[f64], zs: &[f64], pads: &mut [u32]) {
        let Self {
            sites,
            order,
            ramps,
            rulings: all_rulings,
            ramp_heights,
            ..
        } = self;
        ramp_heights.clear();
        let width = xs.len();
        for &index in order.iter() {
            let site = sites[index as usize];
            let pad = f64::from(site.height);
            for ramp in &ramps[site.ramps.0 as usize..site.ramps.1 as usize] {
                let rulings = &all_rulings[ramp.rulings.0 as usize..ramp.rulings.1 as usize];
                let b = ramp.bounds;
                let (i0, i1) = (
                    xs.partition_point(|&x| x < b[0] - RAMP_PAD_M),
                    xs.partition_point(|&x| x <= b[2] + RAMP_PAD_M),
                );
                let (j0, j1) = (
                    zs.partition_point(|&z| z < b[1] - RAMP_PAD_M),
                    zs.partition_point(|&z| z <= b[3] + RAMP_PAD_M),
                );
                for (j, &z) in zs.iter().enumerate().take(j1).skip(j0) {
                    for (i, &x) in xs.iter().enumerate().take(i1).skip(i0) {
                        let k = j * width + i;
                        if pads[k] != NO_SITE {
                            continue;
                        }
                        if let Some(height) = ramp_height(ramp, rulings, pad, x, z) {
                            pads[k] = RAMP_BIT | ramp_heights.len() as u32;
                            ramp_heights.push(height);
                        }
                    }
                }
            }
        }
    }

    /// Marks each cell of the grid (as [`super::coverage::mark_covered_cells`]) that a support
    /// footprint meets: its closed polygon, exactly, the allocator's predicate without the
    /// predicate's 1 mm tolerance (`docs/terrain.md` T32 (a)). The order of the sites does not
    /// matter. `O(C x corners)` for the `C` cells in the footprints' boxes.
    pub(super) fn mark_footprint_cells(&mut self, xs: &[f64], zs: &[f64], out: &mut [bool]) {
        for index in 0..self.sites.len() {
            let site = self.sites[index];
            if site.footprint.1 - site.footprint.0 < 3 {
                continue;
            }
            self.oriented_ring(site.footprint);
            super::coverage::mark_met_cells(xs, zs, &self.ring, out);
            // A ramp is held ground like the pad (`TERRAIN-78`): its pad points across, then its
            // road points back.
            for ramp in site.ramps.0..site.ramps.1 {
                let rulings = self.ramps[ramp as usize].rulings;
                let rulings = &self.rulings[rulings.0 as usize..rulings.1 as usize];
                let corner = |p: Vector2| [f64::from(p.x), f64::from(p.y)];
                self.ring.clear();
                self.ring
                    .extend(rulings.iter().map(|ruling| corner(ruling.source.pad)));
                self.ring
                    .extend(rulings.iter().rev().map(|ruling| corner(ruling.source.road)));
                if signed_area(&self.ring) < 0.0 {
                    self.ring.reverse();
                }
                super::coverage::mark_met_cells(xs, zs, &self.ring, out);
            }
        }
    }

    /// Rasterizes the material class over the lattice into `classes` (0 none, 1 asphalt,
    /// 2 concrete, 3 gravel, 4 a parking lot's asphalt), the first surface holding each point.
    /// `O(points in the boxes x corners)`.
    pub(super) fn rasterize_classes(
        &mut self,
        xs: &[f64],
        zs: &[f64],
        prune: bool,
        classes: &mut Vec<u8>,
    ) {
        classes.clear();
        classes.resize(xs.len() * zs.len(), 0);
        for rank in 0..self.sites.len() {
            let site = *self.ranked(rank);
            for surface in site.surfaces.0..site.surfaces.1 {
                let record = self.surfaces[surface as usize];
                self.surface_ring(&record);
                let (ring, arcs) = (&self.ring, &self.arcs);
                let class = material_class(record.material);
                let shape = (&ring[..], &arcs[..]);
                for_each_span_point(xs, zs, shape, SURFACE_PAD_M, prune, |k, x, z, sure| {
                    if classes[k] == 0 && (sure || ring_holds(ring, arcs, x, z)) {
                        classes[k] = class;
                    }
                });
            }
        }
    }

    /// The material edge piece every lattice point names: the nearest of those whose reach
    /// ([`NamingReach`]: `near`, and for a soft piece from a point on paving `soft`) holds the
    /// point, by the seams' total order (smaller distance, then the larger distance to the
    /// piece's line, then the smaller key). `nearest[k]` is its index in [`Self::edges`], else
    /// [`NO_SITE`]; `nearest` and `classes` hold the `xs` x `zs` points (any run of a lattice's
    /// rows, `TERRAIN-07-E`), each entry set to `(NO_SITE, inf)` first. Each point takes the
    /// pieces in index order, so a run of rows equals the same rows of the whole lattice.
    /// Pruned, each piece visits the points of each row its reach can hold; unpruned, every
    /// point. `O(points within the pieces' reaches)`.
    pub(super) fn nearest_edges(
        &self,
        (xs, zs): (&[f64], &[f64]),
        reach: NamingReach,
        classes: &[u8],
        prune: bool,
        nearest: &mut [(u32, f64)],
    ) {
        debug_assert_eq!(nearest.len(), xs.len() * zs.len(), "one entry per point");
        nearest.fill((NO_SITE, f64::INFINITY));
        let width = xs.len();
        for (index, edge) in self.edges.iter().enumerate() {
            let index = index as u32;
            let band = edge.reach(reach);
            let mut visit = |k: usize, x: f64, z: f64| {
                let (at, _) = edge.at(x, z);
                if at.distance >= if classes[k] == 0 { reach.near } else { band } {
                    return;
                }
                let (best, best_distance) = nearest[k];
                let nearer = best == NO_SITE
                    || at.distance < best_distance
                    || (at.distance == best_distance
                        && at.nearer_than(index, &self.edges[best as usize].at(x, z).0, best));
                if nearer {
                    nearest[k] = (index, at.distance);
                }
            };
            if !prune {
                for (j, &z) in zs.iter().enumerate() {
                    for (i, &x) in xs.iter().enumerate() {
                        visit(j * width + i, x, z);
                    }
                }
                continue;
            }
            let bounds = edge.bounds();
            let (z0, z1) = (
                bounds[1] - band - SURFACE_PAD_M,
                bounds[3] + band + SURFACE_PAD_M,
            );
            let (j0, j1) = (
                zs.partition_point(|&z| z < z0),
                zs.partition_point(|&z| z <= z1),
            );
            for (j, &z) in zs.iter().enumerate().take(j1).skip(j0) {
                // An arc's box is small; a straight piece may run slantwise over the tile.
                let span = if edge.radius == 0.0 {
                    band_span(&[edge.a[0], edge.a[1], edge.b[0], edge.b[1]], band, z)
                } else {
                    let grown = band + SURFACE_PAD_M;
                    Some((bounds[0] - grown, bounds[2] + grown))
                };
                let Some((x0, x1)) = span else {
                    continue;
                };
                let (i0, i1) = (
                    xs.partition_point(|&x| x < x0),
                    xs.partition_point(|&x| x <= x1),
                );
                for (i, &x) in xs.iter().enumerate().take(i1).skip(i0) {
                    visit(j * width + i, x, z);
                }
            }
        }
    }

    /// The sites' inputs for adoption, in canonical order: per site the footprint's corner count
    /// and bits, the support height's bits, the surface count (with `RAMP_BIT` where the site has
    /// ramps) and per surface its material, corner count and bits (and a drawn ring's radii and
    /// bare stretches, `surface_words`), then for a site with ramps
    /// their count and per ramp its facing's bits, ruling count and rulings' bits. Exact,
    /// compared as words.
    pub(super) fn inputs(&self, out: &mut Vec<u32>) {
        out.clear();
        let bits = |points: &[Vector2], out: &mut Vec<u32>| {
            out.push(points.len() as u32);
            out.extend(points.iter().flat_map(|p| [p.x.to_bits(), p.y.to_bits()]));
        };
        for rank in 0..self.sites.len() {
            let site = self.ranked(rank);
            bits(self.footprint(site), out);
            out.push(site.height.to_bits());
            let ramps = site.ramps.1 - site.ramps.0;
            out.push((site.surfaces.1 - site.surfaces.0) | if ramps > 0 { RAMP_BIT } else { 0 });
            for surface in &self.surfaces[site.surfaces.0 as usize..site.surfaces.1 as usize] {
                out.extend(self.content().surface_words(surface));
            }
            if ramps > 0 {
                out.push(ramps);
                out.extend(self.content().ramp_words(site));
            }
        }
    }
}

/// The class word of a material: 1 asphalt, 2 concrete, 3 gravel, 4 a parking lot's asphalt (0 is
/// no surface). At most 7, the texel's three bits.
pub(super) fn material_class(material: SiteSurfaceMaterial) -> u8 {
    match material {
        SiteSurfaceMaterial::Asphalt => 1,
        SiteSurfaceMaterial::Concrete => 2,
        SiteSurfaceMaterial::Gravel => 3,
        SiteSurfaceMaterial::LotAsphalt => 4,
    }
}

// What the content order of sites reads of a buffer.
struct Content<'a> {
    points: &'a [Vector2],
    surfaces: &'a [SurfaceRecord],
    radii: &'a [f32],
    runs: &'a [(u32, [f64; 4])],
    ramps: &'a [RampRecord],
    rulings: &'a [RulingRecord],
}

impl Content<'_> {
    // The content order of two sites: footprint corners, support height, surfaces (material and
    // corners), then ramps (facing and rulings), by bits. Total over content, so only identical
    // sites tie.
    fn compare(&self, a: &SiteRecord, b: &SiteRecord) -> Ordering {
        let points = self.points;
        let corners = |(start, end): (u32, u32)| {
            points[start as usize..end as usize]
                .iter()
                .flat_map(|p| [p.x.to_bits(), p.y.to_bits()])
        };
        let surface_list = |site: &SiteRecord| {
            self.surfaces[site.surfaces.0 as usize..site.surfaces.1 as usize]
                .iter()
                .flat_map(|surface| self.surface_words(surface))
        };
        (a.footprint.1 - a.footprint.0)
            .cmp(&(b.footprint.1 - b.footprint.0))
            .then_with(|| corners(a.footprint).cmp(corners(b.footprint)))
            .then_with(|| a.height.to_bits().cmp(&b.height.to_bits()))
            .then_with(|| surface_list(a).cmp(surface_list(b)))
            .then_with(|| (a.ramps.1 - a.ramps.0).cmp(&(b.ramps.1 - b.ramps.0)))
            .then_with(|| self.ramp_words(a).cmp(self.ramp_words(b)))
    }

    // A surface as words: its material (`RING_BIT` for a drawn ring), corner count and corners'
    // bits, then a ring's radii, its stretches' count and per stretch its side and four values.
    fn surface_words(&self, surface: &SurfaceRecord) -> impl Iterator<Item = u32> + '_ {
        let points = &self.points[surface.points.0 as usize..surface.points.1 as usize];
        let ring = surface.radii.map(|at| {
            let runs = &self.runs[surface.runs.0 as usize..surface.runs.1 as usize];
            (&self.radii[at as usize..][..points.len()], runs)
        });
        let class = u32::from(material_class(surface.material));
        [class | if ring.is_some() { RING_BIT } else { 0 }, points.len() as u32]
            .into_iter()
            .chain(points.iter().flat_map(|p| [p.x.to_bits(), p.y.to_bits()]))
            .chain(ring.into_iter().flat_map(|(radii, runs)| {
                let stretches = runs.iter().flat_map(|(side, run)| {
                    let halves = |v: f64| [v.to_bits() as u32, (v.to_bits() >> 32) as u32];
                    std::iter::once(*side).chain(run.iter().copied().flat_map(halves))
                });
                (radii.iter().map(|r| r.to_bits()))
                    .chain(std::iter::once(runs.len() as u32))
                    .chain(stretches)
            }))
    }

    // A site's ramps as words: per ramp its facing's bits, its ruling count (`EASED_BIT` for an
    // eased ramp) and per ruling the pad point's, road point's and height's bits.
    fn ramp_words(&self, site: &SiteRecord) -> impl Iterator<Item = u32> + '_ {
        self.ramps[site.ramps.0 as usize..site.ramps.1 as usize]
            .iter()
            .flat_map(move |ramp| {
                let rulings = &self.rulings[ramp.rulings.0 as usize..ramp.rulings.1 as usize];
                [
                    ramp.facing.x.to_bits(),
                    ramp.facing.y.to_bits(),
                    rulings.len() as u32 | if ramp.eased { EASED_BIT } else { 0 },
                ]
                .into_iter()
                .chain(rulings.iter().flat_map(|ruling| {
                    let RampRuling {
                        pad,
                        road,
                        road_height_m,
                    } = ruling.source;
                    [pad.x, pad.y, road.x, road.y, road_height_m].map(f32::to_bits)
                }))
            })
    }
}

// The ramp's height at the world point `(x, z)` (`TERRAIN-78`), `None` outside it: between the
// two rulings around the point's position across, its pad and road depths and the road edge's
// height are linear, and along its own line the height runs linearly from `pad` at the pad's
// depth to the road edge's at the road's, or for an eased ramp (`BUILD-05`) by
// [`eased_fraction`] of its depth. Closed at every side. `O(log rulings)`.
fn ramp_height(
    ramp: &RampRecord,
    rulings: &[RulingRecord],
    pad: f64,
    x: f64,
    z: f64,
) -> Option<f64> {
    if !inside_box(ramp.bounds, x, z, RAMP_PAD_M) {
        return None;
    }
    let (s, t) = (
        frame_s(ramp.frame, ramp.origin, [x, z]),
        frame_t(ramp.frame, ramp.origin, [x, z]),
    );
    let last = rulings.len() - 1;
    if !(s >= rulings[0].s && s <= rulings[last].s) {
        return None;
    }
    let i = rulings.partition_point(|ruling| ruling.s <= s).clamp(1, last) - 1;
    let (a, b) = (rulings[i], rulings[i + 1]);
    let u = if b.s > a.s { (s - a.s) / (b.s - a.s) } else { 0.0 };
    let lerp = |p: f64, q: f64| p + u * (q - p);
    let (pad_t, road_t) = (lerp(a.pad_t, b.pad_t), lerp(a.road_t, b.road_t));
    if !(t >= pad_t && t <= road_t) {
        return None;
    }
    let road = lerp(a.height, b.height);
    let v = if ramp.eased {
        eased_fraction(t - pad_t, road_t - pad_t)
    } else if road_t > pad_t {
        (t - pad_t) / (road_t - pad_t)
    } else {
        1.0
    };
    Some(pad + v * (road - pad))
}

// A ramp's two outer rulings as `Pad` seams, the ramp on their left: the first from the pad's
// edge (`height`) to the road's, the last back. An eased ramp's (`BUILD-05`) are polylines
// through its profile, [`EASE_SEGMENTS`] over each end's ease and one between, so the ground
// beside grades out of its edge. `O(1)` seams a ramp.
fn visit_ramp_sides(
    ramp: &RampRecord,
    rulings: &[RulingRecord],
    height: f64,
    mut visit: impl FnMut(Seam),
) {
    let point = |p: Vector2| [f64::from(p.x), f64::from(p.y)];
    let (first, last) = (rulings[0], rulings[rulings.len() - 1]);
    let seam = |a: [f64; 2], ha: f64, b: [f64; 2], hb: f64| Seam {
        a: [a[0], ha, a[1]],
        b: [b[0], hb, b[1]],
        kind: SeamKind::Pad,
        retained: false,
    };
    for (ruling, forward) in [(first, true), (last, false)] {
        let (pad, road) = (point(ruling.source.pad), point(ruling.source.road));
        let length = ruling.road_t - ruling.pad_t;
        if !ramp.eased || length <= 0.0 {
            visit(if forward {
                seam(pad, height, road, ruling.height)
            } else {
                seam(road, ruling.height, pad, height)
            });
            continue;
        }
        // The stations along the ruling from the pad: each end's ease in equal steps (the
        // eases never meet: each is at most a quarter of the ruling).
        let ease = ramp_ease_m(length);
        let step = ease / EASE_SEGMENTS as f64;
        let station = |k: usize| {
            if k <= EASE_SEGMENTS {
                k as f64 * step
            } else {
                length - ease + (k - EASE_SEGMENTS - 1) as f64 * step
            }
        };
        let at = |x: f64| {
            let u = x / length;
            let p = [pad[0] + u * (road[0] - pad[0]), pad[1] + u * (road[1] - pad[1])];
            (p, height + eased_fraction(x, length) * (ruling.height - height))
        };
        let count = 2 * EASE_SEGMENTS + 2;
        let (mut prev, mut prev_h) = if forward {
            (pad, height)
        } else {
            (road, ruling.height)
        };
        for k in 1..count {
            let (p, h) = if k == count - 1 {
                if forward {
                    (road, ruling.height)
                } else {
                    (pad, height)
                }
            } else {
                at(station(if forward { k } else { count - 1 - k }))
            };
            visit(seam(prev, prev_h, p, h));
            (prev, prev_h) = (p, h);
        }
    }
}

/// Whether the ramp of unit direction `facing` and `rulings` (by ascending position across,
/// [`SiteBuffer::push_ramp`]'s) holds the world point `(x, z)`: the graded terrain's own ramp
/// predicate (`TERRAIN-78`), in the same arithmetic, so a point it holds takes a ramp height (or
/// a pad's) there. For the allocator's held-ground tests (the terrain brush, `TERRAIN-74`).
/// `O(rulings)`, no allocation.
pub fn ramp_holds(facing: Vector2, rulings: &[RampRuling], x: f64, z: f64) -> bool {
    if rulings.len() < 2 {
        return false;
    }
    let (fx, fz) = (f64::from(facing.x), f64::from(facing.y));
    let frame = [fx, fz, -fz, fx];
    let origin = [f64::from(rulings[0].pad.x), f64::from(rulings[0].pad.y)];
    let corner = |p: Vector2| [f64::from(p.x), f64::from(p.y)];
    let bounds = rulings.iter().fold(EMPTY_BOUNDS, |bounds, ruling| {
        grow_bounds(grow_bounds(bounds, corner(ruling.pad)), corner(ruling.road))
    });
    if !inside_box(bounds, x, z, RAMP_PAD_M) {
        return false;
    }
    // A ruling's position across and its pad's and road's depths, as `push_ramp` records them.
    let record = |ruling: &RampRuling| {
        let pad = corner(ruling.pad);
        (
            frame_s(frame, origin, pad),
            frame_t(frame, origin, pad),
            frame_t(frame, origin, corner(ruling.road)),
        )
    };
    let (s, t) = (
        frame_s(frame, origin, [x, z]),
        frame_t(frame, origin, [x, z]),
    );
    let last = rulings.len() - 1;
    if !(s >= record(&rulings[0]).0 && s <= record(&rulings[last]).0) {
        return false;
    }
    // `ramp_height`'s partition point: the rulings lie by ascending `s`.
    let below = rulings.iter().take_while(|ruling| record(ruling).0 <= s).count();
    let i = below.clamp(1, last) - 1;
    let (a, b) = (record(&rulings[i]), record(&rulings[i + 1]));
    let u = if b.0 > a.0 { (s - a.0) / (b.0 - a.0) } else { 0.0 };
    let lerp = |p: f64, q: f64| p + u * (q - p);
    t >= lerp(a.1, b.1) && t <= lerp(a.2, b.2)
}

// A point's position across a ramp's frame, along its tangent from the origin.
fn frame_s(frame: [f64; 4], origin: [f64; 2], p: [f64; 2]) -> f64 {
    (p[0] - origin[0]) * frame[2] + (p[1] - origin[1]) * frame[3]
}

// A point's depth in a ramp's frame, along its facing direction from the origin.
fn frame_t(frame: [f64; 4], origin: [f64; 2], p: [f64; 2]) -> f64 {
    (p[0] - origin[0]) * frame[0] + (p[1] - origin[1]) * frame[1]
}

const EMPTY_BOUNDS: [f64; 4] = [
    f64::INFINITY,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
];

fn grow_bounds(b: [f64; 4], p: [f64; 2]) -> [f64; 4] {
    [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]
}

fn union_bounds(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

// Visits the lattice points of `xs` x `zs` (row-major by `z`, as `(k, x, z, sure)`) the
// polygon `ring` may hold, its box grown by `pad`: `sure` where the point lies inside by the
// even-odd rule along its row and farther than `SPAN_MARGIN_M` from every side, where the
// predicate the caller would test agrees; unsure (to be tested) within that margin of a side;
// outside points farther than it are skipped. A row within the margin of a corner's z visits
// every point of the box unsure, so every side a point there can be near crosses the row
// transversally, and a point is within the margin of a crossing side only if it is within
// `margin / |sin|` of the crossing in x. With curved sides `arcs` the ring is their chords', and a
// point in the box of an arc is unsure. Unpruned, every point is visited unsure.
// `O(points in the box)` with `O(crossings + arcs on the row)` per point.
fn for_each_span_point(
    xs: &[f64],
    zs: &[f64],
    (ring, arcs): (&[[f64; 2]], &[Arc]),
    pad: f64,
    prune: bool,
    mut visit: impl FnMut(usize, f64, f64, bool),
) {
    let width = xs.len();
    let area = ring.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[a, b, c, d], p| [a.min(p[0]), b.min(p[1]), c.max(p[0]), d.max(p[1])],
    );
    let area = arcs.iter().fold(area, |area, arc| union_bounds(area, arc.bounds()));
    if !prune {
        for (j, &z) in zs.iter().enumerate() {
            for (i, &x) in xs.iter().enumerate() {
                visit(j * width + i, x, z, false);
            }
        }
        return;
    }
    let pad = pad.max(SPAN_MARGIN_M);
    let (i0, i1) = (
        xs.partition_point(|&x| x < area[0] - pad),
        xs.partition_point(|&x| x <= area[2] + pad),
    );
    let (j0, j1) = (
        zs.partition_point(|&z| z < area[1] - pad),
        zs.partition_point(|&z| z <= area[3] + pad),
    );
    // Per crossing side: its x on the row and the x distance within which a point may lie within
    // the margin of it. At most a few per row for the footprints and surfaces of sites.
    let mut crossings = [(0.0f64, 0.0f64); 16];
    // The arcs' boxes on the row, as x ranges.
    let mut curved = [(0.0f64, 0.0f64); 16];
    let n = ring.len();
    for (j, &z) in zs.iter().enumerate().take(j1).skip(j0) {
        let risky = ring.iter().any(|p| (p[1] - z).abs() <= SPAN_MARGIN_M);
        let mut count = 0;
        let mut boxes = 0;
        for arc in arcs {
            let b = arc.bounds();
            if b[1] - pad <= z && z <= b[3] + pad {
                if boxes == curved.len() {
                    count = usize::MAX;
                    break;
                }
                curved[boxes] = (b[0] - pad, b[2] + pad);
                boxes += 1;
            }
        }
        if !risky && count == 0 {
            for e in 0..n {
                let (a, b) = (ring[e], ring[(e + 1) % n]);
                if (a[1] < z) != (b[1] < z) {
                    if count == crossings.len() {
                        count = usize::MAX;
                        break;
                    }
                    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
                    let x = a[0] + dx * ((z - a[1]) / dz);
                    crossings[count] = (x, SPAN_MARGIN_M * dx.hypot(dz) / dz.abs());
                    count += 1;
                }
            }
        }
        for (i, &x) in xs.iter().enumerate().take(i1).skip(i0) {
            let k = j * width + i;
            if risky || count == usize::MAX {
                visit(k, x, z, false);
                continue;
            }
            let near = crossings[..count]
                .iter()
                .any(|&(cx, margin)| (x - cx).abs() <= margin)
                || curved[..boxes].iter().any(|&(x0, x1)| x0 <= x && x <= x1);
            if near {
                visit(k, x, z, false);
                continue;
            }
            let left = crossings[..count].iter().filter(|&&(cx, _)| cx < x).count();
            if left % 2 == 1 {
                visit(k, x, z, true);
            }
        }
    }
}

// The x range of lattice row `z` within which a point can lie within `band` of the edge
// (`TERRAIN-07-C` round 3, T21): the row's chord through the edge's band, the capsule of the
// segment's discs at its ends and the strip between them. The capsule is convex, so its chord
// is the hull of the three parts' chords. Padded for rounding: every point the exact test
// `segment_at(..).distance < band` accepts lies inside, so the span only bounds the pairs
// visited. `None` where the row misses the band.
pub(super) fn band_span(edge: &[f64; 4], band: f64, z: f64) -> Option<(f64, f64)> {
    let [ax, az, bx, bz] = *edge;
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut hull = |a: f64, b: f64| {
        if a <= b {
            (lo, hi) = (lo.min(a), hi.max(b));
        }
    };
    // The discs at the ends.
    for (cx, cz) in [(ax, az), (bx, bz)] {
        let dz = z - cz;
        if dz.abs() <= band {
            let half = (band * band - dz * dz).sqrt();
            hull(cx - half, cx + half);
        }
    }
    // The strip: projection parameter in [0, 1] and distance to the line within the band, both
    // linear in x along the row.
    let (dx, dz) = (bx - ax, bz - az);
    let len2 = dx * dx + dz * dz;
    if len2 > 0.0 {
        let range = |offset: f64, slope: f64, low: f64, high: f64| {
            if slope == 0.0 {
                return (low..=high)
                    .contains(&offset)
                    .then_some((f64::NEG_INFINITY, f64::INFINITY));
            }
            let (p, q) = ((low - offset) / slope, (high - offset) / slope);
            Some((p.min(q), p.max(q)))
        };
        // `t (x) = ((x - ax) dx + (z - az) dz) / len2`, `cross (x) = dx (z - az) - dz (x - ax)`.
        let reach = band * len2.sqrt();
        let along = range((-ax * dx + (z - az) * dz) / len2, dx / len2, 0.0, 1.0);
        let across = range(dx * (z - az) + dz * ax, -dz, -reach, reach);
        if let (Some((a0, a1)), Some((c0, c1))) = (along, across) {
            hull(a0.max(c0), a1.min(c1));
        }
    }
    let pad = SURFACE_PAD_M + 1.0e-9 * (ax.abs().max(bx.abs()).max(band));
    (lo <= hi).then_some((lo - pad, hi + pad))
}

fn inside_box(area: [f64; 4], x: f64, z: f64, pad: f64) -> bool {
    x >= area[0] - pad && x <= area[2] + pad && z >= area[1] - pad && z <= area[3] + pad
}

fn bounds_of(points: &[Vector2]) -> [f64; 4] {
    points.iter().fold(EMPTY_BOUNDS, |bounds, p| {
        grow_bounds(bounds, [f64::from(p.x), f64::from(p.y)])
    })
}

// Twice the signed area in XZ, `sum(a.x b.z - b.x a.z)`: positive is the orientation the
// material partition keeps.
fn signed_area(ring: &[[f64; 2]]) -> f64 {
    (0..ring.len())
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

// `(b - a) x (p - a)` in XZ, the material partition's side test: exact in sign for corners and
// points representable in `f32` (each difference and product is exact in `f64`).
fn cross(a: [f64; 2], b: [f64; 2], x: f64, z: f64) -> f64 {
    (b[0] - a[0]) * (z - a[1]) - (b[1] - a[1]) * (x - a[0])
}

/// Whether the closed polygon `ring` holds the XZ point `(x, z)`: on a side counts as inside,
/// as the material partition keeps a point with `cross >= 0` in a region. Elsewhere the
/// crossing number of the ray towards `+x`, each crossing decided by the side's `cross` sign
/// alone (no division), so the test is exact wherever `cross` is. `O(corners)`.
pub(super) fn polygon_holds(ring: &[[f64; 2]], x: f64, z: f64) -> bool {
    let n = ring.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let side = cross(a, b, x, z);
        if side == 0.0
            && x >= a[0].min(b[0])
            && x <= a[0].max(b[0])
            && z >= a[1].min(b[1])
            && z <= a[1].max(b[1])
        {
            return true;
        }
        // A side crossing the ray's line (half-open in z), right of the point: for an upward
        // side the crossing lies at larger x exactly when the point is left of it.
        if (a[1] <= z) != (b[1] <= z) && ((b[1] > a[1]) == (side > 0.0)) {
            inside = !inside;
        }
    }
    inside
}

/// A seam whose XZ box is `bounds` (`[min_x, min_z, max_x, max_z]`) and whose height range is
/// `heights` (`(lowest, highest)`): from one corner of the box at the lowest height to the other
/// at the highest. The selection's tests read a seam's box and height range only, so this stands
/// for every seam lying in the box within that range (a changed site's pad seams, its ramps'
/// included), each of whose tests it passes too.
pub(super) fn box_seam(bounds: [f64; 4], heights: (f64, f64)) -> Seam {
    Seam {
        a: [bounds[0], heights.0, bounds[1]],
        b: [bounds[2], heights.1, bounds[3]],
        kind: SeamKind::Pad,
        retained: false,
    }
}

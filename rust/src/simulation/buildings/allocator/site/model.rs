// SPDX-License-Identifier: GPL-3.0-or-later

//! Building-site runtime data shared by derivation, queries, and terrain export.

use super::geometry::polygon_slice_bounds;
use crate::assets::SiteSurfaceMaterial;
use crate::simulation::terrain::graded::{RampRuling, SiteBuffer};
use godot::prelude::Vector2;

/// Runtime surface polygon authored inside a building site.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BuildingSiteSurfaceClient {
    /// Material class for the surface.
    pub(crate) material: SiteSurfaceMaterial,
    /// A drive or walk across a lawn setback (`BUILD-05`): outside the pad, on its own eased
    /// ramp ([`super::ramp::resolve_ramps`]).
    pub(crate) setback: bool,
    /// Editor-authored label used by diagnostics.
    pub(crate) name: String,
    /// World-space polygon vertices.
    pub(crate) vertices_world: Vec<Vector2>,
}

/// A site's walls, world `[x, z]`, each polygon clockwise ([`crate::assets::asset::walls::Walls::placed`]).
pub(crate) type SiteWalls = crate::assets::asset::walls::Walls<Vector2>;

/// Runtime client that owns the required flat building-site support surface.
#[derive(Clone, Debug)]
pub(crate) struct BuildingSiteClient {
    /// World-space flat support footprint corners.
    pub(crate) footprint_world: Vec<Vector2>,
    /// World-space lot reservation corners.
    pub(crate) lot_footprint_world: [Vector2; 4],
    /// Flat building/yard support height; edge paving outside the pad follows engineered ground.
    pub(crate) support_height_m: f32,
    /// Authored site surface polygons transformed into world space.
    pub(crate) surfaces: Vec<BuildingSiteSurfaceClient>,
    /// The asset's walls placed in the world (`BUILD-06`, the registry's
    /// [`crate::assets::AssetEntry::walls`]), one point pool: the mesh parts' plan boxes (what a
    /// yard plant and the paving's kerbs keep off) and, when a part declares a passage
    /// (`PARK-19`) or a footprint, the walls each vehicle class meets. `None` when the asset has
    /// no imported bounds.
    pub(crate) walls: Option<Box<SiteWalls>>,
    /// World-space yard planting areas, where a yard tree may stand nearer the house than a
    /// tree's usual room allows.
    pub(crate) planting_world: Vec<Vec<Vector2>>,
    /// Unit direction from the lot towards its street (the building's `facing_dir`): the
    /// direction of its ramps' rulings. Zero where the site has none to resolve.
    pub(crate) front_dir: Vector2,
    /// A corner asset's side street hand (`ZONE-15`, the asset's `corner_side`): its side-street
    /// strip's rulings run towards it ([`corner_side_dir`]). `None` for every other site. A byte,
    /// so the client keeps its size (the graded gather's layout, round R1c).
    pub(crate) corner_side: Option<crate::assets::CornerSide>,
    /// The ramps between the pad and the street (`TERRAIN-78`, `site/ramp.rs`): derived from the
    /// footprint, the lot and the roadbed's grounded outer chains, never saved. Empty until
    /// resolved; a site holds its previous ramps between a mutator and its publication.
    pub(crate) ramps: SiteRamps,
    /// A shop's or factory's yard (`docs/parcels.md` 21.36, round YD2, `site/paving.rs`): the
    /// surfaces its resolve appended after the recipe's and the level sides they pave. Derived
    /// from the land, the pad and the ground, never saved; none until resolved, held like the
    /// ramps between a mutator and its publication.
    pub(crate) yard: SiteYard,
}

/// What a site's yard resolve laid (`site/paving.rs`): the paved sides' bits
/// ([`super::paving::FRONT`] and the rest, [`super::paving::WHOLE`] for the whole land) and how
/// many surfaces it appended at the end of the client's surfaces. Two bytes, in the client's
/// padding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SiteYard {
    /// The paved sides' bits; 0 for none (the pad alone, or not resolved).
    pub(crate) sides: u8,
    /// The surfaces appended after the recipe's; 0 before the first resolve and for a site
    /// without a yard.
    pub(crate) surfaces: u8,
}

/// How many rulings a site's single ramp may have and still be held in the client itself
/// ([`SiteRamps`]): every ramp of the 30k city after thinning (round R1c).
const INLINE_RULINGS: usize = 4;

/// A site's ramps (`TERRAIN-78`), each stored once. The usual set, one ramp of at most
/// [`INLINE_RULINGS`] rulings (or none), lies in the client itself, so the graded queries'
/// per-frame site gather reads it without following the list's and the rulings' heap pointers
/// (`PERF-07`'s snapshot component, round R1c); any other set is a list on the heap. Built only
/// through `From<Vec<SiteRamp>>`, so a set has one form and equal sets compare equal.
#[derive(Clone, Debug)]
pub(crate) enum SiteRamps {
    // At most one ramp: `len` rulings of it, none for no ramp, and whether it is eased (a
    // setback ramp, `BUILD-05`). The rest of the array is unused.
    Inline {
        facing: Vector2,
        len: u8,
        eased: bool,
        rulings: [RampRuling; INLINE_RULINGS],
    },
    // Two ramps or more, or one with more rulings.
    Listed(Vec<SiteRamp>),
}

/// One of a site's ramps, borrowed from [`SiteRamps`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RampView<'a> {
    /// Unit direction of every ruling, from the pad towards the street.
    pub(crate) facing: Vector2,
    /// At least two rulings, by ascending position across `facing` ([`SiteRamp::rulings`]).
    pub(crate) rulings: &'a [RampRuling],
    /// Whether the ramp is eased ([`SiteRamp::eased`]).
    pub(crate) eased: bool,
}

const NO_RULING: RampRuling = RampRuling {
    pad: Vector2::ZERO,
    road: Vector2::ZERO,
    road_height_m: 0.0,
};

impl Default for SiteRamps {
    fn default() -> Self {
        Self::Inline {
            facing: Vector2::ZERO,
            len: 0,
            eased: false,
            rulings: [NO_RULING; INLINE_RULINGS],
        }
    }
}

impl SiteRamps {
    /// The set of the ramps `parts` (each one's facing, range into `rulings`, ranges of at
    /// least two rulings, and whether it is eased): inline for none or one of at most
    /// [`INLINE_RULINGS`] rulings, with no allocation; otherwise a list. `O(rulings)`.
    pub(crate) fn from_parts(parts: &[RampPart], rulings: &[RampRuling]) -> Self {
        match parts {
            [] => Self::default(),
            &[(facing, start, end, eased)] if end - start <= INLINE_RULINGS => {
                let mut inline = [NO_RULING; INLINE_RULINGS];
                inline[..end - start].copy_from_slice(&rulings[start..end]);
                Self::Inline {
                    facing,
                    len: (end - start) as u8,
                    eased,
                    rulings: inline,
                }
            }
            _ => Self::Listed(
                parts
                    .iter()
                    .map(|&(facing, start, end, eased)| SiteRamp {
                        facing,
                        rulings: rulings[start..end].to_vec(),
                        eased,
                    })
                    .collect(),
            ),
        }
    }
}

impl From<Vec<SiteRamp>> for SiteRamps {
    fn from(ramps: Vec<SiteRamp>) -> Self {
        match ramps.as_slice() {
            [] => Self::default(),
            [one] if one.rulings.len() <= INLINE_RULINGS => {
                let mut rulings = [NO_RULING; INLINE_RULINGS];
                rulings[..one.rulings.len()].copy_from_slice(&one.rulings);
                Self::Inline {
                    facing: one.facing,
                    len: one.rulings.len() as u8,
                    eased: one.eased,
                    rulings,
                }
            }
            _ => Self::Listed(ramps),
        }
    }
}

impl SiteRamps {
    /// The ramps in order. `O(1)` each, no allocation.
    pub(crate) fn iter(&self) -> impl Iterator<Item = RampView<'_>> {
        let (inline, listed) = match self {
            Self::Inline {
                facing,
                len,
                eased,
                rulings,
            } => (
                (*len > 0).then(|| RampView {
                    facing: *facing,
                    rulings: &rulings[..usize::from(*len)],
                    eased: *eased,
                }),
                &[][..],
            ),
            Self::Listed(ramps) => (None, ramps.as_slice()),
        };
        inline.into_iter().chain(listed.iter().map(|ramp| RampView {
            facing: ramp.facing,
            rulings: &ramp.rulings,
            eased: ramp.eased,
        }))
    }

    /// Adds the ramps to the last site of `out` ([`SiteBuffer::push_ramp`]), the inline one
    /// straight from the client. `O(rulings)`, no allocation once `out` is warm.
    #[inline]
    pub(crate) fn push_to(&self, out: &mut SiteBuffer) {
        match self {
            // No ramp has no rulings, which `push_ramp` skips.
            Self::Inline {
                facing,
                len,
                eased,
                rulings,
            } => out.push_ramp(*facing, &rulings[..usize::from(*len)], *eased),
            Self::Listed(ramps) => {
                for ramp in ramps {
                    out.push_ramp(ramp.facing, &ramp.rulings, ramp.eased);
                }
            }
        }
    }

    /// Whether the site has no ramp (tests).
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }
}

impl PartialEq for SiteRamps {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

/// One ramp piece of a site (`TERRAIN-78`): the straight surface from the pad's edge to the
/// road's outer edge, along rulings parallel to the lot's facing direction, ordered across it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SiteRamp {
    /// Unit direction of every ruling, from the pad towards the street.
    pub(crate) facing: Vector2,
    /// At least two rulings, by ascending position across `facing`: between two the pad's edge,
    /// the road's edge and its height are linear.
    pub(crate) rulings: Vec<RampRuling>,
    /// A setback ramp (`BUILD-05`): along each ruling its height follows the eased profile
    /// ([`crate::simulation::terrain::graded::eased_fraction`]), not a straight line.
    pub(crate) eased: bool,
}

/// One ramp of a set being built ([`SiteRamps::from_parts`]): its facing, the range of its
/// rulings and whether it is eased.
pub(crate) type RampPart = (Vector2, usize, usize, bool);

/// One side of a site change for the graded terrain's dirty tiles (`TERRAIN-07-C`): the site
/// before or after it, by the bounds of its lot, support footprint, surfaces and ramps
/// (`[min_x, min_z, max_x, max_z]`, the legacy outbox's box), its support height and its ramps'
/// road heights then. A placement records the new site, a removal the old one, a rebuild both.
/// A change that moves only a site's ramps (`TERRAIN-78`, analysis F4: a road change's ramp
/// resolve) bounds its ramps alone on each side, since its lot, pad and surfaces stand. Every
/// pad seam the change moves lies in the bounds within those heights and every material edge in
/// them, which is all the selection reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiteChange {
    /// XZ bounds of the lot, support footprint, surfaces and ramps; of the ramps alone for a
    /// ramp-only change.
    pub bounds: [f32; 4],
    /// Flat support height, metres.
    pub support_height_m: f32,
    /// Lowest and highest road height of the site's ramps (`TERRAIN-78`), metres; the support
    /// height twice without one.
    pub ramp_heights_m: [f32; 2],
}

impl SiteChange {
    /// The height range of the site's pad seams, its ramps' included, metres.
    pub fn seam_heights(&self) -> (f64, f64) {
        let [lo, hi] = self.ramp_heights_m.map(f64::from);
        let height = f64::from(self.support_height_m);
        (height.min(lo), height.max(hi))
    }
}

/// Minimal immutable building-site data needed by asynchronous terrain jobs.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BuildingSiteTerrainSnapshot {
    pub(super) sites: Vec<BuildingSiteTerrainClient>,
    // The allocator's largest lot radius when the snapshot was taken: the reach of its graded
    // terrain site queries (`TERRAIN-07-E`).
    pub(super) max_site_radius_m: f32,
}

/// One stable building-site footprint detached from the authoritative allocator.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct BuildingSiteTerrainClient {
    pub(super) building_idx: usize,
    // The lot centre the graded terrain's site test reads (`TERRAIN-07-E`).
    pub(super) lot_center: Vector2,
    pub(super) footprint_world: Vec<Vector2>,
    pub(super) support_height_m: f32,
    pub(super) surfaces: Vec<BuildingSiteSurfaceClient>,
    pub(super) ramps: SiteRamps,
    // What the ramps are resolved from besides the footprint (`TERRAIN-78`): the road tool's
    // preview resolves them against its pose's roadbed.
    pub(super) lot_footprint_world: [Vector2; 4],
    pub(super) front_dir: Vector2,
    pub(super) corner_side: Option<crate::assets::CornerSide>,
}

impl BuildingSiteTerrainClient {
    /// What the client's ramps are resolved from.
    pub(super) fn ramp_inputs(&self) -> super::ramp::RampInputs<'_> {
        super::ramp::RampInputs {
            footprint: &self.footprint_world,
            lot: &self.lot_footprint_world,
            front_dir: self.front_dir,
            side_dir: corner_side_dir(self.front_dir, self.corner_side),
            support_height_m: self.support_height_m,
            surfaces: &self.surfaces,
        }
    }
}

/// The unit direction from a corner asset's lot facing `front_dir` towards its side street on
/// `hand` (`ZONE-15`): the asset's +X for a +Z frontage on its right hand, as the walls' street
/// corner cut turns it. Zero without a hand or a facing direction.
pub(crate) fn corner_side_dir(
    front_dir: Vector2,
    hand: Option<crate::assets::CornerSide>,
) -> Vector2 {
    let Some(hand) = hand.filter(|_| front_dir.length_squared() > 1e-12) else {
        return Vector2::ZERO;
    };
    let front = front_dir.normalized();
    let right = Vector2::new(front.y, -front.x);
    match hand {
        crate::assets::CornerSide::Right => right,
        crate::assets::CornerSide::Left => -right,
    }
}

impl BuildingSiteClient {
    /// What the site's ramps are resolved from (`TERRAIN-78`).
    pub(crate) fn ramp_inputs(&self) -> super::ramp::RampInputs<'_> {
        super::ramp::RampInputs {
            footprint: &self.footprint_world,
            lot: &self.lot_footprint_world,
            front_dir: self.front_dir,
            side_dir: corner_side_dir(self.front_dir, self.corner_side),
            support_height_m: self.support_height_m,
            surfaces: &self.surfaces,
        }
    }

    /// XZ bounds of the footprint, surfaces and ramps.
    pub(crate) fn bounds(&self) -> (f32, f32, f32, f32) {
        site_surface_bounds(&self.footprint_world, &self.surfaces, &self.ramps)
    }

    /// Lowest and highest road height of the ramps; the support height twice without one.
    pub(crate) fn ramp_heights_m(&self) -> [f32; 2] {
        ramp_heights_m(&self.ramps, self.support_height_m)
    }

    pub(crate) fn lot_bounds(&self) -> (f32, f32, f32, f32) {
        polygon_slice_bounds(&self.lot_footprint_world)
    }

    pub(super) fn overlaps_bounds(&self, min_x: f32, min_z: f32, max_x: f32, max_z: f32) -> bool {
        let (site_min_x, site_min_z, site_max_x, site_max_z) = self.bounds();
        site_min_x <= max_x && site_max_x >= min_x && site_min_z <= max_z && site_max_z >= min_z
    }

    pub(crate) fn surface_debug_summary(&self) -> String {
        if self.surfaces.is_empty() {
            return "none".to_owned();
        }
        self.surfaces
            .iter()
            .map(|surface| {
                let material = match surface.material {
                    SiteSurfaceMaterial::Asphalt => "asphalt",
                    SiteSurfaceMaterial::Concrete => "concrete",
                };
                if surface.name.is_empty() {
                    material.to_owned()
                } else {
                    format!("{}:{}", material, surface.name)
                }
            })
            .collect::<Vec<_>>()
            .join(",")
    }
}

pub(super) fn site_surface_bounds(
    footprint: &[Vector2],
    surfaces: &[BuildingSiteSurfaceClient],
    ramps: &SiteRamps,
) -> (f32, f32, f32, f32) {
    let union = |bounds: (f32, f32, f32, f32), other: (f32, f32, f32, f32)| {
        (
            bounds.0.min(other.0),
            bounds.1.min(other.1),
            bounds.2.max(other.2),
            bounds.3.max(other.3),
        )
    };
    let bounds = surfaces
        .iter()
        .fold(polygon_slice_bounds(footprint), |bounds, surface| {
            union(bounds, polygon_slice_bounds(&surface.vertices_world))
        });
    ramps
        .iter()
        .flat_map(|ramp| ramp.rulings)
        .fold(bounds, |bounds, ruling| {
            union(bounds, polygon_slice_bounds(&[ruling.pad, ruling.road]))
        })
}

pub(super) fn ramp_heights_m(ramps: &SiteRamps, support_height_m: f32) -> [f32; 2] {
    ramps
        .iter()
        .flat_map(|ramp| ramp.rulings)
        .fold([support_height_m; 2], |[lo, hi], ruling| {
            [lo.min(ruling.road_height_m), hi.max(ruling.road_height_m)]
        })
}

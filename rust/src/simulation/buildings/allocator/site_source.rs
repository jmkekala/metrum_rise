// SPDX-License-Identifier: GPL-3.0-or-later

//! The site source (`PARCEL-13` round P13b, `docs/parcels.md` sections 21.2 and 21.11): the one
//! place the game takes a building's site from. A site is what stands around the building on its
//! land: the anchors (door, Driveways, places, loading bays), the paved surfaces, the walkers'
//! ways, the yard's hedge and planting, and the lot rectangle, all in asset-local metres. The
//! building itself (its model, walls and frontage) stays the asset's.
//!
//! Every reader of those parts reads a [`Site`]: a placed building's through
//! [`SiteSource::site_of`] (or [`super::BuildingAllocator::site_of`]), a building not yet placed
//! (a candidate, a placement's preview) through [`Site::authored`] on its asset and lot. Today
//! every site is its asset's own, borrowed: building one allocates and copies nothing. Each part
//! is a [`Cow`]. A house or a shop grown on a parcel (rounds P13c and P13e2) stands on a
//! generated site: its asset's expanded plot for the building's plot choice (a house's drive
//! side), made once at the asset's registration and borrowed too ([`Site::generated`]), its lot
//! the recipe rectangle.

use std::borrow::Cow;

use super::Building;
use crate::assets::asset::{YardHedge, YardPlanting};
use crate::assets::registry::AssetEntry;
use crate::assets::{Anchor, AnchorStreet, AssetRegistry, SiteSurface};
use crate::simulation::parcels::plot::PlotChoice;

/// A lot rectangle in asset-local metres `[x, z]`, by its two corners, `min` below `max` on both
/// axes (`docs/parcels.md` section 21.2). An authored site's lot is its cells centred on the
/// asset's origin; a generated one need not be centred.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LotRect {
    /// The corner with the smaller `x` and `z`.
    pub(crate) min: [f32; 2],
    /// The corner with the larger `x` and `z`.
    pub(crate) max: [f32; 2],
}

impl LotRect {
    /// The lot of `cells` (`[x, z]`) whole cells of `cell_m` metres centred on the origin, in the
    /// arithmetic every centred lot read used: the half side is `cells x cell_m x 0.5`. O(1).
    pub(crate) fn centred(cells: [u16; 2], cell_m: f32) -> Self {
        Self::from_half_size(cells.map(|c| f32::from(c) * cell_m * 0.5))
    }

    /// The lot of half sides `[hx, hz]` centred on the origin. O(1).
    pub(crate) fn from_half_size([hx, hz]: [f32; 2]) -> Self {
        Self {
            min: [-hx, -hz],
            max: [hx, hz],
        }
    }

    /// The side lengths `[x, z]`. Exact for a centred lot: `h - (-h)` is `2h`. O(1).
    pub(crate) fn size(self) -> [f32; 2] {
        [self.max[0] - self.min[0], self.max[1] - self.min[1]]
    }

    /// The centre `[x, z]`: the origin, exactly, for a centred lot. O(1).
    pub(crate) fn centre(self) -> [f32; 2] {
        [
            (self.min[0] + self.max[0]) * 0.5,
            (self.min[1] + self.max[1]) * 0.5,
        ]
    }

    /// The half side lengths `[x, z]`, about [`Self::centre`]. O(1).
    pub(crate) fn half_size(self) -> [f32; 2] {
        self.size().map(|s| s * 0.5)
    }

    /// How far the lot reaches from the origin along the unit direction `dir`: the largest
    /// projection of its corners. For a centred lot this is `|dir.x| hx + |dir.z| hz`, the
    /// frontage limit the site derivation measured before, bit for bit (`max(-a, a)` is `|a|`).
    /// O(1).
    pub(crate) fn reach(self, dir: [f32; 2]) -> f32 {
        (dir[0] * self.min[0]).max(dir[0] * self.max[0])
            + (dir[1] * self.min[1]).max(dir[1] * self.max[1])
    }

    /// `p` clamped into the lot. O(1).
    pub(crate) fn clamp(self, p: [f32; 2]) -> [f32; 2] {
        [
            p[0].clamp(self.min[0], self.max[0]),
            p[1].clamp(self.min[1], self.max[1]),
        ]
    }

    /// The lot shrunk by `inset` metres on every side. O(1).
    pub(crate) fn inset(self, inset: f32) -> Self {
        Self {
            min: [self.min[0] + inset, self.min[1] + inset],
            max: [self.max[0] - inset, self.max[1] - inset],
        }
    }

    /// The four corners counter-clockwise from `min` as a centred lot listed them: `(-x, -z)`,
    /// `(-x, +z)`, `(+x, +z)`, `(+x, -z)`. O(1).
    pub(crate) fn corners(self) -> [[f32; 2]; 4] {
        let ([x0, z0], [x1, z1]) = (self.min, self.max);
        [[x0, z0], [x0, z1], [x1, z1], [x1, z0]]
    }
}

/// One parking anchor's way to the door: its anchor index and its points, asset-local `[x, z]`,
/// the stop first and the door last.
pub(crate) type StopWay = (u32, Box<[[f32; 2]]>);

/// A building's site, in asset-local metres (`docs/parcels.md` section 21.2): every part a
/// reader takes from it. Borrowed from the asset for an authored site; each part may be owned
/// for a generated one, read the same way.
#[derive(Clone, Debug)]
pub(crate) struct Site<'a> {
    /// The asset the building is: the building's own parts (model, walls, frontage, level,
    /// corner side) stay the asset's.
    pub(crate) asset: &'a AssetEntry,
    /// The anchors: the main entrance, Driveways, parking places and loading bays.
    pub(crate) anchors: Cow<'a, [Anchor]>,
    /// The paved surfaces.
    pub(crate) surfaces: Cow<'a, [SiteSurface]>,
    /// The walkers' way from the main entrance to the street (`PARK-40`), door first; `None`
    /// where they walk the straight line.
    pub(crate) door_way: Option<Cow<'a, [[f32; 2]]>>,
    /// Each parking anchor's way to the door (`PARK-40` round W3), by anchor index, ascending.
    pub(crate) stop_ways: Cow<'a, [StopWay]>,
    /// The yard's hedge, if it has one.
    pub(crate) yard_hedge: Option<Cow<'a, YardHedge>>,
    /// The yard's planting areas.
    pub(crate) yard_planting: Cow<'a, [YardPlanting]>,
    // The lot: an authored site's whole cells `[x, z]` centred on the origin, or a generated
    // site's stated rectangle.
    lot: SiteLot,
}

// A site's lot (`docs/parcels.md` sections 21.2 and 21.12).
#[derive(Clone, Copy, Debug)]
enum SiteLot {
    // whole cells `[x, z]` centred on the asset's origin, scaled by the world's cell
    Cells([u16; 2]),
    // a generated plot's recipe rectangle, asset-local metres
    Stated(LotRect),
}

/// Where a lot's street line stands, asset-local (`docs/parcels.md` section 21.12): the lot's
/// centre, and its half sides across and along the street. What the readers that measure from
/// the lot's front centre take (the verge, the Driveways' frontage, the lot edges' walk).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LotFront {
    /// The lot's centre `[x, z]`: the origin, exactly, for an authored site.
    pub(crate) centre: [f32; 2],
    /// Half the lot's run along the street.
    pub(crate) half_width: f32,
    /// Half the lot's depth from the street.
    pub(crate) half_depth: f32,
}

/// A lot's front placed in the world ([`Site::world_front`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct WorldFront {
    /// The lot's centre.
    pub(crate) centre: godot::prelude::Vector2,
    /// The centre of its street line.
    pub(crate) front: godot::prelude::Vector2,
    /// Half its run along the street.
    pub(crate) half_width: f32,
    /// Half its depth.
    pub(crate) half_depth: f32,
}

impl WorldFront {
    /// The lot's front verges (`geometry::lot_front_gaps`) on `graph`, measured on this front.
    /// O(road points near the line).
    pub(crate) fn gaps(
        &self,
        graph: &crate::simulation::network::graph::RegionGraph,
        facing_dir: godot::prelude::Vector2,
    ) -> [f32; 3] {
        super::geometry::lot_front_gaps(
            graph,
            self.centre,
            facing_dir,
            self.half_width,
            self.half_depth,
        )
    }
}

impl LotFront {
    /// The world point of the lot's centre for a building at `center` whose asset-local axes
    /// are `basis` (`building_local_xz_basis`): `center` itself, bit for bit, for a centred lot.
    /// O(1).
    pub(crate) fn centre_world(
        &self,
        center: godot::prelude::Vector2,
        (basis_x, basis_z): (godot::prelude::Vector2, godot::prelude::Vector2),
    ) -> godot::prelude::Vector2 {
        if self.centre == [0.0, 0.0] {
            return center;
        }
        center + basis_x * self.centre[0] + basis_z * self.centre[1]
    }
}

impl<'a> Site<'a> {
    /// The authored site of `asset` on a lot of `lot_cells` (`[x, z]`) whole cells centred on its
    /// origin: its own parts, borrowed. For a building not yet placed (a candidate, a placement,
    /// a preview) the lot is the one it would take. O(1), no allocation, no copy.
    pub(crate) fn authored(asset: &'a AssetEntry, lot_cells: [u16; 2]) -> Self {
        let manifest = &asset.manifest;
        let building = manifest.building.as_ref();
        Self {
            asset,
            anchors: Cow::Borrowed(&manifest.anchors),
            surfaces: Cow::Borrowed(&manifest.site_surfaces),
            door_way: asset.door_way.as_deref().map(Cow::Borrowed),
            stop_ways: Cow::Borrowed(&asset.stop_ways),
            yard_hedge: building
                .and_then(|b| b.yard_hedge.as_ref())
                .map(Cow::Borrowed),
            yard_planting: Cow::Borrowed(building.map_or(&[][..], |b| &b.yard_planting)),
            lot: SiteLot::Cells(lot_cells),
        }
    }

    /// The generated site of `asset` for the layout `choice` names (`docs/parcels.md` sections
    /// 21.12 and 21.16; a house's drive side, a shop's 0): the expanded site made once at the
    /// asset's registration, borrowed, its lot the recipe rectangle; no hedge and no planting of
    /// the asset (the border's hedge is round P13d's). `None` when no recipe serves the asset's
    /// kind, the recipe refuses it, or it keeps no such choice. O(1), no allocation, no copy.
    pub(crate) fn generated(asset: &'a AssetEntry, choice: PlotChoice) -> Option<Self> {
        let plot = asset.plots.as_ref()?.as_ref().ok()?.site(choice)?;
        Some(Self {
            asset,
            anchors: Cow::Borrowed(&plot.anchors),
            surfaces: Cow::Borrowed(&plot.surfaces),
            door_way: plot.door_way.as_deref().map(Cow::Borrowed),
            stop_ways: Cow::Borrowed(&plot.stop_ways),
            yard_hedge: None,
            yard_planting: Cow::Borrowed(&[]),
            lot: SiteLot::Stated(LotRect {
                min: plot.lot[0],
                max: plot.lot[1],
            }),
        })
    }

    /// The site a building or a placement with the plot choice `choice` stands on: the
    /// generated site for `Some` choice (a building on a parcel of a land use with a recipe),
    /// else the authored one on `lot_cells`. A choice whose asset the recipe no longer serves
    /// falls back to the authored site; the load and the asset reload clear such a building
    /// (21.12). O(1), no allocation.
    pub(crate) fn of_placed(
        asset: &'a AssetEntry,
        choice: Option<PlotChoice>,
        lot_cells: [u16; 2],
    ) -> Self {
        choice
            .and_then(|choice| Self::generated(asset, choice))
            .unwrap_or_else(|| Self::authored(asset, lot_cells))
    }

    /// The lot's front in the world for a building at `center` facing its street along
    /// `facing_dir` ([`Site::lot_front`] placed): the lot's centre, its front centre (the
    /// centre moved `half_depth` along the facing) and the half sides. For an authored site the
    /// centre is `center` and the front `center + facing_dir * half_z`, bit for bit as the
    /// centred readers measured. O(1).
    pub(crate) fn world_front(
        &self,
        zone_cell_m: f32,
        center: godot::prelude::Vector2,
        facing_dir: godot::prelude::Vector2,
    ) -> WorldFront {
        let front = self.lot_front(zone_cell_m);
        let basis = super::entrance::building_local_xz_basis(
            facing_dir,
            self.asset.manifest.building_frontage_forward(),
        );
        let centre = front.centre_world(center, basis);
        WorldFront {
            centre,
            front: centre + facing_dir * front.half_depth,
            half_width: front.half_width,
            half_depth: front.half_depth,
        }
    }

    /// Whether the site is a generated plot's. O(1).
    pub(crate) fn is_generated(&self) -> bool {
        matches!(self.lot, SiteLot::Stated(_))
    }

    /// The lot's front frame ([`LotFront`]): for an authored site the centred lot read as
    /// fronting `+Z` (its `x` half along the street, its `z` half deep), bit for bit as every
    /// centred reader took it; for a generated site the stated rectangle, measured along the
    /// asset's frontage axis. O(1).
    pub(crate) fn lot_front(&self, zone_cell_m: f32) -> LotFront {
        let lot = self.lot(zone_cell_m);
        let [hx, hz] = lot.half_size();
        match self.lot {
            SiteLot::Cells(_) => LotFront {
                centre: [0.0, 0.0],
                half_width: hx,
                half_depth: hz,
            },
            SiteLot::Stated(_) => {
                let [fx, _, fz] = self.asset.manifest.building_frontage_forward();
                // a cardinal frontage (`PlotNeed`): the half along it is the depth
                let along_x = fx.abs() > fz.abs();
                let (half_width, half_depth) = if along_x { (hz, hx) } else { (hx, hz) };
                LotFront {
                    centre: lot.centre(),
                    half_width,
                    half_depth,
                }
            }
        }
    }

    /// The authored site of `asset` on its own cell lot (`lot_width_cells` x `lot_depth_cells`).
    /// O(1), no allocation.
    pub(crate) fn of_asset(asset: &'a AssetEntry) -> Self {
        let cells = asset
            .manifest
            .building
            .as_ref()
            .map_or([0, 0], |b| [b.lot_width_cells, b.lot_depth_cells]);
        Self::authored(asset, cells)
    }

    /// The lot rectangle in asset-local metres, the world's zoning cell being `zone_cell_m`
    /// metres. O(1).
    pub(crate) fn lot(&self, zone_cell_m: f32) -> LotRect {
        match self.lot {
            SiteLot::Cells(cells) => LotRect::centred(cells, zone_cell_m),
            SiteLot::Stated(lot) => lot,
        }
    }

    /// The main entrance: the one anchor that is an entrance named `main`; `None` with none or
    /// more than one. O(anchors).
    pub(crate) fn main_entrance(&self) -> Option<&Anchor> {
        super::main_entrance_anchor(&self.anchors)
    }

    /// The lot edge facing `street` (`ZONE-15`), asset-local: its outward unit normal and its
    /// distance from the lot's centre; what [`crate::assets::AssetManifest::street_edge`] gives
    /// for the asset's own lot. O(1).
    ///
    /// A generated site has one street, the front: its edge is the recipe rectangle's street
    /// line, at the rectangle's reach along the frontage from the asset's origin; no side
    /// street (corner assets grow on no parcel).
    pub(crate) fn street_edge(&self, street: AnchorStreet) -> Option<([f32; 2], f32)> {
        match (self.lot, street) {
            (SiteLot::Cells(_), _) => self.asset.manifest.street_edge(street),
            (SiteLot::Stated(lot), AnchorStreet::Front) => {
                let [x, _, z] = self.asset.manifest.building_frontage_forward();
                let front = [x.round(), z.round()];
                Some((front, lot.reach(front)))
            }
            (SiteLot::Stated(_), AnchorStreet::Side) => None,
        }
    }

    /// The street a Driveway `driveway` of this site lies on (`ZONE-15`): the front for every
    /// Driveway of a generated site. O(1).
    pub(crate) fn driveway_street(&self, driveway: &Anchor) -> AnchorStreet {
        match self.lot {
            SiteLot::Cells(_) => {
                crate::simulation::parking::driveway_street(&self.asset.manifest, driveway)
            }
            SiteLot::Stated(_) => AnchorStreet::Front,
        }
    }
}

/// Where the sites of placed buildings come from: the asset registry today. Copied freely; a
/// reader that borrows the buildings and the registry apart (a parallel rebuild) holds one of
/// these in place of the registry.
#[derive(Clone, Copy)]
pub(crate) struct SiteSource<'a> {
    registry: &'a AssetRegistry,
}

impl<'a> SiteSource<'a> {
    /// The source over `registry`. O(1).
    pub(crate) fn new(registry: &'a AssetRegistry) -> Self {
        Self { registry }
    }

    /// The lot rectangle of `building`'s site ([`Site::lot`]), or its whole cells centred on its
    /// origin when its asset is missing (such a building has no other site part). O(1).
    pub(crate) fn lot_of(self, building: &Building, zone_cell_m: f32) -> LotRect {
        self.site_of(building).map_or_else(
            || LotRect::centred([building.width_cells, building.depth_cells], zone_cell_m),
            |site| site.lot(zone_cell_m),
        )
    }

    /// The front verges of `building`'s lot where it stands on `graph`
    /// (`geometry::lot_front_gaps`), measured on its site's lot front ([`Site::world_front`]),
    /// or its whole cells' when its asset is missing. O(road points near the line).
    pub(crate) fn front_gaps_of(
        self,
        building: &Building,
        graph: &crate::simulation::network::graph::RegionGraph,
        zone_cell_m: f32,
    ) -> [f32; 3] {
        let center = godot::prelude::Vector2::new(building.center_x, building.center_y);
        match self.site_of(building) {
            Some(site) => site
                .world_front(zone_cell_m, center, building.facing_dir)
                .gaps(graph, building.facing_dir),
            None => {
                let [half_width, half_depth] = self.lot_of(building, zone_cell_m).half_size();
                super::geometry::lot_front_gaps(
                    graph,
                    center,
                    building.facing_dir,
                    half_width,
                    half_depth,
                )
            }
        }
    }

    /// The three points of `building`'s lot front [`Self::front_gaps_of`] measures its verges at
    /// (`geometry::lot_front_points`), for the test builds' premises of the attachment
    /// candidates (`PARCEL-65`). O(1).
    #[cfg(test)]
    pub(crate) fn front_points_of(
        self,
        building: &Building,
        zone_cell_m: f32,
    ) -> [godot::prelude::Vector2; 3] {
        let center = godot::prelude::Vector2::new(building.center_x, building.center_y);
        let facing = building.facing_dir;
        let (centre, [half_width, half_depth]) = match self.site_of(building) {
            Some(site) => {
                let front = site.world_front(zone_cell_m, center, facing);
                (front.centre, [front.half_width, front.half_depth])
            }
            None => (center, self.lot_of(building, zone_cell_m).half_size()),
        };
        super::geometry::lot_front_points(centre, facing, half_width, half_depth)
    }

    /// The site of `building`: its asset's own on its lot of `width_cells` x `depth_cells`;
    /// `None` when its asset is not registered. O(1) (one registry lookup), no allocation.
    ///
    /// A building on a built parcel that stands on a generated plot (its plot choice is set,
    /// `PARCEL-13` rounds P13c and P13e2) gets its asset's generated site for that choice,
    /// borrowed: still O(1) and no allocation.
    pub(crate) fn site_of(self, building: &Building) -> Option<Site<'a>> {
        let asset = self.registry.get(&building.asset_id)?;
        let choice = building
            .plot_choice
            .filter(|_| matches!(building.parcel_id.kind(), super::LandKind::Built(_)));
        Some(Site::of_placed(
            asset,
            choice,
            [building.width_cells, building.depth_cells],
        ))
    }
}

impl super::BuildingAllocator {
    /// The site source over this store's registry. O(1).
    pub(crate) fn sites(&self) -> SiteSource<'_> {
        SiteSource::new(&self.registry)
    }

    /// The site of the building at `index` ([`SiteSource::site_of`]); `None` for an index past
    /// the end or an unregistered asset. O(1), no allocation.
    pub(crate) fn site_of(&self, index: usize) -> Option<Site<'_>> {
        self.sites().site_of(self.buildings.get(index)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::sim::core::SimCore;
    use crate::simulation::core::config::WorldConfig;

    // Bar P13b-2: an authored site borrows every part from its asset, and its lot is the whole
    // cells rectangle every centred read made, bit for bit: the half sides, the sides, the
    // centre and the reach along a frontage, for each zoning cell size the tests use.
    #[test]
    fn an_authored_site_borrows_its_parts_and_states_its_cell_lot() {
        let mut core = SimCore::new(WorldConfig::new(256.0, 256.0, 40.0, 10.0));
        crate::nodes::sim::core::install_town_assets(&mut core);
        let registry = &core.allocator.registry;
        let mut buildings = 0;
        for id in registry.qualified_ids() {
            let entry = registry.get(id).unwrap();
            let Some(b) = entry.manifest.building.as_ref() else {
                continue;
            };
            buildings += 1;
            let site = Site::of_asset(entry);
            let same = |part: &Cow<'_, [Anchor]>| matches!(part, Cow::Borrowed(p) if std::ptr::eq(*p, &entry.manifest.anchors[..]));
            assert!(same(&site.anchors), "{id}");
            assert!(
                matches!(site.surfaces, Cow::Borrowed(p) if std::ptr::eq(p, &entry.manifest.site_surfaces[..]))
            );
            assert!(
                matches!(site.stop_ways, Cow::Borrowed(p) if std::ptr::eq(p, &entry.stop_ways[..]))
            );
            assert!(
                matches!(site.yard_planting, Cow::Borrowed(p) if std::ptr::eq(p, &b.yard_planting[..]))
            );
            assert!(
                site.door_way
                    .as_ref()
                    .is_none_or(|way| matches!(way, Cow::Borrowed(_)))
            );
            assert!(
                site.yard_hedge
                    .as_ref()
                    .is_none_or(|yard| matches!(yard, Cow::Borrowed(_)))
            );
            for cell_m in [8.0f32, 10.0, 16.0] {
                let lot = site.lot(cell_m);
                let [w, d] = [b.lot_width_cells, b.lot_depth_cells].map(|c| c as f32 * cell_m);
                let bits = |v: [f32; 2]| v.map(f32::to_bits);
                assert_eq!(bits(lot.half_size()), bits([w * 0.5, d * 0.5]), "{id}");
                assert_eq!(bits(lot.size()), bits([w, d]), "{id}");
                assert_eq!(lot.centre(), [0.0, 0.0]);
                for dir in [[0.0f32, 1.0], [1.0, 0.0], [0.0, -1.0], [-0.6, 0.8]] {
                    let reach = dir[0].abs() * (w * 0.5) + dir[1].abs() * (d * 0.5);
                    assert_eq!(lot.reach(dir).to_bits(), reach.to_bits(), "{id} {dir:?}");
                }
            }
        }
        assert!(buildings > 0);
    }
}

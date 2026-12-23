// SPDX-License-Identifier: GPL-3.0-or-later

//! The seven land uses and the profiles they map to, and the profile values that come from the
//! installed building assets (`PARCEL-07` part 1, `docs/parcels.md` section 5). [`LandUse`] is
//! the one land-use type of the parcel system: the paint stores its ids (section 2), the
//! profiles read its [`ProfileName`].
//!
//! [`profiles_from_assets`] is a pure function from the asset registry to the profiles: each
//! profile's building rectangle is the smallest plot need among the assets of its land uses, and
//! a box-split profile's grain is that need's area. It replaces nothing yet: the profiles in
//! force stay [`Profile::HOUSES`] and the others (the kernel's recorded hashes are pinned on
//! them), and only its tests and the asset tool's report call it.

use super::types::{Profile, SplitMethod};
use crate::assets::asset::{PlotNeed, ZoneClass};
use crate::assets::AssetRegistry;
use crate::simulation::buildings::allocator::{zone_class_to_zone_type, zone_type_to_zone_class};
use crate::simulation::zoning::{ZoneDensity, ZoneType};

/// One of the seven land uses (`docs/parcels.md` section 5): a zone type at a density, as an asset
/// declares them (`zone_type`, `density`) and as today's zoning names them. Listed in
/// [`LandUse::ALL`] order, residential first, low density first within a zone type. Industry has
/// one land use, at low density (`PARCEL-82`).
///
/// Each land use has a stable id, 1 to 7, in that order: the value the paint raster stores for it
/// (`docs/parcels.md` section 2), which a saved line holds, and the order a tie in a block's
/// count is broken in. The numbers must never change. Ids 8 and 9 (industrial medium and high
/// until `PARCEL-82`) are retired: never reused, and no land use decodes from them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum LandUse {
    /// Residential, low density: houses (strips).
    ResidentialLow = 1,
    /// Residential, medium density: row houses, cut as houses are (strips).
    ResidentialMedium = 2,
    /// Residential, high density: apartment blocks (box split).
    ResidentialHigh = 3,
    /// Commercial, low density: shops (box split).
    CommercialLow = 4,
    /// Commercial, medium density: city centre (box split).
    CommercialMedium = 5,
    /// Commercial, high density: city centre (box split).
    CommercialHigh = 6,
    /// Industrial (box split): the one industrial land use, its assets at low density; the
    /// player's "Industrial".
    IndustrialLow = 7,
}

impl LandUse {
    /// The seven, in the order of their ids.
    pub const ALL: [LandUse; 7] = [
        LandUse::ResidentialLow,
        LandUse::ResidentialMedium,
        LandUse::ResidentialHigh,
        LandUse::CommercialLow,
        LandUse::CommercialMedium,
        LandUse::CommercialHigh,
        LandUse::IndustrialLow,
    ];

    /// The land use's id, 1 to 7: its paint code and the order a tie is broken in.
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// The land use with id `id`, or `None` outside 1 to 7 (the retired 8 and 9 among them).
    pub fn from_id(id: u8) -> Option<LandUse> {
        LandUse::ALL.get(usize::from(id).wrapping_sub(1)).copied()
    }

    /// The zone type an asset of this land use declares.
    pub const fn zone(self) -> ZoneClass {
        match self {
            LandUse::ResidentialLow | LandUse::ResidentialMedium | LandUse::ResidentialHigh => {
                ZoneClass::Residential
            }
            LandUse::CommercialLow | LandUse::CommercialMedium | LandUse::CommercialHigh => {
                ZoneClass::Commercial
            }
            LandUse::IndustrialLow => ZoneClass::Industrial,
        }
    }

    /// The density of this land use; [`ZoneDensity::as_str`] is the key an asset declares.
    pub const fn density(self) -> ZoneDensity {
        match self {
            LandUse::ResidentialLow | LandUse::CommercialLow | LandUse::IndustrialLow => {
                ZoneDensity::Low
            }
            LandUse::ResidentialMedium | LandUse::CommercialMedium => ZoneDensity::Medium,
            LandUse::ResidentialHigh | LandUse::CommercialHigh => ZoneDensity::High,
        }
    }

    /// Today's zone type and density of the land use: what other systems read. The zone type is
    /// [`LandUse::zone`]'s, by the registry's own mapping.
    pub fn zoning(self) -> (ZoneType, ZoneDensity) {
        (zone_class_to_zone_type(self.zone()), self.density())
    }

    // The land use of a zone type and density, or `None` for the reserved zone types (office,
    // mixed) and the zone types and densities of no land use (industrial medium and high). `O(7)`.
    fn of_class(zone: ZoneClass, density: ZoneDensity) -> Option<LandUse> {
        LandUse::ALL
            .into_iter()
            .find(|use_| use_.zone() == zone && use_.density() == density)
    }

    /// The land use of an asset's zone type and density key, or `None` for the reserved zone
    /// types (office, mixed), industrial medium and high, and an unknown density.
    pub fn of(zone: ZoneClass, density: &str) -> Option<LandUse> {
        LandUse::of_class(zone, ZoneDensity::from_str_name(density)?)
    }

    /// The land use of today's zoning profile, or `None` for a zone type and density that is no
    /// land use (none, office, mixed; industrial medium and high).
    pub fn of_zoning(zone: ZoneType, density: ZoneDensity) -> Option<LandUse> {
        LandUse::of_class(zone_type_to_zone_class(zone)?, density)
    }

    /// The profile this land use is cut with: section 5's table. Residential low and medium
    /// share the houses' cut (the user, 2026-12-06); commercial medium and high share the city
    /// centre's; the one industrial land use is industry's. The one place a land use maps
    /// to a profile.
    pub const fn profile(self) -> ProfileName {
        match self {
            LandUse::ResidentialLow | LandUse::ResidentialMedium => ProfileName::Houses,
            LandUse::ResidentialHigh => ProfileName::ApartmentBlocks,
            LandUse::CommercialLow => ProfileName::Shops,
            LandUse::CommercialMedium | LandUse::CommercialHigh => ProfileName::CityCentre,
            LandUse::IndustrialLow => ProfileName::Industry,
        }
    }

    /// The values the land use is cut with today: its profile's values in force
    /// ([`ProfileName::in_force`]).
    pub const fn profile_in_force(self) -> Profile {
        self.profile().in_force()
    }

    /// The split method of the land use's profile.
    pub fn method(self) -> SplitMethod {
        self.profile_in_force().method
    }
}

/// The profiles of section 5.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProfileName {
    /// Houses and row houses: the strips.
    Houses,
    /// Apartment blocks: the strips, wider and for turns ([`Self::takes_turns`]).
    ApartmentBlocks,
    /// Shops: box split.
    Shops,
    /// City centre: box split.
    CityCentre,
    /// Industry: box split.
    Industry,
}

impl ProfileName {
    /// The five, in order.
    pub const ALL: [ProfileName; 5] = [
        ProfileName::Houses,
        ProfileName::ApartmentBlocks,
        ProfileName::Shops,
        ProfileName::CityCentre,
        ProfileName::Industry,
    ];

    /// The values in force (section 5): what the kernel cuts with and what its recorded hashes
    /// are pinned on.
    pub const fn in_force(self) -> Profile {
        match self {
            ProfileName::Houses => Profile::HOUSES,
            ProfileName::ApartmentBlocks => Profile::APARTMENTS,
            ProfileName::CityCentre => Profile::CITY,
            ProfileName::Shops => Profile::SHOPS,
            ProfileName::Industry => Profile::INDUSTRY,
        }
    }

    /// Whether every family of buildings gets its turn on the profile's land (`PARCEL-86`,
    /// `docs/parcels.md` section 20.34): growth weighs a building on two or three neighbouring
    /// parcels beside the buildings of one parcel, and the building takes a lot of them, a rest
    /// too narrow for a parcel going to the free parcel beside. Elsewhere a joined plot is asked
    /// only for a building no single parcel of the block takes, and the strips' is taken whole.
    pub const fn takes_turns(self) -> bool {
        matches!(self, ProfileName::ApartmentBlocks)
    }

    /// The land uses cut with this profile, in [`LandUse::ALL`] order.
    pub fn land_uses(self) -> impl Iterator<Item = LandUse> {
        LandUse::ALL.into_iter().filter(move |use_| use_.profile() == self)
    }

    /// The profile's name in reports.
    pub const fn name(self) -> &'static str {
        match self {
            ProfileName::Houses => "houses",
            ProfileName::ApartmentBlocks => "apartment blocks",
            ProfileName::Shops => "shops",
            ProfileName::CityCentre => "city centre",
            ProfileName::Industry => "industry",
        }
    }
}

/// The asset whose need set a profile's building rectangle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmallestNeed {
    /// The asset's qualified id, `pack:asset`.
    pub asset: String,
    /// Its plot need.
    pub need: PlotNeed,
}

/// A profile with the values section 5 says come from the assets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetProfile {
    /// Which profile.
    pub name: ProfileName,
    /// The values: those in force, with the building rectangle `W x D` taken from the smallest
    /// need among the profile's assets and, for the box split, the grain `Amax` set to that
    /// need's area. The strips keep their widths, depth and re-cut limit. Without an asset the
    /// values in force stand (a placeholder).
    pub profile: Profile,
    /// The asset that set the rectangle; `None` for a placeholder.
    pub smallest: Option<SmallestNeed>,
    /// How many zoned assets of the profile's land uses have a need.
    pub assets: u32,
}

/// The profiles of section 5 with the values that come from the assets of `registry`, in
/// [`ProfileName::ALL`] order.
///
/// The rule: a profile's assets are the zoned building assets of every land use mapped to it
/// ([`LandUse::profile`]). Its building rectangle is the smallest of their needs
/// ([`crate::assets::AssetEntry::plot_need`]), smallest by area, then by width, then by depth,
/// then by qualified id, so that no order of registration changes it: a parcel the rectangle
/// fits in holds at least that asset. The grain of a box-split profile is that need's area (the
/// grain of a land use is the need of its smallest building); the strips keep their re-cut
/// limit. A profile without such an asset keeps its values in force.
///
/// Pure and in integers. `O(a)` for the `a` zoned building assets, by the registry's sorted
/// lists per zone type and density.
pub fn profiles_from_assets(registry: &AssetRegistry) -> [AssetProfile; 5] {
    ProfileName::ALL.map(|name| {
        let mut assets = 0;
        let mut smallest: Option<(i64, i64, i64, &str, PlotNeed)> = None;
        for use_ in name.land_uses() {
            for id in registry.buildings_for_zone_density(use_.zone(), use_.density().as_str()) {
                let Some(need) = registry.get(id).and_then(|entry| entry.plot_need()) else {
                    continue;
                };
                assets += 1;
                let rank = (need.area(), need.width, need.depth, id.as_str(), need);
                if smallest
                    .as_ref()
                    .is_none_or(|s| (rank.0, rank.1, rank.2, rank.3) < (s.0, s.1, s.2, s.3))
                {
                    smallest = Some(rank);
                }
            }
        }
        let mut profile = name.in_force();
        if let Some((area, width, depth, _, _)) = smallest {
            profile.rect_width = width;
            profile.rect_depth = depth;
            if profile.method == SplitMethod::BoxSplit {
                profile.greatest_area = area;
            }
        }
        AssetProfile {
            name,
            profile,
            smallest: smallest.map(|(_, _, _, asset, need)| SmallestNeed {
                asset: asset.to_owned(),
                need,
            }),
            assets,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::AssetManifest;

    // A zoned building of `zone` and `density` on a lot of `w` x `d` cells facing +Z.
    fn asset(id: &str, zone: &str, density: &str, w: u16, d: u16) -> AssetManifest {
        let capacity = if zone == "residential" {
            "household_capacity = 2"
        } else {
            "worker_capacity = 4"
        };
        format!(
            r#"
asset_id = "{id}"
display_name = "Test"

[[anchors]]
type = "entrance"
name = "main"
position = [0.0, 0.0, 0.0]
forward = [0.0, 0.0, 1.0]

[building]
placement_mode = "zoned_private"
zone_type = "{zone}"
density = "{density}"
lot_width_cells = {w}
lot_depth_cells = {d}
{capacity}

[[mesh_parts]]
name = "main"

[[mesh_parts.lods]]
file = "lod0.glb"
distance_min_m = 0.0
"#
        )
        .parse()
        .expect("a valid test manifest")
    }

    fn registry(order: &[usize]) -> AssetRegistry {
        let assets = [
            ("building.house_a", "residential", "low", 2, 3),
            ("building.house_b", "residential", "low", 2, 2),
            ("building.row", "residential", "medium", 4, 3),
            ("building.kiosk", "commercial", "low", 1, 1),
            ("building.shop", "commercial", "low", 2, 2),
            ("building.factory_a", "industrial", "low", 6, 4),
            ("building.factory_b", "industrial", "low", 5, 4),
            // equal area to factory_b, wider: loses the tie on width
            ("building.factory_c", "industrial", "low", 10, 2),
        ];
        let mut registry = AssetRegistry::new();
        for &i in order {
            let (id, zone, density, w, d) = assets[i];
            registry.register("t", asset(id, zone, density, w, d), String::new());
        }
        registry
    }

    #[test]
    fn the_seven_land_uses_map_to_the_tables_methods_and_profiles() {
        let method = |use_: LandUse| use_.profile().in_force().method;
        for use_ in LandUse::ALL {
            assert_eq!(LandUse::of(use_.zone(), use_.density().as_str()), Some(use_));
            let strips = use_.zone() == ZoneClass::Residential;
            let expected = if strips { SplitMethod::Strips } else { SplitMethod::BoxSplit };
            assert_eq!(method(use_), expected, "{use_:?}");
        }
        assert_eq!(LandUse::of(ZoneClass::Office, "low"), None);
        assert_eq!(LandUse::of(ZoneClass::Residential, "dense"), None);
        assert_eq!(LandUse::ResidentialMedium.profile(), ProfileName::Houses);
        assert_eq!(LandUse::CommercialHigh.profile(), ProfileName::CityCentre);
        assert_eq!(LandUse::IndustrialLow.profile(), ProfileName::Industry);
        assert_eq!(LandUse::of(ZoneClass::Industrial, "medium"), None);
        assert_eq!(LandUse::of(ZoneClass::Industrial, "high"), None);
        let all: Vec<LandUse> = ProfileName::ALL.iter().flat_map(|p| p.land_uses()).collect();
        assert_eq!(all.len(), 7, "each land use has one profile");
    }

    #[test]
    fn the_seven_land_uses_are_todays_profiles_in_order() {
        let mut id = 0;
        for zone in [
            ZoneType::Residential,
            ZoneType::Commercial,
            ZoneType::Industrial,
        ] {
            for density in [ZoneDensity::Low, ZoneDensity::Medium, ZoneDensity::High] {
                if zone == ZoneType::Industrial && density != ZoneDensity::Low {
                    // `PARCEL-82`: industrial medium and high are no land use
                    assert_eq!(LandUse::of_zoning(zone, density), None);
                    continue;
                }
                id += 1;
                let u = LandUse::of_zoning(zone, density).unwrap();
                assert_eq!(u.id(), id);
                assert_eq!(u.zoning(), (zone, density));
                assert_eq!(LandUse::from_id(id), Some(u));
            }
        }
        assert_eq!(LandUse::from_id(0), None);
        // the retired ids of industrial medium and high (`PARCEL-82`) decode to nothing
        assert_eq!(LandUse::from_id(8), None);
        assert_eq!(LandUse::from_id(9), None);
        assert_eq!(LandUse::from_id(10), None);
        assert_eq!(LandUse::of_zoning(ZoneType::Office, ZoneDensity::Low), None);
        // residential low and medium share the houses' cut (the user, 2026-12-06)
        assert_eq!(LandUse::ResidentialMedium.profile_in_force(), Profile::HOUSES);
        // residential high has its own rows (`PARCEL-86`), commercial medium and high the city's
        assert_eq!(LandUse::ResidentialHigh.profile_in_force(), Profile::APARTMENTS);
        assert_eq!(LandUse::CommercialMedium.profile_in_force(), Profile::CITY);
        assert_eq!(LandUse::CommercialHigh.profile_in_force(), Profile::CITY);
        assert_eq!(ProfileName::ALL.map(ProfileName::takes_turns), [false, true, false, false, false]);
        assert_eq!(LandUse::CommercialLow.profile_in_force(), Profile::SHOPS);
        assert_eq!(LandUse::IndustrialLow.method(), SplitMethod::BoxSplit);
    }

    #[test]
    fn a_profiles_rectangle_is_its_smallest_need_and_the_grain_its_area() {
        let profiles = registry_profiles(&[0, 1, 2, 3, 4, 5, 6, 7]);
        let [houses, apartments, shops, centre, industry] = &profiles;
        // houses: the 2 x 2 lot; the strips keep their widths, depth and re-cut limit
        assert_eq!(houses.assets, 3);
        assert_eq!(houses.smallest.as_ref().unwrap().asset, "t:building.house_b");
        let expected = Profile {
            rect_width: 20_000,
            rect_depth: 20_000,
            ..Profile::HOUSES
        };
        assert_eq!(houses.profile, expected);
        // shops: the kiosk sets both the rectangle and the grain
        assert_eq!(shops.profile.rect_width, 10_000);
        assert_eq!(shops.profile.rect_depth, 10_000);
        assert_eq!(shops.profile.greatest_area, 100_000_000);
        assert_eq!(shops.profile.id, Profile::SHOPS.id);
        // industry: 50 x 40 m and 100 x 20 m have one area; the narrower wins
        assert_eq!(industry.assets, 3);
        assert_eq!(industry.smallest.as_ref().unwrap().asset, "t:building.factory_b");
        assert_eq!(
            (industry.profile.rect_width, industry.profile.rect_depth),
            (50_000, 40_000)
        );
        assert_eq!(industry.profile.greatest_area, 2_000_000_000);
        // no asset: the values in force stand
        for (of, values) in [(apartments, Profile::APARTMENTS), (centre, Profile::CITY)] {
            assert_eq!(of.smallest, None);
            assert_eq!(of.assets, 0);
            assert_eq!(of.profile, values);
        }
    }

    // `registry` taking an order of registration.
    fn registry_profiles(order: &[usize]) -> [AssetProfile; 5] {
        profiles_from_assets(&registry(order))
    }

    #[test]
    fn the_profiles_do_not_depend_on_the_order_assets_are_read_in() {
        let forward = registry_profiles(&[0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(forward, registry_profiles(&[7, 6, 5, 4, 3, 2, 1, 0]));
        assert_eq!(forward, registry_profiles(&[3, 7, 1, 5, 0, 6, 2, 4]));
    }

    #[test]
    fn an_empty_registry_leaves_every_profile_in_force() {
        for p in profiles_from_assets(&AssetRegistry::new()) {
            assert_eq!(p.profile, p.name.in_force());
            assert_eq!((p.smallest, p.assets), (None, 0));
        }
        // the values in force are the kernel's pinned ones
        assert_eq!(ProfileName::Houses.in_force(), Profile::HOUSES);
        assert_eq!(ProfileName::Industry.in_force(), Profile::INDUSTRY);
    }
}

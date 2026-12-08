// SPDX-License-Identifier: GPL-3.0-or-later

//! The recipes of generated plots in the running game (`PARCEL-13` round P13e2,
//! `docs/parcels.md` sections 21.2 and 21.16): the one table of which land use takes which
//! recipe, and an asset's plots, made once at its registration for the recipe its kind takes.
//!
//! A building grown on a parcel of a land use with a recipe stands on its asset's generated plot
//! and keeps one byte of it ([`PlotChoice`]: a house's drive side; 0 for a recipe that chooses
//! nothing); every other building keeps its authored site. A recipe is one row of [`RECIPES`],
//! one variant of [`Recipe`] and [`AssetPlots`], and its plots type (`HousePlot`, `ShopPlot`,
//! `IndustryPlot`, round P13g2):
//! growth, the site source, the save and the rebuild paths read the plots through
//! [`AssetPlots`] alone.

use super::industry::{IndustryPlot, IndustryRefusal};
use super::shops::{ShopPlot, ShopRefusal};
use super::{DriveSide, HousePlot, PlotSite, Refusal};
use crate::assets::AssetEntry;
use crate::assets::asset::{PlacementMode, PlotNeed};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::place::{PlacedSite, Plot};
use crate::simulation::parcels::rect::RectScratch;

/// A recipe of generated plots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Recipe {
    /// The house recipe (21.3): residential low.
    House,
    /// The shop recipe (21.4): commercial low.
    Shop,
    /// The industry recipe (21.4): the three industrial densities, cut alike (section 5).
    Industry,
}

/// The land uses with a recipe, and the recipe each takes: the one place this is said. A land
/// use not listed keeps its assets' authored sites (18.1).
pub const RECIPES: [(LandUse, Recipe); 5] = [
    (LandUse::ResidentialLow, Recipe::House),
    (LandUse::CommercialLow, Recipe::Shop),
    (LandUse::IndustrialLow, Recipe::Industry),
    (LandUse::IndustrialMedium, Recipe::Industry),
    (LandUse::IndustrialHigh, Recipe::Industry),
];

impl Recipe {
    /// The recipe of `land_use`'s buildings, or `None` for a land use without one. O(rows).
    pub fn of_land_use(land_use: LandUse) -> Option<Recipe> {
        (RECIPES.iter())
            .find(|(use_, _)| *use_ == land_use)
            .map(|&(_, recipe)| recipe)
    }

    /// The recipe that serves `entry`'s kind: a zoned building (`ZonedPrivate`) whose zone type
    /// and density (none read as low) are a land use with a recipe. O(rows).
    pub fn serving(entry: &AssetEntry) -> Option<Recipe> {
        let building = entry.manifest.building.as_ref()?;
        if building.placement_mode != PlacementMode::ZonedPrivate {
            return None;
        }
        let land_use = LandUse::of(building.zone_type?, building.density_key().unwrap_or("low"))?;
        Recipe::of_land_use(land_use)
    }
}

/// The one byte a building on a generated plot keeps of its layout (21.3 and 21.4, "Saved"),
/// beside its built parcel's rectangle: a house's drive side ([`DriveSide::byte`]); 0 for a
/// shop or a factory, whose layouts choose nothing. Saved in the built parcel's site and in the census copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlotChoice(u8);

impl PlotChoice {
    /// The choice of a recipe that chooses nothing.
    pub const NONE: PlotChoice = PlotChoice(0);

    /// A house's drive side.
    pub fn side(side: DriveSide) -> PlotChoice {
        PlotChoice(side.byte())
    }

    /// The saved byte.
    pub fn byte(self) -> u8 {
        self.0
    }

    /// The choice of a saved byte; `None` for a byte no recipe keeps (over 1). Whether the
    /// asset's recipe takes it is [`AssetPlots::layout_need`]'s answer.
    pub fn from_byte(byte: u8) -> Option<PlotChoice> {
        (byte <= 1).then_some(PlotChoice(byte))
    }

    /// The drive side this byte names. O(1).
    pub fn drive_side(self) -> Option<DriveSide> {
        DriveSide::from_byte(self.0)
    }
}

/// Why a recipe refuses an asset, by recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlotRefusal {
    /// The house recipe's refusal.
    House(Refusal),
    /// The shop recipe's refusal.
    Shop(ShopRefusal),
    /// The industry recipe's refusal.
    Industry(IndustryRefusal),
}

impl PlotRefusal {
    /// The refusal in plain words, as `metrum-game query lots` gives it.
    pub fn words(self) -> &'static str {
        match self {
            PlotRefusal::House(refusal) => refusal.words(),
            PlotRefusal::Shop(refusal) => refusal.words(),
            PlotRefusal::Industry(refusal) => refusal.words(),
        }
    }
}

/// What makes two assets' plots place alike on one plot of land: growth's scan tries each
/// distinct key once a parcel. A house's: both layouts' needs and its door's face (the rectangle,
/// the drive side and the pose follow from them); a shop's or a factory's: its layout's need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlotsKey {
    /// A house's two layouts' needs, by [`DriveSide`], and its door's face.
    House([PlotNeed; 2], super::DoorFace),
    /// A shop's need.
    Shop(PlotNeed),
    /// A factory's need.
    Industry(PlotNeed),
}

/// An asset's generated plots for the recipe its kind takes, made once at its registration (an
/// asset reload registers again) and borrowed by every building on one: no reader expands a
/// layout.
#[derive(Clone, Debug)]
pub enum AssetPlots {
    /// A house's plots.
    House(HousePlot),
    /// A shop's plot.
    Shop(ShopPlot),
    /// A factory's plot.
    Industry(IndustryPlot),
}

impl AssetPlots {
    /// The plots of `entry` for the recipe its kind takes ([`Recipe::serving`]), or why the
    /// recipe refuses it (it then grows on no parcel of that land use); `None` for an asset no
    /// recipe serves. A shop's and a factory's places are its economy profile's workers in the
    /// shipped catalog (`BuildingAllocator::worker_capacity_of`, the catalog the game runs). Once
    /// per asset: `O(parts + wall points + places)`; allocates the sites.
    pub fn read(entry: &AssetEntry) -> Option<Result<Box<AssetPlots>, PlotRefusal>> {
        let workers = || {
            let catalog =
                crate::simulation::economy::definitions::load_runtime_economy_catalog().ok();
            catalog
                .and_then(|catalog| {
                    crate::simulation::buildings::allocator::BuildingAllocator::worker_capacity_of(
                        Some(entry),
                        &catalog,
                    )
                })
                .unwrap_or(0)
        };
        let plots = match Recipe::serving(entry)? {
            Recipe::House => HousePlot::read(entry)
                .map(AssetPlots::House)
                .map_err(PlotRefusal::House),
            Recipe::Shop => ShopPlot::read(entry, workers())
                .map(AssetPlots::Shop)
                .map_err(PlotRefusal::Shop),
            Recipe::Industry => IndustryPlot::read(entry, workers())
                .map(AssetPlots::Industry)
                .map_err(PlotRefusal::Industry),
        };
        Some(plots.map(Box::new))
    }

    /// The recipe of these plots. O(1).
    pub fn recipe(&self) -> Recipe {
        match self {
            AssetPlots::House(_) => Recipe::House,
            AssetPlots::Shop(_) => Recipe::Shop,
            AssetPlots::Industry(_) => Recipe::Industry,
        }
    }

    /// Growth's need: `R`'s size `W x D` (a house's right drive's; both sides' rectangles are
    /// the same size). What the fit test, the joined plots' request and a queued spawn's land
    /// read; the pose is the chosen layout's ([`Self::layout_need`]). O(1).
    pub fn need(&self) -> PlotNeed {
        match self {
            AssetPlots::House(house) => house.need(),
            AssetPlots::Shop(shop) => shop.need(),
            AssetPlots::Industry(factory) => factory.need(),
        }
    }

    /// The need the layout of `choice` stands by: the pose of the asset on `R` is
    /// `SavedSite::pose` with it. `None` for a byte the recipe does not keep (a shop's and a
    /// factory's is 0).
    /// O(1).
    pub fn layout_need(&self, choice: PlotChoice) -> Option<PlotNeed> {
        match self {
            AssetPlots::House(house) => Some(house.layout(choice.drive_side()?).need()),
            AssetPlots::Shop(shop) => (choice == PlotChoice::NONE).then(|| shop.need()),
            AssetPlots::Industry(factory) => (choice == PlotChoice::NONE).then(|| factory.need()),
        }
    }

    /// The expanded site of `choice`'s layout, made once. `None` as [`Self::layout_need`]. O(1).
    pub fn site(&self, choice: PlotChoice) -> Option<&PlotSite> {
        match self {
            AssetPlots::House(house) => Some(house.site(choice.drive_side()?)),
            AssetPlots::Shop(shop) => (choice == PlotChoice::NONE).then(|| shop.site()),
            AssetPlots::Industry(factory) => (choice == PlotChoice::NONE).then(|| factory.site()),
        }
    }

    /// See [`PlotsKey`]. O(1).
    pub fn key(&self) -> PlotsKey {
        match self {
            AssetPlots::House(house) => PlotsKey::House(
                [DriveSide::Right, DriveSide::Left].map(|side| house.layout(side).need()),
                house.inputs.face(),
            ),
            AssetPlots::Shop(shop) => PlotsKey::Shop(shop.need()),
            AssetPlots::Industry(factory) => PlotsKey::Industry(factory.need()),
        }
    }

    /// The recipe on a plot of land (growth's legality test and its placement): `R` found at
    /// the frontage and centred in its room, the layout's choice and the pose. `key` and
    /// `generation` are the plot's free key and its block's generation, which only a house's
    /// drive side reads. `None` when `R` fits nowhere at the frontage. The cost of one
    /// `rect_fit_room` and `O(n)` for a house's drive side; no allocation once `scratch` has
    /// grown.
    pub fn plot_on(
        &self,
        plot: &Plot<'_>,
        key: u64,
        generation: u32,
        scratch: &mut RectScratch,
    ) -> Option<(PlacedSite, PlotChoice)> {
        match self {
            AssetPlots::House(house) => {
                super::plot_on(plot, key, generation, &house.inputs, scratch)
                    .ok()
                    .map(|on| (on.placed, PlotChoice::side(on.layout.side())))
            }
            AssetPlots::Shop(shop) => super::shops::plot_shop_on(plot, &shop.inputs, scratch)
                .ok()
                .map(|on| (on.placed, PlotChoice::NONE)),
            AssetPlots::Industry(factory) => {
                super::industry::plot_industry_on(plot, &factory.inputs, scratch)
                    .ok()
                    .map(|on| (on.placed, PlotChoice::NONE))
            }
        }
    }
}

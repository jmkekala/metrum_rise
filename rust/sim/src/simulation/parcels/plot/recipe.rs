// SPDX-License-Identifier: GPL-3.0-or-later

//! The recipes of generated plots in the running game (`PARCEL-13` round P13e2,
//! `docs/parcels.md` sections 21.2 and 21.16): the one table of which land use takes which
//! recipe, and an asset's plots, made once at its registration for the recipe its kind takes.
//!
//! A building grown on a parcel of a land use with a recipe stands on its asset's generated plot
//! and keeps one byte of it ([`PlotChoice`]: a house's plot form; a shop's or a factory's form,
//! round P13t); every other building keeps its authored site. A recipe is one row of [`RECIPES`],
//! one variant of [`Recipe`] and [`AssetPlots`], and its plots type (`HousePlot`, `ShopPlot`,
//! `IndustryPlot`, round P13g2; `RowPlot`, round P13r2):
//! growth, the site source, the save and the rebuild paths read the plots through
//! [`AssetPlots`] alone.

use super::industry::{IndustryPlot, IndustryRefusal};
use super::rows::{RowPlot, RowRefusal};
use super::shops::{ShopPlot, ShopRefusal};
use super::{COURT_LADDER_RUNGS, DriveSide, HousePlot, PlotForm, PlotSite, Refusal};
use super::{LADDER_RUNGS, court_ladder, ladder};

// Every ladder's rungs fit one array of the house's length.
const _: () = assert!(COURT_LADDER_RUNGS <= LADDER_RUNGS);
use crate::assets::AssetEntry;
use crate::assets::asset::{PlacementMode, PlotNeed};
use crate::simulation::parcels::land_use::LandUse;
use crate::simulation::parcels::place::{PlacedSite, Plot};
use crate::simulation::parcels::rect::RectScratch;
use crate::simulation::parcels::types::BlockInput;

/// A recipe of generated plots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Recipe {
    /// The house recipe (21.3): residential low.
    House,
    /// The shop recipe (21.4): commercial low.
    Shop,
    /// The industry recipe (21.4): the one industrial land use (section 5, `PARCEL-82`).
    Industry,
    /// The row-house recipe (21.4a): residential medium, on the houses' cut (section 5).
    Row,
}

/// What stands on a generated plot's border (`docs/parcels.md` section 21.3, step 8). On a line
/// two plots share the stronger kind stands, once: the fence over the hedge over none (round
/// P13w).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BorderKind {
    /// The low hedge (round P13d).
    Hedge,
    /// The registered fence family's steel fence (round P13v); the hedge while no fence family
    /// is registered (`AssetRegistry::fence_family`).
    Fence,
    /// No border at all (round P13w, the user: the row houses "do not need it"; round BG2, the
    /// user on 2026-12-12: commercial plots have no hedge or fence): the plot lays nothing and
    /// holds no line, so a hedged or fenced neighbour lays every line it shares with it.
    Bare,
}

/// The land uses with a recipe, the recipe each takes and its border's kind: the one place this
/// is said. A land use not listed keeps its assets' authored sites (18.1).
pub const RECIPES: [(LandUse, Recipe, BorderKind); 4] = [
    (LandUse::ResidentialLow, Recipe::House, BorderKind::Hedge),
    (LandUse::ResidentialMedium, Recipe::Row, BorderKind::Bare),
    (LandUse::CommercialLow, Recipe::Shop, BorderKind::Bare),
    (LandUse::IndustrialLow, Recipe::Industry, BorderKind::Fence),
];

impl Recipe {
    /// The recipe of `land_use`'s buildings, or `None` for a land use without one. O(rows).
    pub fn of_land_use(land_use: LandUse) -> Option<Recipe> {
        (RECIPES.iter())
            .find(|(use_, _, _)| *use_ == land_use)
            .map(|&(_, recipe, _)| recipe)
    }

    /// The border's kind of the recipe's plots: the table's, which gives one kind a recipe.
    /// O(rows).
    pub fn border(self) -> BorderKind {
        (RECIPES.iter())
            .find(|(_, recipe, _)| *recipe == self)
            .map_or(BorderKind::Hedge, |&(_, _, border)| border)
    }

    /// The set of lot props the recipe's buildings take (`PARCEL-92`, `[[prop.yard.use]]` `set`),
    /// beside the one a building names itself; a house takes the yard props without a set. O(1).
    pub fn lot_set(self) -> &'static str {
        match self {
            Recipe::House => "house",
            Recipe::Shop => "shop",
            Recipe::Industry => "industry",
            Recipe::Row => "row",
        }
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
/// beside its built parcel's rectangle: a house's plot form ([`PlotForm::byte`]: its drive side,
/// walk's form and front gap, round P13s; 0 and 1 the drive side with the own walk at 6 m, the
/// bytes of round P13c); a shop's or a factory's form (round P13t, [`PlotChoice::court`]: the
/// right side's bytes, the one gate in bit 1 and the setback run's step in bits 2 and 3; 0, the
/// byte of rounds P13e2 and P13g2, is the first rung). Saved in the built parcel's site and in
/// the census copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlotChoice(u8);

impl PlotChoice {
    /// The choice of a recipe that chooses nothing.
    pub const NONE: PlotChoice = PlotChoice(0);

    /// A house's drive side with the own walk at the least front gap (its form before round
    /// P13s).
    pub fn side(side: DriveSide) -> PlotChoice {
        PlotChoice::house(PlotForm::of_side(side))
    }

    /// A house's plot form.
    pub fn house(form: PlotForm) -> PlotChoice {
        PlotChoice(form.byte())
    }

    /// A row house's form (round P13r2): the court's end as the drive side (bit 0), the own
    /// walk, the setback run's step (bits 2 and 3); 0 and 1 the first rung's two ends. O(1).
    pub fn row(form: PlotForm) -> PlotChoice {
        PlotChoice(form.byte())
    }

    /// The saved byte.
    pub fn byte(self) -> u8 {
        self.0
    }

    /// The choice of a saved byte; `None` for a byte no recipe keeps (16 or over). Whether the
    /// asset's recipe takes it is [`AssetPlots::layout_need`]'s answer.
    pub fn from_byte(byte: u8) -> Option<PlotChoice> {
        PlotForm::from_byte(byte).map(|_| PlotChoice(byte))
    }

    /// The house's plot form this byte names. O(1).
    pub fn form(self) -> Option<PlotForm> {
        PlotForm::from_byte(self.0)
    }

    /// The drive side this byte names. O(1).
    pub fn drive_side(self) -> Option<DriveSide> {
        self.form().map(PlotForm::side)
    }

    /// A shop's or a factory's form (round P13t): the byte of the right side's form, `walk` its
    /// gate ([`super::Walk::Joined`] the one gate) and `step` its setback run's. O(1).
    pub fn court(form: PlotForm) -> PlotChoice {
        PlotChoice(form.on_side(DriveSide::Right).byte())
    }

    /// The court plot's form this byte names: a right side's byte. O(1).
    pub fn court_form(self) -> Option<PlotForm> {
        self.form().filter(|form| form.side() == DriveSide::Right)
    }
}

/// A generated plot placed on a plot of land ([`AssetPlots::plot_on`]): where it stands, the
/// layout's choice, and what its ladder of forms is climbed from at placement (`climb` in
/// `placement/parcel_slot.rs`): a house's street's line and the top step the parcel's depth's
/// room allows (21.18); a shop's, a factory's or a row house's depth's room (rounds P13t and
/// P13r2).
#[derive(Clone, Copy, Debug)]
pub struct PlotOn {
    /// The rectangle, its saved form and the pose of the first rung.
    pub placed: PlacedSite,
    /// The first rung's choice.
    pub choice: PlotChoice,
    /// A house's street's line, in steps of `GAP_STEP_MM` over the least front gap; 0 for a
    /// shop, a factory or a row house.
    pub line: u8,
    /// The most steps the depth's room allows a house at the rectangle's start; 0 for a shop, a
    /// factory or a row house.
    pub top: u8,
    /// A shop's, a factory's or a row house's depth's room (`rect_depth_room`): the greatest
    /// depth, in millimetres, its recipe rectangle may take at the rectangle's start; a rung
    /// deeper is not tried. 0 for a house (its `top` says it).
    pub room: i64,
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
    /// The row-house recipe's refusal.
    Row(RowRefusal),
}

impl PlotRefusal {
    /// The refusal in plain words, as `metrum-game query lots` gives it.
    pub fn words(self) -> &'static str {
        match self {
            PlotRefusal::House(refusal) => refusal.words(),
            PlotRefusal::Shop(refusal) => refusal.words(),
            PlotRefusal::Industry(refusal) => refusal.words(),
            PlotRefusal::Row(refusal) => refusal.words(),
        }
    }
}

/// What makes two assets' plots place alike on one plot of land: growth's scan tries each
/// distinct key once a parcel. A house's: both layouts' needs and its door's face (the rectangle,
/// the drive side and the pose follow from them); a shop's, a factory's or a row house's: its
/// first rung's need (a row's court end moves nothing of the pose, 21.4a step 3, and is chosen
/// by the plot alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlotsKey {
    /// A house's two layouts' needs, by [`DriveSide`], and its door's face.
    House([PlotNeed; 2], super::DoorFace),
    /// A shop's need.
    Shop(PlotNeed),
    /// A factory's need.
    Industry(PlotNeed),
    /// A row house's need.
    Row(PlotNeed),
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
    /// A row house's plots.
    Row(RowPlot),
}

impl AssetPlots {
    /// The plots of `entry` for the recipe its kind takes ([`Recipe::serving`]), or why the
    /// recipe refuses it (it then grows on no parcel of that land use); `None` for an asset no
    /// recipe serves. A shop's and a factory's places are `BuildingAllocator::staff_places_of`
    /// with the shipped catalog (the one the game runs): one shift's crew, or a factory's own
    /// one to four car places (`PARCEL-105`). Once
    /// per asset: `O(parts + wall points + places)`; allocates the sites.
    pub fn read(entry: &AssetEntry) -> Option<Result<Box<AssetPlots>, PlotRefusal>> {
        let places = || {
            let catalog =
                crate::simulation::economy::definitions::load_runtime_economy_catalog().ok();
            catalog
                .and_then(|catalog| {
                    crate::simulation::buildings::allocator::BuildingAllocator::staff_places_of(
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
            Recipe::Shop => ShopPlot::read(entry, places())
                .map(AssetPlots::Shop)
                .map_err(PlotRefusal::Shop),
            Recipe::Industry => IndustryPlot::read(entry, places())
                .map(AssetPlots::Industry)
                .map_err(PlotRefusal::Industry),
            Recipe::Row => RowPlot::read(entry)
                .map(AssetPlots::Row)
                .map_err(PlotRefusal::Row),
        };
        Some(plots.map(Box::new))
    }

    /// The recipe of these plots. O(1).
    pub fn recipe(&self) -> Recipe {
        match self {
            AssetPlots::House(_) => Recipe::House,
            AssetPlots::Shop(_) => Recipe::Shop,
            AssetPlots::Industry(_) => Recipe::Industry,
            AssetPlots::Row(_) => Recipe::Row,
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
            AssetPlots::Row(row) => row.need(),
        }
    }

    /// The need the layout of `choice` stands by: the pose of the asset on `R` is
    /// `SavedSite::pose` with it. `None` for a byte the recipe does not keep (a shop's and a
    /// factory's: a form it does not take, round P13t; a row house's: the joined walk). O(1).
    pub fn layout_need(&self, choice: PlotChoice) -> Option<PlotNeed> {
        match self {
            AssetPlots::House(house) => Some(house.layout(choice.form()?).need()),
            AssetPlots::Shop(shop) => Some(shop.layout_of(choice.court_form()?)?.need()),
            AssetPlots::Industry(factory) => Some(factory.layout_of(choice.court_form()?)?.need()),
            AssetPlots::Row(row) => Some(row.layout_of(choice.form()?)?.need()),
        }
    }

    /// The expanded site of `choice`'s layout, made once. `None` as [`Self::layout_need`]. O(1).
    pub fn site(&self, choice: PlotChoice) -> Option<&PlotSite> {
        match self {
            AssetPlots::House(house) => Some(house.site(choice.form()?)),
            AssetPlots::Shop(shop) => shop.site_of(choice.court_form()?),
            AssetPlots::Industry(factory) => factory.site_of(choice.court_form()?),
            AssetPlots::Row(row) => row.site_of(choice.form()?),
        }
    }

    /// The ladder of forms a placement climbs on a slope, from the first rung `first` (the
    /// choice [`Self::plot_on`] gave) and its [`PlotOn`]'s `line`, `top` and `room`, in order: a
    /// house's ([`ladder`]: the street's line with its own walk and joined, then longer gaps,
    /// 21.18), a shop's or a factory's ([`court_ladder`], round P13t: today's layout, then the
    /// cars joined to the dock's gate, then longer setback runs), a row house's (round P13r2:
    /// [`court_ladder`] of a building without a dock, its court at `first`'s end: the first
    /// rung, then the setback run 2 m longer a rung), each of its rungs whose rectangle the
    /// depth's room holds. The first rung is `first`. At most [`LADDER_RUNGS`]; O(1), no
    /// allocation.
    pub fn ladder(
        &self,
        first: PlotChoice,
        (line, top, room): (u8, u8, i64),
    ) -> impl Iterator<Item = PlotChoice> {
        let mut rungs = [None; LADDER_RUNGS];
        match self {
            AssetPlots::House(house) => {
                if let Some(form) = first.form() {
                    let forms = ladder(house.inputs.face(), form.side(), line, top);
                    for (slot, form) in rungs.iter_mut().zip(forms) {
                        *slot = Some(PlotChoice::house(form));
                    }
                }
            }
            AssetPlots::Shop(_) | AssetPlots::Industry(_) | AssetPlots::Row(_) => {
                let docked = match self {
                    AssetPlots::Shop(shop) => shop.docked(),
                    AssetPlots::Industry(factory) => factory.docked(),
                    AssetPlots::House(_) | AssetPlots::Row(_) => false,
                };
                // a row's court stays at the end its first rung stands at (the right side's
                // forms turned to it); a shop's and a factory's forms are the right side's
                let side = match self {
                    AssetPlots::Row(_) => first.drive_side().unwrap_or(DriveSide::Right),
                    _ => DriveSide::Right,
                };
                let forms = court_ladder(docked).into_iter().flatten();
                let choices = forms.map(|form| PlotChoice(form.on_side(side).byte()));
                let held = choices.filter(|&choice| {
                    self.layout_need(choice).is_some_and(|need| need.depth <= room)
                });
                for (slot, choice) in rungs.iter_mut().zip(held) {
                    *slot = Some(choice);
                }
            }
        }
        rungs.into_iter().flatten()
    }

    /// The other drive side's first rung (`docs/parcels.md` section 21.3 step 2, `PARCEL-47`):
    /// `first` with its drive band (a house's) or its court (a row house's) at `R`'s other end,
    /// the same rectangle, walk and step: the same building mirrored, which a placement takes
    /// when every rung of `first`'s ladder cuts a Driveway's kerb into a junction mouth. `None`
    /// for a house with a side door, whose way runs down the drive on the door's side, and for
    /// a shop or a factory, whose forms are the right side's (their one gate is a rung of their
    /// own ladder). O(1).
    pub fn other_side(&self, first: PlotChoice) -> Option<PlotChoice> {
        let form = first.form()?;
        let other = match form.side() {
            DriveSide::Right => DriveSide::Left,
            DriveSide::Left => DriveSide::Right,
        };
        match self {
            AssetPlots::House(house) if house.inputs.face() == super::DoorFace::Front => {
                Some(PlotChoice::house(form.on_side(other)))
            }
            AssetPlots::Row(_) => Some(PlotChoice::row(form.on_side(other))),
            AssetPlots::House(_) | AssetPlots::Shop(_) | AssetPlots::Industry(_) => None,
        }
    }

    /// See [`PlotsKey`]. O(1).
    pub fn key(&self) -> PlotsKey {
        match self {
            AssetPlots::House(house) => PlotsKey::House(
                [DriveSide::Right, DriveSide::Left]
                    .map(|side| house.layout(PlotForm::of_side(side)).need()),
                house.inputs.face(),
            ),
            AssetPlots::Shop(shop) => PlotsKey::Shop(shop.need()),
            AssetPlots::Industry(factory) => PlotsKey::Industry(factory.need()),
            AssetPlots::Row(row) => PlotsKey::Row(row.need()),
        }
    }

    /// The recipe on a plot of land (growth's legality test and its placement): `R` found at
    /// the frontage and centred in its room, the layout's choice and the pose, a house's
    /// street's line (from the block `streets`, its split input), and the depth's room
    /// ([`PlotOn`]). `key` and `generation` are the plot's free key and its block's generation,
    /// which only a house's drive side and a row house's court end read. `None` when `R` fits
    /// nowhere at the frontage. The cost of one `rect_fit_room` and `O(n)` for the depth's room,
    /// for a house or a row house `O(n)` for its drive side or court end, and for a house `O(n +
    /// m)` for its street's line; no allocation once `scratch` has grown.
    pub fn plot_on(
        &self,
        plot: &Plot<'_>,
        streets: &BlockInput,
        key: u64,
        generation: u32,
        scratch: &mut RectScratch,
    ) -> Option<PlotOn> {
        self.plot_on_where(plot, streets, key, generation, |_, _| true, scratch)
    }

    /// [`Self::plot_on`] with the pose's next place (`docs/parcels.md` section 21.3 step 1,
    /// round P77-L1): each place the fit finds, in its own order (runs, frames, heights), made
    /// into the recipe's first rung and offered to `accept` as where it stands and its choice;
    /// the first it takes stands. When it takes none, the first place found, which the caller's
    /// own test refuses as before. Its cost for each place offered, the fit's searches at most
    /// once; no allocation once `scratch` has grown.
    pub fn plot_on_where(
        &self,
        plot: &Plot<'_>,
        streets: &BlockInput,
        key: u64,
        generation: u32,
        mut accept: impl FnMut(&PlacedSite, PlotChoice) -> bool,
        scratch: &mut RectScratch,
    ) -> Option<PlotOn> {
        match self {
            AssetPlots::House(house) => {
                let accept = |on: &super::PlotOnLand| {
                    accept(&on.placed, PlotChoice::house(on.layout.form()))
                };
                super::plot_on_where(plot, streets, key, generation, &house.inputs, accept, scratch)
                    .ok()
                    .map(|on| PlotOn {
                        placed: on.placed,
                        choice: PlotChoice::house(on.layout.form()),
                        line: on.line,
                        top: on.top,
                        room: 0,
                    })
            }
            AssetPlots::Shop(shop) => {
                let accept = |on: &super::shops::ShopOnLand| accept(&on.placed, PlotChoice::NONE);
                super::shops::plot_shop_on_where(plot, &shop.inputs, accept, scratch)
                    .ok()
                    .map(|on| court_plot_on(plot, on.placed))
            }
            AssetPlots::Industry(factory) => {
                let accept =
                    |on: &super::industry::IndustryOnLand| accept(&on.placed, PlotChoice::NONE);
                super::industry::plot_industry_on_where(plot, &factory.inputs, accept, scratch)
                    .ok()
                    .map(|on| court_plot_on(plot, on.placed))
            }
            AssetPlots::Row(row) => {
                let accept =
                    |on: &super::rows::RowOnLand| accept(&on.placed, PlotChoice(on.layout.saved()));
                super::rows::plot_row_on_where(plot, key, generation, &row.inputs, accept, scratch)
                    .ok()
                    .map(|on| PlotOn {
                        choice: PlotChoice(on.layout.saved()),
                        ..court_plot_on(plot, on.placed)
                    })
            }
        }
    }
}

// A shop's, a factory's or a row house's first rung placed on `plot` (rounds P13t and P13r2):
// its choice the first rung's byte, 0 (a row's caller sets its court's end), and the depth's room at `R`'s start (`rect_depth_room`), which its ladder's deeper
// rungs are held to. `O(n)` for the plot's `n` vertices; no allocation.
fn court_plot_on(plot: &Plot<'_>, placed: PlacedSite) -> PlotOn {
    PlotOn {
        placed,
        choice: PlotChoice::NONE,
        line: 0,
        top: 0,
        room: crate::simulation::parcels::rect::rect_depth_room(plot.polygon, &placed.rect),
    }
}

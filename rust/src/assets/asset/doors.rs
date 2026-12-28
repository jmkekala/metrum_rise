// SPDX-License-Identifier: GPL-3.0-or-later

//! A building's doors as its manifest states them (`PARCEL-13` round P13f, `docs/parcels.md`
//! section 21.5): the main entrance, the entrances of a building of several dwellings, the
//! service doors (round P13m: the other walked doors of the ground storey) and the loading
//! doors a generated plot's recipe serves. The two forms of a loading door are read here
//! and nowhere else: `loading_door` anchors when the asset states any, else the far end of each
//! `loading_bay` a truck stops at, as the recipes read today's manifests. The car places of the
//! asset's own yard are counted here too (`PARCEL-105`). Read once per asset (a recipe's inputs,
//! the asset tool's check); nothing here runs in a tick.

use super::walls::asset_walls;
use crate::simulation::parking::validation::is_dock_class;
use super::{Anchor, AnchorType, AssetManifest, MeshPart};

/// How far a door may stand off its building's outer wall in plan, metres: the draft's tolerance
/// for the main entrance on the model's main door (`model_draft/report.rs`).
pub const DOOR_WALL_TOLERANCE_M: f32 = 0.5;

/// The main entrance's name: the one `entrance` anchor every building states, which
/// `main_entrance_anchor` answers.
pub const MAIN_ENTRANCE: &str = "main";

/// One loading door as a recipe reads it, asset-local metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoadingDoor {
    /// The door's point at ground level, `[x, z]`: a `loading_door` anchor's position, or a
    /// `loading_bay`'s far end (its position plus forward times its length).
    pub point: [f32; 2],
    /// The unit direction out of the wall, `[x, z]`: a `loading_door`'s forward, or a
    /// `loading_bay`'s forward reversed.
    pub outward: [f32; 2],
    /// The width stated, `0` when none is.
    pub width_m: f32,
    /// Whether the manifest states the door (`loading_door`), rather than the recipes reading it
    /// from an authored bay.
    pub stated: bool,
}

// A truck may stop at, or be loaded at, the anchor.
fn freight(anchor: &Anchor) -> bool {
    is_dock_class(anchor.vehicle_class.as_deref())
}

impl AssetManifest {
    /// The car places of the asset's own yard: its `parking` anchors of class `car` or none (a
    /// place for a truck or a service vehicle is not one). O(anchors).
    pub fn car_places(&self) -> u32 {
        (self.anchors.iter())
            .filter(|a| a.anchor_type == AnchorType::Parking)
            .filter(|a| a.vehicle_class.as_deref().is_none_or(|class| class.trim() == "car"))
            .count() as u32
    }

    /// The loading doors a recipe serves, in manifest order: each `loading_door` anchor of class
    /// `freight` or none when the asset states any `loading_door`; else each such `loading_bay`
    /// read as a door at its far end, `default_bay_length_m` for a bay that states no length (the
    /// lot proof's), facing back along it, which is what the recipes read before the contract
    /// (so every manifest of today gives the plot it gave, to the bit). O(anchors).
    pub fn loading_doors(
        &self,
        default_bay_length_m: f32,
    ) -> impl Iterator<Item = LoadingDoor> + '_ {
        let stated = self
            .anchors
            .iter()
            .any(|a| a.anchor_type == AnchorType::LoadingDoor);
        let kind = if stated {
            AnchorType::LoadingDoor
        } else {
            AnchorType::LoadingBay
        };
        (self.anchors.iter())
            .filter(move |a| a.anchor_type == kind && freight(a))
            .map(move |a| {
                if stated {
                    return LoadingDoor {
                        point: [a.position[0], a.position[2]],
                        outward: [a.forward[0], a.forward[2]],
                        width_m: a.width_m.unwrap_or(0.0),
                        stated,
                    };
                }
                let length = a.length_m.unwrap_or(default_bay_length_m);
                LoadingDoor {
                    point: [
                        a.position[0] + a.forward[0] * length,
                        a.position[2] + a.forward[2] * length,
                    ],
                    outward: [-a.forward[0], -a.forward[2]],
                    width_m: a.width_m.unwrap_or(0.0),
                    stated,
                }
            })
    }

    /// The building's entrances: the main one and, on a building of several dwellings, one a
    /// dwelling (`entrance` anchors of other names), in manifest order. O(anchors).
    pub fn entrances(&self) -> impl Iterator<Item = &Anchor> + '_ {
        (self.anchors.iter()).filter(|a| a.anchor_type == AnchorType::Entrance)
    }

    /// The building's walked doors of the ground storey, in manifest order (round P13m): the
    /// main entrance, each dwelling's entrance and each service door (`service_door`, a back,
    /// side or staff door). What is not a walked door: a loading door (a truck's), an upstairs
    /// door (the facts' `balcony`) and a row house's shed door (the facts' `store`), which the
    /// contract does not state. The recipes pave to the walked doors they do not serve
    /// otherwise. O(anchors).
    pub fn walked_doors(&self) -> impl Iterator<Item = &Anchor> + '_ {
        (self.anchors.iter()).filter(|a| {
            matches!(a.anchor_type, AnchorType::Entrance | AnchorType::ServiceDoor)
        })
    }
}

/// The plan distance from `point` (asset-local `[x, z]`) to the nearest edge of the building's
/// outer walls: each part's footprint ring 0, or its plan box where no part has a footprint, as
/// the yard's walls are made (`walls.rs`). `None` when no part has a box (no imported bounds).
/// O(parts × wall points); allocates the walls.
pub fn wall_distance(parts: &[MeshPart], point: [f32; 2]) -> Option<f32> {
    let walls = asset_walls(parts, [0.0; 3])?;
    let rings: Vec<&[[f32; 2]]> = if walls.has_footprint() {
        walls.outer_rings().collect()
    } else {
        walls.boxes().collect()
    };
    let mut best = f32::INFINITY;
    for ring in rings {
        for i in 0..ring.len() {
            best = best.min(segment_distance(point, ring[i], ring[(i + 1) % ring.len()]));
        }
    }
    best.is_finite().then_some(best)
}

// The distance from `p` to the segment `a b`. O(1).
fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let length2 = d[0] * d[0] + d[1] * d[1];
    let t = if length2 > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let q = [a[0] + d[0] * t - p[0], a[1] + d[1] * t - p[1]];
    (q[0] * q[0] + q[1] * q[1]).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{AssetEntry, AssetRegistry};
    use crate::nodes::sim::core::street_scene::{
        DOORS_PACK, TEST_PACK, doors_entries, frozen_entries, test_pack_manifest,
    };
    use crate::simulation::buildings::allocator::{BuildingAllocator, main_entrance_anchor};
    use crate::simulation::parcels::plot::industry::{IndustryInputs, IndustryLayout, IndustryRefusal};
    use crate::simulation::parcels::plot::shops::ShopPlot;

    // The new form of a manifest: each freight `loading_bay` replaced by the `loading_door` the
    // recipes read from it (its far end, facing back along it, its width), nothing of the bay
    // kept.
    fn door_form(mut manifest: AssetManifest) -> AssetManifest {
        for a in &mut manifest.anchors {
            if a.anchor_type != AnchorType::LoadingBay || !freight(a) {
                continue;
            }
            let length = a.length_m.unwrap_or(5.0);
            a.position = [
                a.position[0] + a.forward[0] * length,
                0.0,
                a.position[2] + a.forward[2] * length,
            ];
            a.forward = a.forward.map(|v| -v);
            (a.anchor_type, a.length_m, a.exit, a.stand) =
                (AnchorType::LoadingDoor, None, None, None);
            a.route_in.clear();
            a.route_out.clear();
        }
        manifest.validate().unwrap();
        manifest
    }

    fn entry(manifest: AssetManifest) -> AssetEntry {
        let id = manifest.qualified_id(TEST_PACK);
        let mut registry = AssetRegistry::new();
        registry.register(TEST_PACK, manifest, String::new());
        registry.get(&id).unwrap().clone()
    }

    fn workers(entry: &AssetEntry) -> u32 {
        let catalog =
            crate::simulation::economy::definitions::load_runtime_economy_catalog().unwrap();
        BuildingAllocator::staff_places_of(Some(entry), &catalog).unwrap()
    }

    /// Bar P13f-2: a building stated by its loading doors alone gives its recipe the plot its
    /// `loading_bay` form gives, to the bit: the shops with a dock and both factories.
    #[test]
    fn both_forms_of_a_building_give_the_same_plot() {
        for asset in [
            "building.commercial.pharmacy_1",
            "building.commercial.grocery_store_1",
        ] {
            let old = entry(test_pack_manifest(asset));
            let new = entry(door_form(test_pack_manifest(asset)));
            let doors: Vec<_> = new.manifest.loading_doors(5.0).collect();
            assert!(doors.len() == 1 && doors[0].stated, "{asset}");
            let (old, new) = (
                ShopPlot::read(&old, workers(&old)).unwrap(),
                ShopPlot::read(&new, workers(&new)).unwrap(),
            );
            assert_eq!(old.layout(), new.layout(), "{asset}");
            assert_eq!(old.need(), new.need(), "{asset}");
        }
        for asset in [
            "building.industrial.machinery_factory_1",
            "building.industrial.food_processing_factory_1",
        ] {
            let layout = |entry: &AssetEntry| {
                IndustryLayout::make(&IndustryInputs::read(entry, workers(entry)).unwrap())
            };
            let old = layout(&entry(test_pack_manifest(asset)));
            assert_eq!(old.dock_count(), 1, "{asset}");
            assert_eq!(
                old,
                layout(&entry(door_form(test_pack_manifest(asset)))),
                "{asset}"
            );
        }
    }

    /// The doors pack's factories, drafted from their facts: each vehicle door is a loading door
    /// on a side face, standing up to 0.3 m inside the box in a recess (the food factory's) and
    /// served at the face, so the industry recipe makes its side apron. The steel mill and the
    /// electronics plant (`TOOLS-57` L4b) and the component, furniture and paper factories
    /// (`TOOLS-74`) state two vehicle doors on one side face, which the
    /// recipe refuses: the shipped assets name one of them by an authored loading bay, a draft
    /// has none.
    #[test]
    fn the_drafted_factories_take_their_side_aprons() {
        for (_, manifest, _) in doors_entries().unwrap() {
            if !manifest.asset_id.starts_with("building.industrial") {
                continue;
            }
            let entry = entry(manifest);
            let id = entry.manifest.asset_id.as_str();
            let docks = IndustryInputs::read(&entry, workers(&entry)).map(|inputs| inputs.docks());
            let want = match id {
                "building.industrial.steel_mill_1"
                | "building.industrial.electronics_plant_1"
                | "building.industrial.components_factory_1"
                | "building.industrial.furniture_factory_1"
                | "building.industrial.paper_mill_1" => {
                    Err(IndustryRefusal::LoadingDoor)
                }
                _ => Ok(1),
            };
            assert_eq!(docks, want, "{id}");
        }
    }

    /// Bar P13f-1 for the test packs: `main_entrance_anchor` answers, bit for bit, the one
    /// `entrance` named `main` a manifest states, read independently from its TOML; and bar
    /// P13f-2's row house: one entrance a dwelling, its main the facts' main door.
    #[test]
    fn the_main_entrance_is_the_manifests_main_for_every_test_asset() {
        let mut checked = 0;
        for (pack, manifest, _) in frozen_entries()
            .unwrap()
            .into_iter()
            .chain(doors_entries().unwrap())
        {
            let folder = if pack == DOORS_PACK {
                "kuopio-doors"
            } else {
                "kuopio-test"
            };
            let text = std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../godot/tests/mods")
                    .join(folder)
                    .join("assets")
                    .join(&manifest.asset_id)
                    .join("asset.toml"),
            )
            .unwrap();
            let raw: toml::Value = toml::from_str(&text).unwrap();
            let main = (raw["anchors"].as_array().unwrap().iter())
                .find(|a| {
                    a["type"].as_str() == Some("entrance") && a["name"].as_str() == Some("main")
                })
                .unwrap();
            let triple = |v: &toml::Value| {
                let n: Vec<f32> = (v.as_array().unwrap().iter())
                    .map(|x| {
                        x.as_float()
                            .map_or_else(|| x.as_integer().unwrap() as f32, |f| f as f32)
                    })
                    .collect();
                [n[0], n[1], n[2]]
            };
            let anchor = main_entrance_anchor(&manifest.anchors).unwrap();
            assert_eq!(
                anchor.position.map(f32::to_bits),
                triple(&main["position"]).map(f32::to_bits)
            );
            assert_eq!(
                anchor.forward.map(f32::to_bits),
                triple(&main["forward"]).map(f32::to_bits)
            );
            checked += 1;
        }
        assert_eq!(checked, 47);
        let row = (doors_entries().unwrap().into_iter())
            .find(|(_, m, _)| m.asset_id == "building.residential.rowhouse_1")
            .unwrap()
            .1;
        let households = row.building.as_ref().unwrap().household_capacity;
        assert_eq!((row.entrances().count(), households), (6, Some(6)));
        // the facts' main door `unit_4` at x 3.39 m, the part centred across
        assert_eq!(
            main_entrance_anchor(&row.anchors).unwrap().position[0],
            3.39
        );
    }

    /// Bar P13f-3's draft: no asset of the doors pack states a site (no Driveway, parking, loading
    /// bay, paving or yard); the pharmacy states no loading door (its facts hold no vehicle door),
    /// the grocery, the home goods store and the machinery and food factories one each, the other
    /// five factories two each, the rest none.
    #[test]
    fn a_draft_for_a_recipe_writes_doors_and_no_site() {
        for (_, manifest, _) in doors_entries().unwrap() {
            let id = &manifest.asset_id;
            assert!(manifest.site_surfaces.is_empty(), "{id}");
            assert!(
                manifest.anchors.iter().all(|a| matches!(
                    a.anchor_type,
                    AnchorType::Entrance | AnchorType::LoadingDoor | AnchorType::ServiceDoor
                )),
                "{id}"
            );
            let building = manifest.building.as_ref().unwrap();
            assert!(
                building.yard_hedge.is_none() && building.yard_planting.is_empty(),
                "{id}"
            );
            let doors = manifest.loading_doors(5.0).count();
            let want = match id.as_str() {
                "building.industrial.steel_mill_1"
                | "building.industrial.electronics_plant_1"
                | "building.industrial.components_factory_1"
                | "building.industrial.furniture_factory_1"
                | "building.industrial.paper_mill_1" => 2,
                "building.commercial.home_goods_store_1" => 1,
                _ => usize::from(id.contains("grocery") || id.contains("industrial")),
            };
            assert_eq!(doors, want, "{id}");
        }
    }
}

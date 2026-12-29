// SPDX-License-Identifier: GPL-3.0-or-later

//! The frozen test pack `kuopio-test` (`TOOLS-57`), embedded: its Kuopio assets'
//! manifests and every part's LOD0 bounds (`godot/tests/lod0_bounds.txt`, which also holds the
//! bundled parking pack's), so the tests and `metrum-game` read the pack without its models
//! (no Git LFS files) and a copied binary needs no source tree. `tools/game.py packs freeze`
//! writes the folder `godot/tests/mods/kuopio-test`, the bounds file and the digests
//! (`godot/tests/frozen_pack.sha256`) a test here checks, so a hand edit fails the gate. The
//! hillside fixture's kinds (`metrum-game`'s `test` and `test:setback`) are lists of these
//! assets, with the bundled small parking lot and the setback test versions kept beside their
//! tests; the growth scenario's starter town registers named frozen assets with the bundled
//! parking lots and vehicles ([`town_entries`], TP2).

use crate::assets::AssetManifest;
use std::collections::HashMap;


/// The frozen test pack's id: its own, so a save made on it never loads the live pack's
/// manifests.
pub(crate) const TEST_PACK: &str = "kuopio-test";

/// One registry entry: pack id, manifest with its parts' imported bounds, asset folder (none).
pub(crate) type Entry = (String, AssetManifest, String);

macro_rules! frozen {
    ($($id:literal),* $(,)?) => {
        [$(($id, include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/tests/mods/kuopio-test/assets/",
            $id,
            "/asset.toml"
        )))),*]
    };
}

// The frozen assets' ids and manifests, `packs freeze`'s list (`FROZEN_ASSETS`) in its order.
const FROZEN: [(&str, &str); 27] = frozen!(
    "building.residential.house_1",
    "building.residential.house_1_level_2",
    "building.residential.house_1_left",
    "building.residential.house_1_left_level_2",
    "building.residential.house_1_right",
    "building.residential.house_1_right_level_2",
    "building.residential.rowhouse_1",
    "building.commercial.kiosk_1",
    "building.commercial.barber_1",
    "building.commercial.pharmacy_1",
    "building.commercial.grocery_store_1",
    "building.industrial.food_processing_factory_1",
    "building.industrial.machinery_factory_1",
    "building.agricultural.grain_farm_1",
    "building.industrial.coal_mine_1",
    "building.power.power_plant_1",
    "building.industrial.steel_mill_1",
    "building.industrial.electronics_plant_1",
    "building.industrial.components_factory_1",
    "building.industrial.furniture_factory_1",
    "building.industrial.paper_mill_1",
    "building.commercial.office_1",
    "building.commercial.fuel_station_small_1",
    "building.commercial.restaurant_1",
    "building.commercial.clinic_1",
    "building.commercial.service_station_1",
    "building.commercial.home_goods_store_1",
);

// The test pack `kuopio-doors` (`PARCEL-13` round P13f): the frozen pack's models with facts,
// drafted in the building's manifest contract of generated plots
// (`assets/authoring/model_draft/doors_pack.rs`). Not frozen and in no city.
#[cfg(any(test, feature = "test-support"))]
macro_rules! doors {
    ($($id:literal),* $(,)?) => {
        [$(($id, include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/tests/mods/kuopio-doors/assets/",
            $id,
            "/asset.toml"
        )))),*]
    };
}

/// The doors pack's id.
#[cfg(any(test, feature = "test-support"))]
pub const DOORS_PACK: &str = "kuopio-doors";

#[cfg(any(test, feature = "test-support"))]
const DOORS: [(&str, &str); 20] = doors!(
    "building.commercial.barber_1",
    "building.commercial.clinic_1",
    "building.commercial.fuel_station_small_1",
    "building.commercial.grocery_store_1",
    "building.commercial.home_goods_store_1",
    "building.commercial.kiosk_1",
    "building.commercial.office_1",
    "building.commercial.pharmacy_1",
    "building.commercial.restaurant_1",
    "building.commercial.service_station_1",
    "building.industrial.components_factory_1",
    "building.industrial.electronics_plant_1",
    "building.industrial.food_processing_factory_1",
    "building.industrial.furniture_factory_1",
    "building.industrial.machinery_factory_1",
    "building.industrial.paper_mill_1",
    "building.industrial.steel_mill_1",
    "building.residential.house_1",
    "building.residential.house_1_level_2",
    "building.residential.rowhouse_1",
);

macro_rules! bundled {
    ($(($pack:literal, $id:literal)),* $(,)?) => {
        [$(($pack, $id, include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../godot/bootstrap/mods/",
            $pack,
            "/assets/",
            $id,
            "/asset.toml"
        )))),*]
    };
}

// The bundled packs' assets beside the frozen ones, by pack and id: the parking lots (the hillside
// fixture places the small one) and the vehicles, which the starter town registers too.
const BUNDLED: [(&str, &str, &str); 17] = bundled!(
    ("parking", "building.parking.medium_lot"),
    ("parking", "building.parking.small_lot"),
    ("vehicles", "vehicle.civil.estate_compact"),
    ("vehicles", "vehicle.civil.hatchback_compact"),
    ("vehicles", "vehicle.civil.hatchback_small"),
    ("vehicles", "vehicle.civil.sedan_compact"),
    ("vehicles", "vehicle.civil.suv_compact"),
    ("vehicles", "vehicle.civil.suv_mid"),
    ("vehicles", "vehicle.civil.van_small_glazed"),
    ("vehicles", "vehicle.utility.hearse"),
    ("vehicles", "vehicle.utility.panel_van_large"),
    ("vehicles", "vehicle.utility.peat_trailer"),
    ("vehicles", "vehicle.utility.peat_truck"),
    ("vehicles", "vehicle.utility.rigid_box_18t"),
    ("vehicles", "vehicle.utility.timber_dolly"),
    ("vehicles", "vehicle.utility.timber_trailer"),
    ("vehicles", "vehicle.utility.timber_truck"),
);

// `pack:asset\tpart\tmin x y z\tmax x y z` per part; `#` lines are comments.
const BOUNDS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../godot/tests/lod0_bounds.txt"
));

// The setback test versions (`_setback3`, `_setback5` of the machinery factory and rowhouse 1,
// round L1's 3 m and 5 m setbacks, `BUILD-05`) in the mirror form, with their parts' bounds:
// test-only manifests, kept beside their tests.
const SETBACK_VERSIONS: &str = include_str!("test_pack/setback_versions.json");

/// The hillside fixture's kinds (`TERRAIN-82`), one asset of every shipped kind, in its order.
pub(crate) const HILLSIDE_KINDS: [&str; 9] = [
    "kuopio-test:building.residential.house_1",
    "kuopio-test:building.commercial.kiosk_1",
    "kuopio-test:building.commercial.barber_1",
    "kuopio-test:building.commercial.pharmacy_1",
    "kuopio-test:building.commercial.grocery_store_1",
    "kuopio-test:building.industrial.coal_mine_1",
    "kuopio-test:building.power.power_plant_1",
    "parking:building.parking.small_lot",
    "kuopio-test:building.agricultural.grain_farm_1",
];

/// The hillside fixture's 10 m setback kinds (`BUILD-05`), after the setback test versions.
pub(crate) const HILLSIDE_SETBACK_KINDS: [&str; 3] = [
    "kuopio-test:building.industrial.machinery_factory_1",
    "kuopio-test:building.residential.rowhouse_1",
    "kuopio-test:building.industrial.food_processing_factory_1",
];

// Each part's bounds by `(pack:asset, part)`.
type Bounds = HashMap<(&'static str, &'static str), [[f32; 3]; 2]>;

fn bounds() -> Result<Bounds, String> {
    let mut out = HashMap::new();
    for line in BOUNDS.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let fields: Vec<&str> = line.split('\t').collect();
        let corner = |text: &str| -> Result<[f32; 3], String> {
            let v: Vec<f32> = text
                .split(' ')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map_err(|e| format!("lod0_bounds.txt: '{line}': {e}"))?;
            v.try_into().map_err(|_| format!("lod0_bounds.txt: '{line}': three numbers a corner"))
        };
        let [asset, part, min, max] = fields[..] else {
            return Err(format!("lod0_bounds.txt: '{line}': four fields"));
        };
        out.insert((asset, part), [corner(min)?, corner(max)?]);
    }
    Ok(out)
}

/// The frozen (or bundled parking and vehicle) assets `ids`, qualified, in order, each part given
/// its LOD0 bounds; `validate` checks each manifest first.
pub fn test_pack_entries(ids: &[&str], validate: bool) -> Result<Vec<Entry>, String> {
    let bounds = bounds()?;
    ids.iter()
        .map(|id| {
            let (pack, asset) = id.split_once(':').ok_or_else(|| format!("{id}: not qualified"))?;
            let text = match pack {
                TEST_PACK => FROZEN.iter().find(|(a, _)| *a == asset).map(|(_, text)| *text),
                _ => BUNDLED
                    .iter()
                    .find(|(p, a, _)| (*p, *a) == (pack, asset))
                    .map(|(.., text)| *text),
            }
            .ok_or_else(|| format!("{id}: not in the frozen test pack"))?;
            let mut manifest: AssetManifest = toml::from_str(text).map_err(|e| format!("{id}: {e}"))?;
            if validate {
                manifest.validate().map_err(|e| format!("{id}: {e:?}"))?;
            }
            for part in &mut manifest.mesh_parts {
                let b = bounds
                    .get(&(*id, part.name.as_str()))
                    .ok_or_else(|| format!("{id}: no bounds for part {}", part.name))?;
                part.imported_bounds = Some(*b);
            }
            Ok((pack.to_owned(), manifest, String::new()))
        })
        .collect()
}

// The frozen assets of the growth scenarios, in the freeze's order: named, so an asset frozen later
// for the test cities or a unit test changes no growing town (`TOOLS-74`).
const TOWN: [&str; 18] = [
    "building.residential.house_1",
    "building.residential.house_1_level_2",
    "building.residential.house_1_left",
    "building.residential.house_1_left_level_2",
    "building.residential.house_1_right",
    "building.residential.house_1_right_level_2",
    "building.residential.rowhouse_1",
    "building.commercial.kiosk_1",
    "building.commercial.barber_1",
    "building.commercial.pharmacy_1",
    "building.commercial.grocery_store_1",
    "building.industrial.food_processing_factory_1",
    "building.industrial.machinery_factory_1",
    "building.agricultural.grain_farm_1",
    "building.industrial.coal_mine_1",
    "building.power.power_plant_1",
    "building.industrial.steel_mill_1",
    "building.industrial.electronics_plant_1",
];

// The one of them the starter town leaves out: the kiosk, whose `grocery_kiosk` store takes
// the town's food demand before a grocery opens, so the town keeps the grocery its tests follow.
const TOWN_LEFT_OUT: [&str; 1] = ["building.commercial.kiosk_1"];

/// Every frozen asset, in the freeze's order, each part given its LOD0 bounds.
#[cfg(any(test, feature = "test-support"))]
pub fn frozen_entries() -> Result<Vec<Entry>, String> {
    let ids: Vec<String> = FROZEN.iter().map(|(asset, _)| format!("{TEST_PACK}:{asset}")).collect();
    test_pack_entries(&ids.iter().map(String::as_str).collect::<Vec<_>>(), true)
}

/// The starter town's stock (`TOOLS-57` TP2), in the registry's pack order: its named frozen
/// assets but the kiosk, then the bundled parking lots and vehicles, each building part given its LOD0
/// bounds as the game's import gives them. Embedded, so a copied binary builds the town without a
/// checkout.
pub fn town_entries() -> Result<Vec<Entry>, String> {
    town_stock(&TOWN_LEFT_OUT)
}

/// [`town_entries`] with the kiosk: `TOOLS-57` TP2's first town, whose 1 x 1 lots stand beside
/// the larger ones (`ZONE-28`).
#[cfg(any(test, feature = "test-support"))]
pub fn town_entries_with_kiosk() -> Result<Vec<Entry>, String> {
    town_stock(&[])
}

// The town's frozen assets but `left_out`, then the bundled parking lots and vehicles.
fn town_stock(left_out: &[&str]) -> Result<Vec<Entry>, String> {
    let ids: Vec<String> = TOWN
        .iter()
        .filter(|asset| !left_out.contains(asset))
        .map(|asset| format!("{TEST_PACK}:{asset}"))
        .chain(BUNDLED.iter().map(|(pack, asset, _)| format!("{pack}:{asset}")))
        .collect();
    test_pack_entries(&ids.iter().map(String::as_str).collect::<Vec<_>>(), true)
}

/// `metrum-game`'s `test`: the hillside kinds.
pub fn hillside_entries() -> Result<Vec<Entry>, String> {
    test_pack_entries(&HILLSIDE_KINDS, false)
}

/// `metrum-game`'s `test:setback`: the setback test versions, then the 10 m setback kinds.
pub fn hillside_setback_entries() -> Result<Vec<Entry>, String> {
    let mut entries = mirrored_entries(SETBACK_VERSIONS, true)?;
    entries.extend(test_pack_entries(&HILLSIDE_SETBACK_KINDS, true)?);
    Ok(entries)
}

/// The doors pack's assets (`kuopio-doors`, round P13f), validated, each part given the LOD0
/// bounds of the frozen asset of the same id (the same model, `lod0_bounds.txt`).
#[cfg(any(test, feature = "test-support"))]
pub fn doors_entries() -> Result<Vec<Entry>, String> {
    let bounds = bounds()?;
    DOORS
        .iter()
        .map(|(asset, text)| {
            let mut manifest = AssetManifest::from_str(text).map_err(|e| format!("{asset}: {e:?}"))?;
            let frozen = format!("{TEST_PACK}:{asset}");
            for part in &mut manifest.mesh_parts {
                let b = (bounds.get(&(frozen.as_str(), part.name.as_str())))
                    .ok_or_else(|| format!("{asset}: no bounds for part {}", part.name))?;
                part.imported_bounds = Some(*b);
            }
            Ok((DOORS_PACK.to_owned(), manifest, String::new()))
        })
        .collect()
}

/// The Kuopio pack's second row house (0.3.1, `kuopio:building.residential.rowhouse_2`), which
/// the frozen pack does not hold: its manifest as the pack ships it (`rowhouse_2.toml`, a copy)
/// with its part's LOD0 bounds read from its model, so the row-house recipe's tests in the game
/// (`PARCEL-13` round P13r2) grow both row houses of the pack. One entrance for four dwellings
/// (the old form).
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn kuopio_rowhouse_2() -> Entry {
    let mut manifest: AssetManifest =
        toml::from_str(include_str!("test_pack/rowhouse_2.toml")).expect("the row house's manifest");
    manifest.validate().expect("a valid manifest");
    // `rivitalo_brick_gable_lod0.glb`'s accessor bounds (one node, no transform)
    manifest.mesh_parts[0].imported_bounds = Some([[-15.69, 0.0, -7.72], [15.69, 8.8475, 7.72]]);
    ("kuopio".to_owned(), manifest, String::new())
}

/// The frozen asset `asset` (unqualified), its parts' bounds set.
#[cfg(any(test, feature = "test-support"))]
pub fn test_pack_manifest(asset: &str) -> AssetManifest {
    let id = format!("{TEST_PACK}:{asset}");
    test_pack_entries(&[id.as_str()], false).unwrap().remove(0).1
}

#[derive(serde::Deserialize)]
struct Kinds {
    assets: Vec<Kind>,
}

#[derive(serde::Deserialize)]
struct Kind {
    pack: String,
    manifest: String,
    bounds: HashMap<String, [[f32; 3]; 2]>,
}

/// The entries of a manifest mirror (`kinds`: `{"assets": [{"pack", "manifest", "bounds"}]}`, the
/// setback test versions' form and `metrum-game`'s mirror files) in its order: pack id, manifest
/// with its parts' imported bounds from the mirror, and no folder. `validate` checks each
/// manifest first.
pub fn mirrored_entries(
    kinds: &str,
    validate: bool,
) -> Result<Vec<(String, AssetManifest, String)>, String> {
    let kinds: Kinds = serde_json::from_str(kinds).map_err(|e| format!("kinds: {e}"))?;
    let mut entries = Vec::with_capacity(kinds.assets.len());
    for kind in kinds.assets {
        let mut manifest: AssetManifest =
            toml::from_str(&kind.manifest).map_err(|e| format!("kinds: {e}"))?;
        if validate {
            manifest
                .validate()
                .map_err(|e| format!("{}: {e:?}", manifest.asset_id))?;
        }
        for part in &mut manifest.mesh_parts {
            let bounds = kind.bounds.get(&part.name).ok_or_else(|| {
                format!("{}: no bounds for part {}", manifest.asset_id, part.name)
            })?;
            part.imported_bounds = Some(*bounds);
        }
        entries.push((kind.pack, manifest, String::new()));
    }
    Ok(entries)
}

/// The pack folders test and benchmark cities register, relative to the repository root, named
/// one by one (`godot/tests/city_packs.txt`, `TOOLS-57`): never every pack under a folder, so a
/// pack added beside them for a test (the frozen test pack) leaves the cities as they are. The
/// registry takes them in pack id order, the order one shared folder gave, so registry indices
/// are unchanged.
pub fn city_pack_folders() -> impl Iterator<Item = String> {
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../godot/tests/city_packs.txt"))
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|folder| format!("godot/{folder}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::authoring::glb_bounds::glb_bounds;
    use sha2::{Digest, Sha256};
    use std::path::{Path, PathBuf};

    fn godot() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot")
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    // A file's SHA-256, or for a Git LFS pointer stub the SHA-256 it names (its `oid`), so a
    // checkout without the LFS files gives the same digest (`tools/game.py`'s `content_sha256`).
    fn content_sha256(path: &Path) -> String {
        let bytes = std::fs::read(path).unwrap();
        if bytes.starts_with(b"version https://git-lfs.github.com/spec/v1")
            && let Some(oid) = String::from_utf8_lossy(&bytes)
                .lines()
                .find_map(|l| l.strip_prefix("oid sha256:").map(str::to_owned))
        {
            return oid;
        }
        hex(&Sha256::digest(&bytes))
    }

    fn files(root: &Path, prefix: &str, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(root.join(prefix)).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            if !crate::assets::bundled::seeds(&name) {
                continue;
            }
            let relative = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                files(root, &relative, out);
            } else if kind.is_file() {
                out.push(relative);
            }
        }
    }

    // `assets::bundled::folder_digest` with LFS stubs read through their oid.
    fn folder_digest(root: &Path) -> String {
        let mut found = Vec::new();
        files(root, "", &mut found);
        found.sort_unstable();
        let lines: String = found
            .iter()
            .map(|relative| format!("{}  {relative}\n", content_sha256(&root.join(relative))))
            .collect();
        hex(&Sha256::digest(lines.as_bytes()))
    }

    // The frozen pack and its bounds file are as `packs freeze` wrote them: a hand edit (or a
    // freeze whose digests were not committed) fails here. The same with or without LFS files.
    #[test]
    fn the_frozen_pack_matches_its_recorded_digests() {
        let tests = godot().join("tests");
        let mut lines = [
            format!("{}  lod0_bounds.txt\n", content_sha256(&tests.join("lod0_bounds.txt"))),
            format!("{}  mods/kuopio-test\n", folder_digest(&tests.join("mods/kuopio-test"))),
        ];
        lines.sort_by(|a, b| a[66..].cmp(&b[66..]));
        let recorded = std::fs::read_to_string(tests.join("frozen_pack.sha256")).unwrap();
        assert_eq!(
            lines.concat(),
            recorded,
            "godot/tests/mods/kuopio-test or lod0_bounds.txt changed by hand: refresh the frozen \
             pack only with `tools/game.py packs freeze`, as its own round"
        );
    }

    // The embedded list is the folder's assets and the freeze record's, and every part of every
    // frozen and bundled parking asset has its bounds.
    #[test]
    fn the_embedded_assets_are_the_frozen_folder() {
        let pack = godot().join("tests/mods/kuopio-test");
        let mut folder: Vec<String> = std::fs::read_dir(pack.join("assets"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        folder.sort();
        let mut embedded: Vec<String> = FROZEN.iter().map(|(id, _)| (*id).to_owned()).collect();
        let record: toml::Value =
            toml::from_str(&std::fs::read_to_string(pack.join("freeze.toml")).unwrap()).unwrap();
        let recorded: Vec<&str> =
            record["assets"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(recorded, embedded);
        embedded.sort();
        assert_eq!(folder, embedded);
        let pack_toml = std::fs::read_to_string(pack.join("pack.toml")).unwrap();
        assert_eq!(crate::assets::PackManifest::from_str(&pack_toml).unwrap().pack_id, TEST_PACK);
        let mut ids: Vec<String> = FROZEN.iter().map(|(id, _)| format!("{TEST_PACK}:{id}")).collect();
        ids.push("parking:building.parking.small_lot".into());
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        assert_eq!(test_pack_entries(&ids, false).unwrap().len(), FROZEN.len() + 1);
        assert_eq!(hillside_setback_entries().unwrap().len(), 7);
    }

    // Each bound is its LOD0 model's (`glb_bounds`, the game's import's reader) bit for bit,
    // where the model is checked out; an LFS stub is skipped (the digest test covers it).
    #[test]
    fn the_bounds_file_holds_each_lod0_models_bounds() {
        let bounds = bounds().unwrap();
        let folders = [
            (TEST_PACK, godot().join("tests/mods/kuopio-test/assets")),
            ("parking", godot().join("bootstrap/mods/parking/assets")),
        ];
        let (mut read, mut stubs) = (0, 0);
        for (pack, assets) in folders {
            for entry in std::fs::read_dir(&assets).unwrap() {
                let dir = entry.unwrap().path();
                let text = std::fs::read_to_string(dir.join("asset.toml")).unwrap();
                let manifest: AssetManifest = toml::from_str(&text).unwrap();
                let id = manifest.qualified_id(pack);
                for part in &manifest.mesh_parts {
                    let model = dir.join(&part.lods[0].file);
                    let recorded = bounds[&(id.as_str(), part.name.as_str())];
                    match glb_bounds(&model) {
                        Ok(read_bounds) => {
                            assert_eq!(
                                read_bounds.map(|c| c.map(f32::to_bits)),
                                recorded.map(|c| c.map(f32::to_bits)),
                                "{id} {}",
                                part.name
                            );
                            read += 1;
                        }
                        Err(_) if std::fs::read(&model).unwrap().starts_with(b"version https://git-lfs") => {
                            stubs += 1;
                        }
                        Err(error) => panic!("{id} {}: {error}", part.name),
                    }
                }
            }
        }
        assert_eq!(read + stubs, bounds.len(), "a bounds line names no part");
        eprintln!("TOOLS-57 bounds: {read} parts read from their models, {stubs} LFS stubs skipped");
    }
}

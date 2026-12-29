// SPDX-License-Identifier: GPL-3.0-or-later

//! The benchmark cities' stock (`TOOLS-57` TP3): the packs and the named assets of
//! `godot/tests/city_stock.txt` that every populated city registers, the `SIM-02` envelope's,
//! the timing tiers', K22's, the economy contract's and the routing benchmark's. A pack folder
//! without named assets registers whole; a named list keeps an asset frozen for a unit test out
//! of the cities, the `SIM-02` record and the timing baseline.

use std::collections::HashMap;
use std::path::Path;

use crate::assets::AssetManifest;
use crate::nodes::sim::core::state::SimCore;

/// One stock pack: its folder under the repository and the asset ids it registers (all when
/// empty).
pub(crate) struct StockPack {
    /// The pack folder, relative to the repository root (`godot/...`).
    pub folder: String,
    /// The asset ids registered from it, in the file's order; empty registers the whole pack.
    pub assets: Vec<String>,
}

/// The stock file's packs, in the file's order.
pub(crate) fn city_stock() -> Vec<StockPack> {
    parse(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../godot/tests/city_stock.txt"
    )))
}

// A folder a line, its asset ids indented under it; `#` lines are comments.
fn parse(text: &str) -> Vec<StockPack> {
    let mut packs: Vec<StockPack> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line.starts_with(char::is_whitespace) {
            let pack = packs.last_mut().expect("an asset id names the folder above it");
            pack.assets.push(trimmed.to_owned());
        } else {
            packs.push(StockPack {
                folder: format!("godot/{trimmed}"),
                assets: Vec::new(),
            });
        }
    }
    packs
}

/// The registry entries of the stock read from the checkout `repository`, in the registry's
/// order (pack id, then each pack's scan order): pack id, manifest, asset folder. Every part of
/// an asset the bounds file names (`godot/tests/lod0_bounds.txt`: the frozen pack's and the
/// bundled parking pack's) carries its LOD0 bounds, as the game's import gives them, so these
/// cities read no mesh; the vehicles have none. Refused when a pack does not scan cleanly, a
/// named asset is missing or a bounded asset's part has no bounds.
pub(crate) fn stock_entries(
    repository: &Path,
) -> Result<Vec<(String, AssetManifest, String)>, String> {
    let bounds = lod0_bounds(repository)?;
    let mut packs = Vec::new();
    for stock in city_stock() {
        let folder = repository.join(&stock.folder);
        let mut warnings = Vec::new();
        let mut pack = match crate::assets::scanner::scan_pack(&folder, &mut warnings) {
            Some(pack) if warnings.is_empty() => pack,
            _ => return Err(format!("stock pack {}: {warnings:?}", folder.display())),
        };
        if !stock.assets.is_empty() {
            if let Some(missing) = stock
                .assets
                .iter()
                .find(|id| !pack.assets.iter().any(|(manifest, _)| manifest.asset_id == **id))
            {
                return Err(format!("stock pack {} has no {missing}", folder.display()));
            }
            pack.assets
                .retain(|(manifest, _)| stock.assets.contains(&manifest.asset_id));
        }
        packs.push(pack);
    }
    packs.sort_by(|a, b| a.pack.pack_id.cmp(&b.pack.pack_id));
    let mut entries = Vec::new();
    for pack in packs {
        let pack_id = pack.pack.pack_id;
        for (mut manifest, dir) in pack.assets {
            let id = manifest.qualified_id(&pack_id);
            if bounds.keys().any(|(asset, _)| *asset == id) {
                for part in &mut manifest.mesh_parts {
                    let key = (id.clone(), part.name.clone());
                    let found = bounds.get(&key).ok_or_else(|| format!("{id}: no LOD0 bounds for part {}", part.name))?;
                    part.imported_bounds = Some(*found);
                }
            }
            entries.push((pack_id.clone(), manifest, dir));
        }
    }
    Ok(entries)
}

// Each part's LOD0 bounds, min and max corners, by (`pack:asset`, part).
type Lod0Bounds = HashMap<(String, String), [[f32; 3]; 2]>;

// The bounds file of the checkout: each part's LOD0 bounds by (`pack:asset`, part), from lines
// `pack:asset\tpart\tmin x y z\tmax x y z`; `#` lines are comments. O(lines).
fn lod0_bounds(repository: &Path) -> Result<Lod0Bounds, String> {
    let path = repository.join("godot/tests/lod0_bounds.txt");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = HashMap::new();
    for line in text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let corner = |field: &str| -> Result<[f32; 3], String> {
            let values: Vec<f32> = field
                .split(' ')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map_err(|e| format!("lod0_bounds.txt: '{line}': {e}"))?;
            values.try_into().map_err(|_| format!("lod0_bounds.txt: '{line}': three numbers a corner"))
        };
        let [asset, part, min, max] = line.split('\t').collect::<Vec<_>>()[..] else {
            return Err(format!("lod0_bounds.txt: '{line}': four fields"));
        };
        out.insert((asset.to_owned(), part.to_owned()), [corner(min)?, corner(max)?]);
    }
    Ok(out)
}

/// Replaces the registry with the stock ([`stock_entries`]) of the fixture checkout
/// (`use_fixture_repository`, else the build's own).
pub(crate) fn install_city_stock(core: &mut SimCore) {
    let entries = stock_entries(&crate::nodes::sim::core::scenario::fixture_repository())
        .unwrap_or_else(|error| panic!("{error}"));
    core.replace_asset_registry(entries);
}

/// The files the stock's snapshot key hashes beside the stock file: each pack's `pack.toml`
/// and the manifests (`json`, `toml`) of its named assets, or of the whole folder when none is
/// named.
#[cfg(test)]
pub(crate) fn stock_manifest_roots(repository: &Path) -> Vec<std::path::PathBuf> {
    city_stock()
        .into_iter()
        .flat_map(|stock| {
            let folder = repository.join(&stock.folder);
            if stock.assets.is_empty() {
                vec![folder]
            } else {
                let mut roots = vec![folder.join("pack.toml")];
                roots.extend(stock.assets.iter().map(|id| folder.join("assets").join(id)));
                roots
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stock_names_its_assets_under_their_folders() {
        let packs = parse("# c\ntests/mods/a\n    x.one\n    x.two\nbootstrap/mods/b\n");
        assert_eq!(packs.len(), 2);
        assert_eq!(packs[0].folder, "godot/tests/mods/a");
        assert_eq!(packs[0].assets, ["x.one", "x.two"]);
        assert!(packs[1].assets.is_empty());
    }

    #[test]
    fn the_checkouts_stock_registers_each_named_asset() {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let entries = stock_entries(&repository).unwrap();
        for stock in city_stock() {
            for id in &stock.assets {
                let named: Vec<_> = entries.iter().filter(|(_, m, _)| &m.asset_id == id).collect();
                assert_eq!(named.len(), 1, "{id}");
                // The frozen assets carry their LOD0 bounds, as the game's import gives them.
                assert!(named[0].1.mesh_parts.iter().all(|p| p.imported_bounds.is_some()), "{id}");
            }
        }
    }
}

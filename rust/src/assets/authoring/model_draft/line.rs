// SPDX-License-Identifier: GPL-3.0-or-later

//! Line drafts (`PARCEL-13` round P13v, `docs/parcels.md` section 21.5): a model whose facts
//! hold a `line` block (a fence's bay, post or gate) drafted as a prop asset with its
//! `[prop.line]`, by `metrum-asset line-draft`. The draft reads the version 4 sidecar as the
//! building draft does (`sidecar::Facts`, every listed hash checked), writes the asset folder
//! (`prop.boundary.<model>`: the manifest, the tiers, the textures, each with an import file
//! that keeps it raw) and a verbatim copy of the sidecar under the pack's `model_sources/`, so
//! a test proves every manifest is the draft of its facts. Never writes beside the model.
//! Runs once per command: O(file bytes) to hash and copy.
//!
//! **Yard props** (`PARCEL-13` round P13x, section 21.33): `metrum-asset yard-draft` drafts a
//! model of a back yard (a grill shelter, a playhouse, a swing, a trampoline) the same way, as
//! `prop.yard.<model>` with its `[prop.yard]` from the facts' footprint, variants and cutout. The
//! facts state no front, so the command says which models have one (`--front`). `--use set:slot`
//! drafts a lot prop (`PARCEL-92`): the same manifest with a `[[prop.yard.use]]` row for each.

use super::sidecar::{Facts, SidecarLine};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The asset id prefix of a drafted line piece.
pub(crate) const ID_PREFIX: &str = "prop.boundary.";
/// The asset id prefix of a drafted yard prop (round P13x).
pub(crate) const YARD_PREFIX: &str = "prop.yard.";
/// The tiers' camera bands, metres: the nearest from 0, each to the next's start, the last
/// open. A first set for a 2.5 m piece; the renderer's round owns them.
const TIER_STARTS_M: [f32; 4] = [0.0, 30.0, 100.0, 300.0];

// A number as the manifest writes it: the shortest form that reads back the same `f32`.
fn num(v: f64) -> String {
    format!("{:?}", v as f32)
}

// The family a model's name names: its first word (`verkkoaita_panel` -> `verkkoaita`).
fn family_of_name(name: &str) -> &str {
    name.split('_').next().unwrap_or(name)
}

// The display name: the words capitalised.
fn display(name: &str) -> String {
    (name.split('_'))
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The `asset.toml` the draft writes for a line piece's `facts`, of family `family` (none: the
/// model name's first word). Refused for facts without a `line` block or with a role the
/// contract does not take. O(the facts).
pub(crate) fn line_toml(facts: &Facts, family: Option<&str>) -> Result<String, String> {
    let line: &SidecarLine = facts
        .line
        .as_ref()
        .ok_or_else(|| format!("{}: the facts hold no line block", facts.name))?;
    if !matches!(line.role.as_str(), "bay" | "post" | "gate") {
        return Err(format!(
            "{}: line role {:?} is not bay, post or gate",
            facts.name, line.role
        ));
    }
    if line.joint_rule != "post" {
        return Err(format!(
            "{}: joint rule {:?}; the contract lays a post on every joint",
            facts.name, line.joint_rule
        ));
    }
    let family = family.unwrap_or_else(|| family_of_name(&facts.name));
    let mut t = String::new();
    let w = &mut t;
    let tags = format!("\"fence\", \"{family}\", \"{}\"", line.role);
    head(w, facts, ID_PREFIX, &tags, "boundary");
    let _ = writeln!(
        w,
        "\n[prop.line]\nfamily = \"{family}\"\nrole = \"{}\"",
        line.role
    );
    let _ = writeln!(w, "pitch_m = {}", num(line.pitch_m));
    let _ = writeln!(
        w,
        "scale_x = [{}, {}]",
        num(line.scale_x[0]),
        num(line.scale_x[1])
    );
    let _ = writeln!(w, "shear_max = {}", num(line.shear_max));
    let _ = writeln!(w, "post_diameter_m = {}", num(line.post_diameter_m));
    let _ = writeln!(w, "variants = {}", variants(facts));
    if let Some(gate) = &line.gate {
        let hand = match gate.leaf_side.as_str() {
            "+x" => "right",
            "-x" => "left",
            other => return Err(format!("{}: gate leaf_side {other:?}", facts.name)),
        };
        let park = gate.park_x[0].abs().max(gate.park_x[1].abs());
        let _ = writeln!(w, "\n[prop.line.gate]\nopening_m = {}", num(gate.opening_m));
        let _ = writeln!(w, "hand = \"{hand}\"\npark_m = {}", num(park));
    }
    cutout(w, facts, "[prop.line.cutout]");
    // the manifest must read back as a valid line piece
    t.parse::<crate::assets::AssetManifest>()
        .map_err(|e| format!("{}: the drafted manifest is refused: {e}", facts.name))?;
    Ok(t)
}

// The manifest's head: the id, the name, the tags, the tiers and the `[prop]` block.
fn head(w: &mut String, facts: &Facts, prefix: &str, tags: &str, category: &str) {
    let (min, max) = (facts.bounds.min, facts.bounds.max);
    let _ = writeln!(w, "asset_id = \"{prefix}{}\"", facts.name);
    let _ = writeln!(w, "display_name = \"{}\"", display(&facts.name));
    let _ = writeln!(w, "tags = [{tags}]");
    for (i, lod) in facts.lods.iter().enumerate() {
        let _ = writeln!(w, "\n[[lods]]\nfile = \"{}\"", lod.file);
        let _ = writeln!(
            w,
            "distance_min_m = {}",
            num(TIER_STARTS_M[i.min(3)].into())
        );
        if let Some(next) = TIER_STARTS_M
            .get(i + 1)
            .filter(|_| i + 1 < facts.lods.len())
        {
            let _ = writeln!(w, "distance_max_m = {}", num((*next).into()));
        }
    }
    let _ = writeln!(w, "\n[prop]\ncategory = \"{category}\"");
    let _ = writeln!(
        w,
        "bounding_size_m = [{}, {}, {}]",
        num(max[0] - min[0]),
        num(max[1] - min[1]),
        num(max[2] - min[2])
    );
    let _ = writeln!(
        w,
        "snap_mode = \"free\"\nterrain_behavior = \"conform_to_surface\""
    );
}

// The variants as a TOML array: the default first, then the others in the facts' order.
fn variants(facts: &Facts) -> String {
    let mut variants: Vec<&str> = vec![facts.default_variant.as_str()];
    variants.extend(
        (facts.variants.iter())
            .map(|v| v.id.as_str())
            .filter(|id| *id != facts.default_variant),
    );
    let quoted: Vec<String> = variants.iter().map(|v| format!("\"{v}\"")).collect();
    format!("[{}]", quoted.join(", "))
}

// The cutout's block under `table`, when the facts hold one.
fn cutout(w: &mut String, facts: &Facts, table: &str) {
    if let Some(cutout) = &facts.cutout {
        let _ = writeln!(w, "\n{table}\nfile = \"{}\"", cutout.file);
        let _ = writeln!(w, "alpha_cutoff = {}", num(cutout.alpha_cutoff));
        let _ = writeln!(w, "coverage = {}", num(cutout.coverage));
        let pair = |p: [f64; 2]| format!("[{}, {}]", num(p[0]), num(p[1]));
        let _ = writeln!(w, "texels_per_m = {}", pair(cutout.texels_per_m));
        let _ = writeln!(w, "cell_m = {}", pair(cutout.cell_m));
    }
}

/// The `asset.toml` the draft writes for a yard prop's `facts` (round P13x): `prop.yard.<model>`
/// with its `[prop.yard]` (the facts' footprint, `front` as the command says, the variants with
/// the default first) and the cutout as `[prop.yard.cutout]`. Refused for facts with a line
/// block, without a footprint, or whose manifest is not a valid yard prop (under 13 m along every
/// axis). `lamp`, `height:offset:heads`, writes its `lamp` (`PARCEL-94`), and each of `uses`,
/// `set:slot`, a `[[prop.yard.use]]` row (`PARCEL-92`); one the contract refuses is refused with
/// the manifest's message. O(the facts).
pub(crate) fn yard_toml(facts: &Facts, front: bool, lamp: Option<&str>, uses: &[&str]) -> Result<String, String> {
    if facts.line.is_some() {
        return Err(format!("{}: the facts hold a line block (line-draft)", facts.name));
    }
    let mut t = String::new();
    let w = &mut t;
    head(w, facts, YARD_PREFIX, "\"yard\"", "yard");
    let points: Vec<String> = (facts.footprint.iter())
        .map(|p| format!("[{}, {}]", num(p[0]), num(p[1])))
        .collect();
    let _ = writeln!(w, "\n[prop.yard]\nfootprint = [{}]", points.join(", "));
    let _ = writeln!(w, "front = {front}");
    let _ = writeln!(w, "variants = {}", variants(facts));
    if let Some(lamp) = lamp {
        let [height, offset, heads] = (lamp.split(':').collect::<Vec<_>>().try_into())
            .map_err(|_| format!("--lamp {lamp}: say height:offset:heads"))?;
        let _ = writeln!(w, "lamp = {{ height_m = {height}, offset_m = {offset}, count = {heads} }}");
    }
    cutout(w, facts, "[prop.yard.cutout]");
    for row in uses {
        let (set, slot) = row
            .split_once(':')
            .ok_or_else(|| format!("--use {row}: say set:slot"))?;
        let _ = writeln!(w, "\n[[prop.yard.use]]\nset = {set:?}\nslot = {slot:?}");
    }
    let manifest = t
        .parse::<crate::assets::AssetManifest>()
        .map_err(|e| format!("{}: the drafted manifest is refused: {e}", facts.name))?;
    if manifest.prop_yard().is_none() {
        return Err(format!("{}: the drafted manifest holds no [prop.yard]", facts.name));
    }
    Ok(t)
}

/// The sidecars under `path`: the `<model>/export/<model>.model.json` of a model folder, or of
/// every model folder directly under a folder of models, sorted by path. O(folder entries).
pub(crate) fn sidecars(path: &Path) -> Result<Vec<PathBuf>, String> {
    let own = |dir: &Path| {
        let name = dir.file_name()?.to_str()?;
        let file = dir.join("export").join(format!("{name}.model.json"));
        file.is_file().then_some(file)
    };
    if let Some(file) = own(path) {
        return Ok(vec![file]);
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .filter_map(|e| own(&e.ok()?.path()))
        .collect();
    found.sort();
    Ok(found)
}

// The files the asset folder takes from the export folder: the tiers, the shared maps and every
// variant's albedo and cutout. The preview stays with the model.
fn asset_files(facts: &Facts) -> Vec<&str> {
    let files = facts.hashed_files();
    let (_, export) = files.split_last().expect("the preview is always listed");
    export.iter().map(|(file, _)| *file).collect()
}

/// What a draft makes of a model's facts.
pub(crate) enum DraftKind<'a> {
    /// A line piece (`line-draft`), of the family named or its name's first word.
    Line(Option<&'a str>),
    /// A yard prop (`yard-draft`, round P13x), with a front or not, a lamp's
    /// `height:offset:heads` (`PARCEL-94`), and a lot prop's uses as `set:slot` (`PARCEL-92`).
    Yard(bool, Option<&'a str>, &'a [&'a str]),
}

/// Drafts the line piece or yard prop of `sidecar` into the pack folder `pack`
/// (`assets/<id>/` and `model_sources/<model>.model.json`), or only reports with `dry_run`.
/// Refused when the facts are not a clean piece's of that kind or a listed file's hash
/// differs. Returns the report line: the asset id, its role (a yard prop's: `yard`) and the
/// files. O(file bytes).
pub(crate) fn draft(
    sidecar: &Path,
    pack: &Path,
    kind: DraftKind<'_>,
    dry_run: bool,
) -> Result<Value, String> {
    let text = std::fs::read_to_string(sidecar)
        .map_err(|e| format!("cannot read sidecar {}: {e}", sidecar.display()))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|e| format!("sidecar is not JSON: {e}"))?;
    let facts = Facts::from_value(value)?;
    if facts.source.dirty {
        return Err(format!("{}: exported from a dirty models tree", facts.name));
    }
    let export = sidecar.parent().ok_or("the sidecar has no folder")?;
    facts.verify_files(export)?;
    let (toml, prefix) = match kind {
        DraftKind::Line(family) => (line_toml(&facts, family)?, ID_PREFIX),
        DraftKind::Yard(front, lamp, uses) => (yard_toml(&facts, front, lamp, uses)?, YARD_PREFIX),
    };
    let id = format!("{prefix}{}", facts.name);
    let files = asset_files(&facts);
    if !dry_run {
        let dir = pack.join("assets").join(&id);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for file in &files {
            std::fs::copy(export.join(file), dir.join(file)).map_err(|e| format!("{file}: {e}"))?;
            // read raw by the renderer's loader, never imported (`TOOLS-15`)
            std::fs::write(
                dir.join(format!("{file}.import")),
                "[remap]\n\nimporter=\"keep\"\n",
            )
            .map_err(|e| format!("{file}.import: {e}"))?;
        }
        std::fs::write(dir.join("asset.toml"), &toml).map_err(|e| e.to_string())?;
        let sources = pack.join("model_sources");
        std::fs::create_dir_all(&sources).map_err(|e| e.to_string())?;
        std::fs::write(sources.join(format!("{}.model.json", facts.name)), &text)
            .map_err(|e| e.to_string())?;
    }
    let role = facts.line.as_ref().map_or("yard", |l| l.role.as_str());
    Ok(json!({"asset": id, "role": role, "files": files, "written": !dry_run}))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bar P13v-5: every manifest of the fence test pack is the draft of the facts kept beside
    /// it (`model_sources/`), and the pack's family makes a fence.
    #[test]
    fn the_fence_pack_is_the_draft_of_its_facts() {
        let pack =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot/tests/mods/verkkoaita-fence");
        let mut sources: Vec<PathBuf> = std::fs::read_dir(pack.join("model_sources"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        sources.sort();
        assert_eq!(sources.len(), 7);
        let mut manifests = Vec::new();
        for path in &sources {
            let facts = Facts::from_value(
                serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap(),
            )
            .unwrap();
            let toml = line_toml(&facts, None).unwrap();
            let id = format!("{ID_PREFIX}{}", facts.name);
            let written =
                std::fs::read_to_string(pack.join("assets").join(&id).join("asset.toml")).unwrap();
            assert_eq!(written, toml, "{id}");
            manifests.push((id, toml.parse::<crate::assets::AssetManifest>().unwrap()));
        }
        let members: Vec<(&str, &crate::assets::AssetManifest)> =
            manifests.iter().map(|(id, m)| (id.as_str(), m)).collect();
        assert_eq!(crate::assets::family_issues(&members), Vec::<String>::new());
        let family = crate::assets::family_of(&members).unwrap();
        assert_eq!(
            (
                family.pitch_mm,
                family.scale_permille,
                family.shear_permille
            ),
            (2_500, [800, 1_200], 150)
        );
        assert_eq!(family.post_radius_mm, 33);
        assert_eq!(family.gates.len(), 4);
    }

    /// Bar P13x-1: every manifest of the yard props' test pack is the draft of the facts kept
    /// beside it (`model_sources/`, `yard-draft`), the grill shelter and the playhouse drafted
    /// with a front (`--front`: the facts state none), and every one a valid yard prop. Facts
    /// with a line block are not a yard prop's.
    #[test]
    fn the_yard_pack_is_the_draft_of_its_facts() {
        let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../godot/tests/mods/yard-props");
        let mut sources: Vec<PathBuf> = std::fs::read_dir(pack.join("model_sources"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        sources.sort();
        assert_eq!(sources.len(), 4);
        let read = |path: &Path| {
            Facts::from_value(serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap())
                .unwrap()
        };
        for path in &sources {
            let facts = read(path);
            let front = matches!(facts.name.as_str(), "grillikatos" | "leikkimokki");
            let toml = yard_toml(&facts, front, None, &[]).unwrap();
            let id = format!("{YARD_PREFIX}{}", facts.name);
            let written =
                std::fs::read_to_string(pack.join("assets").join(&id).join("asset.toml")).unwrap();
            assert_eq!(written, toml, "{id}");
            let manifest = toml.parse::<crate::assets::AssetManifest>().unwrap();
            let yard = manifest.prop_yard().unwrap();
            assert_eq!(yard.cutout.is_some(), facts.name == "trampoliini", "{id}");
        }
        let fence = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../godot/tests/mods/verkkoaita-fence/model_sources/verkkoaita_post.model.json");
        assert!(yard_toml(&read(&fence), false, None, &[]).is_err());
        // `--use` (`PARCEL-92`): a row each after the block, the check naming a slot it does not know
        let swing = read(&pack.join("model_sources/pihakeinu.model.json"));
        let plain = yard_toml(&swing, true, None, &[]).unwrap();
        let lot = yard_toml(&swing, true, None, &["shop:island", "grocery:street_corner"]).unwrap();
        assert_eq!(
            lot.strip_prefix(&plain),
            Some(
                "\n[[prop.yard.use]]\nset = \"shop\"\nslot = \"island\"\n\
                 \n[[prop.yard.use]]\nset = \"grocery\"\nslot = \"street_corner\"\n"
            )
        );
        let manifest = lot.parse::<crate::assets::AssetManifest>().unwrap();
        assert!(manifest.prop_yard().unwrap().is_lot_prop());
        // `--lamp` (`PARCEL-94`)
        let lit = yard_toml(&swing, true, Some("1.5:0.4:2"), &[]).unwrap();
        assert!(lit.contains("\nlamp = { height_m = 1.5, offset_m = 0.4, count = 2 }\n"), "{lit}");
        for (lamp, says) in [("1.5", "say height:offset:heads"), ("9:0:1", "height_m")] {
            let error = yard_toml(&swing, true, Some(lamp), &[]).unwrap_err();
            assert!(error.contains(says), "{error}");
        }
        for (row, says) in [("shop:roof", "unknown variant `roof`"), ("shop", "say set:slot")] {
            let error = yard_toml(&swing, true, None, &[row]).unwrap_err();
            assert!(error.contains(says), "{error}");
        }
    }
}

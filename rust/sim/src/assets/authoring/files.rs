// SPDX-License-Identifier: GPL-3.0-or-later

//! Asset-local filesystem operations: dependency planning and transactional publication.
//! Work is O(files + bytes copied), plus ordered-map insertion O(F log F); no city scans.
//! File writes are deliberately sequential to keep publication/rollback ordering explicit.

use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
pub(crate) const MAX_DRAFT_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) type Files = BTreeMap<PathBuf, PathBuf>;

/// Makes the folder and `pack.toml` of a new pack `id` under `mods`. Fails when the pack has a
/// manifest already.
pub fn create_pack(mods: &Path, id: &str, name: &str, author: &str) -> Result<(), String> {
    // No licence is assumed for the author: it stays empty until set in Pack settings.
    let manifest = crate::assets::pack::manifest_toml(id, name, "0.1.0", author, "");
    crate::assets::PackManifest::from_str(&manifest).map_err(|e| e.to_string())?;
    let directory = mods.join(id);
    if directory.is_symlink() {
        return Err("Pack directory cannot be a symbolic link".into());
    }
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let path = directory.join("pack.toml");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| e.to_string())?;
    if let Err(error) = file
        .write_all(manifest.as_bytes())
        .and_then(|_| file.sync_all())
    {
        let _ = fs::remove_file(path);
        return Err(error.to_string());
    }
    Ok(())
}

/// Resolve an installed pack folder whose manifest is a regular file, never through links.
pub fn pack_directory(mods: &Path, pack: &str) -> Result<PathBuf, String> {
    let directory = mods.join(pack);
    let manifest = directory.join("pack.toml");
    if !crate::assets::is_valid_pack_id(pack)
        || mods.is_symlink()
        || directory.is_symlink()
        || manifest.is_symlink()
        || !manifest.is_file()
    {
        return Err(format!("'{pack}' is not an installed user pack"));
    }
    Ok(directory)
}

/// Resolve an installed pack that may be moved to Trash. Bundled packs are refused: startup
/// seeds them back whenever they are missing, so they are disabled instead.
pub fn removal_target(
    mods: &Path,
    pack: &str,
    bundled: &[String],
) -> Result<PathBuf, String> {
    if bundled.iter().any(|id| id == pack) {
        return Err(format!(
            "'{pack}' is bundled with the game and comes back at startup; disable it instead"
        ));
    }
    pack_directory(mods, pack)
}

/// Validate and atomically replace a pack's editable metadata.
pub fn update_pack(
    mods: &Path,
    pack: &str,
    settings: &crate::assets::pack::PackSettings,
) -> Result<(), String> {
    let path = pack_directory(mods, pack)?.join("pack.toml");
    let source = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let text = crate::assets::pack::rewrite_manifest(&source, settings)?;
    write_atomic(&path, text.as_bytes()).map_err(|e| format!("pack.toml was not changed: {e}"))
}

/// Write beside `path`, sync, then rename over it, so readers see old or new bytes only.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let temporary = parent.join(format!(".write-{}.tmp", token()));
    let result = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|_| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub(crate) fn token() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    )
}

/// The folder of an installed asset, never through a symbolic link or out of `mods`.
pub fn asset_directory(mods: &Path, pack: &str, asset: &str) -> Result<PathBuf, String> {
    if !crate::assets::is_valid_pack_id(pack) || !crate::assets::is_valid_asset_id(asset) {
        return Err("Invalid asset identity".into());
    }
    let mut path = mods.to_owned();
    for component in ["", pack, "assets", asset] {
        path.push(component);
        if path.is_symlink() || !path.is_dir() {
            return Err("Asset location is missing or uses a symbolic link".into());
        }
    }
    let root = mods.canonicalize().map_err(|e| e.to_string())?;
    let target = path.canonicalize().map_err(|e| e.to_string())?;
    if !target.starts_with(root)
        || !target.join("asset.toml").is_file()
        || target.join("asset.toml").is_symlink()
    {
        return Err("Not a user asset directory".into());
    }
    Ok(target)
}

/// The folder of an asset that may go to the trash: writable, and holding none of the files in
/// `protected`, which an open document still uses.
pub fn trash_target(
    mods: &Path,
    pack: &str,
    asset: &str,
    protected: &[PathBuf],
) -> Result<PathBuf, String> {
    let target = asset_directory(mods, pack, asset)?;
    if target
        .metadata()
        .map_err(|e| e.to_string())?
        .permissions()
        .readonly()
        || target
            .parent()
            .ok_or("Missing asset parent")?
            .metadata()
            .map_err(|e| e.to_string())?
            .permissions()
            .readonly()
    {
        return Err("This asset is read-only".into());
    }
    for source in protected {
        if source.starts_with(&target)
            || source.canonicalize().is_ok_and(|p| p.starts_with(&target))
        {
            return Err("This asset is used by the open document or its undo history. Close that document before moving it to Trash.".into());
        }
    }
    Ok(target)
}

/// Copies an installed asset into `workspace` as a draft of asset `id` in the existing pack
/// `destination_pack`, and returns the copy's folder.
pub fn working_copy(
    mods: &Path,
    pack: &str,
    asset: &str,
    destination_pack: &str,
    id: &str,
    workspace: &Path,
) -> Result<PathBuf, String> {
    let source = asset_directory(mods, pack, asset)?;
    if !crate::assets::is_valid_pack_id(destination_pack) || !crate::assets::is_valid_asset_id(id) {
        return Err("Invalid destination identity".into());
    }
    let destination = mods.join(destination_pack);
    if destination.is_symlink()
        || destination.join("assets").is_symlink()
        || !destination.join("pack.toml").is_file()
        || destination.join("pack.toml").is_symlink()
    {
        return Err("Choose an existing writable user pack".into());
    }
    if destination
        .metadata()
        .map_err(|e| e.to_string())?
        .permissions()
        .readonly()
        || (destination.join("assets").exists()
            && destination
                .join("assets")
                .metadata()
                .map_err(|e| e.to_string())?
                .permissions()
                .readonly())
    {
        return Err("The destination pack is read-only".into());
    }
    let proposed = destination.join("assets").join(id);
    if proposed.exists() || proposed.is_symlink() {
        return Err("The destination asset ID is already in use".into());
    }
    if workspace.ancestors().any(Path::is_symlink) {
        return Err("Working-copy storage cannot use symbolic links".into());
    }
    fs::create_dir_all(workspace).map_err(|e| e.to_string())?;
    let mut stage = Stage {
        path: workspace.join(format!("copy-{}", token())),
        preserve: true,
    };
    fs::create_dir(&stage.path).map_err(|e| e.to_string())?;
    stage.preserve = false;
    copy_directory(&source, &stage.path)?;
    // Pack-level author/licence data must travel with a copy into a different pack.
    let pack_manifest = mods.join(pack).join("pack.toml");
    if pack_manifest.is_symlink() {
        return Err("Source pack manifest cannot be a symbolic link".into());
    }
    let credits = stage.path.join("attribution");
    fs::create_dir_all(&credits).map_err(|e| e.to_string())?;
    let mut credit = credits.join(format!("{pack}.toml"));
    while credit.exists() {
        if credit.is_file() && same_contents(&pack_manifest, &credit)? {
            break;
        }
        credit = credits.join(format!("{pack}-{}.toml", token()));
    }
    if !credit.exists() {
        fs::copy(pack_manifest, credit).map_err(|e| e.to_string())?;
    }
    stage.preserve = true;
    Ok(stage.path.clone())
}

/// Enumerate copied credits deterministically for draft references and staged publication.
pub fn attribution_files(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    fn collect(
        root: &Path,
        directory: &Path,
        files: &mut Vec<(String, PathBuf)>,
    ) -> Result<(), String> {
        for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            if path.is_symlink() {
                return Err("Attribution cannot use symbolic links".into());
            }
            if path.is_dir() {
                collect(root, &path, files)?;
            } else if path.is_file() {
                let relative = path
                    .strip_prefix(root)
                    .map_err(|e| e.to_string())?
                    .to_string_lossy()
                    .replace('\\', "/");
                files.push((relative, path));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    collect(root, &root.join("attribution"), &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// Whether `path` is relative, uses `/` and has no empty, `.` or `..` part.
pub fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains([':', '\\'])
        && !Path::new(path).is_absolute()
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// The JSON of a `.gltf` file, or of a `.glb` file after its header is checked.
pub fn read_gltf(path: &Path) -> Result<Value, String> {
    let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut json = String::new();
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("glb"))
    {
        let mut header = [0u8; 20];
        file.read_exact(&mut header).map_err(|e| e.to_string())?;
        let word = |index| u32::from_le_bytes(header[index..index + 4].try_into().unwrap());
        let total = file.metadata().map_err(|e| e.to_string())?.len();
        if word(0) != 0x46546c67
            || word(4) != 2
            || u64::from(word(8)) != total
            || total < 20
            || u64::from(word(12)) > total - 20
            || word(16) != 0x4e4f534a
        {
            return Err(format!("Invalid GLB header: {}", path.display()));
        }
        file.take(u64::from(word(12)))
            .read_to_string(&mut json)
            .map_err(|e| e.to_string())?;
    } else {
        file.read_to_string(&mut json).map_err(|e| e.to_string())?;
    }
    serde_json::from_str::<Value>(&json)
        .map_err(|e| e.to_string())
        .and_then(|value| {
            if value.is_object() {
                Ok(value)
            } else {
                Err("glTF must be a JSON object".into())
            }
        })
}

pub(crate) fn decode_uri(uri: &str) -> Result<String, String> {
    let mut bytes = Vec::with_capacity(uri.len());
    let mut input = uri.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let hex = |b: u8| (b as char).to_digit(16).map(|n| n as u8);
            let high = input
                .next()
                .and_then(hex)
                .ok_or("Invalid dependency URI escape")?;
            let low = input
                .next()
                .and_then(hex)
                .ok_or("Invalid dependency URI escape")?;
            bytes.push(high * 16 + low);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

fn same_contents(a: &Path, b: &Path) -> Result<bool, String> {
    let mut a = File::open(a).map_err(|e| e.to_string())?;
    let mut b = File::open(b).map_err(|e| e.to_string())?;
    if a.metadata().map_err(|e| e.to_string())?.len()
        != b.metadata().map_err(|e| e.to_string())?.len()
    {
        return Ok(false);
    }
    let mut left = [0; 8192];
    let mut right = [0; 8192];
    loop {
        let count = a.read(&mut left).map_err(|e| e.to_string())?;
        if count == 0 {
            return Ok(true);
        }
        b.read_exact(&mut right[..count])
            .map_err(|e| e.to_string())?;
        if left[..count] != right[..count] {
            return Ok(false);
        }
    }
}

fn add_file(files: &mut Files, relative: &str, source: &Path) -> Result<(), String> {
    if !safe_relative(relative) || matches!(relative, "asset.toml" | "pack.toml") {
        return Err(format!("Unsafe or reserved asset filename: {relative}"));
    }
    if !source.is_file() {
        return Err(format!("Missing referenced file: {}", source.display()));
    }
    let destination = PathBuf::from(relative);
    if let Some(previous) = files.get(&destination)
        && previous != source
        && !same_contents(previous, source)?
    {
        return Err(format!(
            "Different source files would overwrite '{relative}'. Rename/repack them first."
        ));
    }
    files.insert(destination, source.to_owned());
    Ok(())
}

fn collect_textures(files: &mut Files, source: &Path, relative: &Path) -> Result<(), String> {
    if !source.exists() {
        return Ok(());
    }
    if source.is_symlink() {
        return Err(format!(
            "Texture directory cannot be a symbolic link: {}",
            source.display()
        ));
    }
    for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let destination = relative.join(entry.file_name());
        if entry.path().is_dir() {
            collect_textures(files, &entry.path(), &destination)?;
        } else {
            add_file(files, &destination.to_string_lossy(), &entry.path())?;
        }
    }
    Ok(())
}

/// The files to publish, by path in the asset folder: `models` with the images and buffers they
/// name, then `extras`.
pub fn plan(
    models: &[(String, PathBuf)],
    extras: &[(String, PathBuf)],
) -> Result<Files, String> {
    let mut files = Files::new();
    for (relative, source) in models {
        add_file(&mut files, relative, source)?;
        let source_dir = source.parent().ok_or("Model has no parent directory")?;
        let destination_dir = Path::new(relative).parent().unwrap_or(Path::new(""));
        if source
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("fbx"))
        {
            for folder in ["Textures", "textures"] {
                collect_textures(
                    &mut files,
                    &source_dir.join(folder),
                    &destination_dir.join(folder),
                )?;
            }
        } else {
            let gltf = read_gltf(source)?;
            for collection in ["images", "buffers"] {
                let Some(entries) = gltf.get(collection) else {
                    continue;
                };
                for entry in entries
                    .as_array()
                    .ok_or("glTF dependency collection must be an array")?
                {
                    let Some(uri) = entry.get("uri") else {
                        continue;
                    };
                    let uri = uri.as_str().ok_or("glTF dependency URI must be a string")?;
                    if uri.is_empty() || uri.starts_with("data:") {
                        continue;
                    }
                    let decoded = decode_uri(uri)?;
                    if !safe_relative(&decoded) {
                        return Err(format!(
                            "Dependency must stay inside the asset folder: {decoded}"
                        ));
                    }
                    add_file(
                        &mut files,
                        &destination_dir.join(&decoded).to_string_lossy(),
                        &source_dir.join(&decoded),
                    )?;
                }
            }
        }
    }
    for (relative, source) in extras {
        add_file(&mut files, relative, source)?;
    }
    Ok(files)
}

fn copy_directory(source: &Path, target: &Path) -> Result<(), String> {
    if source.is_symlink() {
        return Err(format!(
            "Cannot publish through a symbolic link: {}",
            source.display()
        ));
    }
    fs::create_dir_all(target).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            return Err(format!(
                "Cannot preserve symbolic link: {}",
                entry.path().display()
            ));
        }
        if kind.is_dir() {
            copy_directory(&entry.path(), &target.join(entry.file_name()))?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target.join(entry.file_name())).map_err(|e| e.to_string())?;
        } else {
            return Err("Asset contains a non-regular file".into());
        }
    }
    Ok(())
}

struct Stage {
    path: PathBuf,
    preserve: bool,
}
impl Drop for Stage {
    fn drop(&mut self) {
        if !self.preserve
            && let Err(error) = fs::remove_dir_all(&self.path)
        {
            crate::debug_log!(
                "asset-editor",
                "Could not remove staging directory {}: {error}",
                self.path.display()
            );
        }
    }
}

/// Writes the asset `asset_id` with `files` and both manifests into the pack folder `output`. The
/// files are staged beside it first, so a failure leaves the published asset as it was.
pub fn publish(
    output: &Path,
    asset_id: &str,
    files: &Files,
    asset_toml: &str,
    pack_toml: &str,
) -> Result<(), String> {
    if !crate::assets::is_valid_asset_id(asset_id) {
        return Err("Invalid asset ID".into());
    }
    let manifest = crate::assets::AssetManifest::from_str(asset_toml).map_err(|e| e.to_string())?;
    let assets = output.join("assets");
    if output.is_symlink() || assets.is_symlink() {
        return Err("Pack directories cannot be symbolic links".into());
    }
    fs::create_dir_all(&assets).map_err(|e| e.to_string())?;
    let mut stage = Stage {
        path: output.join(format!(".stage-{}", token())),
        preserve: true,
    };
    fs::create_dir(&stage.path).map_err(|e| e.to_string())?;
    stage.preserve = false;
    // The plan is the complete asset: files a previous publication used but this one does
    // not are dropped, never carried forward. Sources may live in `target`, which stays
    // intact until the staged copy is complete.
    let staged = stage.path.join("asset");
    let target = assets.join(asset_id);
    if target.is_symlink() {
        return Err(format!(
            "Cannot publish through a symbolic link: {}",
            target.display()
        ));
    }
    fs::create_dir(&staged).map_err(|e| e.to_string())?;
    for (relative, source) in files {
        let destination = staged.join(relative);
        fs::create_dir_all(destination.parent().ok_or("Missing dependency parent")?)
            .map_err(|e| e.to_string())?;
        fs::copy(source, destination).map_err(|e| e.to_string())?;
    }
    fs::write(staged.join("asset.toml"), asset_toml).map_err(|e| e.to_string())?;
    // Share archives package exactly what the manifest references; publishing anything
    // else would make the installed asset disagree with its exported copy.
    if !crate::assets::archive::asset_files(&manifest, &staged)?
        .keys()
        .eq(files.keys())
    {
        return Err("Planned files do not match the files the manifest references".into());
    }
    let pack = output.join("pack.toml");
    let created_pack = match OpenOptions::new().write(true).create_new(true).open(&pack) {
        Ok(mut file) => {
            if let Err(error) = file
                .write_all(pack_toml.as_bytes())
                .and_then(|_| file.sync_all())
            {
                let _ = fs::remove_file(&pack);
                return Err(error.to_string());
            }
            true
        }
        Err(error)
            if error.kind() == std::io::ErrorKind::AlreadyExists
                && pack.is_file()
                && !pack.is_symlink() =>
        {
            false
        }
        Err(error) => return Err(format!("Cannot publish pack manifest: {error}")),
    };
    let backup = stage.path.join("previous");
    let had_target = target.exists();
    let result = (|| {
        if had_target {
            fs::rename(&target, &backup).map_err(|e| e.to_string())?;
        }
        if let Err(error) = fs::rename(&staged, &target) {
            if had_target && let Err(restore) = fs::rename(&backup, &target) {
                stage.preserve = true;
                return Err(format!(
                    "Publish failed ({error}); restore failed ({restore}). Previous asset preserved at {}",
                    backup.display()
                ));
            }
            return Err(error.to_string());
        }
        Ok(())
    })();
    if result.is_err() && created_pack {
        let _ = fs::remove_file(pack);
    }
    result
}

/// Writes an editor draft in one step: the file is the old one or the new one, never a part.
pub fn save_draft(path: &Path, payload: &str) -> Result<(), String> {
    if payload.len() as u64 > MAX_DRAFT_BYTES {
        return Err("Draft exceeds the 64 MiB metadata limit".into());
    }
    let parent = path.parent().ok_or("Choose a draft file")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    write_atomic(path, payload.as_bytes())
        .map_err(|e| format!("Draft was not saved; previous file unchanged: {e}"))
}

/// Reads an editor draft of at most 64 MiB.
pub fn load_draft(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut payload = String::new();
    file.take(MAX_DRAFT_BYTES + 1)
        .read_to_string(&mut payload)
        .map_err(|e| e.to_string())?;
    if payload.len() as u64 > MAX_DRAFT_BYTES {
        return Err("Draft exceeds the 64 MiB metadata limit".into());
    }
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("metrum-authoring-{}", token()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn write(&self, relative: &str, data: &str) -> PathBuf {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, data).unwrap();
            path
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn prop_manifest(name: &str) -> String {
        format!(
            "asset_id = \"prop.test\"\ndisplay_name = \"{name}\"\n[prop]\ncategory = \"test\"\n\
             bounding_size_m = [1.0, 1.0, 1.0]\nsnap_mode = \"free\"\nterrain_behavior = \"flat_ground\"\n\
             [[lods]]\nfile = \"model.gltf\"\ndistance_min_m = 0.0\n"
        )
    }

    #[test]
    fn new_pack_states_no_licence() {
        let fixture = Fixture::new();
        let mods = fixture.0.join("mods");
        create_pack(&mods, "new-pack", "New", "Author").unwrap();
        let text = fs::read_to_string(mods.join("new-pack/pack.toml")).unwrap();
        assert_eq!(crate::assets::PackManifest::from_str(&text).unwrap().license, "");
    }

    #[test]
    fn only_installed_user_packs_can_be_removed() {
        let fixture = Fixture::new();
        fixture.write("mods/user-pack/pack.toml", "");
        fixture.write("mods/kenney/pack.toml", "");
        let mods = fixture.0.join("mods");
        let bundled = ["kenney".to_owned()];
        assert_eq!(
            removal_target(&mods, "user-pack", &bundled).unwrap(),
            mods.join("user-pack")
        );
        assert!(
            removal_target(&mods, "kenney", &bundled)
                .unwrap_err()
                .contains("bundled")
        );
        assert!(removal_target(&mods, "absent", &bundled).is_err());
        assert!(removal_target(&mods, "../mods", &bundled).is_err());
    }

    #[test]
    fn colour_scheme_discovery_is_read_only_and_sorted() {
        use crate::assets::authoring::colours;
        let fixture = Fixture::new();
        let red = fixture.write("house_albedo_red.png", "candidate only");
        fixture.write("house_albedo_blue.png", "candidate only");
        fixture.write("other_albedo_green.png", "unrelated");
        let model = fixture.write(
            "house.gltf",
            r#"{
            "materials": [{"name":"walls","pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],
            "textures":[{"source":0}], "images":[{"uri":"house_albedo_red.png"}]
        }"#,
        );
        let before = fs::read_to_string(&model).unwrap();
        let materials = colours::materials(&model).unwrap();
        assert_eq!(
            colours::resolve("walls", &materials)
                .unwrap()
                .albedo
                .as_ref(),
            Some(&red)
        );
        let candidates = colours::discover(&red).unwrap();
        assert_eq!(
            candidates.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["blue", "red"]
        );
        assert_eq!(fs::read_to_string(&model).unwrap(), before);
        assert_eq!(plan(&[("house.gltf".into(), model)], &[]).unwrap().len(), 2);
    }

    #[test]
    fn colour_scheme_dependencies_cover_parts_and_lods_without_duplicate_textures() {
        use crate::assets::authoring::colours;
        let fixture = Fixture::new();
        let model = fixture.write("near.gltf", r#"{"materials":[{"name":"walls"}]}"#);
        let far = fixture.write("far.gltf", r#"{"materials":[{"name":"simplified"}]}"#);
        let red = fixture.write("red.png", "dependency fixture; decoding is a bridge test");
        let mut state = serde_json::json!({
            "params": {
                "mesh_parts": [
                    {"name":"house", "lods":[{"file":"near.gltf","distance_min_m":0}, {"file":"far.gltf","distance_min_m":30}]},
                    {"name":"garage", "lods":[{"file":"near.gltf","distance_min_m":0}]}
                ],
                "appearance": {"default_scheme":"red", "schemes":[{
                    "id":"red", "name":"Red", "overrides":[
                        {"part":"house", "materials":["walls","simplified"], "albedo":"red.png"},
                        {"part":"garage", "materials":["walls"], "albedo":"red.png"}
                    ]
                }]}
            },
            "sources":[[model, far], [model]], "colour_sources":{"red.png":red}
        });
        assert_eq!(
            colours::dependencies(&state).unwrap(),
            vec![("red.png".into(), red)]
        );
        state["params"]["appearance"]["schemes"][0]["overrides"][0]["materials"][1] =
            serde_json::json!("walls");
        assert!(colours::dependencies(&state).unwrap_err().contains("LOD1"));
        state["params"]["appearance"]["schemes"][0]["overrides"][0]["materials"][1] =
            serde_json::json!("simplified");
        state["colour_sources"] = serde_json::json!({});
        assert!(
            colours::dependencies(&state)
                .unwrap_err()
                .contains("Relink")
        );
    }

    #[test]
    fn dependencies_collisions_and_escaped_paths() {
        let fixture = Fixture::new();
        let model = fixture.write("model.gltf", r#"{"images":[{"uri":"window%20light.png"}],"buffers":[{"uri":"mesh.bin"},{"uri":"data:embedded"}]}"#);
        fixture.write("window light.png", "texture");
        fixture.write("mesh.bin", "mesh");
        let models = vec![("nested/model.gltf".into(), model.clone())];
        let planned = plan(&models, &[]).unwrap();
        assert!(planned.contains_key(Path::new("nested/window light.png")));
        assert_eq!(planned.len(), 3);
        let same = fixture.write("same.gltf", &fs::read_to_string(&model).unwrap());
        let mut duplicates = models.clone();
        duplicates.push(("nested/model.gltf".into(), same));
        assert!(plan(&duplicates, &[]).is_ok());
        duplicates.push((
            "nested/model.gltf".into(),
            fixture.write("different.gltf", "{}"),
        ));
        assert!(plan(&duplicates, &[]).unwrap_err().contains("overwrite"));
        for unsafe_path in [
            "../escape",
            "/absolute",
            "a//b",
            "a/./b",
            "C:drive",
            r"a\b",
            "",
        ] {
            assert!(!safe_relative(unsafe_path));
        }
        assert!(plan(&models, &[("asset.toml".into(), model.clone())]).is_err());
        fs::write(&model, r#"{"images":[{"uri":"%2e%2e/escape.png"}]}"#).unwrap();
        assert!(plan(&models, &[]).unwrap_err().contains("inside"));
        fs::write(&model, r#"{"images":[{"uri":"missing.png"}]}"#).unwrap();
        assert!(plan(&models, &[]).unwrap_err().contains("Missing"));
    }

    #[test]
    fn library_copy_is_independent_and_trash_targets_are_scoped() {
        let fixture = Fixture::new();
        let mods = fixture.0.join("mods");
        fixture.write("mods/source/pack.toml", "pack");
        fixture.write("mods/source/assets/building.test/asset.toml", "asset");
        let model = fixture.write("mods/source/assets/building.test/model.glb", "mesh");
        fixture.write("mods/dest/pack.toml", "pack");
        let source = asset_directory(&mods, "source", "building.test").unwrap();
        assert!(asset_directory(&mods, "../source", "building.test").is_err());
        assert!(
            trash_target(
                &mods,
                "source",
                "building.test",
                std::slice::from_ref(&model)
            )
            .is_err()
        );
        assert_eq!(
            trash_target(&mods, "source", "building.test", &[]).unwrap(),
            source
        );
        let copy = working_copy(
            &mods,
            "source",
            "building.test",
            "dest",
            "building.copy",
            &fixture.0.join("workspace"),
        )
        .unwrap();
        fs::write(&model, "changed").unwrap();
        assert_eq!(fs::read_to_string(copy.join("model.glb")).unwrap(), "mesh");
        assert_eq!(
            fs::read_to_string(copy.join("attribution/source.toml")).unwrap(),
            "pack"
        );
        assert_eq!(attribution_files(&copy).unwrap().len(), 1);
        assert!(!mods.join("dest/assets/building.copy").exists());
        fixture.write("mods/dest/assets/building.copy/asset.toml", "existing");
        assert!(
            working_copy(
                &mods,
                "source",
                "building.test",
                "dest",
                "building.copy",
                &fixture.0.join("workspace")
            )
            .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn library_rejects_read_only_packs_and_linked_copy_resources() {
        use std::os::unix::{fs::PermissionsExt, fs::symlink};
        let fixture = Fixture::new();
        let mods = fixture.0.join("mods");
        fixture.write("mods/source/pack.toml", "pack");
        fixture.write("mods/source/assets/building.test/asset.toml", "asset");
        fixture.write("mods/dest/pack.toml", "pack");
        let workspace = fixture.0.join("workspace");
        let dest = mods.join("dest");
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o555)).unwrap();
        assert!(
            working_copy(
                &mods,
                "source",
                "building.test",
                "dest",
                "building.copy",
                &workspace
            )
            .is_err()
        );
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o755)).unwrap();
        let source = asset_directory(&mods, "source", "building.test").unwrap();
        fs::set_permissions(&source, fs::Permissions::from_mode(0o555)).unwrap();
        assert!(trash_target(&mods, "source", "building.test", &[]).is_err());
        fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).unwrap();
        let outside = fixture.write("outside.bin", "untouched");
        symlink(&outside, source.join("model.bin")).unwrap();
        assert!(
            working_copy(
                &mods,
                "source",
                "building.test",
                "dest",
                "building.copy",
                &workspace
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(outside).unwrap(), "untouched");
        assert_eq!(fs::read_dir(workspace).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn library_never_follows_asset_symlinks() {
        use std::os::unix::fs::symlink;
        let fixture = Fixture::new();
        fixture.write("outside/asset.toml", "untouched");
        fixture.write("mods/pack/pack.toml", "pack");
        fs::create_dir(fixture.0.join("mods/pack/assets")).unwrap();
        symlink(
            fixture.0.join("outside"),
            fixture.0.join("mods/pack/assets/building.link"),
        )
        .unwrap();
        assert!(asset_directory(&fixture.0.join("mods"), "pack", "building.link").is_err());
        assert_eq!(
            fs::read_to_string(fixture.0.join("outside/asset.toml")).unwrap(),
            "untouched"
        );
    }

    #[test]
    fn publication_replaces_unreferenced_files_and_failed_copy_preserves_previous_asset() {
        let fixture = Fixture::new();
        let model = fixture.write("source/model.gltf", "{}");
        let output = fixture.0.join("pack");
        let files = plan(&[("model.gltf".into(), model.clone())], &[]).unwrap();
        let first = prop_manifest("First");
        let second = prop_manifest("Second");
        publish(&output, "prop.test", &files, &first, "first pack").unwrap();
        let asset = output.join("assets/prop.test");
        fs::write(asset.join("unreferenced.png"), "stale").unwrap();
        publish(&output, "prop.test", &files, &second, "replace pack?").unwrap();
        assert_eq!(
            fs::read_to_string(output.join("pack.toml")).unwrap(),
            "first pack"
        );
        assert!(!asset.join("unreferenced.png").exists());
        assert!(asset.join("model.gltf").is_file());
        // Republishing from sources inside the published asset itself must still work.
        let files = plan(&[("model.gltf".into(), asset.join("model.gltf"))], &[]).unwrap();
        publish(&output, "prop.test", &files, &second, "").unwrap();
        assert!(asset.join("model.gltf").is_file());
        // A plan carrying a file the manifest never references is refused.
        let thumbnail = fixture.write("source/thumb.png", "png");
        let extra = plan(
            &[("model.gltf".into(), model.clone())],
            &[("thumb.png".into(), thumbnail)],
        )
        .unwrap();
        assert!(publish(&output, "prop.test", &extra, &first, "").is_err());
        fs::write(asset.join("unreferenced.png"), "stale").unwrap();
        let files = plan(&[("model.gltf".into(), model.clone())], &[]).unwrap();
        fs::remove_file(model).unwrap();
        assert!(publish(&output, "prop.test", &files, &first, "").is_err());
        assert_eq!(
            fs::read_to_string(asset.join("asset.toml")).unwrap(),
            second
        );
        assert!(asset.join("unreferenced.png").is_file());
        assert!(!fs::read_dir(&output).unwrap().any(|e| {
            e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".stage-")
        }));
    }

    #[test]
    fn drafts_replace_atomically_and_invalid_glb_headers_fail() {
        let fixture = Fixture::new();
        let path = fixture.0.join("asset.metrum-draft");
        save_draft(&path, "first").unwrap();
        save_draft(&path, "second").unwrap();
        assert_eq!(load_draft(&path).unwrap(), "second");
        assert!(read_gltf(&fixture.write("bad.glb", "short")).is_err());
        assert!(read_gltf(&fixture.write("bad.gltf", "[]")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn publication_and_texture_walk_never_follow_directory_links() {
        let fixture = Fixture::new();
        let model = fixture.write("source/model.fbx", "fbx fixture");
        std::os::unix::fs::symlink(&fixture.0, fixture.0.join("source/Textures")).unwrap();
        assert!(plan(&[("model.fbx".into(), model)], &[]).is_err());
        let output = fixture.0.join("pack");
        fs::create_dir_all(output.join("assets")).unwrap();
        let outside = fixture.write("outside/keep.txt", "unchanged");
        std::os::unix::fs::symlink(
            outside.parent().unwrap(),
            output.join("assets/building.test"),
        )
        .unwrap();
        assert!(publish(&output, "building.test", &Files::new(), "", "").is_err());
        assert_eq!(fs::read_to_string(outside).unwrap(), "unchanged");
    }
}

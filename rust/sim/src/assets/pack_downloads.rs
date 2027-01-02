// SPDX-License-Identifier: GPL-3.0-or-later

//! The packs the game offers to download (`TOOLS-85`): the list compiled in, and the one rule of
//! what to offer a player.
//!
//! [`LIST`] is `tools/ci/content_packs.txt`, which the release job downloads and checks line by
//! line, so a game installs exactly the bytes its release was checked with. The script moves the
//! bytes (`pack_download.gd`); [`super::archive::stage`] then checks them against the listed
//! SHA-256. Cost: one `pack.toml` read a listed pack, when a menu asks.

use super::archive;
use super::is_valid_pack_id;
use super::pack::{PackManifest, compare_versions, is_valid_semver};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// The list of this build: `<id> <version> <url> <sha256> <bytes> <title to end of line>` a line.
pub const LIST: &str = include_str!("../../../../tools/ci/content_packs.txt");

/// One pack of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedPack {
    /// The `pack_id`, also the archive's root folder.
    pub id: String,
    /// The version in the archive's `pack.toml`.
    pub version: String,
    /// Where the `.metrum.zip` is, always `https://`.
    pub url: String,
    /// The archive's SHA-256, lowercase hex.
    pub sha256: String,
    /// The archive's size.
    pub bytes: u64,
    /// What the window calls the pack.
    pub title: String,
}

/// A listed pack a player can download now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// The pack to download.
    pub pack: ListedPack,
    /// The older version it would replace; `None` when the pack is not installed.
    pub installed: Option<String>,
}

/// Parse a list in the form of [`LIST`]. Errors name the line; an id may stand once.
pub fn parse(text: &str) -> Result<Vec<ListedPack>, String> {
    let mut packs: Vec<ListedPack> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let pack = listed_pack(line).map_err(|e| format!("line {}: {e}", index + 1))?;
        if packs.iter().any(|other| other.id == pack.id) {
            return Err(format!("line {}: '{}' is listed twice", index + 1, pack.id));
        }
        packs.push(pack);
    }
    Ok(packs)
}

fn listed_pack(line: &str) -> Result<ListedPack, String> {
    let mut rest = line;
    let mut field = || {
        let (value, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        rest = after.trim_start();
        value
    };
    let [id, version, url, sha256, bytes] = std::array::from_fn(|_| field());
    if !is_valid_pack_id(id) {
        return Err(format!("'{id}' is not a pack id"));
    }
    if !is_valid_semver(version) {
        return Err(format!("'{version}' is not a semantic version"));
    }
    if !url.starts_with("https://") {
        return Err(format!("'{url}' is not an https:// address"));
    }
    let sha256 = archive::expected_sha256(sha256).ok_or("no 64-digit SHA-256")?;
    let bytes = bytes.parse().ok().filter(|&bytes| bytes > 0);
    if rest.is_empty() {
        return Err("no title".into());
    }
    Ok(ListedPack {
        id: id.into(),
        version: version.into(),
        url: url.into(),
        sha256,
        bytes: bytes.ok_or("no size in bytes")?,
        title: rest.into(),
    })
}

// How a listed pack stands in the mods folder.
enum Installed {
    Absent,
    Version(String),
    // No readable manifest, or the player's own link to a folder elsewhere.
    Unreadable,
}

fn installed(folder: &Path) -> Installed {
    match fs::symlink_metadata(folder) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Installed::Absent,
        Ok(meta) if meta.is_dir() => fs::read_to_string(folder.join("pack.toml"))
            .ok()
            .and_then(|text| PackManifest::from_str(&text).ok())
            .map_or(Installed::Unreadable, |pack| Installed::Version(pack.version)),
        _ => Installed::Unreadable,
    }
}

/// What to offer of `list` for the packs in `mods`, in the list's order: a pack that is not
/// installed, or installed at an older version, unless the player declined that version or a
/// newer one (`declined`, pack id to version). A copy whose version cannot be read, the same or
/// a newer one is the player's business and is never offered.
pub fn offers(
    list: &[ListedPack],
    mods: &Path,
    declined: &BTreeMap<String, String>,
) -> Vec<Offer> {
    let newer = |pack: &ListedPack, than: &str| {
        compare_versions(&pack.version, than).map(|order| order == Ordering::Greater)
    };
    list.iter()
        .filter(|pack| {
            let declined = declined.get(&pack.id);
            declined.is_none_or(|version| newer(pack, version).unwrap_or(true))
        })
        .filter_map(|pack| {
            let installed = match installed(&mods.join(&pack.id)) {
                Installed::Absent => None,
                Installed::Version(version) if newer(pack, &version) == Some(true) => Some(version),
                _ => return None,
            };
            Some(Offer { pack: pack.clone(), installed })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::authoring::files;
    use std::path::PathBuf;

    struct Mods(PathBuf);

    impl Mods {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("metrum-downloads-{}", files::token()));
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }
        fn install(&self, manifest: &str) {
            fs::create_dir_all(self.0.join("songs")).unwrap();
            fs::write(self.0.join("songs/pack.toml"), manifest).unwrap();
        }
        fn install_version(&self, version: &str) {
            self.install(&format!(
                "pack_id = \"songs\"\nschema_version = 1\ndisplay_name = \"Songs\"\n\
                 version = \"{version}\"\nauthor = \"A\"\nlicense = \"CC0\"\n"
            ));
        }
        // The offer of `songs` at 1.2.0: None when it is not offered, else the version replaced.
        fn offered(&self, declined: &[&str]) -> Option<Option<String>> {
            let list = parse(&line("songs", "1.2.0")).unwrap();
            let declined = declined.iter().map(|v| ("songs".into(), (*v).into())).collect();
            offers(&list, &self.0, &declined).pop().map(|offer| offer.installed)
        }
    }

    impl Drop for Mods {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn line(id: &str, version: &str) -> String {
        format!("{id} {version} https://x.test/{id}.zip {} 12 Some songs", "a".repeat(64))
    }

    #[test]
    fn the_games_list_is_valid() {
        let packs = parse(LIST).unwrap();
        let ids: Vec<_> = packs.iter().map(|pack| pack.id.as_str()).collect();
        assert_eq!(ids, ["kuopio", "scott-buckley"]);
        for pack in &packs {
            assert!(pack.url.starts_with("https://"), "{}", pack.url);
            assert!(pack.url.ends_with(&format!("{}-{}.metrum.zip", pack.id, pack.version)));
            assert_eq!(pack.sha256.len(), 64);
            assert!(pack.bytes > 1 << 20 && !pack.title.is_empty());
        }
    }

    #[test]
    fn a_line_gives_every_field_and_a_bad_one_is_refused() {
        let good = line("songs", "1.2.0");
        let packs = parse(&format!("# a note\n\n{good}\n")).unwrap();
        assert_eq!(packs.len(), 1);
        assert_eq!((packs[0].bytes, packs[0].title.as_str()), (12, "Some songs"));
        for (bad, why) in [
            (good.replace("https:", "http:"), "https"),
            (good.replace("1.2.0", "1.2"), "semantic version"),
            (good.replace("aaaa", "aaa"), "SHA-256"),
            (good.replace(" 12 ", " many "), "size"),
            (good.replace(" Some songs", ""), "title"),
            (good.replace("songs 1", "Songs 1"), "pack id"),
            (format!("{good}\n{good}"), "line 2: 'songs' is listed twice"),
        ] {
            let error = parse(&bad).unwrap_err();
            assert!(error.contains(why), "{bad}: {error}");
        }
    }

    #[test]
    fn a_missing_or_older_pack_is_offered() {
        let mods = Mods::new();
        assert_eq!(mods.offered(&[]), Some(None));
        mods.install_version("1.1.9");
        assert_eq!(mods.offered(&[]), Some(Some("1.1.9".into())));
    }

    #[test]
    fn the_same_a_newer_or_an_unreadable_pack_is_not_offered() {
        let mods = Mods::new();
        for version in ["1.2.0", "1.10.0"] {
            mods.install_version(version);
            assert_eq!(mods.offered(&[]), None, "{version}");
        }
        mods.install("not a manifest");
        assert_eq!(mods.offered(&[]), None);
        fs::remove_file(mods.0.join("songs/pack.toml")).unwrap();
        assert_eq!(mods.offered(&[]), None);
    }

    #[test]
    fn a_declined_version_is_not_offered_until_a_newer_one_is_listed() {
        let mods = Mods::new();
        assert_eq!(mods.offered(&["1.2.0"]), None);
        // An older game's list after a newer one was declined.
        assert_eq!(mods.offered(&["1.3.0"]), None);
        assert_eq!(mods.offered(&["1.1.0"]), Some(None));
        mods.install_version("1.0.0");
        assert_eq!(mods.offered(&["1.2.0"]), None);
        assert_eq!(mods.offered(&["1.1.0"]), Some(Some("1.0.0".into())));
    }
}

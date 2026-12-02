// SPDX-License-Identifier: GPL-3.0-or-later

//! `pack-version PACK [VERSION|major|minor|patch]`: a pack's release version (`pack.toml`'s
//! `version`, `MAJOR.MINOR.PATCH`), shown or set. A bump raises one part and zeroes those after
//! it. Only the `version` line changes; the file is read back as a pack manifest before it is
//! written, so an edit the game would refuse is not made. Authoring only.

use crate::assets::PackManifest;
use std::path::Path;

// A version's three parts.
fn parts(version: &str) -> Option<[u64; 3]> {
    let parts: Vec<u64> = version.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

// The new version for `change`: a version, or the part to bump.
fn changed(current: &str, change: &str) -> Result<String, String> {
    let bump = |k: usize| {
        let mut v = parts(current).ok_or_else(|| format!("the pack's version '{current}' is not MAJOR.MINOR.PATCH"))?;
        v[k] += 1;
        v[k + 1..].iter_mut().for_each(|p| *p = 0);
        Ok(format!("{}.{}.{}", v[0], v[1], v[2]))
    };
    match change {
        "major" => bump(0),
        "minor" => bump(1),
        "patch" => bump(2),
        version if parts(version).is_some() => Ok(version.to_owned()),
        other => Err(format!("a version is MAJOR.MINOR.PATCH or major, minor or patch, not '{other}'")),
    }
}

/// `pack.toml`'s text with its top-level `version` set to `version`; `Err` when it has none.
pub(super) fn set_version(text: &str, version: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len() + 8);
    let mut done = false;
    let mut top = true;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        top &= !trimmed.starts_with('[');
        let key = trimmed.split('=').next().unwrap_or_default().trim();
        if top && !done && key == "version" {
            let indent = &line[..line.len() - trimmed.len()];
            let end = if line.ends_with("\r\n") { "\r\n" } else if line.ends_with('\n') { "\n" } else { "" };
            out.push_str(&format!("{indent}version = \"{version}\"{end}"));
            done = true;
        } else {
            out.push_str(line);
        }
    }
    if done { Ok(out) } else { Err("pack.toml has no top-level version".into()) }
}

/// Shows or sets the version of the pack at `pack`; `dry_run` writes nothing. Returns the
/// pack id, the version before and after, and whether the file was written.
pub(super) fn pack_version(pack: &Path, change: Option<&str>, dry_run: bool) -> Result<(String, String, String, bool), String> {
    let path = pack.join("pack.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let manifest = PackManifest::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let Some(change) = change else {
        return Ok((manifest.pack_id, manifest.version.clone(), manifest.version, false));
    };
    let version = changed(&manifest.version, change)?;
    let edited = set_version(&text, &version)?;
    let check = PackManifest::from_str(&edited).map_err(|e| format!("the edited pack.toml would not load: {e}"))?;
    if check.version != version {
        return Err(format!("the edited pack.toml reads version '{}'", check.version));
    }
    let write = !dry_run && edited != text;
    if write {
        std::fs::write(&path, edited).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok((manifest.pack_id, manifest.version, version, write))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bump_raises_one_part_and_zeroes_the_rest() {
        assert_eq!(changed("0.1.2", "minor").unwrap(), "0.2.0");
        assert_eq!(changed("0.1.2", "major").unwrap(), "1.0.0");
        assert_eq!(changed("0.1.2", "patch").unwrap(), "0.1.3");
        assert_eq!(changed("0.1.2", "2.0.1").unwrap(), "2.0.1");
        assert!(changed("0.1.2", "2.0").is_err());
        assert!(changed("beta", "minor").is_err());
    }

    #[test]
    fn only_the_top_level_version_line_changes() {
        let text = "pack_id = \"kuopio\"\nschema_version = 1\nversion = \"0.1.2\"\nauthor = \"x\"\n\n[extra]\nversion = \"9\"\n";
        let edited = set_version(text, "0.2.0").unwrap();
        assert_eq!(edited, text.replacen("version = \"0.1.2\"", "version = \"0.2.0\"", 1));
        assert!(set_version("pack_id = \"a\"\n[t]\nversion = \"1\"\n", "1.0.0").is_err());
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Music packs (`SOUND-03`): a pack folder whose `music.toml` lists the songs the game's music
//! player plays, with their files in the pack's `music/` folder, in place of an `assets/` folder.
//!
//! Rust reads and checks the manifests; Godot decodes and plays the songs. Every song carries the
//! credit its author asks for, so a pack without one is refused rather than played uncredited.

use super::{ManifestError, PackManifest};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Layout version of `music.toml` this build reads. A pack of another format is refused.
pub const MUSIC_FORMAT: u32 = 1;

/// The pack's folder with its songs, covers and licence texts.
pub const MUSIC_DIR: &str = "music";

/// The file extensions of songs the music player plays: MP3, Ogg Vorbis, WAV and FLAC.
pub const SONG_FORMATS: [&str; 4] = ["mp3", "ogg", "wav", "flac"];

/// One `[[song]]` of `music.toml`. File names are relative to the pack's [`MUSIC_DIR`] folder.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Song {
    /// The song's name as the player shows it.
    pub title: String,
    /// Who made it, as the player shows it.
    pub artist: String,
    /// Short licence name, such as `CC BY 4.0`.
    pub license: String,
    /// The attribution line the author asks for, used as it stands in the credits.
    pub credit: String,
    /// The song's file, of one of [`SONG_FORMATS`].
    pub file: String,
    /// Where the licence's text is.
    pub license_url: Option<String>,
    /// Where the song comes from.
    pub source: Option<String>,
    /// A picture shown beside the song; a note is shown without one.
    pub cover: Option<String>,
}

/// `music.toml`, deserialized and checked.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MusicManifest {
    /// Layout version; must equal [`MUSIC_FORMAT`].
    pub format: u32,
    /// The songs in playing order; never empty.
    #[serde(rename = "song", default)]
    pub songs: Vec<Song>,
}

impl std::str::FromStr for MusicManifest {
    type Err = ManifestError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let manifest: Self = toml::from_str(s)?;
        manifest.validate().map_err(ManifestError::Validation)?;
        Ok(manifest)
    }
}

impl MusicManifest {
    fn validate(&self) -> Result<(), String> {
        if self.format != MUSIC_FORMAT {
            return Err(format!(
                "music format {} is not this game's ({MUSIC_FORMAT})",
                self.format
            ));
        }
        if self.songs.is_empty() {
            return Err("no [[song]] is listed".to_owned());
        }
        let mut files = BTreeSet::new();
        for (index, song) in self.songs.iter().enumerate() {
            let number = index + 1;
            for (field, value) in [
                ("title", &song.title),
                ("artist", &song.artist),
                ("license", &song.license),
                ("credit", &song.credit),
            ] {
                if value.trim().is_empty() {
                    return Err(format!("song {number}: {field} must not be empty"));
                }
            }
            check_file(&song.file, &SONG_FORMATS).map_err(|e| format!("song {number}: file {e}"))?;
            if let Some(cover) = &song.cover {
                check_file(cover, &["png", "jpg", "jpeg", "webp"])
                    .map_err(|e| format!("song {number}: cover {e}"))?;
            }
            if !files.insert(song.file.to_lowercase()) {
                return Err(format!("song {number}: {} is listed twice", song.file));
            }
        }
        Ok(())
    }
}

// A pack must not reach outside its music/ folder, so a file is a bare name.
fn check_file(name: &str, extensions: &[&str]) -> Result<(), String> {
    if name.starts_with('.') || name.contains(['/', '\\', ':']) {
        return Err(format!("'{name}' must be a file name in {MUSIC_DIR}/"));
    }
    let known = Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|found| extensions.iter().any(|e| e.eq_ignore_ascii_case(found)));
    if !known {
        return Err(format!("'{name}' must be one of: {}", extensions.join(", ")));
    }
    Ok(())
}

/// One readable music pack folder.
#[derive(Debug, Clone)]
pub struct MusicPack {
    /// The pack's `pack.toml`.
    pub pack: PackManifest,
    /// The pack's `music.toml`.
    pub manifest: MusicManifest,
    /// The pack folder.
    pub dir: PathBuf,
}

impl MusicPack {
    /// The path of `file`, a song's file or cover.
    pub fn path(&self, file: &str) -> PathBuf {
        self.dir.join(MUSIC_DIR).join(file)
    }
}

/// Reads the pack folder `dir`. `Ok(None)` when it holds no `music.toml` (another kind of pack);
/// `Err` with the reason when it does but cannot be read, or lists a file it does not hold.
/// Stats the listed files and opens none.
pub fn read_music_pack(dir: &Path) -> Result<Option<MusicPack>, String> {
    if !dir.join("music.toml").is_file() {
        return Ok(None);
    }
    let read = |name: &str| {
        std::fs::read_to_string(dir.join(name))
            .map_err(|error| format!("cannot read {name}: {error}"))
    };
    let pack = MusicPack {
        pack: read("pack.toml")?
            .parse()
            .map_err(|error| format!("pack.toml: {error}"))?,
        manifest: read("music.toml")?
            .parse()
            .map_err(|error| format!("music.toml: {error}"))?,
        dir: dir.to_path_buf(),
    };
    for song in &pack.manifest.songs {
        for file in std::iter::once(&song.file).chain(&song.cover) {
            if !pack.path(file).is_file() {
                return Err(format!("{MUSIC_DIR}/{file} is missing"));
            }
        }
    }
    Ok(Some(pack))
}

/// Every music pack folder directly under `mods`, in name order, each read or refused with its
/// reason. O(packs) directory reads plus one stat per listed file.
pub fn music_packs(mods: &Path) -> Vec<(PathBuf, Result<MusicPack, String>)> {
    super::pack::pack_folders(mods)
        .into_iter()
        .filter_map(|dir| {
            let pack = read_music_pack(&dir).transpose()?;
            Some((dir, pack))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACK_TOML: &str = "pack_id = \"songs\"\nschema_version = 1\ndisplay_name = \"Songs\"\n\
        version = \"0.1.0\"\nauthor = \"A\"\nlicense = \"CC-BY-4.0\"\n";

    fn song(title: &str, file: &str, more: &str) -> String {
        format!(
            "[[song]]\ntitle = \"{title}\"\nartist = \"B\"\nlicense = \"CC BY 4.0\"\n\
             credit = \"{title} by B\"\nfile = \"{file}\"\n{more}"
        )
    }

    fn refusal(songs: &str) -> String {
        format!("format = 1\n{songs}").parse::<MusicManifest>().unwrap_err().to_string()
    }

    #[test]
    fn songs_keep_their_order_and_optional_fields() {
        let text = format!("format = 1\n{}{}", song("Z", "z.flac", ""), song("A", "a.MP3", "cover = \"a.png\"\n"));
        let manifest: MusicManifest = text.parse().unwrap();
        let titles: Vec<_> = manifest.songs.iter().map(|song| song.title.as_str()).collect();
        assert_eq!(titles, ["Z", "A"]);
        assert_eq!(manifest.songs[0].cover, None);
        assert_eq!(manifest.songs[1].cover.as_deref(), Some("a.png"));
    }

    #[test]
    fn refuses_what_it_could_not_play_or_credit() {
        assert!("format = 2\n".parse::<MusicManifest>().is_err());
        assert!(refusal("").contains("no [[song]]"));
        assert!(refusal(&song(" ", "a.mp3", "")).contains("title must not be empty"));
        assert!(refusal(&song("A", "a.mid", "")).contains("must be one of: mp3, ogg, wav, flac"));
        for outside in ["../a.mp3", "/a.mp3", "sub/a.mp3", "c:a.mp3", ".a.mp3"] {
            assert!(refusal(&song("A", outside, "")).contains("must be a file name"), "{outside}");
        }
        assert!(refusal(&song("A", "a.mp3", "cover = \"../a.png\"\n")).contains("cover"));
        let twice = song("A", "a.mp3", "") + &song("B", "A.mp3", "");
        assert!(refusal(&twice).contains("listed twice"));
        let uncredited = song("A", "a.mp3", "").replace("credit = \"A by B\"\n", "");
        assert!(refusal(&uncredited).contains("credit"));
    }

    #[test]
    fn finds_music_packs_among_others_and_names_a_missing_file() {
        let mods = std::env::temp_dir().join(format!("metrum_music_pack_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&mods);
        for (name, music, file) in [("b-whole", true, true), ("a-missing", true, false), ("houses", false, false)] {
            let dir = mods.join(name);
            std::fs::create_dir_all(dir.join(MUSIC_DIR)).unwrap();
            std::fs::write(dir.join("pack.toml"), PACK_TOML).unwrap();
            if music {
                std::fs::write(dir.join("music.toml"), format!("format = 1\n{}", song("A", "a.mp3", ""))).unwrap();
            }
            if file {
                std::fs::write(dir.join("music/a.mp3"), "mp3").unwrap();
            }
        }
        let found = music_packs(&mods);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].1.as_ref().unwrap_err(), "music/a.mp3 is missing");
        let whole = found[1].1.as_ref().unwrap();
        assert_eq!(whole.path("a.mp3"), mods.join("b-whole/music/a.mp3"));
        std::fs::remove_dir_all(mods).unwrap();
    }

    // The songs ship under CC BY 4.0, whose terms are met only while each is credited in both
    // the pack and CREDITS.md.
    #[test]
    fn the_bundled_songs_are_credited() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let pack = read_music_pack(&root.join("godot/bootstrap/mods/music")).unwrap().unwrap();
        assert_eq!(pack.manifest.songs[0].title, "Castles in the Sky");
        let credits = std::fs::read_to_string(root.join("CREDITS.md")).unwrap();
        let notice = std::fs::read_to_string(pack.path("credits.txt")).unwrap();
        for song in &pack.manifest.songs {
            assert!(credits.contains(&song.credit), "CREDITS.md lacks: {}", song.credit);
            assert!(notice.contains(&song.credit), "credits.txt lacks: {}", song.credit);
            assert!(song.license_url.is_some() && song.source.is_some(), "{}", song.title);
        }
    }
}

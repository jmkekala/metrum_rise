// SPDX-License-Identifier: GPL-3.0-or-later

//! What the music player can play (`SOUND-03`): the songs of music packs, and the player's own files
//! from folders and playlists, whose names and pictures come from their tags.
//!
//! Godot decodes and plays; FLAC, which it cannot read, is decoded here. Every function takes native paths and touches no engine singleton, so
//! scripts call them from the WorkerThreadPool.

use crate::assets::music_pack::{self, MusicPack, SONG_FORMATS};
use godot::builtin::vdict;
use godot::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};

mod song_file;

// Bounds on one source: a folder that is a whole disk must not stall the start.
const MAX_SONGS: usize = 20_000;
const MAX_DEPTH: usize = 16;

/// Stateless reader of music packs and of the player's own music.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct MusicFiles;

#[godot_api]
impl MusicFiles {
    /// Every music pack under the mods folder `mods`, in name order: `path`, then either
    /// `songs` in playing order (`title`, `artist`, `license`, `credit`, the absolute `file`, and
    /// `license_url`, `source` and `cover`, empty when the pack names none) or `error` with the
    /// reason the pack cannot be read. Opens no song.
    #[func]
    pub fn packs(mods: GString) -> Array<VarDictionary> {
        music_pack::music_packs(Path::new(&mods.to_string()))
            .into_iter()
            .map(|(dir, pack)| {
                let mut entry = match pack {
                    Ok(pack) => vdict! { "songs": pack_songs(&pack) },
                    Err(error) => vdict! { "error": error },
                };
                entry.set("path", dir.to_string_lossy().as_ref());
                entry
            })
            .collect()
    }

    /// The songs of the player's own `path`: a folder with everything below it, in path
    /// order, or an `.m3u`/`.m3u8` playlist in its order. Returns `files`, `skipped` (playlist
    /// lines that name no song on this disk) and `error`, empty when the source was read.
    /// Opens no song; O(entries), at most 20,000 songs.
    #[func]
    pub fn source(path: GString) -> VarDictionary {
        let (found, error) = match read_source(Path::new(&path.to_string())) {
            Ok(found) => (found, String::new()),
            Err(error) => (Source::default(), error),
        };
        let files: PackedStringArray = found
            .files
            .iter()
            .map(|file| GString::from(file.to_string_lossy().as_ref()))
            .collect();
        vdict! { "files": files, "skipped": found.skipped as i64, "error": error }
    }

    /// What the song `file` says of itself: `title` (its file name without tags), `artist`, and
    /// its front `picture` with its `picture_kind` (`jpg`, `png` or `webp`; both empty without
    /// one the game can show). Decodes no sound.
    #[func]
    pub fn tags(file: GString) -> VarDictionary {
        let path = PathBuf::from(file.to_string());
        let mut found = song_file::tags(&path);
        if found.title.is_empty() {
            found.title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        }
        let kind = song_file::picture_kind(&found.picture);
        let picture = if kind.is_empty() { PackedByteArray::new() } else { found.picture.into() };
        vdict! {
            "title": found.title,
            "artist": found.artist,
            "picture": picture,
            "picture_kind": kind,
        }
    }

    /// The FLAC `file` decoded whole: `data` (16-bit little-endian samples, interleaved),
    /// `rate`, and `stereo`; or `error`. Takes about 10 MB a minute at CD quality; a file of
    /// more than 512 MB decoded is refused.
    #[func]
    pub fn decode_flac(file: GString) -> VarDictionary {
        match song_file::decode(Path::new(&file.to_string())) {
            Ok(sound) => vdict! {
                "data": PackedByteArray::from(sound.data),
                "rate": sound.rate,
                "stereo": sound.stereo,
            },
            Err(error) => vdict! { "error": error },
        }
    }
}

fn pack_songs(pack: &MusicPack) -> Array<VarDictionary> {
    let mut songs = Array::new();
    for song in &pack.manifest.songs {
        let cover = song.cover.as_deref().map(|file| pack.path(file)).unwrap_or_default();
        songs.push(&vdict! {
            "title": song.title.as_str(),
            "artist": song.artist.as_str(),
            "license": song.license.as_str(),
            "credit": song.credit.as_str(),
            "file": pack.path(&song.file).to_string_lossy().as_ref(),
            "license_url": song.license_url.as_deref().unwrap_or_default(),
            "source": song.source.as_deref().unwrap_or_default(),
            "cover": cover.to_string_lossy().as_ref(),
        });
    }
    songs
}

#[derive(Debug, Default)]
struct Source {
    files: Vec<PathBuf>,
    skipped: usize,
}

fn is_song(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| SONG_FORMATS.iter().any(|format| extension.eq_ignore_ascii_case(format)))
}

fn read_source(path: &Path) -> Result<Source, String> {
    if path.is_dir() {
        let mut found = Source::default();
        fs::read_dir(path).map_err(|error| error.to_string())?;
        collect(path, 0, &mut found.files);
        found.files.sort_by_cached_key(|file| file.to_string_lossy().to_lowercase());
        return Ok(found);
    }
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    Ok(playlist(&bytes, path.parent().unwrap_or(Path::new(""))))
}

// Hidden entries stay out, and a linked folder is not entered: it may lead back up.
fn collect(folder: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.filter_map(|entry| entry.ok()) {
        if files.len() >= MAX_SONGS {
            return;
        }
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if depth < MAX_DEPTH {
                collect(&path, depth + 1, files);
            }
        } else if is_song(&path) && path.is_file() {
            files.push(path);
        }
    }
}

// An M3U playlist: one path per line, relative ones from the playlist's `folder`; `#` lines are
// comments. An old one is in the writer's own code page, read here as Latin-1.
fn playlist(bytes: &[u8], folder: &Path) -> Source {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
        Err(_) => bytes.iter().map(|&byte| char::from(byte)).collect(),
    };
    let mut found = Source::default();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // A playlist written on Windows separates folders with backslashes.
        let file = [line.to_owned(), line.replace('\\', "/")]
            .into_iter()
            .map(|name| folder.join(name))
            .find(|file| is_song(file) && file.is_file());
        match file {
            Some(file) if found.files.len() < MAX_SONGS => found.files.push(file),
            _ => found.skipped += 1,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str, files: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("metrum_music_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "mp3").unwrap();
        }
        root
    }

    fn names(root: &Path, source: &Source) -> Vec<String> {
        source
            .files
            .iter()
            .map(|file| file.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"))
            .collect()
    }

    #[test]
    fn a_folder_gives_every_song_below_it_in_path_order() {
        let root = folder("folder", &["b/02.mp3", "b/01.FLAC", "A.ogg", "cover.jpg", ".hidden/x.mp3", "b/.y.mp3"]);
        let found = read_source(&root).unwrap();
        assert_eq!(names(&root, &found), ["A.ogg", "b/01.FLAC", "b/02.mp3"]);
        assert!(read_source(&root.join("gone")).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_playlist_keeps_its_order_and_counts_what_it_cannot_play() {
        let root = folder("playlist", &["z.mp3", "sub/a.mp3", "sub/n.mid"]);
        let absolute = root.join("z.mp3");
        let text = format!(
            "\u{feff}#EXTM3U\r\n#EXTINF:12,Someone - Song\r\nsub\\a.mp3\r\n\r\n{}\r\nsub/a.mp3\r\n\
             gone.mp3\r\nsub/n.mid\r\nhttp://radio.example/live.mp3\r\n",
            absolute.display()
        );
        fs::write(root.join("mine.m3u8"), text).unwrap();
        let found = read_source(&root.join("mine.m3u8")).unwrap();
        assert_eq!(names(&root, &found), ["sub/a.mp3", "z.mp3", "sub/a.mp3"]);
        assert_eq!(found.skipped, 3);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_old_playlist_is_read_as_latin_1() {
        let root = folder("latin", &["y\u{f6}.mp3"]);
        let found = playlist(b"y\xf6.mp3\n", &root);
        assert_eq!(names(&root, &found), ["y\u{f6}.mp3"]);
        fs::remove_dir_all(root).unwrap();
    }
}

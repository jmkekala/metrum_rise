// SPDX-License-Identifier: GPL-3.0-or-later

//! One song file, read with `symphonia`: the title, artist and front cover in its tags (ID3,
//! Vorbis comments, RIFF), and a FLAC file's sound.

use std::fs::File;
use std::path::Path;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::well_known::METADATA_ID_ID3V1;
use symphonia::core::meta::{MetadataRevision, StandardTag, StandardVisualKey};

// The whole song is held in memory while it plays: about 50 minutes at CD quality.
const MAX_DECODED_BYTES: usize = 512 << 20;

#[derive(Debug, Default)]
pub(super) struct Tags {
    pub(super) title: String,
    pub(super) artist: String,
    pub(super) picture: Vec<u8>,
}

/// Decoded sound: 16-bit little-endian samples, interleaved when `stereo`.
#[derive(Debug)]
pub(super) struct Sound {
    pub(super) data: Vec<u8>,
    pub(super) rate: u32,
    pub(super) stereo: bool,
}

fn open(path: &Path) -> Result<Box<dyn FormatReader>, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
        hint.with_extension(&extension.to_lowercase());
    }
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    symphonia::default::get_probe()
        .probe(&hint, stream, FormatOptions::default(), Default::default())
        .map_err(|error| error.to_string())
}

/// The tags of the song `path`; empty fields for what it does not say or cannot be read.
pub(super) fn tags(path: &Path) -> Tags {
    let mut tags = Tags::default();
    let Ok(mut song) = open(path) else {
        return tags;
    };
    // A file may hold several tags; each fills what the ones before left out. ID3v1, which cuts
    // names at 30 characters, comes first in the reader's list and last here.
    let mut cut_short = Tags::default();
    let mut metadata = song.metadata();
    while let Some(revision) = metadata.current() {
        let old = revision.info.metadata == METADATA_ID_ID3V1;
        take(revision, if old { &mut cut_short } else { &mut tags });
        if metadata.pop().is_none() {
            break;
        }
    }
    if tags.title.is_empty() {
        tags.title = cut_short.title;
    }
    if tags.artist.is_empty() {
        tags.artist = cut_short.artist;
    }
    tags
}

fn take(revision: &MetadataRevision, tags: &mut Tags) {
    let tracks = revision.per_track.iter().map(|track| &track.metadata);
    for part in std::iter::once(&revision.media).chain(tracks) {
        for tag in &part.tags {
            let (field, value) = match &tag.std {
                Some(StandardTag::TrackTitle(value)) => (&mut tags.title, value),
                Some(StandardTag::Artist(value)) => (&mut tags.artist, value),
                _ => continue,
            };
            if field.is_empty() {
                *field = value.trim().to_owned();
            }
        }
        let front = part.visuals.iter().find(|visual| visual.usage == Some(StandardVisualKey::FrontCover));
        if let Some(visual) = front.or(part.visuals.first())
            && tags.picture.is_empty()
        {
            tags.picture = visual.data.to_vec();
        }
    }
}

/// The picture format Godot reads `bytes` as, by its first bytes; empty for any other.
pub(super) fn picture_kind(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "jpg"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "webp"
    } else {
        ""
    }
}

/// Decodes the whole song `path`. Of more than two channels the front pair is kept, which are the
/// first two in every format read here. A damaged packet is left out.
pub(super) fn decode(path: &Path) -> Result<Sound, String> {
    let mut song = open(path)?;
    let track = song.default_track(TrackType::Audio).ok_or("it holds no sound")?;
    let track_id = track.id;
    let parameters = track
        .codec_params
        .as_ref()
        .and_then(|parameters| parameters.audio())
        .ok_or("its sound format is not named")?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(parameters, &AudioDecoderOptions::default())
        .map_err(|error| error.to_string())?;
    let mut sound = Sound { data: Vec::new(), rate: 0, stereo: false };
    let mut samples: Vec<i16> = Vec::new();
    // A file cut short ends with an error in place of its last packet; what came before plays.
    while let Ok(Some(packet)) = song.next_packet() {
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(error) => return Err(error.to_string()),
        };
        let channels = decoded.spec().channels().count();
        if channels == 0 {
            continue;
        }
        sound.rate = decoded.spec().rate();
        sound.stereo = channels > 1;
        decoded.copy_to_vec_interleaved(&mut samples);
        for frame in samples.chunks_exact(channels) {
            for sample in &frame[..channels.min(2)] {
                sound.data.extend(sample.to_le_bytes());
            }
        }
        if sound.data.len() > MAX_DECODED_BYTES {
            return Err("it is too long to hold in memory".to_owned());
        }
    }
    if sound.data.is_empty() {
        return Err("no sound could be decoded".to_owned());
    }
    Ok(sound)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A quarter second of a 440 Hz tone, 24-bit stereo at 48 kHz, with a title, an artist and
    // a cover; written by ffmpeg.
    const TONE: &[u8] = include_bytes!("../../../../../godot/tests/fixtures/music/tone.flac");

    fn file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("metrum_song_{}_{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn a_flac_gives_its_sound_and_tags() {
        let path = file("tone.flac", TONE);
        let sound = decode(&path).unwrap();
        assert_eq!((sound.rate, sound.stereo, sound.data.len()), (48_000, true, 12_000 * 4));
        let samples: Vec<i16> = sound.data.as_chunks::<4>().0.iter().map(|f| i16::from_le_bytes([f[0], f[1]])).collect();
        let peak = samples.iter().map(|sample| sample.unsigned_abs()).max().unwrap();
        assert!((2_850..=2_900).contains(&peak), "{peak}"); // an eighth of full scale, less 3 dB
        let rises = samples.windows(2).filter(|pair| pair[0] < 0 && pair[1] >= 0).count();
        assert!((109..=110).contains(&rises), "{rises} periods of 440 Hz in 0.25 s");
        let tags = tags(&path);
        assert_eq!((tags.title.as_str(), tags.artist.as_str()), ("Yö", "Björk"));
        assert_eq!(picture_kind(&tags.picture), "png");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_damaged_file_never_panics() {
        for end in (0..TONE.len()).step_by(97) {
            let path = file(&format!("cut{end}.flac"), &TONE[..end]);
            let _ = (decode(&path), tags(&path));
            std::fs::remove_file(path).unwrap();
        }
        let path = file("text.flac", b"no song");
        assert!(decode(&path).is_err());
        assert!(tags(&path).title.is_empty());
        std::fs::remove_file(path).unwrap();
        assert!(decode(Path::new("/nowhere.flac")).is_err());
    }

    // ID3v2 at the start of an MP3 and ID3v1 at its end, which only fills the gap.
    #[test]
    fn an_mp3_gives_its_tags() {
        let mut bytes = b"ID3\x03\0\0\0\0\0\x15TIT2\0\0\0\x0b\0\0\x01\xff\xfeS\0o\0n\0g\0".to_vec();
        for _ in 0..40 {
            bytes.extend([0xff, 0xfb, 0x90, 0x64]);
            bytes.resize(bytes.len() + 413, 0);
        }
        bytes.extend(b"TAG");
        bytes.extend(format!("{:<30}{:<30}", "Other", "Band").into_bytes());
        bytes.resize(bytes.len() + 65, 0);
        let path = file("tagged.mp3", &bytes);
        let tags = tags(&path);
        assert_eq!((tags.title.as_str(), tags.artist.as_str()), ("Song", "Band"));
        std::fs::remove_file(path).unwrap();
    }
}

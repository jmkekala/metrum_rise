# SPDX-License-Identifier: GPL-3.0-or-later

## The music player (`SOUND-03`), an autoload named `Music`: plays the player's own music and the
## songs of the enabled music packs on the Music bus, one after another, across scene changes.
##
## Rust reads the packs, folders, playlists and tags, and decodes FLAC (MusicFiles); this script
## loads and plays the files. `start` is called once, by LaunchRouter on a player's launch, so tests, benchmarks
## and the editors (processes of their own) stay silent. The simulation's speed and pause do not
## touch the music. `music_panel.gd` shows it and has its buttons.
extends Node

## Another song was taken up; its length and cover are known.
signal song_changed
## The music was paused or resumed, shuffling was switched, or the player became available or not.
signal state_changed
## `names` knows more of the player's own songs.
signal names_read

const BackgroundTask := preload("res://scripts/core/background_task.gd")
const GameSettings := preload("res://scripts/core/game_settings.gd")
const ModPackConfig := preload("res://scripts/core/mod_pack_config.gd")
const Playlist := preload("res://scripts/audio/playlist.gd")

const BUS := &"Music"
## Silence between two songs.
const GAP_S := 3.0
## Previous starts a song over once it has played this long.
const RESTART_AFTER_S := 3.0
# The nearest to its end that a song can be moved.
const END_S := 0.1

## Where the music packs are.
var mods_dir := "user://mods/"

var _songs: Array[Dictionary] = []
# The song in the player, from when it is loaded until the next one is.
var _song := {}
var _playlist: Playlist
# What `names` gives for the player's own files by path, and those whose tags are still to be read.
var _names := {}
var _unread := PackedStringArray()
var _reading := false
var _player: AudioStreamPlayer
var _gap: Timer
var _cover: Texture2D
var _paused := false
# The newest song asked for; a load that finishes after another was asked for is dropped.
var _request := 0
# Songs in a row that could not be read.
var _unreadable := 0

func _ready() -> void:
	process_mode = Node.PROCESS_MODE_ALWAYS
	_player = AudioStreamPlayer.new()
	_player.bus = BUS
	_player.finished.connect(_on_finished)
	add_child(_player)
	_gap = Timer.new()
	_gap.one_shot = true
	_gap.wait_time = GAP_S
	_gap.timeout.connect(func(): _play(_playlist.next()))
	add_child(_gap)

## Lets go of the song, so its playback is not held when the game quits.
func _exit_tree() -> void:
	_request += 1
	_player.stop()
	_player.stream = null

## Reads the player's sources and the enabled packs, then starts on the first song, or on
## any when shuffled. Called again after the sources changed, it starts over with the new list.
func start() -> void:
	_request += 1
	var request := _request
	var songs := await _find(ProjectSettings.globalize_path(mods_dir), ModPackConfig.load_enabled_pack_ids(),
		GameSettings.get_music_sources())
	if request != _request:
		return
	_songs = songs
	_names = {}
	_playlist = Playlist.new(_songs.size())
	_playlist.set_shuffled(GameSettings.get_music_shuffled())
	_paused = GameSettings.get_music_paused()
	_unreadable = 0
	if _songs.is_empty():
		_fall_silent()
	else:
		_play(_playlist.next())

# The songs of the player's `sources` in their order, then of the packs in `mods` whose ids are in
# `enabled`, packs in name order. The disk is read off the main thread.
func _find(mods: String, enabled: Array, sources: PackedStringArray) -> Array[Dictionary]:
	var found := await BackgroundTask.run(get_tree(), func() -> Dictionary:
		var own := []
		for path in sources:
			own.append(MusicFiles.source(path))
		return {"own": own, "packs": MusicFiles.packs(mods)})
	var songs: Array[Dictionary] = []
	for index in sources.size():
		var source: Dictionary = found.own[index]
		if not source.error.is_empty():
			MetrumDebug.log("events", "music: %s cannot be read: %s" % [sources[index], source.error])
		elif source.skipped > 0:
			MetrumDebug.log("events", "music: %s names %d file(s) that cannot be played" % [sources[index], source.skipped])
		for file: String in source.files:
			songs.append({"file": file})
	for pack: Dictionary in found.packs:
		var id := String(pack.path).get_file()
		if not id in enabled:
			continue
		if pack.has("error"):
			MetrumDebug.log("events", "music: pack %s cannot be read: %s" % [id, pack.error])
			continue
		songs.append_array(pack.songs)
	return songs

## Whether there is a song to show and play.
func available() -> bool:
	return not _song.is_empty()

## The song taken up, as MusicFiles.packs gives it; the player's own has only `file`, `title` and
## `artist`, which may be empty. Empty without one.
func song() -> Dictionary:
	return _song

## The song's picture; null when it has none.
func cover() -> Texture2D:
	return _cover

func length_s() -> float:
	return _player.stream.get_length() if _player.stream != null else 0.0

## How far the song has played; its whole length in the silence after it.
func position_s() -> float:
	if _player.stream == null:
		return 0.0
	return length_s() if not _gap.is_stopped() else _player.get_playback_position()

func is_paused() -> bool:
	return _paused

func is_shuffled() -> bool:
	return _playlist != null and _playlist.shuffled

## Pauses or resumes, and remembers it for the next launch.
func toggle_paused() -> void:
	_paused = not _paused
	_player.stream_paused = _paused
	_gap.paused = _paused
	GameSettings.save_music_paused(_paused)
	state_changed.emit()

## Switches shuffling, and remembers it for the next launch.
func toggle_shuffled() -> void:
	if _playlist == null:
		return
	_playlist.set_shuffled(not _playlist.shuffled)
	GameSettings.save_music_shuffled(_playlist.shuffled)
	state_changed.emit()

## Goes to `seconds` of the song, also from the silence after it. Paused, it stays paused.
func seek(seconds: float) -> void:
	if not available():
		return
	_gap.stop()
	# Not AudioStreamPlayer.seek, which ignores a paused player. An MP3 asked for its very end
	# would start over.
	_player.play(clampf(seconds, 0.0, maxf(length_s() - END_S, 0.0)))
	_player.stream_paused = _paused

func next() -> void:
	if available():
		_play(_playlist.next())

## The song from its start once it has played a little, otherwise the one before.
func previous() -> void:
	if available():
		_play(_playlist.current if position_s() > RESTART_AFTER_S else _playlist.previous())

## Plays the song `index` of the list from its start, also when the music was paused.
func play_song(index: int) -> void:
	if _paused:
		toggle_paused()
	_play(_playlist.go_to(index))

## How many songs the list has.
func song_count() -> int:
	return _songs.size()

## `title` and `artist` of the list's song `index`. One of the player's own has its file's name until
## its tags are read, off the main thread; `names_read` follows. Asked only for the rows in view.
func names(index: int) -> Dictionary:
	var entry := _songs[index]
	if entry.has("title"):
		return entry
	if not _names.has(entry.file):
		_names[entry.file] = {"title": entry.file.get_file().get_basename(), "artist": ""}
		_unread.append(entry.file)
		if _unread.size() == 1:
			_read_names.call_deferred()
	return _names[entry.file]

# Until no file is left; those asked for meanwhile come in the next turn.
func _read_names() -> void:
	if _reading:
		return
	_reading = true
	while not _unread.is_empty():
		var files := _unread
		_unread = PackedStringArray()
		_names.merge(await BackgroundTask.run(get_tree(), func() -> Dictionary:
			var read := {}
			for file in files:
				var tags: Dictionary = MusicFiles.tags(file)
				read[file] = {"title": tags.title, "artist": tags.artist}
			return read), true)
		names_read.emit()
	_reading = false

## The place in the list of the song taken up.
func song_index() -> int:
	return _playlist.current if _playlist != null else -1

## The credit of every pack song in the list, with its licence and source, for the credits window
## and for a video's description. The player's own files carry none.
func credits_text() -> String:
	var parts := PackedStringArray()
	for entry in _songs:
		if not entry.has("credit"):
			continue
		var lines := PackedStringArray([entry.credit])
		for link: String in [entry.license_url, entry.source]:
			if not link.is_empty():
				lines.append(link)
		parts.append("\n".join(lines))
	return "\n\n".join(parts)

# Reads the song's file, tags and picture off the main thread, then plays it.
func _play(index: int) -> void:
	_request += 1
	var request := _request
	var entry := _songs[index]
	_gap.stop()
	_player.stop()
	var loaded := await BackgroundTask.run(get_tree(), _load.bind(entry.file, entry.get("cover", ""), not entry.has("title")))
	if request != _request:
		return
	if loaded.get("stream") == null:
		MetrumDebug.log("events", "music: %s could not be read as sound: %s" % [entry.file, loaded.get("error", "")])
		_unreadable += 1
		if _unreadable < _songs.size():
			_play(_playlist.next())
		else:
			_fall_silent()
		return
	_unreadable = 0
	_song = entry.merged(loaded.tags)
	_cover = ImageTexture.create_from_image(loaded.cover) if loaded.cover != null else null
	_player.stream = loaded.stream
	_player.play()
	_player.stream_paused = _paused
	song_changed.emit()

func _fall_silent() -> void:
	_gap.stop()
	_player.stop()
	_player.stream = null
	_song = {}
	_cover = null
	state_changed.emit()

# On a worker thread. A song whose pack does not name it is named by its own tags.
static func _load(file: String, cover_file: String, own: bool) -> Dictionary:
	var loaded := {"stream": null, "cover": null, "tags": {}}
	var stream: AudioStream
	match file.get_extension().to_lower():
		"mp3":
			stream = AudioStreamMP3.load_from_file(file)
		"ogg":
			stream = AudioStreamOggVorbis.load_from_file(file)
		"wav":
			stream = AudioStreamWAV.load_from_file(file)
		"flac":
			var sound: Dictionary = MusicFiles.decode_flac(file)
			if sound.has("error"):
				loaded.error = sound.error
			else:
				var samples := AudioStreamWAV.new()
				samples.format = AudioStreamWAV.FORMAT_16_BITS
				samples.stereo = sound.stereo
				samples.mix_rate = sound.rate
				samples.data = sound.data
				stream = samples
	if stream == null or stream.get_length() <= 0.0:
		return loaded
	loaded.stream = stream
	if not cover_file.is_empty():
		loaded.cover = Image.load_from_file(cover_file)
	elif own:
		var tags: Dictionary = MusicFiles.tags(file)
		loaded.tags = {"title": tags.title, "artist": tags.artist}
		loaded.cover = _picture(tags.picture, tags.picture_kind)
	return loaded

static func _picture(bytes: PackedByteArray, kind: String) -> Image:
	var image := Image.new()
	var error := ERR_UNAVAILABLE
	match kind:
		"jpg":
			error = image.load_jpg_from_buffer(bytes)
		"png":
			error = image.load_png_from_buffer(bytes)
		"webp":
			error = image.load_webp_from_buffer(bytes)
	return image if error == OK and not image.is_empty() else null

func _on_finished() -> void:
	_gap.start()

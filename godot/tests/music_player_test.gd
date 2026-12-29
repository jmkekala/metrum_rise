# SPDX-License-Identifier: GPL-3.0-or-later

## The music player (`SOUND-03`): the playlist's order and shuffle, songs only from enabled packs,
## the `Music` autoload playing, pausing, moving on and skipping a file it cannot read, and the
## panel's icon and card; the player's own folders and playlists, their saved paths and FLAC files.
## The MP3 files are silence written here.
extends SceneTree

const GameSettings := preload("res://scripts/core/game_settings.gd")
const ModPackConfig := preload("res://scripts/core/mod_pack_config.gd")
const MusicPanel := preload("res://scripts/ui/music_panel.gd")
const SoundOptions := preload("res://scripts/ui/sound_options.gd")
const Playlist := preload("res://scripts/audio/playlist.gd")

const MODS := "user://music_player_test/"
## One MPEG-1 layer 3 frame at 128 kbit/s and 44.1 kHz lasts 1152 samples.
const FRAME_S := 1152.0 / 44100.0
## The Rust tests' quarter second of sound with tags and a picture.
const TONE := "res://tests/fixtures/music/tone.flac"

var _failures := 0

func _initialize() -> void:
	_test_order()
	_test_shuffle()
	_run()

func _run() -> void:
	await process_frame
	_write_pack("songs", ["Broken", "Long", "Short"], {"Broken": 0.0, "Long": 20.0, "Short": 1.0})
	_write_pack("unused", ["Unused"], {"Unused": 1.0})
	ModPackConfig.save_enabled_pack_ids(["songs"])
	var music := root.get_node("Music")
	var host := Control.new()
	host.size = Vector2(1280, 720)
	root.add_child(host)
	var panel := MusicPanel.new()
	panel.setup(host, 24.0)
	host.add_child(panel)
	_expect(not panel.visible and not music.available(), "no icon before there is a song")

	music.mods_dir = MODS
	music.start()
	await music.song_changed
	_expect(music.song().title == "Long", "the unreadable first song is skipped: %s" % music.song().title)
	_expect(is_equal_approx(snappedf(music.length_s(), 0.1), 20.0), "its length is known: %f" % music.length_s())
	_expect(panel.visible, "the icon shows with a song")
	_expect(_card(host) != null and _button(host, "Next") == null, "a new song shows the card without buttons")

	await create_timer(0.4).timeout
	_expect(music.position_s() > 0.1, "the song plays: %f" % music.position_s())
	music.toggle_paused()
	await create_timer(0.1).timeout
	var held: float = music.position_s()
	await create_timer(0.3).timeout
	_expect(held > 0.1 and is_equal_approx(music.position_s(), held), "a pause holds the place: %f, %f" % [held, music.position_s()])
	_expect(GameSettings.get_music_paused(), "a pause is remembered")
	music.toggle_paused()
	await create_timer(0.3).timeout
	_expect(music.position_s() > held, "resuming goes on from there")

	panel._open()
	for title in ["Previous", "Pause", "Next", "Shuffle"]:
		_expect(_button(host, title) != null, "the open card has %s" % title)
	panel._on_pressed()
	await create_timer(0.6).timeout
	_expect(_card(host) != null, "a click on the icon keeps the card open")
	panel._on_pressed()
	await process_frame
	_expect(_card(host) == null, "the next click closes it")

	music.next()
	await music.song_changed
	_expect(music.song().title == "Short", "Next: %s" % music.song().title)
	music.previous()
	await music.song_changed
	_expect(music.song().title == "Long", "Previous soon after a start goes back: %s" % music.song().title)
	music._player.seek(8.0)
	await create_timer(0.2).timeout
	music.previous()
	await music.song_changed
	_expect(music.song().title == "Long" and music.position_s() < 1.0, "Previous later on starts the song over")
	music.next()
	await music.song_changed
	await create_timer(1.8).timeout
	_expect(music.song().title == "Short" and is_equal_approx(music.position_s(), music.length_s()),
		"silence after a song: %f of %f" % [music.position_s(), music.length_s()])
	await music.song_changed
	_expect(music.song().title == "Long", "the list goes round by itself: %s" % music.song().title)

	var credits: String = music.credits_text()
	_expect("Long by Nobody" in credits and not "Unused" in credits, "credits name the songs of the enabled packs")
	music.toggle_shuffled()
	_expect(music.is_shuffled() and GameSettings.get_music_shuffled(), "shuffle is remembered")
	music.toggle_shuffled()
	await _test_own_music(music, host, panel)
	host.free()
	music._exit_tree()
	# The audio server releases a stopped playback on a later mix.
	await create_timer(0.3).timeout
	print("music_player_test: %s" % ("ok" if _failures == 0 else "%d failures" % _failures))
	quit(1 if _failures > 0 else 0)

# Options lists a folder and a playlist, Apply saves them and the player starts over with them,
# the player's own before the packs'.
func _test_own_music(music: Node, host: Control, panel: Button) -> void:
	var own := ProjectSettings.globalize_path(MODS).path_join("own")
	DirAccess.make_dir_recursive_absolute(own.path_join("album"))
	_write_song(own.path_join("album/01 First.mp3"), 5.0)
	DirAccess.copy_absolute(ProjectSettings.globalize_path(TONE), own.path_join("album/02.flac"))
	_write(own.path_join("mine.m3u"), "#EXTM3U\nalbum/01 First.mp3\ngone.mp3\n")
	var options := SoundOptions.new()
	root.add_child(options)
	options.add_source(own.path_join("album"))
	options.add_source(own.path_join("mine.m3u"))
	options.add_source(own.path_join("mine.m3u"))
	_expect(options.has_pending_changes() and GameSettings.get_music_sources().is_empty(), "sources wait for Apply")
	_expect(options.apply_changes() == OK and not options.has_pending_changes(), "Apply takes them")
	_expect(GameSettings.get_music_sources() == PackedStringArray([own.path_join("album"), own.path_join("mine.m3u")]),
		"the paths are remembered, each once: %s" % [GameSettings.get_music_sources()])
	await music.song_changed
	_expect(music.song().title == "01 First" and music.song().artist.is_empty(), "a song without tags has its file's name")
	panel._open()
	_expect(_card(host).find_child("Licence", true, false) == null, "an own song shows no licence")
	music.next()
	await music.song_changed
	_expect(music.song().title == "Yö" and music.song().artist == "Björk", "a FLAC is named by its tags: %s" % music.song())
	_expect(is_equal_approx(music.length_s(), 0.25), "and decoded: %f s" % music.length_s())
	_expect(music.cover() != null and music.cover().get_width() == 8, "with its picture")
	music.next()
	await music.song_changed
	_expect(music.song().title == "01 First", "then the playlist's: %s" % music.song())
	music.next()
	await music.song_changed
	_expect(music.song().title == "Long", "then the packs': %s" % music.song())
	options.remove_source(own.path_join("album"))
	options.remove_source(own.path_join("mine.m3u"))
	options.apply_changes()
	await music.song_changed
	_expect(music.song().title == "Long" and GameSettings.get_music_sources().is_empty(), "removed, only the packs' are left")
	ModPackConfig.save_enabled_pack_ids([])
	music.start()
	await music.state_changed
	_expect(not music.available() and not panel.visible and _card(host) == null, "no song, no icon")
	options.free()

func _test_order() -> void:
	var list := Playlist.new(3)
	_expect([list.next(), list.next(), list.next(), list.next()] == [0, 1, 2, 0], "in order, round and round")
	_expect(list.previous() == 2, "back over the start")
	_expect(Playlist.new(0).next() == -1, "an empty list has no song")

func _test_shuffle() -> void:
	for seed_value in 20:
		var list := Playlist.new(5, seed_value)
		list.set_shuffled(true)
		var played: Array[int] = []
		for step in 5:
			played.append(list.next())
		var sorted := played.duplicate()
		sorted.sort()
		_expect(sorted == [0, 1, 2, 3, 4], "each song once before any repeats: %s" % [played])
		_expect(list.next() != played[4], "no song twice in a row over a new round")
		_expect(list.previous() == played[4] and list.previous() == played[3], "back through what was played")
		_expect(list.next() == played[4], "and forward again the same way")
	var single := Playlist.new(1, 1)
	single.set_shuffled(true)
	_expect([single.next(), single.next()] == [0, 0], "one song repeats")

func _card(host: Control) -> Node:
	for child in host.get_children():
		if child is PanelContainer and not child.is_queued_for_deletion():
			return child
	return null

func _button(host: Control, title: String) -> Node:
	var card := _card(host)
	return card.find_child(title, true, false) if card != null else null

# A pack of `titles` in order, each a silent song of `seconds` length, or no MP3 at all for 0.
func _write_pack(id: String, titles: Array, seconds: Dictionary) -> void:
	var dir := ProjectSettings.globalize_path(MODS).path_join(id)
	DirAccess.make_dir_recursive_absolute(dir.path_join("music"))
	_write(dir.path_join("pack.toml"), ("pack_id = \"%s\"\nschema_version = 1\ndisplay_name = \"T\"\n"
		+ "version = \"1.0.0\"\nauthor = \"T\"\nlicense = \"CC0-1.0\"\n") % id)
	var manifest := "format = 1\n"
	for title: String in titles:
		manifest += ("[[song]]\ntitle = \"%s\"\nartist = \"Nobody\"\nlicense = \"CC0 1.0\"\n"
			+ "credit = \"%s by Nobody\"\nfile = \"%s.mp3\"\n") % [title, title, title]
		_write_song(dir.path_join("music/%s.mp3" % title), seconds[title])
	_write(dir.path_join("music.toml"), manifest)

func _write_song(path: String, seconds: float) -> void:
	var frame := PackedByteArray([0xFF, 0xFB, 0x90, 0x64])
	frame.resize(417)
	var song := PackedByteArray()
	for index in roundi(seconds / FRAME_S):
		song.append_array(frame)
	FileAccess.open(path, FileAccess.WRITE).store_buffer(song if not song.is_empty() else "not audio".to_utf8_buffer())

func _write(path: String, text: String) -> void:
	FileAccess.open(path, FileAccess.WRITE).store_string(text)

func _expect(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("FAIL music_player_test: ", what)

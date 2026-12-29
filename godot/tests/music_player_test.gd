# SPDX-License-Identifier: GPL-3.0-or-later

## The music player (`SOUND-03`): the playlist's order and shuffle, songs only from enabled packs,
## the `Music` autoload playing, pausing, moving on and skipping a file it cannot read, and the
## panel's icon and card; the player's own folders and playlists, their saved paths and FLAC files.
## The MP3 files are silence written here.
extends SceneTree

const GameSettings := preload("res://scripts/core/game_settings.gd")
const ModPackConfig := preload("res://scripts/core/mod_pack_config.gd")
const MusicPanel := preload("res://scripts/ui/music_panel.gd")
const SongList := preload("res://scripts/ui/song_list.gd")
const SoundOptions := preload("res://scripts/ui/sound_options.gd")
const Playlist := preload("res://scripts/audio/playlist.gd")

const MODS := "user://music_player_test/"
## One MPEG-1 layer 3 frame at 128 kbit/s and 44.1 kHz lasts 1152 samples.
const FRAME_S := 1152.0 / 44100.0
## The Rust tests' quarter second of sound with tags and a picture.
const TONE := "res://tests/fixtures/music/tone.flac"

var _failures := 0
# How often the player has taken up a song.
var _changes := 0

func _initialize() -> void:
	_test_order()
	_test_shuffle()
	_run()

func _run() -> void:
	await process_frame
	await _test_list_scroll()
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
	music.song_changed.connect(func(): _changes += 1)
	await _change(music.start)
	_expect(music.song().title == "Long", "the unreadable first song is skipped: %s" % music.song().title)
	_expect(is_equal_approx(snappedf(music.length_s(), 0.1), 20.0), "its length is known: %f" % music.length_s())
	_expect(panel.visible, "the icon shows with a song")
	_expect(_card(host) != null and _button(host, "Next") == null, "a new song shows the card without buttons")

	_expect(await _until(func(): return music.position_s() > 0.1), "the song plays: %f" % music.position_s())
	music.toggle_paused()
	await create_timer(0.1).timeout
	var held: float = music.position_s()
	await create_timer(0.3).timeout
	_expect(held > 0.1 and is_equal_approx(music.position_s(), held), "a pause holds the place: %f, %f" % [held, music.position_s()])
	_expect(GameSettings.get_music_paused(), "a pause is remembered")
	music.toggle_paused()
	_expect(await _until(func(): return music.position_s() > held), "resuming goes on from there")
	_expect(music.position_s() < 19.0 and music.song().title == "Long", "in the same song")

	panel._open()
	for title in ["Playlist", "Previous", "Pause", "Next", "Shuffle"]:
		_expect(_button(host, title) != null, "the open card has %s" % title)
	panel._on_pressed()
	await create_timer(0.6).timeout
	_expect(_card(host) != null, "a click on the icon keeps the card open")
	await _test_line(music, host)
	panel._on_pressed()
	await process_frame
	_expect(_card(host) == null, "the next click closes it")

	# Paused, no song ends by itself however slowly the test runs.
	_expect(music.is_paused(), "still paused")
	await _change(music.next)
	_expect(music.song().title == "Short", "Next: %s" % music.song().title)
	await _change(music.previous)
	_expect(music.song().title == "Long", "Previous soon after a start goes back: %s" % music.song().title)
	music.seek(8.0)
	_expect(await _until(func(): return music.position_s() >= 8.0), "eight seconds in")
	await _change(music.previous)
	_expect(music.song().title == "Long" and music.position_s() < 1.0, "Previous later on starts the song over")
	await _change(music.next)
	music.toggle_paused()
	await music._player.finished
	_expect(music.song().title == "Short" and is_equal_approx(music.position_s(), music.length_s()),
		"silence after a song: %f of %f" % [music.position_s(), music.length_s()])
	music.toggle_paused()
	music.seek(0.2)
	await process_frame
	_expect(music.song().title == "Short" and music.position_s() < 0.5, "going back out of that silence: %f" % music.position_s())
	await _change(music.toggle_paused)
	_expect(music.song().title == "Long", "the list goes round by itself: %s" % music.song().title)

	var credits: String = music.credits_text()
	_expect("Long by Nobody" in credits and not "Unused" in credits, "credits name the songs of the enabled packs")
	music.toggle_shuffled()
	_expect(music.is_shuffled() and GameSettings.get_music_shuffled(), "shuffle is remembered")
	music.toggle_shuffled()
	await _test_list(music, host, panel)
	await _test_own_music(music, host, panel)
	host.free()
	music._exit_tree()
	# The audio server releases a stopped playback on a later mix.
	await create_timer(0.3).timeout
	print("music_player_test: %s" % ("ok" if _failures == 0 else "%d failures" % _failures))
	quit(1 if _failures > 0 else 0)

# Whether `done` comes true, within a time that a loaded machine needs too.
func _until(done: Callable) -> bool:
	var limit := Time.get_ticks_msec() + 30000
	while not done.call() and Time.get_ticks_msec() < limit:
		await process_frame
	return done.call()

# Does `action` and waits for the song it brings. The reading may be over before `action` returns,
# and an await on the signal would then wait for the song after.
func _change(action: Callable) -> void:
	var changes := _changes
	action.call()
	_expect(await _until(func(): return _changes > changes), "a song follows")

# The 20 s song's progress line: a click while it plays; paused, as it stays after this, a drag that
# leaves the card and the wheel.
func _test_line(music: Node, host: Control) -> void:
	var line: Control = _button(host, "Line")
	var area := line.get_global_rect()
	_mouse(MOUSE_BUTTON_LEFT, true, area.position + area.size * Vector2(0.5, 0.5))
	_mouse(MOUSE_BUTTON_LEFT, false, area.position + area.size * Vector2(0.5, 0.5))
	_expect(absf(music.position_s() - 10.0) < 0.5, "a click half way goes there: %f" % music.position_s())
	music.toggle_paused()
	await create_timer(0.1).timeout
	var held: float = music.position_s()
	line = _button(host, "Line")
	_mouse(MOUSE_BUTTON_LEFT, true, area.position + area.size * Vector2(0.5, 0.5))
	var drag := InputEventMouseMotion.new()
	drag.button_mask = MOUSE_BUTTON_MASK_LEFT
	drag.position = area.position + Vector2(area.size.x * 0.25, 300.0)
	drag.global_position = drag.position
	root.push_input(drag)
	await process_frame
	_expect(is_equal_approx(music.position_s(), held), "a drag leaves the song alone until the button is up")
	_mouse(MOUSE_BUTTON_LEFT, false, drag.position)
	await create_timer(0.2).timeout
	_expect(absf(music.position_s() - 5.0) < 0.1, "then it goes there and stays paused: %f" % music.position_s())
	_mouse(MOUSE_BUTTON_WHEEL_UP, true, area.get_center())
	await create_timer(0.1).timeout
	_expect(absf(music.position_s() - 15.0) < 0.1, "the wheel goes 10 s forward: %f" % music.position_s())
	_mouse(MOUSE_BUTTON_WHEEL_DOWN, true, area.get_center())
	_mouse(MOUSE_BUTTON_WHEEL_DOWN, true, area.get_center())
	await create_timer(0.1).timeout
	_expect(music.position_s() < 0.1, "and back, not past the start: %f" % music.position_s())
	_expect(music.song().title == "Long" and music.is_paused(), "still the same song, paused")

# The Playlist button shows every song; a click on one plays it, also when paused.
func _test_list(music: Node, host: Control, panel: Button) -> void:
	music.toggle_paused()
	panel._on_pressed()
	_expect(_button(host, "Songs") == null, "the card opens without the playlist")
	_button(host, "Playlist").pressed.emit()
	await process_frame
	await process_frame
	var songs: Control = _button(host, "Songs")
	_expect(songs != null and songs.count == 3 and songs._names.call(2).title == "Short", "the playlist names every song")
	_expect(songs.current == music.song_index(), "with the one playing marked")
	var at: Vector2 = songs.row_rect(2).get_center()
	await _change(func():
		_mouse(MOUSE_BUTTON_LEFT, true, at)
		_mouse(MOUSE_BUTTON_LEFT, false, at))
	_expect(music.song().title == "Short" and not music.is_paused(), "a click plays that song: %s" % music.song().title)
	_expect(_button(host, "Songs").current == 2, "and the list, still open, marks it")
	music.toggle_paused()
	panel._on_pressed()
	_expect(_card(host) == null, "closed")

func _mouse(button: MouseButton, pressed: bool, at: Vector2) -> void:
	var event := InputEventMouseButton.new()
	event.button_index = button
	event.pressed = pressed
	event.position = at
	event.global_position = at
	root.push_input(event)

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
	var changes := _changes
	_expect(options.apply_changes() == OK and not options.has_pending_changes(), "Apply takes them")
	_expect(GameSettings.get_music_sources() == PackedStringArray([own.path_join("album"), own.path_join("mine.m3u")]),
		"the paths are remembered, each once: %s" % [GameSettings.get_music_sources()])
	await _until(func(): return _changes > changes)
	_expect(music.song().title == "01 First" and music.song().artist.is_empty(), "a song without tags has its file's name")
	panel._open()
	_expect(_card(host).find_child("Licence", true, false) == null, "an own song shows no licence")
	_expect(music.names(1) == {"title": "02", "artist": ""}, "listed by its file's name at first")
	await _until(func(): return music.names(1).artist == "Björk")
	_expect(music.names(1) == {"title": "Yö", "artist": "Björk"}, "then by its tags: %s" % music.names(1))
	_expect(music.names(0).title == "01 First" and music.names(3).artist == "Nobody", "without tags, and a pack's")
	await _change(music.next)
	_expect(music.song().title == "Yö" and music.song().artist == "Björk", "a FLAC is named by its tags: %s" % music.song())
	_expect(is_equal_approx(music.length_s(), 0.25), "and decoded: %f s" % music.length_s())
	_expect(music.cover() != null and music.cover().get_width() == 8, "with its picture")
	await _change(music.next)
	_expect(music.song().title == "01 First", "then the playlist's: %s" % music.song())
	await _change(music.next)
	_expect(music.song().title == "Long", "then the packs': %s" % music.song())
	options.remove_source(own.path_join("album"))
	options.remove_source(own.path_join("mine.m3u"))
	await _change(options.apply_changes)
	_expect(music.song().title == "Long" and GameSettings.get_music_sources().is_empty(), "removed, only the packs' are left")
	ModPackConfig.save_enabled_pack_ids([])
	music.start()
	await _until(func(): return not music.available())
	_expect(not music.available() and not panel.visible and _card(host) == null, "no song, no icon")
	options.free()

func _test_order() -> void:
	var list := Playlist.new(3)
	_expect([list.next(), list.next(), list.next(), list.next()] == [0, 1, 2, 0], "in order, round and round")
	_expect(list.previous() == 2, "back over the start")
	_expect(list.go_to(1) == 1 and list.next() == 2, "on from a chosen song")
	_expect(Playlist.new(0).next() == -1, "an empty list has no song")

# The list opens on the song playing, and holds its place while that song stays in view.
func _test_list_scroll() -> void:
	for case: Array in [[0, -1, 0], [50, -1, 47], [50, 45, 45], [50, 50, 50], [50, 51, 47], [50, 42, 47], [99, -1, 92]]:
		var list := SongList.new()
		list.size = Vector2(200, 176)
		root.add_child(list)
		var row := list._row_height()
		list.setup(100, case[0], func(index: int) -> Dictionary: return {"title": str(index), "artist": ""}, int(case[1] * row) if case[1] >= 0 else -1)
		await process_frame
		await process_frame
		_expect(is_equal_approx(list.scroll_vertical / row, case[2]), "song %d from row %d: row %f" % [case[0], case[1], list.scroll_vertical / row])
		list.free()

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
	var chosen := Playlist.new(4, 2)
	chosen.set_shuffled(true)
	var first := chosen.next()
	var pick := (first + 1) % 4
	_expect(chosen.go_to(pick) == pick and not chosen.next() in [first, pick] and not chosen.next() in [first, pick],
		"a chosen song counts as played this round")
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

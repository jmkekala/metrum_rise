# SPDX-License-Identifier: GPL-3.0-or-later

## Sound options panel (`SOUND-01`): a volume per audio bus, the player's own music (`SOUND-03`)
## and the sound workshop's folder.
##
## A volume is heard while its slider moves; Cancel puts the saved volumes back and Apply saves
## them (the `sound` settings, GameSettings.SOUND_VOLUME_KEYS). Folders and playlists of music are
## saved with Apply too, and the music player starts over with them.
extends VBoxContainer

const GameSettings = preload("res://scripts/core/game_settings.gd")
const OptionsRows = preload("res://scripts/ui/options_rows.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")

signal dirty_changed(has_pending_changes: bool)

const ROWS := [
	["Master", "Master volume", "Every sound in the game."],
	["Music", "Music", "Your own music and the songs of music packs."],
	["UI", "Interface", "Buttons, tools and menus."],
	["World", "World", "Building, bulldozing and traffic."],
	["Ambience", "Ambience", "Forests, water, streets and wind."],
]
const STEP := 5

var _initial := {}            # bus -> percent
var _pending := {}            # bus -> percent
var _sliders := {}            # bus -> HSlider
var _labels := {}             # bus -> Label
var _syncing := false
var _workshop_label: Label
var _initial_sources := PackedStringArray()
var _sources := PackedStringArray()
var _source_list: VBoxContainer

func _ready() -> void:
	_build_ui()
	refresh()

func _build_ui() -> void:
	size_flags_horizontal = Control.SIZE_EXPAND_FILL
	add_theme_constant_override("separation", 0)
	add_child(OptionsRows.heading("Volume"))
	for spec: Array in ROWS:
		var bus: String = spec[0]
		var value := HBoxContainer.new()
		value.add_theme_constant_override("separation", 12)
		var slider := OptionsRows.slider(0, 100, STEP)
		slider.value_changed.connect(_on_slider_changed.bind(bus))
		value.add_child(slider)
		var label := Label.new()
		label.custom_minimum_size.x = UIStyle.scaled_px(48.0)
		label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		UIStyle.set_font_size(label, 14)
		label.add_theme_color_override("font_color", UIStyle.TEXT_PRIMARY)
		value.add_child(label)
		_sliders[bus] = slider
		_labels[bus] = label
		add_child(OptionsRows.row(spec[1], value, spec[2]))
	_build_sources()
	add_child(OptionsRows.heading("Sound workshop"))
	_workshop_label = Label.new()
	_workshop_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_workshop_label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_workshop_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_workshop_label.clip_text = true
	UIStyle.set_font_size(_workshop_label, 13)
	_workshop_label.add_theme_color_override("font_color", UIStyle.TEXT_DIM)
	add_child(OptionsRows.row("Folder", _workshop_label,
		"Sounds put here replace the game's. Change it with sound workshop in the console."))

func refresh() -> void:
	for spec: Array in ROWS:
		var bus: String = spec[0]
		_initial[bus] = GameSettings.get_sound_volume(bus)
		_pending[bus] = _initial[bus]
		GameSettings.apply_sound_volume(bus, _pending[bus])
	var sound := get_node_or_null("/root/Sound")
	if _workshop_label != null:
		_workshop_label.text = sound.workshop_dir() if sound != null else ""
		_workshop_label.tooltip_text = _workshop_label.text
	_initial_sources = GameSettings.get_music_sources()
	_sources = _initial_sources.duplicate()
	_list_sources()
	_sync_sliders()
	_emit_dirty_state()

func has_pending_changes() -> bool:
	return _pending != _initial or _sources != _initial_sources

func apply_changes() -> Error:
	for bus: String in _pending:
		if _pending[bus] != _initial[bus]:
			var err := GameSettings.save_sound_volume(bus, _pending[bus])
			if err != OK:
				return err
	_initial = _pending.duplicate()
	if _sources != _initial_sources:
		var err := GameSettings.save_music_sources(_sources)
		if err != OK:
			return err
		_initial_sources = _sources.duplicate()
		var music := get_node_or_null("/root/Music")
		if music != null:
			music.start()
	_emit_dirty_state()
	return OK

func reset_defaults() -> void:
	for bus: String in _pending:
		_pending[bus] = GameSettings.default_sound_volume(bus)
		GameSettings.apply_sound_volume(bus, _pending[bus])
	_sync_sliders()
	_emit_dirty_state()

# "Your music": the two add buttons beside the heading, then one row per folder or playlist.
func _build_sources() -> void:
	var header := HBoxContainer.new()
	header.add_theme_constant_override("separation", 8)
	var title := OptionsRows.heading("Your music")
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_child(title)
	for spec: Array in [["AddFolder", "Add folder…", FileDialog.FILE_MODE_OPEN_DIR],
			["AddPlaylist", "Add playlist…", FileDialog.FILE_MODE_OPEN_FILE]]:
		var button := UIStyle.menu_text_button(spec[1], 12, false)
		button.name = spec[0]
		button.size_flags_vertical = Control.SIZE_SHRINK_END
		button.pressed.connect(_pick_source.bind(spec[2]))
		header.add_child(button)
	add_child(header)
	_source_list = VBoxContainer.new()
	_source_list.name = "Sources"
	_source_list.add_theme_constant_override("separation", 0)
	add_child(_source_list)

func _pick_source(mode: FileDialog.FileMode) -> void:
	var picker := FileDialog.new()
	picker.title = "Add a folder of music" if mode == FileDialog.FILE_MODE_OPEN_DIR else "Add a playlist"
	picker.file_mode = mode
	picker.access = FileDialog.ACCESS_FILESYSTEM
	if mode == FileDialog.FILE_MODE_OPEN_FILE:
		picker.filters = PackedStringArray(["*.m3u, *.m3u8 ; M3U playlists"])
	picker.current_dir = OS.get_system_dir(OS.SYSTEM_DIR_MUSIC)
	var taken := func(path: String):
		picker.queue_free()
		add_source(path)
	picker.dir_selected.connect(taken)
	picker.file_selected.connect(taken)
	picker.canceled.connect(picker.queue_free)
	add_child(picker)
	picker.popup_centered_ratio(0.6)

## Lists the folder or playlist `path` of the player's own music; Apply saves it.
func add_source(path: String) -> void:
	if path in _sources:
		return
	_sources.append(path)
	_list_sources()
	_emit_dirty_state()

func remove_source(path: String) -> void:
	_sources.remove_at(_sources.find(path))
	_list_sources()
	_emit_dirty_state()

func _list_sources() -> void:
	for row in _source_list.get_children():
		_source_list.remove_child(row)
		row.queue_free()
	for path in _sources:
		var line := HBoxContainer.new()
		line.add_theme_constant_override("separation", 12)
		var there := DirAccess.dir_exists_absolute(path) or FileAccess.file_exists(path)
		var label := Label.new()
		label.text = path if there else "%s (not found)" % path
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		label.clip_text = true
		UIStyle.set_font_size(label, 14)
		label.add_theme_color_override("font_color", UIStyle.TEXT_PRIMARY if there else UIStyle.TEXT_ALERT)
		line.add_child(label)
		var remove := UIStyle.menu_text_button("Remove", 12, false)
		remove.pressed.connect(remove_source.bind(path), CONNECT_DEFERRED)
		line.add_child(remove)
		_source_list.add_child(OptionsRows.frame(line, path))
	if _sources.is_empty():
		var none := Label.new()
		none.text = "Add a folder or an M3U playlist to hear your own MP3, FLAC, Ogg and WAV files."
		none.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		none.add_theme_color_override("font_color", UIStyle.TEXT_DIM)
		UIStyle.set_font_size(none, 13)
		_source_list.add_child(OptionsRows.frame(none))

func _on_slider_changed(value: float, bus: String) -> void:
	if _syncing:
		return
	_pending[bus] = int(roundf(value))
	GameSettings.apply_sound_volume(bus, _pending[bus])
	_labels[bus].text = "%d%%" % _pending[bus]
	_emit_dirty_state()

func _sync_sliders() -> void:
	_syncing = true
	for bus: String in _sliders:
		_sliders[bus].value = _pending.get(bus, GameSettings.default_sound_volume(bus))
		_labels[bus].text = "%d%%" % int(_pending.get(bus, GameSettings.default_sound_volume(bus)))
	_syncing = false

func _emit_dirty_state() -> void:
	dirty_changed.emit(has_pending_changes())

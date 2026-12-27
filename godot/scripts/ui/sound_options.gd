# SPDX-License-Identifier: GPL-3.0-or-later

## Sound options panel (`SOUND-01`): a volume per audio bus and the sound workshop's folder.
##
## A volume is heard while its slider moves; Cancel puts the saved volumes back and Apply saves
## them (the `sound` settings, GameSettings.SOUND_VOLUME_KEYS).
extends VBoxContainer

const GameSettings = preload("res://scripts/core/game_settings.gd")
const OptionsRows = preload("res://scripts/ui/options_rows.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")

signal dirty_changed(has_pending_changes: bool)

const ROWS := [
	["Master", "Master volume", "Every sound in the game."],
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
	_sync_sliders()
	_emit_dirty_state()

func has_pending_changes() -> bool:
	return _pending != _initial

func apply_changes() -> Error:
	for bus: String in _pending:
		if _pending[bus] != _initial[bus]:
			var err := GameSettings.save_sound_volume(bus, _pending[bus])
			if err != OK:
				return err
	_initial = _pending.duplicate()
	_emit_dirty_state()
	return OK

func reset_defaults() -> void:
	for bus: String in _pending:
		_pending[bus] = GameSettings.DEFAULT_SOUND_VOLUME
		GameSettings.apply_sound_volume(bus, _pending[bus])
	_sync_sliders()
	_emit_dirty_state()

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
		_sliders[bus].value = _pending.get(bus, GameSettings.DEFAULT_SOUND_VOLUME)
		_labels[bus].text = "%d%%" % int(_pending.get(bus, GameSettings.DEFAULT_SOUND_VOLUME))
	_syncing = false

func _emit_dirty_state() -> void:
	dirty_changed.emit(has_pending_changes())

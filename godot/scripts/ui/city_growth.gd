# SPDX-License-Identifier: GPL-3.0-or-later

## One zone's page on the city's phone (`city_phone.gd`): its figures by name and the notes on what
## holds it back (`get_growth_overview`), as the phone's own cards. Sizes are in the UI's scale.
extends VBoxContainer

const UIStyle = preload("res://scripts/ui/ui_style.gd")
const CityStatusPanel = preload("res://scripts/ui/city_status_panel.gd")
# Rust's growth figures (`get_growth_overview().figures`) -> icon and name, in the order they are
# listed. Unknown keys still show last, with a generic icon and their key as the name.
const FIGURES := {
	"housing_needed": ["housing_needed", "Homes wanted"],
	"shops_needed": ["commercial", "Shops needed"],
	"jobs_needed": ["job_slots", "Jobs needed"],
	"vacant_homes": ["residential", "Vacant homes"],
	"job_slots": ["job_slots", "Open jobs"],
	"free_lots": ["free_lots", "Free lots"],
	"candidates": ["candidates", "Buildable lots"],
	"selected": ["selected", "Chosen to build"],
	"queued": ["queued", "Waiting to build"],
	"constructing": ["constructing", "Being built"],
}
# Steps on the way to a building: listed only while something is in them.
const STEPS: Array[String] = ["selected", "queued", "constructing"]
const CARD := Color(1.0, 1.0, 1.0, 0.07)
const RULE := Color(1.0, 1.0, 1.0, 0.09)

var _lines: Dictionary[String, Control] = {}
var _figures := VBoxContainer.new()
var _notes := VBoxContainer.new()
var _said := PackedStringArray()
var _warns := false


func _init() -> void:
	add_theme_constant_override("separation", int(UIStyle.scaled_px(10)))
	mouse_filter = Control.MOUSE_FILTER_PASS
	_figures.add_theme_constant_override("separation", 0)
	_notes.add_theme_constant_override("separation", int(UIStyle.scaled_px(8)))
	add_child(_card(_figures, 4))
	add_child(_notes)
	for key: String in FIGURES:
		_add_line(key)


## Shows a zone's `entry` of `get_growth_overview`: `figures` and `notes`. In place, so the page
## stays where it is scrolled.
func show_zone(entry: Dictionary) -> void:
	var figures: Dictionary = entry.get("figures", {})
	for key: String in figures:
		if not _lines.has(key):
			_add_line(key)
	var is_first := true
	for key in _lines:
		var line := _lines[key]
		var value := int(figures.get(key, 0))
		line.visible = figures.has(key) and (value > 0 or key not in STEPS)
		if not line.visible:
			continue
		var ink := UIStyle.TEXT_PRIMARY if value > 0 else UIStyle.TEXT_DIM
		var number: Label = line.get_meta(&"number")
		number.text = CityStatusPanel.format_count(value)
		number.add_theme_color_override("font_color", ink)
		(line.get_theme_stylebox("panel") as StyleBoxFlat).border_width_top = 0 if is_first else 1
		is_first = false
	_figures.get_parent().visible = not is_first
	# Before the first assessment the only note is that it waits for one: no warning.
	var notes := PackedStringArray(entry.get("notes", PackedStringArray()))
	var warns := not figures.is_empty()
	if notes == _said and warns == _warns:
		return
	_said = notes
	_warns = warns
	for old in _notes.get_children():
		_notes.remove_child(old)
		old.queue_free()
	for note in notes:
		_notes.add_child(_note(note, warns))


func _add_line(key: String) -> void:
	var spec: Array = FIGURES.get(key, ["asset", key.capitalize()])
	var row := HBoxContainer.new()
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.custom_minimum_size.y = UIStyle.scaled_px(42)
	row.add_theme_constant_override("separation", int(UIStyle.scaled_px(12)))
	row.add_child(_icon(spec[0], 22, UIStyle.TEXT_PRIMARY))
	var title := _label(spec[1], 17)
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(title)
	var number := _label("0", 19)
	row.add_child(number)
	var line := PanelContainer.new()
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var rule := StyleBoxFlat.new()
	rule.bg_color = Color.TRANSPARENT
	rule.border_color = RULE
	line.add_theme_stylebox_override("panel", rule)
	line.set_meta(&"number", number)
	line.add_child(row)
	_lines[key] = line
	_figures.add_child(line)


func _note(text: String, warns: bool) -> Control:
	var row := HBoxContainer.new()
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_theme_constant_override("separation", int(UIStyle.scaled_px(12)))
	if warns:
		var icon := _icon("warning", 22, UIStyle.SIGN_YELLOW)
		icon.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
		row.add_child(icon)
	var label := _label(text, 16)
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(label)
	return _card(row, 12)


func _card(inside: Control, ends: float) -> PanelContainer:
	var card := PanelContainer.new()
	card.mouse_filter = Control.MOUSE_FILTER_IGNORE
	inside.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var ground := StyleBoxFlat.new()
	ground.bg_color = CARD
	ground.set_corner_radius_all(int(UIStyle.scaled_px(16)))
	for side in [SIDE_LEFT, SIDE_RIGHT]:
		ground.set_content_margin(side, UIStyle.scaled_px(14))
	for side in [SIDE_TOP, SIDE_BOTTOM]:
		ground.set_content_margin(side, UIStyle.scaled_px(ends))
	card.add_theme_stylebox_override("panel", ground)
	card.add_child(inside)
	return card


func _icon(icon_name: String, side: float, tint: Color) -> TextureRect:
	var icon := TextureRect.new()
	icon.texture = load("res://assets/ui/icons/%s.svg" % icon_name)
	icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	icon.custom_minimum_size = UIStyle.scaled_vector2(Vector2.ONE * side)
	icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	icon.modulate = tint
	return icon


func _label(text: String, letters: int) -> Label:
	var label := Label.new()
	label.text = text
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UIStyle.set_font_size(label, letters)
	label.add_theme_color_override("font_color", UIStyle.TEXT_PRIMARY)
	return label

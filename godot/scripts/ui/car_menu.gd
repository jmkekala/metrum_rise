# SPDX-License-Identifier: GPL-3.0-or-later

## Drive mode's car menu (docs/vehicles.md "Drive mode"): one row per look of the vehicle
## catalogue made for a close view and the chosen look's paints. The choice applies as it moves, so the car on the road
## is the preview. DriveMode owns the input and calls `move` and `recolour`; rows take clicks.
extends PanelContainer

const UIStyle := preload("res://scripts/ui/ui_style.gd")

signal chosen(look: int, paint: int)

const PAD_PX := 14.0
const SWATCH_PX := 30.0
const SWATCHES_PER_ROW := 8

var look := 0
var paint := 0

var _looks: Array = []
# What else can be chosen, by `name` and `palette`, listed after the looks and numbered on from them.
var _others: Array[Dictionary] = []
var _rows: Array[Button] = []
var _list := VBoxContainer.new()
var _swatches := GridContainer.new()


func _ready() -> void:
	var panel := UIStyle.hud_shell_style()
	panel.set_content_margin_all(UIStyle.scaled_px(PAD_PX))
	add_theme_stylebox_override("panel", panel)
	var box := VBoxContainer.new()
	box.add_theme_constant_override("separation", 10)
	add_child(box)
	box.add_child(_list)
	_swatches.columns = SWATCHES_PER_ROW
	box.add_child(_swatches)


## Lists `looks` (the catalogue's) and then `others` by name, with `at` and `colour` chosen.
func fill(looks: Array, at: int, colour: int, others: Array[Dictionary] = []) -> void:
	_looks = looks
	_others = others
	look = at
	paint = colour
	for row in _rows:
		_list.remove_child(row)
		row.queue_free()
	_rows.clear()
	for i in looks.size() + others.size():
		var row := Button.new()
		if i < looks.size() and not offered(looks[i]):
			row.visible = false
			_list.add_child(row)
			_rows.append(row)
			continue
		row.text = _name_of(looks, i) if i < looks.size() else str(others[i - looks.size()]["name"])
		row.alignment = HORIZONTAL_ALIGNMENT_LEFT
		row.toggle_mode = true
		row.focus_mode = Control.FOCUS_NONE
		UIStyle.set_font_size(row, 22)
		row.add_theme_stylebox_override("normal", _row_style(Color.TRANSPARENT))
		row.add_theme_stylebox_override("hover", _row_style(Color(1.0, 1.0, 1.0, 0.08)))
		for state in ["pressed", "hover_pressed"]:
			row.add_theme_stylebox_override(state, _row_style(Color(UIStyle.HUD_ACCENT, 0.35)))
		row.pressed.connect(_choose.bind(i, 0))
		_list.add_child(row)
		_rows.append(row)
	_show_choice()


## Whether look `entry` may be driven: one with a close-up, or a truck. Others are drawn for traffic
## and look poor from behind the wheel.
static func offered(entry: Dictionary) -> bool:
	return bool(entry["is_truck"]) or not (entry.get("closeup", {}) as Dictionary).is_empty()


## Leaves out the rows from `first` to `last`, or shows them again.
func withhold(first: int, last: int, out: bool) -> void:
	for i in range(first, mini(last, _rows.size() - 1) + 1):
		_rows[i].visible = not out and (i >= _looks.size() or offered(_looks[i]))
	reset_size()


## Steps the chosen car by `by` rows, wrapping round and past what is not offered.
func move(by: int) -> void:
	for step in range(1, _rows.size() + 1):
		var at := posmod(look + by * step, _rows.size())
		if _rows[at].visible:
			_choose(at, 0)
			return


## Shows `at` as chosen without choosing it.
func choose_quietly(at: int, colour: int) -> void:
	look = at
	paint = colour
	_show_choice()


## Steps the chosen car's paint, wrapping round; a livery has none.
func recolour(by: int) -> void:
	var count := _paints(look)
	if count > 1:
		_choose(look, posmod(paint + by, count))


func _choose(at: int, colour: int) -> void:
	look = at
	paint = colour
	_show_choice()
	chosen.emit(look, paint)


func _paints(at: int) -> int:
	return mini(_palette(at).size(), 64)


func _palette(at: int) -> PackedColorArray:
	if at < _looks.size():
		return _looks[at]["palette"] if bool(_looks[at]["paint"]) else PackedColorArray()
	return _others[at - _looks.size()]["palette"] if at < _looks.size() + _others.size() else PackedColorArray()


func _show_choice() -> void:
	for i in _rows.size():
		_rows[i].set_pressed_no_signal(i == look)
	for swatch in _swatches.get_children():
		# Out of the tree now, so the panel's new size does not count it.
		_swatches.remove_child(swatch)
		swatch.queue_free()
	for i in _paints(look):
		var swatch := Button.new()
		swatch.custom_minimum_size = UIStyle.scaled_vector2(Vector2(SWATCH_PX, SWATCH_PX))
		swatch.focus_mode = Control.FOCUS_NONE
		var style := StyleBoxFlat.new()
		# The palette is linear light; the panel draws in sRGB.
		style.bg_color = _palette(look)[i].linear_to_srgb()
		style.set_corner_radius_all(4)
		# A thin rim keeps the dark paints visible on the dark panel.
		style.set_border_width_all(4 if i == paint else 1)
		style.border_color = UIStyle.HUD_ACCENT if i == paint else Color(1.0, 1.0, 1.0, 0.35)
		for state in ["normal", "hover", "pressed"]:
			swatch.add_theme_stylebox_override(state, style)
		swatch.pressed.connect(_choose.bind(look, i))
		_swatches.add_child(swatch)
	reset_size()


static func _row_style(colour: Color) -> StyleBoxFlat:
	var style := StyleBoxFlat.new()
	style.bg_color = colour
	style.set_corner_radius_all(6)
	style.set_content_margin_all(UIStyle.scaled_px(8.0))
	return style


# The asset's own display name; a model's later variants add theirs, as "Rigid Box Truck (haulier)".
static func _name_of(looks: Array, at: int) -> String:
	var entry: Dictionary = looks[at]
	var directory := str(entry["tiers"][0]).get_base_dir()
	var title := str(entry["id"]).get_slice(".", str(entry["id"]).get_slice_count(".") - 1).capitalize()
	for line in FileAccess.get_file_as_string(directory.path_join("asset.toml")).split("\n"):
		if line.begins_with("display_name"):
			title = line.get_slice("=", 1).strip_edges().trim_prefix("\"").trim_suffix("\"")
			break
	if at > 0 and looks[at - 1]["model"] == entry["model"]:
		title += " (%s)" % str(entry["albedo"]).get_file().get_basename().get_slice("_albedo_", 1).replace("_", " ")
	return title

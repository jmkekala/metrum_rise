# SPDX-License-Identifier: GPL-3.0-or-later

## The legend of the smoke or noise map view (`CIV-02`), while it is open: the view's name, its
## colours from where the drawing begins, and the words at the levels they begin at. The colours,
## words and limits are Rust's; this only lays them out. Below the menu bar on the left, where no
## panel of the game stands. It works only when another view opens.
##
## Rust methods called: get_environment_legend()
extends PanelContainer

const UIStyle = preload("res://scripts/ui/ui_style.gd")
const TopMenu = preload("res://scripts/ui/top_menu.gd")
const BAR := Vector2(240.0, 14.0)
const MARGIN := 12.0

var simulation_node: Node
var _rows := VBoxContainer.new()

func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_rows.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_rows)
	hide()

## Shows the legend of terrain overlay `mode`, or hides it for a view that has none.
func show_view(mode: int) -> void:
	for row in _rows.get_children():
		_rows.remove_child(row)
		row.queue_free()
	var legend: Dictionary = simulation_node.get_environment_legend(mode)
	visible = not legend.is_empty()
	if not visible:
		return
	var ground := UIStyle.panel_style(UIStyle.BG_DARK, UIStyle.CORNER_SUB)
	ground.set_content_margin_all(UIStyle.scaled_px(10.0))
	add_theme_stylebox_override("panel", ground)
	_rows.add_theme_constant_override("separation", int(UIStyle.scaled_px(5.0)))
	_rows.add_child(_label(legend["name"], 16, UIStyle.TEXT_PRIMARY))
	var words: Array = legend["words"]
	var from: float = words[0]["at"]
	_rows.add_child(_bar(legend["colours"], from))
	# Each word is as wide as its levels are long, so it begins where they do.
	var line := HBoxContainer.new()
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	line.add_theme_constant_override("separation", 0)
	for i in words.size():
		var label := _label(words[i]["word"], 14, UIStyle.TEXT_PRIMARY)
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		label.size_flags_stretch_ratio = (words[i + 1]["at"] if i + 1 < words.size() else 1.0) - words[i]["at"]
		line.add_child(label)
	_rows.add_child(line)
	position = Vector2(UIStyle.scaled_px(MARGIN), TopMenu.BAR_HEIGHT + UIStyle.scaled_px(MARGIN))
	reset_size()

# The colours from the share `from` of their row on, opaque: on the ground the light ones let it
# show through.
func _bar(colours: PackedByteArray, from: float) -> Control:
	var count := colours.size() / 4
	var first := roundi(from * (count - 1))
	var levels := Image.create_from_data(
		count - first, 1, false, Image.FORMAT_RGBA8, colours.slice(first * 4))
	levels.convert(Image.FORMAT_RGB8)
	var bar := TextureRect.new()
	bar.texture = ImageTexture.create_from_image(levels)
	bar.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	bar.custom_minimum_size = UIStyle.scaled_vector2(BAR)
	bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return bar

func _label(text: String, font_size: int, color: Color) -> Label:
	var label := Label.new()
	label.text = text
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.add_theme_color_override("font_color", color)
	UIStyle.set_font_size(label, font_size)
	return label

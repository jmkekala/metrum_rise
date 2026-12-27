# SPDX-License-Identifier: GPL-3.0-or-later

## The build menu's open sheet: the category's contents at the left, when it has more than one
## list, and the open list's tiles.
extends PanelContainer

const Look = preload("res://scripts/ui/build_menu/build_look.gd")
const BuildButton = preload("res://scripts/ui/build_menu/build_button.gd")
const Option = preload("res://scripts/ui/build_menu/build_option.gd")
const Page = preload("res://scripts/ui/build_menu/build_page.gd")
const Tile = preload("res://scripts/ui/build_menu/build_tile.gd")

signal item_pressed(key: String)
signal list_pressed(id: String)
signal closed

# Six building tiles side by side, with the scroll bar.
const WIDTH := 1060.0
const LIST_WIDTH := 206.0
const EDGE := 12.0

## The open list's tiles in order.
var tiles: Array[Button] = []

var _rows: Array[Button] = []
var _body := HBoxContainer.new()
var _contents := VBoxContainer.new()
var _rule := ColorRect.new()
var _scroll := ScrollContainer.new()
var _lines := VBoxContainer.new()
var _height := 0.0
var _listed := false

# One line of the contents.
class Row extends "res://scripts/ui/build_menu/build_button.gd":
	var icon_name := ""
	var count := 0
	var alert := false

	func measured() -> Vector2:
		return Vector2(0, Look.px(24))

	func _draw() -> void:
		var rect := Rect2(Vector2.ZERO, size)
		if chosen:
			draw_rect(rect, Look.color("chosen"))
		elif is_hovered():
			draw_rect(rect, Look.color("hover"))
		var ink := Look.color("chosen_bad" if alert else "chosen_ink") if chosen else Look.color("bad" if alert else "ink")
		var well := Rect2(Look.px(8), Look.px(1), Look.px(22), Look.px(22))
		draw_rect(well, Look.DARK)
		Look.draw_contained(self, Look.icon(icon_name), well.grow(-Look.px(2)))
		var line := Rect2(well.end.x + Look.px(8), 0, size.x - well.end.x - Look.px(18), size.y)
		Look.draw_line_of(self, text, line, 14.5, ink)
		if count > 0:
			Look.draw_line_of(self, str(count), line, 14.5, ink, HORIZONTAL_ALIGNMENT_RIGHT, Look.FontRegular)

func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_STOP
	_body.add_theme_constant_override("separation", 0)
	add_child(_body)
	_contents.add_theme_constant_override("separation", 0)
	_body.add_child(_contents)
	_rule.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_body.add_child(_rule)
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_body.add_child(_scroll)
	_lines.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll.add_child(_lines)
	var close := Option.make("", Look.icon("close"))
	close.side = 26.0
	close.size_flags_horizontal = Control.SIZE_SHRINK_END
	close.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	close.pressed.connect(func() -> void: closed.emit())
	add_child(close)

func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_rule.color = Look.color("rule")
		_rule.custom_minimum_size.x = Look.px(1)
		_contents.custom_minimum_size.x = Look.px(LIST_WIDTH)
		_fit()

func _ready() -> void:
	get_viewport().size_changed.connect(_fit)

## Shows list `open` of `lists` at `height` (0 fits the content, as a category of one list does).
func show_lists(lists: Array, open: String, height: float) -> void:
	_height = height
	_listed = lists.size() > 1
	_contents.visible = _listed
	_rule.visible = _listed
	_clear(_contents)
	_rows.clear()
	_clear(_lines)
	tiles.clear()
	_lines.add_theme_constant_override("separation", int(Look.px(4)))
	var gap := Control.new()
	gap.custom_minimum_size.y = Look.px(1)
	_contents.add_child(gap)
	for list: Dictionary in lists:
		if list.has("item"):
			var line := HSeparator.new()
			_contents.add_child(line)
		_add_row(list, list["id"] == open)
		if list["id"] == open:
			_fill(list["groups"])
	var numbered := tiles.filter(func(tile: Button) -> bool: return not tile.item.get("unnumbered", false))
	for i in mini(numbered.size(), 9):
		numbered[i].number = str(i + 1)
	_scroll.scroll_vertical = 0
	_fit()

func _add_row(list: Dictionary, chosen: bool) -> void:
	var row := Row.new()
	row.text = list["title"]
	row.icon_name = list["icon"]
	row.chosen = chosen
	row.remeasure()
	if list.has("item"):
		var picks: Dictionary = list["item"]
		row.alert = picks.get("removes", false)
		row.set_meta("item", picks["key"])
		if picks.has("key_cap"):
			row.explain("", picks["key_cap"])
		row.pressed.connect(func() -> void: item_pressed.emit(picks["key"]))
	else:
		row.count = list.get("count", Page.items_of(list).size())
		row.pressed.connect(func() -> void: list_pressed.emit(list["id"]))
	_contents.add_child(row)
	_rows.append(row)

func _fill(groups: Array) -> void:
	var line: HBoxContainer = null
	for group: Dictionary in groups:
		if not group.has("title"):
			var flow := HFlowContainer.new()
			flow.add_theme_constant_override("h_separation", int(Look.px(2)))
			flow.add_theme_constant_override("v_separation", int(Look.px(3)))
			_add_tiles(flow, group["items"])
			_lines.add_child(flow)
			continue
		if line == null or group.get("starts_line", false):
			line = HBoxContainer.new()
			line.add_theme_constant_override("separation", int(Look.px(16)))
			_lines.add_child(line)
		var block := VBoxContainer.new()
		block.add_theme_constant_override("separation", int(Look.px(1)))
		line.add_child(block)
		var heading := Label.new()
		heading.text = group["title"]
		heading.theme_type_variation = &"Dim"
		if group.has("ink"):
			heading.add_theme_color_override("font_color", Look.color(group["ink"]))
		block.add_child(heading)
		var row := HBoxContainer.new()
		row.add_theme_constant_override("separation", int(Look.px(2)))
		_add_tiles(row, group["items"])
		block.add_child(row)

func _add_tiles(parent: Control, items: Array) -> void:
	for item: Dictionary in items:
		var tile := Tile.make(item)
		tile.pressed.connect(func() -> void: item_pressed.emit(item["key"]))
		parent.add_child(tile)
		tiles.append(tile)

## Marks the picked item's tile, and those of `beside`, and brings the picked one into view.
func mark(key: String, beside: Array = []) -> void:
	for tile in tiles:
		tile.chosen = tile.item["key"] == key or tile.item["key"] in beside
		if tile.item["key"] == key and is_visible_in_tree():
			_scroll.ensure_control_visible.call_deferred(tile)
	for row in _rows:
		if row.has_meta("item"):
			row.chosen = row.get_meta("item") == key

## Draws the tiles again: a picture came, or the city's money changed.
func redraw_tiles() -> void:
	for tile in tiles:
		tile.queue_redraw()

## The tile of `key`, null when the open list has none.
func tile(key: String) -> Button:
	for found in tiles:
		if found.item["key"] == key:
			return found
	return null

## The contents line of list or item `id`.
func row(id: String) -> Button:
	for found in _rows:
		if found.text == id or found.get_meta("item", "") == id:
			return found
	return null

func _fit() -> void:
	if not is_inside_tree():
		return
	var screen := get_viewport_rect().size.x - Look.px(24)
	_scroll.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_AUTO if _listed else ScrollContainer.SCROLL_MODE_DISABLED
	_body.custom_minimum_size = Vector2(minf(Look.px(WIDTH), screen), Look.px(_height)) if _listed else Vector2.ZERO
	# Room for the cross at the right, and air around the tiles.
	var air := StyleBoxEmpty.new()
	air.content_margin_left = Look.px(8)
	air.content_margin_right = Look.px(30)
	air.content_margin_top = Look.px(6)
	air.content_margin_bottom = Look.px(4)
	_scroll.add_theme_stylebox_override("panel", air)

static func _clear(parent: Node) -> void:
	for child in parent.get_children():
		parent.remove_child(child)
		child.queue_free()

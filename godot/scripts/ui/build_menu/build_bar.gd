# SPDX-License-Identifier: GPL-3.0-or-later

## The bottom bar: one named entry a category, and the bulldozer.
extends PanelContainer

const Look = preload("res://scripts/ui/build_menu/build_look.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")

signal entry_pressed(id: String)

## [id, title, key]; the key is shown on hover.
const ENTRIES := [["roads", "Roads", "R"], ["zoning", "Zoning", "Z"], ["buildings", "Buildings", ""],
	["terrain", "Terrain", "Y"], ["bulldoze", "Bulldoze", "B"]]

var _entries := {}
var _row := HBoxContainer.new()
var _rule := ColorRect.new()

class Entry extends "res://scripts/ui/build_menu/build_button.gd":
	var icon_name := ""
	var key := ""
	var accent := UIStyle.HUD_ACCENT

	func measured() -> Vector2:
		return Vector2(maxf(Look.px(72), Look.text_width(text, 13) + Look.px(18)), Look.px(73))

	func _draw() -> void:
		var rect := Rect2(Vector2.ZERO, size)
		if chosen:
			draw_rect(rect, Look.DARK_CHOSEN)
			draw_rect(Rect2(0, size.y - Look.px(3), size.x, Look.px(3)), accent)
		elif is_hovered():
			draw_rect(rect, Look.DARK_HOVER)
		var side := Look.px(36)
		Look.draw_contained(self, Look.icon(icon_name), Rect2(roundf((size.x - side) * 0.5), Look.px(8), side, side))
		Look.draw_line_of(self, text, Rect2(0, Look.px(47), size.x, Look.px(18)), 13, Look.DARK_INK, HORIZONTAL_ALIGNMENT_CENTER)
		if is_hovered() and not key.is_empty():
			var cap := Vector2(Look.text_width(key, 11) + Look.px(8), Look.px(14))
			var box := Rect2(Vector2(size.x - cap.x - Look.px(3), Look.px(3)), cap)
			draw_rect(box, Look.DARK_INK)
			Look.draw_line_of(self, key, box, 11, Look.DARK_CHOSEN, HORIZONTAL_ALIGNMENT_CENTER)

func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_STOP
	theme_type_variation = &"Bar"
	_row.add_theme_constant_override("separation", 0)
	add_child(_row)
	for described: Array in ENTRIES:
		var id: String = described[0]
		if id == "bulldoze":
			_rule.color = Color(1, 1, 1, 0.17)
			_rule.mouse_filter = Control.MOUSE_FILTER_IGNORE
			_row.add_child(_rule)
		var entry := Entry.new()
		entry.icon_name = id
		entry.text = described[1]
		entry.key = described[2]
		if id == "bulldoze":
			entry.accent = UIStyle.SIGN_RED
		entry.remeasure()
		entry.pressed.connect(func() -> void: entry_pressed.emit(id))
		_row.add_child(entry)
		_entries[id] = entry

func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_rule.custom_minimum_size.x = Look.px(1)

## Marks category `id` alone; empty marks none.
func mark(id: String) -> void:
	for each: String in _entries:
		_entries[each].chosen = each == id

func entry(id: String) -> Button:
	return _entries[id]

## The entries' names in order.
func titles() -> Array:
	return _entries.values().map(func(button: Button) -> String: return button.text)

# SPDX-License-Identifier: GPL-3.0-or-later

## What the build menu shows while an item is picked: its picture, name, size and price, its own
## options, the way back to the panel and a cross.
extends PanelContainer

const Look = preload("res://scripts/ui/build_menu/build_look.gd")
const Option = preload("res://scripts/ui/build_menu/build_option.gd")
const Tile = preload("res://scripts/ui/build_menu/build_tile.gd")

signal show_all_pressed
signal closed

var show_all := Option.make("Show all", Look.icon("up"))

var _item: Dictionary = {}
var _row := HBoxContainer.new()
var _picture := Picture.new()
var _names := VBoxContainer.new()
var _name := Label.new()
var _size := Label.new()
var _price := Label.new()
var _meta := HBoxContainer.new()
var _slot := HBoxContainer.new()
var _rules: Array[ColorRect] = []

class Picture extends Control:
	const Tile = preload("res://scripts/ui/build_menu/build_tile.gd")
	var item: Dictionary = {}

	func _draw() -> void:
		if not item.is_empty():
			Tile.paint_picture(self, Rect2(Vector2.ZERO, size), item)

func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_STOP
	theme_type_variation = &"Strip"
	add_child(_row)
	_picture.clip_contents = true
	_picture.texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
	_picture.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_picture.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_row.add_child(_picture)
	_names.alignment = BoxContainer.ALIGNMENT_CENTER
	_names.add_child(_name)
	_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_size.theme_type_variation = &"Dim"
	_meta.add_child(_size)
	_meta.add_child(_price)
	_names.add_child(_meta)
	_row.add_child(_names)
	_add_rule()
	_slot.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_row.add_child(_slot)
	_add_rule()
	show_all.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	show_all.pressed.connect(func() -> void: show_all_pressed.emit())
	_row.add_child(show_all)
	var close := Option.make("", Look.icon("close"))
	close.side = 26.0
	close.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	close.pressed.connect(func() -> void: closed.emit())
	_row.add_child(close)

func _add_rule() -> void:
	var rule := ColorRect.new()
	rule.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_row.add_child(rule)
	_rules.append(rule)

func _notification(what: int) -> void:
	if what != NOTIFICATION_THEME_CHANGED:
		return
	_row.add_theme_constant_override("separation", int(Look.px(8)))
	_names.add_theme_constant_override("separation", -int(Look.px(3)))
	_meta.add_theme_constant_override("separation", int(Look.px(10)))
	_picture.custom_minimum_size = Vector2(Look.px(66), Look.px(38))
	for rule in _rules:
		rule.color = Look.color("rule")
		rule.custom_minimum_size.x = Look.px(1)
	_show_item()

## Holds `control`, a page's options, until `show_item` asks for it.
func hold(control: Control) -> void:
	control.hide()
	control.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_slot.add_child(control)

## Shows `item` with `options` (one of the held controls, or null).
func show_item(item: Dictionary, options: Control) -> void:
	_item = item
	for control: Control in _slot.get_children():
		control.visible = control == options
	_slot.visible = options != null
	_rules[1].visible = options != null
	_show_item()
	reset_size()

## The price's colour follows the city's money.
func refresh_price() -> void:
	_price.add_theme_color_override("font_color", Tile.price_ink(_item))

## Its picture came.
func redraw_picture() -> void:
	_picture.queue_redraw()

func _show_item() -> void:
	_picture.item = _item
	_picture.queue_redraw()
	var title: String = "" if _item.get("unnamed", false) else _item.get("strip_name", _item.get("name", ""))
	_names.visible = not title.is_empty()
	_name.text = title
	_name.add_theme_font_size_override("font_size", Look.font_size(14.5))
	_name.custom_minimum_size.x = minf(Look.text_width(title, 14.5) + Look.px(2), Look.px(176))
	for part: Array in [[_size, "size"], [_price, "price"]]:
		part[0].text = _item.get(part[1], "")
		part[0].visible = not part[0].text.is_empty()
		part[0].add_theme_font_size_override("font_size", Look.font_size(13))
	_meta.visible = _size.visible or _price.visible
	refresh_price()

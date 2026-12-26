# SPDX-License-Identifier: GPL-3.0-or-later

## One category of the build menu: what it lists, what is picked now and what picking does. The
## tools own the picked state; a page only reads it, so the menu follows a key, the wheel or a
## click alike.
##
## `lists()` returns `[{id, title, icon, groups}]`, a group `{title, ink, items}` (`title` and
## `ink` may be left out, `starts_line` puts it under the ones before). An item is `{key, name,
## shape}` with one of `road`, `photo`, `picture` or `icon` (on `ground`), and optionally `size`,
## `price` with its `cost`, `waiting` (its `photo` is still being read), `faded`, `removes`,
## `card` (its hover card), `key_cap`, `sound`, `unnumbered` (no number key), `strip_name` (its
## longer name on the strip) and `unnamed` (the strip's own options name it). A list with an `item` in place of `groups` picks
## that item from the contents itself; `count` replaces the number of items shown at a list.
extends Node

## What the page lists changed: tiles are made again.
signal relisted
## What is picked, or how, changed.
signal picked_changed

const Look = preload("res://scripts/ui/build_menu/build_look.gd")
const InputManager = preload("res://scripts/core/input_manager.gd")

var input_manager: Node
var _lists: Array = []
var _items: Dictionary = {}

## The panel's height at UI scale 1; 0 fits the content.
func panel_height() -> float:
	return 0.0

## The page's lists, kept until `forget`.
func lists() -> Array:
	if _lists.is_empty():
		_lists = _make_lists()
		_items.clear()
		for list: Dictionary in _lists:
			for found: Dictionary in items_of(list):
				_items[found["key"]] = found
	return _lists

## Makes the lists again at the next `lists()`.
func forget() -> void:
	_lists = []

func _make_lists() -> Array:
	return []

## The picked item's key, empty for none.
func current() -> String:
	return ""

func pick(_key: String) -> void:
	pass

## Keys marked beside the picked item, for a second choice in the same list.
func marked_beside() -> Array:
	return []

## The controls the strip shows for the picked item `key`, or null. The strip holds them all from
## the start (`option_controls`).
func options(_key: String) -> Control:
	return null

func option_controls() -> Array[Control]:
	return []

## The menu opened or left this category.
func set_open(_on: bool) -> void:
	pass

## The item of `key`, empty when no list has it.
func item(key: String) -> Dictionary:
	lists()
	return _items.get(key, {})

## Every item of a list, in its order.
static func items_of(list: Dictionary) -> Array:
	if list.has("item"):
		return [list["item"]]
	var all := []
	for group: Dictionary in list["groups"]:
		all.append_array(group["items"])
	return all

# Switches `tool` on unless it is on already.
func _use(tool: int) -> void:
	if input_manager.current_tool != tool:
		input_manager._toggle_tool(tool)

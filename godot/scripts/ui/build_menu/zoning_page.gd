# SPDX-License-Identifier: GPL-3.0-or-later

## Zoning (`PARCEL-09`, `docs/parcels.md` 20.6): Street or Block, the seven land uses, Keep empty
## and Erase. The paint tool keeps the control and the value; this page shows and sets them. While
## the category is open the parcels are drawn, though nothing is painted until a value is picked.
##
## The strip's line shows Rust's words as they come: the hover's (the parcel under the pointer and
## its land use, or why a press there takes nothing), the drag's and the release's. When the
## pointer rests with no gesture it asks Rust once why the zoned free parcel under it stays empty
## (`docs/parcels.md` 19.27) and shows that until the pointer moves on. With nothing to say, a land
## use no enabled pack has a building for says so.
## Rust methods called: paint_values(), paint_control_tiles(), paint_refusal_at().
extends "res://scripts/ui/build_menu/build_page.gd"

const Choice = preload("res://scripts/ui/build_menu/build_choice.gd")

## Icon and short name by value code; the group's heading says the rest.
const VALUES := {1: ["home_low", "Low"], 2: ["home_medium", "Medium"], 3: ["home_high", "High"],
	4: ["shop_low", "Low"], 5: ["shop_medium", "Medium"], 6: ["shop_high", "High"],
	7: ["industrial", "Factories"], 10: ["keep_empty", "Keep empty"], 0: ["erase", "Erase"]}
## [heading, its ink, value codes]; the last two need no heading.
const GROUPS := [["Housing", "housing", [1, 2, 3]], ["Commercial", "commercial", [4, 5, 6]],
	["Industrial", "industrial", [7]], [" ", "dim", [10, 0]]]
const CONTROL_ICONS := ["street", "block"]
## The line's width: fixed, so that Rust's words, which change with every hover, never move the
## strip under the pointer.
const STATUS_WIDTH := 400.0

## Reasons asked of Rust, one a rest (for tests).
var reason_queries := 0
## Street or Block on the strip.
var controls := Choice.new()

var _paint: Node3D
var _options := HBoxContainer.new()
var _status := Label.new()
# Rust's last words, whether the hover said them, and the reason of the parcel rested on.
var _words := ""
var _words_from_hover := false
var _reason := ""

func _ready() -> void:
	_paint = input_manager.paint_tool
	_options.add_child(controls)
	_status.clip_text = true
	_status.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_status.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_options.add_child(_status)
	if _paint == null:
		return
	for tile: Dictionary in _paint.simulation_node.paint_control_tiles():
		controls.add_item(str(tile["name"]), Look.icon(CONTROL_ICONS[int(tile["code"])]))
	controls.item_selected.connect(_set_control)
	_paint.preview_changed.connect(_on_preview)
	_paint.parcels_previewed.connect(_on_parcels_previewed)
	_paint.committed.connect(_on_committed)
	_paint.hover_changed.connect(_on_hover)
	_paint.hover_drawn.connect(_on_hover_drawn)

func set_open(on: bool) -> void:
	forget()
	if _paint != null:
		input_manager.show_parcels(on)

func option_controls() -> Array[Control]:
	return [_options]

func options(_key: String) -> Control:
	_status.custom_minimum_size.x = Look.px(STATUS_WIDTH)
	_say(_words, _words_from_hover)
	return _options

func current() -> String:
	return "value:%d" % _paint.value if input_manager.is_land_paint() else ""

func marked_beside() -> Array:
	return [] if _paint == null else ["control:%d" % _paint.control]

func pick(key: String) -> void:
	var code := int(key.get_slice(":", 1))
	if key.begins_with("control:"):
		_set_control(code)
		return
	_use(InputManager.Tool.ZONING)
	_paint.value = code
	_words = ""
	_reason = ""

## Chooses Street (0) or Block (1), as the strip and the panel's tiles do.
func _set_control(code: int) -> void:
	_paint.control = code
	controls.select(code)
	picked_changed.emit()

func _make_lists() -> Array:
	if _paint == null:
		return [{"id": "zones", "title": "", "icon": "zoning", "groups": []}]
	controls.select(_paint.control)
	var groups := [{"title": "Zone by", "items": _paint.simulation_node.paint_control_tiles().map(_control_item)}]
	var values := {}
	for entry: Dictionary in _paint.simulation_node.paint_values():
		values[int(entry["code"])] = _value_item(entry)
	for group: Array in GROUPS:
		groups.append({"title": group[0], "ink": group[1],
			"items": group[2].map(func(code: int) -> Dictionary: return values[code])})
	return [{"id": "zones", "title": "", "icon": "zoning", "groups": groups}]

func _control_item(tile: Dictionary) -> Dictionary:
	return {"key": "control:%d" % int(tile["code"]), "name": str(tile["name"]), "shape": "small",
		"icon": CONTROL_ICONS[int(tile["code"])], "unnumbered": true}

func _value_item(entry: Dictionary) -> Dictionary:
	var code := int(entry["code"])
	var made := {"key": "value:%d" % code, "name": VALUES[code][1], "strip_name": str(entry["name"]),
		"shape": "small", "icon": VALUES[code][0], "removes": code == 0}
	if bool(entry["zones"]):
		made["ground"] = entry["color"]
	if not bool(entry["stocked"]):
		made["faded"] = true
		# Rust's line, without its second half on what can still be done.
		made["note"] = str(entry["tooltip"]).get_slice(";", 0) + "."
	return made

# The drag's answer: Rust's words while it runs; a refused press's reason.
func _on_preview(answer: Dictionary) -> void:
	_reason = str(answer.get("reason", ""))
	_say(str(answer.get("status", "")) if bool(answer.get("active", false)) else _words, false)

# A drag's preview landed: Rust's words as that preview left them (why the stretch gives no
# parcel), shown though the pointer has not moved since.
func _on_parcels_previewed(laid: Dictionary) -> void:
	var words := str(laid.get("status", ""))
	if words != "":
		_say(words, false)

func _on_committed(result: Dictionary) -> void:
	_reason = ""
	_say(str(result.get("line", "")), false)

# A hover with no words clears only the hover's own: a release's line stays until the hover has
# something to say.
func _on_hover_drawn(answer: Dictionary) -> void:
	var words := str(answer.get("status", ""))
	if words != "" or _words_from_hover:
		_say(words, words != "")

# A rest with no gesture: the reason the zoned free parcel there stays empty; null clears it.
func _on_hover(at: Variant) -> void:
	_reason = ""
	if at is Vector2:
		reason_queries += 1
		_reason = str(_paint.simulation_node.paint_refusal_at(at).get("reason", ""))
	_say(_words, _words_from_hover)

func _say(words: String, from_hover: bool) -> void:
	_words = words
	_words_from_hover = from_hover
	if _reason != "":
		_status.text = _reason
	elif words != "":
		_status.text = words
	else:
		_status.text = item(current()).get("note", "")

## The reason shown for the parcel rested on, empty when none.
func reason_text() -> String:
	return _reason

## Rust's last words: the hover's, the drag's or the last release's.
func status_text() -> String:
	return _words

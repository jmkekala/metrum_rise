# SPDX-License-Identifier: GPL-3.0-or-later

## Roads (`ROAD-101`): the built-in types and the player's own in Rust's order, the ways to make a
## new one in the road builder, and the junction and editing tools. Types that cannot be built are
## left out; the builder lists them. A tile's hover card is `RoadTypeCard`.
## Rust methods called: get_road_types().
extends "res://scripts/ui/build_menu/build_page.gd"

const RoadOptions = preload("res://scripts/ui/build_menu/road_options.gd")
const RoadThumbnail = preload("res://scripts/ui/hud_road_thumbnail.gd")
const RoadTypeCard = preload("res://scripts/ui/road_type_card.gd")
const RoadTypeText = preload("res://scripts/ui/road_type_text.gd")

## What the path tile starts the road builder on: a walkway wide enough for its cycling half.
const PATH_LAYOUT := [{"kind": "footpath", "width_m": 3.5, "cycling": true}]

var road_tool: Node3D
var road_builder: Node
var road_options := RoadOptions.new()
## The roundabout's Diameter row (`ROAD-62`, D12).
var diameter := HBoxContainer.new()
var diameter_slider := HSlider.new()
var _diameter_text := Label.new()

func _ready() -> void:
	road_options.setup(road_tool)
	road_tool.road_type_changed.connect(func(_id: String) -> void: picked_changed.emit())
	diameter.add_theme_constant_override("separation", 8)
	var title := Label.new()
	title.text = "Diameter"
	diameter.add_child(title)
	diameter_slider.step = 1.0
	diameter_slider.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	diameter_slider.focus_mode = Control.FOCUS_NONE
	diameter.add_child(diameter_slider)
	diameter.add_child(_diameter_text)
	# The input manager adds the roundabout tool deferred.
	_connect_roundabout.call_deferred()

func _connect_roundabout() -> void:
	var tool: Node = input_manager.roundabout_tool
	tool.size_changed.connect(_on_roundabout_size)
	diameter_slider.value_changed.connect(func(value: float) -> void: tool.set_diameter(value))

func _on_roundabout_size(diameter_m: float, min_m: float, max_m: float, lanes: int) -> void:
	diameter_slider.set_block_signals(true)
	diameter_slider.min_value = min_m
	diameter_slider.max_value = max_m
	diameter_slider.value = diameter_m
	diameter_slider.set_block_signals(false)
	# A turning circle at a road's end has no lanes to show (`ROAD-149`).
	_diameter_text.text = "%.0f m" % diameter_m
	if lanes > 0:
		_diameter_text.text += ", %d %s" % [lanes, "lane" if lanes == 1 else "lanes"]

func panel_height() -> float:
	return 226.0 if items_of(lists()[0]).size() > 6 else 118.0

func option_controls() -> Array[Control]:
	return [road_options, diameter]

func options(key: String) -> Control:
	if key == "roundabout":
		diameter_slider.custom_minimum_size.x = Look.px(140)
		_diameter_text.custom_minimum_size.x = Look.text_width("100 m, 2 lanes", 14)
		return diameter
	if key.begins_with("type:"):
		road_options.sync()
		return road_options
	return null

func current() -> String:
	match input_manager.current_tool:
		InputManager.Tool.ROAD, InputManager.Tool.WALKWAY:
			return "type:" + str(road_tool.intent().get("road_type_id", ""))
		InputManager.Tool.ROUNDABOUT: return "roundabout"
		InputManager.Tool.ZEBRA: return "zebra"
		InputManager.Tool.SELECT: return "edit_road"
	return ""

func pick(key: String) -> void:
	match key:
		"roundabout": _use(InputManager.Tool.ROUNDABOUT)
		"zebra": _use(InputManager.Tool.ZEBRA)
		"edit_road": _use(InputManager.Tool.SELECT)
		"new:road": road_builder.open()
		"new:path": road_builder.open(PATH_LAYOUT)
		_:
			# The tool's activation takes its last type; the picked one follows.
			_use(InputManager.Tool.WALKWAY if item(key).get("walkway", false) else InputManager.Tool.ROAD)
			road_tool.set_road_type(key.trim_prefix("type:"))

func _make_lists() -> Array:
	var built_in := []
	var own := []
	for type: Dictionary in input_manager.simulation_node.get_road_types().get("types", []):
		if bool(type.get("usable", false)):
			(built_in if bool(type.get("builtin", false)) else own).append(_type_item(type))
	var new_road := {"key": "new:road", "name": "New road type", "shape": "road", "icon": "new_type"}
	var new_path := {"key": "new:path", "name": "New walking and cycling path", "shape": "road",
		"road": _road_picture({"parts": PATH_LAYOUT, "part_widths_m": PackedFloat32Array([PATH_LAYOUT[0]["width_m"]])})}
	return [
		{"id": "all", "title": "All", "icon": "roads", "groups": [{"items": built_in + own}]},
		{"id": "own", "title": "Your road types", "icon": "own_road", "count": own.size(),
			"groups": [{"items": [new_road, new_path] + own}]},
		{"id": "junctions", "title": "Junctions and edits", "icon": "junctions", "groups": [{"items": [
			{"key": "roundabout", "name": "Roundabout", "shape": "small", "icon": "roundabout", "key_cap": "O"},
			{"key": "zebra", "name": "Zebra crossing", "shape": "small", "icon": "zebra"},
			{"key": "edit_road", "name": "Edit roads", "shape": "small", "icon": "edit_road", "key_cap": "V"}]}]},
	]

func _type_item(type: Dictionary) -> Dictionary:
	var cost := RoadTypeText.cost_values(type)
	return {"key": "type:" + str(type["id"]), "name": str(type.get("name", "Road")), "shape": "road",
		"road": _road_picture(type), "walkway": RoadTypeText.is_walkway(type),
		"size": String.num(float(type.get("total_m", 0.0)), 1).trim_suffix(".0") + " m", "price": "$%s / m" % cost[0],
		"card": func() -> Control: return RoadTypeCard.build(type, cost)}

static func _road_picture(type: Dictionary) -> RoadThumbnail:
	var picture := RoadThumbnail.new()
	picture.setup(type)
	return picture

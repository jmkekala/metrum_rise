# SPDX-License-Identifier: GPL-3.0-or-later

## Terrain: the ground (its shape, bedrock and land types), the plants by kind, and Remove. The
## vegetation list, its order and kinds are the tool's `BRUSH_OPTIONS`; Rust decides what each
## preset plants. The plants' pictures are files, `assets/ui/vegetation/<name>.png`, baked offline
## by `tests/bake_vegetation_pictures.gd`; the land types' are drawn, `assets/ui/biomes/<name>.svg`.
## An option without its file shows the plants icon, logged on the `events` debug channel.
extends "res://scripts/ui/build_menu/build_page.gd"

const TerrainBrushTool := preload("res://scripts/tools/terrain_brush_tool.gd")
const VegetationTool = preload("res://scripts/tools/vegetation_tool.gd")
const BiomeBrushTool = preload("res://scripts/tools/biome_brush_tool.gd")
const Choice = preload("res://scripts/ui/build_menu/build_choice.gd")
const Option = preload("res://scripts/ui/build_menu/build_option.gd")
const BIOME_PICTURE_DIR := "res://assets/ui/biomes/"
## Where the baked pictures live; see `picture_path`.
const PICTURE_DIR := "res://assets/ui/vegetation/"
## Kinds of plants in menu order: the options' "group", title, icon.
const GROUPS := [["trees", "Trees", "trees"], ["shrubs", "Shrubs", "shrubs"], ["flowers", "Flowers", "flowers"],
	["hedges", "Hedges", "hedges"], ["rocks", "Rocks and dead wood", "rocks_and_dead_wood"]]
## What a kind of plant, and a kind of land, sounds like under the mouse; any other tile has the
## plain hover sound.
const HOVER_SOUNDS: Dictionary[String, String] = {
	"trees": "ui.hover_tree", "shrubs": "ui.hover_shrub", "flowers": "ui.hover_shrub",
	"hedges": "ui.hover_shrub", "rocks": "ui.hover_rock", "bedrock": "ui.hover_rock",
	"mesic_forest": "ui.hover_tree", "dry_heath": "ui.hover_tree", "rocky_forest": "ui.hover_rock",
	"lakeshore": "ui.hover_shrub", "meadow": "ui.hover_shrub"}
const SHAPE_ICONS := ["raise", "lower", "flatten", "smooth", "ramp"]
const REMOVE := "remove"

## Raise, Lower, Flatten, Smooth and Ramp on the strip.
var shapes := Choice.new()
var roads_follow := Option.switch("Move roads with the ground")
var _shape_options := HBoxContainer.new()

func _init() -> void:
	for i in SHAPE_ICONS.size():
		shapes.add_item(TerrainBrushTool.MODE_NAMES[i], Look.icon(SHAPE_ICONS[i]))
	_shape_options.add_child(shapes)
	_shape_options.add_child(roads_follow)

func _ready() -> void:
	shapes.item_selected.connect(func(mode: int) -> void: input_manager.terrain_brush.select_mode(mode))
	roads_follow.toggled.connect(func(on: bool) -> void: input_manager.terrain_brush.set_roads_follow(on))
	input_manager.terrain_brush.mode_changed.connect(_sync)
	input_manager.vegetation_tool.option_changed.connect(func(_index: int) -> void: picked_changed.emit())
	input_manager.vegetation_tool.mode_changed.connect(func(_mode: int) -> void: picked_changed.emit())
	input_manager.biome_brush.option_changed.connect(func(_index: int) -> void: picked_changed.emit())
	_sync()

func _sync() -> void:
	shapes.select(input_manager.terrain_brush.mode)
	roads_follow.set_pressed_no_signal(input_manager.terrain_brush.roads_follow)
	roads_follow.queue_redraw()
	picked_changed.emit()

func panel_height() -> float:
	return 212.0

func option_controls() -> Array[Control]:
	return [_shape_options]

func options(key: String) -> Control:
	return _shape_options if key.begins_with("shape:") else null

func set_open(on: bool) -> void:
	# Leaving Terrain leaves Remove, so the next visit plants.
	if not on:
		input_manager.vegetation_tool.mode = VegetationTool.Mode.PLANT

func current() -> String:
	match input_manager.current_tool:
		InputManager.Tool.SCULPT:
			return "shape:%d" % input_manager.terrain_brush.mode
		InputManager.Tool.BIOME:
			var brush: Node = input_manager.biome_brush
			return "land:%d" % brush.option_index if brush.rock_mode == 0 else "rock:%d" % brush.rock_mode
		InputManager.Tool.VEGETATION:
			var tool: Node = input_manager.vegetation_tool
			return REMOVE if tool.mode == VegetationTool.Mode.REMOVE else "plant:%d" % tool.option_index
	return ""

func pick(key: String) -> void:
	var index := int(key.get_slice(":", 1))
	match key.get_slice(":", 0):
		"shape":
			_use(InputManager.Tool.SCULPT)
			input_manager.terrain_brush.select_mode(index)
		"land":
			input_manager.biome_brush.rock_mode = 0
			input_manager.biome_brush.option_index = index
			_use(InputManager.Tool.BIOME)
		"rock":
			input_manager.biome_brush.rock_mode = index
			_use(InputManager.Tool.BIOME)
		"plant":
			_use(InputManager.Tool.VEGETATION)
			input_manager.vegetation_tool.mode = VegetationTool.Mode.PLANT
			input_manager.vegetation_tool.option_index = index
		REMOVE:
			_use(InputManager.Tool.VEGETATION)
			input_manager.vegetation_tool.mode = VegetationTool.Mode.REMOVE

func _make_lists() -> Array:
	var made := [{"id": "ground", "title": "Ground", "icon": "terrain", "groups": [
		{"title": "Shape", "items": range(SHAPE_ICONS.size()).map(func(i: int) -> Dictionary:
			return {"key": "shape:%d" % i, "name": TerrainBrushTool.MODE_NAMES[i], "shape": "small",
				"icon": SHAPE_ICONS[i], "unnamed": true})},
		{"title": "Bedrock", "items": BiomeBrushTool.ROCK_LABELS.keys().map(func(mode: int) -> Dictionary:
			return {"key": "rock:%d" % mode, "name": BiomeBrushTool.ROCK_LABELS[mode], "shape": "small",
				"picture": _biome_picture(BiomeBrushTool.ROCK_PICTURES[mode]), "sound": HOVER_SOUNDS["bedrock"]})},
		{"title": "Land type", "starts_line": true, "items": range(BiomeBrushTool.OPTIONS.size()).map(_land_item)}]}]
	for group: Array in GROUPS:
		made.append({"id": group[0], "title": group[1], "icon": group[2],
			"groups": [{"items": Array(group_options(group[0])).map(_plant_item)}]})
	made.append({"id": REMOVE, "title": "Remove plants", "icon": "uproot", "item": {"key": REMOVE,
		"name": "Remove plants", "shape": "small", "icon": "uproot", "removes": true, "key_cap": "E"}})
	return made

func _land_item(index: int) -> Dictionary:
	var option: Dictionary = BiomeBrushTool.OPTIONS[index]
	var made := {"key": "land:%d" % index, "name": option["label"], "shape": "small",
		"picture": _biome_picture(option["picture"])}
	if HOVER_SOUNDS.has(option["picture"]):
		made["sound"] = HOVER_SOUNDS[option["picture"]]
	return made

func _plant_item(index: int) -> Dictionary:
	var option: Dictionary = VegetationTool.BRUSH_OPTIONS[index]
	var made := {"key": "plant:%d" % index, "name": option["label"], "shape": "small", "icon": "plants",
		"sound": HOVER_SOUNDS[option["group"]]}
	var path := picture_path(index)
	if ResourceLoader.exists(path):
		made["picture"] = load(path)
	else:
		MetrumDebug.log("events", "terrain menu: no picture %s" % path)
	return made

static func _biome_picture(picture: String) -> Texture2D:
	return load(BIOME_PICTURE_DIR + picture + ".svg") as Texture2D

## The options of kind `id` in option order, as indices into `BRUSH_OPTIONS`.
static func group_options(id: String) -> PackedInt32Array:
	var indices := PackedInt32Array()
	for i in VegetationTool.BRUSH_OPTIONS.size():
		if VegetationTool.BRUSH_OPTIONS[i].get("group", "") == id:
			indices.append(i)
	return indices

## The baked picture of option `index`.
static func picture_path(index: int) -> String:
	var label: String = VegetationTool.BRUSH_OPTIONS[index].label
	return PICTURE_DIR + label.to_lower().replace(",", "").replace(" ", "_") + ".png"

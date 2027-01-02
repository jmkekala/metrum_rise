# SPDX-License-Identifier: GPL-3.0-or-later

## Graphics options panel.
##
## Owns pending display and render preference edits and commits them through the shared
## Options footer. Pending values are keyed by their GameSettings graphics key.
extends VBoxContainer

const GameSettings = preload("res://scripts/core/game_settings.gd")
const GraphicsLevels = preload("res://scripts/core/graphics_levels.gd")
const OptionsRows = preload("res://scripts/ui/options_rows.gd")
const TreeSpecies = preload("res://scripts/renderers/tree_species.gd")
const VegetationPack = preload("res://scripts/renderers/vegetation_pack.gd")

signal dirty_changed(has_pending_changes: bool)

const MAX_FPS_LABELS := ["Unlimited", "30", "60", "120", "144"]
const RENDER_SCALE_LABELS := ["Native", "77%", "67%", "50%"]
const ON_OFF := ["Off", "On"]
# Terrain memory choices in GameSettings.TERRAIN_MEMORY_CHOICES order; Automatic's label names
# what it resolves to here.
const TERRAIN_MEMORY_LABELS := ["Automatic (%d MB)", "256 MB", "512 MB", "1,024 MB", "Whole map"]
const TOGGLES := [GameSettings.KEY_FULLSCREEN, GameSettings.KEY_VSYNC, GameSettings.KEY_SHOW_FPS,
	GameSettings.KEY_HDR, GameSettings.KEY_CONTACT_SHADOWS]

var _initial := {}
var _pending := {}
var _syncing := false
# Setting key -> its value cycler.
var _choices: Dictionary = {}
var _max_fps: OptionsRows.Cycler
var _shadow_quality: OptionsRows.Cycler
var _lod_quality: OptionsRows.Cycler
# Sets the levels below it at once; not stored, it reads Custom when they are not one level's.
var _level: OptionsRows.Cycler

func _ready() -> void:
	_build_ui()
	refresh()

func _build_ui() -> void:
	size_flags_horizontal = Control.SIZE_EXPAND_FILL
	add_theme_constant_override("separation", 0)

	add_child(OptionsRows.heading("Screen"))
	_add_choice("Fullscreen", GameSettings.KEY_FULLSCREEN, ON_OFF, "")
	if DisplayServer.get_screen_count() > 1:
		_add_choice("Display", GameSettings.KEY_SCREEN, _screen_labels(), "")
	if GameSettings.has_hdr():
		_add_choice("HDR", GameSettings.KEY_HDR, ON_OFF,
			"Shows the sun, lamps and reflections brighter than white on a screen that supports it.")
	_add_choice("V-Sync", GameSettings.KEY_VSYNC, ON_OFF,
		"Waits for the display refresh before showing a frame, which prevents tearing.")
	_max_fps = _add_choice("Max FPS", GameSettings.KEY_MAX_FPS, MAX_FPS_LABELS,
		"Caps the frame rate. With V-Sync on, the display refresh rate also caps it.")
	_add_choice("Show FPS", GameSettings.KEY_SHOW_FPS, ON_OFF,
		"Shows frames per second and frame time at the right end of the menu bar.")

	add_child(OptionsRows.heading("Graphics"))
	_level = OptionsRows.Cycler.new()
	for item in GraphicsLevels.NAMES + (["Custom"] as Array[String]):
		_level.add_item(item)
	_level.item_selected.connect(_choose_level)
	add_child(OptionsRows.row("Graphics level", _level,
		"Sets everything from Trees to Contact shadows at once. A lower level draws faster; High is the picture the game was made for."))
	_add_choice("Trees", GameSettings.KEY_TREES, GraphicsLevels.NAMES,
		"How far trees are drawn, and how near they turn into flat pictures. The costliest thing in a forest.")
	_add_choice("Small details", GameSettings.KEY_DETAILS, GraphicsLevels.NAMES,
		"How far bushes, rocks, the forest floor and grass are drawn.")
	_add_choice("Water reflections", GameSettings.KEY_WATER, ["Sky only", "One lake", "Two lakes", "Two, every frame"],
		"How many lakes mirror the land around them at once. Two lakes may take turns when the camera rests.")
	_add_choice("Render scale", GameSettings.KEY_RENDER_SCALE, RENDER_SCALE_LABELS,
		"Renders the 3D view at a lower resolution and upscales it. The interface stays sharp.")
	_shadow_quality = _add_choice("Shadows", GameSettings.KEY_SHADOW_QUALITY, GraphicsLevels.NAMES,
		"How far the sun's shadows reach. Medium also draws distant ones coarser, and Low makes them hard-edged.")
	_add_choice("View distance", GameSettings.KEY_VIEW_DISTANCE, ["Full", "Reduced"],
		"Reduced stops drawing the world beyond about 3 km from the camera, unless zoomed far out.")
	_lod_quality = _add_choice("Building detail", GameSettings.KEY_BUILDING_LOD_QUALITY,
		["Performance", "Balanced", "Quality"],
		"Controls when buildings switch to simpler meshes. Does not affect simulation or remove distant buildings.")
	_add_choice("Contact shadows", GameSettings.KEY_CONTACT_SHADOWS, ON_OFF,
		"Soft darkening where things meet the ground.")
	_add_choice("Anti-aliasing", GameSettings.KEY_ANTI_ALIASING, ["Off", "FXAA", "MSAA 2x", "MSAA 4x"],
		"Smooths edges. MSAA keeps buildings, roads and cars sharper and costs more; leaves gain little from it. Not used below native render scale.")
	_add_choice("Terrain relief shading", GameSettings.KEY_TERRAIN_RELIEF, ["Off", "Low", "Normal", "High"],
		"How strongly the sun and moon shade hills and slopes. Off is the flat look of earlier versions.")
	_add_choice("Vegetation", GameSettings.KEY_VEGETATION_QUALITY, ["High", "Standard"],
		_vegetation_hint())
	# Wording for the user's review (`TERRAIN-41` B2).
	var memory_labels := TERRAIN_MEMORY_LABELS.duplicate()
	memory_labels[0] = memory_labels[0] % GameSettings.automatic_terrain_memory_mb()
	_add_choice("Terrain memory", GameSettings.KEY_TERRAIN_MEMORY, memory_labels,
		"A target for how much of the map stays loaded around the camera. More keeps places you have left ready to show again. Fast camera moves can go briefly over it.")

func _choose_level(index: int) -> void:
	if _syncing:
		return
	if index < GraphicsLevels.CUSTOM:
		_pending.merge(GraphicsLevels.preset(index), true)
	_sync_controls()
	_emit_dirty_state()

func _screen_labels() -> Array:
	return range(DisplayServer.get_screen_count()).map(func(screen: int) -> String:
		# As the system names it: a Retina screen counts more pixels.
		var size := Vector2i(DisplayServer.screen_get_size(screen) / GameSettings.pixel_scale(screen))
		return "%d: %d × %d" % [screen + 1, size.x, size.y])

## Which installed vegetation pack draws (`VEG-54`), and which one draws now.
func _vegetation_hint() -> String:
	var hint := "Which vegetation pack draws the trees, plants and forest floor. Standard uses less memory and draws faster. Takes effect after a restart."
	if not VegetationPack.available():
		return hint + "\n" + VegetationPack.refusal() + "."
	hint += "\nNow drawn: %s." % VegetationPack.quality().capitalize()
	var missing := TreeSpecies.missing_named_trees()
	return hint if missing.is_empty() \
		else hint + " It has no %s, so small birches are drawn instead." % missing

func _add_choice(text: String, key: String, labels: Array, hint: String) -> OptionsRows.Cycler:
	var cycler := OptionsRows.Cycler.new()
	for item in labels:
		cycler.add_item(item)
	cycler.item_selected.connect(func(index: int): _set_pending(key, _value_for_index(key, index)))
	add_child(OptionsRows.row(text, cycler, hint))
	_choices[key] = cycler
	return cycler

func refresh() -> void:
	_initial = _persisted_values()
	_pending = _initial.duplicate()
	_sync_controls()
	_emit_dirty_state()

func has_pending_changes() -> bool:
	return _pending != _initial

func apply_changes() -> Error:
	var config := GameSettings.load_config()
	for key in _pending:
		config.set_value(GameSettings.SECTION_GRAPHICS, key, _pending[key])
	var err := GameSettings.save_config(config)
	if err != OK:
		return err
	_initial = _pending.duplicate()
	GameSettings.apply_display_settings()
	get_tree().call_group("building_lod_renderers", "set_quality", _pending[GameSettings.KEY_BUILDING_LOD_QUALITY])
	get_tree().call_group("graphics_settings", "apply_graphics_settings")
	var overlay := get_tree().root.get_node_or_null("FpsOverlay")
	if overlay:
		overlay.set_enabled(_pending[GameSettings.KEY_SHOW_FPS])
	_emit_dirty_state()
	return OK

func reset_defaults() -> void:
	_pending = {
		GameSettings.KEY_FULLSCREEN: GameSettings.DEFAULT_FULLSCREEN,
		GameSettings.KEY_SCREEN: DisplayServer.get_primary_screen(),
		GameSettings.KEY_HDR: GameSettings.DEFAULT_HDR,
		GameSettings.KEY_VSYNC: GameSettings.DEFAULT_VSYNC,
		GameSettings.KEY_SHOW_FPS: GameSettings.DEFAULT_SHOW_FPS,
		GameSettings.KEY_MAX_FPS: GameSettings.DEFAULT_MAX_FPS,
		GameSettings.KEY_RENDER_SCALE: GameSettings.DEFAULT_RENDER_SCALE,
		GameSettings.KEY_SHADOW_QUALITY: GameSettings.DEFAULT_SHADOW_QUALITY,
		GameSettings.KEY_VIEW_DISTANCE: GameSettings.DEFAULT_VIEW_DISTANCE,
		GameSettings.KEY_BUILDING_LOD_QUALITY: GameSettings.DEFAULT_BUILDING_LOD_QUALITY,
		GameSettings.KEY_TERRAIN_RELIEF: GameSettings.DEFAULT_TERRAIN_RELIEF,
		GameSettings.KEY_TERRAIN_MEMORY: GameSettings.DEFAULT_TERRAIN_MEMORY,
		GameSettings.KEY_VEGETATION_QUALITY: GameSettings.DEFAULT_VEGETATION_QUALITY,
		GameSettings.KEY_TREES: GameSettings.DEFAULT_LEVEL,
		GameSettings.KEY_DETAILS: GameSettings.DEFAULT_LEVEL,
		GameSettings.KEY_WATER: GameSettings.DEFAULT_LEVEL,
		GameSettings.KEY_CONTACT_SHADOWS: GameSettings.DEFAULT_CONTACT_SHADOWS,
		GameSettings.KEY_ANTI_ALIASING: GameSettings.DEFAULT_ANTI_ALIASING,
	}
	_sync_controls()
	_emit_dirty_state()

func _persisted_values() -> Dictionary:
	return {
		# The window itself, not the saved value: the player can leave or enter fullscreen
		# outside Options, and Apply must not undo that.
		GameSettings.KEY_FULLSCREEN: GameSettings.current_fullscreen(),
		GameSettings.KEY_SCREEN: GameSettings.current_screen(),
		GameSettings.KEY_HDR: bool(GameSettings.get_value(
			GameSettings.SECTION_GRAPHICS, GameSettings.KEY_HDR, GameSettings.DEFAULT_HDR)),
		GameSettings.KEY_VSYNC: GameSettings.get_vsync_enabled(),
		GameSettings.KEY_SHOW_FPS: GameSettings.get_show_fps(),
		GameSettings.KEY_MAX_FPS: GameSettings.get_max_fps(),
		GameSettings.KEY_RENDER_SCALE: GameSettings.get_render_scale(),
		GameSettings.KEY_SHADOW_QUALITY: GameSettings.get_shadow_quality(),
		GameSettings.KEY_VIEW_DISTANCE: GameSettings.get_view_distance(),
		GameSettings.KEY_BUILDING_LOD_QUALITY: GameSettings.get_building_lod_quality(),
		GameSettings.KEY_TERRAIN_RELIEF: GameSettings.get_terrain_relief(),
		GameSettings.KEY_TERRAIN_MEMORY: GameSettings.get_terrain_memory(),
		GameSettings.KEY_VEGETATION_QUALITY: GameSettings.get_vegetation_quality(),
		GameSettings.KEY_TREES: GameSettings.get_level(GameSettings.KEY_TREES),
		GameSettings.KEY_DETAILS: GameSettings.get_level(GameSettings.KEY_DETAILS),
		GameSettings.KEY_WATER: GameSettings.get_level(GameSettings.KEY_WATER),
		GameSettings.KEY_CONTACT_SHADOWS: GameSettings.get_contact_shadows(),
		GameSettings.KEY_ANTI_ALIASING: GameSettings.get_anti_aliasing(),
	}

# Option indices are stored directly except for On/Off toggles and values from a choice list.
func _value_for_index(key: String, index: int) -> Variant:
	if key in TOGGLES:
		return index == 1
	match key:
		GameSettings.KEY_MAX_FPS:
			return GameSettings.MAX_FPS_CHOICES[index]
		GameSettings.KEY_RENDER_SCALE:
			return GameSettings.RENDER_SCALE_CHOICES[index]
		GameSettings.KEY_SHADOW_QUALITY:
			return GameSettings.SHADOW_QUALITY_CHOICES[index]
		GameSettings.KEY_TERRAIN_RELIEF:
			return GameSettings.TERRAIN_RELIEF_CHOICES[index]
		GameSettings.KEY_TERRAIN_MEMORY:
			return GameSettings.TERRAIN_MEMORY_CHOICES[index]
		GameSettings.KEY_VEGETATION_QUALITY:
			return GameSettings.VEGETATION_QUALITY_CHOICES[index]
	return index

func _index_for_value(key: String, value: Variant) -> int:
	if key in TOGGLES:
		return 1 if value else 0
	match key:
		GameSettings.KEY_MAX_FPS:
			return GameSettings.MAX_FPS_CHOICES.find(value)
		GameSettings.KEY_RENDER_SCALE:
			return GameSettings.RENDER_SCALE_CHOICES.find(value)
		GameSettings.KEY_SHADOW_QUALITY:
			return GameSettings.SHADOW_QUALITY_CHOICES.find(value)
		GameSettings.KEY_TERRAIN_RELIEF:
			return GameSettings.TERRAIN_RELIEF_CHOICES.find(value)
		GameSettings.KEY_TERRAIN_MEMORY:
			return GameSettings.TERRAIN_MEMORY_CHOICES.find(value)
		GameSettings.KEY_VEGETATION_QUALITY:
			return GameSettings.VEGETATION_QUALITY_CHOICES.find(value)
	return int(value)

func _set_pending(key: String, value: Variant) -> void:
	if _syncing:
		return
	_pending[key] = value
	_level.select(GraphicsLevels.level_in(_pending))
	_emit_dirty_state()

func _sync_controls() -> void:
	if _choices.is_empty():
		return
	_syncing = true
	for key in _choices:
		(_choices[key] as OptionsRows.Cycler).select(_index_for_value(key, _pending[key]))
	_level.select(GraphicsLevels.level_in(_pending))
	_syncing = false

func _emit_dirty_state() -> void:
	emit_signal("dirty_changed", has_pending_changes())

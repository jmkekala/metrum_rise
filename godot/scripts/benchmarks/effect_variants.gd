# SPDX-License-Identifier: GPL-3.0-or-later

## The switchable effects the stream benchmark prices (`RENDER-134`): each part takes one effect out
## of the drawn frame, or draws less of it, and leaves the rest as the game has it. Parts join with
## `+`, also with the sun-shadow parts of `shadow_variants.gd` (`no_mirrors+low`); `full` is the
## game's own frame.
##
## - `trees_low` to `trees_ultra`, and so for `details`, `water`, `shade` and `aa`: that setting at that
##   graphics level; `level_low` to `level_ultra`: the whole preset (graphics_levels.gd).
## - `no_mirrors`: no lake mirror draws; the water marches the screen for its reflections, as it does
##   where a mirror does not reach. `one_mirror`: the second lake's mirror does not draw.
##   `both_mirrors`: with both drawing, both every frame rather than by turns (`RENDER-154`). The
##   one that would rest draws its last camera again: the price is right, not the picture.
## - `mirror_no_plants`, `mirror_no_ground`: the mirrors draw no tree and rock, or no terrain. The
##   second reaches the patches the mirrors know when the variant starts.
## - `no_slabs`: no bedrock slabs with their heath. It reaches the patches resident when the variant
##   starts (`slabs_missed` counts those made since).
## - `no_floor`: no forest floor (ground cover, its chunks and distant patches). `no_grass`: no grass.
## - `veg_grid4`, `veg_grid2`: a terrain patch is cut into 4 x 4 or 2 x 2 vegetation patches, not 8 x 8.
## - `trees_2km`: no tree past TREES_FAR_M. `no_vegetation`: no tree, bush, rock or hedge.
## - `apart_plants`, `apart_buildings`, `apart_cars`: each batch of the plants, the buildings or the
##   parked cars draws by itself, not with its look over the whole map (`RENDER-158`, `RENDER-159`).
## - `hide_buildings`, `hide_agents`, `hide_parked`, `hide_roads`, `hide_signs`, `hide_lights`: a city layer draws in no pass, its
##   shadows and its props with it (HIDDEN_LAYERS). Its instances drop out of every render layer, so
##   its scripts run on and the price is the drawing's; an instance made later still draws (a merged
##   building or car draw made in the turn, so their price is a little low).
## - `no_clouds`, `no_contact`: without the cloud pass, the contact shadow pass.
##
## The work that only follows an effect stays (the mirrors' vote and proxies), so a part's price is
## what its drawing costs. Benchmark-only: nothing in the game calls it.
extends RefCounted

const ShadowVariants := preload("res://scripts/benchmarks/shadow_variants.gd")
# The graphics levels and their settings, loaded by path: a control tree from before them has none.
const LEVELS_PATH := "res://scripts/core/graphics_levels.gd"
const SETTINGS_PATH := "res://scripts/core/game_settings.gd"

const NAMES: Array[String] = ["no_mirrors", "one_mirror", "both_mirrors",
	"mirror_no_plants", "mirror_no_ground", "no_slabs",
	"no_floor", "no_grass", "veg_grid4", "veg_grid2", "trees_2km", "no_vegetation", "apart_plants",
	"apart_buildings", "apart_cars", "no_clouds",
	"no_contact", "hide_buildings", "hide_agents", "hide_parked", "hide_roads", "hide_signs",
	"hide_lights"]
# Per layer part, the child of Main its nodes stand under, and the Rust slots it draws.
const HIDDEN_LAYERS := {"hide_buildings": ["Buildings", "buildings"], "hide_agents": ["Agents", "agents"],
	"hide_parked": ["ParkedCars", "parked"], "hide_roads": ["RoadTool/RoadChunks/RoadMeshChunks", ""],
	"hide_signs": ["RoadTool/RoadChunks/RoadSigns", ""], "hide_lights": ["RoadTool/RoadChunks/StreetLights", "lights"]}
# The node meta keeping a hidden instance's render layers.
const SAVED_LAYERS_META := &"effect_variant_layers"
# The parts that are a graphics level of one setting (graphics_levels.gd), `trees_low` to `aa_ultra`;
# `aa` takes Off, FXAA and the two sample counts in place of the levels, and `level_low` is the whole preset.
const LEVELS: Array[String] = ["low", "medium", "high", "ultra"]
const LEVEL_KEYS := {"trees": "trees_level", "details": "details_level", "water": "water_level",
	"shade": "shadow_quality", "aa": "anti_aliasing", "level": "level"}
# Parts of which a variant takes one at most.
const EXCLUSIVE := [["no_mirrors", "one_mirror", "both_mirrors"],
	["veg_grid4", "veg_grid2", "no_vegetation"], ["trees_2km", "no_vegetation"], ["apart_plants", "no_vegetation"]]
const TREES_FAR_M := 2000.0

# The mirror part in effect, read before every draw.
static var _mirror_part := ""
# The layer parts in effect.
static var _hidden: Array[String] = []
static var _reflection: Node
# Whether the mirrors draw the terrain and the plants.
static var _mirror_ground := true
static var _mirror_plants := true
# The vegetation's subdivision and far range overrides as last set: it starts over on a change only.
static var _vegetation_rules := [0, 0.0]

## Whether `variant` names a variant: parts of NAMES and of `ShadowVariants`, joined by `+`.
static func is_known(variant: String) -> bool:
	var parts := variant.split("+")
	for group: Array in EXCLUSIVE:
		if group.filter(func(name: String) -> bool: return parts.has(name)).size() > 1:
			return false
	return ShadowVariants.is_known(shadow_part(variant))

## What is left of `variant` for `ShadowVariants`; `full` when nothing is.
static func shadow_part(variant: String) -> String:
	var rest := Array(variant.split("+")).filter(func(part: String) -> bool: return not NAMES.has(part) and _level_part(part).is_empty())
	return "full" if rest.is_empty() else "+".join(rest)

## Applies `variant` (see `is_known`) to the running world under `main`, each effect it does not name
## as the game has it. The caller then waits for the view to settle.
static func apply(main: Node, sun: DirectionalLight3D, variant: String) -> void:
	var parts := variant.split("+")
	set_levels(main, variant)
	var lighting := main.get_node("SceneLighting")
	ShadowVariants.apply(lighting, sun, shadow_part(variant))
	apply_shadow_level(lighting)
	_set_mirrors(main, "no_mirrors" if parts.has("no_mirrors") else "one_mirror" if parts.has("one_mirror")
		else "both_mirrors" if parts.has("both_mirrors") else "")
	_set_mirror_ground(not parts.has("mirror_no_ground"))
	if _reflection != null and _mirror_plants == parts.has("mirror_no_plants"):
		_mirror_plants = not _mirror_plants
		main.get_node("StreamNode").set_vegetation_reflection_scenario(
			_reflection.call("reflection_scenario") if _mirror_plants else RID())
	for slabs: MeshInstance3D in _slabs(main):
		slabs.visible = not parts.has("no_slabs") and (not _has_levels() or load(LEVELS_PATH).slab_range_m() > 0.0)
		slabs.set_meta(&"effect_variant", true)
	for part: String in HIDDEN_LAYERS:
		if parts.has(part) != _hidden.has(part):
			_hide_layer(main, part, parts.has(part))
	_set_layer(main.get_node_or_null("UnderstoryFloor"), not parts.has("no_floor"))
	_set_layer(main.get_node_or_null("Grass"), not parts.has("no_grass"))
	var vegetation := main.get_node("Vegetation")
	vegetation.enabled = not parts.has("no_vegetation")
	for layer: String in ["plants", "cars"]:
		main.get_node("StreamNode").set_merging(layer, not parts.has("apart_" + layer))
	main.get_node("SimulationNode").set_building_merging(not parts.has("apart_buildings"))
	var rules := [4 if parts.has("veg_grid4") else 2 if parts.has("veg_grid2") else 0,
		TREES_FAR_M if parts.has("trees_2km") else 0.0]
	if rules != _vegetation_rules:
		_vegetation_rules = rules
		vegetation.patch_subdivision_override = rules[0]
		vegetation.far_range_override_m = rules[1]
		vegetation.rebuild_from_simulation_state()
	lighting.get("_cloud_effect").enabled = not parts.has("no_clouds")
	lighting.get("_contact_effect").enabled = not parts.has("no_contact") \
		and (not _has_levels() or load(SETTINGS_PATH).get_contact_shadows())

static func _has_levels() -> bool:
	return ResourceLoader.exists(LEVELS_PATH)

# The setting and level `part` names, empty for another part and in a tree without levels.
static func _level_part(part: String) -> Array:
	if not _has_levels():
		return []
	var at := part.rfind("_")
	var level := LEVELS.find(part.substr(at + 1))
	return [LEVEL_KEYS[part.left(at)], level] if at > 0 and level >= 0 and LEVEL_KEYS.has(part.left(at)) else []

## Whether `variant` names graphics levels only.
static func is_levels(variant: String) -> bool:
	return not Array(variant.split("+")).any(func(part: String) -> bool: return _level_part(part).is_empty())

## Gives the sun's shadows back to the level `set_levels` chose, which `ShadowVariants.apply` takes them from.
static func apply_shadow_level(lighting: Node) -> void:
	if _has_levels() and load(SETTINGS_PATH).graphics_overrides.has("shadow_quality"):
		lighting.apply_graphics_settings()

## Draws to the graphics levels `variant` names, every other setting as the game has it.
static func set_levels(main: Node, variant: String) -> void:
	if not _has_levels():
		return
	var settings: GDScript = load(SETTINGS_PATH)
	var chosen := {}
	for part in variant.split("+"):
		var level := _level_part(part)
		if not level.is_empty() and level[0] == "level":
			chosen.merge(load(LEVELS_PATH).preset(level[1]), true)
		elif not level.is_empty():
			chosen[level[0]] = settings.SHADOW_QUALITY_CHOICES[level[1]] if level[0] == "shadow_quality" else level[1]
	if chosen == settings.graphics_overrides:
		return
	settings.graphics_overrides = chosen
	settings.apply_view_settings()
	main.get_tree().call_group("graphics_settings", "apply_graphics_settings")
	main.get_tree().call_group("building_lod_renderers", "set_quality", settings.get_building_lod_quality())

## The slabs made since the last `apply`, which a slab part did not reach.
static func slabs_missed(main: Node) -> int:
	return _slabs(main).filter(func(slabs: Node) -> bool: return not slabs.has_meta(&"effect_variant")).size()

static func _slabs(main: Node) -> Array[Node]:
	return main.get_node("Terrain").find_children("Bedrock", "MeshInstance3D", true, false)

# A layer that shows itself every frame stays hidden only with its process off.
static func _set_layer(layer: Node3D, shown: bool) -> void:
	if layer != null:
		layer.set_process(shown)
		layer.visible = shown

# Takes a city layer's instances out of every render layer, or puts them back.
static func _hide_layer(main: Node, part: String, hidden: bool) -> void:
	var names: Array = HIDDEN_LAYERS[part]
	for node: GeometryInstance3D in main.get_node(names[0] as String).find_children("*", "GeometryInstance3D", true, false):
		if hidden:
			node.set_meta(SAVED_LAYERS_META, node.layers)
			node.layers = 0
		elif node.has_meta(SAVED_LAYERS_META):
			node.layers = node.get_meta(SAVED_LAYERS_META)
			node.remove_meta(SAVED_LAYERS_META)
	var stream := main.get_node("StreamNode")
	var simulation := main.get_node("SimulationNode")
	var censuses: Array[Dictionary] = []
	match names[1]:
		"buildings": censuses = [simulation.get_building_draw_census(false), simulation.get_building_draw_census(true)]
		"parked": censuses = [stream.get_draw_census("parked"), stream.get_draw_census("cars")]
		"agents": censuses = [stream.get_draw_census("agents")]
		"lights": censuses = [main.get_node("RoadTool/RoadChunks/StreetLights").get("_book").get_draw_census()]
	for census: Dictionary in censuses:
		for key: String in ["instance", "caster"]:
			for instance: int in census.get(key, PackedInt64Array()):
				if instance != 0:
					RenderingServer.instance_set_layer_mask(rid_from_int64(instance), 0 if hidden else 1)
	if hidden:
		_hidden.append(part)
	else:
		_hidden.erase(part)

# The reflection decides its mirrors in `frame_pre_draw`; this runs after it, being connected later.
static func _set_mirrors(main: Node, part: String) -> void:
	_reflection = main.get_node_or_null("SceneLighting/WaterReflection")
	_mirror_part = part
	if _reflection == null:
		return
	if not part.is_empty() and not RenderingServer.frame_pre_draw.is_connected(_hold_mirrors):
		RenderingServer.frame_pre_draw.connect(_hold_mirrors)
	elif part.is_empty() and RenderingServer.frame_pre_draw.is_connected(_hold_mirrors):
		RenderingServer.frame_pre_draw.disconnect(_hold_mirrors)
	# Both start again, each with a picture of its own.
	for mirror: Array in _reflection.get("_mirrors"):
		_reflection.call("_set_active", mirror, false)

static func _hold_mirrors() -> void:
	var mirrors: Array = _reflection.get("_mirrors")
	if _mirror_part == "both_mirrors":
		for mirror: Array in mirrors:
			_reflection.call("_set_active", mirror, mirror[3])
		return
	for index in range(1 if _mirror_part == "one_mirror" else 0, mirrors.size()):
		_reflection.call("_set_active", mirrors[index], false)
	_reflection.call("_publish_planes")

# Takes the terrain the mirrors know out of their pictures, or puts it back.
static func _set_mirror_ground(shown: bool) -> void:
	if _reflection == null or shown == _mirror_ground:
		return
	_mirror_ground = shown
	for book: Dictionary in [_reflection.get("_proxies"), _reflection.get("_slab_proxies")]:
		for proxy: Array in book.values():
			RenderingServer.instance_set_visible(proxy[0], shown)

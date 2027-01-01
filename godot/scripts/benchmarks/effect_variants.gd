# SPDX-License-Identifier: GPL-3.0-or-later

## The switchable effects the stream benchmark prices (`RENDER-134`): each part takes one effect out
## of the drawn frame, or draws less of it, and leaves the rest as the game has it. Parts join with
## `+`, also with the sun-shadow parts of `shadow_variants.gd` (`no_mirrors+low`); `full` is the
## game's own frame.
##
## - `no_mirrors`: no lake mirror draws; the water marches the screen for its reflections, as it does
##   where a mirror does not reach. `one_mirror`: the second lake's mirror does not draw.
##   `turn_mirrors`: with both drawing, one a frame by turns; a mirror alone draws every frame. The
##   water reads a mirror a frame old through the newest camera, so this prices the drawing only: its
##   picture is not the one a game would show.
## - `no_slabs`: no bedrock slabs with their heath. `slabs_4km`: none past SLABS_FAR_M. Both reach the
##   patches resident when the variant starts (`slabs_missed` counts those made since).
## - `no_floor`: no forest floor (ground cover, its chunks and distant patches). `no_grass`: no grass.
## - `veg_grid4`, `veg_grid2`: a terrain patch is cut into 4 x 4 or 2 x 2 vegetation patches, not 8 x 8.
## - `trees_2km`: no tree past TREES_FAR_M. `no_vegetation`: no tree, bush, rock or hedge.
## - `no_clouds`, `no_contact`: without the cloud pass, the contact shadow pass.
##
## The work that only follows an effect stays (the mirrors' vote and proxies), so a part's price is
## what its drawing costs. Benchmark-only: nothing in the game calls it.
extends RefCounted

const ShadowVariants := preload("res://scripts/benchmarks/shadow_variants.gd")

const NAMES: Array[String] = ["no_mirrors", "one_mirror", "turn_mirrors", "no_slabs", "slabs_4km",
	"no_floor", "no_grass", "veg_grid4", "veg_grid2", "trees_2km", "no_vegetation", "no_clouds",
	"no_contact"]
# Parts of which a variant takes one at most.
const EXCLUSIVE := [["no_mirrors", "one_mirror", "turn_mirrors"], ["no_slabs", "slabs_4km"],
	["veg_grid4", "veg_grid2", "no_vegetation"], ["trees_2km", "no_vegetation"]]
const SLABS_FAR_M := 4000.0
const TREES_FAR_M := 2000.0

# The mirror part in effect, read before every draw.
static var _mirror_part := ""
static var _reflection: Node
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
	var rest := Array(variant.split("+")).filter(func(part: String) -> bool: return not NAMES.has(part))
	return "full" if rest.is_empty() else "+".join(rest)

## Applies `variant` (see `is_known`) to the running world under `main`, each effect it does not name
## as the game has it. The caller then waits for the view to settle.
static func apply(main: Node, sun: DirectionalLight3D, variant: String) -> void:
	var parts := variant.split("+")
	var lighting := main.get_node("SceneLighting")
	ShadowVariants.apply(lighting, sun, shadow_part(variant))
	_set_mirrors(main, "no_mirrors" if parts.has("no_mirrors") else "one_mirror" if parts.has("one_mirror")
		else "turn_mirrors" if parts.has("turn_mirrors") else "")
	for slabs: MeshInstance3D in _slabs(main):
		slabs.visible = not parts.has("no_slabs")
		slabs.visibility_range_end = SLABS_FAR_M if parts.has("slabs_4km") else 0.0
		slabs.set_meta(&"effect_variant", true)
	_set_layer(main.get_node_or_null("UnderstoryFloor"), not parts.has("no_floor"))
	_set_layer(main.get_node_or_null("Grass"), not parts.has("no_grass"))
	var vegetation := main.get_node("Vegetation")
	vegetation.enabled = not parts.has("no_vegetation")
	var rules := [4 if parts.has("veg_grid4") else 2 if parts.has("veg_grid2") else 0,
		TREES_FAR_M if parts.has("trees_2km") else 0.0]
	if rules != _vegetation_rules:
		_vegetation_rules = rules
		vegetation.patch_subdivision_override = rules[0]
		vegetation.far_range_override_m = rules[1]
		vegetation.rebuild_from_simulation_state()
	lighting.get("_cloud_effect").enabled = not parts.has("no_clouds")
	lighting.get("_contact_effect").enabled = not parts.has("no_contact")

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
	# The reflection sets a mirror's target only when it starts or stops: let it start them again.
	for mirror: Array in _reflection.get("_mirrors"):
		_reflection.call("_set_active", mirror, false)

static func _hold_mirrors() -> void:
	var mirrors: Array = _reflection.get("_mirrors")
	if _mirror_part == "turn_mirrors":
		var both: bool = mirrors[0][3] and mirrors[1][3]
		for index in mirrors.size():
			var drawn: bool = mirrors[index][3] and (not both or Engine.get_frames_drawn() % 2 == index)
			mirrors[index][0].render_target_update_mode = (
				SubViewport.UPDATE_ALWAYS if drawn else SubViewport.UPDATE_DISABLED)
		return
	for index in range(1 if _mirror_part == "one_mirror" else 0, mirrors.size()):
		_reflection.call("_set_active", mirrors[index], false)
	_reflection.call("_publish_planes")

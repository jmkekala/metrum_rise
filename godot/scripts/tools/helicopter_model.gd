# SPDX-License-Identifier: GPL-3.0-or-later

## How the helicopter looks (docs/vehicles.md "Flying"): our own model, built by
## tools/helicopter_model.py. The nose is towards -Z and the origin on the ground under the mast.
## `full` keeps the nearest level at any distance, for the one the player flies.
extends Node3D

const SCENE := preload("res://assets/models/helicopter/helicopter.glb")
const LightShader := preload("res://scripts/shaders/aircraft_light.gdshader")

## Upper and lower colour, the line between them, and whether it carries the lettering.
const PAINTS: Array[Dictionary] = [
	{"name": "Red", "body": Color(0.72, 0.09, 0.06), "low": Color(0.88, 0.88, 0.86), "line": Color(0.1, 0.1, 0.11)},
	{"name": "Blue", "body": Color(0.10, 0.24, 0.50), "low": Color(0.88, 0.88, 0.86), "line": Color(0.80, 0.62, 0.16)},
	{"name": "Graphite", "body": Color(0.20, 0.21, 0.23), "low": Color(0.12, 0.12, 0.13), "line": Color(0.75, 0.30, 0.08)},
	{"name": "Medical", "body": Color(0.92, 0.91, 0.87), "low": Color(0.05, 0.36, 0.36), "line": Color(0.93, 0.45, 0.10),
		"letters": Color(0.04, 0.24, 0.26)},
]
# The rotors' radii.
const ROTOR_M := 5.2
const TAIL_ROTOR_M := 0.92
# The cabin's width and length, for those who walk round it.
const CABIN_M := Vector2(2.2, 4.4)
# Where the second and the third level take over, metres.
const LEVELS_M: Array[float] = [45.0, 160.0]
# The share of full speed at which the blades start to blur, and where only the disc is left.
const BLUR := Vector2(0.3, 0.62)
const DISC_ALPHA := 0.13
# Radians a rear door swings when it is wide open.
const DOOR_SWING := 1.9
const CREW_DOOR_SWING := 1.15

# Its lamps as on a real one: steady red to the left and green to the right, a red beacon on the fin and
# under the belly that flashes, and a white double flash on the tail. A flash is when it starts and how
# long it burns, seconds, within the PERIOD_S; a lamp without any burns steadily.
const PERIOD_S := 1.4
const LAMPS: Array[Dictionary] = [
	{"at": Vector3(-1.2, 2.09, 4.86), "colour": Color(1.0, 0.04, 0.02), "energy": 2.5, "flashes": []},
	{"at": Vector3(1.2, 2.09, 4.86), "colour": Color(0.02, 1.0, 0.25), "energy": 2.5, "flashes": []},
	{"at": Vector3(0.0, 3.57, 6.5), "colour": Color(1.0, 0.04, 0.02), "energy": 7.0, "flashes": [Vector2(0.0, 0.16)]},
	{"at": Vector3(0.0, 0.47, 0.6), "colour": Color(1.0, 0.04, 0.02), "energy": 7.0, "flashes": [Vector2(0.7, 0.16)]},
	{"at": Vector3(0.0, 3.2, 6.82), "colour": Color(1.0, 0.98, 0.94), "energy": 5.0,
		"flashes": [Vector2(0.3, 0.06), Vector2(0.45, 0.06)]},
]

# One helicopter's materials, kept from the menu on so their shaders stay compiled.
static var _warm: Array[Material] = []

var full := true:
	set(value):
		full = value
		_set_levels()

var _parts: Dictionary[String, MeshInstance3D] = {}
var _paint_materials: Dictionary[String, StandardMaterial3D] = {}
var _blades: Array[StandardMaterial3D] = []
var _discs: Array[MeshInstance3D] = []
var _lamps: Array[MeshInstance3D] = []
var _rotor := Node3D.new()
var _tail := Node3D.new()


func _init() -> void:
	var model := SCENE.instantiate()
	_rotor.position = (model.get_node("rotor_0") as Node3D).position
	_tail.position = (model.get_node("tail_0") as Node3D).position
	add_child(_rotor)
	add_child(_tail)
	var lettered: Array[MeshInstance3D] = []
	for part: MeshInstance3D in model.find_children("*", "MeshInstance3D"):
		model.remove_child(part)
		part.owner = null
		_parts[part.name] = part
		var turning := _rotor if part.name.begins_with("rotor") else _tail if part.name.begins_with("tail") else null
		if part.name.begins_with("letters_"):
			lettered.append(part)
		elif turning == null:
			add_child(part)
		else:
			part.position = Vector3.ZERO
			turning.add_child(part)
		_dress(part)
	model.free()
	# What is written on a door turns with it.
	for part in lettered:
		part.position = Vector3.ZERO
		_parts["crew_door" if part.name == "letters_crew" else part.name.replace("letters", "clam")].add_child(part)
	_discs = [_disc(_rotor, ROTOR_M, Vector3.ZERO), _disc(_tail, TAIL_ROTOR_M, Vector3(0.0, 0.0, PI * 0.5))]
	for lamp in LAMPS:
		_lamps.append(_lamp(lamp))
		add_child(_lamps[-1])
	_set_levels()
	wear(0)


## The paints, for a menu.
static func palette() -> PackedColorArray:
	var colours := PackedColorArray()
	for paint in PAINTS:
		colours.append((paint["body"] as Color).srgb_to_linear())
	return colours


## The menu's pipeline prewarm templates (`RENDER-43`): every material on its own part, the blades
## both still and blurred.
static func pipeline_prewarm_surfaces() -> Array:
	var pairs := []
	for share: float in [0.0, 1.0]:
		var one: Node3D = new()
		one.show_rotors(share, 0.0, 0.0)
		for part: MeshInstance3D in one.find_children("*", "MeshInstance3D", true, false):
			if part.material_override != null:
				pairs.append([part.mesh, part.material_override])
				continue
			for surface in part.mesh.get_surface_count():
				var alone := ArrayMesh.new()
				alone.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, part.mesh.surface_get_arrays(surface), [], {},
					(part.mesh as ArrayMesh).surface_get_format(surface) & Mesh.ARRAY_FLAG_COMPRESS_ATTRIBUTES)
				pairs.append([alone, part.get_active_material(surface)])
		one.free()
	# A pair for each kind of material on each vertex format is enough.
	var kinds := {}
	for pair: Array in pairs:
		var mesh := pair[0] as Mesh
		var format: int = (mesh as ArrayMesh).surface_get_format(0) if mesh is ArrayMesh else -1
		kinds[[format, (pair[1] as Material).get_rid()]] = pair
	_warm.assign(kinds.values().map(func(pair: Array) -> Material: return pair[1]))
	return kinds.values()


## Paints it as PAINTS[which].
func wear(which: int) -> void:
	var paint := PAINTS[which]
	_paint_materials["paint"].albedo_color = paint["body"]
	_paint_materials["paint_low"].albedo_color = paint["low"]
	_paint_materials["paint_line"].albedo_color = paint["line"]
	for name: String in ["lettering", "letters_left", "letters_right", "letters_crew"]:
		_parts[name].visible = paint.has("letters")
	if paint.has("letters"):
		_paint_materials["lettering"].albedo_color = paint["letters"]


func seat_pilot(seated: bool) -> void:
	_parts["pilot"].visible = seated


## The pilot's door opens by a share of 1.
func open_crew(share: float) -> void:
	_parts["crew_door"].rotation.y = CREW_DOOR_SWING * share


## The rear doors open by a share of 1; `is_empty` hides the stretcher.
func open_rear(share: float, is_empty: bool) -> void:
	_parts["clam_left"].rotation.y = -DOOR_SWING * share
	_parts["clam_right"].rotation.y = DOOR_SWING * share
	_parts["stretcher"].visible = not is_empty


## The rotors at `share` of full speed, turned by `spin` and `tail_spin` radians. The blades fade
## into a disc as they get too fast to see.
func show_rotors(share: float, spin: float, tail_spin: float) -> void:
	_rotor.rotation.y = spin
	_tail.rotation.x = tail_spin
	var blur := smoothstep(BLUR.x, BLUR.y, share)
	for blade in _blades:
		blade.albedo_color.a = 1.0 - 0.84 * blur
		blade.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA if blur > 0.0 else BaseMaterial3D.TRANSPARENCY_DISABLED
	for disc in _discs:
		disc.visible = blur > 0.0
		(disc.material_override as StandardMaterial3D).albedo_color.a = DISC_ALPHA * blur


## The lamps at `clock` seconds, all dark unless `on`.
func show_lamps(on: bool, clock: float) -> void:
	var now := fposmod(clock, PERIOD_S)
	for i in _lamps.size():
		var flashes: Array = LAMPS[i]["flashes"]
		var lit := on and (flashes.is_empty() or flashes.any(func(flash: Vector2) -> bool:
			return now >= flash.x and now < flash.x + flash.y))
		_lamps[i].visible = lit


static func _lamp(lamp: Dictionary) -> MeshInstance3D:
	var node := MeshInstance3D.new()
	node.name = "lamp"
	var quad := QuadMesh.new()
	quad.size = Vector2(2.0, 2.0)
	node.mesh = quad
	node.position = lamp["at"]
	node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	# Drawn larger than its quad from afar.
	node.extra_cull_margin = 30.0
	var material := ShaderMaterial.new()
	material.shader = LightShader
	material.set_shader_parameter("colour", lamp["colour"])
	material.set_shader_parameter("energy", lamp["energy"])
	node.material_override = material
	return node


# The glass is the game's own, and what changes gets a material of this helicopter's own.
func _dress(part: MeshInstance3D) -> void:
	for surface in part.mesh.get_surface_count():
		var source := part.mesh.surface_get_material(surface) as StandardMaterial3D
		var name := source.resource_name
		if name in ["paint", "paint_low", "paint_line", "lettering", "blade", "blade_tip"]:
			if not _paint_materials.has(name):
				var own := source.duplicate() as StandardMaterial3D
				_paint_materials[name] = own
				if name.begins_with("paint"):
					own.clearcoat_enabled = true
					own.clearcoat = 0.6
					own.clearcoat_roughness = 0.08
				elif name.begins_with("blade"):
					_blades.append(own)
			part.set_surface_override_material(surface, _paint_materials[name])
		elif name == "glass":
			var glass := source.duplicate() as StandardMaterial3D
			glass.albedo_color = Color(0.06, 0.09, 0.10, 0.34)
			glass.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
			glass.roughness = 0.03
			glass.metallic_specular = 0.8
			part.set_surface_override_material(surface, glass)


# Near, middle and far; what has fewer levels keeps its last.
func _set_levels() -> void:
	for name: String in _parts:
		var part := _parts[name]
		var level := int(name.right(1)) if name.right(1).is_valid_int() else 0
		var last := level == 2 or (level == 1 and not name.begins_with("body"))
		if name.begins_with("clam") or name.begins_with("letters_") or name == "crew_door":
			# The farther levels have their doors in the hull.
			part.visibility_range_end = 0.0 if full else LEVELS_M[0]
			continue
		part.visibility_range_begin = 0.0 if level == 0 else LEVELS_M[level - 1]
		part.visibility_range_end = 0.0 if last or (full and level == 0) else LEVELS_M[level]
		if level > 0:
			part.visible = not full


static func _disc(parent: Node3D, radius: float, turned: Vector3) -> MeshInstance3D:
	var node := MeshInstance3D.new()
	var mesh := CylinderMesh.new()
	mesh.top_radius = radius
	mesh.bottom_radius = radius
	mesh.height = 0.01
	mesh.radial_segments = 64
	mesh.rings = 0
	node.mesh = mesh
	node.rotation = turned
	node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var material := StandardMaterial3D.new()
	material.albedo_color = Color(0.06, 0.06, 0.065, 0.0)
	material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	material.roughness = 0.6
	node.material_override = material
	parent.add_child(node)
	return node

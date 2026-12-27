# SPDX-License-Identifier: GPL-3.0-or-later

## The dust a low helicopter blows off dry sand (docs/vehicles.md "Flying"): one small mesh the
## shader moves (rotor_dust.gdshader), drawn only where sand lies near. It looks at the ground
## round the machine about twice a second, two of the 24 points a step.
extends MeshInstance3D

const DUST := preload("res://scripts/shaders/rotor_dust.gdshader")
const PUFFS := 200
# Must match rotor_dust.gdshader.
const WAYS := 12
const NEAR_M := 5.5
const FAR_M := 15.0
const LOOK_S := 0.1
const ASKED_A_STEP := 2
# Sand less than this over the water beside it is damp.
const DRY_M := 0.25

var simulation_node: Node
var _wait := 0.0
# The points asked about in this round, and whether one was sand.
var _asked := 0
var _sand := false
var _near := PackedVector2Array()
var _far := PackedVector2Array()


func _init(simulation: Node) -> void:
	simulation_node = simulation
	mesh = _puffs()
	material_override = _paint()
	cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	top_level = true
	custom_aabb = AABB(Vector3(-30, -20, -30), Vector3(60, 40, 60))
	visible = false


## The menu's pipeline prewarm templates (`RENDER-43`).
static func pipeline_prewarm_surfaces() -> Array:
	return [[_puffs(), _paint()]]


static func _paint() -> ShaderMaterial:
	var paint := ShaderMaterial.new()
	paint.shader = DUST
	return paint


static func _puffs() -> ArrayMesh:
	var corners := PackedVector3Array()
	var numbers := PackedVector2Array()
	var normals := PackedVector3Array()
	var order := PackedInt32Array()
	for puff in PUFFS:
		var number := Vector2(fposmod(puff * 0.754878, 1.0), fposmod(puff * 0.569840, 1.0))
		for corner: Vector2 in [Vector2(-1, -1), Vector2(1, -1), Vector2(1, 1), Vector2(-1, 1)]:
			corners.append(Vector3(corner.x, corner.y, 0.0))
			numbers.append(number)
			normals.append(Vector3.UP)
		for index: int in [0, 1, 2, 0, 2, 3]:
			order.append(puff * 4 + index)
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = corners
	arrays[Mesh.ARRAY_TEX_UV] = numbers
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_INDEX] = order
	var puffs := ArrayMesh.new()
	puffs.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return puffs


## Follows the machine at `at`; `blows` is false where it is too high to raise any.
func follow(at: Vector3, blows: bool, delta: float) -> void:
	if not blows:
		visible = false
		_wait = 0.0
		_asked = 0
		_sand = false
		return
	global_position = at
	_wait -= delta
	if _wait > 0.0:
		return
	# Between houses each question costs a third of a millisecond, so a few a frame.
	for i in ASKED_A_STEP:
		var point := _ring_point(at, _asked)
		_sand = _sand or simulation_node.get_drive_ground(Vector3(point.x, at.y, point.y)) == "beach"
		_asked += 1
	if _asked < 2 * WAYS:
		return
	_wait = LOOK_S
	_asked = 0
	var sand := _sand
	_sand = false
	if not sand:
		visible = false
		return
	_near = _look(at, NEAR_M)
	_far = _look(at, FAR_M)
	visible = _sandy(_near) or _sandy(_far)
	if visible:
		var paint := material_override as ShaderMaterial
		paint.set_shader_parameter("ground_near", _near)
		paint.set_shader_parameter("ground_far", _far)


static func _sandy(ring: PackedVector2Array) -> bool:
	for point in ring:
		if point.x > 0.0:
			return true
	return false


# The points of both rings by number, the near one's first.
static func _ring_point(at: Vector3, number: int) -> Vector2:
	var reach := NEAR_M if number < WAYS else FAR_M
	return Vector2(at.x, at.z) + Vector2.from_angle(TAU * (number % WAYS) / WAYS) * reach


# Dry sand (x, 0 or 1) and the ground's height (y) round `at`, `reach` away.
func _look(at: Vector3, reach: float) -> PackedVector2Array:
	var ring := PackedVector2Array()
	for way in WAYS:
		var point := Vector2(at.x, at.z) + Vector2.from_angle(TAU * way / WAYS) * reach
		var ground: float = simulation_node.get_world_surface_height(point)
		var water: float = simulation_node.get_camera_water_surface_at(point)
		var dry := not (is_finite(water) and ground < water + DRY_M)
		dry = dry and simulation_node.get_drive_ground(Vector3(point.x, ground, point.y)) == "beach"
		ring.append(Vector2(float(dry), maxf(ground, water) if is_finite(water) else ground))
	return ring

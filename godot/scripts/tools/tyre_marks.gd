# SPDX-License-Identifier: GPL-3.0-or-later

## Marks behind the driven car's wheels (docs/vehicles.md "Drive mode"): rubber on a road, or
## grooves in sand and gravel. A ring of flat quads: a new one replaces the oldest, and each fades `hold_s`
## after it was laid. Laying one is O(1) and all of them are one draw. Nothing saves them.
extends MultiMeshInstance3D

const RUBBER := preload("res://scripts/shaders/tyre_marks.gdshader")
const SAND := preload("res://scripts/shaders/sand_tracks.gdshader")
const FADE_S := 30.0
# A quad's length; shorter steps wait for the next frame.
const STEP_M := 0.25
const LIFT_M := 0.015
# Quads that turn more than this against each other are not joined.
const MAX_JOINT_RAD := 1.0
# The way rolled starts over here, or its fraction would grow coarse.
const WAY_WRAP_M := 850.0

var _next := 0
var _now := 0.0
var _last_laid := -INF
var _size := 0
var _hold_s := 0.0
# Each wheel's last point, or null when it leaves no mark, and its last quad, or -1.
var _from: Array[Variant] = []
var _last_quad := PackedInt32Array()
var _way := PackedFloat32Array()
var _last_strength := PackedFloat32Array()


func _init(shader: Shader = RUBBER, wheels := 2, size := 4096, hold_s := 60.0) -> void:
	name = "TyreMarks" if shader == RUBBER else "SandTracks"
	_size = size
	_hold_s = hold_s
	_from.resize(wheels)
	_last_quad.resize(wheels)
	_way.resize(wheels)
	_last_strength.resize(wheels)
	_last_quad.fill(-1)
	var quad := PlaneMesh.new()
	quad.size = Vector2.ONE
	var paint := ShaderMaterial.new()
	paint.shader = shader
	paint.set_shader_parameter("hold_s", hold_s)
	paint.set_shader_parameter("fade_s", FADE_S)
	quad.material = paint
	multimesh = MultiMesh.new()
	multimesh.transform_format = MultiMesh.TRANSFORM_3D
	multimesh.use_custom_data = true
	multimesh.use_colors = true
	multimesh.mesh = quad
	multimesh.instance_count = size
	multimesh.visible_instance_count = 0
	# Around wherever the car goes, so the engine never measures the ring again.
	custom_aabb = AABB(Vector3(-1e5, -1e4, -1e5), Vector3(2e5, 2e4, 2e5))
	cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	set_process(false)


## The menu's pipeline prewarm templates (`RENDER-43`): the shader on the quad.
static func pipeline_prewarm_surfaces() -> Array:
	var pairs := []
	for shader: Shader in [RUBBER, SAND]:
		var paint := ShaderMaterial.new()
		paint.shader = shader
		pairs.append([PlaneMesh.new(), paint])
	return pairs


func _process(delta: float) -> void:
	_now += delta
	(multimesh.mesh as PlaneMesh).material.set_shader_parameter("now", _now)
	if _now - _last_laid > _hold_s + FADE_S:
		clear()


## Continues wheel `wheel`'s mark to `at`, `width` wide and `strength` dark or deep (0 lifts the tyre).
func lay(wheel: int, at: Vector3, width: float, strength: float) -> void:
	if strength <= 0.0:
		_end(wheel)
		return
	at.y += LIFT_M
	if _from[wheel] == null:
		_from[wheel] = at
		return
	var from: Vector3 = _from[wheel]
	var along := at - from
	if along.length() < STEP_M:
		return
	_from[wheel] = at
	var length := along.length()
	var across := along.cross(Vector3.UP).normalized() * width
	var frame := Basis(across, Vector3.UP, along)
	multimesh.set_instance_transform(_next, Transform3D(frame, (from + at) * 0.5))
	multimesh.set_instance_custom_data(_next, Color(_now, _last_strength[wheel], _join(wheel, along, width), 0.0))
	multimesh.set_instance_color(_next, Color(_way[wheel], length, width, strength))
	_last_strength[wheel] = strength
	_way[wheel] = fmod(_way[wheel] + length, WAY_WRAP_M)
	_last_quad[wheel] = _next
	_next = (_next + 1) % _size
	multimesh.visible_instance_count = maxi(multimesh.visible_instance_count, _next if _next > 0 else _size)
	_last_laid = _now
	set_process(true)


# Slants the end of the wheel's last quad and gives the slant of the new one's start, so that in a
# bend the two meet along one line: a gap or an overlap there shows as a bar across the mark.
func _join(wheel: int, along: Vector3, width: float) -> float:
	var last := _last_quad[wheel]
	if last < 0 or last == _next:
		return 0.0
	var before := multimesh.get_instance_transform(last).basis
	var a := Vector2(before.z.x, before.z.z)
	var b := Vector2(along.x, along.z)
	# Positive to the left, seen from above.
	var bend := -a.angle_to(b)
	if absf(bend) > MAX_JOINT_RAD:
		return 0.0
	var slant := tan(bend * 0.5)
	var data := multimesh.get_instance_custom_data(last)
	data.a = slant * before.x.length() / a.length()
	multimesh.set_instance_custom_data(last, data)
	return -slant * width / b.length()


# Lifts the wheel; its mark runs out in its last quad.
func _end(wheel: int) -> void:
	var last := _last_quad[wheel]
	if last >= 0:
		var data := multimesh.get_instance_color(last)
		data.a = 0.0
		multimesh.set_instance_color(last, data)
	_from[wheel] = null
	_last_quad[wheel] = -1
	_last_strength[wheel] = 0.0


func lift() -> void:
	for wheel in _from.size():
		_end(wheel)


func clear() -> void:
	lift()
	_next = 0
	_now = 0.0
	_last_laid = -INF
	multimesh.visible_instance_count = 0
	set_process(false)

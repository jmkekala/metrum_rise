# SPDX-License-Identifier: GPL-3.0-or-later

## Player wheel spray. A bounded ring of sheet strips flies in world space.
extends Node3D

signal splashed(at: Vector3, side: Vector3, strength: float)

const Lighting := preload("res://scripts/core/scene_lighting.gd")
const Spray := preload("res://scripts/shaders/puddle_splash.gdshader")
const COUNT := 384

var water := preload("res://scripts/tools/puddles.gd").new()
var _sheet := MultiMesh.new()
var _paint := ShaderMaterial.new()
var _batch := MultiMeshInstance3D.new()
var _last := Vector3.INF
var _seeds := Vector2.INF
var _cursor := 0
var _clock := 0.0
var _until := 0.0


func _ready() -> void:
	top_level = true
	global_transform = Transform3D.IDENTITY
	_sheet.transform_format = MultiMesh.TRANSFORM_3D
	_sheet.use_custom_data = true
	_sheet.mesh = QuadMesh.new()
	_sheet.instance_count = COUNT
	_sheet.visible_instance_count = 0
	_paint.shader = Spray
	_batch.multimesh = _sheet
	_batch.material_override = _paint
	_batch.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(_batch)
	set_process(false)


func _process(delta: float) -> void:
	_clock += delta
	if _clock >= _until:
		_sheet.visible_instance_count = 0
		_cursor = 0
		_clock = 0.0
		_paint.set_shader_parameter("age_s", 0.0)
		set_process(false)
	else:
		_paint.set_shader_parameter("age_s", _clock)


func pass_through(delta: float, wheels: PackedVector3Array, velocity: Vector3, heavy: bool) -> void:
	if Lighting.gutter_fill <= 0.0 or delta <= 0.0 or wheels.is_empty():
		_last = Vector3.INF
		return
	if wheels[0].distance_squared_to(_last) > 100.0:
		_last = Vector3.INF
	var speed := velocity.length()
	if speed < 0.25:
		return
	var ahead := velocity / speed
	var right := ahead.cross(Vector3.UP).normalized()
	var small := wheels.size() == 2
	var pace := minf(speed / 11.11, 1.45)
	for i in wheels.size():
		var wheel := wheels[i]
		var depth := water.depth_at(Vector2(wheel.x, wheel.z))
		if depth <= 0.01:
			continue
		var strength := sqrt(depth) * pace * (0.50 if small else (1.12 if heavy else 1.0))
		var side := right
		if not small and (i ^ 1) < wheels.size() and (wheel - wheels[i ^ 1]).dot(right) < 0:
			side = -right
		if not _last.is_finite() or _seeds != water.contact:
			_seeds = water.contact
			_last = wheel
			splashed.emit(wheel, side, minf(strength, 1.0))
		_throw(wheel, ahead, side, speed, strength)
		if small:
			_throw(wheel, ahead, -side, speed, strength)


func _throw(at: Vector3, ahead: Vector3, side: Vector3, speed: float, strength: float) -> void:
	var basis := Basis(Vector3.UP, atan2(-ahead.z, ahead.x)).scaled_local(Vector3(
		clampf(speed / 35.0, 0.09, 0.55), 1.0, 1.0))
	for j in 4:
		var scatter := fposmod(_cursor * 0.618034, 1.0)
		var outward := (2.1 + strength * 2.6) * (0.76 + scatter * 0.4)
		var up := (0.38 + 2.8 * strength) * (0.5 + j * 0.18)
		var v := side * outward + Vector3.UP * up + ahead * speed * (0.04 + scatter * 0.14)
		_sheet.set_instance_transform(_cursor, Transform3D(basis, at + Vector3.UP * 0.025))
		_sheet.set_instance_custom_data(_cursor, Color(v.x, v.y, v.z, _clock))
		_cursor = (_cursor + 1) % COUNT
	_sheet.visible_instance_count = mini(COUNT, _sheet.visible_instance_count + 4)
	_batch.custom_aabb = AABB(at - Vector3(15, 3, 15), Vector3(30, 8, 30))
	_until = _clock + 1.1
	set_process(true)

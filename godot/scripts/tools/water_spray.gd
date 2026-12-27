# SPDX-License-Identifier: GPL-3.0-or-later

## The water the water scooter throws up (docs/vehicles.md "Water scooter"): a few drops
## off the bow and the jet and the splash as it comes down. A ring of handfuls of drops flown by their shader; each is set once as it is thrown, and nothing is drawn while none are in the air.
extends MultiMeshInstance3D

const PAINT := preload("res://scripts/shaders/water_spray.gdshader")
const COUNT := 420
const LONGEST_S := 1.5
# Handfuls a second at full strength: each bow sheet's, and the jet's.
const BOW_RATE := 34.0
const JET_RATE := 26.0

var _paint := ShaderMaterial.new()
var _next := 0
var _clock := 0.0
var _until := 0.0
var _bow_due := 0.0
var _jet_due := 0.0


func _init() -> void:
	top_level = true
	multimesh = MultiMesh.new()
	multimesh.transform_format = MultiMesh.TRANSFORM_3D
	multimesh.use_custom_data = true
	multimesh.mesh = QuadMesh.new()
	multimesh.instance_count = COUNT
	multimesh.visible_instance_count = 0
	_paint.shader = PAINT
	material_override = _paint
	cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	set_process(false)


func _process(delta: float) -> void:
	_clock += delta
	if _clock > _until:
		multimesh.visible_instance_count = 0
		_next = 0
		_clock = 0.0
		_until = 0.0
		set_process(false)
	_paint.set_shader_parameter("age_s", _clock)


## The sheets off the bow at `bow` and the plume behind the jet at `stern`, over still water at `level`,
## going `velocity`; `lean` throws the outer sheet higher and `jet` is 0 to 1.
func run(delta: float, bow: Vector3, stern: Vector3, velocity: Vector2, level: float, lean: float, jet: float) -> void:
	var speed := velocity.length()
	_paint.set_shader_parameter("level", level)
	if speed < 0.5 and jet < 0.1:
		return
	var ahead := Vector3(velocity.x, 0.0, velocity.y) / maxf(speed, 0.01)
	var left := Vector3(ahead.z, 0.0, -ahead.x)
	var pace := clampf(speed / 22.0, 0.0, 1.0)
	_bow_due += delta * BOW_RATE * smoothstep(2.0, 9.0, speed)
	while _bow_due >= 1.0:
		_bow_due -= 1.0
		for side: float in [1.0, -1.0]:
			var a := _scatter(0.618034)
			var b := _scatter(0.754878)
			# The side it leans to digs in and throws more.
			var more := clampf(1.0 + side * lean * 1.4, 0.3, 1.9)
			_throw(bow + left * side * 0.42 - ahead * a * 1.1,
				left * side * (1.0 + 3.4 * pace) * (0.6 + 0.6 * b) * more + ahead * speed * (0.25 + 0.3 * a)
				+ Vector3.UP * (0.5 + 1.7 * pace) * (0.4 + 0.9 * a) * more,
				lerpf(0.14, 0.34, pace) * (0.6 + 0.7 * b), 0.35 + 0.45 * pace)
	_jet_due += delta * JET_RATE * jet * jet
	while _jet_due >= 1.0:
		_jet_due -= 1.0
		var a := _scatter(0.618034)
		var b := _scatter(0.754878)
		_throw(stern, ahead * (speed * 0.45 - 2.5 * a) + left * (b - 0.5) * (1.2 + 1.2 * pace)
			+ Vector3.UP * (0.8 + 2.4 * pace) * (0.35 + 0.8 * a), lerpf(0.15, 0.34, pace) * (0.7 + 0.6 * b), 0.4 + 0.5 * pace)


## Water thrown up all round `at`, `strength` 0 to 1.
func burst(at: Vector3, going: Vector2, strength: float) -> void:
	for i in int(lerpf(20.0, 110.0, strength)):
		var a := _scatter(0.618034)
		var b := _scatter(0.754878)
		var way := Vector2.from_angle(TAU * a)
		_throw(at + Vector3(way.x, 0.0, way.y) * 0.5,
			Vector3(way.x, 0.0, way.y) * (0.8 + 2.4 * strength) * (0.4 + b) + Vector3(going.x, 0.0, going.y) * 0.45
			+ Vector3.UP * (1.0 + 3.2 * strength) * (0.3 + 0.8 * b), lerpf(0.2, 0.55, strength) * (0.6 + 0.6 * a), 0.6 + 0.6 * strength)


func _scatter(ratio: float) -> float:
	return fposmod((_next + 1) * ratio + _clock * 0.37, 1.0)


func _throw(at: Vector3, velocity: Vector3, size: float, life: float) -> void:
	multimesh.set_instance_transform(_next, Transform3D(Basis(Vector3.RIGHT * size, Vector3.UP * life, Vector3.BACK), at))
	multimesh.set_instance_custom_data(_next, Color(velocity.x, velocity.y, velocity.z, _clock))
	_next = (_next + 1) % COUNT
	multimesh.visible_instance_count = mini(COUNT, multimesh.visible_instance_count + 1)
	custom_aabb = AABB(at - Vector3(20.0, 4.0, 20.0), Vector3(40.0, 12.0, 40.0))
	_until = _clock + LONGEST_S
	set_process(true)

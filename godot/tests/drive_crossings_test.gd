# SPDX-License-Identifier: GPL-3.0-or-later

## The driven car's kerbs, paint and manhole covers: each axle knocks once on a kerb, never on a slope, each wheel
## ticks on a lane line and each axle once a metre on a zebra.
extends SceneTree

const Crossings := preload("res://scripts/tools/drive_crossings.gd")

class City extends RefCounted:
	var busy := false
	var asked := 0
	func get_road_paint(_at: Vector2, _radius: float) -> Variant:
		asked += 1
		return false if busy else {"zebra_m": 4.0,
			"lines": PackedVector2Array([Vector2(3, -100), Vector2(3, 100)]),
			"zebras": PackedVector2Array([Vector2(-5, -40), Vector2(5, -40)])}
	func get_manholes(_at: Vector2, _radius: float) -> PackedVector2Array: return PackedVector2Array([Vector2(20, -10)])

var _failed := false


func expect(ok: bool, what: String) -> void:
	if not ok:
		_failed = true
		push_error("FAILED: " + what)


# Drives from `from` by `way` in 60ths of a second; counts [kerbs, paint, covers].
func _drive(city: City, from: Vector2, way: Vector2, mps: float, height: Callable, slope := 0.0) -> Array:
	var crossings := Crossings.new()
	var counts := [0, 0, 0]
	crossings.kerb.connect(func(pace: float) -> void:
		expect(absf(pace - mps) < 0.1, "the kerb knows the pace")
		counts[0] += 1)
	crossings.paint.connect(func(_pace: float) -> void: counts[1] += 1)
	crossings.cover.connect(func(_pace: float) -> void: counts[2] += 1)
	var ahead := way.normalized()
	var right := Vector2(-ahead.y, ahead.x)
	var steps := int(way.length() / mps * 60.0)
	for i in steps + 1:
		var at := from + ahead * mps / 60.0 * i
		var wheels := PackedVector3Array()
		for off: Vector2 in [Vector2(1.3, -0.8), Vector2(1.3, 0.8), Vector2(-1.3, -0.8), Vector2(-1.3, 0.8)]:
			var p := at + ahead * off.x + right * off.y
			wheels.append(Vector3(p.x, height.call(p), p.y))
		crossings.roll(1.0 / 60.0, city, wheels, ahead, slope)
	return counts


func _init() -> void:
	var city := City.new()
	var flat := func(_p: Vector2) -> float: return 0.0
	var step := func(p: Vector2) -> float: return 0.12 if p.y < -10.0 else 0.0
	for mps in [3.0, 14.0, 40.0]:
		expect(_drive(city, Vector2.ZERO, Vector2(0, -20), mps, step)[0] == 2, "each axle knocks once at %.0f m/s" % mps)
	expect(_drive(city, Vector2.ZERO, Vector2(0, -20), 30.0, func(p: Vector2) -> float: return -p.y * 0.15, 0.15)[0] == 0, "a slope is no kerb")
	expect(_drive(city, Vector2.ZERO, Vector2(0, -20), 14.0, func(p: Vector2) -> float: return 0.9 if p.y < -10.0 else 0.0)[0] == 0, "nor is a wall")
	expect(_drive(city, Vector2(0, 0), Vector2(6, -20), 14.0, flat)[1] == 4, "each wheel ticks on a lane line")
	expect(_drive(city, Vector2(1, 0), Vector2(0, -20), 14.0, flat)[1] == 0, "beside a line is quiet")
	expect(_drive(city, Vector2(0, -30), Vector2(0, -20), 11.0, flat)[1] == 10, "an axle ticks at both edges of a zebra and each metre")
	for mps in [3.0, 40.0]:
		expect(_drive(city, Vector2(19.2, 0), Vector2(0, -20), mps, flat)[2] == 2, "both wheels of a side come onto a cover once")
	expect(_drive(city, Vector2(20, 0), Vector2(0, -20), 14.0, flat)[2] == 0, "a cover between the wheels is quiet")
	city.busy = true
	city.asked = 0
	expect(_drive(city, Vector2.ZERO, Vector2(6, -20), 14.0, flat)[1] == 0 and city.asked > 10, "a busy city is asked again")
	print("drive_crossings_test: ", "FAIL" if _failed else "OK")
	quit(1 if _failed else 0)

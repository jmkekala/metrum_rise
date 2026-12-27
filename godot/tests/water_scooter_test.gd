# SPDX-License-Identifier: GPL-3.0-or-later

## The water scooter: its top speed, that it steers by its jet, slides and comes back, lifts over waves
## and lands, stops at the shore, goes back off it, and has its rider swim after a fall and climb aboard.
extends SceneTree

const WaterScooter := preload("res://scripts/tools/water_scooter.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")
const WaterWaves := preload("res://scripts/renderers/water_waves.gd")
const STEP := 1.0 / 60.0

var _failed := 0


# A lake at 100 m, 6 m deep, whose bed rises to a shore `shore` metres north.
class Lake:
	extends Node
	var shore := 100000.0
	var wind := 0.0

	func _bed(at: Vector2) -> float:
		return minf(94.0 + maxf(0.0, -at.y - shore + 60.0) * 0.12, 104.0)

	func get_surface_below(at: Vector2, _from_y: float) -> float:
		return _bed(at)

	func get_world_surface_height(at: Vector2) -> float:
		return _bed(at)

	func get_camera_water_surface_at(at: Vector2) -> float:
		return 100.0 if _bed(at) < 100.0 else NAN

	func get_mist_map_generation() -> int:
		return 0

	func get_mist_map() -> Dictionary:
		return {}

	func get_terrain_world_size() -> Vector2:
		return Vector2(400000.0, 400000.0)

	func get_weather_wind() -> Vector4:
		return Vector4(Time.get_ticks_msec() * 0.0, wind, 0.0, 0.0)

	func get_weather_wind_direction() -> Vector2:
		return Vector2.RIGHT


class Open:
	extends DriveObstacles

	func follow(_at: Vector2, _velocity: Vector2, _near_ground := true) -> void:
		pass

	func hit(_at: Vector2, _radius: float, _y: float) -> Dictionary:
		return {}


func _init() -> void:
	_run.call_deferred()


func _run() -> void:
	var lake := Lake.new()
	root.add_child(lake)
	var scooter := WaterScooter.new(lake, Open.new())
	root.add_child(scooter)
	var figure := WalkerFigure.new("man")
	root.add_child(figure)

	scooter.begin(Vector3(0.0, 100.0, 0.0), 0.0)
	var quick := 0.0
	for i in 900:
		scooter.advance(STEP, 1.0, 0.0)
		if quick == 0.0 and scooter.speed > 14.0:
			quick = i * STEP
	_expect(scooter.speed > 22.0 and scooter.speed <= WaterScooter.TOP_MPS + 0.01, "its top speed: %.1f" % scooter.speed)
	_expect(quick > 1.5 and quick < 4.0, "50 km/h in %.1f s" % quick)
	_expect(scooter.planing > 0.95 and scooter.at.y > 100.1, "it planes: %.2f" % scooter.at.y)
	_expect(not scooter.is_airborne(), "calm water holds it")

	var from := scooter.heading
	for i in 60:
		scooter.advance(STEP, 1.0, 1.0)
	var turned := angle_difference(from, scooter.heading)
	_expect(turned > 0.4, "it turns left under power: %.2f" % turned)
	_expect(scooter.slide > 0.08, "and slides wide: %.2f" % scooter.slide)
	_expect(scooter.lean() > 0.15, "leaning into it: %.2f" % scooter.lean())
	for i in 90:
		scooter.advance(STEP, 1.0, 0.0)
	_expect(absf(scooter.slide) < 0.06, "the slide ends: %.2f" % scooter.slide)
	for i in 30:
		scooter.advance(STEP, 0.0, 0.0)
	from = scooter.heading
	for i in 60:
		scooter.advance(STEP, 0.0, 1.0)
	_expect(angle_difference(from, scooter.heading) < turned * 0.5, "off the throttle it hardly steers: %.2f"
		% angle_difference(from, scooter.heading))
	var ran := 0.0
	while scooter.speed > 2.0 and ran < 30.0:
		scooter.advance(STEP, -1.0, 0.0)
		ran += STEP
	_expect(ran < 5.0, "the bucket stops it: %.1f s" % ran)
	for i in 240:
		scooter.advance(STEP, -1.0, 0.0)
	_expect(scooter.speed < -1.5, "then it goes back: %.1f" % scooter.speed)

	# Waves of a stiff breeze.
	var waves := WaterWaves.new()
	waves._candidates.append(WaterWaves._tile_candidates(0))
	waves._candidates.append(WaterWaves._tile_candidates(1))
	WaterWaves.drawn_waves = waves._wave_weights(Vector2.RIGHT)
	waves.free()
	lake.wind = 2.5
	scooter.begin(Vector3(0.0, 100.0, 0.0), 1.2)
	var landings := [0]
	scooter.landed.connect(func(_mps: float) -> void: landings[0] += 1)
	var top := 0.0
	var low := 1000.0
	var steepest := 0.0
	for i in 1800:
		scooter.advance(STEP, 1.0, 0.0)
		scooter.seat(figure)
		top = maxf(top, scooter.at.y)
		low = minf(low, scooter.at.y)
		steepest = maxf(steepest, absf(scooter._pitch))
	print("waves: %.2f to %.2f m, %d landings, pitch %.2f" % [low - 100.0, top - 100.0, landings[0], steepest])
	_expect(landings[0] > 2 and landings[0] < 60, "it hops over waves: %d" % landings[0])
	_expect(top < 101.6 and low > 99.5 and steepest < 0.5, "and keeps its bow up")
	lake.wind = 0.0

	# The shore, slowly and at full speed.
	for power: float in [0.35, 1.0]:
		lake.shore = 200.0
		scooter.begin(Vector3(0.0, 100.0, 0.0), 0.0)
		for i in 3000:
			scooter.advance(STEP, power, 0.0)
			scooter.seat(figure)
			# Thrown off at full speed, they swim back.
			if scooter.has_swimmer():
				scooter.park()
				scooter.begin(scooter.at, scooter.heading)
				scooter.climb_aboard(figure)
		_expect(absf(scooter.speed) < 0.6 and is_finite(lake.get_camera_water_surface_at(Vector2(scooter.at.x, scooter.at.z))),
			"it runs aground in the shallows: %.2f m/s at %.1f" % [scooter.speed, scooter.at.z])
		_expect(not scooter.is_down(), "with the rider aboard")
		var stuck := scooter.at.z
		for i in 300:
			scooter.advance(STEP, -1.0, 0.0)
		_expect(scooter.at.z > stuck + 3.0, "and comes off it backwards: %.1f m" % (scooter.at.z - stuck))
	lake.shore = 100000.0

	scooter.begin(Vector3(0.0, 100.0, 0.0), 0.0)
	for i in 300:
		scooter.advance(STEP, 1.0, 0.0)
	scooter.throw_off(15.0, Vector2(0.0, -1.0))
	var down := 0.0
	var before := Vector3.INF
	var jumped := 0.0
	while not scooter.has_swimmer() and down < 20.0:
		scooter.advance(STEP, 1.0, 1.0)
		scooter.seat(figure)
		var hips := figure.global_position
		if before.is_finite():
			jumped = maxf(jumped, hips.distance_to(before))
		before = hips
		down += STEP
	_expect(down > 1.0 and down < 3.0, "the rider swims after %.1f s" % down)
	_expect(before.distance_to(scooter.swimmer() - Vector3(0.0, WalkerFigure.AFLOAT_M, 0.0)) < 0.05, "where the player takes over")
	scooter.park()
	scooter.begin(scooter.at, scooter.heading)
	scooter.climb_aboard(figure)
	down = 0.0
	while scooter.is_down() and down < 20.0:
		scooter.advance(STEP, 1.0, 1.0)
		scooter.seat(figure)
		jumped = maxf(jumped, figure.global_position.distance_to(before))
		before = figure.global_position
		down += STEP
	_expect(down < 2.0, "and climbs aboard in %.1f s" % down)
	_expect(jumped < 0.6, "without a jump: %.2f m" % jumped)
	scooter.advance(STEP, 0.0, 0.0)
	scooter.seat(figure)
	for side in 2:
		var grip: Vector3 = scooter._root.global_transform * scooter._steer.transform * scooter._grips[side]
		var hand := figure.global_transform * figure.grip(side == 1)
		_expect(hand.distance_to(grip) < 0.13, "a hand on its grip: %.2f" % hand.distance_to(grip))
	print("OK" if _failed == 0 else "%d failed" % _failed)
	quit(_failed)


func _expect(is_so: bool, what: String) -> void:
	if not is_so:
		_failed += 1
		push_error(what)
		print("FAIL ", what)

# SPDX-License-Identifier: GPL-3.0-or-later

## Cars the player runs into (docs/vehicles.md "Cars give way to a knock"): how far they slide by weight, that the
## driver is held, honks and gets back to the lane, and that a parked one stays where it was pushed.
extends SceneTree

const CityCars := preload("res://scripts/tools/city_cars.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const STEP := 1.0 / 60.0
const CAR := Vector3(4.5, 1.8, 1.45)
const LORRY := Vector3(12.0, 2.5, 3.6)
const PLAYER_KG := 1500.0

var failures := 0


# One car that the simulation has at `place`, heading -Z.
class City extends Node:
	var place := Vector3.ZERO
	var asked := PackedInt64Array()
	var drawn := Vector3.ZERO
	func drawn_car_at(_at: Vector3) -> int: return 7
	func get_surface_below(_at: Vector2, _y: float) -> float: return 0.0
	func shove_cars(ids: PackedInt64Array, shoves: PackedFloat32Array, _player: Vector3) -> PackedFloat32Array:
		asked = ids
		drawn = place + (Vector3(shoves[0], shoves[1], shoves[2]) if not ids.is_empty() else Vector3.ZERO)
		return PackedFloat32Array([place.x, place.y, place.z, 0.0, -1.0]) if not ids.is_empty() else PackedFloat32Array()


class Open extends DriveObstacles:
	func hit(_at: Vector2, _radius: float, _y: float, _signs := true, _on_steps := false) -> Dictionary: return {}


class Parked extends Node:
	var at := Vector3.ZERO
	func place_of(_at: Vector3) -> Vector3: return Vector3.ZERO
	func shove(from: Vector3, to: Vector3, _yaw: float, _lean := Vector2.ZERO) -> bool:
		if from.distance_to(at) > 0.01: return false
		at = to
		return true


func _initialize() -> void:
	_run.call_deferred()


func _check(what: String, ok: bool) -> void:
	if not ok:
		failures += 1
		printerr("FAIL ", what)


func _shape(size: Vector3, kind: int) -> DriveObstacles.Shape:
	var shape := DriveObstacles.Shape.new()
	shape.is_car = true
	shape.size = size
	shape.kind = kind
	return shape


func _run() -> void:
	var city := City.new()
	var parked := Parked.new()
	root.add_child(city)
	root.add_child(parked)
	var cars := CityCars.new(city, Open.new())
	root.add_child(cars)
	cars.set_process(false)
	var honks := []
	cars.honked.connect(func(_at: Vector3, heavy: bool) -> void: honks.append(heavy))
	var slid := {}
	for size: Vector3 in [CAR, LORRY]:
		city.place = Vector3.ZERO
		cars.watch(Vector3(-4.0, 0.0, 3.0), Vector2(2.3, 0.9), parked)
		# From the left, behind its middle.
		var share := cars.knock(_shape(size, 0), Vector2(-size.y * 0.5, 1.5), Vector2(-1.0, 0.0), 8.0, PLAYER_KG)
		_check("the heavier keeps its speed", share > 0.85 if size == LORRY else share > 0.25 and share < 0.45)
		for i in 90:
			cars._process(STEP)
		var car: CityCars.Car = cars._cars[0]
		slid[size] = city.drawn.x
		_check("the nose comes round towards the knock", car.yaw > 0.02 if size == CAR else car.yaw >= 0.0)
		_check("the driver is held", cars.in_the_way().size() >= 6)
		# The player drives off, and so does the driver.
		cars.watch(Vector3(-60.0, 0.0, 0.0), Vector2(2.3, 0.9), parked)
		for i in 180:
			cars._process(STEP)
		_check("and let go", cars.in_the_way().is_empty())
		var most := 0.0
		for i in 600:
			var was := city.drawn
			city.place.z -= 8.0 * STEP
			cars._process(STEP)
			if i > 0: most = maxf(most, city.drawn.distance_to(was) / STEP)
		_check("back in the lane without a jump", cars._cars.is_empty() and city.asked.is_empty() and most < 12.0)
	_check("a car slides about a metre or two, %s, and a lorry hardly" % slid, slid[CAR] > 0.6 and slid[CAR] < 3.0 and slid[LORRY] < 0.15)
	_check("each honks once", honks == [false, true])

	for i in 5:
		var shape := _shape(CAR, -1)
		shape.place = parked.at
		shape.centre = Vector2(parked.at.x, parked.at.z)
		cars.knock(shape, shape.centre + Vector2(-0.9, 0.0), Vector2(-1.0, 0.0), 8.0, PLAYER_KG)
		for frame in 120:
			cars._process(STEP)
	_check("a parked car is pushed, but not away, %s" % parked.at, parked.at.x > 0.6 and parked.at.x <= CityCars.PARKED_M + 0.01)
	_check("and nobody honks", honks.size() == 2 and cars._cars.is_empty())
	# The same knock at the middle, near an end and from behind: how far, how much it turned and leaned.
	var moved := []
	for blow: Array in [[Vector2(-0.9, 0.0), Vector2(-1.0, 0.0)], [Vector2(-0.9, 1.9), Vector2(-1.0, 0.0)], [Vector2(0.0, 2.25), Vector2(0.0, 1.0)]]:
		cars.forget()
		city.place = Vector3.ZERO
		cars.watch(Vector3(-9.0, 0.0, 9.0), Vector2(2.3, 0.9), parked)
		cars.knock(_shape(CAR, 0), blow[0], blow[1], 8.0, PLAYER_KG)
		var car: CityCars.Car = cars._cars[0]
		var leaned := 0.0
		for i in 150:
			cars._process(STEP)
			leaned = maxf(leaned, car.lean.length())
		moved.append([car.at.length(), absf(car.yaw), leaned, car.lean.length()])
	_check("at the middle it slides straight, %s" % [moved], moved[0][1] < 0.02 and moved[0][0] > 0.8)
	_check("near an end it turns and slides less", moved[1][1] > 0.25 and moved[1][0] < moved[0][0])
	_check("from behind it rolls on further", moved[2][0] > moved[0][0] and moved[2][1] < 0.02)
	_check("it leans on its springs and settles", moved.all(func(m: Array) -> bool: return m[2] > 0.015 and m[2] <= CityCars.MOST_LEAN + 0.001 and m[3] < 0.005))
	print("moved ", moved)
	print("city_cars_test: ", "OK" if failures == 0 else "%d failures" % failures)
	quit(mini(failures, 1))

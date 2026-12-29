# SPDX-License-Identifier: GPL-3.0-or-later

## The back seat of the driven car (docs/vehicles.md "Getting in"): a passenger walks round to a back
## door, gets in by it and out again, never through the car, and the doors shut behind them.
extends SceneTree

const DriveTaxi := preload("res://scripts/tools/drive_taxi.gd")
const TaxiSeat := preload("res://scripts/tools/taxi_seat.gd")
const GarbageRound := preload("res://scripts/tools/garbage_round.gd")
const HINGES := Vector4(-0.873, 0.173, 0.873, 0.173)
# A lorry's cab has only its right door for a passenger.
const CAB := Vector4(0.0, 0.0, 1.14, -3.6)
const STEP := 1.0 / 60.0

var failures := 0


class City extends Node:
	func get_walked_surface(at: Vector2, from_y: float) -> Vector2: return Vector2(get_surface_below(at, from_y), 0.0)
	func get_surface_below(_at: Vector2, _from_y: float) -> float: return 0.0
	func get_delivery_places(_near: Vector3, _radius: float, _most: int) -> Variant: return []
	func set_taxi_riders(_ids: PackedInt64Array) -> Variant: return PackedInt64Array()


func _initialize() -> void:
	call_deferred("_run")


func expect(value: bool, message: String) -> void:
	if not value:
		failures += 1
		push_error("taxi_seat_test: " + message)


func _run() -> void:
	var car := Transform3D(Basis(Vector3.UP, 0.7), Vector3(40.0, 0.0, -20.0))
	for from: Vector3 in [Vector3(3.0, 0.0, -2.0), Vector3(-3.0, 0.0, 1.0), Vector3(0.2, 0.0, -4.5), Vector3(-0.3, 0.0, 5.0)]:
		_test_ride(car, from, HINGES, Vector2(0.95, 2.25))
		_test_ride(car, from * Vector3(1.0, 1.0, 1.2), CAB, Vector2(1.17, 3.95))
	_test_driven_off(car)
	_test_had_enough(car)
	_test_helper_in_the_seat(car)
	print("taxi_seat_test: %s" % ("PASS" if failures == 0 else "FAIL"))
	quit(mini(failures, 1))


func _taxi(car: Transform3D, from: Vector3, hinges := HINGES) -> DriveTaxi:
	var taxi := DriveTaxi.new()
	taxi.simulation_node = City.new()
	taxi.add_child(taxi.simulation_node)
	root.add_child(taxi)
	taxi.set_process(false)
	taxi.change_car(hinges)
	taxi.seat.frame = car
	taxi._car = car.origin
	var row := PackedFloat32Array()
	row.resize(20)
	taxi.rider = taxi._make_person({"id": 7, "type": 0, "way": PackedVector3Array([car * Vector3(9.0, 0.0, 9.0)]),
		"stop": car.origin, "place": "", "home": ""}, row, car * from)
	return taxi


func _test_ride(car: Transform3D, from: Vector3, hinges: Vector4, half: Vector2) -> void:
	var taxi := _taxi(car, from, hinges)
	var person: DriveTaxi.Person = taxi.rider
	var seat: TaxiSeat = taxi.seat
	seat.take(person)
	var clear := true
	var took := 0.0
	while seat.phase != TaxiSeat.Phase.SEATED and took < 16.0:
		var to := seat.next_point()
		if seat.phase == TaxiSeat.Phase.COMING and to != Vector3.INF:
			taxi._walk(person, to, DriveTaxi.BOARD_MPS * STEP)
			var at := car.affine_inverse() * person.at
			clear = clear and not (absf(at.x) < half.x and absf(at.z) < half.y)
		seat.advance(STEP, false)
		took += STEP
	expect(clear, "nobody walks through the car from %s" % from)
	expect(took > 2.0 and took < (7.5 if hinges == HINGES else 13.0), "they are in within reason from %s (%.1f s)" % [from, took])
	if hinges == CAB:
		expect(seat._side == 1, "a lorry's passenger gets in on the right")
	elif absf(from.x) > 1.0:
		expect((seat._side > 0) == (from.x > 0.0), "by the door on their side")
	for i in 60:
		seat.advance(STEP, true)
	expect(seat.open == Vector2.ZERO, "the door is shut on the way")
	seat.draw(car)
	expect(car.affine_inverse() * person.figure.global_position != from and person.figure.visible, "they are seen in the seat")
	seat.leave()
	expect(taxi.holds_still(), "the car waits for them to get out")
	for i in 60:
		seat.advance(STEP, true)
	expect(seat.is_inside() and seat.open == Vector2.ZERO, "nobody gets out of a moving car")
	var out := false
	for i in 300:
		if seat.advance(STEP, false):
			out = true
			seat.clear()
	expect(out, "they get out once it stands")
	expect(seat.open == Vector2.ZERO, "and the door shuts behind them")
	var away := car.affine_inverse() * person.at
	expect(absf(away.x) > 1.0 and absf(away.x) < half.x + 0.6, "beside the car (%s)" % away)
	taxi.rider = null
	taxi.queue_free()


# The car drives on before they reach it.
func _test_driven_off(car: Transform3D) -> void:
	var taxi := _taxi(car, Vector3(4.0, 0.0, 0.0))
	taxi.state = DriveTaxi.State.BOARDING
	taxi.seat.take(taxi.rider)
	taxi._car = car.origin + Vector3(60.0, 0.0, 0.0)
	taxi._hud = DriveTaxi.TaxiHud.new()
	taxi.add_child(taxi._hud)
	taxi._seat_rider(STEP)
	expect(taxi.rider == null and taxi.seat.who == null and taxi._leaving.size() == 1, "whoever is left behind walks off")
	expect(taxi.state == DriveTaxi.State.LOOKING, "and the taxi is free again")
	taxi.queue_free()


# Crashes end the job at speed; the passenger gets out only where the car has come to a stand.
func _test_had_enough(car: Transform3D) -> void:
	var taxi := _taxi(car, Vector3(3.0, 0.0, -2.0))
	var person: DriveTaxi.Person = taxi.rider
	taxi._hud = DriveTaxi.TaxiHud.new()
	taxi.add_child(taxi._hud)
	taxi.seat.take(person)
	taxi.seat.phase = TaxiSeat.Phase.SEATED
	taxi.seat._share = 1.0
	taxi.state = DriveTaxi.State.RIDING
	taxi._speed = 15.0
	taxi._give_job_up()
	expect(taxi.state == DriveTaxi.State.LOOKING and taxi.rider == null, "the job is over at once")
	expect(taxi.holds_still(), "the car brakes to let them out")
	for i in 60:
		taxi._move_seat(STEP)
	expect(taxi.seat.who == person and taxi._leaving.is_empty(), "they stay in while it moves")
	taxi._speed = 0.0
	taxi._car = car.origin + Vector3(20.0, 0.0, 0.0)
	for i in 300:
		if taxi.seat.who != null:
			taxi._move_seat(STEP)
	expect(taxi.seat.who == null and taxi._leaving == [person], "and get out when it stands")
	expect(person.stop.distance_to(taxi._car) < 6.0, "beside where it stopped")
	taxi.queue_free()


# Another car is taken while a garbage truck's helper sits in the cab: no passenger, and nobody walks off.
func _test_helper_in_the_seat(car: Transform3D) -> void:
	var taxi := _taxi(car, Vector3(3.0, 0.0, -2.0), CAB)
	taxi.seat.seat(GarbageRound.Helper.new())
	taxi.change_car(HINGES)
	expect(taxi.seat.who == null and taxi._leaving.is_empty(), "the helper is out of the seat")
	expect(taxi.seat.hinges == HINGES, "and the new car has its own doors")
	taxi.queue_free()

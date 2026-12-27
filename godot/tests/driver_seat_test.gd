# SPDX-License-Identifier: GPL-3.0-or-later

## The player's way in and out of each kind of vehicle (docs/vehicles.md "Getting in"): round it to the door
## and never through it, into the seat, and out to where they stood; the door shuts behind them.
extends SceneTree

const DriverSeat := preload("res://scripts/tools/driver_seat.gd")
const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")
const STEP := 1.0 / 60.0

var failures := 0


func _initialize() -> void:
	call_deferred("_run")


func expect(value: bool, message: String) -> void:
	if not value:
		failures += 1
		push_error("driver_seat_test: " + message)


func _run() -> void:
	var figure := WalkerFigure.new("woman")
	root.add_child(figure)
	var kinds := {"car": [DriverSeat.CAR, Vector2(1.8, 4.5)], "van": [DriverSeat.VAN, Vector2(2.0, 5.9)],
		"sweeper": [DriverSeat.SWEEPER, Vector2(1.4, 5.0)], "lorry": [DriverSeat.LORRY, Vector2(2.4, 8.9)],
		"helicopter": [DriverSeat.HELICOPTER, Vector2(2.2, 4.4)], "plain": [DriverSeat.PLAIN, Vector2(1.9, 5.0)]}
	for name: String in kinds:
		var size: Vector2 = kinds[name][1]
		for from: Vector2 in [Vector2(-1.0, -0.5), Vector2(1.0, 0.0), Vector2(1.0, 0.8), Vector2(0.0, -1.0), Vector2(0.0, 1.0), Vector2(-1.0, 0.9)]:
			_test_way(figure, name, kinds[name][0], size, from * (size * 0.5 + Vector2(0.6, 0.6)))
	_test_called_off(figure)
	_test_held_off(figure)
	print("driver_seat_test: %s" % ("PASS" if failures == 0 else "FAIL"))
	quit(mini(failures, 1))


func _test_way(figure: WalkerFigure, name: String, kind: Dictionary, size: Vector2, from: Vector2) -> void:
	var vehicle := Transform3D(Basis(Vector3.UP, 0.7), Vector3(40.0, 2.0, -20.0))
	var what := "%s from %s" % [name, from]
	var seat := DriverSeat.new()
	seat.use(kind, vehicle, size)
	var at := vehicle * Vector3(from.x, 0.0, from.y)
	seat.come(at)
	var took := 0.0
	var is_clear := true
	var is_in := false
	while not is_in and took < 14.0:
		if not seat.holds_figure():
			var way := seat.way(at)
			at += Vector3(way.x, 0.0, way.y) * 1.8 * STEP
			figure.global_transform = Transform3D(Basis(Vector3.UP, 0.3), at)
			var here := vehicle.affine_inverse() * at
			is_clear = is_clear and not (absf(here.x) < size.x * 0.5 + 0.1 and absf(here.z) < size.y * 0.5 + 0.1)
		var before := figure.global_position
		var held := seat.holds_figure()
		is_in = seat.advance(STEP, at, figure)
		seat.draw(figure)
		if held and seat.holds_figure():
			expect(before.distance_to(figure.global_position) < 0.12, what + ": they jump")
		took += STEP
	expect(is_in and took < 13.0, "%s: in after %.1f s" % [what, took])
	expect(is_clear, what + ": never through it")
	for i in 60:
		seat.advance(STEP, at, figure)
	expect(seat.open == 0.0 and not seat.is_busy(), what + ": the door shuts")
	at = seat.beside()
	seat.leave(at)
	var is_out := false
	took = 0.0
	while not is_out and took < 5.0:
		is_out = seat.advance(STEP, at, figure)
		seat.draw(figure)
		took += STEP
	expect(is_out and took < 3.0, "%s: out after %.1f s" % [what, took])


func _test_called_off(figure: WalkerFigure) -> void:
	var seat := DriverSeat.new()
	seat.use(DriverSeat.CAR, Transform3D.IDENTITY, Vector2(1.8, 4.5))
	seat.come(Vector3(-1.5, 0.0, 0.4))
	for i in 10:
		seat.advance(STEP, Vector3(-1.5, 0.0, 0.4), figure)
	expect(seat.open > 0.2, "it opens as they come near")
	seat.cancel()
	for i in 60:
		seat.advance(STEP, Vector3(-1.5, 0.0, 0.4), figure)
	expect(seat.open == 0.0 and not seat.is_busy(), "it shuts when they change their mind")


# The vehicle's side may hold them off a little short of where the way ends.
func _test_held_off(figure: WalkerFigure) -> void:
	var seat := DriverSeat.new()
	seat.use(DriverSeat.SWEEPER, Transform3D.IDENTITY, Vector2(1.4, 5.0))
	var at := seat.beside() + Vector3(-0.2, 0.0, 0.2)
	seat.come(at)
	for i in 90:
		seat.way(at)
		seat.advance(STEP, at, figure)
	expect(seat.holds_figure(), "held off by its side, they get in from there")

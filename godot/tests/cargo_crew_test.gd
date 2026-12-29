# SPDX-License-Identifier: GPL-3.0-or-later

## Loading a lorry (docs/vehicles.md "Loading goods"): the cage comes in by the back, nobody walks
## through the lorry, it stands still while the lift is in use, and a lorry that leaves early is waited for.
extends SceneTree

const CargoCrew := preload("res://scripts/tools/cargo_crew.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const DriveTaxi := preload("res://scripts/tools/drive_taxi.gd")
const STEP := 1.0 / 60.0

var failures := 0


class City extends Node:
	func get_walked_surface(at: Vector2, from_y: float) -> Vector2: return Vector2(get_surface_below(at, from_y), 0.0)
	func get_surface_below(_at: Vector2, _from_y: float) -> float: return 0.0
	func get_camera_water_surface_at(_at: Vector2) -> float: return -INF
	func set_taxi_riders(_ids: PackedInt64Array) -> Variant: return PackedInt64Array()


class Clear extends DriveObstacles:
	var wall_from_z := INF
	func read_round(_at: Vector2, _reach: float) -> bool: return true
	func roof_below(_from: Vector3) -> float: return -INF
	func hit(at: Vector2, _radius: float, _y: float, _signs := true, _on_steps := false) -> Dictionary:
		if at.y < wall_from_z:
			return {}
		return {"shape": {"is_car": false}, "normal": Vector2.UP, "depth": 0.1}


func _initialize() -> void:
	call_deferred("_run")


func expect(value: bool, message: String) -> void:
	if not value:
		failures += 1
		push_error("cargo_crew_test: " + message)


func _run() -> void:
	for kerb: Vector3 in [Vector3(3.2, 0.0, -2.0), Vector3(-3.4, 0.0, 1.0), Vector3(3.5, 0.0, 9.0)]:
		_test_load(kerb)
	_test_wall()
	_test_job()
	print("cargo_crew_test: %s" % ("PASS" if failures == 0 else "FAIL"))
	quit(mini(failures, 1))


func _crew(kerb: Vector3, wall := INF) -> CargoCrew:
	var city := City.new()
	var obstacles := Clear.new()
	obstacles.wall_from_z = wall
	var crew := CargoCrew.new(city, obstacles, PackedVector3Array([kerb, kerb + Vector3(8.0 * signf(kerb.x), 0.0, 0.0)]))
	crew.add_child(city)
	root.add_child(crew)
	return crew


func _test_load(kerb: Vector3) -> void:
	var crew := _crew(kerb)
	crew.load_up()
	var took := 0.0
	var clear := true
	var held := true
	var most := 0.0
	var was := crew.position_now()
	while not crew.is_loaded() and took < 60.0:
		crew.advance(STEP)
		took += STEP
		var at := crew.position_now()
		most = maxf(most, at.distance_to(was))
		was = at
		if absf(at.x) < 1.25 and absf(at.z) < 3.95:
			clear = clear and at.y > 1.2 and crew.shutter >= 1.0
		if at.y > 0.2:
			held = held and crew.holds_lorry()
	expect(crew.is_loaded(), "the goods are in from %s" % kerb)
	expect(clear, "only through the open shutter, on the floor, from %s" % kerb)
	expect(held, "the lorry is held while the lift is up")
	expect(most < 0.08, "nobody jumps (%.2f m in a frame)" % most)
	expect(took < 30.0, "within reason from %s (%.1f s)" % [kerb, took])
	print("loaded from %s in %.1f s" % [kerb, took])
	for i in 60 * 30:
		if not crew.is_done():
			crew.advance(STEP)
	expect(crew.is_done() and crew.shutter == 0.0, "then the lorry is shut and they are home")
	crew.queue_free()


func _test_wall() -> void:
	var crew := _crew(Vector3(3.2, 0.0, -2.0), 5.0)
	crew.load_up()
	for i in 120:
		crew.advance(STEP)
	expect(crew.no_way and crew.no_room and crew.shutter == 0.0, "no lift comes down onto a wall")
	crew.queue_free()


# The lorry drives off while they come, returns, and is loaded; then the ride counts.
func _test_job() -> void:
	var taxi := DriveTaxi.new()
	taxi.simulation_node = City.new()
	taxi.add_child(taxi.simulation_node)
	taxi.obstacles = Clear.new()
	root.add_child(taxi)
	taxi.set_process(false)
	taxi._hud = DriveTaxi.TaxiHud.new()
	taxi.add_child(taxi._hud)
	taxi.has_shutter = true
	taxi._job = {"kind": "goods", "title": "Works", "place": "Shop", "fare": 5,
		"home": PackedVector3Array([Vector3(3.2, 0.0, 0.0), Vector3(12.0, 0.0, 0.0)]),
		"to": {"id": 3, "stop": Vector3(300.0, 0.0, 0.0), "way": PackedVector3Array([Vector3(303.0, 0.0, 0.0)])}}
	taxi.state = DriveTaxi.State.FETCHING
	taxi._put_out_loader()
	taxi._load_up()
	expect(taxi.state == DriveTaxi.State.BOARDING, "stopping begins the loading")
	for i in 60:
		taxi._move_loader(STEP)
		taxi._board(STEP)
	taxi._car = Vector3(0.0, 0.0, -30.0)
	taxi._board(STEP)
	expect(taxi.state == DriveTaxi.State.FETCHING, "a lorry that leaves is waited for")
	taxi._car = Vector3.ZERO
	taxi._load_up()
	var took := 0.0
	var was_held := false
	while taxi.state == DriveTaxi.State.BOARDING and took < 60.0:
		taxi._move_loader(STEP)
		taxi._board(STEP)
		was_held = was_held or taxi.holds_still()
		took += STEP
	expect(was_held, "the lorry stands while it is loaded")
	expect(taxi.state == DriveTaxi.State.RIDING and not taxi.holds_still(), "and then it is off")
	taxi.queue_free()

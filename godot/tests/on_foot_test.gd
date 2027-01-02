# SPDX-License-Identifier: GPL-3.0-or-later

## Walking on a made-up ground (docs/vehicles.md "On foot"): the stick and the camera, the pace of
## the legs, steps and walls, water, falls, and getting out of the car and in again.
extends SceneTree

const DriveMode := preload("res://scripts/tools/drive_mode.gd")
const WalkerBody := preload("res://scripts/tools/walker_body.gd")
const STEP := 1.0 / 60.0

var failures := 0


class Ground extends Node:
	# A city without streets.
	func get_edge_geometry_3d(_edge: int) -> PackedVector3Array: return PackedVector3Array()
	func get_streets_near(_at: Vector3, _radius: float) -> Variant:
		return {"ids": PackedInt32Array(), "counts": PackedInt32Array(), "points": PackedVector3Array(), "widths": PackedVector3Array()}
	func get_paved_lot(points: PackedVector2Array, _beside: float) -> PackedVector2Array:
		var none := PackedVector2Array()
		none.resize(points.size())
		none.fill(Vector2(NAN, 0.0))
		return none
	var top := func(_at: Vector2) -> float: return 0.0
	var water := func(_at: Vector2) -> float: return NAN
	# Rock on both sides of a tunnel this wide along z; none while infinite.
	var bore := INF
	func get_world_surface_height(at: Vector2) -> float: return top.call(at)
	# The steps before a door at a place, metres over the ground.
	var steps := func(_at: Vector2) -> float: return 0.0
	func get_walked_surface(at: Vector2, from_y: float) -> Vector2:
		return Vector2(get_surface_below(at, from_y) + steps.call(at), steps.call(at))
	func get_surface_below(at: Vector2, from_y: float) -> float:
		if top.call(at) <= from_y: return top.call(at)
		return 0.0 if absf(at.x) < bore * 0.5 else NAN
	func get_beds_under(_at: Vector2, _along: Vector2, _half: Vector2) -> Vector2: return Vector2.ZERO
	func get_camera_water_surface_at(at: Vector2) -> float: return water.call(at)
	func get_terrain_world_size() -> Vector2: return Vector2(400.0, 400.0)
	# No map of the lakes.
	func get_weather_wind_direction() -> Vector2: return Vector2.RIGHT
	func get_weather_wind() -> Vector4: return Vector4(0.0, 0.3, 0.0, 0.0)
	func get_mist_map_generation() -> int: return -1
	func get_road_paint(_at: Vector2, _radius: float) -> Variant: return false
	func get_manholes(_at: Vector2, _radius: float) -> PackedVector2Array: return PackedVector2Array()
	# Where the player's car is for the traffic, and who waits behind it.
	var met := []
	var held := PackedFloat32Array()
	func set_player_vehicle(at: Vector3, yaw: float, long: float, wide: float, mps: float, siren: bool) -> void:
		met = [at, yaw, long, wide, mps, siren]
	func clear_player_vehicle() -> void: met = []
	var scene := PackedFloat32Array()
	func set_player_scene(rows: PackedFloat32Array) -> void: scene = rows
	func set_player_collects_garbage(_collects: bool) -> bool: return true
	func get_driver_held_up() -> Variant: return held
	func get_vehicle_catalogue() -> Dictionary: return {"revision": 1, "looks": []}
	func get_hovered_edge(_x: float, _z: float) -> int: return 0
	func pick_building_at(_x: float, _z: float) -> Variant: return null


class Manager extends Node:
	const WORLD_CAMERA_MAX_DISTANCE_M := 40000.0
	var building_inspector: Node
	var agent_inspector: Node
	var undo_notice: Node
	func _cancel_active_tool() -> void: pass
	func _configure_world_camera_policy() -> void: pass
	func is_world_ready() -> bool: return true


func _initialize() -> void:
	call_deferred("_run")


func expect(value: bool, message: String) -> void:
	if not value:
		failures += 1
		push_error(message)


func _walk(mode: Node3D, seconds: float, stick: Vector2, jog := false, look := Vector2.ZERO) -> void:
	for i in roundi(seconds / STEP):
		mode._foot.advance(STEP, stick, jog, look)


func _press(mode: Node3D, button: JoyButton) -> void:
	var event := InputEventJoypadButton.new()
	event.button_index = button
	event.pressed = true
	mode._driving_input(event)


func _begin(mode: Node3D, at := Vector3.ZERO, yaw := 0.0) -> WalkerBody:
	mode.start_on_foot(at, yaw)
	mode.set_process(false)
	return mode._foot.body


func _run() -> void:
	var ground := Ground.new()
	var manager := Manager.new()
	var camera := CameraNode.new()
	var mode := DriveMode.new()
	mode.simulation_node = ground
	mode.input_manager = manager
	for node in [ground, manager, camera]:
		root.add_child(node)
	camera.current = true
	manager.add_child(mode)
	await process_frame

	var body := _begin(mode)
	expect(mode.is_driving() and mode.by == DriveMode.By.FOOT, "a walk starts")
	_walk(mode, 3.0, Vector2(0.0, 1.0))
	expect(absf(body.at.x) < 0.01 and absf(-body.at.z / 3.0 - WalkerBody.WALK_MPS) < 0.2, "ahead is away from the camera %s" % body.at)
	# The legs keep the ground's time: a cycle a stride.
	for jog in [false, true]:
		_walk(mode, 1.0, Vector2(0.0, 1.0), jog)
		var from := body.at
		var cycles := 0.0
		var was := body.phase
		for i in 120:
			mode._foot.advance(STEP, Vector2(0.0, 1.0), jog)
			cycles += fposmod(body.phase - was, 1.0)
			was = body.phase
		var metres := body.at.distance_to(from)
		print("legs: %.2f m/s, %.2f cycles a second, running %.2f" % [metres / 2.0, cycles / 2.0, body.running])
		expect(absf(metres / cycles - body.stride_m()) < 0.05, "no foot slides")
		expect(absf(body.running - float(jog)) < 0.02, "only a jog runs")
	_walk(mode, 1.0, Vector2.ZERO)
	var rest := body.at
	_walk(mode, 1.0, Vector2.ZERO)
	expect(body.at.distance_to(rest) < 0.001 and body.reach < 0.02, "released, they stand")

	# The view turns by hand, and the stick follows it.
	body = _begin(mode)
	_walk(mode, 0.1, Vector2.ZERO, false, Vector2(1.0, 0.0))
	expect(mode._foot.view_yaw < 0.0 and mode._foot.view_yaw > -0.08, "a flick turns a little (%.3f)" % mode._foot.view_yaw)
	_walk(mode, 0.9, Vector2.ZERO, false, Vector2(1.0, 0.0))
	expect(mode._foot.view_yaw < -1.5, "the stick right looks right")
	_walk(mode, 0.5, Vector2.ZERO)
	mode._foot.view_yaw = -PI / 2.0
	_walk(mode, 1.0, Vector2(0.0, 1.0))
	expect(body.at.x > 1.4 and absf(body.at.z) < 0.05, "ahead is where the view points %s" % body.at)

	# Stairs are climbed, a bank too steep is not, and a drop is a fall.
	ground.top = func(at: Vector2) -> float: return clampf(ceilf((-at.y - 3.0) / 0.3) * 0.17, 0.0, 3.4)
	body = _begin(mode)
	_walk(mode, 12.0, Vector2(0.0, 1.0))
	expect(body.at.z < -10.0 and absf(body.at.y - 3.4) < 0.05, "stairs are climbed %s" % body.at)
	ground.top = func(at: Vector2) -> float: return 0.8 if at.y < -5.0 else 0.0
	body = _begin(mode)
	_walk(mode, 5.0, Vector2(0.0, 1.0))
	expect(body.at.z > -5.0 and body.at.y < 0.01, "a wall is not climbed %s" % body.at)
	ground.top = func(at: Vector2) -> float: return 0.0 if at.y > -5.0 else -4.0
	body = _begin(mode)
	_walk(mode, 3.2, Vector2(0.0, 1.0))
	expect(body.at.y < -0.05 and body.at.y > -4.0, "a drop takes its time (%.2f)" % body.at.y)
	_walk(mode, 2.0, Vector2(0.0, 1.0))
	expect(absf(body.at.y + 4.0) < 0.05, "they land (%.2f)" % body.at.y)

	# Shallow water is waded, and in deep water they swim, out and back.
	ground.top = func(at: Vector2) -> float: return minf(-(-at.y - 5.0) * 0.2, 0.0)
	ground.water = func(at: Vector2) -> float: return 0.0 if at.y < -5.0 else NAN
	body = _begin(mode)
	_walk(mode, 4.0, Vector2(0.0, 1.0))
	expect(body.afloat < 0.1, "the shore is waded (%.2f)" % body.afloat)
	_walk(mode, 12.0, Vector2(0.0, 1.0))
	expect(body.at.z < -14.0 and body.afloat > 0.99 and body.lying > 0.9, "farther out they swim %s" % body.at)
	expect(absf(body.at.y + WalkerBody.FLOAT_M) < 0.05, "at the surface (%.2f)" % body.at.y)
	var out: float = body.at.z
	_walk(mode, 2.0, Vector2(0.0, 1.0), true)
	expect((out - body.at.z) / 2.0 > WalkerBody.SWIM_MPS * 1.3, "faster when told (%.2f)" % ((out - body.at.z) / 2.0))
	_walk(mode, 3.0, Vector2.ZERO)
	expect(body.lying < 0.05, "and upright when they stop")
	body.at = Vector3(0.0, 0.0, -20.0)
	_walk(mode, 1.0, Vector2.ZERO)
	expect(body.at.y > -1.4 and body.at.y < -1.0, "they float (%.2f)" % body.at.y)
	_walk(mode, 25.0, Vector2(0.0, -1.0))
	expect(body.at.z > -5.0, "they swim ashore %s" % body.at)
	expect(body.afloat < 0.01, "and walk again")
	# A click on the lake meets its surface, not its bed; near the shore the scooter would not float.
	ground.top = func(at: Vector2) -> float: return -3.0 if at.y < -5.0 else 0.0
	var way := Vector3(0.0, -10.0, -30.0).normalized()
	var clicked: Vector3 = mode._water_under(Vector3(0.0, 10.0, 0.0), way, Vector3(0.0, -3.0, -39.0))
	expect(clicked.is_equal_approx(Vector3(0.0, 0.0, -30.0)), "a click on water: %s" % clicked)
	expect(not mode._water_under(Vector3(0.0, 10.0, 24.0), way, Vector3(0.0, -3.0, -15.0)).is_finite(), "none by the shore")
	expect(not mode._water_under(Vector3(0.0, 10.0, 40.0), way, Vector3(0.0, 0.0, 10.0)).is_finite(), "nor on land")
	mode.start_on_water(clicked, 0.5)
	mode.set_process(false)
	expect(mode.by == DriveMode.By.FOOT and mode._rides and mode._afloat() and mode._mount.at.distance_to(clicked) < 0.3,
		"the ride starts there: %s" % mode._mount.at)
	mode._drop_scooter()
	ground.top = func(_at: Vector2) -> float: return 0.0
	ground.water = func(_at: Vector2) -> float: return NAN

	# A tunnel's rock and the map's edge.
	ground.top = func(_at: Vector2) -> float: return 30.0
	ground.bore = 9.0
	body = _begin(mode)
	for i in 360:
		mode._foot._rest_s = 0.0
		mode._foot.advance(STEP, Vector2(1.0, 0.3), false)
	expect(body.at.x > 3.0 and body.at.x < 4.5 and body.at.z < -1.0, "the tunnel's wall is slid along %s" % body.at)
	ground.top = func(_at: Vector2) -> float: return 0.0
	ground.bore = INF
	body = _begin(mode, Vector3(0.0, 0.0, -190.0))
	_walk(mode, 6.0, Vector2(0.0, 1.0), true)
	expect(body.at.z > -196.0, "the map ends %s" % body.at)

	# A helipad's thin deck is stepped onto.
	body = _begin(mode)
	var obstacles: DriveMode.DriveObstacles = mode._obstacles
	var deck := DriveMode.DriveObstacles.Part.new()
	var box := BoxMesh.new()
	box.size = Vector3(18.0, 0.1, 18.0)
	deck.mesh = ArrayMesh.new()
	deck.mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, box.get_mesh_arrays())
	deck.pose = Transform3D(Basis.IDENTITY, Vector3(0.0, 0.05, -12.0))
	deck.into = deck.pose.affine_inverse()
	for x in range(-1, 1):
		for z in range(-1, 1):
			obstacles._parts.get_or_add(Vector2i(x, z), []).append(deck)
	_walk(mode, 6.0, Vector2(0.0, 1.0))
	expect(body.at.z < -5.0 and absf(body.at.y - 0.1) < 0.02, "the helipad is walked on %s" % body.at)
	obstacles._parts.clear()

	# Up the steps before a door, the landing's side higher than a bumper, to the wall, and down again.
	ground.steps = func(at: Vector2) -> float: return clampf((2.3 - at.distance_to(Vector2(0.0, -10.0))) / 1.15, 0.0, 1.0) * 0.68
	for jog in [false, true]:
		body = _begin(mode)
		for block: AABB in [AABB(Vector3(-1.5, 0.0, -10.3), Vector3(3.0, 0.68, 1.45)), AABB(Vector3(-4.0, 0.0, -14.3), Vector3(8.0, 6.0, 4.0))]:
			var solid := DriveMode.DriveObstacles.Part.new()
			var shape := BoxMesh.new()
			shape.size = block.size
			solid.mesh = ArrayMesh.new()
			solid.mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, shape.get_mesh_arrays())
			solid.pose = Transform3D(Basis.IDENTITY, block.get_center())
			solid.into = solid.pose.affine_inverse()
			var lines := obstacles._outline(solid.mesh, 0.6 - solid.pose.origin.y)
			for i in range(0, lines.size(), 2):
				obstacles._add_wall(solid.pose * lines[i], solid.pose * lines[i + 1], 0.0, false)
			for x in range(-1, 1):
				for z in range(-1, 1):
					obstacles._parts.get_or_add(Vector2i(x, z), []).append(solid)
		var most := 0.0
		for ahead: float in [1.0, 0.0, -1.0]:
			for i in 480:
				var y := body.at.y
				mode._foot.view_yaw = 0.0
				mode._foot.advance(STEP, Vector2(0.0, ahead), jog)
				most = maxf(most, absf(body.at.y - y))
			if ahead >= 0.0:
				expect(absf(body.at.y - 0.68) < 0.01 and body.at.z < -9.8 and body.at.z > -10.3, "on the landing, at the door %s" % body.at)
		expect(body.at.z > 0.0 and absf(body.at.y) < 0.01, "and down again %s" % body.at)
		expect(most < (0.08 if jog else 0.03), "without a jump (%.3f)" % most)
	ground.steps = func(_at: Vector2) -> float: return 0.0
	obstacles._parts.clear()
	obstacles._walls.clear()

	# A fence stops them at any speed.
	body = _begin(mode)
	obstacles._add(obstacles._box(Vector2(0.0, -10.0), Vector2(12.0, 0.0), Vector2(0.0, 0.05), 0.0), obstacles._key(Vector2(0.0, -10.0)))
	for i in 60:
		mode._foot.advance(0.1, Vector2(0.0, 1.0), true)
	expect(body.at.z > -9.7 and body.at.z < -9.0, "a fence stops them %s" % body.at)

	var bins: DriveMode.GarbageBins = mode._bins
	body = _begin(mode)
	bins._view.put(Vector2i.ZERO, {"bins": PackedFloat32Array([0, 0, -3, 0, 0, 0]), "ids": PackedInt64Array([7, 0]), "falls": {}, "litter": {}}, 0)
	_walk(mode, 10.0, Vector2(0, 1), true)
	expect(body.at.z > -3.0 and body.at.z < -2.0 and not bins.fall_of(Vector3(0, 0, -3)).is_finite(), "ten seconds against a bin leave it standing")
	bins.clear()

	# Out of the car, round it, not through it, and in again.
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	mode.speed = 15.0
	_press(mode, JOY_BUTTON_B)
	for i in 300:
		if mode.by == DriveMode.By.FOOT and not mode._driver.is_busy():
			break
		mode._process(STEP)
	body = mode._foot.body
	expect(mode.by == DriveMode.By.FOOT and mode._car.visible, "the car stops and the driver gets out")
	expect(body.at.x < mode.car_position.x - 0.9 and absf(body.at.z - mode.car_position.z) < 0.6, "by the left door %s" % body.at)
	var car: Vector3 = mode.car_position
	_walk(mode, 2.0, Vector2(1.0, 0.0))
	expect(body.at.x < car.x - 0.9, "the car is solid %s" % body.at)
	_walk(mode, 3.0, Vector2(-1.0, 0.0))
	_press(mode, JOY_BUTTON_B)
	expect(mode.by == DriveMode.By.FOOT, "too far to get in")
	body.at = car + Vector3(-1.5, 0.0, 1.0)
	_press(mode, JOY_BUTTON_B)
	expect(mode.by == DriveMode.By.FOOT and mode._driver.is_busy(), "to the door first")
	for i in 300:
		if mode.by == DriveMode.By.CAR:
			break
		mode._process(STEP)
	expect(mode.by == DriveMode.By.CAR and mode.car_position == car and not mode._foot.visible, "in again")
	for i in 60:
		mode.advance(STEP, 1.0, 0.0)
	expect(mode.speed > 4.0, "and off")

	# The menu's people after the cars: this catalogue has none of those.
	_press(mode, JOY_BUTTON_Y)
	mode._menu.move(1)
	expect(mode.by == DriveMode.By.FOOT and body.person == 1, "the menu's second is the woman")
	# Only the officer puts an arm up, and not again until done.
	_press(mode, JOY_BUTTON_LEFT_STICK)
	expect(body._wave_s == 0.0, "the woman does not wave")
	mode._menu.move(1)
	expect(body.person == 2, "the menu's third is the police officer")
	_walk(mode, 0.5, Vector2.ZERO)
	_press(mode, JOY_BUTTON_LEFT_STICK)
	expect(body._wave_s == WalkerBody.WAVE_S, "the officer waves")
	_walk(mode, 0.3, Vector2.ZERO)
	expect(body.arm > 0.5, "an arm goes up")
	_press(mode, JOY_BUTTON_LEFT_STICK)
	expect(body._wave_s < WalkerBody.WAVE_S, "one wave at a time")
	_walk(mode, 1.0, Vector2.ZERO)
	expect(body._wave_s == 0.0 and body.arm == 0.0, "and down again")
	mode.stop()
	expect(not mode.is_driving() and not mode._foot.visible and Input.mouse_mode == Input.MOUSE_MODE_VISIBLE, "the city comes back")

	print("on_foot_test: %s" % ("PASS" if failures == 0 else "FAIL (%d)" % failures))
	quit(1 if failures > 0 else 0)

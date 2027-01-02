# SPDX-License-Identifier: GPL-3.0-or-later

## Flying on a made-up ground (docs/vehicles.md "Flying"): the start, the hover, the cruise, turns,
## the landing on ground and roof, and what stops the machine.
extends SceneTree

const HelicopterBody := preload("res://scripts/tools/helicopter_body.gd")
const DriveMode := preload("res://scripts/tools/drive_mode.gd")
const WalkerBody := preload("res://scripts/tools/walker_body.gd")
const Obstacles := preload("res://scripts/tools/drive_obstacles.gd")
const STEP := 1.0 / 60.0

var failures := 0


class Ground extends Node:
	var kind := "meadow"
	var top := func(_at: Vector2) -> float: return 0.0
	var water := func(_at: Vector2) -> float: return NAN
	# A city without streets.
	func get_edge_geometry_3d(_edge: int) -> PackedVector3Array:
		return PackedVector3Array()
	func get_streets_near(_at: Vector3, _radius: float) -> Variant:
		return {"ids": PackedInt32Array(), "counts": PackedInt32Array(), "points": PackedVector3Array(), "widths": PackedVector3Array()}
	func get_paved_lot(points: PackedVector2Array, _beside: float) -> PackedVector2Array:
		var none := PackedVector2Array()
		none.resize(points.size())
		none.fill(Vector2(NAN, 0.0))
		return none
	func get_world_surface_height(at: Vector2) -> float: return top.call(at)
	func get_walked_surface(at: Vector2, from_y: float) -> Vector2: return Vector2(get_surface_below(at, from_y), 0.0)
	func get_surface_below(at: Vector2, from_y: float) -> float:
		return top.call(at) if top.call(at) <= from_y else NAN
	func get_camera_water_surface_at(at: Vector2) -> float: return water.call(at)
	func get_terrain_world_size() -> Vector2: return Vector2(1000.0, 1000.0)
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
	func get_drive_ground(_at: Vector3) -> String: return kind
	func get_vehicle_catalogue() -> Dictionary: return {"revision": 1, "looks": []}
	func pick_building_at(_x: float, _z: float) -> Variant: return null
	func get_taxi_fares(_near: Vector3, _radius: float, _trip: float, _most: int) -> Variant: return []
	func set_taxi_riders(ids: PackedInt64Array) -> Variant: return ids
	func get_delivery_places(_near: Vector3, _radius: float, _most: int) -> Variant: return []
	func get_nearest_hospital(_near: Vector3) -> Variant: return {}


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


func _order(ahead := 0.0, turn := 0.0, aside := 0.0, climb := 0.0) -> HelicopterBody.Command:
	var command := HelicopterBody.Command.new()
	command.ahead = ahead
	command.turn = turn
	command.aside = aside
	command.climb = climb
	return command


func _fly(body: HelicopterBody, seconds: float, command: HelicopterBody.Command) -> void:
	for i in roundi(seconds / STEP):
		body.advance(STEP, command)


func _airborne(body: HelicopterBody, at := Vector3.ZERO, yaw := 0.0) -> void:
	body.stand(at, yaw, true)
	_fly(body, 4.0, _order(0.0, 0.0, 0.0, 1.0))
	_fly(body, 2.0, _order())


func _run() -> void:
	var ground := Ground.new()
	var obstacles := Obstacles.new()
	var body := HelicopterBody.new(ground, obstacles)
	root.add_child(ground)
	root.add_child(body)
	obstacles.begin(ground, self, Vector2.ZERO)
	var landings: Array[float] = []
	var bumps: Array[float] = []
	body.landed.connect(func(mps: float) -> void: landings.append(mps))
	body.bumped.connect(func(mps: float) -> void: bumps.append(mps))

	# Cold, it runs up first; idling, it is off at once. On the ground the sticks do nothing.
	body.stand(Vector3.ZERO, 0.0)
	var cold := 0.0
	while body.on_ground and cold < 10.0:
		body.advance(STEP, _order(1.0, 1.0, 0.0, 1.0))
		cold += STEP
	expect(cold > 0.8 and cold < 3.0 and absf(body.heading) < 0.01, "a cold start takes a moment (%.1f s)" % cold)
	body.stand(Vector3.ZERO, 0.0, true)
	var warm := 0.0
	while body.on_ground and warm < 10.0:
		body.advance(STEP, _order(0.0, 0.0, 0.0, 1.0))
		warm += STEP
	expect(warm < 0.5, "an idling one lifts off at once (%.2f s)" % warm)

	# Released, it hovers.
	_airborne(body)
	var rest := body.at
	_fly(body, 6.0, _order())
	print("hover: up %.1f m, drift %.2f m in 6 s, tilt %.3f" % [rest.y, body.at.distance_to(rest), maxf(absf(body.pitch), absf(body.bank))])
	expect(rest.y > 20.0 and body.at.distance_to(rest) < 0.5, "it hovers %s" % body.at)

	# Ahead: how it gathers speed, and how it stops by itself.
	_airborne(body, Vector3(0.0, 0.0, 480.0))
	var clock := 0.0
	var half := 0.0
	var deepest := 0.0
	while clock < 9.0:
		body.advance(STEP, _order(1.0))
		clock += STEP
		deepest = minf(deepest, body.pitch)
		if half == 0.0 and -body.velocity.z > HelicopterBody.AHEAD_MPS * 0.5:
			half = clock
	var cruise := -body.velocity.z
	expect(cruise > HelicopterBody.AHEAD_MPS * 0.93 and absf(body.velocity.y) < 0.2, "it cruises level (%.1f m/s)" % cruise)
	var from := body.at.z
	clock = 0.0
	while -body.velocity.z > 1.0 and clock < 20.0:
		body.advance(STEP, _order())
		clock += STEP
	print("cruise: %.0f km/h, half of it in %.1f s, nose down %.2f; stops in %.1f s and %.0f m, %.2f m lower" % [cruise * 3.6, half, -deepest, clock, from - body.at.z, rest.y - body.at.y])
	expect(clock < 9.0 and body.velocity.z < 1.5, "released, it stops")
	expect(deepest < -0.5 and deepest > -0.85, "the nose dips (%.2f)" % deepest)

	# Half a stick flies gently; pulled back at speed the nose comes up and it swoops.
	_airborne(body)
	deepest = 0.0
	for i in 240:
		body.advance(STEP, _order(0.5))
		deepest = minf(deepest, body.pitch)
	expect(deepest > -0.55, "half a stick is gentle (%.2f)" % deepest)
	_airborne(body, Vector3(0.0, 0.0, 400.0))
	_fly(body, 6.0, _order(1.0))
	var before := body.at.y
	_fly(body, 2.0, _order(-1.0))
	print("swoop: up %.1f m, nose up %.2f, %.0f km/h left" % [body.at.y - before, body.pitch, -body.velocity.z * 3.6])
	expect(body.at.y - before > 6.0 and body.pitch > 0.3, "it swoops up (%.1f m)" % (body.at.y - before))

	# A turn on the spot, a banked bend at speed, and sideways.
	_airborne(body)
	_fly(body, 1.0, _order(0.0, 1.0))
	expect(body.heading > 0.9 and Vector2(body.at.x, body.at.z).length() < 1.0, "it turns on the spot (%.2f)" % body.heading)
	_airborne(body, Vector3(0.0, 0.0, 300.0))
	_fly(body, 6.0, _order(1.0))
	_fly(body, 2.0, _order(1.0, 1.0))
	var way := Vector2(body.velocity.x, body.velocity.z)
	print("bend: %.2f rad/s, bank %.2f, slip %.2f, %.0f km/h" % [body.yaw_rate, body.bank, way.angle_to(Vector2(-sin(body.heading), -cos(body.heading))), way.length() * 3.6])
	expect(body.bank < -0.3 and way.length() > 25.0, "it leans into a left bend and keeps its speed (%.2f)" % body.bank)
	expect(absf(way.angle_to(Vector2(-sin(body.heading), -cos(body.heading)))) < 0.35, "and flies where it points")
	_airborne(body)
	_fly(body, 3.0, _order(0.0, 0.0, 1.0))
	expect(body.velocity.x > 9.0 and body.bank > 0.0, "it slides right %s" % body.velocity)

	# The landing is soft with the button held all the way, on ground, a slope and a roof.
	landings.clear()
	_airborne(body)
	clock = 0.0
	while not body.on_ground and clock < 20.0:
		body.advance(STEP, _order(0.0, 0.0, 0.0, -1.0))
		clock += STEP
	print("landing: from %.0f m in %.1f s, touches at %.2f m/s" % [rest.y, clock, landings[0] if not landings.is_empty() else -1.0])
	expect(landings.size() == 1 and landings[0] < 1.2 and absf(body.at.y) < 0.02, "it lands softly")
	expect(body.rotor > HelicopterBody.IDLE - 0.05, "the rotor idles")
	_fly(body, 5.0, _order())
	expect(absf(body.rotor - HelicopterBody.IDLE) < 0.01 and body.on_ground, "and it waits")
	for drop: float in [34.0, 150.0]:
		_airborne(body)
		body.at.y = drop
		landings.clear()
		clock = 0.0
		while not body.on_ground and clock < 60.0:
			body.advance(STEP, _order(0.0, 0.0, 0.0, -1.0))
			clock += STEP
		print("descent: from %.0f m in %.1f s, touches at %.2f m/s" % [drop, clock, landings[0]])
		expect(clock < drop / 13.0 + 3.0 and landings[0] < 0.9, "it comes down quickly and settles softly")
	ground.top = func(at: Vector2) -> float: return at.x * 0.12
	_airborne(body)
	_fly(body, 15.0, _order(0.0, 0.0, 0.0, -1.0))
	expect(body.on_ground and absf(body.bank + 0.12) < 0.02, "it stands on a slope (%.3f)" % body.bank)
	ground.top = func(at: Vector2) -> float: return at.x * 0.5
	_airborne(body)
	_fly(body, 15.0, _order(0.0, 0.0, 0.0, -1.0))
	expect(not body.on_ground and body.height < 1.0, "not on a bank")
	expect(body.no_landing() == "Too steep to land", "it says why: %s" % body.no_landing())
	for across: Vector2 in [Vector2.RIGHT, Vector2.UP, Vector2(0.7, 0.7)]:
		ground.top = func(at: Vector2) -> float: return -0.4 * absf(at.dot(across))
		_airborne(body)
		_fly(body, 15.0, _order(0.0, 0.0, 0.0, -1.0))
		expect(not body.on_ground and body.height < 1.0, "nor on a ridge along %s" % across.orthogonal())
		expect(body.no_landing() == "Too uneven to land", "it says why: %s" % body.no_landing())
	ground.top = func(_at: Vector2) -> float: return 0.0
	var part := Obstacles.Part.new()
	var box := BoxMesh.new()
	box.size = Vector3(20.0, 12.0, 20.0)
	part.mesh = ArrayMesh.new()
	part.mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, box.get_mesh_arrays())
	part.pose = Transform3D(Basis.IDENTITY, Vector3(16.0, 6.0, -60.0))
	part.into = part.pose.affine_inverse()
	for x in range(0, 2):
		for z in range(-3, 0):
			obstacles._parts.get_or_add(Vector2i(x, z), []).append(part)
	_airborne(body, Vector3(16.0, 0.0, -30.0))
	body.at = Vector3(16.0, 30.0, -60.0)
	_fly(body, 15.0, _order(0.0, 0.0, 0.0, -1.0))
	expect(body.on_ground and absf(body.at.y - 12.0) < 0.02, "it lands on a roof (%.2f)" % body.at.y)
	_fly(body, 3.0, _order(0.0, 0.0, 0.0, 1.0))
	expect(body.at.y > 20.0, "and leaves it")

	# A helipad's thin deck.
	var pad := Obstacles.Part.new()
	var deck := BoxMesh.new()
	deck.size = Vector3(18.0, 0.1, 18.0)
	pad.mesh = ArrayMesh.new()
	pad.mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, deck.get_mesh_arrays())
	pad.pose = Transform3D(Basis.IDENTITY, Vector3(112.0, 0.05, 112.0))
	pad.into = pad.pose.affine_inverse()
	for x in range(3, 8):
		for z in range(3, 8):
			obstacles._parts.get_or_add(Vector2i(x, z), []).append(pad)
	_airborne(body, Vector3(112.0, 0.0, 112.0))
	body.at = Vector3(112.0, 30.0, 112.0)
	_fly(body, 15.0, _order(0.0, 0.0, 0.0, -1.0))
	expect(body.on_ground and absf(body.at.y - 0.1) < 0.02, "it stands on a helipad (%.3f)" % body.at.y)
	_fly(body, 3.0, _order(0.0, 0.0, 0.0, 1.0))
	expect(body.at.y > 8.0, "and starts from it (%.1f)" % body.at.y)

	var cuts: Array[float] = []
	body.tree_cut.connect(func(mps: float) -> void: cuts.append(mps))
	# Flown into the building's side: a bump, and the rotor stays out of the wall.
	bumps.clear()
	body.stand(Vector3(16.0, 0.0, 60.0), 0.0, true)
	_fly(body, 0.9, _order(0.0, 0.0, 0.0, 1.0))
	_fly(body, 1.0, _order())
	expect(body.at.y < 8.0, "low (%.1f)" % body.at.y)
	var nearest := INF
	for i in 600:
		body.advance(STEP, _order(1.0))
		nearest = minf(nearest, body.at.z + 50.0)
	print("wall: %d bumps, the first at %.1f m/s, nearest %.2f m" % [bumps.size(), bumps[0] if not bumps.is_empty() else 0.0, nearest])
	expect(not bumps.is_empty() and nearest > HelicopterBody.ROTOR_REACH_M - 0.4, "the wall stops it (%.2f m)" % nearest)

	expect(cuts.is_empty(), "a wall cuts no branches")

	# A hill ahead lifts it over; a tree holds it up; the lake is no place to land.
	ground.top = func(at: Vector2) -> float: return clampf((-at.y - 100.0) * 0.6, 0.0, 60.0)
	_airborne(body, Vector3(-200.0, 0.0, 0.0))
	var least := INF
	for i in 600:
		body.advance(STEP, _order(1.0))
		least = minf(least, body.at.y - ground.get_world_surface_height(Vector2(body.at.x, body.at.z)))
	expect(least > -0.05 and body.at.y > 59.0 and body.at.z < -250.0, "it follows the hill up (%.2f m, %s)" % [least, body.at])
	ground.top = func(_at: Vector2) -> float: return 0.0
	var tree := obstacles._circle(Vector2(-200.0, 0.0), 0.3, 0.0)
	tree.tall = 15.0
	obstacles._add(tree, obstacles._key(tree.centre))
	_airborne(body, Vector3(-200.0, 0.0, 40.0))
	body.at = Vector3(-200.0, 6.0, HelicopterBody.TREE_REACH_M - 0.1)
	body.velocity = Vector3(0, 0, -8)
	body._move(Vector3.ZERO)
	expect(cuts == [8.0], "one cut at the speed into the tree")
	# A marker post falls and leaves its flight alone; one it flies over stays.
	var felled := []
	body.sign_felled.connect(func(mps: float) -> void: felled.append(mps))
	var post := obstacles._circle(Vector2(-100.0, 0.0), 0.1, 0.0)
	post.sign_at = [Vector2i.ZERO, 0, 0]
	post.sign_m = 1.0
	obstacles._add(post, obstacles._key(post.centre))
	_airborne(body, Vector3(-100.0, 0.0, 40.0))
	for height: float in [2.0, 0.5]:
		body.at = Vector3(-100.0, height, 1.0)
		body.velocity = Vector3(0, 0, -20)
		body._tilt_speed = Vector2.ZERO
		expect(body._contacts(body.at).is_empty(), "a marker post is nothing solid")
		body._move(Vector3.ZERO)
		expect(body.velocity == Vector3(0, 0, -20) and body._tilt_speed == Vector2.ZERO and body.at.z == 1.0, "nor does it shove at %.1f m" % height)
		expect(felled.size() == int(height < 1.0), "it falls only when flown into, at %.1f m" % height)
	expect(obstacles.signs_under(Vector2(-100.0, 0.0), 1.5, 0.5).is_empty(), "and falls once")
	_airborne(body, Vector3(-200.0, 0.0, 40.0))
	body.at = Vector3(-199.0, 25.0, 0.0)
	_fly(body, 15.0, _order(0.0, 0.0, 0.0, -1.0))
	expect(not body.on_ground and body.at.y > 13.5, "a treetop is no landing place (%.2f)" % body.at.y)
	expect(body.no_landing() == "Can't land on trees", "it says why: %s" % body.no_landing())
	ground.water = func(_at: Vector2) -> float: return 2.0
	_airborne(body, Vector3(200.0, 0.0, 0.0))
	_fly(body, 15.0, _order(0.0, 0.0, 0.0, -1.0))
	expect(not body.on_ground and absf(body.at.y - 2.0 - HelicopterBody.OVER_WATER_M) < 0.1, "it hovers over water (%.2f)" % body.at.y)
	expect(body.no_landing() == "Can't land on water", "it says why: %s" % body.no_landing())
	ground.water = func(_at: Vector2) -> float: return NAN

	# The ceiling and the map's edge are soft.
	_airborne(body, Vector3(200.0, 0.0, -350.0))
	_fly(body, 70.0, _order(0.0, 0.0, 0.0, 1.0))
	expect(body.at.y > 280.0 and body.at.y < HelicopterBody.CEILING_M + 1.0 and absf(body.velocity.y) < 0.5, "it goes no higher (%.0f)" % body.at.y)
	_fly(body, 20.0, _order(1.0))
	expect(body.at.z > -495.1 and body.at.z < -470.0 and absf(body.velocity.z) < 2.0, "the map ends %s" % body.at)

	_play(ground)
	print("helicopter_test: %s" % ("PASS" if failures == 0 else "FAIL (%d)" % failures))
	quit(1 if failures > 0 else 0)


func _press(mode: Node3D, button: JoyButton, down := true) -> void:
	var event := InputEventJoypadButton.new()
	event.button_index = button
	event.pressed = down
	mode._driving_input(event)


# The mode round it: in, the camera behind, out on foot and in again, and the menu.
func _play(ground: Node) -> void:
	var manager := Manager.new()
	var camera := CameraNode.new()
	var mode := DriveMode.new()
	mode.simulation_node = ground
	mode.input_manager = manager
	root.add_child(manager)
	root.add_child(camera)
	camera.current = true
	manager.add_child(mode)
	mode.start_flight(Vector3(5.0, 0.0, 5.0), 0.0)
	mode.set_process(false)
	expect(mode.by == DriveMode.By.AIR and mode._air.visible, "a flight starts")
	expect(mode._menu.look == WalkerBody.PEOPLE.size(), "the menu shows the helicopter")
	for i in 240:
		mode._air.advance(STEP, _order(0.0, 0.0, 0.0, 1.0))
	var view := camera.get_view_state()
	expect(absf(view[1] - mode._air.body.at.y - 2.6) < 0.5, "the view climbs with it (%.2f)" % (view[1] - mode._air.body.at.y))
	_press(mode, JOY_BUTTON_B)
	expect(mode.by == DriveMode.By.AIR, "nobody gets out in the air")
	# The left shoulder is the phone's alone; the triggers slide and do not climb.
	_press(mode, JOY_BUTTON_LEFT_SHOULDER)
	expect(mode._taxi.phone_open() and mode._taxi._phone.work == "Emergency calls", "the phone comes up at once")
	_press(mode, JOY_BUTTON_LEFT_SHOULDER, false)
	expect(mode._taxi.phone_open(), "and stays")
	_press(mode, JOY_BUTTON_LEFT_SHOULDER)
	expect(not mode._taxi.phone_open(), "and goes away")
	_press(mode, JOY_BUTTON_LEFT_SHOULDER, false)
	expect(not mode._taxi.phone_open(), "and stays away")
	var trigger := InputEventJoypadMotion.new()
	trigger.axis = JOY_AXIS_TRIGGER_RIGHT
	trigger.axis_value = 1.0
	Input.parse_input_event(trigger)
	Input.flush_buffered_events()
	expect(mode._lift([0] as Array[int]) == 0.0, "a trigger does not climb")
	for i in 240:
		mode._air.advance(STEP, _order())
	var level: float = mode._air.body.at.y
	for i in 120:
		mode._fly(STEP, [0] as Array[int], true)
	var aside: Vector3 = mode._air.body.velocity.rotated(Vector3.UP, -mode._air.body.heading)
	expect(aside.x > 5.0 and absf(mode._air.body.at.y - level) < 2.0, "it slides (%s)" % aside)
	trigger.axis_value = 0.0
	Input.parse_input_event(trigger)
	Input.flush_buffered_events()
	mode._air.look.y = 2.0
	mode._air.advance(STEP, _order())
	expect(camera.get_view_state()[4] < 0.11, "the view does not go up to the sky (%.2f)" % camera.get_view_state()[4])
	mode._air.look.y = 0.0
	for i in 240:
		mode._air.advance(STEP, _order())
	mode._menu.move(1)
	expect(mode.by == DriveMode.By.AIR and mode._menu.look == WalkerBody.PEOPLE.size(), "nor by the menu")
	for i in 900:
		mode._air.advance(STEP, _order(0.0, 0.0, 0.0, -1.0))
	_press(mode, JOY_BUTTON_B)
	expect(mode.by == DriveMode.By.FOOT and mode._heli_waits and mode._air.visible, "landed, the pilot gets out")
	mode._meet_traffic(STEP)
	expect(ground.met.size() == 6 and ground.met[0].distance_to(mode._air.body.at) < 2.0 and ground.met[2] > 5.0, "and the traffic keeps off it (%s)" % [ground.met])
	for i in 900:
		mode._wind_down(STEP)
		mode._tend_door(STEP)
	expect(mode._air.body.rotor == 0.0, "the rotor stops")
	_press(mode, JOY_BUTTON_B)
	expect(mode.by == DriveMode.By.FOOT, "the way in takes a moment")
	for i in 600:
		mode._tend_door(STEP)
		if mode.by == DriveMode.By.FOOT:
			mode._step_on_foot(STEP, Vector2.ZERO, false)
	expect(mode.by == DriveMode.By.AIR and mode._air.body.running, "and in again")
	mode._menu.move(-1)
	expect(mode.by == DriveMode.By.FOOT and not mode._heli_waits and not mode._air.visible, "on the ground the menu changes it for a person")
	mode._menu.move(1)
	expect(mode.by == DriveMode.By.AIR and mode._air.body.on_ground, "and back")
	# Over a bank the player is told, only while holding down.
	ground.top = func(at: Vector2) -> float: return at.x * 0.5
	for i in 240:
		mode._air.advance(STEP, _order(0.0, 0.0, 0.0, 1.0))
	for i in 1200:
		mode._air.advance(STEP, _order(0.0, 0.0, 0.0, -1.0))
	mode._tell_landing(0.1, -1.0)
	expect(not mode._landing_line.visible, "a tap says nothing")
	mode._tell_landing(1.0, -1.0)
	expect(mode._landing_line.visible and mode._landing_line.text == "Too steep to land", "held down, it says why (%s)" % mode._landing_line.text)
	mode._tell_landing(0.1, 0.0)
	expect(not mode._landing_line.visible, "let go, it is gone")
	ground.top = func(_at: Vector2) -> float: return 0.0
	mode.stop()
	expect(not mode.is_driving() and not mode._air.visible, "the city comes back")

# SPDX-License-Identifier: GPL-3.0-or-later

## Drive mode's motion on a made-up ground (docs/vehicles.md "Drive mode"): the pedals, the
## steering's direction, a deck overhead that must not lift the car, a drop, deep water, and a
## gamepad's buttons and stick.
extends SceneTree

const DriveMode := preload("res://scripts/tools/drive_mode.gd")
const TopMenu := preload("res://scripts/ui/top_menu.gd")
const JobPhone := preload("res://scripts/ui/job_phone.gd")
const STEP := 1.0 / 60.0

var failures := 0


class Ground extends Node:
	var push := Vector2.ZERO
	var answer: Variant
	func push_garbage_bin(_key: int, _place: int, velocity: Vector2) -> Variant:
		push = velocity
		return answer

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
	var below := 0.0
	var water := func(_at: Vector2) -> float: return NAN
	func get_world_surface_height(at: Vector2) -> float: return top.call(at)
	# Rock on both sides of a tunnel this wide along z; none while infinite.
	var bore := INF
	func get_road_paint(_at: Vector2, _radius: float) -> Variant:
		return false
	func get_manholes(_at: Vector2, _radius: float) -> PackedVector2Array: return PackedVector2Array()
	func get_walked_surface(at: Vector2, from_y: float) -> Vector2: return Vector2(get_surface_below(at, from_y), 0.0)
	func get_surface_below(at: Vector2, from_y: float) -> float:
		if get_world_surface_height(at) <= from_y: return get_world_surface_height(at)
		return below if absf(at.x) < bore * 0.5 else NAN
	func get_camera_water_surface_at(at: Vector2) -> float: return water.call(at)
	func get_terrain_world_size() -> Vector2: return Vector2(4000.0, 4000.0)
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
	var catalogue := {"revision": 1, "looks": []}
	func get_vehicle_catalogue() -> Dictionary: return catalogue
	func get_hovered_edge(_x: float, _z: float) -> int: return 0
	func pick_building_at(_x: float, _z: float) -> Variant: return null
	# Trees 25 m to the car's right, when there is a forest.
	var forest := false
	func get_decorative_tree_patch(origin: Vector2, _size: float, _far: bool) -> PackedFloat32Array:
		var trees := PackedFloat32Array()
		for i in 6 if forest else 0:
			trees.append_array([origin.x + 25.0, 0.0, origin.y + 5.0 * i, 0.0, 1.0, 0.0])
		return trees
	# The hedge rows, in the bridge's six floats.
	var hedges := PackedFloat32Array()
	func get_vegetation_hedge_runs(origin: Vector2, size: float) -> PackedFloat32Array:
		var found := PackedFloat32Array()
		for i in range(0, hedges.size(), 6):
			if Rect2(origin, Vector2(size, size)).has_point(Vector2(hedges[i], hedges[i + 2])):
				found.append_array(hedges.slice(i, i + 6))
		return found
	# One building part, 40 m ahead of the start and turned a quarter.
	var part := PackedFloat32Array()
	func get_building_part_rows(chunk: Vector2i) -> PackedFloat32Array:
		return part if chunk == Vector2i(0, -1) else PackedFloat32Array()


	# What the car rolls on, and the other cars' rows, by bucket.
	var kind := "road"
	var loose := false
	func get_drive_ground(_at: Vector3) -> String: return kind
	func get_step_ground(_at: Vector3) -> String: return "gravel" if loose else kind
	func nearest_agent_rows(buffers: Dictionary, _eye: Vector3, _radius: float, _most: int) -> PackedFloat32Array:
		var rows := PackedFloat32Array()
		for key: int in buffers:
			rows.append_array(buffers[key])
			rows.append(key)
		return rows


class Traffic extends Node:
	var car_buffers := {}
	var _vehicles := {"looks": [{"size": Vector3(4.5, 1.8, 1.45)}]}


class Parked extends Node:
	var parked_rows := {}


class Buildings extends Node:
	var lod_renderer := {"meshes": []}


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


func _drive(mode: Node3D, seconds: float, pedal: float, turn := 0.0) -> void:
	for i in int(seconds / STEP):
		mode.advance(STEP, pedal, turn)


# A tunnel's rock: the car steered into it stays inside, on the road, and still gets along.
func _test_tunnel(mode: Node3D, ground: Ground) -> void:
	var was := [ground.top, ground.below, mode.car_position]
	ground.top = func(_at: Vector2) -> float: return 30.0
	ground.below = 0.0
	ground.bore = 9.0
	mode.car_position = Vector3(0.0, 0.0, 0.0)
	mode.heading = 0.3
	mode.travel = 0.3
	mode.speed = 20.0
	for i in 120:
		mode.advance(STEP, 1.0, 0.0)
	expect(absf(mode.car_position.x) < 4.5, "The car stays inside the tunnel, at %s" % mode.car_position)
	expect(absf(mode.car_position.y) < 0.2, "The car stays on the tunnel's road, at %s" % mode.car_position)
	expect(mode.car_position.z < -20.0, "The car gets along the tunnel's wall, at %s" % mode.car_position)
	ground.bore = INF
	ground.top = was[0]
	ground.below = was[1]
	mode.car_position = was[2]
	mode.speed = 0.0


# A car across the road at `z`.
func _car_row(z: float) -> PackedFloat32Array:
	return PackedFloat32Array([0, 0, 1, 0, 0, 1, 0, 0, -1, 0, 0, z, 0, 0, 0, 0])


# Soft ground slows the car, forest more than meadow; the road gives the speed back.
func _test_ground(mode: Node3D, ground: Ground) -> void:
	var held := {}
	ground.forest = true
	for kind: String in ["road", "lawn", "meadow", "mesic_forest"]:
		ground.kind = kind
		mode.start(Vector3.ZERO, 0.0)
		mode.set_process(false)
		mode.speed = 30.0
		_drive(mode, 5.0, 1.0)
		held[kind] = mode.speed
	ground.forest = false
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	_drive(mode, 5.0, 1.0)
	expect(absf(mode.speed - held["meadow"]) < 1.0, "forest soil without trees is a meadow, %s" % mode.speed)
	expect(held["road"] > held["lawn"] + 5.0 and held["lawn"] > held["meadow"] + 5.0
		and held["meadow"] > held["mesic_forest"] + 5.0 and held["mesic_forest"] > 2.0,
		"each softer ground is slower: %s" % held)
	ground.kind = "road"
	_drive(mode, 3.0, 1.0)
	expect(mode.speed > 20.0, "the road gives the speed back, %s" % mode.speed)
	_test_view(mode)
	_test_hump(mode, ground)
	_test_tipping(mode, ground)
	_test_body_heard(mode, ground)


# Over a hump: the car leaves the ground when it is fast enough, lands and settles; a kerb throws no one.
func _test_hump(mode: Node3D, ground: Ground) -> void:
	var flown := {}
	for mps: float in [5.0, 15.0, 28.0]:
		ground.top = func(at: Vector2) -> float:
			return 0.6 * (1.0 + cos((at.y + 50.0) * TAU / 24.0)) if absf(at.y + 50.0) < 12.0 else 0.0
		mode.start(Vector3(0.0, 0.0, -30.0), 0.0)
		mode.set_process(false)
		mode.speed = mps
		var air := 0.0
		var highest := 0.0
		for i in 480:
			mode.speed = maxf(mode.speed, mps)
			mode.advance(STEP, 0.0, 0.0)
			air += STEP * float(mode._airborne)
			highest = maxf(highest, mode.car_position.y)
			expect(mode.car_position.y >= ground.top.call(Vector2(mode.car_position.x, mode.car_position.z)) - 0.25, "it stays above the hump")
		flown[mps] = air
		print("hump at %d km/h: %.2f s in the air, %.2f m up, body at %.3f after" % [mps * 3.6, air, highest, mode._springs().x])
		expect(not mode._airborne and absf(mode._springs().x) < 0.01, "it lands and settles")
	expect(flown[5.0] == 0.0 and flown[28.0] > 0.3 and flown[28.0] < 1.5, "a fast car flies off a hump: %s" % flown)
	ground.top = func(at: Vector2) -> float: return 0.12 if at.y < -50.0 and at.y > -80.0 else 0.0
	mode.start(Vector3(0.0, 0.0, -30.0), 0.0)
	mode.set_process(false)
	mode.speed = 14.0
	var kerb := 0.0
	for i in 240:
		mode.advance(STEP, 0.2, 0.0)
		kerb += STEP * float(mode._airborne)
	print("kerb at 50 km/h: %.2f s in the air" % kerb)
	expect(kerb < 0.15, "a kerb does not throw it (%.2f s)" % kerb)
	ground.top = func(_at: Vector2) -> float: return 0.0


# The car's body is silent on a level road; a bump, a ridge under the floor and a hard landing are each heard.
func _test_body_heard(mode: Node3D, ground: Ground) -> void:
	var grounds := {
		"level": [25.0, func(_at: Vector2) -> float: return 0.0],
		"kerb": [8.0, func(at: Vector2) -> float: return 0.12 if at.y < -50.0 else 0.0],
		"ditch": [9.0, func(at: Vector2) -> float: return -0.3 * maxf(1.0 - absf(at.y + 55.0) / 1.2, 0.0)],
		"ridge": [4.0, func(at: Vector2) -> float: return 0.3 * maxf(1.0 - absf(at.y + 50.0) / 0.5, 0.0)],
		"hump": [28.0, func(at: Vector2) -> float:
			return 0.6 * (1.0 + cos((at.y + 50.0) * TAU / 24.0)) if absf(at.y + 50.0) < 12.0 else 0.0]}
	var heard := {}
	for name: String in grounds:
		ground.top = grounds[name][1]
		mode.start(Vector3(0.0, 0.0, -30.0), 0.0)
		mode.set_process(false)
		mode.speed = grounds[name][0]
		var events := {}
		var rub := 0.0
		for i in 480:
			mode.speed = maxf(mode.speed, grounds[name][0])
			mode.advance(STEP, 0.0, 0.0)
			rub = maxf(rub, mode._frame.rub)
			for event: Array in mode._frame.heard:
				events[event[0]] = events.get(event[0], 0) + 1
		heard[name] = events
		heard[name + " rub"] = rub
		print("%s: %s, floor drags %.2f" % [name, events, rub])
	ground.top = func(_at: Vector2) -> float: return 0.0
	expect(heard["level"].is_empty() and heard["level rub"] == 0.0, "a level road is silent under the car")
	expect(not heard["kerb"].is_empty(), "a kerb moves the springs")
	expect(heard["ridge rub"] > 0.2, "the floor drags over a ridge")
	expect(heard["hump"].has("body_bottom_out"), "the floor strikes the ground after a long flight")


# On the level it slides and never tips; sliding sideways into a bank it can, lies there, and rocks back.
func _test_tipping(mode: Node3D, ground: Ground) -> void:
	var most := 0.0
	for turn: float in [1.0, -1.0]:
		mode.start(Vector3.ZERO, 0.0)
		mode.set_process(false)
		mode.speed = 40.0
		for i in 240:
			mode.advance(STEP, 1.0, turn, i > 60 and i < 120)
			most = maxf(most, absf(mode._tip.angle))
	expect(most == 0.0, "no bend tips it on the level (%.2f)" % most)
	for side: float in [1.0, -1.0]:
		ground.top = func(at: Vector2) -> float: return clampf(at.x * side - 1.5, 0.0, 1.2)
		mode.start(Vector3.ZERO, 0.0)
		mode.set_process(false)
		mode.speed = 12.0
		mode.travel = -side * PI * 0.5
		var down := 0.0
		var after := 0.0
		most = 0.0
		for i in 600:
			mode.advance(STEP, 1.0 if mode._tip.angle != 0.0 else 0.0, 0.0)
			if absf(mode._tip.angle) > absf(most): most = mode._tip.angle
			down += STEP * float(mode._tip.is_helpless())
			if down > 0.0 and mode._tip.angle == 0.0: after += STEP
		print("into a bank sideways: %.2f rad, %.1f s off its wheels" % [most, down])
		expect(absf(most * side - PI * 0.5) < 0.01 and down > 1.5 and down < 6.0 and after > 1.0, "it falls on its side and comes back up")
	ground.top = func(_at: Vector2) -> float: return 0.0


# The view widens with speed and comes back.
func _test_view(mode: Node3D) -> void:
	var camera := root.get_viewport().get_camera_3d()
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	mode.stop()
	var city := camera.fov
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	var still: float = mode.VIEW_DEG
	expect(is_equal_approx(camera.fov, still), "a drive starts narrow, %s" % camera.fov)
	_drive(mode, 12.0, 1.0)
	expect(camera.fov > still + 15.0 and camera.fov <= still + mode.WIDE_DEG + 0.01, "speed widens the view, %s to %s" % [still, camera.fov])
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	expect(is_equal_approx(camera.fov, still), "a new drive starts narrow, %s" % camera.fov)
	_drive(mode, 12.0, 1.0)
	mode.stop()
	expect(is_equal_approx(camera.fov, city), "the view is given back, %s" % camera.fov)
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)


# The simulation answers whether the car goes through.
func _test_bins(mode: Node3D, ground: Ground) -> void:
	var bins: DriveMode.GarbageBins = mode._bins
	for trial in [[1.0, 0, false], [1.0, 2, false], [6.0, 2, false], [6.0, 0, true]]:
		bins.clear()
		mode.start(Vector3.ZERO, 0.0)
		mode.set_process(false)
		var home := Vector3(0, 0, -mode._size.x * 0.5 - 0.2)
		bins._view.put(Vector2i.ZERO, {"bins": PackedFloat32Array([0, 0, home.z, 0, trial[1], 0]),
			"ids": PackedInt64Array([7, 0]), "falls": {}, "litter": {}}, 0)
		ground.answer = Vector4(0, 0, home.z - 1.7, PI) if trial[2] else null
		ground.push = Vector2.ZERO
		# Add a sideways component to the parking tap.
		mode.speed = trial[0]
		if trial[0] == 1.0 and trial[1] == 2:
			mode.speed = 10.0
			mode.travel = acos(0.1)
		mode._collide(STEP)
		expect(ground.push.is_equal_approx(Vector2.UP * trial[0]), "only speed into the bin is sent")
		expect(bins.fall_of(home).is_finite() == trial[2], "the car follows the simulation's answer")
		if trial[2] and bins._moving.has(home):
			expect(mode.speed > 5.0 and mode.speed < 6.0, "a knock slows the car a little")
			bins._advance_falls(0.25, Vector3.ZERO)
			expect(bins._moving[home].model.basis.y.y > 0.1 and bins._moving[home].model.basis.y.y < 0.9, "part way down")
			bins._advance_falls(0.25, Vector3.ZERO)
			expect(not mode._obstacles.hit(Vector2(0, home.z - 2.2), 0.1, 0).is_empty(), "the fallen outline is solid")
			expect(mode._obstacles.hit(Vector2(0, home.z), 0.1, 0).is_empty(), "the old place is clear")
	bins.clear()


# Other cars are solid, parked or driving; one that drives into a waiting car passes.
func _test_cars(mode: Node3D) -> void:
	var traffic := Traffic.new()
	traffic.name = "Agents"
	var parked := Parked.new()
	parked.name = "ParkedCars"
	for node in [traffic, parked]:
		root.add_child(node)
	parked.parked_rows = {Vector2i(0, -1): {0: _car_row(-20.0)}}
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	_drive(mode, 4.0, 1.0)
	expect(mode.car_position.z > -19.0, "a parked car stops the car, at %s" % mode.car_position)
	parked.parked_rows = {}
	traffic.car_buffers = {0: _car_row(-20.0)}
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	_drive(mode, 4.0, 1.0)
	expect(mode.car_position.z > -19.0, "a standing car stops the car, at %s" % mode.car_position)
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	for i in 180:
		traffic.car_buffers = {0: _car_row(-15.0 + i / 6.0)}
		mode.advance(STEP, 0.0, 0.0)
	expect(mode.car_position.length() < 0.1, "traffic does not shove a waiting car, at %s" % mode.car_position)
	for node in [traffic, parked]:
		node.free()


func _press(mode: Node3D, button: JoyButton) -> void:
	var event := InputEventJoypadButton.new()
	event.button_index = button
	event.pressed = true
	mode._driving_input(event)


# Sends a key press through the whole scene, as the player's keyboard does.
func _key(code: Key) -> void:
	for down: bool in [true, false]:
		var event := InputEventKey.new()
		event.keycode = code
		event.pressed = down
		root.push_input(event)


# C is the conditions wheel's on the map and the car menu's at the wheel; the hidden top menu must
# not take the driver's keys.
func _test_keyboard(mode: Node3D) -> void:
	mode.stop()
	var top := TopMenu.new()
	top.name = "TopMenu"
	top.scene_kind = TopMenu.SCENE_GAMEPLAY
	root.add_child(top)
	var wheel: Control = top._conditions_wheel
	_key(KEY_C)
	expect(wheel.is_open(), "C opens the conditions wheel on the map")
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	expect(not wheel.is_open(), "driving off closes the conditions wheel")
	_key(KEY_C)
	expect(mode._menu.visible and not wheel.is_open(), "C opens the car menu while driving")
	_key(KEY_C)
	expect(not mode._menu.visible and not wheel.is_open(), "C closes the car menu")
	# The made-up city has no jobs, so no phone of its own.
	mode._taxi._phone = JobPhone.new()
	mode._hud.add_child(mode._taxi._phone)
	_key(KEY_TAB)
	expect(mode._taxi.phone_open(), "Tab opens the phone")
	_key(KEY_TAB)
	expect(not mode._taxi.phone_open(), "Tab closes the phone")
	mode._taxi._phone.free()
	mode._taxi._phone = null
	_key(KEY_F)
	expect(mode._getting_out, "F gets out")
	mode._getting_out = false
	mode.stop()
	_key(KEY_C)
	expect(wheel.is_open(), "C opens the conditions wheel again after driving")
	top.free()


# Holds or releases a button in the engine's own input state.
func _hold(button: JoyButton, down: bool) -> void:
	var event := InputEventJoypadButton.new()
	event.button_index = button
	event.pressed = down
	Input.parse_input_event(event)
	Input.flush_buffered_events()


# The traffic hears where the car is, and a driver held up long enough toots.
func _test_traffic(mode: DriveMode, ground: Ground) -> void:
	mode._meet_traffic(0.1)
	expect(ground.met.size() == 6 and ground.met[0] == mode.car_position and ground.met[2] > ground.met[3],
		"the traffic is told where the car is")
	var waiting: DriveMode.ImpatientDrivers = mode._waiting
	waiting.calm()
	ground.held = PackedFloat32Array([1.0, 0.0, 6.0, 1.0])
	waiting.advance(1.0, false)
	expect(waiting.toots == 0, "nobody toots at once")
	ground.held[3] = 3.5
	waiting.advance(1.0, false)
	expect(waiting.toots == 1, "a driver held up toots")
	waiting.advance(1.0, false)
	expect(waiting.toots == 1, "and leaves a pause")
	waiting.advance(1.0, true)
	expect(waiting.toots == 0, "nobody toots at a truck at work")
	ground.held = PackedFloat32Array()


func _test_preparation(manager: Manager, ground: Ground) -> void:
	var simulation := SimulationNode.new()
	root.add_child(simulation)
	simulation.load_asset_packs(ProjectSettings.globalize_path("res://bootstrap/mods"), PackedStringArray(["vehicles"]))
	var old := ground.catalogue
	ground.catalogue = simulation.get_vehicle_catalogue()
	var mode := DriveMode.new()
	mode.simulation_node = ground
	mode.input_manager = manager
	manager.add_child(mode)
	mode.prepare()
	for frame in 300:
		await process_frame
		if mode._steps.is_empty() and mode._cars.is_empty():
			break
	var prepared := mode._resources.prepared(mode._look)
	expect(prepared != null and prepared.has_meta(DriveMode.VehicleResources.HAS_DRIVER_DOOR),
		"the selected close-up has its door facts before placement")
	mode.begin()
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	expect(mode._car.multimesh.mesh == prepared, "placement shows the prepared close-up")
	mode._open_menu(true)
	for frame in 600:
		await process_frame
		if mode._cars.is_empty():
			break
	expect(not process_frame.is_connected(mode._prepare_frame), "preparation stops when the queue drains")
	for pass_index in 2:
		for i in mode._resources.looks.size():
			var look: Dictionary = mode._resources.looks[i]
			if not DriveMode.CarMenu.offered(look):
				continue
			var ready := mode._resources.prepared(i)
			mode._show_car(i, 0)
			expect(ready != null and mode._car.multimesh.mesh == ready, "menu uses prepared look %d" % i)
			var body := mode._car.multimesh.mesh.surface_get_material(0) as ShaderMaterial
			expect(body.get_shader_parameter("paint_enabled") == look.paint, "livery keeps its own paint setting")
	# The phone's jobs pick the vehicle before it is shown.
	for i in mode._resources.looks.size():
		if DriveMode.CarMenu.offered(mode._resources.looks[i]) and i != mode._look:
			mode.stop()
			mode._look = i
			mode.start(Vector3.ZERO, 0.0)
			expect(mode._car.multimesh.mesh == mode._resources.prepared(i), "a vehicle picked for a job is the one driven: %d" % i)
	# The instance carries the place, so the upscaler never sees a node jump (RENDER-139).
	expect(mode._car.transform == Transform3D.IDENTITY and mode._car.top_level, "the car's node stands still")
	var previous := mode._car.multimesh.mesh
	mode.stop()
	ground.catalogue.revision += 1
	mode.begin()
	mode.start(Vector3.ZERO, 0.0)
	expect(mode._car.visible and mode._car.multimesh.mesh != previous
		and mode._car.multimesh.mesh.has_meta(DriveMode.VehicleResources.HAS_DRIVER_DOOR),
		"an immediate request after a pack change joins the new model")
	mode.stop()
	mode.free()
	ground.catalogue = old
	simulation.free()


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
	await _test_preparation(manager, ground)
	manager.add_child(mode)
	await process_frame

	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	expect(mode.is_driving(), "start drives")
	_drive(mode, 4.0, 1.0)
	expect(mode.speed > 10.0 and mode.car_position.z < -20.0, "accelerating drives along -Z")
	expect(absf(mode.car_position.x) < 0.01, "a straight wheel drives straight")
	var fast: float = mode.speed
	_drive(mode, 1.0, -1.0)
	expect(mode.speed < fast - 5.0 and mode.speed >= 0.0, "the brake slows")
	# A stop from 100 km/h: the brake, then the handbrake alone, and the rubber both leave.
	for hand in [false, true]:
		mode.start(Vector3.ZERO, 0.0)
		mode.set_process(false)
		mode._marks.clear()
		mode.speed = 100.0 / 3.6
		var took := 0.0
		while mode.speed > 0.5 and took < 5.0:
			mode.advance(STEP, 0.0 if hand else -1.0, 0.0, hand)
			took += STEP
		print("stop from 100 km/h: %.2f s, %.1f m, handbrake %s" % [took, -mode.car_position.z, hand])
		expect(took > 1.4 and took < (2.6 if hand else 2.0), "it stops hard, not at once (%.2f s)" % took)
		expect(mode._marks.multimesh.visible_instance_count > 10, "locked tyres mark the road")
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	mode._marks.clear()
	mode.speed = 20.0
	_drive(mode, 0.5, -0.4)
	expect(mode._marks.multimesh.visible_instance_count == 0, "a light brake leaves no rubber")
	_drive(mode, 4.0, -1.0)
	expect(mode.speed < -1.0, "the brake reverses from a stop")

	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	_drive(mode, 1.0, 1.0)
	_drive(mode, 0.7, 1.0, 1.0)
	expect(mode.heading > 0.1 and mode.car_position.x < -0.5, "full left turns left")

	# The gearbox works its way up with a dip in the pull at each change, and back down.
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	var highest_gear := 0
	var to_hundred := 0.0
	var pulled := true
	var changes := 0
	for i in 900:
		mode.advance(STEP, 1.0, 0.0)
		if mode.speed < 100.0 / 3.6:
			to_hundred += STEP
		if pulled and mode._gears.is_shifting():
			changes += 1
		pulled = not mode._gears.is_shifting()
		highest_gear = maxi(highest_gear, mode._gears.gear)
	print("gears: 100 km/h in %.1f s, gear %d and %d changes in 15 s, %d km/h" % [to_hundred, highest_gear, changes, mode.speed * 3.6])
	expect(to_hundred > 3.5 and to_hundred < 6.0, "100 km/h in about five seconds (%.1f)" % to_hundred)
	expect(highest_gear >= 5 and changes == highest_gear - 1, "each gear is taken once (%d, %d)" % [highest_gear, changes])
	_drive(mode, 6.0, -1.0)
	expect(mode._gears.gear == 0 and mode.speed < 0.0, "the brake ends in reverse gear")

	# The body squats, dives and leans on its springs, and comes to rest.
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	_drive(mode, 0.5, 1.0)
	expect(mode._body.y > 0.01, "it squats under power (%.3f)" % mode._body.y)
	_drive(mode, 2.0, 1.0)
	_drive(mode, 0.3, -1.0)
	expect(mode._body.y < -0.03, "it dives under the brakes (%.3f)" % mode._body.y)
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	mode.speed = 20.0
	_drive(mode, 0.6, 1.0, 1.0)
	var lean: float = mode._body.z
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	mode.speed = 20.0
	_drive(mode, 0.6, 1.0, -1.0)
	expect(absf(lean) > 0.04 and signf(lean) != signf(mode._body.z), "it leans out of a bend (%.3f, %.3f)" % [lean, mode._body.z])
	# Letting go of the stick, the tail swings past straight and settles.
	var past := 0.0
	for i in 90:
		mode.advance(STEP, 1.0, 0.0)
		past = maxf(past, mode.yaw_rate)
	print("weight: lean %.3f, the tail swings back at %.2f rad/s, rests at %.4f" % [lean, past, mode.yaw_rate])
	expect(past > 0.05 and past < 0.6 and absf(mode.yaw_rate) < 0.02, "the tail swings past and settles (%.2f, %.3f)" % [past, mode.yaw_rate])

	# With grip the car goes where it points; the handbrake in a bend makes it slide and mark the
	# road, the accelerator holds the drift, and letting go of everything ends it.
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	mode._marks.clear()
	_drive(mode, 2.5, 1.0)
	_drive(mode, 1.0, 1.0, 1.0)
	expect(absf(mode.slip_angle()) < 0.25 and mode.slide == 0.0, "grip holds (%.2f)" % mode.slip_angle())
	expect(mode._marks.multimesh.visible_instance_count == 0, "grip leaves no marks")
	for i in 30:
		mode.advance(STEP, 1.0, 1.0, true)
	expect(mode.slip_angle() > 0.4, "the handbrake slides the car (%.2f)" % mode.slip_angle())
	_drive(mode, 3.0, 1.0, 0.8)
	expect(mode.slip_angle() > 0.4 and mode.speed > 10.0, "the accelerator holds the drift (%.2f, %.1f m/s)" % [mode.slip_angle(), mode.speed])
	expect(mode._marks.multimesh.visible_instance_count > 100, "a drift marks the road")
	expect(mode._grooves.multimesh.visible_instance_count == 0, "a road takes no grooves")
	_drive(mode, 1.5, 1.0, -0.6)
	expect(mode.slip_angle() < -0.2, "the stick swings the drift over")
	_drive(mode, 1.5, 0.0)
	expect(absf(mode.slip_angle()) < 0.05 and mode.slide == 0.0, "the tyres bite again")
	# Gravel gives way under the accelerator alone, holds the slide, takes no rubber and stops a car later.
	mode.simulation_node.loose = true
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	mode._marks.clear()
	mode.speed = 20.0
	var fastest := 0.0
	for i in int(2.5 / STEP):
		mode.advance(STEP, 1.0, 1.0)
		fastest = maxf(fastest, mode.yaw_rate)
		if i == 14:
			expect(mode.yaw_rate > 0.8 and mode.heading < 0.3, "gravel turns in promptly, with weight (%.2f)" % mode.yaw_rate)
	expect(fastest < 1.9, "the nose does not leap (%.2f)" % fastest)
	expect(mode.travel > PI * 0.5, "and the car gets round the bend (%.2f)" % mode.travel)
	expect(mode.slide > 0.9 and mode.slip_angle() > 0.35 and mode.slip_angle() < 1.0, "gravel slides (%.2f)" % mode.slip_angle())
	_drive(mode, 2.0, 1.0, 1.0)
	expect(mode.slip_angle() < 1.0, "it does not spin (%.2f)" % mode.slip_angle())
	expect(mode._marks.multimesh.visible_instance_count == 0, "gravel takes no rubber")
	expect(mode._gravel_tracks.multimesh.visible_instance_count > 10, "a slide sweeps tracks in the gravel")
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	mode.speed = 20.0
	for i in int(0.6 / STEP):
		mode.advance(STEP, 0.0, 1.0, true)
	expect(mode.slip_angle() > 0.5, "the handbrake throws the tail round (%.2f)" % mode.slip_angle())
	_drive(mode, 0.4, 1.0, 0.5)
	expect(mode.slip_angle() > 0.45, "and the accelerator carries it (%.2f)" % mode.slip_angle())
	_drive(mode, 1.5, 0.0)
	expect(absf(mode.slip_angle()) < 0.05, "it straightens when let go (%.2f)" % mode.slip_angle())
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	_drive(mode, 0.5, 0.0)
	mode.speed = 100.0 / 3.6
	var loose_stop := 0.0
	while mode.speed > 0.5 and loose_stop < 6.0:
		mode.advance(STEP, -1.0, 0.0)
		loose_stop += STEP
	expect(loose_stop > 2.3 and loose_stop < 3.6, "gravel stops a car later (%.2f s)" % loose_stop)
	mode.simulation_node.loose = false
	# A ditch across the way takes speed at any pace; a kerb of 12 cm takes none.
	var level: Callable = mode.simulation_node.top
	for pace: float in [8.0, 14.0, 22.0]:
		var left := []
		for profile: Callable in [
				func(at: Vector2) -> float: return -0.6 * smoothstep(20.0, 21.45, -at.y) * (1.0 - smoothstep(21.95, 22.8, -at.y)),
				func(at: Vector2) -> float: return 0.12 * float(-at.y > 20.0), level]:
			mode.simulation_node.top = profile
			mode.start(Vector3.ZERO, 0.0)
			mode.set_process(false)
			mode.advance(STEP, 0.0, 0.0)
			mode.speed = pace
			while mode.car_position.z > -30.0 and mode.speed > 1.0:
				mode.advance(STEP, 0.15, 0.0)
			left.append(mode.speed)
		expect(left[0] < left[2] * 0.88 and left[0] > left[2] * 0.4, "a ditch takes speed (%s)" % [left])
		expect(left[1] > left[2] * 0.97, "a kerb takes none (%s)" % [left])
	mode.simulation_node.top = level
	# On sand the wheels press grooves, sliding or not, and no rubber stays there. In a straight line
	# the rear wheels roll over the front ones' grooves.
	mode.simulation_node.kind = "beach"
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	mode._marks.clear()
	mode._grooves.clear()
	_drive(mode, 2.0, 1.0)
	var pressed: int = mode._grooves.multimesh.visible_instance_count
	expect(pressed > 10 and pressed % 2 == 0, "two grooves in the sand (%d pieces)" % pressed)
	for i in 40:
		mode.advance(STEP, 1.0, 1.0, true)
	expect(mode._grooves.multimesh.visible_instance_count > pressed, "a slide ploughs the sand")
	expect(mode._marks.multimesh.visible_instance_count == 0, "no rubber on sand")
	mode.simulation_node.kind = "road"
	var turned: Array[float] = []
	for step: float in [1.0 / 30.0, 1.0 / 120.0]:
		mode.start(Vector3.ZERO, 0.0)
		mode.set_process(false)
		for i in roundi(2.0 / step):
			mode.advance(step, 1.0, 0.0)
		for i in roundi(0.8 / step):
			mode.advance(step, 1.0, 1.0, true)
		turned.append(mode.heading)
	expect(absf(angle_difference(turned[0], turned[1])) < 0.1, "the frame rate does not change it %s" % [turned])

	# Full lock turns the car a quarter in a second and a half at town speeds and still bites on a
	# highway, nose first.
	for town: Array in [[14.0, 1.6], [28.0, 2.3], [42.0, 3.0]]:
		mode.start(Vector3.ZERO, 0.0)
		mode.set_process(false)
		mode.speed = town[0]
		var taken := 0.0
		while absf(mode.travel) < PI / 2.0 and taken < 5.0:
			mode.advance(STEP, 1.0, 1.0)
			taken += STEP
		print("turn: 90 degrees from %d km/h in %.2f s, slip %.0f, %d km/h after" % [town[0] * 3.6, taken, rad_to_deg(mode.slip_angle()), mode.speed * 3.6])
		expect(taken < town[1], "a quick quarter turn from %d m/s (%.2f s)" % [town[0], taken])

	# A building stops the car where its walls stand; its paved yard and its canopy do not.
	var hall := Buildings.new()
	hall.name = "Buildings"
	root.add_child(hall)
	var shape := SurfaceTool.new()
	for box: Array in [[Vector3(6.0, 4.0, 10.0), Vector3(0.0, 2.0, 0.0)], [Vector3(30.0, 0.2, 30.0), Vector3(0.0, 0.1, 0.0)], [Vector3(12.0, 0.3, 28.0), Vector3(0.0, 3.5, 0.0)]]:
		var piece := BoxMesh.new()
		piece.size = box[0]
		shape.append_from(piece, 0, Transform3D(Basis.IDENTITY, box[1]))
	hall.lod_renderer.meshes = [[shape.commit()]]
	var pose := Transform3D(Basis(Vector3.UP, PI / 2.0), Vector3(0.0, 0.0, -40.0))
	for row in 3:
		for column in 3:
			ground.part.append(pose.basis[column][row])
		ground.part.append(pose.origin[row])
	ground.part.append_array([0.0, 0.0])
	mode._obstacles.prepare_near(ground, self, Vector2.ZERO)
	mode._obstacles.prepare_cuts(ground, Time.get_ticks_usec() + 100000)
	expect(mode._obstacles._cuts.size() == 1, "the hall's bumper outline is ready before placement")
	for start_speed: float in [0.0, 49.0]:
		mode.start(Vector3.ZERO, 0.0)
		mode.set_process(false)
		mode.speed = start_speed
		var deepest := 0.0
		for i in 300:
			mode.advance(1.0 / 20.0, 1.0, 0.0)
			deepest = minf(deepest, mode.car_position.z)
		expect(deepest < -33.5 and deepest > -35.5, "the wall stops the car, not the yard (%.1f)" % deepest)
	ground.part.clear()

	# Every hedge of a square stops the car, softer than a wall, and shakes.
	for x: float in [-40.0, -20.0, 0.0]:
		ground.hedges.append_array([x, 0.0, -30.0, 0.0, 12.0, 0.0])
	mode.start(Vector3(0.0, 0.0, 0.0), 0.0)
	mode.set_process(false)
	var into_hedge := 0.0
	var shaken := 0.0
	for i in 300:
		mode.advance(STEP, 1.0, 0.0)
		into_hedge = minf(into_hedge, mode.car_position.z)
		shaken = maxf(shaken, mode._hedge_push.length())
	expect(into_hedge > -28.5 and into_hedge < -25.0, "a hedge stops the car (%.1f)" % into_hedge)
	expect(shaken > 0.2, "a hedge shakes (%.2f)" % shaken)
	ground.hedges.clear()

	# A wall across the way stops the car, one along the way is scraped, a sign falls.
	var obstacles: DriveMode.DriveObstacles = mode._obstacles
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	obstacles._add(obstacles._box(Vector2(0.0, -30.0), Vector2(8.0, 0.0), Vector2(0.0, 0.5), 0.0), obstacles._key(Vector2(0.0, -30.0)))
	var nearest := 0.0
	for i in 300:
		mode.advance(STEP, 1.0, 0.0)
		nearest = minf(nearest, mode.car_position.z)
	expect(nearest > -28.0 and nearest < -25.0, "a wall stops the car (%.1f)" % nearest)
	mode.start(Vector3.ZERO, 0.15)
	mode.set_process(false)
	obstacles._add(obstacles._box(Vector2(-4.0, -40.0), Vector2(0.0, 40.0), Vector2(0.5, 0.0), 0.0), obstacles._key(Vector2.ZERO))
	for z in range(-3, 1):
		obstacles._cells.get_or_add(Vector2i(-1, z), []).append(obstacles._cells[Vector2i.ZERO + Vector2i(0, -1)][0])
	_drive(mode, 3.0, 1.0)
	expect(mode.car_position.x > -3.2 and mode.speed > 10.0 and absf(mode.heading) < 0.1,
		"a wall alongside is scraped (%.1f, %.1f m/s)" % [mode.car_position.x, mode.speed])
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	var post := obstacles._circle(Vector2(0.0, -20.0), 0.1, 0.0)
	post.sign_at = [Vector2i.ZERO, 0, 0]
	obstacles._add(post, obstacles._key(post.centre))
	_drive(mode, 4.0, 1.0)
	expect(mode.car_position.z < -40.0, "a sign does not stop the car")

	# A deck 5 m up across the road from z -20 to -30: the car stays on the road under it.
	ground.top = func(at: Vector2) -> float: return 5.0 if at.y < -20.0 and at.y > -30.0 else 0.0
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	var highest := 0.0
	for i in 480:
		mode.advance(STEP, 1.0, 0.0)
		highest = maxf(highest, mode.car_position.y)
	expect(mode.car_position.z < -30.0 and highest < 0.2, "a deck overhead lifts nothing (%.2f)" % highest)

	# A kerb is climbed, and a 3 m drop is a fall that ends on the ground below.
	ground.top = func(at: Vector2) -> float: return 0.12 if at.y > -30.0 and at.y < -15.0 else (0.0 if at.y > -15.0 else -3.0)
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	_drive(mode, 6.0, 1.0)
	expect(absf(mode.car_position.y + 3.0) < 0.05, "the car lands below a drop (%.2f)" % mode.car_position.y)

	ground.top = func(at: Vector2) -> float: return 0.0 if at.y > -20.0 else -4.0
	ground.water = func(at: Vector2) -> float: return NAN if at.y > -20.0 else 0.5
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	_drive(mode, 5.0, 1.0)
	expect(mode.car_position.z > -20.5, "deep water stops the car")

	_hold(JOY_BUTTON_A, true)
	var stick := InputEventJoypadMotion.new()
	stick.axis = JOY_AXIS_LEFT_X
	stick.axis_value = -1.0
	Input.parse_input_event(stick)
	Input.flush_buffered_events()
	expect(mode._pedal([0]) == 1.0, "the bottom button accelerates")
	expect(mode._turn([0]) > 0.9, "the stick left steers left")
	_hold(JOY_BUTTON_X, true)
	expect(mode._pedal([0]) == -1.0, "the left button brakes")
	_hold(JOY_BUTTON_X, false)
	_hold(JOY_BUTTON_RIGHT_SHOULDER, true)
	expect(mode._handbrake_held([0]), "the right shoulder is the handbrake")
	_hold(JOY_BUTTON_RIGHT_SHOULDER, false)
	_hold(JOY_BUTTON_A, false)
	# The right stick held to the left looks left and stays there; let go, the view comes back.
	var look := InputEventJoypadMotion.new()
	look.axis = JOY_AXIS_RIGHT_X
	look.axis_value = -1.0
	Input.parse_input_event(look)
	Input.flush_buffered_events()
	for i in 6:
		mode._look_with_stick([0] as Array[int], STEP)
	expect(mode._look_yaw > 0.0 and mode._look_yaw < 0.15, "it sets off gently (%.3f)" % mode._look_yaw)
	for i in 150:
		mode._look_with_stick([0] as Array[int], STEP)
	var held: float = mode._look_yaw
	for i in 200:
		mode._look_with_stick([0] as Array[int], STEP)
	expect(held > 1.5 and absf(mode._look_yaw - held) < 0.05, "a held stick holds the view (%.2f, %.2f)" % [held, mode._look_yaw])
	look.axis_value = 0.0
	Input.parse_input_event(look)
	Input.flush_buffered_events()
	for i in 180:
		mode._look_with_stick([0] as Array[int], STEP)
	expect(absf(mode._look_yaw) < 0.02, "a released stick looks ahead")

	# Held up, it looks up past the horizon, wider.
	look.axis = JOY_AXIS_RIGHT_Y
	look.axis_value = -1.0
	Input.parse_input_event(look)
	Input.flush_buffered_events()
	for i in 240:
		mode._look_with_stick([0] as Array[int], STEP)
		mode._follow(STEP)
	var up: PackedFloat32Array = mode._camera().get_view_state()
	expect(up[4] <= mode.HIGHEST_PITCH + 0.01 and mode._camera().fov < 65.0,
		"only someone on foot looks up (%.2f, %.0f deg)" % [up[4], mode._camera().fov])
	var eye: Vector3 = mode._camera().global_position
	expect(eye.y > 0.5 and eye.distance_to(mode.car_position) < 20.0, "from over the ground behind the car %s" % eye)
	look.axis_value = 0.0
	Input.parse_input_event(look)
	Input.flush_buffered_events()
	for i in 240:
		mode._look_with_stick([0] as Array[int], STEP)

	# A car placed on the map's very edge can drive in, not out.
	ground.top = func(_at: Vector2) -> float: return 0.0
	ground.water = func(_at: Vector2) -> float: return NAN
	mode.start(Vector3(0.0, 0.0, 1999.0), 0.0)
	mode.set_process(false)
	_drive(mode, 3.0, 1.0)
	expect(mode.car_position.z < 1990.0, "a car on the edge drives in")
	mode.start(Vector3(0.0, 0.0, 1999.0), PI)
	mode.set_process(false)
	_drive(mode, 3.0, 1.0)
	expect(mode.car_position.z < 1999.5, "the edge stops the way out")

	# In deep water the menu holds no wheels and no helicopter: they would stand on the bed.
	mode.start_on_foot(Vector3(0.0, 0.0, 0.0), 0.0)
	mode.set_process(false)
	mode._fill_menu()
	var first: int = mode._resources.looks.size() + mode.WalkerBody.PEOPLE.size()
	mode._open_menu(true)
	expect(mode._menu._rows[first].visible and mode._menu._rows[first + 1].visible, "on land everything can be chosen")
	mode._open_menu(true)
	ground.water = func(_at: Vector2) -> float: return 3.0
	mode._open_menu(true)
	expect(not mode._menu._rows[first].visible and not mode._menu._rows[first + 1].visible and mode._menu._rows[first + 2].visible,
		"in the lake only what floats or swims")
	mode._choose(first + 1, 0)
	expect(not mode._rides, "the e-scooter stays ashore")
	mode._menu.visible = false
	ground.water = func(_at: Vector2) -> float: return NAN

	# The menu on the top button: down moves to the next car, left and right through its paints,
	# and the press that closes it does not accelerate.
	var paints := PackedColorArray([Color.RED, Color.BLUE, Color.WHITE])
	var tiers := PackedStringArray(["res://none/a.glb"])
	var looks := [
		{"id": "vehicle.civil.one", "model": 0, "paint": true, "palette": paints, "tiers": tiers, "albedo": "one_albedo_plain.png", "is_truck": false, "closeup": {"mesh": "a"}},
		{"id": "vehicle.utility.van", "model": 2, "paint": true, "palette": paints, "tiers": tiers, "albedo": "van_albedo_plain.png", "is_truck": false, "closeup": {}},
		{"id": "vehicle.utility.two", "model": 1, "paint": false, "palette": paints, "tiers": tiers, "albedo": "two_albedo_haulier.png", "is_truck": true, "closeup": {}},
	]
	mode._menu.chosen.disconnect(mode._choose)
	mode._menu.fill(looks, 0, 0)
	_press(mode, JOY_BUTTON_Y)
	expect(mode._menu.visible, "the top button opens the menu")
	expect(mode._menu.position.y >= (mode.TaxiHud.EDGE + mode.TaxiHud.TOTAL_HEIGHT) * mode.UIStyle.ui_scale(), "the menu keeps clear of the money")
	_press(mode, JOY_BUTTON_DPAD_LEFT)
	expect(mode._menu.paint == 2, "left steps the paint round")
	_press(mode, JOY_BUTTON_DPAD_DOWN)
	expect(mode._menu.look == 2 and mode._menu.paint == 0, "down picks the next car, past one with no close-up")
	_press(mode, JOY_BUTTON_DPAD_RIGHT)
	expect(mode._menu.paint == 0, "a livery has no paints")
	_hold(JOY_BUTTON_A, true)
	_press(mode, JOY_BUTTON_A)
	expect(not mode._menu.visible and mode._pedal([0]) == 0.0, "closing does not accelerate")
	_hold(JOY_BUTTON_A, false)
	mode._pedal([0])
	_hold(JOY_BUTTON_A, true)
	expect(mode._pedal([0]) == 1.0, "the next press does")
	_press(mode, JOY_BUTTON_DPAD_LEFT)
	expect(mode._indicators == DriveMode.INDICATOR_LEFT, "left on the pad indicates left")

	_test_tunnel(mode, ground)
	_test_ground(mode, ground)
	_test_cars(mode)
	_test_bins(mode, ground)
	expect(not DriveMode.SceneLighting.window_spill, "driving draws no window spill")
	_test_traffic(mode, ground)
	_test_keyboard(mode)
	mode.start(Vector3.ZERO, 0.0)
	mode.set_process(false)
	mode.stop()
	expect(ground.met.is_empty(), "a car put away is out of the traffic's way")
	expect(not mode.is_driving() and not mode._car.visible, "stop puts the car away")
	expect(DriveMode.SceneLighting.window_spill, "the map view draws window spill again")
	print("drive_mode_test: %s" % ("OK" if failures == 0 else "%d failures" % failures))
	quit(1 if failures else 0)

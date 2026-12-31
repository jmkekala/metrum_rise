# SPDX-License-Identifier: GPL-3.0-or-later

## A click on a moving car inspects it: a card at the left edge shows its trip and can be
## dragged without taking the keyboard, the route is drawn from the car to where it
## ends, and the camera follows its drawn position while zoom and orbit change. Panning with
## WASD, or a building link (which also opens the building's inspector), stops the follow but
## keeps the inspection until Follow. Esc or a click on empty ground ends the inspection with
## the camera left where it was. A Building Inspector window, clicked or not, leaves WASD to
## the camera too. Each inspection's start is logged once on `events`, also when the core is busy
## at the click.
extends SceneTree

const InputManager := preload("res://scripts/core/input_manager.gd")
const InspectorScript := preload("res://scripts/renderers/agent_inspector.gd")
const BuildingInspector := preload("res://scripts/ui/building_inspector.gd")
const WORLD_M := 5120.0
const TIMEOUT_FRAMES := 600
# The car's road and speed. The car drives in real time (at most 50 km/h at 1x) while a loaded
# machine stretches the test's steps, so on a short road it reached the end, and left the city,
# before the test paused it (`UI-17`). In the gate's limit of 300 s a test it drives at most
# 4.2 km: on this road it cannot arrive within the test.
const ROAD := [Vector3(-2200, 0, 0), Vector3(2200, 0, 0)]
const DRIVE_SPEED := 1.0
# The follow is watched this long, and on until the car has taken the camera FOLLOW_M along: a
# loaded machine may leave the simulation thread little of the time.
const FOLLOW_S := 1.5
const FOLLOW_M := 5.0
const FOLLOW_TIMEOUT_S := 60.0
# How long the camera must stay where it was left while the car drives on.
const SETTLE_S := 0.3
# The window refreshes four times a second.
const PANEL_WAIT_S := 0.3
const UIStyle := preload("res://scripts/ui/ui_style.gd")
const DriveTaxi := preload("res://scripts/tools/drive_taxi.gd")

## Stands in for the building inspector, which a click that misses every agent reaches.
class BuildingInspectorStub extends Node:
	var clicks := 0
	var last := {}
	func try_inspect(world_pos: Vector3, screen_pos: Vector2, toggle := true, _click := true) -> bool:
		clicks += 1
		last = {"world_pos": world_pos, "screen_pos": screen_pos, "toggle": toggle}
		return false
	func is_inspecting() -> bool:
		return false
	func close_window() -> void:
		pass

## The simulation node the inspector reads, its core busy for the first `busy_reads` reads of the
## inspection: they answer as `get_agent_inspection` does then, without `active` (`UI-17`).
class BusySimulation extends Node:
	var real: Node
	var busy_reads := 0
	func pick_debug_agent(pos: Vector3, radius_m: float) -> int:
		return real.pick_debug_agent(pos, radius_m)
	func pick_service_vehicle(pos: Vector3, radius_m: float) -> Dictionary:
		return real.pick_service_vehicle(pos, radius_m)
	func get_agent_inspection(render_id: int) -> Dictionary:
		if busy_reads > 0:
			busy_reads -= 1
			return {}
		return real.get_agent_inspection(render_id)
	func get_agent_route_lines(render_id: int) -> Dictionary:
		return real.get_agent_route_lines(render_id)
	func clear_agent_inspection() -> void:
		real.clear_agent_inspection()

var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	root.size = Vector2i(1600, 900)
	var host := Node3D.new()
	host.name = "Main"
	root.add_child(host)
	var simulation := SimulationNode.new()
	simulation.name = "SimulationNode"
	host.add_child(simulation)
	_expect(simulation.create_blank_world(WORLD_M, WORLD_M, 8.0, 0.0), "fixture world must be created")
	var camera := CameraNode.new()
	camera.name = "CameraNode"
	host.add_child(camera)
	camera.current = true
	var inspector := InspectorScript.new()
	inspector.name = "AgentInspector"
	host.add_child(inspector)
	var buildings := BuildingInspectorStub.new()
	host.add_child(buildings)
	# Attach the script after entering the tree to skip gameplay construction in _ready().
	var input := Node.new()
	host.add_child(input)
	input.set_script(InputManager)
	input.simulation_node = simulation
	input.building_inspector = buildings
	input.agent_inspector = inspector
	# What input_manager's _ready() does: Godot enables input callbacks only at ready.
	input.process_priority = input.CAMERA_INPUT_PROCESS_PRIORITY
	camera.process_priority = input.CAMERA_SETTLE_PROCESS_PRIORITY
	inspector.building_requested.connect(input._on_agent_building_requested)
	input.set_process(true)
	input.set_process_input(true)
	input.set_process_unhandled_input(true)

	await _add_road(simulation, ROAD)
	var render_id: int = simulation.spawn_debug_car(ROAD[0], ROAD[1])
	_expect(render_id >= 0, "the debug car must find the road")
	simulation.set_simulation_speed(DRIVE_SPEED)
	camera.focus_on(ROAD[0], 40.0)
	var first_seq: int = MetrumDebug.read_since(0, 0)["last_seq"]

	# Click where the car is drawn, through the same handler a mouse click reaches. Paused, so
	# the car is where it is drawn. A spawned car is drawn before the simulation thread has
	# ticked it onto its lane, where a click finds it, so the test waits until it has moved
	# (`DEBUG-07`).
	var spawned := await _drawn_car(simulation, render_id)
	_expect(spawned != Vector3.INF, "the car must be drawn")
	_expect(await _moved_car(simulation, render_id, spawned), "the car must drive")
	var car := await _paused_car(simulation, render_id)
	_expect(car != Vector3.INF, "the paused car must be drawn where it is")
	# Off the screen centre, so the window placement depends on where the click was.
	camera.focus_on(car + Vector3(30.0, 0.0, 15.0), 40.0)
	var click := camera.unproject_position(car)
	await _click(simulation, camera, input, click, func() -> bool: return inspector.render_id == render_id)
	_expect(inspector.render_id == render_id, "a click on the car must inspect it, got %d" % inspector.render_id)
	_expect(buildings.clicks == 0, "a click on a car must not reach the building inspector")
	# The follow starts at the first refresh the core answers, the next frame if it is busy.
	_expect(await _eventually(func() -> bool: return camera.is_following()), "inspecting must start the camera follow")

	await _frames(5)
	var details: Dictionary = await _inspection(simulation, render_id)
	_expect(details.get("active", false) and details["mode"] == "car", "the inspection must describe a car: %s" % details)
	_expect(details.get("state") in ["on a road", "in a junction"], "the car must be on the road: %s" % details.get("state"))
	_expect(details["destination"].is_empty() and details["home"].is_empty(), "the debug car has no buildings")
	_expect(int(details["path_length"]) >= 2 and int(details["lane"]) >= 0, "the car must have a path and a lane: %s" % details)
	var panel = inspector.panel()
	var name := DriveTaxi.name_of(render_id, details["figure"])
	_expect(panel is Window and panel.visible and panel.title_text() == name, "the card must name them: %s" % panel.title_text())
	_expect(panel.position.x < 20 and panel.position.y >= UIStyle.WINDOW_TOP_MARGIN, "the card must open at the left edge: %s" % panel.position)
	_expect(panel.position.y + panel.size.y < root.size.y - UIStyle.WINDOW_BOTTOM_MARGIN, "the card must stay clear of the menu below")
	_expect(not panel.has_focus(), "the window must not take the keyboard")
	_expect(panel.subtitle_text() == "By car", "the card must say how they travel: %s" % panel.subtitle_text())
	_expect(details.get("last_failure", null) == "" and not details.has("trouble") and panel.trouble_text().is_empty(), "a car that has not failed must show no trouble")
	_check_card(panel, details)
	_expect(int(details.get("age", 0)) == -1 and int(details.get("education", 0)) == -1 and panel.link("School") == null, "a car has no age and no school")
	panel.show_agent(details.merged({"age": 19, "education": 1, "school": {"id": 3, "name": "Town University"}}, true), {})
	_expect(panel.link("School") != null and panel.link("School").text == "Town University", "a student's school must be a link")
	_check_illness(panel, details)
	panel.show_agent(details, inspector.last_route)

	var route: Dictionary = await _route_lines(simulation, render_id)
	var points: PackedVector3Array = route.get("points", PackedVector3Array())
	_expect(inspector.vertex_count == points.size() * 3 and points.size() >= 2, "the overlay must draw the route as a ribbon, %d vertices for %d points" % [inspector.vertex_count, points.size()])
	if points.size() >= 2:
		var at: Vector3 = details["position"]
		_expect(Vector2(points[0].x, points[0].z).distance_to(Vector2(at.x, at.z)) < 0.01, "the route must start at the car")
		# Before the dead-end marker (six points) the last lane ends at the far end of the road.
		var last_lane := points[points.size() - 7]
		_expect(Vector2(last_lane.x, last_lane.z).distance_to(Vector2(ROAD[1].x, ROAD[1].z)) < 15.0, "the route must reach the far end: %s" % last_lane)
	var remaining := float(route.get("remaining_m", 0.0))
	var left := float(ROAD[1].x) - float(details["position"].x)
	_expect(left > 0.0 and absf(remaining - left) < 15.0, "the remaining route must be the rest of the road: %.1f m of %.1f" % [remaining, left])

	# The player drags the card by its title; it has one size.
	var moved_from: Vector2i = panel.position
	await _drag(Vector2(panel.position) + Vector2(60.0, 24.0), Vector2(70.0, 40.0))
	_expect(panel.position == moved_from + Vector2i(70, 40), "the title must move the card: %s -> %s" % [moved_from, panel.position])
	_expect(panel.unresizable, "the card must have one size")
	_expect(not panel.has_focus(), "using the card must not take the keyboard")

	# Links: the debug car has no buildings, so show a home for it, as the refresh would.
	await create_timer(PANEL_WAIT_S).timeout
	_expect(panel.link("Home") == null and panel.link("Work") == null and panel.link("Going to") == null, "a missing building must have no row")
	var home := Vector3(120.0, 0.0, 80.0)
	panel.show_agent(details.merged({"home": {"id": 7, "kind": "residential", "profile": "house", "name": "Yellow House", "position": home}}, true), {})
	_expect(panel.link("Home").text == "Yellow House", "a home must be a link")
	panel.link("Home").pressed.emit()
	_expect(not camera.is_following() and panel.follow_offered(), "a link must stop the follow and offer Follow")
	_expect(Vector2(camera.get_focus_position().x, camera.get_focus_position().z) == Vector2(home.x, home.z), "a link must take the camera to the building")
	_expect(buildings.last.get("world_pos") == home and buildings.last.get("toggle") == false, "a link must open the building's inspector without toggling it: %s" % buildings.last)
	var building_window: Vector2 = buildings.last.get("screen_pos", Vector2.ZERO)
	_expect(is_equal_approx(building_window.x, panel.position.x + panel.size.x), "the building window must go beside the agent window")
	await create_timer(SETTLE_S).timeout
	_expect(Vector2(camera.get_focus_position().x, camera.get_focus_position().z) == Vector2(home.x, home.z), "the camera must stay on the building")
	_expect(inspector.is_active(), "a link must keep the inspection")
	panel.find_child("FollowButton", true, false).pressed.emit()
	_expect(await _eventually(func() -> bool: return camera.is_following() and not panel.follow_offered()), "Follow must resume following")
	_expect(camera.get_focus_position().distance_to(details["position"]) < 0.5, "Follow must bring the camera back to the car")

	# Moving: the pivot is on the car's drawn position each frame; zoom and orbit still work.
	simulation.set_simulation_speed(DRIVE_SPEED)
	var start: Vector3 = camera.get_focus_position()
	var distance := camera.global_position.distance_to(start)
	var compared := 0
	var on_target := 0
	var worst := 0.0
	var steps := [false, false]
	var began_ms := Time.get_ticks_msec()
	var last_ms := began_ms
	while Time.get_ticks_msec() - began_ms < FOLLOW_S * 1000.0 or (camera.get_focus_position().distance_to(start) <= FOLLOW_M
			and Time.get_ticks_msec() - began_ms < FOLLOW_TIMEOUT_S * 1000.0):
		# The agent renderer smooths and records each car's drawn pose once a frame.
		var now_ms := Time.get_ticks_msec()
		simulation.smooth_car_render_data(simulation.get_car_render_data(), (now_ms - last_ms) / 1000.0)
		last_ms = now_ms
		await process_frame
		# Empty while the core is busy; the inspector skips such frames too.
		var now: Dictionary = simulation.get_agent_inspection(render_id)
		if now.has("drawn_position"):
			compared += 1
			var off := camera.get_focus_position().distance_to(now["drawn_position"])
			worst = maxf(worst, off)
			on_target += 1 if off < 0.01 else 0
		var elapsed_s := (Time.get_ticks_msec() - began_ms) / 1000.0
		if elapsed_s > 0.3 and not steps[0]:
			steps[0] = true
			# A real wheel notch over the world, with the window open.
			for notch in 2:
				await _wheel_up(_outside(panel))
			_expect(camera.global_position.distance_to(camera.get_focus_position()) < distance - 1.0, "the wheel must still zoom while following")
		if elapsed_s > 0.6 and not steps[1]:
			steps[1] = true
			var before := camera.global_position - camera.get_focus_position()
			camera.orbit(Vector2(120.0, 0.0))
			var after := camera.global_position - camera.get_focus_position()
			_expect(before.angle_to(after) > 0.1, "orbit must still work while following")
	_expect(compared >= 10, "the car must be drawn while followed, %d frames" % compared)
	_expect(on_target >= compared * 0.8 and worst < 2.5, "the pivot must sit on the drawn car: %d of %d frames, worst %.3f m" % [on_target, compared, worst])
	_expect(camera.get_focus_position().distance_to(start) > FOLLOW_M, "the camera must move with the car")

	# WASD takes the camera back: the follow stops, the inspection, window and route stay.
	var pan_from := camera.get_focus_position()
	await _hold_key(KEY_D, 0.2)
	_expect(not camera.is_following() and panel.follow_offered(), "panning must stop the follow and offer Follow")
	_expect(inspector.is_active() and panel.visible and inspector.vertex_count > 0, "panning must keep the inspection")
	var panned_to := camera.get_focus_position()
	_expect(panned_to.distance_to(pan_from) > 1.0, "WASD must pan the camera")
	await create_timer(SETTLE_S).timeout
	panned_to = camera.get_focus_position()
	await create_timer(SETTLE_S).timeout
	_expect(camera.get_focus_position() == panned_to, "the camera must stay put after braking while the car drives on")
	panel.find_child("FollowButton", true, false).pressed.emit()
	_expect(await _eventually(func() -> bool: return camera.is_following() and not panel.follow_offered()), "Follow must resume after panning")
	var following_now: Dictionary = await _inspection(simulation, render_id)
	_expect(camera.get_focus_position().distance_to(following_now.get("drawn_position", following_now.get("position", Vector3.INF))) < 5.0, "Follow must bring the camera back to the car")

	# Esc reaches the game with the window open and ends it; the camera stays where it is while
	# the car drives on.
	var esc := InputEventKey.new()
	esc.keycode = KEY_ESCAPE
	esc.pressed = true
	root.push_input(esc)
	await process_frame
	_expect(not inspector.is_active() and not camera.is_following(), "Esc must end the inspection and the follow")
	_expect(inspector.vertex_count == 0 and not panel.visible, "ending must clear the route and hide the panel")
	_expect(not (await _inspection(simulation, render_id)).get("active", true), "Rust must drop the selection")
	var resting := camera.get_focus_position()
	await create_timer(SETTLE_S).timeout
	_expect(camera.get_focus_position() == resting, "the camera must stay put after the inspection")
	camera.pan(Vector3(1.0, 0.0, 0.0), 1.0)
	await process_frame
	await process_frame
	_expect(camera.get_focus_position() != resting, "pan must work again")

	# A click on empty ground ends an inspection and still reaches the building inspector.
	car = await _paused_car(simulation, render_id)
	_expect(car != Vector3.INF, "the paused car must be drawn where it is")
	camera.focus_on(car, 40.0)
	# The first inspection logged its start once, by the time its details were read above.
	_expect(_start_lines(first_seq, render_id) == 1, "starting must log the agent on events, once: %d lines" % _start_lines(first_seq, render_id))
	# This one starts while the core is busy, as a click between two frames of a loaded machine
	# may: its start is logged with the first refresh the core answers.
	var busy := BusySimulation.new()
	busy.real = simulation
	busy.busy_reads = 3
	host.add_child(busy)
	inspector.simulation_node = busy
	await _click(simulation, camera, input, camera.unproject_position(car), func() -> bool: return inspector.is_active())
	_expect(inspector.is_active(), "the car must be inspected again")
	_expect(busy.busy_reads > 0 and _start_lines(first_seq, render_id) == 1, "a busy core has no details to log yet")
	var left_at := moved_from + Vector2i(70, 40)
	_expect(await _eventually(func() -> bool: return panel.visible) and panel.position == left_at, "the card must stay where the player put it: %s" % panel.position)
	_expect(await _eventually(func() -> bool: return _start_lines(first_seq, render_id) == 2), "a start on a busy core must log the agent once the core answers")
	await _frames(5)
	_expect(_start_lines(first_seq, render_id) == 2, "each start must log the agent once: %d lines" % _start_lines(first_seq, render_id))
	var building_clicks := buildings.clicks
	await _click(simulation, camera, input, camera.unproject_position(car + Vector3(0.0, 0.0, 30.0)), func() -> bool: return buildings.clicks > building_clicks)
	_expect(not inspector.is_active() and buildings.clicks == 2 and buildings.last.get("toggle") == true, "a click beside the road must end the inspection and inspect buildings")

	# A real Building Inspector window: open or clicked, it leaves the camera keys to the game.
	var real_buildings := BuildingInspector.new()
	host.add_child(real_buildings)
	var real_window: Window = real_buildings._create_window_entry("fixture")["window"]
	real_window.position = Vector2i(200, 200)
	real_window.show()
	await process_frame
	_expect(not real_window.has_focus(), "an open building window must not take the keyboard")
	await _drag(Vector2(real_window.position) + Vector2(40.0, 40.0), Vector2.ZERO)
	await process_frame
	_expect(not real_window.has_focus(), "a clicked building window must hand the keyboard back")
	var before_wasd := camera.get_focus_position()
	await _hold_key(KEY_D, 0.2)
	_expect(camera.get_focus_position().distance_to(before_wasd) > 1.0, "WASD must move the camera with a building window open")

	var events := _event_lines(first_seq)
	_expect(events.any(func(line: String) -> bool: return line.begins_with("agent inspection: agent %d " % render_id) and line.contains(", car")), "starting must log the agent on events")

	_check_service_card(panel)

	simulation.set_simulation_speed(0.0)
	host.queue_free()
	await process_frame
	print("Agent inspector tests: %d failures" % _failures)
	quit(0 if _failures == 0 else 1)

# What the card says of a whole trip, from the same dictionaries Rust fills.
func _check_card(panel: Window, details: Dictionary) -> void:
	var building := func(id: int, kind: String, called: String) -> Dictionary:
		return {"id": id, "kind": kind, "profile": "", "name": called, "position": Vector3.ZERO}
	var home: Dictionary = building.call(1, "residential", "Yellow House")
	var work: Dictionary = building.call(2, "office", "Office Block")
	var shop: Dictionary = building.call(3, "commercial", "Grocery Store")
	var trip := details.merged({"home": home, "work": work, "destination": shop, "path_index": 1, "path_length": 5}, true)
	panel.show_agent(trip, {"remaining_m": 800.0})
	_expect(panel.link("Going to").text == "Grocery Store" and panel.distance_text() == "800 m", "the card must say where to and how far: %s" % panel.distance_text())
	_expect(absf(panel.progress() - 0.2) < 0.01, "the line must start at what is behind them: %f" % panel.progress())
	panel.show_agent(trip, {"remaining_m": 500.0})
	_expect(absf(panel.progress() - 0.5) < 0.01, "the line must follow them: %f" % panel.progress())
	panel.show_agent(trip, {"remaining_m": 600.0})
	_expect(absf(panel.progress() - 0.5) < 0.01, "the line must never go back: %f" % panel.progress())
	_expect(panel.link("Home").text == "Yellow House" and panel.link("Work").text == "Office Block", "home and work must be named")
	var tall: int = panel.size.y
	panel.show_agent(trip.merged({"trouble": "no_way", "trouble_place": "Grocery Store"}, true), {"remaining_m": 600.0})
	_expect(panel.trouble_text() == "No way to Grocery Store" and panel.size.y > tall, "trouble must have its row: %s" % panel.trouble_text())
	for reason in ["stranded", "walks_home", "no_walk_from_bay", "no_free_bay", "no_way_out", "no_way_out_of_city", "no_way_to_home", "no_way_from_dock", "lost"]:
		panel.show_agent(trip.merged({"trouble": reason, "trouble_place": ""}, true), {})
		_expect(not panel.trouble_text().is_empty(), "%s must be told" % reason)
	panel.show_agent(trip.merged({"state": "in a building", "inside": home}, true), {})
	_expect(panel.subtitle_text() == "At home" and panel.link("Going to") == null and panel.size.y < tall, "someone at home goes nowhere: %s" % panel.subtitle_text())
	panel.show_agent(trip.merged({"state": "in a building", "inside": shop}, true), {})
	_expect(panel.subtitle_text() == "At Grocery Store", "someone in a shop is there: %s" % panel.subtitle_text())
	panel.show_agent(trip.merged({"carrier": "truck"}, true), {"remaining_m": 1830.0})
	_expect(panel.title_text() == "Lorry" and panel.subtitle_text() == "Delivery" and panel.distance_text() == "1.8 km", "a lorry delivers")
	_expect(panel.link("Home") == null and panel.link("Work") == null, "a lorry has no home")
	for named in [["hearse", "Hearse", "To the cemetery"], ["ambulance", "Ambulance", "Fetching a patient"]]:
		panel.show_agent(trip.merged({"carrier": named[0]}, true), {})
		_expect(panel.title_text() == named[1] and panel.subtitle_text() == named[2], "the %s must have its own words" % named[0])
	panel.show_agent(details, {})

# The car's drawn position from the render snapshot, or INF if it never appears.
func _drawn_car(simulation: Node, render_id: int) -> Vector3:
	for frame in TIMEOUT_FRAMES:
		for bucket in simulation.get_car_render_data().values():
			var at := (bucket["ids"] as PackedInt64Array).find(render_id)
			if at >= 0:
				var t: PackedFloat32Array = bucket["transforms"]
				return Vector3(t[at * 12 + 3], t[at * 12 + 7], t[at * 12 + 11])
		await process_frame
	return Vector3.INF

# Pauses the city and answers where the car stands, or INF if it never settles. The simulation
# thread takes the pause at its next frame and publishes that frame after it, however late a loaded
# machine lets it: waited for are the core's own speed, then a drawn car the core finds where it is
# drawn, as the click that follows must.
func _paused_car(simulation: Node, render_id: int) -> Vector3:
	simulation.set_simulation_speed(0.0)
	for frame in TIMEOUT_FRAMES:
		if simulation.get_road_benchmark_state()["simulation_speed"] == 0.0:
			var at := await _drawn_car(simulation, render_id)
			if simulation.pick_debug_agent(at, InspectorScript.PICK_RADIUS_MIN_M) == render_id:
				simulation.clear_agent_inspection()
				return at
		await process_frame
	return Vector3.INF

# Whether `condition` holds within the frame limit.
func _eventually(condition: Callable) -> bool:
	for frame in TIMEOUT_FRAMES:
		if condition.call():
			return true
		await process_frame
	return false

# The inspection once the core answers: while the simulation thread holds the core it returns
# only the drawn position, which the follow loop accepts but a full check cannot (`DEBUG-07`).
func _inspection(simulation: Node, render_id: int) -> Dictionary:
	for frame in TIMEOUT_FRAMES:
		var details: Dictionary = simulation.get_agent_inspection(render_id)
		if details.has("active"):
			return details
		await process_frame
	return {}

# The inspected agent's route lines once the core answers: while the simulation thread holds
# the core they come back empty (`DEBUG-08`).
func _route_lines(simulation: Node, render_id: int) -> Dictionary:
	for frame in TIMEOUT_FRAMES:
		var route: Dictionary = simulation.get_agent_route_lines(render_id)
		if route.has("points"):
			return route
		await process_frame
	return {}

# An inspect click at `screen`, repeated until `done` holds: a click while the simulation thread
# holds the core finds no ground and is dropped without effect, as in the game (`DEBUG-07`).
# How an illness goes, with the hospital as a link for who has a bed; nothing of it for who is well.
func _check_illness(panel: Window, details: Dictionary) -> void:
	_expect(details.get("ill_day", -1) == 0 and details.get("care", "-") == "" and details["hospital"].is_empty(), "a car is not ill: %s" % details)
	var wide := panel.size.x
	for state: Array in [["at_home", "At home without care"], ["without_care", "Without care"],
			["awaits_ambulance", "Waiting for an ambulance"], ["on_the_way", "On the way to hospital"], ["in_bed", "In hospital"]]:
		var has_bed: bool = state[0] in ["awaits_ambulance", "on_the_way", "in_bed"]
		var hospital := {"id": 4, "name": "Town Hospital"} if has_bed else {}
		panel.show_agent(details.merged({"ill_day": 2, "ill_days": 5, "care": state[0], "hospital": hospital}, true), {})
		var said := panel.find_children("*", "Label", true, false).map(func(label: Label) -> String: return label.text)
		_expect(said.has("Ill, day 2 of 5") and said.has(state[1]), "%s says %s: %s" % [state[0], state[1], said])
		_expect((panel.link("Hospital") != null) == has_bed, "%s: the hospital is a link with a bed" % state[0])
		_expect(panel.size.x == wide and (panel.get_child(0) as Control).get_combined_minimum_size().x <= wide, "%s fits the card" % state[0])
	_expect(panel.link("Hospital").text == "Town Hospital", "the hospital by its name")

func _click(simulation: Node, camera: Camera3D, input: Node, screen: Vector2, done: Callable) -> void:
	for frame in TIMEOUT_FRAMES:
		if simulation.intersect_terrain(camera.project_ray_origin(screen), camera.project_ray_normal(screen)) != null:
			input._handle_inspect_click(screen)
			if done.call():
				return
		await process_frame

# Whether the car is drawn away from `from` within the frame limit: the simulation has ticked it.
func _moved_car(simulation: Node, render_id: int, from: Vector3) -> bool:
	for frame in TIMEOUT_FRAMES:
		var at := await _drawn_car(simulation, render_id)
		if at != Vector3.INF and at.distance_to(from) > 0.5:
			return true
		await process_frame
	return false

# Presses the left button at `from`, moves by `by` and releases, through the root viewport.
func _drag(from: Vector2, by: Vector2) -> void:
	var press := InputEventMouseButton.new()
	press.button_index = MOUSE_BUTTON_LEFT
	press.pressed = true
	press.position = from
	root.push_input(press)
	await process_frame
	var motion := InputEventMouseMotion.new()
	motion.position = from + by
	motion.relative = by
	motion.button_mask = MOUSE_BUTTON_MASK_LEFT
	root.push_input(motion)
	await process_frame
	var release := press.duplicate()
	release.pressed = false
	release.position = from + by
	root.push_input(release)
	await process_frame

# Holds `key` for `seconds` of real time through the Input singleton, as a keyboard would.
func _hold_key(key: Key, seconds: float) -> void:
	var press := InputEventKey.new()
	press.keycode = key
	press.pressed = true
	Input.parse_input_event(press)
	await create_timer(seconds).timeout
	var release := press.duplicate()
	release.pressed = false
	Input.parse_input_event(release)
	await process_frame

func _wheel_up(at: Vector2) -> void:
	var wheel := InputEventMouseButton.new()
	wheel.button_index = MOUSE_BUTTON_WHEEL_UP
	wheel.pressed = true
	wheel.position = at
	root.push_input(wheel)
	await process_frame

# A garbage truck's card says what it does, how far its next stop is and how full it is.
func _check_service_card(panel: Window) -> void:
	var place := {"id": 3, "kind": "residential", "profile": "", "name": "Apartment block", "position": Vector3.ZERO}
	var truck := {"active": true, "render_id": 9, "duty": 1, "doing": "to_bins", "place": place, "left_m": 240.0, "load": 0.35}
	panel.show_service(truck)
	_expect(panel.title_text() == "Garbage truck" and panel.subtitle_text() == "Collecting garbage", "a truck's card must say what it does: %s" % panel.subtitle_text())
	_expect(panel.link("Going to") != null and not panel.distance_text().is_empty(), "a truck's card must show its next stop")
	panel.show_service(truck.merged({"doing": "at_bins", "left_m": 0.0}, true))
	_expect(panel.link("Stopped at") != null and panel.subtitle_text() == "Emptying bins", "a truck at bins must say where")
	panel.show_service(truck.merged({"duty": 0, "doing": "round", "place": {}, "load": 0.0}, true))
	_expect(panel.title_text() == "Street sweeper" and panel.subtitle_text() == "Sweeping the streets", "a sweeper's card must say so")

# A screen point on the world, clear of `window`.
func _outside(window: Window) -> Vector2:
	var left := Vector2(20.0, root.size.y - 20.0)
	return left if not Rect2(Vector2(window.position), Vector2(window.size)).has_point(left) else Vector2(root.size.x - 20.0, root.size.y - 20.0)

func _frames(count: int) -> void:
	for frame in count:
		await process_frame

func _add_road(simulation: Node, points: Array) -> void:
	var request: int = simulation.add_road_with_snap(PackedVector3Array(points), 1, 1, true)
	for frame in TIMEOUT_FRAMES:
		var result: Variant = simulation.get_road_commit_result(request)
		if result != null:
			_expect(result.get("committed", false), "fixture road must commit: %s" % result)
			return
		await process_frame
	_expect(false, "fixture road commit timed out")

# How many inspection starts of `render_id` are on `events` since `after_seq`.
func _start_lines(after_seq: int, render_id: int) -> int:
	return _event_lines(after_seq).filter(func(line: String) -> bool: return line.begins_with("agent inspection: agent %d " % render_id) and line.contains(", car")).size()

func _event_lines(after_seq: int) -> Array:
	var read: Dictionary = MetrumDebug.read_since(after_seq, 4096)
	var lines := []
	for i in read["message"].size():
		if read["channel"][i] == "events":
			lines.append(read["message"][i])
	return lines

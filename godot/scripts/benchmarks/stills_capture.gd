# SPDX-License-Identifier: GPL-3.0-or-later

## Stills of saves through the game's Main scene (`TOOLS-54`, docs/agent_tools.md "Stills"),
## launched only by `tools/game.py stills shoot` in an isolated profile under gamescope. One job
## file (METRUM_STILLS_JOB, JSON) names the saves, each with its output folder and camera views,
## and the light: hours, weather, grass, walls, filled parking. Every save gets a fresh Main scene
## in the same process (so several saves cost one launch) and is loaded as the rounds' capture
## scripts loaded it: packs, load_game, the input manager's world refresh, packs again.
##
## A view is {name, eye: [x, y, z], target: [x, y, z]} in world metres, {name, h: "cx,cz,eye,tx,tz,at"}
## (the rounds' form: heights above the drawn ground at the eye's and target's plan points), or
## {name: "saved"} for the camera the save restored. With `parcels` (job or shot) the parcel
## system's drawing (the parcels' fills and outlines, the zoned frontage) is shown as the zoning
## tool shows it, and each still waits for it to land. Each image is <out>/<view>[_h<hour>][_plain].png: the hour suffix
## when the job has several hours, `_plain` for the walls' flat colour when `walls` is "both".
## <out>/capture.json lists every image with whether the terrain settled before it was taken.
##
## The zoning tool's pointer states and the interface (round V1, `docs/parcels.md` 20.19): a view
## with `pointer` runs the zoning tool as the Zoning dock button runs it and drives it as a
## player does, by pointer events at the screen places of ground points through the tool's own
## script: `hover` moves the pointer there and waits for the hover's answer; `drag` presses at
## the first point and moves through the others with the button held, a frame each, and is held
## open at the shot (its live parcels landed), then cancelled, or with `release` committed as the
## player's release does (a scene zoned in the game). `ui` shows the game's interface
## over the world for the view; `tooltip` (`control:N`, `value:N`) then puts the pointer
## on that tile and shows its tooltip card. Each image records what the tool said (`tool`).
##
## A view's `window` (round CH-V1) opens one of the game's windows over the world, closed after the
## shot: `{"building": [X, Z]}` the inspector of the building at that ground point, as a click there
## opens it, `{"economy": "Population"}` the Economy Overview on that page. The city's
## warnings about its dead show with it.
##
## A view's `roundabout` (`ROAD-149`), `[X, Z]`, holds the Roundabout tool over that ground point:
## its outline, node markers and label, nothing placed.
##
## A view's `play` (`ROAD-149`), seconds, runs the simulation on at the game's normal speed before
## the shot and stops it again, after the views before it: a drawn trailer's angle comes from
## the way it was drawn along, which no save holds.
##
## A view's `vehicles` (`ECON-82` round F4a) stands models of the loaded packs parked on the ground for
## the shot, whether or not the game draws them: `{"asset": "PACK:ID", "at": [X, Z], "turn": DEGREES
## (0 the nose at -Z, 90 at -X), "empty": hides the load, "paint": palette index}`. They are drawn as
## parked cars are, each tier in its own distance band.
##
## `kerbs` false (job or shot, `RENDER-108`) leaves the kerbs of the lots' paving undrawn, so a still
## shows the edge of the paving as the ground's shader draws it.
extends SceneTree

const HudIcons = preload("res://scripts/ui/hud_icons.gd")
const EconomyOverview = preload("res://scripts/ui/economy_overview.gd")
const VehicleResources = preload("res://scripts/renderers/vehicle_resources.gd")
const WorldMaterials = preload("res://scripts/renderers/world_materials.gd")
# The lamp byte's bit that hides a model's load (`vehicle_body.gdshader`).
const LOAD_HIDDEN := 128.0

var _job: Dictionary
var _scene: Node3D
var _sim: SimulationNode
var _terrain: Node
var _camera: Camera3D
var _failed := false
# The parcel system's drawing while a shot shows it (`parcels`), else empty.
var _parcel_drawings: Array = []
# The game's interface layer, and the zoning tool once a view has run it.
var _ui: CanvasLayer
var _tool: Node3D
# The Economy Overview while a view shows it.
var _economy: Window
# The lot edges' own material while a shot hides them (`kerbs`).
var _kerb_stone: Material
# The view's stood vehicles.
var _stood: Array[Node3D] = []

func _initialize() -> void:
	call_deferred("_run")

func _run() -> void:
	var text := FileAccess.get_file_as_string(OS.get_environment("METRUM_STILLS_JOB"))
	var parsed = JSON.parse_string(text)
	if not parsed is Dictionary:
		push_error("STILLS: no job file in METRUM_STILLS_JOB")
		quit(2)
		return
	_job = parsed
	var size: Array = _job.get("size", [1600, 1000])
	root.set_disable_input(true)
	root.size = Vector2i(int(size[0]), int(size[1]))
	for shot: Dictionary in _job.get("shots", []):
		await _shoot(shot)
	await process_frame
	quit(1 if _failed else 0)

# One save: a fresh Main scene, the save loaded, every view at every hour (and walls variant).
func _shoot(shot: Dictionary) -> void:
	var out := str(shot["out"])
	DirAccess.make_dir_recursive_absolute(out)
	var started := Time.get_ticks_msec()
	if not await _load(str(shot["save"])):
		_failed = true
		push_error("STILLS: the save %s did not load" % shot["save"])
		await _free_scene()
		return
	var records: Array = []
	var hours: Array = shot.get("hours", _job.get("hours", [10.0]))
	var walls := str(shot.get("walls", _job.get("walls", "textured")))
	var grass: Node3D = _scene.get_node("Grass")
	var with_grass := bool(shot.get("grass", _job.get("grass", true)))
	grass.visible = with_grass
	grass.set_process(with_grass)
	_show_kerbs(bool(shot.get("kerbs", _job.get("kerbs", true))))
	_show_parcels(bool(shot.get("parcels", _job.get("parcels", false))))
	for hour in hours:
		_scene.get_node("SceneLighting").pin_hour_of_day(float(hour))
		for view: Dictionary in shot.get("views", []):
			_aim(view)
			if view.has("play"):
				await _play(float(view["play"]))
			var variants: Array = [true]
			if walls == "both" and _wall_material() != null:
				variants = [true, false]
			elif walls == "plain" and _wall_material() != null:
				variants = [false]
			for textured in variants:
				var material := _wall_material()
				if material != null and walls != "textured":
					material.set_shader_parameter(&"textured", textured)
				_stand_vehicles(view.get("vehicles", []))
				var said := await _pose(view)
				var settled := await _settle()
				await RenderingServer.frame_post_draw
				var label := str(view["name"])
				if hours.size() > 1:
					label += "_h%02d" % int(round(float(hour)))
				if not textured and walls == "both":
					label += "_plain"
				var path := out.path_join(label + ".png")
				var saved := root.get_texture().get_image().save_png(path) == OK
				_failed = _failed or not saved
				records.append({"image": label + ".png", "view": view["name"], "hour": float(hour),
					"textured": textured, "settled": settled, "saved": saved, "parcels": not _parcel_drawings.is_empty(),
					"camera": _vector(get_root().get_camera_3d().global_position), "tool": said})
				print("STILL %s settled %s saved %s" % [path, settled, saved])
				await _unpose(view)
				for node in _stood:
					node.queue_free()
				_stood.clear()
	var record := {"v": 1, "save": shot["save"], "images": records,
		"seconds": float(Time.get_ticks_msec() - started) / 1000.0}
	var file := FileAccess.open(out.path_join("capture.json"), FileAccess.WRITE)
	file.store_string(JSON.stringify(record, " ", true))
	file.close()
	await _free_scene()

# The rounds' load sequence (BUILD-05 L1's capture): the packs, the save, the input manager's world
# refresh, the packs again; input, the game camera and the UI off; the weather pinned, parking
# filled; then 120 frames for the world to stream in.
func _load(save: String) -> bool:
	var packs := PackedStringArray(_job.get("packs", ["kuopio", "parking", "vehicles"]))
	preload("res://scripts/core/mod_pack_config.gd").save_enabled_pack_ids(Array(packs))
	_scene = load("res://scenes/Main.tscn").instantiate()
	_scene.set_script(null)
	root.add_child(_scene)
	current_scene = _scene
	await process_frame
	_sim = _scene.get_node("SimulationNode")
	var manager: Node = _scene.get_node("InputManager")
	var mods := ProjectSettings.globalize_path("user://mods")
	_sim.load_asset_packs(mods, packs)
	_scene.get_node("Buildings").reload_asset_packs()
	if not _sim.load_game(save):
		return false
	manager._refresh_after_world_load()
	_sim.load_asset_packs(mods, packs)
	_scene.get_node("Buildings").reload_asset_packs()
	manager.set_process(false)
	manager.set_process_input(false)
	manager.set_process_unhandled_input(false)
	_sim.set_simulation_speed(0.0)
	_sim.set_weather_automatic(false)
	_sim.set_weather_scenario(int(_job.get("weather", 0)), 0.0)
	if bool(_job.get("fill_parking", true)):
		print("STILLS filled parking %d" % _sim.debug_fill_parking())
	var game_camera: Node = _scene.get_node("CameraNode")
	game_camera.set_process(false)
	game_camera.set_process_input(false)
	_camera = Camera3D.new()
	_scene.add_child(_camera)
	_camera.far = float(_job.get("far", 3000.0))
	_camera.fov = float(_job.get("fov", 60.0))
	_camera.current = true
	for child in _scene.get_children():
		if child is CanvasLayer:
			child.visible = false
	_show_notices(false)
	_ui = _scene.get_node("MainUI")
	_tool = null
	_terrain = _scene.get_node("Terrain")
	manager.terrain_brush.set_process(false)
	for frame in int(_job.get("load_frames", 120)):
		await process_frame
	return true

# The simulation at normal speed for `seconds` of frame time.
func _play(seconds: float) -> void:
	_sim.set_simulation_speed(1.0)
	var played := 0.0
	while played < seconds:
		await process_frame
		played += root.get_process_delta_time()
	_sim.set_simulation_speed(0.0)

func _aim(view: Dictionary) -> void:
	if str(view["name"]) == "saved" and not view.has("eye"):
		# The save's own view: the game camera as the load restored it.
		(_scene.get_node("CameraNode") as Camera3D).current = true
		return
	_camera.current = true
	if not view.has("eye") and view.has("h"):
		# `metrum-game views` writes the form after the view's name and a colon.
		var v := Array(str(view["h"]).get_slice(":", str(view["h"]).get_slice_count(":") - 1).split(",")).map(
			func(value): return float(value))
		var from := Vector2(v[0], v[1])
		var to := Vector2(v[3], v[4])
		_camera.position = Vector3(from.x, _sim.get_world_surface_height(from) + v[2], from.y)
		_camera.look_at(Vector3(to.x, _sim.get_world_surface_height(to) + v[5], to.y), Vector3.UP)
		return
	var eye: Array = view["eye"]
	var target: Array = view["target"]
	_camera.position = Vector3(eye[0], eye[1], eye[2])
	_camera.look_at(Vector3(target[0], target[1], target[2]), Vector3.UP)

func _stand_vehicles(vehicles: Array) -> void:
	if vehicles.is_empty():
		return
	var resources := VehicleResources.new()
	resources.lamps_enabled = false
	resources.tier_bands = true
	resources.refresh(_sim)
	for asked: Dictionary in vehicles:
		var look := resources.looks.find_custom(func(entry): return entry["id"] == asked["asset"])
		if look < 0:
			push_error("STILLS: no vehicle %s in the loaded packs" % asked["asset"])
			_failed = true
			continue
		var at := Vector2(asked["at"][0], asked["at"][1])
		var pose := Transform3D(Basis(Vector3.UP, deg_to_rad(float(asked.get("turn", 0.0)))),
			Vector3(at.x, _sim.get_world_surface_height(at), at.y))
		var custom := Color(0.0, 0.0, LOAD_HIDDEN if asked.get("empty", false) else 0.0, float(asked.get("paint", 0)))
		for tier in VehicleResources.TIERS:
			var cars := MultiMesh.new()
			cars.transform_format = MultiMesh.TRANSFORM_3D
			cars.use_custom_data = true
			cars.mesh = resources.mesh_for_bucket(look * VehicleResources.TIERS + tier)
			cars.instance_count = 1
			cars.set_instance_transform(0, pose)
			cars.set_instance_custom_data(0, custom)
			var node := MultiMeshInstance3D.new()
			node.multimesh = cars
			_scene.add_child(node)
			_stood.append(node)

# Until the terrain is clean and settled, and the parcel drawings shown have landed, three frames
# running (at most 60 s), then 60 frames more.
func _settle() -> bool:
	var deadline := Time.get_ticks_msec() + 60000
	var stable := 0
	while stable < 3 and Time.get_ticks_msec() < deadline:
		await process_frame
		var ready: bool = not _sim.is_terrain_dirty() and _terrain.is_render_settled()
		for drawing: Node in _parcel_drawings:
			ready = ready and (not drawing.has_method("settled") or drawing.settled())
		stable = stable + 1 if ready else 0
	for frame in int(_job.get("settle_frames", 60)):
		await process_frame
	return stable >= 3

# The lot edges' one mesh (every chunk's batch draws it) with its stone, or with a material that
# draws nothing.
func _show_kerbs(on: bool) -> void:
	var mesh := WorldMaterials.lot_edge_mesh()
	if _kerb_stone == null:
		_kerb_stone = mesh.surface_get_material(0)
	var hidden := ShaderMaterial.new()
	hidden.shader = Shader.new()
	hidden.shader.code = "shader_type spatial;\nvoid fragment() {\n\tdiscard;\n}\n"
	mesh.surface_set_material(0, _kerb_stone if on else hidden)

# The parcels' drawing shown or hidden, as the zoning tool's `_show_land_paint` shows it (the tool
# itself stays off: no cursor, no gesture).
func _show_parcels(on: bool) -> void:
	_parcel_drawings = []
	var manager: Node = _scene.get_node("InputManager")
	for name in ["parcel_outlines"]:
		var drawing = manager.get(name)
		if drawing == null:
			if on:
				push_error("STILLS: this build draws no %s" % name)
				_failed = true
			continue
		drawing.shown = on
		if on:
			_parcel_drawings.append(drawing)

# --- The zoning tool's pointer states and the interface (round V1) ---

func _industry_tool() -> Node3D:
	return _scene.get_node("InputManager").industry_building_tool

# The industry tool with the area's corners set (`ECON-82` round F5), once Rust answered with the
# roads it offers.
func _hold_area(area: Dictionary) -> Dictionary:
	var tool: Node3D = _industry_tool()
	tool.active = true
	tool._pending_building_id = int(area["building"])
	tool._pending_area_kind = "field"
	tool._mode = tool.Mode.DRAW_POLYGON
	tool._polygon_points.clear()
	for corner: Array in area["polygon"]:
		tool._polygon_points.append(Vector2(float(corner[0]), float(corner[1])))
	tool._scripted_pointer = tool._polygon_points[0]
	tool._ask_for_roads()
	for frame in 600:
		await process_frame
		if tool._roads_request == 0 and tool._price_label.visible:
			break
	for frame in 3:
		await process_frame
	return {"label": tool._price_label.text, "can_build": bool(tool._roads_offer.get("can_build", false)),
		"road_count": int(tool._roads_offer.get("road_count", 0)), "took_ms": float(tool._roads_offer.get("took_ms", 0.0))}

# Sets the view's pointer state and interface; returns what the tool says (its status line, the
# hover's and the drag's answers), empty for a view without either.
func _pose(view: Dictionary) -> Dictionary:
	if view.has("window"):
		return await _open_window(view["window"])
	if view.has("roundabout"):
		var at := Vector2(float(view["roundabout"][0]), float(view["roundabout"][1]))
		var tool: Node3D = _scene.get_node("InputManager").roundabout_tool
		tool.set_tool_active(true)
		tool.set_scripted_pointer(true, Vector3(at.x, _sim.get_world_surface_height(at), at.y))
		for frame in 3:
			await process_frame
		return {"label": tool._label.text, "valid": tool.is_valid}
	if view.has("area"):
		return await _hold_area(view["area"])
	var pointer: Dictionary = view.get("pointer", {})
	var ui := bool(view.get("ui", false)) or view.has("tooltip")
	if pointer.is_empty() and not ui:
		return {}
	var controls: Node = _ui.zoning_combined_hbox.paint_controls
	if _tool == null:
		# As Zoning's dock button starts it: the palette shown, the tool and its drawings on.
		var input: Node = _scene.get_node("InputManager")
		if not input.is_land_paint():
			_ui._on_zoning_main_pressed()
		if not input.is_land_paint():
			push_error("STILLS: the zoning tool did not start")
			_failed = true
			return {}
		_tool = input.paint_tool
		await process_frame
	_tool.active = true
	controls.choose(1 if str(pointer.get("control", "street")) == "block" else 0, int(pointer.get("value", _tool.value)))
	_ui.visible = ui
	root.set_disable_input(false)
	if pointer.has("hover"):
		_pointer_to(_screen(pointer["hover"]), false)
		await _tool_settled()
	elif pointer.has("drag"):
		var points: Array = pointer["drag"]
		var first := _screen(points[0])
		_pointer_to(first, false)
		await process_frame
		_button(first, true)
		await process_frame
		for point in points.slice(1):
			_pointer_to(_screen(point), true)
			await process_frame
		await _tool_settled()
		if bool(pointer.get("release", false)):
			# a release commits the drag as the player's does, and its words stay on the line
			_button(_screen(points[-1]), false)
			await process_frame
			await _tool_settled()
	if view.has("tooltip"):
		var tile := _tile(controls, str(view["tooltip"]))
		if tile != null:
			# The tile's centre in the window.
			var at := root.get_final_transform() * (tile.get_global_transform_with_canvas() * (tile.size * 0.5))
			_pointer_to(at, false)
			# the tile's own card, as a hover shows it (`HudIcons.flash_tooltip`): a synthetic
			# pointer does not raise the GUI's hover timer in the headless window
			HudIcons.flash_tooltip(tile)
			for frame in 12:
				await process_frame
	var hover: Dictionary = _tool.hover
	var drag: Dictionary = _tool.preview
	return {"status": controls.status_text(), "hover_found": bool(hover.get("found", false)),
		"hover_status": str(hover.get("status", "")), "drag_active": bool(drag.get("active", false)),
		"drag_status": str(drag.get("status", "")), "snaps": drag.get("snaps", 0),
		"previewed": _scene.get_node("InputManager").parcel_outlines.preview_chunks().size()}

# The input manager's own HUD lines (`burial_notice.gd`), shown only beside a window.
func _show_notices(on: bool) -> void:
	for child in _scene.get_node("InputManager").get_children():
		if child is CanvasLayer:
			child.visible = on

# Opens the view's window; returns its texts, or fails the shot when nothing opens.
func _open_window(asked: Dictionary) -> Dictionary:
	var shown: Node = null
	_show_notices(true)
	if asked.has("building"):
		var at: Array = asked["building"]
		var ground := Vector2(float(at[0]), float(at[1]))
		var world := Vector3(ground.x, _sim.get_height_at(ground), ground.y)
		var inspector: Node = _scene.get_node("InputManager").building_inspector
		if inspector.try_inspect(world, _camera.unproject_position(world), false):
			shown = inspector._open_windows.values()[0]["window"]
	else:
		_economy = EconomyOverview.new()
		_economy.simulation_node = _sim
		_scene.add_child(_economy)
		_economy.popup_centered()
		var tabs: TabContainer = _economy._tabs
		tabs.current_tab = tabs.get_tab_idx_from_control(tabs.get_node(str(asked["economy"])))
		shown = _economy
	if shown == null:
		push_error("STILLS: no window for %s" % asked)
		_failed = true
		return {}
	await process_frame
	var texts: Array[String] = []
	for label: Label in shown.find_children("*", "Label", true, false):
		if label.is_visible_in_tree():
			texts.append(label.text)
	return {"window": texts}

# Ends the view's pointer state: a drag cancelled by a right-click, the hover cleared, the
# interface hidden and input off again.
func _unpose(view: Dictionary) -> void:
	if view.has("window"):
		_scene.get_node("InputManager").building_inspector.close_window()
		if _economy != null:
			_economy.queue_free()
			_economy = null
		_show_notices(false)
		await process_frame
		return
	if view.has("roundabout"):
		var tool: Node3D = _scene.get_node("InputManager").roundabout_tool
		tool.set_scripted_pointer(false)
		tool.set_tool_active(false)
		await process_frame
		return
	if view.has("area"):
		# The building stands in the save: leaving the tool must not take it as a placement given up.
		var tool: Node3D = _industry_tool()
		tool._pending_building_id = -1
		tool._scripted_pointer = null
		tool.active = false
		await process_frame
		return
	if not (view.has("pointer") or view.has("ui") or view.has("tooltip")) or _tool == null:
		return
	if bool(_tool.preview.get("active", false)):
		_button(_screen(view["pointer"]["drag"][-1]), true, MOUSE_BUTTON_RIGHT)
		await process_frame
	_tool.active = false
	_ui.visible = false
	root.set_disable_input(true)
	await process_frame

# A ground point's place in the window: the camera's projection, through the root's transform.
func _screen(point: Array) -> Vector2:
	var world := Vector2(float(point[0]), float(point[1]))
	var at := _camera.unproject_position(Vector3(world.x, _sim.get_height_at(world), world.y))
	return root.get_final_transform() * at

func _send(event: InputEvent) -> void:
	Input.parse_input_event(event)
	Input.flush_buffered_events()

func _pointer_to(at: Vector2, held: bool) -> void:
	var event := InputEventMouseMotion.new()
	event.position = at
	event.global_position = at
	event.button_mask = MOUSE_BUTTON_MASK_LEFT if held else 0
	_send(event)

func _button(at: Vector2, pressed: bool, index := MOUSE_BUTTON_LEFT) -> void:
	var event := InputEventMouseButton.new()
	event.button_index = index
	event.pressed = pressed
	event.position = at
	event.global_position = at
	event.button_mask = (MOUSE_BUTTON_MASK_LEFT if index == MOUSE_BUTTON_LEFT else MOUSE_BUTTON_MASK_RIGHT) if pressed else 0
	_send(event)

# Frames until the tool has no frame work left (its hover asked, its moves placed, its preview
# landed), at most 30 s.
func _tool_settled() -> void:
	var deadline := Time.get_ticks_msec() + 30000
	await process_frame
	while _tool.is_processing() and Time.get_ticks_msec() < deadline:
		await process_frame
	if _tool.is_processing():
		push_error("STILLS: the zoning tool did not settle")

func _tile(controls: Node, name: String) -> Control:
	var code := int(name.get_slice(":", 1))
	if name.begins_with("control:"):
		return controls.control_tile(code)
	return controls.value_tile(code) if name.begins_with("value:") else null

func _free_scene() -> void:
	_parcel_drawings = []
	_tool = null
	root.set_disable_input(true)
	if _scene != null:
		_scene.queue_free()
		_scene = null
	for frame in 4:
		await process_frame

func _wall_material() -> ShaderMaterial:
	var tiles = _terrain.get("graded_tiles")
	if tiles == null:
		return null
	return tiles.get("_wall_material")

func _vector(v: Vector3) -> Array:
	return [v.x, v.y, v.z]

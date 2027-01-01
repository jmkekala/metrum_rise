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
## {name: "saved"} for the camera the save restored. A view's `settle_frames` overrides the job's, so a
## run of views shoots what streams in after a camera move (a view a few frames after a far one).
## A view's `run_from` ({hour, hold, frames}) holds the clock at that hour for `hold` frames, then runs it into the view's own over
## that many frames before settling, for what a jump leaves stale (the clouds' history, the radiance map).
## A view's `run_s` runs the simulation at normal speed for that many seconds after settling, then pauses it again:
## the wind clock, and the waves, sway and gusts it drives, stand still while paused, so a run of one camera with
## `run_s` shows how the water moves.
## A nested edit runs after settling, recording frames before a close visit and return.
## A view's `road`, `remove`, `brush` and `vegetation_near_m` edit the world before it is shot (`_view_edits`). A view's
## A view may set `look` to a look label of the conditions wheel, overriding hour and weather.
## `weather` (a scenario index: 0 clear, 1 fair cumulus, 2 overcast, 3 storm, 4 rain) replaces the
## job's from that view on. A view's
## `measure` ([{name, rect: [x0, y0, x1, y1]}], fractions of the image) records each region's mean
## colour (linear and sRGB) in capture.json and the log (`_measure`). Each image is <out>/<view>[_h<hour>][_plain].png: the hour suffix
## when the job has several hours, `_plain` for the walls' flat colour when `walls` is "both".
## <out>/capture.json lists every image with whether the terrain settled before it was taken, and
## the view's cost over the COST_FRAMES after it: mean triangles and draw calls a frame, and the mean
## frame and GPU render times with vsync off. Stills runs are not timing runs: compare costs between runs of one machine only.
## A shot may name a `world` (a world definition, started as a new game with the default
## vegetation) instead of a `save`. Its `forest` starts it with the new-game dialog's forest
## preset instead, "less" (a new game's default) or "more", or with a {key: value} vegetation config
## (enabled, seed, coverage, canopy_stems_per_ha) over the default. `visual` ({mode: value}, in the shot or the job) switches
## debug visual modes (also per view, persisting until changed) through the debug console after the load, as the `visual` command does.
## `biome_paint` ([{at: [x, z], radius, class}], in the shot) paints the biome map after the load,
## one brush stroke a disc (`paint_biome`, `VEG-53`); a refused disc fails the shot.
## With `parcels` (job or shot) the parcel system's drawing (the parcels' fills and outlines) is
## shown as the zoning tool shows it, the tool itself off, and each still waits for it to land.
##
## The zoning tool's pointer states and the interface (round V1, `docs/parcels.md` 20.19): a view
## with `pointer` runs the zoning tool as a value tile of the build menu's Zoning page runs it and
## drives it as a player does, by pointer events at the screen places of ground points through the
## tool's own script: `hover` moves the pointer there and waits for the hover's answer; `drag`
## presses at the first point and moves through the others with the button held, a frame each, and
## is held open at the shot (its live parcels landed), then cancelled, or with `release` committed
## as the player's release does (a scene zoned in the game). `ui` shows the game's interface over
## the world for the view. Each image records what the tool said (`tool`). `tooltip` fails the
## shot: the build menu's zoning tiles have no tooltip card.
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
## (0 the nose at -Z, 90 at -X), "empty": hides the load, "paint": palette index, "lamps": the lamp
## bits, "closeup": the model the player drives}`. They are drawn as parked cars are, each tier in its
## own distance band.
##
## A view's `trial` (`CIV-07`), `{"script": FILE, ...}`, draws a look the game does not have yet: the
## script of the round's folder (a Node3D) is added to the scene for the shot, and its
## `show_trial(sim, scene, trial)` answers what the image's record holds (`trial`).
##
## `kerbs` false (job or shot, `RENDER-108`) leaves the kerbs of the lots' paving undrawn, so a still
## shows the edge of the paving as the ground's shader draws it.
extends SceneTree

const ConditionsWheel := preload("res://scripts/ui/conditions_wheel.gd")

# Frames over which each view's cost is averaged after its still.
const COST_FRAMES := 30
# Pixel stride each way of a view's `measure` regions.
const MEASURE_STRIDE := 3
const EconomyOverview = preload("res://scripts/ui/economy_overview.gd")
# A view's `overlay`: the map views of the View menu, as `terrain.gd`'s modes.
const OVERLAY_MODES := {"smoke": 1, "noise": 2, "deposits": 4}
const VehicleResources = preload("res://scripts/renderers/vehicle_resources.gd")
const WorldMaterials = preload("res://scripts/renderers/world_materials.gd")
# The lamp byte's bit that hides a model's load (`vehicle_body.gdshader`).
const LOAD_HIDDEN := 128.0

var _job: Dictionary
var _scene: Node3D
var _sim: SimulationNode
var _terrain: Node
var _camera: Camera3D
var _patch: Node3D
var _tiles: Node3D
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
# The view's stood vehicles and trial.
var _stood: Array[Node3D] = []

func _initialize() -> void:
	OS.set_environment("METRUM_HDR", "0")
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
	var source := str(shot.get("save", shot.get("world", "")))
	if not await _load(source, shot.has("world"), shot.get("visual", {}), _forest(shot.get("forest", {}))):
		_failed = true
		push_error("STILLS: %s did not load" % source)
		await _free_scene()
		return
	var records: Array = []
	_patch = null
	_tiles = null
	_paint_samples(shot)
	if shot.has("patch"):
		# Debug: the modelled forest-floor study patch on the terrain (understory_patch.gd).
		var spec: Dictionary = shot["patch"]
		_patch = preload("res://scripts/benchmarks/understory_patch.gd").create(str(spec["json"]),
			Vector2(spec["at"][0], spec["at"][1]), _sim, bool(spec.get("reduced", false)))
		_scene.add_child(_patch)
		print("STILLS patch %s" % _patch.counts)
	if shot.has("tiles"):
		# Debug: the forest floor stamped as tiles over a square (understory_tiles.gd).
		var spec: Dictionary = shot["tiles"]
		var built_ms := Time.get_ticks_msec()
		# Without an eye, plants near the stand's densest point draw in full.
		var eye := Vector2(spec["eye"][0], spec["eye"][1]) if spec.has("eye") else Vector2(NAN, NAN)
		_tiles = preload("res://scripts/benchmarks/understory_tiles.gd").create(
			str(spec["json"]), Vector2(spec["centre"][0], spec["centre"][1]), float(spec["half"]),
			eye, float(spec.get("near", 30.0)), _sim)
		_scene.add_child(_tiles)
		print("STILLS tiles %s in %d ms" % [_tiles.counts, Time.get_ticks_msec() - built_ms])
	if shot.has("stand_probe"):
		# Debug: trees per 50 m cell of a square, to find stands to shoot.
		var spec: Dictionary = shot["stand_probe"]
		var lo := Vector2(spec["min"][0], spec["min"][1])
		var span := float(spec["span"])
		var plants: PackedFloat32Array = _sim.get_decorative_tree_patch(lo, span, false)
		var cells := {}
		for i in range(0, plants.size(), 6):
			if int(plants[i + 5]) <= 1:
				var key := Vector2i(floori((plants[i] - lo.x) / 50.0), floori((plants[i + 2] - lo.y) / 50.0))
				cells[key] = int(cells.get(key, 0)) + 1
		var best := cells.keys()
		best.sort_custom(func(a, b): return cells[a] > cells[b])
		for key: Vector2i in best.slice(0, 12):
			print("STAND %d,%d %d" % [lo.x + key.x * 50 + 25, lo.y + key.y * 50 + 25, cells[key]])
	var hours: Array = shot.get("hours", _job.get("hours", [10.0]))
	var walls := str(shot.get("walls", _job.get("walls", "textured")))
	var grass: Node3D = _scene.get_node("Grass")
	var with_grass := bool(shot.get("grass", _job.get("grass", true)))
	grass.visible = with_grass
	grass.set_process(with_grass)
	_show_kerbs(bool(shot.get("kerbs", _job.get("kerbs", true))))
	_show_parcels(bool(shot.get("parcels", _job.get("parcels", false))))
	# The capture scene strips Main, so bind the same two operations directly.
	var pin := Callable(_scene.get_node("SceneLighting"), "pin_hour_of_day")
	var weather := Callable(_sim, "set_weather_scenario").bind(0.0)
	for hour in hours:
		for view: Dictionary in shot.get("views", []):
			var capture_hour := float(hour)
			if view.has("look"):
				capture_hour = ConditionsWheel.apply_look(view.look, weather, pin)
				if capture_hour < 0.0:
					_failed = true
					push_error("STILLS: unknown look %s" % view.look)
					continue
			else:
				pin.call(capture_hour)
			await _view_edits(view)
			_aim(view)
			if view.has("run_from"):
				var run: Dictionary = view["run_from"]
				var from_hour := float(run["hour"])
				var run_frames := int(run["frames"])
				pin.call(from_hour)
				for frame in int(run.get("hold", 0)):
					await process_frame
				for frame in run_frames + 1:
					pin.call(lerpf(from_hour, capture_hour, float(frame) / float(run_frames)))
					await process_frame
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
				var trial := _add_trial(view.get("trial", {}))
				var said := await _pose(view)
				var settled := await _settle(int(view.get("settle_frames", _job.get("settle_frames", 60))))
				if view.has("run_s"):
					await _run_for(float(view["run_s"]))
				await RenderingServer.frame_post_draw
				var label := str(view["name"])
				if hours.size() > 1:
					label += "_h%02d" % int(hour)
					# Two hours that differ only by minutes must not share a file.
					var minutes := roundi(fposmod(float(hour), 1.0) * 60.0)
					if minutes > 0:
						label += "%02d" % minutes
				if not textured and walls == "both":
					label += "_plain"
				var path := out.path_join(label + ".png")
				var image := root.get_texture().get_image()
				var saved := image.save_png(path) == OK
				_failed = _failed or not saved
				var measured := _measure(image, view.get("measure", []))
				var cost := await _view_cost()
				if view.has("edit"):
					await _sequence(out.path_join(label + "_edit"), view["edit"])
				var floor_node := _scene.get_node_or_null("UnderstoryFloor")
				if floor_node != null:
					cost["floor_mesh_warm_ms"] = floor_node.mesh_warm_us / 1000.0
				var steps := int(view.get("zoom_steps", _job.get("zoom_steps", 0)))
				if steps != 0:
					await _zoom(out.path_join(label + "_zoom"), steps, view.get("cursor", [0.5, 0.5]))
				records.append({"image": label + ".png", "view": view["name"], "hour": capture_hour,
					"textured": textured, "settled": settled, "saved": saved, "parcels": not _parcel_drawings.is_empty(),
					"camera": _vector(get_root().get_camera_3d().global_position), "cost": cost,
					"measure": measured, "tool": said, "trial": trial})
				print("STILL %s settled %s saved %s" % [path, settled, saved])
				for region: String in measured:
					var m: Dictionary = measured[region]
					print("STILL MEASURE %s %s srgb %s linear %s" % [label, region, m["srgb"], m["linear"]])
				print("STILL COST %s triangles %.2fM draws %d frame %.2f ms gpu %.2f ms" % [label,
					cost["triangles"] / 1.0e6, cost["draws"], cost["frame_ms"], cost["gpu_ms"]])
				await _unpose(view)
				for node in _stood:
					node.queue_free()
				_stood.clear()
	var record := {"v": 1, "save": source, "images": records,
		"seconds": float(Time.get_ticks_msec() - started) / 1000.0}
	var file := FileAccess.open(out.path_join("capture.json"), FileAccess.WRITE)
	file.store_string(JSON.stringify(record, " ", true))
	file.close()
	await _free_scene()

# The mean colour of each of a view's `measure` regions ({name, rect: [x0, y0, x1, y1]}, fractions
# of the image), on every MEASURE_STRIDE-th pixel each way: `linear` the mean of the pixels'
# linear colours, `srgb` that mean encoded back, both 0-1 rounded to 4 places. A rect outside
# the image fails the shot.
func _measure(image: Image, regions: Array) -> Dictionary:
	var out := {}
	var size := image.get_size()
	for region: Dictionary in regions:
		var r: Array = region["rect"]
		var from := Vector2i(int(float(r[0]) * size.x), int(float(r[1]) * size.y))
		var to := Vector2i(int(float(r[2]) * size.x), int(float(r[3]) * size.y))
		if from.x < 0 or from.y < 0 or to.x > size.x or to.y > size.y or to.x <= from.x or to.y <= from.y:
			_failed = true
			push_error("STILLS: measure rect %s is outside the image" % [r])
			continue
		var sum := Color(0, 0, 0, 0)
		var count := 0
		for y in range(from.y, to.y, MEASURE_STRIDE):
			for x in range(from.x, to.x, MEASURE_STRIDE):
				sum += image.get_pixel(x, y).srgb_to_linear()
				count += 1
		var mean := sum / float(count)
		var round4 := func(c: Color) -> Array: return [snappedf(c.r, 1.0e-4), snappedf(c.g, 1.0e-4), snappedf(c.b, 1.0e-4)]
		out[str(region["name"])] = {"linear": round4.call(mean), "srgb": round4.call(mean.linear_to_srgb())}
	return out

# A shot's `forest`: a new-game dialog preset by name, else the config given.
func _forest(forest: Variant) -> Dictionary:
	if forest is String:
		var presets: Dictionary = VegetationOptions.new().get_presets()
		if not presets.has(forest):
			push_error("STILLS: no forest preset %s" % forest)
			return {}
		return presets[forest]
	return forest

# The rounds' load sequence (BUILD-05 L1's capture): the packs with the scene (Buildings reads the
# selection saved here), the save, the input manager's world refresh; input, the game camera and the
# UI off; the weather pinned, parking filled; then 120 frames for the world to stream in.
func _load(save: String, is_world: bool, shot_visual: Dictionary, vegetation: Dictionary) -> bool:
	var packs := PackedStringArray(_job.get("packs", ["kuopio", "parking", "vehicles"]))
	preload("res://scripts/core/mod_pack_config.gd").save_enabled_pack_ids(Array(packs))
	_scene = load("res://scenes/Main.tscn").instantiate()
	_scene.set_script(null)
	# The main script is stripped, so the forest floor it adds is added here, as in the game.
	if OS.get_environment("METRUM_NO_UNDERSTORY_FLOOR").is_empty():
		var understory := preload("res://scripts/renderers/understory_floor.gd").new()
		understory.name = "UnderstoryFloor"
		_scene.add_child(understory)
	# So are the people and the fittings of gyms, building sites and kiosks.
	for people: String in ["gym_people", "site_people", "kiosk_people"]:
		_scene.add_child(load("res://scripts/renderers/%s.gd" % people).new(_scene.get_node("SimulationNode")))
	# And the smoke over the chimneys, which a side from before it does not have.
	var smoke := "res://scripts/renderers/chimney_smoke.gd"
	if ResourceLoader.exists(smoke):
		_scene.add_child(load(smoke).new(_scene.get_node("SimulationNode")))
	root.add_child(_scene)
	current_scene = _scene
	await process_frame
	_sim = _scene.get_node("SimulationNode")
	var manager: Node = _scene.get_node("InputManager")
	if is_world:
		if not manager.menu_start_new_game(save, vegetation):
			return false
	elif not _sim.load_game(save):
		return false
	else:
		manager._refresh_after_world_load()
	# The manager's own frames make the bins, the sheds and the streets' dirt. Whether it ran one
	# before it stops here depends on when the scene was added: in a launch's first load it may not.
	manager.drive_mode._make_sweeper()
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
	# The players' temporal upscaling, to check detail near a pixel's size.
	var render_scale := float(_job.get("render_scale", 1.0))
	if render_scale < 1.0:
		root.scaling_3d_mode = load("res://scripts/core/game_settings.gd").temporal_upscaler()
		root.scaling_3d_scale = render_scale
		root.screen_space_aa = Viewport.SCREEN_SPACE_AA_DISABLED
	for child in _scene.get_children():
		if child is CanvasLayer:
			child.visible = false
	_show_notices(false)
	_ui = _scene.get_node("MainUI")
	_tool = null
	_terrain = _scene.get_node("Terrain")
	manager.terrain_brush.set_process(false)
	var visual: Dictionary = _job.get("visual", {}).duplicate()
	visual.merge(shot_visual, true)
	var console: Node = root.get_node_or_null("DebugConsole")
	for mode in visual:
		if console == null or not console.set_visual_mode(str(mode), str(visual[mode])):
			push_error("STILLS: the visual mode %s %s was refused" % [mode, visual[mode]])
			return false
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
	_camera.fov = float(view.get("fov", _job.get("fov", 60.0)))
	var anchor: Node3D = _patch if _patch != null else _tiles
	if view.has("patch_eye") and anchor != null:
		# Patch-relative Blender-frame camera (understory_patch.gd world_point).
		var e: Array = view["patch_eye"]
		var t: Array = view["patch_target"]
		_camera.position = anchor.world_point(_sim, Vector3(e[0], e[1], e[2]))
		_camera.look_at(anchor.world_point(_sim, Vector3(t[0], t[1], t[2])), Vector3.UP)
		return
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
		var bits := float(asked.get("lamps", 0)) + (LOAD_HIDDEN if asked.get("empty", false) else 0.0)
		var custom := Color(0.0, 0.0, bits, float(asked.get("paint", 0)))
		var closeup: bool = asked.get("closeup", false)
		for tier in 1 if closeup else VehicleResources.TIERS:
			var cars := MultiMesh.new()
			cars.transform_format = MultiMesh.TRANSFORM_3D
			cars.use_custom_data = true
			cars.mesh = resources.driven_mesh(look) if closeup \
				else resources.mesh_for_bucket(look * VehicleResources.TIERS + tier)
			cars.instance_count = 1
			cars.set_instance_transform(0, pose)
			cars.set_instance_custom_data(0, custom)
			var node := MultiMeshInstance3D.new()
			node.multimesh = cars
			_scene.add_child(node)
			_stood.append(node)

# The view's trial look, added by a script outside the project; returns what it says of itself.
func _add_trial(trial: Dictionary) -> Dictionary:
	if trial.is_empty():
		return {}
	var script: GDScript = load(str(trial["script"]))
	if script == null or not script.can_instantiate():
		push_error("STILLS: the trial %s does not load" % trial["script"])
		_failed = true
		return {}
	var node: Node3D = script.new()
	_scene.add_child(node)
	_stood.append(node)
	return node.show_trial(_sim, _scene, trial)

# The held view's mean triangles, draw calls, wall frame time and GPU render time a frame over
# COST_FRAMES, vsync off for them (the GPU time reads 0 where the driver has no timestamps).
func _view_cost() -> Dictionary:
	var viewport := root.get_viewport_rid()
	RenderingServer.viewport_set_measure_render_time(viewport, true)
	var vsync := DisplayServer.window_get_vsync_mode()
	DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
	for frame in 10:
		await process_frame
	var triangles := 0.0
	var draws := 0.0
	var gpu_ms := 0.0
	var started := Time.get_ticks_usec()
	for frame in COST_FRAMES:
		await process_frame
		triangles += RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_PRIMITIVES_IN_FRAME)
		draws += RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_DRAW_CALLS_IN_FRAME)
		gpu_ms += RenderingServer.viewport_get_measured_render_time_gpu(viewport)
	var frame_ms := float(Time.get_ticks_usec() - started) / 1000.0 / COST_FRAMES
	DisplayServer.window_set_vsync_mode(vsync)
	return {"triangles": triangles / COST_FRAMES, "draws": draws / COST_FRAMES,
		"frame_ms": frame_ms, "gpu_ms": gpu_ms / COST_FRAMES}

# Uses the live stroke path for shot setup and same-camera edit sequences.
func _paint_samples(shot: Dictionary) -> void:
	for i in shot.get("biome_paint", []).size():
		var paint: Dictionary = shot["biome_paint"][i]
		var at := Vector2(paint["at"][0], paint["at"][1])
		var result: Dictionary = _sim.paint_biome(at, float(paint["radius"]), int(paint["class"]), i + 1, true)
		_sim.end_biome_stroke()
		print("STILLS biome paint %s r %s class %s: %s" % [at, paint["radius"], paint["class"], result])
		if int(result.get("refusal", 0)) != 0 or int(result.get("changed", 0)) == 0:
			_failed = true
			push_error("STILLS: the biome paint at %s changed nothing: %s" % [at, result])

# A view's edits before it is shot, so a run of views can show the world before and after one:
# `remove` ({at: [x, z], radius}) clears the plants in a disc as the vegetation tool's Remove
# does, and `brush` ({at: [x, z], radius}, or false) shows or hides the brush footprint the
# vegetation and biome tools draw on the ground. `vegetation_near_m` sets the vegetation's near
# range probe override (0 for the authored range) and restarts its patches, so one pose can show
# a yard's hedge modules and, nearer than the authored range, its distant hedge runs.
func _view_edits(view: Dictionary) -> void:
	for mode in view.get("visual", {}):
		if not root.get_node("DebugConsole").set_visual_mode(str(mode), str(view["visual"][mode])):
			_failed = true
			push_error("STILLS: refused visual mode %s" % mode)
	if view.has("weather") and not view.has("look"):
		# Instant, so a view shoots the scenario settled; held until a later view changes it.
		_sim.set_weather_scenario(int(view["weather"]), 0.0)
	_paint_samples(view)
	if view.has("demolish_house"):
		var at: Array = view.demolish_house
		var target: Dictionary = _sim.get_bulldoze_target_at(at[0], at[1], true)
		if target.get("kind") != "building":
			_failed = true
			push_error("Expected a house at %s, got %s" % [at, target])
		else:
			_sim.bulldoze_at(at[0], at[1], true)
	if view.has("vegetation_near_m"):
		var vegetation: Node = _scene.get_node("Vegetation")
		vegetation.near_range_override_m = float(view["vegetation_near_m"])
		vegetation.rebuild_from_simulation_state()
	if view.has("road"):
		# A two-lane road on the ground between two world points, waited for until the network
		# publishes it (at most 30 s); the view's settle then waits for the terrain under it.
		var road: Dictionary = view["road"]
		var generation: int = _sim.get_network_render_generation()
		_road(road)
		var deadline := Time.get_ticks_msec() + 30000
		while _sim.get_network_render_generation() == generation and Time.get_ticks_msec() < deadline:
			await process_frame
		print("STILLS road %s to %s: %s" % [road.get("from", road.get("points", [null])[0]), road.get("to", road.get("points", [null])[-1]),
			"published" if _sim.get_network_render_generation() != generation else "not published"])
	if view.has("remove"):
		var remove: Dictionary = view["remove"]
		var at := Vector2(remove["at"][0], remove["at"][1])
		var removed: int = _sim.remove_vegetation_at(at, float(remove["radius"]), 0)
		print("STILLS remove %s r %s: %d plants" % [at, remove["radius"], removed])
	if view.has("terrain_cursor"):
		var cursor = view["terrain_cursor"]
		if cursor is Dictionary:
			RenderingServer.global_shader_parameter_set("terrain_brush_cursor",
				Vector4(cursor["at"][0], cursor["at"][1], float(cursor["radius"]), 0.0))
			RenderingServer.global_shader_parameter_set("terrain_brush_grade", Vector4.ZERO)
		RenderingServer.global_shader_parameter_set("terrain_brush_enabled", cursor is Dictionary)
	if view.has("brush"):
		var brush = view["brush"]
		if brush is Dictionary:
			RenderingServer.global_shader_parameter_set("vegetation_brush_footprint",
				Vector3(brush["at"][0], brush["at"][1], float(brush["radius"])))
			RenderingServer.global_shader_parameter_set("vegetation_brush_color",
				_sim.get_biome_debug_colors()[int(brush["class"])] if brush.has("class") else Color(0.95, 0.35, 0.25, 1.0))
		RenderingServer.global_shader_parameter_set("vegetation_brush_enabled", brush is Dictionary)

# Until the terrain is clean, and it and the forest floor are settled three frames running (at most 60 s), then `frames` more.
func _settle(frames: int) -> bool:
	var deadline := Time.get_ticks_msec() + 60000
	var stable := 0
	var stream: Node = _terrain.get_node_or_null("../StreamNode")
	while stable < 3 and Time.get_ticks_msec() < deadline:
		await process_frame
		var ready: bool = not _sim.is_terrain_dirty() and _terrain.is_render_settled()
		for drawing: Node in _parcel_drawings:
			ready = ready and (not drawing.has_method("settled") or drawing.settled())
		# Empty without a forest floor, and on a tree that streams it in the script.
		var floor_now: Dictionary = stream.get_floor_status() if stream != null and stream.has_method("get_floor_status") else {}
		ready = ready and floor_now.get("rests", true)
		stable = stable + 1 if ready else 0
	for frame in frames:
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

# The simulation at normal speed for `seconds`, then paused again as the load left it.
func _run_for(seconds: float) -> void:
	_sim.set_simulation_speed(1.0)
	var until := Time.get_ticks_msec() + int(seconds * 1000.0)
	while Time.get_ticks_msec() < until:
		await process_frame
	_sim.set_simulation_speed(0.0)
	for frame in 2:
		await process_frame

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

# Opens the view's window or sets its tool's state and the interface; returns what they say (for
# the zoning tool its status line, the hover's and the drag's answers), empty for a view with
# none of these.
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
	if view.has("overlay"):
		# As the View menu opens it, with the interface and so its legend.
		_scene.get_node("InputManager").menu_set_overlay_mode(OVERLAY_MODES[view["overlay"]])
		_ui.visible = true
		await process_frame
		var legend: Variant = _ui.get("view_legend")
		if legend == null or not legend.visible:
			return {"legend": []}
		return {"legend": legend.find_children("*", "Label", true, false).map(func(label: Label) -> String: return label.text)}
	var pointer: Dictionary = view.get("pointer", {})
	var ui := bool(view.get("ui", false)) or view.has("tooltip")
	if pointer.is_empty() and not ui:
		return {}
	if view.has("tooltip"):
		push_error("STILLS: the zoning tiles have no tooltip card (%s)" % view["tooltip"])
		_failed = true
	var menu: Node = _ui.build_menu
	var input: Node = _scene.get_node("InputManager")
	# As a value tile of the Zoning page picks it: the tool and its drawings on, the strip shown.
	menu.pick_in("zoning", "value:%d" % int(pointer.get("value", input.paint_tool.value)))
	if not input.is_land_paint():
		push_error("STILLS: the zoning tool did not start")
		_failed = true
		return {}
	_tool = input.paint_tool
	await process_frame
	_tool.active = true
	menu.pick("control:%d" % (1 if str(pointer.get("control", "street")) == "block" else 0))
	_ui.visible = ui
	root.set_disable_input(false)
	# The menu draws its strip a deferred call after a pick.
	await process_frame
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
	var hover: Dictionary = _tool.hover
	var drag: Dictionary = _tool.preview
	return {"status": menu.zoning.status_text(), "hover_found": bool(hover.get("found", false)),
		"hover_status": str(hover.get("status", "")), "drag_active": bool(drag.get("active", false)),
		"drag_status": str(drag.get("status", "")), "snaps": drag.get("snaps", 0),
		"previewed": input.parcel_outlines.preview_chunks().size()}

# The input manager's own HUD lines (`undo_notice.gd`), shown only beside a window.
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
		_economy.show_page(str(asked["economy"]))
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

# Closes what `_pose` opened: a drag is cancelled by a right-click, the hover cleared, the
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
	if view.has("overlay"):
		_scene.get_node("InputManager").menu_set_overlay_mode(0)
		_ui.visible = false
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

# Time a cold traverse before replaying it with synchronous readbacks. Keep the
# cursor ray fixed so a crop proportional to inverse range tracks one patch.
func _zoom(folder: String, steps: int, cursor: Array) -> void:
	var cam := root.get_camera_3d()
	var start := cam.global_position
	var uv := Vector2(cursor[0], cursor[1])
	var ray := cam.project_ray_normal(root.get_visible_rect().size * uv)
	var distance := 0.0
	for metre in 3000:
		var point := start + ray * metre
		if point.y <= _sim.get_world_surface_height(Vector2(point.x, point.z)):
			distance = metre
			break
	if distance <= 8.0 or steps < 1:
		push_error("Zoom needs a ground target beyond 8 m and positive steps")
		_failed = true
		return
	DirAccess.make_dir_recursive_absolute(folder)
	var rows := []
	var vsync := DisplayServer.window_get_vsync_mode()
	DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
	for capture in [false, true]:
		for warm in 30:
			await process_frame
		await RenderingServer.frame_post_draw
		var last := Time.get_ticks_usec()
		for i in range(2 * steps + 1):
			var t := 1.0 - absf(float(i - steps) / steps)
			var metres := distance * pow(8.0 / distance, t)
			cam.global_position = start + ray * (distance - metres)
			await process_frame
			await RenderingServer.frame_post_draw
			var now := Time.get_ticks_usec()
			if capture:
				var image := root.get_texture().get_image()
				if image.save_png(folder.path_join("%04d.png" % i)) != OK:
					_failed = true
				rows[i]["replay_ms"] = (now - last) / 1000.0
				last = Time.get_ticks_usec()
			else:
				rows.append({"cursor": cursor, "range": metres, "ms": (now - last) / 1000.0,
					"tri": RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_PRIMITIVES_IN_FRAME),
					"draws": RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_DRAW_CALLS_IN_FRAME),
					"pipelines": RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_PIPELINE_COMPILATIONS_DRAW)})
				last = now
	DisplayServer.window_set_vsync_mode(vsync)
	var file := FileAccess.open(folder.path_join("frames.json"), FileAccess.WRITE)
	file.store_string(JSON.stringify(rows, " "))

func _road(road: Dictionary) -> void:
	var points := PackedVector3Array()
	for at: Array in road.get("points", [road.get("from"), road.get("to")]):
		var xz := Vector2(at[0], at[1])
		points.append(Vector3(xz.x, float(_sim.get_world_surface_height(xz)), xz.y))
	var lanes := 0 if road.get("walkway", false) else 1
	# `rural`: 80 km/h without sidewalks, street lights or zoning; the tool's attributes stay set after it.
	if road.get("rural", false):
		var refusal := str(_sim.set_road_tool_attributes(80, 0, false, false))
		if not refusal.is_empty():
			push_error("Rural road refused: %s" % refusal)
			_failed = true
	_sim.add_road(points, lanes, lanes)

func _sequence(folder: String, edit: Dictionary) -> void:
	DirAccess.make_dir_recursive_absolute(folder)
	var camera := root.get_camera_3d()
	var pose := camera.global_transform
	var fov := camera.fov
	var generation: int = _sim.get_network_render_generation()
	var rows := []
	var images: Array[Image] = [root.get_texture().get_image()]
	var vsync := DisplayServer.window_get_vsync_mode()
	DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
	await RenderingServer.frame_post_draw
	var last := Time.get_ticks_usec()
	if edit.has("road"):
		_road(edit.road)
	elif edit.has("restore_house"):
		var at: Array = edit.restore_house
		if _sim.get_bulldoze_target_at(at[0], at[1], true).get("kind") == "building" or not _sim.undo_action():
			push_error("Missing demolition or undo refused")
			_failed = true
	else:
		_paint_samples(edit)
	for i in int(edit.get("frames", 120)):
		await process_frame
		await RenderingServer.frame_post_draw
		var now := Time.get_ticks_usec()
		var tri := RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_PRIMITIVES_IN_FRAME)
		images.append(root.get_texture().get_image())
		var end := Time.get_ticks_usec()
		rows.append({"ms": (now - last) / 1000.0, "read_ms": (end - now) / 1000.0, "tri": tri})
		last = end
	if edit.has("restore_house"):
		var at: Array = edit.restore_house
		if _sim.get_bulldoze_target_at(at[0], at[1], true).get("kind") != "building":
			push_error("House missing after undo")
			_failed = true
	DisplayServer.window_set_vsync_mode(vsync)
	if edit.has("road") and generation == _sim.get_network_render_generation():
		push_error("No road publication in edit window")
		_failed = true
	# Compare the held tail with the same pose after visiting the edited ground.
	_aim({"name": "visit", "h": edit.visit})
	await _settle(120)
	camera.fov = fov
	camera.global_transform = pose
	camera.current = true
	await _settle(120)
	await RenderingServer.frame_post_draw
	images.append(root.get_texture().get_image())
	for i in images.size():
		if images[i].save_jpg(folder.path_join("%04d.jpg" % i), 0.96) != OK:
			_failed = true
	var file := FileAccess.open(folder.path_join("frames.json"), FileAccess.WRITE)
	file.store_string(JSON.stringify(rows, " "))

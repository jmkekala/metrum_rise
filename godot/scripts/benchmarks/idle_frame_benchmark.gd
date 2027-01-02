# SPDX-License-Identifier: GPL-3.0-or-later

## Idle-frame matrix on the gameplay harness: loads the pinned world, holds the camera still at
## fixed poses and records steady-state frame cost with no edits, agents or input.
## Each pose is measured once per render variant so a feature's share of the frame is a matched
## difference, not a profile estimate. Capture windows are printed in engine microseconds so a
## native profile of the same run can be cut to the idle frames.
## Camera paths (METRUM_IDLE_BENCH_PATHS) then move the camera a fixed step per frame, so the
## streaming, LOD and vegetation work a moving view causes is measured on the same frames each run.
## METRUM_IDLE_BENCH_VSYNC=1 keeps vsync on (and METRUM_GAMEPLAY_BENCHMARK_MAX_FPS applies), so path
## frame pacing can be compared against the display refresh rather than measured as throughput.
## METRUM_BENCH_FOREST (any gameplay benchmark) starts a new game on the pinned world with the new-game dialog's
## forest, "less" or "more", or that many canopy stems per hectare, instead of the default forest.
## METRUM_IDLE_BENCH_VIEWS adds explicit camera views, "name:x,z,yaw,pitch,distance;...".
## METRUM_IDLE_BENCH_TREE_FAR_M draws trees out to that distance, for comparing far stands drawn
## as trees with the terrain standing in for them.
## METRUM_IDLE_BENCH_FIELD="x,z,width,depth" (world metres) paints a grain field's overlay over that
## rectangle for the renderers only (no farm, no simulation state), so a save without fields still
## shows the grain's ground and blades.
## METRUM_IDLE_BENCH_RENDER_SCALE=0.67 (say) renders the 3D at that scale upscaled with FSR 2, as the
## Graphics setting does (benchmark runs otherwise ignore the player's settings).
## METRUM_IDLE_BENCH_TERRAIN is retained as an ignored matrix label for old launch scripts; every
## pose now uses the production graded terrain.
extends RefCounted

const TreeSpecies := preload("res://scripts/renderers/tree_species.gd")
const InputManager := preload("res://scripts/core/input_manager.gd")
const GameSettings := preload("res://scripts/core/game_settings.gd")

# Offsets are from the world centre, so poses stay meaningful for any pinned world.
const POSES := [
	{"name": "overview", "offset": Vector2(0.0, 0.0), "radius": 900.0},
	{"name": "mid", "offset": Vector2(2000.0, -1500.0), "radius": 400.0},
	{"name": "close", "offset": Vector2(-1500.0, 2000.0), "radius": 120.0},
	{"name": "ground", "offset": Vector2(-1500.0, 2000.0), "radius": 12.0},
	# One of the densest canopy cells on Kuopio (about 510 trees per 400 m cell, the generator's top).
	{"name": "forest", "offset": Vector2(2400.0, 1600.0), "radius": 150.0},
	{"name": "forest_low", "offset": Vector2(2400.0, 1600.0), "radius": 30.0},
	# Among Kuopio's steepest ground (slopes above 1 over 10 m), for the cliff and relief shading.
	{"name": "cliff", "offset": Vector2(-2900.0, 2500.0), "radius": 150.0},
	{"name": "cliff_low", "offset": Vector2(-2900.0, 2500.0), "radius": 40.0},
	# Saved-city poses; pair them with METRUM_IDLE_BENCH_SAVE_PATH and METRUM_IDLE_BENCH_CENTRE.
	{"name": "city", "offset": Vector2(0.0, 0.0), "radius": 60.0},
	{"name": "city_low", "offset": Vector2(0.0, 0.0), "radius": 20.0},
	# The camera as the world loaded it (a save's own view), and that view tilted up to its pitch
	# limit, nearly level, so the sky and clouds fill the upper half of the frame.
	{"name": "saved"},
	{"name": "saved_sky", "look_up": true},
]
# Per-frame camera paths from `from` to `to` (offsets from the world centre) with the orbit radius
# interpolated geometrically. `turns` orbits the view about the moving pivot by that many full
# turns. Steps are per frame, not per second, so every run visits the same poses.
const PATHS := [
	{"name": "pan_high", "from": Vector2(-3000.0, 0.0), "to": Vector2(3000.0, 0.0), "radius": [400.0, 400.0]},
	{"name": "pan_low", "from": Vector2(-2250.0, 2000.0), "to": Vector2(-750.0, 2000.0), "radius": [120.0, 120.0]},
	{"name": "zoom_in", "from": Vector2(0.0, 0.0), "to": Vector2(0.0, 0.0), "radius": [900.0, 30.0]},
	{"name": "orbit_high", "from": Vector2(0.0, 0.0), "to": Vector2(0.0, 0.0), "radius": [400.0, 400.0], "turns": 1.0},
	{"name": "orbit_low", "from": Vector2(-1500.0, 2000.0), "to": Vector2(-1500.0, 2000.0), "radius": [120.0, 120.0], "turns": 1.0},
]
const DEFAULT_PATH_FRAMES := 600
const SLOW_FRAME_MS := 33.3
# The relief_* variants are the full frame with the ground's relief light (`RENDER-78`) at that
# strength and form (x strength, y form: 0 add, 1 ratio); `relief_0` is the light before it.
# Every other variant draws the project's default.
const RELIEF_VARIANTS := {"relief_0": Vector2(0.0, 0.0), "relief_05": Vector2(0.5, 0.0),
	"relief_10": Vector2(1.0, 0.0), "relief_15": Vector2(1.5, 0.0), "relief_ratio": Vector2(1.0, 1.0),
	"relief_ratio2": Vector2(2.0, 1.0)}
const RELIEF_GLOBAL := "terrain_relief_light"
const VARIANTS := ["full", "relief_0", "relief_05", "relief_10", "relief_15", "relief_ratio", "relief_ratio2", "no_vegetation", "no_floor", "no_grass", "no_ssil_glow", "no_ssil", "no_glow", "no_shadows", "minimal", "no_water", "no_terrain", "no_clouds", "no_cloud_shadows", "no_pcss", "no_blend_splits", "filter2", "filter3", "low", "no_casters"]
const ShadowVariants := preload("res://scripts/benchmarks/shadow_variants.gd")
const EffectVariants := preload("res://scripts/benchmarks/effect_variants.gd")
# This matrix's names for the shared shadow variants; any other variant keeps full shadows.
const SHADOW_VARIANTS := {"no_shadows": "none", "minimal": "none", "no_blend_splits": "no_blend"}
const DEFAULT_WARMUP_FRAMES := 120
const DEFAULT_CAPTURE_FRAMES := 600

var _report: Dictionary
var _environment: Environment
var _sun: DirectionalLight3D
var _vegetation: Node
var _grass: Node
var _water: Node3D
var _terrain: Node3D
var _lighting: Node
var _path_t := 0.0

func run(bench: Node) -> void:
	var main := bench.get_parent()
	_environment = (main.get_node("WorldEnvironment") as WorldEnvironment).environment
	_sun = main.get_node("DirectionalLight3D")
	_vegetation = main.get_node("Vegetation")
	_grass = main.get_node("Grass")
	_water = main.get_node("Water")
	_terrain = main.get_node("Terrain")
	_lighting = main.get_node("SceneLighting")
	var vsync := OS.get_environment("METRUM_IDLE_BENCH_VSYNC") == "1"
	Engine.max_fps = bench._environment_int("METRUM_GAMEPLAY_BENCHMARK_MAX_FPS", 0, 0) if vsync else 0
	if bench.mode != "headless":
		DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_ENABLED if vsync else DisplayServer.VSYNC_DISABLED)
		DisplayServer.window_set_title("Metrum Rise - idle frame benchmark")
	var viewport_rid := bench.get_viewport().get_viewport_rid()
	RenderingServer.viewport_set_measure_render_time(viewport_rid, true)
	var warmup_frames: int = bench._environment_int("METRUM_IDLE_BENCH_WARMUP_FRAMES", DEFAULT_WARMUP_FRAMES, 0)
	var capture_frames: int = bench._environment_int("METRUM_IDLE_BENCH_FRAMES", DEFAULT_CAPTURE_FRAMES, 10)
	var variants := _selected(OS.get_environment("METRUM_IDLE_BENCH_VARIANTS"), VARIANTS)
	# Any other sun-shadow variant `shadow_variants.gd` knows (`RENDER-15`) and the graphics levels of
	# `effect_variants.gd`, in the order asked.
	for name in OS.get_environment("METRUM_IDLE_BENCH_VARIANTS").split(",", false):
		if not name in VARIANTS and (ShadowVariants.is_known(name) or EffectVariants.is_levels(name)):
			variants.append(name)
	_report = {
		"schema_version": 1, "benchmark": "idle_frame", "success": false, "mode": bench.mode,
		"runtime": bench._runtime_metadata(), "warmup_frames": warmup_frames,
		"capture_frames": capture_frames, "variants": variants, "phases": [], "samples": [],
		"vsync": vsync, "max_fps": Engine.max_fps,
		"timing_contract": "steady-state frames with vsync and max_fps off unless vsync is set; frame_ms is process-frame wall time, render_cpu/gpu are RenderingServer viewport measurements",
	}
	bench._metrics = _report

	_report["terrain"] = "graded"
	# Probe: draw trees out to this distance instead of the level's (the ground stands in
	# from there on), so a stand drawn as trees can be compared with the ground standing in.
	var tree_far_m := float(OS.get_environment("METRUM_IDLE_BENCH_TREE_FAR_M"))
	if tree_far_m > 0.0:
		_vegetation.far_range_override_m = tree_far_m
	_report["tree_far_override_m"] = tree_far_m
	var load_start_us := Time.get_ticks_usec()
	print("[IDLE_BENCH] LOAD_BEGIN t_us=%d" % load_start_us)
	var save_path := OS.get_environment("METRUM_IDLE_BENCH_SAVE_PATH")
	var loaded: bool
	if not save_path.is_empty():
		loaded = bench.input_manager.menu_load_game_from_path(save_path)
	else:
		loaded = bench._load_benchmark_world()
	_report["forest"] = OS.get_environment("METRUM_BENCH_FOREST") if save_path.is_empty() else ""
	if not loaded:
		bench._fail("failed to load %s" % (save_path if not save_path.is_empty() else bench.world_path))
		return
	# A saved city keeps its agents; hold the simulation so only rendering varies.
	bench.input_manager.set_simulation_speed(0.0)
	# Fixed daylight so screenshots of saved cities compare like with like.
	# A fractional hour places the sun at a chosen elevation (day_cycle.gd's solar solve).
	var hour := OS.get_environment("METRUM_IDLE_BENCH_HOUR")
	bench.get_parent().menu_set_time_of_day(float(hour) if hour.is_valid_float() else 10.0)
	print("[IDLE_BENCH] SUN hour=%s elevation_deg=%.3f" % [hour, _lighting.current_sample().sun_elevation_deg])
	# Optional weather scenario index (0 clear .. 3 storm); unset keeps the world's own weather.
	var weather: int = bench._environment_int("METRUM_IDLE_BENCH_WEATHER", -1, 0)
	if weather >= 0:
		bench.get_parent().menu_set_weather(weather)
	var load_call_ms: float = bench._elapsed_ms(load_start_us)
	# The load to the world's ready (T53 (a)): the first of three settled frames in a row, when the
	# load flow hands the game over.
	var ready := await _wait_for_settled(bench, load_start_us)
	_report.phases.append(ready.merged({"phase": "load_to_settled"}))
	print("[IDLE_BENCH] SETTLED t_us=%d load_call_ms=%.1f load_to_settled_ms=%.1f frames=%d handed_over=%s near_ready_ms=%.1f near_ready_frames=%d handed_over_ms=%.1f handed_over_frames=%d after_handover_frames=%d after_handover_max_ms=%.1f after_handover_over_16_7=%d after_handover_over_33_3=%d" % [
		Time.get_ticks_usec(), load_call_ms, float(ready.ms), int(ready.frames), str(ready.handed_over),
		float(ready.near_ready_ms), int(ready.near_ready_frames), float(ready.handed_over_ms), int(ready.handed_over_frames),
		int(ready.after_handover_frames), float(ready.after_handover_max_ms), int(ready.after_handover_over_16_7), int(ready.after_handover_over_33_3)])
	# The graded pages at the world's ready (docs/terrain.md "Pages and the row atlas"): the tiles
	# installed and exhausted, the desired tiles per level, and per level the pages, slots and
	# atlas layers with their free parts.
	var graded_tiles: Variant = _terrain.get("graded_tiles")
	if graded_tiles != null:
		var pools: Dictionary = graded_tiles.get_pool_counters()
		var per_level := func(prefix: String) -> Array: return [0, 1, 2, 3].map(func(code: int) -> int: return int(pools.get("%s_%d" % [prefix, code], 0)))
		print("[IDLE_BENCH] GRADED installed=%d exhausted=%d pool_exhausted=%d desired_by_level=%s pages=%s slots=%s free=%s layers=%s free_layers=%s pool_bytes=%d layer_limit=%d block_patches=%d pages_created=%d page_moves=%d" % [
			int(pools["installed"]), int(pools["exhausted"]), int(pools["pool_exhausted"]), str(pools["desired_by_level"]),
			str(per_level.call("pages")), str(per_level.call("slots")), str(per_level.call("free")), str(per_level.call("layers")),
			str(per_level.call("free_layers")), int(pools["pool_bytes"]), int(pools["layer_limit"]), int(pools["block_patches"]),
			int(pools["pages_created"]), int(pools["page_moves"])])
	# Godot's own video memory accounting at the world's ready, by kind (T56's attribution), MiB.
	print("[IDLE_BENCH] VIDEO_MEMORY textures=%.1f buffers=%.1f total=%.1f" % [
		RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TEXTURE_MEM_USED) / 1048576.0,
		RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_BUFFER_MEM_USED) / 1048576.0,
		RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_VIDEO_MEM_USED) / 1048576.0])
	# The road chunks as built (road surfaces have no level of detail): chunks, surfaces (one draw
	# each where in view) and triangles, what a whole-map view would draw (terrain.md T55).
	var road_tool: Node = main.get_node_or_null("RoadTool")
	if road_tool != null:
		var chunks: Dictionary = road_tool.chunks.chunks
		var surfaces := 0
		var triangles := 0
		for instance: Variant in chunks.values():
			var mesh: Mesh = (instance as MeshInstance3D).mesh if instance is MeshInstance3D else null
			if mesh == null:
				continue
			# The server's surfaces: a hydrated chunk's are only there (`RENDER-52` part 2).
			for surface in RenderingServer.mesh_get_surface_count(mesh.get_rid()):
				surfaces += 1
				triangles += RenderingServer.mesh_get_surface(mesh.get_rid(), surface)["vertex_count"] / 3
		print("[IDLE_BENCH] ROADS chunks=%d surfaces=%d triangles=%d" % [chunks.size(), surfaces, triangles])
	var load_wait: Dictionary = await bench._wait_for_idle(bench.settle_timeout_sec)
	_report.phases.append({"phase": "world_load", "load_call_ms": load_call_ms,
		"settle_ms": load_wait.get("elapsed_ms", 0.0), "total_ms": bench._elapsed_ms(load_start_us)})
	print("[IDLE_BENCH] LOAD_END t_us=%d load_call_ms=%.1f total_ms=%.1f" % [
		Time.get_ticks_usec(), load_call_ms, bench._elapsed_ms(load_start_us)])
	if not bool(load_wait.get("ok", false)):
		bench._fail("world render work did not settle", load_wait)
		return
	# Apart from the load's own time: the cell sets the graded renderer builds after it.
	var load_builds := await _wait_for_cell_builds(bench)
	_report.phases.append(load_builds.merged({"phase": "cell_set_builds"}))
	if not bool(load_builds.ok):
		bench._fail("the cell set builds did not finish", load_builds)
		return

	var field_text := OS.get_environment("METRUM_IDLE_BENCH_FIELD").split(",", false)
	if field_text.size() == 4:
		_paint_field(Vector4(float(field_text[0]), float(field_text[1]), float(field_text[2]),
			float(field_text[3])))
	var render_scale := OS.get_environment("METRUM_IDLE_BENCH_RENDER_SCALE")
	if render_scale.is_valid_float():
		var root := bench.get_tree().root
		root.scaling_3d_mode = Viewport.SCALING_3D_MODE_FSR2
		root.scaling_3d_scale = float(render_scale)
		root.screen_space_aa = Viewport.SCREEN_SPACE_AA_DISABLED
		_report["render_scale"] = float(render_scale)
	var centre := Vector2.ZERO
	var centre_text := OS.get_environment("METRUM_IDLE_BENCH_CENTRE").split(",", false)
	if centre_text.size() == 2:
		centre = Vector2(float(centre_text[0]), float(centre_text[1]))
	var loaded_view: PackedFloat32Array = bench.camera.get_view_state()
	for pose in _selected_poses(OS.get_environment("METRUM_IDLE_BENCH_POSES")):
		# Every pose starts from the loaded view, so one pose's tilt never carries into the next.
		bench.camera.set_view_state(loaded_view)
		if pose.has("offset"):
			var xz: Vector2 = centre + pose.offset
			var y := float(bench.simulation_node.get_world_surface_height(xz))
			bench.camera.focus_on(Vector3(xz.x, y, xz.y), pose.radius)
		if pose.has("view"):
			# An explicit orbit view, offset from the world centre: [x, z, yaw, pitch, distance].
			var v: Array = pose.view
			var vxz: Vector2 = centre + Vector2(v[0], v[1])
			var vy := float(bench.simulation_node.get_world_surface_height(vxz))
			bench.camera.set_view_state(PackedFloat32Array([vxz.x, vy, vxz.y, v[2], v[3], v[4], 0.0]))
		if pose.get("look_up", false):
			# orbit() clamps the pitch, so an oversized upward drag lands exactly on the limit.
			bench.camera.orbit(Vector2(0.0, -100000.0))
		for variant in variants:
			_apply_variant(variant)
			var settle: Dictionary = await bench._wait_for_idle(bench.settle_timeout_sec)
			if not bool(settle.get("ok", false)):
				bench._fail("pose %s/%s did not settle" % [pose.name, variant], settle)
				return
			var builds := await _wait_for_cell_builds(bench)
			if not bool(builds.ok):
				bench._fail("pose %s/%s: the cell set builds did not finish" % [pose.name, variant], builds)
				return
			for i in range(warmup_frames):
				await bench.get_tree().process_frame
			var activity_before := _activity_counters()
			var sample := await _capture(bench, viewport_rid, capture_frames)
			var activity_after := _activity_counters()
			sample.merge({"pose": pose.name, "variant": variant, "settle_ms": settle.elapsed_ms,
				"cell_builds": builds, "graded_activity": _counter_delta(activity_before, activity_after)})
			# The backdrop's cells and the map's patches in view by what draws them (`TERRAIN-41` D2).
			var stream: Node = bench.get_tree().current_scene.get_node_or_null("StreamNode")
			if stream != null and stream.has_method("get_backdrop"):
				sample["backdrop"] = stream.get_backdrop()
				# The draws the vegetation holds of its limit, and the patches it has no room for.
				var plants: Dictionary = stream.get_stream_status().get("vegetation", {})
				sample["vegetation"] = plants
				print("[IDLE_BENCH] vegetation slots=%s spare=%s blocked=%s installed=%s" % [
					plants.get("slots_live"), plants.get("slots_spare"), plants.get("blocked"), plants.get("installed")])
			# Optional visual baseline: the last captured frame, for before/after image diffs.
			var screenshot_dir := OS.get_environment("METRUM_IDLE_BENCH_SCREENSHOT_DIR")
			if not screenshot_dir.is_empty():
				# Trees at rest: their sway follows the weather's wind clock (weather_wind.x, never
				# TIME), which stops wherever the run paused it, so a swaying shot would hang on that.
				_set_vegetation_wind(0.0)
				await bench.get_tree().process_frame
				await bench.get_tree().process_frame
				DirAccess.make_dir_recursive_absolute(screenshot_dir)
				var screenshot_path := screenshot_dir.path_join("%s-%s.png" % [pose.name, variant])
				bench.get_viewport().get_texture().get_image().save_png(screenshot_path)
				sample["screenshot"] = screenshot_path
				_set_vegetation_wind(1.0)
			_report.samples.append(sample)
			print("[IDLE_BENCH] %-8s %-14s frame p50=%.2f p95=%.2f ms  process=%.2f  render_cpu=%.2f gpu=%.2f  draws=%d objects=%d prims=%d  t_us=%d..%d" % [
				pose.name, variant, sample.frame_ms.p50, sample.frame_ms.p95, sample.process_ms.p50,
				sample.render_cpu_ms.p50, sample.render_gpu_ms.p50, sample.draw_calls,
				sample.objects, sample.primitives, sample.t_begin_us, sample.t_end_us])
	_apply_variant("full")
	var path_frames: int = bench._environment_int("METRUM_IDLE_BENCH_PATH_FRAMES", DEFAULT_PATH_FRAMES, 10)
	for path in _selected(OS.get_environment("METRUM_IDLE_BENCH_PATHS"), PATHS.map(func(p): return p.name)):
		var definition: Dictionary = PATHS.filter(func(p): return p.name == path)[0]
		_focus_path(bench, centre, definition, 0.0)
		var settle: Dictionary = await bench._wait_for_idle(bench.settle_timeout_sec)
		if not bool(settle.get("ok", false)):
			bench._fail("path %s did not settle at its start" % path, settle)
			return
		for i in range(warmup_frames):
			await bench.get_tree().process_frame
		# The residency margin's check over the path (T53 (a)): patches drawing nothing within the
		# view's reach, and the longest a patch drew nothing.
		var graded: Variant = _terrain.get("graded_tiles")
		var unready_before := 0
		if graded != null and graded.counters.has("unready_in_view"):
			unready_before = int(graded.counters["unready_in_view"])
			# The book's counters since `RENDER-32-K` part 7 (`counters` is a copy on each read).
			graded._book.reset_maxima(PackedStringArray(["unready_in_view_max", "ready_ms_max", "ready_frames_max"]))
		var sample := await _capture(bench, viewport_rid, path_frames,
			func(frame: int): _focus_path(bench, centre, definition, float(frame + 1) / path_frames))
		if graded != null and graded.counters.has("unready_in_view"):
			sample["unready_in_view"] = int(graded.counters["unready_in_view"]) - unready_before
			for name in ["unready_in_view_max", "ready_ms_max", "ready_frames_max"]:
				sample[name] = int(graded.counters[name])
			print("[IDLE_BENCH] %s ready: unready_in_view=%d (max %d a frame) ready_ms_max=%d ready_frames_max=%d" % [
				path, sample.unready_in_view, sample.unready_in_view_max, sample.ready_ms_max, sample.ready_frames_max])
		var settle_after: Dictionary = await bench._wait_for_idle(bench.settle_timeout_sec)
		sample.merge({"path": path, "variant": "full", "settle_after_ms": settle_after.get("elapsed_ms", 0.0)})
		_report.samples.append(sample)
		print("[IDLE_BENCH] %-10s %-6s frame p50=%.2f p95=%.2f p99=%.2f max=%.2f ms  slow(>%.0fms)=%d  jitter p50=%.2f p95=%.2f  process p50=%.2f p95=%.2f  settle_after=%.0f ms  t_us=%d..%d" % [
			path, "full", sample.frame_ms.p50, sample.frame_ms.p95, sample.frame_ms.p99,
			sample.frame_ms.max, SLOW_FRAME_MS, sample.slow_frames, sample.jitter_ms.p50, sample.jitter_ms.p95, sample.process_ms.p50,
			sample.process_ms.p95, settle_after.get("elapsed_ms", 0.0), sample.t_begin_us, sample.t_end_us])
	_report.success = true
	var written: bool = bench._write_metrics()
	bench.get_tree().quit(0 if written else 1)

func _focus_path(bench: Node, centre: Vector2, path: Dictionary, t: float) -> void:
	var xz: Vector2 = centre + (path.from as Vector2).lerp(path.to, t)
	var radius: float = path.radius[0] * pow(path.radius[1] / path.radius[0], t)
	var y := float(bench.simulation_node.get_world_surface_height(xz))
	bench.camera.focus_on(Vector3(xz.x, y, xz.y), radius)
	# orbit() takes mouse motion, so the yaw step is divided back out of the sensitivity.
	if t > _path_t and path.has("turns"):
		bench.camera.orbit(Vector2(float(path.turns) * TAU * (t - _path_t) / bench.camera.sensitivity, 0.0))
	_path_t = t

## `step`, when valid, runs before each captured frame with the frame index (camera paths).
func _capture(bench: Node, viewport_rid: RID, frames: int, step := Callable()) -> Dictionary:
	var frame_ms := PackedFloat64Array()
	var process_ms := PackedFloat64Array()
	var render_cpu_ms := PackedFloat64Array()
	var render_gpu_ms := PackedFloat64Array()
	var draw_calls := 0
	var objects := 0
	var primitives := 0
	var begin_us := Time.get_ticks_usec()
	var last_us := begin_us
	var slow_frames := 0
	# Change between consecutive frame times: stutter that a percentile of frame time hides.
	var jitter_ms := PackedFloat64Array()
	for i in range(frames):
		if step.is_valid():
			step.call(i)
		await bench.get_tree().process_frame
		var now_us := Time.get_ticks_usec()
		if float(now_us - last_us) / 1000.0 > SLOW_FRAME_MS:
			slow_frames += 1
		if not frame_ms.is_empty():
			jitter_ms.append(absf(float(now_us - last_us) / 1000.0 - frame_ms[-1]))
		frame_ms.append(float(now_us - last_us) / 1000.0)
		last_us = now_us
		process_ms.append(Performance.get_monitor(Performance.TIME_PROCESS) * 1000.0)
		render_cpu_ms.append(RenderingServer.viewport_get_measured_render_time_cpu(viewport_rid)
			+ RenderingServer.get_frame_setup_time_cpu())
		render_gpu_ms.append(RenderingServer.viewport_get_measured_render_time_gpu(viewport_rid))
		draw_calls += RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_DRAW_CALLS_IN_FRAME)
		objects += RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_OBJECTS_IN_FRAME)
		primitives += RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_PRIMITIVES_IN_FRAME)
	return {
		"t_begin_us": begin_us, "t_end_us": last_us,
		"frame_ms": _stats(frame_ms), "process_ms": _stats(process_ms),
		"render_cpu_ms": _stats(render_cpu_ms), "render_gpu_ms": _stats(render_gpu_ms),
		"slow_frames": slow_frames, "jitter_ms": _stats(jitter_ms),
		"frame_ms_series": frame_ms if step.is_valid() else PackedFloat64Array(),
		"render_gpu_ms_series": render_gpu_ms if OS.get_environment("METRUM_IDLE_BENCH_RECORD_GPU_SERIES") == "1" else PackedFloat64Array(),
		"draw_calls": draw_calls / frames, "objects": objects / frames, "primitives": primitives / frames,
	}

func _activity_counters() -> Dictionary:
	var mask_renders: Variant = _grass.get("mask_renders")
	var mask_syncs: Variant = _grass.get("mask_mirror_syncs")
	var out := {"uploads": 0, "same_level_uploads": 0, "mask_revision_bumps": 0,
		"grass_mask_renders": int(mask_renders) if mask_renders != null else 0,
		"grass_mask_mirror_syncs": int(mask_syncs) if mask_syncs != null else 0}
	var graded: Variant = _terrain.get("graded_tiles")
	if graded != null:
		var pools: Dictionary = graded.get_pool_counters()
		for key: String in ["uploads", "same_level_uploads", "mask_revision_bumps"]:
			out[key] = int(pools.get(key, 0))
	return out

static func _counter_delta(before: Dictionary, after: Dictionary) -> Dictionary:
	var out := {}
	for key: String in before.keys():
		out[key] = int(after[key]) - int(before[key])
	return out

func _apply_variant(variant: String) -> void:
	var minimal := variant == "minimal"
	_vegetation.enabled = not (minimal or variant == "no_vegetation")
	# The grass's whole share of the frame: its window and its masks stop.
	var grass := variant != "no_grass"
	_grass.set_process(grass and GameSettings.GRASS_ENABLED)
	_grass.visible = grass
	# The forest floor's whole share: its chunk builds stop and its plants are not drawn.
	var floor_node := _grass.get_parent().get_node_or_null("UnderstoryFloor")
	if floor_node != null:
		var floor_on := not minimal and variant != "no_floor"
		floor_node.set_process(floor_on)
		floor_node.visible = floor_on
	var effects := not (minimal or variant == "no_ssil_glow")
	# The day cycle writes ssil_enabled by itself (on only while windows can be lit).
	_lighting.ssil_allowed = effects and variant != "no_ssil"
	_environment.glow_enabled = effects and variant != "no_glow"
	# The sun's shadows and the receivers' cloud lookup (`shadow_variants.gd`).
	EffectVariants.set_levels(_grass.get_parent(), variant)
	ShadowVariants.apply(_lighting, _sun, "full" if EffectVariants.is_levels(variant) else SHADOW_VARIANTS.get(variant, variant))
	EffectVariants.apply_shadow_level(_lighting)
	_water.visible = variant != "no_water"
	_terrain.visible = variant != "no_terrain"
	# The cloud pass and the receivers' cloud lookups, measured apart.
	_lighting._cloud_effect.enabled = not (minimal or variant == "no_clouds")
	var relief_default: Vector2 = ProjectSettings.get_setting("shader_globals/%s" % RELIEF_GLOBAL, {}).get("value", Vector2.ZERO)
	RenderingServer.global_shader_parameter_set(RELIEF_GLOBAL, RELIEF_VARIANTS.get(variant, relief_default))
	if minimal:
		_lighting.cloud_shadows_allowed = false

# A render-only grain field over `bounds` (x, z, width, depth): the terrain and the grass read only
# the overlay, so the field looks as a farm's would, until a real field changes.
func _paint_field(bounds: Vector4) -> void:
	# One texel of margin keeps the field's edge inside the overlay's bounds.
	var image := Image.create(64, 64, false, Image.FORMAT_L8)
	image.fill_rect(Rect2i(1, 1, 62, 62), Color.WHITE)
	_terrain.show_grain_field(ImageTexture.create_from_image(image), bounds)

# Screenshot-only: TreeSpecies caches every vegetation ShaderMaterial in static containers.
func _set_vegetation_wind(strength: float) -> void:
	var materials: Array = TreeSpecies._canopy_materials.duplicate()
	materials.append_array(TreeSpecies._impostor_materials)
	materials.append_array(TreeSpecies._impostor_shadow_materials)
	for pair in TreeSpecies._form_materials.values():
		materials.append_array(pair)
	for material in materials:
		if material is ShaderMaterial:
			material.set_shader_parameter("wind_strength", strength)

func _stats(values: PackedFloat64Array) -> Dictionary:
	var sorted := values.duplicate()
	sorted.sort()
	var total := 0.0
	for value in sorted:
		total += value
	var count := sorted.size()
	return {
		"mean": total / count, "p50": sorted[count / 2],
		"p95": sorted[mini(count - 1, int(count * 0.95))],
		"p99": sorted[mini(count - 1, int(count * 0.99))], "max": sorted[count - 1],
	}

func _selected(text: String, all: Array) -> Array:
	var wanted := text.split(",", false)
	return all.filter(func(name): return wanted.is_empty() or name in wanted)

func _selected_poses(text: String) -> Array:
	var wanted := text.split(",", false)
	var poses := POSES.filter(func(pose): return wanted.is_empty() or pose.name in wanted)
	# METRUM_IDLE_BENCH_VIEWS adds explicit views, "name:x,z,yaw,pitch,distance;..." with x and z
	# offsets from the world centre, yaw and pitch in radians and the orbit distance in metres.
	for entry in OS.get_environment("METRUM_IDLE_BENCH_VIEWS").split(";", false):
		var parts := entry.split(":")
		var values := Array(parts[1].split(",")).map(func(value): return float(value)) if parts.size() == 2 else []
		if values.size() != 5:
			push_error("METRUM_IDLE_BENCH_VIEWS: ignoring malformed view '%s'" % entry)
			continue
		poses.append({"name": parts[0], "view": values})
	return poses

# From `start_us` (the load call) to the first of three frames in a row on which the terrain
# renderer has settled, and whether the load flow had handed the game over then (input_manager's
# is_world_ready, where it has one). On the way: the first frame with every patch within
# WORLD_READY_RADIUS_M of the camera ready (`near_ready`), the frame the load flow handed the game
# over in (`handed_over`), and the frame intervals from that hand-over to the settled frame (the
# frames the player plays while the rest streams). Returns {ok, ms, frames, handed_over,
# near_ready_ms, near_ready_frames, handed_over_ms, handed_over_frames, after_handover_frames,
# after_handover_max_ms, after_handover_over_16_7, after_handover_over_33_3}.
func _wait_for_settled(bench: Node, start_us: int) -> Dictionary:
	var frames := 0
	var stable := 0
	var first_ms := 0.0
	var first_frames := 0
	var radius_m := InputManager.WORLD_READY_RADIUS_M
	var report := {"near_ready_ms": -1.0, "near_ready_frames": -1, "handed_over_ms": -1.0, "handed_over_frames": -1,
		"after_handover_frames": 0, "after_handover_max_ms": 0.0, "after_handover_over_16_7": 0, "after_handover_over_33_3": 0}
	var last_us := Time.get_ticks_usec()
	while bench._elapsed_ms(start_us) < bench.settle_timeout_sec * 1000.0:
		await bench.get_tree().process_frame
		frames += 1
		var now_us := Time.get_ticks_usec()
		var interval_ms := float(now_us - last_us) / 1000.0
		last_us = now_us
		if int(report["handed_over_frames"]) >= 0:
			report["after_handover_frames"] += 1
			report["after_handover_max_ms"] = maxf(float(report["after_handover_max_ms"]), interval_ms)
			report["after_handover_over_16_7"] += 1 if interval_ms > 16.7 else 0
			report["after_handover_over_33_3"] += 1 if interval_ms > 33.3 else 0
		if int(report["near_ready_frames"]) < 0 and _terrain.unready_patches_near_camera(radius_m) == 0:
			report["near_ready_ms"] = bench._elapsed_ms(start_us)
			report["near_ready_frames"] = frames
		if int(report["handed_over_frames"]) < 0 and bench.input_manager.has_method("is_world_ready") and bench.input_manager.is_world_ready():
			report["handed_over_ms"] = bench._elapsed_ms(start_us)
			report["handed_over_frames"] = frames
		if bench.simulation_node.is_network_dirty() or not _terrain.is_render_settled():
			stable = 0
			continue
		if stable == 0:
			first_ms = bench._elapsed_ms(start_us)
			first_frames = frames
		stable += 1
		if stable >= 3:
			var handed: Variant = bench.input_manager.is_world_ready() if bench.input_manager.has_method("is_world_ready") else null
			return report.merged({"ok": true, "ms": first_ms, "frames": first_frames, "handed_over": handed})
	return report.merged({"ok": false, "ms": bench._elapsed_ms(start_us), "frames": frames, "handed_over": null})

# The idle frame is measured in the steady state: the graded renderer builds its cell sets off
# the frame paths (a world's sets after its load, hidden sets whose patch took a new step after a
# camera move), within the streaming budget's spare time, for seconds after a load (Kuopio's
# 1,296 sets: about 4,900 frames), and a frame inside that window is not idle (`TERRAIN-07-E`
# round 7: sampled there, Kuopio's close and overview read 0.6-0.8 ms more GPU time). Waits until
# none is left. Returns {ok, ms, frames, builds}.
func _wait_for_cell_builds(bench: Node) -> Dictionary:
	var graded: Variant = _terrain.get("graded_tiles")
	var start_us := Time.get_ticks_usec()
	var builds := 0 if graded == null else int(graded.cell_builds_pending())
	var frames := 0
	while graded != null and int(graded.cell_builds_pending()) > 0:
		if bench._elapsed_ms(start_us) > bench.settle_timeout_sec * 1000.0:
			return {"ok": false, "ms": bench._elapsed_ms(start_us), "frames": frames, "builds": builds}
		await bench.get_tree().process_frame
		frames += 1
	return {"ok": true, "ms": bench._elapsed_ms(start_us), "frames": frames, "builds": builds}

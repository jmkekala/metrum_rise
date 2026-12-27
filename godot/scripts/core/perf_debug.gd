# SPDX-License-Identifier: GPL-3.0-or-later

## Opt-in renderer frame CPU diagnostics for `--debug perf`.
##
## Renderers record their main-thread work here while the `perf` debug channel is on
## (`METRUM_DEBUG_PERF=1` at launch, or the debug console). The summary is intentionally coarse
## and stable: one rolling line every half second with total frame renderer CPU and
## per-renderer costs, logged on the `perf` channel and kept for the console's Perf tab.
## A benchmark can also take the records frame by frame (begin_frame_capture/take_frame): the
## stream benchmark joins each frame's records to that frame's own time.
extends RefCounted

class_name PerfDebug

const LOG_INTERVAL_S := 0.5
const FRAME_SPIKE_THRESHOLD_MS := 16.0

## A frame longer than this is a freeze to the player.
const SLOW_FRAME_US := 80000

## Tells what the player is at, for the slow frame lines; asked only when a frame was slow.
static var place := Callable()
static var _step: StringName
static var _boundary_us := 0
# For the slow frame lines: when this frame's scripts were done and when it was drawn, the renderer
# that took longest in it, and the pipelines compiled up to the last slow one.
static var _scripts_us := 0
static var _drawn_us := 0
static var _heaviest := ""
static var _heaviest_ms := 0.0
static var _pipelines := 0
# METRUM_SLOW_FRAMES=1: slow frames go to Godot's log file, with or without the perf channel.
static var _to_file := false
static var _current_frame: int = -1
static var _current_frame_total_ms: float = 0.0
static var _last_log_us: int = 0
static var _frame_count: int = 0
static var _frame_total_ms: float = 0.0
static var _frame_max_ms: float = 0.0
static var _frame_spikes: int = 0
static var _renderer_stats: Dictionary = {}
static var _detail_stats: Dictionary = {}
# Records since the last take_frame, while a benchmark captures: renderer -> {elapsed_ms, details}.
static var _capturing := false
static var _captured: Dictionary = {}

## Latest summary line without its channel prefix; empty until the first summary.
static var last_summary: String = ""

static func is_enabled() -> bool:
	return _to_file or MetrumDebug.is_enabled("perf")

## Starts keeping every record until the next take_frame, alongside the rolling summary. Records
## arrive only while the perf channel is on.
static func begin_frame_capture() -> void:
	_capturing = true
	_captured = {}

static func end_frame_capture() -> void:
	_capturing = false
	_captured = {}

## The records since the previous call, by renderer: {elapsed_ms, details}, the elapsed times and
## numeric details of a renderer that recorded more than once summed. A caller that takes them
## each time `process_frame` resumes it gets one frame's records: the scripts and the pre-draw
## hooks of the frame whose time it has just measured, not those of the frame starting.
static func take_frame() -> Dictionary:
	var frame := _captured
	_captured = {}
	return frame

## Writes every slow frame to the game's log file when METRUM_SLOW_FRAMES=1 asks for it.
static func watch_slow_frames() -> void:
	_to_file = OS.get_environment("METRUM_SLOW_FRAMES") not in ["", "0"]
	if _to_file:
		_watch()


## Names the last main-thread operation since the previous process_frame, including input.
static func step(name: StringName) -> void:
	if _boundary_us != 0:
		_step = name


static func _watch() -> void:
	if _boundary_us == 0:
		_boundary_us = Time.get_ticks_usec()
		_pipelines = _compiled()
		(Engine.get_main_loop() as SceneTree).process_frame.connect(_frame_boundary)
		RenderingServer.frame_pre_draw.connect(_scripts_done)
		RenderingServer.frame_post_draw.connect(_frame_drawn)


static func _scripts_done() -> void:
	_scripts_us = Time.get_ticks_usec()


static func _frame_drawn() -> void:
	_drawn_us = Time.get_ticks_usec()


static func _compiled() -> int:
	var sum := 0.0
	for monitor in [Performance.PIPELINE_COMPILATIONS_CANVAS, Performance.PIPELINE_COMPILATIONS_MESH,
			Performance.PIPELINE_COMPILATIONS_SURFACE, Performance.PIPELINE_COMPILATIONS_DRAW,
			Performance.PIPELINE_COMPILATIONS_SPECIALIZATION]:
		sum += Performance.get_monitor(monitor)
	return int(sum)


# Where a slow frame's time went: "scripts" to the start of the drawing, "draw" to its end (the wait
# for the graphics card included), "after" the physics steps, the present and the frame limit.
static func _parts(now: int) -> String:
	var scripts := maxi(_scripts_us, _boundary_us)
	var drawn := maxi(_drawn_us, scripts)
	return "scripts=%.0f draw=%.0f after=%.0f pipelines=%d video=%.0fMB heaviest=%s:%.0f" % [
		(scripts - _boundary_us) / 1000.0, (drawn - scripts) / 1000.0, (now - drawn) / 1000.0,
		_compiled() - _pipelines, Performance.get_monitor(Performance.RENDER_VIDEO_MEM_USED) / 1048576.0,
		_heaviest if not _heaviest.is_empty() else "-", _heaviest_ms]


static func _frame_boundary() -> void:
	if not _to_file and not is_enabled():
		(Engine.get_main_loop() as SceneTree).process_frame.disconnect(_frame_boundary)
		RenderingServer.frame_pre_draw.disconnect(_scripts_done)
		RenderingServer.frame_post_draw.disconnect(_frame_drawn)
		_boundary_us = 0
	else:
		var now := Time.get_ticks_usec()
		var elapsed := now - _boundary_us
		if elapsed > SLOW_FRAME_US:
			var line := "frame %.1f ms %s last=%s %s" % [elapsed / 1000.0,
				place.call() if place.is_valid() else "city", _step if _step else &"-", _parts(now)]
			MetrumDebug.log("perf", line)
			# A debug channel reaches the terminal only; print is what Godot keeps in its log file.
			if _to_file:
				print("[SLOW] %s %s" % [Time.get_time_string_from_system(), line])
			_pipelines = _compiled()
		_boundary_us = now
	_step = &""
	_heaviest = ""
	_heaviest_ms = 0.0


static func record(renderer_name: String, elapsed_ms: float, details: Dictionary = {}) -> void:
	if not is_enabled():
		return
	if elapsed_ms > _heaviest_ms:
		_heaviest = renderer_name
		_heaviest_ms = elapsed_ms
	if not _capturing and not MetrumDebug.is_enabled("perf"):
		_watch()
		return
	if _capturing:
		_capture(renderer_name, maxf(0.0, elapsed_ms), details)
	var now_us := Time.get_ticks_usec()
	_watch()
	if _last_log_us == 0:
		_last_log_us = now_us
	_advance_frame(Engine.get_process_frames())
	if float(now_us - _last_log_us) / 1000000.0 >= LOG_INTERVAL_S:
		_print_summary(now_us)
	var clamped_elapsed_ms := maxf(0.0, elapsed_ms)
	_current_frame_total_ms += clamped_elapsed_ms
	_add_stat(_renderer_stats, renderer_name, clamped_elapsed_ms)
	for key_variant in details.keys():
		var value = details[key_variant]
		if value is int or value is float:
			_add_stat(_detail_stats, "%s.%s" % [renderer_name, str(key_variant)], float(value))

static func _capture(renderer_name: String, elapsed_ms: float, details: Dictionary) -> void:
	var entry: Dictionary = _captured.get(renderer_name, {})
	if entry.is_empty():
		entry = {"elapsed_ms": 0.0, "details": {}}
		_captured[renderer_name] = entry
	entry["elapsed_ms"] = float(entry["elapsed_ms"]) + elapsed_ms
	var kept: Dictionary = entry["details"]
	for key_variant in details.keys():
		var value = details[key_variant]
		if value is int or value is float:
			kept[key_variant] = kept.get(key_variant, 0) + value

static func _advance_frame(frame: int) -> void:
	if _current_frame < 0:
		_current_frame = frame
		return
	if frame == _current_frame:
		return
	_finish_frame()
	_current_frame = frame
	_current_frame_total_ms = 0.0

static func _finish_frame() -> void:
	_frame_count += 1
	_frame_total_ms += _current_frame_total_ms
	_frame_max_ms = maxf(_frame_max_ms, _current_frame_total_ms)
	if _current_frame_total_ms >= FRAME_SPIKE_THRESHOLD_MS:
		_frame_spikes += 1

static func _add_stat(stats: Dictionary, key: String, elapsed_ms: float) -> void:
	var entry: Dictionary = stats.get(key, {})
	if entry.is_empty():
		entry = {
			"calls": 0,
			"total_ms": 0.0,
			"max_ms": 0.0,
		}
	entry["calls"] = int(entry["calls"]) + 1
	entry["total_ms"] = float(entry["total_ms"]) + elapsed_ms
	entry["max_ms"] = maxf(float(entry["max_ms"]), elapsed_ms)
	stats[key] = entry

static func _print_summary(now_us: int) -> void:
	var frame_avg_ms := 0.0
	if _frame_count > 0:
		frame_avg_ms = _frame_total_ms / float(_frame_count)
	last_summary = (
		"fps=%.1f frames=%d frame_cpu_avg_ms=%.3f frame_cpu_max_ms=%.3f frame_spikes=%d render_info=%s renderer_ms=%s detail_ms=%s"
		% [
			Engine.get_frames_per_second(),
			_frame_count,
			frame_avg_ms,
			_frame_max_ms,
			_frame_spikes,
			_render_info_label(),
			_format_stats(_renderer_stats),
			_format_stats(_detail_stats),
		]
	)
	MetrumDebug.log("perf", last_summary)
	_last_log_us = now_us
	_frame_count = 0
	_frame_total_ms = 0.0
	_frame_max_ms = 0.0
	_frame_spikes = 0
	_renderer_stats.clear()
	_detail_stats.clear()

static func _render_info_label() -> String:
	var viewport_size: Vector2i = Vector2i.ZERO
	var main_loop: MainLoop = Engine.get_main_loop()
	if main_loop is SceneTree:
		var tree: SceneTree = main_loop as SceneTree
		var viewport: Window = tree.root
		if viewport != null:
			var visible_rect: Rect2 = viewport.get_visible_rect()
			viewport_size = Vector2i(visible_rect.size)
	var draw_calls: int = int(
		RenderingServer.get_rendering_info(
			RenderingServer.RENDERING_INFO_TOTAL_DRAW_CALLS_IN_FRAME
		)
	)
	var objects: int = int(
		RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_OBJECTS_IN_FRAME)
	)
	var primitives: int = int(
		RenderingServer.get_rendering_info(
			RenderingServer.RENDERING_INFO_TOTAL_PRIMITIVES_IN_FRAME
		)
	)
	var video_mem_mb: float = float(
		RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_VIDEO_MEM_USED)
	) / (1024.0 * 1024.0)
	var texture_mem_mb: float = float(
		RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TEXTURE_MEM_USED)
	) / (1024.0 * 1024.0)
	var buffer_mem_mb: float = float(
		RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_BUFFER_MEM_USED)
	) / (1024.0 * 1024.0)
	var vsync_mode: int = int(DisplayServer.window_get_vsync_mode())
	var max_fps: int = Engine.max_fps
	return (
		"viewport=%dx%d,draw_calls=%d,objects=%d,primitives=%d,video_mem_mb=%.1f,texture_mem_mb=%.1f,buffer_mem_mb=%.1f,vsync=%d,max_fps=%d"
		% [
			viewport_size.x,
			viewport_size.y,
			draw_calls,
			objects,
			primitives,
			video_mem_mb,
			texture_mem_mb,
			buffer_mem_mb,
			vsync_mode,
			max_fps,
		]
	)

static func _format_stats(stats: Dictionary) -> String:
	if stats.is_empty():
		return "none"
	var keys: Array = stats.keys()
	keys.sort()
	var parts: Array[String] = []
	for key_variant in keys:
		var key: String = str(key_variant)
		var entry: Dictionary = stats[key_variant]
		var calls: int = max(1, int(entry.get("calls", 0)))
		var avg_ms: float = float(entry.get("total_ms", 0.0)) / float(calls)
		var max_ms: float = float(entry.get("max_ms", 0.0))
		parts.append("%s(avg=%.3f,max=%.3f,calls=%d)" % [key, avg_ms, max_ms, calls])
	return ",".join(parts)

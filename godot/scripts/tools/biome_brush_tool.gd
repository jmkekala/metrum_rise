# SPDX-License-Identifier: GPL-3.0-or-later

## The biome brush (`VEG-53`): paints the land's natural type (forest site types, mires, meadow
## and the rest) in a disc, with the terrain's biome view on while the tool is active so the
## player sees the classes they paint; a beach is painted in the natural view, on its own sand.
## A press opens a stroke and a drag continues it; Rust paints, keeps one undo entry a stroke and
## moves the map's revision when the stroke ends.
## Rust methods called: paint_biome(), end_biome_stroke(), get_biome_brush_max_radius(),
## get_biome_debug_colors(), intersect_world_surface(), hover_world_surface().
extends Node

signal option_changed(index: int)

const UIStyle := preload("res://scripts/ui/ui_style.gd")
const RoadHUD := preload("res://scripts/ui/road_tool_hud.gd")
## The paintable classes in menu order: the class id (`Biome` in `simulation/biome.rs`), the name,
## what it is and its menu picture under `assets/ui/biomes/`. Water is the lakes' own and never
## painted. Only the classes the current art covers are offered; herb-rich forest (1), the three
## mires (4-6), esker (9) and clearcut (10) still load, draw and generate, but are not painted
## from the menu until their look is worked on.
const OPTIONS := [
	{"class": 0, "label": "Mesic forest", "detail": "Spruce and pine over bilberry and moss", "picture": "mesic_forest"},
	{"class": 2, "label": "Dry heath", "detail": "Pine over lingonberry, heather and lichen", "picture": "dry_heath"},
	{"class": 3, "label": "Rocky forest", "detail": "Thin pine on bedrock and lichen", "picture": "rocky_forest"},
	{"class": 7, "label": "Lakeshore", "detail": "Sedge, reeds and stones by the water", "picture": "lakeshore"},
	{"class": 8, "label": "Meadow", "detail": "Grass and herbs, no forest", "picture": "meadow"},
	{"class": 12, "label": "Lawn", "detail": "Short grass with worn patches", "picture": "lawn"},
	{"class": 13, "label": "Kept lawn", "detail": "Even, closely cut grass", "picture": "kept_lawn"},
	{"class": 14, "label": "Beach", "detail": "Bare sand running into the water", "picture": "beach"},
]
## The terrain debug view that colours the land by class (`terrain_biome_debug.gd`).
const BIOME_VIEW := "15"
## The class painted in the natural view, with its own radius: a beach is narrower than a stand.
const BEACH_CLASS := 14
const BEACH_RADIUS_M := 12.0
# Wire values of the exposure instructions in simulation/biome.rs.
const ROCK_ADD := 16
const ROCK_ERASE := 32
const ROCK_LABELS := {ROCK_ADD: "Expose rock", ROCK_ERASE: "Cover rock"}
## The menu pictures of the exposure instructions, under `assets/ui/biomes/`.
const ROCK_PICTURES := {ROCK_ADD: "expose_rock", ROCK_ERASE: "cover_rock"}
const MIN_RADIUS_M := 8.0
const DEFAULT_RADIUS_M := 32.0
# Geometric, as the vegetation brush steps.
const RADIUS_STEP := 1.4
const NOTICE_SECONDS := 2.5
# The reasons `paint_biome` gives, by its refusal code.
const REFUSALS := {
	1: "This land type cannot be painted",
	2: "Outside the map",
	3: "Water stays water",
}

static var _session_option := 0
static var _session_radius := DEFAULT_RADIUS_M
static var _session_beach_radius := BEACH_RADIUS_M

var option_index := _session_option:
	set(value):
		value = posmod(value, OPTIONS.size())
		if option_index == value:
			return
		var was_beach := _is_beach()
		option_index = value
		_session_option = value
		_preview_color_set = false
		if _is_beach() != was_beach:
			radius = _session_beach_radius if _is_beach() else _session_radius
			if active:
				_set_view()
		option_changed.emit(option_index)
var radius := _session_beach_radius if _is_beach() else _session_radius:
	set(value):
		radius = clampf(value, MIN_RADIUS_M, _max_radius())
		if _is_beach():
			_session_beach_radius = radius
		else:
			_session_radius = radius
var stroke_button := MOUSE_BUTTON_NONE
var active := false
# Zero selects ordinary land paint. Exposed rock and beaches keep the natural view.
var rock_mode := 0:
	set(value):
		if value == rock_mode:
			return
		interrupt()
		rock_mode = value
		_preview_color_set = false
		if active:
			_set_view()

var _manager: Node
var _sim: Node
var _panel: PanelContainer
var _label: Label
var _colors := PackedColorArray()
# Identity of the gesture in progress: Rust folds its stamps into one undo entry.
var _stroke := 0
var _last_stamp := Vector2.INF
# A drag stamp the busy core answered: painted on the next frame.
var _pending := Vector2.INF
var _last_hit := Vector3.INF
var _notice := ""
var _notice_left := 0.0
var _gesture_steps := 0.0
var _preview_visible := false
var _preview_color_set := false
var _preview_footprint := Vector3.INF
# The terrain view before the tool turned the biome view on, restored when it ends.
var _previous_view := ""

func _ready() -> void:
	set_process(false)

## Wires the tool to `manager`'s simulation node and builds its cursor chip.
func setup(manager: Node) -> void:
	_manager = manager
	_sim = manager.simulation_node
	var layer := CanvasLayer.new()
	layer.layer = 5
	add_child(layer)
	_panel = PanelContainer.new()
	_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var style := UIStyle.panel_style(RoadHUD.CHIP_BG, RoadHUD.CORNER)
	style.content_margin_left = RoadHUD.PAD_X
	style.content_margin_right = RoadHUD.PAD_X
	style.content_margin_top = RoadHUD.PAD_Y
	style.content_margin_bottom = RoadHUD.PAD_Y
	_panel.add_theme_stylebox_override("panel", style)
	layer.add_child(_panel)
	_label = Label.new()
	_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_label.add_theme_color_override("font_color", RoadHUD.CHIP_TEXT)
	UIStyle.set_font_size(_label, RoadHUD.FONT_SIZE)
	_panel.add_child(_label)
	_panel.hide()

## The debug view's colour of option `index`'s class, as the terrain draws it.
func option_color(index: int) -> Color:
	if _colors.is_empty() and _sim != null:
		_colors = _sim.get_biome_debug_colors()
	var id: int = OPTIONS[index]["class"]
	return _colors[id] if id < _colors.size() else Color.MAGENTA

## Turns the tool on or off: on, the terrain shows the biome view; off, the view the player had.
func set_active(enabled: bool) -> void:
	if active == enabled:
		return
	active = enabled
	set_process(enabled)
	var console := get_node_or_null("/root/DebugConsole")
	if enabled:
		_previous_view = MetrumDebug.visual_mode("terrain_visual")
		_set_view()
		return
	interrupt()
	_notice_left = 0.0
	if console != null and not _previous_view.is_empty():
		console.set_visual_mode("terrain_visual", _previous_view)

func _set_view() -> void:
	var console := get_node_or_null("/root/DebugConsole")
	if console != null:
		console.set_visual_mode("terrain_visual",
			BIOME_VIEW if rock_mode == 0 and not _is_beach() else _previous_view)

func _is_beach() -> bool:
	return OPTIONS[option_index]["class"] == BEACH_CLASS

## Ctrl (radius) or Shift (land type) with a wheel or a two-finger scroll; whether it was one.
func apply_gesture(event: InputEvent) -> bool:
	if not (event is InputEventWithModifiers and (event.ctrl_pressed or event.shift_pressed)):
		return false
	var direction := 0
	if event is InputEventMouseButton and event.pressed:
		match event.button_index:
			MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_LEFT: direction = 1
			MOUSE_BUTTON_WHEEL_DOWN, MOUSE_BUTTON_WHEEL_RIGHT: direction = -1
	elif event is InputEventPanGesture:
		var motion: Vector2 = event.delta
		_gesture_steps -= motion.y if absf(motion.y) >= absf(motion.x) else motion.x
		direction = int(_gesture_steps)
		_gesture_steps -= direction
		if direction == 0:
			return true
	if direction == 0:
		return false
	if event.ctrl_pressed:
		step_radius(direction)
	elif rock_mode != 0:
		rock_mode = ROCK_ERASE if rock_mode == ROCK_ADD else ROCK_ADD
		option_changed.emit(option_index)
	else:
		option_index += direction
	return true

## Steps the radius one geometric notch, up for a positive direction.
func step_radius(direction: int) -> void:
	radius *= RADIUS_STEP if direction > 0 else 1.0 / RADIUS_STEP

## A left press over the world opens a stroke and paints its first stamp, waiting for the core.
## Returns whether the press was the tool's.
func press(event: InputEventMouseButton) -> bool:
	if event.button_index != MOUSE_BUTTON_LEFT or event.alt_pressed:
		return false
	if stroke_button != MOUSE_BUTTON_NONE or get_viewport().gui_get_hovered_control() != null:
		return true
	var hit: Variant = _probe(event.position, true)
	if not hit is Vector3:
		return false
	_stroke += 1
	stroke_button = event.button_index
	_last_stamp = Vector2.INF
	_pending = Vector2.INF
	_stamp(Vector2(hit.x, hit.z), true)
	return true

## The release that closes the stroke, wherever it lands.
func release() -> void:
	end_stroke()

## Ends the open stroke: Rust moves the map's revision once if it changed a class.
func end_stroke() -> void:
	if stroke_button == MOUSE_BUTTON_NONE:
		return
	stroke_button = MOUSE_BUTTON_NONE
	_pending = Vector2.INF
	_sim.end_biome_stroke()

## Ends any stroke and hides the cursor.
func interrupt() -> void:
	end_stroke()
	_hide_preview()

func _process(delta: float) -> void:
	_notice_left = maxf(0.0, _notice_left - delta)
	var viewport := get_viewport()
	var mouse := viewport.get_mouse_position()
	if (not _manager.terrain_brush_world_input() or not viewport.get_visible_rect().has_point(mouse)
			or viewport.gui_get_hovered_control() != null):
		_hide_preview()
		return
	if stroke_button != MOUSE_BUTTON_NONE and not Input.is_mouse_button_pressed(stroke_button):
		end_stroke()
	var hit: Variant = _probe(mouse, false)
	# While the simulation holds the core the disc keeps its last ground position.
	if hit is Vector3:
		_last_hit = hit
	elif _last_hit == Vector3.INF:
		_hide_preview()
		return
	var pos := Vector2(_last_hit.x, _last_hit.z)
	if stroke_button != MOUSE_BUTTON_NONE:
		if _pending != Vector2.INF:
			_stamp(_pending, false)
		# Restamping after half a radius of travel: the discs still overlap, so the stroke has no
		# gaps, and a slow drag does not paint every frame.
		elif hit is Vector3 and pos.distance_to(_last_stamp) >= radius * 0.5:
			_stamp(pos, false)
	_show_preview(pos, mouse)

# One stamp at `pos`; a drag's (`wait` false) is kept for the next frame while the core is busy.
func _stamp(pos: Vector2, wait: bool) -> void:
	var paint_id: int = rock_mode if rock_mode != 0 else OPTIONS[option_index]["class"]
	var result: Dictionary = _sim.paint_biome(pos, radius, paint_id, _stroke, wait)
	if bool(result.get("busy", false)):
		_pending = pos
		return
	_pending = Vector2.INF
	_last_stamp = pos
	var refusal := int(result.get("refusal", 0))
	if refusal != 0:
		_show_notice(REFUSALS.get(refusal, "Nothing was painted"))

func _show_notice(message: String) -> void:
	_notice = message
	_notice_left = NOTICE_SECONDS

func _probe(mouse: Vector2, wait: bool) -> Variant:
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return null
	var origin := camera.project_ray_origin(mouse)
	var direction := camera.project_ray_normal(mouse)
	if wait:
		return _sim.intersect_world_surface(origin, direction, true)
	return _sim.hover_world_surface(origin, direction)

func _max_radius() -> float:
	return _sim.get_biome_brush_max_radius() if _sim != null else 256.0

# The disc on the ground, in the painted class's colour, and the chip beside the pointer.
func _show_preview(pos: Vector2, mouse: Vector2) -> void:
	var footprint := Vector3(pos.x, pos.y, radius)
	if footprint != _preview_footprint:
		_preview_footprint = footprint
		RenderingServer.global_shader_parameter_set("vegetation_brush_footprint", footprint)
	if not _preview_color_set:
		_preview_color_set = true
		var color := option_color(option_index)
		if rock_mode != 0:
			color = Color.LIGHT_GRAY if rock_mode == ROCK_ADD else Color.CORAL
		RenderingServer.global_shader_parameter_set("vegetation_brush_color", color)
	if not _preview_visible:
		_preview_visible = true
		RenderingServer.global_shader_parameter_set("vegetation_brush_enabled", true)
	var content := "%s\n%.0f m" % [ROCK_LABELS.get(rock_mode, OPTIONS[option_index]["label"]), radius * 2.0]
	if _notice_left > 0.0:
		content += "\n" + _notice
	if _label.text != content:
		_label.text = content
		_panel.reset_size()
	var limit := get_viewport().get_visible_rect().end - _panel.size - Vector2(6, 6)
	_panel.position = (mouse + Vector2(18, 24)).clamp(Vector2(6, 6), limit.max(Vector2(6, 6)))
	_panel.show()

func _hide_preview() -> void:
	if _panel != null:
		_panel.hide()
	if not _preview_visible:
		return
	_preview_visible = false
	# The vegetation brush shares the disc: it sets its own colour again when it shows.
	_preview_color_set = false
	_preview_footprint = Vector3.INF
	RenderingServer.global_shader_parameter_set("vegetation_brush_enabled", false)

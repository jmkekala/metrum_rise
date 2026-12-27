# SPDX-License-Identifier: GPL-3.0-or-later

## Centralized input orchestrator — owns tool activation state and global keyboard/mouse routing.
##
## Routes input events to the active tool node (RoadTool, PaintTool,
## SelectTool, ServiceBuildingTool, IndustryBuildingTool, BulldozeTool, RoundaboutTool,
## VegetationTool, FieldEditTool), calls SimulationNode directly for global undo/save/load/sim-speed actions,
## and refreshes the thin Godot render nodes after world mutations.
##
## The parcel paint (`PARCEL-09` part 2, `docs/parcels.md` 19.18; the only Zoning tool since
## `PARCEL-12`, round p12-X1): Zoning runs PaintTool, with ParcelOutlines shown only meanwhile
## (round F3: the tool is the zoning drag; the outlines draw its preview; round V1: they fill the
## zoned parcels too). Every way out of Zoning ends it too. Number keys 1 and 2 of Zoning choose
## its Street and Block controls.
##
## The Building Inspector helper is always present in the scene and can be
## opened by the active selection workflow. With no tool active, a click on an agent opens the
## agent inspector instead, which follows the agent with the camera until Esc.
## A world load hands the game over (camera controls, input, the simulation clock) once the
## terrain within WORLD_READY_RADIUS_M of the camera draws what it draws settled, the world's
## "ready" (docs/terrain.md "Godot tile renderer", T53 (a), TERRAIN-15); until then the screen shows
## what the renderer draws and the graded work takes the whole frame. The farther terrain streams on
## within the frame budget while the player plays, its unready patches showing the background.
## A player's load (the menus' Load and New Game, `player_load`) also preloads the base terrain the
## terrain memory target keeps, nearest the camera first, before the hand-over (`TERRAIN-59`),
## behind the loading screen (`UI-15`), which goes in the hand-over's frame; the API's loads
## (tests, benchmarks, tools) open no screen and keep the hand-over above unless they ask.
extends Node

## Emitted when a loaded world is handed over to the player (is_world_ready()).
signal world_ready
## Lets HUD views follow keyboard, click and cancellation transitions without polling.
signal tool_changed(tool: int)
## Accepted changes from the speed controls, shortcuts or pause menu.
signal simulation_speed_changed(previous: float, current: float)

@onready var simulation_node = $"../SimulationNode"
@onready var terrain_node = $"../Terrain"
@onready var zoning_overlay = $"../ZoningOverlay"
@onready var water_node = $"../Water"
@onready var road_tool = $"../RoadTool"
var service_building_tool: Node3D
var industry_building_tool: Node3D
var field_edit_tool: Node3D
var bulldoze_tool: Node3D
var roundabout_tool: Node3D
var zebra_tool: Node3D
@onready var vegetation_tool = $"../VegetationTool"
const PaintToolScript := preload("res://scripts/tools/paint_tool.gd")
const TerrainBrushTool := preload("res://scripts/tools/terrain_brush_tool.gd")
var terrain_brush := TerrainBrushTool.new()
const BiomeBrushTool := preload("res://scripts/tools/biome_brush_tool.gd")
var biome_brush := BiomeBrushTool.new()
@onready var main_ui = $"../MainUI"
@onready var agents_node = $"../Agents"
@onready var buildings_node = $"../Buildings"
var select_tool: Node3D
var building_inspector: Node
var junction_debug_overlay: Node3D
var agent_inspector: Node3D
## The parcel paint tool and its drawing (round X0); made in _ready beside the other tools.
var paint_tool: Node3D
var parcel_outlines: Node3D
var _parcels_shown := false
# Driving hides the parcels, whatever the menu shows of them.
var _driving := false
## The line shown when an undo or a redo is refused (round X1).
var undo_notice: CanvasLayer
## Drive mode: a car the player drives from behind (docs/vehicles.md "Drive mode").
const DriveMode := preload("res://scripts/tools/drive_mode.gd")
var drive_mode: DriveMode
var building_signs: BuildingSigns
const StandingHelicopter := preload("res://scripts/tools/standing_helicopter.gd")
var standing_helicopter: StandingHelicopter

enum Tool { NONE, ROAD, WALKWAY, ZONING, SERVICES, INDUSTRY, AGENT, SCULPT, SELECT, BULLDOZE, VEGETATION, FIELD_EDIT, ROUNDABOUT, ZEBRA, BIOME }
var current_tool: Tool = Tool.NONE:
	set(value):
		if current_tool != value:
			current_tool = value
			tool_changed.emit(value)
const DEPOSITS_OVERLAY_MODE := 4
const SAVES_DIR := "user://saves"
const WORLD_CAMERA_NEAR_CLIP_M := 0.5
const WORLD_CAMERA_MAX_DISTANCE_M := 40000.0
const WORLD_CAMERA_MIN_FAR_M := 9000.0
const WORLD_CAMERA_FAR_MARGIN_M := 1000.0
# A world load hands the game over once every patch within this distance of the camera draws what it
# draws settled (TERRAIN-15): the graded levels' detailed ring (GL2 ends at 2 km, the Rust level rule's
# LEVEL_END_M); the farther patches stream on within the frame budget.
const WORLD_READY_RADIUS_M := 2000.0
const GameSettings := preload("res://scripts/core/game_settings.gd")
const SoundEvents := preload("res://scripts/audio/sound_events.gd")
const SaveBrowser := preload("res://scripts/ui/save_browser.gd")
const LoadingScreen := preload("res://scripts/ui/loading_screen.gd")
## What `player_load` loads: a city save, a new game on a world, a world definition (the stream
## benchmark's world load; the menus start a new game).
enum LoadKind { SAVE, NEW_GAME, WORLD_DEFINITION }
const CAMERA_INPUT_PROCESS_PRIORITY := -300
const CAMERA_SETTLE_PROCESS_PRIORITY := -200

var _current_save_path := ""
var _simulation_speed: float = 0.0
## The clock runs no faster while the player drives or walks.
const MOST_DRIVING_SPEED := 1.0
# What it ran at before that, faster; 0 when it did not.
var _speed_before_drive := 0.0
# False from a world load until the terrain renderer settles: no input, no camera control and no
# clock (set_simulation_speed refuses a running speed) until then.
var _world_ready := true
# A player's loading screen while it is up (`UI-15`), the load's progress shown (the largest
# fraction of the preload's units so far: 0 from the load call, 1 at the hand-over), and when the
# load began (usec).
var _loading_screen: LoadingScreen = null
var _load_fraction := 0.0
var _load_started_us := 0
var _selected_industry_resource_id := ""
var _industry_deposits_overlay_forced := false
var _industry_previous_overlay_mode := 0
# Left-drag orbit held since an Alt-click on the world.
var _alt_orbit := false
# The last gesture seen this frame, to drop the repeated engine dispatch of it.
var _last_gesture := ""
var _camera_window_focused := true

func _init() -> void:
	add_child(terrain_brush)
	add_child(biome_brush)

func _ready():
	terrain_brush.setup(self)
	biome_brush.setup(self)
	tool_changed.connect(func(tool: int): terrain_brush.set_active(tool == Tool.SCULPT))
	get_window().focus_exited.connect(_on_camera_focus_exited)
	get_window().focus_entered.connect(func(): _camera_window_focused = true)
	# Camera input and native clearance settling must precede RoadTool's cursor sample.
	process_priority = CAMERA_INPUT_PROCESS_PRIORITY
	var frame_camera := get_node_or_null("../CameraNode")
	if frame_camera != null:
		frame_camera.process_priority = CAMERA_SETTLE_PROCESS_PRIORITY
	if not has_node("../SelectTool"):
		var st = Node3D.new()
		st.name = "SelectTool"
		st.set_script(load("res://scripts/tools/select_tool.gd"))
		get_parent().call_deferred("add_child", st)
		select_tool = st

	if not has_node("../ServiceBuildingTool"):
		var sbt = Node3D.new()
		sbt.name = "ServiceBuildingTool"
		sbt.set_script(load("res://scripts/tools/service_building_tool.gd"))
		get_parent().call_deferred("add_child", sbt)
		service_building_tool = sbt
	else:
		service_building_tool = get_node("../ServiceBuildingTool")

	if not has_node("../IndustryBuildingTool"):
		var ibt = Node3D.new()
		ibt.name = "IndustryBuildingTool"
		ibt.set_script(load("res://scripts/tools/industry_building_tool.gd"))
		get_parent().call_deferred("add_child", ibt)
		industry_building_tool = ibt
	else:
		industry_building_tool = get_node("../IndustryBuildingTool")

	field_edit_tool = Node3D.new()
	field_edit_tool.name = "FieldEditTool"
	field_edit_tool.set_script(load("res://scripts/tools/field_edit_tool.gd"))
	get_parent().call_deferred("add_child", field_edit_tool)
	field_edit_tool.field_changed.connect(_on_field_changed)

	if not has_node("../BulldozeTool"):
		var bt = Node3D.new()
		bt.name = "BulldozeTool"
		bt.set_script(load("res://scripts/tools/bulldoze_tool.gd"))
		get_parent().call_deferred("add_child", bt)
		bulldoze_tool = bt
	else:
		bulldoze_tool = get_node("../BulldozeTool")

	if not has_node("../RoundaboutTool"):
		var rt = Node3D.new()
		rt.name = "RoundaboutTool"
		rt.set_script(load("res://scripts/tools/roundabout_tool.gd"))
		get_parent().call_deferred("add_child", rt)
		roundabout_tool = rt
	else:
		roundabout_tool = get_node("../RoundaboutTool")

	zebra_tool = preload("res://scripts/tools/zebra_tool.gd").new()
	zebra_tool.name = "ZebraTool"
	get_parent().call_deferred("add_child", zebra_tool)

	if simulation_node != null:
		_make_land_paint()
		undo_notice = preload("res://scripts/ui/undo_notice.gd").new()
		undo_notice.name = "UndoNotice"
		undo_notice.simulation_node = simulation_node
		add_child(undo_notice)
		var burial_notice := preload("res://scripts/ui/burial_notice.gd").new()
		burial_notice.name = "BurialNotice"
		burial_notice.simulation_node = simulation_node
		add_child(burial_notice)
		var schooling_notice := preload("res://scripts/ui/schooling_notice.gd").new()
		schooling_notice.name = "SchoolingNotice"
		schooling_notice.simulation_node = simulation_node
		add_child(schooling_notice)
		drive_mode = DriveMode.new()
		drive_mode.name = "DriveMode"
		drive_mode.simulation_node = simulation_node
		drive_mode.input_manager = self
		add_child(drive_mode)
		PerfDebug.watch_slow_frames()
		world_ready.connect(drive_mode.prepare)
		drive_mode.prepare()
		burial_notice.is_driving = drive_mode.is_driving
		schooling_notice.is_driving = drive_mode.is_driving
		standing_helicopter = StandingHelicopter.new()
		standing_helicopter.name = "StandingHelicopter"
		standing_helicopter.simulation_node = simulation_node
		standing_helicopter.drive_mode = drive_mode
		add_child(standing_helicopter)
		building_signs = BuildingSigns.new()
		building_signs.simulation_node = simulation_node
		building_signs.input_manager = self
		var sign_layer := CanvasLayer.new()
		sign_layer.name = "BuildingSigns"
		# Under every window and menu.
		sign_layer.layer = 0
		sign_layer.add_child(building_signs)
		add_child(sign_layer)

	if has_node("../BuildingInspector"):
		building_inspector = get_node("../BuildingInspector")
	else:
		var inspector := Node.new()
		inspector.name = "BuildingInspector"
		inspector.set_script(load("res://scripts/ui/building_inspector.gd"))
		get_parent().call_deferred("add_child", inspector)
		building_inspector = inspector

	junction_debug_overlay = Node3D.new()
	junction_debug_overlay.name = "JunctionDebugOverlay"
	junction_debug_overlay.set_script(load("res://scripts/renderers/junction_debug_overlay.gd"))
	get_parent().call_deferred("add_child", junction_debug_overlay)

	var gridlock_display := Node3D.new()
	gridlock_display.name = "GridlockDisplay"
	gridlock_display.set_script(load("res://scripts/renderers/gridlock_display.gd"))
	get_parent().call_deferred("add_child", gridlock_display)

	var stranded_display := Node3D.new()
	stranded_display.name = "StrandedDisplay"
	stranded_display.set_script(load("res://scripts/renderers/stranded_display.gd"))
	get_parent().call_deferred("add_child", stranded_display)

	agent_inspector = Node3D.new()
	agent_inspector.name = "AgentInspector"
	agent_inspector.set_script(load("res://scripts/renderers/agent_inspector.gd"))
	agent_inspector.building_requested.connect(_on_agent_building_requested)
	get_parent().call_deferred("add_child", agent_inspector)

	call_deferred("_configure_world_camera_policy")
	add_to_group("graphics_settings")

## Re-reads the player's view distance after Options applies it.
func apply_graphics_settings() -> void:
	_configure_world_camera_policy()

func _configure_world_camera_policy() -> void:
	var camera := get_parent().find_child("CameraNode", true, false) as CameraNode
	if not camera:
		return
	# The camera derives its far plane from the orbit distance plus the margin, floored at the
	# minimum. Reduced view distance drops the margin and floors it lower instead, so the far
	# plane still opens up when zoomed far out.
	camera.set_distance_bounds(10.0, WORLD_CAMERA_MAX_DISTANCE_M)
	if GameSettings.get_view_distance() == GameSettings.VIEW_DISTANCE_REDUCED:
		camera.set_clip_policy(WORLD_CAMERA_NEAR_CLIP_M, GameSettings.REDUCED_VIEW_DISTANCE_M, 0.0)
	else:
		camera.set_clip_policy(WORLD_CAMERA_NEAR_CLIP_M, WORLD_CAMERA_MIN_FAR_M, WORLD_CAMERA_FAR_MARGIN_M)
	camera.configure_world_camera()
	camera.set_world_bounds_enabled(true)

func _process(_delta):
	if not _world_ready:
		_cancel_camera_motion()
		_await_world_ready()
		return
	if drive_mode != null:
		if _driving != drive_mode.is_driving():
			_driving = not _driving
			_hold_clock()
			show_parcels(_parcels_shown)
		if _driving:
			return
		drive_mode.tend_streets(_delta)
	if not _camera_window_focused or _ui_captures_keyboard_input():
		_cancel_camera_motion()
		return
	_handle_camera_controls()

func _cancel_camera_motion() -> void:
	_alt_orbit = false
	var camera := get_viewport().get_camera_3d() as CameraNode
	if camera:
		camera.cancel_motion()

func _on_camera_focus_exited() -> void:
	_camera_window_focused = false
	terrain_brush.interrupt()
	_cancel_camera_motion()

## Whether the loaded world was handed over: false from a load until the terrain renderer settles.
func is_world_ready() -> bool:
	return _world_ready

# The load flow's hold (T53 (a), TERRAIN-15): the world is ready once every patch within
# WORLD_READY_RADIUS_M of the camera draws its PlaneMesh or its complete graded set. Checked once
# per frame, before the renderers' frames (this node's process priority), so the frame it hands
# over in follows one with the near ring ready. O(patches within the radius).
func _await_world_ready() -> void:
	# Drive mode's own setup, while the player looks at the loading screen anyway.
	var drive_ready := _loading_screen == null or drive_mode == null or drive_mode.prepare_loading()
	# A player's load also waits for its terrain preload (`TERRAIN-59`): O(keep rectangle) a frame.
	var preloading: Dictionary = terrain_node.advance_preload() if terrain_node != null else {}
	if not preloading.is_empty():
		_note_load_progress(int(preloading["units_done"]), int(preloading["units_total"]))
	if bool(preloading.get("pending", false)):
		return
	if terrain_node != null and terrain_node.unready_patches_near_camera(WORLD_READY_RADIUS_M) > 0:
		return
	# The road chunks of the near ring too: a load's chunks stream in nearest first (RENDER-32-P).
	var roads := get_node_or_null("../NetworkRenderer/RoadChunkHydration")
	if roads != null and roads.holes_near(WORLD_READY_RADIUS_M) > 0:
		return
	if not drive_ready:
		return
	if not preloading.is_empty():
		MetrumDebug.log("terrain", "load preload done: %d patches built, %.2f s from the load call"
			% [int(preloading["built"]), float(Time.get_ticks_usec() - _load_started_us) / 1e6])
	# The screen goes before this frame's draw, which is the first to show the world (`UI-15`).
	_load_fraction = 1.0
	_close_loading_screen()
	if terrain_node != null:
		terrain_node.set_load_settling(false)
	_world_ready = true
	world_ready.emit()
	var left_out := str(simulation_node.take_world_load_notice()) \
		if simulation_node.has_method("take_world_load_notice") else ""
	if undo_notice and not left_out.is_empty():
		undo_notice.show_line(left_out)

# The preload's units (`UI-15`, the stream node's counts): the shown fraction never goes back (the
# keep rectangle can shrink while the view's water meshes arrive) and stays below 1 until the
# hand-over (its last unit is the hand-over's own checks). O(1).
func _note_load_progress(done: int, total: int) -> void:
	if total > 0:
		_load_fraction = maxf(_load_fraction, minf(float(done) / float(total), float(total - 1) / float(total)))
	if _loading_screen != null:
		_loading_screen.set_fraction(_load_fraction)

## The load's progress as the loading screen shows it (`UI-15`): 0 from a load call, the largest
## share of the preload's units done so far while it holds the game, 1 from the hand-over. A load
## without the preload stays at 0 until its hand-over.
func load_fraction() -> float:
	return _load_fraction

## A player's load (`UI-15`): the loading screen over everything (the one the main menu opened,
## or a new one), one frame drawn with it so it is on the display before the synchronous load call
## blocks, then the load with its terrain preload (`TERRAIN-59`). False when the save or world was
## refused: a screen this call opened is closed and the running city stays, as before; the main
## menu's screen stays up for the menu the caller returns to, which closes it. Otherwise the screen
## stays up until the hand-over, and Cancel or Esc returns to the main menu (the previous city is
## replaced by then). `kind` as LoadKind; `vegetation` for a new game.
func player_load(kind: LoadKind, path: String, vegetation := {}) -> bool:
	var opened_here: bool = LoadingScreen.current(get_tree()) == null
	var screen: LoadingScreen = LoadingScreen.open(get_tree(), path.get_file().get_basename())
	_loading_screen = screen
	_load_fraction = 0.0
	screen.set_fraction(0.0)
	await screen.wait_drawn()
	var loaded := false
	match kind:
		LoadKind.SAVE:
			loaded = menu_load_game_from_path(path, true)
		LoadKind.NEW_GAME:
			loaded = menu_start_new_game(path, vegetation, true)
		LoadKind.WORLD_DEFINITION:
			loaded = menu_load_world_definition(path, true)
	if not loaded:
		if opened_here:
			_close_loading_screen()
		_loading_screen = null
		return false
	# Cancel is taken from the hold's first frame (none run during the load call). A world without
	# a terrain renderer may have handed over within the call: the screen is gone then.
	if _loading_screen == screen:
		screen.cancel_requested.connect(_on_load_cancel_requested)
	return true

func _close_loading_screen() -> void:
	if _loading_screen != null:
		_loading_screen.close()
		_loading_screen = null

# Cancel during a player's load: back to the main menu, whose start closes the screen (it stays up
# across the change, so the world never shows). The load's jobs keep their own books (`TERRAIN-59`).
func _on_load_cancel_requested() -> void:
	if _loading_screen != null:
		_loading_screen.cancel_requested.disconnect(_on_load_cancel_requested)
	get_tree().change_scene_to_file("res://scenes/MainMenu.tscn")

## The terrain brush captures only the exposed world, like the vegetation brush.
func terrain_brush_world_input() -> bool:
	return _world_ready and _camera_window_focused and not _alt_orbit \
		and not Input.is_mouse_button_pressed(MOUSE_BUTTON_MIDDLE) and not _overlay_open()

func _input(event):
	# A release over a palette or popup still closes the world gesture that began it.
	if event is InputEventMouseButton and not event.pressed \
			and event.button_index == terrain_brush.stroke_button:
		terrain_brush.release(event)
	if event is InputEventMouseButton and not event.pressed \
			and event.button_index == biome_brush.stroke_button:
		biome_brush.release()
	if not _world_ready or not _camera_window_focused:
		return
	# Godot 4.7.1 dispatches every gesture twice from Input._parse_input_event_impl: once from
	# its gesture branch and once from the generic dispatch after it. The copy arrives in the
	# same frame with the same content, and is consumed here so no handler zooms or steps twice.
	if event is InputEventGesture:
		var key := "%s %d %d" % [event.as_text(), event.get_modifiers_mask(), Engine.get_process_frames()]
		if key == _last_gesture:
			_last_gesture = ""
			get_viewport().set_input_as_handled()
			return
		_last_gesture = key
	# The pause menu and Options cover the city: the wheel scrolls them, it does not zoom.
	if _ui_has_modal_popup() or _overlay_open():
		terrain_brush.interrupt()
		biome_brush.interrupt()
		_cancel_camera_motion()
		return
	if current_tool == Tool.SCULPT and terrain_brush.apply_gesture(event):
		get_viewport().set_input_as_handled()
		return
	if current_tool == Tool.BIOME and biome_brush.apply_gesture(event):
		get_viewport().set_input_as_handled()
		return
	# Over a menu the wheel, a two-finger scroll and a pinch are the menu's.
	if _is_scroll(event) and get_viewport().gui_get_hovered_control() != null:
		return
	var camera := get_viewport().get_camera_3d() as CameraNode
	if not camera:
		return
	if event is InputEventMouseButton:
		_handle_zoom_wheel(event)
		# Alt (Option on a Mac) with the left button stands in for the middle button, which a
		# touchpad does not have. It starts only over the world, so Alt-clicks on UI still land.
		if event.button_index == MOUSE_BUTTON_LEFT:
			if event.pressed and event.alt_pressed and get_viewport().gui_get_hovered_control() == null:
				_alt_orbit = true
				get_viewport().set_input_as_handled()
			elif not event.pressed and _alt_orbit:
				_alt_orbit = false
				get_viewport().set_input_as_handled()
	# Orbit turns by the exact motion of each event. The polled mouse velocity it replaces is
	# refreshed about every 100 ms, so the turn started late and ran on after the hand stopped.
	elif event is InputEventMouseMotion:
		if _alt_orbit or event.button_mask & MOUSE_BUTTON_MASK_MIDDLE:
			camera.orbit(event.relative)
			if _alt_orbit:
				get_viewport().set_input_as_handled()
	# A touchpad sends a two-finger scroll and a pinch as gestures, not as wheel buttons. The
	# scroll's delta is negative where a wheel turns up, one unit to a notch; a pinch scales the
	# orbit distance by its own factor. Modifiers belong to the brush, as they do for the wheel.
	elif event is InputEventPanGesture and not (event.ctrl_pressed or event.shift_pressed):
		camera.zoom(-event.delta.y)
	elif event is InputEventMagnifyGesture:
		camera.zoom(log(event.factor) / log(camera.zoom_speed))

static func _is_scroll(event: InputEvent) -> bool:
	return event is InputEventGesture or (event is InputEventMouseButton
		and event.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN])

# The pause menu or Options is up over the city.
func _overlay_open() -> bool:
	var menu := _top_menu()
	return menu != null and menu.has_method("is_overlay_open") and menu.is_overlay_open()

func _handle_camera_controls():
	var camera := get_viewport().get_camera_3d() as CameraNode
	if not camera: return
	if _overlay_open():
		return
	
	# WASD Panning
	var pan_dir = Vector3.ZERO
	if Input.is_key_pressed(KEY_W): pan_dir.z -= 1.0
	if Input.is_key_pressed(KEY_S): pan_dir.z += 1.0
	if Input.is_key_pressed(KEY_A): pan_dir.x -= 1.0
	if Input.is_key_pressed(KEY_D): pan_dir.x += 1.0
	
	if pan_dir.length_squared() > 0.0:
		camera.pan(pan_dir, 1.0)

func _unhandled_input(event):
	if not _world_ready:
		return
	if _ui_captures_keyboard_input():
		return
	if event is InputEventKey and event.pressed and not event.echo and _pause_menu_open():
		# The pause menu takes the keyboard: Esc resumes, nothing else reaches the city.
		if event.keycode == KEY_ESCAPE:
			_top_menu().toggle_pause_menu()
		get_viewport().set_input_as_handled()
		return
	if event is InputEventKey and event.pressed and not event.echo:
		# Roads continues its numbered tiles with 0.
		if event.keycode >= KEY_0 and event.keycode <= KEY_9 and not event.ctrl_pressed \
				and not event.alt_pressed and not event.meta_pressed and main_ui \
				and main_ui.has_method("handle_number_key") \
				and main_ui.handle_number_key(event.keycode - KEY_0):
			get_viewport().set_input_as_handled()
			return
		match event.keycode:
			KEY_R: _toggle_tool(Tool.ROAD)
			KEY_X: _toggle_tool(Tool.WALKWAY)
			KEY_Y: _toggle_tool(Tool.SCULPT)
			KEY_G:
				if current_tool == Tool.SCULPT and not (event.ctrl_pressed or event.alt_pressed or event.meta_pressed):
					terrain_brush.cycle_strength()
					get_viewport().set_input_as_handled()
			KEY_B: _toggle_tool(Tool.BULLDOZE)
			KEY_O: _toggle_tool(Tool.ROUNDABOUT)
			KEY_E:
				if current_tool == Tool.VEGETATION:
					vegetation_tool.toggle_mode()
					get_viewport().set_input_as_handled()
			KEY_V: _toggle_tool(Tool.SELECT) # Moved from S to avoid WASD overlap
			KEY_Z: 
				if event.ctrl_pressed:
					terrain_brush.end_stroke()
					biome_brush.end_stroke()
					if event.shift_pressed:
						simulation_node.redo_terrain_action()
					else:
						_handle_undo()
					if undo_notice: undo_notice.watch()
					get_viewport().set_input_as_handled()
				else:
					if main_ui: main_ui.build_menu.press("zoning")
			KEY_S:
				if event.ctrl_pressed:
					_handle_save_game()
			KEY_P: _toggle_agent_paths()
			KEY_T:
				if current_tool == Tool.ROAD:
					road_tool.set_straight_grade(not road_tool.intent()["straight_grade"])
					get_viewport().set_input_as_handled()
			KEY_COMMA, KEY_KP_SUBTRACT:
				step_simulation_speed(-1)
				get_viewport().set_input_as_handled()
			KEY_PERIOD, KEY_KP_ADD:
				step_simulation_speed(1)
				get_viewport().set_input_as_handled()
			KEY_SPACE:
				_toggle_pause()
				get_viewport().set_input_as_handled()
			KEY_TAB:
				if main_ui:
					main_ui.toggle_city_phone()
					get_viewport().set_input_as_handled()
			KEY_L:
				if event.ctrl_pressed:
					_handle_load_game()
			KEY_F12:
				_handle_money_and_demand_cheat()

			# Overlay Modes
			KEY_7, KEY_8, KEY_9, KEY_0, KEY_MINUS:
				_handle_overlay_mode(event.keycode)

			# The active height handle, one 0.5 m step (`ROAD-112` round I)
			KEY_PAGEUP: _handle_height_step(1)
			KEY_PAGEDOWN: _handle_height_step(-1)

			# Zoning Selection
			KEY_1, KEY_2:
				_handle_zoning_selection(event.keycode)

			KEY_ESCAPE:
				_handle_escape()

			# Enter: a freeform road's edit phase starts, then builds (`ROAD-112` round N).
			KEY_ENTER, KEY_KP_ENTER:
				_handle_confirm()

	if event is InputEventMouseButton:
		if current_tool == Tool.SCULPT and event.pressed and terrain_brush_world_input() \
				and terrain_brush.press(event):
			get_viewport().set_input_as_handled()
			return
		if current_tool == Tool.BIOME and event.pressed and terrain_brush_world_input() \
				and biome_brush.press(event):
			get_viewport().set_input_as_handled()
			return
		_handle_mouse(event)

func _handle_zoom_wheel(event: InputEventMouseButton) -> void:
	if not event.pressed:
		return
	# Ctrl sizes the brush and Shift cycles its options; neither gesture also zooms.
	if event.ctrl_pressed or event.shift_pressed:
		return

	var zoom_delta := 0.0
	if event.button_index == MOUSE_BUTTON_WHEEL_UP:
		zoom_delta = 1.0
	elif event.button_index == MOUSE_BUTTON_WHEEL_DOWN:
		zoom_delta = -1.0
	else:
		return

	var camera := get_viewport().get_camera_3d() as CameraNode
	if camera:
		camera.zoom(zoom_delta)

func _ui_has_modal_popup() -> bool:
	# Dialogs and menus are embedded subwindows of the game window, so its own focus owner never
	# sees their controls: a file name typed into the save dialog also panned the camera.
	for window in get_viewport().get_embedded_subwindows():
		if window.visible and (window.exclusive or window.has_focus()):
			return true
	return false

func _ui_captures_keyboard_input() -> bool:
	var viewport := get_viewport()
	var focus_owner := viewport.gui_get_focus_owner()
	var editing_focus := (
		focus_owner is SpinBox
		or focus_owner is LineEdit
		or focus_owner is TextEdit
		or focus_owner is CodeEdit
	)
	return _ui_has_modal_popup() or editing_focus

func _handle_escape():
	if current_tool == Tool.SELECT and select_tool and select_tool.clear_selection():
		get_viewport().set_input_as_handled()
		return
	if building_inspector and building_inspector.is_inspecting():
		building_inspector.close_window()
		get_viewport().set_input_as_handled()
		return
	if current_tool != Tool.NONE:
		_put_down_tool()
	elif agent_inspector and agent_inspector.end_inspection():
		get_viewport().set_input_as_handled()
	elif junction_debug_overlay and junction_debug_overlay.unfocus():
		get_viewport().set_input_as_handled()
	elif main_ui and main_ui.has_method("close_open_panel") and main_ui.close_open_panel():
		get_viewport().set_input_as_handled()
	elif _top_menu() and _top_menu().has_method("toggle_pause_menu"):
		# Nothing left to cancel: the pause menu.
		_top_menu().toggle_pause_menu()
		get_viewport().set_input_as_handled()

func _top_menu() -> Node:
	return get_parent().get_node_or_null("TopMenu")

func _pause_menu_open() -> bool:
	var menu := _top_menu()
	return menu != null and menu.has_method("is_pause_menu_open") and menu.is_pause_menu_open()

func _toggle_agent_paths():
	if agents_node:
		agents_node.show_paths = not agents_node.show_paths
		if not agents_node.show_paths:
			if agents_node.has_method("clear_debug_overlay"):
				agents_node.clear_debug_overlay()
			else:
				agents_node.debug_mesh.clear_surfaces()
		print("Agent Path Debug: ", agents_node.show_paths)

# --- Logic Hub ---

func _toggle_tool(tool_type: Tool):
	if current_tool == tool_type:
		_cancel_active_tool()
	else:
		_cancel_active_tool()
		current_tool = tool_type
		_activate_tool_logic(current_tool, true)
		print("Tool Switched to: ", Tool.keys()[current_tool])

# Esc or a right click: the tool is put down and the menu shows what else its category has.
func _put_down_tool() -> void:
	if main_ui and main_ui.get("build_menu") != null:
		main_ui.build_menu.put_down()
	else:
		_cancel_active_tool()

func _cancel_active_tool():
	if current_tool != Tool.NONE:
		_activate_tool_logic(current_tool, false)
		current_tool = Tool.NONE

func edit_farm_field(info: Dictionary) -> void:
	_cancel_active_tool()
	current_tool = Tool.FIELD_EDIT
	_activate_tool_logic(current_tool, true)
	field_edit_tool.begin_edit(info)

func _on_field_changed(building_id: int, details: Dictionary) -> void:
	if building_inspector:
		building_inspector.apply_field_edit(building_id, details)
	if road_tool:
		road_tool.mark_network_topology_dirty()

func _activate_tool_logic(tool_type: Tool, enabled: bool):
	# Keep farm details visible while vertex releases update their values.
	if enabled and tool_type != Tool.FIELD_EDIT and building_inspector:
		building_inspector.close_window()
	match tool_type:
		Tool.ROAD:
			if zoning_overlay: zoning_overlay.set_tool_active(enabled)
			if road_tool:
				if not enabled:
					road_tool.cancel_road()
				road_tool.active = enabled
				if enabled:
					# R draws the last road type picked (`ROAD-101`).
					road_tool.set_road_type(road_tool.intent()["last_road_type_id"])
					road_tool.mark_network_topology_dirty()
		Tool.WALKWAY: 
			if zoning_overlay: zoning_overlay.set_tool_active(enabled)
			if road_tool: 
				if not enabled:
					road_tool.cancel_road()
				road_tool.active = enabled
				if enabled:
					road_tool.set_road_type(road_tool.WALKWAY_ROAD_TYPE)
		Tool.AGENT: if agents_node: pass # Agents diag always available
		Tool.ZONING:
			if paint_tool != null:
				_show_land_paint(enabled)
		Tool.SERVICES:
			if service_building_tool: service_building_tool.active = enabled
			if zoning_overlay: zoning_overlay.set_tool_active(enabled)
		Tool.INDUSTRY:
			if industry_building_tool: industry_building_tool.active = enabled
			if zoning_overlay: zoning_overlay.set_tool_active(enabled)
			if enabled:
				_sync_industry_deposits_overlay()
			else:
				_restore_industry_deposits_overlay()
				_selected_industry_resource_id = ""
		Tool.SELECT:
			if select_tool: select_tool.active = enabled
		Tool.VEGETATION:
			if vegetation_tool: vegetation_tool.active = enabled
		Tool.BIOME:
			biome_brush.set_active(enabled)
		Tool.BULLDOZE:
			if bulldoze_tool: bulldoze_tool.active = enabled
		Tool.ROUNDABOUT:
			if zoning_overlay: zoning_overlay.set_tool_active(enabled)
			if roundabout_tool: roundabout_tool.set_tool_active(enabled)
		Tool.ZEBRA:
			if zebra_tool: zebra_tool.set_tool_active(enabled)
		Tool.FIELD_EDIT:
			if not enabled and field_edit_tool:
				field_edit_tool.cancel_edit()

func _toggle_zoning_overlay():
	_toggle_tool(Tool.ZONING)

# The zoning tool and its drawing beside the cell overlay: the parcels' fills and outlines, which
# find the tool beside them for the drag's preview (round F3).
func _make_land_paint() -> void:
	var stream := get_node_or_null("../StreamNode")
	paint_tool = PaintToolScript.new()
	paint_tool.name = "PaintTool"
	paint_tool.simulation_node = simulation_node
	parcel_outlines = preload("res://scripts/renderers/parcel_outlines.gd").new()
	parcel_outlines.name = "ParcelOutlines"
	for node in [paint_tool, parcel_outlines]:
		if node != paint_tool:
			node.simulation_node = simulation_node
			node.stream_node = stream
		get_parent().call_deferred("add_child", node)

## Whether the Zoning tool is running (it is always the parcel paint tool).
func is_land_paint() -> bool:
	return paint_tool != null and current_tool == Tool.ZONING

# The paint tool with its drawing on or off (the cells' overlay fades out while it runs).
func _show_land_paint(enabled: bool) -> void:
	paint_tool.active = enabled
	parcel_outlines.shown = (enabled or _parcels_shown) and not _driving

## Draws the parcels with no zoning tool in hand, while the menu's Zoning is open.
func show_parcels(shown: bool) -> void:
	_parcels_shown = shown
	if parcel_outlines != null:
		parcel_outlines.shown = (shown or is_land_paint()) and not _driving

func _handle_undo():
	# The paint tool cancels its pending gesture before the shared Rust undo is queued.
	if is_land_paint():
		paint_tool.cancel()
	SoundEvents.play("ui.undo")
	simulation_node.undo_action()

func _handle_money_and_demand_cheat() -> void:
	if not simulation_node or not simulation_node.has_method("apply_money_and_max_demand_cheat"):
		return
	var balance: float = simulation_node.apply_money_and_max_demand_cheat()
	print("Cheat applied: +1000000 money, private growth checks bypassed. Treasury: ", balance)
	get_viewport().set_input_as_handled()

func _default_save_name() -> String:
	if not _current_save_path.is_empty():
		return _current_save_path.get_file()
	return "savegame.sqlite"

# `preload_terrain` (`TERRAIN-59`): the hold also preloads the base terrain within the terrain
# memory target before the hand-over (a player's load).
func _refresh_after_world_load(preload_terrain := false):
	_load_started_us = Time.get_ticks_usec()
	_load_fraction = 0.0
	# Another city's clock is its own.
	_speed_before_drive = 0.0
	if drive_mode != null:
		drive_mode.stop()
		drive_mode.forget_city()
		standing_helicopter.end()
	if main_ui:
		main_ui.city_phone.forget_city()
	if road_tool and road_tool.is_drawing():
		road_tool.cancel_road()
	_cancel_active_tool()
	if building_inspector:
		building_inspector.close_window()
	if agent_inspector:
		agent_inspector.end_inspection()
	# Both load paths pause Rust; reset the controls that display and toggle that state.
	set_simulation_speed(0.0, false)
	# Never leave the previous world's road chunks visible while the new terrain is rebuilt.
	if road_tool:
		road_tool.reset_main_mesh_chunks()
	# The road chunks then stream in nearest first (RENDER-32-P): their one-time resources here.
	var roads := get_node_or_null("../NetworkRenderer/RoadChunkHydration")
	if roads != null:
		roads.prewarm()
	if terrain_node:
		terrain_node.rebuild_from_simulation_state()
	if water_node:
		water_node.rebuild_from_simulation_state()
	var vegetation := get_node_or_null("../Vegetation")
	if vegetation:
		vegetation.rebuild_from_simulation_state()
	for path in ["../Grass", "../UnderstoryFloor"]:
		var renderer := get_node_or_null(path)
		if renderer:
			renderer.rebuild_from_simulation_state()
	if buildings_node:
		buildings_node.reload_asset_packs()
	if zoning_overlay: zoning_overlay.full_refresh()
	if parcel_outlines:
		parcel_outlines.full_refresh()
	if agents_node:
		agents_node.update_swarm()
	# The game is handed over once the terrain near the camera is ready (_await_world_ready); a
	# scene without a terrain renderer has nothing to wait for.
	_world_ready = false
	if terrain_node != null:
		terrain_node.set_load_settling(true)
		if preload_terrain:
			terrain_node.begin_load_preload()
	_await_world_ready()

func _handle_save_game():
	terrain_brush.end_stroke()
	SaveBrowser.open(_browser_parent(), SaveBrowser.MODE_SAVE, SAVES_DIR, _finish_save_game_selection, _default_save_name())

func _handle_load_game():
	SaveBrowser.open(_browser_parent(), SaveBrowser.MODE_LOAD, SAVES_DIR, _finish_load_game_selection)

# Under TopMenu the browser counts as an open overlay (no camera input, no shortcuts).
func _browser_parent() -> Node:
	var menu := _top_menu()
	return menu if menu else self

func _finish_save_game_selection(path: String) -> void:
	if simulation_node.save_game(path):
		_current_save_path = path
		print("Saved game to: ", path)
	else:
		push_error("Save failed: " + path)

func _finish_load_game_selection(path: String) -> void:
	if not await player_load(LoadKind.SAVE, path):
		# The running city stays; the browser opens again saying why the save was refused.
		SaveBrowser.open(_browser_parent(), SaveBrowser.MODE_LOAD, SAVES_DIR,
			_finish_load_game_selection).show_refusal(world_load_error())

func _toggle_pause():
	var speed: float = 0.0 if _simulation_speed > 0.0 else 1.0
	set_simulation_speed(speed)

# Slows a fast clock as the player starts to drive or walk, and lets it run on afterwards unless they
# paused it.
func _hold_clock() -> void:
	if not _driving:
		if _speed_before_drive > 0.0 and _simulation_speed > 0.0:
			set_simulation_speed(_speed_before_drive, false)
		_speed_before_drive = 0.0
	elif _simulation_speed > MOST_DRIVING_SPEED:
		_speed_before_drive = _simulation_speed
		set_simulation_speed(MOST_DRIVING_SPEED, false)

## The running simulation speed; 0 while paused.
func simulation_speed() -> float:
	return _simulation_speed

func set_simulation_speed(speed: float, notify := true):
	# The clock stays stopped until the loaded world is handed over.
	if not _world_ready and speed > 0.0:
		return
	if _driving and speed > MOST_DRIVING_SPEED:
		speed = MOST_DRIVING_SPEED
	if not simulation_node.set_simulation_speed(speed):
		return
	var previous := _simulation_speed
	_simulation_speed = maxf(speed, 0.0)
	if notify and previous != _simulation_speed:
		simulation_speed_changed.emit(previous, _simulation_speed)
	if main_ui and main_ui.has_method("set_sim_speed_display"):
		main_ui.set_sim_speed_display(_simulation_speed)

func step_simulation_speed(direction: int):
	var speed_steps := SimulationNode.get_simulation_speed_steps()
	var current_speed: float = _simulation_speed
	var target_index := 0
	if direction > 0:
		target_index = speed_steps.size() - 1
		for i in range(speed_steps.size()):
			if speed_steps[i] > current_speed + 0.001:
				target_index = i
				break
	else:
		target_index = 0
		for i in range(speed_steps.size() - 1, -1, -1):
			if speed_steps[i] < current_speed - 0.001:
				target_index = i
				break
	set_simulation_speed(speed_steps[target_index])

func _handle_overlay_mode(keycode):
	var mode = 0
	match keycode:
		KEY_7: mode = 0
		KEY_8: mode = 1
		KEY_9: mode = 2
		KEY_0: mode = 3
		KEY_MINUS: mode = DEPOSITS_OVERLAY_MODE
	_set_overlay_mode(mode)

func _set_overlay_mode(mode: int) -> void:
	var clamped_mode := clampi(mode, 0, DEPOSITS_OVERLAY_MODE)
	if _industry_deposits_overlay_forced and current_tool == Tool.INDUSTRY:
		if clamped_mode != DEPOSITS_OVERLAY_MODE:
			_industry_previous_overlay_mode = clamped_mode
		if terrain_node:
			terrain_node.overlay_mode = DEPOSITS_OVERLAY_MODE
		return
	if terrain_node:
		terrain_node.overlay_mode = clamped_mode

func _sync_industry_deposits_overlay() -> void:
	if current_tool != Tool.INDUSTRY or _selected_industry_resource_id.is_empty():
		_restore_industry_deposits_overlay()
		return
	if _industry_deposits_overlay_forced:
		if terrain_node:
			terrain_node.overlay_mode = DEPOSITS_OVERLAY_MODE
		return
	_industry_previous_overlay_mode = int(terrain_node.overlay_mode) if terrain_node else 0
	_industry_deposits_overlay_forced = true
	if terrain_node:
		terrain_node.overlay_mode = DEPOSITS_OVERLAY_MODE

func _restore_industry_deposits_overlay() -> void:
	if not _industry_deposits_overlay_forced:
		return
	_industry_deposits_overlay_forced = false
	if terrain_node:
		terrain_node.overlay_mode = clampi(_industry_previous_overlay_mode, 0, DEPOSITS_OVERLAY_MODE)

func _handle_zoning_selection(keycode):
	if current_tool != Tool.ZONING:
		_toggle_tool(Tool.ZONING)
	if main_ui == null:
		return
	match keycode:
		KEY_1: main_ui.build_menu.zoning.pick("control:%d" % PaintToolScript.DragControl.STREET)
		KEY_2: main_ui.build_menu.zoning.pick("control:%d" % PaintToolScript.DragControl.BLOCK)

func select_service_asset(asset_id: String) -> void:
	if current_tool != Tool.SERVICES:
		_cancel_active_tool()
		current_tool = Tool.SERVICES
		_activate_tool_logic(current_tool, true)
	if service_building_tool:
		service_building_tool.select_asset(asset_id)

func select_industry_asset(asset_id: String, resource_id: String = "") -> void:
	if current_tool != Tool.INDUSTRY:
		_cancel_active_tool()
		current_tool = Tool.INDUSTRY
		_activate_tool_logic(current_tool, true)
	if industry_building_tool:
		industry_building_tool.select_asset(asset_id)
	_selected_industry_resource_id = resource_id.strip_edges()
	_sync_industry_deposits_overlay()

func _handle_mouse(event):
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT and event.pressed:
		if current_tool == Tool.NONE and building_inspector:
			_handle_inspect_click(event.position)
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_RIGHT and event.pressed:
		_handle_right_click()

func _handle_inspect_click(mouse_pos: Vector2) -> void:
	var camera := get_viewport().get_camera_3d()
	if not camera:
		return
	if building_signs != null and building_signs.click(mouse_pos):
		return
	# The click waits for the core, so a click during a frame is not taken for one on nothing
	# (`CODE-25`).
	var pos = simulation_node.intersect_world_surface(
		camera.project_ray_origin(mouse_pos),
		camera.project_ray_normal(mouse_pos),
		true
	)
	if pos == null:
		building_inspector.close_window()
		return
	# With the junction overlay on, a click on a junction focuses it instead of inspecting.
	if junction_debug_overlay and junction_debug_overlay.try_focus_at(pos):
		return
	# A click on an agent inspects it; any other click ends that inspection.
	if agent_inspector and agent_inspector.try_inspect_at(pos):
		return
	building_inspector.try_inspect(pos, mouse_pos)

# A home, work or destination link in the agent inspector: open that building, never toggle it.
func _on_agent_building_requested(world_pos: Vector3, screen_pos: Vector2) -> void:
	if building_inspector:
		building_inspector.try_inspect(world_pos, screen_pos, false, false)

func _handle_right_click():
	if (current_tool == Tool.ROAD or current_tool == Tool.WALKWAY) and road_tool.is_drawing():
		road_tool.cancel_road()
	elif current_tool != Tool.SCULPT:
		_put_down_tool()

func _handle_confirm() -> void:
	if (current_tool == Tool.ROAD or current_tool == Tool.WALKWAY) and road_tool and road_tool.is_drawing():
		road_tool.confirm_road()

func _handle_height_step(steps: int) -> void:
	if (current_tool == Tool.ROAD or current_tool == Tool.WALKWAY) and road_tool:
		road_tool.step_height(steps)

func menu_save_game() -> void:
	_handle_save_game()

func menu_load_game() -> void:
	_handle_load_game()

## Loads the save at `path`; `preload_terrain` (a player's load, `TERRAIN-59`): the hand-over
## also waits for the base terrain's preload.
func menu_load_game_from_path(path: String, preload_terrain := false) -> bool:
	terrain_brush.end_stroke()
	if path.is_empty():
		return false
	if simulation_node.load_game(path):
		_current_save_path = path
		_refresh_after_world_load(preload_terrain)
		print("Loaded game from: ", path)
		return true
	push_error("Load failed: " + path)
	return false

## Why the last load, new game or blank world was refused (Rust's message); empty after one
## that succeeded.
func world_load_error() -> String:
	return simulation_node.get_world_load_error()

## Loads the world definition at `path` (`preload_terrain` as menu_load_game_from_path).
func menu_load_world_definition(path: String, preload_terrain := false) -> bool:
	terrain_brush.end_stroke()
	if path.is_empty():
		return false
	if simulation_node.load_world_definition(path):
		_current_save_path = ""
		_refresh_after_world_load(preload_terrain)
		print("Loaded world definition: ", path)
		return true
	push_error("Load world definition failed: " + path)
	return false

## Starts a game on a world definition with the vegetation parameters the dialog chose.
## Missing keys fall back to the Rust defaults, and Rust sanitises the values it receives.
## `preload_terrain` as menu_load_game_from_path.
func menu_start_new_game(path: String, vegetation: Dictionary, preload_terrain := false) -> bool:
	terrain_brush.end_stroke()
	if path.is_empty():
		return false
	var defaults: Dictionary = VegetationOptions.new().get_default_config()
	var started: bool = simulation_node.start_new_game(
		path,
		bool(vegetation.get("enabled", defaults["enabled"])),
		int(vegetation.get("seed", defaults["seed"])),
		float(vegetation.get("coverage", defaults["coverage"])),
		float(vegetation.get("canopy_stems_per_ha", defaults["canopy_stems_per_ha"]))
	)
	if started:
		_refresh_after_world_load(preload_terrain)
		set_simulation_speed(0.0)
		print("Started new game on world: ", path)
		return true
	push_error("Start new game failed: " + path)
	return false

func menu_set_overlay_mode(mode: int) -> void:
	_set_overlay_mode(mode)

func menu_toggle_zoning_overlay() -> void:
	_toggle_zoning_overlay()

func menu_drive() -> void:
	_begin_steering(DriveMode.By.CAR)

func menu_walk() -> void:
	_begin_steering(DriveMode.By.FOOT)

func menu_fly() -> void:
	_begin_steering(DriveMode.By.AIR)

func _begin_steering(by: DriveMode.By) -> void:
	if _world_ready and drive_mode != null:
		_cancel_active_tool()
		drive_mode.begin(by)

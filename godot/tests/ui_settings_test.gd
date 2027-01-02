# SPDX-License-Identifier: GPL-3.0-or-later

## Verifies settings normalization/default recovery and coherent UI scale refreshes.
## The original settings file is restored; benchmark setup and assertions stay outside timing.
extends SceneTree

const Settings = preload("res://scripts/core/game_settings.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")
var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	var had_config := FileAccess.file_exists(Settings.CFG_PATH)
	var original := FileAccess.get_file_as_bytes(Settings.CFG_PATH) if had_config else PackedByteArray()
	var cfg := ConfigFile.new()
	cfg.set_value(Settings.SECTION_ACCESSIBILITY, Settings.KEY_UI_SCALE, 1.25)
	cfg.set_value("layout/probe", "window_width", 9999)
	_expect(Settings.save_config(cfg) == OK, "Fixture settings must save")
	var style: Script = UIStyle
	for argument in OS.get_cmdline_user_args():
		if argument.begins_with("--style-path="):
			style = load(argument.trim_prefix("--style-path="))
	if "--benchmark-ui-scale" in OS.get_cmdline_user_args():
		_benchmark(style)
	else:
		for invalid in [NAN, INF, -INF]:
			_expect(Settings.normalized_ui_scale(invalid) == Settings.DEFAULT_UI_SCALE, "Non-finite scale must use the default")
		for pair in [[-1.0, 0.8], [0.8, 0.8], [1.24, 1.25], [1.5, 1.5], [2.0, 2.0], [2.5, 2.0]]:
			_expect(is_equal_approx(Settings.normalized_ui_scale(pair[0]), pair[1]), "Finite scale retains clamping and 0.05 steps")
		# ConfigFile keeps values parsed before an error; recovery must reset the whole object.
		Settings._write_defaults(cfg)
		_expect(not cfg.has_section("layout/probe"), "Defaults must discard partially parsed layout state")
		_expect(Settings.load_config().has_section("layout/probe"), "Valid config loads must preserve unrelated layout state")
		_expect(Settings.save_ui_scale(NAN) == OK and Settings.get_ui_scale() == Settings.DEFAULT_UI_SCALE, "Saving an invalid scale must never persist NaN")
		_test_refresh(style)
		_test_building_quality()
		_test_frame_settings()
		_test_shadow_quality()
		_test_graphics_levels()
		_test_single_road_preview_mode()
		await _test_overlay_swallows_clicks()
	if had_config:
		var file := FileAccess.open(Settings.CFG_PATH, FileAccess.WRITE)
		file.store_buffer(original)
		file.close()
	else:
		DirAccess.remove_absolute(ProjectSettings.globalize_path(Settings.CFG_PATH))
	print("ui_settings_test: %s" % ("PASS" if _failures == 0 else "FAIL"))
	quit(_failures)

func _test_building_quality() -> void:
	for value in [-1, 0, 1, 2, 9]:
		Settings.set_value(Settings.SECTION_GRAPHICS, Settings.KEY_BUILDING_LOD_QUALITY, value)
		_expect(Settings.get_building_lod_quality() == (value if value >= 0 and value <= 2 else 1), "Quality IDs normalize to the shared Balanced default")
	var panel := preload("res://scripts/ui/graphics_options.gd").new()
	root.add_child(panel)
	panel._lod_quality.item_selected.emit(2)
	_expect(panel.has_pending_changes() and Settings.get_building_lod_quality() == 1, "Pending quality must not change persisted settings")
	panel.refresh()
	_expect(not panel.has_pending_changes() and panel._lod_quality.selected == 1, "Discard restores persisted quality")
	panel._lod_quality.item_selected.emit(0)
	_expect(panel.apply_changes() == OK and Settings.get_building_lod_quality() == 0, "Apply persists quality")
	panel.reset_defaults()
	_expect(panel.has_pending_changes() and panel._lod_quality.selected == 1, "Reset proposes Balanced without applying it")
	panel.free()

func _test_frame_settings() -> void:
	for pair in [[75, 0], [60, 60], [0, 0]]:
		Settings.set_value(Settings.SECTION_GRAPHICS, Settings.KEY_MAX_FPS, pair[0])
		_expect(Settings.get_max_fps() == pair[1], "Max FPS outside the choices falls back to Unlimited")
	for pair in [[0.9, 1.0], [0.67, 0.67]]:
		Settings.set_value(Settings.SECTION_GRAPHICS, Settings.KEY_RENDER_SCALE, pair[0])
		_expect(is_equal_approx(Settings.get_render_scale(), pair[1]), "Render scale outside the choices falls back to native")
	Settings.set_menu_frame_cap(true)
	_expect(Engine.max_fps == Settings.MENU_MAX_FPS, "The main menu caps an unlimited frame rate")
	Settings.set_value(Settings.SECTION_GRAPHICS, Settings.KEY_MAX_FPS, 60)
	Settings.apply_max_fps()
	_expect(Engine.max_fps == 60, "The main menu keeps a lower player cap")
	Settings.set_value(Settings.SECTION_GRAPHICS, Settings.KEY_MAX_FPS, 0)
	Settings.set_menu_frame_cap(false)
	_expect(Engine.max_fps == 0, "Leaving the main menu restores the player's cap")
	# A world starting up must not replace the player's cap with one of its own.
	Settings.set_value(Settings.SECTION_GRAPHICS, Settings.KEY_MAX_FPS, 30)
	Settings.apply_max_fps()
	var simulation := SimulationNode.new()
	root.add_child(simulation)
	_expect(Engine.max_fps == 30, "Starting a world keeps the player's cap")
	simulation.free()
	Settings.set_value(Settings.SECTION_GRAPHICS, Settings.KEY_MAX_FPS, 0)
	var panel := preload("res://scripts/ui/graphics_options.gd").new()
	root.add_child(panel)
	panel._max_fps.item_selected.emit(2)
	_expect(panel.has_pending_changes() and Settings.get_max_fps() == 0, "Pending max FPS must not change persisted settings")
	_expect(panel.apply_changes() == OK and Settings.get_max_fps() == 60 and Engine.max_fps == 60, "Apply persists and applies max FPS")
	panel.reset_defaults()
	_expect(panel.apply_changes() == OK and Engine.max_fps == 0 and is_equal_approx(root.scaling_3d_scale, 1.0), "Reset restores the uncapped native frame")
	panel.free()

# The top choice (`RENDER-134`) sets its level's choices at once and reads Custom once one differs;
# the renderers then draw to that level's distances.
func _test_graphics_levels() -> void:
	const Levels := preload("res://scripts/core/graphics_levels.gd")
	var panel := preload("res://scripts/ui/graphics_options.gd").new()
	root.add_child(panel)
	panel.reset_defaults()
	_expect(panel._level.selected == Levels.HIGH, "The defaults are High")
	panel._level.item_selected.emit(Levels.LOW)
	_expect(panel._level.selected == Levels.LOW and panel.apply_changes() == OK, "Low is chosen whole")
	_expect(Settings.get_level(Settings.KEY_TREES) == Levels.LOW and not Settings.get_contact_shadows()
		and Settings.get_shadow_quality() == Settings.SHADOW_QUALITY_LOW, "Low is stored")
	_expect(Levels.tree_far_m() == 2500.0 and Levels.shadow_range_m() == 150.0 and Levels.mirror_count() == 0,
		"Low draws to its own distances")
	panel._choices[Settings.KEY_TREES].item_selected.emit(Levels.ULTRA)
	_expect(panel._level.selected == Levels.CUSTOM, "One choice apart reads Custom")
	panel._level.item_selected.emit(Levels.ULTRA)
	_expect(panel._level.selected == Levels.ULTRA, "Ultra is chosen whole")
	panel._choices[Settings.KEY_ANTI_ALIASING].item_selected.emit(Settings.AntiAliasing.MSAA_4X)
	_expect(panel.apply_changes() == OK and root.msaa_3d == Viewport.MSAA_4X, "Four samples reach the view")
	panel.reset_defaults()
	_expect(panel.apply_changes() == OK and root.msaa_3d == Viewport.MSAA_DISABLED
		and Levels.tree_far_m() == 4500.0, "Reset restores High")
	panel.free()

# Medium (`RENDER-15`): stored as its own value so an old file's Low stays Low, listed between
# Low and High, and High's sun exactly as before Medium existed.
func _test_shadow_quality() -> void:
	for pair in [[0, 0], [1, 1], [2, 2], [3, 3], [4, 0], [-1, 0]]:
		Settings.set_value(Settings.SECTION_GRAPHICS, Settings.KEY_SHADOW_QUALITY, pair[0])
		_expect(Settings.get_shadow_quality() == pair[1], "Shadow quality %d reads back as %d" % pair)
	Settings.set_value(Settings.SECTION_GRAPHICS, Settings.KEY_SHADOW_QUALITY, Settings.SHADOW_QUALITY_LOW)
	var panel := preload("res://scripts/ui/graphics_options.gd").new()
	root.add_child(panel)
	_expect(panel._shadow_quality.item_count == 4 and panel._shadow_quality.selected == 0, "A saved Low shows as Low, the first of four")
	panel._shadow_quality.item_selected.emit(1)
	_expect(panel.apply_changes() == OK and Settings.get_shadow_quality() == Settings.SHADOW_QUALITY_MEDIUM, "Apply persists Medium")
	panel.refresh()
	_expect(panel._shadow_quality.selected == 1, "Medium reads back as the second choice")
	panel.reset_defaults()
	_expect(panel._shadow_quality.selected == 2 and panel.apply_changes() == OK
		and Settings.get_shadow_quality() == Settings.SHADOW_QUALITY_HIGH, "Reset restores High")
	panel.free()
	var lighting := preload("res://scripts/core/scene_lighting.gd")
	var filter_path := "rendering/lights_and_shadows/directional_shadow/soft_shadow_filter_quality"
	var sun := DirectionalLight3D.new()
	# High as `apply_shadow_quality` set it before Medium, from any level the player left.
	for previous in [Settings.SHADOW_QUALITY_LOW, Settings.SHADOW_QUALITY_MEDIUM]:
		lighting.apply_shadow_quality(sun, previous)
		lighting.apply_shadow_quality(sun, Settings.SHADOW_QUALITY_HIGH)
		_expect(is_equal_approx(sun.light_angular_distance, lighting.SUN_ANGULAR_DISTANCE_DEG)
			and sun.shadow_blur == lighting.SHADOW_BLUR
			and sun.directional_shadow_mode == DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS
			and sun.directional_shadow_blend_splits, "High keeps its sun after level %d" % previous)
	lighting.apply_shadow_quality(sun, Settings.SHADOW_QUALITY_MEDIUM)
	_expect(is_equal_approx(sun.light_angular_distance, lighting.SUN_ANGULAR_DISTANCE_DEG)
		and sun.shadow_blur == lighting.SHADOW_BLUR
		and sun.directional_shadow_mode == DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS
		and not sun.directional_shadow_blend_splits, "Medium is High's soft shadow over two unblended splits")
	lighting.apply_shadow_quality(sun, Settings.SHADOW_QUALITY_LOW)
	_expect(sun.light_angular_distance == 0.0 and sun.shadow_blur == 0.0
		and sun.directional_shadow_mode == DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS
		and not sun.directional_shadow_blend_splits, "Low is unchanged")
	lighting.apply_shadow_quality(sun, Settings.SHADOW_QUALITY_HIGH)
	_expect(ProjectSettings.get_setting(filter_path) == 4, "High's soft filter is the project's quality 4 (VEG-25)")
	_expect(lighting.soft_shadow_filter_quality(false) == RenderingServer.SHADOW_QUALITY_SOFT_HIGH
		and lighting.soft_shadow_filter_quality(true) == RenderingServer.SHADOW_QUALITY_SOFT_MEDIUM,
		"A temporal upscaler takes the medium filter, native resolution the project's")
	sun.free()

func _test_refresh(style: Script) -> void:
	var viewport := SubViewport.new()
	viewport.size = Vector2i(1920, 1080)
	root.add_child(viewport)
	var window := Window.new()
	window.visible = false
	viewport.add_child(window)
	var label := Label.new()
	window.add_child(label)
	var small := Label.new()
	label.add_child(small)
	_expect(Settings.save_ui_scale(1.25) == OK, "Scale must save before refresh")
	style.set_window_base_size(window, Vector2i(400, 300), Vector2i(200, 120), viewport)
	style.set_font_size(label, 13)
	style.set_font_size(small, 4)
	style.refresh_scaled_font_sizes(viewport)
	_expect(label.get_theme_font_size("font_size") == 16 and small.get_theme_font_size("font_size") == 8, "Refresh retains rounding and minimum font size through nested nodes")
	_expect(window.size == Vector2i(500, 375) and window.min_size == Vector2i(250, 150), "Refresh preserves base and minimum window scaling")
	_expect(Settings.save_ui_scale(1.5) == OK, "A later scale must save")
	style.refresh_scaled_font_sizes(viewport)
	_expect(label.get_theme_font_size("font_size") == 20 and window.size == Vector2i(600, 450), "A later refresh reads the changed setting rather than cached state")
	_expect(Settings.save_ui_scale(0.8) == OK, "A smaller scale must save")
	style.refresh_scaled_font_sizes(viewport)
	_expect(label.get_theme_font_size("font_size") == 10 and window.size == Vector2i(600, 450), "Smaller text retains the player's larger window")
	# Leaving fullscreen shrinks the surface the window opens on; the window must shrink with it.
	window.position = Vector2i(1300, 600)
	viewport.size = Vector2i(500, 400)
	_expect(window.size == Vector2i(460, 368) and window.position == Vector2i(40, 32), "A shrinking viewport refits the window inside it")
	viewport.free()

func _benchmark(style: Script) -> void:
	for count in [16, 256, 4096]:
		var container := Node.new()
		root.add_child(container)
		var labels: Array[Label] = []
		for index in count:
			var label := Label.new()
			label.set_meta(UIStyle.FONT_SIZE_META, 13)
			container.add_child(label)
			labels.append(label)
		style.refresh_scaled_font_sizes(container)
		var samples: Array[float] = []
		for sample in 9:
			var start := Time.get_ticks_usec()
			style.refresh_scaled_font_sizes(container)
			samples.append(float(Time.get_ticks_usec() - start))
			_expect(labels.all(func(label: Label): return label.get_theme_font_size("font_size") == 16), "Every benchmark label must keep the expected font size")
		samples.sort()
		print("UI_SCALE_BENCH " + JSON.stringify({"labels": count, "median_us": samples[4], "samples_us": samples}))
		container.free()

# A click on an Options row (rows pass the mouse up for their hover) must not fall through to
# the city as unhandled input, where it inspected the building under the menu.
func _test_overlay_swallows_clicks() -> void:
	# The headless window is 64 x 64; the row must be on screen for the click to land on it.
	var window_size := root.size
	root.size = Vector2i(1600, 900)
	var probe := ClickProbe.new()
	root.add_child(probe)
	var menu = preload("res://scripts/ui/options_menu.gd").new()
	root.add_child(menu)
	menu.popup_options("gameplay")
	await process_frame
	await process_frame
	var row: Control = menu._panels["display"][0].get_child(1)
	var click := InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.position = row.get_global_rect().position + Vector2(20, row.size.y * 0.5)
	click.global_position = click.position
	click.pressed = true
	root.push_input(click)
	click = click.duplicate()
	click.pressed = false
	root.push_input(click)
	_expect(probe.clicks == 0, "A click on an Options row must not reach the city")
	menu.free()
	probe.free()
	root.size = window_size

class ClickProbe extends Node:
	var clicks := 0
	func _unhandled_input(event: InputEvent) -> void:
		if event is InputEventMouseButton:
			clicks += 1

func _test_single_road_preview_mode() -> void:
	# D3 (`ROAD-68-E`): one preview mode, road and terrain together; no setting or menu remains.
	_expect(not "KEY_ROAD_PREVIEW_MODE" in Settings, "The road preview mode setting is gone")
	var cfg := ConfigFile.new()
	Settings._write_defaults(cfg)
	_expect(not cfg.has_section_key("gameplay", "road_preview_mode"), "Defaults write no road preview mode")
	_expect(not ResourceLoader.exists("res://scripts/ui/gameplay_options.gd"), "The road preview options panel is gone")

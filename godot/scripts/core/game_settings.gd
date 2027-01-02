# SPDX-License-Identifier: GPL-3.0-or-later

## Persistent player-facing settings backed by Godot ConfigFile.
##
## This owns general runtime/UI preferences. Boot-critical mod activation stays
## in ModPackConfig because content-pack loading has a separate lifecycle.
extends RefCounted

const CFG_PATH := "user://settings.cfg"

const SECTION_OPTIONS_WINDOW := "options_window"

const SECTION_GRAPHICS := "graphics"
const SECTION_ACCESSIBILITY := "accessibility"
const SECTION_LAYOUT_PREFIX := "layout/"
## The sound workshop folder (`SOUND-01`), a native path; see scripts/audio/sound.gd.
const SECTION_SOUND := "sound"
const KEY_SOUND_WORKSHOP := "workshop_dir"
const KEY_SIREN := "siren"
## The music player's remembered buttons (`SOUND-03`); see scripts/audio/music.gd.
const KEY_MUSIC_PAUSED := "music_paused"
const KEY_MUSIC_SHUFFLED := "music_shuffled"
## The folders and playlists of the player's own music, native paths in playing order.
const KEY_MUSIC_SOURCES := "music_sources"
## The main menu's download window (`TOOLS-85`); see scripts/ui/pack_window.gd.
const SECTION_PACKS := "packs"
const KEY_DECLINED := "declined"
## Audio bus -> the `sound` key holding its volume in percent (SOUND-01).
const SOUND_VOLUME_KEYS := {
	"Master": "volume_master",
	"UI": "volume_ui",
	"Ambience": "volume_ambience",
	"World": "volume_world",
	"Music": "volume_music",
}
const DEFAULT_SOUND_VOLUME := 100
## Songs are mastered far louder than the game's own sounds.
const DEFAULT_MUSIC_VOLUME := 50

const KEY_ACTIVE_CATEGORY := "active_category"
const KEY_WINDOW_WIDTH := "window_width"
const KEY_WINDOW_HEIGHT := "window_height"
const KEY_WINDOW_X := "window_x"
const KEY_WINDOW_Y := "window_y"
const KEY_FULLSCREEN := "fullscreen"
const KEY_SCREEN := "screen"
const KEY_HDR := "hdr"
const KEY_BUILDING_LOD_QUALITY := "building_lod_quality"
const KEY_VSYNC := "vsync"
const KEY_MAX_FPS := "max_fps"
const KEY_SHOW_FPS := "show_fps"
const KEY_RENDER_SCALE := "render_scale"
const KEY_SHADOW_QUALITY := "shadow_quality"
const KEY_VIEW_DISTANCE := "view_distance"
const KEY_TERRAIN_RELIEF := "terrain_relief"
const KEY_TERRAIN_MEMORY := "terrain_memory"
const KEY_VEGETATION_QUALITY := "vegetation_quality"
## The graphics levels (`RENDER-134`), 0 to 3 for Low to Ultra; what each draws is in graphics_levels.gd.
const KEY_TREES := "trees_level"
const KEY_DETAILS := "details_level"
const KEY_WATER := "water_level"
const KEY_CONTACT_SHADOWS := "contact_shadows"
const KEY_ANTI_ALIASING := "anti_aliasing"
const KEY_UI_SCALE := "ui_scale"
const KEY_HAS_POSITION := "has_position"

const DEFAULT_OPTIONS_CATEGORY := "display"
const DEFAULT_OPTIONS_WINDOW_WIDTH := 820
const DEFAULT_OPTIONS_WINDOW_HEIGHT := 540
const DEFAULT_FULLSCREEN := false
const DEFAULT_HDR := true
const DEFAULT_BUILDING_LOD_QUALITY := 1
const DEFAULT_VSYNC := true
## 0 is unlimited.
const MAX_FPS_CHOICES := [0, 30, 60, 120, 144]
const DEFAULT_MAX_FPS := 0
## The main menu draws next to nothing, so uncapped it spins at hundreds of frames per second.
const MENU_MAX_FPS := 120
const LAUNCH_WINDOW_SCREEN_COVERAGE := 0.9
const DEFAULT_SHOW_FPS := false
## 3D render scale; below 1.0 the frame is rendered smaller and upscaled with FSR 2.
const RENDER_SCALE_CHOICES := [1.0, 0.77, 0.67, 0.5]
const DEFAULT_RENDER_SCALE := 1.0
## The stored shadow quality values keep their first meaning: an old settings file's Low stays
## Low. The Options control lists them by level, SHADOW_QUALITY_CHOICES.
const SHADOW_QUALITY_HIGH := 0
## Plain PCF, two cascades and no cascade blending: the measured low-end shadow levers.
const SHADOW_QUALITY_LOW := 1
## High's soft filter and penumbra over two cascades instead of four, unblended (`RENDER-15`).
const SHADOW_QUALITY_MEDIUM := 2
## High's shadows, farther (graphics_levels.gd).
const SHADOW_QUALITY_ULTRA := 3
## By level, Low to Ultra.
const SHADOW_QUALITY_CHOICES := [SHADOW_QUALITY_LOW, SHADOW_QUALITY_MEDIUM, SHADOW_QUALITY_HIGH, SHADOW_QUALITY_ULTRA]
const DEFAULT_SHADOW_QUALITY := SHADOW_QUALITY_HIGH
const DEFAULT_LEVEL := 2
const DEFAULT_CONTACT_SHADOWS := true
## How edges are smoothed at native render scale: not at all, by a filter over the picture, or by two
## or four samples a pixel. Leaves are cut out of pictures, which samples do not smooth.
enum AntiAliasing { OFF, FXAA, MSAA_2X, MSAA_4X }
const DEFAULT_ANTI_ALIASING := AntiAliasing.FXAA
const VIEW_DISTANCE_FULL := 0
## Caps the camera far plane at REDUCED_VIEW_DISTANCE_M instead of growing it with zoom.
const VIEW_DISTANCE_REDUCED := 1
const DEFAULT_VIEW_DISTANCE := VIEW_DISTANCE_FULL
## VEG-23 prototype switch; no persisted option/UI until visual and GPU acceptance.
const GRASS_ENABLED := true
const REDUCED_VIEW_DISTANCE_M := 3000.0
## Strengths of the ground's relief light (`RENDER-78`, add form): Off, Low, Normal, High.
const TERRAIN_RELIEF_CHOICES := [0.0, 0.5, 1.0, 1.5]
const DEFAULT_TERRAIN_RELIEF := 1.0
## Which installed vegetation pack draws (`VEG-54`), as its vegetation.toml spells the quality.
const VEGETATION_QUALITY_CHOICES := ["high", "standard"]
const DEFAULT_VEGETATION_QUALITY := "high"
## The shader global the relief light reads (terrain_relief_light.gdshaderinc).
const TERRAIN_RELIEF_GLOBAL := "terrain_relief_light"
## Terrain memory (`TERRAIN-41`): a target, in megabytes of 10^6 bytes, for the base terrain the
## streaming core keeps built (heights, land cover, water depth and water meshes); stored as the
## megabytes, or one of the two choices below. Automatic is 512 MB on a discrete graphics adapter
## and 256 MB otherwise, never sized for a large card (the card's memory is not read).
const TERRAIN_MEMORY_AUTOMATIC := 0
## Every patch of the loaded map stays built once filled.
const TERRAIN_MEMORY_WHOLE_MAP := -1
const TERRAIN_MEMORY_CHOICES := [TERRAIN_MEMORY_AUTOMATIC, 256, 512, 1024, TERRAIN_MEMORY_WHOLE_MAP]
const DEFAULT_TERRAIN_MEMORY := TERRAIN_MEMORY_AUTOMATIC
const TERRAIN_MEMORY_DISCRETE_MB := 512
const TERRAIN_MEMORY_OTHER_MB := 256
const DEFAULT_UI_SCALE := 1.0
const MIN_UI_SCALE := 0.8
const MAX_UI_SCALE := 2.0
const UI_SCALE_STEP := 0.05

# Whether apply_screen() is at work.
static var _moving_screen := false
static var _menu_frame_cap := false
## A session override of the relief light from the debug console or METRUM_TERRAIN_RELIEF
## (any strength and form, never saved); null leaves the stored setting in charge.
static var terrain_relief_override: Variant = null

## What a benchmark draws instead of the stored graphics choices, by key.
static var graphics_overrides := {}
# The levels as last read, by key; empty after a save. Renderers ask for them many times a frame.
static var _levels := {}

# The interface scale as last read, NAN after a save: panels and signs ask for it many times a frame,
# and each ask read the settings file (`RENDER-135`). Every writer goes through save_config.
static var _ui_scale := NAN

static func load_config() -> ConfigFile:
	var cfg := ConfigFile.new()
	if not FileAccess.file_exists(CFG_PATH):
		_write_defaults(cfg)
		return cfg
	var err := cfg.load(CFG_PATH)
	if err != OK:
		push_warning("Could not read settings config '%s' (error %d)." % [CFG_PATH, err])
		_write_defaults(cfg)
	return cfg

static func save_config(cfg: ConfigFile) -> Error:
	_ui_scale = NAN
	_levels.clear()
	var err := cfg.save(CFG_PATH)
	if err != OK:
		push_warning("Could not save settings config '%s' (error %d)." % [CFG_PATH, err])
	return err

static func seed_default_config_if_missing() -> void:
	if FileAccess.file_exists(CFG_PATH):
		return
	var cfg := ConfigFile.new()
	_write_defaults(cfg)
	save_config(cfg)

static func get_value(section: String, key: String, default_value: Variant) -> Variant:
	var cfg := load_config()
	return cfg.get_value(section, key, default_value)

static func set_value(section: String, key: String, value: Variant) -> Error:
	var cfg := load_config()
	cfg.set_value(section, key, value)
	return save_config(cfg)

static func get_fullscreen_enabled() -> bool:
	return bool(_graphics_value(KEY_FULLSCREEN, DEFAULT_FULLSCREEN))

static func save_fullscreen_enabled(enabled: bool) -> Error:
	return set_value(SECTION_GRAPHICS, KEY_FULLSCREEN, enabled)

## The screen the game opens on; the main one when the saved one is not connected.
static func get_screen() -> int:
	var primary := DisplayServer.get_primary_screen()
	var screen := int(_graphics_value(KEY_SCREEN, primary))
	return screen if screen >= 0 and screen < DisplayServer.get_screen_count() else primary

## Whether to draw brighter than white on a screen that can; one that cannot draws as before.
## METRUM_HDR=0 turns it off for a tool whose pictures must match other screens.
static func get_hdr() -> bool:
	return has_hdr() and OS.get_environment("METRUM_HDR") != "0" and bool(_graphics_value(KEY_HDR, DEFAULT_HDR))

## Only macOS is tried so far.
static func has_hdr() -> bool:
	return OS.get_name() == "macOS" and DisplayServer.has_feature(DisplayServer.FEATURE_HDR_OUTPUT) \
		and not _is_benchmark_run()

static func get_building_lod_quality() -> int:
	var value := int(_graphics_value(KEY_BUILDING_LOD_QUALITY, DEFAULT_BUILDING_LOD_QUALITY))
	return value if value >= 0 and value <= 2 else DEFAULT_BUILDING_LOD_QUALITY

static func get_vsync_enabled() -> bool:
	return bool(_graphics_value(KEY_VSYNC, DEFAULT_VSYNC))

static func get_max_fps() -> int:
	var value := int(_graphics_value(KEY_MAX_FPS, DEFAULT_MAX_FPS))
	return value if value in MAX_FPS_CHOICES else DEFAULT_MAX_FPS

static func get_show_fps() -> bool:
	return bool(_graphics_value(KEY_SHOW_FPS, DEFAULT_SHOW_FPS))

static func get_render_scale() -> float:
	var value := float(_graphics_value(KEY_RENDER_SCALE, DEFAULT_RENDER_SCALE))
	for choice in RENDER_SCALE_CHOICES:
		if is_equal_approx(value, choice):
			return choice
	return DEFAULT_RENDER_SCALE

## The stored shadow quality. O(1) after the first read.
static func get_shadow_quality() -> int:
	if graphics_overrides.has(KEY_SHADOW_QUALITY):
		return graphics_overrides[KEY_SHADOW_QUALITY]
	if not _levels.has(KEY_SHADOW_QUALITY):
		var value := int(_graphics_value(KEY_SHADOW_QUALITY, DEFAULT_SHADOW_QUALITY))
		_levels[KEY_SHADOW_QUALITY] = value if value in SHADOW_QUALITY_CHOICES else DEFAULT_SHADOW_QUALITY
	return _levels[KEY_SHADOW_QUALITY]

## The level (0 to 3) stored under KEY_TREES, KEY_DETAILS or KEY_WATER. O(1) after the first read.
static func get_level(key: String) -> int:
	if graphics_overrides.has(key):
		return graphics_overrides[key]
	if not _levels.has(key):
		var value := int(_graphics_value(key, DEFAULT_LEVEL))
		_levels[key] = value if value >= 0 and value <= 3 else DEFAULT_LEVEL
	return _levels[key]

static func get_contact_shadows() -> bool:
	return bool(_graphics_value(KEY_CONTACT_SHADOWS, DEFAULT_CONTACT_SHADOWS))

static func get_anti_aliasing() -> int:
	var value := int(_graphics_value(KEY_ANTI_ALIASING, DEFAULT_ANTI_ALIASING))
	return value if value in AntiAliasing.values() else DEFAULT_ANTI_ALIASING

## The samples a pixel the 3D view draws with: none below native scale, whose upscaler smooths edges itself.
static func get_samples() -> Viewport.MSAA:
	if get_render_scale() < 1.0:
		return Viewport.MSAA_DISABLED
	match get_anti_aliasing():
		AntiAliasing.MSAA_2X:
			return Viewport.MSAA_2X
		AntiAliasing.MSAA_4X:
			return Viewport.MSAA_4X
	return Viewport.MSAA_DISABLED

static func get_view_distance() -> int:
	var value := int(_graphics_value(KEY_VIEW_DISTANCE, DEFAULT_VIEW_DISTANCE))
	return value if value in [VIEW_DISTANCE_FULL, VIEW_DISTANCE_REDUCED] else DEFAULT_VIEW_DISTANCE

static func get_vegetation_quality() -> String:
	var value := str(_graphics_value(KEY_VEGETATION_QUALITY, DEFAULT_VEGETATION_QUALITY))
	return value if value in VEGETATION_QUALITY_CHOICES else DEFAULT_VEGETATION_QUALITY

static func get_terrain_relief() -> float:
	var value := float(_graphics_value(KEY_TERRAIN_RELIEF, DEFAULT_TERRAIN_RELIEF))
	return value if value in TERRAIN_RELIEF_CHOICES else DEFAULT_TERRAIN_RELIEF

## The relief light's global as it should be: the console's session override when one is set,
## else the stored setting in the add form (y = 0).
static func terrain_relief_global() -> Vector2:
	return terrain_relief_override if terrain_relief_override != null else Vector2(get_terrain_relief(), 0.0)

## Writes `terrain_relief_global()` to the shader global: one write, every ground material follows.
static func apply_terrain_relief() -> void:
	RenderingServer.global_shader_parameter_set(TERRAIN_RELIEF_GLOBAL, terrain_relief_global())
## The stored Terrain memory choice, one of TERRAIN_MEMORY_CHOICES.
static func get_terrain_memory() -> int:
	var value := int(_graphics_value(KEY_TERRAIN_MEMORY, DEFAULT_TERRAIN_MEMORY))
	return value if value in TERRAIN_MEMORY_CHOICES else DEFAULT_TERRAIN_MEMORY

## The base terrain's memory budget the stream node takes (`set_terrain_budget_mb`): the chosen
## megabytes, Automatic resolved, 0 for Whole map (every patch fits).
static func get_terrain_memory_budget_mb() -> float:
	match get_terrain_memory():
		TERRAIN_MEMORY_AUTOMATIC:
			return float(automatic_terrain_memory_mb())
		TERRAIN_MEMORY_WHOLE_MAP:
			return 0.0
	return float(get_terrain_memory())

## Automatic's value: TERRAIN_MEMORY_DISCRETE_MB when the renderer reports a discrete adapter,
## TERRAIN_MEMORY_OTHER_MB otherwise. `RenderingServer.get_video_adapter_type()` answers from the
## rendering device under Forward+ and Mobile; the Compatibility renderer and the headless display
## have none and answer DEVICE_TYPE_OTHER, so they get the smaller value.
static func automatic_terrain_memory_mb() -> int:
	if RenderingServer.get_video_adapter_type() == RenderingDevice.DEVICE_TYPE_DISCRETE_GPU:
		return TERRAIN_MEMORY_DISCRETE_MB
	return TERRAIN_MEMORY_OTHER_MB

# Benchmarks measure the authored frame, so the player's render settings do not reach them.
static func _graphics_value(key: String, default_value: Variant) -> Variant:
	if graphics_overrides.has(key):
		return graphics_overrides[key]
	if _is_benchmark_run():
		return default_value
	return get_value(SECTION_GRAPHICS, key, default_value)

static func _is_benchmark_run() -> bool:
	var args := OS.get_cmdline_user_args()
	return "--gameplay-road-benchmark" in args or "--benchmark" in args

## Applies the player's frame rate cap, held to MENU_MAX_FPS or lower while the main menu is up.
static func apply_max_fps() -> void:
	var cap := get_max_fps()
	if _menu_frame_cap:
		cap = MENU_MAX_FPS if cap == 0 else mini(cap, MENU_MAX_FPS)
	Engine.max_fps = cap

## The main menu sets this while it is in the tree.
static func set_menu_frame_cap(enabled: bool) -> void:
	_menu_frame_cap = enabled
	apply_max_fps()

static func apply_display_settings() -> void:
	if not _moving_screen:
		if not _can_move_screens() or DisplayServer.window_get_current_screen() == get_screen():
			apply_fullscreen_enabled(get_fullscreen_enabled())
		else:
			apply_screen()
	apply_frame_settings()
	var root := (Engine.get_main_loop() as SceneTree).root
	apply_display_scale()
	if not root.dpi_changed.is_connected(apply_display_scale):
		root.dpi_changed.connect(apply_display_scale)

## Sizes a windowed launch for the screen's backing scale. The project's window size is in
## pixels, which on a Retina screen is a quarter of the area it was laid out for. The window
## keeps the project's aspect, grows by the backing scale and is held to 90% of the usable
## screen, centred. Call once at launch: a size the player picks afterwards stays theirs.
## Under Wayland the window keeps the size Godot opened it at (the project's size times the
## window's scale) and the compositor places it: Wayland reports no window position or screen,
## so screen 0, often another monitor, would size it (`RENDER-62`).
static func fit_launch_window() -> void:
	# Benchmarks render at the project's fixed size so their frames stay comparable.
	if _is_benchmark_run() or DisplayServer.window_get_mode() != DisplayServer.WINDOW_MODE_WINDOWED:
		return
	if _is_wayland():
		return
	var screen := DisplayServer.window_get_current_screen()
	var usable := DisplayServer.screen_get_usable_rect(screen)
	if usable.size.x <= 0 or usable.size.y <= 0:
		return
	var wanted := Vector2(
		ProjectSettings.get_setting("display/window/size/viewport_width"),
		ProjectSettings.get_setting("display/window/size/viewport_height")
	) * pixel_scale(screen)
	var fit := minf(1.0, LAUNCH_WINDOW_SCREEN_COVERAGE * minf(usable.size.x / wanted.x, usable.size.y / wanted.y))
	var size := Vector2i((wanted * fit).round())
	DisplayServer.window_set_size(size)
	DisplayServer.window_set_position(usable.position + (usable.size - size) / 2)

## Pixels of `screen` for each point of the system's own interface. macOS counts every screen, and
## the windows on it, in the pixels of the finest one connected: beside a Retina screen a 1080p
## monitor measures 3840 x 2160, though its own scale is 1.
static func pixel_scale(screen: int) -> float:
	return maxf(1.0, DisplayServer.screen_get_max_scale() if OS.get_name() == "macOS"
		else DisplayServer.screen_get_scale(screen))

## Scales all 2D content by the main window's `pixel_scale` (2 on a Mac with a Retina screen,
## 1 elsewhere), so 100% UI scale is the size the OS draws its own interface. The 3D view keeps
## rendering at the window's full pixel size. Follows the window onto screens with a different
## scale. Benchmark runs keep 1, so the HUD covers the same share of the frame on every machine.
## Under Wayland the scale stays 1, the UI's size under X11, where Linux reports no scale: the
## desktop's own scale (125 % or 200 %, say) is not followed (`RENDER-62`, the user's choice
## pending).
static func apply_display_scale() -> void:
	var root := (Engine.get_main_loop() as SceneTree).root
	root.content_scale_factor = 1.0 if _is_benchmark_run() or _is_wayland() else pixel_scale(
		DisplayServer.SCREEN_OF_MAIN_WINDOW)

static func _is_wayland() -> bool:
	return DisplayServer.get_name() == "Wayland"

## Applies vsync, the frame rate cap and the 3D render scale. Shadow quality and view distance
## belong to the world scene and are applied by its owners on the `graphics_settings` group.
static func apply_frame_settings() -> void:
	DisplayServer.window_set_vsync_mode(
		DisplayServer.VSYNC_ENABLED if get_vsync_enabled() else DisplayServer.VSYNC_DISABLED)
	apply_max_fps()
	apply_view_settings()

## The 3D view's render scale and anti-aliasing.
static func apply_view_settings() -> void:
	var root := (Engine.get_main_loop() as SceneTree).root
	var render_scale := get_render_scale()
	# The project's setting too: Godot prepares a new mesh's pipelines for that sample count.
	var samples := get_samples()
	ProjectSettings.set_setting("rendering/anti_aliasing/quality/msaa_3d", samples)
	root.msaa_3d = samples
	if is_equal_approx(render_scale, 1.0):
		root.scaling_3d_mode = Viewport.SCALING_3D_MODE_BILINEAR
		root.scaling_3d_scale = 1.0
		root.screen_space_aa = Viewport.SCREEN_SPACE_AA_DISABLED if get_anti_aliasing() == AntiAliasing.OFF \
			else Viewport.SCREEN_SPACE_AA_FXAA
	else:
		root.scaling_3d_mode = temporal_upscaler()
		root.scaling_3d_scale = render_scale
		# The upscaler resolves its own edges from temporal samples. Blurring its output again with a
		# post-process filter costs a pass and softens what the upscaler just reconstructed.
		root.screen_space_aa = Viewport.SCREEN_SPACE_AA_DISABLED

## The upscaler for a render scale below native: Apple's MetalFX where the GPU has it, else FSR 2.
## At half scale on an M2 Pro MetalFX costs 0.8 ms less, draws no bright outlines around foliage and
## leaves no dither noise behind a moving camera.
static func temporal_upscaler() -> Viewport.Scaling3DMode:
	var device := RenderingServer.get_rendering_device()
	if device != null and device.has_feature(RenderingDevice.SUPPORTS_METALFX_TEMPORAL):
		return Viewport.SCALING_3D_MODE_METALFX_TEMPORAL
	return Viewport.SCALING_3D_MODE_FSR2

## Whether `viewport` draws motion vectors (TAA or a temporal upscaler). They keep a buffer's previous
## upload, so instance buffers then give reused slots fresh storage.
static func draws_motion_vectors(viewport: Viewport) -> bool:
	return viewport.use_taa or viewport.scaling_3d_mode in [
		Viewport.SCALING_3D_MODE_FSR2, Viewport.SCALING_3D_MODE_METALFX_TEMPORAL]

## The screen the window is on, or is on its way to.
static func current_screen() -> int:
	return get_screen() if _moving_screen else DisplayServer.window_get_current_screen()

## Whether the window is fullscreen, or will be once it reaches its screen.
static func current_fullscreen() -> bool:
	return get_fullscreen_enabled() if _moving_screen else is_window_fullscreen()

## Moves the window to the saved screen and gives it the saved fullscreen state there. macOS keeps a
## fullscreen window on its own screen and ignores a request made while it animates one, so each
## step waits until the window rests, and the result is checked. Wayland places windows itself.
static func apply_screen() -> void:
	if _moving_screen or not _can_move_screens():
		return
	_moving_screen = true
	for attempt in 3:
		var screen := get_screen()
		if DisplayServer.window_get_current_screen() == screen and is_window_fullscreen() == get_fullscreen_enabled() \
				and _fills_screen_as_told():
			break
		if is_window_fullscreen():
			DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_WINDOWED)
			await _window_rests()
			if is_window_fullscreen():
				continue
		if DisplayServer.window_get_current_screen() != screen:
			DisplayServer.window_set_current_screen(screen)
			fit_launch_window()
			await _window_rests()
		apply_fullscreen_enabled(get_fullscreen_enabled())
		await _window_rests()
	_moving_screen = false
	if DisplayServer.window_get_current_screen() != get_screen():
		push_warning("The window did not move to display %d." % (get_screen() + 1))

static func _can_move_screens() -> bool:
	return DisplayServer.get_screen_count() > 1 and not _is_benchmark_run() and not _is_wayland()

# Whether a window that says it is fullscreen really covers its screen (bar a notch).
static func _fills_screen_as_told() -> bool:
	return not is_window_fullscreen() or DisplayServer.window_get_size().y \
		>= DisplayServer.screen_get_size(DisplayServer.window_get_current_screen()).y * 0.9

# Returns once the window has kept its place, size and mode for half a second, at least a second
# after the request; after six seconds in any case.
static func _window_rests() -> void:
	var tree := Engine.get_main_loop() as SceneTree
	var begun := Time.get_ticks_msec()
	var still_since := begun
	var last := []
	while Time.get_ticks_msec() - begun < 6000:
		await tree.process_frame
		var now := [DisplayServer.window_get_mode(), DisplayServer.window_get_position(), DisplayServer.window_get_size()]
		if now != last:
			last = now
			still_since = Time.get_ticks_msec()
		if Time.get_ticks_msec() - begun > 1000 and Time.get_ticks_msec() - still_since > 500:
			return

static func apply_fullscreen_enabled(enabled: bool) -> void:
	if enabled != is_window_fullscreen():
		DisplayServer.window_set_mode(
			DisplayServer.WINDOW_MODE_FULLSCREEN if enabled else DisplayServer.WINDOW_MODE_WINDOWED)

## Whether the window is fullscreen now, however it got there: the setting, the macOS green
## button or Ctrl+Cmd+F all leave it in one of the two fullscreen modes.
static func is_window_fullscreen() -> bool:
	return DisplayServer.window_get_mode() in [
		DisplayServer.WINDOW_MODE_FULLSCREEN, DisplayServer.WINDOW_MODE_EXCLUSIVE_FULLSCREEN]

static func get_ui_scale() -> float:
	if is_nan(_ui_scale):
		_ui_scale = normalized_ui_scale(float(get_value(
			SECTION_ACCESSIBILITY,
			KEY_UI_SCALE,
			DEFAULT_UI_SCALE
		)))
	return _ui_scale

static func save_ui_scale(ui_scale: float) -> Error:
	return set_value(SECTION_ACCESSIBILITY, KEY_UI_SCALE, normalized_ui_scale(ui_scale))

static func normalized_ui_scale(ui_scale: float) -> float:
	if not is_finite(ui_scale):
		return DEFAULT_UI_SCALE
	var clamped := clampf(ui_scale, MIN_UI_SCALE, MAX_UI_SCALE)
	return snappedf(clamped, UI_SCALE_STEP)

## A bus's saved volume in percent, 0 to 100.
static func get_sound_volume(bus: String) -> int:
	return clampi(int(get_value(SECTION_SOUND, SOUND_VOLUME_KEYS[bus], default_sound_volume(bus))), 0, 100)

static func default_sound_volume(bus: String) -> int:
	return DEFAULT_MUSIC_VOLUME if bus == "Music" else DEFAULT_SOUND_VOLUME

## The listed packs the player declined to download, pack id to version (`TOOLS-85`).
static func get_declined_packs() -> Dictionary:
	var saved: Variant = get_value(SECTION_PACKS, KEY_DECLINED, {})
	return saved if saved is Dictionary else {}

static func save_declined_packs(declined: Dictionary) -> Error:
	return set_value(SECTION_PACKS, KEY_DECLINED, declined)

static func get_music_paused() -> bool:
	return bool(get_value(SECTION_SOUND, KEY_MUSIC_PAUSED, false))

static func save_music_paused(paused: bool) -> Error:
	return set_value(SECTION_SOUND, KEY_MUSIC_PAUSED, paused)

static func get_music_shuffled() -> bool:
	return bool(get_value(SECTION_SOUND, KEY_MUSIC_SHUFFLED, false))

static func save_music_shuffled(shuffled: bool) -> Error:
	return set_value(SECTION_SOUND, KEY_MUSIC_SHUFFLED, shuffled)

static func get_music_sources() -> PackedStringArray:
	var saved: Variant = get_value(SECTION_SOUND, KEY_MUSIC_SOURCES, PackedStringArray())
	return saved if saved is PackedStringArray else PackedStringArray()

static func save_music_sources(paths: PackedStringArray) -> Error:
	return set_value(SECTION_SOUND, KEY_MUSIC_SOURCES, paths)

static func save_sound_volume(bus: String, percent: int) -> Error:
	return set_value(SECTION_SOUND, SOUND_VOLUME_KEYS[bus], clampi(percent, 0, 100))

## Sets the bus `bus` to `percent` of full level; the square curve makes the slider's halfway
## point sound about half as loud. 0 mutes it.
static func apply_sound_volume(bus: String, percent: int) -> void:
	var index := AudioServer.get_bus_index(bus)
	if index < 0:
		return
	var amount := clampf(percent / 100.0, 0.0, 1.0)
	AudioServer.set_bus_mute(index, amount <= 0.0)
	AudioServer.set_bus_volume_db(index, linear_to_db(amount * amount) if amount > 0.0 else -80.0)

static func apply_sound_volumes() -> void:
	for bus: String in SOUND_VOLUME_KEYS:
		apply_sound_volume(bus, get_sound_volume(bus))

static func load_options_window_state() -> Dictionary:
	var cfg := load_config()
	var state := {
		"active_category": str(cfg.get_value(
			SECTION_OPTIONS_WINDOW,
			KEY_ACTIVE_CATEGORY,
			DEFAULT_OPTIONS_CATEGORY
		)),
		"size": Vector2i(
			int(cfg.get_value(
				SECTION_OPTIONS_WINDOW,
				KEY_WINDOW_WIDTH,
				DEFAULT_OPTIONS_WINDOW_WIDTH
			)),
			int(cfg.get_value(
				SECTION_OPTIONS_WINDOW,
				KEY_WINDOW_HEIGHT,
				DEFAULT_OPTIONS_WINDOW_HEIGHT
			))
		),
		"has_position": (
			cfg.has_section_key(SECTION_OPTIONS_WINDOW, KEY_WINDOW_X)
			and cfg.has_section_key(SECTION_OPTIONS_WINDOW, KEY_WINDOW_Y)
		),
		"position": Vector2i(
			int(cfg.get_value(SECTION_OPTIONS_WINDOW, KEY_WINDOW_X, 0)),
			int(cfg.get_value(SECTION_OPTIONS_WINDOW, KEY_WINDOW_Y, 0))
		),
	}
	return state

## Remembers the Options tab ("display" or "mods") for the next opening.
static func save_options_category(category: String) -> Error:
	var cfg := load_config()
	cfg.set_value(SECTION_OPTIONS_WINDOW, KEY_ACTIVE_CATEGORY, category)
	return save_config(cfg)

static func load_window_layout(layout_id: String) -> Dictionary:
	var cfg := load_config()
	var section := _layout_section(layout_id)
	var has_size := (
		cfg.has_section_key(section, KEY_WINDOW_WIDTH)
		and cfg.has_section_key(section, KEY_WINDOW_HEIGHT)
	)
	var has_position := (
		bool(cfg.get_value(section, KEY_HAS_POSITION, false))
		and cfg.has_section_key(section, KEY_WINDOW_X)
		and cfg.has_section_key(section, KEY_WINDOW_Y)
	)
	return {
		"has_size": has_size,
		"size": Vector2i(
			int(cfg.get_value(section, KEY_WINDOW_WIDTH, 0)),
			int(cfg.get_value(section, KEY_WINDOW_HEIGHT, 0))
		),
		"has_position": has_position,
		"position": Vector2i(
			int(cfg.get_value(section, KEY_WINDOW_X, 0)),
			int(cfg.get_value(section, KEY_WINDOW_Y, 0))
		),
	}

static func save_window_layout(
	layout_id: String,
	window_size: Vector2i,
	window_position: Vector2i,
	persist_position: bool
) -> Error:
	var cfg := load_config()
	var section := _layout_section(layout_id)
	cfg.set_value(section, KEY_WINDOW_WIDTH, window_size.x)
	cfg.set_value(section, KEY_WINDOW_HEIGHT, window_size.y)
	cfg.set_value(section, KEY_HAS_POSITION, persist_position)
	if persist_position:
		cfg.set_value(section, KEY_WINDOW_X, window_position.x)
		cfg.set_value(section, KEY_WINDOW_Y, window_position.y)
	return save_config(cfg)

static func get_layout_int(layout_id: String, key: String, default_value: int) -> int:
	var cfg := load_config()
	return int(cfg.get_value(_layout_section(layout_id), key, default_value))

static func save_layout_values(layout_id: String, values: Dictionary) -> Error:
	var cfg := load_config()
	var section := _layout_section(layout_id)
	for key_variant in values.keys():
		cfg.set_value(section, str(key_variant), values[key_variant])
	return save_config(cfg)

static func _write_defaults(cfg: ConfigFile) -> void:
	# A failed ConfigFile load can retain values parsed before the error.
	cfg.clear()
	cfg.set_value(SECTION_OPTIONS_WINDOW, KEY_ACTIVE_CATEGORY, DEFAULT_OPTIONS_CATEGORY)
	cfg.set_value(SECTION_OPTIONS_WINDOW, KEY_WINDOW_WIDTH, DEFAULT_OPTIONS_WINDOW_WIDTH)
	cfg.set_value(SECTION_OPTIONS_WINDOW, KEY_WINDOW_HEIGHT, DEFAULT_OPTIONS_WINDOW_HEIGHT)
	cfg.set_value(SECTION_GRAPHICS, KEY_FULLSCREEN, DEFAULT_FULLSCREEN)
	cfg.set_value(SECTION_GRAPHICS, KEY_BUILDING_LOD_QUALITY, DEFAULT_BUILDING_LOD_QUALITY)
	cfg.set_value(SECTION_GRAPHICS, KEY_HDR, DEFAULT_HDR)
	cfg.set_value(SECTION_GRAPHICS, KEY_VSYNC, DEFAULT_VSYNC)
	cfg.set_value(SECTION_GRAPHICS, KEY_MAX_FPS, DEFAULT_MAX_FPS)
	cfg.set_value(SECTION_GRAPHICS, KEY_SHOW_FPS, DEFAULT_SHOW_FPS)
	cfg.set_value(SECTION_GRAPHICS, KEY_RENDER_SCALE, DEFAULT_RENDER_SCALE)
	cfg.set_value(SECTION_GRAPHICS, KEY_SHADOW_QUALITY, DEFAULT_SHADOW_QUALITY)
	cfg.set_value(SECTION_GRAPHICS, KEY_VIEW_DISTANCE, DEFAULT_VIEW_DISTANCE)
	cfg.set_value(SECTION_GRAPHICS, KEY_TERRAIN_RELIEF, DEFAULT_TERRAIN_RELIEF)
	cfg.set_value(SECTION_GRAPHICS, KEY_TERRAIN_MEMORY, DEFAULT_TERRAIN_MEMORY)
	cfg.set_value(SECTION_ACCESSIBILITY, KEY_UI_SCALE, DEFAULT_UI_SCALE)

static func _layout_section(layout_id: String) -> String:
	return SECTION_LAYOUT_PREFIX + layout_id

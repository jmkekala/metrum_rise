# SPDX-License-Identifier: GPL-3.0-or-later

## Deterministic scene lighting shared by gameplay and editor scenes.
##
## The node configures the existing WorldEnvironment and DirectionalLight3D at scene startup,
## then drives the day/night cycle every frame from the simulation clock. The palette itself
## lives in [code]day_cycle.gd[/code]; this node owns only the wiring, the shadow policy and
## the distance-fade ramp.
##
## Terrain, water and site ground read the sun through shader globals rather than through
## per-material parameters, so one write per frame relights every patch in the world instead
## of one write per patch per frame.
extends Node
class_name SceneLighting

# Share of its colour the clear day sky loses in a lake's mirror, and the sun elevations over which
# that comes in: dawn and dusk keep theirs.
const WATER_DAY_SKY_GREY := 0.65
const WATER_SKY_GREY_DEG := Vector2(4.0, 16.0)
# Share of the sunset correction under a low sun, whose palette dims the sky 2.6 times while the tone
# curve still draws it bright: it keeps a lake's mirror at its midday strength instead of near black.
const WATER_LOW_SUN_SHARE := 0.85
# HDR output (`GameSettings.get_hdr`). ACES ends at the screen's white, so an HDR screen takes AgX,
# whose curve ends at the screen's own peak. Contrast and exposure are fitted to give the ACES
# picture below white, within 3 % of the display value on a street at noon, at a low sun and at
# night, for peaks of 2 to 16 times white; the exposure gain goes from the low sun's to noon's.
const HDR_CONTRAST := 1.4
const HDR_EXPOSURE := Vector2(1.2, 1.35)
const HDR_EXPOSURE_DEG := Vector2(5.0, 25.0)
# The sun's disk and the lamp lenses barely pass white in the normal picture.
const HDR_SOURCES := 5.0
# ACES pales the noon sky to a light blue at white; AgX would draw all of it at three times white. The
# light and the colour the drawn sky keeps by day, over HDR_EXPOSURE_DEG; reflections keep theirs.
const HDR_DAY_SKY := Vector2(0.65, 0.35)
# The scene brightness the clouds level off at, a little above white on the screen
# (weather_cloud_composite.glsl).
const HDR_CLOUDS := 0.95
# The light a cloud before the sun gives round it, where the disk alone would show through as a dot.
const HDR_CLOUD_SUN := 8.0
const DayCycleConfig := preload("res://scripts/core/day_cycle.gd")
const GameSettings := preload("res://scripts/core/game_settings.gd")
const GraphicsLevels := preload("res://scripts/core/graphics_levels.gd")
const SunShadowGrid := preload("res://scripts/core/sun_shadow_grid.gd")
const SKY_CLOUD_SHADER := preload("res://scripts/shaders/sky_cloud_cover.gdshader")
const NightSkyBake := preload("res://scripts/renderers/night_sky_bake.gd")
const WaterReflection := preload("res://scripts/renderers/water_reflection.gd")
const WeatherGustMap := preload("res://scripts/renderers/weather_gust_map.gd")
const WeatherCloudShape := preload("res://scripts/renderers/weather_cloud_shape.gd")
const ContactShadowEffect := preload("res://scripts/renderers/contact_shadow_effect.gd")
const WeatherCloudEffect := preload("res://scripts/renderers/weather_cloud_effect.gd")
const RainFall := preload("res://scripts/renderers/rain_fall.gd")
const WeatherMistEffect := preload("res://scripts/renderers/weather_mist_effect.gd")
# Weather for scenes with no simulation, such as the asset editor: settled fair cumulus, still.
const FALLBACK_WEATHER_CLOUDS := Vector4(0.0, 0.0, 0.47, 1.05)
# Fair weather's authored wind direction (weather.rs), for scenes with no simulation.
const FALLBACK_WIND_DIRECTION := Vector2(0.936329, 0.351123)
# Height a cloud's mass casts its shadow from, the base plus a fifth of the thickness, and the
# lowest sun that casts one; both must match weather_clouds.gdshaderinc.
const CLOUD_SHADOW_CAST_M := 1500.0 + 1400.0 * 0.2
const CLOUD_SHADOW_MIN_SUN_Y := 0.005
# The baked shadow window: 1024 texels of 24 m cover the 9 km of visible ground on every side,
# finer than the narrowest penumbra (about 70 m).
const CLOUD_SHADOW_TEXEL_M := 24.0
# Morning mist: extinction per metre at the water's surface over open water (about 190 m of
# visibility inside it), and the height over which it thins by e, so it hugs the water.
const MIST_EXTINCTION_PER_M := 0.016
const MIST_SCALE_HEIGHT_M := 14.0
# In-game hours: mist gathers from the first to the second, holds to the third and burns off by
# the fourth. An authored envelope, not a meteorological model.
const MIST_HOURS := [2.0, 5.0, 7.0, 10.0]
# Must match WIND_PERIOD_S in rust/sim/src/simulation/core/weather.rs and weather_wind.gdshaderinc.
const WIND_PERIOD_S := 16384.0

const SKY_SUN_CURVE := 0.12
# Writing a sky material parameter marks the sky dirty, and a dirty sky regenerates its radiance
# cubemap. Rewriting it with identical values every frame therefore pays for a regeneration that
# changes nothing, and a paused game pays it forever. The gate is a thirtieth of the sun disk's
# own diameter, so the disk cannot be seen to step.
const SKY_UPDATE_MIN_DEG := 0.02
# Smallest change of cloud coverage that refreshes the sky's radiance cubemap.
const SKY_UPDATE_MIN_COVERAGE := 0.02
const FAR_FADE_END_GUARD_PATCHES := 0.50
# Aerial perspective and the far cull curtain are one depth ramp. The haze starts a few
# hundred metres out and reaches full sky colour exactly at the cull boundary, so distance
# reads as distance instead of the whole world sharing one saturation.
# The ramp is proportional to the far plane because CameraNode derives that from zoom.
# A fixed metric start would haze most of the view when zoomed in, where the far plane is
# only about 1.3 km. The curve keeps the near two thirds of the ramp faint, so it reads as
# atmosphere, and still closes to full sky colour at the cull boundary.
const AERIAL_HAZE_BEGIN_RATIO := 0.32
const FAR_FADE_CURVE := 2.60
## The same haze in a downpour: it begins at the eye and thickens sooner.
const RAIN_FADE_CURVE := 0.42
## Seconds of rain that soak the ground, and those a soaked ground takes to dry.
const SOAK_S := 30.0
const DRY_S := 240.0
const CLEARING_S := 180.0
const BOW_FADE_S := 20.0
## Rain from which the ground ends up wholly wet.
const SOAKING_RAIN := 0.35
# The sun subtends about 0.53 degrees. 1.15 doubled the penumbra, which read as noise on
# small casters such as tree crowns rather than as softness. The full moon subtends the same
# angle, so the cycle never has a reason to change this and the GPU probe keeps it as a lever.
const SUN_ANGULAR_DISTANCE_DEG := 0.55
# SSIL carries window light spill (RENDER-10). It fades in over these sun elevations, as the sun's
# shadows end. The first windows light at 8 degrees, but until the sun is down daylight drowns their
# spill, and SSIL took 3-6 ms of the slowest frames of the day (RENDER-121).
const WINDOW_SPILL_DEG := Vector2(-2.0, 0.0)
const SHADOW_MAX_DISTANCE_M := 420.0
const SHADOW_SPLIT_1 := 0.10
const SHADOW_SPLIT_2 := 0.28
const SHADOW_SPLIT_3 := 0.58
const SHADOW_FADE_START := 0.78
const SHADOW_BIAS := 0.060
const SHADOW_NORMAL_BIAS := 1.25
# Multiplies the penumbra the sun's angular size gives. One is the real sun. 1.80 nearly doubled
# it, and with the low soft-shadow filter a trunk's shadow broke into dots and stopped short of
# its root. One, with the high filter in project.godot, keeps it whole from the root.
const SHADOW_BLUR := 1.0
# Under a sun lower than this nearly everything lies in some shadow, and the variable penumbra, free
# at noon, took 3-5 ms. An even blur of this many texels looks much the same there (RENDER-121).
const LOW_SUN_DEG := 12.0
const LOW_SUN_SHADOW_BLUR := 4.0
# The haze in a low sun: the sun's height at which it is whole, begins to thin and is gone, the camera's
# height over the ground at which it thins and is gone, its density, and how strongly the sun lights it.
const HAZE_DEG := Vector3(2.0, 6.0, 14.0)
const HAZE_HEIGHT_M := Vector2(30.0, 120.0)
const HAZE_DENSITY := 0.0006
const HAZE_SUN := 3.0
# Moonlight fainter than this, and the last of the sun (RENDER-121), casts no shadow, and brighter moonlight casts one without the
# variable penumbra. In a road cut under the midsummer night's moon (energy 0.027 of a full 0.26)
# the shadows cost 10.3 ms of a 34.6 ms frame and dropping them moved 0.13 % of the pixels by more
# than 8/255; the low moon shades nearly every pixel, so the penumbra filter alone was 6.7 ms.
const SHADOW_MIN_ENERGY := 0.05
const GROUND_SHADOW_AMBIENT := 0.50
const GROUND_SHADOW_SUN_STRENGTH := 0.50
const GROUND_SHADOW_MIN_VISIBILITY := 0.02
# Share of the sky light that still reaches a forest floor under closed crowns. The terrain
# takes the rest away in proportion to the sky the published crown coverage hides, so the
# floor of a stand in shade no longer keeps the sky of open ground in the shade of a house.
# Only the terrain takes this term: trunks and understory keep the full sky, and a floor
# darker than the trunks standing on it reads as burnt ground. The share is therefore set
# where the shaded floor of a 625 stems/ha pine stand renders just above its shaded trunks, at
# 57 against 52 in 8-bit luminance, where 0.20 put it at 40 and the old floor sat at 88.
const CANOPY_FLOOR_SKY_TRANSMISSION := 0.40
# Share of the sun the crowns of a closed stand pass to its floor, which the floor shade past
# the cascades keeps. An authored crown is open, so its cascade shadow is dappled and not solid.
# GROUND_SHADOW_MIN_VISIBILITY treated every crown as opaque and drew the far floor at half the
# light the cascades leave it, which was a dark step in the floor of every stand at the cascade
# edge. Fitted with the trees drawn as shadow only, over a 625 stems/ha pine stand seen
# straight down from 300 m, inside the cascades, and from 600 m, past them.
const CANOPY_FLOOR_SUN_VISIBILITY := 0.24
const STATIC_CASTER_EXTRA_CULL_MARGIN_M := 32.0
const DYNAMIC_CASTER_EXTRA_CULL_MARGIN_M := 12.0
const RECEIVER_EXTRA_CULL_MARGIN_M := 2.0

const SHADOW_STATIC_CASTER := "static_caster"
const SHADOW_DYNAMIC_CASTER := "dynamic_caster"
const SHADOW_TINY_DYNAMIC := "tiny_dynamic"
const SHADOW_RECEIVER_ONLY := "receiver_only"
const SHADOW_NON_RECEIVER := "non_receiver"
const SHADOW_DEBUG_OVERLAY := "debug_overlay"

## Sun elevation in degrees as last applied, for scripts that switch on at dusk (street lights).
static var current_sun_elevation_deg := 90.0
## The hour of day shown, 0 to 24, pinned or not.
static var current_hour := 12.0
## The clock the shaders' wind and lamps run on, seconds.
static var current_wind_clock_s := 0.0
static var gutter_fill := 0.0
static var gutter_rain := 0.0
## Whether lit windows spill light around them (SSIL). Drive mode clears it: from a car the spill
## does not show, and it takes about 3 ms of each frame from sunset to sunrise.
static var window_spill := true

var _hdr := false
var _distance_fade_environment: Environment
## Benchmarks clear this to measure the frame without SSIL; gameplay never changes it.
var ssil_allowed := true
## Benchmarks clear this to measure the frame without the key light's shadow; gameplay never changes it.
var shadows_allowed := true
## Whether clouds may shade the sun. Off makes every receiver skip its cloud lookup.
var cloud_shadows_allowed := true
var _local_wind_clock_s := 0.0
var _distance_fade_terrain: Node
var _distance_fade_begin_m := -1.0
var _distance_fade_end_m := -1.0
var _sun: DirectionalLight3D
var _shadow_grid := SunShadowGrid.new()
# The penumbra and blur the shadow quality gives the sun, and whose shadows are set now.
enum Edges { SUN, LOW_SUN, MOON }
var _sun_penumbra_deg := SUN_ANGULAR_DISTANCE_DEG
var _sun_blur := SHADOW_BLUR
var _edges := Edges.SUN
var _sky_material: Material
var _contact_effect: ContactShadowEffect
var _cloud_effect: WeatherCloudEffect
var _mist_effect: WeatherMistEffect
var _rain_fall: RainFall
## The rain of this frame, from 0 to 1.
var rain := 0.0
## The manual shower has ended, including the tail of the rain mix.
var after_rain := false
var _scheduled_rain := false
var _clearing_age := INF
var _opening := 0.0
var _bow_phase := 0.0
# How wet it has left the ground, and the wind clock that was reckoned at.
var _wet := -1.0
var _pool := 0.0
var _rain_clock_s := 0.0
var _mist_map_generation := -1
# The shadow window the cloud effect baked last frame, as the receivers' global reads it.
var _baked_shadow_window := Vector4.ZERO
var _simulation: Node
# What the last whole pass of the day cycle was for, what the camera alone moved by was seen from since,
# and what following the camera needs of that pass.
var _sky_taken := []
var _camera_taken := []
var _clouds := Vector4.ZERO
var _clear_air := 0.0
# Written in place, so the lighting's values allocate nothing.
var _day_sample := DayCycleConfig.create_sample()
var _preview_day := -1
var _pinned_day_fraction := -1.0
static var _sky_view: ImageTexture
# Whether the lakes hold `_sky_view`: it never changes, so it is bound once.
static var _water_sky_bound := false
var _sky_applied_elevation_deg := INF
var _sky_applied_azimuth_deg := INF
var _sky_applied_coverage := INF
var _sky_applied_haze := INF
var _sky_applied_rain := INF

## Shadow range in effect, in metres: the Shadows level's. `METRUM_SHADOW_FAR` replaces it, so a
## probe can separate the two discontinuities that sit near each other in a forest view: the
## end of shadow at SHADOW_MAX_DISTANCE_M, and the vegetation mesh change further out. Values
## at or below zero keep the level's.
static func shadow_max_distance_m() -> float:
	var override := OS.get_environment("METRUM_SHADOW_FAR").strip_edges().to_float()
	return override if override > 0.0 else GraphicsLevels.shadow_range_m()

static func shadow_split_distances() -> Vector3:
	var far_m := shadow_max_distance_m()
	return Vector3(
		far_m * SHADOW_SPLIT_1,
		far_m * SHADOW_SPLIT_2,
		far_m * SHADOW_SPLIT_3
	)

static func is_lighting_debug_enabled() -> bool:
	return MetrumDebug.is_enabled("lighting")

static func apply_ground_shadow_parameters(material: ShaderMaterial) -> void:
	if material == null:
		return
	material.set_shader_parameter("ground_shadow_ambient", GROUND_SHADOW_AMBIENT)
	material.set_shader_parameter("ground_shadow_sun_strength", GROUND_SHADOW_SUN_STRENGTH)
	material.set_shader_parameter("ground_shadow_min_visibility", GROUND_SHADOW_MIN_VISIBILITY)

## Probe override for the canopy shading strength, which scales both halves of the term: the
## shade on the crowns and the shade on the ground under them. Zero removes it without an edit
## to a shader, which is what a paired look at the same stand needs; one is the derived default,
## and values above it extrapolate past the floor for a stand that still reads too bright. An
## unset or unparsable value keeps the default.
static func canopy_shade_strength() -> float:
	var raw := OS.get_environment("METRUM_CANOPY_SHADE").strip_edges()
	return clampf(raw.to_float(), 0.0, 2.0) if raw.is_valid_float() else 1.0

## Ties the forest-floor shading ramp to the shadow cascades, exactly as the canopy half in
## `tree_species.gd` is tied to them. The term begins where the cascades begin to fade and
## reaches full strength where they end, so inside shadow range the floor loses only the sky
## its crowns hide, which holds at every distance. Where they end is the global `ground_view_ranges`
## (publish_view_ranges), since the player can change it.
static func apply_canopy_floor_shading(material: ShaderMaterial) -> void:
	if material == null:
		return
	material.set_shader_parameter("canopy_floor_sky_transmission", CANOPY_FLOOR_SKY_TRANSMISSION)
	material.set_shader_parameter("canopy_floor_sun_visibility", CANOPY_FLOOR_SUN_VISIBILITY)
	material.set_shader_parameter("canopy_floor_shade", canopy_shade_strength())

# Where the last trees fade out and end, as told last; before any, the authored range.
static var _trees_end_m := Vector2(4000.0, 4500.0)

## Tells every ground material where the last trees fade out and end: from there the ground stands in
## for the crowns on it.
static func set_trees_end(begin_m: float, end_m: float) -> void:
	_trees_end_m = Vector2(begin_m, end_m)
	publish_view_ranges()

## Tells every ground and water material at once where the sun's shadows fade out and end, and the trees.
static func publish_view_ranges() -> void:
	var shadow_m := shadow_max_distance_m()
	RenderingServer.global_shader_parameter_set(&"ground_view_ranges",
		Vector4(shadow_m * SHADOW_FADE_START, shadow_m, _trees_end_m.x, _trees_end_m.y))

static func apply_shadow_policy(
	instance: GeometryInstance3D,
	role: String,
	category: String = ""
) -> void:
	if instance == null:
		return
	match role:
		SHADOW_STATIC_CASTER, SHADOW_DYNAMIC_CASTER:
			instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_ON
		SHADOW_TINY_DYNAMIC, SHADOW_RECEIVER_ONLY, SHADOW_NON_RECEIVER, SHADOW_DEBUG_OVERLAY:
			instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		_:
			instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var extra_margin := _role_extra_cull_margin(role)
	if extra_margin > 0.0:
		instance.extra_cull_margin = max(instance.extra_cull_margin, extra_margin)
	instance.set_meta("shadow_policy_role", role)
	instance.set_meta("shadow_policy_category", category if not category.is_empty() else role)
	instance.set_meta("shadow_policy_casts", _role_casts_shadows(role))
	instance.set_meta("shadow_policy_receives", _role_receives_shadows(role))
	instance.set_meta("shadow_policy_extra_cull_margin", extra_margin)

static func shadow_policy_label(instance: GeometryInstance3D) -> String:
	if instance == null:
		return "none"
	var role := str(instance.get_meta("shadow_policy_role", "unregistered"))
	var category := str(instance.get_meta("shadow_policy_category", "unregistered"))
	var casts := bool(instance.get_meta("shadow_policy_casts", false))
	var receives := bool(instance.get_meta("shadow_policy_receives", false))
	return "%s/%s cast=%s policy_casts=%s policy_receives=%s extra_cull=%.1f" % [
		category,
		role,
		_shadow_cast_label(instance.cast_shadow),
		str(casts),
		str(receives),
		instance.extra_cull_margin,
	]

static func _role_casts_shadows(role: String) -> bool:
	return role == SHADOW_STATIC_CASTER or role == SHADOW_DYNAMIC_CASTER

static func _role_receives_shadows(role: String) -> bool:
	return role != SHADOW_DEBUG_OVERLAY and role != SHADOW_NON_RECEIVER

static func _role_extra_cull_margin(role: String) -> float:
	match role:
		SHADOW_STATIC_CASTER:
			return STATIC_CASTER_EXTRA_CULL_MARGIN_M
		SHADOW_DYNAMIC_CASTER:
			return DYNAMIC_CASTER_EXTRA_CULL_MARGIN_M
		SHADOW_RECEIVER_ONLY:
			return RECEIVER_EXTRA_CULL_MARGIN_M
		_:
			return 0.0

static func _shadow_cast_label(value: int) -> String:
	match value:
		GeometryInstance3D.SHADOW_CASTING_SETTING_OFF:
			return "off"
		GeometryInstance3D.SHADOW_CASTING_SETTING_ON:
			return "on"
		GeometryInstance3D.SHADOW_CASTING_SETTING_DOUBLE_SIDED:
			return "double_sided"
		GeometryInstance3D.SHADOW_CASTING_SETTING_SHADOWS_ONLY:
			return "shadows_only"
		_:
			return str(value)

func _ready() -> void:
	var scene_root := get_parent()
	if scene_root == null:
		return
	_pinned_day_fraction = DayCycleConfig.pinned_day_fraction()
	_simulation = scene_root.get_node_or_null("SimulationNode")
	_configure_sun(scene_root)
	_configure_environment(scene_root)
	# Build the drop meshes once, before the weather wheel is available.
	if _simulation != null and _cloud_effect != null:
		_rain_fall = RainFall.new()
		add_child(_rain_fall)
	var cloud_shape := WeatherCloudShape.new()
	cloud_shape.name = "WeatherCloudShape"
	add_child(cloud_shape)
	var night_sky_bake := NightSkyBake.new()
	night_sky_bake.name = "NightSkyBake"
	add_child(night_sky_bake)
	var gust_map := WeatherGustMap.new()
	gust_map.name = "WeatherGustMap"
	add_child(gust_map)
	var water_reflection := WaterReflection.new()
	water_reflection.name = "WaterReflection"
	water_reflection.setup(
		_simulation, _sun, _distance_fade_environment, scene_root.get_node_or_null("Water")
	)
	add_child(water_reflection)
	add_to_group("graphics_settings")
	# The stored relief light, or the console's session override (`RENDER-78`).
	GameSettings.apply_terrain_relief()
	_distance_fade_terrain = scene_root.get_node_or_null("Terrain")
	# Before the first frame is drawn, so nothing renders against the project-default palette.
	_apply_day_cycle()
	_update_distance_fade()
	call_deferred("_print_debug_if_requested", scene_root)

# The reflection global outlives this scene; left pointing at the freed panorama, every
# material that reads globals would fail to bind until the next scene published a new one.
func _exit_tree() -> void:
	window_spill = true
	if _cloud_effect != null:
		RenderingServer.global_shader_parameter_set("weather_cloud_reflection", null)
		RenderingServer.global_shader_parameter_set("weather_cloud_reflection_soft", null)
		RenderingServer.global_shader_parameter_set("weather_cloud_shadow_map", null)
		RenderingServer.global_shader_parameter_set("weather_cloud_shadow_window", Vector4.ZERO)

func _process(delta: float) -> void:
	# A scene with no simulation, such as the asset editor, keeps its own wind clock on wall
	# time so its trees still sway; a simulated world's wind follows the simulation clock.
	_local_wind_clock_s = fposmod(_local_wind_clock_s + delta, WIND_PERIOD_S)
	_apply_day_cycle()
	_update_distance_fade()

# Every write here is a single RenderingServer call that covers the whole world, so the cost
# is a constant handful of calls per frame regardless of how many patches are resident. Between two
# ticks of the clock only the camera's part is done anew, and nothing while the camera stands too.
func _apply_day_cycle() -> void:
	var air := Vector4.ZERO
	if _simulation != null and _simulation.has_method("get_weather_air"):
		air = _simulation.get_weather_air(_preview_day)
	var fraction := _current_day_fraction()
	var day := _current_day()
	var clouds := FALLBACK_WEATHER_CLOUDS
	var wind := Vector4(_local_wind_clock_s, 1.0, 0.0, 0.0)
	if _simulation != null and _simulation.has_method("get_weather_clouds"):
		clouds = _simulation.get_weather_clouds()
		wind = _simulation.get_weather_wind()
	var taken := [fraction, day, air, clouds, wind, _hdr, window_spill, ssil_allowed, shadows_allowed,
		cloud_shadows_allowed]
	# Falling drops and mist follow the camera and the frame by themselves.
	if taken == _sky_taken and air.x <= 0.0 and (_mist_effect == null or _mist_effect.density <= 0.0):
		_follow_camera()
		return
	_sky_taken = taken
	_camera_taken.clear()
	DayCycleConfig.sample_into(fraction, _day_sample, day, DayCycleConfig.MIDSUMMER, air.y)
	clouds = _clear_shower(air, clouds, wind.x)
	var deck := smoothstep(0.8, 1.0, clouds.z)
	if deck > 0.0:
		_apply_deck_light(_day_sample, deck, air.x)
	_apply_key_light(_day_sample)
	_apply_environment_palette(_day_sample)
	_apply_shader_globals(_day_sample)
	_apply_weather_globals(_day_sample, air, clouds, deck, wind)
	_clouds = clouds
	_clear_air = (1.0 - deck) * (1.0 - air.x)
	_apply_sun_haze(_day_sample, _clear_air)
	_apply_sky_palette(_day_sample, clouds.z, air.x, deck)

# What hangs on the camera under an unchanged sky: the shadow grid, the haze near the ground and the
# baked cloud shadows' window. Nothing once the camera stands over unchanged ground, the sun's shadow
# keeps its settings and all of them have come to rest.
func _follow_camera() -> void:
	var camera := get_viewport().get_camera_3d() if is_inside_tree() else null
	var taken := [] if camera == null or _sun == null else [camera.global_transform, camera.fov, camera.size, camera.near,
		camera.far, camera.get_viewport().get_visible_rect().size, _height_over_ground(camera),
		_sun.directional_shadow_mode, _sun.directional_shadow_max_distance, _sun.directional_shadow_blend_splits,
		_sun.light_angular_distance]
	if taken == _camera_taken and _shadow_grid.is_settled():
		return
	# The cloud shadows' window is published a frame after it is set, so one more pass follows a change.
	var window := _baked_shadow_window
	_apply_key_light(_day_sample)
	_apply_sun_haze(_day_sample, _clear_air)
	_apply_cloud_shadow_window(_clouds, _day_sample.sun_direction, _simulation != null
		and _simulation.has_method("get_weather_clouds"))
	_camera_taken = taken if window == _baked_shadow_window else []

# A continuous roof screens distant air independently of the light on the ground.
func _apply_deck_light(sample: DayCycleConfig.Sample, deck: float, rain: float) -> void:
	var horizon := sample.sky_horizon.srgb_to_linear()
	var scattered := Color(0.58, 0.62, 0.67).lerp(Color(0.23, 0.28, 0.32), rain) * horizon.get_luminance()
	var screened := horizon.lerp(scattered, deck)
	sample.sky_horizon = screened.linear_to_srgb()
	sample.fog_color = (screened * 0.52).linear_to_srgb()
	sample.fog_sun_scatter *= 1.0 - deck
	var dusk := smoothstep(0.0, 7.0, sample.sun_elevation_deg) * (
		1.0 - smoothstep(14.0, 30.0, sample.sun_elevation_deg))
	var tint := Color.WHITE.lerp(Color(0.52, 0.75, 0.98), rain * dusk)
	sample.cloud_shadow *= tint
	sample.cloud_light *= tint

## Pins the rendered clock to an hour of day, or releases it back to the simulation clock
## when given a negative hour.
##
## This is the same override `METRUM_TIME_OF_DAY` sets at startup, exposed so local capture
## tooling can hold one lighting state without reloading the world for every hour.
func pin_hour_of_day(hour: float, day_choice := "") -> void:
	_preview_day = -1
	if day_choice == "mist" and _simulation != null:
		_preview_day = _simulation.get_mist_day()
	elif day_choice == "sunset" and _simulation != null:
		_preview_day = _simulation.get_sunset_day()
	_pinned_day_fraction = -1.0 if hour < 0.0 else fposmod(hour / 24.0, 1.0)
	_apply_day_cycle()

## Returns the lighting state the last applied frame resolved to. Read-only: the node rewrites
## it whenever the sky changes.
func current_sample() -> DayCycleConfig.Sample:
	return _day_sample

# A paused simulation holds the fraction still, which parks the sun rather than freezing it
# mid-slew. Scenes with no simulation, such as the asset editor, get a fixed authored hour.
func _current_day_fraction() -> float:
	if _pinned_day_fraction >= 0.0:
		return _pinned_day_fraction
	if _simulation != null and _simulation.has_method("get_day_fraction"):
		return float(_simulation.get_day_fraction())
	return DayCycleConfig.FALLBACK_HOUR / 24.0

# The moon's month counts simulation days; a scene with no simulation keeps day zero.
func _current_day() -> int:
	if _preview_day >= 0:
		return _preview_day
	if _simulation != null and _simulation.has_method("get_current_day"):
		return int(_simulation.get_current_day())
	return 0

func _apply_key_light(sample: DayCycleConfig.Sample) -> void:
	if _sun == null:
		return
	# Hidden through the dead band between sunset and moonrise. The energy is already zero
	# there, so this only skips the shadow map the engine would otherwise still render.
	var lit: bool = sample.key_energy > 0.0
	_sun.visible = lit
	if not lit:
		return
	_sun.light_color = sample.key_color
	_sun.light_energy = sample.key_energy
	_sun.light_indirect_energy = sample.key_indirect_energy
	_sun.shadow_enabled = shadows_allowed and sample.key_energy >= SHADOW_MIN_ENERGY
	_apply_shadow_edges(sample)
	_sun.global_transform = Transform3D(_key_light_basis(sample.key_direction), _sun.global_position)

# Only on a change, so that a benchmark may set its own.
func _apply_shadow_edges(sample: DayCycleConfig.Sample) -> void:
	var edges := Edges.SUN
	if sample.is_moonlit:
		edges = Edges.MOON
	elif sample.sun_elevation_deg < LOW_SUN_DEG:
		edges = Edges.LOW_SUN
	if edges == _edges:
		return
	_edges = edges
	_sun.light_angular_distance = _sun_penumbra_deg if edges == Edges.SUN else 0.0
	# Low shadow quality has hard edges at any hour.
	_sun.shadow_blur = LOW_SUN_SHADOW_BLUR if edges == Edges.LOW_SUN and _sun_penumbra_deg > 0.0 else _sun_blur

# The key light's axes, turned so that the shadows' texels keep their place (sun_shadow_grid.gd).
func _key_light_basis(direction: Vector3) -> Basis:
	var camera := get_viewport().get_camera_3d() if is_inside_tree() else null
	if camera == null:
		return _shadow_grid.turn(direction, Vector3.ZERO)
	var height := _height_over_ground(camera)
	if _sun.shadow_enabled:
		_shadow_grid.fit(_sun, camera, height)
	return _shadow_grid.turn(direction, SunShadowGrid.focus_of(camera, height))

# The camera's height over the ground, or over zero where there is no world.
func _height_over_ground(camera: Camera3D) -> float:
	var at := camera.global_position
	if _simulation != null and _simulation.has_method("get_world_surface_height"):
		return at.y - _simulation.get_world_surface_height(Vector2(at.x, at.z))
	return at.y

func _request_hdr() -> void:
	var window := get_window()
	window.hdr_output_requested = GameSettings.get_hdr()
	_apply_hdr(window.get_output_max_linear_value())

# Follows the window between an HDR and a plain screen, and the screen's brightness: `peak` is its
# brightest over its white, 1 on a screen without HDR.
func _apply_hdr(peak: float) -> void:
	_hdr = peak > 1.05 and GameSettings.get_hdr()
	RenderingServer.global_shader_parameter_set("scene_hdr_sources", HDR_SOURCES if _hdr else 1.0)
	RenderingServer.global_shader_parameter_set("scene_hdr_sky", Vector2.ONE)
	_distance_fade_environment.tonemap_mode = (
		Environment.TONE_MAPPER_AGX if _hdr else Environment.TONE_MAPPER_ACES)
	_distance_fade_environment.tonemap_agx_contrast = HDR_CONTRAST
	_cloud_effect.ceiling = HDR_CLOUDS if _hdr else 0.0
	_apply_environment_palette(current_sample())

func _apply_environment_palette(sample: DayCycleConfig.Sample) -> void:
	_cloud_effect.sun_glow = sample.sun_disk_color.srgb_to_linear() \
			* (HDR_CLOUD_SUN * minf(sample.sun_disk_intensity, 1.0)) if _hdr else Color.BLACK
	if _distance_fade_environment == null:
		return
	_distance_fade_environment.background_color = sample.sky_horizon
	_distance_fade_environment.ambient_light_color = sample.ambient_color
	_distance_fade_environment.ambient_light_energy = sample.ambient_energy
	_distance_fade_environment.tonemap_exposure = sample.tonemap_exposure
	if _hdr:
		var high := smoothstep(HDR_EXPOSURE_DEG.x, HDR_EXPOSURE_DEG.y, sample.sun_elevation_deg)
		_distance_fade_environment.tonemap_exposure *= lerpf(HDR_EXPOSURE.x, HDR_EXPOSURE.y, high)
		RenderingServer.global_shader_parameter_set("scene_hdr_sky", Vector2.ONE.lerp(HDR_DAY_SKY, high))
	# Aerial perspective and the far cull curtain share one ramp, so the haze colour is also
	# what the horizon dissolves into. Tracking the sky keeps distance reading as distance at
	# every hour instead of leaving a daytime blue curtain standing at midnight.
	_distance_fade_environment.fog_light_color = sample.fog_color
	_distance_fade_environment.fog_sun_scatter = sample.fog_sun_scatter
	var spill := 1.0 - smoothstep(WINDOW_SPILL_DEG.x, WINDOW_SPILL_DEG.y, sample.sun_elevation_deg)
	_distance_fade_environment.ssil_enabled = ssil_allowed and window_spill and spill > 0.0
	_distance_fade_environment.ssil_intensity = spill

# Thin haze that the low sun lights between the trees (RENDER-143): none by day, at night, under a deck,
# in rain or for a camera high over the ground. The engine draws nothing for it while it is off.
func _apply_sun_haze(sample: DayCycleConfig.Sample, clear: float) -> void:
	if _distance_fade_environment == null:
		return
	var height := sample.sun_elevation_deg
	var share := clear * smoothstep(0.0, HAZE_DEG.x, height) * (1.0 - smoothstep(HAZE_DEG.y, HAZE_DEG.z, height))
	if sample.is_moonlit:
		share = 0.0
	var camera := get_viewport().get_camera_3d() if share > 0.0 else null
	if camera != null and _simulation != null and _simulation.has_method("get_world_surface_height"):
		share *= 1.0 - smoothstep(HAZE_HEIGHT_M.x, HAZE_HEIGHT_M.y, _height_over_ground(camera))
	_distance_fade_environment.volumetric_fog_enabled = share > 0.01
	_distance_fade_environment.volumetric_fog_density = HAZE_DENSITY * share

func _apply_shader_globals(sample: DayCycleConfig.Sample) -> void:
	current_sun_elevation_deg = sample.sun_elevation_deg
	current_hour = sample.day_fraction * 24.0
	RenderingServer.global_shader_parameter_set("scene_window_clock", Vector2(sample.day_fraction * 24.0, sample.sun_elevation_deg))
	RenderingServer.global_shader_parameter_set("scene_sun_direction", sample.key_direction)
	RenderingServer.global_shader_parameter_set("scene_celestial_basis", sample.celestial_basis)
	RenderingServer.global_shader_parameter_set("scene_sun_color", sample.key_color)
	RenderingServer.global_shader_parameter_set("scene_sky_color", sample.sky_horizon)
	RenderingServer.global_shader_parameter_set("scene_ambient_strength", sample.ambient_energy)
	RenderingServer.global_shader_parameter_set(
		"scene_ambient_light", sample.ambient_light_scale
	)
	RenderingServer.global_shader_parameter_set(
		"scene_floor_ambient_light", sample.floor_ambient_light
	)
	RenderingServer.global_shader_parameter_set(
		"scene_ambient_desaturation", sample.ambient_desaturation
	)

# Numeric globals only: writing them never dirties the sky's radiance map, so the clouds can
# drift every frame for the cost of a few calls.
func _apply_weather_globals(sample: DayCycleConfig.Sample, air: Vector4, clouds: Vector4, deck: float, wind: Vector4) -> void:
	var simulated := _simulation != null and _simulation.has_method("get_weather_clouds")
	var fill := 1.0 - 0.18 * deck * smoothstep(0.0, 14.0, sample.sun_elevation_deg)
	sample.cloud_shadow *= fill
	sample.cloud_light *= fill
	RenderingServer.global_shader_parameter_set("weather_clouds", clouds)
	RenderingServer.global_shader_parameter_set("weather_wind", wind)
	current_wind_clock_s = wind.x
	var wind_direction := FALLBACK_WIND_DIRECTION
	var high_clouds := Vector4.ZERO
	if simulated:
		wind_direction = _simulation.get_weather_wind_direction()
		high_clouds = _simulation.get_weather_high_clouds(_preview_day)
		# A broken high sheet catches sunlight above the boundary layer.
		var sheet := smoothstep(0.35, 0.9, air.z) * sample.afterglow * (1.0 - deck)
		high_clouds.z = lerpf(high_clouds.z, maxf(high_clouds.z, 0.50), sheet)
	RenderingServer.global_shader_parameter_set("weather_wind_direction", wind_direction)
	_apply_rain(air.x, wind.x, wind_direction * wind.y, sample.fog_color.srgb_to_linear())
	var sun_lit := 0.0 if sample.is_moonlit else 1.0
	var sun: Vector3 = sample.sun_direction
	# A scene with no simulation, such as the asset editor, keeps its sky but casts no cloud
	# shadow: a fixed cloud would sit over its preview for good, and there only the building
	# shader takes the shadow, not the editor ground.
	RenderingServer.global_shader_parameter_set(
		"weather_sun",
		Vector4(sun.x, sun.y, sun.z, sun_lit if simulated and cloud_shadows_allowed else 0.0)
	)
	# What the sun adds to a cloud, for the chimneys' smoke; it goes as the key light does at sunset.
	var sunlight := sample.cloud_light.srgb_to_linear() - sample.cloud_shadow.srgb_to_linear()
	RenderingServer.global_shader_parameter_set("scene_cloud_sunlight",
		Vector3(sunlight.r, sunlight.g, sunlight.b) * smoothstep(0.0, 2.5, sample.sun_elevation_deg))
	RenderingServer.global_shader_parameter_set("weather_rainbow", _bow_strength(sample.sun_elevation_deg))
	_apply_cloud_shadow_window(clouds, sun, simulated)
	_apply_water_sky(sample, maxf(sample.afterglow, WATER_LOW_SUN_SHARE * sample.golden) * (1.0 - deck),
		smoothstep(WATER_SKY_GREY_DEG.x, WATER_SKY_GREY_DEG.y,
			sample.sun_elevation_deg) * (1.0 - deck))
	_apply_mist(sample, wind, high_clouds.w)
	if _cloud_effect != null:
		_cloud_effect.clouds = clouds
		_cloud_effect.high_clouds = high_clouds
		_cloud_effect.afterglow = sample.afterglow * (1.0 - deck)
		_cloud_effect.rain = rain
		_cloud_effect.opening = _opening
		_cloud_effect.sun = Vector4(sun.x, sun.y, sun.z, sun_lit)
		# The palette is sRGB, as the sky's source_color uniforms and the lights take it; the
		# compute passes blend into the linear frame, so they get it converted.
		_cloud_effect.shade = sample.cloud_shadow.srgb_to_linear()
		_cloud_effect.light = sample.cloud_light.srgb_to_linear()
		_cloud_effect.horizon = sample.sky_horizon.srgb_to_linear()

# The clear sky the lakes mirror, for water.gdshader. The engine's own reflection of it comes from
# the radiance map, dimmed to `sky_radiance_scale` for leaves and roofs, while the reflected clouds
# are not. By day the water keeps that; `share` (the low sun and the afterglow, under a broken deck)
# brings the clear sky up to the clouds. The drawn sky pales as the tone curve brightens it, but the few per
# cent of it a lake mirrors stay dark and kept its full blue: with `day` the water mirrors a sky
# that has lost WATER_DAY_SKY_GREY of its colour. Globals, so nothing here dirties the radiance map.
func _apply_water_sky(sample: DayCycleConfig.Sample, share: float, day: float) -> void:
	RenderingServer.global_shader_parameter_set("scene_water_sky_grey",
		Vector2(WATER_DAY_SKY_GREY, day))
	RenderingServer.global_shader_parameter_set("scene_sky_state", Vector4(
		DayCycleConfig.air.slice_coordinate(sample.sun_elevation_deg), DayCycleConfig.SATURATION,
		sample.haze, share))
	if share <= 0.0 and day <= 0.0:
		return
	# Setting a texture global rebuilds every material that reads it, so not every frame.
	if not _water_sky_bound:
		_water_sky_bound = true
		RenderingServer.global_shader_parameter_set("scene_sky_view", _sky_view_texture())
	RenderingServer.global_shader_parameter_set("scene_sky_gain", Vector4(
		sample.sky_gain.x, sample.sky_gain.y, sample.sky_gain.z, sample.sky_radiance_scale))
	RenderingServer.global_shader_parameter_set("scene_sky_twilight", sample.twilight)

# Centres the baked shadow window where the camera's ground casts its shadow on the deck and
# snaps it to whole texels, so the bake does not crawl as the camera moves. The cloud effect bakes
# it after this frame's opaque pass, so receivers read it next frame: the global published now is
# last frame's window, the one the texture holds. Receivers outside it, or every receiver while
# it is off, evaluate the weather map themselves.
func _apply_cloud_shadow_window(clouds: Vector4, sun: Vector3, simulated: bool) -> void:
	if _cloud_effect == null:
		return
	RenderingServer.global_shader_parameter_set("weather_cloud_shadow_window", _baked_shadow_window)
	var window := Vector4.ZERO
	_cloud_effect.shadow_window = Vector4.ZERO
	var camera := get_viewport().get_camera_3d() if is_inside_tree() else null
	var direction := sun.normalized()
	if (camera != null and simulated and cloud_shadows_allowed and clouds.z > 0.0
			and direction.y > CLOUD_SHADOW_MIN_SUN_Y):
		var ground: Vector3 = (camera.get_focus_position() if camera.has_method("get_focus_position")
			else camera.global_position)
		var separation := CLOUD_SHADOW_CAST_M - ground.y
		if separation > 0.0:
			var side := WeatherCloudEffect.SHADOW_TEXELS * CLOUD_SHADOW_TEXEL_M
			var centre := Vector2(ground.x, ground.z) + Vector2(direction.x, direction.z) * separation / direction.y
			var corner := ((centre - Vector2(side, side) * 0.5) / CLOUD_SHADOW_TEXEL_M).floor() * CLOUD_SHADOW_TEXEL_M
			_cloud_effect.shadow_window = Vector4(corner.x, corner.y, CLOUD_SHADOW_TEXEL_M, separation)
			window = Vector4(corner.x, corner.y, 1.0 / side, 1.0)
	_baked_shadow_window = window

# The wind clock wraps during long sessions. Other jumps reset transient weather.
func _rain_elapsed(clock_s: float) -> float:
	var elapsed := clock_s - _rain_clock_s
	return elapsed + WIND_PERIOD_S if elapsed < -WIND_PERIOD_S + 5.0 else elapsed

# Only the rendered deck opens. The next shower still comes from the scheduled profile.
func _clear_shower(air: Vector4, clouds: Vector4, clock_s: float) -> Vector4:
	var elapsed := _rain_elapsed(clock_s)
	after_rain = air.w > 0.0
	var automatic := air.w < 0.0
	if not automatic or air.x > 0.0 or elapsed < 0.0 or elapsed > 5.0:
		_clearing_age = INF
	elif _scheduled_rain:
		_clearing_age = 0.0
	else:
		_clearing_age += elapsed
	_scheduled_rain = automatic and air.x > 0.0
	_opening = 1.0 if after_rain else 0.0
	var fade_start := CLEARING_S - BOW_FADE_S
	if _clearing_age < CLEARING_S:
		_opening = smoothstep(0.0, BOW_FADE_S, _clearing_age) * (1.0 - smoothstep(fade_start, CLEARING_S, _clearing_age))
		clouds.z = lerpf(clouds.z, minf(clouds.z, 0.53), _opening)
		clouds.w = lerpf(clouds.w, minf(clouds.w, 1.35), _opening)
	if elapsed < 0.0 or elapsed > 5.0:
		_bow_phase = 0.0
	else:
		var in_shower_air := after_rain or _clearing_age < fade_start
		_bow_phase = move_toward(_bow_phase, 1.0 if in_shower_air else 0.0, elapsed / BOW_FADE_S)
	return clouds

func _bow_strength(elevation: float) -> float:
	var daylight := smoothstep(0.0, 3.0, elevation) * (1.0 - smoothstep(38.0, 42.0, elevation))
	return daylight * smoothstep(0.0, 1.0, _bow_phase)

# The falling drops and the wet ground. The clock runs only while the game does, and jumps with a load
# or a skipped hour, after which the ground is as wet as the rain that falls then.
func _apply_rain(falling: float, clock_s: float, wind: Vector2, light: Color) -> void:
	var passed_s := _rain_elapsed(clock_s)
	_rain_clock_s = clock_s
	rain = falling
	var soaked := smoothstep(0.0, SOAKING_RAIN, rain)
	if after_rain:
		_wet = 1.0
		_pool = 1.0
		passed_s = 0.0
	elif _wet < 0.0 or passed_s < 0.0 or passed_s > 5.0:
		_wet = soaked
		_pool = soaked
		passed_s = 0.0
	elif soaked > _wet:
		_wet = minf(_wet + passed_s / SOAK_S, soaked)
	else:
		_wet = maxf(_wet - passed_s / DRY_S, soaked)
	if passed_s > 0.0 and passed_s <= 5.0:
		_pool = move_toward(_pool, soaked, passed_s / (150.0 if soaked > _pool else 480.0))
	gutter_fill = _pool
	var runoff := 1.0 if after_rain else 1.0 - smoothstep(CLEARING_S - BOW_FADE_S, CLEARING_S, _clearing_age)
	gutter_rain = maxf(rain, 0.6 * runoff * _pool)
	RenderingServer.global_shader_parameter_set("weather_rain", Vector4(rain, _wet, _pool, gutter_rain))
	if _rain_fall == null:
		return
	if rain <= 0.0:
		_rain_fall.visible = false
		return
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return
	var eye := camera.global_position
	var height_m := eye.y
	if _simulation != null and _simulation.has_method("get_world_surface_height"):
		height_m -= _simulation.get_world_surface_height(Vector2(eye.x, eye.z))
	_rain_fall.fall(rain, wind, light, eye, height_m, passed_s)

# The weather snapshot supplies this day's strength in the high layer's spare
# channel. Use the same clock as the light, including a pinned preview hour.
func _apply_mist(sample: DayCycleConfig.Sample, wind: Vector4, strength: float) -> void:
	if _mist_effect == null:
		return
	var hour := sample.day_fraction * 24.0
	var envelope := (smoothstep(MIST_HOURS[0], MIST_HOURS[1], hour)
		* (1.0 - smoothstep(MIST_HOURS[2], MIST_HOURS[3], hour)))
	var density := MIST_EXTINCTION_PER_M * envelope * strength
	if density > 0.0:
		_refresh_mist_map()
	_mist_effect.density = density
	_mist_effect.enabled = density > 0.0 and _mist_effect.map_texture != null
	_mist_effect.scale_height = MIST_SCALE_HEIGHT_M
	_mist_effect.wind_offset = Vector2(wind.z, wind.w)
	_mist_effect.color = sample.fog_color.srgb_to_linear()
	_mist_effect.sun = sample.sun_direction
	_mist_effect.sun_color = sample.key_color.srgb_to_linear() if not sample.is_moonlit else Color.BLACK
	# The glow towards a low sun is what makes mist read as mist and not as haze.
	_mist_effect.sun_scatter = 0.6 * (1.0 - smoothstep(0.0, 25.0, sample.sun_elevation_deg))

# Uploads the Rust mist map when the water or terrain it was built from has changed. Its level
# comes multiplied by presence, so filtering and mipmaps weight it by where mist can lie and the
# shader divides it back out, instead of averaging shore levels towards zero.
func _refresh_mist_map() -> void:
	var generation: int = _simulation.get_mist_map_generation()
	if generation == _mist_map_generation:
		return
	_mist_map_generation = generation
	var map: Dictionary = _simulation.get_mist_map()
	var width: int = map.get("width", 0)
	var height: int = map.get("height", 0)
	var data: PackedFloat32Array = map.get("data", PackedFloat32Array())
	var top: float = map.get("top_level", -INF)
	if width <= 0 or height <= 0 or data.size() != width * height * 2 or top == -INF:
		_mist_effect.map_texture = null
		return
	var image := Image.create_from_data(width, height, false, Image.FORMAT_RGF, data.to_byte_array())
	image.generate_mipmaps()
	_mist_effect.map_texture = ImageTexture.create_from_image(image)
	_mist_effect.map_origin = Vector2(map.origin_x, map.origin_z)
	_mist_effect.map_cell_m = map.cell_m
	_mist_effect.map_size = Vector2i(width, height)
	# Five scale heights above the highest lake, where the mist has thinned below a hundredth.
	_mist_effect.ceiling = top + 5.0 * MIST_SCALE_HEIGHT_M

func _apply_sky_palette(sample: DayCycleConfig.Sample, coverage: float, rain: float, deck: float) -> void:
	# Drift never dirties the cubemap. Coverage and rain change in gated steps.
	if (
		absf(coverage - _sky_applied_coverage) < SKY_UPDATE_MIN_COVERAGE
		and absf(rain - _sky_applied_rain) < SKY_UPDATE_MIN_COVERAGE
		and absf(sample.haze - _sky_applied_haze) < 0.01
		and absf(sample.sun_elevation_deg - _sky_applied_elevation_deg) < SKY_UPDATE_MIN_DEG
		and absf(
			angle_difference(
				deg_to_rad(sample.sun_azimuth_deg), deg_to_rad(_sky_applied_azimuth_deg)
			)
		) < deg_to_rad(SKY_UPDATE_MIN_DEG)
	):
		return
	_sky_applied_elevation_deg = sample.sun_elevation_deg
	_sky_applied_azimuth_deg = sample.sun_azimuth_deg
	_sky_applied_coverage = coverage
	_sky_applied_haze = sample.haze
	_sky_applied_rain = rain
	if _sky_material is ShaderMaterial:
		var shader_sky := _sky_material as ShaderMaterial
		shader_sky.set_shader_parameter("cloud_cover", coverage)
		var horizon := sample.sky_horizon.srgb_to_linear()
		shader_sky.set_shader_parameter("deck_air", Vector4(horizon.r, horizon.g, horizon.b, deck))
		apply_atmosphere(shader_sky, sample)
		shader_sky.set_shader_parameter("radiance_scale", sample.sky_radiance_scale)
		shader_sky.set_shader_parameter("cloud_shadow_color", sample.cloud_shadow)
		shader_sky.set_shader_parameter("cloud_light_color", sample.cloud_light)
		shader_sky.set_shader_parameter("sun_disk_direction", sample.sun_disk_direction)
		shader_sky.set_shader_parameter("sun_disk_color", sample.sun_disk_color)
		shader_sky.set_shader_parameter("sun_disk_intensity", sample.sun_disk_intensity)
		shader_sky.set_shader_parameter("sun_disk_deg", sample.sun_disk_deg)
		shader_sky.set_shader_parameter("sun_halo_deg", sample.sun_halo_deg)
		shader_sky.set_shader_parameter("sun_halo_strength", sample.sun_halo_strength)
		shader_sky.set_shader_parameter("moon_disk_direction", sample.moon_disk_direction)
		shader_sky.set_shader_parameter("moon_disk_intensity", sample.moon_disk_intensity)

func _configure_environment(scene_root: Node) -> void:
	var world_environment := scene_root.get_node_or_null("WorldEnvironment") as WorldEnvironment
	if world_environment == null:
		return
	var environment := world_environment.environment
	if environment == null:
		environment = Environment.new()
	else:
		environment = environment.duplicate()
	world_environment.environment = environment
	environment.background_mode = Environment.BG_SKY
	environment.sky = _create_hemisphere_sky()
	environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	environment.fog_enabled = false
	environment.fog_mode = Environment.FOG_MODE_DEPTH
	environment.fog_density = 1.0
	environment.fog_depth_curve = FAR_FADE_CURVE
	environment.fog_height_density = 0.0
	environment.fog_light_energy = 1.0
	environment.fog_aerial_perspective = 0.0
	environment.fog_sky_affect = 0.0
	environment.volumetric_fog_albedo = Color.WHITE
	environment.volumetric_fog_anisotropy = 0.75
	environment.volumetric_fog_length = 140.0
	environment.volumetric_fog_detail_spread = 1.6
	environment.volumetric_fog_ambient_inject = 0.0
	environment.volumetric_fog_sky_affect = 0.15
	_distance_fade_environment = environment
	get_window().output_max_linear_value_changed.connect(_apply_hdr)
	_request_hdr.call_deferred()
	_contact_effect = ContactShadowEffect.new()
	_cloud_effect = WeatherCloudEffect.new()
	_mist_effect = WeatherMistEffect.new()
	_apply_effects()
	var compositor := Compositor.new()
	compositor.compositor_effects = [_contact_effect, _cloud_effect, _mist_effect]
	world_environment.compositor = compositor
	RenderingServer.global_shader_parameter_set(
		"weather_cloud_reflection", _cloud_effect.reflection_texture
	)
	RenderingServer.global_shader_parameter_set(
		"weather_cloud_reflection_soft", _cloud_effect.soft_texture
	)
	RenderingServer.global_shader_parameter_set(
		"weather_cloud_shadow_map", _cloud_effect.shadow_texture
	)

func _update_distance_fade() -> void:
	if _distance_fade_environment == null or _distance_fade_terrain == null:
		return
	if not is_inside_tree():
		return
	var viewport := get_viewport()
	if viewport == null:
		return
	var camera := viewport.get_camera_3d()
	if camera == null:
		_distance_fade_environment.fog_enabled = false
		return
	if not _distance_fade_terrain.has_method("get_visibility_cull_far_m"):
		_distance_fade_environment.fog_enabled = false
		return

	var cull_far_m := float(_distance_fade_terrain.get_visibility_cull_far_m(camera))
	var patch_span_m := 1.0
	if _distance_fade_terrain.has_method("get_render_patch_span_m"):
		patch_span_m = maxf(
			float(_distance_fade_terrain.get_render_patch_span_m()),
			1.0
		)
	# Finish inside the cull boundary so desired/resident/prewarm patches stay
	# fully hidden while they activate behind the atmospheric transition.
	var fade_end_m := maxf(
		cull_far_m - patch_span_m * FAR_FADE_END_GUARD_PATCHES,
		1.0
	)
	# Rain in the air hides the distance.
	var fade_begin_m := fade_end_m * AERIAL_HAZE_BEGIN_RATIO * (1.0 - smoothstep(0.0, 0.5, rain))
	var curve := lerpf(FAR_FADE_CURVE, RAIN_FADE_CURVE, smoothstep(0.0, 1.0, rain))
	if not is_equal_approx(_distance_fade_environment.fog_depth_curve, curve):
		_distance_fade_environment.fog_depth_curve = curve
	if (
		is_equal_approx(fade_begin_m, _distance_fade_begin_m)
		and is_equal_approx(fade_end_m, _distance_fade_end_m)
	):
		if not _distance_fade_environment.fog_enabled:
			_distance_fade_environment.fog_enabled = true
		return

	_distance_fade_begin_m = fade_begin_m
	_distance_fade_end_m = fade_end_m
	_distance_fade_environment.fog_depth_begin = fade_begin_m
	_distance_fade_environment.fog_depth_end = fade_end_m
	_distance_fade_environment.fog_enabled = true

# The atmosphere atlas as a texture, made once.
static func _sky_view_texture() -> Texture2D:
	if _sky_view == null:
		var data := DayCycleConfig.air.atlas()
		var image := Image.create_from_data(32, data.size() / (32 * 12), false, Image.FORMAT_RGBF, data)
		_sky_view = ImageTexture.create_from_image(image)
	return _sky_view

## Bind the shared, immutable solar slices for the scene or a standalone lighting rig.
static func apply_atmosphere(material: ShaderMaterial, sample: DayCycleConfig.Sample) -> void:
	material.set_shader_parameter("sky_view", _sky_view_texture())
	material.set_shader_parameter("solar_slice", DayCycleConfig.air.slice_coordinate(sample.sun_elevation_deg))
	material.set_shader_parameter("sky_gain", sample.sky_gain)
	material.set_shader_parameter("haze", sample.haze)
	material.set_shader_parameter("sky_saturation", DayCycleConfig.SATURATION)
	material.set_shader_parameter("twilight", sample.twilight)

func _create_hemisphere_sky() -> Sky:
	var material := ShaderMaterial.new()
	material.shader = SKY_CLOUD_SHADER
	material.set_shader_parameter("sun_curve", SKY_SUN_CURVE)
	# The moon's appearance is fixed, so it is set here rather than rewritten every frame. Only
	# its direction and brightness change with the cycle.
	material.set_shader_parameter("moon_disk_color", DayCycleConfig.MOON_DISK_COLOR)
	material.set_shader_parameter("moon_disk_deg", DayCycleConfig.MOON_DISK_DEG)
	material.set_shader_parameter("moon_halo_deg", DayCycleConfig.MOON_HALO_DEG)
	material.set_shader_parameter("moon_halo_strength", DayCycleConfig.MOON_HALO_STRENGTH)
	_sky_material = material
	return _build_sky(material)

func _build_sky(material: Material) -> Sky:
	var sky := Sky.new()
	# INCREMENTAL spreads the radiance cubemap
	# refresh across frames, which is the mode Godot provides for exactly this case; QUALITY
	# would pay the full regeneration cost on every one of those changes.
	sky.process_mode = Sky.PROCESS_MODE_INCREMENTAL
	sky.radiance_size = Sky.RADIANCE_SIZE_128
	sky.sky_material = material
	return sky

func _configure_sun(scene_root: Node) -> void:
	var sun := scene_root.get_node_or_null("DirectionalLight3D") as DirectionalLight3D
	if sun == null:
		return
	_sun = sun
	_sun.light_volumetric_fog_energy = HAZE_SUN
	# The sky shader places its own sun and moon disks so their brightness can differ from the
	# key light's energy. Letting the engine draw a third disk from this light would double it.
	sun.sky_mode = DirectionalLight3D.SKY_MODE_LIGHT_ONLY
	sun.shadow_enabled = true
	sun.shadow_bias = SHADOW_BIAS
	sun.shadow_normal_bias = SHADOW_NORMAL_BIAS
	sun.set("directional_shadow_split_1", SHADOW_SPLIT_1)
	sun.set("directional_shadow_split_2", SHADOW_SPLIT_2)
	sun.set("directional_shadow_split_3", SHADOW_SPLIT_3)
	sun.set("directional_shadow_fade_start", SHADOW_FADE_START)
	_apply_shadow_quality(sun)

## Re-reads the player's graphics settings after Options applies them.
func apply_graphics_settings() -> void:
	if is_instance_valid(_sun):
		_apply_shadow_quality(_sun)
	_apply_effects()
	_sky_taken.clear()
	GameSettings.apply_terrain_relief()
	if _distance_fade_environment != null:
		_request_hdr()

# The contact shadow, which the player can leave out, and where the effects stand. With samples in the
# picture they come after the water and the glass: Godot resolves over what they write before those.
func _apply_effects() -> void:
	var sampled := GameSettings.get_samples() != Viewport.MSAA_DISABLED
	if _cloud_effect != null:
		_cloud_effect.effect_callback_type = CompositorEffect.EFFECT_CALLBACK_TYPE_POST_TRANSPARENT if sampled \
			else CompositorEffect.EFFECT_CALLBACK_TYPE_POST_SKY
	if _contact_effect != null:
		_contact_effect.enabled = GameSettings.get_contact_shadows()
		_contact_effect.access_resolved_depth = sampled
		_contact_effect.effect_callback_type = CompositorEffect.EFFECT_CALLBACK_TYPE_POST_TRANSPARENT if sampled \
			else CompositorEffect.EFFECT_CALLBACK_TYPE_POST_OPAQUE
	if _mist_effect != null:
		_mist_effect.access_resolved_depth = sampled

func _apply_shadow_quality(sun: DirectionalLight3D) -> void:
	sun.set("directional_shadow_max_distance", shadow_max_distance_m())
	publish_view_ranges()
	apply_shadow_quality(sun, GameSettings.get_shadow_quality())
	_sun_penumbra_deg = sun.light_angular_distance
	_sun_blur = sun.shadow_blur
	_edges = Edges.SUN

## Sets the sun's shadows as the graphics setting `quality` (`GameSettings.SHADOW_QUALITY_*`)
## draws them. The benchmarks' shadow variants (`shadow_variants.gd`) start from it.
static func apply_shadow_quality(sun: DirectionalLight3D, quality: int) -> void:
	# Angular distance drives Godot's variable-penumbra path; zero makes the directional shadow a
	# plain PCF lookup. Two splits instead of four, and no split blending, halve the cascade
	# sampling again. Medium keeps High's filter and penumbra, so a trunk's shadow stays whole
	# (`VEG-25`); drawing two shadow maps instead of four is its saving. It blends no splits: with
	# two, blending cost 0.06-0.16 ms more and moved the image further from High's, its blend band
	# reaching far into the second split (`RENDER-15`, SH2).
	var low := quality == GameSettings.SHADOW_QUALITY_LOW
	var splits := 4 if quality in [GameSettings.SHADOW_QUALITY_HIGH, GameSettings.SHADOW_QUALITY_ULTRA] else 2
	sun.light_angular_distance = 0.0 if low else SUN_ANGULAR_DISTANCE_DEG
	sun.shadow_blur = 0.0 if low else SHADOW_BLUR
	sun.set("directional_shadow_mode",
		DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS if splits == 4 else DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS)
	sun.set("directional_shadow_blend_splits", splits == 4)
	# Near the car a texel of the usual map is wider than the penumbra, and its edge shows steps.
	# Twice the texels cost 1.0 ms a frame in a street of houses and 0.8 ms from above (RENDER-115).
	var atlas := SunShadowGrid.atlas_size(splits)
	RenderingServer.directional_shadow_atlas_set_size(atlas,
		ProjectSettings.get_setting_with_override("rendering/lights_and_shadows/directional_shadow/16_bits"))
	RenderingServer.directional_soft_shadow_filter_set_quality(
		RenderingServer.SHADOW_QUALITY_HARD if low
		else soft_shadow_filter_quality(GameSettings.draws_motion_vectors((Engine.get_main_loop() as SceneTree).root)))

## The filter behind soft sun shadows. Godot turns the filter's sample pattern every frame, so a
## temporal upscaler averages the medium filter's samples into the shadow the project's filter
## draws, for half the cost. Without one a thin trunk's shadow breaks into dots at medium. The low
## filter is no option even then: its few blocker samples miss the trunk, whose shadow fades away.
static func soft_shadow_filter_quality(temporal: bool) -> RenderingServer.ShadowQuality:
	if temporal:
		return RenderingServer.SHADOW_QUALITY_SOFT_MEDIUM
	return ProjectSettings.get_setting("rendering/lights_and_shadows/directional_shadow/soft_shadow_filter_quality")

func _print_debug_if_requested(scene_root: Node) -> void:
	if not is_lighting_debug_enabled():
		return
	await get_tree().process_frame
	if not is_inside_tree():
		return
	_update_distance_fade()
	var splits := shadow_split_distances()
	var hour := _day_sample.day_fraction * 24.0
	MetrumDebug.log(
		"lighting",
		"time=%02d:%02d sun_elevation=%.2f sun_azimuth=%.2f moonlit=%s key_color=%s key_energy=%.3f sky=%s fog=%s ambient=%.3f ambient_scale=%s shadow_max=%.1f splits=(%.1f,%.1f,%.1f) far_fade=(%.1f,%.1f) ground_shadow=(ambient=%.2f sun=%.2f min=%.2f)"
		% [
			int(hour),
			int(fposmod(hour, 1.0) * 60.0),
			_day_sample.sun_elevation_deg,
			_day_sample.sun_azimuth_deg,
			str(_day_sample.is_moonlit),
			str(_day_sample.key_color),
			_day_sample.key_energy,
			str(_day_sample.sky_horizon),
			str(_day_sample.fog_color),
			_day_sample.ambient_energy,
			str(_day_sample.ambient_light_scale),
			shadow_max_distance_m(),
			splits.x,
			splits.y,
			splits.z,
			_distance_fade_begin_m,
			_distance_fade_end_m,
			GROUND_SHADOW_AMBIENT,
			GROUND_SHADOW_SUN_STRENGTH,
			GROUND_SHADOW_MIN_VISIBILITY,
		]
	)
	_print_shadow_policy_summary(scene_root)

func _print_shadow_policy_summary(scene_root: Node) -> void:
	var stats := {}
	_collect_shadow_policy_stats(scene_root, stats)
	var keys := stats.keys()
	keys.sort()
	for key_variant in keys:
		var key := str(key_variant)
		var counts: Dictionary = stats[key]
		MetrumDebug.log(
			"lighting",
			"shadow_policy %s total=%d visible=%d policy_casts=%d policy_receives=%d off=%d on=%d double_sided=%d shadows_only=%d multimeshes=%d nonempty_multimeshes=%d multimesh_instances=%d max_extra_cull=%.1f"
			% [
				key,
				int(counts.get("total", 0)),
				int(counts.get("visible", 0)),
				int(counts.get("policy_casts", 0)),
				int(counts.get("policy_receives", 0)),
				int(counts.get("off", 0)),
				int(counts.get("on", 0)),
				int(counts.get("double_sided", 0)),
				int(counts.get("shadows_only", 0)),
				int(counts.get("multimeshes", 0)),
				int(counts.get("nonempty_multimeshes", 0)),
				int(counts.get("multimesh_instances", 0)),
				float(counts.get("max_extra_cull", 0.0)),
			]
		)

func _collect_shadow_policy_stats(node: Node, stats: Dictionary) -> void:
	if node is GeometryInstance3D:
		var geometry := node as GeometryInstance3D
		if geometry.has_meta("shadow_policy_role"):
			var category := str(geometry.get_meta("shadow_policy_category", "unregistered"))
			var role := str(geometry.get_meta("shadow_policy_role", "unregistered"))
			var key := "%s/%s" % [category, role]
			if not stats.has(key):
				stats[key] = {
					"total": 0,
					"visible": 0,
					"policy_casts": 0,
					"policy_receives": 0,
					"off": 0,
					"on": 0,
					"double_sided": 0,
					"shadows_only": 0,
					"multimeshes": 0,
					"nonempty_multimeshes": 0,
					"multimesh_instances": 0,
					"max_extra_cull": 0.0,
				}
			var counts: Dictionary = stats[key]
			counts["total"] = int(counts["total"]) + 1
			if geometry.visible:
				counts["visible"] = int(counts["visible"]) + 1
			if bool(geometry.get_meta("shadow_policy_casts", false)):
				counts["policy_casts"] = int(counts["policy_casts"]) + 1
			if bool(geometry.get_meta("shadow_policy_receives", false)):
				counts["policy_receives"] = int(counts["policy_receives"]) + 1
			var cast_label := _shadow_cast_label(geometry.cast_shadow)
			counts[cast_label] = int(counts.get(cast_label, 0)) + 1
			counts["max_extra_cull"] = max(float(counts["max_extra_cull"]), geometry.extra_cull_margin)
			if geometry is MultiMeshInstance3D:
				var mmi := geometry as MultiMeshInstance3D
				counts["multimeshes"] = int(counts["multimeshes"]) + 1
				if mmi.multimesh != null:
					var instance_count := mmi.multimesh.instance_count
					counts["multimesh_instances"] = int(counts["multimesh_instances"]) + instance_count
					if instance_count > 0:
						counts["nonempty_multimeshes"] = int(counts["nonempty_multimeshes"]) + 1
	for child in node.get_children():
		_collect_shadow_policy_stats(child, stats)

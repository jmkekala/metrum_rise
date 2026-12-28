# SPDX-License-Identifier: GPL-3.0-or-later

## The conditions wheel dispatches the scenario index the Rust bridge expects, pins the hours of
## its looks and times, hands both back with Follow clock, Automatic and Live, and opens on C.
extends SceneTree

const ConditionsWheel = preload("res://scripts/ui/conditions_wheel.gd")
const TopMenu = preload("res://scripts/ui/top_menu.gd")
const DayCycleConfig = preload("res://scripts/core/day_cycle.gd")

const Lighting = preload("res://scripts/core/scene_lighting.gd")
const SkyShader = preload("res://scripts/shaders/sky_cloud_cover.gdshader")
const March = preload("res://scripts/shaders/weather_cloud_march.glsl")

class SceneRoot extends Node:
	var hours: Array = []
	var weather: Array = []
	var automatic := true
	var day_choice := ""
	func menu_set_time_of_day(hour: float, choice := "") -> void:
		day_choice = choice
		hours.append(hour)
	func menu_set_weather(index: int) -> void:
		weather.append(index)
		automatic = false
	func menu_set_weather_automatic(enabled: bool) -> void:
		automatic = enabled
	func menu_weather_automatic() -> bool:
		return automatic

var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _open(wheel: ConditionsWheel, category: int) -> void:
	if not wheel.is_open():
		wheel.toggle()
	wheel.back()
	wheel.choose(category)

func _weather_step(light: Lighting, second: float, mode: float, rain := 0.0) -> Vector4:
	var deck := Vector4(10, 20, 1, 2.5)
	var clouds := light._clear_shower(Vector4(rain, 0, 0, mode), deck, second)
	light._apply_rain(rain, second, Vector2.ZERO, Color.WHITE)
	return clouds

func _after_rain() -> void:
	var light := Lighting.new()
	_weather_step(light, 0, 0, 1.0)
	_weather_step(light, 0, 1)
	_expect(light.rain == 0 and light._wet == 1 and Lighting.gutter_fill == 1
		and Lighting.gutter_rain > 0, "wet ground and running drains without rain")
	for second in range(1, 11):
		_weather_step(light, second, 1)
	_weather_step(light, 10, 1)
	_expect(is_equal_approx(light._bow_strength(20), 0.5), "half fade holds on pause")
	for second in range(11, 201):
		_weather_step(light, second, 1)
	_expect(light._wet == 1 and Lighting.gutter_fill == 1, "manual hold")
	_expect(light._bow_strength(8) == 1 and light._bow_strength(40) > 0, "low sun")
	for elevation in [-8, 0, 42, 60]:
		_expect(light._bow_strength(elevation) == 0, "night or high sun")
	for second in range(201, 221):
		_weather_step(light, second, 0)
	_expect(light._wet < 1 and Lighting.gutter_fill < 1 and light._bow_strength(10) == 0, "release")
	_weather_step(light, 221, -1)
	_expect(light._bow_strength(10) == 0, "automatic starts dry")
	_weather_step(light, 222, -1, 0.6)
	light._wet = 0.8
	light._pool = 0.7
	var clouds := _weather_step(light, 223, -1)
	_expect(absf(light._wet - 0.8) < 0.01 and absf(Lighting.gutter_fill - 0.7) < 0.01 and Lighting.gutter_rain > 0,
		"scheduled rain leaves the pools it filled and running drains")
	for second in range(224, 244):
		clouds = _weather_step(light, second, -1)
	_expect(clouds.z < 0.6 and light._bow_strength(10) == 1, "scheduled shower clears")
	for second in range(244, 404):
		clouds = _weather_step(light, second, -1)
	_expect(clouds.z == 1 and light._bow_strength(10) == 0 and Lighting.gutter_rain == 0,
		"scheduled deck returns and runoff stops")
	_expect(light._wet < 0.5 and Lighting.gutter_fill < 0.5, "scheduled pools recede")
	light.free()
	_expect(not SkyShader.get_shader_uniform_list().is_empty(), "sky shader")
	_expect(March.get_spirv().compile_error_compute.is_empty()
		and not March.get_spirv().bytecode_compute.is_empty(), "cloud march shader")

func _run() -> void:
	_after_rain()
	var scene := SceneRoot.new()
	root.add_child(scene)
	var menu := TopMenu.new()
	menu.scene_kind = TopMenu.SCENE_GAMEPLAY
	scene.add_child(menu)
	await process_frame
	var wheel: ConditionsWheel = menu._conditions_wheel
	_expect(wheel != null, "gameplay must carry the conditions wheel")
	if wheel == null:
		quit(1)
		return

	var press := InputEventKey.new()
	press.keycode = KEY_C
	press.pressed = true
	wheel._input(press)
	_expect(wheel.is_open(), "C must open the wheel")
	wheel._input(press)
	_expect(not wheel.is_open(), "C must close the wheel")

	# The weather ring follows the Rust WeatherScenario order after Automatic.
	_expect(ConditionsWheel.weather_scenarios() == [0, 1, 2, 3, 4, 5], "Weather must list every scenario")
	_open(wheel, ConditionsWheel.CATEGORY_WEATHER)
	wheel.choose(4)
	_expect(scene.weather == [3], "Weather > Storm must request scenario 3, got %s" % [scene.weather])
	_expect(scene.hours.is_empty(), "choosing a weather must leave the hour alone")
	_expect(not wheel.is_open(), "choosing an item must close the wheel")
	_open(wheel, ConditionsWheel.CATEGORY_WEATHER)
	_expect(wheel._slice(6).slice(0, 2) == ["After rain", ""], "After rain label alone")
	wheel.choose(6)
	_expect(scene.weather.back() == 5 and scene.hours.is_empty(), "After rain leaves the hour alone")
	_open(wheel, ConditionsWheel.CATEGORY_WEATHER)
	wheel.choose(0)
	_expect(scene.automatic, "Automatic must hand the weather back to the schedule")

	# Time: Follow clock, then the presets in clock order.
	var labels := ConditionsWheel.time_labels()
	_expect(labels.size() == DayCycleConfig.PRESET_HOURS.size(), "Time must list every hour preset")
	for index in range(1, labels.size()):
		_expect(DayCycleConfig.PRESET_HOURS[labels[index - 1]] < DayCycleConfig.PRESET_HOURS[labels[index]],
			"Time must list its hours in clock order")
	_open(wheel, ConditionsWheel.CATEGORY_TIME)
	wheel.choose(1)
	_expect(scene.hours == [DayCycleConfig.PRESET_HOURS[labels[0]]], "a Time item must pin its hour")
	_open(wheel, ConditionsWheel.CATEGORY_TIME)
	wheel.choose(0)
	_expect(scene.hours.back() < 0.0, "Follow clock must release the pinned hour")

	for index in range(ConditionsWheel.LOOK_PRESETS.size()):
		var look: Array = ConditionsWheel.LOOK_PRESETS[index]
		_expect(DayCycleConfig.PRESET_HOURS.has(look[1]), "look %s must name a Time of Day preset" % look[0])
		_expect(look[2] >= 0, "look %s must name a shown weather" % look[0])
		scene.hours.clear()
		scene.weather.clear()
		_open(wheel, ConditionsWheel.CATEGORY_LOOKS)
		wheel.choose(index)
		_expect(scene.day_choice == look[3], "look must dispatch its day choice")
		_expect(scene.hours == [DayCycleConfig.PRESET_HOURS[look[1]]], "look %s must pin its hour" % look[0])
		_expect(scene.weather == [look[2]], "look %s must set its weather" % look[0])
		_expect(wheel._look == index, "look %s must be marked current" % look[0])

	# Live releases both at once.
	if not wheel.is_open():
		wheel.toggle()
	wheel.choose(ConditionsWheel.LIVE_SLICE)
	_expect(scene.hours.back() < 0.0 and scene.automatic, "Live must follow the clock and the schedule")
	_expect(not wheel.is_open(), "Live must close the wheel")
	print("weather_menu_test: %s" % ("PASS" if _failures == 0 else "FAIL"))
	quit(_failures)

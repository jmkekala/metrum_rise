# SPDX-License-Identifier: GPL-3.0-or-later

## The conditions wheel dispatches the scenario index the Rust bridge expects, pins the hours of
## its looks and times, hands both back with Follow clock, Automatic and Live, and opens on C.
extends SceneTree

const ConditionsWheel = preload("res://scripts/ui/conditions_wheel.gd")
const TopMenu = preload("res://scripts/ui/top_menu.gd")
const DayCycleConfig = preload("res://scripts/core/day_cycle.gd")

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

func _run() -> void:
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
	_expect(ConditionsWheel.weather_scenarios() == [0, 1, 2, 3, 4], "Weather must list every scenario")
	_open(wheel, ConditionsWheel.CATEGORY_WEATHER)
	wheel.choose(4)
	_expect(scene.weather == [3], "Weather > Storm must request scenario 3, got %s" % [scene.weather])
	_expect(scene.hours.is_empty(), "choosing a weather must leave the hour alone")
	_expect(not wheel.is_open(), "choosing an item must close the wheel")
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

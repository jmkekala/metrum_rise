# SPDX-License-Identifier: GPL-3.0-or-later

## The conditions wheel: C opens a ring of slices around the screen centre, as a buy menu does.
## The outer ring holds Looks, Time, Weather and Live; the first three open a ring of their items.
## The pointer picks a slice by its direction from the centre alone, a number key picks it
## directly, right click or Backspace goes back a ring, and C or Esc closes the wheel. It only
## forwards choices to the scene root's menu_* hooks: the light and the weather stay owned by
## SceneLighting and the Rust weather schedule.
extends Control

const DayCycleConfig = preload("res://scripts/core/day_cycle.gd")

# Labels in the order of the Rust WeatherScenario indices that set_weather_scenario takes.
const WEATHER_SCENARIOS := ["Clear", "Fair Cumulus", "Overcast", "Storm", "Rain", "After rain"]
# Label, hour preset, weather scenario and optional preview day selection.
const LOOK_PRESETS := [
	["Misty Lake Morning", "Early Morning", 0, "mist"],
	["Fair Summer Midday", "Midday", 1, ""],
	["Golden Hour", "Golden Hour", 1, "sunset"],
	["Midsummer Sunset", "Sunset", 1, "sunset"],
	["Overcast Day", "Midday", 2, ""],
	["Rainy Afternoon", "Afternoon", 4, ""],
	["Storm at Dusk", "Evening", 3, ""],
	["Bright Summer Night", "Midnight", 0, ""],
]

const CATEGORY_LOOKS := 0
const CATEGORY_TIME := 1
const CATEGORY_WEATHER := 2
const OUTER := ["LOOKS", "TIME", "WEATHER", "LIVE"]
const LIVE_SLICE := 3

# Thumbnail skies: zenith, horizon and ground, a hint of each choice rather than a render.
const LOOK_SWATCHES := [
	[Color("a9b9cf"), Color("e8d9c4"), Color("7d8b86")],
	[Color("3f7fd6"), Color("9cc6f0"), Color("3d6b3a")],
	[Color("6f9fd8"), Color("f4c27a"), Color("4a4020")],
	[Color("5a3f86"), Color("e0633a"), Color("1d1410")],
	[Color("8d949b"), Color("b7bcc1"), Color("3e4a3f")],
	[Color("59626b"), Color("848c93"), Color("2c362d")],
	[Color("14181e"), Color("3a424c"), Color("1d2419")],
	[Color("2b3f66"), Color("7d97bd"), Color("141c22")],
]
const HOUR_SWATCHES := {
	"Midnight": [Color("2b3f66"), Color("7d97bd"), Color("141c22")],
	"Early Morning": [Color("a9b9cf"), Color("e8d9c4"), Color("7d8b86")],
	"Morning": [Color("7fa9dc"), Color("d9e6f0"), Color("3d6b3a")],
	"Midday": [Color("3f7fd6"), Color("9cc6f0"), Color("3d6b3a")],
	"Afternoon": [Color("4a86d4"), Color("b9d6ef"), Color("3d6b3a")],
	"Evening": [Color("5f8fcf"), Color("e9c99a"), Color("3a4a2a")],
	"Golden Hour": [Color("6f9fd8"), Color("f4c27a"), Color("4a4020")],
	"Sunset": [Color("5a3f86"), Color("e0633a"), Color("1d1410")],
}
const WEATHER_SWATCHES := [
	[Color("3f7fd6"), Color("a9cff2"), Color("3d6b3a")],
	[Color("3f7fd6"), Color("eef2f6"), Color("3d6b3a")],
	[Color("8d949b"), Color("b7bcc1"), Color("3e4a3f")],
	[Color("14181e"), Color("3a434e"), Color("1d2419")],
	[Color("59626b"), Color("848c93"), Color("2c362d")],
	[Color("397ebe"), Color("f6e5bb"), Color("355458")],
]
const AUTOMATIC_SWATCH := [Color("30363e"), Color("4a525c"), Color("22272e")]

const AMBER := Color("f2a541")
const AMBER_DIM := Color("8a6a3a")
const TEAL := Color("3fb6a8")
const TEAL_DIM := Color("2a7a70")
# Dense enough that white text reads over a white cloud as over a dark forest.
const SLICE_FILL := Color(0.090, 0.098, 0.112, 0.93)
const LIVE_FILL := Color(0.060, 0.130, 0.122, 0.93)
const SLICE_EDGE := Color("2c2f34")
const TEXT := Color("e2e4e7")
const TEXT_DIM := Color("aeb2b8")
# How far the slice under the pointer goes from its fill to its accent.
const HOT_TINT := 0.26
# Radii at a 1000 px short side; the wheel scales with the viewport.
const HUB_RADIUS := 46.0
const RING_RADIUS := 320.0
const LIVE_REACH := 0.8
const SLICE_GAP := 0.004
const ARC_STEPS := 24

var _scene_root: Node
# True while something else owns the keyboard, such as the pause menu or drive mode.
var _blocked: Callable
var _category := -1
var _hover := -1
# The slice each ring shows as current: a look (-1 none), a time (0 follows the clock) and a
# weather (0 automatic).
var _look := -1
var _time := 0
var _weather := 0

## Pins the hour and weather of the look named `label` through `weather` and `pin`, from the
## wheel or a still. Returns the hour, or a negative value for an unknown look.
static func apply_look(label: String, weather: Callable, pin: Callable) -> float:
	for look: Array in LOOK_PRESETS:
		if look[0] == label:
			var hour: float = DayCycleConfig.PRESET_HOURS[look[1]]
			weather.call(look[2])
			pin.call(hour, look[3])
			return hour
	return -1.0

## The Time ring's hour labels in clock order from midnight, after Follow clock.
static func time_labels() -> Array:
	var labels: Array = DayCycleConfig.PRESET_HOURS.keys()
	labels.sort_custom(func(a, b): return DayCycleConfig.PRESET_HOURS[a] < DayCycleConfig.PRESET_HOURS[b])
	return labels

## The Weather ring's scenario indices after Automatic.
static func weather_scenarios() -> Array:
	return range(WEATHER_SCENARIOS.size())

func _init(scene_root: Node = null, blocked := Callable()) -> void:
	_scene_root = scene_root
	_blocked = blocked

func _ready() -> void:
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	# Input arrives through _input so an open wheel takes keys and clicks before the city.
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	visible = false
	resized.connect(queue_redraw)

## Whether the wheel is open.
func is_open() -> bool:
	return visible

## Opens the wheel on its outer ring, reading the schedule's state, or closes it.
func toggle() -> void:
	visible = not visible
	_category = -1
	_hover = -1
	if visible and _scene_root and _scene_root.has_method("menu_weather_automatic") \
			and _scene_root.menu_weather_automatic():
		_weather = 0
	queue_redraw()

## Picks slice `index` of the ring on show: opens a category or applies a choice and closes.
func choose(index: int) -> void:
	if index < 0 or index >= _slice_count():
		return
	if _category < 0:
		if index == LIVE_SLICE:
			_go_live()
			_close()
		else:
			_category = index
			_hover = -1
			queue_redraw()
		return
	match _category:
		CATEGORY_LOOKS:
			_choose_look(index)
		CATEGORY_TIME:
			_choose_time(index)
		CATEGORY_WEATHER:
			_choose_weather(index)
	_close()

## Steps back from an item ring to the outer ring.
func back() -> void:
	_category = -1
	_hover = -1
	queue_redraw()

func _close() -> void:
	visible = false
	_category = -1
	_hover = -1

func _go_live() -> void:
	_look = -1
	_time = 0
	_weather = 0
	_call("menu_set_time_of_day", [-1.0])
	_call("menu_set_weather_automatic", [true])

func _choose_look(index: int) -> void:
	var look: Array = LOOK_PRESETS[index]
	_look = index
	_time = time_labels().find(look[1]) + 1
	_weather = weather_scenarios().find(look[2]) + 1
	if _scene_root:
		apply_look(look[0], _scene_root.menu_set_weather, _scene_root.menu_set_time_of_day)

func _choose_time(index: int) -> void:
	_look = -1
	_time = index
	var hour := -1.0 if index == 0 else float(DayCycleConfig.PRESET_HOURS[time_labels()[index - 1]])
	_call("menu_set_time_of_day", [hour])

func _choose_weather(index: int) -> void:
	_look = -1
	_weather = index
	if index == 0:
		_call("menu_set_weather_automatic", [true])
	else:
		_call("menu_set_weather", [weather_scenarios()[index - 1]])

func _call(method: String, arguments: Array) -> void:
	if _scene_root and _scene_root.has_method(method):
		_scene_root.callv(method, arguments)

func _slice_count() -> int:
	match _category:
		CATEGORY_LOOKS:
			return LOOK_PRESETS.size()
		CATEGORY_TIME:
			return DayCycleConfig.PRESET_HOURS.size() + 1
		CATEGORY_WEATHER:
			return weather_scenarios().size() + 1
	return OUTER.size()

# Name, the line under it, and the thumbnail sky (empty for the outer ring).
func _slice(index: int) -> Array:
	match _category:
		CATEGORY_LOOKS:
			var look: Array = LOOK_PRESETS[index]
			return [look[0], _clock(DayCycleConfig.PRESET_HOURS[look[1]]), LOOK_SWATCHES[index]]
		CATEGORY_TIME:
			if index == 0:
				return ["Follow clock", "", AUTOMATIC_SWATCH]
			var label: String = time_labels()[index - 1]
			return [label, _clock(DayCycleConfig.PRESET_HOURS[label]), HOUR_SWATCHES.get(label, AUTOMATIC_SWATCH)]
		CATEGORY_WEATHER:
			if index == 0:
				return ["Automatic", "", AUTOMATIC_SWATCH]
			var scenario: int = weather_scenarios()[index - 1]
			return [WEATHER_SCENARIOS[scenario], "", WEATHER_SWATCHES[scenario]]
	return [OUTER[index], "", []]

func _is_current(index: int) -> bool:
	match _category:
		CATEGORY_LOOKS:
			return index == _look
		CATEGORY_TIME:
			return index == _time
		CATEGORY_WEATHER:
			return index == _weather
	return index == LIVE_SLICE and _look < 0 and _time == 0 and _weather == 0

static func _clock(hour: float) -> String:
	var minutes := int(round(hour * 60.0))
	return "%02d:%02d" % [(minutes / 60) % 24, minutes % 60]

func _scale() -> float:
	return clampf(minf(size.x, size.y) / 1000.0, 0.6, 2.0)

func _input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo:
		if event.keycode == KEY_C and not event.ctrl_pressed and not event.alt_pressed \
				and not event.meta_pressed and (visible or not _keyboard_taken()):
			toggle()
			get_viewport().set_input_as_handled()
			return
		if not visible:
			return
		if event.keycode == KEY_ESCAPE:
			_close()
		elif event.keycode == KEY_BACKSPACE:
			back()
		elif event.keycode >= KEY_1 and event.keycode <= KEY_9:
			choose(event.keycode - KEY_1)
		get_viewport().set_input_as_handled()
		return
	if not visible:
		return
	if event is InputEventMouseMotion:
		_update_hover(event.position)
	elif event is InputEventMouseButton and event.pressed:
		if event.button_index == MOUSE_BUTTON_LEFT and _hover >= 0:
			choose(_hover)
		elif event.button_index == MOUSE_BUTTON_RIGHT:
			back()
	# Keys the wheel does not use still drive the camera: WASD is polled, not dispatched.
	if event is InputEventMouse or event is InputEventKey:
		get_viewport().set_input_as_handled()

func _keyboard_taken() -> bool:
	if _blocked.is_valid() and _blocked.call():
		return true
	var focus := get_viewport().gui_get_focus_owner()
	return focus is LineEdit or focus is TextEdit or focus is SpinBox

# The pointer's direction from the centre picks the slice, at any distance outside the hub.
func _update_hover(point: Vector2) -> void:
	var offset := point - size * 0.5
	var count := _slice_count()
	var hover := -1
	if offset.length() >= HUB_RADIUS * _scale():
		var angle := fposmod(atan2(offset.x, -offset.y), TAU)
		hover = int(round(angle / (TAU / count))) % count
	if hover != _hover:
		_hover = hover
		queue_redraw()

func _draw() -> void:
	var ui := _scale()
	var centre := size * 0.5
	var font := get_theme_default_font()
	var count := _slice_count()
	var step := TAU / count
	var inner := HUB_RADIUS * ui
	for index in range(count):
		var item := _slice(index)
		var live := _category < 0 and index == LIVE_SLICE
		var outer := RING_RADIUS * ui * (LIVE_REACH if live else 1.0)
		var middle := index * step
		var hot := index == _hover
		var accent := TEAL if live else AMBER
		var edge := accent if hot else ((TEAL_DIM if live else AMBER_DIM) if _is_current(index) else SLICE_EDGE)
		var fill := LIVE_FILL if live else SLICE_FILL
		if hot:
			fill = Color(fill.lerp(accent, HOT_TINT), 0.95)
		var outline := _arc(centre, middle - step * 0.5 + SLICE_GAP, middle + step * 0.5 - SLICE_GAP, inner, outer)
		draw_colored_polygon(outline, fill)
		outline.append(outline[0])
		draw_polyline(outline, edge, 2.0 if hot else 1.0, true)
		var anchor := centre + _direction(middle) * (inner + outer) * 0.56
		var sky: Array = item[2]
		var text_y := anchor.y + 6.0 * ui
		if not sky.is_empty():
			_draw_swatch(Rect2(anchor + Vector2(-44.0, -52.0) * ui, Vector2(88.0, 52.0) * ui), sky)
			text_y = anchor.y + 20.0 * ui
		var name_size := int((13.0 if not sky.is_empty() else 20.0) * ui)
		var name_color := Color.WHITE if hot else (Color("7fd3c8") if live else TEXT)
		_draw_centred(font, item[0], Vector2(anchor.x, text_y), name_size, name_color)
		if not String(item[1]).is_empty():
			_draw_centred(font, item[1], Vector2(anchor.x, text_y + 17.0 * ui), int(11.0 * ui), TEXT_DIM)
		var number := centre + _direction(middle) * (inner + 20.0 * ui)
		_draw_centred(font, str(index + 1), number + Vector2(0.0, 4.0 * ui), int(12.0 * ui),
			accent if hot else TEXT_DIM)
	draw_circle(centre, inner - 6.0 * ui, Color("0e0f12"))
	draw_arc(centre, inner - 6.0 * ui, 0.0, TAU, 48, SLICE_EDGE, 1.0, true)

static func _direction(angle: float) -> Vector2:
	return Vector2(sin(angle), -cos(angle))

# Outer edge from a0 to a1, then the inner edge back, as one closed polygon.
static func _arc(centre: Vector2, a0: float, a1: float, inner: float, outer: float) -> PackedVector2Array:
	var points := PackedVector2Array()
	for step in range(ARC_STEPS + 1):
		points.append(centre + _direction(lerpf(a0, a1, float(step) / ARC_STEPS)) * outer)
	for step in range(ARC_STEPS, -1, -1):
		points.append(centre + _direction(lerpf(a0, a1, float(step) / ARC_STEPS)) * inner)
	return points

# Sky from zenith to horizon over the upper 62 %, then flat ground.
func _draw_swatch(rect: Rect2, sky: Array) -> void:
	var horizon := rect.position.y + rect.size.y * 0.62
	var left := rect.position.x
	var right := rect.end.x
	draw_polygon(PackedVector2Array([rect.position, Vector2(right, rect.position.y), Vector2(right, horizon), Vector2(left, horizon)]),
		PackedColorArray([sky[0], sky[0], sky[1], sky[1]]))
	draw_rect(Rect2(left, horizon, rect.size.x, rect.end.y - horizon), sky[2])

func _draw_centred(font: Font, text: String, baseline: Vector2, font_size: int, color: Color) -> void:
	var width := font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
	draw_string(font, Vector2(baseline.x - width * 0.5, baseline.y), text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, color)

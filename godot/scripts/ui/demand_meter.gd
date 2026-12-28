# SPDX-License-Identifier: GPL-3.0-or-later

## Compact R/C/I demand meter for the gameplay HUD.
##
## Draws each zone's `bar` (0 to 1) of the last hourly assessment. Rust decides what a bar
## measures (`demand/display.rs`) and supplies the project counts and explanations.
extends VBoxContainer

const UIStyle = preload("res://scripts/ui/ui_style.gd")
const Tooltip = preload("res://scripts/ui/hud_tooltip.gd")

## A click opens the city's phone, which lists the reasons behind each bar.
signal pressed

const BAR_ORDER := ["residential", "commercial", "industrial"]
const BAR_COLORS := {
	"residential": UIStyle.ZONE_RESIDENTIAL,
	"commercial": UIStyle.ZONE_COMMERCIAL,
	"industrial": UIStyle.ZONE_INDUSTRIAL,
}

# What each bar measures, as Rust's `demand/display.rs` fills it.
const MEANING := ("What the city lacks, less what is being built. A full bar is a tenth of what it has.\n"
	+ "Residential: homes for families without one and for workers of open jobs.\n"
	+ "Commercial: shops for what residents want to buy and no shop sells.\n"
	+ "Industrial: jobs for adults without work.")

# The hover card's rows: the bar, its name and what a tall one means.
const CARD_ROWS := [
	["residential", "Homes", "for families and workers"],
	["commercial", "Shops", "for what people want to buy"],
	["industrial", "Industry", "for people without a job"],
]

var _chart: Control
var _baseline: ColorRect
var _bars: Dictionary = {}
var _tracks: Array[ColorRect] = []
var _counts: Dictionary = {}
var _details: Dictionary = {}
var _projects := {
	"residential": 0,
	"commercial": 0,
	"industrial": 0,
}
# The share of its track each bar fills, 0 to 1.
var _fills := {
	"residential": 0.0,
	"commercial": 0.0,
	"industrial": 0.0,
}

func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_STOP
	add_theme_constant_override("separation", 6)

	var counts := HBoxContainer.new()
	counts.add_theme_constant_override("separation", 2)
	add_child(counts)
	counts.hide()
	for key in BAR_ORDER:
		var label := Label.new()
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		label.mouse_filter = Control.MOUSE_FILTER_PASS
		label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		UIStyle.set_font_size(label, 12)
		label.add_theme_color_override("font_color", _meter_bar_color(key))
		counts.add_child(label)
		_counts[key] = label

	_chart = Control.new()
	_chart.custom_minimum_size = Vector2(48, 22)
	_chart.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_chart)
	# Empty tracks distinguish a zero assessment from a missing/broken chart.
	for i in range(3):
		var track := ColorRect.new()
		track.color = Color(_meter_bar_color(BAR_ORDER[i]), 0.28)
		_chart.add_child(track)
		_tracks.append(track)
		track.mouse_filter = Control.MOUSE_FILTER_IGNORE
	# The hover says what the bars mean; the reasons (tooltip_text) are on the Tab phone.
	Tooltip.new().attach(self)
	set_meta(Tooltip.CARD_META, _card)
	mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND

	_baseline = ColorRect.new()
	_baseline.color = Color(0.82, 0.86, 0.92, 0.55)
	_baseline.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_chart.add_child(_baseline)

	for key in BAR_ORDER:
		var bar := ColorRect.new()
		bar.color = _meter_bar_color(key)
		bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_chart.add_child(bar)
		_bars[key] = bar

	_chart.resized.connect(_layout_chart)

	_layout_chart()
	_update_tooltip()

# The hover card: each bar's colour, named as on the phone, with what it stands for.
func _card() -> Control:
	var column := VBoxContainer.new()
	column.mouse_filter = Control.MOUSE_FILTER_IGNORE
	column.add_theme_constant_override("separation", int(UIStyle.scaled_px(5)))
	column.custom_minimum_size.x = UIStyle.scaled_px(270)
	column.add_child(Tooltip.heading("What the city needs", "Tab"))
	for bar: Array in CARD_ROWS:
		var row := HBoxContainer.new()
		row.mouse_filter = Control.MOUSE_FILTER_IGNORE
		row.add_theme_constant_override("separation", int(UIStyle.scaled_px(8)))
		column.add_child(row)
		var swatch := ColorRect.new()
		swatch.color = Color(_meter_bar_color(bar[0]), 1.0)
		swatch.custom_minimum_size = Vector2.ONE * UIStyle.scaled_px(11)
		swatch.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		swatch.mouse_filter = Control.MOUSE_FILTER_IGNORE
		row.add_child(swatch)
		var kind := Tooltip.text(row, bar[1], 14, Tooltip.Look.DARK_INK)
		kind.autowrap_mode = TextServer.AUTOWRAP_OFF
		kind.custom_minimum_size.x = UIStyle.scaled_px(62)
		var need := Tooltip.text(row, bar[2], 14, Tooltip.DIM)
		need.add_theme_font_override("font", Tooltip.Look.FontRegular)
		need.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	return column

func _gui_input(event: InputEvent) -> void:
	var click := event as InputEventMouseButton
	if click and click.pressed and click.button_index == MOUSE_BUTTON_LEFT:
		pressed.emit()
		accept_event()

func _get_tooltip(_at_position: Vector2) -> String:
	return ""

func set_growth(growth: Dictionary) -> void:
	for key in BAR_ORDER:
		var entry: Dictionary = growth.get(key, {})
		_projects[key] = maxi(0, int(entry.get("projects", 0)))
		_fills[key] = clampf(float(entry.get("bar", 0.0)), 0.0, 1.0)
		_details[key] = str(entry.get("detail", "Waiting for the next hourly growth assessment."))
	_layout_chart()
	_update_tooltip()

func _layout_chart() -> void:
	if _chart == null or _baseline == null or _bars.size() != BAR_ORDER.size():
		return

	var chart_size := _chart.size
	if chart_size.x <= 0.0 or chart_size.y <= 0.0:
		return

	var baseline_y := chart_size.y - 2.0
	_baseline.position = Vector2(0, baseline_y - 1.0)
	_baseline.size = Vector2(chart_size.x, 2.0)

	var gap := 4.0
	var bar_width := floorf((chart_size.x - gap * float(BAR_ORDER.size() - 1)) / float(BAR_ORDER.size()))
	bar_width = maxf(bar_width, 8.0)
	var used_width := bar_width * float(BAR_ORDER.size()) + gap * float(BAR_ORDER.size() - 1)
	var left := floorf((chart_size.x - used_width) * 0.5)
	var max_height := maxf(1.0, baseline_y - 2.0)

	for i in range(BAR_ORDER.size()):
		var key: String = BAR_ORDER[i]
		var bar: ColorRect = _bars[key]
		var fill: float = _fills[key]
		_tracks[i].position = Vector2(left + float(i) * (bar_width + gap), baseline_y - max_height)
		_tracks[i].size = Vector2(bar_width, max_height)
		bar.visible = fill > 0.0
		var height := max_height * fill
		bar.position = Vector2(left + float(i) * (bar_width + gap), baseline_y - height)
		bar.size = Vector2(bar_width, maxf(1.0, height))

func _update_tooltip() -> void:
	var sections: PackedStringArray = []
	for key in BAR_ORDER:
		var detail := str(_details.get(key, "Waiting for the next hourly growth assessment."))
		sections.append("%s — %d projects\n%s" % [key.capitalize(), int(_projects[key]), detail])
		if _counts.has(key):
			_counts[key].text = "%s %d" % [key.left(1).to_upper(), int(_projects[key])]
			_counts[key].tooltip_text = key.capitalize() + "\n" + detail
	tooltip_text = MEANING + "\n\n" + "\n\n".join(sections)

func _meter_bar_color(key: String) -> Color:
	var base: Color = BAR_COLORS[key]
	return Color(
		lerpf(base.r, 1.0, 0.28),
		lerpf(base.g, 1.0, 0.28),
		lerpf(base.b, 1.0, 0.28),
		1.0
	)

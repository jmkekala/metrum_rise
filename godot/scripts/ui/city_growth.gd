# SPDX-License-Identifier: GPL-3.0-or-later

## Each zone's growth on the city's phone (`city_phone.gd`): its projects, Rust's bar and figures,
## and the notes on what holds it back (`get_growth_overview`).
extends VBoxContainer

const UIStyle = preload("res://scripts/ui/ui_style.gd")
const Tooltip = preload("res://scripts/ui/hud_tooltip.gd")
const CityStatusPanel = preload("res://scripts/ui/city_status_panel.gd")
const ZONES := ["residential", "commercial", "industrial"]
const ZONE_COLORS := {
	"residential": UIStyle.ZONE_RESIDENTIAL,
	"commercial": UIStyle.ZONE_COMMERCIAL,
	"industrial": UIStyle.ZONE_INDUSTRIAL,
}
# Rust's growth figures (`get_growth_overview().figures`) -> icon and hover name. Unknown keys
# still show, with a generic icon and their key as the name.
const FIGURES := {
	"selected": ["selected", "Newly selected"],
	"queued": ["queued", "Queued"],
	"constructing": ["constructing", "Under construction"],
	"housing_needed": ["housing_needed", "Homes needed"],
	"shops_needed": ["commercial", "Shops needed"],
	"jobs_needed": ["job_slots", "Jobs needed for adults without work"],
	"vacant_homes": ["residential", "Vacant homes"],
	"job_slots": ["job_slots", "Open jobs for arrivals"],
	"free_lots": ["free_lots", "Free zoned lots"],
	"candidates": ["candidates", "Buildable sites"],
}
const WARN := UIStyle.SIGN_YELLOW

var _zone_rows: Dictionary = {}

func _ready() -> void:
	add_theme_constant_override("separation", 14)
	for zone in ZONES:
		add_child(_zone_card(zone))

## One entry per zone: `projects`, the `bar` (0 to 1) the HUD meter draws too, `figures` and
## `notes`, as `get_growth_overview` gives.
func set_growth(growth: Dictionary) -> void:
	for zone in ZONES:
		var entry: Dictionary = growth.get(zone, {})
		var row: Dictionary = _zone_rows[zone]
		var projects := maxi(0, int(entry.get("projects", 0)))
		row.count.text = "%d project%s" % [projects, "" if projects == 1 else "s"]
		row.fill.anchor_right = clampf(float(entry.get("bar", 0.0)), 0.0, 1.0)
		# Chips and notes update in place: rebuilding them on every refresh would drop the hover
		# (and its tooltip) of the chip under the mouse while the city runs.
		var chips: Dictionary = row.chip_nodes
		var figures: Dictionary = entry.get("figures", {})
		for key in chips:
			chips[key].visible = figures.has(key)
		for key in figures:
			if not chips.has(key):
				chips[key] = _chip(str(key))
				row.chips.add_child(chips[key])
			_set_chip(chips[key], int(figures[key]))
		# Before the first assessment the only note is "Waiting…", not a warning.
		var notes := PackedStringArray(entry.get("notes", PackedStringArray()))
		var warning := not figures.is_empty()
		if notes != row.notes or warning != row.warning:
			row.notes = notes
			row.warning = warning
			var body: VBoxContainer = row.body
			for child in body.get_children():
				body.remove_child(child)
				child.queue_free()
			for note in notes:
				body.add_child(_note(note, warning))

func _zone_card(zone: String) -> Control:
	var color := Color(ZONE_COLORS[zone], 1.0).lightened(0.3)
	var card := VBoxContainer.new()
	card.add_theme_constant_override("separation", 4)
	var head := HBoxContainer.new()
	head.add_theme_constant_override("separation", 8)
	card.add_child(head)
	head.add_child(_icon(zone, color))
	var title := _label(zone.capitalize(), 14, UIStyle.TEXT_PRIMARY)
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	head.add_child(title)
	var count := _label("0 projects", 12, color)
	head.add_child(count)
	var track := ColorRect.new()
	track.color = Color(color, 0.18)
	track.custom_minimum_size.y = 4
	card.add_child(track)
	var fill := ColorRect.new()
	fill.color = color
	fill.anchor_bottom = 1.0
	fill.anchor_right = 0.0
	track.add_child(fill)
	var chips := HFlowContainer.new()
	chips.add_theme_constant_override("h_separation", 14)
	chips.add_theme_constant_override("v_separation", 4)
	card.add_child(chips)
	var body := VBoxContainer.new()
	body.add_theme_constant_override("separation", 4)
	card.add_child(body)
	_zone_rows[zone] = {
		"count": count, "fill": fill, "chips": chips, "chip_nodes": {}, "body": body,
		"notes": PackedStringArray(), "warning": false,
	}
	return card

# An icon and a count; the hover names the figure.
func _chip(key: String) -> Control:
	var spec: Array = FIGURES.get(key, ["asset", key.capitalize()])
	var chip := HBoxContainer.new()
	chip.add_theme_constant_override("separation", 5)
	chip.mouse_filter = Control.MOUSE_FILTER_STOP
	chip.add_child(_icon(str(spec[0]), UIStyle.TEXT_PRIMARY))
	chip.add_child(_label("0", 13, UIStyle.TEXT_PRIMARY))
	Tooltip.new().attach(chip, str(spec[1]))
	return chip

# Zero dims.
func _set_chip(chip: Control, value: int) -> void:
	var color := UIStyle.TEXT_PRIMARY if value > 0 else UIStyle.TEXT_DIM
	var label: Label = chip.get_child(1)
	label.text = CityStatusPanel.format_count(value)
	label.add_theme_color_override("font_color", color)
	chip.get_child(0).modulate = color

func _note(text: String, warning: bool) -> Control:
	var line := HBoxContainer.new()
	line.add_theme_constant_override("separation", 6)
	if warning:
		var icon := _icon("warning", WARN)
		icon.custom_minimum_size = UIStyle.scaled_vector2(Vector2(14, 14))
		icon.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
		line.add_child(icon)
	var label := _label(text, 12, UIStyle.TEXT_DIM)
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(label)
	return line

func _icon(icon_name: String, tint: Color) -> TextureRect:
	var icon := TextureRect.new()
	icon.texture = load("res://assets/ui/icons/%s.svg" % icon_name)
	icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	icon.custom_minimum_size = UIStyle.scaled_vector2(Vector2(18, 18))
	icon.modulate = tint
	return icon

func _label(text: String, font_size: int, color: Color) -> Label:
	var label := Label.new()
	label.text = text
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UIStyle.set_font_size(label, font_size)
	label.add_theme_color_override("font_color", color)
	return label

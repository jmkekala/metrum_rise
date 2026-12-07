# SPDX-License-Identifier: GPL-3.0-or-later

## The paint tool's controls (`PARCEL-09` part 2): the three gestures, the twelve paint values as
## Rust lists them (`paint_values`: name, colour, icon, stock) and the brush radius, with the last
## preview's and commit's texel counts. A land use without stock is greyed and says so, as the
## zoning palette greys such a profile, and stays paintable. Every change goes to the paint tool,
## which cancels a gesture in progress.
##
## Why a parcel stays empty (round X1, `docs/parcels.md` 19.27): when the pointer rests with no
## gesture, the line asks Rust once for the zoned free parcel under it and shows the reason no
## building of its land use takes it (worded in Rust; nothing for a parcel that can be built), and
## clears when the pointer moves on.
##
## Rust methods called: paint_values(), paint_refusal_at()
extends HBoxContainer

const HudIcons = preload("res://scripts/ui/hud_icons.gd")
const IconChoice = preload("res://scripts/ui/hud_icon_choice.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")
const NO_STOCK_NOTE := "No buildings for this land use in the enabled packs."
const NO_STOCK_INK := Color(0.42, 0.42, 0.42)

var paint_tool: Node3D
var _gestures: IconChoice
var _values: IconChoice
var _radius: SpinBox
var _status: Label
var _reason: Label
## Reasons asked of Rust, one a rest (for tests).
var reason_queries := 0

func _ready() -> void:
	alignment = BoxContainer.ALIGNMENT_CENTER
	add_theme_constant_override("separation", 6)
	_gestures = IconChoice.new()
	_gestures.add_item("brush", "Brush", "Paint a disc under the pointer; roads hold it.")
	_gestures.add_item("fill", "Block fill", "Paint the whole block under the click.")
	_gestures.add_item("road", "Along a road", "Paint a band along the curb nearest the press.")
	_gestures.item_selected.connect(_on_gesture)
	add_child(_gestures)
	add_child(VSeparator.new())
	_values = IconChoice.new()
	for entry in paint_tool.simulation_node.paint_values():
		_values.add_item(str(entry["icon"]), str(entry["name"]), "")
		_show_value(entry)
	_values.item_selected.connect(func(code: int): paint_tool.value = code)
	add_child(_values)
	_radius = SpinBox.new()
	_radius.min_value = 5.0
	_radius.max_value = 100.0
	_radius.step = 5.0
	_radius.suffix = "m"
	_radius.tooltip_text = "Brush radius"
	_radius.custom_minimum_size.x = 100
	UIStyle.set_font_size(_radius, 13)
	_radius.value_changed.connect(func(metres: float): paint_tool.radius_m = metres)
	add_child(_radius)
	_status = Label.new()
	_status.custom_minimum_size.x = 140
	UIStyle.set_font_size(_status, 13)
	add_child(_status)
	_reason = Label.new()
	UIStyle.set_font_size(_reason, 13)
	_reason.visible = false
	add_child(_reason)
	paint_tool.preview_changed.connect(_on_preview)
	paint_tool.committed.connect(_on_committed)
	paint_tool.hover_changed.connect(_on_hover)
	_sync()

## Reads the values' names, icons, colours and stock again: the enabled packs may have changed
## since the controls were made. One bridge call; the palette makes it when it starts the tool.
func refresh_values() -> void:
	for entry in paint_tool.simulation_node.paint_values():
		_show_value(entry)

# One value's tile as Rust lists it; a land use without stock greyed, with the note.
func _show_value(entry: Dictionary) -> void:
	var tile := _values.button(int(entry["code"]))
	var stocked := bool(entry.get("stocked", true))
	tile.text = str(entry["name"])
	tile.tooltip_text = "" if stocked else NO_STOCK_NOTE
	HudIcons.set_icon(tile, str(entry["icon"]))
	HudIcons.tint(tile, entry["color"] if stocked else NO_STOCK_INK)

func _on_gesture(index: int) -> void:
	paint_tool.gesture = index
	_sync()

func _on_preview(preview: Dictionary) -> void:
	if bool(preview.get("active", false)):
		_status.text = "%d texels" % int(preview.get("count", 0))

func _on_committed(texels: int) -> void:
	_status.text = "Refused: the paint changed" if texels < 0 else "Painted %d texels" % texels

# A rest with no gesture: the reason the zoned free parcel there stays empty; null clears it.
func _on_hover(at: Variant) -> void:
	var reason := ""
	if at is Vector2:
		reason_queries += 1
		reason = str(paint_tool.simulation_node.paint_refusal_at(at).get("reason", ""))
	_reason.text = reason
	_reason.visible = reason != ""

## The reason line shown, empty when none.
func reason_text() -> String:
	return _reason.text if _reason.visible else ""

func _sync() -> void:
	_gestures.select(paint_tool.gesture)
	_values.select(paint_tool.value)
	_radius.set_value_no_signal(paint_tool.radius_m)
	_radius.visible = paint_tool.gesture == 0

# SPDX-License-Identifier: GPL-3.0-or-later

## The zoning tool's controls (`PARCEL-09`, round F3): the two controls (Street, Block), the twelve
## values as Rust lists them (`paint_values`: name, colour, icon, stock), and the drag's length
## or the last release's outcome, with Rust's words when it wrote nothing. A land use without
## stock is greyed and says so, as the zoning palette greys such a profile, and stays zonable.
## Every change goes to the zoning tool, which cancels a drag in progress. The tool's face (value
## tiles, the Street and Block tiles, hover, curb lines) is round F4's.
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
var _controls: IconChoice
var _values: IconChoice
var _status: Label
var _reason: Label
## Reasons asked of Rust, one a rest (for tests).
var reason_queries := 0

func _ready() -> void:
	alignment = BoxContainer.ALIGNMENT_CENTER
	add_theme_constant_override("separation", 6)
	_controls = IconChoice.new()
	_controls.add_item("road", "Street", "Drag along a street to zone that stretch; click a parcel to recolour it.")
	_controls.add_item("fill", "Block", "Click inside a block to zone each of its sides.")
	_controls.item_selected.connect(_on_control)
	add_child(_controls)
	add_child(VSeparator.new())
	_values = IconChoice.new()
	for entry in paint_tool.simulation_node.paint_values():
		_values.add_item(str(entry["icon"]), str(entry["name"]), "")
		_show_value(entry)
	_values.item_selected.connect(func(code: int): paint_tool.value = code)
	add_child(_values)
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

func _on_control(index: int) -> void:
	paint_tool.control = index
	_sync()

# The drag's answer: its length while it runs; a refused press's words.
func _on_preview(answer: Dictionary) -> void:
	if bool(answer.get("active", false)):
		var length := float(answer.get("length_m", 0.0))
		_status.text = "%.0f m" % length
		if not bool(answer.get("long_enough", true)) and length > 0.0:
			_status.text += " (at least %.0f m)" % float(answer.get("least_m", 0.0))
	_show_reason(str(answer.get("reason", "")))

func _on_committed(result: Dictionary) -> void:
	var written := int(result.get("written", 0))
	_status.text = "Zoned" if written > 0 else ""
	_show_reason(str(result.get("reason", "")))

# A rest with no gesture: the reason the zoned free parcel there stays empty; null clears it.
func _on_hover(at: Variant) -> void:
	var reason := ""
	if at is Vector2:
		reason_queries += 1
		reason = str(paint_tool.simulation_node.paint_refusal_at(at).get("reason", ""))
	_show_reason(reason)

func _show_reason(reason: String) -> void:
	_reason.text = reason
	_reason.visible = reason != ""

## The reason line shown, empty when none.
func reason_text() -> String:
	return _reason.text if _reason.visible else ""

func _sync() -> void:
	_controls.select(paint_tool.control)
	_values.select(paint_tool.value)

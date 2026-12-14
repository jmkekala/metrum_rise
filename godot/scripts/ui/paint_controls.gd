# SPDX-License-Identifier: GPL-3.0-or-later

## The zoning tool's controls (`PARCEL-09`, rounds F3 and F4, `docs/parcels.md` 20.6): the two
## control tiles (Street, Block) and the eleven values (the nine land uses, keep empty, erase) as
## Rust lists them, in Rust's order, each with its name, colour, icon and one-line
## tooltip (`paint_control_tiles`, `paint_values`), and one status line. A land use without stock
## is greyed (its tooltip says so) and stays zonable. Every change goes to the zoning tool, which
## cancels a drag in progress; the tool keeps the chosen control and value, so they survive
## leaving and entering the tool. These are the Zoning palette's only controls (`PARCEL-12`, round
## p12-X1): the palette holds nothing else.
##
## The status line shows Rust's words as they come: the hover's (the parcel under the pointer and
## its land use, or why a press there takes nothing), the drag's (the value, the stretch's length,
## the least length when it is too short) and the release's (what happened). No word is chosen
## here.
##
## Why a parcel stays empty (round X1, `docs/parcels.md` 19.27): when the pointer rests with no
## gesture, the line asks Rust once for the zoned free parcel under it and shows the reason no
## building of its land use takes it (worded in Rust; nothing for a parcel that can be built), and
## clears when the pointer moves on.
##
## Rust methods called: paint_values(), paint_control_tiles(), paint_refusal_at()
extends HBoxContainer

const HudIcons = preload("res://scripts/ui/hud_icons.gd")
const IconChoice = preload("res://scripts/ui/hud_icon_choice.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")
const NO_STOCK_INK := Color(0.42, 0.42, 0.42)
## The status line's width in pixels.
const STATUS_WIDTH := 360

var paint_tool: Node3D
var _controls: IconChoice
var _values: IconChoice
# The value code of each value tile, in Rust's order.
var _codes: Array[int] = []
var _status: Label
# Whether the status line shows the hover's words (else a drag's or a release's).
var _status_hover := false
var _reason: Label
## Reasons asked of Rust, one a rest (for tests).
var reason_queries := 0

func _ready() -> void:
	alignment = BoxContainer.ALIGNMENT_CENTER
	add_theme_constant_override("separation", 6)
	_controls = IconChoice.new()
	for tile in paint_tool.simulation_node.paint_control_tiles():
		_controls.add_item(str(tile["icon"]), str(tile["name"]), str(tile["tooltip"]))
	_controls.item_selected.connect(_on_control)
	add_child(_controls)
	add_child(VSeparator.new())
	_values = IconChoice.new()
	for entry in paint_tool.simulation_node.paint_values():
		_codes.append(int(entry["code"]))
		_values.add_item(str(entry["icon"]), str(entry["name"]), "")
	refresh_values()
	_values.item_selected.connect(func(index: int): paint_tool.value = _codes[index])
	add_child(_values)
	# A fixed width, the text clipped: Rust's words change with every hover, and a label that
	# grew with them would move the centred tiles under the pointer.
	_status = Label.new()
	_status.custom_minimum_size.x = STATUS_WIDTH
	_status.clip_text = true
	_status.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	UIStyle.set_font_size(_status, 13)
	add_child(_status)
	_reason = Label.new()
	UIStyle.set_font_size(_reason, 13)
	_reason.visible = false
	add_child(_reason)
	paint_tool.preview_changed.connect(_on_preview)
	paint_tool.parcels_previewed.connect(_on_parcels_previewed)
	paint_tool.committed.connect(_on_committed)
	paint_tool.hover_changed.connect(_on_hover)
	paint_tool.hover_drawn.connect(_on_hover_drawn)
	_sync()

## Reads the values' names, icons, colours, tooltips and stock again: the enabled packs may have
## changed since the controls were made. One bridge call; the palette makes it when it starts the
## tool.
func refresh_values() -> void:
	for entry in paint_tool.simulation_node.paint_values():
		var index := _codes.find(int(entry["code"]))
		if index >= 0:
			_show_value(index, entry)
	_sync()

# One value's tile as Rust lists it; a land use without stock greyed.
func _show_value(index: int, entry: Dictionary) -> void:
	var tile := _values.button(index)
	var stocked := bool(entry.get("stocked", true))
	tile.text = str(entry["name"])
	tile.tooltip_text = str(entry.get("tooltip", ""))
	HudIcons.set_icon(tile, str(entry["icon"]))
	HudIcons.tint(tile, entry["color"] if stocked else NO_STOCK_INK)

## The tile of value code `code`, null for a value the tool does not offer.
func value_tile(code: int) -> Button:
	var index := _codes.find(code)
	return _values.button(index) if index >= 0 else null

## The value codes of the tiles, in order.
func value_codes() -> Array[int]:
	return _codes

## The control tile of control code `code` (0 Street, 1 Block).
func control_tile(code: int) -> Button:
	return _controls.button(code)

## The control tiles, Street then Block: the number keys 1 and 2 of Zoning press them. Empty
## until the controls are built.
func number_tiles() -> Array[Button]:
	var tiles: Array[Button] = []
	if _controls != null:
		tiles.append(_controls.button(0))
		tiles.append(_controls.button(1))
	return tiles

## Chooses control `control_code` and value `value_code` as their tiles do (the stills' pointer
## views, `docs/agent_tools.md` "Stills"); a value the tool does not offer is left as it is.
func choose(control_code: int, value_code: int) -> void:
	paint_tool.control = control_code
	if _codes.has(value_code):
		paint_tool.value = value_code
	_sync()

func _on_control(index: int) -> void:
	paint_tool.control = index
	_sync()

# The drag's answer: Rust's status line while it runs; a refused press's words.
func _on_preview(answer: Dictionary) -> void:
	if bool(answer.get("active", false)):
		_set_status(str(answer.get("status", "")), false)
	_show_reason(str(answer.get("reason", "")))

# A drag's preview landed: Rust's status line as that preview left it (why the stretch gives no
# parcel), shown though the pointer has not moved since.
func _on_parcels_previewed(laid: Dictionary) -> void:
	var words := str(laid.get("status", ""))
	if words != "":
		_set_status(words, false)

# The release's line, as Rust words it.
func _on_committed(result: Dictionary) -> void:
	_set_status(str(result.get("line", "")), false)
	_show_reason("")

# The hover's words: the parcel under the pointer and its land use, or why a press there takes
# nothing. A hover with no words clears only the hover's own: a release's line stays until the
# hover has something to say.
func _on_hover_drawn(answer: Dictionary) -> void:
	var words := str(answer.get("status", ""))
	if words != "" or _status_hover:
		_set_status(words, words != "")

func _set_status(words: String, from_hover: bool) -> void:
	_status.text = words
	_status_hover = from_hover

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

## The status line shown: the hover's, the drag's or the last release's words.
func status_text() -> String:
	return _status.text

func _sync() -> void:
	_controls.select(paint_tool.control)
	var index := _codes.find(paint_tool.value)
	if index >= 0:
		_values.select(index)

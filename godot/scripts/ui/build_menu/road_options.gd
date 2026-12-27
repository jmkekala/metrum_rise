# SPDX-License-Identifier: GPL-3.0-or-later

## The strip's road options (`ROAD-112`) in two rows: how a stroke is drawn, whether it carries on
## and keeps an even grade; then what it snaps to, its angle and its length step. The road tool's
## session in Rust owns every value; `sync` reads them all. Shift frees the cursor of all but the
## network while held.
extends VBoxContainer

const Look = preload("res://scripts/ui/build_menu/build_look.gd")
const Choice = preload("res://scripts/ui/build_menu/build_choice.gd")
const Option = preload("res://scripts/ui/build_menu/build_option.gd")
const Stepper = preload("res://scripts/ui/build_menu/build_stepper.gd")

## The road tool's angle lock steps; 0 is free.
const ANGLE_STEPS_DEG := [0, 15, 30, 45, 90]
# The length step offered first: the zoning cell (`WorldConfig`'s zone_cell_m, 10 m).
const LENGTH_STEP_DEFAULT_M := 10.0
## The drawing modes in the tool's order: icon, name, what the clicks do.
const MODES := [
	["straight", "Straight", "Two clicks: start and end."],
	["curve", "Curve", "Three clicks: start, a control point, end. The road follows an exact arc tangent to both legs."],
	["spline", "S-curve", "Four clicks: start, a point it leaves towards, a point it arrives from, end. Two arcs meet tangent to each other."],
	["freeform", "Freeform", "Click the road's points; click the last one again or press Enter to edit. Drag points and handles (Ctrl breaks a joint), then Enter or click elsewhere to build."],
]

var modes := Choice.new()
var continuous := Option.switch("Continuous")
var straight_grade := Option.switch("Bridges and tunnels")
var network_snap := Option.switch("Snap to roads")
var guide_lines := Option.switch("Guide lines")
var angle_step := Choice.new()
var length_step_on := Option.switch("Length step")
var length_step := Stepper.new()

var _road_tool: Node

func _init() -> void:
	add_theme_constant_override("separation", 0)
	for mode: Array in MODES:
		modes.add_item(mode[1], load("res://assets/ui/icons/%s.svg" % mode[0])).explain(mode[2])
	for degrees: int in ANGLE_STEPS_DEG:
		angle_step.add_item("Free" if degrees == 0 else "%d°" % degrees)
	length_step.max_value = 100.0
	length_step.value = LENGTH_STEP_DEFAULT_M
	continuous.explain("Continue each new road in the direction the last one ended.")
	straight_grade.explain("Run the road on a straight grade between its two end heights instead of following the ground: where it passes over the ground it becomes a bridge, through a hill a tunnel. Drag an end's height handle (or PageUp/PageDown) to raise or lower it.", "T")
	network_snap.explain("Snap to road junctions, ends and centrelines.")
	guide_lines.explain("Snap to the extensions of dead ends, square to nearby junctions and to the stroke's start.")
	length_step_on.explain("Round the stroke's length to steps. Shift draws free.")
	var angle := Label.new()
	angle.text = "Angle"
	for row: Array in [[modes, continuous, straight_grade],
			[network_snap, guide_lines, angle, angle_step, length_step_on, length_step]]:
		var line := HBoxContainer.new()
		line.add_theme_constant_override("separation", 6)
		for control: Control in row:
			line.add_child(control)
		add_child(line)

## Wires the options to `road_tool` and shows its values.
func setup(road_tool: Node) -> void:
	_road_tool = road_tool
	modes.item_selected.connect(func(mode: int) -> void: road_tool.draw_mode = mode)
	continuous.toggled.connect(func(on: bool) -> void: road_tool.set_option("continuous", on))
	straight_grade.toggled.connect(func(on: bool) -> void: road_tool.set_straight_grade(on))
	network_snap.toggled.connect(func(on: bool) -> void: road_tool.set_option("network_snap", on))
	guide_lines.toggled.connect(func(on: bool) -> void: road_tool.set_option("guide_lines", on))
	angle_step.item_selected.connect(func(index: int) -> void:
		road_tool.set_option("angle_step_deg", float(ANGLE_STEPS_DEG[index])))
	length_step_on.toggled.connect(func(_on: bool) -> void: _send_length_step())
	length_step.value_changed.connect(func(_value: float) -> void: _send_length_step())
	road_tool.straight_grade_toggled.connect(func(on: bool) -> void: _show(straight_grade, on))
	sync()

## Shows the values the road tool has now.
func sync() -> void:
	var intent: Dictionary = _road_tool.intent()
	modes.select(_road_tool.draw_mode)
	_show(continuous, intent.get("continuous", false))
	_show(straight_grade, intent.get("straight_grade", false))
	_show(network_snap, intent.get("network_snap", true))
	_show(guide_lines, intent.get("guide_lines", true))
	angle_step.select(maxi(ANGLE_STEPS_DEG.find(int(intent.get("angle_step_deg", 0.0))), 0))
	var step: float = intent.get("length_step_m", 0.0)
	_show(length_step_on, step > 0.0)
	if step > 0.0:
		length_step.value = step
	length_step.editable = step > 0.0

func _show(option: Button, on: bool) -> void:
	option.set_pressed_no_signal(on)
	option.queue_redraw()

func _send_length_step() -> void:
	length_step.editable = length_step_on.button_pressed
	_road_tool.set_option("length_step_m", length_step.value if length_step_on.button_pressed else 0.0)

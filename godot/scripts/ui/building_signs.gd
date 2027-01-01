# SPDX-License-Identifier: GPL-3.0-or-later

## Signs over buildings with a trouble that lasts, for now only garbage left beside the bins
## (docs/ui.md "Signs over buildings"). Which buildings comes from the simulation; `SignBoard` in
## Rust groups the signs and draws them below this control; this layer asks, says when they show and
## answers clicks. O(1) a frame here.
##
## Rust methods called: SimulationNode get_building_signs(); SignBoard set_look(), set_rows(),
## frame(), pick(), clear_items()
class_name BuildingSigns
extends Control

const Icon := preload("res://assets/ui/icons/bin_overfull.svg")
const UIStyle := preload("res://scripts/ui/ui_style.gd")
const FontBold := preload("res://assets/ui/fonts/OpenSans_SemiCondensed-Bold.ttf")

## A building gets its sign once garbage has lain there so long.
const MIN_DAYS := 2
const ASK_S := 1.0
const SIZE := 32.0
const NUMBER_SIZE := 14
const INK := Color("15191b")
# The least and most a click on a group frames.
const FRAME_M := Vector2(45.0, 600.0)
# The light falls to so much from this sun elevation to that.
const NIGHT := 0.72
const DUSK_DEG := 4.0
const DARK_DEG := -6.0

var simulation_node: Node
var input_manager: Node

var board := SignBoard.new()
# A sign's width on the screen, for the look the board has.
var _size := 0.0
var _ask_wait := 0.0


func _ready() -> void:
	set_anchors_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_process(simulation_node.has_method("get_building_signs"))


func _exit_tree() -> void:
	board.clear_items()
	_size = 0.0


## Opens the card of the building whose sign is at `point`, or goes to a group's. Whether one was.
func click(point: Vector2) -> bool:
	var camera := get_viewport().get_camera_3d()
	if not visible or camera == null:
		return false
	var found: Dictionary = board.pick(point)
	if found.is_empty():
		return false
	if int(found.count) == 1:
		input_manager.building_inspector.try_inspect(found.at, point, false, false)
	else:
		camera.focus_on(found.at, clampf(found.reach, FRAME_M.x, FRAME_M.y))
	return true


func _process(delta: float) -> void:
	visible = _is_shown()
	if not visible:
		return
	_ask_wait -= delta
	if _ask_wait <= 0.0:
		_ask()
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return
	if UIStyle.scaled_px(SIZE) != _size:
		_set_look()
	var light := lerpf(NIGHT, 1.0, smoothstep(DARK_DEG, DUSK_DEG, SceneLighting.current_sun_elevation_deg))
	board.frame(camera, get_viewport_rect().size, _size, light, delta)


func _set_look() -> void:
	_size = UIStyle.scaled_px(SIZE)
	var line := UIStyle.scaled_px(1.5)
	var plate := StyleBoxFlat.new()
	plate.bg_color = UIStyle.SIGN_YELLOW
	plate.border_color = INK
	plate.set_border_width_all(int(line))
	plate.set_corner_radius_all(int(UIStyle.scaled_px(4.0)))
	board.set_look(get_canvas_item(), Icon, FontBold, plate, INK, line, UIStyle.scaled_font_size(NUMBER_SIZE))


# With nothing being built, and the city's windows on the screen: they go while the player drives.
func _is_shown() -> bool:
	var ui := input_manager.get_node_or_null("../MainUI") as CanvasLayer
	return (ui == null or ui.visible) and not UIStyle.is_game_covered(get_tree()) \
		and input_manager.current_tool in [input_manager.Tool.NONE, input_manager.Tool.SELECT, input_manager.Tool.AGENT]


func _ask() -> void:
	var answer: Variant = simulation_node.get_building_signs(MIN_DAYS)
	# While the simulation is busy the signs stay as they are.
	if answer is bool:
		return
	_ask_wait = ASK_S
	board.set_rows(answer)

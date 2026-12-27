# SPDX-License-Identifier: GPL-3.0-or-later

## The medical helicopter while nobody plays it (docs/vehicles.md "On the hospital's roof"): it stands
## on the hospital's pad with its rotor still. A view only: the city's simulation knows nothing of it.
## It is gone while the player flies.
##
## Rust methods called: get_nearest_hospital()
extends Node3D

const DriveMode := preload("res://scripts/tools/drive_mode.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const HelicopterBody := preload("res://scripts/tools/helicopter_body.gd")

# How often a city without a pad is asked again, and one with a pad whether it still stands.
const ASK_S := 5.0
const MEDICAL := 3

var simulation_node: Node
var drive_mode: DriveMode
var body: HelicopterBody

var _pad := Vector3.INF
var _until_asked := 0.0


func _process(delta: float) -> void:
	step(delta)


## One frame.
func step(delta: float) -> void:
	if drive_mode != null and (drive_mode.wants_sky() or not drive_mode.input_manager.is_world_ready()):
		end()
		return
	_until_asked -= delta
	if _until_asked <= 0.0:
		_until_asked = ASK_S
		_ask_for_pad()


func is_standing() -> bool:
	return body != null and body.visible


## Takes the helicopter away, as for another world; it is back on its pad when the city has one.
func end() -> void:
	_until_asked = 0.0
	if body != null:
		body.visible = false


func _ask_for_pad() -> void:
	var near := _pad if _pad.is_finite() else Vector3.ZERO
	var hospital: Variant = simulation_node.get_nearest_hospital(near)
	if not hospital is Dictionary:
		return
	var pads: PackedVector3Array = hospital.get("pads", PackedVector3Array())
	if pads.is_empty():
		if body != null:
			body.visible = false
		return
	if is_standing() and pads[0].distance_to(_pad) < 1.0:
		return
	_pad = pads[0]
	_stand_on_pad()


func _stand_on_pad() -> void:
	if body == null:
		body = HelicopterBody.new(simulation_node, DriveObstacles.new())
		add_child(body)
		body.wear(MEDICAL)
		body.draw_far_levels()
	body.stand(_pad, 0.0)
	body.running = false
	body.seat_pilot(false)
	body.visible = true

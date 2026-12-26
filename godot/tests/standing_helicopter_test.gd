# SPDX-License-Identifier: GPL-3.0-or-later

## The medical helicopter that nobody plays (docs/vehicles.md "On the hospital's roof"): it stands on
## its pad, stays there, and is gone without a hospital.
extends SceneTree

const StandingHelicopter := preload("res://scripts/tools/standing_helicopter.gd")
const PAD := Vector3(0.0, 27.0, 0.0)

var failures := 0


class City extends Node:
	var pads := PackedVector3Array([PAD, PAD + Vector3(9.0, 0.0, 0.0)])
	# A tower with the pad on top.
	func get_world_surface_height(at: Vector2) -> float: return PAD.y if at.length() < 14.0 else 0.0
	func get_surface_below(at: Vector2, from_y: float) -> float:
		var top := get_world_surface_height(at)
		return top if top <= from_y else NAN
	func get_camera_water_surface_at(_at: Vector2) -> float: return NAN
	func get_terrain_world_size() -> Vector2: return Vector2(4000.0, 4000.0)
	func get_drive_ground(_at: Vector3) -> String: return "meadow"
	func get_nearest_hospital(_near: Vector3) -> Variant:
		return {} if pads.is_empty() else {"stop": PAD, "pads": pads}


func _initialize() -> void:
	call_deferred("_run")


func expect(value: bool, message: String) -> void:
	if not value:
		failures += 1
		push_error(message)


func _run() -> void:
	var city := City.new()
	root.add_child(city)
	var helicopter := StandingHelicopter.new()
	helicopter.simulation_node = city
	root.add_child(helicopter)
	helicopter.set_process(false)
	helicopter.step(0.1)
	expect(helicopter.is_standing(), "it stands on the hospital from the start")
	for i in 600:
		helicopter.step(1.0)
	expect(helicopter.is_standing() and helicopter.body.at.distance_to(PAD) < 0.2, "and stays there (%s)" % helicopter.body.at)
	expect(helicopter.body.rotor == 0.0, "with its rotor still")
	helicopter.end()
	expect(not helicopter.is_standing(), "it makes way for the player's")
	helicopter.step(0.1)
	expect(helicopter.is_standing(), "and is back after")
	city.pads = PackedVector3Array()
	for i in 10:
		helicopter.step(1.0)
	expect(not helicopter.is_standing(), "without the hospital it is gone")
	helicopter.free()
	print("standing_helicopter_test: %s" % ("PASS" if failures == 0 else "FAIL"))
	quit(1 if failures > 0 else 0)

# SPDX-License-Identifier: GPL-3.0-or-later

## The street's leaves are counted by the square metre as they are laid and let go of (`street_litter.gd`).
extends SceneTree

const Litter := preload("res://scripts/tools/street_litter.gd")


class City extends RefCounted:
	func get_edge_geometry_3d(edge: int) -> PackedVector3Array:
		return PackedVector3Array([Vector3(0, 0, 0), Vector3(60, 0, 0)]) if edge == 0 else PackedVector3Array()
	func get_edge_nodes(edge: int) -> PackedInt32Array:
		return PackedInt32Array([0, 1]) if edge == 0 else PackedInt32Array()
	func get_edge_class(_edge: int) -> int: return 0
	func get_edge_width(_edge: int) -> float: return 7.0
	func get_edge_cross_section(_edge: int) -> Dictionary: return {}
	func get_paved_lot(points: PackedVector2Array, _beside: float) -> PackedVector2Array:
		var lie := PackedVector2Array()
		lie.resize(points.size())
		lie.fill(Vector2(NAN, 0.0))
		return lie


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var failures := 0
	var litter := Litter.new(City.new())
	root.add_child(litter)
	for i in 400:
		litter.follow(Vector3(30, 0, 0))
	var kerb := 0
	var middle := 0
	for x in range(10, 50):
		kerb += litter.leaves_at(Vector2(x + 0.5, 3.4)) + litter.leaves_at(Vector2(x + 0.5, -3.4))
		middle += litter.leaves_at(Vector2(x + 0.5, 0.5)) + litter.leaves_at(Vector2(x + 0.5, -0.5))
	if kerb < 100 or middle * 4 > kerb:
		failures += 1
		printerr("FAIL leaves by the kerb %d, in the middle %d" % [kerb, middle])
	litter.follow(Vector3(3000, 0, 0))
	if not litter._leaves.is_empty():
		failures += 1
		printerr("FAIL leaves counted after the street is let go of")
	litter.queue_free()
	await process_frame
	print("street_litter_test: ", "PASS" if failures == 0 else "FAIL")
	quit(failures)

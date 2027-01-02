# SPDX-License-Identifier: GPL-3.0-or-later

## The streets' leaves are drawn and counted as they are laid, and go with their street; a busy
## simulation is asked again (`street_litter.gd`). Where the pieces lie is tested in Rust (`litter_field.rs`).
extends SceneTree

const Litter := preload("res://scripts/tools/street_litter.gd")


class City extends RefCounted:
	var busy := false
	var roads := 0
	func get_network_render_generation() -> int: return roads
	func get_streets_near(at: Vector3, _radius: float) -> Variant:
		if busy:
			return false
		var line := PackedVector3Array([Vector3(0, 0, 0), Vector3(60, 0, 0)]) if at.x < 1000.0 else PackedVector3Array()
		return {"ids": PackedInt32Array([0]) if line else PackedInt32Array(), "counts": PackedInt32Array([2]) if line else PackedInt32Array(),
			"points": line, "widths": PackedVector3Array([Vector3(7.0, 2.5, 0.0)]) if line else PackedVector3Array()}
	func get_paved_lot(points: PackedVector2Array, _beside: float) -> PackedVector2Array:
		var lie := PackedVector2Array()
		lie.resize(points.size())
		lie.fill(Vector2(NAN, 0.0))
		return lie


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var failures: Array[String] = []
	var expect := func(holds: bool, what: String) -> void:
		if not holds:
			failures.append(what)
	var city := City.new()
	var litter := Litter.new(city)
	root.add_child(litter)
	city.busy = true
	litter.follow(Vector3(30, 0, 0))
	expect.call(litter.get_child_count() == 0, "a busy simulation gives no street")
	city.busy = false
	for i in 400:
		litter.follow(Vector3(30, 0, 0))
	expect.call(litter.get_child_count() == 2, "%d stretches of one street" % litter.get_child_count())
	var kerb := 0
	for x in range(10, 50):
		kerb += litter.leaves_at(Vector2(x + 0.5, 3.4)) + litter.leaves_at(Vector2(x + 0.5, -3.4))
	expect.call(kerb > 100, "%d leaves by the kerb" % kerb)
	var pieces: MultiMesh = (litter.get_child(0) as MultiMeshInstance3D).multimesh
	expect.call(pieces.instance_count > 300 and pieces.buffer.size() == pieces.instance_count * 20, "the buffer fits its draw")
	city.roads = 1
	city.busy = true
	litter.follow(Vector3(30, 0, 0))
	await process_frame
	expect.call(litter.get_child_count() == 2, "the litter stays while the simulation is busy")
	city.busy = false
	litter.follow(Vector3(30, 0, 0))
	await process_frame
	expect.call(litter.get_child_count() == 1, "a changed road lays its streets anew")
	litter.follow(Vector3(3000, 0, 0))
	await process_frame
	expect.call(litter.get_child_count() == 0 and litter._field.metres_with_leaves() == 0, "leaves go with their street")
	litter.queue_free()
	await process_frame
	for what in failures:
		printerr("FAIL ", what)
	print("street_litter_test: ", "PASS" if failures.is_empty() else "FAIL")
	quit(mini(failures.size(), 1))

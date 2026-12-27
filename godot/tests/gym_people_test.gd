# SPDX-License-Identifier: GPL-3.0-or-later
extends SceneTree

const GymPeople := preload("res://scripts/renderers/gym_people.gd")
const SceneLighting := preload("res://scripts/core/scene_lighting.gd")


## A city with one gym at the origin, turned about.
class City:
	extends Node
	var is_busy := false
	var is_there := true

	func get_buildings_near(near: Vector3, radius_m: float, _assets: PackedStringArray) -> Variant:
		if is_busy:
			return false
		if not is_there or near.length() > radius_m:
			return []
		return [{"key": 7, "asset": 0, "pose": PackedFloat32Array([-1, 0, 0, 0, 0, 1, 0, 2, 0, 0, -1, 0])}]


var failures := 0


func expect(ok: bool, what: String) -> void:
	if not ok:
		failures += 1
		printerr("FAIL " + what)


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	for hour in 24:
		var at_work := 0
		for place in 3:
			at_work += int(GymPeople.who(7, place, hour) >= 0)
			expect(GymPeople.who(7, place, hour) == GymPeople.who(7, place, hour), "the same people within the hour")
		if hour < 6 or hour == 23:
			expect(at_work == 0, "nobody walks at %d" % hour)
		else:
			expect(at_work >= 1, "somebody walks at %d" % hour)
	expect(GymPeople.who(7, 0, 17) != GymPeople.who(8, 0, 17), "another gym has other people")

	var city := City.new()
	root.add_child(city)
	var camera := Camera3D.new()
	root.add_child(camera)
	camera.current = true
	camera.global_position = Vector3(0, 2, -20)
	var people := GymPeople.new(city)
	root.add_child(people)
	SceneLighting.current_hour = 17.5
	people._process(1.0)
	expect(people.count() == 3, "a full gym after work: %d" % people.count())
	var walker: Object = people._walkers.values()[0]
	expect(walker.figure.position.is_equal_approx(Vector3(-GymPeople.TREADMILLS[0].x, 2.25, -GymPeople.TREADMILLS[0].z)),
		"they stand on the belts of a turned gym: %s" % walker.figure.position)
	expect(walker.figure.basis.z.dot(Vector3(0, 0, -1)) > 0.99, "facing the windows")
	var before: float = walker.phase
	people._process(0.1)
	expect(is_equal_approx(fposmod(walker.phase - before, 1.0) * walker.figure.stride_m(1.0, 0.0), walker.speed_mps * 0.1),
		"the legs go as fast as the belt")
	city.is_busy = true
	people._process(1.0)
	expect(people.count() == 3, "they stay while the simulation is busy")
	city.is_busy = false
	SceneLighting.current_hour = 2.0
	people._process(1.0)
	expect(people.count() == 0, "nobody in the small hours")
	SceneLighting.current_hour = 17.5
	people._process(1.0)
	camera.global_position = Vector3(0, 2, -300)
	people._process(1.0)
	expect(people.count() == 0, "nobody is drawn far off")
	camera.global_position = Vector3(0, 2, -20)
	people._process(1.0)
	city.is_there = false
	people._process(1.0)
	expect(people.count() == 0, "gone with the gym")
	await process_frame
	expect(people.get_child_count() == 0, "and freed")
	SceneLighting.current_hour = 12.0
	print("gym_people_test: ", "OK" if failures == 0 else "FAIL (%d)" % failures)
	quit(failures)

# SPDX-License-Identifier: GPL-3.0-or-later
extends SceneTree

const CarDirt := preload("res://scripts/tools/car_dirt.gd")

var failures := 0


func expect(ok: bool, what: String) -> void:
	if not ok:
		failures += 1
		printerr("FAIL " + what)


func drive(ground: String, metres: float) -> float:
	var dirt := CarDirt.new()
	for i in 100:
		dirt.roll("car", ground, metres / 100.0)
	return dirt.level("car")


func _init() -> void:
	expect(drive("road", 1000.0) < 0.25, "a kilometre of road hardly shows")
	expect(drive("meadow", 60.0) > 0.6, "a meadow dirties a car in seconds")
	expect(drive("mesic_forest", 12.0) > 0.95, "a forest covers it at once")
	expect(drive("beach", 35.0) > 0.95, "so does a beach")
	expect(drive("road", 100000.0) <= 0.45, "road dust has its limit")
	var dirt := CarDirt.new()
	dirt.roll("car", "mesic_forest", 30.0)
	dirt.roll("car", "road", 5000.0)
	expect(is_equal_approx(dirt.level("car"), 1.0), "driving on roads cleans nothing")
	expect(dirt.level("van") < 0.2, "each vehicle has its own")
	dirt.wash("car", 1.0)
	expect(dirt.level("car") == 0.0, "a wash cleans it")
	var swept := CarDirt.new()
	var filthy := CarDirt.new()
	swept.roll("car", "road", 1000.0, 0.0)
	dirt.roll("van", "road", 1000.0)
	filthy.roll("car", "road", 1000.0, 1.0)
	expect(swept.level("car") < dirt.level("van") and dirt.level("van") < filthy.level("car"), "a dirty street soils it faster")
	filthy.keep()
	var next_day := CarDirt.new()
	next_day.recall()
	expect(is_equal_approx(next_day.level("car"), filthy.level("car")) and next_day.tint("car") == filthy.tint("car"), "it is as dirty the next day")
	print("car_dirt_test: ", "OK" if failures == 0 else "FAIL (%d)" % failures)
	quit(failures)

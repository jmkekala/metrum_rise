# SPDX-License-Identifier: GPL-3.0-or-later

## The doors of what the player drives are heard once as they open and once as they fall to, the lorry's
## shutter as it starts down, each door by itself, and every sound they ask for is shipped.
extends SceneTree

const DriveSounds := preload("res://scripts/audio/drive_sounds.gd")


class Doors:
	extends DriveSounds
	var heard: Array[String] = []

	func _door_shot(name: String) -> void:
		heard.append(name)


var failures := 0


func expect(ok: bool, what: String) -> void:
	if not ok:
		failures += 1
		printerr("FAIL " + what)


func _initialize() -> void:
	var sounds := Doors.new()
	for open: float in [0.0, 0.3, 1.0, 1.0, 0.5, 0.04, 0.0, 0.0]:
		sounds.door("driver", "door_van", open)
	expect(", ".join(sounds.heard) == ", ".join(["door_van_open", "door_van_close"]), "once each way: %s" % [sounds.heard])
	sounds.heard.clear()
	for open: float in [0.5, 1.0, 0.9]:
		sounds.door("shutter", "shutter", open)
	expect(", ".join(sounds.heard) == ", ".join(["shutter_open", "shutter_close"]), "the shutter rolls down from the start: %s" % [sounds.heard])
	sounds.heard.clear()
	sounds.door("left", "door_car", 0.5)
	sounds.door("right", "door_car", 0.5)
	expect(sounds.heard.size() == 2, "two doors, two sounds")
	sounds.heard.clear()
	sounds.forget_doors()
	sounds.door("left", "door_car", 0.0)
	expect(sounds.heard.is_empty(), "a vehicle swapped for another shuts nothing")
	sounds.free()
	for name: String in ["door_car", "door_van", "door_truck", "door_sweeper", "door_heli", "door_rear", "shutter"]:
		for way: String in ["_open", "_close"]:
			var folder := "res://assets/sounds/world/drive/" + name + way
			expect(FileAccess.file_exists(folder + "/event.cfg") and FileAccess.file_exists(folder + "/" + name + way + "_3.wav"), folder + " is shipped")
	print("drive_doors_sound_test: ", "OK" if failures == 0 else "FAIL (%d)" % failures)
	quit(failures)

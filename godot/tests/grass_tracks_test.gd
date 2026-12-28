# SPDX-License-Identifier: GPL-3.0-or-later

## The map of plants the driven car pressed down (grass_tracks.gd).
extends SceneTree

const GrassTracks := preload("res://scripts/tools/grass_tracks.gd")

var failures := 0


func expect(value: bool, message: String) -> void:
	if not value:
		failures += 1
		push_error("grass_tracks_test: " + message)


func _initialize() -> void:
	var tracks := GrassTracks.new()
	var half := Vector2(0.9, 2.2)
	for i in 41:
		tracks.roll(0.02, Vector2(-0.5, 100.0 - i), Vector2(0, -1), half, 1.3, 1.5, true)
	expect(tracks.pressed_at(Vector2(0.25, 80.0)).x > 0.9, "a wheel must leave the plants flat")
	expect(tracks.pressed_at(Vector2(-0.5, 80.0)).x > 0.3, "between the wheels they are bent")
	expect(tracks.pressed_at(Vector2(1.5, 80.0)).x == 0.0, "beside the car they stand")
	expect(tracks.pressed_at(Vector2(0.25, 60.0)).x == 0.0, "ahead of the rear axle nothing is rolled yet")
	expect(tracks.pressed_at(Vector2(0.25, 99.0)).y < tracks.pressed_at(Vector2(0.25, 70.0)).y, "the track keeps its age")
	# The map repeats every 64 m: driving on must not bring the old track up ahead.
	for i in 50:
		tracks.roll(0.02, Vector2(-0.5, 60.0 - i), Vector2(0, -1), half, 1.3, 1.5, false)
	expect(tracks.pressed_at(Vector2(0.25, 26.0)).x == 0.0, "a track left a map's width behind is forgotten")
	# A hull lays over all it runs through, hardest in its middle, and pushes it outward.
	var hull := GrassTracks.new()
	for i in 41:
		hull.run_over(0.02, Vector2(0.0, 100.0 - i), Vector2(0, -1), Vector2(0.6, 1.6), 99.8, true)
	var middle := hull.pressed_at(Vector2(0.1, 80.0)).x
	expect(middle > 0.8, "a hull must lay the reeds over: %.2f" % middle)
	expect(hull.pressed_at(Vector2(0.8, 80.0)).x < middle, "less at its side")
	expect(hull.pressed_at(Vector2(1.6, 80.0)).x == 0.0, "and not beyond it")
	var way := [0.0, 0.0]
	for side in 2:
		var pixel := hull._image.get_pixelv(GrassTracks._wrapped(Vector2i((Vector2(0.6 if side else -0.6, 80.0) / GrassTracks.CELL_M).floor())))
		way[side] = Vector2.from_angle(floorf(pixel.g) * TAU / 64.0).x
	expect(way[0] < -0.1 and way[1] > 0.1, "outward on both sides: %.2f, %.2f" % way)
	print("grass_tracks_test ", "OK" if failures == 0 else "%d FAILED" % failures)
	quit(failures)

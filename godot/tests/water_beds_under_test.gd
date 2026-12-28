# SPDX-License-Identifier: GPL-3.0-or-later

## What a hull runs through in the lake's beds (understory_floor.gd beds_under).
extends SceneTree

const UnderstoryFloor := preload("res://scripts/renderers/understory_floor.gd")

var _failed := 0


func _expect(value: bool, message: String) -> void:
	if not value:
		_failed += 1
		push_error("water_beds_under_test: " + message)


func _grid(reed: int, lily: int) -> Dictionary:
	var reeds := PackedByteArray()
	reeds.resize(16)
	reeds.fill(reed)
	var lilies := PackedByteArray()
	lilies.resize(16)
	lilies.fill(lily)
	return {"width": 4, "height": 4, "texel_m": 8.0, "origin": Vector2(-16.0, -16.0), "reed": reeds, "lily": lilies}


func _initialize() -> void:
	var half := Vector2(0.6, 1.6)
	_expect(UnderstoryFloor.beds_under({}, Vector2.ZERO, Vector2.UP, half) == Vector2.ZERO, "nothing is known of no water")
	_expect(UnderstoryFloor.beds_under(_grid(0, 0), Vector2.ZERO, Vector2.UP, half) == Vector2.ZERO, "open water holds nothing")
	var most := Vector2.ZERO
	for i in 12:
		var at := Vector2(i - 6.0, i * 0.5)
		most.x = maxf(most.x, UnderstoryFloor.beds_under(_grid(255, 0), at, Vector2.UP, half).x)
		most.y = maxf(most.y, UnderstoryFloor.beds_under(_grid(0, 255), at, Vector2.UP, half).y)
	_expect(most.x > 0.5 and most.x <= 1.0, "a stand of reeds is felt: %.2f" % most.x)
	_expect(most.y > 0.2 and most.y <= 1.0, "and pads: %.2f" % most.y)
	print("water_beds_under_test ", "OK" if _failed == 0 else "%d FAILED" % _failed)
	quit(_failed)

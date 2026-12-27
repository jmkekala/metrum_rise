# SPDX-License-Identifier: GPL-3.0-or-later

## Sand before a construction site: it grows with the building, thins out away from the gate, goes where
## it is swept, and what a finished site left fades over a day.
extends SceneTree

const StreetSweeper := preload("res://scripts/tools/street_sweeper.gd")

var _failed := 0


class City:
	extends Node
	var rows := PackedFloat32Array()
	var day := 3.0

	func get_site_mouths(_near: Vector3, _reach: float) -> PackedFloat32Array:
		return rows

	func get_current_day() -> int:
		return int(day)

	func get_day_fraction() -> float:
		return day - int(day)


func _init() -> void:
	_run.call_deferred()


func _run() -> void:
	var city := City.new()
	root.add_child(city)
	var sweeper := StreetSweeper.new(city)
	root.add_child(sweeper)
	sweeper.dirt = 0.0
	var gate := Vector2(1.0, 4.0)
	var look := func() -> float:
		sweeper.sand.follow(1.0, Vector3.ZERO)
		return sweeper.dirt_at(gate)
	city.rows = PackedFloat32Array([0.0, 0.0, 0.0, 1.0, 0.0])
	_expect(look.call() == 0.0, "nothing at first")
	city.rows[4] = 0.3
	var some: float = look.call()
	city.rows[4] = 0.8
	var most: float = look.call()
	_expect(some > 0.1 and most > some, "it grows")
	_expect(sweeper.dirt_at(Vector2(15.0, 4.0)) < most and sweeper.dirt_at(Vector2(15.0, 4.0)) > 0.0, "thinner along the street")
	_expect(sweeper.dirt_at(Vector2(40.0, 4.0)) == 0.0 and sweeper.dirt_at(Vector2(0.0, 14.0)) == 0.0, "none far off or across the street")
	city.rows = PackedFloat32Array()
	_expect(is_equal_approx(look.call(), most), "it stays when the site is done")
	city.day = 3.5
	_expect(absf(look.call() - most * 0.5) < 0.01, "half of it after half a day")
	city.day = 4.1
	_expect(look.call() == 0.0 and sweeper.sand._mouths.is_empty(), "none after a day")
	city.rows = PackedFloat32Array([0.0, 0.0, 0.0, 1.0, 0.8])
	look.call()
	var touched: Dictionary[Vector2i, bool] = {}
	sweeper._centre_on(Vector3.ZERO)
	sweeper._sweep(gate, touched)
	_expect(sweeper.dirt_at(gate) == 0.0, "clean where it is swept")
	sweeper.clear()
	_expect(sweeper.sand._mouths.is_empty(), "another city starts without")
	print("street_sand_test: ", "OK" if _failed == 0 else "%d FAILED" % _failed)
	quit(1 if _failed else 0)


func _expect(is_true: bool, what: String) -> void:
	if not is_true:
		_failed += 1
		push_error("street_sand_test: " + what)

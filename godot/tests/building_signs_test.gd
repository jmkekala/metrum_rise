# SPDX-License-Identifier: GPL-3.0-or-later

## Signs over buildings (docs/ui.md "Signs over buildings"): one a building from near, one a street with its
## number from further off, one for several streets from far; clicking one leads there; none while
## something is built or the city's windows are hidden.
extends SceneTree

const Signs := preload("res://scripts/ui/building_signs.gd")

var failures := 0


class Inspector extends Node:
	var opened: Array[Vector3] = []
	func try_inspect(at: Vector3, _screen: Vector2, toggle: bool, click: bool) -> bool:
		opened.append(at)
		return not toggle and not click


class Input_ extends Node:
	enum Tool { NONE, ROAD, SELECT, AGENT }
	var current_tool := Tool.NONE
	var building_inspector := Inspector.new()


class City extends Node:
	var busy := false
	var rows := PackedFloat32Array()
	func get_building_signs(_days: int) -> Variant:
		return false if busy else rows


class Eye extends Camera3D:
	var focused := Vector4.ZERO
	func focus_on(at: Vector3, radius: float) -> void:
		focused = Vector4(at.x, at.y, at.z, radius)


func _initialize() -> void:
	call_deferred("_run")


func expect(value: bool, message: String) -> void:
	if not value:
		failures += 1
		push_error("building_signs_test: " + message)


func _run() -> void:
	root.size = Vector2i(1600, 1000)
	var city := City.new()
	var input := Input_.new()
	input.add_child(input.building_inspector)
	var eye := Eye.new()
	eye.far = 20000.0
	root.add_child(city)
	root.add_child(input)
	root.add_child(eye)
	var signs := Signs.new()
	signs.simulation_node = city
	signs.input_manager = input
	root.add_child(signs)
	# Two streets of four and three houses 25 m apart, 100 m from each other, and a lone house.
	for i in 4:
		city.rows.append_array([25.0 * i, 8.0, 0.0, 3.0, 11.0, 0.0])
	for i in 3:
		city.rows.append_array([25.0 * i, 8.0, 100.0, 5.0, 12.0, 0.0])
	city.rows.append_array([900.0, 8.0, 0.0, 2.0, 13.0, 0.0])
	var look := func(height: float, seconds := 0.6) -> void:
		eye.look_at_from_position(Vector3(40.0, height, 50.01), Vector3(40.0, 0.0, 50.0), Vector3.FORWARD)
		for i in int(seconds / 0.05):
			signs._process(0.05)
	var counts := func() -> Array:
		var out: Array = signs.board.get_signs().map(func(sign_: Dictionary) -> int: return sign_.count)
		out.sort()
		return out
	var half := Vector2.ONE * signs.UIStyle.scaled_px(signs.SIZE) * 0.5
	var sign_at := func(at: Vector3) -> Dictionary:
		for sign_: Dictionary in signs.board.get_signs():
			if at.is_equal_approx(sign_.at):
				return sign_
		return {}
	look.call(150.0)
	expect(counts.call() == [1, 1, 1, 1, 1, 1, 1], "near, each building has its own: %s" % [counts.call()])
	expect(signs.board.get_signs().all(func(sign_: Dictionary) -> bool: return sign_.alpha == 1.0), "faded in")
	var house := Vector3(25.0, 9.0, 0.0)
	var middle: Vector2 = sign_at.call(house).corner + half
	var foot: Vector2 = eye.unproject_position(house)
	expect((middle + Vector2(0.0, half.y)).distance_to(foot) < 1.0, "the sign stands where the camera sees its roof: %s, %s" % [middle, foot])
	expect(signs.click(middle) and input.building_inspector.opened == [house], "a click opens that building's card")
	expect(not signs.click(middle + Vector2(60.0, 60.0)), "beside a sign the click is not taken")

	look.call(900.0)
	expect(counts.call() == [1, 3, 4], "further off, one for each street: %s" % [counts.call()])
	expect(signs.click(sign_at.call(Vector3(37.5, 9.0, 0.0)).corner + half) and eye.focused.x == 37.5, "a click on a street's goes there")

	city.busy = true
	look.call(150.0, 2.0)
	expect(counts.call().size() == 7, "a busy simulation leaves the signs")
	city.busy = false
	city.rows = PackedFloat32Array()
	look.call(150.0, 2.0)
	expect(signs.board.get_signs().is_empty() and signs.board.get_item_count() == 0, "emptied bins take theirs away")
	input.current_tool = Input_.Tool.ROAD
	signs._process(0.05)
	expect(not signs.visible and not signs.click(middle), "none while a road is drawn")
	print("building_signs_test: %s" % ("PASS" if failures == 0 else "FAIL"))
	quit(mini(failures, 1))

# SPDX-License-Identifier: GPL-3.0-or-later

## Opening times, return visits and the lifetime of the kiosk fittings.
extends SceneTree

const Kiosk := preload("res://scripts/renderers/kiosk_people.gd")
const Lighting := preload("res://scripts/core/scene_lighting.gd")


class City:
	extends Node
	var day := 1
	var busy := false
	var built := true

	func get_current_day() -> int:
		return day

	func get_buildings_near(eye: Vector3, reach: float, assets: PackedStringArray) -> Variant:
		if busy:
			return false
		if not built or eye.length() > reach or not assets.has("kuopio:building.commercial.kiosk_1"):
			return []
		return [{"key": 7, "pose": PackedFloat32Array([-1, 0, 0, 0, 0, 1, 0, 2, 0, 0, -1, 0])}]


var failures := 0


func expect(ok: bool, what: String) -> void:
	if not ok:
		failures += 1
		printerr("FAIL " + what)


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	var meshes := preload("res://scripts/renderers/building_meshes.gd").new()
	for tier in 4:
		var path := "lippakioski_corner_glazed_lod%d.glb" % tier
		expect(Kiosk.shell_path("other", path, tier) == path, "other packs unchanged")
		var mesh := meshes.load_mesh(Kiosk.shell_path(Kiosk.ASSETS[0], path, tier))
		expect(mesh.get_surface_count() == 2, "shell and glass")
		expect(mesh.surface_get_material(0).resource_name == "lippakioski_corner_glazed", "scheme binding")
		var glass := mesh.surface_get_material(1) as BaseMaterial3D
		expect(glass.transparency in [BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS]
			and is_equal_approx(glass.albedo_color.a, 0.13), "glass mode %d alpha %f" % [glass.transparency, glass.albedo_color.a])
	for day in range(1, 15):
		var start: int = [9, 7, 7, 7, 7, 7, 8][day % 7]
		for hour in 24:
			expect(Kiosk.is_open(day, hour) == (hour >= start and hour < 21), "day %d hour %d" % [day, hour])
	var city := City.new()
	root.add_child(city)
	var camera := Camera3D.new()
	city.add_child(camera)
	camera.current = true
	var life := Kiosk.new(city)
	city.add_child(life)
	Lighting.current_hour = 8.5
	Lighting.current_sun_elevation_deg = -5
	camera.position = Vector3(0, 100, 0)
	life._process(1)
	expect(life.get_child_count() == 0, "nothing from high above")
	camera.position = Vector3(0, 2, -6)
	life._process(1)
	var shop := life._shops[7]
	expect(shop.people.size() == 3, "breakfast")
	expect(shop.people[0].global_position.is_equal_approx(Vector3(-0.38, 2.035, 0.105)), "turned keeper")
	expect(shop.people[1].held.position.y > 1, "coffee in hand")
	expect(shop.people[2].held.position.y > 1, "paper in hand")
	expect(shop.lights.size() == 2, "room and screen light")
	expect(shop.room.get_node("room").get_surface_override_material(0).get_shader_parameter("texture_albedo") != null, "atlas")
	expect(shop.room.get_node("room").get_surface_override_material(0) == life._room_light, "room glow")
	expect(shop.outside.get_node("bench").get_surface_override_material(0) != life._room_light, "no outdoor glow")
	var who := shop.people[1].figure
	var phase: float = shop.people[1].phase
	var first := life._page
	city.busy = true
	life._process(15)
	expect(life._page != first and life._shops[7] == shop, "page turns while busy")
	city.busy = false
	camera.position.z = -60
	life._process(1)
	expect(shop.lights.is_empty() and shop.site.visible, "no distant lights")
	camera.position.z = -100
	life._process(1)
	expect(life.get_child_count() == 0 and not is_instance_valid(shop.site), "freed on leaving")
	camera.position.z = -6
	life._process(1)
	shop = life._shops[7]
	expect(shop.people[1].figure == who and shop.people[1].phase == phase, "same guest on return")
	city.day = 7
	life._process(1)
	expect(shop.people.is_empty() and shop.lights.is_empty() and shop.room.has_node("blind"), "Sunday still closed")
	expect(not shop.outside.get_node("board_1").visible and shop.outside.get_node("bench").visible, "boards in")
	Lighting.current_hour = 12.5
	life._process(1)
	expect(shop.people.size() == 3 and shop.outside.get_node("board_2").visible, "open for lunch")
	Lighting.current_hour = 22
	life._process(1)
	expect(shop.people.is_empty() and shop.room.has_node("closed_sign"), "closed at night")
	city.built = false
	life._process(1)
	expect(life.get_child_count() == 0, "demolished")
	city.built = true
	Lighting.current_hour = 12
	life._process(1)
	shop = life._shops[7]
	var keeper := shop.people[0]
	city.free()
	expect(not is_instance_valid(keeper) and not is_instance_valid(shop.site), "world unload")
	print("kiosk_people_test: ", "OK" if failures == 0 else "FAIL")
	quit(failures)

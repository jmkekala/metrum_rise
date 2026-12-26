# SPDX-License-Identifier: GPL-3.0-or-later

## Approach, wash and reuse of the working machine.
extends SceneTree

const CarWash := preload("res://scripts/tools/car_wash.gd")
const Facts := preload("res://scripts/tools/car_wash_facts.gd")
const Obstacles := preload("res://scripts/tools/drive_obstacles.gd")
const CAR := Vector3(4.8, 1.8, 1.5)


## A city with one car wash at the origin.
class City:
	extends Obstacles
	var mesh := BoxMesh.new()

	func poses_of(_asset: String, _index: int, _at: Vector2) -> Array[Transform3D]:
		return [Transform3D.IDENTITY]

	func source_mesh(_asset: String, _index: int) -> Mesh:
		return mesh

	func source_materials(_mesh: Mesh) -> Array:
		return [mesh.material]


	func part_file(_asset: String, _index: int) -> String:
		return ProjectSettings.globalize_path("res://bootstrap/mods/upkeep/assets/building.government.autopesu/" + Facts.MACHINE_FILE)


var failures := 0


func expect(ok: bool, what: String) -> void:
	if not ok:
		failures += 1
		printerr("FAIL " + what)


func at(nose_z: float, yaw := 0.0, size := CAR) -> Transform3D:
	return Transform3D(Basis(Vector3.UP, yaw), Vector3(Facts.BAY_MIDDLE.x, 0.0, nose_z + size.x * 0.5))


func _initialize() -> void:
	var city := City.new()
	var before := StandardMaterial3D.new()
	city.mesh.material = before
	var wash := CarWash.new(city)
	root.add_child(wash)
	await process_frame
	wash.advance(0.1, at(-4.0), CAR, 2.0, 1.0)
	for i in 120:
		if wash._pieces != null:
			break
		await process_frame
	expect(wash._pieces != null and not wash._pieces.visible and not wash._spray.visible, "ready and hidden before entry")
	var first := wash._pieces.find_children("*", "MeshInstance3D", true, false).front() as MeshInstance3D
	var pairs := CarWash.pipeline_prewarm_surfaces()
	var flags := Mesh.ARRAY_FORMAT_NORMAL | Mesh.ARRAY_FORMAT_TANGENT | Mesh.ARRAY_FORMAT_TEX_UV | Mesh.ARRAY_FORMAT_TEX_UV2 | Mesh.ARRAY_FORMAT_COLOR
	for i in 2:
		var mesh: Mesh = wash._spray.mesh if i == 0 else first.mesh
		expect((mesh.surface_get_format(0) & flags) == (pairs[i][0].surface_get_format(0) & flags),
			"prewarm matches surface %d" % i)
	expect(first.get_active_material(0) == before, "the machine shares the building's original material")
	expect(not wash.working, "it waits until the car is all the way in")
	wash.advance(0.1, at(-9.0), CAR, 2.0, 0.0)
	expect(not wash.working, "a clean car is left alone")
	wash.advance(0.1, at(3.0), CAR, 2.0, 1.0)
	wash.advance(0.1, at(-9.0, PI), CAR, 2.0, 1.0)
	expect(not wash.working, "it takes cars nose first")
	var told := 0
	for i in 60:
		told += int(wash.advance(0.1, at(-9.0, PI), CAR, 0.0, 1.0) != "")
	expect(told == 1, "one that stands there tail first is told why once: %d" % told)
	wash.advance(0.1, at(3.0), CAR, 2.0, 1.0)
	var big := Vector3(9.0, 2.5, 3.4)
	expect(wash.advance(0.1, at(-9.0, 0.0, big), big, 2.0, 1.0) != "", "a truck is told that it is too big")
	expect(wash.advance(0.1, at(-9.0, 0.0, big), big, 2.0, 1.0) == "", "once")
	wash.advance(0.1, at(3.0), CAR, 2.0, 1.0)
	wash.advance(0.1, at(-9.0), CAR, 2.0, 1.0)
	expect(wash.working, "it washes a dirty car")
	expect(city.mesh.surface_get_material(0) != before, "the standing machine is hidden meanwhile")
	var hidden := city.mesh.surface_get_material(0) as ShaderMaterial
	var last := -INF
	for i in 100:
		if not wash.working:
			break
		expect(wash.washed_to() >= last or wash.washed_to() == -INF, "from the nose to the tail")
		last = wash.washed_to()
		wash.advance(0.05, at(-9.0), CAR, 0.0, 1.0)
	expect(not wash.working, "and lets it go")
	expect(city.mesh.surface_get_material(0) == before, "the standing machine is back")
	wash.advance(0.1, at(-9.0), CAR, 0.0, 1.0)
	expect(not wash.working, "not again before the car has left")
	wash.advance(0.1, at(3.0), CAR, 2.0, 1.0)
	wash.advance(0.1, at(-9.0), CAR, 2.0, 1.0)
	expect(wash.working and hidden != null and hidden.shader == CarWash.HIDDEN and city.mesh.surface_get_material(0) == hidden,
		"second wash reuses the same material and shader")
	wash.forget_city()
	wash.advance(0.1, at(-9.0), CAR, 2.0, 1.0)
	expect(wash.working, "placing a car inside the bay waits for the new machine")
	wash.stop()
	print("car_wash_test: ", "OK" if failures == 0 else "FAIL (%d)" % failures)
	quit(failures)

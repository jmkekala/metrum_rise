# SPDX-License-Identifier: GPL-3.0-or-later

## Windows get their rectangles in the mesh (`RENDER-117`), the same in every tier of a building.
extends SceneTree

const Rooms := preload("res://scripts/renderers/window_rooms.gd")
const Meshes := preload("res://scripts/renderers/building_meshes.gd")
const UserDataBootstrap := preload("res://scripts/core/user_data_bootstrap.gd")
const HOUSE := "res://tests/mods/kuopio-test/assets/building.residential.house_1"

var _failures := 0


func _expect(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		push_error(what)


func _initialize() -> void:
	_test_two_windows()
	_test_tiers()
	print("window_rooms_test: %s" % ("PASS" if _failures == 0 else "FAIL"))
	quit(_failures)


# Two windows on a wall that faces z, given as four triangles.
func _test_two_windows() -> void:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	var vertices := PackedVector3Array()
	var normals := PackedVector3Array()
	var indices := PackedInt32Array()
	for x: float in [-3.0, 2.0]:
		var first := vertices.size()
		vertices.append_array([Vector3(x, 1, 5), Vector3(x + 1.5, 1, 5), Vector3(x + 1.5, 2, 5), Vector3(x, 2, 5)])
		for i in 4:
			normals.append(Vector3.BACK)
		indices.append_array([first + 2, first + 3, first, first, first + 1, first + 2])
	arrays[Mesh.ARRAY_VERTEX] = vertices
	_expect(not Rooms.bake(arrays), "a surface without normals and indices has no windows")
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_INDEX] = indices
	_expect(Rooms.bake(arrays), "a wall with windows is baked")
	var windows: PackedFloat32Array = arrays[Mesh.ARRAY_CUSTOM0]
	for i in 8:
		var got := Vector4(windows[i * 4], windows[i * 4 + 1], windows[i * 4 + 2], windows[i * 4 + 3])
		_expect(got.is_equal_approx(Vector4(-2.25 if i < 4 else 2.75, 1.5, 1.5, 1.0)), "corner %d has its window's rectangle, not %s" % [i, got])


# A house's windows stand at the same places in the near tiers.
func _test_tiers() -> void:
	var folder := OS.get_user_data_dir().path_join("window-house")
	_expect(UserDataBootstrap._copy_dir(HOUSE, folder), "Copy the house and its raw maps")
	var meshes := Meshes.new()
	var near := {}
	for tier in 3:
		var mesh := meshes.load_mesh(folder.path_join("rintamamiestalo_balcony_lod%d.glb" % tier))
		var arrays := mesh.surface_get_arrays(0)
		var started := Time.get_ticks_usec()
		_expect(Rooms.bake(arrays), "tier %d is baked" % tier)
		print("tier %d: %d vertices in %.1f ms" % [tier, arrays[Mesh.ARRAY_VERTEX].size(), (Time.get_ticks_usec() - started) / 1000.0])
		_expect(mesh.surface_get_format(0) & Mesh.ARRAY_FORMAT_CUSTOM0 != 0, "the loaded mesh carries the rectangles")
		var mask: Image = (mesh.surface_get_material(0) as BaseMaterial3D).emission_texture.get_image()
		if mask.is_compressed():
			mask.decompress()
		var windows: PackedFloat32Array = arrays[Mesh.ARRAY_CUSTOM0]
		var indices: PackedInt32Array = arrays[Mesh.ARRAY_INDEX]
		var normals: PackedVector3Array = arrays[Mesh.ARRAY_NORMAL]
		var uvs: PackedVector2Array = arrays[Mesh.ARRAY_TEX_UV]
		var found := {}
		for i in range(0, indices.size(), 3):
			var uv := (uvs[indices[i]] + uvs[indices[i + 1]] + uvs[indices[i + 2]]) / 3.0
			var pixel := Vector2i((uv - uv.floor()) * Vector2(mask.get_size()))
			if mask.get_pixelv(pixel.min(mask.get_size() - Vector2i.ONE)).get_luminance() < 0.15:
				continue
			var at := indices[i]
			if windows[at * 4 + 2] < 0.5 or absf(normals[at].y) > 0.5:
				continue
			# As window_rooms.gdshaderinc numbers them.
			found[Vector4(floorf(windows[at * 4] * 2 + 0.63), floorf(windows[at * 4 + 1]), roundf(normals[at].x), roundf(normals[at].z))] = true
		_expect(found.size() >= 4, "tier %d has windows" % tier)
		if tier == 0:
			near = found
		else:
			for key: Vector4 in found:
				_expect(near.has(key), "tier %d's window %s is where the nearest tier has it" % [tier, key])

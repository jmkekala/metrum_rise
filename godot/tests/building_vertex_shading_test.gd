# SPDX-License-Identifier: GPL-3.0-or-later

## A building material named `..._vcol` shows the model's vertex colours; any other ignores them.
extends SceneTree

const BuildingMeshes := preload("res://scripts/renderers/building_meshes.gd")

var _failures := 0


func _initialize() -> void:
	for word: String in ["wall_vcol", "wall"]:
		var path := OS.get_user_data_dir().path_join("vertex_shading_%s.glb" % word)
		_write(path, word)
		var mesh: ArrayMesh = BuildingMeshes.new().load_mesh(path)
		DirAccess.remove_absolute(path)
		if mesh == null:
			_failures += 1
			push_error("%s: the model did not load" % word)
			continue
		var material := mesh.surface_get_material(0) as BaseMaterial3D
		if material.vertex_color_use_as_albedo != word.ends_with("_vcol"):
			_failures += 1
			push_error("%s: vertex colours shown: %s" % [word, material.vertex_color_use_as_albedo])
	print("building_vertex_shading_test: %s" % ("PASS" if _failures == 0 else "FAIL"))
	quit(1 if _failures > 0 else 0)


func _write(path: String, word: String) -> void:
	var tool := SurfaceTool.new()
	tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	for point: Vector3 in [Vector3.ZERO, Vector3.UP, Vector3.RIGHT]:
		tool.set_color(Color(0.5, 0.5, 0.5))
		tool.set_normal(Vector3.BACK)
		tool.add_vertex(point)
	var material := StandardMaterial3D.new()
	material.resource_name = word
	tool.set_material(material)
	var node := MeshInstance3D.new()
	node.mesh = tool.commit()
	var document := GLTFDocument.new()
	var state := GLTFState.new()
	document.append_from_scene(node, state)
	document.write_to_filesystem(state, path)
	node.free()

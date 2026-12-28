# SPDX-License-Identifier: GPL-3.0-or-later

## Pack-generation mesh and colour-scheme texture cache. Imports and root-space baking happen
## only at loading/reload, never while changing LODs or colour schemes. Authored surface
## materials, including emission, are preserved. A model's texture files are shared through
## pack_textures.gd and, for an `is_lazy` cache, read when something that binds them is drawn.
extends RefCounted

const WindowRooms := preload("res://scripts/renderers/window_rooms.gd")
const PackTextures := preload("res://scripts/renderers/pack_textures.gd")
# One white texel, in the place of each texture file while the importer runs: it would decode the file
# again for every model and tier that names it.
const TEXEL := "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4////fwAJ+wP9KobjigAAAABJRU5ErkJggg=="
const GLB_MAGIC := 0x46546c67
const GLB_JSON := 0x4e4f534a

var _meshes: Dictionary = {}
var _textures: Dictionary = {}
var imports := 0
## Whether textures wait until they are drawn; whoever draws them calls PackTextures.want().
var is_lazy := false

## Shared per pack generation, so the same scheme texture is decoded once however many
## assets, tiers and chunks bind it. A failed decode caches null and is not retried.
func load_texture(path: String, meanwhile := PackTextures.ALBEDO) -> Texture2D:
	if _textures.has(path):
		return _textures[path]
	var texture: Texture2D = null
	if FileAccess.file_exists(path):
		var file := PackTextures.of(path, meanwhile, not is_lazy)
		if is_lazy or PackTextures.read_texture(file):
			texture = file
	if texture == null:
		push_warning("Colour scheme texture could not be read; source material retained: " + path)
	_textures[path] = texture
	return texture

func load_mesh(path: String) -> ArrayMesh:
	if _meshes.has(path):
		return _meshes[path]
	var mesh := _import(path)
	_meshes[path] = mesh
	return mesh

func _import(path: String) -> ArrayMesh:
	imports += 1
	if not FileAccess.file_exists(path):
		return null
	var document: GLTFDocument = FBXDocument.new() if path.get_extension().to_lower() == "fbx" else GLTFDocument.new()
	var state: GLTFState = FBXState.new() if document is FBXDocument else GLTFState.new()
	var files := PackedStringArray()
	var glb := _with_texels(path, files) if path.get_extension().to_lower() == "glb" else PackedByteArray()
	var error := document.append_from_buffer(glb, path.get_base_dir(), state) if not files.is_empty() \
		else document.append_from_file(path, state)
	if error != OK:
		return null
	var scene := document.generate_scene(state)
	if scene == null:
		return null
	if not files.is_empty():
		_bind_files(state, files)
	var mesh := ArrayMesh.new()
	_bake_node(scene, scene, Transform3D.IDENTITY, mesh)
	scene.free()
	return mesh if mesh.get_surface_count() > 0 else null

func _bake_node(node: Node, root: Node, parent_transform: Transform3D, result: ArrayMesh) -> void:
	var transform := parent_transform
	if node is Node3D and node != root:
		transform = parent_transform * (node as Node3D).transform
	if node is MeshInstance3D:
		var instance := node as MeshInstance3D
		if instance.mesh:
			for surface in instance.mesh.get_surface_count():
				var arrays := instance.mesh.surface_get_arrays(surface)
				var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
				for index in vertices.size():
					vertices[index] = transform * vertices[index]
				arrays[Mesh.ARRAY_VERTEX] = vertices
				if arrays[Mesh.ARRAY_NORMAL] is PackedVector3Array:
					var normals: PackedVector3Array = arrays[Mesh.ARRAY_NORMAL]
					var normal_transform := transform.basis.inverse().transposed()
					for index in normals.size():
						normals[index] = (normal_transform * normals[index]).normalized()
					arrays[Mesh.ARRAY_NORMAL] = normals
				if arrays[Mesh.ARRAY_TANGENT] is PackedFloat32Array:
					var tangents: PackedFloat32Array = arrays[Mesh.ARRAY_TANGENT]
					for index in range(0, tangents.size(), 4):
						var tangent := (transform.basis * Vector3(tangents[index], tangents[index + 1], tangents[index + 2])).normalized()
						tangents[index] = tangent.x
						tangents[index + 1] = tangent.y
						tangents[index + 2] = tangent.z
						tangents[index + 3] *= signf(transform.basis.determinant())
					arrays[Mesh.ARRAY_TANGENT] = tangents
				var type: Mesh.PrimitiveType = instance.mesh.surface_get_primitive_type(surface)
				var material := instance.get_active_material(surface)
				# Painted shading is opt-in, by Godot's own "vcol" word in the material's name: many
				# models carry a colour layer nobody meant to show. Set both ways: Godot 4.8's glTF
				# import shows every colour layer.
				if material is BaseMaterial3D:
					material.vertex_color_use_as_albedo = material.resource_name.ends_with("_vcol") \
						and arrays[Mesh.ARRAY_COLOR] is PackedColorArray
				var windows: bool = type == Mesh.PRIMITIVE_TRIANGLES and material is BaseMaterial3D \
					and material.emission_texture != null and WindowRooms.bake(arrays)
				result.add_surface_from_arrays(type, arrays, [], {}, WindowRooms.FORMAT if windows else 0)
				result.surface_set_material(result.get_surface_count() - 1, material)
	for child in node.get_children():
		_bake_node(child, root, transform, result)

# The GLB with a texel for each texture file, whose paths go in `files` by image, empty for an image
# inside the GLB. `files` stays empty for a model without texture files.
static func _with_texels(path: String, files: PackedStringArray) -> PackedByteArray:
	var glb := FileAccess.get_file_as_bytes(path)
	if glb.size() < 20 or glb.decode_u32(0) != GLB_MAGIC or glb.decode_u32(16) != GLB_JSON:
		return glb
	var length := glb.decode_u32(12)
	var described: Variant = JSON.parse_string(glb.slice(20, 20 + length).get_string_from_utf8())
	if not described is Dictionary:
		return glb
	var found := false
	for image: Dictionary in described.get("images", []):
		var uri := str(image.get("uri", ""))
		if uri.is_empty() or uri.begins_with("data:"):
			files.append("")
			continue
		files.append(path.get_base_dir().path_join(uri.uri_decode()).simplify_path())
		image["uri"] = TEXEL
		found = true
	if not found:
		files.clear()
		return glb
	var json := JSON.stringify(described, "", false, true).to_utf8_buffer()
	while json.size() % 4 != 0:
		json.append(0x20)
	var out := glb.slice(0, 20)
	out.encode_u32(8, 20 + json.size() + glb.size() - 20 - length)
	out.encode_u32(12, json.size())
	out.append_array(json)
	out.append_array(glb.slice(20 + length))
	return out

# The files' shared textures in the place of the texels the importer bound.
func _bind_files(state: GLTFState, files: PackedStringArray) -> void:
	var images := state.get_images()
	var by_texel := {}
	for i in mini(images.size(), files.size()):
		if images[i] != null and not files[i].is_empty():
			by_texel[images[i]] = files[i]
	for material: Material in state.get_materials():
		if not material is BaseMaterial3D:
			continue
		for slot in BaseMaterial3D.TEXTURE_MAX:
			var bound: Texture2D = material.get_texture(slot)
			if by_texel.has(bound):
				material.set_texture(slot, PackTextures.of(by_texel[bound], _meanwhile(slot), not is_lazy))

static func _meanwhile(slot: int) -> Color:
	match slot:
		BaseMaterial3D.TEXTURE_ALBEDO: return PackTextures.ALBEDO
		BaseMaterial3D.TEXTURE_NORMAL: return PackTextures.NORMAL
		BaseMaterial3D.TEXTURE_EMISSION: return PackTextures.EMISSION
	return PackTextures.ORM

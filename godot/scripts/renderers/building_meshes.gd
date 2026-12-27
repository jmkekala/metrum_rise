# SPDX-License-Identifier: GPL-3.0-or-later

## Pack-generation mesh and texture cache. Imports and root-space baking happen
## only at loading/reload, never while changing LODs or colour schemes. Authored surface
## materials, including emission, are preserved.
extends RefCounted

const WindowRooms := preload("res://scripts/renderers/window_rooms.gd")

enum TextureRole { COLOR, NORMAL, EMISSION }
const SCHEME_ROLES := {"albedo": TextureRole.COLOR, "orm": TextureRole.COLOR,
	"normal": TextureRole.NORMAL, "emission": TextureRole.EMISSION}
const NORMAL_SLOTS := [BaseMaterial3D.TEXTURE_NORMAL, BaseMaterial3D.TEXTURE_DETAIL_NORMAL,
	BaseMaterial3D.TEXTURE_BENT_NORMAL]

var _meshes: Dictionary = {}
var _textures: Dictionary = {}
var imports := 0

## Result of the last scene import, for the editor's file picker.
var import_error := OK

## Shared by authored materials and schemes for one pack revision. Failed reads cache null.
func load_texture(path: String, role := TextureRole.COLOR) -> Texture2D:
	path = path.simplify_path()
	var key := texture_key(path, role)
	if _textures.has(key):
		return _textures[key]
	var image := Image.load_from_file(path)
	var texture := mipmapped(image, role)
	if texture == null:
		push_warning("Colour scheme texture could not be read; source material retained: " + path)
	_textures[key] = texture
	return texture

## An image used outside emission retains its authored alpha.
static func texture_key(image: Variant, role: TextureRole) -> Array:
	return [image, role == TextureRole.EMISSION]

## Prepare the decoded image before uploading it. Emission alpha is linear glass coverage.
static func mipmapped(image: Image, role: TextureRole) -> Texture2D:
	if image == null or image.is_empty():
		return null
	if role == TextureRole.EMISSION:
		if image.is_compressed() and image.decompress() != OK:
			return null
		image.clear_mipmaps()
		image.convert(Image.FORMAT_RGBA8)
		var width := image.get_width()
		image.set_data(width, image.get_height(), false, Image.FORMAT_RGBA8,
			BuildingTextureMask.encode_glass_share(image.get_data(), width))
	if not image.has_mipmaps():
		if image.is_compressed() and image.decompress() != OK:
			return null
		if image.generate_mipmaps(role == TextureRole.NORMAL) != OK:
			return null
	return ImageTexture.create_from_image(image)

## Keep the authored node tree for the editor and moving parts. Gameplay bakes it below.
func load_scene(path: String) -> Node:
	var document: GLTFDocument = FBXDocument.new() if path.get_extension().to_lower() == "fbx" else GLTFDocument.new()
	var state: GLTFState = FBXState.new() if document is FBXDocument else GLTFState.new()
	import_error = document.append_from_file(path, state)
	if import_error != OK:
		return null
	_prepare_textures(state)
	return document.generate_scene(state)

# GLTFState's images follow the JSON image indices. Match by texture identity, not material
# names or slot order. An embedded image has no file key and only shares within this import.
func _prepare_textures(state: GLTFState) -> void:
	var images := state.get_images()
	var entries: Array = state.json.get("images", [])
	var paths := {}
	for i in mini(images.size(), entries.size()):
		var uri: String = entries[i].get("uri", "")
		if not uri.is_empty() and not uri.begins_with("data:"):
			paths[images[i]] = state.base_path.path_join(uri.uri_decode()).simplify_path()
	var local := {}
	for material in state.get_materials():
		if not material is BaseMaterial3D:
			continue
		for slot in BaseMaterial3D.TEXTURE_MAX:
			var source: Texture2D = material.get_texture(slot)
			if source == null:
				continue
			var cache := _textures if paths.has(source) else local
			var role := TextureRole.COLOR
			if slot == BaseMaterial3D.TEXTURE_EMISSION:
				role = TextureRole.EMISSION
			elif slot in NORMAL_SLOTS:
				role = TextureRole.NORMAL
			var key := texture_key(paths.get(source, source), role)
			if not cache.has(key):
				var texture := mipmapped(source.get_image(), role)
				if texture == null:
					push_warning("Could not mipmap texture on " + material.resource_name)
					texture = source
				cache[key] = texture
			if cache[key] != null:
				material.set_texture(slot, cache[key])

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
	var scene := load_scene(path)
	if scene == null:
		return null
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

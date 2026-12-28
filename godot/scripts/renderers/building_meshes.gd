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
# Models read before their meshes are made: enough to keep every core busy, and no more in memory.
const READ_AHEAD := 64

# A file as read: its surfaces as [primitive, arrays, format, material], and the texture files by image.
class Model:
	var state: GLTFState
	var files := PackedStringArray()
	var surfaces: Array[Array] = []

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
	if not _meshes.has(path):
		imports += 1
		_meshes[path] = _built(_read(path))
	return _meshes[path]

## Imports the models at `paths` that are not loaded yet, read on every core. O(their vertices).
func load_meshes(paths: PackedStringArray) -> void:
	var missing := PackedStringArray()
	for path in paths:
		if not path.is_empty() and not _meshes.has(path) and not missing.has(path):
			missing.append(path)
	for from in range(0, missing.size(), READ_AHEAD):
		var share := missing.slice(from, from + READ_AHEAD)
		var models: Array[Model] = []
		models.resize(share.size())
		if RenderingServer.get_rendering_device() == null:
			# Without a rendering device (headless) textures can be made on one thread only.
			for i in share.size():
				models[i] = _read(share[i])
		else:
			_read_on_every_core(share, models)
		for i in share.size():
			imports += 1
			_meshes[share[i]] = _built(models[i])

static func _read_on_every_core(paths: PackedStringArray, models: Array[Model]) -> void:
	var task := WorkerThreadPool.add_group_task(func(i: int) -> void: models[i] = _read(paths[i]),
		paths.size(), -1, true, "building models")
	while not WorkerThreadPool.is_group_task_completed(task):
		# The readers make their textures and materials through this thread's queue.
		RenderingServer.force_sync()
		OS.delay_usec(200)
	WorkerThreadPool.wait_for_group_task_completion(task)

# A model's file as surfaces in the root's space, null if it cannot be read. Touches nothing shared, so
# any thread may run it.
static func _read(path: String) -> Model:
	if not FileAccess.file_exists(path):
		return null
	var is_fbx := path.get_extension().to_lower() == "fbx"
	var document: GLTFDocument = FBXDocument.new() if is_fbx else GLTFDocument.new()
	var model := Model.new()
	model.state = FBXState.new() if is_fbx else GLTFState.new()
	var glb := _with_texels(path, model.files) if path.get_extension().to_lower() == "glb" else PackedByteArray()
	var error := document.append_from_buffer(glb, path.get_base_dir(), model.state) if not model.files.is_empty() \
		else document.append_from_file(path, model.state)
	if error != OK:
		return null
	# The importer's own arrays: its scene would first upload every mesh and then read it back.
	var nodes := model.state.get_nodes()
	var meshes := model.state.get_meshes()
	for root in model.state.root_nodes:
		_bake_node(nodes, meshes, root, Transform3D.IDENTITY, model)
	return model

# The model's mesh, on the main thread.
func _built(model: Model) -> ArrayMesh:
	if model == null or model.surfaces.is_empty():
		return null
	if not model.files.is_empty():
		_bind_files(model.state, model.files)
	var mesh := ArrayMesh.new()
	for surface: Array in model.surfaces:
		mesh.add_surface_from_arrays(surface[0], surface[1], [], {}, surface[2])
		mesh.surface_set_material(mesh.get_surface_count() - 1, surface[3])
	return mesh

static func _bake_node(nodes: Array[GLTFNode], meshes: Array[GLTFMesh], index: int, parent: Transform3D, model: Model) -> void:
	var node := nodes[index]
	var transform := parent * node.xform
	if node.mesh >= 0:
		var mesh := meshes[node.mesh].mesh
		var own := meshes[node.mesh].instance_materials
		for surface in mesh.get_surface_count():
			var arrays := mesh.get_surface_arrays(surface)
			var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
			arrays[Mesh.ARRAY_VERTEX] = transform * vertices
			if arrays[Mesh.ARRAY_NORMAL] is PackedVector3Array:
				var normals: PackedVector3Array = arrays[Mesh.ARRAY_NORMAL]
				var normal_transform := transform.basis.inverse().transposed()
				for i in normals.size():
					normals[i] = (normal_transform * normals[i]).normalized()
				arrays[Mesh.ARRAY_NORMAL] = normals
			if arrays[Mesh.ARRAY_TANGENT] is PackedFloat32Array:
				var tangents: PackedFloat32Array = arrays[Mesh.ARRAY_TANGENT]
				for i in range(0, tangents.size(), 4):
					var tangent := (transform.basis * Vector3(tangents[i], tangents[i + 1], tangents[i + 2])).normalized()
					tangents[i] = tangent.x
					tangents[i + 1] = tangent.y
					tangents[i + 2] = tangent.z
					tangents[i + 3] *= signf(transform.basis.determinant())
				arrays[Mesh.ARRAY_TANGENT] = tangents
			var type := mesh.get_surface_primitive_type(surface)
			var material: Material = own[surface] if surface < own.size() and own[surface] != null else mesh.get_surface_material(surface)
			# Painted shading is opt-in, by Godot's own "vcol" word in the material's name: many
			# models carry a colour layer nobody meant to show. Set both ways: Godot 4.8's glTF
			# import shows every colour layer.
			if material is BaseMaterial3D:
				material.vertex_color_use_as_albedo = material.resource_name.ends_with("_vcol") \
					and arrays[Mesh.ARRAY_COLOR] is PackedColorArray
			var windows: bool = type == Mesh.PRIMITIVE_TRIANGLES and material is BaseMaterial3D \
				and material.emission_texture != null and WindowRooms.bake(arrays)
			model.surfaces.append([type, arrays, WindowRooms.FORMAT if windows else 0, material])
	for child in node.children:
		_bake_node(nodes, meshes, child, transform, model)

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

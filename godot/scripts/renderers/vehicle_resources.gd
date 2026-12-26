# SPDX-License-Identifier: GPL-3.0-or-later

## Vehicle meshes and materials for the moving and parked car renderers (`RENDER-65`,
## docs/vehicles.md "Renderer"). Rust's vehicle catalogue (`SimulationNode.get_vehicle_catalogue`)
## names the looks, a model in one albedo variant, and each car bucket is `look * 4 + tier`. A
## tier is read through Godot's glTF importer as building meshes are, turned half a turn about Y
## (cars drive along their -Z) and drawn with one body shader (`vehicle_body.gdshader`) that reads
## the ids the model carries in COLOR_0, moved to CUSTOM0 at load (`RENDER-70`). Lamps are optional, so parked meshes have no headlight or
## glow surface. With no vehicle model at all a procedural box car, sized to the car class box,
## draws every bucket. Loading runs when a renderer first meets a bucket, never per frame.
extends RefCounted

const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const VehicleLamps := preload("res://scripts/renderers/vehicle_lamps.gd")
const PipelineTemplate := preload("res://scripts/renderers/pipeline_template.gd")
const BODY_SHADER := preload("res://scripts/shaders/vehicle_body.gdshader")
const CLOSEUP_SHADER := preload("res://scripts/shaders/driven_closeup.gdshader")
const GLASS_SHADER := preload("res://scripts/shaders/driven_glass.gdshader")
const TIERS := 4
const PALETTE_SIZE := 64
# The ids' vertex format: CUSTOM0 as one float holding the three id bytes as a whole number
# (`r | g << 8 | b << 16`, exact below 2^24). A float format because Godot 4.7.2's
# Compatibility renderer reads only the first component of a byte or half CUSTOM format.
const IDS_CUSTOM := Mesh.ARRAY_CUSTOM_R_FLOAT
const BODY_FORMAT := Mesh.ARRAY_FORMAT_NORMAL | Mesh.ARRAY_FORMAT_TANGENT | Mesh.ARRAY_FORMAT_CUSTOM0 | Mesh.ARRAY_FORMAT_TEX_UV
const WHEEL_SLOTS := 8
# The left disc brush among the parts, and what bristles are among the stuffs (tools/driven_closeup.py).
const BACK_DOOR_PART := 18
const SHUTTER_PART := 21
const HINGE_IN_M := 0.06
# A lorry's mirror hangs on its door above this.
const MIRROR_FROM_M := 1.6
## The name driven_mesh() keeps the back doors' hinges under.
const BACK_HINGES := &"back_hinges"
## Whether a driven mesh has a roller shutter to open_shutter().
const HAS_SHUTTER := &"has_shutter"
## Whether a driven mesh has a driver's door to open_driver().
const HAS_DRIVER_DOOR := &"has_driver_door"
const DRIVER_DOOR_PART := 25
const BRUSH_PART := 12
const BRISTLE_STUFF := 11

var lamps_enabled := true
## Whether each tier draws through a material of its own that keeps only the cars whose camera
## distance is in the tier's band (`RENDER-69`): the parked cars, whose batches hold a chunk's cars
## in every tier.
var tier_bands := false
# The cars' draw distance fade band from the camera, metres (agents.gd and parked_cars.gd set it
# from Rust, `RENDER-28`, `RENDER-48`); zero draws at every distance.
var draw_fade_m := Vector2.ZERO
## The catalogue revision the looks were read at; -1 before the first read.
var revision := -1
## The catalogue's looks, by look index.
var looks: Array = []
var _tier_arrays: Dictionary = {}
var _textures: Dictionary = {}
# Every live texture by path, held weakly: the moving and the parked cars' renderers each keep a
# source of their own, and a texture stays on the GPU once, for as long as one of them holds it
# (`RENDER-98`).
static var _shared_textures: Dictionary[String, WeakRef] = {}
var _materials: Dictionary = {}
var _tier_materials: Dictionary = {}
var _lamp_materials: Dictionary = {}


## Reads the catalogue when its revision is not `wanted` (-1: always) and drops every mesh source
## and material of the last one. Drive mode checks the live revision with keep_current
## so beginning placement and clicking do not each throw away the prepared cars.
func refresh(simulation_node: Object, wanted := -1, keep_current := false) -> bool:
	if wanted >= 0 and wanted == revision:
		return false
	var catalogue: Dictionary = simulation_node.get_vehicle_catalogue()
	if keep_current and catalogue.revision == revision:
		return false
	drain_loads()
	_driven.clear()
	if keep_current:
		_textures.clear()
	revision = catalogue["revision"]
	looks = catalogue["looks"]
	_tier_arrays.clear()
	_materials.clear()
	_tier_materials.clear()
	_lamp_materials.clear()
	return true


## Bucket `bucket`'s mesh: its look's tier with the look's material, and lamps when enabled.
func mesh_for_bucket(bucket: int) -> ArrayMesh:
	var look_index := bucket / TIERS
	if look_index >= looks.size():
		return _build_car_mesh()
	var look: Dictionary = looks[look_index]
	var arrays := _tier(look["tiers"][bucket % TIERS])
	if arrays.is_empty():
		return _build_car_mesh()
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {},
		IDS_CUSTOM << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT)
	mesh.surface_set_material(0, _tier_material(bucket) if tier_bands else _material(look_index))
	# A dolly has neither lamp and gets no lamp surface (`RENDER-101`).
	if lamps_enabled and look["has_tail_lamp"]:
		VehicleLamps.add_surfaces(mesh, "model%d" % look["model"], look["head_lamp"], look["tail_lamp"],
			_lamp_materials, draw_fade_m, look["has_head_lamp"])
	return mesh


# Only private geometry and images cross the task boundary. Shaders, texture sharing
# and lamp materials belong to the main thread.
class DrivenLoad:
	var mesh: ArrayMesh
	var uniforms := {}
	var images := {}
	var task := -1
	var driver := false


class Geometry:
	var document := GLTFDocument.new()
	var data := GLTFState.new()

	func scene() -> Node:
		return document.generate_scene(data)


static func read_geometry(path: String) -> Geometry:
	var state := Geometry.new()
	var glb := _without_textures(FileAccess.get_file_as_bytes(path)) if FileAccess.file_exists(path) else PackedByteArray()
	if glb.is_empty() or state.document.append_from_buffer(glb, path.get_base_dir(), state.data) != OK:
		return null
	return state


# Read the importer arrays directly. Generating a scene and reading its mesh back
# would require the rendering thread while the main thread may be joining us.
static func _read_car(job: DrivenLoad, path: String, close: bool, files: PackedStringArray) -> void:
	var geometry := read_geometry(path)
	if geometry == null:
		return
	var state := geometry.data
	var nodes := state.get_nodes()
	for node: GLTFNode in nodes:
		if node.mesh < 0:
			continue
		var source: ImporterMesh = state.get_meshes()[node.mesh].mesh
		if source.get_surface_count() < (2 if close else 1):
			return
		var transform := node.xform
		while node.parent >= 0:
			node = nodes[node.parent]
			transform = node.xform * transform
		job.mesh = ArrayMesh.new()
		for i in (2 if close else 1):
			var arrays := _drawn_arrays(source.get_surface_arrays(i), transform)
			if close and i == 0:
				_shape_car(job, arrays)
			job.mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {},
				IDS_CUSTOM << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT)
		break
	for file in files:
		var image := Image.load_from_file(file)
		if image != null and not image.is_empty():
			image.generate_mipmaps()
			job.images[file] = image


static func _shape_car(job: DrivenLoad, body: Array) -> void:
	job.uniforms = _brush_frames(body)
	job.uniforms[&"rear_hinges"] = _rear_hinges(body)
	job.uniforms[BACK_HINGES] = _back_hinges(body)
	job.uniforms[&"shutter_edges"] = _shutter_edges(body)
	job.driver = _has_part(body, DRIVER_DOOR_PART)


# One geometry per model, including the lorry whose two liveries share it.
var _driven: Dictionary[int, ArrayMesh] = {}
var _loads: Dictionary[int, DrivenLoad] = {}


func _model(index: int) -> int:
	if index >= looks.size():
		return -1
	# A tier-only lorry has separate texture files per look.
	return looks[index]["model"] if looks[index].has("closeup") else -2 - index


func prepared(index: int) -> ArrayMesh:
	return _driven.get(_model(index))


func request_car(index: int) -> void:
	var model := _model(index)
	if prepared(index) or _loads.has(model):
		return
	if model == -1:
		_driven[model] = _build_car_mesh()
		return
	var look: Dictionary = looks[index]
	var close := look.has("closeup")
	var maps: Dictionary = look.get("closeup", look)
	var path: String = maps.mesh if close else look.tiers[0]
	var files := PackedStringArray()
	for key in ["albedo", "orm", "emission", "normal"]:
		var file: String = maps.get(key, "")
		if file != "" and not _textures.has(file) and _shared_texture(file) == null:
			files.append(file)
	var job := DrivenLoad.new()
	_loads[model] = job
	job.task = WorkerThreadPool.add_task(_read_car.bind(job, path, close, files))


func finish_car(index: int, wait := false) -> bool:
	if prepared(index):
		return true
	var model := _model(index)
	var job: DrivenLoad = _loads[model]
	if job.task >= 0:
		if not wait and not WorkerThreadPool.is_task_completed(job.task):
			return false
		PerfDebug.step(&"car.join")
		WorkerThreadPool.wait_for_task_completion(job.task)
		job.task = -1
	PerfDebug.step(&"car.textures")
	while not job.images.is_empty():
		var path: String = job.images.keys()[0]
		if _shared_texture(path) == null:
			_store_texture(path, job.images[path])
		job.images.erase(path)
		if not wait:
			return false
	_loads.erase(model)
	PerfDebug.step(&"car.materials")
	var look: Dictionary = looks[index]
	var mesh := job.mesh
	if mesh == null:
		push_error("Could not read driven model: " + str(look.id))
		_driven[model] = mesh_for_bucket(index * TIERS)
		return true
	if look.has("closeup"):
		mesh.set_meta(BACK_HINGES, job.uniforms[BACK_HINGES])
		mesh.set_meta(HAS_DRIVER_DOOR, job.driver)
		mesh.set_meta(HAS_SHUTTER, job.uniforms[&"shutter_edges"] != Vector2.ZERO)
		var closeup: Dictionary = look.closeup
		var body := _body_material(look, closeup, "", look.paint, CLOSEUP_SHADER)
		var glass := ShaderMaterial.new()
		glass.shader = GLASS_SHADER
		glass.set_shader_parameter("albedo_texture", _texture(closeup.albedo))
		glass.set_shader_parameter("orm_texture", _texture(closeup.orm))
		for key: StringName in job.uniforms:
			body.set_shader_parameter(key, job.uniforms[key])
			if key in [&"rear_hinges", BACK_HINGES, &"shutter_edges"]:
				glass.set_shader_parameter(key, job.uniforms[key])
		mesh.surface_set_material(0, body)
		mesh.surface_set_material(1, glass)
	else:
		mesh.surface_set_material(0, _material(index))
	if lamps_enabled and (look.has("closeup") or look.has_tail_lamp):
		VehicleLamps.add_surfaces(mesh, "driven%d" % model, look.head_lamp, look.tail_lamp,
			_lamp_materials, draw_fade_m, look.has("closeup") or look.has_head_lamp)
	_driven[model] = mesh
	return true


func drain_loads() -> void:
	for job: DrivenLoad in _loads.values():
		if job.task >= 0:
			WorkerThreadPool.wait_for_task_completion(job.task)
	_loads.clear()


## Only the selected look may change the shared model's paint or moving parts.
func driven_mesh(index: int) -> ArrayMesh:
	request_car(index)
	finish_car(index, true)
	var mesh := prepared(index)
	if mesh.has_meta(HAS_DRIVER_DOOR):
		_set_palette(mesh.surface_get_material(0), looks[index], looks[index].paint)
		open_driver(mesh, Vector2.ZERO, 0.0)
		leave_seat(mesh, false)
		open_back(mesh, Vector2.ZERO)
		open_rear(mesh, 0.0, false)
		open_shutter(mesh, 0.0)
		turn_loader(mesh, 0.0, 0.0)
		spin_brushes(mesh, 0.0, 0.0)
	return mesh


# The outer edge of each rear door, x and z, the left one first; zero without doors.
static func _rear_hinges(arrays: Array) -> Vector4:
	var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var ids: PackedFloat32Array = arrays[Mesh.ARRAY_CUSTOM0]
	var out := Vector4.ZERO
	for i in points.size():
		var part := int(ids[i] + 0.5) & 255
		if part == 9 and points[i].x < out.x:
			out = Vector4(points[i].x, points[i].z, out.z, out.w)
		elif part == 10 and points[i].x > out.z:
			out = Vector4(out.x, out.y, points[i].x, points[i].z)
	return out


# The front edge of each back door, x and z, the left one first; zero for one that is missing: a lorry
# has only its cab's right one. A handle may stand out further than the skin the hinge is in, and a
# lorry's mirror much further.
static func _back_hinges(arrays: Array) -> Vector4:
	var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var ids: PackedFloat32Array = arrays[Mesh.ARRAY_CUSTOM0]
	var ahead := Vector2(INF, INF)
	var wide := Vector2.ZERO
	for i in points.size():
		var side := (int(ids[i] + 0.5) & 255) - BACK_DOOR_PART
		if side == 0 or side == 1:
			ahead[side] = minf(ahead[side], points[i].z)
			if points[i].y < MIRROR_FROM_M:
				wide[side] = maxf(wide[side], absf(points[i].x))
	var out := Vector4.ZERO
	if is_finite(ahead.x):
		out = Vector4(-wide.x + HINGE_IN_M, ahead.x, 0.0, 0.0)
	if is_finite(ahead.y):
		out.z = wide.y - HINGE_IN_M
		out.w = ahead.y
	return out


# How low and how high the shutter reaches; zero without one.
static func _shutter_edges(arrays: Array) -> Vector2:
	var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var ids: PackedFloat32Array = arrays[Mesh.ARRAY_CUSTOM0]
	var out := Vector2(INF, -INF)
	for i in points.size():
		if (int(ids[i]) & 255) == SHUTTER_PART:
			out = Vector2(minf(out.x, points[i].y), maxf(out.y, points[i].y))
	return out if out.is_finite() else Vector2.ZERO


static func _has_part(arrays: Array, part: int) -> bool:
	for id: float in arrays[Mesh.ARRAY_CUSTOM0] as PackedFloat32Array:
		if (int(id) & 255) == part:
			return true
	return false


static func _set_on(mesh: Mesh, key: StringName, value: Variant) -> void:
	for i in mini(mesh.get_surface_count(), 2):
		var material := mesh.surface_get_material(i) as ShaderMaterial
		if material != null:
			material.set_shader_parameter(key, value)


## Rolls the shutter of `mesh`, from driven_mesh(), up by a share of 1.
static func open_shutter(mesh: Mesh, share: float) -> void:
	_set_on(mesh, &"shutter_open", share)


## Turns the tailgate of `mesh`, a garbage truck's from driven_mesh(), and the lifter on it up, radians.
static func turn_loader(mesh: Mesh, tailgate: float, lifter: float) -> void:
	_set_on(mesh, &"tailgate_turn", tailgate)
	_set_on(mesh, &"lifter_turn", lifter)


## Turns the tailgate of `mesh`, from driven_mesh(), up about `axle`, its y and z, radians.
static func turn_tailgate(mesh: Mesh, axle: Vector2, up: float) -> void:
	_set_on(mesh, &"tailgate_axle", axle)
	_set_on(mesh, &"tailgate_turn", up)


## Whether nobody sits at the wheel of `mesh`, from driven_mesh().
static func leave_seat(mesh: Mesh, is_empty: bool) -> void:
	_set_on(mesh, &"seat_is_empty", is_empty)


## Opens the driver's door of `mesh`, from driven_mesh(), on its `hinge`, x and z, by a share of 1.
static func open_driver(mesh: Mesh, hinge: Vector2, share: float) -> void:
	_set_on(mesh, &"driver_hinge", hinge)
	_set_on(mesh, &"driver_open", share)


## Opens the back doors of `mesh`, from driven_mesh(), each by a share of 1, the left one first.
static func open_back(mesh: Mesh, shares: Vector2) -> void:
	_set_on(mesh, &"back_open", shares)


## Opens the rear doors of `mesh`, from driven_mesh(), by a share of 1; `is_empty` once the medics have
## its stretcher.
static func open_rear(mesh: Mesh, share: float, is_empty: bool) -> void:
	_set_on(mesh, &"rear_open", share)
	_set_on(mesh, &"bay_is_empty", is_empty)


# The disc brushes' middles and axes and the roots of their arms and hoses, as the uniforms of
# driven_brushes.gdshaderinc; empty without brushes. The discs are even all round, so the mean of a
# disc's points lies on its axis, and so does the sum of its upward normals.
static func _brush_frames(arrays: Array) -> Dictionary:
	var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var normals: PackedVector3Array = arrays[Mesh.ARRAY_NORMAL]
	var ids: PackedFloat32Array = arrays[Mesh.ARRAY_CUSTOM0]
	var middles: Array[Vector3] = [Vector3.ZERO, Vector3.ZERO]
	var axes: Array[Vector3] = [Vector3.ZERO, Vector3.ZERO]
	var counts: Array[int] = [0, 0]
	var roots := Vector2(-INF, -INF)
	for i in points.size():
		var packed := int(ids[i] + 0.5)
		var part := packed & 255
		if part < BRUSH_PART or part > BRUSH_PART + 5:
			continue
		var side := part - BRUSH_PART
		if side > 1:
			roots[side / 2 - 1] = maxf(roots[side / 2 - 1], points[i].z)
		elif packed >> 16 != BRISTLE_STUFF:
			middles[side] += points[i]
			counts[side] += 1
			if normals[i].y > 0.5:
				axes[side] += normals[i]
	if counts[0] == 0 or counts[1] == 0:
		return {}
	return {
		&"brush_centre_left": middles[0] / counts[0], &"brush_centre_right": middles[1] / counts[1],
		&"brush_axis_left": axes[0].normalized(), &"brush_axis_right": axes[1].normalized(),
		&"brush_roots": roots}


## Turns the disc brushes of `mesh`, from driven_mesh(), to `angle` radians, growing while they sweep the
## dirt to the middle, and lifts them with their arms by `lift_m` metres (0 sweeps, about 0.2 drives).
## Does nothing to a vehicle without brushes.
static func spin_brushes(mesh: Mesh, angle: float, lift_m: float) -> void:
	var material := mesh.surface_get_material(0) as ShaderMaterial
	if material != null:
		material.set_shader_parameter("brush_angle", fposmod(angle, TAU))
		material.set_shader_parameter("brush_lift_m", lift_m)


## A tier's surface arrays in the drawn frame, read once a revision. Empty when it cannot be read.
func _tier(path: String) -> Array:
	if _tier_arrays.has(path):
		return _tier_arrays[path]
	var surfaces := _import_surfaces(path)
	if surfaces.size() > 1:
		push_warning("Vehicle tier has more than one surface; drawing the first: " + path)
	var arrays: Array = surfaces[0] if not surfaces.is_empty() else []
	_tier_arrays[path] = arrays
	return arrays


# The surface arrays of the first mesh in the GLB at `path`, in the drawn frame.
func _import_surfaces(path: String) -> Array:
	var geometry := read_geometry(path)
	if geometry == null:
		push_error("Vehicle tier could not be read: " + path)
		return []
	var scene := geometry.scene()
	if scene == null:
		push_error("Vehicle tier has no scene: " + path)
		return []
	var surfaces := []
	var instance := _first_mesh_instance(scene)
	if instance != null and instance.mesh != null:
		for surface in instance.mesh.get_surface_count():
			surfaces.append(_drawn_arrays(instance.mesh.surface_get_arrays(surface), _scene_transform(instance, scene)))
	scene.free()
	return surfaces


# The tier in the frame cars are drawn in: the node transform, then half a turn about Y (x and z
# negated exactly). The ids move from COLOR to CUSTOM0, their three bytes packed in one exact
# whole number (`RENDER-65`, `RENDER-70`, docs/vehicles.md "Mesh loading and the reader"): the
# Compatibility renderer multiplies COLOR by an instance colour a MultiMesh without colours never
# wrote.
static func _drawn_arrays(arrays: Array, node: Transform3D) -> Array:
	var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	for i in vertices.size():
		var v := node * vertices[i]
		vertices[i] = Vector3(-v.x, v.y, -v.z)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	if arrays[Mesh.ARRAY_NORMAL] is PackedVector3Array:
		var normals: PackedVector3Array = arrays[Mesh.ARRAY_NORMAL]
		var normal_basis := node.basis.inverse().transposed()
		for i in normals.size():
			var n := (normal_basis * normals[i]).normalized()
			normals[i] = Vector3(-n.x, n.y, -n.z)
		arrays[Mesh.ARRAY_NORMAL] = normals
	if arrays[Mesh.ARRAY_TANGENT] is PackedFloat32Array:
		var tangents: PackedFloat32Array = arrays[Mesh.ARRAY_TANGENT]
		for i in range(0, tangents.size(), 4):
			var t := (node.basis * Vector3(tangents[i], tangents[i + 1], tangents[i + 2])).normalized()
			tangents[i] = -t.x
			tangents[i + 1] = t.y
			tangents[i + 2] = -t.z
		arrays[Mesh.ARRAY_TANGENT] = tangents
	if arrays[Mesh.ARRAY_COLOR] is PackedColorArray:
		var colors: PackedColorArray = arrays[Mesh.ARRAY_COLOR]
		var ids := PackedFloat32Array()
		ids.resize(colors.size())
		for i in colors.size():
			var c := colors[i]
			ids[i] = float(int(roundf(c.r * 255.0)) | int(roundf(c.g * 255.0)) << 8
				| int(roundf(c.b * 255.0)) << 16)
		arrays[Mesh.ARRAY_CUSTOM0] = ids
		arrays[Mesh.ARRAY_COLOR] = null
	return arrays


# The GLB with its JSON chunk's images, textures and samplers and the material's texture slots
# taken out: the body shader binds the maps itself, so the importer neither decodes them nor tries
# to load an external `keep` file as a resource. Mesh data is untouched. Empty when `glb` is not a
# GLB with a JSON chunk first.
static func _without_textures(glb: PackedByteArray) -> PackedByteArray:
	if glb.size() < 20 or glb.decode_u32(0) != 0x46546c67 or glb.decode_u32(16) != 0x4e4f534a:
		return PackedByteArray()
	var json_length := glb.decode_u32(12)
	var doc = JSON.parse_string(glb.slice(20, 20 + json_length).get_string_from_utf8())
	if not doc is Dictionary:
		return PackedByteArray()
	for key in ["images", "textures", "samplers"]:
		doc.erase(key)
	for material: Dictionary in doc.get("materials", []):
		for key in ["normalTexture", "occlusionTexture", "emissiveTexture"]:
			material.erase(key)
		var pbr: Dictionary = material.get("pbrMetallicRoughness", {})
		pbr.erase("baseColorTexture")
		pbr.erase("metallicRoughnessTexture")
	var json := JSON.stringify(doc, "", false, true).to_utf8_buffer()
	while json.size() % 4 != 0:
		json.append(0x20)
	var rest := glb.slice(20 + json_length)
	var out := PackedByteArray()
	out.resize(20)
	out.encode_u32(0, 0x46546c67)
	out.encode_u32(4, 2)
	out.encode_u32(8, 20 + json.size() + rest.size())
	out.encode_u32(12, json.size())
	out.encode_u32(16, 0x4e4f534a)
	out.append_array(json)
	out.append_array(rest)
	return out


static func _first_mesh_instance(node: Node) -> MeshInstance3D:
	if node is MeshInstance3D:
		return node
	for child in node.get_children():
		var found := _first_mesh_instance(child)
		if found != null:
			return found
	return null


static func _scene_transform(node: Node, root: Node) -> Transform3D:
	var transform := Transform3D.IDENTITY
	while node != null and node != root:
		if node is Node3D:
			transform = (node as Node3D).transform * transform
		node = node.get_parent()
	return transform


func _material(look_index: int) -> ShaderMaterial:
	if _materials.has(look_index):
		return _materials[look_index]
	var look: Dictionary = looks[look_index]
	_materials[look_index] = _body_material(look, look, look["normal"], look["paint"])
	return _materials[look_index]


# The body shader with `look`'s palette and wheels and the maps in `maps`.
func _body_material(look: Dictionary, maps: Dictionary, normal: String, painted: bool, shader := BODY_SHADER) -> ShaderMaterial:
	var material := ShaderMaterial.new()
	material.shader = shader
	material.set_shader_parameter("albedo_texture", _texture(maps["albedo"]))
	material.set_shader_parameter("orm_texture", _texture(maps["orm"]))
	material.set_shader_parameter("emission_texture", _texture(maps["emission"]))
	material.set_shader_parameter("has_normal", normal != "")
	if normal != "":
		material.set_shader_parameter("normal_texture", _texture(normal))
	_set_palette(material, look, painted)
	var wheels := PackedVector4Array()
	wheels.resize(WHEEL_SLOTS)
	var centres: PackedVector4Array = look["wheels"]
	for i in mini(centres.size(), WHEEL_SLOTS):
		wheels[i] = centres[i]
	material.set_shader_parameter("wheels", wheels)
	if draw_fade_m != Vector2.ZERO:
		material.set_shader_parameter("draw_fade_m", draw_fade_m)
	return material


static func _set_palette(material: ShaderMaterial, look: Dictionary, painted: bool) -> void:
	material.set_shader_parameter("paint_enabled", painted)
	var palette := PackedVector3Array()
	palette.resize(PALETTE_SIZE)
	var colours: PackedColorArray = look["palette"]
	for i in mini(colours.size(), PALETTE_SIZE):
		palette[i] = Vector3(colours[i].r, colours[i].g, colours[i].b)
	material.set_shader_parameter("palette", palette)


# Bucket `bucket`'s tier material: the look's, keeping the cars in the tier's band of the
# catalogue's tier starts, `[start, next start)`, the last one unbounded.
func _tier_material(bucket: int) -> ShaderMaterial:
	if _tier_materials.has(bucket):
		return _tier_materials[bucket]
	var starts: PackedFloat32Array = looks[bucket / TIERS]["tier_starts_m"]
	var tier := bucket % TIERS
	var material := _material(bucket / TIERS).duplicate() as ShaderMaterial
	material.set_shader_parameter("tier_band_m",
		Vector2(starts[tier], starts[tier + 1] if tier + 1 < starts.size() else 1.0e30))
	_tier_materials[bucket] = material
	return material


func _store_texture(path: String, image: Image) -> Texture2D:
	var texture := ImageTexture.create_from_image(image)
	_shared_textures[path] = weakref(texture)
	_textures[path] = texture
	return texture


func _shared_texture(path: String) -> Texture2D:
	var shared: WeakRef = _shared_textures.get(path)
	var texture: Texture2D = shared.get_ref() if shared != null else null
	if texture != null:
		_textures[path] = texture
	return texture


func _texture(path: String) -> Texture2D:
	if _textures.has(path):
		return _textures[path]
	var texture := _shared_texture(path)
	if texture != null:
		return texture
	var image := Image.load_from_file(path)
	if image != null and not image.is_empty():
		image.generate_mipmaps()
		return _store_texture(path, image)
	else:
		push_error("Vehicle texture could not be read: " + path)
	_textures[path] = texture
	return texture


## The last fallback with no vehicle model: a box car the size of the car class box (4.5 × 1.8 m,
## nose at -Z), body and cabin, through the building shader.
func _build_car_mesh() -> ArrayMesh:
	# Plain Arrays (reference types) so the helpers append to the caller's arrays.
	var verts: Array = []
	var norms: Array = []
	_add_box(verts, norms, Vector3(-0.9, 0.0, -2.25), Vector3(0.9, 0.7, 2.25))
	# The cabin starts at y = 0 so its faces seal the body's open ends at z = ±1.1.
	_add_box(verts, norms, Vector3(-0.85, 0.0, -1.1), Vector3(0.85, 1.45, 1.1))
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array(verts)
	arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array(norms)
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	var mat := StandardMaterial3D.new()
	mat.albedo_color = Color(0.62, 0.64, 0.66)
	mat.roughness = 0.8
	mat.metallic = 0.0
	mat.disable_receive_shadows = true
	mesh.surface_set_material(0, WindowMaterials.create(mat, false, WindowMaterials.DEFAULT_BRIGHTNESS, draw_fade_m))
	if lamps_enabled:
		VehicleLamps.add_surfaces(mesh, "procedural", Vector3(0.6, 0.55, -2.25), Vector3(0.65, 0.6, 2.25),
			_lamp_materials, draw_fade_m)
	return mesh


func _add_box(verts: Array, norms: Array, mn: Vector3, mx: Vector3) -> void:
	var x0 := mn.x; var y0 := mn.y; var z0 := mn.z
	var x1 := mx.x; var y1 := mx.y; var z1 := mx.z
	_add_quad(verts, norms, Vector3(x1,y0,z1), Vector3(x1,y0,z0), Vector3(x1,y1,z0), Vector3(x1,y1,z1), Vector3.RIGHT)
	_add_quad(verts, norms, Vector3(x0,y0,z0), Vector3(x0,y0,z1), Vector3(x0,y1,z1), Vector3(x0,y1,z0), Vector3.LEFT)
	_add_quad(verts, norms, Vector3(x0,y1,z1), Vector3(x1,y1,z1), Vector3(x1,y1,z0), Vector3(x0,y1,z0), Vector3.UP)
	_add_quad(verts, norms, Vector3(x0,y0,z0), Vector3(x1,y0,z0), Vector3(x1,y0,z1), Vector3(x0,y0,z1), Vector3.DOWN)
	_add_quad(verts, norms, Vector3(x0,y0,z1), Vector3(x1,y0,z1), Vector3(x1,y1,z1), Vector3(x0,y1,z1), Vector3.BACK)
	_add_quad(verts, norms, Vector3(x1,y0,z0), Vector3(x0,y0,z0), Vector3(x0,y1,z0), Vector3(x1,y1,z0), Vector3.FORWARD)


func _add_quad(verts: Array, norms: Array,
			   a: Vector3, b: Vector3, c: Vector3, d: Vector3, n: Vector3) -> void:
	# The corners run counter-clockwise seen from outside; Godot's front face is clockwise.
	verts.append(a); verts.append(c); verts.append(b)
	verts.append(a); verts.append(d); verts.append(c)
	for _i in 6:
		norms.append(n)


## The menu's pipeline prewarm template of the cars (`RENDER-43`): the body shader with the fade
## (any band selects it) on the tiers' vertex format (positions, normals, tangents, the ids in
## CUSTOM0 as one float, UVs).
static func pipeline_prewarm_surfaces() -> Array:
	var format := BODY_FORMAT
	var body := PipelineTemplate.bare(BODY_SHADER)
	body.set_shader_parameter("draw_fade_m", Vector2.ONE)
	return [[PipelineTemplate.format_mesh(format, false, IDS_CUSTOM), body],
		[PipelineTemplate.format_mesh(format, false, IDS_CUSTOM), PipelineTemplate.bare(GLASS_SHADER)]]


static func pipeline_prewarm_driven() -> Array:
	return [[PipelineTemplate.format_mesh(BODY_FORMAT, false, IDS_CUSTOM), PipelineTemplate.bare(CLOSEUP_SHADER)]]

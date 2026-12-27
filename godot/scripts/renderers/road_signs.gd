# SPDX-License-Identifier: GPL-3.0-or-later

## Cosmetic Finnish road signs. Rust supplies five floats per pose: chunk-local pole-base
## x, y, z, yaw about +Y, model index. This renderer only batches those transforms.
extends Node3D

const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const SceneLightingConfig := preload("res://scripts/core/scene_lighting.gd")
const PipelineTemplate := preload("res://scripts/renderers/pipeline_template.gd")
const MODEL_DIR := "res://assets/models/road_signs/"
# Indexed by Rust RoadSignKind. B1/B6 are assets for later, never placed here. B5-D2 is B5.glb
# with the D2 disc added under its triangle (`_add_roundabout_disc`); E1-B5-D2 is that with
# E1-1.glb's plate raised above the triangle on the same pole (`_append_glb`).
const MODELS: Array[String] = [
	"E1-1", "E1-2", "C32-30", "C32-40", "C32-50", "C32-60", "C32-80",
	"A1.1", "A1.2", "A2.1", "A2.2",
	# Descents (A3.2: the car points down the slope), then ascents (A3.1).
	"A3.2-8", "A3.2-10", "A3.2-12", "A3.2-14", "A3.2-16", "A3.2-18",
	"A3.1-8", "A3.1-10", "A3.1-12", "A3.1-14", "A3.1-16", "A3.1-18", "A9", "B5-D2", "E1-B5-D2",
	"C32-20", "C32-70", "C32-100", "C32-120",
	MARKER_POST, CULVERT,
]
# A country road's marker post (`ROAD-152`): no GLB, built by `_marker_post`.
const MARKER_POST := "marker-post"
const CULVERT := "culvert"
# From here a post is a third of a pixel wide and two high: its chunk's batch ends unseen, measured
# from the batch's nearest corner.
const MARKER_POST_RANGE_M := 600.0
# A flattened tube 120 mm across the road and 50 mm along it (Finnish guidance: a 80-150 mm face),
# 1.05 m high, with a black band whose edges fall towards the road.
const POST_SIZE_M := Vector3(0.12, 1.05, 0.05)
const POST_BAND_M := Vector2(0.67, 0.93)
const POST_SLANT := 0.35
const POST_REFLECTOR_M := Vector2(0.05, 0.17)
const POST_ROUND_RADIUS_M := 0.03
# E1-B5-D2: E1-1's plate (2.0-2.6 m in its GLB) is raised to stand 6 cm above B5's triangle top
# (2.789 m), and E1-1's pole base moves up to B5's pole top (2.671 m), so one pole runs through.
const CROSSING_ON_RING_LIFT_M := 0.85
const B5_POLE_TOP_M := 2.671
const D2_BLUE_RADIUS_FRACTION := 0.95
# D2's 0.30 m disc hangs 5 cm below B5's triangle tip (2.0 m in B5.glb), not over it.
const D2_CENTRE_Y_M := 1.65
# The atlas signs' own sign blue (Väylä's #005EB8), back grey and finish, so D2 matches E1 beside it.
const SIGN_BLUE := Color8(0, 94, 184)
const SIGN_BACK_GREY := Color8(154, 159, 160)
const SIGN_METALLIC := 0.18
const SIGN_ROUGHNESS := 0.46
# GLB contract (validation.json/build.log and export_validation.json): metres, ground-origin
# pole base, +Y up, +Z is the printed front. One mesh/surface and one embedded atlas material
# per model, no authored LODs (E1: 72 triangles, C32: 216). No three-LOD light-model lookup.
# The shared atlas UVs and imported mesh transform are retained. Published dimensions are
# look-dev assumptions (dimensions_verified=false); runtime import was not tested upstream.
static var _meshes: Array[ArrayMesh] = []
var _chunks: Dictionary = {}
## Each chunk's origin and signs as Rust gave them, for the driven car (`drive_obstacles.gd`).
var poses: Dictionary = {}

func set_chunk(key: Vector2i, origin: Vector3, signs: PackedFloat32Array) -> void:
	remove_chunk(key)
	if signs.size() < 5:
		return
	poses[key] = [origin, signs]
	_ensure_meshes()
	var buckets: Array = []
	buckets.resize(MODELS.size())
	for kind in MODELS.size():
		buckets[kind] = []
	for i in range(0, signs.size() - 4, 5):
		var kind := int(signs[i + 4])
		if kind < 0 or kind >= MODELS.size() or _meshes[kind] == null:
			continue
		var base := Vector3(signs[i], signs[i + 1], signs[i + 2])
		# +Z front rotated about +Y points to (sin yaw, 0, cos yaw), matching Rust.
		(buckets[kind] as Array).append(Transform3D(Basis(Vector3.UP, signs[i + 3]), base))
	var root := Node3D.new()
	root.name = "RoadSigns_%d_%d" % [key.x, key.y]
	root.position = origin
	for kind in MODELS.size():
		var transforms: Array = buckets[kind]
		if transforms.is_empty():
			continue
		var multimesh := MultiMesh.new()
		multimesh.transform_format = MultiMesh.TRANSFORM_3D
		multimesh.mesh = _meshes[kind]
		multimesh.instance_count = transforms.size()
		for i in transforms.size():
			multimesh.set_instance_transform(i, transforms[i])
		var instance := MultiMeshInstance3D.new()
		instance.name = MODELS[kind]
		instance.multimesh = multimesh
		if MODELS[kind] == CULVERT:
			SceneLightingConfig.apply_shadow_policy(instance, SceneLightingConfig.SHADOW_RECEIVER_ONLY, "road_signs")
			instance.visibility_range_end = 100.0 + 0.5 * multimesh.get_aabb().size.length()
		elif MODELS[kind] == MARKER_POST:
			# A post's shadow is a hand's width of the verge's grass.
			SceneLightingConfig.apply_shadow_policy(instance, SceneLightingConfig.SHADOW_RECEIVER_ONLY, "road_signs")
			instance.visibility_range_end = MARKER_POST_RANGE_M + 0.5 * multimesh.get_aabb().size.length()
		else:
			SceneLightingConfig.apply_shadow_policy(instance, SceneLightingConfig.SHADOW_STATIC_CASTER, "road_signs")
		root.add_child(instance)
	add_child(root)
	_chunks[key] = root

## Lays the `nth` sign of `kind` in chunk `key` on the ground, away from `push`. It stands again
## when its chunk is next built.
func knock_over(key: Vector2i, kind: int, nth: int, push: Vector2) -> void:
	var root: Node3D = _chunks.get(key)
	var instance := root.get_node_or_null(MODELS[kind]) as MultiMeshInstance3D if root != null else null
	if instance == null or nth >= instance.multimesh.instance_count or push.is_zero_approx():
		return
	var standing := instance.multimesh.get_instance_transform(nth)
	var axis := Vector3(push.y, 0.0, -push.x).normalized()
	var fall := func(angle: float) -> void:
		instance.multimesh.set_instance_transform(nth, Transform3D(Basis(axis, angle) * standing.basis, standing.origin))
	var tween := instance.create_tween()
	tween.tween_method(fall, 0.0, deg_to_rad(86.0), 0.35).set_ease(Tween.EASE_IN).set_trans(Tween.TRANS_QUAD)


func remove_chunk(key: Vector2i) -> void:
	poses.erase(key)
	if not _chunks.has(key):
		return
	var root: Node3D = _chunks[key]
	_chunks.erase(key)
	root.queue_free()

func clear() -> void:
	for key in _chunks.keys():
		remove_chunk(key)

## The menu's pipeline prewarm templates (`RENDER-43`): the signs' two-sided variant of the
## building shader on the sign models' vertex format (positions, normals, tangents, UVs) and on
## the roundabout disc's, plus the vertex-coloured pipe.
static func pipeline_prewarm_surfaces() -> Array:
	var source := StandardMaterial3D.new()
	source.cull_mode = BaseMaterial3D.CULL_DISABLED
	var material := WindowMaterials.create(source, false, 0.0)
	var disc := Mesh.ARRAY_FORMAT_NORMAL | Mesh.ARRAY_FORMAT_TANGENT
	var pipe := _culvert()
	return [[PipelineTemplate.format_mesh(disc | Mesh.ARRAY_FORMAT_TEX_UV), material],
		[PipelineTemplate.format_mesh(disc), material], [pipe, pipe.surface_get_material(0)]]

static func _ensure_meshes() -> void:
	if not _meshes.is_empty():
		return
	for model_name in MODELS:
		if model_name == CULVERT:
			_meshes.append(_culvert())
			continue
		if model_name == MARKER_POST:
			_meshes.append(_marker_post())
			continue
		var mesh := ArrayMesh.new()
		var ring := model_name.ends_with("B5-D2")
		var loaded := _append_glb(mesh, "B5" if ring else model_name)
		if loaded and ring:
			_add_roundabout_disc(mesh)
		if loaded and model_name == "E1-B5-D2":
			loaded = _append_glb(mesh, "E1-1", CROSSING_ON_RING_LIFT_M, B5_POLE_TOP_M)
		if not loaded:
			push_error("road_signs: %s lacks its sign mesh" % model_name)
			mesh = null
		_meshes.append(mesh)

# Appends a sign GLB's one mesh to `mesh` with its node transform baked in. A positive `lift`
# raises the sign by that much and moves its pole base (the vertices at the ground) to `pole_floor`.
static func _append_glb(mesh: ArrayMesh, source_name: String, lift := 0.0, pole_floor := 0.0) -> bool:
	var scene := load(MODEL_DIR + source_name + ".glb") as PackedScene
	if scene == null:
		return false
	var model := scene.instantiate()
	var node := model as MeshInstance3D
	if node == null:
		# Godot replaces "." in imported node names (A1.1 becomes A1_1).
		node = model.find_child(source_name.validate_node_name(), true, false) as MeshInstance3D
	if node == null:
		model.free()
		return false
	# Each GLB has one surface. Bake its node transform into the shared mesh once.
	for surface in node.mesh.get_surface_count():
		var arrays := node.mesh.surface_get_arrays(surface)
		var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
		var normals: PackedVector3Array = arrays[Mesh.ARRAY_NORMAL]
		for i in vertices.size():
			vertices[i] = node.transform * vertices[i]
			if lift > 0.0:
				vertices[i].y = pole_floor if vertices[i].y < 0.001 else vertices[i].y + lift
			if i < normals.size():
				normals[i] = (node.transform.basis * normals[i]).normalized()
		arrays[Mesh.ARRAY_VERTEX] = vertices
		arrays[Mesh.ARRAY_NORMAL] = normals
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		var material := node.get_active_material(surface) as BaseMaterial3D
		if material != null:
			# Shared scene-material factory; brightness zero gives the atlas no emission.
			mesh.surface_set_material(mesh.get_surface_count() - 1, WindowMaterials.create(material, false, 0.0))
	model.free()
	return true

# D2 sits below the B5 triangle on the same pole: a blue disc inside a white rim, three white
# arrows running counterclockwise, on a grey plate that is its back from behind. Code-native geometry on the
# shared cloud-shadow material, as the atlas signs.
static func _add_roundabout_disc(mesh: ArrayMesh) -> void:
	var blue := SurfaceTool.new()
	var white := SurfaceTool.new()
	var grey := SurfaceTool.new()
	blue.begin(Mesh.PRIMITIVE_TRIANGLES)
	white.begin(Mesh.PRIMITIVE_TRIANGLES)
	grey.begin(Mesh.PRIMITIVE_TRIANGLES)
	var origin := Vector3(0, D2_CENTRE_Y_M, 0.012)
	var back := origin - Vector3(0, 0, 0.004)
	for step in 48:
		var a := TAU * float(step) / 48.0
		var b := TAU * float(step + 1) / 48.0
		var rim_a := Vector3(cos(a), sin(a), 0) * 0.30
		var rim_b := Vector3(cos(b), sin(b), 0) * 0.30
		# The white rim is 15 mm of the 600 mm disc, as on the printed sign.
		var inner_a := rim_a * D2_BLUE_RADIUS_FRACTION
		var inner_b := rim_b * D2_BLUE_RADIUS_FRACTION
		_sign_triangle(blue, origin, origin + inner_a, origin + inner_b)
		_sign_triangle(white, origin + inner_a, origin + rim_a, origin + rim_b)
		_sign_triangle(white, origin + inner_a, origin + rim_b, origin + inner_b)
		_sign_triangle(grey, back, back + rim_a, back + rim_b)
	for arrow in 3:
		var start := TAU * float(arrow) / 3.0
		for step in 12:
			var a := start + float(step) * 1.35 / 12.0
			var b := start + float(step + 1) * 1.35 / 12.0
			var p := origin + Vector3(0, 0, 0.004)
			var v0 := p + Vector3(cos(a), sin(a), 0) * 0.19
			var v1 := p + Vector3(cos(b), sin(b), 0) * 0.19
			var v2 := p + Vector3(cos(a), sin(a), 0) * 0.14
			var v3 := p + Vector3(cos(b), sin(b), 0) * 0.14
			_sign_triangle(white, v0, v1, v2)
			_sign_triangle(white, v2, v1, v3)
		var angle := start + 1.35
		var tip := origin + Vector3(cos(angle), sin(angle), 0) * 0.165 + Vector3(0, 0, 0.004)
		var tangent := Vector3(-sin(angle), cos(angle), 0)
		var radial := Vector3(cos(angle), sin(angle), 0)
		_sign_triangle(white, tip + tangent * 0.09, tip - radial * 0.075 - tangent * 0.025, tip + radial * 0.075 - tangent * 0.025)
	for entry: Array in [[blue, SIGN_BLUE], [white, Color.WHITE], [grey, SIGN_BACK_GREY]]:
		var material := StandardMaterial3D.new()
		material.albedo_color = entry[1]
		material.cull_mode = BaseMaterial3D.CULL_DISABLED
		material.metallic = SIGN_METALLIC
		material.roughness = SIGN_ROUGHNESS
		entry[0].set_material(WindowMaterials.create(material, false, 0.0))
		entry[0].commit(mesh)

static func _sign_triangle(surface: SurfaceTool, a: Vector3, b: Vector3, c: Vector3) -> void:
	for point: Vector3 in [a, b, c]:
		surface.set_normal(Vector3(0, 0, 1))
		surface.add_vertex(point)

# One surface on the signs' own shader and vertex format, coloured by a three-colour strip. Its
# front (+Z), met with the post on the driver's right and the road on -X, has one tall reflector;
# its back two round ones.
static func _marker_post() -> ArrayMesh:
	var strip := Image.create(12, 4, false, Image.FORMAT_RGB8)
	strip.fill_rect(Rect2i(0, 0, 4, 4), Color(0.86, 0.86, 0.84))
	strip.fill_rect(Rect2i(4, 0, 4, 4), Color(0.05, 0.05, 0.055))
	strip.fill_rect(Rect2i(8, 0, 4, 4), Color(0.93, 0.94, 0.95))
	var white := Vector2(2.0 / 12.0, 0.5)
	var black := Vector2(6.0 / 12.0, 0.5)
	var reflector := Vector2(10.0 / 12.0, 0.5)
	var surface := SurfaceTool.new()
	surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	var half := Vector2(POST_SIZE_M.x, POST_SIZE_M.z) * 0.5
	# Counterclockwise from above: flat faces front and back, rounded to an edge at the sides.
	var outline: Array[Vector2] = [Vector2(half.x * 0.6, half.y), Vector2(half.x, 0.0),
		Vector2(half.x * 0.6, -half.y), Vector2(-half.x * 0.6, -half.y), Vector2(-half.x, 0.0),
		Vector2(-half.x * 0.6, half.y)]
	# The foot goes 0.15 m into the ground, so a sloping verge shows no gap.
	var levels := [Vector2(-0.15, 0.0), Vector2(POST_BAND_M.x, POST_SLANT),
		Vector2(POST_BAND_M.y, POST_SLANT), Vector2(POST_SIZE_M.y, POST_SLANT)]
	var point := func(level: int, i: int) -> Vector3:
		var at := outline[i % outline.size()]
		return Vector3(at.x, levels[level].x + levels[level].y * at.x, at.y)
	for level in levels.size() - 1:
		surface.set_uv(black if level == 1 else white)
		for i in outline.size():
			var side := outline[(i + 1) % outline.size()] - outline[i]
			_post_quad(surface, point.call(level, i), point.call(level, i + 1),
				point.call(level + 1, i + 1), point.call(level + 1, i), Vector3(-side.y, 0.0, side.x).normalized())
	surface.set_uv(white)
	var top := levels.size() - 1
	for i in range(1, outline.size() - 1):
		_post_triangle(surface, point.call(top, 0), point.call(top, i), point.call(top, i + 1),
			Vector3(-POST_SLANT, 1.0, 0.0).normalized())
	surface.set_uv(reflector)
	var middle := (POST_BAND_M.x + POST_BAND_M.y) * 0.5
	var tall := POST_REFLECTOR_M * 0.5
	var front := half.y + 0.003
	_post_quad(surface, Vector3(-tall.x, middle - tall.y, front), Vector3(tall.x, middle - tall.y, front),
		Vector3(tall.x, middle + tall.y, front), Vector3(-tall.x, middle + tall.y, front), Vector3.BACK)
	for height: float in [middle - 0.055, middle + 0.055]:
		var rim: Array[Vector3] = []
		for i in 8:
			rim.append(Vector3(cos(TAU * float(i) / 8.0) * POST_ROUND_RADIUS_M,
				height + sin(TAU * float(i) / 8.0) * POST_ROUND_RADIUS_M, -front))
		for i in range(1, 7):
			_post_triangle(surface, rim[0], rim[i], rim[i + 1], Vector3.FORWARD)
	surface.generate_tangents()
	var material := StandardMaterial3D.new()
	material.albedo_texture = ImageTexture.create_from_image(strip)
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	# Weathered plastic: at the signs' gloss the black band mirrored the sky and read as navy.
	material.roughness = 0.75
	material.metallic_specular = 0.15
	surface.set_material(WindowMaterials.create(material, false, 0.0))
	return surface.commit()

static func _post_quad(surface: SurfaceTool, a: Vector3, b: Vector3, c: Vector3, d: Vector3, normal: Vector3) -> void:
	_post_triangle(surface, a, b, c, normal)
	_post_triangle(surface, a, c, d, normal)

# Wound clockwise seen from `normal`, Godot's front: the two-sided shader flips a back face's normal.
static func _post_triangle(surface: SurfaceTool, a: Vector3, b: Vector3, c: Vector3, normal: Vector3) -> void:
	var forward := (b - a).cross(c - a).dot(normal) < 0.0
	surface.set_normal(normal)
	for point: Vector3 in ([a, b, c] if forward else [a, c, b]):
		surface.add_vertex(point)

# A concrete sleeve facing +Z. The back runs into the rising bank.
static func _culvert() -> ArrayMesh:
	var surface := SurfaceTool.new()
	surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	var centre := Vector3.UP * 0.09
	var back := Vector3.FORWARD * 2.4
	var recess := Vector3.FORWARD * 0.23
	for i in 16:
		var a := Vector3(cos(TAU * i / 16.0), sin(TAU * i / 16.0), 0.0)
		var b := Vector3(cos(TAU * (i + 1) / 16.0), sin(TAU * (i + 1) / 16.0), 0.0)
		var outside := (a + b).normalized()
		var p := centre + a * 0.23
		var q := centre + b * 0.23
		var u := centre + a * 0.18
		var v := centre + b * 0.18
		surface.set_color(Color(0.3, 0.3, 0.27))
		_post_quad(surface, p, q, q + back, p + back, outside)
		surface.set_color(Color(0.4, 0.39, 0.35))
		_post_quad(surface, p, q, v, u, Vector3.BACK)
		surface.set_color(Color(0.19, 0.18, 0.16))
		_post_quad(surface, u, v, v + recess, u + recess, -outside)
		surface.set_color(Color(0.035, 0.036, 0.032))
		_post_triangle(surface, centre + recess, u + recess, v + recess, Vector3.BACK)
	var material := StandardMaterial3D.new()
	material.vertex_color_use_as_albedo = true
	material.roughness = 0.92
	surface.set_material(WindowMaterials.create(material, false, 0.0))
	return surface.commit()

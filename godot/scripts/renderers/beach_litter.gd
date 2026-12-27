# SPDX-License-Identifier: GPL-3.0-or-later

## What lies on a painted beach near the camera (`VEG-58`): pebbles, twigs, cones, and scraps of
## straw, needles and leaves. Where each lies is get_beach_litter's; this node draws them.
##
## One MultiMesh a kind holds every piece within REACH_M, thinning out over FADE_M, so a beach in
## view costs at most four draws and its shadows none. The ground is read a CHUNK_M square at a
## time, one a frame, and the draws are filled again when the camera has moved to other squares or
## the beach, the ground or a road under them changed, looked for every POLL_FRAMES. Without a beach
## in reach nothing is drawn. Filling is O(pieces in reach), a few hundred.
extends Node3D

const TreeSpecies := preload("res://scripts/renderers/tree_species.gd")
const VegetationPack := preload("res://scripts/renderers/vegetation_pack.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")

const CHUNK_M := 32.0
const REACH_M := 45.0
const FADE_M := Vector2(26.0, 45.0)
const POLL_FRAMES := 20
const PIECE_FLOATS := 9
# get_beach_litter's kinds, in order.
const KINDS := ["pebble", "twig", "cone", "scraps"]
# How deep a piece of scale 1 sits in the sand, metres.
const SUNK_M := [0.012, 0.002, 0.008, -0.004]

## The SimulationNode the pieces are read from.
var simulation_node: Node
## The terrain renderer, which knows how each patch draws its ground.
var terrain: Node
## The pieces drawn at the last filling.
var pieces_drawn := 0
var _draws: Array[MultiMeshInstance3D] = []
# Chunk origin -> its packed pieces.
var _chunks := {}
var _wanted: Array[Vector2] = []
var _missing: Array[Vector2] = []
var _state := []
var _stale := false

func _process(_delta: float) -> void:
	var camera := get_viewport().get_camera_3d()
	if camera == null or simulation_node == null:
		return
	if not _missing.is_empty():
		var origin: Vector2 = _missing.pop_back()
		_chunks[origin] = simulation_node.get_beach_litter(origin, CHUNK_M)
		_stale = true
	elif _stale:
		_stale = false
		_fill()
	elif Engine.get_process_frames() % POLL_FRAMES == 0:
		_look(camera.global_position)

# Finds the squares about the eye, and reads again those that are new, or all once an edit moved
# their revisions.
func _look(eye: Vector3) -> void:
	var at := Vector2(eye.x, eye.z)
	var first := ((at - Vector2.ONE * REACH_M) / CHUNK_M).floor()
	var last := ((at + Vector2.ONE * REACH_M) / CHUNK_M).floor()
	var span := (last - first + Vector2.ONE) * CHUNK_M
	var low := first * CHUNK_M
	var wide := maxf(span.x, span.y)
	# The level loaded, the land type, and what stands on or shapes the ground.
	var state := [simulation_node.get_biome_generation(low, wide),
		simulation_node.get_floor_revision(low, wide), _ground_drawing(low, wide)]
	var wanted: Array[Vector2] = []
	for x in range(int(first.x), int(last.x) + 1):
		for z in range(int(first.y), int(last.y) + 1):
			wanted.append(Vector2(x, z) * CHUNK_M)
	if wanted == _wanted and state == _state:
		return
	# The revisions are the whole window's, so any that moved read all of it again.
	if state != _state:
		_chunks.clear()
	_wanted = wanted
	_state = state
	for origin: Vector2 in _chunks.keys():
		if not wanted.has(origin):
			_chunks.erase(origin)
	_missing.clear()
	for origin in wanted:
		if not _chunks.has(origin):
			_missing.append(origin)
	_stale = true

# Which patches under the square the terrain draws as graded cells.
func _ground_drawing(low: Vector2, wide: float) -> Array:
	var drawing := []
	if terrain == null:
		return drawing
	var first: Vector2i = terrain.patch_key_at(low)
	var last: Vector2i = terrain.patch_key_at(low + Vector2.ONE * wide)
	for x in range(first.x, last.x + 1):
		for z in range(first.y, last.y + 1):
			drawing.append([Vector2i(x, z), bool(terrain.drawn_ground(Vector2i(x, z))["cells"])])
	return drawing

func _fill() -> void:
	var cells := {}
	for entry: Array in _state[2]:
		cells[entry[0]] = entry[1]
	var transforms: Array[Array] = [[], [], [], []]
	for pieces: PackedFloat32Array in _chunks.values():
		for i in range(0, pieces.size(), PIECE_FLOATS):
			var at := Vector2(pieces[i], pieces[i + 1])
			var graded: bool = terrain != null and cells.get(terrain.patch_key_at(at), false)
			var kind := int(pieces[i + 8])
			var size := pieces[i + 7]
			var up := Vector3(-pieces[i + 4], 1.0, -pieces[i + 5]).normalized()
			var side := up.cross(Vector3.BACK).normalized()
			var basis := Basis(side, up, side.cross(up)) * Basis(Vector3.UP, pieces[i + 6])
			var ground := pieces[i + 3] if graded else pieces[i + 2]
			transforms[kind].append(Transform3D(basis.scaled_local(Vector3.ONE * size),
				Vector3(at.x, ground - float(SUNK_M[kind]) * size, at.y)))
	pieces_drawn = 0
	for kind in KINDS.size():
		var count: int = transforms[kind].size()
		pieces_drawn += count
		if count > 0 and _draws.is_empty():
			_make_draws()
		if _draws.is_empty() or _draws[kind].multimesh.mesh == null:
			continue
		var multimesh := _draws[kind].multimesh
		_draws[kind].visible = count > 0
		multimesh.instance_count = count
		for i in count:
			multimesh.set_instance_transform(i, transforms[kind][i])

# The four draws, made the first time a beach comes near.
func _make_draws() -> void:
	var source := StandardMaterial3D.new()
	source.vertex_color_use_as_albedo = true
	source.roughness = 0.95
	# Small dull things: more of a sheen turned them the colour of the sky.
	source.metallic_specular = 0.15
	# Its floor fade drops whole pieces by distance.
	var material := WindowMaterials.create(source, false, WindowMaterials.DEFAULT_BRIGHTNESS,
		Vector2.ZERO, false, true)
	material.set_shader_parameter("floor_fade_m", FADE_M)
	material.set_shader_parameter("ground_shadow_ambient",
		TreeSpecies.SceneLightingConfig.GROUND_SHADOW_AMBIENT)
	for mesh: ArrayMesh in [_pebble(), _twig(), _cone(), _scraps()]:
		var multimesh := MultiMesh.new()
		multimesh.transform_format = MultiMesh.TRANSFORM_3D
		multimesh.mesh = mesh
		if mesh != null:
			mesh.surface_set_material(0, material)
		var draw := MultiMeshInstance3D.new()
		draw.name = KINDS[_draws.size()].capitalize()
		draw.multimesh = multimesh
		draw.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		add_child(draw)
		# No crown shades a beach: under a cloud its litter takes the ground's light, as the sand does.
		draw.set_instance_shader_parameter(&"floor_open_sky", true)
		_draws.append(draw)

## The pack's reduced shore stone (28 triangles) brought down to a pebble 9 cm long, in the greys
## and pinks of worn granite. None without a pack.
static func _pebble() -> ArrayMesh:
	var file := TreeSpecies.UNDERSTORY_MODEL_DIR + "shore_stone_0_lod1.glb"
	if not VegetationPack.available() or not FileAccess.file_exists(VegetationPack.path(file)):
		return null
	var arrays := VegetationPack.mesh(file).surface_get_arrays(0)
	var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var colors := PackedColorArray()
	for i in vertices.size():
		var height := smoothstep(-0.05, 0.30, vertices[i].y)
		vertices[i] *= 0.09
		colors.append(Color(0.33, 0.305, 0.29) * lerpf(0.45, 1.0, height))
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_COLOR] = colors
	arrays[Mesh.ARRAY_TANGENT] = null
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh

## A crooked bleached twig 40 cm long with one fork: four three-sided lengths, 24 triangles.
static func _twig() -> ArrayMesh:
	var surface := _surface()
	var bark := Color(0.20, 0.165, 0.135)
	var bends := [Vector3(-0.20, 0.006, 0.0), Vector3(-0.06, 0.016, 0.025), Vector3(0.08, 0.010, 0.0),
		Vector3(0.21, 0.005, 0.035)]
	for i in 3:
		_stick(surface, bends[i], bends[i + 1], 0.0085 - 0.0018 * i, 0.0067 - 0.0018 * i, bark)
	_stick(surface, bends[1], Vector3(0.05, 0.022, -0.085), 0.0055, 0.0025, bark)
	return surface.commit()

## A fallen pine cone 6 cm long: scales as alternate light and dark rows, 40 triangles.
static func _cone() -> ArrayMesh:
	var surface := _surface()
	var rows := [Vector2(-0.030, 0.0), Vector2(-0.022, 0.017), Vector2(-0.004, 0.021),
		Vector2(0.014, 0.014), Vector2(0.032, 0.0)]
	const SIDES := 5
	for row in 4:
		for side in SIDES:
			var ring := func(k: int, turn: float) -> Vector3:
				var angle := TAU * (turn + 0.5 * (k % 2)) / SIDES
				return Vector3(rows[k].x, 0.018 + rows[k].y * cos(angle), rows[k].y * sin(angle))
			var color := Color(0.21, 0.135, 0.085) if (row + side) % 2 == 0 else Color(0.10, 0.062, 0.042)
			var a: Vector3 = ring.call(row, side)
			var b: Vector3 = ring.call(row, side + 1)
			var c: Vector3 = ring.call(row + 1, side)
			var d: Vector3 = ring.call(row + 1, side + 1)
			_facing(surface, a, b, c, Vector3(a.x, 0.018, 0.0), color)
			_facing(surface, b, d, c, Vector3(a.x, 0.018, 0.0), color)
	return surface.commit()

## A hand-wide drift of straw, needles and curled leaves, each a sliver on the sand: 36 triangles
## seen from above.
static func _scraps() -> ArrayMesh:
	var surface := _surface()
	var random := RandomNumberGenerator.new()
	random.seed = 58
	var tones := [Color(0.30, 0.225, 0.14), Color(0.17, 0.105, 0.06), Color(0.23, 0.18, 0.13)]
	for i in 18:
		var angle := random.randf() * TAU
		var from_centre := 0.22 * sqrt(random.randf())
		var middle := Vector3(cos(angle) * from_centre * 1.5, 0.006, sin(angle) * from_centre)
		# They lie roughly along the drift, as water leaves them.
		var lie := (random.randf() - 0.5) * 1.9
		var leaf := i % 6 == 5
		var half := Vector3(cos(lie), 0.0, sin(lie)) * (0.018 if leaf else lerpf(0.025, 0.075, random.randf()))
		var across := Vector3(-sin(lie), 0.0, cos(lie)) * (0.013 if leaf else 0.0032)
		var lift := Vector3.UP * (0.012 if leaf else 0.004)
		var color: Color = tones[i % 3]
		_facing(surface, middle - half, middle + across + lift, middle + half, middle + Vector3.DOWN, color)
		_facing(surface, middle - half, middle - across + lift, middle + half, middle + Vector3.DOWN, color)
	return surface.commit()

static func _surface() -> SurfaceTool:
	var surface := SurfaceTool.new()
	surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	return surface

static func _stick(surface: SurfaceTool, from: Vector3, to: Vector3, wide: float, narrow: float, color: Color) -> void:
	var along := (to - from).normalized()
	var side := along.cross(Vector3.UP).normalized()
	var up := side.cross(along)
	for i in 3:
		var a := TAU * i / 3.0 + PI / 2.0
		var b := TAU * (i + 1) / 3.0 + PI / 2.0
		var out_a := side * cos(a) + up * sin(a)
		var out_b := side * cos(b) + up * sin(b)
		_facing(surface, from + out_a * wide, from + out_b * wide, to + out_a * narrow, from, color)
		_facing(surface, from + out_b * wide, to + out_b * narrow, to + out_a * narrow, from, color)

# One flat triangle wound to face away from `inside`.
static func _facing(surface: SurfaceTool, a: Vector3, b: Vector3, c: Vector3, inside: Vector3, color: Color) -> void:
	var normal := (c - a).cross(b - a)
	if normal.length_squared() < 1.0e-14:
		return
	normal = normal.normalized()
	if normal.dot((a + b + c) / 3.0 - inside) < 0.0:
		var other := b
		b = c
		c = other
		normal = -normal
	for vertex: Vector3 in [a, b, c]:
		surface.set_color(color)
		surface.set_normal(normal)
		surface.add_vertex(vertex)

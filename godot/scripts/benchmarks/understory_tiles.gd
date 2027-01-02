# SPDX-License-Identifier: GPL-3.0-or-later

## Debug only: the forest floor stamped as seamless 12 m tiles (tools/understory_tiles.py) over a
## square of the world, to judge the tiled floor before it gets a streaming window. Each tile picks
## a variant, a quarter turn and a mirror from a hash of its world cell, so the stand does not
## repeat on a grid. A plant stands only where trees stand: the stand density, trees within
## STAND_RADIUS_M of a 2 m grid, must reach STAND_MIN (jittered, so the edge is not a contour).
## Until the biome map reaches the CPU, the trees are the forest signal. The floor's cover ramps
## over FRINGE around that threshold: there each plant stands by chance, and the grass thins out
## the other way (grass.gdshader understory_mask), so the floor frays into the meadow. Plants
## nearer NEAR_M to `eye` draw in full, the rest at their reduced level. The duff sheet under them
## turns to the floor's lit mean colour with distance, where the reduced plants no longer cover
## it. Built once: O(tiles x placements) height queries.
extends Node3D

const TreeSpecies := preload("res://scripts/renderers/tree_species.gd")
const CARD_FORMS := ["bilberry", "fern", "lingonberry", "heather", "crowberry", "bogberry",
	"labrador", "gale", "willow"]
const STAND_GRID_M := 2.0
const STAND_RADIUS_M := 12.0
const STAND_MIN := 1.5
const FLOOR_CELL_M := 1.0
const FRINGE := 0.6
const MASK_TEXEL_M := 1.0
# The duff sheet's colour beyond FAR_BAND_M from the camera, linear: the mean of the moss and
# bilberry carpet over its duff, which the reduced plants leave showing through.
const FAR_FLOOR := Color(0.05, 0.07, 0.022)
const FAR_BAND_M := Vector2(15.0, 45.0)
const FLOOR_DARK := Color(0.026, 0.012, 0.006)
const FLOOR_LIGHT := Color(0.123, 0.067, 0.031)

var counts := {}
## The densest point of the stand, where the study cameras aim.
var densest := Vector2.ZERO
var _centre := Vector2.ZERO
var _half := 0.0
var _stand: PackedFloat32Array
var _stand_size := 0

static func create(json_path: String, centre: Vector2, half_m: float, eye: Vector2, near_m: float,
		sim: Node) -> Node3D:
	var node: Node3D = load("res://scripts/benchmarks/understory_tiles.gd").new()
	node._build(JSON.parse_string(FileAccess.get_file_as_string(json_path)), centre, half_m, eye,
		near_m, sim)
	return node

func _build(data: Dictionary, centre: Vector2, half_m: float, eye: Vector2, near_m: float,
		sim: Node) -> void:
	_centre = centre
	_half = half_m
	_measure_stand(sim)
	if is_nan(eye.x):
		eye = densest
	var tile_m := float(data["tile_m"])
	var tiles: Array = data["tiles"]
	# Per model and level, the instance transforms.
	var transforms := {}
	var first := Vector2i(floori((centre.x - half_m) / tile_m), floori((centre.y - half_m) / tile_m))
	var last := Vector2i(floori((centre.x + half_m) / tile_m), floori((centre.y + half_m) / tile_m))
	for tz in range(first.y, last.y + 1):
		for tx in range(first.x, last.x + 1):
			var h := _hash(tx, tz)
			var placements: Array = tiles[h % tiles.size()]["placements"]
			var turn := (h >> 4) % 4
			var mirror := ((h >> 6) & 1) == 1
			var tile_centre := Vector2((tx + 0.5) * tile_m, (tz + 0.5) * tile_m)
			for p: Dictionary in placements:
				# Blender plane (x, y) to world (x, -y), then the tile's turn and mirror.
				var local := Vector2(float(p["x"]), -float(p["y"]))
				var yaw := float(p["yaw"])
				if mirror:
					local.x = -local.x
					yaw = PI - yaw
				local = local.rotated(-turn * PI / 2.0)
				yaw += turn * PI / 2.0
				var xz := tile_centre + local
				if absf(xz.x - centre.x) > half_m or absf(xz.y - centre.y) > half_m:
					continue
				if _random(xz) >= _cover(xz):
					continue
				var model: String = p["name"]
				var level := "" if xz.distance_to(eye) < near_m else "_lod1"
				var basis := Basis(Vector3.UP, yaw).scaled(Vector3.ONE * float(p["size"]))
				transforms.get_or_add(model + level, []).append(Transform3D(basis,
					Vector3(xz.x, float(sim.get_world_surface_height(xz)), xz.y)))
	for name: String in transforms:
		var model := name.trim_suffix("_lod1")
		var mesh: ArrayMesh
		if CARD_FORMS.has(model.get_slice("_", 0)):
			mesh = TreeSpecies._authored_mesh(TreeSpecies.UNDERSTORY_MODEL_DIR, "understory.json",
				name, TreeSpecies.SHRUB_SWAY_PER_M)
		else:
			mesh = TreeSpecies._understory_opaque(name)
		var list: Array = transforms[name]
		var mm := MultiMesh.new()
		mm.transform_format = MultiMesh.TRANSFORM_3D
		mm.use_colors = true
		mm.mesh = mesh
		mm.instance_count = list.size()
		for i in list.size():
			mm.set_instance_transform(i, list[i])
			mm.set_instance_color(i, Color.WHITE)
		var draw := MultiMeshInstance3D.new()
		draw.multimesh = mm
		add_child(draw)
		counts[name] = list.size()
	# Debug: without the duff sheet, to see how much ground the plants cover.
	if OS.get_environment("METRUM_UNDERSTORY_NO_DUFF").is_empty():
		_add_floor(sim)
	_mask_grass(sim)

## A Blender-frame point (relative to the densest point, Z up) in the world.
func world_point(sim: Node, blender: Vector3) -> Vector3:
	var xz := densest + Vector2(blender.x, -blender.y)
	return Vector3(xz.x, float(sim.get_world_surface_height(densest)) + blender.z, xz.y)

static func _random(xz: Vector2) -> float:
	return float(_hash(int(xz.x * 100.0), int(xz.y * 100.0)) % 10007) / 10007.0

static func _hash(x: int, z: int) -> int:
	var h := (x * 73856093) ^ (z * 19349663)
	h = (h ^ (h >> 13)) * 1274126177
	return absi(h ^ (h >> 16))

# Trees within STAND_RADIUS_M of each STAND_GRID_M node over the square.
func _measure_stand(sim: Node) -> void:
	var span := 2.0 * (_half + STAND_RADIUS_M)
	var records: PackedFloat32Array = sim.get_decorative_tree_patch(
		_centre - Vector2.ONE * (_half + STAND_RADIUS_M), span, false)
	var trees: Array[Vector2] = []
	for i in range(0, records.size(), 6):
		if int(records[i + 5]) <= 1:
			trees.append(Vector2(records[i], records[i + 2]))
	_stand_size = int(2.0 * _half / STAND_GRID_M) + 1
	_stand.resize(_stand_size * _stand_size)
	var r2 := STAND_RADIUS_M * STAND_RADIUS_M
	for tree in trees:
		var lo := ((tree - _origin()) / STAND_GRID_M - Vector2.ONE * STAND_RADIUS_M / STAND_GRID_M).floor()
		var hi := ((tree - _origin()) / STAND_GRID_M + Vector2.ONE * STAND_RADIUS_M / STAND_GRID_M).ceil()
		for j in range(maxi(0, int(lo.y)), mini(_stand_size, int(hi.y) + 1)):
			for i in range(maxi(0, int(lo.x)), mini(_stand_size, int(hi.x) + 1)):
				var node := _origin() + Vector2(i, j) * STAND_GRID_M
				if node.distance_squared_to(tree) < r2:
					_stand[j * _stand_size + i] += 1.0
	var best := 0
	for k in _stand.size():
		if _stand[k] > _stand[best]:
			best = k
	densest = _origin() + Vector2(best % _stand_size, best / _stand_size) * STAND_GRID_M
	print("UNDERSTORY tiles: %d trees in the square, densest at %s" % [trees.size(), densest])

func _origin() -> Vector2:
	return _centre - Vector2.ONE * _half

func _stand_at(xz: Vector2) -> float:
	var g := ((xz - _origin()) / STAND_GRID_M).clamp(Vector2.ZERO, Vector2.ONE * (_stand_size - 1.001))
	var i := int(g.x)
	var j := int(g.y)
	var f := g - Vector2(i, j)
	var a := lerpf(_stand[j * _stand_size + i], _stand[j * _stand_size + i + 1], f.x)
	var b := lerpf(_stand[(j + 1) * _stand_size + i], _stand[(j + 1) * _stand_size + i + 1], f.x)
	return lerpf(a, b, f.y)

## Floor cover, 0 to 1: the stand density against its threshold, jittered so the edge is no contour.
func _cover(xz: Vector2) -> float:
	var jitter := sin(xz.x * 0.73 + sin(xz.y * 0.41) * 2.0) * cos(xz.y * 0.67 + sin(xz.x * 0.37) * 2.0)
	return smoothstep(STAND_MIN - FRINGE, STAND_MIN + FRINGE, _stand_at(xz) - 0.6 * jitter)

func _in_stand(xz: Vector2) -> bool:
	return _cover(xz) > 0.5

# The cover as a texture over the square, for the grass draws to thin under.
func _mask_grass(sim: Node) -> void:
	var size := int(2.0 * _half / MASK_TEXEL_M)
	var image := Image.create(size, size, false, Image.FORMAT_R8)
	for j in size:
		for i in size:
			var c := _cover(_origin() + (Vector2(i, j) + Vector2.ONE * 0.5) * MASK_TEXEL_M)
			image.set_pixel(i, j, Color(c, 0.0, 0.0))
	var texture := ImageTexture.create_from_image(image)
	var bounds := Vector4(_origin().x, _origin().y, 2.0 * _half, 2.0 * _half)
	# Through the game's floor, which knows what the grass was told last.
	var floor_node: Node = sim.get_node_or_null("../UnderstoryFloor")
	var grass: Node = sim.get_node_or_null("../Grass")
	if floor_node != null:
		floor_node.thin_grass(texture, bounds)
	elif grass != null:
		preload("res://scripts/renderers/understory_floor.gd").tell_grass(
			grass, texture, bounds, Vector2(1.0e9, 2.0e9), true)

# The duff under the stand: one sheet of FLOOR_CELL_M cells, each where its centre is in the stand.
func _add_floor(sim: Node) -> void:
	var surface := SurfaceTool.new()
	surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	var cells := int(2.0 * _half / FLOOR_CELL_M)
	var heights := {}
	var any := false
	for j in cells:
		for i in cells:
			var corner := _origin() + Vector2(i, j) * FLOOR_CELL_M
			if _cover(corner + Vector2.ONE * FLOOR_CELL_M * 0.5) <= 0.0:
				continue
			any = true
			var v := []
			for k in [Vector2i(0, 0), Vector2i(0, 1), Vector2i(1, 0), Vector2i(1, 1)]:
				var key: Vector2i = Vector2i(i, j) + k
				if not heights.has(key):
					var xz := _origin() + Vector2(key) * FLOOR_CELL_M
					heights[key] = Vector3(xz.x, float(sim.get_world_surface_height(xz)) + 0.01, xz.y)
				v.append(heights[key])
			for p: Vector3 in [v[0], v[1], v[2], v[2], v[1], v[3]]:
				surface.set_normal(Vector3.UP)
				# The sheet dithers out with the cover, so its edge frays like the plants'.
				var duff := _duff(p)
				duff.a = _cover(Vector2(p.x, p.z))
				surface.set_color(duff)
				surface.add_vertex(p)
	if not any:
		return
	var material := StandardMaterial3D.new()
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	material.vertex_color_use_as_albedo = true
	material.roughness = 1.0
	material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_HASH
	var lit := TreeSpecies.WindowMaterials.create(material)
	var shader := Shader.new()
	shader.code = lit.shader.code.replace("	base *= COLOR;", "	base *= vec4(mix(COLOR.rgb, far_floor.rgb, smoothstep(far_band.x, far_band.y, length(VERTEX))), COLOR.a);").replace(
		"void fragment() {", "uniform vec4 far_floor;\nuniform vec2 far_band;\nvoid fragment() {")
	lit.shader = shader
	lit.set_shader_parameter("far_floor", FAR_FLOOR)
	lit.set_shader_parameter("far_band", FAR_BAND_M)
	surface.set_material(lit)
	var floor := MeshInstance3D.new()
	floor.mesh = surface.commit()
	add_child(floor)

func _duff(v: Vector3) -> Color:
	var noise := 0.5 + 0.5 * sin(v.x * 7.1 + sin(v.z * 5.3) * 2.0) * cos(v.z * 6.7 + sin(v.x * 4.1) * 2.0)
	noise = clampf((noise - 0.2) / 0.6, 0.0, 1.0)
	var duff := FLOOR_DARK.lerp(FLOOR_LIGHT, noise)
	var grey := (duff.r + duff.g + duff.b) / 3.0
	return Color(lerpf(duff.r, grey, 0.35), lerpf(duff.g, grey, 0.35), lerpf(duff.b, grey, 0.35)) * 0.6

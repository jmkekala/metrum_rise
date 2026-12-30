# SPDX-License-Identifier: GPL-3.0-or-later

## Graded terrain cells (TERRAIN-07-D) through the real shaders: a GL0 cell whose slot names a
## road seam is discarded exactly on the road's side and drawn elsewhere, and a base cell of the
## base variant draws the whole tile. A paving edge that runs along a lattice line ends on that line
## in every row (`RENDER-103`). Requires a rendering display.
extends SceneTree

const GradedTiles := preload("res://scripts/renderers/terrain_graded_tiles.gd")
const SIDE := 131
const ATLAS_WIDTH := 256
const ROAD_EDGE_M := 20.0
# On a 0.5 m lattice line; the sample column on it is the paving's.
const PAVING_EDGE_M := 35.5
const PAVING_SIZE_PX := 512
const BACKGROUND := Color(1.0, 0.0, 1.0)

# The terrain shaders' build errors: the Compatibility renderer logs a program that does not link
# (too many samplers) and draws on without it, so a variant no cell here uses fails unseen.
class ShaderErrors extends Logger:
	var count := 0

	func _log_error(_function: String, _file: String, _line: int, code: String, rationale: String,
			_editor_notify: bool, _error_type: int, _script_backtraces: Array[ScriptBacktrace]) -> void:
		var text := code + rationale
		if text.contains("linking failed") or text.contains("compilation failed"):
			count += 1

var _failures := 0
var _shader_errors := ShaderErrors.new()

func _initialize() -> void:
	OS.add_logger(_shader_errors)
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _texture(color: Color) -> ImageTexture:
	var image := Image.create(2, 2, false, Image.FORMAT_RF)
	image.fill(color)
	return ImageTexture.create_from_image(image)

# One GL0 slot of a page: flat, the road west of x = 20 m (sdf negative there), seam 0 its edge,
# road on its left (from z = 0 to z = 64); its header (run at atlas layer 0, no edges, the
# heights from row 1, no lists) and its run, the seam and its heights.
func _slot_pools() -> Array[Texture2DArray]:
	var texels := Image.create_empty(SIDE, SIDE + 1, false, Image.FORMAT_RGBAF)
	for j in SIDE:
		for i in SIDE:
			var x := float(i - 1) * 0.5
			var sdf := clampf(x - ROAD_EDGE_M, -2.0, 2.0)
			texels.set_pixel(i, j, Color(0.0, sdf, 0.0 if absf(sdf) < 2.0 else -1.0, 0.0))
	texels.set_pixel(0, SIDE, Color(0.0, 1.0, 1.0, 2.0))
	var rows := Image.create_empty(ATLAS_WIDTH, 1, false, Image.FORMAT_RGBAF)
	rows.set_pixel(0, 0, Color(ROAD_EDGE_M, 0.0, ROAD_EDGE_M, 64.0))
	var texel_array := Texture2DArray.new()
	texel_array.create_from_images([texels])
	var row_array := Texture2DArray.new()
	row_array.create_from_images([rows])
	return [texel_array, row_array]

# One GL0 slot without a seam and with one material edge: paving (class 1) west of and on
# x = PAVING_EDGE_M, the edge past both tile sides with the paving on its left (from north to
# south), named by every sample within 0.75 m of it.
func _paving_pools() -> Array[Texture2DArray]:
	var texels := Image.create_empty(SIDE, SIDE + 1, false, Image.FORMAT_RGBAF)
	for j in SIDE:
		for i in SIDE:
			var x := float(i - 1) * 0.5
			var paving := 1.0 if x <= PAVING_EDGE_M else 0.0
			var edge := 16.0 if absf(x - PAVING_EDGE_M) < 0.75 else 0.0
			texels.set_pixel(i, j, Color(0.0, 2.0, -1.0, edge + paving))
	# The run at atlas layer 0: its edges from row 0, two texels a piece, no seams, no lists.
	texels.set_pixel(0, SIDE, Color(0.0, 0.0, 2.0, 2.0))
	var rows := Image.create_empty(ATLAS_WIDTH, 1, false, Image.FORMAT_RGBAF)
	rows.set_pixel(0, 0, Color(PAVING_EDGE_M, -1.5, PAVING_EDGE_M, 59.0))
	# Straight, no grass fringe, class 1 with open ground beyond (8).
	rows.set_pixel(1, 0, Color(0.0, 0.0, 0.0, 9.0))
	var texel_array := Texture2DArray.new()
	texel_array.create_from_images([texels])
	var row_array := Texture2DArray.new()
	row_array.create_from_images([rows])
	return [texel_array, row_array]

func _material(shader_path: String, pools: Array[Texture2DArray]) -> ShaderMaterial:
	var material := ShaderMaterial.new()
	material.shader = load(shader_path)
	material.set_shader_parameter("heightmap", _texture(Color.BLACK))
	material.set_shader_parameter("watermap", _texture(Color.BLACK))
	material.set_shader_parameter("heightmap_texture_size", Vector2(2, 2))
	material.set_shader_parameter("terrain_cell_m", 8.0)
	material.set_shader_parameter("world_size", Vector2(64.0, 64.0))
	material.set_shader_parameter("patch_world_size_m", Vector2(64.0, 64.0))
	material.set_shader_parameter("ground_shadow_ambient", 1.0)
	material.set_shader_parameter("graded_texels", pools[0])
	material.set_shader_parameter("graded_atlas", pools[1])
	return material

func _cells(mesh: Mesh, material: ShaderMaterial, custom: Color, mode: float) -> MultiMeshInstance3D:
	var multimesh := MultiMesh.new()
	multimesh.transform_format = MultiMesh.TRANSFORM_3D
	multimesh.use_custom_data = true
	multimesh.instance_count = 1
	multimesh.mesh = mesh
	multimesh.set_instance_transform(0, Transform3D.IDENTITY)
	multimesh.set_instance_custom_data(0, custom)
	multimesh.custom_aabb = AABB(Vector3(-40.0, -10.0, -40.0), Vector3(80.0, 20.0, 80.0))
	var node := MultiMeshInstance3D.new()
	node.multimesh = multimesh
	node.material_override = material
	node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	node.set_instance_shader_parameter("cell_mode", mode)
	# The patch is the tile (0, 0): 0..128 hm on both axes, the base lattice anchored at 0.
	node.set_instance_shader_parameter("cell_patch_rect_hm", Vector4i(0, 0, 128, 128))
	node.set_instance_shader_parameter("cell_lattice_anchor_hm", Vector2i.ZERO)
	return node

func _render(node: Node3D, size_px := 64) -> Image:
	var viewport := SubViewport.new()
	viewport.size = Vector2i(size_px, size_px)
	viewport.own_world_3d = true
	viewport.transparent_bg = false
	viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(viewport)
	var environment := Environment.new()
	environment.background_mode = Environment.BG_COLOR
	environment.background_color = BACKGROUND
	var world_environment := WorldEnvironment.new()
	world_environment.environment = environment
	viewport.add_child(world_environment)
	var camera := Camera3D.new()
	camera.projection = Camera3D.PROJECTION_ORTHOGONAL
	camera.size = 64.0
	viewport.add_child(camera)
	# The patch node sits at the patch centre; looking straight down, +x right, +z down.
	camera.position = Vector3(0.0, 50.0, 0.0)
	camera.look_at(Vector3.ZERO, Vector3(0.0, 0.0, -1.0))
	camera.current = true
	var light := DirectionalLight3D.new()
	light.rotation_degrees = Vector3(-60.0, 30.0, 0.0)
	viewport.add_child(light)
	viewport.add_child(node)
	for frame in 3:
		await process_frame
	await RenderingServer.frame_post_draw
	var image := viewport.get_texture().get_image()
	viewport.queue_free()
	return image

func _is_background(color: Color) -> bool:
	return color.r > 0.9 and color.g < 0.1 and color.b > 0.9

func _run() -> void:
	if DisplayServer.get_name() == "headless":
		push_error("This regression needs a rendering display.")
		quit(2)
		return
	var tiles := GradedTiles.new()
	tiles.terrain_cell_m = 8.0
	tiles._build_meshes()
	var pools := _slot_pools()
	# GL0, slot 0, every side its own code.
	var graded := _cells(tiles._meshes[0], _material("res://assets/materials/terrain_graded.gdshader", pools), Color(0.0, 0.0, 0.0, 0.0), 0.0)
	var image: Image = await _render(graded)
	var road_px := 0
	var ground_px := 0
	for y in range(4, 60):
		for x in range(4, 60):
			# Pixel centres in the tile frame: 1 m per pixel; skip the column at the edge.
			var tile_x := float(x) + 0.5
			if absf(tile_x - ROAD_EDGE_M) < 1.5:
				continue
			var background := _is_background(image.get_pixel(x, y))
			if tile_x < ROAD_EDGE_M:
				road_px += 1
				_expect(background, "the road side must be discarded at pixel %d,%d" % [x, y])
			else:
				ground_px += 1
				_expect(not background, "the ground side must be drawn at pixel %d,%d" % [x, y])
			if _failures > 8:
				break
	_expect(road_px > 0 and ground_px > 0, "both sides must be sampled")
	# A base cell (base variant, the patch material's shader) draws the whole tile. Its codes
	# (every side the base code) travel in two channels below 2048: the Compatibility renderer
	# keeps instance custom data as half floats.
	var base_code := GradedTiles.base_code(1)
	var base := _cells(tiles._meshes[base_code], _material("res://assets/materials/terrain.gdshader", pools), Color(0.0, -1.0, base_code * 73, base_code * 9), 2.0)
	image = await _render(base)
	for y in range(4, 60, 7):
		for x in range(4, 60, 7):
			_expect(not _is_background(image.get_pixel(x, y)), "a base cell must draw pixel %d,%d" % [x, y])
	# The paving's side of its edge, through the grass mask, which shares `cell_mask` with the
	# terrain: blue is the clearance, metres out from the edge, stored on this renderer 1 higher
	# (grass_mask.gdshaderinc `GRASS_MASK_BIAS`), so full where the ground is open and less on paving.
	# The columns' centres stand 1/16 m on either side of the line; between the edge's ends (the
	# rows below z = 59 lie past it). Red, where grass may grow, is open on both sides beside the
	# edge and closed on the paving farther in (`RENDER-108`).
	var paving := _cells(tiles._meshes[0], _material("res://scripts/shaders/grass_graded_mask.gdshader", _paving_pools()), Color(0.0, 0.0, 0.0, 0.0), 0.0)
	image = await _render(paving, PAVING_SIZE_PX)
	var px_per_m := PAVING_SIZE_PX / 64
	var outside := int(PAVING_EDGE_M * px_per_m)
	var toothed := 0
	var paved := 0
	for y in range(4 * px_per_m, 58 * px_per_m):
		toothed += int(image.get_pixel(outside, y).b < 0.99)
		paved += int(image.get_pixel(outside - 1, y).b < 0.985)
		_expect(image.get_pixel(outside, y).r > 0.5 and image.get_pixel(outside - 1, y).r > 0.5,
			"the grass mask must be open on both sides of the edge in row %d" % y)
		_expect(image.get_pixel(outside - 2 * px_per_m, y).r < 0.5,
			"the grass mask must be closed on the paving in row %d" % y)
		if _failures > 8:
			break
	_expect(toothed == 0, "the paving must end on its edge: %d of %d pixel rows outside it are paved" % [toothed, 54 * px_per_m])
	_expect(paved == 54 * px_per_m, "the paving must reach its edge: %d of %d pixel rows" % [paved, 54 * px_per_m])
	_expect(_shader_errors.count == 0, "every terrain shader must compile and link")
	OS.remove_logger(_shader_errors)
	print("Graded cells shader tests: %d failures" % _failures)
	quit(0 if _failures == 0 else 1)

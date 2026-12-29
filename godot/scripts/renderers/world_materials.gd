# SPDX-License-Identifier: GPL-3.0-or-later

## Shared world/editor material factory and texture cache.
## Rendering tools should request common asphalt/concrete materials here instead
## of rebuilding shader materials or reloading texture sets locally.
## Site-surface materials are shared by the asset editor and live building-site clients.
extends RefCounted
class_name WorldMaterials

const SceneLightingConfig := preload("res://scripts/core/scene_lighting.gd")
const PipelineTemplate := preload("res://scripts/renderers/pipeline_template.gd")

const MATERIAL_ASPHALT := "asphalt"
const MATERIAL_CONCRETE := "concrete"

const GRASS_ALBEDO := "res://assets/textures/general/grass/Grass002_2K_Runtime/grass002_2k_albedo.jpg"
const GRASS_HEIGHT := "res://assets/textures/general/grass/Grass002_2K_Runtime/grass002_2k_height.jpg"

const ROAD_ASPHALT_NORMAL := "res://assets/textures/road/clean_asphalt/clean_asphalt_nor_gl_4k.png"
const ROAD_ASPHALT_ROUGH := "res://assets/textures/road/clean_asphalt/clean_asphalt_rough_4k.png"

const SIDEWALK_ASPHALT_DIFF := "res://assets/textures/road/asphalt_04/asphalt_04_diff_2k.jpg"
const SIDEWALK_ASPHALT_NORMAL := "res://assets/textures/road/asphalt_04/asphalt_04_nor_gl_2k.png"
const SIDEWALK_ASPHALT_ROUGH := "res://assets/textures/road/asphalt_04/asphalt_04_rough_2k.png"
const SIDEWALK_ASPHALT_BRIGHTNESS := 1.16
const SIDEWALK_ASPHALT_FLOOR := Vector3(0.38, 0.36, 0.32)
const SIDEWALK_ASPHALT_FLOOR_INFLUENCE := 0.28

const CONCRETE_DIFF := "res://assets/textures/general/concrete_layers/concrete_layers_02_diff_4k.jpg"
const CONCRETE_NORMAL := "res://assets/textures/general/concrete_layers/concrete_layers_02_nor_gl_4k.png"
const CONCRETE_ROUGH := "res://assets/textures/general/concrete_layers/concrete_layers_02_rough_4k.png"

const ROAD_SHADER := "res://assets/materials/road.gdshader"
const ROAD_ASPHALT_SHADER := "res://assets/materials/road_asphalt.gdshader"
const ROAD_MARKING_SHADER := "res://scripts/shaders/road_marking.gdshader"
const ROAD_PATH_SHADER := "res://assets/materials/road_path.gdshader"
# Procedural aggregate detail for paths and kerbs: R aggregate, GB slopes, A relief.
const ROAD_AGGREGATE_DETAIL := "res://assets/textures/road/finnish/aggregate_packed.png"
# Packed stones for road_asphalt.gdshader: R stone tone / 2, GB slopes, A soft tone field.
const ROAD_ASPHALT_GRAIN := "res://assets/textures/road/finnish/asphalt_grain.png"
const ROAD_FACE_SHADER := "res://scripts/shaders/road_sidewalk_face.gdshader"
const LOT_EDGE_SHADER := "res://scripts/shaders/lot_edge.gdshader"
const CONCRETE_SHADER := "res://assets/materials/concrete.gdshader"
const TUNNEL_LINING_SHADOW_SHADER := "res://assets/materials/tunnel_lining_shadow.gdshader"
const SITE_SURFACE_SHADER := "res://scripts/shaders/site_surface.gdshader"
const SITE_GROUND_SHADER := "res://scripts/shaders/site_ground.gdshader"
const TERRAIN_SHADER := "res://assets/materials/terrain.gdshader"
const EDITOR_GROUND_SHADER := "res://scripts/shaders/editor_ground.gdshader"
const FIELD_OVERLAY_SHADER := "res://scripts/shaders/field_overlay.gdshader"

static var _texture_cache = {}
static var _shader_cache = {}
static var _road_asphalt_material: ShaderMaterial
static var _road_marking_material: ShaderMaterial
static var _lot_paint_mesh: ArrayMesh
static var _lot_edge_mesh: ArrayMesh
static var _road_sidewalk_material: ShaderMaterial
static var _road_sidewalk_face_material: ShaderMaterial
static var _road_skirt_material: ShaderMaterial
static var _road_concrete_material: ShaderMaterial
static var _tunnel_lining_shadow_material: ShaderMaterial
static var _site_ground_material: ShaderMaterial
static var _flat_terrain_material: ShaderMaterial
static var _editor_ground_material: ShaderMaterial
static var _site_asphalt_material: ShaderMaterial
static var _site_concrete_material: ShaderMaterial

static func prewarm_road_materials() -> void:
	road_asphalt_material()
	road_marking_material()
	road_sidewalk_material()
	road_sidewalk_face_material()
	road_skirt_material()
	road_concrete_material()

## The menu's pipeline prewarm templates of the road chunks (`RENDER-43`): each chunk layer's
## shader (`road_chunk_renderer.gd` `_layer_materials`) on the layers' vertex format (positions,
## normals, colours, UVs; the asphalt's with its RGBA float crossings in CUSTOM0), and the tunnel
## lining's shadow caster on positions. The shaders come from this script's cache, so the chunks'
## materials take the same shader objects.
static func pipeline_prewarm_roads() -> Array:
	var layer := Mesh.ARRAY_FORMAT_NORMAL | Mesh.ARRAY_FORMAT_COLOR | Mesh.ARRAY_FORMAT_TEX_UV
	var mesh := PipelineTemplate.format_mesh(layer)
	var pairs := []
	for path: String in [ROAD_FACE_SHADER, ROAD_PATH_SHADER, ROAD_MARKING_SHADER, CONCRETE_SHADER,
			SITE_GROUND_SHADER]:
		pairs.append([mesh, PipelineTemplate.bare(_load_shader(path))])
	pairs.append([PipelineTemplate.format_mesh(layer | Mesh.ARRAY_FORMAT_CUSTOM0),
		PipelineTemplate.bare(_load_shader(ROAD_ASPHALT_SHADER))])
	pairs.append([PipelineTemplate.format_mesh(Mesh.ARRAY_FORMAT_VERTEX),
		PipelineTemplate.bare(_load_shader(TUNNEL_LINING_SHADOW_SHADER))])
	return pairs

static func road_asphalt_material() -> ShaderMaterial:
	if _road_asphalt_material == null:
		_road_asphalt_material = ShaderMaterial.new()
		_road_asphalt_material.resource_name = "road_asphalt_finnish"
		_road_asphalt_material.shader = _load_shader(ROAD_ASPHALT_SHADER)
		_road_asphalt_material.set_shader_parameter("grain_texture", load_texture(ROAD_ASPHALT_GRAIN))
		_road_asphalt_material.set_shader_parameter("detail_texture", load_texture(ROAD_AGGREGATE_DETAIL))
	return _road_asphalt_material

static func road_marking_material() -> ShaderMaterial:
	if _road_marking_material == null:
		_road_marking_material = ShaderMaterial.new()
		_road_marking_material.resource_name = "road_marking_finnish"
		_road_marking_material.shader = _load_shader(ROAD_MARKING_SHADER)
	return _road_marking_material

## The lots' bay paint quad (`PARK-30`), shared by the game's paint batches and the asset
## editor's preview: 1 x 1 m on the XZ plane about its origin, which each instance stretches along
## and across its line; white and solid (UV.y 0) under the road marking material.
static func lot_paint_mesh() -> ArrayMesh:
	if _lot_paint_mesh == null:
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(-0.5, 0.0, -0.5),
				Vector3(0.5, 0.0, -0.5), Vector3(0.5, 0.0, 0.5), Vector3(-0.5, 0.0, 0.5)])
		var normals := PackedVector3Array()
		var colors := PackedColorArray()
		var uvs := PackedVector2Array()
		for i in 4:
			normals.append(Vector3.UP)
			colors.append(Color.WHITE)
			uvs.append(Vector2.ZERO)
		arrays[Mesh.ARRAY_NORMAL] = normals
		arrays[Mesh.ARRAY_COLOR] = colors
		arrays[Mesh.ARRAY_TEX_UV] = uvs
		arrays[Mesh.ARRAY_INDEX] = PackedInt32Array([0, 1, 2, 0, 2, 3])
		_lot_paint_mesh = ArrayMesh.new()
		_lot_paint_mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		# The road marking look on its own material, which follows a held terrain stroke's live
		# ground (`TERRAIN-74`): road lines keep their height.
		var paint := road_marking_material().duplicate() as ShaderMaterial
		paint.resource_name = "lot_paint_finnish"
		paint.set_shader_parameter("follows_terrain_stroke", true)
		_lot_paint_mesh.surface_set_material(0, paint)
	return _lot_paint_mesh

## The lots' paving edge piece (`RENDER-83`), shared by the game's edge batches and the asset
## editor's preview: one metre along x about its origin, z into the paving from the outer line,
## y up from the ground, each face its own four corners so the stone shades flat. VERTEX is the
## raised kerb (0.15 m wide, 0.12 m high, a 2 cm chamfer on the paving side, reaching 5 cm under
## the ground), UV2 (z, y) the flush stone row at the same corner (0.14 m at the ground, 2 cm
## proud, sloped sides) and UV (y, z) that row's face normal; `lot_edge.gdshader` picks one by the
## instance's kind and shapes its tapers and mitres. 8 triangles a piece.
static func lot_edge_mesh() -> ArrayMesh:
	if _lot_edge_mesh == null:
		# Per face: its two profile points (z, y) for the kerb, then for the flush row, then the
		# kerb's and the row's face normals (y, z).
		var r := Vector2(0.581, 0.814)
		var faces := [
			[Vector2(0.0, -0.05), Vector2(0.0, 0.12), Vector2(-0.03, -0.05), Vector2(0.02, 0.02),
				Vector2(0.0, -1.0), Vector2(r.x, -r.y)],
			[Vector2(0.0, 0.12), Vector2(0.13, 0.12), Vector2(0.02, 0.02), Vector2(0.12, 0.02),
				Vector2(1.0, 0.0), Vector2(1.0, 0.0)],
			[Vector2(0.13, 0.12), Vector2(0.15, 0.10), Vector2(0.12, 0.02), Vector2(0.12, 0.02),
				Vector2(0.7071, 0.7071), Vector2(1.0, 0.0)],
			[Vector2(0.15, 0.10), Vector2(0.15, -0.05), Vector2(0.12, 0.02), Vector2(0.17, -0.05),
				Vector2(0.0, 1.0), r],
		]
		var vertices := PackedVector3Array()
		var normals := PackedVector3Array()
		var uvs := PackedVector2Array()
		var uv2s := PackedVector2Array()
		var indices := PackedInt32Array()
		for face: Array in faces:
			var base := vertices.size()
			for corner in 4:
				var x := -0.5 if corner == 0 or corner == 3 else 0.5
				var point: int = 0 if corner < 2 else 1
				var kerb: Vector2 = face[point]
				vertices.append(Vector3(x, kerb.y, kerb.x))
				normals.append(Vector3(0.0, face[4].x, face[4].y))
				uv2s.append(face[2 + point])
				uvs.append(face[5])
			indices.append_array([base, base + 1, base + 2, base, base + 2, base + 3])
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = vertices
		arrays[Mesh.ARRAY_NORMAL] = normals
		arrays[Mesh.ARRAY_TEX_UV] = uvs
		arrays[Mesh.ARRAY_TEX_UV2] = uv2s
		arrays[Mesh.ARRAY_INDEX] = indices
		_lot_edge_mesh = ArrayMesh.new()
		_lot_edge_mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		# The road kerb's stone (`kerb_stone.gdshaderinc`) under the lots' own shader.
		var stone := _new_road_face_material(LOT_EDGE_SHADER)
		stone.resource_name = "lot_edge_granite"
		_apply_site_ground_grass_parameters(stone)
		# The mouths on sidewalks and walkways draw their paving (`RENDER-106`).
		var paving := road_sidewalk_material()
		for parameter: String in ["macro_uv_scale", "macro_influence", "brightness", "albedo_floor", "floor_influence"]:
			stone.set_shader_parameter(parameter, paving.get_shader_parameter(parameter))
		_lot_edge_mesh.surface_set_material(0, stone)
	return _lot_edge_mesh

static func road_sidewalk_material() -> ShaderMaterial:
	if _road_sidewalk_material == null:
		# Same paving look on roadside sidewalks; footpath stretches switch to the path surface.
		_road_sidewalk_material = _new_sidewalk_asphalt(ROAD_PATH_SHADER)
		_road_sidewalk_material.resource_name = "road_sidewalk_asphalt_04"
		_road_sidewalk_material.set_shader_parameter("detail_texture", load_texture(ROAD_AGGREGATE_DETAIL))
		_road_sidewalk_material.set_shader_parameter("grain_texture", load_texture(ROAD_ASPHALT_GRAIN))
		_apply_site_ground_grass_parameters(_road_sidewalk_material)
	return _road_sidewalk_material

static func road_sidewalk_face_material() -> ShaderMaterial:
	if _road_sidewalk_face_material == null:
		_road_sidewalk_face_material = _new_road_face_material()
		_road_sidewalk_face_material.resource_name = "road_sidewalk_face_asphalt_04"
	return _road_sidewalk_face_material

## Road skirts (TERRAIN-07-B): the curb faces' stone on the strips below the outer chains, with
## the shader's distance rule deepening their bottom vertices (UV.y = 1).
static func road_skirt_material() -> ShaderMaterial:
	if _road_skirt_material == null:
		_road_skirt_material = _new_road_face_material()
		_road_skirt_material.resource_name = "road_skirt_asphalt_04"
		_road_skirt_material.set_shader_parameter("skirt", true)
	return _road_skirt_material

static func _new_road_face_material(shader := ROAD_FACE_SHADER) -> ShaderMaterial:
	var material := ShaderMaterial.new()
	material.shader = _load_shader(shader)
	_apply_pbr_textures(material, SIDEWALK_ASPHALT_DIFF, SIDEWALK_ASPHALT_NORMAL, SIDEWALK_ASPHALT_ROUGH)
	material.set_shader_parameter("uv_scale", Vector2(0.12, 0.12))
	material.set_shader_parameter("vertical_uv_scale", Vector2(0.12, 0.12))
	material.set_shader_parameter("vertical_normal_strength", 0.25)
	material.set_shader_parameter("tint", Color(1.0, 1.0, 1.0, 1.0))
	material.set_shader_parameter("detail_texture", load_texture(ROAD_AGGREGATE_DETAIL))
	return material

static func road_concrete_material() -> ShaderMaterial:
	if _road_concrete_material == null:
		_road_concrete_material = ShaderMaterial.new()
		_road_concrete_material.shader = _load_shader(CONCRETE_SHADER)
		_apply_pbr_textures(
			_road_concrete_material,
			CONCRETE_DIFF,
			"", # This shader uses geometric normals.
			CONCRETE_ROUGH
		)
		_road_concrete_material.set_shader_parameter("uv_scale", 0.1)
	return _road_concrete_material

# The shadow-only material of a road chunk's tunnel lining layer (`ROAD-61`).
static func tunnel_lining_shadow_material() -> ShaderMaterial:
	if _tunnel_lining_shadow_material == null:
		_tunnel_lining_shadow_material = ShaderMaterial.new()
		_tunnel_lining_shadow_material.shader = _load_shader(TUNNEL_LINING_SHADOW_SHADER)
	return _tunnel_lining_shadow_material

static func site_surface_material(material: String) -> ShaderMaterial:
	match material:
		MATERIAL_CONCRETE:
			return site_concrete_material()
		_:
			return site_asphalt_material()

static func field_overlay_material(
	albedo_path: String,
	fallback_color: Color,
	texture_tile_m: float,
	render_priority: int
) -> ShaderMaterial:
	var material := ShaderMaterial.new()
	material.resource_name = "field_overlay_grain"
	material.shader = _load_shader(FIELD_OVERLAY_SHADER)
	material.render_priority = render_priority
	material.set_shader_parameter("albedo_tex", load_texture_or_solid(albedo_path, fallback_color))
	material.set_shader_parameter("uv_scale", 1.0 / max(texture_tile_m, 0.001))
	return material

## Preview terrain uses the game's shader/textures with constant zero height and no water.
static func flat_terrain_material() -> ShaderMaterial:
	if _flat_terrain_material == null:
		_flat_terrain_material = ShaderMaterial.new()
		_flat_terrain_material.resource_name = "flat_terrain_grass"
		_flat_terrain_material.shader = _load_shader(TERRAIN_SHADER)
		var flat_image := Image.create(2, 2, false, Image.FORMAT_RF)
		flat_image.fill(Color.BLACK)
		var flat_texture := ImageTexture.create_from_image(flat_image)
		_flat_terrain_material.set_shader_parameter("heightmap", flat_texture)
		_flat_terrain_material.set_shader_parameter("watermap", flat_texture)
		# Open soil: the sampler's own black has full alpha, which is bare rock (VEG-48).
		var open_ground := ImageTexture.create_from_image(Image.create(2, 2, false, Image.FORMAT_RGBA8))
		_flat_terrain_material.set_shader_parameter("land_cover_texture", open_ground)
		_flat_terrain_material.set_shader_parameter("heightmap_texture_size", Vector2(2.0, 2.0))
		_flat_terrain_material.set_shader_parameter("inner_sample_offset_texels", Vector2.ZERO)
		_flat_terrain_material.set_shader_parameter("terrain_grass_albedo", load_texture(GRASS_ALBEDO))
		_flat_terrain_material.set_shader_parameter("terrain_grass_height", load_texture(GRASS_HEIGHT))
		SceneLightingConfig.apply_ground_shadow_parameters(_flat_terrain_material)
	return _flat_terrain_material

## Lawn for the asset editor's preview ground: the terrain's grass palette from two texture
## reads, because the full terrain shader on a screen-filling plane cost the editor more than
## everything else it draws.
static func editor_ground_material() -> ShaderMaterial:
	if _editor_ground_material == null:
		_editor_ground_material = ShaderMaterial.new()
		_editor_ground_material.resource_name = "editor_ground_grass"
		_editor_ground_material.shader = _load_shader(EDITOR_GROUND_SHADER)
		_editor_ground_material.set_shader_parameter("terrain_grass_albedo", load_texture(GRASS_ALBEDO))
		SceneLightingConfig.apply_ground_shadow_parameters(_editor_ground_material)
	return _editor_ground_material

static func site_ground_material() -> ShaderMaterial:
	if _site_ground_material == null:
		_site_ground_material = ShaderMaterial.new()
		_site_ground_material.resource_name = "site_ground_grass"
		_site_ground_material.shader = _load_shader(SITE_GROUND_SHADER)
		_apply_site_ground_grass_parameters(_site_ground_material)
	return _site_ground_material

static func site_asphalt_material() -> ShaderMaterial:
	if _site_asphalt_material == null:
		_site_asphalt_material = _new_sidewalk_asphalt(SITE_SURFACE_SHADER)
		_site_asphalt_material.resource_name = "site_asphalt_asphalt_04"
	return _site_asphalt_material

static func site_concrete_material() -> ShaderMaterial:
	if _site_concrete_material == null:
		_site_concrete_material = _new_paving_material(
			SITE_SURFACE_SHADER, CONCRETE_DIFF, CONCRETE_NORMAL, CONCRETE_ROUGH,
			0.18, 0.030, 0.12
		)
	return _site_concrete_material

static func _new_paving_material(
	shader_path: String, albedo_path: String, normal_path: String, roughness_path: String,
	detail_scale: float, macro_scale: float, macro_influence: float
) -> ShaderMaterial:
	var material := ShaderMaterial.new()
	material.shader = _load_shader(shader_path)
	_apply_pbr_textures(material, albedo_path, normal_path, roughness_path)
	material.set_shader_parameter("uv_scale", detail_scale)
	material.set_shader_parameter("macro_uv_scale", macro_scale)
	material.set_shader_parameter("macro_influence", macro_influence)
	# Explicit values are also copied into the terrain's per-material paving uniforms.
	material.set_shader_parameter("brightness", 1.0)
	material.set_shader_parameter("albedo_floor", Vector3.ZERO)
	material.set_shader_parameter("floor_influence", 0.0)
	return material

static func _new_sidewalk_asphalt(shader_path: String) -> ShaderMaterial:
	var material := _new_paving_material(
		shader_path, SIDEWALK_ASPHALT_DIFF, SIDEWALK_ASPHALT_NORMAL, SIDEWALK_ASPHALT_ROUGH,
		0.12, 0.018, 0.25
	)
	_apply_sidewalk_asphalt_tone(material)
	return material

## Bind the same paving textures and tone to the terrain's tagged frontage faces.
static func apply_terrain_paving_parameters(material: ShaderMaterial) -> void:
	material.set_shader_parameter("site_lot_grain_tex", load_texture(ROAD_ASPHALT_GRAIN))
	for kind: String in [MATERIAL_ASPHALT, MATERIAL_CONCRETE]:
		var paving := site_surface_material(kind)
		for parameter: String in ["albedo_tex", "normal_tex", "roughness_tex", "uv_scale", "macro_uv_scale", "macro_influence", "brightness", "albedo_floor", "floor_influence"]:
			material.set_shader_parameter("site_" + kind + "_" + parameter, paving.get_shader_parameter(parameter))
	# Yards on a gravel road draw the road's gravel (`RENDER-107`).
	material.set_shader_parameter("site_gravel_detail_tex", load_texture(ROAD_AGGREGATE_DETAIL))

static func _apply_pbr_textures(
	material: ShaderMaterial,
	albedo_path: String,
	normal_path: String,
	roughness_path: String
) -> void:
	material.set_shader_parameter("albedo_tex", load_texture(albedo_path))
	if not normal_path.is_empty():
		material.set_shader_parameter("normal_tex", load_texture(normal_path))
	material.set_shader_parameter("roughness_tex", load_texture(roughness_path))

static func _apply_sidewalk_asphalt_tone(material: ShaderMaterial) -> void:
	material.set_shader_parameter("brightness", SIDEWALK_ASPHALT_BRIGHTNESS)
	material.set_shader_parameter("albedo_floor", SIDEWALK_ASPHALT_FLOOR)
	material.set_shader_parameter("floor_influence", SIDEWALK_ASPHALT_FLOOR_INFLUENCE)

static func _apply_site_ground_grass_parameters(material: ShaderMaterial) -> void:
	material.set_shader_parameter("terrain_grass_albedo", load_texture(GRASS_ALBEDO))
	material.set_shader_parameter("terrain_grass_height", load_texture(GRASS_HEIGHT))
	SceneLightingConfig.apply_ground_shadow_parameters(material)

static func _load_shader(path: String) -> Shader:
	if _shader_cache.has(path):
		return _shader_cache[path]
	var shader := load(path) as Shader
	_shader_cache[path] = shader
	return shader

static func load_texture(path: String) -> Texture2D:
	if _texture_cache.has(path):
		return _texture_cache[path]

	var tex: Texture2D = null
	if ResourceLoader.exists(path) and _import_dest_files_exist(path):
		tex = load(path)
	if tex == null:
		var abs_path := ProjectSettings.globalize_path(path)
		var image := Image.load_from_file(abs_path)
		if image:
			image.generate_mipmaps()
			tex = ImageTexture.create_from_image(image)

	_texture_cache[path] = tex
	return tex

static func load_texture_or_solid(path: String, fallback_color: Color) -> Texture2D:
	var tex := load_texture(path)
	if tex != null:
		return tex

	var cache_key := "%s|solid:%s" % [path, str(fallback_color)]
	if _texture_cache.has(cache_key):
		return _texture_cache[cache_key]

	var fallback_image := Image.create(1, 1, false, Image.FORMAT_RGBA8)
	fallback_image.fill(fallback_color)
	tex = ImageTexture.create_from_image(fallback_image)
	_texture_cache[cache_key] = tex
	return tex

static func _import_dest_files_exist(path: String) -> bool:
	var import_path := path + ".import"
	if not FileAccess.file_exists(ProjectSettings.globalize_path(import_path)):
		return true

	var cfg := ConfigFile.new()
	if cfg.load(import_path) != OK:
		return true

	var dest_files = cfg.get_value("deps", "dest_files", [])
	if dest_files.is_empty():
		return true
	for dest_file in dest_files:
		if not FileAccess.file_exists(ProjectSettings.globalize_path(str(dest_file))):
			return false
	return true

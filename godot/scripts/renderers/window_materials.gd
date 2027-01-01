# SPDX-License-Identifier: GPL-3.0-or-later

## Shared material factory for gameplay batches and asset previews. Every building and vehicle
## surface, and any other lit world surface authored as a BaseMaterial3D (retaining walls, rocks,
## hedges), draws through `building_windows.gdshader`, whose light() lets the clouds dim the sun;
## a surface with an emission texture also lights its windows. Imports remain immutable;
## feature-compatible shader programs and materials are reused across instances.
extends RefCounted

const SOURCE := preload("res://scripts/shaders/building_windows.gdshader")
const REFERENCE_COLOR := Color(1.0, 0.76, 0.52)
const DEFAULT_BRIGHTNESS := 3.0
static var _shaders: Dictionary = {}

static func channel(index: int) -> Vector4:
	if index == BaseMaterial3D.TEXTURE_CHANNEL_GRAYSCALE:
		return Vector4(1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0, 0.0)
	var result := Vector4.ZERO
	result[clampi(index, 0, 3)] = 1.0
	return result

# `draw_fade_m`, when set, is a car's draw distance fade band from the camera in metres
# (agents.gd, parked_cars.gd; `RENDER-28`, `RENDER-48`): the material dithers the car out over it.
# `floor_fade` drops whole forest-floor plants past the floor's ring (floor_fade.gdshaderinc).
# `tier_band_m`, when set, is a fence piece's tier band `[begin, end)` of camera distance and
# `screen_door` its chain link's cutout facts (coverage, texels a diamond) for an alpha-scissor
# surface (lot_fences.gd, `PARCEL-13` round P13w). `rooms` shows a room behind each of a building's
# windows (window_rooms.gdshaderinc); without it, as on cars, the emission texture shines as it is.
# `lamp_lens`: the emission mask is a lot lamp's lens, lit as the street lamps' (`PARCEL-94`), not
# windows; a building's own lamp part (no tier band, `PARCEL-101`) is dark while its building is
# built. Every other material is built as before.
static func create(source: BaseMaterial3D, preview: bool = false, brightness: float = DEFAULT_BRIGHTNESS,
		draw_fade_m := Vector2.ZERO, follows_ground := false, floor_fade := false,
		tier_band_m := Vector2.ZERO, screen_door := Vector2.ZERO, rooms := false,
		lamp_lens := false) -> ShaderMaterial:
	var flags := ""
	if floor_fade: flags += "#define WINDOW_FLOOR_FADE\n"
	if draw_fade_m != Vector2.ZERO: flags += "#define AGENT_DRAW_FADE\n"
	if tier_band_m != Vector2.ZERO: flags += "#define WINDOW_TIER_BAND\n"
	var door := screen_door != Vector2.ZERO and source.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
	if door: flags += "#define WINDOW_SCREEN_DOOR\n"
	# A yard's hedge run stands on a held terrain stroke's live ground (`TERRAIN-74`).
	if follows_ground: flags += "#define WINDOW_FOLLOWS_GROUND\n"
	# The default black sampler has opaque alpha. Only a bound mask can enable glass.
	if source.emission_texture != null: flags += "#define WINDOW_EMISSION\n"
	if source.emission_texture != null and rooms: flags += "#define WINDOW_ROOMS\n"
	if lamp_lens and source.emission_texture != null: flags += "#define WINDOW_LAMP_LENS\n"
	if source.normal_enabled: flags += "#define WINDOW_NORMAL\n"
	if source.ao_enabled: flags += "#define WINDOW_AO\n"
	if source.vertex_color_use_as_albedo: flags += "#define WINDOW_VERTEX_COLOR\n"
	if source.cull_mode == BaseMaterial3D.CULL_DISABLED: flags += "#define WINDOW_TWO_SIDED\n"
	if source.transparency != BaseMaterial3D.TRANSPARENCY_DISABLED: flags += "#define WINDOW_ALPHA\n"
	if source.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR: flags += "#define WINDOW_CUTOUT\n"
	if source.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_HASH: flags += "#define WINDOW_HASH\n"
	var cull: String = ["cull_back", "cull_front", "cull_disabled"][source.cull_mode]
	var code := SOURCE.code.replace("cull_back", cull)
	var filtering: String = ["filter_nearest", "filter_linear", "filter_nearest_mipmap",
		"filter_linear_mipmap", "filter_nearest_mipmap_anisotropic", "filter_linear_mipmap_anisotropic"][source.texture_filter]
	code = code.replace("filter_linear_mipmap", filtering + (", repeat_enable" if source.texture_repeat else ", repeat_disable"))
	if source.disable_receive_shadows:
		code = code.replace("depth_draw_opaque", "depth_draw_opaque, shadows_disabled")
	if source.no_depth_test:
		code = code.replace("depth_draw_opaque", "depth_draw_opaque, depth_test_disabled")
	if source.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS:
		code = code.replace("depth_draw_opaque", "depth_draw_opaque, depth_prepass_alpha")
	if source.shading_mode == BaseMaterial3D.SHADING_MODE_UNSHADED:
		code = code.replace("diffuse_burley", "unshaded, diffuse_burley")
	code = code.replace("shader_type spatial;", "shader_type spatial;\n" + flags)
	if not _shaders.has(code):
		var shader := Shader.new()
		shader.code = code
		_shaders[code] = shader
	var material := ShaderMaterial.new()
	material.shader = _shaders[code]
	material.render_priority = source.render_priority
	material.next_pass = source.next_pass
	material.resource_name = source.resource_name
	var values := {
		"window_strength": brightness,
		"window_preview": preview, "albedo": source.albedo_color,
		"texture_albedo": source.albedo_texture, "texture_emission": source.emission_texture,
		"texture_normal": source.normal_texture, "normal_scale": source.normal_scale,
		"roughness": source.roughness, "metallic": source.metallic, "specular": source.metallic_specular,
		"uv1_scale": source.uv1_scale, "uv1_offset": source.uv1_offset,
		"uv2_scale": source.uv2_scale, "uv2_offset": source.uv2_offset,
		"emission_uv2": source.emission_on_uv2, "ao_uv2": source.ao_on_uv2,
		"ao_light_affect": source.ao_light_affect, "alpha_scissor": source.alpha_scissor_threshold,
	}
	if source is ORMMaterial3D:
		# ORMMaterial3D reads roughness/metallic directly from G/B, without scalar factors.
		values["roughness"] = 1.0
		values["metallic"] = 1.0
		values["specular"] = 0.5
		values["ao_uv2"] = false
		values.merge({"texture_ao": source.orm_texture, "texture_roughness": source.orm_texture,
			"texture_metallic": source.orm_texture, "ao_channel": channel(0),
			"roughness_channel": channel(1), "metallic_channel": channel(2)})
	else:
		values.merge({"texture_ao": source.ao_texture, "texture_roughness": source.roughness_texture,
			"texture_metallic": source.metallic_texture, "ao_channel": channel(source.ao_texture_channel),
			"roughness_channel": channel(source.roughness_texture_channel),
			"metallic_channel": channel(source.metallic_texture_channel)})
	for name: String in values:
		material.set_shader_parameter(name, values[name])
	if draw_fade_m != Vector2.ZERO:
		material.set_shader_parameter("draw_fade_m", draw_fade_m)
	if tier_band_m != Vector2.ZERO:
		material.set_shader_parameter("tier_band_m", tier_band_m)
	if door:
		material.set_shader_parameter("cutout_facts", screen_door)
	return material

## The words of `[windows] interior`, in the order of window_rooms.gdshaderinc's numbers.
const INTERIORS: Array[String] = ["", "home", "shop", "office", "hall", "none"]

## The material of a building, whose windows have rooms behind them: `interior`'s, or the building's
## use decides where it is empty.
static func create_building(source: BaseMaterial3D, brightness: float = DEFAULT_BRIGHTNESS, preview := false,
		interior := "") -> ShaderMaterial:
	var material := create(source, preview, brightness, Vector2.ZERO, false, false, Vector2.ZERO, Vector2.ZERO, true)
	set_interior(material, interior)
	return material

## Whether `material` is blended over what lies behind it (see-through glass), which the engine draws
## far to near by instance; a cut-out or hashed edge is not.
static func blends(material: Material) -> bool:
	if material is BaseMaterial3D:
		return material.transparency in [BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS]
	var shader := (material as ShaderMaterial).shader if material is ShaderMaterial else null
	return shader != null and shader.code.contains("#define WINDOW_ALPHA\n") \
		and not shader.code.contains("#define WINDOW_CUTOUT\n") and not shader.code.contains("#define WINDOW_HASH\n")

static func set_interior(material: ShaderMaterial, interior: String) -> void:
	material.set_shader_parameter("window_interior", maxi(INTERIORS.find(interior), 0))

# Copy the resolved scheme, including texture bindings and window settings.
static func site_variant(source: ShaderMaterial, sand := false) -> ShaderMaterial:
	var flag := "SITE_SAND" if sand else "SITE_WALL"
	var code := source.shader.code.replace("shader_type spatial;", "shader_type spatial;\n#define " + flag + "\n")
	if not sand:
		code = code.replace("cull_back", "cull_disabled").replace("cull_front", "cull_disabled")
	if not _shaders.has(code):
		var shader := Shader.new()
		shader.code = code
		_shaders[code] = shader
	var result := source.duplicate() as ShaderMaterial
	result.shader = _shaders[code]
	for param in source.shader.get_shader_uniform_list():
		var value: Variant = source.get_shader_parameter(param.name)
		if value != null:
			result.set_shader_parameter(param.name, value)
	return result

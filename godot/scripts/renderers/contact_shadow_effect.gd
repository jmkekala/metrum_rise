# SPDX-License-Identifier: GPL-3.0-or-later

## Contact shadow where things meet: a wall on its yard, a hedge on its lawn, a rock on the forest
## floor (`RENDER-95`). A compositor pass over the opaque frame, before the sky and the water, or
## after them where the picture has samples (scene_lighting.gd).
##
## It stands in for the engine's SSAO, whose picture it was matched to. That one reads a buffer of
## normals, and drawing it with the depth took 2.2-2.6 ms of its 2.6-2.9 ms a frame; this one takes
## the normals from the depth. It knows no light apart from another, so where SSAO darkened the
## ambient light and 0.30 of the sun's, a bright pixel takes less of it than a dark one.
extends CompositorEffect

const SHADER := preload("res://scripts/shaders/contact_shadow.glsl")
const PASSES: Array[StringName] = [&"distance", &"shade", &"soften", &"lay"]
const GROUP := 8
## The context of its textures in the viewport's buffers, which drop them when it is resized.
const CONTEXT := &"contact_shadow"

## How far a thing shades another, metres.
const REACH_M := 3.0
const STRENGTH := 8.0
const POWER := 1.5
## Distances over which it fades out, metres.
const FADE_M := Vector2(50.0, 300.0)
## The share a dark and a bright pixel take of it, and the brightness of either.
const DARK_SHARE := 0.7
const BRIGHT_SHARE := 0.25
const DARK := 0.05
const BRIGHT := 0.3
## The share a wall or a ceiling takes of it: at 1 the foot of a wall and the face of a kerb go dark.
const STEEP_SHARE := 0.6

var _rd: RenderingDevice
var _shaders: Array[RID] = []
var _pipelines: Array[RID] = []
var _nearest: RID

func _init() -> void:
	effect_callback_type = EFFECT_CALLBACK_TYPE_POST_OPAQUE
	RenderingServer.call_on_render_thread(_initialize)

func _notification(what: int) -> void:
	if what != NOTIFICATION_PREDELETE or _rd == null:
		return
	var rids: Array = _shaders.duplicate()
	rids.append(_nearest)
	if RenderingServer.is_on_render_thread():
		_free_rids(_rd, rids)
	else:
		RenderingServer.call_on_render_thread(_free_rids.bind(_rd, rids))

# Frees RenderingDevice resources on the render thread, which RenderingDevice requires. A static
# function on the script, so a free queued from a destroyed effect does not call into it.
static func _free_rids(rd: RenderingDevice, rids: Array) -> void:
	for rid: RID in rids:
		if rid.is_valid():
			rd.free_rid(rid)

func _initialize() -> void:
	_rd = RenderingServer.get_rendering_device()
	if _rd == null:
		return
	for name in PASSES:
		var shader := _rd.shader_create_from_spirv(SHADER.get_spirv(name))
		_shaders.append(shader)
		_pipelines.append(_rd.compute_pipeline_create(shader))
	var state := RDSamplerState.new()
	state.repeat_u = RenderingDevice.SAMPLER_REPEAT_MODE_CLAMP_TO_EDGE
	state.repeat_v = RenderingDevice.SAMPLER_REPEAT_MODE_CLAMP_TO_EDGE
	_nearest = _rd.sampler_create(state)

func _render_callback(callback_type: int, render_data: RenderData) -> void:
	if callback_type != effect_callback_type or _pipelines.size() < PASSES.size():
		return
	var buffers := render_data.get_render_scene_buffers() as RenderSceneBuffersRD
	var scene := render_data.get_render_scene_data()
	if buffers == null or scene == null:
		return
	var full := buffers.get_internal_size()
	# An orthographic camera has no one point its rays leave from.
	if full.x <= 0 or full.y <= 0 or scene.get_cam_projection().is_orthogonal():
		return
	var half := Vector2i(ceili(full.x / 2.0), ceili(full.y / 2.0))
	var distances := _texture(buffers, &"distance", RenderingDevice.DATA_FORMAT_R32_SFLOAT, half)
	var shares := _texture(buffers, &"share", RenderingDevice.DATA_FORMAT_R16G16B16A16_SFLOAT, half)
	var soft := _texture(buffers, &"soft", RenderingDevice.DATA_FORMAT_R16G16B16A16_SFLOAT, half)
	var color := buffers.get_color_layer(0)
	var depth := buffers.get_depth_layer(0)
	var sources: Array[RID] = [depth, distances, shares, soft]
	var targets: Array[RID] = [distances, shares, soft, color]
	var inverse := scene.get_cam_projection().inverse()
	var up := scene.get_cam_transform().basis.inverse() * Vector3.UP
	# A list a pass: the device sees what each reads and writes, and orders them.
	for i in PASSES.size():
		var last := i == PASSES.size() - 1
		var size := full if last else half
		var uniforms: Array[RDUniform] = [
			_uniform(RenderingDevice.UNIFORM_TYPE_SAMPLER_WITH_TEXTURE, 0, [_nearest, sources[i]]),
			_uniform(RenderingDevice.UNIFORM_TYPE_IMAGE, 1, [targets[i]]),
		]
		if i == 1 or last:
			uniforms.append(_uniform(
				RenderingDevice.UNIFORM_TYPE_SAMPLER_WITH_TEXTURE,
				2,
				[_nearest, depth if last else color]
			))
		var params := _params(inverse, up, size, half)
		var list := _rd.compute_list_begin()
		_rd.compute_list_bind_compute_pipeline(list, _pipelines[i])
		_rd.compute_list_bind_uniform_set(
			list, UniformSetCacheRD.get_cache(_shaders[i], 0, uniforms), 0
		)
		_rd.compute_list_set_push_constant(list, params, params.size())
		_rd.compute_list_dispatch(
			list, ceili(size.x / float(GROUP)), ceili(size.y / float(GROUP)), 1
		)
		_rd.compute_list_end()

func _texture(
	buffers: RenderSceneBuffersRD, name: StringName, format: int, size: Vector2i
) -> RID:
	if buffers.has_texture(CONTEXT, name):
		return buffers.get_texture(CONTEXT, name)
	var usage := (RenderingDevice.TEXTURE_USAGE_SAMPLING_BIT
			| RenderingDevice.TEXTURE_USAGE_STORAGE_BIT)
	return buffers.create_texture(
		CONTEXT, name, format, usage, RenderingDevice.TEXTURE_SAMPLES_1, size, 1, 1, true, false
	)

# The shader's Params block.
func _params(inverse: Projection, up: Vector3, size: Vector2i, half: Vector2i) -> PackedByteArray:
	return PackedFloat32Array([
		inverse.x.x, inverse.y.y, inverse.w.x, inverse.w.y,
		size.x, size.y, 1.0 / size.x, 1.0 / size.y,
		inverse.z.w, inverse.w.w, FADE_M.x, FADE_M.y,
		REACH_M, STRENGTH, POWER, half.y * 0.5 / absf(inverse.y.y),
		DARK_SHARE, BRIGHT_SHARE, DARK, BRIGHT,
		up.x, up.y, up.z, STEEP_SHARE,
	]).to_byte_array()

func _uniform(type: int, binding: int, ids: Array) -> RDUniform:
	var uniform := RDUniform.new()
	uniform.uniform_type = type
	uniform.binding = binding
	for id in ids:
		uniform.add_id(id)
	return uniform

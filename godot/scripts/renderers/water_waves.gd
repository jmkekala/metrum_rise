# SPDX-License-Identifier: GPL-3.0-or-later

## The lakes' waves and where the wind can raise them (`RENDER-94`), for water.gdshader.
##
## Two small textures. `water_wave_map` holds one period of the wave slopes, redrawn each frame the
## wind clock moves: 256 x 256 texels of up to 80 waves, a fixed cost whatever the lake's share of
## the screen, where every water pixel had summed five of its own. `water_exposure_map` holds each
## water cell's fetch upwind, redrawn only when the wind has turned or the water has changed.
##
## The waves come from fixed candidates in every direction, each weighted by how near it runs to
## the wind. As the wind turns the ones now downwind grow and the others die down, where turning a
## wave itself would sweep the far side of a lake faster than any wave moves.
extends Node

const TILE_SHADER := preload("res://scripts/shaders/water_wave_tile.gdshader")
const SWELL_SHADER := preload("res://scripts/shaders/water_swell_tile.gdshader")
const EXPOSURE_SHADER := preload("res://scripts/shaders/water_exposure.gdshader")
const TILE_TEXELS := 256
# Both must match water.gdshader, and WAVES_PER_TILE water_wave_tile.gdshader.
const TILE_M: Array[float] = [57.0, 9.1]
const WAVES_PER_TILE := 40
# Shortest and longest wave of each tile, metres.
const WAVELENGTHS_M: Array[Vector2] = [Vector2(2.2, 12.0), Vector2(0.32, 2.0)]
const CANDIDATES := 76
## The storm's swell (`RENDER-142`): its tile, metres, as in water_waves.gdshaderinc; its waves' lengths,
## and how many are drawn of the candidates.
const SWELL_TILE_M := 163.0
const SWELL_M := Vector2(13.0, 26.0)
const SWELL_WAVES := 16
const SWELL_CANDIDATES := 61
const SWELL_TEXELS := 128
# The wind strength it begins at (WATER_SWELL_WIND.x).
const SWELL_WIND := 1.4
# Turn of the wind that redraws the waves' weights and the fetch, radians.
const WIND_TURN_STEP_RAD := 0.06
# Frames between looks at the water's generation.
const POLL_FRAMES := 30

## The waves drawn now, both tiles', as the tile's shader takes them; for what floats on them.
static var drawn_waves := PackedVector4Array()
## The swell's, whose w is a height in the swell's own deviations.
static var drawn_swell := PackedVector4Array()

## The SimulationNode the wind and the water are read from.
var simulation_node: Node
var _tile: SubViewport
var _tile_material: ShaderMaterial
var _swell: SubViewport
var _swell_material: ShaderMaterial
var _exposure: SubViewport
var _exposure_material: ShaderMaterial
# Each candidate: cycles across the tile (x, y), angular frequency (z), direction (w).
var _candidates: Array[PackedVector4Array] = []
var _swell_candidates := PackedVector4Array()
var _drawn_clock := -1.0
var _drawn_direction := Vector2.ZERO
var _water_generation := -1
var _poll := 0

func _ready() -> void:
	for tile in 2:
		_candidates.append(_tile_candidates(tile))
	_swell_candidates = _spread(7927, SWELL_CANDIDATES, SWELL_M, SWELL_TILE_M)
	_tile_material = ShaderMaterial.new()
	_tile_material.shader = TILE_SHADER
	_tile = _pass(_tile_material, "WaveTile", Vector2i.ONE * TILE_TEXELS)
	# Slopes are signed.
	_tile.use_hdr_2d = true
	_swell_material = ShaderMaterial.new()
	_swell_material.shader = SWELL_SHADER
	_swell_material.set_shader_parameter("tile_m", SWELL_TILE_M)
	_swell = _pass(_swell_material, "SwellTile", Vector2i.ONE * SWELL_TEXELS)
	_swell.use_hdr_2d = true
	_exposure_material = ShaderMaterial.new()
	_exposure_material.shader = EXPOSURE_SHADER
	_exposure = _pass(_exposure_material, "WaterExposure", Vector2i(4, 4))
	RenderingServer.global_shader_parameter_set("water_wave_map", _tile.get_texture())
	RenderingServer.global_shader_parameter_set("water_swell_map", _swell.get_texture())
	RenderingServer.global_shader_parameter_set("water_exposure_map", _exposure.get_texture())

# The globals outlive this scene; left pointing at a freed viewport every reader fails to bind.
func _exit_tree() -> void:
	RenderingServer.global_shader_parameter_set("water_wave_map", null)
	RenderingServer.global_shader_parameter_set("water_swell_map", null)
	RenderingServer.global_shader_parameter_set("water_exposure_map", null)
	RenderingServer.global_shader_parameter_set("water_exposure_bounds", Vector4.ZERO)

func _pass(material: ShaderMaterial, pass_name: String, size: Vector2i) -> SubViewport:
	var viewport := SubViewport.new()
	viewport.name = pass_name
	viewport.disable_3d = true
	viewport.transparent_bg = true
	viewport.size = size
	viewport.render_target_update_mode = SubViewport.UPDATE_DISABLED
	var rect := ColorRect.new()
	rect.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	rect.material = material
	viewport.add_child(rect)
	add_child(viewport)
	return viewport

func _process(_delta: float) -> void:
	if simulation_node == null:
		return
	var direction: Vector2 = simulation_node.get_weather_wind_direction()
	var turned := (_drawn_direction == Vector2.ZERO
		or absf(_drawn_direction.angle_to(direction)) > WIND_TURN_STEP_RAD)
	if turned:
		_drawn_direction = direction
		drawn_waves = _wave_weights(direction)
		_tile_material.set_shader_parameter("waves", drawn_waves)
		drawn_swell = _swell_weights(_swell_candidates, direction)
		_swell_material.set_shader_parameter("waves", drawn_swell)
	var wind: Vector4 = simulation_node.get_weather_wind()
	var clock := wind.x
	if turned or clock != _drawn_clock:
		_drawn_clock = clock
		_tile.render_target_update_mode = SubViewport.UPDATE_ONCE
		if wind.y > SWELL_WIND:
			_swell.render_target_update_mode = SubViewport.UPDATE_ONCE
	_poll -= 1
	if _poll <= 0 or turned:
		_poll = POLL_FRAMES
		_refresh_exposure(direction, turned)

# O(cells) on the CPU only when the water changed (one image upload); the fetch itself is one GPU
# pass over the cells.
func _refresh_exposure(direction: Vector2, turned: bool) -> void:
	var generation: int = simulation_node.get_mist_map_generation()
	if generation != _water_generation:
		_water_generation = generation
		var map: Dictionary = simulation_node.get_mist_map()
		var size := Vector2i(int(map.get("width", 0)), int(map.get("height", 0)))
		var data: PackedFloat32Array = map.get("data", PackedFloat32Array())
		if size.x <= 0 or size.y <= 0 or data.size() != size.x * size.y * 2:
			RenderingServer.global_shader_parameter_set("water_exposure_bounds", Vector4.ZERO)
			return
		var image := Image.create_from_data(size.x, size.y, false, Image.FORMAT_RGF, data.to_byte_array())
		_exposure_material.set_shader_parameter("water_cells", ImageTexture.create_from_image(image))
		var cell_m: float = map.cell_m
		_exposure_material.set_shader_parameter("cell_m", cell_m)
		_exposure.size = size
		RenderingServer.global_shader_parameter_set("water_exposure_bounds", Vector4(
			float(map.origin_x) - cell_m * 0.5, float(map.origin_z) - cell_m * 0.5,
			size.x * cell_m, size.y * cell_m))
	elif not turned:
		return
	_exposure_material.set_shader_parameter("wind_direction", direction)
	_exposure.render_target_update_mode = SubViewport.UPDATE_ONCE

# Waves spread evenly over the directions and over the octaves of a tile's wavelengths. A tile
# only repeats without a seam if each wave crosses it a whole number of times.
static func _tile_candidates(tile: int) -> PackedVector4Array:
	return _spread(7919 + tile, CANDIDATES, WAVELENGTHS_M[tile], TILE_M[tile])

static func _spread(start: int, count: int, lengths: Vector2, tile_m: float) -> PackedVector4Array:
	var random := RandomNumberGenerator.new()
	random.seed = start
	var out := PackedVector4Array()
	for i in count:
		var angle := TAU * (i + random.randf()) / count
		# The golden ratio spreads the lengths evenly however the directions are cut.
		var length := lengths.x * pow(lengths.y / lengths.x, fposmod(i * 0.618034, 1.0))
		var cycles := (Vector2.from_angle(angle) * tile_m / length).round()
		if cycles == Vector2.ZERO:
			cycles = Vector2(1.0, 0.0)
		out.append(Vector4(cycles.x, cycles.y,
			sqrt(9.81 * TAU * cycles.length() / tile_m), cycles.angle()))
	return out

# The tiles' waves for a wind: steepness by the cosine to the wind, none past a right angle, of
# unit slope variance a tile.
func _wave_weights(direction: Vector2) -> PackedVector4Array:
	var out := PackedVector4Array()
	out.resize(WAVES_PER_TILE * 2)
	for tile in 2:
		var used := 0
		var variance := 0.0
		for wave: Vector4 in _candidates[tile]:
			var along := cos(wave.w - direction.angle())
			if along <= 0.0 or used == WAVES_PER_TILE:
				continue
			# A cosine squared of energy is a cosine of steepness.
			out[tile * WAVES_PER_TILE + used] = Vector4(wave.x, wave.y, wave.z, along)
			variance += 0.5 * along * along
			used += 1
		for i in used:
			out[tile * WAVES_PER_TILE + i].w /= sqrt(maxf(variance, 1.0e-6))
	return out

# The swell's waves for a wind, of unit height deviation: longer ones higher, and closer to the wind's
# way than the short waves run.
static func _swell_weights(candidates: PackedVector4Array, direction: Vector2) -> PackedVector4Array:
	var out := PackedVector4Array()
	out.resize(SWELL_WAVES)
	var used := 0
	var variance := 0.0
	for wave: Vector4 in candidates:
		var along := cos(wave.w - direction.angle())
		if along <= 0.62 or used == SWELL_WAVES:
			continue
		var height := (along - 0.62) * SWELL_TILE_M / Vector2(wave.x, wave.y).length()
		out[used] = Vector4(wave.x, wave.y, wave.z, height)
		variance += 0.5 * height * height
		used += 1
	for i in used:
		out[i].w /= sqrt(maxf(variance, 1.0e-6))
	return out

# SPDX-License-Identifier: GPL-3.0-or-later

## The waves and the little froth the water scooter leaves on a lake (docs/vehicles.md "Water scooter").
## The water round it is stepped as deep water on the graphics card, so its waves spread, cross and run
## to the shore for as long as real ones do; water.gdshader bends the surface by them. The
## grid lies fixed on the world and its window follows the boat, a fixed cost while there are waves and
## none otherwise. Cosmetic: nothing in the game reads them back. The Compatibility renderer has none.
extends Node

const WAVES := preload("res://scripts/shaders/water_wake_waves.glsl")
## Cells to a side, a power of two, and their size; both as in water_wake_waves.glsl.
const CELLS := 1024
const CELL_M := 0.5
const GROUP := 8
# The window moves this many cells at a time.
const MOVE := 32
# The waves are stepped on so long after the last push.
const LASTS_S := 150.0
const STEP_MOST_S := 0.04
const STEPS_MOST := 2
# How hard the hull presses, m/s2: at a stand and on the plane.
const PRESS := Vector2(2.5, 20.0)
const LOOK_S := 1.0
const NONE := Vector2i(1 << 28, 1 << 28)

var simulation_node: Node

var _rd: RenderingDevice
var _shader: RID
var _pipeline: RID
var _linear: RID
var _states: Array[RID] = [RID(), RID()]
var _across: RID
var _drawn: RID
var _shore: RID
# By which state is read.
var _sets: Array[RID] = [RID(), RID()]
var _read := 0
var _texture := Texture2DRD.new()
var _bound := false
var _corner := NONE
var _left_s := 0.0
var _look_s := 0.0
var _shore_generation := -1
var _shore_bounds := Vector4.ZERO
var _hull := Vector4(0.0, 0.0, 1.0, 0.0)
var _press := 0.0
var _jet := 0.0
var _stern := Vector2.INF
var _next_stern := Vector2.INF
var _splash := Vector4(0.0, 0.0, 0.0, 1.0)


func _init(simulation: Node = null) -> void:
	simulation_node = simulation
	set_process(false)


func _exit_tree() -> void:
	RenderingServer.global_shader_parameter_set("water_wake_bounds", Vector4.ZERO)
	RenderingServer.global_shader_parameter_set("water_wake_map", null)
	_texture.texture_rd_rid = RID()
	RenderingServer.call_on_render_thread(_free_all)


## Goes on with the hull at `middle` pointing `ahead` and its jet at `stern`, at `speed`; `worked` is how
## hard the jet beats the water, and `wet` false in the air.
func lay(middle: Vector2, ahead: Vector2, stern: Vector2, speed: float, worked: float, wet: bool) -> void:
	_hull = Vector4(middle.x, middle.y, ahead.x, ahead.y)
	_press = lerpf(PRESS.x, PRESS.y, clampf(speed / 12.0, 0.0, 1.0)) if wet else 0.0
	_jet = clampf(worked, 0.0, 1.0) * smoothstep(0.5, 4.0, speed) if wet else 0.0
	_next_stern = stern
	if wet:
		_wake_up()


## Something came down on the water at `at`, `strength` 0 to 1.
func splash(at: Vector2, strength: float) -> void:
	_splash = Vector4(at.x, at.y, 1.6 * strength, 0.8 + 0.5 * strength)
	_wake_up()


## Keeps the waves drawn round `at` while nothing is ridden there.
func follow(at: Vector2) -> void:
	_hull.x = at.x
	_hull.y = at.y
	_next_stern = Vector2.INF


## Leaves the waves to run out.
func leave() -> void:
	_press = 0.0
	_jet = 0.0


func _wake_up() -> void:
	_left_s = LASTS_S
	set_process(true)


func _process(delta: float) -> void:
	_left_s -= delta
	if _left_s <= 0.0:
		RenderingServer.global_shader_parameter_set("water_wake_bounds", Vector4.ZERO)
		_corner = NONE
		set_process(false)
		return
	_look_s -= delta
	var shore: Array = []
	if _look_s <= 0.0:
		_look_s = LOOK_S
		shore = _new_shore()
	var middle := Vector2i((Vector2(_hull.x, _hull.y) / (CELL_M * MOVE)).round()) * MOVE
	var corner := middle - Vector2i.ONE * CELLS / 2
	var stern := _stern if _stern.is_finite() and _stern.distance_to(_next_stern) < 4.0 else _next_stern
	if not stern.is_finite():
		stern = Vector2(_hull.x, _hull.y)
		_next_stern = stern
	var track := Vector4(stern.x, stern.y, _next_stern.x, _next_stern.y)
	_stern = _next_stern
	RenderingServer.call_on_render_thread(_step.bind(delta, _hull, Vector2(_press, _jet), track, _splash, corner, _corner, shore))
	_corner = corner
	_splash = Vector4(0.0, 0.0, 0.0, 1.0)
	var side := CELLS * CELL_M
	# Setting a texture global rebuilds every material that reads it, the plants' and the windows' too,
	# so once, when the render thread has made it.
	if not _bound and _texture.texture_rd_rid.is_valid():
		_bound = true
		RenderingServer.global_shader_parameter_set("water_wake_map", _texture)
	RenderingServer.global_shader_parameter_set("water_wake_bounds", Vector4(corner.x * CELL_M, corner.y * CELL_M, side, 1.0))


# The lakes' map where it changed: its image, and empty otherwise.
func _new_shore() -> Array:
	if simulation_node == null or simulation_node.get_mist_map_generation() == _shore_generation:
		return []
	_shore_generation = simulation_node.get_mist_map_generation()
	var map: Dictionary = simulation_node.get_mist_map()
	var size := Vector2i(int(map.get("width", 0)), int(map.get("height", 0)))
	var data: PackedFloat32Array = map.get("data", PackedFloat32Array())
	if size.x <= 0 or size.y <= 0 or data.size() != size.x * size.y * 2:
		return []
	var image := Image.create_from_data(size.x, size.y, false, Image.FORMAT_RGF, data.to_byte_array())
	image.convert(Image.FORMAT_RGH)
	var cell_m := float(map.cell_m)
	return [size, image.get_data(), Vector4(float(map.origin_x) - cell_m * 0.5, float(map.origin_z) - cell_m * 0.5,
		size.x * cell_m, size.y * cell_m)]


# On the render thread from here on.
func _step(delta: float, hull: Vector4, power: Vector2, track: Vector4, splashed: Vector4, corner: Vector2i,
		before: Vector2i, shore: Array) -> void:
	if not _ready_device():
		return
	if not shore.is_empty():
		_take_shore(shore)
	var steps := clampi(ceili(delta / STEP_MOST_S), 1, STEPS_MOST)
	var dt := minf(delta / steps, STEP_MOST_S)
	if corner != before:
		_run(3, hull, power, dt, track, splashed, corner, before)
	for i in steps:
		_run(0, hull, power, dt, track, splashed, corner, before)
		_run(1, hull, power, dt, track, splashed, corner, before)
		splashed.z = 0.0
		_read = 1 - _read
	_run(2, hull, power, dt, track, splashed, corner, before)


# One pass over the grid: 0 across, 1 down and on, 2 what is drawn, 3 clears what the window moved onto.
func _run(mode: int, hull: Vector4, power: Vector2, dt: float, track: Vector4, splashed: Vector4, corner: Vector2i,
		before: Vector2i) -> void:
	var push := PackedFloat32Array([hull.x, hull.y, hull.z, hull.w, power.x, power.y, dt, mode, track.x, track.y, track.z,
		track.w, splashed.x, splashed.y, splashed.z, splashed.w]).to_byte_array()
	push.append_array(PackedInt32Array([corner.x, corner.y, before.x, before.y]).to_byte_array())
	push.append_array(PackedFloat32Array([_shore_bounds.x, _shore_bounds.y, _shore_bounds.z, _shore_bounds.w]).to_byte_array())
	var list := _rd.compute_list_begin()
	_rd.compute_list_bind_compute_pipeline(list, _pipeline)
	_rd.compute_list_bind_uniform_set(list, _sets[_read], 0)
	_rd.compute_list_set_push_constant(list, push, push.size())
	_rd.compute_list_dispatch(list, CELLS / GROUP, CELLS / GROUP, 1)
	_rd.compute_list_end()


func _ready_device() -> bool:
	if _pipeline.is_valid():
		return true
	_rd = RenderingServer.get_rendering_device()
	if _rd == null:
		return false
	_shader = _rd.shader_create_from_spirv(WAVES.get_spirv())
	if not _shader.is_valid():
		return false
	_pipeline = _rd.compute_pipeline_create(_shader)
	var sampler := RDSamplerState.new()
	sampler.min_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	sampler.mag_filter = RenderingDevice.SAMPLER_FILTER_LINEAR
	_linear = _rd.sampler_create(sampler)
	for i in 2:
		_states[i] = _grid(RenderingDevice.DATA_FORMAT_R32G32B32A32_SFLOAT)
	_across = _grid(RenderingDevice.DATA_FORMAT_R16G16B16A16_SFLOAT)
	_drawn = _grid(RenderingDevice.DATA_FORMAT_R16G16B16A16_SFLOAT)
	_take_shore([Vector2i.ONE, PackedByteArray([0, 0x3c, 0, 0]), Vector4.ZERO])
	_texture.texture_rd_rid = _drawn
	return true


func _grid(format: RenderingDevice.DataFormat) -> RID:
	var made := RDTextureFormat.new()
	made.format = format
	made.width = CELLS
	made.height = CELLS
	made.usage_bits = RenderingDevice.TEXTURE_USAGE_STORAGE_BIT | RenderingDevice.TEXTURE_USAGE_SAMPLING_BIT \
		| RenderingDevice.TEXTURE_USAGE_CAN_COPY_TO_BIT
	var texture := _rd.texture_create(made, RDTextureView.new())
	_rd.texture_clear(texture, Color(0.0, 0.0, 0.0, 0.0), 0, 1, 0, 1)
	return texture


func _take_shore(shore: Array) -> void:
	var made := RDTextureFormat.new()
	made.format = RenderingDevice.DATA_FORMAT_R16G16_SFLOAT
	made.width = shore[0].x
	made.height = shore[0].y
	made.usage_bits = RenderingDevice.TEXTURE_USAGE_SAMPLING_BIT
	for made_set in _sets:
		if made_set.is_valid():
			_rd.free_rid(made_set)
	if _shore.is_valid():
		_rd.free_rid(_shore)
	_shore = _rd.texture_create(made, RDTextureView.new(), [shore[1]])
	_shore_bounds = shore[2]
	for i in 2:
		_sets[i] = _rd.uniform_set_create([
			_uniform(RenderingDevice.UNIFORM_TYPE_IMAGE, 0, [_states[i]]),
			_uniform(RenderingDevice.UNIFORM_TYPE_IMAGE, 1, [_across]),
			_uniform(RenderingDevice.UNIFORM_TYPE_IMAGE, 2, [_drawn]),
			_uniform(RenderingDevice.UNIFORM_TYPE_SAMPLER_WITH_TEXTURE, 3, [_linear, _shore]),
			_uniform(RenderingDevice.UNIFORM_TYPE_IMAGE, 4, [_states[1 - i]])], _shader, 0)


func _uniform(type: RenderingDevice.UniformType, binding: int, ids: Array) -> RDUniform:
	var uniform := RDUniform.new()
	uniform.uniform_type = type
	uniform.binding = binding
	for id: RID in ids:
		uniform.add_id(id)
	return uniform


func _free_all() -> void:
	if _rd == null:
		return
	for id: RID in _sets + [_shore, _drawn, _across] + _states + [_linear, _pipeline, _shader]:
		if id.is_valid():
			_rd.free_rid(id)
	_pipeline = RID()

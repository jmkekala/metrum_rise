# SPDX-License-Identifier: GPL-3.0-or-later

## The shore's reed beds and lily pads as the water's tint (`VEG-47`): past the floor's water
## plants the water itself takes their colour, so from altitude a bed shows as the green, ragged
## belt a Finnish bay shows, not as open water.
##
## Reads get_water_plant_grid (reed density, lily density, 8 m texels) over a WINDOW_M square
## around the camera into two R8 textures, the globals water_reed_map and water_lily_map with
## their bounds water_plant_bounds (x, z origin, x, z size), which water.gdshader mixes into the
## water by distance. A third, water_sand_map, holds the painted beaches' sand (`VEG-58`), over which
## the shallows are clearer and browner. The window moves in RECENTRE_M steps, so it is read again only once the
## camera has crossed one, or when the field under it may have changed: the land cover epoch
## moved and get_water_plant_revision over the window did (its water, or a painted beach, which
## keeps its water open), so shaping dry ground reads nothing. At most one read per POLL_FRAMES.
## A read is O(texels) over the field's cached blocks, the missing ones built in parallel. It runs
## in the background (`RENDER-135`: 10 ms a frame could not hide); only the first is waited for.
extends Node

const WINDOW_M := 4096.0
const RECENTRE_M := 512.0
const POLL_FRAMES := 30

## The SimulationNode the field is read from.
var simulation_node: Node
var _origin := Vector2(INF, INF)
var _land_epoch := -1
var _plant_revision := -1
var _last_read_frame := -POLL_FRAMES
# Whether a window is being read: the next waits for it.
var _reading := false
# The reed, lily and sand textures, by layer name.
var _textures := {}

func _process(_delta: float) -> void:
	var camera := get_viewport().get_camera_3d()
	if camera == null or simulation_node == null:
		return
	if _reading:
		var landed: Dictionary = simulation_node.take_water_plant_window()
		if landed.is_empty():
			return
		_reading = false
		if int(landed["width"]) == 0:
			_origin = Vector2(INF, INF)
		else:
			_publish(landed)
	var eye := Vector2(camera.global_position.x, camera.global_position.z)
	var origin := (eye / RECENTRE_M).round() * RECENTRE_M - Vector2.ONE * WINDOW_M * 0.5
	var frame := Engine.get_process_frames()
	if frame - _last_read_frame < POLL_FRAMES:
		return
	var moved := origin != _origin
	var epoch := int(simulation_node.get_land_cover_epoch())
	if not moved and epoch == _land_epoch:
		return
	_land_epoch = epoch
	var revision := int(simulation_node.get_water_plant_revision(origin, WINDOW_M))
	if not moved and revision == _plant_revision:
		return
	_plant_revision = revision
	_origin = origin
	_last_read_frame = frame
	var window := Rect2(_origin, Vector2.ONE * WINDOW_M)
	if _textures.is_empty():
		_publish(simulation_node.get_water_plant_grid(window))
	else:
		_reading = simulation_node.request_water_plant_window(window)

func _publish(grid: Dictionary) -> void:
	var width := int(grid.get("width", 0))
	var height := int(grid.get("height", 0))
	if width == 0 or height == 0:
		return
	for layer: String in ["reed", "lily", "sand"]:
		var image := Image.create_from_data(width, height, false, Image.FORMAT_R8, grid[layer])
		var texture: ImageTexture = _textures.get(layer)
		if texture == null or texture.get_size() != Vector2(width, height):
			texture = ImageTexture.create_from_image(image)
			_textures[layer] = texture
			RenderingServer.global_shader_parameter_set(StringName("water_%s_map" % layer), texture)
		else:
			texture.update(image)
	var o: Vector2 = grid["origin"]
	var t: float = grid["texel_m"]
	RenderingServer.global_shader_parameter_set(&"water_plant_bounds",
		Vector4(o.x, o.y, width * t, height * t))

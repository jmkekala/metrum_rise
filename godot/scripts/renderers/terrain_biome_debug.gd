# SPDX-License-Identifier: GPL-3.0-or-later

## Publishes the world's biome map (`VEG-53`) as the `terrain_biome_debug_map` /
## `terrain_biome_debug_bounds` shader globals while the terrain debug view `biome` (15) is on.
##
## The map is one class id byte per terrain sample (about 5.3 MB on the shipped Kuopio), so it is
## uploaded only when the view is selected or the map changes while it is shown, and released when
## the view is turned off. While the biome brush paints, the map changes every stamp: the upload
## follows at most every `FOLLOW_INTERVAL_MS`, and once more after the last stamp.
extends RefCounted

const BIOME_VIEW := 15
const MAP := &"terrain_biome_debug_map"
const BOUNDS := &"terrain_biome_debug_bounds"
const FOLLOW_INTERVAL_MS := 150

var _texture: ImageTexture
var _revision := -1
var _generation := -1
var _uploaded_ms := 0

## Ground detail must yield to the class map at every camera height.
static func active() -> bool:
	return MetrumDebug.visual_mode_index("terrain_visual") == BIOME_VIEW

## Uploads or releases the map to match the current `terrain_visual` mode.
func sync(simulation_node: Node) -> void:
	if not active():
		_release()
		return
	var revision := int(simulation_node.get_biome_map_revision())
	var generation := int(simulation_node.get_biome_edit_generation())
	if _texture != null and revision == _revision and generation == _generation:
		return
	var map: Dictionary = simulation_node.get_biome_debug_map()
	var width := int(map.get("width", 0))
	var height := int(map.get("height", 0))
	var data: PackedByteArray = map.get("data", PackedByteArray())
	if width <= 0 or height <= 0 or data.size() != width * height:
		_release()
		return
	var image := Image.create_from_data(width, height, false, Image.FORMAT_R8, data)
	_revision = int(map.get("revision", revision))
	_generation = generation
	_uploaded_ms = Time.get_ticks_msec()
	# A painted map keeps its size: the texture is updated in place.
	if _texture != null and _texture.get_size() == Vector2(width, height):
		_texture.update(image)
	else:
		_texture = ImageTexture.create_from_image(image)
		RenderingServer.global_shader_parameter_set(MAP, _texture)
	RenderingServer.global_shader_parameter_set(BOUNDS, map.get("bounds", Vector4.ZERO))

## Called every frame: while the view is shown, uploads a map the brush or an undo changed, at most
## every `FOLLOW_INTERVAL_MS`. O(1) while nothing changed.
func follow(simulation_node: Node) -> void:
	if _texture == null or Time.get_ticks_msec() - _uploaded_ms < FOLLOW_INTERVAL_MS:
		return
	sync(simulation_node)

func _release() -> void:
	if _texture == null:
		return
	_texture = null
	_revision = -1
	_generation = -1
	RenderingServer.global_shader_parameter_set(BOUNDS, Vector4.ZERO)

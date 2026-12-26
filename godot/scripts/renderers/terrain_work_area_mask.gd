# SPDX-License-Identifier: GPL-3.0-or-later

## One work area mask of the terrain shader: the drawn coal pits, grain fields or peat fields, or
## the bare compartments of the forest areas, as a texture over their own rectangle of the world. Rust builds the texels; this holds the texture,
## uploads it only when the sites' revision moves (or the mask was marked dirty) and binds it.
##
## Rust methods called: `<prefix>_size()`, `<prefix>_world_bounds()` and `<prefix>_data()` of the
##   prefix given (`get_coal_pit_overlay`, `get_agriculture_field_overlay`,
##   `get_peat_field_overlay`, `get_felled_ground`).
extends RefCounted

var texture: ImageTexture
var world_bounds := Vector4.ZERO
var dirty := true
# Texture uploads since the mask was made: at most one a refresh, none while nothing changed.
var uploads := 0

var _simulation: Object
var _prefix: StringName
var _format: Image.Format
var _texture_parameter: StringName
var _bounds_parameter: StringName
var _revision := -1
var _empty := false

func _init(prefix: StringName, format: Image.Format, texture_parameter: StringName,
		bounds_parameter: StringName) -> void:
	_prefix = prefix
	_format = format
	_texture_parameter = texture_parameter
	_bounds_parameter = bounds_parameter

## Takes the mask of `simulation`'s sites at `revision` if it is not the held one; true when the
## materials must be bound again. A payload that does not fit its size is asked for again.
func refresh(simulation: Object, revision: int) -> bool:
	if texture != null and not dirty and revision == _revision and simulation == _simulation:
		return false
	var dims: Vector2 = simulation.call(_prefix + "_size")
	var width := int(dims.x)
	var height := int(dims.y)
	var bytes: PackedByteArray = simulation.call(_prefix + "_data")
	var empty := bytes.is_empty()
	var byte_count := Image.create(1, 1, false, _format).get_data_size() * width * height
	if byte_count <= 0 or not (empty or bytes.size() == byte_count):
		return false
	_simulation = simulation
	_revision = revision
	dirty = false
	# No site before and none now: the held black texture stays.
	if texture != null and empty and _empty:
		return false
	_empty = empty
	world_bounds = simulation.call(_prefix + "_world_bounds")
	if empty:
		bytes = PackedByteArray()
		bytes.resize(byte_count)
	var image := Image.create_from_data(width, height, false, _format, bytes)
	if texture != null and Vector2i(texture.get_size()) == Vector2i(width, height):
		texture.update(image)
	else:
		texture = ImageTexture.create_from_image(image)
	uploads += 1
	return true

## Binds the mask to one terrain material.
func bind(material: ShaderMaterial) -> void:
	material.set_shader_parameter(_texture_parameter, texture)
	material.set_shader_parameter(_bounds_parameter, world_bounds)

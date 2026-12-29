# SPDX-License-Identifier: GPL-3.0-or-later

## The packs' texture files, one texture a file however many models, tiers and schemes bind it, and
## read only once something that binds it is drawn (`RENDER-140`). A texture starts as one texel of a
## neutral colour, so materials can bind it at once; want() has a worker read, decode and prepare the
## file for what it is read as, and pump() gives the picture to the same texture, which every material
## then shows.
extends RefCounted

## What a file is read as: it decides how its mipmaps are made.
enum Role { COLOR, NORMAL, EMISSION }

## What a texture shows until its file is read, by what it is for. The emission's alpha is its share
## of glass (`prepared`): none, so that no window is lit before the mask is read.
const ALBEDO := Color(0.55, 0.53, 0.5)
const NORMAL := Color(0.5, 0.5, 1.0)
const ORM := Color(1.0, 0.8, 0.0)
const EMISSION := Color(0.0, 0.0, 0.0, 0.0)
# Files read at once during play; the simulation's own threads keep the rest.
const READERS := 4
# Main-thread time a frame for giving textures their pictures, microseconds; one is always given.
const BUDGET_US := 1500

## A file's texture.
class PackTexture extends ImageTexture:
	var path := ""
	var role := Role.COLOR
	var asked := false
	var is_read := false

class Reading:
	var texture: PackTexture
	var image: Image
	var task := -1

# File, its time of change and whether it is read as emission -> WeakRef of its PackTexture: it goes
# with the last material.
static var _live: Dictionary = {}
static var _queue: Array[PackTexture] = []
static var _reading: Array[Reading] = []

## The texture of the file at `path` read as `role`, showing `meanwhile` until it is read, or read at
## once with `now`. An image also used outside emission keeps its own alpha there.
static func of(path: String, role: Role, meanwhile: Color, now := false) -> PackTexture:
	var key := "%s|%d|%s" % [path, FileAccess.get_modified_time(path), role == Role.EMISSION]
	var held: WeakRef = _live.get(key)
	var texture: PackTexture = held.get_ref() if held != null else null
	if texture == null:
		texture = PackTexture.new()
		texture.path = path
		texture.role = role
		_live[key] = weakref(texture)
		if now and read_texture(texture):
			return texture
		var texel := Image.create(1, 1, false, Image.FORMAT_RGBA8)
		texel.fill(meanwhile)
		texture.set_image(texel)
	elif now:
		read_texture(texture)
	return texture

## Has the files behind a material's textures read. Any other texture is left alone.
static func want(material: Material) -> void:
	for texture in _bound(material):
		if not texture.asked:
			texture.asked = true
			_queue.append(texture)

## Reads one texture's file now, on this thread; false if it holds no picture.
static func read_texture(texture: PackTexture) -> bool:
	for reading in _reading:
		if reading.texture == texture:
			_reading.erase(reading)
			_finish(reading)
			return texture.is_read
	if texture.asked and not _queue.has(texture):
		return texture.is_read
	texture.asked = true
	_queue.erase(texture)
	return _give(texture, _read(texture.path, texture.role))

## One frame's share of the work: O(files being read), at most READERS.
static func pump() -> void:
	var started := Time.get_ticks_usec()
	for i in range(_reading.size() - 1, -1, -1):
		if WorkerThreadPool.is_task_completed(_reading[i].task):
			_finish(_reading.pop_at(i))
			if Time.get_ticks_usec() - started > BUDGET_US:
				break
	_start(READERS)

## Whether a file is still to be read.
static func is_reading() -> bool:
	return not _queue.is_empty() or not _reading.is_empty()

## Waits for every file asked for: behind the loading screen, on every core.
static func finish() -> void:
	while is_reading():
		_start(maxi(READERS, OS.get_processor_count()))
		_finish(_reading.pop_front())

static func _start(most: int) -> void:
	while _reading.size() < most and not _queue.is_empty():
		var reading := Reading.new()
		reading.texture = _queue.pop_front()
		var path := reading.texture.path
		var role := reading.texture.role
		reading.task = WorkerThreadPool.add_task(func() -> void: reading.image = _read(path, role), false, "pack texture")
		_reading.append(reading)

static func _finish(reading: Reading) -> void:
	WorkerThreadPool.wait_for_task_completion(reading.task)
	_give(reading.texture, reading.image)

static func _read(path: String, role: Role) -> Image:
	return prepared(Image.load_from_file(path) if FileAccess.file_exists(path) else null, role)

## `image` with the mipmaps of what it is read as, null if it holds no picture. An emission mask's alpha
## becomes its linear share of glass, taken from the full-size texels before they are averaged; normals
## are made whole again at each level. Touches nothing shared, so any thread may run it. O(its texels).
static func prepared(image: Image, role: Role) -> Image:
	if image == null or image.is_empty():
		return null
	if role == Role.EMISSION:
		if image.is_compressed() and image.decompress() != OK:
			return null
		image.clear_mipmaps()
		image.convert(Image.FORMAT_RGBA8)
		var width := image.get_width()
		image.set_data(width, image.get_height(), false, Image.FORMAT_RGBA8,
			BuildingTextureMask.encode_glass_share(image.get_data(), width))
	if not image.has_mipmaps():
		if image.is_compressed() and image.decompress() != OK:
			return null
		if image.generate_mipmaps(role == Role.NORMAL) != OK:
			return null
	return image

static func _give(texture: PackTexture, image: Image) -> bool:
	if image == null or image.is_empty():
		push_warning("Pack texture could not be read: " + texture.path)
		return false
	texture.set_image(image)
	texture.is_read = true
	return true

static func _bound(material: Material) -> Array[PackTexture]:
	var out: Array[PackTexture] = []
	if material is ShaderMaterial and material.shader != null:
		for uniform: Dictionary in material.shader.get_shader_uniform_list():
			if uniform.type == TYPE_OBJECT:
				var texture: Variant = material.get_shader_parameter(uniform.name)
				if texture is PackTexture:
					out.append(texture)
	elif material is BaseMaterial3D:
		for slot in BaseMaterial3D.TEXTURE_MAX:
			var texture: Texture2D = material.get_texture(slot)
			if texture is PackTexture and not out.has(texture):
				out.append(texture)
	return out

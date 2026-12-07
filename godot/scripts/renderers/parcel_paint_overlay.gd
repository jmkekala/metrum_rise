# SPDX-License-Identifier: GPL-3.0-or-later

## The parcel system's paint as a tint on the receiving ground (`PARCEL-09` part 2,
## `docs/parcels.md` 19.15). Per resident 512 m chunk of the zoning ring one layer of the global
## `parcel_paint_masks` array holds its 65,536 paint codes as Rust made them; layer 0 holds the
## chunk table and Rust's palette; `zoning_ground.gdshaderinc` draws them, so the ground's own lit
## materials take the tint and the cloud shadow. While shown, the ground draws the paint instead of
## the cells. The book's change gates are read each shown frame; chunk revisions only when they
## moved or the ring took chunks; masks only for chunks whose revision changed, two a frame.
## A gesture's preview (`set_preview`, the arrays `paint_begin` and `paint_move` return) replaces
## its chunks' layers until `clear_preview`.
##
## Rust methods called: try_get_parcel_draw_epochs(), try_get_parcel_paint_chunk_states(),
##   try_get_parcel_paint_chunk(), try_get_parcel_paint_preview(), get_parcel_paint_palette(),
##   get_terrain_world_size(), get_zoning_cell_chunk_span()
extends Node3D

# A layer: 64 x 256 RGBA8 pixels, four codes a pixel, exactly a mask's 65,536 bytes.
const WIDTH := 64
const HEIGHT := 256
const LAYER_BYTES := WIDTH * HEIGHT * 4
# Layer 0: the chunk table in every row but the last, the palette in the last.
const TABLE_CHUNKS := WIDTH * (HEIGHT - 1)
const PALETTE_ROW := HEIGHT - 1
const UPLOADS_PER_FRAME := 2
# Layers made at the first show (the table and seven chunks, 512 KiB); the array doubles past them.
const FIRST_LAYERS := 8

var simulation_node: Node
## The streaming core holding the zoning ring; found beside the overlay when left unset.
var stream_node: Node
## Whether the paint is drawn: the tool that shows it sets it (round X0: the paint tool).
var shown := false
## Mask layers uploaded (committed and preview), their bytes, and chunk table uploads.
var uploads := 0
var upload_bytes := 0
var table_uploads := 0
## Masks asked of Rust, and revision queries (each over the whole ring).
var fetches := 0
var state_queries := 0

var _span := 512.0
var _world := Vector2.ZERO
var _bounds := Rect2i()
var _masks: Texture2DArray
var _table: Image
var _table_dirty := false
var _capacity := 0
# Per resident chunk: its layer, its committed revision and bytes; preview bytes while previewed.
var _slots := {}
var _revisions := {}
var _committed := {}
var _previews := {}
# A preview the core was too busy to map into render chunks: asked again next frame.
var _waiting_preview := {}
var _epoch := PackedInt64Array()
var _ring: Array[Vector2i] = []
var _ring_revision := -1
var _check_ring := true
# Chunks of the ring whose revision differs from the shown one, nearest first, with it.
var _pending: Array[Vector2i] = []
var _pending_revisions := {}
var _was_shown := false

func _ready() -> void:
	# After the cell overlay, which writes `zoning_mask_enabled` every frame.
	process_priority = 10
	top_level = true
	if stream_node == null:
		stream_node = get_node_or_null("../StreamNode")
	_span = simulation_node.get_zoning_cell_chunk_span()
	_setup(simulation_node.get_terrain_world_size())

## Drops every layer and starts again for the current world (a load or a new world).
func full_refresh() -> void:
	_slots.clear()
	_revisions.clear()
	_committed.clear()
	_previews.clear()
	_waiting_preview = {}
	_pending.clear()
	_epoch = PackedInt64Array()
	_check_ring = true
	_masks = null
	_capacity = 0
	_setup(simulation_node.get_terrain_world_size())

func _setup(world: Vector2) -> void:
	_world = world
	var first := Vector2i((-world * 0.5 / _span).floor())
	var last := Vector2i((world * 0.5 / _span).ceil())
	_bounds = Rect2i(first, last - first)
	if _bounds.size.x * _bounds.size.y > TABLE_CHUNKS:
		push_error("Parcel paint: the world has more chunks than the chunk table holds")
	# The same bounds the cell overlay sets: the shader's chunk table is laid out by them.
	RenderingServer.global_shader_parameter_set("zoning_mask_bounds", Vector4(first.x, first.y, _bounds.size.x, _bounds.size.y))
	_table = Image.create_empty(WIDTH, HEIGHT, false, Image.FORMAT_RGBA8)
	var palette: PackedByteArray = simulation_node.get_parcel_paint_palette()
	for entry in range(palette.size() / 4):
		_table.set_pixel(entry, PALETTE_ROW, Color8(palette[entry * 4], palette[entry * 4 + 1], palette[entry * 4 + 2], palette[entry * 4 + 3]))
	_table_dirty = true

func _process(_delta: float) -> void:
	if not shown:
		if _was_shown:
			_was_shown = false
			RenderingServer.global_shader_parameter_set("parcel_paint_enabled", false)
			RenderingServer.global_shader_parameter_set("zoning_mask_enabled", false)
		return
	if _masks == null:
		_reallocate(FIRST_LAYERS)
	_was_shown = true
	_follow_ring()
	if not _waiting_preview.is_empty():
		set_preview(_waiting_preview)
	_poll()
	_publish()
	RenderingServer.global_shader_parameter_set("parcel_paint_enabled", true)
	RenderingServer.global_shader_parameter_set("zoning_mask_enabled", true)

# The ring about the camera; chunks that left it give up their layers.
func _follow_ring() -> void:
	var camera := get_viewport().get_camera_3d()
	if stream_node == null or camera == null:
		return
	var revision: int = stream_node.update_zoning_ring(camera.global_position, _span, _world)
	if revision == _ring_revision:
		return
	_ring_revision = revision
	_ring = []
	var pairs: PackedInt32Array = stream_node.get_zoning_ring()
	var resident := {}
	for at in range(0, pairs.size(), 2):
		var key := Vector2i(pairs[at], pairs[at + 1])
		_ring.append(key)
		resident[key] = true
	for key: Vector2i in _slots.keys():
		if not resident.has(key):
			_remove(key)
	_check_ring = true

# Gates, then revisions when they moved, then at most two masks.
func _poll() -> void:
	var epochs: PackedInt64Array = simulation_node.try_get_parcel_draw_epochs()
	if epochs.is_empty():
		return
	var epoch := epochs.slice(0, 2)
	if epoch != _epoch or _check_ring:
		var packed := PackedInt32Array()
		for key in _ring:
			packed.append(key.x)
			packed.append(key.y)
		var result: Dictionary = simulation_node.try_get_parcel_paint_chunk_states(packed)
		if bool(result.get("busy", true)):
			return
		state_queries += 1
		_epoch = epoch
		_check_ring = false
		var states: PackedInt64Array = result.states
		_pending.clear()
		_pending_revisions.clear()
		for i in range(_ring.size()):
			if states[i] != int(_revisions.get(_ring[i], 0)):
				_pending.append(_ring[i])
				_pending_revisions[_ring[i]] = states[i]
	var done := 0
	while not _pending.is_empty() and done < UPLOADS_PER_FRAME:
		var key: Vector2i = _pending[0]
		if int(_pending_revisions[key]) == 0:
			_pending.pop_front()
			_remove(key)
			continue
		var payload: Dictionary = simulation_node.try_get_parcel_paint_chunk(key.x, key.y)
		if bool(payload.get("busy", true)):
			return
		fetches += 1
		_pending.pop_front()
		done += 1
		var revision := int(payload.revision)
		if revision == 0:
			_remove(key)
			continue
		_revisions[key] = revision
		_committed[key] = payload.mask
		if not _previews.has(key):
			_write(key, payload.mask)

## Shows a gesture's preview: `preview` as `paint_begin` and `paint_move` return it (`chunks`,
## `texels`, `values`). Rust composes each touched chunk's mask; chunks off the ring are skipped.
func set_preview(preview: Dictionary) -> void:
	if int(preview.get("count", 0)) == 0:
		clear_preview()
		return
	var result: Dictionary = simulation_node.try_get_parcel_paint_preview(preview.chunks, preview.texels, preview.values)
	if bool(result.get("busy", true)):
		# A held core: the same preview is asked again on the next frame, so a pointer that
		# stopped there still gets its preview (`docs/debug.md`, Busy Core).
		_waiting_preview = preview
		return
	_waiting_preview = {}
	var keys: PackedInt32Array = result.chunks
	var masks: Array = result.masks
	var touched := {}
	for i in range(masks.size()):
		var key := Vector2i(keys[i * 2], keys[i * 2 + 1])
		if not _ring.has(key):
			continue
		touched[key] = true
		if _previews.get(key) != masks[i]:
			_previews[key] = masks[i]
			_write(key, masks[i])
	for key: Vector2i in _previews.keys():
		if not touched.has(key):
			_end_preview(key)
	_publish()

## Ends the preview: each previewed chunk shows its committed paint again, read at once so a
## commit's new paint replaces the preview without a frame of the old.
func clear_preview() -> void:
	_waiting_preview = {}
	for key: Vector2i in _previews.keys():
		_end_preview(key)
	_publish()

func _end_preview(key: Vector2i) -> void:
	_previews.erase(key)
	var payload: Dictionary = simulation_node.try_get_parcel_paint_chunk(key.x, key.y)
	if not bool(payload.get("busy", true)):
		fetches += 1
		if int(payload.revision) == 0:
			_remove(key)
			return
		_revisions[key] = int(payload.revision)
		_committed[key] = payload.mask
	if _committed.has(key):
		_write(key, _committed[key])
	else:
		_remove(key)

# Writes `bytes` into the chunk's layer, taking a free layer for a new chunk.
func _write(key: Vector2i, bytes: PackedByteArray) -> void:
	var slot := int(_slots.get(key, 0))
	if slot == 0:
		slot = 1
		var used := {}
		for value in _slots.values():
			used[value] = true
		while used.has(slot):
			slot += 1
		_slots[key] = slot
		_set_table(key, slot)
	if slot >= _capacity:
		_reallocate(slot + 1)
		return
	_masks.update_layer(Image.create_from_data(WIDTH, HEIGHT, false, Image.FORMAT_RGBA8, bytes), slot)
	uploads += 1
	upload_bytes += LAYER_BYTES

func _remove(key: Vector2i) -> void:
	_revisions.erase(key)
	_committed.erase(key)
	_previews.erase(key)
	if _slots.has(key):
		_slots.erase(key)
		_set_table(key, 0)

func _set_table(key: Vector2i, slot: int) -> void:
	var chunk := key - _bounds.position
	if not Rect2i(Vector2i.ZERO, _bounds.size).has_point(chunk):
		return
	var index := chunk.y * _bounds.size.x + chunk.x
	if index >= TABLE_CHUNKS:
		return
	_table.set_pixel(index % WIDTH, index / WIDTH, Color8(slot & 255, slot >> 8, 0, 255))
	_table_dirty = true

func _publish() -> void:
	if _masks != null and _table_dirty:
		_masks.update_layer(_table, 0)
		table_uploads += 1
		upload_bytes += LAYER_BYTES
		_table_dirty = false

# Grows the array to hold `layers` (doubling); every resident layer is uploaded again.
func _reallocate(layers: int) -> void:
	_capacity = maxi(2, _capacity)
	while _capacity < layers:
		_capacity *= 2
	var images: Array[Image] = []
	images.resize(_capacity)
	images.fill(Image.create_empty(WIDTH, HEIGHT, false, Image.FORMAT_RGBA8))
	images[0] = _table
	for key: Vector2i in _slots:
		var bytes: PackedByteArray = _previews.get(key, _committed.get(key, PackedByteArray()))
		if bytes.size() == LAYER_BYTES:
			images[int(_slots[key])] = Image.create_from_data(WIDTH, HEIGHT, false, Image.FORMAT_RGBA8, bytes)
			uploads += 1
	_masks = Texture2DArray.new()
	if _masks.create_from_images(images) != OK:
		push_error("Parcel paint texture allocation failed")
		_masks = null
		return
	RenderingServer.global_shader_parameter_set("parcel_paint_masks", _masks)
	upload_bytes += _capacity * LAYER_BYTES
	_table_dirty = false

## Whether every ring chunk's mask is as Rust holds it: the ring asked, no chunk left to fetch and
## the table published (the stills' wait, `docs/agent_tools.md` "Stills"). False while hidden.
func settled() -> bool:
	return shown and _ring_revision != -1 and not _check_ring and _pending.is_empty() and not _table_dirty

## Bytes the array holds on the GPU.
func resident_bytes() -> int:
	return _capacity * LAYER_BYTES

func _exit_tree() -> void:
	if _was_shown:
		RenderingServer.global_shader_parameter_set("parcel_paint_enabled", false)
		RenderingServer.global_shader_parameter_set("zoning_mask_enabled", false)
	RenderingServer.global_shader_parameter_set("parcel_paint_masks", null)

# SPDX-License-Identifier: GPL-3.0-or-later

## The outlines of the parcel system's parcels on the ground (`PARCEL-11`, `docs/parcels.md`
## 19.15): free parcels plainly, those not zoned fainter, built ones quiet. Per resident 512 m
## chunk of the zoning ring one mesh of the road tool's depth-tested line quads, a constant width
## on screen, which Rust lays on the graded ground with each line's look; the looks' colours and
## widths are `LOOKS` below. The book's change gates are read each shown frame; chunk revisions
## only when they moved or the ring took chunks; outlines only for chunks whose parcels' or
## ground's revision changed, two started a frame. Rust plans a chunk's outlines under the core
## and lays them on the ground off it, on its background pool (round T2b): the start returns a
## job, polled each frame; the chunk's old mesh stays drawn until the new one lands.
##
## The parcels of the land being zoned (round F3, `docs/parcels.md` 20.6): while the zoning tool
## drags, Rust cuts the blocks its lines touch as the release will and lays the whole outline mesh
## of each chunk that draws one; the tool hands them on (`parcels_previewed`) and they stand in
## place of the chunks' standing ones until the next preview lands or the drag ends, when the
## standing meshes, kept hidden meanwhile, come back as they were. The stretch itself is a line
## along the curb in the value's colour (`preview_changed`'s `curb`, look 3), with a mark across
## the curb where an end snapped (look 15).
##
## The hover's parcels (round F8, `docs/parcels.md` 20.23): with the Block control in force the
## tool hands on the parcels a click at the pointer gives (`parcels_previewed` with `hover` true);
## they stand in place of the chunks' standing meshes as a drag's do until the hover's preview
## ends (`hover_preview_ended`) or a press keeps them as its own. While they stand, a move of the
## book's change gates asks the hover again (`hover_again`), so an edit under them cuts them again.
## They read as not yet zoned: Rust marks each zoned free parcel the click adds or changes (look
## 17, its fill flagged), drawn at `HOVER_PREVIEW_DIM` of a standing parcel's opacity; a press
## that keeps them shows them as the drag's preview, undimmed.
##
## The zoned frontage (round F4, `docs/parcels.md` 20.8): every zoned piece of a street side, keep
## empty included, is a line along the curb in its value's look (5 to 14), laid by Rust in the
## same chunk mesh as the parcels' outlines and revised with them, so a drag's previewed chunks
## carry the lines its release will give. The hover (round F4) is a mesh of its own in look 4:
## what a press at the pointer takes and the parcel under it (`hover_drawn`).
##
## Every look's colour, width and dashes is the one table `LOOKS` below, but the values' colours,
## which are Rust's (`paint_values`: the tiles' colours): the stretch and each value's curb look
## take them.
##
## The look (round V1, `docs/parcels.md` 20.19): one language of bands on the land's side. Zoned
## frontage is a band painted on the ground along the curb, on the land's side, in its value's
## colour (keep empty dashed grey); the drag's stretch a wider, lighter band of the value (dashed
## while too short); the hover a narrow pale dashed band; each zoned free parcel is filled exactly
## in its land use's colour (Rust's triangles, `parcel_fill.gdshader`, its opacity lower at night)
## and framed by a white band inside its edge; built parcels keep a quiet ink line and no fill. A
## band is so many metres on the ground near the camera and never thinner than its pixels far
## away (`parcel_line.gdshaderinc`).
##
## The look after the first test drive (round V2, `docs/parcels.md` 20.21): every mark is soft
## and quieter. Lines and bands fade to their edges, dashes are long beside their width and fade
## at their ends (far away they merge into an even band), and at night every mark's opacity is
## `LINE_NIGHT_DIM` of the day's. The drag's stretch and the hover are halos in the road
## selection ribbon's language (`road_highlight.gdshaderinc`): a thin bright core at the curb and
## a glow falling off into the land, the hover quieter; they are drawn over the standing frontage
## (a material of their own, after the chunks').
##
## Rust methods called: try_get_parcel_draw_epochs(), try_get_parcel_chunk_states(),
##   try_start_parcel_outlines(), ParcelOutlineJob.try_take(), paint_values(),
##   get_terrain_world_size(), get_zoning_cell_chunk_span()
extends Node3D

const LineDepthShader := preload("res://scripts/shaders/parcel_line_depth.gdshader")
const FillShader := preload("res://scripts/shaders/parcel_fill.gdshader")
# The looks by the number Rust gives each line (`OutlineLook::number`): colour (`null`: the
# value's, from Rust, lightened by `STRETCH_LIGHTEN` for the stretch and the hover), width in pixels (a band's
# least), width on the ground in metres (0: a line of that many pixels; above 0: a band on the
# line's left, the land's side), dash and gap in the band's widths on the ground (0: solid),
# opacity, feather (the share of each half that fades to the edge) and glow (above 0: the band
# is a halo, its glow's opacity at the core). Round V2's pick (`docs/parcels.md` 20.21); the
# options it was shown beside are its record's values.
# Round F8: the share of a standing zoned parcel's opacity (its frame, look 0, and its fill) that
# a parcel of the hover's preview is drawn at, so the hover does not read as zoning.
const HOVER_PREVIEW_DIM := 0.5
const LOOKS := [
	[Color.WHITE, 1.0, 0.3, 0.0, 0.0, 0.6, 0.8, 0.0], # 0 free: a soft white band inside the parcel
	[Color.WHITE, 1.0, 0.0, 0.0, 0.0, 0.35, 1.0, 0.0], # 1 free, not zoned
	[Color(0.08, 0.08, 0.08), 1.25, 0.0, 0.0, 0.0, 0.35, 1.0, 0.0], # 2 built: a quiet ink line
	[null, 6.0, 3.5, 0.0, 0.0, 1.0, 0.0, 0.5], # 3 stretch: a halo
	[null, 4.0, 3.0, 0.0, 0.0, 0.6, 0.0, 0.35], # 4 hover: the stretch's halo, quieter
	[null, 3.0, 2.0, 0.0, 0.0, 0.55, 0.7, 0.0], # 5 curb: residential low
	[null, 3.0, 2.0, 0.0, 0.0, 0.55, 0.7, 0.0], # 6 curb: residential medium
	[null, 3.0, 2.0, 0.0, 0.0, 0.55, 0.7, 0.0], # 7 curb: residential high
	[null, 3.0, 2.0, 0.0, 0.0, 0.55, 0.7, 0.0], # 8 curb: commercial low
	[null, 3.0, 2.0, 0.0, 0.0, 0.55, 0.7, 0.0], # 9 curb: commercial medium
	[null, 3.0, 2.0, 0.0, 0.0, 0.55, 0.7, 0.0], # 10 curb: commercial high
	[null, 3.0, 2.0, 0.0, 0.0, 0.55, 0.7, 0.0], # 11 curb: industrial low
	[null, 3.0, 2.0, 0.0, 0.0, 0.55, 0.7, 0.0], # 12 retired: code 8, industrial medium until PARCEL-82; no look draws it
	[null, 3.0, 2.0, 0.0, 0.0, 0.55, 0.7, 0.0], # 13 retired: code 9, industrial high until PARCEL-82; no look draws it
	[null, 3.0, 2.0, 3.0, 1.5, 0.55, 0.7, 0.0], # 14 curb: keep empty, long soft dashes
	[Color.WHITE, 4.0, 0.0, 0.0, 0.0, 1.0, 0.5, 0.0], # 15 snap: a soft white mark across the curb
	[null, 4.0, 2.0, 3.0, 2.0, 0.8, 0.5, 0.5], # 16 stretch too short: a narrower halo, dashed
	[Color.WHITE, 1.0, 0.3, 0.0, 0.0, 0.6 * HOVER_PREVIEW_DIM, 0.8, 0.0], # 17 free, on the hover's preview: look 0, quieter
]
# The halo's shape (looks with a glow), after the road selection ribbon's
# (`road_highlight.gdshaderinc`: its edge 0.35 m, glow falling off 1.1 a metre, fill 0.1, edge
# whitened 35 %; here a wider core and a slower falloff, as the band is one-sided and a third of
# the ribbon's width): the core's width in metres and least pixels, the glow's falloff a metre,
# the fill under it, how far the core is mixed towards white, and how far past the line the glow
# reaches onto the street side.
const HALO_CORE_M := 0.5
const HALO_CORE_PX := 1.5
const HALO_FALLOFF := 0.8
const HALO_FILL := 0.12
const HALO_CORE_WHITE := 0.35
const HALO_STREET_M := 0.5
# Every line's, band's and halo's opacity at night as a share of the day's: the marks are unlit
# (the fills' own is `FILL_ALPHA_NIGHT`).
const LINE_NIGHT_DIM := 0.35
const STRETCH_LOOK := 3
const HOVER_LOOK := 4
const SHORT_LOOK := 16
const SNAP_LOOK := 15
const FREE_PREVIEW_LOOK := 17
# A value of code `c`'s curb look is `CURB_LOOK_BASE + c` (Rust's `CURB_LOOK_BASE`).
const CURB_LOOK_BASE := 4
# The shader's palette size (`parcel_line.gdshaderinc`, Rust's `LOOK_COUNT`).
const SHADER_LOOKS := 18
# How much lighter than its value the drag's stretch is drawn: it stands out from the standing
# frontage of the same value.
const STRETCH_LIGHTEN := 0.3
# The fills' opacity in sunlight and once the sun is down (`parcel_fill.gdshader`).
const FILL_ALPHA_DAY := 0.3
const FILL_ALPHA_NIGHT := 0.2
const UPLOADS_PER_FRAME := 2

var simulation_node: Node
## The streaming core holding the zoning ring; found beside the outlines when left unset.
var stream_node: Node
## The zoning tool whose drags show the parcels of the land being zoned; found beside the
## outlines when left unset.
var paint_tool: Node
## Whether the outlines are drawn: the tool that shows them sets it (round X0: the paint tool).
var shown := false
## Chunk meshes built, outlines started in Rust, and revision queries (each over the whole ring).
var uploads := 0
var fetches := 0
var state_queries := 0
## Drag previews shown, and their chunk meshes built (round F3).
var preview_shows := 0
var preview_uploads := 0
## Hover meshes built (round F4).
var hover_uploads := 0

var _span := 512.0
var _world := Vector2.ZERO
var _material := ShaderMaterial.new()
# The drag's stretch and the hover: the lines' shader drawn after the chunks' meshes.
var _top_material := ShaderMaterial.new()
var _fill_material := ShaderMaterial.new()
# The fills' colours by land use id (the values' colours).
var _fill_colors := PackedColorArray()
var _meshes := {}
var _revisions := {}
var _grounds := {}
var _epoch := PackedInt64Array()
var _ring: Array[Vector2i] = []
var _ring_revision := -1
var _check_ring := true
var _pending: Array[Vector2i] = []
var _pending_revisions := {}
var _pending_grounds := {}
# Chunks being laid: the start's result (`revision`, `ground`, `job`).
var _jobs := {}
# The drag's preview: the chunk meshes shown in place of the standing ones, by chunk; the
# stretch's curb line; the values' colours by code.
var _rest_meshes := {}
# The meshes in `_rest_meshes` are the hover's parcels, no drag's (round F8).
var _preview_is_hover := false
# The hover's marked parcels drawn quieter (`HOVER_PREVIEW_DIM`): false while a press keeps them.
var _marks_dimmed := true
var _curb: MeshInstance3D = null
var _hover: MeshInstance3D = null
var _colours := {}
var _colors := PackedColorArray()

func _ready() -> void:
	top_level = true
	if stream_node == null:
		stream_node = get_node_or_null("../StreamNode")
	if paint_tool == null:
		paint_tool = get_node_or_null("../PaintTool")
	if paint_tool != null:
		paint_tool.parcels_previewed.connect(_on_parcels_previewed)
		paint_tool.preview_changed.connect(_on_drag_answer)
		paint_tool.hover_drawn.connect(_on_hover_drawn)
		paint_tool.hover_preview_ended.connect(_on_hover_preview_ended)
	_span = simulation_node.get_zoning_cell_chunk_span()
	_world = simulation_node.get_terrain_world_size()
	_colors.resize(SHADER_LOOKS)
	for look in range(LOOKS.size()):
		_colors[look] = _look_colour(look, LOOKS[look][0] if LOOKS[look][0] != null else Color.WHITE)
	# As the road tool's depth-tested lines; the drag's and the hover's halos after the chunks',
	# so they lie over the standing frontage.
	_material.shader = LineDepthShader
	_top_material.shader = LineDepthShader
	_material.render_priority = 8
	_top_material.render_priority = 9
	_set_line_parameter("colors", _colors)
	# the table's columns 1 to 4, 6 and 7 by the shader's names (the opacity is in the colours)
	var columns := {"widths_px": 1, "widths_m": 2, "dashes": 3, "gaps": 4, "feathers": 6, "glows": 7}
	for name: String in columns:
		var values := PackedFloat32Array()
		values.resize(SHADER_LOOKS)
		for look in range(LOOKS.size()):
			values[look] = LOOKS[look][columns[name]]
		_set_line_parameter(name, values)
	for pair in [["halo_core_m", HALO_CORE_M], ["halo_core_px", HALO_CORE_PX], ["halo_falloff", HALO_FALLOFF],
			["halo_fill", HALO_FILL], ["halo_core_white", HALO_CORE_WHITE], ["halo_street_m", HALO_STREET_M],
			["night_dim", LINE_NIGHT_DIM]]:
		_set_line_parameter(pair[0], pair[1])
	_fill_colors.resize(16)
	_fill_material.shader = FillShader
	_fill_material.set_shader_parameter("colors", _fill_colors)
	_fill_material.set_shader_parameter("alpha_day", FILL_ALPHA_DAY)
	_fill_material.set_shader_parameter("alpha_night", FILL_ALPHA_NIGHT)
	_fill_material.set_shader_parameter("preview_dim", HOVER_PREVIEW_DIM)
	# Under the lines.
	_fill_material.render_priority = 7

## Drops every outline and starts again for the current world (a load or a new world).
func full_refresh() -> void:
	clear_rest_preview()
	_colours.clear()
	for key: Vector2i in _meshes.keys():
		_remove(key)
	_epoch = PackedInt64Array()
	_pending.clear()
	_jobs.clear()
	_check_ring = true
	_world = simulation_node.get_terrain_world_size()

func _process(_delta: float) -> void:
	visible = shown
	if not shown:
		return
	if _colours.is_empty():
		_read_colours()
	_follow_ring()
	var epochs: PackedInt64Array = simulation_node.try_get_parcel_draw_epochs()
	if epochs.is_empty():
		return
	var epoch := PackedInt64Array([epochs[0], epochs[2], epochs[3], epochs[4], epochs[5], epochs[6]])
	if epoch != _epoch or _check_ring:
		var packed := PackedInt32Array()
		for key in _ring:
			packed.append(key.x)
			packed.append(key.y)
		var result: Dictionary = simulation_node.try_get_parcel_chunk_states(packed)
		if bool(result.get("busy", true)):
			return
		state_queries += 1
		# the book changed under the hover's parcels: the hover is asked again (round F8)
		if epoch != _epoch and _preview_is_hover and paint_tool != null:
			paint_tool.hover_again()
		_epoch = epoch
		_check_ring = false
		var states: PackedInt64Array = result.states
		var grounds: PackedInt64Array = result.grounds
		_pending.clear()
		_pending_revisions.clear()
		_pending_grounds.clear()
		for i in range(_ring.size()):
			var key := _ring[i]
			if states[i] != int(_revisions.get(key, 0)) or grounds[i] != int(_grounds.get(key, 0)):
				_pending.append(key)
				_pending_revisions[key] = states[i]
				_pending_grounds[key] = grounds[i]
		# a job laying what the chunk no longer is lands for nothing
		for key: Vector2i in _jobs.keys():
			var job: Dictionary = _jobs[key]
			if not _pending_revisions.has(key) or int(job.revision) != int(_pending_revisions[key]) or int(job.ground) != int(_pending_grounds[key]):
				_jobs.erase(key)
	# A chunk stays pending until its mesh lands: jobs out are polled, and at most
	# `UPLOADS_PER_FRAME` new ones start.
	var started := 0
	var at := 0
	while at < _pending.size():
		var key: Vector2i = _pending[at]
		if _jobs.has(key):
			var laid: Dictionary = _jobs[key].job.try_take()
			if bool(laid.get("ready", false)):
				_replace(key, _jobs[key], laid)
				_jobs.erase(key)
				_pending.remove_at(at)
			else:
				at += 1
			continue
		if int(_pending_revisions[key]) == 0:
			_pending.remove_at(at)
			_remove(key)
			continue
		if started == UPLOADS_PER_FRAME:
			break
		var plan: Dictionary = simulation_node.try_start_parcel_outlines(key.x, key.y)
		if bool(plan.get("busy", true)):
			return
		fetches += 1
		started += 1
		_jobs[key] = plan
		at += 1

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
	for key: Vector2i in _meshes.keys():
		if not resident.has(key):
			_remove(key)
	_check_ring = true

# The chunk's outline mesh from Rust's arrays, uploaded as they are; `plan` is the start's
# result (its revisions), `laid` the job's mesh. Kept hidden while a rest preview stands in its
# place.
func _replace(key: Vector2i, plan: Dictionary, laid: Dictionary) -> void:
	var revision := int(plan.revision)
	var indices: PackedInt32Array = laid.indices
	if revision == 0 or (indices.is_empty() and (laid.get("fill_indices", PackedInt32Array()) as PackedInt32Array).is_empty()):
		_remove(key)
		return
	var instance: MeshInstance3D = _meshes.get(key)
	if instance == null:
		instance = _new_instance()
		_meshes[key] = instance
	instance.mesh = _mesh_of(laid, _material)
	instance.visible = not _rest_meshes.has(key)
	_revisions[key] = revision
	_grounds[key] = int(plan.ground)
	uploads += 1

func _remove(key: Vector2i) -> void:
	_revisions.erase(key)
	_grounds.erase(key)
	_jobs.erase(key)
	var instance: MeshInstance3D = _meshes.get(key)
	if instance != null:
		instance.queue_free()
		_meshes.erase(key)

# An outline mesh from Rust's arrays (`vertices`, `uv`, `uv2`, `custom0`, `indices`) in
# `line_material`, and the fills' surface after it when Rust laid one (`fill_vertices`,
# `fill_custom0`, `fill_indices`).
func _mesh_of(laid: Dictionary, line_material: ShaderMaterial) -> ArrayMesh:
	var mesh := ArrayMesh.new()
	var custom := Mesh.ARRAY_CUSTOM_R_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT
	if not (laid.indices as PackedInt32Array).is_empty():
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = laid.vertices
		arrays[Mesh.ARRAY_TEX_UV] = laid.uv
		arrays[Mesh.ARRAY_TEX_UV2] = laid.uv2
		arrays[Mesh.ARRAY_CUSTOM0] = laid.custom0
		arrays[Mesh.ARRAY_INDEX] = laid.indices
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {}, custom)
		mesh.surface_set_material(mesh.get_surface_count() - 1, line_material)
	var fill: PackedInt32Array = laid.get("fill_indices", PackedInt32Array())
	if not fill.is_empty():
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = laid.fill_vertices
		arrays[Mesh.ARRAY_CUSTOM0] = laid.fill_custom0
		arrays[Mesh.ARRAY_INDEX] = fill
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {}, custom)
		mesh.surface_set_material(mesh.get_surface_count() - 1, _fill_material)
	return mesh

func _new_instance() -> MeshInstance3D:
	var instance := MeshInstance3D.new()
	instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(instance)
	return instance

# The drag's answer: its stretch's curb line in the value's colour; a drag that ended shows the
# standing outlines again.
func _on_drag_answer(answer: Dictionary) -> void:
	if not bool(answer.get("active", false)):
		clear_rest_preview()
		return
	# a press that kept the hover's parcels shows them as its own preview, undimmed
	_preview_is_hover = false
	_dim_marks(false)
	if not shown:
		return
	var curb: Dictionary = answer.get("curb", {})
	if _curb == null:
		_curb = _new_instance()
	var indices: PackedInt32Array = curb.get("indices", PackedInt32Array())
	_curb.mesh = null if indices.is_empty() else _mesh_of(curb, _top_material)
	_set_stretch_colour()

# The values' colours from Rust's list (read once a world), into each value's curb look and the
# fills (by land use id: codes 1 to 9).
func _read_colours() -> void:
	for entry in simulation_node.paint_values():
		_colours[int(entry["code"])] = entry["color"]
	for code: int in _colours.keys():
		var look: int = CURB_LOOK_BASE + code
		if code > 0 and look < SHADER_LOOKS and LOOKS[look][0] == null:
			_colors[look] = _look_colour(look, _colours[code])
		if code > 0 and code < _fill_colors.size():
			_fill_colors[code] = _colours[code]
	_set_line_parameter("colors", _colors)
	_fill_material.set_shader_parameter("colors", _fill_colors)

# The value's colour, lightened, for the stretch's and the hover's looks (and the snap marks' when
# their look takes the value's).
func _set_stretch_colour() -> void:
	if _colours.is_empty():
		_read_colours()
	var colour: Color = (_colours.get(int(paint_tool.value), Color.WHITE) as Color).lightened(STRETCH_LIGHTEN)
	if _colors[STRETCH_LOOK] != _look_colour(STRETCH_LOOK, colour):
		for look in [STRETCH_LOOK, SHORT_LOOK, SNAP_LOOK, HOVER_LOOK]:
			if LOOKS[look][0] == null:
				_colors[look] = _look_colour(look, colour)
		_set_line_parameter("colors", _colors)

# A look's colour as the shader takes it: its opacity (`LOOKS` column 5) in the alpha.
func _look_colour(look: int, colour: Color) -> Color:
	return Color(colour, colour.a * LOOKS[look][5])

# A parameter of the lines' shader, on the standing meshes' material and the halos'.
func _set_line_parameter(name: String, value: Variant) -> void:
	_material.set_shader_parameter(name, value)
	_top_material.set_shader_parameter(name, value)

# The hover's answer: its mesh in place of the last, or none when it clears.
func _on_hover_drawn(answer: Dictionary) -> void:
	var curb: Dictionary = answer.get("curb", {})
	var indices: PackedInt32Array = curb.get("indices", PackedInt32Array())
	if indices.is_empty():
		if _hover != null:
			_hover.queue_free()
			_hover = null
		return
	if _hover == null:
		_hover = _new_instance()
	_set_stretch_colour()
	_hover.mesh = _mesh_of(curb, _top_material)
	hover_uploads += 1

# The drag's previewed chunk meshes in place of the standing ones, the last preview's dropped. A
# chunk with no parcel left draws an empty mesh: the standing one stays hidden all the same.
func _on_parcels_previewed(laid: Dictionary) -> void:
	var hover := bool(laid.get("hover", false))
	if not shown or not (hover or paint_tool.preview.get("active", false)):
		return
	_clear_preview_meshes()
	_preview_is_hover = hover
	preview_shows += 1
	var chunks: PackedInt32Array = laid.chunks
	var meshes: Array = laid.meshes
	for i in range(meshes.size()):
		var key := Vector2i(chunks[2 * i], chunks[2 * i + 1])
		var instance := _new_instance()
		var arrays: Dictionary = meshes[i]
		if not (arrays.indices as PackedInt32Array).is_empty() or not (arrays.get("fill_indices", PackedInt32Array()) as PackedInt32Array).is_empty():
			instance.mesh = _mesh_of(arrays, _material)
		_rest_meshes[key] = instance
		var standing: MeshInstance3D = _meshes.get(key)
		if standing != null:
			standing.visible = false
		preview_uploads += 1

## Ends the drag's preview: the standing meshes come back and the curb line goes.
func clear_rest_preview() -> void:
	_clear_preview_meshes()
	_dim_marks(true)
	if _curb != null:
		_curb.queue_free()
		_curb = null

# The hover's marked parcels (look 17 and the flagged fills) at `HOVER_PREVIEW_DIM` of the
# standing opacity, or as look 0 and plain fills while a press keeps them as its preview.
func _dim_marks(dimmed: bool) -> void:
	if dimmed == _marks_dimmed:
		return
	_marks_dimmed = dimmed
	var look := FREE_PREVIEW_LOOK if dimmed else 0
	_colors[FREE_PREVIEW_LOOK] = _look_colour(look, LOOKS[look][0])
	_set_line_parameter("colors", _colors)
	_fill_material.set_shader_parameter("preview_dim", HOVER_PREVIEW_DIM if dimmed else 1.0)

# The hover's parcels ended with no press keeping them (round F8): the standing meshes again.
func _on_hover_preview_ended() -> void:
	if _preview_is_hover:
		_clear_preview_meshes()

func _clear_preview_meshes() -> void:
	_preview_is_hover = false
	for key: Vector2i in _rest_meshes.keys():
		_rest_meshes[key].queue_free()
		var standing: MeshInstance3D = _meshes.get(key)
		if standing != null:
			standing.visible = true
	_rest_meshes.clear()

## Whether every ring chunk's outlines have landed: the ring asked, no chunk left to lay and no
## job out (the stills' wait, `docs/agent_tools.md` "Stills"). False while hidden.
func settled() -> bool:
	return shown and _ring_revision != -1 and not _check_ring and _pending.is_empty() and _jobs.is_empty()

## The chunk meshes resident.
func resident_chunks() -> int:
	return _meshes.size()

## The chunks whose drag preview (or the hover's parcels) is shown in place of their standing
## meshes.
func preview_chunks() -> Array:
	return _rest_meshes.keys()

## Whether the preview shown is the hover's parcels, no drag's (round F8).
func preview_is_hover() -> bool:
	return _preview_is_hover and not _rest_meshes.is_empty()

## The drag's curb line mesh, null for none.
func curb_mesh() -> Mesh:
	return _curb.mesh if _curb != null else null

## The hover's mesh, null for none.
func hover_mesh() -> Mesh:
	return _hover.mesh if _hover != null else null

## The colour, width in pixels and width on the ground of look `look` as the material holds them.
func look_of(look: int) -> Array:
	return [_colors[look], LOOKS[look][1], LOOKS[look][2]]

## The mesh drawn for `key`: the drag preview's while one is shown there, else the standing one,
## null for none.
func drawn_mesh(key: Vector2i) -> Mesh:
	var instance: MeshInstance3D = _rest_meshes.get(key, _meshes.get(key))
	return instance.mesh if instance != null else null

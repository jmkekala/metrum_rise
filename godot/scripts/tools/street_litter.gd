# SPDX-License-Identifier: GPL-3.0-or-later

## Leaves and grit along the kerbs, and leaves on the sidewalks and the yards' paving, near the player or what the city view looks at, for the street sweeper to take
## (`street_litter.gdshader`). Each street's pieces follow from its number alone, so they lie where
## they lay when the player comes back; the shader knows which of them have been swept. A stretch of a
## street or a square of yard is filled a frame as they come near, and let go of when far.
extends Node3D

const SHADER := preload("res://scripts/shaders/street_litter.gdshader")
const NEAR_M := 85.0
const FAR_M := 115.0
const LEAVES_A_METRE := 22.0
const STONES_A_METRE := 12.0
# On a sidewalk the leaves lie against its back, on a yard along the paving's edges and in drifts.
const SIDEWALK_LEAVES_A_METRE := 11.0
const KERB_M := 0.15
const KERB_UP_M := 0.12
const YARD_CELL_M := 6.0
const YARD_LEAVES_A_CELL := 240
const YARD_NEAR_M := 48.0
const YARD_FAR_M := 66.0
# A street is filled in stretches of about this length.
const STRETCH_M := 45.0
const BESIDE_M := 0.7
const MOVED_M := 8.0
# Reading the city's streets takes no more than this a frame.
const READ_US := 700
# An end of a street is a junction for so long.
const END_M := 6.0
const LIFT_M := 0.012
const LEAF_COLORS: Array[Color] = [Color(0.36, 0.20, 0.035), Color(0.42, 0.27, 0.05), Color(0.20, 0.10, 0.03),
	Color(0.13, 0.075, 0.035), Color(0.30, 0.09, 0.025), Color(0.23, 0.17, 0.06)]

## How much lies about, 0 to 1.
var amount := 0.6

var _city: Object
var _read := 0
# The roads as they were read (get_network_render_generation).
var _roads := -1
var _all_read := false
# Every street: its line's box on the ground.
var _boxes: Array[Rect2] = []
# By street and stretch.
var _shown: Dictionary[Vector2i, MultiMeshInstance3D] = {}
var _waiting: Array[Vector2i] = []
var _yards: Dictionary[Vector2i, MultiMeshInstance3D] = {}
var _yards_waiting: Array[Vector2i] = []
var _at := Vector3.INF
var _paint: ShaderMaterial
# By square metre: its leaves.
var _leaves: Dictionary[Vector2i, int] = {}
var _piece: ArrayMesh


func _init(simulation_node: Object) -> void:
	name = "StreetLitter"
	_city = simulation_node
	_paint = ShaderMaterial.new()
	_paint.shader = SHADER
	_piece = leaf()
	_piece.surface_set_material(0, _paint)


func follow(at: Vector3) -> void:
	if _city.has_method("get_network_render_generation"):
		var roads: int = _city.get_network_render_generation()
		if roads != _roads:
			clear()
			_roads = roads
	if not _all_read:
		_read_streets()
	if _at.distance_to(at) > MOVED_M:
		_at = at
		_choose()
	if not _waiting.is_empty():
		_fill(_waiting.pop_front())
	elif not _yards_waiting.is_empty():
		_fill_yard(_yards_waiting.pop_front())


## The leaves lying on the square metre at `at`.
func leaves_at(at: Vector2) -> int:
	return _leaves.get(Vector2i(at.floor()), 0)


# Removes pieces that lie far off, and their leaves from the count.
func _let_go(node: MultiMeshInstance3D) -> void:
	_count(node, -1)
	node.queue_free()


func _count(node: MultiMeshInstance3D, sign: int) -> void:
	for cell: Vector2i in node.get_meta(&"leaves"):
		var there: int = _leaves.get(cell, 0) + sign * int(node.get_meta(&"leaves")[cell])
		if there > 0:
			_leaves[cell] = there
		else:
			_leaves.erase(cell)


## Forgets the streets; they are read again on the next follow(), as after every change of a road.
func clear() -> void:
	for pieces: MultiMeshInstance3D in _shown.values() + _yards.values():
		if pieces != null:
			pieces.queue_free()
	_shown.clear()
	_yards.clear()
	_leaves.clear()
	_waiting.clear()
	_yards_waiting.clear()
	_boxes.clear()
	_read = 0
	_all_read = false
	_at = Vector3.INF


## The menu's pipeline prewarm templates (`RENDER-43`).
static func pipeline_prewarm_surfaces() -> Array:
	var paint := ShaderMaterial.new()
	paint.shader = SHADER
	var pieces := MultiMesh.new()
	pieces.transform_format = MultiMesh.TRANSFORM_3D
	pieces.use_colors = true
	pieces.use_custom_data = true
	pieces.mesh = leaf()
	pieces.instance_count = 1
	return [[pieces, paint]]


## One leaf of 1 m, curled, its stalk to the back; a stone is the same mesh made small and thick.
static func leaf() -> ArrayMesh:
	var rim: Array[Vector3] = [Vector3(0, 0.10, 0.62), Vector3(0.30, 0.16, 0.26), Vector3(0.42, 0.24, -0.02), Vector3(0.24, 0.12, -0.34), Vector3(0, 0.22, -0.62),
		Vector3(-0.24, 0.09, -0.34), Vector3(-0.42, 0.20, -0.02), Vector3(-0.30, 0.20, 0.26)]
	var tool := SurfaceTool.new()
	tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	for i in rim.size():
		var next := rim[(i + 1) % rim.size()]
		var flat := (next - Vector3.ZERO).cross(rim[i]).normalized()
		for corner: Vector3 in [Vector3.ZERO, rim[i], next]:
			tool.set_normal(flat if flat.y > 0.0 else -flat)
			tool.set_color(Color.WHITE)
			tool.add_vertex(corner)
	return tool.commit()


func _read_streets() -> void:
	var until := Time.get_ticks_usec() + READ_US
	while Time.get_ticks_usec() < until:
		var line: PackedVector3Array = _city.get_edge_geometry_3d(_read)
		if line.is_empty() and _city.get_edge_nodes(_read) == _city.get_edge_nodes(-1):
			_all_read = true
			_at = Vector3.INF
			return
		var box := Rect2()
		# A tunnel has no weather.
		if line.size() > 1 and _city.get_edge_class(_read) != 2:
			box = Rect2(line[0].x, line[0].z, 0.0, 0.0)
			for point in line:
				box = box.expand(Vector2(point.x, point.z))
		_boxes.append(box)
		_read += 1


func _choose() -> void:
	var here := Vector2(_at.x, _at.z)
	_waiting.clear()
	for part: Vector2i in _shown.keys():
		var node := _shown[part]
		if here.distance_to(Vector2(node.position.x, node.position.z)) > FAR_M + STRETCH_M * 0.5:
			_let_go(node)
			_shown.erase(part)
	for street in _boxes.size():
		if _boxes[street].size == Vector2.ZERO \
				or here.distance_to(here.clamp(_boxes[street].position, _boxes[street].end)) > NEAR_M:
			continue
		var line: PackedVector3Array = _city.get_edge_geometry_3d(street)
		var span := _length(line) - 2.0 * END_M
		var parts := _stretches(span)
		var middles := _middles(line, span, parts)
		for i in parts:
			var middle := middles[i]
			if not _shown.has(Vector2i(street, i)) and here.distance_to(Vector2(middle.x, middle.z)) < NEAR_M + STRETCH_M * 0.5:
				_waiting.append(Vector2i(street, i))
	_yards_waiting.clear()
	for cell: Vector2i in _yards.keys():
		if here.distance_to((Vector2(cell) + Vector2.ONE * 0.5) * YARD_CELL_M) > YARD_FAR_M:
			if _yards[cell] != null:
				_let_go(_yards[cell])
			_yards.erase(cell)
	var low := Vector2i(((here - Vector2.ONE * YARD_NEAR_M) / YARD_CELL_M).floor())
	var high := Vector2i(((here + Vector2.ONE * YARD_NEAR_M) / YARD_CELL_M).floor())
	for z in range(low.y, high.y + 1):
		for x in range(low.x, high.x + 1):
			var cell := Vector2i(x, z)
			if not _yards.has(cell) and here.distance_to((Vector2(cell) + Vector2.ONE * 0.5) * YARD_CELL_M) < YARD_NEAR_M:
				_yards_waiting.append(cell)
	_yards_waiting.sort_custom(func(a: Vector2i, b: Vector2i) -> bool:
		return a.distance_squared_to(low + (high - low) / 2) < b.distance_squared_to(low + (high - low) / 2))


# The leaves on the yards' paving in one square of the ground. A square without any is remembered too.
func _fill_yard(cell: Vector2i) -> void:
	_yards[cell] = null
	var dice := RandomNumberGenerator.new()
	dice.seed = hash(cell)
	var corner := Vector2(cell) * YARD_CELL_M
	var points := PackedVector2Array()
	for i in roundi(YARD_LEAVES_A_CELL * amount):
		points.append(corner + Vector2(dice.randf(), dice.randf()) * YARD_CELL_M)
	var lie: PackedVector2Array = _city.get_paved_lot(points, BESIDE_M)
	var kept: Array[Transform3D] = []
	var from := Vector3(corner.x, 0.0, corner.y)
	for i in lie.size():
		if not is_finite(lie[i].x):
			continue
		# In patches over the open yard, everywhere along its edges.
		var patch := 0.5 + 0.5 * sin(points[i].x * 0.31 + 2.0 * sin(points[i].y * 0.17)) * sin(points[i].y * 0.27 + 1.3)
		if dice.randf() > maxf(lie[i].y * 4.0, 0.06 + 0.8 * patch * patch * patch):
			continue
		if kept.is_empty():
			from.y = lie[i].x
		kept.append(_lying(dice, true, Vector3(points[i].x, lie[i].x, points[i].y) - from))
	if not kept.is_empty():
		_yards[cell] = _lay(kept, kept.size(), dice, from)


static func _length(line: PackedVector3Array) -> float:
	var long := 0.0
	for i in line.size() - 1:
		long += line[i].distance_to(line[i + 1])
	return long


static func _stretches(span: float) -> int:
	return maxi(ceili(span / STRETCH_M), 1) if span > 1.0 else 0


func _fill(part: Vector2i) -> void:
	var street := part.x
	var line: PackedVector3Array = _city.get_edge_geometry_3d(street)
	var whole := _length(line) - 2.0 * END_M
	var parts := _stretches(whole)
	if part.y >= parts:
		return
	var section: Dictionary = _city.get_edge_cross_section(street)
	var half := _carriageway(street, section) * 0.5
	if half <= 1.0:
		return
	var span := whole / parts
	# A country road is kilometres long: every piece is placed on its stretch alone.
	line = _cut(line, END_M + span * part.y, span)
	var dice := RandomNumberGenerator.new()
	dice.seed = hash(part)
	var leaves := int(span * LEAVES_A_METRE * amount * dice.randf_range(0.5, 1.4))
	var stones := int(span * STONES_A_METRE * amount)
	var lying: Array[Transform3D] = []
	var from := _on_line(line, span * 0.5, 0.0)
	var heaps := maxi(int(span / 9.0), 1)
	for i in leaves + stones:
		var is_leaf := i < leaves
		var along := dice.randf() * span
		# Leaves gather in drifts; sand does not.
		if is_leaf and dice.randf() < 0.6:
			var heap := dice.randi_range(0, heaps - 1)
			along = clampf((heap + 0.5 + 0.35 * sin(heap * 12.9 + street)) * span / heaps + dice.randfn(0.0, 0.8), 0.0, span)
		var side := 1.0 if dice.randf() < 0.5 else -1.0
		# Against the kerb, fewer and fewer towards the middle.
		var inward := minf(absf(dice.randfn(0.0, 0.42)) + 0.04, half) if dice.randf() < 0.86 else dice.randf() * half
		var spot := _on_line(line, along, side * (half - inward))
		lying.append(_lying(dice, is_leaf, spot - from))
	# The sidewalks' leaves, before the others: the stones come last.
	var walked: Array[Transform3D] = []
	for side: float in [-1.0, 1.0]:
		var wide: float = section.get("sidewalk_left_m" if side < 0.0 else "sidewalk_right_m", 0.0) - KERB_M
		if wide < 0.5:
			continue
		for i in int(span * SIDEWALK_LEAVES_A_METRE * amount * dice.randf_range(0.6, 1.3)):
			var back := minf(absf(dice.randfn(0.0, 0.3)) + 0.05, wide) if dice.randf() < 0.6 else dice.randf() * wide
			var spot := _on_line(line, dice.randf() * span, side * (half + KERB_M + wide - back))
			walked.append(_lying(dice, true, spot + Vector3.UP * KERB_UP_M - from))
	_shown[part] = _lay(walked + lying, walked.size() + leaves, dice, from)


# How a piece lies at `at`: a leaf nearly flat, a stone any way up.
static func _lying(dice: RandomNumberGenerator, is_leaf: bool, at: Vector3) -> Transform3D:
	var size := dice.randf_range(0.055, 0.115) if is_leaf else dice.randf_range(0.012, 0.03)
	var tilt := 0.35 if is_leaf else 3.0
	var basis := Basis.from_euler(Vector3(dice.randfn(0.0, tilt), dice.randf() * TAU, dice.randfn(0.0, tilt)))
	basis = basis * Basis.from_scale(Vector3(size, size * (1.0 if is_leaf else 2.4), size))
	return Transform3D(basis, at + Vector3.UP * (LIFT_M if is_leaf else size * 0.4))


# Draws the pieces round `from`, the first `leaves` of them leaves.
func _lay(lying: Array[Transform3D], leaves: int, dice: RandomNumberGenerator, from: Vector3) -> MultiMeshInstance3D:
	var pieces := MultiMesh.new()
	pieces.transform_format = MultiMesh.TRANSFORM_3D
	pieces.use_colors = true
	pieces.use_custom_data = true
	pieces.mesh = _piece
	pieces.instance_count = lying.size()
	var by_metre: Dictionary[Vector2i, int] = {}
	for i in lying.size():
		var is_leaf := i < leaves
		if is_leaf:
			var cell := Vector2i(Vector2(from.x + lying[i].origin.x, from.z + lying[i].origin.z).floor())
			by_metre[cell] = by_metre.get(cell, 0) + 1
		pieces.set_instance_transform(i, lying[i])
		var color: Color = LEAF_COLORS[dice.randi_range(0, LEAF_COLORS.size() - 1)] * dice.randf_range(0.7, 1.25) if is_leaf \
			else Color(0.30, 0.27, 0.24) * dice.randf_range(0.5, 1.4)
		pieces.set_instance_color(i, color)
		pieces.set_instance_custom_data(i, Color(dice.randf(), dice.randf(), dice.randf(), 1.0 if is_leaf else 0.0))
	var node := MultiMeshInstance3D.new()
	node.multimesh = pieces
	node.position = from
	node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	node.visibility_range_end = 130.0
	# The pieces leave the box while they fly.
	node.extra_cull_margin = 4.0
	add_child(node)
	node.set_meta(&"leaves", by_metre)
	_count(node, 1)
	return node


# The width between the kerbs.
func _carriageway(street: int, section: Dictionary) -> float:
	var width: float = _city.get_edge_width(street)
	if section.has("footpath_width_m"):
		return 0.0
	return width


# The middle of each stretch, in one walk down the line. O(points + parts).
static func _middles(line: PackedVector3Array, span: float, parts: int) -> PackedVector3Array:
	var middles := PackedVector3Array()
	var i := 0
	var gone := 0.0
	for part in parts:
		var along := END_M + span * (part + 0.5) / parts
		while i < line.size() - 2 and along - gone > line[i].distance_to(line[i + 1]):
			gone += line[i].distance_to(line[i + 1])
			i += 1
		middles.append(line[i] + (line[i + 1] - line[i]).normalized() * (along - gone))
	return middles


# The piece of `line` from `start` on, `span` long, its last segment whole. O(points).
static func _cut(line: PackedVector3Array, start: float, span: float) -> PackedVector3Array:
	var piece := PackedVector3Array()
	var gone := 0.0
	for i in line.size() - 1:
		var long := line[i].distance_to(line[i + 1])
		if piece.is_empty() and (start < gone + long or i == line.size() - 2):
			piece.append(line[i] + (line[i + 1] - line[i]).normalized() * (start - gone))
		gone += long
		if not piece.is_empty():
			piece.append(line[i + 1])
			if gone >= start + span:
				break
	return piece


static func _on_line(line: PackedVector3Array, along: float, aside: float) -> Vector3:
	for i in line.size() - 1:
		var step := line[i + 1] - line[i]
		var long := step.length()
		if along <= long or i == line.size() - 2:
			var flat := Vector3(-step.z, 0.0, step.x).normalized()
			return line[i] + step * (along / maxf(long, 0.001)) + flat * aside
		along -= long
	return line[0]

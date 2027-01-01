# SPDX-License-Identifier: GPL-3.0-or-later

## The garbage bins and bin sheds of the buildings round the camera (docs/vehicles.md "Garbage
## collection"). Which stand where comes from the simulation, a square of ground at a time; the near ones are
## drawn in full, the rest simpler, and none far off. Sacks lie before those that are overfull, and
## outside a shed. O(squares in reach) a frame, O(bins in reach) when the camera has moved on or a bin
## was taken.
##
## Rust methods called: get_garbage_bins(), push_garbage_bin(), right_empty_bins()
extends Node3D

const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")

## As the simulation numbers them (`BinKind`).
enum Kind { SMALL_GREEN, SMALL_BROWN, BIG_GREEN, SHED }

## By kind: near and further away.
const MODELS: Array[Array] = [
	[preload("res://assets/models/garbage/bin_240_green.glb"), preload("res://assets/models/garbage/bin_240_low.glb")],
	[preload("res://assets/models/garbage/bin_240_brown.glb"), preload("res://assets/models/garbage/bin_240_low.glb")],
	[preload("res://assets/models/garbage/bin_660_green.glb"), preload("res://assets/models/garbage/bin_660_low.glb")],
	[preload("res://assets/models/garbage/shed.glb"), preload("res://assets/models/garbage/shed_low.glb")],
]
const Facts := preload("res://scripts/tools/garbage_facts.gd")
# Indices match the scattered pieces in Rust. The last five are the distant sacks.
const PIECES: Array[PackedScene] = [
	preload("res://assets/models/garbage/sack_black.glb"),
	preload("res://assets/models/garbage/sack_black_b.glb"),
	preload("res://assets/models/garbage/sack_grey.glb"),
	preload("res://assets/models/garbage/bag_white.glb"),
	preload("res://assets/models/garbage/sack_torn.glb"),
	preload("res://assets/models/garbage/paper_ball.glb"),
	preload("res://assets/models/garbage/milk_carton.glb"),
	preload("res://assets/models/garbage/coffee_cup.glb"),
	preload("res://assets/models/garbage/bottle_brown.glb"),
	preload("res://assets/models/garbage/bottle_green.glb"),
	preload("res://assets/models/garbage/bottle_plastic.glb"),
	preload("res://assets/models/garbage/can.glb"),
	preload("res://assets/models/garbage/can_crushed.glb"),
	preload("res://assets/models/garbage/newspaper.glb"),
	preload("res://assets/models/garbage/pizza_box.glb"),
	preload("res://assets/models/garbage/pizza_box_open.glb"),
	preload("res://assets/models/garbage/sack_black_low.glb"),
	preload("res://assets/models/garbage/sack_black_b_low.glb"),
	preload("res://assets/models/garbage/sack_grey_low.glb"),
	preload("res://assets/models/garbage/bag_white_low.glb"),
	preload("res://assets/models/garbage/sack_torn_low.glb"),
]
const ROUGH := [0.36, 0.36, 0.5, 0.5, 0.36, 0.9, 0.6, 0.7, 0.16, 0.16, 0.16, 0.34, 0.34, 0.9, 0.85, 0.85]
const DOWN := 8
const FALL_S := 0.5
## The simple small bin is green; a brown one is painted over.
const BROWN := Color(0.155, 0.075, 0.035)
const SIDE_M := 64.0
## How far each tier is drawn.
const NEAR_M := 32.0
const FAR_M := 240.0
# The rows are sorted into the tiers anew after so far.
const MOVED_M := 5.0
const FLOATS := 6
## Sacks are drawn this near; a square there is asked for again after so long, one at a time.
const SACKS_M := 130.0
const AGAIN_MS := 3000
const AGAIN_APART_MS := 200
# Where the sacks lie in a bin's own frame, the third on top of the others: a small bin's, a big one's
# and a shed's, clear of its door.
const SACK_PLACES: Array[Array] = [
	[Vector3(0.24, 0.0, 0.70), Vector3(-0.33, 0.0, 0.74), Vector3(-0.03, 0.5, 0.70)],
	[Vector3(0.30, 0.0, 0.76), Vector3(-0.29, 0.0, 0.72), Vector3(0.02, 0.5, 0.72)],
	[Vector3(1.05, 0.0, 3.02), Vector3(1.64, 0.0, 3.06), Vector3(1.34, 0.5, 3.02)],
]
# A shed's own bins stand this near its middle.
const IN_SHED_M := 2.6
# The solid ones are kept in squares of this side, each in every square it reaches into.
const SOLID_M := 4.0
# From a kind's middle to its walls, by kind; the most of them and a car's or a walker's own half width.
const HALVES: Array[Vector2] = [Vector2(0.28, 0.34), Vector2(0.28, 0.34), Vector2(0.66, 0.37), Vector2(1.82, 2.62)]
const SOLID_REACH_M := 2.0

var simulation_node: Node

static var _materials: Dictionary[String, Material] = {}

# By square: the bins' rows, and the squares to be asked for again.
var _rows: Dictionary[Vector2i, PackedFloat32Array] = {}
var _stale: Dictionary[Vector2i, bool] = {}
# When each was last asked for.
var _asked: Dictionary[Vector2i, int] = {}
# The square last searched from, and when to search from it again.
var _searched := Vector2i.MAX
var _search_at := 0
var _taken: Dictionary[Vector3, bool] = {}
# By square of SOLID_M: where each stands, and yaw and kind.
var _solid: Dictionary[Vector2i, Dictionary] = {}
var _drawn: Array[MultiMeshInstance3D] = []
var _pieces: Array[MultiMeshInstance3D] = []
# The home position stays the key even when the bin moves.
var _ids: Dictionary[Vector3, Array] = {}
var _falls: Dictionary[Vector3, Vector4] = {}
var _litter: Dictionary[Vector3, PackedFloat32Array] = {}
var _moving: Dictionary[Vector3, Motion] = {}
var _pushed_square := Vector2i.MAX
var _right_at := 0


class Motion:
	var model: Node3D
	var lid: Node3D
	var start: Transform3D
	var end: Transform3D
	var elapsed := 0.0
	var big := false
	var sliding := false
	var yaw := 0.0

var _buildings: Node
var _generation := -1
var _at := Vector3.INF
var _is_due := false


func _init(simulation: Node) -> void:
	name = "GarbageBins"
	simulation_node = simulation


func _ready() -> void:
	if not simulation_node.has_method("get_garbage_bins"):
		set_process(false)
		return
	_buildings = get_tree().root.find_child("Buildings", true, false)
	for kind in Kind.values():
		for tier in 2:
			var drawn := _many(_merged(MODELS[kind][tier], kind == Kind.SMALL_BROWN and tier == 1))
			if tier == 1 and kind != Kind.SHED:
				drawn.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			_drawn.append(drawn)
	for kind in Kind.SHED:
		for tier in 2:
			_drawn.append(_many(_merged(MODELS[kind][tier], kind == Kind.SMALL_BROWN and tier == 1, kind)))
	for i in PIECES.size():
		var model := _piece(i)
		var part := model.find_children("*", "MeshInstance3D", true, false)[0] as MeshInstance3D
		var drawn := _many(part.mesh)
		drawn.material_override = part.get_surface_override_material(0)
		_pieces.append(drawn)
		model.free()


func _many(mesh: Mesh) -> MultiMeshInstance3D:
	var drawn := MultiMeshInstance3D.new()
	drawn.multimesh = MultiMesh.new()
	drawn.multimesh.transform_format = MultiMesh.TRANSFORM_3D
	drawn.multimesh.mesh = mesh
	add_child(drawn)
	return drawn


## Forgets the city.
func clear() -> void:
	_rows.clear()
	_stale.clear()
	_asked.clear()
	_taken.clear()
	_solid.clear()
	_ids.clear()
	_falls.clear()
	_litter.clear()
	for motion in _moving.values():
		motion.model.queue_free()
	_moving.clear()
	_pushed_square = Vector2i.MAX
	_search_at = 0
	_is_due = true


## Leaves the bin or shed that stands at `at` undrawn, or draws it again.
func take(at: Vector3, is_taken := true) -> void:
	if is_taken:
		_taken[at] = true
	else:
		_taken.erase(at)
	_is_due = true


## The sacks beside the bin at `at` are gone; the simulation tells of new ones.
func clear_sacks(at: Vector3) -> void:
	if not _ids.has(at):
		return
	var id := _ids[at]
	var rows := _rows[id[2]]
	var i: int = id[3]
	_solid_row(rows, i, false)
	_falls.erase(at)
	_litter.erase(at)
	rows[i + 5] = 0.0
	_solid_row(rows, i, true)
	_rows[id[2]] = rows
	_is_due = true


## What stands about `at`: yaw and kind by place, without the ones moved about. O(1).
func solid_at(at: Vector2) -> Dictionary:
	return _solid.get(Vector2i((at / SOLID_M).floor()), {})


## Whether the one at `at` is moved about, so nothing stands there.
func is_taken(at: Vector3) -> bool:
	return _taken.has(at)


# The rows of one square of ground come or go among the solid ones.
func _set_solid(rows: PackedFloat32Array, stands: bool) -> void:
	for i in range(0, rows.size(), FLOATS):
		_solid_row(rows, i, stands)


func _solid_row(rows: PackedFloat32Array, i: int, stands: bool) -> void:
	var home := Vector3(rows[i], rows[i + 1], rows[i + 2])
	var fall: Vector4 = _falls.get(home, Vector4.INF)
	var place := Vector3(fall.x, fall.y, fall.z) if fall.is_finite() else home
	var room := halves(int(rows[i + 4]), fall.is_finite()).length() + SOLID_REACH_M
	var low := Vector2i(((Vector2(place.x, place.z) - Vector2.ONE * room) / SOLID_M).floor())
	var high := Vector2i(((Vector2(place.x, place.z) + Vector2.ONE * room) / SOLID_M).floor())
	for x in range(low.x, high.x + 1):
		for y in range(low.y, high.y + 1):
			if stands:
				_solid.get_or_add(Vector2i(x, y), {})[home] = Vector2(rows[i + 3], rows[i + 4])
			elif _solid.has(Vector2i(x, y)):
				_solid[Vector2i(x, y)].erase(home)
				if _solid[Vector2i(x, y)].is_empty():
					_solid.erase(Vector2i(x, y))


## A model of its own, for one that is moved about; its lid or door is the second child.
static func make(kind: Kind) -> Node3D:
	return _lit((MODELS[kind][0] as PackedScene).instantiate())


static func halves(kind: int, down: bool) -> Vector2:
	if down:
		return Vector2(0.69, 0.59) if kind == Kind.BIG_GREEN else Vector2(0.30, 0.54)
	return HALVES[kind]


static func _piece(i: int) -> Node3D:
	var model: Node3D = PIECES[i].instantiate()
	var part := model.find_children("*", "MeshInstance3D", true, false)[0] as MeshInstance3D
	var index := i % ROUGH.size()
	var source := StandardMaterial3D.new()
	source.vertex_color_use_as_albedo = true
	source.roughness = ROUGH[index]
	if index < 5:
		source.cull_mode = BaseMaterial3D.CULL_DISABLED
	part.set_surface_override_material(0, WindowMaterials.create(source))
	return model


static func make_sack(key: int, place: int, big: bool) -> Node3D:
	return _piece(_sack_kind(key, place, 0) if big else 3)


static func _sack_kind(key: int, place: int, k: int) -> int:
	if k == 2:
		return 3
	return [0, 1, 0, 1, 2, 0, 1, 2][hash(Vector3i(key, key >> 32, place * 3 + k)) & 7]


static func lying(fall: Vector4, big: bool) -> Transform3D:
	var basis_of := Basis(Vector3.UP, fall.w) * Basis(Vector3.RIGHT, PI / 2)
	var centre := Vector3(fall.x, fall.y + (0.41 if big else 0.38), fall.z)
	return Transform3D(basis_of, centre - basis_of.y * (0.59 if big else 0.54))


static func lid_pose(big: bool, share: float) -> Transform3D:
	var hinge := Facts.BIG_HINGE if big else Facts.SMALL_HINGE
	var turn := Basis(Vector3.RIGHT, -1.35 * share)
	return Transform3D(turn, hinge - turn * hinge)


func push(home: Vector3, velocity: Vector2) -> bool:
	if not _ids.has(home) or is_taken(home) or _moving.has(home):
		return false
	var id := _ids[home]
	var fall: Variant = simulation_node.push_garbage_bin(id[0], id[1], velocity)
	if not fall is Vector4:
		return false
	var rows := _rows[id[2]]
	var i: int = id[3]
	var kind := int(rows[i + 4])
	var motion := Motion.new()
	motion.big = kind == Kind.BIG_GREEN
	motion.model = make(kind)
	motion.lid = motion.model.find_child("*_lid*", true, false)
	motion.sliding = _falls.has(home)
	motion.start = lying(_falls[home], motion.big) if motion.sliding else Transform3D(Basis(Vector3.UP, rows[i + 3]), home)
	motion.end = lying(fall, motion.big)
	motion.yaw = fall.w
	motion.model.transform = motion.start
	add_child(motion.model)
	_moving[home] = motion
	_solid_row(rows, i, false)
	_falls[home] = fall
	_solid_row(rows, i, true)
	_stale[id[2]] = true
	_pushed_square = id[2]
	_is_due = true
	return true


func _advance_falls(delta: float) -> void:
	if _moving.is_empty():
		return
	for home: Vector3 in _moving.keys():
		var m := _moving[home]
		m.elapsed += delta
		var t := smoothstep(0.0, FALL_S, m.elapsed)
		var pose := m.start.interpolate_with(m.end, t)
		if not m.sliding:
			# The bottom edge stays on the ground through the quarter turn.
			var yaw := lerp_angle(m.start.basis.get_euler().y, m.yaw, t)
			pose.basis = Basis(Vector3.UP, yaw) * Basis(Vector3.RIGHT, t * PI / 2)
			pose.origin.y += (0.41 if m.big else 0.38) * (sin(t * PI / 2) - t)
		m.model.transform = pose
		m.lid.transform = lid_pose(m.big, 1.0 if m.sliding else t)
		m.model.visible = home.distance_to(_at) < FAR_M and not is_taken(home)
		if t >= 1.0:
			m.model.queue_free()
			_moving.erase(home)
			_is_due = true


static func _lit(model: Node3D) -> Node3D:
	for part: MeshInstance3D in model.find_children("*", "MeshInstance3D", true, false):
		for i in part.mesh.get_surface_count():
			part.set_surface_override_material(i, _material(part.mesh.surface_get_material(i)))
	return model


func _process(delta: float) -> void:
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return
	var at := camera.global_position
	var generation: int = _buildings.site_rows_generation if _buildings != null else 0
	if generation != _generation:
		_generation = generation
		_make_all_stale()
	_advance_falls(delta)
	if Time.get_ticks_msec() >= _right_at:
		_right_at = Time.get_ticks_msec() + 1000
		if simulation_node.right_empty_bins(at):
			_make_all_stale()
	_ask_near(Vector2(at.x, at.z))
	if _is_due or at.distance_to(_at) > MOVED_M:
		_at = at
		_is_due = false
		_draw_round(at)


func _make_all_stale() -> void:
	for square in _rows:
		_stale[square] = true
	_search_at = 0


# Asks for the nearest square in reach that is missing or stale, and forgets those left behind.
func _ask_near(at: Vector2) -> void:
	var home := Vector2i((at / SIDE_M).floor())
	var now := Time.get_ticks_msec()
	if home != _searched:
		_searched = home
		_search_at = 0
	if now < _search_at and _pushed_square == Vector2i.MAX:
		return
	var reach := ceili(FAR_M / SIDE_M)
	var best := Vector2i.MAX
	var least := FAR_M + SIDE_M
	var oldest := Vector2i.MAX
	var since := now - AGAIN_MS
	for x in range(home.x - reach, home.x + reach + 1):
		for y in range(home.y - reach, home.y + reach + 1):
			var square := Vector2i(x, y)
			var far := at.distance_to((Vector2(square) + Vector2(0.5, 0.5)) * SIDE_M)
			if _rows.has(square) and not _stale.has(square):
				if far < SACKS_M and _asked[square] < since:
					since = _asked[square]
					oldest = square
				continue
			if far < least:
				least = far
				best = square
	if _pushed_square != Vector2i.MAX:
		best = _pushed_square
	if best == Vector2i.MAX:
		# All are here: one is asked for again, and then none for a while.
		_search_at = now + AGAIN_APART_MS
		best = oldest
	if best == Vector2i.MAX:
		return
	var answer: Variant = simulation_node.get_garbage_bins(Vector2(best) * SIDE_M, SIDE_M)
	if answer is bool:
		return
	_pushed_square = Vector2i.MAX
	_asked[best] = now
	if answer["whole"]:
		_stale.erase(best)
	else:
		_stale[best] = true
	_replace(best, answer)
	if _rows.size() > 4 * (2 * reach + 1) * (2 * reach + 1):
		for square: Vector2i in _rows.keys():
			if maxi(absi(square.x - home.x), absi(square.y - home.y)) > reach:
				_drop(square)
				_rows.erase(square)
				_stale.erase(square)
				_asked.erase(square)


func _drop(square: Vector2i) -> void:
	var rows := _rows[square]
	_set_solid(rows, false)
	for i in range(0, rows.size(), FLOATS):
		var home := Vector3(rows[i], rows[i + 1], rows[i + 2])
		_ids.erase(home)
		_falls.erase(home)
		_litter.erase(home)


func _replace(square: Vector2i, answer: Dictionary) -> void:
	var rows: PackedFloat32Array = answer["bins"]
	var ids: PackedInt64Array = answer["ids"]
	if _rows.get(square) == rows:
		var same := true
		for i in range(0, rows.size(), FLOATS):
			var home := Vector3(rows[i], rows[i + 1], rows[i + 2])
			if (_falls.get(home) != answer["falls"].get(home)
					or _litter.get(home) != answer["litter"].get(home)
					or _ids[home][0] != ids[i / 3] or _ids[home][1] != ids[i / 3 + 1]):
				same = false
				break
		if same:
			return
	if _rows.has(square):
		_drop(square)
	_rows[square] = rows
	for i in range(0, rows.size(), FLOATS):
		var home := Vector3(rows[i], rows[i + 1], rows[i + 2])
		_ids[home] = [ids[i / 3], ids[i / 3 + 1], square, i]
		if answer["falls"].has(home):
			_falls[home] = answer["falls"][home]
		if answer["litter"].has(home):
			_litter[home] = answer["litter"][home]
	_set_solid(rows, true)
	_is_due = true


func _draw_round(at: Vector3) -> void:
	var poses: Array[PackedFloat32Array] = []
	for drawn in _drawn:
		poses.append(PackedFloat32Array())
	var pieces: Array[PackedFloat32Array] = []
	for drawn in _pieces:
		pieces.append(PackedFloat32Array())
	for rows: PackedFloat32Array in _rows.values():
		# A shed comes before its bins; their sacks lie outside it together.
		var shed := Transform3D.IDENTITY
		var in_shed := -1
		for i in range(0, rows.size(), FLOATS):
			var place := Vector3(rows[i], rows[i + 1], rows[i + 2])
			var far := place.distance_to(at)
			if far > FAR_M:
				continue
			var kind := int(rows[i + 4])
			var pose := Transform3D(Basis(Vector3.UP, rows[i + 3]), place)
			if kind == Kind.SHED:
				shed = pose
				in_shed = 0
			elif in_shed >= 0 and place.distance_to(shed.origin) > IN_SHED_M:
				in_shed = -1
			var low := far > NEAR_M
			if far < SACKS_M and not _taken.has(place) and _litter.has(place):
				var trash := _litter[place]
				for j in range(0, trash.size(), 5):
					var index := int(trash[j + 4])
					if low and index < 5:
						index += ROUGH.size()
					_append(pieces[index], Transform3D(Basis(Vector3.UP, trash[j + 3]), Vector3(trash[j], trash[j + 1], trash[j + 2])))
			if far < SACKS_M and rows[i + 5] > 0.0:
				var id := _ids[place]
				if in_shed >= 0:
					for k in range(in_shed, mini(in_shed + int(rows[i + 5]), 3)):
						_add_sack(pieces, shed, SACK_PLACES[2][k], k, id, low)
					in_shed = mini(in_shed + int(rows[i + 5]), 3)
				elif not _taken.has(place):
					if _falls.has(place):
						pose.origin += pose.basis.x * 0.17
					for k in int(rows[i + 5]):
						_add_sack(pieces, pose, SACK_PLACES[1 if kind == Kind.BIG_GREEN else 0][k], k, id, low)
			if _taken.has(place) or _moving.has(place):
				continue
			var slot := kind * 2 + (1 if far > NEAR_M else 0)
			if _falls.has(place):
				_append(poses[DOWN + slot], lying(_falls[place], kind == Kind.BIG_GREEN))
				continue
			var c := cos(rows[i + 3])
			var s := sin(rows[i + 3])
			poses[slot].append_array([c, 0.0, s, place.x, 0.0, 1.0, 0.0, place.y, -s, 0.0, c, place.z])
	for i in _drawn.size():
		_fill(_drawn[i], poses[i])
	for i in _pieces.size():
		_fill(_pieces[i], pieces[i])


func _fill(drawn: MultiMeshInstance3D, poses: PackedFloat32Array) -> void:
	drawn.visible = not poses.is_empty()
	drawn.multimesh.instance_count = poses.size() / 12
	if drawn.visible:
		drawn.multimesh.buffer = poses


static func _append(poses: PackedFloat32Array, pose: Transform3D) -> void:
	var b := pose.basis
	var p := pose.origin
	poses.append_array([b.x.x, b.y.x, b.z.x, p.x, b.x.y, b.y.y, b.z.y, p.y, b.x.z, b.y.z, b.z.z, p.z])


static func _add_sack(pieces: Array[PackedFloat32Array], of: Transform3D, at: Vector3, k: int, id: Array, low: bool) -> void:
	var index := _sack_kind(id[0], id[1], k)
	var poses := pieces[index + (ROUGH.size() if low else 0)]
	var place := of * at
	var turn := fposmod(place.x * 7.3 + place.z * 5.1 + k * 2.4, TAU)
	var c := cos(turn)
	var s := sin(turn)
	poses.append_array([c, 0.0, s, place.x, 0.0, 1.0, 0.0, place.y, -s, 0.0, c, place.z])


# The model's parts as one mesh, a surface for each material.
static func _merged(scene: PackedScene, is_brown := false, down := -1) -> ArrayMesh:
	var model: Node3D = scene.instantiate()
	var tools: Dictionary[Material, SurfaceTool] = {}
	for part: MeshInstance3D in model.find_children("*", "MeshInstance3D", true, false):
		for i in part.mesh.get_surface_count():
			var source := part.mesh.surface_get_material(i)
			var material := _material(source, is_brown)
			if not tools.has(material):
				tools[material] = SurfaceTool.new()
			var pose := part.transform
			if down >= 0 and "_lid" in part.name:
				pose = lid_pose(down == Kind.BIG_GREEN, 1.0) * pose
			tools[material].append_from(part.mesh, i, pose)
	model.free()
	var mesh := ArrayMesh.new()
	for material in tools:
		tools[material].commit(mesh)
		mesh.surface_set_material(mesh.get_surface_count() - 1, material)
	return mesh


# The models share their materials by name.
static func _material(source: Material, is_brown := false) -> Material:
	var key := source.resource_name
	is_brown = is_brown and key == "bin_green"
	if is_brown:
		key = "bin_brown_low"
	if not _materials.has(key):
		var from := source as BaseMaterial3D
		if is_brown:
			from = from.duplicate()
			from.albedo_color = BROWN.linear_to_srgb()
		_materials[key] = WindowMaterials.create(from)
	return _materials[key]

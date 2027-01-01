# SPDX-License-Identifier: GPL-3.0-or-later

## The garbage bins and bin sheds of the buildings round the camera (docs/vehicles.md "Garbage
## collection"). Which stand where comes from the simulation, a square of ground at a time; the near ones are
## drawn in full, the rest simpler, and none far off. Sacks lie before those that are overfull, and
## outside a shed. GarbageView keeps them, says which square to ask for and lays out the draws
## (RENDER-162); this script holds the models and moves a bin that falls. O(1) a frame, O(bins in reach)
## when the camera has moved on or a bin was taken.
##
## Rust methods called: GarbageView, get_garbage_bins(), get_garbage_stamps(), push_garbage_bin(),
## right_empty_bins()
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
# The first of the draws of GarbageView.lay that hold the bins lying down.
const DOWN := 8
const FALL_S := 0.5
## The simple small bin is green; a brown one is painted over.
const BROWN := Color(0.155, 0.075, 0.035)
## How far the bins are drawn.
const FAR_M := 240.0

var simulation_node: Node

static var _materials: Dictionary[String, Material] = {}

var _view := GarbageView.new()
var _drawn: Array[MultiMeshInstance3D] = []
# Falling ones, by where they stood.
var _moving: Dictionary[Vector3, Motion] = {}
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
		_drawn.append(drawn)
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
	_view.clear()
	for motion in _moving.values():
		motion.model.queue_free()
	_moving.clear()


## Leaves the bin or shed that stands at `at` undrawn and out of the way, or draws it again.
func take(at: Vector3, is_taken := true) -> void:
	_view.take(at, is_taken)


## The bin at `at` stands upright without the sacks beside it; the simulation tells of new ones.
func clear_sacks(at: Vector3) -> void:
	_view.clear_sacks(at)


## What stands about `at`: yaw and kind by place, without the ones moved about. O(1).
func solid_at(at: Vector2) -> Dictionary:
	return _view.solid_at(at)


## Where the one of `home` lies (GarbageView.fall_of), or infinite.
func fall_of(home: Vector3) -> Vector4:
	return _view.fall_of(home)


## Whether the one of `home` is known to lie elsewhere than at `fall` (infinite: to stand).
func has_moved(home: Vector3, fall: Vector4) -> bool:
	return _view.has_moved(home, fall)


## Whether the one of `home` is on its way down.
func is_falling(home: Vector3) -> bool:
	return _moving.has(home)


## A model of its own, for one that is moved about; its lid or door is the second child.
static func make(kind: Kind) -> Node3D:
	return _lit((MODELS[kind][0] as PackedScene).instantiate())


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
	return _piece(GarbageView.first_sack(key, place, big))


static func lid_pose(big: bool, share: float) -> Transform3D:
	var hinge := Facts.BIG_HINGE if big else Facts.SMALL_HINGE
	var turn := Basis(Vector3.RIGHT, -1.35 * share)
	return Transform3D(turn, hinge - turn * hinge)


func push(home: Vector3, velocity: Vector2) -> bool:
	var bin: Dictionary = _view.loose(home)
	if bin.is_empty():
		return false
	var fall: Variant = simulation_node.push_garbage_bin(bin["key"], bin["place"], velocity)
	if not fall is Vector4:
		return false
	var motion := Motion.new()
	motion.big = bin["kind"] == Kind.BIG_GREEN
	motion.model = make(bin["kind"])
	motion.lid = motion.model.find_child("*_lid*", true, false)
	var lay := _view.fall_of(home)
	motion.sliding = lay.is_finite()
	motion.start = GarbageView.lying(lay, motion.big) if motion.sliding \
		else Transform3D(Basis(Vector3.UP, bin["yaw"]), home)
	motion.end = GarbageView.lying(fall, motion.big)
	motion.yaw = fall.w
	motion.model.transform = motion.start
	add_child(motion.model)
	_moving[home] = motion
	_view.pushed(home, fall)
	return true


func _advance_falls(delta: float, eye: Vector3) -> void:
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
		m.model.visible = home.distance_to(eye) < FAR_M and not _view.is_taken(home)
		if t >= 1.0:
			m.model.queue_free()
			_moving.erase(home)
			_view.landed(home)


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
	var flat := Vector2(at.x, at.z)
	var now := Time.get_ticks_msec()
	_follow_buildings(flat)
	_advance_falls(delta, at)
	if now >= _right_at:
		_right_at = now + 1000
		if simulation_node.right_empty_bins(at):
			_view.refresh()
	for square: Vector2i in _view.next(flat, now):
		var answer: Variant = simulation_node.get_garbage_bins(Vector2(square) * GarbageView.SIDE_M, GarbageView.SIDE_M)
		if not answer is bool:
			_view.put(square, answer, now)
	_draw(at)


# After a building changed, only the squares that hold one that did are asked for again.
func _follow_buildings(at: Vector2) -> void:
	var generation: int = _buildings.site_rows_generation if _buildings != null else _generation
	if generation == _generation:
		return
	var first := _view.first_square(at)
	var stamps: Variant = simulation_node.get_garbage_stamps(Vector2(first) * GarbageView.SIDE_M,
		GarbageView.SIDE_M, GarbageView.ACROSS)
	if not stamps is bool:
		_generation = generation
		_view.compare(first, stamps)


# Fills the draws anew when the camera has moved on or a bin changed.
func _draw(eye: Vector3) -> void:
	var buffers: Array[PackedFloat32Array] = _view.lay(eye)
	for i in buffers.size():
		var many := _drawn[i].multimesh
		_drawn[i].visible = not buffers[i].is_empty()
		many.instance_count = buffers[i].size() / 12
		if _drawn[i].visible:
			many.buffer = buffers[i]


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

# SPDX-License-Identifier: GPL-3.0-or-later


## The car wash at work: a car driven into its bay is stopped, the gantry runs over it to the tail and
## back, and it is clean. The building draws the machine standing; while it works this draws its pieces
## in their place. Only the driven car is washed.
extends Node3D

const Facts := preload("res://scripts/tools/car_wash_facts.gd")
const Obstacles := preload("res://scripts/tools/drive_obstacles.gd")
const VehicleResources := preload("res://scripts/renderers/vehicle_resources.gd")
const Template := preload("res://scripts/renderers/pipeline_template.gd")
const HIDDEN := preload("res://scripts/shaders/wash_hidden.gdshader")
const SPRAY := preload("res://scripts/shaders/wash_spray.gdshader")
## How often the nearest one is looked up, and how near it must be.
const LOOK_S := 0.5
const NEAR_M := 60.0
## The brushes' way out and back, and the time they take to start.
const OUT_S := 1.5
const BACK_S := 1.1
const START_S := 0.35
const TURNS := 11.0
## The bay catches a car this far before the mark, no faster than this, and as straight as this.
const CATCH_M := 0.9
const CATCH_MPS := 6.0
const STRAIGHT := 0.94
## One that stands in the bay this long unwashed is told why.
const STANDS_S := 0.8
const STANDS_MPS := 0.3
## What fits between the gantry's legs: length, width, height.
const FITS_M := Vector3(6.1, 2.6, 2.7)
const DROPS := 1500

var working := false
## 0 to 1 while the brushes turn, for their sound.
var turning := 0.0
var _obstacles: Obstacles
var _task := -1
var _load: Array = []
var _nothing := Template.bare(HIDDEN)
var _bay := Transform3D()
var _found := false
var _wait := 0.0
var _time := 0.0
var _size := Vector3.ZERO
var _nose := 0.0
# Set once a car is done or refused, until it has left the bay.
var _served := false
var _stood_s := 0.0
var _pieces: Node3D
var _nodes: Dictionary[String, Node3D] = {}
var _hidden: Array[Material] = []
var _hidden_mesh: Mesh
var _spray: MeshInstance3D
var _wet := ShaderMaterial.new()


func _init(obstacles: Obstacles) -> void:
	_obstacles = obstacles


static func pipeline_prewarm_surfaces() -> Array:
	var drops := Mesh.ARRAY_FORMAT_TEX_UV | Mesh.ARRAY_FORMAT_TEX_UV2 | Mesh.ARRAY_FORMAT_COLOR
	var machine := Mesh.ARRAY_FORMAT_NORMAL | Mesh.ARRAY_FORMAT_TEX_UV
	return [[Template.format_mesh(drops), Template.bare(SPRAY)],
		[Template.format_mesh(machine), Template.bare(HIDDEN)]]


func _make_spray() -> void:
	_wet.shader = SPRAY
	_spray = MeshInstance3D.new()
	_spray.mesh = _drops()
	_spray.material_override = _wet
	_spray.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_spray.custom_aabb = AABB(Vector3(-3, 0, -3), Vector3(6, 4, 6))
	_spray.visible = false
	add_child(_spray)


## One frame with the car's `size` (length, width, height) at `car`, dirty by `dirt`. Returns a line for
## the player who gets no wash there.
func advance(delta: float, car: Transform3D, size: Vector3, speed: float, dirt: float) -> String:
	if working:
		_run(delta)
		return ""
	_wait -= delta
	if _wait <= 0.0:
		_wait = LOOK_S
		_find(car.origin)
	if not _found:
		return ""
	var at := _bay.affine_inverse() * car
	var nose := at.origin.z - size.x * 0.5
	var inside := absf(at.origin.x - Facts.BAY_MIDDLE.x) < 1.2 and nose < Facts.DOOR_TOP.z and nose > -14.0 \
		and absf(at.origin.y - Facts.BAY_MIDDLE.y) < 2.0
	if not inside:
		_served = false
		_stood_s = 0.0
		return ""
	if _served:
		return ""
	_stood_s = _stood_s + delta if absf(speed) < STANDS_MPS else 0.0
	if at.basis.z.z < STRAIGHT or nose > Facts.NOSE_STOP.z + CATCH_M or speed < 0.0 or speed > CATCH_MPS:
		if _stood_s < STANDS_S:
			return ""
		_served = at.basis.z.z < 0.0
		_stood_s = -4.0
		return "Drive in nose first to be washed" if at.basis.z.z < 0.0 \
			else "Straighten up to be washed" if at.basis.z.z < STRAIGHT else "Drive further in to be washed"
	_served = true
	if size.x > FITS_M.x or size.y > FITS_M.y or size.z > FITS_M.z:
		return "Too big for this car wash"
	if dirt < 0.02:
		return "The vehicle is clean already"
	_size = size
	_nose = nose
	_start()
	return ""


## The car's own Z, from its middle, up to which it is washed.
func washed_to() -> float:
	return -INF if not working else (INF if _time > START_S + OUT_S else _gantry() - _nose - _size.x * 0.5)


## Where the camera watches from and looks at.
func view() -> Array[Vector3]:
	return [_bay * Vector3(Facts.BAY_MIDDLE.x + 1.35, 2.75, Facts.DOOR_TOP.z + 2.3),
		_bay * Vector3(Facts.BAY_MIDDLE.x - 0.35, 1.25, Facts.BAY_MIDDLE.z)]


func stop() -> void:
	if working:
		_finish()
	_found = false
	_wait = 0.0
	_served = false


func _find(near: Vector3) -> void:
	_found = false
	var best := NEAR_M
	for pose: Transform3D in _obstacles.poses_of(Facts.ASSET_ID, Facts.MACHINE_PART, Vector2(near.x, near.z)):
		var away := (pose * Facts.BAY_MIDDLE).distance_to(near)
		if away < best:
			best = away
			_bay = pose
			_found = true
	if _found and _pieces == null and _task < 0:
		PerfDebug.step(&"wash.request")
		var path := _obstacles.part_file(Facts.ASSET_ID, Facts.MACHINE_PART)
		_task = WorkerThreadPool.add_task(_read.bind(path, _load))
		if _spray == null:
			_make_spray()
		get_tree().process_frame.connect(_prepare, CONNECT_ONE_SHOT)


static func _read(path: String, result: Array) -> void:
	result.append(VehicleResources.read_geometry(path))


func _prepare() -> void:
	if _task < 0:
		return
	if WorkerThreadPool.is_task_completed(_task):
		_build()
	else:
		get_tree().process_frame.connect(_prepare, CONNECT_ONE_SHOT)


func forget_city() -> void:
	stop()
	if _pieces != null:
		_pieces.free()
		_pieces = null
		_nodes.clear()
	_hidden_mesh = null
	_discard_load()


func _exit_tree() -> void:
	stop()
	_discard_load()


func _discard_load() -> void:
	if get_tree().process_frame.is_connected(_prepare):
		get_tree().process_frame.disconnect(_prepare)
	if _task >= 0:
		WorkerThreadPool.wait_for_task_completion(_task)
		_task = -1
		_load.clear()


func _start() -> void:
	if not _build():
		return
	PerfDebug.step(&"wash.start")
	working = true
	_time = 0.0
	global_transform = _bay
	_hide_standing()
	_pieces.visible = true
	_spray.visible = true
	_run(0.0)


func _finish() -> void:
	working = false
	turning = 0.0
	_pieces.visible = false
	_spray.visible = false
	for i in _hidden.size():
		_hidden_mesh.surface_set_material(i, _hidden[i])
	_hidden.clear()


# Every wash near the camera shares the mesh; the others stand far off.
func _hide_standing() -> void:
	_hidden_mesh = _obstacles.source_mesh(Facts.ASSET_ID, Facts.MACHINE_PART)
	for i in _hidden_mesh.get_surface_count():
		_hidden.append(_hidden_mesh.surface_get_material(i))
		_hidden_mesh.surface_set_material(i, _nothing)


func _build() -> bool:
	if _pieces != null:
		return true
	if _task < 0:
		return false
	PerfDebug.step(&"wash.join")
	WorkerThreadPool.wait_for_task_completion(_task)
	_task = -1
	var geometry: VehicleResources.Geometry = _load.pop_back()
	PerfDebug.step(&"wash.machine")
	_pieces = geometry.scene() if geometry != null else null
	if _pieces == null:
		push_warning("The car wash has no machine to run")
		return false
	_pieces.visible = false
	# Match BuildingMeshes' depth-first bake. The building already owns the four maps.
	var originals := _obstacles.source_materials(_obstacles.source_mesh(Facts.ASSET_ID, Facts.MACHINE_PART))
	var surface := 0
	for part: MeshInstance3D in _pieces.find_children("*", "MeshInstance3D", true, false):
		for i in part.mesh.get_surface_count():
			if surface < originals.size():
				part.set_surface_override_material(i, originals[surface])
			surface += 1
	add_child(_pieces)
	for name: String in [Facts.GANTRY, Facts.BRUSH_LEFT, Facts.BRUSH_RIGHT, Facts.BRUSH_TOP]:
		_nodes[name] = _pieces.find_child(name, true, false) as Node3D
		if _nodes[name] == null:
			push_warning("The car wash's machine has no " + name)
			_nodes.clear()
			_pieces.free()
			_pieces = null
			return false
	return true


# The gantry's place along the bay now.
func _gantry() -> float:
	var t := _time - START_S
	if t <= OUT_S:
		return lerpf(Facts.GANTRY_PARKED_Z_M, Facts.GANTRY_FRONT_Z_M, smoothstep(0.0, 1.0, maxf(t, 0.0) / OUT_S))
	return lerpf(Facts.GANTRY_FRONT_Z_M, Facts.GANTRY_PARKED_Z_M, smoothstep(0.0, 1.0, (t - OUT_S) / BACK_S))


func _run(delta: float) -> void:
	_time += delta
	if _time >= START_S + OUT_S + BACK_S:
		_finish()
		return
	var left := START_S + OUT_S + BACK_S - _time
	turning = smoothstep(0.0, START_S, _time) * smoothstep(0.0, 0.3, left)
	var z := _gantry()
	_nodes[Facts.GANTRY].position.z = z
	# Beside the car the uprights lie on its flanks; before the nose and behind the tail they close.
	var side_z := z + Facts.SIDE_Z_M
	var beyond := maxf(_nose - side_z, side_z - _nose - _size.x)
	var flank := minf(_size.y * 0.5 + Facts.SIDE_RADIUS_M * 0.8, Facts.SIDE_OPEN_M)
	var across := lerpf(flank, Facts.SIDE_CLOSED_M, smoothstep(Facts.SIDE_RADIUS_M * 0.8, Facts.SIDE_RADIUS_M + 0.5, beyond))
	across = lerpf(Facts.SIDE_OPEN_M, across, turning)
	var spin := _time * TURNS
	for side: String in [Facts.BRUSH_LEFT, Facts.BRUSH_RIGHT]:
		var node := _nodes[side]
		var sign_x := -1.0 if side == Facts.BRUSH_LEFT else 1.0
		node.position.x = sign_x * across
		node.rotation.y = sign_x * spin
	var top := _nodes[Facts.BRUSH_TOP]
	top.position.y = lerpf(Facts.TOP_PARKED_Y_M, _over(z + Facts.TOP_Z_M), turning)
	top.rotation.x = -spin
	_wet.set_shader_parameter("clock", _time)
	_wet.set_shader_parameter("water", turning)
	_spray.position = Vector3(Facts.GANTRY_X_M, 0.0, z)


# The height the brush across rolls at over `z`: the car's outline, bonnet lower than roof.
func _over(z: float) -> float:
	var share := (z - _nose) / _size.x
	var tall := _size.z > 1.9
	var bonnet := _size.z if tall and share > 0.16 else minf(_size.z * 0.62, 1.15)
	var height := lerpf(bonnet, _size.z, smoothstep(0.2, 0.42, share))
	if share < 0.0 or share > 1.0:
		height = lerpf(height, 0.5, smoothstep(0.0, 0.12, maxf(-share, share - 1.0)))
	return clampf(height + Facts.TOP_RADIUS_M * 0.85, Facts.TOP_LOWEST_Y_M, Facts.TOP_PARKED_Y_M)


# Quads that the shader throws from the nozzles.
static func _drops() -> ArrayMesh:
	var random := RandomNumberGenerator.new()
	random.seed = 7
	var tool := SurfaceTool.new()
	tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	for i in DROPS:
		var seeds := Vector2(random.randf(), random.randf())
		var nozzle := Facts.NOZZLE_HEIGHTS_M[i % Facts.NOZZLE_HEIGHTS_M.size()]
		var side := -1.0 if i % 2 == 0 else 1.0
		for corner: Vector2 in [Vector2(-1, -1), Vector2(1, -1), Vector2(1, 1), Vector2(-1, -1), Vector2(1, 1), Vector2(-1, 1)]:
			tool.set_uv(seeds)
			tool.set_uv2(corner)
			tool.set_color(Color(1.0 if i % 9 == 0 else 0.0, 0, 0))
			tool.add_vertex(Vector3(side * Facts.NOZZLE_X_M, nozzle, Facts.NOZZLE_Z_M))
	return tool.commit()

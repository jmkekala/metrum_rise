# SPDX-License-Identifier: GPL-3.0-or-later

## The mark of a place the helicopter is wanted at (docs/vehicles.md "Medical flights"): a circle of
## light on the ground, and over it a column of light and a turning stone that are seen from far off;
## round them, where it matters, how near to land.
extends Node3D

const LandingRing := preload("res://scripts/shaders/landing_ring.gdshader")
const LightColumn := preload("res://scripts/shaders/light_column.gdshader")

const TALL_M := 120.0
const REACH_UP_M := 1.2
# The column is this wide, and wider from far; it gives way to what it stands on when near.
const COLUMN_M := 0.5
const COLUMN_PER_M := 0.005
const NEAR_M := Vector2(25.0, 90.0)
const STRENGTH := 0.95
# The stone over it, and the distance from which it keeps its size on the screen.
const STONE_M := Vector2(0.22, 0.62)
const STONE_FROM_M := 22.0

# The wide rings light a band this deep on whatever is this far above or below the middle.
const BAND_M := 4.0
const BAND_UP_M := 30.0
const BAND_SIDES := 72

var _ring: MeshInstance3D
var _wide: Array[MeshInstance3D] = []
var _column: MeshInstance3D
var _stone: MeshInstance3D
var _over_m := 0.0


func _init() -> void:
	visible = false
	set_process(false)
	visibility_changed.connect(func() -> void: set_process(is_visible_in_tree()))
	_ring = _part(BoxMesh.new(), LandingRing)
	var tube := CylinderMesh.new()
	tube.top_radius = 1.0
	tube.bottom_radius = 1.0
	tube.height = 1.0
	tube.radial_segments = 24
	tube.rings = 1
	tube.cap_top = false
	tube.cap_bottom = false
	_column = _part(tube, LightColumn)
	var gem := SphereMesh.new()
	gem.radial_segments = 4
	gem.rings = 1
	gem.radius = STONE_M.x
	gem.height = STONE_M.y
	_stone = _part(gem, null)


## The circles round it, metres, within which to land; none unless given.
func show_reach(radii: Array[float], colour: Color) -> void:
	while _wide.size() < radii.size():
		_wide.append(_part(null, LandingRing))
	for i in _wide.size():
		_wide[i].visible = i < radii.size()
		if not _wide[i].visible:
			continue
		_wide[i].mesh = _band(radii[i])
		var ring: ShaderMaterial = _wide[i].material_override
		ring.set_shader_parameter("colour", Vector3(colour.r, colour.g, colour.b))
		ring.set_shader_parameter("radius_m", radii[i])
		ring.set_shader_parameter("reach_up_m", BAND_UP_M)
		ring.set_shader_parameter("spill_m", BAND_M * 0.4)


# A hollow ring round the band of light, so that only the pixels near it are drawn.
static func _band(radius: float) -> ArrayMesh:
	var corners: Array[Vector2] = [Vector2(radius - BAND_M * 2.0, -BAND_UP_M), Vector2(radius + 1.5, -BAND_UP_M),
		Vector2(radius + 1.5, BAND_UP_M), Vector2(radius - BAND_M * 2.0, BAND_UP_M)]
	var points := PackedVector3Array()
	for i in BAND_SIDES:
		for k in 4:
			for part: Vector2i in [Vector2i(0, 0), Vector2i(1, 1), Vector2i(0, 1), Vector2i(0, 0), Vector2i(1, 0), Vector2i(1, 1)]:
				var corner := corners[(k + part.y) % 4]
				var out := Vector2.from_angle(TAU * (i + part.x) / BAND_SIDES) * corner.x
				points.append(Vector3(out.x, corner.y, out.y))
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = points
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


func _part(mesh: Mesh, shader: Shader) -> MeshInstance3D:
	var part := MeshInstance3D.new()
	part.mesh = mesh
	part.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	if shader != null:
		part.material_override = ShaderMaterial.new()
		part.material_override.shader = shader
	else:
		part.material_override = StandardMaterial3D.new()
		part.material_override.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	add_child(part)
	return part


## Puts it at `at`, a circle `radius` wide, the stone `over` it; `finish` where a job ends.
func show_at(at: Vector3, radius: float, over: float, colour: Color, finish := false) -> void:
	show_reach([], colour)
	position = at
	_over_m = over
	(_ring.mesh as BoxMesh).size = Vector3(radius * 2.0 + 2.0, REACH_UP_M * 2.0, radius * 2.0 + 2.0)
	var paint := Vector3(colour.r, colour.g, colour.b)
	var ring: ShaderMaterial = _ring.material_override
	ring.set_shader_parameter("colour", paint)
	ring.set_shader_parameter("radius_m", radius)
	ring.set_shader_parameter("reach_up_m", REACH_UP_M)
	ring.set_shader_parameter("finish", finish)
	# Deeper than the ring for the finish, whose colour is close to the sky's.
	var deep := colour.darkened(0.3) if finish else colour
	(_column.material_override as ShaderMaterial).set_shader_parameter("colour", Vector3(deep.r, deep.g, deep.b))
	(_stone.material_override as StandardMaterial3D).albedo_color = colour
	visible = true


func _process(delta: float) -> void:
	var camera := get_viewport().get_camera_3d()
	if not visible or camera == null:
		return
	var far := camera.global_position.distance_to(global_position)
	var size := maxf(far / STONE_FROM_M, 1.0)
	_stone.scale = Vector3.ONE * size
	_stone.position.y = _over_m + STONE_M.y * 0.5 * size + 0.12 * size * sin(Time.get_ticks_msec() * 0.004)
	_stone.rotation.y += delta * 2.0
	var wide := COLUMN_M + far * COLUMN_PER_M
	_column.scale = Vector3(wide, TALL_M, wide)
	_column.position.y = TALL_M * 0.5
	(_column.material_override as ShaderMaterial).set_shader_parameter("strength",
		STRENGTH * smoothstep(NEAR_M.x, NEAR_M.y, far))

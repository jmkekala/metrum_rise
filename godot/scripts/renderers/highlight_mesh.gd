# SPDX-License-Identifier: GPL-3.0-or-later

## The red "this goes" highlight shared by the bulldoze tool's hover and the road tool's
## demolition preview (`ZONE-09`): filled, outlined polygons on an unshaded, see-through material
## drawn over the ground. Rust supplies the points, already lifted above the surface.
extends RefCounted

const FILL := Color(1.0, 0.08, 0.03, 0.34)
const LINE := Color(1.0, 0.16, 0.08, 0.90)

## One filled, outlined polygon fanned from its first point; null for fewer than three points.
static func polygon(points: PackedVector3Array) -> Mesh:
	return polygons(points, points.size())

## Filled, outlined polygons of `corners` points each, packed one after another (as Rust packs
## lot outlines); null when there is not one whole polygon.
static func polygons(points: PackedVector3Array, corners: int) -> Mesh:
	if corners < 3 or points.size() < corners:
		return null
	var count := points.size() / corners
	var im := ImmediateMesh.new()
	im.surface_begin(Mesh.PRIMITIVE_TRIANGLES)
	im.surface_set_color(FILL)
	for polygon_index in count:
		var first := polygon_index * corners
		for i in range(1, corners - 1):
			im.surface_add_vertex(points[first])
			im.surface_add_vertex(points[first + i])
			im.surface_add_vertex(points[first + i + 1])
	im.surface_end()

	im.surface_begin(Mesh.PRIMITIVE_LINES)
	im.surface_set_color(LINE)
	for polygon_index in count:
		var first := polygon_index * corners
		for i in corners:
			im.surface_add_vertex(points[first + i])
			im.surface_add_vertex(points[first + (i + 1) % corners])
	im.surface_end()
	return im

## What a verdict demolishes (`ZONE-09`, `PARCEL-10`) as one highlight: its lots
## (`demolish_lots`, four corners each, fanned) and its built parcels given whole
## (`demolish_parcels`, a triangle list triangulated in Rust, so a concave parcel is drawn as it
## is, and `demolish_parcel_lines`, their outlines as point pairs); null when it takes neither.
static func demolition(verdict: Dictionary) -> Mesh:
	return demolition_of(verdict.get("demolish_lots", PackedVector3Array()),
		verdict.get("demolish_parcels", PackedVector3Array()),
		verdict.get("demolish_parcel_lines", PackedVector3Array()))

## [method demolition] of the lots, the parcels' triangles and the parcels' outline pairs given
## apart.
static func demolition_of(lots: PackedVector3Array, fill: PackedVector3Array,
		lines: PackedVector3Array) -> Mesh:
	var quads := lots.size() / 4
	var triangles := fill.size() / 3
	if quads == 0 and triangles == 0:
		return null
	var im := ImmediateMesh.new()
	im.surface_begin(Mesh.PRIMITIVE_TRIANGLES)
	im.surface_set_color(FILL)
	for quad in quads:
		var first := quad * 4
		for i in range(1, 3):
			im.surface_add_vertex(lots[first])
			im.surface_add_vertex(lots[first + i])
			im.surface_add_vertex(lots[first + i + 1])
	for i in triangles * 3:
		im.surface_add_vertex(fill[i])
	im.surface_end()
	var pairs := lines.size() / 2
	if quads == 0 and pairs == 0:
		return im
	im.surface_begin(Mesh.PRIMITIVE_LINES)
	im.surface_set_color(LINE)
	for quad in quads:
		var first := quad * 4
		for i in 4:
			im.surface_add_vertex(lots[first + i])
			im.surface_add_vertex(lots[first + (i + 1) % 4])
	for i in pairs * 2:
		im.surface_add_vertex(lines[i])
	im.surface_end()
	return im

## The highlight's material: unshaded (it marks, it is not lit), vertex-coloured, see-through,
## drawn after the ground.
static func material() -> StandardMaterial3D:
	var mat := StandardMaterial3D.new()
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.cull_mode = BaseMaterial3D.CULL_DISABLED
	mat.vertex_color_use_as_albedo = true
	mat.no_depth_test = false
	mat.render_priority = 8
	return mat

## A shadowless, world-placed instance drawing the highlight, hidden until it has a mesh.
static func instance() -> MeshInstance3D:
	var mesh := MeshInstance3D.new()
	mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	mesh.top_level = true
	mesh.visible = false
	mesh.material_override = material()
	return mesh

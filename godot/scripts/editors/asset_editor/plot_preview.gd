# SPDX-License-Identifier: GPL-3.0-or-later

## Draws one sample of the parcel page's plot preview around the model (`PARCEL-13` round P13h):
## the parcel with its street edges, the recipe rectangle, the paving, the places, docks and
## Driveways and the ways, all in the asset's frame as Rust gives them (`parcel_page::page`).
## Drawn with the editor preview's own primitives and colours (`building_preview.gd`) into one
## mesh of its own, rebuilt only when the page changes or another sample is chosen; preview only,
## never part of the document.
extends RefCounted

# Just above the preview's authored paving and anchors, so the plot reads over the lot plane.
const Y_M := 0.14
const LINE_M := 0.12
const STREET_M := 0.5
const STREET_COLOR := Color(0.55, 0.57, 0.62, 0.9)
const PARCEL_COLOR := Color(0.95, 0.95, 0.95, 0.9)
const RECT_COLOR := Color(0.45, 0.65, 1.0, 0.9)
const WAY_COLOR := Color(0.2, 0.95, 0.6)

var _editor: Node
var _mesh: MeshInstance3D

func _init(editor: Node) -> void:
	_editor = editor

## Draws `sample` (a placed sample of the page's preview), or clears the drawing for `{}`.
func draw(sample: Dictionary) -> void:
	var preview: Node = _editor._preview
	if _mesh == null:
		_mesh = MeshInstance3D.new()
		_mesh.name = "PlotPreview"
		preview.add_child(_mesh)
	if not sample.get("placed", false):
		_mesh.mesh = null
		return
	var im := ImmediateMesh.new()
	im.surface_begin(Mesh.PRIMITIVE_TRIANGLES)
	for surface: Dictionary in sample.get("surfaces", []):
		var colour: Color = preview._site_surface_color(str(surface.get("material", "")))
		preview._draw_polygon_fill(im, _points(surface.get("vertices", []), Y_M - 0.02), Color(colour, 0.55))
	var parcel := _points(sample.get("parcel", []), Y_M)
	var front: Array = sample.get("front", [])
	for index in parcel.size():
		var a: Vector3 = parcel[index]
		var b: Vector3 = parcel[(index + 1) % parcel.size()]
		if index < front.size() and front[index]:
			preview._draw_thick_line(im, a, b, STREET_COLOR, STREET_M)
		preview._draw_editor_line(im, a, b, PARCEL_COLOR, LINE_M)
	var lot := _points(sample.get("lot", []), Y_M)
	for index in lot.size():
		preview._draw_dashed_line(im, lot[index], lot[(index + 1) % lot.size()], RECT_COLOR, LINE_M, 0.8, 0.4)
	for anchor: Dictionary in sample.get("anchors", []):
		_anchor(im, preview, anchor)
	for way in [sample.get("door_way")] + sample.get("stop_ways", []):
		var points := _points(way if way is Array else [], Y_M + 0.04)
		for index in range(1, points.size()):
			preview._draw_thick_line(im, points[index - 1], points[index], WAY_COLOR, 0.1)
	im.surface_end()
	im.surface_set_material(0, preview._new_overlay_material())
	_mesh.mesh = im

# A place, dock or Driveway as its rectangle and its direction, as the preview draws an authored one.
func _anchor(im: ImmediateMesh, preview: Node, anchor: Dictionary) -> void:
	var kind := str(anchor.get("type", ""))
	var p: Array = anchor.get("position", [0, 0, 0])
	var f: Array = anchor.get("forward", [0, 0, 1])
	var base := Vector3(float(p[0]), Y_M + 0.02, float(p[2]))
	var forward := Vector3(float(f[0]), 0.0, float(f[2])).normalized()
	var side := Vector3(-forward.z, 0.0, forward.x)
	var width := float(anchor.get("width_m", 2.0)) if anchor.get("width_m") != null else 2.0
	var length := float(anchor.get("length_m", 0.0)) if anchor.get("length_m") != null else 0.0
	var colour: Color
	match kind:
		"parking": colour = preview._parking_color()
		"loading_bay": colour = preview._loading_color()
		"driveway":
			colour = preview._driveway_color()
			length = maxf(1.5, width * 1.4)
		_: colour = preview._entrance_color()
	if length > 0.0:
		var corners := [base - side * width * 0.5, base + side * width * 0.5,
			base + side * width * 0.5 + forward * length, base - side * width * 0.5 + forward * length]
		preview._draw_quad_fill(im, corners, Color(colour, 0.25))
		for index in 4:
			preview._draw_editor_line(im, corners[index], corners[(index + 1) % 4], colour, 0.08, false)
	preview._draw_direction_arrow(im, base, forward, 1.2, 0.8, colour)

func _points(values: Array, y: float) -> Array:
	var out: Array = []
	for value in values:
		out.append(Vector3(float(value[0]), y, float(value[1])))
	return out

# SPDX-License-Identifier: GPL-3.0-or-later

## The umbrella people on foot hold in the rain (docs/traffic.md "Walker drawing"): one light mesh,
## made here, that [Agents] draws from the walkers' own rows while it rains (umbrella.gdshader).
extends RefCounted

const SHADER := preload("res://scripts/shaders/umbrella.gdshader")
## Where each figure of the crowd holds it, metres (tools/people/export_crowd.py prints it as GRIP).
const MAN_GRIP := Vector3(-0.149, 1.104, 0.317)
const WOMAN_GRIP := Vector3(-0.143, 1.023, 0.295)

const RIBS := 8
const RADIUS_M := 0.50
# The cloth's top over the hand, and how far its edge hangs below it.
const TOP_M := 0.99
const DROP_M := 0.20
const TIP_M := 0.05
const HANDLE_M := 0.13
const SHAFT_M := 0.006


## The paint of one figure's umbrellas.
static func paint(grip: Vector3, draw_fade_m: Vector2) -> ShaderMaterial:
	var material := ShaderMaterial.new()
	material.shader = SHADER
	material.set_shader_parameter("grip", grip)
	material.set_shader_parameter("draw_fade_m", draw_fade_m)
	return material


## About 120 triangles: the cloth between its ribs, the shaft and the handle.
static func mesh() -> ArrayMesh:
	var draw := SurfaceTool.new()
	draw.begin(Mesh.PRIMITIVE_TRIANGLES)
	var rings: Array[float] = [0.0, 0.36, 0.7, 1.0]
	for sector in RIBS * 2:
		for ring in rings.size() - 1:
			var a := _cloth(rings[ring], sector)
			var b := _cloth(rings[ring], sector + 1)
			var c := _cloth(rings[ring + 1], sector + 1)
			var d := _cloth(rings[ring + 1], sector)
			for corner: Array in ([a, c, d] if ring == 0 else [a, b, c, a, c, d]):
				_add(draw, corner[0], corner[1], Vector2(1.0, corner[2]), corner[3])
	_rod(draw, SHAFT_M, 0.0, TOP_M + TIP_M)
	_rod(draw, SHAFT_M * 2.4, -HANDLE_M, 0.05)
	draw.generate_tangents()
	return draw.commit()


# A point of the cloth: `out` from 0 at the shaft to 1 at the edge, on a rib at even sectors and
# between two at odd ones, where the cloth sags and is cut in. Its place, normal, `out` and shade.
static func _cloth(out: float, sector: int) -> Array:
	var between := sector % 2 == 1
	var way := Vector2.from_angle(TAU * sector / (RIBS * 2.0))
	var reach := RADIUS_M * out * (0.93 if between else 1.0)
	var y := TOP_M - DROP_M * pow(out, 1.7) - (0.012 * out if between else 0.0)
	var slope := 1.7 * DROP_M * pow(out, 0.7) / RADIUS_M
	return [Vector3(way.x * reach, y, way.y * reach), Vector3(way.x * slope, 1.0, way.y * slope).normalized(), out,
		1.12 if between else 0.88]


static func _rod(draw: SurfaceTool, radius: float, low: float, high: float) -> void:
	for side in 4:
		var one := Vector3(cos(TAU * side / 4.0), 0.0, sin(TAU * side / 4.0))
		var two := Vector3(cos(TAU * (side + 1) / 4.0), 0.0, sin(TAU * (side + 1) / 4.0))
		for corner: Array in [[one, low], [one, high], [two, high], [one, low], [two, high], [two, low]]:
			_add(draw, corner[0] * radius + Vector3.UP * corner[1], corner[0], Vector2.ZERO, 1.0)


static func _add(draw: SurfaceTool, at: Vector3, normal: Vector3, uv: Vector2, shade: float) -> void:
	draw.set_normal(normal)
	draw.set_uv(uv)
	draw.set_color(Color(shade, shade, shade))
	draw.add_vertex(at)

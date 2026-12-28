# SPDX-License-Identifier: GPL-3.0-or-later

## Plants pressed down by the driven car, scooter or water scooter (driven_press.gdshaderinc, docs/vehicles.md "Drive mode"):
## a small map around it of where its wheels rolled and when. O(squares under the rear axle) a
## frame and one upload while it rolls over ground. Nothing saves it.
extends RefCounted

# Must match driven_press.gdshaderinc.
const CELL_M := 0.25
const SEEN_M := 30.0
const CELLS := 256
const TYRE_M := 0.36
const UNDER_WHEEL := 0.95
const BETWEEN := 0.45
# How far beside a hull the plants of the water are still pushed over, and how far outward, radians.
const HULL_WASH_M := 0.5
const HULL_SPREAD := 0.9

var _image := Image.create_empty(CELLS, CELLS, false, Image.FORMAT_RGF)
var _texture: ImageTexture
var _now := 0.0
var _corner := Vector2i.ZERO
var _from := Vector2.INF


func _init() -> void:
	_image.fill(Color(-1000.0, 0.0, 0.0))
	_texture = ImageTexture.create_from_image(_image)


## Forgets every track and lets the plants stand.
func lift() -> void:
	_from = Vector2.INF
	RenderingServer.global_shader_parameter_set("driven_reach", Vector4.ZERO)


## The water scooter's middle `at`, pointing `along`, with both `half` sizes: the plants of the water lie as
## it left them behind its stern while it is `afloat`, and none stands above `keel` under it.
func run_over(delta: float, at: Vector2, along: Vector2, half: Vector2, keel: float, afloat: bool) -> void:
	_track(delta, at, along, half, half.y * 0.8, afloat, keel, _press_hull.bind(half.x))


## The car's middle `at`, pointing `along`; its rear axle `behind` its middle, both half sizes, its
## track width, and whether it stands on ground plants grow on.
func roll(delta: float, at: Vector2, along: Vector2, half: Vector2, behind: float, track: float, on_ground: bool) -> void:
	_track(delta, at, along, half, behind, on_ground, -1.0e6, _press.bind(track))


func _track(delta: float, at: Vector2, along: Vector2, half: Vector2, behind: float, presses: bool, keel: float,
		press: Callable) -> void:
	_now += delta
	var fresh := _from == Vector2.INF
	if fresh:
		_image.fill(Color(-1000.0, 0.0, 0.0))
		RenderingServer.global_shader_parameter_set("driven_tracks", _texture)
	var changed := _forget_far(at) or fresh
	var axle := at - along * behind
	if presses and not fresh and axle.distance_to(_from) < 8.0:
		changed = press.call(_from, axle, along) or changed
	if fresh or axle.distance_to(_from) > CELL_M * 0.5:
		_from = axle
	if changed:
		_texture.update(_image)
	RenderingServer.global_shader_parameter_set("driven_place", Vector4(at.x, at.y, along.x, along.y))
	RenderingServer.global_shader_parameter_set("driven_reach", Vector4(half.x, half.y, _now, keel))


## How flat the plants at `at` were left, 0 to 1, and when (seconds of its own clock).
func pressed_at(at: Vector2) -> Vector2:
	var pixel := _image.get_pixelv(_wrapped(Vector2i((at / CELL_M).floor())))
	return Vector2(fposmod(pixel.g, 1.0), pixel.r)


# The map repeats: squares that come into it are cleared of what lay a map's width away.
func _forget_far(at: Vector2) -> bool:
	var corner := Vector2i((at / CELL_M).floor()) - Vector2i.ONE * (CELLS / 2)
	var moved := corner - _corner
	if moved == Vector2i.ZERO:
		return false
	var blank := Color(-1000.0, 0.0, 0.0)
	if absi(moved.x) >= CELLS or absi(moved.y) >= CELLS:
		_image.fill(blank)
	else:
		for i in absi(moved.x):
			var x := _corner.x + (CELLS + i if moved.x > 0 else -1 - i)
			_image.fill_rect(Rect2i(posmod(x, CELLS), 0, 1, CELLS), blank)
		for i in absi(moved.y):
			var y := _corner.y + (CELLS + i if moved.y > 0 else -1 - i)
			_image.fill_rect(Rect2i(0, posmod(y, CELLS), CELLS, 1), blank)
	_corner = corner
	return true


func _press(from: Vector2, to: Vector2, along: Vector2, track: float) -> bool:
	var way := to - from
	if way.length() <= CELL_M * 0.5:
		return false
	var across := Vector2(-along.y, along.x)
	var turn := floorf(fposmod(way.angle(), TAU) / TAU * 63.999)
	var reach := track * 0.5 + TYRE_M * 0.5
	var steps := ceili(way.length() / (CELL_M * 0.7))
	var wide := ceili(reach * 2.0 / (CELL_M * 0.7))
	for i in steps:
		var middle := from.lerp(to, float(i + 1) / steps)
		for k in wide + 1:
			var side := lerpf(-reach, reach, float(k) / wide)
			var flat := UNDER_WHEEL if absf(absf(side) - track * 0.5) <= TYRE_M * 0.5 else BETWEEN
			_image.set_pixelv(_wrapped(Vector2i(((middle + across * side) / CELL_M).floor())),
				Color(_now, turn + flat, 0.0))
	return true


# A hull pushes over all that stands in its way, less the further beside it, and outward from its middle.
func _press_hull(from: Vector2, to: Vector2, along: Vector2, half_wide: float) -> bool:
	var way := to - from
	if way.length() <= CELL_M * 0.5:
		return false
	var across := Vector2(-along.y, along.x)
	# The side `across` points to, seen along the way.
	var hand := signf(way.cross(across))
	var reach := half_wide + HULL_WASH_M
	var steps := ceili(way.length() / (CELL_M * 0.7))
	var wide := ceili(reach * 2.0 / (CELL_M * 0.7))
	for i in steps:
		var middle := from.lerp(to, float(i + 1) / steps)
		for k in wide + 1:
			var side := lerpf(-reach, reach, float(k) / wide)
			var flat := UNDER_WHEEL * (1.0 - smoothstep(half_wide * 0.7, reach, absf(side)))
			var turn := floorf(fposmod(way.angle() + hand * HULL_SPREAD * side / reach, TAU) / TAU * 63.999)
			_image.set_pixelv(_wrapped(Vector2i(((middle + across * side) / CELL_M).floor())),
				Color(_now, turn + flat, 0.0))
	return true


static func _wrapped(cell: Vector2i) -> Vector2i:
	return Vector2i(posmod(cell.x, CELLS), posmod(cell.y, CELLS))

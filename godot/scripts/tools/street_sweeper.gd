# SPDX-License-Identifier: GPL-3.0-or-later

## The dirty streets round the player and the work of the driven street sweeper (docs/vehicles.md
## "Street sweeper"): remembers where its brushes have been, for the road's sand and water (`street_sweep.gdshaderinc`) and for the litter
## lying about (`street_litter.gd`). The city's own sweepers leave the same trails, and swept ground is
## dirty again after some hours. The ground is kept in tiles for as long as the city is open; the
## square of tiles round the machine is on the graphics card, and only the tiles under the brushes are
## sent again. O(texels under the brushes) a step. Nothing saves it.
extends Node3D

# The wind of whoever passes: how far it lags behind them, the speed that stirs most, how long it
# takes to come and go, and its reach at a walk and what speed adds.
const STIR_LAG_S := 0.12
const STIR_FULL_MPS := 6.0
const STIR_CALMS_S := 0.7
const STIR_M := Vector2(1.5, 2.2)
const StreetLitter := preload("res://scripts/tools/street_litter.gd")
const SweeperFacts := preload("res://scripts/tools/sweeper_facts.gd")
const StreetSand := preload("res://scripts/tools/street_sand.gd")
const StreetSpray := preload("res://scripts/tools/street_spray.gd")

const TILE_M := 32.0
const TEXELS := 128
const TEXEL_M := TILE_M / TEXELS
const SIDE := 8
# Whole tiles round the machine that are surely there, wherever in its own it stands.
const REACH_M := TILE_M * (SIDE / 2 - 1)
# The brushes are laid down at least this often along the way.
const STEP_M := 0.2

# The bristles flick dirt from a little outside their reach.
const BRUSH_M := SweeperFacts.BRUSH_RADIUS_M + 0.1
# The brushes' turning, rad/s, and how fast they come up to it and are let down, 1/s.
const TURN_RATE := 11.0
const SPIN_UP := 3.0
const LOWER_RATE := 2.5
# How dirty the streets are without and with a depot's sweepers in the city, and how fast that comes.
const DIRT := 0.8
const DIRT_TENDED := 0.55
const DIRT_RATE := 0.02
# The city's sweepers are asked for this often, and a trail breaks where one is further on than this.
const CITY_S := 0.1
const CITY_GAP_M := 8.0
# As SWEEP_FADE_S in street_sweep.gdshaderinc: from then on ground counts as swept anew.
const FADE_S := 1400.0

var litter: StreetLitter
var spray: StreetSpray
var sand: StreetSand
## Whether the brushes are let down. They sweep once they touch the ground.
var is_down := false
## How fast the brushes turn, 0 to 1.
var turning := 0.0
## For VehicleResources.spin_brushes().
var brush_angle := 0.0
var lift_m := SweeperFacts.BRUSH_LIFT_M
## How dirty the streets are, 0 to 1 (the shaders' `street_dirt`).
var dirt := DIRT:
	set(value):
		dirt = value
		RenderingServer.global_shader_parameter_set("street_dirt", dirt)
## Ground swept for the first time, m2.
var swept_m2 := 0.0

var _tiles: Dictionary[Vector2i, Image] = {}
var _map: Texture2DArray
var _blank: Image
var _in_layer: Array[Vector2i] = []
var _middle := Vector2i.MAX
var _clock := 1.0
var _stirred_from := Vector2.INF
var _stir_at := Vector2.INF
var _stir := 0.0
var _was := Vector2.INF
var _at := Vector3.INF
var _simulation: Object
var _city_s := 0.0
# The clock when the streets were last shown.
var _shown_at := 0.0
# By vehicle: where the city's sweepers were.
var _city_was: Dictionary[int, Vector2] = {}


func _init(simulation_node: Object) -> void:
	name = "StreetSweeper"
	_simulation = simulation_node
	litter = StreetLitter.new(simulation_node)
	add_child(litter)
	sand = StreetSand.new(simulation_node)
	spray = StreetSpray.new()
	add_child(spray)
	dirt = dirt


func lower(down: bool) -> void:
	is_down = down


## Lifts the brushes at once, for a machine nobody drives any more.
func rest() -> void:
	is_down = false
	turning = 0.0
	lift_m = SweeperFacts.BRUSH_LIFT_M
	_was = Vector2.INF
	_at = Vector3.INF
	spray.stop()


## How dirty the street is at `at`, 0 where it is swept.
func dirt_at(at: Vector2) -> float:
	var cell := Vector2i((at / TEXEL_M).floor())
	var ground: Image = _tiles.get(Vector2i(cell.x >> 7, cell.y >> 7))
	var lies := minf(dirt + sand.at_point(at), 1.0)
	if ground == null:
		return lies
	var swept := ground.get_pixel(cell.x & 127, cell.y & 127)
	return 0.0 if swept.r > 0.0 and _clock - swept.g < FADE_S else lies


## The leaves on the square metre at `at`, none where it is swept.
func leaves_at(at: Vector2) -> float:
	var leaves := litter.leaves_at(at)
	return float(leaves) if leaves > 0 and dirt_at(at) > 0.0 else 0.0


## Whether the brushes are on the ground.
func is_sweeping() -> bool:
	return is_down and lift_m < 0.03


## The streets round `at`, where nobody sweeps; from far off the litter is left as it is.
## Somebody who `passes` there stirs the leaves.
func follow(delta: float, at: Vector3, near := true, passes := true) -> void:
	_clock += delta
	_stir_leaves(delta, at, near and passes)
	_show_round(at, near)


# The air whoever passes stirs, just behind them: the leaves there move a little and lie down again.
func _stir_leaves(delta: float, at: Vector3, near: bool) -> void:
	var here := Vector2(at.x, at.z)
	var pace := here.distance_to(_stirred_from) / maxf(delta, 0.001) if _stirred_from.is_finite() else 0.0
	_stirred_from = here
	# A jump to another place is no wind.
	if not near or pace > 60.0:
		pace = 0.0
		_stir_at = here
	_stir_at = here if not _stir_at.is_finite() else _stir_at.lerp(here, 1.0 - exp(-delta / STIR_LAG_S))
	_stir = move_toward(_stir, clampf(pace / STIR_FULL_MPS, 0.0, 1.0), delta / STIR_CALMS_S)
	RenderingServer.global_shader_parameter_set("street_stir",
		Vector4(_stir_at.x, _stir_at.y, STIR_M.x + minf(pace / 12.0, 1.0) * STIR_M.y, _stir))
	RenderingServer.global_shader_parameter_set("street_stir_clock", _clock)


func _show_round(at: Vector3, near := true) -> void:
	_centre_on(at)
	_sweep_city(at)
	sand.follow(_clock - _shown_at, at)
	_shown_at = _clock
	if near:
		litter.follow(at)
	RenderingServer.global_shader_parameter_set("street_sweep", Vector4(at.x, _clock, at.z, REACH_M))


# Lays the trails of the city's sweepers round `at`. O(vehicles + texels under their brushes).
func _sweep_city(at: Vector3) -> void:
	if _clock < _city_s or not _simulation.has_method("get_service_vehicles"):
		return
	var rows: Variant = _simulation.get_service_vehicles()
	if rows is bool:
		return
	_city_s = _clock + CITY_S
	var was := _city_was
	_city_was = {}
	var touched: Dictionary[Vector2i, bool] = {}
	var tended := false
	for i in range(0, rows.size(), 8):
		if int(rows[i + 1]) != 0:
			continue
		tended = true
		var here := Vector2(rows[i + 2], rows[i + 4])
		if int(rows[i + 7]) & 1 == 0 or maxf(absf(here.x - at.x), absf(here.y - at.z)) > REACH_M:
			continue
		var id := int(rows[i])
		_city_was[id] = here
		var from: Vector2 = was.get(id, here)
		if from.distance_to(here) > CITY_GAP_M:
			continue
		var turn := Basis(Vector3.UP, rows[i + 5])
		var steps := maxi(ceili(from.distance_to(here) / STEP_M), 1)
		for step in steps:
			for brush: Vector3 in SweeperFacts.BRUSHES:
				var off := turn * Vector3(brush.x, 0.0, brush.z)
				_sweep(from.lerp(here, float(step + 1) / steps) + Vector2(off.x, off.z), touched, false)
	var level := DIRT_TENDED if tended else DIRT
	if dirt != level:
		dirt = move_toward(dirt, level, DIRT_RATE * CITY_S)
	for tile in touched:
		_send(tile)


## Moves the machine to `at`.
func advance(delta: float, at: Transform3D) -> void:
	_clock += delta
	turning = move_toward(turning, 1.0 if is_down else 0.0, SPIN_UP * delta)
	brush_angle = fposmod(brush_angle + TURN_RATE * turning * delta, TAU)
	lift_m = lerpf(lift_m, 0.0 if is_down else SweeperFacts.BRUSH_LIFT_M, 1.0 - exp(-LOWER_RATE * 2.0 * delta))
	var sweeping := is_sweeping()
	_show_round(at.origin)
	var here := Vector2(at.origin.x, at.origin.z)
	var had := swept_m2
	var gone := 0.0
	if sweeping:
		var from := here if _was == Vector2.INF or _was.distance_to(here) > 5.0 else _was
		var steps := maxi(ceili(from.distance_to(here) / STEP_M), 1)
		if from != here or _was == Vector2.INF:
			gone = from.distance_to(here)
			var touched: Dictionary[Vector2i, bool] = {}
			for i in steps:
				var middle := from.lerp(here, float(i + 1) / steps)
				for brush: Vector3 in SweeperFacts.BRUSHES:
					var off := at.basis * Vector3(brush.x, 0.0, brush.z)
					_sweep(middle + Vector2(off.x, off.z), touched)
			for tile in touched:
				_send(tile)
	_was = here if sweeping else Vector2.INF
	if delta > 0.0:
		# Both brushes on dirty ground sweep this much anew.
		var fresh := (swept_m2 - had) / maxf(gone * 4.0 * BRUSH_M * 0.8, 0.02)
		spray.follow(delta, at, (at.origin - _at) / delta if _at.is_finite() else Vector3.ZERO,
			minf(fresh, 1.0) * minf((dirt + sand.at_point(here)) * 2.2, 1.0), sweeping)
	_at = at.origin
	var to := at * (SweeperFacts.MOUTH + Vector3.UP * 0.11)
	RenderingServer.global_shader_parameter_set("street_sweeper_mouth", Vector4(to.x, to.y, to.z, 1.0))


## Forgets the city.
func clear() -> void:
	_tiles.clear()
	_middle = Vector2i.MAX
	_in_layer.fill(Vector2i.MAX)
	if _map != null:
		for layer in SIDE * SIDE:
			_map.update_layer(_blank, layer)
	_was = Vector2.INF
	_city_was.clear()
	litter.clear()
	_calm_leaves()
	sand.clear()
	RenderingServer.global_shader_parameter_set("street_sweep", Vector4.ZERO)


func _calm_leaves() -> void:
	_stir = 0.0
	_stirred_from = Vector2.INF
	_stir_at = Vector2.INF
	RenderingServer.global_shader_parameter_set("street_stir", Vector4.ZERO)


func _exit_tree() -> void:
	_calm_leaves()
	sand.clear()
	RenderingServer.global_shader_parameter_set("street_dirt", 0.0)
	RenderingServer.global_shader_parameter_set("street_sweep", Vector4.ZERO)


static func _slot(tile: Vector2i) -> int:
	return posmod(tile.y, SIDE) * SIDE + posmod(tile.x, SIDE)


# Puts the tiles round `at` on the card.
func _centre_on(at: Vector3) -> void:
	var tile := Vector2i((Vector2(at.x, at.z) / TILE_M).floor())
	if tile == _middle:
		return
	if _map == null:
		_blank = Image.create_empty(TEXELS, TEXELS, false, Image.FORMAT_RGF)
		var layers: Array[Image] = []
		for i in SIDE * SIDE:
			layers.append(_blank)
			_in_layer.append(Vector2i.MAX)
		_map = Texture2DArray.new()
		_map.create_from_images(layers)
		RenderingServer.global_shader_parameter_set("street_sweep_map", _map)
	_middle = tile
	for y in SIDE:
		for x in SIDE:
			var near := tile + Vector2i(x, y) - Vector2i.ONE * (SIDE / 2)
			var slot := _slot(near)
			var had := _in_layer[slot]
			if had == near:
				continue
			_in_layer[slot] = near
			if _tiles.has(near) or _tiles.has(had):
				_map.update_layer(_tiles.get(near, _blank), slot)


func _send(tile: Vector2i) -> void:
	var slot := _slot(tile)
	if _in_layer[slot] == tile:
		_map.update_layer(_tiles[tile], slot)


# One brush, standing at `at`.
func _sweep(at: Vector2, touched: Dictionary[Vector2i, bool], own := true) -> void:
	var middle := at / TEXEL_M - Vector2(0.5, 0.5)
	var reach := BRUSH_M / TEXEL_M
	for y in range(ceili(middle.y - reach), floori(middle.y + reach) + 1):
		for x in range(ceili(middle.x - reach), floori(middle.x + reach) + 1):
			if Vector2(x, y).distance_squared_to(middle) > reach * reach:
				continue
			var tile := Vector2i(x >> 7, y >> 7)
			var ground: Image = _tiles.get(tile)
			if ground == null:
				ground = _blank.duplicate()
				_tiles[tile] = ground
			var had := ground.get_pixel(x & 127, y & 127)
			var first := had.r
			if first <= 0.0 or _clock - had.g > FADE_S:
				first = _clock
				if own:
					swept_m2 += TEXEL_M * TEXEL_M
			ground.set_pixel(x & 127, y & 127, Color(first, _clock, 0.0))
			touched[tile] = true

# SPDX-License-Identifier: GPL-3.0-or-later

## The lakes' waves as something that floats feels them (docs/vehicles.md "Water scooter"): the height
## of the long waves water_waves.gd draws, from the same list, clock and shelter, so a hull lifts where
## the picture shows a crest. The short ripples are left out; no hull follows them.
extends RefCounted

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const WaterWaves := preload("res://scripts/renderers/water_waves.gd")

# As in water.gdshader and water_waves.gdshaderinc: how steep the wind makes the waves, the long ones'
# share of it, and the second reading of their tile.
const VARIANCE_PER_MPS := 0.00512
const SLOPE_SHARE := 0.48
const WIND_MPS := 4.27
const SHELTERED := 0.3
const MOST_WIND := 4.0
const LONG_SHARE := 0.34
const TURN := Vector2(0.9063, 0.4226)
const SCALE := 0.71
const SHIFT := 0.37
# As in weather_wind.gdshaderinc.
const CLOCK_PERIOD_S := 16384.0
# As in water_exposure.gdshader: open water upwind, in growing steps over a fan of ways.
const FAN: Array[float] = [-0.64, -0.32, 0.0, 0.32, 0.64]
const STEPS := 14
const STEP_M := 32.0
const STEP_GROWTH := 1.25
const FETCH_M := 650.0
const LOOK_S := 1.0
# How high the short waves stand, metres: on any water, and more in the hardest wind on open water.
const CHOP_M := Vector2(0.012, 0.035)
# Waves are drawn on flat water; a hull rises a little more than they are high, so it can be seen.
const FELT := 2.8
# The same in a storm, whose swell lifts the drawn water itself and is felt as high as it stands.
const FELT_STORM := 1.3
# As in water_waves.gdshaderinc.
const SWELL_HEIGHT_M := 0.21
const SWELL_WIND := Vector2(1.4, 3.1)
const SWELL_DEPTH_M := Vector2(0.5, 3.0)

var simulation_node: Node
# Metres of height for a wave of unit steepness.
var _strength := 0.0
# Metres of height for a unit of the swell's tile.
var _swell := 0.0
var _chop := CHOP_M.x
var _clock := 0.0
var _left_s := 0.0
var _open := 0.0


func _init(simulation: Node) -> void:
	simulation_node = simulation


## Takes in the wind and, once a second, how open the water round `at` lies to it: 70 water readings then.
func advance(delta: float, at: Vector2) -> void:
	_left_s -= delta
	if _left_s <= 0.0:
		_left_s = LOOK_S
		_open = 1.0 - exp(-_fetch(at, simulation_node.get_weather_wind_direction()) / FETCH_M)
	var wind: Vector4 = simulation_node.get_weather_wind()
	_clock = wind.x
	var sigma := lerpf(SHELTERED, 1.0, _open) * SLOPE_SHARE * sqrt(VARIANCE_PER_MPS * clampf(wind.y, 0.0, MOST_WIND) * WIND_MPS)
	var storm := smoothstep(SWELL_WIND.x, SWELL_WIND.y, wind.y)
	_swell = 0.0
	if storm > 0.0:
		var still := level(at)
		if is_finite(still):
			var depth: float = still - DriveGround.height(simulation_node, at, still)
			_swell = SWELL_HEIGHT_M * storm * smoothstep(0.05, 0.8, _open) * smoothstep(SWELL_DEPTH_M.x, SWELL_DEPTH_M.y, depth)
	_strength = lerpf(FELT, FELT_STORM, storm) * sigma * sqrt(LONG_SHARE * smoothstep(0.05, 0.8, _open) * 0.5)
	_chop = lerpf(CHOP_M.x, CHOP_M.y, clampf(wind.y / MOST_WIND, 0.0, 1.0) * lerpf(SHELTERED, 1.0, _open))


## The level of the still water at `at`, NAN on land.
func level(at: Vector2) -> float:
	return simulation_node.get_camera_water_surface_at(at)


## The short waves a fast hull drums over at `at`, metres: four waves of 1.6 to 3.7 m crossing each other, standing
## still, since the hull runs over them far faster than they move.
func chop(at: Vector2) -> float:
	return _chop * 0.5 * (sin(at.dot(Vector2(1.62, 0.55))) + sin(at.dot(Vector2(-0.93, 2.21)) + 1.3)
		+ sin(at.dot(Vector2(2.9, -1.35)) + 4.1) + sin(at.dot(Vector2(-3.1, -2.2)) + 2.2))


## How far a storm's swell lifts the drawn water at `at`, metres. O(waves), at most 16 sines.
func swell(at: Vector2) -> float:
	return _swell * _tile_height(WaterWaves.drawn_swell, at / WaterWaves.SWELL_TILE_M) if _swell > 0.0 else 0.0


## How far the waves stand above the still water at `at`, metres. O(waves), at most 96 sines.
func wave(at: Vector2) -> float:
	var lifted := swell(at)
	if _strength <= 0.0001:
		return lifted
	var turned := Vector2(TURN.x * at.x + TURN.y * at.y, TURN.x * at.y - TURN.y * at.x)
	var tile: float = WaterWaves.TILE_M[0]
	return lifted + _strength * (_tile(at / tile, tile) + _tile(turned / (tile * SCALE) + Vector2(SHIFT, SHIFT), tile * SCALE))


# The tile's heights, whose slopes water_wave_tile.gdshader draws.
func _tile(uv: Vector2, tile_m: float) -> float:
	var sum := 0.0
	var quantum := TAU / CLOCK_PERIOD_S
	for i in mini(WaterWaves.WAVES_PER_TILE, WaterWaves.drawn_waves.size()):
		var each := WaterWaves.drawn_waves[i]
		if each.w <= 0.0:
			break
		var phase := TAU * (each.x * uv.x + each.y * uv.y) - roundf(each.z / quantum) * quantum * _clock + i * 2.399
		sum += each.w * tile_m / (TAU * Vector2(each.x, each.y).length()) * sin(phase)
	return sum


# As water_swell_tile.gdshader sums it.
func _tile_height(waves: PackedVector4Array, uv: Vector2) -> float:
	var sum := 0.0
	var quantum := TAU / CLOCK_PERIOD_S
	for i in waves.size():
		var each := waves[i]
		if each.w <= 0.0:
			break
		sum += each.w * sin(TAU * (each.x * uv.x + each.y * uv.y) - roundf(each.z / quantum) * quantum * _clock + i * 2.399)
	return sum


func _fetch(at: Vector2, wind: Vector2) -> float:
	var fetch := 0.0
	var weights := 0.0
	for turn in FAN:
		var upwind := -wind.rotated(turn)
		var open := 0.0
		var step := STEP_M
		for i in STEPS:
			if is_nan(level(at + upwind * (open + step))):
				break
			open += step
			step *= STEP_GROWTH
		fetch += open * cos(turn)
		weights += cos(turn)
	return fetch / weights

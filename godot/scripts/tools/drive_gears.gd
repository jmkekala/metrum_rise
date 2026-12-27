# SPDX-License-Identifier: GPL-3.0-or-later

## The driven vehicle's engine and automatic gearbox (docs/vehicles.md "Drive mode"): what pulls the
## car, what the gauge shows and what the engine sounds like all come from here. An arcade model:
## each gear has a speed at which the engine reaches its red line, pulls harder the lower it is,
## and a change takes a moment without any pull. The pull builds up over a moment too.
extends RefCounted

# The speed at the red line in each gear, m/s.
const CAR_GEARS: Array[float] = [13.0, 20.5, 28.5, 37.0, 46.0, 56.0]
const TRUCK_GEARS: Array[float] = [4.5, 7.5, 11.5, 16.0, 21.0, 27.0]
const CAR_IDLE := 950.0
const CAR_RED_LINE := 7200.0
const TRUCK_IDLE := 600.0
const TRUCK_RED_LINE := 2400.0
# The pull in the first and the last gear.
const FIRST_PULL := 1.2
const LAST_PULL := 0.9
const CAR_SHIFT_S := 0.17
const TRUCK_SHIFT_S := 0.4
# Up at this share of the red line with the pedal down, and at this one with it barely touched.
const UP_HARD := 0.97
const UP_SOFT := 0.55
# Down when the next gear below would turn slower than this, pulling hard and rolling.
const DOWN_HARD := 0.78
const DOWN_SOFT := 0.42
const SHIFT_PAUSE_S := 0.35
# The clutch slips up to this many revs over idle when the car starts moving.
const CLUTCH_SHARE := 0.42
# How fast the revs follow the wheels, and rise with nothing to pull, 1/s.
const REV_RATE := 16.0
const FREE_RATE := 5.0

signal shifted(up: bool)

## 1 and up; 0 is reverse.
var gear := 1
var rpm := CAR_IDLE
var idle := CAR_IDLE
var red_line := CAR_RED_LINE
## Whether the engine is pulling (0 to 1): what the sound's throttle follows.
var load := 0.0

var _tops := CAR_GEARS
var _shift_s := CAR_SHIFT_S
var _shifting := 0.0
var _pause := 0.0


func fit(truck: bool) -> void:
	_tops = TRUCK_GEARS if truck else CAR_GEARS
	idle = TRUCK_IDLE if truck else CAR_IDLE
	red_line = TRUCK_RED_LINE if truck else CAR_RED_LINE
	_shift_s = TRUCK_SHIFT_S if truck else CAR_SHIFT_S
	reset()


func reset() -> void:
	gear = 1
	rpm = idle
	load = 0.0
	_shifting = 0.0
	_pause = 0.0


func is_shifting() -> bool:
	return _shifting > 0.0


## One step at `speed` m/s. `slide` (0 to 1) lets the driven wheels spin faster than the road, and
## the handbrake opens the clutch. Returns the pull, about 1 in the middle gears with the pedal down. O(1).
func advance(delta: float, speed: float, pedal: float, slide: float, handbrake: bool) -> float:
	_shifting = maxf(_shifting - delta, 0.0)
	_pause = maxf(_pause - delta, 0.0)
	var pace := absf(speed)
	# Backwards from a standstill the brake is the accelerator.
	var gas := maxf(pedal, 0.0) if speed > -0.1 else 0.0
	if speed < -0.1 or (pedal < 0.0 and speed <= 0.0):
		gear = 0
		gas = maxf(-pedal, 0.0)
	elif gear == 0:
		gear = 1
	_choose_gear(pace, gas, slide)
	var top := _top(gear)
	var turning := pace / top * red_line
	# The wheels spin in a slide under power.
	turning *= 1.0 + 0.22 * slide * gas
	if gear <= 1:
		turning = maxf(turning, idle + (red_line - idle) * CLUTCH_SHARE * gas)
	var rate := REV_RATE
	if handbrake and slide < 0.5:
		turning = idle + (red_line * 0.9 - idle) * gas
		rate = FREE_RATE
	rpm = lerpf(rpm, clampf(turning, idle, red_line), 1.0 - exp(-rate * delta))
	load = move_toward(load, 0.0 if is_shifting() else gas, delta * 7.0)
	if is_shifting():
		return 0.0
	var share := clampf(rpm / red_line, 0.0, 1.0)
	var pull := lerpf(FIRST_PULL, LAST_PULL, float(maxi(gear, 1) - 1) / (_tops.size() - 1))
	# Weak low down, strongest at two thirds of the revs.
	return load * pull * (1.0 - 1.1 * (share - 0.66) * (share - 0.66))


func _top(of: int) -> float:
	return _tops[maxi(of, 1) - 1]


func _choose_gear(pace: float, gas: float, slide: float) -> void:
	if gear < 1 or is_shifting() or _pause > 0.0:
		return
	var up_at := _top(gear) * lerpf(UP_SOFT, UP_HARD, gas)
	# A drift keeps its gear until the red line.
	if slide > 0.5:
		up_at = _top(gear) * UP_HARD
	if gear < _tops.size() and pace > up_at and (gas > 0.0 or slide < 0.5):
		_shift(gear + 1)
	elif gear > 1 and pace < _top(gear - 1) * lerpf(DOWN_SOFT, DOWN_HARD, gas):
		_shift(gear - 1)


func _shift(to: int) -> void:
	var up := to > gear
	gear = to
	_shifting = _shift_s
	_pause = _shift_s + SHIFT_PAUSE_S * (1.0 if up else 0.3)
	shifted.emit(up)

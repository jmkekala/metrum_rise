# SPDX-License-Identifier: GPL-3.0-or-later

## Counts a drift (docs/vehicles.md "Drifts"): points for every second the car slides, more the
## faster it goes and the further it points off its way. Drifts linked without a pause are one, and
## hitting something loses it.
extends RefCounted

## A drift ended well and earned `points`.
signal landed(points: int)

const FROM_SLIP := 0.17
const FROM_MPS := 6.0
## Points per second for a metre per second sideways.
const RATE := 12.0
# So long without sliding ends the drift, and a drift under this many points was only a slip.
const LINK_S := 0.9
const LEAST := 60
# Slid to a stop: it counts at once, before a passenger pays.
const STOPPED_MPS := 1.5

## The running drift's points.
var points := 0.0

var _rest_s := 0.0


func advance(delta: float, slip: float, speed: float) -> void:
	if speed > FROM_MPS and absf(slip) > FROM_SLIP:
		_rest_s = 0.0
		points += RATE * speed * sin(minf(absf(slip), PI * 0.5)) * delta
		return
	if points <= 0.0:
		return
	_rest_s += delta
	if _rest_s > LINK_S or absf(speed) < STOPPED_MPS:
		var earned := roundi(points)
		points = 0.0
		if earned >= LEAST:
			landed.emit(earned)


## The car hit something, or was put elsewhere.
func spoil() -> void:
	points = 0.0

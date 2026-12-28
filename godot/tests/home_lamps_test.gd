# SPDX-License-Identifier: GPL-3.0-or-later

## When a lamp is heard switched off: as the clock passes its hour, across midnight, the nearest alone,
## and never for a clock that was set or a house too far off.
extends SceneTree

const HomeSounds := preload("res://scripts/audio/home_sounds.gd")

var _failures := 0


func _init() -> void:
	var lamps := PackedVector4Array([Vector4(12, 2, 0, 23.5), Vector4(5, 2, 0, 23.5), Vector4(4, 2, 0, 24.2), Vector4(60, 2, 0, 25.0)])
	_expect(HomeSounds.lamp_out(lamps, 23.49, 23.51, Vector3.ZERO) == Vector3(5, 2, 0), "the nearest of two")
	_expect(not HomeSounds.lamp_out(lamps, 23.51, 23.53, Vector3.ZERO).is_finite(), "once")
	_expect(HomeSounds.lamp_out(lamps, 23.99, 24.21, Vector3.ZERO) == Vector3(4, 2, 0), "past midnight")
	_expect(not HomeSounds.lamp_out(lamps, 24.99, 25.01, Vector3.ZERO).is_finite(), "not from down the street")
	_expect(not HomeSounds.lamp_out(lamps, 22.0, 26.0, Vector3.ZERO).is_finite(), "not when the clock was set")
	quit(_failures)


func _expect(is_met: bool, what: String) -> void:
	if not is_met:
		_failures += 1
		push_error(what)

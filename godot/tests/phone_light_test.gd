# SPDX-License-Identifier: GPL-3.0-or-later

## The notification light: dark between glows, never abrupt, and out as soon as the news is seen.
extends SceneTree

const PhoneLight := preload("res://scripts/ui/phone_light.gd")

var _failures := 0


func _init() -> void:
	_expect(PhoneLight.glow(0.0) == 0.0 and PhoneLight.glow(PhoneLight.CYCLE_S * 0.9) == 0.0, "dark between glows")
	_expect(PhoneLight.glow(PhoneLight.CYCLE_S * PhoneLight.GLOW * 0.5) > 0.99, "full in the middle")
	var most := 0.0
	for i in 200:
		most = maxf(most, absf(PhoneLight.glow(i / 60.0 + 1.0 / 60.0) - PhoneLight.glow(i / 60.0)))
	_expect(most < 0.05, "it fades, no blink: %.3f a frame" % most)
	var light := PhoneLight.new()
	light.is_on = func() -> bool: return true
	light._process(0.5)
	_expect(light._lit_s > 0.0, "on")
	light.is_on = func() -> bool: return false
	light._process(0.5)
	_expect(light._lit_s == 0.0, "and out")
	light.free()
	quit(_failures)


func _expect(is_met: bool, what: String) -> void:
	if not is_met:
		_failures += 1
		push_error(what)

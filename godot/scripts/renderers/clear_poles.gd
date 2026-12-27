# SPDX-License-Identifier: GPL-3.0-or-later

## Keeps street lights and road signs out of the yards' entrances (`ROAD-60`). A road chunk places
## them from the road alone and is not made again when a building appears, so this holds each
## chunk's poles against the published ground in turn and draws one that stands in an entrance a
## little further along its kerb. Rust checks them in the background (`PoleClearer`). A pole goes back
## when the yard goes.
extends Node

const RoadSigns := preload("res://scripts/renderers/road_signs.gd")
const StreetLights := preload("res://scripts/renderers/street_lights.gd")
# One chunk each time; one whose ground has not changed costs nothing.
const EVERY_S := 0.1

var simulation_node: Node
var street_lights: StreetLights
var road_signs: RoadSigns
# Each chunk's lights and signs where its road put them, by key.
var _lights: Dictionary = {}
var _signs: Dictionary = {}
var _next: Array = []
# Chunks whose poles came anew since their last check.
var _fresh: Dictionary = {}
var _clearer: PoleClearer
var _waited_s := 0.0

## Takes chunk `key`'s lights as the road gives them, as they are drawn.
func lights_given(key: Vector2i, lights: PackedFloat32Array) -> void:
	_lights[key] = lights
	_fresh[key] = true

## Takes chunk `key`'s signs as the road gives them, as they are drawn.
func signs_given(key: Vector2i, signs: PackedFloat32Array) -> void:
	_signs[key] = signs
	_fresh[key] = true

func remove_chunk(key: Vector2i) -> void:
	_lights.erase(key)
	_signs.erase(key)
	_fresh.erase(key)

func clear() -> void:
	_lights.clear()
	_signs.clear()
	_next.clear()
	_fresh.clear()

func _process(delta: float) -> void:
	_waited_s += delta
	if _waited_s < EVERY_S:
		return
	_waited_s = 0.0
	if _clearer == null:
		_clearer = simulation_node.get_pole_clearer()
	var found: Array = _clearer.take()
	if not found.is_empty() and not _fresh.has(found[0]):
		_draw(found[0], found[1], found[2])
	if not _fresh.is_empty():
		_check(_fresh.keys()[0])
		return
	if _next.is_empty():
		_next = _lights.keys()
		for key: Vector2i in _signs:
			if not _lights.has(key):
				_next.append(key)
	while not _next.is_empty() and not _check(_next.pop_back()):
		pass

func _check(key: Vector2i) -> bool:
	var drawn: Dictionary = street_lights.poses if street_lights.poses.has(key) else road_signs.poses
	if not drawn.has(key):
		_fresh.erase(key)
		return false
	var started := _clearer.check(key, drawn[key][0], _lights.get(key, PackedFloat32Array()),
		_signs.get(key, PackedFloat32Array()), _fresh.has(key))
	if started:
		_fresh.erase(key)
	return started

func _draw(key: Vector2i, lights: PackedFloat32Array, signs: PackedFloat32Array) -> void:
	if street_lights.poses.has(key) and lights != street_lights.poses[key][1]:
		if street_lights.is_building(key):
			_fresh[key] = true
			return
		street_lights.set_chunk(key, street_lights.poses[key][0], lights)
	if road_signs.poses.has(key) and signs != road_signs.poses[key][1]:
		road_signs.set_chunk(key, road_signs.poses[key][0], signs)

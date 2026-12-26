# SPDX-License-Identifier: GPL-3.0-or-later

## A coffin thrown out of the hearse by a crash (docs/vehicles.md "The hearse"): it slides off the deck, drops
## to the street and slides on until it lies still. hearse_round.gd throws it, bearer_crew.gd draws it.
extends RefCounted

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const Facts := preload("res://scripts/tools/hearse_facts.gd")

const GRAVITY := 9.81
# What the rollers of the deck and the street take off its pace, m/s2.
const DECK_DRAG := 0.4
const STREET_DRAG := 3.2
# Its middle past the deck's edge by so much, it tips over it.
const EDGE_Z := 2.80
const TIP_RATE := 1.6
# It hits walls with two circles, one near each end.
const RADIUS_M := 0.36
const END_M := 0.72
const BOUNCE := 0.25
const STEP_S := 1.0 / 60.0

## Its underside's middle, foremost end at -Z.
var at := Transform3D.IDENTITY

var _simulation: Node
var _obstacles: DriveObstacles
var _hearse := Transform3D.IDENTITY
var _velocity := Vector3.ZERO
var _spin := 0.0
var _yaw := 0.0
var _tilt := 0.0
var _is_on_deck := true


## Thrown backwards at `mps` out of the hearse at `hearse`, a little to a side by `spin`, rad/s.
func _init(simulation: Node, obstacles: DriveObstacles, hearse: Transform3D, mps: float, spin: float) -> void:
	_simulation = simulation
	_obstacles = obstacles
	_hearse = hearse
	_velocity = hearse.basis.z.normalized() * mps
	_spin = spin
	_yaw = hearse.basis.get_euler().y
	at = hearse * Transform3D(Basis.IDENTITY, Facts.COFFIN_REST)


func is_still() -> bool:
	return not _is_on_deck and _velocity == Vector3.ZERO and _tilt == 0.0


func advance(delta: float) -> void:
	var steps := maxi(ceili(delta / STEP_S), 1)
	for i in steps:
		_step(delta / steps)


func _step(delta: float) -> void:
	if is_still():
		return
	var place := at.origin + _velocity * delta
	if _is_on_deck:
		_velocity = _velocity.move_toward(Vector3.ZERO, DECK_DRAG * delta)
		_is_on_deck = (_hearse.affine_inverse() * place).z < EDGE_Z
		at.origin = place
		return
	var ground := maxf(DriveGround.height(_simulation, Vector2(place.x, place.z), at.origin.y),
		_obstacles.roof_below(Vector3(place.x, at.origin.y + 0.2, place.z)))
	var flat := Vector2(_velocity.x, _velocity.z)
	var falls := _velocity.y - GRAVITY * delta
	if place.y + falls * delta <= ground:
		place.y = ground
		falls = 0.0
		flat = flat.move_toward(Vector2.ZERO, STREET_DRAG * delta)
		_tilt = move_toward(_tilt, 0.0, TIP_RATE * 2.0 * delta)
	else:
		place.y += falls * delta
		_tilt = move_toward(_tilt, 0.35, TIP_RATE * delta)
	_yaw += _spin * delta * minf(flat.length() / 3.0, 1.0)
	var along := Vector2(sin(_yaw), cos(_yaw)) * END_M
	for end: Vector2 in [along, -along]:
		var hit := _obstacles.hit(Vector2(place.x, place.z) + end, RADIUS_M, place.y)
		if hit.is_empty():
			continue
		var normal: Vector2 = hit["normal"]
		place += Vector3(normal.x, 0.0, normal.y) * float(hit["depth"])
		var into := flat.dot(normal)
		if into < 0.0:
			flat -= normal * into * (1.0 + BOUNCE)
	_velocity = Vector3(flat.x, falls, flat.y)
	# The end that left the deck first is the lower one until it lies.
	at = Transform3D(Basis(Vector3.UP, _yaw) * Basis(Vector3.RIGHT, _tilt), place)

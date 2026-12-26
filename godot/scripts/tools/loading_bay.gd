# SPDX-License-Identifier: GPL-3.0-or-later

## Where a machine takes a stretcher in through its rear doors (docs/vehicles.md "The medics"): the
## ambulance's and the helicopter's. In the machine's own frame, its nose at -z, its ground at y 0.
extends RefCounted

const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")

## Half the room the stretcher and those beside it need on the way out.
const ROOM_M := 0.45

## The machine as it stands.
var at := Transform3D.IDENTITY
## The floor's height and its rear edge.
var deck_m := 0.0
var lip_z := 0.0
## Where the stretcher stands inside, and how near its middle the medics do.
var middle := Vector3.ZERO
var reach_m := 1.0
## How far a medic bends inside and in the doorway, and then under what is over the way out until
## `clear_z`, radians.
var bow_inside := 0.0
var bow_under := 0.0
var clear_z := 0.0
## The way out on the right side after the rear edge, to where the way on foot begins.
var out := PackedVector3Array()
## The corners that those who find no way walk round; none where they need a way.
var corner := Vector2.ZERO
var nose := Vector2.ZERO


static func ambulance(where: Transform3D) -> RefCounted:
	var bay := new()
	bay.at = where
	bay.deck_m = 0.62
	bay.lip_z = 3.0
	bay.middle = Vector3(0.12, 0.0, 1.05)
	bay.reach_m = 1.15
	bay.bow_inside = 0.62
	bay.out = PackedVector3Array([Vector3(0.12, 0.0, 6.4)])
	bay.corner = Vector2(2.3, 5.6)
	bay.nose = Vector2(2.1, -4.0)
	return bay


## Straight out behind; the bearers stay on the ground (bearer_crew.gd).
static func hearse(where: Transform3D) -> RefCounted:
	var bay := new()
	bay.at = where
	bay.deck_m = 0.66
	bay.lip_z = 2.80
	bay.middle = Vector3(0.0, 0.0, 1.45)
	bay.out = PackedVector3Array([Vector3(0.0, 0.0, 6.8)])
	bay.corner = Vector2(2.1, 5.6)
	bay.nose = Vector2(2.0, -3.6)
	return bay


## Under the boom, then out to the side before the tail rotor.
static func helicopter(where: Transform3D) -> RefCounted:
	var bay := new()
	bay.at = where
	bay.deck_m = 0.79
	bay.lip_z = 1.72
	bay.middle = Vector3(-0.41, 0.0, 0.12)
	bay.reach_m = 1.08
	bay.bow_inside = 1.4
	bay.bow_under = 0.7
	bay.clear_z = 6.0
	bay.out = PackedVector3Array([Vector3(-0.41, 0.0, 3.2), Vector3(0.6, 0.0, 4.1), Vector3(3.3, 0.0, 4.5)])
	return bay


## Where ways on foot begin, on the ground.
func doors() -> PackedVector3Array:
	if out.size() == 1:
		return PackedVector3Array([at * out[0]])
	return PackedVector3Array([at * _mirrored(out[-1]), at * out[-1]])


## Those of doors() that nothing stands in the way to, from the rear edge on. Traffic drives on by itself.
func open_doors(obstacles: DriveObstacles) -> PackedVector3Array:
	return PackedVector3Array(Array(doors()).filter(func(door: Vector3) -> bool: return _is_open(obstacles, way_out(door))))


static func _is_open(obstacles: DriveObstacles, line: PackedVector3Array) -> bool:
	for i in range(2, line.size()):
		var steps := ceili(line[i - 1].distance_to(line[i]) / (ROOM_M * 0.6))
		for step in range(1, steps + 1):
			var place := line[i - 1].lerp(line[i], float(step) / steps)
			var contact := obstacles.hit(Vector2(place.x, place.z), ROOM_M, place.y)
			if not contact.is_empty() and not contact.shape.is_car:
				return false
	return true


## From the stretcher's place to doors()' nearest to `to`.
func way_out(to: Vector3) -> PackedVector3Array:
	var left := out.size() > 1 and (at.affine_inverse() * to).x < 0.0
	var line := PackedVector3Array([at * middle, at * Vector3(middle.x, 0.0, lip_z)])
	for i in out.size():
		# The first point is still in line with the bay.
		line.append(at * (_mirrored(out[i]) if left and i > 0 else out[i]))
	return line


## How far behind the machine's middle `where` is, over its floor or in line with it; INF beside it.
func behind(where: Vector3) -> float:
	var place := at.affine_inverse() * where
	return place.z if absf(place.x) < 1.1 and place.z > -1.6 and place.z < 7.0 else INF


## Whether the stretcher at `where` still has someone in the doorway.
func is_in_doorway(where: Vector3) -> bool:
	return behind(where) < lip_z + 2.2


## How high the medics stand at `z` over the ground, and how far they bend there.
func step_up(z: float) -> float:
	return deck_m * (1.0 - smoothstep(lip_z, lip_z + 0.5, z))


func bow(z: float) -> float:
	return lerpf(bow_inside, bow_under if z < clear_z else 0.0, smoothstep(lip_z + 0.35, lip_z + 1.0, z))


## The corners between `from` and the place behind it that keep clear of its sides.
func round_it(from: Vector3) -> PackedVector3Array:
	var place := at.affine_inverse() * from
	var corners := PackedVector3Array()
	if corner == Vector2.ZERO or place.z > corner.y:
		return corners
	var side := -1.0 if place.x < 0.0 else 1.0
	if place.z < nose.y and absf(place.x) < nose.x:
		corners.append(at * Vector3(nose.x * side, 0.0, nose.y))
	corners.append(at * Vector3(corner.x * side, 0.0, corner.y))
	return corners


static func _mirrored(point: Vector3) -> Vector3:
	return Vector3(-point.x, point.y, point.z)

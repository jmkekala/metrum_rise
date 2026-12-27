# SPDX-License-Identifier: GPL-3.0-or-later
## The machine of the car wash `upkeep:building.government.autopesu`. Metres in the lot's frame: the
## middle of the lot on the yard, +Z to the street, +X to the right seen from the bay. A car drives in
## nose first, along -Z, and backs out.
##
## The building renderer draws the machine as the asset's second mesh part, standing parked: at the
## back, the door open. The same file holds each piece as a node about its own axis. Whoever moves it
## loads MACHINE_FILE, moves the nodes, and meanwhile gives every surface of the first tier of part
## MACHINE_PART (BuildingLods.meshes) a material that draws nothing, then the old ones back.
extends RefCounted

const ASSET_ID := "upkeep:building.government.autopesu"
const MACHINE_PART := 1
const MACHINE_FILE := "autopesu_machine_lod0.glb"

## Nodes under the root: the gantry with its three brushes as children, and the door.
const GANTRY := "gantry"
const BRUSH_LEFT := "brush_left"
const BRUSH_RIGHT := "brush_right"
const BRUSH_TOP := "brush_top"
const DOOR_CURTAIN := "door_curtain"
const DOOR_BAR := "door_bar"

## The gantry runs along Z on its rails: parked at the back, and as far as it goes to the street, where
## the upright brushes stand behind the tail of a car up to 6 m long.
const GANTRY_X_M := 4.0
const GANTRY_PARKED_Z_M := -11.7
const GANTRY_FRONT_Z_M := -3.75
## Between the gantry's legs.
const GANTRY_CLEAR_M := 2.72

## Upright brushes, from the gantry: they turn about Y and slide along X, from +-SIDE_OPEN_M beside the
## car to the middle, in front of the nose or behind the tail.
const SIDE_OPEN_M := 1.74
const SIDE_CLOSED_M := 0.42
const SIDE_Z_M := 0.62
const SIDE_RADIUS_M := 0.42
const SIDE_SPAN_Y_M := Vector2(0.22, 2.95)

## The brush across, from the gantry: it turns about X and moves up and down, parked at the top.
const TOP_Z_M := -0.22
const TOP_PARKED_Y_M := 3.12
const TOP_LOWEST_Y_M := 0.75
const TOP_RADIUS_M := 0.38
const TOP_WIDTH_M := 2.48

## Water nozzles on the inner face of each leg, from the gantry: X mirrored, spraying to the middle.
const NOZZLE_X_M := 1.31
const NOZZLE_Z_M := 0.045
const NOZZLE_HEIGHTS_M: Array[float] = [0.7, 1.15, 1.6, 2.05, 2.5, 2.95]

## The roll-up door: the curtain is one metre long and hangs from its origin, so scale.y is its length;
## the bar hangs at its end, origin at the bar's foot.
const DOOR_TOP := Vector3(4.0, 3.7, -2.26)
const DOOR_OPEN_M := 0.04
const DOOR_SHUT_M := 3.57
const DOOR_BAR_M := 0.11
const DOOR_WIDTH_M := 3.8

## Where the car stops: its nose, heading -Z. The middle of the bay's floor and its clear size along X and Z
## in front of the parked gantry.
const NOSE_STOP := Vector3(4.0, 0.02, -9.6)
const BAY_MIDDLE := Vector3(4.0, 0.02, -6.4)
const BAY_SIZE_M := Vector2(5.0, 8.4)
const WAIT_AT := Vector3(4.0, 0.0, 1.2)
const PAY_POST := Vector3(1.12, 1.2, 1.2)


## `door` 0 open to 1 shut.
static func pose_door(curtain: Node3D, bar: Node3D, door: float) -> void:
	var length := lerpf(DOOR_OPEN_M, DOOR_SHUT_M, clampf(door, 0.0, 1.0))
	curtain.position = DOOR_TOP
	curtain.scale = Vector3(1.0, length, 1.0)
	bar.position = DOOR_TOP - Vector3(0.0, length + DOOR_BAR_M, 0.0)

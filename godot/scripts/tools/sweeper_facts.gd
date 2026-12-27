# SPDX-License-Identifier: GPL-3.0-or-later
## Where the street sweeper `upkeep:vehicle.utility.katuharja` works, measured on its close-up
## (docs/vehicles.md "Street sweeper"). Metres in the drawn frame: the car's middle on the ground, nose
## at -Z, the driver's left at -X. The left one of a pair comes first.
extends RefCounted

const LOOK_ID := "upkeep:vehicle.utility.katuharja"

## The disc brushes' middles, and how far their bristles reach on the ground from the point below.
const BRUSHES: Array[Vector3] = [Vector3(-0.475, 0.285, -1.846), Vector3(0.475, 0.285, -1.846)]
const BRUSH_RADIUS_M := 0.45
## What to pass to VehicleResources.spin_brushes() when not sweeping.
const BRUSH_LIFT_M := 0.2

## Two water nozzles in front of each brush; they spray down and forward.
const NOZZLES: Array[Vector3] = [
	Vector3(-0.57, 0.345, -2.146), Vector3(-0.42, 0.345, -2.146),
	Vector3(0.42, 0.345, -2.146), Vector3(0.57, 0.345, -2.146)]

## The suction mouth between the axles: its middle at the ground, and its size along X and Z.
const MOUTH := Vector3(0.0, 0.01, 0.474)
const MOUTH_SIZE_M := Vector2(0.8, 0.4)

const BEACON := Vector3(-0.4, 2.03, -0.246)

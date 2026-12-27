# SPDX-License-Identifier: GPL-3.0-or-later

## Where the hearse `vehicles:vehicle.utility.hearse` is worked on, measured on its close-up, and how
## its bearers hold a coffin (docs/vehicles.md "The hearse"). Metres in the drawn frame: the hearse's middle on
## the ground, nose at -Z, the driver's left at -X.
extends RefCounted

const DriverSeat := preload("res://scripts/tools/driver_seat.gd")

const LOOK_ID := "vehicles:vehicle.utility.hearse"

## The tailgate's axle, y and z, and how far it turns up, radians.
const TAILGATE_AXLE := Vector2(1.80, 2.50)
const TAILGATE_TURN := 1.693
## The front doors as driver_seat.gd has a way in: the driver's, and the one beside them.
const DRIVER := {"clip": "board_left", "takes_s": 1.5, "hinge": Vector2(-0.915, -1.455), "seat": Vector2(-0.36, -0.52), "start": Vector2(-0.80, 0.12)}
const PARTNER := {"clip": "board", "takes_s": 1.5, "hinge": Vector2(0.915, -1.455), "seat": Vector2(0.36, -0.52), "start": Vector2(0.80, 0.12)}
const SIZE := Vector2(1.90, 5.80)
## The coffin's underside at rest on the rollers, and its middle there.
const COFFIN_REST := Vector3(0.0, 0.678, 1.45)
## Half its length with its bars.
const COFFIN_HALF_M := 1.13
## Carried: its underside over the ground, and how far before and behind its middle the bearers walk.
const CARRIED_M := 0.53
const AHEAD_M := 1.42
const BEHIND_M := 1.49
## The ground nobody walks on while it stands there.
const GROUND := Rect2(-1.35, -3.4, 2.7, 6.9)

# SPDX-License-Identifier: GPL-3.0-or-later

## Where the garbage truck `upkeep:vehicle.utility.garbage_truck_18t` works, measured on its close-up
## (docs/vehicles.md "Garbage collection"). Metres in the drawn frame: the truck's middle on the
## ground, nose at -Z, the driver's left at -X.
extends RefCounted

const LOOK_ID := "upkeep:vehicle.utility.garbage_truck_18t"

## The axles of the tailgate and of the lifter on it, as driven_doors.gdshaderinc has them.
const TAILGATE_AXLE := Vector3(0.0, 3.46, 2.36)
const LIFTER_AXLE := Vector3(0.0, 1.38, 3.80)
## How far each turns up, radians.
const LIFTER_TURN := 2.304
const TAILGATE_TURN := 1.45
## Where bins hang on the lowered lifter, their fronts to the truck: a small one either side, a big one.
const SMALL_HANGS := Vector3(0.45, 0.077, 4.312)
const BIG_HANGS := Vector3(0.0, 0.0, 4.358)
## A lid's hinge in its bin's own frame, and how far and from which turn of the lifter it falls open.
const SMALL_HINGE := Vector3(0.0, 1.0, -0.374)
const BIG_HINGE := Vector3(0.0, 1.105, -0.385)
const LID_TURN := 0.61
const LID_FROM := 1.745
## The right cab door's hinge as taxi_seat.gd has hinges.
const CAB_HINGES := Vector4(0.0, 0.0, 1.145, -3.6)
## The shed's door: its hinge, and where one stands before it, in the shed's own frame.
const SHED_HINGE := Vector3(-0.56, 0.0, 2.57)
const SHED_FRONT := Vector3(0.0, 0.0, 4.0)
const SHED_SILL := Vector3(0.0, 0.03, 2.3)
const SHED := Rect2(-2.2, -2.8, 4.4, 5.6)

## The ground nobody walks on while it stands there.
const TRUCK := Rect2(-1.6, -4.3, 3.2, 8.6)
const REAR_Z := 4.0
## Behind it: where a way on foot ends, where whoever hangs a bin stands, and where they wait.
const BEHIND_Z := 6.3
const HANGS_FROM_Z := 5.1
const WAITS_Z := 5.9

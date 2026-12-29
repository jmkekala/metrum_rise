# SPDX-License-Identifier: GPL-3.0-or-later

## Where something the player steers can stand: shared by the car, the walker and the helicopter
## (docs/vehicles.md "Drive mode"). Every function is O(1) reads of the published surface.
##
## Rust methods called: get_surface_below(), get_walked_surface(), get_camera_water_surface_at(),
## get_terrain_world_size()
extends RefCounted

# A surface this far above is a deck or a hillside overhead, not a kerb to climb.
const STEP_UP_M := 1.0
# How near the map's edge anything gets.
const EDGE_M := 5.0


## The surface to stand on at `at`: the top one, or, where that is overhead (a deck, a tunnel's
## hill), the first one below its roof. `from_y` itself when none answers.
static func height(simulation: Node, at: Vector2, from_y: float) -> float:
	var y: float = simulation.get_surface_below(at, from_y + STEP_UP_M)
	return y if is_finite(y) else from_y


## What someone on foot stands on at `at`: `x` as height(), with the steps before a door on it, and
## `y` the steps' part of it.
static func walked(simulation: Node, at: Vector2, from_y: float) -> Vector2:
	var found: Vector2 = simulation.get_walked_surface(at, from_y + STEP_UP_M)
	return found if is_finite(found.x) else Vector2(from_y, 0.0)


## Whether something `reach` wide at `at` is in the rock round a tunnel or behind a road's wall.
static func in_rock(simulation: Node, at: Vector2, from_y: float, reach: float) -> bool:
	# All round, whichever way it points: a turn along the wall must not put it in the rock.
	for k in 8:
		var point := at + Vector2.from_angle(k * TAU / 8.0) * reach
		if is_nan(simulation.get_surface_below(point, from_y + STEP_UP_M)):
			return true
	return false


## The way nearest to `step` that `is_free` allows, tried further and further aside; zero for none.
static func way_past(step: Vector2, is_free: Callable) -> Vector2:
	for turned in [0.0, 0.1, -0.1, 0.3, -0.3, 0.6, -0.6, 1.0, -1.0, 1.4, -1.4]:
		var way: Vector2 = step.rotated(turned)
		if is_free.call(way):
			return way
	return Vector2.ZERO



## Whether a step from inside the map to `next` leaves it.
static func leaves_map(simulation: Node, next: Vector2, step: Vector2) -> bool:
	# Only outward: a road that enters the map starts on its edge.
	var half: Vector2 = simulation.get_terrain_world_size() * 0.5 - Vector2.ONE * EDGE_M
	return (absf(next.x) > half.x and next.x * step.x > 0.0) \
		or (absf(next.y) > half.y and next.y * step.y > 0.0)

# SPDX-License-Identifier: GPL-3.0-or-later

## Stranded-walker junction highlight (`ROAD-74`): the gridlock display's poll and rings, read from
## Rust's stranded-walker report (`get_stranded_walkers_report`): the junctions where walkers wait
## with no route home. Rust decides who is stranded and where; the city's phone tells how many.
extends "res://scripts/renderers/gridlock_display.gd"

const STRANDED_RING_COLOR := Color(0.25, 0.65, 1.0, 0.95)

func _init() -> void:
	ring_color = STRANDED_RING_COLOR

func read_report() -> Dictionary:
	return simulation_node.get_stranded_walkers_report()

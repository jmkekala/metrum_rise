# SPDX-License-Identifier: GPL-3.0-or-later

## The city's two daily warnings about its dead (`ECON-74`, `docs/economy.md#cemeteries-econ-74`):
## yesterday's burials outside the city for want of a free grave, and those of bodies no hearse
## fetched, in the lines of `daily_notice.gd`. Rust gives a city without a cemetery nothing to show.
##
## Rust methods called: get_burial_warnings()
extends "res://scripts/ui/daily_notice.gd"

func _read() -> Dictionary:
	return simulation_node.get_burial_warnings()

func _lines(warnings: Dictionary) -> PackedStringArray:
	var no_grave := int(warnings.get("no_grave", 0))
	var not_fetched := int(warnings.get("not_fetched", 0))
	return PackedStringArray([
		"" if no_grave == 0 else
		"No free graves: %d of yesterday's dead %s buried outside the city. Build a churchyard." % [no_grave, _were(no_grave)],
		"" if not_fetched == 0 else
		"The hearses cannot keep up: %d of the dead %s not fetched in time yesterday and %s buried outside the city." % [
			not_fetched, _were(not_fetched), _were(not_fetched)],
	])

func _were(count: int) -> String:
	return "was" if count == 1 else "were"

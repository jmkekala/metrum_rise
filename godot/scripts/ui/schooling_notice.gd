# SPDX-License-Identifier: GPL-3.0-or-later

## The city's two daily warnings about schooling (`ECON-78`, `docs/economy.md#schools-econ-78`):
## children without a school place, and open jobs whose schooling no adult without a job has, in
## the lines of `daily_notice.gd` under the burial notice's. Rust keeps the first from a young
## town without a school.
##
## Rust methods called: get_schooling_warnings()
extends "res://scripts/ui/daily_notice.gd"

func _first_row() -> int:
	return 5

func _read() -> Dictionary:
	return simulation_node.get_schooling_warnings()

func _lines(warnings: Dictionary) -> PackedStringArray:
	var children := int(warnings.get("children", 0))
	var jobs := int(warnings.get("jobs", 0))
	return PackedStringArray([
		"" if children == 0 else "%s no school place. Build a school." % (
			"1 child has" if children == 1 else "%d children have" % children),
		"" if jobs == 0 else "%s schooling that no jobless adult has." % (
			"1 job needs" if jobs == 1 else "%d jobs need" % jobs),
	])

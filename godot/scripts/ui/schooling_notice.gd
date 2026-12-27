# SPDX-License-Identifier: GPL-3.0-or-later

## The city's daily warning about schooling (`ECON-78`, `docs/economy.md#schools-econ-78`):
## children without a school place, in a line of `daily_notice.gd`. Rust keeps it from a young town
## without a school. The open jobs nobody is schooled for stand on the education page alone.
##
## Rust methods called: get_schooling_warnings()
extends "res://scripts/ui/daily_notice.gd"

func _read() -> Dictionary:
	return {"children": simulation_node.get_schooling_warnings().get("children", 0)}

func _lines(warnings: Dictionary) -> PackedStringArray:
	var children := int(warnings.get("children", 0))
	return PackedStringArray([
		"" if children == 0 else "%s no school place. Build a school." % (
			"1 child has" if children == 1 else "%d children have" % children),
		"",
	])

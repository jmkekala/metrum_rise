# SPDX-License-Identifier: GPL-3.0-or-later

## The Zoning palette: the paint tool's controls alone (`PARCEL-12`, round p12-X1,
## `docs/parcels.md` section 22): Street, Block, the eleven values and the status line, in one
## shell. The paint is the Zoning tool itself, so the palette holds no tool tile, no zone-type
## tiles, no profile row and no options.
extends VBoxContainer

const HudIcons = preload("res://scripts/ui/hud_icons.gd")

## The paint's controls; null until `attach` gives them their tool.
var paint_controls: HBoxContainer

func build() -> void:
	size_flags_horizontal = Control.SIZE_SHRINK_CENTER

## Builds the paint's controls for `paint_tool` and shows them in the palette's shell. Call before
## the palette enters the tree: the controls read Rust's tiles when they enter it.
func attach(paint_tool: Node3D) -> void:
	paint_controls = preload("res://scripts/ui/paint_controls.gd").new()
	paint_controls.paint_tool = paint_tool
	add_child(HudIcons.shell(paint_controls))

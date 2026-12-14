# SPDX-License-Identifier: GPL-3.0-or-later

## Land uses without stock (`TOOLS-32`; ported onto the paint's value tiles by `PARCEL-12`, round
## p12-X1): Rust names the profiles the enabled packs have a building for and flags each value of
## `paint_values` `stocked` or not, the Zoning palette's value tiles grey the unstocked ones and
## keep Rust's tooltips, and the new-game dialog's world-free check agrees with a loaded
## simulation.
extends SceneTree

const TestPacks := preload("res://tests/test_packs.gd")
const PaintControls := preload("res://scripts/ui/paint_controls.gd")
const PaintTool := preload("res://scripts/tools/paint_tool.gd")
const HudIcons := preload("res://scripts/ui/hud_icons.gd")
const NewGameDialog := preload("res://scripts/ui/new_game_dialog.gd")
const ModPackConfig := preload("res://scripts/core/mod_pack_config.gd")

var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	var mods := TestPacks.mods_root()
	# The frozen test pack (`TOOLS-57`) has low and medium density homes and no high density
	# ones; the parking pack has no building for a zone.
	var with_buildings := PackedStringArray(["kuopio-test", "parking"])
	var without := PackedStringArray(["parking"])
	_expect(SimulationNode.enabled_packs_stock_zones(mods, with_buildings), "the test pack stocks a zone")
	_expect(not SimulationNode.enabled_packs_stock_zones(mods, without), "the parking pack stocks no zone")
	_expect(not SimulationNode.enabled_packs_stock_zones(mods, PackedStringArray()), "no pack stocks no zone")

	var simulation := SimulationNode.new()
	root.add_child(simulation)
	var ids := {}
	for profile in simulation.get_zone_profiles():
		ids[str(profile["id"])] = int(profile["runtime_id"])
	var low: int = ids.get("res_low_housing", 0)
	var high: int = ids.get("res_high_housing", 0)
	_expect(low != 0 and high != 0, "the shipped residential profiles exist")
	simulation.load_asset_packs(mods, without)
	_expect(simulation.get_stocked_zone_profile_ids().is_empty(), "a load without buildings stocks no profile")
	_expect(simulation.load_asset_packs(mods, with_buildings).is_empty(), "the test packs load cleanly")
	var stocked: PackedInt32Array = simulation.get_stocked_zone_profile_ids()
	_expect(low in stocked, "the test pack stocks residential low")
	_expect(not (high in stocked), "the test pack leaves residential high empty")

	# The paint's value tiles for the test pack: a stocked land use keeps its colour, an unstocked
	# one is greyed, and both stay selectable with Rust's tooltips.
	var tool: Node3D = PaintTool.new()
	tool.simulation_node = simulation
	root.add_child(tool)
	var controls: HBoxContainer = PaintControls.new()
	controls.paint_tool = tool
	root.add_child(controls)
	var stocked_codes: Array[int] = []
	var empty_codes: Array[int] = []
	for entry in simulation.paint_values():
		if bool(entry["zones"]):
			(stocked_codes if bool(entry["stocked"]) else empty_codes).append(int(entry["code"]))
	_expect(not stocked_codes.is_empty() and not empty_codes.is_empty(), "the test pack stocks some land uses and not others: %s, %s" % [stocked_codes, empty_codes])
	for entry in simulation.paint_values():
		var tile: Button = controls.value_tile(int(entry["code"]))
		var ink: Color = tile.get_node(NodePath(HudIcons.FEEDBACK)).ink
		var greyed := bool(entry["zones"]) and not bool(entry["stocked"])
		_expect((ink == PaintControls.NO_STOCK_INK) == greyed, "value %d's tile is greyed only without stock" % int(entry["code"]))
		_expect(tile.tooltip_text == str(entry["tooltip"]) and not tile.disabled, "value %d's tile keeps Rust's tooltip and stays selectable" % int(entry["code"]))
	if not stocked_codes.is_empty() and not empty_codes.is_empty():
		_expect(controls.value_tile(empty_codes[0]).tooltip_text != controls.value_tile(stocked_codes[0]).tooltip_text, "the unstocked tile's tooltip says it has no buildings")

	var dialog: Window = NewGameDialog.new()
	root.add_child(dialog)
	await process_frame
	dialog.popup_for_world("world.sqlite")
	await process_frame
	var expected := not SimulationNode.enabled_packs_stock_zones(
		ProjectSettings.globalize_path(NewGameDialog.MODS_DIR), PackedStringArray(ModPackConfig.load_enabled_pack_ids()))
	_expect(dialog.visible and dialog._pack_notice.visible == expected, "the dialog's notice follows the enabled packs")

	dialog.free()
	controls.free()
	tool.free()
	simulation.free()
	if _failures == 0:
		print("zoning_stock_test: PASS")
	quit(0 if _failures == 0 else 1)

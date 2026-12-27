# SPDX-License-Identifier: GPL-3.0-or-later

## The stills tool's load (`TOOLS-81`, docs/agent_tools.md "Stills"), headless, on a blank world's
## save: the bins and sheds and the dirt on the streets are there after every load, whether or not
## the input manager, which makes them in its first frame and is stopped by the tool, ran a frame
## before the stop. The first load of a launch may see none; each later load sees one.
extends "res://scripts/benchmarks/stills_capture.gd"

const ModPackConfig := preload("res://scripts/core/mod_pack_config.gd")

var _failures := 0

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _initialize() -> void:
	# The forest floor plays no part here.
	OS.set_environment("METRUM_NO_UNDERSTORY_FLOOR", "1")
	call_deferred("_run")

func _run() -> void:
	var packs := ModPackConfig.load_enabled_pack_ids()
	var save := ProjectSettings.globalize_path("user://stills_streets_test.sqlite")
	_job = {"packs": packs, "load_frames": 2}
	await _write_save(save)
	# Between the physics step and the frame signal: the scene's nodes run no frame before the
	# load, as at a launch's start.
	await physics_frame
	await _check_load("a load before the first frame", save)
	# From the frame signal: the nodes run a frame before the load, as after an earlier save.
	await process_frame
	await _check_load("a load after a frame", save)
	ModPackConfig.save_enabled_pack_ids(packs)
	print("Stills streets tests: %d failures" % _failures)
	quit(0 if _failures == 0 else 1)

func _write_save(path: String) -> void:
	var sim := SimulationNode.new()
	root.add_child(sim)
	_expect(sim.create_blank_world(4096.0, 4096.0, 8.0, 0.0), "the blank world must load")
	_expect(sim.save_game(path), "the blank world must save")
	sim.free()

func _check_load(what: String, save: String) -> void:
	_expect(await _load(save, false, {}, {}), "%s: the save must load" % what)
	var mode: Node = _scene.get_node("InputManager/DriveMode")
	var bins := mode.get_node_or_null("GarbageBins")
	var streets := mode.get_node_or_null("StreetSweeper")
	_expect(bins != null and bins.is_processing(), "%s: the bins and sheds are drawn" % what)
	_expect(streets != null and streets.dirt > 0.0, "%s: the streets have their dirt" % what)
	await _free_scene()

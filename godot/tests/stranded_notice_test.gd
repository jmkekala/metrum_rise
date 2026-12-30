# SPDX-License-Identifier: GPL-3.0-or-later

## The stranded-walker notice and highlight (`ROAD-74`): the game scene shows nothing on
## an empty world, and on the stranded block fixture (`METRUM_STRANDED_FIXTURE`, written by the
## Rust recorder `record_stranded_walkers_fixture`) the real SimulationNode's report names the
## two corners where five walkers wait, the display rings both and the phone's row counts them.
## METRUM_STRANDED_SCREENSHOT, when set on a rendered run, saves the view.
extends SceneTree

# Real time the display is given to show the loaded report (the load may still hold the core).
const TIMEOUT_MS := 60000
const ToDo := preload("res://scripts/ui/city_to_do.gd")

var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	var fixture := OS.get_environment("METRUM_STRANDED_FIXTURE")
	_expect(FileAccess.file_exists(fixture), "METRUM_STRANDED_FIXTURE must name the stranded block save, got '%s'" % fixture)
	var main: Node = load("res://scenes/Main.tscn").instantiate()
	# Own scene startup without the menu launch flow.
	main.set_script(null)
	root.add_child(main)
	current_scene = main
	await process_frame
	await process_frame
	var display: Node = main.get_node_or_null("StrandedDisplay")
	_expect(display != null, "the game scene must hold the stranded-walker display")
	if display == null or _failures > 0:
		_finish()
		return
	display.refresh()
	_expect(display.shown_positions.is_empty(), "an empty world shows no stranded walkers")

	var input_manager: Node = main.get_node("InputManager")
	_expect(input_manager.menu_load_game_from_path(fixture), "the stranded block fixture must load")
	input_manager.set_simulation_speed(0.0)
	# The display polls on its own; wait for it rather than calling it.
	var start := Time.get_ticks_msec()
	while display.shown_positions.is_empty() and Time.get_ticks_msec() - start < TIMEOUT_MS:
		await process_frame
	# The block's corners 1 and 2: 120 m apart, the walkers of each within a few metres of it.
	var rings: PackedVector3Array = display.shown_positions
	_expect(rings.size() == 2 and rings[0].distance_to(rings[1]) > 80.0, "one ring at each of two corners, got %s" % rings)
	var report: Dictionary = main.get_node("SimulationNode").get_stranded_walkers_report()
	var walkers := Array(report.get("walkers", PackedInt32Array()))
	walkers.sort()
	_expect(walkers == [2, 3], "Rust must report 3 and 2 walkers, got %s" % report)
	var row := ToDo.stranded_row(report)
	_expect(row["title"] == "5 can't get home" and row["detail"] == "Waiting on foot", "the phone must count the walkers, got %s" % row)
	# Residents waiting for a home after an eviction are a category of their own (`TRAFFIC-19`).
	_expect(int(report.get("waiting_for_home", -1)) == 0, "Rust must report no resident waiting for a home on the block, got %s" % report)
	var gridlock: Node = main.get_node_or_null("GridlockDisplay")
	_expect(gridlock != null and gridlock.shown_junctions.is_empty(), "no gridlock is reported alongside")

	var screenshot := OS.get_environment("METRUM_STRANDED_SCREENSHOT")
	if screenshot != "":
		# Give the terrain and road streaming a few seconds to fill the view.
		await create_timer(5.0).timeout
		await RenderingServer.frame_post_draw
		_expect(root.get_texture().get_image().save_png(screenshot) == OK, "the screenshot must save")
	_finish()

func _finish() -> void:
	print("Stranded notice tests: %d failures" % _failures)
	quit(0 if _failures == 0 else 1)

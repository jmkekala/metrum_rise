# SPDX-License-Identifier: GPL-3.0-or-later

## Checks the cached growth bridge, exact project counts and that the HUD and the city's phone draw
## Rust's bars and figures.
extends SceneTree

const DemandMeter = preload("res://scripts/ui/demand_meter.gd")
const CityGrowth = preload("res://scripts/ui/city_growth.gd")
var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	var simulation := SimulationNode.new()
	var overview: Dictionary = simulation.get_growth_overview()
	for key in ["residential", "commercial", "industrial"]:
		_expect(overview.has(key), "Growth bridge must return " + key)
		_expect(int(overview[key].projects) == 0, "An unassessed world must not invent projects")
		_expect(float(overview[key].bar) == 0.0, "An unassessed world has empty bars")
		_expect(str(overview[key].detail).contains("Waiting"), "An unassessed world explains its missing assessment")
	simulation.free()

	var meter := DemandMeter.new()
	meter.position = Vector2(24, 24)
	meter.size = Vector2(110, 64)
	root.add_child(meter)
	meter.set_growth({
		"residential": {"projects": 0, "bar": 1.0, "detail": "7 household places needed."},
		"commercial": {"projects": 3, "bar": 0.5, "detail": "Insufficient operating income on two other sites."},
		"industrial": {"projects": 0, "bar": 0.0, "detail": "No free zoned lots."},
	})
	await process_frame
	await process_frame
	_expect(meter._counts.residential.text == "R 0", "Housing count stays exact")
	_expect(meter._counts.commercial.text == "C 3", "Business count stays exact")
	_expect(not meter._bars.industrial.visible, "An empty bar is not drawn")
	_expect(meter._bars.residential.visible, "Homes needed show without a project")
	_expect(is_equal_approx(meter._bars.residential.size.y, meter._bars.commercial.size.y * 2.0), "Bars fill Rust's share of the track")
	_expect(meter.tooltip_text.contains("No free zoned lots."), "Rust constraints reach the tooltip")
	_expect(not meter.tooltip_text.contains("%"), "Growth counts must not masquerade as pressure percentages")
	for zone in ["Residential: homes", "Commercial: shops", "Industrial: jobs"]:
		_expect(meter.tooltip_text.contains(zone), "The meter says what each bar means: " + zone)
	_expect(meter.get_combined_minimum_size().y <= 70.0, "Meter fits its compact HUD strip")
	if OS.get_environment("METRUM_GROWTH_METER_SCREENSHOT") != "":
		await RenderingServer.frame_post_draw
		root.get_texture().get_image().save_png(OS.get_environment("METRUM_GROWTH_METER_SCREENSHOT"))
	meter.free()

	var panel := CityGrowth.new()
	root.add_child(panel)
	panel.show_zone({"projects": 3, "figures": {"shops_needed": 2, "free_lots": 0, "queued": 0, "constructing": 3, "not_a_figure": 5},
		"notes": PackedStringArray(["No shop fits."])})
	var told := func(key: String) -> String: return panel._lines[key].get_meta(&"number").text if panel._lines[key].visible else ""
	_expect(told.call("shops_needed") == "2" and told.call("constructing") == "3", "The zone's page tells its figures")
	_expect(told.call("free_lots") == "0" and told.call("queued") == "", "A step with nothing in it is left out, a figure is not")
	_expect(told.call("housing_needed") == "", "Nor what the zone does not have")
	_expect(told.call("not_a_figure") == "5", "An unknown figure still shows")
	_expect(panel._notes.get_child_count() == 1, "What holds it back is told")
	panel.show_zone({"figures": {"housing_needed": 7}, "notes": PackedStringArray()})
	_expect(told.call("housing_needed") == "7" and told.call("shops_needed") == "" and panel._notes.get_child_count() == 0, "Another zone takes its place")
	panel.free()
	print("Growth meter tests: %d failures" % _failures)
	quit(0 if _failures == 0 else 1)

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
	panel.set_growth({
		"residential": {"projects": 0, "bar": 0.0, "figures": {"housing_needed": 0, "free_lots": 0}},
		"commercial": {"projects": 3, "bar": 0.5, "figures": {"shops_needed": 2}},
		"industrial": {"projects": 1, "bar": 1.0, "figures": {"jobs_needed": 24, "not_a_figure": 5}},
	})
	var shops: Dictionary = panel._zone_rows.commercial
	var industry: Dictionary = panel._zone_rows.industrial
	_expect(is_equal_approx(shops.fill.anchor_right, 0.5), "The phone draws the same bar")
	_expect(shops.count.text == "3 projects", "The number being built stays")
	_expect(shops.chip_nodes.shops_needed.get_child(1).text == "2", "Shops needed show beside the projects")
	_expect(industry.chip_nodes.jobs_needed.get_child(1).text == "24", "Jobs needed show beside the projects")
	_expect(industry.chip_nodes.has("not_a_figure"), "An unknown figure still shows")
	for row in [shops, industry]:
		for chip in row.chip_nodes.values():
			_expect(chip.get_child(0).texture != null, "Every figure has an icon")
	var free_lots: Control = panel._zone_rows.residential.chip_nodes.free_lots
	_expect(free_lots.get_child(0).modulate != CityGrowth.WARN, "No free lot is no warning")
	panel.free()
	print("Growth meter tests: %d failures" % _failures)
	quit(0 if _failures == 0 else 1)

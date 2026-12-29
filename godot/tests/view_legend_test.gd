# SPDX-License-Identifier: GPL-3.0-or-later

## The smoke and noise views' legend (`CIV-02`): shown with its view, with Rust's words and colours,
## each word where its colours begin, and gone without a view that has one.
extends SceneTree

const ViewLegend := preload("res://scripts/ui/view_legend.gd")
const TerrainRenderer := preload("res://scripts/renderers/terrain.gd")
var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	var simulation := SimulationNode.new()
	var terrain := TerrainRenderer.new()
	var legend := ViewLegend.new()
	legend.simulation_node = simulation
	root.add_child(legend)
	terrain.overlay_mode_changed.connect(legend.show_view)
	_expect(not legend.visible, "No legend before a view is open")
	# Mode, then the texts, the levels the bar begins at and the second word begins at.
	for view in [[1, ["Smoke", "Light", "Heavy"], 1.0, 60.0], [2, ["Noise", "Heard", "Bothers people"], 20.0, 50.0]]:
		terrain.overlay_mode = view[0]
		await process_frame
		await process_frame
		_expect(legend.visible, "%s shows its legend" % view[1][0])
		var labels := legend.find_children("*", "Label", true, false)
		_expect(labels.map(func(label: Label) -> String: return label.text) == view[1], "The legend's words are %s" % [view[1]])
		var bar: TextureRect = legend.find_children("*", "TextureRect", true, false)[0]
		var image := bar.texture.get_image()
		var colours: PackedByteArray = simulation.get_environment_legend(view[0])["colours"]
		var drawn := Image.create_from_data(image.get_width(), 1, false, Image.FORMAT_RGBA8, colours.slice(int(view[2] * 2.0) * 4))
		drawn.convert(Image.FORMAT_RGB8)
		_expect(image.get_data() == drawn.get_data(), "The bar holds the drawing's colours, opaque, from its first level")
		var share: float = (view[3] - view[2]) / (100.0 - view[2])
		_expect(absf(labels[2].global_position.x - bar.global_position.x - share * bar.size.x) <= 2.0,
			"%s begins under its colours: %s of %s" % [view[1][2], labels[2].global_position.x - bar.global_position.x, bar.size.x])
	for mode in [4, 1, 0]:
		terrain.overlay_mode = mode
		_expect(legend.visible == (mode == 1), "Mode %d's legend" % mode)
	legend.free()
	terrain.free()
	simulation.free()
	print("View legend tests: %d failures" % _failures)
	quit(0 if _failures == 0 else 1)

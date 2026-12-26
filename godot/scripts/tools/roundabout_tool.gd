# SPDX-License-Identifier: GPL-3.0-or-later

## The roundabout tool (`ROAD-62`, D11-D14): the Roads menu's "Roundabout" button or O activates
## it; a click builds a ring in place of the junction under the pointer, or a bare ring on empty
## ground. The two keys right of P (`[` and `]` on a US layout, Å and ¨ on a Nordic one) step the
## diameter by 2 m, the Roads options panel's Diameter slider by 1 m,
## both held to the range Rust gives for the site. Rust owns the site, the ring's lanes, the
## verdict and the transaction: this script draws the ring outline and arm cuts `preview_roundabout`
## returns, blue when it would build, red with `road_reason_text` when not, and sends the click.
## The built parcels (`PARCEL-10`) the ring and its island would take (`ZONE-10`) are outlined with the bulldoze
## highlight and the label names the buildings it demolishes. The network's nodes near the pointer
## show as markers, the ones a click could replace; Rust fills their MultiMesh in one call
## (`ROAD-112` R2-8). The hover's queries read the road tool's context, never waiting for the
## simulation (`CODE-25`); the click asks again.
## At a road's end the same click builds a turning circle (`ROAD-149`): Rust names the site
## (`turning_circle`), the outline is the disc's rim and the outer edge of the walk round it, the
## words name no lanes, and its diameter is kept apart from the rings'.
## Rust methods called: get_roundabout_site(), preview_roundabout(), place_roundabout(),
## roundabout_node_markers(),
## get_road_tool_surface_generation(), try_get_parcel_draw_epochs(),
## get_agriculture_field_overlay_revision().
extends "res://scripts/tools/network_tool.gd"

## The tool was switched on or off, for the Roads menu.
signal active_changed(enabled: bool)
## The diameter or the range under the pointer changed, for the Diameter row; `lanes` is 0 for a
## turning circle, which has none to show.
signal size_changed(diameter_m: float, min_m: float, max_m: float, lanes: int)

const RoadReasonText := preload("res://scripts/ui/road_reason_text.gd")
const SoundEvents := preload("res://scripts/audio/sound_events.gd")
const HighlightMesh := preload("res://scripts/renderers/highlight_mesh.gd")
const KeyLabels := preload("res://scripts/ui/key_labels.gd")
## What the size keys move the diameter by (D12).
const KEY_STEP_M := 2.0
# The size keys go by position, the two right of P, so every layout has them unshifted; the hint
# names them as the player's layout prints them.
static var _size_keys_hint := ""
# The overlay's ribbon, above the road surface.
const OUTLINE_WIDTH_M := 0.8
const OUTLINE_LIFT_M := 0.6
# Half the length of an arm's cut mark.
const CUT_MARK_HALF_M := 4.0

# The diameter chosen per ring lanes, and for turning circles under 0 once the player sets one
# (until then a site's own `default_diameter_m`); a site's range holds it without changing it.
var _diameters := {1: 36.0, 2: 50.0}
var _site: Dictionary = {}
var _preview: Dictionary = {}
var _key: Array = []
var _point := Vector3.ZERO
var _label: Label
var _demolish_mesh: MeshInstance3D
var _markers: MultiMeshInstance3D

func _ready() -> void:
	super._ready()
	var canvas := CanvasLayer.new()
	add_child(canvas)
	_label = Label.new()
	_label.position = Vector2(20, 120)
	_label.visible = false
	_label.add_theme_color_override("font_shadow_color", Color.BLACK)
	_label.add_theme_constant_override("shadow_outline_size", 4)
	canvas.add_child(_label)
	_demolish_mesh = HighlightMesh.instance()
	add_child(_demolish_mesh)
	_markers = _node_markers()
	add_child(_markers)

## Switches the tool on or off.
func set_tool_active(enabled: bool) -> void:
	active = enabled
	_key = []
	_label.visible = enabled
	_markers.visible = enabled
	if not enabled:
		_clear()
	active_changed.emit(enabled)

## The diameter the next ring or turning circle takes at the site under the pointer.
func current_diameter() -> float:
	var diameter := float(_diameters.get(_ring_lanes(), _site.get("default_diameter_m", 36.0)))
	return clampf(diameter, float(_site.get("min_diameter_m", 0.0)), float(_site.get("max_diameter_m", diameter)))

## Sets the diameter for the kind of site under the pointer: a ring of its lanes, or a turning
## circle (the Diameter row, the keys).
func set_diameter(diameter_m: float) -> void:
	_diameters[_ring_lanes()] = diameter_m
	_key = []

# The lanes of the ring the site takes, 0 at a road's end, which takes a turning circle.
func _ring_lanes() -> int:
	return 0 if bool(_site.get("turning_circle", false)) else int(_site.get("lanes", 1))

func _process(delta: float) -> void:
	super._process(delta)
	if active:
		_update_preview()

func _unhandled_input(event: InputEvent) -> void:
	if not active:
		return
	if event is InputEventKey and event.pressed and not event.echo:
		match event.physical_keycode:
			KEY_BRACKETLEFT: _step_diameter(-KEY_STEP_M)
			KEY_BRACKETRIGHT: _step_diameter(KEY_STEP_M)
			_: return
		get_viewport().set_input_as_handled()
	elif event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT and event.pressed:
		_place()
		get_viewport().set_input_as_handled()

# The ring goes where the pointer stands on the ground, not where a road would snap it.
func get_world_mouse_pos() -> Vector3:
	var hit: Variant = get_terrain_interaction()
	return hit if hit != null else _last_world_mouse_pos

func _step_diameter(step_m: float) -> void:
	var min_m := float(_site.get("min_diameter_m", 0.0))
	var max_m := float(_site.get("max_diameter_m", 0.0))
	set_diameter(clampf(current_diameter() + step_m, min_m, max_m))

func _type_lanes() -> int:
	var road: Node = get_node_or_null("../RoadTool")
	if road == null:
		return 1
	var intent: Dictionary = road.intent()
	return maxi(intent["fwd_lanes"], intent["bkw_lanes"])

# The commit's verdict at the pointer, asked again only when something it reads changed.
func _update_preview() -> void:
	var pointer := _scripted_pointer_position if _scripted_pointer_enabled else _last_world_mouse_pos
	pointer.x = snappedf(pointer.x, 0.5)
	pointer.z = snappedf(pointer.z, 0.5)
	var lanes := _type_lanes()
	_site = simulation_node.get_roundabout_site(pointer, lanes)
	var diameter := current_diameter()
	var key: Array = [
		pointer, _site.node, diameter, lanes,
		simulation_node.get_road_tool_surface_generation(),
		built_parcels_epoch(),
		simulation_node.get_agriculture_field_overlay_revision(),
	]
	if key == _key:
		return
	_key = key
	_point = pointer
	_preview = simulation_node.preview_roundabout(_point, diameter, lanes)
	simulation_node.roundabout_node_markers(_markers.multimesh, pointer)
	is_valid = bool(_preview.get("is_valid", false))
	_show_outline()
	_label.text = _text(diameter)
	size_changed.emit(diameter, float(_site.min_diameter_m), float(_site.max_diameter_m), _ring_lanes())

func _text(diameter: float) -> String:
	var lanes := _ring_lanes()
	var circle := lanes == 0
	var text := "Turning circle %.0f m" % diameter
	if not circle:
		text = "Roundabout %.0f m, %d %s" % [diameter, lanes, "lane" if lanes == 1 else "lanes"]
	if not is_valid:
		var fallback := "The %s cannot be placed here" % ("turning circle" if circle else "roundabout")
		return text + "\n" + RoadReasonText.text(_preview, fallback)
	var action := "place" if circle or int(_site.get("node", -1)) < 0 else "replace the junction"
	text += " · %.0f" % float(_preview.get("cost", 0.0))
	var demolish := int(_preview.get("demolish_count", 0))
	if demolish > 0:
		text += "  demolishes %d building%s" % [demolish, "" if demolish == 1 else "s"]
	return text + "\nClick to %s · %s size" % [action, _size_keys()]

# "[ / ]" on a US layout, "Å / ¨" on a Nordic one; read once, as the layout rarely changes mid-game.
static func _size_keys() -> String:
	if _size_keys_hint.is_empty():
		_size_keys_hint = "%s / %s" % [
			KeyLabels.physical(KEY_BRACKETLEFT), KeyLabels.physical(KEY_BRACKETRIGHT)
		]
	return _size_keys_hint

# The click re-reads the verdict at the pointer: never commit a pose that was not shown. The
# pointer is the click's own, waited for, not the last frame's, which is older while the
# simulation thread holds the core (`CODE-25`).
func _place() -> void:
	if not _scripted_pointer_enabled:
		var hit: Variant = get_terrain_interaction(true)
		if hit != null:
			_last_world_mouse_pos = hit
	_key = []
	_update_preview()
	if not is_valid:
		SoundEvents.play("ui.error")
		return
	if simulation_node.place_roundabout(_point, current_diameter(), _type_lanes()):
		SoundEvents.play_at_pointer("world.road_place")
		var road: Node = get_node_or_null("../RoadTool")
		if road != null:
			road.mark_network_topology_dirty()
	_key = []

# The node markers' MultiMesh: flat light blue discs; Rust sets their count and transforms.
static func _node_markers() -> MultiMeshInstance3D:
	var markers := MultiMeshInstance3D.new()
	SceneLightingConfig.apply_shadow_policy(markers, SceneLightingConfig.SHADOW_DEBUG_OVERLAY, "roads")
	var disc := SphereMesh.new()
	disc.radius = 1.0
	disc.height = 0.2
	var material := StandardMaterial3D.new()
	material.albedo_color = Color(0.3, 0.8, 1.0, 0.5)
	material.emission_enabled = true
	material.emission = Color(0.1, 0.5, 0.8)
	material.transparency = StandardMaterial3D.TRANSPARENCY_ALPHA
	material.shading_mode = StandardMaterial3D.SHADING_MODE_UNSHADED
	material.cull_mode = StandardMaterial3D.CULL_DISABLED
	disc.surface_set_material(0, material)
	var multimesh := MultiMesh.new()
	multimesh.transform_format = MultiMesh.TRANSFORM_3D
	multimesh.mesh = disc
	markers.multimesh = multimesh
	markers.visible = false
	return markers

func _clear() -> void:
	_preview = {}
	if blueprint_mesh != null:
		blueprint_mesh.mesh = null
	_show_demolition()

# The lots and built parcels the valid ring takes, in the bulldoze highlight.
func _show_demolition() -> void:
	var mesh: Mesh = HighlightMesh.demolition(_preview) if is_valid else null
	_demolish_mesh.mesh = mesh
	_demolish_mesh.visible = mesh != null

# The ring line (a turning circle's rim and `walk`, the outer edge of the walk round it) and each
# arm's cut as one ribbon mesh in the blueprint material.
func _show_outline() -> void:
	_show_demolition()
	var vertices := PackedVector3Array()
	for part: String in ["ring", "walk"]:
		var line: PackedVector3Array = _preview.get(part, PackedVector3Array())
		for i in range(line.size() - 1):
			_ribbon(vertices, line[i], line[i + 1], OUTLINE_WIDTH_M * 0.5)
	var centre: Vector3 = _site.get("center", Vector3.ZERO)
	for arm: Dictionary in _preview.get("arms", []):
		var cut: Vector3 = arm.cut
		var along := Vector3(cut.z - centre.z, 0.0, centre.x - cut.x).normalized() * CUT_MARK_HALF_M
		_ribbon(vertices, cut - along, cut + along, OUTLINE_WIDTH_M)
	if vertices.is_empty():
		blueprint_mesh.mesh = null
		return
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	blueprint_mesh.mesh = mesh

func _ribbon(vertices: PackedVector3Array, a: Vector3, b: Vector3, half_m: float) -> void:
	var side := Vector3(b.z - a.z, 0.0, a.x - b.x).normalized() * half_m
	var lift := Vector3.UP * OUTLINE_LIFT_M
	var quad := [a - side + lift, a + side + lift, b + side + lift, b - side + lift]
	vertices.append_array(PackedVector3Array([quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]]))

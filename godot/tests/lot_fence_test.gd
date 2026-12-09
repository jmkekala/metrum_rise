# SPDX-License-Identifier: GPL-3.0-or-later

## The fence renderer's bridge (`PARCEL-13` round P13w, docs/parcels.md 21.32): without a fence
## family the parked renderer makes no fence node (nothing asked a frame); with the fence test
## pack loaded it makes one, which registers every piece's four tiers in each variant through
## `WindowMaterials.create` (each tier's band of camera distance, contiguous from 0 to the draw
## distance; the chain link's cutout facts on the cutout surfaces only), and the stream node
## draws every row of a payload once in each tier of its piece; a pack load without the family
## frees the node and every fence slot. A cutout material built without the facts carries no
## far rule (every other cutout material unchanged).
extends SceneTree

const ParkedRenderer := preload("res://scripts/renderers/parked_cars.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const TIERS := 4
var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

# A row of piece `code` (`lot_fences.rs`: 0 the post, 1 the bay, 2 the half bay, 3 and on the
# gates) standing at `x` metres, 16 floats.
func _row(code: int, x: float) -> PackedFloat32Array:
	return PackedFloat32Array([1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, 10, code, 0, 0, 0])

# The fence test pack copied out of the project to `user://` (its textures are `keep` files,
# which only a raw read outside `res://` loads, as the player's packs are read): the copy's
# mods folder, absolute.
static func copied_fence_pack() -> String:
	var mods := ProjectSettings.globalize_path("user://fence-mods")
	var from := ProjectSettings.globalize_path("res://tests/mods/verkkoaita-fence")
	_copy_dir(from, mods.path_join("verkkoaita-fence"))
	return mods

static func _copy_dir(from: String, to: String) -> void:
	DirAccess.make_dir_recursive_absolute(to)
	for file in DirAccess.get_files_at(from):
		if not file.ends_with(".import"):
			DirAccess.copy_absolute(from.path_join(file), to.path_join(file))
	for dir in DirAccess.get_directories_at(from):
		_copy_dir(from.path_join(dir), to.path_join(dir))

func _run() -> void:
	var sim := SimulationNode.new()
	sim.name = "SimulationNode"
	root.add_child(sim)
	_expect(sim.create_blank_world(256.0, 256.0, 2.0, 0.0), "isolated world")
	sim.set_simulation_speed(0.0)
	var stream := StreamNode.new()
	stream.name = "StreamNode"
	root.add_child(stream)
	var parked: Node3D = ParkedRenderer.new()
	parked.name = "ParkedCars"
	root.add_child(parked)
	await process_frame
	# No fence family: no node.
	_expect((sim.get_lot_fence_catalogue()["pieces"] as Array).is_empty(), "no family, no pieces")
	parked.follow_vehicle_catalogue(-1)
	_expect(parked.fences() == null and parked.get_child_count() == 0, "no fence node without a family")
	# The fence test pack: the node and its meshes.
	var mods := copied_fence_pack()
	var warnings: String = sim.load_asset_packs(mods, PackedStringArray(["verkkoaita-fence"]))
	_expect(warnings.is_empty(), "the fence pack loads: " + warnings)
	var catalogue: Dictionary = sim.get_lot_fence_catalogue()
	var pieces: Array = catalogue["pieces"]
	_expect(pieces.size() == 7, "seven pieces: %d" % pieces.size())
	parked.follow_vehicle_catalogue(-1)
	var fences: Node3D = parked.fences()
	_expect(fences != null, "a fence node with the family")
	if fences == null:
		quit(1)
		return
	_expect(fences._meshes.size() == 7 * TIERS * 3, "every piece's tiers in every variant: %d" % fences._meshes.size())
	# Each piece's bands tile its distances from 0 to the draw distance; the chain link's facts
	# only on the cutout surfaces.
	for p in pieces.size():
		var reach := 0.0
		for tier in TIERS:
			# variants are registered last-first, so the default's mesh closes each tier's group
			var mesh: Mesh = fences._meshes[(p * TIERS + tier) * 3 + 2]
			for surface in mesh.get_surface_count():
				var material := mesh.surface_get_material(surface) as ShaderMaterial
				_expect(material != null, "a fence surface draws through the window shader")
				if material == null:
					continue
				var code := String(material.shader.code)
				var band: Vector2 = material.get_shader_parameter("tier_band_m")
				_expect(code.contains("#define WINDOW_TIER_BAND") and band.x == reach,
					"piece %d tier %d starts where the last ended: %s" % [p, tier, band])
				var door := code.contains("#define WINDOW_SCREEN_DOOR")
				_expect(door == code.contains("#define WINDOW_CUTOUT"), "the far rule exactly on the cutout")
				if door:
					var facts: Vector2 = material.get_shader_parameter("cutout_facts")
					_expect(is_equal_approx(facts.x, 0.1797) and absf(facts.y - 31.98) < 0.01,
						"the manifest's cutout facts: %s" % facts)
				if surface == mesh.get_surface_count() - 1:
					reach = band.y
		_expect(reach == float(catalogue["pieces"][p]["end"]), "the last tier ends at the draw distance")
	# A payload: two posts, a bay, a half bay and a gate in chunk (0, 0).
	var rows := PackedFloat32Array()
	for row in [_row(0, 1.0), _row(0, 3.5), _row(1, 2.25), _row(2, 4.0), _row(3, 20.0)]:
		rows.append_array(row)
	var payload := {"epoch": 1, "revision": 1, "full": true, "chunks": [{"chunk": Vector2i(0, 0), "rows": rows}]}
	_expect(stream.apply_lot_fences(payload), "the payload installs")
	var per_piece := {}
	for item: Dictionary in stream.get_lot_fence_drawn():
		var bucket := int(item.bucket)
		var key := "%d|%d" % [bucket / (4 * TIERS), bucket % TIERS]
		per_piece[key] = int(per_piece.get(key, 0)) + int(item.count)
	for want: Array in [[0, 2], [1, 1], [2, 1], [3, 1]]:
		for tier in TIERS:
			_expect(int(per_piece.get("%d|%d" % [want[0], tier], 0)) == want[1],
				"piece %d draws %d in tier %d: %s" % [want[0], want[1], tier, per_piece])
	_expect(per_piece.size() == 4 * TIERS, "no other bucket drawn: %s" % per_piece)
	# Every other cutout material is built as before: no far rule, no tier band.
	var plain := StandardMaterial3D.new()
	plain.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
	var code := String(WindowMaterials.create(plain).shader.code)
	_expect(not code.contains("#define WINDOW_SCREEN_DOOR") and not code.contains("#define WINDOW_TIER_BAND"),
		"a cutout material without facts is unchanged")
	# A pack load without the family frees the node and every fence slot.
	warnings = sim.load_asset_packs(mods, PackedStringArray(["no-pack"]))
	parked.follow_vehicle_catalogue(-1)
	_expect(parked.fences() == null, "the node goes with the family")
	var census: Dictionary = stream.get_draw_census("fences")
	_expect((census.get("count", PackedInt32Array()) as PackedInt32Array).is_empty(), "no fence slot left: %s" % census)
	parked.free()
	stream.free()
	sim.queue_free()
	await process_frame
	quit(0 if _failures == 0 else 1)

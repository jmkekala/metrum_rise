# SPDX-License-Identifier: GPL-3.0-or-later

## Cyclists in the agent renderer (`ROAD-150`): a bucket for each figure on foot, on a bicycle, on
## an e-scooter and on near ones, every one of these drawn from its riders' own rows, within its vertex budget and in
## the format its pipeline is prewarmed with.
extends SceneTree

const AgentRenderer := preload("res://scripts/renderers/agents.gd")
const PipelineInventory := preload("res://scripts/benchmarks/pipeline_inventory.gd")
const FIGURES := 4

var _failures := 0

# The walker rows of one frame; everything else is empty.
class RenderSource extends RefCounted:
	var walkers: Dictionary = {}
	func advance_agent_frame(_delta: float, _full: bool) -> Dictionary:
		return {"installed": true, "cars": {}, "walkers": walkers, "changed_cars": PackedInt64Array(),
			"changed_walkers": PackedInt64Array(walkers.keys()), "vehicle_revision": 0}
	func get_vehicle_catalogue() -> Dictionary:
		return {"revision": 0, "looks": [], "meshes": []}
	# The walker sounds ask for the nearest feet.
	func nearest_agent_rows(rows: Dictionary, _eye: Vector3, _reach: float, _count: int) -> PackedFloat32Array:
		heard = rows.keys()
		return PackedFloat32Array()
	var heard: Array = []

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	var simulation := SimulationNode.new()
	simulation.name = "SimulationNode"
	root.add_child(simulation)
	var renderer := AgentRenderer.new()
	root.add_child(renderer)
	_expect(renderer.walker_mmis.size() == 5 * FIGURES, "%d walker buckets" % renderer.walker_mmis.size())
	_expect(renderer.bicycle_mmis.size() == 4 * FIGURES, "%d bicycle buckets" % renderer.bicycle_mmis.size())
	var warmed: Array[int] = []
	for pair: Array in AgentRenderer.pipeline_prewarm_surfaces():
		warmed.append(_format(pair[0] as Mesh))
	for bucket: int in renderer.bicycle_mmis:
		var mesh: Mesh = renderer.bicycle_mmis[bucket].multimesh.mesh
		var vertices := (mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX] as PackedVector3Array).size()
		_expect(vertices > 200 and vertices < (500 if (bucket / FIGURES) % 2 == 1 else 3000),
			"bicycle %d has %d vertices" % [bucket, vertices])
		_expect(_format(mesh) in warmed, "bicycle %d's format is not prewarmed" % bucket)
		_expect(renderer.walker_mmis[bucket].multimesh.mesh == renderer.walker_mmis[bucket % FIGURES].multimesh.mesh,
			"rider %d is the figure's own mesh" % bucket)
		_expect(renderer.walker_mmis[bucket].material_override.get_shader_parameter("vat_texture")
			!= renderer.walker_mmis[bucket % FIGURES].material_override.get_shader_parameter("vat_texture"),
			"rider %d rides" % bucket)
	# Two cyclists on far bicycles and a walker.
	var source := RenderSource.new()
	var row := PackedFloat32Array([1, 0, 0, 5, 0, 1, 0, 0, 0, 0, 1, 7, 0.25, 0.5, 0, 0])
	source.walkers = {1: row, 5: row + row}
	renderer.simulation_node = source
	renderer.update_swarm(0.016)
	_expect(renderer.walker_mmis[1].multimesh.instance_count == 1, "the walker is drawn")
	_expect(renderer.walker_mmis[5].multimesh.instance_count == 2, "both riders are drawn")
	_expect(renderer.bicycle_mmis[5].multimesh.instance_count == 2, "both bicycles are drawn")
	_expect(renderer.bicycle_mmis[9].multimesh.instance_count == 0, "no near bicycle is drawn")
	_expect(source.heard.all(func(bucket: int) -> bool: return bucket < FIGURES), "cyclists take no steps")
	print("bicycle_test: %s" % ("PASS" if _failures == 0 else "%d FAILURES" % _failures))
	quit(1 if _failures > 0 else 0)

func _format(mesh: Mesh) -> int:
	return int(RenderingServer.mesh_get_surface(mesh.get_rid(), 0).get("format", 0)) & PipelineInventory.FORMAT_MASK

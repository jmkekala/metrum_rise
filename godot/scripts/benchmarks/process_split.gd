# SPDX-License-Identifier: GPL-3.0-or-later

## Every script's own `_process` time, but the forest floor's, in the stream benchmark (`tools/stream_benchmark.py run
## --processes`, a diagnostic run): takes over the `_process` of each processing script node and
## calls them itself, in the engine's order (priority, then tree), timing each. A renderer without
## perf records shows here; native `process` work (the simulation, stream and camera nodes) does not.
extends Node

const MIN_MS := 0.005
# The stream node lays the forest floor only while the floor's own processing is on.
const LEFT_ALONE := "understory_floor.gd"

var _nodes: Array[Node] = []
var _spent_us := {}

## Takes over the nodes that process now, those of earlier calls included. O(tree); once a sample.
func collect() -> void:
	_nodes = _nodes.filter(func(node: Variant) -> bool: return is_instance_valid(node))
	var fresh: Array[Node] = []
	var open: Array[Node] = [get_tree().root]
	while not open.is_empty():
		var node: Node = open.pop_back()
		open.append_array(node.get_children())
		if node != self and node.get_script() != null and node.is_processing() and node.has_method(&"_process") \
				and node.process_thread_group == Node.PROCESS_THREAD_GROUP_INHERIT \
				and node.get_script().resource_path.get_file() != LEFT_ALONE:
			fresh.append(node)
	for node in fresh:
		if not _nodes.has(node):
			_nodes.append(node)
		node.set_process(false)
	_nodes.sort_custom(func(a: Node, b: Node) -> bool:
		return a.process_priority < b.process_priority if a.process_priority != b.process_priority \
			else a.is_inside_tree() and b.is_inside_tree() and b.is_greater_than(a))

func _process(delta: float) -> void:
	_spent_us.clear()
	for node: Variant in _nodes:
		if not is_instance_valid(node) or not node.is_inside_tree() or not node.can_process():
			continue
		var start := Time.get_ticks_usec()
		node._process(delta)
		var path: String = node.get_script().resource_path.get_file().get_basename()
		_spent_us[path] = _spent_us.get(path, 0) + Time.get_ticks_usec() - start

## The last frame's milliseconds per script file, those under MIN_MS left out.
func last_ms() -> Dictionary:
	var spent := {}
	for path: String in _spent_us:
		if _spent_us[path] >= MIN_MS * 1000.0:
			spent[path] = float(_spent_us[path]) / 1000.0
	return spent

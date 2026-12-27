# SPDX-License-Identifier: GPL-3.0-or-later

## The crew of a construction site: who comes for which place, that they stay on their way, that they stand
## still while the game is paused, what is solid, and that all of it goes with the site.
extends SceneTree

const SitePeople := preload("res://scripts/renderers/site_people.gd")

var _failed := 0


class Sites:
	extends Node
	var rows: Array = []

	func get_sites_near(_near: Vector3, _reach: float) -> Array:
		return rows


func _init() -> void:
	_run.call_deferred()


func _run() -> void:
	var camera := Camera3D.new()
	root.add_child(camera)
	camera.make_current()
	camera.position = Vector3(0.0, 3.0, 20.0)
	var sites := Sites.new()
	root.add_child(sites)
	var row := {"key": 7, "pose": Transform3D(Basis(Vector3.UP, PI * 0.5), Vector3(4.0, 1.0, 2.0)), "runs": true,
		"walk": PackedVector3Array([Vector3(-5.0, 0.0, 6.0), Vector3(5.0, 0.0, 6.0)]),
		"deck": PackedVector3Array([Vector3(-4.0, 2.0, 1.0), Vector3(4.0, 2.0, 1.0)]),
		"gate": Vector4(-2.0, 0.0, 9.0, 0.4), "helper": Vector4(3.0, 0.0, 9.0, 0.0),
		"lamps": [Transform3D.IDENTITY], "solid": PackedFloat32Array([3.0, 0.0, 1.0, 2.0])}
	sites.rows = [row]
	var people := SitePeople.new(sites)
	root.add_child(people)
	people.set_process(false)
	people._process(0.6)
	_expect(people.count() == 4, "one for each place")
	var site: SitePeople.Site = people._sites[7]
	var pusher: SitePeople.Worker = site.workers[SitePeople.Job.BARROW]
	var into := site.pose.affine_inverse()
	var least := INF
	var most := -INF
	for i in 600:
		people._process(0.1)
		var at := into * pusher.figure.position
		least = minf(least, at.x)
		most = maxf(most, at.x)
		var barrow := into * pusher.barrow.position
		_expect(absf(at.z - 6.0) < 0.01 and absf(barrow.x) < 5.0 - 0.8, "the barrow stays on its way")
	_expect(most - least > 5.0, "the barrow gets somewhere")
	# Middle at z = 2 - 3 after the turn; its long side now lies along x.
	_expect(people.solid_at(Vector2(4.0, -1.0)).size() == 1, "solid where the thing stands")
	_expect(people.solid_at(Vector2(40.0, 0.0)).is_empty(), "and nowhere else")
	row["runs"] = false
	people._process(0.6)
	var stood := pusher.figure.position
	people._process(0.3)
	_expect(stood.is_equal_approx(pusher.figure.position), "they wait while the game is paused")
	row["walk"] = PackedVector3Array()
	row["helper"] = null
	people._process(0.6)
	_expect(people.count() == 2, "who has no place goes")
	sites.rows = []
	people._process(0.6)
	await process_frame
	_expect(people.count() == 0 and people.get_child_count() == 0 and people.solid_at(Vector2(4.0, -1.0)).is_empty(),
		"nothing is left of a site that is gone")
	print("site_people_test: ", "OK" if _failed == 0 else "%d FAILED" % _failed)
	quit(1 if _failed else 0)


func _expect(is_true: bool, what: String) -> void:
	if not is_true:
		_failed += 1
		push_error("site_people_test: " + what)

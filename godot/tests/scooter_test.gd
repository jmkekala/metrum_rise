# SPDX-License-Identifier: GPL-3.0-or-later

## The e-scooter: its top speed, what kerbs and walls do to it, that its wheels turn as far as it goes,
## and the hands and feet of every figure on the bars and the deck.
extends SceneTree

const Scooter := preload("res://scripts/tools/scooter.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const WalkerBody := preload("res://scripts/tools/walker_body.gd")
const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")

var _failed := 0


class Ground:
	extends Node
	# The height by how far north (-z), and what it is.
	var height := func(_ahead: float) -> float: return 0.0
	var kind := "road"

	func get_walked_surface(at: Vector2, from_y: float) -> Vector2: return Vector2(get_surface_below(at, from_y), 0.0)
	func get_surface_below(at: Vector2, _from_y: float) -> float:
		return height.call(-at.y)

	func get_camera_water_surface_at(_at: Vector2) -> float:
		return NAN

	func get_terrain_world_size() -> Vector2:
		return Vector2(4000.0, 4000.0)

	func get_drive_ground(_at: Vector3) -> String:
		return kind


class Open:
	extends DriveObstacles

	func see_cars(_at: Vector3, _delta: float) -> void:
		pass

	func follow(_at: Vector2, _velocity: Vector2, _near_ground := true) -> void:
		pass

	# A sign, if any, by its place.
	var sign_post: Shape
	var knocked := 0

	func hit(at: Vector2, radius: float, _y: float, _signs := true, _on_steps := false) -> Dictionary:
		if sign_post == null or at.distance_to(sign_post.centre) > radius:
			return {}
		return {"shape": sign_post, "normal": (at - sign_post.centre).normalized(), "depth": radius - at.distance_to(sign_post.centre)}

	var pushed := Vector2.ZERO

	func knock_over(_shape: Shape, push: Vector2) -> void:
		pushed = push.normalized()
		sign_post = null
		knocked += 1


func _init() -> void:
	_run.call_deferred()


func _run() -> void:
	var ground := Ground.new()
	root.add_child(ground)
	var open := Open.new()
	var scooter := Scooter.new(ground, open)
	root.add_child(scooter)

	scooter.begin(Vector3.ZERO, 0.0)
	var fastest := 0.0
	var turned := 0.0
	for i in 600:
		var before := scooter.rolled
		scooter.advance(1.0 / 30.0, 1.0, 0.0)
		turned += fposmod(scooter.rolled - before, TAU)
		fastest = maxf(fastest, scooter.speed)
	_expect(fastest <= 25.0 / 3.6 + 0.001 and fastest > 6.8, "25 km/h and no more: %.2f" % fastest)
	_expect(absf(turned * Scooter.WHEEL_M + scooter.at.z) < 0.02 * -scooter.at.z, "the wheels turn as far as it goes")
	for i in 300:
		scooter.advance(1.0 / 30.0, 0.0, 0.0)
	_expect(scooter.speed == 0.0, "it rolls to a stop")

	scooter.begin(Vector3.ZERO, 0.0)
	for i in 300:
		scooter.advance(1.0 / 30.0, 1.0, 0.0, 0.0, false, true)
	_expect(scooter.speed > 40.0 / 3.6, "the boost takes it over 40 km/h: %.1f" % (scooter.speed * 3.6))
	for i in 60:
		scooter.advance(1.0 / 30.0, 1.0, 0.0)
	_expect(scooter.speed < 25.0 / 3.6 + 0.3, "and let go it is back at 25")

	scooter.begin(Vector3.ZERO, 0.0)
	for i in 150:
		scooter.advance(1.0 / 30.0, 1.0, 0.0)
	var most_out := 0.0
	for i in 30:
		scooter.advance(1.0 / 30.0, 0.0, 1.0, 0.0, true)
		most_out = maxf(most_out, scooter.slide)
	_expect(absf(scooter.heading) > 2.2, "a second of handbrake turns it round: %.2f" % scooter.heading)
	_expect(most_out > 0.6, "the rear slides out: %.2f" % most_out)
	for i in 30:
		scooter.advance(1.0 / 30.0, 0.5, 0.0)
	_expect(scooter.slide < 0.02, "it grips again")

	scooter.begin(Vector3.ZERO, 0.0)
	for i in 60:
		scooter.advance(1.0 / 30.0, 0.0, 0.0, 1.0)
	_expect(scooter.weight > 0.95 and scooter._dips.x > 0.005 and scooter._dips.y < 0.0, "weight forward presses the front")

	# Over a kerb 20 m on at a share of the gas: the least pace, how far it got, how often its rider fell and the
	# most pace lost in a frame. `hop_at` lets a hop go so far before the kerb.
	var falls: Array[bool] = []
	scooter.fell.connect(func(by_sign: bool) -> void: falls.append(by_sign))
	var past := func(kerb: float, gas: float, hop_at := 0.0, yaw := 0.0) -> Dictionary:
		ground.height = func(ahead: float) -> float: return kerb if ahead > 20.0 else 0.0
		scooter.begin(Vector3.ZERO, yaw)
		falls.clear()
		var slowest := INF
		var most_lost := 0.0
		for i in 400:
			var before := scooter.speed
			var ahead := -scooter.at.z
			scooter.advance(1.0 / 30.0, gas, 0.0, 0.0, false, false, hop_at > 0.0 and ahead > 14.0 and ahead < 20.0 - hop_at)
			if ahead > 17.0 and not falls:
				slowest = minf(slowest, scooter.speed)
				most_lost = maxf(most_lost, before - scooter.speed)
		return {"slowest": slowest, "far": -scooter.at.z, "falls": falls.size(), "lost": most_lost}
	var lowered: Dictionary = past.call(0.03, 1.0)
	var fast: Dictionary = past.call(0.12, 1.0)
	var calm: Dictionary = past.call(0.12, 0.55)
	var askew: Dictionary = past.call(0.12, 0.55, 0.0, 1.0)
	var hopped: Dictionary = past.call(0.12, 1.0, 1.4)
	var wall: Dictionary = past.call(0.4, 0.4)
	_expect(lowered.slowest > 6.5 and lowered.falls == 0, "a lowered kerb costs nothing: %s" % lowered)
	_expect(fast.falls == 1 and fast.far > 25.0, "a full one at full pace throws the rider off, once, and they ride on: %s" % fast)
	_expect(calm.falls == 0 and calm.slowest > 2.0 and calm.lost < 0.35 and calm.far > 25.0, "calmly it only slows, softly: %s" % calm)
	_expect(askew.falls == 1, "askew they fall at that pace too: %s" % askew)
	_expect(hopped.falls == 0 and hopped.slowest > 6.0, "a hop clears it: %s" % hopped)
	_expect(wall.far < 20.0, "a wall stops it: %s" % wall)
	# The Country Road's edge: a gravel shoulder up from the asphalt, the ditch and its far bank.
	var edge: Array[Vector2] = [Vector2(20.0, 0.0), Vector2(20.75, 0.12), Vector2(22.1, -0.46), Vector2(22.4, -0.38),
		Vector2(22.7, -0.2), Vector2(23.0, 0.05), Vector2(23.3, 0.12)]
	for gas: float in [0.3, 0.6, 1.0]:
		ground.height = func(ahead: float) -> float:
			for i in range(1, edge.size()):
				if ahead < edge[i].x:
					return remap(maxf(ahead, edge[i - 1].x), edge[i - 1].x, edge[i].x, edge[i - 1].y, edge[i].y)
			return edge[-1].y
		scooter.begin(Vector3.ZERO, 0.0)
		falls.clear()
		for i in 400:
			scooter.advance(1.0 / 30.0, gas, 0.0, 0.0)
		_expect(falls.is_empty() and -scooter.at.z > 25.0, "a ditch is ridden through at %.1f of the gas: %.1f m, %d falls" % [gas, -scooter.at.z, falls.size()])
	ground.height = func(_ahead: float) -> float: return 0.0

	# A tap hops a little, a second's crouch more than twice as high, on the spot as well.
	var hop := func(held: int) -> float:
		scooter.begin(Vector3.ZERO, 0.0)
		var top := 0.0
		for i in held + 60:
			scooter.advance(1.0 / 30.0, 0.0, 0.0, 0.0, false, false, i < held)
			top = maxf(top, scooter.at.y)
		_expect(not scooter.is_airborne() and absf(scooter.at.y) < 0.01, "it lands")
		return top
	var tap: float = hop.call(2)
	var full: float = hop.call(32)
	_expect(tap > 0.1 and tap < 0.25 and full > 0.45 and full < 0.6, "hops: %.2f and %.2f" % [tap, full])

	# A sign falls and so does the rider; at a crawl only the sign does.
	for gas: float in [1.0, 0.2]:
		scooter.begin(Vector3.ZERO, 0.0)
		falls.clear()
		open.sign_post = DriveObstacles.Shape.new()
		open.sign_post.centre = Vector2(0.0, -14.0)
		open.sign_post.sign_at = [Vector2i.ZERO, 0, 0]
		open.knocked = 0
		for i in 480:
			scooter.advance(1.0 / 30.0, gas, 0.0)
		_expect(open.knocked == 1 and falls.size() == int(gas > 0.5) and (falls.is_empty() or falls[0]), "a sign at %.1f: %s" % [gas, falls])
		_expect(gas < 0.5 or absf(open.pushed.x) > 0.8, "it falls out of the rider's way (%s)" % open.pushed)
		_expect(not scooter.is_down() and scooter.at.z < -15.0, "and they ride on")

	# The fall keeps the rider on the ground, never leaps, and ends with them on the deck.
	var thrown := WalkerFigure.new("man")
	root.add_child(thrown)
	var bones: Skeleton3D = thrown.find_children("*", "Skeleton3D", true, false)[0]
	ground.height = func(ahead: float) -> float: return 0.12 if ahead > 20.0 else 0.0
	scooter.begin(Vector3.ZERO, 0.0)
	falls.clear()
	var lowest := INF
	var leap := 0.0
	var was := Vector3.INF
	for i in 1200:
		scooter.advance(1.0 / 60.0, 1.0, 0.0)
		scooter.seat(thrown)
		var head := bones.global_transform * bones.get_bone_global_pose(bones.find_bone("hips")).origin
		if scooter.is_down():
			for bone in ["head", "hand_L", "hand_R", "foot_L", "foot_R", "hips"]:
				var at := bones.global_transform * bones.get_bone_global_pose(bones.find_bone(bone)).origin
				lowest = minf(lowest, at.y - (0.12 if at.z < -20.0 else 0.0))
			leap = maxf(leap, head.distance_to(was))
		elif not falls.is_empty():
			break
		was = head
	_expect(falls.size() == 1 and not scooter.is_down() and lowest > -0.03, "nothing of them goes into the ground: %.3f" % lowest)
	_expect(leap < 0.2, "and they never leap: %.2f" % leap)
	_expect(thrown.global_position.distance_to(scooter.at) < 0.05, "and stand on the deck again")
	thrown.free()

	ground.height = func(ahead: float) -> float: return ahead * 0.1
	scooter.begin(Vector3.ZERO, 0.0)
	for i in 300:
		scooter.advance(1.0 / 30.0, 1.0, 0.0)
	_expect(scooter.speed < 5.6 and scooter.speed > 3.0, "slower uphill: %.2f" % scooter.speed)
	ground.height = func(_ahead: float) -> float: return 0.0
	ground.kind = "beach"
	scooter.begin(Vector3.ZERO, 0.0)
	for i in 200:
		scooter.advance(1.0 / 30.0, 1.0, 0.0)
	_expect(scooter.speed < 2.1, "clearly slower on sand")
	ground.kind = "road"

	for who in WalkerBody.PEOPLE:
		var figure := WalkerFigure.new(who["figure"])
		root.add_child(figure)
		var skeleton: Skeleton3D = figure.find_children("*", "Skeleton3D", true, false)[0]
		for way: Vector2 in [Vector2.ZERO, Vector2(1, 0), Vector2(-1, 0), Vector2(0, 1), Vector2(0, -1)]:
			var turn := way.x
			scooter.begin(Vector3.ZERO, 0.0)
			for i in 40:
				scooter.advance(1.0 / 30.0, 0.15, turn, way.y)
			scooter.seat(figure)
			var bars: Transform3D = scooter._steer.global_transform
			for side: String in ["L", "R"]:
				var hand := skeleton.global_transform * skeleton.get_bone_global_pose(skeleton.find_bone("hand_" + side)).origin
				var held: Vector3 = bars * WalkerFigure.RIDE_HANDS[side].origin
				_expect(hand.distance_to(held) < 0.02, "%s holds the bars, %.0f: %.3f" % [who["figure"], turn, hand.distance_to(held)])
				var foot := skeleton.get_bone_global_pose(skeleton.find_bone("foot_" + side)).origin
				_expect(absf(foot.x - WalkerFigure.RIDE_FEET[side].origin.x) < 0.02 and foot.y < 0.27, "%s stands on the deck" % who["figure"])
		figure.free()
	scooter.park()
	_expect(not scooter.is_ridden and scooter.visible, "it stays on its stand")
	print("scooter_test: ", "OK" if _failed == 0 else "%d FAILED" % _failed)
	quit(1 if _failed else 0)


func _expect(is_true: bool, what: String) -> void:
	if not is_true:
		_failed += 1
		push_error("scooter_test: " + what)

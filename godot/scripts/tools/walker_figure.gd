# SPDX-License-Identifier: GPL-3.0-or-later

## A person seen from near (docs/vehicles.md "People from near"): the player on foot, the medics and the bearers.
## One skinned mesh whose bones `pose` sets from the model's own clips, mixed by how they move. The
## clips: `stand`, `walk` and `run`, which begin as the left foot lands, `wave`, and the arms that
## `push` or `pull` a stretcher. `act` plays the ones that lead somewhere: `board` into a car's back seat
## and `lie` down on a stretcher, each also from the other side (`_left`).
extends Node3D

const PersonShader := preload("res://scripts/shaders/person_near.gdshader")

const SKIN := Color(0.88, 0.70, 0.61)
const SAND := Color(0.50, 0.40, 0.28)
const BROWN := Color(0.25, 0.17, 0.12)
const BLOND := Color(0.70, 0.58, 0.40)
const RED := Color(0.72, 0.12, 0.10)
const NAVY := Color(0.14, 0.17, 0.25)
## The pieces a vertex can be of, in the order of the models' UV, and their colours unless told otherwise.
const PIECES: Dictionary[String, Color] = {
	"skin": SKIN, "top": Color(0.24, 0.32, 0.42), "layer": Color(0.80, 0.79, 0.76),
	"trousers": Color(0.25, 0.30, 0.38), "shoes": Color(0.17, 0.16, 0.16), "sole": Color(0.80, 0.79, 0.76),
	"hair": SAND, "white": Color(0.78, 0.76, 0.74), "iris": Color(0.40, 0.47, 0.52),
	"pupil": Color(0.03, 0.03, 0.03), "band": Color(0.78, 0.80, 0.74), "trim": Color(0.10, 0.10, 0.11)}
## The models, what they wear, and the ground a cycle of the whole walk and of the run covers, metres.
const FIGURES: Dictionary[String, Dictionary] = {
	"man": {"walk_m": 1.5, "run_m": 3.1, "wears": {"top": Color(0.27, 0.34, 0.30)}},
	"woman": {"walk_m": 1.41, "run_m": 2.9, "wears": {"top": Color(0.60, 0.50, 0.38),
		"trousers": Color(0.13, 0.17, 0.25), "layer": Color(0.30, 0.33, 0.40), "hair": BLOND}},
	"officer": {"walk_m": 1.5, "run_m": 3.1, "wears": {"top": Color(0.13, 0.16, 0.23),
		"trousers": Color(0.10, 0.12, 0.17), "shoes": Color(0.09, 0.09, 0.09), "sole": Color(0.08, 0.08, 0.08),
		"band": Color(0.90, 0.91, 0.88), "trim": Color(0.09, 0.10, 0.13)}},
	"medic_man": {"walk_m": 1.5, "run_m": 3.1, "wears": {"top": RED, "trousers": NAVY, "hair": BROWN}},
	"medic_woman": {"walk_m": 1.41, "run_m": 2.9, "wears": {"top": RED, "trousers": NAVY}},
	"bearer": {"walk_m": 1.5, "run_m": 3.1, "wears": {"hair": BROWN}},
	# The man on the lake: a life vest over an old shirt, shorts, dark glasses. His arms and shins have seen sun.
	"rider": {"walk_m": 1.5, "run_m": 3.1, "wears": {"skin": Color(0.84, 0.63, 0.51),
		"top": Color(0.90, 0.27, 0.11), "layer": Color(0.27, 0.30, 0.31), "trousers": Color(0.14, 0.17, 0.25),
		"shoes": Color(0.111, 0.131, 0.15), "sole": Color(0.065, 0.079, 0.095), "hair": BROWN,
		"band": Color(0.105, 0.111, 0.125), "trim": Color(0.163, 0.18, 0.202)}}}
const ARM_R: Array[String] = ["clav_R", "arm_R", "fore_R", "hand_R", "fing_R"]
const ARM_L: Array[String] = ["clav_L", "arm_L", "fore_L", "hand_L", "fing_L"]
# A bent back's share in the loins; the rest is in the chest.
const LOINS := 0.6
# How they stand on the scooter (scooter.gd), modelled on the man: each bone's turn and the hips. The hands
# are held in the frame of its bars, and the feet on its deck, wherever these are and whatever their size.
const RIDE: Dictionary[String, Quaternion] = {
	"hips": Quaternion(-0.7049, 0.0452, 0.0561, 0.7057), "spine": Quaternion(0.0495, -0.0071, -0.0008, 0.9988),
	"chest": Quaternion(0.0297, -0.0043, -0.0005, 0.9996), "neck": Quaternion(-0.0523, -0.0037, -0.0984, 0.9938),
	"arm_L": Quaternion(-0.0764, 0.0307, -0.0496, 0.9954), "arm_R": Quaternion(0.0467, 0.0136, -0.0303, 0.9984),
	"fore_L": Quaternion(-0.4400, 0.3070, -0.2959, 0.7903), "fore_R": Quaternion(-0.5442, -0.2456, 0.3358, 0.7285),
	"fing_L": Quaternion(0.6660, 0.0376, 0.3797, 0.6410), "fing_R": Quaternion(0.6668, -0.1105, -0.3637, 0.6410),
	"thigh_L": Quaternion(-0.3170, 0.0384, -0.0092, 0.9476), "thigh_R": Quaternion(-0.1205, 0.0442, 0.0018, 0.9917),
	"shin_L": Quaternion(0.3787, 0.0592, 0.0047, 0.9236), "shin_R": Quaternion(0.3921, -0.1659, -0.0116, 0.9048)}
const RIDE_HIPS := Vector3(0.0041, 1.0150, -0.12)
const RIDE_HANDS: Dictionary[String, Transform3D] = {
	"L": Transform3D(Basis(Quaternion(0.9300, -0.0451, 0.2532, -0.2625)), Vector3(0.216, 0.8173, -0.095)),
	"R": Transform3D(Basis(Quaternion(0.9275, -0.0025, -0.2561, -0.2722)), Vector3(-0.216, 0.8173, -0.095))}
const RIDE_FEET: Dictionary[String, Transform3D] = {
	"L": Transform3D(Basis(Quaternion(-0.7062, 0.0353, 0.0353, 0.7062)), Vector3(0.043, 0.0, 0.065)),
	"R": Transform3D(Basis(Quaternion(-0.6916, -0.1474, -0.1474, 0.6916)), Vector3(-0.043, 0.0, -0.235))}
# How far the back bends with all of the weight forward, and back.
const RIDE_BOW := Vector2(0.34, 0.26)
const RIDE_DECK_M := 0.1625
# On the water scooter's saddle (water_scooter.gd): the hips, the left wrist from its grip, the left ankle.
const SADDLE_HIPS := Vector3(0.0, 0.80, -0.30)
const SADDLE_WRIST := Vector3(0.0, 0.05, -0.08)
const SADDLE_ELBOWS := 0.95
const SADDLE_FOOT := Vector3(0.365, 0.245, -0.10)
# The man's hips at rest over his soles.
const MAN_HIPS_M := 0.96
## How long being thrown off the scooter and getting up again takes, seconds.
const TUMBLE_S := 2.3
# When, the hips' height for the man, how far they are pitched forward, and from the hips forward and over
# the ground: the hands, the feet; how the feet and the neck are bent. Over the bars, onto the hands and
# the stomach, a while there, up on hands and knees, crouched, standing.
const TUMBLE: Array[Array] = [
	[0.00, 1.02, 0.25, 0.42, 0.98, 0.02, 0.17, 0.0, 0.0], [0.22, 1.05, 0.95, 0.70, 0.78, -0.62, 0.62, 0.9, -0.3],
	[0.45, 0.42, 1.42, 0.72, 0.10, -0.80, 0.50, 1.5, -0.7], [0.60, 0.19, 1.52, 0.70, 0.07, -0.88, 0.16, 1.6, -0.6],
	[0.95, 0.15, 1.55, 0.62, 0.05, -0.90, 0.10, 1.6, -0.2], [1.25, 0.16, 1.50, 0.46, 0.05, -0.88, 0.10, 1.5, -0.5],
	[1.60, 0.52, 1.15, 0.42, 0.06, -0.42, 0.12, 1.2, -0.5], [1.90, 0.58, 0.75, 0.38, 0.42, -0.04, 0.10, 0.0, -0.3],
	[2.30, 0.96, 0.00, 0.06, 0.82, 0.00, 0.10, 0.0, 0.0]]
# How far apart the hands and the feet are then, from the middle.
const TUMBLE_ASIDE := Vector2(0.27, 0.11)
# A breast stroke, by the share of it done: from the hips towards the head, aside and before the chest, the
# hands; towards the feet and aside, the feet. Long, out and round, in under the chin, and long again
# while the drawn up feet push out and together.
const STROKE: Array[Array] = [
	[0.00, 1.02, 0.09, 0.10, 0.86, 0.10], [0.28, 0.82, 0.48, 0.16, 0.84, 0.10], [0.46, 0.46, 0.30, 0.30, 0.66, 0.16],
	[0.60, 0.56, 0.10, 0.30, 0.50, 0.24], [0.74, 0.86, 0.08, 0.16, 0.66, 0.42], [0.88, 1.02, 0.09, 0.10, 0.86, 0.12],
	[1.00, 1.02, 0.09, 0.10, 0.86, 0.10]]
# The water's surface over the soles' place in `swim`, which walker_body.gd floats them by, and the hips'
# depth and the back's pitch: upright to the chin, and lying forward.
const AFLOAT_M := 1.25
const SWIM_DEEP_M := Vector2(0.64, 0.38)
const SWIM_PITCH := Vector2(0.10, 1.26)
# How fast hands go to a stretcher and leave it, 1/s.
const GRIP_RATE := 5.0


# One of a model's clips by the skeleton's bones: the track of each bone's turn, -1 where it rests.
class Clip:
	var animation: Animation
	var turns: PackedInt32Array
	var hips := -1

	func _init(from: Animation, skeleton: Skeleton3D) -> void:
		animation = from
		turns.resize(skeleton.get_bone_count())
		turns.fill(-1)
		for track in from.get_track_count():
			var bone := skeleton.find_bone(from.track_get_path(track).get_concatenated_subnames())
			if bone < 0:
				continue
			if from.track_get_type(track) == Animation.TYPE_ROTATION_3D:
				turns[bone] = track
			elif from.track_get_type(track) == Animation.TYPE_POSITION_3D and skeleton.get_bone_name(bone) == "hips":
				hips = track

	func turn(bone: int, share: float, rest: Quaternion) -> Quaternion:
		return rest if turns[bone] < 0 else animation.rotation_track_interpolate(turns[bone], share * animation.length)

	func lift(share: float, rest: Vector3) -> Vector3:
		return rest if hips < 0 else animation.position_track_interpolate(hips, share * animation.length)


var figure := ""

var _model: Node3D
var _skeleton: Skeleton3D
var _mesh: MeshInstance3D
var _clips: Dictionary[String, Clip] = {}
var _mouth := -1
var _right: Array[int] = []
var _arms: Array[int] = []
var _loins := -1
var _chest := -1
var _hips := -1
var _grip := 0.0
var _held := "push"
var _rested := 0.0
var _held_turns: Array[Quaternion] = []
var _held_hips := Vector3.ZERO
var _cloth: ShaderMaterial
var _wind := 0.0


## `wears` replaces colours of `FIGURES`.
func _init(which: String, wears: Dictionary = {}) -> void:
	figure = which
	_model = (load("res://assets/models/people/%s.glb" % which) as PackedScene).instantiate()
	add_child(_model)
	_skeleton = _model.find_children("*", "Skeleton3D", true, false)[0]
	_mesh = _model.find_children("*", "MeshInstance3D", true, false)[0]
	var player: AnimationPlayer = _model.find_children("*", "AnimationPlayer", true, false)[0]
	for clip in player.get_animation_list():
		_clips[clip] = Clip.new(player.get_animation(clip), _skeleton)
	# `pose` sets the bones.
	player.active = false
	_mouth = _mesh.find_blend_shape_by_name("shout")
	for bone in ARM_R:
		_right.append(_skeleton.find_bone(bone))
	_arms.assign(_right)
	for bone in ARM_L:
		_arms.append(_skeleton.find_bone(bone))
	_loins = _skeleton.find_bone("spine")
	_chest = _skeleton.find_bone("chest")
	_hips = _skeleton.find_bone("hips")
	var colours := PackedColorArray()
	for piece in PIECES:
		colours.append(wears.get(piece, FIGURES[which]["wears"].get(piece, PIECES[piece])))
	var material := ShaderMaterial.new()
	material.shader = PersonShader
	material.set_shader_parameter("colours", colours)
	_mesh.material_override = material
	_cloth = material


## The wind of going `mps` forward in their clothes.
func blow(mps: float) -> void:
	if mps != _wind:
		_wind = mps
		_cloth.set_shader_parameter("wind", mps)


## Seen through by `share`: 1 is gone.
func fade(share: float) -> void:
	_mesh.transparency = share
	_mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF if share > 0.4 \
		else GeometryInstance3D.SHADOW_CASTING_SETTING_ON


## The ground a cycle of the legs covers at this mix of walk and run.
func stride_m(walking: float, running: float) -> float:
	return lerpf(FIGURES[figure]["walk_m"] * walking, FIGURES[figure]["run_m"], running)


## The pose after `delta` seconds: `phase` of the legs' cycle, the share of the whole walk in it
## (0 stands) and of the run, and how far the right arm is up and the mouth open, each 0 to 1.
## `hold` is 1 for hands that push a stretcher, 2 for hands that carry a coffin's end before them (only `bearer`),
## -1 for hands that pull or carry behind, and 0 for free ones;
## `bow` how far the back is bent, radians; `ache` how far the hands are on the stomach. O(bones).
func pose(delta: float, phase: float, walking: float, running: float, arm := 0.0, mouth := 0.0,
		hold := 0, bow := 0.0, ache := 0.0) -> void:
	blow(0.0)
	_rested = fposmod(_rested + delta, 60.0)
	var stand := _clips["stand"]
	var breath := fposmod(_rested / 5.0, 1.0)
	var steps: Array[Clip] = [_clips["walk"], _clips["run"]]
	for bone in _skeleton.get_bone_count():
		var rest := _skeleton.get_bone_rest(bone).basis.get_rotation_quaternion()
		var turn := stand.turn(bone, breath, rest)
		if walking > 0.0:
			turn = turn.slerp(steps[0].turn(bone, phase, rest), walking)
		if running > 0.0:
			turn = turn.slerp(steps[1].turn(bone, phase, rest), running)
		_skeleton.set_bone_pose_rotation(bone, turn)
	var hips := _skeleton.get_bone_rest(_hips).origin
	_skeleton.set_bone_pose_position(_hips, stand.lift(breath, hips).lerp(
		steps[0].lift(phase, hips), walking).lerp(steps[1].lift(phase, hips), running))
	if arm > 0.0:
		_mix(_right, _clips["wave"], fposmod(_rested / 0.45, 1.0), arm)
	if ache > 0.0:
		_mix(_arms, _clips["ache"], 0.0, ache)
	if hold != 0:
		_held = "carry" if hold == 2 else "push" if hold > 0 else "pull"
	_grip = move_toward(_grip, float(hold != 0), GRIP_RATE * delta)
	if _grip > 0.0:
		_mix(_arms, _clips[_held], 0.0, smoothstep(0.0, 1.0, _grip))
	if bow != 0.0:
		_bend(_loins, bow * LOINS)
		_bend(_chest, bow * (1.0 - LOINS))
	if _mouth >= 0:
		_mesh.set_blend_shape_value(_mouth, mouth)


## The pose at `share` of the clip `which`, whose own frame is the seat's or the stretcher's. Its first
## moments grow out of the pose there was unless it loops. O(bones).
func act(which: String, share: float, looping := false) -> void:
	var clip := _clips[which]
	var full := 1.0 if looping else smoothstep(0.0, 0.1, share)
	for bone in _skeleton.get_bone_count():
		var turn := clip.turn(bone, share, _skeleton.get_bone_rest(bone).basis.get_rotation_quaternion())
		_skeleton.set_bone_pose_rotation(bone, _skeleton.get_bone_pose_rotation(bone).slerp(turn, full) if full < 1.0 else turn)
	_skeleton.set_bone_pose_position(_hips, clip.lift(share, _skeleton.get_bone_rest(_hips).origin))


## Stands on the scooter whose bars are at `bars` in this figure's frame, the knees `bent` metres lower. O(bones).
func ride(bars: Transform3D, bent: float, weight := 0.0) -> void:
	for bone in _skeleton.get_bone_count():
		_skeleton.set_bone_pose_rotation(bone, RIDE.get(_skeleton.get_bone_name(bone),
			_skeleton.get_bone_rest(bone).basis.get_rotation_quaternion()))
	var tall := _skeleton.get_bone_rest(_hips).origin.y / MAN_HIPS_M
	var hips := RIDE_HIPS
	hips.y = RIDE_DECK_M + (RIDE_HIPS.y - RIDE_DECK_M) * tall - bent
	# Forward over the bars on straight legs, or back and low behind them with the arms out.
	hips += Vector3(0.0, -0.03 if weight > 0.0 else -0.11, 0.07 if weight > 0.0 else 0.17) * Vector3(1.0, absf(weight), weight)
	_skeleton.set_bone_pose_position(_hips, hips)
	_bend(_loins, RIDE_BOW.x * maxf(weight, 0.0) + RIDE_BOW.y * maxf(-weight, 0.0))
	_bend(_chest, 0.4 * RIDE_BOW.x * maxf(weight, 0.0))
	for side: String in ["L", "R"]:
		_reach("arm_" + side, "fore_" + side, "hand_" + side, bars * RIDE_HANDS[side])
		var foot := RIDE_FEET[side]
		foot.origin.y = RIDE_DECK_M + _skeleton.get_bone_global_rest(_skeleton.find_bone("foot_" + side)).origin.y
		_reach("thigh_" + side, "shin_" + side, "foot_" + side, foot)
	if _mouth >= 0:
		_mesh.set_blend_shape_value(_mouth, 0.0)


## Sits astride the water scooter whose bars are at `bars` in this figure's frame, with its `grips` in
## the bars' own; `up` lifts them off the saddle, `lean` is the hull's roll and `pace` bends them
## forward, 0 to 1. O(bones).
func sit_astride(bars: Transform3D, grips: Array[Vector3], up: float, lean: float, pace: float) -> void:
	for bone in _skeleton.get_bone_count():
		_skeleton.set_bone_pose_rotation(bone, RIDE.get(_skeleton.get_bone_name(bone),
			_skeleton.get_bone_rest(bone).basis.get_rotation_quaternion()))
	var low := maxf(pace, up)
	_skeleton.set_bone_pose_position(_hips, SADDLE_HIPS + Vector3(0.0, 0.15 * up, 0.06 * up - 0.07 * low))
	# Down over the bars, lower with the pace, and into the turn with the hull; the eyes stay on the water
	# ahead and go round the bend first.
	_bend(_loins, lerpf(0.34, 0.58, low))
	_bend(_chest, lerpf(0.16, 0.24, low))
	_turn_bone(_loins, Quaternion(Vector3.BACK, -0.15 * lean))
	_turn_bone(_skeleton.find_bone("neck"), Quaternion(Vector3.UP, -0.5 * lean) * Quaternion(Vector3.RIGHT, -lerpf(0.38, 0.66, low)))
	for side: String in ["L", "R"]:
		var out := 1.0 if side == "L" else -1.0
		var hand: Transform3D = RIDE_HANDS[side]
		hand.origin = grips[0 if side == "L" else 1] + SADDLE_WRIST * Vector3(out, 1.0, 1.0)
		# Elbows out and up.
		_turn_bone(_skeleton.find_bone("arm_" + side), Quaternion(Vector3.BACK, SADDLE_ELBOWS * out))
		_reach("arm_" + side, "fore_" + side, "hand_" + side, bars * hand)
		# The thigh along the saddle, the knee against it, the shin down.
		_turn_bone(_skeleton.find_bone("thigh_" + side), Quaternion(Vector3.UP, 0.42 * out) * Quaternion(Vector3.RIGHT, -1.0))
		var foot: Transform3D = Transform3D(RIDE_FEET["L"].basis, SADDLE_FOOT * Vector3(out, 1.0, 1.0))
		_reach("thigh_" + side, "shin_" + side, "foot_" + side, foot)
	if _mouth >= 0:
		_mesh.set_blend_shape_value(_mouth, 0.0)


## Thrown off the scooter, `seconds` ago, about the hips' place on the ground. O(bones).
func tumble(seconds: float) -> void:
	var next := 1
	while next < TUMBLE.size() - 1 and TUMBLE[next][0] < seconds:
		next += 1
	var key: Array[float] = []
	var share := smoothstep(TUMBLE[next - 1][0], TUMBLE[next][0], seconds)
	for i in TUMBLE[0].size():
		key.append(lerpf(TUMBLE[next - 1][i], TUMBLE[next][i], share))
	for bone in _skeleton.get_bone_count():
		var bone_name := _skeleton.get_bone_name(bone)
		# The bars' grip is not the ground's.
		var rest := _skeleton.get_bone_rest(bone).basis.get_rotation_quaternion()
		_skeleton.set_bone_pose_rotation(bone, rest if bone_name.begins_with("fing") else RIDE.get(bone_name, rest))
	var tall := _skeleton.get_bone_rest(_hips).origin.y / MAN_HIPS_M
	var pitch := Quaternion(Vector3.RIGHT, key[2])
	_skeleton.set_bone_pose_rotation(_hips, pitch * _skeleton.get_bone_pose_rotation(_hips))
	_skeleton.set_bone_pose_position(_hips, Vector3(0.0, key[1] * tall, 0.0))
	_bend(_skeleton.find_bone("neck"), key[8])
	for side: String in ["L", "R"]:
		var out := 1.0 if side == "L" else -1.0
		# One arm and one leg are always a little ahead of the other.
		var hand := Vector3(TUMBLE_ASIDE.x * out, key[4], key[3] + 0.06 * out) * Vector3(1.0, 1.0, tall)
		_reach("arm_" + side, "fore_" + side, "hand_" + side, Transform3D(RIDE_HANDS[side].basis, hand))
		var foot := Vector3(TUMBLE_ASIDE.y * out, key[6], key[5] * tall - 0.05 * out)
		_reach("thigh_" + side, "shin_" + side, "foot_" + side,
			Transform3D(Basis(Vector3.RIGHT, key[7]) * RIDE_FEET[side].basis, foot))


## Afloat, the water AFLOAT_M over this figure's origin: treading it at `going` 0 and swimming forward at 1,
## `stroke` of the arms and legs done, 0 to 1. O(bones).
func swim(stroke: float, going: float) -> void:
	for bone in _skeleton.get_bone_count():
		var bone_name := _skeleton.get_bone_name(bone)
		var rest := _skeleton.get_bone_rest(bone).basis.get_rotation_quaternion()
		_skeleton.set_bone_pose_rotation(bone, rest if bone_name.begins_with("fing") else RIDE.get(bone_name, rest))
	var next := 1
	while next < STROKE.size() - 1 and STROKE[next][0] < stroke:
		next += 1
	var share := smoothstep(STROKE[next - 1][0], STROKE[next][0], stroke)
	var tall := _skeleton.get_bone_rest(_hips).origin.y / MAN_HIPS_M
	var pitch := lerpf(SWIM_PITCH.x, SWIM_PITCH.y, going)
	# They rise on the pull and sink a little in the glide.
	var bob := 0.03 * sin(TAU * (stroke - 0.2))
	var hips := Vector3(0.0, AFLOAT_M - lerpf(SWIM_DEEP_M.x, SWIM_DEEP_M.y, going) * tall + bob, -0.35 * going)
	_skeleton.set_bone_pose_rotation(_hips, Quaternion(Vector3.RIGHT, pitch) * _skeleton.get_bone_pose_rotation(_hips))
	_skeleton.set_bone_pose_position(_hips, hips)
	_turn_bone(_chest, Quaternion(Vector3.RIGHT, -0.22 * going))
	_turn_bone(_skeleton.find_bone("neck"), Quaternion(Vector3.RIGHT, -0.62 * going))
	var body := Transform3D(Basis(Vector3.RIGHT, pitch), hips)
	for side: String in ["L", "R"]:
		var out := 1.0 if side == "L" else -1.0
		var key: Array[float] = []
		for i in range(1, 6):
			key.append(lerpf(STROKE[next - 1][i], STROKE[next][i], share))
		# Upright the hands scull on the water before them and the feet pedal under them.
		var turn := TAU * stroke + (0.0 if side == "L" else PI)
		var hand := Vector3(0.40 + 0.10 * cos(TAU * stroke), 0.34, 0.30 + 0.06 * sin(TAU * stroke)).lerp(
			Vector3(key[1], key[0], key[2]), going)
		var foot := Vector3(0.16, -0.72 + 0.08 * cos(turn), 0.06 + 0.16 * sin(turn)).lerp(Vector3(key[4], -key[3], -0.04), going)
		var aside := Vector3(out, 1.0, 1.0) * tall
		_turn_bone(_skeleton.find_bone("arm_" + side), Quaternion(Vector3.BACK, 0.8 * out))
		_reach("arm_" + side, "fore_" + side, "hand_" + side, Transform3D(body.basis * RIDE_HANDS[side].basis, body * (hand * aside)))
		_reach("thigh_" + side, "shin_" + side, "foot_" + side,
			Transform3D(body.basis * Basis(Vector3.RIGHT, 0.9 * going) * RIDE_FEET[side].basis, body * (foot * aside)))
	if _mouth >= 0:
		_mesh.set_blend_shape_value(_mouth, 0.0)


## Keeps the pose there is for `ease_from_held`.
func hold_pose() -> void:
	_held_turns.clear()
	for bone in _skeleton.get_bone_count():
		_held_turns.append(_skeleton.get_bone_pose_rotation(bone))
	_held_hips = _skeleton.get_bone_pose_position(_hips)


## Mixes the pose there is with the held one: 0 is the held one, 1 this one.
func ease_from_held(share: float) -> void:
	if share >= 1.0:
		return
	for bone in _held_turns.size():
		_skeleton.set_bone_pose_rotation(bone, _held_turns[bone].slerp(_skeleton.get_bone_pose_rotation(bone), share))
	_skeleton.set_bone_pose_position(_hips, _held_hips.lerp(_skeleton.get_bone_pose_position(_hips), share))


# Bends a limb the way it is bent already until its `end` is at `to` and turned like it.
func _reach(upper: String, lower: String, end: String, to: Transform3D) -> void:
	var bones: Array[int] = [_skeleton.find_bone(upper), _skeleton.find_bone(lower), _skeleton.find_bone(end)]
	var root := _skeleton.get_bone_global_pose(bones[0])
	var joint := _skeleton.get_bone_global_pose(bones[1]).origin
	var first := root.origin.distance_to(joint)
	var second := joint.distance_to(_skeleton.get_bone_global_pose(bones[2]).origin)
	var way := to.origin - root.origin
	var far := clampf(way.length(), absf(first - second) + 0.01, first + second - 0.002)
	way = way.normalized()
	var aside := (joint - root.origin).slide(way).normalized()
	var along := (first * first + far * far - second * second) / (2.0 * far)
	var bend := root.origin + way * along + aside * sqrt(maxf(first * first - along * along, 0.0))
	_turn_bone(bones[0], Quaternion((joint - root.origin).normalized(), (bend - root.origin).normalized()))
	var elbow := _skeleton.get_bone_global_pose(bones[1]).origin
	var hand := _skeleton.get_bone_global_pose(bones[2]).origin
	_turn_bone(bones[1], Quaternion((hand - elbow).normalized(), (root.origin + way * far - elbow).normalized()))
	var parent := _skeleton.get_bone_global_pose(_skeleton.get_bone_parent(bones[2])).basis.get_rotation_quaternion()
	_skeleton.set_bone_pose_rotation(bones[2], parent.inverse() * to.basis.get_rotation_quaternion())


# Turns a bone by `by` in the skeleton's frame.
func _turn_bone(bone: int, by: Quaternion) -> void:
	var parent := _skeleton.get_bone_global_pose(_skeleton.get_bone_parent(bone)).basis.get_rotation_quaternion()
	_skeleton.set_bone_pose_rotation(bone, parent.inverse() * by * parent * _skeleton.get_bone_pose_rotation(bone))


## The wrist in figure space after posing.
func wrist(right: bool) -> Vector3:
	return _model.transform * _skeleton.transform * _skeleton.get_bone_global_pose(
		_skeleton.find_bone("hand_R" if right else "hand_L")).origin


## Centre of the grip in figure space after posing.
func grip(right: bool) -> Vector3:
	var bone := _right[-1] if right else _arms[-1]
	return _model.transform * _skeleton.transform * _skeleton.get_bone_global_pose(bone).origin


func _mix(bones: Array[int], clip: Clip, share: float, amount: float) -> void:
	for bone in bones:
		var rest := _skeleton.get_bone_rest(bone).basis.get_rotation_quaternion()
		_skeleton.set_bone_pose_rotation(bone, _skeleton.get_bone_pose_rotation(bone).slerp(clip.turn(bone, share, rest), amount))


# Forward: the figures face +Z.
func _bend(bone: int, angle: float) -> void:
	_skeleton.set_bone_pose_rotation(bone, Quaternion(Vector3.RIGHT, angle) * _skeleton.get_bone_pose_rotation(bone))
